//! 1.10.0 quant: the warp markers in Edit (`edit_warp`).
use super::edit::{EditView, Hw};
use super::edit_tests::{demo, tmpdir, Fx, AUDIO};
use super::view::{Action, Mods, Mouse, MouseEv, View};
use crate::ipc::ToEngine;
use crate::model::ClipData;
use crate::ops::Op;
use niruaudio::gui::canvas::R;
use niruaudio::gui::keys::{Key, KeyEvent};

const VIEW: R = R::new(0.0, 0.0, 1366.0, 700.0);
/// 72 BPM: an eighth is 20000 frames, the clip starts on a beat.
const EIGHTH: i64 = 20_000;
const OFFS: [i64; 8] = [700, -500, 350, -800, 450, -300, 600, -650];

fn burst(x: &mut [f32], at: usize) {
    for k in 0..2400 {
        if at + k >= x.len() {
            break;
        }
        let t = k as f32 / 48_000.0;
        x[at + k] += 0.6 * (-t * 120.0).exp() * (t * 220.0 * std::f32::consts::TAU).sin();
    }
}

/// The demo's audio clip made of eight hits off the eighths by `OFFS`.
fn with_hits(fx: &mut Fx) {
    let mut x = vec![0.0f32; 200_000];
    for (k, o) in OFFS.iter().enumerate() {
        burst(&mut x, ((k as i64 + 1) * EIGHTH + o) as usize);
    }
    let rate = fx.p.sample_rate;
    crate::engine::media::write_wav_f32(&fx.dir.join("media/voice-001.wav"), rate, &[&x, &x])
        .expect("wav");
    let mut c = fx.clip(AUDIO);
    if let ClipData::Audio { frames, takes, .. } = &mut c.data {
        *frames = x.len() as u64;
        takes.truncate(1);
        takes[0].src = 0;
    }
    c.take = 0;
    c.comp.clear();
    crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c }).unwrap();
    fx.ui.edit_clip = Some(AUDIO);
    fx.ui.grid = 0.5;
    fx.ui.snap = true;
    fx.ui.zero = false;
}

fn ms(ev: MouseEv, x: f32, y: f32, mods: Mods) -> Mouse {
    Mouse { ev, x, y, mods }
}

fn ev(v: &mut EditView, fx: &mut Fx, m: Mouse) -> Vec<Action> {
    let mut out = Vec::new();
    v.mouse(&m, VIEW, &fx.ctx(), &mut out);
    fx.apply(&out);
    out
}

fn down(x: f32, y: f32, double: bool, alt: bool) -> Mouse {
    ms(
        MouseEv::Down { button: 1, double },
        x,
        y,
        Mods {
            alt,
            ..Default::default()
        },
    )
}

/// WARP on, the hits found (the worker waited for).
fn warp_view(fx: &mut Fx) -> EditView {
    let mut v = EditView::new();
    ev(&mut v, fx, ms(MouseEv::Move, 1.0, 1.0, Mods::default()));
    let mut out = Vec::new();
    assert!(v.key(&shift_w(), &fx.ctx(), &mut out));
    assert!(v.au.warp.on);
    let t = std::time::Instant::now();
    let c = fx.clip(AUDIO);
    loop {
        v.warp_sync(&fx.ctx(), &c);
        if !v.au.warp.busy() {
            break;
        }
        assert!(t.elapsed().as_secs() < 20, "the hits never came");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    v
}

fn shift_w() -> KeyEvent {
    let mut k = KeyEvent::text("W");
    k.shift = true;
    k
}

/// A warp message: (clips, markers, replace).
type Sent = (Vec<u32>, Vec<(u64, u64)>, bool);

fn warps(out: &[Action]) -> Vec<Sent> {
    out.iter()
        .filter_map(|a| match a {
            Action::Send(ToEngine::Warp {
                clips,
                marks,
                replace,
                ..
            }) => Some((clips.clone(), marks.clone(), *replace)),
            _ => None,
        })
        .collect()
}

fn mark_x(v: &EditView, fx: &Fx, i: usize) -> f32 {
    let c = fx.clip(AUDIO);
    v.x_of_frame(&fx.ctx(), &c, v.au.warp.marks[i].1 as f64)
}

#[test]
fn warp_shows_the_hits_and_a_drag_lands_one_on_the_grid_in_one_render() {
    let d = tmpdir("warp-drag");
    let mut fx = demo(&d);
    with_hits(&mut fx);
    let mut v = warp_view(&mut fx);
    let m = v.au.warp.marks.clone();
    assert_eq!(m.len(), 8, "{m:?}");
    for (k, (f, t)) in m.iter().enumerate() {
        let truth = (k as i64 + 1) * EIGHTH + OFFS[k];
        assert!((f - truth).abs() <= 24, "hit {k} at {f}, played at {truth}");
        assert_eq!(f, t, "nothing moved yet");
    }
    // The header has WARP, lit.
    assert!(v.geo.items.iter().any(|i| i.0 == Hw::Warp));
    // Drag hit 3 near its eighth: SNAP lands it there exactly.
    let y = v.geo.roll.cy();
    let x = mark_x(&v, &fx, 3);
    ev(&mut v, &mut fx, ms(MouseEv::Move, x, y, Mods::default()));
    assert_eq!(v.au.warp.hot, Some(3));
    ev(&mut v, &mut fx, down(x, y, false, false));
    let c = fx.clip(AUDIO);
    let goal = v.x_of_frame(&fx.ctx(), &c, (4 * EIGHTH) as f64 + 300.0);
    let mut out = Vec::new();
    for k in 1..=5 {
        let xx = x + (goal - x) * k as f32 / 5.0;
        out.extend(ev(
            &mut v,
            &mut fx,
            ms(MouseEv::Drag, xx, y, Mods::default()),
        ));
    }
    out.extend(ev(
        &mut v,
        &mut fx,
        ms(MouseEv::Up { button: 1 }, goal, y, Mods::default()),
    ));
    assert!(
        out.iter().all(|a| !matches!(a, Action::Op(_))),
        "the engine makes the step"
    );
    let w = warps(&out);
    assert_eq!(w.len(), 1, "one render for the drag");
    let (clips, marks, replace) = &w[0];
    assert_eq!(clips, &vec![AUDIO]);
    assert!(!replace, "a new take (the recording stays)");
    assert_eq!(marks.len(), 8);
    assert_eq!(marks[3].1 as i64, 4 * EIGHTH, "on the eighth");
    for (k, (f, t)) in marks.iter().enumerate() {
        if k != 3 {
            assert_eq!(f, t, "the others stay");
        }
    }
    // Shift: off the grid.
    let x = mark_x(&v, &fx, 5);
    ev(&mut v, &mut fx, down(x, y, false, false));
    let shift = Mods {
        shift: true,
        ..Default::default()
    };
    ev(&mut v, &mut fx, ms(MouseEv::Drag, x + 3.0, y, shift));
    let out = ev(
        &mut v,
        &mut fx,
        ms(MouseEv::Up { button: 1 }, x + 3.0, y, shift),
    );
    let (_, marks, _) = &warps(&out)[0];
    assert_ne!(marks[5].1 as i64 % EIGHTH, 0, "free");
    assert!(marks[5].1 > marks[5].0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn alt_click_adds_a_marker_delete_removes_it_and_a_double_click_puts_a_hit_back() {
    let d = tmpdir("warp-add");
    let mut fx = demo(&d);
    with_hits(&mut fx);
    let mut v = warp_view(&mut fx);
    let y = v.geo.roll.cy();
    // Alt+click between hits 1 and 2: a marker that moves nothing.
    let c = fx.clip(AUDIO);
    let xa = v.x_of_frame(&fx.ctx(), &c, (2 * EIGHTH + 9_000) as f64);
    let out = ev(&mut v, &mut fx, down(xa, y, false, true));
    assert!(warps(&out).is_empty());
    assert_eq!(v.au.warp.marks.len(), 9);
    let (f, t) = v.au.warp.marks[2];
    assert_eq!(f, t);
    ev(
        &mut v,
        &mut fx,
        ms(MouseEv::Up { button: 1 }, xa, y, Mods::default()),
    );
    // Delete over it: gone, nothing to render (it moved nothing).
    ev(&mut v, &mut fx, ms(MouseEv::Move, xa, y, Mods::default()));
    assert_eq!(v.au.warp.hot, Some(2));
    let mut out = Vec::new();
    assert!(v.key(&KeyEvent::key(Key::Delete), &fx.ctx(), &mut out));
    assert!(warps(&out).is_empty());
    assert_eq!(v.au.warp.marks.len(), 8);
    // Move hit 0, then a double-click puts it back (a render each).
    let x = mark_x(&v, &fx, 0);
    ev(&mut v, &mut fx, down(x, y, false, false));
    ev(
        &mut v,
        &mut fx,
        ms(MouseEv::Drag, x + 30.0, y, Mods::default()),
    );
    let out = ev(
        &mut v,
        &mut fx,
        ms(MouseEv::Up { button: 1 }, x + 30.0, y, Mods::default()),
    );
    assert_ne!(warps(&out)[0].1[0].0, warps(&out)[0].1[0].1);
    let x = mark_x(&v, &fx, 0);
    let out = ev(&mut v, &mut fx, down(x, y, true, false));
    let w = warps(&out);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].1[0].0, w[0].1[0].1, "back where it was played");
    // Shift+W leaves WARP; a plain W is still the global "to the start".
    let mut out = Vec::new();
    assert!(v.key(&shift_w(), &fx.ctx(), &mut out));
    assert!(!v.au.warp.on);
    let mut out = Vec::new();
    assert!(
        !v.key(&KeyEvent::text("w"), &fx.ctx(), &mut out),
        "W is not taken"
    );
    let _ = std::fs::remove_dir_all(d);
}

/// The clips selected with it (recorded together) move with it, by the
/// same markers.
#[test]
fn a_marker_moves_the_tracks_selected_with_it() {
    let d = tmpdir("warp-multi");
    let mut fx = demo(&d);
    with_hits(&mut fx);
    let x: Vec<f32> = vec![0.0; 200_000];
    crate::engine::media::write_wav_f32(&fx.dir.join("media/oh.wav"), 48_000, &[&x]).unwrap();
    crate::ops::apply(
        &mut fx.p,
        &Op::AddTrack {
            kind: crate::model::TrackKind::Audio,
            name: "OH".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let tid = fx.p.tracks.iter().find(|t| t.name == "OH").unwrap().id;
    let mut c = fx.clip(AUDIO);
    c.id = 0;
    if let ClipData::Audio { takes, .. } = &mut c.data {
        takes[0].file = "media/oh.wav".into();
    }
    crate::ops::apply(
        &mut fx.p,
        &Op::AddClip {
            track: tid,
            clip: c,
        },
    )
    .unwrap();
    let oh = fx.p.tracks.iter().find(|t| t.id == tid).unwrap().clips[0].id;
    fx.ui.clips = vec![AUDIO, oh];
    let mut v = warp_view(&mut fx);
    let y = v.geo.roll.cy();
    let x = mark_x(&v, &fx, 1);
    ev(&mut v, &mut fx, down(x, y, false, false));
    ev(
        &mut v,
        &mut fx,
        ms(MouseEv::Drag, x - 25.0, y, Mods::default()),
    );
    let out = ev(
        &mut v,
        &mut fx,
        ms(MouseEv::Up { button: 1 }, x - 25.0, y, Mods::default()),
    );
    assert_eq!(warps(&out)[0].0, vec![AUDIO, oh]);
    let _ = std::fs::remove_dir_all(d);
}

/// Pictures of WARP (`NIRUDAW_SHOTS=<dir>`): the markers, one being
/// dragged, at 1366x768 and 1920x1080.
#[test]
fn warp_pictures() {
    let Some(dir) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = tmpdir("warp-shots");
    for theme in ["niru-noir", "niru-carl-larsson"] {
        for (w, h) in [(1366.0f32, 768.0f32), (1920.0, 1080.0)] {
            let mut fx = demo(&d);
            fx.theme(theme);
            with_hits(&mut fx);
            let mut cl = fx.clip(AUDIO);
            if let ClipData::Audio {
                fade_in, fade_out, ..
            } = &mut cl.data
            {
                *fade_in = 0;
                *fade_out = 0;
            }
            crate::ops::apply(&mut fx.p, &Op::SetClip { clip: cl }).unwrap();
            let r = R::new(0.0, 41.0, w, h - 65.0);
            let mut v = EditView::new();
            let mut o = Vec::new();
            v.mouse(
                &ms(MouseEv::Move, 1.0, 50.0, Mods::default()),
                r,
                &fx.ctx(),
                &mut o,
            );
            v.key(&shift_w(), &fx.ctx(), &mut o);
            assert!(v.load_waves(&fx.ctx()));
            let c = fx.clip(AUDIO);
            v.fit(&c, &fx.ctx());
            while {
                v.warp_sync(&fx.ctx(), &c);
                v.au.warp.busy()
            } {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let y = v.geo.roll.cy();
            // Closer: the first four hits.
            let xz = v.x_of_frame(&fx.ctx(), &c, (2 * EIGHTH) as f64);
            v.zoom_x(2.0, xz);
            let x = v.x_of_frame(&fx.ctx(), &c, v.au.warp.marks[2].1 as f64);
            // Dragged late, off the grid (Shift), to show where it was.
            let goal = v.x_of_frame(&fx.ctx(), &c, (3 * EIGHTH + 4_000) as f64);
            let shift = Mods {
                shift: true,
                ..Default::default()
            };
            let mut o = Vec::new();
            v.mouse(&down(x, y, false, false), r, &fx.ctx(), &mut o);
            v.mouse(&ms(MouseEv::Drag, goal, y, shift), r, &fx.ctx(), &mut o);
            let short = if theme == "niru-noir" {
                "noir"
            } else {
                "light"
            };
            super::edit_tests::shot(
                &mut v,
                &fx,
                w,
                h,
                1.0,
                &dir.join(format!(
                    "warp-markers-{short}-{}x{}.png",
                    w as u32, h as u32
                )),
            );
        }
    }
    let _ = std::fs::remove_dir_all(d);
}
