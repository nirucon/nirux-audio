//! The displays: the spectrum in and out with the noise estimate, and
//! a read-out of what each module is doing.
use crate::denoise::BANDS;
use crate::engine::scope;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

pub const SPECTRUM: u32 = 0;
pub const STATUS: u32 = 1;

const TOP: f32 = 0.0;
const BOTTOM: f32 = -120.0;

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, text);
}

fn plot(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 18.0, rect.w - 40.0, rect.h - 36.0)
}

fn dy(p: &R, db: f32) -> f32 {
    let t = ((db - BOTTOM) / (TOP - BOTTOM)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * ((f / 20.0).ln() / 1000f32.ln()).clamp(0.0, 1.0)
}

pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    if id == SPECTRUM {
        let p = plot(rect);
        for db in [0.0f32, -30.0, -60.0, -90.0] {
            let y = dy(&p, db);
            c.line(p.x, y, p.right(), y, pal.lcd_dim, 0.4, 1.0);
            caption(
                c,
                p.right() + 4.0,
                y - 5.0,
                Align::Left,
                pal,
                0.55,
                &format!("{db:.0}"),
            );
        }
        for (f, t) in [
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1000.0, "1K"),
            (2000.0, "2K"),
            (5000.0, "5K"),
            (10000.0, "10K"),
        ] {
            let x = fx(&p, f);
            c.line(x, p.y, x, p.bottom(), pal.lcd_dim, 0.25, 1.0);
            caption(c, x, p.bottom() + 5.0, Align::Center, pal, 0.55, t);
        }
        caption(
            c,
            p.x,
            rect.y + 6.0,
            Align::Left,
            pal,
            0.8,
            "IN  OUT  NOISE",
        );
    } else {
        caption(
            c,
            rect.x + 8.0,
            rect.y + 6.0,
            Align::Left,
            pal,
            0.8,
            "REPAIR",
        );
    }
}

pub fn look(shared: &Shared) -> u64 {
    let mut h = 0u64;
    for i in [
        scope::FRAMES,
        scope::HUM,
        scope::CLICKS,
        scope::CLIPS,
        scope::STATE,
    ] {
        h = h.rotate_left(13) ^ slot(shared, i).to_bits() as u64;
    }
    h
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    if id == SPECTRUM {
        let p = plot(rect);
        let curve = |base: usize| -> Vec<(f32, f32)> {
            (0..BANDS)
                .map(|b| {
                    (
                        p.x + p.w * (b as f32 + 0.5) / BANDS as f32,
                        dy(&p, slot(shared, base + b)),
                    )
                })
                .collect()
        };
        let input = curve(scope::IN);
        let mut fill = input.clone();
        fill.push((p.right(), p.bottom()));
        fill.push((p.x, p.bottom()));
        c.polygon(&fill, pal.lcd_dim, 0.35);
        c.polyline(&curve(scope::NOISE), pal.warn, 0.8, 1.0);
        c.polyline(&curve(scope::OUT), pal.lcd_on, 0.95, 1.3);
        return;
    }
    let state = match slot(shared, scope::STATE) as i32 {
        2 => format!("LEARNING {:.1} S", slot(shared, scope::LEARNED_S)),
        1 => "LEARNED PROFILE".into(),
        _ => "FOLLOWS THE FLOOR".into(),
    };
    let hum = match slot(shared, scope::HUM) as i32 {
        50 => "50 HZ".to_string(),
        60 => "60 HZ".to_string(),
        _ => "NONE".to_string(),
    };
    let rows = [
        ("NOISE", state),
        ("CUT", format!("{:.1} DB", slot(shared, scope::CUT_DB))),
        ("HUM", hum),
        ("CLICKS", format!("{:.0}", slot(shared, scope::CLICKS))),
        ("CLIPS", format!("{:.0}", slot(shared, scope::CLIPS))),
        (
            "PLOSIVE",
            format!("{:.1} DB", slot(shared, scope::PLOSIVE_DB)),
        ),
    ];
    let mut y = rect.y + 24.0;
    for (name, v) in rows {
        caption(c, rect.x + 10.0, y, Align::Left, pal, 0.6, name);
        c.text(
            Face::Mono,
            10.0,
            rect.right() - 10.0,
            y + 10.0,
            Align::Right,
            pal.lcd_on,
            0.95,
            &v,
        );
        y += 30.0;
    }
}
