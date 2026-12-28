//! The screen: the neck with its strings and frets, each sounding note
//! where it is stopped (sliding along with slides and bends), the voice,
//! the tuning and the strings.
use crate::engine::{Engine, Settings};
use crate::gauges::gauges;
use crate::params::*;
use crate::perform::{FRETS, MAX_STRINGS};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

pub const MAIN: u32 = 0;

/// Per string: the fret it sounds at (-1 silent) and its level.
pub const FRET: usize = 0;
pub const LEVEL: usize = MAX_STRINGS;
pub const SLOTS: usize = 2 * MAX_STRINGS;

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Publish what the screen shows (audio thread, lock-free).
pub fn publish(e: &Engine, shared: &Shared) {
    let s = &shared.scope;
    if s.len() < SLOTS {
        return;
    }
    let st = &e.strings;
    for k in 0..MAX_STRINGS {
        let (fret, level) = match st.current[k] {
            Some(i) if st.voices[i].on => (st.voices[i].semitone(), st.voices[i].level),
            _ => (-1.0, 0.0),
        };
        s[FRET + k].set(fret);
        s[LEVEL + k].set(level);
    }
}

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

fn settings(shared: &Shared) -> Settings {
    let v: Vec<f32> = (0..COUNT).map(|i| shared.get(i)).collect();
    Settings::from_values(&v)
}

pub fn look(_id: u32, shared: &Shared) -> u64 {
    let mut h: u64 = 1469598103934665603;
    let mut mix = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(1099511628211);
    };
    for i in 0..MAX_STRINGS {
        mix((slot(shared, FRET + i) * 20.0) as i64 as u64);
        mix((slot(shared, LEVEL + i).sqrt() * 24.0).min(24.0) as u64);
    }
    for p in [VOICE, TUNING, STRINGS, WOUND, A4] {
        mix(shared.get(p).to_bits() as u64);
    }
    h
}

/// Where fret `f` is across the neck rect (a real neck's spacing).
fn fret_x(n: R, f: f32) -> f32 {
    let full = 1.0 - 2f32.powf(-(FRETS as f32) / 12.0);
    n.x + n.w * (1.0 - 2f32.powf(-f / 12.0)) / full
}

fn neck_rect(rect: R) -> R {
    R::new(rect.x + 44.0, rect.y + 26.0, rect.w - 56.0, rect.h - 40.0)
}

pub fn background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    let n = neck_rect(rect);
    // Frets and inlays.
    for f in 0..=FRETS {
        let x = fret_x(n, f as f32);
        let w = if f == 0 { 2.5 } else { 1.0 };
        c.line(x, n.y, x, n.bottom(), pal.lcd_dim, 0.55, w);
    }
    for f in [3u8, 5, 7, 9, 12, 15, 17, 19, 21, 24] {
        let x = (fret_x(n, f as f32 - 1.0) + fret_x(n, f as f32)) * 0.5;
        let r = 2.2;
        if f == 12 || f == 24 {
            c.circle(x, n.y + n.h * 0.3, r, pal.lcd_dim, 0.5);
            c.circle(x, n.y + n.h * 0.7, r, pal.lcd_dim, 0.5);
        } else {
            c.circle(x, n.cy(), r, pal.lcd_dim, 0.5);
        }
        c.text(
            Face::Mono,
            7.0,
            x,
            n.bottom() + 3.0,
            Align::Center,
            pal.lcd_on,
            0.45,
            &f.to_string(),
        );
    }
}

pub fn draw(_id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let s = settings(shared);
    let spec = s.spec();
    let wound = if s.flat() { "FLATWOUND" } else { "ROUNDWOUND" };
    let title = spec.name.to_uppercase();
    c.text(
        Face::Mono,
        10.0,
        rect.x + 8.0,
        rect.y + 6.0,
        Align::Left,
        pal.lcd_on,
        1.0,
        &title,
    );
    let g = gauges(&s.layout);
    let gs: Vec<String> = g[..s.layout.strings]
        .iter()
        .rev()
        .map(|v| format!("{:03}", (v * 1000.0).round() as u32))
        .collect();
    let right = format!(
        "{} STANDARD, {} STRINGS, {wound} {}, {}\"",
        s.layout.tuning.name(),
        s.layout.strings,
        gs.join("-"),
        spec.scale_in
    );
    c.text(
        Face::Mono,
        7.5,
        rect.right() - 8.0,
        rect.y + 8.0,
        Align::Right,
        pal.lcd_on,
        0.8,
        &right,
    );
    let n = neck_rect(rect);
    let count = s.layout.strings;
    let keys = s.layout.open_keys();
    for k in 0..count {
        // Highest string at the top, as a player looks down at the neck.
        let row = count - 1 - k;
        let y = n.y + n.h * (row as f32 + 0.5) / count as f32;
        let thick = 0.8 + 2.2 * (g[k] - 0.04) / 0.14;
        let fret = slot(shared, FRET + k);
        let level = slot(shared, LEVEL + k);
        let lit = fret >= 0.0;
        let glow = if lit {
            (level * 40.0).sqrt().min(1.0)
        } else {
            0.0
        };
        c.line(n.x, y, n.right(), y, pal.lcd_on, 0.35 + 0.5 * glow, thick);
        let key = keys[k] as usize;
        c.text(
            Face::Mono,
            8.5,
            rect.x + 10.0,
            y - 5.0,
            Align::Left,
            pal.lcd_on,
            if lit { 1.0 } else { 0.7 },
            &format!("{}{}", NAMES[key % 12], key / 12 - 1),
        );
        if lit {
            let x = if fret < 0.5 {
                n.x - 6.0
            } else {
                (fret_x(n, fret - 1.0) + fret_x(n, fret)) * 0.5
            };
            c.circle(x, y, 7.0, pal.accent, 0.25 + 0.3 * glow);
            c.circle(x, y, 4.0, pal.accent, 0.7 + 0.3 * glow);
        }
    }
}

pub fn help(x: f32, y: f32, rect: R, _shared: &Shared) -> Option<String> {
    let n = neck_rect(rect);
    if n.contains(x, y) {
        Some("The neck: each note where it is played".into())
    } else {
        None
    }
}
