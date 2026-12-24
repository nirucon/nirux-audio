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
    thread: Option<std::thread::JoinHandle<Result<u64, String>>>,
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

    /// `create`, with a test disk that is full after `cap` bytes of audio.
    pub fn create_capped(
        path: &Path,
        channels: usize,
        rate: u32,
        seconds: f32,
        disk_cap: Option<u64>,
    ) -> Result<(StreamWriter, StreamTap), String> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let mut f = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        f.write_all(&float_header(channels as u16, rate, 0))
            .map_err(|e| e.to_string())?;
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
pub struct Peaks {
    pub channels: usize,
    pub step: u64,
    pub data: Vec<Vec<(i8, i8)>>,
}

impl Peaks {
    pub fn compute(m: &Media) -> Peaks {
        let n = m.frames.div_ceil(PEAK_STEP) as usize;
        let mut data = vec![Vec::with_capacity(n); m.channels];
        let q = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
        for i in 0..n as u64 {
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
        Peaks {
            channels: m.channels,
            step: PEAK_STEP,
            data,
        }
    }

    /// The file a media file's overview is cached in.
    pub fn path_for(media: &Path) -> PathBuf {
        let mut p = media.as_os_str().to_owned();
        p.push(".peaks");
        PathBuf::from(p)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut b = Vec::new();
        b.extend_from_slice(b"NPK1");
        b.push(self.channels as u8);
        b.extend_from_slice(&(self.step as u32).to_le_bytes());
        let n = self.data.first().map(|d| d.len()).unwrap_or(0);
        b.extend_from_slice(&(n as u32).to_le_bytes());
        for d in &self.data {
            for &(lo, hi) in d {
                b.push(lo as u8);
                b.push(hi as u8);
            }
        }
        let tmp = path.with_extension("peaks.part");
        std::fs::write(&tmp, b).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, path).map_err(|e| e.to_string())
    }

    pub fn load(path: &Path) -> Option<Peaks> {
        let b = std::fs::read(path).ok()?;
        if b.len() < 13 || &b[0..4] != b"NPK1" {
            return None;
        }
        let channels = b[4] as usize;
        let step = u32::from_le_bytes([b[5], b[6], b[7], b[8]]) as u64;
        let n = u32::from_le_bytes([b[9], b[10], b[11], b[12]]) as usize;
        if b.len() < 13 + channels * n * 2 || channels == 0 {
            return None;
        }
        let mut data = Vec::with_capacity(channels);
        for c in 0..channels {
            let at = 13 + c * n * 2;
            data.push(
                (0..n)
                    .map(|i| (b[at + i * 2] as i8, b[at + i * 2 + 1] as i8))
                    .collect(),
            );
        }
        Some(Peaks {
            channels,
            step,
            data,
        })
    }

    /// The overview of a media file: from its cache when that is newer than
    /// the file, else computed and cached.
    pub fn for_file(media: &Path) -> Option<Peaks> {
        let pp = Peaks::path_for(media);
        let newer = |a: &Path, b: &Path| -> bool {
            let ma = std::fs::metadata(a).and_then(|m| m.modified()).ok();
            let mb = std::fs::metadata(b).and_then(|m| m.modified()).ok();
            matches!((ma, mb), (Some(x), Some(y)) if x >= y)
        };
        if newer(&pp, media) {
            if let Some(p) = Peaks::load(&pp) {
                return Some(p);
            }
        }
        let m = Media::open(media).ok()?;
        let p = Peaks::compute(&m);
        let _ = p.save(&pp);
        Some(p)
    }
}

/// Import an audio file (WAV, AIFF, FLAC, Ogg, MP3) into the project's
/// media folder as 32-bit float WAV at `rate` (resampled when it differs).
/// Returns the path relative to the project folder.
pub fn import(project_dir: &Path, src: &Path, rate: u32) -> Result<String, String> {
    let (chans, src_rate) = niruaudio::audiofile::decode(src)?;
    if chans.is_empty() || chans[0].is_empty() {
        return Err("the file has no audio".into());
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
    Ok(format!("media/{name}"))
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
        let again = Peaks::load(&Peaks::path_for(&p)).unwrap();
        assert_eq!(again.data, pk.data);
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
