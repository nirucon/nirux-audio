//! Automation writing while the transport rolls: TOUCH writes while a hand
//! holds a control (and goes back to what was there when it lets go),
//! LATCH keeps writing the last value until the transport stops. Moves
//! come from on-screen faders and knobs, plugin editors, controller
//! faders, and hardware knobs on the input track (the MPK's K1 to K8 and
//! the mod wheel become controller lanes of the track's MIDI clip, which
//! the instrument plays back the same way it heard them).
//!
//! The `Writer` keeps passes; the control thread turns finished passes
//! into one `Op::Batch` (one undo step) when the transport stops.
use crate::model::{
    clip_end, value_at, CcLane, Clip, ClipData, Lane, MidiTake, Project, Target, TrackKind,
};
use crate::ops::Op;
use crate::tempo::TempoMap;

pub use crate::ipc::AutoMode;

/// A control without a release (a hardware knob, a fader) counts as let
/// go after this long without a move (TOUCH).
pub const RELEASE_S: f64 = 0.5;
/// After a touch, the old automation comes back over this many beats.
pub const RETURN_BEATS: f64 = 0.05;
/// The anchor before a pass, so what came before stays as it was.
pub const ANCHOR_BEATS: f64 = 0.001;
/// A latched or held control writes a point at least this often (beats).
const HOLD_STEP: f64 = 0.25;

/// What a pass writes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// An automation lane of a track (track id; 0 = the master).
    Lane(u32, Target),
    /// A MIDI controller (as in `CcLane::cc`) in the track's MIDI clips.
    Cc(u32, u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub key: Key,
    /// (beat, value) as written, in time order.
    pub points: Vec<(f64, f32)>,
    /// The value before the pass (anchors a lane that had no points).
    pub before: Option<f32>,
    /// Held by a hand that will say when it lets go (a mouse, an editor).
    held: bool,
    /// Let go (LATCH keeps writing until the stop).
    released: bool,
    /// When it last moved (seconds on the caller's clock).
    moved_at: f64,
    value: f32,
    // 1.12.0 auto
    /// Taken by a hand but not moved yet: it writes nothing (and the old
    /// automation keeps playing) until the first move, so a click on a
    /// control, or a touch that lets go without a move, never writes
    /// over a lane.
    still: bool,
}

/// The automation writer of the control thread.
#[derive(Debug, Default)]
pub struct Writer {
    pub mode: AutoMode,
    active: Vec<Pass>,
    done: Vec<Pass>,
    last_beat: Option<f64>,
}

impl Writer {
    pub fn on(&self) -> bool {
        self.mode != AutoMode::Off
    }

    /// The keys being written now (the engine stops playing their old
    /// automation).
    pub fn holding(&self) -> Vec<Key> {
        self.active
            .iter()
            .filter(|p| !p.still && !(self.mode == AutoMode::Touch && p.released))
            .map(|p| p.key.clone())
            .collect()
    }

    /// Whether anything waits to be committed or is being written.
    pub fn busy(&self) -> bool {
        self.active.iter().any(|p| !p.still) || !self.done.is_empty()
    }

    fn find(&mut self, key: &Key) -> Option<usize> {
        self.active.iter().position(|p| &p.key == key)
    }

    fn start(&mut self, key: Key, beat: f64, value: f32, before: Option<f32>, now: f64) -> usize {
        self.active.push(Pass {
            key,
            points: vec![(beat, value)],
            before,
            held: false,
            released: false,
            moved_at: now,
            value,
            still: false,
        });
        self.active.len() - 1
    }

    /// A hand moved `key` to `value` at `beat`; `before` is the value it
    /// had (for a lane that has no points yet). Returns true when a new
    /// pass started (the caller holds the key in the engine).
    pub fn moved(
        &mut self,
        key: Key,
        beat: f64,
        value: f32,
        before: Option<f32>,
        now: f64,
    ) -> bool {
        if !self.on() {
            return false;
        }
        self.last_beat = Some(beat);
        match self.find(&key) {
            Some(i) => {
                let p = &mut self.active[i];
                // 1.12.0 auto: the first move of a held control starts
                // its pass here (not where the hand took it).
                if p.still {
                    p.still = false;
                    p.released = false;
                    p.value = value;
                    p.moved_at = now;
                    p.points = vec![(beat, value)];
                    return true;
                }
                let was_released = p.released;
                p.released = false;
                p.value = value;
                p.moved_at = now;
                push(&mut p.points, beat, value);
                // TOUCH: a pass that had let go writes again.
                was_released && self.mode == AutoMode::Touch
            }
            None => {
                self.start(key, beat, value, before, now);
                true
            }
        }
    }

    /// A hand takes (`on`) or lets go of `key`. `value` is its value now.
    /// Returns true when the key's hold in the engine changed.
    pub fn hold(&mut self, key: Key, on: bool, beat: f64, value: f32, now: f64) -> bool {
        if !self.on() {
            return false;
        }
        self.last_beat = Some(beat);
        match (self.find(&key), on) {
            (Some(i), true) => {
                let p = &mut self.active[i];
                let again = p.released;
                p.held = true;
                p.released = false;
                p.moved_at = now;
                again && self.mode == AutoMode::Touch
            }
            (None, true) => {
                // 1.12.0 auto: held, but nothing is written (and the
                // engine keeps playing the lane) until it moves.
                let i = self.start(key, beat, value, Some(value), now);
                let p = &mut self.active[i];
                p.held = true;
                p.still = true;
                p.points.clear();
                false
            }
            (Some(i), false) if self.active[i].still => {
                // Let go without a move: nothing was written.
                self.active.remove(i);
                false
            }
            (Some(i), false) => {
                let p = &mut self.active[i];
                p.held = false;
                push(&mut p.points, beat, p.value);
                p.released = true;
                self.mode == AutoMode::Touch
            }
            (None, false) => false,
        }
    }

    /// Every control tick while the transport rolls. Latched and held
    /// controls keep writing their value; in TOUCH a control without a
    /// release that has been still for `RELEASE_S` lets go. A jump back
    /// (a loop) ends the passes and goes on at `beat`. Returns true when
    /// the keys held in the engine changed.
    pub fn tick(&mut self, beat: f64, now: f64) -> bool {
        if !self.on() || self.active.is_empty() {
            self.last_beat = Some(beat);
            return false;
        }
        let mut changed = false;
        if let Some(last) = self.last_beat {
            if beat + 1e-6 < last {
                // A loop: what was written so far is one pass; the
                // controls still held go on from the loop start.
                for p in self.active.iter_mut().filter(|p| !p.still) {
                    push(&mut p.points, last, p.value);
                }
                let mut keep = Vec::new();
                for p in std::mem::take(&mut self.active) {
                    if p.still {
                        keep.push(p);
                        continue;
                    }
                    let go_on = p.held || (self.mode == AutoMode::Latch) || !p.released;
                    let next = Pass {
                        key: p.key.clone(),
                        points: vec![(beat, p.value)],
                        before: p.before,
                        held: p.held,
                        released: p.released,
                        moved_at: p.moved_at,
                        value: p.value,
                        still: false,
                    };
                    if p.points.len() > 1 || !p.released {
                        self.done.push(p);
                    }
                    if go_on {
                        keep.push(next);
                    } else {
                        changed = true;
                    }
                }
                self.active = keep;
            }
        }
        self.last_beat = Some(beat);
        let mode = self.mode;
        for p in self.active.iter_mut().filter(|p| !p.still) {
            if mode == AutoMode::Touch && !p.held && !p.released && now - p.moved_at >= RELEASE_S {
                push(&mut p.points, beat, p.value);
                p.released = true;
                changed = true;
            }
            let writing = p.held || (mode == AutoMode::Latch) || !p.released;
            if writing {
                let last = p.points.last().map(|x| x.0).unwrap_or(beat);
                if beat - last >= HOLD_STEP {
                    push(&mut p.points, beat, p.value);
                }
            }
        }
        // TOUCH: passes that let go are finished.
        if mode == AutoMode::Touch {
            let (gone, keep): (Vec<Pass>, Vec<Pass>) = std::mem::take(&mut self.active)
                .into_iter()
                .partition(|p| p.released && !p.still);
            self.active = keep;
            self.done.extend(gone);
        }
        changed
    }

    /// The transport stopped (or writing was turned off) at `beat`:
    /// every pass ends there.
    pub fn finish(&mut self, beat: f64) {
        let end = self.last_beat.unwrap_or(beat).max(beat);
        let mode = self.mode;
        for mut p in std::mem::take(&mut self.active) {
            if p.still {
                continue;
            }
            if mode == AutoMode::Latch || p.held || !p.released {
                push(&mut p.points, end, p.value);
            }
            self.done.push(p);
        }
        self.last_beat = None;
    }

    /// The finished passes (to commit).
    pub fn take_done(&mut self) -> Vec<Pass> {
        std::mem::take(&mut self.done)
    }
}

/// Append a point, keeping time order (a point at the same beat
/// replaces the last).
fn push(points: &mut Vec<(f64, f32)>, beat: f64, value: f32) {
    if let Some(last) = points.last_mut() {
        if beat <= last.0 + 1e-9 {
            if (beat - last.0).abs() <= 1e-9 {
                last.1 = value;
            }
            return;
        }
    }
    points.push((beat, value));
}

/// Fewer points with the same shape: a point is kept when it moved more
/// than `tol` from the last kept one; the point before it is kept too
/// (so a still stretch stays still), and the ends always are.
pub fn thin(points: &[(f64, f32)], tol: f32) -> Vec<(f64, f32)> {
    let mut out: Vec<(f64, f32)> = Vec::with_capacity(points.len());
    let n = points.len();
    for (i, &pt) in points.iter().enumerate() {
        let Some(&last) = out.last() else {
            out.push(pt);
            continue;
        };
        if i == n - 1 || (pt.1 - last.1).abs() > tol {
            let prev = points[i - 1];
            if prev.0 > last.0 && (prev.1 - last.1).abs() <= tol && i >= 2 {
                out.push(prev);
            }
            out.push(pt);
        }
    }
    out
}

/// A lane's points with a pass written over them: what was there before
/// the pass and after it stays, the pass replaces its span. `before` is
/// the value before the pass when the lane had no points.
pub fn merge(
    old: &[(f64, f32)],
    pass: &[(f64, f32)],
    before: Option<f32>,
    tol: f32,
) -> Vec<(f64, f32)> {
    let (Some(&(a, _)), Some(&(b, _))) = (pass.first(), pass.last()) else {
        return old.to_vec();
    };
    let mut out: Vec<(f64, f32)> = old
        .iter()
        .copied()
        .filter(|p| p.0 < a - ANCHOR_BEATS)
        .collect();
    let anchor = value_at(old, a).or(before);
    if let Some(v) = anchor {
        if a - ANCHOR_BEATS > 0.0 || !old.is_empty() {
            out.push(((a - ANCHOR_BEATS).max(0.0), v));
        }
    }
    for p in thin(pass, tol) {
        push(&mut out, p.0, p.1);
    }
    if !old.is_empty() {
        let back = b + RETURN_BEATS;
        if let Some(v) = value_at(old, back) {
            push(&mut out, back, v);
        }
        for &p in old.iter().filter(|p| p.0 > back) {
            push(&mut out, p.0, p.1);
        }
    }
    out
}

/// The tolerance for thinning a lane (its unit: dB, pan, a parameter's
/// range, a controller 0..1).
fn tolerance(p: &Project, key: &Key) -> f32 {
    match key {
        Key::Lane(_, Target::Volume) | Key::Lane(_, Target::Send(_)) => 0.05,
        Key::Lane(_, Target::Pan) => 0.002,
        Key::Lane(_, Target::Param(slot, k)) => {
            let range = p
                .slot(*slot)
                .and_then(|s| crate::plugins::find(&s.plugin))
                .and_then(|e| e.params.iter().find(|x| x.key == k.as_str()))
                .map(|x| (x.max - x.min).abs())
                .unwrap_or(1.0);
            range * 0.001
        }
        Key::Cc(..) => 0.5 / 127.0,
    }
}

/// The Ops (one Batch, one undo step) that write the passes into the
/// project: lanes get their points, controller passes go into the MIDI
/// clip under them (made longer when the pass runs past its end) or into
/// a new clip of whole bars.
pub fn commit(p: &Project, tm: &TempoMap, passes: Vec<Pass>) -> Option<Op> {
    let mut ops = Vec::new();
    // Lanes: several passes of one lane are written in order.
    let mut lanes: Vec<(u32, Lane)> = Vec::new();
    let mut clips: Vec<(u32, Clip, bool)> = Vec::new();
    let mut next_new = 0u32;
    for pass in passes {
        if pass.points.is_empty() {
            continue;
        }
        let tol = tolerance(p, &pass.key);
        match &pass.key {
            Key::Lane(track, target) => {
                let i = match lanes
                    .iter()
                    .position(|(t, l)| t == track && &l.target == target)
                {
                    Some(i) => i,
                    None => {
                        let existing = if *track == 0 {
                            p.master.automation.iter().find(|l| &l.target == target)
                        } else {
                            p.track(*track)
                                .and_then(|t| t.automation.iter().find(|l| &l.target == target))
                        };
                        if *track != 0 && p.track(*track).is_none() {
                            continue;
                        }
                        lanes.push((
                            *track,
                            existing.cloned().unwrap_or(Lane {
                                target: target.clone(),
                                points: Vec::new(),
                                on: true,
                            }),
                        ));
                        lanes.len() - 1
                    }
                };
                let lane = &mut lanes[i].1;
                lane.points = merge(&lane.points, &pass.points, pass.before, tol);
                lane.on = true;
            }
            Key::Cc(track, cc) => {
                let Some(t) = p.track(*track).filter(|t| t.kind == TrackKind::Instrument) else {
                    continue;
                };
                let a = pass.points[0].0;
                let b = pass.points[pass.points.len() - 1].0;
                // The clip being written already, else the one under the
                // start, else a new one.
                let i = match clips.iter().position(|(tr, c, _)| {
                    tr == track && c.start <= a + 1e-9 && a < clip_end(c, tm) + 1e-9
                }) {
                    Some(i) => i,
                    None => {
                        let under = t
                            .clips
                            .iter()
                            .filter(|c| matches!(c.data, ClipData::Midi { .. }))
                            .find(|c| c.start <= a + 1e-9 && a < clip_end(c, tm));
                        match under {
                            Some(c) => clips.push((*track, Clip::clone(c), false)),
                            None => {
                                let (bar, _, _) = tm.bar_of(a);
                                let start = tm.bar_start(bar);
                                next_new += 1;
                                clips.push((
                                    *track,
                                    Clip {
                                        color: None,
                                        comp: Vec::new(),
                                        x: Default::default(),
                                        id: 0,
                                        start,
                                        name: format!("{} automation {next_new}", t.name),
                                        mute: false,
                                        take: 0,
                                        data: ClipData::Midi {
                                            looped: None,
                                            len: (tm.next_bar_line(a + 1e-6) - start).max(1e-3),
                                            takes: vec![MidiTake::default()],
                                        },
                                    },
                                    true,
                                ));
                            }
                        }
                        clips.len() - 1
                    }
                };
                let clip = &mut clips[i].1;
                let start = clip.start;
                if b > clip_end(clip, tm) {
                    let end = tm.next_bar_line(b - 1e-6).max(b);
                    if let ClipData::Midi { len, .. } = &mut clip.data {
                        *len = end - start;
                    }
                }
                let take_i = clip.take;
                if let ClipData::Midi { takes, .. } = &mut clip.data {
                    if takes.is_empty() {
                        takes.push(MidiTake::default());
                    }
                    let ti = take_i.min(takes.len() - 1);
                    let take = &mut takes[ti];
                    let rel: Vec<(f64, f32)> = pass
                        .points
                        .iter()
                        .map(|&(x, v)| ((x - start).max(0.0), v))
                        .collect();
                    let lane: &mut CcLane = take.lane_mut(*cc);
                    // Controllers are steps: no anchors, no return ramp.
                    let (ra, rb) = (rel[0].0, rel[rel.len() - 1].0);
                    let mut pts: Vec<(f64, f32)> =
                        lane.points.iter().copied().filter(|q| q.0 < ra).collect();
                    pts.extend(thin(&rel, tol));
                    pts.extend(lane.points.iter().copied().filter(|q| q.0 > rb));
                    lane.points = pts;
                }
            }
        }
    }
    for (track, lane) in lanes {
        ops.push(Op::SetLane { track, lane });
    }
    for (track, clip, new) in clips {
        if new {
            ops.push(Op::AddClip { track, clip });
        } else {
            ops.push(Op::SetClip { clip });
        }
    }
    (!ops.is_empty()).then_some(Op::Batch { ops })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Time, Track};
    use crate::ops;
    use std::sync::Arc;

    fn w(mode: AutoMode) -> Writer {
        Writer {
            mode,
            ..Default::default()
        }
    }

    #[test]
    fn touch_writes_while_moving_and_lets_go() {
        let mut wr = w(AutoMode::Touch);
        let k = Key::Lane(1, Target::Volume);
        assert!(wr.moved(k.clone(), 1.0, -6.0, Some(0.0), 0.0));
        assert_eq!(wr.holding(), vec![k.clone()]);
        assert!(!wr.moved(k.clone(), 1.5, -9.0, None, 0.2));
        assert!(!wr.tick(1.8, 0.5));
        // Still for RELEASE_S: let go.
        assert!(wr.tick(2.4, 0.71));
        assert!(wr.holding().is_empty());
        let done = wr.take_done();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].points.first(), Some(&(1.0, -6.0)));
        assert_eq!(done[0].points.last(), Some(&(2.4, -9.0)));
    }

    #[test]
    fn latch_writes_until_the_stop() {
        let mut wr = w(AutoMode::Latch);
        let k = Key::Lane(1, Target::Pan);
        wr.moved(k.clone(), 0.0, 0.5, Some(0.0), 0.0);
        for i in 1..40 {
            wr.tick(i as f64 * 0.1, i as f64 * 0.05);
        }
        assert_eq!(wr.holding(), vec![k]);
        wr.finish(4.0);
        let done = wr.take_done();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].points.last(), Some(&(4.0, 0.5)));
        assert!(done[0].points.len() > 10, "latched points every HOLD_STEP");
    }

    #[test]
    fn a_held_mouse_does_not_let_go_while_still() {
        let mut wr = w(AutoMode::Touch);
        let k = Key::Lane(2, Target::Param(5, "cutoff".into()));
        // 1.12.0 auto: taking it writes nothing; the first move does.
        assert!(!wr.hold(k.clone(), true, 1.0, 0.3, 0.0));
        assert!(wr.holding().is_empty());
        assert!(wr.moved(k.clone(), 1.2, 0.3, None, 0.1));
        wr.tick(3.0, 5.0);
        assert_eq!(wr.holding(), vec![k.clone()]);
        assert!(wr.hold(k, false, 3.5, 0.3, 5.5));
        wr.tick(3.6, 5.6);
        let done = wr.take_done();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].points.last().unwrap().0, 3.5);
    }

    // 1.12.0 auto
    #[test]
    fn a_touch_without_a_move_writes_nothing_in_touch_and_latch() {
        for mode in [AutoMode::Touch, AutoMode::Latch] {
            let mut wr = w(mode);
            let k = Key::Lane(1, Target::Pan);
            // A click on the pan knob while it plays: taken, let go.
            assert!(!wr.hold(k.clone(), true, 4.0, 0.0, 0.0));
            for i in 1..30 {
                wr.tick(4.0 + i as f64 * 0.1, i as f64 * 0.1);
                assert!(wr.holding().is_empty(), "{mode:?}: the lane keeps playing");
            }
            assert!(!wr.hold(k.clone(), false, 7.0, 0.0, 3.0));
            assert!(!wr.busy());
            wr.finish(16.0);
            assert!(wr.take_done().is_empty(), "{mode:?}: nothing written");
        }
    }

    #[test]
    fn touch_and_latch_write_only_from_the_first_move() {
        // TOUCH: held from beat 2, moved from 6 to 8, let go at 10: the
        // pass is 6..10 (and the merge comes back to the old line after).
        let mut wr = w(AutoMode::Touch);
        let k = Key::Lane(1, Target::Volume);
        wr.hold(k.clone(), true, 2.0, -6.0, 0.0);
        wr.tick(4.0, 1.0);
        assert!(wr.moved(k.clone(), 6.0, -3.0, None, 2.0));
        wr.moved(k.clone(), 8.0, 0.0, None, 3.0);
        wr.tick(9.0, 3.5);
        wr.hold(k.clone(), false, 10.0, 0.0, 4.0);
        wr.tick(10.1, 4.1);
        let done = wr.take_done();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].points.first().unwrap().0, 6.0);
        assert_eq!(done[0].points.last().unwrap().0, 10.0);
        let old = vec![(0.0, -10.0), (16.0, -10.0)];
        let m = merge(&old, &done[0].points, None, 0.01);
        assert_eq!(value_at(&m, 5.9), Some(-10.0), "before the move: as drawn");
        assert_eq!(
            value_at(&m, 10.0 + RETURN_BEATS),
            Some(-10.0),
            "after: as drawn"
        );
        assert_eq!(value_at(&m, 14.0), Some(-10.0));
        // LATCH: from the first move to the stop, nothing before it.
        let mut wr = w(AutoMode::Latch);
        wr.hold(k.clone(), true, 2.0, -6.0, 0.0);
        wr.tick(5.0, 1.0);
        wr.moved(k.clone(), 6.0, -3.0, None, 2.0);
        wr.hold(k.clone(), false, 7.0, -3.0, 2.5);
        for i in 0..20 {
            wr.tick(7.0 + i as f64 * 0.25, 3.0 + i as f64 * 0.1);
        }
        wr.finish(12.0);
        let done = wr.take_done();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].points.first().unwrap().0, 6.0);
        assert_eq!(done[0].points.last().unwrap().0, 12.0);
    }

    #[test]
    fn a_loop_makes_a_pass_per_round() {
        let mut wr = w(AutoMode::Latch);
        let k = Key::Cc(1, 74);
        wr.moved(k.clone(), 2.0, 0.2, None, 0.0);
        wr.tick(3.9, 1.0);
        wr.tick(0.1, 1.1);
        wr.tick(1.0, 1.5);
        wr.finish(1.2);
        let done = wr.take_done();
        assert_eq!(done.len(), 2);
        assert_eq!(done[0].points.last().unwrap().0, 3.9);
        assert_eq!(done[1].points[0].0, 0.1);
    }

    #[test]
    fn off_writes_nothing() {
        let mut wr = w(AutoMode::Off);
        assert!(!wr.moved(Key::Cc(1, 1), 0.0, 0.5, None, 0.0));
        wr.finish(1.0);
        assert!(wr.take_done().is_empty());
    }

    #[test]
    fn merge_keeps_the_rest_and_comes_back() {
        let old = vec![(0.0, -10.0), (8.0, -10.0)];
        let pass = vec![(2.0, -3.0), (3.0, -3.0), (4.0, -6.0)];
        let m = merge(&old, &pass, None, 0.01);
        assert_eq!(m[0], (0.0, -10.0));
        assert_eq!(value_at(&m, 1.0), Some(-10.0));
        assert!((value_at(&m, 2.0).unwrap() + 3.0).abs() < 1e-6);
        assert!((value_at(&m, 4.0).unwrap() + 6.0).abs() < 1e-6);
        assert_eq!(value_at(&m, 4.0 + RETURN_BEATS), Some(-10.0));
        assert_eq!(value_at(&m, 7.0), Some(-10.0));
        // A lane with nothing: the value before stays before.
        let m = merge(&[], &pass, Some(0.0), 0.01);
        assert_eq!(value_at(&m, 1.0), Some(0.0));
        assert_eq!(value_at(&m, 5.0), Some(-6.0));
    }

    #[test]
    fn thinning_keeps_still_stretches_still() {
        let mut pts = Vec::new();
        for i in 0..100 {
            pts.push((i as f64 * 0.01, 0.5));
        }
        pts.push((1.0, 0.9));
        let t = thin(&pts, 0.01);
        assert!(t.len() <= 4, "{t:?}");
        // Still until just before the jump.
        assert!((value_at(&t, 0.98).unwrap() - 0.5).abs() < 1e-6);
    }

    fn project() -> Project {
        let mut p = Project::new("t");
        p.time = Time::default();
        let mut t = Track::new(1, "SYNTH", TrackKind::Instrument);
        t.clips.push(Arc::new(Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 7,
            start: 4.0,
            name: "c".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 4.0,
                takes: vec![MidiTake::default()],
            },
        }));
        p.tracks.push(Arc::new(t));
        p.next_id = 100;
        p
    }

    #[test]
    fn commit_writes_lanes_and_clip_controllers_in_one_step() {
        let mut p = project();
        let tm = TempoMap::new(&p.time, 48000);
        let passes = vec![
            Pass {
                key: Key::Lane(1, Target::Volume),
                points: vec![(1.0, -6.0), (2.0, -12.0)],
                before: Some(0.0),
                held: false,
                released: true,
                moved_at: 0.0,
                value: -12.0,
                still: false,
            },
            Pass {
                key: Key::Cc(1, 74),
                points: vec![(5.0, 0.2), (6.0, 0.8), (9.0, 0.8)],
                before: None,
                held: false,
                released: true,
                moved_at: 0.0,
                value: 0.8,
                still: false,
            },
            Pass {
                key: Key::Cc(1, 1),
                points: vec![(12.5, 0.4), (13.0, 0.6)],
                before: None,
                held: false,
                released: true,
                moved_at: 0.0,
                value: 0.6,
                still: false,
            },
        ];
        let op = commit(&p, &tm, passes).unwrap();
        let mut h = ops::History::default();
        h.apply(&mut p, &op).unwrap();
        let t = p.track(1).unwrap();
        let lane = t
            .automation
            .iter()
            .find(|l| l.target == Target::Volume)
            .unwrap();
        assert_eq!(lane.value_at(0.5), Some(0.0));
        assert_eq!(lane.value_at(2.0), Some(-12.0));
        // The clip under the pass grew to the bar after it.
        let c = t.clips.iter().find(|c| c.id == 7).unwrap();
        assert_eq!(clip_end(c, &tm), 12.0);
        let cc = &c.midi().unwrap().cc;
        let l74 = cc.iter().find(|l| l.cc == 74).unwrap();
        assert_eq!(l74.points.first(), Some(&(1.0, 0.2)));
        // The mod wheel after the clip: a new clip of whole bars.
        let n = t.clips.iter().find(|c| c.id != 7).unwrap();
        assert_eq!(n.start, 12.0);
        assert_eq!(clip_end(n, &tm), 16.0);
        // One undo step.
        h.undo(&mut p);
        assert!(p.track(1).unwrap().automation.is_empty());
        assert_eq!(p.track(1).unwrap().clips.len(), 1);
    }
}
