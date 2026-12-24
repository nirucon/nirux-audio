//! LYRICS SYNC (1.5.2): the lyric lines and their words laid onto a vocal
//! take, with local speech recognition only.
//!
//! Nothing leaves the machine. The words are heard by NIRUDICTATE's
//! installed engine (whisper.cpp with its own models, Swedish included),
//! started as a program with a WAV file: `nirudictate transcribe FILE
//! --model ID`. That engine gives text without times, so the times come
//! from NIRUDAW's own measurement of the take:
//!
//! - the take is cut into phrases where the singing pauses
//!   (`audiotools::strip`, the same rule as BEST TAKE PER PHRASE), and
//!   each phrase is heard on its own, so a line starts where its phrase
//!   starts (to the 5 ms of the analysis);
//! - inside a phrase the words are placed on the syllable nuclei (level
//!   peaks of the voice), each word on the nucleus of its first syllable
//!   as counted from its vowels. That is close for sung words; a word
//!   can be dragged in the lane when it is not.
//!
//! When the lane already holds the lyrics, the user's own lines and
//! spelling are kept: their words are matched to the heard words (an
//! alignment that allows sung words that were heard wrong, missing or
//! extra), and each line takes the time of its first matched word.
//! Otherwise every phrase becomes a line with the words as heard.
use crate::audiotools as at;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long one phrase may take to be heard before it is given up.
const PHRASE_TIMEOUT: Duration = Duration::from_secs(120);
/// Silence shorter than this stays inside a phrase (ms).
pub const GAP_MS: f32 = 350.0;
/// The rate the recognizer is given.
const ASR_RATE: u32 = 16_000;

/// The recognizer program: `NIRUDAW_NIRUDICTATE` (a path, or `none`),
/// else `nirudictate` on PATH or in ~/.local/bin.
pub fn program() -> Option<PathBuf> {
    if let Ok(v) = std::env::var("NIRUDAW_NIRUDICTATE") {
        if v == "none" || v.is_empty() {
            return None;
        }
        let p = PathBuf::from(v);
        return p.is_file().then_some(p);
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            let p = d.join("nirudictate");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let p = PathBuf::from(std::env::var_os("HOME")?).join(".local/bin/nirudictate");
    p.is_file().then_some(p)
}

/// An installed speech model of NIRUDICTATE.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: String,
    pub language: String,
    pub label: String,
}

/// The installed models (`nirudictate models list --json`), best first
/// per language (larger models are listed later there, so later wins).
pub fn models(prog: &Path) -> Vec<Model> {
    let Ok(out) = Command::new(prog)
        .args(["models", "list", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    parse_models(&String::from_utf8_lossy(&out.stdout))
}

/// The installed models of a `models list --json` answer, the biggest
/// of each language first.
pub fn parse_models(json: &str) -> Vec<Model> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let mut out: Vec<(Model, u64)> = Vec::new();
    for m in v.as_array().into_iter().flatten() {
        if m.get("installed").and_then(|x| x.as_bool()) != Some(true) {
            continue;
        }
        let s = |k: &str| m.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let bytes = m.get("bytes").and_then(|x| x.as_u64()).unwrap_or(0);
        out.push((
            Model {
                id: s("id"),
                language: s("language"),
                label: s("label"),
            },
            bytes,
        ));
    }
    out.sort_by(|a, b| a.0.language.cmp(&b.0.language).then(b.1.cmp(&a.1)));
    out.into_iter().map(|x| x.0).collect()
}

/// The model for `language` ("sv", "en"): the biggest installed one.
pub fn model_for<'a>(models: &'a [Model], language: &str) -> Option<&'a Model> {
    models.iter().find(|m| m.language == language)
}

/// The language the lane's words look like: Swedish when they have å,
/// ä or ö or common Swedish words, else English; None with no words.
pub fn guess_language(text: &str) -> Option<&'static str> {
    let words = words_of(text);
    if words.is_empty() {
        return None;
    }
    const SV: [&str; 14] = [
        "och", "jag", "det", "att", "är", "du", "inte", "som", "en", "på", "med", "har", "mig",
        "vi",
    ];
    let sv = words
        .iter()
        .filter(|w| {
            let n = norm(w);
            n.contains(['å', 'ä', 'ö']) || SV.contains(&n.as_str())
        })
        .count();
    Some(if sv * 6 >= words.len() { "sv" } else { "en" })
}

/// Hear one phrase: the text the recognizer gives.
pub fn transcribe(prog: &Path, wav: &Path, model: &str) -> Result<String, String> {
    let mut child = Command::new(prog)
        .arg("transcribe")
        .arg(wav)
        .args(["--model", model])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("nirudictate: {e}"))?;
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() > PHRASE_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("nirudictate took too long".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("nirudictate: {e}")),
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("nirudictate: {e}"))?;
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr);
        let line = e.lines().find(|l| !l.trim().is_empty()).unwrap_or("failed");
        return Err(format!("nirudictate: {}", line.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// A phrase's sound as the recognizer wants it: mono 16 kHz 16-bit with
/// a quarter second of silence on each side.
pub fn write_phrase(path: &Path, mono: &[f32], rate: u32) -> Result<(), String> {
    let rate = rate.max(1);
    let n = ((mono.len() as u64 * ASR_RATE as u64) / rate as u64) as usize;
    let pad = (ASR_RATE / 4) as usize;
    let ratio = rate as f64 / ASR_RATE as f64;
    // A box average over the step keeps what folds down out (enough for
    // speech; the recognizer itself filters).
    let half = (ratio / 2.0).floor().max(0.0) as isize;
    let mut s16: Vec<i16> = Vec::with_capacity(n + 2 * pad);
    s16.resize(pad, 0);
    for i in 0..n {
        let c = (i as f64 * ratio) as isize;
        let (mut acc, mut k) = (0.0f32, 0);
        for j in (c - half)..=(c + half) {
            if j >= 0 && (j as usize) < mono.len() {
                acc += mono[j as usize];
                k += 1;
            }
        }
        let v = if k > 0 { acc / k as f32 } else { 0.0 };
        s16.push((v.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    s16.resize(s16.len() + pad, 0);
    let data = (s16.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&ASR_RATE.to_le_bytes());
    b.extend_from_slice(&(ASR_RATE * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in s16 {
        b.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, b).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether the desktop speaks Swedish (LANG / LC_ALL / LANGUAGE).
pub fn system_swedish() -> bool {
    ["LC_ALL", "LANGUAGE", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .is_some_and(|v| v.starts_with("sv"))
}

/// The words of a text (punctuation that stands alone dropped, and what
/// a speech model writes in brackets, like "[MUSIC]" or "(musik)").
pub fn words_of(text: &str) -> Vec<String> {
    let mut clean = String::with_capacity(text.len());
    let (mut depth, mut star) = (0i32, false);
    for ch in text.chars() {
        match ch {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth = (depth - 1).max(0),
            '*' => star = !star,
            _ if depth == 0 && !star => clean.push(ch),
            _ => {}
        }
    }
    // "5.8.7.8" or "one,two": punctuation inside a token splits it.
    let mut out = Vec::new();
    for tok in clean.split_whitespace() {
        let cs: Vec<char> = tok.chars().collect();
        let mut cur = String::new();
        for (i, c) in cs.iter().enumerate() {
            cur.push(*c);
            let inner = ".,;:!?/".contains(*c)
                && i > 0
                && cs[i - 1].is_alphanumeric()
                && cs.get(i + 1).is_some_and(|n| n.is_alphanumeric());
            if inner {
                out.push(std::mem::take(&mut cur));
            }
        }
        out.push(cur);
    }
    out.retain(|w| w.chars().any(|c| c.is_alphanumeric()));
    out
}

/// What a number the recognizer wrote in digits is sung as (0 to 20),
/// in English and Swedish.
pub fn number_words(w: &str) -> Option<(&'static str, &'static str)> {
    const EN: [&str; 21] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
    ];
    const SV: [&str; 21] = [
        "noll", "ett", "två", "tre", "fyra", "fem", "sex", "sju", "åtta", "nio", "tio", "elva",
        "tolv", "tretton", "fjorton", "femton", "sexton", "sjutton", "arton", "nitton", "tjugo",
    ];
    let n: usize = norm(w).parse().ok()?;
    (n <= 20).then(|| (EN[n], SV[n]))
}

/// How alike a typed word and a heard one are (both normalised), a
/// heard number also read as its English and Swedish words.
fn match_likeness(user: &str, heard: &str) -> f32 {
    let l = likeness(user, heard);
    match number_words(heard) {
        Some((en, sv)) => {
            let one = if heard == "1" {
                likeness(user, "en")
            } else {
                0.0
            };
            l.max(likeness(user, en)).max(likeness(user, sv)).max(one)
        }
        None => l,
    }
}

/// A word for matching: lower case letters and digits only.
pub fn norm(w: &str) -> String {
    w.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Syllables of a word, counted as groups of vowels (Swedish and English
/// vowels; at least one).
pub fn syllables(w: &str) -> usize {
    let mut n = 0;
    let mut prev = false;
    for c in norm(w).chars() {
        let v = matches!(
            c,
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'å' | 'ä' | 'ö' | 'é' | 'è' | 'à' | 'ü' | 'æ' | 'ø'
        );
        if v && !prev {
            n += 1;
        }
        prev = v;
    }
    n.max(1)
}

/// Syllables as sung in `language`: English drops a silent final e
/// ("one", "time", not "little"), Swedish sings every vowel group.
pub fn syllables_in(w: &str, language: &str) -> usize {
    if let Some((en, sv)) = number_words(w) {
        return syllables_in(if language == "en" { en } else { sv }, language);
    }
    let n = syllables(w);
    let s: Vec<char> = norm(w).chars().collect();
    let vowel = |c: char| "aeiouyåäö".contains(c);
    if language == "en"
        && n > 1
        && s.len() >= 3
        && s[s.len() - 1] == 'e'
        && !vowel(s[s.len() - 2])
        && s[s.len() - 2] != 'l'
    {
        n - 1
    } else {
        n
    }
}

/// The phrases of a take (frames of the analysed range): the singing
/// between pauses of at least `gap_ms`.
pub fn phrases(f: &at::Feat, gap_ms: f32) -> Vec<(u64, u64)> {
    if f.is_empty() {
        return Vec::new();
    }
    let s = at::Strip {
        threshold_db: (f.top() - 30.0).max(f.floor() + 6.0),
        min_ms: gap_ms,
        pre_ms: 20.0,
        post_ms: 60.0,
    };
    at::strip(f, &s)
        .into_iter()
        .filter(|(a, b)| (b - a) as f64 >= 0.2 * f.rate as f64)
        .collect()
}

/// Where the syllables start in `a..b` (frames): the rise before each
/// level peak of the voice (peaks at least 70 ms apart and 3 dB above
/// the dip before them, within 20 dB of the phrase's loudest).
pub fn nuclei(f: &at::Feat, a: u64, b: u64) -> Vec<u64> {
    let (ka, kb) = (f.at(a), f.at(b).min(f.len()));
    if kb <= ka + 2 {
        return Vec::new();
    }
    // 15 ms smoothing of the level.
    let lv: Vec<f32> = (ka..kb)
        .map(|k| {
            let lo = k.saturating_sub(1).max(ka);
            let hi = (k + 2).min(kb);
            f.rms[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
        })
        .collect();
    let top = lv.iter().copied().fold(-180.0f32, f32::max);
    let floor = top - 20.0;
    let min_gap = (0.070 / at::HOP_S) as usize;
    let mut peaks: Vec<usize> = Vec::new();
    let mut dip = f32::MAX;
    let mut dip_at = 0usize;
    for k in 1..lv.len().saturating_sub(1) {
        if lv[k] < dip {
            dip = lv[k];
            dip_at = k;
        }
        let is_peak = lv[k] >= lv[k - 1] && lv[k] > lv[k + 1] && lv[k] > floor;
        if !is_peak || lv[k] - dip < 3.0 {
            continue;
        }
        if let Some(&last) = peaks.last() {
            if k - last < min_gap {
                if lv[k] > lv[last] {
                    *peaks.last_mut().unwrap() = k;
                }
                continue;
            }
        }
        peaks.push(k);
        dip = lv[k];
        dip_at = k;
    }
    let _ = dip_at;
    // The start of each syllable: back from its peak to 6 dB under it or
    // to the lowest point since the peak before.
    let mut out = Vec::with_capacity(peaks.len());
    let mut prev = 0usize;
    for &p in &peaks {
        let mut s = p;
        let mut low = p;
        while s > prev && lv[s - 1] < lv[s] + 0.5 {
            s -= 1;
            if lv[s] < lv[low] {
                low = s;
            }
            if lv[p] - lv[s] >= 6.0 {
                break;
            }
        }
        let k = if lv[p] - lv[s] >= 6.0 { s } else { low };
        out.push(f.sample(ka + k));
        prev = p;
    }
    out
}

/// The start of each word of a phrase `a..b` (frames): each word on the
/// syllable nucleus of its first syllable (the syllables counted from
/// the vowels and laid over the nuclei found), never closer than 40 ms.
pub fn word_starts(f: &at::Feat, a: u64, b: u64, words: &[String], language: &str) -> Vec<u64> {
    if words.is_empty() {
        return Vec::new();
    }
    let syl: Vec<usize> = words.iter().map(|w| syllables_in(w, language)).collect();
    let total: usize = syl.iter().sum();
    let nu = nuclei(f, a, b);
    let mut out = Vec::with_capacity(words.len());
    let mut cum = 0usize;
    for s in &syl {
        let t = if nu.is_empty() {
            a + ((b - a) as f64 * cum as f64 / total as f64) as u64
        } else {
            let j =
                ((cum as f64 * nu.len() as f64 / total as f64).round() as usize).min(nu.len() - 1);
            nu[j]
        };
        out.push(t);
        cum += s;
    }
    if let Some(f0) = out.first_mut() {
        *f0 = (*f0).min(nu.first().copied().unwrap_or(a)).max(a);
    }
    let gap = (0.040 * f.rate as f64) as u64;
    for i in 1..out.len() {
        if out[i] < out[i - 1] + gap {
            out[i] = out[i - 1] + gap;
        }
    }
    for t in out.iter_mut() {
        *t = (*t).min(b.saturating_sub(1));
    }
    out
}

/// How alike two words are, 0..1 (1 - edit distance over the longer).
pub fn likeness(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let n = a.len().max(b.len());
    if n == 0 {
        return 1.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (row[j] + 1)
                .min(row[j - 1] + 1)
                .min(prev + usize::from(a[i - 1] != b[j - 1]));
            prev = cur;
        }
    }
    1.0 - row[b.len()] as f32 / n as f32
}

/// The user's words matched to the heard words (in order; a sung word
/// heard wrong, a missing or an extra word are allowed). For each of the
/// user's words: the index of the heard word it is, if any.
pub fn align(user: &[String], heard: &[String]) -> Vec<Option<usize>> {
    const GAP: f32 = 0.7;
    let (n, m) = (user.len(), heard.len());
    let u: Vec<String> = user.iter().map(|w| norm(w)).collect();
    let h: Vec<String> = heard.iter().map(|w| norm(w)).collect();
    let mut cost = vec![vec![0f32; m + 1]; n + 1];
    let mut back = vec![vec![0u8; m + 1]; n + 1];
    for i in 1..=n {
        cost[i][0] = i as f32 * GAP;
        back[i][0] = 1;
    }
    for j in 1..=m {
        cost[0][j] = j as f32 * GAP;
        back[0][j] = 2;
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = cost[i - 1][j - 1] + (1.0 - match_likeness(&u[i - 1], &h[j - 1])) * 1.2;
            let up = cost[i - 1][j] + GAP;
            let left = cost[i][j - 1] + GAP;
            let (c, k) = if sub <= up && sub <= left {
                (sub, 0)
            } else if up <= left {
                (up, 1)
            } else {
                (left, 2)
            };
            cost[i][j] = c;
            back[i][j] = k;
        }
    }
    let mut out = vec![None; n];
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        match back[i][j] {
            0 if i > 0 && j > 0 => {
                if match_likeness(&u[i - 1], &h[j - 1]) >= 0.5 {
                    out[i - 1] = Some(j - 1);
                }
                i -= 1;
                j -= 1;
            }
            1 if i > 0 => i -= 1,
            _ => j -= 1,
        }
    }
    out
}

/// A synced line (frames of the analysed range).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: u64,
    pub text: String,
    /// Where each word starts (frames of the range, the first at `at`).
    pub words: Vec<u64>,
}

/// What was heard: per phrase its span and its words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub phrases: Vec<(u64, u64)>,
    pub words: Vec<Vec<String>>,
    /// The start of every heard word (frames of the range), per phrase.
    pub starts: Vec<Vec<u64>>,
}

impl Heard {
    /// Every heard word with its start, in order.
    pub fn flat(&self) -> Vec<(String, u64)> {
        self.words
            .iter()
            .zip(&self.starts)
            .flat_map(|(w, s)| w.iter().cloned().zip(s.iter().copied()))
            .collect()
    }
}

/// The lines of a take with nothing in the lane: one per phrase, the
/// words as heard.
pub fn lines_heard(h: &Heard) -> Vec<Line> {
    h.phrases
        .iter()
        .zip(h.words.iter().zip(&h.starts))
        .filter(|(_, (w, _))| !w.is_empty())
        .map(|(_, (w, s))| Line {
            at: s[0],
            text: w.join(" "),
            words: s.clone(),
        })
        .collect()
}

/// The user's lines laid on what was heard: each word gets the time of
/// the heard word it matched; words between matches are spread by their
/// syllables between the matched words around them. A line with no
/// match at all falls between its neighbours. The texts stay as typed.
pub fn lines_user(user: &[String], h: &Heard, span: (u64, u64)) -> Vec<Line> {
    let mut words: Vec<String> = Vec::new();
    let mut line_of: Vec<usize> = Vec::new();
    for (i, l) in user.iter().enumerate() {
        for w in words_of(l) {
            words.push(w);
            line_of.push(i);
        }
    }
    if words.is_empty() {
        return Vec::new();
    }
    let heard = h.flat();
    let hw: Vec<String> = heard.iter().map(|x| x.0.clone()).collect();
    let m = align(&words, &hw);
    let mut t: Vec<Option<u64>> = m.iter().map(|x| x.map(|j| heard[j].1)).collect();
    // A phrase start is a strong clue: a line whose first word matched
    // nothing starts at the phrase start nearest to where the words
    // around it would put it (between the matched words around it, and
    // not one another line already starts at).
    let mut guess = t.clone();
    fill(&mut guess, &words, span, &[], &line_of);
    let mut taken: Vec<u64> = (0..words.len())
        .filter(|k| (*k == 0 || line_of[*k] != line_of[*k - 1]) && t[*k].is_some())
        .filter_map(|k| t[k])
        .collect();
    for k in 0..words.len() {
        let first = k == 0 || line_of[k] != line_of[k - 1];
        if !first || t[k].is_some() {
            continue;
        }
        let lo = (0..k).rev().find_map(|j| t[j]).unwrap_or(span.0);
        let hi = (k + 1..words.len()).find_map(|j| t[j]).unwrap_or(span.1);
        let g = guess[k].unwrap_or(lo);
        let near = h
            .phrases
            .iter()
            .map(|p| p.0)
            .filter(|p| *p >= lo && *p < hi && !taken.contains(p))
            .min_by_key(|p| p.abs_diff(g));
        if let Some(p) = near {
            t[k] = Some(p);
            taken.push(p);
        }
    }
    fill(&mut t, &words, span, &h.phrases, &line_of);
    let mut out: Vec<Line> = Vec::new();
    for (i, text) in user.iter().enumerate() {
        let ws: Vec<u64> = (0..words.len())
            .filter(|k| line_of[*k] == i)
            .map(|k| t[k].unwrap_or(span.0))
            .collect();
        if ws.is_empty() {
            continue;
        }
        out.push(Line {
            at: ws[0],
            text: text.trim().to_string(),
            words: ws,
        });
    }
    out
}

/// Times for the words that matched nothing: spread by syllables between
/// the matched words around them (or the span's ends). Missed words at
/// the end of a line stay in the phrase of the word before them.
fn fill(
    t: &mut [Option<u64>],
    words: &[String],
    span: (u64, u64),
    phrases: &[(u64, u64)],
    line_of: &[usize],
) {
    let n = t.len();
    let mut i = 0;
    while i < n {
        if t[i].is_some() {
            i += 1;
            continue;
        }
        let j = (i..n).find(|k| t[*k].is_some()).unwrap_or(n);
        let lo = if i == 0 { span.0 } else { t[i - 1].unwrap() };
        let mut hi = if j == n { span.1 } else { t[j].unwrap() };
        if i > 0 && (i..j).all(|k| line_of[k] == line_of[i - 1]) {
            if let Some(p) = phrases.iter().find(|p| lo >= p.0 && lo < p.1) {
                hi = hi.min(p.1);
            }
        }
        let weights: Vec<usize> = (i..j).map(|k| syllables(&words[k])).collect();
        // The matched word before takes its own syllables' share first.
        let before = if i == 0 { 0 } else { syllables(&words[i - 1]) };
        let total = before + weights.iter().sum::<usize>();
        let mut cum = before;
        for (k, w) in (i..j).zip(&weights) {
            let frac = if i == 0 && cum == 0 {
                0.0
            } else {
                cum as f64 / total.max(1) as f64
            };
            t[k] = Some(lo + ((hi.saturating_sub(lo)) as f64 * frac) as u64);
            cum += w;
        }
        i = j;
    }
}

/// The lane after a sync: the lyric lines `replace` (by id) give way to
/// the synced ones, which keep those ids in order (the words as offsets
/// in beats from their line); chords and every other line stay.
pub fn lane_after(
    old: &[crate::model::LyricItem],
    replace: &[u32],
    lines: &[Line],
    beat_of: impl Fn(u64) -> f64,
) -> Vec<crate::model::LyricItem> {
    use crate::model::{LyricItem, LyricKind};
    let mut ids: Vec<u32> = replace.to_vec();
    ids.reverse();
    let mut out: Vec<LyricItem> = old
        .iter()
        .filter(|l| !replace.contains(&l.id))
        .cloned()
        .collect();
    for l in lines {
        let b0 = beat_of(l.at);
        out.push(LyricItem {
            id: ids.pop().unwrap_or(0),
            beat: b0,
            kind: LyricKind::Lyric,
            text: l.text.clone(),
            words: l
                .words
                .iter()
                .map(|w| (beat_of(*w) - b0).max(0.0))
                .collect(),
        });
    }
    out.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    out
}

/// The lane's lyric lines a sync of the take at `beats` works with: the
/// lines inside its span, or (none there) every line that has no word
/// times yet. Ids and texts, in order.
pub fn lane_lines(lyrics: &[crate::model::LyricItem], beats: (f64, f64)) -> Vec<(u32, String)> {
    use crate::model::LyricKind;
    let lyr = || lyrics.iter().filter(|l| l.kind == LyricKind::Lyric);
    let inside: Vec<(u32, String)> = lyr()
        .filter(|l| l.beat >= beats.0 - 1e-9 && l.beat < beats.1 - 1e-9)
        .map(|l| (l.id, l.text.clone()))
        .collect();
    if !inside.is_empty() {
        return inside;
    }
    lyr()
        .filter(|l| l.words.is_empty())
        .map(|l| (l.id, l.text.clone()))
        .collect()
}

// ------------------------------------------------- comp per lyric line

/// How far before a line's first word its comp section starts (s): the
/// breath before it, so the swap is in the pause, not in the word.
pub const LINE_PRE_S: f64 = 0.08;

/// A lyric line over a clip, for comping per line: its number in the
/// lane (1..), id, text and the span it has on the clip (comp units, so
/// frames of the clip).
#[derive(Clone, Debug, PartialEq)]
pub struct LineSpan {
    pub number: usize,
    pub id: u32,
    pub text: String,
    pub a: f64,
    pub b: f64,
}

/// The lane's lyric lines over audio clip `c`: each runs from just
/// before its start to just before the next line (or the clip's end).
pub fn line_spans(
    lyrics: &[crate::model::LyricItem],
    c: &crate::model::Clip,
    tm: &crate::tempo::TempoMap,
) -> Vec<LineSpan> {
    use crate::model::{ClipData, LyricKind};
    let ClipData::Audio { frames, .. } = &c.data else {
        return Vec::new();
    };
    let len = *frames as f64;
    let s0 = tm.beat_to_sample(c.start);
    let pre = LINE_PRE_S * tm.rate;
    let lines: Vec<&crate::model::LyricItem> = lyrics
        .iter()
        .filter(|l| l.kind == LyricKind::Lyric)
        .collect();
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let a = tm.beat_to_sample(l.beat) - s0 - pre;
        let b = lines
            .get(i + 1)
            .map(|n| tm.beat_to_sample(n.beat) - s0 - pre)
            .unwrap_or(len);
        let (a, b) = (a.max(0.0).round(), b.min(len).round());
        if b - a < 1.0 {
            continue;
        }
        out.push(LineSpan {
            number: i + 1,
            id: l.id,
            text: l.text.clone(),
            a,
            b,
        });
    }
    out
}

/// The take that plays all of `a..b` of a clip's comp, if one does.
pub fn take_of_span(c: &crate::model::Clip, a: f64, b: f64) -> Option<usize> {
    let mut takes = crate::comp::sections(c)
        .into_iter()
        .filter(|(x, y, _)| *y > a + 0.5 && *x < b - 0.5)
        .map(|s| s.2);
    let first = takes.next()?;
    takes.all(|t| t == first).then_some(first)
}

/// Line `a..b` (comp units) of clip `c` from take `take`: the comp
/// swiped over the line, with its crossfades (one SetClip, one undo).
pub fn comp_line(
    c: &crate::model::Clip,
    a: f64,
    b: f64,
    take: usize,
) -> Option<crate::model::Clip> {
    let mut n = c.clone();
    crate::comp::swipe(&mut n, a, b, take);
    (n != *c).then_some(n)
}

// ----------------------------------------------------------- the worker

/// Hear a take (its channels at `rate`): the analysis, the phrases, each
/// phrase heard by the recognizer `exe` with model `model` and its words
/// placed on the syllables. `progress` gets 0..1.
pub fn hear(
    chans: &[Vec<f32>],
    rate: u32,
    exe: &Path,
    model: &str,
    progress: &mut dyn FnMut(f32),
) -> Result<(at::Feat, Heard), String> {
    let k = chans.len().max(1) as f32;
    let n = chans.first().map(|c| c.len()).unwrap_or(0);
    let mono: Vec<f32> = (0..n)
        .map(|j| chans.iter().map(|c| c[j]).sum::<f32>() / k)
        .collect();
    let feat = at::analyze(chans, rate, &mut |f| progress(f * 0.1));
    let phrases = phrases(&feat, GAP_MS);
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let tmp = std::env::temp_dir().join(format!(
        "nirudaw-lyrics-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut heard = Heard::default();
    let count = phrases.len().max(1);
    let res = (|| {
        for (i, (pa, pb)) in phrases.iter().enumerate() {
            let wav = tmp.join(format!("phrase-{i}.wav"));
            let (x0, x1) = (*pa as usize, (*pb as usize).min(mono.len()));
            write_phrase(&wav, &mono[x0.min(x1)..x1], rate)?;
            let text = transcribe(exe, &wav, model);
            let _ = std::fs::remove_file(&wav);
            let words = words_of(&text?);
            let lang = model.split('-').next().unwrap_or("");
            let starts = word_starts(&feat, *pa, *pb, &words, lang);
            heard.phrases.push((*pa, *pb));
            heard.words.push(words);
            heard.starts.push(starts);
            progress(0.1 + 0.9 * (i + 1) as f32 / count as f32);
        }
        Ok::<(), String>(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    res?;
    Ok((feat, heard))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Tests that set NIRUDAW_NIRUDICTATE hold this.
    pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    use crate::model::{AudioTake, Clip, ClipData, LyricItem, LyricKind};

    fn heard_fixture() -> (Vec<String>, Heard) {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/lyrics-heard.json")).unwrap();
        let user = v["user"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap().to_string())
            .collect();
        let mut h = Heard::default();
        for p in v["phrases"].as_array().unwrap() {
            h.phrases
                .push((p["a"].as_u64().unwrap(), p["b"].as_u64().unwrap()));
            let ws = p["words"].as_array().unwrap();
            h.words.push(
                ws.iter()
                    .map(|w| w[0].as_str().unwrap().to_string())
                    .collect(),
            );
            h.starts
                .push(ws.iter().map(|w| w[1].as_u64().unwrap()).collect());
        }
        (user, h)
    }

    #[test]
    fn words_syllables_and_language() {
        assert_eq!(
            words_of("[MUSIC] Jag gick, ner (musik) - *skratt* till"),
            vec!["Jag", "gick,", "ner", "till"]
        );
        assert_eq!(norm("Sjön!"), "sjön");
        assert_eq!(
            words_of("5.8.7.8 one,two. Hej!"),
            vec!["5.", "8.", "7.", "8", "one,", "two.", "Hej!"]
        );
        assert_eq!(number_words("7."), Some(("seven", "sju")));
        assert!(match_likeness("seven", "7") > 0.99 && match_likeness("sju", "7") > 0.99);
        assert_eq!(syllables_in("7", "en"), 2);
        assert_eq!(syllables("speglar"), 2);
        assert_eq!(syllables("kväll"), 1);
        assert_eq!(syllables("tyst"), 1);
        assert_eq!(syllables("beautiful"), 3);
        assert_eq!(syllables("hmm"), 1);
        assert_eq!(syllables_in("one", "en"), 1);
        assert_eq!(syllables_in("little", "en"), 2);
        assert_eq!(syllables_in("inte", "sv"), 2);
        assert_eq!(guess_language("Där vinden sover tyst"), Some("sv"));
        assert_eq!(guess_language("och jag vill"), Some("sv"));
        assert_eq!(guess_language("I walk the line tonight"), Some("en"));
        assert_eq!(guess_language(""), None);
    }

    #[test]
    fn word_times_follow_a_text_edit() {
        use crate::ui::lyrics_lane::words_after_edit;
        let w = vec![0.0, 0.5, 1.5];
        // Same count of words: kept (a spelling fix).
        assert_eq!(words_after_edit(&w, "a b c", "A B C!"), w);
        // One more word: spread over the span the line had.
        let n = words_after_edit(&w, "a b c", "a b c d");
        assert_eq!(n.len(), 4);
        assert!(n.windows(2).all(|p| p[0] < p[1]) && n[0] == 0.0);
        // One word, or never synced: no word times.
        assert!(words_after_edit(&w, "a b c", "a").is_empty());
        assert!(words_after_edit(&[], "a b", "a b c").is_empty());
    }

    #[test]
    fn the_installed_models_are_read_biggest_first() {
        let json = r#"[{"id":"sv-tiny","installed":false,"language":"sv","label":"T","bytes":4},
            {"id":"sv-small","installed":true,"language":"sv","label":"KB-Whisper Small","bytes":400},
            {"id":"sv-medium","installed":true,"language":"sv","label":"KB-Whisper Medium","bytes":900},
            {"id":"en-small","installed":true,"language":"en","label":"Whisper Small","bytes":300}]"#;
        let m = parse_models(json);
        assert_eq!(m.len(), 3);
        assert_eq!(model_for(&m, "sv").unwrap().id, "sv-medium");
        assert_eq!(model_for(&m, "en").unwrap().id, "en-small");
        assert!(model_for(&m, "de").is_none());
        assert!(parse_models("not json").is_empty());
    }

    #[test]
    fn alignment_tolerates_wrong_missing_and_extra_words() {
        let w = |s: &str| words_of(s);
        let m = align(&w("Jag gick ner till sjön"), &w("jag gick ned till sjön"));
        assert_eq!(m, vec![Some(0), Some(1), Some(2), Some(3), Some(4)]);
        // A missing word gets no match, an extra one is skipped.
        let m = align(
            &w("där vinden sover tyst och"),
            &w("där vinden sover och ha"),
        );
        assert_eq!(m, vec![Some(0), Some(1), Some(2), None, Some(3)]);
        // Nothing alike: nothing matched.
        let m = align(&w("alpha beta"), &w("zzz qqq"));
        assert_eq!(m, vec![None, None]);
        assert!(likeness("manen", "månen") >= 0.5);
    }

    #[test]
    fn the_lanes_lines_land_on_the_heard_words_with_the_users_spelling() {
        let (user, h) = heard_fixture();
        let lines = lines_user(&user, &h, (0, 500_000));
        assert_eq!(lines.len(), 3);
        // The texts stay as typed.
        assert_eq!(lines[0].text, "Jag gick ner till sjön i kväll");
        assert_eq!(lines[2].text, "Och månen speglar allt jag vill");
        // Each line starts at its phrase's first word.
        assert_eq!(lines[0].at, 24960);
        assert_eq!(lines[1].at, 216480);
        assert_eq!(lines[2].at, 360960);
        // "ner" takes the time of "ned", "månen" of "manen".
        assert_eq!(lines[0].words[2], 57600);
        assert_eq!(lines[2].words[1], 379200);
        // The missed "tyst" sits after "sover" and before the next line.
        let tyst = lines[1].words[3];
        assert!(tyst > 266400 && tyst < 312000, "{tyst}");
        // Words in order, one time per word.
        for l in &lines {
            assert_eq!(l.words.len(), words_of(&l.text).len());
            assert!(l.words.windows(2).all(|p| p[0] <= p[1]));
        }
    }

    #[test]
    fn a_line_heard_all_wrong_starts_at_its_phrase() {
        let h = Heard {
            phrases: vec![(1000, 9000), (20000, 30000), (40000, 50000)],
            words: vec![
                vec!["hello".into(), "there".into()],
                vec!["xyz".into(), "qqq".into()],
                vec!["good".into(), "night".into()],
            ],
            starts: vec![vec![1000, 5000], vec![20000, 25000], vec![40000, 45000]],
        };
        let user: Vec<String> = ["hello there", "silver moon", "good night"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let l = lines_user(&user, &h, (0, 60000));
        assert_eq!(l[1].at, 20000);
        assert!(l[1].words[1] > 20000 && l[1].words[1] < 40000);
    }

    #[test]
    fn an_empty_lane_gets_the_lines_as_heard() {
        let (_, h) = heard_fixture();
        let lines = lines_heard(&h);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].text, "där vinden sover");
        assert_eq!(lines[1].words, vec![216480, 233280, 266400]);
    }

    fn item(id: u32, beat: f64, kind: LyricKind, text: &str) -> LyricItem {
        LyricItem {
            id,
            beat,
            kind,
            text: text.into(),
            words: Vec::new(),
        }
    }

    #[test]
    fn the_lane_after_a_sync_keeps_chords_ids_and_other_lines() {
        let old = vec![
            item(1, 0.0, LyricKind::Chord, "Am"),
            item(2, 1.0, LyricKind::Lyric, "one two"),
            item(3, 9.0, LyricKind::Lyric, "three"),
            item(4, 40.0, LyricKind::Lyric, "far away"),
        ];
        assert_eq!(
            lane_lines(&old, (0.0, 20.0)),
            vec![(2, "one two".to_string()), (3, "three".to_string())]
        );
        // Nothing in the span: the unsynced lines anywhere.
        assert_eq!(lane_lines(&old, (100.0, 120.0)).len(), 3);
        let lines = vec![
            Line {
                at: 48000,
                text: "one two".into(),
                words: vec![48000, 72000],
            },
            Line {
                at: 192000,
                text: "three".into(),
                words: vec![192000],
            },
        ];
        // 48 kHz at 120 bpm: 24000 frames a beat.
        let new = lane_after(&old, &[2, 3], &lines, |f| f as f64 / 24000.0);
        assert_eq!(new.len(), 4);
        assert_eq!(new[0].text, "Am");
        assert_eq!((new[1].id, new[1].beat), (2, 2.0));
        assert_eq!(new[1].words, vec![0.0, 1.0]);
        assert_eq!((new[2].id, new[2].beat), (3, 8.0));
        assert_eq!(new[3].id, 4);
        assert!(new[3].words.is_empty());
    }

    #[test]
    fn old_projects_have_no_word_times_and_save_the_same() {
        let json = r#"{"id":7,"beat":4.0,"text":"hello"}"#;
        let l: LyricItem = serde_json::from_str(json).unwrap();
        assert!(l.words.is_empty());
        let out = serde_json::to_string(&l).unwrap();
        assert!(!out.contains("words"), "{out}");
        let mut s = l.clone();
        s.words = vec![0.0, 0.5];
        let back: LyricItem = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    /// A sung-like take: `syl` syllables per phrase, each a voiced buzz
    /// (200 Hz with harmonics) of 180 ms with a 50 ms dip between them,
    /// phrases 700 ms apart. The true syllable starts too.
    pub(crate) fn sung(syl: &[usize], rate: u32) -> (Vec<f32>, Vec<Vec<u64>>) {
        let r = rate as f64;
        let mut v = vec![0f32; (0.3 * r) as usize];
        let mut starts = Vec::new();
        for &n in syl {
            let mut ph = Vec::new();
            for k in 0..n {
                ph.push(v.len() as u64);
                let len = (0.18 * r) as usize;
                for i in 0..len {
                    let t = i as f64 / r;
                    let env = (i as f64 / (0.015 * r)).min(1.0)
                        * ((len - i) as f64 / (0.03 * r)).min(1.0);
                    let x: f64 = (1..6)
                        .map(|h| {
                            (2.0 * std::f64::consts::PI * 200.0 * h as f64 * t).sin() / h as f64
                        })
                        .sum();
                    v.push((0.3 * env * x * (1.0 - 0.1 * k as f64)) as f32);
                }
                v.extend(std::iter::repeat_n(0.003, (0.05 * r) as usize));
            }
            starts.push(ph);
            v.extend(std::iter::repeat_n(0.0, (0.7 * r) as usize));
        }
        (v, starts)
    }

    #[test]
    fn phrases_and_syllables_are_found_in_a_sung_take() {
        let rate = 48000;
        let (v, truth) = sung(&[4, 3, 5], rate);
        let f = at::analyze(&[v], rate, &mut |_| {});
        let ph = phrases(&f, GAP_MS);
        assert_eq!(ph.len(), 3, "{ph:?}");
        for (k, (a, b)) in ph.iter().enumerate() {
            let nu = nuclei(&f, *a, *b);
            assert_eq!(
                nu.len(),
                truth[k].len(),
                "phrase {k}: {nu:?} vs {:?}",
                truth[k]
            );
            for (x, t) in nu.iter().zip(&truth[k]) {
                let ms = (*x as f64 - *t as f64).abs() / rate as f64 * 1000.0;
                assert!(ms < 30.0, "phrase {k}: {x} vs {t} ({ms:.0} ms)");
            }
            // Words of one syllable each land on the syllables; a two
            // syllable word takes two.
            let words: Vec<String> = match truth[k].len() {
                4 => vec!["one".into(), "two".into(), "three".into(), "four".into()],
                3 => vec!["sover".into(), "tyst".into()],
                _ => vec!["speglar".into(), "allt".into(), "jag".into(), "vill".into()],
            };
            let lang = if truth[k].len() == 4 { "en" } else { "sv" };
            let ws = word_starts(&f, *a, *b, &words, lang);
            assert_eq!(ws.len(), words.len());
            let ms = |x: u64, t: u64| (x as f64 - t as f64).abs() / rate as f64 * 1000.0;
            match truth[k].len() {
                4 => {
                    for j in 0..4 {
                        assert!(ms(ws[j], truth[k][j]) < 30.0, "{ws:?}");
                    }
                }
                3 => assert!(ms(ws[1], truth[k][2]) < 30.0, "{ws:?}"),
                _ => assert!(ms(ws[1], truth[k][2]) < 30.0, "{ws:?}"),
            }
        }
    }

    #[test]
    fn the_phrase_file_is_16_khz_mono() {
        let dir = std::env::temp_dir().join(format!("nirudaw-lyr-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.wav");
        write_phrase(&p, &vec![0.5f32; 48000], 48000).unwrap();
        let b = std::fs::read(&p).unwrap();
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes([b[24], b[25], b[26], b[27]]), 16000);
        assert_eq!(u16::from_le_bytes([b[22], b[23]]), 1);
        // One second plus a quarter on each side.
        assert_eq!((b.len() - 44) / 2, 16000 + 8000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_recognizer_says_so() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // NIRUDAW_NIRUDICTATE=none is read only here: set and read in
        // one test so the others do not see it.
        std::env::set_var("NIRUDAW_NIRUDICTATE", "none");
        assert!(program().is_none());
        std::env::set_var("NIRUDAW_NIRUDICTATE", "/nonexistent/nirudictate");
        assert!(program().is_none());
        std::env::remove_var("NIRUDAW_NIRUDICTATE");
    }

    fn two_takes(frames: u64) -> Clip {
        Clip {
            id: 9,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 1,
            data: ClipData::Audio {
                frames,
                takes: (0..2)
                    .map(|k| AudioTake {
                        file: format!("media/t{k}.wav"),
                        src: 0,
                    })
                    .collect(),
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        }
    }

    #[test]
    fn line_three_from_take_one_is_one_undo_step() {
        use crate::model::{Project, Track, TrackKind};
        use crate::ops::{History, Op};
        let mut p = Project::new("t");
        p.sample_rate = 48000;
        let mut t = Track::new(1, "VOX", TrackKind::Audio);
        // 8 beats at 120 bpm (the default time).
        t.clips.push(std::sync::Arc::new(two_takes(8 * 24000)));
        p.tracks.push(std::sync::Arc::new(t));
        p.lyrics = vec![
            item(11, 0.5, LyricKind::Lyric, "first line"),
            item(12, 2.5, LyricKind::Lyric, "second line"),
            item(13, 4.5, LyricKind::Lyric, "third line"),
            item(14, 6.0, LyricKind::Chord, "G"),
            item(15, 6.5, LyricKind::Lyric, "fourth line"),
        ];
        let tm = crate::tempo::TempoMap::new(&p.time, p.sample_rate);
        assert!((tm.beat_to_sample(1.0) - 24000.0).abs() < 1e-6);
        let c = p.tracks[0].clips[0].clone();
        let spans = line_spans(&p.lyrics, &c, &tm);
        assert_eq!(spans.len(), 4);
        let pre = LINE_PRE_S * 48000.0;
        let l3 = &spans[2];
        assert_eq!((l3.number, l3.id), (3, 13));
        assert_eq!(l3.a, (4.5 * 24000.0 - pre).round());
        assert_eq!(l3.b, (6.5 * 24000.0 - pre).round());
        assert_eq!(spans[3].b, 8.0 * 24000.0);
        assert_eq!(take_of_span(&c, l3.a, l3.b), Some(1));
        let n = comp_line(&c, l3.a, l3.b, 0).unwrap();
        assert_eq!(take_of_span(&n, l3.a, l3.b), Some(0));
        assert_eq!(take_of_span(&n, spans[1].a, spans[1].b), Some(1));
        assert_eq!(take_of_span(&n, spans[3].a, spans[3].b), Some(1));
        // The same take again changes nothing.
        assert!(comp_line(&n, l3.a, l3.b, 0).is_none());
        let mut h = History::default();
        let before = p.clone();
        h.apply(&mut p, &Op::SetClip { clip: n.clone() }).unwrap();
        assert_eq!(*p.tracks[0].clips[0], n);
        h.undo(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    fn a_sync_is_one_undo_step() {
        use crate::model::Project;
        use crate::ops::{History, Op};
        let (user, h) = heard_fixture();
        let mut p = Project::new("t");
        p.lyrics = user
            .iter()
            .enumerate()
            .map(|(i, t)| item(0, i as f64 * 4.0, LyricKind::Lyric, t))
            .collect();
        let mut hist = History::default();
        let first = p.lyrics.clone();
        hist.apply(&mut p, &Op::SetLyrics { lyrics: first })
            .unwrap();
        let before = p.clone();
        let ids: Vec<u32> = lane_lines(&p.lyrics, (0.0, 20.0))
            .iter()
            .map(|x| x.0)
            .collect();
        let lines = lines_user(&user, &h, (0, 500_000));
        let lyrics = lane_after(&p.lyrics, &ids, &lines, |f| f as f64 / 24000.0);
        hist.apply(&mut p, &Op::SetLyrics { lyrics }).unwrap();
        assert_eq!(p.lyrics.len(), 3);
        assert!((p.lyrics[0].beat - 24960.0 / 24000.0).abs() < 1e-9);
        assert_eq!(p.lyrics[0].words.len(), 7);
        assert_eq!(p.lyrics[0].id, before.lyrics[0].id);
        hist.undo(&mut p);
        assert_eq!(p, before);
    }

    /// The real thing (run by hand: `cargo test --release lyricsync --
    /// --ignored --nocapture`): a take of NIRUDAW's own formant voice
    /// (no recording of anyone) heard by the installed NIRUDICTATE with
    /// its English model. Prints how many words were heard right and
    /// how far the line and word starts are from the truth.
    #[test]
    #[ignore]
    fn nirudictate_hears_a_synthetic_take() {
        use crate::engine::voice::{say, Word};
        let Some(exe) = program() else {
            eprintln!("nirudictate is not installed: skipped");
            return;
        };
        let models = models(&exe);
        let Some(model) = model_for(&models, "en") else {
            eprintln!("no English model: skipped");
            return;
        };
        let rate = 48000u32;
        let lines: [&[Word]; 4] = [
            &[Word::One, Word::Two, Word::Three, Word::Four],
            &[Word::Five, Word::Six, Word::Seven, Word::Eight],
            &[Word::Verse, Word::Chorus, Word::Bridge],
            &[Word::Intro, Word::Solo, Word::Outro, Word::End],
        ];
        let mut v = vec![0f32; rate as usize / 2];
        let mut truth: Vec<Vec<u64>> = Vec::new();
        for l in &lines {
            let mut t = Vec::new();
            for w in l.iter() {
                let s = say(*w, rate as f32);
                // Where the word's sound starts (the first sample above
                // -40 dB of its peak).
                let pk = s.iter().fold(0f32, |m, x| m.max(x.abs()));
                let on = s.iter().position(|x| x.abs() > pk * 0.01).unwrap_or(0);
                t.push((v.len() + on) as u64);
                v.extend(s.iter().map(|x| x * 0.5));
                v.extend(std::iter::repeat_n(0.0, (0.12 * rate as f64) as usize));
            }
            truth.push(t);
            v.extend(std::iter::repeat_n(0.0, (0.9 * rate as f64) as usize));
        }
        let total = v.len() as u64;
        let t0 = Instant::now();
        let (_, heard) = hear(&[v], rate, &exe, &model.id, &mut |_| {}).unwrap();
        let secs = t0.elapsed().as_secs_f64();
        let text: Vec<String> = lines
            .iter()
            .map(|l| {
                l.iter()
                    .map(|w| w.text().to_lowercase())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        let all: Vec<String> = text.iter().flat_map(|t| words_of(t)).collect();
        let hw: Vec<String> = heard.flat().into_iter().map(|x| x.0).collect();
        let m = align(&all, &hw);
        let right = m
            .iter()
            .zip(&all)
            .filter(|(j, w)| j.is_some_and(|j| match_likeness(&norm(w), &norm(&hw[j])) > 0.99))
            .count();
        let synced = lines_user(&text, &heard, (0, total));
        let ms = |a: u64, b: u64| (a as f64 - b as f64).abs() / rate as f64 * 1000.0;
        let line_err: Vec<f64> = synced
            .iter()
            .zip(&truth)
            .map(|(l, t)| ms(l.at, t[0]))
            .collect();
        let word_err: Vec<f64> = synced
            .iter()
            .zip(&truth)
            .flat_map(|(l, t)| {
                l.words
                    .iter()
                    .zip(t)
                    .map(|(a, b)| ms(*a, *b))
                    .collect::<Vec<_>>()
            })
            .collect();
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        let max = |v: &[f64]| v.iter().copied().fold(0.0, f64::max);
        eprintln!("model {} ({}), {:.1} s", model.id, model.label, secs);
        eprintln!("phrases {} (truth {})", heard.phrases.len(), lines.len());
        eprintln!("heard: {:?}", heard.words);
        eprintln!("words heard right {right}/{}", all.len());
        eprintln!(
            "line start error: mean {:.0} ms, max {:.0} ms",
            mean(&line_err),
            max(&line_err)
        );
        eprintln!(
            "word start error: mean {:.0} ms, max {:.0} ms",
            mean(&word_err),
            max(&word_err)
        );
        assert_eq!(heard.phrases.len(), lines.len());
        assert!(max(&line_err) < 150.0);
    }
}
