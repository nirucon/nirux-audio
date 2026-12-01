//! The app's pages, drawn in displays: the album (tracks, metadata, the
//! loudness overview), the track chain on the master page, the
//! deliverables with the render, the DDP reader, the reports and the
//! transport. Each draw records where its controls are; the mouse uses
//! that list (both run on the editor thread).
use crate::lab::app::{app, Field, Job, Num, Pending};
use crate::ui;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{button, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use nirumasterlab_core::checks::Level;
use nirumasterlab_core::deliver;
use nirumasterlab_core::params::*;
use std::cell::RefCell;
use std::sync::atomic::Ordering;

pub const ID_ALBUM: u32 = 10;
pub const ID_TRACK: u32 = 11;
pub const ID_DELIVER: u32 = 12;
pub const ID_DDP: u32 = 13;
pub const ID_REPORT: u32 = 14;
pub const ID_TRANSPORT: u32 = 15;

pub const PAGE_ALBUM: usize = 0;
pub const PAGE_MASTER: usize = 1;
pub const PAGE_DELIVER: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    AddFile,
    AddFolder,
    Remove,
    Up,
    Down,
    AddRef,
    New,
    Open,
    Save,
    SaveAs,
    Play,
    Ab,
    Ref,
    Render,
    Cancel,
    OutFolder,
    Cover,
    OpenFolder,
    OpenHtml,
    Codec,
    OpenDdp,
    PlayDdp,
    StopDdp,
    ExportWav,
    ExportFlac,
}

/// Deliverable options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opt {
    Digital,
    Wav,
    Flac,
    Mp3,
    Mp3Mode(bool),
    Rate(u32),
    Bits(u32),
    DigCeil(i32),
    Cd,
    Ddp,
    Cue,
    CdText,
    CdCeil(i32),
    Vinyl,
    VinylSize(u32),
    VinylRpm(u32),
    Tape,
    TapeKind(usize),
    ZeroVu(i32),
    Tones,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Cmd(Cmd),
    Field(Field),
    Row(usize),
    DdpRow(usize),
    Tab(usize),
    Opt(Opt),
    Seek,
}

thread_local! {
    static HITS: RefCell<Vec<(u32, R, Act, &'static str)>> = const { RefCell::new(Vec::new()) };
}

fn clear_hits(id: u32) {
    HITS.with(|h| h.borrow_mut().retain(|x| x.0 != id));
}

fn hit(id: u32, r: R, a: Act, help: &'static str) {
    HITS.with(|h| h.borrow_mut().push((id, r, a, help)));
}

fn find(id: u32, x: f32, y: f32) -> Option<(R, Act, &'static str)> {
    HITS.with(|h| {
        h.borrow()
            .iter()
            .rev()
            .find(|e| e.0 == id && e.1.contains(x, y))
            .map(|e| (e.1, e.2, e.3))
    })
}

fn ink(pal: &Palette) -> Rgb {
    pal.lcd_on
}

fn caption(c: &mut Canvas, x: f32, y: f32, pal: &Palette, text: &str) {
    c.text_spaced(
        Face::Sans,
        7.5,
        x,
        y,
        Align::Left,
        ink(pal),
        0.75,
        text,
        0.6,
    );
}

fn txt(c: &mut Canvas, x: f32, y: f32, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Sans, 9.5, x, y, Align::Left, ink(pal), a, text);
}

fn mono(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 9.0, x, y, align, ink(pal), a, text);
}

/// Text cut to fit `w`.
fn fit(c: &mut Canvas, text: &str, size: f32, w: f32) -> String {
    if c.text_width(Face::Sans, size, text, 0.0) <= w {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while !s.is_empty() && c.text_width(Face::Sans, size, &format!("{s}..."), 0.0) > w {
        s.pop();
    }
    format!("{s}...")
}

#[allow(clippy::too_many_arguments)]
fn btn(
    c: &mut Canvas,
    id: u32,
    r: R,
    pal: &Palette,
    label: &str,
    lit: bool,
    act: Act,
    help: &'static str,
) {
    button(c, r, pal, false, lit);
    if lit {
        c.circle(r.x + 8.0, r.cy(), 2.5, pal.led, 1.0);
    }
    c.text_spaced(
        Face::Sans,
        8.0,
        r.cx() + if lit { 4.0 } else { 0.0 },
        r.y + r.h * 0.5 - 5.0,
        Align::Center,
        pal.text,
        0.95,
        label,
        0.7,
    );
    hit(id, r, act, help);
}

/// A labelled value box on the glass (click to type, wheel for numbers).
#[allow(clippy::too_many_arguments)]
fn field(
    c: &mut Canvas,
    id: u32,
    r: R,
    pal: &Palette,
    label: &str,
    value: &str,
    act: Act,
    help: &'static str,
) {
    caption(c, r.x, r.y, pal, label);
    let b = R::new(r.x, r.y + 11.0, r.w, r.h - 11.0);
    c.rrect_stroke(b, 2.0, ink(pal), 0.25, 1.0);
    let v = fit(c, value, 9.5, b.w - 10.0);
    txt(c, b.x + 5.0, b.y + 3.0, pal, 1.0, &v);
    hit(id, b, act, help);
}

fn mmss(s: f64) -> String {
    let s = s.max(0.0);
    format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32)
}

fn lufs(v: Option<f32>) -> String {
    match v {
        Some(x) if x > -70.0 => format!("{x:.1}"),
        _ => "--".into(),
    }
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let Some(a) = app() else { return 0 };
    let v = a.version.load(Ordering::Relaxed);
    let mut k = v.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ id as u64;
    if a.rendering.load(Ordering::Relaxed) {
        k ^= (a.progress.fraction() * 1000.0) as u64;
        k ^= a.progress.stage().len() as u64 * 31;
    }
    if id == ID_TRANSPORT || id == ID_TRACK {
        k ^= (a.ctl.pos.load(Ordering::Relaxed) / 4800).rotate_left(20);
        k ^= a.ctl.playing.load(Ordering::Relaxed) as u64 * 77;
        k ^= a.ctl.reference.load(Ordering::Relaxed) as u64 * 1313;
        k ^= shared.get(COMPARE) as u64 * 999;
        k ^= ui::slot(shared, ui::scope::FRAME).to_bits() as u64;
    }
    if id == ID_DELIVER {
        k ^= shared.generation();
    }
    k
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(id);
    match id {
        ID_ALBUM => album(c, rect, shared, pal),
        ID_TRACK => track_panel(c, rect, shared, pal),
        ID_DELIVER => deliver_page(c, rect, shared, pal),
        ID_DDP => ddp_page(c, rect, pal),
        ID_REPORT => report_page(c, rect, pal),
        ID_TRANSPORT => transport(c, rect, shared, pal),
        _ => {}
    }
}

pub fn background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    ui::glass(c, rect, pal);
}

// ---------------------------------------------------------------- album

const ROW_H: f32 = 21.0;
const ROWS: usize = 13;

fn album(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(a) = app() else { return };
    let id = ID_ALBUM;
    let x0 = rect.x + 10.0;
    let mut bx = x0;
    for (label, cmd, help) in [
        ("ADD FILE", Cmd::AddFile, "Add a mix to the album"),
        (
            "ADD FOLDER",
            Cmd::AddFolder,
            "Add every mix in a folder, in order",
        ),
        ("REMOVE", Cmd::Remove, "Take the selected track out"),
        ("UP", Cmd::Up, "Move the selected track up"),
        ("DOWN", Cmd::Down, "Move the selected track down"),
        ("REFERENCE", Cmd::AddRef, "A reference track for A/B (REF)"),
    ] {
        let w = if label.len() > 6 { 86.0 } else { 58.0 };
        btn(
            c,
            id,
            R::new(bx, rect.y + 8.0, w, 22.0),
            pal,
            label,
            false,
            Act::Cmd(cmd),
            help,
        );
        bx += w + 6.0;
    }
    let mut bx = rect.right() - 10.0;
    for (label, cmd, help) in [
        ("SAVE AS", Cmd::SaveAs, "Save the project in another place"),
        ("SAVE", Cmd::Save, "Save the project (.nmlab)"),
        ("OPEN", Cmd::Open, "Open a project"),
        ("NEW", Cmd::New, "Start an empty project"),
    ] {
        let w = 64.0;
        bx -= w;
        btn(
            c,
            id,
            R::new(bx, rect.y + 8.0, w, 22.0),
            pal,
            label,
            false,
            Act::Cmd(cmd),
            help,
        );
        bx -= 6.0;
    }
    let st = a.state();
    let target = shared.get(LOUDNESS);
    // The track table.
    let tx = x0;
    let ty = rect.y + 44.0;
    let tw = 770.0;
    let cols: [(&str, f32, Align); 9] = [
        ("#", 0.0, Align::Left),
        ("TITLE", 22.0, Align::Left),
        ("LENGTH", 300.0, Align::Right),
        ("RATE", 352.0, Align::Right),
        ("MIX LUFS", 420.0, Align::Right),
        ("MASTER", 486.0, Align::Right),
        ("TP", 540.0, Align::Right),
        ("GAP", 590.0, Align::Right),
        ("ISRC", 610.0, Align::Left),
    ];
    for (name, cx, al) in cols {
        c.text_spaced(Face::Sans, 7.0, tx + cx, ty, al, ink(pal), 0.7, name, 0.5);
    }
    c.line(tx, ty + 12.0, tx + tw, ty + 12.0, ink(pal), 0.2, 1.0);
    let n = st.project.tracks.len();
    if n == 0 {
        txt(
            c,
            tx,
            ty + 24.0,
            pal,
            0.7,
            "No tracks yet: ADD FILE or ADD FOLDER to bring in the mixes,",
        );
        txt(
            c,
            tx,
            ty + 40.0,
            pal,
            0.7,
            "or OPEN a project. The order here is the order of the album.",
        );
    }
    let scroll = st.album_scroll.min(n.saturating_sub(ROWS));
    for (row, i) in (scroll..n).take(ROWS).enumerate() {
        let t = &st.project.tracks[i];
        let inf = st.infos.get(i);
        let y = ty + 16.0 + row as f32 * ROW_H;
        let r = R::new(tx - 4.0, y - 2.0, tw + 8.0, ROW_H);
        if i == st.selected {
            c.rrect(r, 3.0, ink(pal), 0.12);
        }
        if st.loaded == Some(i) {
            c.circle(tx + 14.0, y + 7.0, 2.5, pal.led, 1.0);
        }
        mono(c, tx, y + 1.0, Align::Left, pal, 0.8, &format!("{}", i + 1));
        let title = fit(c, &t.name(), 9.5, 270.0);
        let err = inf.is_some_and(|x| !x.error.is_empty());
        let a2 = if err { 0.45 } else { 1.0 };
        txt(c, tx + 22.0, y, pal, a2, &title);
        let probe = inf.and_then(|x| x.probe.as_ref());
        let secs = probe.map(|p| {
            let full = p.frames as f64 / p.rate.max(1) as f64;
            let end = if t.end > 0.0 { t.end.min(full) } else { full };
            end - t.start
        });
        mono(
            c,
            tx + 300.0,
            y + 1.0,
            Align::Right,
            pal,
            1.0,
            &secs.map(mmss).unwrap_or_else(|| "--".into()),
        );
        mono(
            c,
            tx + 352.0,
            y + 1.0,
            Align::Right,
            pal,
            0.8,
            &probe
                .map(|p| format!("{:.1}k", p.rate as f32 / 1000.0))
                .unwrap_or_default(),
        );
        let mix = inf.and_then(|x| x.mix.as_ref());
        let master = inf.and_then(|x| x.master.as_ref());
        mono(
            c,
            tx + 420.0,
            y + 1.0,
            Align::Right,
            pal,
            0.8,
            &lufs(mix.map(|m| m.integrated)),
        );
        mono(
            c,
            tx + 486.0,
            y + 1.0,
            Align::Right,
            pal,
            1.0,
            &lufs(master.map(|m| m.integrated)),
        );
        let tp = master
            .map(|m| format!("{:.1}", m.true_peak))
            .unwrap_or_else(|| "--".into());
        mono(c, tx + 540.0, y + 1.0, Align::Right, pal, 0.9, &tp);
        let gap = if t.crossfade > 0.0 && i > 0 {
            format!("x{:.1}", t.crossfade)
        } else {
            format!("{:.1}", t.gap)
        };
        mono(c, tx + 590.0, y + 1.0, Align::Right, pal, 0.8, &gap);
        let isrc_ok = t.isrc.is_empty() || nirumasterlab_core::cd::valid_isrc(&t.isrc);
        c.text(
            Face::Mono,
            9.0,
            tx + 610.0,
            y + 1.0,
            Align::Left,
            if isrc_ok { ink(pal) } else { pal.warn },
            0.9,
            &t.isrc,
        );
        hit(id, r, Act::Row(i), "Click: select and load; wheel: scroll");
    }
    if n > ROWS {
        mono(
            c,
            tx + tw,
            ty + 16.0 + ROWS as f32 * ROW_H,
            Align::Right,
            pal,
            0.6,
            &format!("{}-{} of {n}", scroll + 1, (scroll + ROWS).min(n)),
        );
    }
    // The overview: loudness per track, mix and master, and the target.
    let g = R::new(tx, rect.y + 360.0, tw, rect.bottom() - rect.y - 390.0);
    caption(
        c,
        g.x,
        g.y - 14.0,
        pal,
        "ALBUM OVERVIEW: MIX (DIM) AND MASTER LOUDNESS PER TRACK, TARGET LINE, TRUE PEAK DOTS",
    );
    c.rrect_stroke(g, 2.0, ink(pal), 0.18, 1.0);
    let (top, bottom) = (0.0f32, -30.0f32);
    let gy = |v: f32| g.bottom() - g.h * ((v - bottom) / (top - bottom)).clamp(0.0, 1.0);
    let mut l = -6.0;
    while l > bottom {
        c.line(g.x, gy(l), g.right(), gy(l), ink(pal), 0.06, 1.0);
        mono(
            c,
            g.right() - 3.0,
            gy(l) - 10.0,
            Align::Right,
            pal,
            0.4,
            &format!("{l:.0}"),
        );
        l -= 6.0;
    }
    c.line(g.x, gy(target), g.right(), gy(target), pal.accent, 0.7, 1.0);
    if n > 0 {
        let bw = (g.w - 40.0) / n as f32;
        for i in 0..n {
            let inf = &st.infos[i];
            let x = g.x + 6.0 + bw * i as f32;
            if let Some(m) = inf.mix.as_ref().filter(|m| m.integrated > -70.0) {
                let y = gy(m.integrated);
                c.rect(
                    R::new(x + bw * 0.15, y, bw * 0.3, g.bottom() - y),
                    ink(pal),
                    0.25,
                );
            }
            if let Some(m) = inf.master.as_ref().filter(|m| m.integrated > -70.0) {
                let y = gy(m.integrated);
                let col = if i == st.selected {
                    pal.accent
                } else {
                    ink(pal)
                };
                c.rect(R::new(x + bw * 0.5, y, bw * 0.3, g.bottom() - y), col, 0.8);
                c.circle(x + bw * 0.65, gy(m.true_peak), 2.0, pal.warn, 0.9);
            }
            if bw > 18.0 {
                mono(
                    c,
                    x + bw * 0.5,
                    g.bottom() + 3.0,
                    Align::Center,
                    pal,
                    0.6,
                    &format!("{}", i + 1),
                );
            }
        }
        // Consistency.
        let masters: Vec<&nirumasterlab_core::analysis::Analysis> = st
            .infos
            .iter()
            .filter_map(|i| i.master.as_ref())
            .filter(|m| m.integrated > -70.0)
            .collect();
        if !masters.is_empty() {
            let lo = masters
                .iter()
                .map(|m| m.integrated)
                .fold(f32::MAX, f32::min);
            let hi = masters
                .iter()
                .map(|m| m.integrated)
                .fold(f32::MIN, f32::max);
            let tp = masters.iter().map(|m| m.true_peak).fold(f32::MIN, f32::max);
            let plr_lo = masters.iter().map(|m| m.plr).fold(f32::MAX, f32::min);
            let plr_hi = masters.iter().map(|m| m.plr).fold(f32::MIN, f32::max);
            caption(
                c,
                g.x,
                g.bottom() + 16.0,
                pal,
                &format!(
                    "CONSISTENCY: LOUDNESS {lo:.1} TO {hi:.1} LUFS (SPREAD {:.1} LU), HIGHEST TRUE PEAK {tp:.1} DBTP, PLR {plr_lo:.1} TO {plr_hi:.1} DB",
                    hi - lo
                ),
            );
        }
    }
    // The right panel: album and track metadata.
    let px = rect.x + 800.0;
    let pw = rect.right() - px - 10.0;
    let al = &st.project.album;
    caption(c, px, rect.y + 44.0, pal, "ALBUM");
    let half = (pw - 8.0) / 2.0;
    let fields: [(&str, String, Field, f32, f32, f32, &'static str); 7] = [
        (
            "TITLE",
            al.title.clone(),
            Field::AlbumTitle,
            0.0,
            0.0,
            pw,
            "Album title (CD-Text, tags)",
        ),
        (
            "ARTIST",
            al.artist.clone(),
            Field::AlbumArtist,
            0.0,
            1.0,
            half,
            "Album artist",
        ),
        (
            "GENRE",
            al.genre.clone(),
            Field::AlbumGenre,
            half + 8.0,
            1.0,
            half,
            "Genre (tags and CD-Text)",
        ),
        (
            "YEAR",
            al.year.clone(),
            Field::AlbumYear,
            0.0,
            2.0,
            half,
            "Release year",
        ),
        (
            "UPC / EAN",
            al.upc.clone(),
            Field::AlbumUpc,
            half + 8.0,
            2.0,
            half,
            "13 digit barcode for CD and tags",
        ),
        (
            "COPYRIGHT",
            al.copyright.clone(),
            Field::AlbumCopyright,
            0.0,
            3.0,
            pw,
            "Copyright line for the tags",
        ),
        (
            "COMMENT",
            al.comment.clone(),
            Field::AlbumComment,
            0.0,
            4.0,
            pw,
            "A comment for the tags",
        ),
    ];
    for (label, value, f, fx, row, w, help) in fields {
        field(
            c,
            id,
            R::new(px + fx, rect.y + 58.0 + row * 32.0, w, 30.0),
            pal,
            label,
            &value,
            Act::Field(f),
            help,
        );
    }
    let upc_ok = al.upc.is_empty() || nirumasterlab_core::cd::valid_ean13(&al.upc);
    if !upc_ok {
        caption(
            c,
            px + half + 8.0,
            rect.y + 58.0 + 2.0 * 32.0 + 32.0,
            pal,
            "CHECK DIGIT WRONG",
        );
    }
    let cover = if al.cover.is_empty() {
        "COVER...".to_string()
    } else {
        "COVER: SET".to_string()
    };
    let _ = cover;
    btn(
        c,
        id,
        R::new(px, rect.y + 58.0 + 5.0 * 32.0 + 2.0, 110.0, 22.0),
        pal,
        if al.cover.is_empty() {
            "COVER..."
        } else {
            "COVER SET"
        },
        !al.cover.is_empty(),
        Act::Cmd(Cmd::Cover),
        "Front cover (JPEG or PNG) for FLAC and MP3",
    );
    let ty2 = rect.y + 58.0 + 6.0 * 32.0;
    if let Some(t) = st.project.tracks.get(st.selected) {
        caption(c, px, ty2, pal, &format!("TRACK {}", st.selected + 1));
        let tf: [(&str, String, Field, f32, f32, f32, &'static str); 6] = [
            (
                "TITLE",
                t.title.clone(),
                Field::TrackTitle,
                0.0,
                0.0,
                pw,
                "Track title",
            ),
            (
                "ARTIST",
                t.artist.clone(),
                Field::TrackArtist,
                0.0,
                1.0,
                half,
                "Track artist (empty: the album's)",
            ),
            (
                "COMPOSER",
                t.composer.clone(),
                Field::TrackComposer,
                half + 8.0,
                1.0,
                half,
                "Composer (CD-Text)",
            ),
            (
                "ISRC",
                t.isrc.clone(),
                Field::TrackIsrc,
                0.0,
                2.0,
                half,
                "ISRC: CC-XXX-YY-NNNNN",
            ),
            (
                "SIDE",
                t.side.clone(),
                Field::TrackSide,
                half + 8.0,
                2.0,
                half * 0.4,
                "Vinyl or tape side (empty: auto)",
            ),
            (
                "CD INDEXES",
                t.indexes
                    .iter()
                    .map(|v| format!("{v:.1}"))
                    .collect::<Vec<_>>()
                    .join(", "),
                Field::TrackIndexes,
                half + 8.0 + half * 0.45,
                2.0,
                half * 0.55,
                "Index marks, seconds into the track",
            ),
        ];
        for (label, value, f, fx, row, w, help) in tf {
            field(
                c,
                id,
                R::new(px + fx, ty2 + 14.0 + row * 32.0, w, 30.0),
                pal,
                label,
                &value,
                Act::Field(f),
                help,
            );
        }
        let ny = ty2 + 14.0 + 3.0 * 32.0 + 4.0;
        let cw = (pw - 16.0) / 3.0;
        for (k, num) in Num::ALL.iter().enumerate() {
            let col = k % 3;
            let row = k / 3;
            let v = num.get(t);
            let text = format!("{v:+.1} {}", num.unit())
                .replace("+", if num.unit() == "s" { "" } else { "+" });
            field(
                c,
                id,
                R::new(
                    px + col as f32 * (cw + 8.0),
                    ny + row as f32 * 32.0,
                    cw,
                    30.0,
                ),
                pal,
                num.name(),
                &text,
                Act::Field(Field::Num(*num)),
                num.help(),
            );
        }
    }
    let busy = st.busy.clone();
    drop(st);
    if !busy.is_empty() {
        caption(c, px, rect.bottom() - 16.0, pal, &busy.to_uppercase());
    }
}

// ---------------------------------------------------------------- track panel (master page)

fn track_panel(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(a) = app() else { return };
    let id = ID_TRACK;
    let st = a.state();
    let x = rect.x + 12.0;
    let Some(t) = st.project.tracks.get(st.selected) else {
        txt(
            c,
            x,
            rect.y + 12.0,
            pal,
            0.7,
            "Add mixes on the ALBUM page; the selected track plays through this master.",
        );
        return;
    };
    caption(
        c,
        x,
        rect.y + 10.0,
        pal,
        &format!(
            "TRACK {}: TRACK CHAIN (BEFORE THE ALBUM CHAIN)",
            st.selected + 1
        ),
    );
    let name = fit(c, &t.name(), 9.5, 300.0);
    txt(c, x, rect.y + 24.0, pal, 1.0, &name);
    let inf = st.infos.get(st.selected);
    let manual = shared.get(LEVEL_MODE) >= 0.5;
    let line = match inf {
        Some(i) if manual => format!(
            "Manual level. Mix {} LUFS",
            lufs(i.mix.as_ref().map(|m| m.integrated))
        ),
        Some(i) => format!(
            "Auto: input {:+.1} dB, drive {:+.1} dB. Mix {} LUFS, master {} LUFS, {} dBTP",
            i.auto_in,
            i.auto_drive,
            lufs(i.mix.as_ref().map(|m| m.integrated)),
            lufs(i.master.as_ref().map(|m| m.integrated)),
            i.master
                .as_ref()
                .map(|m| format!("{:.1}", m.true_peak))
                .unwrap_or_else(|| "--".into())
        ),
        None => String::new(),
    };
    txt(c, x, rect.y + 42.0, pal, 0.8, &line);
    let busy = st.busy.clone();
    if !busy.is_empty() {
        caption(c, x, rect.y + 62.0, pal, &busy.to_uppercase());
    }
    let fx = rect.x + 520.0;
    let w = (rect.right() - fx - 12.0 - 4.0 * 8.0) / 5.0;
    for (k, num) in [Num::Trim, Num::Offset, Num::Tilt, Num::Low, Num::Air]
        .iter()
        .enumerate()
    {
        let v = num.get(t);
        field(
            c,
            id,
            R::new(fx + k as f32 * (w + 8.0), rect.y + 14.0, w, 32.0),
            pal,
            num.name(),
            &format!("{v:+.2} {}", num.unit()),
            Act::Field(Field::Num(*num)),
            num.help(),
        );
    }
    caption(
        c,
        fx,
        rect.y + 58.0,
        pal,
        "WHEEL OVER A VALUE TO CHANGE IT, CLICK TO TYPE. THE ALBUM CHAIN IS THE MACROS ABOVE.",
    );
    drop(st);
    // The live checks of what plays (the full list is on Advanced).
    caption(c, x, rect.y + 84.0, pal, "LIVE CHECKS");
    for (k, (lvl, text)) in ui::live_checks(shared).into_iter().take(8).enumerate() {
        let (tag, col) = match lvl {
            0 => ("PASS", ink(pal)),
            1 => ("WARN", pal.warn),
            2 => ("FAIL", pal.warn),
            _ => ("INFO", ink(pal)),
        };
        let cx = x + (k / 4) as f32 * 560.0;
        let y = rect.y + 98.0 + (k % 4) as f32 * 15.0;
        c.text(Face::Mono, 8.5, cx, y, Align::Left, col, 1.0, tag);
        let t = fit(c, &text, 9.0, 500.0);
        c.text(
            Face::Sans,
            9.0,
            cx + 40.0,
            y,
            Align::Left,
            ink(pal),
            if lvl == 3 { 0.7 } else { 1.0 },
            &t,
        );
    }
}

// ---------------------------------------------------------------- deliver

fn opt_row(
    c: &mut Canvas,
    x: f32,
    y: f32,
    pal: &Palette,
    label: &str,
    items: &[(&str, bool, Opt, &'static str)],
) {
    caption(c, x, y, pal, label);
    let mut bx = x;
    for (name, lit, opt, help) in items {
        let w = 18.0 + c.text_width(Face::Sans, 8.0, name, 0.7);
        let w = w.max(40.0) + if *lit { 8.0 } else { 0.0 };
        btn(
            c,
            ID_DELIVER,
            R::new(bx, y + 11.0, w, 20.0),
            pal,
            name,
            *lit,
            Act::Opt(*opt),
            help,
        );
        bx += w + 4.0;
    }
}

fn deliver_page(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(a) = app() else { return };
    let id = ID_DELIVER;
    let st = a.state();
    let d = st.project.deliver.clone();
    let target = shared.get(LOUDNESS);
    let lengths: Vec<f64> = st
        .project
        .tracks
        .iter()
        .zip(&st.infos)
        .map(|(t, i)| {
            i.probe
                .as_ref()
                .map(|p| {
                    let full = p.frames as f64 / p.rate.max(1) as f64;
                    let end = if t.end > 0.0 { t.end.min(full) } else { full };
                    (end - t.start).max(0.0)
                })
                .unwrap_or(0.0)
        })
        .collect();
    let gaps: f64 = st
        .project
        .tracks
        .iter()
        .skip(1)
        .map(|t| {
            if t.crossfade > 0.0 {
                -t.crossfade
            } else {
                t.gap
            }
        })
        .sum();
    let total = lengths.iter().sum::<f64>() + gaps.max(0.0);
    let explicit: Vec<String> = st.project.tracks.iter().map(|t| t.side.clone()).collect();
    drop(st);
    let cw = (rect.w - 50.0) / 4.0;
    let cy = rect.y + 10.0;
    let ch = 300.0;
    let cards = ["DIGITAL", "CD", "VINYL", "TAPE"];
    let on = [d.digital, d.cd, d.vinyl, d.tape];
    let toggles = [Opt::Digital, Opt::Cd, Opt::Vinyl, Opt::Tape];
    for k in 0..4 {
        let x = rect.x + 10.0 + k as f32 * (cw + 10.0);
        c.rrect_stroke(
            R::new(x, cy, cw, ch),
            3.0,
            ink(pal),
            if on[k] { 0.45 } else { 0.15 },
            1.0,
        );
        btn(
            c,
            id,
            R::new(x + 8.0, cy + 8.0, 110.0, 22.0),
            pal,
            cards[k],
            on[k],
            Act::Opt(toggles[k]),
            "Render this deliverable",
        );
    }
    // Digital.
    let x = rect.x + 18.0;
    let ceil_auto = deliver::digital_ceiling(0.0, target);
    opt_row(
        c,
        x,
        cy + 40.0,
        pal,
        "SAMPLE RATE",
        &[
            (
                "44.1",
                d.digital_rate == 44100,
                Opt::Rate(44100),
                "44.1 kHz",
            ),
            ("48", d.digital_rate == 48000, Opt::Rate(48000), "48 kHz"),
            (
                "96",
                d.digital_rate == 96000,
                Opt::Rate(96000),
                "96 kHz (from 96 kHz mixes)",
            ),
        ],
    );
    opt_row(
        c,
        x,
        cy + 76.0,
        pal,
        "BITS",
        &[
            (
                "16",
                d.digital_bits == 16,
                Opt::Bits(16),
                "16-bit, dithered",
            ),
            (
                "24",
                d.digital_bits == 24,
                Opt::Bits(24),
                "24-bit (streaming, download)",
            ),
        ],
    );
    opt_row(
        c,
        x,
        cy + 112.0,
        pal,
        "FILES",
        &[
            (
                "WAV",
                d.wav,
                Opt::Wav,
                "Broadcast WAV with ISRC and loudness",
            ),
            ("FLAC", d.flac, Opt::Flac, "FLAC with tags, ISRC and cover"),
            ("MP3", d.mp3, Opt::Mp3, "MP3 with ID3 (lame or ffmpeg)"),
        ],
    );
    opt_row(
        c,
        x,
        cy + 148.0,
        pal,
        "MP3",
        &[
            (
                "V0",
                !d.mp3_mode.contains("320"),
                Opt::Mp3Mode(false),
                "Highest quality VBR",
            ),
            (
                "320",
                d.mp3_mode.contains("320"),
                Opt::Mp3Mode(true),
                "320 kbit/s constant",
            ),
        ],
    );
    opt_row(
        c,
        x,
        cy + 184.0,
        pal,
        &format!("CEILING (AUTO IS {ceil_auto:.0} DBTP HERE)"),
        &[
            (
                "AUTO",
                d.digital_ceiling >= 0.0,
                Opt::DigCeil(0),
                "-1 dBTP, -2 for loud masters",
            ),
            (
                "-1",
                d.digital_ceiling == -1.0,
                Opt::DigCeil(-10),
                "-1 dBTP",
            ),
            (
                "-1.5",
                d.digital_ceiling == -1.5,
                Opt::DigCeil(-15),
                "-1.5 dBTP",
            ),
            (
                "-2",
                d.digital_ceiling == -2.0,
                Opt::DigCeil(-20),
                "-2 dBTP",
            ),
        ],
    );
    let enc = nirumasterlab_core::codec::status_line();
    caption(c, x, cy + 226.0, pal, "ENCODERS");
    let enc = fit(c, &enc, 9.5, cw - 20.0);
    txt(c, x, cy + 238.0, pal, 0.8, &enc);
    btn(
        c,
        id,
        R::new(x, cy + 262.0, 120.0, 22.0),
        pal,
        "CODEC CHECK",
        false,
        Act::Cmd(Cmd::Codec),
        "MP3 and AAC of the selected track: true peak after decoding",
    );
    // CD.
    let x = rect.x + 18.0 + (cw + 10.0);
    opt_row(
        c,
        x,
        cy + 40.0,
        pal,
        "FILES",
        &[
            ("DDP", d.ddp, Opt::Ddp, "DDP 2.0 image for the plant"),
            ("CUE/BIN", d.cue, Opt::Cue, "CUE sheet and BIN image"),
            (
                "CD-TEXT",
                d.cd_text,
                Opt::CdText,
                "Titles and names on the disc",
            ),
        ],
    );
    opt_row(
        c,
        x,
        cy + 76.0,
        pal,
        "CEILING DBTP",
        &[
            ("-0.1", d.cd_ceiling == -0.1, Opt::CdCeil(-1), "-0.1 dBTP"),
            ("-0.3", d.cd_ceiling == -0.3, Opt::CdCeil(-3), "-0.3 dBTP"),
            ("-0.5", d.cd_ceiling == -0.5, Opt::CdCeil(-5), "-0.5 dBTP"),
            ("-1", d.cd_ceiling == -1.0, Opt::CdCeil(-10), "-1 dBTP"),
        ],
    );
    let ntr = lengths.len();
    caption(c, x, cy + 116.0, pal, "RED BOOK (BEFORE THE RENDER)");
    let cd_total = total + 2.0;
    let short = lengths.iter().filter(|l| **l > 0.0 && **l < 4.0).count();
    let lines = [
        format!("{ntr} tracks (99 at most)"),
        format!("{} in all (79:57 at most)", mmss(cd_total)),
        if short > 0 {
            format!("{short} tracks under 4 s")
        } else {
            "every track at least 4 s".into()
        },
        "16-bit 44.1 kHz, dithered, frame aligned".into(),
        "2 s pregap before track 1".into(),
    ];
    for (k, l) in lines.iter().enumerate() {
        let bad = (k == 0 && ntr > 99)
            || (k == 1 && cd_total > 79.0 * 60.0 + 57.0)
            || (k == 2 && short > 0);
        c.text(
            Face::Sans,
            9.5,
            x,
            cy + 130.0 + k as f32 * 15.0,
            Align::Left,
            if bad { pal.warn } else { ink(pal) },
            0.9,
            l,
        );
    }
    // Vinyl.
    let x = rect.x + 18.0 + 2.0 * (cw + 10.0);
    opt_row(
        c,
        x,
        cy + 40.0,
        pal,
        "SIZE (INCH)",
        &[
            ("7", d.vinyl_size == 7, Opt::VinylSize(7), "7 inch"),
            ("10", d.vinyl_size == 10, Opt::VinylSize(10), "10 inch"),
            ("12", d.vinyl_size == 12, Opt::VinylSize(12), "12 inch"),
        ],
    );
    opt_row(
        c,
        x,
        cy + 76.0,
        pal,
        "SPEED (RPM)",
        &[
            ("33", d.vinyl_rpm == 33, Opt::VinylRpm(33), "33 1/3 rpm"),
            ("45", d.vinyl_rpm == 45, Opt::VinylRpm(45), "45 rpm"),
        ],
    );
    let lim = deliver::vinyl_side_limits(d.vinyl_size, d.vinyl_rpm);
    let sides = deliver::split_sides(&lengths, &explicit, 2, lim.1);
    caption(
        c,
        x,
        cy + 116.0,
        pal,
        &format!("SIDES (COMFORTABLE {}, MOST {})", mmss(lim.0), mmss(lim.1)),
    );
    side_lines(c, x, cy + 130.0, pal, &sides, &lengths, lim.0, lim.1);
    // Tape.
    let x = rect.x + 18.0 + 3.0 * (cw + 10.0);
    let kinds: Vec<(&str, bool, Opt, &'static str)> = deliver::TAPE_KINDS
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let short: &str = match k {
                3 => "REEL 15",
                4 => "REEL 7.5",
                _ => n,
            };
            (
                short,
                d.tape_kind == *n,
                Opt::TapeKind(k),
                "Tape length per side",
            )
        })
        .collect();
    opt_row(c, x, cy + 40.0, pal, "TAPE", &kinds[..3]);
    opt_row(c, x, cy + 76.0, pal, "", &kinds[3..]);
    opt_row(
        c,
        x,
        cy + 112.0,
        pal,
        "0 VU IN DBFS",
        &[
            (
                "-14",
                d.tape_zero_vu == -14.0,
                Opt::ZeroVu(-14),
                "0 VU = -14 dBFS",
            ),
            (
                "-18",
                d.tape_zero_vu == -18.0,
                Opt::ZeroVu(-18),
                "0 VU = -18 dBFS (common)",
            ),
            (
                "-20",
                d.tape_zero_vu == -20.0,
                Opt::ZeroVu(-20),
                "0 VU = -20 dBFS",
            ),
            (
                "TONES",
                d.tape_tones,
                Opt::Tones,
                "Reference tones for duplication",
            ),
        ],
    );
    let tmax = deliver::tape_side_seconds(&d.tape_kind);
    let tsides = deliver::split_sides(&lengths, &explicit, 2, tmax);
    caption(
        c,
        x,
        cy + 152.0,
        pal,
        &format!("SIDES ({} EACH)", mmss(tmax)),
    );
    side_lines(c, x, cy + 166.0, pal, &tsides, &lengths, tmax, tmax);
    // The render.
    let ry = cy + ch + 16.0;
    let folder = a.state().project.out_dir();
    btn(
        c,
        id,
        R::new(rect.x + 10.0, ry, 130.0, 24.0),
        pal,
        "OUTPUT FOLDER",
        false,
        Act::Cmd(Cmd::OutFolder),
        "Where the deliverables go",
    );
    let folder = fit(c, &folder.to_string_lossy(), 9.5, 560.0);
    txt(c, rect.x + 150.0, ry + 5.0, pal, 0.85, &folder);
    let rendering = a.rendering.load(Ordering::Relaxed);
    btn(
        c,
        id,
        R::new(rect.right() - 290.0, ry, 140.0, 24.0),
        pal,
        if rendering {
            "RENDERING..."
        } else {
            "RENDER ALL"
        },
        rendering,
        Act::Cmd(Cmd::Render),
        "Render every chosen deliverable with checks",
    );
    btn(
        c,
        id,
        R::new(rect.right() - 140.0, ry, 130.0, 24.0),
        pal,
        "CANCEL",
        false,
        Act::Cmd(Cmd::Cancel),
        "Stop the render",
    );
    let pb = R::new(rect.x + 10.0, ry + 34.0, rect.w - 20.0, 10.0);
    c.rrect_stroke(pb, 2.0, ink(pal), 0.3, 1.0);
    let f = a.progress.fraction();
    if f > 0.0 {
        c.rect(
            R::new(pb.x + 1.0, pb.y + 1.0, (pb.w - 2.0) * f, pb.h - 2.0),
            pal.accent,
            0.8,
        );
    }
    let stage = a.progress.stage();
    caption(c, rect.x + 10.0, ry + 50.0, pal, &stage.to_uppercase());
    let st = a.state();
    let mut y = ry + 70.0;
    if let Some(o) = &st.outcome {
        caption(
            c,
            rect.x + 10.0,
            y,
            pal,
            &format!(
                "LAST RENDER: {} S OF AUDIO IN {:.0} S ({:.1}X REALTIME), {}",
                o.audio_seconds as u64,
                o.wall_seconds,
                o.audio_seconds / o.wall_seconds.max(1e-3),
                o.folder.to_string_lossy().to_uppercase()
            ),
        );
        y += 16.0;
        for r in &o.reports {
            let v = r.verdict();
            let col = if v >= Level::Warn { pal.warn } else { ink(pal) };
            c.text(
                Face::Mono,
                9.0,
                rect.x + 10.0,
                y,
                Align::Left,
                col,
                1.0,
                &format!("{:<8}{}", r.kind, v.word()),
            );
            let first = r
                .checks
                .iter()
                .find(|c| c.level >= Level::Warn)
                .map(|c| c.message.clone())
                .unwrap_or_else(|| "every check passed".into());
            let line = fit(c, &first, 9.5, rect.w - 160.0);
            txt(c, rect.x + 120.0, y, pal, 0.85, &line);
            y += 15.0;
        }
    }
    if !st.codec_lines.is_empty() {
        let cx = rect.x + rect.w * 0.62;
        let mut cy2 = ry + 70.0;
        caption(c, cx, cy2, pal, "CODEC CHECK (SELECTED TRACK)");
        for l in &st.codec_lines {
            cy2 += 15.0;
            txt(c, cx, cy2, pal, 0.9, l);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn side_lines(
    c: &mut Canvas,
    x: f32,
    y: f32,
    pal: &Palette,
    sides: &[String],
    len: &[f64],
    warn: f64,
    max: f64,
) {
    let mut names: Vec<String> = Vec::new();
    for s in sides {
        if !names.contains(s) {
            names.push(s.clone());
        }
    }
    for (k, s) in names.iter().enumerate() {
        let tot: f64 = sides
            .iter()
            .zip(len)
            .filter(|(a, _)| *a == s)
            .map(|(_, l)| *l)
            .sum();
        let n = sides.iter().filter(|a| *a == s).count();
        let col = if tot > max {
            pal.warn
        } else if tot > warn {
            pal.warn.mix(ink(pal), 0.5)
        } else {
            ink(pal)
        };
        c.text(
            Face::Sans,
            9.5,
            x,
            y + k as f32 * 15.0,
            Align::Left,
            col,
            0.95,
            &format!("Side {s}: {} tracks, {}", n, mmss(tot)),
        );
        if k >= 5 {
            break;
        }
    }
}

// ---------------------------------------------------------------- DDP

fn ddp_page(c: &mut Canvas, rect: R, pal: &Palette) {
    let Some(a) = app() else { return };
    let id = ID_DDP;
    let x = rect.x + 10.0;
    let mut bx = x;
    for (label, cmd, help) in [
        ("OPEN DDP", Cmd::OpenDdp, "Open a DDP image folder"),
        (
            "PLAY TRACK",
            Cmd::PlayDdp,
            "Play the selected track as it is on the disc",
        ),
        ("STOP", Cmd::StopDdp, "Stop"),
        ("EXPORT WAV", Cmd::ExportWav, "Every track as 16-bit WAV"),
        ("EXPORT FLAC", Cmd::ExportFlac, "Every track as 16-bit FLAC"),
    ] {
        btn(
            c,
            id,
            R::new(bx, rect.y + 8.0, 100.0, 22.0),
            pal,
            label,
            false,
            Act::Cmd(cmd),
            help,
        );
        bx += 106.0;
    }
    let st = a.state();
    let Some(img) = &st.ddp else {
        txt(c, x, rect.y + 50.0, pal, 0.75, "Open a DDP 2.0 image (the folder with DDPID, DDPMS, PQDESCR and IMAGE.DAT) to check it:");
        txt(c, x, rect.y + 66.0, pal, 0.75, "its checksums, tracks, PQ codes, ISRCs and CD-Text; play its tracks and export them as WAV or FLAC.");
        txt(c, x, rect.y + 90.0, pal, 0.6, "The official DDP specification is not public; this reader follows the layout common mastering tools write.");
        return;
    };
    let d = &img.disc;
    let info = [
        format!("FOLDER  {}", img.dir.to_string_lossy()),
        format!(
            "{}   UPC/EAN {}   {} TRACKS   {}",
            img.ddp_version,
            if d.upc_ean.is_empty() {
                "none"
            } else {
                &d.upc_ean
            },
            d.tracks.len(),
            nirumasterlab_core::cd::format_msf(d.total_sectors)
        ),
        format!("TITLE {}   PERFORMER {}", d.title, d.performer),
    ];
    for (k, l) in info.iter().enumerate() {
        caption(
            c,
            x,
            rect.y + 40.0 + k as f32 * 13.0,
            pal,
            &l.to_uppercase(),
        );
    }
    // Tracks.
    let ty = rect.y + 92.0;
    let cols: [(&str, f32); 8] = [
        ("#", 0.0),
        ("INDEX 0", 26.0),
        ("INDEX 1", 100.0),
        ("LENGTH", 174.0),
        ("ISRC", 244.0),
        ("TITLE", 360.0),
        ("PERFORMER", 640.0),
        ("MORE INDEXES", 860.0),
    ];
    for (n, cx) in cols {
        c.text_spaced(
            Face::Sans,
            7.0,
            x + cx,
            ty,
            Align::Left,
            ink(pal),
            0.7,
            n,
            0.5,
        );
    }
    for (i, t) in d.tracks.iter().enumerate().take(20) {
        let y = ty + 16.0 + i as f32 * 18.0;
        let r = R::new(x - 4.0, y - 2.0, rect.w - 12.0, 18.0);
        if i == st.ddp_sel {
            c.rrect(r, 3.0, ink(pal), 0.12);
        }
        let len = nirumasterlab_core::cd::track_length_sectors(d, i);
        let more: Vec<String> = t
            .indexes
            .iter()
            .map(|s| nirumasterlab_core::cd::format_msf(*s))
            .collect();
        let cells = [
            (format!("{}", i + 1), 0.0),
            (nirumasterlab_core::cd::format_msf(t.pregap_start), 26.0),
            (nirumasterlab_core::cd::format_msf(t.start), 100.0),
            (nirumasterlab_core::cd::format_msf(len), 174.0),
            (t.isrc.clone(), 244.0),
        ];
        for (s, cx) in cells {
            mono(c, x + cx, y, Align::Left, pal, 0.95, &s);
        }
        let title = fit(c, &t.title, 9.5, 270.0);
        txt(c, x + 360.0, y, pal, 1.0, &title);
        let perf = fit(c, &t.performer, 9.5, 210.0);
        txt(c, x + 640.0, y, pal, 0.9, &perf);
        mono(c, x + 860.0, y, Align::Left, pal, 0.8, &more.join(" "));
        hit(id, r, Act::DdpRow(i), "Select a track to play");
    }
    // Checks.
    let cy = rect.y + 92.0 + 16.0 + 20.0 * 18.0 + 8.0;
    caption(c, x, cy, pal, "CHECKS (CHECKSUMS AND LAYOUT)");
    let mut checks = img.checks.clone();
    checks.extend(nirumasterlab_core::cd::red_book_checks(d));
    checks.sort_by_key(|c| std::cmp::Reverse(c.level));
    for (k, ch) in checks.iter().take(8).enumerate() {
        let col = if ch.level >= Level::Warn {
            pal.warn
        } else {
            ink(pal)
        };
        let y = cy + 14.0 + k as f32 * 14.0;
        c.text(
            Face::Mono,
            8.5,
            x,
            y,
            Align::Left,
            col,
            1.0,
            ch.level.word(),
        );
        let m = fit(c, &ch.message, 9.0, rect.w - 70.0);
        c.text(Face::Sans, 9.0, x + 44.0, y, Align::Left, ink(pal), 0.9, &m);
    }
}

// ---------------------------------------------------------------- report

fn report_page(c: &mut Canvas, rect: R, pal: &Palette) {
    let Some(a) = app() else { return };
    let id = ID_REPORT;
    let x = rect.x + 10.0;
    let st = a.state();
    let Some(o) = &st.outcome else {
        txt(
            c,
            x,
            rect.y + 20.0,
            pal,
            0.75,
            "Render on the DELIVER page; each deliverable's report (measurements, checks, files",
        );
        txt(c, x, rect.y + 36.0, pal, 0.75, "and MD5 checksums) shows here and is saved as Report.txt and Report.html next to the files.");
        return;
    };
    let mut bx = x;
    for (k, r) in o.reports.iter().enumerate() {
        let w = 90.0;
        btn(
            c,
            id,
            R::new(bx, rect.y + 8.0, w, 22.0),
            pal,
            &r.kind.to_uppercase(),
            k == st.report_sel,
            Act::Tab(k),
            "Show this deliverable's report",
        );
        bx += w + 6.0;
    }
    btn(
        c,
        id,
        R::new(rect.right() - 250.0, rect.y + 8.0, 120.0, 22.0),
        pal,
        "OPEN FOLDER",
        false,
        Act::Cmd(Cmd::OpenFolder),
        "Open the deliverables in the file manager",
    );
    btn(
        c,
        id,
        R::new(rect.right() - 124.0, rect.y + 8.0, 114.0, 22.0),
        pal,
        "OPEN HTML",
        false,
        Act::Cmd(Cmd::OpenHtml),
        "Open the HTML report in the browser",
    );
    let Some(r) = o.reports.get(st.report_sel) else {
        return;
    };
    let text = r.text();
    let lines: Vec<&str> = text.lines().collect();
    let per = ((rect.h - 50.0) / 13.0) as usize;
    let start = st.report_scroll.min(lines.len().saturating_sub(per));
    for (k, l) in lines.iter().skip(start).take(per).enumerate() {
        let warn = l.contains("[WARN]") || l.contains("[FAIL]");
        c.text(
            Face::Mono,
            8.5,
            x,
            rect.y + 40.0 + k as f32 * 13.0,
            Align::Left,
            if warn { pal.warn } else { ink(pal) },
            0.95,
            l,
        );
    }
    hit(
        id,
        R::new(rect.x, rect.y + 36.0, rect.w, rect.h - 36.0),
        Act::Seek,
        "Wheel: scroll the report",
    );
}

// ---------------------------------------------------------------- transport

fn transport(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(a) = app() else { return };
    let id = ID_TRANSPORT;
    let playing = a.ctl.playing.load(Ordering::Relaxed);
    let compare = shared.get(COMPARE).round() as usize;
    let reference = a.ctl.reference.load(Ordering::Relaxed);
    let y = rect.y + 3.0;
    btn(
        c,
        id,
        R::new(rect.x + 4.0, y, 70.0, 22.0),
        pal,
        if playing { "STOP" } else { "PLAY" },
        playing,
        Act::Cmd(Cmd::Play),
        "Play the selected track (Space in the list)",
    );
    btn(
        c,
        id,
        R::new(rect.x + 78.0, y, 70.0, 22.0),
        pal,
        "MIX A/B",
        compare == 2,
        Act::Cmd(Cmd::Ab),
        "Master or the mix, at the same loudness",
    );
    btn(
        c,
        id,
        R::new(rect.x + 152.0, y, 58.0, 22.0),
        pal,
        "REF",
        reference,
        Act::Cmd(Cmd::Ref),
        "The reference track, level matched",
    );
    let st = a.state();
    let rate = st.out_rate.max(1) as f64;
    let (pos, len) = if reference {
        (
            a.ctl.ref_pos.load(Ordering::Relaxed),
            a.ctl.ref_frames.load(Ordering::Relaxed),
        )
    } else {
        (
            a.ctl.pos.load(Ordering::Relaxed),
            a.ctl.frames.load(Ordering::Relaxed),
        )
    };
    let bar = R::new(rect.x + 218.0, rect.y + 9.0, rect.w - 330.0, 10.0);
    c.rrect_stroke(bar, 2.0, ink(pal), 0.3, 1.0);
    if len > 0 {
        let f = (pos as f64 / len as f64).clamp(0.0, 1.0) as f32;
        c.rect(
            R::new(bar.x + 1.0, bar.y + 1.0, (bar.w - 2.0) * f, bar.h - 2.0),
            pal.accent,
            0.8,
        );
    }
    hit(id, bar.grow(4.0), Act::Seek, "Click to jump");
    mono(
        c,
        rect.right() - 6.0,
        rect.y + 2.0,
        Align::Right,
        pal,
        0.95,
        &format!("{} / {}", mmss(pos as f64 / rate), mmss(len as f64 / rate)),
    );
    let dev = st.device.clone();
    c.text(
        Face::Sans,
        7.0,
        rect.right() - 6.0,
        rect.y + 15.0,
        Align::Right,
        ink(pal),
        0.6,
        &dev.to_uppercase(),
    );
}

// ---------------------------------------------------------------- mouse

/// `x`, `y` are inside the display (the kit passes them so).
pub fn help(id: u32, x: f32, y: f32, rect: R) -> Option<String> {
    find(id, x + rect.x, y + rect.y)
        .map(|(_, _, h)| h.to_string())
        .filter(|h| !h.is_empty())
}

/// `x`, `y` are inside the display (the kit passes them so).
pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let (x, y) = (x + rect.x, y + rect.y);
    let found = find(id, x, y);
    if std::env::var_os("NIRUMASTERLAB_DEBUG").is_some() {
        eprintln!(
            "mouse {id} {ev:?} at {x:.0},{y:.0}: {:?}",
            found.map(|f| f.1)
        );
    }
    match ev {
        MouseEvent::Down {
            button: 1, double, ..
        } => {
            let Some((r, act, _)) = found else {
                return false;
            };
            click(a, act, x, r, double, shared);
            a.changed();
            true
        }
        MouseEvent::Wheel { dy, shift } => {
            let step = if dy > 0.0 { 1.0 } else { -1.0 };
            match found.map(|f| f.1) {
                Some(Act::Field(Field::Num(n))) => {
                    let mut st = a.state();
                    let sel = st.selected;
                    if let Some(t) = st.project.tracks.get_mut(sel) {
                        let (s, _, _) = n.step();
                        let s = if shift { s * 0.2 } else { s };
                        let v = n.get(t) + step * s;
                        n.set(t, (v / s).round() * s);
                        st.dirty = true;
                    }
                    drop(st);
                    a.push_tone();
                }
                Some(Act::Row(_)) | None if id == ID_ALBUM => {
                    let mut st = a.state();
                    let n = st.project.tracks.len();
                    if step > 0.0 {
                        st.album_scroll = st.album_scroll.saturating_sub(1);
                    } else if st.album_scroll + ROWS < n {
                        st.album_scroll += 1;
                    }
                }
                _ if id == ID_REPORT => {
                    let mut st = a.state();
                    if step > 0.0 {
                        st.report_scroll = st.report_scroll.saturating_sub(3);
                    } else {
                        st.report_scroll += 3;
                    }
                }
                _ => return false,
            }
            a.changed();
            true
        }
        _ => false,
    }
}

fn click(a: &crate::lab::app::App, act: Act, x: f32, r: R, double: bool, shared: &Shared) {
    match act {
        Act::Row(i) => {
            let loaded = a.state().loaded;
            if loaded != Some(i) || double {
                a.select(i);
            } else {
                a.state().selected = i;
            }
            if double {
                a.ctl.seek.store(0, Ordering::Relaxed);
                a.ctl.playing.store(true, Ordering::Relaxed);
            }
        }
        Act::DdpRow(i) => {
            a.state().ddp_sel = i;
            if double {
                a.job(Job::PlayDdp(i));
            }
        }
        Act::Tab(k) => {
            let mut st = a.state();
            st.report_sel = k;
            st.report_scroll = 0;
        }
        Act::Seek => {
            let reference = a.ctl.reference.load(Ordering::Relaxed);
            let len = if reference {
                a.ctl.ref_frames.load(Ordering::Relaxed)
            } else {
                a.ctl.frames.load(Ordering::Relaxed)
            };
            let f = ((x - r.x) / r.w).clamp(0.0, 1.0) as f64;
            a.ctl.seek.store((len as f64 * f) as u64, Ordering::Relaxed);
        }
        Act::Field(f) => {
            let (label, cur) = field_text(a, f);
            a.ask(Pending::Field(f), &format!("{label}:"), &cur);
        }
        Act::Opt(o) => set_opt(a, o),
        Act::Cmd(c) => command(a, c, shared),
    }
}

fn field_text(a: &crate::lab::app::App, f: Field) -> (&'static str, String) {
    let st = a.state();
    let al = &st.project.album;
    let t = st.project.tracks.get(st.selected);
    match f {
        Field::AlbumTitle => ("ALBUM TITLE", al.title.clone()),
        Field::AlbumArtist => ("ARTIST", al.artist.clone()),
        Field::AlbumGenre => ("GENRE", al.genre.clone()),
        Field::AlbumYear => ("YEAR", al.year.clone()),
        Field::AlbumUpc => ("UPC/EAN", al.upc.clone()),
        Field::AlbumCopyright => ("COPYRIGHT", al.copyright.clone()),
        Field::AlbumComment => ("COMMENT", al.comment.clone()),
        Field::TrackTitle => ("TITLE", t.map(|t| t.title.clone()).unwrap_or_default()),
        Field::TrackArtist => ("ARTIST", t.map(|t| t.artist.clone()).unwrap_or_default()),
        Field::TrackComposer => (
            "COMPOSER",
            t.map(|t| t.composer.clone()).unwrap_or_default(),
        ),
        Field::TrackIsrc => ("ISRC", t.map(|t| t.isrc.clone()).unwrap_or_default()),
        Field::TrackSide => ("SIDE", t.map(|t| t.side.clone()).unwrap_or_default()),
        Field::TrackIndexes => (
            "INDEXES (S)",
            t.map(|t| {
                t.indexes
                    .iter()
                    .map(|v| format!("{v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default(),
        ),
        Field::Num(n) => (
            n.name(),
            t.map(|t| format!("{}", n.get(t))).unwrap_or_default(),
        ),
    }
}

fn set_opt(a: &crate::lab::app::App, o: Opt) {
    let mut st = a.state();
    let d = &mut st.project.deliver;
    match o {
        Opt::Digital => d.digital = !d.digital,
        Opt::Wav => d.wav = !d.wav,
        Opt::Flac => d.flac = !d.flac,
        Opt::Mp3 => d.mp3 = !d.mp3,
        Opt::Mp3Mode(cbr) => d.mp3_mode = if cbr { "320".into() } else { "V0".into() },
        Opt::Rate(r) => d.digital_rate = r,
        Opt::Bits(b) => d.digital_bits = b,
        Opt::DigCeil(v) => d.digital_ceiling = v as f32 / 10.0,
        Opt::Cd => d.cd = !d.cd,
        Opt::Ddp => d.ddp = !d.ddp,
        Opt::Cue => d.cue = !d.cue,
        Opt::CdText => d.cd_text = !d.cd_text,
        Opt::CdCeil(v) => d.cd_ceiling = v as f32 / 10.0,
        Opt::Vinyl => d.vinyl = !d.vinyl,
        Opt::VinylSize(s) => d.vinyl_size = s,
        Opt::VinylRpm(r) => d.vinyl_rpm = r,
        Opt::Tape => d.tape = !d.tape,
        Opt::TapeKind(k) => d.tape_kind = deliver::TAPE_KINDS[k.min(4)].into(),
        Opt::ZeroVu(v) => d.tape_zero_vu = v as f32,
        Opt::Tones => d.tape_tones = !d.tape_tones,
    }
    st.dirty = true;
}

fn command(a: &crate::lab::app::App, c: Cmd, shared: &Shared) {
    let exts: Vec<&str> = nirumasterlab_core::decode::EXTS.to_vec();
    match c {
        Cmd::AddFile => a.browse(Pending::AddTrack, "Add a mix", &exts, false, "mixes"),
        Cmd::AddFolder => a.browse(
            Pending::AddFolder,
            "Add a folder of mixes",
            &exts,
            true,
            "mixes",
        ),
        Cmd::AddRef => a.browse(
            Pending::AddReference,
            "A reference track",
            &exts,
            false,
            "references",
        ),
        Cmd::Remove => {
            let i = a.state().selected;
            a.remove_track(i);
        }
        Cmd::Up => {
            let i = a.state().selected;
            if i > 0 {
                a.move_track(i, i - 1);
            }
        }
        Cmd::Down => {
            let i = a.state().selected;
            a.move_track(i, i + 1);
        }
        Cmd::New => a.set_project(Default::default()),
        Cmd::Open => a.browse(
            Pending::OpenProject,
            "Open a project",
            &["nmlab"],
            false,
            "projects",
        ),
        Cmd::Save => a.save(),
        Cmd::SaveAs => a.browse(
            Pending::SaveFolder,
            "Save the project in",
            &[],
            true,
            "projects",
        ),
        Cmd::Play => {
            let p = !a.ctl.playing.load(Ordering::Relaxed);
            if p && a.ctl.frames.load(Ordering::Relaxed) > 0
                && a.ctl.pos.load(Ordering::Relaxed) >= a.ctl.frames.load(Ordering::Relaxed)
            {
                a.ctl.seek.store(0, Ordering::Relaxed);
            }
            a.ctl.playing.store(p, Ordering::Relaxed);
        }
        Cmd::Ab => {
            let v = if shared.get(COMPARE).round() as usize == 2 {
                1.0
            } else {
                2.0
            };
            shared.edit(COMPARE, v, niruaudio::shared::Gesture::Single);
        }
        Cmd::Ref => {
            if a.state().loaded_ref.is_none() && !a.ctl.reference.load(Ordering::Relaxed) {
                a.status("Add a reference on the ALBUM page");
            } else {
                let v = !a.ctl.reference.load(Ordering::Relaxed);
                a.ctl.reference.store(v, Ordering::Relaxed);
            }
        }
        Cmd::Render => {
            if !a.rendering.load(Ordering::Relaxed) {
                if a.state().project.tracks.is_empty() {
                    a.status("No tracks to render");
                } else {
                    a.rendering.store(true, Ordering::Relaxed);
                    a.job(Job::Render);
                }
            }
        }
        Cmd::Cancel => a.progress.cancel.store(true, Ordering::Relaxed),
        Cmd::OutFolder => a.browse(
            Pending::OutFolder,
            "Deliverables go to",
            &[],
            true,
            "deliverables",
        ),
        Cmd::Cover => a.browse(
            Pending::Cover,
            "Front cover",
            &["jpg", "jpeg", "png"],
            false,
            "covers",
        ),
        Cmd::OpenFolder | Cmd::OpenHtml => {
            let st = a.state();
            if let Some(o) = &st.outcome {
                let path = if c == Cmd::OpenFolder {
                    o.folder.clone()
                } else {
                    let k = o
                        .reports
                        .get(st.report_sel)
                        .map(|r| r.kind.clone())
                        .unwrap_or_default();
                    o.folder.join(k).join("Report.html")
                };
                let _ = std::process::Command::new("xdg-open")
                    .arg(path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
        }
        Cmd::Codec => {
            let i = a.state().selected;
            a.job(Job::Codec(i));
        }
        Cmd::OpenDdp => a.browse(
            Pending::OpenDdp,
            "A DDP image (its folder or IMAGE.DAT)",
            &["dat", "md5"],
            true,
            "ddp",
        ),
        Cmd::PlayDdp => {
            let i = a.state().ddp_sel;
            a.job(Job::PlayDdp(i));
        }
        Cmd::StopDdp => {
            a.ctl.playing.store(false, Ordering::Relaxed);
            a.ctl.reference.store(false, Ordering::Relaxed);
        }
        Cmd::ExportWav => a.browse(
            Pending::ExportDdp("wav"),
            "Export the tracks to",
            &[],
            true,
            "exports",
        ),
        Cmd::ExportFlac => a.browse(
            Pending::ExportDdp("flac"),
            "Export the tracks to",
            &[],
            true,
            "exports",
        ),
    }
}
