//! Pictures of NIRUDRUMS' views for checking the layout:
//!   cargo run -p nirudrums --example snap_views -- THEME OUT.png VIEW [SCALE] [KIT] [HOVER]
//! VIEW is kit, mixer, humanize or mapping. KIT is a kit path to load
//! first (default: the built-in kit). A groove plays for a few seconds so
//! the meters and the timing display show something. HOVER ("x,y" in
//! editor coordinates) rests the mouse there until the help line shows.
//! 2.0: NIRUDRUMS_SNAP_KITMAP=NAME loads that kit map of the pack KIT
//! (a NIRU-DS pack; NIRU_SAMPLE_ROOT says where the packs are), and
//! NIRUDRUMS_SNAP_CLICK="x,y[;x,y]" clicks there first (a drum opens the
//! swap list).
use niruaudio::plugin::{new_shared, AuxBus, Context, Note, NoteKind, Plugin, Transport};
use nirudrums::NiruDrums;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a
        .get(1)
        .map(String::as_str)
        .unwrap_or("nirudrums-views.png");
    let view = a.get(2).map(String::as_str).unwrap_or("kit");
    let scale: f32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let shared = new_shared::<NiruDrums>();
    let which = std::env::var("NIRUAUDIO_SNAP_PRESET")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);
    let p = niruaudio::preset::parse_preset(
        NiruDrums::params(),
        NiruDrums::factory_presets()[which],
        true,
    );
    shared.apply(&p.values, &p.name, false);
    let mut dsp = NiruDrums::new(48000.0, 512, shared.clone());
    if let Some(k) = a.get(4).filter(|k| !k.is_empty() && *k != "-") {
        match std::env::var("NIRUDRUMS_SNAP_KITMAP") {
            Ok(m) => shared.set_strings(&[(0, k.as_str()), (1, m.as_str())]),
            Err(_) => shared.set_string(0, k),
        }
        let t = std::time::Instant::now();
        while shared.scope[nirudrums::engine::SC_STATE].get() < 1.5 || t.elapsed().as_millis() < 200
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
            if t.elapsed().as_secs() > 120 {
                break;
            }
        }
    }
    let mut aux: Vec<Vec<f32>> = (0..30).map(|_| vec![0.0; 512]).collect();
    let values = shared.snapshot();
    for k in 0..400usize {
        let step = k % 12;
        let notes: Vec<Note> = if step == 0 {
            let mut v = vec![(42u8, 0.8)];
            if k % 48 == 0 {
                v.push((36, 1.0));
                v.push((49, 0.9));
            }
            if k % 48 == 24 {
                v.push((38, 0.95));
            }
            if k % 96 > 84 {
                v.push((47, 0.8));
            }
            v.into_iter()
                .map(|(key, velocity)| Note {
                    offset: 0,
                    kind: NoteKind::On { key, velocity },
                    channel: 9,
                })
                .collect()
        } else {
            Vec::new()
        };
        let ctx = Context {
            transport: Transport {
                playing: true,
                tempo: 120.0,
                beats: Some(k as f64 * 512.0 / 48000.0 * 2.0),
                ..Default::default()
            },
            shared: &shared,
            sample_rate: 48000.0,
            notes: &notes,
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
    let v = match view {
        "mixer" => 1,
        "humanize" => 2,
        "mapping" => 3,
        _ => 0,
    };
    shared.scope[nirudrums::engine::SC_VIEW].set(v as f32);
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruDrums>(),
        NiruDrums::info(),
        NiruDrums::params(),
        NiruDrums::factory_presets(),
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    ed.tick();
    // The packs are read in the background: wait for the list.
    let t = std::time::Instant::now();
    while !nirudrums::pack::INDEX.poll().1 && t.elapsed().as_secs() < 120 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if let Ok(clicks) = std::env::var("NIRUDRUMS_SNAP_CLICK") {
        use niruaudio::gui::editor::MouseEvent;
        let m = nirudrums::ui::MAIN_R;
        for c in clicks.split(';') {
            if let Some((x, y)) = c.split_once(',') {
                let (x, y): (f32, f32) = (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                let down = MouseEvent::Down {
                    button: 1,
                    shift: false,
                    double: false,
                };
                nirudrums::ui::mouse(nirudrums::ui::MAIN, down, x - m.x, y - m.y, m, &shared);
                nirudrums::ui::mouse(
                    nirudrums::ui::MAIN,
                    MouseEvent::Up,
                    x - m.x,
                    y - m.y,
                    m,
                    &shared,
                );
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
        }
        shared.stop_preview();
    }
    ed.tick();
    if let Some((x, y)) = a.get(5).and_then(|s| s.split_once(',')) {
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
    drop(dsp);
}
