//! NIRUEQ: vintage and modern equaliser for tracks, vocals and the mix,
//! as CLAP, VST3 and LV2 from one library.
pub mod analyser;
pub mod design;
pub mod display;
pub mod eq;
pub mod params;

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
    include_str!("../presets/02-vocal-presence.toml"),
    include_str!("../presets/03-death-growl-body.toml"),
    include_str!("../presets/04-doom-clean-vocal-air.toml"),
    include_str!("../presets/05-whisper-clarity.toml"),
    include_str!("../presets/17-growl-clarity.toml"),
    include_str!("../presets/25-ritual-chant-body.toml"),
    include_str!("../presets/26-dynamic-de-harsh.toml"),
    include_str!("../presets/06-kick-thump.toml"),
    include_str!("../presets/07-snare-crack.toml"),
    include_str!("../presets/08-ritual-drums.toml"),
    include_str!("../presets/20-drum-machine-snap.toml"),
    include_str!("../presets/21-pagan-frame-drum.toml"),
    include_str!("../presets/09-doom-guitar-wall.toml"),
    include_str!("../presets/18-guitar-wall-width.toml"),
    include_str!("../presets/24-black-metal-fizz-tamer.toml"),
    include_str!("../presets/10-bass-weight.toml"),
    include_str!("../presets/19-goth-bass-clank.toml"),
    include_str!("../presets/11-drone-darkener.toml"),
    include_str!("../presets/12-dark-ambient-haze.toml"),
    include_str!("../presets/13-mix-bus-polish.toml"),
    include_str!("../presets/27-dynamic-mud-control.toml"),
    include_str!("../presets/14-master-air.toml"),
    include_str!("../presets/23-mono-bass-master.toml"),
    include_str!("../presets/15-industrial-grind.toml"),
    include_str!("../presets/16-old-radio.toml"),
    include_str!("../presets/22-cassette-noir.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUEQ",
    slug: "nirueq",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Vintage and modern equaliser for tracks, vocals and the mix",
    clap_id: "io.github.nirucon.nirueq",
    clap_features: &["audio-effect", "equalizer", "stereo"],
    vst3_cid: [
        0xc3, 0x9c, 0x2a, 0x01, 0x93, 0x99, 0x48, 0xcf, 0xab, 0xdb, 0x0f, 0xa2, 0x32, 0xf4, 0x38,
        0x81,
    ],
    vst3_category: "Fx|EQ",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirueq",
    lv2_class: "lv2:EQPlugin",
};

/// The display's id.
pub const CURVE: u32 = 0;

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let group = |x, w, label| Widget::Group {
        rect: R::new(x, 272.0, w, 268.0),
        label,
    };
    // Columns: the cuts are narrow, the four bands wide.
    let (cut_w, band_w) = (122.0, 166.0);
    let lc = 16.0;
    let low = lc + cut_w + 8.0;
    let lm = low + band_w + 8.0;
    let hm = lm + band_w + 8.0;
    let hi = hm + band_w + 8.0;
    let hc = hi + band_w + 8.0;
    let (y1, y2, y3) = (334.0, 416.0, 498.0);
    let (big, small) = (48.0, 40.0);
    let left = |x: f32| x + 42.0;
    let right = |x: f32| x + 124.0;
    let mid = |x: f32| x + band_w * 0.5;
    let cut_mid = |x: f32| x + cut_w * 0.5;
    EditorSpec {
        width: 980.0,
        height: 642.0,
        tagline: "EQUALISER",
        widgets: vec![
            Widget::Display {
                rect: R::new(16.0, 60.0, 948.0, 204.0),
                id: CURVE,
            },
            group(lc, cut_w, "Low cut"),
            knob(LOWCUT_FREQ, cut_mid(lc), y1, big, "Freq"),
            knob(LOWCUT_SLOPE, cut_mid(lc), y2, small, "Slope"),
            group(low, band_w, "Low"),
            knob(LOW_BOOST, left(low), y1, big, "Boost"),
            knob(LOW_ATTEN, right(low), y1, big, "Atten"),
            knob(LOW_FREQ, mid(low), y2, small, "Freq"),
            group(lm, band_w, "Low mid"),
            knob(LM_FREQ, left(lm), y1, big, "Freq"),
            knob(LM_GAIN, right(lm), y1, big, "Gain"),
            knob(LM_Q, mid(lm), y2, small, "Q"),
            knob(LM_DYN, left(lm), y3, small, "Dynamic"),
            knob(LM_DYN_THR, right(lm), y3, small, "Dyn thr"),
            group(hm, band_w, "High mid"),
            knob(HM_FREQ, left(hm), y1, big, "Freq"),
            knob(HM_GAIN, right(hm), y1, big, "Gain"),
            knob(HM_Q, mid(hm), y2, small, "Q"),
            knob(HM_DYN, left(hm), y3, small, "Dynamic"),
            knob(HM_DYN_THR, right(hm), y3, small, "Dyn thr"),
            group(hi, band_w, "High"),
            knob(HIGH_FREQ, left(hi), y1, big, "Freq"),
            knob(HIGH_GAIN, right(hi), y1, big, "Gain"),
            Widget::Switch {
                param: HIGH_SHAPE,
                rect: R::new(mid(hi) - 64.0, 406.0, 128.0, 24.0),
                label: "Shape",
            },
            group(hc, cut_w, "High cut"),
            knob(HIGHCUT_FREQ, cut_mid(hc), y1, big, "Freq"),
            knob(HIGHCUT_SLOPE, cut_mid(hc), y2, small, "Slope"),
            Widget::Group {
                rect: R::new(16.0, 546.0, 948.0, 78.0),
                label: "",
            },
            Widget::Switch {
                param: CHARACTER,
                rect: R::new(40.0, 574.0, 316.0, 26.0),
                label: "Character",
            },
            knob(DRIVE, 418.0, 586.0, small, "Drive"),
            Widget::Switch {
                param: STEREO,
                rect: R::new(486.0, 574.0, 234.0, 26.0),
                label: "Stereo mode",
            },
            Widget::Toggle {
                param: AUTO_GAIN,
                rect: R::new(746.0, 576.0, 112.0, 22.0),
                label: "Auto gain",
            },
            knob(OUTPUT, 910.0, 586.0, small, "Output"),
        ],
        ..Default::default()
    }
}

pub struct NiruEq {
    eq: eq::Eq,
}

impl Plugin for NiruEq {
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
        NiruEq {
            eq: eq::Eq::new(sample_rate),
        }
    }

    fn reset(&mut self) {
        self.eq.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.eq
            .process(values, ctx.transport.offline, Some(ctx.shared), l, r);
    }

    fn scope_len() -> usize {
        analyser::SCOPE_LEN
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        if id == 0 {
            display::draw_background(c, rect, pal);
        }
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        if id == CURVE {
            display::draw(c, rect, shared, pal);
        }
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        if id == CURVE {
            display::look(shared)
        } else {
            0
        }
    }
}

niruaudio::export_plugin!(NiruEq);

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
            assert!(
                text.lines().any(|l| l.trim_start().starts_with('#')),
                "{} says what it is for",
                p.name
            );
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
        assert_eq!(FACTORY.len(), 27);
    }

    /// Presets are audibly distinct: their curves differ by at least a
    /// couple of dB somewhere (or in character, stereo mode or drive).
    #[test]
    fn presets_are_distinct() {
        let sr = 48000.0;
        let curves: Vec<(String, Vec<f32>, Vec<f32>)> = FACTORY
            .iter()
            .map(|t| {
                let p = parse_preset(&PARAMS, t, true);
                let c = design::design(&design::Settings::from_values(&p.values), sr);
                let r = (0..40)
                    .map(|k| {
                        let f = 20.0 * 1000f32.powf(k as f32 / 39.0);
                        design::response_db(&c, sr, f)
                    })
                    .collect();
                (p.name, p.values, r)
            })
            .collect();
        for i in 0..curves.len() {
            for j in i + 1..curves.len() {
                let (a, b) = (&curves[i], &curves[j]);
                let d =
                    a.2.iter()
                        .zip(&b.2)
                        .map(|(x, y)| (x - y).abs())
                        .fold(0.0, f32::max);
                // Another stereo mode is another sound; another character
                // or drive counts only with some difference in the curve.
                let other = a.1[STEREO] != b.1[STEREO]
                    || (d > 1.0
                        && (a.1[CHARACTER] != b.1[CHARACTER]
                            || (a.1[DRIVE] - b.1[DRIVE]).abs() > 20.0));
                assert!(
                    d > 2.0 || other,
                    "{} and {} are too alike ({d:.2} dB)",
                    a.0,
                    b.0
                );
            }
        }
    }

    #[test]
    fn the_editor_fits_and_uses_every_parameter() {
        let spec = editor_spec();
        let mut used = vec![false; PARAMS.len()];
        let mut rects = Vec::new();
        for w in &spec.widgets {
            match w {
                Widget::Knob {
                    param, x, y, size, ..
                } => {
                    used[*param] = true;
                    // The label above, the value below.
                    rects.push(R::new(x - 32.0, y - size * 0.5 - 17.0, 64.0, size + 34.0));
                }
                Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                    used[*param] = true;
                    rects.push(R::new(rect.x, rect.y - 15.0, rect.w, rect.h + 15.0));
                }
                Widget::Display { rect, .. } => rects.push(*rect),
                _ => {}
            }
        }
        assert!(used.iter().all(|u| *u), "{used:?}");
        for (i, a) in rects.iter().enumerate() {
            assert!(a.x >= 0.0 && a.right() <= spec.width && a.bottom() <= spec.height);
            for b in &rects[i + 1..] {
                assert!(!a.intersects(b), "{a:?} overlaps {b:?}");
            }
        }
    }

    /// The display redraws only when something it shows changed.
    #[test]
    fn display_look_is_stable_when_idle() {
        let shared = niruaudio::plugin::new_shared::<NiruEq>();
        // Let the (empty) spectrum settle.
        let mut last = 0;
        for _ in 0..3 {
            last = NiruEq::display_look(CURVE, &shared);
        }
        assert_eq!(NiruEq::display_look(CURVE, &shared), last);
        shared.set(LM_GAIN, 3.0);
        let moved = NiruEq::display_look(CURVE, &shared);
        assert_ne!(moved, last);
        assert_eq!(NiruEq::display_look(CURVE, &shared), moved);
        // New analyser data changes it too.
        for i in 0..analyser::BINS {
            shared.scope[analyser::SCOPE_RAW + i].set(-20.0);
        }
        shared.scope[analyser::SCOPE_COUNT].set(1.0);
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert_ne!(NiruEq::display_look(CURVE, &shared), moved);
    }

    /// Every preset keeps pink noise at a sensible level (measured, and
    /// tuned with the Output knob where a preset removes a lot).
    #[test]
    fn presets_keep_a_sensible_level() {
        let sr = 48000.0;
        let mut nz = niruaudio::dsp::Noise::new(21);
        let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
        let x: Vec<f32> = (0..sr as usize * 3)
            .map(|_| {
                let w = nz.next();
                b0 = 0.99765 * b0 + w * 0.0990460;
                b1 = 0.96300 * b1 + w * 0.2965164;
                b2 = 0.57000 * b2 + w * 1.0526913;
                (b0 + b1 + b2 + w * 0.1848) * 0.05
            })
            .collect();
        let rms = |y: &[f32]| (y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt();
        for text in FACTORY {
            let p = parse_preset(&PARAMS, text, true);
            let mut e = eq::Eq::new(sr);
            let (mut l, mut r) = (x.clone(), x.clone());
            for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
                e.process(&p.values, false, None, a, b);
            }
            let db = 20.0 * (rms(&l[4800..]) / rms(&x[4800..])).log10();
            eprintln!("{:24} {db:+.1} dB", p.name);
            assert!(db.abs() < 4.0, "{}: {db:+.1} dB", p.name);
        }
    }

    #[test]
    fn zero_latency_and_no_tail() {
        let shared = niruaudio::plugin::new_shared::<NiruEq>();
        let p = NiruEq::new(48000.0, 512, shared);
        assert_eq!(p.latency(), 0);
        assert_eq!(p.tail_samples(), 0);
    }
}
#[cfg(test)]
mod sweeps {
    use super::*;

    /// Fast moves of the filters while a low tone plays leave no zipper
    /// (a broadband step shows in the second difference). With the
    /// transposed sections of 0.5 a high cut sweep from 22 kHz to 1.5 kHz
    /// measured 0.037 here; the direct form sections measure about 0.001.
    #[test]
    fn filter_sweeps_do_not_zipper() {
        let base: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
        let tone = |i: usize| 0.25 * (std::f32::consts::TAU * 150.0 * i as f32 / 48000.0).sin();
        let click = |s: &[f32]| {
            s.windows(3)
                .fold(0.0f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
        };
        for (name, k, a, b) in [
            ("high cut", HIGHCUT_FREQ, 22000.0, 1500.0),
            ("high cut low", HIGHCUT_FREQ, 8000.0, 1000.0),
            ("low mid gain", LM_GAIN, 0.0, 12.0),
            ("low mid freq", LM_FREQ, 100.0, 2000.0),
            ("high mid gain", HM_GAIN, -12.0, 12.0),
            ("low cut", LOWCUT_FREQ, 10.0, 120.0),
            ("low boost", LOW_BOOST, 0.0, 10.0),
        ] {
            let mut va = base.clone();
            va[k] = a;
            va[HIGHCUT_SLOPE] = 3.0;
            va[LOWCUT_SLOPE] = 2.0;
            let mut vb = va.clone();
            vb[k] = b;
            let mut e = eq::Eq::new(48000.0);
            let mut out = Vec::new();
            let mut i = 0;
            for blk in 0..300 {
                let v = if blk < 150 { &va } else { &vb };
                let mut l: Vec<f32> = (i..i + 256).map(tone).collect();
                let mut r = l.clone();
                e.process(v, false, None, &mut l, &mut r);
                out.extend_from_slice(&l);
                i += 256;
            }
            let at = 150 * 256;
            let across = click(&out[at - 2..at + 4800]);
            let settled = click(&out[at - 9600..at]).max(click(&out[out.len() - 9600..]));
            eprintln!("{name:14} {across:.5} (settled {settled:.5})");
            assert!(across < 0.002, "{name}: {across}");
        }
    }
}
