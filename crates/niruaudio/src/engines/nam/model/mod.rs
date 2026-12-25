//! Neural Amp Modeler: reading `.nam` files and running the models,
//! ported from NeuralAmpModelerCore (MIT, Steven Atkinson).
pub mod act;
pub mod kern;
pub mod other;
pub mod wavenet;

use crate::engines::nam::json::{self, Json};
use other::{ConvNet, ConvNetCfg, Linear, LinearCfg, Lstm, LstmCfg};
use wavenet::{WaveNet, WaveNetCfg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    WaveNet,
    Lstm,
    ConvNet,
    Linear,
}

impl Arch {
    pub fn code(self) -> f32 {
        match self {
            Arch::WaveNet => 1.0,
            Arch::Lstm => 2.0,
            Arch::ConvNet => 3.0,
            Arch::Linear => 4.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Arch::WaveNet => "WaveNet",
            Arch::Lstm => "LSTM",
            Arch::ConvNet => "ConvNet",
            Arch::Linear => "Linear",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cfg {
    WaveNet(WaveNetCfg),
    Lstm(LstmCfg),
    ConvNet(ConvNetCfg),
    Linear(LinearCfg),
}

/// A parsed `.nam` file.
#[derive(Clone, Debug)]
pub struct NamFile {
    pub version: String,
    pub cfg: Cfg,
    pub weights: Vec<f32>,
    /// The rate the model was trained at (48 kHz when the file is silent).
    pub sample_rate: f64,
    /// Output loudness in dB for the reference input (metadata "loudness").
    pub loudness: Option<f64>,
    pub input_level_dbu: Option<f64>,
    pub output_level_dbu: Option<f64>,
    /// Metadata "name" (or "gear_make gear_model"), when given.
    pub name: String,
}

impl NamFile {
    pub fn arch(&self) -> Arch {
        match self.cfg {
            Cfg::WaveNet(_) => Arch::WaveNet,
            Cfg::Lstm(_) => Arch::Lstm,
            Cfg::ConvNet(_) => Arch::ConvNet,
            Cfg::Linear(_) => Arch::Linear,
        }
    }

    /// "Standard", "Lite", "Feather", "Nano" for the classic WaveNets.
    pub fn size_name(&self) -> &'static str {
        if let Cfg::WaveNet(w) = &self.cfg {
            if w.arrays.len() == 1 && w.arrays[0].head_kernel > 1 {
                return "A2";
            }
            if w.arrays.len() == 2 && w.head.is_none() {
                let (a, b) = (&w.arrays[0], &w.arrays[1]);
                if b.channels * 2 == a.channels && a.layers.iter().all(|l| l.kernel == 3) {
                    return match a.channels {
                        16 => "Standard",
                        12 => "Lite",
                        8 => "Feather",
                        4 => "Nano",
                        _ => "",
                    };
                }
            }
        }
        ""
    }

    pub fn build(&self) -> Result<Net, String> {
        Ok(match &self.cfg {
            Cfg::WaveNet(c) => Net::WaveNet(Box::new(WaveNet::new(c, &self.weights)?)),
            Cfg::Lstm(c) => Net::Lstm(Lstm::new(c, &self.weights, self.sample_rate)?),
            Cfg::ConvNet(c) => Net::ConvNet(ConvNet::new(c, &self.weights)?),
            Cfg::Linear(c) => Net::Linear(Linear::new(c, &self.weights)?),
        })
    }
}

fn check_version(v: &str) -> Result<(), String> {
    let mut it = v.split('.').map(|p| p.trim().parse::<u32>());
    match (it.next(), it.next()) {
        (Some(Ok(0)), Some(Ok(minor))) if (5..=7).contains(&minor) => Ok(()),
        _ => Err(format!("unsupported model version {v}")),
    }
}

pub fn parse_file(text: &str) -> Result<NamFile, String> {
    let j = json::parse(text).map_err(|e| format!("not a model file ({e})"))?;
    parse_json(&j, 0)
}

fn parse_json(j: &Json, depth: usize) -> Result<NamFile, String> {
    let version = j
        .field("version")
        .and_then(Json::as_str)
        .ok_or("not a model file (no version)")?
        .to_string();
    check_version(&version)?;
    let arch = j
        .field("architecture")
        .and_then(Json::as_str)
        .ok_or("no architecture")?;
    let config = j.field("config").ok_or("no config")?;
    let meta = j.field("metadata");
    let num = |k: &str| {
        meta.and_then(|m| m.field(k))
            .and_then(Json::as_f64)
            .filter(|v| v.is_finite())
    };
    if arch == "SlimmableContainer" {
        // Several sizes of one capture: play the full size (the last).
        if depth > 0 {
            return Err("nested containers".into());
        }
        let subs = config
            .field("submodels")
            .and_then(Json::as_arr)
            .filter(|a| !a.is_empty())
            .ok_or("an empty container")?;
        let last = subs
            .last()
            .and_then(|s| s.field("model"))
            .ok_or("bad container")?;
        let mut f = parse_json(last, depth + 1)?;
        if f.loudness.is_none() {
            f.loudness = num("loudness");
        }
        if f.input_level_dbu.is_none() {
            f.input_level_dbu = num("input_level_dbu");
        }
        if f.output_level_dbu.is_none() {
            f.output_level_dbu = num("output_level_dbu");
        }
        return Ok(f);
    }
    let cfg = match arch {
        "WaveNet" => Cfg::WaveNet(WaveNetCfg::from_json(config)?),
        "LSTM" => Cfg::Lstm(LstmCfg::from_json(config)?),
        "ConvNet" => Cfg::ConvNet(ConvNetCfg::from_json(config)?),
        "Linear" => Cfg::Linear(LinearCfg::from_json(config)?),
        other => return Err(format!("unsupported architecture {other}")),
    };
    let weights = j
        .field("weights")
        .and_then(Json::as_arr)
        .ok_or("the model has no weights")?
        .iter()
        .map(|v| v.as_f64().map(|x| x as f32).filter(|x| x.is_finite()))
        .collect::<Option<Vec<f32>>>()
        .ok_or("the model has broken weights")?;
    let sample_rate = j
        .field("sample_rate")
        .and_then(Json::as_f64)
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(48000.0);
    if !(8000.0..=384000.0).contains(&sample_rate) {
        return Err(format!("unsupported model rate {sample_rate}"));
    }
    let s = |k: &str| {
        meta.and_then(|m| m.field(k))
            .and_then(Json::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let mut name = s("name");
    if name.is_empty() {
        name = format!("{} {}", s("gear_make"), s("gear_model"))
            .trim()
            .to_string();
    }
    Ok(NamFile {
        version,
        cfg,
        weights,
        sample_rate,
        loudness: num("loudness"),
        input_level_dbu: num("input_level_dbu"),
        output_level_dbu: num("output_level_dbu"),
        name,
    })
}

/// A ready model with its own state.
pub enum Net {
    WaveNet(Box<WaveNet>),
    Lstm(Lstm),
    ConvNet(ConvNet),
    Linear(Linear),
}

impl Net {
    /// Process any number of samples (no allocation).
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        match self {
            Net::WaveNet(m) => m.process(input, output),
            Net::Lstm(m) => m.process(input, output),
            Net::ConvNet(m) => m.process(input, output),
            Net::Linear(m) => m.process(input, output),
        }
    }

    pub fn prewarm_samples(&self) -> usize {
        match self {
            Net::WaveNet(m) => m.prewarm,
            Net::Lstm(m) => m.prewarm,
            Net::ConvNet(m) => m.prewarm,
            Net::Linear(_) => 0,
        }
    }

    /// Clear the state and settle it on silence, as the reference does.
    pub fn reset(&mut self) {
        match self {
            Net::WaveNet(m) => m.reset(),
            Net::Lstm(m) => m.reset(),
            Net::ConvNet(m) => m.reset(),
            Net::Linear(m) => m.reset(),
        }
        self.prewarm();
    }

    pub fn prewarm(&mut self) {
        let zeros = [0.0f32; 256];
        let mut out = [0.0f32; 256];
        let mut left = self.prewarm_samples();
        while left > 0 {
            let n = left.min(256);
            self.process(&zeros[..n], &mut out[..n]);
            left -= n;
        }
    }

    /// Choose the portable kernels (for tests and comparisons).
    pub fn set_fma(&mut self, on: bool) {
        match self {
            Net::WaveNet(m) => m.set_fma(on),
            Net::Lstm(m) => m.set_fma(on),
            Net::ConvNet(m) => m.set_fma(on),
            Net::Linear(_) => {}
        }
    }
}

/// Test helpers (reference models, random weights), also used by
/// NIRUNAM's and NIRURIG's own tests.
#[doc(hidden)]
pub mod tests;
