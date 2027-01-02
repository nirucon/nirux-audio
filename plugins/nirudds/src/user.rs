//! A part's own sample: an SFZ instrument, a SoundFont 2 preset, a WAV,
//! FLAC, AIFF or Ogg file, or a folder of them named by their notes
//! ("Crypt_Horn_C3.wav", "horn-60.flac"). It becomes a `Rom`, so it plays
//! through the same voice, ERA and effects as the factory bank.
//!
//! The user sample folder is `~/.local/share/nirux-audio/nirudds/samples`
//! (`library_dir`): the file browser of the PARTS page opens there, and a
//! pack copied into it (a folder per instrument) is found at once.
//!
//! A SoundFont preset is chosen with `#N` after the path
//! (`strings.sf2#3`: the fourth preset by bank and program); without it
//! the first.
use crate::rom::{Rom, Zone};
use niruaudio::audiofile;
use std::path::{Path, PathBuf};

/// The library folder under `~/.local/share/nirux-audio/`.
pub const LIBRARY: &str = "nirudds/samples";

/// Sample packs made for NIRUDDS outside its library, linked into it so
/// the browser's Library shows them: every `NIRU-CC0-*` folder of the
/// CC0 instrument collection (`~/Music/Instruments/CC0 Instruments`).
pub const PACK_HOME: &str = "Music/Instruments/CC0 Instruments";

/// Link the packs of `home`'s [`PACK_HOME`] into `library` (a symbolic
/// link per pack, made once, never over a file of the player's). Returns
/// the links made. Nothing is made when there are no packs.
pub fn link_packs(home: &Path, library: &Path) -> Vec<PathBuf> {
    let mut made = Vec::new();
    let Ok(rd) = std::fs::read_dir(home.join(PACK_HOME)) else {
        return made;
    };
    let mut packs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("NIRU-CC0-"))
        })
        .collect();
    packs.sort();
    for pack in packs {
        let Some(name) = pack.file_name() else {
            continue;
        };
        let link = library.join(name);
        if link.symlink_metadata().is_ok() {
            continue;
        }
        if std::fs::create_dir_all(library).is_err() {
            break;
        }
        #[cfg(unix)]
        if std::os::unix::fs::symlink(&pack, &link).is_ok() {
            made.push(link);
        }
    }
    made
}

/// [`link_packs`] for the player's home and NIRUDDS' library, once per
/// process (the loader thread calls it, never the audio thread).
pub fn link_packs_once() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if let (Some(home), Some(lib)) = (home, niruaudio::files::library_dir(LIBRARY)) {
            link_packs(&home, &lib);
        }
    });
}
/// What the file browser offers.
pub const EXTS: &[&str] = &["sfz", "sf2", "wav", "flac", "aif", "aiff", "ogg"];
/// The most frames (per channel) a part's sample may hold: about 12
/// minutes of stereo at 48 kHz.
pub const MAX_FRAMES: usize = 36_000_000;

pub fn library_dir() -> Option<PathBuf> {
    niruaudio::files::library_dir(LIBRARY)
}

/// The note a file name names: the last note name ("C3", "F#2", "Bb1")
/// or MIDI number (21..108) among its words.
pub fn note_from_name(stem: &str) -> Option<u8> {
    let words: Vec<&str> = stem
        .split(['_', '-', ' ', '.'])
        .filter(|w| !w.is_empty())
        .collect();
    for w in words.iter().rev() {
        if let Ok(n) = w.parse::<u32>() {
            if (12..=120).contains(&n) {
                return Some(n as u8);
            }
            continue;
        }
        let lw = w.to_ascii_lowercase();
        let b = lw.as_bytes();
        if b.len() >= 2 && b.len() <= 4 && (b'a'..=b'g').contains(&b[0]) {
            if let Some(k) = niruaudio::sfz::key(&lw) {
                if (0..=127).contains(&k) {
                    return Some(k as u8);
                }
            }
        }
    }
    None
}

/// A WAV file's `smpl` chunk: its root key and first loop (frames).
pub fn wav_smpl(bytes: &[u8]) -> (Option<u8>, Option<(u32, u32)>) {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return (None, None);
    }
    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
            as usize;
        let d = at + 8;
        if id == b"smpl" && d + 36 <= bytes.len() {
            let r = |o: usize| {
                u32::from_le_bytes([
                    bytes[d + o],
                    bytes[d + o + 1],
                    bytes[d + o + 2],
                    bytes[d + o + 3],
                ])
            };
            let unity = r(12);
            let loops = r(28);
            let root = (unity <= 127).then_some(unity as u8);
            let lp = if loops > 0 && d + 60 <= bytes.len() {
                let (s, e) = (r(36 + 8), r(36 + 12));
                (e > s).then_some((s, e + 1))
            } else {
                None
            };
            return (root, lp);
        }
        at = d + len + (len & 1);
    }
    (None, None)
}

/// Frames gathered for a ROM (float, then made 16 bit by `build`).
struct Gather {
    stereo: bool,
    parts: Vec<(Vec<f32>, Vec<f32>, Zone)>,
    frames: usize,
}

impl Gather {
    fn push(&mut self, l: Vec<f32>, r: Option<Vec<f32>>, zone: Zone) -> Result<(), String> {
        self.frames += l.len();
        if self.frames > MAX_FRAMES {
            return Err("the sample is too big for a part (about 12 minutes at most)".into());
        }
        if r.is_some() {
            self.stereo = true;
        }
        let rr = r.unwrap_or_else(|| l.clone());
        self.parts.push((l, rr, zone));
        Ok(())
    }

    fn build(self, name: &str) -> Rom {
        let ch = if self.stereo { 2 } else { 1 };
        let mut pcm = Vec::with_capacity(self.frames * ch);
        let mut zones = Vec::with_capacity(self.parts.len());
        let peak = self
            .parts
            .iter()
            .flat_map(|(l, r, _)| l.iter().chain(r.iter()))
            .fold(0.0f32, |m, x| m.max(x.abs()))
            .max(1e-9);
        // Full scale for the loudest frame, the level given back by the
        // zone gain (so a quiet file stays as quiet as it was).
        let scale = 0.98 / peak;
        for (l, r, mut z) in self.parts {
            z.start = (pcm.len() / ch) as u32;
            z.len = l.len() as u32;
            z.gain *= 1.0 / scale;
            for i in 0..l.len() {
                pcm.push((l[i] * scale * 32767.0).round().clamp(-32767.0, 32767.0) as i16);
                if ch == 2 {
                    pcm.push((r[i] * scale * 32767.0).round().clamp(-32767.0, 32767.0) as i16);
                }
            }
            zones.push(z);
        }
        // Zones without key ranges of their own share the keyboard by root.
        Rom {
            name: name.to_string(),
            channels: ch,
            pcm,
            zones,
            gain: 1.0,
            release_s: None,
        }
    }
}

fn zone(root: f32, lo: u8, hi: u8, rate: u32) -> Zone {
    Zone {
        root,
        lo,
        hi,
        vel_lo: 1,
        vel_hi: 127,
        start: 0,
        len: 0,
        loop_start: 0,
        loop_end: 0,
        looped: false,
        rate: rate.max(1) as f32,
        gain: 1.0,
        pan: 0.0,
    }
}

/// Decoded audio: left, right (None: mono), rate.
type Decoded = (Vec<f32>, Option<Vec<f32>>, u32);

fn decode(path: &Path) -> Result<Decoded, String> {
    let (mut ch, rate) = audiofile::decode(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if ch.is_empty() || ch[0].is_empty() {
        return Err(format!("{}: empty", path.display()));
    }
    let l = ch.remove(0);
    let r = if ch.is_empty() {
        None
    } else {
        Some(ch.remove(0))
    };
    Ok((l, r, rate))
}

/// Spread roots over the keyboard: each zone reaches halfway to the next.
fn spread(zs: &mut [(u8, usize)]) -> Vec<(u8, u8)> {
    zs.sort_by_key(|z| z.0);
    let n = zs.len();
    (0..n)
        .map(|i| {
            let lo = if i == 0 {
                0
            } else {
                (zs[i - 1].0 as u16 + zs[i].0 as u16).div_ceil(2) as u8
            };
            let hi = if i + 1 == n {
                127
            } else {
                ((zs[i].0 as u16 + zs[i + 1].0 as u16).div_ceil(2)).saturating_sub(1) as u8
            };
            (lo, hi.max(lo))
        })
        .collect()
}

/// One audio file: its root from the `smpl` chunk or its name (else C4),
/// its loop from the `smpl` chunk.
fn one_file(g: &mut Gather, path: &Path, lo: u8, hi: u8, root: Option<u8>) -> Result<(), String> {
    let (l, r, rate) = decode(path)?;
    let bytes = std::fs::read(path).unwrap_or_default();
    let (smpl_root, lp) = wav_smpl(&bytes);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let root = root
        .or(smpl_root)
        .or_else(|| note_from_name(&stem))
        .unwrap_or(60);
    let mut z = zone(root as f32, lo, hi, rate);
    if let Some((s, e)) = lp {
        let e = e.min(l.len() as u32);
        if e > s + 16 {
            z.looped = true;
            z.loop_start = s;
            z.loop_end = e;
        }
    }
    g.push(l, r, z)
}

fn from_folder(dir: &Path) -> Result<Rom, String> {
    let files = niruaudio::samplekit::audio_files(dir);
    if files.is_empty() {
        return Err(format!("{}: no audio files", dir.display()));
    }
    let mut roots: Vec<(u8, usize)> = files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let stem = f
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            (note_from_name(&stem).unwrap_or(60), i)
        })
        .collect();
    // Several files on one note: the first by name.
    roots.sort_by_key(|r| (r.0, r.1));
    roots.dedup_by_key(|r| r.0);
    let ranges = spread(&mut roots);
    let mut g = Gather {
        stereo: false,
        parts: Vec::new(),
        frames: 0,
    };
    for ((root, fi), (lo, hi)) in roots.iter().zip(ranges) {
        one_file(&mut g, &files[*fi], lo, hi, Some(*root))?;
    }
    Ok(g.build(
        &dir.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
    ))
}

fn from_sfz(path: &Path) -> Result<Rom, String> {
    let sfz = niruaudio::sfz::parse(path);
    if sfz.regions.is_empty() {
        return Err(format!("{}: no regions", path.display()));
    }
    let offset = sfz.note_offset();
    let mut g = Gather {
        stereo: false,
        parts: Vec::new(),
        frames: 0,
    };
    // Decoded files by path (regions often share one).
    let mut cache: Vec<(PathBuf, Decoded)> = Vec::new();
    for reg in &sfz.regions {
        let Some(sample) = reg.get("sample") else {
            continue;
        };
        if reg
            .get("trigger")
            .is_some_and(|t| t != "attack" && t != "first" && t != "legato")
        {
            continue;
        }
        // Round robins: the first of each sequence.
        if reg.num("seq_position").is_some_and(|p| p > 1.0)
            || reg.num("lorand").is_some_and(|x| x > 0.0)
        {
            continue;
        }
        let file = sfz.sample_path(sample);
        let idx = match cache.iter().position(|(p, _)| *p == file) {
            Some(i) => i,
            None => {
                cache.push((file.clone(), decode(&file)?));
                cache.len() - 1
            }
        };
        let (l, r, rate) = &cache[idx].1;
        let key = reg.key("key");
        let lo = reg.key("lokey").or(key).unwrap_or(0) + offset;
        let hi = reg.key("hikey").or(key).unwrap_or(127) + offset;
        let root = reg.key("pitch_keycenter").or(key).unwrap_or(60) + offset;
        let tune = reg.num("tune").unwrap_or(0.0) * 0.01 + reg.num("transpose").unwrap_or(0.0);
        let start = reg.num("offset").unwrap_or(0.0).max(0.0) as usize;
        let end = reg
            .num("end")
            .map(|e| e as usize + 1)
            .unwrap_or(l.len())
            .min(l.len());
        if start + 2 >= end {
            continue;
        }
        let mut z = zone(
            root as f32 - tune,
            lo.clamp(0, 127) as u8,
            hi.clamp(0, 127) as u8,
            *rate,
        );
        z.vel_lo = reg.num("lovel").unwrap_or(1.0).clamp(1.0, 127.0) as u8;
        z.vel_hi = reg.num("hivel").unwrap_or(127.0).clamp(1.0, 127.0) as u8;
        z.gain = 10f32.powf(reg.num("volume").unwrap_or(0.0) / 20.0)
            * 10f32.powf(
                reg.num("amplitude")
                    .map(|a| (a * 0.01).max(1e-4).log10() * 20.0)
                    .unwrap_or(0.0)
                    / 20.0,
            );
        z.pan = (reg.num("pan").unwrap_or(0.0) * 0.01).clamp(-1.0, 1.0);
        let mode = reg.get("loop_mode").or(reg.get("loopmode")).unwrap_or("");
        let ls = reg.num("loop_start").or(reg.num("loopstart"));
        let le = reg.num("loop_end").or(reg.num("loopend"));
        if mode == "loop_continuous"
            || mode == "loop_sustain"
            || (mode.is_empty() && ls.is_some() && le.is_some())
        {
            if let (Some(s), Some(e)) = (ls, le) {
                let (s, e) = (s as usize, e as usize + 1);
                if e > s + 16 && e <= end && s >= start {
                    z.looped = true;
                    z.loop_start = (s - start) as u32;
                    z.loop_end = (e - start) as u32;
                }
            }
        }
        let lseg = l[start..end].to_vec();
        let rseg = r.as_ref().map(|r| r[start..end.min(r.len())].to_vec());
        g.push(lseg, rseg, z)?;
    }
    if g.parts.is_empty() {
        return Err(format!("{}: no playable regions", path.display()));
    }
    Ok(g.build(
        &path
            .file_stem()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
    ))
}

fn from_sf2(path: &Path, preset: Option<usize>) -> Result<Rom, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sf =
        crate::sf2::SoundFont::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let list = sf.preset_list();
    let pick = preset.unwrap_or(0).min(list.len().saturating_sub(1));
    let Some(&(pi, pr)) = list.get(pick) else {
        return Err(format!("{}: no presets", path.display()));
    };
    let zones = sf.zones(pi);
    let mut g = Gather {
        stereo: false,
        parts: Vec::new(),
        frames: 0,
    };
    let mut used = vec![false; zones.len()];
    const K: f32 = 1.0 / 32768.0;
    for (i, z) in zones.iter().enumerate() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let sh = &sf.samples[z.sample];
        let cut = |sh: &crate::sf2::SampleHeader,
                   z: &crate::sf2::Zone|
         -> Option<(usize, usize, i64, i64)> {
            let s = (sh.start as i64 + z.start).max(0) as usize;
            let e = ((sh.end as i64 + z.end).max(0) as usize).min(sf.pcm.len());
            let ls = sh.loop_start as i64 + z.loop_start - s as i64;
            let le = sh.loop_end as i64 + z.loop_end - s as i64;
            (e > s + 2).then_some((s, e, ls, le))
        };
        let Some((s, e, ls, le)) = cut(sh, z) else {
            continue;
        };
        let l: Vec<f32> = sf.pcm[s..e].iter().map(|x| *x as f32 * K).collect();
        // A stereo pair (left and right samples linked, same ranges):
        // one stereo zone.
        let partner = zones.iter().enumerate().position(|(j, o)| {
            !used[j]
                && o.lo == z.lo
                && o.hi == z.hi
                && o.vel_lo == z.vel_lo
                && o.vel_hi == z.vel_hi
                && (sf.samples[o.sample].kind & 6) != 0
                && (sh.kind & 6) != 0
                && (o.sample == sh.link as usize || sf.samples[o.sample].link as usize == z.sample)
        });
        let mut right: Option<Vec<f32>> = None;
        let mut left = l;
        if let Some(j) = partner {
            used[j] = true;
            let o = &zones[j];
            if let Some((s2, e2, _, _)) = cut(&sf.samples[o.sample], o) {
                let other: Vec<f32> = sf.pcm[s2..e2].iter().map(|x| *x as f32 * K).collect();
                let n = left.len().min(other.len());
                left.truncate(n);
                let mut other = other;
                other.truncate(n);
                // SoundFont: sample type 4 is the left channel.
                if sh.kind & 4 != 0 {
                    right = Some(other);
                } else {
                    right = Some(std::mem::replace(&mut left, other));
                }
            }
        }
        let mut zz = zone(z.root, z.lo, z.hi, sh.rate);
        zz.vel_lo = z.vel_lo;
        zz.vel_hi = z.vel_hi;
        zz.gain = 10f32.powf(-z.atten_db / 20.0);
        zz.pan = if right.is_some() { 0.0 } else { z.pan };
        let n = left.len() as i64;
        if z.looped && ls >= 0 && le > ls + 16 && le <= n {
            zz.looped = true;
            zz.loop_start = ls as u32;
            zz.loop_end = le as u32;
        }
        g.push(left, right, zz)?;
    }
    if g.parts.is_empty() {
        return Err(format!(
            "{}: preset {} has no samples",
            path.display(),
            pr.name
        ));
    }
    Ok(g.build(&pr.name))
}

/// Split "path#N" into the path and the SoundFont preset.
pub fn split_preset(text: &str) -> (&str, Option<usize>) {
    if let Some((p, n)) = text.rsplit_once('#') {
        if let Ok(n) = n.trim().parse::<usize>() {
            return (p, Some(n));
        }
    }
    (text, None)
}

/// What a sample pack's `pack.toml` says about how it plays (the NIRU
/// instrument pack format and the NIRU CC0 packs): the release after note
/// off and one gain for the whole pack.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PackInfo {
    pub release_ms: Option<f32>,
    pub gain_db: Option<f32>,
}

/// The `pack.toml` beside a sample (in its folder, or in the folder
/// itself), when there is one. Only the plain number keys are read.
pub fn pack_info(path: &Path) -> PackInfo {
    let dir = if path.is_dir() {
        Some(path)
    } else {
        path.parent()
    };
    let Some(text) = dir.and_then(|d| std::fs::read_to_string(d.join("pack.toml")).ok()) else {
        return PackInfo::default();
    };
    parse_pack_info(&text)
}

/// `release_ms` and `gain_db` of a `pack.toml` text (top level only).
pub fn parse_pack_info(text: &str) -> PackInfo {
    let mut info = PackInfo::default();
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            break;
        }
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let v = v.split('#').next().unwrap_or("").trim();
        let Ok(x) = v.parse::<f32>() else {
            continue;
        };
        if !x.is_finite() {
            continue;
        }
        match k.trim() {
            "release_ms" => info.release_ms = Some(x.clamp(0.0, 60_000.0)),
            "gain_db" => info.gain_db = Some(x.clamp(-60.0, 24.0)),
            _ => {}
        }
    }
    info
}

/// Load a part's sample, with what its pack's `pack.toml` says.
pub fn load(text: &str) -> Result<Rom, String> {
    let (p, _) = split_preset(text);
    let resolved = niruaudio::preset::resolve_path(p, None);
    let info = pack_info(Path::new(&resolved));
    let mut rom = load_plain(text)?;
    if let Some(db) = info.gain_db {
        rom.gain *= 10f32.powf(db / 20.0);
    }
    rom.release_s = info.release_ms.map(|ms| ms * 0.001);
    Ok(rom)
}

fn load_plain(text: &str) -> Result<Rom, String> {
    let (p, preset) = split_preset(text);
    let resolved = niruaudio::preset::resolve_path(p, None);
    let path = Path::new(&resolved);
    if path.is_dir() {
        return from_folder(path);
    }
    if !path.exists() {
        return Err(format!("{}: not found", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "sfz" => from_sfz(path),
        "sf2" => from_sf2(path, preset),
        _ => {
            let mut g = Gather {
                stereo: false,
                parts: Vec::new(),
                frames: 0,
            };
            one_file(&mut g, path, 0, 127, None)?;
            Ok(g.build(
                &path
                    .file_stem()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
            ))
        }
    }
}

/// The names of a SoundFont's presets (for the part page's list).
pub fn sf2_presets(path: &Path) -> Vec<String> {
    std::fs::read(path)
        .ok()
        .and_then(|b| crate::sf2::SoundFont::parse(&b).ok())
        .map(|sf| {
            sf.preset_list()
                .iter()
                .map(|(_, p)| format!("{:03}:{:03} {}", p.bank, p.program, p.name))
                .collect()
        })
        .unwrap_or_default()
}
