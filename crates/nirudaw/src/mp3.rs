//! MP3 export through the system's LAME library (libmp3lame, LGPL),
//! loaded at run time with `dlopen`: nothing is linked, NIRUDAW builds and
//! runs without it, and the Export panel greys MP3 out when it is not
//! there. NIRUX installs it on every distribution it supports (Debian
//! `libmp3lame0`, Arch and Void `lame`).
//!
//! Two settings: 320 kbps constant bit rate (the default) and V0 (the
//! best variable bit rate). The file starts with an ID3v2.3 tag (title,
//! artist, encoder) written here; LAME's own tag writing is off. LAME's
//! Info/Xing frame (length and gapless data) is written back into the
//! first frame at the end, so players show the right length.
//!
//! `NIRUDAW_NO_LAME=1` hides the library (tests and screenshots of the
//! greyed option).
use std::ffi::{c_char, c_float, c_int, c_uchar, c_void, CString};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::OnceLock;

/// The two MP3 settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mp3Mode {
    /// 320 kbps constant bit rate.
    Cbr320,
    /// VBR quality 0 (about 220 to 260 kbps).
    V0,
}

/// What goes into the ID3 tag.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    /// The album (EXPORT ALBUM: the project; empty: none).
    pub album: String,
    /// The track number as ID3 writes it ("3/9"; empty: none).
    pub track: String,
    // 1.19 export: release metadata (`release::Release`), written as ID3
    // (MP3), Vorbis comments and a PICTURE (FLAC) and BWF bext + LIST/INFO
    // (WAV).
    /// The year or date ("2027" or "2027-01-02").
    pub year: String,
    pub genre: String,
    /// CC-XXX-YY-NNNNN (with or without the hyphens).
    pub isrc: String,
    /// The album's UPC/EAN (ID3 TXXX BARCODE, Vorbis BARCODE).
    pub upc: String,
    pub comment: String,
    /// The cover (JPEG or PNG bytes).
    pub cover: Option<std::sync::Arc<Vec<u8>>>,
}

impl Tags {
    /// Nothing to tag (renders and freezes write plain files).
    pub fn is_empty(&self) -> bool {
        *self == Tags::default()
    }
}

/// The MIME type of cover bytes (JPEG or PNG; None: neither).
pub fn image_mime(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else {
        None
    }
}

type Gfp = *mut c_void;

#[derive(Clone, Copy)]
struct Lame {
    init: unsafe extern "C" fn() -> Gfp,
    close: unsafe extern "C" fn(Gfp) -> c_int,
    set_in_samplerate: unsafe extern "C" fn(Gfp, c_int) -> c_int,
    set_num_channels: unsafe extern "C" fn(Gfp, c_int) -> c_int,
    set_brate: unsafe extern "C" fn(Gfp, c_int) -> c_int,
    set_vbr: unsafe extern "C" fn(Gfp, c_int) -> c_int,
    set_vbr_q: unsafe extern "C" fn(Gfp, c_int) -> c_int,
    set_quality: unsafe extern "C" fn(Gfp, c_int) -> c_int,
    set_mode: unsafe extern "C" fn(Gfp, c_int) -> c_int,
    set_bwrite_vbr_tag: unsafe extern "C" fn(Gfp, c_int) -> c_int,
    set_write_id3tag_automatic: unsafe extern "C" fn(Gfp, c_int),
    init_params: unsafe extern "C" fn(Gfp) -> c_int,
    encode_float: unsafe extern "C" fn(
        Gfp,
        *const c_float,
        *const c_float,
        c_int,
        *mut c_uchar,
        c_int,
    ) -> c_int,
    flush: unsafe extern "C" fn(Gfp, *mut c_uchar, c_int) -> c_int,
    lametag: unsafe extern "C" fn(Gfp, *mut c_uchar, usize) -> usize,
}

// SAFETY: plain function pointers into a library that is never closed.
unsafe impl Send for Lame {}
unsafe impl Sync for Lame {}

const VBR_OFF: c_int = 0;
const VBR_MTRH: c_int = 4;
const JOINT_STEREO: c_int = 1;

fn load() -> Result<Lame, String> {
    if std::env::var("NIRUDAW_NO_LAME").is_ok_and(|v| v == "1") {
        return Err("hidden (NIRUDAW_NO_LAME=1)".into());
    }
    let mut h: *mut c_void = std::ptr::null_mut();
    for name in ["libmp3lame.so.0", "libmp3lame.so"] {
        let c = CString::new(name).map_err(|e| e.to_string())?;
        // SAFETY: dlopen with a valid C string; the handle is never closed.
        h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if !h.is_null() {
            break;
        }
    }
    if h.is_null() {
        return Err("libmp3lame is not installed".into());
    }
    unsafe fn sym<T: Copy>(h: *mut c_void, name: &str) -> Result<T, String> {
        let c = CString::new(name).map_err(|e| e.to_string())?;
        let p = libc::dlsym(h, c.as_ptr() as *const c_char);
        if p.is_null() {
            return Err(format!("libmp3lame: {name} missing"));
        }
        assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<*mut c_void>());
        Ok(std::mem::transmute_copy::<*mut c_void, T>(&p))
    }
    // SAFETY: each symbol is cast to its documented lame.h signature.
    unsafe {
        Ok(Lame {
            init: sym(h, "lame_init")?,
            close: sym(h, "lame_close")?,
            set_in_samplerate: sym(h, "lame_set_in_samplerate")?,
            set_num_channels: sym(h, "lame_set_num_channels")?,
            set_brate: sym(h, "lame_set_brate")?,
            set_vbr: sym(h, "lame_set_VBR")?,
            set_vbr_q: sym(h, "lame_set_VBR_q")?,
            set_quality: sym(h, "lame_set_quality")?,
            set_mode: sym(h, "lame_set_mode")?,
            set_bwrite_vbr_tag: sym(h, "lame_set_bWriteVbrTag")?,
            set_write_id3tag_automatic: sym(h, "lame_set_write_id3tag_automatic")?,
            init_params: sym(h, "lame_init_params")?,
            encode_float: sym(h, "lame_encode_buffer_ieee_float")?,
            flush: sym(h, "lame_encode_flush")?,
            lametag: sym(h, "lame_get_lametag_frame")?,
        })
    }
}

fn lame() -> Result<Lame, String> {
    static L: OnceLock<Result<Lame, String>> = OnceLock::new();
    L.get_or_init(load).clone()
}

/// Whether MP3 export is possible here (the library loads).
pub fn available() -> bool {
    lame().is_ok()
}

/// The hint shown where MP3 cannot be chosen.
pub const MISSING_HINT: &str = "Install lame (libmp3lame) for MP3; NIRUX installs it";

/// One ID3v2 text frame (ISO-8859-1 when it fits, else UTF-16 with BOM).
fn text_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
    let mut body = Vec::new();
    if text.chars().all(|c| (c as u32) < 256) {
        body.push(0u8);
        body.extend(text.chars().map(|c| c as u8));
    } else {
        body.push(1u8);
        body.extend_from_slice(&[0xFF, 0xFE]);
        for u in text.encode_utf16() {
            body.extend_from_slice(&u.to_le_bytes());
        }
    }
    let mut f = Vec::with_capacity(10 + body.len());
    f.extend_from_slice(id);
    f.extend_from_slice(&(body.len() as u32).to_be_bytes());
    f.extend_from_slice(&[0, 0]);
    f.extend_from_slice(&body);
    f
}

/// An ID3v2.3 COMM frame (language "eng", no short description).
fn comment_frame(text: &str) -> Vec<u8> {
    let latin = text.chars().all(|c| (c as u32) < 256);
    let mut body = vec![if latin { 0u8 } else { 1 }];
    body.extend_from_slice(b"eng");
    if latin {
        body.push(0);
        body.extend(text.chars().map(|c| c as u8));
    } else {
        body.extend_from_slice(&[0xFF, 0xFE, 0, 0, 0xFF, 0xFE]);
        for u in text.encode_utf16() {
            body.extend_from_slice(&u.to_le_bytes());
        }
    }
    let mut f = Vec::with_capacity(10 + body.len());
    f.extend_from_slice(b"COMM");
    f.extend_from_slice(&(body.len() as u32).to_be_bytes());
    f.extend_from_slice(&[0, 0]);
    f.extend_from_slice(&body);
    f
}

/// An ID3v2.3 tag with the title, the artist and the encoder (empty
/// texts are left out; 1.19: year, genre, ISRC, barcode, comment and the
/// cover too).
pub fn id3_tag(tags: &Tags) -> Vec<u8> {
    let mut frames = Vec::new();
    if !tags.title.trim().is_empty() {
        frames.extend(text_frame(b"TIT2", tags.title.trim()));
    }
    if !tags.artist.trim().is_empty() {
        frames.extend(text_frame(b"TPE1", tags.artist.trim()));
    }
    if !tags.album.trim().is_empty() {
        frames.extend(text_frame(b"TALB", tags.album.trim()));
    }
    if !tags.track.trim().is_empty() {
        frames.extend(text_frame(b"TRCK", tags.track.trim()));
    }
    // 1.19 export
    if !tags.year.trim().is_empty() {
        let y: String = tags.year.trim().chars().take(4).collect();
        frames.extend(text_frame(b"TYER", &y));
    }
    if !tags.genre.trim().is_empty() {
        frames.extend(text_frame(b"TCON", tags.genre.trim()));
    }
    if !tags.isrc.trim().is_empty() {
        let i: String = tags
            .isrc
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        frames.extend(text_frame(b"TSRC", &i.to_ascii_uppercase()));
    }
    if !tags.upc.trim().is_empty() {
        // TXXX: encoding, description, NUL, value.
        let mut f = text_frame(b"TXXX", &format!("BARCODE\0{}", tags.upc.trim()));
        // text_frame wrote "BARCODE<NUL>value" in one encoding: fine.
        frames.append(&mut f);
    }
    if !tags.comment.trim().is_empty() {
        frames.extend(comment_frame(tags.comment.trim()));
    }
    if let Some(art) = tags.cover.as_ref() {
        if let Some(mime) = image_mime(art) {
            let mut body = vec![0u8];
            body.extend_from_slice(mime.as_bytes());
            body.push(0);
            body.push(3); // front cover
            body.push(0); // empty description
            body.extend_from_slice(art);
            frames.extend_from_slice(b"APIC");
            frames.extend_from_slice(&(body.len() as u32).to_be_bytes());
            frames.extend_from_slice(&[0, 0]);
            frames.extend_from_slice(&body);
        }
    }
    frames.extend(text_frame(
        b"TSSE",
        concat!("NIRUDAW ", env!("CARGO_PKG_VERSION"), " with LAME"),
    ));
    let n = frames.len() as u32;
    // The size is "synchsafe": 7 bits per byte.
    let size = [
        ((n >> 21) & 0x7f) as u8,
        ((n >> 14) & 0x7f) as u8,
        ((n >> 7) & 0x7f) as u8,
        (n & 0x7f) as u8,
    ];
    let mut t = Vec::with_capacity(10 + frames.len());
    t.extend_from_slice(b"ID3");
    t.extend_from_slice(&[3, 0, 0]);
    t.extend_from_slice(&size);
    t.extend_from_slice(&frames);
    t
}

/// The size of an ID3v2 tag at the start of `b` (0 when there is none).
pub fn id3_len(b: &[u8]) -> usize {
    if b.len() < 10 || &b[..3] != b"ID3" {
        return 0;
    }
    let s = &b[6..10];
    10 + (((s[0] as usize) << 21)
        | ((s[1] as usize) << 14)
        | ((s[2] as usize) << 7)
        | s[3] as usize)
}

/// Encode a stereo signal at `rate` into `path` (written to a temporary
/// name, then renamed into place).
pub fn write(
    path: &Path,
    rate: u32,
    l: &[f32],
    r: &[f32],
    mode: Mp3Mode,
    tags: &Tags,
) -> Result<(), String> {
    let lib = lame()?;
    let tmp = path.with_extension("mp3.part");
    let res = encode(&lib, &tmp, rate, l, r, mode, tags);
    match res {
        Ok(()) => std::fs::rename(&tmp, path).map_err(|e| e.to_string()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Frees the encoder however `encode` ends.
struct Encoder(Lame, Gfp);

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: a handle from lame_init, closed once.
        unsafe {
            (self.0.close)(self.1);
        }
    }
}

fn encode(
    lib: &Lame,
    path: &Path,
    rate: u32,
    l: &[f32],
    r: &[f32],
    mode: Mp3Mode,
    tags: &Tags,
) -> Result<(), String> {
    // SAFETY: lame_init returns a fresh handle or null.
    let gfp = unsafe { (lib.init)() };
    if gfp.is_null() {
        return Err("LAME could not start".into());
    }
    let enc = Encoder(*lib, gfp);
    // SAFETY: setters on a valid handle before lame_init_params.
    let ok = unsafe {
        (lib.set_in_samplerate)(gfp, rate as c_int);
        (lib.set_num_channels)(gfp, 2);
        (lib.set_mode)(gfp, JOINT_STEREO);
        (lib.set_quality)(gfp, 2);
        (lib.set_write_id3tag_automatic)(gfp, 0);
        (lib.set_bwrite_vbr_tag)(gfp, 1);
        match mode {
            Mp3Mode::Cbr320 => {
                (lib.set_vbr)(gfp, VBR_OFF);
                (lib.set_brate)(gfp, 320);
            }
            Mp3Mode::V0 => {
                (lib.set_vbr)(gfp, VBR_MTRH);
                (lib.set_vbr_q)(gfp, 0);
            }
        }
        (lib.init_params)(gfp)
    };
    if ok < 0 {
        return Err(format!("LAME does not take this setting (rate {rate} Hz)"));
    }
    let mut f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let tag = id3_tag(tags);
    f.write_all(&tag).map_err(|e| e.to_string())?;
    let audio_at = tag.len() as u64;
    const CHUNK: usize = 8192;
    // lame.h: worst case 1.25 * samples + 7200 bytes.
    let mut buf = vec![0u8; CHUNK * 5 / 4 + 7200];
    let n = l.len().min(r.len());
    let mut at = 0;
    while at < n {
        let len = CHUNK.min(n - at);
        // SAFETY: `len` samples in both inputs; `buf` is large enough.
        let w = unsafe {
            (lib.encode_float)(
                gfp,
                l[at..].as_ptr(),
                r[at..].as_ptr(),
                len as c_int,
                buf.as_mut_ptr(),
                buf.len() as c_int,
            )
        };
        if w < 0 {
            return Err(format!("LAME failed ({w})"));
        }
        f.write_all(&buf[..w as usize]).map_err(|e| e.to_string())?;
        at += len;
    }
    // SAFETY: as above.
    let w = unsafe { (lib.flush)(gfp, buf.as_mut_ptr(), buf.len() as c_int) };
    if w < 0 {
        return Err(format!("LAME failed at the end ({w})"));
    }
    f.write_all(&buf[..w as usize]).map_err(|e| e.to_string())?;
    // The Info/Xing frame with the real length over the first frame.
    let mut tagf = vec![0u8; 2880];
    // SAFETY: the buffer is as large as the size given.
    let t = unsafe { (lib.lametag)(gfp, tagf.as_mut_ptr(), tagf.len()) };
    if t > 0 && t <= tagf.len() {
        f.seek(SeekFrom::Start(audio_at))
            .and_then(|_| f.write_all(&tagf[..t]))
            .map_err(|e| e.to_string())?;
    }
    f.sync_all().map_err(|e| e.to_string())?;
    drop(enc);
    Ok(())
}

/// The first MPEG audio frame header after the ID3 tag: (offset,
/// bit rate in kbps, sample rate). For tests and the e2e check.
pub fn first_frame(b: &[u8]) -> Option<(usize, u32, u32)> {
    let start = id3_len(b);
    let mut i = start;
    while i + 4 <= b.len() {
        if b[i] == 0xFF && b[i + 1] & 0xE0 == 0xE0 {
            let version = (b[i + 1] >> 3) & 3; // 3 = MPEG-1
            let layer = (b[i + 1] >> 1) & 3; // 1 = layer III
            let br = (b[i + 2] >> 4) as usize;
            let sr = ((b[i + 2] >> 2) & 3) as usize;
            if version == 3 && layer == 1 && br != 0 && br != 15 && sr != 3 {
                const BR: [u32; 15] = [
                    0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
                ];
                const SR: [u32; 3] = [44100, 48000, 32000];
                return Some((i, BR[br], SR[sr]));
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id3_tag_carries_title_artist_and_encoder() {
        let t = id3_tag(&Tags {
            title: "Ensamverk 01".into(),
            artist: "Ensamverk".into(),
            ..Default::default()
        });
        assert_eq!(&t[..5], b"ID3\x03\x00");
        assert_eq!(id3_len(&t), t.len());
        let s = String::from_utf8_lossy(&t);
        assert!(s.contains("TIT2") && s.contains("Ensamverk 01"));
        assert!(s.contains("TPE1"));
        assert!(s.contains("NIRUDAW"));
        // No artist: no TPE1 frame.
        let t = id3_tag(&Tags {
            title: "X".into(),
            artist: " ".into(),
            ..Default::default()
        });
        assert!(!String::from_utf8_lossy(&t).contains("TPE1"));
        // Text outside Latin-1 goes as UTF-16.
        let t = id3_tag(&Tags {
            title: "Häxa ᚱ".into(),
            artist: String::new(),
            ..Default::default()
        });
        let at = t.windows(4).position(|w| w == b"TIT2").unwrap();
        assert_eq!(t[at + 10], 1);
        assert_eq!(&t[at + 11..at + 13], &[0xFF, 0xFE]);
    }

    #[test]
    fn an_album_tag_carries_the_album_and_track_number() {
        let t = id3_tag(&Tags {
            title: "Song".into(),
            album: "Tape".into(),
            track: "2/5".into(),
            ..Default::default()
        });
        let s = String::from_utf8_lossy(&t);
        assert!(s.contains("TALB") && s.contains("Tape"));
        assert!(s.contains("TRCK") && s.contains("2/5"));
        let t = id3_tag(&Tags::default());
        assert!(!String::from_utf8_lossy(&t).contains("TALB"));
    }

    #[test]
    fn a_frame_header_is_found_after_the_tag() {
        let mut b = id3_tag(&Tags::default());
        b.extend_from_slice(&[0, 0, 0xFF, 0xFB, 0xE0, 0x00, 0, 0]);
        let (at, br, sr) = first_frame(&b).unwrap();
        assert_eq!(at, id3_len(&b) + 2);
        assert_eq!((br, sr), (320, 44100));
        assert!(first_frame(b"ID3").is_none());
    }

    #[test]
    fn encodes_when_lame_is_here() {
        if !available() {
            eprintln!("libmp3lame is not here: skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("nirudaw-mp3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rate = 48_000u32;
        let n = rate as usize * 2;
        let l: Vec<f32> = (0..n)
            .map(|i| 0.4 * (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin())
            .collect();
        for (mode, name) in [(Mp3Mode::Cbr320, "a.mp3"), (Mp3Mode::V0, "b.mp3")] {
            let p = dir.join(name);
            write(&p, rate, &l, &l, mode, &Tags::default()).unwrap();
            let b = std::fs::read(&p).unwrap();
            let (_, br, sr) = first_frame(&b).unwrap();
            assert_eq!(sr, 48000);
            if mode == Mp3Mode::Cbr320 {
                assert_eq!(br, 320);
                // Two seconds at 320 kbps: about 80 kB.
                let kb = (b.len() - id3_len(&b)) as f64 / 1000.0;
                assert!((70.0..95.0).contains(&kb), "{kb} kB");
            }
            // The Info/Xing frame is in the first frame.
            let s = String::from_utf8_lossy(&b[..b.len().min(4000)]).to_string();
            assert!(s.contains("Info") || s.contains("Xing"), "no Info frame");
            assert!(!dir.join(format!("{name}.part")).exists());
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
