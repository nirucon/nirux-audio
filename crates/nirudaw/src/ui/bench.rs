//! 1.5.2 perf-ui: `nirudaw --bench`, the numbers that say how NIRUDAW runs
//! on this machine: the processor, the DSP load per kind of track, the UI
//! frame times of Record, Mix and Live drawn offscreen at 1920x1080 and
//! 1366x768, and the start. As stable text, or JSON with `--json` (the
//! local perf check, `tools/perfcheck.sh`, compares that to a baseline).
use super::edit::EditView;
use super::live::LiveView;
use super::mix::MixView;
use super::peaks::PeakCache;
use super::record::RecordView;
use super::view::{Ctx, UiState, View};
use crate::engine::host;
use crate::ipc::{SetlistInfo, Status, Template};
use crate::model::*;
use crate::tempo::TempoMap;
use niruaudio::gui::canvas::{Align, Canvas, Face, Fonts, R};
use niruaudio::gui::theme::Rgb;
use serde::Serialize;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Milliseconds at the 50th and 95th percentile, and the worst.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
pub struct Times {
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

impl Times {
    pub fn of(mut ms: Vec<f64>) -> Times {
        if ms.is_empty() {
            return Times::default();
        }
        ms.sort_by(f64::total_cmp);
        let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
        Times {
            p50: at(0.5),
            p95: at(0.95),
            max: ms[ms.len() - 1],
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ViewTimes {
    pub view: &'static str,
    pub width: u32,
    pub height: u32,
    /// A whole frame (scrolling, zooming, an edit).
    pub full: Times,
    /// The moving parts while playing (playhead, meters, the LCD).
    pub playing: Times,
}

#[derive(Clone, Debug, Serialize)]
pub struct TrackLoad {
    pub track: String,
    /// Of one core, in percent, at 48 kHz.
    pub load_percent: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub version: &'static str,
    pub cpu: crate::machine::Cpu,
    pub battery: bool,
    pub dsp_ns: f64,
    pub ui_ref_ms: f64,
    pub profile: &'static str,
    pub suggested_buffer: u32,
    pub suggested_workers: usize,
    pub suggested_ui_fps: u32,
    pub tracks: Vec<TrackLoad>,
    pub views: Vec<ViewTimes>,
    /// Fonts, theme and the first Record frame at 1920x1080 (ms).
    pub start_ms: f64,
    /// Loading the project (ms; the demo when no folder was given).
    pub open_ms: f64,
}

/// A reference frame like a busy Record view (rows, clips, waveforms,
/// labels) drawn offscreen at 1920x1080: the median of five, in ms.
pub fn reference_frame_ms() -> f64 {
    let Some(mut pm) = tiny_skia::Pixmap::new(1920, 1080) else {
        return 0.0;
    };
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let mut ms = Vec::new();
    for k in 0..6 {
        let t0 = Instant::now();
        c.gradient(
            R::new(0.0, 0.0, 1920.0, 1080.0),
            0.0,
            Rgb(40, 40, 44),
            Rgb(20, 20, 22),
        );
        for row in 0..24 {
            let y = 60.0 + row as f32 * 40.0;
            c.rect(R::new(0.0, y, 220.0, 38.0), Rgb(50, 50, 56), 1.0);
            c.text(
                Face::Sans,
                10.0,
                8.0,
                y + 6.0,
                Align::Left,
                Rgb(220, 220, 220),
                1.0,
                &format!("TRACK {row} {k}"),
            );
            for clip in 0..6 {
                let x = 230.0 + clip as f32 * 280.0;
                c.rrect(R::new(x, y + 2.0, 260.0, 34.0), 3.0, Rgb(90, 70, 50), 0.9);
                let pts: Vec<(f32, f32)> = (0..130)
                    .map(|i| {
                        let v = ((i * 7 + row * 13 + clip) % 17) as f32 / 17.0;
                        (x + i as f32 * 2.0, y + 19.0 + (v - 0.5) * 26.0)
                    })
                    .collect();
                c.polyline(&pts, Rgb(240, 220, 200), 0.9, 1.0);
            }
        }
        for i in 0..60 {
            c.text(
                Face::Mono,
                8.5,
                230.0 + i as f32 * 28.0,
                40.0,
                Align::Left,
                Rgb(200, 200, 200),
                0.8,
                &format!("{}", i + 1),
            );
        }
        if k > 0 {
            ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    Times::of(ms).p50
}

/// The DSP load of each kind of track: one track playing 8 s alone.
fn track_loads(tmp: &Path) -> Vec<TrackLoad> {
    let rate = 48_000u32;
    let secs = 8.0f64;
    let wav = "media/bench.wav";
    let _ = super::fake::write_test_wav(&tmp.join(wav), secs as f32 + 1.0, rate, 110.0);
    let slot = |id: u32, plugin: &str| Slot {
        id,
        plugin: plugin.into(),
        state: String::new(),
        bypass: false,
    };
    let audio_clip = |id: u32| Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id,
        start: 0.0,
        name: "bench".into(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames: (secs * rate as f64) as u64,
            takes: vec![AudioTake {
                file: wav.into(),
                src: 0,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    };
    let midi = |id: u32, drums: bool| {
        let notes: Vec<Note> = (0..32)
            .flat_map(|k| {
                let b = k as f64 * 0.5;
                if drums {
                    vec![Note(b, 0.25, [36u8, 42, 38, 42][k % 4], 100, 9)]
                } else {
                    [0u8, 4, 7]
                        .iter()
                        .map(|i| Note(b, 0.45, 48 + i + (k % 5) as u8 * 2, 90, 0))
                        .collect()
                }
            })
            .collect();
        Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id,
            start: 0.0,
            name: "bench".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 16.0,
                takes: vec![MidiTake {
                    notes,
                    cc: Vec::new(),
                }],
            },
        }
    };
    let mut kinds: Vec<(String, Track)> = Vec::new();
    let mut audio = |name: &str, fx: &[&str]| {
        let mut t = Track::new(1, "A", TrackKind::Audio);
        t.clips.push(Arc::new(audio_clip(2)));
        t.fx = fx
            .iter()
            .enumerate()
            .map(|(i, p)| slot(10 + i as u32, p))
            .collect();
        kinds.push((name.to_string(), t));
    };
    audio("audio", &[]);
    audio("audio + nirustrip", &["nirustrip"]);
    audio("audio + niruspace", &["niruspace"]);
    for inst in [
        "nirusynth",
        "nirusvartsynth",
        "nirudrone",
        "nirukeys",
        "nirudrums",
        "nirusoundscapes",
    ] {
        let mut t = Track::new(1, "I", TrackKind::Instrument);
        t.instrument = Some(slot(10, inst));
        t.clips.push(Arc::new(midi(2, inst == "nirudrums")));
        kinds.push((inst.to_string(), t));
    }
    let frames = (secs * rate as f64) as usize;
    // The best of three renders (the least disturbed by anything else).
    let render = |p: &Project| {
        (0..3)
            .map(|_| {
                let t0 = Instant::now();
                let out = host::render(p, tmp, rate as f32, 0, frames, 256);
                std::hint::black_box(out);
                t0.elapsed().as_secs_f64()
            })
            .fold(f64::MAX, f64::min)
    };
    let mut empty = Project::new("bench");
    empty.sample_rate = rate;
    let base = render(&empty);
    // Four of a kind, so a light track still measures above the noise.
    const N: u32 = 4;
    kinds
        .into_iter()
        .map(|(name, t)| {
            let mut p = Project::new("bench");
            p.sample_rate = rate;
            p.time.tempo[0].bpm = 120.0;
            for k in 0..N {
                let mut t = t.clone();
                t.id = 100 + k * 100;
                if let Some(s) = t.instrument.as_mut() {
                    s.id = t.id + 1;
                }
                for (i, s) in t.fx.iter_mut().enumerate() {
                    s.id = t.id + 10 + i as u32;
                }
                for (i, c) in t.clips.iter_mut().enumerate() {
                    Arc::make_mut(c).id = t.id + 50 + i as u32;
                }
                p.tracks.push(Arc::new(t));
            }
            let s = render(&p);
            TrackLoad {
                track: name,
                load_percent: ((s - base).max(0.0) / N as f64 / secs * 100.0 * 100.0).round()
                    / 100.0,
            }
        })
        .collect()
}

/// Frame times of Record, Mix (and Edit) and Live of `p` at `w`x`h`.
fn view_times(p: &Project, dir: &Path, sizes: &[(u32, u32)]) -> Vec<ViewTimes> {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let pal = super::app::palette();
    let ui = UiState::default();
    let rec = super::reclive::LiveTakes::default();
    let setlist = SetlistInfo::default();
    let peaks = Rc::new(RefCell::new(PeakCache::new()));
    // The waveforms first (from their cache), as an open project has them.
    let files: Vec<String> = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .filter_map(|c| match &c.data {
            ClipData::Audio { takes, .. } => takes.first().map(|t| t.file.clone()),
            _ => None,
        })
        .collect();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(20) {
        let mut pk = peaks.borrow_mut();
        let missing = files.iter().filter(|f| pk.get(dir, f).is_none()).count();
        pk.collect();
        if missing == 0 {
            break;
        }
        drop(pk);
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut out = Vec::new();
    let mut fonts = Fonts::new();
    for &(w, h) in sizes {
        let Some(mut pm) = tiny_skia::Pixmap::new(w, h) else {
            continue;
        };
        let reqs: super::app::Reqs = Default::default();
        // Edit shows the first MIDI clip, as F2 would.
        let mut ui = ui.clone();
        ui.edit_clip = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| matches!(c.data, ClipData::Midi { .. }))
            .map(|c| c.id);
        let ui = &ui;
        let mut views: Vec<(&'static str, Box<dyn View>)> = vec![
            (
                "record",
                Box::new(RecordView::new(reqs.clone(), peaks.clone())),
            ),
            ("edit", Box::new(EditView::new())),
            ("mix", Box::new(MixView::new(reqs.clone()))),
            ("live", Box::new(LiveView::new())),
        ];
        for (name, v) in views.iter_mut() {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            let r = R::new(0.0, 60.0, w as f32, h as f32 - 84.0);
            let (mut full, mut play) = (Vec::new(), Vec::new());
            for k in 0..32 {
                let st = Status {
                    playing: true,
                    beat: 4.0 + k as f64 * 0.07,
                    ..Default::default()
                };
                let ctx = Ctx {
                    project: p,
                    dir,
                    tm: &tm,
                    status: &st,
                    pal: &pal,
                    ui,
                    version: k,
                    rec: &rec,
                    editors: &[],
                    setlist: &setlist,
                };
                let t0 = Instant::now();
                v.draw(&mut c, r, &ctx);
                let t1 = Instant::now();
                v.overlay(&mut c, r, &ctx);
                let t2 = Instant::now();
                // The first frame warms the caches (glyphs, layouts).
                if k > 0 {
                    full.push((t1 - t0).as_secs_f64() * 1000.0);
                    play.push((t2 - t1).as_secs_f64() * 1000.0);
                }
            }
            out.push(ViewTimes {
                view: name,
                width: w,
                height: h,
                full: Times::of(full),
                playing: Times::of(play),
            });
        }
    }
    out
}

/// Run the benchmark: on the project in `dir`, or on a demo project.
pub fn run(dir: Option<&Path>) -> Result<Report, String> {
    let t_start = Instant::now();
    let tmp = std::env::temp_dir().join(format!("nirudaw-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("media")).map_err(|e| e.to_string())?;
    // The start: fonts, the theme and one Record frame.
    {
        let mut fonts = Fonts::new();
        let _pal = super::app::palette();
        let p = super::fake::template(Template::Ensamverk, "BENCH", &tmp, true);
        let tm = TempoMap::new(&p.time, p.sample_rate);
        if let Some(mut pm) = tiny_skia::Pixmap::new(1920, 1080) {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            let peaks = Rc::new(RefCell::new(PeakCache::new()));
            let mut v = RecordView::new(Default::default(), peaks);
            let (st, ui, rec, sl) = (
                Status::default(),
                UiState::default(),
                super::reclive::LiveTakes::default(),
                SetlistInfo::default(),
            );
            let ctx = Ctx {
                project: &p,
                dir: &tmp,
                tm: &tm,
                status: &st,
                pal: &_pal,
                ui: &ui,
                version: 0,
                rec: &rec,
                editors: &[],
                setlist: &sl,
            };
            v.draw(&mut c, R::new(0.0, 60.0, 1920.0, 996.0), &ctx);
        }
    }
    let start_ms = t_start.elapsed().as_secs_f64() * 1000.0;
    let t_open = Instant::now();
    let (pdir, p): (PathBuf, Project) = match dir {
        Some(d) => (d.to_path_buf(), crate::project::load(d, false)?),
        None => {
            let p = super::fake::template(Template::Ensamverk, "BENCH", &tmp, true);
            (tmp.clone(), p)
        }
    };
    let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;
    let cpu = crate::machine::cpu();
    let dsp_ns = crate::machine::dsp_ns(Duration::from_millis(300));
    let ui_ref_ms = reference_frame_ms();
    let profile = crate::machine::choose(&cpu, dsp_ns, ui_ref_ms);
    let t = crate::machine::tuning(profile, &cpu);
    let views = view_times(&p, &pdir, &[(1920, 1080), (1366, 768)]);
    let tracks = track_loads(&tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(Report {
        version: super::app::VERSION,
        battery: crate::machine::on_battery(),
        cpu,
        dsp_ns: (dsp_ns * 1000.0).round() / 1000.0,
        ui_ref_ms: (ui_ref_ms * 1000.0).round() / 1000.0,
        profile: profile.name(),
        suggested_buffer: t.buffer,
        suggested_workers: t.workers,
        suggested_ui_fps: t.ui_fps,
        tracks,
        views,
        start_ms: (start_ms * 10.0).round() / 10.0,
        open_ms: (open_ms * 10.0).round() / 10.0,
    })
}

/// The report as text: one fact per line, the same order every time.
pub fn text(r: &Report) -> String {
    let mut s = String::new();
    let c = &r.cpu;
    s += &format!("nirudaw {} bench\n", r.version);
    s += &format!(
        "cpu          {}\n",
        if c.model.is_empty() { "?" } else { &c.model }
    );
    s += &format!(
        "topology     {} cores, {} threads{}\n",
        c.cores,
        c.threads,
        if r.battery { ", on battery" } else { "" }
    );
    s += &format!(
        "features     avx2 {}  fma {}  avx512 {}\n",
        yes(c.avx2),
        yes(c.fma),
        yes(c.avx512)
    );
    s += &format!("dsp kernel   {:.3} ns/sample (one core)\n", r.dsp_ns);
    s += &format!("ui reference {:.2} ms/frame (1920x1080)\n", r.ui_ref_ms);
    s += &format!(
        "profile      {}: buffer {}, {} workers, {} fps\n",
        r.profile, r.suggested_buffer, r.suggested_workers, r.suggested_ui_fps
    );
    s += &format!(
        "start        {:.1} ms to the first frame (offscreen)\n",
        r.start_ms
    );
    s += &format!("open         {:.1} ms\n", r.open_ms);
    s += "dsp load per track (% of one core, 48 kHz, 256 frames)\n";
    for t in &r.tracks {
        s += &format!("  {:<20} {:>6.2} %\n", t.track, t.load_percent);
    }
    s += "ui frames (ms)          full p50   p95   max | playing p50   p95   max\n";
    for v in &r.views {
        s += &format!(
            "  {:<7}{:>4}x{:<4}    {:>8.2} {:>5.2} {:>5.2} | {:>11.2} {:>5.2} {:>5.2}\n",
            v.view,
            v.width,
            v.height,
            v.full.p50,
            v.full.p95,
            v.full.max,
            v.playing.p50,
            v.playing.p95,
            v.playing.max
        );
    }
    s
}

fn yes(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_of_frame_times() {
        let t = Times::of((1..=100).map(|i| i as f64).collect());
        assert_eq!((t.p50, t.p95, t.max), (51.0, 95.0, 100.0));
        assert_eq!(Times::of(Vec::new()), Times::default());
    }

    #[test]
    fn the_reference_frame_draws() {
        let ms = reference_frame_ms();
        assert!(ms > 0.0 && ms < 2000.0, "{ms}");
    }
}
