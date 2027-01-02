//! The factory bank: every voice's recipe (the engine and settings its ROM
//! is rendered from, `rom::render`) and the patch around it (envelope,
//! filter, vibrato) the ROMpler voice plays it with.
//!
//! A voice's position in `VOICES` is its value in the part's Voice
//! parameter and its `key` is its stable id: append only, never reorder,
//! rename a key or remove a voice after a release.
pub use crate::voices::VOICES;

/// The engine a voice's ROM is rendered with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// NIRUSYNTH's engine (oscillators, wavetables, filters).
    Synth = 0,
    /// NIRUSOUNDSCAPES' ensembles (choirs, strings, brass), dry.
    Ensemble = 1,
    /// NIRUKEYS' models (organ, keys, choir, strings, flute).
    Keys = 2,
}

/// The categories, in the order the browser shows them.
pub const CATEGORIES: [&str; 12] = [
    "ORGAN", "CHOIR", "STRINGS", "BRASS", "WINDS", "PLUCKED", "KEYS", "BELLS", "DRUMS", "PADS",
    "ATMOS", "HEAVY",
];
pub const ORGAN: u8 = 0;
pub const CHOIR: u8 = 1;
pub const STRINGS: u8 = 2;
pub const BRASS: u8 = 3;
pub const WINDS: u8 = 4;
pub const PLUCKED: u8 = 5;
pub const KEYS: u8 = 6;
pub const BELLS: u8 = 7;
pub const DRUMS: u8 = 8;
pub const PADS: u8 = 9;
pub const ATMOS: u8 = 10;
pub const HEAVY: u8 = 11;

#[derive(Clone, Copy, Debug)]
pub struct VoiceDef {
    /// Stable id ("abyss_organ").
    pub key: &'static str,
    /// Shown in the LCD and the browser ("ABYSS ORGAN").
    pub name: &'static str,
    pub cat: u8,
    pub src: Src,
    /// Preset lines of the engine (`key = value`).
    pub recipe: &'static str,
    // ---- how the ROM is rendered
    /// Lowest and highest root, semitones between roots.
    pub lo: u8,
    pub hi: u8,
    pub step: u8,
    /// Seconds a root is held, and rendered after it is let go.
    pub hold: f32,
    pub tail: f32,
    /// A held voice loops; a struck one plays once.
    pub looped: bool,
    /// Loop length (s).
    pub loop_s: f32,
    /// Velocity layers (1..3).
    pub layers: u8,
    pub stereo: bool,
    // ---- the patch the voice plays it with
    /// TVA: attack, decay (ms), sustain (0..1), release (ms).
    pub a: f32,
    pub d: f32,
    pub s: f32,
    pub r: f32,
    /// TVF: cutoff (Hz, 20000 open), resonance 0..1, envelope depth
    /// (octaves) and its decay (ms), key follow 0..1.
    pub cutoff: f32,
    pub reso: f32,
    pub fenv: f32,
    pub fdec: f32,
    pub fkey: f32,
    /// How much velocity sets the level (0..1) and the cutoff (octaves).
    pub vel: f32,
    pub vel_f: f32,
    /// Vibrato depth (cents) and rate (Hz), its fade-in (ms).
    pub vib: f32,
    pub vib_hz: f32,
    pub vib_delay: f32,
    /// Level trim (dB) after the loudness match.
    pub trim: f32,
    /// Plays one note at a time with a glide by default.
    pub mono: bool,
    /// One line for the browser.
    pub info: &'static str,
}

impl VoiceDef {
    /// A held voice (pads, organs, choirs): looped, roots every 5 semitones.
    pub const fn held(
        key: &'static str,
        name: &'static str,
        cat: u8,
        src: Src,
        recipe: &'static str,
    ) -> VoiceDef {
        VoiceDef {
            key,
            name,
            cat,
            src,
            recipe,
            lo: 24,
            hi: 96,
            step: 6,
            hold: 2.4,
            tail: 0.0,
            looped: true,
            loop_s: 1.0,
            layers: 1,
            stereo: false,
            a: 8.0,
            d: 400.0,
            s: 1.0,
            r: 600.0,
            cutoff: 20000.0,
            reso: 0.0,
            fenv: 0.0,
            fdec: 400.0,
            fkey: 0.5,
            vel: 0.35,
            vel_f: 0.6,
            vib: 0.0,
            vib_hz: 5.0,
            vib_delay: 300.0,
            trim: 0.0,
            mono: false,
            info: "",
        }
    }
    /// A struck or plucked voice: one-shot, `tail` s after a short hold.
    pub const fn struck(
        key: &'static str,
        name: &'static str,
        cat: u8,
        src: Src,
        recipe: &'static str,
        tail: f32,
    ) -> VoiceDef {
        let mut v = VoiceDef::held(key, name, cat, src, recipe);
        v.looped = false;
        // The key is held for the whole sound: it dies away on its own,
        // never cut by a release (the patch's TVA releases it).
        v.hold = tail;
        v.tail = 0.05;
        v.layers = 2;
        v.a = 0.5;
        v.d = 100.0;
        v.r = 250.0;
        v.vel = 0.7;
        v.vel_f = 1.0;
        v
    }
    pub const fn range(mut self, lo: u8, hi: u8, step: u8) -> Self {
        self.lo = lo;
        self.hi = hi;
        self.step = step;
        self
    }
    pub const fn render(mut self, hold: f32, loop_s: f32) -> Self {
        self.hold = hold;
        self.loop_s = loop_s;
        self
    }
    pub const fn layers(mut self, n: u8) -> Self {
        self.layers = n;
        self
    }
    pub const fn stereo(mut self) -> Self {
        self.stereo = true;
        self
    }
    pub const fn env(mut self, a: f32, d: f32, s: f32, r: f32) -> Self {
        self.a = a;
        self.d = d;
        self.s = s;
        self.r = r;
        self
    }
    pub const fn tvf(mut self, cutoff: f32, reso: f32, fenv: f32, fdec: f32) -> Self {
        self.cutoff = cutoff;
        self.reso = reso;
        self.fenv = fenv;
        self.fdec = fdec;
        self
    }
    pub const fn keyf(mut self, k: f32) -> Self {
        self.fkey = k;
        self
    }
    pub const fn vel(mut self, amp: f32, filter: f32) -> Self {
        self.vel = amp;
        self.vel_f = filter;
        self
    }
    pub const fn vib(mut self, cents: f32, hz: f32, delay: f32) -> Self {
        self.vib = cents;
        self.vib_hz = hz;
        self.vib_delay = delay;
        self
    }
    pub const fn trim(mut self, db: f32) -> Self {
        self.trim = db;
        self
    }
    pub const fn mono(mut self) -> Self {
        self.mono = true;
        self
    }
    pub const fn info(mut self, s: &'static str) -> Self {
        self.info = s;
        self
    }
}

/// The voice with stable id `key`.
pub fn find(key: &str) -> Option<usize> {
    VOICES.iter().position(|v| v.key == key)
}

/// The voices of category `cat`, in bank order.
pub fn in_category(cat: u8) -> impl Iterator<Item = usize> {
    VOICES
        .iter()
        .enumerate()
        .filter(move |(_, v)| v.cat == cat)
        .map(|(i, _)| i)
}
