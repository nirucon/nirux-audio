//! The space display: the decay of the low, mid and high bands drawn from
//! the parameters, the early reflections, and a live history of the wet
//! level written by the audio thread.
use crate::params::*;
use crate::reverb::{HIST, HOP_SECONDS, SCOPE_COUNT, SCOPE_DUCK};
use crate::spaces::{self, TABLE};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;

/// The dB range of the decay plot.
const FLOOR_DB: f32 = 72.0;

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(17)
}

/// Changes only when the picture changes.
pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let q = |i: usize, step: f32| (shared.get(i) / step).round() as i64 as u64;
    if id == LIVE_VIEW {
        if let Some(c) = shared.scope.get(SCOPE_COUNT) {
            h = mix(h, c.get() as u64);
        }
        h = mix(h, q(DUCKING, 100.0));
        if shared.get(DUCKING) > 0.0 {
            if let Some(d) = shared.scope.get(SCOPE_DUCK) {
                h = mix(h, (d.get() * 2.0).round() as u64);
            }
        }
        return h;
    }
    for (i, step) in [
        (SPACE, 1.0),
        (DECAY, 10.0),
        (SIZE, 0.5),
        (PREDELAY, 1.0),
        (LOW_DECAY, 1.0),
        (HIGH_DECAY, 1.0),
        (EARLY, 1.0),
        (FREEZE, 1.0),
        (PITCH, 1.0),
        (PITCH_AMOUNT, 1.0),
        (SWELL, 5.0),
    ] {
        h = mix(h, q(i, step));
    }
    h
}

fn seconds(t: f32) -> String {
    if t >= 10.0 {
        format!("{t:.0} S")
    } else if t >= 1.0 {
        format!("{t:.1} S")
    } else {
        format!("{:.0} MS", t * 1000.0)
    }
}

/// A round end for the time axis.
fn nice(t: f32) -> f32 {
    for s in [
        0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 10.0, 15.0, 20.0, 30.0, 45.0, 60.0, 90.0, 120.0,
    ] {
        if t <= s {
            return s;
        }
    }
    180.0
}

/// Display ids: the decay picture and the live wet level.
pub const DECAY_VIEW: u32 = 0;
pub const LIVE_VIEW: u32 = 1;

/// Where everything sits inside a display.
struct Layout {
    glass: R,
    title_y: f32,
    plot: R,
}

fn layout(id: u32, rect: R) -> Layout {
    let glass = rect.shrink(3.0);
    let plot = if id == LIVE_VIEW {
        R::new(
            glass.x + 10.0,
            glass.y + 24.0,
            glass.w - 20.0,
            glass.h - 42.0,
        )
    } else {
        R::new(
            glass.x + 28.0,
            glass.y + 24.0,
            glass.w - 40.0,
            glass.h - 42.0,
        )
    };
    Layout {
        glass,
        title_y: glass.y + 7.0,
        plot,
    }
}

fn faint(pal: &Palette) -> Rgb {
    pal.lcd_bg.mix(pal.lcd_on, 0.45)
}

/// The screen, its grids and fixed labels (drawn once into the faceplate).
pub fn draw_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    let g = layout(id, rect);
    let grid = pal.lcd_dim;
    let faint = faint(pal);
    c.rrect(rect, 4.0, pal.inset, 1.0);
    c.rrect(g.glass, 3.0, pal.lcd_bg, 1.0);
    let plot = g.plot;
    if id == LIVE_VIEW {
        c.retro(plot.x, g.title_y, 1.0, faint, None, "WET LEVEL");
        for db in [0.0, -24.0, -48.0] {
            let y = plot.y + plot.h * (-db / FLOOR_DB);
            c.line(plot.x, y, plot.right(), y, grid, 1.0, 1.0);
        }
        c.text(
            Face::Mono,
            7.0,
            plot.x,
            plot.bottom() + 3.0,
            Align::Left,
            faint,
            1.0,
            &format!("-{:.0} s", HIST as f32 * HOP_SECONDS),
        );
        return;
    }
    for db in [0.0, -24.0, -48.0, -72.0] {
        let y = plot.y + plot.h * (-db / FLOOR_DB);
        c.line(plot.x, y, plot.right(), y, grid, 1.0, 1.0);
        c.text(
            Face::Mono,
            7.0,
            plot.x - 4.0,
            y - 4.5,
            Align::Right,
            faint,
            1.0,
            &format!("{}", db as i32),
        );
    }
    for k in 1..=4 {
        let x = plot.x + plot.w * k as f32 / 4.0;
        c.line(x, plot.y, x, plot.bottom(), grid, 0.7, 1.0);
    }
}

/// What moves: the curves, the reflections, the read-outs and the history.
pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    if id == LIVE_VIEW {
        draw_live(c, rect, shared, pal);
        return;
    }
    let v = |i: usize| shared.get(i);
    let Layout {
        title_y,
        plot,
        glass,
    } = layout(id, rect);
    let on = pal.lcd_on;
    let low_c = pal.warn.mix(on, 0.25);
    let high_c = on.mix(Rgb::WHITE, 0.55);
    let faint = faint(pal);

    let space = &TABLE[(v(SPACE) as usize).min(TABLE.len() - 1)];
    let frozen = v(FREEZE) >= 0.5;
    let rt = v(DECAY) / 1000.0;
    let rts = [rt * v(LOW_DECAY) / 100.0, rt, rt * v(HIGH_DECAY) / 100.0];
    let pre = v(PREDELAY) / 1000.0;
    let swell = v(SWELL) / 1000.0;
    let scale = spaces::size_scale(v(SIZE));

    let name = space.name.to_uppercase();
    c.retro(glass.x + 9.0, title_y, 1.3, on, None, &name);
    let rt_text = if frozen {
        "FROZEN".to_string()
    } else {
        format!("RT60 {}", seconds(rt))
    };
    let col = if frozen { pal.warn } else { on };
    let name_w = 8.0 * 1.3 * (name.chars().count() as f32 + 1.5);
    c.retro(glass.x + 9.0 + name_w, title_y, 1.3, col, None, &rt_text);
    let pre_text = format!("PRE {:.0} MS", v(PREDELAY));
    let pre_w = 8.0 * pre_text.chars().count() as f32;
    c.retro(
        glass.right() - 10.0 - pre_w,
        title_y + 1.5,
        1.0,
        faint,
        None,
        &pre_text,
    );

    // Time runs across on a square-root scale so the early reflections and
    // long tails both have room; dB runs down.
    let slow = rts.iter().cloned().fold(0.0, f32::max);
    let span = nice(if frozen {
        (pre + swell + rt).max(2.0)
    } else {
        (pre + swell + slow * FLOOR_DB / 60.0) * 1.05
    });
    let tx = |t: f32| plot.x + plot.w * (t / span).clamp(0.0, 1.0).sqrt();
    let dy = |db: f32| plot.y + plot.h * (-db / FLOOR_DB).clamp(0.0, 1.0);
    for (t, align) in [
        (span / 16.0, Align::Center),
        (span / 4.0, Align::Center),
        (span, Align::Right),
    ] {
        c.text(
            Face::Mono,
            7.0,
            tx(t),
            plot.bottom() + 3.0,
            align,
            faint,
            1.0,
            &seconds(t).to_lowercase(),
        );
    }

    // Early reflections as spikes after the pre-delay.
    let early = v(EARLY) / 100.0;
    if early > 0.0 {
        for ch in 0..2 {
            let t = spaces::taps(space, ch);
            for k in 0..t.n {
                let time = pre + t.ms[k] * scale / 1000.0;
                let g = t.gain[k].abs() * early.sqrt() * 1.4;
                let db = (20.0 * g.max(1e-4).log10()).clamp(-FLOOR_DB, 0.0) - 6.0;
                let x = tx(time);
                c.line(x, plot.bottom(), x, dy(db), on, 0.5, 1.0);
            }
        }
    }

    // The decay of each band (a straight line in dB over linear time,
    // curved by the square-root axis), ending where it reaches the floor.
    let onset = pre + spaces::spread(space.line_ms, 0.5) * scale / 1000.0;
    let curve = |rt: f32| -> Vec<(f32, f32)> {
        const STEPS: usize = 40;
        let mut pts = Vec::with_capacity(STEPS + 1);
        for k in 0..=STEPS {
            let t = onset + (span - onset).max(0.0) * k as f32 / STEPS as f32;
            // With Swell the tail rises first, then decays from its peak.
            let db = if swell > 0.0 && t < onset + swell {
                -36.0 * (1.0 - (t - onset) / swell)
            } else if frozen {
                -12.0
            } else {
                -60.0 * (t - onset - swell) / rt.max(0.05)
            };
            pts.push((tx(t), dy(db)));
            if db <= -FLOOR_DB {
                break;
            }
        }
        pts
    };
    let mid = curve(rts[1]);
    let mut fill = mid.clone();
    let end_x = mid.last().map(|p| p.0).unwrap_or(plot.right());
    fill.push((end_x, plot.bottom()));
    fill.push((mid[0].0, plot.bottom()));
    c.polygon(&fill, on, 0.10);
    // Low as a broad soft band, high thin and pale, mid bold.
    c.polyline(&curve(rts[0]), low_c, 0.5, 3.2);
    c.polyline(&curve(rts[2]), high_c, 1.0, 1.2);
    c.polyline(&mid, on, 1.0, 2.0);
    // Legend (on a patch of glass, top right of the plot).
    let lw = 132.0;
    let lr = R::new(plot.right() - lw - 2.0, plot.y + 3.0, lw, 11.0);
    c.rect(lr, pal.lcd_bg, 0.85);
    let mut lx = lr.x + 4.0;
    for (label, col, a, h) in [
        ("LOW", low_c, 0.5, 3.0),
        ("MID", on, 1.0, 2.0),
        ("HIGH", high_c, 1.0, 1.2),
    ] {
        c.rect(R::new(lx, lr.y + 6.0 - h * 0.5, 8.0, h), col, a);
        c.text(
            Face::Mono,
            7.0,
            lx + 11.0,
            lr.y + 1.0,
            Align::Left,
            col,
            1.0,
            label,
        );
        lx += 43.0;
    }
    let pitch = v(PITCH) as usize;
    if pitch > 0 && v(PITCH_AMOUNT) > 0.0 {
        let p = format!("PITCH {} {:.0}%", PITCHES[pitch.min(3)], v(PITCH_AMOUNT));
        let pr = R::new(lr.x, lr.bottom() + 1.0, lw, 11.0);
        c.rect(pr, pal.lcd_bg, 0.85);
        c.text(
            Face::Mono,
            7.0,
            pr.right() - 2.0,
            pr.y + 1.0,
            Align::Right,
            on,
            1.0,
            &p.to_uppercase(),
        );
    }
    if swell > 0.0 {
        let rows = if pitch > 0 && v(PITCH_AMOUNT) > 0.0 {
            2.0
        } else {
            1.0
        };
        let sr = R::new(lr.x, lr.bottom() + 1.0 + 12.0 * (rows - 1.0), lw, 11.0);
        c.rect(sr, pal.lcd_bg, 0.85);
        c.text(
            Face::Mono,
            7.0,
            sr.right() - 2.0,
            sr.y + 1.0,
            Align::Right,
            on,
            1.0,
            &format!("SWELL {}", seconds(swell)),
        );
    }
}

/// The live wet level: one stepped shape, oldest on the left.
fn draw_live(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let live = layout(LIVE_VIEW, rect).plot;
    let v = |i: usize| shared.get(i);
    let on = pal.lcd_on;
    let faint = faint(pal);
    let count = shared
        .scope
        .get(SCOPE_COUNT)
        .map(|c| c.get())
        .unwrap_or(0.0) as usize;
    let bw = live.w / HIST as f32;
    let mut shape = Vec::with_capacity(2 * HIST + 2);
    shape.push((live.x, live.bottom()));
    for k in 0..HIST {
        let slot = (count + k) % HIST;
        let lv = shared.scope.get(slot).map(|s| s.get()).unwrap_or(0.0);
        let y = live.bottom() - live.h * lv.clamp(0.0, 1.0);
        let x = live.x + k as f32 * bw;
        shape.push((x, y));
        shape.push((x + bw, y));
    }
    shape.push((live.right(), live.bottom()));
    c.polygon(&shape, on, 0.7);
    let duck = shared.scope.get(SCOPE_DUCK).map(|d| d.get()).unwrap_or(0.0);
    let right_text = if v(DUCKING) > 0.0 {
        format!("DUCK -{duck:.0} DB")
    } else {
        "NOW".to_string()
    };
    c.text(
        Face::Mono,
        7.0,
        live.right(),
        live.bottom() + 3.0,
        Align::Right,
        if v(DUCKING) > 0.0 && duck > 0.5 {
            pal.warn
        } else {
            faint
        },
        1.0,
        &right_text,
    );
}
