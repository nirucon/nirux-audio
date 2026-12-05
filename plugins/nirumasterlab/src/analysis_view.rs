//! The live analysis (0.15): a real-time spectrum with the style's
//! target, a spectrogram, a vectorscope (goniometer) with correlation,
//! and the short-term loudness with the PSR (peak to short-term
//! loudness) over the last minute.
//!
//! The audio comes from the engine through the lock-free tap
//! (`nirumasterlab_core::livetap`); everything here runs on the editor
//! thread when the display draws, which it does at the meters' pace
//! (ten frames a second while the music plays, none while it stops). The
//! tap only writes while an analysis is on screen.
use crate::ui::{self, scope};
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::{AtomicF32, Shared};
use nirumasterlab_core::analysis::THIRD_OCTAVES;
use nirumasterlab_core::livetap;
use std::collections::VecDeque;
use std::sync::Mutex;

const N: usize = 4096;
/// Spectrum points (1/12 octave from 20 Hz).
const FAST: usize = 120;
/// Spectrogram rows and columns.
const ROWS: usize = 40;
const COLS: usize = 150;
/// The PSR history: one value every half second, a minute.
const HIST: usize = 120;
/// The spectrum's range (dB, 500 Hz to 2 kHz at 0).
const TOP_DB: f32 = 18.0;
const BOTTOM_DB: f32 = -42.0;

struct State {
    key: usize,
    fft: Fft,
    win: Vec<f32>,
    buf: Vec<Complex>,
    l: Vec<f32>,
    r: Vec<f32>,
    fast: Vec<f32>,
    slow: Vec<f32>,
    slow_on: bool,
    gram: VecDeque<Vec<f32>>,
    last: u32,
    peaks: VecDeque<(u32, f32)>,
    age: u32,
    half: u32,
    psr: VecDeque<f32>,
    psr_now: f32,
}

impl State {
    fn new(key: usize) -> Self {
        State {
            key,
            fft: Fft::new(N),
            win: hann(N),
            buf: vec![Complex::new(0.0, 0.0); N],
            l: vec![0.0; N],
            r: vec![0.0; N],
            fast: vec![-120.0; FAST],
            slow: vec![-120.0; THIRD_OCTAVES.len()],
            slow_on: false,
            gram: VecDeque::with_capacity(COLS + 1),
            last: 0,
            peaks: VecDeque::new(),
            age: 0,
            half: 0,
            psr: VecDeque::with_capacity(HIST + 1),
            psr_now: f32::NAN,
        }
    }
}

static STATES: Mutex<Vec<State>> = Mutex::new(Vec::new());

fn fast_freq(i: usize) -> f32 {
    20.0 * 2f32.powf(i as f32 / 12.0)
}

fn row_freq(i: usize) -> f32 {
    20.0 * 1000f32.powf(i as f32 / (ROWS - 1) as f32)
}

/// Energy (power) in the band [lo, hi) of a power spectrum, at least the
/// nearest bin's (narrow bands at the bottom).
fn band_power(p: &[f32], lo: f32, hi: f32, hz_per_bin: f32) -> f32 {
    let a = (lo / hz_per_bin).floor().max(1.0) as usize;
    let b = ((hi / hz_per_bin).ceil() as usize).min(p.len() - 1);
    if b <= a {
        return p[a.min(p.len() - 1)];
    }
    p[a..b].iter().sum()
}

fn tap(shared: &Shared) -> &[AtomicF32] {
    let end = (scope::TAP + livetap::SLOTS).min(shared.scope.len());
    shared.scope.get(scope::TAP..end).unwrap_or(&[])
}

/// Take what the tap has now into the state.
fn update(st: &mut State, shared: &Shared) {
    let slots = tap(shared);
    livetap::request(slots);
    let c = livetap::count(slots);
    let new = livetap::since(st.last, c);
    st.last = c;
    if new == 0 {
        return;
    }
    let sr = ui::slot(shared, scope::RATE).max(8000.0);
    livetap::read(slots, &mut st.l, &mut st.r);
    // The newest frames' peak, for the PSR (the last three seconds).
    let k = (new as usize).min(N);
    let pk = st.l[N - k..]
        .iter()
        .chain(st.r[N - k..].iter())
        .fold(0.0f32, |m, v| m.max(v.abs()));
    st.age = st.age.wrapping_add(new);
    st.peaks.push_back((st.age, pk));
    let span = (3.0 * sr) as u32;
    while st
        .peaks
        .front()
        .is_some_and(|(t, _)| st.age.wrapping_sub(*t) > span)
    {
        st.peaks.pop_front();
    }
    let peak = st.peaks.iter().fold(0.0f32, |m, p| m.max(p.1));
    let short = ui::slot(shared, scope::SHORT);
    st.psr_now = if peak > 1e-6 && short > -70.0 {
        20.0 * peak.log10() - short
    } else {
        f32::NAN
    };
    st.half += new;
    if st.half as f32 >= 0.5 * sr {
        st.half = 0;
        st.psr.push_back(st.psr_now);
        if st.psr.len() > HIST {
            st.psr.pop_front();
        }
    }
    // The spectrum of the mid.
    for i in 0..N {
        st.buf[i] = Complex::new(0.5 * (st.l[i] + st.r[i]) * st.win[i], 0.0);
    }
    st.fft.forward(&mut st.buf);
    let hz = sr / N as f32;
    let p: Vec<f32> = st.buf[..N / 2].iter().map(|c| c.norm_sqr()).collect();
    let db = |e: f32| 10.0 * (e.max(1e-20)).log10();
    let step = 2f32.powf(1.0 / 24.0);
    for (i, x) in st.fast.iter_mut().enumerate() {
        let f = fast_freq(i);
        let v = db(band_power(&p, f / step, f * step, hz));
        // Up at once, down at about 20 dB a second.
        *x = v.max(*x - 2.0);
    }
    let third = 2f32.powf(1.0 / 6.0);
    for (i, f) in THIRD_OCTAVES.iter().enumerate() {
        let v = db(band_power(&p, f / third, f * third, hz));
        st.slow[i] = if st.slow_on {
            st.slow[i] + 0.08 * (v - st.slow[i])
        } else {
            v
        };
    }
    st.slow_on = true;
    let rs = 1000f32.powf(0.5 / (ROWS - 1) as f32);
    let col: Vec<f32> = (0..ROWS)
        .map(|i| {
            let f = row_freq(i);
            db(band_power(&p, f / rs, f * rs, hz))
        })
        .collect();
    st.gram.push_back(col);
    if st.gram.len() > COLS {
        st.gram.pop_front();
    }
}

/// The level the curves are drawn against: the 500 Hz to 2 kHz region
/// of the slow spectrum reads 0 dB (as the Tonal page and the targets).
fn norm(st: &State) -> f32 {
    let v: Vec<f32> = THIRD_OCTAVES
        .iter()
        .zip(&st.slow)
        .filter(|(f, _)| (500.0..=2000.0).contains(*f))
        .map(|(_, v)| *v)
        .collect();
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * ((f / 20.0).ln() / 1000f32.ln()).clamp(0.0, 1.0)
}

fn sy(p: &R, db: f32) -> f32 {
    let t = ((db - BOTTOM_DB) / (TOP_DB - BOTTOM_DB)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

fn cap(c: &mut Canvas, x: f32, y: f32, pal: &Palette, t: &str) {
    c.text_spaced(Face::Sans, 7.5, x, y, Align::Left, pal.lcd_on, 0.75, t, 0.6);
}

// ---------------------------------------------------------------- target

type Target = Vec<(f32, f32, f32)>;

static TARGETS: Mutex<Vec<(String, Option<Target>)>> = Mutex::new(Vec::new());

/// The target curve of the style the preset belongs to; computed once on
/// a thread of its own, so the first frames draw without it.
fn target(shared: &Shared) -> Option<(String, Target)> {
    let style = nirumasterlab_core::tonal::style_of_preset(&shared.preset_name())?;
    let mut t = TARGETS.lock().ok()?;
    if let Some((_, v)) = t.iter().find(|(s, _)| *s == style) {
        return v.clone().map(|v| (style, v));
    }
    t.push((style.clone(), None));
    let s2 = style.clone();
    std::thread::spawn(move || {
        let curve = nirumasterlab_core::tonal::target_for(&s2).map(|t| {
            t.curve
                .iter()
                .zip(&t.tolerance)
                .map(|((f, d), tol)| (*f, *d, *tol))
                .collect::<Target>()
        });
        if let (Some(c), Ok(mut t)) = (curve, TARGETS.lock()) {
            if let Some(e) = t.iter_mut().find(|(s, _)| *s == s2) {
                e.1 = Some(c);
            }
        }
    });
    None
}

// ---------------------------------------------------------------- panels

fn spectrum(c: &mut Canvas, p: R, st: &State, shared: &Shared, pal: &Palette, labels: bool) {
    let ink = pal.lcd_on;
    c.rrect_stroke(p, 2.0, ink, 0.18, 1.0);
    for db in [12.0f32, 0.0, -12.0, -24.0, -36.0] {
        let y = sy(&p, db);
        c.line(
            p.x,
            y,
            p.right(),
            y,
            ink,
            if db == 0.0 { 0.16 } else { 0.06 },
            1.0,
        );
    }
    for (f, t) in [(100.0, "100"), (1000.0, "1k"), (10000.0, "10k")] {
        let x = fx(&p, f);
        c.line(x, p.y, x, p.bottom(), ink, 0.07, 1.0);
        if labels {
            c.text(
                Face::Mono,
                7.0,
                x + 2.0,
                p.bottom() - 10.0,
                Align::Left,
                ink,
                0.45,
                t,
            );
        }
    }
    if !st.slow_on {
        return;
    }
    let n0 = norm(st);
    if let Some((style, t)) = target(shared) {
        let mut up: Vec<(f32, f32)> = t
            .iter()
            .map(|(f, d, tol)| (fx(&p, *f), sy(&p, d + tol)))
            .collect();
        let mut dn: Vec<(f32, f32)> = t
            .iter()
            .map(|(f, d, tol)| (fx(&p, *f), sy(&p, d - tol)))
            .collect();
        dn.reverse();
        up.extend(dn);
        c.polygon(&up, pal.accent, 0.18);
        if labels {
            c.text(
                Face::Sans,
                7.5,
                p.right() - 6.0,
                p.y + 4.0,
                Align::Right,
                ink,
                0.6,
                &format!("{style} target"),
            );
        }
    }
    let fast: Vec<(f32, f32)> = (0..FAST)
        // A 1/12 octave holds a quarter of a third octave's energy.
        .map(|i| (fx(&p, fast_freq(i)), sy(&p, st.fast[i] + 6.02 - n0)))
        .filter(|(x, _)| *x <= p.right())
        .collect();
    c.polyline(&fast, ink, 0.55, 1.0);
    let slow: Vec<(f32, f32)> = THIRD_OCTAVES
        .iter()
        .zip(&st.slow)
        .map(|(f, v)| (fx(&p, *f), sy(&p, v - n0)))
        .collect();
    c.polyline(&slow, ink, 0.95, 1.8);
}

fn spectrogram(c: &mut Canvas, p: R, st: &State, pal: &Palette) {
    c.rrect_stroke(p, 2.0, pal.lcd_on, 0.18, 1.0);
    let cw = p.w / COLS as f32;
    let rh = p.h / ROWS as f32;
    let top = st
        .gram
        .iter()
        .flat_map(|col| col.iter())
        .fold(-120.0f32, |m, v| m.max(*v));
    let x0 = p.right() - cw * st.gram.len() as f32;
    for (j, col) in st.gram.iter().enumerate() {
        for (i, v) in col.iter().enumerate() {
            // 60 dB of range under the loudest cell.
            let a = ((v - top + 60.0) / 60.0).clamp(0.0, 1.0);
            if a < 0.04 {
                continue;
            }
            let r = R::new(
                x0 + cw * j as f32,
                p.bottom() - rh * (i + 1) as f32,
                cw + 0.5,
                rh + 0.5,
            );
            c.rect(r, pal.lcd_on, a * a * 0.9);
        }
    }
}

fn vectorscope(c: &mut Canvas, p: R, st: &State, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    c.rrect_stroke(p, 2.0, ink, 0.18, 1.0);
    let (cx, cy) = (p.cx(), p.cy());
    let rad = p.w.min(p.h) * 0.46;
    // M up, S across: mono is a vertical line, wide stereo a round cloud.
    c.line(cx, cy - rad, cx, cy + rad, ink, 0.1, 1.0);
    c.line(cx - rad, cy, cx + rad, cy, ink, 0.1, 1.0);
    let d = rad * std::f32::consts::FRAC_1_SQRT_2;
    c.line(cx - d, cy - d, cx + d, cy + d, ink, 0.07, 1.0);
    c.line(cx + d, cy - d, cx - d, cy + d, ink, 0.07, 1.0);
    c.text(Face::Sans, 7.0, cx, p.y + 2.0, Align::Center, ink, 0.5, "M");
    c.text(
        Face::Sans,
        7.0,
        p.x + 4.0,
        cy - 9.0,
        Align::Left,
        ink,
        0.5,
        "L",
    );
    c.text(
        Face::Sans,
        7.0,
        p.right() - 4.0,
        cy - 9.0,
        Align::Right,
        ink,
        0.5,
        "R",
    );
    if st.slow_on {
        let k = rad * std::f32::consts::FRAC_1_SQRT_2;
        for i in (N - 2048..N).step_by(2) {
            let (a, b) = (st.l[i], st.r[i]);
            let x = cx + (b - a) * k;
            let y = cy - (a + b) * k;
            if p.contains(x, y) {
                c.rect(R::new(x - 0.6, y - 0.6, 1.4, 1.4), ink, 0.45);
            }
        }
    }
    let _ = shared;
}

fn correlation(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    let corr = ui::slot(shared, scope::CORR).clamp(-1.0, 1.0);
    c.rrect_stroke(r, 2.0, ink, 0.2, 1.0);
    let mid = r.cx();
    let x = mid + corr * r.w * 0.5;
    let (a, b) = if x < mid { (x, mid) } else { (mid, x) };
    let col = if corr < 0.0 { pal.warn } else { ink };
    c.rect(R::new(a, r.y + 1.0, (b - a).max(1.0), r.h - 2.0), col, 0.8);
    c.line(mid, r.y - 2.0, mid, r.bottom() + 2.0, ink, 0.4, 1.0);
}

fn history(c: &mut Canvas, p: R, st: &State, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    c.rrect_stroke(p, 2.0, ink, 0.18, 1.0);
    // Short-term loudness from the meters' history (-40 to -4 LUFS).
    let pos = ui::slot(shared, scope::HIST_POS) as usize;
    let ly = |v: f32| p.bottom() - p.h * ((v + 40.0) / 36.0).clamp(0.0, 1.0);
    let n = scope::HIST_LEN;
    let mut pts = Vec::with_capacity(n);
    for k in 0..n {
        let v = ui::slot(shared, scope::HIST + (pos + k) % n);
        if v > -70.0 {
            pts.push((p.x + p.w * k as f32 / (n - 1) as f32, ly(v)));
        }
    }
    if pts.len() > 1 {
        c.polyline(&pts, ink, 0.9, 1.4);
    }
    // PSR (0 to 24 dB), the dimmer line.
    let py = |v: f32| p.bottom() - p.h * (v / 24.0).clamp(0.0, 1.0);
    let off = HIST - st.psr.len();
    let pts: Vec<(f32, f32)> = st
        .psr
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
        .map(|(k, v)| (p.x + p.w * (k + off) as f32 / (HIST - 1) as f32, py(*v)))
        .collect();
    if pts.len() > 1 {
        c.polyline(&pts, pal.led, 0.8, 1.2);
    }
    let short = ui::slot(shared, scope::SHORT);
    let s = if short > -70.0 {
        format!("SHORT-TERM {short:.1} LUFS")
    } else {
        "SHORT-TERM --".into()
    };
    let psr = if st.psr_now.is_finite() {
        format!("PSR {:.1} DB", st.psr_now)
    } else {
        "PSR --".into()
    };
    c.text(
        Face::Mono,
        8.0,
        p.x + 6.0,
        p.y + 4.0,
        Align::Left,
        ink,
        0.9,
        &s,
    );
    c.text(
        Face::Mono,
        8.0,
        p.right() - 6.0,
        p.y + 4.0,
        Align::Right,
        pal.led,
        0.9,
        &psr,
    );
}

fn with_state<T>(shared: &Shared, f: impl FnOnce(&mut State) -> T) -> Option<T> {
    let key = shared as *const Shared as usize;
    let mut all = STATES.lock().ok()?;
    if !all.iter().any(|s| s.key == key) {
        // Editors come and go (a plugin's window): keep the last few.
        if all.len() >= 4 {
            all.remove(0);
        }
        all.push(State::new(key));
    }
    all.iter_mut().find(|s| s.key == key).map(f)
}

/// Take in what the tap has (and ask for more) without drawing: the
/// pictures play audio before the window exists.
pub fn feed(shared: &Shared) {
    with_state(shared, |st| update(st, shared));
}

/// Draw the analysis in `rect`; a narrow rect gets the compact layout.
pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette, glass: bool) {
    if glass {
        ui::glass(c, rect, pal);
    }
    if rect.w < 60.0 || rect.h < 60.0 {
        return;
    }
    with_state(shared, |st| {
        update(st, shared);
        panels(c, rect, st, shared, pal);
    });
}

fn panels(c: &mut Canvas, rect: R, st: &State, shared: &Shared, pal: &Palette) {
    let r = rect.shrink(10.0);
    if rect.w < 360.0 {
        // Compact: the vectorscope, correlation, the spectrum, the numbers.
        cap(c, r.x, r.y, pal, "LIVE");
        let side = r.w.min(r.h * 0.42);
        let v = R::new(r.x + (r.w - side) * 0.5, r.y + 14.0, side, side);
        vectorscope(c, v, st, shared, pal);
        correlation(c, R::new(r.x, v.bottom() + 6.0, r.w, 6.0), shared, pal);
        let sp = R::new(r.x, v.bottom() + 20.0, r.w, (r.h * 0.3).max(40.0));
        spectrum(c, sp, st, shared, pal, false);
        let h = R::new(
            r.x,
            sp.bottom() + 8.0,
            r.w,
            (r.bottom() - sp.bottom() - 8.0).max(0.0),
        );
        if h.h > 30.0 {
            history(c, h, st, shared, pal);
        }
        return;
    }
    let lw = (r.w * 0.64).round();
    let top_h = (r.h * 0.56).round();
    cap(c, r.x, r.y, pal, "SPECTRUM (MID, 500 HZ TO 2 KHZ AT 0 DB)");
    let sp = R::new(r.x, r.y + 14.0, lw, top_h - 14.0);
    spectrum(c, sp, st, shared, pal, true);
    cap(c, r.x, sp.bottom() + 6.0, pal, "SPECTROGRAM");
    let sg = R::new(r.x, sp.bottom() + 20.0, lw, r.bottom() - sp.bottom() - 20.0);
    spectrogram(c, sg, st, pal);
    let rx = r.x + lw + 12.0;
    let rw = r.right() - rx;
    cap(c, rx, r.y, pal, "VECTORSCOPE AND CORRELATION");
    let side = rw.min(top_h - 34.0);
    let v = R::new(rx + (rw - side) * 0.5, r.y + 14.0, side, side);
    vectorscope(c, v, st, shared, pal);
    correlation(c, R::new(rx, v.bottom() + 6.0, rw, 7.0), shared, pal);
    cap(
        c,
        rx,
        sp.bottom() + 6.0,
        pal,
        "LOUDNESS AND PSR, LAST MINUTE",
    );
    history(
        c,
        R::new(rx, sp.bottom() + 20.0, rw, r.bottom() - sp.bottom() - 20.0),
        st,
        shared,
        pal,
    );
}

/// Changes at the meters' pace while something plays.
pub fn look(shared: &Shared) -> u64 {
    let f = ui::slot(shared, scope::FRAME).to_bits() as u64;
    let c = livetap::count(tap(shared)) as u64;
    f ^ c.rotate_left(32) ^ 0xa1a1_0000
}

/// Hover help for the analysis.
pub fn help() -> String {
    "Live: spectrum against the style target, spectrogram, vectorscope, loudness and PSR".into()
}
