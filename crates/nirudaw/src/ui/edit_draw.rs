//! Drawing the Edit view: the header strips, the ruler, the keyboard, the
//! piano roll with ghosts and notes, the controller lanes and the
//! playhead.
use super::edit::{
    black, grid_name, is_triplet, key_name, lane_name, lane_y, track_color, Drag, EditView, Hw,
    LANE_VEL, ROOTS,
};
use super::view::Ctx;
use crate::model::{clip_end, Clip, ClipData, Note, CC_PITCHBEND};
use crate::scales;
use crate::tempo::TempoMap;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::button;
use niruaudio::gui::theme::{Palette, Rgb};

/// Text that fits `w`: the size shrinks down to `min` before it is cut.
pub(super) fn fit_text(
    c: &mut Canvas,
    face: Face,
    size: f32,
    min: f32,
    w: f32,
    text: &str,
) -> (f32, String) {
    let mut s = size;
    while s > min && c.text_width(face, s, text, 0.0) > w {
        s -= 0.5;
    }
    if c.text_width(face, s, text, 0.0) <= w {
        return (s, text.to_string());
    }
    let mut t: String = text.to_string();
    while !t.is_empty() && c.text_width(face, s, &format!("{t}.."), 0.0) > w {
        t.pop();
    }
    (s, format!("{t}.."))
}

/// A header button with centred text.
pub(super) fn text_button(c: &mut Canvas, r: R, pal: &Palette, text: &str, lit: bool, hover: bool) {
    button(c, r, pal, hover, lit);
    let (s, t) = fit_text(c, Face::Sans, 10.5, 8.0, r.w - 8.0, text);
    let col = if lit { pal.accent } else { pal.text };
    c.text(
        Face::Sans,
        s,
        r.cx(),
        r.cy() - s * 0.62,
        Align::Center,
        col,
        1.0,
        &t,
    );
}

// 1.17 toolbar
/// A header button: a toggle that is on is filled with the accent (its
/// text in a colour that reads on it), not just a shade lighter.
pub(super) fn tool_button(c: &mut Canvas, r: R, pal: &Palette, text: &str, on: bool, hover: bool) {
    if !on {
        return text_button(c, r, pal, text, false, hover);
    }
    c.rrect(
        r.grow(0.5),
        4.0,
        Rgb::BLACK,
        if pal.light { 0.25 } else { 0.55 },
    );
    let fill = if hover {
        pal.accent.mix(Rgb::WHITE, 0.12)
    } else {
        pal.accent
    };
    c.rrect(r, 3.5, fill, 1.0);
    let (s, t) = fit_text(c, Face::Sans, 10.5, 8.0, r.w - 8.0, text);
    c.text(
        Face::Sans,
        s,
        r.cx(),
        r.cy() - s * 0.62,
        Align::Center,
        on_accent(pal),
        1.0,
        &t,
    );
}

/// The text colour on an accent fill: dark on a light accent, light on a
/// dark one (the contrast stays above 4.5:1 in the NIRUX themes).
pub(super) fn on_accent(pal: &Palette) -> Rgb {
    if pal.accent.luma() > 0.45 {
        Rgb(18, 16, 14)
    } else {
        Rgb(250, 248, 244)
    }
}

/// A small engraved caption.
pub(super) fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, text: &str) {
    c.text_spaced(Face::Sans, 9.0, x, y, align, pal.label, 1.0, text, 0.8);
}

/// The lines of the time grid between two beats: (beat, 0 bar / 1 beat
/// / 2 grid). Lines closer than a few pixels are left out.
pub(super) fn grid_lines(tm: &TempoMap, b0: f64, b1: f64, grid: f64, ppb: f32) -> Vec<(f64, u8)> {
    let mut v = Vec::new();
    let px = ppb as f64;
    if tm.free {
        // Seconds; every tenth is strong.
        let step = if px >= 6.0 { 1.0 } else { 10.0 };
        let mut s = (b0.max(0.0) / step).floor() * step;
        while s <= b1 {
            let strong = (s / 10.0).fract().abs() < 1e-9;
            v.push((s, if strong { 0 } else { 1 }));
            s += step;
        }
        return v;
    }
    let mut bar = tm.bar_of(b0.max(0.0)).0;
    let bl0 = tm.bar_len(b0.max(0.0)) * px;
    // Every n-th bar when bars are narrow.
    let every = if bl0 >= 24.0 {
        1
    } else {
        ((24.0 / bl0.max(0.5)).ceil() as u64).next_power_of_two() as i64
    };
    bar -= bar.rem_euclid(every);
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 20000 {
            break;
        }
        let bs = tm.bar_start(bar);
        if bs > b1 {
            break;
        }
        let bl = tm.bar_len(bs);
        if bs >= b0 - bl * every as f64 {
            v.push((bs, 0));
        }
        if every == 1 {
            let count = tm.count_len(bs);
            let (draw_grid, draw_beat) = (grid * px >= 6.0, count * px >= 5.0);
            if draw_grid || draw_beat {
                let step = if draw_grid { grid } else { count };
                let mut k = 1;
                loop {
                    let b = bs + k as f64 * step;
                    if b >= bs + bl - 1e-9 {
                        break;
                    }
                    if b >= b0 && b <= b1 {
                        let on_beat = ((b - bs) / count - ((b - bs) / count).round()).abs() < 1e-6;
                        v.push((b, if on_beat { 1 } else { 2 }));
                    }
                    k += 1;
                    if k > 4096 {
                        break;
                    }
                }
            }
        }
        bar += every;
    }
    v
}

/// A rectangle cut to `area` (nothing when outside).
pub(super) fn cut(r: R, area: R) -> Option<R> {
    let x0 = r.x.max(area.x);
    let y0 = r.y.max(area.y);
    let x1 = r.right().min(area.right());
    let y1 = r.bottom().min(area.bottom());
    (x1 > x0 && y1 > y0).then(|| R::new(x0, y0, x1 - x0, y1 - y0))
}

fn fill(c: &mut Canvas, r: R, area: R, col: Rgb, a: f32) {
    if let Some(r) = cut(r, area) {
        fast_rect(c, r, col, a);
    }
}

/// An axis-aligned rectangle straight into the pixmap, on whole device
/// pixels (at least one): a piano roll draws thousands of them, and a
/// path fill costs ten times more.
pub(super) fn fast_rect(c: &mut Canvas, r: R, col: Rgb, a: f32) {
    let k = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
    if k == 0 || r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let s = c.scale;
    let (ox, oy) = c.origin;
    let dev = |v: f32, o: f32| ((v - o) * s).round();
    let (mut x0, mut x1) = (dev(r.x, ox), dev(r.right(), ox));
    let (mut y0, mut y1) = (dev(r.y, oy), dev(r.bottom(), oy));
    if x1 <= x0 {
        x1 = x0 + 1.0;
    }
    if y1 <= y0 {
        y1 = y0 + 1.0;
    }
    if let Some(cl) = c.clip {
        x0 = x0.max(dev(cl.x, ox));
        y0 = y0.max(dev(cl.y, oy));
        x1 = x1.min(dev(cl.right(), ox));
        y1 = y1.min(dev(cl.bottom(), oy));
    }
    let (pw, ph) = (c.pm.width() as f32, c.pm.height() as f32);
    let (x0, x1) = (x0.max(0.0) as usize, x1.min(pw) as usize);
    let (y0, y1) = (y0.max(0.0) as usize, y1.min(ph) as usize);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let w = c.pm.width() as usize;
    if k == 255 {
        let px =
            tiny_skia::PremultipliedColorU8::from_rgba(col.0, col.1, col.2, 255).expect("opaque");
        let pixels = c.pm.pixels_mut();
        for y in y0..y1 {
            pixels[y * w + x0..y * w + x1].fill(px);
        }
        return;
    }
    let data = c.pm.data_mut();
    let (r8, g8, b8) = (col.0 as u32, col.1 as u32, col.2 as u32);
    let inv = 255 - k;
    for y in y0..y1 {
        let row = &mut data[(y * w + x0) * 4..(y * w + x1) * 4];
        for px in row.chunks_exact_mut(4) {
            px[0] = ((px[0] as u32 * inv + r8 * k) / 255) as u8;
            px[1] = ((px[1] as u32 * inv + g8 * k) / 255) as u8;
            px[2] = ((px[2] as u32 * inv + b8 * k) / 255) as u8;
            px[3] = 255;
        }
    }
}

/// A note's colour from its track colour and velocity.
pub(super) fn note_color(base: Rgb, vel: u8, pal: &Palette) -> Rgb {
    let v = vel as f32 / 127.0;
    let dim = if pal.light { pal.chassis_hi } else { pal.inset };
    base.mix(dim, (1.0 - v) * 0.62)
}

/// The Edit header's second line (1.6.3 edmix): the track's name, unless
/// the clip already has it; then the file the playing take reads (audio),
/// or nothing (MIDI).
pub(super) fn header_sub(clip: &Clip, name: &str, track: &str) -> Option<String> {
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    if !track.trim().is_empty() && !same(name, track) {
        return Some(track.to_uppercase());
    }
    match &clip.data {
        ClipData::Audio { takes, .. } => {
            let t = takes.get(clip.take).or(takes.first())?;
            let file = std::path::Path::new(&t.file)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            (!file.is_empty() && !same(&file, name)).then_some(file)
        }
        ClipData::Midi { .. } => None,
    }
}

impl EditView {
    pub(super) fn draw_all(&mut self, c: &mut Canvas, ctx: &Ctx) {
        let g = self.geo.clone();
        let pal = ctx.pal;
        let Some(clip) = self.clip(ctx).cloned() else {
            fast_rect(c, g.r, pal.panel, 1.0);
            let t = "No clip to edit: select a clip and press Enter, or draw one on an instrument lane in Record";
            c.text(
                Face::Sans,
                14.0,
                g.r.cx(),
                g.r.cy() - 8.0,
                Align::Center,
                pal.label,
                1.0,
                t,
            );
            return;
        };
        self.draw_header(c, ctx, &clip);
        self.draw_ruler(c, ctx, &clip);
        if g.audio {
            self.draw_audio(c, ctx, &clip);
        } else if g.hits {
            self.draw_drum(c, ctx, &clip);
            // 1.6.3 edmix: the velocity lane under the hits.
            self.draw_lanes(c, ctx, &clip);
        } else {
            self.draw_keys(c, ctx);
            self.draw_roll(c, ctx, &clip);
            self.draw_chord_tag(c, ctx);
            self.draw_gen_range(c, ctx, &clip);
            self.draw_lanes(c, ctx, &clip);
        }
        // 1.11.0 tools
        self.draw_zoom_group(c, ctx);
    }

    fn hw_text(&self, hw: Hw, ctx: &Ctx, clip: &Clip) -> (String, bool) {
        let ui = ctx.ui;
        if let Some(t) = self.tools_text(hw, ctx) {
            return t;
        }
        match hw {
            Hw::TakePrev | Hw::TakeNext => (String::new(), false),
            Hw::Root => (
                format!(
                    "KEY {}",
                    ui.scale
                        .as_ref()
                        .map(|s| ROOTS[(s.0 % 12) as usize])
                        .unwrap_or("C")
                ),
                ui.scale.is_some(),
            ),
            Hw::Scale => (
                ui.scale
                    .as_ref()
                    .map(|s| s.1.to_uppercase())
                    .unwrap_or_else(|| "NO SCALE".into()),
                ui.scale.is_some(),
            ),
            Hw::Lock => ("LOCK".into(), ui.scale_lock),
            Hw::Ghosts => ("GHOSTS".into(), ui.ghosts),
            Hw::Grid => (
                grid_name(self.grid(ctx)).trim_end_matches('T').to_string(),
                false,
            ),
            Hw::Triplet => ("TRIPLET".into(), is_triplet(self.grid(ctx))),
            Hw::Snap => ("SNAP".into(), ui.snap),
            Hw::Zero => ("ZERO X".into(), ui.zero),
            Hw::Warp => ("WARP".into(), self.au.warp.on), // 1.10.0 quant
            Hw::Spectrum => ("SPECTRUM".into(), self.au.spectrum), // 1.19 spectrum
            // 1.6.3 edmix: AUTO (the default) is lit like a zoom.
            Hw::VZoom if !self.au.manual => ("WAVE AUTO".into(), true),
            Hw::VZoom => (
                format!("WAVE X{:.0}", self.au.vzoom.clamp(1.0, 8.0)),
                self.au.vzoom > 1.0,
            ),
            Hw::Draw => ("DRAW".into(), self.draw_mode),
            Hw::Hear => ("HEAR".into(), self.hear),
            Hw::Step => ("STEP".into(), self.step.is_some()),
            Hw::Follow => ("FOLLOW".into(), self.follow),
            Hw::QToggle => ("QUANTIZE".into(), self.qstrip),
            Hw::AddLane => ("+ LANE".into(), false),
            Hw::QStrength => (format!("STRENGTH {:.0}%", ui.strength * 100.0), false),
            Hw::QEnds => (
                self.q_mode.name().into(),
                self.q_mode != crate::notetools::QMode::Starts,
            ),
            Hw::QApply => ("APPLY  Q".into(), false),
            Hw::QHuman => (format!("AMOUNT {:.0}%", self.human * 100.0), false),
            Hw::HApply => ("HUMANIZE  H".into(), false),
            Hw::Gain => (
                format!("GAIN {:+.1} dB", audio_gain(clip)),
                audio_gain(clip).abs() > 0.05,
            ),
            Hw::FadeIn => (
                format!("FADE IN {}", self.fade_text(ctx, clip, true)),
                false,
            ),
            Hw::FadeOut => (
                format!("FADE OUT {}", self.fade_text(ctx, clip, false)),
                false,
            ),
            Hw::Hits => ("HITS".into(), self.geo.hits),
            // 1.17: one state button, what shows now.
            Hw::Used => (
                if self.drum_used_rows(ctx) {
                    "ROWS: USED"
                } else {
                    "ROWS: ALL"
                }
                .into(),
                false,
            ),
            Hw::Kit => ("ALL DRUMS".into(), self.kit),
            // 1.16 drummer
            Hw::Drummer => ("DRUMMER  B".into(), self.note_menu.is_some()),
            Hw::HatLane => ("HAT CC4".into(), self.hat_lane_on(ctx)),
            Hw::VelLane => ("VELOCITY".into(), self.drum_vel),
            // 1.17 human velocities: HUMAN (lit) or a fixed velocity.
            Hw::HitVel if self.vel_human => ("VEL HUMAN".into(), true),
            Hw::HitVel => (format!("VEL {}", self.hit_vel), false),
            Hw::Gen => ("GENERATE".into(), self.gstrip),
            Hw::GStyle => (self.gen.style.name().into(), false),
            Hw::GRoot => {
                let s = self.gen_settings(ctx);
                (format!("KEY {}", ROOTS[(s.root % 12) as usize]), false)
            }
            Hw::GScale => {
                let s = self.gen_settings(ctx);
                (crate::generate::scale_name(s.scale).to_uppercase(), false)
            }
            Hw::GDensity => (format!("DENSITY {:.0}%", self.gen.density * 100.0), false),
            Hw::GRegister => (format!("REGISTER {}", self.gen.register), false),
            Hw::GSeed => (format!("SEED {}", self.gen.seed), false),
            Hw::GApply => ("GENERATE  ALT+G".into(), true),
            Hw::GNew => ("NEW SEED  ALT+SHIFT+G".into(), false),
            _ => (String::new(), false),
        }
    }

    fn draw_header(&mut self, c: &mut Canvas, ctx: &Ctx, clip: &Clip) {
        let g = self.geo.clone();
        let pal = ctx.pal;
        let h = g.header;
        c.gradient(h, 0.0, pal.chassis_hi, pal.chassis);
        fast_rect(c, R::new(h.x, h.bottom() - 1.0, h.w, 1.0), pal.edge, 1.0);
        // The clip and its track.
        let track = self.track(ctx);
        let col = track
            .map(|t| track_color(t.color, pal))
            .unwrap_or(pal.accent);
        c.rrect(R::new(h.x + 8.0, h.y + 9.0, 4.0, h.h - 18.0), 1.5, col, 1.0);
        let name = if clip.name.is_empty() {
            if clip.is_midi() {
                "MIDI CLIP"
            } else {
                "AUDIO CLIP"
            }
            .to_string()
        } else {
            clip.name.clone()
        };
        let tn = track
            .map(|t| super::widgets::track_name(t))
            .unwrap_or_default();
        // The title's room: up to the first button.
        let room = g
            .items
            .first()
            .map(|i| i.1.x - h.x - 26.0)
            .unwrap_or(170.0)
            .clamp(60.0, 170.0);
        // 1.6.3 edmix: the second line only when it says something the
        // first does not (a clip named after its track shows its file).
        let sub = header_sub(clip, &name, &tn);
        let (s, t) = fit_text(c, Face::Sans, 13.0, 10.0, room, &name);
        let ty = if sub.is_some() {
            h.y + 4.0
        } else {
            h.y + (h.h - s * 1.3) * 0.5
        };
        c.text(
            Face::Sans,
            s,
            h.x + 18.0,
            ty,
            Align::Left,
            pal.text,
            1.0,
            &t,
        );
        if let Some(sub) = sub {
            let (s2, t2) = fit_text(c, Face::Sans, 9.0, 8.0, room, &sub);
            c.text_spaced(
                Face::Sans,
                s2,
                h.x + 18.0,
                h.y + 18.0,
                Align::Left,
                pal.label,
                1.0,
                &t2,
                0.6,
            );
        }
        for q in [g.qstrip, g.gstrip, g.istrip].into_iter().flatten() {
            fast_rect(c, q, pal.chassis, 1.0);
            fast_rect(c, R::new(q.x, q.bottom() - 1.0, q.w, 1.0), pal.edge, 1.0);
        }
        // 1.17 toolbar: each group on a plate under its small label.
        for &(label, p) in &g.groups {
            c.rrect(p, 4.0, pal.inset, if pal.light { 0.35 } else { 0.45 });
            c.text_spaced(
                Face::Sans,
                7.5,
                p.x + 5.0,
                p.y + 1.5,
                Align::Left,
                pal.label,
                0.9,
                label,
                0.9,
            );
        }
        let hover = self.hover;
        for &(hw, r) in &g.items {
            let hot = hover.is_some_and(|(x, y)| r.contains(x, y));
            match hw {
                Hw::TakePrev | Hw::TakeNext => {
                    button(c, r, pal, hot, false);
                    let (cx, cy) = (r.cx(), r.cy());
                    let d = if hw == Hw::TakePrev { -1.0 } else { 1.0 };
                    c.polygon(
                        &[
                            (cx - 3.0 * d, cy - 5.0),
                            (cx + 4.0 * d, cy),
                            (cx - 3.0 * d, cy + 5.0),
                        ],
                        pal.text,
                        1.0,
                    );
                    if hw == Hw::TakePrev {
                        // Between the arrows, whatever room the header
                        // left them: "TAKE n/m", else just "n/m".
                        let next = g
                            .items
                            .iter()
                            .find(|i| i.0 == Hw::TakeNext)
                            .map(|i| i.1.x)
                            .unwrap_or(r.right() + 56.0);
                        let room = (next - r.right() - 4.0).max(10.0);
                        let long = format!("TAKE {}/{}", clip.take + 1, clip.takes());
                        let short = format!("{}/{}", clip.take + 1, clip.takes());
                        let (s, t) = if c.text_width(Face::Sans, 10.5, &long, 0.0) <= room {
                            (10.5, long)
                        } else {
                            fit_text(c, Face::Sans, 10.5, 8.0, room, &short)
                        };
                        c.text(
                            Face::Sans,
                            s,
                            (r.right() + next) / 2.0,
                            r.cy() - s * 0.62,
                            Align::Center,
                            pal.accent,
                            1.0,
                            &t,
                        );
                    }
                }
                Hw::QStrength | Hw::QHuman | Hw::GDensity => {
                    let v = match hw {
                        Hw::QStrength => ctx.ui.strength,
                        Hw::GDensity => self.gen.density,
                        _ => self.human,
                    };
                    c.rrect(r, 3.0, pal.inset, 1.0);
                    c.rrect(
                        R::new(r.x, r.y, r.w * v.clamp(0.0, 1.0), r.h),
                        3.0,
                        pal.accent,
                        0.35,
                    );
                    c.rrect_stroke(r, 3.0, pal.edge, 1.0, 1.0);
                    let (t, _) = self.hw_text(hw, ctx, clip);
                    c.text(
                        Face::Sans,
                        10.0,
                        r.cx(),
                        r.cy() - 6.2,
                        Align::Center,
                        pal.text,
                        1.0,
                        &t,
                    );
                }
                _ => {
                    let (t, lit) = self.hw_text(hw, ctx, clip);
                    tool_button(c, r, pal, &t, lit, hot);
                }
            }
        }
        if let Some(q) = g.qstrip {
            caption(c, q.x + 18.0, q.y + 9.0, Align::Left, pal, "QUANTIZE");
            let gt = format!("TO {}", grid_name(self.grid(ctx)));
            c.text(
                Face::Sans,
                9.5,
                q.x + 18.0 + 64.0,
                q.y + 8.5,
                Align::Left,
                pal.text,
                1.0,
                &gt,
            );
            if let Some(&(_, r)) = g.items.iter().find(|i| i.0 == Hw::QHuman) {
                caption(c, r.x - 6.0, q.y + 9.0, Align::Right, pal, "HUMANIZE");
            }
        }
        if let Some(q) = g.gstrip {
            caption(c, q.x + 18.0, q.y + 9.0, Align::Left, pal, "NIRUOMEN");
            let (a, b) = self.gen_span(clip);
            let tm = ctx.tm;
            let bar = |x: f64| tm.bar_of(x.max(0.0)).0 + 1;
            let over = match self.gen_range {
                Some((id, _, _)) if id == clip.id => {
                    let (ba, bb) = (bar(a), bar((b - 1e-6).max(a)));
                    if ba == bb {
                        format!("OVER BAR {ba}")
                    } else {
                        format!("OVER BARS {ba}-{bb}")
                    }
                }
                _ => "OVER THE CLIP".to_string(),
            };
            c.text(
                Face::Sans,
                9.5,
                q.x + 18.0 + 64.0,
                q.y + 8.5,
                Align::Left,
                pal.text,
                1.0,
                &over,
            );
        }
        self.draw_inspector(c, ctx);
    }

    /// The range Generate writes over (Shift+drag in the ruler).
    fn draw_gen_range(&self, c: &mut Canvas, ctx: &Ctx, clip: &Clip) {
        let Some((id, _, _)) = self.gen_range else {
            return;
        };
        if id != clip.id {
            return;
        }
        let (a, b) = self.gen_span(clip);
        let g = &self.geo;
        let (x0, x1) = (self.x_of(a).max(g.roll.x), self.x_of(b).min(g.roll.right()));
        if x1 <= x0 {
            return;
        }
        let pal = ctx.pal;
        c.rect(R::new(x0, g.roll.y, x1 - x0, g.roll.h), pal.accent, 0.07);
        c.rect(R::new(x0, g.ruler.y, x1 - x0, g.ruler.h), pal.accent, 0.35);
        for x in [x0, x1 - 1.0] {
            c.rect(R::new(x, g.roll.y, 1.0, g.roll.h), pal.accent, 0.6);
        }
    }

    fn draw_ruler(&mut self, c: &mut Canvas, ctx: &Ctx, clip: &Clip) {
        let g = self.geo.clone();
        let pal = ctx.pal;
        let rr = g.ruler;
        fast_rect(c, rr, pal.chassis_lo, 1.0);
        if g.keys.w > 0.0 {
            fast_rect(c, R::new(g.r.x, rr.y, g.keys.w, rr.h), pal.chassis_lo, 1.0);
            caption(
                c,
                g.r.x + g.keys.w - 6.0,
                rr.y + 6.0,
                Align::Right,
                pal,
                grid_name(self.grid(ctx)).as_str(),
            );
        }
        fast_rect(
            c,
            R::new(g.r.x, rr.bottom() - 1.0, g.r.w, 1.0),
            pal.edge,
            1.0,
        );
        // The clip's span.
        let (s, e) = (clip.start, clip_end(clip, ctx.tm));
        let (xs, xe) = (self.x_of(s), self.x_of(e));
        let col = self
            .track(ctx)
            .map(|t| track_color(t.color, pal))
            .unwrap_or(pal.accent);
        fill(c, R::new(xs, rr.bottom() - 4.0, xe - xs, 3.0), rr, col, 0.9);
        let (b0, b1) = (self.beat_at(rr.x), self.beat_at(rr.right()));
        let mut last_label = f32::MIN;
        for (b, lvl) in grid_lines(ctx.tm, b0, b1, self.snap_grid(ctx), self.ppb) {
            let x = self.x_of(b);
            if x < rr.x || x > rr.right() {
                continue;
            }
            let (h, a) = match lvl {
                0 => (rr.h - 6.0, 0.9),
                1 => (6.0, 0.6),
                _ => (3.0, 0.4),
            };
            fast_rect(
                c,
                R::new(x.round(), rr.bottom() - h - 1.0, 1.0, h),
                pal.label,
                a,
            );
            if lvl == 0 && x - last_label > 26.0 && x + 2.0 < rr.right() - 12.0 {
                let t = if ctx.tm.free {
                    crate::tempo::format_secs(ctx.tm.beat_to_secs(b))
                        .trim_end_matches(".000")
                        .to_string()
                } else {
                    format!("{}", ctx.tm.bar_of(b + 1e-9).0 + 1)
                };
                c.text(
                    Face::Sans,
                    9.5,
                    x + 3.0,
                    rr.y + 2.0,
                    Align::Left,
                    pal.text,
                    0.9,
                    &t,
                );
                last_label = x;
            }
        }
        // The clip end handle (MIDI: drag to change the length).
        if clip.is_midi() && xe >= rr.x && xe <= rr.right() {
            c.polygon(
                &[
                    (xe, rr.bottom() - 1.0),
                    (xe - 7.0, rr.y + 6.0),
                    (xe, rr.y + 6.0),
                ],
                col,
                1.0,
            );
        }
    }

    fn draw_keys(&mut self, c: &mut Canvas, ctx: &Ctx) {
        if !self.rows.is_empty() {
            self.draw_scale_keys(c, ctx);
            return;
        }
        let g = self.geo.clone();
        let pal = ctx.pal;
        let kr = g.keys;
        let names = self.key_names(ctx);
        let scale = self.scale(ctx);
        let pressed = match &self.drag {
            Some(Drag::Piano { key }) => Some(*key),
            _ => None,
        };
        let sel_keys: Vec<u8> = self
            .take(ctx)
            .map(|t| {
                self.sel
                    .iter()
                    .filter_map(|&i| t.notes.get(i).map(|n| n.2))
                    .collect()
            })
            .unwrap_or_default();
        fast_rect(c, kr, pal.chassis_lo, 1.0);
        let piano_w = if names.is_empty() { kr.w } else { 46.0 };
        let px = kr.right() - piano_w;
        let (top, bottom) = (self.key_at(kr.y), self.key_at(kr.bottom() - 0.5));
        let hovered = self
            .hover
            .filter(|&(x, y)| kr.contains(x, y))
            .map(|(_, y)| self.key_at(y));
        let ivory = if pal.light {
            Rgb(250, 248, 242)
        } else {
            Rgb(226, 224, 218)
        };
        let seam = Rgb(150, 147, 140);
        let rh = self.row_h;
        let piano = R::new(px, kr.y, piano_w, kr.h);
        let keep = c.clip.replace(kr);
        // The ivory, a little darker towards the player (left).
        fast_rect(c, piano, ivory, 1.0);
        fast_rect(c, R::new(px, kr.y, 3.0, kr.h), Rgb::BLACK, 0.10);
        fast_rect(c, R::new(px + 3.0, kr.y, 3.0, kr.h), Rgb::BLACK, 0.05);
        // White keys: an octave of twelve rows holds seven, with seams
        // between all of them (C at the bottom: 0, 1.5, 3.5, 5, 6.5, 8.5,
        // 10.5 rows up, like a real keyboard seen from above).
        const WHITE: [(u8, f32, f32); 7] = [
            (0, 0.0, 1.5),
            (2, 1.5, 3.5),
            (4, 3.5, 5.0),
            (5, 5.0, 6.5),
            (7, 6.5, 8.5),
            (9, 8.5, 10.5),
            (11, 10.5, 12.0),
        ];
        let lit_of = |k: u8| {
            if pressed == Some(k) || sel_keys.contains(&k) {
                Some(0.6)
            } else if hovered == Some(k) {
                Some(0.3)
            } else {
                None
            }
        };
        let oct_lo = bottom / 12;
        let oct_hi = top / 12;
        for o in oct_lo..=oct_hi {
            let c_bottom = self.y_of(o.saturating_mul(12)) + rh;
            for &(semi, u0, u1) in &WHITE {
                let k = o as u16 * 12 + semi as u16;
                if k > 127 {
                    continue;
                }
                let (y1, y0) = (c_bottom - u0 * rh, c_bottom - u1 * rh);
                if let Some(a) = lit_of(k as u8) {
                    fast_rect(
                        c,
                        R::new(px + 1.0, y0, piano_w - 1.0, y1 - y0),
                        pal.accent,
                        a,
                    );
                }
                if rh >= 2.5 {
                    fast_rect(c, R::new(px, y1.round() - 1.0, piano_w, 1.0), seam, 0.9);
                }
            }
        }
        // Black keys: rounded at the front, with a soft light on top.
        let ebony = Rgb(22, 22, 24);
        for k in bottom..=top {
            if !black(k) {
                continue;
            }
            let y = self.y_of(k);
            let br = R::new(px - 2.0, y + rh * 0.08, piano_w * 0.62 + 2.0, rh * 0.84);
            if rh >= 5.0 {
                c.rrect(br.grow(0.5), 2.0, Rgb::BLACK, 0.35);
                c.rrect(br, 1.8, ebony, 1.0);
                c.rrect(
                    R::new(br.x + 2.0, br.y + 1.0, br.w - 5.0, (br.h * 0.38).max(1.0)),
                    1.2,
                    Rgb(78, 78, 84),
                    0.55,
                );
            } else {
                fast_rect(c, br, ebony, 1.0);
            }
            if let Some(a) = lit_of(k) {
                c.rrect(br, 1.8, pal.accent, a + 0.2);
            }
        }
        c.clip = keep;
        for k in bottom..=top {
            let y = self.y_of(k);
            if let Some((root, s)) = scale {
                if k % 12 == root {
                    fill(
                        c,
                        R::new(kr.right() - 4.0, y, 4.0, self.row_h),
                        kr,
                        pal.accent,
                        1.0,
                    );
                } else if scales::contains(s, root, k) {
                    fill(
                        c,
                        R::new(kr.right() - 3.0, y + 1.0, 2.0, self.row_h - 2.0),
                        kr,
                        pal.accent,
                        0.45,
                    );
                }
            }
            if k % 12 == 0
                && self.row_h >= 7.0
                && y >= kr.y - 1.0
                && y + self.row_h <= kr.bottom() + 1.0
            {
                let s = (self.row_h * 0.78).clamp(7.5, 10.0);
                c.text(
                    Face::Sans,
                    s,
                    kr.right() - 7.0,
                    y + (self.row_h - s * 1.2) * 0.5 + 0.5,
                    Align::Right,
                    Rgb(70, 66, 60),
                    1.0,
                    &key_name(k),
                );
            }
            if let Some((_, n)) = names.iter().find(|(nk, _)| *nk == k) {
                if self.row_h >= 7.0 && y >= kr.y - 1.0 && y + self.row_h <= kr.bottom() + 1.0 {
                    let s = (self.row_h * 0.8).clamp(7.0, 10.0);
                    let (s, t) =
                        fit_text(c, Face::Sans, s, 7.0, px - kr.x - 8.0, &n.to_uppercase());
                    c.text(
                        Face::Sans,
                        s,
                        kr.x + 6.0,
                        y + (self.row_h - s * 1.2) * 0.5,
                        Align::Left,
                        pal.text,
                        1.0,
                        &t,
                    );
                }
            }
        }
        fast_rect(c, R::new(kr.right() - 1.0, kr.y, 1.0, kr.h), pal.edge, 1.0);
    }

    fn draw_roll(&mut self, c: &mut Canvas, ctx: &Ctx, clip: &Clip) {
        let g = self.geo.clone();
        let pal = ctx.pal;
        let roll = g.roll;
        let scale = self.scale(ctx);
        let white = pal
            .panel
            .mix(pal.inset, if pal.light { 0.15 } else { 0.35 });
        let dark = pal
            .inset
            .mix(Rgb::BLACK, if pal.light { 0.0 } else { 0.08 });
        let (top, bottom) = (self.key_at(roll.y), self.key_at(roll.bottom() - 0.5));
        for k in bottom..=top {
            if !self.has_row(k) {
                continue;
            }
            let y = self.y_of(k);
            let col = match scale {
                Some((root, s)) => {
                    if k % 12 == root {
                        white.mix(pal.accent, 0.10)
                    } else if scales::contains(s, root, k) {
                        white.mix(pal.accent, 0.04)
                    } else {
                        dark
                    }
                }
                None => {
                    if black(k) {
                        dark
                    } else {
                        white
                    }
                }
            };
            // The row and its bottom line, opaque (no blending: this is
            // most of the view's pixels).
            let octave = if self.rows.is_empty() {
                k % 12 == 0
            } else {
                scale.is_some_and(|s| k % 12 == s.0 % 12)
            };
            let line = if octave {
                Some(col.mix(pal.edge, 0.9))
            } else if self.row_h >= 8.0 {
                Some(col.mix(pal.inset, 0.5))
            } else {
                None
            };
            let body = if line.is_some() {
                self.row_h - 1.0
            } else {
                self.row_h
            };
            fill(c, R::new(roll.x, y, roll.w, body), roll, col, 1.0);
            if let Some(lc) = line {
                fill(c, R::new(roll.x, y + body, roll.w, 1.0), roll, lc, 1.0);
            }
        }
        // Time grid.
        let (b0, b1) = (self.beat_at(roll.x), self.beat_at(roll.right()));
        for (b, lvl) in grid_lines(ctx.tm, b0, b1, self.snap_grid(ctx), self.ppb) {
            let x = self.x_of(b).round();
            let a = match lvl {
                0 => 0.95,
                1 => 0.5,
                _ => 0.22,
            };
            let col = if lvl == 0 {
                pal.edge.mix(pal.label, 0.25)
            } else {
                pal.edge
            };
            fill(c, R::new(x, roll.y, 1.0, roll.h), roll, col, a);
        }
        // Outside the clip.
        let (xs, xe) = (self.x_of(clip.start), self.x_of(clip_end(clip, ctx.tm)));
        let shade = if pal.light { 0.10 } else { 0.32 };
        fill(
            c,
            R::new(roll.x, roll.y, xs - roll.x, roll.h),
            roll,
            Rgb::BLACK,
            shade,
        );
        fill(
            c,
            R::new(xe, roll.y, roll.right() - xe, roll.h),
            roll,
            Rgb::BLACK,
            shade,
        );
        fill(
            c,
            R::new(xe - 0.5, roll.y, 1.0, roll.h),
            roll,
            pal.label,
            0.6,
        );
        // Ghosts: the other tracks' MIDI notes under the same time.
        if ctx.ui.ghosts {
            let me = self.track(ctx).map(|t| t.id);
            for t in ctx.project.tracks.iter().filter(|t| Some(t.id) != me) {
                let col = track_color(t.color, pal);
                for gc in t.clips.iter() {
                    let Some(gt) = gc.midi() else {
                        continue;
                    };
                    if gc.start > b1 || clip_end(gc, ctx.tm) < b0 {
                        continue;
                    }
                    for n in &gt.notes {
                        if n.2 < bottom || n.2 > top {
                            continue;
                        }
                        let r = self.note_rect(gc.start, n);
                        if r.right() < roll.x || r.x > roll.right() {
                            continue;
                        }
                        // Dim, with a thin outline: not a row highlight.
                        let g = R::new(r.x, r.y + 1.0, r.w, r.h - 2.0);
                        fill(c, g, roll, col, 0.16);
                        fill(c, R::new(g.x, g.y, g.w, 1.0), roll, col, 0.6);
                        fill(c, R::new(g.x, g.bottom() - 1.0, g.w, 1.0), roll, col, 0.6);
                        fill(c, R::new(g.x, g.y, 1.0, g.h), roll, col, 0.6);
                    }
                }
            }
        }
        // 1.16 feel: where FEEL plays the notes, as shadows (their
        // strength is the velocity) under the notes as written.
        if let Some(g) = super::feelui::ghost(ctx.project, clip.id) {
            let col = pal.text;
            for n in &g.notes {
                if n.2 < bottom || n.2 > top {
                    continue;
                }
                let r = self.note_rect(clip.start, n);
                if r.right() < roll.x || r.x > roll.right() {
                    continue;
                }
                let a = 0.10 + 0.30 * (n.3 as f32 / 127.0);
                let gr = R::new(r.x, r.y + 2.0, r.w, (r.h - 4.0).max(1.0));
                fill(c, gr, roll, col, a);
                fill(c, R::new(gr.x, gr.y, 1.0, gr.h), roll, col, 0.85);
            }
        }
        // Notes.
        let Some(t) = clip.midi() else {
            return;
        };
        let tcol = self
            .track(ctx)
            .map(|t| track_color(t.color, pal))
            .unwrap_or(pal.accent);
        let label = self.row_h >= 10.0;
        let mut sel = vec![false; t.notes.len()];
        for &i in &self.sel {
            if i < sel.len() {
                sel[i] = true;
            }
        }
        let border = if pal.light {
            Rgb(40, 36, 32)
        } else {
            Rgb::BLACK
        };
        // 1.12.0 bass: each note's string and fret as NIRUBASS plays it.
        let bass = self.track(ctx).and_then(|t| crate::bass::track_setup(t));
        let tab = bass
            .filter(|_| label)
            .map(|(cfg, rules)| crate::bass::tab(t, clip.start, ctx.tm, &cfg, &rules));
        for (i, n) in t.notes.iter().enumerate() {
            if n.2 < bottom || n.2 > top {
                continue;
            }
            let r = self.note_rect(clip.start, n);
            if r.right() < roll.x || r.x > roll.right() {
                continue;
            }
            let text = match (&tab, bass) {
                (Some(tab), Some((cfg, rules))) => Some(crate::bass::note_text(
                    n,
                    tab.get(i).copied().flatten(),
                    &cfg,
                    &rules,
                )),
                _ => None,
            };
            self.draw_note(c, r, roll, n, sel[i], tcol, border, pal, label, text);
            // 1.16 feel: a pinned note (FEEL plays it as written).
            if n.pinned() && r.w >= 5.0 && r.h >= 5.0 {
                fill(
                    c,
                    R::new(r.x + 1.0, r.y + 1.0, 3.0, 3.0),
                    roll,
                    pal.warn,
                    1.0,
                );
            }
        }
        if let Some(Drag::Band {
            x0,
            y0,
            x1,
            y1,
            live: true,
            ..
        }) = &self.drag
        {
            let b = R::new(x0.min(*x1), y0.min(*y1), (x1 - x0).abs(), (y1 - y0).abs());
            fill(c, b, roll, pal.accent, 0.12);
            for e in [
                R::new(b.x, b.y, b.w, 1.0),
                R::new(b.x, b.bottom() - 1.0, b.w, 1.0),
                R::new(b.x, b.y, 1.0, b.h),
                R::new(b.right() - 1.0, b.y, 1.0, b.h),
            ] {
                fill(c, e, roll, pal.accent, 0.9);
            }
        }
        // 1.17 loop ghosts: a looped clip's repeats play the source's
        // notes (dimmed, read-only), and the track's other clips beside
        // this one show theirs the same way.
        let mut ghosts: Vec<(f64, Vec<Note>, f32)> = Vec::new();
        if let (Some(src), Some(t)) = (clip.loop_len(), clip.midi()) {
            for p in super::edit::loopghost::passes(clip)
                .iter()
                .filter(|p| p.k > 1)
            {
                let notes = t
                    .notes
                    .iter()
                    .filter(|n| n.0 < src && p.from + n.0 < p.to)
                    .map(|n| Note(n.0, n.1.min(p.to - p.from - n.0), n.2, n.3, n.4))
                    .collect();
                ghosts.push((p.from, notes, 0.34));
            }
        }
        for gc in super::edit::loopghost::neighbours(self, ctx, b0, b1) {
            if let Some(t) = gc.played_midi() {
                ghosts.push((gc.start, t.notes, 0.22));
            }
        }
        for (at, notes, a) in &ghosts {
            for n in notes {
                if n.2 < bottom || n.2 > top {
                    continue;
                }
                let r = self.note_rect(*at, n);
                if r.right() < roll.x || r.x > roll.right() {
                    continue;
                }
                let g = R::new(r.x, r.y + 1.0, r.w.max(2.0), (r.h - 2.0).max(1.0));
                fill(c, g, roll, tcol, *a);
                fill(
                    c,
                    R::new(g.x, g.y, 1.0, g.h),
                    roll,
                    tcol,
                    (*a * 2.2).min(0.9),
                );
            }
        }
        self.draw_loop_labels(c, ctx, clip);
        // The step input cursor.
        if let Some(st) = &self.step {
            let x = self.x_of(clip.start + st.cursor).floor();
            if x >= roll.x && x <= roll.right() {
                fill(
                    c,
                    R::new(x - 1.0, roll.y, 3.0, roll.h),
                    roll,
                    pal.warn,
                    0.85,
                );
                let w = 34.0;
                c.rrect(R::new(x + 3.0, roll.y + 3.0, w, 14.0), 3.0, pal.warn, 0.9);
                c.text(
                    Face::Sans,
                    8.5,
                    x + 3.0 + w / 2.0,
                    roll.y + 4.5,
                    Align::Center,
                    Rgb::BLACK,
                    1.0,
                    "STEP",
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_note(
        &self,
        c: &mut Canvas,
        r: R,
        roll: R,
        n: &Note,
        selected: bool,
        tcol: Rgb,
        border: Rgb,
        pal: &Palette,
        label: bool,
        // 1.12.0 bass: (the main label, the tab beside it, a warning).
        text: Option<(String, String, bool)>,
    ) {
        let mut col = if self.vel_colors {
            super::edit::tools::vel_color(n.3)
        } else {
            note_color(tcol, n.3, pal)
        };
        if selected {
            col = col.mix(Rgb::WHITE, 0.35);
        }
        let edge = if selected { pal.text } else { border };
        let inner = R::new(
            r.x + 1.0,
            r.y + 1.0,
            (r.w - 2.0).max(1.0),
            (r.h - 2.0).max(1.0),
        );
        if n.muted() {
            // A muted note: its outline and a faint body, no name.
            let e = if selected { pal.text } else { col };
            fill(c, inner, roll, col, 0.18);
            fill(c, R::new(r.x, r.y, r.w, 1.0), roll, e, 0.9);
            fill(c, R::new(r.x, r.bottom() - 1.0, r.w, 1.0), roll, e, 0.9);
            fill(c, R::new(r.x, r.y, 1.0, r.h), roll, e, 0.9);
            fill(c, R::new(r.right() - 1.0, r.y, 1.0, r.h), roll, e, 0.9);
            return;
        }
        fill(c, r, roll, edge, if selected { 1.0 } else { 0.7 });
        fill(c, inner, roll, col, 1.0);
        if r.h >= 7.0 {
            fill(
                c,
                R::new(inner.x, inner.y, inner.w, 1.0),
                roll,
                Rgb::WHITE,
                0.25,
            );
        }
        // A chance below 100 %: the body fades with the chance and a dotted
        // line runs along the top (1.4).
        let chance = n.chance();
        if chance < 100 {
            let fade = (1.0 - chance as f32 / 100.0) * 0.55;
            fill(c, inner, roll, pal.inset, fade);
            let mut x = inner.x + 1.0;
            while x + 2.0 <= inner.right() {
                fill(c, R::new(x, r.y, 2.0, 2.0), roll, pal.text, 0.85);
                x += 5.0;
            }
        }
        // A ratchet: a tick where each repeat starts.
        let hits = n.ratchet();
        if hits > 1 {
            let step = r.w / hits as f32;
            if step >= 3.0 {
                for i in 1..hits {
                    let x = (r.x + step * i as f32).floor();
                    fill(c, R::new(x, inner.y, 1.0, inner.h), roll, edge, 0.9);
                }
            }
        }
        // The note's name, as large as the row allows, in black or white,
        // whichever stands out on the note's colour.
        if label && r.h >= 9.0 && r.w >= 26.0 && r.x >= roll.x && r.x + 26.0 < roll.right() {
            let s = (r.h * 0.8).clamp(8.5, 12.0);
            let ink = if col.luma() > 0.5 {
                Rgb(14, 12, 10)
            } else {
                Rgb::WHITE
            };
            c.text(
                Face::Sans,
                s,
                r.x + 4.0,
                r.y + (r.h - s * 1.25) * 0.5,
                Align::Left,
                ink,
                0.95,
                text.as_ref()
                    .map(|t| t.0.as_str())
                    .unwrap_or(&key_name(n.2)),
            );
            // 1.12.0 bass: the string and fret (and how it is played)
            // after the name when it fits, alone when the note is short.
            if let Some((name, tab, warn)) = text.as_ref().filter(|t| !t.1.is_empty()) {
                let nw = c.text_width(Face::Sans, s, name, 0.0);
                let tw = c.text_width(Face::Sans, s, tab, 0.0);
                // Short notes: the tab alone (the keys say the name), then
                // only the string and fret.
                let short = tab.split(' ').next().unwrap_or(tab).to_string();
                let sw = c.text_width(Face::Sans, s, &short, 0.0);
                let (x, show, tab) = if r.w >= nw + tw + 18.0 {
                    (r.x + 4.0 + nw + 8.0, true, tab.as_str())
                } else if r.w >= tw + 8.0 {
                    (r.x + 4.0, true, tab.as_str())
                } else {
                    (r.x + 4.0, r.w >= sw + 8.0, short.as_str())
                };
                if show {
                    if x > r.x + 4.0 {
                        // A dark plate under the tab: readable on any colour.
                        fill(
                            c,
                            R::new(x - 3.0, inner.y, tw + 6.0, inner.h),
                            roll,
                            col.mix(Rgb::BLACK, 0.45),
                            1.0,
                        );
                    } else {
                        fill(c, inner, roll, col, 1.0);
                    }
                    let tink = if *warn {
                        pal.warn
                    } else if x > r.x + 4.0 {
                        Rgb::WHITE
                    } else {
                        ink
                    };
                    c.text(
                        Face::Sans,
                        s,
                        x,
                        r.y + (r.h - s * 1.25) * 0.5,
                        Align::Left,
                        tink,
                        0.95,
                        tab,
                    );
                }
                return;
            }
            // Zoomed in far enough: the velocity at the note's end.
            if r.w >= 64.0 && r.right() - 4.0 <= roll.right() {
                let vs = (s * 0.85).max(8.0);
                c.text(
                    Face::Sans,
                    vs,
                    r.right() - 4.0,
                    r.y + (r.h - vs * 1.25) * 0.5,
                    Align::Right,
                    ink,
                    0.7,
                    &n.3.to_string(),
                );
            }
        }
    }

    fn draw_lanes(&mut self, c: &mut Canvas, ctx: &Ctx, clip: &Clip) {
        let g = self.geo.clone();
        let pal = ctx.pal;
        let knobs = self.entry(ctx).map(|e| e.hw_knobs).unwrap_or(&[]);
        let Some(t) = clip.midi() else {
            return;
        };
        let tcol = self
            .track(ctx)
            .map(|t| track_color(t.color, pal))
            .unwrap_or(pal.accent);
        let lines = grid_lines(
            ctx.tm,
            self.beat_at(g.roll.x),
            self.beat_at(g.roll.right()),
            self.snap_grid(ctx),
            self.ppb,
        );
        for &(cc, label, area) in &g.lanes {
            // The label cell.
            fast_rect(c, label, pal.chassis, 1.0);
            fast_rect(c, R::new(label.x, label.y, g.r.w, 1.0), pal.edge, 1.0);
            let name = if cc == crate::model::CC_POLY {
                match crate::ui::edit::poly_focus(t, &self.sel) {
                    Some(k) => format!("POLY AT {}", key_name(k)),
                    None => "POLY AT (PICK A NOTE)".into(),
                }
            } else if g.hits && cc == 4 {
                // 1.16 drummer
                "HI-HAT OPEN (CC4)".into()
            } else {
                lane_name(cc, knobs)
            };
            let (s, tx) = fit_text(c, Face::Sans, 9.0, 7.0, label.w - 24.0, &name);
            c.text_spaced(
                Face::Sans,
                s,
                label.x + 6.0,
                label.y + 5.0,
                Align::Left,
                pal.text,
                1.0,
                &tx,
                0.5,
            );
            // The close mark.
            let (cx, cy) = (label.right() - 10.0, label.y + 10.0);
            c.line(cx - 3.0, cy - 3.0, cx + 3.0, cy + 3.0, pal.label, 0.9, 1.2);
            c.line(cx - 3.0, cy + 3.0, cx + 3.0, cy - 3.0, pal.label, 0.9, 1.2);
            if label.h >= 36.0 {
                let (hi, lo) = match cc {
                    LANE_VEL => ("127", "1"),
                    CC_PITCHBEND => ("+", "-"),
                    _ => ("127", "0"),
                };
                c.text(
                    Face::Sans,
                    8.0,
                    label.right() - 5.0,
                    label.y + 16.0,
                    Align::Right,
                    pal.label,
                    0.8,
                    hi,
                );
                c.text(
                    Face::Sans,
                    8.0,
                    label.right() - 5.0,
                    label.bottom() - 12.0,
                    Align::Right,
                    pal.label,
                    0.8,
                    lo,
                );
            }
            // The area.
            let area = R::new(area.x, area.y + 1.0, area.w, area.h - 1.0);
            fast_rect(c, area, pal.inset, 1.0);
            for &(b, lvl) in &lines {
                if lvl == 2 {
                    continue;
                }
                let x = self.x_of(b).round();
                fill(
                    c,
                    R::new(x, area.y, 1.0, area.h),
                    area,
                    pal.edge,
                    if lvl == 0 { 0.8 } else { 0.35 },
                );
            }
            let (xs, xe) = (self.x_of(clip.start), self.x_of(clip_end(clip, ctx.tm)));
            let shade = if pal.light { 0.08 } else { 0.25 };
            fill(
                c,
                R::new(area.x, area.y, xs - area.x, area.h),
                area,
                Rgb::BLACK,
                shade,
            );
            fill(
                c,
                R::new(xe, area.y, area.right() - xe, area.h),
                area,
                Rgb::BLACK,
                shade,
            );
            if cc == CC_PITCHBEND {
                let y = lane_y(cc, area, 0.0);
                fill(c, R::new(area.x, y, area.w, 1.0), area, pal.label, 0.5);
            }
            if cc == LANE_VEL {
                // 1.7.0 edit: ALL DRUMS shows a stem per hit of every
                // clip in its grid, in its track's colour.
                let kit = g.hits && self.kit;
                let clips = if kit {
                    self.vel_clips(ctx)
                } else {
                    vec![(0, clip.clone())]
                };
                for (tid, cl) in &clips {
                    let Some(ct) = cl.midi() else {
                        continue;
                    };
                    let mine = cl.id == clip.id;
                    let col0 = match ctx.project.track(*tid) {
                        Some(tr) if kit => track_color(tr.color, pal),
                        _ => tcol,
                    };
                    for (i, n) in ct.notes.iter().enumerate() {
                        let x = self.x_of(cl.start + n.0);
                        if x < area.x - 2.0 || x > area.right() {
                            continue;
                        }
                        let y = lane_y(cc, area, (n.3 as f32 - 1.0) / 126.0);
                        let s = mine && self.sel.contains(&i);
                        let col = if s {
                            pal.text
                        } else {
                            note_color(col0, n.3, pal).mix(col0, 0.5)
                        };
                        let x = x.round();
                        fill(c, R::new(x, y, 2.0, area.bottom() - y), area, col, 0.9);
                        if x >= area.x && x <= area.right() - 2.0 {
                            c.circle(x + 1.0, y, if s { 3.2 } else { 2.6 }, col, 1.0);
                        }
                    }
                }
                if let Some(Drag::VelBand {
                    x0, x1, live: true, ..
                }) = &self.drag
                {
                    let b = R::new(x0.min(*x1), area.y, (x1 - x0).abs(), area.h);
                    fill(c, b, area, pal.accent, 0.14);
                    fill(c, R::new(b.x, b.y, 1.0, b.h), area, pal.accent, 0.9);
                    fill(
                        c,
                        R::new(b.right() - 1.0, b.y, 1.0, b.h),
                        area,
                        pal.accent,
                        0.9,
                    );
                }
                self.draw_vel_readout(c, ctx, area, pal);
                continue;
            }
            let l = if cc == crate::model::CC_POLY {
                crate::ui::edit::poly_focus(t, &self.sel).and_then(|k| t.poly_lane(k))
            } else {
                t.lane(cc)
            };
            let Some(l) = l else {
                continue;
            };
            if l.points.is_empty() {
                continue;
            }
            // A value holds until the next point: steps where they are
            // far apart, one smooth line where a hand drew them close
            // together (a freehand sweep is not a staircase), filled
            // down to the base, all antialiased and cut to the lane.
            let base_y = if cc == CC_PITCHBEND {
                lane_y(cc, area, 0.0)
            } else {
                area.bottom()
            };
            let end_x = xe.min(area.right() + 2.0);
            let n = l.points.len();
            let mut line: Vec<(f32, f32)> = Vec::with_capacity(n * 2 + 2);
            let mut prev: Option<(f32, f32)> = None;
            let mut i = 0;
            while i < n {
                let p = l.points[i];
                let x0 = self.x_of(clip.start + p.0);
                // Points that land in the same pixel: the last one wins.
                let mut j = i + 1;
                while j < n && self.x_of(clip.start + l.points[j].0) - x0 < 1.0 {
                    j += 1;
                }
                let y = lane_y(cc, area, l.points[j - 1].1);
                let next_x = if j < n {
                    self.x_of(clip.start + l.points[j].0)
                } else {
                    end_x
                };
                if next_x >= area.x - 2.0 && x0 <= area.right() + 2.0 {
                    if line.is_empty() {
                        if let Some((_, py)) = prev {
                            line.push((area.x - 2.0, py));
                        }
                    }
                    match prev {
                        // A small step close to the last point: part of a
                        // drawn curve, a straight segment.
                        Some((px, py)) if x0 - px <= 16.0 && (y - py).abs() <= 8.0 => {
                            line.push((x0, y))
                        }
                        Some((_, py)) => {
                            line.push((x0, py));
                            line.push((x0, y));
                        }
                        None => line.push((x0, y)),
                    }
                } else if x0 > area.right() + 2.0 {
                    if let Some((_, py)) = prev {
                        line.push((x0, py));
                    }
                    prev = Some((x0, y));
                    break;
                }
                prev = Some((x0, y));
                i = j;
            }
            if let Some((px, py)) = prev {
                if px < end_x {
                    line.push((end_x, py));
                }
            }
            if line.len() >= 2 {
                let keep = c.clip.replace(area);
                let mut fill_pts = line.clone();
                fill_pts.push((line[line.len() - 1].0, base_y));
                fill_pts.push((line[0].0, base_y));
                c.polygon(&fill_pts, tcol, 0.18);
                c.polyline(&line, tcol, 1.0, 1.5);
                c.clip = keep;
            }
            if (l.points.len() as f32) < area.w / 24.0 {
                for p in &l.points {
                    let x = self.x_of(clip.start + p.0);
                    if x >= area.x && x <= area.right() {
                        let y = lane_y(cc, area, p.1);
                        c.circle(x, y, 3.0, pal.inset, 1.0);
                        c.circle(x, y, 2.3, tcol, 1.0);
                    }
                }
            }
        }
        // The separator between the keys and the lanes' areas.
        if let Some(&(_, l, _)) = g.lanes.first() {
            let h = g.r.bottom() - l.y;
            fast_rect(c, R::new(l.right() - 1.0, l.y, 1.0, h), pal.edge, 1.0);
            // 1.7.0 edit: the line over the lanes lights under the pointer
            // (and while dragged), with a grip in the middle.
            let dragged = match &self.drag {
                Some(Drag::LaneSplit { lane, .. }) => Some(*lane),
                _ => None,
            };
            let first = g.lanes.first().map(|l| l.0);
            let edge = self
                .hover
                .filter(|_| self.drag.is_none())
                .and_then(|(x, y)| self.on_edge(x, y));
            let hot = matches!(dragged, Some(None))
                || (dragged == Some(first) && first.is_some())
                || (self.drag.is_none()
                    && edge.is_none()
                    && self.hover.is_some_and(|(x, y)| self.on_split(x, y)));
            if hot {
                fast_rect(c, R::new(g.r.x, l.y - 1.0, g.r.w, 2.0), pal.accent, 0.9);
            }
            // 1.9.0 edit: a lane's top edge lights the same way when it
            // sizes that lane alone.
            for (i, (cc, lr, _)) in g.lanes.iter().enumerate().skip(1) {
                if edge == Some(i) || dragged == Some(Some(*cc)) {
                    fast_rect(c, R::new(g.r.x, lr.y - 1.0, g.r.w, 2.0), pal.accent, 0.9);
                }
            }
            let cx = g.roll.cx();
            for k in [-6.0, 0.0, 6.0] {
                c.circle(
                    cx + k,
                    l.y + 0.5,
                    1.4,
                    if hot { pal.accent } else { pal.label },
                    0.8,
                );
            }
        }
    }

    /// The playhead over the ruler, the roll and the lanes; returns where
    /// it drew.
    pub(super) fn draw_head(&mut self, c: &mut Canvas, ctx: &Ctx) -> Vec<R> {
        let g = &self.geo;
        let x = self.x_of(ctx.status.beat);
        if x < g.roll.x || x > g.roll.right() {
            self.last_head = None;
            return Vec::new();
        }
        let (top, bottom) = (g.ruler.y, g.r.bottom());
        let col = if ctx.status.recording {
            ctx.pal.warn
        } else {
            ctx.pal.accent
        };
        // On whole pixels: a crisp line, the marker centred on it.
        let x = x.floor();
        fast_rect(c, R::new(x, top, 1.0, bottom - top), col, 0.95);
        let m = x + 0.5;
        c.polygon(&[(m - 5.0, top), (m + 5.0, top), (m, top + 7.0)], col, 1.0);
        self.last_head = Some(x.round() as i32);
        vec![R::new((x - 6.0).floor(), top, 13.0, bottom - top)]
    }
}

/// An audio clip's gain in dB (0 for MIDI).
pub(super) fn audio_gain(c: &Clip) -> f32 {
    match &c.data {
        crate::model::ClipData::Audio { gain_db, .. } => *gain_db,
        _ => 0.0,
    }
}

#[cfg(test)]
mod toolbar_tests {
    use super::*;
    use niruaudio::gui::theme::{ThemeColors, BUILTINS};

    fn lum(c: Rgb) -> f64 {
        let ch = |v: u8| {
            let s = v as f64 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// 1.17 toolbar: an on toggle's text reads on its accent fill in
    /// every NIRUX theme and in Jussi (Salvia Nocturne), and the fill
    /// stands apart from an off button's face.
    #[test]
    fn an_on_toggle_reads_in_every_theme() {
        let hex = |s: &str| Rgb::hex(s).unwrap();
        let mut themes: Vec<(String, ThemeColors)> = BUILTINS
            .iter()
            .map(|b| (b.name.to_string(), b.theme()))
            .collect();
        themes.push((
            "niru-jussi-salvia-nocturne".into(),
            ThemeColors {
                background: hex("0d1713"),
                foreground: hex("e4ddc7"),
                muted: hex("a2aa94"),
                border: hex("344438"),
                focus: hex("a8ba8c"),
            },
        ));
        for (name, t) in themes {
            let pal = Palette::from_theme(&t);
            let text = contrast(on_accent(&pal), pal.accent);
            assert!(text >= 4.5, "{name}: text on the fill {text:.2}");
            let face = contrast(pal.accent, pal.chassis_hi);
            assert!(
                face >= 1.8,
                "{name}: the fill against an off button {face:.2}"
            );
        }
    }
}
