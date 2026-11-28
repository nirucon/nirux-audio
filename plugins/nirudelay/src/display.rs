//! The echo pattern display: the repeats on a time line, their decay, the
//! current time and sync, and the live echo level.
use crate::params::*;
use crate::{SCOPE_BPM, SCOPE_LEN, SCOPE_LEVEL, SCOPE_MS};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

/// A repeat: time (ms), level (linear), channel (0 left/both, 1 right).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tap {
    pub ms: f32,
    pub level: f32,
    pub ch: u8,
}

pub const MAX_TAPS: usize = 48;

/// The echo pattern of the settings: an impulse through the loop, on a grid
/// of head spacings (a third of Time in Multi, Time otherwise). Returns the
/// taps and how many there are, up to `span` ms.
pub fn pattern(values: &[f32], ms: f32, span: f32) -> ([Tap; MAX_TAPS], usize) {
    let mode = values[MODE] as usize;
    let stereo = values[STEREO] as usize;
    let multi = mode == MODE_MULTI;
    let heads = HEAD_MASK[(values[HEADS] as usize).min(HEAD_MASK.len() - 1)];
    let fb = if values[FREEZE] >= 0.5 {
        1.0
    } else {
        values[FEEDBACK] / 100.0
    };
    let unit = if multi { ms / 3.0 } else { ms };
    let steps = ((span / unit.max(0.1)) as usize).clamp(1, 60);
    let n_on = heads.iter().filter(|h| **h).count().max(1) as f32;
    let scale = if multi { 1.0 / n_on.sqrt() } else { 1.0 };
    // Write amplitude per grid step (step 0 is the input impulse).
    let mut w = [0.0f32; 61];
    w[0] = 1.0;
    let mut taps = [Tap::default(); MAX_TAPS];
    let mut count = 0;
    // The repeat number decides the side in ping-pong.
    let mut pass = [0u32; 61];
    for t in 1..=steps {
        let mut tap = 0.0;
        let mut p = 0;
        if multi {
            for (h, on) in heads.iter().enumerate() {
                let pos = h + 1;
                if *on && t >= pos {
                    tap += w[t - pos];
                    p = p.max(pass[t - pos] + 1);
                }
            }
            tap *= scale;
        } else {
            tap = w[t - 1];
            p = pass[t - 1] + 1;
        }
        pass[t] = p;
        // Saturation bounds the loop like the real one.
        w[t] = (fb * tap * scale).min(1.2);
        if tap > 1e-4 && count < MAX_TAPS {
            let ch = if stereo == ST_PINGPONG {
                ((p + 1) % 2) as u8
            } else {
                0
            };
            taps[count] = Tap {
                ms: t as f32 * unit,
                level: tap.min(1.5),
                ch,
            };
            count += 1;
        }
    }
    (taps, count)
}

pub fn look(shared: &Shared) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for i in 0..shared.params.len() {
        mix(shared.get(i).to_bits() as u64);
    }
    if shared.scope.len() >= SCOPE_LEN {
        mix(shared.scope[SCOPE_MS].get().round() as u64);
        mix(shared.scope[SCOPE_BPM].get().round() as u64);
        mix((shared.scope[SCOPE_LEVEL].get().sqrt() * 14.0).min(14.0) as u64);
    }
    h
}

fn db_height(level: f32) -> f32 {
    let db = 20.0 * level.max(1e-6).log10();
    ((db + 48.0) / 48.0).clamp(0.0, 1.0)
}

fn fmt_ms(ms: f32) -> String {
    if ms >= 1000.0 {
        format!("{:.2} S", ms / 1000.0)
    } else if ms >= 10.0 {
        format!("{ms:.0} MS")
    } else {
        format!("{ms:.1} MS")
    }
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let values: Vec<f32> = (0..shared.params.len()).map(|i| shared.get(i)).collect();
    let (live_ms, bpm, level) = if shared.scope.len() >= SCOPE_LEN {
        (
            shared.scope[SCOPE_MS].get(),
            shared.scope[SCOPE_BPM].get(),
            shared.scope[SCOPE_LEVEL].get(),
        )
    } else {
        (0.0, 120.0, 0.0)
    };
    let bpm = if bpm > 1.0 { bpm } else { 120.0 };
    let ms = time_ms(&values, bpm as f64);
    let mode = values[MODE] as usize;
    let stereo = values[STEREO] as usize;
    let frozen = values[FREEZE] >= 0.5;

    // The glass.
    c.rrect(rect, 5.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 5.0, pal.edge, 0.8, 1.0);
    let plot = R::new(rect.x + 14.0, rect.y + 30.0, rect.w - 80.0, rect.h - 52.0);
    let span = ms * 4.5;
    let x_of = |t: f32| plot.x + plot.w * (t / span).clamp(0.0, 1.0);
    let base = plot.bottom();

    // Header line: mode, time, sync.
    let title = match mode {
        MODE_TAPE => "TAPE ECHO",
        MODE_MULTI => "MULTI-HEAD TAPE",
        MODE_BBD => "BUCKET BRIGADE",
        MODE_DIGITAL => "DIGITAL",
        _ => "REVERSE",
    };
    c.text_spaced(
        Face::Sans,
        9.5,
        rect.x + 14.0,
        rect.y + 9.0,
        Align::Left,
        pal.lcd_on,
        1.0,
        title,
        1.2,
    );
    let sync = values[SYNC] as usize;
    let sync_txt = if sync == 0 {
        "FREE".to_string()
    } else {
        format!(
            "SYNC {} AT {:.0} BPM",
            SYNCS[sync.min(SYNCS.len() - 1)],
            bpm
        )
    };
    let heads_txt = if mode == MODE_MULTI {
        format!(
            "HEADS {}",
            HEAD_SETS[(values[HEADS] as usize).min(HEAD_SETS.len() - 1)]
        )
    } else {
        String::new()
    };
    let info = format!(
        "{}   {}   {}",
        fmt_ms(ms),
        sync_txt,
        STEREOS[stereo.min(3)].to_uppercase()
    );
    c.text(
        Face::Mono,
        9.5,
        plot.right(),
        rect.y + 9.0,
        Align::Right,
        pal.lcd_on,
        1.0,
        &info,
    );
    if !heads_txt.is_empty() {
        c.text(
            Face::Mono,
            9.0,
            rect.x + 160.0,
            rect.y + 9.5,
            Align::Left,
            pal.lcd_on,
            0.7,
            &heads_txt,
        );
    }

    // The time line with a tick per Time.
    c.line(plot.x, base, plot.right(), base, pal.lcd_on, 0.5, 1.0);
    for k in 0..=4 {
        let x = x_of(k as f32 * ms);
        c.line(x, base, x, base + 4.0, pal.lcd_on, 0.6, 1.0);
        c.line(x, plot.y, x, base, pal.lcd_on, 0.12, 1.0);
        let lbl = if k == 0 {
            "0".to_string()
        } else {
            fmt_ms(k as f32 * ms)
        };
        c.text(
            Face::Mono,
            8.0,
            x,
            base + 6.0,
            Align::Center,
            pal.lcd_on,
            0.65,
            &lbl,
        );
    }
    // The dry hit at zero.
    c.rect(
        R::new(x_of(0.0) - 1.0, plot.y, 2.0, plot.h),
        pal.lcd_on,
        0.5,
    );

    let (taps, n) = pattern(&values, ms, span);
    let diffusion = values[DIFFUSION] / 100.0;
    let wide = stereo == ST_WIDE;
    for tap in &taps[..n] {
        let h = db_height(tap.level) * plot.h;
        if h < 1.0 {
            continue;
        }
        let x = x_of(tap.ms);
        let bw = 5.0;
        let col = if tap.ch == 1 { pal.accent } else { pal.lcd_on };
        if diffusion > 0.01 {
            // Smear toward a wash: a fading tail after each repeat.
            let tw = (plot.w / 4.5) * (0.2 + 0.8 * diffusion);
            let pts = [
                (x, base),
                (x, base - h * 0.85),
                ((x + tw).min(plot.right()), base),
            ];
            c.polygon(&pts, col, 0.18 + 0.2 * diffusion);
        }
        if mode == MODE_REVERSE {
            // A reversed swell rising into the repeat.
            let sw = (plot.w / 4.5 * 0.6).min(x - plot.x);
            c.polygon(&[(x - sw, base), (x, base - h), (x, base)], col, 0.45);
            c.rect(R::new(x - 1.5, base - h, 3.0, h), col, 1.0);
        } else {
            c.rect(R::new(x - bw * 0.5, base - h, bw, h), col, 1.0);
            c.rect(
                R::new(x - bw * 0.5 - 1.0, base - h, bw + 2.0, 2.0),
                col,
                1.0,
            );
        }
        if wide {
            let xr = x_of(tap.ms * 1.06);
            c.rect(
                R::new(xr - 1.0, base - h * 0.9, 2.0, h * 0.9),
                pal.accent,
                0.9,
            );
        }
    }
    if stereo == ST_PINGPONG {
        c.text(
            Face::Sans,
            7.5,
            plot.x + 8.0,
            plot.y,
            Align::Left,
            pal.lcd_on,
            1.0,
            "L",
        );
        c.text(
            Face::Sans,
            7.5,
            plot.x + 20.0,
            plot.y,
            Align::Left,
            pal.accent,
            1.0,
            "R",
        );
    }
    // The read head while it glides to a new time.
    if live_ms > 0.0 && (live_ms - ms).abs() > 0.5 && !matches!(mode, MODE_REVERSE) {
        let x = x_of(live_ms);
        c.line(x, plot.y, x, base, pal.warn, 0.9, 1.5);
    }
    if frozen {
        let t = "FREEZE";
        c.text_spaced(
            Face::Sans,
            10.0,
            plot.cx(),
            plot.y - 1.0,
            Align::Center,
            pal.warn,
            1.0,
            t,
            2.0,
        );
    }

    // The echo level, live.
    let m = R::new(rect.right() - 46.0, rect.y + 30.0, 10.0, plot.h);
    c.rect(m, pal.lcd_on, 0.12);
    let lh = db_height(level) * m.h;
    c.rect(R::new(m.x, m.bottom() - lh, m.w, lh), pal.lcd_on, 1.0);
    c.text(
        Face::Sans,
        7.5,
        m.cx(),
        m.bottom() + 6.0,
        Align::Center,
        pal.lcd_on,
        0.65,
        "ECHO",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::param::ParamInfo;

    fn defaults() -> Vec<f32> {
        PARAMS.iter().map(|p: &ParamInfo| p.default).collect()
    }

    #[test]
    fn the_pattern_decays_per_feedback() {
        let mut v = defaults();
        v[MODE] = MODE_TAPE as f32;
        v[FEEDBACK] = 50.0;
        let (taps, n) = pattern(&v, 300.0, 1350.0);
        assert_eq!(n, 4);
        assert!((taps[0].ms - 300.0).abs() < 1e-3);
        assert!((taps[1].level - 0.5).abs() < 1e-4);
        assert!((taps[2].level - 0.25).abs() < 1e-4);
    }

    #[test]
    fn multi_head_taps_land_on_the_heads() {
        let mut v = defaults();
        v[MODE] = MODE_MULTI as f32;
        v[HEADS] = 6.0;
        v[FEEDBACK] = 0.0;
        let (taps, n) = pattern(&v, 300.0, 1350.0);
        assert_eq!(n, 3);
        for (k, t) in taps[..n].iter().enumerate() {
            assert!((t.ms - 100.0 * (k + 1) as f32).abs() < 1e-3);
        }
    }
}
