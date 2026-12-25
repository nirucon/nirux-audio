//! NIRUTUNE: natural pitch correction for vocals and instruments, live or
//! edited note by note. Live mode detects the pitch (YIN with octave and
//! voicing protection), pulls it toward the key and scale as gently or as
//! hard as asked, and shifts it with a pitch-synchronous overlap-add that
//! keeps the formants. Edit mode captures a take with the host's
//! position, finds its notes and plays a corrected render back in place.
//! CLAP and VST3 (it keeps files).
pub mod capture;
pub mod correct;
pub mod detect;
pub mod display;
pub mod engine;
pub mod notes;
pub mod params;
pub mod psola;
pub mod scales;
pub mod session;

use engine::{Engine, TRACE};
use niruaudio::dsp::{db_to_gain, DenormalGuard};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use session::{Render, Session, CAP_ARMED, CAP_IDLE, CAP_REC, CAP_SAVING};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-natural-vocal.toml"),
    include_str!("../presets/03-gentle-doom-clean.toml"),
    include_str!("../presets/04-choir-tightener.toml"),
    include_str!("../presets/05-death-growl-guard.toml"),
    include_str!("../presets/06-goth-baritone.toml"),
    include_str!("../presets/07-spoken-word-off.toml"),
    include_str!("../presets/15-ritual-chant-natural.toml"),
    include_str!("../presets/16-doom-wail.toml"),
    include_str!("../presets/17-kulning-call.toml"),
    include_str!("../presets/18-noir-croon.toml"),
    include_str!("../presets/08-tight-pop.toml"),
    include_str!("../presets/09-hard-tune.toml"),
    include_str!("../presets/10-robot-doom.toml"),
    include_str!("../presets/11-instrument-lead.toml"),
    include_str!("../presets/12-bass-guitar.toml"),
    include_str!("../presets/13-fretless.toml"),
    include_str!("../presets/14-drone-lock.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUTUNE",
    slug: "nirutune",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Natural pitch correction for vocals and instruments, live or edited note by note",
    clap_id: "io.github.nirucon.nirutune",
    clap_features: &["audio-effect", "pitch-correction", "mono", "stereo"],
    vst3_cid: [
        0x78, 0x07, 0x60, 0x38, 0x9f, 0x5e, 0x4d, 0x1c, 0x8e, 0x6a, 0xea, 0xd3, 0x01, 0x8a, 0x82,
        0x24,
    ],
    vst3_category: "Fx|Pitch Shift",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirutune",
    lv2_class: "lv2:PitchPlugin",
};

// Slots of `Shared::scope`. Audio thread to editor:
pub const SC_VOICED: usize = 0;
pub const SC_PITCH: usize = 1;
pub const SC_NV: usize = 2;
pub const SC_OUT: usize = 3;
pub const SC_TARGET: usize = 4;
pub const SC_KEY_EST: usize = 5;
pub const SC_KEY_CONF: usize = 6;
pub const SC_LATENCY: usize = 7;
pub const SC_PLAYHEAD: usize = 8;
pub const SC_HOST: usize = 9;
pub const SC_CAP: usize = 10;
pub const SC_CAP_LEN: usize = 11;
pub const SC_TRACE_POS: usize = 12;
pub const SC_TRACE_IN: usize = 13;
pub const SC_TRACE_OUT: usize = SC_TRACE_IN + TRACE;
pub const SC_TRACE_TGT: usize = SC_TRACE_OUT + TRACE;
// Editor to audio thread: a command and its sequence number.
pub const SC_CMD: usize = SC_TRACE_TGT + TRACE;
// The editor's own state.
pub const SC_T0: usize = SC_CMD + 1;
pub const SC_SPAN: usize = SC_T0 + 1;
pub const SC_P0: usize = SC_SPAN + 1;
pub const SC_PSPAN: usize = SC_P0 + 1;
pub const SC_TOOL: usize = SC_PSPAN + 1;
pub const SC_FOLLOW: usize = SC_TOOL + 1;
pub const SC_DRAG: usize = SC_FOLLOW + 1;
pub const SC_DRAG_NOTE: usize = SC_DRAG + 1;
pub const SC_DRAG_X: usize = SC_DRAG_NOTE + 1;
pub const SC_DRAG_Y: usize = SC_DRAG_X + 1;
pub const SC_DRAG_V: usize = SC_DRAG_Y + 1;
pub const SC_HOVER: usize = SC_DRAG_V + 1;
pub const SC_SEL: usize = SC_HOVER + 1;
pub const SC_UI: usize = SC_SEL + 1;
pub const SC_DRAG_V2: usize = SC_UI + 1;
pub const SCOPE_LEN: usize = SC_DRAG_V2 + 1;

/// Editor commands (`SC_CMD` = sequence * 4 + command).
pub const CMD_ARM: u32 = 1;
pub const CMD_STOP: u32 = 2;

/// Send a capture command from the editor.
pub fn command(shared: &Shared, cmd: u32) {
    let v = shared.scope[SC_CMD].get() as u32;
    let seq = (v / 4 + 1) % (1 << 20);
    shared.scope[SC_CMD].set((seq * 4 + cmd) as f32);
}

/// Live or Edit (a saved data word, so presets do not change it).
pub fn mode(shared: &Shared) -> u32 {
    shared.data_get(D_MODE).min(EDIT)
}

pub struct NiruTune {
    sr: f32,
    shared: Arc<Shared>,
    pub session: Arc<Session>,
    pub engine: Engine,
    range: usize,
    render: Option<Box<Render>>,
    mono_in: Vec<f32>,
    last_cmd: u32,
    rec_next: f64,
    rec_tempo: f64,
    rec_len: u64,
    play_gain: f32,
    play_k: f32,
    gain: f32,
    gain_k: f32,
    primed: bool,
}

impl NiruTune {
    /// Whether a render is in use (tests).
    pub fn has_render(&self) -> bool {
        self.render.is_some()
    }

    fn commands(&mut self) {
        let v = self.shared.scope[SC_CMD].get() as u32;
        if v == self.last_cmd {
            return;
        }
        self.last_cmd = v;
        let cap = &self.session.cap;
        match v % 4 {
            CMD_ARM => {
                if cap.load(Ordering::Acquire) == CAP_IDLE {
                    cap.store(CAP_ARMED, Ordering::Release);
                }
            }
            CMD_STOP => match cap.load(Ordering::Acquire) {
                CAP_ARMED => cap.store(CAP_IDLE, Ordering::Release),
                CAP_REC => self.end_capture(),
                _ => {}
            },
            _ => {}
        }
    }

    fn end_capture(&mut self) {
        let at = self.session.ring.written();
        let ok = self.session.ring.event(capture::Event {
            kind: capture::EV_END,
            at,
            beat: 0.0,
            tempo: 0.0,
        });
        self.session
            .cap
            .store(if ok { CAP_SAVING } else { CAP_IDLE }, Ordering::Release);
    }

    /// Record the input with the host's position while armed and playing.
    fn capture(&mut self, ctx: &Context, pos: Option<f64>, n: usize) {
        let cap = self.session.cap.load(Ordering::Acquire);
        let t = ctx.transport;
        let bps = t.bpm() / 60.0 / self.sr as f64;
        match cap {
            CAP_ARMED => {
                if let (true, Some(b)) = (t.playing, pos) {
                    let at = self.session.ring.written();
                    let ok = self.session.ring.event(capture::Event {
                        kind: capture::EV_START,
                        at,
                        beat: b,
                        tempo: t.bpm(),
                    });
                    if ok {
                        self.session.cap.store(CAP_REC, Ordering::Release);
                        self.rec_next = b;
                        self.rec_tempo = t.bpm();
                        self.rec_len = 0;
                        self.record(b, n, bps);
                    }
                }
            }
            CAP_REC => {
                let Some(b) = pos.filter(|_| t.playing) else {
                    self.end_capture();
                    return;
                };
                // A jump (a loop or a locate) ends the take.
                let tol = 0.005 * self.sr as f64 * bps;
                if (b - self.rec_next).abs() > tol.max(1e-6) {
                    self.end_capture();
                    return;
                }
                if (t.bpm() - self.rec_tempo).abs() > 1e-6 {
                    self.rec_tempo = t.bpm();
                    let at = self.session.ring.written();
                    self.session.ring.event(capture::Event {
                        kind: capture::EV_TEMPO,
                        at,
                        beat: b,
                        tempo: t.bpm(),
                    });
                }
                self.record(b, n, bps);
            }
            _ => {}
        }
    }

    fn record(&mut self, b: f64, n: usize, bps: f64) {
        if !self.session.ring.push(&self.mono_in[..n]) {
            self.end_capture();
            return;
        }
        self.rec_len += n as u64;
        self.rec_next = b + n as f64 * bps;
        if self.rec_len as f32 > session::MAX_TAKE_S * self.sr {
            self.end_capture();
        }
    }

    /// Edit mode: the render in place of the input over the captured span.
    fn playback(&mut self, ctx: &Context, pos: Option<f64>, l: &mut [f32], r: &mut [f32]) {
        let sc = &self.shared.scope;
        let rd = match (&self.render, pos) {
            (Some(rd), Some(b)) => capture::index_at(&rd.anchors, b, self.sr as f64)
                .map(|i| (rd, i.round() as i64 - self.engine.latency() as i64)),
            _ => None,
        };
        let playing = ctx.transport.playing;
        match rd {
            Some((rd, i0)) => {
                sc[SC_PLAYHEAD].set(if playing { i0 as f32 / self.sr } else { -1.0 });
                let len = rd.data.len() as i64;
                for (k, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
                    let i = i0 + k as i64;
                    let inside = playing && i >= 0 && i < len;
                    let want = if inside { 1.0 } else { 0.0 };
                    // A linear 5 ms fade, so the render is exact once in.
                    if want > self.play_gain {
                        self.play_gain = (self.play_gain + self.play_k).min(1.0);
                    } else if want < self.play_gain {
                        self.play_gain = (self.play_gain - self.play_k).max(0.0);
                    }
                    if self.play_gain <= 0.0 {
                        continue;
                    }
                    let y = if inside { rd.data[i as usize] } else { 0.0 };
                    let g = self.play_gain;
                    *a = y * g + *a * (1.0 - g);
                    *b = y * g + *b * (1.0 - g);
                }
            }
            None => {
                sc[SC_PLAYHEAD].set(-1.0);
                self.play_gain = 0.0;
            }
        }
    }
}

impl Plugin for NiruTune {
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
        display::editor_spec()
    }
    fn lv2() -> bool {
        false
    }
    fn strings() -> &'static [&'static str] {
        session::STRINGS
    }
    fn data_len() -> usize {
        DATA_LEN
    }
    fn scope_len() -> usize {
        SCOPE_LEN
    }
    /// The range (and so the latency) is chosen here; a change asks the
    /// host for a restart.
    fn new(sr: f32, max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sr.max(8000.0);
        let range = (shared.get(RANGE) as usize).min(RANGES.len() - 1);
        let engine = Engine::new(sr, range);
        let s = Arc::new(Session::new(sr, engine.latency(), range));
        session::register(&shared, &s);
        session::spawn(shared.clone(), s.clone());
        if let Ok(demo) = std::env::var("NIRUTUNE_DEMO") {
            if !demo.is_empty() && shared.string(session::S_TAKE).is_empty() {
                display::demo(&shared, sr, &demo);
            }
        }
        shared.scope[SC_LATENCY].set(engine.latency() as f32 * 1000.0 / sr);
        NiruTune {
            sr,
            last_cmd: shared.scope[SC_CMD].get() as u32,
            shared,
            session: s,
            engine,
            range,
            render: None,
            mono_in: vec![0.0; max_block.max(1)],
            rec_next: 0.0,
            rec_tempo: 0.0,
            rec_len: 0,
            play_gain: 0.0,
            play_k: 1.0 / (0.005 * sr),
            gain: 1.0,
            gain_k: 1.0 - (-1.0 / (0.01 * sr)).exp(),
            primed: false,
        }
    }
    fn reset(&mut self) {
        self.engine.reset();
        self.play_gain = 0.0;
        self.primed = false;
        if self.session.cap.load(Ordering::Acquire) == CAP_REC {
            self.end_capture();
        }
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let _guard = DenormalGuard::new();
        let n = l.len();
        if ctx.transport.offline {
            // Rendering faster than real time: wait (at most 30 s) until
            // the worker has loaded, analysed and rendered the take the
            // project names, so Edit mode plays it from the first block
            // in every render (1.6.3).
            let (s, sh) = (&self.session, &self.shared);
            niruaudio::settle::wait(|| {
                s.settled.is(sh.strings_gen.load(Ordering::Acquire))
                    || s.quit.load(Ordering::Acquire)
            });
            self.session.render.take_wait(&mut self.render);
        } else {
            self.session.render.take(&mut self.render);
        }
        self.commands();
        let t = ctx.transport;
        let pos = t
            .beats
            .map(|b| b + ctx.block_offset as f64 * t.bpm() / 60.0 / self.sr as f64);
        let sc = &self.shared.scope;
        sc[SC_HOST].set(match (t.playing, pos.is_some()) {
            (true, true) => 1.0,
            (true, false) => 0.5,
            _ => 0.0,
        });
        // Capture the input before it is changed.
        if n <= self.mono_in.len() {
            for (k, d) in self.mono_in[..n].iter_mut().enumerate() {
                *d = 0.5 * (l[k] + r[k]);
            }
            self.capture(ctx, pos, n);
        }
        let mask = session::current_mask(&self.shared);
        self.engine.set(values, mask);
        if !self.primed {
            self.primed = true;
            self.engine.prime();
            self.gain = db_to_gain(values[OUTPUT]);
        }
        let edit = mode(&self.shared) == EDIT;
        self.engine.process(l, r, !edit, &self.shared);
        if edit {
            self.playback(ctx, pos, l, r);
        } else {
            self.shared.scope[SC_PLAYHEAD].set(-1.0);
            self.play_gain = 0.0;
        }
        let g = db_to_gain(values[OUTPUT]);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            self.gain += self.gain_k * (g - self.gain);
            *a *= self.gain;
            *b *= self.gain;
        }
        self.engine.publish(&self.shared);
        let sc = &self.shared.scope;
        let cap = self.session.cap.load(Ordering::Acquire);
        sc[SC_CAP].set(cap as f32);
        if cap == CAP_REC {
            sc[SC_CAP_LEN].set(self.rec_len as f32 / self.sr);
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
    fn latency(&self) -> u32 {
        self.engine.latency() as u32
    }
    fn needs_restart(&self, values: &[f32]) -> bool {
        (values[RANGE] as usize).min(RANGES.len() - 1) != self.range
    }
    fn tail_samples(&self) -> u32 {
        self.engine.latency() as u32
    }
}

impl Drop for NiruTune {
    fn drop(&mut self) {
        self.session.quit.store(true, Ordering::Release);
    }
}

niruaudio::export_plugin!(NiruTune);

#[cfg(test)]
mod tests;
