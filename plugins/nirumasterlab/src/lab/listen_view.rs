//! What listening looks like (0.15): the Variants strip on the Master
//! page (four variant slots, MAKE 3 VARIANTS, LEVEL MATCHED with its
//! line, DELTA and ORIGINAL held), the LISTEN side of the sound panel
//! (listen through all styles, stars, compare starred, blind, the log),
//! a style's presets as chips (Start and Assist) and the loop on the
//! transport's position bar.
use crate::engine::{LISTEN_DELTA, LISTEN_ORIGINAL};
use crate::lab::app::app;
use crate::lab::listen::SLOTS;
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, hit, ink, mmss, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{button, MouseEvent};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub const ID_VARIANTS: u32 = 27;

// The strip's controls.
const SLOT: u32 = 1;
const MAKE: u32 = 2;
const MATCHED: u32 = 3;
const DELTA: u32 = 4;
const ORIGINAL: u32 = 5;
// The LISTEN side of the sound panel (display `sound::ID_SOUND`).
pub const CYCLE: u32 = 120;
pub const SECS_DOWN: u32 = 121;
pub const SECS_UP: u32 = 122;
pub const BLIND: u32 = 123;
pub const REVEAL: u32 = 124;
pub const STAR: u32 = 125;
pub const COMPARE: u32 = 126;
pub const CLEAR: u32 = 127;
pub const ROW: u32 = 128;
pub const ROW_STAR: u32 = 129;
pub const LOOP_RESET: u32 = 130;
/// A style's preset chip (Start and Assist).
pub const CHIP: u32 = 1000;

pub fn look(shared: &Shared) -> u64 {
    let mut k = crate::lab::views::look_base() ^ 0x2727;
    if let Some(a) = app() {
        k ^= (a.holding() as u64) << 40;
        k ^= a.ctl.match_gain.get().to_bits() as u64;
    }
    k ^ shared.generation().rotate_left(17)
}

/// A slot button with a number and a name.
fn slot(c: &mut Canvas, r: R, pal: &Palette, n: usize, name: &str, lit: bool) {
    button(c, r, pal, false, lit);
    if lit {
        c.circle(r.x + 8.0, r.cy(), 2.5, pal.led, 1.0);
    }
    let x = r.x + if lit { 15.0 } else { 7.0 };
    c.text(
        Face::Mono,
        8.5,
        x,
        r.y + r.h * 0.5 - 5.5,
        Align::Left,
        pal.text,
        0.7,
        &format!("{n}"),
    );
    let t = fit(c, name, 8.0, r.right() - x - 16.0);
    c.text(
        Face::Sans,
        8.0,
        x + 11.0,
        r.y + r.h * 0.5 - 5.0,
        Align::Left,
        pal.text,
        if name.starts_with('+') { 0.55 } else { 0.95 },
        &t,
    );
}

/// The Variants strip (Master page).
pub fn draw_strip(c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) {
    let id = ID_VARIANTS;
    clear_hits(id);
    let Some(a) = app() else { return };
    let (names, active) = {
        let st = a.state();
        (
            st.project
                .snapshots
                .iter()
                .take(SLOTS)
                .map(|s| s.name.clone())
                .collect::<Vec<_>>(),
            st.snapshot,
        )
    };
    let (hidden, current_key, line, diff) = {
        let l = a.listen();
        (
            l.hidden(),
            l.current.and_then(|k| l.log.get(k)).map(|e| e.key.clone()),
            l.line.clone(),
            l.diff.clone(),
        )
    };
    let snaps_keys: Vec<String> = {
        let st = a.state();
        st.project
            .snapshots
            .iter()
            .take(SLOTS)
            .map(|s| {
                let mut v = s.master.clone();
                nirumasterlab_core::params::neutral_listening(&mut v);
                crate::lab::app::sound_key(&v)
            })
            .collect()
    };
    let y = rect.y + 3.0;
    let h = rect.h - 6.0;
    caption(c, rect.x + 4.0, rect.y + 4.0, pal, "VARIANTS");
    caption(c, rect.x + 4.0, rect.y + 14.0, pal, "ALT+1..4");
    let mut x = rect.x + 58.0;
    let sw = 112.0;
    for k in 0..SLOTS {
        let r = R::new(x, y, sw, h);
        let _ = active;
        let lit = snaps_keys.get(k).is_some() && snaps_keys.get(k) == current_key.as_ref();
        let name = match names.get(k) {
            Some(n) if hidden => {
                let _ = n;
                format!("Variant {}", k + 1)
            }
            Some(n) => n.clone(),
            None => "+ keep the sound".into(),
        };
        slot(c, r, pal, k + 1, &name, lit);
        hit(
            id,
            r,
            Act::Pick(SLOT, k),
            "Hear this variant (Alt+number); empty or Shift+click: keep the sound here",
        );
        x += sw + 4.0;
    }
    btn(
        c,
        id,
        R::new(x + 4.0, y, 104.0, h),
        pal,
        "MAKE 3 VARIANTS",
        false,
        Act::Cmd(MAKE),
        "Slots 1 to 3 from the mixes: the closest style, the next, and louder or more dynamic",
    );
    x += 112.0;
    let matched = a.level_matched();
    btn(
        c,
        id,
        R::new(x + 4.0, y, 96.0, h),
        pal,
        "LEVEL MATCHED",
        matched,
        Act::Cmd(MATCHED),
        "Auditions at the same loudness (monitor only, never in a render)",
    );
    x += 108.0;
    // Right: the held listening modes.
    let hold = a.holding();
    let ob = R::new(rect.right() - 82.0, y, 78.0, h);
    let db = R::new(ob.x - 70.0, y, 66.0, h);
    btn(
        c,
        id,
        db,
        pal,
        "DELTA (D)",
        hold == LISTEN_DELTA,
        Act::Cmd(DELTA),
        "Hold: only what the master changes (the mix level matched and taken away)",
    );
    btn(
        c,
        id,
        ob,
        pal,
        "ORIGINAL (O)",
        hold == LISTEN_ORIGINAL,
        Act::Cmd(ORIGINAL),
        "Hold: the mix as it came, level matched",
    );
    // The line: the level match, and what changed.
    let w = db.x - x - 10.0;
    let l1 = if line.is_empty() {
        "Choose a style, a target or a variant: it plays at once, level matched".to_string()
    } else {
        line
    };
    let t1 = fit(c, &l1, 8.5, w);
    c.text(
        Face::Sans,
        8.5,
        x,
        rect.y + 3.0,
        Align::Left,
        ink(pal),
        0.95,
        &t1,
    );
    if !diff.is_empty() && !hidden {
        let t2 = fit(c, &format!("Changed: {diff}"), 8.0, w);
        c.text(
            Face::Sans,
            8.0,
            x,
            rect.y + 15.0,
            Align::Left,
            ink(pal),
            0.65,
            &t2,
        );
    }
}

pub fn strip_mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, _shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    match ev {
        MouseEvent::Down {
            button: 1, shift, ..
        } => {
            let Some((_, act, _)) = find(ID_VARIANTS, x, y) else {
                return false;
            };
            match act {
                Act::Pick(SLOT, k) => {
                    let have = a.state().project.snapshots.len() > k;
                    if have && !shift {
                        a.recall_variant(k);
                    } else {
                        a.store_variant(k);
                    }
                }
                Act::Cmd(MAKE) => a.make_variants(),
                Act::Cmd(MATCHED) => a.toggle_level_matched(),
                Act::Cmd(DELTA) => a.hold(LISTEN_DELTA, true),
                Act::Cmd(ORIGINAL) => a.hold(LISTEN_ORIGINAL, true),
                _ => return false,
            }
            a.changed();
            true
        }
        MouseEvent::Up => {
            let h = a.holding();
            if h != 0 {
                a.hold(h, false);
            }
            true
        }
        _ => false,
    }
}

/// The LISTEN side of the sound panel.
pub fn draw_tab(c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) {
    let Some(a) = app() else { return };
    let id = crate::lab::sound::ID_SOUND;
    let x = rect.x + 6.0;
    let w = rect.w - 12.0;
    let (cycling, secs, blind, log, current, hidden) = {
        let l = a.listen();
        (
            l.cycle.is_some(),
            l.cycle_secs,
            l.blind,
            l.log.clone(),
            l.current,
            l.hidden(),
        )
    };
    let y = rect.y + 4.0;
    let cw = (w - 120.0).max(120.0);
    btn(
        c,
        id,
        R::new(x, y, cw, 22.0),
        pal,
        if cycling {
            "LISTENING THROUGH ALL STYLES (P)"
        } else {
            "LISTEN THROUGH ALL STYLES (P)"
        },
        cycling,
        Act::Cmd(CYCLE),
        "Every style in turn over the loop, level matched; again: stop",
    );
    btn(
        c,
        id,
        R::new(x + cw + 6.0, y, 22.0, 22.0),
        pal,
        "-",
        false,
        Act::Cmd(SECS_DOWN),
        "Fewer seconds per style",
    );
    c.text(
        Face::Mono,
        9.0,
        x + cw + 54.0,
        y + 5.0,
        Align::Center,
        ink(pal),
        0.95,
        &format!("{secs:.0} s"),
    );
    btn(
        c,
        id,
        R::new(x + cw + 76.0, y, 22.0, 22.0),
        pal,
        "+",
        false,
        Act::Cmd(SECS_UP),
        "More seconds per style",
    );
    let y2 = y + 28.0;
    let bw = (w - 18.0) / 4.0;
    let row: [(&str, bool, u32, &'static str); 4] = [
        (
            "STAR (F)",
            current.is_some_and(|k| log.get(k).is_some_and(|e| e.star)),
            STAR,
            "Star what plays now (F)",
        ),
        (
            "COMPARE STARRED (C)",
            false,
            COMPARE,
            "The next starred candidate (two to four), level matched",
        ),
        (
            "BLIND",
            blind,
            BLIND,
            "Hide the names: letters in a shuffled order until REVEAL",
        ),
        ("REVEAL", false, REVEAL, "Show which letter was which"),
    ];
    for (k, (label, lit, cmd, help)) in row.into_iter().enumerate() {
        btn(
            c,
            id,
            R::new(x + k as f32 * (bw + 6.0), y2, bw, 20.0),
            pal,
            label,
            lit,
            Act::Cmd(cmd),
            help,
        );
    }
    // The log.
    let ly = y2 + 28.0;
    caption(c, x, ly, pal, "LISTENING LOG (CLICK TO HEAR AGAIN)");
    btn(
        c,
        id,
        R::new(rect.right() - 54.0, ly - 3.0, 48.0, 15.0),
        pal,
        "CLEAR",
        false,
        Act::Cmd(CLEAR),
        "Forget the log and start a new comparison",
    );
    btn(
        c,
        id,
        R::new(rect.right() - 132.0, ly - 3.0, 74.0, 15.0),
        pal,
        "LOOP: LOUDEST",
        false,
        Act::Cmd(LOOP_RESET),
        "The loop back on the loudest 15 seconds of the track",
    );
    let rows = ((rect.bottom() - ly - 16.0) / 15.0).max(1.0) as usize;
    if log.is_empty() {
        c.text(
            Face::Sans,
            8.5,
            x,
            ly + 16.0,
            Align::Left,
            ink(pal),
            0.6,
            "Every style, target and variant you hear lands here.",
        );
    }
    // The newest last; show the last rows.
    let first = log.len().saturating_sub(rows);
    for (n, k) in (first..log.len()).enumerate() {
        let e = &log[k];
        let ry = ly + 14.0 + n as f32 * 15.0;
        let r = R::new(x, ry - 1.0, w, 14.0);
        if current == Some(k) {
            c.rrect(r, 3.0, ink(pal), 0.14);
        }
        let star = R::new(x, ry - 1.0, 14.0, 14.0);
        c.text(
            Face::Sans,
            9.0,
            star.cx(),
            ry,
            Align::Center,
            if e.star { pal.led } else { ink(pal) },
            if e.star { 1.0 } else { 0.35 },
            if e.star { "*" } else { "." },
        );
        hit(id, star, Act::Row(ROW_STAR, k), "Star or unstar");
        let name = match (&e.blind, hidden) {
            (Some(b), true) => format!("Candidate {b}"),
            (Some(b), false) => format!("{b}: {}", e.label),
            _ => e.label.clone(),
        };
        let lufs = a.listen().loudness(&e.key);
        let t = fit(c, &name, 8.5, w - 110.0);
        c.text(
            Face::Sans,
            8.5,
            x + 16.0,
            ry,
            Align::Left,
            ink(pal),
            0.95,
            &t,
        );
        c.text(
            Face::Mono,
            8.0,
            r.right() - 4.0,
            ry + 1.0,
            Align::Right,
            ink(pal),
            0.7,
            &format!(
                "{}  {}",
                lufs.map(|v| format!("{v:.1}"))
                    .unwrap_or_else(|| "--".into()),
                mmss(e.secs)
            ),
        );
        hit(
            id,
            R::new(x + 16.0, ry - 1.0, w - 16.0, 14.0),
            Act::Row(ROW, k),
            "Hear it again (one undo step); LUFS on the loop, time listened",
        );
    }
}

pub fn tab_mouse(act: Act) -> bool {
    let Some(a) = app() else { return false };
    match act {
        Act::Cmd(CYCLE) => a.toggle_cycle(),
        Act::Cmd(SECS_DOWN) => {
            let s = a.listen().cycle_secs;
            a.set_cycle_secs(s - if s > 10.0 { 2.0 } else { 1.0 });
        }
        Act::Cmd(SECS_UP) => {
            let s = a.listen().cycle_secs;
            a.set_cycle_secs(s + if s >= 10.0 { 2.0 } else { 1.0 });
        }
        Act::Cmd(STAR) => a.star_current(),
        Act::Cmd(COMPARE) => a.compare_starred(),
        Act::Cmd(BLIND) => a.toggle_blind(),
        Act::Cmd(REVEAL) => a.reveal(),
        Act::Cmd(CLEAR) => a.clear_log(),
        Act::Cmd(LOOP_RESET) => a.reset_loop(),
        Act::Row(ROW, k) => {
            a.listen().cycle = None;
            a.recall_entry(k)
        }
        Act::Row(ROW_STAR, k) => a.toggle_star(k),
        _ => return false,
    }
    a.changed();
    true
}

/// A style's presets as chips in `r` (one row); the one loaded is lit.
pub fn chips(c: &mut Canvas, id: u32, r: R, pal: &Palette, style: usize, current: &str) {
    let names = crate::lab::app::App::style_presets(style);
    if names.is_empty() {
        return;
    }
    let n = names.len().min(4);
    let cw = (r.w - (n as f32 - 1.0) * 4.0) / n as f32;
    for (k, name) in names.iter().take(n).enumerate() {
        let b = R::new(r.x + k as f32 * (cw + 4.0), r.y, cw, r.h);
        let lit = current.starts_with(name.as_str());
        button(c, b, pal, false, lit);
        if lit {
            c.circle(b.x + 7.0, b.cy(), 2.5, pal.led, 1.0);
        }
        let t = fit(c, &name.to_uppercase(), 7.5, cw - 16.0);
        c.text_spaced(
            Face::Sans,
            7.5,
            b.cx() + if lit { 3.0 } else { 0.0 },
            b.y + b.h * 0.5 - 5.0,
            Align::Center,
            pal.text,
            0.95,
            &t,
            0.4,
        );
        hit(
            id,
            b,
            Act::Pick(CHIP + style as u32, k),
            "Hear this preset of the style (fitted to the mixes, same target)",
        );
    }
}

/// A chip clicked: `act` is `Pick(CHIP + style, k)`.
pub fn chip_click(act: Act) -> bool {
    let Some(a) = app() else { return false };
    let Act::Pick(code, k) = act else {
        return false;
    };
    if !(CHIP..CHIP + 64).contains(&code) {
        return false;
    }
    let style = (code - CHIP) as usize;
    if let Some(name) = crate::lab::app::App::style_presets(style).get(k) {
        a.audition_preset(style, name);
    }
    a.changed();
    true
}

// ---------------------------------------------------------------- the bar

/// Where the position bar was drawn and what it shows: (rect, from, to)
/// in timeline seconds.
static BAR: Mutex<Option<(R, f64, f64)>> = Mutex::new(None);
/// A drag on the bar: where it started (seconds) and where it is.
static DRAG: Mutex<Option<(f64, f64)>> = Mutex::new(None);

fn bar_time(x: f32) -> Option<f64> {
    let (r, t0, t1) = (*BAR.lock().ok()?)?;
    let f = ((x - r.x) / r.w).clamp(0.0, 1.0) as f64;
    Some(t0 + (t1 - t0) * f)
}

/// The position bar: the whole album, or with the loop on the looped
/// track with its loop; a drag on it sets the loop.
pub fn draw_bar(c: &mut Canvas, bar: R, pal: &Palette) {
    let Some(a) = app() else { return };
    let reference = a.ctl.reference.load(Ordering::Relaxed);
    let rate = a.state().out_rate.max(1) as f64;
    c.rrect_stroke(bar, 2.0, ink(pal), 0.3, 1.0);
    if reference {
        let (pos, len) = (
            a.ctl.ref_pos.load(Ordering::Relaxed),
            a.ctl.ref_frames.load(Ordering::Relaxed),
        );
        if len > 0 {
            let f = (pos as f64 / len as f64).clamp(0.0, 1.0) as f32;
            c.rect(
                R::new(bar.x + 1.0, bar.y + 1.0, (bar.w - 2.0) * f, bar.h - 2.0),
                pal.accent,
                0.8,
            );
        }
        if let Ok(mut b) = BAR.lock() {
            *b = None;
        }
        return;
    }
    let total = a.ctl.frames.load(Ordering::Relaxed) as f64 / rate;
    let pos = a.ctl.pos.load(Ordering::Relaxed) as f64 / rate;
    let looping = a.looping();
    let span = a.loop_span();
    // With the loop on, the bar shows the selected track.
    let (t0, t1) = if looping {
        let st = a.state();
        let lay = st.layout();
        lay.tracks
            .get(st.selected)
            .map(|s| (s.start, s.end))
            .unwrap_or((0.0, total))
    } else {
        (0.0, total)
    };
    if let Ok(mut b) = BAR.lock() {
        *b = Some((bar, t0, t1.max(t0 + 0.001)));
    }
    let xf = |t: f64| {
        bar.x + 1.0 + (bar.w - 2.0) * ((t - t0) / (t1 - t0).max(0.001)).clamp(0.0, 1.0) as f32
    };
    if t1 > t0 {
        c.rect(
            R::new(bar.x + 1.0, bar.y + 1.0, xf(pos) - bar.x - 1.0, bar.h - 2.0),
            pal.accent,
            if looping { 0.45 } else { 0.8 },
        );
    }
    if let Some((la, lb)) = span {
        let (x0, x1) = (xf(la), xf(lb));
        c.rect(
            R::new(x0, bar.y - 2.0, (x1 - x0).max(1.0), 2.0),
            pal.led,
            if looping { 1.0 } else { 0.35 },
        );
        if looping {
            c.rrect_stroke(
                R::new(x0, bar.y, (x1 - x0).max(2.0), bar.h),
                1.5,
                pal.led,
                0.9,
                1.0,
            );
        }
    }
    if let Some((d0, d1)) = DRAG.lock().ok().and_then(|d| *d) {
        let (x0, x1) = (xf(d0.min(d1)), xf(d0.max(d1)));
        c.rect(R::new(x0, bar.y, (x1 - x0).max(1.0), bar.h), pal.led, 0.4);
    }
}

/// The mouse on the transport: a click on the bar jumps, a drag sets the
/// loop (at least a second). True when taken.
pub fn bar_mouse(ev: MouseEvent, x: f32, y: f32) -> bool {
    let Some(a) = app() else { return false };
    let inside = BAR
        .lock()
        .ok()
        .and_then(|b| *b)
        .is_some_and(|(r, _, _)| r.grow(4.0).contains(x, y));
    match ev {
        MouseEvent::Down { button: 1, .. } if inside => {
            let Some(t) = bar_time(x) else { return false };
            if let Ok(mut d) = DRAG.lock() {
                *d = Some((t, t));
            }
            a.seek_time(t);
            true
        }
        MouseEvent::Drag => {
            let Some(t) = bar_time(x) else { return false };
            let mut d = DRAG.lock().unwrap_or_else(|e| e.into_inner());
            match d.as_mut() {
                Some(v) => {
                    v.1 = t;
                    drop(d);
                    a.changed();
                    true
                }
                None => false,
            }
        }
        MouseEvent::Up => {
            let d = DRAG.lock().ok().and_then(|mut d| d.take());
            match d {
                Some((t0, t1)) => {
                    if (t1 - t0).abs() >= 1.0 {
                        a.set_loop_range(t0, t1);
                    }
                    a.changed();
                    true
                }
                None => false,
            }
        }
        _ => false,
    }
}
