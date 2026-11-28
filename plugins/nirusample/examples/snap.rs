//! Pictures of the editor for checking the layout:
//!   cargo run -p nirusample --example snap -- THEME OUT.png [SCALE] [MENU|-] [empty]
//! A demo sample (made here: struck metal over a low drone) is written to a
//! temporary library and loaded, and a few notes play so the display shows
//! the waveform, the markers and the playheads. NIRUAUDIO_SNAP_PRESET=N
//! picks the factory preset (default 1); `empty` shows no sample.
use niruaudio::plugin::{Context, Note, NoteKind, Plugin, Transport};
use nirusample::params::{MODE, M_SLICE, SLICE_KEY};
use nirusample::NiruSample;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Seven seconds of struck metal (inharmonic partials) over a low drone.
fn demo_sample(path: &std::path::Path) {
    let rate = 44100.0f32;
    let n = (rate * 7.0) as usize;
    let mut noise = niruaudio::dsp::Noise::new(7);
    let hits = [0.15f32, 0.9, 1.4, 2.35, 2.6, 3.5, 4.4, 4.75, 5.6, 6.3];
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / rate;
        lp += 0.02 * (noise.next() - lp);
        let drone = 0.25 * (std::f32::consts::TAU * 55.0 * t).sin() * (0.6 + 0.4 * (t * 0.7).sin())
            + 0.8 * lp;
        l[i] = drone;
        r[i] = drone * 0.9;
    }
    for (k, &h) in hits.iter().enumerate() {
        let base = 180.0 + 97.0 * k as f32;
        let at = (h * rate) as usize;
        for i in at..n.min(at + (rate * 1.2) as usize) {
            let t = (i - at) as f32 / rate;
            let env = (-t / 0.18).exp();
            let mut v = 0.0;
            for (m, ratio) in [1.0f32, 2.76, 5.4, 8.93].iter().enumerate() {
                v += (std::f32::consts::TAU * base * ratio * t).sin() / (m as f32 + 1.0);
            }
            let click = if t < 0.003 { noise.next() } else { 0.0 };
            l[i] += 0.5 * env * v + 0.4 * click;
            r[i] += 0.45 * env * v + 0.4 * click;
        }
    }
    std::fs::write(path, nirusample::wav::write(44100, 24, false, &[l, r])).expect("demo wav");
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirusample.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let menu = a.get(3).map(String::as_str).filter(|m| *m != "-");
    let empty = a.get(4).map(String::as_str) == Some("empty");
    let which = std::env::var("NIRUAUDIO_SNAP_PRESET")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);

    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let presets = NiruSample::factory_presets();
    let p = niruaudio::preset::parse_preset(
        NiruSample::params(),
        presets[which.min(presets.len() - 1)],
        true,
    );
    shared.apply(&p.values, &p.name, false);
    let dir = std::env::temp_dir()
        .join(format!("nirusample-snap-{}", std::process::id()))
        .join("samples");
    std::fs::create_dir_all(&dir).expect("temp dir");
    if !empty {
        let file = dir.join("Demo Struck Metal.wav");
        demo_sample(&file);
        shared.set_string(0, &file.to_string_lossy());
    }
    let mut dsp = NiruSample::new(48000.0, 512, shared.clone());
    let values = shared.snapshot();
    let slice = values[MODE] as usize == M_SLICE;
    let keys: Vec<u8> = if slice {
        vec![SLICE_KEY + 1, SLICE_KEY + 4]
    } else {
        vec![48, 55, 60]
    };
    let mut k = 0;
    let mut started = None;
    while k < 4000 {
        let mut notes = Vec::new();
        if started.is_none() && (empty || dsp.has_sample()) {
            started = Some(k);
            for &key in &keys {
                notes.push(Note {
                    offset: 0,
                    kind: NoteKind::On { key, velocity: 0.9 },
                    channel: 0,
                });
            }
        }
        let ctx = Context {
            transport: Transport {
                playing: true,
                tempo: 120.0,
                ..Default::default()
            },
            shared: &shared,
            sample_rate: 48000.0,
            notes: &notes,
            block_offset: 0,
            sidechain: None,
        };
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        dsp.process(&values, &ctx, &mut l, &mut r);
        k += 1;
        match started {
            Some(s) if k - s > 120 => break,
            None => std::thread::sleep(Duration::from_millis(1)),
            _ => {}
        }
    }
    let m = &shared.meters;
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruSample>(),
        NiruSample::info(),
        NiruSample::params(),
        presets,
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    let mut spent = Duration::ZERO;
    let mut first = Duration::ZERO;
    for k in 0..40 {
        m.activity.fetch_add(1, Ordering::Relaxed);
        // Move the playheads a little, as when playing.
        for h in 0..3 {
            let slot = &shared.scope[nirusample::sample::S_HEADS + h];
            let v = slot.get();
            if v >= 0.0 {
                slot.set((v + 0.002 * (k % 3) as f32).min(1.0));
            }
        }
        std::thread::sleep(Duration::from_millis(33));
        let t = std::time::Instant::now();
        ed.tick();
        if k == 0 {
            first = t.elapsed();
        } else {
            spent += t.elapsed();
        }
    }
    eprintln!(
        "the first frame takes {:.2} ms, a moving frame {:.2} ms",
        first.as_secs_f64() * 1000.0,
        spent.as_secs_f64() * 1000.0 / 39.0
    );
    if let Some(menu) = menu {
        ed.preview_menu(menu);
        for _ in 0..12 {
            m.activity.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(40));
            ed.tick();
        }
    }
    ed.pixmap().save_png(out).expect("png");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap_or(&dir));
    println!("{out}");
}
