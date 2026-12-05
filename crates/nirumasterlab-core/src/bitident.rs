//! Bit identity: what the chain makes from every factory preset, the
//! profiles, an offline render (linear phase and the level solver), the
//! listening preview and the dither, hashed bit for bit and recorded in
//! `testdata/bit-identity.txt` (made with 0.14.2's code before 0.15's
//! detail layer was added). New parameters at their neutral defaults
//! must leave every one of these exactly as it was: not within a
//! tolerance, the same bits.
//!
//! `NIRUMASTERLAB_BLESS_BITS=1` writes only lines that are missing; a
//! recorded line is never rewritten.
use crate::chain::{Chain, PreviewSettings, Profile, Settings, TrackTone};
use crate::params::*;
use crate::presets::{factory, test_mix};

fn fnv(h: &mut u64, x: &[f32]) {
    for v in x {
        for b in v.to_bits().to_le_bytes() {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

const SEED: u64 = 0xcbf2_9ce4_8422_2325;

fn chain_hash(values: &[f32], profile: Profile, tone: &TrackTone, secs: f32) -> u64 {
    let sr = 48000.0;
    let (mut l, mut r) = test_mix(sr, secs);
    let drive = values[LOUDNESS] + 20.0;
    let s = Settings::new(values, profile, tone, 0.0, drive);
    let mut c = Chain::new(sr);
    c.prepare(&s);
    c.process(&s, &mut l, &mut r);
    let mut h = SEED;
    fnv(&mut h, &l);
    fnv(&mut h, &r);
    h
}

/// Every case: a name and its hash.
pub fn cases() -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let ps = factory();
    for p in &ps {
        out.push((
            format!("chain {}", p.name),
            chain_hash(&p.values, Profile::Master, &TrackTone::default(), 3.0),
        ));
    }
    // Profiles, a track tone with a match, everything on.
    let pick = |n: &str| ps.iter().find(|p| p.name == n).map(|p| p.values.clone());
    if let Some(v) = pick("Doom Weight") {
        out.push((
            "vinyl Doom Weight".into(),
            chain_hash(&v, Profile::Vinyl, &TrackTone::default(), 3.0),
        ));
        out.push((
            "tape Doom Weight".into(),
            chain_hash(&v, Profile::Tape, &TrackTone::default(), 3.0),
        ));
        let tone = TrackTone {
            trim_db: -1.5,
            tilt_db: 0.7,
            low_db: -1.0,
            air_db: 1.2,
            match_db: [0.5, -0.3, 0.2, 0.0, -0.4, 0.6, 0.1, -0.2, 0.8],
        };
        out.push((
            "track tone Doom Weight".into(),
            chain_hash(&v, Profile::Master, &tone, 3.0),
        ));
    }
    let mut all = defaults();
    for m in MACROS {
        all[m] = if PARAMS[m].min < 0.0 { 60.0 } else { 70.0 };
    }
    all[CLIP] = 40.0;
    all[DEESS] = 50.0;
    all[MB_AMOUNT] = 60.0;
    all[MONO_BELOW] = 120.0;
    all[SIDE_AIR] = 2.0;
    all[TAPE_HISS] = -70.0;
    all[LOWCUT] = 30.0;
    all[MID_GAIN] = 2.0;
    out.push((
        "chain everything on".into(),
        chain_hash(&all, Profile::Master, &TrackTone::default(), 3.0),
    ));
    out.push((
        "chain defaults".into(),
        chain_hash(&defaults(), Profile::Master, &TrackTone::default(), 3.0),
    ));
    // Offline renders: the level solver, linear phase, the album level.
    for name in ["Doom Weight", "Transparent Master"] {
        if let Some(mut v) = pick(name) {
            let (l, r) = test_mix(44100.0, 6.0);
            for phase in [0.0, 1.0] {
                v[EQ_PHASE] = phase;
                let jobs = [crate::offline::Job {
                    values: &v,
                    profile: Profile::Master,
                    level: crate::offline::Level::Auto { target: -11.0 },
                }];
                let res = crate::offline::render_jobs(&jobs, &TrackTone::default(), &l, &r, 44100);
                let mut h = SEED;
                for (a, b, _) in &res {
                    fnv(&mut h, a);
                    fnv(&mut h, b);
                }
                out.push((format!("render {name} phase {phase}"), h));
            }
        }
    }
    // The preview stage: CD dither (both kinds), tape, codec band.
    for (mode, shaped) in [
        (PREVIEW_CD, false),
        (PREVIEW_CD, true),
        (PREVIEW_TAPE, false),
        (PREVIEW_CODEC, false),
        (PREVIEW_STREAM, false),
    ] {
        let sr = 48000.0;
        let (mut l, mut r) = test_mix(sr, 2.0);
        let mut c = Chain::new(sr);
        let p = PreviewSettings {
            mode,
            stream_gain_db: -3.0,
            shaped,
            ..Default::default()
        };
        for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            c.process_preview(&p, a, b);
        }
        let mut h = SEED;
        fnv(&mut h, &l);
        fnv(&mut h, &r);
        out.push((format!("preview {mode} {shaped}"), h));
    }
    // Dither.
    for (k, kind) in [
        crate::dither::DitherKind::Off,
        crate::dither::DitherKind::Tpdf,
        crate::dither::DitherKind::Shaped,
    ]
    .into_iter()
    .enumerate()
    {
        for bits in [16, 24] {
            let (mut l, mut r) = test_mix(44100.0, 1.0);
            crate::dither::quantize_block(&mut l, &mut r, bits, kind, 77);
            let mut h = SEED;
            fnv(&mut h, &l);
            fnv(&mut h, &r);
            out.push((format!("dither {k} {bits}"), h));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_defaults_are_bit_identical_to_0_14() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/bit-identity.txt");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let known: std::collections::HashMap<String, String> = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .filter_map(|l| l.split_once('\t'))
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let bless = std::env::var_os("NIRUMASTERLAB_BLESS_BITS").is_some();
        let mut add = String::new();
        let mut bad = Vec::new();
        for (name, h) in cases() {
            let hex = format!("{h:016x}");
            match known.get(&name) {
                Some(k) if *k == hex => {}
                Some(k) => bad.push(format!("{name}: {k} now {hex}")),
                None if bless => add.push_str(&format!("{name}\t{hex}\n")),
                None => bad.push(format!("{name}: not recorded")),
            }
        }
        assert!(bad.is_empty(), "not bit identical: {bad:#?}");
        if !add.is_empty() {
            let mut all = if text.is_empty() {
                "# Bit identity hashes (FNV-1a of the f32 bits). Append only.\n".to_string()
            } else {
                text
            };
            all.push_str(&add);
            std::fs::write(&path, all).unwrap();
        }
    }
}
