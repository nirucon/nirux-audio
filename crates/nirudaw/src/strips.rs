//! 1.8.0 strips: STRIP PRESETS, the mix part of a channel (no amp: NIRURIG
//! is the amp). A strip preset is an ordered chain of effects with their
//! whole states, the sends (to a reverb or delay return by name, made when
//! the project has none, as the 1.6.6 NEW REVERB RETURN does), the fader,
//! the pan and, when saved with it, the colour. The factory ones ship in
//! NIRUDAW, built from the plugins' own presets; the user's are kept as
//! `NAME.json` in `config_dir()/strips/` (`$NIRUDAW_CONFIG/strips` in
//! tests), next to the track templates. A project copies a strip when it
//! is applied and never links to the file.
//!
//! Applying is one undo step (an `Op::Batch`): REPLACE takes the track's
//! effects out first (its amp, NIRURIG or NIRUNAM, stays at the head of
//! the chain), ADD puts the strip after what is there.
use crate::model::{Project, Slot, Track, TrackKind};
use crate::ops::{apply, Op, TrackField};
use crate::templates::TSlot;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The kind of return a send goes to (made when the project has none).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Return {
    Reverb,
    Delay,
}

impl Return {
    /// The new return's name, its plugin and that plugin's state: the
    /// suite's own reverb (NIRUVERB, Dark Hall) or delay (NIRUDELAY,
    /// Quarter Note Tape), fully wet.
    pub fn plugin(self) -> (&'static str, &'static str, String) {
        use crate::project::preset_state;
        match self {
            Return::Reverb => (
                "VERB",
                "niruverb",
                preset_state::<niruverb::NiruVerb>("Dark Hall", true),
            ),
            Return::Delay => (
                "DLY",
                "nirudelay",
                preset_state::<nirudelay::NiruDelay>("Quarter Note Tape", true),
            ),
        }
    }

    /// What kind of return bus `b` is, by its effects.
    pub fn of(b: &Track) -> Option<Return> {
        b.fx.iter().find_map(|s| match s.plugin.as_str() {
            "niruverb" | "niruspace" => Some(Return::Reverb),
            "nirudelay" => Some(Return::Delay),
            _ => None,
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            Return::Reverb => "reverb",
            Return::Delay => "delay",
        }
    }
}

/// A send of a strip preset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StripSend {
    /// The return's name ("VERB").
    pub to: String,
    /// What it is, so a project without that name gets one made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Return>,
    pub level_db: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pre: bool,
}

/// A strip preset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StripPreset {
    pub name: String,
    #[serde(default)]
    pub category: String,
    /// One line: what it is for.
    #[serde(default)]
    pub description: String,
    /// The effects in order, with their states.
    #[serde(default)]
    pub fx: Vec<TSlot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<StripSend>,
    /// The fader and the pan (None: left as the track has them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_db: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<f32>,
    /// The track colour, when it was saved with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
    /// Made for a bus (a new track from it is a bus).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bus: bool,
    /// Shipped with NIRUDAW (not saved).
    #[serde(skip)]
    pub factory: bool,
}

/// How a strip goes onto a track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The track's effects make way (its amp stays).
    #[default]
    Replace,
    /// After the effects it has.
    Add,
}

/// An amp a strip never carries and REPLACE keeps: NIRURIG does amps.
pub fn is_amp(slug: &str) -> bool {
    matches!(slug, "nirurig" | "nirunam")
}

fn tslot(s: &Slot) -> TSlot {
    TSlot {
        plugin: s.plugin.clone(),
        state: s.state.clone(),
        bypass: s.bypass,
    }
}

impl StripPreset {
    /// Track `t` of `p` as a strip named `name`: its effects but the amp,
    /// its sends (by the return's name and kind), fader, pan and, with
    /// `color`, its colour.
    pub fn of(p: &Project, t: &Track, name: &str, color: bool) -> StripPreset {
        StripPreset {
            name: clean_name(name),
            category: "USER".into(),
            description: String::new(),
            fx: t
                .fx
                .iter()
                .filter(|s| !is_amp(&s.plugin))
                .map(tslot)
                .collect(),
            sends: t
                .sends
                .iter()
                .filter_map(|s| {
                    let b = p.track(s.to)?;
                    Some(StripSend {
                        to: b.name.clone(),
                        kind: Return::of(b),
                        level_db: s.level_db,
                        pre: s.pre,
                    })
                })
                .collect(),
            volume_db: Some(t.volume_db),
            pan: Some(t.pan),
            color: color.then_some(t.color),
            bus: t.kind == TrackKind::Bus,
            factory: false,
        }
    }

    /// The chain in a few words ("NIRUEQ > NIRUCOMP, VERB -16 dB").
    pub fn chain(&self) -> String {
        let mut s: Vec<String> = self
            .fx
            .iter()
            .map(|f| {
                crate::plugins::find(&f.plugin)
                    .map(|e| e.name.to_string())
                    .unwrap_or_else(|| f.plugin.to_uppercase())
            })
            .collect();
        if s.is_empty() {
            s.push("no effects".into());
        }
        let mut out = s.join(" > ");
        for send in &self.sends {
            out.push_str(&format!(", {} {:+.0} dB", send.to, send.level_db));
        }
        if let Some(p) = self.pan.filter(|p| p.abs() >= 0.01) {
            out.push_str(&format!(
                ", pan {}{:.0}",
                if p < 0.0 { "L" } else { "R" },
                p.abs() * 100.0
            ));
        }
        out
    }
}

/// What applying a strip makes: the op (one undo step), the bus ids made
/// for its sends, and what the status line says.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub op: Op,
    pub made: Vec<u32>,
    pub say: String,
}

/// The ops that put strip `s` on track `track` of `p` (one Batch). The
/// ids the engine gives out are found by applying to a copy as it goes.
pub fn apply_ops(p: &Project, track: u32, s: &StripPreset, mode: Mode) -> Result<Applied, String> {
    let t = p.track(track).ok_or("no such track")?;
    if t.kind == TrackKind::Vca {
        return Err("a VCA fader has no sound for a strip".into());
    }
    let tname = crate::ui::widgets::track_name(t);
    let mut q = p.clone();
    let mut ops = Vec::new();
    let mut push = |q: &mut Project, o: Op| -> Result<(), String> {
        apply(q, &o)?;
        ops.push(o);
        Ok(())
    };
    if mode == Mode::Replace {
        for sl in t.fx.iter().filter(|sl| !is_amp(&sl.plugin)) {
            push(&mut q, Op::RemoveSlot { id: sl.id })?;
        }
    }
    let mut missing = 0;
    for f in &s.fx {
        if is_amp(&f.plugin) || crate::plugins::find(&f.plugin).is_none() {
            missing += usize::from(!is_amp(&f.plugin));
            continue;
        }
        push(
            &mut q,
            Op::AddSlot {
                track,
                plugin: f.plugin.clone(),
                instrument: false,
                index: None,
                state: f.state.clone(),
            },
        )?;
        if f.bypass {
            let id = q.track(track).and_then(|t| t.fx.last()).map(|s| s.id);
            if let Some(id) = id {
                push(&mut q, Op::BypassSlot { id, on: true })?;
            }
        }
    }
    let mut made = Vec::new();
    let mut skipped = 0;
    for send in &s.sends {
        let Some(bus) = return_for(&q, track, send) else {
            match send.kind {
                Some(kind) => {
                    let (base, plugin, state) = kind.plugin();
                    let name = if send.to.trim().is_empty() {
                        base.to_string()
                    } else {
                        send.to.trim().to_uppercase()
                    };
                    let name = crate::ui::newtrack::unique_name(&q, &name);
                    let bus = q.next_id + 1;
                    push(
                        &mut q,
                        Op::AddTrack {
                            kind: TrackKind::Bus,
                            name,
                            plugin: None,
                            index: None,
                        },
                    )?;
                    push(
                        &mut q,
                        Op::AddSlot {
                            track: bus,
                            plugin: plugin.into(),
                            instrument: false,
                            index: None,
                            state,
                        },
                    )?;
                    push(
                        &mut q,
                        Op::AddSend {
                            track,
                            to: bus,
                            level_db: send.level_db,
                            pre: send.pre,
                        },
                    )?;
                    made.push(bus);
                }
                None => skipped += 1,
            }
            continue;
        };
        let have = q
            .track(track)
            .and_then(|t| t.sends.iter().position(|x| x.to == bus));
        match have {
            Some(index) => push(
                &mut q,
                Op::SetSend {
                    track,
                    index,
                    level_db: send.level_db,
                    pre: send.pre,
                },
            )?,
            None => push(
                &mut q,
                Op::AddSend {
                    track,
                    to: bus,
                    level_db: send.level_db,
                    pre: send.pre,
                },
            )?,
        }
    }
    if let Some(v) = s.volume_db {
        push(
            &mut q,
            Op::SetTrack {
                id: track,
                field: TrackField::Volume(v),
            },
        )?;
    }
    if let Some(v) = s.pan {
        push(
            &mut q,
            Op::SetTrack {
                id: track,
                field: TrackField::Pan(v),
            },
        )?;
    }
    if let Some(c) = s.color {
        push(
            &mut q,
            Op::SetTrack {
                id: track,
                field: TrackField::Color(c),
            },
        )?;
    }
    let mut say = format!(
        "{tname}: strip {} {} (Ctrl+Z takes it back)",
        s.name,
        if mode == Mode::Add { "added" } else { "loaded" }
    );
    if !made.is_empty() {
        let names: Vec<String> = made
            .iter()
            .filter_map(|id| q.track(*id).map(|b| b.name.clone()))
            .collect();
        say.push_str(&format!(", new return {}", names.join(" and ")));
    }
    if missing > 0 {
        say.push_str(&format!(", {missing} unknown plugin(s) left out"));
    }
    if skipped > 0 {
        say.push_str(&format!(", {skipped} send(s) to a missing bus left out"));
    }
    Ok(Applied {
        op: Op::Batch { ops },
        made,
        say,
    })
}

/// The bus a strip send goes to in `p`: one with its name, else (for a
/// reverb or delay send) the first return of that kind. Never the track
/// itself or a folder it is in.
pub fn return_for(p: &Project, track: u32, send: &StripSend) -> Option<u32> {
    let ok = |b: &Track| {
        b.kind == TrackKind::Bus && b.id != track && !p.ancestors(track).contains(&b.id)
    };
    let name = send.to.trim();
    if let Some(b) = p
        .tracks
        .iter()
        .find(|b| ok(b) && !name.is_empty() && b.name.trim().eq_ignore_ascii_case(name))
    {
        return Some(b.id);
    }
    let kind = send.kind?;
    p.tracks
        .iter()
        .find(|b| ok(b) && Return::of(b) == Some(kind))
        .map(|b| b.id)
}

/// A new track named after strip `s` (at the end; a bus for a bus strip)
/// with the strip on it: one undo step. `inputs`: the device's inputs,
/// for the next free one. Returns the op, the track's id and the words.
pub fn new_track_ops(
    p: &Project,
    s: &StripPreset,
    inputs: u16,
) -> Result<(Op, u32, String), String> {
    use crate::ui::newtrack::{fresh, Fresh};
    let kind = if s.bus { Fresh::Bus } else { Fresh::Audio };
    let made = fresh(p, kind, None, inputs);
    let mut q = p.clone();
    apply(&mut q, &made.op)?;
    let id = made.id;
    let name = crate::ui::newtrack::unique_name(p, &s.name);
    let a = apply_ops(&q, id, s, Mode::Replace)?;
    let mut ops = vec![made.op];
    ops.push(Op::SetTrack {
        id,
        field: TrackField::Name(name.clone()),
    });
    if let Op::Batch { ops: more } = a.op {
        ops.extend(more);
    }
    Ok((
        Op::Batch { ops },
        id,
        format!(
            "{name}: a new track with the strip {} (one undo step)",
            s.name
        ),
    ))
}

// 1.9.0 outboard
/// The packs NIRURACK state `state` names units from that are not
/// installed here (empty: everything plays, or it names none). Kept per
/// state until the rack's catalog changes, so the lists can ask while
/// they draw.
pub fn rack_needs(state: &str) -> Vec<String> {
    use std::collections::HashMap;
    thread_local! {
        static SEEN: std::cell::RefCell<(u64, HashMap<String, Vec<String>>)> =
            std::cell::RefCell::new((0, HashMap::new()));
    }
    let (cat, gen) = nirurack::catalog::catalog();
    SEEN.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 != gen {
            *c = (gen, HashMap::new());
        }
        if let Some(v) = c.1.get(state) {
            return v.clone();
        }
        let mut v: Vec<String> = Vec::new();
        if let Some(e) = crate::plugins::find("nirurack") {
            for (k, val) in e.strings_of(state) {
                let id = nirurack::catalog::ref_of(&val);
                if !k.ends_with("_unit") || id.is_empty() || cat.unit(&id).is_some() {
                    continue;
                }
                let pack = nirurack::catalog::known_pack(&id)
                    .unwrap_or("a rack pack")
                    .to_string();
                if !v.contains(&pack) {
                    v.push(pack);
                }
            }
        }
        c.1.insert(state.to_string(), v.clone());
        v
    })
}

/// The packs the NIRURACK slots of `fx` need that are not here.
pub fn needs_packs(fx: &[TSlot]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for f in fx.iter().filter(|f| f.plugin == "nirurack") {
        for p in rack_needs(&f.state) {
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v
}

/// The short note a list shows for them ("NEEDS PACK nirurack-outboard").
pub fn needs_note(packs: &[String]) -> Option<String> {
    (!packs.is_empty()).then(|| format!("NEEDS PACK {}", packs.join(", ")))
}

impl StripPreset {
    /// The packs its rack units come in that are not installed here.
    pub fn needs_packs(&self) -> Vec<String> {
        needs_packs(&self.fx)
    }
}

/// A name a strip file can have (trimmed, upper case, at most 40).
pub fn clean_name(name: &str) -> String {
    name.trim().to_uppercase().chars().take(40).collect()
}

/// `config_dir()/strips`.
pub fn dir() -> PathBuf {
    crate::devices::config_dir().join("strips")
}

fn file_in(dir: &std::path::Path, name: &str) -> PathBuf {
    dir.join(format!("{}.json", crate::project::folder_name(name)))
}

/// The user's strips (read from disk now), by name.
pub fn user() -> Vec<StripPreset> {
    user_in(&dir())
}

/// The strips kept in `dir`.
pub fn user_in(dir: &std::path::Path) -> Vec<StripPreset> {
    let mut v: Vec<StripPreset> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|t| serde_json::from_str::<StripPreset>(&t).ok())
        .map(|mut s| {
            s.factory = false;
            if s.category.trim().is_empty() {
                s.category = "USER".into();
            }
            s
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Keep `s` as a user strip (it replaces one of the same name).
pub fn save(s: &StripPreset) -> Result<PathBuf, String> {
    save_in(&dir(), s)
}

/// Keep `s` in `dir`.
pub fn save_in(d: &std::path::Path, s: &StripPreset) -> Result<PathBuf, String> {
    let name = clean_name(&s.name);
    if name.is_empty() {
        return Err("a strip needs a name".into());
    }
    let mut s = s.clone();
    s.name = name.clone();
    s.category = "USER".into();
    std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    let f = file_in(d, &name);
    let text = serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?;
    let tmp = f.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &f).map_err(|e| format!("{}: {e}", f.display()))?;
    Ok(f)
}

/// Delete user strip `name`.
pub fn delete(name: &str) -> Result<(), String> {
    let f = file_in(&dir(), name);
    std::fs::remove_file(&f).map_err(|e| format!("{}: {e}", f.display()))
}

/// The favourites (strip names), shared by every project.
pub fn favorites() -> niruaudio::browser::NameList {
    niruaudio::browser::NameList::load(Some(dir().join("favorites.txt")))
}

/// REPLACE or ADD as it was chosen last.
pub fn mode() -> Mode {
    match std::fs::read_to_string(dir().join("mode")) {
        Ok(t) if t.trim() == "add" => Mode::Add,
        _ => Mode::Replace,
    }
}

/// Remember REPLACE or ADD.
pub fn set_mode(m: Mode) {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::write(
        d.join("mode"),
        if m == Mode::Add { "add\n" } else { "replace\n" },
    );
}

/// Every strip: the factory ones, then the user's.
pub fn all() -> Vec<StripPreset> {
    let mut v = factory();
    v.extend(user());
    v
}

// ---------------------------------------------------------------- factory

/// The categories, in the picker's order.
pub const CATEGORIES: &[&str] = &[
    "VOCALS",
    "GUITARS",
    "BASS",
    "DRUMS",
    "SYNTHS AND PADS",
    "RETURNS AND BUSSES",
];

/// A plugin of a factory strip: a preset of it, values over it and (1.9.0,
/// NIRURACK's units) text slots over it.
struct F {
    plugin: &'static str,
    preset: &'static str,
    set: &'static [(&'static str, f32)],
    strings: &'static [(&'static str, &'static str)],
}

const fn f(plugin: &'static str, preset: &'static str, set: &'static [(&'static str, f32)]) -> F {
    F {
        plugin,
        preset,
        set,
        strings: &[],
    }
}

/// NIRURACK with its factory chain `preset` and values over it.
const fn rack(preset: &'static str, set: &'static [(&'static str, f32)]) -> F {
    f("nirurack", preset, set)
}

/// NIRURACK from INIT with units and settings named by id (`s1_unit`,
/// `s1_set` ...), from the pack nirurack-outboard.
const fn rack_units(
    set: &'static [(&'static str, f32)],
    strings: &'static [(&'static str, &'static str)],
) -> F {
    F {
        plugin: "nirurack",
        preset: "Init",
        set,
        strings,
    }
}

struct Def {
    name: &'static str,
    category: &'static str,
    description: &'static str,
    fx: &'static [F],
    sends: &'static [(Return, f32)],
    volume: Option<f32>,
    pan: Option<f32>,
}

/// The state of plugin `slug` with its preset `preset` (its defaults when
/// there is none of that name) and `set` over it.
pub fn state_of(slug: &str, preset: &str, set: &[(&str, f32)]) -> Option<String> {
    let e = crate::plugins::find(slug)?;
    let base = e.default_state();
    let st = if preset.is_empty() {
        base
    } else {
        e.preset_state(&base, preset)?
    };
    if set.is_empty() {
        return Some(st);
    }
    Some(e.with_values(&st, |v| {
        let mut v = v.to_vec();
        for (k, x) in set {
            if let Some(i) = e.param(k) {
                v[i] = *x;
            }
        }
        v
    }))
}

/// `state_of` with text slots `strings` over it (NIRURACK's units and
/// settings by id). Without strings it is `state_of`.
pub fn state_with(
    slug: &str,
    preset: &str,
    set: &[(&str, f32)],
    strings: &[(&str, &str)],
) -> Option<String> {
    let st = state_of(slug, preset, set)?;
    if strings.is_empty() {
        return Some(st);
    }
    Some(crate::plugins::find(slug)?.with_strings(&st, strings))
}

// Choice values are option indexes: nirueq lowcut_slope 3 is 24 dB/oct,
// highcut_slope 2 is 12 dB/oct.
const DEFS: &[Def] = &[
    // VOCALS
    Def {
        name: "VOCAL CLEAN",
        category: "VOCALS",
        description: "Clear lead vocal: low cut, presence, an even level, a touch of hall and echo",
        fx: &[
            f(
                "nirueq",
                "Vocal Presence",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 90.0)],
            ),
            f("nirucomp", "Clean Vocal Level", &[]),
        ],
        sends: &[(Return::Reverb, -16.0), (Return::Delay, -22.0)],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "VOCAL DARK",
        category: "VOCALS",
        description: "Deep goth baritone: warm valve body, a softened top, a long dark hall",
        fx: &[
            f(
                "nirustrip",
                "Goth Baritone",
                &[("hpf", 70.0), ("high_gain", -1.5)],
            ),
            f("nirucomp", "Goth Baritone", &[]),
        ],
        sends: &[(Return::Reverb, -12.0)],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "VOCAL WHISPER",
        category: "VOCALS",
        description: "Close whisper: breath kept clear, pushed up front, glued on tape",
        fx: &[
            f(
                "nirueq",
                "Whisper Clarity",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 110.0)],
            ),
            f("nirucomp", "Whisper Upfront", &[]),
            f("nirutape", "Whisper Glue", &[]),
        ],
        sends: &[(Return::Reverb, -18.0), (Return::Delay, -22.0)],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "VOCAL SCREAM",
        category: "VOCALS",
        description:
            "Black metal or death vocal: gated, mids for bite, a wall of compression and grit",
        fx: &[
            f("nirugate", "Growl Vocal Gate", &[]),
            f("nirueq", "Growl Clarity", &[]),
            f("nirucomp", "Death Growl Wall", &[]),
            f("nirutape", "Death Vocal Grit", &[]),
        ],
        sends: &[(Return::Reverb, -18.0), (Return::Delay, -16.0)],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "VOCAL BUS",
        category: "VOCALS",
        description: "For a bus of vocals: harshness tamed, gentle glue, warm tape",
        fx: &[
            f("nirueq", "Dynamic De-harsh", &[]),
            f("nirucomp", "Backing Vocals", &[]),
            f("nirutape", "Vocal Warmth", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    // GUITARS
    Def {
        name: "GUITAR DI",
        category: "GUITARS",
        description: "After NIRURIG: low cut, mud and fizz tidied, a little glue",
        fx: &[
            f(
                "nirueq",
                "Init",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 80.0),
                    ("lm_freq", 380.0),
                    ("lm_gain", -2.5),
                    ("lm_q", 1.2),
                    ("highcut_slope", 2.0),
                    ("highcut_freq", 9500.0),
                ],
            ),
            f("nirucomp", "Guitar Wall", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    Def {
        name: "GUITAR WALL L",
        category: "GUITARS",
        description: "Left half of a doubled rhythm wall: tight low cut, mids forward, panned left",
        fx: &[
            f(
                "nirueq",
                "Guitar Wall Width",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 100.0),
                    ("hm_freq", 1600.0),
                ],
            ),
            f("nirucomp", "Guitar Wall", &[]),
        ],
        sends: &[],
        volume: Some(-1.0),
        pan: Some(-0.6),
    },
    Def {
        name: "GUITAR WALL R",
        category: "GUITARS",
        description: "Right half of the wall: the same with its mids a little higher, panned right",
        fx: &[
            f(
                "nirueq",
                "Guitar Wall Width",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 105.0),
                    ("hm_freq", 2000.0),
                ],
            ),
            f("nirucomp", "Guitar Wall", &[]),
        ],
        sends: &[],
        volume: Some(-1.0),
        pan: Some(0.6),
    },
    Def {
        name: "GUITAR AMBIENT",
        category: "GUITARS",
        description: "Clean or ambient guitar: sustained, a big hall and echo send",
        fx: &[
            f(
                "nirueq",
                "Init",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 120.0),
                    ("high_gain", 1.5),
                ],
            ),
            f("nirucomp", "Clean Guitar Sustain", &[]),
        ],
        sends: &[(Return::Reverb, -4.0), (Return::Delay, -9.0)],
        volume: Some(-2.0),
        pan: None,
    },
    Def {
        name: "GUITAR BUS",
        category: "GUITARS",
        description: "For a bus of guitars: doom bus glue on the desk, fizz tamed",
        fx: &[
            f("nirustrip", "Doom Guitar Bus", &[]),
            f("nirueq", "Black Metal Fizz Tamer", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    // BASS
    Def {
        name: "BASS DI",
        category: "BASS",
        description: "Clean DI bass: thickened on the desk, an even level",
        fx: &[
            f("nirustrip", "Bass DI Thickener", &[]),
            f("nirucomp", "Bass Even", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "BASS DRIVE",
        category: "BASS",
        description: "Driven doom bass: weight, sludge compression, tape grit on top",
        fx: &[
            f("nirueq", "Bass Weight", &[]),
            f("nirucomp", "Sludge Bass", &[]),
            f("nirutape", "Bass Thickener", &[("output", 7.0)]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    // DRUMS
    Def {
        name: "KICK",
        category: "DRUMS",
        description: "Tight kick: gated, low thump with a click, punchy compression",
        fx: &[
            f("nirugate", "Tight Industrial Kick", &[]),
            f("nirueq", "Kick Thump", &[]),
            f("nirucomp", "Kick Punch", &[("output", -1.5)]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "SNARE",
        category: "DRUMS",
        description: "Snare: gated, crack and body, a little hall",
        fx: &[
            f("nirugate", "Snare Gate", &[]),
            f("nirueq", "Snare Crack", &[]),
            f("nirucomp", "Snare Crack", &[("output", -4.0)]),
        ],
        sends: &[(Return::Reverb, -18.0)],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "ROOM",
        category: "DRUMS",
        description: "Room mics: lows out, smashed for size",
        fx: &[
            f(
                "nirueq",
                "Init",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 150.0)],
            ),
            f("nirucomp", "Room Smash", &[]),
        ],
        sends: &[],
        volume: Some(-6.0),
        pan: None,
    },
    Def {
        name: "DRUM BUS",
        category: "DRUMS",
        description: "For the drum bus: console glue, then parallel crush blended in",
        fx: &[
            f("nirustrip", "Drum Bus Glue Albion", &[]),
            f("nirucomp", "Parallel Drum Crush", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    // SYNTHS AND PADS
    Def {
        name: "PAD",
        category: "SYNTHS AND PADS",
        description: "Pads: hazy top, slow breathing compression, a hall behind",
        fx: &[
            f("nirueq", "Dark Ambient Haze", &[]),
            f("nirucomp", "Pad Breathe", &[]),
        ],
        sends: &[(Return::Reverb, -10.0)],
        volume: Some(-2.0),
        pan: None,
    },
    Def {
        name: "DRONE",
        category: "SYNTHS AND PADS",
        description: "Drones: darkened, glued, warm tape bed, some hall",
        fx: &[
            f("nirueq", "Drone Darkener", &[]),
            f("nirucomp", "Drone Glue", &[]),
            f("nirutape", "Drone Bed Warmth", &[]),
        ],
        sends: &[(Return::Reverb, -14.0)],
        volume: Some(-2.0),
        pan: None,
    },
    Def {
        name: "SYNTH LEAD",
        category: "SYNTHS AND PADS",
        description: "Lead synth: retro desk colour, steady level, echo and a little hall",
        fx: &[
            f("nirustrip", "Retro Dark Lead", &[]),
            f("nirucomp", "Synth Lead", &[("output", 2.0)]),
        ],
        sends: &[(Return::Delay, -14.0), (Return::Reverb, -18.0)],
        volume: Some(0.0),
        pan: None,
    },
    // RETURNS AND BUSSES
    Def {
        name: "REVERB RETURN",
        category: "RETURNS AND BUSSES",
        description: "For a reverb return bus: lows and harsh highs cut, a dark hall fully wet",
        fx: &[
            f(
                "nirueq",
                "Init",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 200.0),
                    ("highcut_slope", 2.0),
                    ("highcut_freq", 8000.0),
                ],
            ),
            f("niruverb", "Dark Hall", &[("mix", 100.0)]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    Def {
        name: "DELAY RETURN",
        category: "RETURNS AND BUSSES",
        description: "For a delay return bus: filtered, quarter note tape echo fully wet",
        fx: &[
            f(
                "nirueq",
                "Init",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 250.0),
                    ("highcut_slope", 2.0),
                    ("highcut_freq", 6000.0),
                ],
            ),
            f("nirudelay", "Quarter Note Tape", &[("mix", 100.0)]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    Def {
        name: "MIX BUS",
        category: "RETURNS AND BUSSES",
        description: "For a mix bus: console glue and a kiss of tape",
        fx: &[
            f("nirustrip", "Mix Bus Glue Albion", &[]),
            f("nirutape", "Mix Bus Glue", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    // 1.9.0 outboard: NIRURACK's captured analog units (the pack
    // nirurack-outboard) in front of the suite's own effects. Without the
    // pack the rack passes the signal dry and the rest still works.
    Def {
        name: "VOCAL VINTAGE",
        category: "VOCALS",
        description:
            "Neve 1073 at line level into an LA-2A's colour, then presence and an even level",
        fx: &[
            rack("Vocal Vintage", &[]),
            f(
                "nirueq",
                "Vocal Presence",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 90.0)],
            ),
            f("nirucomp", "Clean Vocal Level", &[]),
        ],
        sends: &[(Return::Reverb, -16.0), (Return::Delay, -22.0)],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "VOCAL TUBE",
        category: "VOCALS",
        description: "UA 610 valve preamp into the Tube-Tech CL 1B's voice: warm and round, a hall",
        fx: &[
            rack("Vocal Tube", &[]),
            f(
                "nirueq",
                "Init",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 80.0)],
            ),
            f("nirucomp", "Clean Vocal Level", &[]),
        ],
        sends: &[(Return::Reverb, -14.0)],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "GUITAR 610",
        category: "GUITARS",
        description: "After NIRURIG: a UA 610 pushed and a silver face 1176's bite, mud tidied",
        fx: &[
            rack("Guitar 610", &[]),
            f(
                "nirueq",
                "Init",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 80.0),
                    ("lm_freq", 380.0),
                    ("lm_gain", -2.0),
                    ("lm_q", 1.2),
                ],
            ),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    Def {
        name: "BASS MOTOWN",
        category: "BASS",
        description: "A Motown DI into an 1176: round, forward bass, an even level",
        fx: &[rack("Bass Motown", &[]), f("nirucomp", "Bass Even", &[])],
        sends: &[],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "BASS 4-710",
        category: "BASS",
        description: "The UA 4-710D's P bass voice for weight and growl, low end held",
        fx: &[
            rack_units(
                &[("s1_drive", 2.0), ("s1_output", 5.0)],
                &[
                    ("s1_unit", "ua-4710d"),
                    ("s1_set", "ua-4710d--4-710d-p-bass"),
                ],
            ),
            f("nirueq", "Bass Weight", &[]),
            f("nirucomp", "Bass Even", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "KICK FATSO",
        category: "DRUMS",
        description: "Gated kick through the Fatso's kick setting: fat lows, a softened click",
        fx: &[
            f("nirugate", "Tight Industrial Kick", &[]),
            rack("Kick Fatso", &[("s1_output", 1.5)]),
            f("nirucomp", "Kick Punch", &[("output", -3.5)]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: Some(0.0),
    },
    Def {
        name: "DRUM BUS FATSO",
        category: "DRUMS",
        description: "For the drum bus: the Fatso's bus focus, then parallel crush blended in",
        fx: &[
            rack("Drum Bus Fatso", &[("s1_output", 1.0)]),
            f("nirucomp", "Parallel Drum Crush", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    Def {
        name: "KEYS SHELFORD",
        category: "SYNTHS AND PADS",
        description: "Keys and pads through the Shelford's red silk: open top, fuller lows",
        fx: &[
            f(
                "nirueq",
                "Init",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 60.0)],
            ),
            rack("Keys Shelford", &[]),
            f("nirucomp", "Pad Breathe", &[]),
        ],
        sends: &[(Return::Reverb, -14.0)],
        volume: Some(-1.0),
        pan: None,
    },
    Def {
        name: "DRONE IRON",
        category: "SYNTHS AND PADS",
        description: "Drones and dark beds: EISEN iron tape and a LOMO pre for weight, darkened",
        fx: &[
            f("nirueq", "Drone Darkener", &[]),
            rack_units(
                &[("s1_drive", 4.0), ("s1_output", -1.0), ("s2_mix", 50.0)],
                &[
                    ("s1_unit", "eisen"),
                    ("s1_set", "eisen--eisen-dbdspaudio-com-iron-transformer-ta"),
                    ("s2_unit", "lomo-up27"),
                    ("s2_set", "lomo-up27--30-gain"),
                ],
            ),
            f("nirucomp", "Drone Glue", &[]),
        ],
        sends: &[(Return::Reverb, -14.0)],
        volume: Some(-2.0),
        pan: None,
    },
    Def {
        name: "LO-FI CASSETTE",
        category: "SYNTHS AND PADS",
        description: "A Tascam 424 portastudio pushed, then an Onkyo deck: worn, dusty, narrow",
        fx: &[
            rack_units(
                &[("s1_output", -3.0), ("s2_output", -5.0)],
                &[
                    ("s1_unit", "tascam-424"),
                    ("s1_set", "tascam-424--tascam-424-dirty-preamp"),
                    ("s2_unit", "onkyo-cassette"),
                    ("s2_set", "onkyo-cassette--onkyotapesat-067-loudness-3-3db"),
                ],
            ),
            f(
                "nirueq",
                "Init",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 90.0),
                    ("highcut_slope", 2.0),
                    ("highcut_freq", 7000.0),
                ],
            ),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    Def {
        name: "MIX BUS SSL",
        category: "RETURNS AND BUSSES",
        description: "For a mix bus: the GSSL bus compressor's colour, then gentle bus glue",
        fx: &[rack("Mix Bus SSL", &[]), f("nirucomp", "Mix Bus Glue", &[])],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
    Def {
        name: "MIX BUS NEVE",
        category: "RETURNS AND BUSSES",
        description: "For a mix bus: a Neve bus transformer and the 5059's silk, a kiss of tape",
        fx: &[
            rack("Mix Bus Neve", &[]),
            f("nirutape", "Mix Bus Glue", &[]),
        ],
        sends: &[],
        volume: Some(0.0),
        pan: None,
    },
];

thread_local! {
    static FACTORY: std::cell::RefCell<Option<std::rc::Rc<Vec<StripPreset>>>> =
        const { std::cell::RefCell::new(None) };
}

/// The strips that ship with NIRUDAW (built once per thread).
pub fn factory() -> Vec<StripPreset> {
    FACTORY.with(|c| {
        let mut c = c.borrow_mut();
        c.get_or_insert_with(|| std::rc::Rc::new(build_factory()))
            .as_ref()
            .clone()
    })
}

fn build_factory() -> Vec<StripPreset> {
    DEFS.iter()
        .map(|d| StripPreset {
            name: d.name.into(),
            category: d.category.into(),
            description: d.description.into(),
            fx: d
                .fx
                .iter()
                .filter_map(|x| {
                    Some(TSlot {
                        plugin: x.plugin.into(),
                        state: state_with(x.plugin, x.preset, x.set, x.strings)?,
                        bypass: false,
                    })
                })
                .collect(),
            sends: d
                .sends
                .iter()
                .map(|(k, db)| StripSend {
                    to: k.plugin().0.into(),
                    kind: Some(*k),
                    level_db: *db,
                    pre: false,
                })
                .collect(),
            volume_db: d.volume,
            pan: d.pan,
            color: None,
            bus: d.name.ends_with(" BUS")
                || d.name.ends_with(" RETURN")
                || d.name.contains(" BUS "),
            factory: true,
        })
        .collect()
}

/// Factory strip `name` (any case).
pub fn find(name: &str) -> Option<StripPreset> {
    all()
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(name.trim()))
}

#[cfg(test)]
#[path = "strips_tests.rs"]
pub(crate) mod tests;
