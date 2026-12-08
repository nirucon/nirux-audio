//! The three displays: the spectra of the mix and the reference with
//! their difference, the meters side by side, and the guidance with the
//! listening state and the reference's playhead.
use crate::engine::{self, scope};
use crate::guide;
use crate::meter::{band_hz, stat, Stats, BANDS, FLOOR};
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};

pub const SPECTRUM: u32 = 0;
pub const METERS: u32 = 1;
pub const GUIDE: u32 = 2;

/// The spectrum's range: relative level (dB around the 100 Hz to 8 kHz
/// mean) and the difference strip.
const TOP: f32 = 15.0;
const BOTTOM: f32 = -33.0;
const DIFF: f32 = 12.0;
const F_LO: f32 = 20.0;
const F_HI: f32 = 20000.0;

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, text);
}

fn glass(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
}

/// The plot of the spectrum and the difference strip below it.
pub fn plots(rect: R) -> (R, R) {
    let x = rect.x + 30.0;
    let w = rect.w - 40.0;
    let top = R::new(x, rect.y + 20.0, w, rect.h - 92.0);
    let diff = R::new(x, top.bottom() + 12.0, w, 44.0);
    (top, diff)
}

fn fx(p: &R, f: f32) -> f32 {
    let t = (f / F_LO).log2() / (F_HI / F_LO).log2();
    p.x + p.w * t.clamp(0.0, 1.0)
}

fn dy(p: &R, db: f32) -> f32 {
    let t = ((db - BOTTOM) / (TOP - BOTTOM)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

fn diff_y(p: &R, d: f32) -> f32 {
    p.cy() - p.h * 0.5 * (d / DIFF).clamp(-1.0, 1.0)
}

/// What the comparison uses: the reference's stats and spectrum, whole
/// file or as played (when it has played), and a label.
pub struct Sides {
    pub mix: Stats,
    pub reference: Stats,
    pub live: Stats,
    pub mix_spec: [f32; BANDS],
    pub ref_spec: [f32; BANDS],
    pub ref_label: &'static str,
    pub has_reference: bool,
}

fn read_spec(shared: &Shared, base: usize) -> [f32; BANDS] {
    let mut s = [FLOOR; BANDS];
    for (k, v) in s.iter_mut().enumerate() {
        *v = slot(shared, base + k);
    }
    s
}

fn stats(shared: &Shared, base: usize) -> Stats {
    Stats::read(&shared.scope[base..base + stat::LEN])
}

pub fn sides(shared: &Shared) -> Sides {
    let live = stats(shared, scope::LIVE_STATS);
    let live_spec = read_spec(shared, scope::LIVE_SPEC);
    let want_live = shared.get(COMPARE) as usize == COMPARE_LIVE;
    let use_live = want_live && live_spec.iter().any(|v| *v > FLOOR + 1.0);
    let (reference, ref_spec, ref_label) = if use_live {
        (live, live_spec, "REF PLAYED")
    } else {
        (
            stats(shared, scope::FILE_STATS),
            read_spec(shared, scope::FILE_SPEC),
            "REF FILE",
        )
    };
    Sides {
        mix: stats(shared, scope::MIX_STATS),
        reference,
        live,
        mix_spec: read_spec(shared, scope::MIX_SPEC),
        ref_spec,
        ref_label,
        has_reference: slot(shared, scope::LOADED_SLOT) >= 0.0,
    }
}

/// Changes whenever a display must be drawn again.
pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h = (slot(shared, scope::GEN).to_bits() as u64)
        ^ ((slot(shared, scope::FILE_GEN).to_bits() as u64) << 21)
        ^ ((slot(shared, scope::LOAD_FLAGS) as u64) << 50);
    let params: &[usize] = match id {
        SPECTRUM => &[RESOLUTION, AVERAGE, COMPARE],
        METERS => &[COMPARE, MATCH, TARGET],
        _ => &[COMPARE, GUIDANCE, LISTEN, SLOT, MATCH],
    };
    for (k, p) in params.iter().enumerate() {
        h ^= (shared.get(*p).to_bits() as u64).rotate_left(7 * k as u32 + 3);
    }
    if id == GUIDE {
        h ^= (slot(shared, scope::PLAY_POS).to_bits() as u64).rotate_left(40);
        h ^= (slot(shared, scope::LISTEN_POS).to_bits() as u64).rotate_left(29);
        h ^= shared
            .strings_gen
            .load(std::sync::atomic::Ordering::Relaxed)
            << 9;
    }
    h
}

pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    glass(c, rect, pal);
    if id != SPECTRUM {
        return;
    }
    let (p, d) = plots(rect);
    for db in [12.0f32, 0.0, -12.0, -24.0] {
        let y = dy(&p, db);
        let a = if db == 0.0 { 0.7 } else { 0.35 };
        c.line(p.x, y, p.right(), y, pal.lcd_dim, a, 1.0);
        caption(
            c,
            p.x - 4.0,
            y - 5.0,
            Align::Right,
            pal,
            0.55,
            &format!("{db:+.0}").replace("+0", "0"),
        );
    }
    for (f, label) in [
        (50.0f32, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1K"),
        (2000.0, "2K"),
        (5000.0, "5K"),
        (10000.0, "10K"),
    ] {
        let x = fx(&p, f);
        c.line(x, p.y, x, p.bottom(), pal.lcd_dim, 0.25, 1.0);
        c.line(x, d.y, x, d.bottom(), pal.lcd_dim, 0.2, 1.0);
        caption(c, x, p.bottom() + 2.0, Align::Center, pal, 0.55, label);
    }
    c.line(d.x, d.cy(), d.right(), d.cy(), pal.lcd_dim, 0.7, 1.0);
    for v in [-6.0f32, 6.0] {
        let y = diff_y(&d, v);
        c.line(d.x, y, d.right(), y, pal.lcd_dim, 0.25, 1.0);
        caption(
            c,
            d.x - 4.0,
            y - 5.0,
            Align::Right,
            pal,
            0.55,
            &format!("{v:+.0}"),
        );
    }
    caption(c, d.x + 2.0, d.y - 1.0, Align::Left, pal, 0.55, "MIX - REF");
}

/// Smooth a band spectrum over `half` bands either side (in power).
fn smooth(s: &[f32; BANDS], half: usize) -> [f32; BANDS] {
    if half == 0 {
        return *s;
    }
    let mut out = [FLOOR; BANDS];
    for k in 0..BANDS {
        let (a, b) = (k.saturating_sub(half), (k + half).min(BANDS - 1));
        let mut p = 0.0f64;
        let mut n = 0;
        for &v in &s[a..=b] {
            if v > FLOOR + 1.0 {
                p += 10f64.powf(v as f64 / 10.0);
                n += 1;
            }
        }
        if n > 0 && s[k] > FLOOR + 1.0 {
            out[k] = (10.0 * (p / n as f64).log10()) as f32;
        }
    }
    out
}

fn curve(p: &R, s: &[f32; BANDS]) -> Vec<(f32, f32)> {
    (0..BANDS)
        .filter(|&k| s[k] > FLOOR + 1.0)
        .map(|k| (fx(p, band_hz(k)), dy(p, s[k])))
        .collect()
}

fn draw_spectrum(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sd = sides(shared);
    let (p, d) = plots(rect);
    let half = match shared.get(RESOLUTION) as usize {
        0 => 0,
        1 => 1,
        _ => 3,
    };
    let mix = guide::relative(&smooth(&sd.mix_spec, half));
    let reference = guide::relative(&smooth(&sd.ref_spec, half));
    let tone = pal.lcd_on.mix(Rgb::WHITE, 0.55);
    if let Some(r) = &reference {
        let pts = curve(&p, r);
        if pts.len() > 1 {
            let mut area = Vec::with_capacity(pts.len() + 2);
            area.push((pts[0].0, p.bottom()));
            area.extend_from_slice(&pts);
            area.push((pts[pts.len() - 1].0, p.bottom()));
            c.polygon(&area, tone, 0.14);
            c.polyline(&pts, tone, 0.6, 1.2);
        }
    }
    if let Some(m) = &mix {
        let pts = curve(&p, m);
        if pts.len() > 1 {
            c.polyline(&pts, pal.accent, 1.0, 1.8);
        }
    }
    // The difference, as bars.
    if let (Some(m), Some(r)) = (&mix, &reference) {
        let (t, _) = guide::thresholds(shared.get(GUIDANCE) as usize);
        let bw = (p.w / BANDS as f32 * 0.7).max(1.5);
        for k in 0..BANDS {
            if m[k] <= FLOOR + 1.0 || r[k] <= FLOOR + 1.0 {
                continue;
            }
            let v = m[k] - r[k];
            let x = fx(&d, band_hz(k));
            let (y0, y1) = (d.cy(), diff_y(&d, v));
            let col = if v.abs() >= t { pal.warn } else { pal.lcd_on };
            c.rect(
                R::new(x - bw * 0.5, y0.min(y1), bw, (y1 - y0).abs().max(1.0)),
                col,
                0.8,
            );
        }
    }
    // Header and legend.
    let res = RESOLUTIONS[(shared.get(RESOLUTION) as usize).min(RESOLUTIONS.len() - 1)];
    let avg = AVERAGES[(shared.get(AVERAGE) as usize).min(AVERAGES.len() - 1)];
    caption(
        c,
        rect.x + 8.0,
        rect.y + 5.0,
        Align::Left,
        pal,
        0.85,
        &format!(
            "TONAL BALANCE  {}  {}",
            res.to_uppercase(),
            avg.to_uppercase()
        ),
    );
    let mut lx = rect.right() - 8.0;
    for (name, col) in [(sd.ref_label, tone), ("MIX", pal.accent)] {
        let w = 7.0 * name.len() as f32;
        caption(c, lx, rect.y + 5.0, Align::Right, pal, 0.85, name);
        c.rect(R::new(lx - w - 14.0, rect.y + 8.0, 10.0, 2.5), col, 0.95);
        lx -= w + 26.0;
    }
    if mix.is_none() && reference.is_none() {
        caption(
            c,
            p.cx(),
            p.cy() - 4.0,
            Align::Center,
            pal,
            0.7,
            "NO SPECTRUM YET: PLAY THE MIX",
        );
    }
}

fn lufs(v: f32) -> String {
    if v <= FLOOR + 1.0 {
        "--".into()
    } else {
        format!("{v:.1}")
    }
}

fn db1(v: f32, valid: bool) -> String {
    if valid {
        format!("{v:.1}")
    } else {
        "--".into()
    }
}

fn pct(v: f32, valid: bool) -> String {
    if valid {
        format!("{v:.0}")
    } else {
        "--".into()
    }
}

/// Meter rows: (label, mix text, reference text).
pub fn meter_rows(sd: &Sides) -> Vec<(&'static str, String, String)> {
    let (m, r, live) = (&sd.mix, &sd.reference, &sd.live);
    let has = sd.has_reference;
    let rv = |s: String| if has { s } else { "--".into() };
    let m_ok = m.seconds > 0.0;
    let r_ok = has && r.seconds > 0.0;
    vec![
        (
            "MOMENTARY LUFS",
            lufs(m.momentary),
            rv(lufs(live.momentary)),
        ),
        ("SHORT-TERM LUFS", lufs(m.short), rv(lufs(live.short))),
        (
            "INTEGRATED LUFS",
            lufs(m.integrated),
            rv(lufs(r.integrated)),
        ),
        ("TRUE PEAK DBTP", lufs(m.true_peak), rv(lufs(r.true_peak))),
        (
            "PLR DB",
            db1(m.plr, m.plr > 0.0),
            db1(r.plr, r_ok && r.plr > 0.0),
        ),
        (
            "CREST DB",
            db1(m.crest, m.crest > 0.0),
            db1(r.crest, r_ok && r.crest > 0.0),
        ),
        (
            "CORRELATION",
            if m_ok {
                format!("{:+.2}", m.correlation)
            } else {
                "--".into()
            },
            if r_ok {
                format!("{:+.2}", r.correlation)
            } else {
                "--".into()
            },
        ),
        ("WIDTH %", pct(m.width, m_ok), pct(r.width, r_ok)),
        (
            "LOW WIDTH % <150",
            pct(m.low_width, m_ok),
            pct(r.low_width, r_ok),
        ),
    ]
}

fn draw_meters(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sd = sides(shared);
    let (x0, x1, x2) = (rect.x + 10.0, rect.right() - 92.0, rect.right() - 10.0);
    let tone = pal.lcd_on.mix(Rgb::WHITE, 0.55);
    caption(c, x0, rect.y + 6.0, Align::Left, pal, 0.85, "MEASURED");
    c.text(
        Face::Mono,
        7.5,
        x1,
        rect.y + 6.0,
        Align::Right,
        pal.accent,
        1.0,
        "MIX",
    );
    c.text(
        Face::Mono,
        7.5,
        x2,
        rect.y + 6.0,
        Align::Right,
        tone,
        1.0,
        sd.ref_label,
    );
    let mut y = rect.y + 24.0;
    for (label, a, b) in meter_rows(&sd) {
        caption(c, x0, y, Align::Left, pal, 0.6, label);
        c.text(
            Face::Mono,
            9.0,
            x1,
            y - 1.0,
            Align::Right,
            pal.accent,
            1.0,
            &a,
        );
        c.text(Face::Mono, 9.0, x2, y - 1.0, Align::Right, tone, 0.95, &b);
        y += 16.0;
    }
    // The correlation of the mix as a bar (-1 .. +1).
    let bar = R::new(x0, y + 2.0, rect.w - 20.0, 5.0);
    c.rect(bar, pal.lcd_dim, 0.35);
    c.line(
        bar.cx(),
        bar.y - 2.0,
        bar.cx(),
        bar.bottom() + 2.0,
        pal.lcd_dim,
        0.8,
        1.0,
    );
    if sd.mix.seconds > 0.0 {
        let cx = bar.cx() + bar.w * 0.5 * sd.mix.correlation.clamp(-1.0, 1.0);
        let col = if sd.mix.correlation < 0.0 {
            pal.warn
        } else {
            pal.accent
        };
        c.rect(
            R::new(
                cx.min(bar.cx()),
                bar.y,
                (cx - bar.cx()).abs().max(1.5),
                bar.h,
            ),
            col,
            0.9,
        );
    }
    // Gains from the matching.
    let rg = slot(shared, scope::REF_GAIN);
    let mg = slot(shared, scope::MIX_GAIN);
    let mode = shared.get(MATCH) as usize;
    let text = match mode {
        MATCH_OFF => "MATCH OFF".to_string(),
        MATCH_TARGET => format!("MIX {mg:+.1} DB   REF {rg:+.1} DB"),
        _ => format!("REF GAIN {rg:+.1} DB"),
    };
    caption(c, x0, rect.bottom() - 14.0, Align::Left, pal, 0.85, &text);
    caption(
        c,
        x2,
        rect.bottom() - 14.0,
        Align::Right,
        pal,
        0.45,
        "CLICK: RESET",
    );
}

fn clock(s: f32) -> String {
    let s = s.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The playhead bar of the guide display.
fn bar_rect(rect: R) -> R {
    R::new(rect.x + 8.0, rect.bottom() - 12.0, rect.w - 16.0, 4.0)
}

fn draw_guide(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sd = sides(shared);
    let flags = slot(shared, scope::FLAGS) as u32;
    let lflags = slot(shared, scope::LOAD_FLAGS) as u32;
    let listen = slot(shared, scope::LISTEN_POS);
    let slot_i = (shared.get(SLOT).max(0.0) as usize).min(SLOTS.len() - 1);
    let title = engine::file_title(&shared.string(slot_i));
    // The state line.
    let (state, col) = if flags & engine::FLAG_OFFLINE != 0 {
        ("RENDERING: MIX ONLY".to_string(), pal.lcd_on)
    } else if listen > 0.5 {
        ("LISTENING: REFERENCE".to_string(), pal.warn)
    } else {
        ("LISTENING: MIX".to_string(), pal.accent)
    };
    c.text(
        Face::Mono,
        9.0,
        rect.x + 8.0,
        rect.y + 5.0,
        Align::Left,
        col,
        1.0,
        &state,
    );
    let info = if lflags & engine::FLAG_LOADING != 0 {
        format!("LOADING {}", title.to_uppercase())
    } else if lflags & engine::FLAG_ERROR != 0 {
        format!("REF {}: COULD NOT LOAD", slot_i + 1)
    } else if !sd.has_reference {
        format!("REF {}: EMPTY", slot_i + 1)
    } else {
        let rate = slot(shared, scope::REF_RATE);
        let ch = slot(shared, scope::REF_CHANNELS) as u32;
        format!(
            "REF {}: {}  {:.1} KHZ {}",
            slot_i + 1,
            title.chars().take(30).collect::<String>().to_uppercase(),
            rate / 1000.0,
            if ch == 1 { "MONO" } else { "STEREO" }
        )
    };
    caption(
        c,
        rect.right() - 8.0,
        rect.y + 6.0,
        Align::Right,
        pal,
        0.85,
        &info,
    );
    // The guidance.
    let lines = guide::lines(
        &guide::Input {
            mix: &sd.mix,
            reference: &sd.reference,
            mix_spec: &sd.mix_spec,
            ref_spec: &sd.ref_spec,
            has_reference: sd.has_reference,
            strictness: shared.get(GUIDANCE) as usize,
        },
        4,
    );
    let mut y = rect.y + 22.0;
    for line in &lines {
        c.rect(R::new(rect.x + 10.0, y + 3.0, 3.0, 3.0), pal.lcd_on, 0.8);
        c.text(
            Face::Sans,
            9.0,
            rect.x + 18.0,
            y - 1.0,
            Align::Left,
            pal.lcd_on,
            0.95,
            line,
        );
        y += 15.0;
    }
    // The playhead.
    let b = bar_rect(rect);
    c.rect(b, pal.lcd_dim, 0.35);
    let len = slot(shared, scope::REF_LEN);
    let pos = slot(shared, scope::PLAY_POS);
    if len > 0.0 {
        let off = shared.get(OFFSET) * 0.001;
        let lp = shared.get(LOOP) * 0.001;
        let a = (off / len).clamp(0.0, 1.0);
        let z = if lp > 0.0 {
            ((off + lp) / len).clamp(0.0, 1.0)
        } else {
            1.0
        };
        c.rect(
            R::new(b.x + b.w * a, b.y, b.w * (z - a), b.h),
            pal.lcd_on,
            0.25,
        );
        if pos >= 0.0 {
            let x = b.x + b.w * (pos / len).clamp(0.0, 1.0);
            c.rect(R::new(x - 1.0, b.y - 3.0, 2.0, b.h + 6.0), pal.accent, 1.0);
        }
        caption(
            c,
            b.right(),
            b.y - 12.0,
            Align::Right,
            pal,
            0.6,
            &format!("{} / {}", clock(pos.max(0.0)), clock(len)),
        );
    }
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        SPECTRUM => draw_spectrum(c, rect, shared, pal),
        METERS => draw_meters(c, rect, shared, pal),
        GUIDE => draw_guide(c, rect, shared, pal),
        _ => {}
    }
}

/// A click on the meters resets the measurements; a click on the guidance
/// switches between mix and reference.
pub fn mouse(id: u32, ev: MouseEvent, _x: f32, _y: f32, _rect: R, shared: &Shared) -> bool {
    if !matches!(ev, MouseEvent::Down { button: 1, .. }) {
        return false;
    }
    match id {
        METERS => {
            let a = &shared.scope[scope::RESET];
            a.set((a.get() + 1.0) % 1e6);
            true
        }
        GUIDE => {
            let v = if shared.get(LISTEN) >= 0.5 { 0.0 } else { 1.0 };
            shared.edit(LISTEN, v, Gesture::Single);
            true
        }
        _ => false,
    }
}

pub fn help(id: u32, _x: f32, _y: f32, _rect: R, _shared: &Shared) -> Option<String> {
    Some(
        match id {
            SPECTRUM => "Balance: mix line, reference shaded",
            METERS => "Mix and reference; click to reset",
            GUIDE => "Click to switch mix and reference",
            _ => return None,
        }
        .into(),
    )
}
