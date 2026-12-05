//! Listening helpers (0.15): the loop's default range (the loudest 15
//! seconds of a track), level matching for before/after, delta and
//! auditions (constant gains from measured loudness, never turning
//! anything up), a blind order, and a few words for what changed between
//! two settings. Pure functions, shared by the app and its tests.
use crate::params::*;

/// The default listening loop (seconds).
pub const LOOP_SECS: f64 = 15.0;

/// Below this a loudness counts as unknown (silence, not measured).
pub const KNOWN: f32 = -70.0;

fn known(x: f32) -> bool {
    x.is_finite() && x > KNOWN
}

/// The loudest `secs` of a track `len` seconds long from its short-term
/// loudness lane (`curve[k]` is the short-term loudness at `k + 1` s, over
/// the 3 s before it): the window whose short-term values inside it have
/// the most energy, on whole seconds. A track no longer than `secs` loops
/// whole; without a lane the loop is the first `secs`.
pub fn loudest_window(curve: &[f32], len: f64, secs: f64) -> (f64, f64) {
    if len <= secs || secs <= 0.0 {
        return (0.0, len.max(0.0));
    }
    let w = secs.round().max(1.0) as usize;
    let last = (len - secs).floor().max(0.0) as usize;
    let mut best: Option<(usize, f64)> = None;
    for s in 0..=last {
        // The short-term values whose 3 s lie inside [s, s + w].
        let a = (s + 2).min(curve.len());
        let b = (s + w).min(curve.len());
        if a >= b {
            continue;
        }
        let e: f64 = curve[a..b]
            .iter()
            .map(|&v| {
                if known(v) {
                    10f64.powf(v as f64 / 10.0)
                } else {
                    0.0
                }
            })
            .sum::<f64>()
            / (b - a) as f64;
        if best.is_none_or(|x| e > x.1) {
            best = Some((s, e));
        }
    }
    match best {
        Some((s, _)) => (s as f64, s as f64 + secs),
        None => (0.0, secs),
    }
}

/// Before and after at equal loudness from the integrated loudness of
/// the mix and the master: (gain on the master, gain on the mix) in dB.
/// The louder one is turned down to the other, nothing is turned up.
/// None when either is unknown (then the meters decide).
pub fn compare_gains(mix: f32, master: f32) -> Option<(f32, f32)> {
    if !known(mix) || !known(master) {
        return None;
    }
    Some((
        (mix - master).clamp(-24.0, 0.0),
        (master - mix).clamp(-24.0, 0.0),
    ))
}

/// The gain (dB) that brings the mix to the master's loudness, for the
/// delta (master minus mix): what is left is what the master changed,
/// not the level.
pub fn delta_gain(mix: f32, master: f32) -> Option<f32> {
    (known(mix) && known(master)).then(|| (master - mix).clamp(-24.0, 24.0))
}

/// The common level of a set of candidates: the quietest of them, so a
/// candidate is only ever turned down (nothing clips, louder never wins).
pub fn reference(lufs: impl IntoIterator<Item = f32>) -> Option<f32> {
    lufs.into_iter()
        .filter(|x| known(*x))
        .min_by(|a, b| a.total_cmp(b))
}

/// The monitor gain (dB) for a candidate at `lufs` against the common
/// `reference`: 0 or below.
pub fn compensation(reference: f32, lufs: f32) -> f32 {
    if !known(reference) || !known(lufs) {
        return 0.0;
    }
    (reference - lufs).clamp(-24.0, 0.0)
}

/// One line on a switch: "Loud is 3.1 LU louder than Balanced,
/// compensated -3.1 dB".
pub fn level_line(name: &str, lufs: f32, prev: Option<(&str, f32)>, gain: f32) -> String {
    let comp = if gain.abs() < 0.05 {
        "played as it is".to_string()
    } else {
        format!("compensated {gain:+.1} dB")
    };
    match prev {
        Some((p, l)) if known(l) && known(lufs) && p != name => {
            let d = lufs - l;
            if d.abs() < 0.1 {
                format!("{name} is as loud as {p}, {comp}")
            } else {
                format!(
                    "{name} is {:.1} LU {} than {p}, {comp}",
                    d.abs(),
                    if d > 0.0 { "louder" } else { "quieter" }
                )
            }
        }
        _ if known(lufs) => format!("{name}: {lufs:.1} LUFS on the loop, {comp}"),
        _ => format!("{name}: measuring the loop..."),
    }
}

/// What changed between two settings in a few words: the target, then
/// the macros that moved most ("Weight +12 %, target -11 -> -9.5 LUFS"),
/// and how many details besides.
pub fn describe_change(before: &[f32], after: &[f32]) -> String {
    let get = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(PARAMS[i].default);
    let mut parts: Vec<(f32, String)> = Vec::new();
    for &m in MACROS.iter().skip(1) {
        let d = get(after, m) - get(before, m);
        if d.abs() >= 0.5 {
            parts.push((d.abs(), format!("{} {d:+.0} %", PARAMS[m].name)));
        }
    }
    parts.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<String> = parts.into_iter().take(3).map(|p| p.1).collect();
    let (l0, l1) = (get(before, LOUDNESS), get(after, LOUDNESS));
    if (l1 - l0).abs() >= 0.05 {
        out.push(format!("target {l0:.1} -> {l1:.1} LUFS"));
    }
    let details = (0..COUNT)
        .filter(|&i| !MACROS.contains(&i) && !PARAMS[i].keep)
        .filter(|&i| (get(after, i) - get(before, i)).abs() > 1e-4)
        .count();
    if details > 0 {
        out.push(format!(
            "{details} detail{}",
            if details == 1 { "" } else { "s" }
        ));
    }
    if out.is_empty() {
        "no change".into()
    } else {
        out.join(", ")
    }
}

/// A shuffled order of `n` items from `seed` (blind listening).
pub fn shuffle(n: usize, seed: u64) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).collect();
    let mut x = seed | 1;
    for i in (1..n).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let j = (x % (i as u64 + 1)) as usize;
        v.swap(i, j);
    }
    v
}

/// The blind label of position `k` ("A", "B", ...).
pub fn blind_label(k: usize) -> String {
    let c = (b'A' + (k % 26) as u8) as char;
    if k < 26 {
        c.to_string()
    } else {
        format!("{c}{}", k / 26)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_is_the_loudest_fifteen_seconds() {
        // 60 s: quiet, a loud part from 30 to 45 s, quiet again. The
        // short-term value at t covers the 3 s before t: fully loud from
        // 33 to 45 s.
        let curve: Vec<f32> = (0..60)
            .map(|k| {
                let t = k as f64 + 1.0;
                if (33.0..=45.0).contains(&t) {
                    -9.0
                } else {
                    -20.0
                }
            })
            .collect();
        let (a, b) = loudest_window(&curve, 60.0, LOOP_SECS);
        assert_eq!((a, b), (30.0, 45.0));
        // Short tracks loop whole; no lane: the start.
        assert_eq!(loudest_window(&curve, 10.0, LOOP_SECS), (0.0, 10.0));
        assert_eq!(loudest_window(&[], 100.0, LOOP_SECS), (0.0, 15.0));
        // Silence (unknown values) never wins over sound.
        let mut c2 = vec![-100.0f32; 40];
        c2[35] = -30.0;
        let (a, _) = loudest_window(&c2, 40.0, LOOP_SECS);
        assert!(a + 2.0 <= 35.0 && a + 15.0 >= 36.0, "{a}");
    }

    #[test]
    fn compare_turns_the_louder_down_only() {
        // A master 6 LU louder than its mix: the master goes down 6 dB.
        assert_eq!(compare_gains(-20.0, -14.0), Some((-6.0, 0.0)));
        // A quieter master: the mix goes down.
        assert_eq!(compare_gains(-12.0, -15.0), Some((0.0, -3.0)));
        assert_eq!(compare_gains(-80.0, -14.0), None);
        assert_eq!(compare_gains(-14.0, f32::NAN), None);
        // Never more than 24 dB.
        assert_eq!(compare_gains(-60.0, -6.0), Some((-24.0, 0.0)));
        assert_eq!(delta_gain(-20.0, -14.0), Some(6.0));
    }

    #[test]
    fn auditions_play_at_the_quietest_level() {
        let set = [-9.5f32, -11.0, -14.0, -100.0];
        let r = reference(set).unwrap();
        assert_eq!(r, -14.0);
        assert!((compensation(r, -9.5) + 4.5).abs() < 1e-6);
        assert_eq!(compensation(r, -14.0), 0.0);
        assert_eq!(compensation(r, -100.0), 0.0);
        // A quieter newcomer becomes the reference; nothing goes up.
        assert_eq!(compensation(-20.0, -30.0), 0.0);
        assert_eq!(reference([]), None);
        let l = level_line("Loud", -9.9, Some(("Balanced", -13.0)), -3.1);
        assert_eq!(
            l,
            "Loud is 3.1 LU louder than Balanced, compensated -3.1 dB"
        );
        let l = level_line("Dynamic", -16.0, Some(("Loud", -9.0)), 0.0);
        assert!(
            l.contains("7.0 LU quieter than Loud, played as it is"),
            "{l}"
        );
    }

    #[test]
    fn changes_in_a_few_words() {
        let a = defaults();
        let mut b = a.clone();
        b[WEIGHT] = 12.0;
        b[LOUDNESS] = -9.5;
        b[GLUE] = 3.0;
        b[CEILING] = -1.5;
        b[PREVIEW] = 2.0;
        assert_eq!(
            describe_change(&a, &b),
            "Weight +12 %, Glue +3 %, target -14.0 -> -9.5 LUFS, 1 detail"
        );
        assert_eq!(describe_change(&a, &a), "no change");
    }

    #[test]
    fn blind_orders_are_permutations() {
        for seed in [1u64, 7, 12345] {
            let mut v = shuffle(4, seed);
            v.sort_unstable();
            assert_eq!(v, vec![0, 1, 2, 3]);
        }
        assert_ne!(shuffle(8, 3), shuffle(8, 4));
        assert_eq!(blind_label(0), "A");
        assert_eq!(blind_label(3), "D");
    }
}
