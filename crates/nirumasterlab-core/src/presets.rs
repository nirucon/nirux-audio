//! The factory presets: plain TOML in the kit's preset format, one file
//! per preset in `presets/`, shared by the app and the plugin (user
//! presets saved in either one appear in both, in
//! `~/.local/share/nirux-audio/presets/nirumasterlab/`).
//!
//! Each file starts with a comment that says what the preset is for; the
//! voicing intent of every family is in NOTES.md.
use crate::chain::{Chain, Profile, Settings, TrackTone};
use crate::params::PARAMS;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-transparent-master.toml"),
    include_str!("../presets/03-abyssal-space.toml"),
    include_str!("../presets/04-cold-cavern-drift.toml"),
    include_str!("../presets/05-ritual-ash-tape.toml"),
    include_str!("../presets/06-rust-furnace.toml"),
    include_str!("../presets/07-power-electronics-wall.toml"),
    include_str!("../presets/08-concrete-bunker.toml"),
    include_str!("../presets/09-steel-pulse-ebm.toml"),
    include_str!("../presets/10-factory-floor.toml"),
    include_str!("../presets/11-cold-machine.toml"),
    include_str!("../presets/12-death-metal-modern.toml"),
    include_str!("../presets/13-old-school-death.toml"),
    include_str!("../presets/14-brutal-low-tuned.toml"),
    include_str!("../presets/15-raw-black-metal.toml"),
    include_str!("../presets/16-atmospheric-black-metal.toml"),
    include_str!("../presets/17-second-wave-frost.toml"),
    include_str!("../presets/18-doom-weight.toml"),
    include_str!("../presets/19-epic-doom-hall.toml"),
    include_str!("../presets/20-traditional-doom-valve.toml"),
    include_str!("../presets/21-funeral-procession.toml"),
    include_str!("../presets/22-mourning-cathedral.toml"),
    include_str!("../presets/23-grave-earth-tape.toml"),
    include_str!("../presets/24-sludge-swamp.toml"),
    include_str!("../presets/25-stoner-fuzz-desert.toml"),
    include_str!("../presets/26-smoke-filled-reel.toml"),
    include_str!("../presets/27-dungeon-tape-hiss.toml"),
    include_str!("../presets/28-castle-keep.toml"),
    include_str!("../presets/29-winter-crypt.toml"),
    include_str!("../presets/30-pagan-hearth.toml"),
    include_str!("../presets/31-neofolk-acoustic.toml"),
    include_str!("../presets/32-forest-ritual.toml"),
    include_str!("../presets/33-darkwave-club.toml"),
    include_str!("../presets/34-gothic-rock-velvet.toml"),
    include_str!("../presets/35-cold-wave-night.toml"),
    include_str!("../presets/36-drone-monolith.toml"),
    include_str!("../presets/37-feedback-altar.toml"),
    include_str!("../presets/38-endless-hum.toml"),
    include_str!("../presets/39-70s-tape-warmth.toml"),
    include_str!("../presets/40-80s-cassette-demo.toml"),
    include_str!("../presets/41-90s-cd-era.toml"),
    include_str!("../presets/42-rehearsal-tape-black-metal.toml"),
    include_str!("../presets/43-warm-reel-to-reel.toml"),
    include_str!("../presets/44-transformer-warmth.toml"),
    include_str!("../presets/45-vinyl-doom.toml"),
    include_str!("../presets/46-vinyl-dark-ambient.toml"),
    include_str!("../presets/47-cassette-duplication-master.toml"),
    include_str!("../presets/48-streaming-dynamic.toml"),
    include_str!("../presets/49-cd-loud-master.toml"),
    include_str!("../presets/50-rock-arena.toml"),
    include_str!("../presets/51-classic-rock-warmth.toml"),
    include_str!("../presets/52-garage-rock-edge.toml"),
    include_str!("../presets/53-modern-pop-sheen.toml"),
    include_str!("../presets/54-radio-ready.toml"),
    include_str!("../presets/55-indie-pop-air.toml"),
    include_str!("../presets/56-club-master.toml"),
    include_str!("../presets/57-synthwave-glow.toml"),
    include_str!("../presets/58-deep-house-space.toml"),
    include_str!("../presets/59-hip-hop-boom.toml"),
    include_str!("../presets/60-trap-sub.toml"),
    include_str!("../presets/61-lo-fi-beat-tape.toml"),
    include_str!("../presets/62-acoustic-natural.toml"),
    include_str!("../presets/63-singer-songwriter-warm.toml"),
    include_str!("../presets/64-folk-room.toml"),
    include_str!("../presets/65-concert-hall.toml"),
    include_str!("../presets/66-jazz-club-warmth.toml"),
    include_str!("../presets/67-chamber-clarity.toml"),
    include_str!("../presets/68-podcast-voice.toml"),
    include_str!("../presets/69-audiobook-clean.toml"),
    include_str!("../presets/70-radio-voice.toml"),
];

/// Parsed factory presets (name, category, values).
pub fn factory() -> Vec<niruaudio::preset::Preset> {
    FACTORY
        .iter()
        .map(|t| niruaudio::preset::parse_preset(&PARAMS, t, true))
        .collect()
}

/// A deterministic test mix (two minutes at most): a kick and sub on the
/// beat, a distorted low guitar chord, a noisy snare, cymbal hiss and a
/// wide pad, at about -18 LUFS. Used by the golden tests and the
/// pictures; never a recording.
pub fn test_mix(sr: f32, secs: f32) -> (Vec<f32>, Vec<f32>) {
    use std::f32::consts::TAU;
    let n = (sr * secs) as usize;
    let mut nz = niruaudio::dsp::Noise::new(0x1234_5678);
    let mut hp = 0.0f32;
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    let beat = 60.0 / 92.0;
    for i in 0..n {
        let t = i as f32 / sr;
        let b = (t / beat).fract() * beat;
        let bar = ((t / beat) as usize) % 4;
        let kick = (TAU * (48.0 + 60.0 * (-b * 30.0).exp()) * b).sin() * (-b * 9.0).exp();
        let snare_t = if bar % 2 == 1 { b } else { 10.0 };
        let w = nz.next();
        hp = 0.7 * hp + 0.3 * w;
        let snare = (w - hp) * (-snare_t * 18.0).exp() * 0.9;
        let gtr = [55.0f32, 82.4, 110.0]
            .iter()
            .map(|f| ((TAU * f * t).sin() * 4.0).tanh())
            .sum::<f32>()
            * 0.07;
        let cym = (w - hp) * 0.04;
        let pad = (TAU * 220.0 * t + 0.3 * (TAU * 0.2 * t).sin()).sin() * 0.05;
        let pad2 = (TAU * 330.0 * t).sin() * 0.04;
        l.push(0.32 * kick + snare * 0.5 + gtr * 1.1 + cym + pad);
        r.push(0.32 * kick + snare * 0.45 + gtr * 0.9 + cym * 0.8 + pad2);
    }
    (l, r)
}

/// Deterministic songs played one into the next with no silence between
/// them (0.60, for the track marker tests): song `k` lasts `lens[k]`
/// seconds, has its own tempo and key, tremolo-picked distorted guitar,
/// bass, kick, snare and hi-hats; the band stops 1.2 s before a song's
/// end and its last chord rings out into the next song, which starts
/// with a four-hit hi-hat count-in at its first sample. Returns the audio and where each
/// song starts (frames). Never a recording.
pub fn test_songs(sr: f32, lens: &[f32]) -> (Vec<f32>, Vec<f32>, Vec<usize>) {
    use std::f32::consts::TAU;
    let mut starts = Vec::new();
    let mut total = 0usize;
    for s in lens {
        starts.push(total);
        total += (s * sr).round() as usize;
    }
    let mut nz = niruaudio::dsp::Noise::new(0x5eed_0060);
    let (mut hp, mut lp) = (0.0f32, 0.0f32);
    let mut l = Vec::with_capacity(total);
    let mut r = Vec::with_capacity(total);
    let mut ring = 0.0f32;
    let decay = (-1.5 / sr).exp();
    let chord = |t: f32, root: f32| {
        [1.0f32, 1.5, 2.0]
            .iter()
            .map(|m| ((TAU * root * 2.0 * m * t).sin() * 6.0).tanh())
            .sum::<f32>()
            * 0.08
    };
    for i in 0..total {
        let k = starts.iter().rposition(|s| *s <= i).unwrap_or(0);
        let t = (i - starts[k]) as f32 / sr;
        let tg = i as f32 / sr;
        let bpm = 150.0 + 24.0 * k as f32;
        let beat = 60.0 / bpm;
        let root = [41.2f32, 46.25, 55.0, 36.7][k % 4];
        // The count-in: four hats a beat apart, then the band.
        let count = if k > 0 { 4.0 * beat } else { 0.0 };
        let w = nz.next();
        hp = 0.6 * hp + 0.4 * w;
        let hiss = w - hp;
        let mut hat = 0.0;
        let mut band = 1.0f32;
        if t < count {
            let b = (t / beat).fract() * beat;
            hat = hiss * (-b * 60.0).exp() * 0.5;
            band = 0.0;
        }
        let tb = t - count;
        // The band stops 1.2 s before a song that another follows ends:
        // its last chord rings out into the next song's count-in.
        let len = lens[k];
        if k + 1 < lens.len() && t > len - 1.2 {
            band = 0.0;
        }
        let (mut kick, mut snare, mut bass) = (0.0f32, 0.0f32, 0.0f32);
        let gtr;
        // Cymbals wash over the band and ring out with the last chord.
        let mut wash = hiss * 0.12 * ring;
        if band > 0.0 {
            let b = (tb / beat).fract() * beat;
            let beat_no = (tb / beat) as usize;
            kick = (TAU * (45.0 + 70.0 * (-b * 35.0).exp()) * b).sin() * (-b * 10.0).exp();
            if beat_no % 2 == 1 {
                snare = hiss * (-b * 16.0).exp() * 0.8;
            }
            let e = (tb / (beat * 0.5)).fract() * beat * 0.5;
            hat = hiss * (-e * 80.0).exp() * 0.25;
            // Tremolo picking: sixteenths.
            let q = (tb / (beat * 0.25)).fract();
            let pick = 0.55 + 0.45 * (-q * 6.0).exp();
            gtr = chord(tg, root) * pick;
            bass = (TAU * root * tg).sin() * 0.22;
            ring = 1.0;
            wash = hiss * 0.12;
        } else {
            // The song's last chord rings out (under the next count-in).
            ring *= decay;
            let k_ring = if t < count { k + 3 } else { k };
            gtr = chord(tg, [41.2f32, 46.25, 55.0, 36.7][k_ring % 4]) * ring;
        }
        lp = 0.4 * lp + 0.6 * gtr;
        l.push(0.3 * kick + 0.5 * snare + 1.1 * lp + 0.9 * hat + bass + wash);
        r.push(0.3 * kick + 0.45 * snare + 0.9 * lp + 0.7 * hat + bass + 0.8 * wash);
    }
    (l, r, starts)
}

/// A preset's sound as numbers: band levels (low, low mid, mid, presence,
/// air) and the side level in dB, the crest factor and the peak, after
/// the chain with a fixed drive. Rounded to 0.1 dB.
pub fn fingerprint(values: &[f32], sr: f32) -> Vec<f32> {
    use crate::filters::{Coefs, Section};
    let (mut l, mut r) = test_mix(sr, 8.0);
    let drive = values[crate::params::LOUDNESS] + 20.0;
    let s = Settings::new(values, Profile::Master, &TrackTone::default(), 0.0, drive);
    let mut c = Chain::new(sr);
    c.prepare(&s);
    c.process(&s, &mut l, &mut r);
    let skip = (sr * 2.0) as usize;
    let (l, r) = (&l[skip..], &r[skip..]);
    let band = |lo: f32, hi: f32| -> f32 {
        let mut f = [
            Section::new(Coefs::high_pass(sr, lo, std::f64::consts::FRAC_1_SQRT_2)),
            Section::new(Coefs::low_pass(sr, hi, std::f64::consts::FRAC_1_SQRT_2)),
        ];
        let mut e = 0.0f64;
        for i in 0..l.len() {
            let m = 0.5 * (l[i] + r[i]) as f64;
            let y = crate::filters::cascade(&mut f, m);
            e += y * y;
        }
        (10.0 * (e / l.len() as f64 + 1e-20).log10()) as f32
    };
    let side: f64 = l
        .iter()
        .zip(r)
        .map(|(a, b)| (0.5 * (a - b)) as f64)
        .map(|x| x * x)
        .sum::<f64>()
        / l.len() as f64;
    let rms: f64 = l.iter().map(|a| (*a as f64) * (*a as f64)).sum::<f64>() / l.len() as f64;
    let peak = l.iter().chain(r).fold(0.0f32, |m, v| m.max(v.abs()));
    let v = [
        band(30.0, 120.0),
        band(150.0, 500.0),
        band(600.0, 2500.0),
        band(2800.0, 6000.0),
        band(8000.0, 16000.0),
        (10.0 * (side + 1e-20).log10()) as f32,
        20.0 * peak.max(1e-9).log10() - (10.0 * (rms + 1e-20).log10()) as f32,
        20.0 * peak.max(1e-9).log10(),
    ];
    v.iter().map(|x| (x * 10.0).round() / 10.0).collect()
}

#[cfg(test)]
mod range_tests {
    use super::*;

    /// A value outside its range is clamped without a word when a preset
    /// loads (0.15.0 shipped six presets with Side air 15 to 30 dB, read
    /// as +6 dB): every written value must be inside its range.
    #[test]
    fn every_preset_value_is_in_range() {
        for text in FACTORY {
            let mut in_params = false;
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_params = line == "[params]";
                    continue;
                }
                let Some((k, v)) = line.split_once('=') else {
                    continue;
                };
                if !in_params {
                    continue;
                }
                let (k, v) = (k.trim(), v.trim());
                let Ok(v) = v.parse::<f32>() else { continue };
                let p = PARAMS.iter().find(|p| p.key == k).unwrap_or_else(|| {
                    panic!("unknown key {k} in {}", text.lines().nth(1).unwrap_or(""))
                });
                assert!(
                    v >= p.min && v <= p.max,
                    "{k} = {v} is outside {}..{} in {}",
                    p.min,
                    p.max,
                    text.lines().nth(1).unwrap_or("")
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_parses_with_known_keys() {
        let mut names = std::collections::HashSet::new();
        for text in FACTORY {
            let (h, _) = niruaudio::preset::parse(&PARAMS, text);
            let p = niruaudio::preset::parse_preset(&PARAMS, text, true);
            assert!(text.starts_with("# "), "{} has a comment", p.name);
            assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
            assert!(h.get("category").is_some(), "{}", p.name);
            let mut in_params = false;
            for line in text.lines() {
                let line = line.trim();
                if line == "[params]" {
                    in_params = true;
                    continue;
                }
                if in_params && !line.is_empty() {
                    let key = line.split('=').next().unwrap().trim();
                    let i = crate::params::index(key)
                        .unwrap_or_else(|| panic!("{}: unknown key {key}", p.name));
                    let val = line.split('=').nth(1).unwrap().trim().trim_matches('"');
                    assert!(PARAMS[i].parse(val).is_some(), "{}: {key} = {val}", p.name);
                }
            }
        }
        assert!(FACTORY.len() >= 45);
    }

    #[test]
    fn categories_stay_together_and_each_style_has_three() {
        let ps = factory();
        let mut seen: Vec<String> = Vec::new();
        for p in &ps {
            if seen.last() != Some(&p.category) {
                assert!(!seen.contains(&p.category), "{} split", p.category);
                seen.push(p.category.clone());
            }
        }
        for c in &seen {
            let n = ps.iter().filter(|p| &p.category == c).count();
            if c != "Start" {
                assert!(n >= 3, "{c}: {n}");
            }
        }
    }

    /// Golden outputs: every factory preset's fingerprint is recorded in
    /// testdata/preset-goldens.txt. A preset whose sound changes fails
    /// here. New presets are added with NIRUMASTERLAB_BLESS_NEW=1, which
    /// only appends missing names and never rewrites a recorded line.
    #[test]
    fn presets_match_their_golden_outputs() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/preset-goldens.txt");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut known = std::collections::HashMap::new();
        for line in text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
        {
            let mut parts = line.split('\t');
            let name = parts.next().unwrap().to_string();
            let vals: Vec<f32> = parts.map(|v| v.parse().unwrap()).collect();
            known.insert(name, vals);
        }
        let bless = std::env::var_os("NIRUMASTERLAB_BLESS_NEW").is_some();
        let mut new_lines = String::new();
        for p in factory() {
            let fp = fingerprint(&p.values, 48000.0);
            match known.get(&p.name) {
                Some(g) => {
                    assert_eq!(g.len(), fp.len(), "{}", p.name);
                    for (a, b) in g.iter().zip(&fp) {
                        assert!(
                            (a - b).abs() <= 0.15,
                            "{} changed: {g:?} now {fp:?}",
                            p.name
                        );
                    }
                }
                None => {
                    assert!(
                        bless,
                        "{} has no golden output (NIRUMASTERLAB_BLESS_NEW=1 adds it)",
                        p.name
                    );
                    let vals: Vec<String> = fp.iter().map(|v| format!("{v:.1}")).collect();
                    new_lines.push_str(&format!(
                        "{}	{}
",
                        p.name,
                        vals.join("	")
                    ));
                }
            }
        }
        if !new_lines.is_empty() {
            let mut all = if text.is_empty() {
                "# NIRUMASTERLAB preset golden outputs: low, low mid, mid, presence, air, side (dB), crest, peak.
# Append only: never rewrite a line to make a changed preset pass.
".to_string()
            } else {
                text.clone()
            };
            all.push_str(&new_lines);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, all).unwrap();
        }
    }

    #[test]
    fn presets_are_audibly_distinct() {
        // Measured with the limiter driven as in use, which evens out
        // part of the tone, so 0.4 dB in one feature is clearly audible.
        let fps: Vec<(String, Vec<f32>)> = factory()
            .iter()
            .map(|p| (p.name.clone(), fingerprint(&p.values, 48000.0)))
            .collect();
        let mut alike = Vec::new();
        for i in 0..fps.len() {
            for j in i + 1..fps.len() {
                let d = fps[i]
                    .1
                    .iter()
                    .zip(&fps[j].1)
                    .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
                // Init is the neutral reference, not a voicing.
                if d < 0.4 && fps[i].0 != "Init" {
                    alike.push(format!("{} / {} ({d})", fps[i].0, fps[j].0));
                }
            }
        }
        assert!(alike.is_empty(), "sound alike: {alike:#?}");
    }
}
