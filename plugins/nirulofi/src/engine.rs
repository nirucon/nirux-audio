//! The chain: input -> sampler -> broken media -> medium (with its noise
//! bed) -> speaker -> mix with the dry input -> output -> safety limiter.
//!
//! Controls are smoothed and filters designed once per sub-block of 32
//! samples; Mix and Output ramp per sample. A change of medium or speaker
//! crossfades (30 ms) from the old one to the new one, which starts clean.
//!
//! Noise Mode Follow: a follower on the dry input (before anything else)
//! opens the noise bed while the input is above -60 dBFS, holds it 1 s
//! after the input goes quiet, then fades it out over 2 s like a record
//! or a tape running down, and fades it back in over 50 ms when the input
//! returns. The gain is worked out per sample and reaches the medium as a
//! straight line per sub-block. The walkie's squelch noise is left as it
//! is: it already gates itself on the signal it hears.
use crate::breaks::{BreakCtl, Breaks};
use crate::dsp::{soft_limit, toward, SUB};
use crate::medium::{MedCtl, Medium};
use crate::params::*;
use crate::sampler::Sampler;
use crate::speaker::{Speaker, SpkCtl};
use niruaudio::dsp::{db_to_gain, Ramp};
use niruaudio::plugin::Transport;
use niruaudio::shared::Shared;

/// Slots in `Shared::scope` for the display.
pub mod scope {
    /// Counts up with every new wave point.
    pub const POS: usize = 0;
    /// The mechanism's position 0..1 (record turn, film frame, reels).
    pub const PHASE: usize = 1;
    /// The current tuning shift in Hz (shortwave).
    pub const SHIFT: usize = 2;
    /// The signal strength 0..1 (radio fading).
    pub const FADE: usize = 3;
    /// The current glitch (0 none, 1 drop, 2 stutter, 3 stretch).
    pub const EVENT: usize = 4;
    /// The output level (RMS, linear).
    pub const LEVEL: usize = 5;
    /// The latest crackle 0..1.
    pub const SPARK: usize = 6;
    /// Codec: the fate of the last 24 packets as bits (1 = lost).
    pub const LOST: usize = 7;
    /// Walkie: transmitting.
    pub const TX: usize = 8;
    /// Codec: the band gains.
    pub const BANDS: usize = 9;
    /// The output's recent peaks, a ring.
    pub const WAVE: usize = 17;
    pub const WAVE_LEN: usize = 96;
    pub const LEN: usize = WAVE + WAVE_LEN;
}

pub struct Engine {
    sr: f32,
    sampler: Sampler,
    breaks: Breaks,
    media: [Medium; 2],
    med_on: usize,
    med_fade: f32,
    spk: [Speaker; 2],
    spk_on: usize,
    spk_fade: f32,
    fade_step: f32,
    // Smoothed controls.
    amount: f32,
    age: f32,
    drift: f32,
    band: f32,
    drive: f32,
    rattle: f32,
    size: f32,
    noise: f32,
    bits: f32,
    rate: f32,
    smooth_k: f32,
    mix: Ramp,
    out: Ramp,
    first: bool,
    tmp: [[f32; SUB]; 2],
    // The display.
    wave_every: usize,
    wave_count: usize,
    wave_peak: f32,
    wave_pos: usize,
    level_sq: f32,
    level: f32,
    wave_ring: [f32; scope::WAVE_LEN],
    spark: f32,
    /// Samples processed, a song position when the host gives none.
    free_samples: u64,
    // The noise follower (Noise Mode).
    follow_mode: bool,
    fol_hold: u32,
    fol_phase: f32,
    fol_hold_len: u32,
    fol_up: f32,
    fol_down: f32,
}

/// The follower's threshold on the dry input (-60 dBFS): quiet reverb
/// tails still count as signal.
pub const FOLLOW_THRESHOLD: f32 = 0.001;
/// How long the bed stays open after the input goes quiet.
pub const FOLLOW_HOLD_S: f32 = 1.0;
/// The fade out after the hold and the fade in when the input returns.
pub const FOLLOW_FADE_OUT_S: f32 = 2.0;
pub const FOLLOW_FADE_IN_S: f32 = 0.05;

/// The follower's gain from its linear phase: a smooth S curve with no
/// corner at either end.
#[inline]
fn follow_gain(p: f32) -> f32 {
    p * p * (3.0 - 2.0 * p)
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let mut mix = Ramp::new(1.0);
        mix.set_len((0.02 * sr) as u32);
        let mut out = Ramp::new(1.0);
        out.set_len((0.02 * sr) as u32);
        let mut e = Engine {
            sr,
            sampler: Sampler::new(sr),
            breaks: Breaks::new(sr),
            media: [Medium::new(sr, 1), Medium::new(sr, 2)],
            med_on: 0,
            med_fade: 0.0,
            spk: [Speaker::new(sr, 3), Speaker::new(sr, 4)],
            spk_on: 0,
            spk_fade: 0.0,
            fade_step: 1.0 / (0.03 * sr),
            amount: 1.0,
            age: 0.3,
            drift: 0.25,
            band: 0.0,
            drive: 0.3,
            rattle: 0.0,
            size: 0.0,
            noise: 1.0,
            bits: 24.0,
            rate: sr * 2.0,
            smooth_k: 1.0 - (-(SUB as f32) / (0.03 * sr)).exp(),
            mix,
            out,
            first: true,
            tmp: [[0.0; SUB]; 2],
            wave_every: ((sr / 90.0) as usize).max(1),
            wave_count: 0,
            wave_peak: 0.0,
            wave_pos: 0,
            level_sq: 0.0,
            level: 0.0,
            wave_ring: [0.0; scope::WAVE_LEN],
            spark: 0.0,
            free_samples: 0,
            follow_mode: PARAMS[NOISE_MODE].default as usize == NM_FOLLOW,
            fol_hold: 0,
            fol_phase: 0.0,
            fol_hold_len: (FOLLOW_HOLD_S * sr) as u32,
            fol_up: 1.0 / (FOLLOW_FADE_IN_S * sr),
            fol_down: 1.0 / (FOLLOW_FADE_OUT_S * sr),
        };
        e.reset();
        e
    }

    pub fn reset(&mut self) {
        self.sampler.reset();
        self.breaks.reset();
        for m in self.media.iter_mut() {
            m.reset();
        }
        for s in self.spk.iter_mut() {
            s.reset();
        }
        self.med_fade = 0.0;
        self.spk_fade = 0.0;
        self.first = true;
        self.free_samples = 0;
        self.fol_hold = 0;
        self.fol_phase = 0.0;
    }

    /// The medium that is playing (for tests and the display).
    pub fn medium(&self) -> &Medium {
        &self.media[self.med_on]
    }

    pub fn speaker(&self) -> &Speaker {
        &self.spk[self.spk_on]
    }

    pub fn breaks(&self) -> &Breaks {
        &self.breaks
    }

    /// The noise follower's gain now, 0..1 (1 in the Always mode).
    pub fn follow_gain(&self) -> f32 {
        follow_gain(self.fol_phase)
    }

    fn targets(&self, v: &[f32]) -> [f32; 10] {
        let a = v[AMOUNT] * 0.01;
        let bits = BIT_DEPTHS[(v[BITS] as usize).min(BIT_DEPTHS.len() - 1)];
        let rate = if v[RATE] >= RATE_OFF - 1.0 {
            self.sr * 2.0
        } else {
            v[RATE]
        };
        let noise = if v[NOISE] <= PARAMS[NOISE].min + 0.01 {
            0.0
        } else {
            db_to_gain(v[NOISE])
        };
        [
            a,
            v[AGE] * 0.01,
            v[DRIFT] * 0.01,
            v[BAND] * 0.01,
            v[DRIVE] * 0.01,
            v[RATTLE] * 0.01,
            v[SIZE] * 0.01,
            noise,
            24.0 - (24.0 - bits) * a,
            toward(self.sr * 2.0, rate, a),
        ]
    }

    fn smooth(&mut self, v: &[f32]) {
        let t = self.targets(v);
        let k = if self.first { 1.0 } else { self.smooth_k };
        let fields: [&mut f32; 10] = [
            &mut self.amount,
            &mut self.age,
            &mut self.drift,
            &mut self.band,
            &mut self.drive,
            &mut self.rattle,
            &mut self.size,
            &mut self.noise,
            &mut self.bits,
            &mut self.rate,
        ];
        for (f, t) in fields.into_iter().zip(t) {
            *f += (t - *f) * k;
            if (*f - t).abs() < 1e-5 * t.abs().max(1.0) {
                *f = t;
            }
        }
    }

    pub fn tail_seconds(&self) -> f32 {
        // The glitch history and the walkie's squelch tail; in the Follow
        // mode the noise bed's hold and fade out, with a little margin.
        if self.follow_mode {
            FOLLOW_HOLD_S + FOLLOW_FADE_OUT_S + 0.2
        } else {
            1.0
        }
    }

    /// Run the noise follower over the dry input of a sub-block.
    fn follow(&mut self, v: &[f32], dry: &[[f32; SUB]; 2], n: usize) {
        self.follow_mode = (v[NOISE_MODE] as usize).min(NOISE_MODES.len() - 1) == NM_FOLLOW;
        if !self.follow_mode {
            // Always: open, and a full hold for a switch to Follow.
            self.fol_hold = self.fol_hold_len;
            self.fol_phase = if self.first {
                1.0
            } else {
                (self.fol_phase + self.fol_up * n as f32).min(1.0)
            };
            return;
        }
        for i in 0..n {
            if dry[0][i].abs() > FOLLOW_THRESHOLD || dry[1][i].abs() > FOLLOW_THRESHOLD {
                self.fol_hold = self.fol_hold_len;
            } else {
                self.fol_hold = self.fol_hold.saturating_sub(1);
            }
            if self.fol_hold > 0 {
                self.fol_phase = (self.fol_phase + self.fol_up).min(1.0);
            } else {
                self.fol_phase = (self.fol_phase - self.fol_down).max(0.0);
            }
        }
    }

    pub fn process(
        &mut self,
        values: &[f32],
        transport: &Transport,
        block_offset: usize,
        l: &mut [f32],
        r: &mut [f32],
        shared: Option<&Shared>,
    ) {
        let n = l.len();
        let mut start = 0;
        let bps = transport.bpm() / 60.0 / self.sr as f64;
        let free = self.free_samples as f64 * bps;
        let mut beat = match (transport.playing, transport.beats) {
            (true, Some(b)) => Some(b + block_offset as f64 * bps),
            _ => Some(free),
        };
        while start < n {
            let end = (start + SUB).min(n);
            self.sub_block(values, beat, bps, &mut l[start..end], &mut r[start..end]);
            beat = beat.map(|b| b + (end - start) as f64 * bps);
            self.free_samples += (end - start) as u64;
            start = end;
        }
        if let Some(s) = shared {
            self.publish(s);
        }
    }

    fn sub_block(&mut self, v: &[f32], beat: Option<f64>, bps: f64, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        self.smooth(v);
        let mut dry = [[0.0f32; SUB]; 2];
        dry[0][..n].copy_from_slice(l);
        dry[1][..n].copy_from_slice(r);
        self.follow(v, &dry, n);
        let fg = follow_gain(self.fol_phase);

        // 1. Sampler.
        self.sampler.set(
            self.rate,
            self.bits,
            (v[AA] as usize).min(AA_NAMES.len() - 1),
        );
        self.sampler.process(l, r);

        // 2. Broken media.
        let chance = |p: f32| (p * 0.01).powf(1.5) * self.amount;
        let bc = BreakCtl {
            drop: chance(v[DROPOUT]),
            stutter: chance(v[STUTTER]),
            stretch: chance(v[STRETCH]),
            grid_beats: GRID_BEATS[(v[GRID] as usize).min(GRID_BEATS.len() - 1)],
            seed: v[SEED] as u32 + 1,
        };
        self.breaks.process(&bc, beat, bps, l, r);

        // 3. Medium.
        let mc = MedCtl {
            a: self.amount,
            age: self.age,
            drift: self.drift,
            band: self.band,
            noise: self.noise,
            follow: fg,
        };
        let want = (v[MEDIUM] as usize).min(MEDIA.len() - 1);
        if self.first && want != self.media[self.med_on].kind {
            // The first block starts in the chosen one, no fade.
            self.media[self.med_on].set_kind(want);
        }
        if self.med_fade == 0.0 && want != self.media[self.med_on].kind {
            let other = 1 - self.med_on;
            self.media[other].set_kind(want);
            self.med_fade = 1e-6;
        }
        if self.med_fade > 0.0 {
            let other = 1 - self.med_on;
            let [tl, tr] = &mut self.tmp;
            tl[..n].copy_from_slice(l);
            tr[..n].copy_from_slice(r);
            self.media[self.med_on].process(&mc, l, r);
            self.media[other].process(&mc, &mut tl[..n], &mut tr[..n]);
            for i in 0..n {
                self.med_fade = (self.med_fade + self.fade_step).min(1.0);
                let f = self.med_fade;
                l[i] += (tl[i] - l[i]) * f;
                r[i] += (tr[i] - r[i]) * f;
            }
            if self.med_fade >= 1.0 {
                self.med_on = other;
                self.med_fade = 0.0;
            }
        } else {
            self.media[self.med_on].process(&mc, l, r);
        }

        // 4. Speaker.
        let sc = SpkCtl {
            a: self.amount,
            drive: self.drive,
            rattle: self.rattle,
            size: self.size,
            // The walkie gates its own noise on its squelch: unchanged.
            noise: self.noise,
        };
        let want = (v[SPEAKER] as usize).min(SPEAKERS.len() - 1);
        if self.first && want != self.spk[self.spk_on].kind {
            // The first block starts in the chosen one, no fade.
            self.spk[self.spk_on].set_kind(want);
        }
        if self.spk_fade == 0.0 && want != self.spk[self.spk_on].kind {
            let other = 1 - self.spk_on;
            self.spk[other].set_kind(want);
            self.spk_fade = 1e-6;
        }
        if self.spk_fade > 0.0 {
            let other = 1 - self.spk_on;
            let [tl, tr] = &mut self.tmp;
            tl[..n].copy_from_slice(l);
            tr[..n].copy_from_slice(r);
            self.spk[self.spk_on].process(&sc, l, r);
            self.spk[other].process(&sc, &mut tl[..n], &mut tr[..n]);
            for i in 0..n {
                self.spk_fade = (self.spk_fade + self.fade_step).min(1.0);
                let f = self.spk_fade;
                l[i] += (tl[i] - l[i]) * f;
                r[i] += (tr[i] - r[i]) * f;
            }
            if self.spk_fade >= 1.0 {
                self.spk_on = other;
                self.spk_fade = 0.0;
            }
        } else {
            self.spk[self.spk_on].process(&sc, l, r);
        }

        // 5. Mix, output, safety.
        if self.first {
            // Start at the values, not on a ramp from the last ones.
            self.mix.reset(v[MIX] * 0.01);
            self.out.reset(db_to_gain(v[OUTPUT]));
        } else {
            self.mix.set(v[MIX] * 0.01);
            self.out.set(db_to_gain(v[OUTPUT]));
        }
        for i in 0..n {
            let m = self.mix.next();
            let g = self.out.next();
            let a = (dry[0][i] + (l[i] - dry[0][i]) * m) * g;
            let b = (dry[1][i] + (r[i] - dry[1][i]) * m) * g;
            l[i] = soft_limit(a, 0.95);
            r[i] = soft_limit(b, 0.95);
            // The display's wave and level.
            let pk = if a.abs() > b.abs() { a } else { b };
            if pk.abs() > self.wave_peak.abs() {
                self.wave_peak = pk;
            }
            self.level_sq += 0.5 * (a * a + b * b);
            self.wave_count += 1;
            if self.wave_count >= self.wave_every {
                self.wave_count = 0;
                self.wave_ring[self.wave_pos % scope::WAVE_LEN] = self.wave_peak;
                self.wave_pos += 1;
                self.wave_peak = 0.0;
                self.level = (self.level_sq / self.wave_every as f32).sqrt();
                self.level_sq = 0.0;
            }
        }
        self.spark = self.spark.max(self.media[self.med_on].take_spark());
        self.first = false;
    }

    fn publish(&mut self, s: &Shared) {
        let sc = &s.scope;
        if sc.len() < scope::LEN {
            return;
        }
        let m = &self.media[self.med_on];
        sc[scope::POS].set(self.wave_pos as f32);
        sc[scope::PHASE].set(m.phase);
        sc[scope::SHIFT].set(m.shift_hz);
        sc[scope::FADE].set(m.fade_now);
        sc[scope::EVENT].set(self.breaks.event.code());
        sc[scope::LEVEL].set(self.level);
        sc[scope::SPARK].set(self.spark);
        self.spark *= 0.5;
        sc[scope::LOST].set((m.lost_history & 0x00ff_ffff) as f32);
        sc[scope::TX].set(if self.spk[self.spk_on].tx { 1.0 } else { 0.0 });
        for (k, g) in m.band_gains.iter().enumerate() {
            sc[scope::BANDS + k].set(*g);
        }
        for k in 0..scope::WAVE_LEN {
            sc[scope::WAVE + k].set(self.wave_ring[k]);
        }
    }
}
