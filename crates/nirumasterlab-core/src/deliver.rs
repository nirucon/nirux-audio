//! Deliverable rules and checks: digital (streaming and download), CD,
//! vinyl and tape. Pure functions on measurements, so they are easy to
//! test; `render` produces the audio and calls them.
//!
//! The numbers here are common practice, not standards (except the Red
//! Book limits, in `cd`). Platform levels and vinyl side times change
//! with platforms, plants and cutting engineers; the reports say so.
use crate::analysis::Analysis;
use crate::checks::Check;

/// The digital true-peak ceiling: the project's, or automatic (-1 dBTP,
/// -2 dBTP for masters louder than -14 LUFS, as Spotify asks: dense
/// masters overshoot more in lossy codecs, measured up to 1.5 dB on a
/// -10.5 LUFS doom master in AAC). Before 0.16 the line was -12 LUFS.
pub fn digital_ceiling(setting: f32, target: f32) -> f32 {
    if setting < 0.0 {
        setting
    } else if target > -14.0 {
        -2.0
    } else {
        -1.0
    }
}

/// Approximate reference levels of the platforms (LUFS) and whether they
/// turn quiet tracks up. They are approximations: check before relying
/// on them.
pub const PLATFORMS: [(&str, f32, bool); 4] = [
    ("Spotify", -14.0, true),
    ("Apple Music", -16.0, true),
    ("YouTube", -14.0, false),
    ("Tidal", -14.0, false),
];

/// The gain a platform applies (dB) to a track: down to its level, and
/// up only as far as the true peak allows (to -1 dBTP) where the
/// platform turns up at all.
pub fn platform_gain(integrated: f32, true_peak: f32, reference: f32, turns_up: bool) -> f32 {
    let g = reference - integrated;
    if g <= 0.0 {
        g
    } else if turns_up {
        g.min((-1.0 - true_peak).max(0.0))
    } else {
        0.0
    }
}

/// How a streaming platform treats tracks quieter than its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Up {
    /// Never turned up.
    Never,
    /// Turned up only as far as the peaks allow (to -1 dBTP).
    ToPeak,
    /// Turned up all the way, with a limiter catching the peaks
    /// (Spotify Loud).
    Limiter,
}

/// A streaming platform's loudness normalisation as the preview models
/// it. Sources and how sure each figure is: NOTES.md ("Streaming
/// normalisation"). Order: the Platform parameter's choices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Platform {
    pub name: &'static str,
    /// The level it plays at (LUFS); None: no normalisation.
    pub lufs: Option<f32>,
    pub up: Up,
    /// It plays albums at one gain for the whole album (album
    /// normalisation) when an album is played.
    pub album: bool,
    /// The figures come from secondary sources only.
    pub uncertain: bool,
}

pub const STREAMING: [Platform; 8] = [
    Platform {
        name: "Spotify",
        lufs: Some(-14.0),
        up: Up::ToPeak,
        album: true,
        uncertain: false,
    },
    Platform {
        name: "Apple Music",
        lufs: Some(-16.0),
        up: Up::ToPeak,
        album: true,
        uncertain: true,
    },
    Platform {
        name: "YouTube",
        lufs: Some(-14.0),
        up: Up::Never,
        album: false,
        uncertain: true,
    },
    Platform {
        name: "Tidal",
        lufs: Some(-14.0),
        up: Up::Never,
        album: true,
        uncertain: true,
    },
    Platform {
        name: "Spotify Loud",
        lufs: Some(-11.0),
        up: Up::Limiter,
        album: true,
        uncertain: false,
    },
    Platform {
        name: "Amazon Music",
        lufs: Some(-14.0),
        up: Up::Never,
        album: false,
        uncertain: true,
    },
    Platform {
        name: "Deezer",
        lufs: Some(-15.0),
        up: Up::Never,
        album: false,
        uncertain: true,
    },
    Platform {
        name: "SoundCloud",
        lufs: None,
        up: Up::Never,
        album: false,
        uncertain: true,
    },
];

/// The platform for a Platform parameter value.
pub fn streaming(k: usize) -> &'static Platform {
    &STREAMING[k.min(STREAMING.len() - 1)]
}

impl Platform {
    /// The gain (dB) it gives a track (or an album, with the album's
    /// loudness and highest true peak). With a limiter (Spotify Loud) the
    /// gain is the full step up; the limiter takes the peaks.
    pub fn gain(&self, integrated: f32, true_peak: f32) -> f32 {
        let Some(lvl) = self.lufs else {
            return 0.0;
        };
        if !integrated.is_finite() || integrated <= -70.0 {
            return 0.0;
        }
        match self.up {
            Up::Limiter => lvl - integrated,
            Up::ToPeak => platform_gain(integrated, true_peak, lvl, true),
            Up::Never => platform_gain(integrated, true_peak, lvl, false),
        }
    }

    /// The gain the preview plays: as `gain`, but never so far up that
    /// the true peak would pass -1 dBTP (the preview has no limiter).
    pub fn preview_gain(&self, integrated: f32, true_peak: f32) -> f32 {
        let g = self.gain(integrated, true_peak);
        if g > 0.0 {
            g.min((-1.0 - true_peak).max(0.0))
        } else {
            g
        }
    }

    /// What it does to a master, in a sentence: "Spotify turns this down
    /// by 4.2 dB." With `album`, for the whole album.
    pub fn sentence(&self, integrated: f32, true_peak: f32, album: bool) -> String {
        let what = if album { "the album" } else { "this" };
        let Some(lvl) = self.lufs else {
            return format!("{} plays {what} as it is (no normalisation).", self.name);
        };
        let g = self.gain(integrated, true_peak);
        if g < -0.05 {
            let mut s = format!("{} turns {what} down by {:.1} dB.", self.name, -g);
            if self.up == Up::Limiter {
                s.push_str(&format!(
                    " Louder than {lvl:.0} LUFS gains nothing even in Loud mode."
                ));
            } else if integrated > lvl + 0.5 {
                s.push_str(" The extra loudness gains nothing there.");
            }
            s
        } else if g > 0.05 {
            match self.up {
                Up::Limiter => format!(
                    "{} turns {what} up by {g:.1} dB through its limiter.",
                    self.name
                ),
                _ => format!("{} turns {what} up by {g:.1} dB.", self.name),
            }
        } else if integrated < lvl - 0.5 && self.up != Up::Never {
            format!(
                "{} cannot turn {what} up: the peaks leave no room.",
                self.name
            )
        } else if integrated < lvl - 0.5 {
            format!(
                "{} plays {what} as it is ({:.1} dB below its {lvl:.0} LUFS).",
                self.name,
                lvl - integrated
            )
        } else {
            format!("{} plays {what} as it is.", self.name)
        }
    }
}

/// The album's loudness from its tracks' (integrated LUFS, seconds): the
/// time-weighted power mean (close to measuring the whole album, without
/// the gating across tracks). -inf for nothing.
pub fn album_loudness(tracks: &[(f32, f64)]) -> f32 {
    let mut e = 0.0f64;
    let mut t = 0.0f64;
    for &(l, s) in tracks {
        if l.is_finite() && l > -70.0 && s > 0.0 {
            e += 10f64.powf(l as f64 / 10.0) * s;
            t += s;
        }
    }
    if t > 0.0 {
        (10.0 * (e / t).log10()) as f32
    } else {
        f32::NEG_INFINITY
    }
}

/// Lines like "Spotify: turned down 2.4 dB" for a report.
pub fn platform_notes(a: &Analysis) -> Vec<String> {
    PLATFORMS
        .iter()
        .map(|(name, lvl, up)| {
            let g = platform_gain(a.integrated, a.true_peak, *lvl, *up);
            if g < -0.05 {
                format!("{name} (about {lvl:.0} LUFS): turned down {:.1} dB", -g)
            } else if g > 0.05 {
                format!("{name} (about {lvl:.0} LUFS): turned up {g:.1} dB")
            } else {
                format!("{name} (about {lvl:.0} LUFS): played as it is")
            }
        })
        .collect()
}

/// Checks on one rendered digital or CD file.
pub fn level_checks(name: &str, a: &Analysis, ceiling: f32, target: Option<f32>) -> Vec<Check> {
    let mut c = Vec::new();
    if a.true_peak > ceiling + 0.05 {
        c.push(
            Check::fail(
                "tp.ceiling",
                format!(
                    "{name}: true peak {:.2} dBTP is over the {ceiling:.1} dBTP ceiling",
                    a.true_peak
                ),
            )
            .at(a.peaks_over(ceiling + 0.05)),
        );
    } else {
        c.push(Check::pass(
            "tp.ceiling",
            format!(
                "{name}: true peak {:.2} dBTP (ceiling {ceiling:.1})",
                a.true_peak
            ),
        ));
    }
    if let Some(t) = target {
        let d = a.integrated - t;
        if d.abs() > 1.0 {
            c.push(Check::warn(
                "loudness.target",
                format!(
                    "{name}: {:.1} LUFS, {:+.1} LU from the {t:.1} LUFS target",
                    a.integrated, d
                ),
            ));
        }
    }
    if a.clipped_samples > 0 {
        c.push(
            Check::warn(
                "clip.samples",
                format!(
                    "{name}: {} samples sit at full scale in runs (clipping in the source or the chain)",
                    a.clipped_samples
                ),
            )
            .at(a.clipping()),
        );
    }
    if a.dc[0].abs() > 0.001 || a.dc[1].abs() > 0.001 {
        c.push(
            Check::warn(
                "dc.offset",
                format!("{name}: DC offset {:.4} / {:.4}", a.dc[0], a.dc[1]),
            )
            .at(a.dc_over(0.001)),
        );
    }
    if a.plr < 6.0 && a.integrated > -70.0 {
        c.push(Check::info(
            "plr.low",
            format!("{name}: PLR {:.1} dB, very dense (heavily limited)", a.plr),
        ));
    }
    c
}

/// The post-codec check: the true peak after encoding and decoding.
/// `delivered`: the file is part of the delivery (MP3); else it is what a
/// platform's encoder would make (AAC), which is a warning at most.
pub fn codec_check(name: &str, codec: &str, tp: f32, delivered: bool) -> Check {
    if tp > 0.0 && !delivered {
        Check::warn(
            "codec.clip",
            format!(
                "{name}: {codec} would decode to {tp:+.2} dBTP and clip; a lower ceiling avoids it"
            ),
        )
    } else if tp > 0.0 {
        Check::fail(
            "codec.clip",
            format!("{name}: {codec} decodes to {tp:+.2} dBTP and clips: lower the ceiling"),
        )
    } else if tp > -0.3 {
        Check::warn(
            "codec.peak",
            format!("{name}: {codec} decodes to {tp:+.2} dBTP, close to clipping"),
        )
    } else {
        Check::pass(
            "codec.peak",
            format!("{name}: {codec} decodes to {tp:+.2} dBTP"),
        )
    }
}

// ---------------------------------------------------------------- sides

/// Comfortable and maximum side lengths (seconds) for a record size and
/// speed, as cutting engineers commonly quote them. Longer sides are cut
/// quieter and with less bass.
pub fn vinyl_side_limits(inches: u32, rpm: u32) -> (f64, f64) {
    match (inches, rpm) {
        (12, 45) => (12.0 * 60.0, 15.0 * 60.0),
        (12, _) => (18.0 * 60.0, 24.0 * 60.0),
        (10, 45) => (8.0 * 60.0, 10.0 * 60.0),
        (10, _) => (12.0 * 60.0, 15.0 * 60.0),
        (7, 33) => (5.5 * 60.0, 7.5 * 60.0),
        _ => (4.5 * 60.0, 6.0 * 60.0),
    }
}

/// The playing time of one side of a tape (seconds).
pub fn tape_side_seconds(kind: &str) -> f64 {
    match kind {
        "C46" => 23.0 * 60.0,
        "C90" => 45.0 * 60.0,
        "Reel 15 ips" => 32.0 * 60.0,
        "Reel 7.5 ips" => 64.0 * 60.0,
        _ => 30.0 * 60.0,
    }
}

pub const TAPE_KINDS: &[&str] = &["C46", "C60", "C90", "Reel 15 ips", "Reel 7.5 ips"];

/// Side names: A, B, C, ...
pub fn side_name(i: usize) -> String {
    ((b'A' + (i % 26) as u8) as char).to_string()
}

/// Put tracks on sides in order: explicit sides are kept (a track without
/// one follows the one before it), otherwise the order is split into the
/// fewest sides (at least `min_sides`) whose longest side is as short as
/// possible within `max` seconds.
pub fn split_sides(
    lengths: &[f64],
    explicit: &[String],
    min_sides: usize,
    max: f64,
) -> Vec<String> {
    let n = lengths.len();
    if n == 0 {
        return Vec::new();
    }
    if explicit.iter().any(|s| !s.trim().is_empty()) {
        let mut out = Vec::with_capacity(n);
        let mut cur = "A".to_string();
        for i in 0..n {
            if let Some(s) = explicit.get(i).filter(|s| !s.trim().is_empty()) {
                cur = s.trim().to_uppercase();
            }
            out.push(cur.clone());
        }
        return out;
    }
    let total: f64 = lengths.iter().sum();
    let mut k = min_sides.max((total / max).ceil() as usize).max(1).min(n);
    loop {
        if let Some(parts) = best_partition(lengths, k, max) {
            let mut out = Vec::with_capacity(n);
            for (side, &(a, b)) in parts.iter().enumerate() {
                for _ in a..b {
                    out.push(side_name(side));
                }
            }
            return out;
        }
        if k >= n {
            // Every track alone still overflows: one per side.
            return (0..n).map(side_name).collect();
        }
        k += 1;
    }
}

/// Split into `k` contiguous parts minimising the longest; None when the
/// longest part would pass `max`.
fn best_partition(len: &[f64], k: usize, max: f64) -> Option<Vec<(usize, usize)>> {
    let n = len.len();
    let mut pre = vec![0.0; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + len[i];
    }
    // best[j][i]: the smallest longest side for the first i tracks in j sides.
    let inf = f64::INFINITY;
    let mut best = vec![vec![inf; n + 1]; k + 1];
    let mut cut = vec![vec![0usize; n + 1]; k + 1];
    best[0][0] = 0.0;
    for j in 1..=k {
        for i in j..=n {
            for p in (j - 1)..i {
                let v = best[j - 1][p].max(pre[i] - pre[p]);
                if v < best[j][i] {
                    best[j][i] = v;
                    cut[j][i] = p;
                }
            }
        }
    }
    if best[k][n] > max {
        return None;
    }
    let mut parts = Vec::new();
    let mut i = n;
    for j in (1..=k).rev() {
        let p = cut[j][i];
        parts.push((p, i));
        i = p;
    }
    parts.reverse();
    Some(parts)
}

/// Checks on one side of a record. `tracks`: (name, start within the
/// side in seconds, its analysis).
pub fn vinyl_checks(
    side: &str,
    seconds: f64,
    limits: (f64, f64),
    a: &Analysis,
    tracks: &[(String, f64, &Analysis)],
) -> Vec<Check> {
    let mut c = Vec::new();
    let mmss = |s: f64| format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32);
    if seconds > limits.1 {
        c.push(Check::fail(
            "vinyl.side_length",
            format!(
                "Side {side}: {} is longer than about {} for this size and speed",
                mmss(seconds),
                mmss(limits.1)
            ),
        ));
    } else if seconds > limits.0 {
        c.push(Check::warn(
            "vinyl.side_length",
            format!(
                "Side {side}: {} is past the comfortable {}; it will be cut quieter",
                mmss(seconds),
                mmss(limits.0)
            ),
        ));
    } else {
        c.push(Check::pass(
            "vinyl.side_length",
            format!(
                "Side {side}: {} (comfortable up to {})",
                mmss(seconds),
                mmss(limits.0)
            ),
        ));
    }
    if a.low_correlation < 0.5 || a.low_side_db > -15.0 {
        let lvl = if a.low_correlation < 0.0 {
            crate::checks::Level::Fail
        } else {
            crate::checks::Level::Warn
        };
        c.push(
            Check::new(
                lvl,
                "vinyl.low_mono",
                format!(
                    "Side {side}: lows below 150 Hz are not mono enough (correlation {:.2}, side {:.1} dB): turn on Mono below",
                    a.low_correlation, a.low_side_db
                ),
            )
            .at(a.low_wide_below(0.5)),
        );
    } else {
        c.push(Check::pass(
            "vinyl.low_mono",
            format!(
                "Side {side}: lows mono enough (correlation {:.2})",
                a.low_correlation
            ),
        ));
    }
    if a.worst_correlation < -0.2 {
        c.push(
            Check::warn(
                "vinyl.phase",
                format!(
                    "Side {side}: out of phase moments (correlation down to {:.2}); vertical groove motion",
                    a.worst_correlation
                ),
            )
            .at(a.phase_below(-0.2)),
        );
    }
    if a.hf_db > -16.0 {
        c.push(
            Check::warn(
                "vinyl.hf",
                format!(
                    "Side {side}: a lot of energy above 10 kHz ({:.1} dB of the total); the cutter may limit it",
                    a.hf_db
                ),
            )
            .at(a.bright_over(-16.0)),
        );
    }
    if a.sibilance_db > 12.0 {
        c.push(
            Check::warn(
                "vinyl.sibilance",
                format!(
                    "Side {side}: strong sibilance peaks ({:.1} dB); raise De-ess",
                    a.sibilance_db
                ),
            )
            .at(a.sibilance_over(12.0)),
        );
    }
    // Inner grooves: the last third of a side has less high frequency
    // headroom; bright or sibilant tracks there distort first.
    for (name, start, ta) in tracks {
        if *start > seconds * 0.6 && (ta.hf_db > -20.0 || ta.sibilance_db > 10.0) {
            // Where in the track: its brightest and most sibilant moments,
            // in the side's time.
            let mut at = ta.bright_over(-20.0);
            at.extend(ta.sibilance_over(10.0));
            at.sort_by(|x, y| x.start.total_cmp(&y.start));
            for s in at.iter_mut() {
                s.start += start;
                s.end += start;
            }
            c.push(
                Check::warn(
                    "vinyl.inner_groove",
                    format!(
                        "Side {side}: {name} is bright and near the label (inner groove distortion): consider it earlier on the side"
                    ),
                )
                .at(at),
            );
        }
    }
    if a.true_peak > -0.5 {
        c.push(
            Check::info(
                "vinyl.peak",
                format!(
                    "Side {side}: peaks reach {:.1} dBTP; cutting engineers like some headroom",
                    a.true_peak
                ),
            )
            .at(a.peaks_over(-0.5)),
        );
    }
    c
}

/// Checks on one side of a tape.
pub fn tape_checks(
    side: &str,
    seconds: f64,
    kind: &str,
    a: &Analysis,
    hf_loss_db: f32,
) -> Vec<Check> {
    let mut c = Vec::new();
    let max = tape_side_seconds(kind);
    let mmss = |s: f64| format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32);
    if seconds > max {
        c.push(Check::fail(
            "tape.side_length",
            format!(
                "Side {side}: {} does not fit a {kind} side ({})",
                mmss(seconds),
                mmss(max)
            ),
        ));
    } else {
        c.push(Check::pass(
            "tape.side_length",
            format!(
                "Side {side}: {} of {} on a {kind}",
                mmss(seconds),
                mmss(max)
            ),
        ));
    }
    if a.true_peak > -3.0 {
        c.push(
            Check::warn(
                "tape.headroom",
                format!(
                    "Side {side}: peaks at {:.1} dBTP; leave about 3 dB for the duplicator",
                    a.true_peak
                ),
            )
            .at(a.peaks_over(-3.0)),
        );
    }
    if hf_loss_db > 3.0 {
        c.push(
            Check::warn(
                "tape.saturation",
                format!(
                    "Side {side}: on ferric tape the top would compress by about {hf_loss_db:.1} dB at this level; ask for a lower recording level or Chrome tape"
                ),
            )
            .at(a.loudest_top()),
        );
    } else {
        c.push(Check::info(
            "tape.saturation",
            format!("Side {side}: ferric tape preview loses about {hf_loss_db:.1} dB above 8 kHz"),
        ));
    }
    c
}

/// Reference tones for duplication: 1 kHz at 0 VU (the level tone), then
/// 1 kHz, 10 kHz and 40 Hz at -10 VU... as a stereo program (30 s each,
/// 2 s of silence between). `zero_vu` is the dBFS level of 0 VU.
pub fn reference_tones(rate: u32, zero_vu: f32) -> (Vec<f32>, Vec<f32>, Vec<(String, f64)>) {
    let tones: [(f32, f32, &str); 4] = [
        (1000.0, 0.0, "1 kHz at 0 VU (level)"),
        (1000.0, -10.0, "1 kHz at -10 VU"),
        (10000.0, -20.0, "10 kHz at -20 VU (azimuth and top end)"),
        (40.0, -10.0, "40 Hz at -10 VU (low end)"),
    ];
    let sr = rate as f32;
    let mut l = Vec::new();
    let mut list = Vec::new();
    for (f, vu, name) in tones {
        let start = l.len() as f64 / rate as f64;
        list.push((name.to_string(), start));
        // dBFS RMS of the sine: 0 VU = zero_vu dBFS RMS.
        let amp = niruaudio::dsp::db_to_gain(zero_vu + vu) * std::f32::consts::SQRT_2;
        let n = (30.0 * sr) as usize;
        let ramp = (0.02 * sr) as usize;
        for i in 0..n {
            let env = (i.min(n - 1 - i) as f32 / ramp as f32).min(1.0);
            l.push(amp * env * (std::f32::consts::TAU * f * i as f32 / sr).sin());
        }
        l.extend(std::iter::repeat_n(0.0, (2.0 * sr) as usize));
    }
    let r = l.clone();
    (l, r, list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_platform_gains() {
        let sp = streaming(0);
        assert_eq!(sp.name, "Spotify");
        assert!((sp.gain(-9.8, -1.0) + 4.2).abs() < 1e-4);
        assert_eq!(
            sp.sentence(-9.8, -1.0, false),
            "Spotify turns this down by 4.2 dB. The extra loudness gains nothing there."
        );
        // Up, as far as the peaks allow.
        assert_eq!(sp.gain(-18.0, -4.0), 3.0);
        assert_eq!(sp.gain(-18.0, -0.5), 0.0);
        assert!(sp.sentence(-18.0, -0.5, false).contains("no room"));
        // Loud: -11 LUFS, up past the peaks through its limiter.
        let loud = streaming(4);
        assert_eq!(loud.name, "Spotify Loud");
        assert_eq!(loud.gain(-14.0, -0.3), 3.0);
        assert_eq!(loud.preview_gain(-14.0, -0.3), 0.0);
        assert_eq!(loud.preview_gain(-14.0, -3.0), 2.0);
        assert!(loud
            .sentence(-8.0, -1.0, true)
            .contains("gains nothing even in Loud"));
        assert!(loud
            .sentence(-8.0, -1.0, true)
            .starts_with("Spotify Loud turns the album down by 3.0 dB"));
        // Down only.
        for k in [2, 3, 5] {
            assert_eq!(streaming(k).gain(-18.0, -6.0), 0.0);
            assert_eq!(streaming(k).gain(-10.0, -1.0), -4.0);
        }
        assert_eq!(streaming(6).gain(-10.0, -1.0), -5.0);
        assert_eq!(streaming(1).gain(-10.0, -1.0), -6.0);
        // SoundCloud does nothing.
        assert_eq!(streaming(7).gain(-6.0, 0.0), 0.0);
        assert!(streaming(7)
            .sentence(-6.0, 0.0, false)
            .contains("no normalisation"));
        // Silence, and the names follow the parameter.
        assert_eq!(sp.gain(f32::NEG_INFINITY, -100.0), 0.0);
        for (k, p) in STREAMING.iter().enumerate() {
            assert_eq!(crate::params::PLATFORMS[k], p.name);
        }
        // The album's loudness: two equal halves 6 dB apart.
        let a = album_loudness(&[(-10.0, 100.0), (-16.0, 100.0)]);
        assert!((a - (10.0 * ((0.1f32 + 10f32.powf(-1.6)) / 2.0).log10())).abs() < 1e-3);
        assert!((album_loudness(&[(-12.0, 30.0), (-12.0, 300.0)]) + 12.0).abs() < 1e-4);
        assert_eq!(album_loudness(&[]), f32::NEG_INFINITY);
        assert!((album_loudness(&[(-12.0, 30.0), (f32::NEG_INFINITY, 300.0)]) + 12.0).abs() < 1e-4);
    }

    #[test]
    fn ceilings_and_platforms() {
        assert_eq!(digital_ceiling(0.0, -14.0), -1.0);
        assert_eq!(digital_ceiling(0.0, -8.0), -2.0);
        assert_eq!(digital_ceiling(0.0, -11.0), -2.0);
        assert_eq!(digital_ceiling(-1.5, -8.0), -1.5);
        assert_eq!(platform_gain(-9.0, -1.0, -14.0, true), -5.0);
        // Quiet: Spotify turns up only to the peak room.
        assert_eq!(platform_gain(-18.0, -4.0, -14.0, true), 3.0);
        assert_eq!(platform_gain(-18.0, -4.0, -14.0, false), 0.0);
    }

    #[test]
    fn vinyl_and_tape_times() {
        assert_eq!(vinyl_side_limits(12, 33).0, 18.0 * 60.0);
        assert!(vinyl_side_limits(7, 45).1 < vinyl_side_limits(10, 45).1);
        assert_eq!(tape_side_seconds("C60"), 1800.0);
        assert_eq!(tape_side_seconds("C90"), 2700.0);
        assert_eq!(tape_side_seconds("C46"), 1380.0);
    }

    #[test]
    fn sides_split_evenly_in_order() {
        let len = [300.0, 420.0, 360.0, 240.0, 480.0, 300.0];
        let s = split_sides(&len, &[], 2, 20.0 * 60.0);
        assert_eq!(s, vec!["A", "A", "A", "B", "B", "B"]);
        // Too long for two sides: three.
        let long = [600.0; 6];
        let s = split_sides(&long, &[], 2, 20.0 * 60.0);
        assert_eq!(s, vec!["A", "A", "B", "B", "C", "C"]);
        // Explicit sides win; blanks follow the one before.
        let ex = vec!["".into(), "".into(), "B".into(), "".into()];
        let s = split_sides(&[1.0; 4], &ex, 2, 100.0);
        assert_eq!(s, vec!["A", "A", "B", "B"]);
    }

    #[test]
    fn vinyl_rules_fire() {
        let mut a = Analysis {
            low_correlation: 0.2,
            low_side_db: -6.0,
            hf_db: -12.0,
            sibilance_db: 14.0,
            worst_correlation: -0.5,
            true_peak: -1.0,
            ..Default::default()
        };
        let c = vinyl_checks("A", 25.0 * 60.0, vinyl_side_limits(12, 33), &a, &[]);
        let codes: Vec<&str> = c
            .iter()
            .filter(|c| c.level >= crate::checks::Level::Warn)
            .map(|c| c.code)
            .collect();
        for want in [
            "vinyl.side_length",
            "vinyl.low_mono",
            "vinyl.phase",
            "vinyl.hf",
            "vinyl.sibilance",
        ] {
            assert!(codes.contains(&want), "{want} in {codes:?}");
        }
        a.hf_db = -15.0;
        let t = [("Bright".to_string(), 15.0 * 60.0, &a)];
        let c = vinyl_checks("B", 18.0 * 60.0, vinyl_side_limits(12, 33), &a, &t);
        assert!(c.iter().any(|c| c.code == "vinyl.inner_groove"));
    }

    #[test]
    fn tones_have_the_right_levels() {
        let (l, _, list) = reference_tones(48000, -18.0);
        assert_eq!(list.len(), 4);
        let s = 48000 * 5;
        let rms = (l[s..s + 48000].iter().map(|v| v * v).sum::<f32>() / 48000.0).sqrt();
        assert!((20.0 * rms.log10() + 18.0).abs() < 0.05);
    }
}
