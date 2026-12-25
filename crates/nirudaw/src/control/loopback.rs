//! The loopback self-test's driver and the reamp track (1.5.0); the
//! signals, measurements and the report are in `crate::loopback`.
//!
//! `nirudaw loopback-test` runs an engine of its own (in this process,
//! with a copy of the device settings and a test project in a temporary
//! folder) on the device: it measures the round trip, then records the
//! test signal back three times through the real recording path (through
//! the mix, as a reamp DI, as an auto punch) and checks where it landed.
//! The DAW's engine runs the same command as a child process from the
//! test page: it closes its device for the test and opens it again after.
use super::*;
use crate::engine::rt::Route;
use crate::loopback::{self as lb, Check, LoopbackState, Report, Verdict};
use std::io::BufRead;
use std::sync::Arc;

/// The test project's tempo: two seconds a bar.
const BPM: f64 = 120.0;
/// Pass A (through the mix) records this long (s); the punch goes into
/// its recording from beat `PUNCH.0` to `PUNCH.1`.
const PASS_A_SECS: f64 = 6.0;
const PASS_B_SECS: f64 = 3.0;
const PUNCH: (f64, f64) = (4.0, 6.0);
/// Where lags are measured (s): a stretch of the signal away from edges.
const WINDOW: (f64, f64) = (1.0, 2.0);
/// The longest a pass may take before the test gives up (s).
const PASS_TIMEOUT: f64 = 20.0;

/// The test's options (channels 0-based).
#[derive(Clone, Debug, Default)]
pub struct Opts {
    pub device: Option<String>,
    pub out: u32,
    pub input: u32,
    /// A second cable (output, input) for the group check; None with
    /// `no_second`, else the next pair when the device has it.
    pub second: Option<(u32, u32)>,
    pub no_second: bool,
    /// Check this round trip instead of measuring one.
    pub latency: Option<u32>,
    pub runs: usize,
    /// Progress lines on stdout ("PROGRESS ...") for the engine.
    pub progress: bool,
}

/// `nirudaw loopback-test ...`.
pub fn cli(args: &[String]) -> i32 {
    const USAGE: &str = "loopback-test [--device ID] [--out N] [--in N] [--second OUT,IN | --one-cable] [--latency FRAMES] [--runs N] [--report FILE] [--json] [--json-file FILE] [--no-save]";
    let mut o = Opts {
        out: 0,
        input: 0,
        runs: 5,
        ..Default::default()
    };
    let (mut report, mut json, mut json_file, mut save) =
        (None::<PathBuf>, false, None::<PathBuf>, true);
    let mut it = args.iter();
    let num = |v: Option<&String>| -> Option<u32> { v.and_then(|v| v.trim().parse::<u32>().ok()) };
    while let Some(a) = it.next() {
        match a.as_str() {
            "--device" => o.device = it.next().cloned(),
            "--out" => match num(it.next()) {
                Some(n) if n >= 1 => o.out = n - 1,
                _ => return usage(USAGE),
            },
            "--in" => match num(it.next()) {
                Some(n) if n >= 1 => o.input = n - 1,
                _ => return usage(USAGE),
            },
            "--second" => {
                let v = it.next().cloned().unwrap_or_default();
                let p: Vec<u32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                match p.as_slice() {
                    [a, b] if *a >= 1 && *b >= 1 => o.second = Some((a - 1, b - 1)),
                    _ => return usage(USAGE),
                }
            }
            "--one-cable" => o.no_second = true,
            "--latency" => match num(it.next()) {
                Some(n) => o.latency = Some(n),
                None => return usage(USAGE),
            },
            "--runs" => match num(it.next()) {
                Some(n) if (1..=20).contains(&n) => o.runs = n as usize,
                _ => return usage(USAGE),
            },
            "--report" => report = it.next().map(PathBuf::from),
            "--json" => json = true,
            "--json-file" => json_file = it.next().map(PathBuf::from),
            "--no-save" => save = false,
            "--progress" => o.progress = true,
            _ => return usage(USAGE),
        }
    }
    let mut r = run(&o);
    if save || report.is_some() {
        let txt = report.clone().unwrap_or_else(|| {
            lb::report_dir().join(format!("{}-{}.txt", r.when, lb::file_part(&r.device)))
        });
        let js = txt.with_extension("json");
        r.files = vec![txt.display().to_string(), js.display().to_string()];
        let text = r.text();
        let ok = devices::write_atomic(&txt, text.as_bytes()).and_then(|_| {
            let j = serde_json::to_vec_pretty(&r).map_err(|e| e.to_string())?;
            devices::write_atomic(&js, &j)
        });
        if let Err(e) = ok {
            eprintln!("nirudaw loopback-test: {e}");
            r.files.clear();
        }
    }
    if let Some(f) = &json_file {
        let j = serde_json::to_vec_pretty(&r).unwrap_or_default();
        if let Err(e) = devices::write_atomic(f, &j) {
            eprintln!("nirudaw loopback-test: {e}");
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
    } else if !o.progress {
        print!("{}", r.text());
    }
    r.exit_code()
}

fn usage(u: &str) -> i32 {
    eprintln!("nirudaw: {u}");
    2
}

fn progress(o: &Opts, text: &str) {
    if o.progress {
        println!("PROGRESS {text}");
        let _ = std::io::stdout().flush();
    }
}

/// A temporary folder that goes away.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The whole test.
pub fn run(o: &Opts) -> Report {
    let mut r = Report {
        version: env!("CARGO_PKG_VERSION").into(),
        when: project::stamp(),
        out: o.out,
        input: o.input,
        ..Default::default()
    };
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let root = Scratch(base.join(format!("nirudaw-loopback-{}", std::process::id())));
    if let Err(e) = prepare(&root.0) {
        r.error = e;
        r.finish();
        return r;
    }
    match test(o, &root.0, &mut r) {
        Ok(()) => {}
        Err(e) => r.error = e,
    }
    r.finish();
    r
}

/// The test's own config (a copy of the device settings, nothing that
/// talks to other programs) and project folder.
fn prepare(root: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(root);
    let conf = root.join("config");
    std::fs::create_dir_all(root.join("project").join("media"))
        .and_then(|_| std::fs::create_dir_all(&conf))
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let from = devices::config_dir();
    let _ = std::fs::copy(from.join("devices.json"), conf.join("devices.json"));
    let mut s = Settings::load();
    s.clock = "off".into();
    s.clock_in = "off".into();
    s.retro_secs = 0;
    std::env::set_var("NIRUDAW_CONFIG", &conf);
    std::env::set_var("NIRUDAW_NIRUVAULT", "none");
    std::env::set_var("NIRUDAW_MIDI", "none");
    std::env::set_var("NIRUDAW_CLOCK", "off");
    s.save()
}

fn track_id(e: &Engine, name: &str) -> Result<u32, String> {
    e.project
        .tracks
        .iter()
        .find(|t| t.name == name)
        .map(|t| t.id)
        .ok_or_else(|| format!("the test track {name} is missing"))
}

fn set(e: &mut Engine, id: u32, field: TrackField) {
    e.apply(Op::SetTrack { id, field }, None);
}

/// Routes for the mix (`src` None) or a DI to device outputs `outs`: the
/// cue pair to connect and the routes (a main output carries the mix
/// anyway).
fn routes_for(outs: &[u32], src: Option<u32>) -> (Option<(u32, u32)>, [Option<Route>; 2]) {
    let mut routes = [None; 2];
    let mut cue: Vec<u32> = Vec::new();
    for (k, &ch) in outs.iter().take(2).enumerate() {
        if ch < 2 {
            if src.is_some() {
                routes[k] = Some(Route { src, out: ch as u8 });
            }
        } else {
            cue.push(ch);
            routes[k] = Some(Route {
                src,
                out: 1 + cue.len() as u8,
            });
        }
    }
    let pair = cue.first().map(|a| (*a, cue.get(1).copied().unwrap_or(*a)));
    (pair, routes)
}

/// One recording pass from timeline sample `from`: until `to` (None: the
/// auto punch stops it), every engine tick in between.
fn pass(e: &mut Engine, from: i64, to: Option<i64>) -> Result<(), String> {
    e.locate(from as f64);
    e.record();
    if e.rec.is_none() {
        return Err("the recording did not start".into());
    }
    let t0 = Instant::now();
    loop {
        e.housekeeping();
        if e.rec.is_none() {
            return Ok(());
        }
        let stopping = e.rec.as_ref().is_some_and(|r| r.stopping);
        if let Some(to) = to {
            if !stopping && e.pos() >= to {
                e.stop();
            }
        }
        if t0.elapsed().as_secs_f64() > PASS_TIMEOUT {
            e.stop();
            e.finish_records(true);
            return Err("a recording pass did not end (is the device running?)".into());
        }
        if !e.audio.out.as_ref().is_some_and(|o| o.alive()) {
            return Err("the device stopped".into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Track `id` alone, rendered from timeline sample `s0` (left channel).
fn render_solo(e: &Engine, id: u32, s0: i64, frames: usize) -> Vec<f32> {
    render_with(e, e.project.clone(), id, s0, frames)
}

fn render_with(e: &Engine, mut p: Project, id: u32, s0: i64, frames: usize) -> Vec<f32> {
    for t in p.tracks.iter_mut() {
        let t = Arc::make_mut(t);
        t.mute = t.id != id;
        t.solo = false;
        t.arm = false;
    }
    crate::engine::host::render(&p, &e.dir, e.audio.rate() as f32, s0, frames, 512).0
}

fn ms(rate: u32, f: f64) -> f64 {
    f * 1000.0 / rate.max(1) as f64
}

/// A lag check: `got` against the reference over the window.
fn lag_check(
    name: &str,
    reference: &[f32],
    got: &[f32],
    rate: u32,
    what: &str,
) -> (Check, Option<(i64, f32, f32)>) {
    let w0 = (WINDOW.0 * rate as f64) as usize;
    let w1 = (WINDOW.1 * rate as f64) as usize;
    let max = (lb::SEARCH_SECS * rate as f64) as usize;
    let limit = format!("within {} frame", lb::ALIGN_FRAMES);
    if lb::peak_db(got) < lb::NO_SIGNAL_DB {
        return (
            Check::new(
                name,
                Verdict::Fail,
                "nothing recorded".into(),
                &limit,
                &format!("{what} came back silent"),
            ),
            None,
        );
    }
    match lb::align(reference, got, w0, w1, max) {
        None => (
            Check::new(
                name,
                Verdict::Fail,
                "not found".into(),
                &limit,
                &format!(
                    "{what} does not look like what was played (more than {:.0} ms off, or distorted)",
                    lb::SEARCH_SECS * 1000.0
                ),
            ),
            None,
        ),
        Some((lag, c, g)) => {
            let ok = lag.abs() <= lb::ALIGN_FRAMES;
            let note = if ok {
                String::new()
            } else {
                format!(
                    "{what} lands {} frames {}: the stored round trip is off by that much",
                    lag.abs(),
                    if lag > 0 { "late" } else { "early" }
                )
            };
            (
                Check::new(
                    name,
                    if ok { Verdict::Pass } else { Verdict::Fail },
                    format!("{lag:+} frames ({:+.3} ms)", ms(rate, lag as f64)),
                    &limit,
                    &note,
                ),
                Some((lag, c, g)),
            )
        }
    }
}

fn test(o: &Opts, root: &Path, r: &mut Report) -> Result<(), String> {
    let dir = root.join("project");
    progress(o, "Opening the device");
    let mut p = Project::new("LOOPBACK TEST");
    p.time.tempo[0].bpm = BPM;
    p.click.on = false;
    p.click.count_in = 0;
    p.click.pre_roll = false;
    p.click.smart = false;
    p.click.punch_pre = 1;
    p.click.punch_post = 1;
    let mut e = Engine::new(p, dir.clone());
    if let Some(id) = &o.device {
        if e.audio.device.as_ref().map(|d| &d.id) != Some(id) {
            e.open_audio(Some(DeviceChoice {
                id: id.clone(),
                rate: None,
                buffer: None,
                input: None,
            }));
        }
    }
    let rate = e.audio.rate();
    r.rate = rate;
    r.stored = e.audio.profile.as_ref().and_then(|p| p.latency);
    if let Some(d) = &e.audio.device {
        r.device = d.name.clone();
        r.backend = devices::backend_name(d.backend).into();
    }
    let (ins, outs) = {
        let Some(out) = e.audio.out.as_ref() else {
            return Err(format!("no audio device: {}", e.audio.line));
        };
        r.buffer = out.buffer_frames();
        r.backend = out.backend_name().to_string();
        if r.device.is_empty() {
            r.device = out.device().to_string();
        }
        let null = out.backend() == niruio::audio::Backend::Null;
        let want_null = devices::backend_from_env() == niruio::audio::Backend::Null
            || e.audio
                .device
                .as_ref()
                .is_some_and(|d| d.backend == niruio::audio::Backend::Null);
        if null && !want_null {
            return Err(format!("the device did not open ({})", e.audio.line));
        }
        (out.inputs().len() as u32, out.outputs().len() as u32)
    };
    if o.out >= outs {
        return Err(format!(
            "the device has no output {} ({outs} outputs)",
            o.out + 1
        ));
    }
    if o.input >= ins {
        return Err(format!(
            "the device has no input {} ({ins} inputs)",
            o.input + 1
        ));
    }
    let second = match o.second {
        Some((a, b)) if a < outs && b < ins && (a, b) != (o.out, o.input) => Some((a, b)),
        Some((a, b)) => {
            return Err(format!(
                "the second cable OUT {} -> IN {} is not on this device",
                a + 1,
                b + 1
            ))
        }
        None if !o.no_second && o.out + 1 < outs && o.input + 1 < ins => {
            Some((o.out + 1, o.input + 1))
        }
        None => None,
    };
    r.out2 = second.map(|s| s.0);
    r.input2 = second.map(|s| s.1);

    // ---- the round trip
    let old_cue = e.audio.profile.as_ref().and_then(|p| p.cue);
    let to = if o.out < 2 {
        o.out as usize
    } else {
        if !e
            .audio
            .out
            .as_ref()
            .is_some_and(|d| d.set_cue(Some((o.out, o.out))))
        {
            return Err(format!("output {} cannot be used here", o.out + 1));
        }
        2
    };
    let mut lat = Vec::new();
    let mut peaks = (0.0f32, 0.5f32);
    for k in 0..o.runs {
        progress(
            o,
            &format!("Measuring the round trip, {} of {}", k + 1, o.runs),
        );
        let m = Box::new(Measure {
            m: Measurer::new(rate),
            out: to,
            input: o.input as usize,
        });
        if e.audio.meas_tx.push(m).is_err() {
            return Err("the audio thread does not take the measurement".into());
        }
        let t0 = Instant::now();
        let m = loop {
            if let Some(m) = e.audio.meas_back.pop() {
                break m;
            }
            if t0.elapsed() > Duration::from_secs(10) {
                return Err("the measurement did not come back (is the device running?)".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let (g, t) = m.m.peaks();
        peaks = (peaks.0.max(g), t);
        lat.push(m.m.result());
    }
    if let Some(d) = e.audio.out.as_ref() {
        d.set_cue(old_cue);
    }
    r.latencies = lat.clone();
    let found: Vec<u32> = lat.iter().flatten().copied().collect();
    let level = lb::db(peaks.0 / peaks.1.max(1e-9));
    let clipped = peaks.0 >= lb::CLIP_PEAK;
    if found.is_empty() {
        r.no_signal = true;
        r.checks.push(Check::new(
            "LATENCY",
            Verdict::Fail,
            format!("no click came back in {} runs", o.runs),
            "a clear click every run",
            &format!(
                "connect OUT {} to IN {} with a cable and turn the input gain up (peak heard {:.0} dBFS)",
                o.out + 1,
                o.input + 1,
                lb::db(peaks.0)
            ),
        ));
        return Ok(());
    }
    let mut sorted = found.clone();
    sorted.sort_unstable();
    let median = sorted[sorted.len() / 2];
    let spread = sorted[sorted.len() - 1] - sorted[0];
    let all = found.len() == lat.len();
    r.checks.push(Check::new(
        "LATENCY",
        if !all || spread > lb::SPREAD_FRAMES {
            Verdict::Fail
        } else {
            Verdict::Pass
        },
        format!(
            "{median} frames ({:.2} ms), {} of {} runs, spread {spread}",
            ms(rate, median as f64),
            found.len(),
            lat.len()
        ),
        &format!("every run, spread <= {} frame", lb::SPREAD_FRAMES),
        if !all {
            "some runs heard no clear click: the level is too low or there is noise"
        } else if spread > lb::SPREAD_FRAMES {
            "the round trip changes from run to run (xruns, a busy machine, or a device that resyncs)"
        } else {
            ""
        },
    ));
    r.checks.push(Check::new(
        "LEVEL",
        if clipped {
            Verdict::Fail
        } else if level < lb::QUIET_DB {
            Verdict::Warn
        } else {
            Verdict::Pass
        },
        format!(
            "{level:+.1} dB through the cable, peak {:.1} dBFS",
            lb::db(peaks.0)
        ),
        &format!("above {:.0} dB, no clipping", lb::QUIET_DB),
        if clipped {
            "the input clips: turn the input gain down"
        } else if level < lb::QUIET_DB {
            "quiet: the tests work, but turn the input gain up for better numbers"
        } else {
            ""
        },
    ));
    let l = o.latency.unwrap_or(median);
    r.latency = Some(l);
    if let Some(p) = e.audio.profile.as_mut() {
        p.latency = Some(l);
    }

    // ---- the test project
    let frames = ((PASS_A_SECS + 1.0) * rate as f64) as usize;
    let sig = lb::test_noise(rate, frames, 0x5eed);
    crate::engine::media::write_wav_f32(&dir.join("media").join("source.wav"), rate, &[&sig])?;
    let mut add = vec![
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "SOURCE".into(),
            plugin: None,
            index: None,
        },
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "RETURN".into(),
            plugin: None,
            index: None,
        },
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "REAMP".into(),
            plugin: None,
            index: None,
        },
    ];
    if second.is_some() {
        add.push(Op::AddTrack {
            kind: TrackKind::Audio,
            name: "RETURN 2".into(),
            plugin: None,
            index: None,
        });
    }
    e.apply(Op::Batch { ops: add }, None);
    let src = track_id(&e, "SOURCE")?;
    let ret = track_id(&e, "RETURN")?;
    let ramp = track_id(&e, "REAMP")?;
    let ret2 = if second.is_some() {
        Some(track_id(&e, "RETURN 2")?)
    } else {
        None
    };
    let clip = Clip {
        id: 0,
        start: 0.0,
        name: "SOURCE".into(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames: frames as u64,
            takes: vec![AudioTake {
                file: "media/source.wav".into(),
                src: 0,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    };
    e.apply(Op::AddClip { track: src, clip }, None);
    for (id, input) in [(ret, o.input), (ramp, o.input)]
        .into_iter()
        .chain(ret2.zip(second.map(|s| s.1)))
    {
        set(
            &mut e,
            id,
            TrackField::Input(Input {
                audio: vec![input as u16],
            }),
        );
        set(&mut e, id, TrackField::Monitor(Monitor::Off));
    }
    if let Some(r2) = ret2 {
        set(&mut e, ret, TrackField::Group(Some(1)));
        set(&mut e, r2, TrackField::Group(Some(1)));
    }
    set(
        &mut e,
        ramp,
        TrackField::Reamp(Some(crate::model::Reamp {
            source: src,
            out: o.out as u16,
        })),
    );
    e.housekeeping();
    r.mix_delay = e.host.mix_delay as u32;
    let s = |secs: f64| (secs * rate as f64).round() as i64;
    let mix_outs: Vec<u32> = std::iter::once(o.out).chain(second.map(|s| s.0)).collect();
    let mix_routes = |e: &mut Engine| {
        let (cue, routes) = routes_for(&mix_outs, None);
        if let (Some(c), Some(d)) = (cue, e.audio.out.as_ref()) {
            d.set_cue(Some(c));
        }
        e.host.send(Cmd::Routes(routes));
    };
    let unroute = |e: &mut Engine| {
        e.host.send(Cmd::Routes([None; 2]));
        if let Some(d) = e.audio.out.as_ref() {
            d.set_cue(old_cue);
        }
    };

    // ---- pass A: through the mix
    progress(o, "Recording through the mix");
    for id in [ret].into_iter().chain(ret2) {
        set(&mut e, id, TrackField::Arm(true));
    }
    mix_routes(&mut e);
    let a = pass(&mut e, 0, Some(s(PASS_A_SECS)));
    unroute(&mut e);
    a?;
    progress(o, "Checking the recordings");
    let n = s(PASS_A_SECS) as usize;
    let got = render_solo(&e, ret, 0, n);
    let (c, found_a) = lag_check(
        "RECORD ALIGNMENT",
        &sig,
        &got,
        rate,
        "a recording through the mix",
    );
    r.checks.push(c);
    let gain = found_a.map(|f| f.2).unwrap_or(0.0);
    match found_a {
        Some((_, c, _)) => r.checks.push(Check::new(
            "POLARITY",
            if c < 0.0 { Verdict::Fail } else { Verdict::Pass },
            if c < 0.0 { "inverted".into() } else { "as played".into() },
            "as played",
            if c < 0.0 {
                "the signal comes back upside down: a cable, a patch bay or the interface flips the polarity"
            } else {
                ""
            },
        )),
        None => r.checks.push(Check::new(
            "POLARITY",
            Verdict::Skip,
            "-".into(),
            "as played",
            "no recording to check",
        )),
    }
    let mut group2 = false;
    match ret2 {
        None => r.checks.push(Check::new(
            "GROUP PHASE",
            Verdict::Skip,
            "-".into(),
            "the same frame",
            "one cable: a second cable from the next output to the next input checks grouped tracks",
        )),
        Some(r2) => {
            let got2 = render_solo(&e, r2, 0, n);
            let (s2o, s2i) = second.unwrap_or_default();
            if lb::peak_db(&got2) < lb::NO_SIGNAL_DB {
                r.checks.push(Check::new(
                    "GROUP PHASE",
                    Verdict::Skip,
                    "-".into(),
                    "the same frame",
                    &format!(
                        "nothing on IN {}: connect OUT {} to IN {} for the group check",
                        s2i + 1,
                        s2o + 1,
                        s2i + 1
                    ),
                ));
            } else {
                group2 = true;
                let w0 = s(WINDOW.0) as usize;
                let w1 = s(WINDOW.1) as usize;
                let max = s(lb::SEARCH_SECS) as usize;
                let starts = |id: u32| {
                    e.project
                        .track(id)
                        .and_then(|t| t.clips.first().map(|c| c.start))
                };
                let same_start = starts(ret) == starts(r2);
                match lb::align(&got, &got2, w0, w1, max) {
                    Some((lag, _, _)) => r.checks.push(Check::new(
                        "GROUP PHASE",
                        if lag == 0 && same_start {
                            Verdict::Pass
                        } else {
                            Verdict::Fail
                        },
                        format!("{lag:+} frames between IN {} and IN {}", o.input + 1, s2i + 1),
                        "the same frame",
                        if lag != 0 {
                            "two inputs recorded together do not line up"
                        } else if !same_start {
                            "the two clips start at different places"
                        } else {
                            ""
                        },
                    )),
                    None => r.checks.push(Check::new(
                        "GROUP PHASE",
                        Verdict::Fail,
                        "not found".into(),
                        "the same frame",
                        "the two inputs do not record the same signal",
                    )),
                }
            }
        }
    }

    // ---- pass B: the reamp DI
    progress(o, "Recording a reamp pass");
    for id in [ret].into_iter().chain(ret2) {
        set(&mut e, id, TrackField::Arm(false));
    }
    set(&mut e, src, TrackField::Mute(true));
    set(&mut e, ramp, TrackField::Arm(true));
    let b = pass(&mut e, 0, Some(s(PASS_B_SECS)));
    set(&mut e, ramp, TrackField::Arm(false));
    set(&mut e, src, TrackField::Mute(false));
    b?;
    let got_b = render_solo(&e, ramp, 0, s(PASS_B_SECS) as usize);
    let (c, _) = lag_check("REAMP ALIGNMENT", &sig, &got_b, rate, "the reamp return");
    r.checks.push(c);

    // ---- pass C: an auto punch into pass A's recording
    progress(o, "Recording an auto punch");
    e.apply(
        Op::SetPunch {
            range: Range {
                on: true,
                start: PUNCH.0,
                end: PUNCH.1,
            },
        },
        None,
    );
    let armed: Vec<u32> = [ret].into_iter().chain(ret2.filter(|_| group2)).collect();
    for id in &armed {
        set(&mut e, *id, TrackField::Arm(true));
    }
    // Only the source plays into the mix (the earlier recordings would
    // be heard too).
    set(&mut e, ramp, TrackField::Mute(true));
    if let Some(r2) = ret2.filter(|_| !group2) {
        set(&mut e, r2, TrackField::Mute(true));
    }
    mix_routes(&mut e);
    let c = pass(&mut e, 0, None);
    unroute(&mut e);
    c?;
    let tm = e.tempo();
    let pin = tm.beat_to_sample(PUNCH.0).round() as i64;
    let pout = tm.beat_to_sample(PUNCH.1).round() as i64;
    let comp_of = |id: u32| -> Option<(f64, Vec<(f64, usize)>)> {
        let t = e.project.track(id)?;
        let c = t.clips.iter().find(|c| {
            let (a, b) = crate::punch::extent(c, &tm);
            a <= pin && b >= pout && !c.comp.is_empty()
        })?;
        Some((tm.beat_to_sample(c.start), c.comp.clone()))
    };
    let want = [pin, pout];
    let placed = comp_of(ret).map(|(at, comp)| {
        let b: Vec<i64> = comp
            .iter()
            .skip(1)
            .map(|x| (at + x.0).round() as i64)
            .collect();
        b
    });
    match &placed {
        Some(b) if b.len() == 2 => {
            let off: Vec<i64> = b.iter().zip(want).map(|(x, w)| x - w).collect();
            let ok = off.iter().all(|d| d.abs() <= lb::ALIGN_FRAMES);
            r.checks.push(Check::new(
                "PUNCH PLACEMENT",
                if ok { Verdict::Pass } else { Verdict::Fail },
                format!("in {:+} frames, out {:+} frames", off[0], off[1]),
                &format!("within {} frame of the range", lb::ALIGN_FRAMES),
                if ok {
                    ""
                } else {
                    "the punch takes over somewhere else than the punch range"
                },
            ));
        }
        other => r.checks.push(Check::new(
            "PUNCH PLACEMENT",
            Verdict::Fail,
            format!(
                "{} boundaries",
                other.as_ref().map(|b| b.len()).unwrap_or(0)
            ),
            "a take from punch in to punch out",
            "the punch did not become a take over the range",
        )),
    }
    if group2 {
        if let Some(r2) = ret2 {
            let b2 = comp_of(r2).map(|(at, comp)| {
                comp.iter()
                    .skip(1)
                    .map(|x| (at + x.0).round() as i64)
                    .collect::<Vec<i64>>()
            });
            let ok = b2.is_some() && b2 == placed;
            r.checks.push(Check::new(
                "GROUP PUNCH",
                if ok { Verdict::Pass } else { Verdict::Fail },
                if ok {
                    "the same boundaries".into()
                } else {
                    "different boundaries".into()
                },
                "the same boundaries on both",
                if ok {
                    ""
                } else {
                    "a grouped punch must cut both tracks at the same frames"
                },
            ));
        }
    }
    // The comped recording against what was played, around the boundaries.
    let from = (pin - s(0.5)).max(0);
    let len = (pout + s(0.5) - from) as usize;
    // Rendered with linear crossfades: the same signal on both sides of a
    // boundary must then add up to itself, so whatever is left there is a
    // click, a gap or takes that do not line up.
    let mut lin = e.project.clone();
    if let Some(t) = lin.tracks.iter_mut().find(|t| t.id == ret) {
        let t = Arc::make_mut(t);
        for c in t.clips.iter_mut().filter(|c| c.comp.len() > 1) {
            let c = Arc::make_mut(c);
            crate::comp::upgrade(c);
            let bounds: Vec<(f64, f32)> = c
                .comp
                .iter()
                .skip(1)
                .map(|x| (x.0, crate::comp::xf_of(c, x.0).0))
                .collect();
            for (at, ms) in bounds {
                crate::comp::set_xf(c, at, ms, 0);
            }
        }
    }
    let got_c = render_with(&e, lin, ret, from, len);
    let reference: Vec<f32> = (0..len)
        .map(|k| sig.get(from as usize + k).copied().unwrap_or(0.0))
        .collect();
    let xf_ms = e
        .project
        .click
        .punch_xf
        .clamp(crate::comp::XF_MIN_MS, crate::comp::XF_MAX_MS) as f64;
    let half = s(xf_ms / 2000.0 + 0.003) as usize;
    if gain.abs() > 0.0 && lb::peak_db(&got_c) > lb::NO_SIGNAL_DB {
        let bs = [(pin - from) as usize, (pout - from) as usize];
        let (near, far) = lb::boundary_residual(&reference, &got_c, gain, 0, len, &bs, half);
        let ok = near <= far + lb::XF_RISE_DB || near <= lb::XF_FLOOR_DB;
        r.checks.push(Check::new(
            "CROSSFADES",
            if ok { Verdict::Pass } else { Verdict::Fail },
            format!("difference at the boundaries {near:.1} dB, elsewhere {far:.1} dB"),
            &format!(
                "at most {:.0} dB above elsewhere, or below {:.0} dB",
                lb::XF_RISE_DB,
                lb::XF_FLOOR_DB
            ),
            if ok {
                ""
            } else {
                "the punch boundaries click or dip: the takes do not line up"
            },
        ));
    } else {
        r.checks.push(Check::new(
            "CROSSFADES",
            Verdict::Skip,
            "-".into(),
            "-",
            "no aligned recording to compare with",
        ));
    }
    progress(o, "Done");
    e.stop();
    e.audio.out = None;
    Ok(())
}

// ---------------------------------------------------------------- the DAW side

/// The test as the DAW's engine runs it: a child process.
pub struct Running {
    child: std::process::Child,
    lines: mpsc::Receiver<String>,
    json: PathBuf,
    choice: Option<DeviceChoice>,
    started: Instant,
}

/// The engine's side of the test.
#[derive(Default)]
pub struct Side {
    running: Option<Running>,
    step: String,
    last: Option<Report>,
}

impl Side {
    pub fn running(&self) -> bool {
        self.running.is_some()
    }
}

/// The longest the child may take before it is stopped (s).
const CHILD_TIMEOUT: u64 = 180;

impl Engine {
    fn loopback_state(&self) -> LoopbackState {
        LoopbackState {
            running: self.loopback.running(),
            step: self.loopback.step.clone(),
            report: self.loopback.last.clone(),
            stored: self.audio.profile.as_ref().and_then(|p| p.latency),
            rate: self.audio.rate(),
        }
    }

    fn send_loopback(&mut self) {
        let st = self.loopback_state();
        self.broadcast(&FromEngine::Loopback { state: st });
    }

    pub(super) fn loopback_cmd(&mut self, cmd: LoopbackCmd) {
        match cmd {
            LoopbackCmd::Info => {}
            LoopbackCmd::UseLatency { frames } => {
                if let Some(p) = self.audio.profile.as_mut() {
                    p.latency = Some(frames);
                    self.remember_profile();
                    let ms = frames as f64 * 1000.0 / self.audio.rate().max(1) as f64;
                    self.message(
                        &format!(
                            "Round trip {frames} frames ({ms:.2} ms) stored: recordings move by it"
                        ),
                        false,
                    );
                } else {
                    self.message("No audio device to store it for", true);
                }
            }
            LoopbackCmd::Run { out, input, second } => self.loopback_start(out, input, second),
        }
        self.send_loopback();
    }

    fn loopback_start(&mut self, out: u32, input: u32, second: Option<(u32, u32)>) {
        if self.loopback.running() {
            return;
        }
        if self.rec.is_some() || self.live_rec.is_some() {
            return self.message("Stop recording first", true);
        }
        if self.show {
            return self.message("Show mode is on: no loopback test now", true);
        }
        let Some(dev) = self.audio.device.clone() else {
            return self.message("No audio device to test", true);
        };
        if self.audio.out.is_none() {
            return self.message("No audio device to test", true);
        }
        let choice = Some(DeviceChoice {
            id: dev.id.clone(),
            rate: Some(self.audio.rate()),
            buffer: self.audio.profile.as_ref().map(|p| p.buffer),
            input: None,
        });
        let json =
            std::env::temp_dir().join(format!("nirudaw-loopback-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&json);
        let exe = match std::env::current_exe() {
            Ok(x) => x,
            Err(e) => return self.message(&format!("loopback test: {e}"), true),
        };
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("loopback-test")
            .args(["--device", &dev.id])
            .args(["--out", &(out + 1).to_string()])
            .args(["--in", &(input + 1).to_string()])
            .args(["--json-file", &json.display().to_string()])
            .arg("--progress")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped());
        match second {
            Some((a, b)) => {
                cmd.args(["--second", &format!("{},{}", a + 1, b + 1)]);
            }
            None => {
                cmd.arg("--one-cable");
            }
        }
        // The device is the test's for a while.
        if self.playing() {
            self.stop();
        }
        self.flush_states();
        self.audio.out = None;
        self.host.collect();
        self.finish_records(true);
        let (host, _rt) = pair(48_000.0, None);
        self.host = host;
        self.audio.line = "the loopback test has the device".into();
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.open_audio(choice);
                return self.message(&format!("loopback test: {e}"), true);
            }
        };
        let (tx, rx) = mpsc::channel();
        if let Some(so) = child.stdout.take() {
            std::thread::spawn(move || {
                for l in std::io::BufReader::new(so).lines().map_while(Result::ok) {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
            });
        }
        self.loopback.step = "Starting".into();
        self.loopback.running = Some(Running {
            child,
            lines: rx,
            json,
            choice,
            started: Instant::now(),
        });
        self.message(
            "Loopback test: the device is the test's for about half a minute",
            false,
        );
    }

    /// Progress and the end of the test (every engine tick).
    pub(super) fn loopback_tick(&mut self) {
        let Some(run) = self.loopback.running.as_mut() else {
            return;
        };
        let mut step = None;
        while let Ok(l) = run.lines.try_recv() {
            if let Some(s) = l.strip_prefix("PROGRESS ") {
                step = Some(s.to_string());
            }
        }
        let late = run.started.elapsed() > Duration::from_secs(CHILD_TIMEOUT);
        if late {
            let _ = run.child.kill();
        }
        let done = matches!(run.child.try_wait(), Ok(Some(_)) | Err(_));
        if let Some(s) = step {
            self.loopback.step = s;
            if !done {
                self.send_loopback();
            }
        }
        if !done {
            return;
        }
        let Some(mut run) = self.loopback.running.take() else {
            return;
        };
        let _ = run.child.wait();
        self.open_audio(run.choice.take());
        let report: Option<Report> = std::fs::read(&run.json)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let _ = std::fs::remove_file(&run.json);
        self.loopback.step.clear();
        match &report {
            Some(r) if r.pass => self.message("Loopback test: PASS", false),
            Some(r) if !r.error.is_empty() => {
                let e = r.error.clone();
                self.message(&format!("Loopback test: {e}"), true)
            }
            Some(_) => self.message("Loopback test: FAIL (see the report)", true),
            None if late => self.message("Loopback test: it took too long and was stopped", true),
            None => self.message("Loopback test: it ended without a report", true),
        }
        self.loopback.last = report;
        self.send_status(None);
        self.send_loopback();
    }

    /// The messages that wait while the test has the device.
    pub(super) fn loopback_blocks(&self, m: &ToEngine) -> bool {
        self.loopback.running()
            && matches!(
                m,
                ToEngine::Transport { .. }
                    | ToEngine::MeasureLatency { .. }
                    | ToEngine::OpenDevice { .. }
                    | ToEngine::TestTone { .. }
                    | ToEngine::Reamp { .. }
            )
    }

    /// A reamp track for DI track `di` (`ToEngine::Reamp`).
    pub(super) fn make_reamp(&mut self, di: u32, out: u16, input: u16) {
        let Some(t) = self.project.track(di).cloned() else {
            return self.message("Reamp: no such track", true);
        };
        if t.kind != TrackKind::Audio {
            return self.message("Reamp: the DI must be an audio track", true);
        }
        if let Some(o) = self.audio.out.as_ref() {
            if out as usize >= o.outputs().len() || input as usize >= o.inputs().len() {
                return self.message("Reamp: the device has no such output or input", true);
            }
        }
        let id = self.project.next_id + 1;
        let index = self.project.track_index(di).map(|i| i + 1);
        let g = t.x.group.unwrap_or_else(|| {
            crate::groups::groups(&self.project)
                .last()
                .copied()
                .unwrap_or(0)
                + 1
        });
        let name = format!("{} REAMP", t.name);
        let mut ops = vec![
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.clone(),
                plugin: None,
                index,
            },
            Op::SetTrack {
                id,
                field: TrackField::Input(Input { audio: vec![input] }),
            },
            Op::SetTrack {
                id,
                field: TrackField::Color(t.color),
            },
            Op::SetTrack {
                id,
                field: TrackField::Reamp(Some(crate::model::Reamp { source: di, out })),
            },
            Op::SetTrack {
                id,
                field: TrackField::Group(Some(g)),
            },
        ];
        if t.x.group.is_none() {
            ops.push(Op::SetTrack {
                id: di,
                field: TrackField::Group(Some(g)),
            });
        }
        if t.arm {
            ops.push(Op::SetTrack {
                id: di,
                field: TrackField::Arm(false),
            });
        }
        ops.push(Op::SetTrack {
            id,
            field: TrackField::Arm(true),
        });
        if !self.apply(Op::Batch { ops }, None) {
            return;
        }
        let measured = self
            .audio
            .profile
            .as_ref()
            .and_then(|p| p.latency)
            .is_some();
        self.message(
            &if measured {
                format!(
                    "{name}: press REC to reamp (the DI goes out on OUT {}, IN {} records; mute {} to hear only the amp)",
                    out + 1,
                    input + 1,
                    t.name
                )
            } else {
                format!(
                    "{name} is armed, but no round trip was measured: run the loopback test first (Settings > DEVICE > LOOPBACK TEST) or the return lands late"
                )
            },
            !measured,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_take_the_cue_pair_only_for_other_outputs() {
        let (c, r) = routes_for(&[0, 1], None);
        assert_eq!(c, None);
        assert_eq!(r, [None, None]);
        let (c, r) = routes_for(&[0], Some(7));
        assert_eq!(c, None);
        assert_eq!(
            r[0],
            Some(Route {
                src: Some(7),
                out: 0
            })
        );
        let (c, r) = routes_for(&[4, 5], None);
        assert_eq!(c, Some((4, 5)));
        assert_eq!(r[0].unwrap().out, 2);
        assert_eq!(r[1].unwrap().out, 3);
        let (c, r) = routes_for(&[6], Some(1));
        assert_eq!(c, Some((6, 6)));
        assert_eq!(
            r,
            [
                Some(Route {
                    src: Some(1),
                    out: 2
                }),
                None
            ]
        );
    }
}
