//! Capture: the audio thread writes the track's input and where the host
//! was into a lock-free ring (atomics only, fixed size); the worker thread
//! reads it, keeps the take and saves it to the library as a small binary
//! file. A take maps the host's song position (quarter notes) to its own
//! samples through anchors (the start and every tempo change).
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Ring capacity in samples (about 10 s at 48 kHz).
pub const SAMPLES: usize = 1 << 19;
const EVENTS: usize = 4096;

pub const EV_START: u64 = 1;
pub const EV_TEMPO: u64 = 2;
pub const EV_END: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub kind: u64,
    /// The ring's sample count when the event happened.
    pub at: u64,
    pub beat: f64,
    pub tempo: f64,
}

pub struct Ring {
    data: Box<[AtomicU32]>,
    ev: Box<[[AtomicU64; 4]]>,
    w: AtomicU64,
    r: AtomicU64,
    ew: AtomicU64,
    er: AtomicU64,
}

impl Default for Ring {
    fn default() -> Self {
        Ring {
            data: (0..SAMPLES).map(|_| AtomicU32::new(0)).collect(),
            ev: (0..EVENTS)
                .map(|_| std::array::from_fn(|_| AtomicU64::new(0)))
                .collect(),
            w: AtomicU64::new(0),
            r: AtomicU64::new(0),
            ew: AtomicU64::new(0),
            er: AtomicU64::new(0),
        }
    }
}

impl Ring {
    /// Samples written so far (audio thread).
    pub fn written(&self) -> u64 {
        self.w.load(Ordering::Relaxed)
    }

    /// Audio thread: append samples; false (nothing written) when full.
    pub fn push(&self, x: &[f32]) -> bool {
        let w = self.w.load(Ordering::Relaxed);
        let r = self.r.load(Ordering::Acquire);
        if (w - r) as usize + x.len() > SAMPLES {
            return false;
        }
        for (k, s) in x.iter().enumerate() {
            self.data[(w as usize + k) & (SAMPLES - 1)].store(s.to_bits(), Ordering::Relaxed);
        }
        self.w.store(w + x.len() as u64, Ordering::Release);
        true
    }

    /// Audio thread: an event; false when the event ring is full.
    pub fn event(&self, e: Event) -> bool {
        let w = self.ew.load(Ordering::Relaxed);
        let r = self.er.load(Ordering::Acquire);
        if (w - r) as usize >= EVENTS {
            return false;
        }
        let slot = &self.ev[w as usize % EVENTS];
        slot[0].store(e.kind, Ordering::Relaxed);
        slot[1].store(e.at, Ordering::Relaxed);
        slot[2].store(e.beat.to_bits(), Ordering::Relaxed);
        slot[3].store(e.tempo.to_bits(), Ordering::Relaxed);
        self.ew.store(w + 1, Ordering::Release);
        true
    }

    /// Worker: the next event, if any.
    pub fn next_event(&self) -> Option<Event> {
        let r = self.er.load(Ordering::Relaxed);
        if r >= self.ew.load(Ordering::Acquire) {
            return None;
        }
        let slot = &self.ev[r as usize % EVENTS];
        let e = Event {
            kind: slot[0].load(Ordering::Relaxed),
            at: slot[1].load(Ordering::Relaxed),
            beat: f64::from_bits(slot[2].load(Ordering::Relaxed)),
            tempo: f64::from_bits(slot[3].load(Ordering::Relaxed)),
        };
        self.er.store(r + 1, Ordering::Release);
        Some(e)
    }

    /// Worker: the sample count read so far.
    pub fn read_pos(&self) -> u64 {
        self.r.load(Ordering::Relaxed)
    }

    /// Worker: read samples up to `until` (or all written) into `out`
    /// (when given; otherwise they are skipped).
    pub fn read_until(&self, until: Option<u64>, mut out: Option<&mut Vec<f32>>) {
        let w = self.w.load(Ordering::Acquire);
        let end = until.map_or(w, |u| u.min(w));
        let mut r = self.r.load(Ordering::Relaxed);
        while r < end {
            if let Some(o) = out.as_deref_mut() {
                o.push(f32::from_bits(
                    self.data[r as usize & (SAMPLES - 1)].load(Ordering::Relaxed),
                ));
            }
            r += 1;
        }
        self.r.store(r, Ordering::Release);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Sample of the take.
    pub idx: u64,
    /// Host position there, in quarter notes.
    pub beat: f64,
    pub tempo: f64,
}

/// The take's sample (fractional) at host position `beat`.
pub fn index_at(anchors: &[Anchor], beat: f64, sr: f64) -> Option<f64> {
    let first = anchors.first()?;
    let k = anchors.partition_point(|a| a.beat <= beat);
    let a = if k == 0 { first } else { &anchors[k - 1] };
    let tempo = if a.tempo > 1.0 { a.tempo } else { 120.0 };
    Some(a.idx as f64 + (beat - a.beat) * 60.0 / tempo * sr)
}

/// A captured take.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Take {
    pub sr: f32,
    pub audio: Vec<f32>,
    pub anchors: Vec<Anchor>,
}

const MAGIC: &[u8; 8] = b"NTTAKE1\n";

impl Take {
    pub fn seconds(&self) -> f32 {
        self.audio.len() as f32 / self.sr.max(1.0)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut b: Vec<u8> = Vec::with_capacity(32 + self.audio.len() * 4);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&self.sr.to_le_bytes());
        b.extend_from_slice(&(self.anchors.len() as u32).to_le_bytes());
        b.extend_from_slice(&(self.audio.len() as u64).to_le_bytes());
        for a in &self.anchors {
            b.extend_from_slice(&a.idx.to_le_bytes());
            b.extend_from_slice(&a.beat.to_le_bytes());
            b.extend_from_slice(&a.tempo.to_le_bytes());
        }
        for s in &self.audio {
            b.extend_from_slice(&s.to_le_bytes());
        }
        let tmp = path.with_extension("part");
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&b)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, path)
    }

    pub fn load(path: &Path) -> io::Result<Take> {
        let mut f = std::fs::File::open(path)?;
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a NIRUTUNE take");
        if b.len() < 24 || &b[..8] != MAGIC {
            return Err(bad());
        }
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let u64_at = |i: usize| {
            let mut a = [0u8; 8];
            a.copy_from_slice(&b[i..i + 8]);
            u64::from_le_bytes(a)
        };
        let sr = f32::from_bits(u32_at(8));
        let na = u32_at(12) as usize;
        let len = u64_at(16) as usize;
        let need = 24 + na * 24 + len * 4;
        if b.len() < need || !(4000.0..=768000.0).contains(&sr) {
            return Err(bad());
        }
        let mut anchors = Vec::with_capacity(na);
        for k in 0..na {
            let i = 24 + k * 24;
            anchors.push(Anchor {
                idx: u64_at(i),
                beat: f64::from_bits(u64_at(i + 8)),
                tempo: f64::from_bits(u64_at(i + 16)),
            });
        }
        let base = 24 + na * 24;
        let audio = (0..len)
            .map(|k| f32::from_bits(u32_at(base + k * 4)))
            .map(|s| if s.is_finite() { s } else { 0.0 })
            .collect();
        Ok(Take { sr, audio, anchors })
    }

    /// The same take at another sample rate (cubic interpolation).
    pub fn resampled(&self, sr: f32) -> Take {
        if (sr - self.sr).abs() < 0.5 || self.audio.is_empty() {
            return self.clone();
        }
        let ratio = self.sr as f64 / sr as f64;
        let n = ((self.audio.len() as f64) / ratio).floor() as usize;
        let x = &self.audio;
        let at = |i: i64| x[i.clamp(0, x.len() as i64 - 1) as usize];
        let audio = (0..n)
            .map(|k| {
                let p = k as f64 * ratio;
                let i = p.floor() as i64;
                let f = (p - i as f64) as f32;
                let (y0, y1, y2, y3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
                let c1 = 0.5 * (y2 - y0);
                let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
                let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
                ((c3 * f + c2) * f + c1) * f + y1
            })
            .collect();
        let anchors = self
            .anchors
            .iter()
            .map(|a| Anchor {
                idx: (a.idx as f64 / ratio).round() as u64,
                ..*a
            })
            .collect();
        Take { sr, audio, anchors }
    }
}
