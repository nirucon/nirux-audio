//! Snapshots and Mutate.
//!
//! Eight snapshots hold the sound of all four tracks and the master
//! (`params::snap_params`, kept in the data words). Recalling one, from
//! the Snapshot parameter, a program change or the editor, morphs every
//! continuous value there over the Morph Time (up to a minute); choices
//! and switches change at the start. A value the user or the host moves
//! during a morph leaves the morph and stays where it was put.
//!
//! Mutate moves the sound a little in a musical direction (the macros,
//! the filter, the envelopes, the effects and the space), never the
//! sources, the levels, the tuning or the routing.
use crate::params::*;
use niruaudio::param::Kind;
use niruaudio::shared::{Gesture, Shared};

/// The data word where snapshot `s` starts (its flags word).
pub fn snap_base(s: usize) -> usize {
    1 + s.min(7) * SNAP_WORDS
}

/// Whether snapshot `s` holds anything.
pub fn stored(shared: &Shared, s: usize) -> bool {
    shared.data_get(snap_base(s)) & 1 != 0
}

/// The editor stores the current sound in snapshot `s` (an undo step,
/// the project marked changed).
pub fn store(shared: &Shared, s: usize) {
    let ids = snap_params();
    let b = snap_base(s);
    shared.data_gesture(true);
    if shared.data_get(0) != DATA_VERSION {
        shared.data_edit(0, DATA_VERSION);
    }
    for (j, &id) in ids.iter().enumerate() {
        shared.data_edit(b + 1 + j, shared.get(id).to_bits());
    }
    shared.data_edit(b, 1);
    shared.data_gesture(false);
}

/// The editor empties snapshot `s`.
pub fn clear(shared: &Shared, s: usize) {
    let b = snap_base(s);
    shared.data_gesture(true);
    for j in 0..SNAP_WORDS {
        shared.data_edit(b + j, 0);
    }
    shared.data_gesture(false);
}

/// The value a snapshot holds for parameter `id` (None when the snapshot
/// is empty or does not hold it).
pub fn value_in(shared: &Shared, s: usize, id: usize) -> Option<f32> {
    if !stored(shared, s) {
        return None;
    }
    let j = snap_params().iter().position(|&p| p == id)?;
    let v = f32::from_bits(shared.data_get(snap_base(s) + 1 + j));
    Some(PARAMS[id].sanitize(v))
}

fn continuous(id: usize) -> bool {
    matches!(PARAMS[id].kind, Kind::Float { .. })
}

/// The morph on the audio thread.
pub struct Morph {
    ids: [usize; SNAP_COUNT],
    from: [f32; SNAP_COUNT],
    to: [f32; SNAP_COUNT],
    written: [f32; SNAP_COUNT],
    active: [bool; SNAP_COUNT],
    t: f32,
    dur: f32,
    running: bool,
    since_write: f32,
    last_param: f32,
    seen: bool,
    current: usize,
    pending: Option<usize>,
}

impl Default for Morph {
    fn default() -> Self {
        Self::new()
    }
}

impl Morph {
    pub fn new() -> Self {
        Morph {
            ids: snap_params(),
            from: [0.0; SNAP_COUNT],
            to: [0.0; SNAP_COUNT],
            written: [0.0; SNAP_COUNT],
            active: [false; SNAP_COUNT],
            t: 1.0,
            dur: 0.0,
            running: false,
            since_write: 0.0,
            last_param: 0.0,
            seen: false,
            current: 0,
            pending: None,
        }
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.t = 1.0;
        self.active = [false; SNAP_COUNT];
        self.pending = None;
    }

    /// The snapshot that sounds (or is being morphed to).
    pub fn current(&self) -> usize {
        self.current
    }

    /// 0..1 while morphing, 1 when done.
    pub fn progress(&self) -> f32 {
        if self.running {
            self.t.clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// Recall snapshot `s` at the next block (a program change).
    pub fn request(&mut self, s: usize) {
        self.pending = Some(s.min(7));
    }

    fn start(&mut self, shared: &Shared, s: usize, values: &[f32], eff: &mut [f32]) {
        self.current = s;
        self.last_param = s as f32;
        if !stored(shared, s) {
            self.running = false;
            return;
        }
        let b = snap_base(s);
        let dur = values[MORPH_TIME] * 0.001;
        let mut any = false;
        for j in 0..SNAP_COUNT {
            let id = self.ids[j];
            let to = PARAMS[id].sanitize(f32::from_bits(shared.data_get(b + 1 + j)));
            let from = eff[id];
            self.from[j] = from;
            self.to[j] = to;
            self.written[j] = values[id];
            self.active[j] = false;
            if to == from {
                continue;
            }
            if continuous(id) && dur > 0.005 {
                self.active[j] = true;
                any = true;
            } else {
                // Choices and switches (and a cut) change at once.
                eff[id] = to;
                shared.set_from_audio(id, to);
                self.written[j] = to;
            }
        }
        self.dur = dur.max(0.005);
        self.t = 0.0;
        self.since_write = 0.0;
        self.running = any;
    }

    /// Once per block: start a morph when the Snapshot value moved (or a
    /// program change asked), and put the morphing values into `eff`.
    pub fn block(&mut self, shared: &Shared, values: &[f32], eff: &mut [f32], dt: f32) {
        let p = values[SNAPSHOT];
        if !self.seen {
            self.seen = true;
            self.last_param = p;
            self.current = p as usize;
        } else if let Some(s) = self.pending.take() {
            self.start(shared, s, values, eff);
        } else if p != self.last_param {
            self.start(shared, (p as usize).min(7), values, eff);
        }
        if !self.running {
            return;
        }
        self.t += dt / self.dur;
        self.since_write += dt;
        let done = self.t >= 1.0;
        // A smooth start and end.
        let x = self.t.clamp(0.0, 1.0);
        let s = x * x * (3.0 - 2.0 * x);
        let write = done || self.since_write >= 0.04;
        if write {
            self.since_write = 0.0;
        }
        for j in 0..SNAP_COUNT {
            if !self.active[j] {
                continue;
            }
            let id = self.ids[j];
            if (values[id] - self.written[j]).abs() > 1e-4 * (1.0 + values[id].abs()) {
                // Moved by hand or by automation: it leaves the morph.
                self.active[j] = false;
                continue;
            }
            let v = if done {
                self.to[j]
            } else {
                self.from[j] + (self.to[j] - self.from[j]) * s
            };
            eff[id] = v;
            if write {
                shared.set_from_audio(id, v);
                self.written[j] = v;
            }
        }
        if done {
            self.running = false;
        }
    }
}

struct Rand(u32);
impl Rand {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn bi(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

/// The values Mutate gives, as (parameter, new value), from the current
/// `values`, an amount 0..1 and a seed. Only values that change.
pub fn mutate(values: &[f32], amount: f32, seed: u32) -> Vec<(usize, f32)> {
    let a = amount.clamp(0.0, 1.0);
    let mut rng = Rand(seed | 1);
    let mut out = Vec::new();
    let put = |id: usize, v: f32, out: &mut Vec<(usize, f32)>| {
        let v = PARAMS[id].sanitize(v);
        if v != values[id] {
            out.push((id, v));
        }
    };
    for t in 0..TRACKS {
        let g = |r: usize| values[tp(t, r)];
        put(
            tp(t, T_DARKNESS),
            (g(T_DARKNESS) + rng.bi() * 40.0 * a).clamp(15.0, 100.0),
            &mut out,
        );
        for r in [T_MOTION, T_LENGTH, T_TEXTURE] {
            put(
                tp(t, r),
                (g(r) + rng.bi() * 40.0 * a).clamp(0.0, 100.0),
                &mut out,
            );
        }
        put(
            tp(t, T_CUTOFF),
            (g(T_CUTOFF) * 2f32.powf(rng.bi() * 1.5 * a)).clamp(150.0, 12000.0),
            &mut out,
        );
        put(
            tp(t, T_RESO),
            (g(T_RESO) + rng.bi() * 20.0 * a).clamp(0.0, 55.0),
            &mut out,
        );
        put(
            tp(t, T_ATTACK),
            (g(T_ATTACK) * 2f32.powf(rng.bi() * 1.5 * a)).clamp(1.0, 20000.0),
            &mut out,
        );
        put(
            tp(t, T_RELEASE),
            (g(T_RELEASE) * 2f32.powf(rng.bi() * 1.5 * a)).clamp(30.0, 30000.0),
            &mut out,
        );
        for r in [T_FX1_AMT, T_FX2_AMT] {
            put(
                tp(t, r),
                (g(r) + rng.bi() * 30.0 * a).clamp(0.0, 80.0),
                &mut out,
            );
        }
        for r in [T_SEND_A, T_SEND_B] {
            put(
                tp(t, r),
                (g(r) + rng.bi() * 25.0 * a).clamp(0.0, 80.0),
                &mut out,
            );
        }
        put(
            tp(t, T_PAN),
            (g(T_PAN) + rng.bi() * 40.0 * a).clamp(-70.0, 70.0),
            &mut out,
        );
        if rng.next() < a * 0.35 {
            let v = (g(T_VARIANT) as usize + 1 + (rng.next() * 5.0) as usize) % 6;
            put(tp(t, T_VARIANT), v as f32, &mut out);
        }
        if rng.next() < a * 0.2 {
            let k = 1 + (rng.next() * 7.0) as usize % 7;
            put(tp(t, T_FX2), k as f32, &mut out);
        }
    }
    put(
        REV_DECAY,
        (values[REV_DECAY] * 2f32.powf(rng.bi() * a)).clamp(1500.0, 45000.0),
        &mut out,
    );
    put(
        REV_SIZE,
        (values[REV_SIZE] + rng.bi() * 20.0 * a).clamp(20.0, 100.0),
        &mut out,
    );
    put(
        REV_SHIMMER,
        (values[REV_SHIMMER] + rng.bi() * 20.0 * a).clamp(0.0, 60.0),
        &mut out,
    );
    put(
        DLY_FEEDBACK,
        (values[DLY_FEEDBACK] + rng.bi() * 20.0 * a).clamp(0.0, 70.0),
        &mut out,
    );
    put(
        DLY_WOW,
        (values[DLY_WOW] + rng.bi() * 25.0 * a).clamp(0.0, 80.0),
        &mut out,
    );
    out
}

/// The editor runs Mutate: every change an edit the host records.
pub fn apply_mutate(shared: &Shared, seed: u32) {
    let values = shared.snapshot();
    let amount = values[MUTATE_AMOUNT] * 0.01;
    for (id, v) in mutate(&values, amount, seed) {
        shared.edit(id, v, Gesture::Single);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> std::sync::Arc<Shared> {
        let mut s = Shared::with_extras(&PARAMS, STR_COUNT, 8);
        s.init_data(DATA_LEN);
        std::sync::Arc::new(s)
    }

    #[test]
    fn a_morph_moves_slowly_and_ends_on_the_snapshot() {
        let s = shared();
        s.set(tp(0, T_DARKNESS), 80.0);
        s.set(tp(0, T_SOURCE), 3.0);
        store(&s, 1);
        s.set(tp(0, T_DARKNESS), 20.0);
        s.set(tp(0, T_SOURCE), 0.0);
        s.set(MORPH_TIME, 1000.0);
        let mut m = Morph::new();
        let mut eff = s.snapshot();
        m.block(&s, &s.snapshot(), &mut eff, 0.01);
        s.set(SNAPSHOT, 1.0);
        let mut mid = 0.0;
        for i in 0..120 {
            let vals = s.snapshot();
            eff.copy_from_slice(&vals);
            m.block(&s, &vals, &mut eff, 0.01);
            if i == 0 {
                // The source switches at once.
                assert_eq!(eff[tp(0, T_SOURCE)], 3.0);
            }
            if i == 49 {
                mid = eff[tp(0, T_DARKNESS)];
            }
        }
        assert!(mid > 30.0 && mid < 70.0, "{mid}");
        assert_eq!(s.get(tp(0, T_DARKNESS)), 80.0);
        assert!(!m.running());
    }

    #[test]
    fn a_hand_on_a_knob_takes_it_out_of_the_morph() {
        let s = shared();
        s.set(tp(1, T_MOTION), 90.0);
        store(&s, 2);
        s.set(tp(1, T_MOTION), 10.0);
        s.set(MORPH_TIME, 1000.0);
        let mut m = Morph::new();
        let mut eff = s.snapshot();
        m.block(&s, &s.snapshot(), &mut eff, 0.01);
        s.set(SNAPSHOT, 2.0);
        for i in 0..150 {
            if i == 30 {
                s.set(tp(1, T_MOTION), 5.0);
            }
            let vals = s.snapshot();
            eff.copy_from_slice(&vals);
            m.block(&s, &vals, &mut eff, 0.01);
        }
        assert_eq!(s.get(tp(1, T_MOTION)), 5.0);
    }

    #[test]
    fn mutate_stays_musical_and_repeats() {
        let v = defaults();
        let a = mutate(&v, 1.0, 7);
        assert_eq!(a, mutate(&v, 1.0, 7));
        assert!(!a.is_empty());
        for (id, x) in &a {
            assert!(
                ![SOURCES.len()].is_empty()
                    && track_of(*id).map(|(_, r)| r) != Some(T_SOURCE)
                    && track_of(*id).map(|(_, r)| r) != Some(T_FADER)
                    && *id != MASTER
            );
            if let Some((_, T_CUTOFF)) = track_of(*id) {
                assert!((150.0..=12000.0).contains(x));
            }
            if *id == DLY_FEEDBACK {
                assert!(*x <= 70.0);
            }
        }
        assert!(mutate(&v, 0.0, 7).is_empty());
    }
}
