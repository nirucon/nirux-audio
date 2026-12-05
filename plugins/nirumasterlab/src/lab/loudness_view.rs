//! The loudness page (Report, LOUDNESS): for the track chosen in the
//! list, its short-term loudness over time against its integrated
//! loudness, the target and the streaming level; the histogram of its
//! short-term loudness (the loudness range) and of its peak to
//! short-term loudness ratio (how much punch is left, moment by moment);
//! and what every streaming platform does to the track and to the album.
//!
//! Everything comes from the masters' offline measurements.
use crate::lab::app::app;
use crate::lab::widgets::{btn, caption, find, ink, mmss, mono, txt, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::analysis::Analysis;
use nirumasterlab_core::deliver;
use nirumasterlab_core::loudhist::{self, Histogram};
use nirumasterlab_core::params::LOUDNESS;
use std::sync::atomic::{AtomicBool, Ordering};

const TOGGLE: u32 = 6200;
const ROW: u32 = 6201;
const OPEN_PDF: u32 = 6202;

static ON: AtomicBool = AtomicBool::new(false);

/// The loudness page is showing (instead of a deliverable's report).
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The LOUDNESS button on the Report page (display `id`).
pub fn draw_toggle(c: &mut Canvas, r: R, pal: &Palette, id: u32) {
    btn(
        c,
        id,
        r,
        pal,
        "LOUDNESS",
        on(),
        Act::Pick(TOGGLE, 0),
        "Each track's loudness over time, its range and the platforms",
    );
}

/// A click on the toggle or the page (display `id`'s hits).
pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32) -> bool {
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some(a) = app() else { return false };
    match find(id, x, y).map(|h| h.1) {
        Some(Act::Pick(TOGGLE, _)) => set(!on()),
        Some(Act::Pick(ROW, i)) if on() => a.select(i),
        Some(Act::Pick(OPEN_PDF, _)) => {
            let path = {
                let st = a.state();
                let Some(o) = &st.outcome else { return true };
                let k = o
                    .reports
                    .get(st.report_sel)
                    .map(|r| r.kind.clone())
                    .unwrap_or_default();
                o.folder.join(k).join("Report.pdf")
            };
            let _ = std::process::Command::new("xdg-open")
                .arg(path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
        _ => return false,
    }
    a.changed();
    true
}

/// The OPEN PDF button (beside OPEN HTML).
pub fn draw_open_pdf(c: &mut Canvas, r: R, pal: &Palette, id: u32) {
    btn(
        c,
        id,
        r,
        pal,
        "OPEN PDF",
        false,
        Act::Pick(OPEN_PDF, 0),
        "Open the PDF report (with the loudness lanes)",
    );
}

/// Words wrapped to `w` (at most `max` lines).
fn wrap(c: &mut Canvas, s: &str, size: f32, w: f32, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let next = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if c.text_width(Face::Sans, size, &next, 0.0) > w && !line.is_empty() {
            out.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = next;
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out.truncate(max);
    out
}

struct TrackInfo {
    name: String,
    a: Option<Analysis>,
    tp: Vec<f32>,
    target: f32,
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(a) = app() else { return };
    let (tracks, sel) = {
        let st = a.state();
        let n = st.project.tracks.len();
        let v: Vec<TrackInfo> = (0..n)
            .map(|i| {
                let t = &st.project.tracks[i];
                let inf = st.info(i);
                TrackInfo {
                    name: t.name(),
                    a: inf.and_then(|x| x.master.clone()),
                    tp: inf.map(|x| x.tp.as_ref().clone()).unwrap_or_default(),
                    target: shared.get(LOUDNESS) + t.offset,
                }
            })
            .collect();
        (v, st.selected)
    };
    // The track list.
    let lw = 230.0;
    caption(c, rect.x + 10.0, rect.y, pal, "TRACKS (CLICK ONE)");
    let mut y = rect.y + 14.0;
    for (i, t) in tracks.iter().enumerate() {
        if y + 17.0 > rect.bottom() - 30.0 {
            break;
        }
        let row = R::new(rect.x + 6.0, y, lw - 12.0, 16.0);
        if i == sel {
            c.rrect(row, 2.0, ink(pal), 0.15);
        }
        let name = crate::lab::widgets::fit(c, &format!("{} {}", i + 1, t.name), 9.0, row.w - 60.0);
        c.text(
            Face::Sans,
            9.0,
            row.x + 3.0,
            row.y + 1.0,
            Align::Left,
            ink(pal),
            0.95,
            &name,
        );
        let l =
            t.a.as_ref()
                .map(|x| crate::lab::widgets::lufs(Some(x.integrated)))
                .unwrap_or_else(|| "--".into());
        mono(
            c,
            row.right() - 4.0,
            row.y + 1.0,
            Align::Right,
            pal,
            0.75,
            &l,
        );
        crate::lab::widgets::hit(
            crate::lab::views::ID_REPORT,
            row,
            Act::Pick(ROW, i),
            "Show this track's loudness",
        );
        y += 17.0;
    }
    let levels: Vec<(f32, f32, f64)> = tracks
        .iter()
        .map(|t| {
            t.a.as_ref()
                .map(|x| (x.integrated, x.true_peak, x.seconds))
                .unwrap_or((f32::NEG_INFINITY, f32::NEG_INFINITY, 0.0))
        })
        .collect();
    let (al, atp) = crate::lab::codec_view::album_level(&levels);
    if al > -70.0 {
        txt(
            c,
            rect.x + 10.0,
            rect.bottom() - 26.0,
            pal,
            0.85,
            &format!("Album {al:.1} LUFS, peak {atp:+.1} dBTP"),
        );
    }
    let Some(t) = tracks.get(sel) else {
        txt(
            c,
            rect.x + lw + 10.0,
            rect.y + 20.0,
            pal,
            0.6,
            "No tracks yet.",
        );
        return;
    };
    let gx = rect.x + lw + 40.0;
    let rw = 330.0;
    let gw = rect.right() - rw - 20.0 - gx;
    let Some(an) = &t.a else {
        txt(c, gx, rect.y + 20.0, pal, 0.6, "Measuring the master...");
        return;
    };
    // Loudness over time.
    let st = &an.short_term_curve;
    let gh = ((rect.h - 60.0) * 0.55).round();
    let g = R::new(gx, rect.y + 14.0, gw, gh);
    caption(
        c,
        gx - 30.0,
        rect.y,
        pal,
        &format!(
            "SHORT-TERM LOUDNESS: TRACK {} {} ({:.1} LUFS, TARGET {:.1}, LRA {:.1} LU)",
            sel + 1,
            t.name.to_uppercase(),
            an.integrated,
            t.target,
            an.lra
        ),
    );
    c.rrect_stroke(g, 2.0, ink(pal), 0.2, 1.0);
    let finite: Vec<f32> = st
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > -70.0)
        .collect();
    let hi = finite
        .iter()
        .copied()
        .fold(t.target.max(-14.0), f32::max)
        .ceil()
        + 2.0;
    let lo = hi - 30.0;
    let fy = |v: f32| g.bottom() - g.h * ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    let mut d = (hi / 6.0).floor() * 6.0;
    while d > lo {
        c.line(g.x, fy(d), g.right(), fy(d), ink(pal), 0.07, 1.0);
        mono(
            c,
            g.x - 4.0,
            fy(d) - 6.0,
            Align::Right,
            pal,
            0.5,
            &format!("{d:.0}"),
        );
        d -= 6.0;
    }
    let secs = an.seconds.max(1.0);
    let step = [10.0, 30.0, 60.0, 120.0, 300.0]
        .into_iter()
        .find(|s| secs / s <= 10.0)
        .unwrap_or(600.0);
    let mut s = step;
    while s < secs {
        let x = g.x + g.w * (s / secs) as f32;
        c.line(x, g.y, x, g.bottom(), ink(pal), 0.05, 1.0);
        mono(c, x, g.bottom() + 3.0, Align::Center, pal, 0.5, &mmss(s));
        s += step;
    }
    // The range band, the target, the platform level, the integrated.
    let gated = loudhist::gated(st, an.integrated);
    let p10 = loudhist::percentile(&gated, 10.0);
    let p95 = loudhist::percentile(&gated, 95.0);
    if let (Some(a10), Some(a95)) = (p10, p95) {
        c.rect(
            R::new(g.x, fy(a95), g.w, (fy(a10) - fy(a95)).max(1.0)),
            pal.accent,
            0.08,
        );
    }
    let dashed = |c: &mut Canvas, v: f32, alpha: f32| {
        let mut x = g.x;
        while x < g.right() {
            c.line(
                x,
                fy(v),
                (x + 6.0).min(g.right()),
                fy(v),
                pal.accent,
                alpha,
                1.0,
            );
            x += 10.0;
        }
    };
    dashed(c, t.target, 0.8);
    let platform =
        deliver::streaming(shared.get(nirumasterlab_core::params::PLATFORM).round() as usize);
    if let Some(pl) = platform.lufs {
        c.line(g.x, fy(pl), g.right(), fy(pl), ink(pal), 0.25, 1.0);
    }
    c.line(
        g.x,
        fy(an.integrated),
        g.right(),
        fy(an.integrated),
        pal.accent,
        0.9,
        1.5,
    );
    let n = st.len();
    if n >= 2 {
        let mut pts: Vec<(f32, f32)> = Vec::new();
        for (i, v) in st.iter().enumerate() {
            let x = g.x + g.w * ((i + 1) as f64 / secs).min(1.0) as f32;
            if v.is_finite() && *v > -70.0 {
                pts.push((x, fy(*v)));
            } else if pts.len() > 1 {
                c.polyline(&pts, ink(pal), 1.0, 1.5);
                pts.clear();
            } else {
                pts.clear();
            }
        }
        if pts.len() > 1 {
            c.polyline(&pts, ink(pal), 1.0, 1.5);
        }
    }
    // The legend.
    let ly = g.bottom() + 16.0;
    c.line(g.x, ly + 6.0, g.x + 20.0, ly + 6.0, ink(pal), 1.0, 1.5);
    txt(c, g.x + 24.0, ly, pal, 0.8, "Short-term (3 s)");
    c.line(
        g.x + 130.0,
        ly + 6.0,
        g.x + 150.0,
        ly + 6.0,
        pal.accent,
        0.9,
        1.5,
    );
    txt(c, g.x + 154.0, ly, pal, 0.8, "Integrated");
    c.line(
        g.x + 230.0,
        ly + 6.0,
        g.x + 236.0,
        ly + 6.0,
        pal.accent,
        0.8,
        1.0,
    );
    c.line(
        g.x + 240.0,
        ly + 6.0,
        g.x + 246.0,
        ly + 6.0,
        pal.accent,
        0.8,
        1.0,
    );
    txt(c, g.x + 254.0, ly, pal, 0.8, "Target");
    if platform.lufs.is_some() {
        c.line(
            g.x + 310.0,
            ly + 6.0,
            g.x + 330.0,
            ly + 6.0,
            ink(pal),
            0.25,
            1.0,
        );
        txt(
            c,
            g.x + 334.0,
            ly,
            pal,
            0.8,
            &format!("{} level", platform.name),
        );
    }
    // The histograms.
    let hy = ly + 24.0;
    let hh = rect.bottom() - hy - 30.0;
    let hw = (gw - 30.0) / 2.0;
    let h1 = Histogram::new(&gated, lo, hi, 1.0);
    histogram(
        c,
        R::new(gx, hy + 14.0, hw, hh - 14.0),
        pal,
        &h1,
        p10.zip(p95),
        &format!(
            "LOUDNESS RANGE: {:.1} LU (10TH {} TO 95TH {})",
            loudhist::lra(st, an.integrated),
            p10.map(|v| format!("{v:.1}")).unwrap_or("--".into()),
            p95.map(|v| format!("{v:.1}")).unwrap_or("--".into())
        ),
    );
    let psr: Vec<f32> = loudhist::psr_lane(st, &t.tp, crate::lab::app::TP_STEP)
        .into_iter()
        .flatten()
        .collect();
    let h2 = Histogram::new(&psr, 0.0, 24.0, 1.0);
    let med = loudhist::percentile(&psr, 50.0);
    histogram(
        c,
        R::new(gx + hw + 30.0, hy + 14.0, hw, hh - 14.0),
        pal,
        &h2,
        None,
        &format!(
            "PUNCH (PEAK TO SHORT-TERM): MEDIAN {} DB, PLR {:.1} DB",
            med.map(|v| format!("{v:.1}")).unwrap_or("--".into()),
            an.plr
        ),
    );
    // The platforms, for this track and for the album.
    let rx = rect.right() - rw;
    let mut y = rect.y;
    caption(c, rx, y, pal, &format!("THE PLATFORMS: TRACK {}", sel + 1));
    y += 14.0;
    for p in deliver::STREAMING.iter() {
        let s = p.sentence(an.integrated, an.true_peak, false);
        let s = if p.uncertain {
            format!("{s} (approx.)")
        } else {
            s
        };
        for l in wrap(c, &s, 9.0, rw - 8.0, 2) {
            c.text(Face::Sans, 9.0, rx, y, Align::Left, ink(pal), 0.9, &l);
            y += 12.0;
        }
        y += 2.0;
    }
    if al > -70.0 {
        y += 8.0;
        caption(c, rx, y, pal, "THE ALBUM, PLAYED AS AN ALBUM");
        y += 14.0;
        for p in deliver::STREAMING.iter().filter(|p| p.album) {
            let s = p.sentence(al, atp, true);
            for l in wrap(c, &s, 9.0, rw - 8.0, 2) {
                if y > rect.bottom() - 12.0 {
                    break;
                }
                c.text(Face::Sans, 9.0, rx, y, Align::Left, ink(pal), 0.9, &l);
                y += 12.0;
            }
            y += 2.0;
        }
    }
}

/// Bars of a histogram, the band `mark` brighter, a caption above.
fn histogram(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    h: &Histogram,
    mark: Option<(f32, f32)>,
    title: &str,
) {
    caption(c, r.x, r.y - 14.0, pal, title);
    c.rrect_stroke(r, 2.0, ink(pal), 0.2, 1.0);
    let n = h.counts.len().max(1);
    let max = h.max().max(1) as f32;
    let bw = r.w / n as f32;
    for (k, &v) in h.counts.iter().enumerate() {
        if v == 0 {
            continue;
        }
        let bh = (r.h - 16.0) * v as f32 / max;
        let x = r.x + k as f32 * bw;
        let e = h.edge(k);
        let lit = mark.is_some_and(|(a, b)| e + h.step > a && e <= b);
        c.rect(
            R::new(x + 1.0, r.bottom() - 12.0 - bh, (bw - 2.0).max(1.0), bh),
            if lit { pal.accent } else { ink(pal) },
            if lit { 0.85 } else { 0.45 },
        );
    }
    for k in (0..=n).step_by(6) {
        let x = r.x + k as f32 * bw;
        mono(
            c,
            x,
            r.bottom() - 11.0,
            Align::Center,
            pal,
            0.5,
            &format!("{:.0}", h.edge(k)),
        );
    }
    if h.total() == 0 {
        txt(c, r.x + 8.0, r.y + 8.0, pal, 0.6, "Nothing measured yet");
    }
}
