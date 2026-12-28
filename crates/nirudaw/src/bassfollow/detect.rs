//! 1.12.0 bass-follow: what BASS FOLLOW hears in audio. Pure functions
//! over a mono sound and its rate.
//!
//! **Kicks.** A kick close mic (its name says so) goes through DRUMS TO
//! MIDI's hit finder (`drumsmidi::find`, bleed and all). A drum mix or
//! a stereo kit is heard below 150 Hz (`drumsmidi::Bands`): a hit is
//! where the lows jump (`drumsmidi::candidates` on the low band), kept
//! when the lows carry it (the low band within 9 dB of the whole hit,
//! and the band below 90 Hz within 12 dB, so a snare or a tom is not a
//! kick) and it is no quieter than the loud kicks less 18 dB. The lows
//! rise late, so each kick is put on the attack the whole kit shows just
//! before (the beater).
//!
//! **Guitar hits.** QUANTIZE AUDIO's GUITAR onsets (`warp::detect`): a
//! pick, a chord, a palm mute, a note slid into. A hit is a **chug**
//! (palm-muted) when its level falls faster than 65 dB a second over its
//! first 110 ms (or until the next hit): an open chord through a
//! distorted amp holds, a muted one dies. A chord changed without an
//! attack the onsets see (held into the next, the level hardly moving)
//! is found by reading a long hit's root again in short frames
//! (`changes`).
//!
//! **Roots.** Only the low note, never melodies: the hit's sound (15 ms
//! after it to the next hit, at most 400 ms) is filtered to 1.5 kHz,
//! taken down to about 4 kHz and read with a zero-padded FFT (about a
//! hertz a bin). Each candidate note from E1 to G4 scores the peaks at
//! its harmonics (weighed 1/k^0.8, the floor of the spectrum taken off
//! first, so the dense spectrum of a distorted chord does not lift every
//! candidate). A power chord's root, its fifth and the difference tone
//! distortion makes an octave below all name the same note or its fifth;
//! when the note a fifth below the best one scores 60 % of it, that
//! lower one is the root (the fifth is the upper note of the chord).
//! Only the pitch class is used: the bass plays it in its own octave.
use crate::drumsmidi;
use niruaudio::dsp::fft::{Complex, Fft};

/// A guitar hit as heard: its attack and the end of its sound (samples
/// of the sound read), whether it is a chug, its peak, the root's pitch
/// class (None: not read), how sure (0..1) and the note it was read as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuitarHit {
    pub at: u64,
    pub end: u64,
    pub chug: bool,
    pub peak: f32,
    pub pc: Option<u8>,
    pub conf: f32,
    pub note: Option<u8>,
}

fn db(v: f32) -> f32 {
    20.0 * v.max(1e-9).log10()
}

fn percentile(v: &[f32], q: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * q.clamp(0.0, 1.0)).round() as usize]
}

/// The kick hits of `x` (attack samples and velocities 1..127). `close`:
/// a kick close mic; else a drum mix (or overheads) heard in the lows.
pub fn kicks(x: &[f32], rate: u32, sens: f32, close: bool) -> Vec<(u64, u8)> {
    let sens = sens.clamp(0.0, 1.0);
    if close {
        let prep = drumsmidi::prepare(x, &[], rate);
        let s = drumsmidi::Settings {
            sens,
            ..Default::default()
        };
        return drumsmidi::find(&prep, &s)
            .into_iter()
            .filter(|h| h.kept())
            .map(|h| (h.at, h.vel.max(1)))
            .collect();
    }
    let bands = drumsmidi::Bands::of(x, rate);
    let cand = drumsmidi::candidates(&bands.low, None, rate, sens, 60.0);
    // Below 90 Hz: a kick's body is there, a snare's (near 200 Hz) is not.
    let mut sub = x.to_vec();
    for _ in 0..2 {
        lowpass(&mut sub, rate, 90.0);
    }
    let rise = |s: &[f32], t: u64| -> f32 {
        let ms = rate.max(1000) as usize / 1000;
        let t = t as usize;
        let pk = |a: usize, b: usize| {
            let b = b.min(s.len());
            if a < b {
                s[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()))
            } else {
                0.0
            }
        };
        let now = pk(t.saturating_sub(ms / 2), t + 25 * ms);
        let before = pk(t.saturating_sub(10 * ms), t.saturating_sub(ms / 2));
        db((now - before).max(now * 0.05))
    };
    if cand.is_empty() {
        return Vec::new();
    }
    let top = percentile(&cand.iter().map(|c| db(c.1)).collect::<Vec<_>>(), 0.9);
    let floor = top - 18.0 - 6.0 * sens;
    let kept: Vec<(u64, f32)> = cand
        .into_iter()
        .filter(|(at, pk)| {
            let l = bands.level(*at, rate);
            db(*pk) >= floor && l[1] - l[0] > -9.0
        })
        .collect();
    // The lows rise late (the filter, a tail still ringing): each kick
    // is put on the attack the whole kit shows in the 15 ms before (the
    // beater's click), the latest one there.
    let ms = |m: f64| (m * rate as f64 / 1000.0) as u64;
    let fine = drumsmidi::candidates(&bands.full, Some(&bands.high), rate, sens, 10.0);
    kept.into_iter()
        .filter_map(|(at, pk)| {
            let on = fine
                .iter()
                .rev()
                .find(|f| f.0 <= at + ms(2.0) && f.0 + ms(15.0) >= at)
                .map(|f| f.0)
                .unwrap_or(at);
            // From its attack: the band below 90 Hz rises with the kit.
            (rise(&sub, on) - rise(x, on) > -12.0)
                .then(|| (on, drumsmidi::velocity(db(pk), top, 30.0)))
        })
        .collect()
}

/// A 5 ms peak envelope.
fn envelope(x: &[f32], blk: usize) -> Vec<f32> {
    x.chunks(blk.max(1))
        .map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs())))
        .collect()
}

/// The guitar's hits of `x`: attacks, chugs and roots.
pub fn guitar(x: &[f32], rate: u32, sens: f32) -> Vec<GuitarHit> {
    let mut at = crate::warp::detect(x, rate, crate::warp::Source::Guitar, sens);
    let h = hits_at(x, rate, &at);
    let more = changes(x, rate, &h);
    if more.is_empty() {
        return h;
    }
    at.extend(more);
    at.sort_unstable();
    let gap = (rate as u64 * 30 / 1000).max(1);
    at.dedup_by(|b, a| *b < *a + gap);
    hits_at(x, rate, &at)
}

/// Attacks the onsets missed inside the hits (rising): a chord struck
/// again or changed without the level or the brightness jumping, as a
/// palm-muted chug right after an open chord through a distorted amp.
///
/// A held chord repeats itself: the sound one chord period earlier
/// (twice the root's, so the fifth repeats too) predicts it, whatever
/// its level does. Where it stops doing so (the correlation of the last
/// 6 ms with the same 6 ms a period before falls under 0.5 after at
/// least 10 ms over 0.9) and the sound is no quieter than before, the
/// chord was struck again. A long hit with no such break is also read
/// again in 160 ms frames every 40 ms: where two frames in a row hear
/// another root (fairly sure), the chord changed half way into the
/// first of them.
pub fn changes(x: &[f32], rate: u32, hits: &[GuitarHit]) -> Vec<u64> {
    let rate = rate.max(1);
    let ms = |m: f64| (m * rate as f64 / 1000.0) as u64;
    let n = x.len() as u64;
    let mut plan = Fft::new(4096);
    let read = |a: u64, b: u64, plan: &mut Fft| -> Option<(u8, f32, u8)> {
        let (a, b) = (a.min(n), b.min(n));
        if b <= a + ms(20.0) {
            return None;
        }
        root(&x[a as usize..b as usize], rate, plan)
    };
    let mut out = Vec::new();
    for (i, h) in hits.iter().enumerate() {
        let next = hits.get(i + 1).map(|g| g.at).unwrap_or(n).min(n);
        // Only while it sounds (to 35 dB under its peak).
        let till = h.end.min(next);
        let (mut from, mut note) = (h.at, h.note);
        // Not the hand letting go just before the next attack.
        let stop = till.min(next.saturating_sub(ms(15.0)));
        loop {
            if let Some(c) = note.and_then(|k| repeat_break(x, rate, from, stop, k)) {
                out.push(c);
                from = c;
                note = read(c + ms(15.0), (c + ms(415.0)).min(till), &mut plan).map(|r| r.2);
                continue;
            }
            // A root that changed with no break: the frames.
            let Some(pc) =
                read(from + ms(15.0), (from + ms(415.0)).min(till), &mut plan).map(|r| r.0)
            else {
                break;
            };
            let (win, hop) = (ms(160.0), ms(40.0));
            let mut found = None;
            if till > from + ms(250.0) {
                let mut t = from + ms(15.0);
                let mut prev: Option<u8> = None;
                while t + win <= till {
                    let r = read(t, t + win, &mut plan);
                    match r.filter(|r| r.0 != pc && r.1 >= 0.25) {
                        Some((p, ..)) if prev == Some(p) => {
                            found = Some(t - hop + win / 2);
                            break;
                        }
                        Some((p, ..)) => prev = Some(p),
                        None => prev = None,
                    }
                    t += hop;
                }
            }
            let Some(c) = found else {
                break;
            };
            out.push(c);
            from = c;
            note = read(c + ms(15.0), (c + ms(415.0)).min(till), &mut plan).map(|r| r.2);
        }
    }
    out.sort_unstable();
    out
}

/// The first place in `a..b` where the sound stops repeating at the
/// period of a chord on `note` (see `changes`): the attack sample.
fn repeat_break(x: &[f32], rate: u32, a: u64, b: u64, note: u8) -> Option<u64> {
    let ms = |m: f64| (m * rate as f64 / 1000.0) as usize;
    let f0 = 440.0 * 2f64.powf((note as f64 - 69.0) / 12.0);
    let p = (2.0 * rate as f64 / f0).round() as usize;
    let w = ms(6.0).max(8);
    let (a, b) = (a as usize, (b as usize).min(x.len()));
    let rho = |s: usize| -> f32 {
        let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
        for i in s - w..s {
            let (u, v) = (x[i] as f64, x[i - p] as f64);
            ab += u * v;
            aa += u * u;
            bb += v * v;
        }
        if aa <= 1e-12 || bb <= 1e-12 {
            return 1.0;
        }
        (ab / (aa * bb).sqrt()) as f32
    };
    let level = |s: usize, e: usize| -> f32 {
        x[s.min(x.len())..e.min(x.len())]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()))
    };
    let step = ms(1.0).max(1);
    let mut s = a + p + w + ms(15.0);
    // Steps (1 ms) over 0.9 in a row, and the last of them.
    let (mut calm, mut last) = (0usize, 0usize);
    while s + ms(10.0) < b {
        let r = rho(s);
        if r >= 0.9 {
            calm += 1;
            last = s;
        } else if r < 0.5 && calm >= 10 && s - last <= 4 * step {
            // Not a glitch: it stays broken, and it is no fade.
            let held = (1..=3).all(|k| rho(s + k * step) < 0.6);
            let before = level(last.saturating_sub(ms(25.0)), last.saturating_sub(ms(5.0)));
            let after = level(last, last + ms(5.0));
            if held && after >= 0.5 * before {
                // The new sound starts as the window leaves the old one.
                return Some(last as u64);
            }
            calm = 0;
        } else if s - last > 4 * step {
            calm = 0;
        }
        s += step;
    }
    None
}

/// `guitar` from attacks found already (frames of `x`, rising).
pub fn hits_at(x: &[f32], rate: u32, attacks: &[u64]) -> Vec<GuitarHit> {
    let rate = rate.max(1);
    let ms = |m: f64| (m * rate as f64 / 1000.0) as u64;
    let blk = ms(5.0).max(1) as usize;
    let env = envelope(x, blk);
    let env_at = |s: u64| env.get(s as usize / blk).copied().unwrap_or(0.0);
    let n = x.len() as u64;
    let mut plan = Fft::new(4096);
    let mut out = Vec::with_capacity(attacks.len());
    for (i, a) in attacks.iter().enumerate() {
        let a = (*a).min(n);
        let next = attacks.get(i + 1).copied().unwrap_or(n).min(n);
        let pk_end = (a + ms(30.0)).min(next.max(a + 1));
        let peak = (a / blk as u64..=pk_end / blk as u64)
            .map(|j| env.get(j as usize).copied().unwrap_or(0.0))
            .fold(0.0f32, f32::max);
        // Where its sound ends: 35 dB under its peak (or the next hit).
        let quiet = peak * 10f32.powf(-35.0 / 20.0);
        let mut end = next;
        let mut j = (a + ms(30.0)) / blk as u64;
        while j * (blk as u64) < next {
            if env.get(j as usize).copied().unwrap_or(0.0) < quiet {
                end = (j * blk as u64).max(a + 1);
                break;
            }
            j += 1;
        }
        // A chug: the level falls fast over its first 110 ms.
        let dt = ms(110.0).min(((next - a) as f64 * 0.85) as u64);
        let chug = if dt >= ms(25.0) && peak > 1e-6 {
            let later = (0..3)
                .map(|k| env_at(a + dt - (k * blk as u64).min(dt)))
                .fold(0.0f32, f32::max);
            let fall = db(later) - db(peak);
            fall / (dt as f32 / rate as f32) < -65.0
        } else {
            false
        };
        // The root: from 15 ms after it to the next hit (40 to 400 ms).
        let r0 = a + ms(15.0);
        let r1 = next
            .saturating_sub(ms(3.0))
            .min(end.max(r0 + ms(40.0)))
            .min(r0 + ms(400.0))
            .max(r0 + ms(40.0))
            .min(n);
        let read = if r1 > r0 + ms(20.0) {
            root(&x[r0 as usize..r1 as usize], rate, &mut plan)
        } else {
            None
        };
        out.push(GuitarHit {
            at: a,
            end: end.max(a + 1),
            chug,
            peak,
            pc: read.map(|r| r.0),
            conf: read.map(|r| r.1).unwrap_or(0.0),
            note: read.map(|r| r.2),
        });
    }
    out
}

/// A 2-pole low pass (RBJ, Q 0.707), in place.
fn lowpass(x: &mut [f32], rate: u32, hz: f32) {
    let w = std::f64::consts::TAU * hz as f64 / rate.max(1) as f64;
    let (s, c) = w.sin_cos();
    let a = s / std::f64::consts::SQRT_2;
    let (b0, b1, b2) = ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0);
    let (a0, a1, a2) = (1.0 + a, -2.0 * c, 1.0 - a);
    let (b0, b1, b2, a1, a2) = (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
    for v in x.iter_mut() {
        let i = *v as f64;
        let y = b0 * i + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = i;
        y2 = y1;
        y1 = y;
        *v = y as f32;
    }
}

/// The lowest and highest candidate notes (E1, G4).
const LOW_NOTE: u8 = 28;
const HIGH_NOTE: u8 = 67;
/// Harmonics read up to here (Hz).
const TOP_HZ: f64 = 1600.0;

/// The root of the sound `x`: (pitch class, how sure 0..1, the note
/// read). None when it is too short or silent.
pub fn root(x: &[f32], rate: u32, plan: &mut Fft) -> Option<(u8, f32, u8)> {
    let (s, own) = salience(x, rate, plan)?;
    // A note whose own harmonics (those not shared with the note a
    // fifth above: f, 2f, 4f, 5f ...) are missing is only the shadow of
    // a higher one (a B chord's harmonics are every third one of E an
    // octave and a fourth below): it counts for less.
    let s: Vec<f32> = s
        .iter()
        .zip(&own)
        .map(|(v, o)| v * (o / (0.45 * v).max(1e-9)).min(1.0))
        .collect();
    let best = (0..s.len()).max_by(|a, b| s[*a].total_cmp(&s[*b]))?;
    if s[best] <= 1e-9 {
        return None;
    }
    let mut k = best;
    // The upper note of a power chord: the root is a fifth below, when
    // that note scores well and its own harmonics (those the fifth does
    // not share: f, 2f, 4f, 5f ...) are there. A dark chord with a weak
    // fundamental scores a fourth below it too, from the shared ones.
    for _ in 0..2 {
        if k >= 7 && s[k - 7] >= 0.6 * s[k] {
            k -= 7;
        } else {
            break;
        }
    }
    let note = LOW_NOTE + k as u8;
    let pc = note % 12;
    // How sure: the best of another pitch class against this one.
    let mine = (0..s.len())
        .filter(|i| (LOW_NOTE as usize + i) % 12 == pc as usize)
        .map(|i| s[i])
        .fold(0.0f32, f32::max);
    let other = (0..s.len())
        .filter(|i| (LOW_NOTE as usize + i) % 12 != pc as usize)
        .filter(|i| {
            // The fifth above counts for the root (it is the chord).
            (LOW_NOTE as usize + i) % 12 != (pc as usize + 7) % 12
        })
        .map(|i| s[i])
        .fold(0.0f32, f32::max);
    let conf = ((mine - other) / mine.max(1e-9)).clamp(0.0, 1.0);
    Some((pc, conf, note))
}

/// The harmonic salience of every candidate note (LOW_NOTE first), and
/// the part of it from the harmonics a note a fifth above does not
/// share (k not a multiple of 3).
fn salience(x: &[f32], rate: u32, plan: &mut Fft) -> Option<(Vec<f32>, Vec<f32>)> {
    let rate = rate.max(1);
    let d = ((rate as f64 / 4000.0).round() as usize).max(1);
    let fs = rate as f64 / d as f64;
    let mut y = x.to_vec();
    lowpass(&mut y, rate, 1500.0);
    lowpass(&mut y, rate, 1500.0);
    let y: Vec<f32> = y.iter().step_by(d).copied().collect();
    let len = y.len();
    if len < 32 {
        return None;
    }
    let mut n = 4096usize;
    while n < len * 4 && n < 16384 {
        n *= 2;
    }
    if plan.len() != n {
        *plan = Fft::new(n);
    }
    let w = niruaudio::dsp::fft::hann(len.min(n));
    let mut buf = vec![Complex::ZERO; n];
    let mean = y.iter().sum::<f32>() / len as f32;
    for (i, v) in y.iter().take(n).enumerate() {
        buf[i] = Complex::new((v - mean) * w[i], 0.0);
    }
    plan.forward(&mut buf);
    let bin = fs / n as f64;
    let top = ((TOP_HZ / bin) as usize).min(n / 2);
    let lo_bin = (35.0 / bin) as usize;
    let mag: Vec<f32> = buf[..=top]
        .iter()
        .map(|c| c.norm_sqr().sqrt().sqrt())
        .collect();
    if mag.iter().fold(0.0f32, |m, v| m.max(*v)) <= 1e-6 {
        return None;
    }
    // The floor: the spectrum's median over the band read.
    let floor = percentile(&mag[lo_bin.min(top)..], 0.5) * 1.5;
    let m: Vec<f32> = mag.iter().map(|v| (v - floor).max(0.0)).collect();
    // Only peaks count: the slope of a neighbour's peak (a short sound's
    // wide lobes) is no harmonic of its own.
    let peak = |i: usize| i > 0 && i < top && m[i] > 0.0 && m[i] >= m[i - 1] && m[i] >= m[i + 1];
    let pk = |f: f64| -> f32 {
        let c = f / bin;
        let half = (c * 0.015).max(1.0);
        let a = (c - half).floor().max(0.0) as usize;
        let b = ((c + half).ceil() as usize).min(top);
        (a.min(b)..=b)
            .filter(|i| peak(*i))
            .map(|i| m[i])
            .fold(0.0f32, f32::max)
    };
    let mut s = Vec::with_capacity((HIGH_NOTE - LOW_NOTE + 1) as usize);
    let mut own = Vec::with_capacity(s.capacity());
    for note in LOW_NOTE..=HIGH_NOTE {
        let f0 = 440.0 * 2f64.powf((note as f64 - 69.0) / 12.0);
        let kmax = ((TOP_HZ / f0) as usize).clamp(1, 16);
        let (mut all, mut mine) = (0.0f32, 0.0f32);
        for k in 1..=kmax {
            let v = pk(f0 * k as f64) / (k as f32).powf(0.8);
            all += v;
            if k % 3 != 0 {
                mine += v;
            }
        }
        s.push(all);
        own.push(mine);
    }
    Some((s, own))
}

/// Pitch classes from the guitar's hits: consecutive hits with one root
/// are one stretch (start, end in samples, pitch class, how sure). A hit
/// whose root was not read takes the one before.
pub fn stretches(h: &[GuitarHit], rate: u32) -> Vec<(u64, u64, u8, f32)> {
    let join = (rate as u64 / 20).max(1);
    let mut out: Vec<(u64, u64, u8, f32, u32)> = Vec::new();
    let mut last_pc: Option<u8> = None;
    for g in h {
        let Some(pc) = g.pc.or(last_pc) else {
            continue;
        };
        last_pc = Some(pc);
        match out.last_mut() {
            Some(l) if l.2 == pc && g.at <= l.1 + join => {
                l.1 = g.end.max(l.1);
                l.3 += g.conf;
                l.4 += 1;
            }
            _ => out.push((g.at, g.end, pc, g.conf, 1)),
        }
    }
    // A stretch runs to the next one when they almost touch.
    let n = out.len();
    for i in 0..n.saturating_sub(1) {
        let next = out[i + 1].0;
        if next > out[i].1 && next - out[i].1 <= join {
            out[i].1 = next;
        }
        out[i].1 = out[i].1.min(next);
    }
    out.into_iter()
        .map(|(a, b, pc, c, k)| (a, b.max(a + 1), pc, c / k.max(1) as f32))
        .collect()
}
