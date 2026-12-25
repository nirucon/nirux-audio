//! NIRUSPACE: a convolution reverb for impulse responses of real spaces
//! (churches, tunnels, shelters, tanks, stairwells), recorded with its own
//! capture tool or loaded from any WAV file, plus built-in spaces made
//! from seeds. CLAP and VST3 (it loads files, so no LV2).
// The convolver and the IR tools live in the kit so other plugins
// (NIRUDAMB) use them too; NIRUSPACE uses them unchanged.
pub use niruaudio::engines::space::{conv, fft, ir};
pub mod display;
pub mod engine;
pub mod params;
pub mod resample;
pub mod sweep;
pub mod wav;

use engine::{Capture, Engine, Link, Loader};
use niruaudio::dsp::{db_to_gain, gain_to_db, Biquad, Ramp, Shape};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-stone-hall.toml"),
    include_str!("../presets/03-cathedral-tail.toml"),
    include_str!("../presets/11-funeral-hall.toml"),
    include_str!("../presets/04-small-chamber.toml"),
    include_str!("../presets/05-dark-damped.toml"),
    include_str!("../presets/06-close-room.toml"),
    include_str!("../presets/14-crypt-whisper.toml"),
    include_str!("../presets/07-iron-tank.toml"),
    include_str!("../presets/08-long-tunnel.toml"),
    include_str!("../presets/12-bunker-snare.toml"),
    include_str!("../presets/13-abyssal-tank.toml"),
    include_str!("../presets/16-ritual-tunnel.toml"),
    include_str!("../presets/09-reverse-swell.toml"),
    include_str!("../presets/15-reverse-cathedral.toml"),
    include_str!("../presets/10-wide-ambience.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUSPACE",
    slug: "niruspace",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Convolution reverb with your own impulse responses and a tool to record them",
    clap_id: "io.github.nirucon.niruspace",
    clap_features: &["audio-effect", "reverb", "stereo"],
    vst3_cid: [
        0xba, 0x80, 0xfb, 0xfb, 0xdd, 0x39, 0x4c, 0x5e, 0x93, 0x03, 0x53, 0xcc, 0x39, 0xaa, 0x7f,
        0x80,
    ],
    vst3_category: "Fx|Reverb",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niruspace",
    lv2_class: "lv2:ReverbPlugin",
};

/// Text slots saved with the project: the response file, and a recording
/// of the sweep to turn into one (emptied once done).
pub const STRINGS: &[&str] = &["ir", "recording"];

/// The longest block processed at once.
const MAXB: usize = 512;

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let (row1, big) = (386.0, 60.0);
    let (row_a, row_b, small) = (372.0, 460.0, 46.0);
    EditorSpec {
        width: 900.0,
        height: 520.0,
        tagline: "CONVOLUTION SPACE",
        widgets: vec![
            Widget::Display {
                rect: R::new(16.0, 62.0, 560.0, 160.0),
                id: display::IR_VIEW,
            },
            Widget::Display {
                rect: R::new(584.0, 62.0, 300.0, 124.0),
                id: display::CAPTURE_VIEW,
            },
            Widget::File {
                slot: 1,
                rect: R::new(584.0, 202.0, 300.0, 22.0),
                label: "Make IR from a recorded sweep",
                exts: &["wav"],
                library: engine::RECORDINGS,
                link: None,
            },
            // The space.
            Widget::Group {
                rect: R::new(16.0, 234.0, 868.0, 68.0),
                label: "",
            },
            Widget::Switch {
                param: SPACE,
                rect: R::new(30.0, 264.0, 510.0, 24.0),
                label: "Space",
            },
            Widget::File {
                slot: 0,
                rect: R::new(556.0, 260.0, 314.0, 30.0),
                label: "Impulse response file",
                exts: &["wav"],
                library: engine::LIBRARY,
                link: None,
            },
            // The response's shape.
            Widget::Group {
                rect: R::new(16.0, 312.0, 420.0, 196.0),
                label: "Shape",
            },
            knob(PREDELAY, 72.0, row1, big, "Pre-delay"),
            knob(TRIM, 170.0, row1, big, "IR start"),
            knob(LENGTH, 268.0, row1, big, "Length"),
            knob(DECAY, 366.0, row1, big, "Decay"),
            Widget::Toggle {
                param: REVERSE,
                rect: R::new(40.0, 462.0, 150.0, 24.0),
                label: "Reverse",
            },
            // The reverb sound and the mix.
            Widget::Group {
                rect: R::new(444.0, 312.0, 440.0, 196.0),
                label: "Reverb",
            },
            knob(LOW_CUT, 488.0, row_a, small, "Low cut"),
            knob(HIGH_CUT, 559.0, row_a, small, "High cut"),
            knob(WIDTH, 630.0, row_a, small, "Width"),
            knob(SPREAD, 701.0, row_a, small, "Spread"),
            knob(DUCKING, 772.0, row_a, small, "Ducking"),
            knob(MIX, 840.0, row_a, small, "Mix"),
            Widget::Toggle {
                param: SWAP,
                rect: R::new(470.0, 450.0, 150.0, 24.0),
                label: "Swap L/R",
            },
            Widget::Reduction {
                rect: R::new(668.0, 456.0, 96.0, 10.0),
            },
            knob(OUTPUT, 840.0, row_b, small, "Output"),
        ],
        ..Default::default()
    }
}

/// How long an old response and a new one cross (equal power).
const XFADE_S: f32 = 1.5;

pub struct NiruSpace {
    shared: Arc<Shared>,
    link: Arc<Link>,
    _loader: Loader,
    sr: f32,
    conv: Option<Box<Engine>>,
    /// The previous response, fed silence and faded out after a change.
    old: Option<Box<Engine>>,
    /// Waiting to go back to the loader.
    retire: Option<Box<Engine>>,
    fade: f32,
    fade_step: f32,
    /// Swap L/R, 0..1 while it crosses (below 0: not set yet).
    swap_x: f32,
    capture: Option<Box<Capture>>,
    // Pre-delay.
    line: [Vec<f32>; 2],
    wpos: usize,
    delay: f32,
    // Wet filters (cutoffs smoothed per block).
    lc: [Biquad; 2],
    hc: [Biquad; 2],
    lc_f: f32,
    hc_f: f32,
    hc_on: bool,
    // Ducking.
    env: f32,
    duck: f32,
    duck_db: f32,
    dry_g: Ramp,
    wet_g: Ramp,
    width: Ramp,
    dry: [Vec<f32>; 2],
    wet: [Vec<f32>; 2],
    tmp: [Vec<f32>; 2],
}

impl NiruSpace {
    fn ramp(sr: f32, v: f32) -> Ramp {
        let mut r = Ramp::new(v);
        r.set_len((sr * 0.02) as u32);
        r
    }

    /// Rendering faster than real time: wait (at most 30 s) until the
    /// loader has built the response for the settings now, so it starts
    /// at the same sample in every render (a render right after opening a
    /// project began dry for a varying few blocks before 1.6.2).
    fn wait_offline(&mut self) {
        use std::time::{Duration, Instant};
        let fp = engine::fingerprint(&self.shared);
        if self.link.settled.load(Ordering::Acquire) == fp && !self.link.fresh.is_full() {
            return;
        }
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(30)
            && !self.link.quit.load(Ordering::Acquire)
            && self.link.settled.load(Ordering::Acquire) != fp
        {
            std::thread::sleep(Duration::from_micros(500));
        }
    }

    /// Whether a response is playing (for tests and the snap).
    pub fn has_ir(&self) -> bool {
        self.conv.as_ref().is_some_and(|e| !e.conv.is_empty())
    }

    /// The playing response's length in samples.
    pub fn ir_len(&self) -> usize {
        self.conv.as_ref().map(|e| e.conv.len()).unwrap_or(0)
    }

    /// Take a new response from the loader; send the old one back after
    /// it has faded.
    fn swap_engines(&mut self) {
        if self.retire.is_some() {
            self.link.spent.give(&mut self.retire);
        }
        if self.old.is_some()
            && (self.fade <= 0.0 || self.old.as_ref().is_some_and(|o| o.conv.idle()))
            && self.retire.is_none()
        {
            self.retire = self.old.take();
            self.link.spent.give(&mut self.retire);
        }
        if !self.link.fresh.is_full() {
            return;
        }
        if self.old.is_some() {
            // Another change while fading: hurry the fade.
            self.fade_step = self.fade_step.max(1.0 / (0.03 * self.sr));
            return;
        }
        if self.retire.is_some() {
            return;
        }
        if let Some(new) = self.link.fresh.take(false) {
            self.old = self.conv.replace(new);
            // The old response keeps hearing the input and the two cross
            // at equal power over 1.5 s, so a rebuild (Decay, Length,
            // Start, Reverse, Spread) leaves no hole in the tail. The
            // first response comes in at once.
            self.fade = if self.old.is_some() { 1.0 } else { 0.0 };
            self.fade_step = 1.0 / (XFADE_S * self.sr);
        }
    }

    fn run(&mut self, v: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let sr = self.sr;
        self.dry[0][..n].copy_from_slice(l);
        self.dry[1][..n].copy_from_slice(r);
        // Pre-delay (smoothed, read with linear interpolation).
        let target = (v[PREDELAY] * 0.001 * sr).clamp(0.0, MAX_PREDELAY_MS * 0.001 * sr);
        let k = 1.0 - (-1.0 / (0.05 * sr)).exp();
        let size = self.line[0].len();
        for i in 0..n {
            self.delay += k * (target - self.delay);
            self.line[0][self.wpos] = l[i];
            self.line[1][self.wpos] = r[i];
            let d = self.delay;
            let di = (d as usize).min(size - 2);
            let fr = d - di as f32;
            let a = if self.wpos >= di {
                self.wpos - di
            } else {
                self.wpos + size - di
            };
            let b = if a == 0 { size - 1 } else { a - 1 };
            for c in 0..2 {
                let ln = &self.line[c];
                self.wet[c][i] = ln[a] + fr * (ln[b] - ln[a]);
            }
            self.wpos += 1;
            if self.wpos == size {
                self.wpos = 0;
            }
        }
        let [wl, wr] = &mut self.wet;
        let (wl, wr) = (&mut wl[..n], &mut wr[..n]);
        let [tl, tr] = &mut self.tmp;
        let (tl, tr) = (&mut tl[..n], &mut tr[..n]);
        if self.old.is_some() {
            tl.copy_from_slice(wl);
            tr.copy_from_slice(wr);
        }
        match self.conv.as_mut() {
            Some(e) => e.conv.process(wl, wr),
            None => {
                wl.fill(0.0);
                wr.fill(0.0);
            }
        }
        if let Some(o) = self.old.as_mut() {
            o.conv.process(tl, tr);
            for i in 0..n {
                let t = (1.0 - self.fade).clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
                let (go, gn) = (t.cos(), t.sin());
                wl[i] = gn * wl[i] + go * tl[i];
                wr[i] = gn * wr[i] + go * tr[i];
                self.fade -= self.fade_step;
            }
        }
        // Damping and low cut on the wet sound.
        let kf = 1.0 - (-(n as f32) / (0.03 * sr)).exp();
        let lc_t = v[LOW_CUT].clamp(LOW_CUT_OFF, 1000.0);
        let hc_t = if v[HIGH_CUT] >= HIGH_CUT_OFF - 1.0 {
            22000.0
        } else {
            v[HIGH_CUT]
        };
        self.lc_f += kf * (lc_t - self.lc_f);
        self.hc_f += kf * (hc_t - self.hc_f);
        if (self.lc_f - lc_t).abs() < 0.05 {
            self.lc_f = lc_t;
        }
        if (self.hc_f - hc_t).abs() < 1.0 {
            self.hc_f = hc_t;
        }
        let hc_on = self.hc_f < 19900.0;
        if hc_on && !self.hc_on {
            for f in self.hc.iter_mut() {
                f.reset();
            }
        }
        self.hc_on = hc_on;
        for c in 0..2 {
            self.lc[c].design(Shape::HighPass, sr, self.lc_f, 0.707, 0.0);
            if hc_on {
                self.hc[c].design(Shape::LowPass, sr, self.hc_f, 0.707, 0.0);
            }
        }
        for (c, x) in [&mut *wl, &mut *wr].into_iter().enumerate() {
            for s in x.iter_mut() {
                *s = self.lc[c].tick(*s);
            }
            if hc_on {
                for s in x.iter_mut() {
                    *s = self.hc[c].tick(*s);
                }
            }
        }
        // Swap L/R crosses over in 10 ms.
        let target = if v[SWAP] >= 0.5 { 1.0 } else { 0.0 };
        if self.swap_x < 0.0 {
            self.swap_x = target;
        }
        if self.swap_x != target {
            let step = 1.0 / (0.01 * sr);
            for i in 0..n {
                self.swap_x = if target > self.swap_x {
                    (self.swap_x + step).min(1.0)
                } else {
                    (self.swap_x - step).max(0.0)
                };
                let (a, b) = (wl[i], wr[i]);
                wl[i] = a + self.swap_x * (b - a);
                wr[i] = b + self.swap_x * (a - b);
            }
        } else if target > 0.5 {
            wl.swap_with_slice(wr);
        }
        // Ducking: 0 dB below -36 dBFS, the full depth from -12 dBFS.
        let att = 1.0 - (-1.0 / (0.005 * sr)).exp();
        let rel = 1.0 - (-1.0 / (0.3 * sr)).exp();
        let gk = 1.0 - (-1.0 / (0.02 * sr)).exp();
        let depth = 24.0 * v[DUCKING] / 100.0;
        let mix = v[MIX] / 100.0;
        let (ws, wc) = (mix * std::f32::consts::FRAC_PI_2).sin_cos();
        let out = db_to_gain(v[OUTPUT]);
        self.dry_g.set(wc * out);
        self.wet_g.set(ws * out);
        self.width.set(v[WIDTH] / 100.0);
        let mut want = 1.0;
        for i in 0..n {
            let x = self.dry[0][i].abs().max(self.dry[1][i].abs());
            let c = if x > self.env { att } else { rel };
            self.env += c * (x - self.env);
            if i % 16 == 0 {
                want = if depth > 0.0 {
                    let amount = ((gain_to_db(self.env) + 36.0) / 24.0).clamp(0.0, 1.0);
                    db_to_gain(-depth * amount)
                } else {
                    1.0
                };
            }
            self.duck += gk * (want - self.duck);
            let w = self.width.next();
            let m = 0.5 * (wl[i] + wr[i]);
            let s = 0.5 * (wl[i] - wr[i]) * w;
            let (a, b) = (m + s, m - s);
            let dg = self.dry_g.next();
            let wg = self.wet_g.next() * self.duck;
            l[i] = dg * self.dry[0][i] + wg * a;
            r[i] = dg * self.dry[1][i] + wg * b;
        }
        self.duck_db = -gain_to_db(self.duck).min(0.0);
    }

    /// The capture owns the output while it runs.
    fn run_capture(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        if self.capture.is_none() && self.link.cap_go.is_full() {
            self.capture = self.link.cap_go.take(false);
        }
        let Some(cap) = self.capture.as_mut() else {
            return false;
        };
        if self.link.cancel.load(Ordering::Acquire) {
            cap.cancelled = true;
        }
        if cap.done() {
            l.fill(0.0);
            r.fill(0.0);
        } else {
            cap.run(l, r, &self.shared);
        }
        if cap.done() {
            let cancelled = cap.cancelled;
            if self.link.cap_back.give(&mut self.capture) && !cancelled {
                self.shared.scope[engine::S_CAP].set(engine::CAP_WORK);
            }
        }
        true
    }
}

impl Plugin for NiruSpace {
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

    fn data_len() -> usize {
        engine::DATA_LEN
    }

    fn lv2() -> bool {
        false
    }

    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sample_rate.max(8000.0);
        // A capture cut short by a restart is over.
        let cap = &shared.scope[engine::S_CAP];
        if (engine::CAP_COUNTDOWN..=engine::CAP_WORK).contains(&cap.get()) {
            cap.set(engine::CAP_IDLE);
        }
        let link = Arc::new(Link::default());
        let loader = engine::spawn(shared.clone(), sr, link.clone());
        let size = (MAX_PREDELAY_MS * 0.001 * sr) as usize + 4;
        let two = || [vec![0.0f32; MAXB], vec![0.0f32; MAXB]];
        let v = shared.snapshot();
        let mix = v[MIX] / 100.0;
        let (ws, wc) = (mix * std::f32::consts::FRAC_PI_2).sin_cos();
        let out = db_to_gain(v[OUTPUT]);
        NiruSpace {
            shared,
            link,
            _loader: loader,
            sr,
            conv: None,
            old: None,
            retire: None,
            fade: 0.0,
            fade_step: 0.0,
            swap_x: -1.0,
            capture: None,
            line: [vec![0.0; size], vec![0.0; size]],
            wpos: 0,
            delay: v[PREDELAY] * 0.001 * sr,
            lc: [Biquad::default(); 2],
            hc: [Biquad::default(); 2],
            lc_f: v[LOW_CUT].clamp(LOW_CUT_OFF, 1000.0),
            hc_f: if v[HIGH_CUT] >= HIGH_CUT_OFF - 1.0 {
                22000.0
            } else {
                v[HIGH_CUT]
            },
            hc_on: false,
            env: 0.0,
            duck: 1.0,
            duck_db: 0.0,
            dry_g: Self::ramp(sr, wc * out),
            wet_g: Self::ramp(sr, ws * out),
            width: Self::ramp(sr, v[WIDTH] / 100.0),
            dry: two(),
            wet: two(),
            tmp: two(),
        }
    }

    fn reset(&mut self) {
        for c in 0..2 {
            self.line[c].fill(0.0);
            self.lc[c].reset();
            self.hc[c].reset();
        }
        if let Some(e) = self.conv.as_mut() {
            e.conv.reset();
        }
        if let Some(e) = self.old.as_mut() {
            e.conv.reset();
        }
        self.env = 0.0;
        self.duck = 1.0;
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        if self.run_capture(l, r) {
            return;
        }
        if ctx.transport.offline {
            self.wait_offline();
        }
        self.swap_engines();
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

    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        display::mouse(id, ev, x, y, rect, shared)
    }

    fn tail_samples(&self) -> u32 {
        let pre = MAX_PREDELAY_MS * 0.001 * self.sr;
        (self.ir_len() as f32 + pre + 0.2 * self.sr) as u32
    }

    fn reduction_db(&self) -> f32 {
        self.duck_db
    }

    fn latency(&self) -> u32 {
        0
    }
}

niruaudio::export_plugin!(NiruSpace);

#[cfg(test)]
mod tests;
