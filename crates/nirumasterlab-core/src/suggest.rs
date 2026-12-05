//! A starting point from the mixes: measure each mix (tonal balance,
//! loudness range, width, the low end, how limited it already is), find
//! the closest style, and set that style's preset with the macros moved
//! to bring the mix toward the style, with the reasons in plain words
//! ("more low end than typical doom; Weight lowered").
//!
//! ## The features
//!
//! The tonal features are the mix's long-term spectrum (normalised to
//! 500 Hz to 2 kHz, as `tonal`) against the modern master curve
//! (`tonal::base_db`, normalised the same way): `low_db` is the mean
//! difference from 40 to 125 Hz, `high_db` from 4 to 12.5 kHz, `mud_db`
//! how far 200 to 400 Hz stands out of its neighbours (100 to 160 Hz and
//! 500 to 800 Hz). With them: the loudness range, the stereo
//! correlation, the side level below 150 Hz and the PLR. The album's
//! features are the tracks' weighted by length.
//!
//! ## The styles
//!
//! Each style (`easy::STYLES`) has a hand-voiced prior of what its mixes
//! look like: its low end and top against the master curve, its loudness
//! range and its width. They encode the presets' intent (NOTES.md), not
//! measured records, so the suggestion is a starting point that the
//! album's genre overrides when it names a style. The distance is a sum
//! of squares in units of 2.5 dB (tone), 3 LU (range) and 0.2
//! (correlation).
//!
//! ## The moves
//!
//! Each move goes part of the way (60 %) past a dead band, within limits,
//! so a suggestion never swings a preset around: Weight and Air by the low
//! end and the top (100 % of Weight or Air is 3.5 dB of shelf), Width by
//! the correlation, Mono below when the low end is wide, Glue for a mix
//! much more dynamic than its style, Clarity for mud, less Glue for a mix
//! that is already limited.
use crate::analysis::Analysis;
use crate::easy::{Style, Target, STYLES};
use crate::params::*;

/// What the suggestion knows about a mix (or an album of them).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Features {
    pub low_db: f32,
    pub high_db: f32,
    pub mud_db: f32,
    pub lra: f32,
    pub correlation: f32,
    pub low_side_db: f32,
    pub plr: f32,
    pub integrated: f32,
    pub seconds: f64,
}

/// The normalised curve of a spectrum (power mean of 500 Hz to 2 kHz at 0).
fn normalised(v: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mids: Vec<f64> = v
        .iter()
        .filter(|(f, d)| *f >= 500.0 && *f <= 2000.0 && *d > -140.0)
        .map(|p| 10f64.powf(p.1 as f64 / 10.0))
        .collect();
    if mids.is_empty() {
        return Vec::new();
    }
    let m = (10.0 * (mids.iter().sum::<f64>() / mids.len() as f64).log10()) as f32;
    v.iter().map(|(f, d)| (*f, d - m)).collect()
}

/// The master curve normalised like `normalised`.
fn base_at(f: f32) -> f32 {
    static NORM: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    let m = *NORM.get_or_init(|| {
        let v: Vec<f64> = crate::analysis::THIRD_OCTAVES
            .iter()
            .filter(|f| **f >= 500.0 && **f <= 2000.0)
            .map(|f| 10f64.powf(crate::tonal::base_db(*f) as f64 / 10.0))
            .collect();
        (10.0 * (v.iter().sum::<f64>() / v.len() as f64).log10()) as f32
    });
    crate::tonal::base_db(f) - m
}

fn mean_dev(n: &[(f32, f32)], lo: f32, hi: f32) -> Option<f32> {
    let v: Vec<f32> = n
        .iter()
        .filter(|(f, d)| *f >= lo && *f <= hi && *d > -90.0)
        .map(|(f, d)| d - base_at(*f))
        .collect();
    (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32)
}

/// The features of one mix (from `analysis::analyze`).
pub fn features(a: &Analysis) -> Features {
    let n = normalised(&a.spectrum);
    let low = mean_dev(&n, 40.0, 125.0).unwrap_or(0.0);
    let high = mean_dev(&n, 4000.0, 12500.0).unwrap_or(0.0);
    let mud = match (
        mean_dev(&n, 200.0, 400.0),
        mean_dev(&n, 100.0, 160.0),
        mean_dev(&n, 500.0, 800.0),
    ) {
        (Some(m), Some(a), Some(b)) => m - 0.5 * (a + b),
        _ => 0.0,
    };
    Features {
        low_db: low,
        high_db: high,
        mud_db: mud,
        lra: a.lra,
        correlation: a.correlation,
        low_side_db: a.low_side_db,
        plr: a.plr,
        integrated: a.integrated,
        seconds: a.seconds,
    }
}

/// The album's features: the tracks' weighted by length (silent or
/// empty tracks left out).
pub fn album_features(tracks: &[Features]) -> Option<Features> {
    let v: Vec<&Features> = tracks
        .iter()
        .filter(|f| f.seconds > 0.0 && f.integrated > -70.0)
        .collect();
    let w: f64 = v.iter().map(|f| f.seconds).sum();
    if v.is_empty() || w <= 0.0 {
        return None;
    }
    let m = |g: &dyn Fn(&Features) -> f32| -> f32 {
        (v.iter().map(|f| g(f) as f64 * f.seconds).sum::<f64>() / w) as f32
    };
    let energy = v
        .iter()
        .map(|f| f.seconds * 10f64.powf(f.integrated as f64 / 10.0))
        .sum::<f64>()
        / w;
    Some(Features {
        low_db: m(&|f| f.low_db),
        high_db: m(&|f| f.high_db),
        mud_db: m(&|f| f.mud_db),
        lra: m(&|f| f.lra),
        correlation: m(&|f| f.correlation),
        low_side_db: v.iter().map(|f| f.low_side_db).fold(f32::MIN, f32::max),
        plr: m(&|f| f.plr),
        integrated: (10.0 * energy.log10()) as f32,
        seconds: w,
    })
}

/// How far a mix is from a style's prior.
pub fn distance(f: &Features, s: &Style) -> f32 {
    let p = &s.mix;
    let a = (f.low_db - p.low_db) / 2.5;
    let b = (f.high_db - p.high_db) / 2.5;
    let c = (f.lra - p.lra) / 3.0;
    let d = (f.correlation - p.correlation) / 0.2;
    a * a + b * b + c * c + d * d
}

/// What a general style (rock, pop, jazz...) adds to its distance: it is
/// suggested only when a mix fits it clearly better than every heavy and
/// dark style, so the suggestion for dark material stays as it was
/// before the general styles came (0.15).
pub const GENERAL_MARGIN: f32 = 0.75;

/// The styles from the closest; a genre that names a style puts it first.
pub fn ranked(f: &Features, genre: &str) -> Vec<(usize, f32)> {
    let mut v: Vec<(usize, f32)> = STYLES
        .iter()
        .enumerate()
        // The transparent master is a choice, not a style a mix sounds like.
        .filter(|(_, s)| s.category != "Start")
        .map(|(i, s)| {
            let bias = if s.group == crate::easy::GENERAL {
                GENERAL_MARGIN
            } else {
                0.0
            };
            (i, distance(f, s) + bias)
        })
        .collect();
    if let Some(g) = crate::easy::style_of_genre(genre) {
        for p in v.iter_mut() {
            if p.0 == g {
                p.1 = -1.0;
            }
        }
    }
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

/// A suggested sound: the style, its preset with the moves, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub style: usize,
    pub preset: String,
    pub target: Target,
    /// Every parameter (the preset's, moved).
    pub values: Vec<f32>,
    /// Plain sentences: the style first, then one per move.
    pub reasons: Vec<String>,
    /// Whether the album's genre chose the style.
    pub by_genre: bool,
}

fn character(f: &Features) -> String {
    let mut w: Vec<&str> = Vec::new();
    if f.low_db > 1.0 {
        w.push("a heavy low end");
    } else if f.low_db < -1.0 {
        w.push("a lean low end");
    }
    if f.high_db > 0.8 {
        w.push("a bright top");
    } else if f.high_db < -1.5 {
        w.push("a dark top");
    }
    if f.lra > 8.0 {
        w.push("very dynamic");
    } else if f.lra < 4.0 {
        w.push("dense");
    }
    if f.correlation < 0.45 {
        w.push("wide");
    }
    if w.is_empty() {
        "an even balance".into()
    } else {
        w.join(", ")
    }
}

/// Part of the way past a dead band: 60 % of what is beyond `dead`.
fn partway(d: f32, dead: f32) -> f32 {
    if d.abs() <= dead {
        0.0
    } else {
        0.6 * (d - dead * d.signum())
    }
}

/// The suggestion for `f` in style `style`, from the preset `preset`
/// (its values), at the target word `target`.
pub fn suggest_for(f: &Features, style: usize, preset: &[f32], target: Target) -> Suggestion {
    let s = &STYLES[style];
    let mut v: Vec<f32> = (0..COUNT)
        .map(|i| preset.get(i).copied().unwrap_or(PARAMS[i].default))
        .collect();
    let lname = s.name.to_lowercase();
    let mut reasons = vec![format!("Closest style: {} ({})", s.name, character(f))];
    let set = |v: &mut Vec<f32>, i: usize, x: f32| {
        v[i] = PARAMS[i].sanitize(x);
    };
    // Weight: 3.5 dB of shelf at 100 %.
    let dl = partway(f.low_db - s.mix.low_db, 1.0);
    if dl != 0.0 {
        let mv = (-dl / 3.5 * 100.0).clamp(-35.0, 35.0).round();
        let w = v[WEIGHT];
        set(&mut v, WEIGHT, w + mv);
        reasons.push(if mv < 0.0 {
            format!("More low end than typical {lname}; Weight lowered")
        } else {
            format!("Less low end than typical {lname}; Weight raised")
        });
    }
    let dh = partway(f.high_db - s.mix.high_db, 1.0);
    if dh != 0.0 {
        let mv = (-dh / 3.5 * 100.0).clamp(-35.0, 35.0).round();
        let a = v[AIR];
        set(&mut v, AIR, a + mv);
        reasons.push(if mv < 0.0 {
            format!("Brighter than typical {lname}; Air lowered")
        } else {
            format!("Darker than typical {lname}; Air raised")
        });
    }
    let dc = f.correlation - s.mix.correlation;
    if dc > 0.25 && f.correlation > 0.85 {
        let w = v[WIDTH];
        set(&mut v, WIDTH, w + 15.0);
        reasons.push("A narrow mix; Width raised a little".into());
    } else if dc < -0.3 && f.correlation < 0.3 {
        let w = v[WIDTH];
        set(&mut v, WIDTH, w - 15.0);
        reasons.push("A very wide mix; Width lowered to keep it solid".into());
    }
    if f.low_side_db > -12.0 && v[MONO_BELOW] < 120.0 {
        set(&mut v, MONO_BELOW, 120.0);
        reasons.push("The low end is wide; Mono below set to 120 Hz".into());
    }
    if f.mud_db > 2.0 {
        let c = v[CLARITY];
        set(&mut v, CLARITY, c + 15.0);
        reasons.push(format!(
            "Mud around 250 Hz ({:.1} dB); Clarity raised",
            f.mud_db
        ));
    }
    if f.plr > 0.0 && f.plr < 9.0 {
        let g = v[GLUE];
        set(&mut v, GLUE, g - 10.0);
        reasons.push(format!(
            "The mix is already limited (PLR {:.1} dB); less Glue",
            f.plr
        ));
    } else if f.lra > s.mix.lra + 5.0 && target != Target::Dynamic {
        let g = v[GLUE];
        set(&mut v, GLUE, g + 10.0);
        reasons.push(format!(
            "More dynamic than typical {lname} ({:.0} LU); a little more Glue",
            f.lra
        ));
    }
    set(&mut v, LOUDNESS, s.lufs_of(target));
    reasons.push(format!(
        "{}: {:.1} LUFS for {lname}",
        target.name(),
        s.lufs_of(target)
    ));
    Suggestion {
        style,
        preset: s.preset.to_string(),
        target,
        values: v,
        reasons,
        by_genre: false,
    }
}

/// The suggestion for an album: the closest style (or the genre's), its
/// preset and default target word.
pub fn suggest(f: &Features, genre: &str) -> Suggestion {
    let r = ranked(f, genre);
    let style = r.first().map(|p| p.0).unwrap_or(0);
    let by_genre = r.first().is_some_and(|p| p.1 < 0.0);
    let presets = crate::presets::factory();
    let s = &STYLES[style];
    let values = presets
        .iter()
        .find(|p| p.name == s.preset)
        .map(|p| p.values.clone())
        .unwrap_or_else(defaults);
    let mut out = suggest_for(f, style, &values, s.default);
    if by_genre {
        out.by_genre = true;
        out.reasons[0] = format!("Style from the album's genre: {}", s.name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::easy::style_index;

    fn feat(low: f32, high: f32, lra: f32, corr: f32) -> Features {
        Features {
            low_db: low,
            high_db: high,
            mud_db: 0.0,
            lra,
            correlation: corr,
            low_side_db: -30.0,
            plr: 14.0,
            integrated: -18.0,
            seconds: 200.0,
        }
    }

    fn name(i: usize) -> &'static str {
        STYLES[i].name
    }

    #[test]
    fn the_closest_style_follows_the_mix() {
        assert_eq!(
            name(ranked(&feat(0.0, -3.0, 11.0, 0.35), "")[0].0),
            "Dark Ambient"
        );
        assert_eq!(
            name(ranked(&feat(-2.0, 1.5, 4.0, 0.7), "")[0].0),
            "Black Metal"
        );
        assert_eq!(name(ranked(&feat(2.0, -2.0, 5.0, 0.7), "")[0].0), "Doom");
        // The genre wins.
        let r = ranked(&feat(0.0, -3.0, 11.0, 0.35), "Funeral Doom");
        assert_eq!(name(r[0].0), "Funeral Doom");
        // Transparent is never suggested.
        assert!(ranked(&feat(0.0, 0.0, 6.0, 0.7), "")
            .iter()
            .all(|p| STYLES[p.0].category != "Start"));
    }

    /// The general styles (0.15) are suggested for mixes that sound like
    /// them, and never take a mix that sounds like a heavy or dark style:
    /// around every dark style's typical mix the winner is the one the
    /// ranking without the general styles picks.
    #[test]
    fn general_styles_fit_their_mixes_and_leave_dark_ones_alone() {
        use crate::easy::{GENERAL, HEAVY};
        for (i, s) in STYLES.iter().enumerate() {
            if s.group != GENERAL || s.category == "Start" {
                continue;
            }
            let m = s.mix;
            let r = ranked(&feat(m.low_db, m.high_db, m.lra, m.correlation), "");
            assert_eq!(r[0].0, i, "{}: {}", s.name, name(r[0].0));
        }
        let dark_only = |f: &Features| -> usize {
            STYLES
                .iter()
                .enumerate()
                .filter(|(_, s)| s.group == HEAVY)
                .map(|(i, s)| (i, distance(f, s)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap()
                .0
        };
        let mut tried = 0;
        for s in STYLES.iter().filter(|s| s.group == HEAVY) {
            let m = s.mix;
            for dl in [-1.0, 0.0, 1.0] {
                for dh in [-1.0, 0.0, 1.0] {
                    for dr in [-1.5, 0.0, 1.5] {
                        for dc in [-0.08, 0.0, 0.08] {
                            let f = feat(
                                m.low_db + dl,
                                m.high_db + dh,
                                m.lra + dr,
                                (m.correlation + dc).min(1.0),
                            );
                            let want = dark_only(&f);
                            let got = ranked(&f, "")[0].0;
                            assert_eq!(
                                got,
                                want,
                                "near {}: {} instead of {}",
                                s.name,
                                name(got),
                                name(want)
                            );
                            tried += 1;
                        }
                    }
                }
            }
        }
        assert!(tried > 1000);
        // A bright, dense, centred pop mix and a wide, very dynamic
        // classical one.
        let pop = ranked(&feat(1.8, 3.2, 4.2, 0.82), "");
        assert_eq!(name(pop[0].0), "Pop and Modern");
        let cl = ranked(&feat(-1.2, -1.2, 14.0, 0.58), "");
        assert_eq!(name(cl[0].0), "Jazz and Classical");
        let talk = ranked(&feat(-4.0, -1.5, 6.5, 0.98), "");
        assert_eq!(name(talk[0].0), "Spoken Word and Podcast");
        // The genre still wins.
        assert_eq!(
            name(ranked(&feat(1.8, 3.2, 4.2, 0.82), "Black Metal")[0].0),
            "Black Metal"
        );
    }

    #[test]
    fn moves_bring_the_mix_toward_the_style_with_reasons() {
        let doom = style_index("Doom").unwrap();
        let preset = crate::presets::factory()
            .into_iter()
            .find(|p| p.name == "Doom Weight")
            .unwrap()
            .values;
        // 4 dB more low end than typical doom and a wide low end.
        let mut f = feat(6.0, -2.0, 5.0, 0.7);
        f.low_side_db = -6.0;
        let s = suggest_for(&f, doom, &preset, Target::Balanced);
        assert!(s.values[WEIGHT] < preset[WEIGHT], "{}", s.values[WEIGHT]);
        assert!(preset[WEIGHT] - s.values[WEIGHT] <= 35.0);
        assert!(s
            .reasons
            .iter()
            .any(|r| r == "More low end than typical doom; Weight lowered"));
        assert!(s.values[MONO_BELOW] >= 120.0);
        assert_eq!(s.values[LOUDNESS], -11.0);
        // Darker than the style: Air up.
        let s = suggest_for(&feat(2.0, -6.0, 5.0, 0.7), doom, &preset, Target::Loud);
        assert!(s.values[AIR] > preset[AIR]);
        assert!(s.reasons.iter().any(|r| r.contains("Air raised")));
        assert_eq!(s.values[LOUDNESS], -9.5);
        // On target: only the style and the level.
        let s = suggest_for(&feat(2.0, -2.0, 5.0, 0.7), doom, &preset, Target::Balanced);
        assert_eq!(s.values[WEIGHT], preset[WEIGHT]);
        assert_eq!(s.values[AIR], preset[AIR]);
        assert_eq!(s.reasons.len(), 2, "{:?}", s.reasons);
        // An already limited mix gets less glue.
        let mut f = feat(2.0, -2.0, 3.0, 0.7);
        f.plr = 7.0;
        let s = suggest_for(&f, doom, &preset, Target::Balanced);
        assert!(s.values[GLUE] < preset[GLUE]);
        // Every value stays in range.
        let s = suggest_for(&feat(40.0, -40.0, 40.0, 1.0), doom, &preset, Target::Loud);
        for (i, v) in s.values.iter().enumerate() {
            assert!(
                *v >= PARAMS[i].min && *v <= PARAMS[i].max,
                "{}",
                PARAMS[i].key
            );
        }
    }

    #[test]
    fn features_from_a_generated_mix() {
        let (l, r) = crate::presets::test_mix(48000.0, 6.0);
        let a = crate::analysis::analyze(&l, &r, 48000);
        let f = features(&a);
        assert!(f.low_db.is_finite() && f.high_db.is_finite() && f.mud_db.is_finite());
        assert!((f.integrated - a.integrated).abs() < 1e-6);
        let al = album_features(&[f, f]).unwrap();
        assert!((al.low_db - f.low_db).abs() < 1e-4);
        assert!((al.integrated - f.integrated).abs() < 0.01);
        assert!((al.seconds - 2.0 * f.seconds).abs() < 1e-6);
        assert!(album_features(&[]).is_none());
        let s = suggest(&al, "Doom");
        assert_eq!(STYLES[s.style].name, "Doom");
        assert!(s.by_genre);
        assert_eq!(s.preset, "Doom Weight");
        assert!(s.reasons[0].contains("genre"));
    }
}
