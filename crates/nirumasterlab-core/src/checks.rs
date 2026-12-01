//! The result of an automatic check: a deliverable rule, a Red Book limit,
//! a vinyl or tape warning, a checksum.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// The rule holds.
    Pass,
    /// Worth knowing, nothing to fix.
    Info,
    /// Probably fine, but look at it (a plant or engineer may object).
    Warn,
    /// Breaks the format or the rule: fix it before delivery.
    Fail,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Pass => "PASS",
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Fail => "FAIL",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub level: Level,
    /// A short stable id ("cd.min_track_length", "tp.ceiling").
    pub code: &'static str,
    /// One plain English sentence.
    pub message: String,
}

impl Check {
    pub fn new(level: Level, code: &'static str, message: impl Into<String>) -> Self {
        Check {
            level,
            code,
            message: message.into(),
        }
    }
    pub fn pass(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Level::Pass, code, message)
    }
    pub fn info(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Level::Info, code, message)
    }
    pub fn warn(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Level::Warn, code, message)
    }
    pub fn fail(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Level::Fail, code, message)
    }
}

/// The worst level in a list (Pass for an empty list).
pub fn worst(checks: &[Check]) -> Level {
    checks.iter().map(|c| c.level).max().unwrap_or(Level::Pass)
}
