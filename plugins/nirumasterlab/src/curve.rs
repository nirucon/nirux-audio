//! The EQ curve on the Bands page: the album chain's static EQ (the tone
//! EQ with the macros' shelves, tilt and colour, as it plays now; the mid
//! and the side apart when the M/S EQ is on), the dynamic EQ's cuts live
//! as shaded dips, and listen chips for the EQ's and the dynamic EQ's
//! bands.
use crate::detail::{solo_chip, ID_CURVE};
use crate::lab::widgets::clear_hits;
use crate::ui;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::blocks::{ms_response_db, tone_response_db};
use nirumasterlab_core::chain::{Profile, Settings, TrackTone};
use nirumasterlab_core::params::*;
use nirumasterlab_core::solo as listen;

/// The curve's range (dB each way).
pub const RANGE_DB: f32 = 12.0;
const F_LO: f32 = 20.0;
const F_HI: f32 = 20000.0;

/// The plot inside the display.
pub fn plot_rect(r: R) -> R {
    R::new(r.x + 34.0, r.y + 30.0, r.w - 46.0, r.h - 48.0)
}

pub fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * ((f / F_LO).ln() / (F_HI / F_LO).ln())
}

pub fn dy(p: &R, db: f32) -> f32 {
    let t = (db / RANGE_DB).clamp(-1.0, 1.0);
    p.cy() - t * p.h * 0.5
}

/// The values the album chain plays with now.
pub fn values(shared: &Shared) -> Vec<f32> {
    (0..COUNT).map(|i| shared.get(i)).collect()
}

/// The settings of the album chain (no track tone, no automatic level).
pub fn settings(shared: &Shared) -> Settings {
    Settings::new(
        &values(shared),
        Profile::Master,
        &TrackTone::default(),
        0.0,
        0.0,
    )
}

/// The static EQ's response in dB at `f` (48 kHz design).
pub fn response_db(s: &Settings, f: f32) -> f32 {
    tone_response_db(&s.tone, 48000.0, f)
}

pub fn background(c: &mut Canvas, rect: R, pal: &Palette) {
    ui::glass(c, rect, pal);
    let ink = pal.lcd_on;
    c.text_spaced(
        Face::Sans,
        7.5,
        rect.x + 12.0,
        rect.y + 10.0,
        Align::Left,
        ink,
        0.75,
        "EQ CURVE (THE ALBUM CHAIN)",
        0.6,
    );
    let p = plot_rect(rect);
    c.rrect_stroke(p, 2.0, ink, 0.18, 1.0);
    for db in [-12.0f32, -6.0, 0.0, 6.0, 12.0] {
        let y = dy(&p, db);
        c.line(
            p.x,
            y,
            p.right(),
            y,
            ink,
            if db == 0.0 { 0.2 } else { 0.07 },
            1.0,
        );
        c.text(
            Face::Mono,
            7.0,
            p.x - 4.0,
            y - 5.0,
            Align::Right,
            ink,
            0.45,
            &format!("{db:+.0}"),
        );
    }
    for (f, t) in [
        (50.0, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (5000.0, "5k"),
        (10000.0, "10k"),
    ] {
        let x = fx(&p, f);
        c.line(x, p.y, x, p.bottom(), ink, 0.07, 1.0);
        c.text(
            Face::Mono,
            7.0,
            x,
            p.bottom() + 3.0,
            Align::Center,
            ink,
            0.45,
            t,
        );
    }
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_CURVE);
    let p = plot_rect(rect);
    let s = settings(shared);
    let n = 160;
    let freqs: Vec<f32> = (0..=n)
        .map(|k| F_LO * (F_HI / F_LO).powf(k as f32 / n as f32))
        .collect();
    let line = |c: &mut Canvas, db: &dyn Fn(f32) -> f32, a: f32, w: f32| {
        let pts: Vec<(f32, f32)> = freqs.iter().map(|f| (fx(&p, *f), dy(&p, db(*f)))).collect();
        c.polyline(&pts, pal.lcd_on, a, w);
    };
    if s.ms.on {
        // The mid and the side apart (the stereo EQ is in both).
        line(c, &|f| mid_db(&s, f), 0.95, 1.6);
        line(c, &|f| side_db(&s, f), 0.5, 1.2);
        legend(c, p, pal, &[("MID", 0.95), ("SIDE", 0.5)]);
    } else {
        line(c, &|f| response_db(&s, f), 0.95, 1.6);
    }
    // The dynamic EQ working now: its cuts at their frequencies.
    dynamic(c, &p, shared, &s, pal);
    // Listen chips.
    let chips = [
        listen::EQ_LOW,
        listen::EQ_MID,
        listen::EQ_HIGH,
        listen::MUD,
        listen::HARSH,
        listen::ESS,
    ];
    let w = 56.0;
    let mut x = rect.right() - 12.0 - chips.len() as f32 * (w + 4.0);
    c.text_spaced(
        Face::Sans,
        7.5,
        x - 8.0,
        rect.y + 10.0,
        Align::Right,
        pal.lcd_on,
        0.75,
        "LISTEN",
        0.6,
    );
    for code in chips {
        solo_chip(
            c,
            ID_CURVE,
            R::new(x, rect.y + 6.0, w, 18.0),
            pal,
            shared,
            code,
        );
        x += w + 4.0;
    }
}

/// The mid's response (the stereo EQ and the M/S EQ's mid).
pub fn mid_db(s: &Settings, f: f32) -> f32 {
    response_db(s, f) + ms_response_db(&s.ms.mid, 0.0, 48000.0, f)
}

/// The side's response (the stereo EQ and the M/S EQ's side with its cut).
pub fn side_db(s: &Settings, f: f32) -> f32 {
    response_db(s, f) + ms_response_db(&s.ms.side, s.ms.side_cut, 48000.0, f)
}

fn legend(c: &mut Canvas, p: R, pal: &Palette, items: &[(&str, f32)]) {
    let mut x = p.x + 8.0;
    for (name, a) in items {
        c.line(x, p.y + 10.0, x + 16.0, p.y + 10.0, pal.lcd_on, *a, 1.6);
        c.text(
            Face::Sans,
            7.5,
            x + 20.0,
            p.y + 5.0,
            Align::Left,
            pal.lcd_on,
            0.8,
            name,
        );
        x += 64.0;
    }
}

/// The dynamic EQ's cuts as they are now (the meters' reduction), drawn
/// as shaded dips: mud and harshness as bells, the de-esser as a shelf.
fn dynamic(c: &mut Canvas, p: &R, shared: &Shared, s: &Settings, pal: &Palette) {
    let gr = [
        ui::slot(shared, ui::scope::GR),
        ui::slot(shared, ui::scope::GR + 1),
        ui::slot(shared, ui::scope::GR + 2),
    ];
    let d = &s.dynamics;
    let f0 = [d.mud_freq, d.res_freq, d.deess_freq * 0.85];
    let base = |f: f32| {
        if s.ms.on {
            mid_db(s, f)
        } else {
            response_db(s, f)
        }
    };
    for k in 0..3 {
        let g = gr[k].clamp(0.0, RANGE_DB);
        if g < 0.05 {
            continue;
        }
        let n = 48;
        let (lo, hi) = if k == 2 {
            (f0[k] * 0.5, F_HI)
        } else {
            (f0[k] / 2.5, f0[k] * 2.5)
        };
        let mut top = Vec::with_capacity(n + 1);
        let mut bottom = Vec::with_capacity(n + 1);
        for j in 0..=n {
            let f = lo * (hi / lo).powf(j as f32 / n as f32);
            let w = if k == 2 {
                // A shelf: full from the frequency up.
                (((f / f0[k]).ln() * 2.0).tanh() * 0.5 + 0.5).clamp(0.0, 1.0)
            } else {
                let o = (f / f0[k]).log2();
                (-o * o * 2.0).exp()
            };
            let b = base(f);
            top.push((fx(p, f), dy(p, b)));
            bottom.push((fx(p, f), dy(p, b - g * w)));
        }
        bottom.reverse();
        top.extend(bottom);
        c.polygon(&top, pal.led, 0.35);
    }
}

/// Changes when the curve or the chips would.
pub fn look(shared: &Shared) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for i in 0..COUNT {
        h ^= shared.get(i).to_bits() as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    // The dynamic EQ's reduction (rounded, so it redraws as it moves).
    for k in 0..3 {
        let g = (ui::slot(shared, ui::scope::GR + k) * 10.0).round() as i64 as u64;
        h ^= g << (k * 12);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}
