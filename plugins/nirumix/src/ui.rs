//! The editor's displays: the Mix view (Spectrum, Masking, Balance,
//! Advice and an on-screen keyboard for the goal and the track name), the
//! suggestion list, this track's strip and the Unmask meter.
//!
//! The editor callbacks only get `&Shared`, so each instance's editor
//! state lives in a table keyed by the address of its `Shared`. The report
//! is recomputed at most eight times a second, and each display's look is
//! a hash of what it shows, so an idle mix draws nothing.
use crate::ai::{self, Advice, Config};
use crate::analysis::{band_edge, band_freq, BANDS};
use crate::apply::{self, Change};
use crate::mix::{self, fmt_hz, Report, Suggestion};
use crate::params::*;
use crate::registry::{self, TrackView};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MIX: u32 = 0;
pub const LIST: u32 = 1;
pub const TRACK: u32 = 2;
pub const UNMASK_METER: u32 = 3;
const DISPLAYS: usize = 4;

/// Example pictures: show this view regardless of the parameter.
pub static FORCE_VIEW: AtomicU32 = AtomicU32::new(u32::MAX);
/// Example pictures: show the on-screen keyboard with this text.
pub static FORCE_KEYBOARD: Mutex<Option<String>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hot {
    Apply(usize),
    Row(usize),
    Undo,
    AskAi,
    Send,
    Cancel,
    EditGoal,
    EditName,
    Track(usize),
    Key(char),
    Shift,
    Space,
    Back,
    Clear,
    Done,
    KbCancel,
    ClearAi,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KbTarget {
    Goal,
    Name,
}

#[derive(Clone, Debug)]
pub enum AiPhase {
    Idle,
    Setup(String),
    Preview {
        prompt: String,
        line: String,
        cfg: Config,
    },
    Sending(Instant),
    Done(Advice),
    Error(String),
}

pub struct Ui {
    pub report: Report,
    computed: Option<Instant>,
    hashes: [u64; DISPLAYS],
    pub list: Vec<Suggestion>,
    hot: [Vec<(R, Hot)>; DISPLAYS],
    hover: [Option<Hot>; DISPLAYS],
    gens: [u64; DISPLAYS],
    pub undo: Vec<(String, u64, Vec<Change>)>,
    pub applied: Vec<u64>,
    pub ai: Arc<Mutex<AiPhase>>,
    ai_gen: Arc<AtomicU64>,
    ai_seen: u64,
    pub kb: Option<KbTarget>,
    pub kb_text: String,
    shift: bool,
    scroll: usize,
    text_scroll: usize,
    status: Option<String>,
}

impl Default for Ui {
    fn default() -> Self {
        Ui {
            report: Report::default(),
            computed: None,
            hashes: [0; DISPLAYS],
            list: Vec::new(),
            hot: Default::default(),
            hover: [None; DISPLAYS],
            gens: [0; DISPLAYS],
            undo: Vec::new(),
            applied: Vec::new(),
            ai: Arc::new(Mutex::new(AiPhase::Idle)),
            ai_gen: Arc::new(AtomicU64::new(0)),
            ai_seen: 0,
            kb: None,
            kb_text: String::new(),
            shift: true,
            scroll: 0,
            text_scroll: 0,
            status: None,
        }
    }
}

type UiMap = Vec<(usize, Arc<Mutex<Ui>>)>;
static UIS: Mutex<UiMap> = Mutex::new(Vec::new());

/// The editor state of the instance that owns `shared`.
pub fn ui_for(shared: &Shared) -> Arc<Mutex<Ui>> {
    let addr = shared as *const Shared as usize;
    let mut m = UIS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, u)) = m.iter().find(|(a, _)| *a == addr) {
        return u.clone();
    }
    if m.len() > 256 {
        m.remove(0);
    }
    let u = Arc::new(Mutex::new(Ui::default()));
    m.push((addr, u.clone()));
    u
}

fn with<T>(shared: &Shared, f: impl FnOnce(&mut Ui) -> T) -> T {
    let u = ui_for(shared);
    let mut g = u.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

pub fn view_of(shared: &Shared) -> usize {
    let f = FORCE_VIEW.load(Ordering::Relaxed);
    if f != u32::MAX {
        return f as usize;
    }
    shared.get(VIEW).round() as usize
}

struct H(u64);

impl H {
    fn new() -> H {
        H(0xcbf2_9ce4_8422_2325)
    }
    fn u(&mut self, x: u64) {
        self.0 ^= x;
        self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
    }
    fn f(&mut self, x: f32, step: f32) {
        self.u((x / step).round() as i64 as u64);
    }
    fn s(&mut self, s: &str) {
        for b in s.bytes() {
            self.u(b as u64);
        }
        self.u(0xff);
    }
}

impl Ui {
    fn mine(&self) -> Option<&TrackView> {
        self.report.tracks.iter().find(|t| t.mine)
    }

    fn my_name(&self, shared: &Shared) -> String {
        self.mine()
            .map(|t| t.name.clone())
            .unwrap_or_else(|| registry::name_of(shared))
    }

    fn bump(&mut self, id: u32) {
        self.gens[id as usize] = self.gens[id as usize].wrapping_add(1);
    }

    fn bump_all(&mut self) {
        for g in self.gens.iter_mut() {
            *g = g.wrapping_add(1);
        }
    }

    /// Recompute the report when it is due, and the looks.
    fn refresh(&mut self, shared: &Shared) {
        let view = view_of(shared);
        let every = if view == view::SPECTRUM { 125 } else { 250 };
        if let Some(t) = self.computed {
            if t.elapsed() < Duration::from_millis(every) {
                return;
            }
        }
        self.computed = Some(Instant::now());
        let addr = shared as *const Shared as usize;
        let tracks = registry::snapshot(addr, registry::now_ms());
        let genre = shared.get(GENRE).round() as usize;
        self.report = mix::analyse(tracks, genre);
        self.rebuild_list(shared);
        self.hash_all(shared, view);
    }

    fn rebuild_list(&mut self, shared: &Shared) {
        let me = self.my_name(shared);
        let mut list: Vec<Suggestion> = Vec::new();
        if let Ok(p) = self.ai.lock() {
            if let AiPhase::Done(a) = &*p {
                list.extend(a.suggestions.iter().cloned());
            }
        }
        list.extend(self.report.suggestions.iter().cloned());
        // This track's first.
        list.sort_by_key(|s| !s.is_for(&me));
        self.list = list;
        self.scroll = self.scroll.min(self.list.len().saturating_sub(1));
    }

    fn hash_all(&mut self, shared: &Shared, view: usize) {
        let r = &self.report;
        // Mix view.
        let mut h = H::new();
        h.u(view as u64);
        h.u(r.genre as u64);
        for t in &r.tracks {
            h.u(t.slot as u64);
            h.s(&t.name);
            h.u(t.role as u64 | (t.priority as u64) << 8 | (t.mine as u64) << 16);
            h.u(t.running as u64);
            match view {
                view::SPECTRUM => {
                    for v in &t.stats.spec {
                        h.f(v.max(-96.0), 1.0);
                    }
                    h.f(t.stats.lufs_s.max(-99.0), 0.5);
                }
                view::BALANCE => {
                    h.f(t.stats.lufs_long.max(-99.0), 0.1);
                    h.f(t.stats.peak.max(-99.0), 0.5);
                    h.f(t.stats.crest, 0.5);
                    h.f(t.stats.width, 0.02);
                    h.f(t.stats.low_corr, 0.05);
                }
                _ => {}
            }
        }
        if view == view::SPECTRUM || view == view::MASKING {
            for m in r.masking.iter().take(8) {
                h.u((m.masker as u64) << 8 | m.victim as u64);
                h.f(m.severity, 0.05);
                h.f(m.freq.log2(), 0.1);
                if view == view::MASKING {
                    for v in &m.bands {
                        h.f(*v, 0.05);
                    }
                }
            }
        }
        if view == view::BALANCE {
            h.f(r.mix_lufs.max(-99.0), 0.1);
            h.f(r.mix_peak.max(-99.0), 0.5);
        }
        if view == view::ADVICE {
            h.s(&shared.string(crate::STR_GOAL));
            h.u(self.ai_seen);
            h.u(self.text_scroll as u64);
            for s in &self.list {
                if s.ai {
                    h.u(s.key());
                }
            }
            for a in &self.applied {
                h.u(*a);
            }
            h.s(&self.my_name(shared));
        }
        h.u(self.kb.is_some() as u64);
        self.hashes[MIX as usize] = h.0;
        // The list.
        let mut h = H::new();
        h.s(&self.my_name(shared));
        for s in &self.list {
            h.u(s.key());
        }
        for a in &self.applied {
            h.u(*a);
        }
        h.u(self.undo.len() as u64);
        h.u(self.scroll as u64);
        self.hashes[LIST as usize] = h.0;
        // This track.
        let mut h = H::new();
        h.s(&self.my_name(shared));
        h.u(shared.get(ROLE) as u64 | (shared.get(PRIORITY) as u64) << 8);
        if let Some(t) = self.mine() {
            h.u(t.running as u64 | (t.has_data as u64) << 1);
            h.f(t.stats.lufs_s.max(-99.0), 0.5);
            h.f(t.stats.peak.max(-99.0), 0.5);
            h.f(t.stats.crest, 1.0);
            h.f(t.stats.width, 0.05);
        }
        self.hashes[TRACK as usize] = h.0;
        // Unmask.
        let mut h = H::new();
        for p in [UNMASK, UNMASK_FREQ, UNMASK_Q, PRIORITY, FIXES] {
            h.f(shared.get(p), 0.01);
        }
        if let Some(t) = self.mine() {
            h.f(t.duck_db, 0.25);
            h.u(t.duck_key as u64);
        }
        for t in &r.tracks {
            h.u(t.slot as u64);
            h.u(t.priority as u64);
        }
        self.hashes[UNMASK_METER as usize] = h.0;
    }
}

/// `Plugin::display_look`.
pub fn look(id: u32, shared: &Shared) -> u64 {
    let (hash, status) = with(shared, |u| {
        let g = u.ai_gen.load(Ordering::Acquire);
        if g != u.ai_seen {
            u.ai_seen = g;
            u.computed = None;
            u.bump_all();
            if let Ok(p) = u.ai.lock() {
                u.status = Some(match &*p {
                    AiPhase::Done(a) => format!(
                        "AI ADVICE READY: {} SUGGESTION{}",
                        a.suggestions.len(),
                        if a.suggestions.len() == 1 { "" } else { "S" }
                    ),
                    AiPhase::Error(e) => format!("AI: {e}"),
                    _ => String::new(),
                });
            }
        }
        u.refresh(shared);
        let i = (id as usize).min(DISPLAYS - 1);
        let mut h = H::new();
        h.u(u.hashes[i]);
        h.u(u.gens[i]);
        if id == MIX {
            // A running request shows its time.
            if let Ok(p) = u.ai.lock() {
                if let AiPhase::Sending(t) = &*p {
                    h.u(t.elapsed().as_secs());
                }
            }
        }
        (h.0, u.status.take())
    });
    if let Some(s) = status.filter(|s| !s.is_empty()) {
        shared.set_status(&s);
    }
    hash
}

// ------------------------------------------------------------ drawing

fn colors(pal: &Palette) -> [Rgb; 6] {
    let on = pal.lcd_on;
    [
        on,
        pal.accent.mix(Rgb::WHITE, 0.35),
        pal.warn.mix(Rgb::WHITE, 0.25),
        on.mix(pal.warn, 0.5).mix(Rgb::WHITE, 0.2),
        pal.led.mix(Rgb(120, 170, 255), 0.6),
        on.mix(Rgb(170, 120, 255), 0.6),
    ]
}

fn screen(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 5.0, Rgb::BLACK, 0.35);
    c.rrect(rect.shrink(1.0), 4.5, pal.lcd_bg, 1.0);
}

/// `Plugin::draw_display_background`.
pub fn draw_background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    screen(c, rect, pal);
}

fn button(c: &mut Canvas, r: R, label: &str, hover: bool, enabled: bool, pal: &Palette) {
    let ink = pal.lcd_on;
    let a = if !enabled {
        0.25
    } else if hover {
        1.0
    } else {
        0.75
    };
    c.rrect(r, 3.0, ink, if hover && enabled { 0.22 } else { 0.08 });
    c.rrect_stroke(r, 3.0, ink, a * 0.7, 1.0);
    c.text(
        Face::Mono,
        8.5,
        r.cx(),
        r.cy() - 5.5,
        Align::Center,
        ink,
        a,
        label,
    );
}

/// Shorten `text` to fit `w` (with "...").
fn fit(c: &mut Canvas, face: Face, size: f32, text: &str, w: f32) -> String {
    if c.text_width(face, size, text, 0.0) <= w {
        return text.to_string();
    }
    let mut s: Vec<char> = text.chars().collect();
    while !s.is_empty() {
        s.pop();
        let t: String = s.iter().collect::<String>() + "...";
        if c.text_width(face, size, &t, 0.0) <= w {
            return t;
        }
    }
    String::new()
}

/// Break `text` into lines no wider than `w`.
fn wrap(c: &mut Canvas, face: Face, size: f32, text: &str, w: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let cand = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if c.text_width(face, size, &cand, 0.0) > w && !line.is_empty() {
                out.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = cand;
            }
        }
        out.push(line);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

const F_LO: f32 = 20.0;
const F_HI: f32 = 20000.0;

fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * (f.clamp(F_LO, F_HI) / F_LO).ln() / (F_HI / F_LO).ln()
}

fn freq_axis(c: &mut Canvas, p: &R, ink: Rgb, lines: bool) {
    for (f, t) in [
        (50.0, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1K"),
        (2000.0, "2K"),
        (5000.0, "5K"),
        (10000.0, "10K"),
    ] {
        let x = fx(p, f);
        if lines {
            c.line(x, p.y, x, p.bottom(), ink, 0.12, 1.0);
        }
        c.text(
            Face::Mono,
            8.0,
            x,
            p.bottom() + 4.0,
            Align::Center,
            ink,
            0.6,
            t,
        );
    }
}

fn message(c: &mut Canvas, rect: R, pal: &Palette, lines: &[&str]) {
    let y0 = rect.cy() - lines.len() as f32 * 8.0;
    for (i, l) in lines.iter().enumerate() {
        c.text(
            Face::Mono,
            9.0,
            rect.cx(),
            y0 + i as f32 * 16.0,
            Align::Center,
            pal.lcd_on,
            if i == 0 { 0.95 } else { 0.6 },
            l,
        );
    }
}

/// `Plugin::draw_display`.
pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let u = ui_for(shared);
    let mut u = u.lock().unwrap_or_else(|e| e.into_inner());
    u.refresh(shared);
    let i = (id as usize).min(DISPLAYS - 1);
    u.hot[i].clear();
    match id {
        MIX => {
            if let Some(t) = FORCE_KEYBOARD.lock().ok().and_then(|f| f.clone()) {
                u.kb = Some(KbTarget::Goal);
                u.kb_text = t;
            }
            if u.kb.is_some() {
                draw_keyboard(&mut u, c, rect, pal);
            } else {
                match view_of(shared) {
                    view::MASKING => draw_masking(&u, c, rect, pal),
                    view::BALANCE => draw_balance(&u, c, rect, pal),
                    view::ADVICE => draw_advice(&mut u, c, rect, shared, pal),
                    _ => draw_spectrum(&mut u, c, rect, pal),
                }
            }
        }
        LIST => draw_list(&mut u, c, rect, shared, pal),
        TRACK => draw_track(&mut u, c, rect, shared, pal),
        _ => draw_unmask(&u, c, rect, shared, pal),
    }
    // Hot rectangles relative to the display.
    for (r, _) in u.hot[i].iter_mut() {
        r.x -= rect.x;
        r.y -= rect.y;
    }
}

fn draw_spectrum(u: &mut Ui, c: &mut Canvas, rect: R, pal: &Palette) {
    let ink = pal.lcd_on;
    let legend_w = 178.0;
    let p = R::new(
        rect.x + 34.0,
        rect.y + 12.0,
        rect.w - 46.0 - legend_w,
        rect.h - 32.0,
    );
    let (top, bottom) = (-6.0f32, -90.0f32);
    let sy = |db: f32| p.bottom() - p.h * ((db - bottom) / (top - bottom)).clamp(0.0, 1.0);
    freq_axis(c, &p, ink, true);
    for db in [-12.0f32, -24.0, -36.0, -48.0, -60.0, -72.0, -84.0] {
        let y = sy(db);
        c.line(p.x, y, p.right(), y, ink, 0.08, 1.0);
        c.text(
            Face::Mono,
            8.0,
            p.x - 5.0,
            y - 5.0,
            Align::Right,
            ink,
            0.5,
            &format!("{db:.0}"),
        );
    }
    let r = &u.report;
    let with_data: Vec<usize> = (0..r.tracks.len())
        .filter(|&i| r.tracks[i].has_data)
        .collect();
    if r.tracks.is_empty() {
        message(
            c,
            p,
            pal,
            &[
                "NO TRACKS YET",
                "PUT NIRUMIX LAST ON EACH TRACK YOU WANT IN THE PICTURE",
            ],
        );
    } else if with_data.is_empty() {
        message(
            c,
            p,
            pal,
            &[
                "PLAY THE SONG",
                "NIRUMIX LISTENS TO EVERY TRACK THAT HAS IT",
            ],
        );
    }
    // Where tracks collide.
    for (n, m) in r.masking.iter().take(3).enumerate() {
        let (x0, x1) = (fx(&p, m.lo), fx(&p, m.hi));
        c.rect(
            R::new(x0, p.y, (x1 - x0).max(2.0), p.h),
            pal.warn,
            (0.06 + 0.08 * m.severity.min(1.5)).min(0.2),
        );
        let label = format!(
            "{} > {}",
            r.tracks[m.masker].name.to_uppercase(),
            r.tracks[m.victim].name.to_uppercase()
        );
        let label = fit(c, Face::Mono, 7.5, &label, (x1 - x0).max(90.0));
        c.text(
            Face::Mono,
            7.5,
            (x0 + x1) * 0.5,
            p.y + 2.0 + n as f32 * 11.0,
            Align::Center,
            pal.warn.mix(Rgb::WHITE, 0.3),
            0.9,
            &label,
        );
    }
    let hover = match u.hover[MIX as usize] {
        Some(Hot::Track(i)) => Some(i),
        _ => None,
    };
    let cols = colors(pal);
    // Others first, this track on top.
    let mut order = with_data.clone();
    order.sort_by_key(|&i| r.tracks[i].mine || Some(i) == hover);
    for &i in &order {
        let t = &r.tracks[i];
        let col = cols[i % cols.len()];
        let spec = mix::smooth3(&t.stats.spec);
        let pts: Vec<(f32, f32)> = (0..BANDS)
            .map(|k| (fx(&p, band_freq(k)), sy(spec[k])))
            .collect();
        let focus = t.mine || Some(i) == hover;
        let dim = hover.is_some() && !focus;
        if focus {
            let mut fill = Vec::with_capacity(BANDS + 2);
            fill.push((pts[0].0, p.bottom()));
            fill.extend_from_slice(&pts);
            fill.push((pts[BANDS - 1].0, p.bottom()));
            c.polygon(&fill, col, 0.12);
        }
        c.polyline(
            &pts,
            col,
            if dim { 0.3 } else { 0.9 },
            if focus { 2.0 } else { 1.2 },
        );
    }
    // Legend.
    let lx = p.right() + 14.0;
    let lw = rect.right() - 8.0 - lx;
    c.text(
        Face::Mono,
        8.0,
        lx,
        rect.y + 10.0,
        Align::Left,
        ink,
        0.6,
        "TRACK            LUFS-S",
    );
    let rows = (((rect.bottom() - 10.0) - (rect.y + 28.0)) / 19.0).floor() as usize;
    for (i, t) in r.tracks.iter().enumerate().take(rows) {
        let y = rect.y + 28.0 + i as f32 * 19.0;
        let row = R::new(lx - 4.0, y - 2.0, lw + 4.0, 18.0);
        let hl = Some(i) == hover;
        if hl {
            c.rrect(row, 3.0, ink, 0.12);
        }
        let col = cols[i % cols.len()];
        c.rect(
            R::new(lx, y + 5.0, 10.0, 3.0),
            col,
            if t.has_data { 1.0 } else { 0.3 },
        );
        let name = if t.mine {
            format!("{} *", t.name)
        } else {
            t.name.clone()
        };
        let name = fit(c, Face::Sans, 10.0, &name, lw - 62.0);
        c.text(
            Face::Sans,
            10.0,
            lx + 15.0,
            y,
            Align::Left,
            ink,
            if t.running { 0.95 } else { 0.5 },
            &name,
        );
        let lv = if t.has_data && t.stats.lufs_s > -99.0 {
            format!("{:.1}", t.stats.lufs_s)
        } else if t.running {
            "--".into()
        } else {
            "PAUSED".into()
        };
        c.text(
            Face::Mono,
            8.5,
            rect.right() - 10.0,
            y + 1.0,
            Align::Right,
            ink,
            0.8,
            &lv,
        );
        u.hot[MIX as usize].push((row, Hot::Track(i)));
    }
    if r.tracks.len() > rows {
        c.text(
            Face::Mono,
            8.0,
            lx,
            rect.bottom() - 14.0,
            Align::Left,
            ink,
            0.5,
            &format!("+ {} MORE", r.tracks.len() - rows),
        );
    }
}

fn draw_masking(u: &Ui, c: &mut Canvas, rect: R, pal: &Palette) {
    let ink = pal.lcd_on;
    let r = &u.report;
    let label_w = 196.0;
    let p = R::new(
        rect.x + label_w,
        rect.y + 30.0,
        rect.w - label_w - 14.0,
        rect.h - 52.0,
    );
    c.text(
        Face::Mono,
        8.5,
        rect.x + 12.0,
        rect.y + 10.0,
        Align::Left,
        ink,
        0.7,
        "WHO MASKS WHOM, AND WHERE (STRONGER = BRIGHTER)",
    );
    freq_axis(c, &p, ink, true);
    if r.masking.is_empty() {
        let n = r.tracks.iter().filter(|t| t.has_data).count();
        let lines: &[&str] = if n < 2 {
            &[
                "NEEDS TWO TRACKS WITH SOUND",
                "PUT NIRUMIX ON THE OTHER TRACKS TOO",
            ]
        } else {
            &["NO MASKING FOUND", "EVERY TRACK HAS ITS OWN ROOM"]
        };
        message(c, p, pal, lines);
        return;
    }
    let rows = r.masking.len().min(8);
    let rh = (p.h / rows as f32).min(36.0);
    let bw = p.w / BANDS as f32;
    for (n, m) in r.masking.iter().take(rows).enumerate() {
        let y = p.y + n as f32 * rh;
        let peak = m.bands.iter().cloned().fold(0.0f32, f32::max).max(1e-6);
        for k in 0..BANDS {
            let v = m.bands[k] / peak * m.severity.min(1.5) / 1.5;
            if v > 0.02 {
                let x0 = fx(&p, band_edge(k));
                c.rect(
                    R::new(x0, y + 2.0, bw + 0.5, rh - 4.0),
                    pal.warn,
                    (0.1 + 0.85 * v).min(0.95),
                );
            }
        }
        c.line(p.x, y + rh, p.right(), y + rh, ink, 0.08, 1.0);
        let x = fx(&p, m.freq);
        c.line(x, y + 2.0, x, y + rh - 2.0, Rgb::WHITE, 0.6, 1.0);
        let name = format!("{} > {}", r.tracks[m.masker].name, r.tracks[m.victim].name);
        let name = fit(c, Face::Sans, 10.0, &name, label_w - 70.0);
        c.text(
            Face::Sans,
            10.0,
            rect.x + 12.0,
            y + rh * 0.5 - 7.0,
            Align::Left,
            ink,
            0.95,
            &name,
        );
        c.text(
            Face::Mono,
            8.5,
            p.x - 8.0,
            y + rh * 0.5 - 5.5,
            Align::Right,
            ink,
            0.7,
            &fmt_hz(m.freq).to_uppercase(),
        );
    }
}

fn draw_balance(u: &Ui, c: &mut Canvas, rect: R, pal: &Palette) {
    let ink = pal.lcd_on;
    let r = &u.report;
    let head = if r.mix_lufs > -100.0 {
        format!(
            "MIX {:.1} LUFS   PEAK {:.1} DBFS   {} TARGETS{}",
            r.mix_lufs,
            r.mix_peak,
            GENRES[r.genre].to_uppercase(),
            if r.master.is_some() {
                "   (MASTER)"
            } else {
                ""
            }
        )
    } else {
        format!("{} TARGETS", GENRES[r.genre].to_uppercase())
    };
    c.text(
        Face::Mono,
        8.5,
        rect.x + 12.0,
        rect.y + 10.0,
        Align::Left,
        ink,
        0.8,
        &head,
    );
    if r.balance.is_empty() {
        message(
            c,
            rect,
            pal,
            &["NO LEVELS YET", "PLAY THE SONG FOR A FEW SECONDS"],
        );
        return;
    }
    let name_w = 170.0;
    let bar = R::new(rect.x + name_w, rect.y + 44.0, 300.0, rect.h - 56.0);
    let range = 12.0f32;
    let bx = |d: f32| bar.cx() + bar.w * 0.5 * (d / range).clamp(-1.0, 1.0);
    // Scale.
    for d in [-12.0f32, -6.0, 0.0, 6.0, 12.0] {
        let x = bx(d);
        c.line(
            x,
            bar.y - 4.0,
            x,
            bar.bottom(),
            ink,
            if d == 0.0 { 0.35 } else { 0.08 },
            1.0,
        );
        let t = if d == 0.0 {
            "TARGET".to_string()
        } else {
            format!("{d:+.0}")
        };
        c.text(
            Face::Mono,
            7.5,
            x,
            bar.y - 16.0,
            Align::Center,
            ink,
            0.55,
            &t,
        );
    }
    c.rect(
        R::new(bx(-2.0), bar.y - 4.0, bx(2.0) - bx(-2.0), bar.h + 4.0),
        ink,
        0.05,
    );
    let cols_x = bar.right() + 22.0;
    for (k, t) in ["LUFS", "PEAK", "CREST", "WIDTH", "LOW"].iter().enumerate() {
        c.text(
            Face::Mono,
            7.5,
            cols_x + 46.0 * k as f32 + 40.0,
            bar.y - 16.0,
            Align::Right,
            ink,
            0.55,
            t,
        );
    }
    let rows = r.balance.len().min(((bar.h) / 22.0).floor() as usize);
    let rh = (bar.h / rows.max(1) as f32).min(26.0);
    for (n, row) in r.balance.iter().take(rows).enumerate() {
        let t = &r.tracks[row.track];
        let y = bar.y + n as f32 * rh;
        let cy = y + rh * 0.5;
        let name = format!("{}{}", t.name, if t.mine { " *" } else { "" });
        let name = fit(c, Face::Sans, 10.0, &name, name_w - 24.0);
        c.text(
            Face::Sans,
            10.0,
            rect.x + 12.0,
            cy - 7.0,
            Align::Left,
            ink,
            0.95,
            &name,
        );
        let ok = row.dev.abs() <= 2.0;
        let col = if ok {
            ink
        } else {
            pal.warn.mix(Rgb::WHITE, 0.2)
        };
        let (x0, x1) = (bx(0.0), bx(row.dev));
        c.rect(
            R::new(x0.min(x1), cy - 4.0, (x1 - x0).abs().max(2.0), 8.0),
            col,
            0.8,
        );
        c.text(
            Face::Mono,
            8.0,
            if row.dev >= 0.0 { x1 + 5.0 } else { x1 - 5.0 },
            cy - 5.0,
            if row.dev >= 0.0 {
                Align::Left
            } else {
                Align::Right
            },
            col,
            0.9,
            &format!("{:+.1}", row.dev),
        );
        let s = &t.stats;
        let low_ok = s.low_corr >= 0.6 && s.low_side <= -12.0;
        let cells = [
            format!("{:.1}", row.level),
            format!("{:.1}", s.peak.max(-99.0)),
            format!("{:.0}", s.crest),
            format!("{:.0}%", s.width * 100.0),
            if low_ok { "MONO".into() } else { "WIDE".into() },
        ];
        for (k, cell) in cells.iter().enumerate() {
            let warn = (k == 1 && s.peak > -1.0) || (k == 4 && !low_ok);
            c.text(
                Face::Mono,
                8.5,
                cols_x + 46.0 * k as f32 + 40.0,
                cy - 5.5,
                Align::Right,
                if warn {
                    pal.warn.mix(Rgb::WHITE, 0.2)
                } else {
                    ink
                },
                0.85,
                cell,
            );
        }
    }
}

fn goal_line(u: &mut Ui, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette, x1: f32) {
    let ink = pal.lcd_on;
    let goal = shared.string(crate::STR_GOAL);
    let field = R::new(rect.x + 12.0, rect.y + 10.0, x1 - rect.x - 24.0, 22.0);
    let hover = u.hover[MIX as usize] == Some(Hot::EditGoal);
    c.rrect(field, 3.0, ink, if hover { 0.14 } else { 0.06 });
    c.rrect_stroke(field, 3.0, ink, 0.35, 1.0);
    let text = if goal.trim().is_empty() {
        "GOAL (OPTIONAL): CLICK TO TYPE WHAT YOU WANT FROM THE MIX".to_string()
    } else {
        format!("GOAL: {goal}")
    };
    let text = fit(c, Face::Mono, 8.5, &text, field.w - 16.0);
    c.text(
        Face::Mono,
        8.5,
        field.x + 8.0,
        field.y + 5.5,
        Align::Left,
        ink,
        if goal.trim().is_empty() { 0.55 } else { 0.95 },
        &text,
    );
    u.hot[MIX as usize].push((field, Hot::EditGoal));
}

fn suggestion_row(
    u: &mut Ui,
    c: &mut Canvas,
    row: R,
    idx: usize,
    me: &str,
    disp: u32,
    pal: &Palette,
) {
    let ink = pal.lcd_on;
    let Some(s) = u.list.get(idx).cloned() else {
        return;
    };
    let d = disp as usize;
    u.hot[d].push((row, Hot::Row(idx)));
    let hover_row = u.hover[d] == Some(Hot::Row(idx)) || u.hover[d] == Some(Hot::Apply(idx));
    if hover_row {
        c.rrect(row, 3.0, ink, 0.08);
    }
    let mine = s.is_for(me);
    let applied = u.applied.contains(&s.key());
    let bw = 50.0;
    let mut x = row.x + 4.0;
    if s.ai {
        c.rrect(R::new(x, row.cy() - 6.0, 16.0, 12.0), 2.0, ink, 0.18);
        c.text(
            Face::Mono,
            7.0,
            x + 8.0,
            row.cy() - 4.5,
            Align::Center,
            ink,
            0.95,
            "AI",
        );
        x += 20.0;
    }
    let text = fit(
        c,
        Face::Sans,
        9.5,
        &s.summary(),
        row.right() - bw - 10.0 - x,
    );
    c.text(
        Face::Sans,
        9.5,
        x,
        row.cy() - 6.5,
        Align::Left,
        ink,
        if mine { 1.0 } else { 0.55 },
        &text,
    );
    let br = R::new(row.right() - bw - 2.0, row.cy() - 8.0, bw, 16.0);
    if mine && s.actionable() {
        if applied {
            c.text(
                Face::Mono,
                8.0,
                br.cx(),
                br.cy() - 5.0,
                Align::Center,
                ink,
                0.5,
                "DONE",
            );
        } else {
            button(
                c,
                br,
                "APPLY",
                u.hover[d] == Some(Hot::Apply(idx)),
                true,
                pal,
            );
            u.hot[d].push((br, Hot::Apply(idx)));
        }
    }
}

fn draw_advice(u: &mut Ui, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    let bx = rect.right() - 12.0;
    let phase = u.ai.lock().map(|p| p.clone()).unwrap_or(AiPhase::Idle);
    // Buttons at the top right.
    let mut x = bx;
    let mut add = |u: &mut Ui, c: &mut Canvas, label: &str, hot: Hot, w: f32| {
        let r = R::new(x - w, rect.y + 10.0, w, 22.0);
        button(c, r, label, u.hover[MIX as usize] == Some(hot), true, pal);
        u.hot[MIX as usize].push((r, hot));
        x -= w + 8.0;
    };
    match &phase {
        AiPhase::Preview { .. } => {
            add(u, c, "SEND", Hot::Send, 70.0);
            add(u, c, "CANCEL", Hot::Cancel, 70.0);
        }
        AiPhase::Sending(_) => add(u, c, "CANCEL", Hot::Cancel, 70.0),
        AiPhase::Done(_) | AiPhase::Error(_) | AiPhase::Setup(_) => {
            add(u, c, "ASK AI", Hot::AskAi, 76.0);
            add(u, c, "CLEAR", Hot::ClearAi, 60.0);
        }
        AiPhase::Idle => add(u, c, "ASK AI", Hot::AskAi, 76.0),
    }
    goal_line(u, c, rect, shared, pal, x + 8.0);
    let body = R::new(rect.x + 14.0, rect.y + 44.0, rect.w - 28.0, rect.h - 54.0);
    let me = u.my_name(shared);
    let text_lines = |c: &mut Canvas, lines: &[String], y: f32, max: usize, scroll: usize| {
        for (n, l) in lines.iter().skip(scroll).take(max).enumerate() {
            c.text(
                Face::Sans,
                10.5,
                body.x,
                y + n as f32 * 16.0,
                Align::Left,
                ink,
                0.92,
                l,
            );
        }
    };
    match phase {
        AiPhase::Idle => {
            let cfg = ai::load_config();
            let s = match &cfg {
                Ok(c) => format!(
                    "ASK AI sends a short text description of the mix to {} ({}) and asks for advice. \
You see exactly what will be sent before anything leaves this computer. Audio is never sent.\n\n\
The built-in suggestions on the right need no AI. Click APPLY on one that concerns this track and \
NIRUMIX makes the change here; UNDO takes it back.",
                    c.provider.name(),
                    c.model
                ),
                Err(_) => "The built-in suggestions on the right need no AI: click APPLY on one that \
concerns this track and NIRUMIX makes the change here; UNDO takes it back.\n\n\
For optional AI advice (Claude, ChatGPT, DeepSeek or a local server), press ASK AI to see how to set it up."
                    .to_string(),
            };
            let mut lines = wrap(c, Face::Sans, 10.5, &s, body.w);
            let heard: Vec<String> = u
                .report
                .suggestions
                .iter()
                .filter(|s| !s.reason.is_empty())
                .take(6)
                .map(|s| format!("- {}", s.reason))
                .collect();
            if !heard.is_empty() {
                lines.push(String::new());
                lines.push("What NIRUMIX hears now:".into());
                for h in heard {
                    lines.extend(wrap(c, Face::Sans, 10.5, &h, body.w));
                }
            }
            let max = (body.h / 16.0).floor() as usize;
            text_lines(c, &lines, body.y + 6.0, max, 0);
        }
        AiPhase::Setup(why) => {
            let s = format!(
                "AI advice is not set up ({why}).\n\n\
Create {} with:\n   provider = \"anthropic\"   (or \"openai\", \"deepseek\", \"openai-compatible\")\n   \
model = \"claude-sonnet-5-5\"\n   api_key_file = \"~/.config/nirux-audio/anthropic.key\"\n\n\
An example without a key was written to {}. A local server needs base_url instead of a key.",
                ai::config_path().display(),
                ai::example_path().display()
            );
            let lines = wrap(c, Face::Sans, 10.5, &s, body.w);
            text_lines(c, &lines, body.y + 6.0, 15, 0);
        }
        AiPhase::Preview { prompt, line, .. } => {
            let head = wrap(c, Face::Mono, 8.5, &line, body.w);
            for (n, l) in head.iter().enumerate() {
                c.text(
                    Face::Mono,
                    8.5,
                    body.x,
                    body.y + 4.0 + n as f32 * 13.0,
                    Align::Left,
                    pal.warn.mix(Rgb::WHITE, 0.3),
                    0.95,
                    l,
                );
            }
            let top = body.y + 8.0 + head.len() as f32 * 13.0;
            let lines = wrap(c, Face::Mono, 8.0, &prompt, body.w);
            let max = ((body.bottom() - top) / 12.0).floor() as usize;
            u.text_scroll = u.text_scroll.min(lines.len().saturating_sub(max));
            for (n, l) in lines.iter().skip(u.text_scroll).take(max).enumerate() {
                c.text(
                    Face::Mono,
                    8.0,
                    body.x,
                    top + n as f32 * 12.0,
                    Align::Left,
                    ink,
                    0.7,
                    l,
                );
            }
        }
        AiPhase::Sending(t) => {
            message(
                c,
                body,
                pal,
                &[
                    &format!("ASKING THE AI ... {} S", t.elapsed().as_secs()),
                    "THE ADVICE APPEARS HERE AND IN THE LIST",
                ],
            );
        }
        AiPhase::Error(e) => {
            let lines = wrap(
                c,
                Face::Sans,
                10.5,
                &format!("The AI request failed: {e}"),
                body.w,
            );
            text_lines(c, &lines, body.y + 6.0, 10, 0);
        }
        AiPhase::Done(a) => {
            let ai_rows: Vec<usize> = (0..u.list.len()).filter(|&i| u.list[i].ai).collect();
            let rows = ai_rows.len().min(5);
            let list_h = rows as f32 * 22.0 + if rows > 0 { 8.0 } else { 0.0 };
            let lines = wrap(c, Face::Sans, 10.5, &a.text, body.w);
            let max = ((body.h - list_h) / 16.0).floor().max(1.0) as usize;
            u.text_scroll = u.text_scroll.min(lines.len().saturating_sub(max));
            text_lines(c, &lines, body.y + 4.0, max, u.text_scroll);
            if !a.complete && a.suggestions.is_empty() {
                c.text(
                    Face::Mono,
                    8.0,
                    body.right(),
                    body.bottom() - 10.0,
                    Align::Right,
                    ink,
                    0.5,
                    "(NO SUGGESTION LIST IN THE ANSWER)",
                );
            }
            let y0 = body.bottom() - list_h + 8.0;
            for (n, &i) in ai_rows.iter().take(rows).enumerate() {
                let row = R::new(body.x - 4.0, y0 + n as f32 * 22.0, body.w + 8.0, 20.0);
                suggestion_row(u, c, row, i, &me, MIX, pal);
            }
        }
    }
}

const KEYS: [&str; 4] = ["1234567890-", "qwertyuiop'", "asdfghjkl:/", "zxcvbnm,.?!"];

fn draw_keyboard(u: &mut Ui, c: &mut Canvas, rect: R, pal: &Palette) {
    let ink = pal.lcd_on;
    let title = match u.kb {
        Some(KbTarget::Name) => "TRACK NAME (EMPTY: THE HOST'S NAME)",
        _ => "YOUR GOAL FOR THE AI (E.G. HEAVIER BUT CLEARER LOW END)",
    };
    c.text(
        Face::Mono,
        8.5,
        rect.cx(),
        rect.y + 10.0,
        Align::Center,
        ink,
        0.7,
        title,
    );
    let field = R::new(rect.x + 40.0, rect.y + 28.0, rect.w - 80.0, 30.0);
    c.rrect(field, 4.0, ink, 0.08);
    c.rrect_stroke(field, 4.0, ink, 0.5, 1.0);
    let shown = fit(
        c,
        Face::Sans,
        12.0,
        &format!("{}_", u.kb_text),
        field.w - 20.0,
    );
    // Show the end of a long text.
    let shown = if shown.ends_with("...") {
        let chars: Vec<char> = u.kb_text.chars().collect();
        let mut n = chars.len();
        loop {
            let t: String = chars[chars.len() - n..].iter().collect::<String>() + "_";
            if c.text_width(Face::Sans, 12.0, &t, 0.0) <= field.w - 20.0 || n == 0 {
                break t;
            }
            n -= 1;
        }
    } else {
        shown
    };
    c.text(
        Face::Sans,
        12.0,
        field.x + 10.0,
        field.y + 7.0,
        Align::Left,
        ink,
        1.0,
        &shown,
    );
    let (kw, kh, gap) = (52.0f32, 32.0f32, 6.0f32);
    let total = 11.0 * kw + 10.0 * gap;
    let x0 = rect.cx() - total * 0.5;
    let y0 = rect.y + 74.0;
    let hover = u.hover[MIX as usize];
    for (rn, row) in KEYS.iter().enumerate() {
        for (k, ch) in row.chars().enumerate() {
            let ch = if u.shift { ch.to_ascii_uppercase() } else { ch };
            let r = R::new(
                x0 + k as f32 * (kw + gap),
                y0 + rn as f32 * (kh + gap),
                kw,
                kh,
            );
            let h = Hot::Key(ch);
            button(c, r, &ch.to_string(), hover == Some(h), true, pal);
            u.hot[MIX as usize].push((r, h));
        }
    }
    let y = y0 + 4.0 * (kh + gap);
    let mut x = x0;
    for (label, h, w) in [
        ("SHIFT", Hot::Shift, 2.0),
        ("SPACE", Hot::Space, 3.0),
        ("BACK", Hot::Back, 1.5),
        ("CLEAR", Hot::Clear, 1.5),
        ("CANCEL", Hot::KbCancel, 1.5),
        ("DONE", Hot::Done, 1.5),
    ] {
        let wpx = w * kw + (w - 1.0) * gap;
        let r = R::new(x, y, wpx, kh);
        let lit = h == Hot::Shift && u.shift;
        button(c, r, label, hover == Some(h) || lit, true, pal);
        u.hot[MIX as usize].push((r, h));
        x += wpx + gap;
    }
}

fn draw_list(u: &mut Ui, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    let me = u.my_name(shared);
    let mine = u
        .list
        .iter()
        .filter(|s| s.is_for(&me) && s.actionable())
        .count();
    c.text(
        Face::Mono,
        8.5,
        rect.x + 10.0,
        rect.y + 10.0,
        Align::Left,
        ink,
        0.8,
        &if u.list.len() > 5 {
            format!(
                "SUGGESTIONS {}-{} OF {} ({} HERE)",
                u.scroll + 1,
                (u.scroll + 5).min(u.list.len()),
                u.list.len(),
                mine
            )
        } else {
            format!("SUGGESTIONS {} ({} HERE)", u.list.len(), mine)
        },
    );
    let ub = R::new(rect.right() - 62.0, rect.y + 6.0, 52.0, 18.0);
    let can_undo = !u.undo.is_empty();
    button(
        c,
        ub,
        "UNDO",
        u.hover[LIST as usize] == Some(Hot::Undo),
        can_undo,
        pal,
    );
    if can_undo {
        u.hot[LIST as usize].push((ub, Hot::Undo));
    }
    let ab = R::new(ub.x - 66.0, ub.y, 58.0, 18.0);
    button(
        c,
        ab,
        "ASK AI",
        u.hover[LIST as usize] == Some(Hot::AskAi),
        true,
        pal,
    );
    u.hot[LIST as usize].push((ab, Hot::AskAi));
    let detail_h = 40.0;
    let top = rect.y + 30.0;
    let rh = 22.0;
    let rows = ((rect.bottom() - detail_h - top) / rh).floor().max(1.0) as usize;
    if u.list.is_empty() {
        let lines = wrap(
            c,
            Face::Sans,
            10.0,
            if u.report.tracks.iter().any(|t| t.has_data) {
                "Nothing to fix right now. Keep playing: NIRUMIX keeps listening."
            } else {
                "Play the song. NIRUMIX listens to every track that has it and lists what to fix here."
            },
            rect.w - 24.0,
        );
        for (n, l) in lines.iter().enumerate() {
            c.text(
                Face::Sans,
                10.0,
                rect.x + 12.0,
                top + 8.0 + n as f32 * 15.0,
                Align::Left,
                ink,
                0.7,
                l,
            );
        }
    }
    u.scroll = u.scroll.min(u.list.len().saturating_sub(rows));
    for n in 0..rows {
        let idx = u.scroll + n;
        if idx >= u.list.len() {
            break;
        }
        let row = R::new(rect.x + 4.0, top + n as f32 * rh, rect.w - 8.0, rh - 2.0);
        suggestion_row(u, c, row, idx, &me, LIST, pal);
    }
    // The reason of the row under the mouse, else a hint.
    let idx = match u.hover[LIST as usize] {
        Some(Hot::Row(i)) | Some(Hot::Apply(i)) => Some(i),
        _ => None,
    };
    let text = match idx.and_then(|i| u.list.get(i)) {
        Some(s) if !s.reason.is_empty() => s.reason.clone(),
        Some(s) => s.summary(),
        None if !u.list.is_empty() => {
            "Point at a suggestion for the reason. APPLY changes this track's NIRUMIX; UNDO takes it back."
                .into()
        }
        None => String::new(),
    };
    let lines = wrap(c, Face::Sans, 9.0, &text, rect.w - 20.0);
    let dy = rect.bottom() - detail_h + 4.0;
    c.line(
        rect.x + 8.0,
        dy - 3.0,
        rect.right() - 8.0,
        dy - 3.0,
        ink,
        0.15,
        1.0,
    );
    for (n, l) in lines.iter().take(2).enumerate() {
        c.text(
            Face::Sans,
            9.0,
            rect.x + 10.0,
            dy + 2.0 + n as f32 * 13.0,
            Align::Left,
            ink,
            0.75,
            l,
        );
    }
}

fn draw_track(u: &mut Ui, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    let name = u.my_name(shared);
    let role = ROLES[(shared.get(ROLE).round() as usize).min(ROLES.len() - 1)];
    let shown = if name.is_empty() {
        role.to_string()
    } else {
        name.clone()
    };
    let eb = R::new(rect.right() - 48.0, rect.y + 7.0, 40.0, 16.0);
    let shown = fit(c, Face::Sans, 13.0, &shown, eb.x - rect.x - 18.0);
    c.text(
        Face::Sans,
        13.0,
        rect.x + 10.0,
        rect.y + 5.0,
        Align::Left,
        ink,
        1.0,
        &shown,
    );
    button(
        c,
        eb,
        "NAME",
        u.hover[TRACK as usize] == Some(Hot::EditName),
        true,
        pal,
    );
    u.hot[TRACK as usize].push((eb, Hot::EditName));
    let line = match u.mine() {
        Some(t) if t.has_data => format!(
            "LUFS-S {:.1}  PEAK {:.1}  CREST {:.0}  WIDTH {:.0}%{}",
            t.stats.lufs_s.max(-99.0),
            t.stats.peak.max(-99.0),
            t.stats.crest,
            t.stats.width * 100.0,
            if t.running { "" } else { "  PAUSED" }
        ),
        Some(t) if t.running => "LISTENING: NO SOUND YET".into(),
        Some(_) => "PAUSED".into(),
        None => "NOT RUNNING: START PLAYBACK".into(),
    };
    let line = fit(c, Face::Mono, 8.0, &line, rect.w - 20.0);
    c.text(
        Face::Mono,
        8.0,
        rect.x + 10.0,
        rect.bottom() - 18.0,
        Align::Left,
        ink,
        0.8,
        &line,
    );
}

fn draw_unmask(u: &Ui, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    let depth = shared.get(UNMASK);
    if depth < 0.05 || shared.get(FIXES) < 0.5 {
        let lines = wrap(
            c,
            Face::Sans,
            9.0,
            "Unmask dips this track at its frequency only while a track with a higher priority plays there.",
            rect.w - 20.0,
        );
        for (n, l) in lines.iter().take(3).enumerate() {
            c.text(
                Face::Sans,
                9.0,
                rect.x + 10.0,
                rect.y + 7.0 + n as f32 * 13.0,
                Align::Left,
                ink,
                0.6,
                l,
            );
        }
        return;
    }
    let me = u.mine();
    let duck = me.map(|t| t.duck_db).unwrap_or(0.0);
    let key = me
        .and_then(|t| u.report.tracks.iter().find(|k| k.slot as u32 == t.duck_key))
        .map(|k| k.name.clone());
    let prio = shared.get(PRIORITY).round() as u32 + 1;
    let higher: Vec<&str> = u
        .report
        .tracks
        .iter()
        .filter(|t| t.priority > prio && t.role != role::MASTER && !t.mine)
        .map(|t| t.name.as_str())
        .collect();
    let head = format!(
        "DIP {:.1} DB AT {}",
        duck,
        fmt_hz(shared.get(UNMASK_FREQ)).to_uppercase()
    );
    c.text(
        Face::Mono,
        8.5,
        rect.x + 10.0,
        rect.y + 6.0,
        Align::Left,
        ink,
        0.95,
        &head,
    );
    let bar = R::new(rect.x + 10.0, rect.y + 22.0, rect.w - 20.0, 8.0);
    c.rect(bar, ink, 0.1);
    c.rect(
        R::new(
            bar.x,
            bar.y,
            bar.w * (duck / depth.max(0.1)).clamp(0.0, 1.0),
            bar.h,
        ),
        pal.warn.mix(Rgb::WHITE, 0.2),
        0.9,
    );
    let foot = if higher.is_empty() {
        "NO TRACK WITH A HIGHER PRIORITY".to_string()
    } else if let (Some(k), true) = (key, duck > 0.1) {
        format!("FOR {}", k.to_uppercase())
    } else {
        format!("LISTENS TO {}", higher.join(", ").to_uppercase())
    };
    let foot = fit(c, Face::Mono, 8.0, &foot, rect.w - 20.0);
    c.text(
        Face::Mono,
        8.0,
        rect.x + 10.0,
        rect.y + 38.0,
        Align::Left,
        ink,
        0.7,
        &foot,
    );
}

// ------------------------------------------------------------ mouse

fn hit(u: &Ui, id: u32, x: f32, y: f32) -> Option<Hot> {
    let i = (id as usize).min(DISPLAYS - 1);
    // Buttons are pushed after their rows: the last match wins.
    u.hot[i]
        .iter()
        .rev()
        .find(|(r, _)| r.contains(x, y))
        .map(|(_, h)| *h)
}

/// Apply suggestion `idx` of the list to this instance.
pub fn apply_index(u: &mut Ui, shared: &Shared, idx: usize) -> String {
    let Some(s) = u.list.get(idx).cloned() else {
        return String::new();
    };
    let me = u.my_name(shared);
    if !s.is_for(&me) {
        return format!("OPEN NIRUMIX ON {} TO APPLY", s.track.to_uppercase());
    }
    match apply::apply(shared, &s) {
        Ok(ch) => {
            u.undo.push((s.summary(), s.key(), ch));
            if u.undo.len() > 32 {
                u.undo.remove(0);
            }
            u.applied.push(s.key());
            format!("APPLIED: {}", s.summary().to_uppercase())
        }
        Err(e) => e.to_string(),
    }
}

/// Undo the last applied suggestion.
pub fn undo_last(u: &mut Ui, shared: &Shared) -> String {
    match u.undo.pop() {
        Some((what, key, ch)) => {
            apply::undo(shared, &ch);
            u.applied.retain(|k| *k != key);
            format!("UNDONE: {}", what.to_uppercase())
        }
        None => "NOTHING TO UNDO".into(),
    }
}

fn ask_ai(u: &mut Ui, shared: &Shared) -> String {
    shared.edit(VIEW, view::ADVICE as f32, Gesture::Single);
    match ai::load_config() {
        Err(e) => {
            ai::write_example();
            if let Ok(mut p) = u.ai.lock() {
                *p = AiPhase::Setup(e);
            }
            "AI IS NOT SET UP: SEE THE ADVICE VIEW".into()
        }
        Ok(cfg) => {
            u.refresh(shared);
            let prompt = ai::build_prompt(&u.report, &shared.string(crate::STR_GOAL));
            let line = ai::preview_line(&cfg, &prompt, u.report.tracks.len());
            if let Ok(mut p) = u.ai.lock() {
                *p = AiPhase::Preview { prompt, line, cfg };
            }
            u.text_scroll = 0;
            "CHECK WHAT WILL BE SENT, THEN PRESS SEND".into()
        }
    }
}

fn send_ai(u: &mut Ui) -> String {
    let (prompt, cfg) = match u.ai.lock().map(|p| p.clone()) {
        Ok(AiPhase::Preview { prompt, cfg, .. }) => (prompt, cfg),
        _ => return String::new(),
    };
    let phase = u.ai.clone();
    let gen = u.ai_gen.clone();
    let started = Instant::now();
    if let Ok(mut p) = phase.lock() {
        *p = AiPhase::Sending(started);
    }
    let spawned = std::thread::Builder::new()
        .name("nirumix-ai".into())
        .spawn(move || {
            let req = ai::build_request(&cfg, &prompt);
            let result = ai::send(&req)
                .and_then(|(code, body)| ai::extract_text(cfg.provider, code, &body))
                .map(|t| ai::parse_advice(&t));
            if let Ok(mut p) = phase.lock() {
                // Cancelled meanwhile: drop the answer.
                if matches!(&*p, AiPhase::Sending(t) if *t == started) {
                    *p = match result {
                        Ok(a) => AiPhase::Done(a),
                        Err(e) => AiPhase::Error(e),
                    };
                }
            }
            gen.fetch_add(1, Ordering::Release);
        });
    if spawned.is_err() {
        if let Ok(mut p) = u.ai.lock() {
            *p = AiPhase::Error("could not start the request".into());
        }
    }
    "ASKING THE AI".into()
}

fn key(u: &mut Ui, shared: &Shared, h: Hot) -> Option<String> {
    let max = if u.kb == Some(KbTarget::Name) {
        40
    } else {
        200
    };
    match h {
        Hot::Key(ch) => {
            if u.kb_text.chars().count() < max {
                u.kb_text.push(ch);
            }
            if u.shift && ch.is_alphabetic() {
                u.shift = false;
            }
        }
        Hot::Shift => u.shift = !u.shift,
        Hot::Space => {
            if u.kb_text.chars().count() < max {
                u.kb_text.push(' ');
            }
        }
        Hot::Back => {
            u.kb_text.pop();
        }
        Hot::Clear => u.kb_text.clear(),
        Hot::KbCancel => u.kb = None,
        Hot::Done => {
            let slot = if u.kb == Some(KbTarget::Name) {
                crate::STR_NAME
            } else {
                crate::STR_GOAL
            };
            shared.set_string(slot, u.kb_text.trim());
            u.kb = None;
            u.computed = None;
            return Some(if slot == crate::STR_NAME {
                "NAME SET".into()
            } else {
                "GOAL SET".into()
            });
        }
        _ => {}
    }
    None
}

/// `Plugin::display_mouse`.
pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, _rect: R, shared: &Shared) -> bool {
    let u = ui_for(shared);
    let mut u = u.lock().unwrap_or_else(|e| e.into_inner());
    let d = (id as usize).min(DISPLAYS - 1);
    let h = hit(&u, id, x, y);
    let mut status: Option<String> = None;
    let handled = match ev {
        MouseEvent::Move | MouseEvent::Drag => {
            if u.hover[d] != h {
                u.hover[d] = h;
                u.bump(id);
            }
            true
        }
        MouseEvent::Wheel { dy, .. } => {
            let step = if dy > 0.0 { -1i64 } else { 1 };
            if id == LIST {
                u.scroll = (u.scroll as i64 + step).max(0) as usize;
            } else {
                u.text_scroll = (u.text_scroll as i64 + 3 * step).max(0) as usize;
            }
            u.computed = None;
            u.bump(id);
            true
        }
        MouseEvent::Down { button: 1, .. } => {
            let Some(h) = h else {
                return false;
            };
            if u.kb.is_some() && id == MIX {
                status = key(&mut u, shared, h);
            } else {
                status = Some(match h {
                    Hot::Apply(i) => apply_index(&mut u, shared, i),
                    Hot::Undo => undo_last(&mut u, shared),
                    Hot::AskAi => ask_ai(&mut u, shared),
                    Hot::Send => send_ai(&mut u),
                    Hot::Cancel | Hot::ClearAi => {
                        if let Ok(mut p) = u.ai.lock() {
                            *p = AiPhase::Idle;
                        }
                        String::new()
                    }
                    Hot::EditGoal => {
                        u.kb = Some(KbTarget::Goal);
                        u.kb_text = shared.string(crate::STR_GOAL);
                        u.shift = u.kb_text.is_empty();
                        String::new()
                    }
                    Hot::EditName => {
                        u.kb = Some(KbTarget::Name);
                        u.kb_text = shared.string(crate::STR_NAME);
                        u.shift = u.kb_text.is_empty();
                        String::new()
                    }
                    Hot::Row(i) => {
                        let s = u.list.get(i).cloned();
                        s.map(|s| s.summary().to_uppercase()).unwrap_or_default()
                    }
                    _ => String::new(),
                });
            }
            u.computed = None;
            u.bump_all();
            true
        }
        _ => false,
    };
    drop(u);
    if let Some(s) = status.filter(|s| !s.is_empty()) {
        shared.set_status(&s);
    }
    handled
}
