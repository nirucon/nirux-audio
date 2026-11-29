//! The screen: the console model with its era and character on the left,
//! the EQ curve with the filters (as the desk really sets it: stepped,
//! with this channel's tolerances) in the middle, the harmonics and the
//! gain reduction as two bars on the right, and a status line.
//!
//! The glass, the grid and the scales are drawn once (`background`);
//! `draw` draws the rest when `look` changes: a setting, or the bars
//! moving by a visible step.
use crate::engine::{comp_kind, scope, Tolerance};
use crate::eq;
use crate::models::model;
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

pub const SCREEN: u32 = 0;
pub const RECT: R = R {
    x: 16.0,
    y: 62.0,
    w: 616.0,
    h: 144.0,
};

const F_LO: f32 = 20.0;
const F_HI: f32 = 20000.0;
const DB_RANGE: f32 = 18.0;
const HARM_LO: f32 = -80.0;
const HARM_HI: f32 = -10.0;
const GR_FULL: f32 = 20.0;

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

/// The model's text.
pub fn text_rect(rect: R) -> R {
    R::new(rect.x + 10.0, rect.y + 8.0, 236.0, rect.h - 30.0)
}

/// The EQ plot.
pub fn plot(rect: R) -> R {
    R::new(
        rect.x + 270.0,
        rect.y + 14.0,
        rect.w - 270.0 - 84.0,
        rect.h - 40.0,
    )
}

/// The harmonics bar and the reduction bar.
pub fn harm_bar(rect: R) -> R {
    let p = plot(rect);
    R::new(rect.right() - 62.0, p.y, 12.0, p.h)
}

pub fn gr_bar(rect: R) -> R {
    let p = plot(rect);
    R::new(rect.right() - 28.0, p.y, 12.0, p.h)
}

pub fn status(rect: R) -> R {
    R::new(rect.x + 10.0, rect.bottom() - 18.0, rect.w - 20.0, 14.0)
}

fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * ((f / F_LO).ln() / (F_HI / F_LO).ln()).clamp(0.0, 1.0)
}

fn dby(p: &R, db: f32) -> f32 {
    p.cy() - (db / DB_RANGE).clamp(-1.0, 1.0) * p.h * 0.5
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, text);
}

pub fn background(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    let p = plot(rect);
    for db in [-12.0f32, -6.0, 0.0, 6.0, 12.0] {
        let y = dby(&p, db);
        let a = if db == 0.0 { 0.7 } else { 0.3 };
        c.line(p.x, y, p.right(), y, pal.lcd_dim, a, 1.0);
        let t = if db == 0.0 {
            "0".to_string()
        } else {
            format!("{db:+.0}")
        };
        caption(c, p.x - 4.0, y - 5.0, Align::Right, pal, 0.55, &t);
    }
    for (f, t) in [
        (50.0f32, "50"),
        (100.0, "100"),
        (500.0, "500"),
        (1000.0, "1K"),
        (5000.0, "5K"),
        (10000.0, "10K"),
    ] {
        let x = fx(&p, f);
        c.line(x, p.y, x, p.bottom(), pal.lcd_dim, 0.3, 1.0);
        caption(c, x, p.bottom() + 2.0, Align::Center, pal, 0.55, t);
    }
    for (r, t) in [(harm_bar(rect), "HARM"), (gr_bar(rect), "GR")] {
        c.rect(r, pal.lcd_dim, 0.25);
        caption(c, r.cx(), r.bottom() + 2.0, Align::Center, pal, 0.55, t);
    }
    let h = harm_bar(rect);
    for db in [-20.0f32, -40.0, -60.0] {
        let y = h.bottom() - h.h * ((db - HARM_LO) / (HARM_HI - HARM_LO));
        c.line(h.x - 3.0, y, h.x, y, pal.lcd_dim, 0.7, 1.0);
    }
    let g = gr_bar(rect);
    for db in [5.0f32, 10.0, 15.0] {
        let y = g.y + g.h * (db / GR_FULL);
        c.line(g.right(), y, g.right() + 3.0, y, pal.lcd_dim, 0.7, 1.0);
    }
}

fn q(x: f32, step: f32) -> u64 {
    (x / step).round() as i64 as u64
}

/// Changes when the picture must be drawn again.
pub fn look(shared: &Shared) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for i in 0..COUNT {
        h ^= shared.get(i).to_bits() as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let harm = slot(shared, scope::HARM).max(HARM_LO - 1.0);
    h ^= q(harm, 1.0).rotate_left(11);
    h ^= q(slot(shared, scope::GR), 0.25).rotate_left(23);
    h ^= q(slot(shared, scope::GATE), 1.0).rotate_left(31);
    h ^= q(slot(shared, scope::FOLLOW), 0.1).rotate_left(41);
    h ^= q(slot(shared, scope::UNIT), 1.0).rotate_left(47);
    h
}

/// Split `text` into lines of at most `width` characters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if !cur.is_empty() && cur.len() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The unit shown and used: the parameter, or the engine's own pick.
fn unit_of(shared: &Shared) -> u32 {
    let u = shared.get(UNIT) as u32;
    if u > 0 {
        u
    } else {
        (slot(shared, scope::UNIT) as u32).max(1)
    }
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let v = shared.snapshot();
    let mi = (v[MODEL] as usize).min(MODELS.len() - 1);
    let m = model(mi);
    let mode = (v[MODE] as usize).min(MODES.len() - 1);
    // The model.
    let t = text_rect(rect);
    c.retro(t.x, t.y + 2.0, 2.4, pal.lcd_on, Some(pal.lcd_dim), m.name);
    c.text(
        Face::Mono,
        7.5,
        t.x,
        t.y + 26.0,
        Align::Left,
        pal.accent,
        1.0,
        m.era,
    );
    for (k, line) in wrap(m.desc, 50).iter().take(3).enumerate() {
        caption(
            c,
            t.x,
            t.y + 42.0 + 11.0 * k as f32,
            Align::Left,
            pal,
            0.9,
            line,
        );
    }
    let kind = comp_kind(m, v[COMP_TYPE] as usize, mode);
    let comp = if v[COMP_IN] >= 0.5 {
        format!("{} COMP", COMP_TYPES[kind].to_uppercase())
    } else {
        "COMP OUT".to_string()
    };
    let line = format!(
        "{}  {}  {}",
        MODES[mode].to_uppercase(),
        ORDERS[(v[ORDER] as usize).min(1)].to_uppercase(),
        comp
    );
    caption(c, t.x, t.y + 80.0, Align::Left, pal, 1.0, &line);
    // The frequencies the desk really uses (stepped: the switch positions).
    let s = eq::Settings::from_values(&v).effective(m);
    let hz = |f: f32| {
        if f >= 1000.0 {
            let k = f / 1000.0;
            if (k - k.round()).abs() < 0.05 {
                format!("{k:.0}K")
            } else {
                format!("{k:.1}K")
            }
        } else {
            format!("{f:.0}")
        }
    };
    let set = format!(
        "AT  {}  {}  {}  {}",
        hz(s.low_f),
        hz(s.lm_f),
        hz(s.hm_f),
        hz(s.high_f)
    );
    caption(c, t.x, t.y + 94.0, Align::Left, pal, 0.75, &set);
    // The EQ curve as the desk sets it.
    let p = plot(rect);
    let unit = unit_of(shared);
    let tol = Tolerance::new(unit, (v[TOLERANCE] * 0.01).clamp(0.0, 1.0));
    let coefs = eq::design(m, &s, 48000.0, &tol.eq[0]);
    let n = 96;
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|k| {
            let f = F_LO * (F_HI / F_LO).powf(k as f32 / n as f32);
            (fx(&p, f), dby(&p, eq::response_db(&coefs, 48000.0, f)))
        })
        .collect();
    let mut fill = pts.clone();
    fill.push((p.right(), p.cy()));
    fill.push((p.x, p.cy()));
    c.polygon(&fill, pal.lcd_on, 0.10);
    c.polyline(&pts, pal.lcd_on, 1.0, 1.5);
    let eq_label = if !s.eq_in {
        "EQ OUT".to_string()
    } else if s.program {
        "PROGRAM EQ".to_string()
    } else if s.stepped {
        "STEPPED".to_string()
    } else {
        "CONTINUOUS".to_string()
    };
    caption(c, p.right(), p.y - 11.0, Align::Right, pal, 0.8, &eq_label);
    // Bars.
    let hb = harm_bar(rect);
    let harm = slot(shared, scope::HARM);
    let th = ((harm - HARM_LO) / (HARM_HI - HARM_LO)).clamp(0.0, 1.0);
    if th > 0.0 {
        let hh = hb.h * th;
        c.rect(R::new(hb.x, hb.bottom() - hh, hb.w, hh), pal.accent, 0.9);
    }
    let gb = gr_bar(rect);
    let gr = slot(shared, scope::GR) + slot(shared, scope::GATE).min(GR_FULL);
    let tg = (gr / GR_FULL).clamp(0.0, 1.0);
    if tg > 0.0 {
        c.rect(R::new(gb.x, gb.y, gb.w, gb.h * tg), pal.accent, 0.9);
    }
    // Status.
    let st = status(rect);
    let tol_pct = v[TOLERANCE].round();
    let tol_txt = if tol_pct <= 0.0 {
        "TOL OFF".to_string()
    } else {
        format!("TOL {tol_pct:.0} %")
    };
    let noise = if v[NOISE] <= NOISE_OFF + 0.01 {
        "NOISE OFF".to_string()
    } else if v[NOISE_MODE] as usize == NM_FOLLOW {
        let f = slot(shared, scope::FOLLOW);
        if f > 0.05 {
            "NOISE FOLLOW".to_string()
        } else {
            "NOISE RESTS".to_string()
        }
    } else {
        "NOISE ON".to_string()
    };
    let os = if v[QUALITY] as usize == 1 { "4X" } else { "2X" };
    let auto = if v[AUTO_GAIN] >= 0.5 {
        "AUTO GAIN"
    } else {
        "MANUAL GAIN"
    };
    let line = format!("UNIT {unit}   {tol_txt}   {os} OS   {auto}   {noise}");
    caption(c, st.x, st.y, Align::Left, pal, 0.8, &line);
    let harm_txt = if harm <= HARM_LO {
        "CLEAN".to_string()
    } else {
        format!("HARM {harm:.0} DB")
    };
    caption(c, st.right(), st.y, Align::Right, pal, 0.8, &harm_txt);
}

/// Hover help for the spot under the mouse.
pub fn help(x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
    if text_rect(rect).contains(x, y) {
        return Some("The console model and its character".into());
    }
    if plot(rect).grow(4.0).contains(x, y) {
        return Some("EQ and filters as this channel sets them".into());
    }
    if harm_bar(rect).grow(4.0).contains(x, y) {
        return Some("Harmonics the preamp and iron add".into());
    }
    if gr_bar(rect).grow(4.0).contains(x, y) {
        return Some("Gain reduction: compressor and gate".into());
    }
    if status(rect).contains(x, y) {
        return Some("Unit, tolerance, quality, gain, noise".into());
    }
    None
}
