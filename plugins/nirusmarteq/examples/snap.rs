//! Pictures of the editor for checking the layout:
//!   cargo run -p nirusmarteq --example snap -- THEME OUT.png [SCALE] [MENU]
//!   cargo run -p nirusmarteq --example snap -- THEME OUT.png SCALE --learned
//! With --learned the picture shows a proposal for a synthetic guitar with
//! mud at 250 Hz and a ringing peak at 3.1 kHz (no recordings).
use nirusmarteq::{analysis, learn, params, targets, testkit, NiruSmartEq};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirusmarteq.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    if !a.iter().any(|x| x == "--learned") {
        niruaudio::devtools::snap::<NiruSmartEq>(
            theme,
            Path::new(out),
            scale,
            a.get(3).map(String::as_str),
        );
        return;
    }
    use niruaudio::plugin::Plugin;
    let shared = niruaudio::plugin::new_shared::<NiruSmartEq>();
    shared.set(params::ROLE, targets::ROLE_GUITAR as f32);
    shared.set(params::STYLE, targets::STYLE_BLACK_METAL as f32);
    let c = targets::builtin_curve(targets::ROLE_GUITAR, targets::STYLE_NEUTRAL);
    let mut x = testkit::shaped(48000.0, 12.0, 7, -18.0, |f| {
        targets::curve_at(&c, f) + testkit::bump(f, 250.0, 8.0, 0.5)
    });
    testkit::add_sine(&mut x, 48000.0, 3100.0, -26.0);
    let (spec, secs) = analysis::analyse(&x, 48000.0);
    learn::learned(&shared, spec, secs);
    shared.set(params::AMOUNT, 80.0);
    let _dsp = NiruSmartEq::new(48000.0, 512, shared.clone());
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruSmartEq>(),
        NiruSmartEq::info(),
        NiruSmartEq::params(),
        NiruSmartEq::factory_presets(),
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(33));
        ed.tick();
    }
    ed.pixmap().save_png(out).expect("png");
    println!("{out}");
}
