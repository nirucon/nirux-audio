//! NIRUTAPE: warm vintage tape saturation and compression for the NIRUX
//! desktop, as CLAP, VST3 and LV2 from one library.

pub use niruaudio::engines::tape::{filter, params, tape};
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
    include_str!("../presets/21-death-vocal-grit.toml"),
    include_str!("../presets/05-drum-bus-smash.toml"),
    include_str!("../presets/06-kick-and-snare-thump.toml"),
    include_str!("../presets/20-drum-machine-grit.toml"),
    include_str!("../presets/07-bass-thickener.toml"),
    include_str!("../presets/08-acoustic-gentle.toml"),
    include_str!("../presets/09-keys-vintage.toml"),
    include_str!("../presets/10-guitar-edge.toml"),
    include_str!("../presets/18-goth-bass-1984.toml"),
    include_str!("../presets/19-sludge-guitar-wall.toml"),
    include_str!("../presets/11-mix-bus-glue.toml"),
    include_str!("../presets/12-mastering-kiss.toml"),
    include_str!("../presets/13-parallel-grit.toml"),
    include_str!("../presets/24-drone-bed-warmth.toml"),
    include_str!("../presets/25-cassette-release-master.toml"),
    include_str!("../presets/14-lofi-cassette.toml"),
    include_str!("../presets/15-broken-four-track.toml"),
    include_str!("../presets/16-old-radio.toml"),
    include_str!("../presets/17-four-track-demo-1987.toml"),
    include_str!("../presets/22-lofi-noir-keys.toml"),
    include_str!("../presets/23-funeral-tape-loop.toml"),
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
        // Categories are contiguous, so the menu shows each heading once.
        let cats: Vec<String> = FACTORY
            .iter()
            .map(|t| parse_preset(&PARAMS, t, true).category)
            .collect();
        for (i, c) in cats.iter().enumerate() {
            if i > 0 && cats[i - 1] != *c {
                assert!(!cats[..i].contains(c), "category {c} is split");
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

    /// A music-like test signal: noise with a falling spectrum plus a low
    /// tone, about -18 dBFS RMS, with a slow swell so the squash moves.
    fn programme(n: usize) -> Vec<f32> {
        let mut g = niruaudio::dsp::Noise::new(23);
        let (mut a, mut b) = (0.0f32, 0.0f32);
        (0..n)
            .map(|i| {
                let w = g.next();
                a += 0.08 * (w - a);
                b += 0.01 * (a - b);
                let t = i as f32 / 48000.0;
                let swell = 0.6 + 0.4 * (std::f32::consts::TAU * 0.7 * t).sin();
                swell * (0.55 * a + 1.6 * b + 0.02 * w)
                    + 0.06 * (std::f32::consts::TAU * 110.0 * t).sin()
            })
            .collect()
    }

    /// Band levels (dB) of `x` from a crude filter bank: lows, low mids,
    /// mids, presence, highs.
    fn bands(x: &[f32]) -> [f32; 5] {
        let cuts = [150.0f32, 600.0, 2500.0, 7000.0];
        let mut lp = [0.0f32; 4];
        let mut e = [0.0f64; 5];
        let a: Vec<f32> = cuts
            .iter()
            .map(|f| 1.0 - (-std::f32::consts::TAU * f / 48000.0).exp())
            .collect();
        for &v in x {
            for k in 0..4 {
                lp[k] += a[k] * (v - lp[k]);
            }
            let parts = [
                lp[0],
                lp[1] - lp[0],
                lp[2] - lp[1],
                lp[3] - lp[2],
                v - lp[3],
            ];
            for k in 0..5 {
                e[k] += (parts[k] * parts[k]) as f64;
            }
        }
        e.map(|v| 10.0 * (v / x.len() as f64 + 1e-20).log10() as f32)
    }

    /// Every preset measured on the programme: level against the input,
    /// band balance and how much it bends a loud tone. Presets stay near
    /// the input level and no two measure alike.
    #[test]
    fn presets_are_level_matched_and_distinct() {
        let n = 48000 * 3;
        let x = programme(n);
        let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        let in_db = 20.0 * rms(&x[n / 3..]).log10();
        let in_bands = bands(&x[n / 3..]);
        let mut feats: Vec<(String, Vec<f32>)> = Vec::new();
        for text in FACTORY {
            let p = parse_preset(&PARAMS, text, true);
            let mut t = tape::Tape::new(48000.0);
            let (mut l, mut r) = (x.clone(), x.clone());
            for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                t.process(&p.values, 2, a, b);
            }
            let level = 20.0 * rms(&l[n / 3..]).log10() - in_db;
            let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
            let b = bands(&l[n / 3..]);
            // The bend: harmonics of a loud 200 Hz tone, relative.
            let tone: Vec<f32> = (0..24000)
                .map(|i| 0.5 * (std::f32::consts::TAU * 200.0 * i as f32 / 48000.0).sin())
                .collect();
            let mut t = tape::Tape::new(48000.0);
            let (mut tl, mut tr) = (tone.clone(), tone.clone());
            for (a, b) in tl.chunks_mut(256).zip(tr.chunks_mut(256)) {
                t.process(&p.values, 2, a, b);
            }
            let seg = &tl[12000..];
            let harmonic = |k: f64| {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (i, v) in seg.iter().enumerate() {
                    let ph = std::f64::consts::TAU * 200.0 * k * i as f64 / 48000.0;
                    re += *v as f64 * ph.cos();
                    im += *v as f64 * ph.sin();
                }
                2.0 * (re * re + im * im).sqrt() / seg.len() as f64
            };
            let f1 = harmonic(1.0);
            // Even against odd: the colour of the bend.
            let even = 20.0 * (harmonic(2.0) / harmonic(3.0).max(1e-9)).log10() as f32;
            let total = (seg.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / seg.len() as f64)
                .sqrt()
                * std::f64::consts::SQRT_2;
            let bend = 10.0 * (((total * total - f1 * f1).max(1e-12)) / (f1 * f1)).log10() as f32;
            // The squash: spread of 50 ms levels (loud swell against quiet).
            let spread = |x: &[f32]| {
                let mut w: Vec<f32> = x
                    .chunks(2400)
                    .map(|c| 10.0 * (c.iter().map(|v| v * v).sum::<f32>() + 1e-12).log10())
                    .collect();
                w.sort_by(|a, b| a.total_cmp(b));
                w[w.len() * 9 / 10] - w[w.len() / 10]
            };
            let squash = spread(&x[n / 3..]) - spread(&l[n / 3..]);
            let mut f = vec![level, bend * 0.25, squash, even * 0.2];
            f.extend((0..5).map(|k| b[k] - in_bands[k] - level));
            eprintln!(
                "{:24} level {level:+5.1} dB peak {peak:.2} bend {bend:+6.1} dB even {even:+5.1} squash {squash:4.1} dB bands {:+5.1} {:+5.1} {:+5.1} {:+5.1} {:+5.1}",
                p.name, f[4], f[5], f[6], f[7], f[8]
            );
            assert!(level.abs() < 1.0, "{}: level {level:+.1} dB", p.name);
            assert!(peak < 1.0, "{}: peak {peak}", p.name);
            feats.push((p.name, f));
        }
        for (i, a) in feats.iter().enumerate() {
            for b in &feats[i + 1..] {
                let d =
                    a.1.iter()
                        .zip(&b.1)
                        .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
                assert!(d > 0.7, "{} and {} measure alike ({d:.2} dB)", a.0, b.0);
            }
        }
    }

    /// Going from each preset to the next while a tone plays never steps
    /// the waveform harder than the tone itself moves (no click from wow,
    /// hiss, filter or gain changes).
    #[test]
    fn switching_presets_does_not_click() {
        let presets: Vec<(String, Vec<f32>)> = FACTORY
            .iter()
            .map(|t| {
                let p = parse_preset(&PARAMS, t, true);
                (p.name, p.values)
            })
            .collect();
        let tone = |i: usize| 0.25 * (std::f32::consts::TAU * 150.0 * i as f32 / 48000.0).sin();
        // A click is broadband: it shows in the second difference.
        let click = |s: &[f32]| {
            s.windows(3)
                .fold(0.0f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
        };
        let mut worst = 0.0f32;
        for (a, b) in presets.iter().zip(presets.iter().cycle().skip(1)) {
            let mut quiet = a.1.clone();
            quiet[HISS] = 0.0;
            let mut quiet_b = b.1.clone();
            quiet_b[HISS] = 0.0;
            let mut t = tape::Tape::new(48000.0);
            let mut out = Vec::new();
            let mut i = 0;
            for blk in 0..300 {
                let v = if blk < 150 { &quiet } else { &quiet_b };
                let mut l: Vec<f32> = (i..i + 256).map(tone).collect();
                let mut r = l.clone();
                t.process(v, 2, &mut l, &mut r);
                out.extend_from_slice(&l);
                i += 256;
            }
            let at = 150 * 256;
            let settled = click(&out[at - 9600..at]).max(click(&out[out.len() - 9600..]));
            // Below 0.001 (about -60 dBFS of broadband step) nothing is heard.
            let ratio = click(&out[at - 2..at + 2400]) / settled.max(0.001 / 1.5);
            worst = worst.max(ratio);
            assert!(
                ratio < 1.5,
                "{} to {}: a click {ratio:.2} times the tone's",
                a.0,
                b.0
            );
        }
        eprintln!("worst click across a preset change: {worst:.2} x the tone's");
    }
}
