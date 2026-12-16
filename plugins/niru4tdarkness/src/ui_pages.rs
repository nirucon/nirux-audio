//! The drawn parts of the TRACK, MASTER, SNAPSHOTS and PLAY pages: the
//! variant buttons, the envelope curve, a track's bounce, the master
//! meters, the snapshot keys, Mutate, Bounce and the key map. They sit on
//! the theme's faceplate, so they use the theme's colours.
use crate::engine::{scope, sget};
use crate::params::*;
use crate::snap;
use crate::ui::*;
use crate::ui_deck::{bounce_word, note_name};
use niruaudio::gui::canvas::{Align, Canvas, R};
use niruaudio::gui::editor::{button, lamp};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;

fn track_id(id: u32, base: u32) -> Option<usize> {
    (base..base + TRACKS as u32)
        .contains(&id)
        .then(|| (id - base) as usize)
}

fn snaps_keys(r: R) -> [R; 8] {
    let kw = (r.w - 24.0 - 3.0 * 10.0) / 4.0;
    std::array::from_fn(|i| {
        R::new(
            r.x + 12.0 + (i % 4) as f32 * (kw + 10.0),
            r.y + 14.0 + (i / 4) as f32 * 70.0,
            kw,
            60.0,
        )
    })
}

fn keymap_rows(r: R) -> [R; TRACKS] {
    std::array::from_fn(|t| R::new(r.x + 10.0, r.y + 110.0 + t as f32 * 54.0, r.w - 20.0, 46.0))
}

fn keys_strip(r: R) -> R {
    R::new(r.x + 230.0, r.y + 30.0, r.w - 250.0, 60.0)
}

pub fn controls(id: u32, r: R) -> Vec<Ctl> {
    if let Some(t) = track_id(id, VARIANT) {
        let w = (r.w - 5.0 * 6.0) / 6.0;
        return (0..6)
            .map(|k| {
                Ctl::new(
                    R::new(r.x + k as f32 * (w + 6.0), r.y + 2.0, w, r.h - 4.0),
                    Kind::Set(tp(t, T_VARIANT), k as f32),
                )
            })
            .collect();
    }
    if let Some(t) = track_id(id, BOUNCE_SLOT) {
        return vec![Ctl::new(
            R::new(r.right() - 74.0, r.y + 3.0, 70.0, r.h - 6.0),
            Kind::Act(Act::ClearBounce(t)),
        )];
    }
    match id {
        SNAPS => {
            let mut v: Vec<Ctl> = snaps_keys(r)
                .iter()
                .enumerate()
                .map(|(s, k)| Ctl::new(*k, Kind::Act(Act::Snap(s))))
                .collect();
            v.push(Ctl::new(
                R::new(r.x + 12.0, r.bottom() - 44.0, 96.0, 28.0),
                Kind::Act(Act::Store),
            ));
            v.push(Ctl::new(
                R::new(r.x + 116.0, r.bottom() - 44.0, 96.0, 28.0),
                Kind::Act(Act::Clear),
            ));
            v
        }
        MUTATE => vec![Ctl::new(
            R::new(r.x + 4.0, r.y + 6.0, 110.0, 34.0),
            Kind::Act(Act::Mutate),
        )],
        BOUNCE => vec![
            Ctl::new(
                R::new(r.x + 4.0, r.y + 8.0, 120.0, 34.0),
                Kind::Act(Act::Bounce),
            ),
            Ctl::new(
                R::new(r.x + 132.0, r.y + 8.0, 100.0, 34.0),
                Kind::Act(Act::Cancel),
            ),
        ],
        KEYMAP => keymap_rows(r)
            .iter()
            .enumerate()
            .map(|(t, row)| {
                Ctl::new(
                    R::new(row.x + 6.0, row.y + 10.0, 60.0, 26.0),
                    Kind::Toggle(tp(t, T_ARM)),
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn draw_background(id: u32, c: &mut Canvas, r: R, pal: &Palette) {
    if track_id(id, ENVELOPE).is_some() || id == MASTER_METERS || id == KEYMAP {
        c.rrect(r, 5.0, pal.inset, 1.0);
        c.rrect_stroke(r, 5.0, pal.edge, 0.6, 1.0);
    }
    if id == SNAPS {
        c.rrect(r, 6.0, pal.panel, 0.55);
        c.rrect_stroke(r, 6.0, pal.edge, 0.5, 1.0);
    }
}

/// A theme button with a label, lit or not.
fn tbutton(c: &mut Canvas, r: R, pal: &Palette, hot: bool, lit: bool, label: &str, size: f32) {
    button(c, r, pal, hot, lit);
    txt(
        c,
        r.cx(),
        r.cy() + size * 0.36,
        size,
        Align::Center,
        if lit { pal.accent } else { pal.text },
        label,
    );
}

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let hov = hover_of(id);
    let ctls = controls(id, r);
    if let Some(t) = track_id(id, VARIANT) {
        let s = (shared.get(tp(t, T_SOURCE)) as usize).min(SOURCES.len() - 1);
        let cur = shared.get(tp(t, T_VARIANT)) as usize;
        for (k, ctl) in ctls.iter().enumerate() {
            tbutton(
                c,
                ctl.rect,
                pal,
                hov == Some(k),
                k == cur,
                &VARIANT_NAMES[s][k].to_uppercase(),
                9.0,
            );
        }
        return;
    }
    if let Some(t) = track_id(id, ENVELOPE) {
        return envelope(c, r, shared, pal, t);
    }
    if let Some(t) = track_id(id, BOUNCE_SLOT) {
        let text = shared.string(STR_BOUNCE + t);
        let line = match bounce_info(&text) {
            Some(i) => format!("BOUNCE  {i}"),
            None => "NO BOUNCE ON THIS TRACK".into(),
        };
        mono(
            c,
            r.x + 4.0,
            r.cy() + 3.5,
            8.5,
            Align::Left,
            pal.label,
            &line,
        );
        tbutton(c, ctls[0].rect, pal, hov == Some(0), false, "CLEAR", 8.5);
        return;
    }
    match id {
        MASTER_METERS => master_meters(c, r, shared, pal),
        SNAPS => snaps(c, r, shared, pal, &ctls, hov),
        MUTATE => {
            tbutton(c, ctls[0].rect, pal, hov == Some(0), false, "MUTATE", 11.0);
            let a = shared.get(MUTATE_AMOUNT);
            mono(
                c,
                r.x + 124.0,
                r.y + 20.0,
                8.5,
                Align::Left,
                pal.text,
                &format!("MOVES THE SOUND {a:.0} %"),
            );
            for (k, line) in [
                "MACROS, FILTER, ENVELOPES,",
                "EFFECTS AND SPACE; NEVER THE",
                "SOURCES, LEVELS OR TUNING. KEY X",
            ]
            .iter()
            .enumerate()
            {
                mono(
                    c,
                    r.x + 4.0,
                    r.y + 54.0 + k as f32 * 11.0,
                    7.5,
                    Align::Left,
                    pal.label,
                    line,
                );
            }
        }
        BOUNCE => {
            let st = sget(shared, scope::BOUNCE_STATE);
            let prog = sget(shared, scope::BOUNCE_PROGRESS);
            let busy = (1.0..5.0).contains(&st.round());
            tbutton(c, ctls[0].rect, pal, hov == Some(0), busy, "BOUNCE", 11.0);
            tbutton(c, ctls[1].rect, pal, hov == Some(1), false, "CANCEL", 10.0);
            let (word, col) = bounce_word(st, prog);
            let col = if col == INK_DIM { pal.text } else { col };
            mono(c, r.x + 250.0, r.y + 22.0, 10.0, Align::Left, col, &word);
            let bar = R::new(r.x + 250.0, r.y + 32.0, r.w - 260.0, 6.0);
            c.rrect(bar, 3.0, pal.inset, 1.0);
            if st.round() == crate::bounce::ST_REC {
                c.rrect(
                    R::new(bar.x, bar.y, bar.w * prog.clamp(0.0, 1.0), bar.h),
                    3.0,
                    RED,
                    0.9,
                );
            }
            let v = shared.snapshot();
            let from: Vec<String> = (0..TRACKS)
                .filter(|t| v[BOUNCE_FROM + t] >= 0.5)
                .map(|t| (t + 1).to_string())
                .collect();
            let into = v[BOUNCE_TO] as usize + 1;
            let line = format!(
                "TRACKS {} INTO TRACK {}, {} FROM THE NEXT BAR LINE. THE OTHERS ARE FREED.",
                if from.is_empty() {
                    "-".into()
                } else {
                    from.join("+")
                },
                into,
                BOUNCE_BARS[(v[BOUNCE_LEN] as usize).min(5)].to_uppercase()
            );
            mono(c, r.x + 4.0, r.y + 60.0, 8.0, Align::Left, pal.label, &line);
            mono(
                c,
                r.x + 4.0,
                r.y + 74.0,
                7.5,
                Align::Left,
                pal.label,
                "UP TO 32 SECONDS, KEPT WITH THE PROJECT. THE TRACK PLAYS IT AS ITS TAPE LOOP.",
            );
        }
        KEYMAP => keymap(c, r, shared, pal, &ctls, hov),
        _ => {}
    }
}

pub fn look(id: u32, shared: &Shared, base: u64) -> u64 {
    let q = |slot: usize, k: f32| (sget(shared, slot) * k).floor() as i64 as u64;
    let mut h = base;
    let mut mixin = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(0x1000_0000_01b3);
    };
    if track_id(id, BOUNCE_SLOT).is_some() {
        mixin(shared.strings_gen.load(Ordering::Acquire));
    }
    match id {
        SNAPS => {
            mixin(q(scope::SNAP_NOW, 1.0));
            mixin(q(scope::MORPH, 40.0));
            mixin(STORE_ARMED.load(Ordering::Relaxed) as u64);
        }
        BOUNCE => {
            mixin(q(scope::BOUNCE_STATE, 1.0));
            mixin(q(scope::BOUNCE_PROGRESS, 50.0));
        }
        KEYMAP => {
            for i in 0..8 {
                mixin(q(scope::KEYS + i, 1.0));
            }
        }
        _ => {}
    }
    h
}

/// "8 BARS  12.0 S" from a bounce's header line.
fn bounce_info(text: &str) -> Option<String> {
    let head = text.lines().next()?;
    let mut it = head.split_whitespace();
    if it.next()? != "4TB1" {
        return Some("(UNKNOWN)".into());
    }
    let _rate: f64 = it.next()?.parse().ok()?;
    let beats: f64 = it.next()?.parse().ok()?;
    Some(format!("{beats:.0} BEATS, IN STEP WITH THE SONG"))
}

fn envelope(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, t: usize) {
    let a = shared.get(tp(t, T_ATTACK)) * 0.001;
    let d = shared.get(tp(t, T_DECAY)) * 0.001;
    let s = shared.get(tp(t, T_SUSTAIN)) * 0.01;
    let rl = shared.get(tp(t, T_RELEASE)) * 0.001;
    // Each stage gets a share of the width on a log time scale.
    let wf = |x: f32| (1.0 + x * 4.0).ln();
    let hold = wf(1.0);
    let total = wf(a) + wf(d) + hold + wf(rl);
    let inner = r.shrink(8.0);
    let sx = inner.w / total.max(1e-3);
    let y0 = inner.bottom();
    let y = |lv: f32| inner.bottom() - lv * (inner.h - 10.0);
    let x1 = inner.x + wf(a) * sx;
    let x2 = x1 + wf(d) * sx;
    let x3 = x2 + hold * sx;
    let x4 = x3 + wf(rl) * sx;
    let mut pts = vec![(inner.x, y0)];
    for k in 1..=12 {
        let f = k as f32 / 12.0;
        pts.push((inner.x + (x1 - inner.x) * f, y(1.0 - (1.0 - f).powi(2))));
    }
    for k in 1..=12 {
        let f = k as f32 / 12.0;
        pts.push((x1 + (x2 - x1) * f, y(s + (1.0 - s) * (1.0 - f).powi(3))));
    }
    pts.push((x3, y(s)));
    for k in 1..=12 {
        let f = k as f32 / 12.0;
        pts.push((x3 + (x4 - x3) * f, y(s * (1.0 - f).powi(3))));
    }
    let mut fill = pts.clone();
    fill.push((x4, y0));
    c.polygon(&fill, pal.accent, 0.14);
    c.polyline(&pts, pal.accent, 1.0, 1.6);
    let fmt = |x: f32| {
        if x >= 1.0 {
            format!("{x:.1}S")
        } else {
            format!("{:.0}MS", x * 1000.0)
        }
    };
    mono(
        c,
        inner.x,
        r.y + 12.0,
        7.0,
        Align::Left,
        pal.label,
        &format!("A {}  D {}  R {}", fmt(a), fmt(d), fmt(rl)),
    );
}

fn hmeter(c: &mut Canvas, r: R, db: f32, pal: &Palette) {
    c.rrect(r, 2.0, Rgb::BLACK, 0.8);
    let n = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
    let col = if db > -1.0 {
        RED
    } else if db > -9.0 {
        AMBER
    } else {
        pal.accent
    };
    c.rrect(R::new(r.x, r.y, r.w * n, r.h), 2.0, col, 0.9);
}

fn master_meters(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let m = meters(shared);
    let x = r.x + 90.0;
    let w = r.w - 110.0;
    for (k, (label, db)) in [("LEFT", m[2 * TRACKS]), ("RIGHT", m[2 * TRACKS + 1])]
        .iter()
        .enumerate()
    {
        let y = r.y + 14.0 + k as f32 * 18.0;
        mono(c, r.x + 12.0, y + 8.0, 8.0, Align::Left, pal.label, label);
        hmeter(c, R::new(x, y, w, 10.0), *db, pal);
    }
    let glue = sget(shared, scope::GLUE_GR);
    let lim = sget(shared, scope::LIMIT_GR);
    for (k, (label, gr)) in [("GLUE", glue), ("LIMIT", lim)].iter().enumerate() {
        let y = r.y + 54.0 + k as f32 * 18.0;
        mono(c, r.x + 12.0, y + 8.0, 8.0, Align::Left, pal.label, label);
        let b = R::new(x, y, w * 0.5, 10.0);
        c.rrect(b, 2.0, Rgb::BLACK, 0.8);
        let n = (gr / 12.0).clamp(0.0, 1.0);
        c.rrect(
            R::new(b.right() - b.w * n, b.y, b.w * n, b.h),
            2.0,
            AMBER,
            0.9,
        );
        mono(
            c,
            b.right() + 10.0,
            y + 8.0,
            8.0,
            Align::Left,
            pal.text,
            &format!("-{gr:.1} dB"),
        );
    }
    let fz = sget(shared, scope::FREEZE);
    if fz > 0.01 {
        mono(
            c,
            r.right() - 14.0,
            r.y + 80.0,
            8.0,
            Align::Right,
            pal.accent,
            "REVERB FROZEN",
        );
    }
}

fn snaps(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, ctls: &[Ctl], hov: Option<usize>) {
    let now = sget(shared, scope::SNAP_NOW) as usize;
    let morph = sget(shared, scope::MORPH);
    let arm = STORE_ARMED.load(Ordering::Relaxed);
    for (s, ctl) in ctls.iter().take(8).enumerate() {
        let k = ctl.rect;
        tbutton(
            c,
            k,
            pal,
            hov == Some(s),
            s == now,
            &format!("{}", s + 1),
            20.0,
        );
        let stored = snap::stored(shared, s);
        lamp(c, k.right() - 10.0, k.y + 10.0, 3.0, pal, stored);
        mono(
            c,
            k.x + 8.0,
            k.bottom() - 7.0,
            7.0,
            Align::Left,
            pal.label,
            if stored { "STORED" } else { "EMPTY" },
        );
    }
    tbutton(c, ctls[8].rect, pal, hov == Some(8), arm, "STORE", 10.0);
    tbutton(c, ctls[9].rect, pal, hov == Some(9), false, "CLEAR", 10.0);
    let bar = R::new(r.x + 226.0, r.bottom() - 34.0, r.w - 240.0, 8.0);
    c.rrect(bar, 4.0, pal.inset, 1.0);
    c.rrect(
        R::new(bar.x, bar.y, bar.w * morph.clamp(0.0, 1.0), bar.h),
        4.0,
        if morph < 0.999 { AMBER } else { pal.accent },
        0.9,
    );
    mono(
        c,
        bar.x,
        bar.y - 6.0,
        7.5,
        Align::Left,
        pal.label,
        &if morph < 0.999 {
            format!("MORPHING TO {}  {:.0} %", now + 1, morph * 100.0)
        } else {
            format!(
                "SNAPSHOT {}   SHIFT+CLICK OR F1-F8 WITH SHIFT STORES",
                now + 1
            )
        },
    );
}

fn keymap(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, ctls: &[Ctl], hov: Option<usize>) {
    let v = shared.snapshot();
    let ks = keys_strip(r);
    let kw = ks.w / 128.0;
    let held = |k: usize| sget(shared, scope::KEYS + k / 16) as u32 & (1 << (k % 16)) != 0;
    mono(
        c,
        r.x + 12.0,
        r.y + 18.0,
        8.5,
        Align::Left,
        pal.text,
        "KEYS",
    );
    let mode = if v[MIDI_MODE] as usize == 1 {
        "ONE MIDI CHANNEL PER TRACK"
    } else {
        "THE ARMED TRACKS PLAY"
    };
    mono(c, r.x + 12.0, r.y + 34.0, 7.5, Align::Left, pal.label, mode);
    for k in 0..128usize {
        let black = matches!(k % 12, 1 | 3 | 6 | 8 | 10);
        let kr = R::new(ks.x + k as f32 * kw, ks.y, kw.max(1.0) - 0.4, ks.h);
        let col = if held(k) {
            pal.accent
        } else if black {
            Rgb(30, 30, 32)
        } else {
            Rgb(214, 208, 196)
        };
        c.rect(
            if black {
                R::new(kr.x, kr.y, kr.w, kr.h * 0.62)
            } else {
                kr
            },
            col,
            1.0,
        );
        if k % 12 == 0 {
            mono(
                c,
                kr.x,
                ks.bottom() + 11.0,
                6.5,
                Align::Left,
                pal.label,
                &note_name(k as u8),
            );
        }
    }
    let rows = keymap_rows(r);
    let cols = [pal.accent, AMBER, GREEN, Rgb(170, 120, 200)];
    for t in 0..TRACKS {
        let row = rows[t];
        let armed = v[tp(t, T_ARM)] >= 0.5;
        tbutton(c, ctls[t].rect, pal, hov == Some(t), armed, "ARM", 9.0);
        let (src, var) = source_names(&v, t);
        mono(
            c,
            row.x + 76.0,
            row.y + 18.0,
            8.5,
            Align::Left,
            pal.text,
            &format!("TRACK {}", t + 1),
        );
        mono(
            c,
            row.x + 76.0,
            row.y + 32.0,
            7.0,
            Align::Left,
            pal.label,
            &format!("{} {}", src, var).to_uppercase(),
        );
        let lo = v[tp(t, T_KEY_LO)] as usize;
        let hi = v[tp(t, T_KEY_HI)] as usize;
        let bar = R::new(
            ks.x + lo as f32 * kw,
            row.y + 14.0,
            ((hi.max(lo) - lo + 1) as f32 * kw).max(2.0),
            16.0,
        );
        let live = if v[MIDI_MODE] as usize == 1 {
            true
        } else {
            armed
        };
        c.rrect(bar, 3.0, cols[t], if live { 0.75 } else { 0.25 });
        let ch = MIDI_CHANNELS[(v[tp(t, T_CHANNEL)] as usize).min(16)];
        mono(
            c,
            ks.x,
            row.y + 42.0,
            7.0,
            Align::Left,
            pal.label,
            &format!(
                "{} TO {}   MIDI CHANNEL {}",
                note_name(lo as u8),
                note_name(hi as u8),
                ch.to_uppercase()
            ),
        );
    }
}
