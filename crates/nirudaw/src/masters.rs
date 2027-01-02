//! 1.8.0 master: MASTER PRESETS. Two kinds, both made of the suite's own
//! plugins on the master:
//!
//! * a TARGET (genre and loudness: TRANSPARENT, STREAMING -14 LUFS, DOOM
//!   LOUD ...), one NIRUMASTER at the end of the master's effects, built
//!   on its own presets; one at a time;
//! * CHARACTERS (vintage colour: HEAT, SMOOTH, GLUE, SILK, IRON, TAPE,
//!   CONSOLE, CASSETTE; 1.9.0 captured outboard in NIRURACK: REAL TAPE,
//!   NEVE BUSS, PULTEC AIR, BIG SIX, MANLEY), each one plugin put before the target (so the
//!   target's limiter still holds the peaks), stacked in the order they
//!   were turned on, each with an AMOUNT knob (a `macros::MacroMap` set,
//!   kept in the project).
//!
//! What is on is kept in `Master::look` (old projects: nothing). Every
//! change is one undo step; AMOUNT drags merge into one.
use crate::macros::MacroMap;
use crate::model::Project;
use crate::ops::{apply, MasterField, Op};
use serde::{Deserialize, Serialize};

/// A target on the master: its name and the slots it put there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnMaster {
    pub name: String,
    #[serde(default)]
    pub slots: Vec<u32>,
}

/// A character on the master and its AMOUNT.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Character {
    pub name: String,
    #[serde(default)]
    pub slots: Vec<u32>,
    /// 0..1.
    #[serde(default)]
    pub amount: f32,
    /// What AMOUNT moves.
    #[serde(default)]
    pub maps: Vec<MacroMap>,
}

/// The master presets on now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MasterLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<OnMaster>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub characters: Vec<Character>,
}

impl MasterLook {
    pub fn is_empty(&self) -> bool {
        self.target.is_none() && self.characters.is_empty()
    }

    /// The character slot `slot` belongs to (its index), if any.
    pub fn character_of(&self, slot: u32) -> Option<usize> {
        self.characters.iter().position(|c| c.slots.contains(&slot))
    }

    /// Forget slots that are gone (a plugin removed by hand): a character
    /// or target with none left is off.
    pub fn prune(&mut self, alive: impl Fn(u32) -> bool) {
        if let Some(t) = self.target.as_mut() {
            t.slots.retain(|s| alive(*s));
            if t.slots.is_empty() {
                self.target = None;
            }
        }
        for c in self.characters.iter_mut() {
            c.slots.retain(|s| alive(*s));
            c.maps.retain(|m| alive(m.slot));
        }
        self.characters.retain(|c| !c.slots.is_empty());
    }
}

/// A target preset.
pub struct Target {
    pub name: &'static str,
    pub description: &'static str,
    /// The NIRUMASTER preset it is built on, and values over it.
    preset: &'static str,
    set: &'static [(&'static str, f32)],
}

/// A character preset: one plugin, its base, and what AMOUNT moves
/// (key, at 0, at 100 %, curve).
pub struct CharDef {
    pub name: &'static str,
    pub description: &'static str,
    plugin: &'static str,
    preset: &'static str,
    set: &'static [(&'static str, f32)],
    maps: &'static [(&'static str, f32, f32, f32)],
    /// Text slots over the base (1.9.0: NIRURACK's unit and setting).
    strings: &'static [(&'static str, &'static str)],
}

impl CharDef {
    pub fn plugin(&self) -> &'static str {
        self.plugin
    }

    /// 1.9.0: the packs its NIRURACK unit comes in that are not here.
    pub fn needs_packs(&self) -> Vec<String> {
        if self.plugin != "nirurack" {
            return Vec::new();
        }
        character_state(self, 0, START_AMOUNT)
            .map(|(st, _)| crate::strips::rack_needs(&st))
            .unwrap_or_default()
    }
}

/// The AMOUNT a character starts at.
pub const START_AMOUNT: f32 = 0.5;

pub const TARGETS: &[Target] = &[
    Target {
        name: "TRANSPARENT",
        description:
            "A finished mix kept clean: linear phase, a touch of glue, gentle limiting to -1 dBTP",
        preset: "Transparent Master",
        set: &[],
    },
    Target {
        name: "STREAMING -14 LUFS",
        description: "Towards -14 LUFS at -1 dBTP for the streaming services, three band control",
        preset: "Streaming Ready",
        set: &[],
    },
    Target {
        name: "LOUD",
        description: "Loud and dense for a CD or a club, the limiter working hard",
        preset: "Loud and Dense",
        set: &[("lim_ceiling", -1.0)],
    },
    Target {
        name: "DOOM LOUD",
        description: "Heavy and loud with the low end held still: doom, sludge, drone metal",
        preset: "Doom Master Loud",
        set: &[],
    },
    Target {
        name: "DARK AMBIENT HEADROOM",
        description: "Quiet and wide, the dynamics kept: dark ambient and soundtrack",
        preset: "Dark Ambient Headroom",
        set: &[],
    },
    Target {
        name: "BLACK METAL",
        description: "Fast and bright without fizz, the blast beats held together",
        preset: "Black Metal Master",
        set: &[],
    },
    Target {
        name: "GOTH CLUB",
        description: "Goth and post punk for the club: tight lows, the snare forward, loud",
        preset: "Goth Club Master",
        set: &[],
    },
    Target {
        name: "CASSETTE RELEASE",
        description: "A master for a tape release: softened top, no hard limiter edge",
        preset: "Cassette Release Master",
        set: &[],
    },
    Target {
        name: "VINYL PRE",
        description: "Pre-master for vinyl cutting: lows in mono, highs and peaks held back",
        preset: "Vinyl Pre-master",
        set: &[],
    },
    // 1.19 export: the genre masters. The tone comes from the preset; the
    // export's level (the same genre in Export) lands the loudness.
    Target {
        name: "DARK AMBIENT -14",
        description: "Dark ambient and ambient towards -14 LUFS at -1 dBTP, the dynamics kept",
        preset: "Dark Ambient Headroom",
        set: &[("lim_ceiling", -1.0)],
    },
    Target {
        name: "PAGAN ACOUSTIC -13",
        description: "Pagan, folk and acoustic towards -13 LUFS, the drum hits left open",
        preset: "Pagan Folk Master",
        set: &[("lim_ceiling", -1.0)],
    },
    Target {
        name: "DEATH INDUSTRIAL -11",
        description: "Death industrial towards -11 LUFS: dense and heavy, the noise held in",
        preset: "Death Industrial Crush",
        set: &[("lim_ceiling", -1.0)],
    },
    Target {
        name: "DOOM DEATH-DOOM -10.5",
        description: "Doom and death/doom towards -10.5 LUFS, the low end mono and held still",
        preset: "Doom Master Loud",
        set: &[
            ("lim_ceiling", -1.0),
            ("lim_gain", 12.5),
            ("st_mono_below", 140.0),
        ],
    },
    Target {
        name: "BLACK METAL -10",
        description: "Black metal and post-black towards -10 LUFS, bright without fizz",
        preset: "Black Metal Master",
        set: &[("lim_ceiling", -1.0)],
    },
];

// Characters: everything else of the plugin is out, so it adds only its
// colour. Choice values are option indexes (NIRUMASTER sat_flavour 1 is
// Tube, glue_ratio 1 is 2:1, glue_attack 5 is 30 ms, glue_release 4 is
// Auto; NIRUTAPE speed 0 is 7.5 ips, 1 is 15 ips; NIRUSTRIP model 7 is
// Iron, mode 2 is Bus; NIRUEQ high_freq 4 is 12 kHz, low_freq 2 is 60 Hz).
const MASTER_OFF: &[(&str, f32)] = &[
    ("eq_on", 0.0),
    ("mb_on", 0.0),
    ("glue_on", 0.0),
    ("sat_on", 0.0),
    ("st_on", 0.0),
    ("lim_on", 0.0),
    ("dither", 0.0),
];

pub const CHARACTERS: &[CharDef] = &[
    CharDef {
        name: "HEAT",
        description: "Tube saturation: thicker mids, warmer lows, the level kept",
        plugin: "nirumaster",
        preset: "Init",
        set: &[("sat_on", 1.0), ("sat_flavour", 1.0), ("sat_auto", 1.0)],
        maps: &[("sat_drive", 5.0, 70.0, 1.0)],
        strings: &[],
    },
    CharDef {
        name: "SMOOTH",
        description: "Soft tape compression with a rounded top",
        plugin: "nirutape",
        preset: "Init",
        set: &[
            ("tape", 0.0),
            ("speed", 1.0),
            ("auto_gain", 1.0),
            ("mix", 100.0),
            ("quality", 2.0),
        ],
        maps: &[
            ("compression", 5.0, 55.0, 1.0),
            ("drive", 5.0, 30.0, 1.0),
            ("bias", 0.0, -35.0, 1.0),
        ],
        strings: &[],
    },
    CharDef {
        name: "GLUE",
        description: "Slow bus glue: 2:1, 30 ms attack, auto release",
        plugin: "nirumaster",
        preset: "Init",
        set: &[
            ("glue_on", 1.0),
            ("glue_ratio", 1.0),
            ("glue_attack", 5.0),
            ("glue_release", 4.0),
            ("glue_sc_hpf", 90.0),
        ],
        maps: &[
            ("glue_thresh", -6.0, -24.0, 1.0),
            ("glue_makeup", 0.0, 2.5, 1.0),
        ],
        strings: &[],
    },
    CharDef {
        name: "SILK",
        description: "An air shelf on top, Pultec-like, with a little low lift",
        plugin: "nirueq",
        preset: "Init",
        set: &[
            ("high_freq", 4.0),
            ("high_shape", 0.0),
            ("low_freq", 2.0),
            ("character", 2.0),
        ],
        maps: &[
            ("high_gain", 0.0, 4.0, 1.0),
            ("low_boost", 0.0, 1.5, 1.0),
            ("low_atten", 0.0, 1.0, 1.0),
            ("drive", 0.0, 12.0, 1.0),
        ],
        strings: &[],
    },
    CharDef {
        name: "IRON",
        description: "Transformer colour: weight in the lows, the top rounded",
        plugin: "nirustrip",
        preset: "Init",
        set: &[
            ("model", 7.0),
            ("mode", 2.0),
            ("eq_in", 1.0),
            ("comp_in", 0.0),
            ("low_freq", 80.0),
            ("auto_gain", 1.0),
        ],
        maps: &[("drive", 10.0, 70.0, 1.0), ("low_gain", 0.0, 2.0, 1.0)],
        strings: &[],
    },
    CharDef {
        name: "TAPE 15 IPS",
        description: "A 15 ips tape machine: firm lows, gentle compression and saturation",
        plugin: "nirutape",
        preset: "Init",
        set: &[
            ("tape", 0.0),
            ("speed", 1.0),
            ("auto_gain", 1.0),
            ("mix", 100.0),
            ("quality", 2.0),
        ],
        maps: &[
            ("drive", 10.0, 55.0, 1.0),
            ("compression", 5.0, 30.0, 1.0),
            ("output", 0.0, 3.0, 1.0),
        ],
        strings: &[],
    },
    CharDef {
        name: "TAPE 7.5 IPS",
        description: "A 7.5 ips tape machine: a softer top, more head bump, a little wow",
        plugin: "nirutape",
        preset: "Init",
        set: &[
            ("tape", 0.0),
            ("speed", 0.0),
            ("auto_gain", 1.0),
            ("mix", 100.0),
            ("quality", 2.0),
        ],
        maps: &[
            ("drive", 15.0, 60.0, 1.0),
            ("compression", 10.0, 40.0, 1.0),
            ("age", 0.0, 15.0, 1.0),
            ("wow", 0.0, 4.0, 1.0),
            ("output", 0.5, 5.0, 1.0),
        ],
        strings: &[],
    },
    CharDef {
        name: "CONSOLE",
        description: "Summing through a console's bus amps: drive and density, EQ flat",
        plugin: "nirustrip",
        preset: "Init",
        set: &[
            ("model", 0.0),
            ("mode", 2.0),
            ("eq_in", 0.0),
            ("comp_in", 0.0),
            ("auto_gain", 1.0),
        ],
        maps: &[("drive", 10.0, 80.0, 1.0)],
        strings: &[],
    },
    CharDef {
        name: "CASSETTE",
        description: "A cassette deck, for effect: wow, flutter, hiss and a dull top",
        plugin: "nirutape",
        preset: "Init",
        set: &[
            ("tape", 1.0),
            ("speed", 0.0),
            ("auto_gain", 1.0),
            ("mix", 100.0),
            ("quality", 2.0),
        ],
        maps: &[
            ("drive", 20.0, 50.0, 1.0),
            ("compression", 10.0, 30.0, 1.0),
            ("wow", 10.0, 60.0, 1.0),
            ("hiss", 5.0, 40.0, 1.0),
            ("age", 10.0, 60.0, 1.0),
            ("output", 0.5, 3.0, 1.0),
        ],
        strings: &[],
    },
    // 1.9.0 outboard: NIRURACK playing one captured master unit from the
    // pack nirurack-outboard, level calibrated (Auto gain). AMOUNT blends
    // it in (MIX, the dry path delayed like the unit) and pushes it a
    // little (DRIVE, taken back after the unit). Without the pack the rack
    // passes the signal dry: the character is on, but adds nothing.
    CharDef {
        name: "REAL TAPE",
        description: "A captured Studer A807 tape machine, a stereo pair: real tape weight",
        plugin: "nirurack",
        preset: "Init",
        set: &[],
        maps: &[
            ("s1_mix", 0.0, 100.0, 1.0),
            ("s1_drive", 0.0, 3.0, 1.0),
            ("s1_output", 0.0, 3.0, 1.0),
        ],
        strings: &[
            ("s1_unit", "studer-a807"),
            ("s1_set", "studer-a807--studer-a807-l"),
        ],
    },
    CharDef {
        name: "NEVE BUSS",
        description: "The Neve master bus processor's red silk, a stereo pair: thick and warm",
        plugin: "nirurack",
        preset: "Init",
        set: &[],
        maps: &[("s1_mix", 0.0, 100.0, 1.0), ("s1_drive", 0.0, 4.0, 1.0)],
        strings: &[
            ("s1_unit", "neve-mb-processor"),
            ("s1_set", "neve-mb-processor--drive-silk-red-l"),
        ],
    },
    CharDef {
        name: "PULTEC AIR",
        description: "A captured Pultec EQP-1 pair lifting 10 kHz: air and a valve sheen",
        plugin: "nirurack",
        preset: "Init",
        set: &[],
        maps: &[
            ("s1_mix", 0.0, 100.0, 1.0),
            ("s1_drive", 0.0, 3.0, 1.0),
            ("s1_output", 0.0, 1.5, 1.0),
        ],
        strings: &[
            ("s1_unit", "pultec-eqp1"),
            (
                "s1_set",
                "pultec-eqp1--cps-100-lowboost-0-atten-0-kcs-10-highbo-b",
            ),
        ],
    },
    CharDef {
        name: "BIG SIX",
        description: "An SSL Big Six and Fusion chain: console punch and density",
        plugin: "nirurack",
        preset: "Init",
        set: &[],
        maps: &[("s1_mix", 0.0, 100.0, 1.0), ("s1_drive", 0.0, 6.0, 1.0)],
        strings: &[
            ("s1_unit", "ssl-bigsix-fusion"),
            (
                "s1_set",
                "ssl-bigsix-fusion--ssl-big-six-fusion-warm-audio-analog-stu",
            ),
        ],
    },
    CharDef {
        name: "MANLEY",
        description: "A Manley Massive Passive pair, gentle weight: a broad, smooth valve EQ",
        plugin: "nirurack",
        preset: "Init",
        set: &[],
        maps: &[("s1_mix", 0.0, 100.0, 1.0), ("s1_drive", 0.0, 4.0, 1.0)],
        strings: &[
            ("s1_unit", "manley-mp"),
            ("s1_set", "manley-mp--massive-passive-gentle-weight-ch1"),
        ],
    },
];

pub fn target(name: &str) -> Option<&'static Target> {
    TARGETS.iter().find(|t| t.name.eq_ignore_ascii_case(name))
}

pub fn character(name: &str) -> Option<&'static CharDef> {
    CHARACTERS
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
}

/// The NIRUMASTER state of target `t`.
pub fn target_state(t: &Target) -> Option<String> {
    crate::strips::state_of("nirumaster", t.preset, t.set)
}

/// The state of character `c` at `amount`, and its AMOUNT maps for slot
/// `slot`.
pub fn character_state(c: &CharDef, slot: u32, amount: f32) -> Option<(String, Vec<MacroMap>)> {
    let mut set: Vec<(&str, f32)> = Vec::new();
    if c.plugin == "nirumaster" {
        set.extend_from_slice(MASTER_OFF);
    }
    set.extend_from_slice(c.set);
    let maps: Vec<MacroMap> = c
        .maps
        .iter()
        .map(|(k, a, b, curve)| MacroMap {
            slot,
            param: (*k).into(),
            at0: *a,
            at1: *b,
            curve: *curve,
        })
        .collect();
    for m in &maps {
        set.push((m.param.as_str(), m.value(amount)));
    }
    let st = crate::strips::state_with(c.plugin, c.preset, &set, c.strings)?;
    Some((st, maps))
}

/// Apply `o` to `q` and keep it.
fn push(q: &mut Project, ops: &mut Vec<Op>, o: Op) -> Result<(), String> {
    apply(q, &o)?;
    ops.push(o);
    Ok(())
}

/// Where a character goes: before the target, else at the end.
fn before_target(p: &Project) -> usize {
    let first = p
        .master
        .look
        .target
        .as_ref()
        .and_then(|t| t.slots.first().copied());
    first
        .and_then(|id| p.master.fx.iter().position(|s| s.id == id))
        .unwrap_or(p.master.fx.len())
}

/// Target `name` on the master (None: no target): the previous target
/// goes, and so does a NIRUMASTER put there by hand when there was no
/// target (two limiters would fight). One undo step, and what to say.
pub fn target_op(p: &Project, name: Option<&str>) -> Result<(Op, String), String> {
    let mut q = p.clone();
    let mut ops = Vec::new();
    let mut look = p.master.look.clone();
    let chars: Vec<u32> = look
        .characters
        .iter()
        .flat_map(|c| c.slots.iter().copied())
        .collect();
    let old: Vec<u32> = match &look.target {
        Some(t) => t.slots.clone(),
        None => p
            .master
            .fx
            .iter()
            .filter(|s| matches!(s.plugin.as_str(), "nirumaster" | "nirumasterlab"))
            .filter(|s| !chars.contains(&s.id))
            .map(|s| s.id)
            .collect(),
    };
    for id in &old {
        push(&mut q, &mut ops, Op::RemoveSlot { id: *id })?;
    }
    let say = match name {
        Some(n) => {
            let t = target(n).ok_or_else(|| format!("no master preset {n}"))?;
            let state = target_state(t).ok_or("NIRUMASTER is missing")?;
            push(
                &mut q,
                &mut ops,
                Op::AddSlot {
                    track: 0,
                    plugin: "nirumaster".into(),
                    instrument: false,
                    index: None,
                    state,
                },
            )?;
            let id = q.master.fx.last().map(|s| s.id).unwrap_or(0);
            look.target = Some(OnMaster {
                name: t.name.into(),
                slots: vec![id],
            });
            format!(
                "Master: {} (NIRUMASTER at the end; Ctrl+Z takes it back)",
                t.name
            )
        }
        None => {
            look.target = None;
            "Master: no target preset".to_string()
        }
    };
    push(
        &mut q,
        &mut ops,
        Op::SetMaster {
            field: MasterField::Look(look),
        },
    )?;
    Ok((Op::Batch { ops }, say))
}

/// Character `name` on (at `START_AMOUNT`, before the target) or off.
pub fn character_op(p: &Project, name: &str, on: bool) -> Result<(Op, String), String> {
    let c = character(name).ok_or_else(|| format!("no character {name}"))?;
    let mut q = p.clone();
    let mut ops = Vec::new();
    let mut look = p.master.look.clone();
    let have = look
        .characters
        .iter()
        .position(|x| x.name.eq_ignore_ascii_case(c.name));
    let say = match (on, have) {
        (true, Some(_)) => return Err(format!("{} is on already", c.name)),
        (false, None) => return Err(format!("{} is not on", c.name)),
        (true, None) => {
            let at = before_target(&q);
            let id = q.next_id + 1;
            let (state, maps) =
                character_state(c, id, START_AMOUNT).ok_or("a plugin is missing")?;
            push(
                &mut q,
                &mut ops,
                Op::AddSlot {
                    track: 0,
                    plugin: c.plugin.into(),
                    instrument: false,
                    index: Some(at),
                    state,
                },
            )?;
            if q.master.fx.get(at).map(|s| s.id) != Some(id) {
                return Err("the new plugin's id is not the next one".into());
            }
            look.characters.push(Character {
                name: c.name.into(),
                slots: vec![id],
                amount: START_AMOUNT,
                maps,
            });
            format!(
                "Master: {} on at {:.0} % (AMOUNT on the master; Ctrl+Z takes it back)",
                c.name,
                START_AMOUNT * 100.0
            )
        }
        (false, Some(k)) => {
            for id in look.characters[k].slots.clone() {
                push(&mut q, &mut ops, Op::RemoveSlot { id })?;
            }
            look.characters.remove(k);
            format!("Master: {} off", c.name)
        }
    };
    push(
        &mut q,
        &mut ops,
        Op::SetMaster {
            field: MasterField::Look(look),
        },
    )?;
    Ok((Op::Batch { ops }, say))
}

/// AMOUNT of character `index` to `amount`: its plugins' new states (one
/// undo step; a drag merges).
pub fn amount_op(p: &Project, index: usize, amount: f32) -> Option<Op> {
    let c = p.master.look.characters.get(index)?;
    let amount = amount.clamp(0.0, 1.0);
    Some(Op::SetAmount {
        index,
        amount,
        states: crate::macros::states(p, &c.maps, amount),
    })
}

#[cfg(test)]
#[path = "masters_tests.rs"]
mod tests;
