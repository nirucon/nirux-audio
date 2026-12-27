//! Pictures of the editor for checking the layout:
//!   cargo run -p nirurack --example snap -- THEME OUT.png [SCALE] [VIEW] [PRESET]
//! VIEW: `rack` (the default), `browser`, `search:WORDS`, `t3k` (the ADD
//! FROM TONE3000 tab) or `starred`. PRESET: a factory preset's name
//! (default "Vocal Vintage"). Units come from the packs in
//! $XDG_DATA_HOME/nirux-audio/packs, as in the plugin.
use niruaudio::plugin::{Context, Plugin, Transport};
use nirurack::engine::SC_BROWSE;
use nirurack::ui::{self, Tab};
use nirurack::NiruRack;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirurack.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let view = a.get(3).map(String::as_str).unwrap_or("rack");
    let preset = a.get(4).map(String::as_str).unwrap_or("Vocal Vintage");

    let shared = niruaudio::plugin::new_shared::<NiruRack>();
    let presets = NiruRack::factory_presets();
    let p = presets
        .iter()
        .map(|t| niruaudio::preset::parse_preset(NiruRack::params(), t, true))
        .find(|p| p.name.eq_ignore_ascii_case(preset))
        .unwrap_or_else(|| panic!("no preset {preset}"));
    shared.apply(&p.values, &p.name, false);
    for (k, v) in p.strings.iter() {
        if let Some(i) = NiruRack::strings().iter().position(|s| s == k) {
            shared.set_string(i, v);
        }
    }
    let mut dsp = NiruRack::new(48000.0, 512, shared.clone());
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
    for k in 0..400 {
        let mut l: Vec<f32> = (0..512)
            .map(|i| {
                let t = (k * 512 + i) as f32 / 48000.0;
                0.2 * (std::f32::consts::TAU * 110.0 * t).sin() + 0.05 * noise.next()
            })
            .collect();
        let mut r = l.clone();
        dsp.process(&values, &ctx, &mut l, &mut r);
    }
    match view {
        "browser" => {
            ui::preview_browser(Tab::All, "");
            shared.scope[SC_BROWSE].set(1.0);
        }
        "starred" => {
            ui::preview_browser(Tab::Starred, "");
            shared.scope[SC_BROWSE].set(2.0);
        }
        "t3k" => {
            ui::preview_browser(Tab::Tone3000, "1176");
            shared.scope[SC_BROWSE].set(1.0);
            nirurack::t3k::check(false);
            std::thread::sleep(Duration::from_millis(500));
        }
        v if v.starts_with("search:") => {
            ui::preview_browser(Tab::All, &v["search:".len()..]);
            shared.scope[SC_BROWSE].set(1.0);
        }
        _ => {}
    }
    let m = &shared.meters;
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruRack>(),
        NiruRack::info(),
        NiruRack::params(),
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
            m.out_rms[c].set(lvl * 0.9);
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
    ed.pixmap().save_png(out).expect("png");
    println!("{out}");
}
