//! Playback: the audio output pulls blocks from the player, which plays
//! the album's timeline through the same real-time engine as the plugin
//! (so every macro is heard at once), seamlessly through gaps and
//! crossfades, or a reference track level matched to the master.
//!
//! The timeline is a `Program`: one segment per track with its composed
//! audio (clips joined, at the output's rate), where it starts, its outer
//! fades and crossfades, its track chain and its automatic levels. Two
//! engines play it: segment k on engine k % 2, so a crossfade runs two
//! masters at once and mixes them after the chain, as the render does.
//! An engine with nothing to play sleeps.
//!
//! The audio thread only reads atomics and swaps programs and clips
//! through `try_lock` mailboxes; what it lets go of is handed back for
//! the worker to drop.
use crate::engine::Engine;
use niruaudio::shared::{AtomicF32, Shared};
use nirumasterlab_core::chain::TrackTone;
use nirumasterlab_core::filters::Fade;
use nirumasterlab_core::params::COUNT;
use nirumasterlab_core::project::Curve;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// Audio at the output's rate.
pub struct Clip {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

/// One track on the timeline.
#[derive(Clone)]
pub struct Seg {
    pub track: usize,
    /// Where its audio starts on the timeline and how long it is (frames).
    pub start: u64,
    pub len: u64,
    /// Outer fades (after the master).
    pub fade_in: u32,
    pub curve_in: Curve,
    pub fade_out: u32,
    pub curve_out: Curve,
    /// Equal power crossfades with the track before and after.
    pub xin: u32,
    pub xout: u32,
    pub tone: TrackTone,
    pub auto_in: f32,
    pub auto_drive: f32,
    /// The master's measured (integrated LUFS, true peak dBTP), and the
    /// album's, for the streaming preview (-inf: not measured yet).
    pub level: (f32, f32),
    pub album_level: (f32, f32),
    /// The measured integrated loudness of the mix and of its master
    /// (LUFS; below -70: unknown), for a constant before/after match.
    pub mix_lufs: f32,
    pub master_lufs: f32,
    /// None until the worker composed it (it plays silence until then).
    pub audio: Option<Arc<Clip>>,
}

impl Seg {
    /// The gain after the master at frame `f` of the segment.
    #[inline]
    fn gain(&self, f: u64) -> f32 {
        if f >= self.len {
            return 0.0;
        }
        let mut g = 1.0;
        let fi = self.fade_in as u64;
        if f < fi {
            g *= self.curve_in.gain((f as f32 + 0.5) / fi as f32);
        }
        let fo = self.fade_out as u64;
        if f + fo >= self.len {
            let k = self.len - f;
            g *= self.curve_out.gain((k as f32 - 0.5) / fo.max(1) as f32);
        }
        let xi = self.xin as u64;
        if f < xi {
            g *= ((f as f32 + 0.5) / xi as f32 * std::f32::consts::FRAC_PI_2).sin();
        }
        let xo = self.xout as u64;
        if f + xo >= self.len {
            let t = (f + xo - self.len) as f32 + 0.5;
            g *= (t / xo.max(1) as f32 * std::f32::consts::FRAC_PI_2).cos();
        }
        g
    }
}

/// The whole timeline as the player plays it.
#[derive(Clone, Default)]
pub struct Program {
    pub segs: Vec<Seg>,
    pub total: u64,
}

impl Program {
    /// The segment playing at frame `x` (the later one in a crossfade).
    pub fn at(&self, x: u64) -> Option<usize> {
        self.segs
            .iter()
            .rposition(|s| x >= s.start && x < s.start + s.len)
    }
}

/// A region of one track's master and the same through a codec, to play
/// in place of the master (`codec_view`). Frame 0 is frame `from` of the
/// track's audio; all at the output's rate.
#[derive(Default)]
pub struct CodecClip {
    pub track: usize,
    pub from: u64,
    pub master_l: Vec<f32>,
    pub master_r: Vec<f32>,
    pub coded_l: Vec<f32>,
    pub coded_r: Vec<f32>,
}

/// What `Control::codec_hear` asks for.
pub const HEAR_MASTER: u64 = 0;
pub const HEAR_CODEC: u64 = 1;
pub const HEAR_DIFFERENCE: u64 = 2;

/// The album's plugin inserts as the audio thread runs them: before the
/// chain, one instance per engine (a crossfade plays two tracks), and
/// after it on the sum.
#[derive(Default)]
pub struct Ports {
    pub pre: [Vec<niruhost::AudioPort>; 2],
    pub post: Vec<niruhost::AudioPort>,
    /// The latency before the chain (the fades follow it).
    pub pre_latency: u32,
}

#[derive(Default)]
pub struct Control {
    pub ports: Mutex<Option<Box<Ports>>>,
    pub new_ports: AtomicBool,
    pub port_trash: Mutex<Vec<Box<Ports>>>,
    /// Blocks an insert was late (played dry) or found dead.
    pub insert_late: AtomicU64,
    pub insert_dead: AtomicBool,
    pub playing: AtomicBool,
    /// Play the reference instead of the master.
    pub reference: AtomicBool,
    /// The playhead on the timeline (and in the reference).
    pub pos: AtomicU64,
    pub ref_pos: AtomicU64,
    /// A seek request (u64::MAX: none).
    pub seek: AtomicU64,
    pub ref_seek: AtomicU64,
    pub program: Mutex<Option<Arc<Program>>>,
    pub refclip: Mutex<Option<Arc<Clip>>>,
    /// What the audio thread let go of (dropped by the worker).
    pub trash: Mutex<Vec<Arc<Program>>>,
    pub ref_trash: Mutex<Vec<Arc<Clip>>>,
    pub new_program: AtomicBool,
    pub new_ref: AtomicBool,
    /// Gain for the reference (dB), to match the master's loudness.
    pub ref_gain: AtomicF32,
    /// Gain after the master (dB): level matched snapshot A/B.
    pub match_gain: AtomicF32,
    pub frames: AtomicU64,
    pub ref_frames: AtomicU64,
    /// Stop at this frame (u64::MAX: the end); for "play the selection".
    pub stop_at: AtomicU64,
    /// The track under the playhead (u64::MAX: none), for the displays.
    pub current: AtomicU64,
    /// Blocks that found their segment's audio not composed yet.
    pub starved: AtomicU64,
    /// Programs the audio thread took (each one a new layout or audio).
    pub programs: AtomicU64,
    /// Listening through a codec: the clip, and what is heard in its
    /// region (`HEAR_*`); the region loops while the codec is heard.
    pub codec: Mutex<Option<Arc<CodecClip>>>,
    pub new_codec: AtomicBool,
    pub codec_trash: Mutex<Vec<Arc<CodecClip>>>,
    pub codec_hear: AtomicU64,
    /// The streaming preview normalises the album as one (where the
    /// platform does), not each track. Listening only, never saved.
    pub album_norm: AtomicBool,
    /// 0.15: loop the range [loop_a, loop_b) of the timeline (frames)
    /// while `looping`; `listen` is `engine::LISTEN_*` (a held key: the
    /// original or the delta).
    pub looping: AtomicBool,
    pub loop_a: AtomicU64,
    pub loop_b: AtomicU64,
    pub listen: AtomicU8,
}

impl Control {
    pub fn new() -> Self {
        let c = Control {
            trash: Mutex::new(Vec::with_capacity(16)),
            ref_trash: Mutex::new(Vec::with_capacity(16)),
            port_trash: Mutex::new(Vec::with_capacity(16)),
            codec_trash: Mutex::new(Vec::with_capacity(16)),
            ..Default::default()
        };
        c.seek.store(u64::MAX, Ordering::Relaxed);
        c.ref_seek.store(u64::MAX, Ordering::Relaxed);
        c.stop_at.store(u64::MAX, Ordering::Relaxed);
        c.current.store(u64::MAX, Ordering::Relaxed);
        c
    }

    /// Hand a new program to the audio thread (worker side).
    pub fn set_program(&self, p: Option<Arc<Program>>) {
        let frames = p.as_ref().map(|c| c.total).unwrap_or(0);
        if let Ok(mut m) = self.program.lock() {
            *m = p;
        }
        self.frames.store(frames, Ordering::Relaxed);
        self.new_program.store(true, Ordering::Release);
    }

    pub fn set_reference(&self, clip: Option<Arc<Clip>>) {
        let frames = clip.as_ref().map(|c| c.l.len() as u64).unwrap_or(0);
        if let Ok(mut m) = self.refclip.lock() {
            *m = clip;
        }
        self.ref_frames.store(frames, Ordering::Relaxed);
        self.new_ref.store(true, Ordering::Release);
    }

    /// Hand a codec clip to the audio thread (None: none).
    pub fn set_codec(&self, clip: Option<Arc<CodecClip>>) {
        if let Ok(mut m) = self.codec.lock() {
            *m = clip;
        }
        self.new_codec.store(true, Ordering::Release);
    }

    /// Free what the audio thread gave back (worker side).
    pub fn empty_trash(&self) {
        if let Ok(mut t) = self.codec_trash.lock() {
            t.clear();
        }
        if let Ok(mut t) = self.trash.lock() {
            t.clear();
        }
        if let Ok(mut t) = self.ref_trash.lock() {
            t.clear();
        }
        if let Ok(mut t) = self.port_trash.lock() {
            t.clear();
        }
    }

    /// Hand new insert ports to the audio thread (worker side).
    pub fn set_ports(&self, p: Option<Box<Ports>>) {
        if let Ok(mut m) = self.ports.lock() {
            *m = p;
        }
        self.new_ports.store(true, Ordering::Release);
    }
}

/// One of the two engines and the segment it plays.
struct Slot {
    engine: Engine,
    seg: Option<usize>,
    l: Vec<f32>,
    r: Vec<f32>,
    /// It processed the last block (so it has history to drain).
    busy: bool,
}

pub struct Player {
    shared: Arc<Shared>,
    ctl: Arc<Control>,
    program: Option<Arc<Program>>,
    refclip: Option<Arc<Clip>>,
    slots: [Slot; 2],
    values: Vec<f32>,
    pos: u64,
    ref_pos: u64,
    lat: u64,
    /// Crossfades: master/reference, and playing/stopped.
    mix: Fade,
    run: Fade,
    xl: Vec<f32>,
    xr: Vec<f32>,
    idle: bool,
    held: Option<Arc<Program>>,
    held_ref: Option<Arc<Clip>>,
    match_g: f32,
    /// After a loop's jump: frames still muted (the chain's tail of the
    /// loop's end) and frames into the fade in.
    loop_mute: u64,
    loop_in: u64,
    pub monitor: crate::lab::monitor::Live,
    ports: Option<Box<Ports>>,
    held_ports: Option<Box<Ports>>,
    codec: Option<Arc<CodecClip>>,
    held_codec: Option<Arc<CodecClip>>,
    /// Master/codec crossfade, and the last thing heard of the clip.
    cfade: Fade,
    last_hear: u64,
}

const MAX: usize = nirumasterlab_core::output::MAX_BLOCK;
/// The fades at a loop's ends (frames, about 10 ms).
const LOOP_FADE: u64 = 480;

impl Player {
    pub fn new(sr: f32, shared: Arc<Shared>, ctl: Arc<Control>) -> Self {
        let slot = || Slot {
            engine: Engine::new(sr),
            seg: None,
            l: vec![0.0; MAX],
            r: vec![0.0; MAX],
            busy: false,
        };
        let mut slots = [slot(), slot()];
        slots[1].engine.quiet = true;
        let lat = slots[0].engine.latency() as u64;
        Player {
            shared,
            ctl,
            program: None,
            refclip: None,
            slots,
            values: vec![0.0; COUNT],
            pos: 0,
            ref_pos: 0,
            lat,
            mix: Fade::new(0.0, sr, 25.0),
            run: Fade::new(0.0, sr, 15.0),
            xl: vec![0.0; MAX],
            xr: vec![0.0; MAX],
            idle: true,
            held: None,
            held_ref: None,
            match_g: 1.0,
            loop_mute: 0,
            loop_in: LOOP_FADE,
            monitor: crate::lab::monitor::Live::new(sr),
            ports: None,
            held_ports: None,
            codec: None,
            held_codec: None,
            cfade: Fade::new(0.0, sr, 20.0),
            last_hear: HEAR_CODEC,
        }
    }

    pub fn latency(&self) -> usize {
        self.lat as usize
    }

    /// Hand a program back to the worker; when the trash is busy, hold it
    /// until a later block (never free it on the audio thread).
    fn discard(&mut self, old: Arc<Program>) {
        match self.ctl.trash.try_lock() {
            Ok(mut t) if t.len() < t.capacity() => t.push(old),
            _ => {
                if self.held.is_none() {
                    self.held = Some(old);
                } else {
                    // The worker is stuck: keep the newest, leak nothing
                    // on this thread (the older one waits in `held`).
                    let prev = self.held.replace(old);
                    if let (Some(p), Ok(mut t)) = (prev, self.ctl.trash.try_lock()) {
                        t.push(p);
                    }
                }
            }
        }
    }

    fn discard_ref(&mut self, old: Arc<Clip>) {
        match self.ctl.ref_trash.try_lock() {
            Ok(mut t) if t.len() < t.capacity() => t.push(old),
            _ => {
                let prev = self.held_ref.replace(old);
                if let (Some(p), Ok(mut t)) = (prev, self.ctl.ref_trash.try_lock()) {
                    t.push(p);
                }
            }
        }
    }

    fn discard_ports(&mut self, old: Box<Ports>) {
        match self.ctl.port_trash.try_lock() {
            Ok(mut t) if t.len() < t.capacity() => t.push(old),
            _ => {
                let prev = self.held_ports.replace(old);
                if let (Some(p), Ok(mut t)) = (prev, self.ctl.port_trash.try_lock()) {
                    t.push(p);
                }
            }
        }
    }

    fn discard_codec(&mut self, old: Arc<CodecClip>) {
        match self.ctl.codec_trash.try_lock() {
            Ok(mut t) if t.len() < t.capacity() => t.push(old),
            _ => {
                let prev = self.held_codec.replace(old);
                if let (Some(p), Ok(mut t)) = (prev, self.ctl.codec_trash.try_lock()) {
                    t.push(p);
                }
            }
        }
    }

    /// The timeline frame where the codec clip's frame 0 is heard, and
    /// its length.
    fn codec_span(&self) -> Option<(u64, u64)> {
        let c = self.codec.as_ref()?;
        let prog = self.program.as_ref()?;
        let seg = prog.segs.iter().find(|s| s.track == c.track)?;
        let lat = self.lat
            + self
                .ports
                .as_ref()
                .map(|p| p.pre_latency as u64)
                .unwrap_or(0);
        Some((seg.start + lat + c.from, c.coded_l.len() as u64))
    }

    /// Play the codec clip (or its difference) over the master in its
    /// region, crossfaded.
    fn codec_over(&mut self, n: usize, l: &mut [f32], r: &mut [f32]) {
        let hear = self.ctl.codec_hear.load(Ordering::Relaxed);
        if hear != HEAR_MASTER {
            self.last_hear = hear;
        }
        if self.cfade.v <= 0.0 && (hear == HEAR_MASTER || self.codec.is_none()) {
            return;
        }
        let span = self.codec_span();
        let Some(c) = self.codec.as_ref() else {
            for i in 0..n {
                let m = self.cfade.next(0.0);
                l[i] *= 1.0 - m;
                r[i] *= 1.0 - m;
            }
            return;
        };
        let diff = self.last_hear == HEAR_DIFFERENCE;
        let a = self.pos;
        for i in 0..n {
            let x = a + i as u64;
            let (mut cl, mut cr) = (0.0, 0.0);
            let inside = match span {
                Some((base, len)) if x >= base && x - base < len => {
                    let f = (x - base) as usize;
                    cl = c.coded_l[f];
                    cr = c.coded_r[f];
                    if diff {
                        cl -= c.master_l[f];
                        cr -= c.master_r[f];
                    }
                    true
                }
                _ => false,
            };
            let want = if hear != HEAR_MASTER && inside {
                1.0
            } else {
                0.0
            };
            let m = self.cfade.next(want);
            l[i] = l[i] * (1.0 - m) + cl * m;
            r[i] = r[i] * (1.0 - m) + cr * m;
        }
    }

    fn take_new(&mut self) {
        if let Some(p) = self.held_codec.take() {
            self.discard_codec(p);
        }
        if self.ctl.new_codec.load(Ordering::Acquire) {
            let got = match self.ctl.codec.try_lock() {
                Ok(mut m) => Some(m.take()),
                Err(_) => None,
            };
            if let Some(new) = got {
                self.ctl.new_codec.store(false, Ordering::Release);
                if let Some(old) = std::mem::replace(&mut self.codec, new) {
                    self.discard_codec(old);
                }
            }
        }
        if let Some(p) = self.held_ports.take() {
            self.discard_ports(p);
        }
        if self.ctl.new_ports.load(Ordering::Acquire) {
            let got = match self.ctl.ports.try_lock() {
                Ok(mut m) => Some(m.take()),
                Err(_) => None,
            };
            if let Some(new) = got {
                self.ctl.new_ports.store(false, Ordering::Release);
                if let Some(old) = std::mem::replace(&mut self.ports, new) {
                    self.discard_ports(old);
                }
            }
        }
        if let Some(p) = self.held.take() {
            self.discard(p);
        }
        if let Some(p) = self.held_ref.take() {
            self.discard_ref(p);
        }
        if self.ctl.new_program.load(Ordering::Acquire) {
            let got = match self.ctl.program.try_lock() {
                Ok(mut m) => Some(m.take()),
                Err(_) => None,
            };
            if let Some(new) = got {
                self.ctl.new_program.store(false, Ordering::Release);
                self.ctl.programs.fetch_add(1, Ordering::Relaxed);
                if let Some(old) = std::mem::replace(&mut self.program, new) {
                    self.discard(old);
                }
                // The same segments may have moved: let each slot look
                // its segment up again (a changed one is reset below).
                for s in self.slots.iter_mut() {
                    s.seg = None;
                }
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
                    self.discard_ref(old);
                }
            }
        }
    }

    /// Play the timeline from `self.pos` into the slots and sum them into
    /// `out` (`n` frames).
    fn master(&mut self, n: usize, playing: bool, out_l: &mut [f32], out_r: &mut [f32]) {
        out_l[..n].fill(0.0);
        out_r[..n].fill(0.0);
        let Some(prog) = self.program.clone() else {
            return;
        };
        let a = self.pos;
        let b = a + n as u64;
        let lat = self.lat
            + self
                .ports
                .as_ref()
                .map(|p| p.pre_latency as u64)
                .unwrap_or(0);
        // Which segment each slot plays now: the segments whose audio (or
        // the chain's delayed tail of it) falls in [a, b).
        let mut want: [Option<usize>; 2] = [None, None];
        for (k, s) in prog.segs.iter().enumerate() {
            if s.start < b && s.start + s.len + lat > a {
                let slot = k % 2;
                if want[slot].is_none() {
                    want[slot] = Some(k);
                }
            }
            if s.start >= b {
                break;
            }
        }
        // The meters follow the later track.
        let later = match (want[0], want[1]) {
            (Some(x), Some(y)) => {
                if x > y {
                    0
                } else {
                    1
                }
            }
            (Some(_), None) => 0,
            _ => 1,
        };
        for k in 0..2 {
            let slot = &mut self.slots[k];
            slot.engine.quiet = k != later;
            let Some(si) = want[k] else {
                if slot.busy {
                    slot.engine.reset();
                    slot.busy = false;
                }
                slot.seg = None;
                continue;
            };
            let seg = &prog.segs[si];
            if slot.seg != Some(si) {
                // A new track on this engine: fresh history, its levels.
                let fresh = slot.seg.is_some() || !slot.busy || a <= seg.start;
                if fresh && a <= seg.start + lat {
                    slot.engine.reset();
                }
                slot.engine.set_auto(
                    seg.auto_in,
                    seg.auto_drive,
                    self.values[nirumasterlab_core::params::LOUDNESS],
                );
                slot.engine.set_levels(seg.mix_lufs, seg.master_lufs);
                slot.seg = Some(si);
            }
            {
                use nirumasterlab_core::params::PLATFORM;
                let platform = self.values[PLATFORM].round() as usize;
                let album = self.ctl.album_norm.load(Ordering::Relaxed)
                    && nirumasterlab_core::deliver::streaming(platform).album;
                let lv = if album { seg.album_level } else { seg.level };
                slot.engine.set_stream_level((lv.0 > -70.0).then_some(lv));
            }
            slot.engine.listen = self.ctl.listen.load(Ordering::Relaxed);
            let (bl, br) = (&mut slot.l[..n], &mut slot.r[..n]);
            bl.fill(0.0);
            br.fill(0.0);
            match &seg.audio {
                Some(c) => {
                    let len = c.l.len() as u64;
                    for i in 0..n {
                        let x = a + i as u64;
                        if x >= seg.start {
                            let f = x - seg.start;
                            if f < len {
                                bl[i] = c.l[f as usize];
                                br[i] = c.r[f as usize];
                            }
                        }
                    }
                }
                None => {
                    if playing && b > seg.start && a < seg.start + seg.len {
                        self.ctl.starved.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            if let Some(ports) = self.ports.as_mut() {
                for port in ports.pre[k].iter_mut() {
                    match port.process(bl, br) {
                        niruhost::Processed::Ok => {}
                        niruhost::Processed::Late => {
                            self.ctl.insert_late.fetch_add(1, Ordering::Relaxed);
                        }
                        niruhost::Processed::Dead => {
                            self.ctl.insert_dead.store(true, Ordering::Relaxed)
                        }
                    }
                }
            }
            slot.engine.process(
                &self.values,
                &seg.tone,
                bl,
                br,
                &self.shared,
                playing,
                false,
            );
            slot.busy = true;
            // Fades and crossfades after the master, at the chain's delay.
            for i in 0..n {
                let x = a + i as u64;
                let g = if x >= seg.start + lat {
                    seg.gain(x - seg.start - lat)
                } else {
                    0.0
                };
                out_l[i] += bl[i] * g;
                out_r[i] += br[i] * g;
            }
        }
        if let Some(ports) = self.ports.as_mut() {
            for port in ports.post.iter_mut() {
                match port.process(&mut out_l[..n], &mut out_r[..n]) {
                    niruhost::Processed::Ok => {}
                    niruhost::Processed::Late => {
                        self.ctl.insert_late.fetch_add(1, Ordering::Relaxed);
                    }
                    niruhost::Processed::Dead => {
                        self.ctl.insert_dead.store(true, Ordering::Relaxed)
                    }
                }
            }
        }
        let cur = prog
            .at(a.saturating_sub(lat))
            .map(|k| prog.segs[k].track as u64);
        self.ctl
            .current
            .store(cur.unwrap_or(u64::MAX), Ordering::Relaxed);
    }
}

impl nirumasterlab_core::output::Source for Player {
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        // Denormals flushed to zero, as the plugin wrappers do for a host:
        // decaying filter states would otherwise cost several times more.
        let _ftz = niruaudio::dsp::DenormalGuard::new();
        self.take_new();
        let seek = self.ctl.seek.swap(u64::MAX, Ordering::AcqRel);
        if seek != u64::MAX {
            self.pos = seek;
            for s in self.slots.iter_mut() {
                s.engine.reset();
                s.seg = None;
                s.busy = false;
            }
        }
        let rs = self.ctl.ref_seek.swap(u64::MAX, Ordering::AcqRel);
        if rs != u64::MAX {
            self.ref_pos = rs;
        }
        let playing = self.ctl.playing.load(Ordering::Relaxed);
        let want_ref = self.ctl.reference.load(Ordering::Relaxed);
        let n = l.len().min(MAX);
        // The loop: past its end, jump back to its start without
        // resetting the chain (a fade out before the end, the chain's
        // tail muted, a fade in).
        let (la, lb) = (
            self.ctl.loop_a.load(Ordering::Relaxed),
            self.ctl.loop_b.load(Ordering::Relaxed),
        );
        let looping =
            playing && !want_ref && self.ctl.looping.load(Ordering::Relaxed) && la + 4800 < lb;
        if looping && self.pos >= lb {
            self.pos = la;
            self.loop_mute = self.lat;
            self.loop_in = 0;
        }
        if !playing && self.run.v <= 0.0 {
            l.fill(0.0);
            r.fill(0.0);
            if !self.idle {
                self.idle = true;
                for s in self.slots.iter_mut() {
                    s.engine.reset();
                    s.busy = false;
                }
            }
            // The calibration noise plays without the transport.
            self.monitor.process(&mut l[..n], &mut r[..n]);
            return;
        }
        self.idle = false;
        for (i, v) in self.values.iter_mut().enumerate() {
            *v = self.shared.get(i);
        }
        let (mut ml, mut mr) = (std::mem::take(&mut self.xl), std::mem::take(&mut self.xr));
        self.master(n, playing, &mut l[..n], &mut r[..n]);
        self.codec_over(n, &mut l[..n], &mut r[..n]);
        // The reference, level matched, untouched by the chain.
        let (xl, xr) = (&mut ml[..n], &mut mr[..n]);
        xl.fill(0.0);
        xr.fill(0.0);
        if let Some(c) = &self.refclip {
            let len = c.l.len() as u64;
            if self.ref_pos < len {
                let k = ((len - self.ref_pos) as usize).min(n);
                let gain = niruaudio::dsp::db_to_gain(self.ctl.ref_gain.get());
                let p = self.ref_pos as usize;
                for i in 0..k {
                    xl[i] = c.l[p + i] * gain;
                    xr[i] = c.r[p + i] * gain;
                }
            }
            if playing && want_ref {
                self.ref_pos += n as u64;
            }
        }
        let want = if want_ref && self.refclip.is_some() {
            1.0
        } else {
            0.0
        };
        // The audition's level match (monitor only), not over before/after
        // or a held listening key: those match levels themselves.
        let plain = self.values[nirumasterlab_core::params::COMPARE] < 0.5
            && self.ctl.listen.load(Ordering::Relaxed) == 0;
        let mg = if plain {
            niruaudio::dsp::db_to_gain(self.ctl.match_gain.get().clamp(-30.0, 30.0))
        } else {
            1.0
        };
        for i in 0..n {
            let m = self.mix.next(want);
            let run = self.run.next(if playing { 1.0 } else { 0.0 });
            self.match_g += (mg - self.match_g) * 0.002;
            let mut g = self.match_g;
            if looping {
                let x = self.pos + i as u64;
                if self.loop_mute > 0 {
                    self.loop_mute -= 1;
                    g = 0.0;
                } else if self.loop_in < LOOP_FADE {
                    self.loop_in += 1;
                    g *= self.loop_in as f32 / LOOP_FADE as f32;
                }
                if x >= lb {
                    g = 0.0;
                } else if x + LOOP_FADE > lb {
                    g *= (lb - x) as f32 / LOOP_FADE as f32;
                }
            }
            l[i] = (l[i] * g * (1.0 - m) + xl[i] * m) * run;
            r[i] = (r[i] * g * (1.0 - m) + xr[i] * m) * run;
        }
        self.xl = ml;
        self.xr = mr;
        for i in n..l.len() {
            l[i] = 0.0;
            r[i] = 0.0;
        }
        // The monitor section: only what is heard (the meters saw the master).
        self.monitor.process(&mut l[..n], &mut r[..n]);
        if playing && !want_ref {
            let before = self.pos;
            self.pos += n as u64;
            // The codec's region loops while the codec is heard (the
            // chain runs on: no reset, no gap).
            if self.ctl.codec_hear.load(Ordering::Relaxed) != HEAR_MASTER {
                if let Some((base, len)) = self.codec_span() {
                    let end = base + len;
                    if before >= base && before < end && self.pos >= end {
                        self.pos = base + (self.pos - end);
                    }
                }
            }
        }
        self.ctl.pos.store(self.pos, Ordering::Relaxed);
        self.ctl.ref_pos.store(self.ref_pos, Ordering::Relaxed);
        if playing {
            let end = self.program.as_ref().map(|p| p.total).unwrap_or(0) + self.lat;
            let stop = self.ctl.stop_at.load(Ordering::Relaxed);
            let refend = self.refclip.as_ref().map(|c| c.l.len() as u64).unwrap_or(0);
            if (!want_ref && (self.pos >= end || self.pos >= stop))
                || (want_ref && self.ref_pos >= refend)
            {
                self.ctl.playing.store(false, Ordering::Relaxed);
                self.ctl.stop_at.store(u64::MAX, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nirumasterlab_core::output::Source;

    fn seg(track: usize, start: u64, len: u64, v: f32) -> Seg {
        Seg {
            track,
            start,
            len,
            fade_in: 0,
            curve_in: Curve::S,
            fade_out: 0,
            curve_out: Curve::S,
            xin: 0,
            xout: 0,
            tone: TrackTone::default(),
            auto_in: 0.0,
            auto_drive: 0.0,
            level: (f32::NEG_INFINITY, f32::NEG_INFINITY),
            album_level: (f32::NEG_INFINITY, f32::NEG_INFINITY),
            mix_lufs: -100.0,
            master_lufs: -100.0,
            audio: Some(Arc::new(Clip {
                l: vec![v; len as usize],
                r: vec![v; len as usize],
            })),
        }
    }

    #[test]
    fn segment_gains_follow_the_render() {
        let mut s = seg(0, 0, 1000, 0.1);
        s.fade_in = 100;
        s.xout = 200;
        assert_eq!(s.gain(1000), 0.0);
        assert!(s.gain(0) < 0.01);
        assert_eq!(s.gain(500), 1.0);
        // Equal power: the crossfade's middle is cos(pi/4).
        assert!((s.gain(899) - (0.5f32 * std::f32::consts::FRAC_PI_2).cos()).abs() < 0.01);
        assert!(s.gain(999) < 0.01);
    }

    /// Two tracks with a gap play seamlessly through both engines; the
    /// playhead runs over the gap and stops at the end.
    #[test]
    fn plays_through_gaps_and_crossfades() {
        let shared = crate::lab::new_shared();
        let ctl = Arc::new(Control::new());
        let mut p = Player::new(48000.0, shared, ctl.clone());
        let lat = p.latency() as u64;
        let mut a = seg(0, 0, 4800, 0.2);
        let mut b = seg(1, 4000, 4800, 0.2);
        a.xout = 800;
        b.xin = 800;
        let c = seg(2, 12000, 2400, 0.2);
        ctl.set_program(Some(Arc::new(Program {
            segs: vec![a, b, c],
            total: 14400,
        })));
        ctl.playing.store(true, Ordering::Relaxed);
        let mut out = Vec::new();
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        for _ in 0..80 {
            p.render(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        assert!(!ctl.playing.load(Ordering::Relaxed), "stops at the end");
        let pos = |x: u64| (x + lat) as usize;
        // Sound in each track, silence in the gap between b and c.
        assert!(out[pos(2000)].abs() > 0.01);
        assert!(out[pos(6000)].abs() > 0.01);
        assert!(out[pos(10000)].abs() < 1e-3, "{}", out[pos(10000)]);
        assert!(out[pos(13000)].abs() > 0.01);
        assert_eq!(ctl.starved.load(Ordering::Relaxed), 0);
    }
}

#[cfg(test)]
mod loop_tests {
    use super::*;
    use nirumasterlab_core::output::Source;

    /// With the loop on the playhead stays in the loop's range and goes
    /// round (no reset of the chain), with silence only at the jump.
    #[test]
    fn the_loop_goes_round() {
        let shared = crate::lab::new_shared();
        let ctl = Arc::new(Control::new());
        let mut p = Player::new(48000.0, shared, ctl.clone());
        let len = 48000 * 6;
        // A low tone that is never near zero for long (a square wave).
        let tone: Vec<f32> = (0..len)
            .map(|i| if (i / 100) % 2 == 0 { 0.1 } else { -0.1 })
            .collect();
        let seg = Seg {
            track: 0,
            start: 0,
            len,
            fade_in: 0,
            curve_in: Curve::S,
            fade_out: 0,
            curve_out: Curve::S,
            xin: 0,
            xout: 0,
            tone: TrackTone::default(),
            auto_in: 0.0,
            auto_drive: 0.0,
            level: (f32::NEG_INFINITY, f32::NEG_INFINITY),
            album_level: (f32::NEG_INFINITY, f32::NEG_INFINITY),
            mix_lufs: -100.0,
            master_lufs: -100.0,
            audio: Some(Arc::new(Clip {
                l: tone.clone(),
                r: tone,
            })),
        };
        ctl.set_program(Some(Arc::new(Program {
            segs: vec![seg],
            total: len,
        })));
        let (a, b) = (48000u64, 48000 * 3);
        ctl.loop_a.store(a, Ordering::Relaxed);
        ctl.loop_b.store(b, Ordering::Relaxed);
        ctl.looping.store(true, Ordering::Relaxed);
        ctl.seek.store(a, Ordering::Relaxed);
        ctl.playing.store(true, Ordering::Relaxed);
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        let mut wrapped = 0;
        let mut last = a;
        let mut quiet = 0;
        // 10 s of playing: about four times round a 2 s loop.
        for _ in 0..(48000 * 10 / 512) {
            p.render(&mut l, &mut r);
            let pos = ctl.pos.load(Ordering::Relaxed);
            assert!(pos >= a && pos <= b + 512, "{pos}");
            if pos < last {
                wrapped += 1;
            }
            last = pos;
            quiet += l.iter().filter(|x| x.abs() < 1e-3).count();
        }
        assert!(ctl.playing.load(Ordering::Relaxed), "a loop plays on");
        assert!(wrapped >= 4, "went round {wrapped} times");
        // Each jump is silent for about the fades and the chain's delay.
        assert!(quiet < wrapped * 2600, "{quiet} quiet frames");
        // Off: it plays on to the end.
        ctl.looping.store(false, Ordering::Relaxed);
        for _ in 0..(48000 * 8 / 512) {
            p.render(&mut l, &mut r);
        }
        assert!(!ctl.playing.load(Ordering::Relaxed));
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use nirumasterlab_core::output::Source;

    fn cpu() -> f64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    }

    /// The player's own cost (thread CPU) with a busy preset:
    /// `cargo test --release -p nirumasterlab --lib player_cost -- --ignored --nocapture`.
    /// BENCH_SLEEP=1 paces the blocks like an audio device (480 frames,
    /// BENCH_BLOCK to change): at such a light load the CPU's clock stays
    /// low, so the same work reads about three times the percentage of a
    /// tight loop.
    #[test]
    #[ignore]
    fn player_cost() {
        let shared = crate::lab::new_shared();
        let name = std::env::var("BENCH_PRESET").unwrap_or_else(|_| "Doom Weight".into());
        if let Some(p) = nirumasterlab_core::presets::factory()
            .into_iter()
            .find(|p| p.name == name)
        {
            shared.apply(&p.values, &p.name, false);
        }
        let ctl = Arc::new(Control::new());
        let mut p = Player::new(48000.0, shared.clone(), ctl.clone());
        let (l, r) = nirumasterlab_core::presets::test_mix(48000.0, 30.0);
        let n = l.len() as u64;
        let seg = Seg {
            track: 0,
            start: 0,
            len: n,
            fade_in: 0,
            curve_in: Curve::S,
            fade_out: 0,
            curve_out: Curve::S,
            xin: 0,
            xout: 0,
            tone: TrackTone::default(),
            auto_in: -0.1,
            auto_drive: 9.0,
            level: (f32::NEG_INFINITY, f32::NEG_INFINITY),
            album_level: (f32::NEG_INFINITY, f32::NEG_INFINITY),
            mix_lufs: -100.0,
            master_lufs: -100.0,
            audio: Some(Arc::new(Clip { l, r })),
        };
        ctl.set_program(Some(Arc::new(Program {
            segs: vec![seg],
            total: n,
        })));
        ctl.playing.store(true, Ordering::Relaxed);
        let bs: usize = std::env::var("BENCH_BLOCK")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(480);
        let (mut bl, mut br) = (vec![0.0f32; bs], vec![0.0f32; bs]);
        for _ in 0..50 {
            p.render(&mut bl, &mut br);
        }
        let blocks = 48000 * 20 / bs;
        let nap = std::env::var("BENCH_SLEEP").is_ok();
        let mut used = 0.0;
        for blocks_done in 0..blocks {
            let t0 = cpu();
            p.render(&mut bl, &mut br);
            used += cpu() - t0;
            if nap {
                let burst: usize = std::env::var("BENCH_BURST")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                if blocks_done % burst == burst - 1 {
                    std::thread::sleep(std::time::Duration::from_millis(9 * burst as u64));
                }
            }
        }
        println!("player: {:.2} % of a core", used / 20.0 * 100.0);
    }
}
