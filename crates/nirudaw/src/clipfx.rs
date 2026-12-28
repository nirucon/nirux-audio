//! Clip effects: reverse, half speed, extreme stretch and transpose.
//! They never change a clip's audio in place: the result is rendered (on
//! a worker thread, for audio) into a new take of the clip, so the
//! original take stays one click away and the whole change is one undo
//! step. MIDI clips get the same effects on their notes at once.
//!
//! - Reverse plays the take backwards.
//! - Half speed is tape at half speed: twice as long, an octave lower.
//! - Stretch is a paulstretch-like spectral smear: windows of about 0.2 s
//!   keep their spectrum and get random phases, laid out `factor` times
//!   slower (x4 to x50), the same phases on both channels so the stereo
//!   image holds.
//! - Transpose shifts the pitch by semitones and keeps the length: a
//!   phase vocoder stretches by the pitch ratio, then a windowed-sinc
//!   resampler brings it back to the length.
//!
//! 1.10.0 texture: REVERSE REVERB, TAPE STOP, TAPE START, VARISPEED,
//! FREEZE and LOFI render the same way; their sound is in `texture`.
use crate::model::{CcLane, MidiTake};
use niruaudio::dsp::fft::{Complex, Fft};
use serde::{Deserialize, Serialize};

/// The longest result (minutes): a x50 stretch of a long clip stops here.
pub const MAX_MINUTES: f64 = 30.0;
pub const STRETCH_MIN: f32 = 2.0;
pub const STRETCH_MAX: f32 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipFx {
    Reverse,
    HalfSpeed,
    /// Paulstretch-like, `factor` times longer (2 to 50).
    Stretch {
        factor: f32,
    },
    /// Semitones up (+) or down (-), the length kept (fractions are
    /// cents: 2.3 is two semitones and 30 cents).
    Transpose {
        semitones: f32,
    },
    /// STRETCH TO TEMPO: audio played at `from_bpm` laid onto the
    /// project's tempo map (the pitch kept). Rendered with the map
    /// (`stretch_map`); `process` alone stretches by `ratio`.
    Tempo {
        from_bpm: f32,
        ratio: f32,
    },
    // 1.10.0 texture
    /// REVERSE REVERB: a reverb of `secs` swelling into every sound
    /// (the swell starts `secs` before the audio). `space` indexes
    /// `texture::SPACES`, `tone` 0 dark to 1 bright, `dry` the level of
    /// the audio itself (0..1).
    RevVerb {
        secs: f32,
        space: u8,
        tone: f32,
        dry: f32,
    },
    /// TAPE STOP: speed and pitch ramp down to a stop over the last
    /// `secs` (`texture::CURVES`), the length kept.
    TapeStop {
        secs: f32,
        curve: u8,
    },
    /// TAPE START: up from a stop over the first `secs`; `in_time` the
    /// audio after the ramp keeps its timing, else it starts from the
    /// first frame and the rest comes later.
    TapeStart {
        secs: f32,
        curve: u8,
        in_time: bool,
    },
    /// VARISPEED: pitch and length together (-24 to +12 semitones,
    /// fractions are cents: 25 % to 200 % speed).
    Varispeed {
        semitones: f32,
    },
    /// FREEZE: `grab_ms` from frame `at` of the take held as a texture
    /// `secs` long: spectral, or a grain cloud (`grains`); `smear` 0..1,
    /// `drift` the pitch drift in cents.
    Freeze {
        at: u64,
        grab_ms: f32,
        secs: f32,
        smear: f32,
        drift: f32,
        grains: bool,
    },
    /// LOFI: bits, rate, tape and media in one go.
    Lofi(crate::texture::Lofi),
}

/// A pitch in semitones as the menus and take names write it: "+2",
/// "-1 30C" (cents rounded).
pub fn pitch_label(semitones: f32) -> String {
    let c = (semitones * 100.0).round() as i32;
    let (st, cents) = (c / 100, c % 100);
    match (st, cents) {
        (s, 0) => format!("{s:+}"),
        (0, c) => format!("{c:+}C"),
        (s, c) => format!("{s:+} {}C", c.abs()),
    }
}

impl ClipFx {
    // 1.10.0 texture
    /// One of the texture effects (rendered by `texture`).
    pub fn is_texture(&self) -> bool {
        matches!(
            self,
            ClipFx::RevVerb { .. }
                | ClipFx::TapeStop { .. }
                | ClipFx::TapeStart { .. }
                | ClipFx::Varispeed { .. }
                | ClipFx::Freeze { .. }
                | ClipFx::Lofi(_)
        )
    }

    /// Whether it makes sense on a MIDI clip (VARISPEED: the notes
    /// longer and moved; the others are sound only).
    pub fn for_midi(&self) -> bool {
        !self.is_texture() || matches!(self, ClipFx::Varispeed { .. })
    }

    /// The factor the length changes by (FREEZE and a delayed TAPE START
    /// depend on the take: 1 here, the render says).
    pub fn length_factor(&self) -> f64 {
        match self {
            ClipFx::Varispeed { semitones } => 1.0 / crate::texture::speed_of(*semitones),
            ClipFx::RevVerb { .. }
            | ClipFx::TapeStop { .. }
            | ClipFx::TapeStart { .. }
            | ClipFx::Freeze { .. }
            | ClipFx::Lofi(_) => 1.0,
            ClipFx::Reverse | ClipFx::Transpose { .. } => 1.0,
            ClipFx::Tempo { ratio, .. } => ratio.clamp(0.25, 4.0) as f64,
            ClipFx::HalfSpeed => 2.0,
            ClipFx::Stretch { factor } => factor.clamp(STRETCH_MIN, STRETCH_MAX) as f64,
        }
    }

    /// Words for the take name and the status line ("REV", "X8").
    pub fn tag(&self) -> String {
        match self {
            ClipFx::Reverse => "REV".into(),
            ClipFx::HalfSpeed => "HALF".into(),
            ClipFx::Stretch { factor } => format!("X{:.0}", factor.clamp(STRETCH_MIN, STRETCH_MAX)),
            ClipFx::Transpose { semitones } => format!("{} ST", pitch_label(*semitones)),
            ClipFx::Tempo { from_bpm, .. } => format!("{:.0} BPM", from_bpm),
            ClipFx::RevVerb { .. } => "RVERB".into(),
            ClipFx::TapeStop { .. } => "TSTOP".into(),
            ClipFx::TapeStart { .. } => "TSTART".into(),
            ClipFx::Varispeed { semitones } => format!("VARI {}", pitch_label(*semitones)),
            ClipFx::Freeze { grains, .. } => if *grains { "GRAINS" } else { "FREEZE" }.into(),
            ClipFx::Lofi(_) => "LOFI".into(),
        }
    }

    pub fn name(&self) -> String {
        match self {
            ClipFx::Reverse => "Reverse".into(),
            ClipFx::HalfSpeed => "Half speed".into(),
            ClipFx::Stretch { factor } => {
                format!("Stretch x{:.0}", factor.clamp(STRETCH_MIN, STRETCH_MAX))
            }
            ClipFx::Transpose { semitones } => {
                if (semitones - semitones.round()).abs() < 0.005 {
                    format!("Transpose {:+.0}", semitones.round())
                } else {
                    format!("Pitch {}", pitch_label(*semitones))
                }
            }
            ClipFx::Tempo { from_bpm, .. } => format!("Stretch from {from_bpm:.1} BPM"),
            ClipFx::RevVerb { .. } => "Reverse reverb".into(),
            ClipFx::TapeStop { .. } => "Tape stop".into(),
            ClipFx::TapeStart { .. } => "Tape start".into(),
            ClipFx::Varispeed { semitones } => format!(
                "Varispeed {} ({:.0} %)",
                pitch_label(*semitones),
                100.0 * crate::texture::speed_of(*semitones)
            ),
            ClipFx::Freeze { grains, .. } => if *grains { "Grain cloud" } else { "Freeze" }.into(),
            ClipFx::Lofi(_) => "Lofi".into(),
        }
    }

    /// What the menus offer.
    pub fn menu() -> Vec<ClipFx> {
        let mut v = vec![ClipFx::Reverse, ClipFx::HalfSpeed];
        for f in [4.0, 8.0, 16.0, 50.0] {
            v.push(ClipFx::Stretch { factor: f });
        }
        for s in [-12.0, -7.0, -5.0, -1.0, 1.0, 5.0, 7.0, 12.0] {
            v.push(ClipFx::Transpose { semitones: s });
        }
        v
    }
}

/// Render `fx` over `chans` (one or two channels of equal length) at
/// `rate`. `progress` gets 0..1. Errors when the result would be too long.
pub fn process(
    fx: ClipFx,
    chans: &[Vec<f32>],
    rate: u32,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<Vec<f32>>, String> {
    let len = chans.first().map(|c| c.len()).unwrap_or(0);
    if len == 0 {
        return Err("the take is empty".into());
    }
    // 1.10.0 texture: a whole clip, nothing before it.
    if fx.is_texture() {
        return crate::texture::render(fx, chans, &[], rate, true, progress);
    }
    let out_len = (len as f64 * fx.length_factor()).ceil();
    if out_len > MAX_MINUTES * 60.0 * rate as f64 {
        return Err(format!(
            "the result would be longer than {MAX_MINUTES:.0} minutes"
        ));
    }
    let out = match fx {
        ClipFx::Reverse => chans
            .iter()
            .map(|c| c.iter().rev().copied().collect())
            .collect(),
        ClipFx::HalfSpeed => {
            let n = chans.len().max(1) as f32;
            chans
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let r = resample(c, 2.0);
                    progress((i + 1) as f32 / n);
                    r
                })
                .collect()
        }
        ClipFx::Stretch { factor } => paulstretch(
            chans,
            factor.clamp(STRETCH_MIN, STRETCH_MAX) as f64,
            rate,
            progress,
        ),
        ClipFx::Tempo { ratio, .. } => {
            let r = ratio.clamp(0.25, 4.0) as f64;
            let n = chans.len().max(1) as f32;
            let out_len = (len as f64 * r).round() as usize;
            chans
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut sub = |f: f32| progress((i as f32 + f) / n);
                    vocoder_map(c, out_len, &|o| o / r, &mut sub)
                })
                .collect()
        }
        ClipFx::Transpose { semitones } => {
            let p = 2f64.powf(semitones.clamp(-24.0, 24.0) as f64 / 12.0);
            let n = chans.len().max(1) as f32;
            chans
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut sub = |f: f32| progress((i as f32 + f) / n);
                    let s = vocoder(c, p, &mut sub);
                    let mut r = resample(&s, 1.0 / p);
                    r.resize(len, 0.0);
                    r
                })
                .collect()
        }
        _ => return Err("not a clip effect".into()),
    };
    progress(1.0);
    let mut out: Vec<Vec<f32>> = out;
    for c in out.iter_mut() {
        for s in c.iter_mut() {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
        edge_fades(c, (rate as usize / 500).max(1));
    }
    Ok(out)
}

/// Short fades at both ends (no clicks where a window starts or ends).
fn edge_fades(x: &mut [f32], n: usize) {
    let n = n.min(x.len() / 2);
    let len = x.len();
    for k in 0..n {
        let g = k as f32 / n as f32;
        x[k] *= g;
        x[len - 1 - k] *= g;
    }
}

/// Windowed-sinc resampling by `ratio` (the output is `ratio` times as
/// long): ratio 2 plays it at half speed.
pub fn resample(x: &[f32], ratio: f64) -> Vec<f32> {
    resample_with(x, ratio, &mut |_| {})
}

// 1.10.0 texture
/// [`resample`] with progress (0..1).
pub fn resample_with(x: &[f32], ratio: f64, progress: &mut dyn FnMut(f32)) -> Vec<f32> {
    if (ratio - 1.0).abs() < 1e-9 || x.is_empty() {
        return x.to_vec();
    }
    let n = (x.len() as f64 * ratio).round() as usize;
    let cutoff = ratio.min(1.0);
    let half = 16i64;
    (0..n)
        .map(|i| {
            if i % 65536 == 0 {
                progress(i as f32 / n as f32);
            }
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

pub(crate) fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            (0.5 - 0.5 * a.cos()) as f32
        })
        .collect()
}

/// A small, fast and deterministic random source (the same render every
/// time for the same clip).
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The window for a spectral stretch: about 0.2 s, a power of two.
fn stretch_window(rate: u32) -> usize {
    ((rate as f64 * 0.2) as usize)
        .next_power_of_two()
        .clamp(2048, 32768)
}

/// Paulstretch: every output window takes the spectrum of the input at
/// `out / factor` with random phases (shared by the channels).
fn paulstretch(
    chans: &[Vec<f32>],
    factor: f64,
    rate: u32,
    progress: &mut dyn FnMut(f32),
) -> Vec<Vec<f32>> {
    let len = chans[0].len();
    let win = stretch_window(rate);
    let hop = win / 4;
    let out_len = (len as f64 * factor).ceil() as usize;
    let w = hann(win);
    let fft = Fft::new(win);
    let mut out = vec![vec![0.0f32; out_len + win]; chans.len()];
    let mut buf = vec![Complex::ZERO; win];
    let mut phases = vec![Complex::ZERO; win / 2 + 1];
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let frames = out_len.div_ceil(hop) + 1;
    // Hann analysis and synthesis at a quarter-window hop sum to 1.5.
    let norm = 1.0 / 1.5;
    for j in 0..frames {
        let o = j * hop;
        // The window is centred on the input position (so the first
        // output window starts on the clip's first sound).
        let centre = o as f64 / factor;
        let start = centre as i64 - (win / 2) as i64 + (hop as i64);
        for p in phases.iter_mut() {
            let a = std::f32::consts::TAU * rng.next();
            *p = Complex::new(a.cos(), a.sin());
        }
        for (ci, c) in chans.iter().enumerate() {
            for (k, b) in buf.iter_mut().enumerate() {
                let i = start + k as i64;
                let s = if i >= 0 && (i as usize) < len {
                    c[i as usize]
                } else {
                    0.0
                };
                *b = Complex::new(s * w[k], 0.0);
            }
            fft.forward(&mut buf);
            for k in 0..=win / 2 {
                let m = buf[k].norm_sqr().sqrt();
                let v = Complex::new(m * phases[k].re, m * phases[k].im);
                buf[k] = v;
                if k > 0 && k < win / 2 {
                    buf[win - k] = v.conj();
                }
            }
            buf[0].im = 0.0;
            buf[win / 2].im = 0.0;
            fft.inverse(&mut buf);
            let dst = &mut out[ci];
            for k in 0..win {
                if let Some(d) = dst.get_mut(o + k) {
                    *d += buf[k].re * w[k] * norm;
                }
            }
        }
        if j % 64 == 0 {
            progress(j as f32 / frames as f32);
        }
    }
    for c in out.iter_mut() {
        c.truncate(out_len);
    }
    out
}

fn wrap(a: f64) -> f64 {
    let t = std::f64::consts::TAU;
    a - t * (a / t).round()
}

/// A phase vocoder: `x` made `ratio` times as long at the same pitch.
fn vocoder(x: &[f32], ratio: f64, progress: &mut dyn FnMut(f32)) -> Vec<f32> {
    let out_len = (x.len() as f64 * ratio).ceil() as usize;
    vocoder_map(x, out_len, &|o| o / ratio, progress)
}

/// STRETCH TO TEMPO over channels: output sample `o` plays input sample
/// `map(o)` (a rising map; a tempo map makes it bend), `out_len` long.
pub fn stretch_map(
    chans: &[Vec<f32>],
    out_len: usize,
    map: &dyn Fn(f64) -> f64,
    progress: &mut dyn FnMut(f32),
) -> Vec<Vec<f32>> {
    let n = chans.len().max(1) as f32;
    let mut out: Vec<Vec<f32>> = chans
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut sub = |f: f32| progress((i as f32 + f) / n);
            vocoder_map(c, out_len, map, &mut sub)
        })
        .collect();
    for c in out.iter_mut() {
        for s in c.iter_mut() {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
    }
    out
}

/// The phase vocoder with a time map (identity phase locking: the bins
/// round a spectral peak keep their phase relation to it, so voices and
/// chords stay clear instead of phasey). Output sample `o` is centred on
/// input `map(o)` (1.5.1: until 1.5.0 every render through here came out
/// a quarter window, 1024 samples, late; takes rendered then keep that).
fn vocoder_map(
    x: &[f32],
    out_len: usize,
    map: &dyn Fn(f64) -> f64,
    progress: &mut dyn FnMut(f32),
) -> Vec<f32> {
    const WIN: usize = 4096;
    let centred = |o: f64| map(o + (WIN / 2) as f64) - (WIN / 4) as f64;
    vocoder_map_win(x, out_len, &centred, WIN, progress)
}

// 1.5.1 align
/// [`vocoder_map`] with its own window (a power of two, hop a quarter of
/// it). Frame `j` reads the input from `map(j * win / 4) - win / 4`, so
/// a caller that wants output sample `o` centred on input `m(o)` passes
/// `map(o) = m(o + win / 2) - win / 4` (`align::render_warp` does).
pub(crate) fn vocoder_map_win(
    x: &[f32],
    out_len: usize,
    map: &dyn Fn(f64) -> f64,
    win: usize,
    progress: &mut dyn FnMut(f32),
) -> Vec<f32> {
    let hs = win / 4;
    let len = x.len();
    let w = hann(win);
    let fft = Fft::new(win);
    let mut out = vec![0.0f32; out_len + win];
    let mut buf = vec![Complex::ZERO; win];
    let half = win / 2;
    let mut prev = vec![0.0f64; half + 1];
    let mut acc = vec![0.0f64; half + 1];
    let frames = out_len.div_ceil(hs) + 1;
    let mut last_pos: Option<i64> = None;
    let mut mag = vec![0.0f64; half + 1];
    let mut phs = vec![0.0f64; half + 1];
    let mut peak_of = vec![0usize; half + 1];
    for j in 0..frames {
        let pos = map((j * hs) as f64).round() as i64 - (win / 2) as i64 + hs as i64;
        for (k, b) in buf.iter_mut().enumerate() {
            let i = pos + k as i64;
            let s = if i >= 0 && (i as usize) < len {
                x[i as usize]
            } else {
                0.0
            };
            *b = Complex::new(s * w[k], 0.0);
        }
        fft.forward(&mut buf);
        let step = last_pos.map(|l| (pos - l) as f64);
        for k in 0..=half {
            let (re, im) = (buf[k].re as f64, buf[k].im as f64);
            mag[k] = (re * re + im * im).sqrt();
            phs[k] = im.atan2(re);
        }
        // Peaks and the peak each bin belongs to (nearest).
        let mut k = 0;
        let mut peaks: Vec<usize> = Vec::new();
        while k <= half {
            let l = if k > 0 { mag[k - 1] } else { -1.0 };
            let r = if k < half { mag[k + 1] } else { -1.0 };
            if mag[k] > l && mag[k] >= r {
                peaks.push(k);
            }
            k += 1;
        }
        if peaks.is_empty() {
            peaks.push(0);
        }
        let mut pi = 0;
        for (k, p) in peak_of.iter_mut().enumerate() {
            while pi + 1 < peaks.len()
                && (peaks[pi + 1] as i64 - k as i64).abs() < (peaks[pi] as i64 - k as i64).abs()
            {
                pi += 1;
            }
            *p = peaks[pi];
        }
        for &k in &peaks {
            let omega = std::f64::consts::TAU * k as f64 / win as f64;
            match step {
                Some(st) if st > 0.0 => {
                    let d = wrap(phs[k] - prev[k] - omega * st);
                    let freq = omega + d / st;
                    acc[k] = wrap(acc[k] + freq * hs as f64);
                }
                _ => acc[k] = phs[k],
            }
        }
        for k in 0..=half {
            let p = peak_of[k];
            if p != k {
                acc[k] = acc[p] + (phs[k] - phs[p]);
            }
            if step.is_none() {
                acc[k] = phs[k];
            }
        }
        prev.copy_from_slice(&phs);
        for k in 0..=half {
            let mag = mag[k];
            let v = Complex::new((mag * acc[k].cos()) as f32, (mag * acc[k].sin()) as f32);
            buf[k] = v;
            if k > 0 && k < half {
                buf[win - k] = v.conj();
            }
        }
        buf[0].im = 0.0;
        buf[half].im = 0.0;
        fft.inverse(&mut buf);
        let o = j * hs;
        for k in 0..win {
            if let Some(d) = out.get_mut(o + k) {
                *d += buf[k].re * w[k] / 1.5;
            }
        }
        last_pos = Some(pos);
        if j % 64 == 0 {
            progress(j as f32 / frames as f32);
        }
    }
    out.truncate(out_len);
    out
}

/// The same effect on a MIDI take of length `len` (beats): the new take
/// and its length. Stretch and half speed spread the notes out; transpose
/// moves keys (and keeps them in 0..127).
pub fn midi(fx: ClipFx, take: &MidiTake, len: f64) -> (MidiTake, f64) {
    if matches!(fx, ClipFx::Tempo { .. }) || !fx.for_midi() {
        // MIDI is in beats: it follows the tempo already (and the texture
        // effects are sound only).
        return (take.clone(), len);
    }
    let f = fx.length_factor();
    let new_len = len * f;
    let mut t = take.clone();
    match fx {
        ClipFx::Tempo { .. } => {}
        // 1.10.0 texture: VARISPEED longer and lower (or shorter and
        // higher) like tape; the keys move by whole semitones.
        ClipFx::Varispeed { semitones } => {
            for n in t.notes.iter_mut() {
                n.0 *= f;
                n.1 *= f;
            }
            for l in t.cc.iter_mut() {
                for p in l.points.iter_mut() {
                    p.0 *= f;
                }
            }
            let s = semitones.round() as i32;
            for n in t.notes.iter_mut() {
                n.2 = (n.2 as i32 + s).clamp(0, 127) as u8;
            }
            for l in t.cc.iter_mut() {
                if let Some(k) = l.key.as_mut() {
                    *k = (*k as i32 + s).clamp(0, 127) as u8;
                }
            }
        }
        ClipFx::RevVerb { .. }
        | ClipFx::TapeStop { .. }
        | ClipFx::TapeStart { .. }
        | ClipFx::Freeze { .. }
        | ClipFx::Lofi(_) => {}
        ClipFx::Reverse => {
            for n in t.notes.iter_mut() {
                n.0 = (len - (n.0 + n.1)).max(0.0);
            }
            for l in t.cc.iter_mut() {
                rev_lane(l, len);
            }
        }
        ClipFx::HalfSpeed | ClipFx::Stretch { .. } => {
            for n in t.notes.iter_mut() {
                n.0 *= f;
                n.1 *= f;
            }
            for l in t.cc.iter_mut() {
                for p in l.points.iter_mut() {
                    p.0 *= f;
                }
            }
        }
        ClipFx::Transpose { semitones } => {
            let s = semitones.round() as i32;
            for n in t.notes.iter_mut() {
                n.2 = (n.2 as i32 + s).clamp(0, 127) as u8;
            }
            // Poly aftertouch stays with its notes.
            for l in t.cc.iter_mut() {
                if let Some(k) = l.key.as_mut() {
                    *k = (*k as i32 + s).clamp(0, 127) as u8;
                }
            }
        }
    }
    t.sort();
    (t, new_len)
}

fn rev_lane(l: &mut CcLane, len: f64) {
    for p in l.points.iter_mut() {
        p.0 = (len - p.0).max(0.0);
    }
    l.points.reverse();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Note;

    // 1.5.1 integ
    /// Where a click lands after the phase-vocoder tools: STRETCH TO TEMPO
    /// (ratio 1.0, 0.9, 1.1), the tempo-map stretch and PITCH keep an
    /// attack at its time (1 ms at ratio 1, 3 ms of smear otherwise), not
    /// a quarter window (21 ms) late as until 1.5.0.
    #[test]
    fn vocoder_tools_keep_an_attack_on_time() {
        let rate = 48_000u32;
        let at = 30_000usize;
        let mut x = vec![0.0f32; 3 * rate as usize];
        // A short decaying burst (a click with some body).
        for k in 0..2400 {
            let e = (-(k as f32) / 300.0).exp();
            x[at + k] = 0.8 * e * (std::f32::consts::TAU * 1500.0 * k as f32 / rate as f32).sin();
        }
        // The attack: where the burst first reaches half its peak (a
        // stretch smears a little energy ahead of it, far below that).
        let onset = |y: &[f32]| {
            let pk = y.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            y.iter().position(|v| v.abs() > 0.5 * pk).unwrap() as f64
        };
        let ms = |d: f64| d * 1000.0 / rate as f64;
        for r in [1.0f32, 0.9, 1.1] {
            let y = process(
                ClipFx::Tempo {
                    from_bpm: 120.0,
                    ratio: r,
                },
                std::slice::from_ref(&x),
                rate,
                &mut |_| {},
            )
            .unwrap();
            let want = at as f64 * r as f64;
            let got = onset(&y[0]);
            eprintln!(
                "tempo {r}: onset {got} want {want} ({:+.2} ms)",
                ms(got - want)
            );
            // A stretched attack smears a little (the window is 85 ms).
            let tol = if r == 1.0 { 1.0 } else { 3.0 };
            assert!(
                ms(got - want).abs() < tol,
                "tempo {r}: {:+.2} ms",
                ms(got - want)
            );
        }
        let y = stretch_map(std::slice::from_ref(&x), x.len(), &|o| o, &mut |_| {});
        let got = onset(&y[0]);
        eprintln!("map: onset {got} ({:+.2} ms)", ms(got - at as f64));
        assert!(
            ms(got - at as f64).abs() < 1.0,
            "map {:+.2} ms",
            ms(got - at as f64)
        );
        for st in [0.0f32, 5.0, -7.0] {
            let y = process(
                ClipFx::Transpose { semitones: st },
                std::slice::from_ref(&x),
                rate,
                &mut |_| {},
            )
            .unwrap();
            let got = onset(&y[0]);
            eprintln!("pitch {st}: onset {got} ({:+.2} ms)", ms(got - at as f64));
            // Down, the vocoder's own smear is stretched by the resampler
            // (-7 semitones: about 7 ms early at half the peak).
            let tol = if st < 0.0 { 8.0 } else { 3.0 };
            assert!(
                ms(got - at as f64).abs() < tol,
                "pitch {st}: {:+.2} ms",
                ms(got - at as f64)
            );
        }
    }

    fn sine(f: f32, secs: f32, rate: u32) -> Vec<f32> {
        (0..(secs * rate as f32) as usize)
            .map(|i| 0.5 * (std::f32::consts::TAU * f * i as f32 / rate as f32).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// The strongest frequency (zero crossings over the middle half).
    fn freq(x: &[f32], rate: u32) -> f32 {
        let m = &x[x.len() / 4..x.len() * 3 / 4];
        let z = m.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        z as f32 * rate as f32 / m.len() as f32
    }

    #[test]
    fn reverse_plays_backwards() {
        let x: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        let y = process(
            ClipFx::Reverse,
            std::slice::from_ref(&x),
            48_000,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(y[0].len(), 1000);
        assert!((y[0][500] - x[499]).abs() < 1e-6);
    }

    #[test]
    fn half_speed_is_twice_as_long_an_octave_down() {
        let x = sine(440.0, 1.0, 48_000);
        let y = process(ClipFx::HalfSpeed, &[x], 48_000, &mut |_| {}).unwrap();
        assert_eq!(y[0].len(), 96_000);
        let f = freq(&y[0], 48_000);
        assert!((f - 220.0).abs() < 3.0, "{f}");
    }

    #[test]
    fn stretch_keeps_the_pitch_and_the_level() {
        let x = sine(330.0, 1.0, 48_000);
        let mut last = 0.0;
        let y = process(
            ClipFx::Stretch { factor: 8.0 },
            &[x.clone(), x.clone()],
            48_000,
            &mut |p| last = p,
        )
        .unwrap();
        assert_eq!(last, 1.0);
        assert_eq!(y[0].len(), 8 * 48_000);
        let mid = &y[0][2 * 48_000..6 * 48_000];
        let f = freq(mid, 48_000);
        assert!((f - 330.0).abs() < 10.0, "{f}");
        let (a, b) = (rms(&x), rms(mid));
        assert!(b > a * 0.5 && b < a * 1.6, "{a} {b}");
        // The same phases on both channels: the image stays in the middle.
        assert!(y[0].iter().zip(&y[1]).all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn transpose_keeps_the_length_and_moves_the_pitch() {
        let x = sine(440.0, 1.0, 48_000);
        let y = process(
            ClipFx::Transpose { semitones: 12.0 },
            std::slice::from_ref(&x),
            48_000,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(y[0].len(), x.len());
        let f = freq(&y[0], 48_000);
        assert!((f - 880.0).abs() < 20.0, "{f}");
        let y = process(
            ClipFx::Transpose { semitones: -7.0 },
            std::slice::from_ref(&x),
            48_000,
            &mut |_| {},
        )
        .unwrap();
        let f = freq(&y[0], 48_000);
        let want = 440.0 * 2f32.powf(-7.0 / 12.0);
        assert!((f - want).abs() < 10.0, "{f} vs {want}");
        assert!(rms(&y[0][12_000..36_000]) > rms(&x) * 0.5);
    }

    #[test]
    fn too_long_a_result_is_refused() {
        let x = vec![0.1f32; 48_000 * 60];
        let e = process(ClipFx::Stretch { factor: 50.0 }, &[x], 48_000, &mut |_| {});
        assert!(e.is_err());
    }

    #[test]
    fn midi_effects_move_the_notes() {
        let t = MidiTake {
            notes: vec![Note(0.0, 1.0, 60, 100, 0), Note(2.0, 1.0, 64, 90, 0)],
            cc: Vec::new(),
        };
        let (r, l) = midi(ClipFx::Reverse, &t, 4.0);
        assert_eq!(l, 4.0);
        assert_eq!(r.notes[0].0, 1.0);
        assert_eq!(r.notes[0].2, 64);
        assert_eq!(r.notes[1].0, 3.0);
        let (s, l) = midi(ClipFx::Stretch { factor: 4.0 }, &t, 4.0);
        assert_eq!(l, 16.0);
        assert_eq!(s.notes[1].0, 8.0);
        assert_eq!(s.notes[1].1, 4.0);
        let (h, l) = midi(ClipFx::HalfSpeed, &t, 4.0);
        assert_eq!(l, 8.0);
        assert_eq!(h.notes[1].0, 4.0);
        let (p, _) = midi(ClipFx::Transpose { semitones: -5.0 }, &t, 4.0);
        assert_eq!(p.notes[0].2, 55);
    }
}
