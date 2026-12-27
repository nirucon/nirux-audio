//! Real time next to the bars (1.5.1 clock): the TIME row under the
//! ruler, the counter's second line, GO TO, lengths in bars and in time,
//! the position read-out on the ruler, and the one-time hints for the
//! 1.5 features. Everything here is plain text and numbers from the
//! tempo map; the views draw it.
use crate::tempo::{format_secs, TempoMap};

/// Ticks per count of the meter, as the counter shows them.
pub const TICKS: f64 = 960.0;

/// The position as bar.count.tick, with bars before bar 1 numbered 0,
/// -1, ... (a pre-roll or count-in before the song). In free time the
/// time.
pub fn bbt(tm: &TempoMap, beat: f64) -> String {
    if tm.free || beat >= 0.0 {
        return tm.format(beat);
    }
    // Before the song: whole bars of the first meter, counted back.
    let len = tm.bar_len(0.0);
    let count = tm.count_len(0.0);
    let bar = (beat / len).floor();
    let in_bar = beat - bar * len;
    let c = ((in_bar / count) + 1e-9).floor();
    let f = ((in_bar - c * count) / count).clamp(0.0, 1.0);
    format!(
        "{}.{}.{:03}",
        bar as i64 + 1,
        c as u32 + 1,
        (f * TICKS).floor() as u32
    )
}

/// The position in time: m:ss.mmm (minus before the song starts).
pub fn time(tm: &TempoMap, beat: f64) -> String {
    format_secs(tm.beat_to_secs(beat))
}

fn plural(n: u64, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// A length in bars and counts of the meter from `a` to `b` (beats):
/// "4 bars", "2 bars 1 beat", "3.5 beats". Whole bars are counted from
/// `a` with the meter of each bar, so a length across a signature change
/// is right.
pub fn bars_len(tm: &TempoMap, a: f64, b: f64) -> String {
    let (a, b) = (a.min(b), a.max(b));
    let mut pos = a;
    let mut bars = 0u64;
    // At most a few thousand bars: a song, not a loop.
    while bars < 100_000 {
        let next = pos + tm.bar_len(pos.max(0.0));
        if next > b + 1e-6 {
            break;
        }
        bars += 1;
        pos = next;
    }
    let counts = (b - pos) / tm.count_len(pos.max(0.0));
    let counts = (counts * 100.0).round() / 100.0;
    let rest = if counts < 0.005 {
        String::new()
    } else if (counts - counts.round()).abs() < 0.005 {
        plural(counts.round() as u64, "beat")
    } else {
        format!("{} beats", trim(counts))
    };
    match (bars, rest.is_empty()) {
        (0, true) => "0 beats".into(),
        (0, false) => rest,
        (n, true) => plural(n, "bar"),
        (n, false) => format!("{} {rest}", plural(n, "bar")),
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A length in time: "0:08.000", or "1:02:03.500" past an hour.
pub fn secs_len(s: f64) -> String {
    let s = s.abs();
    if s >= 3600.0 {
        let h = (s / 3600.0).floor();
        format!("{}:{:0>9}", h as u64, format_secs(s - h * 3600.0))
    } else {
        format_secs(s)
    }
}

/// A length from `a` to `b` (beats) in both units: "4 bars · 0:08.000";
/// in free time only the time.
pub fn length(tm: &TempoMap, a: f64, b: f64) -> String {
    let secs = secs_len(tm.beat_to_secs(b) - tm.beat_to_secs(a));
    if tm.free {
        secs
    } else {
        format!("{} · {secs}", bars_len(tm, a, b))
    }
}

/// The ruler's hover read-out: the position as bar and time with the
/// tempo and signature there.
pub fn pos_info(tm: &TempoMap, beat: f64) -> String {
    if tm.free {
        return format!("{}  (free time)", time(tm, beat));
    }
    let b = beat.max(0.0);
    let bpm = tm.bpm_at(b);
    let bpm = if (bpm - bpm.round()).abs() < 0.005 {
        format!("{bpm:.0}")
    } else {
        format!("{bpm:.2}")
    };
    let (n, d) = tm.meter_at(b);
    let ramp = if tm.ramping_at(b) { " (ramp)" } else { "" };
    format!(
        "BAR {}  ·  {}  ·  {bpm} BPM{ramp}  ·  {n}/{d}",
        bbt(tm, beat),
        time(tm, beat)
    )
}

/// The TIME row's label step and minor tick step (seconds) for this many
/// pixels per second: labels at least `min_px` apart.
pub fn time_steps(px_per_s: f64, min_px: f64) -> (f64, f64) {
    const STEPS: [(f64, f64); 14] = [
        (0.1, 0.02),
        (0.25, 0.05),
        (0.5, 0.1),
        (1.0, 0.25),
        (2.0, 0.5),
        (5.0, 1.0),
        (10.0, 2.0),
        (15.0, 5.0),
        (30.0, 10.0),
        (60.0, 15.0),
        (120.0, 30.0),
        (300.0, 60.0),
        (600.0, 120.0),
        (1800.0, 300.0),
    ];
    STEPS
        .into_iter()
        .find(|(s, _)| s * px_per_s >= min_px)
        .unwrap_or((3600.0, 600.0))
}

/// A TIME row label for second `s` with this label step: "1:05",
/// "1:05.5", "0:00.25".
pub fn time_label(s: f64, step: f64) -> String {
    let ms = (s.max(0.0) * 1000.0).round() as u64;
    let (m, sec, frac) = (ms / 60_000, (ms / 1000) % 60, ms % 1000);
    if step >= 1.0 {
        format!("{m}:{sec:02}")
    } else if step >= 0.5 || (step >= 0.1 && (step * 10.0 - (step * 10.0).round()).abs() < 1e-9) {
        format!("{m}:{sec:02}.{}", frac / 100)
    } else {
        format!("{m}:{sec:02}.{:02}", frac / 10)
    }
}

/// One tick of the TIME row.
#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub secs: f64,
    /// Where it is in beats (the tempo map, ramps too).
    pub beat: f64,
    /// A labelled tick (else a minor one).
    pub label: Option<String>,
}

/// The TIME row's ticks between beats `b0` and `b1` drawn `w` pixels
/// wide: labels at least `min_px` apart, minor ticks only where they are
/// at least 5 px apart. Nothing before the song's start.
pub fn time_ticks(tm: &TempoMap, b0: f64, b1: f64, w: f64, min_px: f64) -> Vec<Tick> {
    let (s0, s1) = (tm.beat_to_secs(b0.max(0.0)), tm.beat_to_secs(b1.max(0.0)));
    if s1 <= s0 || w <= 0.0 {
        return Vec::new();
    }
    // The tempo may change across the view: the slowest tempo decides
    // (the fewest pixels per second), so labels never crowd. The tempo
    // is steady or a straight ramp between its points, so its lowest
    // value sits at the view edges or at a point (just before or at it).
    let a = b0.max(0.0);
    let px_per_beat = w / (b1 - a).max(1e-9);
    let mut probes = vec![a, b1];
    let mut b = a;
    while let Some(c) = tm.next_tempo_change(b) {
        if c >= b1 || c <= b || probes.len() > 512 {
            break;
        }
        probes.extend([(c - 1e-9).max(a), c]);
        b = c;
    }
    let px_per_s = probes
        .iter()
        .map(|&b| px_per_beat * tm.bpm_at(b) / 60.0)
        .fold(f64::INFINITY, f64::min);
    let (step, minor) = time_steps(px_per_s, min_px);
    let minor = if minor * px_per_s >= 5.0 { minor } else { step };
    let mut out = Vec::new();
    let mut k = (s0 / minor).floor() as i64;
    let per = (step / minor).round().max(1.0) as i64;
    loop {
        let s = k as f64 * minor;
        if s > s1 + 1e-9 {
            break;
        }
        if s >= s0 - 1e-9 && s >= 0.0 {
            let major = k.rem_euclid(per) == 0;
            out.push(Tick {
                secs: s,
                beat: tm.secs_to_beat(s),
                label: major.then(|| time_label(s, step)),
            });
        }
        k += 1;
        if out.len() > 4000 {
            break;
        }
    }
    out
}

/// What GO TO understood: a beat to go to.
///
/// Bars: "17", "17.3", "17.3.240" (bar, count of the meter, tick of
/// 960). Time: "2:35", "1:02.500", "1:02:03", "95s", "95.5s". In free
/// time only a time.
pub fn parse_goto(text: &str, tm: &TempoMap) -> Result<f64, String> {
    const HELP: &str = "GO TO: a bar (17, 17.3, 17.3.240) or a time (2:35, 1:02.500, 95s)";
    let t = text.trim().replace(',', ".").to_lowercase();
    if t.is_empty() {
        return Err(HELP.into());
    }
    let secs = if let Some(s) = t.strip_suffix('s') {
        Some(s.trim().parse::<f64>().map_err(|_| HELP.to_string())?)
    } else if t.contains(':') {
        let parts: Vec<&str> = t.split(':').collect();
        if parts.len() > 3 || parts.iter().any(|p| p.trim().is_empty()) {
            return Err(HELP.into());
        }
        let mut total = 0.0;
        for (i, p) in parts.iter().enumerate() {
            let v: f64 = p.trim().parse().map_err(|_| HELP.to_string())?;
            let last = i + 1 == parts.len();
            if v < 0.0 || (!last && v.fract() != 0.0) || (i > 0 && v >= 60.0) {
                return Err(HELP.into());
            }
            total = total * 60.0 + v;
        }
        Some(total)
    } else {
        None
    };
    if let Some(s) = secs {
        if !s.is_finite() || s < 0.0 {
            return Err(HELP.into());
        }
        return Ok(tm.secs_to_beat(s));
    }
    if tm.free {
        return Err("GO TO in free time: a time (2:35, 1:02.500, 95s)".into());
    }
    let parts: Vec<&str> = t.split('.').collect();
    if parts.len() > 3 || parts.iter().any(|p| p.is_empty()) {
        return Err(HELP.into());
    }
    let num = |p: &str| p.parse::<u64>().map_err(|_| HELP.to_string());
    let bar = num(parts[0])?;
    if bar == 0 {
        return Err("GO TO: bars start at 1".into());
    }
    let start = tm.bar_start(bar as i64 - 1);
    let (n, _) = tm.meter_at(start);
    let count = parts.get(1).map(|p| num(p)).transpose()?.unwrap_or(1);
    if count == 0 || count > n as u64 {
        return Err(format!("GO TO: bar {bar} has {n} beats"));
    }
    let tick = parts.get(2).map(|p| num(p)).transpose()?.unwrap_or(0);
    if tick as f64 >= TICKS {
        return Err("GO TO: ticks go from 0 to 959".into());
    }
    let cl = tm.count_len(start);
    Ok(start + (count - 1) as f64 * cl + tick as f64 / TICKS * cl)
}

/// The 1.5 features that get a one-time hint, in order: (id, text). One
/// is shown per start until each has been seen once.
pub const HINTS: &[(&str, &str)] = &[
    (
        "rec_mode_150",
        "New in 1.5: the REC MODE chip next to REC chooses FROM CURSOR, PUNCH RANGE or PUNCH CLIP (Ctrl+Shift+R cycles)",
    ),
    (
        "tempo_row_150",
        "New in 1.5: right-click the TEMPO row or the ruler at a bar to add a tempo or signature change",
    ),
    (
        "time_row_151",
        "New in 1.5.1: the TIME row under the bars shows minutes and seconds (Ctrl+Alt+T hides it); Ctrl+G or a click on the counter goes to a bar or a time",
    ),
    (
        "loopback_150",
        "New in 1.5: Settings > DEVICE > LOOPBACK TEST checks your interface with a cable and makes recordings line up",
    ),
    // 1.8.0 strips
    (
        "strips_180",
        "New in 1.8: STRIP... in the track menu loads a ready channel (VOCAL CLEAN, GUITAR WALL, DRUM BUS ...); SAVE STRIP AS... keeps your own",
    ),
    (
        "master_180",
        "New in 1.8: MASTER... on the master channel puts on a target (STREAMING -14 LUFS, DOOM LOUD ...) and vintage characters with an AMOUNT",
    ),
];

/// The next hint not seen yet.
pub fn next_hint(seen: &[String]) -> Option<(&'static str, &'static str)> {
    HINTS
        .iter()
        .find(|(id, _)| !seen.iter().any(|s| s == id))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MeterPoint, TempoPoint, Time, TimeMode};

    fn map(tempo: &[(f64, f64, bool)], meter: &[(f64, u32, u32)]) -> TempoMap {
        let t = Time {
            mode: TimeMode::Bars,
            tempo: tempo
                .iter()
                .map(|&(beat, bpm, ramp)| TempoPoint { beat, bpm, ramp })
                .collect(),
            meter: meter
                .iter()
                .map(|&(beat, num, den)| MeterPoint { beat, num, den })
                .collect(),
        };
        TempoMap::new(&t, 48000)
    }

    fn free() -> TempoMap {
        let t = Time {
            mode: TimeMode::Free,
            ..Time::default()
        };
        TempoMap::new(&t, 48000)
    }

    #[test]
    fn positions_read_as_bars_and_time_before_and_in_the_song() {
        let tm = map(&[(0.0, 120.0, false)], &[(0.0, 4, 4)]);
        assert_eq!(bbt(&tm, 0.0), "1.1.000");
        assert_eq!(bbt(&tm, 5.5), "2.2.480");
        assert_eq!(time(&tm, 5.5), "0:02.750");
        // A pre-roll: bar 0 is the bar before the song.
        assert_eq!(bbt(&tm, -1.0), "0.4.000");
        assert_eq!(bbt(&tm, -4.0), "0.1.000");
        assert_eq!(bbt(&tm, -4.5), "-1.4.480");
        assert_eq!(time(&tm, -2.0), "-0:01.000");
        // 6/8: counts are eighths.
        let six = map(&[(0.0, 120.0, false)], &[(0.0, 6, 8)]);
        assert_eq!(bbt(&six, 3.5), "2.2.000");
        assert_eq!(bbt(&six, -0.5), "0.6.000");
        assert_eq!(bbt(&free(), 3.0), "0:03.000");
    }

    #[test]
    fn lengths_count_bars_with_their_meter_and_time_with_the_tempo() {
        let tm = map(&[(0.0, 120.0, false)], &[(0.0, 4, 4)]);
        assert_eq!(bars_len(&tm, 0.0, 16.0), "4 bars");
        assert_eq!(length(&tm, 0.0, 16.0), "4 bars · 0:08.000");
        // Two 4/4 bars, then 3/4 bars of three beats.
        let tm = map(&[(0.0, 120.0, false)], &[(0.0, 4, 4), (8.0, 3, 4)]);
        assert_eq!(bars_len(&tm, 0.0, 14.0), "4 bars");
        assert_eq!(bars_len(&tm, 0.0, 15.0), "4 bars 1 beat");
        assert_eq!(bars_len(&tm, 0.0, 16.0), "4 bars 2 beats");
        assert_eq!(bars_len(&tm, 0.0, 1.0), "1 beat");
        assert_eq!(bars_len(&tm, 0.0, 1.5), "1.5 beats");
        assert_eq!(bars_len(&tm, 4.0, 4.0), "0 beats");
        assert_eq!(bars_len(&tm, 16.0, 0.0), bars_len(&tm, 0.0, 16.0));
        // A ramp: the time follows the tempo map.
        let r = map(&[(0.0, 60.0, true), (8.0, 120.0, false)], &[(0.0, 4, 4)]);
        let secs = r.beat_to_secs(8.0);
        assert!(secs > 4.0 && secs < 8.0, "{secs}");
        assert_eq!(
            length(&r, 0.0, 8.0),
            format!("2 bars · {}", format_secs(secs))
        );
        assert_eq!(length(&free(), 0.0, 90.0), "1:30.000");
        assert_eq!(secs_len(3725.5), "1:02:05.500");
    }

    #[test]
    fn go_to_reads_bars_and_times_and_explains_the_rest() {
        let tm = map(&[(0.0, 120.0, false)], &[(0.0, 4, 4), (16.0, 3, 4)]);
        assert_eq!(parse_goto("1", &tm), Ok(0.0));
        assert_eq!(parse_goto("2", &tm), Ok(4.0));
        assert_eq!(parse_goto("2.3", &tm), Ok(6.0));
        assert_eq!(parse_goto(" 2.3.480 ", &tm), Ok(6.5));
        // Bar 6 is the second 3/4 bar: 16 + 3.
        assert_eq!(parse_goto("6", &tm), Ok(19.0));
        assert!(parse_goto("6.4", &tm).unwrap_err().contains("3 beats"));
        assert_eq!(parse_goto("0:02", &tm), Ok(4.0));
        assert_eq!(parse_goto("0:01.500", &tm), Ok(3.0));
        assert_eq!(parse_goto("0:01,5", &tm), Ok(3.0));
        assert_eq!(parse_goto("3s", &tm), Ok(6.0));
        assert_eq!(parse_goto("1.5 S", &tm), Ok(3.0));
        assert_eq!(parse_goto("0:00:02", &tm), Ok(4.0));
        for bad in [
            "", "0", "x", "2..3", "1:75", "1:2:3:4", "2.1.960", "-3s", "1:",
        ] {
            assert!(parse_goto(bad, &tm).is_err(), "{bad}");
        }
        // Free time: times only.
        assert_eq!(parse_goto("1:00", &free()), Ok(60.0));
        assert!(parse_goto("17", &free()).unwrap_err().contains("free time"));
        // A ramp: a time lands where the map says.
        let r = map(&[(0.0, 60.0, true), (8.0, 120.0, false)], &[(0.0, 4, 4)]);
        let b = parse_goto("0:05", &r).unwrap();
        assert!((r.beat_to_secs(b) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn time_row_ticks_sit_at_their_seconds_across_a_ramp() {
        // 60 BPM gliding to 180 BPM over 16 beats, then steady.
        let tm = map(&[(0.0, 60.0, true), (16.0, 180.0, false)], &[(0.0, 4, 4)]);
        let (b0, b1, w) = (0.0, 32.0, 1600.0);
        let ticks = time_ticks(&tm, b0, b1, w, 56.0);
        assert!(!ticks.is_empty());
        let x = |beat: f64| (beat - b0) / (b1 - b0) * w;
        let labels: Vec<&Tick> = ticks.iter().filter(|t| t.label.is_some()).collect();
        assert!(labels.len() >= 3);
        for t in &ticks {
            // Each tick is drawn where its second falls (within a pixel).
            let exact = x(tm.secs_to_beat(t.secs));
            assert!((x(t.beat) - exact).abs() < 1.0);
            assert!((tm.beat_to_secs(t.beat) - t.secs).abs() < 1e-6);
        }
        // Labels never crowd, even where the tempo is fastest.
        for pair in labels.windows(2) {
            assert!(x(pair[1].beat) - x(pair[0].beat) >= 56.0 - 1e-6, "{pair:?}");
        }
        // The labels read their seconds.
        assert_eq!(labels[0].label.as_deref(), Some("0:00"));
        assert_eq!(time_label(65.0, 5.0), "1:05");
        assert_eq!(time_label(65.5, 0.5), "1:05.5");
        assert_eq!(time_label(0.25, 0.25), "0:00.25");
        assert_eq!(time_label(1.2, 0.1), "0:01.2");
        // Nothing before the song.
        assert!(time_ticks(&tm, -8.0, 4.0, 400.0, 56.0)
            .iter()
            .all(|t| t.secs >= 0.0));
        // Zoomed far out: minutes.
        let far = time_ticks(
            &map(&[(0.0, 120.0, false)], &[(0.0, 4, 4)]),
            0.0,
            4000.0,
            1000.0,
            56.0,
        );
        assert!(far
            .iter()
            .filter(|t| t.label.is_some())
            .all(|t| t.secs % 60.0 == 0.0));
    }

    #[test]
    fn hover_info_names_bar_time_tempo_and_signature() {
        let tm = map(
            &[(0.0, 120.0, false), (8.0, 90.0, false)],
            &[(0.0, 4, 4), (8.0, 7, 8)],
        );
        assert_eq!(
            pos_info(&tm, 4.0),
            "BAR 2.1.000  ·  0:02.000  ·  120 BPM  ·  4/4"
        );
        let s = pos_info(&tm, 9.0);
        assert!(
            s.contains("90 BPM") && s.contains("7/8") && s.starts_with("BAR 3."),
            "{s}"
        );
        let r = map(&[(0.0, 60.0, true), (8.0, 120.0, false)], &[(0.0, 4, 4)]);
        assert!(pos_info(&r, 2.0).contains("(ramp)"));
        assert!(pos_info(&free(), 2.0).contains("free time"));
    }

    #[test]
    fn hints_come_once_each_in_order() {
        let mut seen = Vec::new();
        let mut shown = Vec::new();
        while let Some((id, text)) = next_hint(&seen) {
            assert!(!text.is_empty());
            shown.push(id);
            seen.push(id.to_string());
        }
        assert_eq!(shown.len(), HINTS.len());
        assert_eq!(next_hint(&seen), None);
    }
}
