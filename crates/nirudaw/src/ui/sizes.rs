//! 1.6.2 sizes: the Record view's track sizes. COMPACT, MEDIUM, LARGE
//! and XL for all tracks or the selected ones, a free zoom of all tracks
//! (`Ctrl+Alt+wheel`), FIT (every track in the window), FOCUS (the
//! selected tracks LARGE, the rest COMPACT, and back) and four saved
//! views (F5 to F8: the heights, the scroll and the zoom).
//!
//! Everything here works on a set of track ids, so a folder and its
//! tracks (or any other set) can be sized the same way.
use crate::model::{Project, TrackKind};
use crate::ops::Op;
use crate::views::{clamp, SavedView, Size, MIN_H, SIZES, SLOTS};

/// Track id and header height, for many tracks.
pub type Heights = Vec<(u32, u16)>;

/// What the SIZE menu (and the keys) can do.
#[derive(Clone, Debug, PartialEq)]
pub enum SizeAct {
    All(Size),
    Selected(Size),
    /// One step bigger (true) or smaller, all tracks or the selected.
    Step {
        up: bool,
        selected: bool,
    },
    Fit,
    Focus,
    SaveView(u8),
    Recall(u8),
    DeleteView(u8),
    /// 1.6.3 rec: type a name for a saved view.
    RenameView(u8),
    /// 1.19 editx: the LAYOUTS heading (says what a view keeps).
    Layouts,
}

/// The selected tracks: the selected track (with its edit group while
/// group editing is on), the picked tracks (1.6.5: Ctrl+click and
/// Shift+click on headers) and the tracks of the selected clips, in the
/// project's order.
pub fn selected(
    p: &Project,
    track: Option<u32>,
    picked: &[u32],
    clips: &[u32],
    groups_on: bool,
) -> Vec<u32> {
    let mut want: Vec<u32> = picked.to_vec();
    if let Some(t) = track.and_then(|id| p.track(id)) {
        want.push(t.id);
        if let (true, Some(g)) = (groups_on, t.x.group) {
            want.extend(
                p.tracks
                    .iter()
                    .filter(|x| x.x.group == Some(g))
                    .map(|x| x.id),
            );
        }
    }
    for t in &p.tracks {
        if t.clips.iter().any(|c| clips.contains(&c.id)) {
            want.push(t.id);
        }
    }
    // 1.6.2: a selected folder brings its tracks (FOCUS on a folder
    // focuses everything in it).
    let want = with_subtrees(p, &want);
    p.tracks
        .iter()
        .map(|t| t.id)
        .filter(|id| want.contains(id))
        .collect()
}

/// `ids` with everything inside the folders among them, in the project's
/// order.
pub fn with_subtrees(p: &Project, ids: &[u32]) -> Vec<u32> {
    let mut want: Vec<u32> = ids.to_vec();
    for &id in ids {
        if p.is_folder(id) {
            want.extend(p.descendants(id));
        }
    }
    p.tracks
        .iter()
        .map(|t| t.id)
        .filter(|id| want.contains(id))
        .collect()
}

/// Every track, in order.
pub fn all(p: &Project) -> Vec<u32> {
    p.tracks.iter().map(|t| t.id).collect()
}

/// `ids` at height `h` (None when nothing changes).
pub fn set(p: &Project, ids: &[u32], h: u16) -> Option<Op> {
    let h = clamp(h);
    let heights: Vec<(u32, u16)> = ids
        .iter()
        .filter(|id| p.track(**id).is_some_and(|t| t.height != h))
        .map(|id| (*id, h))
        .collect();
    (!heights.is_empty()).then_some(Op::SetHeights { heights })
}

/// One step up or down for each of `ids` from its own height.
pub fn step(p: &Project, ids: &[u32], up: bool) -> Option<Op> {
    let heights: Vec<(u32, u16)> = ids
        .iter()
        .filter_map(|id| p.track(*id))
        .map(|t| (t.id, Size::step(t.height, up).height()))
        .filter(|(id, h)| p.track(*id).is_some_and(|t| t.height != *h))
        .collect();
    (!heights.is_empty()).then_some(Op::SetHeights { heights })
}

/// All heights times `f` (the free zoom), kept in range.
pub fn scaled(p: &Project, f: f32) -> Vec<(u32, u16)> {
    p.tracks
        .iter()
        .map(|t| (t.id, clamp((t.height as f32 * f).round() as u16)))
        .collect()
}

/// FIT: the one height at which `n` tracks fill `room` pixels (what
/// open automation lanes take is already out of `room`), at least
/// COMPACT (then the view scrolls), at most XL.
pub fn fit_height(n: usize, room: f32) -> u16 {
    if n == 0 {
        return Size::Medium.height();
    }
    let h = (room / n as f32).floor();
    (h.max(Size::Compact.height() as f32) as u16).min(Size::Xl.height())
}

/// FOCUS: the heights to keep for going back, and the heights now:
/// `sel` LARGE (or as they are when bigger), the rest COMPACT.
pub fn focus(p: &Project, sel: &[u32]) -> (Heights, Heights) {
    let prev: Vec<(u32, u16)> = p.tracks.iter().map(|t| (t.id, t.height)).collect();
    let now = p
        .tracks
        .iter()
        .map(|t| {
            let h = if sel.contains(&t.id) {
                t.height.max(Size::Large.height())
            } else {
                Size::Compact.height()
            };
            (t.id, h)
        })
        .collect();
    (prev, now)
}

/// The heights in `heights` that differ from the project's.
pub fn changes(p: &Project, heights: &[(u32, u16)]) -> Option<Op> {
    let heights: Vec<(u32, u16)> = heights
        .iter()
        .filter(|(id, h)| p.track(*id).is_some_and(|t| t.height != clamp(*h)))
        .copied()
        .collect();
    (!heights.is_empty()).then_some(Op::SetHeights { heights })
}

/// A view's name, made from what it shows: the tracks that are bigger
/// than the rest ("VIEW 2: KICK, SNARE +2"), or the size they all have.
pub fn view_name(p: &Project, slot: u8, heights: &[(u32, u16)]) -> String {
    let min = heights.iter().map(|x| x.1).min().unwrap_or(64);
    let max = heights.iter().map(|x| x.1).max().unwrap_or(64);
    if min == max || heights.is_empty() {
        return format!("VIEW {slot}: ALL {}", Size::of(max).name());
    }
    let big: Vec<String> = heights
        .iter()
        .filter(|x| x.1 > min)
        .filter_map(|(id, _)| p.track(*id))
        .map(|t| super::widgets::track_name(t).to_uppercase())
        .collect();
    let more = big.len().saturating_sub(2);
    let shown: Vec<&str> = big.iter().take(2).map(|s| s.as_str()).collect();
    let mut s = format!("VIEW {slot}: {}", shown.join(", "));
    if more > 0 {
        s.push_str(&format!(" +{more}"));
    }
    s
}

/// SAVE VIEW into `slot`: the project's views with this one in it.
pub fn save(p: &Project, slot: u8, scroll_y: f32, scroll_x: f64, ppb: f32) -> Op {
    let heights: Vec<(u32, u16)> = p.tracks.iter().map(|t| (t.id, t.height)).collect();
    // 1.6.3 rec: a typed name stays when the view is saved again.
    let typed = p
        .views
        .iter()
        .find(|v| v.slot == slot && v.named)
        .map(|v| v.name.clone());
    let named = typed.is_some();
    let name = typed.unwrap_or_else(|| view_name(p, slot, &heights));
    let mut views: Vec<SavedView> = p.views.iter().filter(|v| v.slot != slot).cloned().collect();
    // 1.19 editx: the layout the frame added last time stays until the
    // frame adds the new one.
    let layout = p
        .views
        .iter()
        .find(|v| v.slot == slot)
        .and_then(|v| v.layout.clone());
    views.push(SavedView {
        slot,
        name,
        named,
        heights,
        scroll_y,
        scroll_x,
        ppb,
        layout,
    });
    views.sort_by_key(|v| v.slot);
    Op::SetViews { views }
}

// 1.6.3 rec
/// View `slot` named `name` (empty: its own name, made from what it
/// shows, again). None when there is no such view or nothing changes.
pub fn rename(p: &Project, slot: u8, name: &str) -> Option<Op> {
    let name = name.trim();
    let mut views = p.views.clone();
    let v = views.iter_mut().find(|v| v.slot == slot)?;
    let (new, named) = if name.is_empty() {
        (view_name(p, slot, &v.heights), false)
    } else {
        (name.to_string(), true)
    };
    if v.name == new && v.named == named {
        return None;
    }
    v.name = new;
    v.named = named;
    Some(Op::SetViews { views })
}

/// The views without `slot`.
pub fn delete(p: &Project, slot: u8) -> Option<Op> {
    p.views
        .iter()
        .any(|v| v.slot == slot)
        .then(|| Op::SetViews {
            views: p.views.iter().filter(|v| v.slot != slot).cloned().collect(),
        })
}

/// The first free view slot (or the last one when all are taken).
pub fn free_slot(p: &Project) -> u8 {
    (1..=SLOTS)
        .find(|s| !p.views.iter().any(|v| v.slot == *s))
        .unwrap_or(SLOTS)
}

/// The SIZE menu's rows.
pub fn menu_items(p: &Project, has_sel: bool, focused: bool) -> Vec<(String, SizeAct)> {
    let mut v: Vec<(String, SizeAct)> = SIZES
        .iter()
        .map(|s| (format!("ALL TRACKS {}", s.name()), SizeAct::All(*s)))
        .collect();
    if has_sel {
        v.extend(
            SIZES
                .iter()
                .map(|s| (format!("SELECTED {}", s.name()), SizeAct::Selected(*s))),
        );
    }
    v.push(("FIT ALL TRACKS IN THE WINDOW".into(), SizeAct::Fit));
    v.push((
        if focused {
            "FOCUS OFF (THE SIZES BEFORE)".into()
        } else {
            "FOCUS ON THE SELECTED TRACKS".into()
        },
        SizeAct::Focus,
    ));
    // 1.19 editx: the views are layouts too.
    v.push((
        "LAYOUTS: A VIEW KEEPS THE WINDOWS, PANELS AND SPLIT TOO".into(),
        SizeAct::Layouts,
    ));
    for s in 1..=SLOTS {
        match p.views.iter().find(|x| x.slot == s) {
            Some(x) => v.push((format!("F{}  {}", s + 4, x.name), SizeAct::Recall(s))),
            None => v.push((
                format!("SAVE VIEW {s} (SHIFT+F{})", s + 4),
                SizeAct::SaveView(s),
            )),
        }
    }
    for x in &p.views {
        v.push((
            format!("RENAME VIEW {}...", x.slot),
            SizeAct::RenameView(x.slot),
        ));
    }
    for x in &p.views {
        v.push((
            format!("FORGET VIEW {}", x.slot),
            SizeAct::DeleteView(x.slot),
        ));
    }
    v
}

/// The size the SIZE chip shows: the one all tracks share, or "MIX".
pub fn chip_label(p: &Project) -> String {
    let mut it = p.tracks.iter().map(|t| t.height);
    match it.next() {
        None => "SIZE M".into(),
        Some(h0) => {
            if p.tracks.iter().all(|t| t.height == h0) {
                if crate::views::SIZES.iter().any(|s| s.height() == h0) {
                    format!("SIZE {}", Size::of(h0).short())
                } else {
                    "SIZE ~".into()
                }
            } else {
                "SIZE *".into()
            }
        }
    }
}

/// Whether a track header is drawn COMPACT (one line).
pub fn is_compact(h: f32) -> bool {
    h < 44.0
}

/// Whether a header has room for its info line (LARGE and XL).
pub fn has_info(h: f32) -> bool {
    h >= 96.0
}

/// The info line of a LARGE or XL header: what it is and where it goes.
pub fn info_line(p: &Project, t: &crate::model::Track) -> String {
    let kind = match t.kind {
        TrackKind::Audio => "AUDIO",
        TrackKind::Instrument => "INSTRUMENT",
        TrackKind::Bus => "BUS",
        TrackKind::Vca => "VCA",
    };
    let to = t
        .output
        .and_then(|o| p.track(o))
        .map(|b| super::widgets::track_name(b).to_uppercase())
        .unwrap_or_else(|| "MASTER".into());
    let clips = t.clips.len();
    let mut s = if t.kind == TrackKind::Vca {
        kind.to_string()
    } else {
        format!("{kind} > {to}")
    };
    if !t.sends.is_empty() {
        s.push_str(&format!(
            "  {} SEND{}",
            t.sends.len(),
            if t.sends.len() == 1 { "" } else { "S" }
        ));
    }
    if clips > 0 {
        s.push_str(&format!(
            "  {clips} CLIP{}",
            if clips == 1 { "" } else { "S" }
        ));
    }
    s
}

/// The smallest header there is (the free zoom's floor).
pub const FLOOR: u16 = MIN_H;

/// Heights gliding from where they were to where a size change put them
/// (the view scrolls along), over `glide::GLIDE_MS`.
#[derive(Clone, Debug)]
pub struct VGlide {
    gl: Option<super::glide::Glide>,
    from: Vec<(u32, f32)>,
    to: Vec<(u32, f32)>,
    scroll: (f32, f32),
    t0: std::time::Instant,
}

impl VGlide {
    /// None when nothing moves.
    pub fn new(from: Vec<(u32, f32)>, to: Vec<(u32, f32)>, scroll: (f32, f32)) -> Option<VGlide> {
        let moved = from.iter().zip(&to).any(|(a, b)| (a.1 - b.1).abs() > 0.5)
            || (scroll.0 - scroll.1).abs() > 0.5;
        if !moved {
            return None;
        }
        let gl = super::glide::Glide::new(
            [0.0, scroll.0 as f64, 0.0, 0.0],
            [1.0, scroll.1 as f64, 0.0, 0.0],
        );
        Some(VGlide {
            gl,
            from,
            to,
            scroll,
            t0: std::time::Instant::now(),
        })
    }

    /// How far it is (0 to 1, eased) and the scroll now.
    fn now(&self) -> (f32, f32, bool) {
        match &self.gl {
            Some(g) => {
                let (v, done) = g.now();
                (v[0] as f32, v[1] as f32, done)
            }
            None => (1.0, self.scroll.1, true),
        }
    }

    /// Track `id`'s height now (None: not gliding).
    pub fn height(&self, id: u32) -> Option<f32> {
        let (e, _, _) = self.now();
        let a = self.from.iter().find(|x| x.0 == id)?.1;
        let b = self.to.iter().find(|x| x.0 == id)?.1;
        Some(a + (b - a) * e)
    }

    /// Where the scroll ends.
    pub fn scroll_to(&self) -> f32 {
        self.scroll.1
    }

    /// Where each height ends.
    pub fn target(&self) -> &[(u32, f32)] {
        &self.to
    }

    /// The scroll now and whether the glide is over (and the project has
    /// the new heights, or a second went by).
    pub fn step(&self, p: &Project) -> (f32, bool) {
        let (_, s, done) = self.now();
        let caught_up = self.to.iter().all(|(id, h)| {
            p.track(*id)
                .is_none_or(|t| (clamp(t.height) as f32 - h).abs() < 0.5)
        });
        (
            s,
            done && (caught_up || self.t0.elapsed().as_secs_f32() > 1.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Track, TrackKind};
    use std::sync::Arc;

    fn project(n: u32) -> Project {
        let mut p = Project::new("t");
        for i in 0..n {
            p.tracks.push(Arc::new(Track::new(
                i + 1,
                &format!("T{i}"),
                TrackKind::Audio,
            )));
        }
        p
    }

    /// 1.6.2 int: a folder brings its tracks (and folders in it) to a
    /// size and to FOCUS; tracks outside it stay as they are.
    #[test]
    fn a_folder_sizes_and_focuses_with_its_tracks() {
        let mut p = project(5);
        p.next_id = p.next_id.max(100);
        let op = crate::ops::Op::NewFolder {
            ids: vec![2, 3],
            name: "DRUMS".into(),
            index: None,
        };
        crate::ops::apply(&mut p, &op).unwrap();
        let d = p.tracks.iter().find(|t| t.name == "DRUMS").unwrap().id;
        let op = crate::ops::Op::NewFolder {
            ids: vec![3],
            name: "INNER".into(),
            index: None,
        };
        crate::ops::apply(&mut p, &op).unwrap();
        let inner = p.tracks.iter().find(|t| t.name == "INNER").unwrap().id;
        let mut want = vec![d, 2, inner, 3];
        want.sort_by_key(|id| p.tracks.iter().position(|t| t.id == *id));
        assert_eq!(with_subtrees(&p, &[d]), want);
        // The selection: the folder brings everything in it.
        assert_eq!(selected(&p, Some(d), &[], &[], false), want);
        let op = set(&p, &with_subtrees(&p, &[d]), Size::Large.height()).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        for t in &p.tracks {
            let inside = want.contains(&t.id);
            assert_eq!(t.height == Size::Large.height(), inside, "{}", t.name);
        }
        let (_, now) = focus(&p, &selected(&p, Some(d), &[], &[], false));
        for (id, h) in now {
            assert_eq!(h >= Size::Large.height(), want.contains(&id));
        }
    }

    #[test]
    fn sizes_set_step_fit_and_focus() {
        let mut p = project(4);
        let op = set(&p, &all(&p), Size::Compact.height()).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert!(p.tracks.iter().all(|t| t.height == 32));
        assert!(set(&p, &all(&p), 32).is_none(), "nothing changes");
        let op = step(&p, &[2], true).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(p.track(2).unwrap().height, 64);
        assert!(!op.undoable(), "sizes are not undo steps");
        assert_eq!(fit_height(10, 1000.0), 100);
        assert_eq!(fit_height(100, 1000.0), 32);
        assert_eq!(fit_height(2, 1000.0), 180);
        let (prev, now) = focus(&p, &[3]);
        let op = changes(&p, &now).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(p.track(3).unwrap().height, 110);
        assert_eq!(p.track(2).unwrap().height, 32);
        let op = changes(&p, &prev).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(p.track(2).unwrap().height, 64);
        assert_eq!(p.track(3).unwrap().height, 32);
    }

    #[test]
    fn views_save_recall_name_and_forget() {
        let mut p = project(3);
        let (_, now) = focus(&p, &[1]);
        let op = changes(&p, &now).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        let op = save(&p, free_slot(&p), 40.0, 8.0, 30.0);
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(p.views.len(), 1);
        assert_eq!(p.views[0].slot, 1);
        assert_eq!(p.views[0].name, "VIEW 1: T0");
        assert_eq!(free_slot(&p), 2);
        // Saved with the project and read back.
        let json = serde_json::to_string(&p).unwrap();
        let q: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(q.views, p.views);
        // An old project has none.
        let old: Project =
            serde_json::from_str(&serde_json::to_string(&project(1)).unwrap()).unwrap();
        assert!(old.views.is_empty());
        let op = delete(&p, 1).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert!(p.views.is_empty());
        assert!(delete(&p, 1).is_none());
        assert_eq!(view_name(&p, 3, &[(1, 64), (2, 64)]), "VIEW 3: ALL MEDIUM");
    }

    #[test]
    fn the_selection_is_the_track_its_group_and_the_clips_tracks() {
        let mut p = project(4);
        Arc::make_mut(&mut p.tracks[2]).x.group = Some(1);
        Arc::make_mut(&mut p.tracks[3]).x.group = Some(1);
        assert_eq!(selected(&p, Some(3), &[], &[], true), vec![3, 4]);
        assert_eq!(selected(&p, Some(3), &[], &[], false), vec![3]);
        assert!(selected(&p, None, &[], &[], true).is_empty());
    }
}
