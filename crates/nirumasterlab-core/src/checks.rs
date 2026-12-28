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

/// Where a check's problem happens (0.60): a time range of what was
/// checked, with its worst value in plain words.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// Seconds from the start of what was checked (a track, a side).
    pub start: f64,
    pub end: f64,
    /// The worst value inside (in the check's own unit).
    pub value: f32,
    /// Plain words for the value: "correlation down to -0.96".
    pub note: String,
    /// The track it lies in (0 based) and that track's start in what was
    /// checked (0 for a track's own file), when known.
    pub track: Option<(usize, f64)>,
}

impl Span {
    pub fn new(start: f64, end: f64, value: f32, note: impl Into<String>) -> Span {
        Span {
            start,
            end,
            value,
            note: note.into(),
            track: None,
        }
    }

    /// "1:01.2 to 1:04.8: correlation down to -0.96".
    pub fn line(&self) -> String {
        format!(
            "{} to {}: {}",
            clock(self.start),
            clock(self.end),
            self.note
        )
    }

    /// The range in the track's own time: (track, start, end).
    pub fn in_track(&self) -> Option<(usize, f64, f64)> {
        self.track
            .map(|(t, at)| (t, (self.start - at).max(0.0), (self.end - at).max(0.0)))
    }
}

/// "1:01.2" (minutes, seconds and tenths).
pub fn clock(s: f64) -> String {
    let t = (s.max(0.0) * 10.0).round() / 10.0;
    let m = (t / 60.0).floor();
    format!("{}:{:04.1}", m as u32, t - m * 60.0)
}

/// Set the track of every span from the tracks laid out in what was
/// checked: (track, start, length) in seconds.
pub fn place(spans: &mut [Span], tracks: &[(usize, f64, f64)]) {
    for s in spans.iter_mut() {
        let mid = 0.5 * (s.start + s.end);
        if let Some(&(i, at, _)) = tracks
            .iter()
            .find(|(_, at, len)| mid >= *at && mid < at + len)
            .or_else(|| tracks.iter().rev().find(|(_, at, _)| mid >= *at))
        {
            s.track = Some((i, at));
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
    /// Where it happens (0.60; empty when it is not about a time).
    pub at: Vec<Span>,
}

impl Check {
    pub fn new(level: Level, code: &'static str, message: impl Into<String>) -> Self {
        Check {
            level,
            code,
            message: message.into(),
            at: Vec::new(),
        }
    }
    /// The same check with where it happens.
    pub fn at(mut self, spans: Vec<Span>) -> Self {
        self.at = spans;
        self
    }
    /// The places as lines ("1:01.2 to 1:04.8: correlation down to -0.96").
    pub fn where_lines(&self) -> Vec<String> {
        self.at.iter().map(Span::line).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_read_as_times_and_find_their_tracks() {
        assert_eq!(clock(61.2), "1:01.2");
        assert_eq!(clock(4.85), "0:04.9");
        assert_eq!(clock(59.97), "1:00.0");
        let s = Span::new(61.2, 64.8, -0.96, "correlation down to -0.96");
        assert_eq!(s.line(), "1:01.2 to 1:04.8: correlation down to -0.96");
        let mut v = vec![s, Span::new(130.0, 131.0, 1.0, "x")];
        place(&mut v, &[(0, 0.0, 100.0), (1, 102.0, 60.0)]);
        assert_eq!(v[0].track, Some((0, 0.0)));
        assert_eq!(v[1].in_track(), Some((1, 28.0, 29.0)));
        let c = Check::warn("x", "y").at(v);
        assert_eq!(c.where_lines().len(), 2);
    }
}
