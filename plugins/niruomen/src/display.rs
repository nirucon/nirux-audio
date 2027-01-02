//! The score: four bars back and four bars ahead of now, the lanes as
//! bars of light on a staff of the key (the root's lines brighter), the
//! notes still to come drawn hollow, those gone by faded. A button picks
//! a new seed.
use crate::engine::{scope, VIEW_BARS};
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::music::{hash, Scale, NOTE_NAMES, SCALE_NAMES};
use niruaudio::shared::{Gesture, Shared};

pub const SCREEN: u32 = 0;
pub const RECT: R = R::new(16.0, 62.0, 828.0, 220.0);

fn roll(r: R) -> R {
    R::new(r.x + 44.0, r.y + 26.0, r.w - 56.0, r.h - 40.0)
}

fn new_seed_button(r: R) -> R {
    R::new(r.right() - 96.0, r.y + 5.0, 86.0, 16.0)
}

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100_0000_01b3)
}

pub fn look(_id: u32, shared: &Shared) -> u64 {
    let sc = &shared.scope;
    if sc.len() < scope::END {
        return 0;
    }
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = mix(h, (sc[scope::NOW].get() * 16.0) as i64 as u64);
    for s in [
        scope::RUN,
        scope::COUNT,
        scope::ROOT,
        scope::HELD,
        scope::SEED,
        scope::VIEW_NOW,
    ] {
        h = mix(h, sc[s].get().to_bits() as u64);
    }
    for p in [
        SCALE, ROOT, CLOCK, TEMPO, FOLLOW, LOCK, MODE, FAN_ON, FAN_CH, DBL_ON, DBL_CH, DRM_ON,
        DRM_CH,
    ] {
        h = mix(h, shared.get(p).to_bits() as u64);
    }
    let n = (sc[scope::COUNT].get() as usize).min(scope::NOTE_MAX);
    for k in 0..n * 4 {
        h = mix(h, sc[scope::NOTES + k].get().to_bits() as u64);
    }
    h
}

pub fn draw_background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 6.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 6.0, pal.lcd_on, 0.12, 1.0);
    let rr = roll(rect);
    c.rrect_stroke(rr, 3.0, pal.lcd_on, 0.08, 1.0);
    let b = new_seed_button(rect);
    c.rrect_stroke(b, 3.0, pal.lcd_on, 0.45, 1.0);
    c.text(
        Face::Mono,
        8.0,
        b.cx(),
        b.y + 4.0,
        Align::Center,
        pal.lcd_on,
        0.85,
        "NEW SEED",
    );
}

/// The lanes' colours and how strongly they are drawn.
fn lane_look(l: usize, pal: &Palette) -> (niruaudio::gui::theme::Rgb, f32, f32) {
    match l {
        MELODY => (pal.accent, 0.95, 4.0),
        CHORDS => (pal.lcd_on, 0.7, 5.0),
        BASS => (pal.warn, 0.85, 5.0),
        FANFARE => (pal.warn, 0.55, 3.0),
        DOUBLE => (pal.accent, 0.45, 3.0),
        DRUMS => (pal.lcd_on, 0.5, 3.0),
        _ => (pal.lcd_on, 0.35, 6.0),
    }
}

pub fn draw(_id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    if sc.len() < scope::END {
        return;
    }
    let on = pal.lcd_on;
    let run = sc[scope::RUN].get();
    let now = sc[scope::NOW].get();
    let view_now = sc[scope::VIEW_NOW].get();
    let bar = sc[scope::BAR].get().max(1.0);
    let mode = (shared.get(SCALE).round().max(0.0) as usize).min(SCALE_NAMES.len() - 1);
    let root = if run > 0.0 {
        sc[scope::ROOT].get() as usize % 12
    } else {
        shared.get(ROOT).round().max(0.0) as usize % 12
    };
    let scale = Scale::new(root, mode);
    // The header.
    let ty = rect.y + 8.0;
    let dungeon = shared.get(MODE).round() as usize == MODE_DUNGEON;
    let key = format!(
        "{} {}{}",
        NOTE_NAMES[root],
        SCALE_NAMES[mode].to_uppercase(),
        if dungeon { "  DUNGEON" } else { "" }
    );
    c.text(
        Face::Mono,
        9.0,
        rect.x + 12.0,
        ty,
        Align::Left,
        on,
        0.9,
        &key,
    );
    let seed = shared.get(SEED).round() as u32 + 1;
    let free = shared.get(CLOCK).round() as usize == CLK_FREE;
    let state = if run == 0.0 {
        if free {
            "STOPPED".to_string()
        } else {
            "WAITING FOR THE TRANSPORT".to_string()
        }
    } else if run > 1.5 {
        "HOLD".to_string()
    } else {
        let cyc = sc[scope::CYCLE].get().max(1.0);
        let bars = (cyc / bar).round() as u32;
        let into = ((now / bar).floor() as i64).rem_euclid(bars.max(1) as i64) + 1;
        let lock = if shared.get(LOCK) >= 0.5 {
            "  LOCKED"
        } else {
            ""
        };
        format!(
            "CYCLE {}  BAR {into}/{bars}{lock}",
            sc[scope::CYCLE_N].get() as u32 + 1
        )
    };
    c.text(
        Face::Mono,
        8.0,
        rect.x + 230.0,
        ty + 1.0,
        Align::Left,
        on,
        0.7,
        &state,
    );
    let fol = match shared.get(FOLLOW).round() as usize {
        FOL_ROOT => "  FOLLOWS ROOT",
        FOL_CHORD => "  FOLLOWS CHORD",
        _ => "",
    };
    c.text(
        Face::Mono,
        8.0,
        rect.right() - 106.0,
        ty + 1.0,
        Align::Right,
        on,
        0.7,
        &format!("SEED {seed}{fol}"),
    );
    // The roll.
    let rr = roll(rect);
    let n = (sc[scope::COUNT].get() as usize).min(scope::NOTE_MAX);
    let (mut lo, mut hi) = (127i32, 0i32);
    for k in 0..n {
        let key = sc[scope::NOTES + 4 * k + 1].get() as i32;
        lo = lo.min(key);
        hi = hi.max(key);
    }
    if lo > hi {
        lo = 36 + root as i32;
        hi = lo + 36;
    }
    lo -= 2;
    hi += 2;
    if hi - lo < 30 {
        let pad = (30 - (hi - lo)) / 2;
        lo -= pad;
        hi = lo + 30;
    }
    let rows = (hi - lo + 1) as f32;
    let row_h = rr.h / rows;
    let y_of = |k: i32| rr.bottom() - (k - lo) as f32 * row_h - row_h;
    for k in lo..=hi {
        if !scale.contains(k) {
            continue;
        }
        let is_root = (k - root as i32).rem_euclid(12) == 0;
        let y = y_of(k) + 0.5 * row_h;
        c.line(
            rr.x + 1.0,
            y,
            rr.right() - 1.0,
            y,
            on,
            if is_root { 0.16 } else { 0.05 },
            1.0,
        );
        if is_root {
            c.text(
                Face::Mono,
                7.0,
                rr.x - 4.0,
                y - 4.0,
                Align::Right,
                on,
                0.6,
                &niruaudio::music::note_name(k.clamp(0, 127) as u8),
            );
        }
    }
    let span = (VIEW_BARS as f32) * bar;
    let x_of = |b: f32| rr.x + (b + span) / (2.0 * span) * rr.w;
    // Bar lines.
    let first = ((now - span) / bar).ceil() as i64;
    let last = ((now + span) / bar).floor() as i64;
    for b in first..=last {
        let x = x_of(b as f32 * bar - now);
        c.line(x, rr.y + 1.0, x, rr.bottom() - 1.0, on, 0.06, 1.0);
    }
    // The notes.
    let shift = view_now - now;
    for k in 0..n {
        let s = scope::NOTES + 4 * k;
        let l = (sc[s].get() as usize).min(ALL_LANES - 1);
        let key = sc[s + 1].get() as i32;
        let t0 = sc[s + 2].get() + shift;
        let t1 = sc[s + 3].get() + shift;
        let x0 = x_of(t0.max(-span)).max(rr.x + 1.0);
        let x1 = x_of(t1.min(span)).min(rr.right() - 1.0);
        if x1 <= x0 {
            continue;
        }
        let (col, a, h) = lane_look(l, pal);
        let h = h.min(row_h * 1.6).max(2.0);
        let y = y_of(key) + 0.5 * row_h - 0.5 * h;
        let r = R::new(x0, y, x1 - x0, h);
        if t0 > 0.0 {
            // Still to come.
            c.rrect_stroke(r, 1.5, col, a * 0.8, 1.0);
        } else if t1 < 0.0 {
            c.rrect(r, 1.5, col, a * 0.35);
        } else {
            c.rrect(r, 1.5, col, a);
        }
    }
    // Now.
    let x = x_of(0.0);
    c.line(x, rr.y - 2.0, x, rr.bottom() + 2.0, pal.accent, 0.8, 1.5);
    // The legend.
    let ly = rr.bottom() + 4.0;
    let mut lx = rr.x;
    // DUNGEON shows its three lanes too, closer together.
    let (shown, step) = if dungeon {
        (ALL_LANES, 96.0)
    } else {
        (LANES, 110.0)
    };
    #[allow(clippy::needless_range_loop)]
    for l in 0..shown {
        let (col, a, _) = lane_look(l, pal);
        let (on_p, ch_p) = match l {
            FANFARE => (FAN_ON, FAN_CH),
            DOUBLE => (DBL_ON, DBL_CH),
            DRUMS => (DRM_ON, DRM_CH),
            _ => (lane(l, L_ON), lane(l, L_CHANNEL)),
        };
        let lane_on = shared.get(on_p) >= 0.5;
        let ch = shared.get(ch_p).round() as u32 + 1;
        c.rect(
            R::new(lx, ly + 3.0, 10.0, 3.0),
            col,
            if lane_on { a } else { 0.15 },
        );
        let t = format!("{} CH {ch}", ALL_LANE_NAMES[l].to_uppercase());
        c.text(
            Face::Mono,
            7.0,
            lx + 14.0,
            ly,
            Align::Left,
            on,
            if lane_on { 0.7 } else { 0.3 },
            &t,
        );
        lx += step;
    }
    let past = "PLAYED  |  TO COME";
    c.text(Face::Mono, 7.0, rr.right(), ly, Align::Right, on, 0.5, past);
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    // Relative to the display, as the editor gives it; the button and the
    // roll are laid out in editor coordinates.
    let (x, y) = (x + rect.x, y + rect.y);
    if let MouseEvent::Down { button: 1, .. } = ev {
        if new_seed_button(rect).grow(2.0).contains(x, y) {
            let cur = shared.get(SEED).round().max(0.0) as u32;
            let salt = shared
                .scope
                .get(scope::NOW)
                .map(|v| v.get().to_bits())
                .unwrap_or(0);
            let next = (cur + 1 + hash(cur ^ salt, 0x5eed) % 254) % 256;
            shared.edit(SEED, next as f32, Gesture::Single);
            return true;
        }
    }
    false
}

pub fn help(x: f32, y: f32, rect: R) -> Option<String> {
    // Relative to the display, as the editor gives it; the button and the
    // roll are laid out in editor coordinates.
    let (x, y) = (x + rect.x, y + rect.y);
    if new_seed_button(rect).grow(2.0).contains(x, y) {
        return Some("Another seed: other music, the same character".into());
    }
    if roll(rect).contains(x, y) {
        return Some("Four bars played, four to come: hollow ones are ahead".into());
    }
    None
}

/// Clicks through the real editor (`gui::probe`, the path a host window
/// takes), at scale 1.0 and 1.5.
#[cfg(test)]
mod click_tests {
    use super::*;
    use niruaudio::gui::probe::Probe;

    #[test]
    fn the_new_seed_button_and_help_answer_where_they_are_drawn() {
        for s in [1.0f32, 1.5] {
            let mut p = Probe::new::<crate::NiruOmen>(s);
            let r = p.display_rect(SCREEN).unwrap();
            let b = new_seed_button(r);
            let before = p.shared.get(SEED);
            p.click(1, b.cx(), b.cy());
            assert_ne!(p.shared.get(SEED), before, "scale {s}");
            let rl = roll(r);
            assert!(help(b.cx() - r.x, b.cy() - r.y, r)
                .unwrap()
                .contains("seed"));
            assert!(help(rl.cx() - r.x, rl.cy() - r.y, r)
                .unwrap()
                .contains("bars"));
        }
    }
}
