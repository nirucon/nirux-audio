//! The real-time engine the plugin and the app's playback share: the
//! chain, the meters, the listening preview, the level matched compare
//! and (in the plugin) the automatic level learning.
//!
//! Nothing here allocates after `new`, locks or touches files.
use crate::ui::{scope, LEARN_DONE, LEARN_IDLE, LEARN_INPUT, LEARN_LEVEL};
use niruaudio::dsp::db_to_gain;
use niruaudio::shared::Shared;
use nirumasterlab_core::analysis::Live;
use nirumasterlab_core::chain::{Chain, PreviewSettings, Profile, Settings, TrackTone};
use nirumasterlab_core::filters::{coef, Fade, Smooth};
use nirumasterlab_core::solo::BandSolo;
use nirumasterlab_core::livetap::{self, TapWriter};
use nirumasterlab_core::loudness::Meter;
use nirumasterlab_core::params::*;

/// Seconds of music each learning step listens to.
const LEARN_SECS: f32 = 8.0;
/// Below this short-term loudness the learning does not count time.
const LEARN_GATE: f32 = -45.0;
const BLOCK: usize = 1024;

fn get_slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

/// Data words the plugin saves with the project (`Plugin::data_len`).
pub const DATA_FLAGS: usize = 0;
pub const DATA_AUTO_IN: usize = 1;
pub const DATA_AUTO_DRIVE: usize = 2;
pub const DATA_TARGET: usize = 3;
pub const DATA_LEN: usize = 4;

/// What the app's listening keys ask for, over the Compare setting:
/// nothing, the original (the mix, level matched, as Bypass), or the
/// delta (the master minus the level matched mix: what the master did).
pub const LISTEN_NORMAL: u8 = 0;
pub const LISTEN_ORIGINAL: u8 = 1;
pub const LISTEN_DELTA: u8 = 2;

pub struct Engine {
    sr: f32,
    pub chain: Chain,
    in_meter: Meter,
    learn_meter: Meter,
    live: Live,
    /// Dry input delayed by the latency (compare).
    ring: [Vec<f32>; 2],
    ring_pos: usize,
    proc_w: Fade,
    dry_w: Fade,
    match_g: Smooth,
    /// The dry side's level match (Bypass).
    dry_g: Smooth,
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    steps: u32,
    hist_pos: usize,
    frame: f32,
    // Auto level.
    pub auto_in: f32,
    pub auto_drive: f32,
    learned_target: f32,
    pub learning: bool,
    learn_state: f32,
    learn_secs: f32,
    learn_pass: u32,
    stream_gain: f32,
    /// The measured loudness of what plays, for the streaming preview:
    /// (integrated LUFS, true peak dBTP) of the track or the album (the
    /// app's offline measurements). None: the live meter (the plugin).
    stream_level: Option<(f32, f32)>,
    /// Keep the meters to itself (the app's second track slot during a
    /// crossfade: only one engine writes the shared meters).
    pub quiet: bool,
    /// The integrated loudness of the mix and the master (the app's
    /// offline measurements) for a constant level match; None: the
    /// short-term meters decide (the plugin).
    levels: Option<(f32, f32)>,
    /// `LISTEN_NORMAL`, `LISTEN_ORIGINAL` or `LISTEN_DELTA` (the app).
    pub listen: u8,
    /// Band solo (listening only, after the meters).
    solo: BandSolo,
    /// The live analysis (only while one is on screen).
    tap: TapWriter,
}

impl Engine {
    pub fn new(sr: f32) -> Self {
        let chain = Chain::new(sr);
        let lat = chain.latency();
        let mut in_meter = Meter::new(sr, 2);
        in_meter.set_true_peak(false);
        let mut learn_meter = Meter::new(sr, 2);
        learn_meter.set_true_peak(false);
        Engine {
            sr,
            chain,
            in_meter,
            learn_meter,
            live: Live::new(sr),
            ring: [vec![0.0; lat.max(1)], vec![0.0; lat.max(1)]],
            ring_pos: 0,
            proc_w: Fade::new(1.0, sr, 30.0),
            dry_w: Fade::new(0.0, sr, 30.0),
            match_g: Smooth::new(1.0, coef(sr, 300.0)),
            dry_g: Smooth::new(1.0, coef(sr, 300.0)),
            dry_l: vec![0.0; BLOCK],
            dry_r: vec![0.0; BLOCK],
            steps: 0,
            hist_pos: 0,
            frame: 0.0,
            auto_in: 0.0,
            auto_drive: 0.0,
            learned_target: -14.0,
            learning: false,
            learn_state: LEARN_IDLE,
            learn_secs: 0.0,
            learn_pass: 0,
            stream_gain: 0.0,
            stream_level: None,
            quiet: false,
            levels: None,
            listen: LISTEN_NORMAL,
            solo: BandSolo::new(sr),
            tap: TapWriter::new(),
        }
    }

    pub fn latency(&self) -> usize {
        self.chain.latency()
    }

    pub fn reset(&mut self) {
        self.chain.reset();
        self.solo.reset();
        for r in self.ring.iter_mut() {
            r.fill(0.0);
        }
    }

    pub fn reset_meters(&mut self) {
        self.in_meter.reset();
        self.live.reset();
    }

    /// Use automatic levels found elsewhere (the app's offline analysis).
    pub fn set_auto(&mut self, auto_in: f32, auto_drive: f32, target: f32) {
        self.auto_in = auto_in;
        self.auto_drive = auto_drive;
        self.learned_target = target;
        self.learn_state = LEARN_DONE;
    }

    /// The streaming preview follows this measured loudness (integrated
    /// LUFS, true peak dBTP) instead of the live meter; None goes back
    /// to the live meter.
    pub fn set_stream_level(&mut self, level: Option<(f32, f32)>) {
        self.stream_level = level;
    }

    /// The measured loudness of the mix and its master (LUFS): before and
    /// after, the original and the delta match with a constant gain from
    /// these instead of following the short-term meters (which pump).
    /// Unknown values (below -70) fall back to the meters.
    pub fn set_levels(&mut self, mix: f32, master: f32) {
        self.levels = nirumasterlab_core::audition::compare_gains(mix, master)
            .is_some()
            .then_some((mix, master));
    }

    /// Restore learned levels (the plugin's saved data words).
    pub fn restore(&mut self, shared: &Shared) {
        if shared.data_get(DATA_FLAGS) & 1 == 1 {
            self.auto_in = f32::from_bits(shared.data_get(DATA_AUTO_IN));
            self.auto_drive = f32::from_bits(shared.data_get(DATA_AUTO_DRIVE));
            self.learned_target = f32::from_bits(shared.data_get(DATA_TARGET));
            self.learn_state = LEARN_DONE;
        }
    }

    /// Learn the levels again (the LEARN AGAIN button).
    pub fn start_learning(&mut self) {
        self.learning = true;
        self.learn_state = LEARN_INPUT;
        self.learn_secs = 0.0;
        self.learn_pass = 0;
        self.in_meter.reset();
    }

    /// The drive Auto uses now: the learned drive moved by the target's
    /// change since (close enough below heavy limiting; learn again for
    /// big jumps).
    pub fn drive_now(&self, target: f32) -> f32 {
        self.auto_drive + (target - self.learned_target)
    }

    fn settings(&self, values: &[f32], tone: &TrackTone) -> Settings {
        let profile = match values[PREVIEW].round() as usize {
            PREVIEW_VINYL => Profile::Vinyl,
            PREVIEW_TAPE => Profile::Tape,
            _ => Profile::Master,
        };
        Settings::new(
            values,
            profile,
            tone,
            self.auto_in,
            self.drive_now(values[LOUDNESS]),
        )
    }

    /// Process a block in place. `playing`: the transport runs (learning
    /// and the history only advance then). `learn`: the plugin's learning
    /// is allowed.
    pub fn process(
        &mut self,
        values: &[f32],
        tone: &TrackTone,
        l: &mut [f32],
        r: &mut [f32],
        shared: &Shared,
        playing: bool,
        learn: bool,
    ) {
        let get = |i: usize| shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0);
        if get(scope::REQ_RESET) > 0.5 {
            if let Some(a) = shared.scope.get(scope::REQ_RESET) {
                a.set(0.0);
            }
            self.reset_meters();
        }
        if get(scope::REQ_LEARN) > 0.5 {
            if let Some(a) = shared.scope.get(scope::REQ_LEARN) {
                a.set(0.0);
            }
            if learn {
                self.start_learning();
            }
        }
        let auto = values[LEVEL_MODE] < 0.5;
        if learn && auto && playing && self.learn_state == LEARN_IDLE {
            self.start_learning();
        }
        for (cl, cr) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
            self.block(values, tone, cl, cr, shared, playing, learn && auto);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn block(
        &mut self,
        values: &[f32],
        tone: &TrackTone,
        l: &mut [f32],
        r: &mut [f32],
        shared: &Shared,
        playing: bool,
        learn: bool,
    ) {
        let n = l.len();
        // The dry signal, delayed by the latency.
        let len = self.ring[0].len();
        for i in 0..n {
            let p = self.ring_pos;
            self.dry_l[i] = self.ring[0][p];
            self.dry_r[i] = self.ring[1][p];
            self.ring[0][p] = l[i];
            self.ring[1][p] = r[i];
            self.ring_pos = (p + 1) % len;
        }
        self.in_meter.process(l, r);
        let s = self.settings(values, tone);
        let solo = get_slot(shared, scope::SOLO).max(0.0) as u32;
        self.chain.solo = solo;
        self.chain.process(&s, l, r);
        if self.learning && self.learn_state == LEARN_LEVEL {
            self.learn_meter.process(l, r);
        }
        let step = self.live.process(l, r);
        // Preview.
        let preview = values[PREVIEW].round() as usize;
        if preview == PREVIEW_STREAM {
            let platform =
                nirumasterlab_core::deliver::streaming(values[PLATFORM].round() as usize);
            match self.stream_level {
                // Measured offline: one steady gain from the first block.
                Some((integ, tp)) if integ > -70.0 => {
                    self.stream_gain = platform.preview_gain(integ, tp);
                }
                // The live meter (the plugin): it settles as it plays.
                _ => {
                    let integ = self.live.integrated();
                    if integ > -70.0 {
                        self.stream_gain = platform.preview_gain(integ, self.live.true_peak());
                    }
                }
            }
        } else {
            self.stream_gain = 0.0;
        }
        let shaped = matches!(values[DITHER].round() as usize, 0 | 3);
        self.chain.process_preview(
            &PreviewSettings {
                mode: preview,
                stream_gain_db: self.stream_gain,
                shaped,
                curve: values
                    .get(DITHER_SHAPE)
                    .map(|v| v.round() as usize)
                    .unwrap_or(0),
            },
            l,
            r,
        );
        // Compare at equal loudness: Matched (after) and Bypass (before)
        // both play at the quieter of the two, so louder never wins: the
        // louder one is turned down, nothing is turned up (nothing clips).
        // Both crossfade. The app knows both loudnesses (measured): a
        // constant gain; the plugin follows the short-term meters. The
        // app's listening keys play the original (as Bypass) or the delta
        // (3: the master minus the mix brought to the master's level).
        let compare = match self.listen {
            LISTEN_ORIGINAL => 2,
            LISTEN_DELTA => 3,
            _ => values[COMPARE].round() as usize,
        };
        let (pw, dw) = match compare {
            2 => (0.0, 1.0),
            3 => (1.0, -1.0),
            _ => (1.0, 0.0),
        };
        let (mg, dg) = {
            // The master as heard: a streaming preview turns it down.
            let fixed = self
                .levels
                .map(|(mix, master)| (mix, master + self.stream_gain));
            let a = self.in_meter.short_term();
            let b = self.live.short_term();
            let ok = a > -60.0 && b > -60.0;
            let up = |db: f32| db_to_gain(db.clamp(-24.0, 24.0));
            match (compare, fixed) {
                (1 | 2, Some((mix, master))) => {
                    let (gm, gd) = nirumasterlab_core::audition::compare_gains(mix, master)
                        .unwrap_or_default();
                    if compare == 1 {
                        (db_to_gain(gm), 1.0)
                    } else {
                        (1.0, db_to_gain(gd))
                    }
                }
                (3, Some((mix, master))) => (1.0, up(master - mix)),
                (1, None) if ok => (db_to_gain((a - b).clamp(-24.0, 0.0)), 1.0),
                (2, None) if ok => (1.0, db_to_gain((b - a).clamp(-24.0, 0.0))),
                (3, None) if ok => (1.0, up(b - a)),
                (1, _) => (self.match_g.v, 1.0),
                (2 | 3, _) => (1.0, self.dry_g.v),
                _ => (1.0, 1.0),
            }
        };
        if self.proc_w.v != pw || self.dry_w.v != dw || compare != 0 {
            for i in 0..n {
                let a = self.proc_w.next(pw) * self.match_g.next(mg);
                let b = self.dry_w.next(dw) * self.dry_g.next(dg);
                l[i] = l[i] * a + self.dry_l[i] * b;
                r[i] = r[i] * a + self.dry_r[i] * b;
            }
        }
        // The live analysis sees what plays (before a band solo).
        if !self.quiet {
            let end = (scope::TAP + livetap::SLOTS).min(shared.scope.len());
            let tap = shared.scope.get(scope::TAP..end).unwrap_or(&[]);
            self.tap.write(tap, l, r, self.sr);
        }
        // Band solo: heard, never measured.
        self.solo.process(solo, &s, l, r);
        if step && !self.quiet {
            self.meters_step(shared, playing, learn, values);
        }
    }

    fn meters_step(&mut self, shared: &Shared, playing: bool, learn: bool, values: &[f32]) {
        let set = |i: usize, v: f32| {
            if let Some(a) = shared.scope.get(i) {
                a.set(v);
            }
        };
        self.frame += 1.0;
        set(scope::FRAME, self.frame);
        set(scope::MOMENTARY, self.live.momentary());
        set(scope::SHORT, self.live.short_term());
        set(scope::INTEGRATED, self.live.integrated());
        set(scope::LRA, self.live.lra());
        set(scope::TP, self.live.true_peak());
        set(scope::CORR, self.live.correlation());
        set(scope::LOW_CORR, self.live.low_correlation());
        for (k, b) in self.live.bands().iter().enumerate() {
            set(scope::BANDS + k, *b);
        }
        for (k, g) in self.chain.take_reduction().iter().enumerate() {
            set(scope::GR + k, *g);
        }
        set(scope::IN_SHORT, self.in_meter.short_term());
        set(scope::AUTO_IN, self.auto_in);
        set(scope::AUTO_DRIVE, self.drive_now(values[LOUDNESS]));
        set(scope::STREAM_GAIN, self.stream_gain);
        set(scope::LATENCY, self.latency() as f32);
        set(scope::RATE, self.sr);
        if playing {
            self.steps += 1;
            if self.steps % 5 == 0 {
                set(scope::HIST + self.hist_pos, self.live.short_term());
                self.hist_pos = (self.hist_pos + 1) % scope::HIST_LEN;
                set(scope::HIST_POS, self.hist_pos as f32);
            }
        }
        if learn && self.learning && playing {
            self.learn_step(shared, values);
        }
        set(scope::LEARN, self.learn_state);
        set(scope::LEARN_SECS, self.learn_secs);
    }

    /// One 100 ms step of learning.
    fn learn_step(&mut self, shared: &Shared, values: &[f32]) {
        let target = values[LOUDNESS];
        if self.learn_state == LEARN_INPUT {
            if self.in_meter.short_term() > LEARN_GATE {
                self.learn_secs += 0.1;
            }
            if self.learn_secs >= LEARN_SECS {
                let i = self.in_meter.integrated();
                if i > -70.0 {
                    self.auto_in = (NOMINAL_LUFS - i).clamp(-24.0, 30.0);
                }
                self.learn_state = LEARN_LEVEL;
                self.learn_secs = 0.0;
                self.learn_meter.reset();
            }
        } else if self.learn_state == LEARN_LEVEL {
            if self.learn_meter.short_term() > LEARN_GATE {
                self.learn_secs += 0.1;
            }
            if self.learn_secs >= LEARN_SECS * 0.75 {
                let got = self.learn_meter.integrated();
                let now = self.drive_now(target);
                if got > -70.0 {
                    // The limiter takes back part of a step: lean in on the
                    // first pass, then settle.
                    let k = if self.learn_pass == 0 { 1.3 } else { 1.0 };
                    self.auto_drive = (now + (target - got) * k).clamp(-24.0, 30.0);
                    self.learned_target = target;
                }
                self.learn_pass += 1;
                self.learn_secs = 0.0;
                self.learn_meter.reset();
                if self.learn_pass >= 3 || (target - got).abs() < 0.3 {
                    self.learn_state = LEARN_DONE;
                    self.learning = false;
                    shared.data_set(DATA_AUTO_IN, self.auto_in.to_bits());
                    shared.data_set(DATA_AUTO_DRIVE, self.auto_drive.to_bits());
                    shared.data_set(DATA_TARGET, self.learned_target.to_bits());
                    shared.data_set(DATA_FLAGS, 1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nirumasterlab_core::params::{defaults, PARAMS};

    fn run(listen: u8, values: &[f32], levels: Option<(f32, f32)>) -> (Vec<f32>, Vec<f32>) {
        let shared = Shared::with_extras(&PARAMS, 0, crate::ui::scope::LEN);
        let mut e = Engine::new(48000.0);
        if let Some((a, b)) = levels {
            e.set_levels(a, b);
        }
        e.listen = listen;
        let (l0, r0) = nirumasterlab_core::presets::test_mix(48000.0, 3.0);
        let (mut l, mut r) = (
            l0.iter().map(|x| x * 0.15).collect::<Vec<_>>(),
            r0.iter().map(|x| x * 0.15).collect::<Vec<_>>(),
        );
        let input = l.clone();
        for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            e.process(values, &TrackTone::default(), a, b, &shared, true, false);
        }
        (input, l)
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }

    /// At neutral settings the master is the mix delayed: the delta
    /// (master minus the level matched mix) is silence, the original is
    /// the mix in time, and the master itself is not silence.
    #[test]
    fn delta_cancels_to_silence_at_neutral_settings() {
        let mut v = defaults();
        v[LEVEL_MODE] = 1.0;
        v[DC_BLOCK] = 0.0;
        let tail = 48000..144000;
        let (input, out) = run(LISTEN_DELTA, &v, Some((-20.0, -20.0)));
        let r = rms(&out[tail.clone()]) / rms(&input[tail.clone()]);
        assert!(r < 1e-3, "the delta leaves {:.1} dB", 20.0 * r.log10());
        let (_, master) = run(LISTEN_NORMAL, &v, Some((-20.0, -20.0)));
        assert!(rms(&master[tail.clone()]) > 0.01);
        let lat = Engine::new(48000.0).latency();
        let (input, orig) = run(LISTEN_ORIGINAL, &v, Some((-20.0, -20.0)));
        let d: Vec<f32> = tail.clone().map(|i| orig[i] - input[i - lat]).collect();
        assert!(rms(&d) < 1e-5, "the original is the mix in time");
        // The delta of a louder master: the mix is brought up to it, so a
        // plain gain change leaves next to nothing (the limiter's knee a
        // trace), where an unmatched delta would leave half the music.
        v[INPUT] = 6.0;
        let (input, out) = run(LISTEN_DELTA, &v, Some((-20.0, -14.0)));
        let r = rms(&out[tail.clone()]) / rms(&input[tail.clone()]);
        assert!(r < 0.02, "a gain change leaves {:.1} dB", 20.0 * r.log10());
        let (input, out) = run(LISTEN_DELTA, &v, Some((-20.0, -20.0)));
        let r = rms(&out[tail.clone()]) / rms(&input[tail]);
        assert!(r > 0.5, "unmatched: {:.1} dB", 20.0 * r.log10());
    }

    /// Before/after with measured loudness: a constant gain (the louder
    /// side down by the difference), not the meters.
    #[test]
    fn before_after_uses_the_measured_loudness() {
        let mut v = defaults();
        v[LEVEL_MODE] = 1.0;
        v[DC_BLOCK] = 0.0;
        v[INPUT] = 6.0;
        v[COMPARE] = 1.0;
        let tail = 48000..144000;
        // Measured: the master 6 LU louder: "after" plays 6 dB down, which
        // is the mix's level again.
        let (input, out) = run(LISTEN_NORMAL, &v, Some((-20.0, -14.0)));
        let g = rms(&out[tail.clone()]) / rms(&input[tail.clone()]);
        assert!((20.0 * g.log10()).abs() < 0.1, "{:.2} dB", 20.0 * g.log10());
        // Told the master is only 2 LU louder: 2 dB down, whatever the
        // meters say (constant).
        let (input, out) = run(LISTEN_NORMAL, &v, Some((-20.0, -18.0)));
        let g = rms(&out[tail.clone()]) / rms(&input[tail]);
        assert!(
            (20.0 * g.log10() - 4.0).abs() < 0.1,
            "{:.2} dB",
            20.0 * g.log10()
        );
    }
}
