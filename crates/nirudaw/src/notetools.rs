//! More MIDI editing on a take (NIRUDAW 1.4): mute, selection tools,
//! swing and groove quantize, strum, arpeggio, reverse, invert, speed,
//! clean-up (duplicates, overlaps), fill, fixed lengths, velocity curves
//! and chord names. Pure functions like `midiedit` (same selection rules:
//! the take stays sorted and the returned indices are the selected notes
//! afterwards); the Edit view makes each one undo step.
use crate::midiedit::{each, finish, flags, Rng, MIN_LEN};
use crate::model::{Clip, ClipData, MidiTake, Note};
use crate::tempo::TempoMap;

const EPS: f64 = 1e-9;
/// Notes starting closer than this are one onset (a chord).
const SAME: f64 = 1.0 / 128.0;

/// The selected notes (copies) in take order.
fn chosen(t: &MidiTake, sel: &[usize]) -> Vec<Note> {
    let fl = flags(t, sel);
    t.notes
        .iter()
        .zip(fl)
        .filter(|(_, s)| *s)
        .map(|(n, _)| *n)
        .collect()
}

/// The selected notes' time span (first start, last end).
pub fn span(t: &MidiTake, sel: &[usize]) -> Option<(f64, f64)> {
    let c = chosen(t, sel);
    let s = c.iter().map(|n| n.0).reduce(f64::min)?;
    let e = c.iter().map(|n| n.end()).fold(s, f64::max);
    Some((s, e))
}

// ------------------------------------------------------------ mute

/// Mute the selected notes, or unmute them when all of them are muted.
/// Returns the selection and whether the notes are muted now.
pub fn toggle_mute(t: &mut MidiTake, sel: &[usize]) -> (Vec<usize>, bool) {
    let c = chosen(t, sel);
    let on = !c.is_empty() && !c.iter().all(|n| n.muted());
    (each(t, sel, |n| n.set_muted(on)), on)
}

// ------------------------------------------------------------ selection

/// Every note with a velocity in lo..=hi.
pub fn select_velocity(t: &MidiTake, lo: u8, hi: u8) -> Vec<usize> {
    (0..t.notes.len())
        .filter(|&i| (lo..=hi).contains(&t.notes[i].3))
        .collect()
}

/// Onsets (groups of notes starting together) of the notes `idx`, in
/// time order.
fn onsets(t: &MidiTake, idx: &[usize]) -> Vec<Vec<usize>> {
    let mut idx: Vec<usize> = idx.iter().copied().filter(|&i| i < t.notes.len()).collect();
    idx.sort_by(|&a, &b| t.notes[a].0.total_cmp(&t.notes[b].0).then(a.cmp(&b)));
    idx.dedup();
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in idx {
        match out.last_mut() {
            Some(g) if (t.notes[i].0 - t.notes[g[0]].0).abs() < SAME => g.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

/// Every `n`th onset of the selection (or of all notes), from the
/// `first` (0-based); a chord counts once.
pub fn select_every(t: &MidiTake, sel: &[usize], n: usize, first: usize) -> Vec<usize> {
    let all: Vec<usize> = if sel.is_empty() {
        (0..t.notes.len()).collect()
    } else {
        sel.to_vec()
    };
    let n = n.max(1);
    let mut out: Vec<usize> = onsets(t, &all)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i >= first && (i - first) % n == 0)
        .flat_map(|(_, g)| g)
        .collect();
    out.sort_unstable();
    out
}

/// Every note starting at or after `beat` (clip relative).
pub fn select_after(t: &MidiTake, beat: f64) -> Vec<usize> {
    (0..t.notes.len())
        .filter(|&i| t.notes[i].0 >= beat - 1e-6)
        .collect()
}

/// The notes not selected.
pub fn invert_selection(t: &MidiTake, sel: &[usize]) -> Vec<usize> {
    let fl = flags(t, sel);
    (0..t.notes.len()).filter(|&i| !fl[i]).collect()
}

// ------------------------------------------------------------ quantize

/// What a quantize moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum QMode {
    /// Starts; lengths stay.
    #[default]
    Starts,
    /// Starts and ends.
    Both,
    /// Only the ends (starts stay).
    Ends,
    /// Lengths to whole grid steps (starts stay).
    Lengths,
}

impl QMode {
    pub const ALL: [QMode; 4] = [QMode::Starts, QMode::Both, QMode::Ends, QMode::Lengths];
    pub fn name(self) -> &'static str {
        match self {
            QMode::Starts => "STARTS",
            QMode::Both => "STARTS+ENDS",
            QMode::Ends => "ENDS",
            QMode::Lengths => "LENGTHS",
        }
    }
    pub fn next(self) -> QMode {
        let i = QMode::ALL.iter().position(|m| *m == self).unwrap_or(0);
        QMode::ALL[(i + 1) % QMode::ALL.len()]
    }
    pub fn prev(self) -> QMode {
        let i = QMode::ALL.iter().position(|m| *m == self).unwrap_or(0);
        QMode::ALL[(i + QMode::ALL.len() - 1) % QMode::ALL.len()]
    }
}

/// The nearest swung grid point: `swing` 0.5 is straight, 0.66 a
/// triplet feel, 0.75 a dotted one (every second grid step moves late).
pub fn swing_point(beat: f64, grid: f64, swing: f64) -> f64 {
    let pair = 2.0 * grid;
    let base = (beat / pair).floor() * pair;
    let off = pair * swing.clamp(0.5, 0.8);
    [base, base + off, base + pair]
        .into_iter()
        .min_by(|a, b| (a - beat).abs().total_cmp(&(b - beat).abs()))
        .unwrap_or(base)
}

/// Quantize with swing and a mode. `at` is where the clip starts
/// (absolute beats; the grid is the song's, so a clip that starts off
/// the grid still lands on it). Strength 0..1.
pub fn quantize(
    t: &mut MidiTake,
    sel: &[usize],
    grid: f64,
    strength: f32,
    swing: f32,
    mode: QMode,
    at: f64,
) -> Vec<usize> {
    if grid.is_nan() || grid <= EPS {
        return each(t, sel, |_| {});
    }
    let k = strength.clamp(0.0, 1.0) as f64;
    let sw = swing as f64;
    let q = |b: f64| swing_point(b + at, grid, sw) - at;
    each(t, sel, |n| {
        let (s0, e0) = (n.0, n.end());
        let start = match mode {
            QMode::Starts | QMode::Both => (s0 + (q(s0) - s0) * k).max(0.0),
            _ => s0,
        };
        let end = match mode {
            QMode::Starts => start + n.1,
            QMode::Both | QMode::Ends => {
                let mut qe = q(e0);
                if qe <= q(s0).min(start) + EPS || qe <= start + EPS {
                    qe = start + grid;
                }
                e0 + (qe - e0) * k
            }
            QMode::Lengths => {
                let steps = (n.1 / grid).round().max(1.0);
                start + n.1 + (steps * grid - n.1) * k
            }
        };
        n.0 = start;
        n.1 = (end - start).max(MIN_LEN);
    })
}

/// Quantize a recorded clip's notes (record quantize): starts to the
/// grid at full strength, lengths kept.
pub fn record_quantize(c: &mut Clip, grid: f64) {
    let at = c.start;
    if let ClipData::Midi { takes, .. } = &mut c.data {
        for t in takes.iter_mut() {
            let all: Vec<usize> = (0..t.notes.len()).collect();
            quantize(t, &all, grid, 1.0, 0.5, QMode::Starts, at);
        }
    }
}

// ------------------------------------------------------------ groove

/// A groove: for each grid step of a pattern (`len` beats), how late the
/// played onset was (beats) and how loud (relative to the mean, 1.0 =
/// the mean). Steps nothing was played on are straight.
#[derive(Clone, Debug, PartialEq)]
pub struct Groove {
    pub name: String,
    pub grid: f64,
    pub len: f64,
    pub steps: Vec<(f64, f32)>,
}

impl Groove {
    /// From onsets (beat from the pattern's start, strength any scale).
    pub fn from_onsets(name: &str, onsets: &[(f64, f32)], grid: f64, len: f64) -> Option<Groove> {
        if grid <= EPS || len < grid - EPS || onsets.is_empty() {
            return None;
        }
        let n = (len / grid).round().max(1.0) as usize;
        let mut sum = vec![(0.0f64, 0.0f32, 0u32); n];
        let mean = onsets.iter().map(|o| o.1).sum::<f32>() / onsets.len() as f32;
        for &(b, v) in onsets {
            let pos = b.rem_euclid(n as f64 * grid);
            let step = (pos / grid).round();
            let off = pos - step * grid;
            if off.abs() > grid * 0.5 {
                continue;
            }
            let i = step as usize % n;
            sum[i].0 += off;
            sum[i].1 += v;
            sum[i].2 += 1;
        }
        if sum.iter().all(|s| s.2 == 0) {
            return None;
        }
        let steps = sum
            .iter()
            .map(|&(o, v, c)| {
                if c == 0 || mean <= 0.0 {
                    (0.0, 1.0)
                } else {
                    (o / c as f64, (v / c as f32 / mean).clamp(0.25, 2.0))
                }
            })
            .collect();
        Some(Groove {
            name: name.into(),
            grid,
            len: n as f64 * grid,
            steps,
        })
    }

    /// From a MIDI take (absolute start `at` so the pattern lines up with
    /// bars; `bar` is the bar length in beats). The pattern is one bar,
    /// or two when the take is at least two bars long.
    pub fn from_take(name: &str, t: &MidiTake, at: f64, grid: f64, bar: f64) -> Option<Groove> {
        let end = t.notes.iter().map(|n| n.0).fold(0.0, f64::max);
        let len = if end >= bar * 2.0 - EPS {
            bar * 2.0
        } else {
            bar
        };
        let ons: Vec<(f64, f32)> = t
            .notes
            .iter()
            .filter(|n| !n.muted())
            .map(|n| (n.0 + at, n.3 as f32))
            .collect();
        Groove::from_onsets(name, &ons, grid, len)
    }
}

/// Move the selected notes toward the groove (timing by `strength`,
/// velocity by `vel` 0..1). `at` is the clip's absolute start.
pub fn apply_groove(
    t: &mut MidiTake,
    sel: &[usize],
    g: &Groove,
    strength: f32,
    vel: f32,
    at: f64,
) -> Vec<usize> {
    let n = g.steps.len().max(1);
    let k = strength.clamp(0.0, 1.0) as f64;
    let kv = vel.clamp(0.0, 1.0);
    each(t, sel, |note| {
        let abs = note.0 + at;
        let step_abs = (abs / g.grid).round();
        let i = (step_abs as i64).rem_euclid(n as i64) as usize;
        let (off, v) = g.steps[i];
        let target = step_abs * g.grid + off;
        let start = (abs + (target - abs) * k - at).max(0.0);
        let end = note.end();
        note.0 = start;
        note.1 = (end - start).max(MIN_LEN);
        let nv = note.3 as f32 * (1.0 + (v - 1.0) * kv);
        note.3 = (nv.round() as i32).clamp(1, 127) as u8;
    })
}

/// Onsets in audio (a drum loop): (seconds, strength), found from the
/// rise of a short energy envelope. `mono` at `rate` Hz.
pub fn audio_onsets(mono: &[f32], rate: f32) -> Vec<(f64, f32)> {
    let hop = ((rate / 400.0) as usize).max(16); // 2.5 ms
    let frames = mono.len() / hop;
    if frames < 8 {
        return Vec::new();
    }
    // Energy of a first difference (a gentle high-pass: kicks and snares
    // both show) per hop, in dB.
    let mut env = Vec::with_capacity(frames);
    let mut prev = 0.0f32;
    for f in 0..frames {
        let mut e = 0.0f32;
        for &x in &mono[f * hop..(f + 1) * hop] {
            let d = x - prev * 0.6;
            prev = x;
            e += d * d;
        }
        env.push(10.0 * (e / hop as f32 + 1e-10).log10());
    }
    // Rise against the recent past (about 20 ms).
    let look = 8;
    let mut rise = vec![0.0f32; frames];
    for i in look..frames {
        let past = env[i - look..i].iter().copied().fold(f32::MIN, f32::max);
        let base = env[i - look..i].iter().sum::<f32>() / look as f32;
        rise[i] = (env[i] - past.max(base)).max(0.0);
    }
    let peak = env.iter().copied().fold(f32::MIN, f32::max);
    let gap = ((0.06 * rate) as usize / hop).max(1);
    let mut out: Vec<(f64, f32)> = Vec::new();
    let mut last: Option<usize> = None;
    for i in 1..frames.saturating_sub(1) {
        let r = rise[i];
        if r < 6.0 || env[i] < peak - 40.0 {
            continue;
        }
        if r < rise[i - 1] || r < rise[i + 1] {
            continue;
        }
        if last.is_some_and(|l| i - l < gap) {
            continue;
        }
        // The level a little after the attack is the hit's strength.
        let j = (i + 4).min(frames - 1);
        let lvl = env[i..=j].iter().copied().fold(f32::MIN, f32::max);
        let lin = 10f32.powf((lvl - peak) / 20.0);
        out.push(((i * hop) as f64 / rate as f64, lin));
        last = Some(i);
    }
    out
}

// ------------------------------------------------------------ strum, arpeggio

/// Strum each chord of the selection: one note after the other, `ms`
/// apart (`up`: the lowest first, like a down stroke on a guitar). Ends
/// stay, so the chord still lets go together. `at` is the clip start.
pub fn strum(
    t: &mut MidiTake,
    sel: &[usize],
    up: bool,
    ms: f64,
    tm: &TempoMap,
    at: f64,
) -> Vec<usize> {
    let groups = onsets(
        t,
        &sel.iter()
            .copied()
            .filter(|&i| i < t.notes.len())
            .collect::<Vec<_>>(),
    );
    let mut shift = vec![0.0f64; t.notes.len()];
    for mut g in groups {
        if g.len() < 2 {
            continue;
        }
        g.sort_by_key(|&i| t.notes[i].2);
        if !up {
            g.reverse();
        }
        let s0 = t.notes[g[0]].0;
        let secs = tm.beat_to_secs(at + s0);
        for (k, &i) in g.iter().enumerate() {
            let b = tm.secs_to_beat(secs + k as f64 * ms / 1000.0) - at;
            shift[i] = b - t.notes[i].0;
        }
    }
    let fl = flags(t, sel);
    let tagged = t
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut n = *n;
            if fl[i] && shift[i] != 0.0 {
                let end = n.end();
                n.0 += shift[i];
                n.1 = (end - n.0).max(MIN_LEN);
            }
            (n, fl[i])
        })
        .collect();
    finish(t, tagged)
}

/// How an arpeggio walks the chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arp {
    Up,
    Down,
    UpDown,
    Random,
}

impl Arp {
    pub const ALL: [Arp; 4] = [Arp::Up, Arp::Down, Arp::UpDown, Arp::Random];
    pub fn name(self) -> &'static str {
        match self {
            Arp::Up => "UP",
            Arp::Down => "DOWN",
            Arp::UpDown => "UP-DOWN",
            Arp::Random => "RANDOM",
        }
    }
}

/// Turn each selected chord into an arpeggio of `rate` beats per note
/// over the chord's length (single notes stay). Velocities and channel
/// come from the chord; the first note of each pass is a little louder.
pub fn arpeggiate(t: &mut MidiTake, sel: &[usize], mode: Arp, rate: f64, seed: u64) -> Vec<usize> {
    let rate = rate.max(1.0 / 64.0);
    let groups = onsets(
        t,
        &sel.iter()
            .copied()
            .filter(|&i| i < t.notes.len())
            .collect::<Vec<_>>(),
    );
    let mut drop = vec![false; t.notes.len()];
    let mut add: Vec<Note> = Vec::new();
    let mut rng = Rng(seed);
    for g in groups {
        if g.len() < 2 {
            continue;
        }
        let mut notes: Vec<Note> = g.iter().map(|&i| t.notes[i]).collect();
        notes.sort_by_key(|n| n.2);
        notes.dedup_by_key(|n| n.2);
        let s0 = notes.iter().map(|n| n.0).fold(f64::MAX, f64::min);
        let e = notes.iter().map(|n| n.end()).fold(s0, f64::max);
        let k = notes.len();
        let seq: Vec<usize> = match mode {
            Arp::Up => (0..k).collect(),
            Arp::Down => (0..k).rev().collect(),
            Arp::UpDown => (0..k).chain((1..k.saturating_sub(1)).rev()).collect(),
            Arp::Random => (0..k).collect(),
        };
        let steps = ((e - s0) / rate - 1e-6).ceil().max(1.0) as usize;
        let mut last = usize::MAX;
        for s in 0..steps {
            let j = match mode {
                Arp::Random => {
                    let mut j = (rng.next() % k as u64) as usize;
                    if j == last && k > 1 {
                        j = (j + 1 + (rng.next() % (k as u64 - 1)) as usize) % k;
                    }
                    j
                }
                _ => seq[s % seq.len()],
            };
            last = j;
            let src = notes[j];
            let start = s0 + s as f64 * rate;
            let len = (rate.min(e - start)).max(MIN_LEN);
            let accent = if s % seq.len() == 0 { 8 } else { 0 };
            let v = (src.3 as i32 + accent).clamp(1, 127) as u8;
            add.push(Note(start, len, src.2, v, src.4));
        }
        for &i in &g {
            drop[i] = true;
        }
    }
    let fl = flags(t, sel);
    let mut tagged: Vec<(Note, bool)> = t
        .notes
        .iter()
        .enumerate()
        .filter(|(i, _)| !drop[*i])
        .map(|(i, n)| (*n, fl[i]))
        .collect();
    tagged.extend(add.into_iter().map(|n| (n, true)));
    finish(t, tagged)
}

// ------------------------------------------------------------ shape

/// Play the selection backwards (in its own span).
pub fn reverse(t: &mut MidiTake, sel: &[usize]) -> Vec<usize> {
    let Some((s0, s1)) = span(t, sel) else {
        return Vec::new();
    };
    each(t, sel, |n| n.0 = (s0 + (s1 - n.end())).max(0.0))
}

/// Mirror the selected keys around `axis` (C4 stays C4, D4 becomes Bb3
/// around C4).
pub fn invert(t: &mut MidiTake, sel: &[usize], axis: u8) -> Vec<usize> {
    each(t, sel, |n| {
        n.2 = (2 * axis as i32 - n.2 as i32).clamp(0, 127) as u8;
    })
}

/// Stretch the selection in time by `f` from `anchor` (clip relative):
/// 2.0 is half speed, 0.5 double speed.
pub fn stretch(t: &mut MidiTake, sel: &[usize], anchor: f64, f: f64) -> Vec<usize> {
    let f = f.clamp(1.0 / 64.0, 64.0);
    each(t, sel, |n| {
        n.0 = (anchor + (n.0 - anchor) * f).max(0.0);
        n.1 = (n.1 * f).max(MIN_LEN);
    })
}

/// Half (`f` 2) or double (`f` 0.5) speed from the selection's start.
pub fn speed(t: &mut MidiTake, sel: &[usize], f: f64) -> Vec<usize> {
    let Some((s0, _)) = span(t, sel) else {
        return Vec::new();
    };
    stretch(t, sel, s0, f)
}

// ------------------------------------------------------------ clean up

/// Remove selected notes that repeat another note (same key, channel and
/// start): the longest (then the loudest) stays. Returns the selection
/// and how many went.
pub fn remove_duplicates(t: &mut MidiTake, sel: &[usize]) -> (Vec<usize>, usize) {
    let fl = flags(t, sel);
    let mut keep = vec![true; t.notes.len()];
    for i in 0..t.notes.len() {
        if !fl[i] || !keep[i] {
            continue;
        }
        for j in 0..t.notes.len() {
            if i == j || !keep[j] || !fl[j] {
                continue;
            }
            let (a, b) = (t.notes[i], t.notes[j]);
            if a.2 == b.2 && a.ch() == b.ch() && (a.0 - b.0).abs() < 1e-6 {
                // Keep the longer/louder; on a tie the first.
                let a_wins = (a.1, a.3, std::cmp::Reverse(i)) >= (b.1, b.3, std::cmp::Reverse(j));
                if a_wins {
                    keep[j] = false;
                } else {
                    keep[i] = false;
                    break;
                }
            }
        }
    }
    let gone = keep.iter().filter(|k| !**k).count();
    let tagged = t
        .notes
        .iter()
        .enumerate()
        .filter(|(i, _)| keep[*i])
        .map(|(i, n)| (*n, fl[i]))
        .collect();
    (finish(t, tagged), gone)
}

/// A selected note that runs into the next note of the same key and
/// channel ends where that one starts. Returns the selection and how
/// many notes were shortened.
pub fn fix_overlaps(t: &mut MidiTake, sel: &[usize]) -> (Vec<usize>, usize) {
    let fl = flags(t, sel);
    let mut fixed = 0;
    let mut notes = t.notes.clone();
    for i in 0..notes.len() {
        if !fl[i] {
            continue;
        }
        let n = notes[i];
        let next = t
            .notes
            .iter()
            .enumerate()
            .filter(|(j, m)| {
                *j != i
                    && m.2 == n.2
                    && m.ch() == n.ch()
                    && m.0 > n.0 + 1e-6
                    && m.0 < n.end() - 1e-6
            })
            .map(|(_, m)| m.0)
            .reduce(f64::min);
        if let Some(s) = next {
            notes[i].1 = (s - n.0).max(MIN_LEN);
            fixed += 1;
        }
    }
    let tagged = notes.into_iter().zip(fl).collect();
    (finish(t, tagged), fixed)
}

// ------------------------------------------------------------ fill, lengths, velocity

/// Repeat the selected notes (a pattern `len` beats long, from `from`)
/// until `end`; the copies are selected with the pattern. Notes reaching
/// past `end` are cut there.
pub fn fill_to(t: &mut MidiTake, sel: &[usize], from: f64, len: f64, end: f64) -> Vec<usize> {
    let pat = chosen(t, sel);
    let fl = flags(t, sel);
    let mut tagged: Vec<(Note, bool)> = t.notes.iter().copied().zip(fl).collect();
    if len <= EPS || pat.is_empty() {
        return finish(t, tagged);
    }
    let mut k = 1.0;
    while from + k * len < end - EPS && k < 4096.0 {
        for n in &pat {
            let s = n.0 + k * len;
            if s >= end - EPS {
                continue;
            }
            let mut c = *n;
            c.0 = s;
            c.1 = c.1.min(end - s).max(MIN_LEN);
            tagged.push((c, true));
        }
        k += 1.0;
    }
    finish(t, tagged)
}

/// Every selected note `len` beats long.
pub fn fixed_length(t: &mut MidiTake, sel: &[usize], len: f64) -> Vec<usize> {
    let len = len.max(MIN_LEN);
    each(t, sel, |n| n.1 = len)
}

/// Velocities pulled toward their mean (`f` < 1 compresses, > 1 expands).
pub fn velocity_spread(t: &mut MidiTake, sel: &[usize], f: f32) -> Vec<usize> {
    let c = chosen(t, sel);
    if c.is_empty() {
        return Vec::new();
    }
    let mean = c.iter().map(|n| n.3 as f32).sum::<f32>() / c.len() as f32;
    velocity_spread_around(t, sel, f, mean)
}

// 1.7.0 edit
/// `velocity_spread` around a given average (the notes of several clips
/// dragged together share one).
pub fn velocity_spread_around(t: &mut MidiTake, sel: &[usize], f: f32, mean: f32) -> Vec<usize> {
    each(t, sel, |n| {
        let v = mean + (n.3 as f32 - mean) * f;
        n.3 = (v.round() as i32).clamp(1, 127) as u8;
    })
}

/// A relative velocity change `d` for notes of velocities `vels`, cut so
/// that none leaves 1..127: the differences between them stay.
pub fn velocity_delta(vels: &[u8], d: i32) -> i32 {
    let (Some(lo), Some(hi)) = (vels.iter().min(), vels.iter().max()) else {
        return 0;
    };
    d.clamp(1 - *lo as i32, 127 - *hi as i32)
}

/// Add `d` to the selected notes' (start, length, key, velocity,
/// channel): the inspector's relative edit. Keys, velocities and
/// channels are clamped per note; starts stay >= 0.
pub fn offset(t: &mut MidiTake, sel: &[usize], d: (f64, f64, i32, i32, i32)) -> Vec<usize> {
    let first = chosen(t, sel).iter().map(|n| n.0).fold(f64::MAX, f64::min);
    let dt = if first < f64::MAX {
        d.0.max(-first)
    } else {
        d.0
    };
    each(t, sel, |n| {
        n.0 = (n.0 + dt).max(0.0);
        n.1 = (n.1 + d.1).max(MIN_LEN);
        n.2 = (n.2 as i32 + d.2).clamp(0, 127) as u8;
        n.3 = (n.3 as i32 + d.3).clamp(1, 127) as u8;
        n.set_ch((n.ch() as i32 + d.4).clamp(0, 15) as u8);
    })
}

/// One field set to the same value on every selected note (the
/// inspector's typed edit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    Start(f64),
    Len(f64),
    Key(u8),
    Vel(u8),
    Ch(u8),
    /// Chance in percent (1.4).
    Chance(u8),
    /// Ratchet hits 1-8 (1.4).
    Ratchet(u8),
}

pub fn set_field(t: &mut MidiTake, sel: &[usize], f: Field) -> Vec<usize> {
    each(t, sel, |n| match f {
        Field::Start(s) => n.0 = s.max(0.0),
        Field::Len(l) => n.1 = l.max(MIN_LEN),
        Field::Key(k) => n.2 = k.min(127),
        Field::Vel(v) => n.3 = v.clamp(1, 127),
        Field::Ch(c) => n.set_ch(c),
        Field::Chance(p) => n.set_chance(p),
        Field::Ratchet(r) => n.set_ratchet(r),
    })
}

/// Chance (percent) and ratchet (hits) of the selection moved by steps,
/// each note from its own value.
pub fn nudge_play(t: &mut MidiTake, sel: &[usize], chance: i32, ratchet: i32) -> Vec<usize> {
    each(t, sel, |n| {
        if chance != 0 {
            n.set_chance((i32::from(n.chance()) + chance).clamp(0, 100) as u8);
        }
        if ratchet != 0 {
            n.set_ratchet((i32::from(n.ratchet()) + ratchet).clamp(1, 8) as u8);
        }
    })
}

// ------------------------------------------------------------ chord names

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Chord shapes (pitch classes from the root) and their suffix, most
/// common first.
const SHAPES: &[(&[u8], &str)] = &[
    (&[0, 4, 7], ""),
    (&[0, 3, 7], "m"),
    (&[0, 4, 7, 10], "7"),
    (&[0, 4, 7, 11], "maj7"),
    (&[0, 3, 7, 10], "m7"),
    (&[0, 2, 7], "sus2"),
    (&[0, 5, 7], "sus4"),
    (&[0, 3, 6], "dim"),
    (&[0, 4, 8], "aug"),
    (&[0, 7], "5"),
    (&[0, 3, 6, 10], "m7b5"),
    (&[0, 3, 6, 9], "dim7"),
    (&[0, 4, 7, 9], "6"),
    (&[0, 3, 7, 9], "m6"),
    (&[0, 3, 7, 11], "mMaj7"),
    (&[0, 5, 7, 10], "7sus4"),
    (&[0, 2, 4, 7], "add9"),
    (&[0, 2, 3, 7], "m(add9)"),
    (&[0, 2, 4, 7, 10], "9"),
    (&[0, 2, 4, 7, 11], "maj9"),
    (&[0, 2, 3, 7, 10], "m9"),
    (&[0, 4, 10], "7"),
    (&[0, 3, 10], "m7"),
    (&[0, 4, 11], "maj7"),
];

/// The chord the keys make, like "Am7" or "C/E" (the lowest key is the
/// bass): None for fewer than two pitch classes or an unknown shape.
pub fn chord_name(keys: &[u8]) -> Option<String> {
    let bass = *keys.iter().min()? % 12;
    let mut pcs: Vec<u8> = keys.iter().map(|k| k % 12).collect();
    pcs.sort_unstable();
    pcs.dedup();
    if pcs.len() < 2 {
        return None;
    }
    let mut best: Option<(usize, bool, u8, &str)> = None;
    for (rank, (shape, suffix)) in SHAPES.iter().enumerate() {
        if shape.len() != pcs.len() {
            continue;
        }
        for &root in &pcs {
            let mut rel: Vec<u8> = pcs.iter().map(|p| (p + 12 - root) % 12).collect();
            rel.sort_unstable();
            if rel == *shape {
                // A root in the bass beats a slash chord; then the more
                // common shape.
                let cand = (rank, root != bass, root, *suffix);
                let better = match best {
                    None => true,
                    Some(b) => (cand.1, cand.0) < (b.1, b.0),
                };
                if better {
                    best = Some(cand);
                }
            }
        }
    }
    let (_, slash, root, suffix) = best?;
    let mut s = format!("{}{}", NAMES[root as usize], suffix);
    if slash {
        s.push('/');
        s.push_str(NAMES[bass as usize]);
    }
    Some(s)
}

/// The chord name of the selected notes that sound together: the notes
/// that sound at the selection's first onset (all of them when they
/// are one chord).
pub fn selection_chord(t: &MidiTake, sel: &[usize]) -> Option<String> {
    let c = chosen(t, sel);
    if c.len() < 2 {
        return None;
    }
    let s0 = c.iter().map(|n| n.0).fold(f64::MAX, f64::min);
    let keys: Vec<u8> = c
        .iter()
        .filter(|n| n.0 <= s0 + SAME && n.end() > s0 + EPS)
        .map(|n| n.2)
        .collect();
    let keys = if keys.len() >= 2 {
        keys
    } else {
        c.iter().map(|n| n.2).collect()
    };
    chord_name(&keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Time, NOTE_MUTED};

    fn take(notes: &[(f64, f64, u8, u8)]) -> MidiTake {
        let mut t = MidiTake {
            notes: notes
                .iter()
                .map(|&(s, l, k, v)| Note(s, l, k, v, 0))
                .collect(),
            cc: Vec::new(),
        };
        t.sort();
        t
    }

    fn tm() -> TempoMap {
        TempoMap::new(&Time::default(), 48000)
    }

    #[test]
    fn a_muted_note_keeps_its_channel_and_toggles_back() {
        let mut t = take(&[(0.0, 1.0, 60, 100), (1.0, 1.0, 62, 100)]);
        t.notes[0].4 = 3;
        let (s, on) = toggle_mute(&mut t, &[0, 1]);
        assert!(on && t.notes.iter().all(|n| n.muted()));
        assert_eq!(t.notes[0].ch(), 3);
        assert_eq!(t.notes[0].4, 3 | NOTE_MUTED);
        assert_eq!(s, vec![0, 1]);
        // Some muted: all get muted; all muted: unmuted.
        let (_, on) = toggle_mute(&mut t, &[0]);
        assert!(!on && !t.notes[0].muted() && t.notes[1].muted());
        let (_, on) = toggle_mute(&mut t, &[0, 1]);
        assert!(on);
        let (_, on) = toggle_mute(&mut t, &[0, 1]);
        assert!(!on && t.notes.iter().all(|n| !n.muted()));
        // Old project data (no flag) reads as unmuted.
        let n: Note = serde_json::from_str("[0.0,1.0,60,100]").unwrap();
        assert!(!n.muted() && n.ch() == 0);
    }

    #[test]
    fn selection_tools_pick_velocity_every_nth_after_and_invert() {
        let t = take(&[
            (0.0, 1.0, 60, 30),
            (0.0, 1.0, 64, 30),
            (1.0, 1.0, 62, 100),
            (2.0, 1.0, 64, 70),
            (3.0, 1.0, 65, 120),
        ]);
        assert_eq!(select_velocity(&t, 96, 127), vec![2, 4]);
        // Every 2nd onset: the chord at 0 counts once.
        assert_eq!(select_every(&t, &[], 2, 0), vec![0, 1, 3]);
        assert_eq!(select_every(&t, &[], 2, 1), vec![2, 4]);
        assert_eq!(select_after(&t, 2.0), vec![3, 4]);
        assert_eq!(invert_selection(&t, &[0, 3]), vec![1, 2, 4]);
    }

    #[test]
    fn swing_moves_every_second_step_late() {
        assert_eq!(swing_point(0.26, 0.25, 0.5), 0.25);
        // 66 %: the off step of 1/16 pairs sits at 0.33 of a beat.
        let p = swing_point(0.27, 0.25, 0.66);
        assert!((p - 0.33).abs() < 1e-9, "{p}");
        let mut t = take(&[
            (0.0, 0.2, 60, 100),
            (0.26, 0.2, 60, 100),
            (0.52, 0.2, 60, 100),
        ]);
        let all = [0, 1, 2];
        quantize(&mut t, &all, 0.25, 1.0, 0.66, QMode::Starts, 0.0);
        assert!((t.notes[1].0 - 0.33).abs() < 1e-6);
        assert!((t.notes[2].0 - 0.5).abs() < 1e-9);
        // A clip starting off the grid lands on the song's grid.
        let mut t = take(&[(0.0, 0.2, 60, 100)]);
        quantize(&mut t, &[0], 1.0, 1.0, 0.5, QMode::Starts, 0.7);
        assert!((t.notes[0].0 - 0.3).abs() < 1e-9, "{}", t.notes[0].0);
    }

    #[test]
    fn quantize_modes_move_ends_or_lengths_only() {
        let mut t = take(&[(0.1, 0.8, 60, 100)]);
        quantize(&mut t, &[0], 0.5, 1.0, 0.5, QMode::Ends, 0.0);
        assert!((t.notes[0].0 - 0.1).abs() < 1e-9 && (t.notes[0].end() - 1.0).abs() < 1e-9);
        let mut t = take(&[(0.1, 0.8, 60, 100)]);
        quantize(&mut t, &[0], 0.5, 1.0, 0.5, QMode::Lengths, 0.0);
        assert!((t.notes[0].0 - 0.1).abs() < 1e-9 && (t.notes[0].1 - 1.0).abs() < 1e-9);
        let mut t = take(&[(0.1, 0.8, 60, 100)]);
        quantize(&mut t, &[0], 0.5, 1.0, 0.5, QMode::Both, 0.0);
        assert!(t.notes[0].0.abs() < 1e-9 && (t.notes[0].end() - 1.0).abs() < 1e-9);
        // Half strength goes half way.
        let mut t = take(&[(0.2, 0.5, 60, 100)]);
        quantize(&mut t, &[0], 1.0, 0.5, 0.5, QMode::Starts, 0.0);
        assert!((t.notes[0].0 - 0.1).abs() < 1e-9);
    }

    #[test]
    fn a_groove_from_a_take_moves_notes_and_velocities() {
        // A played 1/8 pattern: every second step 0.05 late and softer.
        let src = take(&[
            (0.0, 0.2, 36, 120),
            (0.55, 0.2, 36, 60),
            (1.0, 0.2, 36, 120),
            (1.55, 0.2, 36, 60),
            (2.0, 0.2, 36, 120),
            (2.55, 0.2, 36, 60),
            (3.0, 0.2, 36, 120),
            (3.55, 0.2, 36, 60),
        ]);
        let g = Groove::from_take("LOOP", &src, 0.0, 0.5, 4.0).unwrap();
        assert_eq!(g.steps.len(), 8);
        assert!((g.steps[1].0 - 0.05).abs() < 1e-9 && g.steps[1].1 < 1.0);
        let mut t = take(&[(0.0, 0.25, 60, 90), (0.5, 0.25, 60, 90)]);
        apply_groove(&mut t, &[0, 1], &g, 1.0, 1.0, 0.0);
        assert!(t.notes[0].0.abs() < 1e-9);
        assert!((t.notes[1].0 - 0.55).abs() < 1e-9);
        assert!(t.notes[1].3 < t.notes[0].3);
        // Ends stay where they were.
        assert!((t.notes[1].end() - 0.75).abs() < 1e-9);
    }

    #[test]
    fn audio_onsets_find_clicks_in_a_drum_loop() {
        let rate = 48000.0;
        let mut x = vec![0.0f32; 48000 * 2];
        // Hits at 0.25, 0.75, 1.0 and 1.5 s, decaying noise bursts.
        let mut seed = 1u32;
        for &(t, a) in &[(0.25f32, 0.9f32), (0.75, 0.5), (1.0, 0.9), (1.5, 0.4)] {
            let i0 = (t * rate) as usize;
            for k in 0..4000 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let r = (seed >> 9) as f32 / (1u32 << 23) as f32 * 2.0 - 1.0;
                x[i0 + k] += r * a * (-(k as f32) / 600.0).exp();
            }
        }
        let o = audio_onsets(&x, rate);
        let times: Vec<f64> = o.iter().map(|o| o.0).collect();
        assert_eq!(times.len(), 4, "{times:?}");
        for (a, b) in times.iter().zip([0.25, 0.75, 1.0, 1.5]) {
            assert!((a - b).abs() < 0.01, "{times:?}");
        }
        assert!(o[0].1 > o[1].1);
    }

    #[test]
    fn strum_spreads_a_chord_and_keeps_the_ends() {
        let mut t = take(&[
            (0.0, 2.0, 60, 100),
            (0.0, 2.0, 64, 100),
            (0.0, 2.0, 67, 100),
        ]);
        // 120 BPM: 50 ms = 0.1 beat.
        strum(&mut t, &[0, 1, 2], true, 50.0, &tm(), 0.0);
        let by_key = |k: u8| *t.notes.iter().find(|n| n.2 == k).unwrap();
        assert!(by_key(60).0.abs() < 1e-9);
        assert!((by_key(64).0 - 0.1).abs() < 1e-6);
        assert!((by_key(67).0 - 0.2).abs() < 1e-6);
        assert!(t.notes.iter().all(|n| (n.end() - 2.0).abs() < 1e-6));
        let mut t = take(&[(0.0, 2.0, 60, 100), (0.0, 2.0, 64, 100)]);
        strum(&mut t, &[0, 1], false, 50.0, &tm(), 0.0);
        assert_eq!(t.notes[0].2, 64);
    }

    #[test]
    fn arpeggiate_walks_the_chord_over_its_length() {
        let mut t = take(&[
            (0.0, 2.0, 60, 100),
            (0.0, 2.0, 64, 100),
            (0.0, 2.0, 67, 100),
        ]);
        let s = arpeggiate(&mut t, &[0, 1, 2], Arp::Up, 0.25, 1);
        assert_eq!(t.notes.len(), 8);
        assert_eq!(s.len(), 8);
        let keys: Vec<u8> = t.notes.iter().map(|n| n.2).collect();
        assert_eq!(keys, vec![60, 64, 67, 60, 64, 67, 60, 64]);
        let mut t = take(&[
            (0.0, 1.5, 60, 100),
            (0.0, 1.5, 64, 100),
            (0.0, 1.5, 67, 100),
        ]);
        arpeggiate(&mut t, &[0, 1, 2], Arp::UpDown, 0.25, 1);
        let keys: Vec<u8> = t.notes.iter().map(|n| n.2).collect();
        assert_eq!(keys, vec![60, 64, 67, 64, 60, 64]);
        let mut t = take(&[(0.0, 1.0, 60, 100), (0.0, 1.0, 64, 100)]);
        arpeggiate(&mut t, &[0, 1], Arp::Random, 0.25, 7);
        assert_eq!(t.notes.len(), 4);
        // Never the same key twice in a row.
        assert!(t.notes.windows(2).all(|w| w[0].2 != w[1].2));
        // A single note stays.
        let mut t = take(&[(0.0, 1.0, 60, 100)]);
        arpeggiate(&mut t, &[0], Arp::Down, 0.25, 1);
        assert_eq!(t.notes.len(), 1);
    }

    #[test]
    fn reverse_invert_and_speed() {
        let mut t = take(&[
            (0.0, 1.0, 60, 100),
            (1.0, 0.5, 62, 100),
            (2.0, 2.0, 64, 100),
        ]);
        reverse(&mut t, &[0, 1, 2]);
        let k: Vec<(f64, u8)> = t.notes.iter().map(|n| (n.0, n.2)).collect();
        assert_eq!(k, vec![(0.0, 64), (2.5, 62), (3.0, 60)]);
        let mut t = take(&[(0.0, 1.0, 62, 100), (1.0, 1.0, 55, 100)]);
        invert(&mut t, &[0, 1], 60);
        assert_eq!((t.notes[0].2, t.notes[1].2), (58, 65));
        let mut t = take(&[(1.0, 1.0, 60, 100), (2.0, 1.0, 62, 100)]);
        speed(&mut t, &[0, 1], 2.0);
        assert_eq!((t.notes[1].0, t.notes[1].1), (3.0, 2.0));
        speed(&mut t, &[0, 1], 0.5);
        assert_eq!((t.notes[1].0, t.notes[1].1), (2.0, 1.0));
        stretch(&mut t, &[0, 1], 3.0, 2.0);
        assert_eq!(t.notes[0].0, 0.0);
    }

    #[test]
    fn duplicates_and_overlaps_are_cleaned() {
        let mut t = take(&[
            (0.0, 1.0, 60, 100),
            (0.0, 2.0, 60, 80),
            (0.0, 1.0, 64, 100),
            (1.0, 2.0, 62, 100),
            (2.0, 1.0, 62, 100),
        ]);
        let all: Vec<usize> = (0..5).collect();
        let (s, gone) = remove_duplicates(&mut t, &all);
        assert_eq!(gone, 1);
        assert_eq!(s.len(), 4);
        assert!(t.notes.iter().any(|n| n.2 == 60 && n.1 == 2.0));
        let all: Vec<usize> = (0..t.notes.len()).collect();
        let (_, fixed) = fix_overlaps(&mut t, &all);
        assert_eq!(fixed, 1);
        let n = t.notes.iter().find(|n| n.2 == 62 && n.0 == 1.0).unwrap();
        assert_eq!(n.1, 1.0);
    }

    #[test]
    fn fill_repeats_the_pattern_to_the_end() {
        let mut t = take(&[(0.0, 0.5, 60, 100), (1.0, 4.0, 62, 100)]);
        let s = fill_to(&mut t, &[0, 1], 0.0, 4.0, 10.0);
        // 0..4, 4..8, 8..10: the third pass is cut at the end.
        assert_eq!(t.notes.len(), 6);
        assert_eq!(s.len(), 6);
        let last = t.notes.last().unwrap();
        assert_eq!((last.0, last.2), (9.0, 62));
        assert!((last.end() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn lengths_velocity_spread_offsets_and_fields() {
        let mut t = take(&[(0.0, 0.3, 60, 40), (1.0, 2.0, 62, 120)]);
        fixed_length(&mut t, &[0, 1], 0.5);
        assert!(t.notes.iter().all(|n| n.1 == 0.5));
        velocity_spread(&mut t, &[0, 1], 0.5);
        assert_eq!((t.notes[0].3, t.notes[1].3), (60, 100));
        velocity_spread(&mut t, &[0, 1], 2.0);
        assert_eq!((t.notes[0].3, t.notes[1].3), (40, 120));
        offset(&mut t, &[0, 1], (-5.0, 0.25, 1, 10, 2));
        assert_eq!(t.notes[0].0, 0.0);
        assert_eq!(t.notes[1].0, 1.0);
        assert_eq!((t.notes[0].2, t.notes[1].3, t.notes[0].ch()), (61, 127, 2));
        set_field(&mut t, &[0, 1], Field::Vel(64));
        set_field(&mut t, &[1], Field::Ch(15));
        assert!(t.notes.iter().all(|n| n.3 == 64));
        assert_eq!(t.notes[1].ch(), 15);
    }

    #[test]
    fn chord_names() {
        assert_eq!(chord_name(&[57, 60, 64]).as_deref(), Some("Am"));
        assert_eq!(chord_name(&[57, 60, 64, 67]).as_deref(), Some("Am7"));
        assert_eq!(chord_name(&[60, 64, 67]).as_deref(), Some("C"));
        assert_eq!(chord_name(&[64, 67, 72]).as_deref(), Some("C/E"));
        assert_eq!(chord_name(&[62, 66, 69, 72]).as_deref(), Some("D7"));
        assert_eq!(chord_name(&[60, 67]).as_deref(), Some("C5"));
        assert_eq!(chord_name(&[60, 64, 67, 71]).as_deref(), Some("Cmaj7"));
        assert_eq!(chord_name(&[60, 62, 67]).as_deref(), Some("Csus2"));
        assert_eq!(chord_name(&[60]), None);
        assert_eq!(chord_name(&[60, 61, 62]), None);
        let t = take(&[
            (0.0, 1.0, 57, 100),
            (0.0, 1.0, 60, 100),
            (0.0, 1.0, 64, 100),
        ]);
        assert_eq!(selection_chord(&t, &[0, 1, 2]).as_deref(), Some("Am"));
    }

    #[test]
    fn record_quantize_snaps_a_recorded_clip() {
        let mut c = Clip {
            id: 1,
            start: 2.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len: 4.0,
                takes: vec![take(&[(0.07, 0.4, 60, 100), (0.98, 0.4, 62, 90)])],
                looped: None,
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        };
        record_quantize(&mut c, 0.25);
        let t = c.midi().unwrap();
        assert_eq!((t.notes[0].0, t.notes[1].0), (0.0, 1.0));
        assert_eq!(t.notes[0].1, 0.4);
    }
}
