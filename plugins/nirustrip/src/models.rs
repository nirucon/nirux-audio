//! The console models: what each desk does to the preamp, the
//! transformers, the filters, the EQ, the compressor and the noise.
//!
//! All of it is original modelling of the behaviour of classic desk types
//! (described by era and character), not a copy of a product, and no
//! brand is named anywhere in the plugin.
use crate::params::*;

/// A non-linear stage (preamp with input transformer, or the output
/// transformer and amplifier). `y = shape(g * x) / g`, so a quiet signal
/// passes at unity and the harmonics grow with the level.
#[derive(Clone, Copy, Debug)]
pub struct Stage {
    /// Gain into the curve at Drive 100 % (dB); 0 % is a clean wire.
    pub drive_db: f32,
    /// Bias of the curve (even harmonics, the asymmetry), at Drive 100 %.
    pub bias: f32,
    /// 0 is the soft algebraic curve, 1 the rounder but faster tanh knee.
    pub hard: f32,
    /// The transformer's low band: corner (Hz) and extra drive (dB).
    pub lf_hz: f32,
    pub lf_db: f32,
    /// A small loop in the low band's transfer (the iron's memory).
    pub hyst: f32,
    /// Static bass bloom (low shelf dB at Drive 100 %) and its corner.
    pub bloom_db: f32,
    pub bloom_hz: f32,
    /// High-frequency softening (high shelf dB at Drive 100 %) and corner.
    pub soft_db: f32,
    pub soft_hz: f32,
}

/// The EQ's behaviour.
#[derive(Clone, Copy, Debug)]
pub struct Eq {
    /// Shelf slopes (RBJ Q): above 0.707 the classic dip before the boost.
    pub low_q: f32,
    pub high_q: f32,
    /// Proportional Q: the bells get narrower with gain (0 = constant Q).
    pub prop: f32,
    /// Inductor bells: cuts wider than boosts by this factor.
    pub cut_wide: f32,
    /// A scale on the mid bells' Q (the desk's own width at Q 1).
    pub q_scale: f32,
    /// Stepped frequencies of each band (Hz), as the switches had them.
    pub low_steps: &'static [f32],
    pub lm_steps: &'static [f32],
    pub hm_steps: &'static [f32],
    pub high_steps: &'static [f32],
    /// Stepped gains (dB, positive half; the sign follows the knob), or
    /// empty for a continuous gain.
    pub gain_steps: &'static [f32],
    /// The high band is a bell, not a shelf (some old desks).
    pub high_bell: bool,
    /// The high-pass: order (2 or 3) and the 2nd-order section's Q.
    pub hpf_order: u8,
    pub hpf_q: f32,
}

/// The desk's own compressor and its feel.
#[derive(Clone, Copy, Debug)]
pub struct Dyn {
    /// The compressor type used when Comp Type is Desk.
    pub kind: usize,
    /// The type used in Bus mode (the mix bus compressor of that desk).
    pub bus_kind: usize,
    /// Even harmonics added in proportion to the gain reduction.
    pub gr_color: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Model {
    pub name: &'static str,
    /// Era and type, one short line for the display.
    pub era: &'static str,
    /// The character, about 90 characters for two display lines.
    pub desc: &'static str,
    pub pre: Stage,
    pub out: Stage,
    /// The mix-bus amplifier that replaces `out` in Bus mode.
    pub bus: Stage,
    pub eq: Eq,
    pub dynamics: Dyn,
    /// Hiss level (dBFS RMS) at Noise 0 dB, its brightness (low-pass Hz),
    /// mains hum level relative to the hiss (dB) and frequency.
    pub hiss_db: f32,
    pub hiss_hz: f32,
    pub hum_db: f32,
    pub hum_hz: f32,
    /// A fixed band limit of the desk (low-pass Hz, 0 = none), scaled in
    /// by Drive like the other colours.
    pub band_hz: f32,
}

const ISO_LOW: &[f32] = &[
    30.0, 40.0, 50.0, 60.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
];
const ISO_MID: &[f32] = &[
    100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0,
    2000.0, 2500.0, 3150.0, 4000.0,
];
const ISO_HIGHMID: &[f32] = &[
    600.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0,
    10000.0, 12500.0, 16000.0,
];

pub static MODELS_TABLE: [Model; 8] = [
    // A British 1970s class-A transformer desk.
    Model {
        name: "ALBION",
        era: "BRITISH 1970S CLASS-A, TRANSFORMERS",
        desc:
            "Thick and warm, a silky top, inductor bells and resonant shelves. Diode-bridge glue.",
        pre: Stage {
            drive_db: 12.0,
            bias: 0.22,
            hard: 0.35,
            lf_hz: 120.0,
            lf_db: 6.0,
            hyst: 0.10,
            bloom_db: 0.8,
            bloom_hz: 70.0,
            soft_db: -1.2,
            soft_hz: 14000.0,
        },
        out: Stage {
            drive_db: 4.0,
            bias: 0.15,
            hard: 0.3,
            lf_hz: 90.0,
            lf_db: 3.0,
            hyst: 0.0,
            bloom_db: 0.4,
            bloom_hz: 50.0,
            soft_db: -0.6,
            soft_hz: 16000.0,
        },
        bus: Stage {
            drive_db: 7.0,
            bias: 0.20,
            hard: 0.25,
            lf_hz: 100.0,
            lf_db: 4.0,
            hyst: 0.10,
            bloom_db: 0.6,
            bloom_hz: 55.0,
            soft_db: -0.8,
            soft_hz: 15000.0,
        },
        eq: Eq {
            low_q: 1.0,
            high_q: 0.9,
            prop: 0.0,
            cut_wide: 1.35,
            q_scale: 0.8,
            low_steps: &[35.0, 60.0, 110.0, 220.0],
            lm_steps: &[220.0, 360.0, 700.0, 1600.0, 3200.0],
            hm_steps: &[1600.0, 3200.0, 4800.0, 7200.0],
            high_steps: &[10000.0, 12000.0, 16000.0],
            gain_steps: &[],
            high_bell: false,
            hpf_order: 3,
            hpf_q: 0.8,
        },
        dynamics: Dyn {
            kind: CT_DIODE,
            bus_kind: CT_DIODE,
            gr_color: 0.5,
        },
        hiss_db: -88.0,
        hiss_hz: 12000.0,
        hum_db: -14.0,
        hum_hz: 50.0,
        band_hz: 0.0,
    },
    // A British 1980s VCA desk.
    Model {
        name: "REGENT",
        era: "BRITISH 1980S VCA CONSOLE",
        desc: "Clean and punchy, sharp bells that narrow as they boost, a fast bus compressor.",
        pre: Stage {
            drive_db: 10.0,
            bias: 0.05,
            hard: 0.85,
            lf_hz: 60.0,
            lf_db: 1.5,
            hyst: 0.02,
            bloom_db: 0.2,
            bloom_hz: 50.0,
            soft_db: -0.3,
            soft_hz: 18000.0,
        },
        out: Stage {
            drive_db: 3.0,
            bias: 0.04,
            hard: 0.9,
            lf_hz: 50.0,
            lf_db: 0.5,
            hyst: 0.0,
            bloom_db: 0.0,
            bloom_hz: 50.0,
            soft_db: 0.0,
            soft_hz: 18000.0,
        },
        bus: Stage {
            drive_db: 5.0,
            bias: 0.06,
            hard: 0.85,
            lf_hz: 50.0,
            lf_db: 1.0,
            hyst: 0.0,
            bloom_db: 0.1,
            bloom_hz: 45.0,
            soft_db: 0.0,
            soft_hz: 18000.0,
        },
        eq: Eq {
            low_q: 0.707,
            high_q: 0.707,
            prop: 0.07,
            cut_wide: 1.0,
            q_scale: 1.0,
            low_steps: ISO_LOW,
            lm_steps: ISO_MID,
            hm_steps: ISO_HIGHMID,
            high_steps: &[
                1500.0, 2500.0, 4000.0, 6300.0, 8000.0, 10000.0, 12500.0, 16000.0,
            ],
            gain_steps: &[],
            high_bell: false,
            hpf_order: 3,
            hpf_q: 0.707,
        },
        dynamics: Dyn {
            kind: CT_VCA,
            bus_kind: CT_VCA,
            gr_color: 0.0,
        },
        hiss_db: -92.0,
        hiss_hz: 18000.0,
        hum_db: -30.0,
        hum_hz: 50.0,
        band_hz: 0.0,
    },
    // An American 1970s discrete desk.
    Model {
        name: "COAST",
        era: "AMERICAN 1970S DISCRETE OP-AMPS",
        desc: "Punchy forward mids, proportional-Q bells in stepped gains, an aggressive VCA.",
        pre: Stage {
            drive_db: 11.0,
            bias: 0.12,
            hard: 0.75,
            lf_hz: 90.0,
            lf_db: 3.0,
            hyst: 0.04,
            bloom_db: 0.3,
            bloom_hz: 60.0,
            soft_db: -0.4,
            soft_hz: 16000.0,
        },
        out: Stage {
            drive_db: 4.0,
            bias: 0.10,
            hard: 0.7,
            lf_hz: 80.0,
            lf_db: 1.5,
            hyst: 0.0,
            bloom_db: 0.2,
            bloom_hz: 60.0,
            soft_db: 0.0,
            soft_hz: 16000.0,
        },
        bus: Stage {
            drive_db: 6.0,
            bias: 0.12,
            hard: 0.7,
            lf_hz: 80.0,
            lf_db: 2.0,
            hyst: 0.03,
            bloom_db: 0.3,
            bloom_hz: 55.0,
            soft_db: -0.2,
            soft_hz: 16000.0,
        },
        eq: Eq {
            low_q: 0.707,
            high_q: 0.707,
            prop: 0.12,
            cut_wide: 1.0,
            q_scale: 0.7,
            low_steps: &[30.0, 40.0, 50.0, 100.0, 200.0, 300.0, 400.0],
            lm_steps: &[200.0, 400.0, 800.0, 1500.0, 3000.0],
            hm_steps: &[800.0, 1500.0, 3000.0, 5000.0, 8000.0],
            high_steps: &[2500.0, 5000.0, 7500.0, 10000.0, 12500.0, 15000.0, 20000.0],
            gain_steps: &[2.0, 4.0, 6.0, 9.0, 12.0, 15.0],
            high_bell: false,
            hpf_order: 2,
            hpf_q: 0.707,
        },
        dynamics: Dyn {
            kind: CT_VCA,
            bus_kind: CT_VCA,
            gr_color: 0.1,
        },
        hiss_db: -86.0,
        hiss_hz: 16000.0,
        hum_db: -20.0,
        hum_hz: 60.0,
        band_hz: 0.0,
    },
    // A 1960s valve broadcast and studio desk.
    Model {
        name: "VALVE",
        era: "1960S VALVE BROADCAST DESK",
        desc: "Tube warmth and second harmonics, rounded broad bells, a soft optical leveller.",
        pre: Stage {
            drive_db: 10.0,
            bias: 0.40,
            hard: 0.1,
            lf_hz: 100.0,
            lf_db: 4.0,
            hyst: 0.08,
            bloom_db: 0.7,
            bloom_hz: 80.0,
            soft_db: -2.0,
            soft_hz: 11000.0,
        },
        out: Stage {
            drive_db: 4.0,
            bias: 0.35,
            hard: 0.1,
            lf_hz: 80.0,
            lf_db: 2.0,
            hyst: 0.0,
            bloom_db: 0.4,
            bloom_hz: 60.0,
            soft_db: -1.0,
            soft_hz: 13000.0,
        },
        bus: Stage {
            drive_db: 6.0,
            bias: 0.40,
            hard: 0.1,
            lf_hz: 90.0,
            lf_db: 3.0,
            hyst: 0.08,
            bloom_db: 0.6,
            bloom_hz: 70.0,
            soft_db: -1.4,
            soft_hz: 12000.0,
        },
        eq: Eq {
            low_q: 0.6,
            high_q: 0.6,
            prop: 0.0,
            cut_wide: 1.2,
            q_scale: 0.55,
            low_steps: &[50.0, 100.0, 200.0],
            lm_steps: &[200.0, 500.0, 1000.0, 2000.0],
            hm_steps: &[1400.0, 2800.0, 5600.0, 8000.0],
            high_steps: &[5000.0, 10000.0, 15000.0],
            gain_steps: &[],
            high_bell: false,
            hpf_order: 2,
            hpf_q: 0.6,
        },
        dynamics: Dyn {
            kind: CT_OPTO,
            bus_kind: CT_VARIMU,
            gr_color: 0.6,
        },
        hiss_db: -80.0,
        hiss_hz: 9000.0,
        hum_db: -12.0,
        hum_hz: 50.0,
        band_hz: 16000.0,
    },
    // A British 1960s and 1970s rock desk.
    Model {
        name: "ROOK",
        era: "BRITISH 1960S ROCK DESK",
        desc: "A fat preamp, a resonant bass lift and a peaky presence. FET bite on the dynamics.",
        pre: Stage {
            drive_db: 14.0,
            bias: 0.25,
            hard: 0.6,
            lf_hz: 150.0,
            lf_db: 5.0,
            hyst: 0.06,
            bloom_db: 1.0,
            bloom_hz: 100.0,
            soft_db: -1.0,
            soft_hz: 12000.0,
        },
        out: Stage {
            drive_db: 6.0,
            bias: 0.2,
            hard: 0.6,
            lf_hz: 110.0,
            lf_db: 2.5,
            hyst: 0.0,
            bloom_db: 0.5,
            bloom_hz: 80.0,
            soft_db: -0.5,
            soft_hz: 14000.0,
        },
        bus: Stage {
            drive_db: 8.0,
            bias: 0.25,
            hard: 0.55,
            lf_hz: 120.0,
            lf_db: 3.5,
            hyst: 0.06,
            bloom_db: 0.8,
            bloom_hz: 90.0,
            soft_db: -0.8,
            soft_hz: 13000.0,
        },
        eq: Eq {
            low_q: 1.4,
            high_q: 1.1,
            prop: 0.0,
            cut_wide: 1.0,
            q_scale: 1.5,
            low_steps: &[60.0, 100.0, 160.0, 240.0],
            lm_steps: &[400.0, 800.0, 1500.0],
            hm_steps: &[1500.0, 3000.0, 5000.0, 6500.0],
            high_steps: &[8000.0, 10000.0, 12000.0],
            gain_steps: &[],
            high_bell: true,
            hpf_order: 2,
            hpf_q: 0.9,
        },
        dynamics: Dyn {
            kind: CT_FET,
            bus_kind: CT_VARIMU,
            gr_color: 0.3,
        },
        hiss_db: -82.0,
        hiss_hz: 11000.0,
        hum_db: -12.0,
        hum_hz: 50.0,
        band_hz: 18000.0,
    },
    // An American 1980s and 1990s affordable home-studio desk.
    Model {
        name: "GARAGE",
        era: "AMERICAN 1990S HOME-STUDIO DESK",
        desc: "Bright and a little hard: cheap op-amps that clip square, fixed shelves, wide mids.",
        pre: Stage {
            drive_db: 9.0,
            bias: 0.03,
            hard: 1.0,
            lf_hz: 40.0,
            lf_db: 0.0,
            hyst: 0.0,
            bloom_db: -0.3,
            bloom_hz: 60.0,
            soft_db: 0.8,
            soft_hz: 8000.0,
        },
        out: Stage {
            drive_db: 4.0,
            bias: 0.02,
            hard: 1.0,
            lf_hz: 40.0,
            lf_db: 0.0,
            hyst: 0.0,
            bloom_db: 0.0,
            bloom_hz: 60.0,
            soft_db: 0.4,
            soft_hz: 9000.0,
        },
        bus: Stage {
            drive_db: 5.0,
            bias: 0.03,
            hard: 1.0,
            lf_hz: 40.0,
            lf_db: 0.0,
            hyst: 0.0,
            bloom_db: 0.0,
            bloom_hz: 60.0,
            soft_db: 0.6,
            soft_hz: 8500.0,
        },
        eq: Eq {
            low_q: 0.5,
            high_q: 0.5,
            prop: 0.0,
            cut_wide: 1.0,
            q_scale: 0.6,
            low_steps: &[80.0],
            lm_steps: ISO_MID,
            hm_steps: ISO_HIGHMID,
            high_steps: &[12000.0],
            gain_steps: &[],
            high_bell: false,
            hpf_order: 2,
            hpf_q: 0.707,
        },
        dynamics: Dyn {
            kind: CT_VCA,
            bus_kind: CT_VCA,
            gr_color: 0.0,
        },
        hiss_db: -84.0,
        hiss_hz: 20000.0,
        hum_db: -24.0,
        hum_hz: 60.0,
        band_hz: 0.0,
    },
    // A 1980s cassette portastudio.
    Model {
        name: "PORTA",
        era: "1980S CASSETTE PORTASTUDIO",
        desc: "A narrow band, an input that saturates early and soft tape-like edges. Hiss.",
        pre: Stage {
            drive_db: 14.0,
            bias: 0.18,
            hard: 0.5,
            lf_hz: 120.0,
            lf_db: 5.0,
            hyst: 0.12,
            bloom_db: 1.2,
            bloom_hz: 110.0,
            soft_db: -4.0,
            soft_hz: 6000.0,
        },
        out: Stage {
            drive_db: 7.0,
            bias: 0.15,
            hard: 0.4,
            lf_hz: 100.0,
            lf_db: 3.0,
            hyst: 0.0,
            bloom_db: 0.6,
            bloom_hz: 90.0,
            soft_db: -2.0,
            soft_hz: 7000.0,
        },
        bus: Stage {
            drive_db: 9.0,
            bias: 0.18,
            hard: 0.4,
            lf_hz: 110.0,
            lf_db: 4.0,
            hyst: 0.12,
            bloom_db: 0.8,
            bloom_hz: 100.0,
            soft_db: -3.0,
            soft_hz: 6500.0,
        },
        eq: Eq {
            low_q: 0.6,
            high_q: 0.6,
            prop: 0.0,
            cut_wide: 1.0,
            q_scale: 0.5,
            low_steps: &[100.0],
            lm_steps: &[250.0, 500.0, 1000.0, 2000.0, 3000.0],
            hm_steps: &[1000.0, 2000.0, 3000.0, 5000.0],
            high_steps: &[10000.0],
            gain_steps: &[],
            high_bell: false,
            hpf_order: 2,
            hpf_q: 0.6,
        },
        dynamics: Dyn {
            kind: CT_VCA,
            bus_kind: CT_OPTO,
            gr_color: 0.2,
        },
        hiss_db: -70.0,
        hiss_hz: 14000.0,
        hum_db: -22.0,
        hum_hz: 60.0,
        band_hz: 12000.0,
    },
    // An Eastern Bloc broadcast desk.
    Model {
        name: "IRON",
        era: "EASTERN BLOC BROADCAST DESK",
        desc: "Cold and dense: heavy iron, valves and a slow vari-mu. 50 Hz hum when you ask.",
        pre: Stage {
            drive_db: 12.0,
            bias: 0.10,
            hard: 0.45,
            lf_hz: 160.0,
            lf_db: 8.0,
            hyst: 0.15,
            bloom_db: -0.4,
            bloom_hz: 60.0,
            soft_db: -1.6,
            soft_hz: 10000.0,
        },
        out: Stage {
            drive_db: 5.0,
            bias: 0.08,
            hard: 0.5,
            lf_hz: 130.0,
            lf_db: 4.0,
            hyst: 0.0,
            bloom_db: -0.3,
            bloom_hz: 50.0,
            soft_db: -0.8,
            soft_hz: 12000.0,
        },
        bus: Stage {
            drive_db: 7.0,
            bias: 0.10,
            hard: 0.45,
            lf_hz: 140.0,
            lf_db: 6.0,
            hyst: 0.14,
            bloom_db: -0.3,
            bloom_hz: 55.0,
            soft_db: -1.2,
            soft_hz: 11000.0,
        },
        eq: Eq {
            low_q: 0.8,
            high_q: 0.8,
            prop: 0.0,
            cut_wide: 1.1,
            q_scale: 0.9,
            low_steps: &[40.0, 80.0, 160.0, 320.0],
            lm_steps: &[250.0, 500.0, 1000.0, 2000.0],
            hm_steps: &[1000.0, 2000.0, 4000.0, 6000.0],
            high_steps: &[6000.0, 9000.0, 12000.0],
            gain_steps: &[],
            high_bell: false,
            hpf_order: 3,
            hpf_q: 0.707,
        },
        dynamics: Dyn {
            kind: CT_VARIMU,
            bus_kind: CT_VARIMU,
            gr_color: 0.5,
        },
        hiss_db: -78.0,
        hiss_hz: 10000.0,
        hum_db: -6.0,
        hum_hz: 50.0,
        band_hz: 15000.0,
    },
];

pub fn model(i: usize) -> &'static Model {
    &MODELS_TABLE[i.min(MODELS_TABLE.len() - 1)]
}

/// The nearest value in a table (in octaves).
pub fn nearest(table: &[f32], f: f32) -> f32 {
    let f = f.max(1.0);
    let mut best = f;
    let mut d = f32::MAX;
    for &t in table {
        // The larger of t/f and f/t: the distance in octaves, without a log.
        let r = if t > f { t / f } else { f / t };
        if r < d {
            d = r;
            best = t;
        }
    }
    best
}

/// A gain snapped to the desk's steps (keeps the sign; 0 stays 0 within
/// half the first step).
pub fn snap_gain(steps: &[f32], g: f32) -> f32 {
    if steps.is_empty() {
        return g;
    }
    let a = g.abs();
    if a < steps[0] * 0.5 {
        return 0.0;
    }
    let mut best = steps[0];
    for &s in steps {
        if (s - a).abs() < (best - a).abs() {
            best = s;
        }
    }
    best.copysign(g)
}
