//! Reports for each deliverable, as plain text, as a self-contained HTML
//! page and (0.15) as a PDF with each track's loudness over time: the
//! measurements per track or side, every check, the notes, the file list
//! with sizes and MD5 checksums.
use crate::analysis::Analysis;
use crate::checks::{worst, Check, Level};

#[derive(Clone, Debug, Default)]
pub struct FileEntry {
    pub name: String,
    pub bytes: u64,
    pub md5: String,
    /// "WAV 24-bit 48 kHz", "FLAC 24-bit", "MP3 V0", ...
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub name: String,
    pub start: f64,
    pub seconds: f64,
    pub a: Analysis,
}

/// One track's problem spots in its mix and the fixes made (0.60).
#[derive(Clone, Debug, Default)]
pub struct SpotRow {
    pub track: String,
    pub spots: Vec<crate::spots::Spot>,
    pub fixed: Vec<crate::spots::SpotFix>,
}

impl SpotRow {
    /// The lines under the track's name: each spot with its suggestion,
    /// then each fix made.
    pub fn lines(&self) -> Vec<(bool, String)> {
        let mut v = Vec::new();
        for s in &self.spots {
            v.push((false, s.line()));
            let done = self.fixed.iter().any(|f| f.covers(s));
            v.push((
                true,
                if done {
                    "Fixed here (the fix is listed below)".to_string()
                } else {
                    format!("Suggested: {}", s.advice())
                },
            ));
        }
        for f in &self.fixed {
            v.push((false, format!("Fix made: {}", f.line())));
        }
        v
    }
}

/// A check's places as lines, with the track when the check is about
/// more than one ("1:01.2 to 1:04.8: correlation down to -0.96, track 2
/// at 0:12.3").
pub fn where_lines(c: &Check) -> Vec<String> {
    c.at.iter()
        .map(|s| match s.in_track() {
            Some((t, a, _)) if a != s.start => {
                format!(
                    "{}, track {} at {}",
                    s.line(),
                    t + 1,
                    crate::checks::clock(a)
                )
            }
            _ => s.line(),
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// "Digital", "CD", "Vinyl", "Tape".
    pub kind: String,
    pub album: String,
    pub artist: String,
    pub created: String,
    pub preset: String,
    /// Key settings as (name, value).
    pub settings: Vec<(String, String)>,
    pub rows: Vec<Row>,
    pub checks: Vec<Check>,
    pub notes: Vec<String>,
    pub files: Vec<FileEntry>,
    /// 0.60: the problem spots of each track's mix.
    pub spots: Vec<SpotRow>,
}

fn mmss(s: f64) -> String {
    let t = s.max(0.0);
    format!(
        "{}:{:02}.{:01}",
        (t / 60.0) as u32,
        (t % 60.0) as u32,
        ((t * 10.0) % 10.0) as u32
    )
}

fn db(v: f32) -> String {
    if v <= -100.0 || !v.is_finite() {
        "-inf".into()
    } else {
        format!("{v:.1}")
    }
}

impl Report {
    pub fn verdict(&self) -> Level {
        worst(&self.checks)
    }

    pub fn text(&self) -> String {
        let mut o = String::new();
        o.push_str(&format!(
            "NIRUMASTERLAB {} report: {}\n",
            self.kind,
            if self.album.is_empty() {
                "Untitled"
            } else {
                &self.album
            }
        ));
        if !self.artist.is_empty() {
            o.push_str(&format!("Artist: {}\n", self.artist));
        }
        o.push_str(&format!(
            "Made: {}   NIRUMASTERLAB {}\n",
            self.created,
            env!("CARGO_PKG_VERSION")
        ));
        if !self.preset.is_empty() {
            o.push_str(&format!("Preset: {}\n", self.preset));
        }
        o.push_str(&format!("Verdict: {}\n\n", self.verdict().word()));
        if !self.settings.is_empty() {
            o.push_str("SETTINGS\n");
            for (k, v) in &self.settings {
                o.push_str(&format!("  {k:<22} {v}\n"));
            }
            o.push('\n');
        }
        if !self.rows.is_empty() {
            o.push_str("MEASUREMENTS\n");
            o.push_str(&format!(
                "  {:<28} {:>8} {:>8} {:>7} {:>6} {:>7} {:>6} {:>6} {:>6} {:>6}\n",
                "", "start", "length", "LUFS", "LRA", "TP", "PLR", "DR", "corr", "low"
            ));
            for r in &self.rows {
                let mut name = r.name.clone();
                if name.chars().count() > 28 {
                    name = name.chars().take(27).collect::<String>() + ".";
                }
                o.push_str(&format!(
                    "  {:<28} {:>8} {:>8} {:>7} {:>6.1} {:>7} {:>6.1} {:>6.1} {:>6.2} {:>6.2}\n",
                    name,
                    mmss(r.start),
                    mmss(r.seconds),
                    db(r.a.integrated),
                    r.a.lra,
                    db(r.a.true_peak),
                    r.a.plr,
                    r.a.dr,
                    r.a.correlation,
                    r.a.low_correlation
                ));
            }
            o.push_str("  LUFS integrated (BS.1770-4), LRA (EBU Tech 3342), TP true peak dBTP (4x), PLR peak to loudness,\n  DR a DR-style crest figure (not the official meter), corr L/R correlation, low correlation below 150 Hz.\n\n");
        }
        o.push_str("CHECKS\n");
        for c in &self.checks {
            o.push_str(&format!("  [{}] {}\n", c.level.word(), c.message));
            for w in where_lines(c) {
                o.push_str(&format!("         at {w}\n"));
            }
        }
        if !self.spots.is_empty() {
            o.push_str("\nPROBLEM SPOTS (IN THE MIXES)\n");
            for row in &self.spots {
                o.push_str(&format!("  {}\n", row.track));
                if row.spots.is_empty() {
                    o.push_str("    none left\n");
                }
                for (sub, l) in row.lines() {
                    o.push_str(&format!("    {}{l}\n", if sub { "  " } else { "" }));
                }
            }
        }
        if !self.notes.is_empty() {
            o.push_str("\nNOTES\n");
            for n in &self.notes {
                o.push_str(&format!("  {n}\n"));
            }
        }
        if !self.files.is_empty() {
            o.push_str("\nFILES (MD5)\n");
            for f in &self.files {
                o.push_str(&format!(
                    "  {}  {}  ({}, {} bytes)\n",
                    f.md5, f.name, f.detail, f.bytes
                ));
            }
        }
        o
    }

    pub fn html(&self) -> String {
        fn esc(s: &str) -> String {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        }
        let mut o = String::new();
        o.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">");
        o.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
        o.push_str(&format!(
            "<title>{} report: {}</title>",
            esc(&self.kind),
            esc(&self.album)
        ));
        o.push_str(
            "<style>
:root{--bg:#f6f4ef;--fg:#1d1b18;--mute:#6b665c;--line:#d8d2c4;--pass:#2f7a3b;--warn:#a26400;--fail:#b3261e;--info:#3b5f8a}
@media (prefers-color-scheme:dark){:root{--bg:#141311;--fg:#ebe6db;--mute:#9b948a;--line:#34312b;--pass:#6fc27c;--warn:#e0a640;--fail:#ef6b60;--info:#82a8d6}}
body{background:var(--bg);color:var(--fg);font:15px/1.45 system-ui,sans-serif;max-width:1100px;margin:24px auto;padding:0 16px}
h1{font-size:22px;margin:0 0 4px}h2{font-size:16px;margin:28px 0 8px;letter-spacing:.06em;text-transform:uppercase;color:var(--mute)}
.meta{color:var(--mute)}table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}
th,td{padding:5px 8px;border-bottom:1px solid var(--line);text-align:right}th:first-child,td:first-child{text-align:left}
.wrap{overflow-x:auto}.tag{font-weight:600;font-size:12px;padding:1px 6px;border-radius:4px;border:1px solid currentColor}
.PASS{color:var(--pass)}.WARN{color:var(--warn)}.FAIL{color:var(--fail)}.INFO{color:var(--info)}
code{font-size:12px}li{margin:3px 0}ul.at{margin:2px 0;color:var(--mute);font-size:13px}h3{font-size:14px;margin:14px 0 4px}@media print{body{margin:0}}
</style></head><body>",
        );
        o.push_str(&format!(
            "<h1>{} report: {}</h1>",
            esc(&self.kind),
            esc(if self.album.is_empty() {
                "Untitled"
            } else {
                &self.album
            })
        ));
        o.push_str(&format!(
            "<div class=\"meta\">{}{} &middot; NIRUMASTERLAB {}{} &middot; verdict <span class=\"tag {v}\">{v}</span></div>",
            if self.artist.is_empty() { String::new() } else { format!("{} &middot; ", esc(&self.artist)) },
            esc(&self.created),
            env!("CARGO_PKG_VERSION"),
            if self.preset.is_empty() { String::new() } else { format!(" &middot; preset {}", esc(&self.preset)) },
            v = self.verdict().word()
        ));
        if !self.settings.is_empty() {
            o.push_str("<h2>Settings</h2><div class=\"wrap\"><table>");
            for (k, v) in &self.settings {
                o.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>", esc(k), esc(v)));
            }
            o.push_str("</table></div>");
        }
        if !self.rows.is_empty() {
            o.push_str("<h2>Measurements</h2><div class=\"wrap\"><table><tr><th></th><th>Start</th><th>Length</th><th>LUFS</th><th>LRA</th><th>TP dBTP</th><th>PLR</th><th>DR</th><th>Max S</th><th>Corr</th><th>Low corr</th></tr>");
            for r in &self.rows {
                o.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{:.1}</td><td>{}</td><td>{:.1}</td><td>{:.1}</td><td>{}</td><td>{:.2}</td><td>{:.2}</td></tr>",
                    esc(&r.name),
                    mmss(r.start),
                    mmss(r.seconds),
                    db(r.a.integrated),
                    r.a.lra,
                    db(r.a.true_peak),
                    r.a.plr,
                    r.a.dr,
                    db(r.a.max_short_term),
                    r.a.correlation,
                    r.a.low_correlation
                ));
            }
            o.push_str("</table></div><p class=\"meta\">LUFS: BS.1770-4 integrated. LRA: EBU Tech 3342. TP: 4x true peak. PLR: true peak minus loudness. DR: a DR-style crest figure, not the official meter.</p>");
        }
        o.push_str("<h2>Checks</h2><ul>");
        for c in &self.checks {
            let w = c.level.word();
            o.push_str(&format!(
                "<li><span class=\"tag {w}\">{w}</span> {}",
                esc(&c.message)
            ));
            let at = where_lines(c);
            if !at.is_empty() {
                o.push_str("<ul class=\"at\">");
                for l in at {
                    o.push_str(&format!("<li>at {}</li>", esc(&l)));
                }
                o.push_str("</ul>");
            }
            o.push_str("</li>");
        }
        o.push_str("</ul>");
        if !self.spots.is_empty() {
            o.push_str("<h2>Problem spots (in the mixes)</h2>");
            for row in &self.spots {
                o.push_str(&format!("<h3>{}</h3><ul>", esc(&row.track)));
                if row.spots.is_empty() {
                    o.push_str("<li class=\"meta\">none left</li>");
                }
                for (sub, l) in row.lines() {
                    if sub {
                        o.push_str(&format!("<li class=\"meta\">{}</li>", esc(&l)));
                    } else {
                        o.push_str(&format!("<li>{}</li>", esc(&l)));
                    }
                }
                o.push_str("</ul>");
            }
        }
        if !self.notes.is_empty() {
            o.push_str("<h2>Notes</h2><ul>");
            for n in &self.notes {
                o.push_str(&format!("<li>{}</li>", esc(n)));
            }
            o.push_str("</ul>");
        }
        if !self.files.is_empty() {
            o.push_str("<h2>Files</h2><div class=\"wrap\"><table><tr><th>File</th><th>Format</th><th>Bytes</th><th>MD5</th></tr>");
            for f in &self.files {
                o.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>",
                    esc(&f.name),
                    esc(&f.detail),
                    f.bytes,
                    f.md5
                ));
            }
            o.push_str("</table></div>");
        }
        o.push_str("</body></html>\n");
        o
    }

    /// The report as a PDF (our own writer, A4): the same contents as
    /// the text, plus each track's short-term loudness over time against
    /// its integrated loudness, with its range.
    pub fn pdf(&self) -> Vec<u8> {
        self.pdf_made(true)
    }

    /// The PDF, its streams compressed or plain (tests read the text).
    fn pdf_made(&self, compress: bool) -> Vec<u8> {
        use crate::pdf::{Align, Column, Font, Layout};
        let album = if self.album.is_empty() {
            "Untitled"
        } else {
            &self.album
        };
        let mut l = Layout::new(&format!("NIRUMASTERLAB {} report: {album}", self.kind));
        l.pdf.compress(compress);
        l.pdf.set_info(
            &format!("{} report: {album}", self.kind),
            &self.artist,
            "NIRUMASTERLAB deliverable report",
            &self.created,
        );
        l.title(&format!("{} report: {album}", self.kind));
        let mut meta = Vec::new();
        if !self.artist.is_empty() {
            meta.push(("Artist".to_string(), self.artist.clone()));
        }
        meta.push((
            "Made".to_string(),
            format!(
                "{}, NIRUMASTERLAB {}",
                self.created,
                env!("CARGO_PKG_VERSION")
            ),
        ));
        if !self.preset.is_empty() {
            meta.push(("Preset".to_string(), self.preset.clone()));
        }
        meta.push(("Verdict".to_string(), self.verdict().word().to_string()));
        l.key_values(&meta, 90.0);
        if !self.settings.is_empty() {
            l.heading("Settings");
            l.key_values(&self.settings, 140.0);
        }
        if !self.rows.is_empty() {
            l.heading("Measurements");
            let cols = [
                Column::new("", 130.0, Align::Left),
                Column::new("Start", 42.0, Align::Right),
                Column::new("Length", 42.0, Align::Right),
                Column::new("LUFS", 36.0, Align::Right),
                Column::new("LRA", 32.0, Align::Right),
                Column::new("TP", 36.0, Align::Right),
                Column::new("PLR", 32.0, Align::Right),
                Column::new("DR", 30.0, Align::Right),
                Column::new("Max S", 36.0, Align::Right),
                Column::new("Corr", 34.0, Align::Right),
                Column::new("Low", 34.0, Align::Right),
            ];
            let rows: Vec<Vec<String>> = self
                .rows
                .iter()
                .map(|r| {
                    vec![
                        r.name.clone(),
                        mmss(r.start),
                        mmss(r.seconds),
                        db(r.a.integrated),
                        format!("{:.1}", r.a.lra),
                        db(r.a.true_peak),
                        format!("{:.1}", r.a.plr),
                        format!("{:.1}", r.a.dr),
                        db(r.a.max_short_term),
                        format!("{:.2}", r.a.correlation),
                        format!("{:.2}", r.a.low_correlation),
                    ]
                })
                .collect();
            l.table(&cols, &rows);
            l.paragraph(
                "LUFS: BS.1770-4 integrated. LRA: EBU Tech 3342. TP: 4x true peak. PLR: true peak minus loudness. DR: a DR-style crest figure, not the official meter.",
                Font::Helvetica,
                7.5,
            );
            if self.rows.iter().any(|r| r.a.short_term_curve.len() >= 2) {
                l.heading("Loudness over time");
                l.paragraph(
                    "Short-term loudness (3 s) each second; the line across is the integrated loudness, the shaded band the loudness range (10th to 95th percentile).",
                    Font::Helvetica,
                    8.0,
                );
                for r in &self.rows {
                    lane(&mut l, r);
                }
            }
        }
        l.heading("Checks");
        for c in &self.checks {
            l.paragraph(
                &format!("[{}] {}", c.level.word(), c.message),
                Font::Helvetica,
                9.0,
            );
            for w in where_lines(c) {
                l.paragraph(&format!("      at {w}"), Font::Helvetica, 8.0);
            }
        }
        if !self.spots.is_empty() {
            l.heading("Problem spots (in the mixes)");
            for row in &self.spots {
                l.paragraph(&row.track, Font::HelveticaBold, 9.0);
                if row.spots.is_empty() {
                    l.paragraph("   none left", Font::Helvetica, 8.5);
                }
                for (sub, line) in row.lines() {
                    let (pad, size) = if sub { ("      ", 8.0) } else { ("   ", 8.5) };
                    l.paragraph(&format!("{pad}{line}"), Font::Helvetica, size);
                }
            }
        }
        if !self.notes.is_empty() {
            l.heading("Notes");
            for n in &self.notes {
                l.paragraph(n, Font::Helvetica, 9.0);
            }
        }
        if !self.files.is_empty() {
            l.heading("Files");
            let cols = [
                Column::new("File", 170.0, Align::Left),
                Column::new("Format", 90.0, Align::Left),
                Column::new("Bytes", 60.0, Align::Right),
                Column::new("MD5", 175.0, Align::Left).mono(),
            ];
            let rows: Vec<Vec<String>> = self
                .files
                .iter()
                .map(|f| {
                    vec![
                        f.name.clone(),
                        f.detail.clone(),
                        f.bytes.to_string(),
                        f.md5.clone(),
                    ]
                })
                .collect();
            l.table(&cols, &rows);
        }
        l.finish()
    }

    /// Write `<stem>.txt` and `<stem>.html` into `dir` (a report beside
    /// the deliverable's own, such as "ADM check").
    pub fn write_as(&self, dir: &std::path::Path, stem: &str) -> std::io::Result<()> {
        std::fs::write(dir.join(format!("{stem}.txt")), self.text())?;
        std::fs::write(dir.join(format!("{stem}.html")), self.html())?;
        std::fs::write(dir.join(format!("{stem}.pdf")), self.pdf())
    }

    /// Write `Report.txt`, `Report.html` and `checksums.md5` into `dir`.
    pub fn write(&self, dir: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(dir.join("Report.txt"), self.text())?;
        std::fs::write(dir.join("Report.html"), self.html())?;
        std::fs::write(dir.join("Report.pdf"), self.pdf())?;
        let mut sums = String::new();
        for f in &self.files {
            sums.push_str(&format!("{}  {}\n", f.md5, f.name));
        }
        std::fs::write(dir.join("checksums.md5"), sums)
    }
}

/// One track's short-term loudness lane in the PDF.
fn lane(l: &mut crate::pdf::Layout, r: &Row) {
    use crate::pdf::{Align, Font};
    let st = &r.a.short_term_curve;
    if st.len() < 2 {
        return;
    }
    let h = 54.0;
    l.need(h + 22.0);
    l.space(12.0);
    let m = l.margin;
    let w = l.width();
    let y0 = l.y();
    let lra = crate::loudhist::lra(st, r.a.integrated);
    l.pdf.text(
        m,
        y0,
        Font::HelveticaBold,
        8.5,
        &format!(
            "{}: {} LUFS, LRA {:.1} LU, PLR {:.1} dB",
            r.name,
            db(r.a.integrated),
            lra,
            r.a.plr
        ),
        Align::Left,
    );
    let gx = m + 30.0;
    let gw = w - 30.0;
    let top = y0 - 6.0;
    let bottom = top - h;
    let finite: Vec<f32> = st
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > -70.0)
        .collect();
    let hi = finite
        .iter()
        .copied()
        .fold(-70.0f32, f32::max)
        .max(r.a.integrated)
        .ceil()
        + 1.0;
    let lo = hi - 24.0;
    let fy = |v: f32| bottom + h * ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    let g = crate::loudhist::gated(st, r.a.integrated);
    if let (Some(a), Some(b)) = (
        crate::loudhist::percentile(&g, 10.0),
        crate::loudhist::percentile(&g, 95.0),
    ) {
        l.pdf.rect(gx, fy(a), gw, (fy(b) - fy(a)).max(0.5), 0.9);
    }
    l.pdf.line(gx, bottom, gx + gw, bottom, 0.4, 0.6);
    l.pdf.line(gx, top, gx + gw, top, 0.4, 0.8);
    for v in [hi - 6.0, hi - 12.0, hi - 18.0] {
        l.pdf.text(
            gx - 4.0,
            fy(v) - 2.5,
            Font::Helvetica,
            6.5,
            &format!("{v:.0}"),
            Align::Right,
        );
        l.pdf.line(gx, fy(v), gx + gw, fy(v), 0.2, 0.85);
    }
    if r.a.integrated.is_finite() {
        l.pdf.line(
            gx,
            fy(r.a.integrated),
            gx + gw,
            fy(r.a.integrated),
            0.6,
            0.45,
        );
    }
    let n = st.len();
    let fx = |i: usize| gx + gw * i as f32 / (n - 1) as f32;
    for i in 1..n {
        let (a, b) = (st[i - 1], st[i]);
        if a.is_finite() && b.is_finite() && a > -70.0 && b > -70.0 {
            l.pdf.line(fx(i - 1), fy(a), fx(i), fy(b), 0.9, 0.0);
        }
    }
    l.pdf.text(
        gx + gw,
        bottom - 8.0,
        Font::Helvetica,
        6.5,
        &mmss(r.seconds),
        Align::Right,
    );
    l.space(h + 14.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_html_hold_everything() {
        let r = Report {
            kind: "Digital".into(),
            album: "Grave <Earth> & Ash".into(),
            artist: "Nobody".into(),
            created: "2026-12-01 12:00".into(),
            preset: "Doom Weight".into(),
            settings: vec![("Loudness".into(), "-14.0 LUFS".into())],
            rows: vec![Row {
                name: "Procession".into(),
                start: 0.0,
                seconds: 421.5,
                a: Analysis {
                    integrated: -14.02,
                    true_peak: -1.04,
                    ..Default::default()
                },
            }],
            checks: vec![
                Check::pass("tp.ceiling", "fine"),
                Check::warn("loudness.target", "off a bit"),
            ],
            notes: vec!["Spotify: played as it is".into()],
            files: vec![FileEntry {
                name: "01 Procession.wav".into(),
                bytes: 1234,
                md5: "d41d8cd98f00b204e9800998ecf8427e".into(),
                detail: "WAV 24-bit 48 kHz".into(),
            }],
            spots: Vec::new(),
        };
        assert_eq!(r.verdict(), Level::Warn);
        let t = r.text();
        for want in [
            "Verdict: WARN",
            "Procession",
            "7:01.5",
            "-14.0",
            "[WARN] off a bit",
            "d41d8cd98f00b204e9800998ecf8427e  01 Procession.wav",
        ] {
            assert!(t.contains(want), "{want} in\n{t}");
        }
        let h = r.html();
        assert!(h.contains("Grave &lt;Earth&gt; &amp; Ash"));
        assert!(h.contains("class=\"tag WARN\""));
        assert!(h.starts_with("<!doctype html>"));
    }

    #[test]
    fn reports_say_where_and_list_problem_spots() {
        use crate::checks::Span;
        use crate::spots::{FixKind, Spot, SpotFix, SpotKind};
        let mut s1 = Span::new(
            61.2,
            64.8,
            -0.96,
            "correlation down to -0.96 (out of phase)",
        );
        s1.track = Some((1, 49.0));
        let r = Report {
            kind: "Vinyl".into(),
            album: "Side B".into(),
            checks: vec![Check::warn(
                "vinyl.phase",
                "Side B: out of phase moments (correlation down to -0.96); vertical groove motion",
            )
            .at(vec![s1])],
            spots: vec![SpotRow {
                track: "Blood for the Countess".into(),
                spots: vec![Spot {
                    kind: SpotKind::Boom,
                    start: 72.0,
                    end: 91.4,
                    value: 4.2,
                    lows: false,
                    score: 1.0,
                }],
                fixed: vec![SpotFix {
                    kind: FixKind::Lows,
                    start: 71.75,
                    end: 91.65,
                    amount: 4.2,
                }],
            }],
            ..Default::default()
        };
        let t = r.text();
        for want in [
            "at 1:01.2 to 1:04.8: correlation down to -0.96 (out of phase), track 2 at 0:12.2",
            "PROBLEM SPOTS (IN THE MIXES)",
            "Blood for the Countess",
            "1:12.0 to 1:31.4: The lows (60 to 250 Hz) pile up: 4.2 dB",
            "Fixed here",
            "Fix made: Tame lows -4.2 dB here, 1:11.8 to 1:31.7",
        ] {
            assert!(t.contains(want), "{want} in\n{t}");
        }
        let h = r.html();
        assert!(h.contains("<li>at 1:01.2 to 1:04.8: correlation down to -0.96"));
        assert!(h.contains("Problem spots (in the mixes)"));
        let p = String::from_utf8_lossy(&r.pdf_made(false)).to_string();
        assert!(p.contains("1:01.2 to 1:04.8"), "the PDF has the times");
        assert!(p.contains("Problem spots"));
    }

    #[test]
    fn the_pdf_holds_the_report_and_the_loudness_lanes() {
        let mut a = Analysis {
            integrated: -12.0,
            true_peak: -1.0,
            plr: 11.0,
            ..Default::default()
        };
        a.short_term_curve = (0..200)
            .map(|i| -14.0 + 4.0 * ((i as f32) / 20.0).sin())
            .collect();
        let r = Report {
            kind: "Digital".into(),
            album: "Åska".into(),
            created: "2026-12-05 12:00".into(),
            rows: (0..30)
                .map(|k| Row {
                    name: format!("Track {k}"),
                    start: k as f64 * 200.0,
                    seconds: 200.0,
                    a: a.clone(),
                })
                .collect(),
            checks: vec![Check::pass("tp.ceiling", "fine")],
            files: vec![FileEntry {
                name: "01.wav".into(),
                bytes: 1,
                md5: "d41d8cd98f00b204e9800998ecf8427e".into(),
                detail: "WAV".into(),
            }],
            ..Default::default()
        };
        let mut pdf = r.clone();
        let b = pdf.pdf();
        assert!(b.starts_with(b"%PDF-1.4"));
        assert!(b.ends_with(b"%%EOF\n"));
        // Thirty lanes take several pages.
        let pages = String::from_utf8_lossy(&b).matches("/Type /Page ").count();
        assert!(pages >= 3, "{pages} pages");
        // Without a curve there is no lane section, and the report is
        // still made.
        pdf.rows
            .iter_mut()
            .for_each(|r| r.a.short_term_curve.clear());
        assert!(pdf.pdf().len() < b.len());
        let d = std::env::temp_dir().join(format!("nmlab-report-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        r.write(&d).unwrap();
        assert!(d.join("Report.pdf").exists());
        r.write_as(&d, "ADM check").unwrap();
        assert!(d.join("ADM check.pdf").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
