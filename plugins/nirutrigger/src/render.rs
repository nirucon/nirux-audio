//! The offline render: sample exact, with the whole track known.
use crate::detect::Hit;
use crate::samples::SampleSet;
use crate::slot::{Mix, Mode, Out, Slot, Source};
use crate::voice::{best_lag, low_band, Bank, Bus, Duck, Room, Strike, What, DUCK_MARGIN_MS};

/// What `render` gives: every buffer `len` long, stereo.
#[derive(Clone, Debug, Default)]
pub struct Rendered {
    /// What the plugin plays: the output level on the original (ducked
    /// under REPLACE, at MIX's share) plus the slots routed to the main
    /// output and the room (at MIX's share).
    pub main: [Vec<f32>; 2],
    /// Every slot and the room, without the original and without MIX or
    /// the output level: the trigger alone ("NEW AUDIO TRACK").
    pub samples: [Vec<f32>; 2],
    /// Each slot alone, with its level, pan and tone, without the room
    /// ("ONE TRACK PER SLOT"), in the order of `slots`.
    pub slots: Vec<[Vec<f32>; 2]>,
    /// The original with the REPLACE duck, without MIX.
    pub original: [Vec<f32>; 2],
    /// The room's return.
    pub room: [Vec<f32>; 2],
}

/// The window PHASE ALIGN compares (ms), the part before the onset, and
/// the search (±ms).
pub const ALIGN_MS: f32 = 20.0;
pub const ALIGN_PRE_MS: f32 = 1.0;
pub const ALIGN_SEARCH_MS: f32 = 2.0;

/// The duck's state for each hit in time order: whether it is replaced.
pub fn duck_targets(hits: &[Hit], slots: &[Slot]) -> Vec<bool> {
    hits.iter()
        .map(|h| {
            slots
                .iter()
                .any(|s| s.mode == Mode::Replace && s.triggers(h))
        })
        .collect()
}

/// Render the slots for `hits` over `original` (one or two channels at
/// `sr`), `len` samples. Hits need not be sorted. Deterministic.
pub fn render(
    hits: &[Hit],
    slots: &[Slot],
    original: &[&[f32]],
    sr: f32,
    len: usize,
    mix: Mix,
) -> Rendered {
    let sr = sr.max(8000.0);
    let mut order: Vec<Hit> = hits.to_vec();
    order.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    let orig = |c: usize, i: usize| -> f32 {
        if original.is_empty() {
            return 0.0;
        }
        let ch = original[c.min(original.len() - 1)];
        ch.get(i).copied().unwrap_or(0.0)
    };
    let mono_orig = |i: usize| -> f32 {
        if original.is_empty() {
            return 0.0;
        }
        original
            .iter()
            .map(|c| c.get(i).copied().unwrap_or(0.0))
            .sum::<f32>()
            / original.len() as f32
    };
    let zero = || [vec![0.0f32; len], vec![0.0f32; len]];
    let mut out = Rendered {
        main: zero(),
        samples: zero(),
        slots: slots.iter().map(|_| zero()).collect(),
        original: zero(),
        room: zero(),
    };

    // The strikes of each slot, in time order.
    let strikes: Vec<Vec<Strike>> = slots
        .iter()
        .map(|s| {
            order
                .iter()
                .filter(|h| s.triggers(h))
                .map(|h| Strike {
                    onset: h.pos,
                    velocity: h.velocity,
                    pitch_hz: h.features.pitch,
                    nudge: 0.0,
                })
                .collect()
        })
        .collect();

    // The duck.
    let any_replace = slots
        .iter()
        .any(|s| s.mode == Mode::Replace && s.source.is_on());
    let mut duck = Duck::default();
    let duck_len = ((mix.duck_ms.clamp(0.1, 50.0) * 0.001 * sr) as u32).max(1);
    let margin = (DUCK_MARGIN_MS * 0.001 * sr) as f64;
    let mut duck_events: Vec<(f64, f32)> = Vec::new();
    if any_replace {
        let targets = duck_targets(&order, slots);
        let mut state = 1.0f32;
        for (h, rep) in order.iter().zip(targets) {
            let t = if rep { 0.0 } else { 1.0 };
            if t != state {
                duck_events.push((h.pos, t));
                state = t;
            }
        }
    }

    let sets: Vec<Option<&SampleSet>> = slots
        .iter()
        .map(|s| match &s.source {
            Source::Samples(a) => Some(a.as_ref()),
            _ => None,
        })
        .collect();
    let leads: Vec<f64> = slots
        .iter()
        .zip(&sets)
        .map(|(s, set)| {
            let ratio = 2f64.powf(s.pitch.clamp(-48.0, 48.0) as f64 / 12.0);
            let own = match set {
                Some(st) => st
                    .layers
                    .iter()
                    .flat_map(|l| l.rr.iter())
                    .map(|x| x.onset)
                    .fold(0.0f64, f64::max),
                None => 0.03 * sr as f64,
            };
            own / ratio
                + 4.0
                + if s.phase_align {
                    0.004 * sr as f64
                } else {
                    0.0
                }
        })
        .collect();

    let mut banks: Vec<Bank> = (0..slots.len()).map(|i| Bank::new(i as u32 + 1)).collect();
    let mut buses: Vec<Bus> = slots
        .iter()
        .map(|s| {
            let mut b = Bus::new(sr);
            b.settle(&Bus::targets(s));
            b
        })
        .collect();
    let targets: Vec<[f32; 4]> = slots.iter().map(Bus::targets).collect();
    let mut next: Vec<usize> = vec![0; slots.len()];
    let mut room = Room::new(sr);
    room.set_size(mix.room_size);
    let any_room = slots.iter().any(|s| s.room > 0.0 && s.source.is_on());
    let (g_orig, g_slots) = mix.gains();
    let g_out = crate::detect::db_lin(mix.output_db.clamp(-60.0, 24.0));
    let mut de = 0;
    let mut scratch_a = Vec::new();
    let mut scratch_b = Vec::new();
    let mut scratch_v = Vec::new();

    for n in 0..len {
        while de < duck_events.len() {
            let (pos, t) = duck_events[de];
            if pos - margin - duck_len as f64 <= n as f64 + 1.0 {
                duck.push(pos, t, duck_len, margin);
                de += 1;
            } else {
                break;
            }
        }
        let dg = duck.tick(n as u64);
        let mut sum_l = 0.0f32;
        let mut sum_r = 0.0f32;
        let mut main_l = 0.0f32;
        let mut main_r = 0.0f32;
        let mut send = 0.0f32;
        for (i, slot) in slots.iter().enumerate() {
            while next[i] < strikes[i].len() {
                let mut st = strikes[i][next[i]];
                if st.onset - leads[i] > n as f64 {
                    break;
                }
                let what = match &slot.source {
                    Source::Synth(k) => Some(What::Synth(*k)),
                    Source::Samples(_) => Some(What::Samples),
                    _ => None,
                };
                if let (true, Some(what)) = (slot.phase_align, what) {
                    st.nudge = phase_nudge(
                        &banks[i],
                        slot,
                        what,
                        sets[i],
                        &st,
                        n as u64,
                        sr,
                        &mono_orig,
                        len,
                        &mut scratch_a,
                        &mut scratch_b,
                        &mut scratch_v,
                    );
                }
                banks[i].start(slot, sets[i], &st, n as u64, sr, true);
                next[i] += 1;
            }
            if !banks[i].busy() {
                // Keep the bus's filter state moving toward rest.
                let (l, r) = buses[i].tick(0.0, 0.0, &targets[i]);
                out.slots[i][0][n] = l;
                out.slots[i][1][n] = r;
                continue;
            }
            let (vl, vr) = banks[i].tick(sets[i], None);
            let (l, r) = buses[i].tick(vl, vr, &targets[i]);
            out.slots[i][0][n] = l;
            out.slots[i][1][n] = r;
            sum_l += l;
            sum_r += r;
            if slot.out == Out::Main {
                main_l += l;
                main_r += r;
            }
            send += 0.5 * (l + r) * slot.room.clamp(0.0, 1.0);
        }
        let (rl, rr) = if any_room {
            room.tick(send)
        } else {
            (0.0, 0.0)
        };
        out.room[0][n] = rl;
        out.room[1][n] = rr;
        out.samples[0][n] = sum_l + rl;
        out.samples[1][n] = sum_r + rr;
        let ol = orig(0, n) * dg;
        let or = orig(1, n) * dg;
        out.original[0][n] = ol;
        out.original[1][n] = or;
        out.main[0][n] = g_out * (g_orig * ol + g_slots * (main_l + rl));
        out.main[1][n] = g_out * (g_orig * or + g_slots * (main_r + rr));
    }
    out
}

/// The scratch PHASE ALIGN needs at `sr` (each of its three buffers), so
/// the real-time engine can reserve it once.
pub fn align_scratch_len(sr: f32) -> usize {
    (((ALIGN_MS + 2.0 * ALIGN_SEARCH_MS) * 0.001 + 0.01) * sr) as usize + 16
}

/// PHASE ALIGN for one strike: the voice alone (a probe bank with the same
/// round robin) against the original, both below 200 Hz. `orig(i)` is the
/// original on the strike's time line, known up to the window's end; `len`
/// is where it ends. Allocates nothing when the scratch buffers hold
/// `align_scratch_len`.
#[allow(clippy::too_many_arguments)]
pub fn phase_nudge(
    bank: &Bank,
    slot: &Slot,
    what: What,
    set: Option<&SampleSet>,
    st: &Strike,
    now: u64,
    sr: f32,
    orig: &dyn Fn(usize) -> f32,
    len: usize,
    a: &mut Vec<f32>,
    b: &mut Vec<f32>,
    voice: &mut Vec<f32>,
) -> f64 {
    let w = (ALIGN_MS * 0.001 * sr) as usize;
    let pre = (ALIGN_PRE_MS * 0.001 * sr) as usize;
    let lag = (ALIGN_SEARCH_MS * 0.001 * sr) as usize;
    let o = st.onset.floor() as i64;
    let v0 = o - pre as i64;
    if v0 - (lag as i64) < 0 || (o as usize) + w + lag >= len {
        return 0.0;
    }
    let mut probe = bank.probe();
    probe.start_with(slot, what, set, st, now, sr, true);
    // The probe from `now` up to the window's end.
    let end = (v0 as usize + w) as u64;
    voice.clear();
    let mut t = now;
    while t < end {
        let (l, r) = probe.tick(set, None);
        if t as i64 >= v0 {
            voice.push(0.5 * (l + r));
        }
        t += 1;
    }
    if voice.len() < w {
        return 0.0;
    }
    let warm = (0.01 * sr) as usize;
    let from = (v0 as usize - lag).saturating_sub(warm);
    low_band((from..v0 as usize - lag + w + 2 * lag).map(orig), sr, a);
    let a_win = &a[(v0 as usize - lag) - from..];
    low_band(voice.iter().copied(), sr, b);
    best_lag(a_win, b, lag)
}
