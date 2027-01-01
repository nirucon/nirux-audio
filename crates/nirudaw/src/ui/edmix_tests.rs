//! 1.6.3 POLISH: pictures of the Edit view (audio, MIDI, drums) and the
//! Mix view (every look) at small and scaled screens
//! (`NIRUDAW_SHOTS=<dir>`), and the layout checks behind them.
use super::edit::EditView;
use super::edit_tests::{demo, tmpdir, Fx, AUDIO, MELODY};
use super::mix::{MixMode, MixView};
use super::view::{Mouse, MouseEv, View};
use crate::model::*;
use niruaudio::gui::canvas::{Canvas, Fonts, R};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) const KICK: u32 = 61;
pub(crate) const FROZEN: u32 = 71;

/// The screens the owner uses: a small laptop, full HD, and the work
/// laptop (1920x1172 at scale 1.5 is 1280x781 logical).
pub(crate) const SCREENS: [(f32, f32, f32, &str); 3] = [
    (1366.0, 768.0, 1.0, "1366x768"),
    (1920.0, 1080.0, 1.0, "1920x1080"),
    (1280.0, 781.0, 1.5, "1920x1172@1.5"),
];

fn wav(dir: &Path, name: &str, secs: usize, level: f32) {
    let rate = 48000usize;
    let n = rate * secs;
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut seed: u32 = 7;
    for i in 0..n {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
        let t = i as f32 / rate as f32;
        let env = ((t * 2.3).sin().abs() * (0.4 + 0.6 * (t * 0.7).sin().abs())).powf(1.2);
        let tone = (t * 196.0 * std::f32::consts::TAU).sin() * 0.7 + noise * 0.3;
        l[i] = tone * env * level;
        r[i] = (tone * 0.95 - noise * 0.05) * env * level * 0.9;
    }
    crate::engine::media::write_wav_f32(&dir.join(name), rate as u32, &[&l, &r]).expect("wav");
}

/// The demo plus what the owner's 1.6.2 test had: a frozen vocal whose
/// clip has the track's name (quiet, peaks near -14 dB), a one-sound
/// kick in USED ROWS, a snare, a guitar and a reverb bus.
pub(crate) fn owner_like(dir: &Path) -> Fx {
    let mut fx = demo(dir);
    wav(&dir.join("media"), "voc-frozen.wav", 8, 0.2);
    let mut v = Track::new(6, "VOC FROZEN", TrackKind::Audio);
    v.color = 5;
    v.clips.push(Arc::new(Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: FROZEN,
        start: 0.0,
        name: "VOC FROZEN".into(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames: 48000 * 7,
            takes: vec![AudioTake {
                file: "media/voc-frozen.wav".into(),
                src: 0,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    }));
    let mut k = Track::new(5, "KICK", TrackKind::Instrument);
    k.color = 4;
    k.instrument = Some(Slot {
        id: 105,
        plugin: "nirusample".into(),
        state: String::new(),
        bypass: false,
    });
    k.drum.mode = HitsMode::Hits;
    k.drum.only_used = true;
    let hits: Vec<Note> = [
        0.0, 0.75, 1.5, 2.25, 3.0, 4.5, 6.0, 6.75, 7.5, 8.25, 9.0, 10.5,
    ]
    .iter()
    .enumerate()
    .map(|(i, &b)| {
        Note(
            b,
            0.25,
            51,
            if i % 4 == 0 { 127 } else { 90 + i as u8 * 2 },
            9,
        )
    })
    .collect();
    k.clips.push(Arc::new(Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: KICK,
        start: 0.0,
        name: "SAMPLE T1".into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len: 16.0,
            takes: vec![MidiTake {
                notes: hits,
                cc: vec![],
            }],
        },
    }));
    let s = Track::new(7, "SNARE", TrackKind::Instrument);
    let g = Track::new(8, "GIT", TrackKind::Audio);
    let mut b = Track::new(9, "REVERB", TrackKind::Bus);
    b.color = 6;
    fx.p.tracks.push(Arc::new(k));
    fx.p.tracks.push(Arc::new(s));
    fx.p.tracks.push(Arc::new(v));
    fx.p.tracks.push(Arc::new(g));
    fx.p.tracks.push(Arc::new(b));
    fx
}

/// Draw `view` like the frame does and save a PNG.
pub(crate) fn shot(view: &mut dyn View, fx: &Fx, w: f32, h: f32, scale: f32, path: &Path) {
    let mut pm = tiny_skia::Pixmap::new((w * scale) as u32, (h * scale) as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, scale, &mut fonts);
    let pal = &fx.pal;
    c.rect(R::new(0.0, 0.0, w, h), pal.chassis, 1.0);
    c.rect(R::new(0.0, 40.0, w, 1.0), pal.edge, 1.0);
    c.rect(R::new(0.0, h - 24.0, w, 1.0), pal.edge, 1.0);
    let r = R::new(0.0, 41.0, w, h - 65.0);
    let ctx = fx.ctx();
    view.draw(&mut c, r, &ctx);
    view.overlay(&mut c, r, &ctx);
    let hint = view.hint(&ctx);
    c.text(
        niruaudio::gui::canvas::Face::Sans,
        10.5,
        10.0,
        h - 19.0,
        niruaudio::gui::canvas::Align::Left,
        pal.label,
        1.0,
        &hint,
    );
    pm.save_png(path).expect("png");
}

/// An Edit view on clip `id` after one mouse move (so it has laid out).
pub(crate) fn edit_on(fx: &mut Fx, id: u32, w: f32, h: f32) -> EditView {
    fx.ui.edit_clip = Some(id);
    let mut v = EditView::new();
    let mut o = Vec::new();
    let m = Mouse {
        x: 1.0,
        y: 50.0,
        ev: MouseEv::Move,
        mods: Default::default(),
    };
    v.mouse(&m, R::new(0.0, 41.0, w, h - 65.0), &fx.ctx(), &mut o);
    v.hover = None;
    // 1.7.0 perf: the overview from the worker, as a few frames later.
    assert!(v.load_waves(&fx.ctx()));
    v
}

#[test]
fn edmix_pictures() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let d = tmpdir("edmix-shots");
    let mut fx = owner_like(&d);
    fx.st.beat = 2.5;
    for (w, h, scale, tag) in SCREENS {
        for (id, name) in [
            (FROZEN, "edit-audio-frozen"),
            (AUDIO, "edit-audio-voice"),
            (MELODY, "edit-midi"),
            (KICK, "edit-drums-used"),
        ] {
            let mut v = edit_on(&mut fx, id, w, h);
            shot(
                &mut v,
                &fx,
                w,
                h,
                scale,
                &out.join(format!("{name}-{tag}.png")),
            );
        }
        for mode in MixMode::ALL {
            let mut mv = MixView::new(Default::default());
            mv.mode = mode;
            let name = format!("mix-{}-{tag}.png", mode.name().to_lowercase());
            shot(&mut mv, &fx, w, h, scale, &out.join(name));
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

fn ev(x: f32, y: f32, ev: MouseEv) -> Mouse {
    Mouse {
        x,
        y,
        ev,
        mods: Default::default(),
    }
}

fn press(x: f32, y: f32, button: u8) -> Mouse {
    ev(
        x,
        y,
        MouseEv::Down {
            button,
            double: false,
        },
    )
}

const SCR: R = R::new(0.0, 41.0, 1366.0, 768.0 - 65.0);

#[test]
fn db_labels_never_collide_at_any_height_or_zoom() {
    use super::edit_audio::{db_marks, DB_TEXT_H};
    let th = DB_TEXT_H;
    let mut labelled = 0;
    for ch in (20..=700).step_by(3) {
        let ch_h = ch as f32;
        let half = ch_h * 0.5 - 1.0;
        for vz in [1.0f32, 1.3, 2.0, 3.7, 4.0, 8.0, 11.0, 16.0] {
            let amp = ch_h * 0.48 * vz;
            let m = db_marks(amp, half, th);
            let mut last: Option<f32> = None;
            let mut last_line: Option<f32> = None;
            for &(db, a, label) in &m {
                assert!(a >= 6.0 && a <= half - 6.0, "line {db} at {a} in {half}");
                if let Some(l) = last_line {
                    assert!(l - a >= 6.0, "lines {l} and {a} too close");
                }
                last_line = Some(a);
                if label {
                    labelled += 1;
                    // Inside the channel, centred on its line.
                    assert!(a + th * 0.5 <= half, "label {db} leaves the channel");
                    if let Some(l) = last {
                        assert!(
                            l - a >= th * 1.2,
                            "labels {l} and {a} collide (ch {ch_h}, x{vz})"
                        );
                    }
                    last = Some(a);
                }
            }
        }
    }
    assert!(labelled > 1000, "labels show at usual sizes: {labelled}");
    // The owner's lane (1.6.2 at 1920x1172@1.5): -18 and -24 almost
    // touched; now one of them goes.
    let ch_h = 330.0;
    let m = db_marks(ch_h * 0.48, ch_h * 0.5 - 1.0, th);
    let shown: Vec<f32> = m.iter().filter(|x| x.2).map(|x| x.0).collect();
    assert!(shown.contains(&-6.0) && shown.contains(&-12.0), "{shown:?}");
    assert!(
        !(shown.contains(&-18.0) && shown.contains(&-24.0)),
        "{shown:?}"
    );
}

#[test]
fn wave_auto_fits_the_peak_and_never_touches_the_sound() {
    use super::edit_audio::{auto_zoom, clip_peak, AUTO_FIT, AUTO_MAX};
    assert_eq!(auto_zoom(0.0), 1.0);
    assert_eq!(auto_zoom(f32::NAN), 1.0);
    assert_eq!(auto_zoom(1.0), 1.0, "a full-scale clip stays at X1");
    assert_eq!(auto_zoom(0.001), AUTO_MAX);
    // A peak of 0.2 lands at 80 % of the channel's half height.
    let z = auto_zoom(0.2);
    assert!((0.2 * 0.48 * z / 0.5 - AUTO_FIT).abs() < 1e-3, "{z}");
    let d = tmpdir("edmix-auto");
    let mut fx = owner_like(&d);
    let before = fx.p.clone();
    let p = crate::engine::media::Peaks::for_file(&d.join("media/voc-frozen.wav")).unwrap();
    let pk = clip_peak(&p, 0, 48000 * 7);
    assert!((0.15..0.21).contains(&pk), "peak {pk}");
    let mut v = edit_on(&mut fx, FROZEN, SCR.w, SCR.h + 65.0);
    assert!(!v.au.manual, "WAVE AUTO is the default");
    let z = v.au.zoom(&p, 0, 48000 * 7);
    assert!(z > 3.5 && z < 6.0, "zoom {z}");
    // The WAVE button: AUTO, X1, X2, X4, X8, AUTO; never an Op.
    let wr = v
        .geo
        .items
        .iter()
        .find(|i| i.0 == super::edit::Hw::VZoom)
        .unwrap()
        .1;
    let mut seen = Vec::new();
    for _ in 0..5 {
        let mut out = Vec::new();
        v.mouse(&press(wr.cx(), wr.cy(), 1), SCR, &fx.ctx(), &mut out);
        v.mouse(
            &ev(wr.cx(), wr.cy(), MouseEv::Up { button: 1 }),
            SCR,
            &fx.ctx(),
            &mut out,
        );
        assert!(
            !out.iter().any(|a| matches!(a, super::view::Action::Op(_))),
            "{out:?}"
        );
        seen.push(if v.au.manual { v.au.vzoom } else { 0.0 });
    }
    assert_eq!(seen, vec![1.0, 2.0, 4.0, 8.0, 0.0]);
    // Alt+wheel from AUTO: the next step past its zoom.
    let mut out = Vec::new();
    let mut m = ev(SCR.cx(), SCR.cy(), MouseEv::Wheel { dx: 0.0, dy: 1.0 });
    m.mods.alt = true;
    v.mouse(&m, SCR, &fx.ctx(), &mut out);
    assert!(v.au.manual && v.au.vzoom == 8.0, "{}", v.au.vzoom);
    // Drawing in every zoom changes nothing in the project.
    let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    for manual in [false, true] {
        v.au.manual = manual;
        v.draw(&mut c, SCR, &fx.ctx());
    }
    assert_eq!(fx.p, before);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_header_names_the_track_only_when_the_clip_does_not() {
    use super::edit_draw::header_sub;
    let d = tmpdir("edmix-header");
    let fx = owner_like(&d);
    let frozen = fx.clip(FROZEN);
    assert_eq!(
        header_sub(&frozen, "VOC FROZEN", "VOC FROZEN").as_deref(),
        Some("voc-frozen.wav")
    );
    assert_eq!(header_sub(&frozen, "VOC T1", "VOC").as_deref(), Some("VOC"));
    let melody = fx.clip(MELODY);
    assert_eq!(header_sub(&melody, "melody", "MELODY"), None);
    assert_eq!(
        header_sub(&melody, "riff", "MELODY").as_deref(),
        Some("MELODY")
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_few_drum_rows_grow_and_a_velocity_lane_sits_under_them() {
    let d = tmpdir("edmix-drums");
    let mut fx = owner_like(&d);
    for (w, h, _, tag) in SCREENS {
        let r = R::new(0.0, 41.0, w, h - 65.0);
        let v = edit_on(&mut fx, KICK, w, h);
        let n = v.drum_rows(&fx.ctx()).len();
        assert_eq!(n, 1, "ROWS: USED: the kick's one row");
        // 1.17: a few rows fill the height (96 for up to four rows).
        assert_eq!(v.drum_row_h(n), 96.0, "{tag}");
        assert!(v.drum_row_h(8) <= 72.0 && v.drum_row_h(8) >= 30.0);
        assert!(v.drum_row_h(24) <= 30.0);
        let lanes = &v.geo.lanes;
        assert_eq!(lanes.len(), 1, "{tag}");
        let (cc, _, area) = lanes[0];
        assert_eq!(cc, super::edit::LANE_VEL);
        assert!(area.y >= v.geo.roll.bottom() - 0.5 && area.bottom() <= r.bottom() + 0.5);
        assert!(area.h >= 62.0, "{tag}: {}", area.h);
    }
    // Drag down in the lane over the first hit: a softer hit, nothing
    // else moves.
    let mut v = edit_on(&mut fx, KICK, SCR.w, SCR.h + 65.0);
    let (_, _, area) = v.geo.lanes[0];
    let x = v.x_of(0.0) + 1.0;
    let mut out = Vec::new();
    v.mouse(&press(x, area.bottom() - 4.0, 1), SCR, &fx.ctx(), &mut out);
    v.mouse(
        &ev(x, area.bottom() - 4.0, MouseEv::Up { button: 1 }),
        SCR,
        &fx.ctx(),
        &mut out,
    );
    let before = fx.clip(KICK).midi().unwrap().notes.clone();
    fx.apply(&out);
    let after = fx.clip(KICK).midi().unwrap().notes.clone();
    assert_eq!(before.len(), after.len());
    assert!(after[0].3 < 20, "velocity {}", after[0].3);
    for (a, b) in before.iter().zip(&after).skip(1) {
        assert_eq!(a, b);
    }
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((a.0, a.1, a.2), (b.0, b.1, b.2));
    }
    // Its close mark hides it, VELOCITY brings it back; ALL DRUMS has
    // one too (1.7.0 edit: over its clips).
    let (_, label, _) = v.geo.lanes[0];
    let mut out = Vec::new();
    v.mouse(
        &press(label.right() - 10.0, label.y + 10.0, 1),
        SCR,
        &fx.ctx(),
        &mut out,
    );
    assert!(!v.drum_vel);
    let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    v.draw(&mut c, SCR, &fx.ctx());
    assert!(v.geo.lanes.is_empty());
    v.drum_vel = true;
    v.kit = true;
    v.draw(&mut c, SCR, &fx.ctx());
    assert_eq!(v.geo.lanes.len(), 1, "ALL DRUMS");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_free_bay_adds_a_track_or_a_bus_in_every_look() {
    use super::app::{PanelKind, Req};
    use super::mix::free_bay_buttons;
    use std::cell::RefCell;
    use std::rc::Rc;
    let d = tmpdir("edmix-bay");
    let mut fx = owner_like(&d);
    let r = R::new(0.0, 41.0, 1280.0, 781.0 - 65.0);
    let all = fx.p.tracks.clone();
    for mode in MixMode::ALL {
        // DEFAULT's channels widen to fill: a bay is left by three.
        fx.p.tracks = if mode == MixMode::Default {
            all[..3].to_vec()
        } else {
            all.clone()
        };
        let ctx = fx.ctx();
        let reqs = Rc::new(RefCell::new(Vec::new()));
        let mut mv = MixView::new(reqs.clone());
        mv.mode = mode;
        let (_, body) = mv.split(r);
        // Lay out once.
        let mut pm = tiny_skia::Pixmap::new(1280, 781).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        mv.draw(&mut c, r, &ctx);
        let (bay, top) = if mode == MixMode::Console {
            let bay = mv.console.free_bay(body, &ctx);
            let bh = (body.h * 0.12).clamp(60.0, 80.0);
            (bay, bay.map(|b| b.y + bh))
        } else {
            let n = ctx.project.mix_shown().len();
            let bay = mv.free_bay(body, n);
            (bay, bay.map(|b| b.y))
        };
        let bay = bay.unwrap_or_else(|| panic!("{mode:?}: room right of the channels"));
        // The buttons sit on the bay (the console's under its meter
        // bridge; found by scanning down the bay).
        let mut hit = None;
        for k in 0..60 {
            let y = top.unwrap() + k as f32 * 4.0;
            if let Some((t, b)) = free_bay_buttons(bay, y) {
                let mut out = Vec::new();
                mv.mouse(&press(b.cx(), b.cy(), 1), r, &ctx, &mut out);
                mv.mouse(
                    &ev(b.cx(), b.cy(), MouseEv::Up { button: 1 }),
                    r,
                    &ctx,
                    &mut out,
                );
                if out.iter().any(|a| {
                    matches!(
                        a,
                        super::view::Action::Op(crate::ops::Op::AddTrack {
                            kind: TrackKind::Bus,
                            ..
                        })
                    )
                }) {
                    hit = Some(t);
                    break;
                }
            }
        }
        let t = hit.unwrap_or_else(|| panic!("{mode:?}: + BUS adds a bus"));
        let mut out = Vec::new();
        mv.mouse(&press(t.cx(), t.cy(), 1), r, &ctx, &mut out);
        assert!(
            reqs.borrow().contains(&Req::Open(PanelKind::NewTrack)),
            "{mode:?}: + TRACK opens the new track panel"
        );
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_mix_info_leaves_the_least_needed_out_first() {
    use super::mix::fit_info;
    let mut pm = tiny_skia::Pixmap::new(10, 10).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let items = vec![
        (0u8, "V: next look".to_string()),
        (1, "9 tracks".to_string()),
        (3, "HEAT 50%".to_string()),
    ];
    let (all, cut) = fit_info(&mut c, &items, 1000.0);
    assert!(!cut && all.starts_with("V: next look"));
    let w = c.text_width(
        niruaudio::gui::canvas::Face::Sans,
        9.0,
        "9 tracks   ·   HEAT 50%",
        0.0,
    );
    let (t, cut) = fit_info(&mut c, &items, w + 1.0);
    assert!(cut);
    assert_eq!(t, "9 tracks   ·   HEAT 50%");
    let (t, cut) = fit_info(&mut c, &items, 1.0);
    assert!(cut && !t.contains("V:"), "{t}");
}

#[test]
fn the_console_master_shows_its_level_in_db() {
    use super::console::master_layout;
    for h in [600.0f32, 716.0, 1015.0] {
        let m = master_layout(1000.0, R::new(0.0, 67.0, 1280.0, h));
        assert!(m.db.y >= m.fader.bottom(), "{h}");
        assert!(m.db.bottom() <= m.limiter.y - 2.0, "{h}");
        assert!(m.fader.h >= 40.0);
    }
}
