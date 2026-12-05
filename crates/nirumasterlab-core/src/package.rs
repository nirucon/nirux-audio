//! A listening package for clients and plants: a folder with the album's
//! tracks (FLAC or Opus) and their MD5 checksums, a static HTML player
//! that works offline (one file, no external address of any kind: no
//! fonts, scripts or pictures from the net), the PQ list, the CD-Text and
//! ISRC codes, and the loudness of every track, with the deliverable
//! report beside it.
//!
//! The audio files are made by the caller (from the last render, with the
//! existing exporters); this module writes the page and the checksums.
use crate::report::FileEntry;

/// One track of the package.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackTrack {
    pub number: usize,
    pub title: String,
    pub performer: String,
    pub isrc: String,
    /// The audio file's name in the package folder.
    pub file: String,
    pub md5: String,
    pub bytes: u64,
    pub seconds: f64,
    /// Where the track starts on the CD (index 1, seconds) and its pregap.
    pub cd_start: f64,
    pub pregap: f64,
    pub lufs: f32,
    pub true_peak: f32,
    pub lra: f32,
    pub plr: f32,
}

/// The album's details.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackInfo {
    pub title: String,
    pub artist: String,
    pub upc: String,
    pub catalog: String,
    pub label: String,
    pub created: String,
    /// "FLAC 24-bit 48 kHz", "Opus 160 kbit/s".
    pub format: String,
    /// Reports beside the page (relative file names), shown as links.
    pub reports: Vec<String>,
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// A file name as a relative URL (only the characters that must be
/// escaped in a path; never a scheme, never an absolute path).
pub fn href(name: &str) -> String {
    let mut o = String::new();
    for b in name.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char)
            }
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// "m:ss".
fn mmss(s: f64) -> String {
    let s = s.max(0.0);
    format!("{}:{:02}", (s / 60.0) as u64, (s % 60.0) as u64)
}

/// Minutes, seconds and CD frames, "mm:ss:ff".
fn msf(s: f64) -> String {
    let f = (s.max(0.0) * 75.0).round() as u64;
    format!("{:02}:{:02}:{:02}", f / 4500, (f / 75) % 60, f % 75)
}

fn lufs(v: f32) -> String {
    if v.is_finite() && v > -70.0 {
        format!("{v:.1}")
    } else {
        "--".into()
    }
}

/// The player page.
pub fn html(info: &PackInfo, tracks: &[PackTrack]) -> String {
    let mut o = String::new();
    let title = if info.title.is_empty() {
        "Untitled"
    } else {
        &info.title
    };
    o.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">");
    o.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
    o.push_str(&format!("<title>{}</title>", esc(title)));
    o.push_str(
        "<style>
:root{--bg:#f6f4ef;--fg:#1d1b18;--mute:#6b665c;--line:#d8d2c4;--acc:#a26400;--row:#ece8de}
@media (prefers-color-scheme:dark){:root{--bg:#141311;--fg:#ebe6db;--mute:#9b948a;--line:#34312b;--acc:#e0a640;--row:#1e1c19}}
*{box-sizing:border-box}body{background:var(--bg);color:var(--fg);font:15px/1.45 system-ui,sans-serif;max-width:1000px;margin:24px auto;padding:0 16px}
h1{font-size:24px;margin:0}h2{font-size:14px;margin:28px 0 8px;letter-spacing:.08em;text-transform:uppercase;color:var(--mute)}
.meta{color:var(--mute)}table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}
th,td{padding:5px 8px;border-bottom:1px solid var(--line);text-align:left}td.n,th.n{text-align:right}
.wrap{overflow-x:auto}code{font-size:12px}
#player{position:sticky;top:0;background:var(--bg);padding:10px 0;border-bottom:1px solid var(--line);z-index:1}
#now{font-weight:600}audio{width:100%;margin-top:6px}
.trk{cursor:pointer}.trk:hover{background:var(--row)}.trk.on{color:var(--acc);font-weight:600}
button{font:inherit;padding:4px 12px;border:1px solid var(--line);background:var(--row);color:var(--fg);border-radius:4px;cursor:pointer}
</style></head><body>",
    );
    o.push_str(&format!("<h1>{}</h1>", esc(title)));
    let mut meta = Vec::new();
    if !info.artist.is_empty() {
        meta.push(esc(&info.artist));
    }
    if !info.label.is_empty() {
        meta.push(esc(&info.label));
    }
    if !info.catalog.is_empty() {
        meta.push(format!("cat. {}", esc(&info.catalog)));
    }
    if !info.format.is_empty() {
        meta.push(esc(&info.format));
    }
    meta.push(format!(
        "NIRUMASTERLAB {}, {}",
        env!("CARGO_PKG_VERSION"),
        esc(&info.created)
    ));
    o.push_str(&format!(
        "<div class=\"meta\">{}</div>",
        meta.join(" &middot; ")
    ));
    // The player.
    o.push_str("<div id=\"player\"><button id=\"prev\" type=\"button\">Previous</button> <button id=\"next\" type=\"button\">Next</button> <span id=\"now\"></span><audio id=\"audio\" controls preload=\"none\"></audio></div>");
    o.push_str("<h2>Tracks</h2><div class=\"wrap\"><table><tr><th class=\"n\">#</th><th>Title</th><th class=\"n\">Length</th><th class=\"n\">LUFS</th><th class=\"n\">True peak</th><th>File</th></tr>");
    for (k, t) in tracks.iter().enumerate() {
        o.push_str(&format!(
            "<tr class=\"trk\" data-k=\"{k}\" data-src=\"{}\"><td class=\"n\">{}</td><td>{}{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td class=\"n\">{:+.1}</td><td><a href=\"{}\">{}</a></td></tr>",
            href(&t.file),
            t.number,
            esc(&t.title),
            if t.performer.is_empty() { String::new() } else { format!(" <span class=\"meta\">{}</span>", esc(&t.performer)) },
            mmss(t.seconds),
            lufs(t.lufs),
            t.true_peak,
            href(&t.file),
            esc(&t.file)
        ));
    }
    o.push_str("</table></div>");
    // Loudness.
    o.push_str("<h2>Loudness</h2><div class=\"wrap\"><table><tr><th class=\"n\">#</th><th>Title</th><th class=\"n\">Integrated LUFS</th><th class=\"n\">LRA LU</th><th class=\"n\">True peak dBTP</th><th class=\"n\">PLR dB</th></tr>");
    for t in tracks {
        o.push_str(&format!(
            "<tr><td class=\"n\">{}</td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{:.1}</td><td class=\"n\">{:+.2}</td><td class=\"n\">{:.1}</td></tr>",
            t.number,
            esc(&t.title),
            lufs(t.lufs),
            t.lra,
            t.true_peak,
            t.plr
        ));
    }
    o.push_str("</table></div><p class=\"meta\">BS.1770-4 integrated loudness, EBU Tech 3342 loudness range, 4x true peak, PLR peak to loudness ratio.</p>");
    // PQ, ISRC, CD-Text.
    o.push_str("<h2>PQ list, ISRC and CD-Text</h2><div class=\"wrap\"><table><tr><th class=\"n\">#</th><th class=\"n\">Start (index 1)</th><th class=\"n\">Pregap</th><th class=\"n\">Length</th><th>ISRC</th><th>CD-Text title</th><th>CD-Text performer</th></tr>");
    for t in tracks {
        o.push_str(&format!(
            "<tr><td class=\"n\">{}</td><td class=\"n\"><code>{}</code></td><td class=\"n\"><code>{}</code></td><td class=\"n\"><code>{}</code></td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
            t.number,
            msf(t.cd_start),
            msf(t.pregap),
            msf(t.seconds),
            esc(&t.isrc),
            esc(&t.title),
            esc(&t.performer)
        ));
    }
    o.push_str("</table></div>");
    o.push_str(&format!(
        "<p>CD-Text album: {} &middot; performer: {}{}</p>",
        esc(title),
        esc(&info.artist),
        if info.upc.is_empty() {
            String::new()
        } else {
            format!(" &middot; UPC/EAN <code>{}</code>", esc(&info.upc))
        }
    ));
    // Files and reports.
    o.push_str("<h2>Files (MD5)</h2><div class=\"wrap\"><table><tr><th>File</th><th class=\"n\">Bytes</th><th>MD5</th></tr>");
    for t in tracks {
        o.push_str(&format!(
            "<tr><td><a href=\"{}\">{}</a></td><td class=\"n\">{}</td><td><code>{}</code></td></tr>",
            href(&t.file),
            esc(&t.file),
            t.bytes,
            esc(&t.md5)
        ));
    }
    o.push_str("</table></div><p class=\"meta\">The same sums are in <a href=\"checksums.md5\">checksums.md5</a> (md5sum -c checksums.md5).</p>");
    if !info.reports.is_empty() {
        o.push_str("<h2>Reports</h2><ul>");
        for r in &info.reports {
            o.push_str(&format!("<li><a href=\"{}\">{}</a></li>", href(r), esc(r)));
        }
        o.push_str("</ul>");
    }
    o.push_str(
        "<script>
(function(){
var rows=[].slice.call(document.querySelectorAll('.trk'));
var a=document.getElementById('audio'),now=document.getElementById('now'),cur=-1;
function play(k){if(k<0||k>=rows.length)return;cur=k;
rows.forEach(function(r,i){r.classList.toggle('on',i===k);});
a.src=rows[k].getAttribute('data-src');
now.textContent=rows[k].cells[0].textContent+'. '+rows[k].cells[1].textContent;
a.play();}
rows.forEach(function(r,i){r.addEventListener('click',function(e){if(e.target.tagName!=='A'){play(i);}});});
a.addEventListener('ended',function(){play(cur+1);});
document.getElementById('prev').addEventListener('click',function(){play(Math.max(0,cur-1));});
document.getElementById('next').addEventListener('click',function(){play(cur+1);});
document.addEventListener('keydown',function(e){if(e.key===' '&&e.target===document.body){e.preventDefault();if(cur<0){play(0);}else if(a.paused){a.play();}else{a.pause();}}});
})();
</script>",
    );
    o.push_str("</body></html>\n");
    o
}

/// `checksums.md5` for the tracks and any other files.
pub fn checksums(tracks: &[PackTrack], other: &[FileEntry]) -> String {
    let mut s = String::new();
    for t in tracks {
        s.push_str(&format!("{}  {}\n", t.md5, t.file));
    }
    for f in other {
        s.push_str(&format!("{}  {}\n", f.md5, f.name));
    }
    s
}

/// Write `index.html` and `checksums.md5` into `dir`.
pub fn write(dir: &std::path::Path, info: &PackInfo, tracks: &[PackTrack]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("index.html"), html(info, tracks)).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("checksums.md5"), checksums(tracks, &[])).map_err(|e| e.to_string())
}

/// Every address the page refers to (src, href and url(...)), for
/// checking that it needs nothing from outside.
pub fn addresses(html: &str) -> Vec<String> {
    let mut v = Vec::new();
    for key in ["src=\"", "href=\"", "url("] {
        let mut rest = html;
        while let Some(p) = rest.find(key) {
            rest = &rest[p + key.len()..];
            let end = rest.find(|c| c == '"' || c == ')').unwrap_or(rest.len());
            v.push(rest[..end].to_string());
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks() -> Vec<PackTrack> {
        vec![
            PackTrack {
                number: 1,
                title: "Åska <över> \"mossen\"".into(),
                performer: "Ödla & co".into(),
                isrc: "SEABC2600001".into(),
                file: "01 Åska över mossen.flac".into(),
                md5: "d41d8cd98f00b204e9800998ecf8427e".into(),
                bytes: 1234,
                seconds: 241.5,
                cd_start: 2.0,
                pregap: 2.0,
                lufs: -10.4,
                true_peak: -1.02,
                lra: 4.1,
                plr: 9.4,
            },
            PackTrack {
                number: 2,
                title: "Grave Earth".into(),
                file: "02 Grave Earth.flac".into(),
                md5: "0123456789abcdef0123456789abcdef".into(),
                seconds: 60.0,
                cd_start: 245.5,
                lufs: f32::NEG_INFINITY,
                ..Default::default()
            },
        ]
    }

    #[test]
    fn the_page_is_offline_and_holds_everything() {
        let info = PackInfo {
            title: "Demo <Album>".into(),
            artist: "Generated".into(),
            upc: "0123456789012".into(),
            format: "FLAC 24-bit 48 kHz".into(),
            created: "2026-12-05".into(),
            reports: vec!["Report.html".into(), "Report.pdf".into()],
            ..Default::default()
        };
        let h = html(&info, &tracks());
        assert!(h.starts_with("<!doctype html>"));
        // Nothing from outside: no scheme, no protocol-relative or
        // absolute address, no external fonts or imports.
        let lower = h.to_lowercase();
        for bad in ["http:", "https:", "ftp:", "//cdn", "@import", "url("] {
            assert!(!lower.contains(bad), "{bad}");
        }
        let addrs = addresses(&h);
        assert!(!addrs.is_empty());
        for a in &addrs {
            assert!(!a.contains(':') && !a.starts_with('/'), "{a}");
        }
        // Every track's file is linked (escaped), with its sum.
        assert!(addrs.contains(&"01%20%C3%85ska%20%C3%B6ver%20mossen.flac".to_string()));
        assert!(addrs.contains(&"Report.pdf".to_string()));
        assert!(h.contains("d41d8cd98f00b204e9800998ecf8427e"));
        // Text is escaped.
        assert!(h.contains("Demo &lt;Album&gt;"));
        assert!(h.contains("Åska &lt;över&gt; &quot;mossen&quot;"));
        // PQ, ISRC, CD-Text, loudness.
        for want in [
            "SEABC2600001",
            "00:02:00",
            "04:05:38",
            "0123456789012",
            "-10.4",
            "4.1",
            "--",
        ] {
            assert!(h.contains(want), "{want}");
        }
        let sums = checksums(&tracks(), &[]);
        assert_eq!(
            sums,
            "d41d8cd98f00b204e9800998ecf8427e  01 Åska över mossen.flac\n0123456789abcdef0123456789abcdef  02 Grave Earth.flac\n"
        );
        let d = std::env::temp_dir().join(format!("nmlab-pack-{}", std::process::id()));
        write(&d, &info, &tracks()).unwrap();
        assert!(d.join("index.html").exists() && d.join("checksums.md5").exists());
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(href("a b/c?.flac"), "a%20b%2Fc%3F.flac");
    }
}
