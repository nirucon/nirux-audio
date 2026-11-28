//! NIRUBEAT: A drum machine with ritual, industrial and gothic kits, its own sequencer and separate outputs.
//! (A skeleton, to be replaced.)
use niruaudio::dsp::db_to_gain;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::{ParamInfo, Unit};
use niruaudio::plugin::{Context, NoteKind, Plugin, PluginInfo, PluginKind};
use niruaudio::shared::Shared;
use std::sync::Arc;

pub static PARAMS: [ParamInfo; 1] = [ParamInfo::float(
    "output",
    "Output",
    "Output",
    -18.0,
    18.0,
    0.0,
    Unit::Db,
)];

pub static FACTORY: &[&str] = &[include_str!("../presets/01-init.toml")];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUBEAT",
    slug: "nirubeat",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "A drum machine with ritual, industrial and gothic kits, its own sequencer and separate outputs",
    clap_id: "io.github.nirucon.nirubeat",
    clap_features: &["instrument", "drum-machine", "stereo"],
    vst3_cid: [0x22, 0x29, 0x7b, 0x72, 0xec, 0xc6, 0x4f, 0x99, 0x9a, 0xdb, 0x3a, 0x82, 0x97, 0x97, 0x42, 0x67],
    vst3_category: "Instrument|Drum",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirubeat",
    lv2_class: "lv2:InstrumentPlugin",
};

pub struct NiruBeat {
    phase: f32,
    gate: f32,
    freq: f32,
    sr: f32,
}

impl Plugin for NiruBeat {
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
        EditorSpec {
            width: 820.0,
            height: 480.0,
            tagline: "RITUAL DRUM MACHINE",
            widgets: vec![Widget::Knob {
                param: 0,
                x: 410.0,
                y: 260.0,
                size: 80.0,
                label: "Output",
            }],
            ..Default::default()
        }
    }
    fn kind() -> PluginKind {
        PluginKind::Instrument
    }
    fn aux_outputs() -> &'static [&'static str] {
        &["Kick", "Snare", "Toms", "Hats", "Metal", "Perc"]
    }
    fn data_len() -> usize {
        64
    }
    fn new(sr: f32, _max_block: usize, _shared: Arc<Shared>) -> Self {
        let _ = sr;
        NiruBeat {
            phase: 0.0,
            gate: 0.0,
            freq: 220.0,
            sr,
        }
    }
    fn reset(&mut self) {}
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let g = db_to_gain(values[0]);
        if Self::kind() == PluginKind::Instrument {
            let mut next = ctx.notes.iter().peekable();
            for i in 0..l.len() {
                while let Some(nt) = next.peek() {
                    if nt.offset as usize > i {
                        break;
                    }
                    match nt.kind {
                        NoteKind::On { key, .. } => {
                            self.gate = 1.0;
                            self.freq = 440.0 * 2f32.powf((key as f32 - 69.0) / 12.0);
                        }
                        NoteKind::Off { .. } | NoteKind::AllOff | NoteKind::Choke { .. } => {
                            self.gate = 0.0
                        }
                        _ => {}
                    }
                    next.next();
                }
                self.phase = (self.phase + self.freq / self.sr).fract();
                let v = 0.2 * self.gate * (std::f32::consts::TAU * self.phase).sin() * g;
                l[i] = v;
                r[i] = v;
            }
            return;
        }
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            *a *= g;
            *b *= g;
        }
    }
}

niruaudio::export_plugin!(NiruBeat);
