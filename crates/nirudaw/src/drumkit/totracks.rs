//! 1.16 drumlayers: KIT TO TRACKS.
//!
//! A NIRUDRUMS track becomes one NIRUSAMPLE track per drum piece (a kick,
//! a snare, the hi-hat with all its articulations, a ride with bow, bell
//! and edge ...), so each piece has its own channel: its own effects,
//! sends, fader and automation.
//!
//! - **An SFZ kit** (a NIRU-DS pack's `FROST.sfz`, any SFZ): every key the
//!   clips play is followed as NIRUDRUMS plays it (its Mapping: the kit's
//!   own keys or a GM style map) to the SFZ's regions. Keys whose files
//!   name one piece (`HAT_Closed`, `HAT_Open` ...; any hi-hat) are one
//!   track. The track plays those regions exactly (`sfz:FILE:keys`, layers,
//!   round robins in turn, chokes, gains), its fader and pan carry the
//!   NIRUDRUMS piece level, mixer channel, output and pan, so the tracks
//!   sound as the kit did (within -60 dB when NIRUDRUMS adds nothing:
//!   no humanizing, variation, room or tone changes).
//! - **A layered drum pack folder** (NIRU-DS layered drum pack v1): the
//!   pack's pieces by their file names, on the keys the kit played them.
//! - **A kit map** of a pack (its CSV or SFZ, `map`): the map's keys.
//!
//! Two ways, one undo step each:
//!
//! - **ONE MIDI TRACK**: the NIRUDRUMS track keeps the clips and stays the
//!   one to edit (its drum grid, FEEL), bypassed and renamed `... MIDI`;
//!   the piece tracks play its notes (`TrackX::midi_from`), each only its
//!   own keys. All of them go in a folder named after the kit.
//! - **SPLIT CLIPS**: every piece track gets its own clips (the notes of
//!   its keys, at the same places, keys kept); the NIRUDRUMS track is
//!   muted, the piece tracks go in a folder. FEEL roles follow the pieces.
use super::{free_name, new_ids, row_name, set_string, string_slot};
use crate::feel::{Role, TrackFeel};
use crate::model::{Clip, ClipData, Project, Track, TrackKind};
use crate::ops::{Op, TrackField};
use nirusample::multi::drumpack;
use std::path::{Path, PathBuf};

/// The name the source track gets in ONE MIDI TRACK.
pub const MIDI_SUFFIX: &str = "MIDI";

/// One piece track to make.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceTrack {
    /// The track's name.
    pub label: String,
    /// The pack folder NIRUSAMPLE reads, its piece and key map.
    pub dir: PathBuf,
    pub piece: String,
    pub map: String,
    /// The keys it plays (as the clips have them).
    pub keys: Vec<u8>,
    /// NIRUSAMPLE's Velocity amount (%), round robins in turn, CC4.
    pub velocity: f32,
    pub cycle: bool,
    pub cc4: bool,
    /// The track's fader (dB) and balance, and muted.
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub role: Option<Role>,
}

/// What KIT TO TRACKS makes of a NIRUDRUMS track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The kit's name (the folder's).
    pub kit: String,
    pub pieces: Vec<PieceTrack>,
    /// What does not carry over (said after it is done).
    pub notes: Vec<String>,
}

/// The kit a NIRUDRUMS track plays (relative paths: in the project).
pub fn kit_path(t: &Track, project: &Path) -> Option<PathBuf> {
    let s = t.instrument.as_ref().filter(|s| s.plugin == "nirudrums")?;
    let k = string_slot(&s.state, "kit").filter(|k| !k.is_empty())?;
    let p = PathBuf::from(&k);
    if !p.is_relative() {
        return Some(p);
    }
    // 1.16: a pack by name, in the sample root (NIRUDRUMS 2.0), or a kit
    // kept in the project.
    let here = project.join(&p);
    if here.exists() {
        return Some(here);
    }
    Some(drumpack::resolve_pack(&k, Some(project)).unwrap_or(here))
}

/// Whether KIT TO TRACKS can work on the track (the menu shows it then).
pub fn can(t: &Track, project: &Path) -> bool {
    let spec = t
        .instrument
        .as_ref()
        .filter(|s| s.plugin == "nirudrums")
        .and_then(|s| string_slot(&s.state, "kitspec"))
        .is_some_and(|k| !k.trim().is_empty());
    t.kind == TrackKind::Instrument
        && t.frozen.is_none()
        && (spec
            || kit_path(t, project).is_some_and(|k| {
                k.extension().is_some_and(|e| e.eq_ignore_ascii_case("sfz"))
                    || drumpack::is_kit_pack(&k)
            }))
}

/// The keys the track's clips play (muted clips and notes left out).
pub fn used_keys(t: &Track) -> Vec<u8> {
    let mut used = [false; 128];
    for c in t.clips.iter().filter(|c| !c.mute && c.is_midi()) {
        if let Some(m) = c.played_midi() {
            for n in m.notes.iter().filter(|n| !n.muted()) {
                used[n.2 as usize & 127] = true;
            }
        }
    }
    (0..128u8).filter(|k| used[*k as usize]).collect()
}

fn drums_values(state: &str) -> Option<Vec<f32>> {
    let e = crate::plugins::find("nirudrums")?;
    let mut out = None;
    e.with_values(state, |v| {
        out = Some(v.to_vec());
        v.to_vec()
    });
    out
}

/// The FEEL role of a piece by its group ("kick", "hihat" ...).
pub fn role_of_group(role: &str, name: &str) -> Option<Role> {
    Some(match role {
        "kick" => Role::Kick,
        "snare" => Role::Snare,
        "hihat" => Role::Hihat,
        "ride" => Role::Ride,
        "toms" => Role::Toms,
        "cymbals" => Role::Cymbal,
        "perc" => {
            let n = drumpack::norm(name);
            if ["sidestick", "rim", "stick", "clap"]
                .iter()
                .any(|w| n.contains(w))
            {
                Role::Snare
            } else {
                Role::Hihat
            }
        }
        _ => return None,
    })
}

/// The FEEL role a piece id or file name reads as (`KICK_BlackEarth`,
/// `HAT`, `AUX_SideStick`); None when no group is named.
pub fn role_of_piece(id: &str) -> Option<Role> {
    // The group must be named (a lone "BASS" or "PAD" is no drum).
    let first = id.split(['_', ' ']).find(|t| !t.is_empty())?;
    if drumpack::group_kind(first).name.is_empty() {
        return None;
    }
    let n = drumpack::parse_name(id, None)?;
    let g = drumpack::group_kind(&n.group);
    if g.name.is_empty() {
        return None;
    }
    role_of_group(g.role, &format!("{}{}", n.name, n.art.unwrap_or_default()))
}

/// A track name from a piece id: `KICK_BlackEarth` → `KICK BLACKEARTH`.
fn label_of(id: &str) -> String {
    let s: String = row_name(id).chars().take(24).collect();
    if s.is_empty() {
        "PIECE".into()
    } else {
        s
    }
}

/// Fader and balance that give left and right gains `l` and `r` to a
/// track whose instrument plays them at unity (NIRUDAW's stereo pan is a
/// balance: the near side stays, the far side goes down).
fn fader_pan(l: f32, r: f32) -> (f32, f32, bool) {
    let m = l.max(r);
    if m <= 1e-9 {
        return (0.0, 0.0, true);
    }
    let pan = if l >= r { -(1.0 - r / l) } else { 1.0 - l / r };
    (
        20.0 * m.log10(),
        if pan.abs() < 1e-6 { 0.0 } else { pan },
        false,
    )
}

/// The plan for NIRUDRUMS track `t` (in project folder `project`); `map`:
/// a kit map file of a layered pack to use instead of the kit's keys.
pub fn plan(t: &Track, project: &Path, map: Option<&Path>) -> Result<Plan, String> {
    let s = t
        .instrument
        .as_ref()
        .filter(|s| s.plugin == "nirudrums")
        .ok_or("KIT TO TRACKS works on a NIRUDRUMS track")?;
    let values = drums_values(&s.state).ok_or("NIRUDRUMS is not built in")?;
    let used = used_keys(t);
    // 1.16 drums2: a NIRUDRUMS 2.0 kit (its drums from any packs, with
    // their levels, pans and mic layers) is the source of truth.
    let spec = string_slot(&s.state, "kitspec").filter(|k| !k.trim().is_empty());
    let kit = match (&spec, map) {
        (Some(_), None) => PathBuf::new(),
        _ => kit_path(t, project).ok_or("the NIRUDRUMS track has no kit")?,
    };
    let mut plan = if let (Some(text), None) = (&spec, map) {
        plan_spec(text, &used, project)?
    } else if let Some(m) = map {
        plan_map(m, &used, &values)?
    } else if kit
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("sfz"))
    {
        plan_sfz(&kit, &used, &values)?
    } else if drumpack::is_kit_pack(&kit) {
        plan_pack(&kit, &used, &values)?
    } else {
        return Err(
            "KIT TO TRACKS needs an SFZ kit or a NIRU-DS drum pack (docs/DRUMPACK.md)".into(),
        );
    };
    if plan.pieces.is_empty() {
        return Err("no piece of the kit is played by the clips".into());
    }
    // The NIRUDRUMS track's own fader and pan apply to every piece.
    let (bl, br) = crate::engine::dsp::pan_stereo(t.pan);
    for p in plan.pieces.iter_mut() {
        let (gl, gr) = crate::engine::dsp::pan_stereo(p.pan);
        let (db, pan, silent) = fader_pan(gl * bl, gr * br);
        p.volume_db += db + t.volume_db + t.gain_db;
        p.pan = pan;
        p.mute |= silent;
    }
    use nirudrums::params as dp;
    if values[dp::HUMANIZE] > 0.0 || values[dp::VARIATION] > 0.0 {
        plan.notes.push(
            "NIRUDRUMS' humanizing and variation do not carry over (FEEL can humanize the notes)"
                .into(),
        );
    }
    if (0..dp::PIECES).any(|p| values[dp::piece_param(p, dp::P_TUNE)] != 0.0) {
        plan.notes
            .push("NIRUDRUMS' tuning does not carry over (NIRUSAMPLE's TUNE does it)".into());
    }
    Ok(plan)
}

/// The NIRUDRUMS gains of a hit of instrument `ii` (left, right),
/// whether its channel is muted, and the Velocity amount.
fn gains(d: &nirudrums::formats::Desc, ii: usize, values: &[f32]) -> (f32, f32, bool, f32) {
    use nirudrums::kit as dk;
    use nirudrums::params as dp;
    let ins = &d.kit.instruments[ii];
    let reg = ins.regions.first().copied();
    let plevel = values[dp::piece_param(ins.piece, dp::P_LEVEL)];
    let mut mute = plevel <= -36.0 + 1e-3;
    let pg = niruaudio::dsp::db_to_gain(plevel);
    // The sample's mixer channel (as the loader routes a Direct sample).
    let (path, piece) = reg
        .and_then(|r| d.specs.get(r.sample as usize))
        .map(|(_, s)| match s {
            nirudrums::formats::Spec::Direct { path, piece } => (Some(path.clone()), *piece),
            nirudrums::formats::Spec::Mics(m) => (m.first().map(|x| x.0.clone()), ins.piece),
        })
        .unwrap_or((None, ins.piece));
    let mono = path
        .as_deref()
        .and_then(|p| niruaudio::stream::wav::header_of(p).ok())
        .is_none_or(|h| h.channels == 1);
    let pan = reg.map(|r| r.pan).unwrap_or(0.0);
    let (mut gl, mut gr) = if mono { dk::pan_gains(pan) } else { (1.0, 1.0) };
    if !mono && pan != 0.0 {
        if pan > 0.0 {
            gl *= 1.0 - pan;
        } else {
            gr *= 1.0 + pan;
        }
    }
    let bus = dk::piece_bus(piece);
    let lvl = values[dp::bus_param(bus, dp::B_LEVEL)];
    let solo = (0..dp::BUSES).any(|b| values[dp::bus_param(b, dp::B_SOLO)] >= 0.5);
    if lvl <= -48.0 + 1e-3
        || values[dp::bus_param(bus, dp::B_MUTE)] >= 0.5
        || (solo && values[dp::bus_param(bus, dp::B_SOLO)] < 0.5)
        || values[dp::bus_param(bus, dp::B_MAIN)] < 0.5
    {
        mute = true;
    }
    let bg = niruaudio::dsp::db_to_gain(lvl);
    let th = (values[dp::bus_param(bus, dp::B_PAN)] / 100.0 + 1.0) * std::f32::consts::FRAC_PI_4;
    let (tl, tr) = (
        th.cos() * std::f32::consts::SQRT_2,
        th.sin() * std::f32::consts::SQRT_2,
    );
    let out = niruaudio::dsp::db_to_gain(values[dp::OUTPUT]);
    let g = pg * bg * out;
    let veltrack = reg.map(|r| r.veltrack).unwrap_or(1.0);
    let vel = (veltrack * values[dp::DYNAMICS] / 60.0 * 100.0).clamp(0.0, 200.0);
    (gl * tl * g, gr * tr * g, mute, vel)
}

/// The first sample file of instrument `ii`.
fn first_file(d: &nirudrums::formats::Desc, ii: usize) -> Option<PathBuf> {
    let r = d.kit.instruments.get(ii)?.regions.first()?;
    match &d.specs.get(r.sample as usize)?.1 {
        nirudrums::formats::Spec::Direct { path, .. } => Some(path.clone()),
        nirudrums::formats::Spec::Mics(m) => m.first().map(|x| x.0.clone()),
    }
}

/// The instrument NIRUDRUMS plays for `key` with Mapping `map`.
fn resolve(map: usize, key: u8, kit: &nirudrums::kit::KitData) -> Option<usize> {
    use nirudrums::mapping::{Play, Target};
    match nirudrums::mapping::resolve(map, key, kit)? {
        Play::Instrument(i, _) => Some(i),
        Play::Target(Target::Art(a) | Target::Flam(a)) => kit.for_art(a),
        Play::Target(Target::HatVar) => kit.for_art(nirudrums::kit::HAT_CLOSED),
        Play::Target(_) => None,
    }
}

/// A piece id from a sample file (`HAT_Closed_v1_rr1` → `HAT`).
fn piece_of_file(p: &Path) -> Option<(String, Option<String>)> {
    let stem = p.file_stem()?.to_string_lossy().into_owned();
    let folder = p
        .parent()
        .and_then(|x| x.file_name())
        .map(|x| x.to_string_lossy().into_owned());
    let n = drumpack::parse_name(&stem, folder.as_deref())?;
    Some((n.piece_id(), n.art))
}

fn plan_sfz(kit: &Path, used: &[u8], values: &[f32]) -> Result<Plan, String> {
    use nirudrums::params as dp;
    let mut d = nirudrums::formats::sfz(kit)?;
    d.kit.build_art_map();
    let map = values[dp::MAPPING].round().max(0.0) as usize;
    let dir = kit.parent().unwrap_or(Path::new(".")).to_path_buf();
    let file = kit
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let keys: Vec<u8> = if used.is_empty() {
        (0..128u8)
            .filter(|&k| d.kit.key_map[k as usize] != nirudrums::kit::NONE)
            .collect()
    } else {
        used.to_vec()
    };
    // (group, label, role, [(sfz key, played key)], first instrument)
    struct G {
        id: String,
        pairs: Vec<(u8, u8)>,
        first: usize,
        hat: bool,
    }
    let mut groups: Vec<G> = Vec::new();
    let mut notes = Vec::new();
    for &k in &keys {
        let Some(ii) = resolve(map, k, &d.kit) else {
            continue;
        };
        let Some(src) = (0..128u8).find(|&n| d.kit.key_map[n as usize] as usize == ii) else {
            notes.push(format!("key {k}: its sound is not on a key of the SFZ"));
            continue;
        };
        let ins = &d.kit.instruments[ii];
        let hat = ins.art.is_some_and(nirudrums::kit::is_hat);
        let id = match first_file(&d, ii).as_deref().and_then(piece_of_file) {
            // Every hi-hat is one piece (they choke each other).
            Some((id, _)) if hat => id.split('_').next().unwrap_or("HAT").to_string(),
            Some((id, _)) => id,
            None if hat => "HAT".into(),
            None => {
                let n = row_name(&ins.name);
                if n.is_empty() {
                    format!("KEY {src}")
                } else {
                    n
                }
            }
        };
        match groups.iter_mut().find(|g| g.id.eq_ignore_ascii_case(&id)) {
            Some(g) => g.pairs.push((src, k)),
            None => groups.push(G {
                id,
                pairs: vec![(src, k)],
                first: ii,
                hat,
            }),
        }
    }
    let cc_on = values[dp::HAT_CC] >= 0.5 && map < nirudrums::mapping::KIT_MAP;
    let pieces = groups
        .into_iter()
        .map(|g| {
            let (l, r, mute, velocity) = gains(&d, g.first, values);
            let (db, pan, silent) = fader_pan(l, r);
            let spec = g
                .pairs
                .iter()
                .map(|(a, b)| {
                    if a == b {
                        a.to_string()
                    } else {
                        format!("{a}>{b}")
                    }
                })
                .collect::<Vec<_>>()
                .join(",");
            let role = role_of_piece(&g.id).or(if g.hat { Some(Role::Hihat) } else { None });
            PieceTrack {
                label: label_of(&g.id),
                dir: dir.clone(),
                piece: format!("sfz:{file}:{spec}"),
                map: String::new(),
                keys: g.pairs.iter().map(|x| x.1).collect(),
                velocity,
                cycle: true,
                cc4: cc_on && g.hat,
                volume_db: db,
                pan,
                mute: mute || silent,
                role: role.or_else(|| g.pairs.first().map(|x| Role::of_gm_key(x.1))),
            }
        })
        .collect();
    Ok(Plan {
        kit: kit_name(kit),
        pieces,
        notes,
    })
}

fn kit_name(kit: &Path) -> String {
    let n = if kit.is_dir() {
        kit.file_name()
    } else {
        kit.file_stem()
    }
    .map(|n| n.to_string_lossy().into_owned())
    .unwrap_or_default();
    let n = n.strip_prefix("NIRU-DS-").unwrap_or(&n).to_string();
    let n = row_name(&n);
    if n.is_empty() {
        "KIT".into()
    } else {
        n.chars().take(24).collect()
    }
}

/// Pieces of the layered pack `dir` on keys: (piece index, art index,
/// played key).
fn pack_plan(
    d: &drumpack::DrumPack,
    rows: &[(usize, usize, u8)],
    mics: &[(usize, Vec<(usize, f32)>)],
    name: &str,
    velocity: f32,
) -> Plan {
    let mut order: Vec<usize> = Vec::new();
    for r in rows {
        if !order.contains(&r.0) {
            order.push(r.0);
        }
    }
    let pieces = order
        .into_iter()
        .map(|pi| {
            let p = &d.pieces[pi];
            let single = p.arts.len() == 1;
            let mut map: Vec<(String, Vec<u8>)> = Vec::new();
            for r in rows.iter().filter(|r| r.0 == pi) {
                let a = if single {
                    String::new()
                } else {
                    p.arts[r.1].name.clone()
                };
                match map.iter_mut().find(|m| m.0 == a) {
                    Some(m) => m.1.push(r.2),
                    None => map.push((a, vec![r.2])),
                }
            }
            let keys = rows.iter().filter(|r| r.0 == pi).map(|r| r.2).collect();
            // v1.1: the mic layers the kit map plays with the piece, at
            // its levels (the others off); none said: the pack's own.
            let mic_map: Vec<(String, Option<f32>)> = match mics.iter().find(|m| m.0 == pi) {
                Some((_, on)) => p
                    .mics
                    .iter()
                    .map(|pm| {
                        (
                            d.mics[pm.mic].folder.clone(),
                            on.iter().find(|x| x.0 == pm.mic).map(|x| x.1),
                        )
                    })
                    .collect(),
                None => Vec::new(),
            };
            PieceTrack {
                label: label_of(&p.id),
                dir: d.dir.clone(),
                piece: p.id.clone(),
                map: drumpack::PieceMap {
                    keys: map,
                    mics: mic_map,
                }
                .text(),
                keys,
                velocity: d
                    .toml
                    .piece(&p.id)
                    .and_then(|t| t.velocity)
                    .or(d.toml.velocity)
                    .or(d.sfz_veltrack)
                    .unwrap_or(velocity),
                cycle: d
                    .toml
                    .round_robin
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case("cycle")),
                cc4: false,
                volume_db: 0.0,
                pan: 0.0,
                mute: false,
                role: d
                    .toml
                    .piece(&p.id)
                    .and_then(|t| t.role.as_deref())
                    .and_then(|r| role_of_group(r, &p.id))
                    .or_else(|| role_of_group(&p.role, &p.id)),
            }
        })
        .collect();
    Plan {
        kit: name.to_string(),
        pieces,
        notes: Vec::new(),
    }
}

// 1.16 drums2
/// A NIRUDRUMS 2.0 kit (text slot `kitspec`): each drum from its own pack,
/// on its keys, with its level, pan, mic layers and MATCH LEVEL.
fn plan_spec(text: &str, used: &[u8], project: &Path) -> Result<Plan, String> {
    let spec = nirudrums::pack::KitSpec::parse(text);
    let mut packs: Vec<(String, std::sync::Arc<drumpack::DrumPack>)> = Vec::new();
    let mut pieces = Vec::new();
    let mut notes = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for sp in &spec.pieces {
        let keys: Vec<u8> = sp
            .keys
            .iter()
            .flat_map(|(_, k)| k.iter().copied())
            .filter(|k| used.is_empty() || used.contains(k))
            .collect();
        if keys.is_empty() {
            continue;
        }
        let d = match packs.iter().find(|(r, _)| *r == sp.pack) {
            Some((_, d)) => d.clone(),
            None => {
                let d = match drumpack::resolve_pack(&sp.pack, Some(project))
                    .and_then(|dir| drumpack::read(&dir))
                {
                    Ok(d) => std::sync::Arc::new(d),
                    Err(_) => {
                        missing.push(format!("{} ({})", sp.piece, sp.pack));
                        continue;
                    }
                };
                packs.push((sp.pack.clone(), d.clone()));
                d
            }
        };
        let Some(p) = d.pieces.iter().find(|p| p.id == sp.piece) else {
            missing.push(format!("{} ({})", sp.piece, sp.pack));
            continue;
        };
        let single = p.arts.len() == 1;
        let map: Vec<(String, Vec<u8>)> = sp
            .keys
            .iter()
            .map(|(a, ks)| {
                let a = if single { String::new() } else { a.clone() };
                let ks: Vec<u8> = ks
                    .iter()
                    .copied()
                    .filter(|k| used.is_empty() || used.contains(k))
                    .collect();
                (a, ks)
            })
            .filter(|(_, ks)| !ks.is_empty())
            .collect();
        // Mic layers: as the kit says, else the pack's own level and on.
        let mics: Vec<(String, Option<f32>)> = p
            .mics
            .iter()
            .map(|pm| {
                let m = &d.mics[pm.mic];
                let v = match sp.mic(m) {
                    Some(v) => v,
                    None => pm.on.then_some(pm.db),
                };
                (m.folder.clone(), v)
            })
            .collect();
        let matched = sp
            .match_db
            .and_then(|want| hardest_level(&d, p).map(|own| (want - own).clamp(-24.0, 24.0)))
            .unwrap_or(0.0);
        if sp.tune.abs() > 0.01 {
            notes.push(format!(
                "{} is tuned {:+.1} in NIRUDRUMS: set TUNE on its track",
                label_of(&p.id),
                sp.tune
            ));
        }
        pieces.push(PieceTrack {
            label: label_of(&p.id),
            dir: d.dir.clone(),
            piece: p.id.clone(),
            map: drumpack::PieceMap { keys: map, mics }.text(),
            keys,
            velocity: d
                .toml
                .piece(&p.id)
                .and_then(|t| t.velocity)
                .or(d.toml.velocity)
                .or(d.sfz_veltrack)
                .unwrap_or(25.0),
            cycle: d
                .toml
                .round_robin
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case("cycle")),
            cc4: false,
            volume_db: sp.level_db + matched,
            pan: sp.pan.clamp(-1.0, 1.0),
            mute: false,
            role: role_of_group(&sp.role, &p.id).or_else(|| role_of_group(&p.role, &p.id)),
        });
    }
    if !missing.is_empty() {
        notes.push(format!(
            "Not on this computer: {}. Run nirux samples sync, then KIT TO TRACKS again",
            missing.join(", ")
        ));
    }
    let name = if spec.name.trim().is_empty() {
        "KIT".to_string()
    } else {
        spec.name.to_uppercase()
    };
    Ok(Plan {
        kit: name,
        pieces,
        notes,
    })
}

/// The close peak (dB, first 30 ms) of a piece's hardest layer, as
/// NIRUDRUMS' MATCH LEVEL measures it.
fn hardest_level(d: &drumpack::DrumPack, p: &drumpack::Piece) -> Option<f32> {
    let a = p.arts.first()?;
    let top = a.files.iter().filter_map(|&f| d.files[f].n.layer).max();
    let f = a
        .files
        .iter()
        .copied()
        .find(|&f| d.files[f].n.layer == top && d.files[f].mic.is_none())?;
    let (ch, rate) = niruaudio::audiofile::decode_limit(&d.files[f].path, 48_000).ok()?;
    let n = (0.03 * rate as f32) as usize;
    let peak = ch
        .iter()
        .flat_map(|c| c.iter().take(n))
        .fold(0.0f32, |m, v| m.max(v.abs()));
    Some(20.0 * peak.max(1e-6).log10())
}

/// A NIRUDRUMS track playing a layered pack folder: the pieces by the
/// names of the files NIRUDRUMS plays for each key.
fn plan_pack(dir: &Path, used: &[u8], values: &[f32]) -> Result<Plan, String> {
    use nirudrums::params as dp;
    let d = drumpack::read(dir)?;
    let mut nd = nirudrums::formats::folder(dir)?;
    nd.kit.build_art_map();
    let map = values[dp::MAPPING].round().max(0.0) as usize;
    let keys: Vec<u8> = if used.is_empty() {
        (35..=81).collect()
    } else {
        used.to_vec()
    };
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let mut rows = Vec::new();
    let mut vel = 100.0;
    for &k in &keys {
        let Some(ii) = resolve(map, k, &nd.kit) else {
            continue;
        };
        let Some(f) = first_file(&nd, ii).map(|f| canon(&f)) else {
            continue;
        };
        vel = gains(&nd, ii, values).3;
        let place = d.pieces.iter().enumerate().find_map(|(pi, p)| {
            p.arts.iter().enumerate().find_map(|(ai, a)| {
                a.files
                    .iter()
                    .any(|&fi| canon(&d.files[fi].path) == f)
                    .then_some((pi, ai))
            })
        });
        if let Some((pi, ai)) = place {
            rows.push((pi, ai, k));
        }
    }
    Ok(pack_plan(&d, &rows, &[], &kit_name(dir), vel))
}

/// A kit map file (CSV or SFZ) of a layered pack: its keys.
fn plan_map(map: &Path, used: &[u8], _values: &[f32]) -> Result<Plan, String> {
    // The pack is the folder above the map that is one (an add-on's map
    // sits in a folder of the pack).
    let dir = map
        .ancestors()
        .skip(1)
        .find(|a| drumpack::is_kit_pack(a))
        .ok_or("the kit map is not in a drum pack")?;
    let d = drumpack::read(dir)?;
    let km = d
        .kits
        .iter()
        .find(|k| k.path == map || k.path.canonicalize().ok() == map.canonicalize().ok())
        .ok_or("no kit map there")?;
    let rows: Vec<(usize, usize, u8)> = km
        .rows
        .iter()
        .filter(|r| used.is_empty() || used.contains(&r.key))
        .map(|r| (r.piece, r.art, r.key))
        .collect();
    let mut mics: Vec<(usize, Vec<(usize, f32)>)> = Vec::new();
    for r in km
        .rows
        .iter()
        .filter(|r| used.is_empty() || used.contains(&r.key))
    {
        match mics.iter_mut().find(|m| m.0 == r.piece) {
            Some(m) => {
                for x in &r.mics {
                    if !m.1.iter().any(|y| y.0 == x.0) {
                        m.1.push(*x);
                    }
                }
            }
            None => mics.push((r.piece, r.mics.clone())),
        }
    }
    let mut plan = pack_plan(&d, &rows, &mics, &kit_name(map), 25.0);
    plan.notes.extend(km.warnings.iter().cloned());
    Ok(plan)
}

/// NIRUSAMPLE's state for a piece track.
pub fn piece_state(p: &PieceTrack) -> Option<String> {
    use nirusample::params as sp;
    let e = crate::plugins::find("nirusample")?;
    let base = e.default_state();
    let st = e.preset_state(&base, "Init").unwrap_or(base);
    let (rel, abs) = nirusample::multi::home::slots_for(&p.dir, &nirusample::multi::home::home());
    let mut st = set_string(&st, "pack", &rel);
    st = set_string(&st, "pack_abs", &abs);
    st = set_string(&st, "piece", &p.piece);
    st = set_string(&st, "piece_map", &p.map);
    Some(e.with_values(&st, |v| {
        let mut v = v.to_vec();
        let mut set = |i: usize, x: f32| {
            if let Some(s) = v.get_mut(i) {
                *s = x;
            }
        };
        set(sp::MODE, sp::M_MULTI as f32);
        set(sp::SUSTAIN, 100.0);
        set(sp::VOICE_MODE, 0.0);
        set(sp::VOICES, 2.0);
        set(sp::VELOCITY, p.velocity);
        set(sp::LAYER_XF, 0.0);
        set(sp::VEL_CURVE, 0.0);
        set(sp::RR_MODE, if p.cycle { 1.0 } else { 0.0 });
        set(sp::HAT_CC4, if p.cc4 { 1.0 } else { 0.0 });
        v
    }))
}

/// The notes of `c` on `keys` (None: none there). The CC lanes go with
/// the hi-hat (CC4) only when `cc` is true.
fn clip_for(c: &Clip, keys: &[u8], cc: bool) -> Option<Clip> {
    let mut n = c.clone();
    n.id = 0;
    let mut any = false;
    if let ClipData::Midi { takes, .. } = &mut n.data {
        for t in takes.iter_mut() {
            t.notes.retain(|x| keys.contains(&x.2));
            if !cc {
                t.cc.clear();
            }
        }
        any = takes
            .get(c.take.min(takes.len().saturating_sub(1)))
            .is_some_and(|t| !t.notes.is_empty())
            || n.played_midi().is_some_and(|m| !m.notes.is_empty());
    }
    // A comp across takes plays notes of several takes.
    any.then_some(n)
}

/// The one undo step of KIT TO TRACKS for track `src`: the piece tracks
/// after it, and the folder. Returns the op and the new tracks' names.
pub fn ops(p: &Project, src: u32, plan: &Plan, split: bool) -> Result<Op, String> {
    let t = p.track(src).ok_or("the track is gone")?;
    let slot = t.instrument.as_ref().map(|s| s.id).ok_or("no instrument")?;
    let at0 = p.track_index(src).ok_or("the track is gone")? + 1;
    let mut sim = p.clone();
    let mut ops: Vec<Op> = Vec::new();
    let mut ids: Vec<u32> = Vec::new();
    let push = |sim: &mut Project, ops: &mut Vec<Op>, op: Op| -> Result<(), String> {
        crate::ops::apply(sim, &op)?;
        ops.push(op);
        Ok(())
    };
    let feel_ok = !p.feel.as_ref().is_some_and(|f| f.locked);
    let src_feel = t.x.feel;
    for (k, pc) in plan.pieces.iter().enumerate() {
        let before = sim.clone();
        push(
            &mut sim,
            &mut ops,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: free_name(&before, &pc.label),
                plugin: Some("nirusample".into()),
                index: Some(at0 + k),
            },
        )?;
        let id = *new_ids(&before, &sim).first().ok_or("no new track")?;
        ids.push(id);
        let ns = sim
            .track(id)
            .and_then(|x| x.instrument.as_ref())
            .map(|s| s.id)
            .ok_or("no instrument")?;
        let state = piece_state(pc).ok_or("NIRUSAMPLE is not built in")?;
        push(&mut sim, &mut ops, Op::SetSlotState { id: ns, state })?;
        if pc.volume_db.abs() > 1e-6 {
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id,
                    field: TrackField::Volume(pc.volume_db),
                },
            )?;
        }
        if pc.pan != 0.0 {
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id,
                    field: TrackField::Pan(pc.pan),
                },
            )?;
        }
        if pc.mute {
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id,
                    field: TrackField::Mute(true),
                },
            )?;
        }
        // Where the kit played (a bus), the piece plays too.
        if let Some(o) = t.output.filter(|o| Some(*o) != t.x.parent) {
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id,
                    field: TrackField::Output(Some(o)),
                },
            )?;
        }
        if split {
            let cc = pc.cc4 || pc.role == Some(Role::Hihat);
            for c in t.clips.iter().filter(|c| c.is_midi()) {
                if let Some(clip) = clip_for(c, &pc.keys, cc) {
                    push(&mut sim, &mut ops, Op::AddClip { track: id, clip })?;
                }
            }
            if let (true, Some(f), Some(role)) = (feel_ok, src_feel, pc.role) {
                let mut nf = TrackFeel::new(role);
                nf.amount = f.amount;
                nf.on = f.on;
                push(
                    &mut sim,
                    &mut ops,
                    Op::SetTrack {
                        id,
                        field: TrackField::Feel(Some(nf)),
                    },
                )?;
            }
        } else {
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id,
                    field: TrackField::MidiFrom(Some(src)),
                },
            )?;
        }
    }
    if split {
        push(
            &mut sim,
            &mut ops,
            Op::SetTrack {
                id: src,
                field: TrackField::Mute(true),
            },
        )?;
        if feel_ok && src_feel.is_some() {
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id: src,
                    field: TrackField::Feel(None),
                },
            )?;
        }
    } else {
        push(&mut sim, &mut ops, Op::BypassSlot { id: slot, on: true })?;
        let base = format!("{} {MIDI_SUFFIX}", t.name);
        let name: String = if t.name.ends_with(MIDI_SUFFIX) {
            t.name.clone()
        } else {
            base.chars().take(32).collect()
        };
        push(
            &mut sim,
            &mut ops,
            Op::SetTrack {
                id: src,
                field: TrackField::Name(name),
            },
        )?;
        // The rows of the drum grid named after the pieces (FEEL gives
        // each note its piece's role by them).
        let mut drum = t.drum.clone();
        for pc in &plan.pieces {
            for (k, n) in row_names(pc) {
                drum.names.entry(k).or_insert(n);
            }
        }
        if drum != t.drum {
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id: src,
                    field: TrackField::Drum(drum),
                },
            )?;
        }
    }
    // Into a folder named after the kit (ONE MIDI TRACK: with the MIDI
    // track first), when that works out where the track is.
    let mut members = Vec::new();
    if !split {
        members.push(src);
    }
    members.extend(ids.iter().copied());
    let folder = Op::NewFolder {
        ids: members,
        name: free_name(&sim, &plan.kit),
        index: None,
    };
    if crate::ops::apply(&mut sim, &folder).is_ok() {
        ops.push(folder);
    }
    Ok(Op::Batch { ops })
}

/// The drum grid's row names for a piece track's keys: the piece and
/// its articulation (`HAT CLOSED`, `KICK BLACKEARTH`).
pub fn row_names(pc: &PieceTrack) -> Vec<(u8, String)> {
    if let Some(rest) = pc.piece.strip_prefix("sfz:") {
        let (file, keys) = rest.rsplit_once(':').unwrap_or((rest, ""));
        let names = sfz_row_names(&pc.dir.join(file));
        return keys
            .split(',')
            .filter_map(|e| {
                let (a, b) = e.split_once('>').unwrap_or((e, e));
                let (a, b) = (a.trim().parse::<u8>().ok()?, b.trim().parse::<u8>().ok()?);
                let n = names
                    .iter()
                    .find(|x| x.0 == a)
                    .map(|x| x.1.clone())
                    .unwrap_or_else(|| pc.label.clone());
                Some((b, n))
            })
            .collect();
    }
    drumpack::PieceMap::parse(&pc.map)
        .keys
        .into_iter()
        .flat_map(|(a, ks)| {
            let n = if a.is_empty() {
                pc.label.clone()
            } else {
                format!("{} {}", pc.label, a.to_uppercase())
            };
            ks.into_iter().map(move |k| (k, n.clone()))
        })
        .collect()
}

/// The labels of the rows of an SFZ kit: the articulation of
/// each key's files (`HAT_Closed_v1` → `CLOSED`).
pub fn sfz_row_names(kit: &Path) -> Vec<(u8, String)> {
    let s = niruaudio::sfz::parse(kit);
    let off = s.note_offset();
    let mut out: Vec<(u8, String)> = Vec::new();
    for r in &s.regions {
        let (Some(sample), Some(k)) = (r.get("sample"), r.key("key").or_else(|| r.key("lokey")))
        else {
            continue;
        };
        let k = k + off;
        if !(0..128).contains(&k) || out.iter().any(|x| x.0 == k as u8) {
            continue;
        }
        let p = s.sample_path(sample);
        if let Some((id, art)) = piece_of_file(&p) {
            let mut n = row_name(&id);
            if let Some(a) = art {
                n.push(' ');
                n.push_str(&a.to_uppercase());
            }
            out.push((k as u8, n));
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests;
