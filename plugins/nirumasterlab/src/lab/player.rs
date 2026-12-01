//! Playback: the audio output pulls blocks from the player, which plays
//! the loaded track through the same real-time engine as the plugin (so
//! every macro is heard at once), or a reference track level matched to
//! the master. Seeking, play and stop, A/B and the reference crossfade.
//!
//! The audio thread only reads atomics and swaps clips through a
//! `try_lock` mailbox; clips it lets go of are handed back for the
//! worker to drop.
use crate::engine::Engine;
use niruaudio::shared::{AtomicF32, Shared};
use nirumasterlab_core::chain::TrackTone;
use nirumasterlab_core::filters::Fade;
use nirumasterlab_core::params::{COUNT, LOUDNESS};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Audio at the output's rate.
pub struct Clip {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

#[derive(Default)]
pub struct Control {
    pub playing: AtomicBool,
    /// Play the reference instead of the master.
    pub reference: AtomicBool,
    /// Frames played of the track (and of the reference).
    pub pos: AtomicU64,
    pub ref_pos: AtomicU64,
    /// A seek request (u64::MAX: none).
    pub seek: AtomicU64,
    pub track: Mutex<Option<Arc<Clip>>>,
    pub refclip: Mutex<Option<Arc<Clip>>>,
    /// Clips the audio thread let go of (dropped by the worker).
    pub trash: Mutex<Vec<Arc<Clip>>>,
    /// New clips arrived (checked with try_lock on the audio thread).
    pub new_track: AtomicBool,
    pub new_ref: AtomicBool,
    /// The automatic levels of the loaded track and its target.
    pub auto_in: AtomicF32,
    pub auto_drive: AtomicF32,
    pub auto_target: AtomicF32,
    pub auto_gen: AtomicU64,
    /// The track chain of the loaded track.
    pub tone: [AtomicF32; 4],
    /// Gain for the reference (dB), to match the master's loudness.
    pub ref_gain: AtomicF32,
    pub frames: AtomicU64,
    pub ref_frames: AtomicU64,
}

impl Control {
    pub fn new() -> Self {
        let c = Control {
            trash: Mutex::new(Vec::with_capacity(16)),
            ..Default::default()
        };
        c.seek.store(u64::MAX, Ordering::Relaxed);
        c.auto_target.set(-14.0);
        c
    }

    /// Hand a new clip to the audio thread (worker side).
    pub fn set_track(&self, clip: Option<Arc<Clip>>) {
        let frames = clip.as_ref().map(|c| c.l.len() as u64).unwrap_or(0);
        if let Ok(mut m) = self.track.lock() {
            *m = clip;
        }
        self.frames.store(frames, Ordering::Relaxed);
        self.new_track.store(true, Ordering::Release);
    }

    pub fn set_reference(&self, clip: Option<Arc<Clip>>) {
        let frames = clip.as_ref().map(|c| c.l.len() as u64).unwrap_or(0);
        if let Ok(mut m) = self.refclip.lock() {
            *m = clip;
        }
        self.ref_frames.store(frames, Ordering::Relaxed);
        self.new_ref.store(true, Ordering::Release);
    }
}

pub struct Player {
    engine: Engine,
    shared: Arc<Shared>,
    ctl: Arc<Control>,
    track: Option<Arc<Clip>>,
    refclip: Option<Arc<Clip>>,
    values: Vec<f32>,
    auto_gen: u64,
    pos: usize,
    ref_pos: usize,
    /// Crossfades: master/reference, and playing/stopped.
    mix: Fade,
    run: Fade,
    bl: Vec<f32>,
    br: Vec<f32>,
    xl: Vec<f32>,
    xr: Vec<f32>,
    idle: bool,
    held: [Option<Arc<Clip>>; 2],
}

const MAX: usize = nirumasterlab_core::output::MAX_BLOCK;

impl Player {
    pub fn new(sr: f32, shared: Arc<Shared>, ctl: Arc<Control>) -> Self {
        Player {
            engine: Engine::new(sr),
            shared,
            ctl,
            track: None,
            refclip: None,
            values: vec![0.0; COUNT],
            auto_gen: u64::MAX,
            pos: 0,
            ref_pos: 0,
            mix: Fade::new(0.0, sr, 25.0),
            run: Fade::new(0.0, sr, 15.0),
            bl: vec![0.0; MAX],
            br: vec![0.0; MAX],
            xl: vec![0.0; MAX],
            xr: vec![0.0; MAX],
            idle: true,
            held: [None, None],
        }
    }

    pub fn latency(&self) -> usize {
        self.engine.latency()
    }

    /// Hand a clip back to the worker; when the trash is busy, hold it
    /// until a later block (never free it on the audio thread).
    fn discard(&mut self, old: Arc<Clip>) {
        let item = match self.ctl.trash.try_lock() {
            Ok(mut t) if t.len() < t.capacity() => {
                t.push(old);
                None
            }
            _ => Some(old),
        };
        if let Some(c) = item {
            if self.held[0].is_none() {
                self.held[0] = Some(c);
            } else if self.held[1].is_none() {
                self.held[1] = Some(c);
            } else {
                // Both slots full (the worker is stuck): keep the newest.
                self.held[1] = Some(c);
            }
        }
    }

    fn take_clips(&mut self) {
        for k in 0..2 {
            if let Some(c) = self.held[k].take() {
                self.discard(c);
                if self.held[k].is_some() {
                    break;
                }
            }
        }
        if self.ctl.new_track.load(Ordering::Acquire) {
            let got = match self.ctl.track.try_lock() {
                Ok(mut m) => Some(m.take()),
                Err(_) => None,
            };
            if let Some(new) = got {
                self.ctl.new_track.store(false, Ordering::Release);
                if let Some(old) = std::mem::replace(&mut self.track, new) {
                    self.discard(old);
                }
                self.pos = 0;
                self.engine.reset_meters();
            }
        }
        if self.ctl.new_ref.load(Ordering::Acquire) {
            let got = match self.ctl.refclip.try_lock() {
                Ok(mut m) => Some(m.take()),
                Err(_) => None,
            };
            if let Some(new) = got {
                self.ctl.new_ref.store(false, Ordering::Release);
                if let Some(old) = std::mem::replace(&mut self.refclip, new) {
                    self.discard(old);
                }
                self.ref_pos = 0;
            }
        }
    }
}

impl nirumasterlab_core::output::Source for Player {
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.take_clips();
        let seek = self.ctl.seek.swap(u64::MAX, Ordering::AcqRel);
        if seek != u64::MAX {
            self.pos = seek as usize;
            self.ref_pos = seek as usize;
            self.engine.reset();
        }
        let playing = self.ctl.playing.load(Ordering::Relaxed);
        let want_ref = self.ctl.reference.load(Ordering::Relaxed);
        if !playing && self.run.v <= 0.0 {
            l.fill(0.0);
            r.fill(0.0);
            if !self.idle {
                self.idle = true;
                self.engine.reset();
            }
            return;
        }
        self.idle = false;
        for (i, v) in self.values.iter_mut().enumerate() {
            *v = self.shared.get(i);
        }
        let g = self.ctl.auto_gen.load(Ordering::Acquire);
        if g != self.auto_gen {
            self.auto_gen = g;
            self.engine.set_auto(
                self.ctl.auto_in.get(),
                self.ctl.auto_drive.get(),
                self.ctl.auto_target.get(),
            );
        }
        let _ = self.values[LOUDNESS];
        let tone = TrackTone {
            trim_db: self.ctl.tone[0].get(),
            tilt_db: self.ctl.tone[1].get(),
            low_db: self.ctl.tone[2].get(),
            air_db: self.ctl.tone[3].get(),
        };
        let n = l.len().min(MAX);
        // The master: the track through the engine.
        let (bl, br) = (&mut self.bl[..n], &mut self.br[..n]);
        bl.fill(0.0);
        br.fill(0.0);
        if let Some(c) = &self.track {
            let len = c.l.len();
            if self.pos < len {
                let k = (len - self.pos).min(n);
                bl[..k].copy_from_slice(&c.l[self.pos..self.pos + k]);
                br[..k].copy_from_slice(&c.r[self.pos..self.pos + k]);
            }
            if playing {
                self.pos += n;
            }
        }
        self.engine
            .process(&self.values, &tone, bl, br, &self.shared, playing, false);
        // The reference, level matched, untouched by the chain.
        let (xl, xr) = (&mut self.xl[..n], &mut self.xr[..n]);
        xl.fill(0.0);
        xr.fill(0.0);
        if let Some(c) = &self.refclip {
            let len = c.l.len();
            if self.ref_pos < len {
                let k = (len - self.ref_pos).min(n);
                let gain = niruaudio::dsp::db_to_gain(self.ctl.ref_gain.get());
                for i in 0..k {
                    xl[i] = c.l[self.ref_pos + i] * gain;
                    xr[i] = c.r[self.ref_pos + i] * gain;
                }
            }
            if playing {
                self.ref_pos += n;
            }
        }
        let want = if want_ref && self.refclip.is_some() {
            1.0
        } else {
            0.0
        };
        for i in 0..n {
            let m = self.mix.next(want);
            let run = self.run.next(if playing { 1.0 } else { 0.0 });
            l[i] = (bl[i] * (1.0 - m) + xl[i] * m) * run;
            r[i] = (br[i] * (1.0 - m) + xr[i] * m) * run;
        }
        for i in n..l.len() {
            l[i] = 0.0;
            r[i] = 0.0;
        }
        self.ctl.pos.store(self.pos as u64, Ordering::Relaxed);
        self.ctl
            .ref_pos
            .store(self.ref_pos as u64, Ordering::Relaxed);
        if let Some(c) = &self.track {
            if self.pos >= c.l.len() + self.engine.latency() && playing {
                self.ctl.playing.store(false, Ordering::Relaxed);
            }
        }
    }
}
