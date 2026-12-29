//! Sample sources: one file, a folder of round robins and velocity
//! layers, an SFZ, or one piece of an installed NIRUDRUMS kit. Loaded off
//! the audio thread into a `SampleSet` at the playing rate.
//!
//! The text that names a source (a slot's text slot, the CLI's `--slot
//! NAME=SOURCE`):
//! - `/path/kick.wav` (WAV, AIFF, FLAC, Ogg or MP3): one sample;
//! - `/path/folder`: every audio file in it. Files within 4 dB of each
//!   other are round robins of one velocity layer; louder groups are
//!   higher layers, the velocity range split evenly between them;
//! - `/path/kit.sfz`: the SFZ's regions with their `lovel`/`hivel` and
//!   `seq_position`; a kit of several pieces plays its lowest key's piece
//!   unless one is named: `/path/kit.sfz#Snare` (a `group_label`, or a key
//!   number: `#38`);
//! - `kit:NAME#PIECE`: the installed NIRUDRUMS kit called NAME (its SFZ
//!   under `~/.local/share/nirux-audio/drumkits`), piece PIECE;
//! - `lib:RELATIVE`: a path inside one of the library folders
//!   (`library_roots`), for presets that point at a category.
//!
//! Nothing here ships or embeds samples: a set exists only in memory.
use crate::detect::own_onset;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One sample at the playing rate.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    /// One or two channels.
    pub ch: Vec<Vec<f32>>,
    /// Its own onset (samples, sub-sample).
    pub onset: f64,
    /// Its peak (linear).
    pub peak: f32,
    /// Its level over the first 50 ms (dB RMS), for sorting layers.
    pub level_db: f32,
    /// Its gain from the SFZ (`volume`, linear).
    pub gain: f32,
    pub name: String,
}

impl Sample {
    pub fn len(&self) -> usize {
        self.ch.first().map(Vec::len).unwrap_or(0)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Make a sample from channels at `sr` (trims the silence before it).
    pub fn from_channels(mut ch: Vec<Vec<f32>>, sr: f32, name: &str) -> Option<Sample> {
        ch.truncate(2);
        let n = ch.iter().map(Vec::len).min()?;
        if n == 0 {
            return None;
        }
        for c in ch.iter_mut() {
            c.truncate(n);
            for v in c.iter_mut() {
                if !v.is_finite() {
                    *v = 0.0;
                }
            }
        }
        let k = 1.0 / ch.len() as f32;
        let mono: Vec<f32> = (0..n)
            .map(|i| ch.iter().map(|c| c[i]).sum::<f32>() * k)
            .collect();
        let peak = mono.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if peak < 1e-5 {
            return None;
        }
        // Trim to 1 ms before the first sample over -48 dB of the peak.
        let first = mono
            .iter()
            .position(|v| v.abs() > peak * 0.004)
            .unwrap_or(0);
        let start = first.saturating_sub((0.001 * sr) as usize);
        if start > 0 {
            for c in ch.iter_mut() {
                c.drain(..start);
            }
        }
        let m = &mono[start..];
        let w = ((0.05 * sr) as usize).min(m.len()).max(1);
        let rms = (m[..w].iter().map(|v| v * v).sum::<f32>() / w as f32).sqrt();
        Some(Sample {
            onset: own_onset(m, sr),
            peak,
            level_db: 20.0 * rms.max(1e-9).log10(),
            gain: 1.0,
            ch,
            name: name.to_string(),
        })
    }
}

/// A velocity layer: its range (0..1) and its round robins.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub lo: f32,
    pub hi: f32,
    pub rr: Vec<Sample>,
}

/// A loaded source.
#[derive(Clone, Debug, Default)]
pub struct SampleSet {
    /// The text it was loaded from.
    pub spec: String,
    /// A short name for a pad ("Kick Deep", "Snare (3 RR)").
    pub name: String,
    /// The rate the samples are at.
    pub rate: f32,
    /// Velocity layers, softest first.
    pub layers: Vec<Layer>,
}

impl SampleSet {
    /// One sample as a set (for tests and the DAW's in-memory sources).
    pub fn from_sample(s: Sample, rate: f32) -> SampleSet {
        SampleSet {
            spec: String::new(),
            name: s.name.clone(),
            rate,
            layers: vec![Layer {
                lo: 0.0,
                hi: 1.0,
                rr: vec![s],
            }],
        }
    }

    /// Every sample.
    pub fn count(&self) -> usize {
        self.layers.iter().map(|l| l.rr.len()).sum()
    }

    /// The layer for velocity `v` (0..1).
    pub fn layer_for(&self, v: f32) -> Option<usize> {
        if self.layers.is_empty() {
            return None;
        }
        self.layers
            .iter()
            .position(|l| v >= l.lo && v <= l.hi)
            .or_else(|| {
                // Outside every range: the nearest.
                (0..self.layers.len()).min_by(|&a, &b| {
                    let d = |i: usize| {
                        let l = &self.layers[i];
                        (l.lo - v).abs().min((l.hi - v).abs())
                    };
                    d(a).total_cmp(&d(b))
                })
            })
    }

    pub fn get(&self, layer: usize, rr: usize) -> Option<&Sample> {
        self.layers.get(layer).and_then(|l| l.rr.get(rr))
    }

    /// The loudest peak of all samples.
    pub fn peak(&self) -> f32 {
        self.layers
            .iter()
            .flat_map(|l| l.rr.iter())
            .fold(0.0f32, |m, s| m.max(s.peak * s.gain))
    }

    /// Load a source text (see the module docs) at `sr`.
    pub fn load(spec: &str, sr: f32) -> Result<SampleSet, String> {
        let spec_t = spec.trim();
        if spec_t.is_empty() {
            return Err("no sample".into());
        }
        let (path, piece) = resolve(spec_t)?;
        let mut set = if path.is_dir() {
            load_folder(&path, sr)?
        } else if ext_is(&path, "sfz") {
            load_sfz(&path, piece.as_deref(), sr)?
        } else {
            let s = load_file(&path, sr)?;
            let mut set = SampleSet::from_sample(s, sr);
            set.name = niruaudio::samplekit::auto_name(&path.to_string_lossy(), false)
                .unwrap_or_else(|| set.name.clone());
            set
        };
        set.spec = spec_t.to_string();
        set.rate = sr;
        if set.count() == 0 {
            return Err("no samples".into());
        }
        Ok(set)
    }
}

fn ext_is(p: &Path, e: &str) -> bool {
    p.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| x.eq_ignore_ascii_case(e))
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// The library folders the sample browser starts in: the owner's drum
/// packs (`~/Music/Drum-machines`), `~/Music/Samples`, and the installed
/// NIRUDRUMS kits. Only those that exist.
pub fn library_roots() -> Vec<PathBuf> {
    let h = home();
    let mut v = vec![h.join("Music/Drum-machines"), h.join("Music/Samples")];
    if let Some(k) = kits_dir() {
        v.push(k);
    }
    v.into_iter().filter(|p| p.is_dir()).collect()
}

/// `~/.local/share/nirux-audio/drumkits` (NIRUDRUMS' kits).
pub fn kits_dir() -> Option<PathBuf> {
    niruaudio::files::library_dir("drumkits")
}

/// The installed NIRUDRUMS kits that are SFZ files: (name, path).
pub fn kits() -> Vec<(String, PathBuf)> {
    let Some(dir) = kits_dir() else {
        return Vec::new();
    };
    niruaudio::files::list(&dir, &["sfz"])
        .into_iter()
        .map(|p| {
            let name = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            (name, p)
        })
        .collect()
}

/// The pieces of an SFZ kit (its `group_label`s, else its keys), in key
/// order.
pub fn kit_pieces(sfz: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(sfz) else {
        return Vec::new();
    };
    let regions = parse_sfz(&text);
    let mut v: Vec<(i32, String)> = Vec::new();
    for r in &regions {
        let name = r
            .get("group_label")
            .map(|s| s.to_string())
            .unwrap_or_else(|| r.key().map(|k| k.to_string()).unwrap_or_default());
        if !name.is_empty() && !v.iter().any(|(_, n)| *n == name) {
            v.push((r.key().unwrap_or(i32::MAX), name));
        }
    }
    v.sort_by_key(|(k, _)| *k);
    v.into_iter().map(|(_, n)| n).collect()
}

fn resolve(spec: &str) -> Result<(PathBuf, Option<String>), String> {
    let (body, piece) = match spec.rsplit_once('#') {
        Some((b, p)) if !p.contains('/') => (b, Some(p.trim().to_string())),
        _ => (spec, None),
    };
    if let Some(name) = body.strip_prefix("kit:") {
        let name = name.trim();
        let found = kits()
            .into_iter()
            .find(|(n, p)| n.eq_ignore_ascii_case(name) || p.ends_with(name))
            .map(|(_, p)| p)
            .ok_or_else(|| format!("no NIRUDRUMS kit \"{name}\""))?;
        return Ok((found, piece));
    }
    if let Some(rel) = body.strip_prefix("lib:") {
        let rel = rel.trim().trim_start_matches('/');
        for root in library_roots() {
            let p = root.join(rel);
            if p.exists() {
                return Ok((p, piece));
            }
        }
        return Err(format!("\"{rel}\" is in no library folder"));
    }
    let p = niruaudio::filebrowse::expand(body, &home());
    if !p.exists() {
        return Err("not found".into());
    }
    Ok((p, piece))
}

/// Decode one file at `sr`.
pub fn load_file(path: &Path, sr: f32) -> Result<Sample, String> {
    let (ch, rate) = niruaudio::audiofile::decode(path)?;
    let ch: Vec<Vec<f32>> = if (rate as f32 - sr).abs() > 0.5 {
        ch.iter().map(|c| resample(c, rate as f32, sr)).collect()
    } else {
        ch
    };
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    Sample::from_channels(ch, sr, &name).ok_or_else(|| "silent".to_string())
}

/// Cubic (Hermite) rate conversion.
pub fn resample(x: &[f32], from: f32, to: f32) -> Vec<f32> {
    if x.is_empty() || from <= 0.0 || to <= 0.0 {
        return x.to_vec();
    }
    let n = ((x.len() as f64) * to as f64 / from as f64).round() as usize;
    let step = from as f64 / to as f64;
    let g = |i: isize| -> f32 {
        if i < 0 || i as usize >= x.len() {
            0.0
        } else {
            x[i as usize]
        }
    };
    (0..n)
        .map(|i| {
            let p = i as f64 * step;
            let k = p.floor() as isize;
            let f = (p - k as f64) as f32;
            hermite(g(k - 1), g(k), g(k + 1), g(k + 2), f)
        })
        .collect()
}

#[inline]
pub fn hermite(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
    let c = (x1 - xm1) * 0.5;
    let v = x0 - x1;
    let w = c + v;
    let a = w + v + (x2 - x0) * 0.5;
    let b = w + a;
    ((a * t - b) * t + c) * t + x0
}

fn load_folder(dir: &Path, sr: f32) -> Result<SampleSet, String> {
    let files = niruaudio::samplekit::audio_files(dir);
    if files.is_empty() {
        return Err("no audio files in the folder".into());
    }
    let mut samples: Vec<Sample> = files
        .iter()
        .take(64)
        .filter_map(|p| load_file(p, sr).ok())
        .collect();
    if samples.is_empty() {
        return Err("no readable audio files".into());
    }
    samples.sort_by(|a, b| a.level_db.total_cmp(&b.level_db));
    let mut groups: Vec<Vec<Sample>> = Vec::new();
    for s in samples {
        match groups.last_mut() {
            Some(g) if s.level_db - g[0].level_db <= 4.0 => g.push(s),
            _ => groups.push(vec![s]),
        }
    }
    let k = groups.len();
    let layers: Vec<Layer> = groups
        .into_iter()
        .enumerate()
        .map(|(i, mut rr)| {
            rr.sort_by(|a, b| a.name.cmp(&b.name));
            Layer {
                lo: i as f32 / k as f32,
                hi: (i + 1) as f32 / k as f32,
                rr,
            }
        })
        .collect();
    let n: usize = layers.iter().map(|l| l.rr.len()).sum();
    let base = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = if n > 1 { format!("{base} ({n})") } else { base };
    Ok(SampleSet {
        spec: String::new(),
        name,
        rate: sr,
        layers,
    })
}

/// One SFZ region's opcodes (with its group's and the global ones).
#[derive(Clone, Debug, Default)]
struct Region(Vec<(String, String)>);

impl Region {
    fn get(&self, k: &str) -> Option<&str> {
        self.0
            .iter()
            .rev()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }
    fn num(&self, k: &str) -> Option<f32> {
        self.get(k).and_then(|v| v.trim().parse().ok())
    }
    fn key(&self) -> Option<i32> {
        self.get("key")
            .or_else(|| self.get("lokey"))
            .or_else(|| self.get("pitch_keycenter"))
            .and_then(note_number)
    }
}

/// A key number or a note name ("c1", "f#2": C4 = 60).
fn note_number(s: &str) -> Option<i32> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i32>() {
        return Some(n);
    }
    let b = s.to_ascii_lowercase();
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
    let (acc, oct) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b') {
        (-1, r)
    } else {
        (0, rest.as_str())
    };
    let o: i32 = oct.parse().ok()?;
    Some((o + 1) * 12 + base + acc)
}

/// The regions of an SFZ text, each with what its headers set.
fn parse_sfz(text: &str) -> Vec<Region> {
    // Comments go first.
    let mut clean = String::with_capacity(text.len());
    for line in text.lines() {
        let l = match line.find("//") {
            Some(i) => &line[..i],
            None => line,
        };
        clean.push_str(l);
        clean.push('\n');
    }
    let mut out = Vec::new();
    let mut control: Vec<(String, String)> = Vec::new();
    let mut global: Vec<(String, String)> = Vec::new();
    let mut master: Vec<(String, String)> = Vec::new();
    let mut group: Vec<(String, String)> = Vec::new();
    let mut region: Option<Vec<(String, String)>> = None;
    let mut header = String::new();
    let flush = |region: &mut Option<Vec<(String, String)>>,
                 out: &mut Vec<Region>,
                 c: &[(String, String)],
                 g: &[(String, String)],
                 m: &[(String, String)],
                 gr: &[(String, String)]| {
        if let Some(r) = region.take() {
            let mut all = Vec::new();
            all.extend_from_slice(c);
            all.extend_from_slice(g);
            all.extend_from_slice(m);
            all.extend_from_slice(gr);
            all.extend(r);
            out.push(Region(all));
        }
    };
    // Tokens: <header> or key=value (a value runs to the next key= or
    // header, so sample paths may hold spaces).
    let mut i = 0;
    let bytes: Vec<char> = clean.chars().collect();
    while i < bytes.len() {
        let c = bytes[i];
        if c == '<' {
            let end = (i..bytes.len())
                .find(|&j| bytes[j] == '>')
                .unwrap_or(bytes.len());
            header = bytes[i + 1..end]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();
            flush(&mut region, &mut out, &control, &global, &master, &group);
            match header.as_str() {
                "region" => region = Some(Vec::new()),
                "group" => group.clear(),
                "master" => {
                    master.clear();
                    group.clear();
                }
                "global" => {
                    global.clear();
                    master.clear();
                    group.clear();
                }
                _ => {}
            }
            i = end + 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        // A key.
        let ks = i;
        while i < bytes.len() && bytes[i] != '=' && !bytes[i].is_whitespace() && bytes[i] != '<' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != '=' {
            continue;
        }
        let key: String = bytes[ks..i].iter().collect();
        i += 1;
        // The value: up to a newline, a header, or the next "word=".
        let vs = i;
        let mut ve = i;
        while i < bytes.len() && bytes[i] != '\n' && bytes[i] != '<' {
            if bytes[i].is_whitespace() {
                // Does a key= start after this space?
                let mut j = i + 1;
                while j < bytes.len() && !bytes[j].is_whitespace() && bytes[j] != '=' {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == '=' && j > i + 1 {
                    break;
                }
            } else {
                ve = i + 1;
            }
            i += 1;
        }
        let val: String = bytes[vs..ve].iter().collect();
        let kv = (key.to_ascii_lowercase(), val.trim().to_string());
        match (&mut region, header.as_str()) {
            (Some(r), _) => r.push(kv),
            (None, "control") => control.push(kv),
            (None, "global") => global.push(kv),
            (None, "master") => master.push(kv),
            (None, "group") => group.push(kv),
            _ => {}
        }
    }
    flush(&mut region, &mut out, &control, &global, &master, &group);
    out
}

/// A velocity layer being collected: its range and (seq, sample).
type RawLayer = (f32, f32, Vec<(i32, Sample)>);

fn load_sfz(path: &Path, piece: Option<&str>, sr: f32) -> Result<SampleSet, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let regions = parse_sfz(&text);
    if regions.is_empty() {
        return Err("no regions in the SFZ".into());
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let wanted: Vec<&Region> = match piece.filter(|p| !p.is_empty()) {
        Some(p) => {
            let by_label: Vec<&Region> = regions
                .iter()
                .filter(|r| {
                    r.get("group_label")
                        .is_some_and(|l| l.eq_ignore_ascii_case(p))
                })
                .collect();
            if !by_label.is_empty() {
                by_label
            } else if let Some(k) = note_number(p) {
                regions.iter().filter(|r| r.key() == Some(k)).collect()
            } else {
                Vec::new()
            }
        }
        None => {
            let low = regions.iter().filter_map(|r| r.key()).min();
            match low {
                Some(k) => regions.iter().filter(|r| r.key() == Some(k)).collect(),
                None => regions.iter().collect(),
            }
        }
    };
    if wanted.is_empty() {
        return Err(format!("no piece \"{}\" in the kit", piece.unwrap_or("")));
    }
    // Velocity layers by range, round robins by seq_position.
    let mut layers: Vec<RawLayer> = Vec::new();
    for r in wanted.iter().take(128) {
        let Some(file) = r.get("sample") else {
            continue;
        };
        let file = file.replace('\\', "/");
        let base = r.get("default_path").unwrap_or("").replace('\\', "/");
        let p = dir.join(&base).join(&file);
        let Ok(mut s) = load_file(&p, sr) else {
            continue;
        };
        s.gain = 10f32.powf(r.num("volume").unwrap_or(0.0).clamp(-60.0, 24.0) / 20.0);
        let lo = r.num("lovel").unwrap_or(0.0).clamp(0.0, 127.0) / 127.0;
        let hi = r.num("hivel").unwrap_or(127.0).clamp(0.0, 127.0) / 127.0;
        let seq = r.num("seq_position").unwrap_or(1.0) as i32;
        match layers
            .iter_mut()
            .find(|(a, b, _)| (*a - lo).abs() < 1e-4 && (*b - hi).abs() < 1e-4)
        {
            Some(l) => l.2.push((seq, s)),
            None => layers.push((lo, hi, vec![(seq, s)])),
        }
    }
    if layers.is_empty() {
        return Err("the kit's samples were not found".into());
    }
    layers.sort_by(|a, b| a.0.total_cmp(&b.0));
    let layers: Vec<Layer> = layers
        .into_iter()
        .map(|(lo, hi, mut v)| {
            v.sort_by_key(|(k, _)| *k);
            Layer {
                lo,
                hi,
                rr: v.into_iter().map(|(_, s)| s).collect(),
            }
        })
        .collect();
    let kit = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let piece_name = piece
        .map(|p| p.to_string())
        .or_else(|| {
            wanted
                .first()
                .and_then(|r| r.get("group_label"))
                .map(String::from)
        })
        .unwrap_or_default();
    Ok(SampleSet {
        spec: String::new(),
        name: if piece_name.is_empty() {
            kit
        } else {
            format!("{kit} {piece_name}")
        },
        rate: sr,
        layers,
    })
}

/// A shared, loaded set.
pub type SetRef = Arc<SampleSet>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sfz_regions_inherit_and_keep_spaces_in_paths() {
        let t = "<control>\ndefault_path=../My Kits/A B/\n<group> lovel=0 hivel=63\n<region> sample=Kick Soft.wav key=36 group_label=Kick\n<region>\nsample=Snr.wav\nkey=38 group_label=Snare\n// a comment\n<group>\n<region> sample=k2.wav key=36 seq_position=2\n";
        let r = parse_sfz(t);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].get("sample"), Some("Kick Soft.wav"));
        assert_eq!(r[0].get("default_path"), Some("../My Kits/A B/"));
        assert_eq!(r[0].num("hivel"), Some(63.0));
        assert_eq!(r[1].get("group_label"), Some("Snare"));
        assert_eq!(r[2].get("hivel"), None);
        assert_eq!(r[2].num("seq_position"), Some(2.0));
        assert_eq!(note_number("c1"), Some(24));
        assert_eq!(note_number("f#2"), Some(42));
    }

    #[test]
    fn resample_keeps_a_tone() {
        let x: Vec<f32> = (0..4410)
            .map(|i| (i as f32 * 2.0 * std::f32::consts::PI * 441.0 / 44100.0).sin())
            .collect();
        let y = resample(&x, 44100.0, 48000.0);
        assert_eq!(y.len(), 4800);
        let peak = y[100..4700].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 1.0).abs() < 0.01);
    }
}
