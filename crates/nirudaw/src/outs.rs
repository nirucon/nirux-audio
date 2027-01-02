//! 1.6.1 outs: where the cue mixes and the speaker sets go on a device,
//! and the monitor controls (MONO, DIM, MUTE, PHONE, the speaker set).
//!
//! The places are per device (`Profile::outs` in devices.json); the
//! monitor controls belong to the session and start neutral, except the
//! speaker set and DIM's level, which the device remembers.
use serde::{Deserialize, Serialize};

/// Speaker sets: A (the main outputs), B and C.
pub const SPEAKERS: usize = 3;

/// Names a speaker set can have (a click goes to the next).
pub const SPEAKER_NAMES: [&str; 8] = [
    "MONITORS",
    "SMALL",
    "LAPTOP",
    "MONO CUBE",
    "CAR",
    "HI-FI",
    "SUB",
    "OTHER",
];

/// DIM's level unless one was chosen.
pub const DIM_DB: f32 = -20.0;

/// One speaker set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Speaker {
    pub name: String,
    /// The device output pair (0-based; A always plays on the main
    /// outputs, so its pair is None).
    #[serde(default)]
    pub pair: Option<(u32, u32)>,
    /// Calibration so the sets play equally loud, dB.
    #[serde(default)]
    pub trim_db: f32,
}

/// A device's places for the cue mixes and speakers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceOuts {
    /// CUE 2, 3 and 4 (CUE 1 is the device's cue pair, `Profile::cue`).
    #[serde(default)]
    pub cues: [Option<(u32, u32)>; 3],
    #[serde(default = "speakers")]
    pub speakers: Vec<Speaker>,
    /// The speaker set chosen last.
    #[serde(default)]
    pub speaker: u8,
    #[serde(default = "dim_db")]
    pub dim_db: f32,
    /// 1.20 listen: the LOW / MID / HIGH band solo's crossover points (Hz).
    #[serde(default = "xover", skip_serializing_if = "is_xover")]
    pub xover: [f32; 2],
}

fn dim_db() -> f32 {
    DIM_DB
}

/// 1.20 listen: the band solo's crossover points unless chosen (Hz):
/// under the low one the kick and the bass, over the high one the bite.
pub const XOVER: [f32; 2] = [150.0, 2500.0];
/// The points the LISTEN menu offers.
pub const XOVER_LO: [f32; 6] = [80.0, 100.0, 120.0, 150.0, 200.0, 250.0];
pub const XOVER_HI: [f32; 6] = [1500.0, 2000.0, 2500.0, 3000.0, 4000.0, 5000.0];

fn xover() -> [f32; 2] {
    XOVER
}

fn is_xover(x: &[f32; 2]) -> bool {
    *x == XOVER
}

fn speakers() -> Vec<Speaker> {
    ["MONITORS", "SMALL", "LAPTOP"]
        .iter()
        .map(|n| Speaker {
            name: n.to_string(),
            pair: None,
            trim_db: 0.0,
        })
        .collect()
}

impl Default for DeviceOuts {
    fn default() -> Self {
        DeviceOuts {
            cues: [None; 3],
            speakers: speakers(),
            speaker: 0,
            dim_db: DIM_DB,
            xover: XOVER,
        }
    }
}

impl DeviceOuts {
    pub fn is_default(&self) -> bool {
        *self == DeviceOuts::default()
    }

    /// The device's aux pairs (`niruio::multi::AUX_NAMES`): CUE 2 to 4,
    /// speakers B and C.
    pub fn aux(&self) -> [Option<(u32, u32)>; niruio::multi::AUX_PAIRS] {
        let spk = |i: usize| self.speakers.get(i).and_then(|s| s.pair);
        [self.cues[0], self.cues[1], self.cues[2], spk(1), spk(2)]
    }

    /// Speaker set `i` (a default one when the list is short).
    pub fn speaker(&self, i: usize) -> Speaker {
        self.speakers
            .get(i)
            .cloned()
            .unwrap_or_else(|| speakers().swap_remove(i.min(SPEAKERS - 1)))
    }

    /// The sets' trims, linear.
    pub fn trims(&self) -> [f32; SPEAKERS] {
        std::array::from_fn(|i| crate::model::db_to_gain(self.speaker(i).trim_db))
    }
}

/// 1.20 listen: one way of hearing the mix on the speakers only (the
/// LISTEN chip in the Mix header). OFF is the mix as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Listen {
    #[default]
    Off,
    /// L minus R: what MONO takes away.
    Side,
    Left,
    Right,
    /// The two sides swapped.
    Swap,
    /// The band solo: below the low crossover, between, above the high.
    Low,
    Mid,
    High,
    /// Approximations of other places a mix is heard (like PHONE).
    Earbuds,
    Laptop,
    Car,
    /// Headphone crossfeed (Bauer style): a little of each side, low
    /// passed, in the other ear.
    Crossfeed,
}

impl Listen {
    /// Every mode in the order of the menu and of the cycle key.
    pub const ALL: [Listen; 12] = [
        Listen::Off,
        Listen::Side,
        Listen::Left,
        Listen::Right,
        Listen::Swap,
        Listen::Low,
        Listen::Mid,
        Listen::High,
        Listen::Earbuds,
        Listen::Laptop,
        Listen::Car,
        Listen::Crossfeed,
    ];

    /// The chip's text.
    pub fn label(self) -> &'static str {
        match self {
            Listen::Off => "LISTEN",
            Listen::Side => "SIDE",
            Listen::Left => "LEFT",
            Listen::Right => "RIGHT",
            Listen::Swap => "SWAP",
            Listen::Low => "LOW",
            Listen::Mid => "MID",
            Listen::High => "HIGH",
            Listen::Earbuds => "EARBUD",
            Listen::Laptop => "LAPTOP",
            Listen::Car => "CAR",
            Listen::Crossfeed => "X-FEED",
        }
    }

    /// The menu row's words.
    pub fn describe(self) -> &'static str {
        match self {
            Listen::Off => "OFF: THE MIX AS IT IS",
            Listen::Side => "SIDE (L MINUS R)",
            Listen::Left => "LEFT ONLY",
            Listen::Right => "RIGHT ONLY",
            Listen::Swap => "L-R SWAP",
            Listen::Low => "BAND SOLO: LOW",
            Listen::Mid => "BAND SOLO: MID",
            Listen::High => "BAND SOLO: HIGH",
            Listen::Earbuds => "EARBUDS (APPROXIMATION)",
            Listen::Laptop => "LAPTOP (APPROXIMATION)",
            Listen::Car => "CAR (APPROXIMATION)",
            Listen::Crossfeed => "HEADPHONE CROSSFEED",
        }
    }

    /// The next mode (the cycle key), OFF after the last.
    pub fn next(self) -> Listen {
        let i = Listen::ALL.iter().position(|l| *l == self).unwrap_or(0);
        Listen::ALL[(i + 1) % Listen::ALL.len()]
    }

    /// A band solo (it uses the crossover points).
    pub fn band(self) -> bool {
        matches!(self, Listen::Low | Listen::Mid | Listen::High)
    }
}

/// The monitor controls (the UI sends the whole state).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MonitorState {
    #[serde(default)]
    pub mono: bool,
    #[serde(default)]
    pub dim: bool,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub phone: bool,
    /// 0 A, 1 B, 2 C.
    #[serde(default)]
    pub speaker: u8,
    /// 1.20 listen: the LISTEN mode.
    #[serde(default)]
    pub listen: Listen,
}

impl MonitorState {
    /// Nothing changes what is heard.
    pub fn neutral(&self) -> bool {
        *self == MonitorState::default()
    }
}

/// What the Settings OUTPUTS page and the monitor strip show.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OutputsInfo {
    /// The device's output channels.
    pub outputs: u32,
    /// More pairs than main and cue can play (JACK).
    pub aux: bool,
    /// CUE 1's pair (the device's cue outputs).
    pub cue: Option<(u32, u32)>,
    pub outs: DeviceOuts,
}

/// A change to a device's outputs (ToEngine::SetOutputs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputsChange {
    /// CUE `cue` (1..=3 for CUE 2 to 4) to a pair (None: nowhere).
    Cue {
        cue: u8,
        pair: Option<(u32, u32)>,
    },
    /// Speaker set `index` (1 or 2) to a pair.
    SpeakerPair {
        index: u8,
        pair: Option<(u32, u32)>,
    },
    SpeakerName {
        index: u8,
        name: String,
    },
    SpeakerTrim {
        index: u8,
        db: f32,
    },
    DimLevel(f32),
    /// 1.20 listen: the band solo's crossover points (Hz).
    Crossover {
        lo: f32,
        hi: f32,
    },
}

impl DeviceOuts {
    /// Apply a change; the aux pair it moves (to connect again), if any.
    pub fn change(&mut self, c: &OutputsChange) -> Option<usize> {
        while self.speakers.len() < SPEAKERS {
            let i = self.speakers.len();
            self.speakers.push(self.speaker(i));
        }
        match c {
            OutputsChange::Cue { cue, pair } => {
                let k = (*cue as usize).checked_sub(1)?;
                if k >= 3 {
                    return None;
                }
                self.cues[k] = *pair;
                Some(k)
            }
            OutputsChange::SpeakerPair { index, pair } => {
                let i = *index as usize;
                if !(1..SPEAKERS).contains(&i) {
                    return None;
                }
                self.speakers[i].pair = *pair;
                Some(2 + i)
            }
            OutputsChange::SpeakerName { index, name } => {
                if let Some(s) = self.speakers.get_mut(*index as usize) {
                    let n = name.trim();
                    if !n.is_empty() {
                        s.name = n.to_uppercase().chars().take(12).collect();
                    }
                }
                None
            }
            OutputsChange::SpeakerTrim { index, db } => {
                if let Some(s) = self.speakers.get_mut(*index as usize) {
                    s.trim_db = db.clamp(-24.0, 12.0);
                }
                None
            }
            OutputsChange::DimLevel(db) => {
                self.dim_db = db.clamp(-60.0, -3.0);
                None
            }
            OutputsChange::Crossover { lo, hi } => {
                self.xover = crossover(*lo, *hi);
                None
            }
        }
    }
}

/// 1.20 listen: crossover points in range and at least an octave apart
/// (Hz).
pub fn crossover(lo: f32, hi: f32) -> [f32; 2] {
    let lo = if lo.is_finite() {
        lo.clamp(40.0, 1000.0)
    } else {
        XOVER[0]
    };
    let hi = if hi.is_finite() {
        hi.clamp(500.0, 12_000.0)
    } else {
        XOVER[1]
    };
    [lo, hi.max(lo * 2.0)]
}

/// The next name after `name` in `SPEAKER_NAMES`.
pub fn next_name(name: &str) -> &'static str {
    let i = SPEAKER_NAMES.iter().position(|n| *n == name);
    SPEAKER_NAMES[i.map(|i| (i + 1) % SPEAKER_NAMES.len()).unwrap_or(0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_device_files_load_with_the_defaults() {
        let d: DeviceOuts = serde_json::from_str("{}").unwrap();
        assert!(d.is_default());
        assert_eq!(d.speaker(1).name, "SMALL");
        assert_eq!(d.aux(), [None; 5]);
    }

    #[test]
    fn changes_move_the_right_aux_pair() {
        let mut d = DeviceOuts::default();
        assert_eq!(
            d.change(&OutputsChange::Cue {
                cue: 2,
                pair: Some((4, 5))
            }),
            Some(1)
        );
        assert_eq!(
            d.change(&OutputsChange::SpeakerPair {
                index: 2,
                pair: Some((6, 7))
            }),
            Some(4)
        );
        assert_eq!(d.change(&OutputsChange::Cue { cue: 0, pair: None }), None);
        assert_eq!(
            d.change(&OutputsChange::SpeakerPair {
                index: 0,
                pair: Some((0, 1))
            }),
            None
        );
        assert_eq!(d.aux(), [None, Some((4, 5)), None, None, Some((6, 7))]);
        d.change(&OutputsChange::SpeakerTrim {
            index: 1,
            db: -40.0,
        });
        assert_eq!(d.speaker(1).trim_db, -24.0);
        d.change(&OutputsChange::SpeakerName {
            index: 2,
            name: " car stereo now ".into(),
        });
        assert_eq!(d.speaker(2).name, "CAR STEREO N");
        d.change(&OutputsChange::DimLevel(0.0));
        assert_eq!(d.dim_db, -3.0);
        assert_eq!(next_name("MONITORS"), "SMALL");
        assert_eq!(next_name("OTHER"), "MONITORS");
        assert_eq!(next_name("x"), "MONITORS");
        d.change(&OutputsChange::Crossover {
            lo: 900.0,
            hi: 600.0,
        });
        assert_eq!(d.xover, [900.0, 1800.0]);
        d.change(&OutputsChange::Crossover {
            lo: f32::NAN,
            hi: 1e9,
        });
        assert_eq!(d.xover, [150.0, 12_000.0]);
    }

    #[test]
    fn listen_cycles_through_every_mode_and_old_states_load() {
        let mut l = Listen::Off;
        let mut seen = vec![];
        for _ in 0..Listen::ALL.len() {
            l = l.next();
            seen.push(l);
        }
        assert_eq!(l, Listen::Off);
        assert_eq!(seen.len(), 12);
        let m: MonitorState = serde_json::from_str(r#"{"mono":true}"#).unwrap();
        assert_eq!(m.listen, Listen::Off);
        let side = MonitorState {
            listen: Listen::Side,
            ..MonitorState::default()
        };
        assert!(!side.neutral());
        let j = serde_json::to_string(&DeviceOuts::default()).unwrap();
        assert!(!j.contains("xover"), "{j}");
        let d: DeviceOuts = serde_json::from_str("{}").unwrap();
        assert_eq!(d.xover, XOVER);
    }
}
