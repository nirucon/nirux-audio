//! The impossible objects: each is sixteen resonant modes (a ratio to the
//! played note, a level and a length) and how the object behaves: how fast
//! its highs die, how bright a touch is, how its modes drift, rattle or
//! crack, and fixed resonances in Hz (a throat's formants). Two objects
//! morph mode by mode (ratios in the log domain), so a part can sit
//! between a flooded cistern and a bell of ice.

/// Modes per object.
pub const M: usize = 16;

pub const OBJECT_NAMES: [&str; 8] = [
    "Salt Cistern",
    "Corroded Firmament",
    "Lamplost Shaft",
    "Iron Sternum",
    "Icebound Knell",
    "Harp Over the Well",
    "Marrow Flute",
    "Basalt Larynx",
];

/// Short names for the screen.
pub const OBJECT_SHORT: [&str; 8] = [
    "CISTERN",
    "FIRMAMENT",
    "SHAFT",
    "STERNUM",
    "KNELL",
    "WELL HARP",
    "MARROW",
    "LARYNX",
];

/// One line each, for the screen and the notes.
pub const OBJECT_LINES: [&str; 8] = [
    "A flooded cistern: slow water in every mode",
    "A rusted plate the size of a church",
    "A mine shaft: odd, hollow, the galleries below",
    "A ribcage of iron bars, four ribs",
    "A bell cast in ice, cracking as it rings",
    "Strings stretched over a deep well",
    "Two bone flutes, breath and an undertone",
    "A throat of stone that hums a dark vowel",
];

#[derive(Clone, Copy, Debug)]
pub struct Object {
    /// (ratio to the note, level, length factor) per mode.
    pub modes: [(f32, f32, f32); M],
    /// How much faster the highs die (decay ~ (200 Hz / f)^tilt).
    pub tilt: f32,
    /// How bright a touch reaches the modes (0..1).
    pub bright: f32,
    /// Slow drift of each mode, in cents, and its rate in Hz.
    pub wobble: f32,
    pub wobble_hz: f32,
    /// Loose rust buzzing on loud peaks (0..1).
    pub rattle: f32,
    /// Ice cracking: rare tiny hits while it rings (0..1).
    pub crackle: f32,
    /// Stereo spread of the modes (0..1).
    pub spread: f32,
    /// The object's own length scale (a flute rings short, a plate long).
    pub length: f32,
    /// Fixed resonances in Hz over the modes: (Hz, width in octaves,
    /// level); a level of 0 is no formant.
    pub formants: [(f32, f32, f32); 3],
}

const NOF: [(f32, f32, f32); 3] = [(1000.0, 1.0, 0.0), (1000.0, 1.0, 0.0), (1000.0, 1.0, 0.0)];

pub static OBJECTS: [Object; 8] = [
    // Salt Cistern: harmonic doublets that beat like water, dark walls.
    Object {
        modes: [
            (1.0, 1.0, 1.0),
            (1.0045, 0.8, 0.92),
            (1.997, 0.55, 0.8),
            (2.006, 0.45, 0.75),
            (2.985, 0.36, 0.62),
            (3.51, 0.24, 0.5),
            (3.99, 0.27, 0.5),
            (4.62, 0.18, 0.42),
            (5.02, 0.16, 0.4),
            (5.97, 0.12, 0.34),
            (6.71, 0.1, 0.3),
            (7.94, 0.08, 0.26),
            (8.9, 0.06, 0.22),
            (10.1, 0.05, 0.2),
            (11.8, 0.04, 0.17),
            (13.3, 0.03, 0.15),
        ],
        tilt: 0.7,
        bright: 0.35,
        wobble: 9.0,
        wobble_hz: 0.07,
        rattle: 0.0,
        crackle: 0.0,
        spread: 0.7,
        length: 1.2,
        formants: NOF,
    },
    // Corroded Firmament: plate modes (m*m + n*n) / 2, bent by corrosion.
    Object {
        modes: [
            (1.0, 1.0, 1.0),
            (2.47, 0.85, 0.95),
            (4.05, 0.8, 0.9),
            (4.96, 0.7, 0.85),
            (6.58, 0.65, 0.8),
            (8.43, 0.55, 0.7),
            (9.07, 0.5, 0.68),
            (10.11, 0.45, 0.62),
            (12.38, 0.4, 0.55),
            (13.12, 0.36, 0.5),
            (14.41, 0.3, 0.46),
            (16.2, 0.27, 0.42),
            (16.87, 0.24, 0.4),
            (18.66, 0.2, 0.36),
            (19.8, 0.18, 0.33),
            (20.7, 0.15, 0.3),
        ],
        tilt: 0.45,
        bright: 0.6,
        wobble: 2.0,
        wobble_hz: 0.04,
        rattle: 0.35,
        crackle: 0.0,
        spread: 1.0,
        length: 1.4,
        formants: NOF,
    },
    // Lamplost Shaft: a tube closed below (odd modes), galleries an
    // octave down and weak even echoes from the side tunnels.
    Object {
        modes: [
            (0.5, 0.35, 1.2),
            (1.0, 1.0, 1.0),
            (2.03, 0.18, 0.6),
            (3.02, 0.7, 0.85),
            (4.1, 0.12, 0.5),
            (5.06, 0.5, 0.7),
            (6.2, 0.09, 0.4),
            (7.1, 0.36, 0.58),
            (8.3, 0.07, 0.35),
            (9.15, 0.26, 0.48),
            (11.2, 0.19, 0.4),
            (13.3, 0.14, 0.33),
            (15.4, 0.1, 0.28),
            (17.5, 0.07, 0.24),
            (19.7, 0.05, 0.2),
            (21.9, 0.04, 0.18),
        ],
        tilt: 0.8,
        bright: 0.3,
        wobble: 3.0,
        wobble_hz: 0.03,
        rattle: 0.0,
        crackle: 0.0,
        spread: 0.5,
        length: 0.8,
        formants: NOF,
    },
    // Iron Sternum: four ribs (free bars 1, 2.756, 5.404, 8.933), each
    // shorter rib a step higher (1, 1.187, 1.414, 1.682).
    Object {
        modes: [
            (1.0, 1.0, 1.0),
            (1.187, 0.8, 0.95),
            (1.414, 0.7, 0.9),
            (1.682, 0.6, 0.85),
            (2.756, 0.6, 0.7),
            (3.271, 0.48, 0.68),
            (3.897, 0.42, 0.65),
            (4.636, 0.36, 0.62),
            (5.404, 0.35, 0.45),
            (6.414, 0.28, 0.43),
            (7.641, 0.25, 0.41),
            (9.09, 0.21, 0.39),
            (8.933, 0.2, 0.3),
            (10.6, 0.16, 0.29),
            (12.63, 0.14, 0.28),
            (15.03, 0.12, 0.27),
        ],
        tilt: 0.5,
        bright: 0.7,
        wobble: 1.0,
        wobble_hz: 0.05,
        rattle: 0.2,
        crackle: 0.0,
        spread: 1.0,
        length: 1.0,
        formants: NOF,
    },
    // Icebound Knell: bell partials (hum, prime, minor third, fifth,
    // nominal) split into beating doublets; brittle highs.
    Object {
        modes: [
            (0.5, 0.7, 1.4),
            (0.503, 0.5, 1.3),
            (1.0, 1.0, 1.0),
            (1.004, 0.7, 0.95),
            (1.19, 0.8, 0.8),
            (1.196, 0.5, 0.75),
            (1.5, 0.55, 0.7),
            (2.0, 0.75, 0.6),
            (2.009, 0.5, 0.55),
            (2.52, 0.35, 0.4),
            (2.67, 0.3, 0.38),
            (3.01, 0.25, 0.3),
            (4.02, 0.2, 0.24),
            (5.35, 0.14, 0.18),
            (6.04, 0.1, 0.15),
            (8.1, 0.07, 0.12),
        ],
        tilt: 0.9,
        bright: 0.75,
        wobble: 4.0,
        wobble_hz: 0.05,
        rattle: 0.0,
        crackle: 0.5,
        spread: 0.9,
        length: 1.1,
        formants: NOF,
    },
    // Harp Over the Well: stiff strings (k * (1 + 0.0008 k^2)) over the
    // well's two cavity tones and a sympathetic fifth.
    Object {
        modes: [
            (0.5, 0.4, 1.6),
            (0.708, 0.15, 1.4),
            (1.0008, 1.0, 1.0),
            (1.5, 0.12, 0.8),
            (2.0064, 0.57, 0.76),
            (3.0216, 0.42, 0.64),
            (4.0512, 0.33, 0.57),
            (5.1, 0.28, 0.52),
            (6.17, 0.24, 0.48),
            (7.27, 0.21, 0.45),
            (8.41, 0.19, 0.42),
            (9.58, 0.17, 0.4),
            (10.8, 0.15, 0.38),
            (12.06, 0.14, 0.36),
            (13.36, 0.13, 0.35),
            (14.7, 0.12, 0.34),
        ],
        tilt: 0.55,
        bright: 0.55,
        wobble: 1.5,
        wobble_hz: 0.06,
        rattle: 0.0,
        crackle: 0.0,
        spread: 0.8,
        length: 0.7,
        formants: NOF,
    },
    // Marrow Flute: two bone flutes a little apart, a hollow undertone.
    Object {
        modes: [
            (1.0, 1.0, 1.0),
            (1.006, 0.6, 1.0),
            (2.01, 0.45, 0.8),
            (2.02, 0.25, 0.8),
            (2.98, 0.3, 0.65),
            (3.0, 0.2, 0.65),
            (4.03, 0.15, 0.5),
            (5.0, 0.12, 0.45),
            (5.96, 0.08, 0.4),
            (7.02, 0.06, 0.35),
            (8.05, 0.04, 0.3),
            (9.1, 0.03, 0.25),
            (0.5, 0.15, 0.6),
            (1.5, 0.05, 0.5),
            (2.5, 0.04, 0.4),
            (3.5, 0.03, 0.35),
        ],
        tilt: 0.6,
        bright: 0.45,
        wobble: 6.0,
        wobble_hz: 0.3,
        rattle: 0.0,
        crackle: 0.0,
        spread: 0.6,
        length: 0.25,
        formants: NOF,
    },
    // Basalt Larynx: harmonics through the formants of a dark vowel.
    Object {
        modes: [
            (1.0, 1.0, 1.0),
            (2.002, 0.71, 0.95),
            (3.005, 0.58, 0.9),
            (4.01, 0.5, 0.85),
            (5.015, 0.45, 0.8),
            (6.02, 0.41, 0.75),
            (7.03, 0.38, 0.7),
            (8.04, 0.35, 0.66),
            (9.05, 0.33, 0.62),
            (10.06, 0.32, 0.58),
            (11.08, 0.3, 0.55),
            (12.1, 0.29, 0.52),
            (13.12, 0.28, 0.5),
            (14.14, 0.27, 0.48),
            (15.16, 0.26, 0.46),
            (16.18, 0.25, 0.44),
        ],
        tilt: 0.5,
        bright: 0.5,
        wobble: 2.5,
        wobble_hz: 0.15,
        rattle: 0.0,
        crackle: 0.0,
        spread: 0.6,
        length: 0.45,
        formants: [(280.0, 0.5, 1.0), (620.0, 0.4, 0.8), (2500.0, 0.35, 0.35)],
    },
];

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Two objects morphed mode by mode: ratios in the log domain.
pub fn morph(a: usize, b: usize, t: f32) -> Object {
    let (oa, ob) = (&OBJECTS[a.min(7)], &OBJECTS[b.min(7)]);
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return *oa;
    }
    if t >= 1.0 {
        return *ob;
    }
    let mut o = *oa;
    for k in 0..M {
        let (ra, ga, da) = oa.modes[k];
        let (rb, gb, db) = ob.modes[k];
        o.modes[k] = (
            (ra.ln() + (rb.ln() - ra.ln()) * t).exp(),
            lerp(ga, gb, t),
            lerp(da, db, t),
        );
    }
    o.tilt = lerp(oa.tilt, ob.tilt, t);
    o.bright = lerp(oa.bright, ob.bright, t);
    o.wobble = lerp(oa.wobble, ob.wobble, t);
    o.wobble_hz = lerp(oa.wobble_hz, ob.wobble_hz, t);
    o.rattle = lerp(oa.rattle, ob.rattle, t);
    o.crackle = lerp(oa.crackle, ob.crackle, t);
    o.spread = lerp(oa.spread, ob.spread, t);
    o.length = (oa.length.ln() + (ob.length.ln() - oa.length.ln()) * t).exp();
    for i in 0..3 {
        let (fa, wa, la) = oa.formants[i];
        let (fb, wb, lb) = ob.formants[i];
        // A formant fades in where only one object has it.
        let f = if la <= 0.0 {
            fb
        } else if lb <= 0.0 {
            fa
        } else {
            (fa.ln() + (fb.ln() - fa.ln()) * t).exp()
        };
        o.formants[i] = (f, lerp(wa, wb, t), lerp(la, lb, t));
    }
    o
}

/// How the formants weigh a mode at `hz` (1 without formants).
pub fn formant_gain(o: &Object, hz: f32) -> f32 {
    let total: f32 = o.formants.iter().map(|f| f.2).sum();
    if total <= 0.0 {
        return 1.0;
    }
    let mut g = 0.0;
    for &(f, w, l) in &o.formants {
        if l > 0.0 {
            let d = (hz.max(1.0) / f).log2() / w.max(0.05);
            g += l / (1.0 + d * d);
        }
    }
    // Without formants at all the object weighs 1; a half-present formant
    // set (a morph) mixes the two.
    let presence = total.min(1.0);
    (1.0 - presence) + presence * (0.08 + g)
}
