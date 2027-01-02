//! Pictures of the editor for checking the layout:
//!   cargo run -p nirusample --example snap -- THEME OUT.png [SCALE] [MENU|-] [empty]
//! A demo sample (made here: struck metal over a low drone) is written to a
//! temporary library and loaded, and a few notes play so the display shows
//! the waveform, the markers and the playheads. NIRUAUDIO_SNAP_PRESET=N
//! picks the factory preset (default 1); `empty` shows no sample.
use niruaudio::plugin::{Context, Note, NoteKind, Plugin, Transport};
use nirusample::params::{MODE, M_SLICE, SLICE_KEY};
use nirusample::NiruSample;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Seven seconds of struck metal (inharmonic partials) over a low drone.
fn demo_sample(path: &std::path::Path) {
    let rate = 44100.0f32;
    let n = (rate * 7.0) as usize;
    let mut noise = niruaudio::dsp::Noise::new(7);
    let hits = [0.15f32, 0.9, 1.4, 2.35, 2.6, 3.5, 4.4, 4.75, 5.6, 6.3];
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / rate;
        lp += 0.02 * (noise.next() - lp);
        let drone = 0.25 * (std::f32::consts::TAU * 55.0 * t).sin() * (0.6 + 0.4 * (t * 0.7).sin())
            + 0.8 * lp;
        l[i] = drone;
        r[i] = drone * 0.9;
    }
    for (k, &h) in hits.iter().enumerate() {
        let base = 180.0 + 97.0 * k as f32;
        let at = (h * rate) as usize;
        for i in at..n.min(at + (rate * 1.2) as usize) {
            let t = (i - at) as f32 / rate;
            let env = (-t / 0.18).exp();
            let mut v = 0.0;
            for (m, ratio) in [1.0f32, 2.76, 5.4, 8.93].iter().enumerate() {
                v += (std::f32::consts::TAU * base * ratio * t).sin() / (m as f32 + 1.0);
            }
            let click = if t < 0.003 { noise.next() } else { 0.0 };
            l[i] += 0.5 * env * v + 0.4 * click;
            r[i] += 0.45 * env * v + 0.4 * click;
        }
    }
    std::fs::write(path, nirusample::wav::write(44100, 24, false, &[l, r])).expect("demo wav");
}

/// A generated layered drum pack (NIRU-DS v1 names; short noise hits,
/// no real samples): a kick, the hi-hat in five articulations, the ride
/// with bow, bell and edge, a crash.
fn demo_drums(home: &std::path::Path) -> std::path::PathBuf {
    let dir = home.join("NIRU-DS-DEMOKIT");
    let mut noise = niruaudio::dsp::Noise::new(3);
    for (rel, layers, takes, tone, len) in [
        ("KICK/KICK_Stone", 4, 2, 60.0f32, 0.4f32),
        ("HAT/HAT_TightClosed", 3, 2, 0.0, 0.08),
        ("HAT/HAT_Closed", 5, 3, 0.0, 0.12),
        ("HAT/HAT_Pedal", 3, 2, 0.0, 0.1),
        ("HAT/HAT_HalfOpen", 4, 2, 0.0, 0.5),
        ("HAT/HAT_Open", 5, 3, 0.0, 1.2),
        ("RIDE/RIDE_Bow", 4, 3, 0.0, 1.5),
        ("RIDE/RIDE_Bell", 3, 2, 900.0, 1.5),
        ("RIDE/RIDE_Edge", 3, 2, 0.0, 1.8),
        ("CYM/CYM_Dark16", 4, 2, 0.0, 2.0),
    ] {
        let name = std::path::Path::new(rel);
        let folder = dir.join(name.parent().unwrap());
        std::fs::create_dir_all(&folder).expect("drum folder");
        for v in 1..=layers {
            for rr in 1..=takes {
                let n = (44100.0 * len) as usize;
                let g = v as f32 / layers as f32;
                let a: Vec<f32> = (0..n)
                    .map(|i| {
                        let t = i as f32 / 44100.0;
                        let e = (-t * 5.0 / len).exp() * g;
                        let body = if tone > 0.0 {
                            (std::f32::consts::TAU * tone * t).sin()
                        } else {
                            noise.next()
                        };
                        e * body * 0.8
                    })
                    .collect();
                let file = folder.join(format!(
                    "{}_v{v}_rr{rr}.wav",
                    name.file_name().unwrap().to_string_lossy()
                ));
                std::fs::write(file, nirusample::wav::write(44100, 24, false, &[a])).expect("hit");
            }
        }
    }
    dir
}

/// Two generated pad packs shaped like the owner's (no real samples).
fn demo_packs(home: &std::path::Path) {
    let note = |k: u8| {
        const N: [&str; 12] = [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ];
        format!("{}{}", N[k as usize % 12], k as i32 / 12 - 1)
    };
    for (name, arts, toml) in [
        (
            "DJUP",
            &["01 Still", "02 Pulsating"][..],
            "name = \"Djup\"\nsource = \"Generated test pads\"\ndescription = \"Two articulations of a slow dark pad\"\nsustain = \"freeze\"\nrelease_ms = 4000\n",
        ),
        ("CINDER", &[][..], ""),
    ] {
        let d = home.join(format!("NIRU-INST-{name}"));
        let folders: Vec<std::path::PathBuf> = if arts.is_empty() {
            vec![d.clone()]
        } else {
            arts.iter().map(|a| d.join(a)).collect()
        };
        for (j, f) in folders.iter().enumerate() {
            std::fs::create_dir_all(f).expect("pack dir");
            for k in (36u8..=84).step_by(6) {
                let hz = 440.0 * ((k as f32 - 69.0) / 12.0).exp2();
                let n = 48000 * 4;
                let x: Vec<f32> = (0..n)
                    .map(|i| {
                        let t = i as f32 / 48000.0;
                        let env = t.min(1.0) * if t > 3.0 { (-(t - 3.0) * 3.0).exp() } else { 1.0 };
                        0.3 * env
                            * (1.0 + 0.2 * (t * 1.5 * (j + 1) as f32).sin())
                            * (std::f32::consts::TAU * hz * t).sin()
                    })
                    .collect();
                std::fs::write(
                    f.join(format!("{name}_{}.wav", note(k))),
                    nirusample::wav::write(48000, 24, false, &[x]),
                )
                .expect("pack wav");
            }
        }
        if !toml.is_empty() {
            std::fs::write(d.join("pack.toml"), toml).expect("pack.toml");
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirusample.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let menu = a.get(3).map(String::as_str).filter(|m| *m != "-");
    let empty = a.get(4).map(String::as_str) == Some("empty");
    let which = std::env::var("NIRUAUDIO_SNAP_PRESET")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1);

    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let presets = NiruSample::factory_presets();
    let p = niruaudio::preset::parse_preset(
        NiruSample::params(),
        presets[which.min(presets.len() - 1)],
        true,
    );
    shared.apply(&p.values, &p.name, false);
    let dir = std::env::temp_dir()
        .join(format!("nirusample-snap-{}", std::process::id()))
        .join("samples");
    std::fs::create_dir_all(&dir).expect("temp dir");
    if !empty {
        let file = dir.join("Demo Struck Metal.wav");
        demo_sample(&file);
        shared.set_string(0, &file.to_string_lossy());
    }
    let mut dsp = NiruSample::new(48000.0, 512, shared.clone());
    // NIRUAUDIO_SNAP_MULTI=1: generated instrument packs in a temporary
    // instrument home (run it with XDG_CONFIG_HOME in a temporary folder:
    // instruments.toml is written there), one of them loaded.
    if std::env::var("NIRUAUDIO_SNAP_MULTI").is_ok_and(|v| v == "1") {
        let home = dir.join("Instruments");
        demo_packs(&home);
        let cfg = nirusample::multi::home::Config {
            home: Some(home.clone()),
            folders: Vec::new(),
        };
        nirusample::multi::home::save_config(&cfg).expect("instruments.toml");
        shared.set_string(
            nirusample::multi::SLOT_PACK,
            &home.join("NIRU-INST-DJUP").to_string_lossy(),
        );
        dsp.wait_pack(60.0);
        std::thread::sleep(Duration::from_millis(300));
    }
    // NIRUAUDIO_SNAP_DRUMS=1: a generated layered drum pack, its HAT
    // piece chosen on the PACKS page (with XDG_CONFIG_HOME in a temporary
    // folder, as for MULTI).
    let drums = std::env::var("NIRUAUDIO_SNAP_DRUMS").is_ok_and(|v| v == "1");
    if drums {
        let home = dir.join("Instruments");
        let pack = demo_drums(&home);
        let cfg = nirusample::multi::home::Config {
            home: Some(home.clone()),
            folders: Vec::new(),
        };
        nirusample::multi::home::save_config(&cfg).expect("instruments.toml");
        let st = dsp.multi_status.clone();
        nirusample::multi::page::choose_piece(&shared, &st, &pack, "HAT");
        dsp.wait_pack(60.0);
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            nirusample::multi::page::show_piece(&st, &pack, "HAT"),
            "the HAT piece"
        );
    }
    let values = shared.snapshot();
    let slice = values[MODE] as usize == M_SLICE;
    let keys: Vec<u8> = if slice {
        vec![SLICE_KEY + 1, SLICE_KEY + 4]
    } else if drums {
        vec![42, 46]
    } else {
        vec![48, 55, 60]
    };
    let mut k = 0;
    let mut started = None;
    while k < 4000 {
        let mut notes = Vec::new();
        if started.is_none() && (empty || dsp.has_sample()) {
            started = Some(k);
            for &key in &keys {
                notes.push(Note {
                    offset: 0,
                    kind: NoteKind::On { key, velocity: 0.9 },
                    channel: 0,
                });
            }
        }
        let ctx = Context {
            transport: Transport {
                playing: true,
                tempo: 120.0,
                ..Default::default()
            },
            shared: &shared,
            sample_rate: 48000.0,
            notes: &notes,
            block_offset: 0,
            sidechain: None,
        };
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        dsp.process(&values, &ctx, &mut l, &mut r);
        k += 1;
        match started {
            Some(s) if k - s > 120 => break,
            None => std::thread::sleep(Duration::from_millis(1)),
            _ => {}
        }
    }
    // NIRUAUDIO_SNAP_PAGE=1..5: EDIT, EFFECTS, RECORD, LIBRARY, PACKS.
    let page = std::env::var("NIRUAUDIO_SNAP_PAGE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    shared.scope[nirusample::sample::S_PAGE].set(page as f32);
    if page == nirusample::studio::PAGE_OWN {
        // 1.19 own instrument: a shaman drum half way through its grid.
        let mut w = dsp.studio.own.lock().unwrap();
        w.plan.name = "Shaman Drum".into();
        w.plan.zones = vec!["CENTER".into(), "EDGE".into(), "RIM".into(), "RUB".into()];
        let mut se = nirusample::ownsample::Session::new(w.plan.clone(), 48000.0);
        for (i, h) in se.hits.iter_mut().enumerate().take(13) {
            *h = Some(nirusample::ownsample::Hit {
                at: i * 48000,
                peak: 0.2,
            });
        }
        se.next = Some(13);
        w.session = Some(se);
        w.report = vec!["13 of 36 recorded: the rest of EDGE, then RIM and RUB".into()];
    }
    if page > 0 && page < 5 && !empty {
        // Wait for the editor's copy, then select a part and zoom a little.
        for _ in 0..400 {
            if !dsp.studio.state().audio.is_empty() && !dsp.studio.is_busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut st = dsp.studio.state();
        let n = st.audio.len();
        st.sel = (n * 3 / 10, n * 45 / 100);
        st.fx = 7;
        st.note = "Selected a hit: try FADE OUT, or print an effect on EFFECTS".into();
        drop(st);
        if page == 4 {
            // A few library entries made from the demo.
            let lib = nirusample::library::library_dir().expect("library");
            let a = dsp.studio.state().audio.clone();
            for (name, cat, tags, root, bpm) in [
                (
                    "Rusted Bell Hit",
                    "Metal",
                    "bell, dark, hit",
                    Some(57u8),
                    None,
                ),
                ("Basement Drone", "Texture", "drone, low", Some(33), None),
                (
                    "Crackle Loop 92",
                    "Vinyl",
                    "crackle, loop",
                    None,
                    Some(92.0f32),
                ),
                ("Whispered Name", "Vocal", "voice, breath", Some(64), None),
                ("Rain on Tin Roof", "Field", "rain, metal", None, None),
                ("Steel Kick", "Drums", "kick, industrial", Some(36), None),
            ] {
                let meta = nirusample::meta::Meta {
                    name: name.into(),
                    category: cat.into(),
                    tags: nirusample::library::parse_tags(tags),
                    root,
                    bpm,
                    ..Default::default()
                };
                let part = a.slice(0, a.len() / 3);
                nirusample::library::save(&lib, &part, &meta).expect("save");
            }
        }
        dsp.studio.scan_library();
        for _ in 0..200 {
            if !dsp.studio.is_busy() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        dsp.studio.bump();
    }
    let m = &shared.meters;
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruSample>(),
        NiruSample::info(),
        NiruSample::params(),
        presets,
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    let mut spent = Duration::ZERO;
    let mut first = Duration::ZERO;
    for k in 0..40 {
        m.activity.fetch_add(1, Ordering::Relaxed);
        // Move the playheads a little, as when playing.
        for h in 0..3 {
            let slot = &shared.scope[nirusample::sample::S_HEADS + h];
            let v = slot.get();
            if v >= 0.0 {
                slot.set((v + 0.002 * (k % 3) as f32).min(1.0));
            }
        }
        std::thread::sleep(Duration::from_millis(33));
        let t = std::time::Instant::now();
        ed.tick();
        if k == 0 {
            first = t.elapsed();
        } else {
            spent += t.elapsed();
        }
    }
    eprintln!(
        "the first frame takes {:.2} ms, a moving frame {:.2} ms",
        first.as_secs_f64() * 1000.0,
        spent.as_secs_f64() * 1000.0 / 39.0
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
    let _ = std::fs::remove_dir_all(dir.parent().unwrap_or(&dir));
    println!("{out}");
}
