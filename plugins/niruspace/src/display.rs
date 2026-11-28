//! The two screens: the impulse response as it plays (its waveform and
//! energy decay with the shaping applied, after the pre-delay) and the
//! capture tool (settings, the level warning, the countdown and progress).
use crate::engine::*;
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;

pub const IR_VIEW: u32 = 0;
pub const CAPTURE_VIEW: u32 = 1;

/// The dB range of the plot.
const FLOOR_DB: f32 = 72.0;

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(17)
}

/// Changes only when the picture changes.
pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let sc = |i: usize| shared.scope[i].get();
    if id == CAPTURE_VIEW {
        h = mix(h, sc(S_CAP) as u64);
        h = mix(h, sc(S_COUNT) as u64);
        h = mix(h, (sc(S_PROG) * 200.0) as u64);
        h = mix(h, (sc(S_PEAK) + 200.0) as u64);
        for w in [D_SWEEP, D_LEVEL, D_TAIL] {
            h = mix(h, shared.data_get(w) as u64);
        }
        return h;
    }
    h = mix(h, sc(S_GEN) as u64);
    h = mix(h, shared.get(PREDELAY).round() as u64);
    h = mix(h, shared.get(SPACE) as u64);
    h
}

fn faint(pal: &Palette) -> Rgb {
    pal.lcd_bg.mix(pal.lcd_on, 0.45)
}

fn plot_of(rect: R) -> (R, R) {
    let glass = rect.shrink(3.0);
    let plot = R::new(
        glass.x + 28.0,
        glass.y + 26.0,
        glass.w - 40.0,
        glass.h - 44.0,
    );
    (glass, plot)
}

/// Screens and grids (drawn once into the faceplate).
pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.inset, 1.0);
    c.rrect(rect.shrink(3.0), 3.0, pal.lcd_bg, 1.0);
    if id != IR_VIEW {
        return;
    }
    let (_, plot) = plot_of(rect);
    let faint = faint(pal);
    for db in [0.0f32, -24.0, -48.0, -72.0] {
        let y = plot.y + plot.h * (-db / FLOOR_DB);
        c.line(plot.x, y, plot.right(), y, pal.lcd_dim, 1.0, 1.0);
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
}

fn seconds(t: f32) -> String {
    if t >= 10.0 {
        format!("{t:.0} s")
    } else if t >= 1.0 {
        format!("{t:.1} s")
    } else {
        format!("{:.0} ms", t * 1000.0)
    }
}

/// A round end for the time axis.
fn nice(t: f32) -> f32 {
    for s in [
        0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 15.0, 20.0, 25.0,
    ] {
        if t <= s {
            return s;
        }
    }
    30.0
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    if id == CAPTURE_VIEW {
        draw_capture(c, rect, shared, pal);
    } else {
        draw_ir(c, rect, shared, pal);
    }
}

/// The name shown for the response playing now.
fn source_name(shared: &Shared) -> String {
    let space = shared.get(SPACE) as usize;
    if space > 0 {
        return SPACES[space.min(SPACES.len() - 1)].to_uppercase();
    }
    let path = shared.string(0);
    let name = std::path::Path::new(&path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_uppercase())
        .unwrap_or_default();
    if name.chars().count() > 26 {
        let s: String = name.chars().take(25).collect();
        format!("{s}.")
    } else {
        name
    }
}

fn draw_ir(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let (glass, plot) = plot_of(rect);
    let sc = |i: usize| shared.scope[i].get();
    let on = pal.lcd_on;
    let faint = faint(pal);
    let len = sc(S_LEN);
    let pre = shared.get(PREDELAY) / 1000.0;
    let ty = glass.y + 8.0;
    let name = source_name(shared);
    if len <= 0.0 {
        let msg = match sc(S_SRC) as i32 {
            3 => "THE FILE COULD NOT BE READ",
            _ if shared.get(SPACE) == 0.0 => "NO FILE: PICK ONE OR A BUILT-IN SPACE",
            _ => "PREPARING",
        };
        c.retro(
            glass.x + 9.0,
            ty,
            1.0,
            on,
            None,
            if name.is_empty() { "FILE" } else { &name },
        );
        c.text(
            Face::Mono,
            8.0,
            plot.cx(),
            plot.cy() - 5.0,
            Align::Center,
            on,
            0.9,
            msg,
        );
        return;
    }
    let w = c.retro(glass.x + 9.0, ty, 1.2, on, None, &name);
    let chans = match sc(S_CH) as i32 {
        1 => "MONO",
        3 => "MONO SPREAD",
        4 => "TRUE STEREO",
        _ => "STEREO",
    };
    let rate = sc(S_RATE);
    let rate_text = if rate > 0.0 {
        format!("  {:.1} KHZ", rate / 1000.0).replace(".0 ", " ")
    } else {
        String::new()
    };
    c.text(
        Face::Mono,
        8.0,
        glass.x + 18.0 + w,
        ty - 0.5,
        Align::Left,
        faint,
        1.0,
        &format!("{chans}{rate_text}"),
    );
    c.text(
        Face::Mono,
        8.0,
        glass.right() - 9.0,
        ty - 0.5,
        Align::Right,
        on,
        1.0,
        &format!(
            "LENGTH {}  RT60 {}",
            seconds(len).to_uppercase(),
            seconds(sc(S_RT)).to_uppercase()
        ),
    );

    let span = nice((pre + len) * 1.02);
    let tx = |t: f32| plot.x + plot.w * (t / span).clamp(0.0, 1.0);
    let dy = |db: f32| plot.y + plot.h * (-db / FLOOR_DB).clamp(0.0, 1.0);
    for k in 0..=4 {
        let t = span * k as f32 / 4.0;
        let align = match k {
            0 => Align::Left,
            4 => Align::Right,
            _ => Align::Center,
        };
        c.text(
            Face::Mono,
            7.0,
            tx(t),
            plot.bottom() + 4.0,
            align,
            faint,
            1.0,
            &seconds(t),
        );
        if k > 0 && k < 4 {
            c.line(tx(t), plot.y, tx(t), plot.bottom(), pal.lcd_dim, 0.6, 1.0);
        }
    }
    // The waveform as a level over time, from the floor up.
    let mut fill = Vec::with_capacity(BINS * 2 + 2);
    let x0 = tx(pre);
    fill.push((x0, plot.bottom()));
    for k in 0..BINS {
        let t0 = pre + len * k as f32 / BINS as f32;
        let t1 = pre + len * (k + 1) as f32 / BINS as f32;
        let y = dy(sc(S_WAVE + k));
        fill.push((tx(t0), y));
        fill.push((tx(t1), y));
    }
    fill.push((tx(pre + len), plot.bottom()));
    c.polygon(&fill, on, 0.28);
    // The energy decay curve on top.
    let mut edc = Vec::with_capacity(BINS + 1);
    for k in 0..BINS {
        let t = pre + len * k as f32 / BINS as f32;
        let db = sc(S_EDC + k);
        edc.push((tx(t), dy(db)));
        if db <= -FLOOR_DB {
            break;
        }
    }
    if edc.len() > 1 {
        c.polyline(&edc, on, 1.0, 2.0);
    }
    if pre > 0.0005 {
        c.line(x0, plot.y, x0, plot.bottom(), pal.warn, 0.8, 1.0);
    }
    // Legend.
    let lr = R::new(plot.right() - 118.0, plot.y + 3.0, 116.0, 11.0);
    c.rect(lr, pal.lcd_bg, 0.85);
    c.rect(R::new(lr.x + 4.0, lr.y + 2.0, 8.0, 7.0), on, 0.35);
    c.text(
        Face::Mono,
        7.0,
        lr.x + 15.0,
        lr.y + 1.0,
        Align::Left,
        on,
        1.0,
        "LEVEL",
    );
    c.rect(R::new(lr.x + 56.0, lr.y + 5.0, 8.0, 2.0), on, 1.0);
    c.text(
        Face::Mono,
        7.0,
        lr.x + 67.0,
        lr.y + 1.0,
        Align::Left,
        on,
        1.0,
        "DECAY",
    );
}

/// What a click on the capture screen does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Sweep,
    Level,
    Tail,
    Arm,
    SaveSweep,
    Start,
    Cancel,
    Back,
}

/// The capture screen's buttons for the current state, relative to the
/// screen's top left (`w`, `h` its size).
pub fn buttons(w: f32, state: f32, shared: &Shared) -> Vec<(R, String, Act)> {
    let pad = 9.0;
    let inner = w - 2.0 * pad;
    let st = state as i32;
    match st {
        1 => {
            let bw = (inner - 8.0) / 2.0;
            vec![
                (R::new(pad, 66.0, bw, 22.0), "START".into(), Act::Start),
                (
                    R::new(pad + bw + 8.0, 66.0, bw, 22.0),
                    "CANCEL".into(),
                    Act::Back,
                ),
            ]
        }
        2..=4 => vec![(
            R::new(pad + inner * 0.25, 70.0, inner * 0.5, 20.0),
            "CANCEL".into(),
            Act::Cancel,
        )],
        5 => Vec::new(),
        _ => {
            let bw = (inner - 12.0) / 3.0;
            let row = 24.0;
            let cap = (inner - 8.0) * 0.55;
            vec![
                (
                    R::new(pad, row, bw, 18.0),
                    format!("SWEEP {} S", sweep_seconds(shared)),
                    Act::Sweep,
                ),
                (
                    R::new(pad + bw + 6.0, row, bw, 18.0),
                    format!("LEVEL -{} DB", sweep_level(shared)),
                    Act::Level,
                ),
                (
                    R::new(pad + 2.0 * (bw + 6.0), row, bw, 18.0),
                    format!("TAIL {} S", tail_seconds(shared)),
                    Act::Tail,
                ),
                (R::new(pad, 48.0, cap, 22.0), "CAPTURE".into(), Act::Arm),
                (
                    R::new(pad + cap + 8.0, 48.0, inner - cap - 8.0, 22.0),
                    "SAVE SWEEP".into(),
                    Act::SaveSweep,
                ),
            ]
        }
    }
}

/// A click on a capture button.
pub fn act(a: Act, shared: &Shared) {
    let sc = &shared.scope;
    match a {
        Act::Sweep => cycle(shared, D_SWEEP, &SWEEP_CHOICES),
        Act::Level => cycle(shared, D_LEVEL, &LEVEL_CHOICES),
        Act::Tail => cycle(shared, D_TAIL, &TAIL_CHOICES),
        Act::Arm => sc[S_CAP].set(CAP_WARN),
        Act::SaveSweep => sc[S_CMD].set(CMD_SAVE_SWEEP),
        Act::Start => sc[S_CMD].set(CMD_START),
        Act::Cancel => sc[S_CMD].set(CMD_CANCEL),
        Act::Back => sc[S_CAP].set(CAP_IDLE),
    }
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    if id != CAPTURE_VIEW {
        return false;
    }
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let state = shared.scope[S_CAP].get();
    for (r, _, a) in buttons(rect.w, state, shared) {
        if r.contains(x, y) {
            act(a, shared);
            return true;
        }
    }
    false
}

fn button(c: &mut Canvas, r: R, text: &str, pal: &Palette, strong: bool) {
    let on = pal.lcd_on;
    if strong {
        c.rrect(r, 3.0, on, 0.85);
        c.text(
            Face::Mono,
            8.0,
            r.cx(),
            r.cy() - 5.0,
            Align::Center,
            pal.lcd_bg,
            1.0,
            text,
        );
    } else {
        c.rrect(r, 3.0, on, 0.12);
        c.rrect_stroke(r, 3.0, on, 0.6, 1.0);
        c.text(
            Face::Mono,
            8.0,
            r.cx(),
            r.cy() - 5.0,
            Align::Center,
            on,
            1.0,
            text,
        );
    }
}

fn draw_capture(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let glass = rect.shrink(3.0);
    let on = pal.lcd_on;
    let faint = faint(pal);
    let sc = |i: usize| shared.scope[i].get();
    let state = sc(S_CAP);
    let st = state as i32;
    let (ox, oy) = (rect.x, rect.y);
    c.retro(
        glass.x + 6.0,
        glass.y + 6.0,
        1.0,
        on,
        None,
        "CAPTURE A SPACE",
    );
    let tag = match st {
        1 => "LOUD",
        2 => "GET READY",
        3 => "SWEEPING",
        4 => "LISTENING",
        5 => "WORKING",
        6 => "SAVED",
        7 => "FAILED",
        _ => "SPEAKER + MIC",
    };
    let tag_col = if matches!(st, 1 | 3 | 7) {
        pal.warn
    } else {
        faint
    };
    c.text(
        Face::Mono,
        8.0,
        glass.right() - 6.0,
        glass.y + 5.5,
        Align::Right,
        tag_col,
        1.0,
        tag,
    );
    let text_at = |c: &mut Canvas, y: f32, col: Rgb, t: &str| {
        c.text(
            Face::Mono,
            7.0,
            glass.x + 6.0,
            oy + y,
            Align::Left,
            col,
            1.0,
            t,
        );
    };
    match st {
        1 => {
            let lvl = sweep_level(shared);
            c.text(
                Face::Mono,
                8.0,
                glass.x + 6.0,
                oy + 24.0,
                Align::Left,
                pal.warn,
                1.0,
                &format!(
                    "A {} S SWEEP PLAYS AT -{lvl} DBFS ON THE",
                    sweep_seconds(shared)
                ),
            );
            c.text(
                Face::Mono,
                8.0,
                glass.x + 6.0,
                oy + 36.0,
                Align::Left,
                pal.warn,
                1.0,
                "OUTPUT. TURN THE MONITORS DOWN FIRST.",
            );
            text_at(
                c,
                50.0,
                faint,
                "Then 3 beeps, the sweep, and the room rings out.",
            );
        }
        2 => {
            let n = sc(S_COUNT).max(1.0) as i32;
            c.retro(
                glass.cx() - 10.0,
                oy + 26.0,
                4.0,
                pal.warn,
                None,
                &format!("{n}"),
            );
        }
        3 | 4 => {
            let bar = R::new(glass.x + 6.0, oy + 28.0, glass.w - 12.0, 10.0);
            c.rrect_stroke(bar, 2.0, on, 0.7, 1.0);
            let p = sc(S_PROG).clamp(0.0, 1.0);
            c.rect(
                R::new(bar.x + 1.0, bar.y + 1.0, (bar.w - 2.0) * p, bar.h - 2.0),
                on,
                0.8,
            );
            let peak = sc(S_PEAK);
            let (msg, col) = if peak > -0.5 {
                (format!("MIC PEAK {peak:.0} DB: CLIPPING"), pal.warn)
            } else if peak < -50.0 {
                (format!("MIC PEAK {peak:.0} DB: VERY QUIET"), pal.warn)
            } else {
                (format!("MIC PEAK {peak:.0} DB"), on)
            };
            c.text(
                Face::Mono,
                8.0,
                glass.x + 6.0,
                oy + 46.0,
                Align::Left,
                col,
                1.0,
                &msg,
            );
        }
        5 => {
            c.text(
                Face::Mono,
                8.0,
                glass.cx(),
                oy + 40.0,
                Align::Center,
                on,
                1.0,
                "MAKING THE IMPULSE RESPONSE",
            );
        }
        _ => {}
    }
    for (r, label, a) in buttons(rect.w, state, shared) {
        let r = R::new(r.x + ox, r.y + oy, r.w, r.h);
        button(c, r, &label, pal, matches!(a, Act::Arm | Act::Start));
    }
    if matches!(st, 0 | 6 | 7) {
        let lines = [
            "Speaker plays this track's output; a mic",
            "records into the same track (monitor on).",
            "Or play SAVE SWEEP anywhere, record it and",
            "pick the recording below (same sweep length).",
        ];
        for (k, l) in lines.iter().enumerate() {
            text_at(c, 76.0 + 9.0 * k as f32, faint, l);
        }
    }
}
