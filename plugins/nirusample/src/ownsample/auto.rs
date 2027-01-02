//! MIDI autosampling of hardware (a synth, an MPC, a drum machine): pick
//! a MIDI output and the audio input it comes back on, the note range and
//! step, the velocities, how long each note is held and how long its
//! release rings. The sampler plays every note itself while recording,
//! cuts the recording by its own schedule and processes it as any
//! session (trim, tails, level, pitch names, loops).
//!
//! Timing follows the recording, not the wall clock: a note is sent when
//! the recording has reached its frame, so the only offset left is the
//! round trip (MIDI to the synth, the synth's own delay, the audio
//! input). It is measured from the recording itself: each note's attack
//! is looked for in the 500 ms after it was sent, and the median of those
//! delays is the latency every cut is moved by.
use super::{Cell, Hit, Kind, Plan, Session};

/// The longest round trip looked for (seconds).
pub const MAX_LATENCY_S: f32 = 0.5;

/// What to play.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoPlan {
    pub name: String,
    pub lo: u8,
    pub hi: u8,
    pub step: u8,
    /// Velocities, softest first (each is a layer).
    pub velocities: Vec<u8>,
    /// Takes of each note and velocity.
    pub rrs: u8,
    /// How long a note is held, and how long its release may ring after.
    pub note_s: f32,
    pub release_s: f32,
    /// MIDI channel 1..16.
    pub channel: u8,
    /// The notes sustain (pads): loops are looked for.
    pub sustains: bool,
}

impl Default for AutoPlan {
    fn default() -> Self {
        AutoPlan {
            name: "MY SYNTH".into(),
            lo: 36,
            hi: 84,
            step: 3,
            velocities: vec![40, 80, 120],
            rrs: 1,
            note_s: 3.0,
            release_s: 2.0,
            channel: 1,
            sustains: false,
        }
    }
}

/// Velocities spread over `n` layers (1..5): 100 for one, else even steps
/// up to 127.
pub fn velocities(n: u8) -> Vec<u8> {
    let n = n.clamp(1, 5) as u32;
    if n == 1 {
        return vec![100];
    }
    (1..=n).map(|k| (127 * k / n).max(1) as u8).collect()
}

impl AutoPlan {
    /// The session plan this makes (PITCHED, one layer per velocity).
    pub fn plan(&self) -> Plan {
        let mut p = Plan::new(Kind::Pitched);
        p.name = self.name.clone();
        p.lo = self.lo;
        p.hi = self.hi;
        p.step = self.step.max(1);
        p.layers = self.velocities.len().clamp(1, 5) as u8;
        p.rrs = self.rrs.clamp(1, 5);
        p.sustains = self.sustains;
        p
    }

    fn velocity(&self, layer: u8) -> u8 {
        self.velocities
            .get(layer as usize - 1)
            .copied()
            .unwrap_or(100)
            .clamp(1, 127)
    }

    /// Frames from one note's start to the next one's.
    pub fn slot(&self, rate: f32) -> usize {
        ((self.note_s.max(0.05) + self.release_s.max(0.05) + MAX_LATENCY_S) * rate) as usize
    }

    /// Seconds the whole run takes.
    pub fn seconds(&self) -> f32 {
        let cells = self.plan().cells().len() as f32;
        0.5 + cells * (self.note_s.max(0.05) + self.release_s.max(0.05) + MAX_LATENCY_S)
    }
}

/// One note of the run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub cell: Cell,
    pub note: u8,
    pub velocity: u8,
    /// Frames from the start of the run.
    pub on: usize,
    pub off: usize,
    /// Where its slot ends (the next note's start).
    pub end: usize,
}

/// Every note in the order of the plan's cells, 0.5 s after the start.
pub fn schedule(ap: &AutoPlan, rate: f32) -> Vec<Step> {
    let plan = ap.plan();
    let rows = plan.rows();
    let slot = ap.slot(rate);
    let lead = (0.5 * rate) as usize;
    plan.cells()
        .into_iter()
        .enumerate()
        .map(|(k, c)| {
            let on = lead + k * slot;
            Step {
                cell: c,
                note: rows[c.row].key,
                velocity: ap.velocity(c.layer),
                on,
                off: on + (ap.note_s.max(0.05) * rate) as usize,
                end: on + slot,
            }
        })
        .collect()
}

/// Where the notes go (the ALSA sequencer, or a test's loopback).
pub trait MidiOut {
    fn send(&mut self, msg: [u8; 3]) -> Result<(), String>;
}

/// A run in progress: call [`Run::tick`] with the frames recorded so far.
pub struct Run {
    pub ap: AutoPlan,
    pub steps: Vec<Step>,
    /// (frame, message), sorted by frame.
    events: Vec<(usize, [u8; 3])>,
    sent: usize,
    pub rate: f32,
    /// Notes on at the moment (to stop them when cancelled).
    held: Vec<u8>,
}

impl Run {
    pub fn new(ap: AutoPlan, rate: f32) -> Run {
        let steps = schedule(&ap, rate);
        let ch = (ap.channel.clamp(1, 16) - 1) & 0x0F;
        let mut events = Vec::with_capacity(steps.len() * 2);
        for s in &steps {
            events.push((s.on, [0x90 | ch, s.note, s.velocity]));
            events.push((s.off, [0x80 | ch, s.note, 0]));
        }
        events.sort_by_key(|e| (e.0, e.1[0] & 0xF0 == 0x90));
        Run {
            ap,
            steps,
            events,
            sent: 0,
            rate,
            held: Vec::new(),
        }
    }

    /// Frames the run records in all.
    pub fn total(&self) -> usize {
        self.steps.last().map(|s| s.end).unwrap_or(0)
    }

    /// Send what is due at `recorded` frames. Returns true when the run
    /// is over (the last note's slot is recorded).
    pub fn tick(&mut self, recorded: usize, out: &mut dyn MidiOut) -> Result<bool, String> {
        while let Some(&(at, msg)) = self.events.get(self.sent) {
            if at > recorded {
                break;
            }
            out.send(msg)?;
            if msg[0] & 0xF0 == 0x90 {
                self.held.push(msg[1]);
            } else {
                self.held.retain(|&n| n != msg[1]);
            }
            self.sent += 1;
        }
        Ok(recorded >= self.total())
    }

    /// The step being played at `recorded` frames (the wizard's "now").
    pub fn current(&self, recorded: usize) -> Option<usize> {
        self.steps.iter().position(|s| recorded < s.end)
    }

    /// Stop: note off for every held note (and all notes off).
    pub fn stop(&mut self, out: &mut dyn MidiOut) {
        let ch = (self.ap.channel.clamp(1, 16) - 1) & 0x0F;
        for n in std::mem::take(&mut self.held) {
            let _ = out.send([0x80 | ch, n, 0]);
        }
        let _ = out.send([0xB0 | ch, 123, 0]);
        self.sent = self.events.len();
    }
}

/// The round trip of each note in a recording `m` (mono, frames from
/// the run's start): the delay from the note's frame to its attack (None
/// where nothing sounded), and the median of them.
pub fn latency(m: &[f32], rate: f32, steps: &[Step]) -> (Vec<Option<usize>>, Option<usize>) {
    let max = (MAX_LATENCY_S * rate) as usize;
    let floor = super::process::noise_floor(m, rate);
    let floor = 10f32.powf((floor + 12.0) / 20.0);
    let each: Vec<Option<usize>> = steps
        .iter()
        .map(|s| {
            let end = (s.on + max).min(m.len()).min(s.end);
            if s.on >= end {
                return None;
            }
            let peak = m[s.on..end].iter().fold(0.0f32, |a, v| a.max(v.abs()));
            let thr = floor.max(peak * 0.02).max(1e-5);
            if peak < thr {
                return None;
            }
            (s.on..end).find(|&i| m[i].abs() >= thr).map(|i| i - s.on)
        })
        .collect();
    let mut d: Vec<usize> = each.iter().flatten().copied().collect();
    if d.is_empty() {
        return (each, None);
    }
    d.sort_unstable();
    let med = d[d.len() / 2];
    (each, Some(med))
}

/// A session from a finished run's recording (`audio`, planar channels
/// from the run's start): every step's cell gets its hit at the note's
/// send plus the measured latency, and each slot is a pass of its own so
/// no tail runs into the next note.
pub fn to_session(
    ap: &AutoPlan,
    steps: &[Step],
    audio: Vec<Vec<f32>>,
    rate: f32,
) -> (Session, usize) {
    let mut s = Session::new(ap.plan(), rate);
    let n = audio.first().map(Vec::len).unwrap_or(0);
    s.audio = audio;
    let m: Vec<f32> = (0..n)
        .map(|i| {
            s.audio
                .iter()
                .map(|c| c[i])
                .fold(0.0f32, |a, v| if v.abs() > a.abs() { v } else { a })
        })
        .collect();
    let (each, lat) = latency(&m, rate, steps);
    let lat = lat.unwrap_or(0);
    let cells = s.cells();
    let guard = (0.01 * rate) as usize;
    for (k, st) in steps.iter().enumerate() {
        // Its own attack when it has one (a note sent a little late is
        // still cut right), else the median round trip.
        let at = (st.on + each[k].unwrap_or(lat)).min(n);
        if at >= n {
            continue;
        }
        if let Some(i) = cells.iter().position(|c| *c == st.cell) {
            let win = (0.05 * rate) as usize;
            s.hits[i] = Some(Hit {
                at,
                peak: s.level_at(at, win),
            });
        }
        s.onsets.push(at);
        // Each note is a pass of its own, from just before its attack.
        if k > 0 {
            s.pass_ends.push(at.saturating_sub(guard));
        }
    }
    s.pass_ends.push(n);
    s.onsets.sort_unstable();
    s.pass_ends.sort_unstable();
    s.pass_ends.dedup();
    s.next = None;
    (s, lat)
}
