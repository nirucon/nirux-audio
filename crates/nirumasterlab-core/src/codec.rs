//! MP3 export through `lame` or `ffmpeg`, and the codec preview (an
//! encode and decode round trip for MP3 and AAC).
//!
//! External tools are run directly (never through a shell, so titles and
//! paths need no quoting), with standard input closed, standard error
//! captured for the error message, and a timeout. Temporary files live in
//! a private folder under `std::env::temp_dir()` that is removed again,
//! also on errors.
//!
//! Tags: both encoders are run without tags, and the ID3v2.3 tag is
//! written here and put in front of the audio. That way lame and ffmpeg
//! give identical tags, a cover of any size works (lame's `--ti` refuses
//! pictures over 128 KiB), and text never passes through a command line.
//! ID3v2.3 is used because it is what every player and car stereo reads
//! (v2.4 is still unknown to Windows Explorer and some hardware). Text is
//! ISO-8859-1 when it fits, else UTF-16 with a BOM. The encoders still
//! write their Xing/Info frame with the LAME encoder delay and padding,
//! so gapless players and our own decoder trim the edges exactly.
//!
//! Command lines (IN and OUT are absolute paths in the private folder or
//! the user's input):
//!
//! * lame 320 CBR: `lame --quiet --nohist --noreplaygain --preset insane -q 0 IN OUT`
//! * lame V0: `lame --quiet --nohist --noreplaygain -V 0 -q 0 IN OUT`
//! * ffmpeg: `ffmpeg -nostdin -hide_banner -v error -y -i file:IN -map 0:a:0
//!   -map_metadata -1 -c:a libmp3lame (-b:a 320k | -q:a 0) -compression_level 0
//!   [-ar 48000|44100] [-ac 2] -id3v2_version 0 -write_id3v1 0 -write_xing 1
//!   -f mp3 file:OUT` (`-compression_level 0` is lame's `-q 0`).
//! * AAC preview: `ffmpeg ... -c:a aac -b:a 256k -f ipod file:OUT.m4a`
//!   (libfdk_aac when the build has it). The MP4 edit list lets ffmpeg
//!   trim the AAC priming on decoding.
//!
//! lame is preferred for MP3 because it is the reference encoder and its
//! version is visible; ffmpeg's libmp3lame is the same encoder library.
//! lame reads 16 and 24-bit PCM WAV; a float or RF64 input is converted
//! to a temporary 24-bit WAV first (far below MP3's own noise floor;
//! samples over full scale clip there, as they would in any fixed-point
//! master).

use crate::decode::{self, ffmpeg_input};
use crate::wav::{self, SampleFormat};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// How long a version check may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// How long an encode or decode may take (hours of audio at slow speed).
const ENCODE_TIMEOUT: Duration = Duration::from_secs(1800);

// ------------------------------------------------------------------ tools

pub(crate) struct ToolOutput {
    pub stdout: Vec<u8>,
    /// The last few KiB of standard error.
    pub stderr: String,
    /// The tool exited with success.
    pub ok: bool,
    /// Standard output reached the limit and the tool was stopped.
    pub cut: bool,
}

/// Run a tool without a shell: stdin closed, stdout collected up to
/// `max_stdout` bytes (the tool is killed there), stderr kept for the
/// error message, killed after `timeout`.
pub(crate) fn run_tool(
    mut cmd: Command,
    max_stdout: u64,
    timeout: Duration,
) -> Result<ToolOutput, String> {
    let name = Path::new(cmd.get_program())
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tool".into());
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|_| format!("cannot start {name}"))?;
    let (Some(mut out), Some(mut err)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("cannot start {name}"));
    };
    let cut = Arc::new(AtomicBool::new(false));
    let cut2 = cut.clone();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = vec![0u8; 1 << 16];
        loop {
            match out.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = max_stdout.saturating_sub(buf.len() as u64) as usize;
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                    if n >= room {
                        cut2.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            }
        }
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut tail: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = err.read(&mut chunk) {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&chunk[..n]);
            if tail.len() > 8192 {
                tail.drain(..tail.len() - 8192);
            }
        }
        String::from_utf8_lossy(&tail).into_owned()
    });
    let start = Instant::now();
    let status = loop {
        if cut.load(Ordering::SeqCst) {
            let _ = child.kill();
            break child.wait().ok();
        }
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(_) => break None,
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_thread.join();
            let _ = err_thread.join();
            return Err(format!("{name} took too long"));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    let cut = cut.load(Ordering::SeqCst);
    Ok(ToolOutput {
        stdout,
        stderr,
        ok: !cut && status.map(|s| s.success()).unwrap_or(false),
        cut,
    })
}

/// The first line of `TOOL ARG`'s output, when it runs and succeeds.
fn version_text(tool: &str, arg: &str) -> Option<String> {
    let mut cmd = Command::new(tool);
    cmd.arg(arg);
    let out = run_tool(cmd, 1 << 16, CHECK_TIMEOUT).ok()?;
    if !out.ok {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The first token after "version " that starts with a digit.
fn version_number(text: &str) -> String {
    let line = text.lines().next().unwrap_or("");
    line.split("version ")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .map(|v| {
            // "6.1.1-3ubuntu5" becomes "6.1.1"; "n7.0" stays readable.
            v.split(['-', '+', '~']).next().unwrap_or(v).to_string()
        })
        .unwrap_or_default()
}

fn lame_version() -> &'static Option<String> {
    static V: OnceLock<Option<String>> = OnceLock::new();
    V.get_or_init(|| version_text("lame", "--version").map(|t| version_number(&t)))
}

fn ffmpeg_version() -> &'static Option<String> {
    static V: OnceLock<Option<String>> = OnceLock::new();
    V.get_or_init(|| version_text("ffmpeg", "-version").map(|t| version_number(&t)))
}

/// The encoder names ffmpeg lists.
fn ffmpeg_encoders() -> &'static Vec<String> {
    static E: OnceLock<Vec<String>> = OnceLock::new();
    E.get_or_init(|| {
        if !have_ffmpeg() {
            return Vec::new();
        }
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-hide_banner", "-encoders"]);
        let Ok(out) = run_tool(cmd, 1 << 20, CHECK_TIMEOUT) else {
            return Vec::new();
        };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let flags = w.next()?;
                // Encoder lines start with flags like "A....D".
                if flags.len() == 6 && flags.starts_with('A') {
                    w.next().map(str::to_string)
                } else {
                    None
                }
            })
            .collect()
    })
}

fn ffmpeg_has(encoder: &str) -> bool {
    ffmpeg_encoders().iter().any(|e| e == encoder)
}

/// Whether `lame` is on PATH (cached).
pub fn have_lame() -> bool {
    lame_version().is_some()
}

/// Whether `ffmpeg` is on PATH (cached).
pub fn have_ffmpeg() -> bool {
    ffmpeg_version().is_some()
}

/// Whether ffmpeg can encode MP3 (libmp3lame).
pub fn ffmpeg_has_mp3() -> bool {
    ffmpeg_has("libmp3lame")
}

/// Whether ffmpeg can encode AAC (its own encoder or libfdk_aac).
pub fn ffmpeg_has_aac() -> bool {
    ffmpeg_has("aac") || ffmpeg_has("libfdk_aac")
}

/// One line for the settings or about view, for example
/// "lame 3.100, ffmpeg 6.1.1 (mp3, aac)" or "no MP3 encoder: install lame".
pub fn status_line() -> String {
    let mut parts = Vec::new();
    if let Some(v) = lame_version() {
        parts.push(format!("lame {v}"));
    }
    if let Some(v) = ffmpeg_version() {
        let mut c = Vec::new();
        if ffmpeg_has_mp3() {
            c.push("mp3");
        }
        if ffmpeg_has_aac() {
            c.push("aac");
        }
        let c = if c.is_empty() {
            "no mp3 or aac".to_string()
        } else {
            c.join(", ")
        };
        parts.push(format!("ffmpeg {v} ({c})"));
    }
    if !have_lame() && !ffmpeg_has_mp3() {
        parts.push("no MP3 encoder: install lame".into());
    }
    parts.join(", ")
}

/// A private folder under the temp dir, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<TempDir, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        for _ in 0..100 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            let p = base.join(format!(
                "nirumasterlab-{}-{}-{nanos:08x}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                b.mode(0o700);
            }
            match b.create(&p) {
                Ok(()) => return Ok(TempDir(p)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("cannot make a temporary folder: {e}")),
            }
        }
        Err("cannot make a temporary folder".into())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The last meaningful line of a tool's error output.
fn tool_error(tool: &str, out: &ToolOutput) -> String {
    let line = out
        .stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("failed");
    let line: String = line.chars().take(200).collect();
    format!("{tool}: {line}")
}

fn abs(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

// ------------------------------------------------------------------ ID3

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mp3Mode {
    /// 320 kbit/s constant bit rate.
    Cbr320,
    /// Highest quality VBR (about 220 to 260 kbit/s).
    V0,
    /// 128 kbit/s constant bit rate (only for listening: what a low
    /// bit rate stream or an old download sounds like).
    Cbr128,
}

/// ID3 tags for an MP3. Empty strings and 0 are not written.
#[derive(Clone, Debug, Default)]
pub struct Id3 {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    /// YYYY or YYYY-MM-DD (the year is written).
    pub year: String,
    pub track: u32,
    pub track_total: u32,
    pub genre: String,
    pub comment: String,
    /// Checked and written in its 12 character form (TSRC).
    pub isrc: String,
    /// JPEG or PNG front cover.
    pub cover: Option<PathBuf>,
    /// 0.13, extended metadata (see `export` for the keys and why):
    /// TCOM, TEXT, TPUB, TCOP, TXXX:PRODUCEDNOTICE (the P line),
    /// TXXX:LABEL, TXXX:CATALOGNUMBER, TXXX:BARCODE, TXXX:ISWC and
    /// TXXX:ITUNESADVISORY = 1 for explicit. A `year` of YYYY-MM-DD also
    /// writes TDAT (DDMM), the ID3v2.3 form of a release date.
    pub composer: String,
    pub lyricist: String,
    pub publisher: String,
    pub copyright: String,
    pub p_line: String,
    pub label: String,
    pub catalog: String,
    pub barcode: String,
    pub iswc: String,
    pub explicit: bool,
}

fn text_body(s: &str) -> Vec<u8> {
    if s.chars().all(|c| (c as u32) < 256) {
        let mut b = vec![0u8];
        b.extend(s.chars().map(|c| c as u8));
        b
    } else {
        let mut b = vec![1u8, 0xff, 0xfe];
        for u in s.encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        b
    }
}

/// A TXXX body: the description and the value in one encoding.
fn txxx_body(desc: &str, value: &str) -> Vec<u8> {
    let latin = |s: &str| s.chars().all(|c| (c as u32) < 256);
    if latin(desc) && latin(value) {
        let mut b = vec![0u8];
        b.extend(desc.chars().map(|c| c as u8));
        b.push(0);
        b.extend(value.chars().map(|c| c as u8));
        b
    } else {
        let mut b = vec![1u8, 0xff, 0xfe];
        for u in desc.encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        b.extend_from_slice(&[0, 0, 0xff, 0xfe]);
        for u in value.encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        b
    }
}

fn frame(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(body);
}

/// An ID3v2.3 tag for the given tags; `encoder` goes into TSSE.
pub(crate) fn id3v2_tag(t: &Id3, encoder: &str) -> Result<Vec<u8>, String> {
    let mut f = Vec::new();
    let mut text = |id: &[u8; 4], v: &str| {
        let v = v.trim();
        if !v.is_empty() {
            frame(&mut f, id, &text_body(v));
        }
    };
    text(b"TIT2", &t.title);
    text(b"TPE1", &t.artist);
    text(b"TALB", &t.album);
    text(b"TPE2", &t.album_artist);
    let year: String = t.year.trim().chars().take(4).collect();
    if year.len() == 4 && year.chars().all(|c| c.is_ascii_digit()) {
        text(b"TYER", &year);
        // A full date: TDAT holds the day and month (DDMM).
        let d = t.year.trim().as_bytes();
        if d.len() == 10
            && d[4] == b'-'
            && d[7] == b'-'
            && d[5..7].iter().chain(&d[8..10]).all(u8::is_ascii_digit)
        {
            let ddmm = format!("{}{}", &t.year.trim()[8..10], &t.year.trim()[5..7]);
            text(b"TDAT", &ddmm);
        }
    } else if !t.year.trim().is_empty() {
        return Err(format!("the year must start with four digits: {}", t.year));
    }
    if t.track > 0 {
        let v = if t.track_total > 0 {
            format!("{}/{}", t.track, t.track_total)
        } else {
            t.track.to_string()
        };
        text(b"TRCK", &v);
    }
    text(b"TCON", &t.genre);
    if !t.isrc.trim().is_empty() {
        let code = wav::normalize_isrc(&t.isrc)
            .ok_or("the ISRC must look like CC-XXX-YY-NNNNN (for example SE-ABC-26-00001)")?;
        text(b"TSRC", &code);
    }
    text(b"TCOM", &t.composer);
    text(b"TEXT", &t.lyricist);
    text(b"TPUB", &t.publisher);
    text(b"TCOP", &t.copyright);
    text(b"TSSE", encoder);
    for (desc, v) in [
        ("PRODUCEDNOTICE", t.p_line.trim()),
        ("LABEL", t.label.trim()),
        ("CATALOGNUMBER", t.catalog.trim()),
        ("BARCODE", t.barcode.trim()),
        ("ISWC", t.iswc.trim()),
        ("ITUNESADVISORY", if t.explicit { "1" } else { "" }),
    ] {
        if !v.is_empty() {
            frame(&mut f, b"TXXX", &txxx_body(desc, v));
        }
    }
    if !t.comment.trim().is_empty() {
        // Encoding, language, empty description, text.
        let body = text_body(t.comment.trim());
        let mut c = vec![body[0]];
        c.extend_from_slice(b"eng");
        if body[0] == 1 {
            c.extend_from_slice(&[0xff, 0xfe, 0, 0]);
        } else {
            c.push(0);
        }
        c.extend_from_slice(&body[1..]);
        frame(&mut f, b"COMM", &c);
    }
    if let Some(p) = &t.cover {
        let img = std::fs::read(p).map_err(|e| format!("cannot read the cover: {e}"))?;
        let mime = if img.starts_with(&[0xff, 0xd8, 0xff]) {
            "image/jpeg"
        } else if img.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else {
            return Err("the cover must be a JPEG or PNG picture".into());
        };
        if img.len() > 16 << 20 {
            return Err("the cover is larger than 16 MiB".into());
        }
        let mut a = vec![0u8];
        a.extend_from_slice(mime.as_bytes());
        a.push(0);
        a.push(3); // front cover
        a.push(0); // empty description
        a.extend_from_slice(&img);
        frame(&mut f, b"APIC", &a);
    }
    // Room for taggers to edit without rewriting the file.
    let padding = 2048;
    let size = f.len() + padding;
    if size >= 1 << 28 {
        return Err("the tags are too large".into());
    }
    let mut tag = b"ID3\x03\x00\x00".to_vec();
    tag.extend_from_slice(&[
        (size >> 21) as u8 & 0x7f,
        (size >> 14) as u8 & 0x7f,
        (size >> 7) as u8 & 0x7f,
        size as u8 & 0x7f,
    ]);
    tag.extend_from_slice(&f);
    tag.resize(tag.len() + padding, 0);
    Ok(tag)
}

// ------------------------------------------------------------------ MP3

/// The rate an MP3 encoder takes: MPEG-1 rates as they are, anything else
/// resampled to 48 or 44.1 kHz (the family of the source rate).
fn mp3_rate(rate: u32) -> u32 {
    match rate {
        32_000 | 44_100 | 48_000 => rate,
        r if r % 11_025 == 0 => 44_100,
        _ => 48_000,
    }
}

/// Encode with lame into `out` (no tags). Gives the tool name.
fn lame_encode(input: &Path, out: &Path, mode: Mp3Mode) -> Result<String, String> {
    let mut cmd = Command::new("lame");
    cmd.args(["--quiet", "--nohist", "--noreplaygain"]);
    match mode {
        Mp3Mode::Cbr320 => cmd.args(["--preset", "insane", "-q", "0"]),
        Mp3Mode::V0 => cmd.args(["-V", "0", "-q", "0"]),
        Mp3Mode::Cbr128 => cmd.args(["-b", "128", "--cbr", "-q", "0"]),
    };
    cmd.arg(abs(input)).arg(abs(out));
    let r = run_tool(cmd, 1 << 16, ENCODE_TIMEOUT)?;
    if !r.ok {
        return Err(tool_error("lame", &r));
    }
    Ok(
        format!("lame {}", lame_version().as_deref().unwrap_or("").trim())
            .trim()
            .to_string(),
    )
}

/// Encode with ffmpeg's libmp3lame into `out` (no tags).
fn ffmpeg_mp3(
    input: &Path,
    out: &Path,
    mode: Mp3Mode,
    rate: u32,
    channels: u16,
) -> Result<String, String> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
        .arg(ffmpeg_input(input))
        .args(["-map", "0:a:0", "-map_metadata", "-1", "-c:a", "libmp3lame"]);
    match mode {
        Mp3Mode::Cbr320 => cmd.args(["-b:a", "320k"]),
        Mp3Mode::V0 => cmd.args(["-q:a", "0"]),
        Mp3Mode::Cbr128 => cmd.args(["-b:a", "128k"]),
    };
    cmd.args(["-compression_level", "0"]);
    if mp3_rate(rate) != rate {
        cmd.arg("-ar").arg(mp3_rate(rate).to_string());
    }
    if channels > 2 {
        cmd.args(["-ac", "2"]);
    }
    cmd.args([
        "-id3v2_version",
        "0",
        "-write_id3v1",
        "0",
        "-write_xing",
        "1",
        "-f",
        "mp3",
    ])
    .arg(out_arg(out));
    let r = run_tool(cmd, 1 << 16, ENCODE_TIMEOUT)?;
    if !r.ok {
        return Err(tool_error("ffmpeg", &r));
    }
    Ok(format!(
        "ffmpeg {} (libmp3lame)",
        ffmpeg_version().as_deref().unwrap_or("")
    ))
}

fn out_arg(p: &Path) -> OsString {
    let mut s = OsString::from("file:");
    s.push(abs(p).as_os_str());
    s
}

const NO_MP3: &str = "no MP3 encoder found: install lame, or ffmpeg built with libmp3lame";

/// Encode a WAV (16 or 24-bit, or 32-bit float) to MP3, with lame when it
/// is installed, else ffmpeg's libmp3lame, and put the ID3v2.3 tag in
/// front. Gives the tool used, for example "lame 3.100".
pub fn encode_mp3(wav: &Path, out: &Path, mode: Mp3Mode, tags: &Id3) -> Result<String, String> {
    let info = wav::read_info(wav)?;
    if info.frames == 0 {
        return Err("the WAV is empty".into());
    }
    // Check the tags (and read the cover) before the slow part.
    id3v2_tag(tags, "")?;
    let use_lame = have_lame();
    if !use_lame && !ffmpeg_has_mp3() {
        return Err(NO_MP3.into());
    }
    let tmp = TempDir::new()?;
    let mp3 = tmp.path("out.mp3");
    let tool = if use_lame {
        let plain_pcm =
            !info.float && !info.rf64 && matches!(info.bits, 16 | 24) && info.channels <= 2;
        let input = if plain_pcm {
            wav.to_path_buf()
        } else {
            let d = decode::decode_file(wav)?;
            let p = tmp.path("in24.wav");
            let refs: Vec<&[f32]> = d.channels.iter().map(|c| c.as_slice()).collect();
            wav::write_plain(&p, d.rate, &refs, SampleFormat::Int24)
                .map_err(|e| format!("cannot write a temporary file: {e}"))?;
            p
        };
        lame_encode(&input, &mp3, mode)?
    } else {
        ffmpeg_mp3(wav, &mp3, mode, info.rate, info.channels)?
    };
    let body = std::fs::read(&mp3).map_err(|e| format!("cannot read the encoded file: {e}"))?;
    let audio = &body[decode::id3_len(&body)..];
    if audio.is_empty() {
        return Err(format!("{tool} wrote no audio"));
    }
    let setting = match mode {
        Mp3Mode::Cbr320 => "320 kbit/s CBR",
        Mp3Mode::V0 => "V0",
        Mp3Mode::Cbr128 => "128 kbit/s CBR",
    };
    let tag = id3v2_tag(tags, &format!("NIRUMASTERLAB, {tool}, {setting}"))?;
    // Write next to the destination and move into place.
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::io::BufWriter::new(std::fs::File::create(&part)?);
        f.write_all(&tag)?;
        f.write_all(audio)?;
        f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&part, out)
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&part);
        return Err(format!("cannot write {}: {e}", out.display()));
    }
    Ok(tool)
}

// ------------------------------------------------------------------ AAC, Opus

/// Whether ffmpeg can encode Opus (libopus; ffmpeg's own Opus encoder is
/// experimental and not used).
pub fn ffmpeg_has_opus() -> bool {
    ffmpeg_has("libopus")
}

/// Write `bytes` next to `out` and move it into place.
fn write_atomic(out: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&part)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&part, out)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("cannot write {}: {e}", out.display())
    })
}

/// Encode a float master to AAC in an M4A file (ffmpeg, libfdk_aac when
/// the build has it, else its own encoder with its default "twoloop"
/// coder, the better sounding one) at `kbps`, then write the iTunes
/// metadata (`mp4tag`). Should twoloop put the decoded file over
/// -0.1 dBTP (it can spike on dense, loud masters, see `roundtrip`), the
/// "fast" coder encodes it again and the lower peak is kept.
/// The rate must be one AAC players take (up to 48 kHz here: the caller
/// converts with our SRC, ffmpeg never resamples). Gives the tool used.
///
/// `ffmpeg -nostdin -hide_banner -v error -y -i file:IN.wav -map 0:a:0
/// -map_metadata -1 -c:a (libfdk_aac | aac [-aac_coder fast]) -b:a Nk
/// -f ipod file:OUT.m4a`
pub fn encode_aac(
    l: &[f32],
    r: &[f32],
    rate: u32,
    kbps: u32,
    items: &[crate::mp4tag::Item],
    out: &Path,
) -> Result<String, String> {
    if !ffmpeg_has_aac() {
        return Err("AAC needs ffmpeg with an AAC encoder".into());
    }
    if l.is_empty() || l.len() != r.len() {
        return Err("nothing to encode".into());
    }
    if rate > 48_000 {
        return Err("AAC is encoded at 48 kHz or below".into());
    }
    // Check the tags (and the cover) before the slow part.
    crate::mp4tag::ilst(items)?;
    let tmp = TempDir::new()?;
    let w = tmp.path("in.wav");
    wav::write_plain(&w, rate, &[l, r], SampleFormat::Float32)
        .map_err(|e| format!("cannot write a temporary file: {e}"))?;
    let m4a = tmp.path("out.m4a");
    let enc = if ffmpeg_has("libfdk_aac") {
        "libfdk_aac"
    } else {
        "aac"
    };
    let kbps = kbps.clamp(64, 320);
    let encode = |fast: bool, to: &Path| -> Result<(), String> {
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
            .arg(ffmpeg_input(&w))
            .args(["-map", "0:a:0", "-map_metadata", "-1", "-c:a", enc])
            .arg("-b:a")
            .arg(format!("{kbps}k"));
        if fast {
            cmd.args(["-aac_coder", "fast"]);
        }
        cmd.args(["-f", "ipod"]).arg(out_arg(to));
        let o = run_tool(cmd, 1 << 16, ENCODE_TIMEOUT)?;
        if !o.ok {
            return Err(tool_error("ffmpeg", &o));
        }
        Ok(())
    };
    encode(false, &m4a)?;
    let mut chosen = &m4a;
    let fast = tmp.path("fast.m4a");
    if enc == "aac" {
        let peak = |p: &Path| {
            decode_delivered(p, rate)
                .map(|(dl, dr)| crate::truepeak::true_peak_db(&dl, &dr))
                .unwrap_or(f32::NEG_INFINITY)
        };
        let tp = peak(&m4a);
        if tp > -0.1 && encode(true, &fast).is_ok() && peak(&fast) < tp {
            chosen = &fast;
        }
    }
    let bytes = std::fs::read(chosen).map_err(|e| format!("cannot read the encoded file: {e}"))?;
    let tagged = crate::mp4tag::retag(&bytes, items)?;
    write_atomic(out, &tagged)?;
    Ok(format!(
        "ffmpeg {} ({enc})",
        ffmpeg_version().as_deref().unwrap_or("")
    ))
}

/// Encode a 48 kHz float master to Opus in Ogg (ffmpeg's libopus, VBR,
/// the "audio" application, the slowest and best setting) at `kbps`,
/// then replace the comment header with `comments` (`opustag`). Gives
/// the tool used.
///
/// `ffmpeg -nostdin -hide_banner -v error -y -i file:IN.wav -map 0:a:0
/// -map_metadata -1 -c:a libopus -b:a Nk -vbr on -compression_level 10
/// -application audio -f opus file:OUT.opus`
pub fn encode_opus(
    l: &[f32],
    r: &[f32],
    kbps: u32,
    comments: &[(String, String)],
    out: &Path,
) -> Result<String, String> {
    if !ffmpeg_has_opus() {
        return Err("Opus needs ffmpeg built with libopus".into());
    }
    if l.is_empty() || l.len() != r.len() {
        return Err("nothing to encode".into());
    }
    let tmp = TempDir::new()?;
    let w = tmp.path("in.wav");
    wav::write_plain(&w, 48_000, &[l, r], SampleFormat::Float32)
        .map_err(|e| format!("cannot write a temporary file: {e}"))?;
    let ogg = tmp.path("out.opus");
    let kbps = kbps.clamp(32, 512);
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
        .arg(ffmpeg_input(&w))
        .args(["-map", "0:a:0", "-map_metadata", "-1", "-c:a", "libopus"])
        .arg("-b:a")
        .arg(format!("{kbps}k"))
        .args([
            "-vbr",
            "on",
            "-compression_level",
            "10",
            "-application",
            "audio",
            "-f",
            "opus",
        ])
        .arg(out_arg(&ogg));
    let o = run_tool(cmd, 1 << 16, ENCODE_TIMEOUT)?;
    if !o.ok {
        return Err(tool_error("ffmpeg", &o));
    }
    let bytes = std::fs::read(&ogg).map_err(|e| format!("cannot read the encoded file: {e}"))?;
    let tagged = crate::opustag::retag(&bytes, comments)?;
    write_atomic(out, &tagged)?;
    Ok(format!(
        "ffmpeg {} (libopus)",
        ffmpeg_version().as_deref().unwrap_or("")
    ))
}

/// Decode a delivered file with ffmpeg at `rate` (stereo), for the
/// post-codec checks.
pub fn decode_delivered(path: &Path, rate: u32) -> Result<(Vec<f32>, Vec<f32>), String> {
    let c = decode::ffmpeg_pcm(&ffmpeg_input(path), rate, 2)?;
    let mut it = c.into_iter();
    let l = it.next().unwrap_or_default();
    let r = it.next().unwrap_or_else(|| l.clone());
    if l.is_empty() {
        return Err("it decoded to nothing".into());
    }
    Ok((l, r))
}

// ------------------------------------------------------------------ preview

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Mp3Cbr320,
    Mp3V0,
    Aac256,
    /// 128 kbit/s MP3 (listening only).
    Mp3Cbr128,
    /// Opus at 160 kbit/s (what YouTube and others stream).
    Opus160,
}

impl Codec {
    /// The codecs the app lets you listen through, in menu order.
    pub const LISTEN: [Codec; 4] = [
        Codec::Mp3Cbr320,
        Codec::Mp3Cbr128,
        Codec::Aac256,
        Codec::Opus160,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Codec::Mp3Cbr320 => "MP3 320",
            Codec::Mp3V0 => "MP3 V0",
            Codec::Aac256 => "AAC 256",
            Codec::Mp3Cbr128 => "MP3 128",
            Codec::Opus160 => "Opus 160",
        }
    }

    fn mp3_mode(self) -> Option<Mp3Mode> {
        match self {
            Codec::Mp3Cbr320 => Some(Mp3Mode::Cbr320),
            Codec::Mp3V0 => Some(Mp3Mode::V0),
            Codec::Mp3Cbr128 => Some(Mp3Mode::Cbr128),
            _ => None,
        }
    }
}

/// The encoders on this machine (or the ones a test pretends to have).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tools {
    pub lame: bool,
    pub ffmpeg: bool,
    pub ffmpeg_mp3: bool,
    pub ffmpeg_aac: bool,
    pub ffmpeg_opus: bool,
}

impl Tools {
    /// No encoder at all.
    pub const NONE: Tools = Tools {
        lame: false,
        ffmpeg: false,
        ffmpeg_mp3: false,
        ffmpeg_aac: false,
        ffmpeg_opus: false,
    };

    /// What is installed (cached per tool).
    /// `NIRUMASTERLAB_CODEC_TOOLS=none` pretends nothing is (tests and
    /// checking the messages).
    pub fn detect() -> Tools {
        if std::env::var("NIRUMASTERLAB_CODEC_TOOLS").is_ok_and(|v| v == "none") {
            return Tools::NONE;
        }
        Tools {
            lame: have_lame(),
            ffmpeg: have_ffmpeg(),
            ffmpeg_mp3: ffmpeg_has_mp3(),
            ffmpeg_aac: ffmpeg_has_aac(),
            ffmpeg_opus: ffmpeg_has_opus(),
        }
    }

    /// Why `codec` cannot be encoded and decoded at `rate` with these
    /// tools, in plain words (None: it can).
    pub fn missing(self, codec: Codec, rate: u32) -> Option<String> {
        match codec {
            Codec::Mp3Cbr320 | Codec::Mp3V0 | Codec::Mp3Cbr128 => {
                let native = mp3_rate(rate) == rate;
                if (self.lame && (native || self.ffmpeg)) || self.ffmpeg_mp3 {
                    None
                } else if self.lame {
                    Some(format!(
                        "MP3 at {} kHz needs ffmpeg to convert the rate",
                        rate as f64 / 1000.0
                    ))
                } else {
                    Some(NO_MP3.into())
                }
            }
            Codec::Aac256 => {
                (!self.ffmpeg_aac).then(|| "no AAC encoder found: install ffmpeg".to_string())
            }
            Codec::Opus160 => (!self.ffmpeg_opus)
                .then(|| "no Opus encoder found: install ffmpeg built with libopus".to_string()),
        }
    }
}

/// How far the alignment search looks (samples either way).
const MAX_LAG: usize = 4096;

/// The offset of `y` against `x` (y[i + lag] matches x[i]) from a
/// normalised cross-correlation over a window in the middle, when the
/// match is clear; else 0.
pub(crate) fn find_lag(x: &[f32], y: &[f32]) -> isize {
    let n = x.len().min(y.len());
    let win = 16_384.min(n / 2);
    if win < 1024 {
        return 0;
    }
    let start = (n / 2).saturating_sub(win / 2).max(MAX_LAG);
    if start + win + MAX_LAG > n {
        return 0;
    }
    let xs = &x[start..start + win];
    let ex: f64 = xs.iter().map(|&v| v as f64 * v as f64).sum();
    if ex < 1e-9 {
        return 0;
    }
    let mut best = (0isize, 0.0f64);
    for lag in -(MAX_LAG as isize)..=MAX_LAG as isize {
        let o = (start as isize + lag) as usize;
        let ys = &y[o..o + win];
        let mut dot = 0.0f64;
        let mut ey = 0.0f64;
        for (a, b) in xs.iter().zip(ys) {
            dot += *a as f64 * *b as f64;
            ey += *b as f64 * *b as f64;
        }
        if ey > 0.0 {
            let c = dot / (ex * ey).sqrt();
            if c > best.1 {
                best = (lag, c);
            }
        }
    }
    if best.1 > 0.5 {
        best.0
    } else {
        0
    }
}

/// Shift by `lag` and fit to `len` (cut or pad with silence).
fn fit(y: &[f32], lag: isize, len: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; len];
    for (i, o) in out.iter_mut().enumerate() {
        let j = i as isize + lag;
        if j >= 0 && (j as usize) < y.len() {
            *o = y[j as usize];
        }
    }
    out
}

/// The codec preview: encode the audio to the codec in a private
/// temporary folder, decode it back (MP3 with nanomp3 or ffmpeg, AAC and
/// Opus with ffmpeg), trim the encoder delay (from the LAME tag, the MP4
/// edit list or the Opus pre-skip, then checked by cross-correlation),
/// and give it back at the same rate and length. The temporary files are
/// removed.
pub fn roundtrip(
    l: &[f32],
    r: &[f32],
    rate: u32,
    codec: Codec,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    roundtrip_with(l, r, rate, codec, Tools::detect())
}

/// `roundtrip` with the encoders `tools` says are there.
pub fn roundtrip_with(
    l: &[f32],
    r: &[f32],
    rate: u32,
    codec: Codec,
    tools: Tools,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    if l.len() != r.len() {
        return Err("the channels differ in length".into());
    }
    if l.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    if let Some(why) = tools.missing(codec, rate) {
        return Err(why);
    }
    let tmp = TempDir::new()?;
    let (dl, dr) = match codec {
        Codec::Mp3Cbr320 | Codec::Mp3V0 | Codec::Mp3Cbr128 => {
            let mode = codec.mp3_mode().unwrap_or(Mp3Mode::V0);
            let native_rate = mp3_rate(rate) == rate;
            let mp3 = tmp.path("preview.mp3");
            if tools.lame && (native_rate || tools.ffmpeg) {
                // lame reads integer PCM: 24 bit is far below MP3's noise.
                let w = tmp.path("preview.wav");
                wav::write_plain(&w, rate, &[l, r], SampleFormat::Int24)
                    .map_err(|e| format!("cannot write a temporary file: {e}"))?;
                lame_encode(&w, &mp3, mode)?;
            } else {
                let w = tmp.path("preview.wav");
                wav::write_plain(&w, rate, &[l, r], SampleFormat::Float32)
                    .map_err(|e| format!("cannot write a temporary file: {e}"))?;
                ffmpeg_mp3(&w, &mp3, mode, rate, 2)?;
            }
            if native_rate {
                let bytes = std::fs::read(&mp3).map_err(|e| format!("cannot read: {e}"))?;
                let d = decode::decode_bytes(&bytes, "mp3")?;
                let dl = d.channels[0].clone();
                let dr = d.channels.get(1).cloned().unwrap_or_else(|| dl.clone());
                (dl, dr)
            } else {
                let c = decode::ffmpeg_pcm(&ffmpeg_input(&mp3), rate, 2)?;
                let mut it = c.into_iter();
                (it.next().unwrap_or_default(), it.next().unwrap_or_default())
            }
        }
        Codec::Aac256 => {
            let w = tmp.path("preview.wav");
            wav::write_plain(&w, rate, &[l, r], SampleFormat::Float32)
                .map_err(|e| format!("cannot write a temporary file: {e}"))?;
            let m4a = tmp.path("preview.m4a");
            let enc = if ffmpeg_has("libfdk_aac") {
                "libfdk_aac"
            } else {
                "aac"
            };
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
                .arg(ffmpeg_input(&w))
                .args(["-map_metadata", "-1", "-c:a", enc, "-b:a", "256k"]);
            if enc == "aac" {
                // ffmpeg's default AAC coder ("twoloop") puts spikes of
                // several dB into dense, loud material (measured: +7 dBTP
                // from a -2 dBTP doom master); the "fast" coder behaves
                // like the encoders platforms use.
                cmd.args(["-aac_coder", "fast"]);
            }
            if rate > 96_000 {
                cmd.args(["-ar", "48000"]);
            }
            cmd.args(["-f", "ipod"]).arg(out_arg(&m4a));
            let out = run_tool(cmd, 1 << 16, ENCODE_TIMEOUT)?;
            if !out.ok {
                return Err(tool_error("ffmpeg", &out));
            }
            let c = decode::ffmpeg_pcm(&ffmpeg_input(&m4a), rate, 2)?;
            let mut it = c.into_iter();
            (it.next().unwrap_or_default(), it.next().unwrap_or_default())
        }
        Codec::Opus160 => {
            // Opus runs at 48 kHz: our converter there, ffmpeg back.
            let (a, b) = if rate == 48_000 {
                (l.to_vec(), r.to_vec())
            } else {
                crate::src::convert_stereo(l, r, rate, 48_000)
            };
            let w = tmp.path("preview.wav");
            wav::write_plain(&w, 48_000, &[&a, &b], SampleFormat::Float32)
                .map_err(|e| format!("cannot write a temporary file: {e}"))?;
            let ogg = tmp.path("preview.opus");
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
                .arg(ffmpeg_input(&w))
                .args([
                    "-map",
                    "0:a:0",
                    "-map_metadata",
                    "-1",
                    "-c:a",
                    "libopus",
                    "-b:a",
                    "160k",
                    "-vbr",
                    "on",
                    "-compression_level",
                    "10",
                    "-application",
                    "audio",
                    "-f",
                    "opus",
                ])
                .arg(out_arg(&ogg));
            let out = run_tool(cmd, 1 << 16, ENCODE_TIMEOUT)?;
            if !out.ok {
                return Err(tool_error("ffmpeg", &out));
            }
            let c = decode::ffmpeg_pcm(&ffmpeg_input(&ogg), rate, 2)?;
            let mut it = c.into_iter();
            (it.next().unwrap_or_default(), it.next().unwrap_or_default())
        }
    };
    if dl.is_empty() {
        return Err("the codec preview decoded no audio".into());
    }
    // Align on the mid signal; a known delay was already trimmed, so this
    // is normally 0 and only corrects a decoder that did not trim.
    let mid: Vec<f32> = l.iter().zip(r).map(|(a, b)| a + b).collect();
    let dmid: Vec<f32> = dl.iter().zip(&dr).map(|(a, b)| a + b).collect();
    let lag = find_lag(&mid, &dmid);
    Ok((fit(&dl, lag, l.len()), fit(&dr, lag, l.len())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{id3_frames, id3_text};

    fn tone(n: usize, rate: u32, hz: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * amp)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirumasterlab-codec-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn versions_and_status() {
        assert_eq!(
            version_number("ffmpeg version 6.1.1-3ubuntu5 Copyright (c) 2000-2023"),
            "6.1.1"
        );
        assert_eq!(
            version_number("LAME 64bits version 3.100 (http://lame.sf.net)"),
            "3.100"
        );
        let s = status_line();
        eprintln!("status: {s}");
        assert!(!s.is_empty());
        if !have_lame() && !ffmpeg_has_mp3() {
            assert!(s.contains("install lame"));
        }
        if have_ffmpeg() {
            assert!(s.contains("ffmpeg "));
        }
    }

    #[test]
    fn run_tool_limits() {
        // A missing tool, a timeout and the stdout limit.
        assert!(run_tool(
            Command::new("no-such-tool-nirumasterlab"),
            10,
            CHECK_TIMEOUT
        )
        .is_err());
        let mut c = Command::new("sleep");
        c.arg("5");
        let t = Instant::now();
        // Without `sleep` on PATH there is nothing to time out.
        if let Err(e) = run_tool(c, 10, Duration::from_millis(100)) {
            assert!(e.contains("too long") || e == "cannot start sleep", "{e}");
            assert!(t.elapsed() < Duration::from_secs(2));
        }
        let mut c = Command::new("yes");
        c.arg("abc");
        if let Ok(o) = run_tool(c, 1000, Duration::from_secs(5)) {
            assert!(o.cut);
            assert_eq!(o.stdout.len(), 1000);
        }
    }

    #[test]
    fn id3_tag_layout() {
        let d = dir("id3");
        let cover = d.join("c.png");
        std::fs::write(&cover, b"\x89PNG\r\n\x1a\nfake").unwrap();
        let t = Id3 {
            title: "Svart katedral".into(),
            artist: "Ångest & Ödla".into(),
            album: "Mörkt".into(),
            album_artist: "NIRU".into(),
            year: "2026-11-30".into(),
            track: 3,
            track_total: 9,
            genre: "Doom".into(),
            comment: "Μάστερ".into(),
            isrc: "se-abc-26-00001".into(),
            cover: Some(cover.clone()),
            ..Id3::default()
        };
        let tag = id3v2_tag(&t, "NIRUMASTERLAB").unwrap();
        let f = id3_frames(&tag);
        let get = |id: &str| {
            f.iter()
                .find(|(i, _)| i == id)
                .map(|(_, b)| id3_text(b))
                .unwrap_or_default()
        };
        assert_eq!(get("TIT2"), "Svart katedral");
        assert_eq!(get("TPE1"), "Ångest & Ödla");
        assert_eq!(get("TPE2"), "NIRU");
        assert_eq!(get("TYER"), "2026");
        assert_eq!(get("TRCK"), "3/9");
        assert_eq!(get("TSRC"), "SEABC2600001");
        let comm = &f.iter().find(|(i, _)| i == "COMM").unwrap().1;
        assert_eq!(&comm[1..4], b"eng");
        let apic = &f.iter().find(|(i, _)| i == "APIC").unwrap().1;
        assert!(apic.starts_with(b"\x00image/png\x00\x03\x00\x89PNG"));
        assert_eq!(decode::id3_len(&tag), tag.len());
        // Bad values are refused.
        let bad = Id3 {
            isrc: "x".into(),
            ..Id3::default()
        };
        assert!(id3v2_tag(&bad, "").is_err());
        let bad = Id3 {
            year: "soon".into(),
            ..Id3::default()
        };
        assert!(id3v2_tag(&bad, "").is_err());
        std::fs::write(&cover, b"GIF89a").unwrap();
        assert!(id3v2_tag(&t, "").is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn encode_mp3_with_tags() {
        if !have_lame() && !ffmpeg_has_mp3() {
            eprintln!("note: no lame and no ffmpeg with libmp3lame, skipping MP3 export");
            let d = dir("nomp3");
            let w = d.join("a.wav");
            let l = tone(4800, 48000, 440.0, 0.5);
            wav::write_file(
                &w,
                48000,
                &[&l, &l],
                SampleFormat::Int16,
                &Default::default(),
            )
            .unwrap();
            let e = encode_mp3(&w, &d.join("a.mp3"), Mp3Mode::V0, &Id3::default()).unwrap_err();
            assert!(e.contains("lame") && e.contains("ffmpeg"), "{e}");
            std::fs::remove_dir_all(&d).unwrap();
            return;
        }
        let d = dir("mp3");
        let cover = d.join("cover.jpg");
        // A fake JPEG larger than lame's 128 KiB limit for --ti.
        let mut jpg = vec![0xff, 0xd8, 0xff, 0xe0];
        jpg.resize(200_000, 0x55);
        std::fs::write(&cover, &jpg).unwrap();
        let tags = Id3 {
            title: "Två toner".into(),
            artist: "NIRU".into(),
            album: "Test".into(),
            year: "2026".into(),
            track: 1,
            track_total: 2,
            isrc: "SE-ABC-26-00001".into(),
            cover: Some(cover),
            ..Id3::default()
        };
        for (format, rate) in [
            (SampleFormat::Int24, 44100u32),
            (SampleFormat::Float32, 48000),
            (SampleFormat::Int16, 96000),
        ] {
            let n = rate as usize * 2;
            let l = tone(n, rate, 440.0, 0.5);
            let r = tone(n, rate, 660.0, 0.25);
            let w = d.join(format!("in{rate}.wav"));
            wav::write_file(&w, rate, &[&l, &r], format, &Default::default()).unwrap();
            for mode in [Mp3Mode::Cbr320, Mp3Mode::V0] {
                let out = d.join(format!("-out {rate} {mode:?}.mp3"));
                let tool = encode_mp3(&w, &out, mode, &tags).unwrap();
                assert!(
                    tool.starts_with("lame") || tool.starts_with("ffmpeg"),
                    "{tool}"
                );
                let bytes = std::fs::read(&out).unwrap();
                let f = id3_frames(&bytes);
                let get = |id: &str| {
                    f.iter()
                        .find(|(i, _)| i == id)
                        .map(|(_, b)| id3_text(b))
                        .unwrap_or_default()
                };
                assert_eq!(&bytes[0..4], b"ID3\x03");
                assert_eq!(get("TIT2"), "Två toner");
                assert_eq!(get("TSRC"), "SEABC2600001");
                assert!(get("TSSE").contains("NIRUMASTERLAB"));
                let apic = &f.iter().find(|(i, _)| i == "APIC").unwrap().1;
                assert!(apic.len() > 200_000);
                let dec = decode::decode_file(&out).unwrap();
                assert_eq!(dec.format, "MP3");
                assert_eq!(dec.isrc, "SEABC2600001");
                let want_rate = mp3_rate(rate);
                assert_eq!(dec.rate, want_rate);
                let secs = dec.channels[0].len() as f64 / want_rate as f64;
                assert!((secs - 2.0).abs() < 0.002, "{secs} s");
                let lvl = rms(&dec.channels[0]) / rms(&l);
                assert!((lvl - 1.0).abs() < 0.05, "level {lvl}");
                if have_ffmpeg() {
                    // ffprobe reads the title and the ISRC too.
                    let o = Command::new("ffprobe")
                        .args(["-v", "error", "-show_entries", "format_tags", "-of", "flat"])
                        .arg(&out)
                        .stdin(Stdio::null())
                        .output()
                        .unwrap();
                    let t = String::from_utf8_lossy(&o.stdout);
                    assert!(t.contains("Två toner"), "{t}");
                    assert!(t.contains("SEABC2600001"), "{t}");
                }
                assert!(!d.join(format!("-out {rate} {mode:?}.mp3.part")).exists());
            }
        }
        // Errors: not a WAV, bad tags before any encoding.
        let junk = d.join("junk.wav");
        std::fs::write(&junk, b"nothing").unwrap();
        assert!(encode_mp3(&junk, &d.join("x.mp3"), Mp3Mode::V0, &tags).is_err());
        let bad = Id3 {
            isrc: "nope".into(),
            ..Id3::default()
        };
        let w = d.join("in44100.wav");
        assert!(encode_mp3(&w, &d.join("x.mp3"), Mp3Mode::V0, &bad).is_err());
        assert!(!d.join("x.mp3").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn check_roundtrip(codec: Codec, rate: u32) {
        let n = rate as usize * 3 / 2 + 123;
        let l = tone(n, rate, 440.0, 0.5);
        let r = tone(n, rate, 1000.0, 0.25);
        let (dl, dr) = roundtrip(&l, &r, rate, codec).unwrap();
        assert_eq!((dl.len(), dr.len()), (n, n));
        // Same level and in time: the difference from the source is far
        // below the signal in the middle part.
        let a = n / 4;
        let b = n * 3 / 4;
        for (x, y) in [(&l, &dl), (&r, &dr)] {
            let lvl = rms(&y[a..b]) / rms(&x[a..b]);
            // 128 kbit/s MP3 loses a little level on two pure tones in
            // joint stereo.
            let tol = if codec == Codec::Mp3Cbr128 {
                0.08
            } else {
                0.03
            };
            assert!((lvl - 1.0).abs() < tol, "{codec:?} {rate}: level {lvl}");
            let diff: Vec<f32> = x[a..b].iter().zip(&y[a..b]).map(|(p, q)| p - q).collect();
            let snr = 20.0 * (rms(&x[a..b]) / rms(&diff)).log10();
            // ffmpeg's "fast" AAC coder is noisier on pure tones; this
            // only checks level and timing.
            let min = match codec {
                Codec::Mp3Cbr128 => 14.0,
                Codec::Aac256 | Codec::Opus160 => 20.0,
                _ => 30.0,
            };
            assert!(snr > min, "{codec:?} {rate}: {snr:.1} dB");
        }
    }

    #[test]
    fn preview_round_trips() {
        assert_eq!(
            find_lag(
                &tone(40000, 48000, 300.0, 0.5),
                &tone(40000, 48000, 300.0, 0.5)
            ),
            0
        );
        let x = tone(40000, 48000, 317.0, 0.5);
        let mut y = vec![0.0f32; 1105];
        y.extend_from_slice(&x);
        assert_eq!(find_lag(&x, &y), 1105);
        assert_eq!(fit(&y, 1105, x.len()), x);
        let (a, b) = roundtrip(&[], &[], 48000, Codec::Mp3V0).unwrap();
        assert!(a.is_empty() && b.is_empty());
        assert!(roundtrip(&[0.0; 3], &[0.0; 2], 48000, Codec::Mp3V0).is_err());
        if have_lame() || ffmpeg_has_mp3() {
            check_roundtrip(Codec::Mp3Cbr320, 44100);
            check_roundtrip(Codec::Mp3V0, 48000);
            if have_ffmpeg() {
                check_roundtrip(Codec::Mp3Cbr320, 96000);
            }
        } else {
            eprintln!("note: no MP3 encoder, skipping the MP3 preview");
            assert!(roundtrip(&[0.0; 3], &[0.0; 3], 48000, Codec::Mp3V0).is_err());
        }
        if ffmpeg_has_aac() {
            check_roundtrip(Codec::Aac256, 48000);
            check_roundtrip(Codec::Aac256, 44100);
            check_roundtrip(Codec::Aac256, 96000);
        } else {
            eprintln!("note: no AAC encoder, skipping the AAC preview");
            assert!(roundtrip(&[0.0; 3], &[0.0; 3], 48000, Codec::Aac256).is_err());
        }
    }

    #[test]
    fn listening_codecs_round_trip_aligned() {
        let t = Tools::detect();
        for (codec, rate) in [
            (Codec::Mp3Cbr128, 48000),
            (Codec::Mp3Cbr128, 44100),
            (Codec::Opus160, 48000),
            (Codec::Opus160, 44100),
        ] {
            if t.missing(codec, rate).is_none() {
                check_roundtrip(codec, rate);
            } else {
                eprintln!("note: {} cannot be encoded here", codec.name());
            }
        }
    }

    #[test]
    fn missing_encoders_say_what_to_install() {
        let none = Tools::NONE;
        for c in Codec::LISTEN {
            let why = none.missing(c, 48000).expect("nothing can encode");
            assert!(why.contains("install"), "{why}");
            let e = roundtrip_with(&[0.1; 4000], &[0.1; 4000], 48000, c, none).unwrap_err();
            assert_eq!(e, why);
        }
        // lame alone cannot take 96 kHz (no converter).
        let lame = Tools {
            lame: true,
            ..Tools::NONE
        };
        assert!(lame.missing(Codec::Mp3Cbr320, 48000).is_none());
        assert!(lame
            .missing(Codec::Mp3Cbr320, 96000)
            .unwrap()
            .contains("ffmpeg"));
        assert!(lame.missing(Codec::Opus160, 48000).is_some());
        let ff = Tools {
            ffmpeg: true,
            ffmpeg_mp3: true,
            ffmpeg_aac: true,
            ffmpeg_opus: true,
            ..Tools::NONE
        };
        for c in Codec::LISTEN {
            assert!(ff.missing(c, 96000).is_none());
        }
    }

    #[test]
    fn temp_dir_is_private_and_removed() {
        let t = TempDir::new().unwrap();
        let p = t.0.clone();
        std::fs::write(t.path("x"), b"x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        drop(t);
        assert!(!p.exists());
    }

    /// TXXX frames as (description, value).
    fn txxx(f: &[(String, Vec<u8>)]) -> Vec<(String, String)> {
        f.iter()
            .filter(|(i, _)| i == "TXXX")
            .map(|(_, b)| {
                if b[0] == 0 {
                    let z = b[1..].iter().position(|&c| c == 0).unwrap() + 1;
                    let l = |x: &[u8]| x.iter().map(|&c| c as char).collect::<String>();
                    (l(&b[1..z]), l(&b[z + 1..]))
                } else {
                    let u: Vec<u16> = b[1..]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    let z = u.iter().skip(1).position(|&c| c == 0).unwrap() + 1;
                    (
                        String::from_utf16(&u[1..z]).unwrap(),
                        String::from_utf16(&u[z + 2..]).unwrap(),
                    )
                }
            })
            .collect()
    }

    #[test]
    fn id3_extended_frames() {
        let t = Id3 {
            title: "Svart".into(),
            year: "2026-12-24".into(),
            composer: "Åke Öberg".into(),
            lyricist: "Märta".into(),
            publisher: "Förlaget".into(),
            copyright: "2026 NIRU".into(),
            p_line: "2026 NIRU Records".into(),
            label: "Mörk Musik".into(),
            catalog: "MM-001".into(),
            barcode: "0123456789012".into(),
            iswc: "T-123.456.789-0".into(),
            explicit: true,
            ..Id3::default()
        };
        let tag = id3v2_tag(&t, "").unwrap();
        let f = id3_frames(&tag);
        let get = |id: &str| {
            f.iter()
                .find(|(i, _)| i == id)
                .map(|(_, b)| id3_text(b))
                .unwrap_or_default()
        };
        assert_eq!(get("TYER"), "2026");
        assert_eq!(get("TDAT"), "2412");
        assert_eq!(get("TCOM"), "Åke Öberg");
        assert_eq!(get("TEXT"), "Märta");
        assert_eq!(get("TPUB"), "Förlaget");
        assert_eq!(get("TCOP"), "2026 NIRU");
        let x = txxx(&f);
        for (k, v) in [
            ("PRODUCEDNOTICE", "2026 NIRU Records"),
            ("LABEL", "Mörk Musik"),
            ("CATALOGNUMBER", "MM-001"),
            ("BARCODE", "0123456789012"),
            ("ISWC", "T-123.456.789-0"),
            ("ITUNESADVISORY", "1"),
        ] {
            assert!(x.contains(&(k.to_string(), v.to_string())), "{k} in {x:?}");
        }
        // UTF-16 for text outside Latin-1.
        let t = Id3 {
            label: "Ангел".into(),
            ..Id3::default()
        };
        let x = txxx(&id3_frames(&id3v2_tag(&t, "").unwrap()));
        assert_eq!(x, vec![("LABEL".to_string(), "Ангел".to_string())]);
        // Defaults write none of them.
        let f = id3_frames(&id3v2_tag(&Id3::default(), "x").unwrap());
        assert_eq!(f.len(), 1);
    }

    fn ffprobe_tags(p: &Path) -> String {
        let o = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "format_tags:stream_tags:stream=codec_name,sample_rate,channels",
                "-of",
                "flat",
            ])
            .arg(p)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    #[test]
    fn aac_and_opus_with_tags() {
        let d = dir("aacopus");
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x03\x08\x02\0\0\0".to_vec();
        let items = vec![
            crate::mp4tag::Item::text("©nam", "Två toner"),
            crate::mp4tag::Item::itunes("ISRC", "SEABC2600001"),
            crate::mp4tag::Item {
                key: "covr".into(),
                value: crate::mp4tag::Value::Image(png.clone()),
            },
        ];
        let n = 48000 * 2;
        let l = tone(n, 48000, 440.0, 0.5);
        let r = tone(n, 48000, 660.0, 0.25);
        if ffmpeg_has_aac() {
            let out = d.join("a.m4a");
            let tool = encode_aac(&l, &r, 48000, 256, &items, &out).unwrap();
            assert!(tool.contains("ffmpeg"), "{tool}");
            let got = crate::mp4tag::read(&std::fs::read(&out).unwrap()).unwrap();
            assert_eq!(got, items);
            let t = ffprobe_tags(&out);
            assert!(t.contains("Två toner"), "{t}");
            assert!(t.contains("SEABC2600001"), "{t}");
            let (dl, _) = decode_delivered(&out, 48000).unwrap();
            assert!((dl.len() as i64 - n as i64).abs() < 2048, "{}", dl.len());
            let lvl = rms(&dl[n / 4..n * 3 / 4]) / rms(&l[n / 4..n * 3 / 4]);
            assert!((lvl - 1.0).abs() < 0.05, "{lvl}");
            assert!(!d.join("a.m4a.part").exists());
        } else {
            eprintln!("note: no AAC encoder, skipping");
            assert!(encode_aac(&l, &r, 48000, 256, &items, &d.join("x.m4a")).is_err());
        }
        let comments = vec![
            ("TITLE".to_string(), "Två toner".to_string()),
            ("ISRC".to_string(), "SEABC2600001".to_string()),
        ];
        if ffmpeg_has_opus() {
            let out = d.join("a.opus");
            encode_opus(&l, &r, 160, &comments, &out).unwrap();
            let (vendor, got) = crate::opustag::read(&std::fs::read(&out).unwrap()).unwrap();
            // ffmpeg's vendor string (libavformat) is kept.
            assert!(!vendor.is_empty());
            assert_eq!(got, comments);
            let t = ffprobe_tags(&out);
            assert!(t.contains("Två toner"), "{t}");
            assert!(t.contains("opus"), "{t}");
            let (dl, _) = decode_delivered(&out, 48000).unwrap();
            assert!((dl.len() as i64 - n as i64).abs() < 2048, "{}", dl.len());
        } else {
            eprintln!("note: no libopus in ffmpeg, skipping");
            assert!(encode_opus(&l, &r, 160, &comments, &d.join("x.opus")).is_err());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
