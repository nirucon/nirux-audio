//! Generate in the Edit view: NIRUOMEN's composer (plugins/niruomen,
//! `gen`, the same pure functions the plugin plays) writes a MIDI
//! suggestion over a stretch of a clip, to build on. The settings are
//! few on purpose: a style (melody, chords, bass, or all three with a
//! pedal), the key, a density, a register and a seed. The same settings
//! and seed give the same notes; a new seed, new ones.
use crate::model::Note;
use niruaudio::music::{SCALE_NAMES, SEEDS};
use niruomen::gen::{self, Cfg, Held, Scratch};
use niruomen::params::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Melody,
    Chords,
    Bass,
    All,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Melody, Style::Chords, Style::Bass, Style::All];

    pub fn name(self) -> &'static str {
        match self {
            Style::Melody => "MELODY",
            Style::Chords => "CHORDS",
            Style::Bass => "BASS",
            Style::All => "ALL LANES",
        }
    }

    pub fn step(self, d: i32) -> Style {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0) as i32;
        Self::ALL[(i + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }

    fn lanes(self) -> [bool; LANES] {
        match self {
            Style::Melody => [true, false, false, false],
            Style::Chords => [false, true, false, false],
            Style::Bass => [false, false, true, false],
            Style::All => [true, true, true, true],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub style: Style,
    /// Root 0..11 (0 = C) and a scale (an index into the suite's
    /// `SCALE_NAMES`, NIRUOMEN's scales).
    pub root: u8,
    pub scale: usize,
    /// 0..1: few long notes to many short ones.
    pub density: f32,
    /// The octave the melody sits in (1..6; chords one lower, bass and
    /// pedal two lower).
    pub register: i32,
    pub seed: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            style: Style::Melody,
            root: 9,
            scale: 0,
            density: 0.5,
            register: 4,
            seed: 1,
        }
    }
}

/// NIRUOMEN's index for a scale name of the piano roll (None: no match).
pub fn scale_index(name: &str) -> Option<usize> {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let n = match norm(name).as_str() {
        "minor" | "naturalminor" => "aeolian".to_string(),
        "major" => "ionian".to_string(),
        "diminished" | "diminishedwholehalf" | "diminishedhalfwhole" => "octatonic".to_string(),
        "pentatonicminor" => "minorpentatonic".to_string(),
        x => x.to_string(),
    };
    SCALE_NAMES.iter().position(|s| norm(s) == n)
}

pub fn scale_name(i: usize) -> &'static str {
    SCALE_NAMES[i.min(SCALE_NAMES.len() - 1)]
}

pub const SCALES: usize = SCALE_NAMES.len();

/// The composer's settings for `s` (NIRUOMEN's defaults otherwise).
pub fn values(s: &Settings) -> Vec<f32> {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    v[ROOT] = (s.root % 12) as f32;
    v[SCALE] = s.scale.min(SCALE_NAMES.len() - 1) as f32;
    v[SEED] = (s.seed as usize % SEEDS.len()) as f32;
    v[LOCK] = 0.0;
    v[SILENCE] = 0.0;
    let d = s.density.clamp(0.0, 1.0);
    let reg = s.register.clamp(1, 6);
    let on = s.style.lanes();
    // RATE_BARS: 1/8, 1/4, 1/2, 1, 2, 4, 8, 16 bars.
    let rates = [
        3.0 - (d * 3.0).round(), // melody: a bar to an eighth of one
        4.0 - (d * 2.0).round(), // chords: two bars to half a bar
        3.0 - (d * 2.0).round(), // bass: a bar to a quarter of one
        5.0,                     // pedal: four bars
    ];
    let octs = [reg, reg - 1, reg - 2, reg - 2];
    for l in 0..LANES {
        v[lane(l, L_ON)] = if on[l] { 1.0 } else { 0.0 };
        v[lane(l, L_CHANNEL)] = 0.0;
        v[lane(l, L_RATE)] = rates[l];
        v[lane(l, L_OCTAVE)] = octs[l].clamp(0, 6) as f32;
        if l == MELODY || l == BASS {
            v[lane(l, L_REST)] = (1.0 - d) * 55.0 + 5.0;
        }
    }
    v
}

/// The notes over `from..to` (beats, quarter notes from the song's
/// start; `bar` = a bar in quarter notes), as (start, length, key,
/// velocity), starts relative to `origin` (the clip's start).
pub fn generate(s: &Settings, from: f64, to: f64, bar: f64, origin: f64) -> Vec<Note> {
    let mut out = Vec::new();
    if to <= from || bar <= 0.0 {
        return out;
    }
    let vals = values(s);
    let cfg = Cfg::new(&vals, bar, None, Held::default());
    let mut sc = Scratch::default();
    for l in 0..LANES {
        let ln = cfg.lanes[l];
        if !ln.on || ln.step <= 0.0 {
            continue;
        }
        let mut k = (from / ln.step - 1e-9).ceil();
        loop {
            let t = k * ln.step;
            if t >= to - 1e-9 {
                break;
            }
            k += 1.0;
            let Some(hit) = gen::step(&cfg, l, t, &mut sc) else {
                continue;
            };
            let len = hit.len.min(to - t).max(1.0 / 32.0);
            let vel = (hit.vel * 127.0).round().clamp(1.0, 127.0) as u8;
            for &key in &hit.keys[..hit.n] {
                out.push(Note(t - origin, len, key, vel, 0));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    out.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && a.2 == b.2);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_gives_the_same_notes_a_new_one_others() {
        let s = Settings::default();
        let a = generate(&s, 0.0, 32.0, 4.0, 0.0);
        let b = generate(&s, 0.0, 32.0, 4.0, 0.0);
        assert!(!a.is_empty());
        assert_eq!(a, b);
        let c = generate(
            &Settings {
                seed: 2,
                ..s.clone()
            },
            0.0,
            32.0,
            4.0,
            0.0,
        );
        assert_ne!(a, c);
    }

    #[test]
    fn notes_stay_in_the_range_the_key_and_the_register() {
        let s = Settings {
            root: 2,
            scale: scale_index("Dorian").unwrap(),
            register: 5,
            ..Settings::default()
        };
        let n = generate(&s, 8.0, 24.0, 4.0, 8.0);
        let dorian = [0, 2, 3, 5, 7, 9, 10];
        for x in &n {
            assert!(x.0 >= -1e-9 && x.0 + x.1 <= 16.0 + 1e-9, "{x:?}");
            let pc = (x.2 as i32 - 2).rem_euclid(12);
            assert!(dorian.contains(&pc), "{x:?} not in D dorian");
            assert!((48..=96).contains(&x.2), "{x:?}");
        }
        let lo = generate(
            &Settings {
                register: 2,
                ..s.clone()
            },
            8.0,
            24.0,
            4.0,
            8.0,
        );
        let avg = |v: &[Note]| v.iter().map(|x| x.2 as f32).sum::<f32>() / v.len() as f32;
        assert!(avg(&lo) < avg(&n) - 12.0);
    }

    #[test]
    fn density_gives_more_notes() {
        let few = generate(
            &Settings {
                density: 0.0,
                ..Settings::default()
            },
            0.0,
            64.0,
            4.0,
            0.0,
        );
        let many = generate(
            &Settings {
                density: 1.0,
                ..Settings::default()
            },
            0.0,
            64.0,
            4.0,
            0.0,
        );
        assert!(
            many.len() > few.len() * 2,
            "{} vs {}",
            few.len(),
            many.len()
        );
    }

    #[test]
    fn all_lanes_play_chords_bass_and_melody() {
        let s = Settings {
            style: Style::All,
            ..Settings::default()
        };
        let n = generate(&s, 0.0, 32.0, 4.0, 0.0);
        let lo = n.iter().filter(|x| x.2 < 48).count();
        let hi = n.iter().filter(|x| x.2 >= 60).count();
        assert!(lo > 0 && hi > 0, "{n:?}");
        assert_eq!(scale_index("Minor"), Some(0));
        assert_eq!(scale_index("major"), scale_index("Ionian"));
    }
}
