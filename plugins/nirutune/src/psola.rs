//! A pitch-synchronous overlap-add shifter (TD-PSOLA) for low latency.
//!
//! Analysis marks follow the input one period apart (refined by
//! correlation so every grain starts at the same point of the waveform);
//! each output grain is two periods of input around a mark, windowed and
//! laid down at the new period. The grains keep the shape of each glottal
//! pulse, so the formants stay where they are while the pitch moves; read
//! faster or slower inside the grain (`formant`) they move on purpose.
//!
//! A grain is built sample by sample, so it can start before the input
//! after its mark has arrived: the latency is a little over one longest
//! period instead of two. Output samples are divided by the sum of the
//! windows, which makes the shifter exactly transparent at ratio 1 (the
//! delayed input, sample for sample) whatever the marks do.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ctl {
    /// The input is pitched (marks follow `period`).
    pub voiced: bool,
    /// The detected period in samples.
    pub period: f32,
    /// Output pitch / input pitch for new grains.
    pub ratio: f32,
    /// Formant factor (1: keep; 2: an octave up).
    pub formant: f32,
    /// A target period to lock to (Hard style), 0 for none.
    pub lock: f32,
    /// How far toward the lock (0..1).
    pub lock_amount: f32,
}

impl Default for Ctl {
    fn default() -> Self {
        Ctl {
            voiced: false,
            period: 0.0,
            ratio: 1.0,
            formant: 1.0,
            lock: 0.0,
            lock_amount: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Mark {
    pos: i64,
    period: f32,
    voiced: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Grain {
    ts: f64,
    a: f64,
    hl: f32,
    hr: f32,
    phi: f32,
}

const MARKS: usize = 256;
const GRAINS: usize = 10;
const TABLE: usize = 1024;

pub struct Psola {
    stereo: bool,
    ring: [Vec<f32>; 2],
    mask: usize,
    t: i64,
    marks: Vec<Mark>,
    mseq: u64,
    grains: [Grain; GRAINS],
    ng: usize,
    next_create: f64,
    last: Option<(f64, u64)>,
    lat: usize,
    pmax: f32,
    unv: f32,
    table: Vec<f32>,
    pub ctl: Ctl,
    /// The block is mono (both channels equal): read one ring only.
    pub mono: bool,
    /// The ratio of the newest grain (for the meters).
    pub last_ratio: f32,
}

impl Psola {
    /// `latency` samples of delay for periods up to `pmax` samples.
    pub fn new(latency: usize, pmax: f32, sr: f32, stereo: bool) -> Self {
        let pmax = pmax.max(8.0);
        let need = latency + (3.0 * pmax) as usize + 256;
        let len = need.next_power_of_two();
        let table = (0..=TABLE)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / TABLE as f32).cos())
            .collect();
        let mut p = Psola {
            stereo,
            ring: [vec![0.0; len], vec![0.0; if stereo { len } else { 1 }]],
            mask: len - 1,
            t: -1,
            marks: vec![Mark::default(); MARKS],
            mseq: 0,
            grains: [Grain::default(); GRAINS],
            ng: 0,
            next_create: 0.0,
            last: None,
            lat: latency,
            pmax,
            unv: (0.005 * sr).min(pmax).max(4.0),
            table,
            ctl: Ctl::default(),
            mono: false,
            last_ratio: 1.0,
        };
        p.reset();
        p
    }

    pub fn latency(&self) -> usize {
        self.lat
    }

    pub fn reset(&mut self) {
        for r in self.ring.iter_mut() {
            r.fill(0.0);
        }
        self.t = -1;
        self.mseq = 0;
        self.ng = 0;
        self.next_create = 0.0;
        self.last = None;
        self.last_ratio = 1.0;
    }

    fn mark(&self, seq: u64) -> Mark {
        self.marks[(seq as usize) % MARKS]
    }

    fn push_mark(&mut self, m: Mark) {
        self.marks[(self.mseq as usize) % MARKS] = m;
        self.mseq += 1;
    }

    /// Whether mark `seq` is still held.
    fn held(&self, seq: u64) -> bool {
        seq < self.mseq && seq + (MARKS as u64) > self.mseq
    }

    #[inline]
    fn at(&self, ch: usize, i: i64) -> f32 {
        self.ring[ch][(i as usize) & self.mask]
    }

    /// The input `lat` samples ago (the dry signal, aligned with the output).
    #[inline]
    pub fn dry(&self, ch: usize) -> f32 {
        let i = self.t - self.lat as i64;
        if i < 0 {
            0.0
        } else {
            self.at(ch.min(self.stereo as usize), i)
        }
    }

    /// Catmull-Rom read at a fractional position.
    #[inline]
    fn read(&self, ch: usize, pos: f64) -> f32 {
        let i = pos.floor();
        let f = (pos - i) as f32;
        let i = i as i64;
        if f == 0.0 {
            return self.at(ch, i);
        }
        let y0 = self.at(ch, i - 1);
        let y1 = self.at(ch, i);
        let y2 = self.at(ch, i + 1);
        let y3 = self.at(ch, i + 2);
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * f + c2) * f + c1) * f + y1
    }

    #[inline]
    fn rise(&self, z: f32) -> f32 {
        let k = z.clamp(0.0, 1.0) * TABLE as f32;
        let i = k as usize;
        if i >= TABLE {
            return 1.0;
        }
        let f = k - i as f32;
        self.table[i] + f * (self.table[i + 1] - self.table[i])
    }

    /// Place analysis marks up to the newest sample.
    fn track(&mut self) {
        let t = self.t;
        if self.mseq == 0 {
            self.push_mark(Mark {
                pos: t,
                period: self.unv,
                voiced: false,
            });
            return;
        }
        let last = self.mark(self.mseq - 1);
        if (t - last.pos) as f32 > 3.0 * self.pmax {
            // Lost (a reset or a long gap): start again here.
            self.push_mark(Mark {
                pos: t,
                period: self.unv,
                voiced: false,
            });
            return;
        }
        let ctl = self.ctl;
        if ctl.voiced && ctl.period >= 2.0 {
            let p = ctl.period.min(self.pmax);
            let r = (p * 0.125).ceil() as i64 + 1;
            let center = (last.pos as f32 + p).round() as i64;
            if t < center + r {
                return;
            }
            let pos = if last.voiced {
                self.align(last.pos, center, r, p)
            } else {
                // The first pitched mark goes on the strongest peak.
                let lo = (center - (p * 0.5) as i64).max(last.pos + 1);
                let mut best = lo;
                for i in lo..=center + r {
                    if self.at(0, i).abs() > self.at(0, best).abs() {
                        best = i;
                    }
                }
                best
            };
            let pos = pos.max(last.pos + (p * 0.5) as i64).min(t);
            self.push_mark(Mark {
                pos,
                period: p,
                voiced: true,
            });
        } else if (t - last.pos) as f32 >= self.unv {
            self.push_mark(Mark {
                pos: last.pos + self.unv.round() as i64,
                period: self.unv,
                voiced: false,
            });
        }
    }

    /// The position near `center` (within `r`) whose last half period looks
    /// most like the one before mark `prev` (normalised correlation).
    fn align(&self, prev: i64, center: i64, r: i64, p: f32) -> i64 {
        let half = (p * 0.5) as i64;
        let step = ((p / 96.0) as i64).max(1);
        let mut best = center;
        let mut best_s = f32::MIN;
        for cand in center - r..=center + r {
            let (mut num, mut en) = (0.0f32, 1e-12f32);
            let mut j = 0;
            while j < half {
                let a = self.at(0, prev - j);
                let b = self.at(0, cand - j);
                num += a * b;
                en += b * b;
                j += step;
            }
            let s = num / en.sqrt();
            if s > best_s {
                best_s = s;
                best = cand;
            }
        }
        best
    }

    /// The held mark nearest `target`, searching from `seq`.
    fn nearest(&self, target: f64, mut seq: u64) -> u64 {
        let dist = |s: u64| (self.mark(s).pos as f64 - target).abs();
        while seq + 1 < self.mseq && dist(seq + 1) <= dist(seq) {
            seq += 1;
        }
        while seq > 0 && self.held(seq - 1) && dist(seq - 1) < dist(seq) {
            seq -= 1;
        }
        seq
    }

    fn create(&mut self) {
        let t = self.t as f64;
        let lat = self.lat as f64;
        let ctl = self.ctl;
        let (ts, seq, ratio) = match self.last {
            Some((lts, lseq)) if self.held(lseq) => {
                let prev = self.mark(lseq);
                let spacing = if lseq + 1 < self.mseq {
                    (self.mark(lseq + 1).pos - prev.pos) as f32
                } else {
                    prev.period
                }
                .clamp(1.0, 3.0 * self.pmax);
                let mut ratio = ctl.ratio.clamp(0.5, 2.0);
                if ctl.lock > 1.0 && prev.voiced && ctl.voiced {
                    ratio = (spacing / ctl.lock)
                        .powf(ctl.lock_amount.clamp(0.0, 1.0))
                        .clamp(0.5, 2.0);
                }
                let ts = lts + (spacing / ratio) as f64;
                (ts, self.nearest(ts - lat, lseq), ratio)
            }
            _ => {
                let seq = self.mseq - 1;
                (self.mark(seq).pos as f64 + lat, seq, 1.0)
            }
        };
        let m = self.mark(seq);
        // Without pitch (a breath, a consonant, silence) the grains go back
        // to exactly the latency behind the input, which undoes the small
        // time offset a shift leaves (inaudible in noise).
        let ts = if m.voiced {
            ts
        } else {
            (m.pos as f64 + lat).max(t + 1.0)
        };
        let p = m.period.max(2.0);
        let g = Grain {
            ts,
            a: m.pos as f64,
            hl: (p as f64).min(ts - t).max(1.0) as f32,
            hr: p,
            phi: ctl.formant.clamp(0.5, 2.0),
        };
        if self.ng == GRAINS {
            self.grains.copy_within(1.., 0);
            self.ng -= 1;
        }
        self.grains[self.ng] = g;
        self.ng += 1;
        self.last = Some((ts, seq));
        self.last_ratio = ratio;
        self.next_create = (ts + (p / ratio - p) as f64).max(t + 1.0);
    }

    /// One sample in (both channels when stereo), one out.
    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.t += 1;
        let i = (self.t as usize) & self.mask;
        self.ring[0][i] = l;
        if self.stereo {
            self.ring[1][i] = r;
        }
        self.track();
        let t = self.t as f64;
        while t >= self.next_create {
            self.create();
        }
        let (mut al, mut ar, mut ws) = (0.0f32, 0.0f32, 0.0f32);
        let newest = t - 2.0;
        let two = self.stereo && !self.mono;
        let mut k = 0;
        while k < self.ng {
            let g = self.grains[k];
            let u = t - g.ts;
            if u > g.hr as f64 {
                self.grains.copy_within(k + 1..self.ng, k);
                self.ng -= 1;
                continue;
            }
            k += 1;
            let w = if u < 0.0 {
                self.rise(1.0 + u as f32 / g.hl)
            } else {
                self.rise(1.0 - u as f32 / g.hr)
            };
            if w <= 0.0 {
                continue;
            }
            let pos = (g.a + u * g.phi as f64).min(newest);
            al += w * self.read(0, pos);
            if two {
                ar += w * self.read(1, pos);
            }
            ws += w;
        }
        let norm = 1.0 / ws.max(0.2);
        if two {
            (al * norm, ar * norm)
        } else {
            (al * norm, al * norm)
        }
    }
}
