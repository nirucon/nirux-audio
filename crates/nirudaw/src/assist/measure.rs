//! ASSIST measurements (1.6.0): what `measure`, `render_preview` and
//! `compare_versions` return. Numbers only: loudness, peaks, crest, width,
//! an eight-band spectrum, and masking between tracks. The analysis is
//! NIRUMASTERLAB's (`nirumasterlab_core::analysis`), so the numbers match
//! what the mastering lab shows; mastering targets come from its delivery
//! rules (`nirumasterlab_core::deliver`).
use crate::model::{Project, TrackKind};
use crate::tempo::TempoMap;
use nirumasterlab_core::analysis::{analyze, Analysis};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The eight bands (low Hz, high Hz, name).
pub const BANDS: [(f32, f32, &str); 8] = [
    (20.0, 60.0, "sub"),
    (60.0, 150.0, "bass"),
    (150.0, 400.0, "low_mid"),
    (400.0, 1000.0, "mid"),
    (1000.0, 2500.0, "upper_mid"),
    (2500.0, 6000.0, "presence"),
    (6000.0, 12000.0, "brilliance"),
    (12000.0, 20000.0, "air"),
];

/// The floor every level is clamped to (dB).
pub const FLOOR: f32 = -120.0;

/// The most that one measurement renders (seconds of the song): longer
/// ranges are measured over their loudest part of this length.
pub const MAX_SECS: f64 = 240.0;

/// One signal's numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub seconds: f64,
    /// Integrated loudness (LUFS).
    pub lufs: f32,
    /// 4x true peak (dBTP).
    pub true_peak: f32,
    /// Sample peak to RMS (dB).
    pub crest: f32,
    /// Loudness range (LU).
    pub lra: f32,
    /// Stereo correlation (1 mono, 0 wide, below 0 out of phase).
    pub correlation: f32,
    /// Side against mid below 150 Hz (dB).
    pub low_side_db: f32,
    /// The 5 to 9 kHz peaks over their average (dB).
    pub sibilance_db: f32,
    /// The eight bands' mean square (dB, a full scale sine reads 0).
    pub bands: Vec<f32>,
}

fn clamp(x: f32) -> f32 {
    if x.is_finite() {
        x.max(FLOOR)
    } else {
        FLOOR
    }
}

/// Round for the wire (one decimal; the numbers are for reading).
fn r1(x: f32) -> f32 {
    (clamp(x) * 10.0).round() / 10.0
}

/// The eight bands from NIRUMASTERLAB's 1/3 octave spectrum (power sums).
pub fn bands_of(spectrum: &[(f32, f32)]) -> Vec<f32> {
    BANDS
        .iter()
        .map(|(lo, hi, _)| {
            let p: f64 = spectrum
                .iter()
                .filter(|(f, _)| *f >= *lo && *f < *hi)
                .map(|(_, db)| 10f64.powf(*db as f64 / 10.0))
                .sum();
            if p <= 0.0 {
                FLOOR
            } else {
                r1((10.0 * p.log10()) as f32)
            }
        })
        .collect()
}

impl Stats {
    pub fn from_analysis(a: &Analysis) -> Stats {
        Stats {
            seconds: (a.seconds * 10.0).round() / 10.0,
            lufs: r1(a.integrated),
            true_peak: r1(a.true_peak),
            crest: r1(a.crest),
            lra: r1(a.lra),
            correlation: (a.correlation.clamp(-1.0, 1.0) * 100.0).round() / 100.0,
            low_side_db: r1(a.low_side_db),
            sibilance_db: r1(a.sibilance_db),
            bands: bands_of(&a.spectrum),
        }
    }

    /// Whether it is (digital) silence.
    pub fn silent(&self) -> bool {
        self.lufs <= -70.0 && self.true_peak <= -90.0
    }
}

/// Masking between two tracks: how alike their levels are in the band
/// where both matter most (0: no masking, 12: equally loud there).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub a: u32,
    pub b: u32,
    pub band: String,
    pub db: f32,
}

/// A band matters to a track when it is within this of its loudest band.
const RELEVANT_DB: f32 = 18.0;
/// Levels this far apart (and more) do not mask.
const MASK_RANGE_DB: f32 = 12.0;

/// The masking of `a` and `b` and its band (None: no band both use).
pub fn masking(a: &Stats, b: &Stats) -> Option<(f32, usize)> {
    let top = |s: &Stats| s.bands.iter().copied().fold(FLOOR, f32::max);
    let (ta, tb) = (top(a), top(b));
    let mut best: Option<(f32, usize)> = None;
    for i in 0..BANDS.len().min(a.bands.len()).min(b.bands.len()) {
        let (la, lb) = (a.bands[i], b.bands[i]);
        if la < ta - RELEVANT_DB || lb < tb - RELEVANT_DB || la <= -80.0 || lb <= -80.0 {
            continue;
        }
        let m = (MASK_RANGE_DB - (la - lb).abs()).clamp(0.0, MASK_RANGE_DB);
        if best.is_none_or(|(x, _)| m > x) {
            best = Some((m, i));
        }
    }
    best.map(|(m, i)| ((m * 10.0).round() / 10.0, i))
}

/// One track's numbers in a measurement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackStats {
    pub track: u32,
    pub stats: Stats,
}

/// A mastering check against a target (NIRUMASTERLAB's rules).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MasterCheck {
    pub target: String,
    pub lufs_target: Option<f32>,
    pub ceiling: f32,
    /// PASS, INFO, WARN or FAIL lines.
    pub checks: Vec<String>,
    /// What the platform does to it ("Spotify turns this down by 4.2 dB").
    pub platform: Option<String>,
}

/// What `measure` returns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    pub from_beat: f64,
    pub to_beat: f64,
    pub mix: Stats,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TrackStats>,
    /// Track pairs that mask each other by 3 dB or more, worst first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masking: Vec<Mask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<MasterCheck>,
}

/// A mastering target ASSIST knows: the streaming platforms, CD and vinyl.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    pub lufs: Option<f32>,
    pub ceiling: f32,
}

/// Every target, NIRUMASTERLAB's platforms first.
pub fn targets() -> Vec<Target> {
    use nirumasterlab_core::deliver::{digital_ceiling, STREAMING};
    let mut v: Vec<Target> = STREAMING
        .iter()
        .map(|p| Target {
            name: p.name.to_string(),
            lufs: p.lufs,
            ceiling: digital_ceiling(0.0, p.lufs.unwrap_or(-14.0)),
        })
        .collect();
    v.push(Target {
        name: "CD".into(),
        lufs: None,
        ceiling: -0.3,
    });
    v.push(Target {
        name: "Vinyl".into(),
        lufs: None,
        ceiling: -1.0,
    });
    v
}

/// The target called `name` (case-insensitive).
pub fn target(name: &str) -> Option<Target> {
    targets()
        .into_iter()
        .find(|t| t.name.eq_ignore_ascii_case(name.trim()))
}

/// Check a mix against a target.
pub fn master_check(a: &Analysis, t: &Target) -> MasterCheck {
    use nirumasterlab_core::deliver::{level_checks, STREAMING};
    let mut checks: Vec<String> = level_checks("The mix", a, t.ceiling, t.lufs)
        .into_iter()
        .map(|c| format!("{}: {}", c.level.word(), c.message))
        .collect();
    if t.name == "Vinyl" {
        if a.low_side_db > -20.0 {
            checks.push(format!(
                "WARN: the low end is wide ({:.1} dB side below 150 Hz): keep the bass mono for the cut",
                a.low_side_db
            ));
        }
        if a.sibilance_db > 10.0 {
            checks.push(format!(
                "WARN: sharp sibilance ({:.1} dB): it distorts on vinyl",
                a.sibilance_db
            ));
        }
    }
    let platform = STREAMING
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(&t.name))
        .map(|p| p.sentence(a.integrated, a.true_peak, false));
    MasterCheck {
        target: t.name.clone(),
        lufs_target: t.lufs,
        ceiling: t.ceiling,
        checks,
        platform,
    }
}

/// The analysis of a stereo signal (NIRUMASTERLAB's).
pub fn analysis(l: &[f32], r: &[f32], rate: u32) -> Analysis {
    analyze(l, r, rate.max(1))
}

pub fn stats(l: &[f32], r: &[f32], rate: u32) -> Stats {
    Stats::from_analysis(&analysis(l, r, rate))
}

/// The range a measurement covers: `from..to` in beats (None: the song),
/// at most `MAX_SECS` long (from its start).
pub fn range(p: &Project, from: Option<f64>, to: Option<f64>) -> (f64, f64) {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let end = p.end_beat(&tm);
    let a = from.unwrap_or(0.0).clamp(0.0, end.max(0.0));
    let b = to.unwrap_or(end).clamp(a, end.max(a));
    let sa = tm.beat_to_sample(a);
    let max_b = tm.sample_to_beat(sa + MAX_SECS * p.sample_rate as f64);
    (a, b.min(max_b))
}

/// Measure the mix of `p` (and the stems of `tracks`, with their
/// masking) from beat `a` to `b`; `target` adds a mastering check.
pub fn measure(
    p: &Project,
    dir: &Path,
    tracks: &[u32],
    a: f64,
    b: f64,
    target: Option<&Target>,
) -> Result<Measurement, String> {
    for id in tracks {
        if p.track(*id).is_none() {
            return Err(format!("no track {id}"));
        }
    }
    let (l, r) = crate::export::render_range(p, dir, None, a, b);
    let an = analysis(&l, &r, p.sample_rate);
    let mut m = Measurement {
        from_beat: a,
        to_beat: b,
        mix: Stats::from_analysis(&an),
        master: target.map(|t| master_check(&an, t)),
        ..Measurement::default()
    };
    drop((l, r));
    for id in tracks {
        let (l, r) = crate::export::render_range(p, dir, Some(*id), a, b);
        m.tracks.push(TrackStats {
            track: *id,
            stats: stats(&l, &r, p.sample_rate),
        });
    }
    for (i, x) in m.tracks.iter().enumerate() {
        for y in &m.tracks[i + 1..] {
            // A bus and what feeds it are the same sound.
            let bus = |t: u32| p.track(t).is_some_and(|t| t.kind == TrackKind::Bus);
            if bus(x.track) || bus(y.track) {
                continue;
            }
            if let Some((db, band)) = masking(&x.stats, &y.stats) {
                if db >= 3.0 {
                    m.masking.push(Mask {
                        a: x.track,
                        b: y.track,
                        band: BANDS[band].2.into(),
                        db,
                    });
                }
            }
        }
    }
    m.masking.sort_by(|x, y| y.db.total_cmp(&x.db));
    m.masking.truncate(20);
    Ok(m)
}

/// The difference of two measurements, `b` minus `a`, for the card and
/// compare_versions: loudness, peak, crest, width, the bands, and the
/// masking of the pairs both measured.
pub fn diff(a: &Measurement, b: &Measurement) -> serde_json::Value {
    use serde_json::json;
    let d = |x: f32, y: f32| ((y - x) * 10.0).round() / 10.0;
    let bands: Vec<f32> = a
        .mix
        .bands
        .iter()
        .zip(&b.mix.bands)
        .map(|(x, y)| d(*x, *y))
        .collect();
    let masks: Vec<serde_json::Value> = a
        .masking
        .iter()
        .map(|m| {
            let after = b
                .masking
                .iter()
                .find(|n| (n.a, n.b) == (m.a, m.b))
                .map(|n| n.db)
                .unwrap_or(0.0);
            json!({"a": m.a, "b": m.b, "band": m.band, "before": m.db, "after": after})
        })
        .collect();
    json!({
        "lufs": d(a.mix.lufs, b.mix.lufs),
        "true_peak": d(a.mix.true_peak, b.mix.true_peak),
        "crest": d(a.mix.crest, b.mix.crest),
        "lra": d(a.mix.lra, b.mix.lra),
        "correlation": ((b.mix.correlation - a.mix.correlation) * 100.0).round() / 100.0,
        "bands": bands,
        "masking": masks,
    })
}
