//! NIRULOFI, "LO-FI MEDIA": the sound of old and broken media and small
//! devices, for vocals, drums, synths, samples and whole mixes. An old
//! sampler (bits, rate, anti-alias), broken media (dropouts, stutters,
//! stretches, free or on the grid, from a seed), a medium (vinyl, shellac,
//! AM radio, shortwave, a low bit-rate codec, an optical film track, VHS)
//! with its own generated noise, and a playback device (pocket radio,
//! telephone, intercom, megaphone, walkie-talkie, television, radio
//! cabinet). Amount takes all of it from clean to the full setting.
//! See NOTES.md for the design.
pub mod breaks;
pub mod display;
pub mod dsp;
pub mod engine;
pub mod medium;
pub mod params;
pub mod sampler;
pub mod speaker;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    // Vocals
    include_str!("../presets/02-payphone-ghost.toml"),
    include_str!("../presets/03-megaphone-sermon.toml"),
    include_str!("../presets/04-intercom-confession.toml"),
    include_str!("../presets/05-last-transmission.toml"),
    include_str!("../presets/06-shellac-choir.toml"),
    // Drums
    include_str!("../presets/07-broken-sampler-drums.toml"),
    include_str!("../presets/08-twelve-bit-crypt.toml"),
    include_str!("../presets/09-skipping-disc-beat.toml"),
    include_str!("../presets/10-pocket-radio-drums.toml"),
    // Synths and pads
    include_str!("../presets/11-haunted-radio-pad.toml"),
    include_str!("../presets/12-dead-channel.toml"),
    include_str!("../presets/13-vhs-nightmare.toml"),
    include_str!("../presets/14-numbers-station.toml"),
    // Samples and loops
    include_str!("../presets/15-dusty-crate.toml"),
    include_str!("../presets/16-1930s-gramophone.toml"),
    include_str!("../presets/17-cold-war-film-reel.toml"),
    include_str!("../presets/18-eight-bit-ghosts.toml"),
    // Mix bus
    include_str!("../presets/19-noir-vinyl-bus.toml"),
    include_str!("../presets/20-late-night-am.toml"),
    include_str!("../presets/21-old-cinema.toml"),
    include_str!("../presets/22-jukebox-in-the-next-room.toml"),
    // Broken
    include_str!("../presets/23-dying-stream.toml"),
    include_str!("../presets/24-bit-rot.toml"),
    include_str!("../presets/25-warped-and-worn.toml"),
    include_str!("../presets/26-signal-from-the-crypt.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRULOFI",
    slug: "nirulofi",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Lo-fi degradation: radio, phone, vinyl, sampler and broken media",
    clap_id: "io.github.nirucon.nirulofi",
    clap_features: &["audio-effect", "distortion", "filter", "stereo"],
    vst3_cid: [
        0x8a, 0x48, 0x65, 0x23, 0x14, 0x7f, 0xb7, 0x25, 0x08, 0x5c, 0x0c, 0xae, 0x83, 0x10, 0x50,
        0x2b,
    ],
    vst3_category: "Fx|Distortion",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirulofi",
    lv2_class: "lv2:DistortionPlugin",
};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 560.0;
const SMALL: f32 = 40.0;

/// The editor layout (logical pixels): the screen on top, the medium and
/// the speaker rows with the master column at the right, then the
/// sampler and the broken media.
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let group = |x, y, w, h, label| Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    };
    let toggle = |param, x, y, w, label| Widget::Toggle {
        param,
        rect: R::new(x, y, w, 18.0),
        label,
    };
    let switch = |param, x, y, w, label| Widget::Switch {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let (r1, r2, r3) = (202.0, 310.0, 418.0);
    let (k1, k2, k3) = (r1 + 60.0, r2 + 60.0, r3 + 62.0);
    let w = vec![
        Widget::Display {
            rect: display::RECT,
            id: display::SCREEN,
        },
        // The medium.
        group(16.0, r1, 760.0, 100.0, "Medium"),
        knob(AGE, 58.0, k1, SMALL, "Age"),
        knob(DRIFT, 124.0, k1, SMALL, "Drift"),
        knob(BAND, 190.0, k1, SMALL, "Band"),
        switch(MEDIUM, 236.0, k1 - 11.0, 524.0, "Medium"),
        // The speaker.
        group(16.0, r2, 760.0, 100.0, "Speaker"),
        knob(DRIVE, 58.0, k2, SMALL, "Drive"),
        knob(RATTLE, 124.0, k2, SMALL, "Rattle"),
        knob(SIZE, 190.0, k2, SMALL, "Size"),
        switch(SPEAKER, 236.0, k2 - 11.0, 524.0, "Speaker"),
        // Master.
        group(786.0, r1, 178.0, 208.0, "Master"),
        knob(AMOUNT, 836.0, k1 + 12.0, 60.0, "Amount"),
        knob(NOISE, 920.0, k1 + 12.0, SMALL, "Noise"),
        // Lit: the noise follows the input (Noise Mode Follow).
        toggle(NOISE_MODE, 890.0, r1 + 16.0, 64.0, "Follow"),
        knob(MIX, 836.0, k2, SMALL, "Mix"),
        knob(OUTPUT, 920.0, k2, SMALL, "Output"),
        // The sampler.
        group(16.0, r3, 330.0, 120.0, "Sampler"),
        knob(BITS, 58.0, k3, SMALL, "Bits"),
        knob(RATE, 124.0, k3, SMALL, "Rate"),
        switch(AA, 170.0, k3 - 11.0, 160.0, "Anti-alias"),
        // Broken media.
        group(356.0, r3, 608.0, 120.0, "Broken media"),
        knob(DROPOUT, 398.0, k3, SMALL, "Dropout"),
        knob(STUTTER, 464.0, k3, SMALL, "Stutter"),
        knob(STRETCH, 530.0, k3, SMALL, "Stretch"),
        knob(SEED, 596.0, k3, SMALL, "Seed"),
        switch(GRID, 640.0, k3 - 11.0, 308.0, "Grid"),
    ];
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "LO-FI MEDIA",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruLofi {
    engine: engine::Engine,
    sr: f32,
}

impl NiruLofi {
    /// The engine, for tests.
    pub fn engine(&self) -> &engine::Engine {
        &self.engine
    }
}

impl Plugin for NiruLofi {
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

    fn new(sr: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        // Band edges in Hz assume an audio rate; a host may try rates down
        // to 1 kHz, where they are designed at 8 kHz instead (stable).
        let sr = sr.max(8000.0);
        NiruLofi {
            engine: engine::Engine::new(sr),
            sr,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.engine.process(
            values,
            &ctx.transport,
            ctx.block_offset,
            l,
            r,
            Some(ctx.shared),
        );
    }

    fn scope_len() -> usize {
        engine::scope::LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == display::SCREEN {
            display::draw(c, rect, shared, pal);
        }
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == display::SCREEN {
            display::background(c, rect, pal);
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == display::SCREEN {
            display::look(shared)
        } else {
            0
        }
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        if id == display::SCREEN {
            display::help(x, y, rect, shared)
        } else {
            None
        }
    }

    fn tail_samples(&self) -> u32 {
        (self.engine.tail_seconds() * self.sr) as u32
    }

    fn self_noise(values: &[f32]) -> bool {
        // Follow: the bed fades out with the input, and the output then
        // goes silent, so the host may let the plugin sleep.
        values[NOISE_MODE] as usize == NM_ALWAYS
            && values[MEDIUM] as usize != M_OFF
            && values[NOISE] > PARAMS[NOISE].min + 0.01
            && values[MIX] > 0.0
    }
}

niruaudio::export_plugin!(NiruLofi);

#[cfg(test)]
mod tests;
