//! Compare NIRUBASS with the CC0 DI recordings (development only):
//!   cargo run --release -p nirubass --example compare -- SAMPLES_DIR
//! For each reference note: the same note on the matching voice, string
//! and fret, both measured the same way (the fundamental, the
//! inharmonicity B, the decays of the whole note, the fundamental and
//! the 8th partial, the spectral centroid and the distance between the
//! spectral envelopes in third octaves, 40 Hz to 5 kHz).
use nirubass::analysis::*;
use nirubass::engine::{Settings, Strings};
use nirubass::params::*;
use nirubass::perform::*;

struct Ref {
    voice: usize,
    tuning: Tuning,
    strings: usize,
    string: u8,
    fret: u8,
    velocity: f32,
    pickup: f32,
    file: &'static str,
    label: &'static str,
}

const REFS: &[Ref] = &[
    Ref {
        voice: 0,
        tuning: Tuning::E,
        strings: 4,
        string: 0,
        fret: 0,
        velocity: 0.75,
        pickup: 0.5,
        file: "yamaha-rbx/FingerBassYR SFZ+WAV-20190930/samples/finger/E.wav",
        label: "RBX finger E1",
    },
    Ref {
        voice: 0,
        tuning: Tuning::E,
        strings: 4,
        string: 1,
        fret: 0,
        velocity: 0.75,
        pickup: 0.5,
        file: "yamaha-rbx/FingerBassYR SFZ+WAV-20190930/samples/finger/A.wav",
        label: "RBX finger A1",
    },
    Ref {
        voice: 0,
        tuning: Tuning::B,
        strings: 5,
        string: 0,
        fret: 0,
        velocity: 0.6,
        pickup: 0.5,
        file: "karoryfer.black-and-blue-basses/Samples/darkblack/reg/darkblack_b1_mf_rr1.wav",
        label: "Darkblack finger B0",
    },
    Ref {
        voice: 0,
        tuning: Tuning::B,
        strings: 5,
        string: 1,
        fret: 0,
        velocity: 0.6,
        pickup: 0.5,
        file: "karoryfer.black-and-blue-basses/Samples/darkblack/reg/darkblack_e2_mf_rr1.wav",
        label: "Darkblack finger E1",
    },
    Ref {
        voice: 0,
        tuning: Tuning::B,
        strings: 5,
        string: 2,
        fret: 0,
        velocity: 0.6,
        pickup: 0.5,
        file: "karoryfer.black-and-blue-basses/Samples/darkblack/reg/darkblack_a2_mf_rr1.wav",
        label: "Darkblack finger A1",
    },
    Ref {
        voice: 0,
        tuning: Tuning::B,
        strings: 5,
        string: 3,
        fret: 0,
        velocity: 0.6,
        pickup: 0.5,
        file: "karoryfer.black-and-blue-basses/Samples/darkblack/reg/darkblack_d3_mf_rr1.wav",
        label: "Darkblack finger D2",
    },
    Ref {
        voice: 1,
        tuning: Tuning::E,
        strings: 4,
        string: 0,
        fret: 0,
        velocity: 0.75,
        pickup: 0.5,
        file: "yamaha-rbx/PickedBassYR SFZ+WAV-20190930/samples/pick/E.wav",
        label: "RBX pick E1",
    },
    Ref {
        voice: 1,
        tuning: Tuning::E,
        strings: 4,
        string: 1,
        fret: 0,
        velocity: 0.75,
        pickup: 0.5,
        file: "yamaha-rbx/PickedBassYR SFZ+WAV-20190930/samples/pick/A.wav",
        label: "RBX pick A1",
    },
    Ref {
        voice: 3,
        tuning: Tuning::B,
        strings: 5,
        string: 0,
        fret: 0,
        velocity: 0.8,
        pickup: 1.0,
        file: "karoryfer.black-and-blue-basses/Samples/babyblue/reg/babyblue_b1_f_rr1.wav",
        label: "Babyblue pick B0 (bridge)",
    },
    Ref {
        voice: 3,
        tuning: Tuning::B,
        strings: 5,
        string: 1,
        fret: 0,
        velocity: 0.8,
        pickup: 1.0,
        file: "karoryfer.black-and-blue-basses/Samples/babyblue/reg/babyblue_e2_f_rr1.wav",
        label: "Babyblue pick E1 (bridge)",
    },
    Ref {
        voice: 3,
        tuning: Tuning::B,
        strings: 5,
        string: 2,
        fret: 0,
        velocity: 0.8,
        pickup: 1.0,
        file: "karoryfer.black-and-blue-basses/Samples/babyblue/reg/babyblue_a2_f_rr1.wav",
        label: "Babyblue pick A1 (bridge)",
    },
    Ref {
        voice: 4,
        tuning: Tuning::E,
        strings: 4,
        string: 0,
        fret: 0,
        velocity: 0.8,
        pickup: 0.5,
        file: "karoryfer.growlybass/sustain/e2_f_rr1.wav",
        label: "Growlybass Jazz E1",
    },
    Ref {
        voice: 4,
        tuning: Tuning::E,
        strings: 4,
        string: 1,
        fret: 0,
        velocity: 0.8,
        pickup: 0.5,
        file: "karoryfer.growlybass/sustain/a2_f_rr1.wav",
        label: "Growlybass Jazz A1",
    },
    Ref {
        voice: 4,
        tuning: Tuning::E,
        strings: 4,
        string: 1,
        fret: 3,
        velocity: 0.8,
        pickup: 0.5,
        file: "karoryfer.growlybass/sustain/c3_f_rr1.wav",
        label: "Growlybass Jazz C2",
    },
    Ref {
        voice: 5,
        tuning: Tuning::B,
        strings: 5,
        string: 0,
        fret: 1,
        velocity: 0.75,
        pickup: 0.5,
        file: "karoryfer.swagbass/notes/c2_f_rr1.wav",
        label: "Swagbass flats C1",
    },
    Ref {
        voice: 5,
        tuning: Tuning::E,
        strings: 4,
        string: 0,
        fret: 3,
        velocity: 0.75,
        pickup: 0.5,
        file: "karoryfer.swagbass/notes/g2_f_rr1.wav",
        label: "Swagbass flats G1",
    },
    Ref {
        voice: 5,
        tuning: Tuning::E,
        strings: 4,
        string: 2,
        fret: 0,
        velocity: 0.75,
        pickup: 0.5,
        file: "karoryfer.swagbass/notes/d3_f_rr1.wav",
        label: "Swagbass flats D2",
    },
];

struct M {
    f0: f64,
    b: f64,
    np: usize,
    decay: f32,
    fund: f32,
    p8: f32,
    centroid: f32,
    bands: Vec<f32>,
}

fn measure(x: &[f32], sr: f32, f_nom: f64) -> M {
    let on = onset(x);
    let x = &x[on..];
    let start = (sr * 0.08) as usize;
    let len = ((x.len() - start).min((sr * 1.5) as usize)).max(1024);
    let p = partials(x, sr, f_nom, 40, start, len);
    let p8 = p
        .found
        .iter()
        .find(|q| q.0 >= 8)
        .map(|q| q.1)
        .unwrap_or(p.f0 * 8.0);
    // Decays over the first 2.5 s (the recordings' length).
    let lim = &x[..x.len().min((sr * 2.5) as usize)];
    // The first partial when it is there (the fitted f0 is the ideal
    // string's, below it).
    let f1 = p
        .found
        .first()
        .filter(|q| q.0 == 1)
        .map(|q| q.1)
        .unwrap_or(p.f0);
    M {
        f0: f1,
        b: p.b,
        np: p.found.len(),
        decay: decay_db_s(lim, sr),
        fund: partial_decay_db_s(lim, sr, p.f0),
        p8: partial_decay_db_s(lim, sr, p8),
        centroid: centroid(x, sr, 0, (sr * 0.3) as usize),
        bands: bands_db(x, sr, 0, (sr * 0.4) as usize),
    }
}

fn render(r: &Ref, sr: f32) -> Vec<f32> {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    v[VOICE] = r.voice as f32;
    v[TUNING] = r.tuning.index() as f32;
    v[STRINGS] = if r.strings == 5 { 1.0 } else { 0.0 };
    v[PICKUP] = r.pickup * 100.0;
    let s = Settings::from_values(&v);
    let mut st = Strings::new(sr);
    st.set(s);
    st.reset();
    st.apply(StringEvent::Pluck {
        string: r.string,
        semitone: r.fret,
        velocity: r.velocity,
        position: s.pluck_position(),
        style: s.spec().style,
        palm_mute: 0.0,
    });
    let mut out = vec![0.0; (sr * 3.0) as usize];
    st.render(&mut out);
    out
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("SAMPLES_DIR"));
    println!(
        "| reference | voice | f1 ref/model | B ref/model | decay dB/s ref/model | fundamental dB/s | 8th partial dB/s | centroid Hz | envelope distance dB |"
    );
    println!("|---|---|---|---|---|---|---|---|---|");
    let (mut sum_env, mut n_env) = (0.0, 0);
    for r in REFS {
        let d = std::fs::read(dir.join(r.file)).unwrap();
        let w = niruaudio::wav::parse(&d).unwrap();
        let sr_ref = w.sample_rate as f32;
        let l = Layout::new(r.tuning, r.strings);
        let key = l.open_key(r.string as usize) + r.fret;
        let f_nom = 440.0 * 2f64.powf((key as f64 - 69.0) / 12.0);
        let a = measure(&w.channels[0], sr_ref, f_nom);
        let sr = 48000.0;
        let b = measure(&render(r, sr), sr, f_nom);
        let env = envelope_distance(&a.bands, &b.bands, 40.0, 5000.0);
        sum_env += env;
        n_env += 1;
        println!(
            "| {} | {} | {:.2} / {:.2} | {:.2e} / {:.2e} ({}/{}) | {:.1} / {:.1} | {:.1} / {:.1} | {:.1} / {:.1} | {:.0} / {:.0} | {:.1} |",
            r.label,
            nirubass::voices::NAMES[r.voice],
            a.f0, b.f0, a.b, b.b, a.np, b.np, a.decay, b.decay, a.fund, b.fund, a.p8, b.p8,
            a.centroid, b.centroid, env
        );
        if std::env::var_os("NIRUBASS_BANDS").is_some() {
            let f = |v: &[f32]| {
                v.iter()
                    .map(|x| format!("{x:.0}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            println!("   ref   {}\n   model {}", f(&a.bands), f(&b.bands));
        }
    }
    println!("\nmean envelope distance: {:.2} dB", sum_env / n_env as f32);
}
