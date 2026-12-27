//! The Mix view's CONSOLE look: a vintage desk. A meter bridge of needle
//! VUs over every channel; per channel a masking-tape scribble strip in
//! the track's colour, the input (gain, drive, phase, high and low cut),
//! a four-band EQ with coloured caps, the compressor and gate with a GR
//! needle, sends, pan, lit mute and solo caps and a long-throw fader.
//! The master section has HEAT, the desk model and A/B.
//!
//! The channel controls are NIRUSTRIP's: a track gets its strip (in the
//! desk's model) at the first touch, so untouched channels cost nothing.
//! The desk is drawn only when something changes (the frame keeps it);
//! only the needles move in the overlay.
use super::app::{PanelKind, Req, Reqs};
use super::view::*;
use super::widgets as w;
use crate::ipc::{ParamGesture, ToEngine};
use crate::model::*;
use crate::ops::{MasterField, Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::cheeks::{self, Wood};
use niruaudio::gui::theme::Rgb;
use niruaudio::param::{Kind, ParamInfo};
use nirustrip::params as sp;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

/// The master section's width.
pub const MASTER_W: f32 = 200.0;
/// A wooden cheek's width.
const CHEEK: f32 = 16.0;

/// A desk model's panel colour (NIRUSTRIP `model` index).
pub fn panel_color(model: usize) -> Rgb {
    match model {
        0 => Rgb(70, 84, 100),   // Albion: British steel blue
        1 => Rgb(46, 48, 52),    // Regent: American charcoal
        2 => Rgb(146, 148, 144), // Coast: console grey
        3 => Rgb(82, 96, 86),    // Valve: hammered green
        4 => Rgb(96, 62, 58),    // Rook: oxblood
        5 => Rgb(38, 38, 40),    // Garage: matte black
        6 => Rgb(186, 174, 146), // Porta: cassette cream
        _ => Rgb(98, 106, 114),  // Iron: hammertone
    }
}

/// A blanking plate `r` (the whole height; the meter bridge `bh` high)
/// in the desk's colour: a cover over the meter hole, a plate with four
/// screws, a vent and a groove, so an empty bay looks fitted.
fn blanking_plate(c: &mut Canvas, r: R, bh: f32, desk: usize, vents: bool) {
    let panel = panel_color(desk).mix(Rgb::BLACK, 0.18);
    // The meter hole's cover.
    let cov = R::new(r.x + 3.0, r.y + 4.0, r.w - 6.0, bh - 8.0);
    c.rrect(cov, 3.0, Rgb(24, 22, 20), 1.0);
    c.rrect(cov.shrink(2.0), 2.0, Rgb(40, 37, 33), 1.0);
    for (dx, dy) in [(5.0, 5.0), (cov.w - 5.0, cov.h - 5.0)] {
        screw(c, cov.x + dx, cov.y + dy, 1.6);
    }
    // The plate.
    let p = R::new(r.x, r.y + bh, r.w, r.h - bh);
    c.gradient(
        p,
        0.0,
        panel.mix(Rgb::WHITE, 0.07),
        panel.mix(Rgb::BLACK, 0.14),
    );
    c.rect(
        R::new(p.x + p.w * 0.15, p.y, p.w * 0.2, p.h),
        Rgb::WHITE,
        0.02,
    );
    c.rect(R::new(p.x, p.y, 1.0, p.h), Rgb::WHITE, 0.10);
    c.rect(R::new(p.right() - 1.0, p.y, 1.0, p.h), Rgb::BLACK, 0.5);
    for y in [p.y + 7.0, p.bottom() - 7.0] {
        screw(c, p.x + 7.0, y, 2.2);
        screw(c, p.right() - 7.0, y, 2.2);
    }
    // A vent near the top, a groove lower down.
    if vents && p.w >= 30.0 && p.h >= 140.0 {
        for k in 0..6 {
            let y = p.y + 30.0 + k as f32 * 7.0;
            let s = R::new(p.x + 14.0, y, p.w - 28.0, 3.0);
            c.rrect(s, 1.5, Rgb::BLACK, 0.45);
            c.rect(
                R::new(s.x + 1.0, s.bottom(), s.w - 2.0, 1.0),
                Rgb::WHITE,
                0.07,
            );
        }
        let gy = p.y + p.h * 0.62;
        c.rect(R::new(p.x + 10.0, gy, p.w - 20.0, 1.0), Rgb::BLACK, 0.4);
        c.rect(
            R::new(p.x + 10.0, gy + 1.0, p.w - 20.0, 1.0),
            Rgb::WHITE,
            0.08,
        );
    }
}

/// A slotted screw head.
fn screw(c: &mut Canvas, x: f32, y: f32, rad: f32) {
    c.circle(x, y, rad + 0.6, Rgb::BLACK, 0.45);
    c.circle(x, y, rad, Rgb(150, 146, 138), 0.9);
    c.line(
        x - rad * 0.7,
        y - rad * 0.4,
        x + rad * 0.7,
        y + rad * 0.4,
        Rgb(40, 38, 34),
        0.9,
        0.8,
    );
}

/// Ink that reads on a panel.
fn ink(panel: Rgb) -> (Rgb, Rgb) {
    if panel.luma() > 0.5 {
        (Rgb(30, 28, 26), Rgb(70, 66, 60))
    } else {
        (Rgb(232, 226, 212), Rgb(170, 166, 156))
    }
}

/// What a control on the desk is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ctl {
    /// NIRUSTRIP parameter (index).
    Strip(usize),
    Pan,
    Send(usize),
    Fader,
    Mute,
    Solo,
    /// The channel's desk model (click: the next one).
    Model,
    /// The scribble strip (click: enlarge the channel).
    Tape,
    /// The desk on this channel in or out (the strip's bypass: A/B).
    Desk,
    /// The meter (click: forget the clip LED).
    Meter,
    /// The wide channel's EQ curve.
    EqCurve,
    /// The wide channel: record arm, monitoring, the output.
    Arm,
    Monitor,
    Output,
    /// The wide channel's inserts (index into the track's effects): the
    /// name opens it, the square beside it bypasses it.
    Fx(usize),
    FxBypass(usize),
    /// 1.6.5 ui: add an insert (the plugin picker).
    FxAdd,
    /// 1.6.5 ui: more inserts than the channel shows ("+2": the FX panel).
    FxMore,
}

/// Cap colours.
const RED: Rgb = Rgb(190, 58, 48);
const GREEN: Rgb = Rgb(64, 142, 86);
const BLUE: Rgb = Rgb(58, 104, 180);
const BROWN: Rgb = Rgb(150, 100, 56);
const GREY: Rgb = Rgb(150, 150, 146);
const BLACK: Rgb = Rgb(36, 36, 38);
const ORANGE: Rgb = Rgb(214, 120, 46);
const YELLOW: Rgb = Rgb(220, 186, 70);
const WHITE: Rgb = Rgb(222, 220, 212);
const SEND: Rgb = Rgb(104, 127, 163);

/// A channel's places.
#[derive(Clone, Debug, Default)]
pub struct StripL {
    pub all: R,
    pub vu: R,
    pub tape: R,
    pub ctls: Vec<(Ctl, R, Rgb)>,
    /// Section titles (y, text).
    pub titles: Vec<(f32, &'static str, Option<usize>)>,
    pub fader: R,
    pub gr: R,
    /// The fader's dB readout.
    pub db: R,
    /// The wide channel (more controls).
    pub wide: bool,
}

/// A row of knobs: its section title, the title's button and the knobs.
type Row = (&'static str, Option<usize>, &'static [(Ctl, Rgb)]);

/// The rows of knobs: (left, right) controls and their caps.
const ROWS: &[Row] = &[
    (
        "INPUT",
        Some(sp::PHASE),
        &[
            (Ctl::Strip(sp::INPUT), GREY),
            (Ctl::Strip(sp::DRIVE), ORANGE),
        ],
    ),
    (
        "",
        None,
        &[(Ctl::Strip(sp::HPF), BLACK), (Ctl::Strip(sp::LPF), BLACK)],
    ),
    (
        "EQ",
        Some(sp::EQ_IN),
        &[
            (Ctl::Strip(sp::HIGH_GAIN), RED),
            (Ctl::Strip(sp::HIGH_FREQ), RED),
        ],
    ),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::HM_GAIN), GREEN),
            (Ctl::Strip(sp::HM_FREQ), GREEN),
        ],
    ),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::LM_GAIN), BLUE),
            (Ctl::Strip(sp::LM_FREQ), BLUE),
        ],
    ),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::LOW_GAIN), BROWN),
            (Ctl::Strip(sp::LOW_FREQ), BROWN),
        ],
    ),
    (
        "DYN",
        Some(sp::COMP_IN),
        &[
            (Ctl::Strip(sp::THRESHOLD), YELLOW),
            (Ctl::Strip(sp::RATIO), YELLOW),
        ],
    ),
    ("", None, &[(Ctl::Strip(sp::GATE), WHITE)]),
    ("SENDS", None, &[(Ctl::Send(0), SEND), (Ctl::Send(1), SEND)]),
    ("PAN", None, &[(Ctl::Pan, WHITE)]),
];

/// The wide channel's rows: three knobs where the strip has more to
/// show (output, the mids' Q, attack, release, makeup, mix, the gate's
/// range), the EQ curve and three sends.
const WIDE_ROWS: &[Row] = &[
    (
        "INPUT",
        Some(sp::PHASE),
        &[
            (Ctl::Strip(sp::INPUT), GREY),
            (Ctl::Strip(sp::DRIVE), ORANGE),
            (Ctl::Strip(sp::OUTPUT), GREY),
        ],
    ),
    (
        "",
        None,
        &[(Ctl::Strip(sp::HPF), BLACK), (Ctl::Strip(sp::LPF), BLACK)],
    ),
    ("EQ", Some(sp::EQ_IN), &[(Ctl::EqCurve, WHITE)]),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::HIGH_GAIN), RED),
            (Ctl::Strip(sp::HIGH_FREQ), RED),
        ],
    ),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::HM_GAIN), GREEN),
            (Ctl::Strip(sp::HM_FREQ), GREEN),
            (Ctl::Strip(sp::HM_Q), GREEN),
        ],
    ),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::LM_GAIN), BLUE),
            (Ctl::Strip(sp::LM_FREQ), BLUE),
            (Ctl::Strip(sp::LM_Q), BLUE),
        ],
    ),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::LOW_GAIN), BROWN),
            (Ctl::Strip(sp::LOW_FREQ), BROWN),
        ],
    ),
    (
        "DYN",
        Some(sp::COMP_IN),
        &[
            (Ctl::Strip(sp::THRESHOLD), YELLOW),
            (Ctl::Strip(sp::RATIO), YELLOW),
            (Ctl::Strip(sp::ATTACK), YELLOW),
        ],
    ),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::MAKEUP), YELLOW),
            (Ctl::Strip(sp::COMP_MIX), YELLOW),
            (Ctl::Strip(sp::RELEASE), YELLOW),
        ],
    ),
    (
        "",
        None,
        &[
            (Ctl::Strip(sp::GATE), WHITE),
            (Ctl::Strip(sp::GATE_RANGE), WHITE),
        ],
    ),
    (
        "SENDS",
        None,
        &[
            (Ctl::Send(0), SEND),
            (Ctl::Send(1), SEND),
            (Ctl::Send(2), SEND),
        ],
    ),
    ("PAN", None, &[(Ctl::Pan, WHITE)]),
];

/// A wide channel's side column under the knobs: rows this high.
const SIDE_ROW: f32 = 16.0;

/// The size of a knob's name under it.
const KNOB_LABEL: f32 = 8.0;

/// The meter bridge's height for a view height.
fn bridge_h(h: f32) -> f32 {
    if h >= 860.0 {
        74.0
    } else {
        58.0
    }
}

/// A channel's layout: `x`, `wd` wide, in `body` (below the header).
pub fn strip_layout(x: f32, wd: f32, body: R) -> StripL {
    strip_layout_for(x, wd, body, false, 0)
}

/// A channel's layout; a `wide` one (the enlarged channel) has three
/// knobs a row and a side column beside the fader with its arm,
/// monitoring, output and `fx` inserts.
pub fn strip_layout_for(x: f32, wd: f32, body: R, wide: bool, fx: usize) -> StripL {
    strip_layout_ins(x, wd, body, wide, fx, false)
}

/// The INSERTS rows a normal channel shows for a desk this high (1.6.5
/// ui): the same on every channel, so the knobs line up across the desk.
/// 1.6.6 mix: four on a tall desk, three on a laptop's, fewer below.
pub fn insert_rows(body_h: f32) -> usize {
    if body_h >= 820.0 {
        4
    } else if body_h >= 640.0 {
        3
    } else if body_h >= 540.0 {
        2
    } else {
        1
    }
}

/// 1.6.6 mix: a normal channel's INSERTS rows are this high.
const INS_ROW: f32 = 15.0;

/// A channel's layout; `ins`: a normal channel gets the INSERTS section
/// between DYN and SENDS (1.6.5 ui): its effects as short names with a
/// bypass light, "+" on the title line to add one, "+N" when there are
/// more than it shows.
pub fn strip_layout_ins(x: f32, wd: f32, body: R, wide: bool, fx: usize, ins: bool) -> StripL {
    let ins = ins && !wide;
    let all = R::new(x, body.y, wd, body.h);
    let bh = bridge_h(body.h);
    let vu = R::new(x + 3.0, body.y + 4.0, wd - 6.0, bh - 8.0);
    let mut y = body.y + bh + 4.0;
    let tape = R::new(x + 5.0, y, wd - 10.0, 20.0);
    y += 24.0;
    let mut ctls = vec![(Ctl::Tape, tape, WHITE), (Ctl::Meter, vu, WHITE)];
    // The desk model's name, and the desk's IN/OUT cap beside it.
    let dw = 24.0;
    ctls.push((Ctl::Model, R::new(x + 8.0, y, wd - 20.0 - dw, 12.0), WHITE));
    ctls.push((
        Ctl::Desk,
        R::new(x + wd - 8.0 - dw, y, dw, 12.0),
        Rgb(120, 196, 120),
    ));
    y += 16.0;
    // A short desk (a laptop) leaves the EQ curve out of the wide
    // channel, so its knobs keep their names.
    let tall = body.h >= 860.0;
    let rows: Vec<&Row> = if wide {
        WIDE_ROWS.iter().collect()
    } else {
        ROWS.iter().collect()
    };
    let knob_rows = rows.len() - (wide && !tall) as usize;
    let cols = if wide { 3.0 } else { 2.0 };
    // Knobs as big as the width and the height allow.
    let room = body.bottom()
        - y
        - match (wide, tall) {
            (false, _) => 160.0,
            (true, true) => 130.0,
            (true, false) => 128.0,
        };
    let titled = rows.iter().filter(|r| !r.0.is_empty()).count() as f32;
    let ins_rows = if ins { insert_rows(body.h) } else { 0 };
    let ins_h = if ins {
        14.0 + ins_rows as f32 * INS_ROW + 2.0
    } else {
        0.0
    };
    let row_h =
        ((room - titled * 11.0 - ins_h) / knob_rows as f32).clamp(24.0, (wd / cols).min(40.0));
    // Room under each knob for its name (KNOB_LABEL high).
    let k = (row_h - 11.0).min(wd / cols - 8.0);
    let mut titles = Vec::new();
    let mut gr = R::default();
    for (title, button, row) in rows.iter().copied() {
        // 1.6.5 ui: the INSERTS section before SENDS.
        if ins && *title == "SENDS" {
            // A little air under the gate's name.
            y += 3.0;
            titles.push((y, "INSERTS", None));
            ctls.push((
                Ctl::FxAdd,
                R::new(all.right() - 22.0, y - 1.0, 16.0, 10.0),
                WHITE,
            ));
            y += 11.0;
            let iw = wd - 12.0;
            let shown = if fx > ins_rows { ins_rows - 1 } else { fx };
            for i in 0..shown {
                let ry = y + i as f32 * INS_ROW;
                ctls.push((
                    Ctl::FxBypass(i),
                    R::new(x + 6.0, ry + 2.0, 10.0, 10.0),
                    WHITE,
                ));
                ctls.push((Ctl::Fx(i), R::new(x + 19.0, ry, iw - 13.0, 14.0), WHITE));
            }
            if fx > ins_rows {
                let ry = y + shown as f32 * INS_ROW;
                ctls.push((Ctl::FxMore, R::new(x + 6.0, ry, iw, 14.0), WHITE));
            } else if fx == 0 {
                ctls.push((Ctl::FxAdd, R::new(x + 6.0, y, iw, 14.0), WHITE));
            }
            y += ins_rows as f32 * INS_ROW + 2.0;
        }
        if !title.is_empty() {
            titles.push((y, *title, *button));
            if let Some(b) = button {
                ctls.push((
                    Ctl::Strip(*b),
                    R::new(all.right() - 22.0, y - 1.0, 16.0, 10.0),
                    WHITE,
                ));
                // Auto gain beside the phase: Output follows Input and
                // Drive (lit), or not.
                if *b == sp::PHASE {
                    ctls.push((
                        Ctl::Strip(sp::AUTO_GAIN),
                        R::new(all.right() - 52.0, y - 1.0, 27.0, 10.0),
                        WHITE,
                    ));
                }
            }
            y += 11.0;
        }
        // The knob at the top of its row, its name in the room under it
        // (never on the next section's title).
        let cy = y + 1.0 + k * 0.5;
        if matches!(row[0].0, Ctl::EqCurve) {
            if !tall {
                continue;
            }
            ctls.push((
                Ctl::EqCurve,
                R::new(x + 8.0, y + 1.0, wd - 16.0, row_h - 4.0),
                WHITE,
            ));
            y += row_h;
            continue;
        }
        let gate = matches!(row[0].0, Ctl::Strip(sp::GATE));
        let xs: Vec<f32> = if row.len() == 1 && !gate {
            vec![all.cx()]
        } else if wide {
            vec![x + wd * 0.19, x + wd * 0.5, x + wd * 0.81]
        } else {
            vec![x + wd * 0.27, x + wd * 0.73]
        };
        for (i, (ctl, cap)) in row.iter().enumerate() {
            let r = R::new(xs[i] - k * 0.5, cy - k * 0.5, k, k);
            ctls.push((*ctl, r, *cap));
        }
        if gate {
            let gx = xs[xs.len() - 1];
            gr = R::new(gx - k * 0.6, cy - k * 0.4, k * 1.2, k * 0.8);
        }
        y += row_h;
    }
    y += 4.0;
    let bottom = all.bottom() - 6.0;
    let bw = (wd - 18.0) / 2.0;
    let mute = R::new(x + 6.0, bottom - 18.0, bw, 18.0);
    let solo = R::new(x + 12.0 + bw, bottom - 18.0, bw, 18.0);
    ctls.push((Ctl::Mute, mute, Rgb(236, 168, 52)));
    ctls.push((Ctl::Solo, solo, Rgb(110, 210, 110)));
    let fh = (mute.y - 18.0 - y).max(40.0);
    let fw = if wide {
        (wd * 0.46).min(70.0)
    } else {
        wd - 8.0
    };
    let fader = R::new(x + 4.0, y, fw, fh);
    let db = R::new(fader.x, fader.bottom() + 1.0, fader.w, 10.0);
    ctls.push((Ctl::Fader, fader, WHITE));
    if wide {
        // The side column: ARM and MON, the output, the inserts.
        let sx = fader.right() + 4.0;
        let sw = all.right() - 6.0 - sx;
        let half = (sw - 4.0) / 2.0;
        let mut sy = y + 2.0;
        ctls.push((Ctl::Arm, R::new(sx, sy, half, 14.0), Rgb(220, 60, 50)));
        ctls.push((
            Ctl::Monitor,
            R::new(sx + half + 4.0, sy, half, 14.0),
            Rgb(80, 190, 210),
        ));
        sy += 20.0 + 10.0;
        ctls.push((Ctl::Output, R::new(sx, sy, sw, 14.0), WHITE));
        sy += 20.0 + 10.0;
        let rows_fit = ((fader.bottom() - sy) / SIDE_ROW).floor().max(0.0) as usize;
        for i in 0..fx.min(rows_fit) {
            let ry = sy + i as f32 * SIDE_ROW;
            ctls.push((Ctl::FxBypass(i), R::new(sx, ry + 2.0, 11.0, 11.0), WHITE));
            ctls.push((Ctl::Fx(i), R::new(sx + 14.0, ry, sw - 14.0, 14.0), WHITE));
        }
    }
    StripL {
        all,
        vu,
        tape,
        ctls,
        titles,
        fader,
        gr,
        db,
        wide,
    }
}

/// The master section's places.
#[derive(Clone, Debug, Default)]
pub struct MasterL {
    pub all: R,
    pub vu: [R; 2],
    pub heat: R,
    pub tone: R,
    pub drift: R,
    pub noise: R,
    pub xtalk: R,
    pub compare: R,
    pub desk: R,
    pub all_strips: R,
    pub limiter: R,
    pub fader: R,
    /// 1.6.3 edmix: the master fader's level in dB, under it.
    pub db: R,
    pub export: R,
    // 1.8.0 master
    /// MASTER...: the master presets (beside EXPORT).
    pub presets: R,
}

pub fn master_layout(x: f32, body: R) -> MasterL {
    let all = R::new(x, body.y, MASTER_W, body.h);
    let bh = bridge_h(body.h);
    let vw = (MASTER_W - 12.0) / 2.0;
    let vu = [
        R::new(x + 4.0, body.y + 4.0, vw, bh - 8.0),
        R::new(x + 8.0 + vw, body.y + 4.0, vw, bh - 8.0),
    ];
    let mut y = body.y + bh + 8.0;
    let desk = R::new(x + 10.0, y, MASTER_W - 20.0, 20.0);
    y += 24.0;
    let all_strips = R::new(x + 10.0, y, MASTER_W - 20.0, 16.0);
    y += 26.0;
    let big = (body.h * 0.12).clamp(64.0, 96.0);
    let heat = R::new(all.cx() - big * 0.5, y + 12.0, big, big);
    y += big + 30.0;
    let small = 32.0;
    let tone = R::new(x + MASTER_W * 0.3 - small * 0.5, y + 10.0, small, small);
    let drift = R::new(x + MASTER_W * 0.7 - small * 0.5, y + 10.0, small, small);
    y += small + 26.0;
    let bw = (MASTER_W - 32.0) / 3.0;
    let noise = R::new(x + 10.0, y, bw, 18.0);
    let xtalk = R::new(x + 16.0 + bw, y, bw, 18.0);
    let compare = R::new(x + 22.0 + 2.0 * bw, y, bw, 18.0);
    y += 28.0;
    let half = (MASTER_W - 26.0) * 0.5;
    let presets = R::new(x + 10.0, all.bottom() - 30.0, half, 24.0);
    let export = R::new(x + 16.0 + half, all.bottom() - 30.0, half, 24.0);
    let limiter = R::new(x + 10.0, export.y - 26.0, MASTER_W - 20.0, 18.0);
    let fader = R::new(all.cx() - 30.0, y, 60.0, (limiter.y - 22.0 - y).max(40.0));
    let db = R::new(fader.x - 10.0, fader.bottom() + 2.0, fader.w + 20.0, 11.0);
    MasterL {
        all,
        vu,
        heat,
        tone,
        drift,
        noise,
        xtalk,
        compare,
        desk,
        all_strips,
        limiter,
        fader,
        db,
        export,
        presets,
    }
}

/// A needle that moves like a real VU (a damped spring: about 300 ms to
/// the reading, a touch of overshoot).
#[derive(Clone, Copy, Default, Debug)]
struct Needle {
    pos: f32,
    vel: f32,
    peak_at: Option<Instant>,
}

impl Needle {
    fn step(&mut self, target: f32, dt: f32) {
        let w0 = 13.0f32;
        let zeta = 0.78f32;
        // Small steps for a steady spring at any frame rate.
        let n = ((dt / 0.004).ceil() as usize).clamp(1, 50);
        let h = dt / n as f32;
        for _ in 0..n {
            let acc = w0 * w0 * (target - self.pos) - 2.0 * zeta * w0 * self.vel;
            self.vel += acc * h;
            self.pos += self.vel * h;
        }
        self.pos = self.pos.clamp(-0.06, 1.1);
        if self.pos.abs() < 0.0005 && self.vel.abs() < 0.001 && target <= 0.0 {
            self.pos = 0.0;
            self.vel = 0.0;
        }
    }

    fn resting(&self) -> bool {
        self.pos == 0.0 && self.vel == 0.0
    }
}

/// VU position 0..1 for a linear level (0 VU = -18 dBFS).
fn vu_pos(lin: f32) -> f32 {
    if lin <= 1e-5 {
        return 0.0;
    }
    niruaudio::gui::editor::vu_position(lin)
}

#[derive(Clone, Debug, PartialEq)]
enum Drag {
    Strip {
        track: u32,
        i: usize,
        y0: f32,
        n0: f32,
    },
    Track {
        track: u32,
        ctl: Ctl,
        y0: f32,
        v0: f32,
    },
    Heat {
        what: u8,
        y0: f32,
        v0: f32,
    },
    MasterFader {
        y0: f32,
        p0: f32,
    },
    Bar {
        x0: f32,
        s0: f32,
    },
    /// 1.6.5 ui: an insert pressed (`k`): a click opens it, a drag moves
    /// it to insert place `to` (0 to the number of inserts).
    Fx {
        track: u32,
        k: usize,
        y0: f32,
        to: usize,
        moved: bool,
    },
}

pub struct Console {
    reqs: Reqs,
    pub scroll: f32,
    /// The channel shown wider (a click on its scribble strip).
    big: Option<u32>,
    drag: Option<Drag>,
    /// Values just set by hand, shown until the engine's state has them:
    /// (track, parameter) -> (value, when).
    over: RefCell<HashMap<(u32, usize), (f32, Instant)>>,
    /// Parsed NIRUSTRIP states: slot id -> (state hash, values).
    vals: RefCell<HashMap<u32, (u64, Vec<f32>)>>,
    needles: RefCell<HashMap<(u32, u8), Needle>>,
    last_tick: std::cell::Cell<Option<Instant>>,
    /// HEAT's A/B: the stages heard clean.
    pub compare: bool,
    hover: Option<(u32, Ctl)>,
    /// Channels that reached full scale (the clip LED, until clicked).
    clips: RefCell<std::collections::HashSet<u32>>,
    /// The colour LEDs as last drawn (track -> glow step), for the look.
    leds: RefCell<HashMap<u32, u8>>,
    /// COPY STRIP: the values (all but the channel's own parts).
    pub clipboard: Option<Vec<(String, f32)>>,
    // 1.6.6 mix
    /// A menu the desk opened (an insert's, an empty send's), taken by
    /// the Mix view, which shows it.
    pub menu_req: Option<super::menu::Menu<super::inserts::MixAct>>,
}

// 1.6.6 tracks
thread_local! {
    /// COPY STRIP's values for the other views (Record's PASTE STRIP).
    static COPIED: RefCell<Option<Vec<(String, f32)>>> = const { RefCell::new(None) };
}

/// The strip COPY STRIP copied last (None: nothing copied yet).
pub fn copied_strip() -> Option<Vec<(String, f32)>> {
    COPIED.with(|c| c.borrow().clone())
}

/// A channel's inserts as the wide channel lists them: its effects but
/// the desk's own strip.
pub(super) fn inserts(t: &Track) -> Vec<&Slot> {
    t.fx.iter().filter(|s| s.plugin != "nirustrip").collect()
}

/// 1.6.5 ui: where `Op::MoveSlot` puts insert `k` (of `inserts`) to
/// land at insert place `to` (0 to the number of inserts: before that
/// insert, or after the last): an index in the whole effects list, which
/// holds the desk's own strip too. None when it stays where it is.
pub fn insert_move_index(fx: &[Slot], k: usize, to: usize) -> Option<usize> {
    let ins: Vec<usize> = fx
        .iter()
        .enumerate()
        .filter(|(_, s)| s.plugin != "nirustrip")
        .map(|(i, _)| i)
        .collect();
    if k >= ins.len() || to == k || to == k + 1 {
        return None;
    }
    let id = fx[ins[k]].id;
    let rest: Vec<&Slot> = fx.iter().filter(|s| s.id != id).collect();
    let others: Vec<u32> = ins.iter().map(|&i| fx[i].id).filter(|i| *i != id).collect();
    let to = if to > k { to - 1 } else { to };
    Some(match others.get(to) {
        Some(before) => rest.iter().position(|s| s.id == *before)?,
        None => {
            rest.iter()
                .position(|s| Some(s.id) == others.last().copied())?
                + 1
        }
    })
}

/// The channel's strip is out (bypassed): the desk A/B.
fn desk_out(t: &Track) -> bool {
    t.fx.iter()
        .find(|s| s.plugin == "nirustrip")
        .is_some_and(|s| s.bypass)
}

fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn defaults() -> Vec<f32> {
    sp::PARAMS.iter().map(|p| p.default).collect()
}

/// A parameter's value as words ("-6.0 dB", "120 Hz", "Off").
pub fn value_text(p: &ParamInfo, v: f32) -> String {
    p.format(v)
}

impl Console {
    pub fn new(reqs: Reqs) -> Console {
        Console {
            reqs,
            scroll: 0.0,
            big: None,
            drag: None,
            over: RefCell::new(HashMap::new()),
            vals: RefCell::new(HashMap::new()),
            needles: RefCell::new(HashMap::new()),
            last_tick: std::cell::Cell::new(None),
            compare: false,
            hover: None,
            clips: RefCell::new(Default::default()),
            leds: RefCell::new(HashMap::new()),
            clipboard: None,
            menu_req: None,
        }
    }

    pub fn animating(&self) -> bool {
        self.needles.borrow().values().any(|n| !n.resting())
    }

    /// The track's NIRUSTRIP slot.
    fn strip_slot(t: &Track) -> Option<&Slot> {
        t.fx.iter().find(|s| s.plugin == "nirustrip")
    }

    /// The channel's values: its strip's, or the defaults in the desk's
    /// model; hand-set values on top.
    fn values(&self, t: &Track, desk: u8) -> Vec<f32> {
        let mut v = match Self::strip_slot(t) {
            Some(s) => {
                let h = hash(&s.state);
                let mut cache = self.vals.borrow_mut();
                let e = cache.entry(s.id).or_insert((h ^ 1, Vec::new()));
                if e.0 != h {
                    let (_, vals) = niruaudio::preset::parse(&sp::PARAMS, &s.state);
                    *e = (h, vals);
                }
                e.1.clone()
            }
            None => {
                let mut d = defaults();
                d[sp::MODEL] = desk as f32;
                d
            }
        };
        let now = Instant::now();
        let mut over = self.over.borrow_mut();
        over.retain(|(tr, i), (val, at)| {
            if *tr != t.id {
                return true;
            }
            let settled = v.get(*i).is_some_and(|x| (x - *val).abs() < 1e-4);
            let fresh = now.duration_since(*at).as_millis() < 2500;
            if !settled && fresh {
                if let Some(x) = v.get_mut(*i) {
                    *x = *val;
                }
            }
            fresh && !settled
        });
        v
    }

    fn widths(&self, ctx: &Ctx, area: R) -> Vec<f32> {
        let mut base: f32 = if area.h < 700.0 { 76.0 } else { 84.0 };
        // A few channels grow (up to a third wider) to use the desk;
        // what is still left gets blanking plates.
        // 1.6.2 folders: a hidden track (or one in a folder closed in
        // Mix) has no channel: width 0, skipped.
        let p = ctx.project;
        let vis: Vec<bool> = p
            .tracks
            .iter()
            .map(|t| (t.x.hide == 0 && t.x.parent.is_none()) || !p.hidden_in_mix(t.id))
            .collect();
        let n = vis.iter().filter(|v| **v).count() as f32;
        if n > 0.0 {
            let big = self
                .big
                .is_some_and(|b| ctx.project.tracks.iter().any(|t| t.id == b));
            let units = n + if big { 0.6 } else { 0.0 };
            base = (area.w / units).floor().clamp(base, (base * 1.34).round());
        }
        ctx.project
            .tracks
            .iter()
            .zip(vis)
            .map(|(t, v)| {
                if !v {
                    0.0
                } else if self.big == Some(t.id) {
                    (base * 1.6).round()
                } else {
                    base
                }
            })
            .collect()
    }

    /// The channels' area (between the cheeks, left of the master).
    fn area(&self, r: R, wood: bool) -> R {
        let c = if wood { CHEEK } else { 0.0 };
        R::new(r.x + c, r.y, r.w - MASTER_W - 2.0 * c, r.h)
    }

    fn content(&self, ctx: &Ctx, a: R) -> f32 {
        self.widths(ctx, a).iter().sum::<f32>()
    }

    fn strips(&self, r: R, ctx: &Ctx) -> Vec<(usize, StripL)> {
        let a = self.area(r, ctx.ui.wood.is_some());
        let ws = self.widths(ctx, a);
        let bar = if self.content(ctx, a) > a.w {
            12.0
        } else {
            0.0
        };
        let body = R::new(a.x, a.y, a.w, a.h - bar);
        let mut x = a.x - self.scroll;
        let mut out = Vec::new();
        for (i, wd) in ws.iter().enumerate() {
            if *wd > 0.0 && x + wd > a.x && x < a.right() {
                let t = &ctx.project.tracks[i];
                let wide = self.big == Some(t.id);
                out.push((
                    i,
                    strip_layout_ins(
                        x,
                        *wd,
                        body,
                        wide,
                        inserts(t).len(),
                        t.kind != TrackKind::Vca,
                    ),
                ));
            }
            x += wd;
        }
        out
    }

    /// Forget the control under the mouse (its tooltip goes; a menu opens).
    pub fn unhover(&mut self) {
        self.hover = None;
    }

    /// 1.6.5 tracks: track `id`'s scribble strip (where its name is
    /// typed), when its channel is on screen.
    pub fn tape_of(&self, r: R, ctx: &Ctx, id: u32) -> Option<R> {
        self.strips(r, ctx)
            .into_iter()
            .find(|(i, _)| ctx.project.tracks.get(*i).map(|t| t.id) == Some(id))
            .map(|(_, l)| l.tape)
    }

    // 1.6.6 mix
    /// An insert (its name or its light) is at (x, y): it has its own
    /// right click menu.
    pub fn chip_at(&self, r: R, ctx: &Ctx, x: f32, y: f32) -> bool {
        matches!(
            self.hit(r, ctx, x, y),
            Some((_, Ctl::Fx(_) | Ctl::FxBypass(_), _))
        )
    }

    /// The track whose channel is at (x, y).
    pub fn strip_at(&self, r: R, ctx: &Ctx, x: f32, y: f32) -> Option<u32> {
        self.strips(r, ctx)
            .into_iter()
            .find(|(_, l)| l.all.contains(x, y))
            .and_then(|(i, _)| ctx.project.tracks.get(i).map(|t| t.id))
    }

    /// The track menu's channel strip rows (COPY, PASTE, RESET, a
    /// channel preset): true when `p` was one of them.
    pub fn strip_pick(
        &mut self,
        t: &Track,
        p: super::trackmenu::Pick,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        use super::trackmenu::{Item, Pick};
        let Pick::Item(it) = p else {
            return false;
        };
        let v = self.values(t, ctx.project.master.desk);
        let model = v[sp::MODEL];
        let values = match it {
            Item::CopyStrip => {
                COPIED.with(|c| {
                    *c.borrow_mut() = Some(
                        sp::PARAMS
                            .iter()
                            .zip(&v)
                            .filter(|(q, _)| !crate::strip::keeps(q.key))
                            .map(|(q, x)| (q.key.to_string(), *x))
                            .collect(),
                    )
                });
                self.clipboard = Some(
                    sp::PARAMS
                        .iter()
                        .zip(&v)
                        .filter(|(q, _)| !crate::strip::keeps(q.key))
                        .map(|(q, x)| (q.key.to_string(), *x))
                        .collect(),
                );
                out.push(Action::Say(format!(
                    "{}'s strip copied: PASTE STRIP in another channel's menu",
                    w::track_name(t)
                )));
                return true;
            }
            Item::PasteStrip => match &self.clipboard {
                Some(c) => c.clone(),
                None => return true,
            },
            Item::ResetStrip => crate::strip::preset_values(None, model),
            Item::StripPreset(k) => match crate::strip::PRESETS.get(k as usize) {
                Some(pr) => crate::strip::preset_values(Some(pr), model),
                None => return true,
            },
            _ => return false,
        };
        if t.frozen.is_some() {
            out.push(Action::Say(crate::strip::FROZEN.into()));
            return true;
        }
        // Shown at once, before the engine's state has them.
        let now = Instant::now();
        let mut over = self.over.borrow_mut();
        for (k, x) in &values {
            if let Some(i) = sp::PARAMS.iter().position(|q| q.key == k) {
                over.insert((t.id, i), (*x, now));
            }
        }
        drop(over);
        out.push(Action::Send(ToEngine::StripValues {
            track: t.id,
            values,
        }));
        true
    }

    /// The track whose scribble strip is at (x, y).
    pub fn tape_at(&self, r: R, ctx: &Ctx, x: f32, y: f32) -> Option<u32> {
        self.strips(r, ctx)
            .into_iter()
            .find(|(_, l)| l.tape.contains(x, y))
            .and_then(|(i, _)| ctx.project.tracks.get(i).map(|t| t.id))
    }

    /// The room right of the last channel (None: the channels fill it).
    pub(super) fn free_bay(&self, r: R, ctx: &Ctx) -> Option<R> {
        let a = self.area(r, ctx.ui.wood.is_some());
        let end = a.x + self.content(ctx, a) - self.scroll;
        let x0 = end.max(a.x).round();
        (x0 + 1.0 < a.right()).then(|| R::new(x0, r.y, a.right() - x0, r.h))
    }

    fn master(&self, r: R, ctx: &Ctx) -> MasterL {
        let c = if ctx.ui.wood.is_some() { CHEEK } else { 0.0 };
        master_layout(r.right() - c - MASTER_W, r)
    }

    // ------------------------------------------------------------ drawing

    pub fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let desk = ctx.project.master.desk as usize;
        let a = self.area(r, ctx.ui.wood.is_some());
        let content = self.content(ctx, a);
        self.scroll = self.scroll.clamp(0.0, (content - a.w).max(0.0));
        // The desk's bed: the desk model's colour, darker.
        c.rect(r, panel_color(desk).mix(Rgb::BLACK, 0.55), 1.0);
        // The meter bridge's hood across the whole desk.
        let bh = bridge_h(r.h);
        c.gradient(
            R::new(r.x, r.y, r.w, bh),
            0.0,
            Rgb(34, 30, 26),
            Rgb(18, 16, 14),
        );
        c.rect(R::new(r.x, r.y + bh - 1.0, r.w, 1.0), Rgb::WHITE, 0.06);
        for (i, g) in self.strips(r, ctx) {
            let t = ctx.project.tracks[i].clone();
            self.draw_strip(c, &g, &t, ctx);
            // 1.6.2 folders
            if t.x.folder || t.x.parent.is_some() {
                console_fold_mark(c, g.all, &t, ctx);
            }
        }
        // 1.6.3 edmix: where the desk has no channels, one blanking
        // plate (the desk's own panel, screwed down) with + TRACK and
        // + BUS; a row of channel-wide plates read as broken channels.
        if let Some(bay) = self.free_bay(r, ctx) {
            blanking_plate(c, bay, bh, desk, false);
            if let Some((t, b)) = super::mix::free_bay_buttons(bay, bay.y + bh + 30.0) {
                self.cap_button(c, t, false, pal.accent, "+ TRACK");
                self.cap_button(c, b, false, pal.accent, "+ BUS");
                c.text(
                    Face::Sans,
                    8.0,
                    b.cx(),
                    b.bottom() + 8.0,
                    Align::Center,
                    ink(panel_color(desk)).1,
                    0.9,
                    "N  ·  Ctrl+B",
                );
            }
        }
        if ctx.project.tracks.is_empty() {
            c.text(
                Face::Sans,
                13.0,
                a.cx(),
                a.cy(),
                Align::Center,
                ink(panel_color(desk)).0,
                0.8,
                "No tracks yet: N adds one, Ctrl+B a bus.",
            );
        }
        if content > a.w {
            let br = R::new(a.x + 4.0, a.bottom() - 10.0, a.w - 8.0, 6.0);
            c.rrect(br, 3.0, Rgb::BLACK, 0.5);
            let k = a.w / content;
            let tw = (br.w * k).max(30.0);
            let tx = br.x + (br.w - tw) * (self.scroll / (content - a.w).max(1.0));
            c.rrect(R::new(tx, br.y, tw, br.h), 3.0, pal.label, 0.8);
        }
        let m = self.master(r, ctx);
        self.draw_master(c, &m, ctx);
        if let Some(wood) = ctx.ui.wood {
            draw_cheeks(c, r, wood);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn knob(
        &self,
        c: &mut Canvas,
        r: R,
        cap: Rgb,
        n: f32,
        bipolar: bool,
        off: bool,
        ink: (Rgb, Rgb),
        hot: bool,
    ) {
        let (x, y) = (r.cx(), r.cy());
        let rad = r.w * 0.5;
        // Scale dots round the knob.
        for k in 0..=10 {
            let a = (-135.0 + 27.0 * k as f32).to_radians();
            let rr = rad + 2.5;
            c.circle(
                x + rr * a.sin(),
                y - rr * a.cos(),
                if k == 0 || k == 10 || (bipolar && k == 5) {
                    1.0
                } else {
                    0.6
                },
                ink.1,
                0.8,
            );
        }
        // Shadow, knurled black skirt, coloured cap, sheen and pointer.
        c.circle(x + 1.2, y + 2.0, rad - 0.5, Rgb::BLACK, 0.45);
        c.disc(x, y, rad - 1.0, Rgb(58, 56, 54), Rgb(14, 14, 14));
        let cap_r = rad * 0.62;
        let cap = if off {
            cap.mix(Rgb(60, 60, 60), 0.75)
        } else {
            cap
        };
        c.disc(
            x,
            y,
            cap_r,
            cap.mix(Rgb::WHITE, if hot { 0.4 } else { 0.25 }),
            cap.mix(Rgb::BLACK, 0.3),
        );
        c.ring(x, y, cap_r, Rgb::BLACK, 0.5, 0.8);
        c.circle(
            x - cap_r * 0.3,
            y - cap_r * 0.35,
            cap_r * 0.35,
            Rgb::WHITE,
            0.18,
        );
        let av = (-135.0 + 270.0 * n.clamp(0.0, 1.0)).to_radians();
        let (s, co) = (av.sin(), av.cos());
        c.line(
            x + s * rad * 0.2,
            y - co * rad * 0.2,
            x + s * (rad - 1.5),
            y - co * (rad - 1.5),
            Rgb(245, 242, 232),
            if off { 0.45 } else { 1.0 },
            1.6,
        );
    }

    fn cap_button(&self, c: &mut Canvas, r: R, on: bool, col: Rgb, label: &str) {
        c.rrect(r.grow(0.5), 2.5, Rgb::BLACK, 0.6);
        if on {
            c.rrect(r.grow(2.5), 4.0, col, 0.18);
            c.gradient(r, 2.0, col.mix(Rgb::WHITE, 0.35), col);
        } else {
            c.gradient(r, 2.0, Rgb(70, 68, 64), Rgb(40, 38, 36));
        }
        c.rect(
            R::new(r.x + 2.0, r.y + 1.0, r.w - 4.0, 1.0),
            Rgb::WHITE,
            if on { 0.35 } else { 0.12 },
        );
        let col_t = if on {
            Rgb(30, 24, 16)
        } else {
            Rgb(200, 196, 186)
        };
        let size = (r.h * 0.55).clamp(6.5, 10.0);
        c.text(
            Face::Sans,
            size,
            r.cx(),
            r.cy() - size * 0.62,
            Align::Center,
            col_t,
            1.0,
            label,
        );
    }

    // 1.6.1 route
    /// A VCA fader on the desk: a blanking plate with the tape, how many
    /// channels it moves, its fader, mute and solo.
    fn draw_vca(&self, c: &mut Canvas, g: &StripL, t: &Track, ctx: &Ctx) {
        let pal = ctx.pal;
        let desk = ctx.project.master.desk as usize;
        let bh = g.vu.bottom() + 4.0 - g.all.y;
        blanking_plate(c, g.all, bh, desk, true);
        let panel = panel_color(desk).mix(Rgb::BLACK, 0.18);
        let (ink_hi, ink_lo) = ink(panel);
        let tape = g.tape;
        let col = w::track_color(t.color, pal);
        c.gradient(
            tape,
            1.0,
            Rgb(232, 220, 186).mix(col, 0.28),
            Rgb(214, 200, 162).mix(col, 0.32),
        );
        let sel = ctx.ui.is_picked(t.id);
        w::text_in(
            c,
            tape.shrink(3.0),
            Face::Sans,
            11.0,
            Align::Center,
            if sel {
                Rgb(150, 30, 20)
            } else {
                Rgb(30, 30, 60)
            },
            0.9,
            &w::track_name(t),
        );
        let n = ctx.project.vca_members(t.id).count();
        let y = tape.bottom() + 8.0;
        w::text_in(
            c,
            R::new(g.all.x + 4.0, y, g.all.w - 8.0, 12.0),
            Face::Sans,
            8.0,
            Align::Center,
            ink_hi,
            0.95,
            "VCA",
        );
        w::text_in(
            c,
            R::new(g.all.x + 4.0, y + 13.0, g.all.w - 8.0, 12.0),
            Face::Sans,
            7.0,
            Align::Center,
            ink_lo,
            0.9,
            &match n {
                1 => "1 CHANNEL".to_string(),
                n => format!("{n} CHANNELS"),
            },
        );
        for (ctl, r, cap) in &g.ctls {
            match *ctl {
                Ctl::Fader => {
                    let hot = matches!(&self.drag, Some(Drag::Track { track, ctl: Ctl::Fader, .. }) if *track == t.id);
                    desk_fader(c, *r, t.volume_db, (ink_hi, ink_lo), hot);
                }
                Ctl::Mute => self.cap_button(c, *r, t.mute, *cap, "M"),
                Ctl::Solo => self.cap_button(c, *r, t.solo, *cap, "S"),
                _ => {}
            }
        }
        c.text(
            Face::Mono,
            7.5,
            g.db.cx(),
            g.db.y,
            Align::Center,
            ink_hi,
            0.9,
            &w::db_text(t.volume_db),
        );
    }

    fn draw_strip(&self, c: &mut Canvas, g: &StripL, t: &Track, ctx: &Ctx) {
        if t.kind == TrackKind::Vca {
            return self.draw_vca(c, g, t, ctx);
        }
        let pal = ctx.pal;
        let desk = ctx.project.master.desk;
        let v = self.values(t, desk);
        let model = (v[sp::MODEL] as usize).min(sp::MODELS.len() - 1);
        let out_of_desk = desk_out(t);
        let panel = panel_color(model);
        let (ink_hi, ink_lo) = ink(panel);
        let sel = ctx.ui.is_picked(t.id);
        let a = R::new(
            g.all.x,
            g.vu.bottom() + 4.0,
            g.all.w,
            g.all.bottom() - g.vu.bottom() - 4.0,
        );
        // The channel's panel: brushed with a soft sheen, screws, a seam.
        c.gradient(
            a,
            0.0,
            panel.mix(Rgb::WHITE, 0.08),
            panel.mix(Rgb::BLACK, 0.12),
        );
        c.rect(
            R::new(a.x + a.w * 0.15, a.y, a.w * 0.2, a.h),
            Rgb::WHITE,
            0.025,
        );
        c.rect(R::new(a.x, a.y, 1.0, a.h), Rgb::WHITE, 0.10);
        c.rect(R::new(a.right() - 1.0, a.y, 1.0, a.h), Rgb::BLACK, 0.5);
        for y in [a.y + 5.0, a.bottom() - 5.0] {
            c.circle(a.x + 5.0, y, 1.8, Rgb(20, 20, 20), 0.6);
            c.circle(a.right() - 5.0, y, 1.8, Rgb(20, 20, 20), 0.6);
        }
        // The meter's housing (the needle is the overlay's).
        vu_face(c, g.vu, panel, Self::strip_slot(t).is_some());
        // Scribble strip: masking tape in the track's colour.
        let col = w::track_color(t.color, pal);
        let tape = g.tape;
        c.rect(
            R::new(tape.x + 1.0, tape.y + 2.0, tape.w, tape.h),
            Rgb::BLACK,
            0.25,
        );
        c.gradient(
            tape,
            1.0,
            Rgb(232, 220, 186).mix(col, 0.28),
            Rgb(214, 200, 162).mix(col, 0.32),
        );
        // Torn ends.
        for k in 0..5 {
            let yy = tape.y + k as f32 * tape.h / 5.0;
            c.rect(R::new(tape.x - 1.0, yy, 2.0, tape.h / 10.0), panel, 1.0);
            c.rect(
                R::new(tape.right() - 1.0, yy + tape.h / 10.0, 2.0, tape.h / 10.0),
                panel,
                1.0,
            );
        }
        // 1.5.0 left: the edit group's tag on the tape's left end; the
        // name keeps the rest.
        let mut name_r = tape.shrink(3.0);
        if let Some(gid) = t.x.group {
            let tw = w::group_tag(c, tape.x + 3.0, tape.cy(), gid, ctx.status.groups_off, pal);
            name_r.x += tw + 2.0;
            name_r.w -= tw + 2.0;
        }
        w::text_in(
            c,
            name_r,
            Face::Sans,
            11.0,
            Align::Center,
            if sel {
                Rgb(150, 30, 20)
            } else {
                Rgb(30, 30, 60)
            },
            0.9,
            &w::track_name(t),
        );
        // The rest of the controls.
        let p = sp::PARAMS;
        for (y, title, _) in &g.titles {
            c.rect(R::new(a.x + 4.0, *y + 4.0, a.w - 8.0, 1.0), ink_lo, 0.35);
            c.text_spaced(
                Face::Sans,
                7.0,
                a.x + 6.0,
                *y - 1.0,
                Align::Left,
                ink_hi,
                0.9,
                title,
                0.8,
            );
        }
        for (ctl, r, cap) in &g.ctls {
            let hot = self.hover == Some((t.id, *ctl))
                || matches!(&self.drag, Some(Drag::Strip { track, i, .. }) if *track == t.id && Ctl::Strip(*i) == *ctl);
            match *ctl {
                Ctl::Strip(i)
                    if matches!(p[i].kind, Kind::Toggle | Kind::Choice(_)) && r.h < 14.0 =>
                {
                    let on = v[i] > 0.5;
                    let (label, col) = match i {
                        sp::PHASE => ("Ø", Rgb(230, 70, 50)),
                        sp::AUTO_GAIN => ("AUTO", Rgb(236, 168, 52)),
                        _ => ("IN", Rgb(230, 70, 50)),
                    };
                    self.cap_button(c, *r, on, col, label);
                }
                Ctl::Strip(i) => {
                    let pi = &p[i];
                    let n = pi.to_normalized(v[i]);
                    let bip = pi.min < 0.0 && pi.max > 0.0;
                    let off = out_of_desk
                        || match i {
                            sp::HPF => v[i] <= sp::HPF_OFF + 0.01,
                            sp::LPF => v[i] >= sp::LPF_OFF - 0.01,
                            sp::GATE => v[i] <= sp::GATE_OFF + 0.01,
                            sp::GATE_RANGE => v[sp::GATE] <= sp::GATE_OFF + 0.01,
                            _ => crate::strip::auto_in_index(i).is_some_and(|sw| v[sw] < 0.5),
                        };
                    self.knob(c, *r, *cap, n, bip, off, (ink_hi, ink_lo), hot);
                    if r.w >= 18.0 {
                        c.text(
                            Face::Sans,
                            KNOB_LABEL,
                            r.cx(),
                            r.bottom() + 0.5,
                            Align::Center,
                            ink_hi,
                            if off { 0.5 } else { 1.0 },
                            pi.short,
                        );
                    }
                }
                Ctl::Send(k) => match t.sends.get(k) {
                    Some(s) => {
                        self.knob(
                            c,
                            *r,
                            *cap,
                            w::fader_pos(s.level_db),
                            false,
                            false,
                            (ink_hi, ink_lo),
                            hot,
                        );
                        // 1.6.6 mix: the bus's short name (VERB, DLY)
                        // under the knob, PRE marked.
                        let mut name = ctx
                            .project
                            .track(s.to)
                            .map(|b| super::inserts::short_bus(&w::track_name(b)))
                            .unwrap_or_default();
                        if s.pre {
                            name.push_str(" PRE");
                        }
                        w::text_in(
                            c,
                            R::new(r.x - 6.0, r.bottom() - 0.5, r.w + 12.0, 8.0),
                            Face::Sans,
                            6.5,
                            Align::Center,
                            ink_hi,
                            0.95,
                            &name,
                        );
                    }
                    None => {
                        // 1.6.6 mix: an empty send: a faint ring with a
                        // "+" (a click offers a return or a bus).
                        c.ring(
                            r.cx(),
                            r.cy(),
                            r.w * 0.3,
                            ink_lo,
                            if hot { 0.7 } else { 0.35 },
                            1.0,
                        );
                        c.text(
                            Face::Sans,
                            8.0,
                            r.cx(),
                            r.cy() - 5.0,
                            Align::Center,
                            ink_lo,
                            if hot { 0.9 } else { 0.5 },
                            "+",
                        );
                    }
                },
                Ctl::Pan => {
                    self.knob(
                        c,
                        *r,
                        *cap,
                        (t.pan + 1.0) * 0.5,
                        true,
                        false,
                        (ink_hi, ink_lo),
                        hot,
                    );
                    c.text(
                        Face::Sans,
                        6.5,
                        r.x - 8.0,
                        r.cy() - 4.0,
                        Align::Center,
                        ink_lo,
                        0.9,
                        "L",
                    );
                    c.text(
                        Face::Sans,
                        6.5,
                        r.right() + 8.0,
                        r.cy() - 4.0,
                        Align::Center,
                        ink_lo,
                        0.9,
                        "R",
                    );
                }
                Ctl::Mute => self.cap_button(c, *r, t.mute, *cap, "M"),
                Ctl::Solo => self.cap_button(c, *r, t.solo, *cap, "S"),
                Ctl::Model => {
                    c.rrect(*r, 2.0, Rgb::BLACK, 0.35);
                    w::text_in(
                        c,
                        *r,
                        Face::Sans,
                        7.0,
                        Align::Center,
                        if Self::strip_slot(t).is_some() {
                            ink_hi
                        } else {
                            ink_lo
                        },
                        0.9,
                        &if t.kind == TrackKind::Bus {
                            format!("BUS · {}", sp::MODELS[model].to_uppercase())
                        } else {
                            sp::MODELS[model].to_uppercase()
                        },
                    );
                }
                Ctl::Fader => {
                    let hot = matches!(&self.drag, Some(Drag::Track { track, ctl: Ctl::Fader, .. }) if *track == t.id);
                    desk_fader(c, *r, t.volume_db, (ink_hi, ink_lo), hot);
                }
                Ctl::Desk => {
                    // Lit while the desk works on the channel (like the
                    // IN caps); OUT, dark, while it is bypassed.
                    let has = Self::strip_slot(t).is_some();
                    self.cap_button(
                        c,
                        *r,
                        has && !out_of_desk,
                        *cap,
                        if out_of_desk { "OUT" } else { "DESK" },
                    );
                }
                Ctl::EqCurve => {
                    eq_curve(c, *r, &v, model, out_of_desk || v[sp::EQ_IN] < 0.5);
                }
                Ctl::Arm => self.cap_button(c, *r, t.arm, *cap, "ARM"),
                Ctl::Monitor => {
                    let (on, label) = match t.monitor {
                        Monitor::Auto => (false, "MON A"),
                        Monitor::On => (true, "MON"),
                        Monitor::Off => (false, "MON OFF"),
                    };
                    self.cap_button(c, *r, on, *cap, label);
                }
                Ctl::Output => {
                    c.text_spaced(
                        Face::Sans,
                        6.5,
                        r.x,
                        r.y - 10.0,
                        Align::Left,
                        ink_hi,
                        0.9,
                        "OUTPUT",
                        0.8,
                    );
                    c.rrect(*r, 2.5, Rgb::BLACK, 0.45);
                    c.rrect_stroke(*r, 2.5, ink_lo, 0.5, 1.0);
                    let to = t
                        .output
                        .and_then(|b| ctx.project.track(b))
                        .map(|b| w::track_name(b))
                        .unwrap_or_else(|| "MASTER".into());
                    w::text_in(
                        c,
                        r.shrink(2.0),
                        Face::Sans,
                        7.5,
                        Align::Center,
                        Rgb(226, 222, 210),
                        0.95,
                        &to,
                    );
                }
                Ctl::Fx(k) => {
                    if let Some(sl) = inserts(t).get(k) {
                        if k == 0 && g.wide {
                            c.text_spaced(
                                Face::Sans,
                                6.5,
                                r.x - 14.0,
                                r.y - 10.0,
                                Align::Left,
                                ink_hi,
                                0.9,
                                "INSERTS",
                                0.8,
                            );
                        }
                        // 1.6.5 ui: the insert being dragged to a new place.
                        let moving = matches!(&self.drag,
                            Some(Drag::Fx { track, k: dk, .. }) if *track == t.id && *dk == k);
                        c.rrect(*r, 2.0, Rgb::BLACK, if hot || moving { 0.5 } else { 0.32 });
                        if moving {
                            c.rrect_stroke(*r, 2.0, ink_hi, 0.8, 1.0);
                        }
                        // 1.6.6 mix: what kind of effect it is.
                        super::inserts::draw_mark(c, *r, &sl.plugin, !sl.bypass);
                        let full = crate::plugins::find(&sl.plugin)
                            .map(|e| e.name.to_string())
                            .unwrap_or_else(|| sl.plugin.clone())
                            .to_uppercase();
                        // A normal channel shows the short name (RIG,
                        // COMP); the wide one the whole of it.
                        let name = if g.wide {
                            full.clone()
                        } else {
                            super::record::short_plugin_name(&full).to_string()
                        };
                        w::text_in(
                            c,
                            R::new(r.x + 6.0, r.y + 2.0, r.w - 8.0, r.h - 4.0),
                            Face::Sans,
                            7.5,
                            Align::Left,
                            Rgb(226, 222, 210),
                            if sl.bypass { 0.45 } else { 0.95 },
                            &name.to_uppercase(),
                        );
                    }
                }
                Ctl::FxAdd if r.h < 12.0 => {
                    // The "+" on the INSERTS title line.
                    c.rrect(*r, 2.0, Rgb::BLACK, if hot { 0.55 } else { 0.35 });
                    c.text(
                        Face::Sans,
                        9.0,
                        r.cx(),
                        r.y - 1.5,
                        Align::Center,
                        ink_hi,
                        0.95,
                        "+",
                    );
                }
                Ctl::FxAdd => {
                    // An empty INSERTS section: a faint place to add one.
                    c.rrect_stroke(*r, 2.0, ink_lo, if hot { 0.8 } else { 0.4 }, 1.0);
                    w::text_in(
                        c,
                        r.shrink(2.0),
                        Face::Sans,
                        7.0,
                        Align::Center,
                        ink_hi,
                        if hot { 0.9 } else { 0.5 },
                        "+ INSERT",
                    );
                }
                Ctl::FxMore => {
                    let n = inserts(t).len();
                    let shown = g
                        .ctls
                        .iter()
                        .filter(|(c2, _, _)| matches!(c2, Ctl::Fx(_)))
                        .count();
                    c.rrect(*r, 2.0, Rgb::BLACK, if hot { 0.5 } else { 0.32 });
                    w::text_in(
                        c,
                        r.shrink(2.0),
                        Face::Sans,
                        7.5,
                        Align::Center,
                        Rgb(226, 222, 210),
                        0.9,
                        &format!("+{} MORE", n.saturating_sub(shown)),
                    );
                }
                Ctl::FxBypass(k) => {
                    if let Some(sl) = inserts(t).get(k) {
                        // Lit amber while the insert is bypassed.
                        c.rrect(*r, 2.0, Rgb::BLACK, 0.5);
                        if sl.bypass {
                            c.rrect(r.shrink(1.5), 1.5, Rgb(236, 168, 52), 0.95);
                        } else {
                            c.rrect(r.shrink(1.5), 1.5, Rgb(64, 142, 86), 0.9);
                        }
                    }
                }
                Ctl::Tape | Ctl::Meter => {}
            }
        }
        // 1.6.5 ui: where a dragged insert lands.
        if let Some(Drag::Fx {
            track,
            to,
            moved: true,
            ..
        }) = &self.drag
        {
            if *track == t.id {
                let rows: Vec<R> = g
                    .ctls
                    .iter()
                    .filter(|(c2, _, _)| matches!(c2, Ctl::Fx(_)))
                    .map(|(_, rr, _)| *rr)
                    .collect();
                if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
                    let ly = rows
                        .get(*to)
                        .map(|rr| rr.y - 1.5)
                        .unwrap_or(last.bottom() + 0.5);
                    c.rect(
                        R::new(first.x - 13.0, ly, last.right() - first.x + 13.0, 2.0),
                        Rgb(236, 168, 52),
                        0.95,
                    );
                }
            }
        }
        // The fader's level in dB under it.
        c.text(
            Face::Sans,
            7.5,
            g.db.cx(),
            g.db.y,
            Align::Center,
            ink_hi,
            0.9,
            &format!("{} dB", w::db_text(t.volume_db)),
        );
        // A frozen channel: greyed, and it says why nothing moves.
        if t.frozen.is_some() {
            let top = g.tape.bottom() + 2.0;
            let fr = R::new(a.x + 2.0, top, a.w - 4.0, g.fader.y - top);
            c.rect(fr, Rgb(70, 72, 78), 0.62);
            let plate = R::new(fr.x + 4.0, fr.cy() - 16.0, fr.w - 8.0, 32.0);
            c.rrect(plate, 3.0, Rgb(22, 24, 30), 0.92);
            c.rrect_stroke(plate, 3.0, Rgb(120, 170, 230), 0.8, 1.0);
            w::text_in(
                c,
                R::new(plate.x, plate.y + 3.0, plate.w, 13.0),
                Face::Sans,
                9.0,
                Align::Center,
                Rgb(150, 196, 240),
                1.0,
                "FROZEN",
            );
            w::text_in(
                c,
                R::new(plate.x + 2.0, plate.y + 16.0, plate.w - 4.0, 12.0),
                Face::Sans,
                7.0,
                Align::Center,
                Rgb(200, 206, 214),
                0.9,
                "unfreeze to change",
            );
        }
        // The GR meter's face (the needle is the overlay's).
        if g.gr.w > 0.0 {
            gr_face(c, g.gr);
        }
        // Hover: the value on a little label above the control.
        if let Some((tid, ctl)) = self.hover {
            if tid == t.id {
                if let Some((_, r, _)) = g.ctls.iter().find(|(k, _, _)| *k == ctl) {
                    let text = match ctl {
                        Ctl::Strip(i) => format!("{} {}", p[i].name, value_text(&p[i], v[i])),
                        Ctl::Pan => format!("Pan {:.0}", t.pan * 100.0),
                        Ctl::Send(k) => t
                            .sends
                            .get(k)
                            .map(|s| {
                                format!(
                                    "Send {} dB {} · Alt+click: {}",
                                    w::db_text(s.level_db),
                                    if s.pre { "pre" } else { "post" },
                                    if s.pre { "post" } else { "pre" }
                                )
                            })
                            .unwrap_or_else(|| {
                                "Click: a new reverb or delay return, or a bus".into()
                            }),
                        Ctl::Fader => format!("{} dB", w::db_text(t.volume_db)),
                        Ctl::Model => "Desk model: click for the next, Shift+click back".into(),
                        Ctl::Tape => {
                            if g.wide {
                                "Click: narrow again · right-click: the track menu".into()
                            } else {
                                "Click: wider (more of the strip) · right-click: the track menu"
                                    .into()
                            }
                        }
                        Ctl::Desk => {
                            if Self::strip_slot(t).is_none() {
                                "The desk comes with the first knob you turn".into()
                            } else if out_of_desk {
                                "The desk is OUT on this channel: click to hear it again".into()
                            } else {
                                "Click: this channel without the desk (A/B)".into()
                            }
                        }
                        Ctl::Meter => "Clip LED: click to forget it".into(),
                        Ctl::EqCurve => "The EQ and filters as they sound".into(),
                        Ctl::Arm => "Record arm".into(),
                        Ctl::Monitor => "Monitoring: AUTO (when armed), ON, OFF".into(),
                        Ctl::Output => "Output: click for the next bus".into(),
                        Ctl::Fx(k) => inserts(t)
                            .get(k)
                            .map(|sl| {
                                format!(
                                    "{}: click to open, drag to move, right-click: menu{}",
                                    crate::plugins::find(&sl.plugin)
                                        .map(|e| e.name)
                                        .unwrap_or("Insert"),
                                    if sl.bypass { " (bypassed)" } else { "" }
                                )
                            })
                            .unwrap_or_default(),
                        Ctl::FxBypass(_) => "Bypass the insert".into(),
                        Ctl::FxAdd => "Add an insert".into(),
                        Ctl::FxMore => "Every insert of this channel (the FX panel)".into(),
                        Ctl::Mute => "Mute".into(),
                        Ctl::Solo => "Solo".into(),
                    };
                    if !text.is_empty() {
                        w::tooltip(c, *r, g.all, pal, &text);
                    }
                }
            }
        }
    }

    fn draw_master(&self, c: &mut Canvas, m: &MasterL, ctx: &Ctx) {
        let pal = ctx.pal;
        let ms = &ctx.project.master;
        let h = ms.heat;
        let desk = ms.desk as usize;
        let panel = panel_color(desk).mix(Rgb::BLACK, 0.12);
        let (ink_hi, ink_lo) = ink(panel);
        let a = R::new(
            m.all.x,
            m.vu[0].bottom() + 4.0,
            m.all.w,
            m.all.bottom() - m.vu[0].bottom() - 4.0,
        );
        c.gradient(
            a,
            0.0,
            panel.mix(Rgb::WHITE, 0.06),
            panel.mix(Rgb::BLACK, 0.2),
        );
        c.rect(R::new(a.x, a.y, 2.0, a.h), Rgb::BLACK, 0.6);
        for (k, r) in m.vu.iter().enumerate() {
            vu_face(c, *r, panel, true);
            c.text(
                Face::Sans,
                6.5,
                r.x + 6.0,
                r.bottom() - 11.0,
                Align::Left,
                Rgb(60, 40, 20),
                0.8,
                if k == 0 { "L" } else { "R" },
            );
        }
        // Desk model plate.
        c.rrect(m.desk, 3.0, Rgb::BLACK, 0.45);
        w::text_in(
            c,
            m.desk,
            Face::Sans,
            9.5,
            Align::Center,
            ink_hi,
            1.0,
            &format!("DESK: {}", sp::MODELS[desk].to_uppercase()),
        );
        w::text_in(
            c,
            m.all_strips,
            Face::Sans,
            7.5,
            Align::Center,
            ink_lo,
            0.9,
            "SET EVERY CHANNEL TO THIS DESK",
        );
        c.rrect_stroke(m.all_strips, 2.0, ink_lo, 0.35, 1.0);
        // HEAT: the big knob, a red glow as it turns up.
        let hot = matches!(&self.drag, Some(Drag::Heat { what: 0, .. }));
        c.text_spaced(
            Face::Sans,
            10.0,
            m.heat.cx(),
            m.heat.y - 15.0,
            Align::Center,
            ink_hi,
            1.0,
            "HEAT",
            2.0,
        );
        if h.on() {
            c.circle(
                m.heat.cx(),
                m.heat.cy(),
                m.heat.w * 0.62,
                Rgb(255, 80, 30),
                0.08 + 0.22 * h.amount,
            );
        }
        self.knob(
            c,
            m.heat,
            Rgb(170, 40, 30),
            h.amount,
            false,
            false,
            (ink_hi, ink_lo),
            hot,
        );
        c.text(
            Face::Mono,
            9.0,
            m.heat.cx(),
            m.heat.bottom() + 4.0,
            Align::Center,
            if h.on() { Rgb(255, 140, 90) } else { ink_lo },
            1.0,
            &if h.on() {
                format!("{:.0}%", h.amount * 100.0)
            } else {
                "OFF".into()
            },
        );
        for (r, label, n, bip, what) in [
            (m.tone, "TONE", (h.tone + 1.0) * 0.5, true, 1u8),
            (m.drift, "DRIFT", h.drift, false, 2u8),
        ] {
            let hot = matches!(&self.drag, Some(Drag::Heat { what: w2, .. }) if *w2 == what);
            c.text_spaced(
                Face::Sans,
                7.5,
                r.cx(),
                r.y - 11.0,
                Align::Center,
                ink_hi,
                0.9,
                label,
                1.0,
            );
            self.knob(c, r, GREY, n, bip, !h.on(), (ink_hi, ink_lo), hot);
        }
        c.text(
            Face::Sans,
            6.5,
            m.tone.x - 6.0,
            m.tone.bottom() + 1.0,
            Align::Center,
            ink_lo,
            0.9,
            "WARM",
        );
        c.text(
            Face::Sans,
            6.5,
            m.tone.right() + 6.0,
            m.tone.bottom() + 1.0,
            Align::Center,
            ink_lo,
            0.9,
            "BRIGHT",
        );
        self.cap_button(c, m.noise, h.noise, Rgb(230, 190, 80), "NOISE");
        self.cap_button(c, m.xtalk, h.crosstalk, Rgb(230, 190, 80), "XTALK");
        self.cap_button(c, m.compare, self.compare, Rgb(110, 200, 240), "A/B");
        // The master fader and the limiter.
        let hot = matches!(&self.drag, Some(Drag::MasterFader { .. }));
        desk_fader(c, m.fader, ms.volume_db, (ink_hi, ink_lo), hot);
        // 1.6.3 edmix: its level, like every channel's.
        c.text(
            Face::Sans,
            7.5,
            m.db.cx(),
            m.db.y,
            Align::Center,
            ink_hi,
            0.9,
            &format!("{} dB", w::db_text(ms.volume_db)),
        );
        self.cap_button(c, m.limiter, ms.limiter, pal.accent, "LIMITER");
        w::button(c, m.export, pal, "EXPORT", false, false);
        w::button(c, m.presets, pal, "MASTER...", false, !ms.look.is_empty());
    }

    /// The needles (VU per channel, the master pair, GR).
    pub fn overlay(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) -> Vec<R> {
        let now = Instant::now();
        let dt = self
            .last_tick
            .get()
            .map(|t| now.duration_since(t).as_secs_f32())
            .unwrap_or(0.016)
            .clamp(0.001, 0.1);
        self.last_tick.set(Some(now));
        let mut out = Vec::new();
        let mut needles = self.needles.borrow_mut();
        let a = self.area(r, ctx.ui.wood.is_some());
        for (i, g) in self.strips(r, ctx) {
            let t = &ctx.project.tracks[i];
            // 1.6.1 route: a VCA fader has no meter.
            if t.kind == TrackKind::Vca {
                continue;
            }
            let m = ctx.status.meters.iter().find(|m| m.id == t.id);
            // The input only for armed or monitoring tracks.
            let (l, rr, _) = w::track_level(t, m);
            let lvl = l.max(rr);
            // A peak reading of program sits about 3 dB over its average.
            let n = needles.entry((t.id, 0)).or_default();
            n.step(vu_pos(lvl * 0.7), dt);
            if lvl > 1.0 {
                n.peak_at = Some(now);
            }
            let peak = n
                .peak_at
                .is_some_and(|p| now.duration_since(p).as_millis() < 600);
            let n = *n;
            if g.vu.x >= a.x - 1.0 && g.vu.right() <= a.right() + 1.0 {
                vu_needle(c, g.vu, n.pos, peak);
                out.push(g.vu);
            }
            // The clip LED (latched) and the colour LED beside Drive.
            if lvl >= 1.0 {
                self.clips.borrow_mut().insert(t.id);
            }
            let clipped = self.clips.borrow().contains(&t.id);
            let cl = R::new(g.vu.x + 4.0, g.vu.y + 4.0, 7.0, 7.0);
            if g.vu.x >= a.x - 1.0 && g.vu.right() <= a.right() + 1.0 {
                led(c, cl, Rgb(240, 50, 40), if clipped { 1.0 } else { 0.0 });
                out.push(cl);
            }
            if let Some((_, dr, _)) = g.ctls.iter().find(|(k, _, _)| *k == Ctl::Strip(sp::DRIVE)) {
                let lr = R::new(dr.right() + 1.0, dr.y + 1.0, 6.0, 6.0);
                let harm = m.map(|m| m.harm).unwrap_or(-120.0);
                // -70 dB of harmonics is dark, -20 dB fully lit.
                let glow = if desk_out(t) || t.frozen.is_some() {
                    0.0
                } else {
                    ((harm + 70.0) / 50.0).clamp(0.0, 1.0)
                };
                self.leds.borrow_mut().insert(t.id, (glow * 12.0) as u8);
                if lr.x >= a.x && lr.right() <= a.right() {
                    led(c, lr, Rgb(255, 150, 40), glow);
                    out.push(lr);
                }
            }
            if g.gr.w > 0.0 {
                let gr = m.map(|m| m.gr).unwrap_or(0.0);
                let gn = needles.entry((t.id, 1)).or_default();
                gn.step((gr / 20.0).clamp(0.0, 1.0), dt);
                let gp = gn.pos;
                if g.gr.x >= a.x && g.gr.right() <= a.right() {
                    gr_needle(c, g.gr, gp);
                    out.push(g.gr);
                }
            }
        }
        let m = self.master(r, ctx);
        for k in 0..2 {
            let n = needles.entry((0, 2 + k as u8)).or_default();
            let lvl = ctx.status.master[k];
            n.step(vu_pos(lvl * 0.7), dt);
            if lvl > 0.98 {
                n.peak_at = Some(now);
            }
            let peak = n
                .peak_at
                .is_some_and(|p| now.duration_since(p).as_millis() < 600);
            vu_needle(c, m.vu[k], n.pos, peak);
            out.push(m.vu[k]);
        }
        out
    }

    pub fn overlay_look(&self) -> u64 {
        let mut h: u64 = 11;
        for (k, v) in self.leds.borrow().iter() {
            h = h.wrapping_add((*k as u64 + 1).wrapping_mul(*v as u64 + 7));
        }
        h = h.wrapping_add(self.clips.borrow().len() as u64 * 977);
        for n in self.needles.borrow().values() {
            h = h
                .wrapping_mul(31)
                .wrapping_add((n.pos * 2000.0) as i64 as u64);
        }
        h
    }

    // ------------------------------------------------------------- events

    fn hit(&self, r: R, ctx: &Ctx, x: f32, y: f32) -> Option<(u32, Ctl, R)> {
        for (i, g) in self.strips(r, ctx) {
            if !g.all.contains(x, y) {
                continue;
            }
            let id = ctx.project.tracks[i].id;
            let vca = ctx.project.tracks[i].kind == TrackKind::Vca;
            for (ctl, cr, _) in &g.ctls {
                // 1.6.1 route: a VCA fader answers on its fader, mute,
                // solo and tape only.
                if vca && !matches!(ctl, Ctl::Fader | Ctl::Mute | Ctl::Solo | Ctl::Tape) {
                    continue;
                }
                let grow = if matches!(ctl, Ctl::Fader) { 0.0 } else { 3.0 };
                if cr.grow(grow).contains(x, y) {
                    return Some((id, *ctl, *cr));
                }
            }
            return None;
        }
        None
    }

    fn strip_value(&self, ctx: &Ctx, track: u32, i: usize) -> f32 {
        ctx.project
            .track(track)
            .map(|t| self.values(t, ctx.project.master.desk)[i])
            .unwrap_or(sp::PARAMS[i].default)
    }

    fn set_strip(&self, track: u32, i: usize, v: f32, g: ParamGesture, out: &mut Vec<Action>) {
        let v = sp::PARAMS[i].sanitize(v);
        let now = Instant::now();
        let mut over = self.over.borrow_mut();
        over.insert((track, i), (v, now));
        // The engine turns the section in (DYN, EQ): show it lit at once.
        if g != ParamGesture::End {
            if let Some(sw) = crate::strip::auto_in_index(i) {
                over.insert((track, sw), (1.0, now));
            }
        }
        drop(over);
        out.push(Action::Send(ToEngine::StripParam {
            track,
            param: sp::PARAMS[i].key.into(),
            value: v,
            gesture: g,
        }));
    }

    fn heat_op(h: Heat) -> Action {
        Action::Op(Op::SetMaster {
            field: MasterField::Heat(h),
        })
    }

    pub fn mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        match m.ev {
            MouseEv::Down { button, double } => self.down(m, button, double, r, ctx, out),
            MouseEv::Drag => self.dragged(m, r, ctx, out),
            MouseEv::Up { .. } => {
                match self.drag.take() {
                    Some(Drag::Strip { track, i, .. }) => {
                        let v = self.strip_value(ctx, track, i);
                        self.set_strip(track, i, v, ParamGesture::End, out);
                    }
                    Some(Drag::Track { track, ctl, .. }) => {
                        let param = match ctl {
                            Ctl::Fader => Some(format!("volume:{track}")),
                            Ctl::Pan => Some(format!("pan:{track}")),
                            Ctl::Send(i) => Some(format!("send:{track}:{i}")),
                            _ => None,
                        };
                        if let Some(param) = param {
                            out.push(Action::Send(ToEngine::Touch {
                                slot: 0,
                                param,
                                on: false,
                            }));
                        }
                    }
                    Some(Drag::Fx {
                        track,
                        k,
                        to,
                        moved,
                        ..
                    }) => {
                        if let Some(t) = ctx.project.track(track) {
                            let ins = inserts(t);
                            if !moved {
                                if let Some(sl) = ins.get(k) {
                                    out.push(Action::Send(ToEngine::OpenEditor {
                                        slot: sl.id,
                                        toggle: true,
                                    }));
                                }
                            } else if let Some(index) = insert_move_index(&t.fx, k, to) {
                                out.push(Action::Op(Op::MoveSlot {
                                    id: ins[k].id,
                                    index,
                                }));
                            }
                        }
                    }
                    Some(Drag::MasterFader { .. }) => out.push(Action::Send(ToEngine::Touch {
                        slot: 0,
                        param: "volume:0".into(),
                        on: false,
                    })),
                    _ => {}
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Wheel { dx, dy } => {
                if dy != 0.0 && !m.mods.shift {
                    if let Some((track, ctl, _)) = self.hit(r, ctx, m.x, m.y) {
                        let fine = if m.mods.ctrl { 0.2 } else { 1.0 };
                        match ctl {
                            Ctl::Strip(i) if matches!(sp::PARAMS[i].kind, Kind::Float { .. }) => {
                                let p = &sp::PARAMS[i];
                                let n = p.to_normalized(self.strip_value(ctx, track, i))
                                    + dy * 0.02 * fine;
                                self.set_strip(
                                    track,
                                    i,
                                    p.from_normalized(n.clamp(0.0, 1.0)),
                                    ParamGesture::Single,
                                    out,
                                );
                                out.push(Action::Redraw);
                                return true;
                            }
                            Ctl::Fader => {
                                if let Some(t) = ctx.project.track(track) {
                                    let db = (t.volume_db.max(-60.0) + dy * 0.5 * fine)
                                        .clamp(-60.0, 6.0);
                                    out.push(Action::Op(Op::SetTrack {
                                        id: track,
                                        field: TrackField::Volume(db),
                                    }));
                                    return true;
                                }
                            }
                            Ctl::Pan => {
                                if let Some(t) = ctx.project.track(track) {
                                    out.push(Action::Op(Op::SetTrack {
                                        id: track,
                                        field: TrackField::Pan(
                                            (t.pan + dy * 0.05 * fine).clamp(-1.0, 1.0),
                                        ),
                                    }));
                                    return true;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                let d = if dx != 0.0 { dx } else { -dy };
                self.scroll += d * 60.0;
                out.push(Action::Redraw);
                true
            }
            MouseEv::Move => {
                let h = self.hit(r, ctx, m.x, m.y).map(|(t, c, _)| (t, c));
                if h != self.hover {
                    self.hover = h;
                    out.push(Action::Redraw);
                }
                false
            }
            MouseEv::Leave => {
                if self.hover.take().is_some() {
                    out.push(Action::Redraw);
                }
                false
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        r: R,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        let a = self.area(r, ctx.ui.wood.is_some());
        if self.content(ctx, a) > a.w && y > a.bottom() - 12.0 && a.contains(x, y) {
            self.drag = Some(Drag::Bar {
                x0: x,
                s0: self.scroll,
            });
            return true;
        }
        let ms = self.master(r, ctx);
        if ms.all.contains(x, y) {
            return self.master_down(m, double, &ms, ctx, out);
        }
        // 1.6.3 edmix: + TRACK and + BUS on the free plate.
        if let Some(bay) = self.free_bay(r, ctx).filter(|b| b.contains(x, y)) {
            let bh = bridge_h(r.h);
            if let Some((t, b)) = super::mix::free_bay_buttons(bay, bay.y + bh + 30.0) {
                if button == 1 && (t.contains(x, y) || b.contains(x, y)) {
                    super::mix::free_bay_act(b.contains(x, y), ctx, &self.reqs, out);
                }
            }
            return true;
        }
        // 1.6.2 folders: a folder channel's arrow shows or hides its
        // tracks' channels.
        if button == 1 {
            for (i, g) in self.strips(r, ctx) {
                let t = &ctx.project.tracks[i];
                if t.x.folder && console_fold_r(g.all).contains(x, y) {
                    out.push(Action::Op(Op::SetTrack {
                        id: t.id,
                        field: crate::ops::TrackField::MixCollapsed(!t.x.mix_closed),
                    }));
                    out.push(Action::Redraw);
                    return true;
                }
            }
        }
        let Some((track, ctl, _)) = self.hit(r, ctx, x, y) else {
            // A click on a channel's panel selects it.
            for (i, g) in self.strips(r, ctx) {
                if g.all.contains(x, y) {
                    out.push(Action::SelectTrack(Some(ctx.project.tracks[i].id)));
                    return true;
                }
            }
            return false;
        };
        // 1.6.5 tracks: Ctrl+click and Shift+click on a scribble strip
        // pick channels.
        if ctl == Ctl::Tape && button == 1 && (m.mods.ctrl || m.mods.shift) && !m.mods.alt {
            let order = super::folders_ui::mix_order(ctx.project);
            out.push(ctx.ui.pick_click(&order, track, m.mods.ctrl, m.mods.shift));
            out.push(Action::Redraw);
            return true;
        }
        if ctx.ui.track != Some(track) {
            out.push(Action::SelectTrack(Some(track)));
        }
        let Some(t) = ctx.project.track(track) else {
            return true;
        };
        let set = |f: TrackField| {
            Action::Op(Op::SetTrack {
                id: track,
                field: f,
            })
        };
        // 1.6.6 mix: an insert's menu.
        if button == 3 {
            if let Ctl::Fx(k) | Ctl::FxBypass(k) = ctl {
                if let Some(sl) = inserts(t).get(k) {
                    self.menu_req = Some(super::inserts::chip_menu(
                        ctx.project,
                        track,
                        sl,
                        &ctx.ui.picked(),
                        (x, y),
                        r,
                    ));
                    self.hover = None;
                }
                return true;
            }
        }
        // A frozen channel's strip sleeps: say so, never a dead knob.
        if t.frozen.is_some()
            && matches!(
                ctl,
                Ctl::Strip(_) | Ctl::Model | Ctl::Desk | Ctl::EqCurve | Ctl::FxBypass(_)
            )
        {
            out.push(Action::Say(crate::strip::FROZEN.into()));
            return true;
        }
        match ctl {
            Ctl::Meter => {
                self.clips.borrow_mut().remove(&track);
                out.push(Action::Redraw);
            }
            Ctl::EqCurve => {}
            Ctl::Desk => match Self::strip_slot(t) {
                Some(sl) => out.push(Action::Op(Op::BypassSlot {
                    id: sl.id,
                    on: !sl.bypass,
                })),
                None => out.push(Action::Say(
                    "The desk comes to this channel with the first knob you turn".into(),
                )),
            },
            Ctl::Arm => out.push(set(TrackField::Arm(!t.arm))),
            Ctl::Monitor => out.push(set(TrackField::Monitor(match t.monitor {
                Monitor::Auto => Monitor::On,
                Monitor::On => Monitor::Off,
                Monitor::Off => Monitor::Auto,
            }))),
            Ctl::Output => {
                // MASTER, then each bus it may feed, then MASTER again.
                let buses: Vec<u32> = ctx
                    .project
                    .tracks
                    .iter()
                    .filter(|b| b.kind == TrackKind::Bus && b.id != track)
                    .map(|b| b.id)
                    .collect();
                let next = match t.output.and_then(|o| buses.iter().position(|b| *b == o)) {
                    None => buses.first().copied(),
                    Some(k) => buses.get(k + 1).copied(),
                };
                if buses.is_empty() {
                    out.push(Action::Say("No bus yet: Ctrl+B adds one".into()));
                } else {
                    out.push(set(TrackField::Output(next)));
                }
            }
            Ctl::Fx(k) => {
                // Opened when let go without a drag (1.6.5 ui: a drag
                // moves it).
                if k < inserts(t).len() {
                    self.drag = Some(Drag::Fx {
                        track,
                        k,
                        y0: y,
                        to: k,
                        moved: false,
                    });
                }
            }
            Ctl::FxAdd => self.reqs.borrow_mut().push(Req::Open(PanelKind::Picker {
                track,
                instrument: false,
                index: None,
            })),
            Ctl::FxMore => self
                .reqs
                .borrow_mut()
                .push(Req::Open(PanelKind::Chain { track })),
            Ctl::FxBypass(k) => {
                if let Some(sl) = inserts(t).get(k) {
                    out.push(Action::Op(Op::BypassSlot {
                        id: sl.id,
                        on: !sl.bypass,
                    }));
                }
            }
            Ctl::Tape => {
                if double {
                    // 1.6.5 tracks: a double-click types a new name (the
                    // first click's width change is taken back).
                    self.big = if self.big == Some(track) {
                        None
                    } else {
                        Some(track)
                    };
                    out.push(Action::RenameTrack(track));
                } else {
                    self.big = if self.big == Some(track) {
                        None
                    } else {
                        Some(track)
                    };
                    out.push(Action::Redraw);
                }
            }
            Ctl::Model => {
                let cur = self.strip_value(ctx, track, sp::MODEL) as usize;
                let n = sp::MODELS.len();
                let next = if button == 3 || m.mods.shift {
                    (cur + n - 1) % n
                } else {
                    (cur + 1) % n
                };
                self.set_strip(track, sp::MODEL, next as f32, ParamGesture::Single, out);
                out.push(Action::Redraw);
            }
            Ctl::Mute => out.push(set(TrackField::Mute(!t.mute))),
            Ctl::Solo => out.push(set(TrackField::Solo(!t.solo))),
            Ctl::Strip(i) => {
                let p = &sp::PARAMS[i];
                let v = self.strip_value(ctx, track, i);
                match p.kind {
                    Kind::Toggle => self.set_strip(
                        track,
                        i,
                        if v > 0.5 { 0.0 } else { 1.0 },
                        ParamGesture::Single,
                        out,
                    ),
                    Kind::Choice(c) => self.set_strip(
                        track,
                        i,
                        ((v as usize + 1) % c.len()) as f32,
                        ParamGesture::Single,
                        out,
                    ),
                    Kind::Float { .. } => {
                        if double {
                            self.set_strip(track, i, p.default, ParamGesture::Single, out);
                        } else {
                            self.set_strip(track, i, v, ParamGesture::Begin, out);
                            self.drag = Some(Drag::Strip {
                                track,
                                i,
                                y0: y,
                                n0: p.to_normalized(v),
                            });
                        }
                    }
                }
                out.push(Action::Redraw);
            }
            Ctl::Pan | Ctl::Fader | Ctl::Send(_) => {
                if let Ctl::Send(k) = ctl {
                    if k >= t.sends.len() {
                        // 1.6.6 mix: an empty send: a new reverb or delay
                        // return, or a bus it does not feed yet.
                        self.menu_req =
                            Some(super::inserts::send_menu(ctx.project, t, (x, y + 8.0), r));
                        self.hover = None;
                        return true;
                    }
                }
                if let (Ctl::Send(k), true) = (ctl, m.mods.alt) {
                    if let Some(s) = t.sends.get(k) {
                        out.push(Action::Op(Op::SetSend {
                            track,
                            index: k,
                            level_db: s.level_db,
                            pre: !s.pre,
                        }));
                    }
                    return true;
                }
                if double {
                    let op = match ctl {
                        Ctl::Pan => Op::SetTrack {
                            id: track,
                            field: TrackField::Pan(0.0),
                        },
                        Ctl::Fader => Op::SetTrack {
                            id: track,
                            field: TrackField::Volume(0.0),
                        },
                        Ctl::Send(k) => Op::SetSend {
                            track,
                            index: k,
                            level_db: -12.0,
                            pre: t.sends[k].pre,
                        },
                        _ => unreachable!(),
                    };
                    out.push(Action::Op(op));
                    return true;
                }
                let (v0, param) = match ctl {
                    Ctl::Pan => (t.pan, format!("pan:{track}")),
                    Ctl::Fader => (w::fader_pos(t.volume_db), format!("volume:{track}")),
                    Ctl::Send(k) => (
                        w::fader_pos(t.sends[k].level_db),
                        format!("send:{track}:{k}"),
                    ),
                    _ => unreachable!(),
                };
                out.push(Action::Send(ToEngine::Touch {
                    slot: 0,
                    param,
                    on: true,
                }));
                self.drag = Some(Drag::Track {
                    track,
                    ctl,
                    y0: y,
                    v0,
                });
                out.push(Action::Redraw);
            }
        }
        true
    }

    fn master_down(
        &mut self,
        m: &Mouse,
        double: bool,
        g: &MasterL,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        let ms = &ctx.project.master;
        let mut h = ms.heat;
        if g.heat.grow(6.0).contains(x, y) {
            if double {
                h.amount = 0.0;
                out.push(Self::heat_op(h));
            } else {
                self.drag = Some(Drag::Heat {
                    what: 0,
                    y0: y,
                    v0: h.amount,
                });
            }
        } else if g.tone.grow(4.0).contains(x, y) {
            if double {
                h.tone = 0.0;
                out.push(Self::heat_op(h));
            } else {
                self.drag = Some(Drag::Heat {
                    what: 1,
                    y0: y,
                    v0: h.tone,
                });
            }
        } else if g.drift.grow(4.0).contains(x, y) {
            if double {
                h.drift = Heat::default().drift;
                out.push(Self::heat_op(h));
            } else {
                self.drag = Some(Drag::Heat {
                    what: 2,
                    y0: y,
                    v0: h.drift,
                });
            }
        } else if g.noise.contains(x, y) {
            h.noise = !h.noise;
            out.push(Self::heat_op(h));
        } else if g.xtalk.contains(x, y) {
            h.crosstalk = !h.crosstalk;
            out.push(Self::heat_op(h));
        } else if g.compare.contains(x, y) {
            self.compare = !self.compare;
            out.push(Action::Send(ToEngine::HeatCompare { on: self.compare }));
            out.push(Action::Say(if self.compare {
                "A/B: HEAT heard clean at the same loudness (export keeps HEAT)".into()
            } else {
                "A/B off: HEAT heard".into()
            }));
            out.push(Action::Redraw);
        } else if g.desk.contains(x, y) {
            let n = sp::MODELS.len() as u8;
            let next = if m.ev
                == (MouseEv::Down {
                    button: 3,
                    double: false,
                }) {
                (ms.desk + n - 1) % n
            } else {
                (ms.desk + 1) % n
            };
            out.push(Action::Op(Op::SetMaster {
                field: MasterField::Desk(next),
            }));
        } else if g.all_strips.contains(x, y) {
            // Every channel that has a strip takes the desk's model.
            for t in ctx.project.tracks.iter() {
                if Self::strip_slot(t).is_some() {
                    self.set_strip(t.id, sp::MODEL, ms.desk as f32, ParamGesture::Single, out);
                }
            }
            out.push(Action::Say(format!(
                "every channel strip is now {}",
                sp::MODELS[ms.desk as usize]
            )));
        } else if g.limiter.contains(x, y) {
            out.push(Action::Op(Op::SetMaster {
                field: MasterField::Limiter(!ms.limiter),
            }));
        } else if g.presets.contains(x, y) {
            // 1.8.0 master
            self.reqs
                .borrow_mut()
                .push(Req::Open(PanelKind::MasterPresets));
        } else if g.export.contains(x, y) {
            self.reqs.borrow_mut().push(Req::Open(PanelKind::Export));
        } else if g.fader.contains(x, y) {
            if double {
                out.push(Action::Op(Op::SetMaster {
                    field: MasterField::Volume(0.0),
                }));
            } else {
                out.push(Action::Send(ToEngine::Touch {
                    slot: 0,
                    param: "volume:0".into(),
                    on: true,
                }));
                self.drag = Some(Drag::MasterFader {
                    y0: y,
                    p0: w::fader_pos(ms.volume_db),
                });
            }
        }
        out.push(Action::Redraw);
        true
    }

    fn dragged(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let Some(d) = self.drag.clone() else {
            return false;
        };
        let fine = if m.mods.shift { 0.1 } else { 1.0 };
        match d {
            Drag::Strip { track, i, y0, n0 } => {
                let p = &sp::PARAMS[i];
                let n = (n0 + (y0 - m.y) * 0.005 * fine).clamp(0.0, 1.0);
                self.set_strip(track, i, p.from_normalized(n), ParamGesture::Drag, out);
                out.push(Action::Redraw);
            }
            Drag::Track { track, ctl, y0, v0 } => {
                let Some(t) = ctx.project.track(track) else {
                    return true;
                };
                match ctl {
                    Ctl::Pan => out.push(Action::Op(Op::SetTrack {
                        id: track,
                        field: TrackField::Pan((v0 + (y0 - m.y) * 0.01 * fine).clamp(-1.0, 1.0)),
                    })),
                    Ctl::Send(k) => {
                        if let Some(s) = t.sends.get(k) {
                            out.push(Action::Op(Op::SetSend {
                                track,
                                index: k,
                                level_db: w::fader_db(
                                    (v0 + (y0 - m.y) * 0.005 * fine).clamp(0.0, 1.0),
                                ),
                                pre: s.pre,
                            }));
                        }
                    }
                    Ctl::Fader => {
                        let h = self
                            .strips(r, ctx)
                            .iter()
                            .find(|(i, _)| ctx.project.tracks[*i].id == track)
                            .map(|(_, g)| g.fader.h)
                            .unwrap_or(200.0);
                        let p = (v0 + (y0 - m.y) / (h - 20.0).max(20.0) * fine).clamp(0.0, 1.0);
                        let mut db = w::fader_db(p);
                        if !m.mods.shift {
                            db = (db * 10.0).round() / 10.0;
                        }
                        out.push(Action::Op(Op::SetTrack {
                            id: track,
                            field: TrackField::Volume(db),
                        }));
                    }
                    _ => {}
                }
            }
            Drag::Heat { what, y0, v0 } => {
                let mut h = ctx.project.master.heat;
                let dv = (y0 - m.y) * 0.004 * fine;
                match what {
                    0 => h.amount = (v0 + dv).clamp(0.0, 1.0),
                    1 => h.tone = (v0 + dv * 2.0).clamp(-1.0, 1.0),
                    _ => h.drift = (v0 + dv).clamp(0.0, 1.0),
                }
                out.push(Self::heat_op(h));
            }
            Drag::MasterFader { y0, p0 } => {
                let h = self.master(r, ctx).fader.h;
                let p = (p0 + (y0 - m.y) / (h - 20.0).max(20.0) * fine).clamp(0.0, 1.0);
                let mut db = w::fader_db(p);
                if !m.mods.shift {
                    db = (db * 10.0).round() / 10.0;
                }
                out.push(Action::Op(Op::SetMaster {
                    field: MasterField::Volume(db),
                }));
            }
            Drag::Fx {
                track,
                k,
                y0,
                to,
                moved,
            } => {
                let moved = moved || (m.y - y0).abs() > 4.0;
                // The place between the rows nearest the pointer.
                let rows: Vec<R> = self
                    .strips(r, ctx)
                    .into_iter()
                    .find(|(i, _)| ctx.project.tracks[*i].id == track)
                    .map(|(_, g)| {
                        g.ctls
                            .iter()
                            .filter(|(c2, _, _)| matches!(c2, Ctl::Fx(_)))
                            .map(|(_, rr, _)| *rr)
                            .collect()
                    })
                    .unwrap_or_default();
                let mut nto = rows.iter().filter(|rr| rr.cy() < m.y).count();
                // Past the last row shown: after every insert.
                if nto == rows.len() {
                    nto = ctx
                        .project
                        .track(track)
                        .map(|t| inserts(t).len())
                        .unwrap_or(nto);
                }
                if moved && nto != to {
                    out.push(Action::Redraw);
                }
                self.drag = Some(Drag::Fx {
                    track,
                    k,
                    y0,
                    to: nto,
                    moved,
                });
            }
            Drag::Bar { x0, s0 } => {
                let a = self.area(r, ctx.ui.wood.is_some());
                let content = self.content(ctx, a);
                self.scroll =
                    (s0 + (m.x - x0) * content / a.w.max(1.0)).clamp(0.0, (content - a.w).max(0.0));
                out.push(Action::Redraw);
            }
        }
        true
    }

    /// Left and Right keep the selected channel in sight.
    pub fn reveal(&mut self, ctx: &Ctx, r: R, track: u32) {
        let a = self.area(r, ctx.ui.wood.is_some());
        let ws = self.widths(ctx, a);
        let Some(i) = ctx.project.track_index(track) else {
            return;
        };
        let x: f32 = ws[..i].iter().sum();
        if x < self.scroll {
            self.scroll = x;
        } else if x + ws[i] > self.scroll + a.w {
            self.scroll = x + ws[i] - a.w;
        }
    }
}

// 1.6.2 folders
/// A folder channel's open/close arrow (top right of its panel).
fn console_fold_r(all: R) -> R {
    R::new(all.right() - 17.0, all.y + 3.0, 14.0, 14.0)
}

/// A folder channel's arrow and band; the folder's colour along the
/// top of each channel in it.
fn console_fold_mark(c: &mut Canvas, all: R, t: &Track, ctx: &Ctx) {
    let pal = ctx.pal;
    let band = R::new(all.x + 1.0, all.y, all.w - 2.0, 2.0);
    if let Some(f) = t.x.parent.and_then(|f| ctx.project.track(f)) {
        c.rect(band, super::widgets::track_color(f.color, pal), 0.9);
    }
    if t.x.folder {
        c.rect(band, super::widgets::track_color(t.color, pal), 1.0);
        let r = console_fold_r(all);
        c.rrect(r, 3.0, Rgb::BLACK, 0.45);
        super::folders_ui::arrow(c, r.cx(), r.cy(), !t.x.mix_closed, Rgb(226, 222, 210));
    }
}

/// The wide channel's EQ curve: the strip's filters and bands as the
/// desk model shapes them (stepped), 20 Hz to 20 kHz, +-18 dB.
fn eq_curve(c: &mut Canvas, r: R, v: &[f32], model: usize, out: bool) {
    use nirustrip::eq;
    c.rrect(r, 2.5, Rgb(16, 18, 16), 0.9);
    c.rrect_stroke(r, 2.5, Rgb::BLACK, 0.6, 1.0);
    let zero = r.cy();
    c.rect(
        R::new(r.x + 2.0, zero, r.w - 4.0, 1.0),
        Rgb(120, 140, 120),
        0.35,
    );
    let m = nirustrip::models::model(model);
    let mut set = eq::Settings::from_values(v).effective(m);
    if out {
        // Out: only the filters still work.
        set.eq_in = false;
    }
    let co = eq::design(m, &set, 48000.0, &eq::Tol::default());
    let n = (r.w as usize).clamp(16, 120);
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let f = 20.0 * 1000f32.powf(t);
        let db = eq::response_db(&co, 48000.0, f).clamp(-18.0, 18.0);
        pts.push((
            r.x + 2.0 + t * (r.w - 4.0),
            zero - db / 18.0 * (r.h * 0.5 - 2.0),
        ));
    }
    let col = if out {
        Rgb(140, 150, 140)
    } else {
        Rgb(150, 230, 140)
    };
    for w2 in pts.windows(2) {
        c.line(w2[0].0, w2[0].1, w2[1].0, w2[1].1, col, 0.95, 1.3);
    }
}

/// A small round LED lit `glow` (0 dark .. 1 full).
fn led(c: &mut Canvas, r: R, col: Rgb, glow: f32) {
    let (x, y, rad) = (r.cx(), r.cy(), r.w * 0.5);
    c.circle(x, y, rad, Rgb::BLACK, 0.7);
    c.circle(
        x,
        y,
        rad - 1.0,
        col.mix(Rgb(40, 30, 26), 0.85 - 0.85 * glow),
        1.0,
    );
    if glow > 0.05 {
        c.circle(x, y, rad + 1.5, col, 0.25 * glow);
        c.circle(
            x - rad * 0.3,
            y - rad * 0.3,
            rad * 0.35,
            Rgb::WHITE,
            0.5 * glow,
        );
    }
}

/// Wooden cheeks at both ends of the desk.
pub fn draw_cheeks(c: &mut Canvas, r: R, wood: Wood) {
    cheeks::paint(
        c,
        R::new(r.x, r.y, CHEEK, r.h),
        wood,
        "nirudaw-console",
        false,
    );
    cheeks::paint(
        c,
        R::new(r.right() - CHEEK, r.y, CHEEK, r.h),
        wood,
        "nirudaw-console",
        true,
    );
}

/// A small VU's housing and backlit face.
fn vu_face(c: &mut Canvas, r: R, panel: Rgb, lit: bool) {
    c.rrect(r, 3.0, Rgb(16, 14, 12), 1.0);
    c.rrect_stroke(r, 3.0, panel.mix(Rgb::WHITE, 0.2), 0.4, 1.0);
    let face = r.shrink(3.0);
    let (top, bottom) = if lit {
        (Rgb(250, 222, 150), Rgb(222, 176, 96))
    } else {
        (Rgb(214, 196, 150), Rgb(186, 160, 110))
    };
    c.gradient(face, 2.0, top, bottom);
    let (px, py, ar) = vu_geo(face);
    let at = |v: f32, rr: f32| {
        let a = (-44.0 + 88.0 * v).to_radians();
        (px + rr * a.sin(), py - rr * a.cos())
    };
    let db = |d: f32| 0.8 + d / 36.0;
    let ink = Rgb(40, 30, 20);
    let red = Rgb(186, 40, 30);
    let (a_lo, a_0, a_hi) = (
        (-44.0 + 88.0 * db(-20.0)).to_radians(),
        (-44.0 + 88.0 * db(0.0)).to_radians(),
        (-44.0 + 88.0 * db(3.0)).to_radians(),
    );
    c.arc(px, py, ar, a_lo, a_0, ink, 0.9, 0.8);
    c.arc(px, py, ar, a_0, a_hi, red, 1.0, 2.0);
    for d in [-20.0, -10.0, -7.0, -5.0, -3.0, -1.0, 0.0, 1.0, 2.0, 3.0] {
        let col = if d > 0.0 { red } else { ink };
        let (x0, y0) = at(db(d), ar);
        let (x1, y1) = at(db(d), ar + if d == 0.0 || d == -20.0 { 4.0 } else { 2.5 });
        c.line(x0, y0, x1, y1, col, 1.0, 0.8);
    }
    if face.w >= 60.0 {
        let (tx, ty) = at(db(0.0), ar + 9.0);
        c.text(Face::Sans, 6.0, tx, ty - 4.0, Align::Center, red, 1.0, "0");
        let (tx, ty) = at(db(-20.0), ar + 9.0);
        c.text(Face::Sans, 6.0, tx, ty - 4.0, Align::Center, ink, 1.0, "20");
    }
    c.text_spaced(
        Face::Sans,
        7.0,
        px,
        py - ar * 0.45,
        Align::Center,
        ink,
        0.75,
        "VU",
        0.8,
    );
}

fn vu_geo(face: R) -> (f32, f32, f32) {
    let ar = (face.w * 0.5 - 6.0).min(face.h - 10.0).max(8.0);
    (face.cx(), face.y + 8.0 + ar, ar)
}

/// A VU needle (pos 0..1 on the scale) with the glass over it.
fn vu_needle(c: &mut Canvas, r: R, pos: f32, peak: bool) {
    let face = r.shrink(3.0);
    let (px, py, ar) = vu_geo(face);
    let a = (-44.0 + 88.0 * pos.clamp(-0.06, 1.1)).to_radians();
    let len = ar + 2.0;
    let (tx, ty) = (px + len * a.sin(), py - len * a.cos());
    // The needle leaves the face at its bottom edge.
    let k = ((py - (face.bottom() - 1.0)) / (py - ty)).clamp(0.0, 1.0);
    let (bx, by) = (px + (tx - px) * k, py + (ty - py) * k);
    c.line(
        bx + 1.0,
        by + 1.0,
        tx + 1.0,
        ty + 1.0,
        Rgb::BLACK,
        0.18,
        1.1,
    );
    c.line(bx, by, tx, ty, Rgb(26, 20, 16), 1.0, 1.1);
    c.rect(
        R::new(face.x, face.bottom() - 5.0, face.w, 5.0),
        Rgb(30, 26, 22),
        1.0,
    );
    if peak {
        c.circle(face.right() - 6.0, face.y + 6.0, 4.5, Rgb(255, 60, 40), 0.3);
        c.circle(face.right() - 6.0, face.y + 6.0, 2.2, Rgb(255, 80, 50), 1.0);
    }
    c.rect(
        R::new(face.x, face.y, face.w, face.h * 0.25),
        Rgb::WHITE,
        0.09,
    );
}

fn gr_face(c: &mut Canvas, r: R) {
    c.rrect(r, 2.0, Rgb(16, 14, 12), 1.0);
    let f = r.shrink(1.5);
    c.gradient(f, 1.5, Rgb(236, 220, 176), Rgb(206, 182, 128));
    c.text(
        Face::Sans,
        5.5,
        f.cx(),
        f.bottom() - 7.0,
        Align::Center,
        Rgb(60, 40, 20),
        0.9,
        "GR",
    );
}

/// The GR needle rests on the right and swings left with reduction.
fn gr_needle(c: &mut Canvas, r: R, pos: f32) {
    let f = r.shrink(1.5);
    let (px, py) = (f.cx(), f.bottom() + f.h * 0.6);
    let len = f.h * 1.45;
    let a = (40.0 - 80.0 * pos.clamp(0.0, 1.0)).to_radians();
    let (tx, ty) = (px + len * a.sin(), py - len * a.cos());
    let k = ((py - f.bottom()) / (py - ty)).clamp(0.0, 1.0);
    c.line(
        px + (tx - px) * k,
        py + (ty - py) * k,
        tx,
        ty,
        Rgb(150, 30, 20),
        1.0,
        0.9,
    );
}

/// A long-throw fader with a scale, a lit groove and a real cap.
pub fn desk_fader(c: &mut Canvas, r: R, db: f32, ink: (Rgb, Rgb), hot: bool) {
    let slot = R::new(r.cx() - 2.0, r.y + 10.0, 4.0, r.h - 20.0);
    c.rrect(slot.grow(1.0), 2.0, Rgb::BLACK, 0.7);
    c.rect(R::new(slot.x + 1.0, slot.y, 1.0, slot.h), Rgb::WHITE, 0.05);
    for (d, t) in [
        (6.0, "+6"),
        (0.0, "0"),
        (-5.0, "5"),
        (-10.0, "10"),
        (-20.0, "20"),
        (-30.0, "30"),
        (-60.0, "∞"),
    ] {
        let y = (slot.bottom() - w::fader_pos(d) * slot.h).round();
        let long = d == 0.0;
        c.rect(
            R::new(
                slot.x - if long { 12.0 } else { 8.0 },
                y,
                if long { 8.0 } else { 5.0 },
                1.0,
            ),
            ink.0,
            0.7,
        );
        c.rect(
            R::new(slot.right() + 3.0, y, if long { 8.0 } else { 5.0 }, 1.0),
            ink.0,
            0.7,
        );
        if r.w >= 40.0 {
            c.text(
                Face::Sans,
                6.5,
                r.x + 1.0,
                y - 4.0,
                Align::Left,
                ink.1,
                0.9,
                t,
            );
        }
    }
    let y = slot.bottom() - w::fader_pos(db) * slot.h;
    let cw = (r.w * 0.5).clamp(20.0, 30.0);
    let cap = R::new(r.cx() - cw * 0.5, y - 12.0, cw, 24.0);
    c.rrect(
        R::new(cap.x + 1.5, cap.y + 3.0, cap.w, cap.h),
        3.0,
        Rgb::BLACK,
        0.45,
    );
    c.gradient(
        R::new(cap.x, cap.y, cap.w, cap.h * 0.5),
        2.0,
        Rgb(96, 94, 90).mix(Rgb::WHITE, if hot { 0.25 } else { 0.0 }),
        Rgb(52, 50, 48),
    );
    c.gradient(
        R::new(cap.x, cap.cy(), cap.w, cap.h * 0.5),
        2.0,
        Rgb(40, 38, 36),
        Rgb(70, 68, 64).mix(Rgb::WHITE, if hot { 0.2 } else { 0.0 }),
    );
    c.rect(
        R::new(cap.x + 1.0, cap.cy() - 0.75, cap.w - 2.0, 1.5),
        Rgb(240, 236, 226),
        0.95,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_fits_a_small_laptop() {
        // 768 high: the frame's bars and the Mix header off.
        let body = R::new(0.0, 74.0, 1366.0, 768.0 - 98.0);
        let g = strip_layout(0.0, 76.0, body);
        assert!(g.fader.h >= 110.0, "fader {}", g.fader.h);
        for (ctl, r, _) in &g.ctls {
            assert!(r.bottom() <= body.bottom(), "{ctl:?} {r:?}");
            assert!(r.x >= 0.0 && r.right() <= 76.0, "{ctl:?} {r:?}");
        }
        let m = master_layout(1166.0, body);
        assert!(m.fader.h >= 100.0, "master fader {}", m.fader.h);
        assert!(m.limiter.bottom() <= m.export.y);
        // Most of a desk at 1366: twelve channels or more in sight.
        let room = 1366.0 - MASTER_W;
        assert!(room / 76.0 >= 12.0);
    }

    /// 1.6.5 ui: a normal channel's INSERTS section between DYN and
    /// SENDS: short rows with a bypass light, "+" on its title line, "+N
    /// MORE" when there are more than fit, a place to add the first; the
    /// channel still fits a small laptop with a usable fader.
    #[test]
    fn a_channel_shows_its_inserts_and_still_fits_a_laptop() {
        let body = R::new(0.0, 74.0, 1366.0, 768.0 - 98.0);
        // 1.6.6 mix: three on a laptop.
        assert_eq!(insert_rows(body.h), 3);
        let has = |g: &StripL, c: Ctl| g.ctls.iter().any(|(k, _, _)| *k == c);
        let at = |g: &StripL, c: Ctl| g.ctls.iter().find(|(k, _, _)| *k == c).unwrap().1;
        for n in 0..6 {
            let g = strip_layout_ins(0.0, 76.0, body, false, n, true);
            assert!(g.fader.h >= 100.0, "fader {} with {n}", g.fader.h);
            for (ctl, r, _) in &g.ctls {
                assert!(r.bottom() <= body.bottom(), "{ctl:?} {r:?}");
                assert!(r.x >= 0.0 && r.right() <= 76.0, "{ctl:?} {r:?}");
            }
            assert!(g.titles.iter().any(|t| t.1 == "INSERTS"));
            // Between the gate and the sends; no row over a knob.
            let rows: Vec<R> = g
                .ctls
                .iter()
                .filter(|(k, _, _)| matches!(k, Ctl::Fx(_) | Ctl::FxMore | Ctl::FxAdd))
                .map(|x| x.1)
                .collect();
            let send = at(&g, Ctl::Send(0));
            let gate = at(&g, Ctl::Strip(sp::GATE));
            for r in &rows {
                assert!(r.y >= gate.bottom() - 1.0 && r.bottom() <= send.y, "{r:?}");
            }
            match n {
                0 => assert!(!has(&g, Ctl::Fx(0)) && rows.len() == 2, "+ and + INSERT"),
                1..=3 => {
                    assert!(has(&g, Ctl::Fx(n - 1)) && !has(&g, Ctl::FxMore));
                }
                _ => {
                    assert!(has(&g, Ctl::Fx(1)) && !has(&g, Ctl::Fx(2)));
                    assert!(has(&g, Ctl::FxMore));
                }
            }
            // The knobs keep their names (wide enough for them).
            for (ctl, r, _) in &g.ctls {
                if matches!(ctl, Ctl::Strip(i) if !matches!(sp::PARAMS[*i].kind, Kind::Toggle | Kind::Choice(_)))
                {
                    assert!(r.w >= 18.0, "{ctl:?} {r:?}");
                }
            }
        }
        // A tall desk shows four; the wide channel keeps its side column.
        let tall = R::new(0.0, 74.0, 1920.0, 1000.0);
        assert_eq!(insert_rows(tall.h), 4);
        let g = strip_layout_ins(0.0, 90.0, tall, false, 4, true);
        assert!(has(&g, Ctl::Fx(3)) && !has(&g, Ctl::FxMore));
        // A short window: fewer, never none.
        assert_eq!(insert_rows(560.0), 2);
        assert_eq!(insert_rows(480.0), 1);
        let wide = strip_layout_ins(0.0, 134.0, tall, true, 3, true);
        assert!(!wide.titles.iter().any(|t| t.1 == "INSERTS"));
        // Without inserts (a VCA) the layout is as before.
        let old = strip_layout(0.0, 76.0, body);
        let none = strip_layout_ins(0.0, 76.0, body, false, 4, false);
        assert_eq!(old.fader, none.fader);
    }

    /// 1.6.5 ui: dragging an insert gives `Op::MoveSlot` the index in the
    /// whole effects list, which holds the desk's strip too.
    #[test]
    fn a_dragged_insert_lands_where_it_was_dropped() {
        let sl = |id: u32, plugin: &str| Slot {
            id,
            plugin: plugin.into(),
            state: String::new(),
            bypass: false,
        };
        // Desk strip first, then A B C.
        let fx = vec![sl(1, "nirustrip"), sl(2, "a"), sl(3, "b"), sl(4, "c")];
        let apply = |k: usize, to: usize| -> Vec<u32> {
            let mut v: Vec<u32> = fx.iter().map(|s| s.id).collect();
            if let Some(i) = insert_move_index(&fx, k, to) {
                let id = [2, 3, 4][k];
                let at = v.iter().position(|x| *x == id).unwrap();
                v.remove(at);
                v.insert(i.min(v.len()), id);
            }
            v
        };
        assert_eq!(apply(0, 3), vec![1, 3, 4, 2], "A to the end");
        assert_eq!(apply(2, 0), vec![1, 4, 2, 3], "C to the top");
        assert_eq!(apply(0, 2), vec![1, 3, 2, 4], "A after B");
        assert_eq!(apply(1, 1), vec![1, 2, 3, 4], "stays");
        assert_eq!(apply(1, 2), vec![1, 2, 3, 4], "stays");
        // The strip in the middle of the chain stays where it is.
        let fx2 = vec![sl(2, "a"), sl(1, "nirustrip"), sl(3, "b")];
        let i = insert_move_index(&fx2, 1, 0).unwrap();
        assert_eq!(i, 0, "B before A");
        let i = insert_move_index(&fx2, 0, 2).unwrap();
        let mut v = vec![1u32, 3];
        v.insert(i, 2);
        assert_eq!(v, vec![1, 3, 2], "A after B, past the strip");
    }

    #[test]
    fn needles_settle_like_a_vu() {
        let mut n = Needle::default();
        let mut t = 0.0;
        while n.pos < 0.99 * 0.8 && t < 2.0 {
            n.step(0.8, 0.01);
            t += 0.01;
        }
        assert!((0.2..0.45).contains(&t), "rise {t}");
        for _ in 0..300 {
            n.step(0.0, 0.016);
        }
        assert!(n.resting());
    }

    #[test]
    fn few_channels_grow_and_names_read() {
        let d = crate::ui::edit_tests::tmpdir("console-widths");
        let fx = crate::ui::edit_tests::demo(&d);
        let cs = Console::new(Default::default());
        let n = fx.p.tracks.len();
        let a = R::new(0.0, 74.0, 1920.0 - MASTER_W, 960.0);
        let ws = cs.widths(&fx.ctx(), a);
        assert_eq!(ws.len(), n);
        for w in &ws {
            assert!(*w > 84.0 && *w <= (84.0f32 * 1.34).round(), "{w}");
        }
        // A full desk keeps the usual width and scrolls.
        let narrow = R::new(0.0, 74.0, 200.0, 960.0);
        assert!(cs.widths(&fx.ctx(), narrow).iter().all(|w| *w == 84.0));
        // Knob names are readable, with room under every knob.
        const { assert!(KNOB_LABEL >= 8.0) };
        let g = strip_layout(0.0, 84.0, R::new(0.0, 74.0, 1366.0, 768.0 - 98.0));
        let knobs: Vec<R> = g
            .ctls
            .iter()
            .filter(|(c, _, _)| matches!(c, Ctl::Strip(_)))
            .map(|(_, r, _)| *r)
            // Knobs (square), not the title caps.
            .filter(|r| r.w >= 18.0 && (r.w - r.h).abs() < 0.5)
            .collect();
        for k in &knobs {
            let label = R::new(k.x - 4.0, k.bottom(), k.w + 8.0, KNOB_LABEL + 1.0);
            for o in &knobs {
                if o != k {
                    assert!(!label.intersects(o), "label under {k:?} on {o:?}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_blanking_plate_draws_inside_its_bay() {
        let mut pm = tiny_skia::Pixmap::new(200, 400).unwrap();
        let mut fonts = niruaudio::gui::canvas::Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        for desk in 0..sp::MODELS.len() {
            blanking_plate(&mut c, R::new(50.0, 0.0, 84.0, 400.0), 74.0, desk, true);
        }
        drop(c);
        // Nothing outside the bay was touched.
        let px = pm.pixel(20, 200).unwrap();
        assert_eq!(px.alpha(), 0);
        assert!(pm.pixel(90, 200).unwrap().alpha() > 0);
    }

    #[test]
    fn a_wide_channel_fits_in_its_bay_tall_and_short() {
        for body in [
            R::new(0.0, 74.0, 1920.0, 960.0),
            R::new(0.0, 74.0, 1280.0, 620.0),
        ] {
            let g = strip_layout_for(10.0, 134.0, body, true, 3);
            assert!(g.wide);
            for (ctl, r, _) in &g.ctls {
                assert!(r.bottom() <= body.bottom(), "{ctl:?} {r:?}");
                assert!(r.x >= 10.0 && r.right() <= 144.0, "{ctl:?} {r:?}");
            }
            for want in [
                Ctl::Strip(sp::ATTACK),
                Ctl::Strip(sp::RELEASE),
                Ctl::Strip(sp::MAKEUP),
                Ctl::Strip(sp::COMP_MIX),
                Ctl::Strip(sp::OUTPUT),
                Ctl::Send(2),
                Ctl::Arm,
                Ctl::Monitor,
                Ctl::Output,
                Ctl::Fx(0),
                Ctl::FxBypass(0),
                Ctl::Desk,
                Ctl::Strip(sp::AUTO_GAIN),
            ] {
                assert!(g.ctls.iter().any(|(c, _, _)| *c == want), "{want:?}");
            }
            // The curve only where there is room; knobs keep their names.
            let curve = g.ctls.iter().any(|(c, _, _)| *c == Ctl::EqCurve);
            assert_eq!(curve, body.h >= 860.0);
            let k = g
                .ctls
                .iter()
                .find(|(c, _, _)| *c == Ctl::Strip(sp::ATTACK))
                .unwrap()
                .1;
            assert!(k.w >= 18.0, "knob {k:?}");
        }
    }

    #[test]
    fn touching_a_section_knob_lights_its_in_cap_at_once() {
        let cs = Console::new(Default::default());
        let mut out = Vec::new();
        cs.set_strip(4, sp::THRESHOLD, -30.0, ParamGesture::Begin, &mut out);
        cs.set_strip(4, sp::HM_GAIN, 3.0, ParamGesture::Single, &mut out);
        cs.set_strip(4, sp::DRIVE, 60.0, ParamGesture::Single, &mut out);
        let over = cs.over.borrow();
        assert_eq!(over.get(&(4, sp::COMP_IN)).map(|v| v.0), Some(1.0));
        assert_eq!(over.get(&(4, sp::EQ_IN)).map(|v| v.0), Some(1.0));
        assert_eq!(over.len(), 5);
    }

    #[test]
    fn a_frozen_channel_says_so_instead_of_turning() {
        let d = crate::ui::edit_tests::tmpdir("console-frozen");
        let mut fx = crate::ui::edit_tests::demo(&d);
        let id = fx.p.tracks[0].id;
        std::sync::Arc::make_mut(&mut fx.p.tracks[0]).frozen = Some(Frozen {
            audio: fx.p.tracks[1].id,
            mute: false,
            bypass: Vec::new(),
        });
        let mut cs = Console::new(Default::default());
        let r = R::new(0.0, 74.0, 1366.0, 680.0);
        let (_, g) = cs.strips(r, &fx.ctx()).into_iter().next().unwrap();
        let k = g
            .ctls
            .iter()
            .find(|(c, _, _)| *c == Ctl::Strip(sp::DRIVE))
            .unwrap()
            .1;
        let mut out = Vec::new();
        let m = Mouse {
            x: k.cx(),
            y: k.cy(),
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            mods: Default::default(),
        };
        cs.mouse(&m, r, &fx.ctx(), &mut out);
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Say(t) if t.starts_with("FROZEN"))));
        assert!(!out.iter().any(|a| matches!(a, Action::Send(_))));
        assert!(cs.drag.is_none());
        let _ = id;
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn every_control_answers_at_its_centre() {
        let d = crate::ui::edit_tests::tmpdir("console-hits");
        let fx = crate::ui::edit_tests::demo(&d);
        let mut cs = Console::new(Default::default());
        // The first channel wide, so its controls are checked too.
        cs.big = fx.p.tracks.first().map(|t| t.id);
        let r = R::new(0.0, 74.0, 1366.0, 680.0);
        for (i, g) in cs.strips(r, &fx.ctx()) {
            let id = fx.p.tracks[i].id;
            for (ctl, cr, _) in &g.ctls {
                let got = cs.hit(r, &fx.ctx(), cr.cx(), cr.cy()).map(|h| h.1);
                assert_eq!(got, Some(*ctl), "track {id}: {ctl:?} at {cr:?}");
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
