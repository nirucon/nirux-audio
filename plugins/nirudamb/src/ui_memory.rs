//! The LOOPS page (six decaying loopers), the DESCENT page (the macro, its
//! mapping and the gestures), and the loopers' marks on MIX and LIVE.
use crate::damb::scope;
use crate::descent::{self, Gest, DESC_SLOTS, GEST_BARS, GEST_SLOTS, GEST_WORDS};
use crate::looper;
use crate::params::*;
use crate::ui::{edit, key_cap, mono, txt, AMBER, GREEN, INK, INK_DIM, RED, SLOT};
use crate::ui2::CH_COLORS;
use niruaudio::gui::canvas::{Align, Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::KeyEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{AtomicF32, Shared};
use std::sync::Mutex;

/// One display per looper row (`LOOP_ROW + c`).
pub const LOOP_ROW: u32 = 50;
pub const DESC_INFO: u32 = 43;
pub const GESTURES: u32 = 44;

/// Assign mode: the values when it started (the editor's thread only).
static ASSIGN: Mutex<Option<Vec<f32>>> = Mutex::new(None);
/// A gesture waiting for the knob it will move: (slot, the values then).
static GEST_LEARN: Mutex<Option<(usize, Vec<f32>)>> = Mutex::new(None);

fn ok(sc: &[AtomicF32]) -> bool {
    sc.len() >= scope::END
}

/// A looper's state as shown: the parameter's word, or what the engine
/// is doing on the way (waiting for a bar line, recording).
pub fn loop_word(sc: &[AtomicF32], v: &[f32], c: usize) -> (&'static str, Option<Rgb>) {
    if !ok(sc) {
        return ("", None);
    }
    let ph = sc[scope::LOOP_PHASE + c].get() as u32;
    let st = v[lp(c, LP_STATE)] as usize;
    match (ph, st) {
        (1, looper::L_RECORD) => ("ARMED", Some(AMBER)),
        (2, _) => ("REC", Some(RED)),
        (3, looper::L_DUB) => ("DUB", Some(RED)),
        (3, _) => ("PLAY", Some(GREEN)),
        (4, _) => ("CUED", Some(AMBER)),
        (5, _) => ("STOP", None),
        _ => ("EMPTY", None),
    }
}

/// Press looper `c` (the engine decides: record, play, overdub).
pub fn press(shared: &Shared, c: usize, clear: bool) {
    let sc = &shared.scope;
    if !ok(sc) {
        return;
    }
    let bits = sc[scope::LOOP_PRESS].get() as u32 | 1 << (c + if clear { 8 } else { 0 });
    sc[scope::LOOP_PRESS].set(bits as f32);
    shared.wake();
}

fn gest_cmd(shared: &Shared, k: usize, cmd: u32) {
    let sc = &shared.scope;
    if ok(sc) {
        sc[scope::GEST_CMD + k].set(cmd as f32);
        shared.wake();
    }
}

// ---------------------------------------------------------------- LOOPS

/// The buttons of a looper row: REC, PLAY, DUB, STOP, CLEAR.
const LOOP_BUTTONS: [&str; 5] = ["REC", "PLAY", "DUB", "STOP", "CLEAR"];

fn loop_buttons(r: R) -> [R; 5] {
    let w = 40.0;
    let x0 = r.right() - 5.0 * (w + 4.0) - 4.0;
    std::array::from_fn(|i| R::new(x0 + i as f32 * (w + 4.0), r.y + 10.0, w, 22.0))
}

pub fn draw_loop(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, k: usize) {
    let sc = &shared.scope;
    if !ok(sc) {
        return;
    }
    let v = shared.snapshot();
    c.rrect(r, 4.0, SLOT, 0.9);
    c.rect(R::new(r.x, r.y, 4.0, r.h), CH_COLORS[k], 0.9);
    let src = SOURCES[(v[ch(k, C_SOURCE)] as usize).min(SOURCES.len() - 1)];
    txt(
        c,
        r.x + 12.0,
        r.y + 20.0,
        12.0,
        Align::Left,
        INK,
        &format!("LOOP {}  {}", k + 1, src.to_uppercase()),
    );
    let (word, col) = loop_word(sc, &v, k);
    mono(
        c,
        r.x + 12.0,
        r.y + 38.0,
        11.0,
        Align::Left,
        col.unwrap_or(INK_DIM),
        word,
    );
    let len = sc[scope::LOOP_LEN + k].get();
    let passes = sc[scope::LOOP_PASS + k].get() as u32;
    let info = if len > 0.0 {
        format!("{len:.1} S  PASS {passes}")
    } else {
        let bars = looper::LOOP_BARS[(v[lp(k, LP_BARS)] as usize).min(3)];
        format!("RECORDS {}", bars.to_uppercase())
    };
    mono(c, r.x + 70.0, r.y + 38.0, 9.0, Align::Left, INK_DIM, &info);
    // Where it is: the loop (or the recording) and the level.
    let bar = R::new(r.x + 12.0, r.y + 46.0, r.w - 24.0, 6.0);
    c.rrect(bar, 2.0, Rgb(20, 19, 18), 1.0);
    let p = sc[scope::LOOP_POS + k].get().clamp(0.0, 1.0);
    if p > 0.0 {
        c.rrect(
            R::new(bar.x, bar.y, bar.w * p, bar.h),
            2.0,
            col.unwrap_or(pal.accent),
            0.9,
        );
    }
    let pk = sc[scope::LOOP_PEAK + k].get();
    if pk > 0.0 {
        let db = (20.0 * pk.max(1e-6).log10()).max(-60.0);
        let n = (db + 60.0) / 60.0;
        c.rect(
            R::new(bar.x, bar.bottom() + 2.0, bar.w * n, 2.0),
            GREEN,
            0.7,
        );
    }
    let st = v[lp(k, LP_STATE)] as usize;
    for (i, b) in loop_buttons(r).iter().enumerate() {
        let lit = match i {
            0 => (st == looper::L_RECORD).then_some(RED),
            1 => (st == looper::L_PLAY).then_some(GREEN),
            2 => (st == looper::L_DUB).then_some(RED),
            3 => (st == looper::L_STOP).then_some(AMBER),
            _ => None,
        };
        key_cap(c, *b, lit, LOOP_BUTTONS[i], 9.0);
    }
}

pub fn loop_look(shared: &Shared, k: usize) -> u64 {
    let sc = &shared.scope;
    if !ok(sc) {
        return 0;
    }
    let mut h: u64 = 1469598103934665603;
    let mut add = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(1099511628211);
    };
    for r in 0..LP_STRIDE {
        add(shared.get(lp(k, r)).to_bits() as u64);
    }
    add(shared.get(ch(k, C_SOURCE)) as u64);
    add(sc[scope::LOOP_PHASE + k].get() as u64);
    add((sc[scope::LOOP_POS + k].get() * 200.0) as u64);
    add(sc[scope::LOOP_PASS + k].get() as u64);
    add((sc[scope::LOOP_LEN + k].get() * 10.0) as u64);
    add((sc[scope::LOOP_PEAK + k].get() * 50.0) as u64);
    h
}

fn loop_mouse(shared: &Shared, k: usize, x: f32, y: f32, r: R) -> bool {
    for (i, b) in loop_buttons(r).iter().enumerate() {
        if b.contains(x, y) {
            let st = match i {
                0 => looper::L_RECORD,
                1 => looper::L_PLAY,
                2 => looper::L_DUB,
                3 => looper::L_STOP,
                _ => looper::L_EMPTY,
            };
            edit(shared, lp(k, LP_STATE), st as f32);
            return true;
        }
    }
    // Elsewhere on the row: a press (record, play, overdub).
    press(shared, k, false);
    true
}

// ---------------------------------------------------------------- DESCENT

fn desc_map(shared: &Shared) -> descent::Map {
    let mut w = [0u32; DESC_SLOTS];
    for (k, x) in w.iter_mut().enumerate() {
        *x = shared.data_get(DESC_BASE + k);
    }
    descent::mapping(&w, &shared.snapshot())
}

fn desc_buttons(r: R) -> [R; 2] {
    [
        R::new(r.right() - 196.0, r.y + 10.0, 90.0, 22.0),
        R::new(r.right() - 100.0, r.y + 10.0, 90.0, 22.0),
    ]
}

pub fn assigning() -> bool {
    ASSIGN.lock().map(|a| a.is_some()).unwrap_or(false)
}

/// Start assign mode, or finish it: the knobs moved become the mapping
/// and go back to where they were.
pub fn assign_toggle(shared: &Shared) {
    let Ok(mut a) = ASSIGN.lock() else {
        return;
    };
    match a.take() {
        None => {
            *a = Some(shared.snapshot());
            shared.set_status("ASSIGN: TURN THE KNOBS TO WHERE DESCENT 100 % TAKES THEM");
        }
        Some(before) => {
            let after = shared.snapshot();
            let m = descent::assign(&before, &after);
            if m.n == 0 {
                shared.set_status("ASSIGN: NOTHING MOVED, THE MAPPING STAYS");
                return;
            }
            for k in 0..DESC_SLOTS {
                let w = if k < m.n {
                    descent::map_word(m.ids[k] as usize, m.depth[k])
                } else {
                    0
                };
                shared.data_edit(DESC_BASE + k, w);
            }
            for (id, _) in m.iter() {
                edit(shared, id, before[id]);
            }
            shared.set_status(&format!("DESCENT MOVES {} KNOBS", m.n));
        }
    }
}

pub fn factory(shared: &Shared) {
    if let Ok(mut a) = ASSIGN.lock() {
        *a = None;
    }
    for k in 0..DESC_SLOTS {
        shared.data_edit(DESC_BASE + k, 0);
    }
    shared.set_status("DESCENT: THE FACTORY MAPPING");
}

pub fn draw_desc(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    if !ok(sc) {
        return;
    }
    let v = shared.snapshot();
    let m = desc_map(shared);
    let amount = sc[scope::DESC_AMOUNT].get();
    c.rrect(r, 5.0, SLOT, 0.9);
    let title = if m.user {
        "THIS PATCH'S MAPPING"
    } else {
        "FACTORY MAPPING (FROM THE PATCH)"
    };
    txt(c, r.x + 12.0, r.y + 26.0, 13.0, Align::Left, INK, title);
    let asg = assigning();
    let [b0, b1] = desc_buttons(r);
    key_cap(
        c,
        b0,
        asg.then_some(RED),
        if asg { "DONE" } else { "ASSIGN" },
        9.0,
    );
    key_cap(c, b1, None, "FACTORY", 9.0);
    if asg {
        txt(
            c,
            r.x + 12.0,
            r.y + 50.0,
            11.0,
            Align::Left,
            AMBER,
            "Turn the knobs to where DESCENT at 100 % should take them, then DONE.",
        );
    }
    let y0 = r.y + 64.0;
    let rh = ((r.bottom() - 8.0 - y0) / DESC_SLOTS as f32).min(26.0);
    for (k, (id, d)) in m.iter().enumerate() {
        let y = y0 + k as f32 * rh;
        let p = &PARAMS[id];
        mono(c, r.x + 12.0, y + 14.0, 10.0, Align::Left, INK, p.name);
        // The depth: a bar from the middle.
        let bx = r.x + 230.0;
        let bw = 160.0;
        c.rect(R::new(bx, y + 7.0, bw, 6.0), Rgb(20, 19, 18), 1.0);
        c.rect(R::new(bx + bw * 0.5, y + 4.0, 1.0, 12.0), INK_DIM, 0.8);
        let w = bw * 0.5 * d.abs();
        let x = if d >= 0.0 {
            bx + bw * 0.5
        } else {
            bx + bw * 0.5 - w
        };
        c.rect(R::new(x, y + 7.0, w, 6.0), pal.accent, 0.9);
        mono(
            c,
            bx + bw + 8.0,
            y + 14.0,
            9.0,
            Align::Left,
            INK_DIM,
            &format!("{:+.0} %", d * 100.0),
        );
        // From where it is to where DESCENT takes it now.
        let now = p.from_normalized((p.to_normalized(v[id]) + d * amount).clamp(0.0, 1.0));
        mono(
            c,
            r.right() - 12.0,
            y + 14.0,
            9.0,
            Align::Right,
            if amount > 0.0 { INK } else { INK_DIM },
            &format!("{}  >  {}", p.format(v[id]), p.format(now)),
        );
    }
}

pub fn desc_look(shared: &Shared) -> u64 {
    let sc = &shared.scope;
    if !ok(sc) {
        return 0;
    }
    let mut h = (sc[scope::DESC_AMOUNT].get() * 1000.0) as u64;
    for k in 0..DESC_SLOTS {
        h = h
            .wrapping_mul(31)
            .wrapping_add(shared.data_get(DESC_BASE + k) as u64);
    }
    h = h.wrapping_mul(31).wrapping_add(shared.generation());
    h ^ (assigning() as u64) << 40
}

// ---------------------------------------------------------------- gestures

fn gest_header(shared: &Shared, k: usize) -> Gest {
    Gest::unpack(shared.data_get(GEST_BASE + k * GEST_WORDS))
}

fn gest_set(shared: &Shared, k: usize, g: Gest) {
    shared.data_edit(GEST_BASE + k * GEST_WORDS, g.pack());
}

/// A gesture lane and its parts: target, bars, the curve and the buttons
/// (REC, PLAY or STOP, DUB, CLEAR).
struct Lane {
    target: R,
    bars: R,
    curve: R,
    buttons: [R; 4],
}

fn lanes(r: R) -> [Lane; GEST_SLOTS] {
    let h = (r.h - 8.0) / GEST_SLOTS as f32;
    std::array::from_fn(|k| {
        let y = r.y + 4.0 + k as f32 * h;
        let bw = 44.0;
        let bx = r.right() - 4.0 * (bw + 4.0) - 6.0;
        Lane {
            target: R::new(r.x + 10.0, y + 6.0, 190.0, h - 12.0),
            bars: R::new(r.x + 206.0, y + 6.0, 60.0, h - 12.0),
            curve: R::new(r.x + 274.0, y + 4.0, bx - r.x - 284.0, h - 8.0),
            buttons: std::array::from_fn(|i| {
                R::new(bx + i as f32 * (bw + 4.0), y + 8.0, bw, h - 16.0)
            }),
        }
    })
}

/// A gesture learning its knob: the first knob moved since it started.
fn gest_learn_poll(shared: &Shared) {
    let Ok(mut l) = GEST_LEARN.lock() else {
        return;
    };
    let Some((k, before)) = l.as_ref() else {
        return;
    };
    let now = shared.snapshot();
    let moved = (0..COUNT).find(|&i| descent::gesturable(i) && (now[i] - before[i]).abs() > 1e-6);
    if let Some(id) = moved {
        let k = *k;
        let mut g = gest_header(shared, k);
        if g.target != Some(id) {
            // A new knob: what was recorded for the old one goes.
            g.recorded = false;
            g.on = false;
            for w in 1..GEST_WORDS {
                shared.data_edit(GEST_BASE + k * GEST_WORDS + w, 0);
            }
        }
        g.target = Some(id);
        gest_set(shared, k, g);
        shared.set_status(&format!(
            "GESTURE {}: {}",
            k + 1,
            PARAMS[id].name.to_uppercase()
        ));
        *l = None;
    }
}

fn learning(k: usize) -> bool {
    GEST_LEARN
        .lock()
        .map(|l| l.as_ref().is_some_and(|(s, _)| *s == k))
        .unwrap_or(false)
}

pub fn draw_gest(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    if !ok(sc) {
        return;
    }
    gest_learn_poll(shared);
    c.rrect(r, 5.0, SLOT, 0.9);
    for (k, l) in lanes(r).iter().enumerate() {
        let g = gest_header(shared, k);
        let state = sc[scope::GEST_STATE + k].get() as u32;
        let name = if learning(k) {
            "MOVE A KNOB...".to_string()
        } else {
            match g.target {
                Some(id) => PARAMS[id].name.to_uppercase(),
                None => "DESCENT (CLICK: ANOTHER)".to_string(),
            }
        };
        c.rrect(l.target, 3.0, Rgb(20, 19, 18), 1.0);
        mono(
            c,
            l.target.x + 8.0,
            l.target.cy() + 4.0,
            9.5,
            Align::Left,
            if learning(k) { AMBER } else { INK },
            &format!("{} {name}", k + 1),
        );
        key_cap(c, l.bars, None, GEST_BARS[g.bars.min(3)], 9.0);
        // The curve and where it plays.
        c.rrect(l.curve, 3.0, Rgb(8, 8, 9), 1.0);
        if g.recorded || state == 2 {
            let base = GEST_BASE + k * GEST_WORDS + 1;
            let words: Vec<u32> = (0..GEST_WORDS - 1)
                .map(|w| shared.data_get(base + w))
                .collect();
            let pts: Vec<(f32, f32)> = (0..descent::GEST_POINTS)
                .map(|i| {
                    let y = descent::point(&words, i) as f32 / 255.0;
                    (
                        l.curve.x + l.curve.w * i as f32 / (descent::GEST_POINTS - 1) as f32,
                        l.curve.bottom() - 3.0 - (l.curve.h - 6.0) * y,
                    )
                })
                .collect();
            c.polyline(&pts, if g.on { pal.accent } else { INK_DIM }, 1.0, 1.5);
        }
        if state > 0 {
            let x = l.curve.x + l.curve.w * sc[scope::GEST_POS + k].get().clamp(0.0, 1.0);
            let col = if state == 2 || state == 4 { RED } else { INK };
            c.line(x, l.curve.y, x, l.curve.bottom(), col, 0.8, 1.0);
        }
        let labels = [
            "REC",
            if state == 3 || state == 4 {
                "STOP"
            } else {
                "PLAY"
            },
            "DUB",
            "CLEAR",
        ];
        for (i, b) in l.buttons.iter().enumerate() {
            let lit = match i {
                0 if state == 1 => Some(AMBER),
                0 if state == 2 => Some(RED),
                1 if state == 3 || state == 4 => Some(GREEN),
                2 if state == 4 => Some(RED),
                _ => None,
            };
            key_cap(c, *b, lit, labels[i], 9.0);
        }
    }
}

pub fn gest_look(shared: &Shared) -> u64 {
    let sc = &shared.scope;
    if !ok(sc) {
        return 0;
    }
    gest_learn_poll(shared);
    let mut h = shared.generation();
    for k in 0..GEST_SLOTS {
        h = h
            .wrapping_mul(31)
            .wrapping_add(sc[scope::GEST_STATE + k].get() as u64);
        h = h
            .wrapping_mul(31)
            .wrapping_add((sc[scope::GEST_POS + k].get() * 300.0) as u64);
        h = h.wrapping_mul(31).wrapping_add(learning(k) as u64);
    }
    h
}

fn gest_mouse(shared: &Shared, x: f32, y: f32, r: R) -> bool {
    for (k, l) in lanes(r).iter().enumerate() {
        if l.target.contains(x, y) {
            if let Ok(mut gl) = GEST_LEARN.lock() {
                *gl = if learning_inner(&gl, k) {
                    None
                } else {
                    Some((k, shared.snapshot()))
                };
            }
            shared.set_status("GESTURE: MOVE THE KNOB IT SHOULD PLAY");
            return true;
        }
        if l.bars.contains(x, y) {
            let mut g = gest_header(shared, k);
            g.bars = (g.bars + 1) % GEST_BARS.len();
            gest_set(shared, k, g);
            return true;
        }
        for (i, b) in l.buttons.iter().enumerate() {
            if b.contains(x, y) {
                let state = shared.scope[scope::GEST_STATE + k].get() as u32;
                let cmd = match i {
                    0 => descent::G_RECORD,
                    1 if state == 3 || state == 4 => descent::G_STOP,
                    1 => descent::G_PLAY,
                    2 => descent::G_DUB,
                    _ => descent::G_CLEAR,
                };
                gest_cmd(shared, k, cmd);
                return true;
            }
        }
    }
    false
}

fn learning_inner(gl: &Option<(usize, Vec<f32>)>, k: usize) -> bool {
    gl.as_ref().is_some_and(|(s, _)| *s == k)
}

// ---------------------------------------------------------------- shared

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) -> bool {
    match id {
        DESC_INFO => draw_desc(c, r, shared, pal),
        GESTURES => draw_gest(c, r, shared, pal),
        i if (LOOP_ROW..LOOP_ROW + CHANNELS as u32).contains(&i) => {
            draw_loop(c, r, shared, pal, (i - LOOP_ROW) as usize)
        }
        _ => return false,
    }
    true
}

pub fn look(id: u32, shared: &Shared) -> Option<u64> {
    Some(match id {
        DESC_INFO => desc_look(shared),
        GESTURES => gest_look(shared),
        i if (LOOP_ROW..LOOP_ROW + CHANNELS as u32).contains(&i) => {
            loop_look(shared, (i - LOOP_ROW) as usize)
        }
        _ => return None,
    })
}

/// MIDI learn: the next controller moved does `target` (a right-click).
fn learn(shared: &Shared, target: u32, what: &str) {
    let sc = &shared.scope;
    let now = sc[scope::LEARN].get() as u32;
    if now == target + 1 {
        sc[scope::LEARN].set(0.0);
        shared.set_status("LEARN CANCELLED");
    } else {
        sc[scope::LEARN].set((target + 1) as f32);
        shared.set_status(&format!("LEARN {what}: MOVE A CONTROLLER OR PRESS A PEDAL"));
    }
    shared.wake();
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> Option<bool> {
    if let MouseEvent::Down { button: 3, .. } = ev {
        match id {
            GESTURES => {
                for (k, l) in lanes(r).iter().enumerate() {
                    if l.target.y <= y && y <= l.target.bottom() {
                        learn(
                            shared,
                            crate::damb::LEARN_GEST + k as u32,
                            &format!("GESTURE {}", k + 1),
                        );
                        return Some(true);
                    }
                }
                return Some(false);
            }
            i if (LOOP_ROW..LOOP_ROW + CHANNELS as u32).contains(&i) => {
                let c = (i - LOOP_ROW) as usize;
                let clear = loop_buttons(r)[4].contains(x, y);
                let (t, w) = if clear {
                    (crate::damb::LEARN_LOOP_CLEAR, "CLEAR LOOP")
                } else {
                    (crate::damb::LEARN_LOOP, "LOOP")
                };
                learn(shared, t + c as u32, &format!("{w} {}", c + 1));
                return Some(true);
            }
            _ => {}
        }
    }
    let MouseEvent::Down { button: 1, .. } = ev else {
        return match id {
            DESC_INFO | GESTURES => Some(false),
            i if (LOOP_ROW..LOOP_ROW + CHANNELS as u32).contains(&i) => Some(false),
            _ => None,
        };
    };
    match id {
        DESC_INFO => {
            let [b0, b1] = desc_buttons(r);
            if b0.contains(x, y) {
                assign_toggle(shared);
                return Some(true);
            }
            if b1.contains(x, y) {
                factory(shared);
                return Some(true);
            }
            Some(false)
        }
        GESTURES => Some(gest_mouse(shared, x, y, r)),
        i if (LOOP_ROW..LOOP_ROW + CHANNELS as u32).contains(&i) => {
            Some(loop_mouse(shared, (i - LOOP_ROW) as usize, x, y, r))
        }
        _ => None,
    }
}

pub fn help(id: u32, x: f32, y: f32, r: R) -> Option<String> {
    Some(
        match id {
            DESC_INFO => {
                let [b0, b1] = desc_buttons(r);
                if b0.contains(x, y) {
                    "ASSIGN, turn knobs, DONE: DESCENT takes them there"
                } else if b1.contains(x, y) {
                    "Back to the mapping made from the patch"
                } else {
                    "What DESCENT moves and how far"
                }
            }
            GESTURES => {
                for l in lanes(r).iter() {
                    if l.target.contains(x, y) {
                        return Some("Click, move the knob it plays; right: learn".into());
                    }
                    if l.bars.contains(x, y) {
                        return Some("How many bars the gesture loops".into());
                    }
                    if l.buttons.iter().any(|b| b.contains(x, y)) {
                        return Some(
                            "REC from the next bar, PLAY or STOP, DUB: your hand writes, CLEAR"
                                .into(),
                        );
                    }
                }
                "A knob's movement, looped in step with the bars"
            }
            i if (LOOP_ROW..LOOP_ROW + CHANNELS as u32).contains(&i) => {
                if loop_buttons(r)[4].contains(x, y) {
                    "Clear the loop; right-click: learn a pedal for it"
                } else if loop_buttons(r).iter().any(|b| b.contains(x, y)) {
                    "REC at the next bar, PLAY, DUB on top, STOP, CLEAR"
                } else {
                    "Click: rec, play, dub (Ctrl+number); right: learn"
                }
            }
            _ => return None,
        }
        .into(),
    )
}

/// The LOOPS line on LIVE and the loop marks on MIX: "L1 PLAY  L3 REC".
pub fn loops_line(sc: &[AtomicF32], v: &[f32]) -> String {
    let mut parts = Vec::new();
    for c in 0..CHANNELS {
        let (w, _) = loop_word(sc, v, c);
        if w != "EMPTY" && !w.is_empty() {
            parts.push(format!("L{} {w}", c + 1));
        }
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("LOOPS  {}", parts.join("  "))
    }
}

/// Keys. Anywhere (not typing): Ctrl+1..6 press looper 1..6,
/// Ctrl+Shift+1..6 clear it. LOOPS page (KEYS off): 1..6 press, Shift+1..6
/// clear. DESCENT page (KEYS off): - and = DESCENT down and up, A assign
/// or done, F factory mapping, 1..4 a gesture (record, play, stop),
/// Shift+1..4 clear it.
pub fn key(ev: &KeyEvent, shared: &Shared, page: u8, keys: bool) -> bool {
    let base = if ev.base != 0 { ev.base } else { ev.sym };
    if ev.ctrl && !ev.alt && (0x31..=0x36).contains(&base) {
        press(shared, (base - 0x31) as usize, ev.shift);
        return true;
    }
    if keys || ev.ctrl || ev.alt {
        return false;
    }
    if page == crate::PAGE_LOOPS && (0x31..=0x36).contains(&base) {
        press(shared, (base - 0x31) as usize, ev.shift);
        return true;
    }
    if page != crate::PAGE_DESCENT {
        return false;
    }
    if (0x31..=0x34).contains(&base) {
        let k = (base - 0x31) as usize;
        gest_cmd(
            shared,
            k,
            if ev.shift {
                descent::G_CLEAR
            } else {
                descent::G_PRESS
            },
        );
        return true;
    }
    let Some(t) = ev.text.as_deref().and_then(|t| t.chars().next()) else {
        return false;
    };
    match t.to_ascii_lowercase() {
        '-' | '_' => {
            edit(shared, DESCENT, (shared.get(DESCENT) - 5.0).max(0.0));
            true
        }
        '=' | '+' => {
            edit(shared, DESCENT, (shared.get(DESCENT) + 5.0).min(100.0));
            true
        }
        'a' => {
            assign_toggle(shared);
            true
        }
        'f' => {
            factory(shared);
            true
        }
        _ => false,
    }
}
