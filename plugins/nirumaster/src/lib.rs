//! NIRUMASTER: a mastering chain for the master bus (CLAP, VST3, LV2):
//! EQ with a linear phase option, three band and glue compression,
//! saturation, stereo width and mono bass, a true-peak limiter, dither,
//! BS.1770 loudness meters with targets and a level matched compare.
// DSP loops index several arrays in step; ranges read clearer there.
#![allow(clippy::needless_range_loop)]
pub mod clipper;
pub mod display;
pub mod dither;
pub mod dynamics;
pub mod eq;
pub mod filters;
pub mod limiter;
pub mod linear;
pub mod loudness;
pub mod master;
pub mod params;
pub mod saturation;
pub mod stereo;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-transparent-master.toml"),
    include_str!("../presets/03-gentle-limit.toml"),
    include_str!("../presets/22-pagan-folk-master.toml"),
    include_str!("../presets/04-streaming-ready.toml"),
    include_str!("../presets/25-punchy-clip-stream.toml"),
    include_str!("../presets/05-loud-and-dense.toml"),
    include_str!("../presets/06-demo-loudness.toml"),
    include_str!("../presets/24-clipped-loud.toml"),
    include_str!("../presets/21-goth-club-master.toml"),
    include_str!("../presets/07-doom-weight.toml"),
    include_str!("../presets/08-death-industrial-crush.toml"),
    include_str!("../presets/09-dark-ambient-space.toml"),
    include_str!("../presets/10-ritual-drums-punch.toml"),
    include_str!("../presets/17-dark-ambient-headroom.toml"),
    include_str!("../presets/18-doom-master-loud.toml"),
    include_str!("../presets/23-black-metal-master.toml"),
    include_str!("../presets/11-analog-glue.toml"),
    include_str!("../presets/12-bright-air.toml"),
    include_str!("../presets/13-warm-tape-master.toml"),
    include_str!("../presets/20-lofi-noir-master.toml"),
    include_str!("../presets/14-vinyl-pre-master.toml"),
    include_str!("../presets/15-mono-bass-tight.toml"),
    include_str!("../presets/16-podcast-final.toml"),
    include_str!("../presets/19-cassette-release-master.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUMASTER",
    slug: "nirumaster",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Mastering chain: EQ, multiband and glue compression, saturation, stereo, true-peak limiter, loudness meters and dither",
    clap_id: "io.github.nirucon.nirumaster",
    clap_features: &["audio-effect", "mastering", "limiter", "stereo"],
    vst3_cid: [
        0x92, 0xd3, 0xd4, 0xec, 0xe3, 0xfd, 0x45, 0x1f, 0x88, 0x7e, 0x79, 0xdf, 0xbc, 0x93, 0xf2,
        0x48,
    ],
    vst3_category: "Fx|Mastering|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirumaster",
    lv2_class: "lv2:DynamicsPlugin",
};

pub const WIDTH: f32 = 1120.0;
pub const HEIGHT: f32 = 640.0;
const SMALL: f32 = 40.0;
const BIG: f32 = 46.0;

/// The editor layout (logical pixels): the meters on top, the sections
/// below in signal order.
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
        rect: R::new(x, y, w, 20.0),
        label,
    };
    let switch = |param, x, y, w, label| Widget::Switch {
        param,
        rect: R::new(x, y, w, 24.0),
        label,
    };
    // Section on/off buttons sit at the top right of their group.
    let power =
        |param, gx: f32, gy: f32, gw: f32| toggle(param, gx + gw - 58.0, gy + 4.0, 50.0, "On");
    // The third row ends at 624, so the NIRUX AUDIO badge below it stays
    // clear of the frames.
    let (r2, r2h) = (298.0, 174.0);
    let (r3, r3h) = (480.0, 144.0);
    let k1 = r2 + 62.0; // first knob row of the second row of groups
    let k2 = k1 + 74.0;
    let k3 = r3 + 62.0;
    let s3 = r3 + 117.0; // switch row of the third row
    let mut w = vec![
        Widget::Display {
            rect: R::new(16.0, 60.0, 700.0, 230.0),
            id: display::LOUDNESS,
        },
        Widget::Vu {
            meter: MeterSource::Input,
            rect: R::new(724.0, 60.0, 186.0, 104.0),
            label: "Input",
        },
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(918.0, 60.0, 186.0, 104.0),
            label: "Output",
        },
        group(724.0, 172.0, 380.0, 118.0, "Target and compare"),
        switch(TARGET, 742.0, 206.0, 344.0, "Loudness target"),
        switch(COMPARE, 742.0, 258.0, 240.0, "Compare (level matched A/B)"),
        // 1. EQ
        group(16.0, r2, 400.0, r2h, "1  EQ"),
        power(EQ_ON, 16.0, r2, 400.0),
    ];
    let eq_x = |k: usize| 56.0 + 64.0 * k as f32;
    w.extend([
        knob(EQ_TILT, eq_x(0), k1, SMALL, "Tilt"),
        knob(EQ_LOWCUT, eq_x(1), k1, SMALL, "Low cut"),
        knob(EQ_LOW_FREQ, eq_x(2), k1, SMALL, "Low Hz"),
        knob(EQ_LOW_GAIN, eq_x(3), k1, SMALL, "Low"),
        knob(EQ_HIGH_FREQ, eq_x(4), k1, SMALL, "High Hz"),
        knob(EQ_HIGH_GAIN, eq_x(5), k1, SMALL, "Air"),
        switch(EQ_PHASE, 34.0, k2 - 10.0, 170.0, "Phase"),
        switch(EQ_LOWCUT_SLOPE, 228.0, k2 - 10.0, 168.0, "Low cut dB/oct"),
    ]);
    // 2. Multiband
    w.push(group(424.0, r2, 680.0, r2h, "2  Multiband"));
    w.push(power(MB_ON, 424.0, r2, 680.0));
    w.extend([
        knob(MB_XLOW, 492.0, k1, SMALL, "X low"),
        knob(MB_XHIGH, 558.0, k1, SMALL, "X high"),
        knob(MB_ATTACK, 492.0, k2, SMALL, "Attack"),
        knob(MB_RELEASE, 558.0, k2, SMALL, "Release"),
    ]);
    let names = [
        ("Low thr", "Low ratio", "Low gain", "Solo"),
        ("Mid thr", "Mid ratio", "Mid gain", "Solo"),
        ("High thr", "High ratio", "High gain", "Solo"),
    ];
    for (b, n) in names.iter().enumerate() {
        let x = 650.0 + 160.0 * b as f32;
        let p = MB_BAND[b];
        w.extend([
            knob(p + B_THRESH, x, k1, SMALL, n.0),
            knob(p + B_RATIO, x + 66.0, k1, SMALL, n.1),
            knob(p + B_GAIN, x, k2, SMALL, n.2),
            toggle(p + B_SOLO, x + 66.0 - 34.0, k2 - 10.0, 68.0, n.3),
        ]);
    }
    // 3. Glue
    w.push(group(16.0, r3, 432.0, r3h, "3  Glue"));
    w.push(power(GLUE_ON, 16.0, r3, 432.0));
    w.extend([
        knob(GLUE_THRESH, 60.0, k3, SMALL, "Threshold"),
        knob(GLUE_MAKEUP, 126.0, k3, SMALL, "Makeup"),
        knob(GLUE_MIX, 192.0, k3, SMALL, "Mix"),
        knob(GLUE_SC_HPF, 258.0, k3, SMALL, "SC HPF"),
        switch(GLUE_RATIO, 314.0, k3 - 10.0, 122.0, "Ratio"),
        switch(GLUE_ATTACK, 28.0, s3, 180.0, "Attack ms"),
        switch(GLUE_RELEASE, 212.0, s3, 224.0, "Release s"),
    ]);
    // 4. Saturation
    w.push(group(456.0, r3, 152.0, r3h, "4  Saturate"));
    w.push(power(SAT_ON, 456.0, r3, 152.0));
    w.extend([
        knob(SAT_DRIVE, 494.0, k3, BIG, "Drive"),
        toggle(SAT_AUTO, 538.0, k3 - 8.0, 60.0, "Auto"),
        switch(SAT_FLAVOUR, 466.0, s3, 132.0, "Flavour"),
    ]);
    // 5. Stereo
    w.push(group(616.0, r3, 200.0, r3h, "5  Stereo"));
    w.push(power(ST_ON, 616.0, r3, 200.0));
    w.extend([
        knob(ST_WIDTH, 652.0, k3, BIG, "Width"),
        knob(ST_MONO, 716.0, k3, SMALL, "Mono below"),
        knob(ST_BALANCE, 780.0, k3, SMALL, "Balance"),
    ]);
    // 6. Limiter and 7. dither
    w.push(group(824.0, r3, 280.0, r3h, "6  Limit  7  Dither"));
    w.push(power(LIM_ON, 824.0, r3, 280.0));
    w.extend([
        knob(LIM_GAIN, 864.0, k3, BIG, "Gain"),
        knob(LIM_CLIP, 930.0, k3, SMALL, "Clip"),
        knob(LIM_CEILING, 994.0, k3, SMALL, "Ceiling"),
        knob(LIM_RELEASE, 1058.0, k3, SMALL, "Release"),
        switch(DITHER, 836.0, s3, 124.0, "Dither"),
        toggle(DITHER_SHAPE, 966.0, s3 + 2.0, 70.0, "Shaping"),
        toggle(LIM_AUTO, 1042.0, s3 + 2.0, 54.0, "Auto rel"),
    ]);
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "MASTERING",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruMaster {
    chain: master::Master,
    shared: Arc<Shared>,
    playing: bool,
}

impl NiruMaster {
    fn wants_linear(shared: &Shared) -> bool {
        shared.get(EQ_PHASE) >= 0.5
    }
}

impl Plugin for NiruMaster {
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

    /// The EQ's phase mode is chosen here and in `reset`, never in
    /// `process`, so the latency the host compensates stays true.
    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let linear = Self::wants_linear(&shared);
        let mut chain = master::Master::new(sample_rate, linear);
        chain.prepare(&shared.snapshot());
        NiruMaster {
            chain,
            shared,
            playing: false,
        }
    }

    fn reset(&mut self) {
        self.chain.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        // A new take: the integrated loudness starts again with playback.
        let playing = ctx.transport.playing;
        if playing && !self.playing {
            self.chain.reset_meters();
        }
        self.playing = playing;
        self.chain.process(values, l, r, Some(&ctx.shared.scope));
    }

    fn scope_len() -> usize {
        master::scope::LEN
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == display::LOUDNESS {
            display::draw(c, rect, shared, pal);
        }
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == display::LOUDNESS {
            display::background(c, rect, pal);
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == display::LOUDNESS {
            display::look(shared)
        } else {
            0
        }
    }

    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        id == display::LOUDNESS && display::mouse(ev, x, y, rect, shared)
    }

    fn reduction_db(&self) -> f32 {
        0.0
    }

    fn latency(&self) -> u32 {
        self.chain.latency() as u32
    }

    fn tail_samples(&self) -> u32 {
        // The delay line plus the slowest release.
        self.chain.latency() as u32 + (self.shared.sample_rate.get() * 1.5) as u32
    }

    fn needs_restart(&self, values: &[f32]) -> bool {
        (values[EQ_PHASE] >= 0.5) != self.chain.is_linear()
    }
}

niruaudio::export_plugin!(NiruMaster);

#[cfg(test)]
mod tests;
