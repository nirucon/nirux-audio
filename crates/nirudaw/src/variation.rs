//! Preset variation: a small, seeded nudge of a plugin's sound
//! parameters, so a preset can be explored without breaking it. Only
//! continuous parameters move (never a choice, a switch, a mode, the
//! output level, the tuning or the timing), each by at most `amount`
//! of a quarter of its travel; a section switched off at its "Off" end
//! stays off; decibel controls move by at most 3 dB at full amount.
use niruaudio::param::{Kind, Off, ParamInfo, Unit};

/// Parameter keys that are never nudged (a part of the key is enough).
const KEEP: &[&str] = &[
    "output",
    "out_",
    "volume",
    "master",
    "ceiling",
    "makeup",
    "trim",
    "seed",
    "tempo",
    "bpm",
    "sync",
    "tune",
    "transpose",
    "semi",
    "fine",
    "oct",
    "root",
    "channel",
    "voices",
    "bend",
    "latency",
    "glide",
    "midi",
    "learn",
    "input",
];

/// Whether a parameter may be nudged.
pub fn eligible(p: &ParamInfo) -> bool {
    if !matches!(p.kind, Kind::Float { .. }) || !p.automatable || p.keep {
        return false;
    }
    if p.max <= p.min {
        return false;
    }
    let k = p.key.to_ascii_lowercase();
    !KEEP.iter().any(|w| k.contains(w))
}

fn unit(seed: u32, i: usize) -> f32 {
    let mut x = (seed as u64) << 32 ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// The values after a nudge of `amount` (0..1) with `seed`.
pub fn vary(params: &[ParamInfo], values: &[f32], amount: f32, seed: u32) -> Vec<f32> {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return values.to_vec();
    }
    values
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let Some(p) = params.get(i) else {
                return v;
            };
            if !eligible(p) {
                return v;
            }
            let off = match p.off {
                Off::AtMin => (v - p.min).abs() < 1e-6,
                Off::AtMax => (v - p.max).abs() < 1e-6,
                _ => false,
            };
            if off {
                return v;
            }
            let u = unit(seed, i) * 2.0 - 1.0;
            let nv = if p.unit == Unit::Db {
                v + u * 3.0 * amount
            } else {
                let n = p.to_normalized(v) + u * 0.25 * amount;
                p.from_normalized(n.clamp(0.0, 1.0))
            };
            // Never onto the "Off" end by accident.
            let nv = nv.clamp(p.min, p.max);
            let nv = match p.off {
                Off::AtMin if (nv - p.min).abs() < 1e-6 => v,
                Off::AtMax if (nv - p.max).abs() < 1e-6 => v,
                _ => nv,
            };
            p.sanitize(nv)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_real_preset_moves_a_little_and_keeps_its_level() {
        let e = crate::plugins::find("nirusynth").unwrap();
        let p = e.presets().into_iter().next().unwrap();
        let v = p.values.clone();
        let a = vary(e.params, &v, 0.2, 7);
        let b = vary(e.params, &v, 0.2, 7);
        assert_eq!(a, b, "seeded");
        let c = vary(e.params, &v, 0.2, 8);
        assert_ne!(a, c);
        let mut moved = 0;
        for (i, p) in e.params.iter().enumerate() {
            if !eligible(p) {
                assert_eq!(a[i], v[i], "{} must not move", p.key);
                continue;
            }
            if (a[i] - v[i]).abs() > 1e-6 {
                moved += 1;
            }
            let d = (p.to_normalized(a[i]) - p.to_normalized(v[i])).abs();
            assert!(d <= 0.051 || p.unit == Unit::Db, "{} moved {d}", p.key);
        }
        assert!(moved > 5, "{moved}");
        // No amount: nothing moves.
        assert_eq!(vary(e.params, &v, 0.0, 3), v);
    }

    #[test]
    fn choices_switches_and_output_never_move() {
        for e in crate::plugins::all() {
            for p in e.params {
                let k = p.key;
                if k.contains("output") || k.contains("volume") {
                    assert!(!eligible(p), "{}: {k}", e.slug);
                }
                if !matches!(p.kind, Kind::Float { .. }) {
                    assert!(!eligible(p));
                }
            }
        }
    }
}
