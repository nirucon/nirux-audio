//! 1.11.0 tools: Record's zoom group, the track height keys, Shift+F10
//! and the clip and track menu rows run from TOOLS and COMMANDS.
use super::*;
use crate::ui::edit_tests::{demo, tmpdir, AUDIO, MELODY};

fn view() -> RecordView {
    RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())))
}

fn ev(ev: MouseEv, x: f32, y: f32) -> Mouse {
    Mouse {
        ev,
        x,
        y,
        mods: Default::default(),
    }
}

fn press(x: f32, y: f32) -> Mouse {
    ev(
        MouseEv::Down {
            button: 1,
            double: false,
        },
        x,
        y,
    )
}

fn key(ch: Option<&str>, sym: u32, alt: bool, shift: bool) -> KeyEvent {
    let mut e = match ch {
        Some(t) => KeyEvent::text(t),
        None => KeyEvent::default(),
    };
    if sym != 0 {
        e.sym = sym;
    }
    e.alt = alt;
    e.shift = shift;
    e
}

fn heights(out: &[Action]) -> Option<Vec<(u32, u16)>> {
    out.iter().find_map(|a| match a {
        Action::Op(Op::SetHeights { heights }) => Some(heights.clone()),
        _ => None,
    })
}

/// The view laid out at `w` by 700.
fn laid(fx: &crate::ui::edit_tests::Fx, w: f32) -> (RecordView, R) {
    let r = R::new(0.0, 0.0, w, 700.0);
    let mut v = view();
    let mut o = Vec::new();
    v.mouse(&ev(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
    (v, r)
}

#[test]
fn the_zoom_group_sits_at_the_ruler_end_and_fits_a_laptop() {
    let dir = tmpdir("tools-zoomgroup");
    let fx = demo(&dir);
    for w in [800.0f32, 1366.0, 1920.0] {
        let (v, r) = laid(&fx, w);
        let g = v.geo(r, &fx.ctx());
        let b = v.zoom_group(&g).expect("a group");
        for (i, x) in b.iter().enumerate() {
            assert!(g.ruler.contains(x.x, x.cy()) && x.right() <= g.ruler.right());
            assert!(x.w >= 20.0 && x.h >= 18.0, "{w} {i} {x:?}");
            if i > 0 {
                assert!(x.x >= b[i - 1].right(), "{w} {i}");
            }
        }
        // At the right end, clear of the toolbar.
        assert!(g.ruler.right() - b[5].right() < 10.0);
        assert!(b[0].x > g.tool.right());
        // Each button says what it does and its key.
        let tips: Vec<String> = b
            .iter()
            .map(|x| v.zoom_tip(&g, &fx.ctx(), x.cx(), x.cy()).unwrap().0)
            .collect();
        assert_eq!(tips[0], "Zoom out (-)");
        assert!(tips[2].contains("(Z)") && tips[3].contains("(Shift+Z)"));
        assert!(tips[5].contains("Alt++"), "{}", tips[5]);
    }
    // A ruler too narrow for it: no group.
    let (v, r) = laid(&fx, 560.0);
    let g = v.geo(r, &fx.ctx());
    assert!(g.ruler.w < 420.0 && v.zoom_group(&g).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_zoom_buttons_zoom_and_size_the_tracks() {
    let dir = tmpdir("tools-zoombuttons");
    let fx = demo(&dir);
    let (mut v, r) = laid(&fx, 1366.0);
    let ctx = fx.ctx();
    let g = v.geo(r, &ctx);
    let b = v.zoom_group(&g).unwrap();
    let ppb = v.ppb;
    // Zoom in: the glide's target is closer.
    let mut o = Vec::new();
    assert!(v.mouse(&press(b[1].cx(), b[1].cy()), r, &ctx, &mut o));
    let target = v.glide.map(|(_, (_, p))| p).unwrap_or(v.ppb);
    assert!(target > ppb * 1.2, "{target} {ppb}");
    v.glide = None;
    v.ppb = ppb;
    let mut o = Vec::new();
    v.mouse(&press(b[0].cx(), b[0].cy()), r, &ctx, &mut o);
    let target = v.glide.map(|(_, (_, p))| p).unwrap_or(v.ppb);
    assert!(target < ppb * 0.9, "{target} {ppb}");
    // FIT: the whole song in the ruler.
    v.glide = None;
    let mut o = Vec::new();
    v.mouse(&press(b[2].cx(), b[2].cy()), r, &ctx, &mut o);
    let (s, p) = v.glide.map(|(_, sp)| sp).unwrap_or((v.scroll_x, v.ppb));
    let end = ctx.project.end_beat(ctx.tm).max(16.0);
    assert_eq!(s, 0.0);
    assert!((p * end as f32) <= g.ruler.w);
    // The track heights: taller, then shorter (every track).
    let mut o = Vec::new();
    v.mouse(&press(b[5].cx(), b[5].cy()), r, &ctx, &mut o);
    let up = heights(&o).expect("taller");
    for (id, h) in &up {
        let t = ctx.project.track(*id).unwrap();
        assert!(*h > t.height, "{id}");
    }
    let (mut v, _) = laid(&fx, 1366.0);
    let mut o = Vec::new();
    v.mouse(&press(b[4].cx(), b[4].cy()), r, &ctx, &mut o);
    let down = heights(&o).expect("shorter");
    for (id, h) in &down {
        assert!(*h < ctx.project.track(*id).unwrap().height, "{id}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn alt_plus_and_alt_minus_size_every_track() {
    let dir = tmpdir("tools-altkeys");
    let fx = demo(&dir);
    let ctx = fx.ctx();
    for (ch, taller) in [("+", true), ("=", true), ("-", false)] {
        let (mut v, _) = laid(&fx, 1366.0);
        let mut o = Vec::new();
        assert!(v.key(&key(Some(ch), 0, true, false), &ctx, &mut o));
        let hs = heights(&o).expect(ch);
        for (id, h) in hs {
            let old = ctx.project.track(id).unwrap().height;
            assert_eq!(h > old, taller, "{ch} {id}");
        }
        assert!(v.glide.is_none(), "the timeline's zoom stays");
    }
    // Plain plus still zooms the timeline (no heights).
    let (mut v, _) = laid(&fx, 1366.0);
    let mut o = Vec::new();
    v.key(&key(Some("+"), 0, false, false), &ctx, &mut o);
    assert!(heights(&o).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shift_f10_opens_the_selections_menu() {
    let dir = tmpdir("tools-f10");
    let mut fx = demo(&dir);
    let f10 = key(None, F10, false, true);
    // A clip selected: its menu, at the clip.
    fx.ui.clips = vec![MELODY];
    let (mut v, _) = laid(&fx, 1366.0);
    let mut o = Vec::new();
    assert!(v.key(&f10, &fx.ctx(), &mut o));
    assert_eq!(v.clip_menu_open(), Some(MELODY));
    v.close_clip_menu();
    // Only a track: the track menu at its header.
    fx.ui.clips.clear();
    fx.ui.track = Some(fx.p.tracks[0].id);
    let mut o = Vec::new();
    v.key(&f10, &fx.ctx(), &mut o);
    assert_eq!(
        v.track_menu.as_ref().map(|m| m.track),
        Some(fx.p.tracks[0].id)
    );
    let at = v.track_menu.as_ref().unwrap().at;
    assert!(v.last_r.get().contains(at.x, at.y));
    v.track_menu = None;
    // Nothing: it says what to select.
    fx.ui.track = None;
    let mut o = Vec::new();
    v.key(&f10, &fx.ctx(), &mut o);
    assert!(o
        .iter()
        .any(|a| matches!(a, Action::Say(s) if s.contains("Select a clip or a track"))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clip_and_track_rows_run_as_if_picked_in_their_menus() {
    use super::super::clipmenu::ClipAct;
    use super::super::trackmenu::{Item, Pos};
    let dir = tmpdir("tools-picks");
    let mut fx = demo(&dir);
    fx.ui.clips = vec![AUDIO];
    let voice = fx.p.find_clip(AUDIO).map(|(t, _)| t.id).unwrap();
    fx.ui.track = Some(voice);
    let (mut v, _) = laid(&fx, 1366.0);
    let ctx = fx.ctx();
    // NORMALIZE from TOOLS: what the clip menu's row sends.
    let mut o = Vec::new();
    v.pick_clip_act(ClipAct::Normalize, &ctx, &mut o);
    assert!(o.iter().any(|a| matches!(
        a,
        Action::Send(ToEngine::Normalize { clips }) if clips == &vec![AUDIO]
    )));
    // DUPLICATE TRACK from TOOLS: the track menu's op.
    let mut o = Vec::new();
    v.pick_track_item(Item::Duplicate, &ctx, &mut o);
    assert!(o
        .iter()
        .any(|a| matches!(a, Action::Op(Op::DuplicateTrack { id, .. }) if *id == voice)));
    assert!(v.track_menu.is_none(), "picked: closed");
    // A row with a page: the track menu stays open on that page.
    let mut o = Vec::new();
    v.pick_track_item(Item::Sizes, &ctx, &mut o);
    let tm = v.track_menu.as_ref().expect("open on its page");
    assert!(tm.items.contains(&Item::SizeTo(0)));
    assert_eq!(tm.hover, Some(Pos::Item(0)));
    let _ = std::fs::remove_dir_all(&dir);
}
