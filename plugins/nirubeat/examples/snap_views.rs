//! Pictures of NIRUBEAT's views for checking the layout:
//!   cargo run -p nirubeat --example snap_views -- THEME OUT.png VIEW [SCALE]
//! VIEW is grid, mixer, song or file (the grid with the voice sample
//! menu open). The Ritual kit plays for a few seconds first, so the lamps
//! and the mixer's meters show live levels.
use niruaudio::plugin::{new_shared, AuxBus, Context, Plugin, Transport};
use nirubeat::NiruBeat;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirubeat-views.png");
    let view = a.get(2).map(String::as_str).unwrap_or("mixer");
    let scale: f32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let shared = new_shared::<NiruBeat>();
    let p =
        niruaudio::preset::parse_preset(NiruBeat::params(), NiruBeat::factory_presets()[1], true);
    shared.apply(&p.values, &p.name, false);
    shared.set_data_hex(p.data.as_deref().unwrap_or(""));
    nirubeat::seq::set_song_text(&shared, "AABACAAD");
    let params = NiruBeat::params();
    let key = |k: &str| niruaudio::param::find(params, k).unwrap();
    shared.set(key("song"), 1.0);
    shared.set(key("snare_solo"), 0.0);
    shared.set(key("chain_out"), 6.0);
    shared.set(key("gong_mute"), 1.0);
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
    let vr = nirubeat::display::VIEW_R;
    match view {
        "mixer" => click(&mut ed, vr.x + vr.w * 0.5, vr.cy()),
        "song" => click(&mut ed, vr.right() - 10.0, vr.cy()),
        "file" => click(&mut ed, 200.0, 608.0),
        _ => {}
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
