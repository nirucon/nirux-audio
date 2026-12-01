//! Burning a reference audio CD with cdrdao (disc at once, CD-Text, ISRC,
//! UPC/EAN, any pregap and index layout) and verifying it by reading it back
//! with cdparanoia and comparing every sample with the image.
//!
//! # Tools and packages
//!
//! | tool | Debian 13 (trixie) | Arch | Void |
//! | --- | --- | --- | --- |
//! | cdrdao (burn, disk info) | `cdrdao` (1.2.5) | `cdrdao` (extra, 1.2.6) | `cdrdao` (1.2.5) |
//! | cdparanoia (verify) | `cdparanoia` (3.10.2) | `cdparanoia` (extra, 10.2) | `cdparanoia` (10.2) |
//! | cdda2wav / icedax (not needed, only reported) | `icedax` (cdrkit 1.1.11) | `cdrtools` (cdda2wav) | `cdrtools` (from schilytools, cdda2wav) |
//!
//! (Checked on the distributions' package indexes in December 2026.)
//!
//! # The TOC file
//!
//! [`toc_text`] writes a cdrdao TOC for the image the render writes
//! (`disc.bin`: 16-bit little-endian stereo, track 1's 2 second pregap
//! included at the start, see [`crate::cd`]). The choices:
//!
//! * **Byte order.** cdrdao's manual: "Raw files must have the layout
//!   'MSBLeft LSBLeft MSBRight LSBRight ...' (big endian byte order). WAVE
//!   files are expected to have little endian byte order." Our image is raw
//!   little-endian, so every `FILE` statement carries the `SWAP` flag
//!   (`FILE "disc.bin" SWAP start length`), which the TOC grammar of
//!   cdrdao 1.2.5 and 1.2.6 accepts and which swaps the samples of that file
//!   only. That keeps the TOC self-describing (no `--swap` needed on the
//!   command line, so `cdrdao show-toc` and gcdmaster read it the same way)
//!   and needs no 700 MB copy into a WAV file.
//! * **Positions in samples.** `start` and `length` are plain sample
//!   counts (588 per sector), exact by construction.
//! * **Track 1's 2 seconds.** cdrdao position 0 is disc time 00:02:00: it
//!   writes track 1's mandatory 2 second pregap itself. So track 1's data
//!   starts at image sector 150 (the image's first 150 sectors are the
//!   digital silence of that pregap) and a longer pregap (a hidden track
//!   before track 1) becomes `START` with the part after the first 2 s.
//! * **Pregaps.** Every pregap comes from the image (silence or audio, as
//!   rendered) and is marked with `START MM:SS:FF` after the `FILE`
//!   statement (cdrdao: "Defines the length of the pre-gap (position where
//!   index switches from 0 to 1)"); `PREGAP` (silence that is not in the
//!   file) is never needed because the image holds every sector.
//! * **Indexes** above 1: `INDEX MM:SS:FF`, "relative to the real track
//!   start, not counting an existing pre-gap".
//! * **CD-Text.** One block, language 0 mapped to EN, no `ENCODING_...`
//!   keyword (cdrdao 1.2.5 and later default to ISO-8859-1 for an unset
//!   block; older versions do not know the keyword). The TOC itself is pure
//!   ASCII: every byte above 0x7E is written as a three digit octal escape
//!   (`\344` for ä), which cdrdao turns back into that byte, and a
//!   backslash is `\134`. A character outside Latin-1 should have failed the
//!   CD checks before; if one slips through it becomes `?`, tabs and line
//!   breaks become spaces. cdrdao refuses a TOC where a text field is set
//!   for some tracks but not all, so a field that is used anywhere is
//!   written for the disc and every track (empty where unset); UPC_EAN and
//!   the CD-Text ISRC items follow the same rule. The genre is the binary
//!   item `GENRE { hi, lo, text..., 0 }` (code from [`crate::cdtext::genre_code`]).
//! * **Q channel.** `CATALOG "<13 digits>"` for the UPC/EAN (only when it
//!   is a valid EAN-13) and `ISRC "CCOOOYYSSSSS"` per track. Flags `COPY` /
//!   `NO COPY`, `PRE_EMPHASIS` / `NO PRE_EMPHASIS`, `TWO_CHANNEL_AUDIO`.
//!
//! # Burning
//!
//! `cdrdao write` (or `simulate`) `--device D -n --buffers N [--speed S]
//! [--driver X] [--eject] TOC`. The driver is cdrdao's own choice by
//! default: since 1.2.5 the generic-mmc driver detects CD-Text writing from
//! the drive's capabilities (the old `generic-mmc:0x10` option flag is no
//! longer needed), and 1.2.6 enables it for every MMC drive. For an older
//! cdrdao with CD-Text in the TOC we pass `--driver generic-mmc:0x10`.
//! `generic-mmc-raw` (raw writing, cdrdao makes the P-W subchannel and the
//! CD-Text lead-in itself) is the fallback for drives that reject a session
//! at once cue sheet with CD-Text: set [`BurnJob::driver`]. The tray is never
//! ejected unless the caller asks.
//!
//! Progress comes from cdrdao's log lines on standard error ("Writing track
//! 03 ...", "Wrote 312 of 650 MB (Buffers 100%  97%).", "Flushing
//! cache...", "Writing finished successfully."). Cancelling sends SIGQUIT
//! to cdrdao's process group (cdrdao: "Process can be aborted with QUIT
//! signal"), then SIGKILL if it has not stopped after a grace period. A
//! cancelled real burn leaves an unusable disc.
//!
//! # Verifying
//!
//! The disc is read back with cdparanoia (`-r`: raw little-endian, the
//! span `1-`: from track 1 index 1 to the lead-out), not with `cdrdao
//! read-cd`: cdparanoia re-reads and checks overlapping reads for jitter and
//! errors (a mismatch it reports is really on the disc, not a read glitch),
//! it is packaged everywhere, and its output is plain PCM in a known byte
//! order. Before reading, `cdparanoia -Q` must show the album's track count
//! and track starts, so a wrong disc is caught at once.
//!
//! Every drive reads with a sample offset (and the burner wrote with one):
//! the read data is shifted by a constant number of samples. [`compare`]
//! searches it: a window of 2048 samples with signal is taken from the
//! image and the read data is matched exactly against every shift within
//! +-5000 samples; only a single exact match counts (a periodic or silent
//! window is skipped). Then every sample of every track is compared at that
//! offset. The offset is reported as a correction value the way EAC and
//! AccurateRip state it: +N means the drive delivers each sample N samples
//! early (it is the combined write and read offset when the same drive
//! burned the disc). The first or last |N| samples of the disc cannot be
//! read (they would sit in the lead-in or lead-out) and are reported as not
//! compared.
//!
//! A hidden track before track 1 lies outside cdparanoia's span `1-`; it is
//! read separately as cdparanoia's track 0 when asked. Many drives cannot
//! read before track 1, so a failure there is reported, not fatal.

use crate::cd::{self, Disc, BYTES_PER_SECTOR, FIRST_PREGAP, SAMPLES_PER_SECTOR};
use std::collections::VecDeque;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long a version, scanbus, disk-info or TOC query may take.
const QUERY_TIMEOUT: Duration = Duration::from_secs(60);
/// After SIGQUIT, how long cdrdao may take to stop the drive cleanly.
const CDRDAO_GRACE: Duration = Duration::from_secs(60);
/// After SIGTERM, how long cdparanoia may take.
const PARANOIA_GRACE: Duration = Duration::from_secs(10);
/// Default ring buffer for cdrdao (each buffer holds one second of audio).
pub const DEFAULT_BUFFERS: u32 = 64;
/// How far the read offset is searched (samples, each way).
pub const MAX_OFFSET: u32 = 5000;
/// Samples in the window the offset is matched on.
const OFFSET_WINDOW: usize = 2048;

// ------------------------------------------------------------------ tools

/// The CD tools found on this system.
#[derive(Clone, Debug, Default)]
pub struct Tools {
    pub cdrdao: Option<PathBuf>,
    pub cdrdao_version: String,
    pub cdparanoia: Option<PathBuf>,
    pub cdparanoia_version: String,
    /// cdda2wav (cdrtools) or icedax (cdrkit): only reported.
    pub cdda2wav: Option<PathBuf>,
    pub cdda2wav_version: String,
}

/// The first whitespace token that starts with a digit and holds a dot:
/// "Cdrdao version 1.2.5 - (C) ..." gives "1.2.5", "cdparanoia III release
/// 10.2 (September 11, 2008)" gives "10.2".
pub fn parse_version(text: &str) -> String {
    for line in text.lines() {
        for w in line.split_whitespace() {
            let w = w.trim_matches(|c: char| c == ',' || c == '(' || c == ')');
            if w.starts_with(|c: char| c.is_ascii_digit()) && w.contains('.') {
                return w.to_string();
            }
        }
    }
    String::new()
}

/// An executable file called `name` in one of `dirs`.
fn find_exe(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for d in dirs {
        let p = d.join(name);
        if let Ok(m) = std::fs::metadata(&p) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if m.is_file() && m.permissions().mode() & 0o111 != 0 {
                    return Some(p);
                }
            }
            #[cfg(not(unix))]
            if m.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn tool_version(path: &Path, arg: Option<&str>) -> String {
    let mut cmd = Command::new(path);
    if let Some(a) = arg {
        cmd.arg(a);
    }
    match run_query(cmd) {
        Ok((_, t)) => parse_version(&t),
        Err(_) => String::new(),
    }
}

impl Tools {
    /// Look the tools up on PATH and ask their versions.
    pub fn find() -> Tools {
        let dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        Tools::find_in(&dirs)
    }

    /// Look the tools up in `dirs` (in order) and ask their versions.
    pub fn find_in(dirs: &[PathBuf]) -> Tools {
        let mut t = Tools {
            cdrdao: find_exe("cdrdao", dirs),
            cdparanoia: find_exe("cdparanoia", dirs),
            cdda2wav: find_exe("cdda2wav", dirs).or_else(|| find_exe("icedax", dirs)),
            ..Default::default()
        };
        // cdrdao prints its banner with the usage text when run bare.
        if let Some(p) = &t.cdrdao {
            t.cdrdao_version = tool_version(p, None);
        }
        if let Some(p) = &t.cdparanoia {
            t.cdparanoia_version = tool_version(p, Some("-V"));
        }
        if let Some(p) = &t.cdda2wav {
            t.cdda2wav_version = tool_version(p, Some("--version"));
        }
        t
    }

    /// One line for the settings or about view: "cdrdao 1.2.5, cdparanoia
    /// 10.2" or "install cdrdao to burn, install cdparanoia to verify".
    pub fn status_line(&self) -> String {
        let mut parts = Vec::new();
        let named = |n: &str, v: &str| {
            if v.is_empty() {
                n.to_string()
            } else {
                format!("{n} {v}")
            }
        };
        match &self.cdrdao {
            Some(_) => parts.push(named("cdrdao", &self.cdrdao_version)),
            None => parts.push("install cdrdao to burn".to_string()),
        }
        match &self.cdparanoia {
            Some(_) => parts.push(named("cdparanoia", &self.cdparanoia_version)),
            None => parts.push("install cdparanoia to verify".to_string()),
        }
        if let Some(p) = &self.cdda2wav {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            parts.push(named(&n, &self.cdda2wav_version));
        }
        parts.join(", ")
    }

    /// cdrdao is older than 1.2.5 (CD-Text needs the driver option flag).
    fn cdrdao_before_125(&self) -> bool {
        let v: Vec<u32> = self
            .cdrdao_version
            .split('.')
            .map(|p| {
                p.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect();
        if v.len() < 2 {
            return false; // unknown: let cdrdao choose
        }
        let key = (v[0], v[1], v.get(2).copied().unwrap_or(0));
        key < (1, 2, 5)
    }
}

/// The tools on PATH, looked up once.
pub fn tools() -> &'static Tools {
    static T: OnceLock<Tools> = OnceLock::new();
    T.get_or_init(Tools::find)
}

/// The status line for the tools on PATH (see [`Tools::status_line`]).
pub fn status_line() -> String {
    tools().status_line()
}

// ------------------------------------------------------------------ drives

/// An optical drive.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    /// "sr0".
    pub name: String,
    /// "/dev/sr0".
    pub device: String,
    pub vendor: String,
    pub model: String,
    pub revision: String,
    pub can_write_cd_r: bool,
    pub can_write_cd_rw: bool,
    pub can_read_mcn: bool,
    pub can_play_audio: bool,
}

impl Drive {
    /// "HL-DT-ST DVDRAM GH24NSD1 (/dev/sr0)".
    pub fn label(&self) -> String {
        let name = format!("{} {}", self.vendor, self.model);
        let name = name.trim();
        if name.is_empty() {
            self.device.clone()
        } else {
            format!("{name} ({})", self.device)
        }
    }
}

/// The capabilities in `/proc/sys/dev/cdrom/info`, per drive name: the file
/// is a table with one column per drive ("drive name:\tsr1\tsr0").
pub fn parse_cdrom_info(text: &str) -> Vec<(String, Vec<(String, bool)>)> {
    let mut names: Vec<String> = Vec::new();
    let mut caps: Vec<Vec<(String, bool)>> = Vec::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let vals: Vec<&str> = rest.split_whitespace().collect();
        if key == "drive name" {
            names = vals.iter().map(|s| s.to_string()).collect();
            caps = vec![Vec::new(); names.len()];
        } else if key.starts_with("Can ") && vals.len() == names.len() {
            for (i, v) in vals.iter().enumerate() {
                caps[i].push((key.to_string(), *v == "1"));
            }
        }
    }
    names.into_iter().zip(caps).collect()
}

fn read_trimmed(p: &Path) -> String {
    std::fs::read_to_string(p)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// The drives under `sys_block` (normally `/sys/block`, entries `sr*`)
/// with the capabilities from `cdrom_info` (the text of
/// `/proc/sys/dev/cdrom/info`), sorted by name.
pub fn list_drives_in(sys_block: &Path, cdrom_info: &str) -> Vec<Drive> {
    let info = parse_cdrom_info(cdrom_info);
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(sys_block) else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("sr") {
            continue;
        }
        let dev = e.path().join("device");
        let mut d = Drive {
            device: format!("/dev/{name}"),
            vendor: read_trimmed(&dev.join("vendor")),
            model: read_trimmed(&dev.join("model")),
            revision: read_trimmed(&dev.join("rev")),
            name,
            ..Default::default()
        };
        if let Some((_, caps)) = info.iter().find(|(n, _)| *n == d.name) {
            let has = |k: &str| caps.iter().any(|(n, v)| n == k && *v);
            d.can_write_cd_r = has("Can write CD-R");
            d.can_write_cd_rw = has("Can write CD-RW");
            d.can_read_mcn = has("Can read MCN");
            d.can_play_audio = has("Can play audio");
        }
        out.push(d);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The optical drives of this machine.
pub fn list_drives() -> Vec<Drive> {
    let info = std::fs::read_to_string("/proc/sys/dev/cdrom/info").unwrap_or_default();
    list_drives_in(Path::new("/sys/block"), &info)
}

/// One device line of `cdrdao scanbus`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanEntry {
    pub device: String,
    pub vendor: String,
    pub model: String,
    pub revision: String,
}

/// The device lines of `cdrdao scanbus` ("/dev/sr0 : HL-DT-ST, DVDRAM
/// GH24NSD1, LG00" or, on the ATA scan, "ATA:1,0,0  HL-DT-ST, ...").
pub fn parse_scanbus(text: &str) -> Vec<ScanEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with("Cdrdao version") || l.contains("ERROR") {
            continue;
        }
        let (dev, rest) = if let Some((d, r)) = l.split_once(" : ") {
            (d.trim(), r)
        } else if let Some(i) = l.find(char::is_whitespace) {
            (l[..i].trim(), &l[i..])
        } else {
            continue;
        };
        let f: Vec<&str> = rest.split(',').map(str::trim).collect();
        if f.len() != 3 || dev.is_empty() {
            continue;
        }
        out.push(ScanEntry {
            device: dev.to_string(),
            vendor: f[0].to_string(),
            model: f[1].to_string(),
            revision: f[2].to_string(),
        });
    }
    out
}

/// `cdrdao scanbus`.
pub fn scanbus(tools: &Tools) -> Result<Vec<ScanEntry>, String> {
    let exe = tools.cdrdao.as_ref().ok_or("install cdrdao to burn")?;
    let mut cmd = Command::new(exe);
    cmd.arg("scanbus");
    let (_, t) = run_query(cmd)?;
    Ok(parse_scanbus(&t))
}

// ------------------------------------------------------------------ media

/// What is in the drive.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum MediaState {
    #[default]
    Unknown,
    NoDisc,
    /// A blank CD-R or CD-RW: ready to burn.
    Blank,
    /// Written, open for another session (not for a DAO audio master).
    Appendable,
    /// Written and closed: an audio CD, a CD-ROM or a finalized CD-R.
    Closed,
}

/// `cdrdao disk-info`, parsed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaInfo {
    pub state: MediaState,
    pub rewritable: Option<bool>,
    /// Total capacity in sectors ("Total Capacity : 79:59:74 (359849 blocks ...").
    pub capacity_sectors: Option<u32>,
    /// What is left on an appendable disc.
    pub remaining_sectors: Option<u32>,
    /// The CD-R dye maker ("Ritek Co."), when the disc says.
    pub medium: String,
    /// "4X - 48X".
    pub speeds: String,
    pub toc_type: String,
    pub sessions: Option<u32>,
    pub last_track: Option<u32>,
    /// The error, for Unknown.
    pub message: String,
}

impl MediaInfo {
    /// "Blank CD-R, 79:59 free", "No disc", ...
    pub fn describe(&self) -> String {
        let kind = match self.rewritable {
            Some(true) => "CD-RW",
            _ => "CD-R",
        };
        let cap = |s: Option<u32>| {
            s.map(|s| {
                let (m, sec, _) = cd::msf(s);
                format!(", {m}:{sec:02} free")
            })
            .unwrap_or_default()
        };
        match self.state {
            MediaState::NoDisc => "No disc".into(),
            MediaState::Blank => format!("Blank {kind}{}", cap(self.capacity_sectors)),
            MediaState::Appendable => {
                format!("Written {kind}, appendable{}", cap(self.remaining_sectors))
            }
            MediaState::Closed => {
                if self.medium.is_empty() && self.rewritable != Some(true) {
                    "Closed disc (a pressed CD or a finalized CD-R)".into()
                } else {
                    format!("Closed {kind}")
                }
            }
            MediaState::Unknown => {
                if self.message.is_empty() {
                    "Unknown".into()
                } else {
                    format!("Unknown: {}", self.message)
                }
            }
        }
    }
}

fn blocks_in(v: &str) -> Option<u32> {
    let i = v.find('(')?;
    v[i + 1..].split_whitespace().next()?.parse().ok()
}

/// Parse the output (standard output and error together) of `cdrdao
/// disk-info --device D`.
pub fn parse_disk_info(text: &str) -> MediaInfo {
    let mut m = MediaInfo::default();
    let mut empty: Option<bool> = None;
    let mut append: Option<bool> = None;
    let mut errors = Vec::new();
    let mut last_key = String::new();
    for line in text.lines() {
        let l = line.trim_end();
        if l.starts_with("ERROR:") {
            errors.push(l.trim_start_matches("ERROR:").trim().to_string());
            continue;
        }
        if l.starts_with("WARNING:") || l.starts_with("Cdrdao version") {
            continue;
        }
        if l.starts_with(' ') && last_key == "CD-R medium" {
            // The second line of the dye maker ("Short Strategy Type ...").
            continue;
        }
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let key = k.trim().to_string();
        let v = v.trim();
        let yes = match v {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        };
        match key.as_str() {
            "CD-RW" => m.rewritable = yes,
            "Total Capacity" => m.capacity_sectors = blocks_in(v),
            "CD-R medium" => {
                if v != "n/a" {
                    m.medium = v.to_string();
                }
            }
            "Recording Speed" => {
                if v != "n/a" {
                    m.speeds = v.to_string();
                }
            }
            "CD-R empty" => empty = yes,
            "Toc Type" => m.toc_type = v.to_string(),
            "Sessions" => m.sessions = v.parse().ok(),
            "Last Track" => m.last_track = v.parse().ok(),
            "Appendable" => append = yes,
            "Remaining Capacity" => m.remaining_sectors = blocks_in(v),
            _ => {}
        }
        last_key = key;
    }
    let all = text.to_ascii_lowercase();
    m.state = if all.contains("unit not ready")
        || all.contains("medium not present")
        || all.contains("no disk")
        || all.contains("no medium")
    {
        MediaState::NoDisc
    } else {
        match (empty, append) {
            (Some(true), _) => MediaState::Blank,
            (Some(false), Some(true)) => MediaState::Appendable,
            (Some(false), _) => MediaState::Closed,
            _ => MediaState::Unknown,
        }
    };
    if m.state == MediaState::Unknown {
        m.message = errors
            .last()
            .cloned()
            .unwrap_or_else(|| "cdrdao gave no disk information".into());
    }
    m
}

/// `cdrdao disk-info --device D`: what is in the drive.
pub fn disk_info(tools: &Tools, device: &str) -> Result<MediaInfo, String> {
    let exe = tools.cdrdao.as_ref().ok_or("install cdrdao to burn")?;
    let mut cmd = Command::new(exe);
    cmd.args(["disk-info", "--device", device]);
    let (_, t) = run_query(cmd)?;
    Ok(parse_disk_info(&t))
}

/// One audio track in `cdparanoia -Q`'s table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PTrack {
    pub number: u32,
    /// Sectors.
    pub length: u32,
    /// LBA of index 1 (disc time minus 2 seconds).
    pub begin: u32,
    pub copy: bool,
    pub pre_emphasis: bool,
    pub channels: u32,
}

/// The track table of `cdparanoia -Q` (it prints on standard error):
/// "  1.    16503 [03:40.03]        0 [00:00.00]    no   no  2".
pub fn parse_paranoia_toc(text: &str) -> Vec<PTrack> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let Some(first) = w.next() else { continue };
        let Some(num) = first.strip_suffix('.') else {
            continue;
        };
        let Ok(number) = num.parse::<u32>() else {
            continue;
        };
        let rest: Vec<&str> = w.collect();
        // length [mm:ss.ff] begin [mm:ss.ff] copy pre ch
        if rest.len() < 7 {
            continue;
        }
        let (Ok(length), Ok(begin)) = (rest[0].parse::<u32>(), rest[2].parse::<u32>()) else {
            continue;
        };
        out.push(PTrack {
            number,
            length,
            begin,
            copy: rest[4] != "no",
            pre_emphasis: rest[5] != "no",
            channels: rest[6].parse().unwrap_or(2),
        });
    }
    out
}

// ------------------------------------------------------------------ TOC

/// A TOC string literal: printable ASCII as is, `"` as `\"`, a backslash
/// and every byte above 0x7E as a three digit octal escape. `bytes` are
/// Latin-1 text (or a file name's own bytes).
fn toc_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() + 2);
    s.push('"');
    for &b in bytes {
        match b {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\134"),
            0x20..=0x7E => s.push(b as char),
            _ => s.push_str(&format!("\\{b:03o}")),
        }
    }
    s.push('"');
    s
}

/// Latin-1 text for CD-Text in a TOC: tabs and line breaks become spaces,
/// anything else outside Latin-1 becomes '?'.
fn toc_text_literal(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if matches!(c, '\t' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect();
    toc_bytes(&crate::cdtext::latin1(&cleaned))
}

fn toc_path_literal(p: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        toc_bytes(p.as_os_str().as_bytes())
    }
    #[cfg(not(unix))]
    {
        toc_bytes(p.to_string_lossy().as_bytes())
    }
}

/// "MM:SS:FF" with minutes as cdrdao writes them.
fn toc_msf(sectors: u32) -> String {
    cd::format_msf(sectors)
}

/// The cdrdao TOC for `disc` with its audio in `image` (the render's raw
/// little-endian image, track 1's 2 s pregap included). The path is written
/// as given; pass an absolute one (cdrdao resolves relative names from its
/// working directory first). See the module documentation for the format.
pub fn toc_text(disc: &Disc, image: &Path) -> String {
    let mut o = String::new();
    o.push_str("// cdrdao TOC written by NIRUMASTERLAB\n");
    o.push_str("// The image is 16-bit little-endian PCM, hence SWAP on every FILE.\n");
    o.push_str("CD_DA\n");
    if cd::valid_ean13(&disc.upc_ean) {
        o.push_str(&format!("\nCATALOG \"{}\"\n", disc.upc_ean));
    }

    type Get = fn(&cd::CdTrack) -> &str;
    let fields: [(&str, &str, Get); 6] = [
        ("TITLE", &disc.title, |t| &t.title),
        ("PERFORMER", &disc.performer, |t| &t.performer),
        ("SONGWRITER", &disc.songwriter, |t| &t.songwriter),
        ("COMPOSER", &disc.composer, |t| &t.composer),
        ("ARRANGER", &disc.arranger, |t| &t.arranger),
        ("MESSAGE", &disc.message, |t| &t.message),
    ];
    let used: Vec<(&str, &str, Get)> = fields
        .iter()
        .copied()
        .filter(|(_, d, get)| !d.is_empty() || disc.tracks.iter().any(|t| !get(t).is_empty()))
        .collect();
    let codes = !disc.upc_ean.is_empty() || disc.tracks.iter().any(|t| !t.isrc.is_empty());
    let genre = !disc.genre.is_empty();
    let cdtext = !used.is_empty() || codes || genre;
    if cdtext {
        o.push_str("\nCD_TEXT {\n  LANGUAGE_MAP {\n    0 : EN\n  }\n  LANGUAGE 0 {\n");
        for (name, d, _) in &used {
            o.push_str(&format!("    {name} {}\n", toc_text_literal(d)));
        }
        if genre {
            let code = crate::cdtext::genre_code(&disc.genre);
            let mut data = vec![(code >> 8) as u8, code as u8];
            data.extend(crate::cdtext::latin1(&disc.genre));
            data.push(0);
            let list: Vec<String> = data.iter().map(|b| b.to_string()).collect();
            o.push_str(&format!("    GENRE {{ {} }}\n", list.join(", ")));
        }
        if codes {
            o.push_str(&format!(
                "    UPC_EAN {}\n",
                toc_text_literal(&disc.upc_ean)
            ));
        }
        o.push_str("  }\n}\n");
    }

    let image_lit = toc_path_literal(image);
    for (i, t) in disc.tracks.iter().enumerate() {
        // Where this track's data starts in the image: track 1 after the
        // 2 s cdrdao writes itself, the others at index 0.
        let data_start = if i == 0 {
            FIRST_PREGAP.min(t.start)
        } else {
            t.pregap_start.min(t.start)
        };
        let end = cd::track_end(disc, i);
        o.push_str(&format!("\n// Track {}\nTRACK AUDIO\n", i + 1));
        o.push_str(if t.copy_permitted {
            "COPY\n"
        } else {
            "NO COPY\n"
        });
        o.push_str(if t.pre_emphasis {
            "PRE_EMPHASIS\n"
        } else {
            "NO PRE_EMPHASIS\n"
        });
        o.push_str("TWO_CHANNEL_AUDIO\n");
        if cd::valid_isrc(&t.isrc) {
            o.push_str(&format!("ISRC \"{}\"\n", t.isrc));
        }
        if cdtext && (!used.is_empty() || codes) {
            o.push_str("CD_TEXT {\n  LANGUAGE 0 {\n");
            for (name, _, get) in &used {
                o.push_str(&format!("    {name} {}\n", toc_text_literal(get(t))));
            }
            if codes {
                o.push_str(&format!("    ISRC {}\n", toc_text_literal(&t.isrc)));
            }
            o.push_str("  }\n}\n");
        }
        let start_sample = data_start as u64 * SAMPLES_PER_SECTOR as u64;
        let len = end.saturating_sub(data_start) as u64 * SAMPLES_PER_SECTOR as u64;
        o.push_str(&format!("FILE {image_lit} SWAP {start_sample} {len}\n"));
        let pregap = t.start.saturating_sub(data_start);
        if pregap > 0 {
            o.push_str(&format!("START {}\n", toc_msf(pregap)));
        }
        for &x in &t.indexes {
            if x > t.start && x < end {
                o.push_str(&format!("INDEX {}\n", toc_msf(x - t.start)));
            }
        }
    }
    o
}

/// Write the TOC for `disc` and `image` to `toc`. The image must exist and
/// hold exactly the disc's sectors; its absolute path goes into the TOC.
pub fn write_toc(disc: &Disc, image: &Path, toc: &Path) -> Result<(), String> {
    let abs = std::fs::canonicalize(image)
        .map_err(|e| format!("cannot find the CD image {}: {e}", image.display()))?;
    let len = std::fs::metadata(&abs)
        .map_err(|e| format!("cannot read the CD image: {e}"))?
        .len();
    let want = cd::sector_to_byte(disc.total_sectors);
    if len != want {
        return Err(format!(
            "the CD image has {len} bytes, the disc needs {want} ({} sectors)",
            disc.total_sectors
        ));
    }
    if disc.tracks.is_empty() {
        return Err("the disc has no tracks".into());
    }
    if disc.tracks[0].start < FIRST_PREGAP {
        return Err("track 1 starts before 00:02:00".into());
    }
    std::fs::write(toc, toc_text(disc, &abs)).map_err(|e| format!("cannot write the TOC: {e}"))
}

// ------------------------------------------------------------------ progress

/// What a running burn or verify is doing, for the UI.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// "Writing track 3", "Reading the disc", ...
    pub stage: String,
    /// 0 to 1 over the whole job.
    pub fraction: f32,
    /// The track being written (0: none yet, lead-in).
    pub track: u32,
    pub mb_done: u32,
    pub mb_total: u32,
    /// cdrdao's ring buffer and the drive's buffer fill (percent).
    pub buffer: Option<u32>,
    pub drive_buffer: Option<u32>,
    /// The last line the tool printed.
    pub last_line: String,
    pub done: bool,
}

/// Shared between the worker thread running a job and the UI: the
/// progress to show and the cancel request.
#[derive(Debug, Default)]
pub struct BurnProgress {
    state: Mutex<Progress>,
    cancel: AtomicBool,
}

impl BurnProgress {
    pub fn new() -> BurnProgress {
        BurnProgress::default()
    }
    /// A copy of the current progress.
    pub fn get(&self) -> Progress {
        self.state.lock().map(|p| p.clone()).unwrap_or_default()
    }
    /// Ask the job to stop (it stops the tool's process group).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    fn update(&self, f: impl FnOnce(&mut Progress)) {
        if let Ok(mut p) = self.state.lock() {
            f(&mut p);
        }
    }
}

/// Feed one cdrdao log line into the progress. Returns an error to stop
/// on (cdrdao waiting for a disc on standard input, which is closed).
pub fn parse_cdrdao_line(line: &str, p: &mut Progress) -> Option<String> {
    let l = line.trim();
    if l.is_empty() {
        return None;
    }
    p.last_line = l.to_string();
    if let Some(rest) = l.strip_prefix("Wrote ") {
        // "Wrote 312 of 650 MB (Buffers 100%  97%)." or "(Buffer 100%)."
        let w: Vec<&str> = rest.split_whitespace().collect();
        if w.len() >= 3 && w[1] == "of" {
            if let (Ok(a), Ok(b)) = (w[0].parse::<u32>(), w[2].parse::<u32>()) {
                p.mb_done = a;
                p.mb_total = b;
                if b > 0 {
                    p.fraction = 0.03 + 0.94 * (a.min(b) as f32 / b as f32);
                }
                let pct: Vec<u32> = w[3..]
                    .iter()
                    .filter_map(|x| {
                        x.trim_matches(|c: char| !c.is_ascii_digit())
                            .parse()
                            .ok()
                            .filter(|_| x.contains('%'))
                    })
                    .collect();
                p.buffer = pct.first().copied();
                p.drive_buffer = pct.get(1).copied();
            }
        }
        return None;
    }
    if let Some(rest) = l.strip_prefix("Writing track ") {
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = n.parse::<u32>() {
            p.track = n;
            p.stage = format!("Writing track {n}");
            p.fraction = p.fraction.max(0.03);
        }
        return None;
    }
    if l.starts_with("Starting write") {
        p.stage = if l.contains("simulation") {
            "Starting the simulation".into()
        } else {
            "Starting to write".into()
        };
        p.fraction = p.fraction.max(0.005);
    } else if l.starts_with("Executing power calibration") {
        p.stage = "Calibrating the laser power".into();
        p.fraction = p.fraction.max(0.01);
    } else if l.starts_with("Writing lead-in") {
        p.stage = "Writing the lead-in".into();
        p.fraction = p.fraction.max(0.02);
    } else if l.starts_with("Writing lead-out") || l.starts_with("Flushing cache") {
        p.stage = "Writing the lead-out".into();
        p.fraction = p.fraction.max(0.97);
    } else if l.contains("finished successfully") {
        p.stage = "Finished".into();
        p.fraction = 1.0;
        p.done = true;
    } else if l.contains("Please insert a recordable medium")
        || l.contains("not empty and not appendable")
    {
        return Some("insert a blank CD-R: the disc in the drive is not writable".into());
    }
    None
}

// ------------------------------------------------------------------ running

struct RunResult {
    success: bool,
    cancelled: bool,
    /// The tool's last lines (both streams).
    tail: Vec<String>,
    /// Lines starting with "ERROR:".
    errors: Vec<String>,
    warnings: Vec<String>,
    /// Why we stopped it ourselves.
    abort: Option<String>,
}

fn kill_group(child: &Child, sig: i32) {
    #[cfg(unix)]
    unsafe {
        // The child leads its own process group (process_group(0)).
        libc::kill(-(child.id() as i32), sig);
    }
    #[cfg(not(unix))]
    let _ = (child, sig);
}

/// Split a stream into lines at '\n' and '\r' and send them.
fn pump(
    mut r: impl Read + Send + 'static,
    tx: mpsc::Sender<String>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut line: Vec<u8> = Vec::new();
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'\n' || b == b'\r' {
                            if !line.is_empty() {
                                let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                                line.clear();
                            }
                        } else if line.len() < 4096 {
                            line.push(b);
                        }
                    }
                }
            }
        }
        if !line.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
        }
    })
}

/// Run `cmd` in its own process group with standard input closed, feeding
/// every output line to `on_line` (which may ask to stop with a reason) and
/// calling `tick` about ten times a second. On cancel the group gets
/// `cancel_sig`, after `grace` SIGKILL.
fn run_watched(
    mut cmd: Command,
    progress: &BurnProgress,
    on_line: &mut dyn FnMut(&str, &mut Progress) -> Option<String>,
    tick: &mut dyn FnMut(&mut Progress),
    cancel_sig: i32,
    grace: Duration,
    timeout: Option<Duration>,
) -> Result<RunResult, String> {
    let name = Path::new(cmd.get_program())
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tool".into());
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    // ETXTBSY: another thread forked while a script was being written (it
    // happens with freshly written fake tools in tests); try again.
    let mut tries = 0;
    let mut child = loop {
        match cmd.spawn() {
            Ok(c) => break c,
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && tries < 100 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("cannot start {name}: {e}")),
        }
    };
    let started = Instant::now();
    let (tx, rx) = mpsc::channel::<String>();
    let mut pumps = Vec::new();
    if let Some(o) = child.stdout.take() {
        pumps.push(pump(o, tx.clone()));
    }
    if let Some(e) = child.stderr.take() {
        pumps.push(pump(e, tx.clone()));
    }
    drop(tx);
    let mut res = RunResult {
        success: false,
        cancelled: false,
        tail: Vec::new(),
        errors: Vec::new(),
        warnings: Vec::new(),
        abort: None,
    };
    let mut tail: VecDeque<String> = VecDeque::new();
    let mut stop_sent: Option<Instant> = None;
    let mut killed = false;
    let mut status = None;
    let mut exited_at: Option<Instant> = None;
    let mut streams_open = true;
    let mut last_tick = Instant::now();
    loop {
        if streams_open {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => {
                    if line.starts_with("ERROR:") || line.starts_with("FATAL ERROR:") {
                        res.errors.push(line.clone());
                    } else if line.starts_with("WARNING:") {
                        res.warnings.push(line.clone());
                    }
                    let mut stop = None;
                    progress.update(|p| stop = on_line(&line, p));
                    if tail.len() >= 60 {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                    if let (Some(why), None, None) = (stop, &res.abort, status) {
                        res.abort = Some(why);
                        kill_group(&child, libc::SIGTERM);
                        stop_sent = Some(Instant::now());
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => streams_open = false,
            }
        } else {
            std::thread::sleep(Duration::from_millis(20));
        }
        if last_tick.elapsed() >= Duration::from_millis(100) {
            progress.update(|p| tick(p));
            last_tick = Instant::now();
        }
        if status.is_none() {
            if let Ok(Some(s)) = child.try_wait() {
                status = Some(s);
                exited_at = Some(Instant::now());
            }
        }
        if let Some(t) = exited_at {
            // Done once the output is read (a stray grandchild holding the
            // pipes open gets two seconds).
            if !streams_open || t.elapsed() > Duration::from_secs(2) {
                break;
            }
            continue;
        }
        if progress.cancelled() && stop_sent.is_none() {
            res.cancelled = true;
            kill_group(&child, cancel_sig);
            stop_sent = Some(Instant::now());
        }
        if timeout.is_some_and(|t| started.elapsed() > t) && !killed {
            res.abort = Some(format!("{name} took too long"));
            kill_group(&child, libc::SIGKILL);
            killed = true;
        }
        if let Some(t) = stop_sent {
            if !killed && t.elapsed() > grace {
                kill_group(&child, libc::SIGKILL);
                killed = true;
            }
        }
    }
    if streams_open {
        kill_group(&child, libc::SIGKILL);
    }
    for h in pumps {
        let _ = h.join();
    }
    progress.update(|p| tick(p));
    res.success = status.map(|s| s.success()).unwrap_or(false);
    res.tail = tail.into_iter().collect();
    Ok(res)
}

fn last_error(tool: &str, r: &RunResult) -> String {
    let line = r
        .errors
        .first()
        .cloned()
        .or_else(|| r.tail.iter().rev().find(|l| !l.trim().is_empty()).cloned())
        .unwrap_or_else(|| "failed".into());
    let line = line
        .trim_start_matches("FATAL ERROR:")
        .trim_start_matches("ERROR:")
        .trim();
    let line: String = line.chars().take(200).collect();
    format!("{tool}: {line}")
}

/// Run a short query (version, scanbus, disk-info, TOC): all its output
/// lines (both streams) and whether it succeeded.
fn run_query(cmd: Command) -> Result<(bool, String), String> {
    let p = BurnProgress::new();
    let mut text = String::new();
    let r = run_watched(
        cmd,
        &p,
        &mut |line, _| {
            if text.len() < 1 << 20 {
                text.push_str(line);
                text.push('\n');
            }
            None
        },
        &mut |_| {},
        libc::SIGTERM,
        Duration::from_secs(2),
        Some(QUERY_TIMEOUT),
    )?;
    if let Some(why) = r.abort {
        return Err(why);
    }
    Ok((r.success, text))
}

// ------------------------------------------------------------------ burn

/// A burn (or a simulated one).
#[derive(Clone, Debug, PartialEq)]
pub struct BurnJob {
    /// "/dev/sr0".
    pub device: String,
    /// The TOC file from [`write_toc`].
    pub toc: PathBuf,
    /// Write speed (None: the drive's highest; 4 to 16 is kind to CD-R).
    pub speed: Option<u32>,
    /// `cdrdao simulate`: the laser stays cold.
    pub simulate: bool,
    /// Open the tray when done.
    pub eject: bool,
    /// A cdrdao driver ("generic-mmc-raw"); None: cdrdao chooses.
    pub driver: Option<String>,
    /// cdrdao's ring buffer in seconds of audio (None: [`DEFAULT_BUFFERS`]).
    pub buffers: Option<u32>,
}

impl BurnJob {
    pub fn new(device: &str, toc: &Path) -> BurnJob {
        BurnJob {
            device: device.to_string(),
            toc: toc.to_path_buf(),
            speed: None,
            simulate: false,
            eject: false,
            driver: None,
            buffers: None,
        }
    }
}

/// How a burn went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BurnOutcome {
    pub simulated: bool,
    /// cdrdao's warnings ("WARNING: ...").
    pub warnings: Vec<String>,
    /// "Wrote 333216 blocks. Buffer fill min 87%/max 100%."
    pub summary: String,
    /// cdrdao's last lines, for the log view.
    pub log: Vec<String>,
}

/// The cdrdao arguments for a job.
pub fn burn_args(tools: &Tools, job: &BurnJob) -> Vec<String> {
    let mut a = vec![
        if job.simulate { "simulate" } else { "write" }.to_string(),
        "--device".into(),
        job.device.clone(),
    ];
    let driver = job.driver.clone().or_else(|| {
        // Before 1.2.5 the generic driver wrote CD-Text only when told.
        let has_text = std::fs::read_to_string(&job.toc)
            .map(|t| t.contains("CD_TEXT"))
            .unwrap_or(false);
        (has_text && tools.cdrdao_before_125()).then(|| "generic-mmc:0x10".to_string())
    });
    if let Some(d) = driver {
        a.push("--driver".into());
        a.push(d);
    }
    if let Some(s) = job.speed {
        a.push("--speed".into());
        a.push(s.to_string());
    }
    a.push("-n".into());
    a.push("--buffers".into());
    a.push(job.buffers.unwrap_or(DEFAULT_BUFFERS).max(10).to_string());
    if job.eject {
        a.push("--eject".into());
    }
    a.push(job.toc.to_string_lossy().into_owned());
    a
}

/// Burn with the tools on PATH. Run it on a worker thread; the UI reads
/// `progress` and may cancel through it.
pub fn burn(job: &BurnJob, progress: &BurnProgress) -> Result<BurnOutcome, String> {
    burn_with(tools(), job, progress)
}

/// Burn with the given tools.
pub fn burn_with(
    tools: &Tools,
    job: &BurnJob,
    progress: &BurnProgress,
) -> Result<BurnOutcome, String> {
    let exe = tools.cdrdao.as_ref().ok_or("install cdrdao to burn")?;
    if !job.toc.is_file() {
        return Err(format!("no TOC file at {}", job.toc.display()));
    }
    progress.update(|p| {
        *p = Progress {
            stage: if job.simulate {
                "Preparing the simulation".into()
            } else {
                "Preparing to write".into()
            },
            ..Default::default()
        }
    });
    let mut cmd = Command::new(exe);
    cmd.args(burn_args(tools, job));
    if let Some(dir) = job.toc.parent().filter(|d| !d.as_os_str().is_empty()) {
        cmd.current_dir(dir);
    }
    let mut summary = String::new();
    let r = run_watched(
        cmd,
        progress,
        &mut |line, p| {
            if line.trim_start().starts_with("Wrote ") && line.contains("blocks") {
                summary = line.trim().to_string();
            }
            parse_cdrdao_line(line, p)
        },
        &mut |_| {},
        libc::SIGQUIT,
        CDRDAO_GRACE,
        None,
    )?;
    let finished = r.tail.iter().any(|l| l.contains("finished successfully"));
    if r.cancelled {
        progress.update(|p| p.stage = "Cancelled".into());
        return Err(if job.simulate {
            "the simulation was cancelled".into()
        } else {
            "the burn was cancelled: the disc is not usable".into()
        });
    }
    if let Some(why) = r.abort {
        progress.update(|p| p.stage = "Stopped".into());
        return Err(why);
    }
    if !r.success || !finished {
        progress.update(|p| p.stage = "Failed".into());
        return Err(last_error("cdrdao", &r));
    }
    progress.update(|p| {
        p.fraction = 1.0;
        p.done = true;
        p.stage = if job.simulate {
            "Simulation finished".into()
        } else {
            "Burn finished".into()
        };
    });
    Ok(BurnOutcome {
        simulated: job.simulate,
        warnings: r.warnings,
        summary,
        log: r.tail,
    })
}

// ------------------------------------------------------------------ verify

/// Read the disc back and compare it with the image.
#[derive(Clone, Debug, PartialEq)]
pub struct VerifyJob {
    pub device: String,
    /// The image that was burned (16-bit little-endian, from sector 0).
    pub image: PathBuf,
    /// The disc layout the image was burned with.
    pub disc: Disc,
    /// Read speed for cdparanoia (None: the drive's choice).
    pub speed: Option<u32>,
    /// How far to search the read offset (samples each way).
    pub max_offset: u32,
    /// Also read a hidden track before track 1 (cdparanoia track 0).
    pub hidden_track: bool,
    /// Where the read data goes (about as large as the image; removed
    /// afterwards).
    pub work_dir: PathBuf,
}

impl VerifyJob {
    pub fn new(device: &str, image: &Path, disc: &Disc, work_dir: &Path) -> VerifyJob {
        VerifyJob {
            device: device.to_string(),
            image: image.to_path_buf(),
            disc: disc.clone(),
            speed: None,
            max_offset: MAX_OFFSET,
            hidden_track: true,
            work_dir: work_dir.to_path_buf(),
        }
    }
}

/// One track's comparison.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackCheck {
    /// 1-based; 0 is the hidden part before track 1 index 1.
    pub track: usize,
    /// Samples (stereo frames) that should have been compared.
    pub expected: u64,
    pub compared: u64,
    pub mismatched: u64,
    /// The first differing sample, as an absolute sample of the image.
    pub first_mismatch: Option<u64>,
}

/// The comparison of a read with the image.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comparison {
    /// The read offset correction (EAC/AccurateRip sign: +N means the drive
    /// delivers each sample N samples early), when one was found.
    pub offset: Option<i64>,
    pub tracks: Vec<TrackCheck>,
}

impl Comparison {
    pub fn not_compared(&self) -> u64 {
        self.tracks
            .iter()
            .map(|t| t.expected.saturating_sub(t.compared))
            .sum()
    }
    pub fn mismatched(&self) -> u64 {
        self.tracks.iter().map(|t| t.mismatched).sum()
    }
    /// Every sample equal, and only the |offset| samples at the disc's edge
    /// missing.
    pub fn exact(&self) -> bool {
        match self.offset {
            Some(o) => self.mismatched() == 0 && self.not_compared() <= o.unsigned_abs(),
            None => false,
        }
    }
}

/// How a verify went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VerifyOutcome {
    /// Every sample of the disc equals the image.
    pub exact: bool,
    pub offset: Option<i64>,
    pub tracks: Vec<TrackCheck>,
    /// "Bit exact with a read offset of +6 samples ..." or the differences.
    pub summary: String,
    /// One line per track with a problem, and notes.
    pub details: Vec<String>,
}

fn read_frames_at(f: &mut std::fs::File, frame: u64, n: usize) -> std::io::Result<Vec<[u8; 4]>> {
    f.seek(SeekFrom::Start(frame * 4))?;
    let mut bytes = vec![0u8; n * 4];
    let mut got = 0;
    while got < bytes.len() {
        let k = f.read(&mut bytes[got..])?;
        if k == 0 {
            break;
        }
        got += k;
    }
    bytes.truncate(got - got % 4);
    Ok(bytes
        .chunks_exact(4)
        .map(|c| [c[0], c[1], c[2], c[3]])
        .collect())
}

/// Find the read offset: `read[k] == image[base + k - N]` for every sample
/// of a window with signal, for exactly one N within +-`max`. Returns N
/// (the correction value, see [`Comparison::offset`]).
pub fn find_offset(
    image: &Path,
    image_frames: u64,
    base: u64,
    read: &Path,
    read_frames: u64,
    max: u32,
) -> Result<Option<i64>, String> {
    let max = (max as u64).min(base) as i64;
    let w = OFFSET_WINDOW;
    let mut img = std::fs::File::open(image).map_err(|e| format!("cannot open the image: {e}"))?;
    let mut rd =
        std::fs::File::open(read).map_err(|e| format!("cannot open the read data: {e}"))?;
    let mut k0 = max as u64;
    let mut tries = 0;
    while tries < 64 && k0 + w as u64 + max as u64 <= read_frames {
        let img_start = base + k0 - max as u64;
        if img_start + (w as u64) + 2 * max as u64 > image_frames {
            break;
        }
        let iw =
            read_frames_at(&mut img, img_start, w + 2 * max as usize).map_err(|e| e.to_string())?;
        if iw.len() < w + 2 * max as usize {
            break;
        }
        let centre = &iw[max as usize..max as usize + w];
        let moving = centre.windows(2).filter(|p| p[0] != p[1]).count();
        if moving * 4 < w * 3 {
            k0 += 44100 / 4;
            continue;
        }
        tries += 1;
        let rw = read_frames_at(&mut rd, k0, w).map_err(|e| e.to_string())?;
        if rw.len() < w {
            break;
        }
        let mut found = Vec::new();
        for n in -max..=max {
            let s = (max - n) as usize;
            if iw[s..s + w] == rw[..] {
                found.push(n);
                if found.len() > 1 {
                    break;
                }
            }
        }
        if found.len() == 1 {
            return Ok(Some(found[0]));
        }
        k0 += 44100;
    }
    Ok(None)
}

/// Compare a read of the disc with the image. The read's sample k is the
/// disc's sample `base + k` as the drive delivers it (`base` is an
/// absolute sample of the image: track 1 index 1 for cdparanoia's `1-`,
/// sector 150 for its track 0) and the comparison covers image samples up
/// to `limit`. The offset is searched within +-`max`; without one the read
/// is compared as it is (offset 0) and reported as not matching.
pub fn compare(
    image: &Path,
    disc: &Disc,
    read: &Path,
    base: u64,
    limit: u64,
    max: u32,
) -> Result<Comparison, String> {
    let image_frames = disc.total_sectors as u64 * SAMPLES_PER_SECTOR as u64;
    let read_frames = std::fs::metadata(read)
        .map_err(|e| format!("cannot read the read data: {e}"))?
        .len()
        / 4;
    let offset = find_offset(image, image_frames, base, read, read_frames, max)?;
    let mut c = compare_at(image, disc, read, base, limit, offset.unwrap_or(0))?;
    c.offset = offset;
    Ok(c)
}

/// [`compare`] at a known offset. A read that starts before track 1 index 1
/// (`base` below it: cdparanoia's track 0) is reported as one entry for
/// the hidden track (number 0).
pub fn compare_at(
    image: &Path,
    disc: &Disc,
    read: &Path,
    base: u64,
    limit: u64,
    offset: i64,
) -> Result<Comparison, String> {
    let sps = SAMPLES_PER_SECTOR as u64;
    let image_frames = disc.total_sectors as u64 * sps;
    let limit = limit.min(image_frames);
    let read_frames = std::fs::metadata(read)
        .map_err(|e| format!("cannot read the read data: {e}"))?
        .len()
        / 4;
    // Track ranges: track i owns [pregap_start_i, end_i) (track 1 from 0).
    let starts: Vec<u64> = disc
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if i == 0 {
                0
            } else {
                t.pregap_start as u64 * sps
            }
        })
        .collect();
    let hidden = base
        < disc
            .tracks
            .first()
            .map(|t| t.start as u64 * sps)
            .unwrap_or(0);
    let mut tracks: Vec<TrackCheck> = disc
        .tracks
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let a = starts[i].max(base);
            let b = (cd::track_end(disc, i) as u64 * sps).min(limit);
            TrackCheck {
                track: if hidden { 0 } else { i + 1 },
                expected: b.saturating_sub(a),
                ..Default::default()
            }
        })
        .collect();
    if hidden {
        tracks.truncate(1);
    }
    let mut img = std::fs::File::open(image).map_err(|e| format!("cannot open the image: {e}"))?;
    let mut rd = BufReader::with_capacity(
        1 << 20,
        std::fs::File::open(read).map_err(|e| format!("cannot open the read data: {e}"))?,
    );
    const CHUNK: u64 = 1 << 16;
    let mut k = 0u64;
    let mut rbuf = vec![0u8; (CHUNK * 4) as usize];
    while k < read_frames {
        let cnt = CHUNK.min(read_frames - k);
        rd.read_exact(&mut rbuf[..(cnt * 4) as usize])
            .map_err(|e| format!("cannot read the read data: {e}"))?;
        // Image samples for this chunk: base + k - offset .. + cnt, clipped.
        let first = base as i64 + k as i64 - offset;
        let lo = first.max(0) as u64;
        let hi = ((first + cnt as i64).max(0) as u64).min(limit);
        if hi > lo {
            let iw = read_frames_at(&mut img, lo, (hi - lo) as usize).map_err(|e| e.to_string())?;
            let mut ti = starts.partition_point(|&s| s <= lo).saturating_sub(1);
            for (j, f) in iw.iter().enumerate() {
                let abs = lo + j as u64;
                while ti + 1 < starts.len() && starts[ti + 1] <= abs {
                    ti += 1;
                }
                if ti >= tracks.len() {
                    break;
                }
                let r = (abs as i64 - first) as usize * 4;
                let tc = &mut tracks[ti];
                tc.compared += 1;
                if rbuf[r..r + 4] != f[..] {
                    tc.mismatched += 1;
                    if tc.first_mismatch.is_none() {
                        tc.first_mismatch = Some(abs);
                    }
                }
            }
        }
        k += cnt;
    }
    Ok(Comparison {
        offset: Some(offset),
        tracks,
    })
}

/// "1:23.456" for a sample count.
fn sample_time(s: i64) -> String {
    let neg = s < 0;
    let a = s.unsigned_abs();
    let secs = a / 44100;
    let ms = (a % 44100) * 1000 / 44100;
    format!(
        "{}{}:{:02}.{:03}",
        if neg { "-" } else { "" },
        secs / 60,
        secs % 60,
        ms
    )
}

/// Turn comparisons (the main read and an optional hidden track read)
/// into the outcome text.
pub fn summarize(disc: &Disc, main: &Comparison, hidden: Option<&Comparison>) -> VerifyOutcome {
    let sps = SAMPLES_PER_SECTOR as u64;
    let mut details = Vec::new();
    let mut tracks = main.tracks.clone();
    if let Some(h) = hidden {
        tracks.splice(0..0, h.tracks.iter().cloned());
    }
    for t in &tracks {
        let name = if t.track == 0 {
            "Hidden track".to_string()
        } else {
            format!("Track {}", t.track)
        };
        if t.mismatched > 0 {
            let at = t.first_mismatch.unwrap_or(0);
            let ti = if t.track == 0 { 0 } else { t.track - 1 };
            let rel = at as i64 - disc.tracks[ti].start as u64 as i64 * sps as i64;
            details.push(format!(
                "{name}: {} sample{} differ, the first at {} from index 1 (disc time {} + {} samples)",
                t.mismatched,
                if t.mismatched == 1 { "" } else { "s" },
                sample_time(rel),
                cd::format_msf((at / sps) as u32),
                at % sps
            ));
        }
        let missing = t.expected.saturating_sub(t.compared);
        if missing > 0 {
            details.push(format!(
                "{name}: {missing} sample{} not read",
                if missing == 1 { "" } else { "s" }
            ));
        }
    }
    let total: u64 = tracks.iter().map(|t| t.compared).sum();
    let bad: u64 = tracks.iter().map(|t| t.mismatched).sum();
    let exact = main.exact() && hidden.map(|h| h.mismatched() == 0).unwrap_or(true);
    let summary = match main.offset {
        Some(o) if exact => {
            let edge = main.not_compared();
            let mut s = format!(
                "Bit exact with a read offset of {o:+} samples ({total} samples compared"
            );
            if edge > 0 {
                s.push_str(&format!(
                    "; {edge} at the disc's {} cannot be read at this offset",
                    if o > 0 { "end" } else { "start" }
                ));
            }
            s.push(')');
            s
        }
        Some(o) => {
            let bad_tracks: Vec<String> = tracks
                .iter()
                .filter(|t| t.mismatched > 0)
                .map(|t| {
                    if t.track == 0 {
                        "hidden".to_string()
                    } else {
                        t.track.to_string()
                    }
                })
                .collect();
            if bad > 0 {
                format!(
                    "NOT exact: {bad} of {total} samples differ (tracks {}), read offset {o:+} samples",
                    bad_tracks.join(", ")
                )
            } else {
                format!("Incomplete: parts of the disc were not read (read offset {o:+} samples)")
            }
        }
        None => format!(
            "NOT exact: the read data matches the image at no offset within +-{} samples ({bad} of {total} samples differ at offset 0)",
            MAX_OFFSET
        ),
    };
    if exact {
        details.retain(|d| !d.contains("not read"));
    }
    VerifyOutcome {
        exact,
        offset: main.offset,
        tracks,
        summary,
        details,
    }
}

/// Removes a file when dropped.
struct TempFile(PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn paranoia_read(
    tools: &Tools,
    job: &VerifyJob,
    span: &str,
    out: &Path,
    expected_bytes: u64,
    progress: &BurnProgress,
    (from, to): (f32, f32),
) -> Result<(), String> {
    let exe = tools
        .cdparanoia
        .as_ref()
        .ok_or("install cdparanoia to verify")?;
    let mut cmd = Command::new(exe);
    cmd.args(["-d", &job.device, "-r"]);
    if let Some(s) = job.speed {
        cmd.args(["-S", &s.to_string()]);
    }
    cmd.arg("--").arg(span).arg(out);
    let r = run_watched(
        cmd,
        progress,
        &mut |line, p| {
            p.last_line = line.trim().to_string();
            None
        },
        &mut |p| {
            let got = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
            if expected_bytes > 0 {
                let f = (got as f64 / expected_bytes as f64).min(1.0) as f32;
                p.fraction = from + (to - from) * f;
                p.mb_done = (got >> 20) as u32;
                p.mb_total = (expected_bytes >> 20) as u32;
            }
        },
        libc::SIGTERM,
        PARANOIA_GRACE,
        None,
    )?;
    if r.cancelled {
        return Err("the verify was cancelled".into());
    }
    if !r.success {
        return Err(last_error("cdparanoia", &r));
    }
    Ok(())
}

/// Verify with the tools on PATH. Run it on a worker thread.
pub fn verify(job: &VerifyJob, progress: &BurnProgress) -> Result<VerifyOutcome, String> {
    verify_with(tools(), job, progress)
}

/// Verify with the given tools: check the disc's TOC, read it with
/// cdparanoia, find the offset and compare every sample.
pub fn verify_with(
    tools: &Tools,
    job: &VerifyJob,
    progress: &BurnProgress,
) -> Result<VerifyOutcome, String> {
    let exe = tools
        .cdparanoia
        .as_ref()
        .ok_or("install cdparanoia to verify")?;
    let disc = &job.disc;
    if disc.tracks.is_empty() {
        return Err("the disc has no tracks".into());
    }
    let sps = SAMPLES_PER_SECTOR as u64;
    let img_len = std::fs::metadata(&job.image)
        .map_err(|e| format!("cannot read the image: {e}"))?
        .len();
    if img_len != cd::sector_to_byte(disc.total_sectors) {
        return Err("the image does not match the disc layout".into());
    }
    progress.update(|p| {
        *p = Progress {
            stage: "Reading the disc's table of contents".into(),
            ..Default::default()
        }
    });
    // The disc in the drive must be this album.
    let mut q = Command::new(exe);
    q.args(["-d", &job.device, "-Q"]);
    let (_, text) = run_query(q)?;
    let toc = parse_paranoia_toc(&text);
    if toc.is_empty() {
        let why = text
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("no audio tracks");
        return Err(format!("cdparanoia cannot read the disc: {why}"));
    }
    if toc.len() != disc.tracks.len() {
        return Err(format!(
            "the disc in the drive has {} audio tracks, the album {}",
            toc.len(),
            disc.tracks.len()
        ));
    }
    for (i, (pt, t)) in toc.iter().zip(&disc.tracks).enumerate() {
        if pt.begin + FIRST_PREGAP != t.start {
            return Err(format!(
                "track {} starts at {} on the disc and at {} in the album: a different disc?",
                i + 1,
                cd::format_msf(pt.begin + FIRST_PREGAP),
                cd::format_msf(t.start)
            ));
        }
    }
    std::fs::create_dir_all(&job.work_dir).map_err(|e| e.to_string())?;
    let stamp = std::process::id();
    let main_path = job.work_dir.join(format!("verify-{stamp}.raw"));
    let _main_guard = TempFile(main_path.clone());
    let first = disc.tracks[0].start;
    let want_hidden = job.hidden_track && first > FIRST_PREGAP;
    let main_end = if want_hidden { 0.9 } else { 0.97 };
    progress.update(|p| p.stage = "Reading the disc".into());
    paranoia_read(
        tools,
        job,
        "1-",
        &main_path,
        cd::sector_to_byte(disc.total_sectors - first),
        progress,
        (0.02, main_end),
    )?;
    progress.update(|p| p.stage = "Comparing with the image".into());
    let main = compare(
        &job.image,
        disc,
        &main_path,
        first as u64 * sps,
        disc.total_sectors as u64 * sps,
        job.max_offset,
    )?;
    drop(_main_guard);
    let mut note = None;
    let hidden = if want_hidden {
        let hp = job.work_dir.join(format!("verify-{stamp}-hidden.raw"));
        let _g = TempFile(hp.clone());
        progress.update(|p| p.stage = "Reading the hidden track".into());
        match paranoia_read(
            tools,
            job,
            "0",
            &hp,
            cd::sector_to_byte(first - FIRST_PREGAP),
            progress,
            (main_end, 0.99),
        ) {
            Ok(()) => {
                // Compare at the offset found on the main read.
                let c = compare_at(
                    &job.image,
                    disc,
                    &hp,
                    FIRST_PREGAP as u64 * sps,
                    first as u64 * sps,
                    main.offset.unwrap_or(0),
                )?;
                Some(c)
            }
            Err(e) => {
                if progress.cancelled() {
                    return Err(e);
                }
                note = Some(format!(
                    "Hidden track not verified: this drive could not read before track 1 ({e})"
                ));
                None
            }
        }
    } else {
        None
    };
    let mut outcome = summarize(disc, &main, hidden.as_ref());
    if let Some(n) = note {
        outcome.details.push(n);
    }
    progress.update(|p| {
        p.fraction = 1.0;
        p.done = true;
        p.stage = if outcome.exact {
            "Verified: bit exact".into()
        } else {
            "Verify found differences".into()
        };
    });
    Ok(outcome)
}

const _: () = assert!(BYTES_PER_SECTOR == SAMPLES_PER_SECTOR * 4);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cd::CdTrack;
    use std::sync::atomic::AtomicU64;

    // ---------------------------------------------------------- fixtures

    /// othala's drive (Debian 13), read on 2026-12-01: a DVD-ROM reader
    /// that cannot write.
    const OTHALA_CDROM_INFO: &str = "CD-ROM information, Id: cdrom.c 3.20 2003/12/17

drive name:\t\tsr0
drive speed:\t\t24
drive # of slots:\t1
Can close tray:\t\t1
Can open tray:\t\t1
Can lock tray:\t\t1
Can change speed:\t1
Can select disk:\t0
Can read multisession:\t1
Can read MCN:\t\t1
Reports media changed:\t1
Can play audio:\t\t1
Can write CD-R:\t\t0
Can write CD-RW:\t0
Can read DVD:\t\t1
Can write DVD-R:\t0
Can write DVD-RAM:\t0
Can read MRW:\t\t0
Can write MRW:\t\t0
Can write RAM:\t\t0

";

    /// Two drives, a burner and a reader, in the kernel's column layout.
    const TWO_DRIVES_INFO: &str = "CD-ROM information, Id: cdrom.c 3.20 2003/12/17

drive name:\t\tsr1\tsr0
drive speed:\t\t48\t24
drive # of slots:\t1\t1
Can close tray:\t\t1\t1
Can open tray:\t\t1\t1
Can read MCN:\t\t1\t1
Can play audio:\t\t1\t1
Can write CD-R:\t\t1\t0
Can write CD-RW:\t1\t0
Can read DVD:\t\t1\t1
";

    /// `cdrdao disk-info` with a blank CD-R (the layout of showDiskInfo in
    /// cdrdao 1.2.5's main.cc; log lines go to stderr, the table to stdout).
    const DISK_INFO_BLANK: &str = "Cdrdao version 1.2.5 - (C) Andreas Mueller <andreas@daneb.de>
/dev/sr1: HL-DT-ST DVDRAM GH24NSD1\tRev: LG00
Using driver: Generic SCSI-3/MMC - Version 2.0 (options 0x0000)

That data below may not reflect the real status of the inserted medium
if a simulation run was performed before. Reload the medium in this case.

CD-RW                : no
Total Capacity       : 79:59:74 (359849 blocks, 702/702 MB)
CD-R medium          : Ritek Co.
                       Short Strategy Type, e.g. Phthalocyanine
Recording Speed      : 4X - 48X
CD-R empty           : yes
";

    const DISK_INFO_CLOSED: &str = "Cdrdao version 1.2.5 - (C) Andreas Mueller <andreas@daneb.de>
/dev/sr1: HL-DT-ST DVDRAM GH24NSD1\tRev: LG00
Using driver: Generic SCSI-3/MMC - Version 2.0 (options 0x0000)

That data below may not reflect the real status of the inserted medium
if a simulation run was performed before. Reload the medium in this case.

CD-RW                : n/a
Total Capacity       : n/a
CD-R medium          : n/a
Recording Speed      : n/a
CD-R empty           : no
Toc Type             : CD-DA or CD-ROM
Sessions             : 1
Last Track           : 11
Appendable           : no
";

    const DISK_INFO_APPENDABLE: &str = "CD-RW                : yes
Total Capacity       : 79:59:74 (359849 blocks, 702/702 MB)
CD-R medium          : CMC Magnetics Corporation
                       Long Strategy Type, e.g. Cyanine
Recording Speed      : 4X - 10X
CD-R empty           : no
Toc Type             : CD-DA or CD-ROM
Sessions             : 1
Last Track           : 1
Appendable           : yes
Start of last session: 0 (00:02:00)
Start of new session : 22054 (04:56:04)
Remaining Capacity   : 74:50:20 (336770 blocks, 657/657 MB)
";

    const DISK_INFO_EMPTY_DRIVE: &str =
        "Cdrdao version 1.2.5 - (C) Andreas Mueller <andreas@daneb.de>
/dev/sr1: HL-DT-ST DVDRAM GH24NSD1\tRev: LG00
WARNING: Unit not ready, still trying...
WARNING: Unit not ready, still trying...
ERROR: Unit not ready, giving up.
ERROR: Cannot setup device /dev/sr1.
";

    const SCANBUS: &str = "Cdrdao version 1.2.5 - (C) Andreas Mueller <andreas@daneb.de>
/dev/sr0 : hp HLDS , DVDROM DUD1N    , MDM4
/dev/sr1 : HL-DT-ST, DVDRAM GH24NSD1, LG00
";

    const PARANOIA_Q: &str = "cdparanoia III release 10.2 (September 11, 2008)

 

Table of contents (audio tracks only):
track        length               begin        copy pre ch
===========================================================
  1.    16503 [03:40.03]        0 [00:00.00]    no   no  2
  2.    20322 [04:30.72]    16503 [03:40.03]    no   no  2
  3.     9900 [02:12.00]    36825 [08:11.00]   OK   yes  2
TOTAL   46725 [10:23.00]    (audio only)
 
";

    // ---------------------------------------------------------- helpers

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            static N: AtomicU64 = AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!(
                "nirumasterlab-burn-{tag}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
        fn path(&self, n: &str) -> PathBuf {
            self.0.join(n)
        }
        fn script(&self, name: &str, body: &str) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;
            let p = self.path(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn track(pregap_start: u32, start: u32) -> CdTrack {
        CdTrack {
            pregap_start,
            start,
            ..Default::default()
        }
    }

    /// UPC, CD-Text with Swedish letters, ISRCs, the 2 s first pregap, a 4 s
    /// pregap with audio before track 2 and an index 2 in track 3.
    fn disc_a() -> Disc {
        let mut t1 = track(0, 150);
        t1.title = "\u{d6}dets V\u{e4}g".into();
        t1.performer = "Svart\u{e5}".into();
        t1.isrc = "SEXYZ2600001".into();
        let mut t2 = track(900, 1200);
        t2.title = "\u{c5}ska \"live\" \\ 2".into();
        t2.performer = "Svart\u{e5}".into();
        t2.isrc = "SEXYZ2600002".into();
        t2.copy_permitted = true;
        let mut t3 = track(1800, 1800);
        t3.title = "Slut \u{e9} \u{a9}".into();
        t3.performer = "Svart\u{e5} & K\u{f6}ren".into();
        t3.composer = "Anna \u{d6}st".into();
        t3.indexes = vec![1800 + 375];
        Disc {
            upc_ean: "0036000291452".into(),
            title: "M\u{f6}rkrets Tid".into(),
            performer: "Svart\u{e5}".into(),
            genre: "Metal".into(),
            tracks: vec![t1, t2, t3],
            total_sectors: 2700,
            ..Default::default()
        }
    }

    /// A hidden track: track 1 index 1 at 00:12:00, ten seconds of audio
    /// after the 2 s of silence; no text, no codes.
    fn disc_b() -> Disc {
        Disc {
            tracks: vec![track(0, 900), track(1500, 1650)],
            total_sectors: 2250,
            ..Default::default()
        }
    }

    // ---------------------------------------------------------- parsers

    #[test]
    fn versions() {
        assert_eq!(
            parse_version("Cdrdao version 1.2.5 - (C) Andreas Mueller <andreas@daneb.de>"),
            "1.2.5"
        );
        assert_eq!(
            parse_version("cdparanoia III release 10.2 (September 11, 2008)"),
            "10.2"
        );
        assert_eq!(parse_version("icedax 1.1.11"), "1.1.11");
        assert_eq!(
            parse_version("cdda2wav 3.02a09 2020/09/26 (x86_64-unknown-linux-gnu)"),
            "3.02a09"
        );
        assert_eq!(parse_version("no version here"), "");
    }

    #[test]
    fn cdrom_info_and_sysfs() {
        let one = parse_cdrom_info(OTHALA_CDROM_INFO);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].0, "sr0");
        assert!(one[0].1.contains(&("Can write CD-R".to_string(), false)));
        assert!(one[0].1.contains(&("Can play audio".to_string(), true)));

        let tmp = Tmp::new("sys");
        for (n, v, m, r) in [
            ("sr0", "hp HLDS ", "DVDROM DUD1N    ", "MDM4"),
            ("sr1", "HL-DT-ST", "DVDRAM GH24NSD1 ", "LG00"),
        ] {
            let d = tmp.path(n).join("device");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("vendor"), format!("{v}\n")).unwrap();
            std::fs::write(d.join("model"), format!("{m}\n")).unwrap();
            std::fs::write(d.join("rev"), format!("{r}\n")).unwrap();
        }
        std::fs::create_dir_all(tmp.path("sda")).unwrap();
        let drives = list_drives_in(&tmp.0, TWO_DRIVES_INFO);
        assert_eq!(drives.len(), 2);
        assert_eq!(drives[0].name, "sr0");
        assert_eq!(drives[0].vendor, "hp HLDS");
        assert_eq!(drives[0].model, "DVDROM DUD1N");
        assert!(!drives[0].can_write_cd_r);
        assert_eq!(drives[1].device, "/dev/sr1");
        assert!(drives[1].can_write_cd_r && drives[1].can_write_cd_rw);
        assert_eq!(drives[1].label(), "HL-DT-ST DVDRAM GH24NSD1 (/dev/sr1)");
        // othala's table alone: one reader.
        let d = list_drives_in(&tmp.0, OTHALA_CDROM_INFO);
        assert!(d.iter().all(|d| !d.can_write_cd_r));
    }

    #[test]
    fn scanbus_lines() {
        let s = parse_scanbus(SCANBUS);
        assert_eq!(s.len(), 2);
        assert_eq!(
            s[1],
            ScanEntry {
                device: "/dev/sr1".into(),
                vendor: "HL-DT-ST".into(),
                model: "DVDRAM GH24NSD1".into(),
                revision: "LG00".into()
            }
        );
        assert_eq!(s[0].vendor, "hp HLDS");
        let ata = parse_scanbus("ATA:1,0,0            HL-DT-ST, DVDRAM GH24NSD1, LG00\n");
        assert_eq!(ata[0].device, "ATA:1,0,0");
        assert_eq!(ata[0].model, "DVDRAM GH24NSD1");
    }

    #[test]
    fn disk_info_states() {
        let b = parse_disk_info(DISK_INFO_BLANK);
        assert_eq!(b.state, MediaState::Blank);
        assert_eq!(b.rewritable, Some(false));
        assert_eq!(b.capacity_sectors, Some(359849));
        assert_eq!(b.medium, "Ritek Co.");
        assert_eq!(b.speeds, "4X - 48X");
        assert_eq!(b.describe(), "Blank CD-R, 79:57 free");

        let c = parse_disk_info(DISK_INFO_CLOSED);
        assert_eq!(c.state, MediaState::Closed);
        assert_eq!(c.last_track, Some(11));
        assert_eq!(c.sessions, Some(1));
        assert_eq!(c.toc_type, "CD-DA or CD-ROM");
        assert!(c.describe().starts_with("Closed disc"));

        let a = parse_disk_info(DISK_INFO_APPENDABLE);
        assert_eq!(a.state, MediaState::Appendable);
        assert_eq!(a.rewritable, Some(true));
        assert_eq!(a.remaining_sectors, Some(336770));

        let n = parse_disk_info(DISK_INFO_EMPTY_DRIVE);
        assert_eq!(n.state, MediaState::NoDisc);
        assert_eq!(n.describe(), "No disc");

        let u = parse_disk_info("ERROR: Cannot open SCSI device '/dev/sr9': No such file\n");
        assert_eq!(u.state, MediaState::Unknown);
        assert!(u.message.contains("Cannot open"));
    }

    #[test]
    fn paranoia_table() {
        let t = parse_paranoia_toc(PARANOIA_Q);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].begin, 0);
        assert_eq!(t[1].begin, 16503);
        assert_eq!(t[1].length, 20322);
        assert!(t[2].copy && t[2].pre_emphasis);
        assert!(!t[0].copy);
    }

    #[test]
    fn cdrdao_progress_lines() {
        let mut p = Progress::default();
        for l in [
            "Cdrdao version 1.2.5 - (C) Andreas Mueller <andreas@daneb.de>",
            "Starting write simulation at speed 8...",
            "Executing power calibration...",
            "Writing lead-in and gap...",
        ] {
            assert_eq!(parse_cdrdao_line(l, &mut p), None);
        }
        assert_eq!(p.stage, "Writing the lead-in");
        parse_cdrdao_line("Writing track 03 (mode AUDIO/AUDIO )...", &mut p);
        assert_eq!(p.track, 3);
        assert_eq!(p.stage, "Writing track 3");
        parse_cdrdao_line("Wrote 325 of 650 MB (Buffers 100%  97%).", &mut p);
        assert_eq!((p.mb_done, p.mb_total), (325, 650));
        assert_eq!((p.buffer, p.drive_buffer), (Some(100), Some(97)));
        assert!((p.fraction - 0.5).abs() < 0.01, "{}", p.fraction);
        parse_cdrdao_line("Wrote 650 of 650 MB (Buffer  88%).", &mut p);
        assert_eq!((p.buffer, p.drive_buffer), (Some(88), None));
        parse_cdrdao_line("Flushing cache...", &mut p);
        assert_eq!(p.stage, "Writing the lead-out");
        parse_cdrdao_line("Writing finished successfully.", &mut p);
        assert!(p.done && p.fraction == 1.0);
        assert!(
            parse_cdrdao_line("Please insert a recordable medium and hit enter.", &mut p).is_some()
        );
    }

    // ---------------------------------------------------------- TOC

    #[test]
    fn toc_golden_disc_a() {
        let toc = toc_text(&disc_a(), Path::new("/x/Album \u{e5}/disc.bin"));
        let want = r#"// cdrdao TOC written by NIRUMASTERLAB
// The image is 16-bit little-endian PCM, hence SWAP on every FILE.
CD_DA

CATALOG "0036000291452"

CD_TEXT {
  LANGUAGE_MAP {
    0 : EN
  }
  LANGUAGE 0 {
    TITLE "M\366rkrets Tid"
    PERFORMER "Svart\345"
    COMPOSER ""
    GENRE { 0, 1, 77, 101, 116, 97, 108, 0 }
    UPC_EAN "0036000291452"
  }
}

// Track 1
TRACK AUDIO
NO COPY
NO PRE_EMPHASIS
TWO_CHANNEL_AUDIO
ISRC "SEXYZ2600001"
CD_TEXT {
  LANGUAGE 0 {
    TITLE "\326dets V\344g"
    PERFORMER "Svart\345"
    COMPOSER ""
    ISRC "SEXYZ2600001"
  }
}
FILE "/x/Album \303\245/disc.bin" SWAP 88200 441000

// Track 2
TRACK AUDIO
COPY
NO PRE_EMPHASIS
TWO_CHANNEL_AUDIO
ISRC "SEXYZ2600002"
CD_TEXT {
  LANGUAGE 0 {
    TITLE "\305ska \"live\" \134 2"
    PERFORMER "Svart\345"
    COMPOSER ""
    ISRC "SEXYZ2600002"
  }
}
FILE "/x/Album \303\245/disc.bin" SWAP 529200 529200
START 00:04:00

// Track 3
TRACK AUDIO
NO COPY
NO PRE_EMPHASIS
TWO_CHANNEL_AUDIO
CD_TEXT {
  LANGUAGE 0 {
    TITLE "Slut \351 \251"
    PERFORMER "Svart\345 & K\366ren"
    COMPOSER "Anna \326st"
    ISRC ""
  }
}
FILE "/x/Album \303\245/disc.bin" SWAP 1058400 529200
INDEX 00:05:00
"#;
        assert_eq!(toc, want);
        assert!(toc.is_ascii());
    }

    #[test]
    fn toc_golden_hidden_track() {
        let toc = toc_text(&disc_b(), Path::new("/m/disc.bin"));
        let want = "// cdrdao TOC written by NIRUMASTERLAB
// The image is 16-bit little-endian PCM, hence SWAP on every FILE.
CD_DA

// Track 1
TRACK AUDIO
NO COPY
NO PRE_EMPHASIS
TWO_CHANNEL_AUDIO
FILE \"/m/disc.bin\" SWAP 88200 793800
START 00:10:00

// Track 2
TRACK AUDIO
NO COPY
NO PRE_EMPHASIS
TWO_CHANNEL_AUDIO
FILE \"/m/disc.bin\" SWAP 882000 441000
START 00:02:00
";
        assert_eq!(toc, want);
    }

    #[test]
    fn toc_lengths_cover_the_image() {
        // Every sector after the first 150 is in exactly one FILE range.
        for d in [disc_a(), disc_b()] {
            let toc = toc_text(&d, Path::new("/i.bin"));
            let mut pos = 150 * 588u64;
            for l in toc.lines().filter(|l| l.starts_with("FILE")) {
                let w: Vec<&str> = l.split_whitespace().collect();
                let (s, n): (u64, u64) = (w[3].parse().unwrap(), w[4].parse().unwrap());
                assert_eq!(s, pos);
                assert!(n > 0);
                pos += n;
            }
            assert_eq!(pos, d.total_sectors as u64 * 588);
        }
    }

    #[test]
    fn toc_escapes() {
        assert_eq!(toc_text_literal("a\"b\\c"), "\"a\\\"b\\134c\"");
        assert_eq!(
            toc_text_literal("\u{e5}\u{e4}\u{f6}"),
            "\"\\345\\344\\366\""
        );
        // Outside Latin-1 and control characters cannot reach the TOC.
        assert_eq!(toc_text_literal("\u{2117} x\ty\n"), "\"? x y \"");
        assert_eq!(toc_text_literal("\u{80}"), "\"?\"");
    }

    #[test]
    fn write_toc_checks_the_image() {
        let tmp = Tmp::new("toc");
        let img = tmp.path("disc.bin");
        let d = disc_b();
        std::fs::write(&img, vec![0u8; 100]).unwrap();
        assert!(write_toc(&d, &img, &tmp.path("disc.toc")).is_err());
        std::fs::write(&img, vec![0u8; d.total_sectors as usize * 2352]).unwrap();
        write_toc(&d, &img, &tmp.path("disc.toc")).unwrap();
        let t = std::fs::read_to_string(tmp.path("disc.toc")).unwrap();
        let abs = std::fs::canonicalize(&img).unwrap();
        assert!(t.contains(&format!("FILE \"{}\" SWAP 88200", abs.display())));
    }

    // ---------------------------------------------------------- tools

    const FAKE_CDRDAO_HEAD: &str = r#"echo "$@" > "$(dirname "$0")/args.txt"
case "$1" in
  write|simulate) ;;
  *) echo "Cdrdao version 1.2.5 - (C) Andreas Mueller <andreas@daneb.de>" >&2
     echo "Usage: cdrdao <command> [options] [toc-file]" >&2
     exit 1 ;;
esac
"#;

    fn fake_tools(tmp: &Tmp, cdrdao_body: &str) -> Tools {
        tmp.script("cdrdao", &format!("{FAKE_CDRDAO_HEAD}{cdrdao_body}"));
        tmp.script(
            "cdparanoia",
            "echo 'cdparanoia III release 10.2 (September 11, 2008)' >&2\nexit 0\n",
        );
        Tools::find_in(std::slice::from_ref(&tmp.0))
    }

    #[test]
    fn tool_discovery_and_status() {
        let tmp = Tmp::new("tools");
        let t = fake_tools(&tmp, "exit 0\n");
        assert_eq!(t.cdrdao_version, "1.2.5");
        assert_eq!(t.cdparanoia_version, "10.2");
        assert_eq!(t.status_line(), "cdrdao 1.2.5, cdparanoia 10.2");
        let none = Tools::find_in(&[tmp.path("nothing")]);
        assert_eq!(
            none.status_line(),
            "install cdrdao to burn, install cdparanoia to verify"
        );
        // A plain file without the executable bit is not a tool.
        std::fs::write(tmp.path("plain"), "x").unwrap();
        assert!(find_exe("plain", std::slice::from_ref(&tmp.0)).is_none());
    }

    #[test]
    fn burn_arguments() {
        let tmp = Tmp::new("args");
        let toc = tmp.path("disc.toc");
        std::fs::write(&toc, toc_text(&disc_a(), Path::new("/i.bin"))).unwrap();
        let mut t = Tools {
            cdrdao: Some(PathBuf::from("/bin/true")),
            cdrdao_version: "1.2.5".into(),
            ..Default::default()
        };
        let mut job = BurnJob::new("/dev/sr1", &toc);
        let a = burn_args(&t, &job);
        let toc_s = toc.to_string_lossy().into_owned();
        assert_eq!(
            a,
            [
                "write",
                "--device",
                "/dev/sr1",
                "-n",
                "--buffers",
                "64",
                toc_s.as_str()
            ]
        );
        job.simulate = true;
        job.speed = Some(8);
        job.eject = true;
        job.buffers = Some(4);
        let a = burn_args(&t, &job);
        assert_eq!(
            a,
            [
                "simulate",
                "--device",
                "/dev/sr1",
                "--speed",
                "8",
                "-n",
                "--buffers",
                "10",
                "--eject",
                toc_s.as_str()
            ]
        );
        // An old cdrdao needs the CD-Text option flag.
        t.cdrdao_version = "1.2.4".into();
        job.eject = false;
        assert!(burn_args(&t, &job)
            .windows(2)
            .any(|w| w[0] == "--driver" && w[1] == "generic-mmc:0x10"));
        job.driver = Some("generic-mmc-raw".into());
        assert!(burn_args(&t, &job)
            .windows(2)
            .any(|w| w[0] == "--driver" && w[1] == "generic-mmc-raw"));
    }

    const FAKE_WRITE_OK: &str = r#"cat >&2 <<'X'
Cdrdao version 1.2.5 - (C) Andreas Mueller <andreas@daneb.de>
/dev/sr1: HL-DT-ST DVDRAM GH24NSD1	Rev: LG00
Using driver: Generic SCSI-3/MMC - Version 2.0 (options 0x0000)

Starting write simulation at speed 8...
Process can be aborted with QUIT signal (usually CTRL-\).
Turning BURN-Proof on
Executing power calibration...
Power calibration successful.
Writing lead-in and gap...
Writing track 01 (mode AUDIO/AUDIO )...
X
printf 'Wrote 1 of 3 MB (Buffers 100%%  97%%).\r' >&2
echo 'Writing track 02 (mode AUDIO/AUDIO )...' >&2
printf 'Wrote 2 of 3 MB (Buffers 100%%  98%%).\r' >&2
printf 'Wrote 3 of 3 MB (Buffers 100%%  99%%).\r' >&2
echo 'Wrote 2250 blocks. Buffer fill min 87%/max 100%.' >&2
echo 'Flushing cache...' >&2
echo 'Simulation finished successfully.' >&2
exit 0
"#;

    #[test]
    fn burn_simulated_with_a_fake_cdrdao() {
        let tmp = Tmp::new("burn");
        let tools = fake_tools(&tmp, FAKE_WRITE_OK);
        let toc = tmp.path("disc.toc");
        std::fs::write(&toc, toc_text(&disc_b(), Path::new("/i.bin"))).unwrap();
        let mut job = BurnJob::new("/dev/sr1", &toc);
        job.simulate = true;
        job.speed = Some(8);
        let p = BurnProgress::new();
        let out = burn_with(&tools, &job, &p).unwrap();
        assert!(out.simulated);
        assert_eq!(
            out.summary,
            "Wrote 2250 blocks. Buffer fill min 87%/max 100%."
        );
        let g = p.get();
        assert!(g.done && g.fraction == 1.0);
        assert_eq!(g.track, 2);
        assert_eq!((g.mb_done, g.mb_total), (3, 3));
        assert_eq!(g.stage, "Simulation finished");
        let args = std::fs::read_to_string(tmp.path("args.txt")).unwrap();
        assert!(args.starts_with("simulate --device /dev/sr1 --speed 8 -n --buffers 64 "));
        assert!(!args.contains("eject"));
    }

    #[test]
    fn burn_failure_reports_cdrdao_error() {
        let tmp = Tmp::new("fail");
        let tools = fake_tools(
            &tmp,
            "echo 'Writing track 01 (mode AUDIO/AUDIO )...' >&2\n\
             echo 'ERROR: Write data failed.' >&2\n\
             echo 'ERROR: Writing failed.' >&2\nexit 1\n",
        );
        let toc = tmp.path("disc.toc");
        std::fs::write(&toc, "CD_DA\n").unwrap();
        let p = BurnProgress::new();
        let e = burn_with(&tools, &BurnJob::new("/dev/sr1", &toc), &p).unwrap_err();
        assert_eq!(e, "cdrdao: Write data failed.");
        assert_eq!(p.get().stage, "Failed");
        // A missing TOC and a missing tool are clear errors.
        let e = burn_with(&tools, &BurnJob::new("/dev/sr1", &tmp.path("no.toc")), &p);
        assert!(e.unwrap_err().contains("no TOC file"));
        let e = burn_with(&Tools::default(), &BurnJob::new("/dev/sr1", &toc), &p);
        assert_eq!(e.unwrap_err(), "install cdrdao to burn");
    }

    #[test]
    fn burn_stops_when_cdrdao_waits_for_a_disc() {
        let tmp = Tmp::new("insert");
        let tools = fake_tools(
            &tmp,
            "echo 'Medium in recorder device is not empty and not appendable.'\n\
             echo 'Please insert a recordable medium and hit enter.'\n\
             while :; do (trap '' QUIT; exec sleep 0.05); done\n",
        );
        let toc = tmp.path("disc.toc");
        std::fs::write(&toc, "CD_DA\n").unwrap();
        let p = BurnProgress::new();
        let e = burn_with(&tools, &BurnJob::new("/dev/sr1", &toc), &p).unwrap_err();
        assert!(e.contains("insert a blank CD-R"), "{e}");
    }

    #[test]
    fn burn_cancel_stops_the_process_group() {
        let tmp = Tmp::new("cancel");
        let tools = fake_tools(
            &tmp,
            "trap 'echo \"WARNING: Writing/simulation/read-test aborted on user request.\" >&2; exit 1' QUIT\n\
             echo 'Writing track 01 (mode AUDIO/AUDIO )...' >&2\n\
             while :; do (trap '' QUIT; exec sleep 0.05); done\n",
        );
        let toc = tmp.path("disc.toc");
        std::fs::write(&toc, "CD_DA\n").unwrap();
        let p = std::sync::Arc::new(BurnProgress::new());
        let p2 = p.clone();
        let job = BurnJob::new("/dev/sr1", &toc);
        let h = std::thread::spawn(move || burn_with(&tools, &job, &p2));
        let t0 = Instant::now();
        while p.get().track != 1 {
            assert!(t0.elapsed() < Duration::from_secs(20), "no progress");
            std::thread::sleep(Duration::from_millis(10));
        }
        p.cancel();
        let r = h.join().unwrap();
        assert_eq!(
            r.unwrap_err(),
            "the burn was cancelled: the disc is not usable"
        );
        assert_eq!(p.get().stage, "Cancelled");
    }

    // ---------------------------------------------------------- verify

    /// Noise for the disc's audio (silence in the first 150 sectors), and the
    /// image file.
    fn make_image(tmp: &Tmp, d: &Disc) -> (PathBuf, Vec<[u8; 4]>) {
        let n = d.total_sectors as usize * 588;
        let mut x: u32 = 0x1234_5678;
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            if i < 150 * 588 {
                v.push([0; 4]);
            } else {
                v.push(x.to_le_bytes());
            }
        }
        let p = tmp.path("disc.bin");
        std::fs::write(&p, v.concat()).unwrap();
        (p, v)
    }

    /// What a drive with correction `n` reads from absolute sample `base`
    /// for `len` samples (zeros outside the disc).
    fn read_back(img: &[[u8; 4]], base: i64, len: usize, n: i64) -> Vec<u8> {
        (0..len as i64)
            .flat_map(|k| {
                let i = base + k - n;
                if i >= 0 && (i as usize) < img.len() {
                    img[i as usize]
                } else {
                    [0; 4]
                }
            })
            .collect()
    }

    fn paranoia_toc_for(d: &Disc) -> String {
        let mut s = String::from(
            "cdparanoia III release 10.2 (September 11, 2008)\n\nTable of contents (audio tracks only):\n\
             track        length               begin        copy pre ch\n\
             ===========================================================\n",
        );
        for (i, t) in d.tracks.iter().enumerate() {
            let next = d
                .tracks
                .get(i + 1)
                .map(|n| n.start)
                .unwrap_or(d.total_sectors);
            s.push_str(&format!(
                "{:3}.    {} [00:00.00]    {} [00:00.00]    no   no  2\n",
                i + 1,
                next - t.start,
                t.start - 150
            ));
        }
        s
    }

    fn fake_paranoia(tmp: &Tmp, d: &Disc) -> Tools {
        std::fs::write(tmp.path("toc.txt"), paranoia_toc_for(d)).unwrap();
        tmp.script(
            "cdparanoia",
            r#"dir=$(dirname "$0")
echo "$@" >> "$dir/paranoia-args.txt"
case "$*" in
  *-V*) echo 'cdparanoia III release 10.2 (September 11, 2008)' >&2; exit 0 ;;
  *-Q*) cat "$dir/toc.txt" >&2; exit 0 ;;
esac
for a in "$@"; do span=$prev; prev=$a; done
out=$prev
if [ "$span" = "0" ]; then
  [ -f "$dir/hidden.raw" ] || { echo 'scsi_read error: sector=0 length=1 retry=0' >&2; exit 1; }
  cp "$dir/hidden.raw" "$out"
else
  cp "$dir/main.raw" "$out"
fi
echo 'Done.' >&2
"#,
        );
        Tools::find_in(std::slice::from_ref(&tmp.0))
    }

    fn verify_disc() -> Disc {
        // 3 tracks: 5 s, 6 s (2 s pregap with audio), 5 s with an index.
        let mut t3 = track(1350 + 600, 1350 + 600);
        t3.indexes = vec![1950 + 150];
        Disc {
            tracks: vec![track(0, 150), track(525, 675), t3],
            total_sectors: 1950 + 375,
            ..Default::default()
        }
    }

    fn run_verify(tmp: &Tmp, d: &Disc, img: &Path) -> Result<VerifyOutcome, String> {
        let tools = Tools::find_in(std::slice::from_ref(&tmp.0));
        let job = VerifyJob::new("/dev/sr1", img, d, &tmp.path("work"));
        let p = BurnProgress::new();
        let r = verify_with(&tools, &job, &p);
        if r.is_ok() {
            assert!(p.get().done);
        }
        r
    }

    #[test]
    fn verify_bit_exact_with_positive_and_negative_offsets() {
        let tmp = Tmp::new("verify");
        let d = verify_disc();
        let (img, v) = make_image(&tmp, &d);
        fake_paranoia(&tmp, &d);
        let base = 150 * 588i64;
        let len = (d.total_sectors as usize - 150) * 588;
        for n in [0i64, 6, 667, -1164, 4999] {
            std::fs::write(tmp.path("main.raw"), read_back(&v, base, len, n)).unwrap();
            let o = run_verify(&tmp, &d, &img).unwrap();
            assert!(o.exact, "offset {n}: {o:#?}");
            assert_eq!(o.offset, Some(n));
            assert_eq!(o.tracks.len(), 3);
            assert!(o.tracks.iter().all(|t| t.mismatched == 0));
            assert!(
                o.summary
                    .starts_with(&format!("Bit exact with a read offset of {n:+} samples")),
                "{}",
                o.summary
            );
        }
        // The read file was removed afterwards.
        let left: Vec<_> = std::fs::read_dir(tmp.path("work")).unwrap().collect();
        assert!(left.is_empty());
        let args = std::fs::read_to_string(tmp.path("paranoia-args.txt")).unwrap();
        assert!(args.contains("-d /dev/sr1 -Q"));
        assert!(args.contains("-d /dev/sr1 -r -- 1- "));
    }

    #[test]
    fn verify_finds_a_corrupted_sample() {
        let tmp = Tmp::new("corrupt");
        let d = verify_disc();
        let (img, v) = make_image(&tmp, &d);
        fake_paranoia(&tmp, &d);
        let base = 150 * 588i64;
        let n = 30i64;
        let len = (d.total_sectors as usize - 150) * 588;
        let mut r = read_back(&v, base, len, n);
        // One sample in track 2, 1 s after its index 1.
        let bad = 675u64 * 588 + 44100;
        let k = (bad as i64 - base + n) as usize * 4;
        r[k] ^= 0x01;
        std::fs::write(tmp.path("main.raw"), r).unwrap();
        let o = run_verify(&tmp, &d, &img).unwrap();
        assert!(!o.exact);
        assert_eq!(o.offset, Some(30));
        assert_eq!(o.tracks[0].mismatched, 0);
        assert_eq!(o.tracks[1].mismatched, 1);
        assert_eq!(o.tracks[1].first_mismatch, Some(bad));
        assert_eq!(o.tracks[2].mismatched, 0);
        assert!(o.summary.starts_with("NOT exact: 1 of "), "{}", o.summary);
        assert!(o.summary.contains("(tracks 2)"));
        assert!(
            o.details[0].starts_with("Track 2: 1 sample differ, the first at 0:01.000"),
            "{:?}",
            o.details
        );
    }

    #[test]
    fn verify_rejects_a_different_disc() {
        let tmp = Tmp::new("wrong");
        let d = verify_disc();
        let (img, _) = make_image(&tmp, &d);
        let mut other = d.clone();
        other.tracks.pop();
        other.total_sectors = 1950;
        fake_paranoia(&tmp, &other);
        let e = run_verify(&tmp, &d, &img).unwrap_err();
        assert_eq!(e, "the disc in the drive has 2 audio tracks, the album 3");
        let mut moved = d.clone();
        moved.tracks[1].start += 1;
        std::fs::write(tmp.path("toc.txt"), paranoia_toc_for(&moved)).unwrap();
        let e = run_verify(&tmp, &d, &img).unwrap_err();
        assert!(
            e.starts_with("track 2 starts at 00:09:01 on the disc"),
            "{e}"
        );
    }

    #[test]
    fn verify_without_a_match_says_so() {
        let tmp = Tmp::new("nomatch");
        let d = verify_disc();
        let (img, v) = make_image(&tmp, &d);
        fake_paranoia(&tmp, &d);
        // Another image entirely: reversed samples.
        let len = (d.total_sectors as usize - 150) * 588;
        let mut r = read_back(&v, 150 * 588, len, 0);
        r.reverse();
        std::fs::write(tmp.path("main.raw"), r).unwrap();
        let o = run_verify(&tmp, &d, &img).unwrap();
        assert!(!o.exact);
        assert_eq!(o.offset, None);
        assert!(o
            .summary
            .starts_with("NOT exact: the read data matches the image at no offset"));
    }

    #[test]
    fn verify_hidden_track() {
        let tmp = Tmp::new("hidden");
        let d = disc_b();
        let (img, v) = make_image(&tmp, &d);
        fake_paranoia(&tmp, &d);
        let n = -12i64;
        let first = d.tracks[0].start as i64 * 588;
        std::fs::write(
            tmp.path("main.raw"),
            read_back(
                &v,
                first,
                (d.total_sectors as usize) * 588 - first as usize,
                n,
            ),
        )
        .unwrap();
        // The drive cannot read before track 1: noted, not fatal.
        let o = run_verify(&tmp, &d, &img).unwrap();
        assert!(o.exact, "{o:#?}");
        assert!(o
            .details
            .iter()
            .any(|l| l.starts_with("Hidden track not verified")));
        // It can: the hidden track is compared too.
        let hl = (d.tracks[0].start as usize - 150) * 588;
        let mut h = read_back(&v, 150 * 588, hl, n);
        std::fs::write(tmp.path("hidden.raw"), &h).unwrap();
        let o = run_verify(&tmp, &d, &img).unwrap();
        assert!(o.exact, "{o:#?}");
        assert_eq!(o.tracks.len(), 3);
        assert_eq!(o.tracks[0].track, 0);
        // The drive delivers 12 samples late: the first 12 of the hidden
        // track are not in this read.
        assert_eq!(o.tracks[0].compared, hl as u64 - 12);
        assert!(o.details.is_empty(), "{:?}", o.details);
        // A bad sample in the hidden track.
        h[4 * 1000] ^= 0x80;
        std::fs::write(tmp.path("hidden.raw"), &h).unwrap();
        let o = run_verify(&tmp, &d, &img).unwrap();
        assert!(!o.exact);
        assert_eq!(o.tracks[0].mismatched, 1);
        assert_eq!(o.tracks[0].first_mismatch, Some(150 * 588 + 1000 + 12));
        assert!(o.details[0].starts_with("Hidden track: 1 sample differ"));
    }
}
