//! The waveform screen: the loaded sample, its start and end, the loop
//! points (Classic), the grain position (Granular) or the slices (Slice),
//! and a line for every playing voice. The markers are dragged with the
//! mouse; the flags at the top of each line show which is which.
use crate::params::*;
use crate::sample::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};

/// The waveform inside the display (relative to its rectangle).
fn wave_area(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 17.0, rect.w - 16.0, rect.h - 32.0)
}

/// A marker: the parameter, its flag letter, and whether it is shown.
fn markers(shared: &Shared) -> [(usize, &'static str, bool); 5] {
    let mode = shared.get(MODE) as usize;
    let lp = mode == M_CLASSIC && shared.get(LOOP) >= 0.5;
    [
        (POSITION, "P", mode == M_GRANULAR),
        (LOOP_START, "L", lp),
        (LOOP_END, "L", lp),
        (START, "S", true),
        (END, "E", true),
    ]
}

/// A short sample (a hit, under two seconds) in a granular, frozen,
/// slow-attack or looping setting, or (1.7.0) on the KEYS trigger (where
/// a key plays it at another pitch), unless KEYS was chosen by hand: the
/// screen offers the drum one-shot.
pub fn suggests_drum(shared: &Shared) -> bool {
    let secs = shared.scope[S_SECONDS].get();
    let loaded = shared.scope[S_STATE].get() as u32 == 2;
    if !loaded || secs <= 0.0 || secs >= SHORT_HIT_SECS || shared.string(0).is_empty() {
        return false;
    }
    let mode = shared.get(MODE) as usize;
    let keys = shared.get(TRIGGER) < 0.5;
    mode == M_GRANULAR
        || (mode == M_CLASSIC
            && (shared.get(ATTACK) >= 40.0
                || shared.get(FREEZE) >= 0.5
                || (shared.get(LOOP) >= 0.5 && keys)
                || (keys && shared.string(STR_TRIGGER_SET) != "1")))
}

/// The hint's place in the screen (relative to it).
fn hint_rect(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 2.0, 250.0, 13.0)
}

// 1.7.0 timing
/// TRIM's button: after the hint's place.
fn trim_rect(rect: R) -> R {
    R::new(rect.x + 264.0, rect.y + 2.0, 40.0, 13.0)
}

/// The start marker where the sound starts: the first sample over
/// -30 dB of the peak, less 0.2 ms (`sample::trim_point`).
pub fn trim(shared: &Shared) {
    let v = limit(shared, START, shared.scope[S_TRIM].get() * 100.0);
    shared.edit(START, v, Gesture::Single);
}

/// Classic drum one-shot settings for a short sample (one undo step per
/// value, as a hand on the controls would make), the start trimmed to
/// where the sound starts.
pub fn apply_drum(shared: &Shared) {
    for (p, v) in [
        (MODE, M_CLASSIC as f32),
        (FREEZE, 0.0),
        (LOOP, 0.0),
        (ATTACK, 1.0),
        (SUSTAIN, 100.0),
        (TRIGGER, T_DRUM as f32),
    ] {
        shared.edit(p, v, Gesture::Single);
    }
    trim(shared);
}

thread_local! {
    /// 1.7.0 timing: a marker drag that began with Shift: (where the
    /// mouse was, the marker's value then); it moves at 1/8 speed.
    static FINE: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
}

/// How much slower a Shift drag moves a marker.
pub const FINE_DRAG: f32 = 8.0;

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100_0000_01b3)
}

pub fn look(_id: u32, shared: &Shared) -> u64 {
    if shared.get(MODE) as usize >= M_MULTI {
        return crate::multi::page::play_look(shared) ^ 0x4d55;
    }
    let sc = &shared.scope;
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for slot in [S_STATE, S_GEN, S_SLICE_GEN, S_GRAB] {
        h = mix(h, sc[slot].get().to_bits() as u64);
    }
    h = mix(h, sc[S_SECONDS].get().to_bits() as u64);
    for p in [
        MODE, LOOP, SLICE_MODE, START, END, LOOP_START, LOOP_END, POSITION, ATTACK, FREEZE, TRIGGER,
    ] {
        h = mix(h, (shared.get(p) * 64.0) as u64);
    }
    // Playheads to the pixel.
    let w = crate::WAVE_RECT.w as f64;
    for k in 0..HEADS {
        let v = sc[S_HEADS + k].get();
        h = mix(
            h,
            if v < 0.0 {
                1 << 40
            } else {
                (v as f64 * w) as u64
            },
        );
    }
    h
}

pub fn background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 6.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 6.0, pal.lcd_on, 0.12, 1.0);
    let wa = wave_area(rect);
    c.line(wa.x, wa.cy(), wa.right(), wa.cy(), pal.lcd_on, 0.12, 1.0);
}

fn flag(
    c: &mut Canvas,
    x: f32,
    wa: R,
    col: niruaudio::gui::theme::Rgb,
    letter: &str,
    pal: &Palette,
) {
    c.line(x, wa.y, x, wa.bottom(), col, 0.9, 1.2);
    let fr = R::new(x - 5.0, wa.bottom() + 1.0, 10.0, 11.0);
    c.rrect(fr, 2.0, col, 0.95);
    c.text(
        Face::Mono,
        8.0,
        x,
        fr.y + 1.0,
        Align::Center,
        pal.lcd_bg,
        1.0,
        letter,
    );
}

thread_local! {
    /// The still part of the screen (waveform, markers, text) as pixels,
    /// keyed by everything it shows: while only the playheads move, a
    /// frame pastes it back and draws the playhead lines on top.
    static CACHE: std::cell::RefCell<Still> = const { std::cell::RefCell::new(Still {
        key: 0,
        w: 0,
        h: 0,
        px: Vec::new(),
    }) };
}

/// Saved pixels (RGBA, premultiplied, as in the canvas).
struct Still {
    key: u64,
    w: usize,
    h: usize,
    px: Vec<u8>,
}

/// Copy between the canvas and a saved block (`save` true reads the
/// canvas), limited to the canvas and its clip.
fn blit(c: &mut Canvas, st: &mut Still, x: i32, y: i32, save: bool) {
    let pw = c.pm.width() as i32;
    let ph = c.pm.height() as i32;
    let (mut cx0, mut cy0, mut cx1, mut cy1) = (0, 0, pw, ph);
    if let Some(clip) = c.clip {
        let (a, b, w, h) = device(c, clip);
        cx0 = cx0.max(a);
        cy0 = cy0.max(b);
        cx1 = cx1.min(a + w);
        cy1 = cy1.min(b + h);
    }
    let (w, h) = (st.w as i32, st.h as i32);
    let x0 = x.max(cx0);
    let x1 = (x + w).min(cx1);
    if x1 <= x0 {
        return;
    }
    let data = c.pm.data_mut();
    for yy in 0..h {
        let dy = y + yy;
        if dy < cy0 || dy >= cy1 {
            continue;
        }
        let a = ((yy * w + (x0 - x)) * 4) as usize;
        let o = ((dy * pw + x0) * 4) as usize;
        let len = ((x1 - x0) * 4) as usize;
        if save {
            st.px[a..a + len].copy_from_slice(&data[o..o + len]);
        } else {
            data[o..o + len].copy_from_slice(&st.px[a..a + len]);
        }
    }
}

/// Everything the still part depends on.
fn still_key(shared: &Shared, c: &Canvas, rect: R, pal: &Palette) -> u64 {
    let sc = &shared.scope;
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for slot in [S_STATE, S_GEN, S_SLICE_GEN, S_GRAB] {
        h = mix(h, sc[slot].get().to_bits() as u64);
    }
    h = mix(h, sc[S_SECONDS].get().to_bits() as u64);
    for p in [
        MODE, LOOP, SLICE_MODE, START, END, LOOP_START, LOOP_END, POSITION, ATTACK, FREEZE, TRIGGER,
    ] {
        h = mix(h, shared.get(p).to_bits() as u64);
    }
    for v in [
        c.scale, c.origin.0, c.origin.1, rect.x, rect.y, rect.w, rect.h,
    ] {
        h = mix(h, v.to_bits() as u64);
    }
    for col in [pal.lcd_bg, pal.lcd_on, pal.accent, pal.warn] {
        h = mix(h, (col.0 as u64) << 16 | (col.1 as u64) << 8 | col.2 as u64);
    }
    mix(h, shared as *const Shared as usize as u64)
}

/// The device-pixel rectangle of `rect` on the canvas.
fn device(c: &Canvas, rect: R) -> (i32, i32, i32, i32) {
    let s = c.scale;
    let x = ((rect.x - c.origin.0) * s).floor() as i32;
    let y = ((rect.y - c.origin.1) * s).floor() as i32;
    let r = ((rect.right() - c.origin.0) * s).ceil() as i32;
    let b = ((rect.bottom() - c.origin.1) * s).ceil() as i32;
    (x, y, r - x, b - y)
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    if shared.get(MODE) as usize >= M_MULTI {
        crate::multi::page::draw_play(c, rect, shared, pal);
        return;
    }
    let key = still_key(shared, c, rect, pal);
    let (dx, dy, dw, dh) = device(c, rect);
    CACHE.with(|cache| {
        let mut st = cache.borrow_mut();
        if st.key == key && st.w == dw.max(0) as usize && st.h == dh.max(0) as usize {
            blit(c, &mut st, dx, dy, false);
        } else {
            draw_still(id, c, rect, shared, pal);
            st.key = key;
            st.w = dw.max(0) as usize;
            st.h = dh.max(0) as usize;
            st.px.clear();
            let n = st.w * st.h * 4;
            st.px.resize(n, 0);
            // Keep it only when the whole screen was drawn.
            let whole = c.clip.is_none_or(|k| {
                k.x <= rect.x
                    && k.y <= rect.y
                    && k.right() >= rect.right()
                    && k.bottom() >= rect.bottom()
            });
            if whole {
                blit(c, &mut st, dx, dy, true);
            } else {
                st.key = 0;
            }
        }
    });
    if shared.scope[S_STATE].get() as u32 != 2 {
        return;
    }
    if suggests_drum(shared) {
        let r = hint_rect(rect);
        c.rrect(r, 3.0, pal.accent, 0.9);
        c.text(
            Face::Sans,
            8.5,
            r.x + 6.0,
            r.y + 1.5,
            Align::Left,
            pal.lcd_bg,
            1.0,
            "SHORT HIT: CLICK FOR DRUM ONE-SHOT",
        );
    }
    // 1.7.0 timing: TRIM, and the start in ms while it is dragged.
    let tr = trim_rect(rect);
    c.rrect(tr, 3.0, pal.lcd_on, 0.25);
    c.text(
        Face::Sans,
        8.5,
        tr.cx(),
        tr.y + 1.5,
        Align::Center,
        pal.lcd_on,
        1.0,
        "TRIM",
    );
    if shared.scope[S_GRAB].get() as usize == START + 1 {
        let wa = wave_area(rect);
        let x = wa.x + (shared.get(START) * 0.01).clamp(0.0, 1.0) * wa.w;
        let text = start_ms_text(shared);
        let w = c.text_width(Face::Mono, 8.5, &text, 0.0) + 8.0;
        let bx = (x + 6.0).min(wa.right() - w).max(wa.x);
        let br = R::new(bx, wa.y + 2.0, w, 12.0);
        c.rrect(br, 2.0, pal.lcd_bg, 0.9);
        c.text(
            Face::Mono,
            8.5,
            br.x + 4.0,
            br.y + 1.5,
            Align::Left,
            pal.accent,
            1.0,
            &text,
        );
    }
    let wa = wave_area(rect);
    for k in 0..HEADS {
        let v = shared.scope[S_HEADS + k].get();
        if v < 0.0 {
            continue;
        }
        let x = wa.x + v.clamp(0.0, 1.0) * wa.w;
        let col = pal.lcd_on.mix(Rgb::WHITE, 0.65);
        c.line(x, wa.y, x, wa.bottom(), col, 0.9, 1.5);
        c.polygon(
            &[
                (x - 4.0, wa.y - 1.0),
                (x + 4.0, wa.y - 1.0),
                (x, wa.y + 4.0),
            ],
            col,
            1.0,
        );
    }
}

fn draw_still(_id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    let wa = wave_area(rect);
    let on = pal.lcd_on;
    let state = sc[S_STATE].get() as u32;
    if state != 2 {
        let text = match state {
            1 => "LOADING THE SAMPLE...",
            3 => "COULD NOT READ THE SAMPLE (WAV ONLY)",
            _ => "NO SAMPLE: CLICK SAMPLE TO LOAD OR IMPORT A WAV",
        };
        c.text(
            Face::Sans,
            10.0,
            rect.cx(),
            wa.cy() - 22.0,
            Align::Center,
            on,
            0.8,
            text,
        );
        return;
    }
    let mode = (shared.get(MODE) as usize).min(M_SLICE);
    let xf = |f: f32| wa.x + f.clamp(0.0, 1.0) * wa.w;
    // The waveform as one filled shape.
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(2 * WAVE_BINS + 2);
    let half = wa.h * 0.5 - 1.0;
    for b in 0..WAVE_BINS {
        let x = wa.x + (b as f32 + 0.5) * wa.w / WAVE_BINS as f32;
        pts.push((
            x,
            wa.cy() - sc[S_WAVE + 2 * b + 1].get().clamp(0.0, 1.0) * half - 0.5,
        ));
    }
    for b in (0..WAVE_BINS).rev() {
        let x = wa.x + (b as f32 + 0.5) * wa.w / WAVE_BINS as f32;
        pts.push((
            x,
            wa.cy() - sc[S_WAVE + 2 * b].get().clamp(-1.0, 0.0) * half + 0.5,
        ));
    }
    c.polygon(&pts, on, 0.6);
    // Outside the region: dimmed.
    let (s, e) = {
        let a = shared.get(START) * 0.01;
        let b = shared.get(END) * 0.01;
        (a.min(b), a.max(b))
    };
    let dim = pal.lcd_bg;
    c.rect(R::new(wa.x, wa.y, xf(s) - wa.x, wa.h), dim, 0.65);
    c.rect(R::new(xf(e), wa.y, wa.right() - xf(e), wa.h), dim, 0.65);
    let marks = markers(shared);
    // The loop region, the slices.
    if marks[1].2 {
        let a = shared.get(LOOP_START) * 0.01;
        let b = shared.get(LOOP_END) * 0.01;
        let (a, b) = (a.min(b).clamp(s, e), a.max(b).clamp(s, e));
        c.rect(R::new(xf(a), wa.y, xf(b) - xf(a), wa.h), pal.accent, 0.12);
    }
    if mode == M_SLICE {
        let n = (sc[S_NSLICES].get() as usize).min(MAX_SLICES);
        let mut last_label = -100.0;
        for k in 0..n {
            let x = xf(sc[S_SLICES + k].get());
            if k > 0 {
                c.line(x, wa.y, x, wa.bottom(), on, 0.4, 1.0);
            }
            let next = xf(sc[S_SLICES + k + 1].get());
            if next - x >= 12.0 && x - last_label >= 14.0 {
                last_label = x;
                let label = format!("{}", k + 1);
                let w = 5.0 * label.len() as f32 + 3.0;
                c.rect(
                    R::new(x + 1.0, wa.bottom() - 11.0, w, 10.0),
                    pal.lcd_bg,
                    0.85,
                );
                c.text(
                    Face::Mono,
                    7.5,
                    x + 2.0,
                    wa.bottom() - 10.0,
                    Align::Left,
                    on,
                    0.9,
                    &label,
                );
            }
        }
    }
    // Markers.
    let grab = sc[S_GRAB].get() as usize;
    for (param, letter, shown) in marks {
        if !shown {
            continue;
        }
        let col = if param == POSITION || grab == param + 1 {
            pal.accent
        } else {
            on
        };
        flag(c, xf(shared.get(param) * 0.01), wa, col, letter, pal);
    }
    // The facts, top right.
    let secs = sc[S_SECONDS].get();
    let rate = sc[S_RATE].get() / 1000.0;
    let ch = if sc[S_CHANNELS].get() > 1.5 {
        "STEREO"
    } else {
        "MONO"
    };
    let len = if secs >= 60.0 {
        format!("{}:{:02}", (secs / 60.0) as u32, (secs % 60.0) as u32)
    } else {
        format!("{secs:.2} S")
    };
    let info = format!(
        "{len}   {rate:.1} KHZ   {ch}   {}",
        MODES[mode].to_uppercase()
    );
    c.text(
        Face::Sans,
        8.5,
        rect.right() - 10.0,
        rect.y + 3.0,
        Align::Right,
        on,
        0.75,
        &info,
    );
}

// 1.7.0 timing
/// The waveform screen's help line (TRIM, the hint, the markers).
pub fn help(x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    if shared.get(MODE) as usize >= M_MULTI {
        return Some("MULTI: the pack's keys (bright: sounding, marks: sampled)".into());
    }
    let local = R::new(0.0, 0.0, rect.w, rect.h);
    if shared.scope[S_STATE].get() as u32 != 2 {
        return None;
    }
    if trim_rect(local).contains(x, y) {
        return Some("TRIM: the start where the sound starts (-30 dB, 0.2 ms before)".into());
    }
    if suggests_drum(shared) && hint_rect(local).contains(x, y) {
        return Some("Drum one-shot: plays to its end at its own pitch on every key".into());
    }
    Some("Drag a marker (Shift: fine, 1/8 speed); S shows its time while dragged".into())
}

/// The start marker in ms from the sample's start ("S 12.3 MS").
pub fn start_ms_text(shared: &Shared) -> String {
    let ms = shared.get(START) * 0.01 * shared.scope[S_SECONDS].get() * 1000.0;
    format!("S {ms:.1} MS")
}

/// Drag the markers. Down picks the nearest shown marker (within 8 px);
/// in Granular a click elsewhere moves the grain position there. A drag
/// begun with Shift moves it at 1/8 speed (1.7.0). TRIM puts the start
/// where the sound starts.
pub fn mouse(_id: u32, ev: MouseEvent, x: f32, _y: f32, rect: R, shared: &Shared) -> bool {
    if shared.get(MODE) as usize >= M_MULTI {
        return false;
    }
    let local = R::new(0.0, 0.0, rect.w, rect.h);
    let wa = wave_area(local);
    let frac = ((x - wa.x) / wa.w).clamp(0.0, 1.0);
    let grab = &shared.scope[S_GRAB];
    let loaded = shared.scope[S_STATE].get() as u32 == 2;
    if matches!(ev, MouseEvent::Down { button: 1, .. })
        && suggests_drum(shared)
        && hint_rect(local).contains(x, _y)
    {
        apply_drum(shared);
        return true;
    }
    if matches!(ev, MouseEvent::Down { button: 1, .. })
        && loaded
        && trim_rect(local).contains(x, _y)
    {
        trim(shared);
        return true;
    }
    match ev {
        MouseEvent::Down {
            button: 1, shift, ..
        } if loaded => {
            let mut best: Option<(usize, f32)> = None;
            for (param, _, shown) in markers(shared) {
                if !shown {
                    continue;
                }
                let d = (wa.x + shared.get(param) * 0.01 * wa.w - x).abs();
                if d <= 8.0 && best.is_none_or(|b| d < b.1) {
                    best = Some((param, d));
                }
            }
            let mode = shared.get(MODE) as usize;
            let param = match best {
                Some((p, _)) => p,
                None if mode == M_GRANULAR => POSITION,
                None => return false,
            };
            grab.set((param + 1) as f32);
            // A fine drag starts where the marker is (no jump to the mouse).
            let v = if shift && best.is_some() {
                FINE.with(|f| f.set(Some((frac, shared.get(param)))));
                shared.get(param)
            } else {
                FINE.with(|f| f.set(None));
                limit(shared, param, frac * 100.0)
            };
            shared.edit(param, v, Gesture::Begin);
            true
        }
        MouseEvent::Drag => {
            let g = grab.get() as usize;
            if g == 0 {
                return false;
            }
            let param = g - 1;
            let want = match FINE.with(|f| f.get()) {
                Some((f0, v0)) => v0 + (frac - f0) * 100.0 / FINE_DRAG,
                None => frac * 100.0,
            };
            let v = limit(shared, param, want);
            shared.edit(param, v, Gesture::Drag);
            true
        }
        MouseEvent::Up => {
            let g = grab.get() as usize;
            if g == 0 {
                return false;
            }
            grab.set(0.0);
            FINE.with(|f| f.set(None));
            let param = g - 1;
            shared.edit(param, shared.get(param), Gesture::End);
            true
        }
        _ => false,
    }
}

/// Keep start before end and the loop points and position inside them.
fn limit(shared: &Shared, param: usize, v: f32) -> f32 {
    let (s, e) = (shared.get(START), shared.get(END));
    match param {
        START => v.min(e - 0.1),
        END => v.max(s + 0.1),
        LOOP_START | LOOP_END | POSITION => v.clamp(s.min(e), s.max(e)),
        _ => v,
    }
    .clamp(0.0, 100.0)
}
