//! Hit detection, the same code offline and in real time.
//!
//! The detector listens to a mono sum of the track through its bleed
//! filter (a high-pass and a low-pass on the detector only). Two
//! envelopes follow it: a fast one (the peak of the last 15 ms, instant
//! attack) and a reference that falls with it at once and rises in about
//! 8 ms, so it rides on the ring of the last hit and on the noise and
//! bleed under it. A hit starts when the fast envelope passes both the
//! absolute threshold and the reference by the rise that SENSITIVITY
//! sets (6 dB at 0, 3.75 dB at 50 %, 1.5 dB at 100 %): the threshold adapts.
//! The same rise (3 dB more) in an attack band (the signal's first
//! difference, the stick or beater click) also starts a hit: a soft stroke
//! right after a loud one hardly lifts the level, but its click stands out
//! over the ring.
//!
//! A started hit is confirmed after its peak window (`PEAK_MS`), or when
//! the features or the flam guard need longer, after those. Then:
//! - the onset is placed with sub-sample precision on the unfiltered sum:
//!   the first point where it reaches a fifth of the hit's peak (and
//!   clearly more than what rang before), linearly interpolated. The same
//!   rule places a sample's own onset (`own_onset`), so the two line up;
//! - the sidechain key, when there is one, vetoes the hit if it had a
//!   louder hit of its own at the same moment (snare bleed in a tom mic);
//! - the features of the first 25 ms are measured (`features`).
//!
//! The retrigger guard ignores new starts for a while after a hit. The
//! flam guard moves a hit to a louder stroke that follows within its time
//! (the main stroke of a flam), so a flam triggers once.
use crate::features::{self, Features, Scratch};
use niruaudio::dsp::{Biquad, Shape};

/// The peak window after a hit starts (ms).
pub const PEAK_MS: f32 = 6.0;
/// How far before the start the onset is looked for (ms): the bleed
/// filter's delay and the slow rise of a low drum.
pub const PRE_MS: f32 = 3.0;
/// The fraction of the peak that marks the onset.
pub const ONSET_FRACTION: f32 = 0.2;
/// The velocity scale: 0 dBFS is velocity 1, `VELOCITY_RANGE_DB` below
/// is 0.
pub const VELOCITY_RANGE_DB: f32 = 48.0;
/// The fast envelope's hold (ms): longer than half a period of 33 Hz.
const HOLD_MS: f32 = 15.0;
/// The history kept (seconds): enough for the windows at any rate.
const HISTORY_S: f32 = 0.25;

/// How the detector listens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectSettings {
    /// 0..1: how small a rise over what rang before still counts as a hit.
    pub sensitivity: f32,
    /// The absolute floor (dBFS): nothing quieter is a hit. Drawn as the
    /// draggable line over the waveform.
    pub threshold_db: f32,
    /// The retrigger guard (ms): the least time between two hits.
    pub retrigger_ms: f32,
    /// The flam guard (ms, 0 off): a louder stroke this soon after a hit
    /// takes its place, so a flam triggers once, on its main stroke.
    pub flam_ms: f32,
    /// The detector's high-pass (Hz, 0 off). Only the detector hears it.
    pub hp_hz: f32,
    /// The detector's low-pass (Hz, 0 off).
    pub lp_hz: f32,
    /// The sidechain key's rule, used when a key signal is given.
    pub key: Option<KeySettings>,
}

impl Default for DetectSettings {
    fn default() -> Self {
        DetectSettings {
            sensitivity: 0.5,
            threshold_db: -40.0,
            retrigger_ms: 30.0,
            flam_ms: 0.0,
            hp_hz: 0.0,
            lp_hz: 0.0,
            key: None,
        }
    }
}

/// The sidechain key: a hit is dropped when the key track has an attack at
/// the same moment (within 1 ms before to 2 ms after the onset) that is
/// harder than this track's by more than `margin_db`, measured in the attack
/// band (snare bleed in a tom mic: the snare mic's click is far louder,
/// while a real tom stroke is loudest in its own mic). The default, 12 dB,
/// suits bleed some 15 to 25 dB down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeySettings {
    pub margin_db: f32,
}

impl Default for KeySettings {
    fn default() -> Self {
        KeySettings { margin_db: 12.0 }
    }
}

/// One detected hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The onset, in samples from the start of the audio (sub-sample).
    pub pos: f64,
    /// The peak of the track (linear, the unfiltered mono sum) in the
    /// hit's peak window.
    pub peak: f32,
    /// 0..1: the peak on a 48 dB scale under 0 dBFS
    /// (`velocity_of`).
    pub velocity: f32,
    /// The class the classifier gave it (a slot when the slots are split),
    /// None for every slot or for an unclear hit.
    pub class: Option<u8>,
    /// How sure the classifier was, 0..1 (1 before any classifying).
    pub confidence: f32,
    /// What the hit sounds like.
    pub features: Features,
}

impl Hit {
    /// The peak in dBFS.
    pub fn peak_db(&self) -> f32 {
        lin_db(self.peak)
    }
}

pub fn lin_db(x: f32) -> f32 {
    if x > 1e-6 {
        20.0 * x.log10()
    } else {
        features::FLOOR_DB
    }
}

pub fn db_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// The velocity of a peak (linear).
pub fn velocity_of(peak: f32) -> f32 {
    (1.0 + lin_db(peak) / VELOCITY_RANGE_DB).clamp(0.0, 1.0)
}

/// How fast the reference rises (ms): slower rises (two rings beating)
/// are followed, a strike's rise is not.
const ES_RISE_MS: f32 = 8.0;

/// The attack band's reference frequency (Hz): its level is kept there.
const ATTACK_HZ: f32 = 3000.0;
/// The attack band asks this much more rise (linear, 3 dB): it ripples more.
const ATTACK_RISE: f32 = 1.4125;
/// The attack band counts only when it is a real part of the sound: at
/// least this much of the level (linear, -26 dB), never the noise floor's
/// flicker under a ring.
const ATTACK_MIN: f32 = 0.05;

/// The rise over the ring that starts a hit (dB).
pub fn rise_db(sensitivity: f32) -> f32 {
    6.0 - 4.5 * sensitivity.clamp(0.0, 1.0)
}

/// Find every hit in `audio` (one or more channels, summed to mono) at
/// `sr`. `key` is the sidechain key track (same length and rate), used
/// with `s.key`. Hits come in time order, unclassified (`class` None,
/// `confidence` 1), each with its features. Sample exact: the result does
/// not depend on block sizes or the machine.
pub fn detect(audio: &[&[f32]], sr: f32, s: &DetectSettings, key: Option<&[&[f32]]>) -> Vec<Hit> {
    let len = audio.iter().map(|c| c.len()).min().unwrap_or(0);
    let mut d = Detector::new(sr, s, Wait::Full);
    let mut out = Vec::new();
    let mono = |chs: &[&[f32]], i: usize| -> f32 {
        if chs.is_empty() {
            return 0.0;
        }
        chs.iter()
            .map(|c| c.get(i).copied().unwrap_or(0.0))
            .sum::<f32>()
            / chs.len() as f32
    };
    let tail = d.wait_len() + d.history_guard();
    for i in 0..len + tail {
        let x = if i < len { mono(audio, i) } else { 0.0 };
        let k = match key {
            Some(kc) if i < len => Some(mono(kc, i)),
            Some(_) => Some(0.0),
            None => None,
        };
        if let Some(h) = d.push(x, k) {
            if h.pos < len as f64 {
                out.push(h);
            }
        }
    }
    out
}

/// How long the detector waits after a hit starts before it confirms it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    /// The peak window, the features and the flam guard: everything exact
    /// (offline, and live with enough look-ahead).
    Full,
    /// At most this many samples (live with a short look-ahead): the
    /// velocity comes from a shorter peak window; the features are
    /// completed later (`Detector::take_completed`).
    Max(usize),
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    /// Where the fast envelope crossed (samples).
    start: u64,
    /// Where the onset search begins.
    search_from: u64,
    /// The peak in the detector's band and where.
    peak: f32,
    peak_at: u64,
    /// The quietest short envelope since the peak (for the flam guard).
    dip: f32,
    due: u64,
}

/// A hit whose features are still being measured (live, short wait).
#[derive(Clone, Copy, Debug)]
struct Late {
    hit: Hit,
    done_at: u64,
}

const LATE_MAX: usize = 16;

/// The streaming detector: one sample in, at most one hit out.
pub struct Detector {
    sr: f32,
    s: DetectSettings,
    hp: Biquad,
    lp: Biquad,
    hp_on: bool,
    lp_on: bool,
    thr: f32,
    rise: f32,
    retrigger: u64,
    flam: u64,
    peak_len: u64,
    pre: u64,
    feat_len: usize,
    wait: u64,
    full: bool,
    hold_len: u32,
    // Envelopes.
    ef: f32,
    hold: u32,
    es: f32,
    es_up: f32,
    short: f32,
    short_k: f32,
    // The attack band: the first difference of the detector signal,
    // scaled to keep a 3 kHz part at its level, with its own envelopes.
    prev_y: f32,
    d_gain: f32,
    efd: f32,
    hold_d: u32,
    esd: f32,
    // History rings: unfiltered mono, filtered, key.
    raw: Vec<f32>,
    filt: Vec<f32>,
    key: Vec<f32>,
    mask: usize,
    n: u64,
    pending: Option<Pending>,
    guard_until: u64,
    late: [Option<Late>; LATE_MAX],
    completed: [Option<Hit>; LATE_MAX],
    scratch: Scratch,
}

impl Detector {
    /// A detector at `sr`. Allocates its history here, never in `push`.
    pub fn new(sr: f32, s: &DetectSettings, wait: Wait) -> Self {
        let sr = sr.max(8000.0);
        let hist = ((HISTORY_S * sr) as usize).next_power_of_two();
        let ms = |m: f32| (m.max(0.0) * 0.001 * sr).round() as u64;
        let mut d = Detector {
            sr,
            s: *s,
            hp: Biquad::default(),
            lp: Biquad::default(),
            hp_on: false,
            lp_on: false,
            thr: 0.0,
            rise: 1.0,
            retrigger: 0,
            flam: 0,
            peak_len: ms(PEAK_MS),
            pre: ms(PRE_MS),
            feat_len: features::window_len(sr),
            wait: 0,
            full: true,
            hold_len: ms(HOLD_MS) as u32,
            ef: 0.0,
            hold: 0,
            es: 0.0,
            es_up: niruaudio::dsp::time_coef(sr, ES_RISE_MS),
            short: 0.0,
            short_k: (-1.0 / (0.001 * sr)).exp(),
            prev_y: 0.0,
            d_gain: sr / (std::f32::consts::TAU * ATTACK_HZ),
            efd: 0.0,
            hold_d: 0,
            esd: 0.0,
            raw: vec![0.0; hist],
            filt: vec![0.0; hist],
            key: vec![0.0; hist],
            mask: hist - 1,
            n: 0,
            pending: None,
            guard_until: 0,
            late: [None; LATE_MAX],
            completed: [None; LATE_MAX],
            scratch: Scratch::new(),
        };
        d.set(s, wait);
        d
    }

    /// New settings, keeping the envelopes and the history (no allocation).
    pub fn set(&mut self, s: &DetectSettings, wait: Wait) {
        let sr = self.sr;
        let ms = |m: f32| (m.max(0.0) * 0.001 * sr).round() as u64;
        self.s = *s;
        self.hp_on = s.hp_hz > 10.0;
        self.lp_on = s.lp_hz > 10.0 && s.lp_hz < sr * 0.45;
        if self.hp_on {
            self.hp.design(Shape::HighPass, sr, s.hp_hz, 0.707, 0.0);
        }
        if self.lp_on {
            self.lp.design(Shape::LowPass, sr, s.lp_hz, 0.707, 0.0);
        }
        self.thr = db_lin(s.threshold_db.clamp(-100.0, 0.0));
        self.rise = db_lin(rise_db(s.sensitivity));
        self.retrigger = ms(s.retrigger_ms).max(1);
        self.flam = ms(s.flam_ms);
        let full = self.peak_len.max(self.flam);
        self.full = wait == Wait::Full;
        self.wait = match wait {
            Wait::Full => full,
            Wait::Max(m) => (m as u64).clamp(ms(1.0), full),
        };
    }

    /// The samples a hit waits from its start before it is confirmed
    /// (with `Wait::Full` the features add up to `history_guard` more).
    pub fn wait_len(&self) -> usize {
        self.wait as usize
    }

    /// Extra samples to feed after the end so every hit is confirmed and
    /// measured.
    pub fn history_guard(&self) -> usize {
        (self.feat_len as u64 + self.pre + self.peak_len) as usize
    }

    /// The samples fed so far (the position of the next sample).
    pub fn position(&self) -> u64 {
        self.n
    }

    /// The fast and the slow envelope and the threshold in force (linear),
    /// for drawing.
    pub fn envelopes(&self) -> (f32, f32, f32) {
        (self.ef, self.es, self.thr.max(self.es * self.rise))
    }

    /// The attack band's fast envelope and reference (linear).
    pub fn attack_envelopes(&self) -> (f32, f32) {
        (self.efd, self.esd)
    }

    pub fn reset(&mut self) {
        self.hp.reset();
        self.lp.reset();
        self.ef = 0.0;
        self.hold = 0;
        self.es = 0.0;
        self.short = 0.0;
        self.prev_y = 0.0;
        self.efd = 0.0;
        self.hold_d = 0;
        self.esd = 0.0;
        self.raw.iter_mut().for_each(|v| *v = 0.0);
        self.filt.iter_mut().for_each(|v| *v = 0.0);
        self.key.iter_mut().for_each(|v| *v = 0.0);
        self.n = 0;
        self.pending = None;
        self.guard_until = 0;
        self.late = [None; LATE_MAX];
        self.completed = [None; LATE_MAX];
    }

    /// Hits whose features were completed after they were confirmed (live,
    /// short wait), with full features: for the hit view and LEARN.
    pub fn take_completed(&mut self, mut f: impl FnMut(Hit)) {
        for c in self.completed.iter_mut() {
            if let Some(h) = c.take() {
                f(h);
            }
        }
    }

    #[inline]
    fn at(&self, buf: &[f32], i: u64) -> f32 {
        if i >= self.n || self.n - i > self.mask as u64 {
            0.0
        } else {
            buf[i as usize & self.mask]
        }
    }

    /// Feed one sample of the mono sum (and the key's mono sum). Returns a
    /// confirmed hit, whose `pos` is in samples since the first sample fed.
    pub fn push(&mut self, x: f32, key: Option<f32>) -> Option<Hit> {
        let x = if x.is_finite() { x } else { 0.0 };
        let mut y = x;
        if self.hp_on {
            y = self.hp.tick(y);
        }
        if self.lp_on {
            y = self.lp.tick(y);
        }
        let i = self.n as usize & self.mask;
        self.raw[i] = x;
        self.filt[i] = y;
        self.key[i] = key.filter(|k| k.is_finite()).unwrap_or(0.0);
        let a = y.abs();
        let es_prev = self.es;
        // The fast envelope: instant attack, held, then a quick fall.
        if a >= self.ef {
            self.ef = a;
            self.hold = self.hold_len;
        } else if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.ef *= 0.9995;
            if self.ef < a {
                self.ef = a;
            }
        }
        // The reference falls at once with the ring and rises slowly, so
        // it sits on the ring's own level: a new hit is a rise over it.
        if self.ef < self.es {
            self.es = self.ef;
        } else {
            self.es += (self.ef - self.es) * self.es_up;
        }
        self.short = a.max(self.short * self.short_k);
        // The attack band: a stick, a beater or a hand is a burst of highs
        // that the ring of the last hit (low, tonal) hardly has, so a soft
        // hit on a loud ring still rises clearly here.
        let ad = ((y - self.prev_y) * self.d_gain).abs();
        self.prev_y = y;
        let esd_prev = self.esd;
        if ad >= self.efd {
            self.efd = ad;
            self.hold_d = self.hold_len / 3;
        } else if self.hold_d > 0 {
            self.hold_d -= 1;
        } else {
            self.efd *= 0.999;
            if self.efd < ad {
                self.efd = ad;
            }
        }
        if self.efd < self.esd {
            self.esd = self.efd;
        } else {
            self.esd += (self.efd - self.esd) * self.es_up;
        }
        let n = self.n;
        self.n += 1;

        let mut out = None;
        match self.pending {
            None => {
                let rises = a > es_prev * self.rise
                    || (ad > esd_prev * self.rise * ATTACK_RISE && ad > self.ef * ATTACK_MIN);
                if n >= self.guard_until && a > self.thr && rises {
                    self.pending = Some(Pending {
                        start: n,
                        search_from: n.saturating_sub(self.pre),
                        peak: a,
                        peak_at: n,
                        dip: a,
                        due: n + self.wait,
                    });
                }
            }
            Some(mut p) => {
                if a > p.peak {
                    // A louder stroke after a clear dip inside the flam
                    // guard is the main stroke: the hit moves to it.
                    if self.flam > 0
                        && n < p.start + self.flam
                        && p.dip < p.peak * 0.5
                        && a > p.peak * 1.25
                    {
                        let from = n.saturating_sub(self.pre / 3);
                        p = Pending {
                            start: n,
                            search_from: from.max(p.peak_at + 1),
                            peak: a,
                            peak_at: n,
                            dip: a,
                            due: n + self.wait,
                        };
                    } else {
                        p.peak = a;
                        p.peak_at = n;
                        p.dip = a;
                    }
                } else if self.short < p.dip {
                    p.dip = self.short;
                }
                if n >= p.due {
                    self.pending = None;
                    if let Some(h) = self.confirm(&p) {
                        if !self.full {
                            out = Some(h);
                        }
                    }
                } else {
                    self.pending = Some(p);
                }
            }
        }
        // Hits whose features are complete now: with `Wait::Full` they are
        // given out here, else kept for `take_completed`.
        for li in 0..LATE_MAX {
            if let Some(l) = self.late[li] {
                if n + 1 >= l.done_at && !(self.full && out.is_some()) {
                    let mut h = l.hit;
                    h.features = self.measure(h.pos);
                    self.late[li] = None;
                    if self.full {
                        out = Some(h);
                    } else if let Some(c) = self.completed.iter_mut().find(|c| c.is_none()) {
                        *c = Some(h);
                    }
                }
            }
        }
        out
    }

    fn measure(&mut self, pos: f64) -> Features {
        let start = pos.max(0.0).floor() as u64;
        let avail = self.n.saturating_sub(start) as usize;
        let n = self.n;
        let back = (features::PRE_RING_MS * 0.001 * self.sr) as u64;
        let mut pre = 0.0f32;
        for i in start.saturating_sub(back)..start {
            pre = pre.max(self.at(&self.raw, i).abs());
        }
        let (raw, mask) = (&self.raw, self.mask);
        let get = |j: usize| -> f32 {
            let idx = start + j as u64;
            if idx >= n || n - idx > mask as u64 {
                0.0
            } else {
                raw[idx as usize & mask]
            }
        };
        features::extract_with(get, avail, pre, self.sr, &mut self.scratch)
    }

    fn confirm(&mut self, p: &Pending) -> Option<Hit> {
        let end = (p.start + self.peak_len).min(self.n);
        // The unfiltered peak and what rang before the hit.
        let mut raw_peak = 0.0f32;
        let mut raw_peak_at = p.search_from;
        for i in p.search_from..end.max(p.search_from + 1) {
            let v = self.at(&self.raw, i).abs();
            if v > raw_peak {
                raw_peak = v;
                raw_peak_at = i;
            }
        }
        let before = (0.005 * self.sr) as u64;
        let mut prior = 0.0f32;
        for i in p.search_from.saturating_sub(before)..p.search_from {
            prior = prior.max(self.at(&self.raw, i).abs());
        }
        if raw_peak <= 1e-9 {
            return None;
        }
        let mut pos = raw_peak_at as f64;
        if raw_peak >= prior * 1.5 {
            // The level rose clearly: the onset is where it first passes a
            // fraction of the peak (and the ring before), interpolated.
            let thr = (ONSET_FRACTION * raw_peak)
                .max(prior * 1.5)
                .min(raw_peak * 0.7);
            let mut prev = self.at(&self.raw, p.search_from.saturating_sub(1)).abs();
            for i in p.search_from..=raw_peak_at {
                let v = self.at(&self.raw, i).abs();
                if v >= thr {
                    let f = if v > prev && prev < thr {
                        ((thr - prev) / (v - prev)) as f64
                    } else {
                        1.0
                    };
                    pos = i as f64 - 1.0 + f;
                    break;
                }
                prev = v;
            }
        } else {
            // A soft stroke on a loud ring: the level hardly moves, so the
            // onset is where the attack band (the first difference) first
            // passes a fraction of its peak in the window.
            let d =
                |i: u64| (self.at(&self.raw, i) - self.at(&self.raw, i.saturating_sub(1))).abs();
            let mut dpeak = 0.0f32;
            let mut dbefore = 0.0f32;
            for i in p.search_from..end.max(p.search_from + 1) {
                dpeak = dpeak.max(d(i));
            }
            for i in p.search_from.saturating_sub(before)..p.search_from {
                dbefore = dbefore.max(d(i));
            }
            let thr = (ONSET_FRACTION * dpeak).max(dbefore * 1.5).min(dpeak * 0.7);
            let mut prev = d(p.search_from.saturating_sub(1));
            for i in p.search_from..end.max(p.search_from + 1) {
                let v = d(i);
                if v >= thr {
                    let f = if v > prev && prev < thr {
                        ((thr - prev) / (v - prev)) as f64
                    } else {
                        1.0
                    };
                    pos = i as f64 - 1.0 + f;
                    break;
                }
                prev = v;
            }
        }
        // The key's veto, in the attack band (the first difference): a
        // strike's click is what is new, while the rings of earlier hits
        // hardly show there. Around the onset only: bleed arrives within a
        // millisecond or two of the key's own hit.
        if let Some(ks) = self.s.key {
            let from = (pos.floor() as u64).saturating_sub((0.001 * self.sr) as u64);
            let to = (pos.ceil() as u64 + (0.002 * self.sr) as u64).min(self.n);
            let mut kd = 0.0f32;
            let mut md = 0.0f32;
            for i in from.max(1)..to.max(from + 1) {
                kd = kd.max((self.at(&self.key, i) - self.at(&self.key, i - 1)).abs());
                md = md.max((self.at(&self.raw, i) - self.at(&self.raw, i - 1)).abs());
            }
            if kd > 1e-7 && lin_db(kd) > lin_db(md.max(1e-9)) + ks.margin_db {
                // Not a retrigger guard: this track's own hit may follow
                // the bleed closely.
                self.guard_until = end;
                return None;
            }
        }
        self.guard_until = (pos.max(0.0) as u64).max(p.start) + self.retrigger;
        let done_at = pos.floor() as u64 + self.feat_len as u64 + 1;
        let mut hit = Hit {
            pos,
            peak: raw_peak,
            velocity: velocity_of(raw_peak),
            class: None,
            confidence: 1.0,
            features: Features::default(),
        };
        hit.features = self.measure(pos);
        if let Some(l) = self.late.iter_mut().find(|l| l.is_none()) {
            *l = Some(Late { hit, done_at });
        } else if self.full {
            // The queue is full (sixteen hits inside one window): the hit
            // is dropped rather than given out half measured.
            return None;
        }
        Some(hit)
    }
}

/// A sample's own onset (samples, sub-sample): the first point where it
/// reaches `ONSET_FRACTION` of its peak in the first 30 ms, the same rule
/// the detector uses on the track.
pub fn own_onset(x: &[f32], sr: f32) -> f64 {
    let n = ((0.03 * sr) as usize).min(x.len());
    let peak = x[..n].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak <= 1e-9 {
        return 0.0;
    }
    let thr = ONSET_FRACTION * peak;
    let mut prev = 0.0f32;
    for (i, v) in x[..n].iter().enumerate() {
        let v = v.abs();
        if v >= thr {
            let f = if v > prev && prev < thr {
                ((thr - prev) / (v - prev)) as f64
            } else {
                1.0
            };
            return i as f64 - 1.0 + f;
        }
        prev = v;
    }
    0.0
}
