//! 1.20 kits: the STRIP KITS panel over Mix, drawn offscreen
//! (`NIRUDAW_SHOTS=<dir> cargo test kits_shots` keeps the pictures):
//! the DOOM kit's confirm list on a band, a row changed with the keys,
//! APPLY as one op with its A/B, and Mix after it; the track menu opens
//! it.
use super::*;
use crate::ui::edit_tests::{demo, tmpdir, Fx};
use crate::ui::kitsui::{KSource, KIT_AB};
use crate::ui::mix::{MixMode, MixView};
use crate::ui::view::View;
use niruaudio::gui::canvas::Fonts;

const W: f32 = 1366.0;
const H: f32 = 768.0;

fn picture(fx: &Fx, panels: Option<&mut Panels>, path: &std::path::Path) {
    let mut pm = tiny_skia::Pixmap::new(W as u32, H as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let pal = &fx.pal;
    c.rect(R::new(0.0, 0.0, W, H), pal.chassis, 1.0);
    let r = R::new(0.0, 41.0, W, H - 65.0);
    let ctx = fx.ctx();
    let mut mv = MixView::new(Default::default());
    mv.mode = MixMode::Default;
    mv.draw(&mut c, r, &ctx);
    if let Some(p) = panels {
        let pr = p.rect_at(r, 1.0);
        p.draw(&mut c, pr, &EngineState::default(), &ctx);
    }
    pm.save_png(path).expect("png");
}

fn key(p: &mut Panels, fx: &Fx, k: Key) -> Vec<PanelOut> {
    let mut out = Vec::new();
    p.key(
        &KeyEvent::key(k),
        &EngineState::default(),
        &fx.ctx(),
        &mut out,
    );
    out
}

#[test]
fn kits_shots() {
    let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).expect("shots dir");
    }
    let dir = tmpdir("kits-shots");
    let to = |n: &str| match &out {
        Some(o) => o.join(n),
        None => dir.join(n),
    };
    let mut fx = demo(&dir);
    for n in ["KICK", "SNR", "GTR L", "GTR R", "BAS", "VOX", "CLICK"] {
        crate::ops::apply(
            &mut fx.p,
            &Op::AddTrack {
                kind: crate::model::TrackKind::Audio,
                name: n.into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
    }
    fx.version += 1;
    let mut p = Panels::new();
    p.show(PanelKind::Kits { track: None }, false);
    p.kits.set_list(crate::kits::factory());
    // The first draw reads the picked tracks (none: every track).
    picture(&fx, Some(&mut p), &to("kits-group.png"));
    p.kits.source = KSource::Genre;
    p.kits.set_list(crate::kits::factory());
    p.sel = p
        .kits
        .shown()
        .iter()
        .position(|&i| p.kits.kit(i).unwrap().name == "DOOM")
        .unwrap();
    picture(&fx, Some(&mut p), &to("kits-doom-confirm.png"));
    let n = fx.p.tracks.len();
    assert_eq!(p.kits.rows.len(), n, "every track in the confirm list");
    let click = p
        .kits
        .rows
        .iter()
        .position(|r| fx.p.track(r.track).unwrap().name == "CLICK")
        .unwrap();
    assert!(p.kits.rows[click].part.is_none());
    // PgDn to CLICK's row, Right gives it a strip, Left takes it back.
    for _ in 0..click {
        key(&mut p, &fx, Key::PageDown);
    }
    assert_eq!(p.kits.msel, click);
    let said = key(&mut p, &fx, Key::Right);
    assert!(
        matches!(&said[..], [PanelOut::Say(s, false)] if s.starts_with("CLICK: ")),
        "{said:?}"
    );
    key(&mut p, &fx, Key::Left);
    assert!(p.kits.rows[click].part.is_none());
    // Enter: one op, the A/B waits for it.
    let outs = key(&mut p, &fx, Key::Enter);
    let op = outs
        .iter()
        .find_map(|o| match o {
            PanelOut::Op(op) => Some(op.clone()),
            _ => None,
        })
        .expect("APPLY is an op");
    assert!(op.undoable());
    crate::ops::apply(&mut fx.p, &op).unwrap();
    fx.version += 1;
    assert_eq!(p.strips.ab.as_ref().map(|a| a.track), Some(KIT_AB));
    let kick = fx.p.tracks.iter().find(|t| t.name == "KICK").unwrap();
    assert!(kick.x.parent.is_some(), "into a new DRUMS folder");
    assert!(fx.p.tracks.iter().any(|t| t.name == "VERB"));
    let _ = p.strips.poll(&fx.st, fx.version);
    picture(&fx, Some(&mut p), &to("kits-doom-applied.png"));
    picture(&fx, None, &to("kits-mix-after.png"));
    // Closing the panel keeps what was applied and ends the A/B.
    p.close();
    assert!(p.strips.ab.is_none());
    // The track menu's STRIP KIT... opens the panel for that track.
    let tid = fx.p.tracks[0].id;
    let t = fx.p.track(tid).unwrap().clone();
    let bounds = R::new(0.0, 0.0, W, H);
    let m = crate::ui::trackmenu::TrackMenu::open(&t, 100.0, 100.0, bounds);
    assert!(m.items.contains(&crate::ui::trackmenu::Item::Kits));
}
