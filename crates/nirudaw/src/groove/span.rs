//! TEMPO FROM PLAYING over the take only (1.5.1).
//!
//! 1.5.0 replaced the whole tempo map with the one found in the take, so
//! tempo and signature changes elsewhere (a song's own tempo, a change
//! later in the song) were lost. Here the map changes only over the
//! analysed take's span:
//!
//! - **Before the take** every tempo and signature point stays as it is.
//!   The take's first beat is reached from an old bar line (the origin)
//!   with whole counts, so the downbeat lands on a bar line: the lead-in
//!   from the origin gets its own tempo, within 20 % of the first beat's
//!   where any bar line allows it (else up to twice or half).
//!   The origin is the bar line that needs the smallest tempo change, no
//!   further back than 16 bars and never before the last old point (or
//!   song boundary) before the take. A project with nothing before the
//!   take may instead move everything later (`shift`), as in 1.5.0.
//! - **Over the take** the beats get tempo points (as in
//!   `groove::tempo_points`, within 2 ms of every beat); old points
//!   inside it are replaced.
//! - **After the take**, when anything comes after it (clips, markers,
//!   parts, songs, lyrics, automation, tempo or signature points), the
//!   last beat leads with whole counts into a new bar line `E` that
//!   sounds exactly when an old bar line `E_old` did (plus `shift`; the
//!   nearest bar line the playing reaches within 25 % of its last tempo,
//!   and what lies between keeps its seconds). From
//!   there the old map goes on unchanged, `delta = E - E_old` beats later:
//!   the old tempo (a point at `E` puts it back), every later point moved
//!   by exactly `delta`, so what comes after keeps its seconds and its
//!   place in the bars. When nothing comes after, the take's last tempo
//!   goes on.
//! - A take that crosses a song's start or end is refused: each song has
//!   its own tempo.
use crate::model::{MeterPoint, Project, TempoPoint, Time, TimeMode};
use crate::ops::Op;
use crate::tempo::TempoMap;

/// Tolerances in beats.
const EPS: f64 = 1e-6;

/// The new time map over a take's span.
#[derive(Clone, Debug, PartialEq)]
pub struct SpanMap {
    pub time: Time,
    /// Seconds everything moves later (only with nothing before the take).
    pub shift: f64,
    /// The old bar line the lead-in starts from: old beats before it stay.
    pub origin: f64,
    /// `(E_old, delta)`: old beats from `E_old` on move by `delta`.
    pub after: Option<(f64, f64)>,
    /// The new map's first and last beat of the take (for the message).
    pub span: (f64, f64),
}

impl SpanMap {
    /// Where an old beat lies in the new map (beats): exact before the
    /// origin and after the take, by its seconds in between.
    pub fn conv(&self, ot: &TempoMap, nt: &TempoMap, rate: u32, b: f64) -> f64 {
        if self.shift == 0.0 && b <= self.origin + 1e-12 {
            return b;
        }
        if let Some((e_old, delta)) = self.after {
            if b >= e_old - 1e-12 {
                return b + delta;
            }
        }
        nt.sample_to_beat(ot.beat_to_sample(b) + self.shift * rate as f64)
    }

    /// An old beat of a part, song, loop or punch edge: moved only after
    /// the take (inside it, it stays on its bar).
    pub fn edge(&self, b: f64) -> f64 {
        match self.after {
            Some((e_old, delta)) if b >= e_old - 1e-12 => b + delta,
            _ => b,
        }
    }
}

fn bar_number(tm: &TempoMap, beat: f64) -> i64 {
    tm.bar_of(beat).0 + 1
}

/// Anything of the project that starts after old beat `b` (the end of the
/// take): then the old map is put back after it.
fn anything_after(p: &Project, b: f64) -> bool {
    let after = |x: f64| x > b + EPS;
    p.time.tempo.iter().any(|t| after(t.beat))
        || p.time.meter.iter().any(|m| after(m.beat))
        || p.markers.iter().any(|m| after(m.beat))
        || p.lyrics.iter().any(|l| after(l.beat))
        || p.parts.iter().any(|x| after(x.end))
        || p.songs.iter().any(|s| after(s.end))
        || p.tracks.iter().any(|t| {
            t.clips.iter().any(|c| after(c.start))
                || t.automation
                    .iter()
                    .any(|l| l.points.iter().any(|pt| after(pt.0)))
        })
}

/// The tempo map for beats at `times` (seconds of the project, smoothed
/// already, in order), changing the old map only over the take: see the
/// module. `counts` per bar and `q` quarter notes per count of the meter
/// at the take, `downbeat` the beat (0-based) on a bar line, `tol` the
/// most a beat may drift from its point (seconds). Err: why not.
pub fn span_map(
    p: &Project,
    times: &[f64],
    counts: u32,
    q: f64,
    downbeat: usize,
    tol: f64,
) -> Result<SpanMap, String> {
    if times.len() < 2 {
        return Err("Tempo from playing: too few beats".into());
    }
    let ot = TempoMap::new(&p.time, p.sample_rate);
    let counts = counts.max(1) as usize;
    let (t0, tl) = (times[0], times[times.len() - 1]);
    let (b0, bl) = (ot.secs_to_beat(t0), ot.secs_to_beat(tl));
    // A song's start or end inside the take.
    for s in &p.songs {
        for x in [s.start, s.end] {
            if x > b0 + EPS && x < bl - EPS {
                return Err(format!(
                    "Tempo from playing: the take crosses the {} of song {} (each song keeps its own tempo); analyse the part in each song on its own",
                    if x == s.start { "start" } else { "end" },
                    s.name
                ));
            }
        }
    }
    // The last old point (or song boundary) at or before the take, and
    // the first one after it.
    let pts = p
        .time
        .tempo
        .iter()
        .map(|t| t.beat)
        .chain(p.time.meter.iter().map(|m| m.beat))
        .chain(p.songs.iter().flat_map(|s| [s.start, s.end]));
    let mut lo = 0.0f64;
    let mut hi: Option<f64> = None;
    for x in pts {
        if x <= b0 + EPS {
            lo = lo.max(x);
        } else if x >= bl - EPS {
            hi = Some(hi.map_or(x, |h: f64| h.min(x)));
        }
    }
    let dt: Vec<f64> = times.windows(2).map(|w| (w[1] - w[0]).max(1e-4)).collect();
    let bpm1 = 60.0 * q / dt[0];
    let r = (counts - downbeat % counts) % counts;
    // The origin: an old bar line and whole counts before the first beat.
    let mut best: Option<(f64, f64, usize, f64)> = None; // (cost, origin, n, bpm)
    let (mut bar, _, _) = ot.bar_of(b0 + 1e-9);
    for _ in 0..16 {
        let origin = ot.bar_start(bar);
        if origin < lo - EPS || bar < 0 {
            break;
        }
        let g = t0 - ot.beat_to_secs(origin);
        let mut n = r;
        while n <= r + counts * 64 {
            let cand = if n == 0 {
                (g.abs() < 1e-3).then_some((0.0, bpm1))
            } else if g > 1e-3 {
                let bpm = 60.0 * q * n as f64 / g;
                (10.0..=400.0)
                    .contains(&bpm)
                    .then(|| ((bpm / bpm1).ln().abs(), bpm))
            } else {
                None
            };
            if let Some((d, bpm)) = cand {
                if best.is_none_or(|b| d < b.0 - 1e-12) {
                    best = Some((d, origin, n, bpm));
                }
            }
            n += counts;
        }
        bar -= 1;
    }
    let (origin, lead, lead_bpm, shift) = match best {
        Some((d, origin, n, bpm)) if d <= 1.2f64.ln() => (origin, n, bpm, 0.0),
        _ if lo <= EPS && p.time.tempo.iter().all(|t| t.beat <= EPS) => {
            // Nothing before the take: whole counts at the first tempo
            // from the start, the music later (as in 1.5.0).
            let beat_s = 60.0 * q / bpm1;
            let mut n = if r == 0 { counts } else { r };
            while (n as f64) * beat_s < t0 - 1e-9 {
                n += counts;
            }
            (0.0, n, bpm1, n as f64 * beat_s - t0)
        }
        // Else the bar before the first beat plays at another tempo (at
        // most twice or half the first beat's).
        Some((d, origin, n, bpm)) if d <= 2f64.ln() => (origin, n, bpm, 0.0),
        _ => {
            return Err(format!(
                "Tempo from playing: the take starts too soon after the change at bar {} for whole bars before its first beat; move that change or the take",
                bar_number(&ot, lo)
            ))
        }
    };
    let t: Vec<f64> = times.iter().map(|x| x + shift).collect();
    // The beats' places in the new map.
    let beat_of = |i: usize| origin + (lead + i) as f64 * q;
    let before: Vec<TempoPoint> = p
        .time
        .tempo
        .iter()
        .filter(|x| x.beat < origin - EPS)
        .copied()
        .collect();
    let mut tempo: Vec<TempoPoint> = Vec::new();
    if lead > 0 {
        tempo.push(TempoPoint {
            beat: origin,
            bpm: lead_bpm.clamp(10.0, 400.0),
            ramp: false,
        });
    }
    // Over the take: one tempo as long as it keeps every beat within tol.
    let mut k = 0;
    while k + 1 < t.len() {
        let mut j = k + 1;
        while j + 1 < t.len() {
            let cand = j + 1;
            let bpm = 60.0 * q * (cand - k) as f64 / (t[cand] - t[k]);
            let ok = (k + 1..cand).all(|i| {
                let pred = t[k] + (i - k) as f64 * 60.0 * q / bpm;
                (pred - t[i]).abs() <= tol
            });
            if !ok {
                break;
            }
            j = cand;
        }
        let bpm = 60.0 * q * (j - k) as f64 / (t[j] - t[k]);
        tempo.push(TempoPoint {
            beat: beat_of(k),
            bpm: bpm.clamp(10.0, 400.0),
            ramp: false,
        });
        k = j;
    }
    let last = t.len() - 1;
    let last_bpm = tempo.last().map_or(bpm1, |x| x.bpm);
    let keep_meter = |m: &&MeterPoint| m.beat <= origin + EPS;
    let mut meter: Vec<MeterPoint> = p.time.meter.iter().filter(keep_meter).copied().collect();
    let mut after = None;
    if anything_after(p, bl) {
        // E_old: an old bar line after the take (not past the next old
        // point); E: a new bar line whole counts after the last beat that
        // sounds when E_old did.
        let mut best: Option<(f64, f64, usize, f64)> = None; // (cost, e_old, k, bpm)
        let mut e_old = ot.next_bar_line(bl + 1e-9);
        for _ in 0..16 {
            if hi.is_some_and(|h| e_old > h + EPS) {
                break;
            }
            let s = ot.beat_to_secs(e_old) - tl;
            if s > 1e-3 {
                let mut kk = (counts - (lead + last) % counts) % counts;
                if kk == 0 {
                    kk = counts;
                }
                while kk <= counts * 64 {
                    let bpm = 60.0 * q * kk as f64 / s;
                    if (10.0..=400.0).contains(&bpm) {
                        let d = (bpm / last_bpm).ln().abs();
                        if best.is_none_or(|b| d < b.0 - 1e-12) {
                            best = Some((d, e_old, kk, bpm));
                        }
                    }
                    kk += counts;
                }
            }
            // The nearest bar line that the playing reaches at about its
            // own tempo (what comes between keeps its seconds).
            if best.is_some_and(|b| b.0 <= 1.25f64.ln()) {
                break;
            }
            e_old = ot.next_bar_line(e_old + 1e-9);
        }
        let Some((d, e_old, kk, bpm)) = best.filter(|b| b.0 <= 2f64.ln()) else {
            return Err(format!(
                "Tempo from playing: the take ends too close to the change at bar {} to finish its bar; move that change or the take",
                bar_number(&ot, hi.unwrap_or(bl))
            ));
        };
        let _ = d;
        let e = beat_of(last) + kk as f64 * q;
        let delta = e - e_old;
        tempo.push(TempoPoint {
            beat: beat_of(last),
            bpm: bpm.clamp(10.0, 400.0),
            ramp: false,
        });
        // The old tempo from E on.
        if !p.time.tempo.iter().any(|x| (x.beat - e_old).abs() <= EPS) {
            let gov = p
                .time
                .tempo
                .iter()
                .rev()
                .find(|x| x.beat <= e_old + EPS)
                .copied();
            tempo.push(TempoPoint {
                beat: e,
                bpm: ot.bpm_at(e_old),
                ramp: gov.is_some_and(|g| g.ramp),
            });
        }
        tempo.dedup_by(|b, a| (a.bpm - b.bpm).abs() < 1e-9 && !a.ramp && !b.ramp);
        tempo.extend(
            p.time
                .tempo
                .iter()
                .filter(|x| x.beat >= e_old - EPS)
                .map(|x| TempoPoint {
                    beat: x.beat + delta,
                    ..*x
                }),
        );
        // The old signature from E on.
        let (num, den) = ot.meter_at(e_old);
        let here = meter.last().map(|m| (m.num, m.den));
        if !p.time.meter.iter().any(|m| (m.beat - e_old).abs() <= EPS) && here != Some((num, den)) {
            meter.push(MeterPoint { beat: e, num, den });
        }
        meter.extend(
            p.time
                .meter
                .iter()
                .filter(|m| m.beat >= e_old - EPS)
                .map(|m| MeterPoint {
                    beat: m.beat + delta,
                    ..*m
                }),
        );
        after = Some((e_old, delta));
    }
    if after.is_none() {
        tempo.dedup_by(|b, a| (a.bpm - b.bpm).abs() < 1e-9 && !a.ramp && !b.ramp);
    }
    // A plain point where the old map's last point before the take had
    // the same tempo is one.
    if let (Some(a), Some(b)) = (before.last(), tempo.first()) {
        if (a.bpm - b.bpm).abs() < 1e-9 && !a.ramp && !b.ramp {
            tempo.remove(0);
        }
    }
    let mut tempo: Vec<TempoPoint> = before.into_iter().chain(tempo).collect();
    if tempo.is_empty() || tempo[0].beat > EPS {
        let b = tempo.first().map_or(bpm1, |x| x.bpm);
        tempo.insert(
            0,
            TempoPoint {
                beat: 0.0,
                bpm: b,
                ramp: false,
            },
        );
    }
    if meter.is_empty() {
        meter = Time::default().meter;
    }
    let time = Time {
        mode: TimeMode::Bars,
        tempo,
        meter,
    };
    Ok(SpanMap {
        time,
        shift,
        origin,
        after,
        span: (beat_of(0), beat_of(last)),
    })
}

/// The ops (one undo step with `Op::Batch`) that lay `m` under the
/// project: everything keeps where it sounds (`SpanMap::conv`), parts,
/// songs, the loop and the punch stay on their bars over the take and
/// move with the old map after it. Then `Op::SetTime`.
pub fn span_ops(p: &Project, m: &SpanMap) -> Vec<Op> {
    let ot = TempoMap::new(&p.time, p.sample_rate);
    let nt = TempoMap::new(&m.time, p.sample_rate);
    let rate = p.sample_rate;
    let mut ops = super::keep_time_with(p, |b| m.conv(&ot, &nt, rate, b));
    if m.after.is_some() {
        let parts: Vec<_> = p
            .parts
            .iter()
            .map(|x| {
                let mut x = x.clone();
                (x.start, x.end) = (m.edge(x.start), m.edge(x.end));
                x
            })
            .collect();
        if parts != p.parts {
            ops.push(Op::SetParts { parts });
        }
        let songs: Vec<_> = p
            .songs
            .iter()
            .map(|x| {
                let mut x = x.clone();
                (x.start, x.end) = (m.edge(x.start), m.edge(x.end));
                x
            })
            .collect();
        if songs != p.songs {
            ops.push(Op::SetSongs { songs });
        }
        for (r, loop_) in [(p.looping, true), (p.punch, false)] {
            let mut n = r;
            (n.start, n.end) = (m.edge(r.start), m.edge(r.end));
            if n != r {
                ops.push(if loop_ {
                    Op::SetLoop { range: n }
                } else {
                    Op::SetPunch { range: n }
                });
            }
        }
    }
    ops.push(Op::SetTime {
        time: m.time.clone(),
    });
    ops
}
