//! Pictures of NIRUBEAT's views for checking the layout:
//!   cargo run -p nirubeat --example snap_views -- THEME OUT.png VIEW [SCALE] [KIT] [VOICE] [HOVER]
//! VIEW is grid, mixer, song, patterns (the kits' patterns), packs (the
//! genre packs), mine (two saved files, in $SNAP_PATTERN_DIR or a temp
//! folder) or file (the grid with the voice sample menu open). A kit (Ritual, or KIT: its name) plays for a few seconds
//! first, so the lamps and the mixer's meters show live levels. VOICE
//! (0 to 11) selects a voice for the panel; HOVER ("x,y" in editor
//! coordinates) rests the mouse there until the help line shows.
use niruaudio::plugin::{new_shared, AuxBus, Context, Plugin, Transport};
use nirubeat::NiruBeat;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirubeat-views.png");
    let view = a.get(2).map(String::as_str).unwrap_or("mixer");
    let scale: f32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let kit = a.get(4).map(String::as_str).unwrap_or("Ritual");
    let shared = new_shared::<NiruBeat>();
    let p = NiruBeat::factory_presets()
        .iter()
        .map(|t| niruaudio::preset::parse_preset(NiruBeat::params(), t, true))
        .find(|p| p.name == kit)
        .expect("a factory kit");
    shared.apply(&p.values, &p.name, false);
    shared.set_data_hex(p.data.as_deref().unwrap_or(""));
    nirubeat::seq::set_song_text(&shared, "AABACAAD");
    let params = NiruBeat::params();
    let key = |k: &str| niruaudio::param::find(params, k).unwrap();
    shared.set(key("song"), 1.0);
    if kit == "Ritual" {
        shared.set(key("snare_solo"), 0.0);
        shared.set(key("chain_out"), 6.0);
        shared.set(key("gong_mute"), 1.0);
    }
    if let Some(v) = a.get(5).and_then(|s| s.parse::<usize>().ok()) {
        nirubeat::seq::set_ui(&shared, v.min(11), 0);
    }
    let mut dsp = NiruBeat::new(48000.0, 512, shared.clone());
    let mut aux: Vec<Vec<f32>> = (0..14).map(|_| vec![0.0; 512]).collect();
    let values = shared.snapshot();
    let blocks = 300usize;
    for k in 0..blocks {
        let ctx = Context {
            transport: Transport {
                playing: true,
                tempo: 100.0,
                beats: Some(k as f64 * 512.0 / 48000.0 * 100.0 / 60.0),
                ..Default::default()
            },
            shared: &shared,
            sample_rate: 48000.0,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        let mut it = aux.iter_mut();
        let mut buses: Vec<AuxBus> = Vec::new();
        while let (Some(a), Some(b)) = (it.next(), it.next()) {
            buses.push((&mut a[..], &mut b[..]));
        }
        dsp.process_aux(&values, &ctx, &mut l, &mut r, &mut buses);
    }
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruBeat>(),
        NiruBeat::info(),
        params,
        NiruBeat::factory_presets(),
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    ed.tick();
    let click = |ed: &mut niruaudio::gui::Editor, x: f32, y: f32| {
        ed.mouse_down(1, x * scale, y * scale, false);
        ed.mouse_up(1);
        ed.tick();
    };
    let vr = |k: usize| nirubeat::views::view_rect(k);
    let src = |ed: &mut niruaudio::gui::Editor, k: usize| {
        let r = nirubeat::views::lib_items()
            .iter()
            .find_map(|it| match it {
                nirubeat::views::Item::LibSource(r, i) if *i == k => Some(*r),
                _ => None,
            })
            .expect("a source button");
        click(ed, r.cx(), r.cy());
    };
    if view == "mine" {
        let dir = std::env::var_os("SNAP_PATTERN_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("nirubeat-snap-patterns"));
        let _ = std::fs::remove_dir_all(&dir);
        nirubeat::library::set_dir(Some(dir.clone()));
        use nirubeat::library::{save_into, Save};
        save_into(&dir, &shared, "Ritual night", Save::All).expect("save");
        save_into(&dir, &shared, "War drum break", Save::One(2)).expect("save");
        save_into(&dir, &shared, "Ritual night", Save::All).expect("save");
    }
    match view {
        "mixer" => click(&mut ed, vr(1).cx(), vr(1).cy()),
        "song" => click(&mut ed, vr(2).cx(), vr(2).cy()),
        "patterns" | "packs" | "mine" => {
            click(&mut ed, vr(3).cx(), vr(3).cy());
            match view {
                "packs" => src(&mut ed, 1),
                "mine" => src(&mut ed, 2),
                _ => {}
            }
        }
        "file" => click(&mut ed, 200.0, 608.0),
        _ => {}
    }
    if let Some((x, y)) = a.get(6).and_then(|s| s.split_once(',')) {
        let (x, y): (f32, f32) = (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
        ed.mouse_move(x * scale, y * scale);
        ed.tick();
        std::thread::sleep(std::time::Duration::from_millis(800));
        ed.tick();
    }
    let mut spent = std::time::Duration::ZERO;
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(30));
        let t = std::time::Instant::now();
        ed.tick();
        spent += t.elapsed();
    }
    eprintln!("a frame: {:.2} ms", spent.as_secs_f64() * 1000.0 / 20.0);
    ed.pixmap().save_png(out).expect("png");
}
