//! Sample kits shared by the instruments that play the user's samples on
//! pads (NIRUDAMB's PULSE since 0.23, NIRUPULSE since 0.28): pad names
//! from file names, a pad's sample edit and its baking into layers, round
//! robin files, file signatures to find a moved file again, collecting
//! files into a folder. Moved here from NIRUDAMB, which re-exports it
//! under its old names. Nothing here runs on the audio thread.
use crate::engines::sampler::SampleData;
use std::path::{Path, PathBuf};

/// The most layers a round robin pad plays.
pub const MAX_LAYERS: usize = 8;

/// A fade's step in the edit word (milliseconds): fade in up to 510 ms,
/// fade out up to 1275 ms.
pub const FADE_IN_STEP_MS: f32 = 2.0;
pub const FADE_OUT_STEP_MS: f32 = 5.0;
/// Round robin modes.
pub const RR_OFF: u8 = 0;
pub const RR_CYCLE: u8 = 1;
pub const RR_RANDOM: u8 = 2;
pub const RR_NAMES: [&str; 3] = ["OFF", "IN TURN", "RANDOM"];

/// The name a file gives a pad (None without a file).
pub fn auto_name(path: &str, rr: bool) -> Option<String> {
    if path.trim().is_empty() {
        return None;
    }
    let stem = Path::new(path).file_stem()?.to_string_lossy().to_string();
    let stem = if rr {
        rr_split(&stem).map(|(b, _)| b).unwrap_or(stem)
    } else {
        stem
    };
    let t = tidy_name(&stem);
    Some(if t.is_empty() { stem } else { t })
}

/// Separators in file names.
pub fn is_sep(c: char) -> bool {
    matches!(c, '_' | '-' | '.' | ' ' | '+' | '~' | ',' | '=')
}

/// A leading code a pack puts on every file ("BD", "XK7", "DRM"): two to
/// five capitals, maybe digits, before a separator.
fn is_code(tok: &str) -> bool {
    let letters = tok.chars().take_while(|c| c.is_ascii_uppercase()).count();
    (2..=5).contains(&letters)
        && tok.len() <= 7
        && tok[letters..].chars().all(|c| c.is_ascii_digit())
}

/// Words left out of a name at its end (takes, formats, rates).
fn is_junk_tail(tok: &str) -> bool {
    let t = tok.to_ascii_lowercase();
    let num = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit());
    matches!(
        t.as_str(),
        "final"
            | "copy"
            | "edit"
            | "new"
            | "mono"
            | "stereo"
            | "wav"
            | "norm"
            | "bounce"
            | "processed"
    ) || t.strip_suffix("khz").is_some_and(num)
        || t.strip_suffix('k')
            .is_some_and(|x| matches!(x, "44" | "48" | "88" | "96"))
        || t.strip_suffix("bit").is_some_and(num)
}

/// A file stem as a pad name: leading numbers, brackets and a pack's code
/// go, underscores and dashes become spaces, a name all in one case is
/// capitalized; trailing takes ("final", "44k", "24bit") go.
///
/// "01_Kick_Deep" -> "Kick Deep", "001 - snare tight" -> "Snare Tight",
/// "BD-Low Boom" -> "Low Boom", "[Kit 3] Rim Click" -> "Rim Click".
pub fn tidy_name(stem: &str) -> String {
    let mut s = stem.trim().to_string();
    // Bracketed tags anywhere at the start: "[Kit 3]", "(Dry)", "{A}".
    loop {
        let t = s.trim_start();
        let close = match t.chars().next() {
            Some('[') => ']',
            Some('(') => ')',
            Some('{') => '}',
            _ => break,
        };
        match t.find(close) {
            Some(i) if t[i + 1..].chars().any(|c| c.is_alphanumeric()) => {
                s = t[i + 1..].to_string()
            }
            _ => break,
        }
    }
    // Tokens split on separators.
    let mut toks: Vec<String> = s
        .split(is_sep)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();
    let letters_after = |toks: &[String], i: usize| -> usize {
        toks[i..]
            .iter()
            .map(|t| t.chars().filter(|c| c.is_alphabetic()).count())
            .sum()
    };
    // Leading numbers ("01", "001", "3") and a pack's codes ("BD", "XK7").
    loop {
        if toks.len() < 2 {
            break;
        }
        let t = &toks[0];
        let number = t.chars().all(|c| c.is_ascii_digit());
        // A code goes when the rest is a name in lower case letters too
        // ("BD-Low Boom"), not from a name all in capitals ("KICK_BIG").
        let code = is_code(t)
            && letters_after(&toks, 1) >= 3
            && toks[1..]
                .iter()
                .any(|x| x.chars().any(|c| c.is_lowercase()));
        if number || code {
            toks.remove(0);
        } else {
            break;
        }
    }
    // "kit3", "Kit" with a number right after, at the start.
    if toks.len() > 2
        && toks[0].eq_ignore_ascii_case("kit")
        && toks[1].chars().all(|c| c.is_ascii_digit())
    {
        toks.drain(..2);
    }
    // Trailing takes and formats.
    while toks.len() > 1 && is_junk_tail(toks.last().map(String::as_str).unwrap_or("")) {
        toks.pop();
    }
    if toks.is_empty() {
        return String::new();
    }
    let joined = toks.join(" ");
    let has_lower = joined.chars().any(|c| c.is_lowercase());
    let has_upper = joined.chars().any(|c| c.is_uppercase());
    if has_lower && has_upper {
        // Mixed case: the maker's own capitals stay; each word starts
        // with a capital.
        toks.iter()
            .map(|t| cap_first(t))
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        // All one case: words capitalized, short codes in capitals.
        toks.iter()
            .map(|t| {
                let digits = t.chars().all(|c| c.is_ascii_digit());
                if digits || (t.len() <= 2 && has_upper && !has_lower) {
                    t.clone()
                } else {
                    cap_first(&t.to_lowercase())
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn cap_first(t: &str) -> String {
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Little words a short name leaves out first.
const FILLER: [&str; 6] = ["the", "of", "and", "a", "an", "with"];

/// `name` in at most `max` characters: whole when it fits; else without
/// little words, then each long word cut to its first letters (numbers
/// kept), then cut with a dot.
pub fn short_name(name: &str, max: usize) -> String {
    let max = max.max(3);
    if name.chars().count() <= max {
        return name.to_string();
    }
    let mut words: Vec<String> = name
        .split_whitespace()
        .filter(|w| !FILLER.contains(&w.to_lowercase().as_str()))
        .map(str::to_string)
        .collect();
    if words.is_empty() {
        words = name.split_whitespace().map(str::to_string).collect();
    }
    let len = |w: &[String]| {
        w.iter().map(|x| x.chars().count()).sum::<usize>() + w.len().saturating_sub(1)
    };
    // Shorten the longest word a letter at a time, down to four letters
    // (three when it must), vowels inside first.
    for floor in [4usize, 3] {
        while len(&words) > max {
            let Some((i, _)) = words
                .iter()
                .enumerate()
                .filter(|(_, w)| {
                    w.chars().count() > floor && !w.chars().all(|c| c.is_ascii_digit())
                })
                .max_by_key(|(_, w)| w.chars().count())
            else {
                break;
            };
            let w: Vec<char> = words[i].chars().collect();
            // A vowel inside the word goes first, else the last letter.
            let cut = (1..w.len() - 1)
                .rev()
                .find(|&k| "aeiouAEIOU".contains(w[k]))
                .unwrap_or(w.len() - 1);
            let mut w2 = w.clone();
            w2.remove(cut);
            words[i] = w2.into_iter().collect();
        }
    }
    let s = words.join(" ");
    if s.chars().count() <= max {
        return s;
    }
    // Still long: the words without spaces between them.
    let s = words.concat();
    if s.chars().count() <= max {
        return s;
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out = out.trim_end().to_string();
    out.push('.');
    out
}

// ---------------------------------------------------------------- the edit

/// A pad's sample edit (two data words): where it starts and ends (0..1
/// of the file), reversed, round robin, fades. The default is the file as
/// it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadEdit {
    pub start: f32,
    pub end: f32,
    pub reverse: bool,
    pub rr: u8,
    pub fade_in_ms: f32,
    pub fade_out_ms: f32,
}

impl Default for PadEdit {
    fn default() -> Self {
        PadEdit {
            start: 0.0,
            end: 1.0,
            reverse: false,
            rr: RR_OFF,
            fade_in_ms: 0.0,
            fade_out_ms: 0.0,
        }
    }
}

impl PadEdit {
    /// From the words (start | end inverted << 16; reverse | rr << 1 |
    /// fade in << 8 | fade out << 16).
    pub fn unpack(w: [u32; 2]) -> PadEdit {
        let start = (w[0] & 0xffff) as f32 / 65535.0;
        let end = 1.0 - (w[0] >> 16) as f32 / 65535.0;
        PadEdit {
            start,
            end: end.max(start),
            reverse: w[1] & 1 != 0,
            rr: ((w[1] >> 1) & 3).min(2) as u8,
            fade_in_ms: ((w[1] >> 8) & 0xff) as f32 * FADE_IN_STEP_MS,
            fade_out_ms: ((w[1] >> 16) & 0xff) as f32 * FADE_OUT_STEP_MS,
        }
    }

    pub fn pack(&self) -> [u32; 2] {
        let s = (self.start.clamp(0.0, 1.0) * 65535.0).round() as u32;
        let e = ((1.0 - self.end.clamp(0.0, 1.0)) * 65535.0).round() as u32;
        let fi = (self.fade_in_ms / FADE_IN_STEP_MS)
            .round()
            .clamp(0.0, 255.0) as u32;
        let fo = (self.fade_out_ms / FADE_OUT_STEP_MS)
            .round()
            .clamp(0.0, 255.0) as u32;
        [
            s | e << 16,
            self.reverse as u32 | (self.rr.min(2) as u32) << 1 | fi << 8 | fo << 16,
        ]
    }

    /// The file as it is, one layer.
    pub fn is_plain(&self) -> bool {
        self.pack() == [0, 0]
    }

    /// The trim, fades and reverse are the defaults (round robin aside).
    pub fn sound_plain(&self) -> bool {
        PadEdit {
            rr: RR_OFF,
            ..*self
        }
        .is_plain()
    }
}

/// Bake layers (mono, each with its rate) and an edit into what PULSE
/// plays: each layer trimmed, reversed and faded (a cut inside the sound
/// gets a short fade so it never clicks), at the first layer's rate, one
/// after the other with their spans in `layers` (more than one layer).
pub fn bake(layers: &[(&[f32], f32)], e: &PadEdit, path: &str) -> SampleData {
    let rate = layers.first().map(|l| l.1).unwrap_or(48_000.0).max(1.0);
    let mut out = Vec::new();
    let mut spans = Vec::new();
    for (x, r) in layers.iter().take(MAX_LAYERS) {
        let x: Vec<f32> = if (*r - rate).abs() > 0.5 {
            resample(x, *r, rate)
        } else {
            x.to_vec()
        };
        let n = x.len();
        if n == 0 {
            continue;
        }
        let a = ((e.start * n as f32) as usize).min(n - 1);
        let b = ((e.end * n as f32).ceil() as usize).clamp(a + 1, n);
        let b = if b - a < 64 { (a + 64).min(n) } else { b };
        let mut seg = x[a..b].to_vec();
        if e.reverse {
            seg.reverse();
        }
        // Fades: the edit's, or a short one where a cut is inside the
        // sound (the start after a reverse is the old end).
        let (cut_head, cut_tail) = if e.reverse {
            (b < n, a > 0)
        } else {
            (a > 0, b < n)
        };
        let fi = if e.fade_in_ms > 0.0 {
            e.fade_in_ms * 0.001
        } else if cut_head {
            0.0008
        } else {
            0.0
        };
        let fo = if e.fade_out_ms > 0.0 {
            e.fade_out_ms * 0.001
        } else if cut_tail {
            0.003
        } else {
            0.0
        };
        let m = seg.len();
        let fin = ((fi * rate) as usize).min(m);
        let fout = ((fo * rate) as usize).min(m);
        for (i, s) in seg.iter_mut().take(fin).enumerate() {
            let t = i as f32 / fin as f32;
            *s *= 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
        }
        for k in 0..fout {
            let t = k as f32 / fout as f32;
            seg[m - 1 - k] *= 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
        }
        spans.push((out.len(), out.len() + m));
        out.extend_from_slice(&seg);
    }
    SampleData {
        l: out,
        r: Vec::new(),
        rate,
        path: path.to_string(),
        layers: if spans.len() > 1 { spans } else { Vec::new() },
        rr_random: e.rr == RR_RANDOM,
    }
}

/// Linear resampling (layers of another rate than the first).
pub fn resample(x: &[f32], from: f32, to: f32) -> Vec<f32> {
    let n = ((x.len() as f64) * to as f64 / from as f64).round() as usize;
    let step = from as f64 / to as f64;
    (0..n)
        .map(|i| {
            let p = i as f64 * step;
            let k = p as usize;
            let f = (p - k as f64) as f32;
            let a = x.get(k).copied().unwrap_or(0.0);
            let b = x.get(k + 1).copied().unwrap_or(a);
            a + (b - a) * f
        })
        .collect()
}

// ---------------------------------------------------------------- round robin

/// A round robin name: (the name the layers share, lower case; the
/// layer's number). `kick_1`, `Kick-2`, `kick 03`, `kick_rr2`, `kick-a`
/// (a to h) all are; `kick` and `808` are not.
pub fn rr_split(stem: &str) -> Option<(String, u32)> {
    let s = stem.trim_end();
    // "rr2", "RR 2" at the end.
    let lower = s.to_ascii_lowercase();
    let digits = lower
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .count();
    if digits > 0 && digits <= 3 {
        let head = &s[..s.len() - digits];
        let n: u32 = lower[lower.len() - digits..].parse().ok()?;
        let head_l = head.to_ascii_lowercase();
        let head = if head_l.ends_with("rr") {
            &head[..head.len() - 2]
        } else if head_l.ends_with("rr ") || head_l.ends_with("rr_") || head_l.ends_with("rr-") {
            &head[..head.len() - 3]
        } else {
            head
        };
        // A separator before the number (or "rr"), then a name with letters.
        let sep = head.ends_with(is_sep) || head_l.trim_end_matches(is_sep).ends_with("rr");
        let base = head.trim_end_matches(is_sep);
        if (sep || head.len() < s.len() - digits) && base.chars().any(|c| c.is_alphabetic()) {
            return Some((base.to_lowercase(), n));
        }
        return None;
    }
    // "-a" to "-h" after a separator.
    let mut it = s.chars().rev();
    let last = it.next()?;
    let before = it.next()?;
    if ('a'..='h').contains(&last.to_ascii_lowercase()) && matches!(before, '_' | '-' | ' ') {
        let base = s[..s.len() - 2].trim_end_matches(is_sep);
        if base.chars().any(|c| c.is_alphabetic()) && base.chars().count() >= 2 {
            return Some((
                base.to_lowercase(),
                last.to_ascii_lowercase() as u32 - 'a' as u32 + 1,
            ));
        }
    }
    None
}

/// The audio files in `dir`, sorted (not recursive).
pub fn audio_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_file() && crate::audiofile::is_audio(p))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

/// The files of `first`'s round robin in its folder, in layer order (at
/// most `MAX_LAYERS`); just `first` when its name is not a round robin
/// name.
pub fn rr_layers(first: &Path) -> Vec<PathBuf> {
    let stem = first
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let Some((base, _)) = rr_split(&stem) else {
        return vec![first.to_path_buf()];
    };
    let dir = first.parent().unwrap_or(Path::new("."));
    let mut v: Vec<(u32, PathBuf)> = audio_files(dir)
        .into_iter()
        .filter_map(|p| {
            let st = p.file_stem()?.to_string_lossy().to_string();
            let (b, n) = rr_split(&st)?;
            (b == base).then_some((n, p))
        })
        .collect();
    v.sort_by_key(|(n, _)| *n);
    v.truncate(MAX_LAYERS);
    if v.is_empty() {
        return vec![first.to_path_buf()];
    }
    v.into_iter().map(|(_, p)| p).collect()
}

// ---------------------------------------------------------------- files

/// A file's size (low 32 bits, never 0) and a hash of its start, its end
/// and its size (FNV-1a, never 0): enough to know a moved file again.
pub fn file_sig(path: &Path) -> Option<(u32, u32)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    const PART: u64 = 64 * 1024;
    let mut buf = Vec::with_capacity(2 * PART as usize);
    (&mut f).take(PART).read_to_end(&mut buf).ok()?;
    if len > 2 * PART {
        f.seek(SeekFrom::Start(len - PART)).ok()?;
        f.take(PART).read_to_end(&mut buf).ok()?;
    } else {
        f.take(PART).read_to_end(&mut buf).ok()?;
    }
    let mut h: u32 = 0x811c_9dc5;
    for b in buf.iter().chain(len.to_le_bytes().iter()) {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    Some(((len as u32).max(1), h.max(1)))
}

/// A file name for a kit or a folder: no slashes or control characters.
pub fn safe_name(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() || c == ':' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_start_matches('.').trim().to_string();
    if s.is_empty() {
        "Untitled".into()
    } else {
        s.chars().take(80).collect()
    }
}

pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn unquote(v: &str) -> String {
    let v = v.trim();
    let Some(inner) = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return v.to_string();
    };
    let mut out = String::new();
    let mut esc = false;
    for c in inner.chars() {
        if esc {
            out.push(if c == 'n' { '\n' } else { c });
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else {
            out.push(c);
        }
    }
    out
}

/// `path` relative to `dir` when it is inside it ("" otherwise).
pub fn relative_to(path: &str, dir: &Path) -> String {
    Path::new(path)
        .strip_prefix(dir)
        .map(|r| r.to_string_lossy().to_string())
        .unwrap_or_default()
}

// ---------------------------------------------------------------- missing

/// A sample that is missing: its text slot, the path it had, its size and
/// hash when known.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub slot: usize,
    pub path: String,
    pub size: u32,
    pub hash: u32,
}

/// The most entries Find again looks at, and how deep.
pub const FIND_MAX_ENTRIES: usize = 60_000;
pub const FIND_DEPTH: usize = 6;

/// Where Find again looks, nearest first: `extra` (a folder the player
/// chose), each missing file's old folder and the folders above it (three
/// levels), the music and sample folders, the NIRUSAMPLE library, the
/// plugin's own folders (`plugin_dirs`: its library, its kits) and the
/// home folder.
pub fn find_roots(miss: &[Missing], extra: Option<&Path>, plugin_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if p.is_dir() && !roots.iter().any(|r| r == &p) {
            roots.push(p);
        }
    };
    if let Some(e) = extra {
        add(e.to_path_buf());
    }
    for m in miss {
        let mut p = Path::new(&m.path).parent();
        for _ in 0..4 {
            let Some(d) = p else { break };
            add(d.to_path_buf());
            p = d.parent();
        }
    }
    if let Some(h) = crate::preset::home() {
        for d in ["Music", "Samples", "Audio", "Sounds", "Documents"] {
            add(h.join(d));
        }
    }
    if let Some(d) = crate::files::library_dir("samples") {
        add(d);
    }
    for d in plugin_dirs {
        add(d.clone());
    }
    if let Some(h) = crate::preset::home() {
        add(h);
    }
    roots
}

/// Look for the missing files under `roots`: a file of the same name
/// (and, when known, the same size and hash) first, else any file of the
/// same size and hash. (slot, found path) for each found. Bounded by
/// `FIND_MAX_ENTRIES` and `FIND_DEPTH`; hidden folders are skipped.
pub fn find_again(miss: &[Missing], roots: &[PathBuf]) -> Vec<(usize, String)> {
    let mut found: Vec<Option<String>> = vec![None; miss.len()];
    let mut by_size: Vec<Option<String>> = vec![None; miss.len()];
    let names: Vec<String> = miss
        .iter()
        .map(|m| {
            Path::new(&m.path)
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        })
        .collect();
    let mut seen = 0usize;
    let mut visited: Vec<PathBuf> = Vec::new();
    'roots: for root in roots {
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if visited.iter().any(|v| v == &dir) {
                continue;
            }
            visited.push(dir.clone());
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in rd.flatten() {
                seen += 1;
                if seen > FIND_MAX_ENTRIES {
                    break 'roots;
                }
                let p = e.path();
                let fname = e.file_name().to_string_lossy().to_string();
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_dir() {
                    if depth < FIND_DEPTH && !fname.starts_with('.') {
                        stack.push((p, depth + 1));
                    }
                    continue;
                }
                if !ft.is_file() || !crate::audiofile::is_audio(&p) {
                    continue;
                }
                let lower = fname.to_lowercase();
                let size = e.metadata().map(|m| m.len() as u32).unwrap_or(0).max(1);
                for (i, m) in miss.iter().enumerate() {
                    if found[i].is_some() {
                        continue;
                    }
                    let same_name = lower == names[i];
                    let size_ok = m.size == 0 || m.size == size;
                    if !(size_ok && (same_name || m.size != 0)) {
                        continue;
                    }
                    let hash_ok = m.hash == 0 || file_sig(&p).is_some_and(|(_, h)| h == m.hash);
                    if same_name && (hash_ok || m.size == 0) {
                        found[i] = Some(p.to_string_lossy().to_string());
                    } else if m.size != 0 && m.hash != 0 && hash_ok && by_size[i].is_none() {
                        by_size[i] = Some(p.to_string_lossy().to_string());
                    }
                }
                if found.iter().all(Option::is_some) {
                    break 'roots;
                }
            }
        }
    }
    miss.iter()
        .enumerate()
        .filter_map(|(i, m)| {
            found[i]
                .clone()
                .or_else(|| by_size[i].clone())
                .map(|p| (m.slot, p))
        })
        .collect()
}

/// Copies files into `dir`, each once (a second file of the same name
/// gets a number), and remembers where each went.
pub struct Copier {
    pub dir: PathBuf,
    pub done: Vec<(String, PathBuf)>,
    pub failed: Vec<String>,
}

impl Copier {
    pub fn new(dir: &Path) -> Copier {
        Copier {
            dir: dir.to_path_buf(),
            done: Vec::new(),
            failed: Vec::new(),
        }
    }

    /// Copy `src` (once); where it is now.
    pub fn copy(&mut self, src: &str) -> Option<PathBuf> {
        if let Some((_, d)) = self.done.iter().find(|(s, _)| s == src) {
            return Some(d.clone());
        }
        let sp = Path::new(src);
        if !sp.is_file() {
            self.failed.push(src.to_string());
            return None;
        }
        // Already inside the folder: keep it.
        if sp.starts_with(&self.dir) {
            self.done.push((src.to_string(), sp.to_path_buf()));
            return Some(sp.to_path_buf());
        }
        let _ = std::fs::create_dir_all(&self.dir);
        let name = sp.file_name()?.to_string_lossy().to_string();
        let stem = sp.file_stem()?.to_string_lossy().to_string();
        let ext = sp
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let mut dst = self.dir.join(&name);
        let mut k = 2;
        while dst.exists() || self.done.iter().any(|(_, d)| d == &dst) {
            // The same file copied before: use it.
            if dst.exists() && file_sig(&dst) == file_sig(sp) {
                break;
            }
            dst = self.dir.join(format!("{stem} {k}{ext}"));
            k += 1;
        }
        if !dst.exists() && std::fs::copy(sp, &dst).is_err() {
            self.failed.push(src.to_string());
            return None;
        }
        self.done.push((src.to_string(), dst.clone()));
        Some(dst)
    }

    /// `src` and, for a round robin pad, the other layers beside it.
    pub fn copy_pad(&mut self, src: &str, rr: bool) -> Option<PathBuf> {
        if rr {
            for p in rr_layers(Path::new(src)) {
                let _ = self.copy(&p.to_string_lossy());
            }
        }
        self.copy(src)
    }
}
