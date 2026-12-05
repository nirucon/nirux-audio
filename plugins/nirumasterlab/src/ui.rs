//! The pieces of the editor the plugin and the app share: the scope slots
//! the audio side fills, the meter display of the main page and the live
//! checks display.
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{button, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use nirumasterlab_core::params::*;

// Scope slots (written by the audio side, read by the editor).
pub mod scope {
    /// Counts meter updates (the displays redraw when it changes).
    pub const FRAME: usize = 0;
    pub const MOMENTARY: usize = 1;
    pub const SHORT: usize = 2;
    pub const INTEGRATED: usize = 3;
    pub const LRA: usize = 4;
    pub const TP: usize = 5;
    pub const CORR: usize = 6;
    pub const LOW_CORR: usize = 7;
    /// Four band shares (dB): lows, low mids, high mids, highs.
    pub const BANDS: usize = 8;
    /// Gain reduction: mud, harsh, ess, low, mid, high, glue, limiter.
    pub const GR: usize = 12;
    /// The input's short-term loudness.
    pub const IN_SHORT: usize = 20;
    /// 0 idle, 1 learning the input, 2 learning the level, 3 done.
    pub const LEARN: usize = 21;
    /// Seconds learned in the current step.
    pub const LEARN_SECS: usize = 22;
    pub const AUTO_IN: usize = 23;
    pub const AUTO_DRIVE: usize = 24;
    pub const STREAM_GAIN: usize = 25;
    /// Requests from the editor: learn again, reset the meters.
    pub const REQ_LEARN: usize = 26;
    pub const REQ_RESET: usize = 27;
    /// The plugin's latency (samples) and rate, for the display.
    pub const LATENCY: usize = 28;
    pub const RATE: usize = 29;
    /// Short-term history: one value every half second, 60 s.
    pub const HIST: usize = 30;
    pub const HIST_LEN: usize = 120;
    pub const HIST_POS: usize = HIST + HIST_LEN;
    /// The current page (the kit's tabs).
    pub const PAGE: usize = HIST_POS + 1;
    /// 0.15, the detail layer: the band soloed for listening
    /// (`nirumasterlab_core::solo`; never saved).
    pub const SOLO: usize = PAGE + 1;
    /// The live analysis tap (`nirumasterlab_core::livetap`).
    pub const TAP: usize = SOLO + 1;
    /// The app's own slots start here.
    pub const LEN: usize = TAP + nirumasterlab_core::livetap::SLOTS;
}

pub const LEARN_IDLE: f32 = 0.0;
pub const LEARN_INPUT: f32 = 1.0;
pub const LEARN_LEVEL: f32 = 2.0;
pub const LEARN_DONE: f32 = 3.0;

pub const ID_METERS: u32 = 0;
pub const ID_CHECKS: u32 = 1;

/// Fresh scope values: an empty history.
pub fn init_scope(shared: &Shared) {
    for k in 0..scope::HIST_LEN {
        set(shared, scope::HIST + k, -100.0);
    }
    for i in [
        scope::MOMENTARY,
        scope::SHORT,
        scope::INTEGRATED,
        scope::TP,
        scope::IN_SHORT,
    ] {
        set(shared, i, -100.0);
    }
}

pub fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

fn set(shared: &Shared, i: usize, v: f32) {
    if let Some(a) = shared.scope.get(i) {
        a.set(v);
    }
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text_spaced(Face::Sans, 7.5, x, y, align, pal.lcd_on, a, text, 0.6);
}

fn lufs_text(v: f32) -> String {
    if v <= -70.0 || !v.is_finite() {
        "--.-".into()
    } else {
        format!("{v:.1}")
    }
}

/// The glass of a display (the screen), as the kit's LCD.
pub fn glass(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 5.0, Rgb::BLACK, 0.35);
    c.rrect(rect.shrink(1.0), 4.5, pal.lcd_bg, 1.0);
}

// ---------------------------------------------------------------- meters

const HIST_TOP: f32 = -4.0;
const HIST_BOTTOM: f32 = -40.0;

/// The loudness (LUFS) that plays at the calibrated target SPL, drawn on
/// the history as a dotted line (f32 bits; NaN: none, as in the plugin).
pub static LISTEN_MARK: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0x7fc0_0000);

pub fn history_rect(r: R) -> R {
    R::new(r.x + 250.0, r.y + 24.0, r.w - 400.0, r.h - 64.0)
}

pub fn gr_rect(r: R) -> R {
    R::new(r.right() - 136.0, r.y + 24.0, 124.0, r.h - 64.0)
}

pub fn corr_rect(r: R) -> R {
    R::new(r.x + 250.0, r.bottom() - 30.0, r.w - 262.0, 8.0)
}

pub fn reset_button(r: R) -> R {
    R::new(r.x + 12.0, r.bottom() - 30.0, 70.0, 20.0)
}

pub fn learn_button(r: R) -> R {
    R::new(r.x + 88.0, r.bottom() - 30.0, 110.0, 20.0)
}

fn hy(p: &R, lufs: f32) -> f32 {
    let t = ((lufs - HIST_BOTTOM) / (HIST_TOP - HIST_BOTTOM)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

pub fn meters_look(shared: &Shared) -> u64 {
    let f = slot(shared, scope::FRAME).to_bits() as u64;
    let t = shared.get(LOUDNESS).to_bits() as u64
        ^ (LISTEN_MARK.load(std::sync::atomic::Ordering::Relaxed) as u64) << 21;
    let m = shared.get(LEVEL_MODE) as u64;
    let c = shared.get(CEILING).to_bits() as u64;
    let a = if ANALYSIS_ON.load(std::sync::atomic::Ordering::Relaxed) {
        crate::analysis_view::look(shared) ^ 0x55
    } else {
        0
    };
    f ^ t.rotate_left(13) ^ (m << 50) ^ c.rotate_left(29) ^ a.rotate_left(7)
}

const ROWS: [&str; 6] = [
    "MOMENTARY",
    "SHORT-TERM",
    "RANGE (LRA)",
    "TRUE PEAK MAX",
    "PEAK TO LOUD (PLR)",
    "TO TARGET",
];

pub fn meters_background(c: &mut Canvas, rect: R, pal: &Palette) {
    glass(c, rect, pal);
    let ink = pal.lcd_on;
    let x = rect.x + 12.0;
    caption(
        c,
        x,
        rect.y + 10.0,
        Align::Left,
        pal,
        0.75,
        "INTEGRATED LOUDNESS",
    );
    c.text(
        Face::Mono,
        10.0,
        x + 176.0,
        rect.y + 40.0,
        Align::Left,
        ink,
        0.7,
        "LUFS",
    );
    for (k, t) in ROWS.iter().enumerate() {
        let y = rect.y + 70.0 + k as f32 * 17.0;
        caption(c, x, y + 2.0, Align::Left, pal, 0.7, t);
        c.line(x, y + 15.0, x + 222.0, y + 15.0, ink, 0.08, 1.0);
    }
    let h = history_rect(rect);
    caption(
        c,
        h.x,
        rect.y + 10.0,
        Align::Left,
        pal,
        0.75,
        "SHORT-TERM, LAST 60 S",
    );
    c.rrect_stroke(h, 2.0, ink, 0.18, 1.0);
    let mut l = -8.0;
    while l > HIST_BOTTOM {
        let y = hy(&h, l);
        c.line(h.x, y, h.right(), y, ink, 0.07, 1.0);
        c.text(
            Face::Mono,
            7.0,
            h.right() - 3.0,
            y - 9.0,
            Align::Right,
            ink,
            0.4,
            &format!("{l:.0}"),
        );
        l -= 8.0;
    }
    let g = gr_rect(rect);
    caption(
        c,
        g.x,
        rect.y + 10.0,
        Align::Left,
        pal,
        0.75,
        "REDUCTION DB",
    );
    c.rrect_stroke(g, 2.0, ink, 0.18, 1.0);
    for (k, t) in ["MUD", "HRS", "ESS", "LOW", "MID", "HI", "GLU", "LIM"]
        .iter()
        .enumerate()
    {
        let bx = g.x + 4.0 + k as f32 * 15.0;
        c.text(
            Face::Mono,
            6.5,
            bx + 6.0,
            g.bottom() + 3.0,
            Align::Center,
            ink,
            0.6,
            t,
        );
    }
    let cr = corr_rect(rect);
    caption(
        c,
        cr.x,
        cr.y - 12.0,
        Align::Left,
        pal,
        0.7,
        "CORRELATION   LOWS BELOW 150 HZ ON THE RIGHT",
    );
    c.rrect_stroke(cr, 2.0, ink, 0.2, 1.0);
    let mid = cr.x + cr.w * 0.25;
    c.line(mid, cr.y - 2.0, mid, cr.bottom() + 2.0, ink, 0.3, 1.0);
    let mid2 = cr.x + cr.w * 0.75;
    c.line(mid2, cr.y - 2.0, mid2, cr.bottom() + 2.0, ink, 0.3, 1.0);
    c.line(
        cr.cx(),
        cr.y - 3.0,
        cr.cx(),
        cr.bottom() + 3.0,
        ink,
        0.5,
        1.0,
    );
}

/// The app's Master page: the live analysis in place of the meters
/// (0.15; the button where the plugin has LEARN AGAIN).
pub static ANALYSIS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn analysis_on(show_learn: bool) -> bool {
    !show_learn && ANALYSIS_ON.load(std::sync::atomic::Ordering::Relaxed)
}

/// The METERS / ANALYSIS button (the app only).
pub fn analysis_button(r: R) -> R {
    learn_button(r)
}

fn analysis_button_draw(c: &mut Canvas, rect: R, pal: &Palette) {
    let b = analysis_button(rect);
    let on = ANALYSIS_ON.load(std::sync::atomic::Ordering::Relaxed);
    button(c, b, pal, false, on);
    c.text_spaced(
        Face::Sans,
        8.0,
        b.cx(),
        b.y + 5.0,
        Align::Center,
        pal.text,
        0.9,
        if on { "METERS" } else { "LIVE ANALYSIS" },
        0.8,
    );
}

pub fn meters_draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette, show_learn: bool) {
    if analysis_on(show_learn) {
        // The analysis covers the meters (their still parts underneath).
        glass(c, rect, pal);
        let a = R::new(rect.x, rect.y, rect.w, rect.h - 36.0);
        crate::analysis_view::draw(c, a, shared, pal, false);
        analysis_button_draw(c, rect, pal);
        return;
    }
    let ink = pal.lcd_on;
    let x = rect.x + 12.0;
    let integ = slot(shared, scope::INTEGRATED);
    c.text(
        Face::Mono,
        26.0,
        x,
        rect.y + 24.0,
        Align::Left,
        ink,
        1.0,
        &lufs_text(integ),
    );
    let target = shared.get(LOUDNESS);
    let tp = slot(shared, scope::TP);
    let vals = [
        lufs_text(slot(shared, scope::MOMENTARY)),
        lufs_text(slot(shared, scope::SHORT)),
        format!("{:.1} LU", slot(shared, scope::LRA)),
        if tp <= -100.0 {
            "--.-".into()
        } else {
            format!("{tp:.1} dBTP")
        },
        if integ > -70.0 && tp > -100.0 {
            format!("{:.1} dB", tp - integ)
        } else {
            "--".into()
        },
        if integ > -70.0 {
            format!("{:+.1} LU", integ - target)
        } else {
            format!("{target:.1}")
        },
    ];
    for (k, v) in vals.iter().enumerate() {
        let y = rect.y + 70.0 + k as f32 * 17.0;
        let warn = k == 3 && tp > shared.get(CEILING) + 0.05;
        let col = if warn { pal.warn } else { ink };
        c.text(Face::Mono, 10.0, x + 222.0, y, Align::Right, col, 1.0, v);
    }
    // History with the target line.
    let h = history_rect(rect);
    let ty = hy(&h, target);
    c.line(h.x, ty, h.right(), ty, pal.accent, 0.6, 1.0);
    // The app's calibrated listening level: the loudness that plays at
    // the target SPL (a dotted line).
    let mark = f32::from_bits(LISTEN_MARK.load(std::sync::atomic::Ordering::Relaxed));
    if mark.is_finite() {
        let my = hy(&h, mark);
        if my > h.y && my < h.bottom() {
            let mut x0 = h.x;
            while x0 < h.right() {
                c.line(x0, my, (x0 + 4.0).min(h.right()), my, pal.led, 0.8, 1.0);
                x0 += 8.0;
            }
            c.text(
                Face::Sans,
                7.0,
                h.x + 3.0,
                my - 9.0,
                Align::Left,
                pal.led,
                0.9,
                "SPL TARGET",
            );
        }
    }
    let pos = slot(shared, scope::HIST_POS) as usize;
    let n = scope::HIST_LEN;
    let mut pts = Vec::with_capacity(n);
    for k in 0..n {
        let v = slot(shared, scope::HIST + (pos + k) % n);
        if v > -70.0 {
            pts.push((h.x + h.w * k as f32 / (n - 1) as f32, hy(&h, v)));
        } else if pts.len() > 1 {
            c.polyline(&pts, ink, 0.9, 1.5);
            pts.clear();
        } else {
            pts.clear();
        }
    }
    if pts.len() > 1 {
        c.polyline(&pts, ink, 0.9, 1.5);
    }
    // Gain reduction bars.
    let g = gr_rect(rect);
    for k in 0..8 {
        let v = slot(shared, scope::GR + k).clamp(0.0, 12.0);
        let bh = g.h * v / 12.0;
        let bx = g.x + 4.0 + k as f32 * 15.0;
        c.rect(
            R::new(bx, g.y + 1.0, 12.0, bh),
            if k == 7 { pal.warn } else { ink },
            0.75,
        );
    }
    // Correlation: full band on the left half, lows on the right half.
    let cr = corr_rect(rect);
    for (k, v) in [slot(shared, scope::CORR), slot(shared, scope::LOW_CORR)]
        .into_iter()
        .enumerate()
    {
        let half = cr.w * 0.5;
        let cx = cr.x + half * (k as f32 + 0.5);
        let px = cx + v.clamp(-1.0, 1.0) * half * 0.5;
        let col = if v < 0.0 { pal.warn } else { ink };
        let (a, b) = if px < cx { (px, cx) } else { (cx, px) };
        c.rect(
            R::new(a, cr.y + 1.0, (b - a).max(2.0), cr.h - 2.0),
            col,
            0.85,
        );
    }
    // Buttons and the level status.
    let hover = false;
    for (b, t) in [
        (reset_button(rect), "RESET"),
        (learn_button(rect), "LEARN AGAIN"),
    ] {
        if t == "LEARN AGAIN" && !show_learn {
            analysis_button_draw(c, rect, pal);
            continue;
        }
        button(c, b, pal, hover, false);
        c.text_spaced(
            Face::Sans,
            8.0,
            b.cx(),
            b.y + 5.0,
            Align::Center,
            pal.text,
            0.9,
            t,
            0.8,
        );
    }
    let manual = shared.get(LEVEL_MODE) >= 0.5;
    let status = if manual {
        format!(
            "MANUAL LEVEL: INPUT {:+.1}  DRIVE {:+.1}",
            shared.get(INPUT),
            shared.get(DRIVE)
        )
    } else if show_learn {
        let secs = slot(shared, scope::LEARN_SECS);
        match slot(shared, scope::LEARN) as i32 {
            1 => format!("AUTO: LEARNING THE INPUT  {secs:.0} S"),
            2 => format!("AUTO: LEARNING THE LEVEL  {secs:.0} S"),
            3 => format!(
                "AUTO: INPUT {:+.1} DB  DRIVE {:+.1} DB",
                slot(shared, scope::AUTO_IN),
                slot(shared, scope::AUTO_DRIVE)
            ),
            _ => "AUTO: PLAY A LOUD PART TO LEARN".into(),
        }
    } else {
        format!(
            "AUTO: INPUT {:+.1} DB  DRIVE {:+.1} DB",
            slot(shared, scope::AUTO_IN),
            slot(shared, scope::AUTO_DRIVE)
        )
    };
    c.text_spaced(
        Face::Sans,
        7.5,
        x,
        rect.bottom() - 50.0,
        Align::Left,
        ink,
        0.8,
        &status,
        0.5,
    );
}

pub fn meters_mouse(
    ev: MouseEvent,
    x: f32,
    y: f32,
    rect: R,
    shared: &Shared,
    show_learn: bool,
) -> bool {
    // The kit gives the mouse relative to the display.
    let (x, y) = (x + rect.x, y + rect.y);
    if let MouseEvent::Down { button: 1, .. } = ev {
        if !show_learn && analysis_button(rect).contains(x, y) {
            ANALYSIS_ON.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
            return true;
        }
        if analysis_on(show_learn) {
            return false;
        }
        if reset_button(rect).contains(x, y) {
            set(shared, scope::REQ_RESET, 1.0);
            return true;
        }
        if show_learn && learn_button(rect).contains(x, y) {
            set(shared, scope::REQ_LEARN, 1.0);
            return true;
        }
    }
    false
}

pub fn meters_help(x: f32, y: f32, rect: R, show_learn: bool) -> Option<String> {
    let (x, y) = (x + rect.x, y + rect.y);
    if !show_learn && analysis_button(rect).contains(x, y) {
        return Some("Live analysis: spectrum, vectorscope, loudness and PSR".into());
    }
    if analysis_on(show_learn) {
        return Some(crate::analysis_view::help());
    }
    if reset_button(rect).contains(x, y) {
        return Some("Start the measurements again".into());
    }
    if show_learn && learn_button(rect).contains(x, y) {
        return Some("Auto level: listen again, then set".into());
    }
    if history_rect(rect).contains(x, y) {
        return Some("Short-term loudness; the line is the target".into());
    }
    if gr_rect(rect).contains(x, y) {
        return Some("Reduction: Clarity, multiband, glue, limiter".into());
    }
    if corr_rect(rect).contains(x, y) {
        return Some("Correlation: full band, and the lows".into());
    }
    None
}

// ---------------------------------------------------------------- checks

/// The live checks for what is being previewed: (level 0 pass, 1 warn,
/// 2 fail, 3 info; text).
pub fn live_checks(shared: &Shared) -> Vec<(u8, String)> {
    let mut v = Vec::new();
    let integ = slot(shared, scope::INTEGRATED);
    let tp = slot(shared, scope::TP);
    let ceiling = shared.get(CEILING);
    let target = shared.get(LOUDNESS);
    let preview = shared.get(PREVIEW).round() as usize;
    // Switched off stages, the limiter's safety, a band solo (0.15).
    v.extend(crate::detail::notes(shared));
    if integ <= -70.0 {
        v.push((3, "Play the loudest part for a while to measure".into()));
        return v;
    }
    let (tp_limit, what) = match preview {
        PREVIEW_CD => (-0.3f32.min(ceiling), "CD"),
        PREVIEW_VINYL => (-1.0, "vinyl"),
        PREVIEW_TAPE => (-3.0, "tape"),
        _ => (ceiling, "digital"),
    };
    if tp > tp_limit + 0.05 {
        v.push((
            2,
            format!("True peak {tp:.1} dBTP is over {tp_limit:.1} for {what}"),
        ));
    } else {
        v.push((
            0,
            format!("True peak {tp:.1} dBTP (limit {tp_limit:.1} for {what})"),
        ));
    }
    let d = integ - target;
    if d.abs() > 1.0 {
        v.push((
            1,
            format!("Loudness {integ:.1} LUFS is {d:+.1} LU from the target"),
        ));
    } else {
        v.push((0, format!("Loudness {integ:.1} LUFS, on target")));
    }
    let plr = tp - integ;
    if plr < 6.0 {
        v.push((
            1,
            format!("Peak to loudness (PLR) {plr:.1} dB: very dense, little punch left"),
        ));
    } else {
        v.push((0, format!("Peak to loudness (PLR) {plr:.1} dB")));
    }
    let low = slot(shared, scope::LOW_CORR);
    let corr = slot(shared, scope::CORR);
    if preview == PREVIEW_VINYL && low < 0.5 {
        v.push((
            2,
            format!("Lows below 150 Hz not mono ({low:.2}): vinyl needs them mono"),
        ));
    } else if low < 0.0 {
        v.push((1, format!("Lows out of phase ({low:.2})")));
    } else {
        v.push((0, format!("Low end correlation {low:.2}")));
    }
    if corr < 0.0 {
        v.push((1, format!("Out of phase moments (correlation {corr:.2})")));
    }
    if preview == PREVIEW_TAPE && tp > -3.0 {
        v.push((
            1,
            "Tape: leave about 3 dB of headroom for the duplicator".into(),
        ));
    }
    let bands = [
        slot(shared, scope::BANDS),
        slot(shared, scope::BANDS + 1),
        slot(shared, scope::BANDS + 2),
        slot(shared, scope::BANDS + 3),
    ];
    if bands[3] > -9.0 && preview == PREVIEW_VINYL {
        v.push((
            1,
            "Vinyl: a lot of top end; the cutter may have to tame it".into(),
        ));
    }
    for (name, lvl, up) in nirumasterlab_core::deliver::PLATFORMS {
        let g = nirumasterlab_core::deliver::platform_gain(integ, tp, lvl, up);
        let s = if g < -0.05 {
            format!("{name}: turned down {:.1} dB", -g)
        } else if g > 0.05 {
            format!("{name}: turned up {g:.1} dB")
        } else {
            format!("{name}: played as it is")
        };
        v.push((3, s));
    }
    v
}

pub fn checks_look(shared: &Shared) -> u64 {
    let f = slot(shared, scope::FRAME).to_bits() as u64;
    f ^ ((shared.get(PREVIEW) as u64) << 48)
        ^ shared.get(CEILING).to_bits() as u64
        ^ crate::detail::look(crate::detail::ID_NOTES, shared).rotate_left(7)
}

pub fn checks_background(c: &mut Canvas, rect: R, pal: &Palette) {
    glass(c, rect, pal);
    caption(
        c,
        rect.x + 12.0,
        rect.y + 10.0,
        Align::Left,
        pal,
        0.75,
        "LIVE CHECKS FOR THE PREVIEWED DELIVERABLE",
    );
    let b = band_rect(rect);
    caption(
        c,
        b.x,
        rect.y + 10.0,
        Align::Left,
        pal,
        0.75,
        "BALANCE (SHARE OF THE TOTAL)",
    );
    for (k, t) in ["LOWS", "LOW MIDS", "HIGH MIDS", "HIGHS"]
        .iter()
        .enumerate()
    {
        let y = b.y + k as f32 * 26.0;
        caption(c, b.x, y, Align::Left, pal, 0.7, t);
        c.rrect_stroke(
            R::new(b.x + 70.0, y - 2.0, b.w - 70.0, 12.0),
            2.0,
            pal.lcd_on,
            0.2,
            1.0,
        );
    }
}

pub fn band_rect(r: R) -> R {
    R::new(r.right() - 260.0, r.y + 30.0, 248.0, 110.0)
}

pub fn checks_draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    let list = live_checks(shared);
    let mut y = rect.y + 30.0;
    for (lvl, text) in list {
        let (tag, col) = match lvl {
            0 => ("OK", ink),
            1 => ("CHECK", pal.warn),
            2 => ("FIX", pal.warn),
            _ => ("NOTE", ink),
        };
        c.text(
            Face::Mono,
            8.5,
            rect.x + 12.0,
            y,
            Align::Left,
            col,
            1.0,
            tag,
        );
        c.text(
            Face::Sans,
            9.0,
            rect.x + 52.0,
            y,
            Align::Left,
            ink,
            if lvl == 3 { 0.7 } else { 1.0 },
            &text,
        );
        y += 16.0;
        if y > rect.bottom() - 16.0 {
            break;
        }
    }
    if rect.h < 150.0 {
        return;
    }
    let b = band_rect(rect);
    for k in 0..4 {
        let v = slot(shared, scope::BANDS + k);
        let t = ((v + 30.0) / 30.0).clamp(0.0, 1.0);
        let y = b.y + k as f32 * 26.0;
        c.rect(
            R::new(b.x + 71.0, y - 1.0, (b.w - 72.0) * t, 10.0),
            ink,
            0.75,
        );
        c.text(
            Face::Mono,
            7.5,
            b.right(),
            y + 12.0,
            Align::Right,
            ink,
            0.7,
            &format!("{v:.1} dB"),
        );
    }
    let lat = slot(shared, scope::LATENCY);
    let rate = slot(shared, scope::RATE).max(1.0);
    caption(
        c,
        b.x,
        rect.bottom() - 22.0,
        Align::Left,
        pal,
        0.7,
        &format!("LATENCY {:.0} SAMPLES ({:.1} MS)", lat, lat / rate * 1000.0),
    );
}
