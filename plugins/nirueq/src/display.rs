//! The curve display: the combined EQ curve from the current settings in
//! front of the live output spectrum, on a log frequency and dB grid.
use crate::analyser::*;
use crate::design::*;
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use std::sync::OnceLock;
use std::time::Instant;

/// The curve's dB range (+-).
pub const RANGE_DB: f32 = 18.0;
/// The analyser's range: its top and bottom in dBFS.
pub const SPEC_TOP: f32 = -6.0;
pub const SPEC_BOTTOM: f32 = -96.0;
const F_LO: f32 = 20.0;
const F_HI: f32 = 20000.0;
/// Ballistics: rise quickly, fall like a meter.
const RISE_MS: f32 = 35.0;
const FALL_DB_PER_S: f32 = 30.0;

fn now() -> f32 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let e = EPOCH.get_or_init(Instant::now);
    (e.elapsed().as_secs_f64() % 3600.0) as f32
}

/// The plot area inside the display (room for labels at left and bottom).
pub fn plot_rect(rect: R) -> R {
    R::new(rect.x + 34.0, rect.y + 10.0, rect.w - 46.0, rect.h - 28.0)
}

fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * (f / F_LO).ln() / (F_HI / F_LO).ln()
}

fn fy(p: &R, db: f32) -> f32 {
    let t = (db.clamp(-RANGE_DB * 1.2, RANGE_DB * 1.2) / RANGE_DB) * 0.5;
    p.y + p.h * (0.5 - t)
}

fn sy(p: &R, db: f32) -> f32 {
    let t = ((db - SPEC_BOTTOM) / (SPEC_TOP - SPEC_BOTTOM)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

/// Advance the smoothed analyser bins (editor side) and return a hash of
/// everything the picture shows, quantised so idle means unchanged.
pub fn look(shared: &Shared) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for i in 0..PARAMS.len() {
        mix(shared.get(i).to_bits() as u64);
    }
    mix(shared.sample_rate.get().to_bits() as u64);
    let s = &shared.scope;
    if s.len() < SCOPE_LEN {
        return h;
    }
    let t = now();
    let last = s[SCOPE_TIME].get();
    let dt = (t - last).rem_euclid(3600.0).min(0.25);
    s[SCOPE_TIME].set(t);
    // No new analysis for a while (the host stopped or put us to sleep):
    // let the spectrum fall away.
    let count = s[SCOPE_COUNT].get();
    if count != s[SCOPE_SEEN].get() {
        s[SCOPE_SEEN].set(count);
        s[SCOPE_SEEN_AT].set(t);
    }
    let stale = (t - s[SCOPE_SEEN_AT].get()).rem_euclid(3600.0) > 0.4;
    let rise = 1.0 - (-dt * 1000.0 / RISE_MS).exp();
    for i in 0..BINS {
        let raw = if stale {
            FLOOR_DB
        } else {
            s[SCOPE_RAW + i].get()
        };
        let cur = s[SCOPE_SMOOTH + i].get();
        let cur = if cur == 0.0 { FLOOR_DB } else { cur };
        let next = if raw > cur {
            cur + (raw - cur) * rise
        } else {
            (cur - FALL_DB_PER_S * dt).max(raw)
        };
        let next = next.max(FLOOR_DB);
        s[SCOPE_SMOOTH + i].set(next);
        // Below the bottom of the picture nothing shows.
        let q = if next < SPEC_BOTTOM {
            -1
        } else {
            (next * 2.0).round() as i64
        };
        mix(q as u64);
    }
    h
}

fn values(shared: &Shared) -> Vec<f32> {
    (0..PARAMS.len()).map(|i| shared.get(i)).collect()
}

/// The still parts: the screen, the grid and its labels (drawn once).
pub fn draw_background(c: &mut Canvas, rect: R, pal: &Palette) {
    let p = plot_rect(rect);
    // Screen.
    c.rrect(rect, 5.0, Rgb::BLACK, 0.35);
    c.rrect(rect.shrink(1.0), 4.5, pal.lcd_bg, 1.0);
    // Everything on the screen is drawn in its lit colour at different
    // strengths, so the display reads like the LCD in every theme.
    let ink = pal.lcd_on;
    let grid = ink;
    let label = ink;
    // Frequency grid.
    let freqs = [
        (20.0, Some("20")),
        (30.0, None),
        (40.0, None),
        (50.0, Some("50")),
        (60.0, None),
        (70.0, None),
        (80.0, None),
        (90.0, None),
        (100.0, Some("100")),
        (200.0, Some("200")),
        (300.0, None),
        (400.0, None),
        (500.0, Some("500")),
        (600.0, None),
        (700.0, None),
        (800.0, None),
        (900.0, None),
        (1000.0, Some("1K")),
        (2000.0, Some("2K")),
        (3000.0, None),
        (4000.0, None),
        (5000.0, Some("5K")),
        (6000.0, None),
        (7000.0, None),
        (8000.0, None),
        (9000.0, None),
        (10000.0, Some("10K")),
        (20000.0, Some("20K")),
    ];
    for (f, name) in freqs {
        let x = fx(&p, f);
        let a = if name.is_some() { 0.16 } else { 0.07 };
        c.line(x, p.y, x, p.bottom(), grid, a, 1.0);
        if let Some(t) = name {
            let align = if f <= 20.0 {
                Align::Left
            } else if f >= 20000.0 {
                Align::Right
            } else {
                Align::Center
            };
            c.text(Face::Mono, 8.0, x, p.bottom() + 4.0, align, label, 0.6, t);
        }
    }
    // dB grid.
    for db in [-18.0f32, -12.0, -6.0, 0.0, 6.0, 12.0, 18.0] {
        let y = fy(&p, db);
        let zero = db == 0.0;
        c.line(
            p.x,
            y,
            p.right(),
            y,
            grid,
            if zero { 0.4 } else { 0.12 },
            1.0,
        );
        let t = if zero {
            "0".to_string()
        } else {
            format!("{db:+.0}")
        };
        c.text(
            Face::Mono,
            8.0,
            p.x - 6.0,
            y - 5.0,
            Align::Right,
            label,
            0.6,
            &t,
        );
    }
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let v = values(shared);
    let sr = shared.sample_rate.get().max(8000.0);
    let p = plot_rect(rect);
    let ink = pal.lcd_on;
    let line = ink.mix(Rgb::WHITE, 0.18);
    // The spectrum, behind the curve.
    let s = &shared.scope;
    if s.len() >= SCOPE_LEN {
        let mut pts = Vec::with_capacity(BINS + 4);
        pts.push((p.x, p.bottom()));
        let mut any = false;
        for i in 0..BINS {
            let db = s[SCOPE_SMOOTH + i].get();
            if db > SPEC_BOTTOM {
                any = true;
            }
            let x = fx(&p, bin_freq(i)).clamp(p.x, p.right());
            pts.push((x, sy(&p, db)));
        }
        pts.push((p.right(), pts[pts.len() - 1].1));
        pts.push((p.right(), p.bottom()));
        if any {
            c.polygon(&pts, ink, 0.12);
            c.polyline(&pts[1..pts.len() - 1], ink, 0.35, 1.0);
        }
    }
    // The curve.
    let settings = Settings::from_values(&v);
    let coefs = design(&settings, sr);
    let n = 220;
    let mut curve = Vec::with_capacity(n + 2);
    for k in 0..=n {
        let f = F_LO * (F_HI / F_LO).powf(k as f32 / n as f32);
        let db = if f < sr * 0.5 {
            response_db(&coefs, sr, f)
        } else {
            -60.0
        };
        curve.push((fx(&p, f), fy(&p, db)));
    }
    let y0 = fy(&p, 0.0);
    let mut fill = Vec::with_capacity(curve.len() + 2);
    fill.push((p.x, y0));
    fill.extend_from_slice(&curve);
    fill.push((p.right(), y0));
    c.polygon(&fill, ink, 0.12);
    c.polyline(&curve, ink, 0.18, 5.0);
    c.polyline(&curve, line, 1.0, 2.0);
    // Band handles.
    let mut handle = |f: f32, db: f32, on: bool| {
        let (x, y) = (fx(&p, f), fy(&p, db));
        c.circle(x, y, 4.0, pal.lcd_bg, 1.0);
        c.ring(x, y, 4.0, line, if on { 1.0 } else { 0.4 }, 1.5);
    };
    if settings.lowcut_order > 0 {
        handle(
            settings.lowcut_freq,
            response_db(&coefs, sr, settings.lowcut_freq),
            true,
        );
    }
    let low = settings.low_boost > 0.0 || settings.low_atten > 0.0;
    handle(
        settings.low_freq,
        response_db(&coefs, sr, settings.low_freq),
        low,
    );
    handle(settings.lm_freq, settings.lm_gain, settings.lm_gain != 0.0);
    handle(settings.hm_freq, settings.hm_gain, settings.hm_gain != 0.0);
    let hf = settings.high_freq;
    handle(hf, response_db(&coefs, sr, hf), settings.high_gain != 0.0);
    if settings.highcut_order > 0 {
        let f = settings.highcut_freq.min(F_HI);
        handle(f, response_db(&coefs, sr, f), true);
    }
    // Status at the top right: the stereo mode and auto gain.
    let mut status = String::new();
    match v[STEREO].round() as usize {
        1 => status.push_str("MID ONLY"),
        2 => status.push_str("SIDE ONLY"),
        _ => {}
    }
    if v[AUTO_GAIN] >= 0.5 {
        let g = auto_gain(&coefs, &auto_table(sr));
        if !status.is_empty() {
            status.push_str("   ");
        }
        status.push_str(&format!("AUTO {:+.1} DB", 20.0 * g.log10()));
    }
    if !status.is_empty() {
        c.text(
            Face::Mono,
            8.5,
            p.right() - 4.0,
            p.y + 3.0,
            Align::Right,
            ink,
            0.9,
            &status,
        );
    }
}
