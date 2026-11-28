//! Scales, note names and the automatic key.

pub const NAMES: &[&str] = &[
    "Chromatic",
    "Major",
    "Minor",
    "Harm. minor",
    "Dorian",
    "Phrygian",
    "Mixolydian",
    "Locrian",
    "Phryg. dom.",
    "Hungarian",
    "Dbl harmonic",
    "Penta minor",
    "Penta major",
];
pub const CHROMATIC: usize = 0;

/// Steps of each scale from its tonic.
const STEPS: [&[u8]; 13] = [
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    &[0, 2, 4, 5, 7, 9, 11],
    &[0, 2, 3, 5, 7, 8, 10],
    &[0, 2, 3, 5, 7, 8, 11],
    &[0, 2, 3, 5, 7, 9, 10],
    &[0, 1, 3, 5, 7, 8, 10],
    &[0, 2, 4, 5, 7, 9, 10],
    &[0, 1, 3, 5, 6, 8, 10],
    &[0, 1, 4, 5, 7, 8, 10],
    &[0, 2, 3, 6, 7, 8, 11],
    &[0, 1, 4, 5, 7, 8, 11],
    &[0, 3, 5, 7, 10],
    &[0, 2, 4, 7, 9],
];

/// The pitch classes of `scale` on `key` as a 12-bit mask (bit 0 = C).
pub fn mask(key: usize, scale: usize) -> u16 {
    let mut m = 0u16;
    for &s in STEPS[scale.min(STEPS.len() - 1)] {
        m |= 1 << ((key + s as usize) % 12);
    }
    m
}

/// The allowed note (MIDI number) nearest to `pitch` (MIDI, fractional).
pub fn nearest(pitch: f32, mask: u16) -> f32 {
    let base = pitch.round();
    if mask == 0 {
        return base;
    }
    let mut best = base;
    let mut dist = f32::MAX;
    for d in -6i32..=6 {
        let n = base + d as f32;
        let pc = (n as i32).rem_euclid(12);
        if mask & (1 << pc) != 0 {
            let e = (pitch - n).abs();
            if e < dist {
                dist = e;
                best = n;
            }
        }
    }
    best
}

/// The note name of a MIDI number ("A3").
pub fn note_name(midi: f32) -> String {
    let n = midi.round() as i32;
    let name = crate::params::KEYS[n.rem_euclid(12) as usize];
    format!("{name}{}", n.div_euclid(12) - 1)
}

pub fn hz_to_midi(hz: f32) -> f32 {
    69.0 + 12.0 * (hz.max(1.0) / 440.0).log2()
}

pub fn midi_to_hz(m: f32) -> f32 {
    440.0 * 2f32.powf((m - 69.0) / 12.0)
}

/// Pitch-class weights for a scale on C: the classic Krumhansl-Kessler
/// profiles for major and minor, and for the others the tonic and fifth
/// stressed over the remaining scale steps.
fn profile(scale: usize) -> [f32; 12] {
    const MAJOR: [f32; 12] = [
        6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
    ];
    const MINOR: [f32; 12] = [
        6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
    ];
    match scale {
        1 => MAJOR,
        2 => MINOR,
        _ => {
            let m = mask(0, scale);
            let mut p = [1.5f32; 12];
            for (pc, v) in p.iter_mut().enumerate() {
                if m & (1 << pc) != 0 {
                    *v = 4.0;
                }
            }
            p[0] = 6.4;
            if m & (1 << 7) != 0 {
                p[7] = 5.0;
            }
            p
        }
    }
}

/// The best tonic for `scale` given time spent on each pitch class, and
/// how clearly it wins (0..1).
pub fn estimate_key(hist: &[f32; 12], scale: usize) -> (usize, f32) {
    let total: f32 = hist.iter().sum();
    if total <= 1e-6 || scale == CHROMATIC {
        return (0, 0.0);
    }
    let prof = profile(scale);
    let mean_h = total / 12.0;
    let mean_p = prof.iter().sum::<f32>() / 12.0;
    let mut scores = [0.0f32; 12];
    for (tonic, s) in scores.iter_mut().enumerate() {
        let (mut num, mut dh, mut dp) = (0.0, 0.0, 0.0);
        for pc in 0..12 {
            let h = hist[pc] - mean_h;
            let p = prof[(pc + 12 - tonic) % 12] - mean_p;
            num += h * p;
            dh += h * h;
            dp += p * p;
        }
        let corr = num / (dh * dp).sqrt().max(1e-9);
        // Time spent on the scale's own notes counts as much as the shape.
        let m = mask(tonic, scale);
        let inside: f32 = (0..12)
            .filter(|pc| m & (1 << pc) != 0)
            .map(|pc| hist[pc])
            .sum();
        *s = 0.5 * corr + inside / total;
    }
    let mut best = 0;
    for k in 1..12 {
        if scores[k] > scores[best] {
            best = k;
        }
    }
    let mut second = f32::MIN;
    for (k, &v) in scores.iter().enumerate() {
        if k != best {
            second = second.max(v);
        }
    }
    let conf = ((scores[best] - second) * 4.0).clamp(0.0, 1.0) * scores[best].clamp(0.0, 1.0);
    (best, conf)
}
