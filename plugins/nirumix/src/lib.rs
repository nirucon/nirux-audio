//! NIRUMIX: mix assistant. One instance per track (last in the chain) and
//! optionally one on the master; every instance in the DAW process sees
//! the others through a shared registry. It shows the balance between the
//! tracks, their spectra and where they mask each other, suggests concrete
//! fixes, applies the ones for its own track with a click (Trim, EQ,
//! high-pass, width and mono bass, Unmask), and can optionally ask an AI
//! for advice on the whole mix.
pub mod ai;
pub mod analysis;
pub mod apply;
#[doc(hidden)]
pub mod demo;
pub mod dsp;
pub mod json;
pub mod mix;
pub mod params;
pub mod registry;
pub mod ui;

#[cfg(test)]
mod tests;

use analysis::FLOOR_DB;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use registry::{fix, Registration, FAST};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Text slots saved with the project.
pub const STR_NAME: usize = 0;
pub const STR_GOAL: usize = 1;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-kick.toml"),
    include_str!("../presets/11-snare.toml"),
    include_str!("../presets/12-ritual-percussion.toml"),
    include_str!("../presets/08-drum-bus.toml"),
    include_str!("../presets/03-bass.toml"),
    include_str!("../presets/04-doom-guitar.toml"),
    include_str!("../presets/13-clean-goth-guitar.toml"),
    include_str!("../presets/05-lead-vocal.toml"),
    include_str!("../presets/06-growl-vocal.toml"),
    include_str!("../presets/14-backing-choir.toml"),
    include_str!("../presets/07-pad-drone.toml"),
    include_str!("../presets/15-synth-lead.toml"),
    include_str!("../presets/10-ambience.toml"),
    include_str!("../presets/16-noise-wall.toml"),
    include_str!("../presets/09-master-overview.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUMIX",
    slug: "nirumix",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Mixing assistant: every track's balance, frequencies and masking in one view, with fixes and optional AI advice",
    clap_id: "io.github.nirucon.nirumix",
    clap_features: &["audio-effect", "analyzer", "equalizer", "stereo"],
    vst3_cid: [
        0xdf, 0x96, 0xab, 0xce, 0x07, 0x3b, 0x43, 0xfb, 0x99, 0x79, 0xe7, 0xd9, 0xca, 0x8c, 0x61,
        0x75,
    ],
    vst3_category: "Fx|Analyzer|EQ",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirumix",
    lv2_class: "lv2:AnalyserPlugin",
};

pub const WIDTH_PX: f32 = 1120.0;
pub const HEIGHT_PX: f32 = 640.0;

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, label| Widget::Knob {
        param,
        x,
        y,
        size: 40.0,
        label,
    };
    let group = |x, w, label| Widget::Group {
        rect: R::new(x, 428.0, w, 194.0),
        label,
    };
    let (y1, y2) = (482.0, 572.0);
    let mut w = vec![
        Widget::Switch {
            param: VIEW,
            rect: R::new(16.0, 62.0, 420.0, 20.0),
            label: "",
        },
        Widget::Display {
            rect: R::new(16.0, 88.0, 760.0, 330.0),
            id: ui::MIX,
        },
        Widget::Group {
            rect: R::new(792.0, 60.0, 312.0, 168.0),
            label: "",
        },
        Widget::Display {
            rect: R::new(802.0, 68.0, 292.0, 52.0),
            id: ui::TRACK,
        },
        knob(ROLE, 852.0, 166.0, "Role"),
        knob(PRIORITY, 948.0, 166.0, "Priority"),
        knob(GENRE, 1044.0, 166.0, "Genre"),
        Widget::Display {
            rect: R::new(792.0, 236.0, 312.0, 182.0),
            id: ui::LIST,
        },
        group(16.0, 96.0, "Level"),
        knob(TRIM, 64.0, y1, "Trim"),
        knob(HPF, 64.0, y2, "High-pass"),
    ];
    for b in 0..4 {
        let x = 120.0 + b as f32 * 144.0;
        let (f, g, q) = eq_params(b);
        w.push(group(x, 136.0, ["EQ 1", "EQ 2", "EQ 3", "EQ 4"][b]));
        w.push(knob(f, x + 36.0, y1, "Freq"));
        w.push(knob(g, x + 100.0, y1, "Gain"));
        w.push(knob(q, x + 36.0, y2, "Q"));
        if b == 0 || b == 3 {
            w.push(Widget::Toggle {
                param: if b == 0 { EQ1_SHELF } else { EQ4_SHELF },
                rect: R::new(x + 72.0, 561.0, 56.0, 22.0),
                label: "Shelf",
            });
        }
    }
    w.extend([
        group(696.0, 136.0, "Stereo"),
        knob(WIDTH, 732.0, y1, "Width"),
        knob(MONO_BASS, 796.0, y1, "Mono bass"),
        Widget::Toggle {
            param: FIXES,
            rect: R::new(716.0, 561.0, 96.0, 22.0),
            label: "Fixes",
        },
        group(840.0, 264.0, "Unmask"),
        knob(UNMASK, 890.0, y1, "Depth"),
        knob(UNMASK_FREQ, 972.0, y1, "Freq"),
        knob(UNMASK_Q, 1054.0, y1, "Q"),
        Widget::Display {
            rect: R::new(852.0, 548.0, 240.0, 62.0),
            id: ui::UNMASK_METER,
        },
    ]);
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "MIX ASSISTANT",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruMix {
    chain: dsp::Chain,
    reg: Option<Registration>,
    // 1.9.0 determinism
    /// Samples rendered offline: the clock Unmask keys by in a bounce.
    rendered: u64,
}

impl NiruMix {
    /// A NIRUMIX that is not in the registry (tests and cost measurements).
    pub fn unregistered(sample_rate: f32) -> NiruMix {
        NiruMix {
            chain: dsp::Chain::new(sample_rate),
            reg: None,
            rendered: 0,
        }
    }

    pub fn registration(&self) -> Option<&Registration> {
        self.reg.as_ref()
    }

    pub fn chain(&self) -> &dsp::Chain {
        &self.chain
    }
}

impl Plugin for NiruMix {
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

    fn lv2() -> bool {
        false
    }

    fn strings() -> &'static [&'static str] {
        &["name", "goal"]
    }

    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        registry::now_ms();
        // Keep the editor state for this instance ready.
        let _ = ui::ui_for(&shared);
        NiruMix {
            chain: dsp::Chain::new(sample_rate),
            reg: registry::register(&shared, sample_rate, true),
            rendered: 0,
        }
    }

    fn reset(&mut self) {
        self.chain.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let now = registry::now_ms();
        let prio = values[PRIORITY].round() as u32 + 1;
        let on = values[FIXES] >= 0.5;
        let offline = ctx.transport.offline;
        if !offline {
            self.rendered = 0;
        }
        let at = offline.then_some(self.rendered);
        let (key, key_slot) = match &self.reg {
            Some(reg) if on && values[UNMASK] > 0.05 => {
                registry::key_level(reg.slot, prio, values[UNMASK_FREQ], now, at)
            }
            _ => (FLOOR_DB, u32::MAX),
        };
        self.chain.process(values, key, l, r);
        let Some(reg) = &self.reg else {
            return;
        };
        if !reg.owns() {
            return;
        }
        let s = reg.slot();
        s.heartbeat.store(now, Ordering::Relaxed);
        s.role.store(values[ROLE].round() as u32, Ordering::Relaxed);
        s.priority.store(prio, Ordering::Relaxed);
        s.offline.store(offline, Ordering::Relaxed);
        if offline {
            self.rendered += l.len() as u64;
            s.stamp(
                self.rendered,
                prio,
                values[ROLE].round() as u32,
                &self.chain.fast_db,
            );
        }
        s.genre
            .store(values[GENRE].round() as u32, Ordering::Relaxed);
        for k in 0..FAST {
            s.fast[k].set(self.chain.fast_db[k]);
        }
        let duck = self.chain.duck_db;
        s.duck_db.set(duck);
        s.duck_key.store(
            if duck > 0.05 { key_slot } else { u32::MAX },
            Ordering::Relaxed,
        );
        let pick = |i: usize, neutral: f32| if on { values[i] } else { neutral };
        s.fix[fix::TRIM].set(pick(TRIM, 0.0));
        s.fix[fix::HPF].set(pick(HPF, 20.0));
        s.fix[fix::WIDTH].set(pick(WIDTH, 100.0));
        s.fix[fix::MONO].set(pick(MONO_BASS, 20.0));
        s.fix[fix::UNMASK].set(pick(UNMASK, 0.0));
        s.fix[fix::UNMASK_FREQ].set(values[UNMASK_FREQ]);
        let eq: f32 = (0..4).map(|b| values[eq_params(b).1].abs()).sum();
        s.fix[fix::EQ_SUM].set(if on { eq } else { 0.0 });
        s.fix[fix::FIXES_ON].set(on as u32 as f32);
        reg.live.ring.push(l, r);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        ui::draw_background(id, c, rect, pal);
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        ui::draw(id, c, rect, shared, pal);
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        ui::look(id, shared)
    }

    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        ui::mouse(id, ev, x, y, rect, shared)
    }
}

niruaudio::export_plugin!(NiruMix);
