//! The display: the chosen medium on the left (a turning record, a radio
//! dial and signal meter, a packet grid with codec bands, a running film
//! strip with its optical soundtrack, a VHS cassette), the chosen
//! playback device on the right, and a status line.
//!
//! The kit draws `draw_display_background` once per theme, but the still
//! picture here depends on the medium and the device, so it is drawn on
//! the first frame after a change and kept as pixels (one copy per
//! medium, device, theme and size); every later frame copies it back and
//! draws only what moves.
use crate::engine::scope;
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use std::cell::RefCell;
use std::f32::consts::{PI, TAU};

pub const SCREEN: u32 = 0;
pub const RECT: R = R {
    x: 16.0,
    y: 62.0,
    w: 948.0,
    h: 132.0,
};

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

/// The medium's scene (relative layout inside the display).
pub fn scene(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 8.0, 592.0, rect.h - 30.0)
}

/// The device's picture.
pub fn device(rect: R) -> R {
    R::new(rect.x + 612.0, rect.y + 8.0, rect.w - 620.0, rect.h - 30.0)
}

/// The status line.
pub fn status(rect: R) -> R {
    R::new(rect.x + 8.0, rect.bottom() - 18.0, rect.w - 16.0, 14.0)
}

struct Ink {
    bg: Rgb,
    on: Rgb,
    dim: Rgb,
    acc: Rgb,
    warn: Rgb,
}

impl Ink {
    fn new(p: &Palette) -> Ink {
        Ink {
            bg: p.lcd_bg,
            on: p.lcd_on,
            dim: p.lcd_dim,
            acc: p.accent,
            warn: p.warn,
        }
    }
    /// A shade between the screen and the lit colour.
    fn shade(&self, t: f32) -> Rgb {
        self.bg.mix(self.on, t)
    }
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, col: Rgb, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, col, a, text);
}

// ------------------------------------------------------------ the cache

thread_local! {
    static CACHE: RefCell<Vec<(u64, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

fn rgb_bits(c: Rgb) -> u64 {
    ((c.0 as u64) << 16) | ((c.1 as u64) << 8) | c.2 as u64
}

fn cache_key(medium: usize, speaker: usize, pal: &Palette, scale: f32, w: u32, h: u32) -> u64 {
    let mut k = 0xcbf2_9ce4_8422_2325u64;
    for v in [
        medium as u64,
        speaker as u64,
        rgb_bits(pal.lcd_bg),
        rgb_bits(pal.lcd_on),
        rgb_bits(pal.accent),
        rgb_bits(pal.warn),
        rgb_bits(pal.edge),
        scale.to_bits() as u64,
        ((w as u64) << 32) | h as u64,
    ] {
        k ^= v;
        k = k.wrapping_mul(0x0000_0100_0000_01b3);
        k ^= k >> 29;
    }
    k
}

/// The still parts the kit keeps: only the empty glass.
pub fn background(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
}

/// Draws the display: the cached still picture, then what moves.
pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let medium = (shared.get(MEDIUM) as usize).min(MEDIA.len() - 1);
    let speaker = (shared.get(SPEAKER) as usize).min(SPEAKERS.len() - 1);
    let s = c.scale;
    // The canvas must hold exactly this display for the pixels to fit.
    let x0 = (rect.x * s).floor();
    let y0 = (rect.y * s).floor();
    let w = ((rect.right() * s).ceil() - x0) as u32;
    let h = ((rect.bottom() * s).ceil() - y0) as u32;
    let exact = c.pm.width() == w
        && c.pm.height() == h
        && (c.origin.0 * s - x0).abs() < 0.01
        && (c.origin.1 * s - y0).abs() < 0.01;
    let key = cache_key(medium, speaker, pal, s, w, h);
    let hit = exact
        && CACHE.with(|cache| {
            let cache = cache.borrow();
            match cache.iter().find(|e| e.0 == key) {
                Some((_, px)) if px.len() == c.pm.data().len() => {
                    c.pm.data_mut().copy_from_slice(px);
                    true
                }
                _ => false,
            }
        });
    if !hit {
        still(c, rect, medium, speaker, pal);
        if exact {
            let px = c.pm.data().to_vec();
            CACHE.with(|cache| {
                let mut cache = cache.borrow_mut();
                if cache.len() >= 8 {
                    cache.remove(0);
                }
                cache.push((key, px));
            });
        }
    }
    moving(c, rect, medium, speaker, shared, pal);
}

/// Whether the cache holds a picture (for tests).
pub fn cached_pictures() -> usize {
    CACHE.with(|c| c.borrow().len())
}

/// Changes whenever the picture must be drawn again.
pub fn look(shared: &Shared) -> u64 {
    let mut h = slot(shared, scope::POS).to_bits() as u64;
    for (k, p) in [MEDIUM, SPEAKER, AGE, DRIFT, SEED, GRID, AMOUNT, BITS, RATE]
        .iter()
        .enumerate()
    {
        h ^= (shared.get(*p).to_bits() as u64).rotate_left(6 * k as u32 + 5);
    }
    h
}

// ------------------------------------------------------------ still

fn still(c: &mut Canvas, rect: R, medium: usize, speaker: usize, pal: &Palette) {
    let ink = Ink::new(pal);
    c.rrect(rect, 4.0, ink.bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    let sc = scene(rect);
    let dv = device(rect);
    c.line(
        dv.x - 6.0,
        rect.y + 10.0,
        dv.x - 6.0,
        rect.bottom() - 24.0,
        ink.dim,
        1.0,
        1.0,
    );
    c.line(
        rect.x + 8.0,
        rect.bottom() - 21.0,
        rect.right() - 8.0,
        rect.bottom() - 21.0,
        ink.dim,
        0.7,
        1.0,
    );
    match medium {
        M_VINYL | M_SHELLAC => still_record(c, sc, &ink, medium == M_SHELLAC),
        M_AM | M_SHORTWAVE => still_radio(c, sc, &ink, medium == M_SHORTWAVE),
        M_CODEC => still_codec(c, sc, &ink),
        M_FILM => still_film(c, sc, &ink),
        M_VHS => still_vhs(c, sc, &ink),
        _ => still_direct(c, sc, &ink),
    }
    still_device(c, dv, &ink, speaker);
}

/// The wave panel used by several scenes.
fn wave_panel(c: &mut Canvas, r: R, ink: &Ink, label: &str) {
    c.rrect(r, 3.0, ink.shade(0.05), 1.0);
    c.rrect_stroke(r, 3.0, ink.dim, 1.0, 1.0);
    c.line(
        r.x + 4.0,
        r.cy(),
        r.right() - 4.0,
        r.cy(),
        ink.dim,
        1.0,
        1.0,
    );
    caption(c, r.x + 6.0, r.y + 3.0, Align::Left, ink.on, 0.55, label);
}

fn record_geometry(sc: R) -> (f32, f32, f32) {
    (sc.x + 60.0, sc.cy(), 44.0)
}

fn still_record(c: &mut Canvas, sc: R, ink: &Ink, shellac: bool) {
    let (cx, cy, rr) = record_geometry(sc);
    // The plinth.
    c.rrect(R::new(sc.x, sc.y, 196.0, sc.h), 5.0, ink.shade(0.07), 1.0);
    c.rrect_stroke(R::new(sc.x, sc.y, 196.0, sc.h), 5.0, ink.dim, 1.0, 1.0);
    // The platter and the record with its grooves.
    let disc = if shellac {
        ink.bg.mix(ink.warn, 0.12)
    } else {
        ink.shade(0.02)
    };
    c.circle(cx, cy, rr + 3.0, ink.shade(0.18), 1.0);
    c.circle(cx, cy, rr, disc, 1.0);
    let mut g = 18.0;
    let mut k = 0;
    while g < rr - 1.0 {
        let a = if k % 4 == 0 { 0.32 } else { 0.16 };
        c.ring(cx, cy, g, ink.on, a, 0.6);
        g += if shellac { 2.2 } else { 1.6 };
        k += 1;
    }
    // The label.
    c.circle(cx, cy, 16.0, ink.acc, 0.55);
    c.ring(cx, cy, 16.0, ink.on, 0.6, 0.8);
    c.circle(cx, cy, 1.8, ink.bg, 1.0);
    caption(
        c,
        cx,
        cy + 4.0,
        Align::Center,
        ink.bg,
        0.9,
        if shellac { "78" } else { "33" },
    );
    if shellac {
        // The gramophone horn rising from the sound box.
        let (bx, by) = (cx + 52.0, cy + 8.0);
        let (mx, my) = (sc.x + 168.0, sc.y + 22.0);
        c.polygon(
            &[
                (bx - 3.0, by - 2.0),
                (bx + 3.0, by + 3.0),
                (mx + 14.0, my + 12.0),
                (mx - 12.0, my - 14.0),
            ],
            ink.shade(0.3),
            1.0,
        );
        c.ring(mx + 1.0, my - 1.0, 18.0, ink.on, 0.6, 1.2);
        c.line(bx, by, cx + 28.0, cy + 12.0, ink.on, 0.6, 2.0);
        c.circle(bx, by, 5.0, ink.shade(0.4), 1.0);
    } else {
        // The tonearm.
        let (px, py) = (sc.x + 170.0, sc.y + 16.0);
        c.circle(px, py, 7.0, ink.shade(0.3), 1.0);
        c.ring(px, py, 7.0, ink.on, 0.5, 1.0);
        c.line(px, py, px - 6.0, py + 56.0, ink.on, 0.7, 2.2);
        c.line(px - 6.0, py + 56.0, cx + 28.0, cy + 12.0, ink.on, 0.7, 2.2);
        c.rect(R::new(cx + 24.0, cy + 8.0, 8.0, 6.0), ink.on, 0.8);
    }
    caption(
        c,
        sc.x + 6.0,
        sc.bottom() - 11.0,
        Align::Left,
        ink.on,
        0.5,
        if shellac { "GRAMOPHONE" } else { "TURNTABLE" },
    );
    wave_panel(
        c,
        R::new(sc.x + 206.0, sc.y, sc.w - 206.0, sc.h),
        ink,
        if shellac {
            "SHELLAC 78 RPM  MONO"
        } else {
            "VINYL 33 1/3 RPM"
        },
    );
}

fn dial_rect(sc: R) -> R {
    R::new(sc.x, sc.y, 392.0, 58.0)
}

fn meter_centre(sc: R) -> (f32, f32) {
    (sc.x + 494.0, sc.y + 52.0)
}

fn still_radio(c: &mut Canvas, sc: R, ink: &Ink, sw: bool) {
    let d = dial_rect(sc);
    c.rrect(d, 4.0, ink.shade(0.08), 1.0);
    c.rrect_stroke(d, 4.0, ink.on, 0.4, 1.0);
    let (labels, unit): (&[&str], &str) = if sw {
        (
            &["49M", "41M", "31M", "25M", "19M", "16M", "13M"],
            "METRE BANDS",
        )
    } else {
        (
            &["540", "600", "700", "800", "1000", "1200", "1400", "1600"],
            "KHZ",
        )
    };
    let n = labels.len();
    for (k, t) in labels.iter().enumerate() {
        let x = d.x + 20.0 + (d.w - 40.0) * k as f32 / (n - 1) as f32;
        c.line(x, d.y + 30.0, x, d.y + 40.0, ink.on, 0.7, 1.0);
        caption(c, x, d.y + 18.0, Align::Center, ink.on, 0.75, t);
    }
    for k in 0..(n - 1) * 5 {
        let x = d.x + 20.0 + (d.w - 40.0) * k as f32 / ((n - 1) * 5) as f32;
        c.line(x, d.y + 34.0, x, d.y + 40.0, ink.on, 0.35, 0.8);
    }
    caption(c, d.x + 6.0, d.y + 4.0, Align::Left, ink.on, 0.5, unit);
    caption(
        c,
        d.right() - 6.0,
        d.y + 4.0,
        Align::Right,
        ink.on,
        0.5,
        if sw { "SHORTWAVE" } else { "MEDIUM WAVE" },
    );
    // The signal meter.
    let (mx, my) = meter_centre(sc);
    c.rrect(
        R::new(mx - 88.0, sc.y, 176.0, 58.0),
        4.0,
        ink.shade(0.08),
        1.0,
    );
    c.arc(mx, my, 40.0, -1.1, 1.1, ink.on, 0.6, 1.2);
    for k in 0..=10 {
        let a = -1.1 + 2.2 * k as f32 / 10.0;
        let (s, co) = a.sin_cos();
        c.line(
            mx + 36.0 * s,
            my - 36.0 * co,
            mx + 42.0 * s,
            my - 42.0 * co,
            if k >= 8 { ink.warn } else { ink.on },
            0.7,
            1.0,
        );
    }
    caption(c, mx, sc.y + 4.0, Align::Center, ink.on, 0.6, "SIGNAL");
    wave_panel(
        c,
        R::new(sc.x, sc.y + 64.0, sc.w, sc.h - 64.0),
        ink,
        "RECEIVED",
    );
}

const CELLS: usize = 24;

fn cell_rect(sc: R, k: usize) -> R {
    let w = (sc.w - 8.0) / CELLS as f32;
    R::new(sc.x + 4.0 + w * k as f32, sc.y + 16.0, w - 3.0, 14.0)
}

fn bar_rect(sc: R, k: usize) -> R {
    let w = (sc.w - 8.0) / 8.0;
    R::new(sc.x + 4.0 + w * k as f32 + 6.0, sc.y + 40.0, w - 12.0, 46.0)
}

fn still_codec(c: &mut Canvas, sc: R, ink: &Ink) {
    caption(
        c,
        sc.x + 4.0,
        sc.y + 3.0,
        Align::Left,
        ink.on,
        0.6,
        "PACKETS",
    );
    caption(
        c,
        sc.right() - 4.0,
        sc.y + 3.0,
        Align::Right,
        ink.on,
        0.5,
        "20 MS FRAMES   NEWEST RIGHT",
    );
    for k in 0..CELLS {
        c.rrect_stroke(cell_rect(sc, k), 2.0, ink.on, 0.35, 1.0);
    }
    let names = ["150", "300", "600", "1.2K", "2.4K", "4.8K", "9K", "14K"];
    for (k, t) in names.iter().enumerate() {
        let b = bar_rect(sc, k);
        c.rect(b, ink.shade(0.06), 1.0);
        c.line(b.x, b.cy(), b.right(), b.cy(), ink.dim, 1.0, 1.0);
        caption(c, b.cx(), b.bottom() + 3.0, Align::Center, ink.on, 0.55, t);
    }
}

fn film_strip(sc: R) -> R {
    R::new(sc.x, sc.y + 2.0, sc.w, 86.0)
}

fn film_lane(sc: R) -> R {
    let s = film_strip(sc);
    R::new(s.x, s.y + 17.0, s.w, 20.0)
}

fn still_film(c: &mut Canvas, sc: R, ink: &Ink) {
    let strip = film_strip(sc);
    c.rect(strip, ink.shade(0.1), 1.0);
    c.line(strip.x, strip.y, strip.right(), strip.y, ink.on, 0.5, 1.0);
    c.line(
        strip.x,
        strip.bottom(),
        strip.right(),
        strip.bottom(),
        ink.on,
        0.5,
        1.0,
    );
    c.rect(film_lane(sc), ink.bg, 1.0);
    caption(
        c,
        sc.x + 4.0,
        strip.bottom() + 4.0,
        Align::Left,
        ink.on,
        0.5,
        "OPTICAL SOUNDTRACK  24 FRAMES A SECOND",
    );
}

fn reel_centres(sc: R) -> [(f32, f32); 2] {
    [(sc.x + 72.0, sc.y + 46.0), (sc.x + 172.0, sc.y + 46.0)]
}

fn still_vhs(c: &mut Canvas, sc: R, ink: &Ink) {
    let body = R::new(sc.x, sc.y, 244.0, sc.h);
    c.rrect(body, 5.0, ink.shade(0.1), 1.0);
    c.rrect_stroke(body, 5.0, ink.on, 0.4, 1.0);
    let win = R::new(sc.x + 30.0, sc.y + 18.0, 184.0, 56.0);
    c.rrect(win, 3.0, ink.bg, 1.0);
    for (x, y) in reel_centres(sc) {
        c.circle(x, y, 22.0, ink.shade(0.22), 1.0);
        c.circle(x, y, 9.0, ink.shade(0.5), 1.0);
    }
    c.rect(
        R::new(sc.x + 20.0, sc.y + 80.0, 204.0, 20.0),
        ink.shade(0.2),
        1.0,
    );
    caption(
        c,
        sc.x + 122.0,
        sc.y + 86.0,
        Align::Center,
        ink.on,
        0.8,
        "VHS  E-180",
    );
    wave_panel(
        c,
        R::new(sc.x + 254.0, sc.y, sc.w - 254.0, sc.h),
        ink,
        "LINEAR AUDIO TRACK",
    );
}

fn still_direct(c: &mut Canvas, sc: R, ink: &Ink) {
    wave_panel(c, sc, ink, "DIRECT: NO MEDIUM");
}

fn still_device(c: &mut Canvas, d: R, ink: &Ink, kind: usize) {
    let (cx, cy) = (d.x + 84.0, d.cy() + 2.0);
    let body = ink.shade(0.14);
    let line = ink.on;
    match kind {
        S_POCKET => {
            let b = R::new(cx - 46.0, cy - 32.0, 92.0, 66.0);
            c.line(
                b.right() - 10.0,
                b.y,
                b.right() + 14.0,
                b.y - 22.0,
                line,
                0.6,
                1.5,
            );
            c.rrect(b, 8.0, body, 1.0);
            c.rrect_stroke(b, 8.0, line, 0.5, 1.0);
            for row in 0..5 {
                for col in 0..7 {
                    c.circle(
                        b.x + 12.0 + col as f32 * 8.0,
                        b.y + 14.0 + row as f32 * 9.0,
                        2.0,
                        ink.bg,
                        1.0,
                    );
                }
            }
            c.circle(b.right() - 14.0, b.y + 22.0, 8.0, ink.shade(0.35), 1.0);
            c.ring(b.right() - 14.0, b.y + 22.0, 8.0, line, 0.6, 1.0);
        }
        S_PHONE => {
            let b = R::new(cx - 34.0, cy - 40.0, 68.0, 82.0);
            c.rrect(b, 5.0, body, 1.0);
            c.rrect_stroke(b, 5.0, line, 0.5, 1.0);
            // The handset on its hook.
            c.rrect(
                R::new(b.x - 16.0, b.y + 6.0, 10.0, 60.0),
                4.0,
                ink.shade(0.4),
                1.0,
            );
            c.rrect(
                R::new(b.x - 20.0, b.y + 2.0, 16.0, 14.0),
                4.0,
                ink.shade(0.4),
                1.0,
            );
            c.rrect(
                R::new(b.x - 20.0, b.y + 56.0, 16.0, 14.0),
                4.0,
                ink.shade(0.4),
                1.0,
            );
            for row in 0..4 {
                for col in 0..3 {
                    c.rrect(
                        R::new(
                            b.x + 12.0 + col as f32 * 16.0,
                            b.y + 26.0 + row as f32 * 12.0,
                            11.0,
                            8.0,
                        ),
                        2.0,
                        ink.shade(0.35),
                        1.0,
                    );
                }
            }
            c.rect(R::new(b.x + 12.0, b.y + 8.0, 44.0, 10.0), ink.bg, 1.0);
        }
        S_INTERCOM => {
            let b = R::new(cx - 40.0, cy - 40.0, 80.0, 82.0);
            c.rrect(b, 4.0, body, 1.0);
            c.rrect_stroke(b, 4.0, line, 0.5, 1.0);
            for k in 0..8 {
                let y = b.y + 10.0 + k as f32 * 6.0;
                c.line(b.x + 12.0, y, b.right() - 12.0, y, ink.bg, 1.0, 3.0);
            }
            c.rrect(
                R::new(b.x + 18.0, b.bottom() - 22.0, 44.0, 14.0),
                3.0,
                ink.shade(0.4),
                1.0,
            );
            caption(
                c,
                b.cx(),
                b.bottom() - 20.0,
                Align::Center,
                ink.bg,
                0.9,
                "TALK",
            );
        }
        S_MEGAPHONE => {
            c.polygon(
                &[
                    (cx - 44.0, cy - 10.0),
                    (cx + 30.0, cy - 36.0),
                    (cx + 30.0, cy + 36.0),
                    (cx - 44.0, cy + 10.0),
                ],
                body,
                1.0,
            );
            c.polyline(
                &[
                    (cx - 44.0, cy - 10.0),
                    (cx + 30.0, cy - 36.0),
                    (cx + 30.0, cy + 36.0),
                    (cx - 44.0, cy + 10.0),
                    (cx - 44.0, cy - 10.0),
                ],
                line,
                0.5,
                1.0,
            );
            c.rrect(
                R::new(cx + 26.0, cy - 38.0, 8.0, 76.0),
                3.0,
                ink.shade(0.4),
                1.0,
            );
            c.rrect(
                R::new(cx - 30.0, cy + 8.0, 10.0, 26.0),
                3.0,
                ink.shade(0.35),
                1.0,
            );
        }
        S_WALKIE => {
            let b = R::new(cx - 22.0, cy - 30.0, 44.0, 74.0);
            c.line(b.x + 10.0, b.y, b.x + 10.0, b.y - 18.0, line, 0.7, 3.0);
            c.rrect(b, 6.0, body, 1.0);
            c.rrect_stroke(b, 6.0, line, 0.5, 1.0);
            for k in 0..6 {
                let y = b.y + 26.0 + k as f32 * 6.0;
                c.line(b.x + 8.0, y, b.right() - 8.0, y, ink.bg, 1.0, 2.5);
            }
            c.rect(
                R::new(b.x - 4.0, b.y + 20.0, 4.0, 16.0),
                ink.shade(0.4),
                1.0,
            );
        }
        S_TV => {
            let b = R::new(cx - 52.0, cy - 36.0, 104.0, 72.0);
            c.line(cx - 10.0, b.y, cx - 26.0, b.y - 16.0, line, 0.6, 1.2);
            c.line(cx + 10.0, b.y, cx + 26.0, b.y - 16.0, line, 0.6, 1.2);
            c.rrect(b, 6.0, body, 1.0);
            c.rrect_stroke(b, 6.0, line, 0.5, 1.0);
            c.rrect(R::new(b.x + 8.0, b.y + 8.0, 64.0, 56.0), 10.0, ink.bg, 1.0);
            c.circle(b.right() - 16.0, b.y + 18.0, 6.0, ink.shade(0.4), 1.0);
            c.circle(b.right() - 16.0, b.y + 34.0, 6.0, ink.shade(0.4), 1.0);
            for k in 0..3 {
                let y = b.y + 48.0 + k as f32 * 5.0;
                c.line(b.right() - 26.0, y, b.right() - 6.0, y, ink.bg, 1.0, 2.0);
            }
        }
        S_CABINET => {
            let b = R::new(cx - 34.0, cy - 14.0, 68.0, 56.0);
            c.circle(cx, cy - 14.0, 34.0, body, 1.0);
            c.rect(b, body, 1.0);
            c.arc(cx, cy - 14.0, 34.0, -PI / 2.0, PI / 2.0, line, 0.5, 1.0);
            c.circle(cx, cy - 10.0, 22.0, ink.shade(0.06), 1.0);
            for k in 0..5 {
                let x = cx - 16.0 + k as f32 * 8.0;
                c.line(x, cy - 28.0, x, cy + 8.0, ink.dim, 1.0, 1.0);
            }
            c.rect(
                R::new(b.x + 12.0, b.bottom() - 22.0, 44.0, 10.0),
                ink.shade(0.3),
                1.0,
            );
            c.circle(b.x + 10.0, b.bottom() - 6.0, 3.5, ink.shade(0.4), 1.0);
            c.circle(b.right() - 10.0, b.bottom() - 6.0, 3.5, ink.shade(0.4), 1.0);
        }
        _ => {
            // A line out: no speaker.
            c.ring(cx, cy, 16.0, line, 0.5, 1.2);
            c.circle(cx, cy, 5.0, ink.shade(0.5), 1.0);
            c.line(cx + 16.0, cy, cx + 60.0, cy, line, 0.5, 1.5);
        }
    }
    let (name, what) = match kind {
        S_POCKET => ("POCKET RADIO", "2 INCH SPEAKER"),
        S_PHONE => ("TELEPHONE", "300 HZ TO 3.4 KHZ"),
        S_INTERCOM => ("INTERCOM", "WALL UNIT"),
        S_MEGAPHONE => ("MEGAPHONE", "HORN SPEAKER"),
        S_WALKIE => ("WALKIE-TALKIE", "HANDHELD RADIO"),
        S_TV => ("TELEVISION", "SIDE SPEAKER"),
        S_CABINET => ("RADIO CABINET", "VALVE AMPLIFIER"),
        _ => ("NO SPEAKER", "LINE OUT"),
    };
    let tx = d.x + 186.0;
    c.text(
        Face::Sans,
        10.0,
        tx,
        d.y + 30.0,
        Align::Left,
        ink.on,
        0.95,
        name,
    );
    caption(c, tx, d.y + 48.0, Align::Left, ink.on, 0.55, what);
}

// ------------------------------------------------------------ moving

/// The newest `n` wave points, oldest first.
fn wave(shared: &Shared, n: usize) -> impl Iterator<Item = f32> + '_ {
    let pos = slot(shared, scope::POS) as usize;
    let len = scope::WAVE_LEN;
    let n = n.min(len);
    (0..n).map(move |k| {
        let i = (pos + len - n + k) % len;
        slot(shared, scope::WAVE + i)
    })
}

/// A mirrored envelope of the recent output inside `r`.
fn draw_wave(c: &mut Canvas, r: R, ink: &Ink, shared: &Shared) {
    let n = scope::WAVE_LEN;
    let half = r.h * 0.5 - 2.0;
    let mut top = Vec::with_capacity(n * 2);
    for (k, v) in wave(shared, n).enumerate() {
        let x = r.x + r.w * k as f32 / (n - 1) as f32;
        let a = v.abs().min(1.0).sqrt();
        top.push((x, r.cy() - a * half));
    }
    let mut poly = top.clone();
    for &(x, y) in top.iter().rev() {
        poly.push((x, 2.0 * r.cy() - y));
    }
    c.polygon(&poly, ink.on, 0.35);
    c.polyline(&top, ink.on, 0.85, 1.0);
}

fn moving(c: &mut Canvas, rect: R, medium: usize, speaker: usize, shared: &Shared, pal: &Palette) {
    let ink = Ink::new(pal);
    let sc = scene(rect);
    let phase = slot(shared, scope::PHASE);
    match medium {
        M_VINYL | M_SHELLAC => {
            let (cx, cy, rr) = record_geometry(sc);
            let a = TAU * phase;
            let (s, co) = a.sin_cos();
            // The label's print and a sheen on the grooves turn.
            c.line(
                cx + 5.0 * s,
                cy - 5.0 * co,
                cx + 14.0 * s,
                cy - 14.0 * co,
                ink.bg,
                0.9,
                2.0,
            );
            c.arc(cx, cy, rr - 8.0, a + 0.9, a + 1.5, ink.on, 0.35, 3.0);
            c.arc(
                cx,
                cy,
                rr - 8.0,
                a + 0.9 + PI,
                a + 1.5 + PI,
                ink.on,
                0.35,
                3.0,
            );
            let spark = slot(shared, scope::SPARK);
            if spark > 0.15 {
                // At the stylus.
                let (x, y) = (cx + 28.0, cy + 12.0);
                let k = 3.0 + 6.0 * spark;
                c.line(x - k, y, x + k, y, ink.acc, 0.9, 1.2);
                c.line(x, y - k, x, y + k, ink.acc, 0.9, 1.2);
            }
            draw_wave(
                c,
                R::new(sc.x + 210.0, sc.y + 14.0, sc.w - 214.0, sc.h - 18.0),
                &ink,
                shared,
            );
        }
        M_AM | M_SHORTWAVE => {
            let d = dial_rect(sc);
            let sw = medium == M_SHORTWAVE;
            let shift = slot(shared, scope::SHIFT);
            let base = if sw { 0.42 } else { 0.56 };
            let x = d.x + 20.0 + (d.w - 40.0) * (base + shift / 900.0).clamp(0.0, 1.0);
            c.line(x, d.y + 12.0, x, d.bottom() - 6.0, ink.warn, 0.95, 2.0);
            let fade = slot(shared, scope::FADE).clamp(0.0, 1.0);
            let lvl = slot(shared, scope::LEVEL);
            let strength = (fade * (0.4 + 0.6 * (lvl * 6.0).min(1.0))).clamp(0.0, 1.0);
            let (mx, my) = meter_centre(sc);
            let ang = -1.1 + 2.2 * strength;
            let (s, co) = ang.sin_cos();
            c.line(mx, my, mx + 38.0 * s, my - 38.0 * co, ink.on, 0.95, 1.5);
            c.circle(mx, my, 3.0, ink.on, 1.0);
            if sw {
                let t = format!("{:+.0} HZ", shift);
                caption(c, mx + 84.0, my - 10.0, Align::Right, ink.on, 0.7, &t);
            }
            draw_wave(
                c,
                R::new(sc.x + 4.0, sc.y + 76.0, sc.w - 8.0, sc.h - 78.0),
                &ink,
                shared,
            );
        }
        M_CODEC => {
            let lost = slot(shared, scope::LOST) as u32;
            for k in 0..CELLS {
                let bit = (lost >> (CELLS - 1 - k)) & 1;
                let r = cell_rect(sc, k).shrink(2.0);
                if bit == 1 {
                    c.rect(r, ink.warn, 0.9);
                } else {
                    c.rect(r, ink.on, 0.45);
                }
            }
            for k in 0..8 {
                let b = bar_rect(sc, k);
                let g = slot(shared, scope::BANDS + k).clamp(0.0, 2.0);
                let h = b.h * 0.5 * g;
                let r = R::new(b.x + 2.0, b.bottom() - h, b.w - 4.0, h);
                c.rect(r, if g < 0.01 { ink.warn } else { ink.on }, 0.75);
                if g < 0.01 {
                    c.rect(
                        R::new(b.x + 2.0, b.bottom() - 2.0, b.w - 4.0, 2.0),
                        ink.warn,
                        0.9,
                    );
                }
            }
        }
        M_FILM => {
            let strip = film_strip(sc);
            // Frames and sprocket holes run to the left.
            let frame_w = 74.0;
            let mut x = strip.x - phase * frame_w;
            while x < strip.right() {
                let x0 = x.max(strip.x);
                if x + frame_w > strip.x {
                    c.line(x0, strip.y + 39.0, x0, strip.y + 71.0, ink.on, 0.4, 1.0);
                    let w = (x + frame_w - 4.0).min(strip.right()) - (x0 + 4.0);
                    if w > 2.0 {
                        c.rect(
                            R::new(x0 + 4.0, strip.y + 41.0, w, 28.0),
                            ink.shade(0.22),
                            1.0,
                        );
                    }
                }
                x += frame_w;
            }
            let hole = frame_w / 4.0;
            let mut x = strip.x - (phase * frame_w) % hole;
            while x < strip.right() - 8.0 {
                if x >= strip.x {
                    c.rrect(R::new(x, strip.y + 5.0, 8.0, 8.0), 2.0, ink.bg, 1.0);
                    c.rrect(R::new(x, strip.y + 73.0, 8.0, 8.0), 2.0, ink.bg, 1.0);
                }
                x += hole;
            }
            // The variable-area soundtrack.
            draw_wave(c, film_lane(sc).shrink(1.0), &ink, shared);
        }
        M_VHS => {
            for (k, (x, y)) in reel_centres(sc).into_iter().enumerate() {
                let a = TAU * phase * if k == 0 { 1.0 } else { 1.4 };
                for j in 0..3 {
                    let b = a + j as f32 * TAU / 3.0;
                    let (s, co) = b.sin_cos();
                    c.line(
                        x + 9.0 * s,
                        y - 9.0 * co,
                        x + 20.0 * s,
                        y - 20.0 * co,
                        ink.bg,
                        0.9,
                        2.5,
                    );
                }
            }
            draw_wave(
                c,
                R::new(sc.x + 258.0, sc.y + 14.0, sc.w - 262.0, sc.h - 18.0),
                &ink,
                shared,
            );
        }
        _ => draw_wave(
            c,
            R::new(sc.x + 4.0, sc.y + 14.0, sc.w - 8.0, sc.h - 18.0),
            &ink,
            shared,
        ),
    }
    // The device: its grille glows with the level, the walkie's lamp.
    let dv = device(rect);
    let (cx, cy) = (dv.x + 84.0, dv.cy() + 2.0);
    let lvl = (slot(shared, scope::LEVEL) * 5.0).clamp(0.0, 1.0);
    if speaker != S_OFF && lvl > 0.02 {
        c.circle(cx, cy, 10.0 + 14.0 * lvl, ink.acc, 0.12 + 0.2 * lvl);
    }
    if speaker == S_WALKIE {
        let tx = slot(shared, scope::TX) > 0.5;
        c.circle(
            cx + 12.0,
            cy - 22.0,
            3.0,
            if tx { ink.warn } else { ink.dim },
            1.0,
        );
        caption(
            c,
            dv.x + 186.0,
            dv.y + 64.0,
            Align::Left,
            ink.on,
            0.8,
            if tx { "RX: OPEN" } else { "SQUELCH" },
        );
    }
    // The status line.
    let st = status(rect);
    let pct = |p| shared.get(p).round() as i32;
    let left = match medium {
        M_OFF => "NO MEDIUM".to_string(),
        m => format!(
            "{}  AGE {} %  DRIFT {} %  AMOUNT {} %",
            MEDIA[m].to_uppercase(),
            pct(AGE),
            pct(DRIFT),
            pct(AMOUNT)
        ),
    };
    caption(c, st.x, st.y + 2.0, Align::Left, ink.on, 0.8, &left);
    let bits = (shared.get(BITS) as usize).min(BIT_NAMES.len() - 1);
    let rate = shared.get(RATE);
    let samp = if bits == 0 && rate >= RATE_OFF - 1.0 {
        "SAMPLER OFF".to_string()
    } else {
        let b = if bits == 0 {
            "24".to_string()
        } else {
            BIT_NAMES[bits].to_string()
        };
        let r = if rate >= RATE_OFF - 1.0 {
            "FULL".to_string()
        } else {
            format!("{:.1} KHZ", rate / 1000.0)
        };
        format!("SAMPLER {b} BIT {r}")
    };
    caption(
        c,
        st.cx() - 20.0,
        st.y + 2.0,
        Align::Center,
        ink.on,
        0.8,
        &samp,
    );
    let ev = match slot(shared, scope::EVENT) as i32 {
        1 => "DROPOUT",
        2 => "STUTTER",
        3 => "STRETCH",
        _ => "",
    };
    let grid = GRIDS[(shared.get(GRID) as usize).min(GRIDS.len() - 1)].to_uppercase();
    let seed = SEEDS[(shared.get(SEED) as usize).min(SEEDS.len() - 1)];
    let right = format!("{ev}   GRID {grid}  SEED {seed}");
    caption(
        c,
        st.right(),
        st.y + 2.0,
        Align::Right,
        if ev.is_empty() { ink.on } else { ink.warn },
        0.85,
        &right,
    );
}

/// Hover help for the spot (x, y) relative to the display.
pub fn help(x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let px = rect.x + x;
    let py = rect.y + y;
    let medium = (shared.get(MEDIUM) as usize).min(MEDIA.len() - 1);
    let speaker = (shared.get(SPEAKER) as usize).min(SPEAKERS.len() - 1);
    let st = status(rect);
    if py >= st.y - 3.0 {
        let third = st.w / 3.0;
        let t = if px < st.x + third {
            "The medium and its settings"
        } else if px < st.x + 2.0 * third {
            "The sampler's bits and rate"
        } else {
            "The glitch now playing, grid and seed"
        };
        return Some(t.into());
    }
    if device(rect).grow(4.0).contains(px, py) {
        let t = match speaker {
            S_POCKET => "Pocket radio: crossover distortion",
            S_PHONE => "Telephone line: 3.4 kHz, mu-law, 8 kHz",
            S_INTERCOM => "Intercom: boxy wall unit, hard clip",
            S_MEGAPHONE => "Megaphone: horn peaks, driven hard",
            S_WALKIE => "Walkie: squelch tail when a phrase ends",
            S_TV => "Old TV: side speaker and cabinet boom",
            S_CABINET => "Valve radio cabinet: warm, soft drive",
            _ => "No speaker: choose one below",
        };
        return Some(t.into());
    }
    let sc = scene(rect);
    if !sc.grow(4.0).contains(px, py) {
        return Some("The medium and its playback device".into());
    }
    let t = match medium {
        M_VINYL => "Vinyl 33 rpm: warp, crackle, rumble",
        M_SHELLAC => "Shellac 78 rpm: horn, frying noise",
        M_AM => "AM radio: fading, static, whistle",
        M_SHORTWAVE => {
            if dial_rect(sc).contains(px, py) {
                "Tuning: Drift moves the mistuning"
            } else {
                "Shortwave: multipath, mistuned voice"
            }
        }
        M_CODEC => {
            if py < sc.y + 34.0 {
                "Packets: red ones were lost (Age)"
            } else {
                "Codec bands: empty ones were dropped"
            }
        }
        M_FILM => "Optical film track: flutter, clatter",
        M_VHS => "VHS linear track: hiss, head buzz",
        _ => "No medium: choose one below",
    };
    Some(t.into())
}
