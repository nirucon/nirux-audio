//! Pictures of NIRUTRIGGER's editor with real hits in the view, without a
//! window (synthetic drums from the testkit, no samples):
//!   cargo run -p nirutrigger --example shots --features niruaudio/snap -- OUTDIR [THEME] [SCALE]
//! Writes simple-kick.png (DOOM KICK SUB on a kick track, SIMPLE),
//! advanced-conga.png (CONGA SPLIT 3 after AUTO 3, ADVANCED) and
//! simple-conga.png. Use a private XDG_CONFIG_HOME: the editor reads its
//! settings there.
use niruaudio::plugin::{load_state, new_shared, Context, Plugin, Transport};
use nirutrigger::api::*;
use nirutrigger::testkit::{self, Drum};
use nirutrigger::NiruTrigger;
use std::path::Path;

const SR: f32 = 48000.0;

fn shot(dir: &Path, name: &str, theme: &str, scale: f32, setup: &Setup, track: &[f32], page: f32) {
    let shared = new_shared::<NiruTrigger>();
    assert!(load_state::<NiruTrigger>(&shared, &setup.to_state()));
    let mut p = NiruTrigger::new(SR, 512, shared.clone());
    // Let the loader settle (no samples here, but the same path).
    std::thread::sleep(std::time::Duration::from_millis(60));
    let values = shared.snapshot();
    let mut i = 0;
    while i + 512 <= track.len() {
        let ctx = Context {
            transport: Transport {
                playing: true,
                tempo: 100.0,
                ..Default::default()
            },
            shared: &shared,
            sample_rate: SR,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let mut l = track[i..i + 512].to_vec();
        let mut r = l.clone();
        p.process(&values, &ctx, &mut l, &mut r);
        i += 512;
    }
    let spec = niruaudio::plugin::editor_spec::<NiruTrigger>();
    if let Some(a) = shared.scope.get(spec.page_slot) {
        a.set(page);
    }
    // The selected slot follows the page (two pages a slot).
    if let Some(a) = shared.scope.get(1) {
        a.set((page / 2.0).floor());
    }
    let mut ed = niruaudio::gui::Editor::new(
        spec,
        NiruTrigger::info(),
        NiruTrigger::params(),
        NiruTrigger::factory_presets(),
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(30));
        ed.tick();
    }
    let out = dir.join(name);
    ed.pixmap().save_png(&out).expect("png");
    println!("{}", out.display());
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(a.first().map(String::as_str).unwrap_or("."));
    let theme = a.get(1).map(String::as_str).unwrap_or("niru-noir");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(dir).expect("dir");

    // A doom kick with dynamics: the last 4 s of it fill the view.
    use Drum::*;
    let kick = [
        (Kick, 1.0),
        (Kick, 0.0),
        (Kick, 0.4),
        (Kick, 0.0),
        (Kick, 0.0),
        (Kick, 0.0),
        (Kick, 0.7),
        (Kick, 0.3),
    ];
    let (k, _) = testkit::track(&kick, SR, 100.0, 4, 10.0, 12.0, 0.7, -66.0, None, 5);
    let mut s = Setup::factory("Doom Kick Sub", SR).expect("preset");
    s.detect.threshold_db = -30.0;
    shot(dir, "simple-kick.png", theme, scale, &s, &k, 0.0);

    let conga = [
        (CongaOpen, 0.8),
        (CongaMute, 0.6),
        (CongaSlap, 0.7),
        (CongaOpen, 0.5),
    ];
    let (c, _) = testkit::track(&conga, SR, 116.0, 4, 12.0, 12.0, 0.7, -66.0, None, 9);
    let mut s = Setup::factory("Conga Split 3", SR).expect("preset");
    s.detect.threshold_db = -30.0;
    let hits = s.find_hits(&[&c], SR, None);
    s.auto_split(&hits, 3);
    // ADVANCED of slot 2 (the slap).
    shot(dir, "advanced-conga.png", theme, scale, &s, &c, 3.0);
    shot(dir, "simple-conga.png", theme, scale, &s, &c, 0.0);
}
