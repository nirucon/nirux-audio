//! Patterns in `Shared::data` and the sequencer clock.
//!
//! Data layout (32-bit words, `DATA_LEN` in all):
//!
//! | Words | Contents |
//! | --- | --- |
//! | 0 | Editor state: bits 0-3 the selected voice, bits 8-9 the right-click tool |
//! | 1-3 | Reserved (zero) |
//! | 4-11 | Pattern headers A-H: bits 0-5 length (0 means 16, else 1-32), bits 8-10 resolution |
//! | 12-587 | Steps: for pattern p and voice v, six words at `12 + (p * 12 + v) * 6` |
//!
//! The six step words of a voice are bit planes, bit s for step s (0-31):
//! on, accent, probability low bit, probability high bit, ratchet low bit,
//! ratchet high bit. Probability codes: 0 = 100 %, 1 = 75 %, 2 = 50 %,
//! 3 = 25 %. Ratchet codes: 0 = one hit, 1 = flam, 2 = two hits, 3 = three.
//! All zero is an empty 16-step pattern in sixteenths.
use crate::params::VOICES;
use niruaudio::shared::Shared;

pub const UI_WORD: usize = 0;
pub const HEADER_BASE: usize = 4;
pub const STEP_BASE: usize = 12;
pub const PATTERN_COUNT: usize = 8;
pub const PLANES: usize = 6;
pub const DATA_LEN: usize = STEP_BASE + PATTERN_COUNT * VOICES * PLANES;
pub const MAX_STEPS: usize = 32;

/// Step resolutions: names and length in quarter notes.
pub const RES_NAMES: [&str; 4] = ["1/16", "1/8", "1/16T", "1/32"];
pub const RES_BEATS: [f64; 4] = [0.25, 0.5, 1.0 / 6.0, 0.125];

/// One step of one voice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub on: bool,
    pub accent: bool,
    /// 0 = 100 %, 1 = 75 %, 2 = 50 %, 3 = 25 %.
    pub prob: u8,
    /// 0 = one hit, 1 = flam, 2 = two, 3 = three.
    pub ratchet: u8,
}

impl Step {
    pub fn chance(&self) -> f32 {
        [1.0, 0.75, 0.5, 0.25][self.prob as usize & 3]
    }
}

pub fn plane_word(p: usize, v: usize, plane: usize) -> usize {
    STEP_BASE + ((p % PATTERN_COUNT) * VOICES + v % VOICES) * PLANES + plane
}

/// A voice's six planes in a pattern, read lock-free.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lane(pub [u32; PLANES]);

impl Lane {
    pub fn read(shared: &Shared, p: usize, v: usize) -> Lane {
        let mut w = [0u32; PLANES];
        for (k, x) in w.iter_mut().enumerate() {
            *x = shared.data_get(plane_word(p, v, k));
        }
        Lane(w)
    }

    pub fn write(&self, shared: &Shared, p: usize, v: usize) {
        for (k, x) in self.0.iter().enumerate() {
            shared.data_set(plane_word(p, v, k), *x);
        }
    }

    pub fn get(&self, s: usize) -> Step {
        let b = |k: usize| (self.0[k] >> (s & 31)) & 1;
        Step {
            on: b(0) == 1,
            accent: b(1) == 1,
            prob: (b(2) | (b(3) << 1)) as u8,
            ratchet: (b(4) | (b(5) << 1)) as u8,
        }
    }

    pub fn set(&mut self, s: usize, st: Step) {
        let bit = 1u32 << (s & 31);
        let put = |w: &mut u32, on: bool| {
            if on {
                *w |= bit
            } else {
                *w &= !bit
            }
        };
        put(&mut self.0[0], st.on);
        put(&mut self.0[1], st.accent);
        put(&mut self.0[2], st.prob & 1 == 1);
        put(&mut self.0[3], st.prob & 2 == 2);
        put(&mut self.0[4], st.ratchet & 1 == 1);
        put(&mut self.0[5], st.ratchet & 2 == 2);
    }
}

pub fn step(shared: &Shared, p: usize, v: usize, s: usize) -> Step {
    let w = |k: usize| (shared.data_get(plane_word(p, v, k)) >> (s & 31)) & 1;
    Step {
        on: w(0) == 1,
        accent: w(1) == 1,
        prob: (w(2) | (w(3) << 1)) as u8,
        ratchet: (w(4) | (w(5) << 1)) as u8,
    }
}

pub fn set_step(shared: &Shared, p: usize, v: usize, s: usize, st: Step) {
    let mut lane = Lane::read(shared, p, v);
    lane.set(s, st);
    lane.write(shared, p, v);
}

/// Length (1-32) and resolution index of pattern `p`.
pub fn header(shared: &Shared, p: usize) -> (usize, usize) {
    decode_header(shared.data_get(HEADER_BASE + p % PATTERN_COUNT))
}

pub fn decode_header(w: u32) -> (usize, usize) {
    let l = (w & 63) as usize;
    let len = if l == 0 { 16 } else { l.min(MAX_STEPS) };
    let res = ((w >> 8) & 7) as usize;
    (len, if res < RES_BEATS.len() { res } else { 0 })
}

pub fn encode_header(len: usize, res: usize) -> u32 {
    let len = len.clamp(1, MAX_STEPS);
    let l = if len == 16 { 0 } else { len as u32 };
    l | ((res as u32 & 7) << 8)
}

pub fn set_header(shared: &Shared, p: usize, len: usize, res: usize) {
    shared.data_set(HEADER_BASE + p % PATTERN_COUNT, encode_header(len, res));
}

pub fn selected_voice(shared: &Shared) -> usize {
    (shared.data_get(UI_WORD) & 15) as usize % VOICES
}

pub fn tool(shared: &Shared) -> usize {
    ((shared.data_get(UI_WORD) >> 8) & 3) as usize % 3
}

pub fn set_ui(shared: &Shared, voice: usize, tool: usize) {
    shared.data_set(UI_WORD, (voice as u32 & 15) | ((tool as u32 & 3) << 8));
}

/// A pattern as text, one line per voice: `x` hit, `X` accent, `-` or `.`
/// rest; after a hit `?` makes it 50 %, `:` 75 %, `;` 25 %, `f` a flam,
/// `2` / `3` a ratchet (these modify the hit before them and stand for a
/// rest, so the text is as long as the pattern).
pub fn parse_lane(text: &str) -> (Lane, usize) {
    let mut lane = Lane::default();
    let mut s = 0usize;
    let mut last: Option<usize> = None;
    for c in text.chars() {
        match c {
            'x' | 'X' | 'o' | 'O' => {
                if s < MAX_STEPS {
                    lane.set(
                        s,
                        Step {
                            on: true,
                            accent: c == 'X' || c == 'O',
                            ..Default::default()
                        },
                    );
                    last = Some(s);
                    s += 1;
                }
            }
            '-' | '.' | '_' => {
                if s < MAX_STEPS {
                    last = None;
                    s += 1;
                }
            }
            '?' | ':' | ';' | 'f' | '2' | '3' => {
                if let Some(at) = last.take() {
                    let mut st = lane.get(at);
                    match c {
                        '?' => st.prob = 2,
                        ':' => st.prob = 1,
                        ';' => st.prob = 3,
                        'f' => st.ratchet = 1,
                        '2' => st.ratchet = 2,
                        _ => st.ratchet = 3,
                    }
                    lane.set(at, st);
                }
                s = (s + 1).min(MAX_STEPS);
            }
            _ => {}
        }
    }
    (lane, s)
}

/// A hit the sequencer asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    /// Sample offset in the block.
    pub offset: usize,
    pub voice: usize,
    pub velocity: f32,
    pub accent: bool,
    /// The step that fired (for the display).
    pub step: usize,
}

/// A small integer hash (for probabilities and humanize).
pub fn hash(a: u64, b: u64, c: u64) -> u32 {
    let mut x = a
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
        .wrapping_add(c.wrapping_mul(0x1656_67B1_9E37_79F9));
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x = x.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^= x >> 33;
    x as u32
}

fn unit(h: u32) -> f64 {
    h as f64 / 4_294_967_296.0
}

/// The clock: turns a stretch of song position into hits.
pub struct Clock {
    /// Bumped when the host position jumps backwards (a loop): new
    /// random draws for probability steps on every pass.
    pub pass: u64,
    last_end: Option<f64>,
    /// Free mode's own position in quarter notes.
    pub free_pos: f64,
}

/// What the clock needs to know about a pattern and the groove.
#[derive(Clone, Copy, Debug)]
pub struct Groove {
    pub pattern: usize,
    pub len: usize,
    pub res: usize,
    /// 0..1: odd steps move later by up to half a step.
    pub swing: f64,
    /// 0..1: random lateness up to 12 ms and velocity spread.
    pub humanize: f64,
    pub bpm: f64,
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock {
    pub fn new() -> Self {
        Clock {
            pass: 0,
            last_end: None,
            free_pos: 0.0,
        }
    }

    /// Forget where the host was (transport stopped).
    pub fn stop(&mut self) {
        self.last_end = None;
    }

    /// Hits with start time in [p0, p0 + n * dp) quarter notes, where `dp`
    /// is quarter notes per sample. `lanes` are the pattern's voices.
    /// Pushes into `out` (fixed capacity, never grows past it).
    #[allow(clippy::too_many_arguments)]
    pub fn hits(
        &mut self,
        p0: f64,
        n: usize,
        dp: f64,
        g: &Groove,
        lanes: &[Lane; VOICES],
        out: &mut [Hit],
        count: &mut usize,
    ) {
        if let Some(e) = self.last_end {
            if p0 + 1e-9 < e - dp * 0.5 {
                self.pass = self.pass.wrapping_add(1);
            }
        }
        let p1 = p0 + n as f64 * dp;
        self.last_end = Some(p1);
        if n == 0 || dp <= 0.0 || !p0.is_finite() {
            return;
        }
        let q = RES_BEATS[g.res];
        let len = g.len.max(1) as i64;
        let beats_per_ms = g.bpm / 60_000.0;
        // Hits can sit up to a step plus the humanize delay after their step.
        let late = q + 12.0 * beats_per_ms + 1e-9;
        let k0 = ((p0 - late) / q).floor() as i64;
        let k1 = (p1 / q).ceil() as i64;
        for k in k0..=k1 {
            let s = k.rem_euclid(len) as usize;
            let mut base = k as f64 * q;
            if k.rem_euclid(2) == 1 {
                base += g.swing.clamp(0.0, 1.0) * 0.5 * q;
            }
            for (v, lane) in lanes.iter().enumerate() {
                let st = lane.get(s);
                if !st.on {
                    continue;
                }
                let h = hash(k as u64, v as u64, self.pass);
                if st.prob != 0 && unit(h) >= st.chance() as f64 {
                    continue;
                }
                let h2 = hash(k as u64, v as u64 + 100, 7);
                let delay = g.humanize * 12.0 * beats_per_ms * unit(h2);
                let spread = (g.humanize * 0.18 * (unit(hash(h2 as u64, 3, 5)) - 0.5)) as f32;
                let vel = if st.accent { 1.0 } else { 0.82 } + spread;
                // Sub-hits: (offset in quarter notes, velocity factor).
                let mut subs = [(0.0f64, 1.0f32); 3];
                let nsub = match st.ratchet {
                    1 => {
                        // A flam: a soft grace note, the main hit 18 ms later.
                        subs[0] = (0.0, 0.45);
                        subs[1] = (18.0 * beats_per_ms, 1.0);
                        2
                    }
                    2 => {
                        subs[1] = (q * 0.5, 0.8);
                        2
                    }
                    3 => {
                        subs[1] = (q / 3.0, 0.7);
                        subs[2] = (q * 2.0 / 3.0, 0.85);
                        3
                    }
                    _ => 1,
                };
                for &(off, vf) in subs.iter().take(nsub) {
                    let t = base + delay + off;
                    // The first sample at or after t (a tiny tolerance keeps
                    // a hit on a block edge in exactly one block).
                    let i = ((t - p0) / dp - 1e-6).ceil();
                    if i >= 0.0 && i < n as f64 && *count < out.len() {
                        out[*count] = Hit {
                            offset: i as usize,
                            voice: v,
                            velocity: (vel * vf).clamp(0.05, 1.0),
                            accent: st.accent && vf >= 1.0,
                            step: s,
                        };
                        *count += 1;
                    }
                }
            }
        }
    }
}
