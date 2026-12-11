//! Formants of sung vowels, string bodies and the seating of each section.
//!
//! The vowel formants are the classic sung-vowel measurements for bass,
//! tenor, alto and soprano (five formants each: frequency, level,
//! bandwidth), as published with Csound's FOF examples. The order here is
//! OO, OH, AH, EH, EE, so the Vowel control morphs from closed and dark to
//! open and bright. The bodies are simplified mode sets of the violin
//! family (air mode, the main wood modes and the bridge hill).
use super::dsp::Band;

/// One vowel: five formants (Hz, dB, bandwidth Hz).
pub type Vowel = [(f32, f32, f32); 5];

pub const BASS: [Vowel; 5] = [
    // OO
    [
        (350.0, 0.0, 40.0),
        (600.0, -20.0, 80.0),
        (2400.0, -32.0, 100.0),
        (2675.0, -28.0, 120.0),
        (2950.0, -36.0, 120.0),
    ],
    // OH
    [
        (400.0, 0.0, 40.0),
        (750.0, -11.0, 80.0),
        (2400.0, -21.0, 100.0),
        (2600.0, -20.0, 120.0),
        (2900.0, -40.0, 120.0),
    ],
    // AH
    [
        (600.0, 0.0, 60.0),
        (1040.0, -7.0, 70.0),
        (2250.0, -9.0, 110.0),
        (2450.0, -9.0, 120.0),
        (2750.0, -20.0, 130.0),
    ],
    // EH
    [
        (400.0, 0.0, 40.0),
        (1620.0, -12.0, 80.0),
        (2400.0, -9.0, 100.0),
        (2800.0, -12.0, 120.0),
        (3100.0, -18.0, 120.0),
    ],
    // EE
    [
        (250.0, 0.0, 60.0),
        (1750.0, -18.0, 90.0),
        (2600.0, -16.0, 100.0),
        (3050.0, -22.0, 120.0),
        (3340.0, -28.0, 120.0),
    ],
];

pub const TENOR: [Vowel; 5] = [
    [
        (350.0, 0.0, 40.0),
        (600.0, -20.0, 60.0),
        (2700.0, -17.0, 100.0),
        (2900.0, -14.0, 120.0),
        (3300.0, -26.0, 120.0),
    ],
    [
        (400.0, 0.0, 40.0),
        (800.0, -10.0, 80.0),
        (2600.0, -12.0, 100.0),
        (2800.0, -12.0, 120.0),
        (3000.0, -26.0, 120.0),
    ],
    [
        (650.0, 0.0, 80.0),
        (1080.0, -6.0, 90.0),
        (2650.0, -7.0, 120.0),
        (2900.0, -8.0, 130.0),
        (3250.0, -22.0, 140.0),
    ],
    [
        (400.0, 0.0, 70.0),
        (1700.0, -14.0, 80.0),
        (2600.0, -12.0, 100.0),
        (3200.0, -14.0, 120.0),
        (3580.0, -20.0, 120.0),
    ],
    [
        (290.0, 0.0, 40.0),
        (1870.0, -15.0, 90.0),
        (2800.0, -18.0, 100.0),
        (3250.0, -20.0, 120.0),
        (3540.0, -30.0, 120.0),
    ],
];

pub const ALTO: [Vowel; 5] = [
    [
        (325.0, 0.0, 50.0),
        (700.0, -12.0, 60.0),
        (2530.0, -30.0, 170.0),
        (3500.0, -40.0, 180.0),
        (4950.0, -64.0, 200.0),
    ],
    [
        (450.0, 0.0, 70.0),
        (800.0, -9.0, 80.0),
        (2830.0, -16.0, 100.0),
        (3500.0, -28.0, 130.0),
        (4950.0, -55.0, 135.0),
    ],
    [
        (800.0, 0.0, 80.0),
        (1150.0, -4.0, 90.0),
        (2800.0, -20.0, 120.0),
        (3500.0, -36.0, 130.0),
        (4950.0, -60.0, 140.0),
    ],
    [
        (400.0, 0.0, 60.0),
        (1600.0, -24.0, 80.0),
        (2700.0, -30.0, 120.0),
        (3300.0, -35.0, 150.0),
        (4950.0, -60.0, 200.0),
    ],
    [
        (350.0, 0.0, 50.0),
        (1700.0, -20.0, 100.0),
        (2700.0, -30.0, 120.0),
        (3700.0, -36.0, 150.0),
        (4950.0, -60.0, 200.0),
    ],
];

pub const SOPRANO: [Vowel; 5] = [
    [
        (325.0, 0.0, 50.0),
        (700.0, -16.0, 60.0),
        (2700.0, -35.0, 170.0),
        (3800.0, -40.0, 180.0),
        (4950.0, -60.0, 200.0),
    ],
    [
        (450.0, 0.0, 70.0),
        (800.0, -11.0, 80.0),
        (2830.0, -22.0, 100.0),
        (3800.0, -22.0, 130.0),
        (4950.0, -50.0, 135.0),
    ],
    [
        (800.0, 0.0, 80.0),
        (1150.0, -6.0, 90.0),
        (2900.0, -32.0, 120.0),
        (3900.0, -20.0, 130.0),
        (4950.0, -50.0, 140.0),
    ],
    [
        (350.0, 0.0, 60.0),
        (2000.0, -20.0, 100.0),
        (2800.0, -15.0, 120.0),
        (3600.0, -40.0, 150.0),
        (4950.0, -56.0, 200.0),
    ],
    [
        (270.0, 0.0, 60.0),
        (2140.0, -12.0, 90.0),
        (2950.0, -26.0, 100.0),
        (3900.0, -26.0, 120.0),
        (4950.0, -44.0, 120.0),
    ],
];

pub const VOICES: [&[Vowel; 5]; 4] = [&BASS, &TENOR, &ALTO, &SOPRANO];
pub const VOWEL_NAMES: [&str; 5] = ["OO", "OH", "AH", "EH", "EE"];

/// The five formants at a vowel position `x` (0..4, between the vowels)
/// for voice table `t`, scaled by `scale` (a longer or shorter tract) and
/// with the bandwidths times `bw`.
pub fn vowel_bands(t: usize, x: f32, scale: f32, bw: f32) -> [Band; 5] {
    let v = VOICES[t.min(3)];
    let x = x.clamp(0.0, 4.0);
    let i = (x as usize).min(3);
    let f = x - i as f32;
    let mut out = [Band::default(); 5];
    for (b, o) in out.iter_mut().enumerate() {
        let (f0, d0, w0) = v[i][b];
        let (f1, d1, w1) = v[i + 1][b];
        let db = d0 + (d1 - d0) * f;
        *o = Band {
            f: (f0 + (f1 - f0) * f) * scale,
            bw: (w0 + (w1 - w0) * f) * bw,
            g: 10f32.powf(db / 20.0),
        };
    }
    out
}

/// How a section's four banks sit: the voice or body table of each bank,
/// the key (MIDI) it sings or plays best, its seat (pan -1..1) and its
/// tract or body scale.
#[derive(Clone, Copy, Debug)]
pub struct Seating {
    pub table: [usize; 4],
    pub centre: [f32; 4],
    pub pan: [f32; 4],
    pub scale: [f32; 4],
}

/// Choir seating for each choir type (Male, Female, Mixed, Monks, Ghost).
pub const CHOIR_SEATS: [Seating; 5] = [
    Seating {
        table: [0, 1, 0, 1],
        centre: [43.0, 55.0, 46.0, 58.0],
        pan: [0.7, -0.25, -0.7, 0.25],
        scale: [0.98, 1.0, 1.03, 0.97],
    },
    Seating {
        table: [2, 3, 2, 3],
        centre: [57.0, 67.0, 60.0, 70.0],
        pan: [0.7, -0.25, -0.7, 0.25],
        scale: [1.0, 0.98, 1.03, 1.01],
    },
    Seating {
        table: [0, 1, 2, 3],
        centre: [43.0, 53.0, 60.0, 69.0],
        pan: [0.75, 0.25, -0.25, -0.75],
        scale: [1.0, 1.0, 1.0, 1.0],
    },
    // Monks: basses and baritones, close together, a little darker.
    Seating {
        table: [0, 0, 1, 0],
        centre: [40.0, 46.0, 52.0, 43.0],
        pan: [0.45, -0.15, 0.15, -0.45],
        scale: [0.95, 0.98, 0.97, 0.93],
    },
    // Ghosts: high voices, far apart.
    Seating {
        table: [3, 2, 3, 2],
        centre: [64.0, 57.0, 72.0, 62.0],
        pan: [-0.85, 0.85, 0.35, -0.35],
        scale: [1.04, 1.0, 1.08, 0.96],
    },
];

/// The bodies: violin, viola, cello, double bass (Hz, bandwidth Hz, gain).
pub const BODIES: [[(f32, f32, f32); 6]; 4] = [
    [
        (275.0, 35.0, 0.8),
        (460.0, 45.0, 0.8),
        (550.0, 60.0, 1.0),
        (1150.0, 260.0, 0.45),
        (2700.0, 900.0, 0.9),
        (4600.0, 1600.0, 0.3),
    ],
    [
        (225.0, 30.0, 0.8),
        (380.0, 40.0, 0.85),
        (470.0, 55.0, 1.0),
        (980.0, 240.0, 0.5),
        (2300.0, 800.0, 0.75),
        (4000.0, 1500.0, 0.25),
    ],
    [
        (100.0, 14.0, 0.8),
        (190.0, 24.0, 0.9),
        (230.0, 30.0, 1.0),
        (430.0, 90.0, 0.6),
        (1500.0, 600.0, 0.55),
        (3000.0, 1400.0, 0.2),
    ],
    [
        (62.0, 10.0, 0.8),
        (105.0, 18.0, 1.0),
        (145.0, 25.0, 0.8),
        (300.0, 80.0, 0.55),
        (900.0, 400.0, 0.4),
        (2000.0, 1000.0, 0.15),
    ],
];

/// Strings seating: first violins left, seconds, violas, cellos and
/// basses to the right.
pub const STRING_SEATS: Seating = Seating {
    table: [0, 1, 2, 3],
    centre: [74.0, 62.0, 50.0, 38.0],
    pan: [-0.7, -0.2, 0.35, 0.75],
    scale: [1.0, 1.0, 1.0, 1.0],
};

/// Detune pattern for Cluster (semitones at full Cluster): the voices
/// fan out to quarter tones and semitones around the note.
pub const CLUSTER_SEMIS: [f32; 8] = [0.0, 1.0, -1.0, 0.5, -0.5, 2.0, -1.5, 1.5];

/// The voice positions within -1..1, spread evenly then shuffled, for
/// the static detune of an ensemble (so voice 0 is not always lowest).
pub const SPREAD_POS: [f32; 8] = [0.05, -0.62, 0.81, -0.28, 0.43, -0.93, 0.22, -0.47];
