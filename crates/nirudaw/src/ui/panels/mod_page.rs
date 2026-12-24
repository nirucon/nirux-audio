//! 1.6.1 mod: the MODULATORS panel (Ctrl+Alt+W, or MODULATE... in a
//! track's menu): every modulator of the project with its settings, a
//! picture of where it goes, its live value and what it moves.
use super::*;
use crate::model::{Project, Target};
use crate::modulate::{self, ModKind, ModTarget, Modulator, Rate, Shape, SHAPES, SYNC_BEATS};
use std::collections::{HashMap, VecDeque};

/// A setting stepped by ‹ › or the wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Rate,
    Phase,
    Secs,
    Attack,
    Release,
    Gain,
    Source,
    Beats,
    Glide,
    Count,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MHit {
    /// ADD LFO, DRIFT, FOLLOWER, STEPS (for the panel's track, if any).
    Add(&'static str),
    On(u32),
    Delete(u32),
    Adj(u32, Knob, i32),
    Shape(u32),
    /// An LFO in Hz or in note lengths.
    Sync(u32),
    Seed(u32),
    Invert(u32),
    /// STEPS: step k gets value v.
    Step(u32, usize, f32),
    /// Target k's depth up or down (5 % a step).
    Depth(u32, usize, i32),
    Unlink(u32, usize),
    Learn(u32),
    /// The target picker for a modulator, its track and what (stepped),
    /// ADD and CANCEL.
    Pick(u32),
    PickTrack(i32),
    PickWhat(i32),
    PickAdd,
    PickCancel,
}

/// The panel's own state.
#[derive(Default)]
pub struct ModUi {
    /// Recent values per modulator (for a follower's picture).
    hist: HashMap<u32, VecDeque<f32>>,
    /// The picker: (modulator, track index, what index).
    pub pick: Option<(u32, usize, usize)>,
    /// How far the list is scrolled (pixels).
    pub scroll: f32,
    last_look: u64,
    last_draw: Option<Instant>,
}

impl ModUi {
    /// Whether the open panel wants a new picture (values moved; at most
    /// about 20 times a second).
    pub fn wants_draw(&mut self, st: &crate::ipc::Status) -> bool {
        let mut h: u64 = 1469598103934665603;
        for (id, v) in &st.mods {
            h = (h ^ (*id as u64) ^ ((v.to_bits() as u64) << 20)).wrapping_mul(1099511628211);
        }
        h ^= st.mod_learn.unwrap_or(0) as u64;
        if h == self.last_look {
            return false;
        }
        if self
            .last_draw
            .is_some_and(|t| t.elapsed() < Duration::from_millis(50))
        {
            return false;
        }
        self.last_look = h;
        true
    }
}

const HZ: [f32; 17] = [
    0.01, 0.02, 0.05, 0.1, 0.2, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 15.0, 20.0,
];
const SECS: [f32; 11] = [
    0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0,
];
const ATTACK: [f32; 9] = [0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0];
const RELEASE: [f32; 9] = [
    20.0, 50.0, 100.0, 200.0, 300.0, 500.0, 1000.0, 2000.0, 4000.0,
];

/// The next value of `list` from `cur` in direction `dir`.
fn step_f(list: &[f32], cur: f32, dir: i32) -> f32 {
    let i = list
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - cur).abs().total_cmp(&(b.1 - cur).abs()))
        .map(|x| x.0)
        .unwrap_or(0) as i32;
    list[(i + dir).clamp(0, list.len() as i32 - 1) as usize]
}

fn step_b(cur: f64, dir: i32) -> f64 {
    let mut l: Vec<f64> = SYNC_BEATS.to_vec();
    l.sort_by(|a, b| a.total_cmp(b));
    let i = l
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - cur).abs().total_cmp(&(b.1 - cur).abs()))
        .map(|x| x.0)
        .unwrap_or(0) as i32;
    l[(i + dir).clamp(0, l.len() as i32 - 1) as usize]
}

/// What a track offers to move: (target, words).
pub fn target_options(p: &Project, track: u32) -> Vec<(Target, String)> {
    let Some(t) = p.track(track) else {
        return Vec::new();
    };
    // 1.6.1: a VCA fader only scales its tracks; modulate those.
    if t.kind == crate::model::TrackKind::Vca {
        return Vec::new();
    }
    let mut v = vec![
        (Target::Volume, "VOLUME".to_string()),
        (Target::Pan, "PAN".to_string()),
    ];
    for (i, s) in t.sends.iter().enumerate() {
        let to = p.track(s.to).map(|b| b.name.clone()).unwrap_or_default();
        v.push((Target::Send(i), format!("SEND TO {}", to.to_uppercase())));
    }
    for s in t.instrument.iter().chain(t.fx.iter()) {
        let Some(e) = crate::plugins::find(&s.plugin) else {
            continue;
        };
        for pi in e.params.iter() {
            if pi.automatable && matches!(pi.kind, niruaudio::param::Kind::Float { .. }) {
                v.push((
                    Target::Param(s.id, pi.key.to_string()),
                    format!("{} {}", e.name, pi.name.to_uppercase()),
                ));
            }
        }
    }
    v
}

/// "SYN: VOLUME", "PAD: NIRUVERB SIZE".
pub fn target_words(p: &Project, t: &ModTarget) -> String {
    let name = p
        .track(t.track)
        .map(|x| x.name.to_uppercase())
        .unwrap_or_else(|| "?".into());
    let what = target_options(p, t.track)
        .into_iter()
        .find(|o| o.0 == t.target)
        .map(|o| o.1)
        .unwrap_or_else(|| "(GONE)".into());
    format!("{name}: {what}")
}

use crate::modulate::default_depth;

/// The depth in words: "+-6.0 dB", "50 %".
fn depth_words(t: &Target, d: f32) -> String {
    match t {
        Target::Volume | Target::Send(_) => {
            format!("{:+.1} dB", d * modulate::DB_RANGE)
        }
        _ => format!("{:+.0} %", d * 100.0),
    }
}

/// The modulator's shape over its picture: (x 0..1, value -1..1) from
/// `beat` (and `secs`) on, and how much time it covers in words.
fn picture(m: &Modulator, beat: f64, secs: f64, bpm: f64) -> Vec<(f32, f32)> {
    let n = 96;
    let bpm = bpm.max(1.0);
    match &m.kind {
        ModKind::Lfo {
            shape,
            rate,
            phase,
            seed,
        } => {
            // Two cycles.
            (0..n)
                .map(|k| {
                    let x = k as f64 / (n - 1) as f64;
                    let cycles = match rate {
                        Rate::Hz(h) => secs * *h as f64 + x * 2.0,
                        Rate::Beats(b) => beat / b.max(1e-6) + x * 2.0,
                    } + *phase as f64;
                    (x as f32, modulate::lfo(*shape, cycles, *seed))
                })
                .collect()
        }
        ModKind::Drift { secs: s, seed } => (0..n)
            .map(|k| {
                let x = k as f64 / (n - 1) as f64;
                (
                    x as f32,
                    modulate::drift(*s, secs + x * *s as f64 * 4.0, *seed),
                )
            })
            .collect(),
        ModKind::Steps {
            steps,
            beats,
            glide,
        } => {
            let len = *beats * steps.len() as f64;
            let from = (beat / len).floor() * len;
            (0..n)
                .map(|k| {
                    let x = k as f64 / (n - 1) as f64;
                    (
                        x as f32,
                        modulate::steps(steps, *beats, *glide, from + x * len * 0.9999),
                    )
                })
                .collect()
        }
        ModKind::Follower { .. } => {
            let _ = bpm;
            Vec::new()
        }
    }
}

impl Panels {
    /// The MODULATORS panel (`track`: opened from that track's menu).
    pub(super) fn draw_mods(
        &mut self,
        c: &mut Canvas,
        b: R,
        track: Option<u32>,
        st: &EngineState,
        ctx: &Ctx,
    ) {
        let pal = ctx.pal;
        let p = ctx.project;
        self.mods_ui.last_draw = Some(Instant::now());
        for (id, v) in &st.status.mods {
            let h = self.mods_ui.hist.entry(*id).or_default();
            h.push_back(*v);
            while h.len() > 120 {
                h.pop_front();
            }
        }
        let mut y = b.y;
        let words = match track.and_then(|t| p.track(t)) {
            Some(t) => format!("Something that moves {} by itself", t.name.to_uppercase()),
            None => "Things that move a sound by themselves".to_string(),
        };
        Self::section(c, b.x, y, pal, &words);
        y += 16.0;
        let bw = ((b.w - 24.0) / 4.0).floor();
        for (k, (word, label)) in [
            ("lfo", "+ LFO"),
            ("drift", "+ DRIFT"),
            ("follower", "+ FOLLOWER"),
            ("steps", "+ STEPS"),
        ]
        .iter()
        .enumerate()
        {
            let r = R::new(b.x + k as f32 * (bw + 8.0), y, bw, 26.0);
            self.btn(c, r, pal, label, false, Hit::Mod(MHit::Add(word)));
        }
        y += 34.0;
        if p.mods.is_empty() {
            for line in [
                "LFO: a wave that repeats, free or in time with the song.",
                "DRIFT: a slow random wander, the same in every render.",
                "FOLLOWER: the level of another track, a pad that ducks under",
                "the kick, a reverb that grows when the vocal stops.",
                "STEPS: up to 16 values in time.",
                "",
                "Add one, then LEARN and touch a fader or a plugin knob.",
            ] {
                c.text(Face::Sans, 10.0, b.x, y, Align::Left, pal.text, 1.0, line);
                y += 15.0;
            }
            return;
        }
        if st.status.mod_learn.is_some() {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 16.0),
                Face::Sans,
                10.5,
                Align::Left,
                pal.accent,
                1.0,
                "LEARN: touch a fader, pan, send or plugin knob (Esc stops)",
            );
            y += 20.0;
        }
        let top = y;
        let mut y = y - self.mods_ui.scroll;
        let now: HashMap<u32, f32> = st.status.mods.iter().copied().collect();
        let beat = st.status.beat;
        let rate = st.status.rate.max(1) as f64;
        let secs = st.status.sample as f64 / rate;
        let bpm = ctx.tm.bpm_at(beat.max(0.0));
        let bar = ctx.tm.bar_len(beat.max(0.0));
        for m in p.mods.iter() {
            let h = self.mod_card_height(m, p);
            if y + h < top {
                y += h + 10.0;
                continue;
            }
            if y > b.bottom() {
                break;
            }
            self.draw_mod_card(
                c,
                R::new(b.x, y, b.w, h),
                m,
                &now,
                (beat, secs, bpm, bar),
                ctx,
            );
            y += h + 10.0;
        }
        let _ = pal;
    }

    fn mod_card_height(&self, m: &Modulator, _p: &Project) -> f32 {
        let mut h = 30.0 + 50.0 + 30.0;
        if matches!(m.kind, ModKind::Steps { .. }) {
            h += 54.0;
        }
        h += 22.0 * m.targets.len() as f32;
        if self.mods_ui.pick.is_some_and(|x| x.0 == m.id) {
            h += 30.0;
        }
        h + 34.0
    }

    #[allow(clippy::too_many_arguments)]
    fn adj(
        &mut self,
        c: &mut Canvas,
        x: f32,
        y: f32,
        wd: f32,
        pal: &Palette,
        label: &str,
        value: &str,
        id: u32,
        k: Knob,
    ) {
        c.text(Face::Sans, 8.0, x, y, Align::Left, pal.label, 1.0, label);
        let r = R::new(x, y + 10.0, wd, 20.0);
        c.rect(r, pal.inset, 1.0);
        let l = R::new(r.x, r.y, 16.0, r.h);
        let rr = R::new(r.right() - 16.0, r.y, 16.0, r.h);
        w::text_in(c, l, Face::Sans, 10.0, Align::Center, pal.label, 1.0, "‹");
        w::text_in(c, rr, Face::Sans, 10.0, Align::Center, pal.label, 1.0, "›");
        w::text_in(
            c,
            R::new(r.x + 16.0, r.y, r.w - 32.0, r.h),
            Face::Sans,
            9.5,
            Align::Center,
            pal.text,
            1.0,
            value,
        );
        // The middle steps up with the wheel (see `mods_wheel`).
        self.hit(
            R::new(r.x + 16.0, r.y, r.w - 32.0, r.h),
            Hit::Mod(MHit::Adj(id, k, 0)),
        );
        self.hit(l, Hit::Mod(MHit::Adj(id, k, -1)));
        self.hit(rr, Hit::Mod(MHit::Adj(id, k, 1)));
    }

    fn draw_mod_card(
        &mut self,
        c: &mut Canvas,
        r: R,
        m: &Modulator,
        now: &HashMap<u32, f32>,
        (beat, secs, bpm, bar): (f64, f64, f64, f64),
        ctx: &Ctx,
    ) {
        let pal = ctx.pal;
        let p = ctx.project;
        c.rect(r, pal.inset, 0.45);
        c.rect(
            R::new(r.x, r.y, 3.0, r.h),
            pal.accent,
            if m.on { 1.0 } else { 0.3 },
        );
        let x = r.x + 10.0;
        let inner = r.w - 20.0;
        let mut y = r.y + 6.0;
        // Name, kind, ON, DELETE.
        c.text(
            Face::Sans,
            12.0,
            x,
            y + 2.0,
            Align::Left,
            pal.text,
            1.0,
            &m.name,
        );
        let on_r = R::new(r.right() - 120.0, y, 46.0, 20.0);
        self.btn(
            c,
            on_r,
            pal,
            if m.on { "ON" } else { "OFF" },
            m.on,
            Hit::Mod(MHit::On(m.id)),
        );
        let del = R::new(r.right() - 68.0, y, 58.0, 20.0);
        self.btn(c, del, pal, "DELETE", false, Hit::Mod(MHit::Delete(m.id)));
        y += 26.0;
        // The picture and the live value.
        let pic = R::new(x, y, inner, 44.0);
        c.rect(pic, pal.lcd_bg, 1.0);
        let mid = pic.cy();
        c.line(pic.x, mid, pic.right(), mid, pal.lcd_dim, 0.6, 1.0);
        let unipolar = m.kind.unipolar();
        let to_y = |v: f32| {
            if unipolar {
                pic.bottom() - 3.0 - v.clamp(0.0, 1.0) * (pic.h - 6.0)
            } else {
                mid - v.clamp(-1.0, 1.0) * (pic.h * 0.5 - 3.0)
            }
        };
        let pts: Vec<(f32, f32)> = match m.kind {
            ModKind::Follower { .. } => {
                let h = self.mods_ui.hist.get(&m.id);
                let n = h.map(|h| h.len()).unwrap_or(0);
                h.map(|h| {
                    h.iter()
                        .enumerate()
                        .map(|(k, v)| {
                            let x = pic.right() - (n - 1 - k) as f32 * (pic.w / 119.0);
                            (x, to_y(*v))
                        })
                        .collect()
                })
                .unwrap_or_default()
            }
            _ => picture(m, beat, secs, bpm)
                .into_iter()
                .map(|(fx, v)| (pic.x + fx * pic.w, to_y(v)))
                .collect(),
        };
        if pts.len() > 1 {
            c.polyline(&pts, pal.lcd_on, 0.9, 1.4);
        }
        if let Some(v) = now.get(&m.id) {
            let dx = if matches!(m.kind, ModKind::Follower { .. }) {
                pic.right() - 3.0
            } else {
                pic.x + 3.0
            };
            c.circle(dx, to_y(*v), 3.0, pal.accent, 1.0);
        }
        y += 50.0;
        // The settings of its kind.
        let cw = ((inner - 24.0) / 4.0).floor();
        let col = |k: usize| x + k as f32 * (cw + 8.0);
        match &m.kind {
            ModKind::Lfo {
                shape, rate, phase, ..
            } => {
                let sr = R::new(col(0), y + 10.0, cw, 20.0);
                c.text(
                    Face::Sans,
                    8.0,
                    col(0),
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    "SHAPE",
                );
                self.btn(c, sr, pal, shape.name(), false, Hit::Mod(MHit::Shape(m.id)));
                let rl = rate.label(bar);
                self.adj(c, col(1), y, cw, pal, "RATE", &rl, m.id, Knob::Rate);
                c.text(
                    Face::Sans,
                    8.0,
                    col(2),
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    "TIME",
                );
                let sync = matches!(rate, Rate::Beats(_));
                self.btn(
                    c,
                    R::new(col(2), y + 10.0, cw, 20.0),
                    pal,
                    if sync { "IN TIME" } else { "FREE (HZ)" },
                    sync,
                    Hit::Mod(MHit::Sync(m.id)),
                );
                let ph = format!("{:.0} °", phase * 360.0);
                self.adj(c, col(3), y, cw, pal, "PHASE", &ph, m.id, Knob::Phase);
                if matches!(shape, Shape::Random | Shape::Smooth) {
                    // (the seed button is in the targets row)
                }
            }
            ModKind::Drift { secs, .. } => {
                let s = if *secs >= 60.0 {
                    format!("{:.0} MIN", secs / 60.0)
                } else {
                    format!("{secs} S")
                };
                self.adj(c, col(0), y, cw, pal, "WANDER", &s, m.id, Knob::Secs);
                c.text(
                    Face::Sans,
                    8.0,
                    col(1),
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    "PATH",
                );
                self.btn(
                    c,
                    R::new(col(1), y + 10.0, cw, 20.0),
                    pal,
                    "ANOTHER",
                    false,
                    Hit::Mod(MHit::Seed(m.id)),
                );
            }
            ModKind::Follower {
                source,
                attack_ms,
                release_ms,
                gain_db,
                invert,
            } => {
                let name = p
                    .track(*source)
                    .map(|t| t.name.to_uppercase())
                    .unwrap_or_else(|| "?".into());
                self.adj(c, col(0), y, cw, pal, "FOLLOWS", &name, m.id, Knob::Source);
                self.adj(
                    c,
                    col(1),
                    y,
                    cw,
                    pal,
                    "ATTACK",
                    &format!("{attack_ms} MS"),
                    m.id,
                    Knob::Attack,
                );
                self.adj(
                    c,
                    col(2),
                    y,
                    cw,
                    pal,
                    "RELEASE",
                    &format!("{release_ms} MS"),
                    m.id,
                    Knob::Release,
                );
                let g = format!("{gain_db:+.0} dB");
                let hw = (cw - 4.0) * 0.5;
                self.adj(c, col(3), y, hw + 14.0, pal, "GAIN", &g, m.id, Knob::Gain);
                c.text(
                    Face::Sans,
                    8.0,
                    col(3) + hw + 20.0,
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    "INV",
                );
                self.btn(
                    c,
                    R::new(col(3) + hw + 20.0, y + 10.0, cw - hw - 20.0, 20.0),
                    pal,
                    if *invert { "ON" } else { "OFF" },
                    *invert,
                    Hit::Mod(MHit::Invert(m.id)),
                );
            }
            ModKind::Steps {
                steps,
                beats,
                glide,
            } => {
                self.adj(
                    c,
                    col(0),
                    y,
                    cw,
                    pal,
                    "STEP",
                    &modulate::beats_label(*beats, bar),
                    m.id,
                    Knob::Beats,
                );
                self.adj(
                    c,
                    col(1),
                    y,
                    cw,
                    pal,
                    "STEPS",
                    &steps.len().to_string(),
                    m.id,
                    Knob::Count,
                );
                self.adj(
                    c,
                    col(2),
                    y,
                    cw,
                    pal,
                    "GLIDE",
                    &format!("{:.0} %", glide * 100.0),
                    m.id,
                    Knob::Glide,
                );
                y += 36.0;
                // The steps: click a column where its value should be.
                let n = steps.len().max(1);
                let sw = inner / n as f32;
                let gh = 48.0;
                for (k, v) in steps.iter().enumerate() {
                    let sx = x + k as f32 * sw;
                    let col_r = R::new(sx + 1.0, y, sw - 2.0, gh);
                    c.rect(col_r, pal.lcd_bg, 1.0);
                    let my = col_r.cy();
                    let vy = my - v * (gh * 0.5 - 2.0);
                    let (a, bb) = if vy < my { (vy, my) } else { (my, vy) };
                    c.rect(
                        R::new(col_r.x + 2.0, a, col_r.w - 4.0, (bb - a).max(1.0)),
                        pal.lcd_on,
                        0.9,
                    );
                    // Nine cells from +1 (top) to -1.
                    for cell in 0..9 {
                        let cv = 1.0 - cell as f32 * 0.25;
                        let cr =
                            R::new(col_r.x, col_r.y + cell as f32 * gh / 9.0, col_r.w, gh / 9.0);
                        self.hit(cr, Hit::Mod(MHit::Step(m.id, k, cv)));
                    }
                }
                y += gh + 6.0 - 36.0;
            }
        }
        y += 36.0;
        // What it moves.
        c.text(Face::Sans, 8.0, x, y, Align::Left, pal.label, 1.0, "MOVES");
        y += 12.0;
        for (k, t) in m.targets.iter().enumerate() {
            let words = target_words(p, t);
            w::text_in(
                c,
                R::new(x, y, inner - 170.0, 18.0),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                &words,
            );
            let dr = R::new(r.right() - 168.0, y, 130.0, 18.0);
            c.rect(dr, pal.inset, 1.0);
            // The depth as a bar from the middle.
            let half = dr.w * 0.5 - 16.0;
            let cx = dr.cx();
            let wv = t.depth.clamp(-1.0, 1.0) * half;
            let (a, ww) = if wv < 0.0 { (cx + wv, -wv) } else { (cx, wv) };
            c.rect(R::new(a, dr.y + 3.0, ww, dr.h - 6.0), pal.accent, 0.35);
            w::text_in(
                c,
                R::new(dr.x + 16.0, dr.y, dr.w - 32.0, dr.h),
                Face::Sans,
                9.0,
                Align::Center,
                pal.text,
                1.0,
                &depth_words(&t.target, t.depth),
            );
            let l = R::new(dr.x, dr.y, 16.0, dr.h);
            let rr = R::new(dr.right() - 16.0, dr.y, 16.0, dr.h);
            w::text_in(c, l, Face::Sans, 10.0, Align::Center, pal.label, 1.0, "‹");
            w::text_in(c, rr, Face::Sans, 10.0, Align::Center, pal.label, 1.0, "›");
            self.hit(
                R::new(dr.x + 16.0, dr.y, dr.w - 32.0, dr.h),
                Hit::Mod(MHit::Depth(m.id, k, 0)),
            );
            self.hit(l, Hit::Mod(MHit::Depth(m.id, k, -1)));
            self.hit(rr, Hit::Mod(MHit::Depth(m.id, k, 1)));
            let xr = R::new(r.right() - 32.0, y, 22.0, 18.0);
            self.btn(c, xr, pal, "×", false, Hit::Mod(MHit::Unlink(m.id, k)));
            y += 22.0;
        }
        if m.targets.is_empty() {
            c.text(
                Face::Sans,
                9.5,
                x,
                y + 2.0,
                Align::Left,
                pal.label,
                1.0,
                "Nothing yet: LEARN or + TARGET",
            );
            y += 22.0;
        }
        // The picker.
        if let Some((pm, ti, wi)) = self.mods_ui.pick {
            if pm == m.id {
                let tracks = &p.tracks;
                let ti = ti.min(tracks.len().saturating_sub(1));
                if let Some(t) = tracks.get(ti) {
                    let opts = target_options(p, t.id);
                    let wi = wi.min(opts.len().saturating_sub(1));
                    let tw = (inner - 140.0) * 0.4;
                    let ww = inner - 140.0 - tw - 8.0;
                    self.pick_cell(c, R::new(x, y, tw, 22.0), pal, &t.name.to_uppercase(), true);
                    self.pick_cell(
                        c,
                        R::new(x + tw + 8.0, y, ww, 22.0),
                        pal,
                        opts.get(wi).map(|o| o.1.as_str()).unwrap_or(""),
                        false,
                    );
                    self.btn(
                        c,
                        R::new(r.right() - 140.0, y, 60.0, 22.0),
                        pal,
                        "ADD",
                        true,
                        Hit::Mod(MHit::PickAdd),
                    );
                    self.btn(
                        c,
                        R::new(r.right() - 74.0, y, 64.0, 22.0),
                        pal,
                        "CANCEL",
                        false,
                        Hit::Mod(MHit::PickCancel),
                    );
                }
                y += 30.0;
            }
        }
        // LEARN, + TARGET, ANOTHER (random shapes).
        y += 4.0;
        let learning = ctx.status.mod_learn == Some(m.id);
        self.btn(
            c,
            R::new(x, y, 90.0, 24.0),
            pal,
            if learning { "TOUCH ONE" } else { "LEARN" },
            learning,
            Hit::Mod(MHit::Learn(m.id)),
        );
        self.btn(
            c,
            R::new(x + 98.0, y, 90.0, 24.0),
            pal,
            "+ TARGET",
            false,
            Hit::Mod(MHit::Pick(m.id)),
        );
        if let ModKind::Lfo {
            shape: Shape::Random | Shape::Smooth,
            ..
        } = m.kind
        {
            self.btn(
                c,
                R::new(x + 196.0, y, 100.0, 24.0),
                pal,
                "OTHER VALUES",
                false,
                Hit::Mod(MHit::Seed(m.id)),
            );
        }
    }

    /// A picker cell: ‹ words › stepped with the wheel too.
    fn pick_cell(&mut self, c: &mut Canvas, r: R, pal: &Palette, words: &str, track: bool) {
        c.rect(r, pal.inset, 1.0);
        let l = R::new(r.x, r.y, 16.0, r.h);
        let rr = R::new(r.right() - 16.0, r.y, 16.0, r.h);
        w::text_in(c, l, Face::Sans, 10.0, Align::Center, pal.label, 1.0, "‹");
        w::text_in(c, rr, Face::Sans, 10.0, Align::Center, pal.label, 1.0, "›");
        w::text_in(
            c,
            R::new(r.x + 16.0, r.y, r.w - 32.0, r.h),
            Face::Sans,
            9.5,
            Align::Center,
            pal.text,
            1.0,
            words,
        );
        let h = |d| {
            if track {
                Hit::Mod(MHit::PickTrack(d))
            } else {
                Hit::Mod(MHit::PickWhat(d))
            }
        };
        self.hit(R::new(r.x + 16.0, r.y, r.w - 32.0, r.h), h(0));
        self.hit(l, h(-1));
        self.hit(rr, h(1));
    }

    /// The wheel over a stepped value: one step; elsewhere the list
    /// scrolls. True when taken.
    pub(super) fn mods_wheel(
        &mut self,
        x: f32,
        y: f32,
        dy: f32,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        let dir = if dy > 0.0 { 1 } else { -1 };
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(hr, _)| hr.contains(x, y))
            .map(|(_, h)| h.clone());
        match hit {
            Some(Hit::Mod(MHit::Adj(id, k, 0))) => self.mods_hit(MHit::Adj(id, k, dir), ctx, out),
            Some(Hit::Mod(MHit::Depth(id, k, 0))) => {
                self.mods_hit(MHit::Depth(id, k, dir), ctx, out)
            }
            Some(Hit::Mod(MHit::PickTrack(0))) => self.mods_hit(MHit::PickTrack(dir), ctx, out),
            Some(Hit::Mod(MHit::PickWhat(0))) => self.mods_hit(MHit::PickWhat(dir), ctx, out),
            _ => {
                self.mods_ui.scroll = (self.mods_ui.scroll - dy * 40.0).max(0.0);
            }
        }
        true
    }

    /// The panel's clicks.
    pub(super) fn mods_hit(&mut self, h: MHit, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let p = ctx.project;
        let track = match &self.open {
            Some(PanelKind::Mods { track }) => *track,
            _ => None,
        };
        let find = |id: u32| p.mods.iter().find(|m| m.id == id).cloned();
        let set = |out: &mut Vec<PanelOut>, m: Modulator| out.push(PanelOut::Op(Op::SetMod { m }));
        match h {
            MHit::Add(word) => {
                // A follower follows the first other track; from a track's
                // menu the new one moves that track (its fader, or a
                // follower's pad).
                let source = p
                    .tracks
                    .iter()
                    .find(|t| Some(t.id) != track && t.kind != crate::model::TrackKind::Vca)
                    .map(|t| t.id)
                    .unwrap_or(0);
                let seed = p.next_id.wrapping_mul(2654435761);
                let Some(kind) = ModKind::new_of(word, source, seed) else {
                    return;
                };
                if word == "follower" && source == 0 {
                    out.push(PanelOut::Say(
                        "A follower needs another track to follow".into(),
                        true,
                    ));
                    return;
                }
                let targets = match track {
                    Some(t) => {
                        let target = if word == "drift" {
                            Target::Pan
                        } else {
                            Target::Volume
                        };
                        let depth = if word == "follower" {
                            -0.5
                        } else {
                            default_depth(&target)
                        };
                        vec![ModTarget {
                            track: t,
                            target,
                            depth,
                        }]
                    }
                    None => Vec::new(),
                };
                out.push(PanelOut::Op(Op::AddMod { kind, targets }));
                self.mods_ui.scroll = 0.0;
            }
            MHit::On(id) => {
                if let Some(mut m) = find(id) {
                    m.on = !m.on;
                    set(out, m);
                }
            }
            MHit::Delete(id) => out.push(PanelOut::Op(Op::RemoveMod { id })),
            MHit::Shape(id) => {
                if let Some(mut m) = find(id) {
                    if let ModKind::Lfo { shape, .. } = &mut m.kind {
                        let i = SHAPES.iter().position(|s| s == shape).unwrap_or(0);
                        *shape = SHAPES[(i + 1) % SHAPES.len()];
                    }
                    set(out, m);
                }
            }
            MHit::Sync(id) => {
                if let Some(mut m) = find(id) {
                    if let ModKind::Lfo { rate, .. } = &mut m.kind {
                        *rate = match rate {
                            Rate::Hz(_) => Rate::Beats(4.0),
                            Rate::Beats(_) => Rate::Hz(0.5),
                        };
                    }
                    set(out, m);
                }
            }
            MHit::Seed(id) => {
                if let Some(mut m) = find(id) {
                    match &mut m.kind {
                        ModKind::Lfo { seed, .. } | ModKind::Drift { seed, .. } => {
                            *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223)
                        }
                        _ => {}
                    }
                    set(out, m);
                }
            }
            MHit::Invert(id) => {
                if let Some(mut m) = find(id) {
                    if let ModKind::Follower { invert, .. } = &mut m.kind {
                        *invert = !*invert;
                    }
                    set(out, m);
                }
            }
            MHit::Step(id, k, v) => {
                if let Some(mut m) = find(id) {
                    if let ModKind::Steps { steps, .. } = &mut m.kind {
                        if let Some(s) = steps.get_mut(k) {
                            *s = v;
                        }
                    }
                    set(out, m);
                }
            }
            MHit::Adj(_, _, 0) | MHit::Depth(_, _, 0) => {}
            MHit::Adj(id, knob, dir) => {
                if let Some(mut m) = find(id) {
                    adjust(&mut m, knob, dir, p);
                    set(out, m);
                }
            }
            MHit::Depth(id, k, dir) => {
                if let Some(mut m) = find(id) {
                    if let Some(t) = m.targets.get_mut(k) {
                        let d = ((t.depth * 20.0).round() + dir as f32) / 20.0;
                        t.depth = d.clamp(-1.0, 1.0);
                    }
                    set(out, m);
                }
            }
            MHit::Unlink(id, k) => {
                if let Some(mut m) = find(id) {
                    if k < m.targets.len() {
                        m.targets.remove(k);
                    }
                    set(out, m);
                }
            }
            MHit::Learn(id) => {
                let on = ctx.status.mod_learn != Some(id);
                out.push(PanelOut::Send(ToEngine::ModLearn {
                    id: on.then_some(id),
                }));
            }
            MHit::Pick(id) => {
                let ti = track.and_then(|t| p.track_index(t)).unwrap_or(0);
                self.mods_ui.pick = Some((id, ti, 0));
            }
            MHit::PickTrack(d) => {
                if let Some((id, ti, _)) = self.mods_ui.pick {
                    let n = p.tracks.len().max(1) as i32;
                    self.mods_ui.pick = Some((id, (ti as i32 + d).rem_euclid(n) as usize, 0));
                }
            }
            MHit::PickWhat(d) => {
                if let Some((id, ti, wi)) = self.mods_ui.pick {
                    let n = p
                        .tracks
                        .get(ti)
                        .map(|t| target_options(p, t.id).len())
                        .unwrap_or(1)
                        .max(1) as i32;
                    self.mods_ui.pick = Some((id, ti, (wi as i32 + d).rem_euclid(n) as usize));
                }
            }
            MHit::PickAdd => {
                if let Some((id, ti, wi)) = self.mods_ui.pick.take() {
                    let (Some(mut m), Some(t)) = (find(id), p.tracks.get(ti)) else {
                        return;
                    };
                    if let Some((target, _)) = target_options(p, t.id).into_iter().nth(wi) {
                        if !m
                            .targets
                            .iter()
                            .any(|x| x.track == t.id && x.target == target)
                        {
                            let depth = default_depth(&target);
                            m.targets.push(ModTarget {
                                track: t.id,
                                target,
                                depth,
                            });
                            set(out, m);
                        }
                    }
                }
            }
            MHit::PickCancel => self.mods_ui.pick = None,
        }
    }
}

/// Step setting `knob` of `m` by `dir`.
fn adjust(m: &mut Modulator, knob: Knob, dir: i32, p: &Project) {
    match (&mut m.kind, knob) {
        (ModKind::Lfo { rate, .. }, Knob::Rate) => {
            *rate = match rate {
                Rate::Hz(h) => Rate::Hz(step_f(&HZ, *h, dir)),
                Rate::Beats(b) => Rate::Beats(step_b(*b, dir)),
            }
        }
        (ModKind::Lfo { phase, .. }, Knob::Phase) => {
            *phase = ((*phase * 8.0).round() + dir as f32).rem_euclid(8.0) / 8.0;
        }
        (ModKind::Drift { secs, .. }, Knob::Secs) => *secs = step_f(&SECS, *secs, dir),
        (ModKind::Follower { attack_ms, .. }, Knob::Attack) => {
            *attack_ms = step_f(&ATTACK, *attack_ms, dir)
        }
        (ModKind::Follower { release_ms, .. }, Knob::Release) => {
            *release_ms = step_f(&RELEASE, *release_ms, dir)
        }
        (ModKind::Follower { gain_db, .. }, Knob::Gain) => {
            *gain_db = (*gain_db + 3.0 * dir as f32).clamp(-24.0, 24.0)
        }
        (ModKind::Follower { source, .. }, Knob::Source) => {
            // The next track that is not one it moves.
            let moved: Vec<u32> = m.targets.iter().map(|t| t.track).collect();
            let ids: Vec<u32> = p
                .tracks
                .iter()
                .filter(|t| t.kind != crate::model::TrackKind::Vca)
                .map(|t| t.id)
                .filter(|id| !moved.contains(id))
                .collect();
            if !ids.is_empty() {
                let i = ids.iter().position(|x| x == source).unwrap_or(0) as i32;
                *source = ids[(i + dir).rem_euclid(ids.len() as i32) as usize];
            }
        }
        (ModKind::Steps { beats, .. }, Knob::Beats) => *beats = step_b(*beats, dir),
        (ModKind::Steps { glide, .. }, Knob::Glide) => {
            *glide = (*glide + 0.25 * dir as f32).clamp(0.0, 1.0)
        }
        (ModKind::Steps { steps, .. }, Knob::Count) => {
            let n = (steps.len() as i32 + dir).clamp(1, modulate::MAX_STEPS as i32) as usize;
            steps.resize(n, 0.0);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1.6.1 int
    #[test]
    fn a_vca_offers_nothing_to_modulate() {
        let mut p = Project::new("v");
        let mut a = crate::model::Track::new(1, "A", crate::model::TrackKind::Audio);
        a.x.vcas.push(2);
        p.tracks.push(std::sync::Arc::new(a));
        p.tracks.push(std::sync::Arc::new(crate::model::Track::new(
            2,
            "V",
            crate::model::TrackKind::Vca,
        )));
        assert!(target_options(&p, 2).is_empty());
        assert!(!target_options(&p, 1).is_empty());
    }

    #[test]
    fn settings_step_through_their_lists() {
        assert_eq!(step_f(&HZ, 1.0, 1), 2.0);
        assert_eq!(step_f(&HZ, 0.01, -1), 0.01);
        assert_eq!(step_b(4.0, 1), 8.0);
        assert_eq!(step_b(1.0, -1), 0.75);
        let mut m = Modulator {
            id: 1,
            name: "LFO 1".into(),
            on: true,
            kind: ModKind::new_of("lfo", 0, 0).unwrap(),
            targets: Vec::new(),
        };
        let p = Project::new("x");
        adjust(&mut m, Knob::Phase, 1, &p);
        if let ModKind::Lfo { phase, .. } = m.kind {
            assert_eq!(phase, 0.125);
        }
        let mut s = Modulator {
            kind: ModKind::new_of("steps", 0, 0).unwrap(),
            ..m.clone()
        };
        adjust(&mut s, Knob::Count, 1, &p);
        if let ModKind::Steps { steps, .. } = &s.kind {
            assert_eq!(steps.len(), 9);
        }
    }

    #[test]
    fn a_track_offers_its_fader_pan_sends_and_plugin_knobs() {
        let mut p = Project::new("x");
        crate::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: crate::model::TrackKind::Instrument,
                name: "SYN".into(),
                plugin: Some("nirusynth".into()),
                index: None,
            },
        )
        .unwrap();
        let id = p.tracks[0].id;
        let o = target_options(&p, id);
        assert_eq!(o[0].0, Target::Volume);
        assert_eq!(o[1].0, Target::Pan);
        assert!(o.iter().any(|x| matches!(x.0, Target::Param(..))));
        let t = ModTarget {
            track: id,
            target: Target::Volume,
            depth: 0.25,
        };
        assert_eq!(target_words(&p, &t), "SYN: VOLUME");
        assert_eq!(depth_words(&t.target, t.depth), "+6.0 dB");
    }
}
