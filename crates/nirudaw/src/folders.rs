//! Folder tracks (1.6.2): a folder is a bus that holds tracks. Its tracks
//! (`TrackX::parent`) follow it in the track list, indented under it in
//! Record and next to it in Mix, and play into it: a track put in a
//! folder whose output was the old place (the master, or the folder it
//! came from) is routed to the new folder, a track routed somewhere else
//! on purpose keeps that. So the engine sees plain bus routing and a
//! folder sounds exactly like the same tracks sent to a bus.
//!
//! On top of the bus: the folder's mute and solo act on everything in it
//! (`muted_by_folder`, `soloed_by_folder`), arming it arms its tracks (the
//! views send one Batch), and moving, copying or deleting it takes its
//! tracks along (`ops`).
//!
//! Folders hold any track: instruments, audio, busses, VCAs and other
//! folders. A track is in at most one folder and a folder never in itself
//! (`normalize` drops a parent that would make a circle).
//!
//! Hiding (`TrackX::hide`) is separate: a hidden track still plays; the
//! Record view leaves a thin "N HIDDEN" row where it was.
use crate::model::*;
use std::sync::Arc;

impl Project {
    /// Whether track `id` is a folder.
    pub fn is_folder(&self, id: u32) -> bool {
        self.track(id).is_some_and(|t| t.x.folder)
    }

    /// The folder track `id` sits in.
    pub fn folder_of(&self, id: u32) -> Option<u32> {
        self.track(id).and_then(|t| t.x.parent)
    }

    /// The tracks directly in folder `id`, in track order.
    pub fn children(&self, id: u32) -> Vec<u32> {
        self.tracks
            .iter()
            .filter(|t| t.x.parent == Some(id))
            .map(|t| t.id)
            .collect()
    }

    /// Every track inside folder `id` (in its folders too), in track
    /// order.
    pub fn descendants(&self, id: u32) -> Vec<u32> {
        self.tracks
            .iter()
            .filter(|t| t.id != id && self.ancestors(t.id).contains(&id))
            .map(|t| t.id)
            .collect()
    }

    /// The folders around track `id`, the nearest first.
    pub fn ancestors(&self, id: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut at = self.folder_of(id);
        while let Some(f) = at {
            if f == id || out.contains(&f) {
                break;
            }
            out.push(f);
            at = self.folder_of(f);
        }
        out
    }

    /// How deep track `id` sits (0: not in a folder).
    pub fn depth(&self, id: u32) -> usize {
        self.ancestors(id).len()
    }

    /// Whether the project has folders at all (everything else stays as
    /// before when it has none).
    pub fn has_folders(&self) -> bool {
        self.tracks
            .iter()
            .any(|t| t.x.folder || t.x.parent.is_some())
    }

    /// The index after the last track of track `i`'s folder contents (i + 1
    /// for a track that is not a folder).
    pub fn subtree_end(&self, i: usize) -> usize {
        let Some(t) = self.tracks.get(i) else {
            return i;
        };
        if !t.x.folder {
            return i + 1;
        }
        let inside = self.descendants(t.id);
        let mut j = i + 1;
        while j < self.tracks.len() && inside.contains(&self.tracks[j].id) {
            j += 1;
        }
        j
    }

    /// Whether a folder around track `id` is muted.
    pub fn muted_by_folder(&self, id: u32) -> bool {
        self.ancestors(id)
            .iter()
            .any(|f| self.track(*f).is_some_and(|t| t.mute))
    }

    /// Whether a folder around track `id` is soloed.
    pub fn soloed_by_folder(&self, id: u32) -> bool {
        self.ancestors(id)
            .iter()
            .any(|f| self.track(*f).is_some_and(|t| t.solo))
    }

    /// Whether track `id` is out of sight in Record: hidden there, or in a
    /// closed folder.
    pub fn hidden_in_record(&self, id: u32) -> bool {
        self.track(id).is_some_and(|t| t.x.hide & HIDE_RECORD != 0) || self.in_closed_folder(id)
    }

    /// Whether track `id` is out of sight in Mix (as for Record).
    pub fn hidden_in_mix(&self, id: u32) -> bool {
        self.track(id).is_some_and(|t| t.x.hide & HIDE_MIX != 0)
            || self
                .ancestors(id)
                .iter()
                .any(|f| self.track(*f).is_some_and(|t| t.x.mix_closed))
    }

    /// The track indexes Mix shows strips for, in order (all of them in
    /// a project without folders or hidden tracks).
    pub fn mix_shown(&self) -> Vec<usize> {
        (0..self.tracks.len())
            .filter(|&i| {
                let t = &self.tracks[i];
                (t.x.hide == 0 && t.x.parent.is_none()) || !self.hidden_in_mix(t.id)
            })
            .collect()
    }

    /// Whether a folder around track `id` is closed.
    pub fn in_closed_folder(&self, id: u32) -> bool {
        self.ancestors(id)
            .iter()
            .any(|f| self.track(*f).is_some_and(|t| t.x.collapsed))
    }

    /// The tracks hidden on purpose (not the ones in closed folders).
    pub fn hidden_count(&self) -> usize {
        self.tracks.iter().filter(|t| t.x.hide != 0).count()
    }
}

/// Put `t` into folder `new` (None: no folder) from `old`, routing it with
/// the move: a track that played into the old place now plays into the
/// new one; one sent somewhere else on purpose keeps that.
pub fn set_parent(t: &mut Track, old: Option<u32>, new: Option<u32>) {
    t.x.parent = new;
    if t.kind != TrackKind::Vca && t.output == old {
        t.output = new;
    }
}

/// Keep the folders sound: a parent must be a folder that exists and not
/// make a circle; a folder is a bus; every folder's tracks follow it
/// (in the order they had). Nothing changes in a project without folders.
pub fn normalize(p: &mut Project) {
    if !p.has_folders() {
        return;
    }
    // Only busses are folders.
    for i in 0..p.tracks.len() {
        if p.tracks[i].x.folder && p.tracks[i].kind != TrackKind::Bus {
            let t = Arc::make_mut(&mut p.tracks[i]);
            t.x.folder = false;
            t.x.collapsed = false;
            t.x.mix_closed = false;
        }
    }
    // Parents that are gone, not folders, or make a circle.
    for i in 0..p.tracks.len() {
        let id = p.tracks[i].id;
        let Some(f) = p.tracks[i].x.parent else {
            continue;
        };
        let bad = f == id || !p.is_folder(f) || {
            // Walk up: a circle comes back to `id`.
            let mut seen = vec![id];
            let mut at = Some(f);
            let mut circle = false;
            while let Some(a) = at {
                if seen.contains(&a) {
                    circle = true;
                    break;
                }
                seen.push(a);
                at = p.folder_of(a);
            }
            circle
        };
        if bad {
            let t = Arc::make_mut(&mut p.tracks[i]);
            t.x.parent = None;
        }
    }
    // The order: each folder followed by its tracks.
    let order = tree_order(p);
    let same = order
        .iter()
        .zip(p.tracks.iter())
        .all(|(&i, t)| p.tracks[i].id == t.id);
    if !same {
        let old = std::mem::take(&mut p.tracks);
        p.tracks = order.into_iter().map(|i| old[i].clone()).collect();
    }
}

/// The track indexes in tree order: the tracks outside folders in their
/// order, each folder followed by its own (depth first).
fn tree_order(p: &Project) -> Vec<usize> {
    fn walk(p: &Project, parent: Option<u32>, out: &mut Vec<usize>) {
        for (i, t) in p.tracks.iter().enumerate() {
            if t.x.parent == parent {
                out.push(i);
                if t.x.folder {
                    walk(p, Some(t.id), out);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(p.tracks.len());
    walk(p, None, &mut out);
    // A track whose parent is not a folder in the walk (cannot happen
    // after the checks, but never lose a track).
    for i in 0..p.tracks.len() {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

/// Where a track inserted at `at` belongs: in the folder right above it,
/// or in the folder of the track above it.
pub fn parent_at(p: &Project, at: usize) -> Option<u32> {
    if at == 0 {
        return None;
    }
    let prev = p.tracks.get(at - 1)?;
    if prev.x.folder && !prev.x.collapsed {
        Some(prev.id)
    } else {
        prev.x.parent
    }
}

/// The tracks of track `id` and everything inside it (for a folder), as
/// a block of indexes (contiguous after `normalize`).
pub fn block(p: &Project, id: u32) -> Option<std::ops::Range<usize>> {
    let i = p.track_index(id)?;
    Some(i..p.subtree_end(i))
}

/// Move track `id` (with what is inside it) into folder `parent` (None:
/// out of folders) at index `index` of the track list (None: at the end
/// of the folder, or right below the folder it came out of).
pub fn move_into(
    p: &mut Project,
    id: u32,
    parent: Option<u32>,
    index: Option<usize>,
) -> Result<(), String> {
    let t = p.track(id).ok_or("no such track")?.clone();
    if let Some(f) = parent {
        if !p.is_folder(f) {
            return Err("that track is not a folder".into());
        }
        if f == id || p.ancestors(f).contains(&id) {
            return Err("a folder cannot go into itself".into());
        }
    }
    let old = t.x.parent;
    let r = block(p, id).ok_or("no such track")?;
    let moved: Vec<Arc<Track>> = p.tracks.drain(r.clone()).collect();
    let at = match (index, parent) {
        (Some(i), _) => {
            // An index counted with the block still in place.
            let i = if i > r.start {
                i.saturating_sub(r.len())
            } else {
                i
            };
            i.min(p.tracks.len())
        }
        (None, Some(f)) => {
            let fi = p.track_index(f).ok_or("no such folder")?;
            p.subtree_end(fi)
        }
        (None, None) => match old {
            // Below the outermost folder it was in.
            Some(o) => {
                let top = p.ancestors(o).last().copied().unwrap_or(o);
                p.track_index(top)
                    .map(|i| p.subtree_end(i))
                    .unwrap_or(r.start.min(p.tracks.len()))
            }
            None => r.start.min(p.tracks.len()),
        },
    };
    for (k, tr) in moved.into_iter().enumerate() {
        p.tracks.insert(at + k, tr);
    }
    let i = p.track_index(id).ok_or("no such track")?;
    set_parent(Arc::make_mut(&mut p.tracks[i]), old, parent);
    normalize(p);
    if crate::ops::has_cycle(p) {
        return Err("that would make a loop of busses".into());
    }
    Ok(())
}

/// A new folder `name` holding `ids` (with what is inside them), where the
/// first of them was (or at `index`, or at the end with none).
pub fn new_folder(
    p: &mut Project,
    ids: &[u32],
    name: &str,
    index: Option<usize>,
) -> Result<u32, String> {
    // The tracks in project order, without those inside another chosen
    // one (they come along with it).
    let mut chosen: Vec<u32> = p
        .tracks
        .iter()
        .filter(|t| ids.contains(&t.id))
        .map(|t| t.id)
        .collect();
    let all = chosen.clone();
    chosen.retain(|id| !p.ancestors(*id).iter().any(|a| all.contains(a)));
    let first = chosen.first().copied();
    let parent = first.and_then(|f| p.folder_of(f));
    let at = match (index, first) {
        (Some(i), _) => i.min(p.tracks.len()),
        (None, Some(f)) => p.track_index(f).unwrap_or(p.tracks.len()),
        (None, None) => p.tracks.len(),
    };
    let fid = p.new_id();
    let mut t = Track::new(fid, name, TrackKind::Bus);
    t.x.folder = true;
    t.x.parent = parent;
    if let Some(src) = first.and_then(|f| p.track(f)) {
        t.color = src.color;
        // It plays where the first track played (the master, or the
        // folder it is in).
        t.output = match src.output {
            Some(o) if Some(o) != parent && o != fid => Some(o),
            _ => parent,
        };
    } else {
        t.output = parent;
    }
    p.tracks.insert(at, Arc::new(t));
    for id in chosen {
        let i = p.track_index(id).ok_or("no such track")?;
        let old = p.tracks[i].x.parent;
        set_parent(Arc::make_mut(&mut p.tracks[i]), old, Some(fid));
    }
    normalize(p);
    if crate::ops::has_cycle(p) {
        return Err("that would make a loop of busses".into());
    }
    Ok(fid)
}

/// Folder `id` becomes a plain bus: its tracks go up a level (into the
/// folder it is in, or out of folders), routed there.
pub fn unfolder(p: &mut Project, id: u32) -> Result<(), String> {
    let f = p.track(id).ok_or("no such track")?.clone();
    if !f.x.folder {
        return Err("that track is not a folder".into());
    }
    let up = f.x.parent;
    for c in p.children(id) {
        let i = p.track_index(c).ok_or("no such track")?;
        set_parent(Arc::make_mut(&mut p.tracks[i]), Some(id), up);
    }
    let i = p.track_index(id).ok_or("no such track")?;
    let t = Arc::make_mut(&mut p.tracks[i]);
    t.x.folder = false;
    t.x.collapsed = false;
    t.x.mix_closed = false;
    normalize(p);
    Ok(())
}

/// The tracks a folder's arm button arms: those inside it that record.
pub fn armable(p: &Project, id: u32) -> Vec<u32> {
    p.descendants(id)
        .into_iter()
        .filter(|c| {
            p.track(*c).is_some_and(|t| {
                matches!(t.kind, TrackKind::Audio | TrackKind::Instrument) && !t.x.rec_safe
            })
        })
        .collect()
}

/// The thin "N HIDDEN" rows of the Record view: for each run of hidden
/// tracks (hidden on purpose, not in a closed folder), the index of its
/// first track and the run's track indexes.
pub fn hidden_runs(p: &Project, hidden: impl Fn(&Track) -> bool) -> Vec<(usize, Vec<usize>)> {
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut run: Vec<usize> = Vec::new();
    for (i, t) in p.tracks.iter().enumerate() {
        if p.in_closed_folder(t.id) {
            continue;
        }
        if hidden(t) {
            run.push(i);
        } else if !run.is_empty() {
            out.push((run[0], std::mem::take(&mut run)));
        }
    }
    if !run.is_empty() {
        out.push((run[0], run));
    }
    out
}

/// The label of a run of hidden tracks: "2 HIDDEN: CLICK, GUIDE VOX".
pub fn hidden_label(p: &Project, run: &[usize]) -> String {
    let names: Vec<String> = run
        .iter()
        .filter_map(|i| p.tracks.get(*i))
        .map(|t| crate::ui::widgets::track_name(t))
        .collect();
    format!("{} HIDDEN: {}", run.len(), names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{apply, History, Op, TrackField};

    fn proj(names: &[&str]) -> Project {
        let mut p = Project::new("f");
        for n in names {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: n.to_string(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        p
    }

    fn id(p: &Project, name: &str) -> u32 {
        p.tracks.iter().find(|t| t.name == name).unwrap().id
    }

    fn names(p: &Project) -> Vec<String> {
        p.tracks.iter().map(|t| t.name.clone()).collect()
    }

    #[test]
    fn a_new_folder_takes_the_chosen_tracks_and_routes_them_into_it() {
        let mut p = proj(&["GTR", "KICK", "SNARE", "VOX"]);
        let (k, s) = (id(&p, "KICK"), id(&p, "SNARE"));
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![s, k],
                name: "DRUMS".into(),
                index: None,
            },
        )
        .unwrap();
        assert_eq!(names(&p), ["GTR", "DRUMS", "KICK", "SNARE", "VOX"]);
        let d = id(&p, "DRUMS");
        assert!(p.is_folder(d));
        assert_eq!(p.track(d).unwrap().kind, TrackKind::Bus);
        assert_eq!(p.children(d), vec![k, s]);
        assert_eq!(p.track(k).unwrap().output, Some(d));
        assert_eq!(p.track(d).unwrap().output, None);
        assert_eq!(p.depth(k), 1);
        assert_eq!(p.subtree_end(1), 4);
    }

    #[test]
    fn a_track_routed_elsewhere_keeps_its_route_in_a_folder() {
        let mut p = proj(&["A", "B"]);
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Bus,
                name: "FX".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let (a, fx) = (id(&p, "A"), id(&p, "FX"));
        apply(
            &mut p,
            &Op::SetTrack {
                id: a,
                field: TrackField::Output(Some(fx)),
            },
        )
        .unwrap();
        let b = id(&p, "B");
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![a, b],
                name: "F".into(),
                index: None,
            },
        )
        .unwrap();
        assert_eq!(p.track(a).unwrap().output, Some(fx));
        assert_eq!(p.track(id(&p, "B")).unwrap().output, Some(id(&p, "F")));
    }

    #[test]
    fn folders_nest_and_never_go_into_themselves() {
        let mut p = proj(&["OH L", "OH R", "KICK"]);
        let (l, r, k) = (id(&p, "OH L"), id(&p, "OH R"), id(&p, "KICK"));
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![l, r],
                name: "OVERHEADS".into(),
                index: None,
            },
        )
        .unwrap();
        let oh = id(&p, "OVERHEADS");
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![oh, k],
                name: "DRUMS".into(),
                index: None,
            },
        )
        .unwrap();
        let d = id(&p, "DRUMS");
        assert_eq!(names(&p), ["DRUMS", "OVERHEADS", "OH L", "OH R", "KICK"]);
        assert_eq!(p.depth(l), 2);
        assert_eq!(p.track(oh).unwrap().output, Some(d));
        assert_eq!(p.track(l).unwrap().output, Some(oh));
        assert_eq!(p.descendants(d), vec![oh, l, r, k]);
        let e = apply(
            &mut p,
            &Op::SetParent {
                id: d,
                parent: Some(oh),
                index: None,
            },
        );
        assert!(e.is_err());
    }

    #[test]
    fn moving_out_and_unfoldering_routes_back_up() {
        let mut p = proj(&["A", "B", "C"]);
        let (a, b, c) = (id(&p, "A"), id(&p, "B"), id(&p, "C"));
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![a, b],
                name: "F".into(),
                index: None,
            },
        )
        .unwrap();
        let f = id(&p, "F");
        apply(
            &mut p,
            &Op::SetParent {
                id: b,
                parent: None,
                index: None,
            },
        )
        .unwrap();
        assert_eq!(names(&p), ["F", "A", "B", "C"]);
        assert_eq!(p.track(b).unwrap().output, None);
        assert_eq!(p.track(b).unwrap().x.parent, None);
        apply(
            &mut p,
            &Op::SetParent {
                id: c,
                parent: Some(f),
                index: None,
            },
        )
        .unwrap();
        assert_eq!(names(&p), ["F", "A", "C", "B"]);
        apply(&mut p, &Op::Unfolder { id: f }).unwrap();
        assert!(!p.has_folders());
        assert_eq!(p.track(a).unwrap().output, None);
        assert_eq!(p.track(c).unwrap().output, None);
    }

    #[test]
    fn moving_a_folder_takes_its_tracks_and_a_moved_track_stays_inside() {
        let mut p = proj(&["A", "B", "C", "D"]);
        let (b, c) = (id(&p, "B"), id(&p, "C"));
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![b, c],
                name: "F".into(),
                index: None,
            },
        )
        .unwrap();
        let f = id(&p, "F");
        assert_eq!(names(&p), ["A", "F", "B", "C", "D"]);
        apply(&mut p, &Op::MoveTrack { id: f, index: 0 }).unwrap();
        assert_eq!(names(&p), ["F", "B", "C", "A", "D"]);
        // A track of the folder moved to the end stays in it (last).
        apply(&mut p, &Op::MoveTrack { id: b, index: 4 }).unwrap();
        assert_eq!(names(&p), ["F", "C", "B", "A", "D"]);
        apply(&mut p, &Op::MoveTrack { id: f, index: 4 }).unwrap();
        assert_eq!(names(&p), ["A", "D", "F", "C", "B"]);
    }

    #[test]
    fn deleting_and_duplicating_a_folder_take_its_tracks() {
        let mut p = proj(&["A", "B", "C"]);
        let (a, b) = (id(&p, "A"), id(&p, "B"));
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![a, b],
                name: "F".into(),
                index: None,
            },
        )
        .unwrap();
        let f = id(&p, "F");
        let mut h = History::default();
        h.apply(
            &mut p,
            &Op::DuplicateTrack {
                id: f,
                clips: true,
                index: None,
                states: Vec::new(),
            },
        )
        .unwrap();
        assert_eq!(names(&p), ["F", "A", "B", "F 2", "A 2", "B 2", "C"]);
        let f2 = id(&p, "F 2");
        assert_eq!(p.children(f2), vec![id(&p, "A 2"), id(&p, "B 2")]);
        assert_eq!(p.track(id(&p, "A 2")).unwrap().output, Some(f2));
        h.apply(&mut p, &Op::RemoveTrack { id: f }).unwrap();
        assert_eq!(names(&p), ["F 2", "A 2", "B 2", "C"]);
        h.undo(&mut p).unwrap();
        h.undo(&mut p).unwrap();
        assert_eq!(names(&p), ["F", "A", "B", "C"]);
    }

    #[test]
    fn a_track_added_under_a_folder_goes_into_it() {
        let mut p = proj(&["A", "B"]);
        let a = id(&p, "A");
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![a],
                name: "F".into(),
                index: None,
            },
        )
        .unwrap();
        let f = id(&p, "F");
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "NEW".into(),
                plugin: None,
                index: Some(2),
            },
        )
        .unwrap();
        assert_eq!(names(&p), ["F", "A", "NEW", "B"]);
        let n = id(&p, "NEW");
        assert_eq!(p.folder_of(n), Some(f));
        assert_eq!(p.track(n).unwrap().output, Some(f));
        // At the end (no index): outside folders.
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "END".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        assert_eq!(p.folder_of(id(&p, "END")), None);
    }

    #[test]
    fn a_project_without_folders_is_left_as_it_is() {
        let mut p = proj(&["A", "B"]);
        let before = p.clone();
        normalize(&mut p);
        assert_eq!(p, before);
        let s = serde_json::to_string(&p.tracks[0].x).unwrap();
        assert_eq!(s, "{}");
    }

    #[test]
    fn hidden_runs_name_their_tracks() {
        let mut p = proj(&["A", "CLICK", "GUIDE VOX", "B", "C"]);
        for n in ["CLICK", "GUIDE VOX", "C"] {
            let i = id(&p, n);
            apply(
                &mut p,
                &Op::SetTrack {
                    id: i,
                    field: TrackField::Hide(HIDE_RECORD),
                },
            )
            .unwrap();
        }
        let runs = hidden_runs(&p, |t| t.x.hide & HIDE_RECORD != 0);
        assert_eq!(runs.len(), 2);
        assert_eq!(hidden_label(&p, &runs[0].1), "2 HIDDEN: CLICK, GUIDE VOX");
        assert_eq!(runs[1].0, 4);
        assert_eq!(p.hidden_count(), 3);
        assert!(p.hidden_in_record(id(&p, "C")));
        assert!(!p.hidden_in_mix(id(&p, "C")));
    }

    #[test]
    fn a_closed_folder_hides_its_tracks_in_record_and_its_strips_in_mix() {
        let mut p = proj(&["A", "B"]);
        let a = id(&p, "A");
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![a],
                name: "F".into(),
                index: None,
            },
        )
        .unwrap();
        let f = id(&p, "F");
        apply(
            &mut p,
            &Op::SetTrack {
                id: f,
                field: TrackField::Collapsed(true),
            },
        )
        .unwrap();
        // Closed in Record only: Mix has its own toggle.
        assert!(p.hidden_in_record(a) && !p.hidden_in_mix(a));
        assert!(!p.hidden_in_record(f));
        assert_eq!(p.hidden_count(), 0);
        apply(
            &mut p,
            &Op::SetTrack {
                id: f,
                field: TrackField::MixCollapsed(true),
            },
        )
        .unwrap();
        assert!(p.hidden_in_mix(a) && !p.hidden_in_mix(f));
        assert_eq!(p.mix_shown().len(), p.tracks.len() - 1);
    }
}
