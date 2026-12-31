//! 1.7.0 kit: MAKE KIT FROM TRACKS and NEW KIT FROM FOLDER.
//!
//! **MAKE KIT FROM TRACKS.** Drums programmed as one NIRUSAMPLE per
//! piece (a kick track, a snare track, a hat track, each with its own
//! clips) become one NIRUDRUMS track:
//!
//! - Every piece gets a General MIDI key from its track name, else from
//!   its sample's name (`assign_keys`): kick 36, snare 38, side stick and
//!   rim 37, rimshot 40, clap 39, closed hat 42, pedal hat 44, open hat
//!   46, crash 49, ride 51, china 52, ride bell 53, tambourine 54, splash
//!   55, cowbell 56, crash 2 57, the GM percussion names (shaker 70,
//!   conga 63 ...), and toms high to low on 48, 45, 43, 41 (five or six:
//!   50 and 47 too). A second kick goes to 35, a second snare to 40, a
//!   second crash to 57 and so on; anything else gets a free key from 60
//!   up (the GM percussion keys).
//! - Each piece is played once by its own NIRUSAMPLE, as the track has it
//!   (start, end, reverse, envelope, filter, effects, output), at full
//!   velocity and at the sample's own pitch, and written as a WAV in a kit
//!   folder in the project: `media/kits/NAME/` with `NAME.sfz`, which
//!   NIRUDRUMS loads. The track's fader and gain go into the region's
//!   `volume`, its pan into `pan` (NIRUDAW's stereo pan is a balance, as
//!   NIRUDRUMS' region pan on a stereo sample), a phase flip into the
//!   file. Velocity follows NIRUSAMPLE's Velocity amount through
//!   `amp_veltrack` (`veltrack_for`: exact at 0 % and 100 %, within about
//!   3 dB in between).
//! - NIRUDRUMS plays the kit's own map (Mapping: Kit), so every key plays
//!   its piece, with nothing added: no humanizing, no variation, no
//!   synthetic room, every channel in the middle, no look-ahead. A kit
//!   made of these hits therefore renders as the tracks did, hit for hit
//!   (the engine test). The pieces sit on NIRUDRUMS' own mixer channels
//!   (kick, snare, toms, hi-hat, ride, cymbals, percussion), whose faders
//!   are in its window; NIRUDAW does not route an instrument's extra
//!   outputs to tracks.
//! - The clips are merged (`merge_clips`): every played note of every
//!   track (loops written out, muted clips left out), each on its piece's
//!   key at the same time, length and velocity, in one clip per stretch
//!   where clips overlap. The rows are named after the samples.
//! - The old tracks are muted and put in a folder (KIT PARTS), so they
//!   can be heard again or deleted; the whole thing is one undo step.
//!
//! **NEW KIT FROM FOLDER.** A folder of drum samples (the sample panel's
//! folder, or a right click on a folder there) becomes a NIRUDRUMS track
//! with that folder as its kit, as NIRUDRUMS itself loads a WAV folder:
//! pieces by their names (a folder per piece works too), velocity layers
//! and round robins from the file names. A folder of at most 64 MB is
//! copied into `media/kits/` so the project keeps it; a bigger one is
//! used where it is. The rows are named after the files (`folder_rows`).
use crate::model::{Clip, ClipData, DrumView, MidiTake, Note, Project, Track, TrackKind};
use crate::ops::{Op, TrackField};
use std::path::{Path, PathBuf};

/// Where kit folders go in a project.
pub const KITS: &str = "media/kits";

/// The folder the old tracks go into.
pub const PARTS_FOLDER: &str = "KIT PARTS";

/// The kit track's name.
pub const KIT_TRACK: &str = "DRUM KIT";

/// A folder this big or smaller is copied into the project.
pub const COPY_LIMIT: u64 = 64 << 20;

/// The free keys pieces without a GM name get (the GM percussion keys
/// first, then the rest of the drum range, then above).
fn free_keys() -> impl Iterator<Item = u8> {
    (60..=81u8).chain(35..=59).chain(82..=127).chain(0..=34)
}

/// The keys of toms, high to low, for one to six toms.
fn tom_keys(n: usize) -> &'static [u8] {
    match n {
        0 => &[],
        1 => &[48],
        2 => &[48, 45],
        3 => &[48, 45, 43],
        4 => &[48, 45, 43, 41],
        5 => &[50, 48, 45, 43, 41],
        _ => &[50, 48, 47, 45, 43, 41],
    }
}

/// What a name says a piece is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guess {
    /// A key, and the keys to try when it is taken.
    Key(u8, &'static [u8]),
    /// A tom: its order (floor, number, high/mid/low), high first.
    Tom((u8, u32, u8)),
}

fn words(name: &str) -> Vec<String> {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The GM key a name asks for (None: no drum name in it).
pub fn guess(name: &str) -> Option<Guess> {
    use nirudrums::kit::*;
    let ws = words(name);
    let has = |k: &[&str]| ws.iter().any(|w| k.contains(&w.as_str()));
    // GM percussion beyond NIRUDRUMS' pieces.
    for (keys, key, alt) in [
        (&["shaker", "shake", "maraca", "maracas"][..], 70u8, &[][..]),
        (&["conga", "congas"], 63, &[62, 64]),
        (&["bongo", "bongos"], 60, &[61]),
        (&["timbale", "timbales"], 65, &[66]),
        (&["agogo"], 67, &[68]),
        (&["cabasa"], 69, &[]),
        (&["whistle"], 71, &[72]),
        (&["guiro"], 73, &[74]),
        (&["clave", "claves"], 75, &[]),
        (&["woodblock", "block", "wood"], 76, &[77]),
        (&["cuica"], 78, &[79]),
        (&["triangle", "tri"], 81, &[80]),
        (&["vibraslap", "vibra"], 58, &[]),
    ] {
        if has(keys) {
            return Some(Guess::Key(key, alt));
        }
    }
    // A rim alone is the rim click (a rimshot is the snare's rim).
    if has(&["rim", "rims"]) && !has(&["shot", "rimshot", "ride"]) {
        return Some(Guess::Key(37, &[40]));
    }
    if has(&["perc", "percussion", "fx", "noise"]) && art_from_name(name).is_none() {
        return None;
    }
    let art = art_from_name(name)?;
    Some(match art {
        KICK => Guess::Key(36, &[35]),
        SNARE => Guess::Key(38, &[40]),
        SNARE_RIM => Guess::Key(40, &[37]),
        SNARE_STICK => Guess::Key(37, &[40]),
        TOM1..=TOM4 => Guess::Tom(tom_rank(name).unwrap_or((0, 0, 1))),
        HAT_CLOSED | HAT_TIGHT => Guess::Key(42, &[44, 22]),
        HAT_HALF => Guess::Key(46, &[23]),
        HAT_OPEN => Guess::Key(46, &[23]),
        HAT_PEDAL => Guess::Key(44, &[42]),
        HAT_SPLASH => Guess::Key(44, &[21]),
        RIDE => Guess::Key(51, &[59, 53]),
        RIDE_BELL => Guess::Key(53, &[51]),
        RIDE_EDGE => Guess::Key(59, &[51]),
        CRASH1 => Guess::Key(49, &[57, 55, 52]),
        CRASH2 => Guess::Key(57, &[49, 55, 52]),
        CHINA => Guess::Key(52, &[57]),
        SPLASH => Guess::Key(55, &[57]),
        TAMBOURINE => Guess::Key(54, &[]),
        COWBELL => Guess::Key(56, &[]),
        CLAP => Guess::Key(39, &[]),
        _ => return None,
    })
}

/// The GM key NIRUDRUMS' GM map plays an articulation on first (kick
/// 36, toms 48, 45, 43, 41).
pub fn art_key(a: u8) -> u8 {
    use nirudrums::kit::*;
    match a {
        TOM1 => 48,
        TOM2 => 45,
        TOM3 => 43,
        TOM4 => 41,
        _ => match guess(ART_NAMES.get(a as usize).copied().unwrap_or("")) {
            Some(Guess::Key(k, _)) => k,
            _ => nirudrums::mapping::GM
                .iter()
                .find(|(k, t)| *k >= 35 && *t == nirudrums::mapping::Target::Art(a))
                .map(|(k, _)| *k)
                .unwrap_or(60),
        },
    }
}

/// The key of every piece, (track name, sample name) each, in order: the
/// track's name first, else the sample's; a key is never given twice.
pub fn assign_keys(pieces: &[(String, String)]) -> Vec<u8> {
    let guesses: Vec<Option<Guess>> = pieces
        .iter()
        .map(|(t, s)| guess(t).or_else(|| guess(s)))
        .collect();
    let mut keys: Vec<Option<u8>> = vec![None; pieces.len()];
    let mut used = [false; 128];
    // Toms first, so a second snare never takes a tom's key.
    let mut toms: Vec<(usize, (u8, u32, u8))> = guesses
        .iter()
        .enumerate()
        .filter_map(|(i, g)| match g {
            Some(Guess::Tom(r)) => Some((i, *r)),
            _ => None,
        })
        .collect();
    toms.sort_by_key(|(i, r)| (r.0, r.1, r.2, *i));
    let tk = tom_keys(toms.len().min(6));
    for (n, (i, _)) in toms.iter().enumerate() {
        if let Some(&k) = tk.get(n) {
            keys[*i] = Some(k);
            used[k as usize] = true;
        }
    }
    for (i, g) in guesses.iter().enumerate() {
        if let Some(Guess::Key(k, alt)) = g {
            if let Some(&k) = std::iter::once(k)
                .chain(alt.iter())
                .find(|k| !used[**k as usize])
            {
                keys[i] = Some(k);
                used[k as usize] = true;
            }
        }
    }
    let mut free = free_keys();
    keys.iter()
        .map(|k| {
            k.unwrap_or_else(|| {
                let k = free.by_ref().find(|k| !used[*k as usize]).unwrap_or(127);
                used[k as usize] = true;
                k
            })
        })
        .collect()
}

/// A row name from a sample's file name: "Big_kick-02.wav" is
/// "BIG KICK 02" (as the drum grid names a NIRUSAMPLE row).
pub fn row_name(stem: &str) -> String {
    let s: String = stem.replace(['_', '-'], " ").to_uppercase();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ------------------------------------------------------------- tracks

/// A NIRUSAMPLE track that can be a piece of a kit: its sample's path.
/// Classic mode only (granular clouds and slices are not one hit), not
/// frozen, with a sample.
pub fn piece_sample(t: &Track) -> Option<PathBuf> {
    let s = t.instrument.as_ref().filter(|s| s.plugin == "nirusample")?;
    if t.kind != TrackKind::Instrument || t.frozen.is_some() {
        return None;
    }
    let mode = crate::model::state_param(&s.state, "mode").unwrap_or("Classic");
    if mode != "Classic" {
        return None;
    }
    let path = string_slot(&s.state, "sample")?;
    (!path.trim().is_empty()).then(|| PathBuf::from(path))
}

/// A text slot of a plugin state (`string.KEY = "VALUE"`), unquoted.
pub fn string_slot(state: &str, key: &str) -> Option<String> {
    let want = format!("string.{key}");
    state.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == want).then(|| unquote(v.trim()))
    })
}

fn unquote(v: &str) -> String {
    let Some(inner) = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')) else {
        return v.to_string();
    };
    let mut out = String::new();
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `state` with text slot `key` set to `value` (added after the header
/// line when the state has no such slot).
pub fn set_string(state: &str, key: &str, value: &str) -> String {
    let head = format!("string.{key} = ");
    let line = format!("{head}{}", quote(value));
    let mut lines: Vec<String> = state.lines().map(str::to_string).collect();
    match lines.iter().position(|l| {
        l.split_once('=')
            .is_some_and(|(k, _)| k.trim() == format!("string.{key}"))
    }) {
        Some(i) => lines[i] = line,
        None => {
            let at = lines
                .iter()
                .position(|l| l.trim_start().starts_with('['))
                .unwrap_or(lines.len());
            lines.insert(at, line);
        }
    }
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

/// The notes of tracks `parts` (track, key) as they play, merged: every
/// note on its track's key at the same time, length and velocity, one
/// clip per stretch of time where clips overlap. Muted clips are left
/// out; looped clips are written out; a note never outlasts its clip.
pub fn merge_clips(p: &Project, parts: &[(u32, u8)]) -> Vec<Clip> {
    // (start, end, notes in absolute beats)
    let mut spans: Vec<(f64, f64, Vec<Note>)> = Vec::new();
    for &(id, key) in parts {
        let Some(t) = p.track(id) else { continue };
        for c in &t.clips {
            let ClipData::Midi { len, .. } = &c.data else {
                continue;
            };
            if c.mute || *len <= 1e-9 {
                continue;
            }
            let Some(take) = c.played_midi() else {
                continue;
            };
            let notes = take
                .notes
                .iter()
                .filter(|n| n.0 >= 0.0 && n.0 < *len - 1e-9)
                .map(|n| Note(c.start + n.0, n.1.min(*len - n.0), key, n.3, n.4))
                .collect();
            spans.push((c.start, c.start + *len, notes));
        }
    }
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Clip> = Vec::new();
    let mut cur: Option<(f64, f64, Vec<Note>)> = None;
    for (s, e, notes) in spans {
        match cur.as_mut() {
            Some(c) if s < c.1 - 1e-9 => {
                c.1 = c.1.max(e);
                c.2.extend(notes);
            }
            _ => {
                if let Some(c) = cur.take() {
                    out.push(island(c));
                }
                cur = Some((s, e, notes));
            }
        }
    }
    if let Some(c) = cur {
        out.push(island(c));
    }
    out
}

fn island((start, end, notes): (f64, f64, Vec<Note>)) -> Clip {
    let mut take = MidiTake {
        notes: notes
            .into_iter()
            .map(|n| Note(n.0 - start, n.1, n.2, n.3, n.4))
            .collect(),
        cc: Vec::new(),
    };
    take.sort();
    Clip {
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: end - start,
            takes: vec![take],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    }
}

// ----------------------------------------------------------------- kit

/// NIRUDRUMS' `amp_veltrack` (percent) for NIRUSAMPLE's Velocity amount
/// `sens` (0..1). NIRUSAMPLE plays a hit at `1 - s + s v^2`; NIRUDRUMS
/// (Dynamics 60 %) at `v^(2 t)`. `t` is fitted in dB over v 0.1..1:
/// exact at 0 and 1.
pub fn veltrack_for(sens: f32) -> f32 {
    let s = sens.clamp(0.0, 1.0) as f64;
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for i in 0..=90 {
        let v = 0.1 + i as f64 * 0.01;
        let x = v.ln();
        let y = (1.0 - s + s * v * v).ln();
        num += x * y;
        den += x * x;
    }
    ((num / den / 2.0).clamp(0.0, 1.0) * 100.0) as f32
}

/// One piece of a kit file.
#[derive(Clone, Debug, PartialEq)]
pub struct KitPiece {
    pub key: u8,
    /// The WAV's name in the kit folder.
    pub file: String,
    /// The row and instrument name.
    pub label: String,
    /// Region volume (dB) and pan (-1..1).
    pub volume_db: f32,
    pub pan: f32,
    /// `amp_veltrack` (percent).
    pub veltrack: f32,
}

/// No characters that would end an SFZ value.
fn sfz_safe(s: &str) -> String {
    s.replace("//", "/")
        .chars()
        .map(|c| {
            if matches!(c, '=' | '<' | '>' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// The kit's SFZ text: one region per piece on its own key.
pub fn sfz_text(name: &str, pieces: &[KitPiece]) -> String {
    let mut s = format!(
        "// {} made by NIRUDAW from {} tracks (MAKE KIT FROM TRACKS).\n\
         // Each sample is its track's NIRUSAMPLE played once at full velocity.\n\n<control>\n\n<group>\n",
        sfz_safe(name),
        pieces.len()
    );
    for p in pieces {
        s.push_str(&format!(
            "<region> sample={} key={} region_label={} volume={:.3} pan={:.2} amp_veltrack={:.1}\n",
            sfz_safe(&p.file),
            p.key,
            sfz_safe(&p.label),
            p.volume_db.clamp(-144.0, 12.0),
            (p.pan * 100.0).clamp(-100.0, 100.0),
            p.veltrack.clamp(0.0, 100.0),
        ));
    }
    s
}

/// A file or folder name from a label: "36-big-kick".
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "kit".into()
    } else {
        out.chars().take(40).collect()
    }
}

/// A new kit folder in the project `dir`: `media/kits/BASE`, or with
/// -2, -3 ... when that is there already. Returns (relative, absolute).
pub fn new_kit_dir(dir: &Path, base: &str) -> (String, PathBuf) {
    let base = slug(base);
    let mut k = 1;
    loop {
        let name = if k == 1 {
            base.clone()
        } else {
            format!("{base}-{k}")
        };
        let rel = format!("{KITS}/{name}");
        let abs = dir.join(&rel);
        if !abs.exists() {
            return (rel, abs);
        }
        k += 1;
    }
}

/// NIRUDRUMS playing kit `kit` (a file or a folder) with its defaults.
pub fn drums_state(kit: &Path) -> Option<String> {
    let e = crate::plugins::find("nirudrums")?;
    Some(set_string(
        &e.default_state(),
        "kit",
        &kit.to_string_lossy(),
    ))
}

/// NIRUDRUMS playing a kit made from tracks: its own map (Mapping:
/// Kit), nothing added (no humanizing, variation, synthetic room or
/// look-ahead), every channel in the middle.
pub fn made_kit_state(kit: &Path) -> Option<String> {
    use nirudrums::params::*;
    let e = crate::plugins::find("nirudrums")?;
    let state = drums_state(kit)?;
    Some(e.with_values(&state, |v| {
        let mut v = v.to_vec();
        let mut set = |i: usize, x: f32| {
            if let Some(s) = v.get_mut(i) {
                *s = x;
            }
        };
        set(HUMANIZE, 0.0);
        set(VARIATION, 0.0);
        set(LOOKAHEAD, 0.0);
        set(MAPPING, nirudrums::mapping::KIT_MAP as f32);
        for p in 0..PIECES {
            set(piece_param(p, P_ROOM), 0.0);
        }
        for b in 0..BUSES {
            set(bus_param(b, B_PAN), 0.0);
        }
        v
    }))
}

/// A NIRUSAMPLE state's plain parameter values.
fn values_of(state: &str) -> Option<Vec<f32>> {
    let e = crate::plugins::find("nirusample")?;
    let mut out = None;
    e.with_values(state, |v| {
        out = Some(v.to_vec());
        v.to_vec()
    });
    out
}

/// The longest a piece is (seconds), and the longest it is held.
const MAX_SECS: f32 = 30.0;
const HOLD_SECS: f32 = 10.0;

/// NIRUSAMPLE (`state`) played once at full velocity at the sample's own
/// pitch at `rate`: its whole sound, effects and tail included, until it
/// is silent (-120 dB). Stereo.
pub fn render_hit(state: &str, rate: f32) -> Result<[Vec<f32>; 2], String> {
    use niruaudio::plugin::{Note as PNote, NoteKind, Transport};
    use nirusample::params as sp;
    let e = crate::plugins::find("nirusample").ok_or("NIRUSAMPLE is not built in")?;
    let v = values_of(state).ok_or("no NIRUSAMPLE state")?;
    let trigger = v.get(sp::TRIGGER).copied().unwrap_or(0.0).round() as usize;
    let root = v
        .get(sp::ROOT)
        .copied()
        .unwrap_or(60.0)
        .round()
        .clamp(0.0, 127.0) as u8;
    // The Drum trigger plays its own pitch on any key; the others on the
    // root key.
    let key = if trigger == sp::T_DRUM { 60 } else { root };
    const BLOCK: usize = 512;
    let mut slot = e.instantiate(state, rate, BLOCK);
    let lat = slot.latency() as usize;
    let tr = Transport {
        offline: true,
        playing: true,
        tempo: 120.0,
        ..Default::default()
    };
    let mut out = [Vec::new(), Vec::new()];
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    // A moment of silence first, so its level and filters are where a
    // playing track has them (they glide from their defaults).
    for _ in 0..((0.25 * rate) as usize).div_ceil(BLOCK) {
        l.fill(0.0);
        r.fill(0.0);
        slot.process(&mut l, &mut r, &[], tr, &[]);
    }
    let max = (MAX_SECS * rate) as usize + lat;
    let hold = (HOLD_SECS * rate) as usize;
    let mut quiet = 0usize;
    let mut at = 0usize;
    let mut released = trigger != sp::T_KEYS;
    while at < max {
        l.fill(0.0);
        r.fill(0.0);
        let mut notes: Vec<PNote> = Vec::new();
        if at == 0 {
            notes.push(PNote {
                offset: 0,
                kind: NoteKind::On { key, velocity: 1.0 },
                channel: 0,
            });
        }
        // Keys: held until it ends by itself, at most HOLD_SECS.
        if !released && at >= hold {
            notes.push(PNote {
                offset: 0,
                kind: NoteKind::Off { key, velocity: 0.0 },
                channel: 0,
            });
            released = true;
        }
        slot.process(&mut l, &mut r, &notes, tr, &[]);
        out[0].extend_from_slice(&l);
        out[1].extend_from_slice(&r);
        at += BLOCK;
        let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
        if peak < 1e-6 && at > lat + BLOCK {
            quiet += 1;
            // About a quarter of a second of silence: done (a reverb's
            // tail is never that quiet before it ends).
            if quiet * BLOCK >= (rate * 0.25) as usize {
                break;
            }
        } else {
            quiet = 0;
        }
    }
    // Without the plugin's latency, without the silence at the end.
    for c in out.iter_mut() {
        c.drain(..lat.min(c.len()));
    }
    let end = (0..out[0].len())
        .rev()
        .find(|&i| out[0][i].abs() > 1e-6 || out[1][i].abs() > 1e-6)
        .map(|i| i + 1)
        .unwrap_or(0);
    if end == 0 {
        return Err("it makes no sound".into());
    }
    for c in out.iter_mut() {
        c.truncate(end);
    }
    Ok(out)
}

/// One piece as MAKE KIT FROM TRACKS takes it from its track.
#[derive(Clone, Debug)]
pub struct Source {
    pub track: u32,
    pub name: String,
    pub sample: PathBuf,
    /// The NIRUSAMPLE state (as it plays now).
    pub state: String,
    pub volume_db: f32,
    pub pan: f32,
    pub phase: bool,
}

impl Source {
    pub fn of(t: &Track) -> Option<Source> {
        let sample = piece_sample(t)?;
        Some(Source {
            track: t.id,
            name: t.name.clone(),
            sample,
            state: t.instrument.as_ref()?.state.clone(),
            volume_db: t.volume_db + t.gain_db,
            pan: t.pan,
            phase: t.phase,
        })
    }

    fn stem(&self) -> String {
        self.sample
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// A kit written to disk: the SFZ (absolute) and its pieces.
#[derive(Clone, Debug)]
pub struct Written {
    pub sfz: PathBuf,
    pub rel: String,
    pub pieces: Vec<KitPiece>,
    /// Pieces that could not be played (name, why).
    pub failed: Vec<(String, String)>,
    /// The tracks that are in the kit, with their keys.
    pub parts: Vec<(u32, u8)>,
}

/// Play every source once and write the kit folder in project `dir`
/// (`media/kits/drum-kit`, its WAVs and `drum-kit.sfz`).
pub fn write_kit(dir: &Path, sources: &[Source], rate: f32) -> Result<Written, String> {
    let names: Vec<(String, String)> = sources.iter().map(|s| (s.name.clone(), s.stem())).collect();
    let keys = assign_keys(&names);
    let (rel, abs) = new_kit_dir(dir, "drum kit");
    std::fs::create_dir_all(&abs).map_err(|e| format!("{}: {e}", abs.display()))?;
    let mut w = Written {
        sfz: PathBuf::new(),
        rel: rel.clone(),
        pieces: Vec::new(),
        failed: Vec::new(),
        parts: Vec::new(),
    };
    for (s, &key) in sources.iter().zip(&keys) {
        let label = {
            let n = row_name(&s.stem());
            if n.is_empty() {
                row_name(&s.name)
            } else {
                n
            }
        };
        let mut audio = match render_hit(&s.state, rate) {
            Ok(a) => a,
            Err(e) => {
                w.failed.push((s.name.clone(), e));
                continue;
            }
        };
        if s.phase {
            for x in audio.iter_mut().flatten() {
                *x = -*x;
            }
        }
        let file = format!("{key:03}-{}.wav", slug(&label));
        let refs: Vec<&[f32]> = audio.iter().map(|c| c.as_slice()).collect();
        crate::engine::media::write_wav_f32(&abs.join(&file), rate.round() as u32, &refs)?;
        let sens = values_of(&s.state)
            .and_then(|v| v.get(nirusample::params::VELOCITY).copied())
            .unwrap_or(60.0)
            * 0.01;
        w.pieces.push(KitPiece {
            key,
            file,
            label,
            volume_db: s.volume_db,
            pan: s.pan,
            veltrack: veltrack_for(sens),
        });
        w.parts.push((s.track, key));
    }
    if w.pieces.is_empty() {
        let _ = std::fs::remove_dir_all(&abs);
        return Err(w
            .failed
            .first()
            .map(|(n, e)| format!("{n}: {e}"))
            .unwrap_or_else(|| "no pieces".into()));
    }
    let name = abs
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "drum-kit".into());
    w.sfz = abs.join(format!("{name}.sfz"));
    std::fs::write(&w.sfz, sfz_text(&name, &w.pieces))
        .map_err(|e| format!("{}: {e}", w.sfz.display()))?;
    Ok(w)
}

/// A free track name like `base` ("DRUM KIT", "DRUM KIT 2" ...).
fn free_name(p: &Project, base: &str) -> String {
    let taken = |n: &str| p.tracks.iter().any(|t| t.name == n);
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|k| format!("{base} {k}"))
        .find(|n| !taken(n))
        .unwrap_or_else(|| base.to_string())
}

/// The ids a batch's AddTrack and NewFolder give out, found by applying
/// it to a copy of the project.
fn new_ids(before: &Project, after: &Project) -> Vec<u32> {
    after
        .tracks
        .iter()
        .map(|t| t.id)
        .filter(|id| before.track(*id).is_none())
        .collect()
}

/// The one undo step of MAKE KIT FROM TRACKS for kit `w` (written from
/// tracks `w.parts`): the NIRUDRUMS track where the first of them was,
/// its kit, row names, merged clips and output; the old tracks muted in
/// a folder.
pub fn kit_ops(p: &Project, w: &Written) -> Result<Op, String> {
    let ids: Vec<u32> = w.parts.iter().map(|x| x.0).collect();
    let first = p
        .tracks
        .iter()
        .position(|t| ids.contains(&t.id))
        .ok_or("the tracks are gone")?;
    let mut sim = p.clone();
    let add = Op::AddTrack {
        kind: TrackKind::Instrument,
        name: free_name(p, KIT_TRACK),
        plugin: Some("nirudrums".into()),
        index: Some(first),
    };
    crate::ops::apply(&mut sim, &add)?;
    let kid = *new_ids(p, &sim).first().ok_or("no new track")?;
    let slot = sim
        .track(kid)
        .and_then(|t| t.instrument.as_ref())
        .map(|s| s.id)
        .ok_or("no instrument")?;
    let state = made_kit_state(&w.sfz).ok_or("NIRUDRUMS is not built in")?;
    let mut ops = vec![add, Op::SetSlotState { id: slot, state }];
    let drum = DrumView {
        names: w.pieces.iter().map(|x| (x.key, x.label.clone())).collect(),
        ..Default::default()
    };
    ops.push(Op::SetTrack {
        id: kid,
        field: TrackField::Drum(drum),
    });
    // Where they all played (a bus), the kit plays too.
    let outs: Vec<Option<u32>> = ids
        .iter()
        .filter_map(|id| p.track(*id))
        .map(|t| t.output.filter(|o| Some(*o) != t.x.parent))
        .collect();
    if let Some(Some(o)) = outs.first().copied() {
        if outs.iter().all(|x| *x == Some(o)) {
            ops.push(Op::SetTrack {
                id: kid,
                field: TrackField::Output(Some(o)),
            });
        }
    }
    for clip in merge_clips(p, &w.parts) {
        ops.push(Op::AddClip { track: kid, clip });
    }
    for id in &ids {
        ops.push(Op::SetTrack {
            id: *id,
            field: TrackField::Mute(true),
        });
    }
    for op in &ops[1..] {
        crate::ops::apply(&mut sim, op)?;
    }
    // Into a folder of their own, closed (only when that works out:
    // muted they are out of the way anyway).
    let before = sim.clone();
    let roots: Vec<u32> = sim
        .tracks
        .iter()
        .map(|t| t.id)
        .filter(|id| ids.contains(id))
        .filter(|id| !sim.ancestors(*id).iter().any(|a| ids.contains(a)))
        .collect();
    let folder = Op::NewFolder {
        ids: roots,
        name: PARTS_FOLDER.into(),
        index: None,
    };
    if crate::ops::apply(&mut sim, &folder).is_ok() {
        if let Some(fid) = new_ids(&before, &sim).first().copied() {
            ops.push(folder);
            ops.push(Op::SetTrack {
                id: fid,
                field: TrackField::Collapsed(true),
            });
        }
    }
    Ok(Op::Batch { ops })
}

// ------------------------------------------------------------- folders

/// The rows a WAV folder kit plays (key, name), as NIRUDRUMS loads it
/// with its GM map: pieces by name, toms in order.
pub fn folder_rows(dir: &Path) -> Vec<(u8, String)> {
    use nirudrums::formats;
    let Some((formats::Kind::Folder, p)) = formats::detect(dir) else {
        return Vec::new();
    };
    let Ok(mut d) = formats::folder(&p) else {
        return Vec::new();
    };
    nirudrums::kit::order_toms(&mut d.kit.instruments);
    let mut taken = [false; nirudrums::kit::ART_COUNT];
    let mut rows: Vec<(u8, String)> = Vec::new();
    for ins in &d.kit.instruments {
        let Some(mut a) = ins.art else { continue };
        if taken[a as usize] {
            // As NIRUDRUMS: a second crash is Crash 2, a second ride the
            // edge; others are not played.
            a = match a {
                nirudrums::kit::CRASH1 if !taken[nirudrums::kit::CRASH2 as usize] => {
                    nirudrums::kit::CRASH2
                }
                nirudrums::kit::RIDE if !taken[nirudrums::kit::RIDE_EDGE as usize] => {
                    nirudrums::kit::RIDE_EDGE
                }
                _ => continue,
            };
        }
        taken[a as usize] = true;
        let key = art_key(a);
        if !rows.iter().any(|r| r.0 == key) {
            rows.push((key, row_name(&ins.name)));
        }
    }
    rows.sort();
    rows
}

/// The audio files of a WAV folder kit (two folder levels deep, as
/// NIRUDRUMS reads it) and their size.
fn kit_files(dir: &Path) -> (Vec<PathBuf>, u64) {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, bytes: &mut u64) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut es: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        es.sort();
        for p in es {
            let hidden = p
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if hidden {
                continue;
            }
            if p.is_dir() && depth < 2 {
                walk(&p, depth + 1, out, bytes);
            } else if p.is_file() && nirudrums::formats::is_audio(&p) {
                *bytes += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                out.push(p);
            }
        }
    }
    let mut v = Vec::new();
    let mut b = 0;
    walk(dir, 0, &mut v, &mut b);
    (v, b)
}

/// What NEW KIT FROM FOLDER uses as the kit: a WAV folder of at most
/// `COPY_LIMIT` outside the project is copied into `media/kits/NAME`
/// (its audio files, in their folders); anything else (a bigger folder,
/// an SFZ, Hydrogen or DrumGizmo kit, a folder in the project) is used
/// where it is. Returns the kit path and whether it was copied.
pub fn folder_kit(project: &Path, dir: &Path) -> Result<(PathBuf, bool), String> {
    use nirudrums::formats;
    let (kind, _) = formats::detect(dir).ok_or("no drum samples (WAV or FLAC) there")?;
    let d = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf());
    let src = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    if kind != formats::Kind::Folder || src.starts_with(&d) {
        return Ok((dir.to_path_buf(), false));
    }
    let (files, bytes) = kit_files(&src);
    if files.is_empty() {
        return Err("no WAV or FLAC files in the folder".into());
    }
    if bytes > COPY_LIMIT {
        return Ok((dir.to_path_buf(), false));
    }
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "kit".into());
    let (_, to) = new_kit_dir(project, &name);
    // The copy keeps the folder's name (NIRUDRUMS names the kit after it).
    for f in &files {
        let rel = f.strip_prefix(&src).unwrap_or(f);
        let dst = to.join(rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::copy(f, &dst).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    Ok((to, true))
}

/// The one undo step of NEW KIT FROM FOLDER: a NIRUDRUMS track named
/// after the folder at `index` (None: after the last track), playing
/// `kit`, its rows named after the files of `rows_from`.
pub fn folder_ops(
    p: &Project,
    kit: &Path,
    rows_from: &Path,
    index: Option<usize>,
) -> Result<Op, String> {
    let name: String = rows_from
        .file_name()
        .map(|n| row_name(&n.to_string_lossy()))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| KIT_TRACK.into())
        .chars()
        .take(24)
        .collect();
    let mut sim = p.clone();
    let add = Op::AddTrack {
        kind: TrackKind::Instrument,
        name: free_name(p, &name),
        plugin: Some("nirudrums".into()),
        index,
    };
    crate::ops::apply(&mut sim, &add)?;
    let kid = *new_ids(p, &sim).first().ok_or("no new track")?;
    let slot = sim
        .track(kid)
        .and_then(|t| t.instrument.as_ref())
        .map(|s| s.id)
        .ok_or("no instrument")?;
    let state = drums_state(kit).ok_or("NIRUDRUMS is not built in")?;
    let mut ops = vec![add, Op::SetSlotState { id: slot, state }];
    let rows = folder_rows(kit);
    if !rows.is_empty() {
        ops.push(Op::SetTrack {
            id: kid,
            field: TrackField::Drum(DrumView {
                names: rows.into_iter().collect(),
                ..Default::default()
            }),
        });
    }
    Ok(Op::Batch { ops })
}

// 1.16 drumlayers
pub mod totracks;
// 1.16 drums2
pub mod bake;
pub mod outputs;

#[cfg(test)]
mod tests;
