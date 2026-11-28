//! Pictures of the editor for checking the layout:
//!   cargo run -p niruspace --example snap -- THEME OUT.png [SCALE] [MENU|-] [STATE]
//! A demo impulse response (a made-up stairwell, written to a temporary
//! folder) is loaded so the display shows a real state. STATE shows the
//! capture screen as it looks during a capture: warn, countdown, sweep,
//! work or builtin (a built-in space instead of the file).
use niruaudio::plugin::{Context, Plugin, Transport};
use niruspace::engine::*;
use niruspace::params::*;
use niruspace::NiruSpace;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn demo_ir(dir: &std::path::Path) -> String {
    std::fs::create_dir_all(dir).expect("temp dir");
    let rate = 48000.0;
    let n = (2.8 * rate) as usize;
    let mut noise = niruaudio::dsp::Noise::new(11);
    let ch: Vec<Vec<f32>> = (0..2)
        .map(|c| {
            let mut lp = 0.0f32;
            (0..n)
                .map(|k| {
                    let t = k as f32 / rate;
                    lp += 0.3 * (noise.next() - lp);
                    let flutter = if (k + c * 37) % 830 < 6 { 2.5 } else { 0.0 };
                    let onset = (t / 0.012).min(1.0);
                    let direct = if k == 220 + c * 9 { 6.0 } else { 0.0 };
                    direct + (lp + flutter * 0.2) * onset * (-t * 6.9 / 2.1).exp()
                })
                .collect()
        })
        .collect();
    let path = dir.join("Demo Stairwell.wav");
    std::fs::write(&path, niruspace::wav::write(48000, 24, false, &ch)).expect("ir");
    path.to_string_lossy().into_owned()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("niruspace.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let menu = a.get(3).map(String::as_str).filter(|m| *m != "-");
    let state = a.get(4).map(String::as_str).unwrap_or("");

    let shared = niruaudio::plugin::new_shared::<NiruSpace>();
    let presets = NiruSpace::factory_presets();
    let p = niruaudio::preset::parse_preset(NiruSpace::params(), presets[1], true);
    shared.apply(&p.values, &p.name, false);
    let dir = std::env::temp_dir().join(format!("niruspace-snap-{}", std::process::id()));
    if state != "builtin" {
        let ir = demo_ir(&dir);
        shared.set(SPACE, 0.0);
        shared.set(PREDELAY, 24.0);
        shared.set_string(0, &ir);
    }
    let mut dsp = NiruSpace::new(48000.0, 512, shared.clone());
    let ctx = Context {
        transport: Transport {
            playing: true,
            tempo: 120.0,
            ..Default::default()
        },
        shared: &shared,
        sample_rate: 48000.0,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    let values = shared.snapshot();
    let mut noise = niruaudio::dsp::Noise::new(3);
    let t = Instant::now();
    let mut k = 0;
    while k < 200 || (!dsp.has_ir() && t.elapsed() < Duration::from_secs(20)) {
        let mut l: Vec<f32> = (0..512)
            .map(|i| {
                let t = (k * 512 + i) as f32 / 48000.0;
                0.2 * (std::f32::consts::TAU * 110.0 * t).sin() + 0.05 * noise.next()
            })
            .collect();
        let mut r = l.clone();
        dsp.process(&values, &ctx, &mut l, &mut r);
        k += 1;
        if !dsp.has_ir() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    // Let the loader finish its display data.
    std::thread::sleep(Duration::from_millis(100));
    let sc = &shared.scope;
    match state {
        "warn" => sc[S_CAP].set(CAP_WARN),
        "countdown" => {
            sc[S_CAP].set(CAP_COUNTDOWN);
            sc[S_COUNT].set(2.0);
        }
        "sweep" => {
            sc[S_CAP].set(CAP_SWEEP);
            sc[S_PROG].set(0.42);
            sc[S_PEAK].set(-17.3);
        }
        "work" => sc[S_CAP].set(CAP_WORK),
        _ => {}
    }
    let m = &shared.meters;
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruSpace>(),
        NiruSpace::info(),
        NiruSpace::params(),
        presets,
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    let mut spent = Duration::ZERO;
    for k in 0..40 {
        m.activity.fetch_add(1, Ordering::Relaxed);
        let lvl = niruaudio::dsp::db_to_gain(-20.0 + 6.0 * ((k as f32) * 0.7).sin());
        for c in 0..2 {
            m.in_rms[c].set(lvl);
            m.out_rms[c].set(lvl * 0.8);
        }
        m.reduction.set(3.0 + 2.0 * ((k as f32) * 0.5).sin());
        std::thread::sleep(Duration::from_millis(33));
        let t = Instant::now();
        ed.tick();
        spent += t.elapsed();
    }
    eprintln!(
        "a moving frame takes {:.2} ms",
        spent.as_secs_f64() * 1000.0 / 40.0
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
    let _ = std::fs::remove_dir_all(&dir);
    println!("{out}");
}
