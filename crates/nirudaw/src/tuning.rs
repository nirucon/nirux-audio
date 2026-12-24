//! TUNING CHECK (1.5.1): where a take sings or plays out of tune.
//!
//! NIRUTUNER's detector (`nirutuner::detect`, the header tuner's too)
//! reads the take's pitch about 50 times a second. Each reading is the
//! mean pitch of a window that ends at the reading, so a reading runs
//! late by part of that window. The take is therefore read twice, forward
//! and backward: the backward pass runs early by the same amount, and an
//! edge found in both passes is placed halfway between them. That places
//! the edges of a stretch within a few milliseconds without knowing the
//! window.
//!
//! A reading is measured against the nearest equal-tempered note at the
//! reference A4. Vibrato is averaged out first (a window of about one
//! vibrato cycle, only over readings near the same note), so a singer
//! swinging 20 cents around the note is in tune and one who holds the
//! note 35 cents sharp is not. A stretch is flagged when it stays off by
//! more than the tolerance, in one direction, for at least the minimum
//! length. Its edges are where the pitch crosses halfway between the
//! stretch and the pitch around it.
//!
//! Chords and noise give no clear pitch: those parts are not checked and
//! the summary says how long they were (the detector reads one pitch at a
//! time).
use crate::model::TuneMark;

/// What is checked: the defaults that suit it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Voice,
    Guitar,
    Bass,
}

pub const SOURCES: [&str; 3] = ["VOICE", "GUITAR", "BASS"];

impl Source {
    pub fn of(k: usize) -> Source {
        match k {
            1 => Source::Guitar,
            2 => Source::Bass,
            _ => Source::Voice,
        }
    }
    pub fn index(self) -> usize {
        match self {
            Source::Voice => 0,
            Source::Guitar => 1,
            Source::Bass => 2,
        }
    }
    /// The settings that sound right for it: a voice may drift more and
    /// has vibrato; a fretted string should be close.
    pub fn check(self) -> Check {
        match self {
            Source::Voice => Check {
                cents: 25.0,
                min_ms: 150.0,
                smooth_ms: 200.0,
                a4: 440.0,
            },
            Source::Guitar => Check {
                cents: 12.0,
                min_ms: 120.0,
                smooth_ms: 120.0,
                a4: 440.0,
            },
            Source::Bass => Check {
                cents: 12.0,
                min_ms: 150.0,
                smooth_ms: 160.0,
                a4: 440.0,
            },
        }
    }
}

/// The settings of a check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Check {
    /// Off by more than this many cents is out of tune.
    pub cents: f32,
    /// For at least this long.
    pub min_ms: f32,
    /// Vibrato is averaged over this long.
    pub smooth_ms: f32,
    /// The reference (Hz).
    pub a4: f32,
}

impl Default for Check {
    fn default() -> Self {
        Source::Voice.check()
    }
}

/// One reading: the frame it was made at (of the analysed sound), the
/// pitch in Hz (0: no clear pitch) and whether something sounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub at: u64,
    pub hz: f32,
    pub loud: bool,
}

/// The pitch of a take, read forward and backward (`read`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pitch {
    pub rate: u32,
    pub frames: u64,
    /// Frames between readings.
    pub hop: u64,
    pub fwd: Vec<Reading>,
    /// The backward pass, in time order (frames of the forward sound).
    pub back: Vec<Reading>,
}

/// Read the pitch of `mono` (one channel at `rate`). `prog` gets 0..1.
pub fn read(mono: &[f32], rate: u32, prog: &mut dyn FnMut(f32)) -> Pitch {
    let n = mono.len();
    let run = |it: &mut dyn Iterator<Item = (usize, f32)>, prog: &mut dyn FnMut(f32), base: f32| {
        let mut d = nirutuner::detect::Detector::new(rate.max(1) as f32);
        let mut out = Vec::with_capacity(n / 400 + 1);
        let mut peak = 0.0f32;
        for (k, (i, x)) in it.enumerate() {
            if d.push(x) {
                let r = d.out;
                peak = peak.max(r.rms);
                out.push((i, r));
            }
            if k % 65536 == 0 && n > 0 {
                prog(base + 0.5 * k as f32 / n as f32);
            }
        }
        // Something sounds: within 40 dB of the take's loudest.
        let gate = (peak * 0.01).max(2e-4);
        out.into_iter()
            .map(|(i, r)| Reading {
                at: i as u64,
                hz: if r.voiced && r.hz > 0.0 {
                    r.hz as f32
                } else {
                    0.0
                },
                loud: r.rms > gate,
            })
            .collect::<Vec<_>>()
    };
    let fwd = run(
        &mut mono.iter().copied().enumerate().map(|(i, x)| (i + 1, x)),
        prog,
        0.0,
    );
    let mut back = run(
        &mut mono
            .iter()
            .rev()
            .copied()
            .enumerate()
            .map(|(j, x)| (n - 1 - j, x)),
        prog,
        0.5,
    );
    back.reverse();
    let hop = nirutuner::detect::Detector::new(rate.max(1) as f32).hop_seconds() * rate as f64;
    prog(1.0);
    Pitch {
        rate,
        frames: n as u64,
        hop: hop.round().max(1.0) as u64,
        fwd,
        back,
    }
}

/// A stretch found (frames of the analysed sound).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub a: u64,
    pub b: u64,
    pub note: i32,
    pub cents: f32,
}

impl Stretch {
    pub fn mark(&self, offset: f64) -> TuneMark {
        TuneMark {
            a: self.a as f64 + offset,
            b: self.b as f64 + offset,
            note: self.note,
            cents: self.cents,
        }
    }
}

/// What a check found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub stretches: Vec<Stretch>,
    /// Seconds with one clear pitch (checked).
    pub checked: f64,
    /// Seconds that sounded without one clear pitch (chords, noise).
    pub unchecked: f64,
}

/// The stretches of `p` out of tune by `c`.
pub fn check(p: &Pitch, c: &Check) -> Found {
    let rate = p.rate.max(1) as f64;
    let hop_s = p.hop as f64 / rate;
    let f = runs(&p.fwd, c, p.hop, rate, true);
    let b = runs(&p.back, c, p.hop, rate, false);
    let mut stretches = Vec::new();
    for x in &f {
        // The same stretch in the backward pass: the same note, the same
        // side, overlapping.
        let twin = b
            .iter()
            .filter(|y| y.note == x.note && y.cents.signum() == x.cents.signum())
            .filter(|y| y.a < x.b && x.a < y.b)
            .max_by(|p, q| {
                let o = |y: &&Run| y.b.min(x.b) - y.a.max(x.a);
                o(p).total_cmp(&o(q))
            });
        let Some(y) = twin else { continue };
        // Halfway between the passes, unless only one of them sees the
        // edge on time (where sound begins or ends).
        let pick = |p: f64, p_ok: bool, q: f64, q_ok: bool| -> u64 {
            let v = match (p_ok, q_ok) {
                (true, false) => p,
                (false, true) => q,
                _ => (p + q) * 0.5,
            };
            v.max(0.0).round() as u64
        };
        let a = pick(x.a, x.a_ok, y.a, y.a_ok);
        let e = pick(x.b, x.b_ok, y.b, y.b_ok);
        if ((e.saturating_sub(a)) as f64 / rate) * 1000.0 < c.min_ms as f64 {
            continue;
        }
        stretches.push(Stretch {
            a,
            b: e.min(p.frames),
            note: x.note,
            cents: ((x.cents + y.cents) * 0.5).round(),
        });
    }
    stretches.sort_by_key(|s| s.a);
    stretches.dedup_by(|n, o| n.a < o.b && n.note == o.note);
    let checked = p.fwd.iter().filter(|r| r.hz > 0.0).count() as f64 * hop_s;
    let unchecked = p.fwd.iter().filter(|r| r.hz <= 0.0 && r.loud).count() as f64 * hop_s;
    Found {
        stretches,
        checked,
        unchecked,
    }
}

/// A run of one pass: its edges (frames) and whether this pass places
/// each on time.
#[derive(Clone, Copy, Debug)]
struct Run {
    a: f64,
    b: f64,
    a_ok: bool,
    b_ok: bool,
    note: i32,
    cents: f32,
}

/// The out-of-tune runs of one pass (frames, with the pass's lag).
/// Where the sound begins after silence only the forward pass sees it on
/// time (its level reading looks back), where it ends only the backward
/// one.
fn runs(rs: &[Reading], c: &Check, hop: u64, rate: f64, forward: bool) -> Vec<Run> {
    let n = rs.len();
    let midi: Vec<f32> = rs
        .iter()
        .map(|r| {
            if r.hz > 0.0 {
                nirutuner::tunings::midi_of(r.hz, c.a4)
            } else {
                0.0
            }
        })
        .collect();
    let reach = |ms: f32| {
        ((ms as f64 / 1000.0 * rate / hop as f64) / 2.0)
            .round()
            .max(0.0) as usize
    };
    let avg = |k: usize, half: usize| -> f32 {
        let m = midi[k];
        let (mut s, mut w) = (0.0f32, 0.0f32);
        for &v in &midi[k.saturating_sub(half)..(k + half + 1).min(n)] {
            if v > 0.0 && (v - m).abs() < 0.6 {
                s += v;
                w += 1.0;
            }
        }
        if w > 0.0 {
            s / w
        } else {
            m
        }
    };
    // Vibrato averaged out (the finding), and lightly (the edges).
    let half = reach(c.smooth_ms);
    let light = reach(50.0).max(1);
    let sm: Vec<f32> = (0..n)
        .map(|k| if midi[k] > 0.0 { avg(k, half) } else { 0.0 })
        .collect();
    let lt: Vec<f32> = (0..n)
        .map(|k| if midi[k] > 0.0 { avg(k, light) } else { 0.0 })
        .collect();
    let dev = |m: f32| (m - m.round()) * 100.0;
    let off: Vec<Option<(i32, bool)>> = sm
        .iter()
        .map(|&m| (m > 0.0 && dev(m).abs() > c.cents).then(|| (m.round() as i32, dev(m) > 0.0)))
        .collect();
    let mut out = Vec::new();
    let mut k = 0;
    // Short dropouts (a consonant, a reading lost) do not end a stretch.
    let gap = 2;
    while k < n {
        let Some((note, sharp)) = off[k] else {
            k += 1;
            continue;
        };
        let k0 = k;
        let mut k1 = k;
        let mut j = k + 1;
        while j < n {
            match off[j] {
                Some((m, s)) if m == note && s == sharp => {
                    k1 = j;
                    j += 1;
                }
                _ if j - k1 <= gap => j += 1,
                _ => break,
            }
        }
        k = k1 + 1;
        // The stretch's own pitch, and the pitch around it on the same
        // note (None: silence or another note there).
        let inside: Vec<f32> = (k0..=k1)
            .filter(|&i| midi[i] > 0.0)
            .map(|i| dev(lt[i]))
            .collect();
        if inside.is_empty() {
            continue;
        }
        let level = median(&inside);
        let around = |range: std::ops::Range<usize>| -> Option<f32> {
            let v: Vec<f32> = range
                .filter(|&i| midi[i] > 0.0 && lt[i].round() as i32 == note)
                .map(|i| dev(lt[i]))
                .filter(|d| (d.abs() <= c.cents) || (d.signum() > 0.0) != sharp)
                .collect();
            (v.len() >= 2).then(|| median(&v))
        };
        let span = half * 2 + 2;
        let before = around(k0.saturating_sub(span)..k0);
        let after = around((k1 + 1).min(n)..(k1 + 1 + span).min(n));
        let edge = |from: usize, to_left: bool, out_level: Option<f32>| -> (f64, bool) {
            let at = |i: usize| rs[i].at as f64;
            let Some(o) = out_level else {
                // Silence there: where the level begins (or ends), seen
                // on time by one pass only.
                let step = |i: usize| -> Option<usize> {
                    if to_left {
                        i.checked_sub(1)
                    } else {
                        (i + 1 < n).then_some(i + 1)
                    }
                };
                let mut i = from;
                let mut quiet = false;
                for _ in 0..span {
                    match step(i) {
                        Some(j) if midi[j] > 0.0 => break,
                        Some(j) if !rs[j].loud => {
                            quiet = true;
                            break;
                        }
                        Some(j) => i = j,
                        None => {
                            quiet = true;
                            break;
                        }
                    }
                }
                if quiet {
                    let on_time = forward == to_left;
                    let half = hop as f64 / 2.0;
                    return (if to_left { at(i) - half } else { at(i) + half }, on_time);
                }
                // Another note there: the first or last reading of the
                // stretch, half a hop outward (the passes average out).
                return (
                    if to_left {
                        at(from) - hop as f64 / 2.0
                    } else {
                        at(from) + hop as f64 / 2.0
                    },
                    true,
                );
            };
            let mid = (level + o) * 0.5;
            let inside = |i: usize| midi[i] > 0.0 && (dev(lt[i]) - mid) * (level - mid) > 0.0;
            let mut i = from;
            let lim = span * 2;
            for _ in 0..lim {
                let next = if to_left {
                    if i == 0 {
                        break;
                    }
                    i - 1
                } else {
                    if i + 1 >= n {
                        break;
                    }
                    i + 1
                };
                if midi[next] > 0.0 && !inside(next) {
                    // Interpolate the crossing between `i` and `next`.
                    let (di, dn) = (dev(lt[i]) - mid, dev(lt[next]) - mid);
                    let t = if (di - dn).abs() > 1e-6 {
                        (di / (di - dn)).clamp(0.0, 1.0) as f64
                    } else {
                        0.5
                    };
                    return (at(i) + (at(next) - at(i)) * t, true);
                }
                i = next;
            }
            (at(i), true)
        };
        let (a, a_ok) = edge(k0, true, before);
        let (b, b_ok) = edge(k1, false, after);
        out.push(Run {
            a: a.max(0.0),
            b: b.max(a),
            a_ok,
            b_ok,
            note,
            cents: level,
        });
    }
    out
}

fn median(v: &[f32]) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    if s.is_empty() {
        0.0
    } else {
        s[s.len() / 2]
    }
}

/// "C4 +32 cents, 0.4 s".
pub fn label(m: &TuneMark, rate: u32) -> String {
    format!(
        "{} {:+.0} cents, {:.1} s",
        nirutuner::tunings::note_name(m.note),
        m.cents,
        (m.b - m.a).max(0.0) / rate.max(1) as f64
    )
}

/// Frames of `marks` inside `a..b` (clip frames).
pub fn frames_in(marks: &[TuneMark], a: f64, b: f64) -> f64 {
    marks
        .iter()
        .map(|m| (m.b.min(b) - m.a.max(a)).max(0.0))
        .sum()
}

// ------------------------------------------------------------- the cache

/// The pitch of a file is read once per settings-free key (path, size,
/// time, the frames read): the dialog's settings only re-run `check`.
type Key = (std::path::PathBuf, u64, u128, u64, u64);

type Cache = std::sync::Mutex<Vec<(Key, std::sync::Arc<Pitch>)>>;

fn cache() -> &'static Cache {
    static C: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// The cache keeps this many takes.
const CACHED: usize = 16;

fn key(path: &std::path::Path, a: u64, b: u64) -> Option<Key> {
    let m = std::fs::metadata(path).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((path.to_path_buf(), m.len(), t, a, b))
}

/// The pitch of frames `a..b` of `path` (cached; `mono` is read only
/// when it is not cached yet).
pub fn pitch_of(
    path: &std::path::Path,
    a: u64,
    b: u64,
    mono: impl FnOnce() -> Result<(Vec<f32>, u32), String>,
    prog: &mut dyn FnMut(f32),
) -> Result<std::sync::Arc<Pitch>, String> {
    let k = key(path, a, b);
    if let Some(k) = &k {
        if let Ok(c) = cache().lock() {
            if let Some((_, p)) = c.iter().find(|(x, _)| x == k) {
                prog(1.0);
                return Ok(p.clone());
            }
        }
    }
    let (m, rate) = mono()?;
    let p = std::sync::Arc::new(read(&m, rate, prog));
    if let Some(k) = k {
        if let Ok(mut c) = cache().lock() {
            c.retain(|(x, _)| x != &k);
            c.push((k, p.clone()));
            while c.len() > CACHED {
                c.remove(0);
            }
        }
    }
    Ok(p)
}

// ---------------------------------------------------------- on the clips

/// The tuning marks of clip `clip` (the take that plays) on the timeline:
/// (beat of its start, beat of its end, the mark in clip frames), in time
/// order.
pub fn timeline(
    p: &crate::model::Project,
    tm: &crate::tempo::TempoMap,
    clip: u32,
) -> Vec<(f64, f64, TuneMark)> {
    let Some((_, c)) = p.find_clip(clip) else {
        return Vec::new();
    };
    let crate::model::ClipData::Audio { frames, .. } = &c.data else {
        return Vec::new();
    };
    let i = crate::taketools::clip_info(c, c.take);
    let s0 = tm.beat_to_sample(c.start);
    let mut v: Vec<(f64, f64, TuneMark)> = i
        .tune
        .iter()
        .filter(|m| m.a < *frames as f64)
        .map(|m| {
            let m = TuneMark {
                a: m.a.max(0.0),
                b: m.b.min(*frames as f64),
                ..*m
            };
            (tm.sample_to_beat(s0 + m.a), tm.sample_to_beat(s0 + m.b), m)
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48000;

    /// A sung-like tone: a fundamental with falling partials, the pitch
    /// in cents from A3 (220 Hz) given per sample by `cents`.
    fn tone(secs: f64, cents: impl Fn(f64) -> f64) -> Vec<f32> {
        let n = (secs * SR as f64) as usize;
        let mut ph = 0.0f64;
        (0..n)
            .map(|i| {
                let t = i as f64 / SR as f64;
                let hz = 220.0 * 2f64.powf(cents(t) / 1200.0);
                ph += std::f64::consts::TAU * hz / SR as f64;
                let mut v = 0.0;
                for h in 1..=6 {
                    v += (ph * h as f64).sin() / (h * h) as f64;
                }
                (v * 0.3) as f32
            })
            .collect()
    }

    fn found(x: &[f32], c: Check) -> Found {
        check(&read(x, SR, &mut |_| {}), &c)
    }

    #[test]
    fn vibrato_in_tune_is_not_flagged() {
        // 5.5 Hz vibrato, 20 cents each way, 4 s.
        let x = tone(4.0, |t| 20.0 * (std::f64::consts::TAU * 5.5 * t).sin());
        let f = found(&x, Check::default());
        assert!(f.stretches.is_empty(), "{:?}", f.stretches);
        assert!(f.checked > 3.5, "{}", f.checked);
    }

    #[test]
    fn a_sharp_stretch_is_flagged_at_its_edges() {
        // In tune 1.5 s, 35 cents sharp from 1.5 to 2.6 s, in tune again,
        // all with a little vibrato.
        let x = tone(4.0, |t| {
            let v = 8.0 * (std::f64::consts::TAU * 5.0 * t).sin();
            if (1.5..2.6).contains(&t) {
                35.0 + v
            } else {
                v
            }
        });
        let f = found(&x, Check::default());
        assert_eq!(f.stretches.len(), 1, "{:?}", f.stretches);
        let s = f.stretches[0];
        let (a, b) = (s.a as f64 / SR as f64, s.b as f64 / SR as f64);
        eprintln!("found {a:.4}..{b:.4} s, {} cents", s.cents);
        assert!((a - 1.5).abs() < 0.020, "start {a}");
        assert!((b - 2.6).abs() < 0.020, "end {b}");
        assert_eq!(s.note, 57, "A3");
        assert!((s.cents - 35.0).abs() <= 4.0, "{}", s.cents);
        let m = s.mark(0.0);
        assert_eq!(label(&m, SR), format!("A3 {:+.0} cents, 1.1 s", s.cents));
    }

    #[test]
    fn a_flat_stretch_after_silence_is_flagged() {
        let mut x = vec![0.0f32; SR as usize / 2];
        x.extend(tone(1.0, |_| -40.0));
        x.extend(vec![0.0f32; SR as usize / 2]);
        let f = found(&x, Check::default());
        assert_eq!(f.stretches.len(), 1, "{:?}", f.stretches);
        let s = f.stretches[0];
        let (a, b) = (s.a as f64 / SR as f64, s.b as f64 / SR as f64);
        eprintln!("found {a:.4}..{b:.4} s, {} cents", s.cents);
        assert!((a - 0.5).abs() < 0.02, "start {a}");
        assert!((b - 1.5).abs() < 0.02, "end {b}");
        assert!(s.cents < -30.0);
    }

    #[test]
    fn short_slides_and_the_tolerance_are_respected() {
        // A 60 ms scoop into the note (below the 150 ms minimum) and a
        // held note 18 cents sharp (inside a voice's 25).
        let x = tone(3.0, |t| if t < 0.06 { -80.0 + t * 1000.0 } else { 18.0 });
        assert!(found(&x, Check::default()).stretches.is_empty());
        // A guitar is held to 12 cents.
        let g = found(&x, Source::Guitar.check());
        assert_eq!(g.stretches.len(), 1, "{:?}", g.stretches);
        assert!((g.stretches[0].cents - 18.0).abs() <= 3.0);
    }

    #[test]
    fn a_chord_is_not_checked_and_says_so() {
        // E major on three strings, each in tune, together: no single
        // pitch to measure.
        let n = 3 * SR as usize;
        let hz = [164.81f64, 207.65, 246.94];
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f64 / SR as f64;
                hz.iter()
                    .map(|h| {
                        (1..=4)
                            .map(|k| (std::f64::consts::TAU * h * k as f64 * t).sin() / k as f64)
                            .sum::<f64>()
                    })
                    .sum::<f64>() as f32
                    * 0.1
            })
            .collect();
        let f = found(&x, Source::Guitar.check());
        assert!(f.stretches.is_empty(), "{:?}", f.stretches);
        eprintln!(
            "chord: checked {:.2} s, unchecked {:.2} s",
            f.checked, f.unchecked
        );
        assert!(f.checked + f.unchecked > 2.5);
    }

    #[test]
    fn a_reference_of_432_moves_the_notes() {
        // 432 Hz tuning: in tune against 432, 32 cents flat against 440.
        let x = tone(2.0, |_| 1200.0 * (432.0f64 / 440.0).log2());
        let mut c = Check::default();
        assert_eq!(found(&x, c).stretches.len(), 1);
        c.a4 = 432.0;
        assert!(found(&x, c).stretches.is_empty());
    }

    /// The time to read a 3-minute take (release builds; printed).
    #[test]
    fn three_minutes_read_in_reasonable_time() {
        let x = tone(180.0, |t| 15.0 * (std::f64::consts::TAU * 5.0 * t).sin());
        let t0 = std::time::Instant::now();
        let p = read(&x, SR, &mut |_| {});
        let read_s = t0.elapsed().as_secs_f64();
        let t1 = std::time::Instant::now();
        let f = check(&p, &Check::default());
        let check_ms = t1.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "3 min take: read {read_s:.2} s (two passes), check {check_ms:.1} ms, {} readings",
            p.fwd.len()
        );
        assert!(f.stretches.is_empty());
        assert!(check_ms < 500.0);
    }
}
