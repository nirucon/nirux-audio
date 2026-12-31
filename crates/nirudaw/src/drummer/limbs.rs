//! LIMB CHECK: the places a human drummer could not play as written.
//! Two hands and two feet: more hits at one moment than that, a hand on
//! the hi-hat while the foot plays it another way, or one limb faster
//! than a hand or a foot goes. Double kick and blast beats are fine (two
//! feet on the kick, the hands alternating). It only marks, gently: it
//! never changes or blocks anything.
use super::{Art, Drum, Hit, Limb};

/// Hits closer than this are at the same moment (seconds).
pub const SAME_S: f64 = 0.012;
/// The fastest one hand keeps up (seconds between its strokes).
pub const HAND_MIN_S: f64 = 0.055;
/// The fastest one foot keeps up.
pub const FOOT_MIN_S: f64 = 0.075;

/// One place to look at.
#[derive(Clone, Debug, PartialEq)]
pub struct Flag {
    /// Where (beats in the clip).
    pub at: f64,
    pub what: String,
}

/// The flags of `hits` (sorted by time or not); `secs` gives a beat's
/// time in seconds (the tempo map).
pub fn check(hits: &[Hit], secs: impl Fn(f64) -> f64) -> Vec<Flag> {
    let mut h: Vec<(f64, &Hit)> = hits
        .iter()
        .filter(|h| h.vel > 0)
        .map(|h| (secs(h.at), h))
        .collect();
    h.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<Flag> = Vec::new();
    let mut flag = |at: f64, what: String| {
        if !out
            .iter()
            .any(|f| (f.at - at).abs() < 1e-6 && f.what == what)
        {
            out.push(Flag { at, what });
        }
    };
    // Moments: hits at the same time.
    let mut moments: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < h.len() {
        let mut j = i + 1;
        while j < h.len() && h[j].0 - h[i].0 < SAME_S {
            j += 1;
        }
        let m = &h[i..j];
        // A flam (two snare strokes) is two hands; a cymbal choke is the
        // hand that hit it.
        let hands = m
            .iter()
            .filter(|x| x.1.slot.limb() == Limb::Hand && x.1.slot.art != Art::Choke)
            .count();
        let feet = m
            .iter()
            .filter(|x| x.1.slot.limb() == Limb::Foot)
            .map(|x| (x.1.slot.drum, x.1.slot.art, x.1.slot.index))
            .collect::<Vec<_>>();
        let mut fd = feet.clone();
        fd.dedup();
        let at = m[0].1.at;
        if hands > 2 {
            flag(at, format!("{hands} hands at once (a drummer has 2)"));
        }
        if fd.len() > 2 || feet.len() > 2 {
            flag(at, format!("{} feet at once (a drummer has 2)", feet.len()));
        }
        let hat_hand = m
            .iter()
            .any(|x| x.1.slot.drum == Drum::Hihat && x.1.slot.limb() == Limb::Hand);
        let hat_foot = m
            .iter()
            .find(|x| x.1.slot.drum == Drum::Hihat && x.1.slot.limb() == Limb::Foot);
        let open_hand = m.iter().any(|x| {
            x.1.slot.drum == Drum::Hihat && matches!(x.1.slot.art, Art::Open | Art::HalfOpen)
        });
        if let Some(f) = hat_foot {
            if f.1.slot.art == Art::FootSplash && hat_hand {
                flag(
                    at,
                    "the hi-hat splashed by the foot and hit by a hand".into(),
                );
            } else if f.1.slot.art == Art::Pedal && open_hand {
                flag(at, "an open hi-hat while the foot closes it".into());
            }
        }
        moments.push((i, j));
        i = j;
    }
    // Speed: a stroke follows the same limb's last too soon. Hands play
    // in turn (two hands), feet too (two feet: double kick).
    let mut hand_t: Vec<f64> = Vec::new();
    let mut foot_t: Vec<f64> = Vec::new();
    let kicks: Vec<f64> = h
        .iter()
        .filter(|y| y.1.slot.drum == Drum::Kick)
        .map(|y| y.0)
        .collect();
    for &(i, j) in &moments {
        let t = h[i].0;
        let m = &h[i..j];
        let hands = m
            .iter()
            .filter(|y| y.1.slot.limb() == Limb::Hand)
            .count()
            .min(2);
        let feet = m
            .iter()
            .filter(|y| y.1.slot.limb() == Limb::Foot)
            .count()
            .min(2);
        let pedal = m
            .iter()
            .any(|y| y.1.slot.drum == Drum::Hihat && y.1.slot.limb() == Limb::Foot);
        for _ in 0..hands {
            hand_t.push(t);
        }
        for _ in 0..feet {
            foot_t.push(t);
        }
        // Two hands share the strokes: the stroke two back is the same
        // hand's.
        if hands > 0 && hand_t.len() >= 3 {
            let n = hand_t.len();
            if hand_t[n - 1] - hand_t[n - 3] < HAND_MIN_S {
                flag(m[0].1.at, "faster than two hands can play".into());
            }
        }
        if feet > 0 && foot_t.len() >= 3 {
            let n = foot_t.len();
            if foot_t[n - 1] - foot_t[n - 3] < FOOT_MIN_S {
                flag(m[0].1.at, "faster than two feet can play".into());
            }
        }
        // The hat foot is busy: the kick has one foot only.
        if pedal {
            let a = kicks.partition_point(|&k| k < t - 0.2);
            let z = kicks.partition_point(|&k| k <= t + 0.2);
            if kicks[a..z].windows(2).any(|w| w[1] - w[0] < FOOT_MIN_S) {
                flag(m[0].1.at, "double kick while the hi-hat foot plays".into());
            }
        }
    }
    out.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    out
}
