//! Development helpers (feature `snap`): pictures of an editor without a
//! window, for checking a layout in every theme.
use crate::plugin::Plugin;
use std::path::Path;

/// Draw `P`'s editor without a window into a PNG: the second factory
/// preset, the DSP run on a test signal for live displays, meters moving,
/// and optionally a menu open: "presets", "settings", or a page of the
/// preset browser ("all", "tags", "tag:doom", "category:Bass",
/// "search:doom bass", "favorites", "recent"; see `Editor::preview_menu`).
pub fn snap<P: Plugin>(theme: &str, out: &Path, scale: f32, menu: Option<&str>) {
    let shared = crate::plugin::new_shared::<P>();
    // Load the second factory preset so the picture shows a real setting.
    // NIRUAUDIO_SNAP_PRESET=N picks another factory preset (0 is Init).
    let which = std::env::var("NIRUAUDIO_SNAP_PRESET")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);
    if let Some(text) = P::factory_presets().get(which) {
        let p = crate::preset::parse_preset(P::params(), text, true);
        shared.apply(&p.values, &p.name, false);
    }
    // NIRUAUDIO_SNAP_SET="key=value key=value" sets parameters (as a
    // preset writes them) before the DSP runs.
    if let Ok(set) = std::env::var("NIRUAUDIO_SNAP_SET") {
        for kv in set.split_whitespace() {
            if let Some((k, v)) = kv.split_once('=') {
                if let Some(i) = crate::param::find(P::params(), k) {
                    if let Some(x) = P::params()[i].parse(&v.replace('_', " ")) {
                        shared.set(i, x);
                    }
                }
            }
        }
    }
    // NIRUAUDIO_SNAP_BEAT=N: the test transport starts at beat N.
    let beat0 = std::env::var("NIRUAUDIO_SNAP_BEAT")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    // Run the DSP on a test signal so displays that show live data have some.
    let mut dsp = P::new(48000.0, 512, shared.clone());
    if let Some(text) = P::factory_presets().get(which) {
        if let Some(d) = crate::preset::parse_preset(P::params(), text, true).data {
            shared.set_data_hex(&d);
        }
    }
    let values = shared.snapshot();
    let instrument = P::kind() == crate::plugin::PluginKind::Instrument;
    let mut noise = crate::dsp::Noise::new(3);
    let mut aux: Vec<Vec<f32>> = (0..P::aux_outputs().len() * 2)
        .map(|_| vec![0.0; 512])
        .collect();
    for k in 0..200usize {
        // Instruments play a few notes; effects get a tone with noise.
        let notes: Vec<crate::plugin::Note> = if !instrument {
            Vec::new()
        } else if k % 40 == 0 {
            [36u8, 48, 55, 60]
                .iter()
                .map(|&key| crate::plugin::Note {
                    offset: 0,
                    kind: crate::plugin::NoteKind::On { key, velocity: 0.9 },
                    channel: 0,
                })
                .collect()
        } else if k % 40 == 30 {
            [36u8, 48, 55, 60]
                .iter()
                .map(|&key| crate::plugin::Note {
                    offset: 0,
                    kind: crate::plugin::NoteKind::Off { key, velocity: 0.0 },
                    channel: 0,
                })
                .collect()
        } else {
            Vec::new()
        };
        let ctx = crate::plugin::Context {
            transport: crate::plugin::Transport {
                playing: true,
                tempo: 120.0,
                beats: Some(beat0 + k as f64 * 512.0 / 48000.0 * 2.0),
                ..Default::default()
            },
            shared: &shared,
            sample_rate: 48000.0,
            notes: &notes,
            block_offset: 0,
            sidechain: None,
        };
        let mut l: Vec<f32> = (0..512)
            .map(|i| {
                if instrument {
                    return 0.0;
                }
                let t = (k * 512 + i) as f32 / 48000.0;
                0.2 * (std::f32::consts::TAU * 110.0 * t).sin() + 0.05 * noise.next()
            })
            .collect();
        let mut r = l.clone();
        if aux.is_empty() {
            dsp.process(&values, &ctx, &mut l, &mut r);
        } else {
            for b in aux.iter_mut() {
                b.fill(0.0);
            }
            let mut it = aux.iter_mut();
            let mut buses: Vec<crate::plugin::AuxBus> = Vec::new();
            while let (Some(a), Some(b)) = (it.next(), it.next()) {
                buses.push((&mut a[..], &mut b[..]));
            }
            dsp.process_aux(&values, &ctx, &mut l, &mut r, &mut buses);
        }
    }
    let m = &shared.meters;
    for c in 0..2 {
        m.in_rms[c].set(crate::dsp::db_to_gain(-17.0));
        m.out_rms[c].set(crate::dsp::db_to_gain(-19.5));
    }
    m.reduction.set(2.4);
    // NIRUAUDIO_SNAP_PAGE=N shows another page of a paged editor.
    let spec = crate::plugin::editor_spec::<P>();
    if let Some(page) = std::env::var("NIRUAUDIO_SNAP_PAGE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
    {
        if let Some(a) = shared.scope.get(spec.page_slot) {
            a.set(page);
        }
    }
    let mut ed = crate::gui::Editor::new(
        spec,
        P::info(),
        P::params(),
        P::factory_presets(),
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    // NIRUAUDIO_SNAP_WINDOW=WxH draws a standalone app's window of that
    // many device pixels (a tile of a tiling window manager).
    if let Some((w, h)) = std::env::var("NIRUAUDIO_SNAP_WINDOW").ok().and_then(|v| {
        let (a, b) = v.split_once('x')?;
        Some((a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?))
    }) {
        ed.set_toplevel();
        ed.fit(w, h);
    }
    // Let the needles settle and the reels turn a little.
    let mut spent = std::time::Duration::ZERO;
    for k in 0..40 {
        m.activity
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let lvl = crate::dsp::db_to_gain(-20.0 + 6.0 * ((k as f32) * 0.7).sin());
        for c in 0..2 {
            m.in_rms[c].set(lvl);
            m.out_rms[c].set(lvl * 0.9);
        }
        std::thread::sleep(std::time::Duration::from_millis(33));
        let t = std::time::Instant::now();
        ed.tick();
        spent += t.elapsed();
    }
    eprintln!(
        "a moving frame takes {:.2} ms (at 30 fps: {:.1} % of a core)",
        spent.as_secs_f64() * 1000.0 / 40.0,
        spent.as_secs_f64() / 40.0 * 30.0 * 100.0
    );
    // NIRUAUDIO_SNAP_HOVER=X,Y rests the mouse on a logical point until
    // its help shows in the LCD.
    if let Some((x, y)) = std::env::var("NIRUAUDIO_SNAP_HOVER").ok().and_then(|v| {
        let (a, b) = v.split_once(',')?;
        Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))
    }) {
        let s = ed.scale();
        let (ox, oy) = ed.logical_point(0.0, 0.0);
        ed.mouse_move((x - ox) * s, (y - oy) * s);
        for _ in 0..25 {
            std::thread::sleep(std::time::Duration::from_millis(40));
            ed.tick();
        }
    }
    if let Some(menu) = menu {
        ed.preview_menu(menu);
        for _ in 0..12 {
            m.activity
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(40));
            ed.tick();
        }
    }
    // NIRUAUDIO_SNAP_CHEEKS=walnut|ebony draws the wood cheeks beside the
    // panel as an embedded editor shows them.
    let wood = std::env::var("NIRUAUDIO_SNAP_CHEEKS")
        .ok()
        .and_then(|v| crate::gui::cheeks::wood_for(P::info().slug, &v));
    match wood.and_then(|w| crate::gui::cheeks::compose(ed.pixmap(), w, P::info().slug, scale)) {
        Some(pm) => pm.save_png(out).expect("png"),
        None => ed.pixmap().save_png(out).expect("png"),
    }
    println!("{}", out.display());
}

/// A made-up sound collection for pictures of the file browser: invented
/// machine and file names, short generated sounds (nothing is read from
/// the user's own folders). Returns the folder to show and the places.
pub fn demo_sounds(root: &Path) -> (std::path::PathBuf, Vec<crate::filebrowse::Place>) {
    use std::f32::consts::TAU;
    let lib = root.join("Sound Library");
    let machine = lib.join("Analog Boxes/Rhythm Box 77");
    let make = |dir: &Path, name: &str, rate: u32, ch: usize, secs: f32, kind: u32| {
        let _ = std::fs::create_dir_all(dir);
        let n = (rate as f32 * secs) as usize;
        let mut noise = crate::dsp::Noise::new(kind + 1);
        let s: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let env = (-t * (3.0 + kind as f32 * 2.0)).exp();
                let tone = (TAU * (50.0 + 40.0 * kind as f32) * t).sin();
                0.5 * env * if kind % 3 == 2 { noise.next() } else { tone }
            })
            .collect();
        let chans = vec![s; ch];
        let _ = std::fs::write(dir.join(name), crate::wav::write(rate, 24, false, &chans));
    };
    for (k, (name, secs)) in [
        ("BD Long.wav", 1.6),
        ("BD Short.wav", 0.4),
        ("BD Tape.wav", 0.9),
        ("SD Snappy.wav", 0.5),
        ("SD Brush.wav", 0.7),
        ("RS Rim.wav", 0.15),
        ("CP Clap.wav", 0.6),
        ("CH Closed Hat.wav", 0.2),
        ("OH Open Hat.wav", 1.1),
        ("LT Low Tom.wav", 0.8),
        ("MT Mid Tom.wav", 0.7),
        ("HT High Tom.wav", 0.6),
        ("CY Crash.wav", 2.8),
        ("CB Cowbell.wav", 0.5),
        ("MA Maracas.wav", 0.2),
        ("Fill 120 BPM.wav", 2.0),
        ("Groove 96 BPM.wav", 10.0),
    ]
    .into_iter()
    .enumerate()
    {
        let (rate, ch) = match k % 4 {
            0 => (44100, 1),
            1 => (48000, 1),
            2 => (44100, 2),
            _ => (96000, 2),
        };
        make(&machine, name, rate, ch, secs, k as u32);
    }
    for set in ["Set A Dry", "Set B Saturated", "Set C Room"] {
        make(&machine.join(set), "BD.wav", 44100, 1, 0.5, 1);
    }
    for m in ["Pulse Unit 12", "Oscar Drum 3", "Tin Can Rhythm"] {
        make(
            &lib.join("Analog Boxes").join(m),
            "BD.wav",
            44100,
            1,
            0.3,
            0,
        );
    }
    for m in ["Bit Crusher 64", "Sample Deck 8"] {
        make(
            &lib.join("Digital Boxes").join(m),
            "SD.wav",
            48000,
            1,
            0.3,
            2,
        );
    }
    make(
        &root.join("Field Recordings/Rain"),
        "Tin Roof.wav",
        48000,
        2,
        4.0,
        5,
    );
    make(&root.join("Downloads"), "Hits.wav", 44100, 2, 1.0, 3);
    let place = |name: &str, p: std::path::PathBuf| crate::filebrowse::Place {
        name: name.into(),
        path: p,
    };
    let places = vec![
        place("Sound library", lib.clone()),
        place("Drum machines", lib.join("Analog Boxes")),
        place("Field recordings", root.join("Field Recordings")),
        place("Downloads", root.join("Downloads")),
        place("Gig drive", root.join("Unplugged Drive")),
    ];
    (machine, places)
}

/// Open the file browser in a picture: `folder` for the folder picker
/// (NIRUBEAT's MAKE KIT FROM FOLDER), else the first file field with a
/// file selected, a star and the header of every row read.
pub fn demo_browser(ed: &mut crate::gui::Editor, folder: bool) {
    let root = std::env::temp_dir().join(format!("nirux-browser-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (start, places) = demo_sounds(&root);
    let recent = [start.join("BD Long.wav"), start.join("SD Snappy.wav")];
    if folder {
        ed.preview_folder_browser(&start, places);
    } else {
        ed.preview_browser(&start, places, Some("CP Clap.wav"), &recent);
    }
    if let Some((b, f)) = ed.file_browser() {
        // The path bar shows the made-up folders under "Home".
        f.places.home = root.clone();
        let _ = f
            .store
            .favourites
            .toggle(&start.join("OH Open Hat.wav").to_string_lossy());
        let _ = f
            .store
            .favourites
            .toggle(&start.join("Set B Saturated").to_string_lossy());
        b.settle(f);
        b.dirty = true;
    }
}
