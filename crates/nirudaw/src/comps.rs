//! 1.11.0 proj: named comps. A clip with takes may keep several comps,
//! COMP 1, COMP 2 ...; one of them plays. The one that plays lives where
//! a comp always lived (`Clip::comp`, its crossfades in `ClipX::xf`, the
//! take in `Clip::take`), so playback, glue, render and the REAPER export
//! use it with no change. The others wait in `ClipX::comps` (the entry
//! of the one that plays keeps only its name). A clip without the list
//! has one comp, COMP 1: older projects load that way. Every change is
//! one `SetClip`, so it is one undo step and an edit group follows it
//! (`groups::follow` copies the clip's comps).
use crate::model::*;

/// The most comps a clip keeps.
pub const MAX: usize = 32;

/// How many comps the clip has (1 without the list).
pub fn count(c: &Clip) -> usize {
    c.x.comps.len().max(1)
}

/// The comp that plays.
pub fn active(c: &Clip) -> usize {
    if c.x.comps.is_empty() {
        0
    } else {
        c.x.active.min(c.x.comps.len() - 1)
    }
}

/// Comp `i`'s name ("COMP 2" unless it has its own).
pub fn name(c: &Clip, i: usize) -> String {
    match c.x.comps.get(i) {
        Some(n) if !n.name.trim().is_empty() => n.name.trim().to_string(),
        _ => format!("COMP {}", i + 1),
    }
}

pub fn names(c: &Clip) -> Vec<String> {
    (0..count(c)).map(|i| name(c, i)).collect()
}

/// The list made (one entry, the comp that plays) when there is none.
fn ensure(c: &mut Clip) {
    if c.x.comps.is_empty() {
        c.x.comps.push(NamedComp::default());
        c.x.active = 0;
    }
    c.x.active = active(c);
}

/// The comp that plays, written into its entry (before another plays).
fn park(c: &mut Clip) {
    let a = active(c);
    let (comp, xf, take, v) = (
        std::mem::take(&mut c.comp),
        std::mem::take(&mut c.x.xf),
        c.take,
        c.x.v,
    );
    let e = &mut c.x.comps[a];
    e.comp = comp;
    e.xf = xf;
    e.take = take;
    e.v = v;
}

/// Entry `i` plays (its data moves to the clip).
fn unpark(c: &mut Clip, i: usize) {
    let last = c.takes().saturating_sub(1);
    let e = &mut c.x.comps[i];
    c.comp = std::mem::take(&mut e.comp);
    c.x.xf = std::mem::take(&mut e.xf);
    c.take = e.take.min(last);
    c.x.v = e.v;
    c.x.active = i;
}

/// The list folded back to nothing when one comp of no name is left.
fn fold(c: &mut Clip) {
    if c.x.comps.len() == 1 && c.x.comps[0].name.trim().is_empty() {
        c.x.comps.clear();
        c.x.active = 0;
    }
}

/// Comp `i` plays. False when it is the one already or not there.
pub fn switch(c: &mut Clip, i: usize) -> bool {
    if i >= count(c) || i == active(c) {
        return false;
    }
    ensure(c);
    park(c);
    unpark(c, i);
    true
}

/// The next comp plays (`back`: the one before), round the list.
pub fn cycle(c: &mut Clip, back: bool) -> bool {
    let n = count(c);
    if n < 2 {
        return false;
    }
    let a = active(c);
    let i = if back { (a + n - 1) % n } else { (a + 1) % n };
    switch(c, i)
}

/// NEW COMP FROM THIS: a new comp that plays take `take` whole; it
/// plays. Returns its index (None: no such take or the list is full).
pub fn new_from_take(c: &mut Clip, take: usize) -> Option<usize> {
    if take >= c.takes() || count(c) >= MAX {
        return None;
    }
    ensure(c);
    park(c);
    c.x.comps.push(NamedComp::default());
    let i = c.x.comps.len() - 1;
    unpark(c, i);
    c.comp.clear();
    c.x.xf.clear();
    c.take = take;
    c.x.v = 1;
    Some(i)
}

/// DUPLICATE COMP: a copy of the comp that plays; the copy plays.
pub fn duplicate(c: &mut Clip) -> Option<usize> {
    if count(c) >= MAX {
        return None;
    }
    ensure(c);
    // The copy's crossfades are its own (1.4.1).
    crate::comp::upgrade(c);
    let a = active(c);
    let mut copy = NamedComp {
        name: String::new(),
        comp: c.comp.clone(),
        xf: c.x.xf.clone(),
        take: c.take,
        v: c.x.v,
    };
    let base = name(c, a);
    if !c.x.comps[a].name.trim().is_empty() {
        copy.name = format!("{base} COPY");
    }
    park(c);
    c.x.comps.push(copy);
    let i = c.x.comps.len() - 1;
    unpark(c, i);
    Some(i)
}

/// Comp `i` is called `name` ("" or "COMP n": its number again).
pub fn rename(c: &mut Clip, i: usize, name: &str) -> bool {
    if i >= count(c) {
        return false;
    }
    let n = name.trim().to_uppercase();
    let n = if n == format!("COMP {}", i + 1) {
        String::new()
    } else {
        n.chars().take(40).collect()
    };
    ensure(c);
    if c.x.comps[i].name == n {
        fold(c);
        return false;
    }
    c.x.comps[i].name = n;
    fold(c);
    true
}

/// Comp `i` goes (never the last one); when it played, the one before
/// it plays.
pub fn delete(c: &mut Clip, i: usize) -> bool {
    if count(c) < 2 || i >= count(c) {
        return false;
    }
    ensure(c);
    let a = active(c);
    if i == a {
        let to = if i > 0 { i - 1 } else { 1 };
        park(c);
        unpark(c, to);
    }
    c.x.comps.remove(i);
    if c.x.active > i {
        c.x.active -= 1;
    }
    fold(c);
    true
}

/// `f` done to every comp that does not play, as if it played (a trim,
/// a split): each is put on a copy of the clip and taken back.
pub fn each_other(c: &mut Clip, mut f: impl FnMut(&mut Clip)) {
    if c.x.comps.len() < 2 {
        return;
    }
    let a = active(c);
    for i in 0..c.x.comps.len() {
        if i == a {
            continue;
        }
        let mut t = c.clone();
        t.x.comps.clear();
        let e = c.x.comps[i].clone();
        t.comp = e.comp;
        t.x.xf = e.xf;
        t.take = e.take;
        t.x.v = e.v;
        f(&mut t);
        let e = &mut c.x.comps[i];
        e.comp = t.comp;
        e.xf = t.x.xf;
        e.take = t.take;
        e.v = t.x.v;
    }
}

/// The takes the comps that do not play use.
pub fn other_takes(c: &Clip) -> Vec<usize> {
    let a = active(c);
    let mut v = Vec::new();
    for (i, e) in c.x.comps.iter().enumerate() {
        if i == a {
            continue;
        }
        if e.comp.is_empty() {
            v.push(e.take);
        } else {
            v.extend(e.comp.iter().map(|s| s.1));
        }
    }
    v
}

/// Every comp's takes renumbered by `map` (`taketools::keep_takes`).
pub fn map_takes(c: &mut Clip, map: impl Fn(usize) -> usize) {
    let a = active(c);
    for (i, e) in c.x.comps.iter_mut().enumerate() {
        if i == a {
            continue;
        }
        e.take = map(e.take);
        for s in e.comp.iter_mut() {
            s.1 = map(s.1);
        }
    }
}

/// A clip cut in two at `units` (frames or beats from its start): each
/// half keeps every comp's part (`l` and `r` have their comps that play
/// cut already).
pub fn split_others(c: &Clip, units: f64, l: &mut Clip, r: &mut Clip) {
    if c.x.comps.len() < 2 {
        return;
    }
    let a = active(c);
    for i in 0..c.x.comps.len() {
        if i == a {
            continue;
        }
        let mut t = c.clone();
        let e = c.x.comps[i].clone();
        t.comp = e.comp;
        t.x.xf = e.xf;
        t.take = e.take;
        t.x.v = e.v;
        if t.comp.is_empty() {
            l.x.comps[i] = c.x.comps[i].clone();
            r.x.comps[i] = c.x.comps[i].clone();
            continue;
        }
        let (ca, cb) = crate::comp::split(&t, units);
        let (xa, xb) = crate::comp::split_xf(&t, units);
        for (side, comp, xf) in [(&mut *l, ca, xa), (&mut *r, cb, xb)] {
            let mut u = side.clone();
            u.x.comps.clear();
            u.comp = comp;
            u.x.xf = xf;
            u.take = e.take;
            u.x.v = e.v;
            crate::comp::tidy(&mut u);
            let s = &mut side.x.comps[i];
            s.comp = u.comp;
            s.xf = u.x.xf;
            s.take = u.take;
        }
    }
}

/// What the comps header and the clip menu say: "COMP 2 of 3".
pub fn label(c: &Clip) -> String {
    let a = active(c);
    if count(c) < 2 {
        name(c, a)
    } else {
        format!("{} ({} of {})", name(c, a), a + 1, count(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(takes: usize) -> Clip {
        Clip {
            id: 1,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: 96_000,
                takes: (0..takes)
                    .map(|k| AudioTake {
                        file: format!("media/t{k}.wav"),
                        src: 0,
                    })
                    .collect(),
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        }
    }

    #[test]
    fn comps_are_made_switched_renamed_and_deleted() {
        let mut c = clip(3);
        // An old clip: one comp, COMP 1, nothing stored.
        crate::comp::swipe(&mut c, 30_000.0, 60_000.0, 1);
        let first = c.comp.clone();
        assert_eq!(count(&c), 1);
        assert_eq!(names(&c), ["COMP 1"]);
        // A new comp from take 3: it plays the take whole.
        assert_eq!(new_from_take(&mut c, 2), Some(1));
        assert!(c.comp.is_empty() && c.take == 2);
        assert_eq!(names(&c), ["COMP 1", "COMP 2"]);
        crate::comp::swipe(&mut c, 10_000.0, 20_000.0, 0);
        let second = c.comp.clone();
        // Switch back: the first comp plays again as it was.
        assert!(switch(&mut c, 0));
        assert_eq!(c.comp, first);
        assert!(cycle(&mut c, false));
        assert_eq!(c.comp, second);
        // Duplicate: the copy plays, the same sections.
        assert_eq!(duplicate(&mut c), Some(2));
        assert_eq!(c.comp, second);
        assert_eq!(active(&c), 2);
        assert!(rename(&mut c, 2, "chorus best"));
        assert_eq!(label(&c), "CHORUS BEST (3 of 3)");
        // The takes the other comps use are kept by DELETE UNUSED TAKES.
        let mut used = other_takes(&c);
        used.sort();
        assert!(used.contains(&1), "{used:?}");
        // Delete the one that plays: the one before plays.
        assert!(delete(&mut c, 2));
        assert_eq!(active(&c), 1);
        assert_eq!(c.comp, second);
        assert!(delete(&mut c, 0));
        assert_eq!(count(&c), 1);
        assert!(c.x.comps.is_empty(), "back to a plain clip");
        assert!(!delete(&mut c, 0), "never the last one");
        assert_eq!(c.comp, second);
        // Cycling one comp does nothing.
        assert!(!cycle(&mut c, true));
    }

    #[test]
    fn a_split_and_a_trim_keep_every_comp_in_place() {
        let mut c = clip(2);
        crate::comp::swipe(&mut c, 20_000.0, 40_000.0, 1);
        new_from_take(&mut c, 1).unwrap();
        crate::comp::swipe(&mut c, 60_000.0, 80_000.0, 0);
        // A left trim of 10 000 frames: both comps move.
        crate::comp::shift(&mut c, 10_000.0);
        switch(&mut c, 0);
        assert_eq!(c.comp, vec![(0.0, 0), (10_000.0, 1), (30_000.0, 0)]);
        switch(&mut c, 1);
        assert_eq!(c.comp, vec![(0.0, 1), (50_000.0, 0), (70_000.0, 1)]);
        // A split at 40 000 through the ops: each half has both comps.
        let mut p = Project::new("t");
        crate::ops::apply(
            &mut p,
            &crate::ops::Op::AddTrack {
                kind: TrackKind::Audio,
                name: "V".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let t = p.tracks[0].id;
        crate::ops::apply(&mut p, &crate::ops::Op::AddClip { track: t, clip: c }).unwrap();
        let id = p.tracks[0].clips[0].id;
        let tm = crate::tempo::TempoMap::new(&p.time, 48_000);
        let at = tm.sample_to_beat(40_000.0);
        crate::ops::apply(&mut p, &crate::ops::Op::SplitClips { ids: vec![id], at }).unwrap();
        let mut l = (*p.tracks[0].clips[0]).clone();
        let mut r = (*p.tracks[0].clips[1]).clone();
        assert_eq!(count(&l), 2);
        assert_eq!(count(&r), 2);
        switch(&mut l, 0);
        switch(&mut r, 0);
        assert_eq!(l.comp, vec![(0.0, 0), (10_000.0, 1), (30_000.0, 0)]);
        assert!(
            r.comp.is_empty() && r.take == 0,
            "COMP 1 right: take 1 only"
        );
        switch(&mut r, 1);
        assert_eq!(r.comp, vec![(0.0, 1), (10_000.0, 0), (30_000.0, 1)]);
    }

    /// A plucked, guitar-like take: notes with harmonics and decays.
    fn pluck(seed: u32, n: usize) -> Vec<f32> {
        let mut v = vec![0.0f32; n];
        let notes = [110.0f32, 146.8, 164.8, 196.0, 220.0, 130.8];
        let step = 9_000;
        for (k, start) in (0..n).step_by(step).enumerate() {
            let f = notes[(k + seed as usize) % notes.len()] * (1.0 + seed as f32 * 0.003);
            for (i, out) in v.iter_mut().enumerate().skip(start) {
                let t = (i - start) as f32 / 48_000.0;
                let env = (-t * 3.5).exp();
                let mut s = 0.0;
                for h in 1..6 {
                    s += (std::f32::consts::TAU * f * h as f32 * t + seed as f32).sin() / h as f32;
                }
                *out += 0.25 * env * s;
            }
        }
        v
    }

    fn max_jump(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    /// Two comps of the same takes, each in turn: every boundary is as
    /// smooth as the takes themselves (no step, no DC), and a comp that
    /// plays from the list sounds exactly as the same comp on a plain
    /// clip.
    #[test]
    fn switching_comps_keeps_every_boundary_click_free() {
        let d = std::env::temp_dir().join(format!("nirudaw-comps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("media")).unwrap();
        let n = 96_000usize;
        let takes: Vec<Vec<f32>> = (0..2).map(|k| pluck(k * 3 + 1, n)).collect();
        for (k, t) in takes.iter().enumerate() {
            crate::engine::media::write_wav_f32(&d.join(format!("media/t{k}.wav")), 48_000, &[t])
                .unwrap();
        }
        let source_jump = takes.iter().map(|t| max_jump(t)).fold(0.0, f32::max);
        let mut c = clip(2);
        c.data = match c.data {
            ClipData::Audio { mut takes, .. } => {
                takes.truncate(2);
                ClipData::Audio {
                    frames: n as u64,
                    takes,
                    fade_in: 0,
                    fade_out: 0,
                    gain_db: 0.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                }
            }
            x => x,
        };
        // COMP 1: take 2 from 20 000 to 41 000; COMP 2: take 2 from
        // 55 500 to 70 300 (boundaries in the middle of notes).
        crate::comp::swipe(&mut c, 20_000.0, 41_000.0, 1);
        new_from_take(&mut c, 0).unwrap();
        crate::comp::swipe(&mut c, 55_500.0, 70_300.0, 1);
        let render_of = |c: &Clip| {
            let mut p = Project::new("comps");
            crate::ops::apply(
                &mut p,
                &crate::ops::Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: "GTR".into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
            let t = p.tracks[0].id;
            crate::ops::apply(
                &mut p,
                &crate::ops::Op::AddClip {
                    track: t,
                    clip: c.clone(),
                },
            )
            .unwrap();
            crate::engine::host::render(&p, &d, 48_000.0, 0, n, 256).0
        };
        for (which, bounds) in [(1usize, [55_500usize, 70_300]), (0, [20_000, 41_000])] {
            if which == 0 {
                assert!(switch(&mut c, 0));
            }
            let y = render_of(&c);
            assert!(y.iter().all(|v| v.is_finite()));
            for b in bounds {
                let w = &y[b - 2_400..b + 2_400];
                let j = max_jump(w);
                assert!(
                    j <= source_jump * 1.5 + 1e-4,
                    "COMP {}: a step of {j} at {b} (the takes' own: {source_jump})",
                    which + 1
                );
                let dc = w.iter().sum::<f32>() / w.len() as f32;
                assert!(dc.abs() < 0.02, "DC {dc} at {b}");
            }
            // The same comp on a plain clip: the same samples.
            let mut plain = c.clone();
            plain.x.comps.clear();
            plain.x.active = 0;
            assert_eq!(render_of(&plain), y, "COMP {}", which + 1);
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
