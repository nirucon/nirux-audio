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
}

impl Desc {
    fn new(name: &str, format: &'static str, path: &Path) -> Desc {
        let mut kit = KitData::empty(name);
        kit.format = format;
        kit.path = path.to_string_lossy().into_owned();
        Desc {
            kit,
            specs: Vec::new(),
            by_level: Vec::new(),
            chokes: Vec::new(),
            self_choke: false,
        }
    }
    fn add_sample(&mut self, name: &str, spec: Spec) -> u32 {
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
    let v = v.trim();
    if let Ok(n) = v.parse::<i32>() {
        return Some(n);
    }
    let b = v.to_ascii_lowercase();
    let mut ch = b.chars();
    let base = match ch.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest: String = ch.collect();
    let (acc, num) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b').filter(|r| !r.is_empty()) {
        (-1, r)
    } else {
        (0, rest.as_str())
    };
    let oct: i32 = num.parse().ok()?;
    Some((oct + 1) * 12 + base + acc)
}

fn strip_comments(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    loop {
        let line = rest.find("//");
        let block = rest.find("/*");
        match (line, block) {
            (None, None) => {
                out.push_str(rest);
                break;
            }
            (Some(l), b) if b.is_none_or(|b| l < b) => {
                out.push_str(&rest[..l]);
                rest = &rest[l..];
                rest = rest.find('\n').map(|e| &rest[e..]).unwrap_or("");
            }
            (_, Some(b)) => {
                out.push_str(&rest[..b]);
                rest = &rest[b + 2..];
                rest = rest.find("*/").map(|e| &rest[e + 2..]).unwrap_or("");
                out.push(' ');
            }
            _ => break,
        }
    }
    out
}

/// Expand #include and #define (paths relative to the main file's folder).
fn sfz_text(path: &Path, base: &Path, defs: &mut Vec<(String, String)>, depth: usize) -> String {
    let Ok(t) = read_text(path) else {
        return String::new();
    };
    let t = strip_comments(&t);
    let mut out = String::new();
    for line in t.lines() {
        let l = line.trim();
        if let Some(r) = l.strip_prefix("#define") {
            let mut it = r.split_whitespace();
            if let (Some(k), Some(v)) = (it.next(), it.next()) {
                defs.push((k.to_string(), v.to_string()));
            }
            continue;
        }
        if let Some(r) = l.strip_prefix("#include") {
            let f = r.trim().trim_matches('"');
            if depth < 8 {
                out.push_str(&sfz_text(
                    &base.join(f.replace('\\', "/")),
                    base,
                    defs,
                    depth + 1,
                ));
            }
            out.push('\n');
            continue;
        }
        let mut line = line.to_string();
        if line.contains('$') {
            // Longest names first so $KEY2 is not read as $KEY.
            let mut d = defs.clone();
            d.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
            for (k, v) in &d {
                line = line.replace(k.as_str(), v);
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Opcodes of one header's body: `name=value`, values may hold spaces
/// (sample paths) up to the next opcode.
fn opcodes(body: &str) -> Vec<(String, String)> {
    let b = body.as_bytes();
    let mut starts = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            let mut k = i;
            while k > 0 && (b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_') {
                k -= 1;
            }
            if k < i && (k == 0 || b[k - 1].is_ascii_whitespace()) {
                starts.push((k, i));
            }
        }
        i += 1;
    }
    let mut out = Vec::new();
    for (n, &(k, eq)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map(|s| s.0).unwrap_or(b.len());
        let key = body[k..eq].to_ascii_lowercase();
        let val = body[eq + 1..end].trim().to_string();
        out.push((key, val));
    }
    out
}

#[derive(Clone, Debug, Default)]
struct SfzRegion {
    ops: Vec<(String, String)>,
}

impl SfzRegion {
    fn get(&self, k: &str) -> Option<&str> {
        self.ops
            .iter()
            .rev()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }
    fn num(&self, k: &str) -> Option<f32> {
        self.get(k).and_then(|v| v.trim().parse::<f32>().ok())
    }
    fn key(&self, k: &str) -> Option<i32> {
        self.get(k).and_then(sfz_key)
    }
}

pub fn sfz(path: &Path) -> Result<Desc, String> {
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut defs = Vec::new();
    let text = sfz_text(path, &dir, &mut defs, 0);
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "SFZ".into());
    let mut d = Desc::new(&name, "SFZ", path);
    d.self_choke = true;
    // Split into headers.
    let mut control: Vec<(String, String)> = Vec::new();
    let mut global: Vec<(String, String)> = Vec::new();
    let mut master: Vec<(String, String)> = Vec::new();
    let mut group: Vec<(String, String)> = Vec::new();
    let mut regions: Vec<SfzRegion> = Vec::new();
    let mut rest = text.as_str();
    let mut current = String::new();
    loop {
        let (body, next) = match rest.find('<') {
            Some(i) => (&rest[..i], Some(i)),
            None => (rest, None),
        };
        let ops = opcodes(body);
        match current.as_str() {
            "control" => control.extend(ops),
            "global" => global.extend(ops),
            "master" => master.extend(ops),
            "group" => group.extend(ops),
            "region" => {
                let mut all = Vec::new();
                all.extend(global.iter().cloned());
                all.extend(master.iter().cloned());
                all.extend(group.iter().cloned());
                all.extend(ops);
                regions.push(SfzRegion { ops: all });
            }
            _ => {}
        }
        let Some(i) = next else { break };
        let Some(e) = rest[i..].find('>') else { break };
        let h = rest[i + 1..i + e].trim().to_ascii_lowercase();
        match h.as_str() {
            "global" => {
                global.clear();
                master.clear();
                group.clear();
            }
            "master" => {
                master.clear();
                group.clear();
            }
            "group" => group.clear(),
            _ => {}
        }
        current = h;
        rest = &rest[i + e + 1..];
    }
    let ctl = SfzRegion { ops: control };
    let default_path = ctl.get("default_path").unwrap_or("").replace('\\', "/");
    let note_offset = ctl.num("note_offset").unwrap_or(0.0) as i32
        + 12 * ctl.num("octave_offset").unwrap_or(0.0) as i32;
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
        let p = dir.join(&default_path).join(sample.replace('\\', "/"));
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
        for (r, shift) in &regs {
            let si: u32 = r.get("__sample").and_then(|s| s.parse().ok()).unwrap_or(0);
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
            l.rr.sort_by_key(|&k| {
                let si = ins.regions[k as usize].sample;
                regs.iter()
                    .find(|(r, _)| {
                        r.get("__sample").and_then(|s| s.parse::<u32>().ok()) == Some(si)
                    })
                    .and_then(|(r, _)| r.num("seq_position"))
                    .unwrap_or(1.0) as i32
            });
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
    Ok(d)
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

    #[test]
    fn sfz_opcodes_with_spaces() {
        let o = opcodes(" sample=Kick Hard 01.wav key=36 lovel=1 hivel=64 ");
        assert_eq!(
            o,
            vec![
                ("sample".to_string(), "Kick Hard 01.wav".to_string()),
                ("key".into(), "36".into()),
                ("lovel".into(), "1".into()),
                ("hivel".into(), "64".into()),
            ]
        );
        assert_eq!(strip_comments("a // b\nc /* d */ e"), "a \nc   e");
    }
}
