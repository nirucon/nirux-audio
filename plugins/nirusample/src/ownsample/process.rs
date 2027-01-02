//! From the hits of a session to finished samples: the attack found and
//! kept with a short pre-roll, the tail ended where it reaches the noise
//! floor (with a fade), an optional gentle denoise, the pitch named, a
//! loop for long sounds, and one gain for the whole pack.
use super::{Cell, Kind, Session};
use crate::analyze;
use crate::audio::{Audio, Job};
use crate::repair;

/// Kept before the attack (seconds; the spec allows about 5 ms).
pub const PRE_ROLL_S: f32 = 0.002;
/// The tail ends this far over the noise floor (dB).
pub const TAIL_OVER_DB: f32 = 4.0;
/// ... when it stays there this long (seconds).
pub const TAIL_HOLD_S: f32 = 0.05;
/// The pack's loudest peak (dBFS).
pub const PEAK_DB: f32 = -1.0;
/// The most the pack's gain may raise (dB).
pub const MAX_GAIN_DB: f32 = 30.0;
/// The gentle denoise: at most this much reduction (dB), and its
/// sensitivity (0..100).
pub const DENOISE_DB: f32 = 10.0;
pub const DENOISE_SENS: f32 = 40.0;

/// One finished sample.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub cell: Cell,
    /// The key it plays on (PITCHED and DRONE: the detected note when the
    /// pitch was clear).
    pub key: u8,
    pub audio: Audio,
    /// Where it was in the recording (frames).
    pub from: usize,
    pub to: usize,
    /// Detected pitch: (MIDI note, cents, confidence).
    pub pitch: Option<(u8, f32, f32)>,
    /// Loop points (frames of `audio`) and how well the seam matches.
    pub loop_pts: Option<(usize, usize, f32)>,
    /// The next sound came before this one had faded.
    pub cut_short: bool,
}

/// What processing found, for the wizard's summary.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub noise_floor_db: f32,
    pub gain_db: f32,
    pub denoised: bool,
    pub notes: Vec<String>,
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The noise floor of mono `m`: the 10th percentile of 20 ms RMS blocks
/// (dBFS).
pub fn noise_floor(m: &[f32], rate: f32) -> f32 {
    let w = ((0.02 * rate) as usize).max(1);
    let mut v: Vec<f32> = m
        .chunks(w)
        .filter(|c| c.len() == w)
        .map(|c| {
            let p = c.iter().map(|x| x * x).sum::<f32>() / w as f32;
            10.0 * p.max(1e-18).log10()
        })
        .collect();
    if v.is_empty() {
        return -90.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 10].max(-120.0)
}

/// Mono of the channels: the louder side per sample.
fn mono_of(ch: &[Vec<f32>], a: usize, b: usize) -> Vec<f32> {
    (a..b)
        .map(|i| {
            ch.iter()
                .map(|c| c.get(i).copied().unwrap_or(0.0))
                .fold(0.0f32, |m, v| if v.abs() > m.abs() { v } else { m })
        })
        .collect()
}

/// The exact attack near the detected onset `at`: the first sample in
/// -10..+10 ms whose level passes both 12 dB over the floor and 3 % of
/// the hit's peak.
pub fn attack(m: &[f32], rate: f32, at: usize, floor_db: f32, lo: usize) -> usize {
    let r10 = (0.01 * rate) as usize;
    let a = at.saturating_sub(r10).max(lo);
    let b = (at + 4 * r10).min(m.len());
    if a >= b {
        return at.min(m.len());
    }
    let peak = m[a..b].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    let floor = 10f32.powf((floor_db + 12.0) / 20.0);
    let thr = floor.max(peak * 0.03);
    (a..b).find(|&i| m[i].abs() >= thr).unwrap_or(at)
}

/// Where a sound that starts at `start` has faded: the first 10 ms RMS
/// block after its loudest part that stays under the floor plus
/// `TAIL_OVER_DB` for `TAIL_HOLD_S`, else `limit`. Returns (end, whether
/// it was cut at `limit` while still sounding).
pub fn tail_end(m: &[f32], rate: f32, start: usize, limit: usize, floor_db: f32) -> (usize, bool) {
    let limit = limit.min(m.len());
    if start >= limit {
        return (limit, false);
    }
    let w = ((0.01 * rate) as usize).max(1);
    let thr = floor_db + TAIL_OVER_DB;
    let hold = ((TAIL_HOLD_S * rate) as usize / w).max(1);
    let blocks: Vec<f32> = m[start..limit]
        .chunks(w)
        .map(|c| {
            let p = c.iter().map(|x| x * x).sum::<f32>() / c.len().max(1) as f32;
            10.0 * p.max(1e-18).log10()
        })
        .collect();
    // From the loudest block on (the attack may start under the line).
    let top = blocks
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(k, _)| k)
        .unwrap_or(0);
    let mut run = 0;
    for (k, &b) in blocks.iter().enumerate().skip(top) {
        if b < thr {
            run += 1;
            if run >= hold {
                let first = k + 1 - run;
                return ((start + (first + 1) * w).min(limit), false);
            }
        } else {
            run = 0;
        }
    }
    let last = blocks.last().copied().unwrap_or(-120.0);
    (limit, last >= thr + 6.0)
}

/// A cosine fade over the last `n` frames and a linear one over the first
/// `pre` frames (the pre-roll, so nothing clicks).
fn fades(a: &mut Audio, pre: usize, n: usize) {
    let len = a.len();
    for c in a.ch.iter_mut() {
        let pre = pre.min(len);
        for (i, v) in c.iter_mut().take(pre).enumerate() {
            *v *= i as f32 / pre.max(1) as f32;
        }
        let n = n.min(len);
        for k in 0..n {
            let g = 0.5 - 0.5 * (std::f32::consts::PI * k as f32 / n.max(1) as f32).cos();
            c[len - 1 - k] *= g;
        }
    }
}

/// The similarity of the seam of a loop `l0..l1` in mono `m`: the
/// normalised correlation of the 20 ms before the loop end with the 20 ms
/// before its start (1: the same wave). A loop quality metric.
pub fn loop_quality(m: &[f32], rate: f32, l0: usize, l1: usize) -> f32 {
    let w = ((0.02 * rate) as usize).max(8);
    if l0 < w || l1 > m.len() || l1 <= l0 + w {
        return 0.0;
    }
    let a = &m[l1 - w..l1];
    let b = &m[l0 - w..l0];
    let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
    for k in 0..w {
        ab += a[k] as f64 * b[k] as f64;
        aa += a[k] as f64 * a[k] as f64;
        bb += b[k] as f64 * b[k] as f64;
    }
    if aa <= 1e-20 || bb <= 1e-20 {
        return 0.0;
    }
    (ab / (aa * bb).sqrt()).clamp(-1.0, 1.0) as f32
}

/// The noise of the recording's quiet parts (at least 0.3 s of blocks
/// under the floor plus 3 dB), for the denoise.
fn noise_of(s: &Session, floor_db: f32) -> Option<repair::NoiseProfile> {
    let m = mono_of(&s.audio, 0, s.frames());
    let w = ((0.02 * s.rate) as usize).max(1);
    let thr = floor_db + 3.0;
    let mut quiet: Vec<Vec<f32>> = vec![Vec::new(); s.audio.len()];
    for (k, c) in m.chunks(w).enumerate() {
        let p = c.iter().map(|x| x * x).sum::<f32>() / c.len().max(1) as f32;
        if 10.0 * p.max(1e-18).log10() < thr {
            for (ch, q) in s.audio.iter().zip(quiet.iter_mut()) {
                q.extend_from_slice(&ch[k * w..(k * w + c.len()).min(ch.len())]);
            }
        }
    }
    if quiet[0].len() < (0.3 * s.rate) as usize {
        return None;
    }
    repair::learn_noise(&Audio::new(s.rate, quiet))
}

/// Every hit of the session as a finished sample (the pack gain applied).
pub fn process(s: &Session, job: &Job) -> (Vec<Sample>, Report) {
    let rate = s.rate;
    let mono = mono_of(&s.audio, 0, s.frames());
    let floor_db = noise_floor(&mono, rate);
    let mut rep = Report {
        noise_floor_db: floor_db,
        ..Default::default()
    };
    let profile = if s.plan.denoise {
        noise_of(s, floor_db)
    } else {
        None
    };
    if s.plan.denoise && profile.is_none() {
        rep.notes
            .push("No quiet part to learn the noise from: not denoised".into());
    }
    rep.denoised = profile.is_some();
    let pre = ((PRE_ROLL_S * rate) as usize).max(1);
    let rows = s.plan.rows();
    let hits = s.assigned();
    let mut out = Vec::with_capacity(hits.len());
    for (k, (cell, hit)) in hits.iter().enumerate() {
        job.set(k as f32 / hits.len().max(1) as f32 * 0.9);
        let lo = s.pass_start(hit.at);
        let limit = s.limit_after(hit.at);
        let at = attack(&mono, rate, hit.at, floor_db, lo);
        // The next sound's own pre-roll is not ours.
        let limit = if limit < s.frames() {
            limit.saturating_sub(pre).max(at + 1)
        } else {
            limit
        };
        let from = at.saturating_sub(pre).max(lo);
        let (to, cut) = tail_end(&mono, rate, at, limit, floor_db);
        let to = to.max(from + 1);
        let ch: Vec<Vec<f32>> = s.audio.iter().map(|c| c[from..to].to_vec()).collect();
        let mut audio = Audio::new(rate, ch);
        if let Some(p) = &profile {
            audio = repair::denoise(&audio, p, DENOISE_DB, DENOISE_SENS, &Job::new());
        }
        let tail = to - at;
        let fade = ((tail as f32 * 0.1) as usize)
            .clamp((0.005 * rate) as usize, (0.2 * rate) as usize);
        fades(&mut audio, at - from, fade);
        let row_key = rows.get(cell.row).map(|r| r.key).unwrap_or(60);
        let mut smp = Sample {
            cell: *cell,
            key: row_key,
            audio,
            from,
            to,
            pitch: None,
            loop_pts: None,
            cut_short: cut,
        };
        if s.plan.kind != Kind::Percussion {
            if let Some(p) = analyze::detect_pitch(&smp.audio) {
                smp.pitch = Some((p.midi, p.cents, p.confidence));
            }
        }
        if s.plan.kind == Kind::Drone || (s.plan.kind == Kind::Pitched && s.plan.sustains) {
            let m = smp.audio.mono();
            if let Some(f) = crate::multi::autoloop::find(&m, rate) {
                let l0 = (f.l0 * rate as f64) as usize;
                let l1 = ((f.l1 * rate as f64) as usize).min(m.len());
                if l1 > l0 {
                    smp.loop_pts = Some((l0, l1, loop_quality(&m, rate, l0, l1)));
                }
            }
        }
        out.push(smp);
    }
    name_pitches(s, &mut out, &mut rep);
    // One gain for the whole pack: the loudest peak at -1 dBFS, the
    // layers keep their dynamics.
    let peak = out.iter().map(|x| x.audio.peak()).fold(0.0f32, f32::max);
    if peak > 1e-6 {
        let g_db = (PEAK_DB - db(peak)).min(MAX_GAIN_DB);
        let g = 10f32.powf(g_db / 20.0);
        for x in out.iter_mut() {
            for c in x.audio.ch.iter_mut() {
                for v in c.iter_mut() {
                    *v *= g;
                }
            }
        }
        rep.gain_db = g_db;
    }
    let cut = out.iter().filter(|x| x.cut_short).count();
    if cut > 0 {
        rep.notes.push(format!(
            "{cut} sounds were still ringing when the next one came: leave more room"
        ));
    }
    for (row, layer) in s.layer_order_problems() {
        if !s.plan.sort_layers {
            rep.notes.push(format!(
                "{}: layer {} is as loud as layer {} or louder (REDO, or SORT BY LEVEL)",
                rows.get(row).map(|r| r.label.as_str()).unwrap_or("?"),
                layer,
                layer + 1
            ));
        }
    }
    job.set(1.0);
    (out, rep)
}

/// PITCHED and DRONE: a row whose samples agree on a clear pitch plays on
/// that note (the plan's note when unclear, or when another row has it).
fn name_pitches(s: &Session, out: &mut [Sample], rep: &mut Report) {
    if s.plan.kind == Kind::Percussion {
        return;
    }
    let rows = s.plan.rows();
    let mut taken: Vec<u8> = Vec::new();
    let mut keys: Vec<u8> = rows.iter().map(|r| r.key).collect();
    for (row, r) in rows.iter().enumerate() {
        let mut votes: Vec<(u8, f32)> = out
            .iter()
            .filter(|x| x.cell.row == row)
            .filter_map(|x| x.pitch)
            .filter(|p| p.2 >= 0.5)
            .map(|p| (p.0, p.1))
            .collect();
        if votes.is_empty() {
            continue;
        }
        votes.sort_by_key(|v| v.0);
        let (note, cents) = votes[votes.len() / 2];
        if note != r.key {
            if taken.contains(&note) || rows.iter().any(|o| o.key == note && o.key != r.key) {
                rep.notes.push(format!(
                    "{}: it sounds like {}, which another row has: kept as {}",
                    r.label,
                    super::note_name(note),
                    r.label
                ));
                continue;
            }
            rep.notes.push(format!(
                "Planned {}, heard {} ({:+.0} cents): named {}",
                r.label,
                super::note_name(note),
                cents,
                super::note_name(note)
            ));
            keys[row] = note;
        } else if cents.abs() >= 15.0 {
            rep.notes
                .push(format!("{} is {:+.0} cents off", r.label, cents));
        }
        taken.push(keys[row]);
    }
    for x in out.iter_mut() {
        x.key = keys[x.cell.row];
    }
}
