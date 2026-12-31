//! The PACKS page (choose an instrument pack, its articulation, how it
//! sustains, and each sample's loop) and the PLAY display in MULTI mode.
use super::drumpack::{self, DrumPack};
use super::home::{self, Entry};
use super::inst::{Inst, L_AUTO, L_FILE, L_NONE, L_OFF, L_USER};
use super::{
    find, Status, View, SLOT_LOOPS, SLOT_PACK, SLOT_PACK_ABS, SLOT_PIECE, SLOT_PIECE_MAP, V_LOADED,
    V_LOADING,
};
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{self as kit, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{BrowseRequest, Gesture, Shared};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// What the page remembers between frames.
#[derive(Default)]
pub struct PageState {
    pub entries: Vec<Entry>,
    pub scanned: bool,
    pub sel: Option<usize>,
    pub scroll: usize,
    pub hover: Option<Act>,
    /// The sample the loop view shows (index into the instrument's).
    pub loop_sel: usize,
    /// Dragging a loop marker: 0 start, 1 end.
    pub drag: Option<u8>,
    pub gen: u64,
    /// A drum pack opened in the list (its pieces under it), read once,
    /// and the piece chosen in it.
    pub open: Option<(usize, Arc<DrumPack>)>,
    pub piece: Option<usize>,
}

/// A row of the list: a pack, or a piece of the opened drum pack.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RowRef {
    Pack(usize),
    Piece(usize),
}

fn rows_of(ps: &PageState) -> Vec<RowRef> {
    let mut v = Vec::new();
    for i in 0..ps.entries.len() {
        v.push(RowRef::Pack(i));
        if let Some((o, d)) = &ps.open {
            if *o == i {
                v.extend((0..d.pieces.len()).map(RowRef::Piece));
            }
        }
    }
    v
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Select(usize),
    /// A piece of the opened drum pack.
    Piece(usize),
    /// Drum pieces: the layer crossfade, the velocity curve, round
    /// robins in turn, CC4.
    XfadeDown,
    XfadeUp,
    CurveDown,
    CurveUp,
    RrMode,
    Cc4,
    Load,
    Rescan,
    Other,
    Choice(usize),
    WheelXf,
    Sustain(usize),
    ZonePrev,
    ZoneNext,
    LoopAuto,
    LoopOff,
    XfDown,
    XfUp,
    Wave,
}

enum It {
    Panel(R, &'static str),
    Button(R, String, bool, Act),
    Text(f32, f32, Align, f32, String),
    Row(R, RowRef),
    Loop(R),
}

const ROW_H: f32 = 22.0;

fn note_name(k: f32) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let k = k.round().clamp(0.0, 127.0) as i32;
    format!("{}{}", N[(k % 12) as usize], k / 12 - 1)
}

fn mb(b: u64) -> String {
    let m = b as f64 / (1 << 20) as f64;
    if m >= 1024.0 {
        format!("{:.1} GB", m / 1024.0)
    } else {
        format!("{m:.0} MB")
    }
}

/// The samples of the chosen articulation, in key order (the loop view
/// steps through them).
pub fn loop_samples(inst: &Inst, shared: &Shared) -> Vec<usize> {
    let choice = shared.get(ARTICULATION).max(0.0) as usize;
    let wheel = shared.get(WHEEL_XF) >= 0.5;
    let mut v: Vec<(f32, u8, usize)> = Vec::new();
    for &a in inst.playing(choice, wheel) {
        let Some(art) = inst.arts.get(a as usize) else {
            continue;
        };
        for &z in &art.list {
            let z = &inst.zones[z as usize];
            if !v.iter().any(|x| x.2 == z.sample as usize) {
                v.push((z.center, z.lovel, z.sample as usize));
            }
        }
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|x| x.2).collect()
}

fn items(st: &Status, ps: &PageState, view: &View, shared: &Shared, rect: R) -> Vec<It> {
    let mut out = Vec::new();
    let left = R::new(rect.x, rect.y, 372.0, rect.h);
    let rx = rect.x + 384.0;
    let rw = rect.w - 384.0;
    out.push(It::Panel(left, "INSTRUMENT PACKS"));
    let home = home::home();
    out.push(It::Text(
        left.x + 10.0,
        left.y + 22.0,
        Align::Left,
        7.5,
        format!(
            "HOME  {}",
            niruaudio::preset::portable_path(&home.to_string_lossy())
        ),
    ));
    let list_top = left.y + 40.0;
    let rows = ((left.h - 40.0 - 44.0) / ROW_H) as usize;
    if ps.entries.is_empty() {
        out.push(It::Text(
            left.cx(),
            list_top + 30.0,
            Align::Center,
            8.5,
            "NO PACKS FOUND HERE".into(),
        ));
        out.push(It::Text(
            left.cx(),
            list_top + 48.0,
            Align::Center,
            7.5,
            "Put pack folders in the home, or choose one".into(),
        ));
    }
    let all = rows_of(ps);
    for (k, i) in (ps.scroll..all.len()).take(rows).enumerate() {
        out.push(It::Row(
            R::new(
                left.x + 6.0,
                list_top + k as f32 * ROW_H,
                left.w - 12.0,
                ROW_H - 2.0,
            ),
            all[i],
        ));
    }
    let by = left.bottom() - 34.0;
    out.push(It::Button(
        R::new(left.x + 10.0, by, 110.0, 24.0),
        "RESCAN".into(),
        false,
        Act::Rescan,
    ));
    out.push(It::Button(
        R::new(left.x + 128.0, by, 140.0, 24.0),
        "OTHER FOLDER...".into(),
        false,
        Act::Other,
    ));
    // The chosen entry.
    let det = R::new(rx, rect.y, rw, 132.0);
    out.push(It::Panel(det, "PACK"));
    if let Some(e) = ps.sel.and_then(|i| ps.entries.get(i)) {
        out.push(It::Text(
            det.x + 10.0,
            det.y + 22.0,
            Align::Left,
            11.0,
            e.name.clone(),
        ));
        let mut y = det.y + 42.0;
        if !e.source.is_empty() {
            out.push(It::Text(
                det.x + 10.0,
                y,
                Align::Left,
                8.0,
                e.source.clone(),
            ));
            y += 14.0;
        }
        if !e.description.is_empty() {
            let d: String = e.description.chars().take(90).collect();
            out.push(It::Text(det.x + 10.0, y, Align::Left, 7.5, d));
            y += 14.0;
        }
        let arts = if let Some((_, d)) = ps.open.as_ref().filter(|o| e.drum && ps.sel == Some(o.0))
        {
            let kits: Vec<&str> = d.kits.iter().map(|k| k.name.as_str()).collect();
            match ps.piece.and_then(|j| d.pieces.get(j)) {
                Some(p) => format!(
                    "PIECE {}  {} LAYERS  {} RR  {}",
                    p.label,
                    p.layers(),
                    p.takes(),
                    p.key_text()
                ),
                None if kits.is_empty() => format!("DRUM PACK  {} PIECES", d.pieces.len()),
                None => format!(
                    "DRUM PACK  {} PIECES  KIT MAPS {}",
                    d.pieces.len(),
                    kits.join(", ")
                ),
            }
        } else if e.drum {
            "DRUM PACK: OPEN IT TO SEE ITS PIECES".to_string()
        } else if e.arts.is_empty() {
            "ONE ARTICULATION".to_string()
        } else {
            format!("ARTICULATIONS  {}", e.arts.join(", "))
        };
        out.push(It::Text(det.x + 10.0, y, Align::Left, 7.5, arts));
        y += 14.0;
        out.push(It::Text(
            det.x + 10.0,
            y,
            Align::Left,
            7.5,
            format!(
                "{}  {} FILES  {}",
                e.format.to_uppercase(),
                e.files,
                mb(e.bytes)
            ),
        ));
        out.push(It::Button(
            R::new(det.right() - 100.0, det.y + 16.0, 90.0, 26.0),
            "LOAD".into(),
            view.dir == e.dir && view.state == V_LOADED && (!e.drum || view.drum),
            Act::Load,
        ));
    } else {
        out.push(It::Text(
            det.cx(),
            det.cy(),
            Align::Center,
            8.0,
            "CHOOSE A PACK ON THE LEFT".into(),
        ));
    }
    // What plays.
    let pl = R::new(rx, det.bottom() + 8.0, rw, 128.0);
    out.push(It::Panel(pl, "PLAYING"));
    let head = match view.state {
        V_LOADED => format!(
            "{}  {} SAMPLES  {} LAYERS{}  {}",
            view.name,
            view.samples,
            view.layers.max(1),
            if view.takes > 1 {
                format!("  {} ROUND ROBINS", view.takes)
            } else {
                String::new()
            },
            if view.streaming {
                format!("{} IN RAM, STREAMS", mb(view.ram_bytes as u64))
            } else {
                mb(view.ram_bytes as u64)
            }
        ),
        V_LOADING => format!("{}  ({:.0} %)", view.message, view.progress * 100.0),
        _ if !view.message.is_empty() => view.message.clone(),
        _ => "NO PACK LOADED".into(),
    };
    out.push(It::Text(pl.x + 10.0, pl.y + 22.0, Align::Left, 8.0, head));
    let drum = st
        .inst()
        .and_then(|i| i.drum.as_ref().map(|d| d.desc.clone()));
    if let (true, Some(d)) = (view.state == V_LOADED, drum.as_ref()) {
        let keys: Vec<String> = d
            .arts
            .iter()
            .map(|(n, k, _, _)| {
                if k.is_empty() {
                    format!("{} EVERY KEY", n.to_uppercase())
                } else {
                    format!(
                        "{} {}",
                        n.to_uppercase(),
                        k.iter()
                            .map(|x| note_name(*x as f32) + &format!("/{x}"))
                            .collect::<Vec<_>>()
                            .join("+")
                    )
                }
            })
            .collect();
        // The articulations and their keys, two lines at most.
        let mut line = String::new();
        let mut y = pl.y + 38.0;
        for k in keys {
            if line.len() + k.len() > 70 && !line.is_empty() {
                out.push(It::Text(
                    pl.x + 10.0,
                    y,
                    Align::Left,
                    7.5,
                    std::mem::take(&mut line),
                ));
                y += 13.0;
            }
            if !line.is_empty() {
                line.push_str("   ");
            }
            line.push_str(&k);
        }
        if !line.is_empty() {
            out.push(It::Text(pl.x + 10.0, y, Align::Left, 7.5, line));
        }
        let by = pl.bottom() - 32.0;
        let xf = shared.get(LAYER_XF);
        let cu = shared.get(VEL_CURVE);
        out.push(It::Button(
            R::new(pl.x + 10.0, by, 28.0, 24.0),
            "-".into(),
            false,
            Act::XfadeDown,
        ));
        out.push(It::Text(
            pl.x + 76.0,
            by + 8.0,
            Align::Center,
            7.5,
            format!("X-FADE {xf:.0}"),
        ));
        out.push(It::Button(
            R::new(pl.x + 114.0, by, 28.0, 24.0),
            "+".into(),
            false,
            Act::XfadeUp,
        ));
        out.push(It::Button(
            R::new(pl.x + 152.0, by, 28.0, 24.0),
            "-".into(),
            false,
            Act::CurveDown,
        ));
        out.push(It::Text(
            pl.x + 218.0,
            by + 8.0,
            Align::Center,
            7.5,
            format!("CURVE {cu:+.0}"),
        ));
        out.push(It::Button(
            R::new(pl.x + 256.0, by, 28.0, 24.0),
            "+".into(),
            false,
            Act::CurveUp,
        ));
        let cyc = shared.get(RR_MODE) >= 0.5;
        out.push(It::Button(
            R::new(pl.right() - 196.0, by, 100.0, 24.0),
            if cyc { "RR IN TURN" } else { "RR RANDOM" }.into(),
            cyc,
            Act::RrMode,
        ));
        if d.arts.iter().any(|a| a.2.is_some()) {
            out.push(It::Button(
                R::new(pl.right() - 90.0, by, 80.0, 24.0),
                "CC4 HAT".into(),
                shared.get(HAT_CC4) >= 0.5,
                Act::Cc4,
            ));
        }
    } else if view.state == V_LOADED {
        let cur = shared.get(ARTICULATION).max(0.0) as usize;
        let wheel = shared.get(WHEEL_XF) >= 0.5 && !view.has_modwheel && view.arts.len() >= 2;
        let bw = (pl.w - 20.0 - 3.0 * 6.0) / 4.0;
        for (k, name) in view.choices.iter().enumerate().take(8) {
            let r = R::new(
                pl.x + 10.0 + (k % 4) as f32 * (bw + 6.0),
                pl.y + 34.0 + (k / 4) as f32 * 28.0,
                bw,
                24.0,
            );
            out.push(It::Button(
                r,
                name.to_uppercase(),
                !wheel && k == cur,
                Act::Choice(k),
            ));
        }
        let y = pl.bottom() - 32.0;
        if !view.has_modwheel && view.arts.len() >= 2 {
            out.push(It::Button(
                R::new(pl.x + 10.0, y, 170.0, 24.0),
                "WHEEL X-FADE".into(),
                wheel,
                Act::WheelXf,
            ));
        }
        let fz = shared.get(SUSTAIN_MODE) >= 0.5;
        out.push(It::Text(
            pl.right() - 196.0,
            y + 8.0,
            Align::Right,
            7.5,
            "SUSTAIN".into(),
        ));
        out.push(It::Button(
            R::new(pl.right() - 188.0, y, 86.0, 24.0),
            "LOOP".into(),
            !fz,
            Act::Sustain(0),
        ));
        out.push(It::Button(
            R::new(pl.right() - 96.0, y, 86.0, 24.0),
            "FREEZE".into(),
            fz,
            Act::Sustain(1),
        ));
    }
    // The loop of one sample.
    let lp = R::new(rx, pl.bottom() + 8.0, rw, rect.bottom() - pl.bottom() - 8.0);
    if let Some(d) = drum.as_ref() {
        out.push(It::Panel(lp, "LAYERS"));
        let inst = st.inst();
        let mut y = lp.y + 24.0;
        for (ai, (n, keys, _, _)) in d.arts.iter().enumerate().take(9) {
            let key = keys.first().copied().unwrap_or(60);
            let mut ranges: Vec<(u8, u8, u8)> = Vec::new();
            if let Some(i) = inst.as_ref() {
                if let Some(a) = i.arts.first() {
                    let (f0, c0) = a.keys[key as usize];
                    for &z in &a.list[f0 as usize..(f0 as usize + c0 as usize)] {
                        let z = &i.zones[z as usize];
                        if !ranges.iter().any(|r| r.0 == z.lovel) {
                            ranges.push((z.lovel, z.hivel, z.seq_len));
                        }
                    }
                }
            }
            ranges.sort_unstable();
            let _ = ai;
            let txt = format!(
                "{:<14} {} LAYERS  {}   RR {}",
                n.to_uppercase(),
                ranges.len(),
                ranges
                    .iter()
                    .map(|r| format!("{}-{}", r.0, r.1))
                    .collect::<Vec<_>>()
                    .join(" "),
                ranges
                    .iter()
                    .map(|r| r.2.to_string())
                    .collect::<Vec<_>>()
                    .join("/")
            );
            out.push(It::Text(lp.x + 10.0, y, Align::Left, 7.5, txt));
            y += 14.0;
        }
        if d.arts.len() > 1 {
            out.push(It::Text(
                lp.x + 10.0,
                lp.bottom() - 16.0,
                Align::Left,
                7.0,
                "CLOSING HATS CHOKE OPEN ONES. CC4 ON: THE PEDAL PICKS HOW OPEN A HIT IS.".into(),
            ));
        }
        return out;
    }
    out.push(It::Panel(lp, "LOOP"));
    if let Some(inst) = st.inst() {
        let list = loop_samples(&inst, shared);
        if let Some(&si) = list.get(ps.loop_sel.min(list.len().saturating_sub(1))) {
            let s = &inst.samples[si];
            let kind = s.cell.kind.load(Ordering::Acquire);
            let name = std::path::Path::new(&s.rel)
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            out.push(It::Button(
                R::new(lp.x + 60.0, lp.y + 4.0, 26.0, 20.0),
                "<".into(),
                false,
                Act::ZonePrev,
            ));
            out.push(It::Text(lp.x + 92.0, lp.y + 9.0, Align::Left, 8.0, name));
            out.push(It::Button(
                R::new(lp.x + 270.0, lp.y + 4.0, 26.0, 20.0),
                ">".into(),
                false,
                Act::ZoneNext,
            ));
            let state = match kind {
                L_AUTO => "AUTO",
                L_FILE => "FROM FILE",
                L_USER => "ADJUSTED",
                L_OFF => "OFF",
                _ => "NONE FOUND",
            };
            out.push(It::Text(
                lp.right() - 10.0,
                lp.y + 9.0,
                Align::Right,
                8.0,
                state.into(),
            ));
            let wr = R::new(lp.x + 10.0, lp.y + 30.0, lp.w - 20.0, lp.h - 70.0);
            out.push(It::Loop(wr));
            let by = lp.bottom() - 32.0;
            out.push(It::Button(
                R::new(lp.x + 10.0, by, 120.0, 24.0),
                if s.file_loop.is_some() {
                    "FROM FILE"
                } else {
                    "AUTO"
                }
                .into(),
                kind == L_AUTO || kind == L_FILE,
                Act::LoopAuto,
            ));
            out.push(It::Button(
                R::new(lp.x + 136.0, by, 70.0, 24.0),
                "OFF".into(),
                kind == L_OFF,
                Act::LoopOff,
            ));
            out.push(It::Button(
                R::new(lp.x + 222.0, by, 60.0, 24.0),
                "XF -".into(),
                false,
                Act::XfDown,
            ));
            out.push(It::Button(
                R::new(lp.x + 288.0, by, 60.0, 24.0),
                "XF +".into(),
                false,
                Act::XfUp,
            ));
            let (a, b, x) = s.cell.points();
            let r = inst.rate.max(1.0) as f64;
            if kind != L_NONE {
                out.push(It::Text(
                    lp.right() - 10.0,
                    by + 8.0,
                    Align::Right,
                    7.5,
                    format!(
                        "{:.2} S TO {:.2} S, X-FADE {:.0} MS",
                        a / r,
                        b / r,
                        x / r * 1000.0
                    ),
                ));
            }
        }
    } else {
        out.push(It::Text(
            lp.cx(),
            lp.cy(),
            Align::Center,
            8.0,
            "LOAD A PACK TO SEE ITS LOOPS".into(),
        ));
    }
    out
}

fn ensure_scan(ps: &mut PageState) {
    if !ps.scanned {
        ps.scanned = true;
        ps.entries = home::scan(&home::roots());
        // Layered drum packs from the drum folders (not listed twice).
        for e in home::scan_drums(&home::drum_roots()) {
            if !ps.entries.iter().any(|x| x.dir == e.dir) {
                ps.entries.push(e);
            }
        }
        ps.open = None;
        ps.piece = None;
        if ps.sel.is_none() && !ps.entries.is_empty() {
            ps.sel = Some(0);
        }
    }
}

pub fn look(shared: &Shared) -> u64 {
    let Some(st) = find(shared) else { return 0 };
    let ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = st.gen.load(Ordering::Acquire);
    h = h.wrapping_mul(31).wrapping_add(ps.gen);
    h = h
        .wrapping_mul(31)
        .wrapping_add(shared.strings_gen.load(Ordering::Acquire));
    for p in [
        ARTICULATION,
        WHEEL_XF,
        SUSTAIN_MODE,
        MODE,
        LAYER_XF,
        VEL_CURVE,
        RR_MODE,
        HAT_CC4,
    ] {
        h = h.wrapping_mul(31).wrapping_add(shared.get(p) as u64);
    }
    h
}

fn panel(c: &mut Canvas, r: R, title: &str, pal: &Palette) {
    c.rrect(r, 6.0, pal.panel, 0.55);
    c.rrect_stroke(r, 6.0, Rgb::BLACK, if pal.light { 0.12 } else { 0.35 }, 1.0);
    kit::label(c, r.x + 10.0, r.y + 6.0, Align::Left, pal, title, 8.0);
}

fn button(c: &mut Canvas, r: R, label: &str, lit: bool, hover: bool, pal: &Palette) {
    kit::button(c, r, pal, hover, lit);
    let mut size = 8.5;
    while size > 6.0 && c.text_width(Face::Sans, size, label, 0.3) > r.w - 8.0 {
        size -= 0.5;
    }
    c.text_spaced(
        Face::Sans,
        size,
        r.cx(),
        r.cy() - size * 0.63,
        Align::Center,
        if lit { pal.text } else { pal.label },
        1.0,
        label,
        0.3,
    );
}

fn draw_loop(c: &mut Canvas, r: R, inst: &Inst, si: usize, pal: &Palette) {
    let s = &inst.samples[si];
    c.rrect(r, 4.0, pal.lcd_bg, 1.0);
    let n = s.peaks.len().max(1);
    let half = r.h * 0.5 - 2.0;
    for (i, p) in s.peaks.iter().enumerate() {
        let x = r.x + (i as f32 + 0.5) * r.w / n as f32;
        let h = (*p as f32 / 255.0) * half;
        c.line(
            x,
            r.cy() - h,
            x,
            r.cy() + h,
            pal.lcd_dim,
            0.9,
            r.w / n as f32,
        );
    }
    let fr = s.frames.max(1) as f64;
    let xf = |f: f64| r.x + (f / fr).clamp(0.0, 1.0) as f32 * r.w;
    if s.decay > 0.0 && s.decay < fr {
        let x = xf(s.decay);
        c.line(x, r.y + 2.0, x, r.bottom() - 2.0, pal.warn, 0.7, 1.0);
        c.text(
            Face::Sans,
            6.5,
            x + 3.0,
            r.y + 3.0,
            Align::Left,
            pal.warn,
            0.9,
            "DECAY",
        );
    }
    let kind = s.cell.kind.load(Ordering::Acquire);
    if kind != L_NONE {
        let (a, b, x) = s.cell.points();
        let on = kind != L_OFF;
        let al = if on { 0.25 } else { 0.08 };
        c.rect(
            R::new(xf(a), r.y, (xf(b) - xf(a)).max(1.0), r.h),
            pal.lcd_on,
            al,
        );
        c.rect(
            R::new(xf(b - x), r.y, (xf(b) - xf(b - x)).max(1.0), r.h),
            pal.lcd_on,
            al,
        );
        for v in [a, b] {
            let x = xf(v);
            c.line(
                x,
                r.y,
                x,
                r.bottom(),
                pal.lcd_on,
                if on { 1.0 } else { 0.4 },
                2.0,
            );
        }
    }
    if s.streamed() {
        let x = xf(s.head_len as f64);
        c.line(x, r.bottom() - 6.0, x, r.bottom(), pal.label, 0.6, 1.0);
    }
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(st) = find(shared) else {
        return;
    };
    let view = st.view();
    let mut ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
    ensure_scan(&mut ps);
    let list = items(&st, &ps, &view, shared, rect);
    for it in &list {
        match it {
            It::Panel(r, t) => panel(c, *r, t, pal),
            It::Button(r, l, lit, act) => button(c, *r, l, *lit, ps.hover == Some(*act), pal),
            It::Text(x, y, al, size, t) => {
                c.text(Face::Sans, *size, *x, *y, *al, pal.text, 0.9, t);
            }
            It::Row(r, RowRef::Piece(j)) => {
                let Some((_, d)) = ps.open.as_ref() else {
                    continue;
                };
                let Some(p) = d.pieces.get(*j) else { continue };
                let sel = ps.piece == Some(*j);
                let playing = view.state == V_LOADED
                    && view.drum
                    && view.dir == d.dir
                    && view.piece.eq_ignore_ascii_case(&p.id);
                if sel {
                    c.rrect(*r, 3.0, pal.accent, 0.18);
                } else if ps.hover == Some(Act::Piece(*j)) {
                    c.rrect(*r, 3.0, pal.accent, 0.08);
                }
                if playing {
                    kit::lamp(c, r.x + 20.0, r.cy(), 2.4, pal, true);
                }
                c.text(
                    Face::Sans,
                    8.0,
                    r.x + 30.0,
                    r.y + 5.0,
                    Align::Left,
                    pal.text,
                    0.95,
                    &p.label,
                );
                let info = if p.arts.len() > 1 {
                    format!(
                        "{} ARTIC.  {}x{}",
                        p.arts.len(),
                        p.layers(),
                        p.takes().max(1)
                    )
                } else {
                    format!("{} LAYERS  {} RR", p.layers(), p.takes().max(1))
                };
                c.text(
                    Face::Sans,
                    7.0,
                    r.right() - 6.0,
                    r.y + 6.0,
                    Align::Right,
                    pal.label,
                    1.0,
                    &info,
                );
            }
            It::Row(r, RowRef::Pack(i)) => {
                let e = &ps.entries[*i];
                let sel = ps.sel == Some(*i);
                let playing = view.dir == e.dir && view.state == V_LOADED;
                if sel {
                    c.rrect(*r, 3.0, pal.accent, 0.22);
                } else if ps.hover == Some(Act::Select(*i)) {
                    c.rrect(*r, 3.0, pal.accent, 0.1);
                }
                if playing {
                    kit::lamp(c, r.x + 8.0, r.cy(), 2.6, pal, true);
                }
                c.text(
                    Face::Sans,
                    8.5,
                    r.x + 18.0,
                    r.y + 5.0,
                    Align::Left,
                    pal.text,
                    1.0,
                    &e.name,
                );
                let info = if e.drum {
                    let open = ps.open.as_ref().is_some_and(|o| o.0 == *i);
                    format!("{} DRUMS  {}", if open { "-" } else { "+" }, mb(e.bytes))
                } else if e.arts.len() > 1 {
                    format!("{} ARTIC.  {}", e.arts.len(), mb(e.bytes))
                } else {
                    mb(e.bytes)
                };
                c.text(
                    Face::Sans,
                    7.0,
                    r.right() - 6.0,
                    r.y + 6.0,
                    Align::Right,
                    pal.label,
                    1.0,
                    &info,
                );
            }
            It::Loop(r) => {
                if let Some(inst) = st.inst() {
                    let l = loop_samples(&inst, shared);
                    if let Some(&si) = l.get(ps.loop_sel.min(l.len().saturating_sub(1))) {
                        draw_loop(c, *r, &inst, si, pal);
                    }
                }
            }
        }
    }
}

fn hit(list: &[It], x: f32, y: f32) -> Option<Act> {
    for it in list.iter().rev() {
        match it {
            It::Button(r, _, _, a) if r.contains(x, y) => return Some(*a),
            It::Row(r, RowRef::Pack(i)) if r.contains(x, y) => return Some(Act::Select(*i)),
            It::Row(r, RowRef::Piece(j)) if r.contains(x, y) => return Some(Act::Piece(*j)),
            It::Loop(r) if r.contains(x, y) => return Some(Act::Wave),
            _ => {}
        }
    }
    None
}

fn loop_rect(list: &[It]) -> Option<R> {
    list.iter().find_map(|it| match it {
        It::Loop(r) => Some(*r),
        _ => None,
    })
}

/// Choose the pack in `dir` (from the list): it loads and brings its own
/// settings (release, glide, mono, sustain).
pub fn choose(shared: &Shared, st: &Status, dir: &std::path::Path) {
    choose_piece(shared, st, dir, "");
}

/// Choose piece `piece` of the layered drum pack in `dir` (empty: the
/// folder as an instrument pack). The piece's settings come with it.
pub fn choose_piece(shared: &Shared, st: &Status, dir: &std::path::Path, piece: &str) {
    let (p, a) = home::slots_for(dir, &home::home());
    st.apply.store(true, Ordering::Release);
    shared.set_string(SLOT_LOOPS, "");
    shared.set_string(SLOT_PIECE_MAP, "");
    shared.set_string(SLOT_PIECE, piece);
    shared.set_string(SLOT_PACK_ABS, &a);
    shared.set_string(SLOT_PACK, &p);
}

/// Show the drum pack in `dir` opened on the PACKS page with piece
/// `piece` selected (as two clicks would; pictures and tests).
pub fn show_piece(st: &Status, dir: &std::path::Path, piece: &str) -> bool {
    let Ok(mut ps) = st.page.lock() else {
        return false;
    };
    ensure_scan(&mut ps);
    let Some(i) = ps.entries.iter().position(|e| e.dir == dir) else {
        return false;
    };
    let Ok(d) = drumpack::read(dir) else {
        return false;
    };
    let j = d.pieces.iter().position(|p| p.id == piece);
    ps.sel = Some(i);
    ps.open = Some((i, Arc::new(d)));
    ps.piece = j;
    j.is_some()
}

fn save_loops(shared: &Shared, inst: &Inst) {
    shared.set_string(SLOT_LOOPS, &inst.loops_text());
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let Some(st) = find(shared) else {
        return false;
    };
    let (ax, ay) = (rect.x + x, rect.y + y);
    let view = st.view();
    let list = {
        let mut ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
        ensure_scan(&mut ps);
        items(&st, &ps, &view, shared, rect)
    };
    let bump = |ps: &mut PageState| ps.gen = ps.gen.wrapping_add(1);
    let sel_sample = |ps: &PageState| -> Option<(Arc<Inst>, usize)> {
        let inst = st.inst()?;
        let l = loop_samples(&inst, shared);
        let si = *l.get(ps.loop_sel.min(l.len().saturating_sub(1)))?;
        Some((inst, si))
    };
    match ev {
        MouseEvent::Move => {
            let h = hit(&list, ax, ay);
            let mut ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
            if ps.hover != h {
                ps.hover = h;
                bump(&mut ps);
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            let mut ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
            if ax < rect.x + 372.0 {
                let n = rows_of(&ps).len();
                ps.scroll = if dy > 0.0 {
                    ps.scroll.saturating_sub(3)
                } else {
                    (ps.scroll + 3).min(n.saturating_sub(1))
                };
                bump(&mut ps);
                return true;
            }
            false
        }
        MouseEvent::Down {
            button: 1, double, ..
        } => {
            let Some(act) = hit(&list, ax, ay) else {
                return false;
            };
            let mut ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
            match act {
                Act::Select(i) => {
                    ps.sel = Some(i);
                    let drum = ps.entries.get(i).is_some_and(|e| e.drum);
                    if drum {
                        // Open or close its pieces.
                        if ps.open.as_ref().is_some_and(|o| o.0 == i) {
                            ps.open = None;
                        } else if let Some(e) = ps.entries.get(i) {
                            if let Ok(d) = drumpack::read(&e.dir) {
                                ps.open = Some((i, Arc::new(d)));
                                ps.piece = None;
                            }
                        }
                    } else if double {
                        if let Some(e) = ps.entries.get(i) {
                            let d = e.dir.clone();
                            choose(shared, &st, &d);
                        }
                    }
                }
                Act::Piece(j) => {
                    ps.piece = Some(j);
                    if let Some((i, d)) = ps.open.clone() {
                        ps.sel = Some(i);
                        if double {
                            if let Some(p) = d.pieces.get(j) {
                                choose_piece(shared, &st, &d.dir, &p.id);
                            }
                        }
                    }
                }
                Act::Load => {
                    let piece = ps
                        .open
                        .as_ref()
                        .filter(|o| Some(o.0) == ps.sel)
                        .and_then(|(_, d)| ps.piece.and_then(|j| d.pieces.get(j)))
                        .map(|p| p.id.clone());
                    if let Some(e) = ps.sel.and_then(|i| ps.entries.get(i)) {
                        let d = e.dir.clone();
                        match (e.drum, piece) {
                            (true, Some(p)) => choose_piece(shared, &st, &d, &p),
                            (true, None) => {}
                            (false, _) => choose(shared, &st, &d),
                        }
                    }
                }
                Act::XfadeDown | Act::XfadeUp => {
                    let d = if act == Act::XfadeUp { 2.0 } else { -2.0 };
                    let v = (shared.get(LAYER_XF) + d).clamp(0.0, 24.0);
                    shared.edit(LAYER_XF, v, Gesture::Single);
                }
                Act::CurveDown | Act::CurveUp => {
                    let d = if act == Act::CurveUp { 10.0 } else { -10.0 };
                    let v = (shared.get(VEL_CURVE) + d).clamp(-100.0, 100.0);
                    shared.edit(VEL_CURVE, v, Gesture::Single);
                }
                Act::RrMode => {
                    let on = shared.get(RR_MODE) >= 0.5;
                    shared.edit(RR_MODE, if on { 0.0 } else { 1.0 }, Gesture::Single);
                }
                Act::Cc4 => {
                    let on = shared.get(HAT_CC4) >= 0.5;
                    shared.edit(HAT_CC4, if on { 0.0 } else { 1.0 }, Gesture::Single);
                }
                Act::Rescan => {
                    ps.scanned = false;
                    ensure_scan(&mut ps);
                }
                Act::Other => {
                    st.apply.store(true, Ordering::Release);
                    shared.request_browse(BrowseRequest {
                        slot: SLOT_PACK,
                        start: home::home(),
                        exts: vec!["sfz".into(), "toml".into(), "wav".into(), "flac".into()],
                        folders: true,
                        title: "Choose an instrument pack (its folder)".into(),
                        key: "instruments".into(),
                    });
                }
                Act::Choice(k) => {
                    shared.edit(ARTICULATION, k as f32, Gesture::Single);
                    if shared.get(WHEEL_XF) >= 0.5 {
                        shared.edit(WHEEL_XF, 0.0, Gesture::Single);
                    }
                    ps.loop_sel = 0;
                }
                Act::WheelXf => {
                    let on = shared.get(WHEEL_XF) >= 0.5;
                    shared.edit(WHEEL_XF, if on { 0.0 } else { 1.0 }, Gesture::Single);
                }
                Act::Sustain(k) => shared.edit(SUSTAIN_MODE, k as f32, Gesture::Single),
                Act::ZonePrev => ps.loop_sel = ps.loop_sel.saturating_sub(1),
                Act::ZoneNext => {
                    let n = st
                        .inst()
                        .map(|i| loop_samples(&i, shared).len())
                        .unwrap_or(0);
                    ps.loop_sel = (ps.loop_sel + 1).min(n.saturating_sub(1));
                }
                Act::LoopAuto => {
                    if let Some((inst, si)) = sel_sample(&ps) {
                        inst.reset_loop(si);
                        save_loops(shared, &inst);
                    }
                }
                Act::LoopOff => {
                    if let Some((inst, si)) = sel_sample(&ps) {
                        inst.loop_off(si);
                        save_loops(shared, &inst);
                    }
                }
                Act::XfDown | Act::XfUp => {
                    if let Some((inst, si)) = sel_sample(&ps) {
                        let (a, b, x) = inst.samples[si].cell.points();
                        let k = if act == Act::XfUp { 1.5 } else { 1.0 / 1.5 };
                        let x = (x.max(0.01 * inst.rate as f64) * k).max(0.0);
                        inst.set_user_loop(si, (a, b, x));
                        save_loops(shared, &inst);
                    }
                }
                Act::Wave => {
                    // Grab the nearer loop marker.
                    if let (Some((inst, si)), Some(r)) = (sel_sample(&ps), loop_rect(&list)) {
                        let s = &inst.samples[si];
                        let (a, b, _) = s.cell.points();
                        let fr = s.frames.max(1) as f64;
                        let at = ((ax - r.x) / r.w).clamp(0.0, 1.0) as f64 * fr;
                        ps.drag = Some(if (at - a).abs() <= (at - b).abs() {
                            0
                        } else {
                            1
                        });
                    }
                }
            }
            bump(&mut ps);
            true
        }
        MouseEvent::Drag => {
            let mut ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
            let Some(which) = ps.drag else {
                return false;
            };
            if let (Some((inst, si)), Some(r)) = (sel_sample(&ps), loop_rect(&list)) {
                let s = &inst.samples[si];
                let (a, b, x) = s.cell.points();
                let fr = s.frames.max(1) as f64;
                let at = ((ax - r.x) / r.w).clamp(0.0, 1.0) as f64 * fr;
                let l = if which == 0 { (at, b, x) } else { (a, at, x) };
                inst.set_user_loop(si, l);
            }
            bump(&mut ps);
            true
        }
        MouseEvent::Up => {
            let mut ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
            if ps.drag.take().is_some() {
                if let Some((inst, _)) = sel_sample(&ps) {
                    save_loops(shared, &inst);
                }
                bump(&mut ps);
                return true;
            }
            false
        }
        _ => false,
    }
}

pub fn help(x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let st = find(shared)?;
    let view = st.view();
    let ps = st.page.lock().unwrap_or_else(|e| e.into_inner());
    let list = items(&st, &ps, &view, shared, rect);
    let t = match hit(&list, rect.x + x, rect.y + y)? {
        Act::Select(_) => "A pack: double-click to load it (a drum pack opens its pieces)",
        Act::Piece(_) => {
            "A drum piece: all its layers and round robins as one sound (double-click to load)"
        }
        Act::XfadeDown | Act::XfadeUp => {
            "Velocity steps two neighbouring layers fade over (0: none)"
        }
        Act::CurveDown | Act::CurveUp => {
            "Velocity curve: + reaches the loud layers sooner, - later"
        }
        Act::RrMode => "Round robins at random (never the same take twice) or in turn",
        Act::Cc4 => "The hi-hat pedal (CC4) picks how open each hit is (0 open, 127 closed)",
        Act::Load => "Play this pack (MULTI mode)",
        Act::Rescan => "Look for packs again",
        Act::Other => "Choose a pack folder anywhere (it is listed from now on)",
        Act::Choice(_) => "Play this articulation",
        Act::WheelXf => "The mod wheel fades across the articulations in folder order",
        Act::Sustain(0) => "Held notes loop (crossfaded at the seam)",
        Act::Sustain(_) => "Held notes freeze: grains scan the loop region, no audible loop",
        Act::ZonePrev | Act::ZoneNext => "Another sample of this articulation",
        Act::LoopAuto => "The loop the pack gives (found automatically when it has none)",
        Act::LoopOff => "No loop: the sample plays as recorded",
        Act::XfDown | Act::XfUp => "A shorter or longer crossfade at the loop seam",
        Act::Wave => "Drag a marker to move the loop start or end",
    };
    Some(t.into())
}

/// The PLAY display in MULTI mode: the pack, its keyboard, what plays.
pub fn draw_play(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    let Some(st) = find(shared) else {
        return;
    };
    let v = st.view();
    let on = pal.lcd_on;
    let title = match v.state {
        V_LOADED => v.name.to_uppercase(),
        _ if !v.message.is_empty() => v.message.clone(),
        _ => "MULTI: CHOOSE A PACK ON THE PACKS PAGE".into(),
    };
    c.text(
        Face::Sans,
        10.0,
        rect.x + 10.0,
        rect.y + 8.0,
        Align::Left,
        on,
        1.0,
        &title,
    );
    if v.state != V_LOADED {
        if v.state == V_LOADING {
            let w = (rect.w - 20.0) * v.progress.clamp(0.0, 1.0);
            c.rect(R::new(rect.x + 10.0, rect.cy(), w, 4.0), on, 0.8);
        }
        return;
    }
    let choice = shared.get(ARTICULATION).max(0.0) as usize;
    let wheel = shared.get(WHEEL_XF) >= 0.5 && !v.has_modwheel && v.arts.len() >= 2;
    let art = if wheel {
        "MOD WHEEL X-FADE".to_string()
    } else {
        v.choices
            .get(choice.min(v.choices.len().saturating_sub(1)))
            .cloned()
            .unwrap_or_default()
            .to_uppercase()
    };
    let sus = if shared.get(SUSTAIN_MODE) >= 0.5 {
        "FREEZE"
    } else {
        "LOOP"
    };
    let drum = st
        .inst()
        .and_then(|i| i.drum.as_ref().map(|d| d.desc.clone()));
    let right = match drum.as_ref() {
        Some(d) if d.arts.len() > 1 => format!("DRUM PIECE  {} ARTICULATIONS", d.arts.len()),
        Some(_) => "DRUM PIECE  EVERY KEY".to_string(),
        None => format!("{art}   SUSTAIN {sus}"),
    };
    c.text(
        Face::Sans,
        8.0,
        rect.right() - 10.0,
        rect.y + 9.0,
        Align::Right,
        on,
        0.9,
        &right,
    );
    let sub = if v.source.is_empty() {
        v.description.clone()
    } else {
        v.source.clone()
    };
    c.text(
        Face::Sans,
        7.5,
        rect.x + 10.0,
        rect.y + 24.0,
        Align::Left,
        pal.lcd_dim,
        1.0,
        &sub,
    );
    // The keyboard: keys that play something, those with a sample, and
    // those sounding now.
    let kb = R::new(rect.x + 10.0, rect.y + 44.0, rect.w - 20.0, rect.h - 54.0);
    let lo = v.covered.iter().position(|&c| c).unwrap_or(21).min(36) as f32;
    let hi = v.covered.iter().rposition(|&c| c).unwrap_or(108).max(84) as f32;
    let n = (hi - lo + 1.0).max(1.0);
    let kw = kb.w / n;
    let mut playing = [false; 128];
    for k in 0..crate::sample::HEADS {
        let h = shared.scope[crate::sample::S_HEADS + k].get();
        if h >= 0.0 {
            playing[((h * 127.0).round() as usize).min(127)] = true;
        }
    }
    for k in lo as usize..=hi as usize {
        let x = kb.x + (k as f32 - lo) * kw;
        let black = matches!(k % 12, 1 | 3 | 6 | 8 | 10);
        let h = if black { kb.h * 0.62 } else { kb.h };
        let cov = v.covered.get(k).copied().unwrap_or(false);
        let a = if playing.get(k).copied().unwrap_or(false) {
            1.0
        } else if cov {
            if black {
                0.35
            } else {
                0.5
            }
        } else {
            0.08
        };
        c.rect(R::new(x + 0.5, kb.y, (kw - 1.0).max(1.0), h), on, a);
        if v.sampled.get(k).copied().unwrap_or(false) {
            c.rect(
                R::new(x + 0.5, kb.bottom() + 2.0, (kw - 1.0).max(1.0), 3.0),
                on,
                0.9,
            );
        }
        if let Some(d) = drum.as_ref() {
            if let Some((n, _, _, _)) = d.arts.iter().find(|a| a.1.first() == Some(&(k as u8))) {
                let short: String = n.chars().filter(|c| c.is_ascii_uppercase()).collect();
                let short = if short.is_empty() {
                    n.chars().take(2).collect()
                } else {
                    short
                };
                c.text(
                    Face::Sans,
                    6.5,
                    x + 1.0,
                    kb.y + 3.0,
                    Align::Left,
                    pal.lcd_bg,
                    1.0,
                    &short,
                );
            }
        }
        if k % 12 == 0 {
            c.text(
                Face::Sans,
                6.5,
                x + 1.0,
                kb.bottom() - 10.0,
                Align::Left,
                pal.lcd_bg,
                1.0,
                &note_name(k as f32),
            );
        }
    }
}

pub fn play_look(shared: &Shared) -> u64 {
    let mut h = look(shared);
    for k in 0..crate::sample::HEADS {
        h = h
            .wrapping_mul(31)
            .wrapping_add((shared.scope[crate::sample::S_HEADS + k].get() * 127.0) as i64 as u64);
    }
    h
}
