//! The editor's own drawing and handling: the hit view (waveform, hit
//! markers, the threshold line), the pads, the slot bar (the source,
//! BROWSE, the kit piece) and the learn bar (LEARN, AUTO, CLEAR). Each
//! display lists its spots once (`spot_at`); drawing, the mouse and the
//! help read that one list.
use crate::classify::{Classifier, WORDS};
use crate::engine::{scope, sget, sset};
use crate::features::DIMS;
use crate::layout::{pad_rect, page_of};
use crate::loader;
use crate::params::*;
use crate::slot::SLOTS;
use crate::view::{self, HitView, Marker};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::{BrowseRequest, Gesture, Shared};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const VIEW: u32 = 1;
pub const PADS: u32 = 2;
pub const SLOTBAR: u32 = 3;
pub const LEARN: u32 = 4;

/// A spot a display reacts to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Threshold,
    /// A hit in the history (its index there).
    Marker(usize),
    Pad(usize),
    Browse,
    PiecePrev,
    PieceNext,
    Clear,
    Play,
    LearnButton,
    Auto(usize),
    ClearSlot,
    ClearAll,
}

static HOVER: Mutex<Option<(u32, Spot)>> = Mutex::new(None);
static DRAG: Mutex<bool> = Mutex::new(false);
/// The sample texts as last seen (a new one makes its slot a sample slot).
static SEEN: Mutex<Option<[String; SLOTS]>> = Mutex::new(None);

pub fn selected(shared: &Shared) -> usize {
    (sget(shared, scope::SELECTED).max(0.0) as usize).min(SLOTS - 1)
}

fn tab(shared: &Shared) -> usize {
    sget(shared, scope::PAGE).max(0.0) as usize % 2
}

/// Select slot `s`, keeping the tab.
pub fn select(shared: &Shared, s: usize) {
    let t = tab(shared);
    sset(shared, scope::SELECTED, s as f32);
    sset(shared, scope::PAGE, page_of(s, t) as f32);
}

fn learn_on(shared: &Shared) -> bool {
    sget(shared, scope::LEARN) >= 0.5
}

fn hover(id: u32) -> Option<Spot> {
    let h = HOVER.lock().unwrap_or_else(|e| e.into_inner());
    h.and_then(|(i, s)| (i == id).then_some(s))
}

// ---------------------------------------------------------------- history

/// The hits in the history that are in view: (index, column, class,
/// velocity, confidence).
fn history(shared: &Shared) -> Vec<(usize, f32, Option<u8>, f32, f32)> {
    let total = sget(shared, scope::HIT_COUNT).max(0.0) as u64;
    let pos = sget(shared, scope::POS);
    let n = (total as usize).min(scope::HIT_N);
    let mut v = Vec::with_capacity(n);
    for j in 0..n {
        let k = ((total - 1 - j as u64) % scope::HIT_N as u64) as usize;
        let b = scope::HITS + k * scope::HIT_F;
        let col = sget(shared, b + scope::H_COL);
        if col < pos - scope::COLS as f32 - 1.0 {
            continue;
        }
        let c = sget(shared, b + scope::H_CLASS);
        let class = (c >= 0.5).then(|| (c - 1.0).round() as u8);
        v.push((
            k,
            col,
            class,
            sget(shared, b + scope::H_VEL),
            sget(shared, b + scope::H_CONF),
        ));
    }
    v
}

fn vector_of(shared: &Shared, k: usize) -> [f32; DIMS] {
    let b = scope::HITS + k * scope::HIT_F + scope::H_VEC;
    let mut v = [0.0; DIMS];
    for (d, x) in v.iter_mut().enumerate() {
        *x = sget(shared, b + d);
    }
    v
}

fn markers(shared: &Shared, hot: Option<usize>) -> Vec<Marker> {
    let pos = sget(shared, scope::POS);
    let start = pos - scope::COLS as f32;
    let split = shared.get(SPLIT) >= 0.5;
    history(shared)
        .into_iter()
        .map(|(k, col, class, vel, _)| Marker {
            x: (col - start) / scope::COLS as f32,
            class,
            velocity: vel,
            unclear: split && class.is_none(),
            hot: hot == Some(k),
        })
        .collect()
}

fn classifier(shared: &Shared) -> Classifier {
    let mut w = [0u32; WORDS];
    for (i, x) in w.iter_mut().enumerate() {
        *x = shared.data_get(i);
    }
    let mut c = Classifier::from_words(&w).unwrap_or_default();
    c.min_confidence = shared.get(CONFIDENCE) * 0.01;
    c
}

fn store_classifier(shared: &Shared, c: &Classifier) {
    let w = c.to_words();
    shared.data_gesture(true);
    for (i, x) in w.iter().enumerate() {
        shared.data_edit(i, *x);
    }
    shared.data_gesture(false);
    // Show the history in the new classes at once.
    let total = sget(shared, scope::HIT_COUNT).max(0.0) as usize;
    for k in 0..total.min(scope::HIT_N) {
        let b = scope::HITS + k * scope::HIT_F;
        let v = vector_of(shared, k);
        let (cl, conf) = predict_vector(c, &v);
        sset(
            shared,
            b + scope::H_CLASS,
            cl.map(|x| x as f32 + 1.0).unwrap_or(0.0),
        );
        sset(shared, b + scope::H_CONF, conf);
    }
}

fn predict_vector(c: &Classifier, v: &[f32; DIMS]) -> (Option<u8>, f32) {
    // A classifier with one example of the vector itself gives its
    // features back; predict needs Features, so rebuild one from the
    // vector (the bands, centroid, decay, pitch and level).
    let f = crate::features::Features {
        bands: [v[0], v[1], v[2], v[3], v[4], v[5]],
        centroid: 1000.0 * 2f32.powf(v[6]),
        decay_db: v[7],
        pitch: 1000.0 * 2f32.powf(v[8]),
        clarity: 1.0,
        level_db: v[9],
    };
    c.predict(&f)
}

fn set_split(shared: &Shared, on: bool) {
    if (shared.get(SPLIT) >= 0.5) != on {
        shared.edit(SPLIT, on as u8 as f32, Gesture::Single);
    }
}

// ---------------------------------------------------------------- spots

fn slotbar_spots(r: R) -> [(Spot, R); 5] {
    let y = r.y + 3.0;
    let h = r.h - 6.0;
    let mut x = r.right() - 4.0;
    let mut take = |w: f32| {
        x -= w;
        let rr = R::new(x, y, w, h);
        x -= 4.0;
        rr
    };
    let clear = take(48.0);
    let next = take(22.0);
    let prev = take(22.0);
    let browse = take(74.0);
    let play = take(44.0);
    [
        (Spot::Clear, clear),
        (Spot::PieceNext, next),
        (Spot::PiecePrev, prev),
        (Spot::Browse, browse),
        (Spot::Play, play),
    ]
}

fn learn_spots(r: R) -> Vec<(Spot, R)> {
    let bw = (r.w - 8.0) / 3.0;
    let h = 22.0;
    let y0 = r.y + 4.0;
    let y1 = y0 + h + 6.0;
    let y2 = y1 + h + 6.0;
    vec![
        (Spot::LearnButton, R::new(r.x, y0, r.w, h)),
        (Spot::Auto(2), R::new(r.x, y1, bw, h)),
        (Spot::Auto(3), R::new(r.x + bw + 4.0, y1, bw, h)),
        (Spot::Auto(4), R::new(r.x + 2.0 * (bw + 4.0), y1, bw, h)),
        (Spot::ClearSlot, R::new(r.x, y2, (r.w - 4.0) / 2.0, h)),
        (
            Spot::ClearAll,
            R::new(r.x + (r.w + 4.0) / 2.0, y2, (r.w - 4.0) / 2.0, h),
        ),
    ]
}

fn spot_at(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<Spot> {
    match id {
        VIEW => {
            if view::on_threshold(r, shared.get(THRESHOLD), y, 5.0) {
                return Some(Spot::Threshold);
            }
            let ms = markers(shared, None);
            let hist = history(shared);
            view::marker_at(r, &ms, x, 6.0).map(|i| Spot::Marker(hist[i].0))
        }
        PADS => (0..SLOTS)
            .find(|&s| pad_rect(s).contains(x, y))
            .map(Spot::Pad),
        SLOTBAR => slotbar_spots(r)
            .into_iter()
            .find(|(_, rr)| rr.contains(x, y))
            .map(|(s, _)| s),
        LEARN => learn_spots(r)
            .into_iter()
            .find(|(_, rr)| rr.contains(x, y))
            .map(|(s, _)| s),
        _ => None,
    }
}

// ---------------------------------------------------------------- drawing

fn button(c: &mut Canvas, r: R, pal: &Palette, label: &str, on: bool, hot: bool) {
    let bg = if on { pal.accent } else { pal.inset };
    c.rrect(r, 4.0, bg, if on { 0.9 } else { 1.0 });
    c.rrect_stroke(
        r.shrink(0.5),
        4.0,
        pal.edge,
        if hot { 1.0 } else { 0.6 },
        1.0,
    );
    let fg = if on { pal.chassis } else { pal.text };
    c.text(
        Face::Sans,
        9.5,
        r.cx(),
        r.cy() - 6.0,
        Align::Center,
        fg,
        1.0,
        label,
    );
}

pub fn draw_background(id: u32, c: &mut Canvas, r: R, pal: &Palette) {
    if id == VIEW {
        view::background(c, r, pal);
    }
}

/// The sample state of slot `s` as a pad line.
fn source_label(shared: &Shared, s: usize) -> (String, bool) {
    let src = shared.get(sp(s, S_SOURCE)).max(0.0) as usize;
    if src == SRC_SAMPLE {
        let info = loader::slot_info(shared, s);
        if let Some(why) = info.missing {
            return (format!("MISSING: {}", why.to_uppercase()), true);
        }
        if info.loading {
            return ("LOADING".into(), false);
        }
        if info.name.is_empty() {
            return ("CHOOSE A SAMPLE".into(), true);
        }
        let extra = if info.count > 1 {
            format!(" ({})", info.count)
        } else {
            String::new()
        };
        return (format!("{}{extra}", info.name.to_uppercase()), false);
    }
    (SOURCES[src.min(SOURCES.len() - 1)].to_uppercase(), false)
}

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    match id {
        VIEW => draw_view(c, r, shared, pal),
        PADS => draw_pads(c, shared, pal),
        SLOTBAR => draw_slotbar(c, r, shared, pal),
        LEARN => draw_learn(c, r, shared, pal),
        _ => {}
    }
}

fn draw_view(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let pos = sget(shared, scope::POS).max(0.0) as usize;
    let mut peaks = Vec::with_capacity(scope::COLS);
    let mut thr = Vec::with_capacity(scope::COLS);
    for i in 0..scope::COLS {
        let k = (pos + i) % scope::COLS;
        peaks.push(sget(shared, scope::WAVE + k));
        thr.push(sget(shared, scope::THR + k));
    }
    let hot = match hover(VIEW) {
        Some(Spot::Marker(k)) => Some(k),
        _ => None,
    };
    let ms = markers(shared, hot);
    let sel = selected(shared);
    let split = shared.get(SPLIT) >= 0.5;
    let flags = sget(shared, scope::FLAGS) as u32;
    let mut status: Vec<String> = Vec::new();
    if learn_on(shared) {
        status.push(format!("LEARN: CLICK HITS OF SLOT {}", sel + 1));
    } else if split {
        let n = classifier(shared).learned();
        status.push(if n == 0 {
            "SPLIT: NOTHING LEARNED YET".into()
        } else {
            format!("SPLIT {n}")
        });
    }
    if split && flags & 2 != 0 {
        status.push("LIVE SPLIT IS EXACT AT 30 MS LOOK-AHEAD".into());
    }
    if shared.get(KEY_ON) >= 0.5 && flags & 1 == 0 {
        status.push("NO SIDECHAIN".into());
    }
    let la = sget(shared, scope::LATENCY_MS);
    status.push(format!("LOOK {la:.0} MS"));
    let st = status.join("   ");
    let v = HitView {
        peaks: &peaks,
        thresholds: &thr,
        markers: &ms,
        threshold_db: Some(shared.get(THRESHOLD)),
        left_label: "-4 S",
        right_label: "NOW",
        status: &st,
    };
    view::draw(c, r, pal, &v);
    // The legend: the slots that play.
    let mut lx = r.x + 8.0;
    for s in 0..SLOTS {
        if shared.get(sp(s, S_SOURCE)) < 0.5 {
            continue;
        }
        let col = view::slot_color(s, pal);
        c.rect(R::new(lx, r.y + 8.0, 10.0, 2.5), col, 0.95);
        let t = format!("{}", s + 1);
        c.text(
            Face::Mono,
            7.5,
            lx + 13.0,
            r.y + 5.0,
            Align::Left,
            pal.lcd_on,
            0.85,
            &t,
        );
        lx += 26.0;
    }
}

fn draw_pads(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let pos = sget(shared, scope::POS);
    let sel = selected(shared);
    let cls = classifier(shared);
    let hov = hover(PADS);
    for s in 0..SLOTS {
        let r = pad_rect(s);
        let col = view::slot_color(s, pal);
        let on = shared.get(sp(s, S_SOURCE)) >= 0.5;
        let lit = on
            && pos - sget(shared, scope::LIGHT + s) < 12.0
            && sget(shared, scope::LIGHT + s) > 0.0;
        c.rrect(r, 5.0, pal.inset, 1.0);
        if lit {
            c.rrect(r.shrink(1.0), 5.0, col, 0.35);
        }
        c.rect(
            R::new(r.x + 6.0, r.y + 6.0, r.w - 12.0, 4.0),
            col,
            if on {
                if lit {
                    1.0
                } else {
                    0.65
                }
            } else {
                0.18
            },
        );
        let edge = if s == sel { pal.accent } else { pal.edge };
        c.rrect_stroke(
            r.shrink(0.5),
            5.0,
            edge,
            if s == sel || hov == Some(Spot::Pad(s)) {
                1.0
            } else {
                0.5
            },
            if s == sel { 2.0 } else { 1.0 },
        );
        let (label, warn) = source_label(shared, s);
        let short = niruaudio::samplekit::short_name(&label, 15);
        c.text(
            Face::Mono,
            8.0,
            r.x + 8.0,
            r.y + 15.0,
            Align::Left,
            pal.label,
            0.9,
            &format!("{}", s + 1),
        );
        c.text(
            Face::Sans,
            10.0,
            r.x + 8.0,
            r.y + 29.0,
            Align::Left,
            if warn { pal.warn } else { pal.text },
            if on { 1.0 } else { 0.45 },
            &short,
        );
        let mode = MODES[(shared.get(sp(s, S_MODE)).max(0.0) as usize).min(2)].to_uppercase();
        let mut tags = vec![mode];
        if shared.get(sp(s, S_OUT)) >= 0.5 {
            tags.push("OWN".into());
        }
        if cls.has(s as u8) {
            tags.push(format!("{} EX", cls.classes[s].n));
        }
        c.text(
            Face::Mono,
            7.5,
            r.x + 8.0,
            r.y + 50.0,
            Align::Left,
            pal.label,
            if on { 0.8 } else { 0.35 },
            &tags.join(" "),
        );
    }
}

fn draw_slotbar(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let s = selected(shared);
    c.rrect(r, 4.0, pal.lcd_bg, 1.0);
    let (label, warn) = source_label(shared, s);
    let col = view::slot_color(s, pal);
    c.rect(R::new(r.x + 6.0, r.y + 8.0, 4.0, r.h - 16.0), col, 1.0);
    let spots = slotbar_spots(r);
    let left = spots.iter().map(|(_, rr)| rr.x).fold(r.right(), f32::min);
    let text = format!("SLOT {}  {}", s + 1, label);
    let max_chars = ((left - r.x - 24.0) / 6.2).max(8.0) as usize;
    c.text(
        Face::Mono,
        9.0,
        r.x + 16.0,
        r.cy() - 6.0,
        Align::Left,
        if warn { pal.warn } else { pal.lcd_on },
        1.0,
        &niruaudio::samplekit::short_name(&text, max_chars),
    );
    let hov = hover(SLOTBAR);
    let is_sample = shared.get(sp(s, S_SOURCE)) as usize == SRC_SAMPLE;
    let kit = is_sample && kit_path(&shared.string(s)).is_some();
    for (spot, rr) in spots {
        let label = match spot {
            Spot::Clear => "CLEAR",
            Spot::PieceNext => ">",
            Spot::PiecePrev => "<",
            Spot::Browse => "BROWSE",
            Spot::Play => "PLAY",
            _ => "",
        };
        if matches!(spot, Spot::PieceNext | Spot::PiecePrev) && !kit {
            continue;
        }
        button(c, rr, pal, label, false, hov == Some(spot));
    }
}

fn draw_learn(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let hov = hover(LEARN);
    let s = selected(shared);
    let cls = classifier(shared);
    for (spot, rr) in learn_spots(r) {
        let (label, on) = match spot {
            Spot::LearnButton => {
                let n = cls.classes[s].n;
                (
                    if learn_on(shared) {
                        format!("LEARNING SLOT {} ({n})", s + 1)
                    } else {
                        format!("LEARN SLOT {} ({n})", s + 1)
                    },
                    learn_on(shared),
                )
            }
            Spot::Auto(n) => (format!("AUTO {n}"), false),
            Spot::ClearSlot => ("CLEAR SLOT".into(), false),
            Spot::ClearAll => ("CLEAR ALL".into(), false),
            _ => continue,
        };
        button(c, rr, pal, &label, on, hov == Some(spot));
    }
}

/// What changes the displays.
pub fn look(id: u32, shared: &Shared) -> u64 {
    if id == VIEW {
        sync_sources(shared);
    }
    let mut h: u64 = 1469598103934665603;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(1099511628211);
    };
    let hv = *HOVER.lock().unwrap_or_else(|e| e.into_inner());
    mix(format!("{hv:?}").len() as u64
        ^ hv.map(|(i, s)| i as u64 * 131 + spot_code(s)).unwrap_or(7));
    mix(sget(shared, scope::SELECTED).to_bits() as u64);
    mix(sget(shared, scope::LEARN).to_bits() as u64);
    mix(shared.data_gen.load(std::sync::atomic::Ordering::Acquire));
    match id {
        VIEW => {
            mix(sget(shared, scope::POS).to_bits() as u64);
            mix(sget(shared, scope::HIT_COUNT).to_bits() as u64);
            mix(sget(shared, scope::FLAGS).to_bits() as u64);
            for p in [THRESHOLD, SPLIT, KEY_ON, CONFIDENCE] {
                mix(shared.get(p).to_bits() as u64);
            }
            for s in 0..SLOTS {
                mix(shared.get(sp(s, S_SOURCE)).to_bits() as u64);
            }
        }
        PADS | SLOTBAR => {
            mix(sget(shared, scope::POS).to_bits() as u64 / 4);
            for s in 0..SLOTS {
                for row in [S_SOURCE, S_MODE, S_OUT] {
                    mix(shared.get(sp(s, row)).to_bits() as u64);
                }
                mix(sget(shared, scope::LIGHT + s).to_bits() as u64);
                let i = loader::slot_info(shared, s);
                mix(i.name.len() as u64 * 31 + i.count as u64 + i.loading as u64 * 7);
                mix(i.missing.as_ref().map(|m| m.len() as u64).unwrap_or(0));
            }
            mix(shared
                .strings_gen
                .load(std::sync::atomic::Ordering::Acquire));
        }
        _ => {}
    }
    h
}

fn spot_code(s: Spot) -> u64 {
    match s {
        Spot::Threshold => 1,
        Spot::Marker(k) => 100 + k as u64,
        Spot::Pad(p) => 200 + p as u64,
        Spot::Browse => 3,
        Spot::PiecePrev => 4,
        Spot::PieceNext => 5,
        Spot::Clear => 6,
        Spot::Play => 7,
        Spot::LearnButton => 8,
        Spot::Auto(n) => 300 + n as u64,
        Spot::ClearSlot => 9,
        Spot::ClearAll => 10,
    }
}

/// A new sample text makes its slot a sample slot; files dropped on a
/// pad (or anywhere: the selected slot) become its sample.
fn sync_sources(shared: &Shared) {
    for d in shared.take_drops() {
        let Some(p) = d.paths.first() else { continue };
        let s = (0..SLOTS)
            .find(|&s| pad_rect(s).contains(d.x, d.y))
            .unwrap_or_else(|| selected(shared));
        shared.set_string(s, &p.to_string_lossy());
        select(shared, s);
    }
    let now: [String; SLOTS] = std::array::from_fn(|i| shared.string(i));
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = seen.as_ref() {
        for s in 0..SLOTS {
            if now[s] != old[s]
                && !now[s].trim().is_empty()
                && shared.get(sp(s, S_SOURCE)) as usize != SRC_SAMPLE
            {
                shared.edit(sp(s, S_SOURCE), SRC_SAMPLE as f32, Gesture::Single);
            }
        }
    }
    *seen = Some(now);
}

/// The SFZ a sample text names, and its piece.
fn kit_path(spec: &str) -> Option<(PathBuf, Option<String>)> {
    let t = spec.trim();
    let (body, piece) = match t.rsplit_once('#') {
        Some((b, p)) if !p.contains('/') => (b, Some(p.to_string())),
        _ => (t, None),
    };
    let path = if let Some(name) = body.strip_prefix("kit:") {
        crate::samples::kits()
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name.trim()))
            .map(|(_, p)| p)?
    } else {
        niruaudio::filebrowse::expand(body, &niruaudio::filebrowse::home())
    };
    let is_sfz = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("sfz"));
    is_sfz.then_some((path, piece))
}

fn step_piece(shared: &Shared, s: usize, d: i32) {
    let spec = shared.string(s);
    let Some((path, piece)) = kit_path(&spec) else {
        return;
    };
    let pieces = crate::samples::kit_pieces(&path);
    if pieces.is_empty() {
        return;
    }
    let cur = piece
        .and_then(|p| pieces.iter().position(|x| x.eq_ignore_ascii_case(&p)))
        .map(|i| i as i32)
        .unwrap_or(if d > 0 { -1 } else { 0 });
    let n = pieces.len() as i32;
    let next = (cur + d).rem_euclid(n) as usize;
    let body = match spec.trim().rsplit_once('#') {
        Some((b, p)) if !p.contains('/') => b.to_string(),
        _ => spec.trim().to_string(),
    };
    shared.set_string(s, &format!("{body}#{}", pieces[next]));
}

fn browse(shared: &Shared, s: usize) {
    let cur = shared.string(s);
    let start = if !cur.trim().is_empty() && !cur.starts_with("kit:") && !cur.starts_with("lib:") {
        let p = niruaudio::filebrowse::expand(
            cur.split('#').next().unwrap_or(""),
            &niruaudio::filebrowse::home(),
        );
        if p.is_dir() {
            p
        } else {
            p.parent().map(Path::to_path_buf).unwrap_or_default()
        }
    } else {
        crate::samples::library_roots()
            .into_iter()
            .next()
            .unwrap_or_else(niruaudio::filebrowse::home)
    };
    shared.request_browse(BrowseRequest {
        slot: s,
        start,
        exts: ["wav", "wave", "flac", "aif", "aiff", "ogg", "mp3", "sfz"]
            .iter()
            .map(|e| e.to_string())
            .collect(),
        folders: true,
        title: format!("Slot {}: a sample, a folder or a kit", s + 1),
        key: "nirutrigger".into(),
    });
}

// ---------------------------------------------------------------- mouse

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let (x, y) = (x + r.x, y + r.y);
    match ev {
        MouseEvent::Move => {
            let new = spot_at(id, x, y, r, shared).map(|s| (id, s));
            let mut hv = HOVER.lock().unwrap_or_else(|e| e.into_inner());
            let mine = hv.map(|(i, _)| i == id).unwrap_or(true);
            if mine && *hv != new {
                *hv = new;
                return true;
            }
            false
        }
        MouseEvent::Drag => {
            let dragging = *DRAG.lock().unwrap_or_else(|e| e.into_inner());
            if id == VIEW && dragging {
                shared.edit(THRESHOLD, view::threshold_at(r, y), Gesture::Drag);
                return true;
            }
            false
        }
        MouseEvent::Up => {
            let mut d = DRAG.lock().unwrap_or_else(|e| e.into_inner());
            if *d {
                *d = false;
                shared.edit(THRESHOLD, shared.get(THRESHOLD), Gesture::End);
                return true;
            }
            false
        }
        MouseEvent::Wheel { .. } => false,
        MouseEvent::Down { button, .. } => {
            let Some(spot) = spot_at(id, x, y, r, shared) else {
                return false;
            };
            click(spot, button, r, y, shared);
            true
        }
    }
}

fn click(spot: Spot, _button: u8, r: R, y: f32, shared: &Shared) {
    let s = selected(shared);
    match spot {
        Spot::Threshold => {
            *DRAG.lock().unwrap_or_else(|e| e.into_inner()) = true;
            shared.edit(THRESHOLD, view::threshold_at(r, y), Gesture::Begin);
        }
        Spot::Marker(k) => {
            if learn_on(shared) {
                let mut c = classifier(shared);
                c.add_vector(&vector_of(shared, k), s as u8);
                store_classifier(shared, &c);
                set_split(shared, true);
            } else {
                let b = scope::HITS + k * scope::HIT_F;
                let cl = sget(shared, b + scope::H_CLASS);
                if cl >= 0.5 {
                    select(shared, ((cl - 1.0).round() as usize).min(SLOTS - 1));
                }
            }
        }
        Spot::Pad(p) => {
            select(shared, p);
            sset(shared, scope::AUDITION, p as f32 + 1.0);
            shared.wake();
        }
        Spot::Browse => browse(shared, s),
        Spot::PiecePrev => step_piece(shared, s, -1),
        Spot::PieceNext => step_piece(shared, s, 1),
        Spot::Clear => {
            shared.set_string(s, "");
            shared.edit(sp(s, S_SOURCE), SRC_OFF as f32, Gesture::Single);
        }
        Spot::Play => {
            sset(shared, scope::AUDITION, s as f32 + 1.0);
            shared.wake();
        }
        Spot::LearnButton => {
            let on = !learn_on(shared);
            sset(shared, scope::LEARN, on as u8 as f32);
            if on {
                set_split(shared, true);
            }
        }
        Spot::Auto(n) => {
            let hist = history(shared);
            let vs: Vec<[f32; DIMS]> = hist.iter().map(|h| vector_of(shared, h.0)).collect();
            if vs.len() >= n {
                let mut c = Classifier::auto_vectors(&vs, n);
                c.min_confidence = shared.get(CONFIDENCE) * 0.01;
                store_classifier(shared, &c);
                set_split(shared, true);
            } else {
                shared.set_status("Play some hits first: AUTO sorts the hits in view");
            }
        }
        Spot::ClearSlot => {
            let mut c = classifier(shared);
            c.clear_class(s as u8);
            store_classifier(shared, &c);
        }
        Spot::ClearAll => {
            store_classifier(shared, &Classifier::new());
        }
    }
}

pub fn help(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    let (x, y) = (x + r.x, y + r.y);
    let s = spot_at(id, x, y, r, shared)?;
    Some(
        match s {
            Spot::Threshold => "Drag: the threshold, nothing quieter is a hit",
            Spot::Marker(_) => {
                if learn_on(shared) {
                    "Click: this hit is an example of the selected slot"
                } else {
                    "A hit; click it to select its slot (LEARN to teach)"
                }
            }
            Spot::Pad(_) => "Click: select the slot and hear it",
            Spot::Browse => "A sample, a folder (round robins) or a kit (SFZ)",
            Spot::PiecePrev | Spot::PieceNext => "The kit piece this slot plays",
            Spot::Clear => "Empty the slot",
            Spot::Play => "Hear the slot",
            Spot::LearnButton => "Then click a few hits of this slot's sound",
            Spot::Auto(_) => "Sort the hits in view into this many slots",
            Spot::ClearSlot => "Forget what the selected slot learned",
            Spot::ClearAll => "Forget every learned sound",
        }
        .to_string(),
    )
}

/// The LCD's note: how many slots play, SPLIT.
pub fn lcd_note(shared: &Shared) -> String {
    let n = (0..SLOTS)
        .filter(|&s| shared.get(sp(s, S_SOURCE)) >= 0.5)
        .count();
    let mut t = format!("{n} SLOT{}", if n == 1 { "" } else { "S" });
    if shared.get(SPLIT) >= 0.5 {
        t.push_str("  SPLIT");
    }
    t
}
