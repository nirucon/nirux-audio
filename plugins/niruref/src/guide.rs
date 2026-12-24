//! Guidance: short sentences on what differs between the mix and the
//! reference, built on the editor thread from what the analysers publish.
//! Only differences larger than the chosen threshold are reported, the
//! largest first.
use crate::meter::{band_hz, Stats, BANDS, FLOOR};

/// Frequency regions the guidance talks about: (from Hz, to Hz, name).
pub const REGIONS: &[(f32, f32, &str)] = &[
    (20.0, 50.0, "sub lows below 50 Hz"),
    (50.0, 120.0, "low end (50 to 120 Hz)"),
    (120.0, 400.0, "low mids (120 to 400 Hz)"),
    (400.0, 2000.0, "mids (400 Hz to 2 kHz)"),
    (2000.0, 6000.0, "presence (2 to 6 kHz)"),
    (8000.0, 18500.0, "air above 8 kHz"),
];

/// The thresholds of the Guidance choice: tonal and level differences in
/// dB, width in percentage points.
pub fn thresholds(choice: usize) -> (f32, f32) {
    match choice {
        0 => (1.5, 6.0),
        2 => (4.0, 15.0),
        _ => (2.5, 10.0),
    }
}

/// A spectrum relative to its own level: each band minus the mean of the
/// bands from 100 Hz to 8 kHz (in dB), so two tracks at different
/// loudness compare by their balance. None without enough data.
pub fn relative(spec: &[f32; BANDS]) -> Option<[f32; BANDS]> {
    let mut sum = 0.0;
    let mut n = 0;
    for (k, &v) in spec.iter().enumerate() {
        let f = band_hz(k);
        if (100.0..=8000.0).contains(&f) {
            if v <= FLOOR + 1.0 {
                return None;
            }
            sum += v;
            n += 1;
        }
    }
    if n == 0 {
        return None;
    }
    let mean = sum / n as f32;
    let mut out = [FLOOR; BANDS];
    for (o, &v) in out.iter_mut().zip(spec) {
        if v > FLOOR + 1.0 {
            *o = v - mean;
        }
    }
    Some(out)
}

/// The mean difference mix - reference over a region (dB), from
/// relative spectra. None when a side has nothing there.
pub fn region_diff(mix: &[f32; BANDS], reference: &[f32; BANDS], lo: f32, hi: f32) -> Option<f32> {
    let mut sum = 0.0;
    let mut n = 0;
    for k in 0..BANDS {
        let f = band_hz(k);
        if f >= lo && f < hi {
            if mix[k] <= FLOOR + 1.0 || reference[k] <= FLOOR + 1.0 {
                continue;
            }
            // Very quiet bands on both sides say nothing about balance.
            if mix[k] < -60.0 && reference[k] < -60.0 {
                continue;
            }
            sum += (mix[k] - reference[k]).clamp(-40.0, 40.0);
            n += 1;
        }
    }
    (n > 0).then_some(sum / n as f32)
}

/// Everything the guidance looks at.
pub struct Input<'a> {
    pub mix: &'a Stats,
    pub reference: &'a Stats,
    pub mix_spec: &'a [f32; BANDS],
    pub ref_spec: &'a [f32; BANDS],
    pub has_reference: bool,
    /// The Guidance choice (0 strict, 1 normal, 2 relaxed).
    pub strictness: usize,
}

fn amount(db: f32) -> String {
    let a = db.abs();
    if a < 9.5 {
        format!("{a:.1} dB")
    } else {
        format!("{a:.0} dB")
    }
}

/// The guidance lines, the most important first (at most `max`).
pub fn lines(inp: &Input, max: usize) -> Vec<String> {
    if !inp.has_reference {
        return vec!["Load a reference track (WAV, FLAC, MP3) in a slot.".into()];
    }
    let mix_level = inp.mix.loudness();
    if mix_level.is_none() {
        return vec!["Play your mix to compare it with the reference.".into()];
    }
    let (tone, width_t) = thresholds(inp.strictness);
    // (weight for sorting, sentence)
    let mut out: Vec<(f32, String)> = Vec::new();

    // Tonal balance by region.
    if let (Some(m), Some(r)) = (relative(inp.mix_spec), relative(inp.ref_spec)) {
        for &(lo, hi, name) in REGIONS {
            let Some(d) = region_diff(&m, &r, lo, hi) else {
                continue;
            };
            if d.abs() >= tone {
                let word = if d < 0.0 { "less" } else { "more" };
                out.push((
                    d.abs() / tone,
                    format!(
                        "Your mix has {} {word} {name} than the reference.",
                        amount(d)
                    ),
                ));
            }
        }
    }

    // Loudness.
    if let (Some(m), Some(r)) = (mix_level, inp.reference.loudness()) {
        let d = m - r;
        if d.abs() >= tone.max(1.0) {
            let word = if d < 0.0 { "quieter" } else { "louder" };
            out.push((
                d.abs() / tone.max(1.0) * 0.9,
                format!(
                    "Your mix is {:.1} LU {word} than the reference ({m:.1} against {r:.1} LUFS).",
                    d.abs()
                ),
            ));
        }
    }

    // Dynamics: the peak to loudness ratio, else the crest factor.
    let (mp, rp) = (inp.mix.plr, inp.reference.plr);
    if inp.mix.integrated > FLOOR + 1.0
        && inp.reference.integrated > FLOOR + 1.0
        && mp > 0.0
        && rp > 0.0
    {
        let d = mp - rp;
        if d.abs() >= tone.max(1.5) {
            let s = if d < 0.0 {
                format!("Your mix is more compressed than the reference (PLR {mp:.1} against {rp:.1} dB).")
            } else {
                format!(
                    "Your mix is more dynamic than the reference (PLR {mp:.1} against {rp:.1} dB)."
                )
            };
            out.push((d.abs() / tone.max(1.5) * 0.8, s));
        }
    } else {
        let d = inp.mix.crest - inp.reference.crest;
        if inp.mix.crest > 0.0 && inp.reference.crest > 0.0 && d.abs() >= tone.max(1.5) {
            let word = if d < 0.0 { "less" } else { "more" };
            out.push((
                d.abs() / tone.max(1.5) * 0.8,
                format!(
                    "Your mix has {} {word} crest (peak over RMS) than the reference.",
                    amount(d)
                ),
            ));
        }
    }

    // Stereo width.
    let d = inp.mix.width - inp.reference.width;
    if d.abs() >= width_t {
        let word = if d < 0.0 { "narrower" } else { "wider" };
        out.push((
            d.abs() / width_t * 0.7,
            format!(
                "Your mix is {word} than the reference (width {:.0} % against {:.0} %).",
                inp.mix.width, inp.reference.width
            ),
        ));
    }
    let d = inp.mix.low_width - inp.reference.low_width;
    if d >= width_t && inp.mix.low_width >= 10.0 {
        out.push((
            d / width_t * 0.75,
            format!(
                "The lows below 150 Hz are wider than the reference ({:.0} % against {:.0} %): try mono bass.",
                inp.mix.low_width, inp.reference.low_width
            ),
        ));
    }

    // Problems no reference is needed for.
    if inp.mix.true_peak > -1.0 {
        out.push((
            1.5,
            format!(
                "True peak reaches {:+.1} dBTP: leave 1 dB of headroom for encoding.",
                inp.mix.true_peak
            ),
        ));
    }
    if inp.mix.correlation < 0.1 && inp.mix.seconds > 1.0 {
        out.push((
            1.4,
            format!(
                "Correlation is {:.2}: check the mix in mono (phase).",
                inp.mix.correlation
            ),
        ));
    }

    if out.is_empty() {
        return vec![format!(
            "Close to the reference: no difference of {tone:.1} dB or more."
        )];
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().take(max).map(|(_, s)| s).collect()
}
