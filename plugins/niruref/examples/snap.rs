//! Pictures of the editor for checking the layout:
//!   cargo run -p niruref --example snap -- THEME OUT.png [SCALE] [MENU|-] [empty]
//! A made-up reference (a dark, dense master: drone, distorted chords and
//! drums) is written to a temporary folder and loaded, and a made-up mix
//! with less low end and a narrower image plays for twelve seconds, so the
//! displays show real measurements. `empty` loads no reference.
use niruaudio::dsp::Noise;
use niruaudio::plugin::{Context, Plugin, Transport};
use niruref::NiruRef;
use std::f32::consts::TAU;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// A dark master: low drone, a noisy distorted layer, kick and snare.
/// `lows` scales the low end, `width` the side signal, `air` the hiss.
pub fn song(
    rate: f32,
    secs: f32,
    lows: f32,
    width: f32,
    air: f32,
    seed: u32,
) -> (Vec<f32>, Vec<f32>) {
    let n = (rate * secs) as usize;
    let mut noise = Noise::new(seed);
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let (mut lp1, mut lp2, mut hp) = (0.0f32, 0.0f32, 0.0f32);
    for i in 0..n {
        let t = i as f32 / rate;
        let beat = t * 2.0; // 120 BPM
        let bt = beat.fract() / 2.0;
        let kick = (-bt / 0.12).exp() * (TAU * (48.0 + 90.0 * (-bt / 0.02).exp()) * bt).sin();
        let st = ((beat + 1.0) % 2.0) / 2.0;
        let a = noise.next();
        let b = noise.next();
        lp1 += 0.15 * (a - lp1);
        lp2 += 0.15 * (b - lp2);
        hp = 0.7 * (hp + a - lp1);
        let snare = if beat % 2.0 >= 1.0 {
            (-st / 0.08).exp() * hp
        } else {
            0.0
        };
        let drone = (TAU * 41.2 * t).sin() * 0.5 + (TAU * 82.4 * t).sin() * 0.2;
        let chord = ((TAU * 110.0 * t).sin() + (TAU * 164.8 * t).sin()) * 1.8;
        let dist = chord.tanh() * 0.25;
        let m = lows * (0.5 * kick + 0.35 * drone) + dist + 0.35 * snare + 0.04 * air * hp;
        let s = width * (0.12 * (lp1 - lp2) + 0.08 * hp);
        l[i] = 0.7 * (m + s);
        r[i] = 0.7 * (m - s);
    }
    (l, r)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("niruref.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let menu = a.get(3).map(String::as_str).filter(|m| *m != "-");
    let empty = a.get(4).map(String::as_str) == Some("empty");
    let which = std::env::var("NIRUAUDIO_SNAP_PRESET")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(5);

    let shared = niruaudio::plugin::new_shared::<NiruRef>();
    let presets = NiruRef::factory_presets();
    let p = niruaudio::preset::parse_preset(
        NiruRef::params(),
        presets[which.min(presets.len() - 1)],
        true,
    );
    shared.apply(&p.values, &p.name, false);
    let dir = std::env::temp_dir().join(format!("niruref-snap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    if !empty {
        let (l, r) = song(44100.0, 30.0, 1.5, 2.2, 2.0, 11);
        let file = dir.join("Funeral Bells Master.wav");
        std::fs::write(&file, niruaudio::wav::write(44100, 24, false, &[l, r])).expect("wav");
        shared.set_string(0, &file.to_string_lossy());
    }
    let sr = 48000.0;
    let mut dsp = NiruRef::new(sr, 512, shared.clone());
    for _ in 0..500 {
        if empty || dsp.has_reference() {
            break;
        }
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        let ctx = Context {
            transport: Transport::default(),
            shared: &shared,
            sample_rate: sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        dsp.process(&shared.snapshot(), &ctx, &mut l, &mut r);
        std::thread::sleep(Duration::from_millis(10));
    }
    let (ml, mr) = song(sr, 12.0, 0.8, 0.5, 0.8, 5);
    let values = shared.snapshot();
    for (k, (cl, cr)) in ml.chunks(512).zip(mr.chunks(512)).enumerate() {
        let (mut l, mut r) = (cl.to_vec(), cr.to_vec());
        let ctx = Context {
            transport: Transport {
                playing: true,
                tempo: 120.0,
                beats: Some(k as f64 * 512.0 / sr as f64 * 2.0),
                ..Default::default()
            },
            shared: &shared,
            sample_rate: sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        dsp.process(&values, &ctx, &mut l, &mut r);
    }
    let m = &shared.meters;
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruRef>(),
        NiruRef::info(),
        NiruRef::params(),
        presets,
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    let mut spent = Duration::ZERO;
    for _ in 0..40 {
        m.activity.fetch_add(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(20));
        let t = std::time::Instant::now();
        ed.tick();
        spent += t.elapsed();
    }
    eprintln!(
        "a frame takes {:.2} ms",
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
