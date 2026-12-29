//! Synthetic drums and percussion for tests, examples and listening sets:
//! kick, snare, tom and conga hits with known onsets, bleed and noise.
//! Deterministic (seeded), no samples needed or shipped.
use niruaudio::dsp::{Biquad, Noise, Shape};
use std::f32::consts::TAU;

/// The drum sounds the kit makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drum {
    Kick,
    Snare,
    Tom,
    FloorTom,
    CongaOpen,
    CongaSlap,
    CongaMute,
    HiHat,
}

/// One hit: its true onset (samples), its peak (linear) and a variation
/// seed.
#[derive(Clone, Copy, Debug)]
pub struct TrueHit {
    pub drum: Drum,
    pub pos: usize,
    pub gain: f32,
}

/// One drum hit, `len` samples at `sr`, starting at sample 0 with its
/// attack; `vary` (any number) moves the pitch and decay a little, like a
/// player's hand.
pub fn hit(drum: Drum, sr: f32, len: usize, vary: u32) -> Vec<f32> {
    let mut rng = Noise::new(0x51ed_270b ^ vary.wrapping_mul(2_246_822_519));
    let j = |rng: &mut Noise, amt: f32| 1.0 + amt * rng.next();
    let mut out = vec![0.0f32; len];
    let mut noise = Noise::new(vary.wrapping_mul(747_796_405).max(1));
    let mut bp = Biquad::default();
    let mut bp2 = Biquad::default();
    let (f0, f1, drop_ms, dec_ms, noise_amt, noise_dec_ms, nf) = match drum {
        Drum::Kick => (
            52.0 * j(&mut rng, 0.03),
            150.0,
            18.0,
            240.0,
            0.25,
            6.0,
            3000.0,
        ),
        Drum::Snare => (
            190.0 * j(&mut rng, 0.03),
            260.0,
            8.0,
            90.0,
            0.9,
            140.0,
            4500.0,
        ),
        Drum::Tom => (
            140.0 * j(&mut rng, 0.02),
            175.0,
            30.0,
            380.0,
            0.15,
            25.0,
            2500.0,
        ),
        Drum::FloorTom => (
            88.0 * j(&mut rng, 0.02),
            110.0,
            35.0,
            520.0,
            0.12,
            25.0,
            2000.0,
        ),
        Drum::CongaOpen => (
            330.0 * j(&mut rng, 0.02),
            345.0,
            10.0,
            260.0,
            0.12,
            8.0,
            3000.0,
        ),
        Drum::CongaSlap => (
            420.0 * j(&mut rng, 0.03),
            430.0,
            4.0,
            45.0,
            1.0,
            35.0,
            4200.0,
        ),
        Drum::CongaMute => (
            300.0 * j(&mut rng, 0.02),
            310.0,
            6.0,
            22.0,
            0.3,
            10.0,
            1500.0,
        ),
        Drum::HiHat => (0.0, 0.0, 1.0, 1.0, 1.0, 70.0, 9000.0),
    };
    let mut click = Biquad::default();
    click.design(Shape::HighPass, sr, 1200.0, 0.7, 0.0);
    bp.design(Shape::HighPass, sr, nf * 0.5, 0.7, 0.0);
    bp2.design(Shape::LowPass, sr, nf * 2.0, 0.7, 0.0);
    let dec = dec_ms * j(&mut rng, 0.12);
    let mut ph = 0.0f32;
    let att = (0.0006 * sr).max(1.0);
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let a = (i as f32 / att).min(1.0);
        let f = f0 + (f1 - f0) * (-t * 1000.0 / drop_ms).exp();
        ph += f / sr;
        if ph >= 1.0 {
            ph -= 1.0;
        }
        // A real skin: the strike is a few dB over the ring that follows
        // (a fast first fall, then the long ring), and the stick or beater
        // adds a short broadband click.
        let body = 0.45 * (-t * 1000.0 / 10.0).exp() + 0.55 * (-t * 1000.0 / dec).exp();
        let tone = if f0 > 0.0 {
            (TAU * ph).sin() * body
        } else {
            0.0
        };
        let w = noise.next();
        let n = bp2.tick(bp.tick(w)) * noise_amt * (-t * 1000.0 / noise_dec_ms).exp();
        let stick = click.tick(w) * 1.4 * (-t * 1000.0 / 1.2).exp();
        *o = a * (tone + n + stick);
    }
    // A short fade at the end: a cut ring would be a click.
    let fade = (0.02 * sr) as usize;
    let fade = fade.min(len / 2);
    for k in 0..fade {
        let i = len - 1 - k;
        out[i] *= k as f32 / fade as f32;
    }
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
    out.iter_mut().for_each(|v| *v /= peak);
    out
}

/// A track of `drums` played loose at `bpm` (16ths that land on the beat
/// give or take `loose_ms`), `bars` long at `sr`, with the hits' gains
/// between `-gain_db_spread` and 0 dB under `top`, background noise at
/// `noise_db`, and a bleed drum (another drum, `bleed_db` down) on the off
/// beats. Returns the track and the true hits (the main drums only).
#[allow(clippy::too_many_arguments)]
pub fn track(
    pattern: &[(Drum, f32)],
    sr: f32,
    bpm: f32,
    bars: usize,
    loose_ms: f32,
    gain_db_spread: f32,
    top: f32,
    noise_db: f32,
    bleed: Option<(Drum, f32)>,
    seed: u32,
) -> (Vec<f32>, Vec<TrueHit>) {
    let (x, truth, _) = track_with_bleed(
        pattern,
        sr,
        bpm,
        bars,
        loose_ms,
        gain_db_spread,
        top,
        noise_db,
        bleed,
        seed,
    );
    (x, truth)
}

/// `track`, also giving the bleed drum's own track at `top` (what its own
/// mic hears: a sidechain key).
#[allow(clippy::too_many_arguments)]
pub fn track_with_bleed(
    pattern: &[(Drum, f32)],
    sr: f32,
    bpm: f32,
    bars: usize,
    loose_ms: f32,
    gain_db_spread: f32,
    top: f32,
    noise_db: f32,
    bleed: Option<(Drum, f32)>,
    seed: u32,
) -> (Vec<f32>, Vec<TrueHit>, Vec<f32>) {
    let beat = 60.0 / bpm * sr;
    let len = (bars as f32 * 4.0 * beat) as usize + (sr as usize);
    let mut x = vec![0.0f32; len];
    let mut rng = Noise::new(seed.max(1));
    let mut truth = Vec::new();
    let steps = bars * 16;
    let hit_len = (sr * 2.0) as usize;
    let mut ringing: [Option<(usize, Vec<f32>, f32)>; 6] = Default::default();
    for st in 0..steps {
        let (drum, prob) = pattern[st % pattern.len()];
        let roll = rng.next() * 0.5 + 0.5;
        if roll > prob {
            continue;
        }
        let jitter = rng.next() * loose_ms * 0.001 * sr;
        let pos = ((st as f32 * beat / 4.0 + jitter + 0.25 * sr) as usize).min(len - 1);
        let gdb = -(rng.next() * 0.5 + 0.5) * gain_db_spread;
        let g = top * 10f32.powf(gdb / 20.0);
        let h = hit(drum, sr, hit_len, st as u32 ^ seed);
        // A new stroke on the same skin stops what it was still ringing.
        let m = membrane(drum);
        if let Some((p0, h0, g0)) = ringing[m].take() {
            add_until(&mut x, p0, &h0, g0, Some(pos), sr);
        }
        ringing[m] = Some((pos, h, g));
        truth.push(TrueHit { drum, pos, gain: g });
    }
    for r in ringing.iter_mut() {
        if let Some((p0, h0, g0)) = r.take() {
            add_until(&mut x, p0, &h0, g0, None, sr);
        }
    }
    let mut own = vec![0.0f32; len];
    if let Some((bd, bleed_db)) = bleed {
        let g = top * 10f32.powf(bleed_db / 20.0);
        for st in (2..steps).step_by(8) {
            let pos = (st as f32 * beat / 4.0 + 0.25 * sr) as usize + (0.004 * sr) as usize;
            let h = hit(bd, sr, hit_len, 99 + st as u32);
            for (i, v) in h.iter().enumerate() {
                if pos + i < len {
                    x[pos + i] += v * g;
                    own[pos + i] += v * top;
                }
            }
        }
    }
    let ng = 10f32.powf(noise_db / 20.0);
    let mut n = Noise::new(seed.wrapping_add(17));
    for v in x.iter_mut() {
        *v += n.next() * ng;
    }
    (x, truth, own)
}

/// The skin a drum sound is played on: one stroke stops the last one's
/// ring on the same skin (open, slap and mute are one conga).
fn membrane(d: Drum) -> usize {
    match d {
        Drum::Kick => 0,
        Drum::Snare => 1,
        Drum::Tom => 2,
        Drum::FloorTom => 3,
        Drum::CongaOpen | Drum::CongaSlap | Drum::CongaMute => 4,
        Drum::HiHat => 5,
    }
}

/// Add `h * g` at `p0`, up to `stop` (then a 3 ms fade: the hand or the
/// next stroke on the skin).
fn add_until(x: &mut [f32], p0: usize, h: &[f32], g: f32, stop: Option<usize>, sr: f32) {
    let fade = (0.003 * sr) as usize;
    for (i, v) in h.iter().enumerate() {
        let at = p0 + i;
        if at >= x.len() {
            break;
        }
        let k = match stop {
            Some(s) if at >= s + fade => break,
            Some(s) if at >= s => 1.0 - (at - s) as f32 / fade as f32,
            _ => 1.0,
        };
        x[at] += v * g * k;
    }
}

/// A hit-like sample to load as a slot source in tests: `drum` normalized,
/// with a little silence before it.
pub fn sample(drum: Drum, sr: f32, ms: f32, vary: u32) -> Vec<f32> {
    let pre = (0.003 * sr) as usize;
    let mut v = vec![0.0f32; pre];
    v.extend(hit(drum, sr, (ms * 0.001 * sr) as usize, vary));
    v
}

/// Write a mono or stereo 32-bit float WAV (listening sets, examples).
pub fn write_wav(path: &std::path::Path, sr: u32, ch: &[&[f32]]) -> std::io::Result<()> {
    let n = ch.iter().map(|c| c.len()).min().unwrap_or(0);
    let nch = ch.len().max(1) as u16;
    let data_len = (n * nch as usize * 4) as u32;
    let mut b: Vec<u8> = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&nch.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * nch as u32 * 4).to_le_bytes());
    b.extend_from_slice(&(nch * 4).to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..n {
        for c in ch {
            b.extend_from_slice(&c[i].to_le_bytes());
        }
    }
    std::fs::write(path, b)
}
