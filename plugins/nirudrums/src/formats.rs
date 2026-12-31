//! Kit formats: DrumGizmo, SFZ (a drum subset), Hydrogen and plain WAV
//! or FLAC folders. Each parser reads only text and file names and returns a
//! `Desc`: the kit's instruments, layers and regions, and for every
//! sample where its audio is. The loader reads the audio afterwards.
use crate::kit::*;
use crate::xml;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Where a sample's audio is.
#[derive(Clone, Debug, PartialEq)]
pub enum Spec {
    /// A mono or stereo file that is the piece's own sound.
    Direct { path: PathBuf, piece: usize },
    /// Mic channels: (file, channel in the file, kit channel).
    Mics(Vec<(PathBuf, u16, u16)>),
}

pub struct Desc {
    pub kit: KitData,
    /// One per sample, in sample order: (name, where).
    pub specs: Vec<(String, Spec)>,
    /// Instruments whose hits are sorted by measured loudness.
    pub by_level: Vec<usize>,
    /// Chokes between instruments (DrumGizmo): hit `.0` stops `.1`.
    pub chokes: Vec<(usize, usize)>,
    /// A hit does not choke its own instrument's voices (DrumGizmo,
    /// Hydrogen); SFZ off_by does.
    pub self_choke: bool,
    /// 2.0 MATCH LEVEL: kit drum (`Instrument::trim`) and the loudness
    /// (dB) its hardest layer is brought to.
    pub match_levels: Vec<(u16, f32)>,
}

impl Desc {
    pub fn new(name: &str, format: &'static str, path: &Path) -> Desc {
        let mut kit = KitData::empty(name);
        kit.format = format;
        kit.path = path.to_string_lossy().into_owned();
        Desc {
            kit,
            specs: Vec::new(),
            by_level: Vec::new(),
            chokes: Vec::new(),
            self_choke: false,
            match_levels: Vec::new(),
        }
    }
    pub fn add_sample(&mut self, name: &str, spec: Spec) -> u32 {
        self.specs.push((name.to_string(), spec));
        (self.specs.len() - 1) as u32
    }
}

/// What a path holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    DrumGizmo,
    Sfz,
    Hydrogen,
    Folder,
}

fn read_text(p: &Path) -> Result<String, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", file_name(p)))?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string_lossy().into_owned())
}

fn ext_is(p: &Path, e: &str) -> bool {
    p.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| x.eq_ignore_ascii_case(e))
}

/// A sample file NIRUDRUMS reads (WAV or FLAC).
pub fn is_audio(p: &Path) -> bool {
    ext_is(p, "wav") || ext_is(p, "flac")
}

/// Recognise a kit at `path` (a file, or a folder holding one).
pub fn detect(path: &Path) -> Option<(Kind, PathBuf)> {
    if path.is_file() {
        if ext_is(path, "sfz") {
            return Some((Kind::Sfz, path.to_path_buf()));
        }
        if ext_is(path, "xml") {
            let head: String = read_text(path).ok()?.chars().take(4096).collect();
            let low = head.to_lowercase();
            if low.contains("<drumkit_info") {
                return Some((Kind::Hydrogen, path.to_path_buf()));
            }
            if low.contains("<drumkit") {
                return Some((Kind::DrumGizmo, path.to_path_buf()));
            }
            return None;
        }
        if is_audio(path) {
            return path.parent().map(|d| (Kind::Folder, d.to_path_buf()));
        }
        return None;
    }
    if !path.is_dir() {
        return None;
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    // A Hydrogen kit folder has drumkit.xml with <drumkit_info>.
    for e in &entries {
        if e.is_file() && ext_is(e, "xml") {
            let name = file_name(e).to_lowercase();
            if name.contains("midimap") {
                continue;
            }
            if let Some(k) = detect(e) {
                if k.0 == Kind::Hydrogen || k.0 == Kind::DrumGizmo {
                    return Some(k);
                }
            }
        }
    }
    if let Some(s) = entries.iter().find(|e| e.is_file() && ext_is(e, "sfz")) {
        return Some((Kind::Sfz, s.clone()));
    }
    if has_wavs(path, 0) {
        return Some((Kind::Folder, path.to_path_buf()));
    }
    None
}

fn has_wavs(dir: &Path, depth: usize) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() && is_audio(&p) {
            return true;
        }
        if p.is_dir() && depth < 2 && has_wavs(&p, depth + 1) {
            return true;
        }
    }
    false
}

pub fn parse(kind: Kind, path: &Path) -> Result<Desc, String> {
    match kind {
        Kind::DrumGizmo => drumgizmo(path),
        Kind::Sfz => sfz(path),
        Kind::Hydrogen => hydrogen(path),
        Kind::Folder => folder(path),
    }
}

// ------------------------------------------------------------ DrumGizmo

fn find_midimap(dir: &Path, kit_file: &Path) -> Option<PathBuf> {
    let mut maps: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file() && ext_is(p, "xml") && file_name(p).to_lowercase().contains("midimap")
        })
        .collect();
    maps.sort();
    let stem = kit_file
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // "DRSKit_full.xml" goes with "Midimap_full.xml".
    let tail = stem.rsplit(['_', '-']).next().unwrap_or("").to_string();
    maps.iter()
        .find(|m| file_name(m).eq_ignore_ascii_case("midimap.xml"))
        .or_else(|| {
            maps.iter()
                .find(|m| !tail.is_empty() && file_name(m).to_lowercase().contains(&tail))
        })
        .or_else(|| {
            maps.iter()
                .find(|m| file_name(m).to_lowercase().contains("default"))
        })
        .or_else(|| maps.first())
        .cloned()
}

pub fn drumgizmo(path: &Path) -> Result<Desc, String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let root = xml::parse(&read_text(path)?).map_err(|e| format!("drumkit: {e}"))?;
    if !root.name.eq_ignore_ascii_case("drumkit") {
        return Err("not a DrumGizmo drumkit".into());
    }
    let name = root
        .attr("name")
        .map(str::to_string)
        .or_else(|| {
            root.child("metadata")
                .and_then(|m| m.child_text("title"))
                .map(str::to_string)
        })
        .unwrap_or_else(|| file_name(dir));
    let mut d = Desc::new(&name, "DrumGizmo", path);
    if let Some(sr) = root
        .attr("samplerate")
        .or_else(|| {
            root.child("metadata")
                .and_then(|m| m.child_text("samplerate"))
        })
        .and_then(|s| s.trim().parse::<f32>().ok())
    {
        d.kit.rate = sr;
    }
    let mut mics: Vec<String> = Vec::new();
    if let Some(chs) = root.child("channels") {
        for c in chs.children_named("channel") {
            if let Some(n) = c.attr("name") {
                if !mics.iter().any(|m| m == n) {
                    mics.push(n.to_string());
                }
            }
        }
    }
    let mut groups: HashMap<String, u32> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut pending_chokes: Vec<(usize, String)> = Vec::new();
    let Some(insts) = root.child("instruments") else {
        return Err("drumkit without instruments".into());
    };
    for ie in insts.children_named("instrument") {
        let iname = ie.attr("name").unwrap_or("").to_string();
        let Some(file) = ie.attr("file") else {
            continue;
        };
        let ipath = dir.join(file.replace('\\', "/"));
        let mut cmap: HashMap<String, String> = HashMap::new();
        for m in ie.children_named("channelmap") {
            if let (Some(i), Some(o)) = (m.attr("in"), m.attr("out")) {
                cmap.insert(i.to_string(), o.to_string());
            }
        }
        let doc = match read_text(&ipath).and_then(|t| xml::parse(&t)) {
            Ok(doc) => doc,
            Err(e) => {
                d.kit.warnings.push(format!("{iname}: {e}"));
                continue;
            }
        };
        let iname = if iname.is_empty() {
            doc.attr("name").unwrap_or("?").to_string()
        } else {
            iname
        };
        let idir = ipath.parent().unwrap_or(dir).to_path_buf();
        let mut ins = Instrument::new(&iname, art_from_name(&iname));
        let mut samples = Vec::new();
        doc.descendants("sample", &mut samples);
        for s in samples {
            let mut chans = Vec::new();
            for af in s.children_named("audiofile") {
                let (Some(ch), Some(f)) = (af.attr("channel"), af.attr("file")) else {
                    continue;
                };
                let out = cmap.get(ch).cloned().unwrap_or_else(|| ch.to_string());
                let k = match mics.iter().position(|m| *m == out) {
                    Some(k) => k,
                    None => {
                        mics.push(out);
                        mics.len() - 1
                    }
                };
                let fch = af
                    .attr("filechannel")
                    .and_then(|v| v.trim().parse::<u16>().ok())
                    .unwrap_or(1)
                    .max(1)
                    - 1;
                chans.push((idir.join(f.replace('\\', "/")), fch, k as u16));
                if chans.len() >= MAX_CH {
                    break;
                }
            }
            if chans.is_empty() {
                continue;
            }
            let sname = s.attr("name").unwrap_or("").to_string();
            let si = d.add_sample(&sname, Spec::Mics(chans));
            ins.regions.push(Region::new(si));
        }
        if ins.regions.is_empty() {
            d.kit.warnings.push(format!("{iname}: no samples"));
        }
        if let Some(g) = ie.attr("group").filter(|g| !g.is_empty()) {
            let n = groups.len() as u32 + 1;
            let id = *groups.entry(g.to_string()).or_insert(n);
            ins.group = id;
            ins.off_by = id;
        }
        let k = d.kit.instruments.len();
        if let Some(chs) = ie.child("chokes") {
            for c in chs.children_named("choke") {
                if let Some(t) = c.attr("instrument") {
                    pending_chokes.push((k, t.to_string()));
                }
            }
        }
        names.push(iname);
        d.by_level.push(k);
        d.kit.instruments.push(ins);
    }
    for (from, to) in pending_chokes {
        if let Some(t) = names.iter().position(|n| *n == to) {
            d.chokes.push((from, t));
        }
    }
    merge_hands(&mut d);
    d.kit.channels = route_mics(&mics);
    if let Some(mm) = find_midimap(dir, path) {
        if let Ok(doc) = read_text(&mm).and_then(|t| xml::parse(&t)) {
            for m in doc.children_named("map") {
                let (Some(n), Some(i)) = (m.attr("note"), m.attr("instr")) else {
                    continue;
                };
                let Ok(n) = n.trim().parse::<usize>() else {
                    continue;
                };
                if let Some(k) = names.iter().position(|x| x == i) {
                    if n < 128 && d.kit.key_map[n] == NONE {
                        d.kit.key_map[n] = k as u16;
                    }
                }
            }
        }
    }
    if d.kit.instruments.is_empty() {
        return Err("no instruments could be read".into());
    }
    Ok(d)
}

/// Instruments recorded per hand ("Snare-LH", "Snare-RH") become one
/// instrument whose hits know their hand; the other stays playable
/// through the kit's own map but gives up its articulation.
fn merge_hands(d: &mut Desc) {
    let n = d.kit.instruments.len();
    for a in 0..n {
        let Some((base, ha)) = hand_of(&d.kit.instruments[a].name) else {
            continue;
        };
        if d.kit.instruments[a].art.is_none() {
            continue;
        }
        for b in a + 1..n {
            let Some((bb, hb)) = hand_of(&d.kit.instruments[b].name) else {
                continue;
            };
            if bb != base || hb == ha || d.kit.instruments[b].art.is_none() {
                continue;
            }
            let mut extra: Vec<Region> = d.kit.instruments[b].regions.clone();
            for r in extra.iter_mut() {
                r.hand = hb;
            }
            let ins = &mut d.kit.instruments[a];
            for r in ins.regions.iter_mut() {
                r.hand = ha;
            }
            ins.regions.extend(extra);
            d.kit.instruments[b].art = None;
            break;
        }
    }
}

// ------------------------------------------------------------------ SFZ

/// "c4" = 60, "c#4", "db4", or a number.
pub fn sfz_key(v: &str) -> Option<i32> {
    niruaudio::sfz::key(v)
}

/// The opcodes of a region (shared with NIRUSAMPLE in `niruaudio::sfz`).
type SfzRegion = niruaudio::sfz::Ops;

pub fn sfz(path: &Path) -> Result<Desc, String> {
    let mut parsed = niruaudio::sfz::parse(path);
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "SFZ".into());
    let mut d = Desc::new(&name, "SFZ", path);
    d.self_choke = true;
    let note_offset = parsed.note_offset();
    let regions = std::mem::take(&mut parsed.regions);
    // Instruments per key; layers per velocity range.
    let mut per_key: Vec<Vec<(SfzRegion, i32)>> = vec![Vec::new(); 128];
    let mut samples: HashMap<PathBuf, u32> = HashMap::new();
    let mut skipped = 0;
    for r in regions {
        let Some(sample) = r.get("sample") else {
            continue;
        };
        if sample.starts_with('*') {
            skipped += 1;
            continue;
        }
        let trig = r.get("trigger").unwrap_or("attack").to_ascii_lowercase();
        if trig == "release" || trig == "release_key" {
            skipped += 1;
            continue;
        }
        let (lo, hi, center) = if let Some(k) = r.key("key") {
            (k, k, r.key("pitch_keycenter").unwrap_or(k))
        } else {
            let lo = r.key("lokey").unwrap_or(0);
            let hi = r.key("hikey").unwrap_or(127);
            (lo, hi, r.key("pitch_keycenter").unwrap_or(60))
        };
        let p = parsed.sample_path(sample);
        if !samples.contains_key(&p) {
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !is_audio(&p) {
                d.kit
                    .warnings
                    .push(format!("{}: only WAV and FLAC are read", file_name(&p)));
                continue;
            }
            let id = d.add_sample(
                &stem,
                Spec::Direct {
                    path: p.clone(),
                    piece: P_PERC,
                },
            );
            samples.insert(p.clone(), id);
        }
        // Wide pitched ranges: at most 24 keys from one region.
        let hi = hi.min(lo + 23);
        for key in lo..=hi {
            let k = key + note_offset;
            if (0..128).contains(&k) {
                let mut rr = r.clone();
                rr.ops.push(("__sample".into(), samples[&p].to_string()));
                per_key[k as usize].push((rr, key - center));
            }
        }
    }
    if skipped > 0 {
        d.kit
            .warnings
            .push(format!("{skipped} regions skipped (release or generated)"));
    }
    for (key, regs) in per_key.into_iter().enumerate() {
        if regs.is_empty() {
            continue;
        }
        let label = regs[0]
            .0
            .get("group_label")
            .or_else(|| regs[0].0.get("region_label"))
            .map(str::to_string);
        let first_sample: u32 = regs[0]
            .0
            .get("__sample")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let stem = d.specs[first_sample as usize].0.clone();
        let art = label
            .as_deref()
            .and_then(art_from_name)
            .or_else(|| art_from_name(&stem))
            .or_else(|| art_from_gm(key as u8));
        let iname = label.unwrap_or_else(|| {
            let s = strip_hints(&stem);
            if s.is_empty() {
                format!("Key {key}")
            } else {
                s
            }
        });
        let mut ins = Instrument::new(&iname, art);
        let mut ranges: Vec<(i32, i32)> = Vec::new();
        // 2.0: regions on the same velocity range and the same
        // seq_position are one hit heard from several mics (a close
        // region and its `RoomOnly/` twin): they play together, the
        // others as mic channels of the first at their own volume.
        let stack_of = |r: &SfzRegion| -> Option<(i32, i32, i32)> {
            (r.num("seq_length").unwrap_or(1.0) > 1.0).then(|| {
                (
                    r.num("lovel").unwrap_or(0.0) as i32,
                    r.num("hivel").unwrap_or(127.0) as i32,
                    r.num("seq_position").unwrap_or(1.0) as i32,
                )
            })
        };
        let mut seq_pos: Vec<i32> = Vec::new();
        let mut stacked_into: Vec<Option<usize>> = vec![None; regs.len()];
        for i in 0..regs.len() {
            let Some(k) = stack_of(&regs[i].0) else {
                continue;
            };
            if let Some(j) =
                (0..i).find(|&j| stacked_into[j].is_none() && stack_of(&regs[j].0) == Some(k))
            {
                stacked_into[i] = Some(j);
            }
        }
        let mut stack_extra: Vec<Vec<usize>> = vec![Vec::new(); regs.len()];
        for (i, s) in stacked_into.iter().enumerate() {
            if let Some(j) = s {
                stack_extra[*j].push(i);
            }
        }
        for (ri, (r, shift)) in regs.iter().enumerate() {
            if stacked_into[ri].is_some() {
                continue;
            }
            let mut si: u32 = r.get("__sample").and_then(|s| s.parse().ok()).unwrap_or(0);
            if !stack_extra[ri].is_empty() {
                let vol = r.num("volume").unwrap_or(0.0).clamp(-144.0, 12.0);
                let mut parts = vec![(si, 0.0f32)];
                for &e in &stack_extra[ri] {
                    let es: u32 = regs[e]
                        .0
                        .get("__sample")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let ev = regs[e].0.num("volume").unwrap_or(0.0).clamp(-144.0, 12.0);
                    parts.push((es, ev - vol));
                }
                si = stack_sample(&mut d, &parts, art.map(art_piece).unwrap_or(P_PERC));
            }
            let lovel = r.num("lovel").unwrap_or(0.0).clamp(0.0, 127.0) as i32;
            let hivel = r.num("hivel").unwrap_or(127.0).clamp(0.0, 127.0) as i32;
            let mut reg = Region::new(si);
            reg.gain =
                niruaudio::dsp::db_to_gain(r.num("volume").unwrap_or(0.0).clamp(-144.0, 12.0));
            reg.pan = (r.num("pan").unwrap_or(0.0) / 100.0).clamp(-1.0, 1.0);
            reg.tune = *shift as f32
                + r.num("transpose").unwrap_or(0.0)
                + r.num("tune").unwrap_or(0.0) / 100.0;
            reg.offset = r.num("offset").unwrap_or(0.0).max(0.0) as usize;
            reg.release = r.num("ampeg_release").unwrap_or(0.0).max(0.0);
            reg.veltrack = (r.num("amp_veltrack").unwrap_or(100.0) / 100.0).clamp(-1.0, 1.0);
            if ins.group == 0 {
                ins.group = r.num("group").unwrap_or(0.0).max(0.0) as u32;
                ins.off_by = r.num("off_by").unwrap_or(0.0).max(0.0) as u32;
            }
            let k = ins.regions.len() as u32;
            ins.regions.push(reg);
            seq_pos.push(r.num("seq_position").unwrap_or(1.0) as i32);
            let seq = r.num("seq_length").unwrap_or(1.0) > 1.0;
            let at = match ranges.iter().position(|&x| x == (lovel, hivel)) {
                Some(a) => a,
                None => {
                    ranges.push((lovel, hivel));
                    ins.layers.push(Layer {
                        lo: lovel as f32 / 127.0,
                        hi: hivel as f32 / 127.0,
                        level: hivel as f32 / 127.0,
                        rr: Vec::new(),
                        sequential: false,
                    });
                    ranges.len() - 1
                }
            };
            ins.layers[at].rr.push(k);
            if seq {
                ins.layers[at].sequential = true;
            }
        }
        // Sequential round robins in seq_position order.
        for l in ins.layers.iter_mut().filter(|l| l.sequential) {
            l.rr.sort_by_key(|&k| seq_pos[k as usize]);
        }
        ins.layers.sort_by(|a, b| a.lo.total_cmp(&b.lo));
        let piece = ins.piece;
        for r in &ins.regions {
            if let Spec::Direct { piece: p, .. } = &mut d.specs[r.sample as usize].1 {
                *p = piece;
            }
        }
        d.kit.key_map[key] = d.kit.instruments.len() as u16;
        d.kit.instruments.push(ins);
    }
    if d.kit.instruments.is_empty() {
        return Err("no playable regions in the SFZ".into());
    }
    prune_unused(&mut d);
    Ok(d)
}

/// 2.0: drop the samples no region plays (the single-file samples of
/// regions that became mic channels of a stacked hit), so they are never
/// read.
pub fn prune_unused(d: &mut Desc) {
    let mut used = vec![false; d.specs.len()];
    for ins in &d.kit.instruments {
        for r in &ins.regions {
            if let Some(u) = used.get_mut(r.sample as usize) {
                *u = true;
            }
        }
    }
    if used.iter().all(|u| *u) {
        return;
    }
    let mut remap = vec![u32::MAX; d.specs.len()];
    let mut kept = Vec::new();
    for (i, s) in std::mem::take(&mut d.specs).into_iter().enumerate() {
        if used[i] {
            remap[i] = kept.len() as u32;
            kept.push(s);
        }
    }
    d.specs = kept;
    for ins in d.kit.instruments.iter_mut() {
        for r in ins.regions.iter_mut() {
            r.sample = remap[r.sample as usize];
        }
    }
}

/// 2.0: the mixer channel of a mic layer by its folder or file name
/// (`RoomOnly`, `CrushedOnly`, `FarOnly`; anything else: Ambience).
pub fn mic_bus(name: &str) -> usize {
    let n = name.to_ascii_lowercase();
    if n.contains("crush") {
        B_CRUSHED
    } else if n.contains("far") || n.contains("distant") {
        B_FAR
    } else if n.contains("room") {
        B_ROOM
    } else {
        B_AMB
    }
}

/// A kit channel (made once per bus, side, level and kind).
pub fn kit_chan(d: &mut Desc, bus: usize, side: u8, gain: f32, kind: ChanKind) -> u16 {
    let (gl, gr) = match side {
        0 => {
            let (a, b) = pan_gains(0.0);
            (a * gain, b * gain)
        }
        1 => (gain, 0.0),
        _ => (0.0, gain),
    };
    if let Some(i) = d.kit.channels.iter().position(|c| {
        c.bus == bus && c.kind == kind && (c.gl - gl).abs() < 1e-6 && (c.gr - gr).abs() < 1e-6
    }) {
        return i as u16;
    }
    let sfx = match side {
        0 => "",
        1 => " L",
        _ => " R",
    };
    d.kit.channels.push(KitChannel {
        name: format!("{}{sfx}", crate::params::BUS_NAMES[bus]),
        bus,
        gl,
        gr,
        kind,
        home: 0,
    });
    (d.kit.channels.len() - 1) as u16
}

/// The channels of an audio file (1 when it cannot be read: it is then
/// skipped by the loader).
pub fn file_channels(p: &Path) -> usize {
    crate::wav::header_of(p)
        .map(|h| h.channels)
        .unwrap_or(1)
        .clamp(1, 2)
}

/// One hit from several files: the first (`parts[0]`, a Direct sample)
/// at full level on its piece's channel, the others (dB against it) on
/// their mic channels. A mono file plays in the middle.
fn stack_sample(d: &mut Desc, parts: &[(u32, f32)], piece: usize) -> u32 {
    let mut chans: Vec<(PathBuf, u16, u16)> = Vec::new();
    let mut name = String::new();
    for (k, &(si, db)) in parts.iter().enumerate() {
        let (n, path) = match &d.specs[si as usize] {
            (n, Spec::Direct { path, .. }) => (n.clone(), path.clone()),
            _ => continue,
        };
        if k == 0 {
            name = n;
        }
        let (bus, kind) = if k == 0 {
            (piece_bus(piece), ChanKind::Direct)
        } else {
            let folder = path
                .parent()
                .and_then(|p| p.file_name())
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            // `RoomOnly/KICK/x.wav`: the mic folder is one up.
            let up = path
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.file_name())
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            let f = if folder.to_ascii_lowercase().ends_with("only") {
                folder
            } else {
                up
            };
            (mic_bus(&f), ChanKind::Room)
        };
        let g = niruaudio::dsp::db_to_gain(db);
        if file_channels(&path) == 1 {
            let c = kit_chan(d, bus, 0, g, kind);
            chans.push((path.clone(), 0, c));
        } else {
            for side in 0..2u8 {
                let c = kit_chan(d, bus, side + 1, g, kind);
                chans.push((path.clone(), side as u16, c));
            }
        }
    }
    d.add_sample(&name, Spec::Mics(chans))
}

// ------------------------------------------------------------- Hydrogen

pub fn hydrogen(path: &Path) -> Result<Desc, String> {
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let root = xml::parse(&read_text(path)?).map_err(|e| format!("drumkit.xml: {e}"))?;
    if !root.name.eq_ignore_ascii_case("drumkit_info") {
        return Err("not a Hydrogen drumkit".into());
    }
    let name = root
        .child_text("name")
        .unwrap_or("Hydrogen kit")
        .to_string();
    let mut d = Desc::new(&name, "Hydrogen", path);
    let Some(list) = root.child("instrumentList") else {
        return Err("Hydrogen kit without instruments".into());
    };
    let mut other = 0;
    for (idx, ie) in list.children_named("instrument").enumerate() {
        let iname = ie.child_text("name").unwrap_or("?").to_string();
        let mut ins = Instrument::new(&iname, art_from_name(&iname));
        let vol: f32 = ie
            .child_text("volume")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0);
        let gain: f32 = ie
            .child_text("gain")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0);
        let pan = if let Some(p) = ie.child_text("pan").and_then(|v| v.parse::<f32>().ok()) {
            p
        } else {
            let l: f32 = ie
                .child_text("pan_L")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1.0);
            let r: f32 = ie
                .child_text("pan_R")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1.0);
            (r - l).clamp(-1.0, 1.0)
        };
        let mg: i32 = ie
            .child_text("muteGroup")
            .and_then(|v| v.parse().ok())
            .unwrap_or(-1);
        if mg >= 0 {
            ins.group = mg as u32 + 1;
            ins.off_by = mg as u32 + 1;
        }
        // Layers: inside instrumentComponent (0.9.7 and later) or directly.
        let mut layers = Vec::new();
        ie.descendants("layer", &mut layers);
        let mut ranges: Vec<(i32, i32)> = Vec::new();
        let mut push = |file: &str,
                        min: f32,
                        max: f32,
                        lgain: f32,
                        pitch: f32,
                        d: &mut Desc,
                        ins: &mut Instrument| {
            let p = dir.join(file.replace('\\', "/"));
            if !is_audio(&p) {
                other += 1;
                return;
            }
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let si = d.add_sample(
                &stem,
                Spec::Direct {
                    path: p,
                    piece: ins.piece,
                },
            );
            let mut reg = Region::new(si);
            reg.gain = vol * gain * lgain;
            reg.pan = pan;
            reg.tune = pitch;
            // Hydrogen scales the level linearly with velocity.
            reg.veltrack = 0.5;
            let k = ins.regions.len() as u32;
            ins.regions.push(reg);
            let key = ((min * 1000.0) as i32, (max * 1000.0) as i32);
            let at = match ranges.iter().position(|&x| x == key) {
                Some(a) => a,
                None => {
                    ranges.push(key);
                    ins.layers.push(Layer {
                        lo: min,
                        hi: max,
                        level: max,
                        rr: Vec::new(),
                        sequential: false,
                    });
                    ranges.len() - 1
                }
            };
            ins.layers[at].rr.push(k);
        };
        if layers.is_empty() {
            if let Some(f) = ie.child_text("filename") {
                push(f, 0.0, 1.0, 1.0, 0.0, &mut d, &mut ins);
            }
        } else {
            for l in layers {
                let Some(f) = l.child_text("filename") else {
                    continue;
                };
                let min: f32 = l
                    .child_text("min")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                let max: f32 = l
                    .child_text("max")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1.0);
                let g: f32 = l
                    .child_text("gain")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1.0);
                let p: f32 = l
                    .child_text("pitch")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                push(f, min, max, g, p, &mut d, &mut ins);
            }
        }
        ins.layers.sort_by(|a, b| a.lo.total_cmp(&b.lo));
        let key = 36 + idx;
        if key < 128 {
            d.kit.key_map[key] = d.kit.instruments.len() as u16;
        }
        d.kit.instruments.push(ins);
    }
    if other > 0 {
        d.kit.warnings.push(format!(
            "{other} layers skipped (only WAV and FLAC are read)"
        ));
    }
    if d.kit.instruments.iter().all(|i| i.layers.is_empty()) {
        return Err(if other > 0 {
            "no WAV or FLAC samples in the Hydrogen kit".into()
        } else {
            "no samples in the Hydrogen kit".into()
        });
    }
    // Pieces were only known after the name: fix the specs.
    let pieces: Vec<usize> = d.kit.instruments.iter().map(|i| i.piece).collect();
    for (k, ins) in d.kit.instruments.iter().enumerate() {
        for r in &ins.regions {
            if let Spec::Direct { piece, .. } = &mut d.specs[r.sample as usize].1 {
                *piece = pieces[k];
            }
        }
    }
    d.self_choke = false;
    Ok(d)
}

// ---------------------------------------------------------- WAV folders

/// Velocity and round robin hints in a file name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hints {
    pub base: String,
    /// A velocity rank (higher is louder).
    pub vel: Option<i32>,
    pub rr: Option<i32>,
}

fn word_vel(w: &str) -> Option<i32> {
    Some(match w {
        "ghost" | "pp" | "ppp" => 1,
        "soft" | "light" | "p" | "quiet" => 2,
        "mp" | "medsoft" => 3,
        "med" | "medium" | "mid" | "mf" | "normal" => 4,
        "f" | "medhard" => 5,
        "hard" | "loud" | "strong" | "ff" => 6,
        "accent" | "fff" | "max" | "full" => 7,
        _ => return None,
    })
}

/// "kick_v3_rr2", "Snare_Hard_02", "hh-closed-vel4-rr1", "Tom1 L2 RR3".
pub fn hints(stem: &str) -> Hints {
    let parts: Vec<String> = stem
        .split(['_', '-', ' ', '.'])
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();
    let mut h = Hints::default();
    let mut base = Vec::new();
    let n = parts.len();
    for (i, p) in parts.iter().enumerate() {
        let l = p.to_ascii_lowercase();
        let num_after = |pre: &str| -> Option<i32> {
            l.strip_prefix(pre)
                .filter(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
                .and_then(|r| r.parse().ok())
        };
        if let Some(v) = num_after("rr")
            .or_else(|| num_after("rnd"))
            .or_else(|| num_after("var"))
        {
            h.rr = Some(v);
        } else if let Some(v) = num_after("vel")
            .or_else(|| num_after("v"))
            .or_else(|| num_after("layer"))
            .or_else(|| num_after("l"))
            .or_else(|| num_after("dyn"))
        {
            h.vel = Some(v);
        } else if let Some(v) = word_vel(&l).filter(|_| i > 0) {
            h.vel = Some(v);
        } else if i == n - 1 && i > 0 && l.chars().all(|c| c.is_ascii_digit()) && l.len() <= 3 {
            // A trailing plain number is a round robin.
            h.rr = l.parse().ok();
        } else {
            base.push(p.clone());
        }
    }
    h.base = base.join(" ");
    h
}

pub fn strip_hints(stem: &str) -> String {
    hints(stem).base
}

fn wavs_in(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut es: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    es.sort();
    for p in es {
        if file_name(&p).starts_with('.') {
            continue;
        }
        if p.is_dir() && depth < 2 {
            wavs_in(&p, depth + 1, out);
        } else if p.is_file() && is_audio(&p) && out.len() < 20000 {
            out.push(p);
        }
    }
}

pub fn folder(dir: &Path) -> Result<Desc, String> {
    let mut files = Vec::new();
    wavs_in(dir, 0, &mut files);
    if files.is_empty() {
        return Err("no WAV or FLAC files in the folder".into());
    }
    let mut d = Desc::new(&file_name(dir), "WAV folder", dir);
    // Instrument key: a folder per piece, else the file name's base.
    type Group = (String, Option<u8>, Vec<(PathBuf, Hints)>);
    let mut groups: Vec<Group> = Vec::new();
    for f in files {
        let stem = f
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let h = hints(&stem);
        let parent = f.parent().filter(|p| *p != dir).map(file_name);
        let by_parent = parent.as_deref().and_then(art_from_name);
        let by_name = art_from_name(&h.base);
        // A folder per piece wins when it names a piece and the file
        // does not name another one.
        let (key, art) = match (parent, by_parent, by_name) {
            (Some(p), Some(a), None) => (p, Some(a)),
            (Some(p), Some(a), Some(b)) if a == b => (p, Some(a)),
            (_, _, b) => (
                if h.base.is_empty() {
                    stem.clone()
                } else {
                    h.base.clone()
                },
                b,
            ),
        };
        match groups.iter_mut().find(|g| g.0.eq_ignore_ascii_case(&key)) {
            Some(g) => g.2.push((f, h)),
            None => groups.push((key, art, vec![(f, h)])),
        }
    }
    let mut unplayable = 0;
    for (name, art, files) in groups {
        if art.is_none() {
            unplayable += 1;
        }
        let mut ins = Instrument::new(&name, art);
        let named_vel = files.iter().any(|(_, h)| h.vel.is_some());
        let mut vels: Vec<i32> = files.iter().filter_map(|(_, h)| h.vel).collect();
        vels.sort();
        vels.dedup();
        let piece = ins.piece;
        if named_vel {
            let n = vels.len().max(1) as f32;
            for (k, v) in vels.iter().enumerate() {
                ins.layers.push(Layer {
                    lo: k as f32 / n,
                    hi: (k + 1) as f32 / n,
                    level: (k + 1) as f32 / n,
                    rr: Vec::new(),
                    sequential: false,
                });
                let _ = v;
            }
        }
        for (f, h) in files {
            let stem = f
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let si = d.add_sample(&stem, Spec::Direct { path: f, piece });
            let mut r = Region::new(si);
            r.veltrack = 0.5;
            let k = ins.regions.len() as u32;
            ins.regions.push(r);
            if named_vel {
                let rank = h
                    .vel
                    .and_then(|v| vels.iter().position(|&x| x == v))
                    .unwrap_or(0);
                ins.layers[rank].rr.push(k);
            }
        }
        if !named_vel {
            d.by_level.push(d.kit.instruments.len());
        }
        d.kit.instruments.push(ins);
    }
    if unplayable > 0 {
        d.kit.warnings.push(format!(
            "{unplayable} sounds have no piece name (Kick, Snare, Tom 1...)"
        ));
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_hints() {
        let h = hints("kick_v3_rr2");
        assert_eq!((h.base.as_str(), h.vel, h.rr), ("kick", Some(3), Some(2)));
        let h = hints("Snare_Hard_02");
        assert_eq!((h.base.as_str(), h.vel, h.rr), ("Snare", Some(6), Some(2)));
        let h = hints("hh-closed-vel4-rr1");
        assert_eq!(
            (h.base.as_str(), h.vel, h.rr),
            ("hh closed", Some(4), Some(1))
        );
        let h = hints("Tom1");
        assert_eq!((h.base.as_str(), h.vel, h.rr), ("Tom1", None, None));
        assert_eq!(sfz_key("c4"), Some(60));
        assert_eq!(sfz_key("C#1"), Some(25));
        assert_eq!(sfz_key("eb2"), Some(39));
        assert_eq!(sfz_key("36"), Some(36));
    }
}
