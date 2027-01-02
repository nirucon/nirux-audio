//! TO NIRUEQ: the bands (after AMOUNT) as a NIRUEQ user preset, in
//! NIRUEQ's own layout: the low cut, the low boost or atten, two middle
//! bells, the high shelf or bell and the high cut. Bands that find no
//! free place there (a third bell, two shelves) are left out and
//! counted; NIRUEQ's low section is a Pultec style shelf, so a low shelf
//! comes out close, not the same.
use crate::eq::{effective, BandSet};
use crate::params::*;
use crate::targets::{role_at, STYLE_NAMES};
use niruaudio::shared::Shared;
use std::path::PathBuf;

const LOW_HZ: [f32; 6] = [20.0, 30.0, 60.0, 100.0, 150.0, 220.0];
const LOW_NAMES: [&str; 6] = ["20 Hz", "30 Hz", "60 Hz", "100 Hz", "150 Hz", "220 Hz"];
const HIGH_HZ: [f32; 6] = [3000.0, 5000.0, 8000.0, 10000.0, 12000.0, 16000.0];
const HIGH_NAMES: [&str; 6] = ["3 kHz", "5 kHz", "8 kHz", "10 kHz", "12 kHz", "16 kHz"];

fn nearest(table: &[f32], f: f32) -> usize {
    (0..table.len())
        .min_by(|a, b| {
            let da = (table[*a] / f).log2().abs();
            let db = (table[*b] / f).log2().abs();
            da.total_cmp(&db)
        })
        .unwrap_or(0)
}

/// The NIRUEQ parameter lines for `values`, and how many bands did not fit.
pub fn nirueq_params(values: &[f32]) -> (Vec<(String, String)>, usize) {
    let amount = values[AMOUNT] * 0.01;
    let mut bands: Vec<BandSet> = (0..BANDS)
        .filter_map(|b| effective(values, b, amount))
        .collect();
    // The strongest bells choose first.
    bands.sort_by(|a, b| b.gain.abs().total_cmp(&a.gain.abs()));
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |k: &str, v: String| out.push((k.to_string(), v));
    let (mut lc, mut hc, mut low, mut lm, mut hm, mut high) =
        (false, false, false, false, false, false);
    let mut skipped = 0;
    for s in bands {
        match s.kind {
            T_HP12 | T_HP24 if !lc => {
                lc = true;
                put(
                    "lowcut_slope",
                    if s.kind == T_HP24 {
                        "\"24 dB/oct\""
                    } else {
                        "\"12 dB/oct\""
                    }
                    .into(),
                );
                put("lowcut_freq", format!("{:.1}", s.freq.clamp(10.0, 1000.0)));
            }
            T_LP12 | T_LP24 if !hc => {
                hc = true;
                put(
                    "highcut_slope",
                    if s.kind == T_LP24 {
                        "\"24 dB/oct\""
                    } else {
                        "\"12 dB/oct\""
                    }
                    .into(),
                );
                put(
                    "highcut_freq",
                    format!("{:.0}", s.freq.clamp(1000.0, 22000.0)),
                );
            }
            T_LOW_SHELF if !low => {
                low = true;
                put(
                    "low_freq",
                    format!("\"{}\"", LOW_NAMES[nearest(&LOW_HZ, s.freq)]),
                );
                if s.gain >= 0.0 {
                    put("low_boost", format!("{:.2}", (s.gain / 1.5).min(10.0)));
                } else {
                    put("low_atten", format!("{:.2}", (-s.gain).min(10.0)));
                }
            }
            T_HIGH_SHELF if !high => {
                high = true;
                put("high_shape", "\"Shelf\"".into());
                put(
                    "high_freq",
                    format!("\"{}\"", HIGH_NAMES[nearest(&HIGH_HZ, s.freq)]),
                );
                put("high_gain", format!("{:.1}", s.gain));
            }
            T_BELL if !lm && (40.0..=3000.0).contains(&s.freq) => {
                lm = true;
                put("lm_freq", format!("{:.0}", s.freq));
                put("lm_gain", format!("{:.1}", s.gain));
                put("lm_q", format!("{:.2}", s.q.clamp(0.3, 8.0)));
            }
            T_BELL if !hm && (300.0..=16000.0).contains(&s.freq) => {
                hm = true;
                put("hm_freq", format!("{:.0}", s.freq));
                put("hm_gain", format!("{:.1}", s.gain));
                put("hm_q", format!("{:.2}", s.q.clamp(0.3, 8.0)));
            }
            T_BELL if !high && s.freq >= 2500.0 => {
                high = true;
                put("high_shape", "\"Bell\"".into());
                put(
                    "high_freq",
                    format!("\"{}\"", HIGH_NAMES[nearest(&HIGH_HZ, s.freq)]),
                );
                put("high_gain", format!("{:.1}", s.gain));
            }
            _ => skipped += 1,
        }
    }
    let _ = (lc, hc);
    (out, skipped)
}

/// The preset text.
pub fn preset_text(s: &Shared, name: &str) -> (String, usize) {
    let v = s.snapshot();
    let (lines, skipped) = nirueq_params(&v);
    let role = role_at(v[ROLE].round().max(0.0) as usize).label;
    let style = STYLE_NAMES[(v[STYLE].round().max(0.0) as usize).min(STYLE_NAMES.len() - 1)];
    let mut t = format!(
        "name = \"{}\"\ncategory = \"NIRUSMARTEQ\"\n# From NIRUSMARTEQ ({role}, {style}).\n",
        name.replace('"', "'")
    );
    for b in 0..BANDS {
        let why = s.string(S_REASON0 + b);
        if !why.is_empty() && v[band(b, B_TYPE)].round() as usize != T_OFF {
            t.push_str(&format!("# {why}\n"));
        }
    }
    t.push_str("\n[params]\n");
    for (k, val) in lines {
        t.push_str(&format!("{k} = {val}\n"));
    }
    (t, skipped)
}

/// Save it among NIRUEQ's user presets.
pub fn save(s: &Shared, name: &str) -> std::io::Result<(PathBuf, usize)> {
    let dir = niruaudio::preset::user_dir("nirueq")
        .ok_or_else(|| std::io::Error::other("no home folder"))?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.toml", niruaudio::preset::file_stem(name)));
    let (t, skipped) = preset_text(s, name);
    std::fs::write(&path, t)?;
    Ok((path, skipped))
}
