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
                beats: Some(k as f64 * 512.0 / 48000.0 * 2.0),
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
    let mut ed = crate::gui::Editor::new(
        crate::plugin::editor_spec::<P>(),
        P::info(),
        P::params(),
        P::factory_presets(),
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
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
    if let Some(menu) = menu {
        ed.preview_menu(menu);
        for _ in 0..12 {
            m.activity
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(40));
            ed.tick();
        }
    }
    ed.pixmap().save_png(out).expect("png");
    println!("{}", out.display());
}
