//! Own styles: target curves learned from channels you like ("TFO").
//!
//! SAVE STYLE stores the learned spectrum of the channel (smoothed to a
//! third of an octave, ringing clipped, lined up at 0 dB over the role's
//! focus) as the style's curve for the channel's role, in
//! `$XDG_CONFIG_HOME/nirux-audio/nirusmarteq/styles/NAME.toml` (one file
//! per style, a role per line; saving another role into the same name
//! adds it). Roles the style has not learned use its base style (the
//! built-in style the channel had when the style was first saved).
use crate::analysis::{band_freq, NB};
use crate::params::*;
use crate::propose::{align, Target};
use crate::targets::{self, builtin_curve, hp_hz, role_at, ROLE_IDS, STYLE_IDS, STYLE_OWN};
use niruaudio::shared::Shared;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Values per curve in a file: every 4th analysis band (1/6 octave).
pub const STEP: usize = 4;
pub const POINTS: usize = NB.div_ceil(STEP);

#[derive(Clone, Debug, PartialEq)]
pub struct OwnStyle {
    pub name: String,
    /// The built-in style for the roles not learned.
    pub base: usize,
    pub roles: Vec<(usize, Vec<f32>)>,
}

static ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Tests: keep own styles under `root` for the whole process.
#[doc(hidden)]
pub fn set_root(root: Option<PathBuf>) {
    *ROOT.lock().unwrap_or_else(|e| e.into_inner()) = root;
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The folder of own styles.
pub fn dir() -> Option<PathBuf> {
    if let Some(r) = &*ROOT.lock().unwrap_or_else(|e| e.into_inner()) {
        return Some(r.clone());
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nirux-audio/nirusmarteq/styles"))
}

/// A style name as a file name.
pub fn file_of(name: &str) -> Option<PathBuf> {
    // Lower case: "TFO" and "tfo" are one style on every file system.
    let stem = niruaudio::preset::file_stem(name.trim()).to_lowercase();
    Some(dir()?.join(format!("{stem}.toml")))
}

/// The names of the own styles, sorted.
pub fn list() -> Vec<String> {
    let Some(d) = dir() else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(d) else {
        return Vec::new();
    };
    let mut v: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension()? == "toml").then(|| parse(&std::fs::read_to_string(&p).ok()?))?
        })
        .map(|s| s.name)
        .collect();
    v.sort_by_key(|a| a.to_lowercase());
    v.dedup();
    v
}

pub fn to_text(s: &OwnStyle) -> String {
    let mut t = String::from(
        "# NIRUSMARTEQ own style: target curves learned from channels you liked.\n\
         # A role's curve is its energy per 1/24 octave band in dB, every 1/6\n\
         # octave from 20 Hz (0 dB is the role's average).\n",
    );
    t.push_str(&format!("name = \"{}\"\n", s.name.replace('"', "'")));
    t.push_str(&format!(
        "base = \"{}\"\n\n[roles]\n",
        STYLE_IDS[s.base.min(STYLE_IDS.len() - 1)]
    ));
    for (r, c) in &s.roles {
        let nums: Vec<String> = c.iter().map(|v| format!("{v:.1}")).collect();
        t.push_str(&format!("{} = \"{}\"\n", ROLE_IDS[*r], nums.join(" ")));
    }
    t
}

pub fn parse(text: &str) -> Option<OwnStyle> {
    let mut s = OwnStyle {
        name: String::new(),
        base: 0,
        roles: Vec::new(),
    };
    let mut in_roles = false;
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if l.starts_with('[') {
            in_roles = l == "[roles]";
            continue;
        }
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim().trim_matches('"'));
        if in_roles {
            if let Some(r) = targets::role_index(k) {
                let c: Vec<f32> = v
                    .split_whitespace()
                    .filter_map(|x| x.parse().ok())
                    .collect();
                if c.len() == POINTS && c.iter().all(|x| x.is_finite()) {
                    s.roles.retain(|(rr, _)| *rr != r);
                    s.roles.push((r, c));
                }
            }
        } else if k == "name" {
            s.name = v.to_string();
        } else if k == "base" {
            s.base = targets::style_index(v)
                .filter(|i| *i != STYLE_OWN)
                .unwrap_or(0);
        }
    }
    (!s.name.is_empty()).then_some(s)
}

type Cached = (Instant, Option<OwnStyle>);
static CACHE: Mutex<Vec<(String, Cached)>> = Mutex::new(Vec::new());

/// An own style by name (read again at most every 2 seconds).
pub fn load(name: &str) -> Option<OwnStyle> {
    let key = name.trim().to_lowercase();
    if key.is_empty() {
        return None;
    }
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, (t, s))) = c.iter().find(|(k, _)| *k == key) {
        if t.elapsed() < Duration::from_secs(2) {
            return s.clone();
        }
    }
    let s = file_of(name)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| parse(&t));
    c.retain(|(k, _)| *k != key);
    c.push((key, (Instant::now(), s.clone())));
    s
}

/// The curve to store for `role` from a learned spectrum.
pub fn curve_of(role: usize, spectrum: &[f32; NB], sr: f32) -> Vec<f32> {
    // Lined up with a flat target: the offset is the median level.
    let flat = Target::from_grid(role, &[0.0; NB], role_at(role).hp_hz);
    let (off, s3) = align(spectrum, &flat, sr);
    (0..POINTS)
        .map(|i| {
            let v = s3[(i * STEP).min(NB - 1)];
            ((v - off).max(-60.0) * 10.0).round() / 10.0
        })
        .collect()
}

/// A stored curve on the analysis grid.
fn grid_of(c: &[f32]) -> [f32; NB] {
    let mut g = [0.0; NB];
    for (k, v) in g.iter_mut().enumerate() {
        let x = k as f32 / STEP as f32;
        let i = (x.floor() as usize).min(c.len() - 1);
        let j = (i + 1).min(c.len() - 1);
        let t = x - i as f32;
        *v = c[i] + (c[j] - c[i]) * t;
    }
    g
}

/// Save `role`'s curve into own style `name` (made with `base` if new).
pub fn save_role(
    name: &str,
    base: usize,
    role: usize,
    spectrum: &[f32; NB],
    sr: f32,
) -> std::io::Result<PathBuf> {
    let path = file_of(name).ok_or_else(|| std::io::Error::other("no home folder"))?;
    let mut s = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| parse(&t))
        .unwrap_or(OwnStyle {
            name: name.trim().to_string(),
            base: if base == STYLE_OWN { 0 } else { base },
            roles: Vec::new(),
        });
    s.roles.retain(|(r, _)| *r != role);
    s.roles.push((role, curve_of(role, spectrum, sr)));
    s.roles.sort_by_key(|(r, _)| *r);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, to_text(&s))?;
    std::fs::rename(&tmp, &path)?;
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    Ok(path)
}

/// Why the target is not the style's own curve for the role.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    None,
    /// The own style is not on this computer: NEUTRAL.
    Missing(String),
    /// The own style has not learned this role: its base style.
    Base(String, usize),
}

/// The target of `role` in `style` (own styles by `own` name).
pub fn target(role: usize, style: usize, own: &str) -> (Target, Note) {
    if style != STYLE_OWN {
        let s = style.min(STYLE_OWN - 1);
        return (
            Target::new(role, &builtin_curve(role, s), hp_hz(role, s)),
            Note::None,
        );
    }
    match load(own) {
        None => (
            Target::new(role, &builtin_curve(role, 0), hp_hz(role, 0)),
            Note::Missing(own.trim().to_string()),
        ),
        Some(o) => {
            let hp = hp_hz(role, o.base);
            match o.roles.iter().find(|(r, _)| *r == role) {
                Some((_, c)) => (Target::from_grid(role, &grid_of(c), hp), Note::None),
                None => (
                    Target::new(role, &builtin_curve(role, o.base), hp),
                    Note::Base(o.name.clone(), o.base),
                ),
            }
        }
    }
}

/// The learn thread: a name typed in SAVE STYLE is saved for the
/// channel's role. What is saved is what the channel sounds like now: the
/// learned input with the EQ as it is set (so a style learned from a
/// channel you EQ'd to taste proposes that taste elsewhere). The channel
/// itself keeps its style; OWN then offers the new name.
pub fn take_save_request(s: &Shared) {
    let name = s.string(S_NEW_STYLE);
    if name.trim().is_empty() {
        return;
    }
    s.set_string(S_NEW_STYLE, "");
    let Some(l) = crate::learn::read(s) else {
        return;
    };
    if l.state == crate::learn::State::Empty {
        return;
    }
    let sr = s.sample_rate.get().max(8000.0);
    let v = s.snapshot();
    let role = v[ROLE].round().max(0.0) as usize;
    let style = v[STYLE].round().max(0.0) as usize;
    let base = if style == STYLE_OWN {
        load(&s.string(S_OWN_STYLE)).map(|o| o.base).unwrap_or(0)
    } else {
        style
    };
    let sp = heard_spectrum(&l.spectrum, &v, sr);
    if save_role(name.trim(), base, role, &sp, sr).is_ok() {
        s.set_string(S_OWN_STYLE, name.trim());
    }
}

/// The learned input spectrum through the EQ as `values` set it.
pub fn heard_spectrum(spectrum: &[f32; NB], values: &[f32], sr: f32) -> [f32; NB] {
    let mut sp = *spectrum;
    if values[BYPASS] >= 0.5 {
        return sp;
    }
    let amount = values[AMOUNT] * 0.01;
    let bands: Vec<_> = (0..BANDS)
        .map(|b| crate::eq::effective(values, b, amount))
        .collect();
    let d = crate::eq::Designed::new(&bands, sr);
    for (k, v) in sp.iter_mut().enumerate() {
        let f = band_freq(k);
        if *v > crate::analysis::FLOOR && f < sr * 0.49 {
            *v += (10.0 * d.mag2(sr, f).max(1e-12).log10()) as f32;
        }
    }
    sp
}
