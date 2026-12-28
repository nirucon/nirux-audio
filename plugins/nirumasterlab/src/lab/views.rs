//! The app's pages, drawn in displays: the album (tracks, metadata, the
//! loudness overview), the track chain on the master page, the
//! deliverables with the render, the DDP reader, the reports and the
//! transport. Each draw records where its controls are; the mouse uses
//! that list (both run on the editor thread).
use crate::lab::app::{app, App, Job, Num, Pending};
use crate::lab::fields::{self, FieldId};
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
pub const ID_INSERTS: u32 = 20;

/// The amber of a warning that is not a failure.
pub const AMBER: Rgb = niruaudio::gui::textfield::WARN_AMBER;

/// What every display's look starts from: the app's change counter, the
/// render's progress and the field being edited.
pub fn look_base() -> u64 {
    let Some(a) = app() else { return 0 };
    let mut k = a
        .version
        .load(Ordering::Relaxed)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    if a.rendering.load(Ordering::Relaxed) {
        k ^= (a.progress.fraction() * 1000.0) as u64;
        k ^= a.progress.stage().len() as u64 * 31;
    }
    k
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Explicit,
    TrackCover,
    CopySettings,
    PasteSettings,
    ApplyAll,
    ReplaceMix,
    ImportMastering,
    WatchFolder,
    Recover,
    DiscardRecovery,
    Unlock,
    Collect,
    Recent,
    Queue,
    RenderQueue,
    RenderSelection,
    ClearQueue,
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
    Loop,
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
    Aac,
    Opus,
    AlbumFile,
    Adm,
    PlantDocs,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Cmd(Cmd),
    Row(usize),
    Offer(usize),
    Ignore(usize),
    RecentRow(usize),
    DdpRow(usize),
    Tab(usize),
    Opt(Opt),
    Bundle(usize),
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
    if id == ID_TRANSPORT {
        // The position at 10 Hz (the bar and the time).
        k ^= (a.ctl.pos.load(Ordering::Relaxed) / 4800).rotate_left(20);
        k ^= a.ctl.ref_pos.load(Ordering::Relaxed) / 4800;
        k ^= a.ctl.playing.load(Ordering::Relaxed) as u64 * 77;
        k ^= a.ctl.reference.load(Ordering::Relaxed) as u64 * 1313;
        k ^= shared.get(COMPARE) as u64 * 999;
    }
    if id == ID_TRACK {
        // The live checks follow the meters at 2 Hz.
        k ^= ((ui::slot(shared, ui::scope::FRAME) / 5.0) as u64).rotate_left(24);
    }
    if id == ID_DELIVER {
        k ^= shared.generation();
    }
    k
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(id);
    crate::lab::widgets::clear_hits(id);
    match id {
        ID_INSERTS => crate::lab::inserts_view::draw(c, rect, shared, pal),
        ID_ALBUM => album(c, rect, shared, pal),
        ID_TRACK => track_panel(c, rect, shared, pal),
        ID_DELIVER => deliver_page(c, rect, shared, pal),
        ID_DDP => {
            let left = R::new(rect.x, rect.y, (rect.w * 0.56).round(), rect.h);
            ddp_page(c, left, pal);
            let right = R::new(left.right() + 10.0, rect.y, rect.w - left.w - 10.0, rect.h);
            crate::lab::burn_view::draw(c, right, shared, pal);
        }
        ID_REPORT => report_page(c, rect, shared, pal),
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
        let inf = st.info(i);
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
            let Some(inf) = st.info(i) else { continue };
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
        let masters: Vec<&nirumasterlab_core::analysis::Analysis> = (0..n)
            .filter_map(|i| st.info(i))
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
                    "CONSISTENCY: LOUDNESS {lo:.1} TO {hi:.1} LUFS (SPREAD {:.1} LU), HIGHEST TRUE PEAK {tp:.1} DBTP, PEAK TO LOUDNESS (PLR) {plr_lo:.1} TO {plr_hi:.1} DB",
                    hi - lo
                ),
            );
        }
    }
    // The right panel: album and track metadata, typed in place.
    let px = rect.x + 800.0;
    let pw = rect.right() - px - 10.0;
    let al = st.project.album.clone();
    let track = st.project.tracks.get(st.selected).cloned();
    let sel = st.selected;
    let busy = match (st.busy.is_empty(), st.measuring) {
        (true, Some(i)) => format!("Measuring track {}", i + 1),
        _ => st.busy.clone(),
    };
    let offers = st.offers.clone();
    let recovery = st.recovery.clone();
    drop(st);
    let half = (pw - 8.0) / 2.0;
    let third = (pw - 16.0) / 3.0;
    let row = 35.0;
    let mut y = rect.y + 40.0;
    caption(c, px, y, pal, "ALBUM");
    y += 12.0;
    let f = |c: &mut Canvas,
             x: f32,
             y: f32,
             w: f32,
             label: &str,
             fid: FieldId,
             v: &str,
             help: &'static str| {
        fields::field(c, id, R::new(x, y, w, 30.0), pal, label, fid, v, help);
    };
    f(
        c,
        px,
        y,
        pw,
        "TITLE",
        FieldId::AlbumTitle,
        &al.title,
        "Album title (CD-Text, tags)",
    );
    y += row;
    f(
        c,
        px,
        y,
        half,
        "ARTIST",
        FieldId::AlbumArtist,
        &al.artist,
        "Album artist",
    );
    f(
        c,
        px + half + 8.0,
        y,
        half,
        "GENRE",
        FieldId::AlbumGenre,
        &al.genre,
        "Genre (tags and CD-Text)",
    );
    y += row;
    f(
        c,
        px,
        y,
        third,
        "YEAR",
        FieldId::AlbumYear,
        &al.year,
        "Release year",
    );
    f(
        c,
        px + third + 8.0,
        y,
        third,
        "RELEASE DATE",
        FieldId::AlbumRelease,
        &al.release_date,
        "YYYY-MM-DD (tags, label copy)",
    );
    f(
        c,
        px + 2.0 * (third + 8.0),
        y,
        third,
        "UPC / EAN",
        FieldId::AlbumUpc,
        &al.upc,
        "13 digit barcode (check digit verified)",
    );
    y += row;
    f(
        c,
        px,
        y,
        third,
        "LABEL",
        FieldId::AlbumLabel,
        &al.label,
        "Record label",
    );
    f(
        c,
        px + third + 8.0,
        y,
        third,
        "CATALOGUE",
        FieldId::AlbumCatalog,
        &al.catalog,
        "Catalogue number",
    );
    f(
        c,
        px + 2.0 * (third + 8.0),
        y,
        third,
        "PUBLISHER",
        FieldId::AlbumPublisher,
        &al.publisher,
        "Music publisher",
    );
    y += row;
    f(
        c,
        px,
        y,
        half,
        "(C) LINE",
        FieldId::AlbumCopyright,
        &al.copyright,
        "Copyright line (the artwork and text)",
    );
    f(
        c,
        px + half + 8.0,
        y,
        half,
        "(P) LINE",
        FieldId::AlbumPLine,
        &al.p_line,
        "Sound recording line (P)",
    );
    y += row;
    f(
        c,
        px,
        y,
        pw - 118.0,
        "COMMENT",
        FieldId::AlbumComment,
        &al.comment,
        "A comment for the tags and CD-Text",
    );
    btn(
        c,
        id,
        R::new(px + pw - 110.0, y + 11.0, 110.0, 19.0),
        pal,
        if al.cover.is_empty() {
            "COVER..."
        } else {
            "COVER SET"
        },
        !al.cover.is_empty(),
        Act::Cmd(Cmd::Cover),
        "Front cover (JPEG or PNG) for FLAC, MP3, M4A and Opus",
    );
    y += row + 6.0;
    if let Some(t) = track {
        caption(c, px, y, pal, &format!("TRACK {}", sel + 1));
        y += 12.0;
        f(
            c,
            px,
            y,
            pw - 96.0,
            "TITLE",
            FieldId::TrackTitle,
            &t.title,
            "Track title",
        );
        btn(
            c,
            id,
            R::new(px + pw - 88.0, y + 11.0, 88.0, 19.0),
            pal,
            "EXPLICIT",
            t.explicit,
            Act::Cmd(Cmd::Explicit),
            "Explicit lyrics (tags)",
        );
        y += row;
        f(
            c,
            px,
            y,
            third,
            "ARTIST",
            FieldId::TrackArtist,
            &t.artist,
            "Track artist (empty: the album's)",
        );
        f(
            c,
            px + third + 8.0,
            y,
            third,
            "COMPOSER",
            FieldId::TrackComposer,
            &t.composer,
            "Composer (CD-Text, tags)",
        );
        f(
            c,
            px + 2.0 * (third + 8.0),
            y,
            third,
            "LYRICIST",
            FieldId::TrackLyricist,
            &t.lyricist,
            "Lyricist (tags, label copy)",
        );
        y += row;
        f(
            c,
            px,
            y,
            third,
            "ISRC",
            FieldId::TrackIsrc,
            &t.isrc,
            "ISRC: CC-XXX-YY-NNNNN",
        );
        f(
            c,
            px + third + 8.0,
            y,
            third,
            "ISWC",
            FieldId::TrackIswc,
            &t.iswc,
            "ISWC: T-DDD.DDD.DDD-C",
        );
        f(
            c,
            px + 2.0 * (third + 8.0),
            y,
            third,
            "PUBLISHER",
            FieldId::TrackPublisher,
            &t.publisher,
            "Track publisher (empty: the album's)",
        );
        y += row;
        f(
            c,
            px,
            y,
            third * 0.5,
            "SIDE",
            FieldId::TrackSide,
            &t.side,
            "Vinyl or tape side (empty: auto)",
        );
        let idx = t
            .indexes
            .iter()
            .map(|v| format!("{v:.2}"))
            .collect::<Vec<_>>()
            .join(", ");
        f(
            c,
            px + third * 0.5 + 8.0,
            y,
            third * 1.5,
            "CD INDEXES (S)",
            FieldId::TrackIndexes,
            &idx,
            "Index marks, seconds after the track start",
        );
        btn(
            c,
            id,
            R::new(px + 2.0 * (third + 8.0), y + 11.0, third, 19.0),
            pal,
            if t.cover.is_empty() {
                "TRACK COVER..."
            } else {
                "TRACK COVER SET"
            },
            !t.cover.is_empty(),
            Act::Cmd(Cmd::TrackCover),
            "A cover for this track only (else the album's)",
        );
        y += row + 2.0;
        let cw = (pw - 24.0) / 4.0;
        let nums = [
            Num::Trim,
            Num::Offset,
            Num::Tilt,
            Num::Low,
            Num::Air,
            Num::Gap,
            Num::Crossfade,
            Num::FadeIn,
            Num::FadeOut,
            Num::Start,
            Num::End,
            Num::Marker,
        ];
        track_fields(c, id, px, y, cw, row, 4, &nums, &t, pal);
        y += 3.0 * row + 4.0;
        let bw = (pw - 16.0) / 3.0;
        for (k, (label, cmd, help)) in [
            (
                "COPY SETTINGS",
                Cmd::CopySettings,
                "Copy this track's chain, repair and inserts (Ctrl+C)",
            ),
            (
                "PASTE",
                Cmd::PasteSettings,
                "Paste them onto this track (Ctrl+V)",
            ),
            (
                "TO ALL TRACKS",
                Cmd::ApplyAll,
                "This track's chain, repair and inserts on every track",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            btn(
                c,
                id,
                R::new(px + k as f32 * (bw + 8.0), y, bw, 20.0),
                pal,
                label,
                false,
                Act::Cmd(cmd),
                help,
            );
        }
        y += 26.0;
        for (k, (label, cmd, help)) in [
            (
                "REPLACE MIX...",
                Cmd::ReplaceMix,
                "A new render of the mix; every setting and edit kept",
            ),
            (
                "IMPORT MASTERING...",
                Cmd::ImportMastering,
                "Master settings and the album level of another project (side A for side B)",
            ),
            (
                "WATCH FOLDER...",
                Cmd::WatchFolder,
                "Offer new renders from a folder (REAPER's Renders)",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            btn(
                c,
                id,
                R::new(px + k as f32 * (bw + 8.0), y, bw, 20.0),
                pal,
                label,
                false,
                Act::Cmd(cmd),
                help,
            );
        }
        y += 26.0;
    }
    // New mixes from the watch folder, a level lock, recovery.
    let mut ny = y;
    for (t, path) in offers.iter().take(2) {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let line = fit(
            c,
            &format!("New mix for track {}: {name}", t + 1),
            9.0,
            pw - 150.0,
        );
        c.text(
            Face::Sans,
            9.0,
            px,
            ny + 4.0,
            Align::Left,
            pal.accent,
            1.0,
            &line,
        );
        btn(
            c,
            id,
            R::new(px + pw - 140.0, ny, 66.0, 19.0),
            pal,
            "USE IT",
            true,
            Act::Offer(*t),
            "Replace the track's mix with this render",
        );
        btn(
            c,
            id,
            R::new(px + pw - 70.0, ny, 66.0, 19.0),
            pal,
            "IGNORE",
            false,
            Act::Ignore(*t),
            "Keep the current mix",
        );
        ny += 22.0;
    }
    if let Some(rp) = recovery {
        let line = fit(
            c,
            &format!("Unsaved work was found: {}", rp.display()),
            9.0,
            pw - 150.0,
        );
        c.text(
            Face::Sans,
            9.0,
            px,
            ny + 4.0,
            Align::Left,
            pal.warn,
            1.0,
            &line,
        );
        btn(
            c,
            id,
            R::new(px + pw - 140.0, ny, 66.0, 19.0),
            pal,
            "RECOVER",
            true,
            Act::Cmd(Cmd::Recover),
            "Open the recovered project",
        );
        btn(
            c,
            id,
            R::new(px + pw - 70.0, ny, 66.0, 19.0),
            pal,
            "DISCARD",
            false,
            Act::Cmd(Cmd::DiscardRecovery),
            "Throw it away",
        );
        ny += 22.0;
    }
    let lock = app().and_then(|a| a.state().project.level_lock.clone());
    if let Some(l) = lock {
        let line = format!(
            "Album level locked to {} (input {:+.1} dB, drive {:+.1} dB)",
            l.from, l.auto_in, l.drive
        );
        let line = fit(c, &line, 9.0, pw - 80.0);
        c.text(
            Face::Sans,
            9.0,
            px,
            ny + 4.0,
            Align::Left,
            ink(pal),
            0.9,
            &line,
        );
        btn(
            c,
            id,
            R::new(px + pw - 70.0, ny, 66.0, 19.0),
            pal,
            "UNLOCK",
            true,
            Act::Cmd(Cmd::Unlock),
            "Find the album level from this project again",
        );
    }
    if !busy.is_empty() {
        caption(c, px, rect.bottom() - 12.0, pal, &busy.to_uppercase());
    }
}

// ---------------------------------------------------------------- track panel (master page)

/// The track chain's numbers (before the album chain).
pub const CHAIN_NUMS: [Num; 5] = [Num::Trim, Num::Offset, Num::Tilt, Num::Low, Num::Air];

/// A value of a track's number as both pages show it.
pub fn num_text(num: Num, v: f64) -> String {
    if num.unit() == "s" {
        format!("{v:.2} s")
    } else {
        format!("{v:+.1} {}", num.unit())
    }
}

/// A track's number fields in a grid: the one component for the track
/// chain on the Album page (with the timing) and on the Master page.
#[allow(clippy::too_many_arguments)]
fn track_fields(
    c: &mut Canvas,
    id: u32,
    x: f32,
    y: f32,
    w: f32,
    row: f32,
    cols: usize,
    nums: &[Num],
    t: &nirumasterlab_core::project::Track,
    pal: &Palette,
) {
    for (k, num) in nums.iter().enumerate() {
        let (col, r) = (k % cols, k / cols);
        fields::field(
            c,
            id,
            R::new(x + col as f32 * (w + 8.0), y + r as f32 * row, w, 30.0),
            pal,
            num.name(),
            FieldId::Num(*num),
            &num_text(*num, num.get(t)),
            num.help(),
        );
    }
}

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
    let inf = st.info(st.selected);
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
    let busy = match (st.busy.is_empty(), st.measuring) {
        (true, Some(i)) => format!("Measuring track {}", i + 1),
        _ => st.busy.clone(),
    };
    if !busy.is_empty() {
        caption(c, x, rect.y + 62.0, pal, &busy.to_uppercase());
    }
    let fx = rect.x + 520.0;
    let w = (rect.right() - fx - 12.0 - 4.0 * 8.0) / 5.0;
    // The same fields as the Album page's (one component, `track_fields`).
    track_fields(c, id, fx, rect.y + 14.0, w, 0.0, 5, &CHAIN_NUMS, t, pal);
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
    for (k, (lvl, text)) in ui::live_checks(shared).into_iter().take(6).enumerate() {
        let (tag, col) = match lvl {
            0 => ("OK", ink(pal)),
            1 => ("CHECK", pal.warn),
            2 => ("FIX", pal.warn),
            _ => ("NOTE", ink(pal)),
        };
        let cx = x + (k / 3) as f32 * 560.0;
        let y = rect.y + 98.0 + (k % 3) as f32 * 15.0;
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
    let lay = st.layout();
    let lengths: Vec<f64> = lay.tracks.iter().map(|s| s.end - s.start).collect();
    let total = lay.total;
    let explicit: Vec<String> = st.project.tracks.iter().map(|t| t.side.clone()).collect();
    drop(st);
    let cw = (rect.w - 50.0) / 4.0;
    // One-click bundles above the cards.
    {
        let cur = nirumasterlab_core::easy::Bundle::detect(&d);
        caption(c, rect.x + 12.0, rect.y + 13.0, pal, "ONE CLICK");
        let mut bx = rect.x + 76.0;
        for (k, b) in nirumasterlab_core::easy::Bundle::ALL
            .into_iter()
            .enumerate()
        {
            let name = b.name().to_uppercase();
            let w = c.text_width(Face::Sans, 8.0, &name, 0.7) + 26.0;
            btn(
                c,
                id,
                R::new(bx, rect.y + 6.0, w, 22.0),
                pal,
                &name,
                cur == Some(b),
                Act::Bundle(k),
                b.help(),
            );
            bx += w + 4.0;
        }
    }
    let cy = rect.y + 36.0;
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
            (
                "32F",
                d.digital_bits == 32,
                Opt::Bits(32),
                "32-bit float WAV, the master undithered (FLAC stays 24-bit)",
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
    // More formats, names and the queue.
    let ey = cy + ch + 8.0;
    let ex = rect.x + 10.0;
    let mut bx = ex;
    for (name, lit, opt, help) in [
        (
            "AAC / M4A",
            d.aac,
            Opt::Aac,
            "AAC in M4A with tags and cover (ffmpeg)",
        ),
        (
            "OPUS",
            d.opus,
            Opt::Opus,
            "Opus in Ogg with tags and cover (ffmpeg)",
        ),
        (
            "ALBUM AS ONE FILE",
            d.album_file,
            Opt::AlbumFile,
            "The whole album as one WAV with track markers, and a CUE",
        ),
        (
            "STREAMING CHECK",
            d.adm_report,
            Opt::Adm,
            "Encodes to AAC and back like Apple's Digital Masters (ADM) check: true peak and clipping after it",
        ),
        (
            "CD PLANT PAPERS",
            d.plant_docs,
            Opt::PlantDocs,
            "For the pressing plant: the PQ sheet (track starts), ISRC list and label copy",
        ),
    ] {
        let w = 26.0 + c.text_width(Face::Sans, 8.0, name, 0.7);
        btn(
            c,
            id,
            R::new(bx, ey + 11.0, w, 20.0),
            pal,
            name,
            lit,
            Act::Opt(opt),
            help,
        );
        bx += w + 4.0;
    }
    caption(c, ex, ey, pal, "MORE");
    fields::field(
        c,
        id,
        R::new(bx + 6.0, ey, 64.0, 31.0),
        pal,
        "AAC KBPS",
        FieldId::AacKbps,
        &format!("{}", d.aac_kbps),
        "AAC bit rate",
    );
    fields::field(
        c,
        id,
        R::new(bx + 76.0, ey, 64.0, 31.0),
        pal,
        "OPUS KBPS",
        FieldId::OpusKbps,
        &format!("{}", d.opus_kbps),
        "Opus bit rate",
    );
    fields::field(
        c,
        id,
        R::new(bx + 146.0, ey, (rect.right() - bx - 156.0).max(120.0), 31.0),
        pal,
        "FILE NAMES",
        FieldId::NameTemplate,
        &d.name_template,
        "{n} {title} {artist} {album} {isrc} {year} {side} {catalog}",
    );
    let ry = cy + ch + 52.0;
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
    let folder = fit(
        c,
        &folder.to_string_lossy(),
        9.5,
        // Up to COLLECT..., the leftmost of the five buttons on the right.
        (rect.w - 912.0).max(80.0),
    );
    let qn = a.state().queue.len();
    let has_range = a.state().range.is_some();
    let mut qx = rect.right() - 290.0;
    for (label, cmd, help) in [
        (
            if qn > 0 {
                "RENDER QUEUE"
            } else {
                "QUEUE EMPTY"
            },
            Cmd::RenderQueue,
            "Render every queued job, one after the other",
        ),
        (
            "ADD TO QUEUE",
            Cmd::Queue,
            "Queue this project as it is now (with the timeline range, if one is selected)",
        ),
        (
            if has_range {
                "RENDER RANGE"
            } else {
                "RENDER TRACK"
            },
            Cmd::RenderSelection,
            "Only the timeline's selected range, or else the selected track",
        ),
        (
            "COLLECT...",
            Cmd::Collect,
            "Copy every source into one folder with the project (backup, another computer)",
        ),
    ] {
        qx -= 116.0;
        btn(
            c,
            id,
            R::new(qx, ry, 112.0, 24.0),
            pal,
            label,
            cmd == Cmd::RenderQueue && qn > 0,
            Act::Cmd(cmd),
            help,
        );
    }
    if qn > 0 {
        caption(
            c,
            rect.right() - 290.0,
            ry + 50.0,
            pal,
            &format!("{qn} JOBS QUEUED"),
        );
    }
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
            let line = fit(c, &first, 9.5, rect.w * 0.62 - 130.0);
            txt(c, rect.x + 120.0, y, pal, 0.85, &line);
            y += 15.0;
        }
    }
    let lines = st.codec_lines.clone();
    drop(st);
    // Listening through a codec, then the codec check's lines.
    let cx = rect.x + rect.w * 0.62;
    let panel = R::new(cx, ry + 60.0, rect.right() - cx - 10.0, 90.0);
    crate::lab::codec_view::draw_panel(c, panel, shared, pal, ID_DELIVER);
    if !lines.is_empty() {
        let mut cy2 = panel.bottom() + 8.0;
        caption(c, cx, cy2, pal, "CODEC CHECK (SELECTED TRACK)");
        for l in &lines {
            cy2 += 15.0;
            if cy2 > rect.bottom() - 12.0 {
                break;
            }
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
        ("PERFORMER", 500.0),
        ("MORE", 600.0),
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
        let title = fit(c, &t.title, 9.5, 130.0);
        txt(c, x + 360.0, y, pal, 1.0, &title);
        let perf = fit(c, &t.performer, 9.5, 90.0);
        txt(c, x + 500.0, y, pal, 0.9, &perf);
        mono(c, x + 600.0, y, Align::Left, pal, 0.8, &more.join(" "));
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

fn report_page(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(a) = app() else { return };
    let id = ID_REPORT;
    let x = rect.x + 10.0;
    // 0.15: each track's loudness over time, its range, the platforms.
    let lb = R::new(rect.right() - 376.0, rect.y + 8.0, 120.0, 22.0);
    crate::lab::loudness_view::draw_toggle(c, lb, pal, id);
    let loud = crate::lab::loudness_view::on();
    let loud_rect = R::new(rect.x, rect.y + 40.0, rect.w, rect.h - 44.0);
    if loud && a.state().outcome.is_none() {
        crate::lab::loudness_view::draw(c, loud_rect, shared, pal);
        return;
    }
    let st = a.state();
    if st.outcome.is_some() {
        crate::lab::loudness_view::draw_open_pdf(
            c,
            R::new(rect.right() - 376.0 - 126.0, rect.y + 8.0, 120.0, 22.0),
            pal,
            id,
        );
    }
    let Some(o) = &st.outcome else {
        txt(
            c,
            x,
            rect.y + 20.0,
            pal,
            0.75,
            "Render on the DELIVER page; each deliverable's report (measurements, checks, files",
        );
        txt(c, x, rect.y + 36.0, pal, 0.75, "and MD5 checksums) shows here and is saved as Report.txt, .html and .pdf next to the files. LOUDNESS: each track's loudness now.");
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
            k == st.report_sel && !loud,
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
    if loud {
        drop(st);
        crate::lab::loudness_view::draw(c, loud_rect, shared, pal);
        return;
    }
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
        R::new(rect.x + 4.0, y, 56.0, 22.0),
        pal,
        if playing { "STOP" } else { "PLAY" },
        playing,
        Act::Cmd(Cmd::Play),
        "Play the selected track (Space in the list)",
    );
    btn(
        c,
        id,
        R::new(rect.x + 64.0, y, 84.0, 22.0),
        pal,
        match compare {
            2 => "BEFORE",
            1 => "AFTER =",
            _ => "BEFORE/AFTER",
        },
        compare != 0,
        Act::Cmd(Cmd::Ab),
        "Before or after at equal loudness (B; Shift+B off)",
    );
    btn(
        c,
        id,
        R::new(rect.x + 152.0, y, 42.0, 22.0),
        pal,
        "REF",
        reference,
        Act::Cmd(Cmd::Ref),
        "The reference track, level matched",
    );
    btn(
        c,
        id,
        R::new(rect.x + 198.0, y, 48.0, 22.0),
        pal,
        "LOOP",
        a.looping(),
        Act::Cmd(Cmd::Loop),
        "Loop the loudest 15 s of the track (L); drag on the bar to choose",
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
    // The position bar takes what the buttons and the time leave.
    let bar = R::new(
        rect.x + 254.0,
        rect.y + 9.0,
        (rect.w - 254.0 - 104.0).max(40.0),
        10.0,
    );
    let dev = st.device.clone();
    drop(st);
    crate::lab::listen_view::draw_bar(c, bar, pal);
    hit(
        id,
        bar.grow(4.0),
        Act::Seek,
        "Click to jump; drag to loop that range",
    );
    mono(
        c,
        rect.right() - 6.0,
        rect.y + 2.0,
        Align::Right,
        pal,
        0.95,
        &format!("{} / {}", mmss(pos as f64 / rate), mmss(len as f64 / rate)),
    );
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
    if id == ID_DELIVER && crate::lab::codec_view::mouse_panel(id, ev, x, y) {
        return true;
    }
    if id == ID_REPORT && crate::lab::loudness_view::mouse(id, ev, x, y) {
        return true;
    }
    if id == ID_TRANSPORT && crate::lab::listen_view::bar_mouse(ev, x, y) {
        a.changed();
        return true;
    }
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
            if let Some((_, crate::lab::widgets::Act::Field(f), _)) =
                crate::lab::widgets::find(id, x, y)
            {
                return wheel_field(a, f, dy, shift);
            }
            match found.map(|f| f.1) {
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
            a.select(i);
            if double {
                a.seek_track(i);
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
            crate::lab::loudness_view::set(false);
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
            let to = (len as f64 * f) as u64;
            if reference {
                a.ctl.ref_seek.store(to, Ordering::Relaxed);
            } else {
                a.ctl.seek.store(to, Ordering::Relaxed);
                a.ctl.pos.store(to, Ordering::Relaxed);
            }
        }
        Act::Offer(t) => {
            let path = a
                .state()
                .offers
                .iter()
                .find(|o| o.0 == t)
                .map(|o| o.1.clone());
            if let Some(p) = path {
                a.replace_mix(t, 0, &p);
            }
        }
        Act::Ignore(t) => a.state().offers.retain(|o| o.0 != t),
        Act::RecentRow(k) => {
            let p = a.state().recent.get(k).cloned();
            if let Some(p) = p {
                a.open_project(&p);
            }
        }
        Act::Opt(o) => set_opt(a, o),
        Act::Bundle(k) => a.apply_bundle(nirumasterlab_core::easy::Bundle::ALL[k.min(6)]),
        Act::Cmd(c) => command(a, c, shared),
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
        Opt::Aac => d.aac = !d.aac,
        Opt::Opus => d.opus = !d.opus,
        Opt::AlbumFile => d.album_file = !d.album_file,
        Opt::Adm => d.adm_report = !d.adm_report,
        Opt::PlantDocs => d.plant_docs = !d.plant_docs,
    }
    st.dirty = true;
}

pub fn command(a: &App, c: Cmd, shared: &Shared) {
    let exts: Vec<&str> = nirumasterlab_core::decode::EXTS.to_vec();
    match c {
        Cmd::Explicit => {
            let sel = a.state().selected;
            a.edit("Explicit", |p, _| {
                if let Some(t) = p.tracks.get_mut(sel) {
                    t.explicit = !t.explicit;
                }
            });
        }
        Cmd::TrackCover => a.browse(
            Pending::TrackCover,
            "A cover for this track",
            &["jpg", "jpeg", "png"],
            false,
            "covers",
        ),
        Cmd::CopySettings => a.copy_settings(),
        Cmd::PasteSettings => {
            let sel = a.state().selected;
            a.paste_settings(Some(sel));
        }
        Cmd::ApplyAll => a.apply_to_all(),
        Cmd::ReplaceMix => {
            let sel = a.state().selected;
            a.browse(
                Pending::ReplaceMix(sel, 0),
                "The new mix",
                &exts,
                false,
                "mixes",
            );
        }
        Cmd::ImportMastering => a.browse(
            Pending::ImportMastering,
            "Import the mastering of a project",
            &["nmlab"],
            false,
            "projects",
        ),
        Cmd::WatchFolder => a.browse(
            Pending::WatchFolder,
            "Watch this folder for new mixes",
            &[],
            true,
            "watch",
        ),
        Cmd::Recover => {
            let r = a.state().recovery.take();
            if let Some(r) = r {
                match nirumasterlab_core::project::Project::load(&r) {
                    Ok(mut p) => {
                        let from =
                            std::fs::read_to_string(r.with_extension("from")).unwrap_or_default();
                        p.path = if from.trim().is_empty() {
                            None
                        } else {
                            Some(std::path::PathBuf::from(from.trim()))
                        };
                        a.set_project(p);
                        a.state().dirty = true;
                        a.status("Recovered: save it to keep it");
                    }
                    Err(e) => a.status(&e),
                }
                let _ = std::fs::remove_file(&r);
                let _ = std::fs::remove_file(r.with_extension("from"));
            }
        }
        Cmd::DiscardRecovery => {
            let r = a.state().recovery.take();
            if let Some(r) = r {
                let _ = std::fs::remove_file(&r);
                let _ = std::fs::remove_file(r.with_extension("from"));
            }
        }
        Cmd::Unlock => a.edit("Unlock level", |p, _| p.level_lock = None),
        Cmd::Collect => a.browse(
            Pending::CollectTo,
            "Collect every file into this folder",
            &[],
            true,
            "collect",
        ),
        Cmd::Recent => {}
        Cmd::Queue => {
            let p = a.project_now();
            let sel = a.state().range;
            let label = format!(
                "{}{}",
                if p.album.title.is_empty() {
                    "Album"
                } else {
                    &p.album.title
                },
                if sel.is_some() { " (range)" } else { "" }
            );
            a.state().queue.push(crate::lab::app::Queued {
                label,
                project: p,
                selection: sel.map(|(x0, x1)| nirumasterlab_core::render::Selection::Range {
                    start: x0,
                    end: x1,
                }),
            });
            a.status("Added to the render queue");
        }
        Cmd::RenderQueue => {
            if a.state().queue.is_empty() {
                a.status("The queue is empty: ADD TO QUEUE first");
            } else if !a.rendering.load(Ordering::Relaxed) {
                a.rendering.store(true, Ordering::Relaxed);
                a.job(Job::RenderQueue);
            }
        }
        Cmd::RenderSelection => {
            let (range, sel) = {
                let st = a.state();
                (st.range, st.selected)
            };
            let selection = match range {
                Some((x0, x1)) => {
                    nirumasterlab_core::render::Selection::Range { start: x0, end: x1 }
                }
                None => nirumasterlab_core::render::Selection::Tracks(vec![sel]),
            };
            a.state().queue.insert(
                0,
                crate::lab::app::Queued {
                    label: "Selection".into(),
                    project: a.project_now(),
                    selection: Some(selection),
                },
            );
            if !a.rendering.load(Ordering::Relaxed) {
                a.rendering.store(true, Ordering::Relaxed);
                a.job(Job::RenderQueue);
            }
        }
        Cmd::ClearQueue => a.state().queue.clear(),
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
        Cmd::New => {
            a.new_project();
            if !crate::lab::prefs::get().skip_quickstart {
                crate::lab::set_page(shared, crate::lab::PAGE_START);
            }
        }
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
            // Before and after at the same loudness: the louder one is
            // turned down to the other (nothing is raised, nothing clips).
            let before = shared.get(COMPARE).round() as usize != 2;
            shared.edit(
                COMPARE,
                if before { 2.0 } else { 1.0 },
                niruaudio::shared::Gesture::Single,
            );
            a.status(if before {
                "BEFORE: the mix (B for after, Shift+B to leave)"
            } else {
                "AFTER: the master at the mix's loudness (B for before)"
            });
        }
        Cmd::Loop => a.toggle_loop(),
        Cmd::Ref => {
            if a.state().loaded_ref.is_none() && !a.ctl.reference.load(Ordering::Relaxed) {
                a.status("Add a reference on the ALBUM page");
            } else {
                let v = !a.ctl.reference.load(Ordering::Relaxed);
                if v {
                    // The same place in the song as the master.
                    let frames = a.ctl.ref_frames.load(Ordering::Relaxed);
                    crate::lab::refs::sync_position(a, frames);
                }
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

/// The wheel over a number field: one step (Shift: a fifth of it); a
/// whole turn of steps is one undo step per field.
pub fn wheel_field(a: &App, f: FieldId, dy: f32, shift: bool) -> bool {
    if fields::editing() == Some(f) {
        return true;
    }
    let step = if dy > 0.0 { 1.0 } else { -1.0 };
    let fine = if shift { 0.2 } else { 1.0 };
    match f {
        FieldId::Num(n) => {
            let sel = a.state().selected;
            let (s, _, _) = n.step();
            let s = s * fine;
            a.edit(n.name(), |p, _| {
                if let Some(t) = p.tracks.get_mut(sel) {
                    let v = n.get(t) + step * s;
                    n.set(t, (v / s).round() * s);
                }
            });
        }
        FieldId::ClipGain => {
            let c = a.state().clip.unwrap_or((a.state().selected, 0));
            a.edit("Clip gain", |p, _| {
                let g = p
                    .tracks
                    .get(c.0)
                    .and_then(|t| t.all_clips().get(c.1).map(|x| x.gain))
                    .unwrap_or(0.0);
                nirumasterlab_core::timeline::set_gain(
                    p,
                    c.0,
                    c.1,
                    g + step as f32 * 0.5 * fine as f32,
                );
            });
        }
        FieldId::MonVolume
        | FieldId::MonRefDbfs
        | FieldId::MonRefSpl
        | FieldId::MonTargetSpl
        | FieldId::MonDim => {
            let m = crate::lab::monitor::shared();
            let x = match f {
                FieldId::MonVolume => &m.volume,
                FieldId::MonRefDbfs => &m.ref_dbfs,
                FieldId::MonRefSpl => &m.ref_spl,
                FieldId::MonTargetSpl => &m.target_spl,
                _ => &m.dim_db,
            };
            x.set(((x.get() + step as f32 * fine as f32 * 0.5) * 10.0).round() / 10.0);
            m.save();
        }
        _ => return false,
    }
    a.changed();
    true
}

/// Keys on the Album page.
pub fn album_key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
    use niruaudio::gui::keys::Key;
    let Some(a) = app() else { return false };
    let (sel, n) = {
        let st = a.state();
        (st.selected, st.project.tracks.len())
    };
    match ev.key {
        Some(Key::Up) if sel > 0 => {
            if ev.alt {
                a.move_track(sel, sel - 1);
            } else {
                a.select(sel - 1);
            }
        }
        Some(Key::Down) if sel + 1 < n => {
            if ev.alt {
                a.move_track(sel, sel + 1);
            } else {
                a.select(sel + 1);
            }
        }
        Some(Key::Enter) => {
            a.seek_track(sel);
            a.ctl.playing.store(true, Ordering::Relaxed);
        }
        Some(Key::Delete) => command(a, Cmd::Remove, shared),
        // 0.60: hear the join after the selected track.
        _ if !ev.ctrl && !ev.alt && ev.ch().map(|c| c.to_ascii_lowercase()) == Some('j') => {
            let last = {
                let st = a.state();
                st.project.tracks.get(sel).map(|t| t.songs() - 1)
            };
            if let Some(k) = last {
                a.state().marker = None;
                a.listen_join_at(sel, k);
            }
        }
        _ => return false,
    }
    a.changed();
    true
}
