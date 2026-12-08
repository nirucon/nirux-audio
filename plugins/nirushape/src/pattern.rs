//! The drawn shapes, gate steps and stutter steps, kept in the plugin's
//! data words (`Shared::data`) so they are saved with the project and in
//! presets.
//!
//! Layout (224 words):
//! - shapes: lane (0 volume, 1 filter, 2 pan) x pattern (A to D), 17
//!   words each: a header (bit 31: defined, low bits: node count) and up
//!   to 16 nodes;
//! - gate: 4 patterns of 3 words (header, steps 0 to 15, steps 16 to 31,
//!   two bits per step: 0 off, 1 on, 2 accent, 3 tie);
//! - stutter: 4 patterns of 2 words (header, one bit per grid step).
//!
//! A pattern whose header has no "defined" bit is its built-in default, so
//! a new instance (all words zero) starts with useful shapes. The editor
//! writes the default out before the first edit.
//!
//! A node word: x in bits 0 to 11 (0 to 4095 over the cycle), y in bits 12
//! to 21 (0 to 1023, 1023 is the top), tension in bits 22 to 29 (128 is a
//! straight line) and bit 30 "hold" (the value stays until the next node,
//! a step).

pub const LANES: usize = 3;
pub const LANE_VOL: usize = 0;
pub const LANE_FLT: usize = 1;
pub const LANE_PAN: usize = 2;
pub const SLOTS: usize = 4;
pub const MAX_NODES: usize = 16;
pub const SHAPE_WORDS: usize = 1 + MAX_NODES;
pub const GATE_BASE: usize = LANES * SLOTS * SHAPE_WORDS;
pub const GATE_WORDS: usize = 3;
pub const STUT_BASE: usize = GATE_BASE + SLOTS * GATE_WORDS;
pub const STUT_WORDS: usize = 2;
pub const DATA_LEN: usize = STUT_BASE + SLOTS * STUT_WORDS;
pub const MAX_STEPS: usize = 32;

const DEFINED: u32 = 1 << 31;
pub const X_SPAN: u32 = 4096;
pub const Y_MAX: u32 = 1023;

/// Gate step states.
pub const OFF: u8 = 0;
pub const ON: u8 = 1;
pub const ACCENT: u8 = 2;
pub const TIE: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Node {
    /// 0..4095 over the cycle.
    pub x: u16,
    /// 0..1.
    pub y: f32,
    /// -1..1: below 0 the segment rises fast and settles, above 0 it starts
    /// slowly (an exponent of 4^tension).
    pub tension: f32,
    /// The value holds until the next node (a step).
    pub hold: bool,
}

impl Node {
    pub const fn new(x: u16, y: f32) -> Node {
        Node {
            x,
            y,
            tension: 0.0,
            hold: false,
        }
    }
    pub const fn curve(mut self, t: f32) -> Node {
        self.tension = t;
        self
    }
    pub const fn step(mut self) -> Node {
        self.hold = true;
        self
    }
    pub fn encode(&self) -> u32 {
        let x = (self.x as u32).min(X_SPAN - 1);
        let y = (self.y.clamp(0.0, 1.0) * Y_MAX as f32).round() as u32;
        let t = ((self.tension.clamp(-1.0, 1.0) * 127.0).round() as i32 + 128) as u32 & 0xff;
        x | y << 12 | t << 22 | (self.hold as u32) << 30
    }
    pub fn decode(w: u32) -> Node {
        let t = ((w >> 22) & 0xff) as i32 - 128;
        Node {
            x: (w & 0xfff) as u16,
            y: ((w >> 12) & 0x3ff) as f32 / Y_MAX as f32,
            tension: (t as f32 / 127.0).clamp(-1.0, 1.0),
            hold: w & (1 << 30) != 0,
        }
    }
}

/// One decoded shape, fixed size (no allocation on the audio thread).
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub n: usize,
    pub nodes: [Node; MAX_NODES],
    /// The exponent of each segment (from its first node's tension).
    exps: [f32; MAX_NODES],
}

impl Default for Shape {
    fn default() -> Self {
        Shape::from_nodes(&[Node::new(0, 1.0)])
    }
}

impl Shape {
    pub fn from_nodes(src: &[Node]) -> Shape {
        let mut s = Shape {
            n: 0,
            nodes: [Node::default(); MAX_NODES],
            exps: [1.0; MAX_NODES],
        };
        for nd in src.iter().take(MAX_NODES) {
            s.nodes[s.n] = *nd;
            s.n += 1;
        }
        if s.n == 0 {
            s.nodes[0] = Node::new(0, 1.0);
            s.n = 1;
        }
        // Sorted by x (insertion sort: no allocation), equal x kept in order.
        for i in 1..s.n {
            let mut j = i;
            while j > 0 && s.nodes[j - 1].x > s.nodes[j].x {
                s.nodes.swap(j - 1, j);
                j -= 1;
            }
        }
        for i in 0..s.n {
            s.exps[i] = 4f32.powf(s.nodes[i].tension);
        }
        s
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes[..self.n]
    }

    /// The segment that holds `px` (0..4096): (from node, to node index,
    /// x of the start, x of the end), wrapping around the cycle.
    #[inline]
    fn segment(&self, px: f32) -> (usize, usize, f32, f32) {
        let n = self.n;
        let first = self.nodes[0].x as f32;
        let last = self.nodes[n - 1].x as f32;
        if px < first {
            return (n - 1, 0, last - X_SPAN as f32, first);
        }
        if px >= last {
            return (n - 1, 0, last, first + X_SPAN as f32);
        }
        let mut i = 0;
        while i + 1 < n && self.nodes[i + 1].x as f32 <= px {
            i += 1;
        }
        (i, i + 1, self.nodes[i].x as f32, self.nodes[i + 1].x as f32)
    }

    /// The value (0..1) at `phase` (0..1).
    #[inline]
    pub fn value(&self, phase: f32) -> f32 {
        let px = phase.clamp(0.0, 0.999_999) * X_SPAN as f32;
        let (a, b, xa, xb) = self.segment(px);
        let na = &self.nodes[a];
        if self.n == 1 || na.hold {
            return na.y;
        }
        let t = if xb > xa {
            ((px - xa) / (xb - xa)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let e = self.exps[a];
        let t = if e == 1.0 { t } else { t.powf(e) };
        na.y + (self.nodes[b].y - na.y) * t
    }

    /// The value where a one-shot ends (the last node's value).
    pub fn end_value(&self) -> f32 {
        let last = &self.nodes[self.n - 1];
        if last.hold {
            last.y
        } else {
            self.value(last.x as f32 / X_SPAN as f32)
        }
    }

    pub fn encode(&self, out: &mut [u32; SHAPE_WORDS]) {
        out.fill(0);
        out[0] = DEFINED | self.n as u32;
        for i in 0..self.n {
            out[1 + i] = self.nodes[i].encode();
        }
    }
}

/// The data words of shape `lane`, `slot`.
pub fn shape_base(lane: usize, slot: usize) -> usize {
    (lane.min(LANES - 1) * SLOTS + slot.min(SLOTS - 1)) * SHAPE_WORDS
}

pub fn gate_base(slot: usize) -> usize {
    GATE_BASE + slot.min(SLOTS - 1) * GATE_WORDS
}

pub fn stut_base(slot: usize) -> usize {
    STUT_BASE + slot.min(SLOTS - 1) * STUT_WORDS
}

/// Read shape `lane`, `slot` through `get` (a data word reader).
pub fn read_shape(get: impl Fn(usize) -> u32, lane: usize, slot: usize) -> Shape {
    let b = shape_base(lane, slot);
    let h = get(b);
    if h & DEFINED == 0 {
        return default_shape(lane, slot);
    }
    let n = ((h & 0x1f) as usize).clamp(1, MAX_NODES);
    let mut nodes = [Node::default(); MAX_NODES];
    for (i, nd) in nodes.iter_mut().enumerate().take(n) {
        *nd = Node::decode(get(b + 1 + i));
    }
    Shape::from_nodes(&nodes[..n])
}

/// Write a shape: the words in order, the header last.
pub fn write_shape(set: impl Fn(usize, u32), lane: usize, slot: usize, s: &Shape) {
    let b = shape_base(lane, slot);
    let mut w = [0u32; SHAPE_WORDS];
    s.encode(&mut w);
    for (i, v) in w.iter().enumerate().skip(1) {
        set(b + i, *v);
    }
    set(b, w[0]);
}

/// Gate steps: 32 two-bit states.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Steps(pub [u8; MAX_STEPS]);

impl Steps {
    pub fn parse(s: &str) -> Steps {
        // "x" on, "X" accent, "-" tie, "." off; repeated to 32 steps.
        // No allocation: the audio thread reads the defaults through this.
        let n = s.bytes().filter(|c| is_step(*c)).count();
        let mut st = [OFF; MAX_STEPS];
        if n > 0 {
            for (i, c) in s
                .bytes()
                .filter(|c| is_step(*c))
                .enumerate()
                .take(MAX_STEPS)
            {
                let v = match c {
                    b'x' => ON,
                    b'X' => ACCENT,
                    b'-' => TIE,
                    _ => OFF,
                };
                let mut k = i;
                while k < MAX_STEPS {
                    st[k] = v;
                    k += n;
                }
            }
        }
        Steps(st)
    }
    pub fn words(&self) -> [u32; 2] {
        let mut w = [0u32; 2];
        for (i, s) in self.0.iter().enumerate() {
            w[i / 16] |= ((*s as u32) & 3) << ((i % 16) * 2);
        }
        w
    }
    pub fn from_words(w: [u32; 2]) -> Steps {
        let mut st = [OFF; MAX_STEPS];
        for (i, v) in st.iter_mut().enumerate() {
            *v = ((w[i / 16] >> ((i % 16) * 2)) & 3) as u8;
        }
        Steps(st)
    }
    pub fn has_accent(&self, n: usize) -> bool {
        self.0[..n.min(MAX_STEPS)].contains(&ACCENT)
    }
}

pub fn read_gate(get: impl Fn(usize) -> u32, slot: usize) -> Steps {
    let b = gate_base(slot);
    if get(b) & DEFINED == 0 {
        return default_gate(slot);
    }
    Steps::from_words([get(b + 1), get(b + 2)])
}

pub fn write_gate(set: impl Fn(usize, u32), slot: usize, s: &Steps) {
    let b = gate_base(slot);
    let w = s.words();
    set(b + 1, w[0]);
    set(b + 2, w[1]);
    set(b, DEFINED);
}

/// Stutter steps: one bit per grid step (up to 32 in a bar).
pub fn read_stutter(get: impl Fn(usize) -> u32, slot: usize) -> u32 {
    let b = stut_base(slot);
    if get(b) & DEFINED == 0 {
        return default_stutter(slot);
    }
    get(b + 1)
}

pub fn write_stutter(set: impl Fn(usize, u32), slot: usize, bits: u32) {
    let b = stut_base(slot);
    set(b + 1, bits);
    set(b, DEFINED);
}

/// Stutter bits from text: "x" repeats, anything else plays; repeated to 32.
pub fn stutter_bits(s: &str) -> u32 {
    let n = s.bytes().filter(|c| is_step(*c)).count();
    let mut bits = 0u32;
    if n > 0 {
        for (i, c) in s.bytes().filter(|c| is_step(*c)).enumerate().take(32) {
            if c == b'x' {
                let mut k = i;
                while k < 32 {
                    bits |= 1 << k;
                    k += n;
                }
            }
        }
    }
    bits
}

fn is_step(c: u8) -> bool {
    !c.is_ascii_whitespace() && c != b'|'
}

// Templates: the editor's buttons and the built-in defaults.

pub const TEMPLATES: &[&str] = &[
    "SAW DN", "SAW UP", "TRI", "SINE", "SQUARE", "PUMP", "STEPS", "FLAT",
];

/// A template shape by index (see `TEMPLATES`).
pub fn template(i: usize) -> Shape {
    let n = |x: u16, y: f32| Node::new(x, y);
    match i {
        0 => Shape::from_nodes(&[n(0, 1.0), n(4095, 0.0)]),
        1 => Shape::from_nodes(&[n(0, 0.0), n(4095, 1.0)]),
        2 => Shape::from_nodes(&[n(0, 0.0), n(2048, 1.0)]),
        3 => Shape::from_nodes(&[
            n(0, 0.5).curve(-0.5),
            n(1024, 1.0).curve(0.5),
            n(2048, 0.5).curve(-0.5),
            n(3072, 0.0).curve(0.5),
        ]),
        4 => Shape::from_nodes(&[n(0, 1.0).step(), n(2048, 0.0).step()]),
        5 => Shape::from_nodes(&[n(0, 0.0).curve(-0.6), n(1800, 1.0), n(4095, 1.0)]),
        6 => Shape::from_nodes(&[
            n(0, 0.85).step(),
            n(512, 0.3).step(),
            n(1024, 0.6).step(),
            n(1536, 0.1).step(),
            n(2048, 1.0).step(),
            n(2560, 0.45).step(),
            n(3072, 0.7).step(),
            n(3584, 0.2).step(),
        ]),
        _ => Shape::from_nodes(&[n(0, 1.0)]),
    }
}

/// The built-in shapes of a new instance.
pub fn default_shape(lane: usize, slot: usize) -> Shape {
    let t = match (lane, slot) {
        (LANE_VOL, 0) => 5,
        (LANE_VOL, 1) => 0,
        (LANE_VOL, 2) => 3,
        (LANE_VOL, _) => 4,
        (LANE_FLT, 0) => 2,
        (LANE_FLT, 1) => 0,
        (LANE_FLT, 2) => 3,
        (LANE_FLT, _) => 6,
        (_, 0) => 3,
        (_, 1) => 2,
        (_, 2) => 4,
        _ => 6,
    };
    template(t)
}

pub const GATE_TEMPLATES: &[&str] = &["TRANCE", "8THS", "OFFBEAT", "DOTTED", "ALL", "CLEAR"];

pub fn gate_template(i: usize) -> Steps {
    Steps::parse(match i {
        0 => "X.xx.xx.X.xx.x.x",
        1 => "x.x.x.x.",
        2 => "..x...x...x...x.",
        3 => "x..x..x..x..x.x.",
        4 => "x",
        _ => ".",
    })
}

pub fn default_gate(slot: usize) -> Steps {
    gate_template(slot.min(3))
}

pub const STUT_TEMPLATES: &[&str] = &["END", "2 AND 4", "FILLS", "CLEAR"];

pub fn stut_template(i: usize) -> u32 {
    stutter_bits(match i {
        0 => ".......x",
        1 => "..x...x.",
        2 => "......xx.....xxx",
        _ => ".",
    })
}

pub fn default_stutter(slot: usize) -> u32 {
    stut_template(slot.min(2))
}

/// A seeded generator for the editor's random fills (repeatable tests).
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// All data words for a set of patterns (presets and tests): unset slots
/// stay at their defaults (zero words).
pub struct DataBuilder {
    pub words: Vec<u32>,
}

impl Default for DataBuilder {
    fn default() -> Self {
        DataBuilder {
            words: vec![0; DATA_LEN],
        }
    }
}

impl DataBuilder {
    pub fn shape(&mut self, lane: usize, slot: usize, nodes: &[Node]) -> &mut Self {
        let s = Shape::from_nodes(nodes);
        let w = std::cell::RefCell::new(&mut self.words);
        write_shape(|i, v| w.borrow_mut()[i] = v, lane, slot, &s);
        self
    }
    pub fn gate(&mut self, slot: usize, steps: &str) -> &mut Self {
        let w = std::cell::RefCell::new(&mut self.words);
        write_gate(|i, v| w.borrow_mut()[i] = v, slot, &Steps::parse(steps));
        self
    }
    pub fn stutter(&mut self, slot: usize, steps: &str) -> &mut Self {
        let w = std::cell::RefCell::new(&mut self.words);
        write_stutter(|i, v| w.borrow_mut()[i] = v, slot, stutter_bits(steps));
        self
    }
    pub fn hex(&self) -> String {
        self.words.iter().map(|w| format!("{w:08x}")).collect()
    }
}
