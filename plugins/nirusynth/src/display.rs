//! The displays: oscillator waveforms, the filter response and the
//! envelope shapes (drawn from the parameter values), a keyboard that lights
//! the sounding voices (from `Shared::scope`), and small engraved row
//! captions for the groups.
use crate::dsp::{design, magnitude, F_OFF};
use crate::params::*;
use crate::synth::{Synth, POOL};
use crate::tables::{mip_size, Tables};
use crate::voice::plan_cycle;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;

pub const MAIN: u32 = 0;
pub const KEYS: u32 = 1;
/// Caption displays (row names beside knob rows).
pub const CAPTION: u32 = 10;

/// Scope slots: per physical voice its key (or -1) and level, then the
/// voice limit.
pub const SLOT_KEY: usize = 0;
pub const SLOT_LEVEL: usize = POOL;
pub const SLOT_LIMIT: usize = 2 * POOL;
pub const SLOTS: usize = 2 * POOL + 1;

/// The captions of each caption display, top to bottom.
pub const CAPTIONS: [&[&str]; 5] = [
    &["FILTER 1", "FILTER 2", ""],
    &["AMP", "FILTER", "ENV 3"],
    &["LFO 1", "LFO 2", "LFO 3"],
    &["SOURCE", "TARGET", "AMOUNT"],
    &[],
];

/// Audio thread: publish the voices (atomics only).
pub fn publish(s: &Synth, shared: &Shared) {
    let sc = &shared.scope;
    if sc.len() < SLOTS {
        return;
    }
    for (i, v) in s.voices.iter().enumerate().take(POOL) {
        let on = v.active && !v.dying;
        sc[SLOT_KEY + i].set(if on { v.key as f32 } else { -1.0 });
        sc[SLOT_LEVEL + i].set(if on { v.level() } else { 0.0 });
    }
}

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    match id {
        MAIN => shared.generation(),
        KEYS => {
            let mut h: u64 = shared.get(VOICES).to_bits() as u64
                ^ (shared.get(VOICE_MODE).to_bits() as u64) << 32
                ^ (shared.get(HOLD).to_bits() as u64) << 16;
            for i in 0..POOL {
                let k = slot(shared, SLOT_KEY + i) as i64 as u64;
                let l = (slot(shared, SLOT_LEVEL + i) * 12.0).round() as u64;
                h = (h ^ (k << 8 | l)).wrapping_mul(0x100_0000_01B3);
            }
            h
        }
        _ => 0,
    }
}

fn frame_box(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r, 3.0, pal.lcd_bg.mix(pal.lcd_on, 0.03), 1.0);
    c.rrect_stroke(r, 3.0, pal.lcd_dim, 1.0, 1.0);
}

/// The parts of the main display: three oscillator boxes, the filter and
/// the envelopes.
fn layout(rect: R) -> ([R; 3], R, R) {
    let pad = 8.0;
    let w = (rect.w - pad * 4.0) / 3.0;
    let osc = [0, 1, 2].map(|i| R::new(rect.x + pad + i as f32 * (w + pad), rect.y + pad, w, 62.0));
    let y = rect.y + pad + 62.0 + 6.0;
    let h = rect.bottom() - y - pad;
    let hw = (rect.w - pad * 3.0) / 2.0;
    (
        osc,
        R::new(rect.x + pad, y, hw, h),
        R::new(rect.x + pad * 2.0 + hw, y, hw, h),
    )
}

pub fn draw_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    if id >= CAPTION {
        let caps = CAPTIONS[((id - CAPTION) as usize).min(CAPTIONS.len() - 1)];
        let rows = caps.len().max(1) as f32;
        for (k, t) in caps.iter().enumerate() {
            let y = rect.y + rect.h * (k as f32 + 0.5) / rows - 5.0;
            let (hi, lo) = if pal.light {
                (Rgb::WHITE, pal.label)
            } else {
                (Rgb::BLACK, pal.label)
            };
            c.text_spaced(
                Face::Sans,
                7.5,
                rect.x,
                y + 0.8,
                Align::Left,
                hi,
                0.5,
                t,
                1.0,
            );
            c.text_spaced(Face::Sans, 7.5, rect.x, y, Align::Left, lo, 1.0, t, 1.0);
        }
        return;
    }
    c.rrect(rect, 5.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect, 5.0, pal.edge, 0.8, 1.0);
    if id == MAIN {
        let (osc, filt, env) = layout(rect);
        for b in osc.iter().chain([&filt, &env]) {
            frame_box(c, *b, pal);
        }
        // Filter grid: octaves and 12 dB lines.
        for k in 0..=9 {
            let x = filt.x + filt.w * k as f32 / 9.0;
            c.line(
                x,
                filt.y + 2.0,
                x,
                filt.bottom() - 2.0,
                pal.lcd_dim,
                0.5,
                1.0,
            );
        }
        for db in [-24.0f32, -12.0, 0.0, 12.0] {
            let y = db_y(filt, db);
            c.line(
                filt.x + 2.0,
                y,
                filt.right() - 2.0,
                y,
                pal.lcd_dim,
                if db == 0.0 { 0.9 } else { 0.5 },
                1.0,
            );
        }
    }
}

fn db_y(r: R, db: f32) -> f32 {
    // +18 dB at the top, -36 dB at the bottom.
    let t = (18.0 - db.clamp(-36.0, 18.0)) / 54.0;
    r.y + 4.0 + t * (r.h - 8.0)
}

fn label(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, t: &str) {
    c.text(Face::Mono, 8.0, x, y, align, pal.lcd_on, a, t);
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        MAIN => draw_main(c, rect, shared, pal),
        KEYS => draw_keys(c, rect, shared, pal),
        _ => {}
    }
}

fn draw_main(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let (osc, filt, env) = layout(rect);
    let tables = Tables::get();
    let g = |i: usize| shared.get(i);
    // ---- oscillators
    for (i, b) in osc.iter().enumerate() {
        let base = O1_WAVE + i * OSC_STRIDE;
        let wave = (g(base) as usize).min(WAVES.len() - 1);
        let level = g(base + 5) * 0.01;
        let a = 0.35 + 0.65 * level.min(1.0);
        label(
            c,
            b.x + 5.0,
            b.y + 3.0,
            Align::Left,
            pal,
            0.85,
            &format!("OSC {}", i + 1),
        );
        label(
            c,
            b.right() - 5.0,
            b.y + 3.0,
            Align::Right,
            pal,
            0.6,
            &WAVES[wave].to_uppercase(),
        );
        let mip = 3;
        let n = mip_size(mip);
        let cy = b.y + 38.0;
        let amp = 17.0;
        let pts: Vec<(f32, f32)> = (0..=96)
            .map(|k| {
                let p = k as f32 / 96.0;
                let v = plan_cycle(tables, wave, g(base + 1) * 0.01, mip, n, p);
                (b.x + 5.0 + p * (b.w - 10.0), cy - amp * v.clamp(-1.6, 1.6))
            })
            .collect();
        c.line(b.x + 4.0, cy, b.right() - 4.0, cy, pal.lcd_dim, 0.7, 1.0);
        c.polyline(&pts, pal.lcd_on, a, 1.4);
    }
    // ---- filter response
    let sr = 48000.0;
    let route = g(FILTER_ROUTE) >= 0.5;
    let types = [g(F1_TYPE) as usize, g(F2_TYPE) as usize];
    let coefs: Vec<_> = (0..2)
        .map(|k| {
            let b = F1_TYPE + k * FILTER_STRIDE;
            design(
                types[k],
                sr,
                g(b + 1),
                g(b + 2) * 0.01,
                g(b + 3) * 0.01,
                g(VOWEL) * 0.01,
            )
        })
        .collect();
    let pts: Vec<(f32, f32)> = (0..=120)
        .map(|k| {
            let t = k as f32 / 120.0;
            let f = 20.0 * 1000f32.powf(t);
            let m = |j: usize| {
                if types[j] == F_OFF {
                    None
                } else {
                    Some(magnitude(types[j], &coefs[j], sr, f))
                }
            };
            let total = match (m(0), m(1)) {
                (Some(a), Some(b)) if route => 0.7 * (a + b),
                (Some(a), Some(b)) => a * b,
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => 1.0,
            };
            let db = 20.0 * total.max(1e-6).log10();
            (filt.x + 2.0 + t * (filt.w - 4.0), db_y(filt, db))
        })
        .collect();
    c.polyline(&pts, pal.lcd_on, 0.95, 1.6);
    let name = |t: usize| FILTER_TYPES[t.min(FILTER_TYPES.len() - 1)].to_uppercase();
    let title = match (types[0], types[1]) {
        (F_OFF, F_OFF) => "FILTERS OFF".to_string(),
        (a, F_OFF) => name(a),
        (F_OFF, b) => name(b),
        (a, b) => format!("{} {} {}", name(a), if route { "+" } else { ">" }, name(b)),
    };
    label(
        c,
        filt.x + 5.0,
        filt.y + 3.0,
        Align::Left,
        pal,
        0.85,
        &title,
    );
    label(
        c,
        filt.right() - 5.0,
        filt.y + 3.0,
        Align::Right,
        pal,
        0.6,
        &PARAMS[F1_CUTOFF].format(g(F1_CUTOFF)).to_uppercase(),
    );
    // ---- envelopes
    let inner = R::new(env.x + 4.0, env.y + 16.0, env.w - 8.0, env.h - 20.0);
    for (k, alpha) in [(2usize, 0.3f32), (1, 0.55), (0, 1.0)] {
        let b = AMP_ATTACK + k * ENV_STRIDE;
        let pts = env_curve(
            inner,
            g(b),
            g(b + 1),
            g(b + 2) * 0.01,
            g(b + 3),
            g(b + 4) * 0.01,
        );
        c.polyline(&pts, pal.lcd_on, alpha, if k == 0 { 1.6 } else { 1.1 });
    }
    label(
        c,
        env.x + 5.0,
        env.y + 3.0,
        Align::Left,
        pal,
        0.85,
        "AMP  FILTER  ENV 3",
    );
    let total = g(AMP_ATTACK) + g(AMP_DECAY) + g(AMP_RELEASE);
    label(
        c,
        env.right() - 5.0,
        env.y + 3.0,
        Align::Right,
        pal,
        0.6,
        &PARAMS[AMP_ATTACK].format(total).to_uppercase(),
    );
}

/// An ADSR drawn with the engine's segment shapes; times on a log scale.
fn env_curve(r: R, a: f32, d: f32, s: f32, rel: f32, curve: f32) -> Vec<(f32, f32)> {
    let wt = |ms: f32| 0.05 + 0.22 * ((ms.max(0.0) + 1.0).log10() / 120_001f32.log10());
    let (wa, wd, wr) = (wt(a), wt(d), wt(rel));
    let ws = 1.0 - wa - wd - wr;
    let ra = 10f32.powf(2.0 - 2.5 * curve);
    let rd = 10f32.powf(2.0 - 6.0 * curve);
    let qa = ra / (1.0 + ra);
    let qd = rd / (1.0 + rd);
    let mut pts = Vec::with_capacity(100);
    let y = |v: f32| r.bottom() - v.clamp(0.0, 1.0) * r.h;
    let mut x0 = r.x;
    for k in 0..=24 {
        let t = k as f32 / 24.0;
        pts.push((x0 + t * wa * r.w, y((1.0 + ra) * (1.0 - qa.powf(t)))));
    }
    x0 += wa * r.w;
    for k in 1..=24 {
        let t = k as f32 / 24.0;
        let v = ((s - rd) + (1.0 - s + rd) * qd.powf(t)).max(s);
        pts.push((x0 + t * wd * r.w, y(v)));
    }
    x0 += wd * r.w;
    pts.push((x0 + ws * r.w, y(s)));
    x0 += ws * r.w;
    for k in 1..=24 {
        let t = k as f32 / 24.0;
        let v = (-rd + (s + rd) * qd.powf(t)).max(0.0);
        pts.push((x0 + t * wr * r.w, y(v)));
    }
    pts
}

fn draw_keys(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    // 88 keys, A0 to C8.
    let lo = 21u8;
    let hi = 108u8;
    let is_black = |k: u8| matches!(k % 12, 1 | 3 | 6 | 8 | 10);
    let whites = (lo..=hi).filter(|k| !is_black(*k)).count() as f32;
    let kb = R::new(rect.x + 8.0, rect.y + 16.0, rect.w - 16.0, rect.h - 21.0);
    let ww = kb.w / whites;
    let mut lit = [0.0f32; 128];
    let mut count = 0;
    for i in 0..POOL {
        let k = slot(shared, SLOT_KEY + i);
        if k >= 0.0 {
            count += 1;
            let k = (k as usize).min(127);
            lit[k] = lit[k].max(slot(shared, SLOT_LEVEL + i));
        }
    }
    let limit = VOICE_NUMBERS[(shared.get(VOICES) as usize).min(VOICE_NUMBERS.len() - 1)];
    let mode = (shared.get(VOICE_MODE) as usize).min(2);
    let text = if mode == 0 {
        format!("VOICES {count} / {limit}")
    } else {
        format!("{} {count}", VOICE_MODES[mode].to_uppercase())
    };
    label(c, rect.x + 9.0, rect.y + 4.0, Align::Left, pal, 0.85, &text);
    if shared.get(HOLD) >= 0.5 {
        label(
            c,
            rect.right() - 9.0,
            rect.y + 4.0,
            Align::Right,
            pal,
            0.9,
            "HOLD",
        );
    }
    let mut x = kb.x;
    let mut pos = [0.0f32; 128];
    for k in lo..=hi {
        if !is_black(k) {
            pos[k as usize] = x;
            let l = lit[k as usize];
            let col = pal.lcd_dim.mix(
                pal.lcd_on,
                0.25 + 0.75 * l.sqrt() * if l > 0.0 { 1.0 } else { 0.0 },
            );
            c.rect(
                R::new(x + 0.5, kb.y, ww - 1.0, kb.h),
                if l > 0.0 {
                    col
                } else {
                    pal.lcd_dim.mix(pal.lcd_on, 0.18)
                },
                1.0,
            );
            x += ww;
        }
    }
    for k in lo..=hi {
        if is_black(k) {
            let x = pos[(k - 1) as usize] + ww * 0.68;
            let l = lit[k as usize];
            let col = if l > 0.0 {
                pal.lcd_bg.mix(pal.lcd_on, 0.3 + 0.7 * l.sqrt())
            } else {
                pal.lcd_bg
            };
            c.rect(R::new(x, kb.y, ww * 0.64, kb.h * 0.6), col, 1.0);
        }
    }
}
