//! Parameters: one static table per plugin, shared by every format.
//!
//! A parameter's position in the table is its id in CLAP, VST3 and the LV2
//! port list, so the table is append-only: never reorder or remove a row
//! once a version has shipped, or saved automation would point elsewhere.
//! Values are stored as plain values (decibels, percent, a choice index);
//! the normalised 0..1 form is only used where a format asks for it.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A continuous value. `skew` < 1 gives more travel to the low end
    /// (1 is linear), `center` mirrors the curve around a middle value.
    Float { skew: f32 },
    /// One of several named settings, stored as the index.
    Choice(&'static [&'static str]),
    /// Off (0) or on (1).
    Toggle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Db,
    Percent,
    /// -100 .. 100 shown with a sign.
    Signed,
    Hz,
    /// Milliseconds, shown as "350 ms" or "1.25 s".
    Ms,
    None,
    /// Loudness in LUFS, shown as "-14.0 LUFS" (added in 0.12).
    Lufs,
}

#[derive(Clone, Copy, Debug)]
pub struct ParamInfo {
    /// A stable symbol: the key in saved state and presets, and the LV2
    /// port symbol. Lower case, digits and `_`.
    pub key: &'static str,
    pub name: &'static str,
    /// At most eight characters, for small displays.
    pub short: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub kind: Kind,
    pub unit: Unit,
    /// Hidden from the host's automation list (GUI-only settings).
    pub automatable: bool,
    /// Show "Off" at this end of the range (a gate at its minimum, a high
    /// cut at its maximum).
    pub off: Off,
    /// One short line (at most about 40 characters) shown in the LCD when
    /// the mouse rests on the control.
    pub help: &'static str,
    /// Kept when a preset is chosen in the editor (a setting about the
    /// project, such as NIRUMIX's genre, not about the sound).
    pub keep: bool,
    /// The value a saved project from before this parameter existed gets
    /// (its state has no line for it), when that differs from the default
    /// a new instance gets: an old project keeps behaving as it did while
    /// new instances and presets get the new default (since 0.30).
    pub legacy: Option<f32>,
    /// Old names of a choice's options, still read from presets, saved
    /// projects and typed text after an option was renamed: (old name,
    /// option index). Only ever written by the new name.
    pub aliases: &'static [(&'static str, usize)],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Off {
    Never,
    AtMin,
    AtMax,
    /// Show "Auto" at the minimum (the value follows something else there).
    AutoAtMin,
}

impl ParamInfo {
    pub const fn float(
        key: &'static str,
        name: &'static str,
        short: &'static str,
        min: f32,
        max: f32,
        default: f32,
        unit: Unit,
    ) -> Self {
        ParamInfo {
            key,
            name,
            short,
            min,
            max,
            default,
            kind: Kind::Float { skew: 1.0 },
            unit,
            automatable: true,
            off: Off::Never,
            help: "",
            keep: false,
            legacy: None,
            aliases: &[],
        }
    }

    /// A short help line for the LCD (keep it under about 40 characters).
    /// Keep this parameter's value when a preset is chosen in the editor.
    pub const fn keep(mut self) -> Self {
        self.keep = true;
        self
    }
    /// The value for saved projects from before this parameter existed
    /// (see `legacy`).
    pub const fn legacy(mut self, v: f32) -> Self {
        self.legacy = Some(v);
        self
    }
    /// Old option names this choice still reads (see `aliases`).
    pub const fn aliases(mut self, old: &'static [(&'static str, usize)]) -> Self {
        self.aliases = old;
        self
    }
    pub const fn help(mut self, text: &'static str) -> Self {
        self.help = text;
        self
    }

    /// Show "Off" at the minimum.
    pub const fn off_at_min(mut self) -> Self {
        self.off = Off::AtMin;
        self
    }

    /// Show "Auto" at the minimum.
    pub const fn auto_at_min(mut self) -> Self {
        self.off = Off::AutoAtMin;
        self
    }

    /// Show "Off" at the maximum.
    pub const fn off_at_max(mut self) -> Self {
        self.off = Off::AtMax;
        self
    }

    pub const fn skewed(mut self, skew: f32) -> Self {
        self.kind = Kind::Float { skew };
        self
    }

    pub const fn choice(
        key: &'static str,
        name: &'static str,
        short: &'static str,
        options: &'static [&'static str],
        default: usize,
    ) -> Self {
        ParamInfo {
            key,
            name,
            short,
            min: 0.0,
            max: (options.len() - 1) as f32,
            default: default as f32,
            kind: Kind::Choice(options),
            unit: Unit::None,
            automatable: true,
            off: Off::Never,
            help: "",
            keep: false,
            legacy: None,
            aliases: &[],
        }
    }

    pub const fn toggle(
        key: &'static str,
        name: &'static str,
        short: &'static str,
        on: bool,
    ) -> Self {
        ParamInfo {
            key,
            name,
            short,
            min: 0.0,
            max: 1.0,
            default: if on { 1.0 } else { 0.0 },
            kind: Kind::Toggle,
            unit: Unit::None,
            automatable: true,
            off: Off::Never,
            help: "",
            keep: false,
            legacy: None,
            aliases: &[],
        }
    }

    /// Steps between min and max for stepped parameters (VST3 stepCount),
    /// 0 for continuous ones.
    pub fn steps(&self) -> u32 {
        match self.kind {
            Kind::Float { .. } => 0,
            Kind::Choice(o) => o.len() as u32 - 1,
            Kind::Toggle => 1,
        }
    }

    pub fn is_stepped(&self) -> bool {
        self.steps() > 0
    }

    /// Clamp, and round stepped parameters to a whole step.
    pub fn sanitize(&self, v: f32) -> f32 {
        let v = if v.is_finite() { v } else { self.default };
        let v = v.clamp(self.min, self.max);
        if self.is_stepped() {
            v.round()
        } else {
            v
        }
    }

    pub fn to_normalized(&self, plain: f32) -> f32 {
        let plain = self.sanitize(plain);
        if self.max <= self.min {
            return 0.0;
        }
        let t = (plain - self.min) / (self.max - self.min);
        match self.kind {
            Kind::Float { skew } if skew != 1.0 => t.max(0.0).powf(skew),
            _ => t,
        }
    }

    pub fn from_normalized(&self, n: f32) -> f32 {
        let n = if n.is_finite() {
            n.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t = match self.kind {
            Kind::Float { skew } if skew != 1.0 => n.powf(1.0 / skew),
            _ => n,
        };
        self.sanitize(self.min + t * (self.max - self.min))
    }

    /// The value as a person reads it, with its unit.
    pub fn format(&self, plain: f32) -> String {
        let v = self.sanitize(plain);
        let span = (self.max - self.min).abs() * 1e-4;
        match self.off {
            Off::AtMin if v <= self.min + span => return "Off".into(),
            Off::AtMax if v >= self.max - span => return "Off".into(),
            Off::AutoAtMin if v <= self.min + span => return "Auto".into(),
            _ => {}
        }
        match self.kind {
            Kind::Choice(o) => o[v as usize].to_string(),
            Kind::Toggle => if v >= 0.5 { "On" } else { "Off" }.to_string(),
            Kind::Float { .. } => match self.unit {
                Unit::Db => {
                    let v = if v.abs() < 0.05 { 0.0 } else { v };
                    format!("{v:+.1} dB")
                }
                Unit::Percent => format!("{v:.0} %"),
                Unit::Signed => {
                    let v = v.round();
                    if v == 0.0 {
                        "0".to_string()
                    } else {
                        format!("{v:+.0}")
                    }
                }
                Unit::Hz => {
                    if v >= 1000.0 {
                        format!("{:.2} kHz", v / 1000.0)
                    } else if v >= 100.0 {
                        format!("{v:.0} Hz")
                    } else if v >= 10.0 {
                        format!("{v:.1} Hz")
                    } else {
                        format!("{v:.2} Hz")
                    }
                }
                Unit::Ms => {
                    if v >= 1000.0 {
                        format!("{:.2} s", v / 1000.0)
                    } else if v >= 100.0 {
                        format!("{v:.0} ms")
                    } else {
                        format!("{v:.1} ms")
                    }
                }
                Unit::None => format!("{v:.2}"),
                Unit::Lufs => format!("{v:.1} LUFS"),
            },
        }
    }

    /// Read a typed value back ("3", "-2.5 dB", "40%", "Hot", "on").
    pub fn parse(&self, text: &str) -> Option<f32> {
        let t = text.trim();
        match self.kind {
            Kind::Choice(o) => {
                if let Some(i) = o.iter().position(|s| s.eq_ignore_ascii_case(t)) {
                    return Some(i as f32);
                }
                // An option that was renamed keeps its old name.
                if let Some(&(_, i)) = self.aliases.iter().find(|a| a.0.eq_ignore_ascii_case(t)) {
                    return Some(self.sanitize(i as f32));
                }
                // A toggle that became a list keeps its saved words.
                match t.to_ascii_lowercase().as_str() {
                    "on" | "true" | "yes" => return Some(self.sanitize(1.0)),
                    "off" | "false" | "no" => return Some(0.0),
                    _ => {}
                }
                t.parse::<f32>().ok().map(|v| self.sanitize(v))
            }
            Kind::Toggle => match t.to_ascii_lowercase().as_str() {
                "on" | "1" | "true" | "yes" => Some(1.0),
                "off" | "0" | "false" | "no" => Some(0.0),
                _ => None,
            },
            Kind::Float { .. } => {
                let lower = t.to_ascii_lowercase();
                if lower == "off" {
                    match self.off {
                        Off::AtMin => return Some(self.min),
                        Off::AtMax => return Some(self.max),
                        Off::Never | Off::AutoAtMin => {}
                    }
                }
                if lower == "auto" && self.off == Off::AutoAtMin {
                    return Some(self.min);
                }
                let mut s = lower.as_str();
                let mut scale = 1.0;
                for suffix in ["lufs", "db", "%", "hz", "ms"] {
                    if let Some(r) = s.strip_suffix(suffix) {
                        s = r.trim_end();
                    }
                }
                // "1.5 s" for a millisecond parameter.
                if self.unit == Unit::Ms && !lower.ends_with("ms") {
                    if let Some(r) = s.strip_suffix('s') {
                        s = r.trim_end();
                        scale = 1000.0;
                    }
                }
                if let Some(r) = s.strip_suffix('k') {
                    s = r.trim_end();
                    scale = 1000.0;
                }
                s.parse::<f32>().ok().map(|v| self.sanitize(v * scale))
            }
        }
    }
}

/// Index of a parameter by key.
pub fn find(params: &[ParamInfo], key: &str) -> Option<usize> {
    params.iter().position(|p| p.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRIVE: ParamInfo =
        ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 30.0, Unit::Percent);
    const GAIN: ParamInfo = ParamInfo::float("gain", "Gain", "Gain", -24.0, 24.0, 0.0, Unit::Db);
    const SKEW: ParamInfo =
        ParamInfo::float("f", "Freq", "Freq", 20.0, 20000.0, 1000.0, Unit::Hz).skewed(0.3);
    const SPEED: ParamInfo = ParamInfo::choice("speed", "Speed", "Speed", &["7.5", "15", "30"], 1);

    #[test]
    fn normalized_round_trips() {
        for p in [DRIVE, GAIN, SKEW] {
            for i in 0..=20 {
                let n = i as f32 / 20.0;
                let back = p.to_normalized(p.from_normalized(n));
                assert!((back - n).abs() < 1e-4, "{} {n} {back}", p.key);
            }
        }
        assert_eq!(SPEED.from_normalized(0.5), 1.0);
        assert_eq!(SPEED.to_normalized(2.0), 1.0);
        assert_eq!(SPEED.steps(), 2);
    }

    /// A renamed option still reads under its old name, and is written
    /// under the new one.
    #[test]
    fn renamed_choices_read_their_old_names() {
        const AMP: ParamInfo = ParamInfo::choice("amp", "Amp", "Amp", &["Thames", "Canyon"], 0)
            .aliases(&[("Albion", 0)]);
        assert_eq!(AMP.parse("Thames"), Some(0.0));
        assert_eq!(AMP.parse("albion"), Some(0.0));
        assert_eq!(AMP.parse("Canyon"), Some(1.0));
        assert_eq!(AMP.format(0.0), "Thames");
        assert_eq!(SPEED.parse("Albion"), None);
    }

    #[test]
    fn format_and_parse() {
        assert_eq!(GAIN.format(-2.5), "-2.5 dB");
        assert_eq!(GAIN.format(0.01), "+0.0 dB");
        assert_eq!(GAIN.parse("-2.5 dB"), Some(-2.5));
        assert_eq!(GAIN.parse("99"), Some(24.0));
        assert_eq!(DRIVE.parse("40%"), Some(40.0));
        assert_eq!(SKEW.parse("2.5k"), Some(2500.0));
        assert_eq!(SPEED.parse("30"), Some(2.0));
        assert_eq!(SPEED.format(0.0), "7.5");
        let t = ParamInfo::float("t", "Time", "Time", 1.0, 2000.0, 350.0, Unit::Ms);
        assert_eq!(t.format(350.0), "350 ms");
        let g = ParamInfo::float("g", "Gate", "Gate", -96.0, 0.0, -96.0, Unit::Db).off_at_min();
        assert_eq!(g.format(-96.0), "Off");
        assert_eq!(g.format(-40.0), "-40.0 dB");
        assert_eq!(g.parse("off"), Some(-96.0));
        let rate = ParamInfo::float("r", "Rate", "Rate", 0.01, 20.0, 0.35, Unit::Hz);
        assert_eq!(rate.format(0.35), "0.35 Hz");
        assert_eq!(rate.format(12.0), "12.0 Hz");
        assert_eq!(t.format(1250.0), "1.25 s");
        assert_eq!(t.format(12.34), "12.3 ms");
        assert_eq!(t.parse("1.5 s"), Some(1500.0));
        assert_eq!(t.parse("80ms"), Some(80.0));
        assert_eq!(t.parse("200"), Some(200.0));
        assert_eq!(GAIN.sanitize(f32::NAN), 0.0);
    }
}
