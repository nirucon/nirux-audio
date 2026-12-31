//! NIRUDRUMS 2.0: kits of NIRU-DS drum packs (docs/DRUMPACK.md v1.1).
//!
//! A kit is a `KitSpec`: one row per drum, each naming its pack (relative
//! to the sample root) and its piece, the keys of its articulations, its
//! mic layer levels and its own level, tune, pan and velocity curve. A
//! kit starts from a pack's kit map (or its AUTO KIT) in a character; any
//! drum can then be swapped for a piece of any pack, so one kit may hold a
//! kick of one pack and a snare of another. The spec is saved with the
//! project (text slot `kitspec`) and in the user's kit library
//! (`~/.local/share/nirux-audio/kits/NAME.toml`), never in a pack.
//!
//! `desc` turns a spec into the loader's `Desc`: every hit is one sample
//! whose channels are its close file and the files of its mic layers
//! (each at its level on the Room, Crushed or Far channel), so the hits of
//! one drum keep their pack's layers, round robins, articulations and
//! mics. Only what the kit plays is read; a mic layer that is off is not
//! read at all.
use crate::formats::{file_channels, kit_chan, mic_bus, Desc, Spec};
use crate::kit::*;
use crate::kit::{mic_field, TRIM_FIELDS};
use niruaudio::drumpack::{self as dp, DrumPack, Val};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `KitData::format` of a NIRU-DS kit.
pub const FORMAT: &str = "NIRU-DS";

/// The kit map name of a pack without maps.
pub const AUTO_KIT: &str = "AUTO KIT";

/// One drum of a kit.
#[derive(Clone, Debug, PartialEq)]
pub struct SpecPiece {
    /// The pack, as `drumpack::pack_ref` writes it.
    pub pack: String,
    /// The piece id in that pack (`KICK_Grim24`, `SNARE_Oak_RAW`, `HAT`).
    pub piece: String,
    /// The keys of its articulations (`("Closed", [42])`; one
    /// articulation: `("", [36])`).
    pub keys: Vec<(String, Vec<u8>)>,
    /// Its role (kick, snare, hihat, ride, toms, cymbals, perc): what it
    /// stays when it is swapped.
    pub role: String,
    /// MATCH LEVEL: the loudness (dB, the hardest layer) it is brought
    /// to; None: its own.
    pub match_db: Option<f32>,
    /// Its level (dB), tune (semitones), pan (-1 left .. 1 right, the
    /// drummer's view) and velocity curve (-1 softer .. 1 harder).
    pub level_db: f32,
    pub tune: f32,
    pub pan: f32,
    pub curve: f32,
    /// Mic layers by name or folder: Some(dB) or None (off, not loaded).
    /// A layer not named plays at the pack's default.
    pub mics: Vec<(String, Option<f32>)>,
}

impl SpecPiece {
    pub fn new(pack: &str, piece: &str, role: &str) -> SpecPiece {
        SpecPiece {
            pack: pack.to_string(),
            piece: piece.to_string(),
            keys: Vec::new(),
            role: role.to_string(),
            match_db: None,
            level_db: 0.0,
            tune: 0.0,
            pan: 0.0,
            curve: 0.0,
            mics: Vec::new(),
        }
    }
    /// The lowest key it plays (for ordering toms).
    pub fn first_key(&self) -> Option<u8> {
        self.keys.iter().flat_map(|(_, k)| k.iter().copied()).min()
    }
    /// The level of mic layer `m` this drum asks for: Some(Some(dB)),
    /// Some(None) off, None not said.
    pub fn mic(&self, m: &dp::MicLayer) -> Option<Option<f32>> {
        self.mics
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&m.name) || n.eq_ignore_ascii_case(&m.folder))
            .map(|x| x.1)
    }
}

/// A kit: its name and its drums.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KitSpec {
    pub name: String,
    pub pieces: Vec<SpecPiece>,
}

fn keys_text(k: &[(String, Vec<u8>)]) -> String {
    k.iter()
        .map(|(a, ks)| {
            let ks: Vec<String> = ks.iter().map(|x| x.to_string()).collect();
            format!("\"{a}={}\"", ks.join("+"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

impl KitSpec {
    /// The kit as TOML (the library file and the `kitspec` text slot).
    pub fn text(&self) -> String {
        let mut o = format!("# NIRUDRUMS kit\nname = \"{}\"\n", esc(&self.name));
        for p in &self.pieces {
            o.push_str("\n[[piece]]\n");
            o.push_str(&format!("pack = \"{}\"\n", esc(&p.pack)));
            o.push_str(&format!("piece = \"{}\"\n", esc(&p.piece)));
            o.push_str(&format!("role = \"{}\"\n", esc(&p.role)));
            o.push_str(&format!("keys = [{}]\n", keys_text(&p.keys)));
            if let Some(m) = p.match_db {
                o.push_str(&format!("match = {m:.2}\n"));
            }
            for (k, v) in [
                ("level", p.level_db),
                ("tune", p.tune),
                ("pan", p.pan),
                ("curve", p.curve),
            ] {
                if v != 0.0 {
                    o.push_str(&format!("{k} = {v:.3}\n"));
                }
            }
            if !p.mics.is_empty() {
                let m: Vec<String> = p
                    .mics
                    .iter()
                    .map(|(n, db)| match db {
                        Some(x) => format!("\"{}={x:.1}\"", esc(n)),
                        None => format!("\"{}=off\"", esc(n)),
                    })
                    .collect();
                o.push_str(&format!("mics = [{}]\n", m.join(", ")));
            }
        }
        o
    }

    pub fn parse(text: &str) -> KitSpec {
        let mut k = KitSpec::default();
        let mut cur: Option<SpecPiece> = None;
        for raw in text.lines() {
            let line = dp::strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if line == "[[piece]]" {
                if let Some(p) = cur.take() {
                    k.pieces.push(p);
                }
                cur = Some(SpecPiece::new("", "", "perc"));
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                continue;
            };
            let (key, val) = (key.trim(), dp::parse_val(val));
            let s = |v: &Option<Val>| match v {
                Some(Val::Str(s)) => s.clone(),
                _ => String::new(),
            };
            let n = |v: &Option<Val>| match v {
                Some(Val::Num(x)) => *x as f32,
                _ => 0.0,
            };
            let list = |v: &Option<Val>| -> Vec<String> {
                match v {
                    Some(Val::List(l)) => l
                        .iter()
                        .filter_map(|x| match x {
                            Val::Str(s) => Some(s.clone()),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                }
            };
            match (&mut cur, key) {
                (None, "name") => k.name = s(&val),
                (Some(p), "pack") => p.pack = s(&val),
                (Some(p), "piece") => p.piece = s(&val),
                (Some(p), "role") => p.role = s(&val),
                (Some(p), "keys") => {
                    p.keys = list(&val)
                        .iter()
                        .filter_map(|e| {
                            let (a, ks) = e.split_once('=').unwrap_or(("", e));
                            let ks: Vec<u8> = ks
                                .split('+')
                                .filter_map(|x| x.trim().parse::<u8>().ok())
                                .filter(|x| *x < 128)
                                .collect();
                            (!ks.is_empty()).then(|| (a.trim().to_string(), ks))
                        })
                        .collect()
                }
                (Some(p), "match") => p.match_db = Some(n(&val).clamp(-60.0, 24.0)),
                (Some(p), "level") => p.level_db = n(&val).clamp(-60.0, 12.0),
                (Some(p), "tune") => p.tune = n(&val).clamp(-12.0, 12.0),
                (Some(p), "pan") => p.pan = n(&val).clamp(-1.0, 1.0),
                (Some(p), "curve") => p.curve = n(&val).clamp(-1.0, 1.0),
                (Some(p), "mics") => {
                    p.mics = list(&val)
                        .iter()
                        .filter_map(|e| {
                            let (m, v) = e.split_once('=')?;
                            let v = v.trim();
                            let db = if v.eq_ignore_ascii_case("off") {
                                None
                            } else {
                                Some(
                                    v.trim_end_matches("dB")
                                        .trim()
                                        .parse::<f32>()
                                        .ok()?
                                        .clamp(-60.0, 12.0),
                                )
                            };
                            Some((m.trim().to_string(), db))
                        })
                        .collect()
                }
                _ => {}
            }
        }
        if let Some(p) = cur.take() {
            k.pieces.push(p);
        }
        k.pieces
            .retain(|p| !p.pack.is_empty() && !p.piece.is_empty());
        k
    }

    /// What has to be loaded again when it changes: everything but the
    /// live trims (level, tune, pan, curve), which the audio thread reads
    /// as they are moved.
    pub fn load_key(&self) -> String {
        let mut k = self.clone();
        k.name.clear();
        for p in k.pieces.iter_mut() {
            p.level_db = 0.0;
            p.tune = 0.0;
            p.pan = 0.0;
            p.curve = 0.0;
            for m in p.mics.iter_mut() {
                if m.1.is_some() {
                    m.1 = Some(0.0);
                }
            }
        }
        k.text()
    }

    /// Name the mic layers a drum leaves unnamed as `from` (the same kit
    /// as loaded) has them.
    pub fn fill_mics(&mut self, from: &KitSpec) {
        for (p, q) in self.pieces.iter_mut().zip(&from.pieces) {
            if p.pack != q.pack || p.piece != q.piece {
                continue;
            }
            for m in &q.mics {
                if !p.mics.iter().any(|x| x.0.eq_ignore_ascii_case(&m.0)) {
                    p.mics.push(m.clone());
                }
            }
        }
    }

    /// The live trims of drum `i` (`kit::Trims` fields).
    pub fn trims_of(&self, i: usize) -> [f32; TRIM_FIELDS] {
        let mut t = [0.0; TRIM_FIELDS];
        if let Some(p) = self.pieces.get(i) {
            t[0] = p.level_db;
            t[1] = p.tune;
            t[2] = p.pan;
            t[3] = p.curve;
            for (n, db) in &p.mics {
                if let Some(db) = db {
                    t[mic_field(mic_bus(n))] = *db;
                }
            }
        }
        t
    }

    /// The kit a pack's kit map makes (in a character): each piece its
    /// keys and the mic levels of its rows; the pack's other mic layers
    /// of that piece off.
    pub fn from_map(d: &DrumPack, km: &dp::KitMap) -> KitSpec {
        let pack = dp::pack_ref(&d.dir);
        let mut k = KitSpec {
            name: kit_label(&d.name, &km.name),
            pieces: Vec::new(),
        };
        let mut rows: Vec<&dp::KitRow> = km.rows.iter().collect();
        rows.sort_by_key(|r| r.key);
        for r in rows {
            let Some(p) = d.pieces.get(r.piece) else {
                continue;
            };
            let art = p
                .arts
                .get(r.art)
                .map(|a| {
                    if p.arts.len() == 1 {
                        String::new()
                    } else {
                        a.name.clone()
                    }
                })
                .unwrap_or_default();
            let i = match k.pieces.iter().position(|s| s.piece == p.id) {
                Some(i) => i,
                None => {
                    let mut s = SpecPiece::new(&pack, &p.id, &p.role);
                    for pm in &p.mics {
                        s.mics.push((d.mics[pm.mic].name.clone(), None));
                    }
                    k.pieces.push(s);
                    k.pieces.len() - 1
                }
            };
            let s = &mut k.pieces[i];
            match s.keys.iter_mut().find(|(a, _)| *a == art) {
                Some((_, ks)) => {
                    if !ks.contains(&r.key) {
                        ks.push(r.key);
                    }
                }
                None => s.keys.push((art, vec![r.key])),
            }
            for &(m, db) in &r.mics {
                let name = d.mics[m].name.clone();
                match s.mics.iter_mut().find(|x| x.0 == name) {
                    Some(x) => x.1 = Some(db),
                    None => s.mics.push((name, Some(db))),
                }
            }
        }
        k
    }
}

fn short_pack(name: &str) -> String {
    name.strip_prefix("NIRU-DS-").unwrap_or(name).to_string()
}

/// How a pack's kit map is listed and named: "MORBID / ABYSS", or just
/// "MORBID" for the kit map named after its pack; a map in a subfolder
/// by its own name ("RIDES/MIDI" is "MIDI").
pub fn kit_label(pack_name: &str, kit: &str) -> String {
    let p = short_pack(pack_name);
    let k = kit.rsplit(['/', '\\']).next().unwrap_or(kit);
    let k = short_pack(k);
    if dp::norm(&k) == dp::norm(&p) {
        p
    } else {
        format!("{p} / {k}")
    }
}

/// The kit maps a pack offers (kit maps merged with their twins, or the
/// AUTO KIT), as names.
pub fn kit_names(d: &DrumPack) -> Vec<String> {
    dp::kit_choices(d)
        .into_iter()
        .map(|i| {
            if d.kits[i].kind == dp::KitKind::Auto {
                AUTO_KIT.to_string()
            } else {
                d.kits[i].name.clone()
            }
        })
        .collect()
}

/// The kit of a pack's kit map `kit` (empty: the first) in character
/// `ch` (empty: the pack's starting one).
pub fn spec_of(d: &DrumPack, kit: &str, ch: &str) -> Result<KitSpec, String> {
    let choices = dp::kit_choices(d);
    let i = choices
        .iter()
        .copied()
        .find(|&i| {
            let n = if d.kits[i].kind == dp::KitKind::Auto {
                AUTO_KIT
            } else {
                d.kits[i].name.as_str()
            };
            kit.is_empty() || n.eq_ignore_ascii_case(kit)
        })
        .ok_or_else(|| format!("{}: no kit {kit}", d.name))?;
    let km = &d.kits[i];
    let start = dp::default_character(d).unwrap_or_default();
    let ch = if ch.is_empty() { start.as_str() } else { ch };
    let km = if ch.is_empty() {
        km.clone()
    } else {
        dp::with_character(d, km, ch)
    };
    Ok(KitSpec::from_map(d, &km))
}

/// 2.0.1: a character change keeps the user's swaps and trims. `cur` is
/// the kit as edited (the `kitspec` slot), `old` the kit map in the
/// character it was made from, `new` the kit map in the new character.
/// A swapped drum (another pack or piece than `old` has there) stays as
/// it is; the others become `new`'s drum with the level, tune, pan and
/// curve they had, and their mic levels when the user changed those.
/// None when the kits do not line up drum by drum (then the character's
/// kit map is taken as it is, as in 2.0.0), or when nothing was edited.
pub fn keep_edits(cur: &KitSpec, old: &KitSpec, new: &KitSpec) -> Option<KitSpec> {
    // The base as the slot would hold it (text and back), so the trims
    // and mic levels compare as written.
    let old = KitSpec::parse(&old.text());
    let n = cur.pieces.len();
    if n == 0 || old.pieces.len() != n || new.pieces.len() != n {
        return None;
    }
    if old
        .pieces
        .iter()
        .zip(&new.pieces)
        .any(|(o, w)| !o.role.eq_ignore_ascii_case(&w.role))
    {
        return None;
    }
    if *cur == old {
        return None;
    }
    let mut out = new.clone();
    if cur.name != old.name {
        out.name = cur.name.clone();
    }
    for ((c, o), w) in cur
        .pieces
        .iter()
        .zip(&old.pieces)
        .zip(out.pieces.iter_mut())
    {
        if c.pack != o.pack || c.piece != o.piece {
            *w = c.clone();
            continue;
        }
        w.level_db = c.level_db;
        w.tune = c.tune;
        w.pan = c.pan;
        w.curve = c.curve;
        if c.mics != o.mics {
            w.mics = c.mics.clone();
        }
    }
    Some(out)
}

/// The kit of the text slots `kit` (a pack, as `pack_ref` writes it),
/// `kitmap` and `character` (what KIT TO TRACKS and older 2.0 projects
/// write).
pub fn spec_from_slots(
    packs: &mut Packs,
    pack: &str,
    kitmap: &str,
    ch: &str,
) -> Result<KitSpec, String> {
    let dir = dp::resolve_pack(pack, None).map_err(|_| dp::missing_pack_text(pack))?;
    let d = packs.get(&dir)?;
    let km = if kitmap.eq_ignore_ascii_case(AUTO_KIT) {
        ""
    } else {
        kitmap
    };
    spec_of(&d, km, ch)
}

// ----------------------------------------------------------- the library

/// The user's kit library: `~/.local/share/nirux-audio/kits/`.
pub fn library_dir() -> Option<PathBuf> {
    niruaudio::packs::data_root().map(|d| d.join("kits"))
}

fn file_name_of(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() {
        "KIT".into()
    } else {
        s
    }
}

/// SAVE KIT: into the library (never into a pack folder).
pub fn save(spec: &KitSpec) -> Result<PathBuf, String> {
    let dir = library_dir().ok_or("no home folder")?;
    save_in(&dir, spec)
}

pub fn save_in(dir: &Path, spec: &KitSpec) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let p = dir.join(format!("{}.toml", file_name_of(&spec.name)));
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, spec.text()).map_err(|e| format!("{}: {e}", p.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(p)
}

/// The kits in the library: (name, file).
pub fn library() -> Vec<(String, PathBuf)> {
    library_dir().map(|d| library_in(&d)).unwrap_or_default()
}

pub fn library_in(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .filter_map(|p| {
            let t = std::fs::read_to_string(&p).ok()?;
            let k = KitSpec::parse(&t);
            let n = if k.name.is_empty() {
                p.file_stem()?.to_string_lossy().into_owned()
            } else {
                k.name
            };
            Some((n, p))
        })
        .collect();
    v.sort_by_key(|a| a.0.to_lowercase());
    v
}

// --------------------------------------------------------------- packs

/// Packs read once per load (and for the swap list).
#[derive(Default)]
pub struct Packs {
    read: HashMap<PathBuf, Result<Arc<DrumPack>, String>>,
}

impl Packs {
    pub fn get(&mut self, dir: &Path) -> Result<Arc<DrumPack>, String> {
        self.read
            .entry(dir.to_path_buf())
            .or_insert_with(|| dp::read(dir).map(Arc::new))
            .clone()
    }
}

/// The packs in the sample root (and one folder down: `Extra/NIRU-DS-X`).
pub fn packs_in_root() -> Vec<PathBuf> {
    packs_in(&dp::sample_root())
}

pub fn packs_in(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return out;
    };
    let mut dirs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for d in dirs {
        if dp::is_kit_pack(&d) {
            out.push(d);
        } else if let Ok(rd) = std::fs::read_dir(&d) {
            let mut sub: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && dp::is_kit_pack(p))
                .collect();
            sub.sort();
            out.extend(sub);
        }
    }
    out
}

/// A drum to swap in: its pack, piece id, label, role and whether it
/// fits the role asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub pack: PathBuf,
    pub piece: String,
    pub label: String,
    pub role: String,
    pub same_role: bool,
}

/// The swap list for a drum of role `role`: pieces of every pack, the
/// same role first (kicks for a kick), then the rest.
pub fn candidates(packs: &mut Packs, dirs: &[PathBuf], role: &str) -> Vec<Candidate> {
    let mut same = Vec::new();
    let mut other = Vec::new();
    for dir in dirs {
        let Ok(d) = packs.get(dir) else { continue };
        for p in &d.pieces {
            let c = Candidate {
                pack: dir.clone(),
                piece: p.id.clone(),
                label: format!("{}  {}", short_pack(&d.name), p.label),
                role: p.role.clone(),
                same_role: p.role.eq_ignore_ascii_case(role),
            };
            if c.same_role {
                same.push(c);
            } else {
                other.push(c);
            }
        }
    }
    same.extend(other);
    same
}

/// The file to audition for a piece: its hardest layer's first take.
pub fn audition_file(d: &DrumPack, piece: &str) -> Option<PathBuf> {
    let p = d.pieces.iter().find(|p| p.id.eq_ignore_ascii_case(piece))?;
    let a = p.arts.first()?;
    let (top, _) = *a.layers.last()?;
    a.files
        .iter()
        .copied()
        .filter(|&f| d.files[f].n.layer.unwrap_or(1) == top)
        .min_by_key(|&f| d.files[f].n.take.unwrap_or(1))
        .map(|f| d.files[f].path.clone())
}

/// Swap drum `i` of a kit for `piece` of the pack at `dir`: it keeps its
/// role, keys (its articulations' keys by name, the first key for one
/// articulation), level, tune, pan and curve, so grooves and routing
/// stay. `match_to`: the loudness of the drum it replaces (MATCH LEVEL),
/// None to play it at its own.
pub fn swap(
    spec: &mut KitSpec,
    i: usize,
    d: &DrumPack,
    piece: &str,
    match_to: Option<f32>,
) -> Result<(), String> {
    let p = d
        .pieces
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(piece))
        .ok_or_else(|| format!("no {piece} in {}", d.name))?;
    let old = spec.pieces.get(i).cloned().ok_or("no such drum")?;
    let mut n = SpecPiece::new(&dp::pack_ref(&d.dir), &p.id, &old.role);
    n.level_db = old.level_db;
    n.tune = old.tune;
    n.pan = old.pan;
    n.curve = old.curve;
    n.match_db = match_to;
    let all: Vec<u8> = old
        .keys
        .iter()
        .flat_map(|(_, k)| k.iter().copied())
        .collect();
    if p.arts.len() == 1 {
        n.keys = vec![(String::new(), all.clone())];
    } else {
        // Articulations by name; the old one-articulation drum's keys go
        // to the new drum's first (main) articulation.
        for (ai, a) in p.arts.iter().enumerate() {
            let ks: Vec<u8> = old
                .keys
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(&a.name))
                .map(|x| x.1.clone())
                .unwrap_or_else(|| {
                    if ai == 0 && old.keys.len() == 1 && old.keys[0].0.is_empty() {
                        all.clone()
                    } else {
                        Vec::new()
                    }
                });
            if !ks.is_empty() {
                n.keys.push((a.name.clone(), ks));
            }
        }
        if n.keys.is_empty() {
            n.keys.push((p.arts[0].name.clone(), all));
        }
    }
    // Its own pack's mic layers at their defaults.
    for pm in &p.mics {
        n.mics
            .push((d.mics[pm.mic].name.clone(), pm.on.then_some(pm.db)));
    }
    spec.pieces[i] = n;
    Ok(())
}

// ------------------------------------------------------------- loading

/// Where NIRUDRUMS puts a drum: articulation, piece (mixer and tuning
/// group of the parameters) and mixer channel.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    art: Option<u8>,
    piece: usize,
    bus: usize,
}

fn art_of(role: &str, art: &str, nth: usize, name: &str) -> Place {
    let a = art.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    let first = nth == 0;
    match role {
        "kick" => Place {
            art: first.then_some(KICK),
            piece: P_KICK,
            bus: B_KICK,
        },
        "snare" => Place {
            art: if first {
                match a.as_str() {
                    "rimshot" => Some(SNARE_RIM),
                    "sidestick" | "rim" => Some(SNARE_STICK),
                    "" | "center" | "hit" => Some(SNARE),
                    _ => None,
                }
            } else {
                None
            },
            piece: P_SNARE,
            bus: B_SNARE,
        },
        "toms" => {
            let (art, piece, bus) = match nth {
                0..=3 => (Some(TOM1 + nth as u8), P_TOM1 + nth, B_TOM1 + nth),
                4 => (None, P_TOM1 + 3, B_TOM5),
                _ => (None, P_TOM1 + 3, B_TOM6),
            };
            Place {
                art: if a.is_empty() || a == "center" || a == "hit" {
                    art
                } else {
                    None
                },
                piece,
                bus,
            }
        }
        "hihat" => Place {
            art: if first {
                match a.as_str() {
                    "closed" | "hit" | "" => Some(HAT_CLOSED),
                    "tightclosed" | "shank" => Some(HAT_TIGHT),
                    "halfclosed" | "halfopen" => Some(HAT_HALF),
                    "open" => Some(HAT_OPEN),
                    "pedal" => Some(HAT_PEDAL),
                    "footsplash" => Some(HAT_SPLASH),
                    _ => None,
                }
            } else {
                None
            },
            piece: P_HIHAT,
            bus: B_HIHAT,
        },
        "ride" => Place {
            art: if first {
                match a.as_str() {
                    "" | "bow" | "hit" => Some(RIDE),
                    "bell" => Some(RIDE_BELL),
                    "edge" | "crash" => Some(RIDE_EDGE),
                    _ => None,
                }
            } else {
                None
            },
            piece: P_RIDE,
            bus: B_RIDE,
        },
        "cymbals" => {
            let choke = a == "choke";
            let (art, piece) = if n.contains("china") || n.contains("trash") {
                (Some(CHINA), P_CHINA)
            } else if n.contains("splash") {
                (Some(SPLASH), P_SPLASH)
            } else if nth == 0 {
                (Some(CRASH1), P_CRASH1)
            } else if nth == 1 {
                (Some(CRASH2), P_CRASH2)
            } else {
                (None, P_CRASH2)
            };
            Place {
                art: if choke { None } else { art },
                piece,
                bus: B_CYMBALS,
            }
        }
        _ => Place {
            art: None,
            piece: P_PERC,
            bus: B_PERC,
        },
    }
}

/// What `desc` made besides the description.
#[derive(Debug, Default)]
pub struct Made {
    /// The kit with every drum's mic layers named (the pack's default
    /// level for the ones the kit did not name).
    pub spec: KitSpec,
    /// Drums whose pack (or piece) is not here: "KICK_Grim24 (NIRU-DS-X)".
    pub missing: Vec<String>,
    /// The packs that are missing (for the dialog).
    pub missing_packs: Vec<String>,
}

/// The loader's description of a kit. `base`: the project folder (kits
/// kept in a project). Drums whose pack is missing are left out and
/// named in `Made::missing`; the rest plays.
pub fn desc(
    spec: &KitSpec,
    packs: &mut Packs,
    base: Option<&Path>,
) -> Result<(Desc, Made), String> {
    let mut d = Desc::new(&spec.name, FORMAT, Path::new(""));
    d.kit.own_map = true;
    d.kit.no_synth_room = true;
    d.self_choke = true;
    if spec.pieces.len() > MAX_TRIMS {
        return Err(format!("a kit has {MAX_TRIMS} drums at most"));
    }
    let mut made = Made {
        spec: spec.clone(),
        ..Made::default()
    };
    // Toms high to low (GM: the higher key the higher tom), crashes and
    // the others in their order.
    let mut tom_order: Vec<usize> = (0..spec.pieces.len())
        .filter(|&i| spec.pieces[i].role == "toms")
        .collect();
    tom_order.sort_by_key(|&i| std::cmp::Reverse(spec.pieces[i].first_key().unwrap_or(0)));
    let mut nth_of_role: HashMap<String, usize> = HashMap::new();
    let mut group_next = 1u32;
    for (si, sp) in spec.pieces.iter().enumerate() {
        let pack_name = Path::new(&sp.pack)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| sp.pack.clone());
        let dir = match dp::resolve_pack(&sp.pack, base) {
            Ok(p) => p,
            Err(_) => {
                made.missing.push(format!("{} ({pack_name})", sp.piece));
                if !made.missing_packs.contains(&sp.pack) {
                    made.missing_packs.push(sp.pack.clone());
                }
                continue;
            }
        };
        let pk = match packs.get(&dir) {
            Ok(p) => p,
            Err(e) => {
                made.missing
                    .push(format!("{} ({}: {e})", sp.piece, sp.pack));
                continue;
            }
        };
        let Some(p) = pk
            .pieces
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(&sp.piece))
        else {
            made.missing.push(format!("{} ({pack_name})", sp.piece));
            continue;
        };
        let nth = if sp.role == "toms" {
            tom_order.iter().position(|&i| i == si).unwrap_or(0)
        } else {
            let e = nth_of_role.entry(sp.role.clone()).or_default();
            *e += 1;
            *e - 1
        };
        // Mic layers this drum plays (index in the pack); their level is
        // a live trim. A layer that is off is not read at all.
        let mut named = Vec::new();
        let mics: Vec<usize> = p
            .mics
            .iter()
            .filter_map(|pm| {
                let m = &pk.mics[pm.mic];
                let lvl = match sp.mic(m) {
                    Some(l) => l,
                    None => pm.on.then_some(pm.db),
                };
                named.push((m.name.clone(), lvl));
                lvl.map(|_| pm.mic)
            })
            .collect();
        made.spec.pieces[si].mics = named;
        let veltrack = if p.layers() >= 3 {
            pk.toml
                .piece(&p.id)
                .and_then(|t| t.velocity)
                .or(pk.toml.velocity)
                .or(pk.sfz_veltrack)
                .unwrap_or(20.0)
                / 100.0
        } else {
            1.0
        };
        let single = p.arts.len() == 1;
        // Choke groups of its articulations (closing hats choke open ones;
        // a cymbal's Choke stops it).
        let idx = |n: &str| p.arts.iter().position(|a| a.name.eq_ignore_ascii_case(n));
        let mut group = vec![0u32; p.arts.len()];
        let mut off_by = vec![0u32; p.arts.len()];
        for (chokers, choked) in &p.chokes {
            let cs: Vec<usize> = chokers.iter().filter_map(|n| idx(n)).collect();
            let ts: Vec<usize> = choked.iter().filter_map(|n| idx(n)).collect();
            if cs.is_empty() || ts.is_empty() {
                continue;
            }
            let g = cs
                .iter()
                .map(|&c| group[c])
                .chain(ts.iter().map(|&t| off_by[t]))
                .find(|&g| g != 0)
                .unwrap_or_else(|| {
                    group_next += 1;
                    group_next + 1000
                });
            for &c in &cs {
                group[c] = g;
            }
            for &t in &ts {
                off_by[t] = g;
            }
        }
        if let Some(ci) = idx("Choke") {
            group_next += 1;
            let g = group_next + 1000;
            group[ci] = g;
            for (k, o) in off_by.iter_mut().enumerate() {
                if k != ci && *o == 0 {
                    *o = g;
                }
            }
        }
        let mut first_ins: Option<usize> = None;
        let _ = &first_ins;
        for (ai, a) in p.arts.iter().enumerate() {
            let keys: Vec<u8> = sp
                .keys
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(&a.name) || (single && n.is_empty()))
                .map(|x| x.1.clone())
                .unwrap_or_default();
            if keys.is_empty() {
                continue;
            }
            let pl = art_of(&sp.role, if single { "" } else { &a.name }, nth, &p.name);
            let label = if single {
                p.label.clone()
            } else {
                format!("{} {}", p.label, a.name)
            };
            let mut ins = Instrument::new(&label, pl.art);
            ins.piece = pl.piece;
            ins.trim = si as u16;
            ins.group = group[ai];
            ins.off_by = off_by[ai];
            let ranges = dp::layer_ranges(&pk, p, a);
            for (li, &(layer, _)) in a.layers.iter().enumerate() {
                let (lo, hi) = ranges.get(li).copied().unwrap_or((1, 127));
                let mut takes: Vec<usize> = a
                    .files
                    .iter()
                    .copied()
                    .filter(|&f| pk.files[f].n.layer.unwrap_or(1) == layer)
                    .collect();
                takes.sort_by_key(|&f| pk.files[f].n.take.unwrap_or(1));
                takes.dedup_by_key(|f| pk.files[*f].n.take.unwrap_or(1));
                let mut rr = Vec::new();
                for &f in &takes {
                    let close = &pk.files[f].path;
                    let mut chans: Vec<(PathBuf, u16, u16)> = Vec::new();
                    let mut add =
                        |d: &mut Desc, path: &Path, bus: usize, db: f32, kind: ChanKind| {
                            let g = niruaudio::dsp::db_to_gain(db);
                            if file_channels(path) == 1 {
                                let c = kit_chan(d, bus, 0, g, kind);
                                chans.push((path.to_path_buf(), 0, c));
                            } else {
                                for side in 0..2u8 {
                                    let c = kit_chan(d, bus, side + 1, g, kind);
                                    chans.push((path.to_path_buf(), side as u16, c));
                                }
                            }
                        };
                    add(&mut d, close, pl.bus, 0.0, ChanKind::Direct);
                    for &m in &mics {
                        if let Some(mf) = dp::mic_file(&pk, f, m) {
                            let bus = mic_bus(&pk.mics[m].folder);
                            add(&mut d, &pk.files[mf].path, bus, 0.0, ChanKind::Room);
                        }
                    }
                    let name = dp::stem(close);
                    let smp = d.add_sample(&name, Spec::Mics(chans));
                    let mut reg = Region::new(smp);
                    reg.veltrack = veltrack;
                    rr.push(ins.regions.len() as u32);
                    ins.regions.push(reg);
                }
                if !rr.is_empty() {
                    ins.layers.push(Layer {
                        lo: lo as f32 / 127.0,
                        hi: hi as f32 / 127.0,
                        level: hi as f32 / 127.0,
                        rr,
                        sequential: false,
                    });
                }
            }
            if ins.layers.is_empty() {
                continue;
            }
            let at = d.kit.instruments.len();
            for &k in &keys {
                d.kit.key_map[k as usize & 127] = at as u16;
            }
            if first_ins.is_none() {
                first_ins = Some(at);
            }
            d.kit.instruments.push(ins);
        }
        if let (Some(m), Some(_)) = (sp.match_db, first_ins) {
            d.match_levels.push((si as u16, m));
        }
    }
    d.kit.loudness = vec![0.0; spec.pieces.len()];
    if d.kit.instruments.is_empty() {
        return Err(if made.missing.is_empty() {
            "the kit has no drums".into()
        } else {
            dp::missing_pack_text(made.missing_packs.first().map(String::as_str).unwrap_or(""))
        });
    }
    Ok((d, made))
}

/// The text for drums that did not load (their packs are not here).
pub fn missing_text(made: &Made) -> String {
    if made.missing.is_empty() {
        return String::new();
    }
    let mut s = format!(
        "{} drum{} not loaded: {}.",
        made.missing.len(),
        if made.missing.len() == 1 { "" } else { "s" },
        made.missing.join(", ")
    );
    if let Some(p) = made.missing_packs.first() {
        s.push(' ');
        s.push_str(&dp::missing_pack_text(p));
    }
    s
}

// ------------------------------------------------------------ the index

/// What the editor lists of a pack: its kit maps and its drums (read on
/// a thread of its own: a big pack takes seconds the first time).
#[derive(Clone, Debug, Default)]
pub struct PackIndex {
    pub dir: PathBuf,
    pub name: String,
    pub kits: Vec<String>,
    pub characters: Vec<String>,
    /// (piece id, label, role, a file to audition).
    pub pieces: Vec<(String, String, String, Option<PathBuf>)>,
}

impl PackIndex {
    pub fn of(d: &DrumPack) -> PackIndex {
        PackIndex {
            dir: d.dir.clone(),
            name: short_pack(&d.name),
            kits: kit_names(d),
            characters: dp::characters(d),
            pieces: d
                .pieces
                .iter()
                .map(|p| {
                    (
                        p.id.clone(),
                        p.label.clone(),
                        p.role.clone(),
                        audition_file(d, &p.id),
                    )
                })
                .collect(),
        }
    }
}

/// The packs in the sample root, read in the background. `poll` gives
/// what is read so far and whether it is done; `rescan` starts again.
pub struct Index {
    state: std::sync::Mutex<(Vec<PackIndex>, bool, u64)>,
}

pub static INDEX: Index = Index {
    state: std::sync::Mutex::new((Vec::new(), false, 0)),
};

impl Index {
    fn lock(&self) -> std::sync::MutexGuard<'_, (Vec<PackIndex>, bool, u64)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The packs read so far (starting the reader the first time), done,
    /// and a number that moves when the list changes.
    pub fn poll(&self) -> (Vec<PackIndex>, bool, u64) {
        let start = {
            let s = self.lock();
            s.2 == 0
        };
        if start {
            self.rescan();
        }
        self.lock().clone()
    }

    pub fn rescan(&self) {
        let gen = {
            let mut s = self.lock();
            s.0.clear();
            s.1 = false;
            s.2 += 1;
            s.2
        };
        let _ = std::thread::Builder::new()
            .name("nirudrums-packs".into())
            .spawn(move || {
                let dirs = packs_in_root();
                for dir in dirs {
                    let Ok(d) = dp::read(&dir) else { continue };
                    let ix = PackIndex::of(&d);
                    let mut s = INDEX.lock();
                    if s.2 != gen {
                        return;
                    }
                    s.0.push(ix);
                }
                let mut s = INDEX.lock();
                if s.2 == gen {
                    s.1 = true;
                }
            });
    }

    /// The pack (by folder) when it is read.
    pub fn pack(&self, dir: &Path) -> Option<PackIndex> {
        self.lock().0.iter().find(|p| p.dir == dir).cloned()
    }
}

/// A row of the swap list: pack folder, piece id, "PACK  Label", the same
/// kind of drum, a file to audition.
pub type SwapRow = (PathBuf, String, String, bool, Option<PathBuf>);

/// The swap list for a drum of `role` from the index: the same role
/// first. (pack folder, piece id, "PACK  Label", same role, audition).
pub fn swap_list(
    packs: &[PackIndex],
    role: &str,
) -> Vec<(PathBuf, String, String, bool, Option<PathBuf>)> {
    let mut same = Vec::new();
    let mut other = Vec::new();
    for p in packs {
        for (id, label, r, au) in &p.pieces {
            let s = r.eq_ignore_ascii_case(role);
            let row = (
                p.dir.clone(),
                id.clone(),
                format!("{}  {label}", p.name),
                s,
                au.clone(),
            );
            if s {
                same.push(row);
            } else {
                other.push(row);
            }
        }
    }
    same.extend(other);
    same
}
