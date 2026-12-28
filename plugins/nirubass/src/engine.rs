//! The engine: the strings (`Strings`, which renders `StringEvent`s into
//! a clean DI), the output stage and the glue that runs a `Performer`.
use crate::gauges::{key_hz, strings, StringSpec};
use crate::lowend::{two, LowEnd};
use crate::params::*;
use crate::perform::*;
use crate::string::{Damp, PluckSpec, Voice, CTL, OUT_UNIT};
use crate::transients::{self, Clip, Player};
use crate::voices::{Attack, VoiceSpec, VOICES};
use niruaudio::dsp::{db_to_gain, Biquad, Noise, Shape};
use niruaudio::plugin::{sort_events, Note};

/// Voices per string: the note, and room for a re-plucked one to fade.
pub const SLOTS: usize = 3;
/// The level of the DI at the output (calibrated in the tests).
const CAL: f32 = 10.0;

/// The settings from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub voice: usize,
    pub layout: Layout,
    pub wound: usize,
    pub tone: f32,
    pub pickup: f32,
    pub position: f32,
    pub mute: f32,
    pub noise: f32,
    pub humanize: f32,
    pub dynamics: f32,
    pub age: f32,
    pub low_end: f32,
    pub low_cut: f32,
    pub output_db: f32,
    pub bend: f32,
    pub a4: f32,
    pub legato: bool,
    pub dead_below: u8,
    pub low_notes: LowNotes,
}

impl Default for Settings {
    fn default() -> Self {
        let v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
        Settings::from_values(&v)
    }
}

impl Settings {
    pub fn from_values(v: &[f32]) -> Settings {
        let g = |i: usize| v.get(i).copied().unwrap_or(PARAMS[i].default);
        let pc = |i: usize| (g(i) / 100.0).clamp(0.0, 1.0);
        let cut = g(LOW_CUT);
        Settings {
            voice: (g(VOICE).round() as usize).min(VOICES.len() - 1),
            layout: Layout::new(
                Tuning::from_index(g(TUNING).round() as usize),
                if g(STRINGS) >= 0.5 { 5 } else { 4 },
            ),
            wound: (g(WOUND).round() as usize).min(2),
            tone: pc(TONE),
            pickup: pc(PICKUP),
            position: pc(POSITION),
            mute: pc(MUTE),
            noise: pc(NOISE),
            humanize: pc(HUMANIZE),
            dynamics: pc(DYNAMICS),
            age: pc(AGE),
            low_end: pc(LOW_END),
            low_cut: if cut <= PARAMS[LOW_CUT].min + 0.01 {
                0.0
            } else {
                cut
            },
            output_db: g(OUTPUT),
            bend: BEND_ST[(g(BEND).round() as usize).min(BEND_ST.len() - 1)],
            a4: g(A4).clamp(400.0, 480.0),
            legato: g(LEGATO) >= 0.5,
            dead_below: DEAD_VELOCITY[(g(DEAD_BELOW).round().max(0.0) as usize).min(11)],
            low_notes: if g(LOW_NOTES) >= 0.5 {
                LowNotes::Skip
            } else {
                LowNotes::OctaveUp
            },
        }
    }

    pub fn spec(&self) -> &'static VoiceSpec {
        &VOICES[self.voice]
    }

    /// Flatwound strings on now (the voice's own, or the Wound choice).
    pub fn flat(&self) -> bool {
        match self.wound {
            1 => false,
            2 => true,
            _ => self.spec().flat,
        }
    }

    /// The pluck position for the Pluck knob: 0 at the bridge, 0.5 where
    /// the voice is played, 1 over the end of the neck.
    pub fn pluck_position(&self) -> f32 {
        let home = self.spec().position;
        let p = self.position;
        if p <= 0.5 {
            0.035 * (home / 0.035).powf(p / 0.5)
        } else {
            home * (0.42 / home).powf((p - 0.5) / 0.5)
        }
    }

    /// What the performer needs.
    pub fn play_config(&self, sr: f32) -> PlayConfig {
        PlayConfig {
            layout: self.layout,
            sample_rate: sr,
            style: self.spec().style,
            position: self.pluck_position(),
            palm_mute: self.mute,
            humanize: self.humanize,
            bend_range: self.bend,
            fretless: self.spec().fretless,
            legato: self.legato,
            dead_below: self.dead_below,
            low_notes: self.low_notes,
        }
    }
}

fn attack_clips(a: Attack) -> &'static [Clip] {
    match a {
        Attack::Finger => &transients::ATTACK_FINGER,
        Attack::Pick => &transients::ATTACK_PICK,
        Attack::Jazz => &transients::ATTACK_JAZZ,
        Attack::Flat => &transients::ATTACK_FLAT,
    }
}

/// The strings and the output stage: renders `StringEvent`s.
pub struct Strings {
    sr: f32,
    pub voices: Vec<Voice>,
    /// The voice sounding each string's note.
    pub current: [Option<usize>; MAX_STRINGS],
    /// The last fret each string was stopped at (for dead notes).
    last_fret: [f32; MAX_STRINGS],
    pub settings: Settings,
    strs: [StringSpec; MAX_STRINGS],
    bends: [f32; MAX_STRINGS],
    coil: [Biquad; 2],
    growl: [Biquad; 2],
    body: [Biquad; 2],
    coil_now: [(f32, f32); 2],
    blend: [f32; 2],
    noises: [Player; 4],
    next_noise: usize,
    dc: (f32, f32),
    dc_a: f32,
    lowend: LowEnd,
    out_gain: f32,
    gain_k: f32,
    /// The bass's own gain (switched with its filters).
    spec_gain: f32,
    /// Samples until a new bass's filters take over (the old notes fade
    /// through the old ones first).
    pending: u32,
    clock: u64,
    rng: Noise,
    rr: u32,
}

impl Strings {
    pub fn new(sr: f32) -> Strings {
        // The longest loop: F#0 bent down an octave, with room.
        let max_period = (sr / 10.0) as usize;
        let voices = (0..MAX_STRINGS * SLOTS)
            .map(|i| Voice::new(sr, max_period, 0x9e37_79b9 ^ (i as u32 * 7919 + 1)))
            .collect();
        let settings = Settings::default();
        let mut s = Strings {
            sr,
            voices,
            current: [None; MAX_STRINGS],
            last_fret: [5.0; MAX_STRINGS],
            settings,
            strs: strings(&settings.layout, settings.spec().scale_in, settings.flat()),
            bends: [0.0; MAX_STRINGS],
            coil: [Biquad::default(); 2],
            growl: [Biquad::default(); 2],
            body: [Biquad::default(); 2],
            coil_now: [(0.0, 0.0); 2],
            blend: [1.0, 0.0],
            noises: [Player::default(); 4],
            next_noise: 0,
            dc: (0.0, 0.0),
            dc_a: 1.0 - 2.0 * std::f32::consts::PI * 4.0 / sr,
            lowend: LowEnd::new(sr),
            out_gain: 1.0,
            spec_gain: settings.spec().gain,
            pending: 0,
            gain_k: 1.0 - (-(CTL as f32) / (0.01 * sr)).exp(),
            clock: 0,
            rng: Noise::new(0x51ab_0b0e),
            rr: 0,
        };
        s.apply_settings(settings, true);
        s
    }

    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.reset();
        }
        self.current = [None; MAX_STRINGS];
        self.last_fret = [5.0; MAX_STRINGS];
        self.bends = [0.0; MAX_STRINGS];
        for b in self
            .coil
            .iter_mut()
            .chain(&mut self.growl)
            .chain(&mut self.body)
        {
            b.reset();
        }
        for n in self.noises.iter_mut() {
            n.stop();
        }
        self.dc = (0.0, 0.0);
        self.lowend.reset();
        self.clock = 0;
        self.next_noise = 0;
        self.pending = 0;
        self.rng = Noise::new(0x51ab_0b0e);
        self.rr = 0;
        let s = self.settings;
        self.apply_settings(s, true);
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }

    /// True while anything sounds.
    pub fn busy(&self) -> bool {
        self.voices.iter().any(|v| v.on) || self.noises.iter().any(|n| n.active())
    }

    /// Take new settings. Another bass or tuning lets the old notes fade.
    pub fn set(&mut self, s: Settings) {
        if s != self.settings {
            self.apply_settings(s, false);
        }
    }

    fn apply_settings(&mut self, s: Settings, now: bool) {
        let old = self.settings;
        let rebuilt = now
            || s.voice != old.voice
            || s.layout != old.layout
            || s.wound != old.wound
            || (s.a4 - old.a4).abs() > 1e-3;
        if rebuilt && !now {
            for v in self.voices.iter_mut() {
                v.fade_out(12.0);
            }
            self.current = [None; MAX_STRINGS];
        }
        self.settings = s;
        if rebuilt {
            self.strs = strings(&s.layout, s.spec().scale_in, s.flat());
            if now || !self.voices.iter().any(|v| v.on) {
                self.rebuild_filters();
            } else if s.voice != old.voice {
                self.pending = (0.014 * self.sr) as u32;
            }
        }
        self.lowend.set(s.low_end, s.low_cut);
        if now {
            self.out_gain = db_to_gain(s.output_db);
            self.blend = self.blend_target();
            self.coil_now = self.coil_target();
            self.design_coils();
        }
    }

    /// The bass's body, growl peaks and gain.
    fn rebuild_filters(&mut self) {
        let spec = self.settings.spec();
        let b = spec.body;
        self.body[0].design(Shape::LowShelf, self.sr, b[0].0, b[0].1, b[0].2);
        self.body[1].design(Shape::Peak, self.sr, b[1].0, b[1].1, b[1].2);
        for (k, p) in [spec.neck, spec.bridge].iter().enumerate() {
            self.growl[k].design(Shape::Peak, self.sr, p.peak.0, p.peak.1, p.peak.2);
        }
        self.spec_gain = spec.gain;
        self.blend = self.blend_target();
        self.coil_now = self.coil_target();
        self.design_coils();
    }

    fn blend_target(&self) -> [f32; 2] {
        let s = &self.settings;
        if s.spec().pickups < 2 {
            [1.0, 0.0]
        } else {
            // Two volume knobs: both full in the middle.
            [(2.0 * (1.0 - s.pickup)).min(1.0), (2.0 * s.pickup).min(1.0)]
        }
    }

    /// The coils with the tone knob: the tone cap pulls the resonance
    /// down and flattens it.
    fn coil_target(&self) -> [(f32, f32); 2] {
        let s = &self.settings;
        let spec = s.spec();
        let t = s.tone;
        let f = |hz: f32| hz * (0.22 + 0.78 * t.powf(1.3));
        let q = |q: f32| (q * (0.5 + 0.5 * t)).max(0.6);
        [
            (f(spec.neck.coil_hz), q(spec.neck.coil_q)),
            (f(spec.bridge.coil_hz), q(spec.bridge.coil_q)),
        ]
    }

    fn design_coils(&mut self) {
        for k in 0..2 {
            let (f, q) = self.coil_now[k];
            self.coil[k].design(Shape::LowPass, self.sr, f, q, 0.0);
        }
    }

    fn control(&mut self) {
        if self.pending > 0 {
            self.pending = self.pending.saturating_sub(CTL);
            if self.pending == 0 {
                self.rebuild_filters();
            }
            return;
        }
        let s = self.settings;
        self.out_gain += (db_to_gain(s.output_db) - self.out_gain) * self.gain_k;
        let bt = self.blend_target();
        for k in 0..2 {
            self.blend[k] += (bt[k] - self.blend[k]) * self.gain_k;
        }
        let ct = self.coil_target();
        let mut moved = false;
        for k in 0..2 {
            let (f, q) = self.coil_now[k];
            let (tf, tq) = ct[k];
            if (tf / f - 1.0).abs() > 1e-4 || (tq - q).abs() > 1e-4 {
                self.coil_now[k] = (f * (tf / f).powf(self.gain_k), q + (tq - q) * self.gain_k);
                moved = true;
            }
        }
        if moved {
            self.design_coils();
        }
    }

    /// Decay times of a note at `fret` (or a harmonic) on string `s`.
    fn decay(&self, s: usize, fret: f32, node: u8, palm: f32) -> (f32, f32) {
        let st = &self.settings;
        let spec = st.spec();
        let f_open = key_hz(self.strs[s].key as f32, st.a4);
        let f = f_open * node.max(1) as f32 * 2f32.powf(fret.max(0.0) / 12.0);
        let flat = st.flat();
        let (mut lo, mut hi) = (spec.t60_low, spec.t60_high);
        if flat && !spec.flat {
            lo *= 0.55;
            hi = 0.16;
        } else if !flat && spec.flat {
            lo *= 1.8;
            hi = 0.55;
        }
        // Lower notes ring longer; a fretted note a little shorter than
        // an open string.
        lo *= (41.2 / f).powf(0.35);
        if fret > 0.25 && node == 0 {
            lo *= 0.85;
        }
        // The neck's dead spot.
        let (fm, depth) = spec.neck_mode;
        let x = (f / fm).log2() / 0.09;
        lo *= 1.0 - depth * (-x * x).exp();
        // Old strings lose their highs first.
        lo *= 1.0 - 0.35 * st.age;
        hi *= 1.0 - 0.8 * st.age.powf(0.8);
        // Palm mute.
        let pm = palm.clamp(0.0, 1.0);
        lo += (0.22 - lo) * pm.powf(0.6);
        hi += (0.02 - hi) * pm.powf(0.4);
        (lo.max(0.02), hi.clamp(0.008, lo))
    }

    fn free_slot(&mut self, s: usize) -> usize {
        let base = s * SLOTS;
        if let Some(i) = (base..base + SLOTS).find(|&i| !self.voices[i].on) {
            return i;
        }
        // All three are fading: the quietest makes room.
        let i = (base..base + SLOTS)
            .min_by(|&a, &b| self.voices[a].level.total_cmp(&self.voices[b].level))
            .unwrap();
        self.voices[i].reset();
        i
    }

    #[allow(clippy::too_many_arguments)]
    fn start(
        &mut self,
        s: usize,
        fret: f32,
        node: u8,
        velocity: f32,
        position: f32,
        style: Style,
        palm: f32,
        dead: bool,
    ) {
        if let Some(i) = self.current[s] {
            // The finger or pick stops the ringing string as it plucks.
            self.voices[i].fade_out(if style == Style::Pick { 5.0 } else { 9.0 });
        }
        let st = self.settings;
        let spec = st.spec();
        let flat = st.flat();
        let vel = velocity.clamp(0.0, 1.0);
        let v = (1.0 - st.dynamics) * 0.72 + st.dynamics * vel;
        let amp = v.powf(1.25).max(0.02);
        let pick = style == Style::Pick;
        let width = if pick == (spec.style == Style::Pick) {
            spec.width_ms
        } else if pick {
            (0.25, 0.7)
        } else {
            (2.2, 5.0)
        };
        let width_ms = width.1 + (width.0 - width.1) * v;
        let (t60_low, t60_high) = if dead {
            (0.035, 0.01)
        } else {
            self.decay(s, fret, node, palm)
        };
        let n = self.settings.layout.strings;
        let frac = s as f32 / (n - 1).max(1) as f32;
        let pos = |p: &crate::voices::Pickup| p.pos_low + (p.pos_high - p.pos_low) * frac;
        let attack = if flat && spec.attack != Attack::Flat {
            Attack::Flat
        } else if pick && spec.attack != Attack::Pick {
            Attack::Pick
        } else {
            spec.attack
        };
        let clips = attack_clips(attack);
        self.rr = self.rr.wrapping_add(1);
        let clip = clips[(self.rr as usize) % clips.len()];
        let (clearance, contact, clank) = if flat && !spec.flat {
            (spec.clearance * 1.1, 0.5, spec.clank * 0.3)
        } else {
            (spec.clearance, spec.contact, spec.clank)
        };
        let ps = PluckSpec {
            f_open: key_hz(self.strs[s].key as f32, st.a4),
            slack: self.strs[s].slack,
            b: self.strs[s].b,
            fret,
            harmonic: node,
            velocity: amp * if node > 0 { 0.8 } else { 1.0 },
            position: position.clamp(0.02, 0.48),
            width_ms: if node > 0 { width_ms * 0.7 } else { width_ms },
            palm,
            dead,
            t60_low,
            t60_high,
            clearance: if dead { 10.0 } else { clearance },
            contact,
            clank: if pick { clank * 1.2 } else { clank },
            pickup: [pos(&spec.neck), pos(&spec.bridge)],
            nonlinear: [spec.neck.nonlinear, spec.bridge.nonlinear],
            fretless: spec.fretless,
            flat,
            attack: clip,
            attack_level: spec.attack_level * if pick { 1.3 } else { 1.0 },
            noise: st.noise,
        };
        let i = self.free_slot(s);
        let bend = self.bends[s];
        let voice = &mut self.voices[i];
        voice.set_bend(bend);
        voice.pluck(&ps);
        self.current[s] = Some(i);
        if node == 0 {
            self.last_fret[s] = fret;
        }
        if dead {
            let c = transients::DEAD[(self.rr as usize) % transients::DEAD.len()];
            self.noise(c, 0.6 * OUT_UNIT * amp);
        }
    }

    fn noise(&mut self, clip: Clip, gain: f32) {
        if gain <= 0.0 {
            return;
        }
        let i = self.next_noise;
        self.next_noise = (i + 1) % self.noises.len();
        let speed = 1.0 + 0.06 * self.rng.next();
        self.noises[i].start_at(clip, self.sr, gain, speed);
    }

    fn string_ok(&self, s: u8) -> Option<usize> {
        let s = s as usize;
        (s < self.settings.layout.strings).then_some(s)
    }

    pub fn apply(&mut self, ev: StringEvent) {
        match ev {
            StringEvent::Pluck {
                string,
                semitone,
                velocity,
                position,
                style,
                palm_mute,
            } => {
                if let Some(s) = self.string_ok(string) {
                    let fret = semitone.min(FRETS) as f32;
                    self.start(s, fret, 0, velocity, position, style, palm_mute, false);
                }
            }
            StringEvent::Legato {
                string,
                to_semitone,
                kind,
            } => {
                let Some(s) = self.string_ok(string) else {
                    return;
                };
                let to = to_semitone.min(FRETS) as f32;
                match self.current[s] {
                    Some(i) if self.voices[i].on && self.voices[i].damp != Damp::Gone => {
                        let (lo, hi) = self.decay(s, to, 0, self.settings.mute);
                        self.voices[i].legato(to, kind, lo, hi);
                        self.last_fret[s] = to;
                    }
                    _ => {
                        // A hammer-on from nowhere: the finger sounds the
                        // note on its own, softly.
                        let style = self.settings.spec().style;
                        let pos = self.settings.pluck_position();
                        self.start(s, to, 0, 0.35, pos, style, self.settings.mute, false);
                    }
                }
            }
            StringEvent::SlideOut { string, ms } => {
                if let Some(i) = self.string_ok(string).and_then(|s| self.current[s]) {
                    self.voices[i].slide_out(ms);
                }
            }
            StringEvent::Dead { string, velocity } => {
                if let Some(s) = self.string_ok(string) {
                    let fret = self.last_fret[s];
                    let style = self.settings.spec().style;
                    let pos = self.settings.pluck_position();
                    self.start(s, fret, 0, velocity, pos, style, 0.0, true);
                }
            }
            StringEvent::Harmonic {
                string,
                node,
                velocity,
            } => {
                if let Some(s) = self.string_ok(string) {
                    let node = node.clamp(2, 8);
                    let style = self.settings.spec().style;
                    let pos = self.settings.pluck_position();
                    self.start(s, 0.0, node, velocity, pos, style, 0.0, false);
                }
            }
            StringEvent::Mute { string, ms } => {
                if let Some(s) = self.string_ok(string) {
                    for i in s * SLOTS..(s + 1) * SLOTS {
                        self.voices[i].mute(ms);
                    }
                }
            }
            StringEvent::Release { string } => {
                if let Some(i) = self.string_ok(string).and_then(|s| self.current[s]) {
                    let v = &mut self.voices[i];
                    if v.on && v.damp == Damp::Ring {
                        let amp = v.amp;
                        v.release();
                        let c = transients::RELEASE[(self.rr as usize) % 3];
                        self.rr = self.rr.wrapping_add(1);
                        let g = 0.15 * OUT_UNIT * self.settings.noise * amp.min(1.5);
                        self.noise(c, g);
                    }
                }
            }
            StringEvent::Noise { kind } => {
                let n = self.settings.noise;
                self.rr = self.rr.wrapping_add(1);
                let r = self.rr as usize;
                match kind {
                    NoiseKind::FretSqueak => {
                        let k = if self.settings.flat() { 0.4 } else { 1.0 };
                        self.noise(transients::SQUEAK[r % 2], 0.25 * OUT_UNIT * n * k)
                    }
                    NoiseKind::StringRelease => {
                        self.noise(transients::RELEASE[r % 3], 0.2 * OUT_UNIT * n)
                    }
                    NoiseKind::HandMute => self.noise(transients::HANDMUTE[0], 0.3 * OUT_UNIT * n),
                }
            }
        }
    }

    pub fn bend(&mut self, string: u8, semitones: f32) {
        if let Some(s) = self.string_ok(string) {
            self.bends[s] = semitones;
            for i in s * SLOTS..(s + 1) * SLOTS {
                self.voices[i].set_bend(semitones);
            }
        }
    }

    pub fn all_off(&mut self, hard: bool) {
        for v in self.voices.iter_mut() {
            if hard {
                v.fade_out(3.0);
            } else {
                v.release();
            }
        }
        if hard {
            for n in self.noises.iter_mut() {
                n.stop();
            }
            self.current = [None; MAX_STRINGS];
        }
    }

    /// Render the DI (mono) into `out`.
    pub fn render(&mut self, out: &mut [f32]) {
        for o in out.iter_mut() {
            if self.clock % CTL as u64 == 0 {
                self.control();
            }
            self.clock += 1;
            let (mut n, mut b) = (0.0f32, 0.0f32);
            for v in self.voices.iter_mut() {
                if v.on {
                    let (a, c) = v.tick();
                    n += a;
                    b += c;
                }
            }
            let neck = self.growl[0].tick(self.coil[0].tick(n));
            let bridge = self.growl[1].tick(self.coil[1].tick(b));
            let mut x = neck * self.blend[0] + bridge * self.blend[1];
            for p in self.noises.iter_mut() {
                if p.active() {
                    x += p.tick();
                }
            }
            x = two(&mut self.body, x) * self.spec_gain * CAL;
            // DC from the frets and the field.
            let y = x - self.dc.0 + self.dc_a * self.dc.1;
            self.dc = (x, y);
            *o = self.lowend.tick(y) * self.out_gain;
        }
    }
}

impl EventSink for Strings {
    fn event(&mut self, _offset: u32, event: StringEvent) {
        self.apply(event);
    }
    fn bend(&mut self, _offset: u32, string: u8, semitones: f32) {
        Strings::bend(self, string, semitones);
    }
    fn all_off(&mut self, _offset: u32, hard: bool) {
        Strings::all_off(self, hard);
    }
}

#[derive(Clone, Copy, Debug)]
enum Item {
    Ev(StringEvent),
    Bend(u8, f32),
    AllOff(bool),
}

/// A block's events, in time order (no allocation after `new`).
pub struct Queue {
    items: Vec<(u32, u32, Item)>,
    seq: u32,
    frames: u32,
}

const QUEUE: usize = 2048;

impl Queue {
    fn new() -> Queue {
        Queue {
            items: Vec::with_capacity(QUEUE),
            seq: 0,
            frames: 0,
        }
    }
    fn push(&mut self, offset: u32, it: Item) {
        if self.items.len() < QUEUE {
            let at = offset.min(self.frames.saturating_sub(1));
            self.items.push((at, self.seq, it));
            self.seq = self.seq.wrapping_add(1);
        }
    }
}

impl EventSink for Queue {
    fn event(&mut self, offset: u32, event: StringEvent) {
        self.push(offset, Item::Ev(event));
    }
    fn bend(&mut self, offset: u32, string: u8, semitones: f32) {
        self.push(offset, Item::Bend(string, semitones));
    }
    fn all_off(&mut self, offset: u32, hard: bool) {
        self.push(offset, Item::AllOff(hard));
    }
}

/// A performer and the strings: MIDI in, DI out.
pub struct Engine {
    pub strings: Strings,
    performer: Box<dyn Performer>,
    queue: Queue,
    config: Option<PlayConfig>,
}

impl Engine {
    pub fn new(sr: f32, performer: Box<dyn Performer>) -> Engine {
        Engine {
            strings: Strings::new(sr),
            performer,
            queue: Queue::new(),
            config: None,
        }
    }

    pub fn reset(&mut self) {
        self.strings.reset();
        self.performer.reset();
        self.config = None;
    }

    pub fn busy(&self) -> bool {
        self.strings.busy()
    }

    /// One block: the parameter values, the block's notes, the output.
    pub fn process(&mut self, values: &[f32], notes: &[Note], l: &mut [f32], r: &mut [f32]) {
        let s = Settings::from_values(values);
        self.strings.set(s);
        let cfg = s.play_config(self.strings.sample_rate());
        if self.config != Some(cfg) {
            self.performer.configure(&cfg);
            self.config = Some(cfg);
        }
        let n = l.len().min(r.len());
        self.queue.items.clear();
        self.queue.frames = n as u32;
        for note in notes {
            self.performer.midi(note, &mut self.queue);
        }
        self.performer.advance(n as u32, &mut self.queue);
        sort_events(&mut self.queue.items, |e| (e.0, e.1));
        let mut pos = 0usize;
        for k in 0..self.queue.items.len() {
            let (at, _, it) = self.queue.items[k];
            let at = (at as usize).min(n);
            if at > pos {
                self.strings.render(&mut l[pos..at]);
                pos = at;
            }
            match it {
                Item::Ev(e) => self.strings.apply(e),
                Item::Bend(st, v) => self.strings.bend(st, v),
                Item::AllOff(h) => self.strings.all_off(h),
            }
        }
        if pos < n {
            self.strings.render(&mut l[pos..n]);
        }
        r[..n].copy_from_slice(&l[..n]);
    }
}
