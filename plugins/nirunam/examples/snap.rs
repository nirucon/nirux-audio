//! Pictures of the editor for checking the layout:
//!   cargo run -p nirunam --example snap -- THEME OUT.png [SCALE] [MENU] [empty]
//! A demo model (a standard WaveNet with made-up weights) and a demo cabinet
//! are loaded so the display shows a real state; `empty` shows none.
use niruaudio::plugin::{Context, Plugin, Transport};
use nirunam::NiruNam;
use std::sync::atomic::Ordering;
use std::time::Duration;

const STANDARD: &str = r#"{"layers": [
  {"input_size": 1, "condition_size": 1, "head_size": 8, "channels": 16, "kernel_size": 3,
   "dilations": [1, 2, 4, 8, 16, 32, 64, 128, 256, 512], "activation": "Tanh", "gated": false, "head_bias": false},
  {"input_size": 16, "condition_size": 1, "head_size": 1, "channels": 8, "kernel_size": 3,
   "dilations": [1, 2, 4, 8, 16, 32, 64, 128, 256, 512], "activation": "Tanh", "gated": false, "head_bias": true}],
  "head": null, "head_scale": 0.02}"#;

fn demo_files(dir: &std::path::Path) -> (String, String) {
    std::fs::create_dir_all(dir).expect("temp dir");
    let mut noise = niruaudio::dsp::Noise::new(11);
    let weights: Vec<String> = (0..13802)
        .map(|_| format!("{:.5}", noise.next() * 0.3))
        .collect();
    let model = dir.join("Demo Amp Standard.nam");
    std::fs::write(
        &model,
        format!(
            r#"{{"version": "0.5.4", "architecture": "WaveNet", "config": {STANDARD}, "weights": [{}],
                "sample_rate": 48000, "metadata": {{"loudness": -21.3, "name": "Demo"}}}}"#,
            weights.join(",")
        ),
    )
    .expect("model");
    let ir: Vec<f32> = (0..9600)
        .map(|k| {
            let t = k as f32 / 48000.0;
            noise.next() * (-t / 0.025).exp() * if k < 30 { 2.0 } else { 1.0 }
        })
        .collect();
    let cab = dir.join("Demo 4x12 Cab.wav");
    std::fs::write(
        &cab,
        nirunam::wav::write(48000, 24, false, &[ir.clone(), ir]),
    )
    .expect("cab");
    (
        model.to_string_lossy().into_owned(),
        cab.to_string_lossy().into_owned(),
    )
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirunam.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let menu = a.get(3).map(String::as_str).filter(|m| *m != "-");
    let empty = a.get(4).map(String::as_str) == Some("empty");

    let shared = niruaudio::plugin::new_shared::<NiruNam>();
    let presets = NiruNam::factory_presets();
    let p = niruaudio::preset::parse_preset(NiruNam::params(), presets[2], true);
    shared.apply(&p.values, &p.name, false);
    let dir = std::env::temp_dir().join(format!("nirunam-snap-{}", std::process::id()));
    if !empty {
        let (model, cab) = demo_files(&dir);
        shared.set_string(0, &model);
        shared.set_string(1, &cab);
    }
    let mut dsp = NiruNam::new(48000.0, 512, shared.clone());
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
    let mut k = 0;
    while k < 200 || (!empty && (!dsp.has_model() || !dsp.has_ir()) && k < 4000) {
        let mut l: Vec<f32> = (0..512)
            .map(|i| {
                let t = (k * 512 + i) as f32 / 48000.0;
                0.2 * (std::f32::consts::TAU * 110.0 * t).sin() + 0.05 * noise.next()
            })
            .collect();
        let mut r = l.clone();
        dsp.process(&values, &ctx, &mut l, &mut r);
        k += 1;
        if !dsp.has_model() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let m = &shared.meters;
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruNam>(),
        NiruNam::info(),
        NiruNam::params(),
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
        std::thread::sleep(Duration::from_millis(33));
        let t = std::time::Instant::now();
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
