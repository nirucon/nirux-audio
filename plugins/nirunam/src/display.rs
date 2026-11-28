//! The model screen: what is loaded (architecture, size, rate, loudness,
//! file), the cabinet's impulse response as a picture, and level bars.
use crate::engine::*;
use crate::params::NORMALIZE;
use niruaudio::dsp::gain_to_db;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

fn file_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Fit text into `w` pixels at `size`, cutting with "..." when needed.
fn fit(c: &mut Canvas, size: f32, w: f32, text: &str) -> String {
    if c.text_width(Face::Mono, size, text, 0.0) <= w {
        return text.to_string();
    }
    let mut s: Vec<char> = text.chars().collect();
    while !s.is_empty() {
        s.pop();
        let t: String = s.iter().collect::<String>() + "...";
        if c.text_width(Face::Mono, size, &t, 0.0) <= w {
            return t;
        }
    }
    String::new()
}

/// Level 0..1 on a -60..0 dB scale.
fn level(v: f32) -> f32 {
    ((gain_to_db(v) + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Display 0 (the model and the cabinet) changes on loads; display 1
/// (the level bars) with the level.
pub fn look(id: u32, shared: &Shared) -> u64 {
    let m = &shared.meters;
    if id == 1 {
        let q = |v: f32| (level(v) * 20.0).round() as u64;
        let lin = q(m.in_rms[0].get().max(m.in_rms[1].get()));
        let lout = q(m.out_rms[0].get().max(m.out_rms[1].get()));
        return lin | (lout << 8);
    }
    let norm = shared.get(NORMALIZE) as u64;
    let gen = shared.scope[S_GEN].get() as u64;
    let strings = shared
        .strings_gen
        .load(std::sync::atomic::Ordering::Relaxed);
    gen.wrapping_mul(1_000_003) ^ strings.wrapping_mul(7919) ^ (norm << 40)
}

/// The parts that never move: the screen, the section labels, the meter troughs.
/// The parts that never move: one screen behind both displays (the bars
/// display sits right of the info display), labels and meter troughs.
pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    if id != 0 {
        return;
    }
    let screen = R::new(rect.x, rect.y, rect.w + BARS_W, rect.h);
    c.rrect(screen, 6.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(screen.shrink(0.5), 6.0, pal.lcd_on, 0.12, 1.0);
    let dim = pal.lcd_dim.mix(pal.lcd_on, 0.35);
    let x0 = rect.x + 14.0;
    let text_w = rect.w - 14.0;
    c.text_spaced(
        Face::Sans,
        8.5,
        x0,
        rect.y + 12.0,
        Align::Left,
        dim,
        1.0,
        "AMP",
        1.4,
    );
    let cy = rect.y + CAB_Y;
    c.line(x0, cy - 4.0, x0 + text_w, cy - 4.0, pal.lcd_on, 0.15, 1.0);
    c.text_spaced(Face::Sans, 8.5, x0, cy, Align::Left, dim, 1.0, "CAB", 1.4);
    let bars = R::new(rect.right(), rect.y, BARS_W, rect.h);
    for (k, label) in ["IN", "OUT"].into_iter().enumerate() {
        let b = bar_rect(bars, k);
        c.rect(b, pal.lcd_dim, 1.0);
        c.text(
            Face::Sans,
            8.0,
            b.cx(),
            b.bottom() + 5.0,
            Align::Center,
            dim,
            1.0,
            label,
        );
    }
}

/// The width of the level bars display.
pub const BARS_W: f32 = 60.0;

fn bar_rect(bars: R, k: usize) -> R {
    R::new(
        bars.x + 6.0 + k as f32 * 22.0,
        bars.y + 14.0,
        10.0,
        bars.h - 38.0,
    )
}

const CAB_Y: f32 = 94.0;

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    if id == 1 {
        draw_levels(c, rect, shared, pal);
        return;
    }
    let sc = &shared.scope;
    let on = pal.lcd_on;
    let dim = pal.lcd_dim.mix(pal.lcd_on, 0.35);
    let x0 = rect.x + 14.0;
    let text_w = rect.w - 14.0;
    let mut y = rect.y + 12.0;

    // The amp.
    y += 13.0;
    match sc[S_MODEL].get() as i32 {
        1 => {
            let arch = match sc[S_ARCH].get() as i32 {
                1 => "WAVENET",
                2 => "LSTM",
                3 => "CONVNET",
                _ => "LINEAR",
            };
            let size = SIZE_NAMES
                .get(sc[S_SIZE].get() as usize)
                .copied()
                .unwrap_or("")
                .to_uppercase();
            let title = if size.is_empty() {
                arch.to_string()
            } else {
                format!("{arch} {size}")
            };
            c.retro(x0, y, 1.7, on, None, &title);
            y += 18.0;
            let rate = sc[S_RATE].get();
            let mut line = format!("{:.1} kHz", rate / 1000.0).replace(".0 kHz", " kHz");
            let loud = sc[S_LOUD].get();
            if loud.is_finite() {
                line += &format!("   loudness {loud:+.1} dB");
                if shared.get(NORMALIZE) >= 0.5 {
                    line += &format!("   norm {:+.1}", (-18.0 - loud).clamp(-30.0, 30.0));
                }
            } else {
                line += "   loudness unknown";
            }
            let t = fit(c, 9.5, text_w, &line);
            c.text(Face::Mono, 9.5, x0, y, Align::Left, on, 0.9, &t);
            y += 14.0;
            let name = file_name(&shared.string(0));
            let mut info = format!("{} weights", sc[S_WEIGHTS].get() as u32);
            let extra = sc[S_EXTRA].get() as u32;
            if extra > 0 {
                info += &format!("   +{extra} smp latency");
            }
            let t = fit(c, 9.5, text_w, &info);
            c.text(Face::Mono, 9.5, x0, y, Align::Left, dim, 1.0, &t);
            y += 14.0;
            let t = fit(c, 9.5, text_w, &name);
            c.text(Face::Mono, 9.5, x0, y, Align::Left, dim, 1.0, &t);
        }
        2 => {
            c.retro(x0, y, 1.7, pal.warn, None, "MODEL FAILED");
            y += 18.0;
            let t = fit(c, 9.5, text_w, &file_name(&shared.string(0)));
            c.text(Face::Mono, 9.5, x0, y, Align::Left, dim, 1.0, &t);
            y += 14.0;
            c.text(
                Face::Mono,
                9.5,
                x0,
                y,
                Align::Left,
                dim,
                1.0,
                "choose another .nam file",
            );
        }
        _ => {
            c.retro(x0, y, 1.7, on, Some(pal.lcd_dim), "NO MODEL");
            y += 18.0;
            c.text(
                Face::Mono,
                9.5,
                x0,
                y,
                Align::Left,
                on,
                0.9,
                "click Amp model: import a .nam",
            );
            y += 14.0;
            c.text(
                Face::Mono,
                9.5,
                x0,
                y,
                Align::Left,
                dim,
                1.0,
                "or a zip from tone3000.com",
            );
        }
    }

    // The cabinet.
    let cy = rect.y + CAB_Y;
    let wave = R::new(x0, cy + 14.0, text_w, rect.bottom() - cy - 24.0);
    match sc[S_IR].get() as i32 {
        1 => {
            let ch = if sc[S_IR_CH].get() >= 2.0 {
                "stereo"
            } else {
                "mono"
            };
            let info = format!(
                "{} ms  {}  {:.1} kHz",
                (sc[S_IR_LEN].get() * 1000.0).round() as u32,
                ch,
                sc[S_IR_RATE].get() / 1000.0
            );
            c.text(
                Face::Mono,
                9.0,
                x0 + text_w,
                cy - 1.0,
                Align::Right,
                dim,
                1.0,
                &info,
            );
            // The first 250 ms of the response, peak per slice.
            let bw = wave.w / WAVE_BINS as f32;
            let mid = wave.cy();
            for k in 0..WAVE_BINS {
                let v = sc[S_WAVE + k].get().clamp(0.0, 1.0).sqrt();
                let h = (v * wave.h * 0.5).max(0.5);
                c.rect(
                    R::new(
                        wave.x + k as f32 * bw,
                        mid - h,
                        (bw - 1.0).max(1.0),
                        2.0 * h,
                    ),
                    on,
                    0.85,
                );
            }
        }
        2 => {
            c.text(
                Face::Mono,
                9.5,
                x0,
                wave.y,
                Align::Left,
                pal.warn,
                1.0,
                "IR failed",
            );
        }
        _ => {
            c.text(
                Face::Mono,
                9.5,
                x0,
                wave.y + 2.0,
                Align::Left,
                dim,
                1.0,
                "no IR: import a .wav cabinet",
            );
        }
    }
}

fn draw_levels(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let m = &shared.meters;
    let lin = level(m.in_rms[0].get().max(m.in_rms[1].get()));
    let lout = level(m.out_rms[0].get().max(m.out_rms[1].get()));
    for (k, v) in [lin, lout].into_iter().enumerate() {
        let bar = bar_rect(rect, k);
        let segs = 20;
        let sh = bar.h / segs as f32;
        let lit = (v * segs as f32).round() as i32;
        for s in 0..lit.min(segs) {
            let col = if s >= segs - 2 { pal.warn } else { pal.lcd_on };
            c.rect(
                R::new(
                    bar.x,
                    bar.bottom() - (s + 1) as f32 * sh + 0.5,
                    bar.w,
                    sh - 1.0,
                ),
                col,
                0.9,
            );
        }
    }
}
