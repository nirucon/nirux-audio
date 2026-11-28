//! Edit mode's model: the pitch curve of a take, the notes found in it,
//! the per-note edits (stored as compact text with the project) and the
//! shift curve the render follows.
use crate::detect::Detector;
use crate::scales;

/// One analysis frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    /// Detected pitch (MIDI, fractional), 0 when unvoiced.
    pub pitch: f32,
    /// The pitch without its vibrato (a 4 Hz zero-phase low-pass).
    pub slow: f32,
    pub rms: f32,
}

/// The pitch curve of a take.
#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub sr: f32,
    /// Samples between frames; frame k is at sample `k * hop`.
    pub hop: usize,
    pub frames: Vec<Frame>,
}

impl Analysis {
    pub fn frame_rate(&self) -> f32 {
        self.sr / self.hop as f32
    }
    pub fn time_of(&self, k: usize) -> f64 {
        (k * self.hop) as f64 / self.sr as f64
    }
    pub fn frame_at(&self, secs: f64) -> usize {
        ((secs * self.sr as f64 / self.hop as f64).round().max(0.0) as usize)
            .min(self.frames.len().saturating_sub(1))
    }
}

/// A note and what the user asked of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f64,
    pub end: f64,
    /// Where the note should be (MIDI).
    pub target: f32,
    /// How far its average moves to `target`, 0..1.
    pub correct: f32,
    /// How much of its slow drift is removed, 0..1.
    pub straighten: f32,
    /// How much of its vibrato is removed, 0..1.
    pub vibrato: f32,
    /// Its sung average (MIDI), from the analysis (not saved).
    pub avg: f32,
}

impl Note {
    /// Where the note's average ends up.
    pub fn shown(&self) -> f32 {
        self.avg + self.correct * (self.target - self.avg)
    }
    pub fn edited(&self) -> bool {
        self.correct > 0.0 || self.straighten > 0.0 || self.vibrato > 0.0
    }
}

/// Analyse a take: the pitch of every frame (5 ms) with the same detector
/// as Live mode, centred in time, cleaned of single-frame errors, and the
/// slow curve.
pub fn analyse(audio: &[f32], sr: f32, fmin: f32, fmax: f32, sensitivity: f32) -> Analysis {
    let mut det = Detector::new(sr, fmin, fmax);
    det.set_sensitivity(sensitivity);
    let hop = det.hop;
    let delay = det.delay();
    let n = audio.len();
    let count = n / hop + 1;
    let mut frames = vec![Frame::default(); count];
    let mut t = 0usize;
    while t < n + delay + hop {
        let x = audio.get(t).copied().unwrap_or(0.0);
        if det.push(x) {
            // This estimate describes the input `delay` samples back.
            let centre = (t + 1) as i64 - delay as i64;
            if centre >= 0 {
                let k = (centre as f32 / hop as f32).round() as usize;
                if k < count {
                    let p = det.out;
                    frames[k] = Frame {
                        pitch: if p.voiced {
                            scales::hz_to_midi(p.hz(sr))
                        } else {
                            0.0
                        },
                        slow: 0.0,
                        rms: p.rms,
                    };
                }
            }
        }
        t += 1;
    }
    clean(&mut frames);
    let mut a = Analysis { sr, hop, frames };
    smooth_slow(&mut a);
    a
}

/// Median of three on voiced runs, octave slips folded back, islands
/// shorter than 20 ms removed.
fn clean(f: &mut [Frame]) {
    let n = f.len();
    // Outliers (a release or an attack read an octave or a fifth off):
    // frames far from the median of their 45 ms neighbourhood go.
    let raw: Vec<f32> = f.iter().map(|x| x.pitch).collect();
    let mut win: Vec<f32> = Vec::with_capacity(9);
    for k in 0..n {
        if raw[k] <= 0.0 {
            continue;
        }
        win.clear();
        win.extend(
            raw[k.saturating_sub(4)..(k + 5).min(n)]
                .iter()
                .filter(|&&v| v > 0.0),
        );
        let m = median(&mut win);
        if (raw[k] - m).abs() > 2.5 {
            f[k].pitch = 0.0;
        }
    }
    let raw: Vec<f32> = f.iter().map(|x| x.pitch).collect();
    for k in 1..n.saturating_sub(1) {
        let (a, b, c) = (raw[k - 1], raw[k], raw[k + 1]);
        if a > 0.0 && b > 0.0 && c > 0.0 {
            let mut v = [a, b, c];
            v.sort_by(|x, y| x.total_cmp(y));
            let m = v[1];
            // An octave slip: fold toward the neighbours.
            let mut p = b;
            if (p - m).abs() > 9.0 {
                p -= 12.0 * ((p - m) / 12.0).round();
            }
            f[k].pitch = if (p - m).abs() > 0.5 { m } else { p };
        }
    }
    let mut k = 0;
    while k < n {
        if f[k].pitch > 0.0 {
            let s = k;
            while k < n && f[k].pitch > 0.0 {
                k += 1;
            }
            if k - s < 4 {
                for x in &mut f[s..k] {
                    x.pitch = 0.0;
                }
            }
        } else {
            k += 1;
        }
    }
}

/// A zero-phase low-pass of each voiced run (forward and backward
/// one-poles at 4 Hz).
fn smooth_slow(a: &mut Analysis) {
    let fr = a.frame_rate();
    let c = 1.0 - (-std::f32::consts::TAU * 4.0 / fr).exp();
    let f = &mut a.frames;
    let n = f.len();
    let mut k = 0;
    while k < n {
        if f[k].pitch <= 0.0 {
            f[k].slow = 0.0;
            k += 1;
            continue;
        }
        let s = k;
        while k < n && f[k].pitch > 0.0 {
            k += 1;
        }
        let mut z = f[s].pitch;
        for x in f[s..k].iter_mut() {
            z += c * (x.pitch - z);
            x.slow = z;
        }
        let mut z = f[k - 1].slow;
        for x in f[s..k].iter_mut().rev() {
            z += c * (x.slow - z);
            x.slow = z;
        }
    }
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// The sung average of the frames between `start` and `end` (median of the
/// middle 70 %), 0 when nothing in it is pitched.
pub fn average(a: &Analysis, start: f64, end: f64) -> f32 {
    let (k0, k1) = (a.frame_at(start), a.frame_at(end));
    let span = k1.saturating_sub(k0);
    let lo = k0 + span * 15 / 100;
    let hi = (k1 - span * 15 / 100).max(lo + 1).min(a.frames.len());
    let mut v: Vec<f32> = a.frames[lo.min(hi)..hi]
        .iter()
        .filter(|f| f.pitch > 0.0)
        .map(|f| f.pitch)
        .collect();
    if v.is_empty() {
        v = a.frames[k0.min(a.frames.len())..k1.min(a.frames.len())]
            .iter()
            .filter(|f| f.pitch > 0.0)
            .map(|f| f.pitch)
            .collect();
    }
    median(&mut v)
}

/// Find the notes: voiced runs, split where the slow pitch settles a good
/// way from the note so far, or where the level dips (a new syllable on
/// the same pitch); notes shorter than 60 ms join a neighbour.
pub fn segment(a: &Analysis, mask: u16) -> Vec<Note> {
    let f = &a.frames;
    let n = f.len();
    let fr = a.frame_rate();
    let settle = ((0.04 * fr).round() as usize).max(3);
    let min_len = ((0.06 * fr).round() as usize).max(4);
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    let mut k = 0;
    while k < n {
        if f[k].pitch <= 0.0 {
            k += 1;
            continue;
        }
        let run0 = k;
        while k < n && f[k].pitch > 0.0 {
            k += 1;
        }
        let run1 = k;
        // Split inside the run.
        let mut seg0 = run0;
        let mut sum = 0.0f32;
        let mut cnt = 0usize;
        let mut away = 0usize;
        let mut lvl = f[run0].rms;
        let mut low = 0usize;
        let lc = 1.0 - (-1.0 / (0.1 * fr)).exp();
        for j in run0..run1 {
            let s = f[j].slow;
            let centre = if cnt > 0 { sum / cnt as f32 } else { s };
            if cnt >= settle && (s - centre).abs() > 0.65 {
                away += 1;
            } else {
                away = 0;
                sum += s;
                cnt += 1;
            }
            if away >= settle {
                // The cut goes where the pitch crossed half way.
                let mid = 0.5 * (centre + s);
                let up = s > centre;
                let mut q = j + 1 - away;
                while q > seg0 + 1 && ((f[q - 1].slow > mid) == up) {
                    q -= 1;
                }
                cuts.push((seg0, q));
                seg0 = q;
                sum = f[q..=j].iter().map(|x| x.slow).sum();
                cnt = j + 1 - q;
                away = 0;
                lvl = f[j].rms;
                low = 0;
                continue;
            }
            // A dip in level and back: a new syllable on the same pitch.
            let r = f[j].rms;
            if r < 0.25 * lvl {
                low += 1;
            } else {
                if low >= 2 && j - seg0 > min_len && run1 - j > min_len {
                    let q = j - low / 2;
                    cuts.push((seg0, q));
                    seg0 = q;
                    sum = f[q..=j].iter().map(|x| x.slow).sum();
                    cnt = j + 1 - q;
                    away = 0;
                }
                low = 0;
                lvl += lc * (r - lvl);
                lvl = lvl.max(r * 0.5);
            }
        }
        cuts.push((seg0, run1));
    }
    // Pitch cuts that leave both sides on the same note are undone.
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for (s, e) in cuts {
        if let Some(last) = joined.last_mut() {
            if last.1 == s {
                let a1 = average(a, a.time_of(last.0), a.time_of(last.1));
                let a2 = average(a, a.time_of(s), a.time_of(e));
                let dipped = f[s.saturating_sub(1)..(s + 2).min(n)]
                    .iter()
                    .any(|x| x.rms < 0.3 * f[last.0..e].iter().map(|y| y.rms).fold(0.0, f32::max));
                if (a1 - a2).abs() < 0.5 && !dipped {
                    last.1 = e;
                    continue;
                }
            }
        }
        joined.push((s, e));
    }
    let cuts = joined;
    // Short pieces join the neighbour nearest in pitch (when touching).
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in cuts {
        if e - s < min_len {
            if let Some(last) = merged.last_mut() {
                if last.1 == s {
                    last.1 = e;
                    continue;
                }
            }
            merged.push((s, e));
        } else if let Some(last) = merged.last_mut() {
            if last.1 == s && last.1 - last.0 < min_len {
                last.1 = e;
            } else {
                merged.push((s, e));
            }
        } else {
            merged.push((s, e));
        }
    }
    merged
        .into_iter()
        .filter(|(s, e)| e - s >= min_len)
        .map(|(s, e)| {
            let start = a.time_of(s);
            let end = a.time_of(e);
            let avg = average(a, start, end);
            Note {
                start,
                end,
                target: scales::nearest(avg, mask),
                correct: 0.0,
                straighten: 0.0,
                vibrato: 0.0,
                avg,
            }
        })
        .filter(|n| n.avg > 0.0)
        .collect()
}

/// Notes as text: `v1;start_ms:end_ms:target_cents:correct:straighten:vibrato;...`
/// (target in cents above MIDI 0, the amounts in percent).
pub fn to_text(notes: &[Note]) -> String {
    let mut s = String::from("v1");
    for n in notes {
        s.push_str(&format!(
            ";{}:{}:{}:{}:{}:{}",
            (n.start * 1000.0).round() as i64,
            (n.end * 1000.0).round() as i64,
            (n.target * 100.0).round() as i64,
            (n.correct * 100.0).round() as i64,
            (n.straighten * 100.0).round() as i64,
            (n.vibrato * 100.0).round() as i64,
        ));
    }
    s
}

pub fn from_text(text: &str) -> Option<Vec<Note>> {
    let mut parts = text.trim().split(';');
    if parts.next()? != "v1" {
        return None;
    }
    let mut out = Vec::new();
    for p in parts {
        let v: Vec<i64> = p.split(':').filter_map(|x| x.trim().parse().ok()).collect();
        if v.len() != 6 || v[1] <= v[0] || v[0] < 0 {
            continue;
        }
        let pct = |x: i64| (x as f32 * 0.01).clamp(0.0, 1.0);
        out.push(Note {
            start: v[0] as f64 / 1000.0,
            end: v[1] as f64 / 1000.0,
            target: (v[2] as f32 * 0.01).clamp(0.0, 127.0),
            correct: pct(v[3]),
            straighten: pct(v[4]),
            vibrato: pct(v[5]),
            avg: 0.0,
        });
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    Some(out)
}

/// Fill in each note's sung average from the analysis.
pub fn measure(notes: &mut [Note], a: &Analysis) {
    for n in notes.iter_mut() {
        n.avg = average(a, n.start, n.end);
        if n.avg <= 0.0 {
            n.avg = n.target;
        }
    }
}

/// The shift (semitones) the edits ask for at each frame of the
/// analysis, smoothed a little across note edges.
pub fn shift_curve(a: &Analysis, notes: &[Note]) -> Vec<f32> {
    let n = a.frames.len();
    let mut s = vec![0.0f32; n];
    for note in notes {
        if !note.edited() {
            continue;
        }
        let k0 = a.frame_at(note.start);
        let k1 = a.frame_at(note.end).max(k0);
        let base = note.correct * (note.target - note.avg);
        for k in k0..k1.min(n) {
            let f = a.frames[k];
            if f.pitch <= 0.0 {
                s[k] = base;
                continue;
            }
            let drift = f.slow - note.avg;
            let vib = f.pitch - f.slow;
            s[k] = base - note.straighten * drift - note.vibrato * vib;
        }
    }
    // Forward and backward one-poles (about 8 ms).
    let c = 1.0 - (-1.0 / (0.008 * a.frame_rate())).exp();
    let mut z = 0.0;
    for v in s.iter_mut() {
        z += c * (*v - z);
        *v = z;
    }
    let mut z = 0.0;
    for v in s.iter_mut().rev() {
        z += c * (*v - z);
        *v = z;
    }
    s
}

/// The note under `secs`, if any.
pub fn note_at(notes: &[Note], secs: f64) -> Option<usize> {
    notes.iter().position(|n| secs >= n.start && secs < n.end)
}

/// Split note `i` at `secs` (both halves keep the edits).
pub fn split(notes: &mut Vec<Note>, i: usize, secs: f64, a: &Analysis) -> bool {
    let Some(n) = notes.get(i).copied() else {
        return false;
    };
    if secs - n.start < 0.03 || n.end - secs < 0.03 {
        return false;
    }
    let mut left = n;
    let mut right = n;
    left.end = secs;
    right.start = secs;
    left.avg = average(a, left.start, left.end);
    right.avg = average(a, right.start, right.end);
    for h in [&mut left, &mut right] {
        if h.avg <= 0.0 {
            h.avg = n.avg;
        }
        if !h.edited() {
            h.target = h.avg.round();
        }
    }
    notes[i] = left;
    notes.insert(i + 1, right);
    true
}

/// Merge note `i` with the next one when they touch (within 30 ms).
pub fn merge(notes: &mut Vec<Note>, i: usize, a: &Analysis) -> bool {
    if i + 1 >= notes.len() || notes[i + 1].start - notes[i].end > 0.03 {
        return false;
    }
    let next = notes.remove(i + 1);
    let n = &mut notes[i];
    n.end = next.end;
    n.avg = average(a, n.start, n.end);
    n.correct = n.correct.max(next.correct);
    n.straighten = n.straighten.max(next.straighten);
    n.vibrato = n.vibrato.max(next.vibrato);
    true
}
