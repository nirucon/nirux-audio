//! PULSE kits (0.23): pad names, folders as kits, kit files, missing
//! samples, collecting samples, per-pad sample edits and round robin.
//!
//! What a pad is lives in the patch: its sample file in the text slot
//! `STR_PULSE + v`, and in the data words `pad_word(v, ..)` the player's
//! own name (`PAD_NAME`), the sample edit (`PAD_EDIT`, see [`PadEdit`])
//! and the file's size and hash (`PAD_SIZE`, `PAD_HASH`) to find it again
//! when it moved. All zero is a 0.22 pad. Data words are undone and redone
//! with the editor's other edits and mark the host's project changed.
//!
//! The loader thread turns a pad's file (and its round robin layers) and
//! its edit into the `SampleData` PULSE plays ([`pad_sample`]); nothing
//! here runs on the audio thread.
use crate::live::SampleCache;
use crate::params::*;
use crate::sampler::SampleData;
use niruaudio::engines::beat::pulse::{BONES, CHAINS, CLANK, FRAME, HEART, RITUAL, TAIKO, THUNDER};
use niruaudio::shared::Shared;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The most layers a round robin pad plays.
pub const MAX_LAYERS: usize = 8;
/// Bytes of a pad's own name (UTF-8, cut at a character).
pub const NAME_BYTES: usize = PAD_NAME_WORDS * 4;
/// A fade's step in the edit word (milliseconds): fade in up to 510 ms,
/// fade out up to 1275 ms.
pub const FADE_IN_STEP_MS: f32 = 2.0;
pub const FADE_OUT_STEP_MS: f32 = 5.0;
/// Round robin modes.
pub const RR_OFF: u8 = 0;
pub const RR_CYCLE: u8 = 1;
pub const RR_RANDOM: u8 = 2;
pub const RR_NAMES: [&str; 3] = ["OFF", "IN TURN", "RANDOM"];

// ---------------------------------------------------------------- names

/// Words holding `name` (zero padded, cut at a character boundary).
pub fn name_words(name: &str) -> [u32; PAD_NAME_WORDS] {
    let mut b = [0u8; NAME_BYTES];
    let mut n = 0;
    for ch in name.trim().chars() {
        let l = ch.len_utf8();
        if n + l > NAME_BYTES {
            break;
        }
        ch.encode_utf8(&mut b[n..]);
        n += l;
    }
    std::array::from_fn(|i| {
        u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
    })
}

/// The name in `words` ("" none).
pub fn words_name(words: &[u32]) -> String {
    let mut b = Vec::with_capacity(NAME_BYTES);
    for w in words.iter().take(PAD_NAME_WORDS) {
        b.extend_from_slice(&w.to_le_bytes());
    }
    while b.last() == Some(&0) {
        b.pop();
    }
    String::from_utf8_lossy(&b).trim().to_string()
}

/// Pad `v`'s own name ("" when it is named after its file).
pub fn user_name(shared: &Shared, v: usize) -> String {
    let w: Vec<u32> = (0..PAD_NAME_WORDS)
        .map(|k| shared.data_get(pad_word(v, PAD_NAME + k)))
        .collect();
    words_name(&w)
}

/// Give pad `v` its own name ("": back to the file's name). One undo step.
pub fn set_user_name(shared: &Shared, v: usize, name: &str) {
    let w = name_words(name);
    shared.data_gesture(true);
    for (k, x) in w.iter().enumerate() {
        shared.data_edit(pad_word(v, PAD_NAME + k), *x);
    }
    shared.data_gesture(false);
    shared.wake();
}

/// A pad's name: its own, else its file's (tidied; a round robin pad the
/// name the layers share), else the built-in voice's.
pub fn pad_name(shared: &Shared, v: usize) -> String {
    let v = v.min(PULSE_VOICES - 1);
    let own = user_name(shared, v);
    if !own.is_empty() {
        return own;
    }
    let e = pad_edit(shared, v);
    auto_name(&shared.string(STR_PULSE + v), e.rr != RR_OFF)
        .unwrap_or_else(|| PULSE_NAMES[v].to_string())
}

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
fn is_sep(c: char) -> bool {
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

pub fn edit_words(shared: &Shared, v: usize) -> [u32; 2] {
    [
        shared.data_get(pad_word(v, PAD_EDIT)),
        shared.data_get(pad_word(v, PAD_EDIT + 1)),
    ]
}

pub fn pad_edit(shared: &Shared, v: usize) -> PadEdit {
    PadEdit::unpack(edit_words(shared, v))
}

/// Set pad `v`'s edit (an undo step of its own unless inside a gesture).
pub fn set_pad_edit(shared: &Shared, v: usize, e: &PadEdit) {
    let w = e.pack();
    shared.data_edit(pad_word(v, PAD_EDIT), w[0]);
    shared.data_edit(pad_word(v, PAD_EDIT + 1), w[1]);
    shared.wake();
}

/// The edit a patch's data words give pad `v`.
pub fn edit_of(data: Option<&[u32]>, v: usize) -> PadEdit {
    let g = |k: usize| {
        data.and_then(|d| d.get(pad_word(v, k)).copied())
            .unwrap_or(0)
    };
    PadEdit::unpack([g(PAD_EDIT), g(PAD_EDIT + 1)])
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
fn resample(x: &[f32], from: f32, to: f32) -> Vec<f32> {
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

/// The sample pad `path` plays with `e` (loader thread): a plain pad is
/// the file mixed to mono, as before 0.23; an edited or round robin pad
/// is baked and kept in `cache` under its edit.
pub fn pad_sample(cache: &mut SampleCache, path: &str, e: &PadEdit) -> Option<Arc<SampleData>> {
    if path.is_empty() {
        return None;
    }
    if e.is_plain() {
        return cache.get_mono(path);
    }
    let w = e.pack();
    let key = format!("{path}\u{0}pad{:08x}{:08x}", w[0], w[1]);
    if let Some(s) = cache.map.get(&key) {
        return Some(s.clone());
    }
    let files: Vec<String> = if e.rr != RR_OFF {
        rr_layers(Path::new(path))
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect()
    } else {
        vec![path.to_string()]
    };
    let monos: Vec<Arc<SampleData>> = files.iter().filter_map(|f| cache.get_mono(f)).collect();
    if monos.is_empty() {
        return None;
    }
    let layers: Vec<(&[f32], f32)> = monos.iter().map(|m| (&m.l[..], m.rate)).collect();
    let s = Arc::new(bake(&layers, e, path));
    cache.map.insert(key, s.clone());
    Some(s)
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

/// `$XDG_CONFIG_HOME/nirux-audio/nirudamb` (or `~/.config/...`).
pub fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nirux-audio").join("nirudamb"))
}

/// Where kits are kept.
pub fn kits_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("kits"))
}

/// Where CHOP TO PULSE writes its slices and field recordings.
pub fn chops_dir() -> Option<PathBuf> {
    niruaudio::files::library_dir("nirudamb").map(|d| d.join("chops"))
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

fn quote(s: &str) -> String {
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

fn unquote(v: &str) -> String {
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

// ---------------------------------------------------------------- kits

/// One pad of a kit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KitPad {
    /// The sample ("" the synthesized sound).
    pub path: String,
    /// Its own name ("" named after the file).
    pub name: String,
    pub edit: [u32; 2],
    pub size: u32,
    pub hash: u32,
}

/// A kit: eight pads, kept apart from patches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kit {
    pub name: String,
    pub pads: [KitPad; PULSE_VOICES],
}

/// The pads as they are now.
pub fn kit_of(shared: &Shared, name: &str) -> Kit {
    Kit {
        name: name.trim().to_string(),
        pads: std::array::from_fn(|v| KitPad {
            path: shared.string(STR_PULSE + v),
            name: user_name(shared, v),
            edit: edit_words(shared, v),
            size: shared.data_get(pad_word(v, PAD_SIZE)),
            hash: shared.data_get(pad_word(v, PAD_HASH)),
        }),
    }
}

/// A kit file's text. `dir` is the kit file's folder: a sample inside it
/// is also written relative to it.
pub fn write_kit(k: &Kit, dir: Option<&Path>) -> String {
    let mut s = String::from("# NIRUDAMB kit: eight PULSE pads (samples, names, edits)\n");
    s.push_str(&format!("name = {}\n", quote(&k.name)));
    for (v, p) in k.pads.iter().enumerate() {
        let n = v + 1;
        s.push_str(&format!("\npad{n} = {}\n", quote(&p.path)));
        if let Some(d) = dir {
            let rel = relative_to(&p.path, d);
            if !rel.is_empty() {
                s.push_str(&format!("pad{n}_rel = {}\n", quote(&rel)));
            }
        }
        if !p.name.is_empty() {
            s.push_str(&format!("pad{n}_name = {}\n", quote(&p.name)));
        }
        if p.edit != [0, 0] {
            s.push_str(&format!(
                "pad{n}_edit = \"{:08x} {:08x}\"\n",
                p.edit[0], p.edit[1]
            ));
        }
        if p.size != 0 {
            s.push_str(&format!(
                "pad{n}_file = \"{:08x} {:08x}\"\n",
                p.size, p.hash
            ));
        }
    }
    s
}

fn two_hex(v: &str) -> Option<[u32; 2]> {
    let mut it = v.split_whitespace();
    let a = u32::from_str_radix(it.next()?, 16).ok()?;
    let b = u32::from_str_radix(it.next()?, 16).ok()?;
    Some([a, b])
}

/// A kit from its text. A sample not found where it was written is looked
/// for relative to `dir` (a kit moved with its samples).
pub fn parse_kit(text: &str, dir: Option<&Path>) -> Kit {
    let mut k = Kit::default();
    let mut rel: [String; PULSE_VOICES] = Default::default();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = unquote(val);
        if key == "name" {
            k.name = val;
            continue;
        }
        let Some(rest) = key.strip_prefix("pad") else {
            continue;
        };
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let Ok(n) = digits.parse::<usize>() else {
            continue;
        };
        if !(1..=PULSE_VOICES).contains(&n) {
            continue;
        }
        let p = &mut k.pads[n - 1];
        match &rest[digits.len()..] {
            "" => p.path = niruaudio::preset::resolve_path(&val, dir),
            "_rel" => rel[n - 1] = val,
            "_name" => p.name = val,
            "_edit" => p.edit = two_hex(&val).unwrap_or([0, 0]),
            "_file" => {
                let w = two_hex(&val).unwrap_or([0, 0]);
                p.size = w[0];
                p.hash = w[1];
            }
            _ => {}
        }
    }
    if let Some(d) = dir {
        for (p, r) in k.pads.iter_mut().zip(rel.iter()) {
            if !r.is_empty() && !Path::new(&p.path).exists() {
                let cand = d.join(r);
                if cand.exists() {
                    p.path = cand.to_string_lossy().to_string();
                }
            }
        }
    }
    k
}

/// Load a kit into the pads: samples, names, edits (one undo step for the
/// names and edits; the samples load on the loader thread).
pub fn apply_kit(shared: &Shared, k: &Kit) {
    shared.data_gesture(true);
    for (v, p) in k.pads.iter().enumerate() {
        let w = name_words(&p.name);
        for (i, x) in w.iter().enumerate() {
            shared.data_edit(pad_word(v, PAD_NAME + i), *x);
        }
        shared.data_edit(pad_word(v, PAD_EDIT), p.edit[0]);
        shared.data_edit(pad_word(v, PAD_EDIT + 1), p.edit[1]);
        shared.data_edit(pad_word(v, PAD_SIZE), p.size);
        shared.data_edit(pad_word(v, PAD_HASH), p.hash);
        shared.set_string(STR_PULSE + v, &p.path);
    }
    shared.data_gesture(false);
    shared.wake();
}

/// Save the pads as kit `name` in the kits folder; the file's path.
pub fn save_kit(shared: &Shared, name: &str) -> Result<PathBuf, String> {
    let dir = kits_dir().ok_or("no config folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.kit", safe_name(name)));
    let k = kit_of(shared, name);
    std::fs::write(&path, write_kit(&k, Some(&dir))).map_err(|e| e.to_string())?;
    Ok(path)
}

/// The saved kits (name, file), by name.
pub fn list_kits() -> Vec<(String, PathBuf)> {
    let Some(dir) = kits_dir() else {
        return Vec::new();
    };
    let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "kit"))
                .map(|p| {
                    let name = std::fs::read_to_string(&p)
                        .ok()
                        .map(|t| parse_kit(&t, None).name)
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| {
                            p.file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default()
                        });
                    (name, p)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|(n, _)| n.to_lowercase());
    v
}

/// Read a kit file.
pub fn read_kit(path: &Path) -> Result<Kit, String> {
    let t = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut k = parse_kit(&t, path.parent());
    if k.name.is_empty() {
        k.name = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
    }
    Ok(k)
}

// ---------------------------------------------------------------- folders

/// The lanes, by what goes on them.
pub struct Rule {
    /// The kind of sound (shown in the preview).
    pub kind: &'static str,
    /// Words matched at the start of a word of the name ("kick" matches
    /// "kicks", "kickdrum"; a word under four letters only as itself or
    /// with "s" or "es").
    pub words: &'static [&'static str],
    /// Short forms matched as a whole word ("bd", "hh").
    pub abbr: &'static [&'static str],
    /// The lanes it goes to, first choice first.
    pub lanes: &'static [usize],
}

/// The folder rules, in the order they are tried (the first that names a
/// file takes it; kicks are placed before snares, and so on). Lanes:
/// 1 frame drum, 2 ritual drum, 3 taiko, 4 bones, 5 chains, 6 heartbeat,
/// 7 clank, 8 thunder.
pub const RULES: [Rule; 10] = [
    Rule {
        kind: "Kick",
        words: &["kick", "kik", "bassdrum", "boom", "thump"],
        abbr: &["bd", "kd", "bdr"],
        lanes: &[HEART, RITUAL, TAIKO],
    },
    Rule {
        kind: "Snare",
        words: &["snare", "snr"],
        abbr: &["sd", "sn", "sna"],
        lanes: &[FRAME, BONES, RITUAL],
    },
    Rule {
        kind: "Hat",
        words: &["hat", "hihat", "closedhat", "openhat"],
        abbr: &["hh", "ch", "oh", "chh", "ohh", "phh", "cl", "op"],
        lanes: &[CHAINS, BONES],
    },
    Rule {
        kind: "Tom",
        words: &[
            "tom", "floortom", "taiko", "conga", "bongo", "timpani", "drum",
        ],
        abbr: &["lt", "mt", "ht", "ft", "tm"],
        lanes: &[TAIKO, RITUAL, FRAME],
    },
    Rule {
        kind: "Clap or rim",
        words: &["clap", "rim", "rimshot", "snap", "sidestick", "crosstick"],
        abbr: &["cp", "clp", "rs", "rm", "xs"],
        lanes: &[BONES, FRAME],
    },
    Rule {
        kind: "Percussion",
        words: &[
            "perc",
            "percussion",
            "wood",
            "block",
            "clave",
            "stick",
            "click",
            "knock",
            "bone",
            "tick",
            "cowbell",
            "tabla",
        ],
        abbr: &["prc", "pc", "wb", "cb"],
        lanes: &[BONES, FRAME, CLANK],
    },
    Rule {
        kind: "Shaker",
        words: &[
            "shaker",
            "shake",
            "tamb",
            "tambourine",
            "maraca",
            "rattle",
            "cabasa",
        ],
        abbr: &["shk", "sh", "tb"],
        lanes: &[BONES, CHAINS],
    },
    Rule {
        kind: "Cymbal",
        words: &["crash", "ride", "cymbal", "china", "splash", "gong", "bell"],
        abbr: &["cy", "cym", "cr", "rd"],
        lanes: &[THUNDER, CHAINS],
    },
    Rule {
        kind: "Metal",
        words: &[
            "metal", "clank", "anvil", "chain", "pipe", "scrape", "hammer", "iron", "steel", "tin",
            "spring",
        ],
        abbr: &[],
        lanes: &[CLANK, CHAINS],
    },
    Rule {
        kind: "Noise or FX",
        words: &[
            "noise", "fx", "sfx", "impact", "hit", "riser", "thunder", "rumble", "sweep",
            "texture", "atmo", "drone", "fall",
        ],
        abbr: &["nz", "imp"],
        lanes: &[THUNDER, CLANK],
    },
];

/// The words of a name for matching: lower case, split on anything but
/// letters and digits, between a lower and an upper letter, and between
/// letters and digits ("BD01" -> "bd", "01"; "KickDeep" -> "kick", "deep").
pub fn match_words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        let brk = match prev {
            None => false,
            Some(p) => {
                !c.is_alphanumeric()
                    || (p.is_lowercase() && c.is_uppercase())
                    || (p.is_alphabetic() && c.is_ascii_digit())
                    || (p.is_ascii_digit() && c.is_alphabetic())
            }
        };
        if brk && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if c.is_alphanumeric() {
            cur.extend(c.to_lowercase());
        }
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The rule that names a file (its index in `RULES`).
pub fn classify(name: &str) -> Option<usize> {
    let words = match_words(name);
    RULES.iter().position(|r| {
        words.iter().any(|w| {
            r.abbr.contains(&w.as_str())
                || r.words.iter().any(|k| match w.strip_prefix(k) {
                    // "kicks", "kickdrum"; a short word only as
                    // itself or plural ("hats", not "hatchet").
                    Some(rest) => k.len() >= 4 || matches!(rest, "" | "s" | "es"),
                    None => false,
                })
        })
    })
}

/// One sound of a folder: a file, or a round robin of files.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderEntry {
    pub path: PathBuf,
    /// The pad's name it gets.
    pub name: String,
    /// Layers (1: a single file).
    pub layers: usize,
    /// Its rule (`RULES`), if one named it.
    pub rule: Option<usize>,
}

impl FolderEntry {
    pub fn rr(&self) -> bool {
        self.layers > 1
    }
}

/// A folder laid out on the eight lanes, before it is applied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderPlan {
    pub dir: PathBuf,
    pub lanes: [Option<FolderEntry>; PULSE_VOICES],
    /// Sounds that found no lane.
    pub spare: Vec<FolderEntry>,
}

/// The sounds among `files`: round robins grouped (not toms: tom 1, 2
/// and 3 are three drums), in name order.
pub fn entries(files: &[PathBuf]) -> Vec<FolderEntry> {
    let mut out: Vec<FolderEntry> = Vec::new();
    let mut groups: Vec<(String, Vec<(u32, PathBuf)>)> = Vec::new();
    for p in files {
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let rule = classify(&stem);
        let tom = rule.is_some_and(|r| RULES[r].kind == "Tom");
        match rr_split(&stem).filter(|_| !tom) {
            Some((base, n)) => match groups.iter_mut().find(|g| g.0 == base) {
                Some(g) => g.1.push((n, p.clone())),
                None => groups.push((base, vec![(n, p.clone())])),
            },
            None => out.push(FolderEntry {
                path: p.clone(),
                name: tidy_name(&stem),
                layers: 1,
                rule,
            }),
        }
    }
    for (_, mut g) in groups {
        g.sort_by_key(|x| x.0);
        let first = g[0].1.clone();
        let stem = first
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if g.len() == 1 {
            // A lone "kick_1" is a file of its own.
            out.push(FolderEntry {
                path: first,
                name: tidy_name(&stem),
                layers: 1,
                rule: classify(&stem),
            });
            continue;
        }
        let base = rr_split(&stem).map(|b| b.0).unwrap_or(stem.clone());
        let raw_base: String = stem.chars().take(base.chars().count()).collect();
        let name = tidy_name(&raw_base);
        out.push(FolderEntry {
            path: first,
            rule: classify(&raw_base),
            name,
            layers: g.len().min(MAX_LAYERS),
        });
    }
    out.sort_by_key(|e| {
        e.path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    out
}

/// Lay files out on the lanes: each rule's sounds go to its lanes in
/// order (`RULES`), what no rule names (or finds no free lane for) fills
/// the free lanes from the first, the rest are spare.
pub fn plan_files(files: &[PathBuf]) -> FolderPlan {
    let mut plan = FolderPlan::default();
    let mut left: Vec<FolderEntry> = Vec::new();
    let all = entries(files);
    for (ri, rule) in RULES.iter().enumerate() {
        for e in all.iter().filter(|e| e.rule == Some(ri)) {
            match rule.lanes.iter().find(|&&l| plan.lanes[l].is_none()) {
                Some(&l) => plan.lanes[l] = Some(e.clone()),
                None => left.push(e.clone()),
            }
        }
    }
    let mut rest: Vec<FolderEntry> = all.iter().filter(|e| e.rule.is_none()).cloned().collect();
    rest.extend(left);
    for e in rest {
        match (0..PULSE_VOICES).find(|&l| plan.lanes[l].is_none()) {
            Some(l) => plan.lanes[l] = Some(e),
            None => plan.spare.push(e),
        }
    }
    plan
}

/// A folder's plan (its audio files, not its subfolders).
pub fn plan_folder(dir: &Path) -> FolderPlan {
    let mut p = plan_files(&audio_files(dir));
    p.dir = dir.to_path_buf();
    p
}

/// Apply a plan: each lane's sound on its pad (named after the file, the
/// edits cleared, round robins in turn); a lane without a sound keeps its
/// pad.
pub fn apply_plan(shared: &Shared, plan: &FolderPlan) -> usize {
    let mut n = 0;
    shared.data_gesture(true);
    for (v, e) in plan.lanes.iter().enumerate() {
        let Some(e) = e else { continue };
        for i in 0..PAD_NAME_WORDS {
            shared.data_edit(pad_word(v, PAD_NAME + i), 0);
        }
        let ed = PadEdit {
            rr: if e.rr() { RR_CYCLE } else { RR_OFF },
            ..Default::default()
        }
        .pack();
        shared.data_edit(pad_word(v, PAD_EDIT), ed[0]);
        shared.data_edit(pad_word(v, PAD_EDIT + 1), ed[1]);
        let (sz, h) = file_sig(&e.path).unwrap_or((0, 0));
        shared.data_edit(pad_word(v, PAD_SIZE), sz);
        shared.data_edit(pad_word(v, PAD_HASH), h);
        shared.set_string(STR_PULSE + v, &e.path.to_string_lossy());
        n += 1;
    }
    shared.data_gesture(false);
    shared.wake();
    n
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

/// The samples of the patch that are not where they were (pads and
/// channels).
pub fn missing(shared: &Shared) -> Vec<Missing> {
    let mut v = Vec::new();
    for p in 0..PULSE_VOICES {
        let path = shared.string(STR_PULSE + p);
        if !path.is_empty() && !Path::new(&path).exists() {
            v.push(Missing {
                slot: STR_PULSE + p,
                path,
                size: shared.data_get(pad_word(p, PAD_SIZE)),
                hash: shared.data_get(pad_word(p, PAD_HASH)),
            });
        }
    }
    for c in 0..CHANNELS {
        let path = shared.string(STR_SAMPLE + c);
        if !path.is_empty() && !Path::new(&path).exists() {
            v.push(Missing {
                slot: STR_SAMPLE + c,
                path,
                size: shared.data_get(chs_word(c, CHS_SIZE)),
                hash: shared.data_get(chs_word(c, CHS_HASH)),
            });
        }
    }
    v
}

/// The most entries Find again looks at, and how deep.
pub const FIND_MAX_ENTRIES: usize = 60_000;
pub const FIND_DEPTH: usize = 6;

/// Where Find again looks, nearest first: `extra` (a folder the player
/// chose), each missing file's old folder and the folders above it (three
/// levels), the music and sample folders, the NIRUSAMPLE library, the
/// kits and the home folder.
pub fn find_roots(miss: &[Missing], extra: Option<&Path>) -> Vec<PathBuf> {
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
    if let Some(h) = niruaudio::preset::home() {
        for d in ["Music", "Samples", "Audio", "Sounds", "Documents"] {
            add(h.join(d));
        }
    }
    if let Some(d) = niruaudio::files::library_dir("samples") {
        add(d);
    }
    if let Some(d) = niruaudio::files::library_dir("nirudamb") {
        add(d);
    }
    if let Some(d) = kits_dir() {
        add(d);
    }
    if let Some(h) = niruaudio::preset::home() {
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

// ---------------------------------------------------------------- collect

/// What Collect copies: (text slot, file) for each sample the patch uses
/// (channels, pads with their round robin layers, the Space impulse
/// response).
pub fn patch_files(shared: &Shared) -> Vec<(usize, String)> {
    let mut v = Vec::new();
    for c in 0..CHANNELS {
        v.push((STR_SAMPLE + c, shared.string(STR_SAMPLE + c)));
    }
    for p in 0..PULSE_VOICES {
        v.push((STR_PULSE + p, shared.string(STR_PULSE + p)));
    }
    v.push((STR_IR, shared.string(STR_IR)));
    v.retain(|(_, p)| !p.is_empty());
    v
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

/// The keys of a patch file's sample slots.
fn path_key(k: &str) -> bool {
    let k = k.strip_prefix("string.").unwrap_or(k);
    crate::live::STRING_KEYS[..CHANNELS].contains(&k)
        || crate::live::STRING_KEYS[STR_PULSE..STR_PULSE + PULSE_VOICES].contains(&k)
        || k == crate::live::STRING_KEYS[STR_IR]
}

/// A patch file's text with its samples copied by `cp` and written
/// relative to the patch (it will sit in `cp.dir`'s parent).
pub fn collect_patch_text(
    text: &str,
    base: Option<&Path>,
    cp: &mut Copier,
    out_dir: &Path,
) -> String {
    let data = text
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("data")
                .and_then(|r| r.trim().strip_prefix('='))
        })
        .map(|d| {
            unquote(d)
                .as_bytes()
                .chunks(8)
                .filter_map(|c| {
                    std::str::from_utf8(c)
                        .ok()
                        .and_then(|c| u32::from_str_radix(c, 16).ok())
                })
                .collect::<Vec<u32>>()
        });
    let mut out = String::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some((k, v)) = t.split_once('=') {
            let k = k.trim();
            if path_key(k) {
                let val = niruaudio::preset::resolve_path(&unquote(v), base);
                if !val.is_empty() {
                    let key = k.strip_prefix("string.").unwrap_or(k);
                    let pad = crate::live::STRING_KEYS[STR_PULSE..STR_PULSE + PULSE_VOICES]
                        .iter()
                        .position(|s| *s == key);
                    let rr = pad.is_some_and(|p| edit_of(data.as_deref(), p).rr != RR_OFF);
                    if let Some(dst) = cp.copy_pad(&val, rr) {
                        let rel = relative_to(&dst.to_string_lossy(), out_dir);
                        let w = if rel.is_empty() {
                            dst.to_string_lossy().to_string()
                        } else {
                            rel
                        };
                        out.push_str(&format!("{k} = {}\n", quote(&w)));
                        continue;
                    }
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// What Collect did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collected {
    /// The patch's text slots and their new files.
    pub slots: Vec<(usize, String)>,
    /// The new set list file, when a set was collected.
    pub set: Option<PathBuf>,
    pub copied: usize,
    pub failed: Vec<String>,
}

/// Collect into `dest`: the patch's samples (and the loaded kit's, which
/// are the pads') into `dest/samples`, and when a set list is open its
/// user patches (with their samples, written relative) and a copy of the
/// set list that names them by file, so the folder moves to another
/// computer whole. Factory patches stay named.
pub fn collect(
    dest: &Path,
    files: &[(usize, String, bool)],
    set: Option<(&Path, &str, &[String])>,
    known: &[niruaudio::preset::Preset],
) -> Collected {
    let samples = dest.join("samples");
    let mut cp = Copier::new(&samples);
    let mut res = Collected::default();
    for (slot, path, rr) in files {
        if let Some(d) = cp.copy_pad(path, *rr) {
            res.slots.push((*slot, d.to_string_lossy().to_string()));
        }
    }
    if let Some((set_path, set_name, refs)) = set {
        let set_dir = set_path.parent();
        let mut new_refs = Vec::new();
        for r in refs {
            let named = known.iter().rev().find(|p| p.name.eq_ignore_ascii_case(r));
            let (text, base) = match named {
                Some(p) if p.factory => {
                    new_refs.push(r.clone());
                    continue;
                }
                Some(p) => match p
                    .path
                    .as_ref()
                    .and_then(|f| std::fs::read_to_string(f).ok())
                {
                    Some(t) => (
                        t,
                        p.path
                            .as_ref()
                            .and_then(|f| f.parent().map(Path::to_path_buf)),
                    ),
                    None => {
                        new_refs.push(r.clone());
                        continue;
                    }
                },
                None => {
                    let path = PathBuf::from(resolve_ref(r, set_dir));
                    match std::fs::read_to_string(&path) {
                        Ok(t) => (t, path.parent().map(Path::to_path_buf)),
                        Err(_) => {
                            new_refs.push(r.clone());
                            continue;
                        }
                    }
                }
            };
            let name = niruaudio::preset::parse_preset(&PARAMS, &text, false).name;
            let file = format!("{}.toml", safe_name(&name));
            let out = collect_patch_text(&text, base.as_deref(), &mut cp, dest);
            if std::fs::create_dir_all(dest).is_ok()
                && std::fs::write(dest.join(&file), out).is_ok()
            {
                new_refs.push(format!("./{file}"));
            } else {
                res.failed.push(file);
                new_refs.push(r.clone());
            }
        }
        let fname = set_path
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| "set.txt".into());
        let p = dest.join(fname);
        if std::fs::write(&p, crate::live::write_set(set_name, &new_refs)).is_ok() {
            res.set = Some(p);
        }
    }
    res.copied = cp
        .done
        .iter()
        .filter(|(s, d)| Path::new(s) != d.as_path())
        .count();
    res.failed.extend(cp.failed);
    res
}

/// A set list's patch reference as a file: relative to the set list's
/// folder when it is a relative path ("./My Patch.toml").
pub fn resolve_ref(r: &str, set_dir: Option<&Path>) -> String {
    let p = Path::new(r);
    if (r.starts_with("./") || r.starts_with("../") || r.ends_with(".toml"))
        && !p.is_absolute()
        && !r.starts_with('~')
    {
        if let Some(d) = set_dir {
            return d.join(p).to_string_lossy().to_string();
        }
    }
    niruaudio::preset::resolve_path(r, None)
}

/// A set list's references made openable from its folder (the loader
/// reads them; names stay names).
pub fn set_refs(refs: Vec<String>, set_dir: Option<&Path>) -> Vec<String> {
    refs.into_iter()
        .map(|r| {
            let f = resolve_ref(&r, set_dir);
            if f != r && Path::new(&f).is_file() {
                f
            } else {
                r
            }
        })
        .collect()
}

// ---------------------------------------------------------------- jobs

/// The waveform of a pad's file for the KIT page: `COLS` (min, max) pairs
/// of its first layer, the file as it is (the edit is drawn over it).
#[derive(Clone, Debug, Default)]
pub struct Overview {
    pub path: String,
    pub peaks: Vec<(f32, f32)>,
    pub frames: usize,
    pub rate: f32,
    pub layers: usize,
}

pub const COLS: usize = 300;

pub fn overview(path: &str, x: &[f32], rate: f32, layers: usize) -> Overview {
    let n = x.len();
    let peaks = (0..COLS)
        .map(|c| {
            let a = c * n / COLS;
            let b = ((c + 1) * n / COLS).max(a + 1).min(n);
            x[a.min(n)..b]
                .iter()
                .fold((0.0f32, 0.0f32), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
        })
        .collect();
    Overview {
        path: path.into(),
        peaks,
        frames: n,
        rate,
        layers,
    }
}

/// What the loader and the editor share for the kit (in the hand-off).
#[derive(Default)]
pub struct KitJobs {
    pub overviews: Mutex<[Option<Arc<Overview>>; PULSE_VOICES]>,
    pub overview_gen: AtomicU64,
    /// The editor asks for a field recording of this many seconds of the
    /// input (0 none).
    pub field_secs: AtomicU32,
    /// A field recording written (the loader to the editor).
    pub field_done: Mutex<Option<String>>,
    /// The editor asks the loader to look at every pad again.
    pub reload: AtomicU32,
}

/// The loader's memory of the pads.
pub struct PadLoader {
    last: [(String, [u32; 2]); PULSE_VOICES],
    signed: Vec<String>,
    polls: u32,
}

impl Default for PadLoader {
    fn default() -> Self {
        PadLoader {
            last: Default::default(),
            signed: vec![String::new(); STR_COUNT],
            polls: 0,
        }
    }
}

impl PadLoader {
    /// The audio thread took a patch: its pads are what it plays now.
    pub fn synced(&mut self, shared: &Shared) {
        for (v, l) in self.last.iter_mut().enumerate() {
            *l = (shared.string(STR_PULSE + v), edit_words(shared, v));
        }
    }
}

/// The pads on the loader thread (every poll): a pad whose file or edit
/// changed is loaded and baked and handed to the audio thread; its
/// waveform is made; missing samples are marked; files found get their
/// size and hash written.
pub fn loader_poll(
    shared: &Shared,
    hand: &crate::live::Handoff,
    cache: &mut SampleCache,
    st: &mut PadLoader,
) {
    use crate::damb::scope;
    st.polls = st.polls.wrapping_add(1);
    if hand.kit.reload.swap(0, Ordering::AcqRel) != 0 {
        for l in st.last.iter_mut() {
            l.0 = "\u{0}".into();
        }
    }
    for v in 0..PULSE_VOICES {
        let path = shared.string(STR_PULSE + v);
        let w = edit_words(shared, v);
        let changed = st.last[v].0 != path || st.last[v].1 != w;
        if !changed {
            continue;
        }
        let path_changed = st.last[v].0 != path;
        st.last[v] = (path.clone(), w);
        let e = PadEdit::unpack(w);
        let s = pad_sample(cache, &path, &e);
        if s.is_none() && !path.is_empty() {
            let why = if Path::new(&path).exists() {
                "CANNOT READ"
            } else {
                "MISSING"
            };
            let f = Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            shared.set_status(&format!("PAD {}: {why} {f}", v + 1));
        }
        let layers = s.as_ref().map(|s| s.layers.len().max(1)).unwrap_or(0);
        if let Some(sc) = shared.scope.get(scope::PAD_LAYERS + v) {
            sc.set(layers as f32);
        }
        // The waveform of the file (its first layer) as it is.
        let ov = if path.is_empty() {
            None
        } else {
            let first = if e.rr != RR_OFF {
                rr_layers(Path::new(&path)).into_iter().next()
            } else {
                Some(PathBuf::from(&path))
            };
            first
                .and_then(|f| cache.get_mono(&f.to_string_lossy()))
                .map(|m| Arc::new(overview(&path, &m.l, m.rate, layers)))
        };
        if let Ok(mut o) = hand.kit.overviews.lock() {
            o[v] = ov;
        }
        hand.kit.overview_gen.fetch_add(1, Ordering::AcqRel);
        if let Some(mut inbox) = hand.lock_inbox() {
            inbox.pulse_samples[v] = Some(s);
        }
        hand.pending.store(true, Ordering::Release);
        if path_changed {
            st.signed[STR_PULSE + v].clear();
        }
    }
    // Twice a second: missing marks, and the size and hash of files found.
    if st.polls % 12 != 1 {
        return;
    }
    let mut bits = 0u32;
    for v in 0..PULSE_VOICES {
        let path = shared.string(STR_PULSE + v);
        bits |= sign(
            shared,
            st,
            STR_PULSE + v,
            &path,
            pad_word(v, PAD_SIZE),
            pad_word(v, PAD_HASH),
        ) << v;
    }
    for c in 0..CHANNELS {
        let path = shared.string(STR_SAMPLE + c);
        bits |= sign(
            shared,
            st,
            STR_SAMPLE + c,
            &path,
            chs_word(c, CHS_SIZE),
            chs_word(c, CHS_HASH),
        ) << (8 + c);
    }
    if let Some(sc) = shared.scope.get(scope::PAD_MISSING) {
        if sc.get() as u32 != bits {
            sc.set(bits as f32);
            shared.wake();
        }
    }
}

/// 1 when `path` is missing; when it is there and not signed yet, its size
/// and hash go into its words.
fn sign(shared: &Shared, st: &mut PadLoader, slot: usize, path: &str, ws: usize, wh: usize) -> u32 {
    if path.is_empty() {
        return 0;
    }
    let p = Path::new(path);
    if !p.exists() {
        return 1;
    }
    if st.signed.get(slot).is_some_and(|s| s == path) {
        return 0;
    }
    if let Some((size, hash)) = file_sig(p) {
        if shared.data_get(ws) != size || shared.data_get(wh) != hash {
            shared.data_set(ws, size);
            shared.data_set(wh, hash);
        }
    }
    if let Some(s) = st.signed.get_mut(slot) {
        *s = path.to_string();
    }
    0
}

/// A field recording: the loader makes the buffer (`secs` of the input,
/// from now) when the editor asks.
pub const FIELD_DEST: usize = 0xf1e1d;
pub const FIELD_SECS: [u32; 6] = [2, 4, 8, 15, 30, 60];

pub fn field_poll(shared: &Shared, hand: &crate::live::Handoff) {
    use crate::damb::scope;
    let secs = hand.kit.field_secs.swap(0, Ordering::AcqRel);
    if secs == 0 {
        return;
    }
    let busy = shared.scope[scope::RS_STATE].get();
    if busy != crate::live::RS_IDLE {
        shared.set_status("RESAMPLE IS BUSY: TRY AGAIN WHEN IT IS DONE");
        return;
    }
    let sr = shared.sample_rate.get().max(8000.0);
    let want = (secs.min(120) as f32 * sr) as usize;
    let buf = Box::new(crate::live::RecBuf {
        l: vec![0.0; want],
        r: vec![0.0; want],
        used: 0,
        want,
        rate: sr,
        dest: FIELD_DEST,
        src: Some(7),
        now: true,
    });
    if let Some(mut inbox) = hand.lock_inbox() {
        inbox.rec = Some(buf);
    }
    shared.scope[scope::RS_STATE].set(crate::live::RS_ARMED);
    hand.pending.store(true, Ordering::Release);
    shared.set_status(&format!("RECORDING THE INPUT FOR {secs} S"));
}

/// A finished field recording (from `live::resample_poll`): written to the
/// chops folder for CHOP TO PULSE.
pub fn field_done(shared: &Shared, hand: &crate::live::Handoff, rec: &crate::live::RecBuf) {
    use crate::damb::scope;
    shared.scope[scope::RS_STATE].set(crate::live::RS_IDLE);
    let Some(dir) = chops_dir() else {
        shared.set_status("NO FOLDER FOR THE RECORDING");
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let p = dir.join(format!("Field {}.wav", stamp()));
    let n = rec.used.min(rec.l.len());
    let bytes = niruaudio::wav::write(
        rec.rate as u32,
        32,
        true,
        &[rec.l[..n].to_vec(), rec.r[..n].to_vec()],
    );
    match std::fs::write(&p, bytes) {
        Ok(()) => {
            if let Ok(mut d) = hand.kit.field_done.lock() {
                *d = Some(p.to_string_lossy().to_string());
            }
            shared.set_status("FIELD RECORDING DONE: CHOP IT");
        }
        Err(e) => shared.set_status(&format!("COULD NOT SAVE THE RECORDING: {e}")),
    }
    shared.wake();
}

/// "20261212-101500" (local time is not known here: UTC).
pub fn stamp() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = s / 86400;
    let (h, m, sec) = ((s / 3600) % 24, (s / 60) % 60, s % 60);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if mo <= 2 { 1 } else { 0 };
    format!("{y:04}{mo:02}{d:02}-{h:02}{m:02}{sec:02}")
}

/// F1 help lines for the kit (five: the sheet's columns stay even).
pub fn help_lines(l: &mut Vec<String>) {
    l.push("#KIT (PULSE'S PADS, KIT PAGE)".into());
    l.push("F2 or double-click renames a pad; 1-8 pick, Space plays".into());
    l.push("Tab/arrows edit, R reverse, O round robin (kick_1, kick_2)".into());
    l.push("F folder as kit, K load kit, Shift+K save, C chop to PULSE".into());
    l.push("G find missing samples, Shift+G in a folder, Shift+C collect".into());
}
