//! Disk streaming for big kits. Each sample keeps its head in RAM; when a
//! hit plays past it, the voice reads the rest from a slot of a pool of
//! preallocated buffers that the streamer thread fills from the WAV or
//! FLAC files (converted to the host rate when the kit is at another).
//! The pool, its lock-free protocol and the streamer thread are shared
//! with NIRUSAMPLE in `niruaudio::stream`; this file reads a kit's
//! samples, whose mic channels may come from several files.
use crate::kit::KitData;
pub use niruaudio::stream::{wait_filled, FileCache, Pool, Scratch, Source, CHUNK, K};

/// Hits that can stream at once (more play their head and fade).
pub const SLOTS: usize = 32;

/// The streamer thread of an instance (kits).
pub type Streamer = niruaudio::stream::Streamer<KitData>;

/// Its thread name.
pub const THREAD: &str = "nirudrums-stream";

impl Source for KitData {
    fn id(&self) -> u32 {
        self.id
    }

    fn extent(&self, sample: usize) -> Option<(usize, usize)> {
        self.samples.get(sample).map(|s| (s.head_len, s.frames))
    }

    fn fill(
        &self,
        sample: usize,
        start: usize,
        count: usize,
        buf: &mut [f32],
        stride: usize,
        files: &mut FileCache,
        scratch: &mut Scratch,
    ) {
        if let Some(smp) = self.samples.get(sample) {
            fill(self, smp, start, count, buf, stride, files, scratch);
        }
    }
}

/// Frames `start..start + count` (at the rate the sample plays) of every
/// mic channel of `smp` into `buf`, planar with `stride` frames per
/// channel. Converted samples read the input frames the filter needs and
/// resample them (see `niruaudio::stream::resample`), so any range equals
/// the same frames of the whole sample. The loader reads heads and whole
/// samples with this too.
#[allow(clippy::too_many_arguments)]
pub fn fill(
    kit: &KitData,
    smp: &crate::kit::Sample,
    start: usize,
    count: usize,
    buf: &mut [f32],
    stride: usize,
    files: &mut FileCache,
    sc: &mut Scratch,
) {
    let nch = smp.chans.len().min(crate::kit::MAX_CH);
    let rs = kit.resampler(smp);
    let (x0, xlen) = match rs {
        Some(r) => r.in_range(start, count),
        None => (start as i64, count),
    };
    let src_frames = if rs.is_some() {
        smp.src_frames
    } else {
        smp.frames
    };
    let mut win = std::mem::take(&mut sc.win);
    win.clear();
    win.resize(nch * xlen, 0.0);
    // Input frames a..b exist; the rest of the window stays silent.
    let a = x0.max(0) as usize;
    let b = ((x0 + xlen as i64).max(0) as usize).min(src_frames);
    let skip = (a as i64 - x0) as usize;
    let mut done = [false; crate::kit::MAX_CH];
    for c0 in 0..nch {
        if done[c0] || a >= b {
            continue;
        }
        let sc0 = smp.chans[c0];
        // Every channel of this sample from the same file in one read.
        let mut wanted = [0usize; crate::kit::MAX_CH];
        let mut dest = [0usize; crate::kit::MAX_CH];
        let mut n = 0;
        for (c, o) in smp.chans.iter().enumerate().take(nch).skip(c0) {
            if o.file == sc0.file && !done[c] {
                done[c] = true;
                wanted[n] = o.file_ch as usize;
                dest[n] = c;
                n += 1;
            }
        }
        let Some(info) = kit.files.get(sc0.file as usize) else {
            continue;
        };
        // 2.0: the files of one hit may differ in length (a far mic rings
        // longer than the close one): each is read to its own end.
        let b = b.min(info.header.frames);
        if a >= b {
            continue;
        }
        if let Some(f) = files.get(kit.id, sc0.file, &info.path) {
            info.read(f, a, b - a, &wanted[..n], &mut sc.io, |k, fr, v| {
                win[dest[k] * xlen + skip + fr] = v;
            });
        }
    }
    for c in 0..nch {
        let x = &win[c * xlen..(c + 1) * xlen];
        let o = &mut buf[c * stride..c * stride + count];
        match rs {
            Some(r) => r.render(x, x0, start, o),
            None => o.copy_from_slice(x),
        }
    }
    sc.win = win;
}
