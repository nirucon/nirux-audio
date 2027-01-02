//! The editor's own drawing and handling: the LCD patch display, the pixel
//! scene, the MAIN page's part cells, the PARTS page head, the voice
//! picker and the ERA page. Each display lists its spots once (`spots`):
//! the mouse and the help read that one list.
use crate::bank::{self, CATEGORIES};
use crate::engine::{scope, sget, sset};
use crate::era::SPECS;
use crate::layout::{self, page_part, part_page};
use crate::params::*;
use crate::voices::{COUNT, USER_SAMPLE, VOICES, VOICE_NAMES};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};

pub const LCD: u32 = 1;
pub const SCENE_VIEW: u32 = 2;
pub const PART_HEAD: u32 = 3;
pub const PICKER: u32 = 4;
pub const ERA_VIEW: u32 = 5;
pub const ERA_PARTS: u32 = 6;
pub const MAIN_BAR: u32 = 7;
pub const CELL: u32 = 10; // 10..25

/// A spot a display reacts to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// A part: select it and show its page.
    Part(usize),
    Mute(usize),
    Voice,
    Layer,
    PrevVoice,
    NextVoice,
    /// The picker's entries: a voice, the part's own sample, no layer.
    Pick(usize),
    PickUser,
    PickOff,
    Close,
    /// ERA page: a part's own era (cycles).
    PartEra(usize),
    Scene,
}

fn edit(shared: &Shared, i: usize, v: f32) {
    shared.edit(i, v, Gesture::Single);
}

fn selected(shared: &Shared) -> usize {
    (shared.get(SELECTED) as usize).min(PARTS - 1)
}

fn page(shared: &Shared) -> usize {
    sget(shared, scope::PAGE) as usize
}

fn select(shared: &Shared, p: usize, show: bool) {
    edit(shared, SELECTED, p as f32);
    if show || page_part(page(shared)).is_some() {
        sset(shared, scope::PAGE, part_page(p) as f32);
    }
}

fn voice_of(shared: &Shared, p: usize) -> usize {
    (shared.get(pp(p, P_VOICE)).round() as usize).min(USER_SAMPLE)
}

fn layer_of(shared: &Shared, p: usize) -> Option<usize> {
    let l = shared.get(pp(p, P_LAYER)).round() as usize;
    (l > 0).then(|| (l - 1).min(USER_SAMPLE))
}

fn voice_name(shared: &Shared, p: usize, v: usize) -> String {
    if v >= USER_SAMPLE {
        let s = shared.string(p);
        if s.trim().is_empty() {
            return "USER SAMPLE".into();
        }
        let (path, _) = crate::user::split_preset(&s);
        let name = std::path::Path::new(path)
            .file_stem()
            .map(|n| n.to_string_lossy().to_uppercase())
            .unwrap_or_default();
        return name;
    }
    VOICE_NAMES[v].to_string()
}

fn category_of(v: usize) -> &'static str {
    VOICES
        .get(v)
        .map(|d| CATEGORIES[d.cat as usize])
        .unwrap_or("OWN")
}

fn channel_text(shared: &Shared, p: usize) -> String {
    match shared.get(MIDI_MODE) as usize {
        MIDI_KEYBOARD => {
            if shared.get(pp(p, P_KBD)) >= 0.5 {
                "KBD".into()
            } else {
                "---".into()
            }
        }
        MIDI_SELECTED => {
            if p == selected(shared) {
                "SEL".into()
            } else {
                "---".into()
            }
        }
        _ => {
            let c = shared.get(pp(p, P_CHANNEL)).round() as usize;
            if c == 0 {
                "OFF".into()
            } else {
                format!("CH{c:02}")
            }
        }
    }
}

fn era_short(e: usize) -> &'static str {
    ["HK85", "R91", "GM95", "CLEAN"][e.min(3)]
}

// ---------------------------------------------------------------- spots

fn picker_cell(r: R, cat: usize, i: usize) -> R {
    let band = cat / 6;
    let col = cat % 6;
    let w = (r.w - 20.0) / 6.0;
    let top = r.y + 40.0 + band as f32 * 274.0;
    R::new(
        r.x + 10.0 + col as f32 * w,
        top + 20.0 + i as f32 * 14.6,
        w - 6.0,
        14.0,
    )
}

fn spots(id: u32, r: R, shared: &Shared) -> Vec<(R, Hit)> {
    let mut v = Vec::new();
    match id {
        PART_HEAD => {
            for p in 0..PARTS {
                v.push((
                    R::new(r.x + p as f32 * 43.75, r.y, 41.0, 24.0),
                    Hit::Part(p),
                ));
            }
            let y = r.y + 32.0;
            v.push((R::new(r.x, y, 24.0, 28.0), Hit::PrevVoice));
            v.push((R::new(r.x + 26.0, y, 330.0, 28.0), Hit::Voice));
            v.push((R::new(r.x + 358.0, y, 24.0, 28.0), Hit::NextVoice));
            v.push((R::new(r.x + 392.0, y, r.w - 392.0, 28.0), Hit::Layer));
        }
        PICKER => {
            for (c, _) in CATEGORIES.iter().enumerate() {
                for (i, vi) in bank::in_category(c as u8).enumerate() {
                    v.push((picker_cell(r, c, i), Hit::Pick(vi)));
                }
            }
            v.push((R::new(r.right() - 90.0, r.y + 8.0, 80.0, 24.0), Hit::Close));
            v.push((
                R::new(r.right() - 250.0, r.y + 8.0, 150.0, 24.0),
                Hit::PickUser,
            ));
            if sget(shared, scope::PICKER) >= 1.5 {
                v.push((
                    R::new(r.right() - 340.0, r.y + 8.0, 80.0, 24.0),
                    Hit::PickOff,
                ));
            }
        }
        ERA_PARTS => {
            for p in 0..PARTS {
                let (col, row) = (p % 8, p / 8);
                let w = r.w / 8.0;
                v.push((
                    R::new(
                        r.x + col as f32 * w + 3.0,
                        r.y + 30.0 + row as f32 * 56.0,
                        w - 6.0,
                        50.0,
                    ),
                    Hit::PartEra(p),
                ));
            }
        }
        SCENE_VIEW => v.push((r, Hit::Scene)),
        id if (CELL..CELL + PARTS as u32).contains(&id) => {
            let p = (id - CELL) as usize;
            v.push((
                R::new(r.right() - 26.0, r.y + 4.0, 22.0, 16.0),
                Hit::Mute(p),
            ));
            v.push((r, Hit::Part(p)));
        }
        _ => {}
    }
    v
}

fn hit_at(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<Hit> {
    spots(id, r, shared)
        .into_iter()
        .find(|(s, _)| s.contains(x, y))
        .map(|(_, h)| h)
}

// ---------------------------------------------------------------- drawing

fn lcd_frame(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r, 6.0, pal.edge, 1.0);
    c.rrect(r.shrink(2.0), 5.0, pal.lcd_bg, 1.0);
}

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    match id {
        LCD => draw_lcd(c, r, shared, pal),
        SCENE_VIEW => draw_scene(c, r, shared, pal),
        PART_HEAD => draw_head(c, r, shared, pal),
        PICKER => draw_picker(c, r, shared, pal),
        ERA_VIEW => draw_era(c, r, shared, pal),
        ERA_PARTS => draw_era_parts(c, r, shared, pal),
        MAIN_BAR => draw_main_bar(c, r, shared, pal),
        id if (CELL..CELL + PARTS as u32).contains(&id) => {
            draw_cell(c, r, (id - CELL) as usize, shared, pal)
        }
        _ => {}
    }
}

fn draw_lcd(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    lcd_frame(c, r, pal);
    let p = selected(shared);
    let v = voice_of(shared, p);
    let name = voice_name(shared, p, v);
    let mut line = format!("PART {:02}  {}", p + 1, name);
    line.truncate(27);
    c.retro(
        r.x + 14.0,
        r.y + 12.0,
        2.4,
        pal.lcd_on,
        Some(pal.lcd_dim.mix(pal.lcd_bg, 0.6)),
        &line,
    );
    let era = crate::era::part_era(&shared.snapshot(), p);
    let st = sget(shared, scope::part(p, scope::P_ROM));
    let state = match st as usize {
        1 => "LOADING",
        3 => "MISSING",
        _ => "",
    };
    let layer = layer_of(shared, p)
        .map(|l| format!("+ {}", voice_name(shared, p, l)))
        .unwrap_or_default();
    let info = format!(
        "{:<8} {:<5} {:<5} {} {}",
        category_of(v),
        era_short(era),
        channel_text(shared, p),
        layer,
        state
    );
    c.retro(
        r.x + 14.0,
        r.y + 40.0,
        1.5,
        pal.lcd_on.mix(pal.lcd_bg, 0.25),
        None,
        &info,
    );
    // The sixteen parts: a bar each, lit by its level.
    let bw = (r.w - 28.0) / PARTS as f32;
    for q in 0..PARTS {
        let x = r.x + 14.0 + q as f32 * bw;
        let pk = sget(shared, scope::part(q, scope::P_PEAK)).clamp(0.0, 1.0);
        let h = 18.0 * pk.sqrt();
        let base = r.y + 86.0;
        let col = if q == p {
            pal.lcd_on
        } else {
            pal.lcd_on.mix(pal.lcd_bg, 0.45)
        };
        c.rect(
            R::new(x + 2.0, base - 18.0, bw - 5.0, 18.0),
            pal.lcd_dim.mix(pal.lcd_bg, 0.75),
            1.0,
        );
        if h > 0.5 {
            c.rect(R::new(x + 2.0, base - h, bw - 5.0, h), col, 1.0);
        }
        c.text(
            Face::Mono,
            8.0,
            x + bw * 0.5,
            base - 30.0,
            Align::Center,
            col,
            1.0,
            &format!("{}", q + 1),
        );
    }
}

fn draw_main_bar(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let mode = shared.get(MIDI_MODE) as usize;
    let text = match mode {
        MIDI_KEYBOARD => "KEYBOARD: every part marked KBD plays from any channel, within its keys",
        MIDI_SELECTED => "SELECTED: only the selected part plays, from any channel",
        _ => "CHANNELS: MIDI channel 1 to 16 plays the part set to it",
    };
    c.text(
        Face::Sans,
        11.0,
        r.x + 4.0,
        r.y + 5.0,
        Align::Left,
        pal.label,
        1.0,
        text,
    );
}

fn draw_cell(c: &mut Canvas, r: R, p: usize, shared: &Shared, pal: &Palette) {
    let sel = p == selected(shared);
    c.rrect(r, 5.0, if sel { pal.accent } else { pal.edge }, 1.0);
    c.rrect(r.shrink(1.5), 4.0, pal.lcd_bg, 1.0);
    let on = pal.lcd_on;
    let dim = pal.lcd_on.mix(pal.lcd_bg, 0.45);
    c.retro(
        r.x + 7.0,
        r.y + 7.0,
        1.5,
        on,
        None,
        &format!("{:02}", p + 1),
    );
    c.text(
        Face::Mono,
        9.0,
        r.x + 34.0,
        r.y + 6.0,
        Align::Left,
        dim,
        1.0,
        &channel_text(shared, p),
    );
    let muted = shared.get(pp(p, P_MUTE)) >= 0.5;
    let mr = R::new(r.right() - 26.0, r.y + 4.0, 22.0, 16.0);
    c.rrect(
        mr,
        3.0,
        if muted {
            pal.warn
        } else {
            pal.lcd_dim.mix(pal.lcd_bg, 0.6)
        },
        1.0,
    );
    c.text(
        Face::Mono,
        9.0,
        mr.cx(),
        mr.y + 3.0,
        Align::Center,
        if muted { pal.lcd_bg } else { dim },
        1.0,
        "M",
    );
    let v = voice_of(shared, p);
    let name = voice_name(shared, p, v);
    // Two lines of at most 12 characters, split at a space.
    let (a, b) = split_name(&name, 12);
    c.text(
        Face::Mono,
        10.5,
        r.x + 7.0,
        r.y + 30.0,
        Align::Left,
        on,
        1.0,
        &a,
    );
    c.text(
        Face::Mono,
        10.5,
        r.x + 7.0,
        r.y + 44.0,
        Align::Left,
        on,
        1.0,
        &b,
    );
    let lay = layer_of(shared, p).map(|l| voice_name(shared, p, l));
    let sub = match lay {
        Some(l) => format!("+{}", l),
        None => category_of(v).to_string(),
    };
    let mut sub = sub;
    sub.truncate(16);
    c.text(
        Face::Mono,
        8.0,
        r.x + 7.0,
        r.y + 62.0,
        Align::Left,
        dim,
        1.0,
        &sub,
    );
    let st = sget(shared, scope::part(p, scope::P_ROM)) as usize;
    if st == 1 || st == 3 {
        c.text(
            Face::Mono,
            8.0,
            r.right() - 6.0,
            r.y + 62.0,
            Align::Right,
            pal.warn,
            1.0,
            if st == 1 { "LOAD" } else { "MISS" },
        );
    }
    let pk = sget(shared, scope::part(p, scope::P_PEAK))
        .clamp(0.0, 1.0)
        .sqrt();
    let bar = R::new(r.x + 7.0, r.bottom() - 20.0, r.w - 14.0, 8.0);
    c.rect(bar, pal.lcd_dim.mix(pal.lcd_bg, 0.7), 1.0);
    if pk > 0.005 {
        c.rect(
            R::new(bar.x, bar.y, bar.w * pk, bar.h),
            if pk > 0.95 { pal.warn } else { on },
            1.0,
        );
    }
    if shared.get(pp(p, P_MAIN)) < 0.5 {
        c.text(
            Face::Mono,
            7.5,
            r.x + 7.0,
            r.bottom() - 11.0,
            Align::Left,
            dim,
            1.0,
            "OWN OUT",
        );
    }
}

fn split_name(s: &str, max: usize) -> (String, String) {
    if s.chars().count() <= max {
        return (s.to_string(), String::new());
    }
    let cut = s
        .char_indices()
        .filter(|(i, ch)| *ch == ' ' && *i <= max)
        .map(|(i, _)| i)
        .next_back()
        .unwrap_or(max.min(s.len()));
    let (a, b) = s.split_at(cut);
    let mut b = b.trim().to_string();
    b.truncate(max);
    (a.trim().to_string(), b)
}

fn draw_head(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let sel = selected(shared);
    for (s, h) in spots(PART_HEAD, r, shared) {
        match h {
            Hit::Part(p) => {
                let lit = sget(shared, scope::part(p, scope::P_PEAK)) > 0.002;
                let bg = if p == sel { pal.accent } else { pal.inset };
                c.rrect(s, 4.0, bg, 1.0);
                let fg = if p == sel { pal.lcd_bg } else { pal.text };
                c.text(
                    Face::Mono,
                    10.0,
                    s.cx(),
                    s.y + 6.0,
                    Align::Center,
                    fg,
                    1.0,
                    &format!("{:02}", p + 1),
                );
                if lit {
                    c.circle(s.right() - 6.0, s.y + 6.0, 2.5, pal.led, 1.0);
                }
            }
            Hit::PrevVoice | Hit::NextVoice => {
                c.rrect(s, 4.0, pal.inset, 1.0);
                let t = if h == Hit::PrevVoice { "<" } else { ">" };
                c.text(
                    Face::Mono,
                    13.0,
                    s.cx(),
                    s.y + 7.0,
                    Align::Center,
                    pal.text,
                    1.0,
                    t,
                );
            }
            Hit::Voice => {
                lcd_frame(c, s, pal);
                let v = voice_of(shared, sel);
                let name = voice_name(shared, sel, v);
                c.retro(s.x + 8.0, s.y + 8.0, 1.6, pal.lcd_on, None, &name);
                c.text(
                    Face::Mono,
                    8.0,
                    s.right() - 8.0,
                    s.y + 10.0,
                    Align::Right,
                    pal.lcd_on.mix(pal.lcd_bg, 0.4),
                    1.0,
                    category_of(v),
                );
            }
            Hit::Layer => {
                lcd_frame(c, s, pal);
                let t = match layer_of(shared, sel) {
                    Some(l) => format!("LAYER {}", voice_name(shared, sel, l)),
                    None => "LAYER OFF".into(),
                };
                c.retro(
                    s.x + 8.0,
                    s.y + 9.0,
                    1.3,
                    pal.lcd_on.mix(pal.lcd_bg, 0.15),
                    None,
                    &t,
                );
            }
            _ => {}
        }
    }
}

fn draw_picker(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    c.rrect(r, 8.0, pal.chassis_lo, 0.98);
    c.rrect_stroke(r, 8.0, pal.edge, 1.0, 1.0);
    let layer = sget(shared, scope::PICKER) >= 1.5;
    let p = selected(shared);
    let title = format!(
        "PART {:02}  {}",
        p + 1,
        if layer { "LAYER" } else { "VOICE" }
    );
    c.retro(r.x + 14.0, r.y + 12.0, 2.0, pal.accent, None, &title);
    let cur = if layer {
        layer_of(shared, p)
    } else {
        Some(voice_of(shared, p))
    };
    for (c_i, cat) in CATEGORIES.iter().enumerate() {
        let first = picker_cell(r, c_i, 0);
        c.text_spaced(
            Face::Sans,
            10.0,
            first.x,
            first.y - 18.0,
            Align::Left,
            pal.label,
            1.0,
            cat,
            1.5,
        );
    }
    for (s, h) in spots(PICKER, r, shared) {
        match h {
            Hit::Pick(v) => {
                let on = cur == Some(v);
                if on {
                    c.rrect(s, 3.0, pal.accent, 1.0);
                }
                let heavy = VOICES[v].cat == bank::HEAVY;
                let fg = if on {
                    pal.lcd_bg
                } else if heavy {
                    pal.warn.mix(pal.text, 0.35)
                } else {
                    pal.text
                };
                c.text(
                    Face::Mono,
                    9.5,
                    s.x + 4.0,
                    s.y + 2.0,
                    Align::Left,
                    fg,
                    1.0,
                    VOICE_NAMES[v],
                );
            }
            Hit::Close | Hit::PickUser | Hit::PickOff => {
                let t = match h {
                    Hit::Close => "CLOSE",
                    Hit::PickUser => "OWN SAMPLE",
                    _ => "NO LAYER",
                };
                let on = (h == Hit::PickUser && cur == Some(USER_SAMPLE))
                    || (h == Hit::PickOff && cur.is_none());
                c.rrect(s, 4.0, if on { pal.accent } else { pal.inset }, 1.0);
                c.text(
                    Face::Sans,
                    11.0,
                    s.cx(),
                    s.y + 5.0,
                    Align::Center,
                    if on { pal.lcd_bg } else { pal.text },
                    1.0,
                    t,
                );
            }
            _ => {}
        }
    }
}

fn draw_era(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    lcd_frame(c, r, pal);
    let e = (shared.get(ERA) as usize).min(ERA_CLEAN);
    let s = SPECS[e];
    let on = pal.lcd_on;
    let dim = pal.lcd_on.mix(pal.lcd_bg, 0.4);
    c.retro(
        r.x + 14.0,
        r.y + 12.0,
        2.2,
        on,
        None,
        &ERAS[e].to_uppercase(),
    );
    let rate = if s.rate > 0.0 {
        format!("{:.1} KHZ", s.rate / 1000.0)
    } else {
        "HOST RATE".into()
    };
    let bits = if s.bits == 0 {
        "FLOAT".to_string()
    } else {
        format!(
            "{} BIT{}",
            s.bits,
            if s.companded { " COMPANDED" } else { "" }
        )
    };
    let interp = match s.interp {
        0 => "DROP SAMPLE",
        1 => "LINEAR",
        _ => "4 POINT",
    };
    let dac = if s.dac_hz > 0.0 {
        format!("{:.1} KHZ {} POLE", s.dac_hz / 1000.0, s.dac_poles)
    } else {
        "NONE".into()
    };
    let rows = [
        ("RATE", rate),
        ("WORD", bits),
        ("PITCH", interp.to_string()),
        ("DAC", dac),
        (
            "NOISE",
            if s.noise_db < -150.0 {
                "NONE".into()
            } else {
                format!("{:.0} DB", s.noise_db)
            },
        ),
    ];
    for (i, (k, v)) in rows.iter().enumerate() {
        let y = r.y + 46.0 + i as f32 * 18.0;
        c.retro(r.x + 14.0, y, 1.4, dim, None, k);
        c.retro(r.x + 110.0, y, 1.4, on, None, v);
    }
    // A sine through the machine: the steps of its rate and its word.
    let g = R::new(r.x + 340.0, r.y + 46.0, r.w - 360.0, r.h - 64.0);
    c.rect(g, pal.lcd_dim.mix(pal.lcd_bg, 0.8), 1.0);
    let steps = match e {
        ERA_HK85 => 18,
        ERA_R91 => 28,
        ERA_GM95 => 40,
        _ => 200,
    };
    let levels = if s.bits == 0 {
        0.0
    } else {
        (1u32 << s.bits.min(8).saturating_sub(3)) as f32
    };
    let mut pts = Vec::with_capacity(steps * 2 + 2);
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let mut y = (t0 * std::f32::consts::TAU * 1.5).sin();
        if levels > 0.0 {
            y = (y * levels).round() / levels;
        }
        let py = g.cy() - y * g.h * 0.4;
        pts.push((g.x + t0 * g.w, py));
        pts.push((g.x + (i + 1) as f32 / steps as f32 * g.w, py));
    }
    c.polyline(&pts, on, 1.0, 1.5);
}

fn draw_era_parts(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    c.text_spaced(
        Face::Sans,
        10.0,
        r.x + 4.0,
        r.y + 6.0,
        Align::Left,
        pal.label,
        1.0,
        "PART ERAS (CLICK TO CHANGE)",
        1.5,
    );
    let inst = (shared.get(ERA) as usize).min(ERA_CLEAN);
    for (s, h) in spots(ERA_PARTS, r, shared) {
        if let Hit::PartEra(p) = h {
            let own = shared.get(pp(p, P_ERA)) as usize;
            lcd_frame(c, s, pal);
            let on = pal.lcd_on;
            c.retro(
                s.x + 8.0,
                s.y + 8.0,
                1.5,
                on,
                None,
                &format!("{:02}", p + 1),
            );
            let (t, col) = if own == 0 {
                (era_short(inst), on.mix(pal.lcd_bg, 0.45))
            } else {
                (era_short(own - 1), on)
            };
            c.retro(s.x + 8.0, s.y + 28.0, 1.5, col, None, t);
        }
    }
}

// ---- the pixel scene ----------------------------------------------------------

fn hash(n: u32) -> u32 {
    let mut x = n.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x
}

fn now_ticks() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64 / 83)
        .unwrap_or(0)
}

fn draw_scene(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    c.rrect(r, 5.0, pal.edge, 1.0);
    let inner = r.shrink(2.0);
    let sky_top = Rgb(8, 9, 16).mix(pal.lcd_bg, 0.25);
    let sky_low = Rgb(22, 24, 38).mix(pal.accent, 0.08);
    c.gradient(inner, 4.0, sky_top, sky_low);
    if shared.get(SCENE) < 0.5 {
        c.retro(
            inner.x + 10.0,
            inner.y + inner.h * 0.5 - 4.0,
            1.2,
            pal.lcd_dim,
            None,
            "NIRUDDS",
        );
        return;
    }
    let t = now_ticks();
    let px = 2.0;
    // Stars: fixed, some twinkle.
    for i in 0..70u32 {
        let h = hash(i + 7);
        let x = inner.x + (h % 1000) as f32 / 1000.0 * inner.w;
        let y = inner.y + ((h >> 10) % 1000) as f32 / 1000.0 * inner.h * 0.55;
        let tw = hash(i.wrapping_mul(31) ^ (t / 6) as u32) % 7 == 0;
        let a = if tw { 0.35 } else { 0.85 };
        c.rect(
            R::new(x.floor(), y.floor(), px * 0.5 + 0.5, px * 0.5 + 0.5),
            Rgb(220, 225, 240),
            a,
        );
    }
    // The moon.
    let mx = inner.x + inner.w * 0.82;
    let my = inner.y + 12.0;
    c.circle(mx, my, 7.0, Rgb(230, 226, 205), 0.9);
    c.circle(mx + 3.0, my - 2.0, 6.0, sky_top, 0.9);
    // Far hills and the keep, in pixel steps.
    let base = inner.bottom();
    let hill = pal.chassis_lo.mix(Rgb(0, 0, 0), 0.4);
    let mut x = inner.x;
    let mut k = 0u32;
    while x < inner.right() {
        let hh = 6.0 + (hash(k + 300) % 10) as f32;
        c.rect(R::new(x, base - hh, 6.0, hh), hill.mix(sky_low, 0.35), 1.0);
        x += 6.0;
        k += 1;
    }
    let keep = Rgb(4, 4, 7);
    let kx = inner.x + inner.w * 0.36;
    // Walls, towers, battlements.
    c.rect(R::new(kx, base - 18.0, 150.0, 18.0), keep, 1.0);
    for (ox, w, h) in [(-10.0, 22.0, 34.0), (60.0, 26.0, 44.0), (140.0, 22.0, 30.0)] {
        c.rect(R::new(kx + ox, base - h, w, h), keep, 1.0);
        let mut bx = kx + ox;
        while bx < kx + ox + w - 2.0 {
            c.rect(R::new(bx, base - h - 4.0, 4.0, 4.0), keep, 1.0);
            bx += 8.0;
        }
    }
    // A spire.
    c.polygon(
        &[
            (kx + 66.0, base - 44.0),
            (kx + 73.0, base - 58.0),
            (kx + 80.0, base - 44.0),
        ],
        keep,
        1.0,
    );
    // Torches: they flicker with the music.
    let level = sget(shared, scope::LEVEL).clamp(0.0, 1.0).sqrt();
    for (i, tx) in [kx + 30.0, kx + 110.0].iter().enumerate() {
        let fl = (hash(t as u32 * 3 + i as u32) % 100) as f32 / 100.0;
        let glow = 0.25 + level * 0.6 + fl * 0.15;
        c.circle(
            *tx,
            base - 12.0,
            5.0 + level * 4.0,
            Rgb(255, 150, 50),
            glow * 0.35,
        );
        c.rect(
            R::new(tx - 1.0, base - 14.0 - fl * 2.0, 2.0, 3.0 + fl * 2.0),
            Rgb(255, 200, 90),
            0.9,
        );
    }
    // A lit window in the high tower.
    c.rect(
        R::new(kx + 71.0, base - 34.0, 3.0, 5.0),
        Rgb(255, 190, 90),
        0.5 + level * 0.5,
    );
    // Weather by the ATMOS part: snow, rain, embers, drips.
    let kind = shared.get(ATMOS_KIND) as usize;
    let n = 60u32;
    for i in 0..n {
        let h = hash(i * 13 + 5);
        let speed = 1 + h % 3;
        let span = inner.h as u64 + 10;
        let (x, y, col, w, hh) = match kind {
            1 => {
                let y = ((h as u64 >> 3) + t * speed as u64) % span;
                let x = inner.x
                    + ((h % 1000) as f32 / 1000.0 * inner.w
                        + (t as f32 * 0.7 + i as f32).sin() * 3.0);
                (x, inner.y + y as f32 - 5.0, Rgb(230, 235, 245), 2.0, 2.0)
            }
            3 => {
                let y = ((h as u64 >> 3) + t * 6 * speed as u64) % span;
                (
                    inner.x + (h % 1000) as f32 / 1000.0 * inner.w,
                    inner.y + y as f32 - 5.0,
                    Rgb(150, 160, 190),
                    1.0,
                    4.0,
                )
            }
            2 => {
                if i > 24 {
                    continue;
                }
                let y = ((h as u64 >> 3) + t * speed as u64) % span;
                let x = kx + 20.0 + (h % 110) as f32 + (t as f32 * 0.3 + i as f32).sin() * 4.0;
                (x, base - y as f32, Rgb(255, 140, 40), 1.5, 1.5)
            }
            4 => {
                if i > 10 {
                    continue;
                }
                let y = ((h as u64 >> 3) + t * 2 * speed as u64) % span;
                (
                    inner.x + (h % 1000) as f32 / 1000.0 * inner.w,
                    inner.y + y as f32,
                    Rgb(120, 170, 200),
                    1.0,
                    2.0,
                )
            }
            _ => continue,
        };
        if y >= inner.y && y < inner.bottom() - 1.0 {
            c.rect(R::new(x, y, w, hh), col, 0.8);
        }
    }
    // Fog: follows SPACE.
    let space = shared.get(SPACE) * 0.01;
    let fog_h = 6.0 + space * 16.0;
    for i in 0..3 {
        let off = ((t as f32 * 0.4 + i as f32 * 40.0) % 80.0) - 40.0;
        let fr = R::new(
            inner.x + off,
            base - fog_h + i as f32 * 3.0,
            inner.w + 80.0,
            fog_h,
        );
        let old = c.clip.replace(inner);
        c.rect(fr, Rgb(170, 175, 190), 0.05 + space * 0.08);
        c.clip = old;
    }
}

// ---------------------------------------------------------------- the kit's hooks

fn mix(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x0100_0000_01b3);
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ id as u64;
    mix(&mut h, shared.generation());
    mix(
        &mut h,
        shared
            .strings_gen
            .load(std::sync::atomic::Ordering::Acquire),
    );
    mix(&mut h, page(shared) as u64);
    mix(&mut h, sget(shared, scope::PICKER) as u64);
    match id {
        SCENE_VIEW => {
            if shared.get(SCENE) >= 0.5 {
                mix(&mut h, now_ticks());
                mix(&mut h, (sget(shared, scope::LEVEL) * 16.0) as u64);
            }
        }
        LCD | PART_HEAD => {
            for p in 0..PARTS {
                mix(
                    &mut h,
                    (sget(shared, scope::part(p, scope::P_PEAK)).sqrt() * 18.0) as u64,
                );
                mix(&mut h, sget(shared, scope::part(p, scope::P_ROM)) as u64);
            }
        }
        id if (CELL..CELL + PARTS as u32).contains(&id) => {
            let p = (id - CELL) as usize;
            mix(
                &mut h,
                (sget(shared, scope::part(p, scope::P_PEAK)).sqrt() * 40.0) as u64,
            );
            mix(&mut h, sget(shared, scope::part(p, scope::P_ROM)) as u64);
        }
        _ => {}
    }
    h
}

pub fn frame_rate(shared: &Shared) -> u32 {
    if shared.get(SCENE) >= 0.5 {
        12
    } else if sget(shared, scope::LEVEL) > 1e-4 {
        15
    } else {
        0
    }
}

pub fn modal(shared: &Shared) -> Option<u32> {
    (sget(shared, scope::PICKER) >= 0.5).then_some(PICKER)
}

pub fn lcd_note(shared: &Shared) -> String {
    let e = (shared.get(ERA) as usize).min(ERA_CLEAN);
    format!(
        "{}  {}",
        MIDI_MODES[(shared.get(MIDI_MODE) as usize).min(2)].to_uppercase(),
        ERAS[e].to_uppercase()
    )
}

fn step_voice(shared: &Shared, d: i32) {
    let p = selected(shared);
    let v = voice_of(shared, p) as i32;
    let n = (v + d).rem_euclid(COUNT as i32);
    edit(shared, pp(p, P_VOICE), n as f32);
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let (x, y) = (x + r.x, y + r.y);
    let MouseEvent::Down { button, .. } = ev else {
        if let MouseEvent::Wheel { dy, .. } = ev {
            if id == PART_HEAD {
                if let Some(Hit::Voice) = hit_at(id, x, y, r, shared) {
                    step_voice(shared, if dy > 0.0 { -1 } else { 1 });
                    return true;
                }
            }
        }
        return false;
    };
    let Some(hit) = hit_at(id, x, y, r, shared) else {
        if id == PICKER {
            return true;
        }
        return false;
    };
    let p = selected(shared);
    match hit {
        Hit::Part(q) => select(shared, q, id != PART_HEAD || button == 1),
        Hit::Mute(q) => {
            let m = shared.get(pp(q, P_MUTE)) >= 0.5;
            edit(shared, pp(q, P_MUTE), if m { 0.0 } else { 1.0 });
        }
        Hit::Voice => {
            sset(shared, scope::PICKER, 1.0);
        }
        Hit::Layer => {
            sset(shared, scope::PICKER, 2.0);
        }
        Hit::PrevVoice => step_voice(shared, -1),
        Hit::NextVoice => step_voice(shared, 1),
        Hit::Pick(v) => {
            if sget(shared, scope::PICKER) >= 1.5 {
                edit(shared, pp(p, P_LAYER), (v + 1) as f32);
            } else {
                edit(shared, pp(p, P_VOICE), v as f32);
            }
            sset(shared, scope::PICKER, 0.0);
        }
        Hit::PickUser => {
            if sget(shared, scope::PICKER) >= 1.5 {
                edit(shared, pp(p, P_LAYER), (USER_SAMPLE + 1) as f32);
            } else {
                edit(shared, pp(p, P_VOICE), USER_SAMPLE as f32);
            }
            sset(shared, scope::PICKER, 0.0);
        }
        Hit::PickOff => {
            edit(shared, pp(p, P_LAYER), 0.0);
            sset(shared, scope::PICKER, 0.0);
        }
        Hit::Close => sset(shared, scope::PICKER, 0.0),
        Hit::PartEra(q) => {
            let e = shared.get(pp(q, P_ERA)) as usize;
            let next = if button == 3 {
                (e + PART_ERAS.len() - 1) % PART_ERAS.len()
            } else {
                (e + 1) % PART_ERAS.len()
            };
            edit(shared, pp(q, P_ERA), next as f32);
        }
        Hit::Scene => {
            let on = shared.get(SCENE) >= 0.5;
            edit(shared, SCENE, if on { 0.0 } else { 1.0 });
        }
    }
    true
}

pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    if ev.ctrl || ev.alt {
        return false;
    }
    if sget(shared, scope::PICKER) >= 0.5 {
        if ev.key == Some(Key::Escape) {
            sset(shared, scope::PICKER, 0.0);
            return true;
        }
        return false;
    }
    match ev.text.as_deref() {
        Some("[") => {
            let p = selected(shared);
            select(shared, (p + PARTS - 1) % PARTS, false);
            true
        }
        Some("]") => {
            let p = selected(shared);
            select(shared, (p + 1) % PARTS, false);
            true
        }
        Some(",") => {
            step_voice(shared, -1);
            true
        }
        Some(".") => {
            step_voice(shared, 1);
            true
        }
        Some("v") if page_part(page(shared)).is_some() => {
            sset(shared, scope::PICKER, 1.0);
            true
        }
        _ => false,
    }
}

pub fn help(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    let (x, y) = (x + r.x, y + r.y);
    let hit = hit_at(id, x, y, r, shared)?;
    Some(match hit {
        Hit::Part(p) => format!(
            "Part {}: select it (its page on PARTS). [ and ] step parts",
            p + 1
        ),
        Hit::Mute(p) => format!("Mute part {}", p + 1),
        Hit::Voice => "The part's voice: click for the voice list, wheel or , and . to step".into(),
        Hit::Layer => "A second voice on every note of this part: click to choose".into(),
        Hit::PrevVoice => "Previous voice".into(),
        Hit::NextVoice => "Next voice".into(),
        Hit::Pick(v) => format!("{}: {}", VOICE_NAMES[v], VOICES[v].info),
        Hit::PickUser => {
            "The part's own sample (SFZ, SoundFont, WAV, FLAC): choose it with Own sample".into()
        }
        Hit::PickOff => "No layer".into(),
        Hit::Close => "Close (Esc)".into(),
        Hit::PartEra(p) => format!(
            "Part {}: its own era, or the instance's (click, right click back)",
            p + 1
        ),
        Hit::Scene => "The scene: click to turn it off or on".into(),
    })
}

/// For tests: the pages of the layout.
pub fn page_count() -> usize {
    layout::PAGE_COUNT
}
