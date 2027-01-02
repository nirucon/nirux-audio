//! Audio files: 32-bit float WAV read through a memory map (the audio
//! thread reads samples in place), written as a stream that stays valid
//! after a crash, waveform overviews (peaks) and import of other formats.
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// A mapped 32-bit float WAV file.
pub struct Media {
    pub path: PathBuf,
    map: *const u8,
    map_len: usize,
    data: *const f32,
    pub frames: u64,
    pub channels: usize,
    pub rate: u32,
}

// SAFETY: the mapping is read-only and lives as long as the Media.
unsafe impl Send for Media {}
unsafe impl Sync for Media {}

impl Drop for Media {
    fn drop(&mut self) {
        if !self.map.is_null() {
            // SAFETY: the mapping made in `open`.
            unsafe { libc::munmap(self.map as *mut libc::c_void, self.map_len) };
        }
    }
}

/// Header facts of a WAV file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WavHead {
    pub format: u16,
    pub channels: u16,
    pub rate: u32,
    pub bits: u16,
    /// Offset of the first sample.
    pub data_at: u64,
    /// Data bytes as the header says.
    pub data_len: u64,
}

pub fn parse_head(d: &[u8]) -> Result<WavHead, String> {
    if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let mut at = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= d.len() {
        let id = &d[at..at + 4];
        let len = u32::from_le_bytes([d[at + 4], d[at + 5], d[at + 6], d[at + 7]]) as u64;
        let body = at + 8;
        if id == b"fmt " && body + 16 <= d.len() {
            let mut format = u16::from_le_bytes([d[body], d[body + 1]]);
            let channels = u16::from_le_bytes([d[body + 2], d[body + 3]]);
            let rate = u32::from_le_bytes([d[body + 4], d[body + 5], d[body + 6], d[body + 7]]);
            let bits = u16::from_le_bytes([d[body + 14], d[body + 15]]);
            if format == 0xfffe && body + 26 <= d.len() {
                format = u16::from_le_bytes([d[body + 24], d[body + 25]]);
            }
            fmt = Some((format, channels, rate, bits));
        } else if id == b"data" {
            let (format, channels, rate, bits) = fmt.ok_or("no fmt chunk")?;
            return Ok(WavHead {
                format,
                channels,
                rate,
                bits,
                data_at: body as u64,
                data_len: len,
            });
        }
        at = body + len as usize + (len as usize & 1);
    }
    Err("no data chunk".into())
}

impl Media {
    /// Map `path`, a 32-bit float WAV. A header whose sizes do not match
    /// the file (a recording cut short by a crash) is repaired first.
    pub fn open(path: &Path) -> Result<Media, String> {
        let mut f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut head = [0u8; 4096];
        let n = std::io::Read::read(&mut f, &mut head).map_err(|e| e.to_string())?;
        let h = parse_head(&head[..n])?;
        if h.format != 3 || h.bits != 32 {
            return Err(format!(
                "{}: not 32-bit float (import converts it)",
                path.display()
            ));
        }
        let file_len = f.metadata().map_err(|e| e.to_string())?.len();
        let avail = file_len.saturating_sub(h.data_at);
        let frame = 4 * h.channels.max(1) as u64;
        let data_len = if h.data_len == 0 || h.data_len > avail || h.data_len == 0xFFFF_FFFF {
            drop(f);
            repair(path, h, avail / frame * frame)?;
            avail / frame * frame
        } else {
            h.data_len
        };
        let f = File::open(path).map_err(|e| e.to_string())?;
        let map_len = (h.data_at + data_len) as usize;
        let channels = h.channels.max(1) as usize;
        let frames = data_len / frame;
        if map_len == 0 || frames == 0 {
            return Ok(Media {
                path: path.to_path_buf(),
                map: std::ptr::null(),
                map_len: 0,
                data: std::ptr::null(),
                frames: 0,
                channels,
                rate: h.rate,
            });
        }
        use std::os::fd::AsRawFd;
        // SAFETY: a read-only private mapping of a file we opened; the
        // length is within the file.
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                map_len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                f.as_raw_fd(),
                0,
            )
        };
        if map == libc::MAP_FAILED {
            return Err(format!("{}: cannot map", path.display()));
        }
        let data_at = h.data_at as usize;
        if data_at % 4 != 0 {
            unsafe { libc::munmap(map, map_len) };
            return Err("unaligned WAV data".into());
        }
        Ok(Media {
            path: path.to_path_buf(),
            map: map as *const u8,
            map_len,
            // SAFETY: inside the mapping, 4-byte aligned (page + data_at).
            data: unsafe { (map as *const u8).add(data_at) as *const f32 },
            frames,
            channels,
            rate: h.rate,
        })
    }

    /// Sample `frame` of channel `ch` (the last channel for a higher one);
    /// silence outside the file. Real time: no allocation.
    #[inline]
    pub fn sample(&self, frame: u64, ch: usize) -> f32 {
        if frame >= self.frames {
            return 0.0;
        }
        let c = ch.min(self.channels - 1);
        // SAFETY: frame < frames and c < channels, so the index is inside
        // the mapped data.
        unsafe { *self.data.add(frame as usize * self.channels + c) }
    }

    /// Ask the kernel to read frames `from..from+len` ahead and touch
    /// their pages (the prefetch thread; never the audio thread).
    pub fn prefetch(&self, from: u64, len: u64) {
        if self.data.is_null() || from >= self.frames {
            return;
        }
        let end = (from + len).min(self.frames);
        let start_b = from as usize * self.channels * 4;
        let end_b = end as usize * self.channels * 4;
        let page = 4096usize;
        let base = self.data as usize;
        let a = (base + start_b) & !(page - 1);
        let b = base + end_b;
        // SAFETY: the range is inside the mapping (rounded down to a page,
        // the mapping starts on a page).
        unsafe {
            libc::madvise(a as *mut libc::c_void, b - a, libc::MADV_WILLNEED);
            let mut p = a.max(self.map as usize);
            let mut sum = 0u8;
            while p < b {
                sum = sum.wrapping_add(std::ptr::read_volatile(p as *const u8));
                p += page;
            }
            std::hint::black_box(sum);
        }
    }
}

/// Rewrite the RIFF and data sizes for `data_len` bytes of samples.
pub fn repair(path: &Path, h: WavHead, data_len: u64) -> Result<(), String> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let riff = (h.data_at + data_len - 8).min(u32::MAX as u64) as u32;
    f.seek(SeekFrom::Start(4)).map_err(|e| e.to_string())?;
    f.write_all(&riff.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(h.data_at - 4))
        .map_err(|e| e.to_string())?;
    f.write_all(&(data_len.min(u32::MAX as u64) as u32).to_le_bytes())
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The 44-byte header of a 32-bit float WAV (format 3).
pub fn float_header(channels: u16, rate: u32, data_len: u64) -> [u8; 44] {
    let mut h = [0u8; 44];
    let dl = data_len.min(u32::MAX as u64 - 36) as u32;
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + dl).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&3u16.to_le_bytes());
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * 4 * channels as u32).to_le_bytes());
    h[32..34].copy_from_slice(&(4 * channels).to_le_bytes());
    h[34..36].copy_from_slice(&32u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&dl.to_le_bytes());
    h
}

/// Write interleaved float frames as a complete WAV file (atomic).
pub fn write_wav_f32(path: &Path, rate: u32, chans: &[&[f32]]) -> Result<(), String> {
    let n = chans.iter().map(|c| c.len()).min().unwrap_or(0);
    let ch = chans.len().max(1);
    let mut bytes = Vec::with_capacity(44 + n * ch * 4);
    bytes.extend_from_slice(&float_header(ch as u16, rate, (n * ch * 4) as u64));
    for i in 0..n {
        for c in chans {
            bytes.extend_from_slice(&c[i].to_le_bytes());
        }
    }
    let tmp = path.with_extension("wav.part");
    std::fs::write(&tmp, &bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Write one chunk of a recording. Tests make a disk "full" with
/// `NIRUDAW_TEST_DISK_BYTES` (the bytes of audio a file may hold).
fn write_test_hook(f: &mut File, bytes: &[u8], had: u64, cap: Option<u64>) -> std::io::Result<()> {
    if let Some(cap) = cap {
        if had + bytes.len() as u64 > cap {
            return Err(std::io::Error::other("No space left on device (test)"));
        }
    }
    f.write_all(bytes)
}

/// The writing half of a recording: the audio thread pushes frames into a
/// lock-free ring; a writer thread drains it to the file and rewrites the
/// header sizes every second, so a crash loses at most a second.
/// The time one live peak covers (the growing clip while recording).
pub const LIVE_STEP_MS: u64 = 10;

pub struct StreamWriter {
    pub path: PathBuf,
    stop: Arc<AtomicBool>,
    written: Arc<AtomicU64>,
    dropped: Arc<AtomicU64>,
    /// Min and max of every [`LIVE_STEP_MS`] of what was written (all
    /// channels), for the growing clip on screen. Filled by the writer
    /// thread, never by the audio thread.
    peaks: Arc<std::sync::Mutex<Vec<[f32; 2]>>>,
    /// Frames per peak.
    pub peak_step: u32,
    /// Whether the peaks are kept (a Live recording's are never shown: an
    /// hour of 65 files would keep a quarter of a gigabyte of them).
    keep_peaks: Arc<AtomicBool>,
    /// Where the input clipped (frames of the file, at most one mark per
    /// `CLIP_GAP_MS`), found by the writer thread.
    clips: Arc<std::sync::Mutex<Vec<u64>>>,
    /// The first write that failed (a full disk): the file keeps what was
    /// written before it, with a right header.
    error: Arc<std::sync::Mutex<Option<String>>>,
    // 1.20 recover
    /// Why the second copy stopped (or never started), if it did.
    second_error: Arc<std::sync::Mutex<Option<String>>>,
    /// The second copy's thread (it finishes on its own after the take).
    second_thread: Option<std::thread::JoinHandle<()>>,
    thread: Option<std::thread::JoinHandle<Result<u64, String>>>,
}

// 1.20 recover
/// The writer's end of the second copy: the bytes go to its thread.
struct SecondTx {
    tx: std::sync::mpsc::Sender<Vec<u8>>,
    /// Bytes sent and not written yet.
    queued: Arc<AtomicU64>,
}

/// The most the second copy may lag behind the take (bytes) before it is
/// let go: about 20 minutes of a stereo input at 48 kHz.
const SECOND_MAX_BEHIND: u64 = 512 << 20;

/// The second copy's thread: the file made, the bytes written as they
/// come, the header right every few seconds and at the end (the same
/// header as the take's, so the copy is the same file). A failure is
/// said in `err` and the rest is let go.
fn second_copy(
    path: &Path,
    channels: u16,
    rate: u32,
    rx: std::sync::mpsc::Receiver<Vec<u8>>,
    queued: &AtomicU64,
    err: &std::sync::Mutex<Option<String>>,
) {
    let fail = |e: std::io::Error| {
        if let Ok(mut m) = err.lock() {
            *m = Some(format!("{}: {e}", path.display()));
        }
    };
    let made = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| File::create(path))
        .and_then(|mut x| {
            x.write_all(&float_header(channels, rate, 0))?;
            Ok(x)
        });
    let mut f = match made {
        Ok(f) => f,
        Err(e) => {
            fail(e);
            // Drain, so the writer never waits on a full channel.
            for b in rx {
                queued.fetch_sub(b.len() as u64, Ordering::Relaxed);
            }
            return;
        }
    };
    let mut data: u64 = 0;
    let mut last_head = std::time::Instant::now();
    let mut ok = true;
    let head = |f: &mut File, data: u64| -> std::io::Result<()> {
        f.seek(SeekFrom::Start(0))?;
        f.write_all(&float_header(channels, rate, data))?;
        f.seek(SeekFrom::End(0)).map(|_| ())
    };
    for b in rx {
        queued.fetch_sub(b.len() as u64, Ordering::Relaxed);
        if !ok {
            continue;
        }
        if let Err(e) = f.write_all(&b) {
            ok = false;
            fail(e);
            continue;
        }
        data += b.len() as u64;
        if last_head.elapsed() >= std::time::Duration::from_secs(3) {
            last_head = std::time::Instant::now();
            if let Err(e) = head(&mut f, data) {
                ok = false;
                fail(e);
            } else {
                let _ = f.sync_data();
            }
        }
    }
    if ok {
        if let Err(e) = head(&mut f, data).and_then(|_| f.sync_all()) {
            fail(e);
        }
    }
}

/// A sample at or above this (absolute) is a clip (-0.01 dBFS).
pub const CLIP_AT: f32 = 0.9989;
/// Clips closer than this to the last mark make no new mark.
pub const CLIP_GAP_MS: u64 = 250;

/// The audio thread's half of a `StreamWriter`.
pub struct StreamTap {
    prod: niruio::ring::Producer<f32>,
    channels: usize,
    dropped: Arc<AtomicU64>,
}

impl StreamTap {
    /// Push `n` frames of 1 or 2 channels. Never blocks; frames that do
    /// not fit are counted as dropped.
    #[inline]
    pub fn push(&mut self, l: &[f32], r: &[f32]) {
        let n = l.len().min(r.len());
        if self.prod.free() < n * self.channels {
            self.dropped.fetch_add(n as u64, Ordering::Relaxed);
            return;
        }
        if self.channels == 1 {
            self.prod.push_with(n, |i| l[i]);
        } else {
            self.prod
                .push_with(n * 2, |i| if i & 1 == 0 { l[i / 2] } else { r[i / 2] });
        }
    }

    // 1.5.1 di
    /// Push `n` frames of silence (an input the device does not have), so
    /// the file stays as long as the others of its take.
    #[inline]
    pub fn push_silence(&mut self, n: usize) {
        if self.prod.free() < n * self.channels {
            self.dropped.fetch_add(n as u64, Ordering::Relaxed);
            return;
        }
        self.prod.push_with(n * self.channels, |_| 0.0);
    }
}

impl StreamWriter {
    /// Create `path` and the writer thread; the ring holds `seconds` of
    /// audio.
    pub fn create(
        path: &Path,
        channels: usize,
        rate: u32,
        seconds: f32,
    ) -> Result<(StreamWriter, StreamTap), String> {
        let cap = std::env::var("NIRUDAW_TEST_DISK_BYTES")
            .ok()
            .and_then(|v| v.parse::<u64>().ok());
        Self::create_capped(path, channels, rate, seconds, cap)
    }

    // 1.20 recover
    /// `create`, with a second copy of the file written to `second` (the
    /// same bytes, by the same writer thread, never the audio thread). A
    /// second copy that cannot be made or written is let go: the main
    /// file records on, and `second_error` says why.
    pub fn create_with_copy(
        path: &Path,
        channels: usize,
        rate: u32,
        seconds: f32,
        second: Option<&Path>,
    ) -> Result<(StreamWriter, StreamTap), String> {
        let cap = std::env::var("NIRUDAW_TEST_DISK_BYTES")
            .ok()
            .and_then(|v| v.parse::<u64>().ok());
        Self::create_full(path, channels, rate, seconds, cap, second)
    }

    /// `create`, with a test disk that is full after `cap` bytes of audio.
    pub fn create_capped(
        path: &Path,
        channels: usize,
        rate: u32,
        seconds: f32,
        disk_cap: Option<u64>,
    ) -> Result<(StreamWriter, StreamTap), String> {
        Self::create_full(path, channels, rate, seconds, disk_cap, None)
    }

    fn create_full(
        path: &Path,
        channels: usize,
        rate: u32,
        seconds: f32,
        disk_cap: Option<u64>,
        second: Option<&Path>,
    ) -> Result<(StreamWriter, StreamTap), String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let mut f = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        f.write_all(&float_header(channels as u16, rate, 0))
            .map_err(|e| e.to_string())?;
        // 1.20 recover: the second copy has a thread of its own (a slow
        // or sleeping disk never holds up the take).
        let second_error = Arc::new(std::sync::Mutex::new(None::<String>));
        let mut second_thread = None;
        let mut copy: Option<SecondTx> = None;
        if let Some(sp) = second {
            let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
            let queued = Arc::new(AtomicU64::new(0));
            let (q2, se) = (queued.clone(), second_error.clone());
            let sp = sp.to_path_buf();
            let ch = channels as u16;
            if let Ok(h) = std::thread::Builder::new()
                .name("nirudaw-rec2".into())
                .spawn(move || second_copy(&sp, ch, rate, rx, &q2, &se))
            {
                second_thread = Some(h);
                copy = Some(SecondTx { tx, queued });
            }
        }
        let se2 = second_error.clone();
        let cap = ((rate as f32 * seconds) as usize).max(4096) * channels;
        let (prod, mut cons) = niruio::ring::ring::<f32>(cap);
        let stop = Arc::new(AtomicBool::new(false));
        let written = Arc::new(AtomicU64::new(0));
        let dropped = Arc::new(AtomicU64::new(0));
        let (s2, w2) = (stop.clone(), written.clone());
        let peak_step = (rate as u64 * LIVE_STEP_MS / 1000).max(1) as u32;
        let peaks = Arc::new(std::sync::Mutex::new(Vec::<[f32; 2]>::new()));
        let p2 = peaks.clone();
        let keep_peaks = Arc::new(AtomicBool::new(true));
        let k2 = keep_peaks.clone();
        let clips = Arc::new(std::sync::Mutex::new(Vec::<u64>::new()));
        let c2 = clips.clone();
        let error = Arc::new(std::sync::Mutex::new(None::<String>));
        let e2 = error.clone();
        let clip_gap = (rate as u64 * CLIP_GAP_MS / 1000).max(1);
        let thread = std::thread::Builder::new()
            .name("nirudaw-rec".into())
            .spawn(move || -> Result<u64, String> {
                let mut buf = vec![0f32; 8192 * channels];
                let mut bytes: Vec<u8> = Vec::with_capacity(buf.len() * 4);
                let mut total: u64 = 0;
                let mut last_head = std::time::Instant::now();
                // The peak being gathered: frames in it, min, max.
                let mut acc = (0u32, f32::MAX, f32::MIN);
                let mut done: Vec<[f32; 2]> = Vec::new();
                // The last clip mark (frames), and whether writing failed.
                let mut last_clip: Option<u64> = None;
                let mut failed = false;
                loop {
                    let stopping = s2.load(Ordering::Acquire);
                    let got = cons.pop_into(&mut buf);
                    let got = got - got % channels;
                    if got > 0 && failed {
                        // A full disk: what comes now is let go; the file
                        // keeps what it has.
                        if stopping {
                            continue;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(40));
                        continue;
                    }
                    if got > 0 {
                        bytes.clear();
                        for v in &buf[..got] {
                            bytes.extend_from_slice(&v.to_le_bytes());
                        }
                        if let Err(e) =
                            write_test_hook(&mut f, &bytes, total * 4 * channels as u64, disk_cap)
                        {
                            failed = true;
                            if let Ok(mut x) = e2.lock() {
                                *x = Some(e.to_string());
                            }
                            continue;
                        }
                        // 1.20 recover: the same bytes to the second copy's
                        // thread; one too far behind (or gone) is let go,
                        // the main file goes on.
                        if let Some(x) = copy.as_ref() {
                            let behind = x.queued.load(Ordering::Relaxed);
                            let sent =
                                behind <= SECOND_MAX_BEHIND && x.tx.send(bytes.clone()).is_ok();
                            if sent {
                                x.queued.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                            } else {
                                copy = None;
                                if let Ok(mut m) = se2.lock() {
                                    m.get_or_insert_with(|| {
                                        "the second copy's disk is too slow: it stopped".into()
                                    });
                                }
                            }
                        }
                        for (k, fr) in buf[..got].chunks_exact(channels).enumerate() {
                            for v in fr {
                                acc.1 = acc.1.min(*v);
                                acc.2 = acc.2.max(*v);
                            }
                            if fr.iter().any(|v| v.abs() >= CLIP_AT) {
                                let at = total + k as u64;
                                if last_clip.is_none_or(|l| at >= l + clip_gap) {
                                    last_clip = Some(at);
                                    if let Ok(mut c) = c2.lock() {
                                        c.push(at);
                                    }
                                }
                            }
                            acc.0 += 1;
                            if acc.0 >= peak_step {
                                done.push([acc.1, acc.2]);
                                acc = (0, f32::MAX, f32::MIN);
                            }
                        }
                        if !k2.load(Ordering::Relaxed) {
                            done.clear();
                        }
                        if !done.is_empty() {
                            if let Ok(mut p) = p2.lock() {
                                p.append(&mut done);
                            }
                        }
                        total += (got / channels) as u64;
                        w2.store(total, Ordering::Relaxed);
                    }
                    // The header is right on disk every few seconds, so a
                    // crash loses at most those (a sync a second for each
                    // of 65 files of a Live recording cost a third of a
                    // core).
                    if !failed && last_head.elapsed() >= std::time::Duration::from_secs(3) {
                        last_head = std::time::Instant::now();
                        let h = float_header(channels as u16, rate, total * 4 * channels as u64);
                        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                        f.write_all(&h).map_err(|e| e.to_string())?;
                        f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
                        let _ = f.sync_data();
                    }
                    if got == 0 || got < buf.len() / 2 {
                        if stopping && got == 0 {
                            break;
                        }
                        // The ring holds seconds: gather bigger writes.
                        std::thread::sleep(std::time::Duration::from_millis(40));
                    }
                }
                let h = float_header(channels as u16, rate, total * 4 * channels as u64);
                f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
                f.write_all(&h).map_err(|e| e.to_string())?;
                f.sync_all().map_err(|e| e.to_string())?;
                // The second copy's thread ends when its channel closes.
                drop(copy);
                Ok(total)
            })
            .map_err(|e| e.to_string())?;
        Ok((
            StreamWriter {
                path: path.to_path_buf(),
                stop,
                written,
                dropped: dropped.clone(),
                peaks,
                peak_step,
                keep_peaks,
                clips,
                error,
                second_error,
                second_thread,
                thread: Some(thread),
            },
            StreamTap {
                prod,
                channels,
                dropped,
            },
        ))
    }

    /// Keep no peaks (nothing will ask for them).
    pub fn without_peaks(self) -> Self {
        self.keep_peaks.store(false, Ordering::Relaxed);
        if let Ok(mut p) = self.peaks.lock() {
            *p = Vec::new();
        }
        self
    }

    pub fn frames(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    /// The peaks from index `from` on (what the screen has not got yet).
    pub fn peaks_from(&self, from: usize) -> Vec<[f32; 2]> {
        match self.peaks.lock() {
            Ok(p) if from < p.len() => p[from..].to_vec(),
            _ => Vec::new(),
        }
    }

    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Where the input clipped so far (frames of the file).
    pub fn clips(&self) -> Vec<u64> {
        self.clips.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// How many clip marks so far.
    pub fn clip_count(&self) -> usize {
        self.clips.lock().map(|c| c.len()).unwrap_or(0)
    }

    /// Why the file stopped growing (a full disk), if it did.
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|e| e.clone())
    }

    // 1.20 recover
    /// Wait until the second copy is written to its end (after `finish`
    /// the take is done; its copy may still be on its way).
    pub fn wait_second(handle: Option<std::thread::JoinHandle<()>>) {
        if let Some(h) = handle {
            let _ = h.join();
        }
    }

    /// The second copy's thread, to wait for (tests).
    pub fn take_second_thread(&mut self) -> Option<std::thread::JoinHandle<()>> {
        self.second_thread.take()
    }

    /// Where the second copy's failure is kept (it may come after
    /// `finish`).
    pub fn second_error_handle(&self) -> Arc<std::sync::Mutex<Option<String>>> {
        self.second_error.clone()
    }

    /// Why the second copy is not being written, if it is not.
    pub fn second_error(&self) -> Option<String> {
        self.second_error.lock().ok().and_then(|e| e.clone())
    }

    /// Write what is left, fix the header and close; the frames written.
    /// Call after the audio thread stopped pushing.
    pub fn finish(mut self) -> Result<u64, String> {
        self.stop.store(true, Ordering::Release);
        match self.thread.take() {
            Some(t) => t.join().map_err(|_| "the writer failed".to_string())?,
            None => Ok(0),
        }
    }
}

impl Drop for StreamWriter {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Frames per overview point.
pub const PEAK_STEP: u64 = 256;

/// A waveform overview: per channel, (min, max) every `PEAK_STEP` frames,
/// as i8 pairs scaled to +-127.
///
/// 1.5.2 perf-ui: with coarser levels on top (a mipmap, every level
/// `PEAK_FAN` times coarser than the one under it), so a view zoomed far
/// out reads a few points per pixel instead of hundreds; and cached on
/// disk in `.peaks/NAME.npk` beside the media file (see `save`), like
/// REAPER's .reapeaks, checked against the file's size and time.
#[derive(Clone, Debug, PartialEq)]
pub struct Peaks {
    pub channels: usize,
    pub step: u64,
    pub data: Vec<Vec<(i8, i8)>>,
    /// The coarser levels: `levels[k]` has a point every
    /// `step * PEAK_FAN^(k+1)` frames, per channel.
    pub levels: Vec<Vec<Vec<(i8, i8)>>>,
}

/// How many points of a level one point of the next covers.
pub const PEAK_FAN: usize = 16;

/// The cache file's first bytes and version.
const NPK_MAGIC: &[u8; 4] = b"NPKC";
const NPK_VERSION: u32 = 2;

/// A source file's size and modification time (ns since the epoch): the
/// cache is used only while both match.
fn stamp_of(media: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(media).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos() as u64;
    Some((m.len(), t))
}

/// A level PEAK_FAN times coarser than `fine`.
fn coarser(fine: &[Vec<(i8, i8)>]) -> Vec<Vec<(i8, i8)>> {
    fine.iter()
        .map(|ch| {
            ch.chunks(PEAK_FAN)
                .map(|c| {
                    c.iter()
                        .fold((0i8, 0i8), |(lo, hi), &(l, h)| (lo.min(l), hi.max(h)))
                })
                .collect()
        })
        .collect()
}

impl Peaks {
    /// The overview from its finest level (the coarser ones are made here).
    pub fn new(channels: usize, step: u64, data: Vec<Vec<(i8, i8)>>) -> Peaks {
        let mut levels = Vec::new();
        let mut n = data.first().map(|d| d.len()).unwrap_or(0);
        let mut cur = data.clone();
        // Down to a few dozen points: a whole song in a narrow window.
        while n > PEAK_FAN * 4 {
            cur = coarser(&cur);
            n = cur.first().map(|d| d.len()).unwrap_or(0);
            levels.push(cur.clone());
        }
        Peaks {
            channels,
            step,
            data,
            levels,
        }
    }

    pub fn compute(m: &Media) -> Peaks {
        Peaks::compute_until(m, &|| false).expect("never stopped")
    }

    /// `compute` that gives up (None) as soon as `stop` says so (looked
    /// at every 1024 points: a cancelled request on the peak worker).
    pub fn compute_until(m: &Media, stop: &dyn Fn() -> bool) -> Option<Peaks> {
        let n = m.frames.div_ceil(PEAK_STEP) as usize;
        let mut data = vec![Vec::with_capacity(n); m.channels];
        let q = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
        for i in 0..n as u64 {
            if i % 1024 == 0 && stop() {
                return None;
            }
            for (c, d) in data.iter_mut().enumerate() {
                let (mut lo, mut hi) = (0.0f32, 0.0f32);
                let end = ((i + 1) * PEAK_STEP).min(m.frames);
                for f in i * PEAK_STEP..end {
                    let v = m.sample(f, c);
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                d.push((q(lo), q(hi)));
            }
        }
        Some(Peaks::new(m.channels, PEAK_STEP, data))
    }

    /// (min, max) over the finest points `i0..i1` of the channels: the same
    /// as reading every point, from the coarsest levels that fit whole.
    pub fn range(&self, i0: usize, i1: usize) -> (i8, i8) {
        let (mut lo, mut hi) = (0i8, 0i8);
        let mut take = |l: i8, h: i8| {
            lo = lo.min(l);
            hi = hi.max(h);
        };
        for c in 0..self.data.len() {
            let n = self.data[c].len();
            let (mut a, b) = (i0.min(n), i1.min(n));
            while a < b {
                // The coarsest level whose point starting at `a` fits.
                let mut k = 0;
                let mut span = 1usize;
                while k < self.levels.len()
                    && a % (span * PEAK_FAN) == 0
                    && a + span * PEAK_FAN <= b
                {
                    span *= PEAK_FAN;
                    k += 1;
                }
                let (l, h) = if k == 0 {
                    self.data[c][a]
                } else {
                    self.levels[k - 1][c][a / span]
                };
                take(l, h);
                a += span;
            }
        }
        (lo, hi)
    }

    /// The cache file of a media file's overview: `.peaks/NAME.npk` in the
    /// file's folder (media/.peaks/take.wav.npk).
    pub fn path_for(media: &Path) -> PathBuf {
        let name = media
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        let mut n = name;
        n.push(".npk");
        media
            .parent()
            .unwrap_or(Path::new("."))
            .join(".peaks")
            .join(n)
    }

    /// Where NIRUDAW 1.5.1 and older kept the overview (NAME.peaks beside
    /// the file): removed when the new cache is written.
    pub fn legacy_path_for(media: &Path) -> PathBuf {
        let mut p = media.as_os_str().to_owned();
        p.push(".peaks");
        PathBuf::from(p)
    }

    /// The cache file's bytes: magic, version, the source's size and time,
    /// channels, step, the level count, then per level its point count
    /// and the points (per channel, min and max as i8).
    fn encode(&self, src: (u64, u64)) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(NPK_MAGIC);
        b.extend_from_slice(&NPK_VERSION.to_le_bytes());
        b.extend_from_slice(&src.0.to_le_bytes());
        b.extend_from_slice(&src.1.to_le_bytes());
        b.push(self.channels as u8);
        b.extend_from_slice(&(self.step as u32).to_le_bytes());
        b.push(1 + self.levels.len() as u8);
        for lv in std::iter::once(&self.data).chain(self.levels.iter()) {
            let n = lv.first().map(|d| d.len()).unwrap_or(0);
            b.extend_from_slice(&(n as u32).to_le_bytes());
            for d in lv {
                for &(lo, hi) in d {
                    b.push(lo as u8);
                    b.push(hi as u8);
                }
            }
        }
        b
    }

    /// Read cache bytes; None unless they are this version and made from
    /// a source of size and time `src` (None: any).
    fn decode(b: &[u8], src: Option<(u64, u64)>) -> Option<Peaks> {
        let u32_at = |i: usize| -> Option<u32> {
            Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
        };
        let u64_at = |i: usize| -> Option<u64> {
            Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
        };
        if b.get(0..4)? != NPK_MAGIC || u32_at(4)? != NPK_VERSION {
            return None;
        }
        let have = (u64_at(8)?, u64_at(16)?);
        if src.is_some_and(|s| s != have) {
            return None;
        }
        let channels = *b.get(24)? as usize;
        let step = u32_at(25)? as u64;
        let nlev = *b.get(29)? as usize;
        if channels == 0 || nlev == 0 || step == 0 {
            return None;
        }
        let mut at = 30;
        let mut lvs = Vec::with_capacity(nlev);
        for _ in 0..nlev {
            let n = u32_at(at)? as usize;
            at += 4;
            if n == 0 {
                lvs.push(vec![Vec::new(); channels]);
                continue;
            }
            let bytes = b.get(at..at.checked_add(channels * n * 2)?)?;
            at += channels * n * 2;
            lvs.push(
                bytes
                    .chunks(n * 2)
                    .take(channels)
                    .map(|c| c.chunks(2).map(|p| (p[0] as i8, p[1] as i8)).collect())
                    .collect::<Vec<Vec<(i8, i8)>>>(),
            );
        }
        let mut it = lvs.into_iter();
        let data = it.next()?;
        Some(Peaks {
            channels,
            step,
            data,
            levels: it.collect(),
        })
    }

    /// Write the cache for `media` (made from it as it is now).
    pub fn save(&self, media: &Path) -> Result<(), String> {
        let src = stamp_of(media).ok_or_else(|| format!("{}: not there", media.display()))?;
        self.save_stamped(media, src)
    }

    /// `save` for the file as it was when the overview was read (`src`,
    /// its size and time): a file replaced meanwhile never gets it.
    fn save_stamped(&self, media: &Path, src: (u64, u64)) -> Result<(), String> {
        let path = Peaks::path_for(media);
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("npk.part");
        std::fs::write(&tmp, self.encode(src)).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, &path).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(Peaks::legacy_path_for(media));
        Ok(())
    }

    /// The cached overview of `media`, when the cache matches the file.
    pub fn load(media: &Path) -> Option<Peaks> {
        let src = stamp_of(media)?;
        let b = std::fs::read(Peaks::path_for(media)).ok()?;
        Peaks::decode(&b, Some(src))
    }

    /// The overview of a media file: from its cache when that was made
    /// from the file as it is now, else computed and cached.
    pub fn for_file(media: &Path) -> Option<Peaks> {
        Peaks::for_file_until(media, &|| false).flatten()
    }

    /// `for_file` that gives up (None) as soon as `stop` says so while it
    /// builds the overview (nothing is cached then); Some(None): the file
    /// cannot be read.
    pub fn for_file_until(media: &Path, stop: &dyn Fn() -> bool) -> Option<Option<Peaks>> {
        if let Some(p) = Peaks::load(media) {
            return Some(Some(p));
        }
        // 1.7.0 perf: cached under the stamp of the file it was read from
        // (one replaced while it was read, or repaired by `open`, is not
        // cached; before, it got the new file's stamp with the old picture).
        let before = stamp_of(media);
        let Ok(m) = Media::open(media) else {
            return Some(None);
        };
        let read = before.filter(|b| stamp_of(media) == Some(*b));
        let p = Peaks::compute_until(&m, stop)?;
        if let Some(src) = read {
            let _ = p.save_stamped(media, src);
        }
        Some(Some(p))
    }
}

/// Import an audio file (WAV, AIFF, FLAC, Ogg, MP3) into the project's
/// media folder as 32-bit float WAV at `rate` (resampled when it differs).
/// Returns the path relative to the project folder.
pub fn import(project_dir: &Path, src: &Path, rate: u32) -> Result<String, String> {
    import_file(project_dir, src, rate).map(|f| f.file)
}

/// 1.21 import: a file in the project's media folder, and what its source
/// said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedFile {
    /// "media/NAME.wav".
    pub file: String,
    /// A lossy source's format ("MP3", "OGG VORBIS").
    pub lossy: Option<String>,
    /// A compressed source's title tag.
    pub title: Option<String>,
}

/// `import`, with what the source said. MP3 and Ogg Vorbis come in
/// gapless (the encoder's delay and padding trimmed: `niruaudio::gapless`)
/// and before the resampling, so the audio starts on the sample it had.
/// Like every import the file becomes 32-bit float WAV (the engine plays
/// only that, mapped); the original stays where it is.
pub fn import_file(project_dir: &Path, src: &Path, rate: u32) -> Result<ImportedFile, String> {
    // The whole file: the players' ten minute cap (`MAX_FRAMES`) cut
    // long recordings at 20 minutes (48 kHz) without a word before 1.10.1.
    let max = niruaudio::audiofile::LONG_FRAMES;
    let d = niruaudio::gapless::decode(src, max)?;
    let (chans, src_rate) = (d.channels, d.rate);
    if chans.is_empty() || chans[0].is_empty() {
        return Err("the file has no audio".into());
    }
    if chans[0].len() >= max {
        return Err("the file is longer than three hours at 96 kHz".into());
    }
    let chans: Vec<Vec<f32>> = chans.into_iter().take(2).collect();
    let chans: Vec<Vec<f32>> = if src_rate != rate {
        chans.iter().map(|c| resample(c, src_rate, rate)).collect()
    } else {
        chans
    };
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "import".into());
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let dir = project_dir.join("media");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut name = format!("{stem}.wav");
    let mut k = 2;
    while dir.join(&name).exists() {
        name = format!("{stem}-{k}.wav");
        k += 1;
    }
    let refs: Vec<&[f32]> = chans.iter().map(|c| c.as_slice()).collect();
    write_wav_f32(&dir.join(&name), rate, &refs)?;
    Ok(ImportedFile {
        file: format!("media/{name}"),
        lossy: d.lossy.map(str::to_string),
        title: d.title,
    })
}

/// Windowed-sinc resampling (offline: import only).
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let ratio = to as f64 / from as f64;
    let n = (x.len() as f64 * ratio).round() as usize;
    let cutoff = ratio.min(1.0);
    let half = 16i64;
    (0..n)
        .map(|i| {
            let t = i as f64 / ratio;
            let c = t.floor() as i64;
            let mut acc = 0.0f64;
            for k in c - half + 1..=c + half {
                if k < 0 || k as usize >= x.len() {
                    continue;
                }
                let d = t - k as f64;
                let w = 0.5 + 0.5 * (std::f64::consts::PI * d / half as f64).cos();
                let s = if d.abs() < 1e-12 {
                    cutoff
                } else {
                    (std::f64::consts::PI * d * cutoff).sin() / (std::f64::consts::PI * d)
                };
                acc += x[k as usize] as f64 * s * w;
            }
            acc as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirudaw-media-{}-{}",
            std::process::id(),
            rand_tag()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn rand_tag() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64
    }

    #[test]
    fn a_stream_survives_a_crash() {
        let d = dir();
        let p = d.join("rec.wav");
        let (w, mut tap) = StreamWriter::create(&p, 2, 48000, 2.0).unwrap();
        let l: Vec<f32> = (0..48000).map(|i| (i as f32 * 0.01).sin()).collect();
        let r: Vec<f32> = l.iter().map(|v| -v).collect();
        for k in 0..3 {
            tap.push(
                &l[k * 16000..(k + 1) * 16000],
                &r[k * 16000..(k + 1) * 16000],
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(1300));
        // A "crash": the writer is forgotten (no final header), and the
        // header says less than the file holds.
        std::mem::forget(w);
        let len = std::fs::metadata(&p).unwrap().len();
        assert_eq!(len, 44 + 48000 * 8);
        // Simulate a header never rewritten.
        let h = parse_head(&std::fs::read(&p).unwrap()).unwrap();
        repair(&p, h, 0).unwrap();
        let m = Media::open(&p).unwrap();
        assert_eq!(m.frames, 48000);
        assert_eq!(m.channels, 2);
        assert_eq!(m.sample(1000, 0), l[1000]);
        assert_eq!(m.sample(1000, 1), r[1000]);
        assert_eq!(m.sample(48000, 0), 0.0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_finished_stream_reads_back_and_has_peaks() {
        let d = dir();
        let p = d.join("m.wav");
        let (w, mut tap) = StreamWriter::create(&p, 1, 44100, 1.0).unwrap();
        let x: Vec<f32> = (0..10_000)
            .map(|i| if i < 5000 { 0.5 } else { -0.25 })
            .collect();
        tap.push(&x, &x);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(w.finish().unwrap(), 10_000);
        let m = Media::open(&p).unwrap();
        assert_eq!((m.frames, m.channels, m.rate), (10_000, 1, 44100));
        m.prefetch(0, 10_000);
        let pk = Peaks::for_file(&p).unwrap();
        assert_eq!(pk.data[0][0], (0, 64));
        assert_eq!(pk.data[0][30], (-32, 0));
        let again = Peaks::load(&p).unwrap();
        assert_eq!(again.data, pk.data);
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.5.2 perf-ui
    /// The mipmap gives the same min and max as reading every point.
    #[test]
    fn peak_levels_read_the_same_as_every_point() {
        let mut seed: u32 = 11;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as i8
        };
        for n in [0usize, 1, 15, 16, 17, 300, 5000, 70_001] {
            let data: Vec<Vec<(i8, i8)>> = (0..2)
                .map(|_| {
                    (0..n)
                        .map(|_| {
                            let (a, b) = (rnd(), rnd());
                            (a.min(b).min(0), a.max(b).max(0))
                        })
                        .collect()
                })
                .collect();
            let p = Peaks::new(2, PEAK_STEP, data.clone());
            let brute = |i0: usize, i1: usize| {
                let (mut lo, mut hi) = (0i8, 0i8);
                for ch in &data {
                    for &(l, h) in ch.get(i0.min(ch.len())..i1.min(ch.len())).unwrap_or(&[]) {
                        lo = lo.min(l);
                        hi = hi.max(h);
                    }
                }
                (lo, hi)
            };
            for (i0, i1) in [
                (0, n),
                (0, 1),
                (3, 40),
                (16, 32),
                (15, 4113),
                (n / 3, n),
                (7, n + 9),
            ] {
                assert_eq!(p.range(i0, i1), brute(i0, i1), "n {n} {i0}..{i1}");
            }
            if n > 5000 {
                assert!(!p.levels.is_empty());
            }
        }
    }

    /// The cache sits in .peaks/ beside the file, comes back the same, and
    /// is not used once the file changed (size or time) or when cut short.
    #[test]
    fn the_peak_cache_follows_the_file() {
        let d = dir();
        let p = d.join("c.wav");
        let x: Vec<f32> = (0..90_000).map(|i| (i as f32 * 0.01).sin() * 0.8).collect();
        write_wav_f32(&p, 48000, &[&x]).unwrap();
        // 1.5.1's file beside it goes when the new cache is written.
        std::fs::write(Peaks::legacy_path_for(&p), b"NPK1").unwrap();
        let pk = Peaks::for_file(&p).unwrap();
        let cache = d.join(".peaks").join("c.wav.npk");
        assert_eq!(Peaks::path_for(&p), cache);
        assert!(cache.exists());
        assert!(!Peaks::legacy_path_for(&p).exists());
        assert_eq!(Peaks::load(&p).unwrap(), pk);
        // Another file of another length in its place: the cache is stale.
        let y: Vec<f32> = x[..40_000].iter().map(|v| -v).collect();
        write_wav_f32(&p, 48000, &[&y]).unwrap();
        assert!(Peaks::load(&p).is_none());
        let again = Peaks::for_file(&p).unwrap();
        assert_ne!(again.data, pk.data);
        assert_eq!(Peaks::load(&p).unwrap(), again);
        // Cut short or another version: not read.
        let b = std::fs::read(&cache).unwrap();
        std::fs::write(&cache, &b[..b.len() - 3]).unwrap();
        assert!(Peaks::load(&p).is_none());
        let mut v = b.clone();
        v[4] = 9;
        assert!(Peaks::decode(&v, None).is_none());
        assert_eq!(Peaks::decode(&b, None).unwrap(), again);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn import_converts_to_float() {
        let d = dir();
        let src = d.join("in.wav");
        let x: Vec<f32> = (0..4410).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        std::fs::write(
            &src,
            niruaudio::wav::write(44100, 16, false, std::slice::from_ref(&x)),
        )
        .unwrap();
        let rel = import(&d, &src, 48000).unwrap();
        assert_eq!(rel, "media/in.wav");
        let m = Media::open(&d.join(&rel)).unwrap();
        assert_eq!(m.rate, 48000);
        assert!((m.frames as i64 - 4800).abs() <= 1);
        let _ = std::fs::remove_dir_all(d);
    }
}
