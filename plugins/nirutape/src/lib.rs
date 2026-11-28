//! NIRUTAPE: warm vintage tape saturation and compression for the NIRUX
//! desktop, as CLAP, VST3 and LV2 from one library.
pub mod params;
pub mod tape;

use niruaudio::gui::canvas::R;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub struct NiruTape {
    tape: tape::Tape,
}

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-vocal-warmth.toml"),
    include_str!("../presets/03-vocal-tape-crush.toml"),
    include_str!("../presets/04-whisper-glue.toml"),
    include_str!("../presets/05-drum-bus-smash.toml"),
    include_str!("../presets/06-kick-and-snare-thump.toml"),
    include_str!("../presets/07-bass-thickener.toml"),
    include_str!("../presets/08-acoustic-gentle.toml"),
    include_str!("../presets/09-keys-vintage.toml"),
    include_str!("../presets/10-guitar-edge.toml"),
    include_str!("../presets/11-mix-bus-glue.toml"),
    include_str!("../presets/12-mastering-kiss.toml"),
    include_str!("../presets/13-parallel-grit.toml"),
    include_str!("../presets/14-lofi-cassette.toml"),
    include_str!("../presets/15-broken-four-track.toml"),
    include_str!("../presets/16-old-radio.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUTAPE",
    slug: "nirutape",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Warm vintage tape saturation and compression",
    clap_id: "io.github.nirucon.nirutape",
    clap_features: &["audio-effect", "distortion", "compressor", "stereo", "mono"],
    vst3_cid: [
        0x23, 0xe8, 0x4f, 0x73, 0xbc, 0x28, 0x46, 0x50, 0xa6, 0x8f, 0x8b, 0x6c, 0x59, 0xbc, 0x9a,
        0x73,
    ],
    vst3_category: "Fx|Distortion|Dynamics",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirutape",
    lv2_class: "lv2:DistortionPlugin",
};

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
        tagline: "VINTAGE TAPE MACHINE",
        widgets: vec![
            Widget::Vu {
                meter: MeterSource::Input,
                rect: R::new(16.0, 62.0, 184.0, 134.0),
                label: "Input",
            },
            Widget::Reels {
                rect: R::new(212.0, 62.0, 396.0, 134.0),
                speed_param: Some(SPEED),
            },
            Widget::Vu {
                meter: MeterSource::Output,
                rect: R::new(620.0, 62.0, 184.0, 134.0),
                label: "Output",
            },
            Widget::Group {
                rect: R::new(16.0, 208.0, 788.0, 168.0),
                label: "",
            },
            knob(INPUT, 86.0, 290.0, 50.0, "Input"),
            knob(DRIVE, 206.0, 290.0, 80.0, "Drive"),
            knob(BIAS, 330.0, 290.0, 60.0, "Bias"),
            knob(COMP, 460.0, 290.0, 80.0, "Compression"),
            knob(MIX, 590.0, 290.0, 60.0, "Mix"),
            knob(OUTPUT, 716.0, 290.0, 50.0, "Output"),
            Widget::Reduction {
                rect: R::new(412.0, 352.0, 96.0, 7.0),
            },
            Widget::Toggle {
                param: AUTO_GAIN,
                rect: R::new(666.0, 340.0, 100.0, 22.0),
                label: "Auto gain",
            },
            Widget::Group {
                rect: R::new(16.0, 388.0, 788.0, 80.0),
                label: "",
            },
            Widget::Switch {
                param: TAPE,
                rect: R::new(36.0, 420.0, 186.0, 26.0),
                label: "Tape",
            },
            Widget::Switch {
                param: SPEED,
                rect: R::new(240.0, 420.0, 186.0, 26.0),
                label: "Speed",
            },
            knob(AGE, 462.0, 426.0, 34.0, "Age"),
            knob(WOW, 522.0, 426.0, 34.0, "Wow"),
            knob(HISS, 582.0, 426.0, 34.0, "Hiss"),
            Widget::Switch {
                param: QUALITY,
                rect: R::new(620.0, 420.0, 172.0, 26.0),
                label: "Quality",
            },
        ],
        ..Default::default()
    }
}

impl Plugin for NiruTape {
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

    fn new(sample_rate: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        NiruTape {
            tape: tape::Tape::new(sample_rate),
        }
    }

    fn reset(&mut self) {
        self.tape.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let transport = ctx.transport;
        // Eco: no oversampling; Mix: 2x (4x when rendering); Render: 4x.
        let os = match values[QUALITY] as usize {
            0 => 1,
            1 => {
                if transport.offline {
                    4
                } else {
                    2
                }
            }
            _ => 4,
        };
        self.tape.process(values, os, l, r);
    }

    fn self_noise(values: &[f32]) -> bool {
        tape::Tape::self_noise(values)
    }

    fn reduction_db(&self) -> f32 {
        self.tape.reduction_db
    }
}

niruaudio::export_plugin!(NiruTape);

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::preset::parse_preset;

    #[test]
    fn factory_presets_are_complete_and_unique() {
        let mut names = std::collections::HashSet::new();
        for text in FACTORY {
            let p = parse_preset(&PARAMS, text, true);
            assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
            assert_ne!(p.category, "User", "{} has a category", p.name);
            // Every key in the file is a parameter.
            let mut in_params = false;
            for line in text.lines() {
                let l = line.trim();
                if l == "[params]" {
                    in_params = true;
                    continue;
                }
                if in_params && !l.is_empty() && !l.starts_with('#') {
                    let (k, v) = l.split_once('=').unwrap();
                    let i = niruaudio::param::find(&PARAMS, k.trim())
                        .unwrap_or_else(|| panic!("{}: {k}", p.name));
                    let v = v.trim().trim_matches('"');
                    assert!(PARAMS[i].parse(v).is_some(), "{}: {k} = {v}", p.name);
                }
            }
        }
        assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    }

    #[test]
    fn the_editor_fits_and_uses_every_parameter() {
        let spec = editor_spec();
        let mut used = vec![false; PARAMS.len()];
        for w in &spec.widgets {
            if let Widget::Knob { param, .. }
            | Widget::Switch { param, .. }
            | Widget::Toggle { param, .. } = w
            {
                used[*param] = true;
            }
        }
        assert!(used.iter().all(|u| *u), "{used:?}");
    }
}
