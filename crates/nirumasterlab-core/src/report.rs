//! Reports for each deliverable, as plain text and as a self-contained
//! HTML page (print it to PDF from a browser when a PDF is wanted): the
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
code{font-size:12px}li{margin:3px 0}@media print{body{margin:0}}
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
                "<li><span class=\"tag {w}\">{w}</span> {}</li>",
                esc(&c.message)
            ));
        }
        o.push_str("</ul>");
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

    /// Write `<stem>.txt` and `<stem>.html` into `dir` (a report beside
    /// the deliverable's own, such as "ADM check").
    pub fn write_as(&self, dir: &std::path::Path, stem: &str) -> std::io::Result<()> {
        std::fs::write(dir.join(format!("{stem}.txt")), self.text())?;
        std::fs::write(dir.join(format!("{stem}.html")), self.html())
    }

    /// Write `Report.txt`, `Report.html` and `checksums.md5` into `dir`.
    pub fn write(&self, dir: &std::path::Path) -> std::io::Result<()> {
        std::fs::write(dir.join("Report.txt"), self.text())?;
        std::fs::write(dir.join("Report.html"), self.html())?;
        let mut sums = String::new();
        for f in &self.files {
            sums.push_str(&format!("{}  {}\n", f.md5, f.name));
        }
        std::fs::write(dir.join("checksums.md5"), sums)
    }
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
}
