//! SAMPLE MY INSTRUMENT (1.19): the owner's own instrument (a shaman
//! drum, a bowed cymbal, a guitar, a hardware synth) recorded zone by
//! zone, layer by layer and take by take, cut, trimmed, levelled and
//! named automatically, and written as a NIRU-INST pack that NIRUSAMPLE
//! MULTI plays at once.
//!
//! * [`Plan`]: what to record: the kind (PERCUSSION zones, PITCHED notes,
//!   DRONE long takes), the velocity layers and the round robins. Its
//!   [`Cell`]s are the grid the wizard fills, in the order it asks.
//! * [`Session`]: the recording and the grid. Audio goes in as it is
//!   recorded ([`Session::feed`]); the onset detector ([`onset`]) finds
//!   each hit and gives it to the cell that is next, so the player only
//!   plays. REDO on a cell makes it the next one again.
//! * [`process`]: every hit becomes a sample: trimmed at the onset with a
//!   short pre-roll, its tail ended at the noise floor with a fade, an
//!   optional gentle denoise, one gain for the whole pack (the layers keep
//!   their dynamics), the pitch named, loops found for long sounds.
//! * [`write`]: the NIRU-INST pack (`NAME_NOTE_vN_rrN.wav`, 24-bit 48 kHz,
//!   `pack.toml`, an SFZ for percussion) in the instrument home.
//! * [`auto`]: MIDI autosampling of hardware: it plays every note and
//!   velocity itself and cuts the recording by its own schedule.
//!
//! The owner's recordings stay on the machine: the raw session is kept in
//! `$XDG_DATA_HOME/nirux-audio/own-instruments/` (NIRUVAULT may sync it to
//! the owner's own server), the pack in the instrument home. Nothing of it
//! is ever part of a repository; the tests make their hits.
pub mod auto;
pub mod keep;
pub mod onset;
pub mod page;
pub mod process;
pub mod write;

#[cfg(test)]
mod tests;

use onset::{Detector, Mode};
use std::path::PathBuf;

/// The longest session recording (frames at the recording rate, 20 min
/// at 48 kHz).
pub const MAX_FRAMES: usize = 48_000 * 60 * 20;

/// What kind of instrument is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    /// Hits on zones of one instrument (a drum's center, edge, rim).
    #[default]
    Percussion,
    /// Notes over a range, each at its own pitch.
    Pitched,
    /// Long takes (drones, textures) with loop points.
    Drone,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Percussion, Kind::Pitched, Kind::Drone];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Percussion => "PERCUSSION",
            Kind::Pitched => "PITCHED",
            Kind::Drone => "DRONE / TEXTURE",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Percussion => "percussion",
            Kind::Pitched => "pitched",
            Kind::Drone => "drone",
        }
    }

    pub fn from_key(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == s.trim())
    }

    /// How hits are found: percussion by their attack, the others as
    /// sounds between silences.
    pub fn mode(self) -> Mode {
        match self {
            Kind::Percussion => Mode::Hits,
            _ => Mode::Notes,
        }
    }
}

/// The zones a percussion plan starts with (any can be renamed or added).
pub const PERC_ZONES: [&str; 5] = ["CENTER", "EDGE", "RIM", "RUB", "MUTED"];
/// The key of the first percussion zone (C2, the first pad of most pad
/// controllers); the next zones follow on the next keys.
pub const PERC_BASE_KEY: u8 = 36;
/// The velocity layers and round robins the wizard offers.
pub const MAX_LAYERS: u8 = 5;
pub const MAX_RRS: u8 = 5;

/// What to record.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The instrument's name (the pack's and its files' name).
    pub name: String,
    pub kind: Kind,
    /// PERCUSSION: the zones, in order.
    pub zones: Vec<String>,
    /// PITCHED and DRONE: the notes from `lo` to `hi` every `step`
    /// semitones.
    pub lo: u8,
    pub hi: u8,
    pub step: u8,
    /// Velocity layers (v1 the softest) and round robins per layer.
    pub layers: u8,
    pub rrs: u8,
    /// PITCHED: the notes sustain (a bowed or blown sound, a pad): loops
    /// are looked for. DRONE always loops.
    pub sustains: bool,
    /// Sort the takes of a zone into layers by their level instead of
    /// the order they were played.
    pub sort_layers: bool,
    /// Gentle noise reduction (NIRUREPAIR's denoise, 10 dB at most).
    pub denoise: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Plan::new(Kind::Percussion)
    }
}

/// A row of the grid: a zone or a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    /// The key it plays on (PITCHED and DRONE: the planned note; the
    /// detected pitch may rename it).
    pub key: u8,
}

/// One cell of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub row: usize,
    /// 1 is the softest.
    pub layer: u8,
    /// 1 is the first take.
    pub rr: u8,
}

/// A velocity layer's word for the wizard.
pub fn layer_word(layer: u8, layers: u8) -> &'static str {
    match (layers, layer) {
        (1, _) => "ONE LEVEL",
        (2, 1) | (3, 1) => "SOFT",
        (2, _) | (3, 3) => "LOUD",
        (3, _) => "MEDIUM",
        (4, 1) | (5, 1) => "SOFTEST",
        (4, 2) | (5, 2) => "SOFT",
        (5, 3) => "MEDIUM",
        (4, 3) | (5, 4) => "LOUD",
        _ => "LOUDEST",
    }
}

/// `C4` is MIDI 60.
pub fn note_name(k: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[(k % 12) as usize], k as i32 / 12 - 1)
}

/// A name fit for the pack's file names: capitals, digits and dashes.
pub fn file_name(name: &str) -> String {
    let mut s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '-'
            }
        })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-').to_string();
    let s: String = s.chars().take(32).collect();
    if s.is_empty() {
        "MYINSTRUMENT".into()
    } else {
        s
    }
}

impl Plan {
    /// The defaults of a kind: percussion three zones, three layers and
    /// three takes; pitched C2 to C5 in minor thirds, three layers, one
    /// take; drone one note, C2 to C4 in fifths, one layer and take.
    pub fn new(kind: Kind) -> Plan {
        let (lo, hi, step, layers, rrs) = match kind {
            Kind::Percussion => (36, 36, 1, 3, 3),
            Kind::Pitched => (36, 72, 3, 3, 1),
            Kind::Drone => (36, 60, 7, 1, 1),
        };
        Plan {
            name: "MY INSTRUMENT".into(),
            kind,
            zones: PERC_ZONES[..3].iter().map(|s| s.to_string()).collect(),
            lo,
            hi,
            step,
            layers,
            rrs,
            sustains: kind == Kind::Drone,
            sort_layers: false,
            denoise: false,
        }
    }

    /// The notes of a PITCHED or DRONE plan.
    pub fn notes(&self) -> Vec<u8> {
        let (lo, hi) = (self.lo.min(self.hi), self.lo.max(self.hi).min(127));
        let step = self.step.max(1) as usize;
        (lo..=hi).step_by(step).collect()
    }

    pub fn rows(&self) -> Vec<Row> {
        match self.kind {
            Kind::Percussion => self
                .zones
                .iter()
                .enumerate()
                .map(|(k, z)| Row {
                    label: z.clone(),
                    key: PERC_BASE_KEY.saturating_add(k as u8).min(127),
                })
                .collect(),
            _ => self
                .notes()
                .into_iter()
                .map(|k| Row {
                    label: note_name(k),
                    key: k,
                })
                .collect(),
        }
    }

    pub fn layers(&self) -> u8 {
        self.layers.clamp(1, MAX_LAYERS)
    }

    pub fn rrs(&self) -> u8 {
        self.rrs.clamp(1, MAX_RRS)
    }

    /// The cells in the order the wizard asks for them: each row, its
    /// layers from soft to loud, each layer's takes.
    pub fn cells(&self) -> Vec<Cell> {
        let mut v = Vec::new();
        for row in 0..self.rows().len() {
            for layer in 1..=self.layers() {
                for rr in 1..=self.rrs() {
                    v.push(Cell { row, layer, rr });
                }
            }
        }
        v
    }

    /// What the wizard says for a cell ("EDGE, SOFT, take 2 of 3").
    pub fn ask(&self, c: Cell) -> String {
        let rows = self.rows();
        let row = rows.get(c.row).map(|r| r.label.as_str()).unwrap_or("?");
        let mut s = match self.kind {
            Kind::Percussion => format!("Hit {row}"),
            Kind::Pitched => format!("Play {row}"),
            Kind::Drone => format!("Hold {row}"),
        };
        if self.layers() > 1 {
            s.push_str(&format!(", {}", layer_word(c.layer, self.layers())));
        }
        if self.rrs() > 1 {
            s.push_str(&format!(", take {} of {}", c.rr, self.rrs()));
        }
        s
    }
}

/// A hit (or note, or long take) found in the recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The detected onset, in frames of the recording.
    pub at: usize,
    /// Its level: the peak of its first 50 ms (linear).
    pub peak: f32,
}

/// The recording and the grid.
pub struct Session {
    pub plan: Plan,
    pub rate: f32,
    /// The whole recording (one or two channels), passes one after the
    /// other.
    pub audio: Vec<Vec<f32>>,
    /// Per cell (in `plan.cells()` order).
    pub hits: Vec<Option<Hit>>,
    /// The cell the next hit goes to (None when all are filled).
    pub next: Option<usize>,
    /// Every onset found (also those of redone cells), sorted: a hit ends
    /// where the next sound starts.
    pub onsets: Vec<usize>,
    /// Where each recording pass ended.
    pub pass_ends: Vec<usize>,
    detector: Detector,
    /// A hit whose level is still being measured: (cell, onset).
    pending: Option<(usize, usize)>,
    pub recording: bool,
}

impl Session {
    pub fn new(plan: Plan, rate: f32) -> Session {
        let n = plan.cells().len();
        let det = Detector::new(rate, plan.kind.mode());
        Session {
            plan,
            rate,
            audio: vec![Vec::new()],
            hits: vec![None; n],
            next: (n > 0).then_some(0),
            onsets: Vec::new(),
            pass_ends: Vec::new(),
            detector: det,
            pending: None,
            recording: false,
        }
    }

    pub fn cells(&self) -> Vec<Cell> {
        self.plan.cells()
    }

    pub fn frames(&self) -> usize {
        self.audio.first().map(Vec::len).unwrap_or(0)
    }

    pub fn filled(&self) -> usize {
        self.hits.iter().filter(|h| h.is_some()).count()
    }

    pub fn done(&self) -> bool {
        !self.hits.is_empty() && self.hits.iter().all(Option::is_some)
    }

    /// The first empty cell from `from` on (wrapping).
    fn next_empty(&self, from: usize) -> Option<usize> {
        let n = self.hits.len();
        (0..n)
            .map(|k| (from + k) % n)
            .find(|&i| self.hits[i].is_none())
    }

    /// A recording pass starts (the detector forgets the last one).
    pub fn start_pass(&mut self) {
        self.detector = Detector::new(self.rate, self.plan.kind.mode());
        self.detector.offset = self.frames();
        self.recording = true;
    }

    /// The pass ends.
    pub fn end_pass(&mut self) {
        self.settle(true);
        self.recording = false;
        let f = self.frames();
        if self.pass_ends.last() != Some(&f) {
            self.pass_ends.push(f);
        }
    }

    /// Interleaved frames of `chans` channels as they were recorded.
    /// Returns the cells filled by this call.
    pub fn feed_interleaved(&mut self, x: &[f32], chans: usize) -> Vec<usize> {
        let chans = chans.max(1);
        let frames = x.len() / chans;
        let room = MAX_FRAMES.saturating_sub(self.frames());
        let frames = frames.min(room);
        if self.audio.len() < chans.min(2) {
            let n = self.frames();
            self.audio.resize(chans.min(2), vec![0.0; n]);
            if chans >= 2 {
                let first = self.audio[0].clone();
                self.audio[1] = first;
            }
        }
        let mut mono = Vec::with_capacity(frames);
        for f in 0..frames {
            let a = x[f * chans];
            let b = if chans > 1 { x[f * chans + 1] } else { a };
            self.audio[0].push(a);
            if self.audio.len() > 1 {
                self.audio[1].push(b);
            }
            mono.push(if a.abs() > b.abs() { a } else { b });
        }
        self.feed_mono_detect(&mono)
    }

    /// Planar channels (the same length).
    pub fn feed(&mut self, ch: &[&[f32]]) -> Vec<usize> {
        let Some(first) = ch.first() else {
            return Vec::new();
        };
        let n = first.len();
        let mut x = Vec::with_capacity(n * ch.len().min(2));
        for f in 0..n {
            for c in ch.iter().take(2) {
                x.push(c.get(f).copied().unwrap_or(0.0));
            }
        }
        self.feed_interleaved(&x, ch.len().min(2))
    }

    fn feed_mono_detect(&mut self, mono: &[f32]) -> Vec<usize> {
        let found = self.detector.feed(mono);
        let mut filled = Vec::new();
        for at in found {
            // The last hit's level is measured by now (its 50 ms are in).
            self.settle(true);
            let pos = self.onsets.partition_point(|&o| o < at);
            self.onsets.insert(pos, at);
            if let Some(cell) = self.next {
                self.pending = Some((cell, at));
                self.hits[cell] = Some(Hit { at, peak: 0.0 });
                filled.push(cell);
                self.next = self.next_empty(cell + 1);
            }
        }
        self.settle(false);
        filled
    }

    /// Measure the level of the pending hit once its first 50 ms are in
    /// (`force`: with what there is).
    fn settle(&mut self, force: bool) {
        let Some((cell, at)) = self.pending else {
            return;
        };
        let win = (0.05 * self.rate) as usize;
        let n = self.frames();
        if !force && n < at + win {
            return;
        }
        let peak = self.level_at(at, win);
        if let Some(h) = self.hits[cell].as_mut() {
            if h.at == at {
                h.peak = peak;
            }
        }
        self.pending = None;
    }

    /// The peak of the `win` frames from `at` (every channel).
    pub fn level_at(&self, at: usize, win: usize) -> f32 {
        let mut p = 0f32;
        for c in &self.audio {
            let end = (at + win).min(c.len());
            for v in &c[at.min(end)..end] {
                p = p.max(v.abs());
            }
        }
        p
    }

    /// Record cell `i` again: it is emptied and is the next one.
    pub fn redo(&mut self, i: usize) {
        if i < self.hits.len() {
            self.hits[i] = None;
            if self.pending.map(|p| p.0) == Some(i) {
                self.pending = None;
            }
            self.next = Some(i);
        }
    }

    /// Make cell `i` the next one (a click on the grid) without emptying it.
    pub fn select(&mut self, i: usize) {
        if i < self.hits.len() {
            self.next = Some(i);
        }
    }

    /// Where the sound of the hit at `at` may end at the latest: the next
    /// onset or the end of its pass.
    pub fn limit_after(&self, at: usize) -> usize {
        let next = self
            .onsets
            .iter()
            .copied()
            .find(|&o| o > at)
            .unwrap_or(usize::MAX);
        let pass = self
            .pass_ends
            .iter()
            .copied()
            .find(|&e| e > at)
            .unwrap_or(self.frames());
        next.min(pass).min(self.frames())
    }

    /// Where the pass of `at` began (the previous pass's end).
    pub fn pass_start(&self, at: usize) -> usize {
        self.pass_ends
            .iter()
            .copied()
            .filter(|&e| e <= at)
            .max()
            .unwrap_or(0)
    }

    /// The velocity layers out of order: (row, the layer that is louder
    /// than the one above it). Empty when every row rises from soft to
    /// loud.
    pub fn layer_order_problems(&self) -> Vec<(usize, u8)> {
        let cells = self.cells();
        let rows = self.plan.rows().len();
        let mut out = Vec::new();
        for row in 0..rows {
            let mut prev: Option<f32> = None;
            for layer in 1..=self.plan.layers() {
                let lv: Vec<f32> = cells
                    .iter()
                    .zip(&self.hits)
                    .filter(|(c, _)| c.row == row && c.layer == layer)
                    .filter_map(|(_, h)| h.map(|h| h.peak))
                    .collect();
                if lv.is_empty() {
                    prev = None;
                    continue;
                }
                let mean = lv.iter().sum::<f32>() / lv.len() as f32;
                if let Some(p) = prev {
                    if mean <= p {
                        out.push((row, layer - 1));
                    }
                }
                prev = Some(mean);
            }
        }
        out
    }

    /// The hits of each cell as they go into the pack: in play order, or
    /// (`sort_layers`) each row's takes sorted by level into the layers.
    pub fn assigned(&self) -> Vec<(Cell, Hit)> {
        let cells = self.cells();
        let mut out: Vec<(Cell, Hit)> = cells
            .iter()
            .zip(&self.hits)
            .filter_map(|(c, h)| h.map(|h| (*c, h)))
            .collect();
        if self.plan.sort_layers && self.plan.layers() > 1 {
            for row in 0..self.plan.rows().len() {
                let idx: Vec<usize> = (0..out.len()).filter(|&k| out[k].0.row == row).collect();
                let mut hits: Vec<Hit> = idx.iter().map(|&k| out[k].1).collect();
                hits.sort_by(|a, b| a.peak.total_cmp(&b.peak));
                let mut slots: Vec<Cell> = idx.iter().map(|&k| out[k].0).collect();
                slots.sort_by_key(|c| (c.layer, c.rr));
                for (k, (c, h)) in slots.into_iter().zip(hits).enumerate() {
                    out[idx[k]] = (c, h);
                }
            }
        }
        out
    }
}

/// Where the raw sessions are kept (the owner's own data dir).
pub fn sessions_dir() -> Option<PathBuf> {
    niruaudio::packs::data_root().map(|d| d.join("own-instruments"))
}
