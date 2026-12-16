//! NIRUVERB: dark reverb, from rooms and plates to cathedrals, caves and the
//! abyss, as CLAP, VST3 and LV2 from one library.
pub mod display;

pub use niruaudio::engines::verb::{params, reverb, spaces};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-cathedral-of-ash.toml"),
    include_str!("../presets/03-dark-hall.toml"),
    include_str!("../presets/04-sunken-cathedral.toml"),
    include_str!("../presets/22-doom-riff-cavern.toml"),
    include_str!("../presets/23-stave-church.toml"),
    include_str!("../presets/05-small-room.toml"),
    include_str!("../presets/06-vocal-plate.toml"),
    include_str!("../presets/07-doom-vocal-hall.toml"),
    include_str!("../presets/21-death-growl-chamber.toml"),
    include_str!("../presets/24-smoky-back-room.toml"),
    include_str!("../presets/08-drum-room.toml"),
    include_str!("../presets/09-ritual-drums.toml"),
    include_str!("../presets/10-bone-cave.toml"),
    include_str!("../presets/19-tunnel-of-bones.toml"),
    include_str!("../presets/20-goth-snare-plate.toml"),
    include_str!("../presets/11-glacier-cave.toml"),
    include_str!("../presets/12-the-abyss.toml"),
    include_str!("../presets/13-endless-void.toml"),
    include_str!("../presets/17-frozen-glacier.toml"),
    include_str!("../presets/14-frozen-choir.toml"),
    include_str!("../presets/15-octave-below.toml"),
    include_str!("../presets/16-death-industrial-chamber.toml"),
    include_str!("../presets/18-reverse-ritual-swell.toml"),
    include_str!("../presets/25-the-descent.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUVERB",
    slug: "niruverb",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Dark reverb: rooms and plates to cathedrals, caves and the abyss",
    clap_id: "io.github.nirucon.niruverb",
    clap_features: &["audio-effect", "reverb", "stereo"],
    vst3_cid: [
        0x5f, 0x2a, 0x3c, 0xdb, 0x5e, 0x7d, 0x4c, 0xcc, 0x98, 0x0a, 0xfc, 0x97, 0x8e, 0x75, 0x37,
        0xd4,
    ],
    vst3_category: "Fx|Reverb",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niruverb",
    lv2_class: "lv2:ReverbPlugin",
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
    let row = 320.0;
    let low = 426.0;
    EditorSpec {
        width: 820.0,
        height: 480.0,
        tagline: "DARK SPACES",
        widgets: vec![
            Widget::Display {
                rect: R::new(16.0, 62.0, 392.0, 134.0),
                id: display::DECAY_VIEW,
            },
            Widget::Display {
                rect: R::new(416.0, 62.0, 188.0, 134.0),
                id: display::LIVE_VIEW,
            },
            Widget::Vu {
                meter: MeterSource::Output,
                rect: R::new(620.0, 62.0, 184.0, 134.0),
                label: "Output",
            },
            // The space.
            Widget::Group {
                rect: R::new(16.0, 208.0, 588.0, 168.0),
                label: "",
            },
            Widget::Switch {
                param: SPACE,
                rect: R::new(30.0, 232.0, 560.0, 24.0),
                label: "Space",
            },
            knob(PREDELAY, 70.0, row, 50.0, "Pre-delay"),
            knob(SIZE, 170.0, row, 80.0, "Size"),
            knob(DECAY, 290.0, row, 80.0, "Decay"),
            knob(LOW_DECAY, 400.0, row, 50.0, "Low decay"),
            knob(HIGH_DECAY, 480.0, row, 50.0, "High decay"),
            knob(EARLY, 556.0, row, 50.0, "Early"),
            // Hold and mix.
            Widget::Group {
                rect: R::new(616.0, 208.0, 188.0, 168.0),
                label: "",
            },
            Widget::Toggle {
                param: FREEZE,
                rect: R::new(632.0, 232.0, 156.0, 24.0),
                label: "Freeze",
            },
            knob(MIX, 672.0, row, 80.0, "Mix"),
            knob(OUTPUT, 762.0, row, 50.0, "Output"),
            // The tail.
            Widget::Group {
                rect: R::new(16.0, 388.0, 788.0, 80.0),
                label: "",
            },
            Widget::Switch {
                param: PITCH,
                rect: R::new(30.0, 420.0, 214.0, 26.0),
                label: "Pitch",
            },
            knob(PITCH_AMOUNT, 280.0, low, 34.0, "Amount"),
            knob(MODULATION, 348.0, low, 34.0, "Modulation"),
            knob(DRIVE, 416.0, low, 34.0, "Drive"),
            knob(DUCKING, 484.0, low, 34.0, "Ducking"),
            knob(SWELL, 552.0, low, 34.0, "Swell"),
            knob(WIDTH, 620.0, low, 34.0, "Width"),
            knob(LOW_CUT, 688.0, low, 34.0, "Low cut"),
            knob(HIGH_CUT, 756.0, low, 34.0, "High cut"),
        ],
        ..Default::default()
    }
}

pub struct NiruVerb {
    verb: reverb::Reverb,
}

impl Plugin for NiruVerb {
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
        NiruVerb {
            verb: reverb::Reverb::new(sample_rate),
        }
    }
    fn reset(&mut self) {
        self.verb.reset();
    }
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.verb.process(values, Some(ctx.shared), l, r);
    }
    fn scope_len() -> usize {
        reverb::SCOPE_LEN
    }
    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }
    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::draw_background(id, c, rect, pal);
    }
    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }
    fn tail_samples(&self) -> u32 {
        self.verb.tail
    }
    fn self_noise(values: &[f32]) -> bool {
        values.get(FREEZE).is_some_and(|v| *v >= 0.5)
    }
    fn reduction_db(&self) -> f32 {
        self.verb.duck_db()
    }
}

niruaudio::export_plugin!(NiruVerb);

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
                text.lines().any(|l| l.starts_with("# ")),
                "{}: a comment says what it is for",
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
        assert_eq!(FACTORY.len(), 25);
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
        let bounds = R::new(0.0, 0.0, spec.width, spec.height);
        for w in &spec.widgets {
            match w {
                Widget::Knob {
                    param, x, y, size, ..
                } => {
                    used[*param] = true;
                    assert!(bounds.contains(x - size * 0.5, y - size * 0.5 - 17.0));
                    assert!(bounds.contains(x + size * 0.5, y + size * 0.5 + 16.0));
                }
                Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                    used[*param] = true;
                    assert!(rect.right() <= spec.width && rect.bottom() <= spec.height);
                }
                _ => {}
            }
        }
        assert!(used.iter().all(|u| *u), "{used:?}");
    }

    /// Every preset measured: level through it, decay of its wet sound and
    /// the brightness of its tail. They must be sane and differ.
    #[test]
    fn presets_are_level_matched_and_distinct() {
        // (The cost test it kept out of the way runs in niruaudio's
        // engines::verb tests now, in another test binary.)
        let sr = 48000.0;
        let mut feats: Vec<(String, f32, f32, f32)> = Vec::new();
        for text in FACTORY {
            let p = parse_preset(&PARAMS, text, true);
            // Level: a pink-ish noise phrase through the preset as is.
            let mut rv = reverb::Reverb::new(sr);
            let mut g = niruaudio::dsp::Noise::new(17);
            let mut lp = 0.0f32;
            let n = (sr * 3.0) as usize;
            let src: Vec<f32> = (0..n)
                .map(|_| {
                    lp += 0.08 * (g.next() - lp);
                    lp * 1.2
                })
                .collect();
            let (mut l, mut r) = (src.clone(), src.clone());
            for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
                rv.process(&p.values, None, a, b);
            }
            let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
            let level = 20.0 * (rms(&l[n / 2..]) / rms(&src[n / 2..])).log10();
            let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
            // The wet impulse response: decay and brightness.
            let mut v = p.values.clone();
            v[MIX] = 100.0;
            v[FREEZE] = 0.0;
            let mut rv = reverb::Reverb::new(sr);
            let len = (sr * 4.0) as usize;
            let mut l = vec![0.0; len];
            let mut r = vec![0.0; len];
            l[0] = 1.0;
            r[0] = 1.0;
            for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
                rv.process(&v, None, a, b);
            }
            let e = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>().max(1e-20);
            // Energy in 0.5..1 s over 0..0.5 s, in dB (how fast it falls).
            let half = (sr * 0.5) as usize;
            let fall = 10.0 * (e(&l[half..2 * half]) / e(&l[..half])).log10();
            // Brightness: share of high energy in the tail (first difference).
            let d: Vec<f32> = l[half..2 * half].windows(2).map(|w| w[1] - w[0]).collect();
            let bright = 10.0 * (e(&d) / e(&l[half..2 * half])).log10();
            eprintln!(
                "{:26} level {level:+5.1} dB peak {peak:.2} fall {fall:+6.1} dB bright {bright:+6.1} dB",
                p.name
            );
            assert!(peak < 1.0, "{}: peak {peak}", p.name);
            assert!((-9.0..3.0).contains(&level), "{}: level {level}", p.name);
            feats.push((p.name, level, fall, bright));
        }
        for (i, a) in feats.iter().enumerate() {
            for b in &feats[i + 1..] {
                let d = (a.2 - b.2).abs() + (a.3 - b.3).abs();
                assert!(d > 0.5, "{} and {} sound alike", a.0, b.0);
            }
        }
    }

    #[test]
    fn the_display_look_follows_parameters_and_history() {
        let shared = niruaudio::plugin::new_shared::<NiruVerb>();
        let (d, l) = (display::DECAY_VIEW, display::LIVE_VIEW);
        let (a, b) = (display::look(d, &shared), display::look(l, &shared));
        assert_eq!(a, display::look(d, &shared));
        shared.set(DECAY, 12_000.0);
        assert_ne!(a, display::look(d, &shared));
        assert_eq!(b, display::look(l, &shared));
        shared.scope[reverb::SCOPE_COUNT].set(3.0);
        assert_ne!(b, display::look(l, &shared));
    }
}
