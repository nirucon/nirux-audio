//! NIRU WIRE: a tiny NAM model of our own, built in. It is not a capture
//! of any real unit and not a TONE3000 file: its ten weights are set by
//! hand (below) so the model is a gentle, slightly asymmetric soft
//! saturator with a mild top roll-off, the sound of a line amp pushed a
//! little. It ships so the rack is never silent without packs, so CI and
//! the audio gate run the real NAM path (the file parser, the WaveNet,
//! the resamplers, the level calibration), and as the test model.
//!
//! The architecture is a classic WaveNet with one layer array of one
//! channel and one layer (kernel 2, dilation 1, tanh, a head with bias):
//!
//!   y[n] = s * (hw * tanh(g * (x[n] + x[n-1]) / 2 + b) + hb)
//!
//! with hw = 1 / (g * sech^2 b) so small signals pass at unity gain and
//! hb = -hw * tanh b so silence stays silent.

/// The unit's reference (`s1_unit` and so on) and its one setting.
pub const UNIT_ID: &str = niruaudio::outboard::WIRE_UNIT_ID;
pub const SETTING_ID: &str = niruaudio::outboard::WIRE_SETTING_ID;

/// The committed file (equal to `text(1.0, 0.15, 1.0)`, a test checks it).
pub const FILE: &str = include_str!("../data/niru-wire.nam");

const CONFIG: &str = r#"{"layers": [{"input_size": 1, "condition_size": 1, "head_size": 1, "channels": 1, "kernel_size": 2, "dilations": [1], "activation": "Tanh", "gated": false, "head_bias": true}], "head": null, "head_scale": 1.0}"#;

/// The weights for drive `g` and bias `b`, in the file's order:
/// rechannel, the layer's convolution (two taps and a bias), its mix-in,
/// its 1x1 (weight and bias), the head (weight and bias), head scale.
pub fn weights(g: f64, b: f64, scale: f64) -> [f64; 10] {
    let t = b.tanh();
    let sech2 = 1.0 - t * t;
    let hw = 1.0 / (g * sech2);
    let hb = -hw * t;
    [
        1.0,
        0.5 * g,
        0.5 * g,
        b,
        0.0,
        0.0,
        0.0,
        hw * scale,
        hb * scale,
        1.0,
    ]
}

/// A whole `.nam` document for drive `g`, bias `b` and output `scale`
/// (tests make variants of it: other levels, stereo pairs).
pub fn text(g: f64, b: f64, scale: f64) -> String {
    let w: Vec<String> = weights(g, b, scale)
        .iter()
        .map(|v| format!("{v:.9}"))
        .collect();
    format!(
        "{{\"version\": \"0.5.4\", \"architecture\": \"WaveNet\", \"config\": {CONFIG}, \"weights\": [{}], \"sample_rate\": 48000, \"metadata\": {{\"name\": \"NIRU WIRE (synthetic, not a capture)\", \"modeled_by\": \"NIRUX\", \"gear_type\": \"outboard\"}}}}\n",
        w.join(", ")
    )
}
