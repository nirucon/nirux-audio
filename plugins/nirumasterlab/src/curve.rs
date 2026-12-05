//! The EQ curve on the Bands page: the album chain's static EQ (the tone
//! EQ with the macros' shelves, tilt and colour, as it plays now), and
//! listen chips for the EQ's and the dynamic EQ's bands.
use crate::detail::{solo_chip, ID_CURVE};
use crate::lab::widgets::clear_hits;
use crate::ui;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::blocks::tone_response_db;
use nirumasterlab_core::chain::{Profile, Settings, TrackTone};
use nirumasterlab_core::listen;
use nirumasterlab_core::params::*;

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
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|k| {
            let f = F_LO * (F_HI / F_LO).powf(k as f32 / n as f32);
            (fx(&p, f), dy(&p, response_db(&s, f)))
        })
        .collect();
    c.polyline(&pts, pal.lcd_on, 0.95, 1.6);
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

/// Changes when the curve or the chips would.
pub fn look(shared: &Shared) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for i in 0..COUNT {
        h ^= shared.get(i).to_bits() as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}
