//! NIRUNAM: an amp modeler for the NIRUX desktop that plays Neural Amp
//! Modeler (`.nam`) captures, as shared on tone3000.com, through cabinet
//! impulse responses. CLAP and VST3 (it loads files, so no LV2).
pub mod display;
pub mod params;
pub mod tone;
// The engine lives in niruaudio's shared engines since 0.49 (NIRURIG
// plays NAM captures too); the old module names stay.
pub use niruaudio::engines::nam::model as nam;
pub use niruaudio::engines::nam::{cab, engine, json, resample, wav};

use engine::{AmpEngine, CabEngine, Loader, Mailbox, MAXB};
use niruaudio::dsp::{db_to_gain, Ramp};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tone::{Cut, DcBlock, Delay, Eq, Gate};

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-clean-di.toml"),
    include_str!("../presets/07-ambient-clean.toml"),
    include_str!("../presets/13-post-punk-jangle.toml"),
    include_str!("../presets/09-crunch-rhythm.toml"),
    include_str!("../presets/03-doom-wall.toml"),
    include_str!("../presets/11-funeral-doom.toml"),
    include_str!("../presets/04-death-tight.toml"),
    include_str!("../presets/05-sludge-fuzz.toml"),
    include_str!("../presets/08-black-buzz.toml"),
    include_str!("../presets/15-lead-wail.toml"),
    include_str!("../presets/06-bass-grind.toml"),
    include_str!("../presets/14-doom-bass.toml"),
    include_str!("../presets/10-ritual-drone.toml"),
    include_str!("../presets/12-industrial-grind.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUNAM",
    slug: "nirunam",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Neural amp models (NAM) and cabinet impulse responses, with a TONE3000 library",
    clap_id: "io.github.nirucon.nirunam",
    clap_features: &["audio-effect", "distortion", "mono", "stereo"],
    vst3_cid: [
        0x88, 0x5c, 0x1a, 0x14, 0x30, 0x9b, 0x4b, 0xe3, 0x80, 0xf6, 0x48, 0x68, 0x3e, 0xeb, 0x5e,
        0x4f,
    ],
    vst3_category: "Fx|Distortion",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirunam",
    lv2_class: "lv2:AmplifierPlugin",
};

/// Text slots saved with the project.
pub const STRINGS: &[&str] = &["model", "ir"];

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    EditorSpec {
        width: 820.0,
        height: 480.0,
        tagline: "AMP MODELER",
        widgets: vec![
            Widget::Group {
                rect: R::new(16.0, 62.0, 392.0, 152.0),
                label: "",
            },
            Widget::File {
                slot: 0,
                rect: R::new(32.0, 92.0, 360.0, 36.0),
                label: "Amp model",
                exts: &["nam"],
                library: "nam",
                link: Some(("Get models at tone3000.com", "https://www.tone3000.com")),
            },
            Widget::File {
                slot: 1,
                rect: R::new(32.0, 160.0, 256.0, 36.0),
                label: "Cabinet IR",
                exts: &["wav"],
                library: "ir",
                link: Some(("Get IRs at tone3000.com", "https://www.tone3000.com")),
            },
            Widget::Toggle {
                param: CAB,
                rect: R::new(300.0, 167.0, 92.0, 22.0),
                label: "Cab",
            },
            Widget::Display {
                rect: R::new(420.0, 62.0, 384.0 - display::BARS_W, 152.0),
                id: 0,
            },
            Widget::Display {
                rect: R::new(804.0 - display::BARS_W, 62.0, display::BARS_W, 152.0),
                id: 1,
            },
            Widget::Group {
                rect: R::new(16.0, 226.0, 788.0, 150.0),
                label: "",
            },
            knob(INPUT, 70.0, 296.0, 50.0, "Input"),
            knob(GATE, 158.0, 296.0, 50.0, "Gate"),
            knob(TIGHT, 246.0, 296.0, 50.0, "Tight"),
            knob(BASS, 350.0, 296.0, 62.0, "Bass"),
            knob(MID, 442.0, 296.0, 62.0, "Mid"),
            knob(TREBLE, 534.0, 296.0, 62.0, "Treble"),
            knob(PRESENCE, 626.0, 296.0, 62.0, "Presence"),
            knob(OUTPUT, 734.0, 296.0, 62.0, "Output"),
            Widget::Group {
                rect: R::new(16.0, 388.0, 788.0, 80.0),
                label: "",
            },
            Widget::Switch {
                param: MODE,
                rect: R::new(36.0, 420.0, 168.0, 26.0),
                label: "Mode",
            },
            Widget::Toggle {
                param: NORMALIZE,
                rect: R::new(252.0, 422.0, 132.0, 22.0),
                label: "Normalize",
            },
            knob(HICUT, 534.0, 426.0, 34.0, "High cut"),
            knob(MIX, 734.0, 426.0, 34.0, "Mix"),
        ],
        ..Default::default()
    }
}

/// `widen` when no mono to stereo crossfade runs.
const WIDEN_END: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fade {
    Steady,
    /// Fading out before swapping in a new model.
    Out,
}

pub struct NiruNam {
    shared: Arc<Shared>,
    sr: f32,
    amp: Option<Box<AmpEngine>>,
    cab: Option<Box<CabEngine>>,
    amp_box: Arc<Mailbox<AmpEngine>>,
    cab_box: Arc<Mailbox<CabEngine>>,
    _loader: Loader,
    /// Rendering offline: deliveries are waited for (1.6.3).
    offline: bool,
    /// Reported latency (a 48 kHz model at this host rate).
    latency: usize,
    gate: [Gate; 2],
    tight: [Cut; 2],
    eq: [Eq; 2],
    hicut: [Cut; 2],
    dc: [DcBlock; 2],
    bypass: [Delay; 2],
    dry_delay: [Delay; 2],
    input: Ramp,
    output: Ramp,
    mix: Ramp,
    norm: Ramp,
    cab_mix: Ramp,
    fade: Ramp,
    fade_state: Fade,
    cab_live: bool,
    /// The cabinet a new one crosses over from (30 ms), and the cross.
    cab_prev: Option<Box<CabEngine>>,
    cab_xf: Ramp,
    wet_prev: [Vec<f32>; 2],
    /// Mono in the last block; after a switch to stereo, samples since it
    /// (the right side fades over from the left while its own model,
    /// filters and cabinet, idle in mono, settle).
    was_mono: bool,
    widen: u32,
    /// Tests: play as before 0.6 (no crossfade).
    #[cfg(test)]
    pub(crate) widen_off_for_test: bool,
    dry: [Vec<f32>; 2],
    wet: [Vec<f32>; 2],
    gain: [Vec<f32>; 2],
    ramp: Vec<f32>,
}

impl NiruNam {
    fn ramp(sr: f32, ms: f32, v: f32) -> Ramp {
        let mut r = Ramp::new(v);
        r.set_len((sr * ms * 0.001) as u32);
        r
    }

    /// Rendering faster than real time: wait (at most 30 s) until the
    /// loader has handed over the model and IR the text slots name, so
    /// they come in at the same sample in every render (a render right
    /// after opening a project played the first blocks without them
    /// before 1.6.3).
    fn wait_offline(&self) {
        let (shared, l) = (&self.shared, &self._loader);
        niruaudio::settle::wait(|| {
            l.settled.is(shared.strings_gen.load(Ordering::Acquire))
                || l.quit.load(Ordering::Acquire)
        });
    }

    /// The amp engine now playing (for tests).
    pub fn has_model(&self) -> bool {
        self.amp.is_some()
    }

    pub fn has_ir(&self) -> bool {
        self.cab.is_some()
    }

    fn run(&mut self, values: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mono = values[MODE] < 0.5;
        let chans = if mono { 1 } else { 2 };
        if mono {
            for (a, b) in l.iter_mut().zip(r.iter()) {
                *a = 0.5 * (*a + b);
            }
        } else if self.was_mono {
            self.widen = 0;
            #[cfg(test)]
            if self.widen_off_for_test {
                self.widen = WIDEN_END;
            }
        }
        self.was_mono = mono;
        // New engines: fade the model out, swap, fade back in.
        if self.amp_box.pending() && self.fade_state == Fade::Steady {
            self.fade_state = Fade::Out;
            self.fade.set(0.0);
        }
        if self.fade_state == Fade::Out
            && !self.fade.is_moving()
            && if self.offline {
                self.amp_box.take_wait(&mut self.amp)
            } else {
                self.amp_box.take(&mut self.amp)
            }
        {
            self.fade_state = Fade::Steady;
            self.fade.set(1.0);
            for c in 0..2 {
                self.dc[c].reset();
                self.dry_delay[c].reset();
                self.bypass[c].reset();
            }
        }
        // A new cabinet (or none) while one sounds crosses over from it in
        // 30 ms; otherwise it comes in at once.
        if self.cab_prev.is_some() && !self.cab_xf.is_moving() {
            // The cross is over: the old one goes back to the loader.
            if self.offline {
                self.cab_box.give_back_wait(&mut self.cab_prev);
            } else {
                self.cab_box.give_back(&mut self.cab_prev);
            }
        }
        if self.cab_box.pending() && self.cab_prev.is_none() {
            let sounding =
                self.cab.is_some() && (self.cab_mix.is_moving() || self.cab_mix.value() > 0.0);
            if sounding {
                let mut incoming = None;
                let took = if self.offline {
                    self.cab_box.take_wait(&mut incoming)
                } else {
                    self.cab_box.take(&mut incoming)
                };
                if took {
                    self.cab_prev = std::mem::replace(&mut self.cab, incoming);
                    self.cab_live = false;
                    self.cab_xf.reset(0.0);
                    self.cab_xf.set(1.0);
                }
            } else if if self.offline {
                self.cab_box.take_wait(&mut self.cab)
            } else {
                self.cab_box.take(&mut self.cab)
            } {
                self.cab_live = false;
            }
        }
        let latency = self.amp.as_ref().map(|a| a.latency).unwrap_or(self.latency);
        // Smoothed gains.
        self.input.set(db_to_gain(values[INPUT]));
        self.output.set(db_to_gain(values[OUTPUT]));
        self.mix.set(values[MIX] * 0.01);
        let norm_db = match &self.amp {
            Some(a) if values[NORMALIZE] >= 0.5 => a.norm_db,
            _ => 0.0,
        };
        self.norm.set(db_to_gain(norm_db));
        let cab_on = values[CAB] >= 0.5 && self.cab.is_some();
        self.cab_mix.set(if cab_on { 1.0 } else { 0.0 });
        let eq = [values[BASS], values[MID], values[TREBLE], values[PRESENCE]];
        let bufs: [&mut [f32]; 2] = [l, r];
        let [l, r] = bufs;
        for (c, x) in [&mut *l, &mut *r].into_iter().enumerate().take(chans) {
            self.dry[c][..n].copy_from_slice(x);
        }
        // Input gain, the same ramp for both channels.
        for v in self.ramp[..n].iter_mut() {
            *v = self.input.next();
        }
        for (c, x) in [&mut *l, &mut *r].into_iter().enumerate().take(chans) {
            for (v, g) in x.iter_mut().zip(&self.ramp[..n]) {
                *v *= g;
            }
            self.tight[c].run(values[TIGHT], x);
            self.gate[c].run(values[GATE], x, &mut self.gain[c][..n]);
            match self.amp.as_mut() {
                Some(a) => a.process(c, x),
                None => self.bypass[c].run(self.latency, x),
            }
            self.dc[c].run(x);
        }
        // Gate, model fade and loudness normalisation.
        for k in 0..n {
            self.ramp[k] = self.fade.next() * self.norm.next();
        }
        for (c, x) in [&mut *l, &mut *r].into_iter().enumerate().take(chans) {
            for ((v, g), f) in x.iter_mut().zip(&self.gain[c][..n]).zip(&self.ramp[..n]) {
                *v *= g * f;
            }
            self.eq[c].set(eq);
            if !self.eq[c].flat() {
                self.eq[c].run(x);
            }
        }
        // The cabinet, crossfaded when switched.
        let cab_active = self.cab_mix.is_moving() || self.cab_mix.value() > 0.0;
        let crossing = self.cab_prev.is_some() && self.cab_xf.is_moving();
        if cab_active && (self.cab.is_some() || crossing) {
            let [wl, wr] = &mut self.wet;
            wl[..n].copy_from_slice(l);
            if chans == 2 {
                wr[..n].copy_from_slice(r);
            }
            if let Some(cab) = self.cab.as_mut() {
                if !self.cab_live {
                    cab.conv.reset();
                    self.cab_live = true;
                }
                cab.conv.process(&mut wl[..n], &mut wr[..n], mono);
            }
            if let (Some(prev), true) = (self.cab_prev.as_mut(), crossing) {
                let [pl, pr] = &mut self.wet_prev;
                pl[..n].copy_from_slice(l);
                if chans == 2 {
                    pr[..n].copy_from_slice(r);
                }
                prev.conv.process(&mut pl[..n], &mut pr[..n], mono);
                for k in 0..n {
                    let w = self.cab_xf.next();
                    wl[k] = pl[k] + w * (wl[k] - pl[k]);
                    wr[k] = pr[k] + w * (wr[k] - pr[k]);
                }
            }
            for k in 0..n {
                let m = self.cab_mix.next();
                l[k] += m * (wl[k] - l[k]);
                if chans == 2 {
                    r[k] += m * (wr[k] - r[k]);
                }
            }
        } else {
            self.cab_live = false;
            for _ in 0..n {
                self.cab_mix.next();
            }
        }
        // High cut, dry/wet (the dry path delayed like the model), output.
        for (c, x) in [&mut *l, &mut *r].into_iter().enumerate().take(chans) {
            self.hicut[c].run(values[HICUT], x);
            self.dry_delay[c].run(latency, &mut self.dry[c][..n]);
        }
        for k in 0..n {
            let m = self.mix.next();
            let g = self.output.next();
            l[k] = g * (self.dry[0][k] + m * (l[k] - self.dry[0][k]));
            if chans == 2 {
                r[k] = g * (self.dry[1][k] + m * (r[k] - self.dry[1][k]));
            }
        }
        if mono {
            r.copy_from_slice(l);
        } else if self.widen < WIDEN_END {
            // Mono to stereo: the right side idled in mono, so its model,
            // filters and cabinet hold an old state. It plays the left side
            // for 100 ms, then fades over to its own in 150 ms.
            let (wait, len) = (0.1 * self.sr, 0.15 * self.sr);
            for (a, b) in l.iter().zip(r.iter_mut()) {
                let t = ((self.widen as f32 - wait) / len).clamp(0.0, 1.0);
                let w = t * t * (3.0 - 2.0 * t);
                *b = a + w * (*b - a);
                self.widen = self.widen.saturating_add(1);
            }
            if self.widen as f32 >= wait + len {
                self.widen = WIDEN_END;
            }
        }
    }
}

impl Plugin for NiruNam {
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = INFO;
        &I
    }

    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }

    fn factory_presets() -> &'static [&'static str] {
        FACTORY
    }

    fn editor() -> EditorSpec {
        editor_spec()
    }

    fn strings() -> &'static [&'static str] {
        STRINGS
    }

    fn scope_len() -> usize {
        engine::SCOPE_LEN
    }

    fn lv2() -> bool {
        false
    }

    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sample_rate.max(8000.0);
        let amp_box = Arc::new(Mailbox::default());
        let cab_box = Arc::new(Mailbox::default());
        let loader = engine::spawn(shared.clone(), sr, amp_box.clone(), cab_box.clone());
        let latency = resample::pair_latency(sr.round() as u32, engine::NOMINAL_RATE);
        let two = |f: &dyn Fn() -> Delay| [f(), f()];
        NiruNam {
            shared,
            sr,
            amp: None,
            cab: None,
            amp_box,
            cab_box,
            _loader: loader,
            offline: false,
            latency,
            gate: [Gate::new(sr), Gate::new(sr)],
            tight: [Cut::new(sr, true), Cut::new(sr, true)],
            eq: [Eq::new(sr), Eq::new(sr)],
            hicut: [Cut::new(sr, false), Cut::new(sr, false)],
            dc: [DcBlock::new(sr), DcBlock::new(sr)],
            bypass: two(&|| Delay::new(latency)),
            dry_delay: two(&|| Delay::new(4096)),
            input: Self::ramp(sr, 20.0, 1.0),
            output: Self::ramp(sr, 20.0, 1.0),
            mix: Self::ramp(sr, 20.0, 1.0),
            norm: Self::ramp(sr, 30.0, 1.0),
            cab_mix: Self::ramp(sr, 15.0, 0.0),
            fade: Self::ramp(sr, 12.0, 1.0),
            fade_state: Fade::Steady,
            cab_live: false,
            cab_prev: None,
            cab_xf: Self::ramp(sr, 30.0, 1.0),
            wet_prev: [vec![0.0; MAXB], vec![0.0; MAXB]],
            was_mono: false,
            widen: WIDEN_END,
            #[cfg(test)]
            widen_off_for_test: false,
            dry: [vec![0.0; MAXB], vec![0.0; MAXB]],
            wet: [vec![0.0; MAXB], vec![0.0; MAXB]],
            gain: [vec![0.0; MAXB], vec![0.0; MAXB]],
            ramp: vec![0.0; MAXB],
        }
    }

    fn reset(&mut self) {
        for c in 0..2 {
            self.gate[c].reset();
            self.tight[c].reset();
            self.eq[c].reset();
            self.hicut[c].reset();
            self.dc[c].reset();
            self.bypass[c].reset();
            self.dry_delay[c].reset();
        }
        if let Some(c) = self.cab.as_mut() {
            c.conv.reset();
        }
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.offline = ctx.transport.offline;
        if self.offline {
            self.wait_offline();
        }
        let n = l.len();
        let mut at = 0;
        while at < n {
            let e = (at + MAXB).min(n);
            self.run(values, &mut l[at..e], &mut r[at..e]);
            at = e;
        }
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }

    fn tail_samples(&self) -> u32 {
        let ir = self.shared.scope[engine::S_IR_LEN].get();
        let lat = self.amp.as_ref().map(|a| a.latency).unwrap_or(self.latency);
        (ir.max(0.0) * self.sr) as u32 + lat as u32 + (0.1 * self.sr) as u32
    }

    fn latency(&self) -> u32 {
        self.latency as u32
    }
}

niruaudio::export_plugin!(NiruNam);

#[cfg(test)]
mod tests;
