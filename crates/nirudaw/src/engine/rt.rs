//! The audio thread's side of the engine. `Rt::process` renders one
//! device block from the current `Program`, the slots and the input. It
//! never allocates, locks or does I/O: everything arrives through
//! `queue`s and leaves through them (see docs/NIRUDAW-DESIGN.md, 4).
use super::dsp::{pan_mono, pan_stereo, Click, Limiter, Loudness, TruePeak};
use super::media::StreamTap;
use super::program::{PTarget, Program, AUTO_STEP, BLOCK};
use super::queue::{Rx, Tx};
use crate::model::{Change, ClickOut, TrackKind};
use crate::plugins::Slot;
use niruaudio::plugin::{Note, NoteKind, Transport};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub const MAX_TRACKS: usize = 256;
pub const MAX_SLOTS: usize = 2048;
pub const MAX_INPUTS: usize = 32;
/// Plugin latency compensated at most (frames).
pub const MAX_DELAY: usize = 8192;

/// A float in an atomic.
#[derive(Default)]
pub struct AF(AtomicU32);

impl AF {
    #[inline]
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    #[inline]
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
    /// Raise to `v` (a peak held until read).
    #[inline]
    pub fn raise(&self, v: f32) {
        let mut cur = self.0.load(Ordering::Relaxed);
        while f32::from_bits(cur) < v {
            match self.0.compare_exchange_weak(
                cur,
                v.to_bits(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(c) => cur = c,
            }
        }
    }
    /// Read and clear.
    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::Relaxed))
    }
}

/// What the audio thread publishes (read by the control thread).
pub struct Status {
    pub pos: AtomicI64,
    pub playing: AtomicBool,
    pub recording: AtomicBool,
    pub counting_in: AtomicBool,
    pub live_part: AtomicI64,
    pub live_next: AtomicI64,
    /// Sample the pending part change happens at (-1: none).
    pub live_at: AtomicI64,
    pub live_recording: AtomicBool,
    pub program: AtomicU64,
    /// DSP load of the last blocks (0..1).
    pub load: AF,
    pub blocks: AtomicU64,
    /// Per track (meter index): post fader peak L, R, and input peak.
    pub peaks: Vec<[AF; 3]>,
    pub master_peak: [AF; 2],
    pub true_peak: AF,
    pub momentary: AF,
    pub short: AF,
    pub reduction: AF,
    /// MIDI input seen (a counter for the activity light).
    pub midi_in: AtomicU64,
    /// Frames recording dropped (the disk was too slow).
    pub rec_dropped: AtomicU64,
    /// The heaviest single block's DSP load since it was last read: the
    /// stage's early warning (the average lags behind).
    pub load_peak: AF,
    /// The device outputs are faded fully down (`Cmd::OutGain` 0).
    pub out_silent: AtomicBool,
    /// The last block's start: its play position at its CLOCK_MONOTONIC
    /// time (a mirror leader's transport). Read with [`Status::clock`].
    clock_seq: AtomicU64,
    clock_pos: AtomicI64,
    clock_ns: AtomicI64,
}

impl Status {
    pub fn new() -> Arc<Status> {
        Arc::new(Status {
            pos: AtomicI64::new(0),
            playing: AtomicBool::new(false),
            recording: AtomicBool::new(false),
            counting_in: AtomicBool::new(false),
            live_part: AtomicI64::new(-1),
            live_next: AtomicI64::new(-1),
            live_at: AtomicI64::new(-1),
            live_recording: AtomicBool::new(false),
            program: AtomicU64::new(0),
            load: AF::default(),
            blocks: AtomicU64::new(0),
            peaks: (0..MAX_TRACKS).map(|_| Default::default()).collect(),
            master_peak: Default::default(),
            true_peak: AF::default(),
            momentary: AF::default(),
            short: AF::default(),
            reduction: AF::default(),
            midi_in: AtomicU64::new(0),
            rec_dropped: AtomicU64::new(0),
            load_peak: AF::default(),
            out_silent: AtomicBool::new(false),
            clock_seq: AtomicU64::new(0),
            clock_pos: AtomicI64::new(0),
            clock_ns: AtomicI64::new(0),
        })
    }

    /// (position, CLOCK_MONOTONIC ns) at the start of the last block.
    pub fn clock(&self) -> (i64, i64) {
        loop {
            let a = self.clock_seq.load(Ordering::Acquire);
            let pos = self.clock_pos.load(Ordering::Relaxed);
            let ns = self.clock_ns.load(Ordering::Relaxed);
            std::sync::atomic::fence(Ordering::Acquire);
            if a & 1 == 0 && self.clock_seq.load(Ordering::Relaxed) == a {
                return (pos, ns);
            }
            std::hint::spin_loop();
        }
    }

    fn set_clock(&self, pos: i64, ns: i64) {
        let a = self.clock_seq.load(Ordering::Relaxed);
        self.clock_seq.store(a + 1, Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Release);
        self.clock_pos.store(pos, Ordering::Relaxed);
        self.clock_ns.store(ns, Ordering::Relaxed);
        self.clock_seq.store(a + 2, Ordering::Release);
    }
}

/// A track's state that lives on between programs.
pub struct TrackRt {
    l: Vec<f32>,
    r: Vec<f32>,
    /// Plugin delay compensation.
    dl: Vec<f32>,
    dr: Vec<f32>,
    dpos: usize,
    /// Fader and pan gains reached (for ramps).
    gl: f32,
    gr: f32,
    /// End sounding notes at the next block.
    flush: bool,
    /// At the next rolling block, start the notes the clips hold at that
    /// point (begun before it) and set their controllers: playing from the
    /// middle of a long drone sounds at once.
    chase: bool,
    /// Keys the clips have on (per channel), for clean stops.
    held: [u128; 16],
    /// HEAT's stage at the track's input (made here, off the audio thread).
    heat: super::heat::HeatStage,
}

impl TrackRt {
    /// A track's state at `rate`; `unit` (1..99) is its desk channel for
    /// HEAT's part tolerances.
    pub fn new(rate: f32, unit: u32) -> Box<TrackRt> {
        Box::new(TrackRt {
            heat: super::heat::HeatStage::new(rate, unit, false),
            l: vec![0.0; BLOCK],
            r: vec![0.0; BLOCK],
            dl: vec![0.0; MAX_DELAY],
            dr: vec![0.0; MAX_DELAY],
            dpos: 0,
            gl: -1.0,
            gr: -1.0,
            flush: false,
            chase: true,
            held: [0; 16],
        })
    }
}

/// Recording taps handed to the audio thread.
pub struct RecordSet {
    /// (track id, tap): the track's input (audio tracks).
    pub inputs: Vec<(u32, StreamTap)>,
    /// (track id, tap): a track's output after the fader (Live).
    pub outputs: Vec<(u32, StreamTap)>,
    pub master: Option<StreamTap>,
    /// The first sample to record (after the count-in).
    pub start: i64,
    /// Frames pushed so far.
    pub frames: u64,
}

pub enum Cmd {
    Program(Box<Program>),
    Slot(usize, Box<dyn Slot>),
    DropSlot(usize),
    Track(usize, Box<TrackRt>),
    DropTrack(usize),
    Play,
    Stop,
    Locate(i64),
    /// Start recording at `RecordSet::start` (the transport rolls from
    /// there, after the count-in).
    Record(Box<RecordSet>, bool),
    StopRecord,
    LiveMode(bool),
    /// Go to part `i` (or the next one for -1) by the part's change rule.
    LiveGo(i64),
    LiveRecord(Box<RecordSet>),
    LiveRecordStop,
    /// The track (id) that gets MIDI input when no instrument is armed.
    InputTrack(u32),
    /// A MIDI message (the UI's keyboard, tests).
    Midi([u8; 3]),
    /// A MIDI message for one track's instrument only (the Edit view's
    /// piano keys and HEAR: the clip's own track, armed or not).
    MidiTo(u32, [u8; 3]),
    /// What each MIDI input port slot is for: 0 play, 1 controller only.
    PortRoles(Box<[u8; 64]>),
    /// Latch automation: the parameter of slot (engine index) is held by
    /// a hand and its lane is not read while set.
    Touch(usize, usize, bool),
    Panic,
    /// Extra gains from pedals: master, click.
    Trims(f32, f32),
    /// Follow another engine: skip (+) or repeat (-) frames.
    Nudge(i64),
    /// HEAT compare (A/B): the stages are heard clean at their loudness.
    HeatCompare(bool),
    /// A file heard from the sample panel (None: stop), mixed into the
    /// outputs after the master (never recorded or exported).
    Preview(Option<Box<niruaudio::preview::Clip>>),
    /// Fade the device outputs to `gain` (0 or 1) over `frames`: a song
    /// change in a setlist goes silent before the project is swapped and
    /// comes back after, so nothing clicks.
    OutGain {
        gain: f32,
        frames: u32,
    },
    /// The reference track for Mix A/B (None: unload it).
    Reference(Option<Box<RefClip>>),
    /// Hear the reference instead of the mix (crossfaded in 20 ms).
    RefListen(bool),
    /// The reference's gain (linear), matching its loudness to the mix.
    RefGain(f32),
}

/// A reference song at the engine's rate, played at the song position
/// instead of the mix while it is heard (never recorded or exported).
pub struct RefClip {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

pub enum Back {
    Program(Box<Program>),
    Slot(Box<dyn Slot>),
    Track(Box<TrackRt>),
    Record(Box<RecordSet>),
    Preview(Box<niruaudio::preview::Clip>),
    Reference(Box<RefClip>),
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Event {
    #[default]
    None,
    /// MIDI that came in: the message, where the transport was, whether
    /// it played, the port slot.
    Midi {
        data: [u8; 3],
        sample: i64,
        playing: bool,
        port: u16,
        time_ns: u64,
    },
    /// Recording reached its first sample.
    RecordStarted { sample: i64 },
    /// The loop went round while recording: file frames so far.
    Looped { frames: u64 },
    /// Live moved to part `index`.
    Part { index: i64 },
    /// The transport stopped at `sample`.
    Stopped { sample: i64 },
    /// A 100 ms loudness block of the master (mean square).
    Hop(f64),
}

pub struct Rt {
    pub rate: f32,
    /// Rendering offline (told to the plugins).
    pub offline: bool,
    prog: Option<Box<Program>>,
    slots: Vec<Option<Box<dyn Slot>>>,
    tracks: Vec<Option<Box<TrackRt>>>,
    cmds: Rx<Cmd>,
    back: Tx<Back>,
    events: Tx<Event>,
    pub status: Arc<Status>,
    midi: Option<niruio::midi::MidiReader>,
    port_roles: [u8; 64],
    /// Live MIDI of this block for the input track (offsets 0).
    live: Vec<Note>,
    /// Live MIDI of this block for one track each (track id, note).
    live_to: Vec<(u32, Note)>,
    /// Note-offs held back to the next block because their note-on came
    /// in this one (track id, 0 = the input track): a tap shorter than a
    /// block still sounds, as it does with sample-accurate timing.
    live_defer: Vec<(u32, Note)>,
    input_track: u32,
    pos: i64,
    playing: bool,
    rec: Option<Box<RecordSet>>,
    rec_looping: bool,
    rec_started: bool,
    live_rec: Option<Box<RecordSet>>,
    live_mode: bool,
    live_next: i64,
    live_at: i64,
    /// A crossfade after a Live jump: the old position, frames left, all.
    xfade: Option<(i64, usize, usize)>,
    touched: Vec<(usize, usize)>,
    limiter: Limiter,
    tp: TruePeak,
    loud: Loudness,
    click: Click,
    click_buf: Vec<f32>,
    master_trim: f32,
    click_trim: f32,
    mgl: f32,
    panic: bool,
    nudge: i64,
    /// HEAT on the summing bus, and COMPARE.
    heat_bus: super::heat::HeatStage,
    heat_compare: bool,
    preview: Option<Box<niruaudio::preview::Clip>>,
    preview_at: usize,
    /// The device outputs' gain, where it goes and by how much a frame.
    out_gain: f32,
    out_to: f32,
    out_step: f32,
    /// Mix A/B: the reference, whether it is heard, its gain (target and
    /// smoothed) and the crossfade between the mix (0) and it (1).
    reference: Option<Box<RefClip>>,
    ref_on: bool,
    ref_gain: f32,
    ref_g: f32,
    ref_x: f32,
}

/// Stereo buffers of `BLOCK` frames for the device side.
pub type Outs<'a> = [&'a mut [f32]; 4];

impl Rt {
    pub fn new(
        rate: f32,
        cmds: Rx<Cmd>,
        back: Tx<Back>,
        events: Tx<Event>,
        status: Arc<Status>,
        midi: Option<niruio::midi::MidiReader>,
    ) -> Rt {
        Rt {
            rate,
            offline: false,
            prog: None,
            slots: (0..MAX_SLOTS).map(|_| None).collect(),
            tracks: (0..MAX_TRACKS).map(|_| None).collect(),
            cmds,
            back,
            events,
            status,
            midi,
            port_roles: [0; 64],
            live: Vec::with_capacity(512),
            live_to: Vec::with_capacity(256),
            live_defer: Vec::with_capacity(256),
            input_track: 0,
            pos: 0,
            playing: false,
            rec: None,
            rec_looping: false,
            rec_started: false,
            live_rec: None,
            live_mode: false,
            live_next: -1,
            live_at: -1,
            xfade: None,
            touched: Vec::with_capacity(256),
            limiter: Limiter::new(rate),
            tp: TruePeak::new(),
            loud: Loudness::new(rate),
            click: Click::new(rate),
            click_buf: vec![0.0; BLOCK],
            master_trim: 1.0,
            click_trim: 1.0,
            mgl: -1.0,
            panic: false,
            nudge: 0,
            heat_bus: super::heat::HeatStage::new(rate, 1, true),
            heat_compare: false,
            preview: None,
            preview_at: 0,
            out_gain: 1.0,
            out_to: 1.0,
            out_step: 0.0,
            reference: None,
            ref_on: false,
            ref_gain: 1.0,
            ref_g: 1.0,
            ref_x: 0.0,
        }
    }

    /// The output's delay (the master limiter's look-ahead).
    pub fn latency(&self) -> usize {
        self.limiter.latency()
    }

    fn give_back(&mut self, b: Back) {
        // The garbage queue is large; if it is ever full the value is
        // leaked rather than freed here.
        if let Err(b) = self.back.push(b) {
            std::mem::forget(b);
        }
    }

    fn event(&mut self, e: Event) {
        let _ = self.events.push(e);
    }

    /// Every instrument ends its notes at its next block.
    fn flush_notes(&mut self) {
        for t in self.tracks.iter_mut().flatten() {
            t.flush = true;
            t.chase = true;
        }
    }

    fn jump(&mut self, to: i64) {
        if to != self.pos {
            self.pos = to;
            self.flush_notes();
        }
    }

    fn commands(&mut self) {
        while let Some(c) = self.cmds.pop() {
            match c {
                Cmd::Program(p) => {
                    self.status.program.store(p.serial, Ordering::Release);
                    if let Some(old) = self.prog.replace(p) {
                        self.give_back(Back::Program(old));
                    }
                }
                Cmd::Slot(i, s) => {
                    if let Some(old) = self.slots.get_mut(i).and_then(|x| x.replace(s)) {
                        self.give_back(Back::Slot(old));
                    }
                }
                Cmd::DropSlot(i) => {
                    if let Some(old) = self.slots.get_mut(i).and_then(|x| x.take()) {
                        self.give_back(Back::Slot(old));
                    }
                }
                Cmd::Track(i, t) => {
                    if let Some(old) = self.tracks.get_mut(i).and_then(|x| x.replace(t)) {
                        self.give_back(Back::Track(old));
                    }
                }
                Cmd::DropTrack(i) => {
                    if let Some(old) = self.tracks.get_mut(i).and_then(|x| x.take()) {
                        self.give_back(Back::Track(old));
                    }
                }
                Cmd::Play => {
                    if !self.playing {
                        self.playing = true;
                        self.flush_notes();
                    }
                }
                Cmd::Stop => self.stop(),
                Cmd::Locate(s) => {
                    self.jump(s);
                    self.live_next = -1;
                    self.live_at = -1;
                }
                Cmd::Record(r, looping) => {
                    if let Some(old) = self.rec.take() {
                        self.give_back(Back::Record(old));
                    }
                    let count = self.count_in_samples(r.start);
                    self.jump(r.start - count);
                    self.status.counting_in.store(count > 0, Ordering::Relaxed);
                    self.rec = Some(r);
                    self.rec_looping = looping;
                    self.rec_started = false;
                    self.playing = true;
                    self.status.recording.store(true, Ordering::Relaxed);
                }
                Cmd::StopRecord => self.stop_record(),
                Cmd::LiveMode(on) => {
                    self.live_mode = on;
                    self.live_next = -1;
                    self.live_at = -1;
                }
                Cmd::LiveGo(i) => self.live_go(i),
                Cmd::LiveRecord(r) => {
                    if let Some(old) = self.live_rec.replace(r) {
                        self.give_back(Back::Record(old));
                    }
                    self.status.live_recording.store(true, Ordering::Relaxed);
                }
                Cmd::LiveRecordStop => {
                    if let Some(old) = self.live_rec.take() {
                        self.give_back(Back::Record(old));
                    }
                    self.status.live_recording.store(false, Ordering::Relaxed);
                }
                Cmd::InputTrack(id) => self.input_track = id,
                Cmd::Midi(d) => {
                    if let Some(n) = Note::from_midi(0, d) {
                        self.push_live(0, n);
                    }
                    let (sample, playing) = (self.pos, self.playing);
                    self.event(Event::Midi {
                        data: d,
                        sample,
                        playing,
                        port: u16::MAX,
                        time_ns: 0,
                    });
                }
                Cmd::MidiTo(track, d) => {
                    if let Some(n) = Note::from_midi(0, d) {
                        self.push_live(track.max(1), n);
                    }
                    let (sample, playing) = (self.pos, self.playing);
                    self.event(Event::Midi {
                        data: d,
                        sample,
                        playing,
                        port: u16::MAX,
                        time_ns: 0,
                    });
                }
                Cmd::PortRoles(r) => self.port_roles = *r,
                Cmd::Touch(s, p, on) => {
                    if on {
                        if !self.touched.contains(&(s, p))
                            && self.touched.len() < self.touched.capacity()
                        {
                            self.touched.push((s, p));
                        }
                    } else {
                        self.touched.retain(|x| *x != (s, p));
                    }
                }
                Cmd::Panic => self.panic = true,
                Cmd::Trims(m, c) => {
                    self.master_trim = m;
                    self.click_trim = c;
                }
                Cmd::Nudge(n) => self.nudge += n,
                Cmd::HeatCompare(on) => self.heat_compare = on,
                Cmd::Reference(p) => {
                    if let Some(old) = std::mem::replace(&mut self.reference, p) {
                        self.give_back(Back::Reference(old));
                    }
                    self.ref_x = 0.0;
                    self.ref_g = self.ref_gain;
                }
                Cmd::RefListen(on) => self.ref_on = on,
                Cmd::RefGain(g) => self.ref_gain = g,
                Cmd::Preview(p) => {
                    if let Some(old) = std::mem::replace(&mut self.preview, p) {
                        self.give_back(Back::Preview(old));
                    }
                    self.preview_at = 0;
                }
                Cmd::OutGain { gain, frames } => {
                    self.out_to = gain.clamp(0.0, 1.0);
                    self.out_step = (self.out_to - self.out_gain).abs() / frames.max(1) as f32;
                    if self.out_to > 0.0 {
                        self.status.out_silent.store(false, Ordering::Relaxed);
                    }
                }
            }
        }
    }

    fn count_in_samples(&self, start: i64) -> i64 {
        let Some(p) = self.prog.as_ref() else {
            return 0;
        };
        if p.count_in == 0 || p.tempo.free {
            return 0;
        }
        let beat = p.tempo.sample_to_beat(start.max(0) as f64);
        let bars = p.count_in as f64 * p.tempo.bar_len(beat);
        let from = (beat - bars).max(-bars);
        // Before beat 0 the first tempo continues.
        let spb = p.tempo.samples_per_beat(0.0);
        let s = if from < 0.0 {
            from * spb
        } else {
            p.tempo.beat_to_sample(from)
        };
        start - s.round() as i64
    }

    fn stop(&mut self) {
        if self.playing {
            self.playing = false;
            self.flush_notes();
            let s = self.pos;
            self.event(Event::Stopped { sample: s });
        }
        self.stop_record();
        self.status.counting_in.store(false, Ordering::Relaxed);
        self.live_next = -1;
        self.live_at = -1;
        self.xfade = None;
    }

    fn stop_record(&mut self) {
        if let Some(r) = self.rec.take() {
            self.give_back(Back::Record(r));
        }
        self.status.recording.store(false, Ordering::Relaxed);
    }

    fn part_at(&self, s: i64) -> i64 {
        let Some(p) = self.prog.as_ref() else {
            return -1;
        };
        p.parts
            .iter()
            .position(|q| s >= q.start && s < q.end)
            .map(|i| i as i64)
            .unwrap_or(-1)
    }

    fn live_go(&mut self, target: i64) {
        let Some(p) = self.prog.as_ref() else { return };
        if p.parts.is_empty() {
            return;
        }
        let cur = self.part_at(self.pos);
        let next = if target >= 0 {
            target.min(p.parts.len() as i64 - 1)
        } else if target == -2 {
            (cur - 1).max(0)
        } else {
            (cur + 1).min(p.parts.len() as i64 - 1)
        };
        if !self.playing {
            // Stopped: go there at once.
            let s = p.parts[next as usize].start;
            self.jump(s);
            self.live_next = -1;
            self.live_at = -1;
            return;
        }
        let rule = if cur >= 0 {
            p.parts[cur as usize].change
        } else {
            Change::Now
        };
        let at = match rule {
            Change::Now => self.pos,
            Change::End if cur >= 0 => p.parts[cur as usize].end,
            _ => {
                let b = p.tempo.sample_to_beat(self.pos.max(0) as f64);
                let nb = p.tempo.next_bar_line(b + 1e-6);
                p.tempo.beat_to_sample(nb).round() as i64
            }
        };
        self.live_next = next;
        self.live_at = at;
    }

    /// Render one device block. `inputs` are the device's input channels
    /// (any count, each at least as long as the outputs); `outs` main L,
    /// main R, cue L, cue R.
    pub fn process(&mut self, inputs: &[&[f32]], mut outs: Outs) {
        let t0 = mono_ns();
        let _guard = niruaudio::dsp::DenormalGuard::new();
        self.undefer_live();
        self.commands();
        self.status.set_clock(self.pos, t0 as i64);
        let n = outs[0].len();
        for o in outs.iter_mut() {
            o.fill(0.0);
        }
        self.read_midi();
        let [o0, o1, o2, o3] = outs;
        let mut done = 0;
        while done < n {
            let mut len = (n - done).min(BLOCK);
            len = self.limit_len(len);
            let ins: [&[f32]; MAX_INPUTS] = std::array::from_fn(|c| {
                inputs
                    .get(c)
                    .map(|s| &s[done.min(s.len())..(done + len).min(s.len())])
                    .unwrap_or(&[])
            });
            self.run(
                &ins[..inputs.len().min(MAX_INPUTS)],
                &mut o0[done..done + len],
                &mut o1[done..done + len],
                &mut o2[done..done + len],
                &mut o3[done..done + len],
            );
            self.live.clear();
            self.live_to.clear();
            done += len;
        }
        if self.out_gain != 1.0 || self.out_to != 1.0 {
            self.out_ramp(&mut [o0, o1, o2, o3]);
        }
        if self.nudge != 0 && self.playing {
            self.pos += self.nudge;
            self.nudge = 0;
        }
        self.status.pos.store(self.pos, Ordering::Relaxed);
        self.status.playing.store(self.playing, Ordering::Relaxed);
        self.status.blocks.fetch_add(1, Ordering::Relaxed);
        let spent = mono_ns().saturating_sub(t0) as f32;
        let avail = n as f32 / self.rate * 1e9;
        let load = self.status.load.get();
        self.status.load.set(load + (spent / avail - load) * 0.1);
        self.status.load_peak.raise(spent / avail);
    }

    /// The device outputs follow `out_gain` towards `out_to`.
    fn out_ramp(&mut self, outs: &mut [&mut [f32]; 4]) {
        let n = outs[0].len();
        for k in 0..n {
            if self.out_gain < self.out_to {
                self.out_gain = (self.out_gain + self.out_step).min(self.out_to);
            } else if self.out_gain > self.out_to {
                self.out_gain = (self.out_gain - self.out_step).max(self.out_to);
            }
            let g = self.out_gain;
            for o in outs.iter_mut() {
                if let Some(x) = o.get_mut(k) {
                    *x *= g;
                }
            }
        }
        if self.out_gain <= 0.0 && self.out_to <= 0.0 {
            self.status.out_silent.store(true, Ordering::Relaxed);
        }
    }

    /// How long the next slice may be: it ends at loop ends, part changes
    /// and the start of recording.
    fn limit_len(&mut self, len: usize) -> usize {
        if !self.playing {
            return len;
        }
        let mut len = len as i64;
        let pos = self.pos;
        if let Some(p) = self.prog.as_ref() {
            if let Some((_, e)) = p.looping.filter(|_| !self.live_mode) {
                if pos < e && pos + len > e {
                    len = e - pos;
                }
            }
            if self.live_mode {
                if self.live_at >= 0 && pos < self.live_at && pos + len > self.live_at {
                    len = self.live_at - pos;
                }
                if let Some(q) = p.parts.iter().find(|q| pos >= q.start && pos < q.end) {
                    if pos + len > q.end {
                        len = q.end - pos;
                    }
                }
            }
        }
        if let Some(r) = self.rec.as_ref() {
            if !self.rec_started && pos < r.start && pos + len > r.start {
                len = r.start - pos;
            }
        }
        len.max(1) as usize
    }

    /// Queue a live note for this block (`track` 0: the input track).
    /// A note-off whose note-on is in the same block waits for the next
    /// one: every live note has offset 0, and an instrument that handles
    /// on and off at the same instant (NIRUSAMPLE) would never sound.
    fn push_live(&mut self, track: u32, n: Note) {
        if let NoteKind::Off { key, .. } = n.kind {
            let on_here = |m: &Note| {
                m.channel == n.channel && matches!(m.kind, NoteKind::On { key: k, .. } if k == key)
            };
            let pending = if track == 0 {
                self.live.iter().any(on_here)
            } else {
                self.live_to.iter().any(|(t, m)| *t == track && on_here(m))
            };
            if pending {
                if self.live_defer.len() < self.live_defer.capacity() {
                    self.live_defer.push((track, n));
                }
                return;
            }
        }
        if track == 0 {
            if self.live.len() < self.live.capacity() {
                self.live.push(n);
            }
        } else if self.live_to.len() < self.live_to.capacity() {
            self.live_to.push((track, n));
        }
    }

    /// The note-offs held back by `push_live`, at the start of a block.
    fn undefer_live(&mut self) {
        for i in 0..self.live_defer.len() {
            let (t, n) = self.live_defer[i];
            if t == 0 {
                if self.live.len() < self.live.capacity() {
                    self.live.push(n);
                }
            } else if self.live_to.len() < self.live_to.capacity() {
                self.live_to.push((t, n));
            }
        }
        self.live_defer.clear();
    }

    fn read_midi(&mut self) {
        // Taken out for the loop (push_live borrows the whole engine).
        let Some(mut m) = self.midi.take() else {
            return;
        };
        while let Some(e) = m.pop() {
            self.status.midi_in.fetch_add(1, Ordering::Relaxed);
            let data = [e.data[0], e.data[1], e.data[2]];
            let role = self
                .port_roles
                .get(e.port_index as usize)
                .copied()
                .unwrap_or(0);
            if role == 0 {
                if let Some(n) = Note::from_midi(0, data) {
                    self.push_live(0, n);
                }
            }
            let ev = Event::Midi {
                data,
                sample: self.pos,
                playing: self.playing,
                port: e.port_index,
                time_ns: e.time_ns,
            };
            let _ = self.events.push(ev);
        }
        self.midi = Some(m);
    }

    fn run(
        &mut self,
        ins: &[&[f32]],
        ml: &mut [f32],
        mr: &mut [f32],
        cl: &mut [f32],
        cr: &mut [f32],
    ) {
        let len = ml.len();
        let Some(mut prog) = self.prog.take() else {
            if self.playing {
                self.pos += len as i64;
            }
            return;
        };
        let pos = self.pos;
        let counting = self
            .rec
            .as_ref()
            .is_some_and(|r| !self.rec_started && pos < r.start);
        // Pre-roll: the count-in plays the project as well.
        let rolling = self.playing && (!counting || prog.pre_roll);
        if let Some(r) = self.rec.as_ref() {
            if !self.rec_started && pos >= r.start && self.playing {
                self.rec_started = true;
                let s = r.start;
                self.status.counting_in.store(false, Ordering::Relaxed);
                self.event(Event::RecordStarted { sample: s });
            }
        }
        let recording = self.rec_started && self.rec.is_some();
        let beat = prog.tempo.sample_to_beat(pos.max(0) as f64);
        let (num, den) = prog.tempo.meter_at(beat);
        let (bar, _, _) = prog.tempo.bar_of(beat);
        let transport = Transport {
            offline: self.offline,
            playing: rolling,
            tempo: prog.tempo.bpm_at(beat),
            beats: Some(beat),
            tsig: Some((num, den)),
            bar_start: Some(prog.tempo.bar_start(bar)),
        };
        for b in prog.bus_bufs.iter_mut() {
            b[0][..len].fill(0.0);
            b[1][..len].fill(0.0);
        }
        prog.master[0][..len].fill(0.0);
        prog.master[1][..len].fill(0.0);
        let panic = std::mem::take(&mut self.panic);
        let input_by_arm = prog.armed_instruments > 0;
        let xf = self.xfade;
        let (master_vol, ceiling, lim_on) = (prog.master_vol, prog.ceiling, prog.limiter);
        let only = prog.only;
        let (heat, desk) = (prog.heat, prog.desk);
        let heat_on = heat.on();
        let compare = self.heat_compare && !self.offline;
        let Program {
            tracks,
            bus_bufs,
            events,
            notes,
            master,
            master_fx,
            master_lanes,
            ..
        } = &mut *prog;
        for t in tracks.iter() {
            let Some(trt) = self.tracks.get_mut(t.rt).and_then(|x| x.as_deref_mut()) else {
                continue;
            };
            let (l, r) = (&mut trt.l[..len], &mut trt.r[..len]);
            match t.bus {
                Some(b) => {
                    l.copy_from_slice(&bus_bufs[b][0][..len]);
                    r.copy_from_slice(&bus_bufs[b][1][..len]);
                }
                None => {
                    l.fill(0.0);
                    r.fill(0.0);
                }
            }
            // Instruments: notes from the clips and the keyboard.
            if t.kind == TrackKind::Instrument {
                notes.clear();
                if trt.flush || panic {
                    let sound = panic;
                    for ch in 0..16u8 {
                        if trt.held[ch as usize] != 0 || ch == 0 {
                            notes.push(Note {
                                offset: 0,
                                kind: NoteKind::AllOff { sound },
                                channel: ch,
                            });
                        }
                    }
                    trt.held = [0; 16];
                    trt.flush = false;
                }
                if rolling && trt.chase {
                    trt.chase = false;
                    chase(&t.midi, pos, &mut trt.held, notes);
                }
                if rolling {
                    let from = t.midi.partition_point(|e| e.0 < pos);
                    for &(s, d) in &t.midi[from..] {
                        if s >= pos + len as i64 {
                            break;
                        }
                        if let Some(n) = Note::from_midi((s - pos) as u32, d) {
                            match n.kind {
                                NoteKind::On { key, .. } => {
                                    trt.held[(d[0] & 15) as usize] |= 1u128 << (key & 127)
                                }
                                NoteKind::Off { key, .. } => {
                                    trt.held[(d[0] & 15) as usize] &= !(1u128 << (key & 127))
                                }
                                _ => {}
                            }
                            if notes.len() < notes.capacity() {
                                notes.push(n);
                            }
                        }
                    }
                }
                let takes_live = if input_by_arm {
                    t.armed
                } else {
                    t.id == self.input_track
                };
                if takes_live {
                    for n in &self.live {
                        if notes.len() < notes.capacity() {
                            notes.push(*n);
                        }
                    }
                }
                for (id, n) in &self.live_to {
                    if *id == t.id && notes.len() < notes.capacity() {
                        notes.push(*n);
                    }
                }
                niruaudio::plugin::sort_events(notes, |n| n.offset);
                for &g in &t.gens {
                    if let Some(s) = self.slots[g].as_deref_mut() {
                        param_events(t, g, pos, len, events, &self.touched, rolling);
                        // A generator passes its audio input through; it
                        // runs on the track buffer (silence so far).
                        s.process(l, r, notes, transport, events);
                        let out = s.out_notes();
                        for nt in out {
                            if notes.len() < notes.capacity() {
                                notes.push(*nt);
                            }
                        }
                        niruaudio::plugin::sort_events(notes, |n| n.offset);
                    }
                }
                if let Some(i) = t.instrument {
                    if let Some(s) = self.slots[i].as_deref_mut() {
                        param_events(t, i, pos, len, events, &self.touched, rolling);
                        s.process(l, r, notes, transport, events);
                    }
                }
            }
            // Audio: the clips, or the input while monitoring.
            if t.kind == TrackKind::Audio {
                let monitoring = t.monitor;
                if rolling && !(recording && t.armed) {
                    match xf {
                        Some((from, left, total)) => {
                            read_clips(t, pos, l, r, |k| {
                                if k < left {
                                    1.0 - (left - k) as f32 / total as f32
                                } else {
                                    1.0
                                }
                            });
                            read_clips(t, from, l, r, |k| {
                                if k < left {
                                    (left - k) as f32 / total as f32
                                } else {
                                    0.0
                                }
                            });
                        }
                        None => read_clips(t, pos, l, r, |_| 1.0),
                    }
                }
                if let Some((a, b)) = t.input {
                    let (ia, ib) = (
                        ins.get(a).copied().unwrap_or(&[]),
                        ins.get(b).copied().unwrap_or(&[]),
                    );
                    let mut ipk = 0.0f32;
                    for k in 0..len {
                        let x = ia.get(k).copied().unwrap_or(0.0);
                        let y = ib.get(k).copied().unwrap_or(0.0);
                        ipk = ipk.max(x.abs()).max(y.abs());
                        if monitoring {
                            l[k] += x;
                            r[k] += y;
                        }
                    }
                    self.status.peaks[t.meter.min(MAX_TRACKS - 1)][2].raise(ipk);
                    if recording && t.armed {
                        if let Some(rec) = self.rec.as_mut() {
                            for (id, tap) in rec.inputs.iter_mut() {
                                if *id == t.id {
                                    if t.mono {
                                        tap.push(
                                            &ia[..len.min(ia.len())],
                                            &ia[..len.min(ia.len())],
                                        );
                                    } else {
                                        let m = len.min(ia.len()).min(ib.len());
                                        tap.push(&ia[..m], &ib[..m]);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if t.trim != 1.0 {
                for k in 0..len {
                    l[k] *= t.trim;
                    r[k] *= t.trim;
                }
            }
            // HEAT: the channel's preamp and transformer, before its
            // effects (busses are summing amps: the master's stage).
            if heat_on && t.bus.is_none() {
                trt.heat.process(&heat, desk, l, r, compare, false);
            }
            for &f in &t.fx {
                if let Some(s) = self.slots[f].as_deref_mut() {
                    param_events(t, f, pos, len, events, &self.touched, rolling);
                    s.process(l, r, &[], transport, events);
                }
            }
            // Plugin delay compensation.
            if t.delay > 0 {
                let d = t.delay.min(MAX_DELAY - 1);
                for k in 0..len {
                    let w = trt.dpos;
                    let rd = (w + MAX_DELAY - d) % MAX_DELAY;
                    trt.dl[w] = l[k];
                    trt.dr[w] = r[k];
                    l[k] = trt.dl[rd];
                    r[k] = trt.dr[rd];
                    trt.dpos = (w + 1) % MAX_DELAY;
                }
            }
            // Fader and pan (automation, ramped across the slice).
            let lane = |target: PTarget, at: i64, dflt: f32| -> f32 {
                t.lanes
                    .iter()
                    .find(|x| x.target == target)
                    .map(|x| x.at(at))
                    .unwrap_or(dflt)
            };
            let auto = rolling;
            let vol = if auto {
                lane(PTarget::Volume, pos, t.vol)
            } else {
                t.vol
            };
            let pan = if auto {
                lane(PTarget::Pan, pos, t.pan)
            } else {
                t.pan
            };
            for (k, &(b, g, pre)) in t.sends.iter().enumerate() {
                if pre && t.audible {
                    let g = if auto {
                        lane(PTarget::Send(k), pos, g)
                    } else {
                        g
                    };
                    let (bl, br) = bus_pair(bus_bufs, b);
                    for i in 0..len {
                        bl[i] += l[i] * g;
                        br[i] += r[i] * g;
                    }
                }
            }
            let sign = if t.phase { -1.0 } else { 1.0 };
            let audible = if t.audible { 1.0 } else { 0.0 };
            let vlane = t.lanes.iter().find(|x| x.target == PTarget::Volume && auto);
            let plane = t.lanes.iter().find(|x| x.target == PTarget::Pan && auto);
            let mut pk = [0.0f32; 2];
            let (tl, tr);
            if vlane.is_some() || plane.is_some() {
                // Automation: exact per sample (the same at any block size).
                let (mut a, mut b) = (0.0, 0.0);
                for k in 0..len {
                    let s = pos + k as i64;
                    let v = vlane.map(|x| x.at(s)).unwrap_or(t.vol);
                    let p = plane.map(|x| x.at(s)).unwrap_or(t.pan);
                    let (pl, pr) = if t.mono { pan_mono(p) } else { pan_stereo(p) };
                    a = v * pl * sign * audible;
                    b = v * pr * sign * audible;
                    if t.mono {
                        let m = l[k];
                        l[k] = m * a;
                        r[k] = m * b;
                    } else {
                        l[k] *= a;
                        r[k] *= b;
                    }
                    pk[0] = pk[0].max(l[k].abs());
                    pk[1] = pk[1].max(r[k].abs());
                }
                tl = a;
                tr = b;
            } else {
                let (pl, pr) = if t.mono {
                    pan_mono(pan)
                } else {
                    pan_stereo(pan)
                };
                tl = vol * pl * sign * audible;
                tr = vol * pr * sign * audible;
                let (sl, sr) = if trt.gl < 0.0 {
                    (tl, tr)
                } else {
                    (trt.gl, trt.gr)
                };
                let inv = 1.0 / len as f32;
                for k in 0..len {
                    let f = (k + 1) as f32 * inv;
                    let a = sl + (tl - sl) * f;
                    let b = sr + (tr - sr) * f;
                    if t.mono {
                        let m = l[k];
                        l[k] = m * a;
                        r[k] = m * b;
                    } else {
                        l[k] *= a;
                        r[k] *= b;
                    }
                    pk[0] = pk[0].max(l[k].abs());
                    pk[1] = pk[1].max(r[k].abs());
                }
            }
            trt.gl = tl;
            trt.gr = tr;
            let m = &self.status.peaks[t.meter.min(MAX_TRACKS - 1)];
            m[0].raise(pk[0]);
            m[1].raise(pk[1]);
            for (k, &(b, g, pre)) in t.sends.iter().enumerate() {
                if !pre {
                    let g = if auto {
                        lane(PTarget::Send(k), pos, g)
                    } else {
                        g
                    };
                    let (bl, br) = bus_pair(bus_bufs, b);
                    for i in 0..len {
                        bl[i] += l[i] * g;
                        br[i] += r[i] * g;
                    }
                }
            }
            // A stem render (`Program::only`): only that track reaches
            // the master, always directly; the others feed busses only.
            let (dl, dr, to_main) = match t.out {
                Some(b) if Some(b) != t.bus && only != Some(t.id) => {
                    let (a, c) = bus_pair(bus_bufs, b);
                    (&mut a[..len], &mut c[..len], true)
                }
                _ => {
                    let [a, c] = master;
                    (&mut a[..len], &mut c[..len], only.is_none_or(|o| o == t.id))
                }
            };
            if to_main {
                for i in 0..len {
                    dl[i] += l[i];
                    dr[i] += r[i];
                }
            }
            if let Some(lr) = self.live_rec.as_mut() {
                for (id, tap) in lr.outputs.iter_mut() {
                    if *id == t.id {
                        tap.push(l, r);
                    }
                }
            }
        }
        // The master.
        let [mlb, mrb] = master;
        let (mlb, mrb) = (&mut mlb[..len], &mut mrb[..len]);
        if heat_on {
            self.heat_bus
                .process(&heat, desk, mlb, mrb, compare, heat.crosstalk);
        }
        for &f in master_fx.iter() {
            if let Some(s) = self.slots[f].as_deref_mut() {
                events.clear();
                for lane in master_lanes.iter() {
                    if let PTarget::Param(sl, pi) = lane.target {
                        if sl == f && rolling && !self.touched.contains(&(sl, pi)) {
                            push_steps(events, pi, pos, len, |s| lane.at(s));
                        }
                    }
                }
                niruaudio::plugin::sort_events(events, |e| e.0);
                s.process(mlb, mrb, &[], transport, events);
            }
        }
        let mv = if rolling {
            master_lanes
                .iter()
                .find(|l| l.target == PTarget::Volume)
                .map(|l| l.at(pos))
                .unwrap_or(master_vol)
        } else {
            master_vol
        } * self.master_trim;
        let start = if self.mgl < 0.0 { mv } else { self.mgl };
        let inv = 1.0 / len as f32;
        for k in 0..len {
            let g = start + (mv - start) * (k + 1) as f32 * inv;
            mlb[k] *= g;
            mrb[k] *= g;
        }
        self.mgl = mv;
        self.limiter.process(mlb, mrb, ceiling, lim_on);
        self.tp.process(mlb, mrb);
        self.loud.process(mlb, mrb);
        if let Some(h) = self.loud.new_hop.take() {
            if rolling {
                let _ = self.events.push(Event::Hop(h));
            }
        }
        let mut pk = [0.0f32; 2];
        for k in 0..len {
            pk[0] = pk[0].max(mlb[k].abs());
            pk[1] = pk[1].max(mrb[k].abs());
        }
        self.status.master_peak[0].raise(pk[0]);
        self.status.master_peak[1].raise(pk[1]);
        self.status.true_peak.raise(self.tp.peak);
        self.tp.peak = 0.0;
        self.status.momentary.set(self.loud.momentary);
        self.status.short.set(self.loud.short);
        self.status.reduction.set(self.limiter.reduction_db);
        if let Some(lr) = self.live_rec.as_mut() {
            if let Some(tap) = lr.master.as_mut() {
                tap.push(mlb, mrb);
            }
            lr.frames += len as u64;
        }
        ml.copy_from_slice(mlb);
        mr.copy_from_slice(mrb);
        // Mix A/B: the reference at the song position instead of the mix
        // (after the meters and the Live recording, never offline).
        if !self.offline && (self.ref_on || self.ref_x > 0.0) {
            match self.reference.as_deref() {
                Some(rf) => {
                    let step = 1.0 / (0.02 * self.rate);
                    let gs = 1.0 - (-1.0 / (0.05 * self.rate)).exp();
                    let target = if self.ref_on { 1.0 } else { 0.0 };
                    for k in 0..len {
                        self.ref_x = if self.ref_x < target {
                            (self.ref_x + step).min(1.0)
                        } else {
                            (self.ref_x - step).max(0.0)
                        };
                        self.ref_g += (self.ref_gain - self.ref_g) * gs;
                        let i = pos + k as i64;
                        let (a, b) = if rolling && i >= 0 && (i as usize) < rf.l.len() {
                            (rf.l[i as usize], rf.r[i as usize])
                        } else {
                            (0.0, 0.0)
                        };
                        let (x, g) = (self.ref_x, self.ref_g);
                        ml[k] = ml[k] * (1.0 - x) + a * g * x;
                        mr[k] = mr[k] * (1.0 - x) + b * g * x;
                        pk[0] = pk[0].max(ml[k].abs());
                        pk[1] = pk[1].max(mr[k].abs());
                    }
                    // The master's meter shows what is heard (the
                    // loudness meters keep measuring the mix to match).
                    self.status.master_peak[0].raise(pk[0]);
                    self.status.master_peak[1].raise(pk[1]);
                }
                None => self.ref_x = 0.0,
            }
        }
        // The click.
        let click = &mut self.click_buf[..len];
        click.fill(0.0);
        if self.playing && (prog.click_on || counting) && !prog.tempo.free {
            let g = prog.click_gain * self.click_trim;
            for (k, c) in click.iter_mut().enumerate() {
                let s = pos + k as i64;
                let b = click_beat(&prog, s);
                if let Some(accent) = b {
                    self.click.trigger(accent);
                }
                *c = self.click.next() * g;
            }
        } else {
            for c in click.iter_mut() {
                *c = self.click.next() * prog.click_gain;
            }
        }
        let (to_main, to_cue) = match prog.click_out {
            ClickOut::Main => (true, false),
            ClickOut::Cue => (false, true),
            ClickOut::Both => (true, true),
        };
        for k in 0..len {
            cl[k] = ml[k];
            cr[k] = mr[k];
            if to_main {
                ml[k] += click[k];
                mr[k] += click[k];
            }
            if to_cue {
                cl[k] += click[k];
                cr[k] += click[k];
            }
        }
        // A file heard from the sample panel: after everything.
        if let Some(pv) = self.preview.as_ref() {
            let at = self.preview_at;
            let n = len.min(pv.l.len().saturating_sub(at));
            let mut pk = [0.0f32; 2];
            for k in 0..n {
                let (a, b) = (pv.l[at + k], pv.r[at + k]);
                ml[k] += a;
                mr[k] += b;
                cl[k] += a;
                cr[k] += b;
                pk[0] = pk[0].max(ml[k].abs());
                pk[1] = pk[1].max(mr[k].abs());
            }
            // The master's meter shows what is heard.
            self.status.master_peak[0].raise(pk[0]);
            self.status.master_peak[1].raise(pk[1]);
            self.preview_at += n;
            if self.preview_at >= pv.l.len() {
                if let Some(old) = self.preview.take() {
                    self.give_back(Back::Preview(old));
                }
            }
        }
        if recording {
            if let Some(r) = self.rec.as_mut() {
                r.frames += len as u64;
            }
        }
        // Move on.
        if let Some((from, left, total)) = self.xfade {
            self.xfade = if left > len {
                Some((from + len as i64, left - len, total))
            } else {
                None
            };
        }
        let mut next = if self.playing { pos + len as i64 } else { pos };
        if self.playing {
            if let Some((s, e)) = prog.looping.filter(|_| !self.live_mode) {
                if pos < e && next >= e {
                    next = s;
                    self.flush_notes();
                    if recording && self.rec_looping {
                        let f = self.rec.as_ref().map(|r| r.frames).unwrap_or(0);
                        self.event(Event::Looped { frames: f });
                    }
                }
            }
            if self.live_mode {
                if self.live_at >= 0 && next >= self.live_at {
                    let to = self.live_next.max(0) as usize;
                    if let Some(q) = prog.parts.get(to) {
                        if q.fade > 0 {
                            self.xfade = Some((next, q.fade, q.fade));
                        }
                        next = q.start;
                        self.flush_notes();
                        self.event(Event::Part { index: to as i64 });
                    }
                    self.live_at = -1;
                    self.live_next = -1;
                } else if let Some(q) = prog.parts.iter().find(|q| pos >= q.start && pos < q.end) {
                    if next >= q.end && q.hold {
                        next = q.start;
                        self.flush_notes();
                    }
                }
            }
        }
        self.pos = next;
        let part = prog
            .parts
            .iter()
            .position(|q| next >= q.start && next < q.end)
            .map(|i| i as i64)
            .unwrap_or(-1);
        self.status.live_part.store(part, Ordering::Relaxed);
        self.status
            .live_next
            .store(self.live_next, Ordering::Relaxed);
        self.status.live_at.store(self.live_at, Ordering::Relaxed);
        self.prog = Some(prog);
    }
}

/// Whether a count of the meter starts at sample `s` (Some(accent)).
fn click_beat(p: &Program, s: i64) -> Option<bool> {
    let spb0 = p.tempo.samples_per_beat(0.0);
    if s < 0 {
        // Count-in before the start: the first tempo and meter.
        let count = 4.0 / p.tempo.meter_at(0.0).1 as f64;
        let step = (spb0 * count).round() as i64;
        if step > 0 && (-s) % step == 0 {
            let n = (-s) / step;
            let per_bar = p.tempo.meter_at(0.0).0 as i64;
            return Some(n % per_bar == 0);
        }
        return None;
    }
    let b0 = p.tempo.sample_to_beat(s as f64);
    let b1 = p.tempo.sample_to_beat(s as f64 + 1.0);
    let (bar0, c0, _) = p.tempo.bar_of(b0);
    let (bar1, c1, f1) = p.tempo.bar_of(b1);
    if s == 0 {
        return Some(true);
    }
    if (bar1, c1) != (bar0, c0) && f1 < 0.5 {
        Some(c1 == 0)
    } else {
        None
    }
}

/// The two halves of bus buffer `b`.
fn bus_pair(b: &mut [[Vec<f32>; 2]], i: usize) -> (&mut [f32], &mut [f32]) {
    let [l, r] = &mut b[i];
    (l, r)
}

/// Read a track's audio clips at `pos` into `l`, `r` with gain `g(k)`.
fn read_clips(
    t: &super::program::PTrack,
    pos: i64,
    l: &mut [f32],
    r: &mut [f32],
    g: impl Fn(usize) -> f32,
) {
    let len = l.len() as i64;
    for c in &t.audio {
        if c.start >= pos + len || c.end() <= pos {
            continue;
        }
        let a = (c.start - pos).max(0) as usize;
        let b = ((c.end() - pos).min(len)) as usize;
        let stereo = c.media.channels > 1;
        for k in a..b {
            let f = (pos + k as i64 - c.start) as u64;
            let e = c.env(f) * g(k);
            let src = c.src + f;
            let x = c.media.sample(src, 0);
            l[k] += x * e;
            r[k] += if stereo { c.media.sample(src, 1) } else { x } * e;
        }
    }
}

/// The notes and controllers the clip events before `pos` leave on, as
/// events at offset 0 into `notes` (controllers first); `held` learns the
/// keys. Allocation-free (state on the stack).
fn chase(midi: &[(i64, [u8; 3])], pos: i64, held: &mut [u128; 16], notes: &mut Vec<Note>) {
    let upto = midi.partition_point(|e| e.0 < pos);
    if upto == 0 {
        return;
    }
    let mut on = [0u128; 16];
    let mut vel = [[0u8; 128]; 16];
    let mut cc = [0u128; 16];
    let mut cc_val = [[0u8; 128]; 16];
    let mut bend = [None::<[u8; 2]>; 16];
    for &(_, d) in &midi[..upto] {
        let ch = (d[0] & 15) as usize;
        let k = (d[1] & 127) as usize;
        match d[0] & 0xf0 {
            0x90 if d[2] > 0 => {
                on[ch] |= 1u128 << k;
                vel[ch][k] = d[2];
            }
            0x80 | 0x90 => on[ch] &= !(1u128 << k),
            0xb0 if k < 120 => {
                cc[ch] |= 1u128 << k;
                cc_val[ch][k] = d[2];
            }
            0xe0 => bend[ch] = Some([d[1], d[2]]),
            _ => {}
        }
    }
    let mut push = |d: [u8; 3]| {
        if let Some(n) = Note::from_midi(0, d) {
            if notes.len() < notes.capacity() {
                notes.push(n);
            }
        }
    };
    for ch in 0..16u8 {
        let c = ch as usize;
        for k in 0..128u8 {
            if cc[c] >> k & 1 == 1 {
                push([0xb0 | ch, k, cc_val[c][k as usize]]);
            }
        }
        if let Some([a, b]) = bend[c] {
            push([0xe0 | ch, a, b]);
        }
        for k in 0..128u8 {
            if on[c] >> k & 1 == 1 {
                push([0x90 | ch, k, vel[c][k as usize]]);
                held[c] |= 1u128 << k;
            }
        }
    }
}

/// The parameter automation of slot `slot` for this slice into `events`.
fn param_events(
    t: &super::program::PTrack,
    slot: usize,
    pos: i64,
    len: usize,
    events: &mut Vec<(usize, usize, f32)>,
    touched: &[(usize, usize)],
    rolling: bool,
) {
    events.clear();
    if !rolling {
        return;
    }
    for lane in &t.lanes {
        if let PTarget::Param(s, p) = lane.target {
            if s != slot || touched.contains(&(s, p)) {
                continue;
            }
            push_steps(events, p, pos, len, |s| lane.at(s));
        }
    }
    niruaudio::plugin::sort_events(events, |e| e.0);
}

/// Parameter values at the slice start and at every multiple of
/// `AUTO_STEP` samples (absolute), so a render does not depend on the
/// block size.
fn push_steps(
    events: &mut Vec<(usize, usize, f32)>,
    param: usize,
    pos: i64,
    len: usize,
    at: impl Fn(i64) -> f32,
) {
    let step = AUTO_STEP as i64;
    let mut k = 0usize;
    while k < len {
        if events.len() < events.capacity() {
            events.push((k, param, at(pos + k as i64)));
        }
        let s = pos + k as i64;
        let next = (s.div_euclid(step) + 1) * step;
        k += (next - s) as usize;
    }
}

/// CLOCK_MONOTONIC in nanoseconds.
pub fn mono_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid out-pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}
