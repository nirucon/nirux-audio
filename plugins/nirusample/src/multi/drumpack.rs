//! NIRU-DS drum packs (format v1.1, `docs/DRUMPACK.md`): a folder of
//! drum hits named `<GROUP>_<Name>[_<Variant>]_v<LAYER>_rr<TAKE>.wav`
//! becomes pieces (one drum each: a kick, a snare in one treatment, the
//! hi-hat with all its articulations, the ride with bow, bell and edge),
//! each with its velocity layers and round robins, played by NIRUSAMPLE
//! as one sound on one channel.
//!
//! Nothing here knows a particular pack: groups, articulations and roles
//! come from the names through the keyword table (`GROUPS`), the layer
//! ranges are split evenly unless a kit SFZ or `pack.toml` says
//! otherwise, and kit maps (`*.csv` with `MIDI,Instrument,Version,
//! Layers,RR`, `*.sfz`) in the top folder are found by themselves.
//! Unknown groups and names load as plain layered pieces.
//!
//! A piece is chosen by its id (`KICK_BlackEarth`, `SNARE_FrozenLake_RAW`,
//! `HAT`) in the `piece` text slot, or as keys of a kit SFZ
//! (`sfz:FROST.sfz:42,44,46`), which plays those regions exactly as the
//! SFZ has them (NIRUDAW's KIT TO TRACKS). `piece_map` can give the keys
//! each articulation plays (`Closed=42,Open=46+47`, `=36` for a piece
//! with one articulation), and the level of each mic layer
//! (`mic:Room=-12`, `mic:Crushed=off`).
//!
//! The pack reader itself is shared (`niruaudio::drumpack`): NIRUDRUMS
//! and NIRUDAW read packs the same way.
use super::pack::{self, ArtDesc, PackDesc, PackToml, ZoneDesc, ZoneLoop};
pub use niruaudio::drumpack::*;
use std::path::Path;

// ---------------------------------------------------------------- playing

/// What a piece plays besides its zones: its articulations' keys and
/// openness, what chokes what, the pack's defaults.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumDesc {
    pub id: String,
    pub label: String,
    pub role: String,
    pub cymbal: bool,
    /// (name, keys, openness, hat role) per articulation.
    pub arts: Vec<(String, Vec<u8>, Option<f32>, HatRole)>,
    pub crossfade: u8,
    /// Velocity amount (%), when the pack or the kit SFZ gives one.
    pub velocity: Option<f32>,
    /// Round robin by cycle (SFZ seq_position) rather than at random.
    pub cycle: bool,
    pub choke_s: f32,
    /// The mic layers that play with it: (name, dB).
    pub mics: Vec<(String, f32)>,
}

/// The `piece_map` text: `sfz=FILE` and `Art=key+key` entries, comma
/// separated (`=36` for a piece with one articulation).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PieceMap {
    pub keys: Vec<(String, Vec<u8>)>,
    /// Mic layers by name or folder: Some(dB), or None (off).
    pub mics: Vec<(String, Option<f32>)>,
}

impl PieceMap {
    pub fn parse(s: &str) -> PieceMap {
        let mut m = PieceMap::default();
        for e in s.split([',', ';', '\n']).map(str::trim) {
            if let Some(rest) = e.strip_prefix("mic:") {
                if let Some((n, v)) = rest.split_once('=') {
                    let v = v.trim();
                    let db = if v.eq_ignore_ascii_case("off") {
                        None
                    } else {
                        match v.trim_end_matches("dB").trim().parse::<f32>() {
                            Ok(x) => Some(x.clamp(-60.0, 12.0)),
                            Err(_) => continue,
                        }
                    };
                    m.mics.push((n.trim().to_string(), db));
                }
            } else if let Some(k) = parse_key_entry(e) {
                m.keys.push(k);
            }
        }
        m
    }
    pub fn text(&self) -> String {
        self.keys
            .iter()
            .map(|(a, k)| {
                format!(
                    "{a}={}",
                    k.iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join("+")
                )
            })
            .chain(self.mics.iter().map(|(n, db)| match db {
                Some(x) => format!("mic:{n}={x}"),
                None => format!("mic:{n}=off"),
            }))
            .collect::<Vec<_>>()
            .join(",")
    }
    /// The level of mic layer `m` of the pack (its name or folder), when
    /// the map says.
    pub fn mic(&self, m: &MicLayer) -> Option<Option<f32>> {
        self.mics
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&m.name) || n.eq_ignore_ascii_case(&m.folder))
            .map(|x| x.1)
    }
    fn get(&self, art: &str, single: bool) -> Option<&Vec<u8>> {
        self.keys
            .iter()
            .find(|(a, _)| a.eq_ignore_ascii_case(art) || (single && a.is_empty()))
            .map(|(_, k)| k)
    }
}

/// The piece `id` of pack `d` with its keys from `map` (empty: the
/// pack's own), as zones for `inst::build`.
pub fn piece_desc(d: &DrumPack, id: &str, map: &PieceMap) -> Result<(PackDesc, DrumDesc), String> {
    let p = d
        .pieces
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id))
        .ok_or_else(|| format!("no piece {id} in {}", d.name))?;
    let mut arts = p.arts.clone();
    let single = arts.len() == 1;
    if !map.keys.is_empty() {
        for a in arts.iter_mut() {
            a.keys = map.get(&a.name, single).cloned().unwrap_or_default();
        }
        // An articulation the map does not name is not played.
        if !single {
            arts.retain(|a| !a.keys.is_empty());
        }
    }
    // Choke groups: every articulation that chokes another shares a group
    // with the others choking the same ones (SFZ has one off_by a zone).
    let idx = |n: &str| arts.iter().position(|a| a.name.eq_ignore_ascii_case(n));
    let mut group = vec![0u32; arts.len()];
    let mut off_by = vec![0u32; arts.len()];
    let mut next = 1u32;
    for (chokers, choked) in &p.chokes {
        let cs: Vec<usize> = chokers.iter().filter_map(|n| idx(n)).collect();
        let ts: Vec<usize> = choked.iter().filter_map(|n| idx(n)).collect();
        if cs.is_empty() || ts.is_empty() {
            continue;
        }
        // Join a group one of them is in already.
        let g = cs
            .iter()
            .map(|&c| group[c])
            .chain(ts.iter().map(|&t| off_by[t]))
            .find(|&g| g != 0)
            .unwrap_or_else(|| {
                next += 1;
                next - 1
            });
        for &c in &cs {
            group[c] = g;
        }
        for &t in &ts {
            off_by[t] = g;
        }
    }
    // v1.1: the mic layers that play with every hit, at their level
    // (the map's, else the pack's for this piece).
    let mics: Vec<(usize, f32)> = p
        .mics
        .iter()
        .filter_map(|pm| {
            let level = match map.mic(&d.mics[pm.mic]) {
                Some(l) => l,
                None => pm.on.then_some(pm.db),
            };
            level.map(|db| (pm.mic, db))
        })
        .collect();
    let mut zones = Vec::new();
    for (ai, a) in arts.iter().enumerate() {
        let ranges = layer_ranges(d, p, a);
        let spans: Vec<(u8, u8)> = if a.keys.is_empty() {
            vec![(0, 127)]
        } else {
            a.keys.iter().map(|&k| (k, k)).collect()
        };
        for (li, &(layer, _)) in a.layers.iter().enumerate() {
            let (lovel, hivel) = ranges.get(li).copied().unwrap_or((1, 127));
            let mut takes: Vec<usize> = a
                .files
                .iter()
                .copied()
                .filter(|&f| d.files[f].n.layer.unwrap_or(1) == layer)
                .collect();
            takes.sort_by_key(|&f| d.files[f].n.take.unwrap_or(1));
            takes.dedup_by_key(|f| d.files[*f].n.take.unwrap_or(1));
            let n = takes.len().min(255) as u8;
            for (ti, &f) in takes.iter().enumerate().take(255) {
                for &(lo, hi) in &spans {
                    let mut z = ZoneDesc::new(d.files[f].path.clone(), lo);
                    z.lokey = lo;
                    z.hikey = hi;
                    z.center = 60.0;
                    z.keytrack = 0.0;
                    z.lovel = lovel;
                    z.hivel = hivel;
                    z.seq_len = n;
                    z.seq_pos = ti as u8 + 1;
                    z.looping = ZoneLoop::OneShot;
                    z.group = group[ai];
                    z.off_by = off_by[ai];
                    // The same hit from the other mics: the same layer and
                    // turn, so they always sound together; their start
                    // (the room's delay) stays as recorded.
                    for &(m, db) in &mics {
                        if let Some(mf) = mic_file(d, f, m) {
                            let mut zm = z.clone();
                            zm.path = d.files[mf].path.clone();
                            zm.gain = niruaudio::dsp::db_to_gain(db);
                            zones.push(zm);
                        }
                    }
                    zones.push(z);
                }
            }
        }
    }
    if zones.is_empty() {
        return Err(format!("{}: no articulation plays", p.label));
    }
    let toml = d.toml.piece(&p.id);
    let mut warnings = d.warnings.clone();
    warnings.extend(p.warnings.iter().cloned());
    let desc = PackDesc {
        dir: d.dir.clone(),
        name: p.label.clone(),
        format: "NIRU-DS",
        toml: PackToml {
            name: Some(p.label.clone()),
            source: d.name.clone(),
            description: format!("{} from {}", p.label, d.name),
            loop_mode: pack::LoopMode::None,
            ..pack::parse_toml(
                &std::fs::read_to_string(d.dir.join("pack.toml")).unwrap_or_default(),
                &mut Vec::new(),
            )
        },
        arts: vec![ArtDesc {
            name: p.label.clone(),
            zones,
        }],
        modwheel: Vec::new(),
        warnings,
        drum: None,
    };
    let dd = DrumDesc {
        id: p.id.clone(),
        label: p.label.clone(),
        role: p.role.clone(),
        cymbal: p.cymbal,
        arts: arts
            .iter()
            .map(|a| (a.name.clone(), a.keys.clone(), a.open, a.hat))
            .collect(),
        crossfade: toml
            .and_then(|t| t.crossfade)
            .or(d.toml.crossfade)
            .unwrap_or(0),
        velocity: toml
            .and_then(|t| t.velocity)
            .or(d.toml.velocity)
            .or(d.sfz_veltrack),
        cycle: d.toml.round_robin.as_deref() == Some("cycle"),
        choke_s: d.toml.choke_ms.map(|m| m * 0.001).unwrap_or(CHOKE_S),
        mics: mics
            .iter()
            .map(|&(m, db)| (d.mics[m].name.clone(), db))
            .collect(),
    };
    Ok((desc, dd))
}

/// A piece made of keys of an SFZ kit (`sfz:FILE:42,44,46`): those regions
/// exactly as the SFZ has them (layers, round robins in sequence, chokes,
/// gains), each on its own key. `42>46` plays the SFZ's key 42 on MIDI
/// key 46 (a drum map that is not the kit's own). NIRUDAW's KIT TO TRACKS
/// uses it so the tracks play what NIRUDRUMS played.
pub fn sfz_piece(dir: &Path, spec: &str) -> Result<(PackDesc, DrumDesc), String> {
    let rest = spec.strip_prefix("sfz:").ok_or("not an SFZ piece")?;
    let (file, keys) = rest.rsplit_once(':').unwrap_or((rest, ""));
    let path = dir.join(file);
    if !path.is_file() {
        return Err(format!("{file}: not found"));
    }
    // (the SFZ's key, the key it plays on)
    let pairs: Vec<(u8, u8)> = keys
        .split(['+', ','])
        .filter_map(|k| {
            let (a, b) = k.split_once('>').unwrap_or((k, k));
            Some((a.trim().parse::<u8>().ok()?, b.trim().parse::<u8>().ok()?))
        })
        .filter(|&(a, b)| a < 128 && b < 128)
        .collect();
    let s = niruaudio::sfz::parse(&path);
    let off = s.note_offset();
    let mut zones = Vec::new();
    let mut per_key: Vec<(u8, String)> = Vec::new();
    let mut veltrack = None;
    let mut release = 0.0f32;
    for r in &s.regions {
        let Some(sample) = r.get("sample") else {
            continue;
        };
        if sample.starts_with('*') {
            continue;
        }
        let trig = r.get("trigger").unwrap_or("attack").to_ascii_lowercase();
        if trig == "release" || trig == "release_key" {
            continue;
        }
        let (lo, hi) = match r.key("key") {
            Some(k) => (k, k),
            None => (r.key("lokey").unwrap_or(0), r.key("hikey").unwrap_or(127)),
        };
        let p = s.sample_path(sample);
        if !is_audio(&p) {
            continue;
        }
        for key in lo..=hi.min(lo + 23) {
            let k = key + off;
            if !(0..128).contains(&k) {
                continue;
            }
            let all = [(k as u8, k as u8)];
            let on: &[(u8, u8)] = if pairs.is_empty() { &all } else { &pairs };
            for &(_, k) in on.iter().filter(|x| x.0 == k as u8) {
                let mut z = ZoneDesc::new(p.clone(), k);
                z.center = 60.0;
                z.keytrack = 0.0;
                z.lovel = r.num("lovel").unwrap_or(1.0).clamp(1.0, 127.0) as u8;
                z.hivel = r.num("hivel").unwrap_or(127.0).clamp(1.0, 127.0) as u8;
                z.seq_len = r.num("seq_length").unwrap_or(1.0).clamp(1.0, 255.0) as u8;
                z.seq_pos = r.num("seq_position").unwrap_or(1.0).clamp(1.0, 255.0) as u8;
                z.gain =
                    niruaudio::dsp::db_to_gain(r.num("volume").unwrap_or(0.0).clamp(-144.0, 12.0));
                z.offset = r.num("offset").unwrap_or(0.0).max(0.0) as u64;
                z.looping = ZoneLoop::OneShot;
                z.group = r.num("group").unwrap_or(0.0).max(0.0) as u32;
                z.off_by = r.num("off_by").unwrap_or(0.0).max(0.0) as u32;
                if veltrack.is_none() {
                    veltrack = r.num("amp_veltrack");
                }
                release = release.max(r.num("ampeg_release").unwrap_or(0.0));
                if !per_key.iter().any(|x| x.0 == k) {
                    let n = parse_name(
                        &stem(&p),
                        p.parent()
                            .and_then(|x| x.file_name())
                            .and_then(|x| x.to_str()),
                    );
                    per_key.push((
                        k,
                        n.map(|n| {
                            n.piece_id() + &n.art.map(|a| format!(" {a}")).unwrap_or_default()
                        })
                        .unwrap_or_else(|| format!("Key {k}")),
                    ));
                }
                zones.push(z);
            }
        }
    }
    if zones.is_empty() {
        return Err(format!("{file}: no regions on keys {keys}"));
    }
    per_key.sort_by_key(|x| x.0);
    // The label: the files' piece ("HAT", "KICK_BlackEarth"), else the
    // kit and its keys.
    let first = &per_key[0].1;
    let base = first.split(' ').next().unwrap_or(first).to_string();
    let same = per_key
        .iter()
        .all(|x| x.1.split(' ').next() == Some(base.as_str()));
    let kit = stem(&path);
    let label = if same && !base.starts_with("Key") {
        base.replace('_', " ")
    } else {
        format!(
            "{kit} {}",
            per_key
                .iter()
                .map(|x| x.0.to_string())
                .collect::<Vec<_>>()
                .join("+")
        )
    };
    let group = base.split('_').next().unwrap_or("").to_string();
    let gk = group_kind(&group);
    let arts = per_key
        .iter()
        .map(|(k, n)| {
            let a = n.split(' ').nth(1).unwrap_or("Hit").to_string();
            let kind = art_kind(&group, &a);
            (
                if per_key.len() == 1 {
                    "Hit".to_string()
                } else {
                    a
                },
                vec![*k],
                kind.and_then(|x| x.open),
                kind.map(|x| x.hat).unwrap_or_default(),
            )
        })
        .collect();
    let desc = PackDesc {
        dir: dir.to_path_buf(),
        name: label.clone(),
        format: "NIRU-DS",
        toml: PackToml {
            name: Some(label.clone()),
            source: kit.clone(),
            description: format!("{label} from {kit}"),
            loop_mode: pack::LoopMode::None,
            ..PackToml::default()
        },
        arts: vec![ArtDesc {
            name: label.clone(),
            zones,
        }],
        modwheel: Vec::new(),
        warnings: Vec::new(),
        drum: None,
    };
    let dd = DrumDesc {
        id: spec.to_string(),
        label,
        role: gk.role.to_string(),
        cymbal: gk.cymbal,
        arts,
        crossfade: 0,
        velocity: veltrack,
        cycle: true,
        // As NIRUDRUMS: the region's release, at least 30 ms.
        choke_s: release.max(CHOKE_S),
        mics: Vec::new(),
    };
    Ok((desc, dd))
}

/// Read the piece a project names: `sfz:` keys of a kit SFZ, or a piece
/// of the layered pack in `dir`.
pub fn load_piece(dir: &Path, piece: &str, map: &str) -> Result<PackDesc, String> {
    let (mut desc, dd) = if piece.starts_with("sfz:") {
        sfz_piece(dir, piece)?
    } else {
        let d = read(dir)?;
        piece_desc(&d, piece, &PieceMap::parse(map))?
    };
    desc.drum = Some(dd);
    Ok(desc)
}
