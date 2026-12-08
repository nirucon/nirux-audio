//! The shape display: draw and edit the current lane's pattern (volume,
//! cutoff and pan curves, gate steps, stutter steps), with template
//! buttons, snap, copy and paste, and a playhead drawn as an overlay.
//!
//! Mouse on a curve: click an empty spot to add a node (and drag it),
//! drag a node to move it, right-click a node to delete it, double-click a
//! node to make it a step (hold) or a ramp again, drag the small handle in
//! the middle of a segment (or turn the wheel over it) to bend it. Shift
//! turns snapping off. Steps: click to switch on or off and drag to paint,
//! right-click for an accent, Shift-click for a tie.
use crate::engine::scope;
use crate::params::*;
use crate::pattern::{self, Node, Shape, Steps, ACCENT, MAX_NODES, OFF, ON, SLOTS, TIE, X_SPAN};
use crate::{PAGES, PAGE_FLT, PAGE_GATE, PAGE_PAN, PAGE_STUT, PAGE_VOL};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub const SHAPES: u32 = 0;

/// Snap choices (divisions of the cycle; 0 is off).
const SNAPS: [u32; 6] = [4, 8, 16, 32, 64, 0];
const SNAP_DEFAULT: usize = 2;

/// Copied pattern words: (kind 0 shape, 1 gate, 2 stutter; the words).
static CLIPBOARD: Mutex<Option<(u8, Vec<u32>)>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Btn {
    Template(usize),
    Random,
    Snap,
    Copy,
    Paste,
}

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub fn page(shared: &Shared) -> usize {
    (slot(shared, scope::PAGE).max(0.0) as usize).min(PAGES.len() - 1)
}

/// The pattern parameter of each page.
const PATTERN_PARAM: [usize; 5] = [
    VOL_PATTERN,
    FLT_PATTERN,
    PAN_PATTERN,
    GATE_PATTERN,
    STUT_PATTERN,
];
const ON_PARAM: [usize; 5] = [VOL_ON, FLT_ON, PAN_ON, GATE_ON, STUT_MODE];
const RATE_PARAM: [usize; 4] = [VOL_RATE, FLT_RATE, PAN_RATE, GATE_RATE];

fn cur_slot(shared: &Shared, pg: usize) -> usize {
    idx(shared.get(PATTERN_PARAM[pg]), SLOTS)
}

fn snap_index(shared: &Shared) -> usize {
    let s = slot(shared, scope::SNAP) as usize;
    if s == 0 {
        SNAP_DEFAULT
    } else {
        (s - 1).min(SNAPS.len() - 1)
    }
}

/// The plot inside the display (relative to the display).
pub fn plot(rect: R) -> R {
    R::new(8.0, 20.0, rect.w - 16.0, rect.h - 52.0)
}

/// The buttons along the bottom (relative to the display).
pub fn buttons(pg: usize, rect: R) -> Vec<(R, Btn)> {
    let y = rect.h - 26.0;
    let mut v = Vec::new();
    let mut x = 8.0;
    let n = match pg {
        PAGE_GATE => pattern::GATE_TEMPLATES.len(),
        PAGE_STUT => pattern::STUT_TEMPLATES.len(),
        _ => pattern::TEMPLATES.len(),
    };
    for i in 0..n {
        v.push((R::new(x, y, 62.0, 18.0), Btn::Template(i)));
        x += 66.0;
    }
    if pg >= PAGE_GATE {
        v.push((R::new(x, y, 62.0, 18.0), Btn::Random));
    }
    let mut rx = rect.w - 8.0;
    let mut right = |w: f32, b: Btn, v: &mut Vec<(R, Btn)>| {
        rx -= w;
        v.push((R::new(rx, y, w, 18.0), b));
        rx -= 4.0;
    };
    right(56.0, Btn::Paste, &mut v);
    right(52.0, Btn::Copy, &mut v);
    if pg < PAGE_GATE {
        right(84.0, Btn::Snap, &mut v);
    }
    v
}

fn btn_label(pg: usize, b: Btn, shared: &Shared) -> String {
    match b {
        Btn::Template(i) => match pg {
            PAGE_GATE => pattern::GATE_TEMPLATES[i].to_string(),
            PAGE_STUT => pattern::STUT_TEMPLATES[i].to_string(),
            _ => pattern::TEMPLATES[i].to_string(),
        },
        Btn::Random => "RANDOM".into(),
        Btn::Copy => "COPY".into(),
        Btn::Paste => "PASTE".into(),
        Btn::Snap => match SNAPS[snap_index(shared)] {
            0 => "SNAP OFF".into(),
            d => format!("SNAP 1/{d}"),
        },
    }
}

fn get_shape(shared: &Shared, lane: usize, s: usize) -> Shape {
    pattern::read_shape(|i| shared.data_get(i), lane, s)
}

fn put_shape(shared: &Shared, lane: usize, s: usize, sh: &Shape) {
    pattern::write_shape(|i, v| shared.data_set(i, v), lane, s, sh);
}

fn get_steps(shared: &Shared, s: usize) -> Steps {
    pattern::read_gate(|i| shared.data_get(i), s)
}

fn put_steps(shared: &Shared, s: usize, st: &Steps) {
    pattern::write_gate(|i, v| shared.data_set(i, v), s, st);
}

fn get_stut(shared: &Shared, s: usize) -> u32 {
    pattern::read_stutter(|i| shared.data_get(i), s)
}

fn put_stut(shared: &Shared, s: usize, bits: u32) {
    pattern::write_stutter(|i, v| shared.data_set(i, v), s, bits);
}

fn gate_steps(shared: &Shared) -> usize {
    GATE_STEP_N[idx(shared.get(GATE_STEPS), GATE_STEP_N.len())]
}

fn stut_steps(shared: &Shared) -> usize {
    (4.0 / GRID_BEATS[idx(shared.get(STUT_GRID), GRIDS.len())]).round() as usize
}

/// A node's position in the plot.
fn node_xy(p: &R, n: &Node) -> (f32, f32) {
    (
        p.x + p.w * n.x as f32 / X_SPAN as f32,
        p.bottom() - p.h * n.y,
    )
}

/// The middle of segment `i` (from node i to the next, wrapping), where
/// its bend handle sits.
fn handle_xy(p: &R, sh: &Shape, i: usize) -> Option<(f32, f32)> {
    let nodes = sh.nodes();
    if nodes.len() < 2 || nodes[i].hold {
        return None;
    }
    let a = nodes[i].x as f32;
    let b = if i + 1 < nodes.len() {
        nodes[i + 1].x as f32
    } else {
        nodes[0].x as f32 + X_SPAN as f32
    };
    if b - a < 40.0 {
        return None;
    }
    let mid = (a + b) * 0.5;
    let ph = (mid / X_SPAN as f32).rem_euclid(1.0);
    let x = p.x + p.w * ph;
    // The handle of the wrapping segment sits inside the plot.
    let x = if mid >= X_SPAN as f32 {
        x
    } else {
        x.min(p.right())
    };
    Some((x, p.bottom() - p.h * sh.value(ph)))
}

fn hit_node(p: &R, sh: &Shape, x: f32, y: f32) -> Option<usize> {
    let mut best = None;
    let mut bd = 8.0f32;
    for (i, n) in sh.nodes().iter().enumerate() {
        let (nx, ny) = node_xy(p, n);
        let d = ((nx - x).powi(2) + (ny - y).powi(2)).sqrt();
        if d < bd {
            bd = d;
            best = Some(i);
        }
    }
    best
}

fn hit_handle(p: &R, sh: &Shape, x: f32, y: f32) -> Option<usize> {
    (0..sh.n).find(|&i| {
        handle_xy(p, sh, i).is_some_and(|(hx, hy)| (hx - x).abs() < 6.0 && (hy - y).abs() < 6.0)
    })
}

/// The segment under x (its first node).
fn segment_at(p: &R, sh: &Shape, x: f32) -> usize {
    let px = ((x - p.x) / p.w * X_SPAN as f32).clamp(0.0, X_SPAN as f32 - 1.0) as u16;
    let nodes = sh.nodes();
    let mut s = nodes.len() - 1;
    for (i, n) in nodes.iter().enumerate() {
        if n.x <= px {
            s = i;
        }
    }
    s
}

fn snap_x(shared: &Shared, x01: f32, free: bool) -> u16 {
    let d = SNAPS[snap_index(shared)];
    let v = if free || d == 0 {
        x01
    } else {
        (x01 * d as f32).round() / d as f32
    };
    ((v * X_SPAN as f32).round() as i32).clamp(0, X_SPAN as i32 - 1) as u16
}

fn drag(shared: &Shared) -> (u32, usize) {
    (
        slot(shared, scope::DRAG) as u32,
        slot(shared, scope::DRAG_INDEX).max(0.0) as usize,
    )
}

fn set_drag(shared: &Shared, kind: u32, i: usize) {
    shared.scope[scope::DRAG].set(kind as f32);
    shared.scope[scope::DRAG_INDEX].set(i as f32);
}

/// The bend that makes segment `i` pass through height `y` at its middle.
fn tension_through(sh: &Shape, i: usize, y: f32) -> Option<f32> {
    let nodes = sh.nodes();
    let a = nodes[i].y;
    let b = nodes[(i + 1) % nodes.len()].y;
    if (b - a).abs() < 0.02 {
        return None;
    }
    let q = ((y - a) / (b - a)).clamp(0.01, 0.99);
    // q = 0.5^e and e = 4^tension.
    let e = q.ln() / 0.5f32.ln();
    Some((e.ln() / 4f32.ln()).clamp(-1.0, 1.0))
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let pg = page(shared);
    let s = cur_slot(shared, pg);
    if let MouseEvent::Down { button: 1, .. } = ev {
        for (r, b) in buttons(pg, rect) {
            if r.contains(x, y) {
                button(pg, s, b, shared);
                return true;
            }
        }
    }
    let p = plot(rect);
    match pg {
        PAGE_VOL | PAGE_FLT | PAGE_PAN => shape_mouse(pg, s, ev, x, y, &p, shared),
        PAGE_GATE => steps_mouse(true, s, ev, x, y, &p, shared),
        _ => steps_mouse(false, s, ev, x, y, &p, shared),
    }
}

fn button(pg: usize, s: usize, b: Btn, shared: &Shared) {
    match (b, pg) {
        (Btn::Template(i), PAGE_GATE) => put_steps(shared, s, &pattern::gate_template(i)),
        (Btn::Template(i), PAGE_STUT) => put_stut(shared, s, pattern::stut_template(i)),
        (Btn::Template(i), _) => put_shape(shared, pg, s, &pattern::template(i)),
        (Btn::Random, _) => {
            let seed = shared.data_gen.load(Ordering::Relaxed) as u32 ^ (s as u32 * 7919);
            if pg == PAGE_GATE {
                let mut st = [OFF; pattern::MAX_STEPS];
                for (i, v) in st.iter_mut().enumerate() {
                    let h = pattern::hash(seed.wrapping_add(i as u32 * 2654435761));
                    *v = match h % 10 {
                        0..=3 => OFF,
                        4..=7 => ON,
                        8 => ACCENT,
                        _ => TIE,
                    };
                }
                st[0] = ACCENT;
                put_steps(shared, s, &Steps(st));
            } else {
                let mut bits = 0;
                for i in 0..32 {
                    if pattern::hash(seed.wrapping_add(i * 40503)) % 4 == 0 {
                        bits |= 1 << i;
                    }
                }
                put_stut(shared, s, bits);
            }
        }
        (Btn::Snap, _) => {
            let i = (snap_index(shared) + 1) % SNAPS.len();
            shared.scope[scope::SNAP].set((i + 1) as f32);
        }
        (Btn::Copy, _) => {
            let (kind, base, n) = match pg {
                PAGE_GATE => (1, pattern::gate_base(s), pattern::GATE_WORDS),
                PAGE_STUT => (2, pattern::stut_base(s), pattern::STUT_WORDS),
                _ => (0, pattern::shape_base(pg, s), pattern::SHAPE_WORDS),
            };
            // Copy what plays (a default pattern is written out first).
            match kind {
                1 => put_steps(shared, s, &get_steps(shared, s)),
                2 => put_stut(shared, s, get_stut(shared, s)),
                _ => put_shape(shared, pg, s, &get_shape(shared, pg, s)),
            }
            let words = (0..n).map(|i| shared.data_get(base + i)).collect();
            if let Ok(mut c) = CLIPBOARD.lock() {
                *c = Some((kind, words));
            }
        }
        (Btn::Paste, _) => {
            let clip = CLIPBOARD.lock().ok().and_then(|c| c.clone());
            if let Some((kind, words)) = clip {
                let (want, base) = match pg {
                    PAGE_GATE => (1, pattern::gate_base(s)),
                    PAGE_STUT => (2, pattern::stut_base(s)),
                    _ => (0, pattern::shape_base(pg, s)),
                };
                if kind == want {
                    for (i, w) in words.iter().enumerate().skip(1) {
                        shared.data_set(base + i, *w);
                    }
                    shared.data_set(base, words[0]);
                }
            }
        }
    }
}

fn shape_mouse(
    lane: usize,
    s: usize,
    ev: MouseEvent,
    x: f32,
    y: f32,
    p: &R,
    shared: &Shared,
) -> bool {
    let sh = get_shape(shared, lane, s);
    let y01 = ((p.bottom() - y) / p.h).clamp(0.0, 1.0);
    let x01 = ((x - p.x) / p.w).clamp(0.0, 1.0);
    match ev {
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            if !p.grow(6.0).contains(x, y) {
                return false;
            }
            let mut nodes: Vec<Node> = sh.nodes().to_vec();
            if let Some(i) = hit_node(p, &sh, x, y) {
                if button == 3 {
                    if nodes.len() > 1 {
                        nodes.remove(i);
                        put_shape(shared, lane, s, &Shape::from_nodes(&nodes));
                    }
                    return true;
                }
                if button == 1 && double {
                    nodes[i].hold = !nodes[i].hold;
                    put_shape(shared, lane, s, &Shape::from_nodes(&nodes));
                    return true;
                }
                if button == 1 {
                    // Write a default pattern out before it is edited.
                    put_shape(shared, lane, s, &sh);
                    set_drag(shared, 1, i);
                    return true;
                }
                return false;
            }
            if button == 1 {
                if let Some(i) = hit_handle(p, &sh, x, y) {
                    put_shape(shared, lane, s, &sh);
                    set_drag(shared, 2, i);
                    return true;
                }
                if nodes.len() >= MAX_NODES {
                    return true;
                }
                let nx = snap_x(shared, x01, shift);
                if nodes.iter().any(|n| n.x == nx) {
                    return true;
                }
                nodes.push(Node::new(nx, y01));
                let new = Shape::from_nodes(&nodes);
                let i = new.nodes().iter().position(|n| n.x == nx).unwrap_or(0);
                put_shape(shared, lane, s, &new);
                set_drag(shared, 1, i);
                return true;
            }
            false
        }
        MouseEvent::Drag => {
            let (kind, i) = drag(shared);
            if i >= sh.n {
                return false;
            }
            let mut nodes: Vec<Node> = sh.nodes().to_vec();
            match kind {
                1 => {
                    // Between the neighbours, so the order stays.
                    let lo = if i > 0 { nodes[i - 1].x + 1 } else { 0 };
                    let hi = if i + 1 < nodes.len() {
                        nodes[i + 1].x.saturating_sub(1)
                    } else {
                        X_SPAN as u16 - 1
                    };
                    let free = false;
                    let nx = snap_x(shared, x01, free).clamp(lo.min(hi), hi.max(lo));
                    nodes[i].x = nx;
                    nodes[i].y = y01;
                }
                2 => match tension_through(&sh, i, y01) {
                    Some(t) => nodes[i].tension = t,
                    None => return false,
                },
                _ => return false,
            }
            put_shape(shared, lane, s, &Shape::from_nodes(&nodes));
            true
        }
        MouseEvent::Up => {
            set_drag(shared, 0, 0);
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            if !p.contains(x, y) || sh.n < 2 {
                return false;
            }
            let i = segment_at(p, &sh, x);
            let mut nodes: Vec<Node> = sh.nodes().to_vec();
            if nodes[i].hold {
                return false;
            }
            nodes[i].tension = (nodes[i].tension + dy.signum() * 0.1).clamp(-1.0, 1.0);
            put_shape(shared, lane, s, &Shape::from_nodes(&nodes));
            true
        }
        MouseEvent::Move => false,
    }
}

fn cell_at(p: &R, n: usize, x: f32, y: f32) -> Option<usize> {
    if !p.contains(x, y) {
        return None;
    }
    Some((((x - p.x) / p.w * n as f32) as usize).min(n - 1))
}

fn steps_mouse(
    gate: bool,
    s: usize,
    ev: MouseEvent,
    x: f32,
    y: f32,
    p: &R,
    shared: &Shared,
) -> bool {
    let n = if gate {
        gate_steps(shared)
    } else {
        stut_steps(shared)
    };
    match ev {
        MouseEvent::Down { button, shift, .. } => {
            let Some(c) = cell_at(p, n, x, y) else {
                return false;
            };
            if gate {
                let mut st = get_steps(shared, s);
                let new = match (button, shift) {
                    (3, _) => {
                        if st.0[c] == ACCENT {
                            ON
                        } else {
                            ACCENT
                        }
                    }
                    (1, true) => {
                        if st.0[c] == TIE {
                            OFF
                        } else {
                            TIE
                        }
                    }
                    (1, false) => {
                        if st.0[c] == OFF {
                            ON
                        } else {
                            OFF
                        }
                    }
                    _ => return false,
                };
                st.0[c] = new;
                put_steps(shared, s, &st);
                set_drag(shared, 3, new as usize);
                shared.scope[scope::DRAG_LAST].set(c as f32);
            } else {
                if button != 1 {
                    return false;
                }
                let mut bits = get_stut(shared, s);
                bits ^= 1 << c;
                put_stut(shared, s, bits);
                set_drag(shared, 3, ((bits >> c) & 1) as usize);
                shared.scope[scope::DRAG_LAST].set(c as f32);
            }
            true
        }
        MouseEvent::Drag => {
            let (kind, val) = drag(shared);
            let Some(c) = cell_at(p, n, x, y.clamp(p.y + 1.0, p.bottom() - 1.0)) else {
                return false;
            };
            if kind != 3 {
                return false;
            }
            // Every step between the last one painted and this one.
            let last = (slot(shared, scope::DRAG_LAST).max(0.0) as usize).min(n - 1);
            shared.scope[scope::DRAG_LAST].set(c as f32);
            let (a, b) = if last <= c { (last, c) } else { (c, last) };
            if gate {
                let mut st = get_steps(shared, s);
                let old = st;
                for v in &mut st.0[a..=b] {
                    *v = val as u8;
                }
                if st == old {
                    return false;
                }
                put_steps(shared, s, &st);
            } else {
                let old = get_stut(shared, s);
                let mut bits = old;
                for k in a..=b {
                    bits = (bits & !(1 << k)) | ((val as u32 & 1) << k);
                }
                if bits == old {
                    return false;
                }
                put_stut(shared, s, bits);
            }
            true
        }
        MouseEvent::Up => {
            set_drag(shared, 0, 0);
            false
        }
        _ => false,
    }
}

pub fn help(x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let pg = page(shared);
    for (r, b) in buttons(pg, rect) {
        if r.contains(x, y) {
            return Some(
                match b {
                    Btn::Template(_) if pg == PAGE_GATE => "Load this step pattern",
                    Btn::Template(_) if pg == PAGE_STUT => "Load these stutter steps",
                    Btn::Template(_) => "Replace the shape with this one",
                    Btn::Random => "Fill with random steps",
                    Btn::Snap => "Grid that new and moved nodes snap to",
                    Btn::Copy => "Copy this pattern",
                    Btn::Paste => "Paste a copied pattern here",
                }
                .into(),
            );
        }
    }
    let p = plot(rect);
    if !p.contains(x, y) {
        return None;
    }
    Some(
        match pg {
            PAGE_GATE => "Click: on/off. Right: accent. Shift: tie",
            PAGE_STUT => "Click a step to repeat it",
            _ => {
                let sh = get_shape(shared, pg, cur_slot(shared, pg));
                if hit_node(&p, &sh, x, y).is_some() {
                    "Drag. Right-click deletes, double: step"
                } else if hit_handle(&p, &sh, x, y).is_some() {
                    "Drag to bend this segment"
                } else {
                    "Click adds a node. Wheel bends"
                }
            }
        }
        .into(),
    )
}

/// Changes whenever the picture changes (not the playhead).
pub fn look(shared: &Shared) -> u64 {
    let pg = page(shared);
    let mut h = shared.data_gen.load(Ordering::Relaxed);
    h ^= (pg as u64) << 56;
    h ^= (slot(shared, scope::SNAP) as u64) << 50;
    h ^= (slot(shared, scope::CLOCK) as u64) << 47;
    h ^= ((slot(shared, scope::HAS_SC) > 0.5) as u64) << 46;
    h ^= ((slot(shared, scope::BPM) * 10.0) as u64) << 30;
    for (k, p) in [
        PATTERN_PARAM[pg],
        ON_PARAM[pg],
        VOL_RATE,
        FLT_RATE,
        PAN_RATE,
        GATE_RATE,
        GATE_STEPS,
        GATE_LENGTH,
        STUT_GRID,
        STUT_REPEAT,
        FLT_TYPE,
        FLT_MIN,
        FLT_MAX,
        TRIG_SOURCE,
        TRIG_MODE,
    ]
    .iter()
    .enumerate()
    {
        h ^= (shared.get(*p).to_bits() as u64).rotate_left(3 * k as u32 + 1);
    }
    h
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, text);
}

pub fn background(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    let p = abs(rect, plot(rect));
    for k in 0..=4 {
        let y = p.bottom() - p.h * k as f32 / 4.0;
        let a = if k == 0 || k == 4 { 0.5 } else { 0.25 };
        c.line(p.x, y, p.right(), y, pal.lcd_dim, a, 1.0);
    }
}

fn abs(rect: R, r: R) -> R {
    R::new(rect.x + r.x, rect.y + r.y, r.w, r.h)
}

fn rate_name(shared: &Shared, p: usize) -> &'static str {
    RATES[idx(shared.get(p), RATES.len())]
}

fn clock_text(shared: &Shared) -> String {
    let bpm = slot(shared, scope::BPM);
    let bpm = if bpm > 1.0 { bpm } else { 120.0 };
    match slot(shared, scope::CLOCK) as u32 {
        2 => {
            let src = idx(shared.get(TRIG_SOURCE), TRIG_SOURCES.len());
            let what = if src == TRIG_SIDECHAIN {
                if slot(shared, scope::HAS_SC) > 0.5 {
                    "SIDECHAIN HITS"
                } else {
                    "NO SIDECHAIN: INPUT HITS"
                }
            } else {
                "INPUT HITS"
            };
            let mode = if shared.get(TRIG_MODE) >= 0.5 {
                "ONE-SHOT"
            } else {
                "LOOP"
            };
            format!("RESTART BY {what}  {mode}  {bpm:.0} BPM")
        }
        1 => format!("SONG  {bpm:.0} BPM"),
        _ => format!("FREE  {bpm:.0} BPM"),
    }
}

/// The y labels of a lane.
fn y_labels(pg: usize, shared: &Shared) -> (String, String) {
    match pg {
        PAGE_VOL => ("FULL".into(), "-DEPTH".into()),
        PAGE_FLT => {
            let (lo, hi) = (shared.get(FLT_MIN), shared.get(FLT_MAX));
            let f = |v: f32| {
                if v >= 1000.0 {
                    format!("{:.1}K", v / 1000.0)
                } else {
                    format!("{v:.0}")
                }
            };
            if idx(shared.get(FLT_TYPE), 3) == 2 {
                (format!("HP {}", f(lo)), format!("HP {}", f(hi)))
            } else {
                (f(hi), f(lo))
            }
        }
        _ => ("RIGHT".into(), "LEFT".into()),
    }
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let pg = page(shared);
    let s = cur_slot(shared, pg);
    let p = abs(rect, plot(rect));
    let on = match pg {
        PAGE_STUT => idx(shared.get(STUT_MODE), STUT_MODES.len()) != STUT_OFF,
        _ => shared.get(ON_PARAM[pg]) >= 0.5,
    };
    let alpha = if on { 1.0 } else { 0.45 };
    // Header line.
    let what = match pg {
        PAGE_GATE => format!(
            "GATE {}  {} STEPS OF {}",
            PATTERNS[s],
            gate_steps(shared),
            rate_name(shared, GATE_RATE)
        ),
        PAGE_STUT => format!(
            "STUTTER {}  {}  REPEAT {} IN STEPS OF {}",
            PATTERNS[s],
            STUT_MODES[idx(shared.get(STUT_MODE), STUT_MODES.len())].to_uppercase(),
            REPEATS[idx(shared.get(STUT_REPEAT), REPEATS.len())],
            GRIDS[idx(shared.get(STUT_GRID), GRIDS.len())]
        ),
        _ => format!(
            "{} {}  ONE CYCLE {}",
            PAGES[pg],
            PATTERNS[s],
            rate_name(shared, RATE_PARAM[pg]).to_uppercase()
        ),
    };
    let what = if on { what } else { format!("{what}  (OFF)") };
    caption(c, rect.x + 8.0, rect.y + 6.0, Align::Left, pal, 0.9, &what);
    caption(
        c,
        rect.right() - 8.0,
        rect.y + 6.0,
        Align::Right,
        pal,
        0.75,
        &clock_text(shared),
    );

    match pg {
        PAGE_VOL | PAGE_FLT | PAGE_PAN => draw_shape(c, &p, pg, s, shared, pal, alpha),
        PAGE_GATE => draw_gate(c, &p, s, shared, pal, alpha),
        _ => draw_stutter(c, &p, s, shared, pal, alpha),
    }

    // Buttons.
    for (r, b) in buttons(pg, rect) {
        let r = abs(rect, r);
        let lit = matches!(b, Btn::Snap) && SNAPS[snap_index(shared)] != 0;
        c.rrect(r, 3.0, pal.lcd_dim, if lit { 0.35 } else { 0.18 });
        c.rrect_stroke(r.shrink(0.5), 3.0, pal.lcd_on, 0.35, 1.0);
        caption(
            c,
            r.cx(),
            r.y + 5.0,
            Align::Center,
            pal,
            0.9,
            &btn_label(pg, b, shared),
        );
    }
}

fn draw_shape(
    c: &mut Canvas,
    p: &R,
    pg: usize,
    s: usize,
    shared: &Shared,
    pal: &Palette,
    alpha: f32,
) {
    let sh = get_shape(shared, pg, s);
    // Snap grid and quarters of the cycle.
    let d = SNAPS[snap_index(shared)].max(4);
    for k in 1..d {
        let x = p.x + p.w * k as f32 / d as f32;
        let strong = k * 4 % d == 0;
        c.line(
            x,
            p.y,
            x,
            p.bottom(),
            pal.lcd_dim,
            if strong { 0.45 } else { 0.18 },
            1.0,
        );
    }
    if pg == PAGE_PAN {
        let y = p.cy();
        c.line(p.x, y, p.right(), y, pal.lcd_dim, 0.6, 1.0);
    }
    let (top, bottom) = y_labels(pg, shared);
    caption(c, p.x + 10.0, p.y + 2.0, Align::Left, pal, 0.5, &top);
    caption(
        c,
        p.x + 10.0,
        p.bottom() - 11.0,
        Align::Left,
        pal,
        0.5,
        &bottom,
    );
    // The curve.
    let n = (p.w / 2.0) as usize;
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let ph = i as f32 / n as f32;
            (
                p.x + p.w * ph,
                p.bottom() - p.h * sh.value(ph.min(0.999_99)),
            )
        })
        .collect();
    let mut area = Vec::with_capacity(pts.len() + 2);
    area.push((p.x, p.bottom()));
    area.extend_from_slice(&pts);
    area.push((p.right(), p.bottom()));
    c.polygon(&area, pal.accent, 0.12 * alpha);
    c.polyline(&pts, pal.accent, alpha, 1.8);
    // Handles and nodes.
    for i in 0..sh.n {
        if let Some((hx, hy)) = handle_xy(p, &sh, i) {
            c.ring(hx, hy, 2.5, pal.lcd_on, 0.5 * alpha, 1.0);
        }
    }
    let (dk, di) = drag(shared);
    for (i, nd) in sh.nodes().iter().enumerate() {
        let (x, y) = node_xy(p, nd);
        let hot = dk == 1 && di == i;
        let col = if hot { pal.warn } else { pal.lcd_on };
        if nd.hold {
            c.rect(R::new(x - 3.5, y - 3.5, 7.0, 7.0), col, alpha);
        } else {
            c.circle(x, y, 3.8, col, alpha);
        }
    }
}

fn draw_gate(c: &mut Canvas, p: &R, s: usize, shared: &Shared, pal: &Palette, alpha: f32) {
    let st = get_steps(shared, s);
    let n = gate_steps(shared);
    let cw = p.w / n as f32;
    let len = shared.get(GATE_LENGTH) * 0.01;
    for i in 0..n {
        let x = p.x + cw * i as f32;
        let strong = i % 4 == 0;
        c.line(
            x,
            p.y,
            x,
            p.bottom(),
            pal.lcd_dim,
            if strong { 0.45 } else { 0.2 },
            1.0,
        );
        let next = st.0[(i + 1) % n];
        let full = next == TIE;
        let h = match st.0[i] {
            OFF => 0.0,
            ACCENT => 1.0,
            TIE => {
                // As tall as the step it continues.
                let mut j = i;
                let mut lv = 0.0;
                for _ in 0..n {
                    j = (j + n - 1) % n;
                    if st.0[j] != TIE {
                        lv = match st.0[j] {
                            OFF => 0.0,
                            ACCENT => 1.0,
                            _ => 0.72,
                        };
                        break;
                    }
                }
                lv
            }
            _ => 0.72,
        };
        if h > 0.0 {
            let w = if full { cw } else { cw * len };
            let r = R::new(x + 1.5, p.bottom() - p.h * h, (w - 3.0).max(2.0), p.h * h);
            c.rect(r, pal.accent, 0.75 * alpha);
            if st.0[i] == ACCENT {
                c.rect(R::new(r.x, r.y, r.w, 3.0), pal.warn, alpha);
            }
        } else {
            c.rect(
                R::new(x + 1.5, p.bottom() - 3.0, cw - 3.0, 3.0),
                pal.lcd_dim,
                0.5,
            );
        }
    }
}

fn draw_stutter(c: &mut Canvas, p: &R, s: usize, shared: &Shared, pal: &Palette, alpha: f32) {
    let bits = get_stut(shared, s);
    let n = stut_steps(shared);
    let cw = p.w / n as f32;
    let rep = REPEAT_BEATS[idx(shared.get(STUT_REPEAT), REPEATS.len())];
    let grid = GRID_BEATS[idx(shared.get(STUT_GRID), GRIDS.len())];
    let reps = (grid / rep).round().max(1.0) as usize;
    for i in 0..n {
        let x = p.x + cw * i as f32;
        c.line(
            x,
            p.y,
            x,
            p.bottom(),
            pal.lcd_dim,
            if i % 4 == 0 { 0.45 } else { 0.2 },
            1.0,
        );
        if bits & (1 << i) != 0 {
            let r = R::new(x + 1.5, p.y + p.h * 0.2, cw - 3.0, p.h * 0.8);
            c.rect(r, pal.accent, 0.3 * alpha);
            // The repeats inside the step.
            if reps > 1 && cw / reps as f32 >= 3.0 {
                for k in 0..reps {
                    let rx = r.x + r.w * k as f32 / reps as f32;
                    c.rect(
                        R::new(rx, r.y, (r.w / reps as f32 - 1.0).max(1.0), 4.0),
                        pal.accent,
                        0.9 * alpha,
                    );
                }
            } else {
                c.rect(R::new(r.x, r.y, r.w, 4.0), pal.accent, 0.9 * alpha);
            }
        } else {
            c.rect(
                R::new(x + 1.5, p.bottom() - 3.0, cw - 3.0, 3.0),
                pal.lcd_dim,
                0.5,
            );
        }
    }
}

fn playhead(shared: &Shared, pg: usize) -> f32 {
    slot(shared, scope::PHASE + pg.min(4)).clamp(0.0, 1.0)
}

pub fn overlay_look(shared: &Shared) -> u64 {
    let pg = page(shared);
    let ph = (playhead(shared, pg) * 2000.0) as u64;
    let v = if pg < 3 {
        (slot(shared, scope::VALUE + pg) * 200.0) as u64
    } else {
        (slot(shared, scope::GATE) * 50.0) as u64
    };
    1 | ph << 1 | v << 13 | (pg as u64) << 24 | ((slot(shared, scope::STUTTER) > 0.5) as u64) << 28
}

pub fn draw_overlay(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) -> Vec<R> {
    let pg = page(shared);
    let p = abs(rect, plot(rect));
    let x = p.x + p.w * playhead(shared, pg);
    let mut out = Vec::with_capacity(2);
    c.line(x, p.y, x, p.bottom(), pal.lcd_on, 0.7, 1.2);
    out.push(R::new(x - 2.0, p.y - 1.0, 4.0, p.h + 2.0));
    if pg < 3 {
        let y = p.bottom() - p.h * slot(shared, scope::VALUE + pg).clamp(0.0, 1.0);
        c.circle(x, y, 4.5, pal.warn, 0.95);
        out.push(R::new(x - 6.0, y - 6.0, 12.0, 12.0));
    }
    if pg == PAGE_STUT && slot(shared, scope::STUTTER) > 0.5 {
        let r = R::new(p.right() - 56.0, p.y + 2.0, 54.0, 12.0);
        c.rrect(r, 2.0, pal.warn, 0.85);
        c.text(
            Face::Mono,
            7.5,
            r.cx(),
            r.y + 2.0,
            Align::Center,
            pal.lcd_bg,
            1.0,
            "REPEAT",
        );
        out.push(r.grow(1.0));
    }
    out
}
