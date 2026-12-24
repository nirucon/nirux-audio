//! Drawing on a tiny-skia pixmap in logical pixels (scaled for HiDPI),
//! with antialiased text from the embedded fonts and the NIRUX 8x8 retro
//! font for the LCD.
use super::retro;
use super::theme::Rgb;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use std::collections::HashMap;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect, Shader,
    SpreadMode, Stroke, Transform,
};

static SANS: &[u8] = include_bytes!("../../../../assets/fonts/Ubuntu-Light.ttf");
static MONO: &[u8] = include_bytes!("../../../../assets/fonts/Hack-Regular.ttf");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Sans,
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A rectangle in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl R {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> R {
        R { x, y, w, h }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn shrink(&self, d: f32) -> R {
        R::new(
            self.x + d,
            self.y + d,
            (self.w - 2.0 * d).max(0.0),
            (self.h - 2.0 * d).max(0.0),
        )
    }
    pub fn grow(&self, d: f32) -> R {
        self.shrink(-d)
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h * 0.5
    }
    pub fn intersects(&self, o: &R) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
    pub fn union(&self, o: &R) -> R {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        R::new(
            x,
            y,
            self.right().max(o.right()) - x,
            self.bottom().max(o.bottom()) - y,
        )
    }
}

fn color(c: Rgb, a: f32) -> Color {
    Color::from_rgba8(c.0, c.1, c.2, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

fn paint(c: Rgb, a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color(c, a));
    p.anti_alias = true;
    p
}

pub struct Fonts {
    sans: FontRef<'static>,
    mono: FontRef<'static>,
    /// Coverage masks per (face, char, size in 1/4 px): width, height,
    /// x/y offset from the pen, advance.
    cache: HashMap<(Face, char, u32), Glyph>,
}

struct Glyph {
    w: usize,
    h: usize,
    ox: f32,
    oy: f32,
    adv: f32,
    cov: Vec<u8>,
}

impl Fonts {
    pub fn new() -> Self {
        Fonts {
            sans: FontRef::try_from_slice(SANS).expect("embedded font"),
            mono: FontRef::try_from_slice(MONO).expect("embedded font"),
            cache: HashMap::new(),
        }
    }

    fn font(&self, f: Face) -> &FontRef<'static> {
        match f {
            Face::Sans => &self.sans,
            Face::Mono => &self.mono,
        }
    }

    fn glyph(&mut self, face: Face, ch: char, px: f32) -> &Glyph {
        let key = (face, ch, (px * 4.0).round() as u32);
        if !self.cache.contains_key(&key) {
            let font = self.font(face).clone();
            let scale = PxScale::from(px);
            let sf = font.as_scaled(scale);
            let id = font.glyph_id(ch);
            let adv = sf.h_advance(id);
            let g = id.with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
            let glyph = if let Some(o) = font.outline_glyph(g) {
                let b = o.px_bounds();
                let w = b.width().ceil() as usize;
                let h = b.height().ceil() as usize;
                let mut cov = vec![0u8; w * h];
                o.draw(|x, y, c| {
                    let i = y as usize * w + x as usize;
                    if i < cov.len() {
                        cov[i] = (c.clamp(0.0, 1.0) * 255.0) as u8;
                    }
                });
                Glyph {
                    w,
                    h,
                    ox: b.min.x,
                    oy: b.min.y,
                    adv,
                    cov,
                }
            } else {
                Glyph {
                    w: 0,
                    h: 0,
                    ox: 0.0,
                    oy: 0.0,
                    adv,
                    cov: Vec::new(),
                }
            };
            if self.cache.len() > 4000 {
                self.cache.clear();
            }
            self.cache.insert(key, glyph);
        }
        &self.cache[&key]
    }

    /// Width in device pixels of `text` at `px` device pixels.
    pub fn width(&mut self, face: Face, px: f32, text: &str, spacing: f32) -> f32 {
        text.chars()
            .map(|c| self.glyph(face, c, px).adv + spacing)
            .sum::<f32>()
            - spacing.min(0.0)
    }

    pub fn ascent(&self, face: Face, px: f32) -> f32 {
        self.font(face).as_scaled(PxScale::from(px)).ascent()
    }
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

/// A drawing surface. All coordinates are logical pixels.
pub struct Canvas<'a> {
    pub pm: &'a mut Pixmap,
    pub scale: f32,
    pub fonts: &'a mut Fonts,
    /// Drawing is limited to this rectangle (logical), if set.
    pub clip: Option<R>,
    /// The logical point at the pixmap's top left (a pixmap that holds only
    /// part of the window).
    pub origin: (f32, f32),
    /// The clip mask made for `clip` last (a mask is as large as the
    /// pixmap: making one per fill cost more than the fill).
    mask_cache: Option<(R, (f32, f32), f32, tiny_skia::Mask)>,
}

impl<'a> Canvas<'a> {
    pub fn new(pm: &'a mut Pixmap, scale: f32, fonts: &'a mut Fonts) -> Self {
        Canvas {
            pm,
            scale,
            fonts,
            clip: None,
            origin: (0.0, 0.0),
            mask_cache: None,
        }
    }

    fn tf(&self) -> Transform {
        let s = self.scale;
        Transform::from_row(s, 0.0, 0.0, s, -self.origin.0 * s, -self.origin.1 * s)
    }

    /// The mask for `clip`, made once per clip rectangle.
    fn mask(&mut self) -> Option<&tiny_skia::Mask> {
        let c = self.clip?;
        let fresh = matches!(&self.mask_cache, Some((r, o, s, m))
            if *r == c && *o == self.origin && *s == self.scale
                && m.width() == self.pm.width() && m.height() == self.pm.height());
        if !fresh {
            let mut m = tiny_skia::Mask::new(self.pm.width(), self.pm.height())?;
            let r = Rect::from_xywh(
                (c.x - self.origin.0) * self.scale,
                (c.y - self.origin.1) * self.scale,
                c.w * self.scale,
                c.h * self.scale,
            )?;
            m.fill_path(
                &PathBuilder::from_rect(r),
                FillRule::Winding,
                false,
                Transform::identity(),
            );
            self.mask_cache = Some((c, self.origin, self.scale, m));
        }
        self.mask_cache.as_ref().map(|(_, _, _, m)| m)
    }

    fn fill(&mut self, path: &tiny_skia::Path, p: &Paint) {
        let tf = self.tf();
        if self.clip.is_none() {
            self.pm.fill_path(path, p, FillRule::Winding, tf, None);
            return;
        }
        if self.mask().is_none() {
            return;
        }
        let m = self.mask_cache.as_ref().map(|(_, _, _, m)| m);
        self.pm.fill_path(path, p, FillRule::Winding, tf, m);
    }

    fn stroke(&mut self, path: &tiny_skia::Path, p: &Paint, width: f32) {
        let tf = self.tf();
        let s = Stroke {
            width,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Stroke::default()
        };
        if self.clip.is_none() {
            self.pm.stroke_path(path, p, &s, tf, None);
            return;
        }
        if self.mask().is_none() {
            return;
        }
        let m = self.mask_cache.as_ref().map(|(_, _, _, m)| m);
        self.pm.stroke_path(path, p, &s, tf, m);
    }

    // NIRUDAW 1.5.2 perf-ui: rectangles, rounded rectangles and vertical
    // gradients are filled as spans of whole pixels where they can be,
    // not rasterised as anti-aliased paths (which cost about 4 ns a pixel
    // and over 100 us for one thin line 900 px tall). The pixels are the
    // same where the shape is on whole pixels; a fractional edge gets its
    // exact coverage (the path rasteriser's was quantised), within a few
    // levels of what it was. Only the curved corners are still paths.

    /// `r` in device pixels.
    fn device(&self, r: R) -> (f32, f32, f32, f32) {
        let s = self.scale;
        let (x0, y0) = ((r.x - self.origin.0) * s, (r.y - self.origin.1) * s);
        (x0, y0, x0 + r.w * s, y0 + r.h * s)
    }

    /// Fill device pixels `x0..x1`, `y0..y1` (whole numbers) with `c` at
    /// alpha `a`, inside the clip: blended here, row by row (source over
    /// on premultiplied pixels, as tiny-skia does, within a level).
    fn span_fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, a: f32) {
        let (mut x0, mut y0, mut x1, mut y1) = (x0, y0, x1, y1);
        if let Some(cl) = self.clip {
            let (a0, b0, a1, b1) = self.device(cl);
            let whole = |v: f32| (v - v.round()).abs() < 1e-4;
            if !(whole(a0) && whole(b0) && whole(a1) && whole(b1)) {
                // A clip off the pixel grid: through its mask.
                let Some(rect) = Rect::from_ltrb(x0, y0, x1, y1) else {
                    return;
                };
                if self.mask().is_none() {
                    return;
                }
                let mut p = paint(c, a);
                p.anti_alias = false;
                let m = self.mask_cache.as_ref().map(|(_, _, _, m)| m);
                self.pm.fill_rect(rect, &p, Transform::identity(), m);
                return;
            }
            x0 = x0.max(a0.round());
            y0 = y0.max(b0.round());
            x1 = x1.min(a1.round());
            y1 = y1.min(b1.round());
        }
        let (pw, ph) = (self.pm.width() as f32, self.pm.height() as f32);
        let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(pw), y1.min(ph));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let sa = (a.clamp(0.0, 1.0) * 255.0) as u32;
        if sa == 0 {
            return;
        }
        let w = self.pm.width() as usize;
        if sa == 255 {
            // Opaque: a plain fill of each row.
            let Some(px) = tiny_skia::PremultipliedColorU8::from_rgba(c.0, c.1, c.2, 255) else {
                return;
            };
            let pixels = self.pm.pixels_mut();
            for y in y0 as usize..y1 as usize {
                pixels[y * w + x0 as usize..y * w + x1 as usize].fill(px);
            }
            return;
        }
        let pre = |v: u8| (v as u32 * sa + 127) / 255;
        // Two channels at a time: (r, b) and (g, a) in 16-bit lanes, x / 255
        // rounded exactly as (t + (t >> 8)) >> 8 with t = x + 128.
        let src = u32::from_le_bytes([pre(c.0) as u8, pre(c.1) as u8, pre(c.2) as u8, sa as u8]);
        let inv = 255 - sa;
        let data = self.pm.data_mut();
        for y in y0 as usize..y1 as usize {
            let row = &mut data[(y * w + x0 as usize) * 4..(y * w + x1 as usize) * 4];
            for p in row.chunks_exact_mut(4) {
                let d = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                let t = (d & 0x00FF_00FF) * inv + 0x0080_0080;
                let rb = ((t + ((t >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF;
                let t = ((d >> 8) & 0x00FF_00FF) * inv + 0x0080_0080;
                let ga = (t + ((t >> 8) & 0x00FF_00FF)) & 0xFF00_FF00;
                p.copy_from_slice(&((rb | ga) + src).to_le_bytes());
            }
        }
    }

    /// Device rect `x0..x1`, `y0..y1` in colour `c` at alpha `a`, with
    /// fractional edges at their coverage. False when it is under a pixel
    /// wide or tall (the caller draws a path).
    fn spans(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, a: f32) -> bool {
        let snap = |v: f32| {
            if (v - v.round()).abs() < 1e-4 {
                v.round()
            } else {
                v
            }
        };
        let (x0, y0, x1, y1) = (snap(x0), snap(y0), snap(x1), snap(y1));
        let (ix0, iy0, ix1, iy1) = (x0.ceil(), y0.ceil(), x1.floor(), y1.floor());
        if ix1 < ix0 || iy1 < iy0 {
            return false;
        }
        // Columns and rows: (from, to, coverage).
        let cols = [
            (x0.floor(), ix0, ix0 - x0),
            (ix0, ix1, 1.0),
            (ix1, x1.ceil(), x1 - ix1),
        ];
        let rows = [
            (y0.floor(), iy0, iy0 - y0),
            (iy0, iy1, 1.0),
            (iy1, y1.ceil(), y1 - iy1),
        ];
        for &(ya, yb, cy) in &rows {
            for &(xa, xb, cx) in &cols {
                let cov = cx * cy;
                if yb > ya && xb > xa && cov > 1.0 / 512.0 {
                    self.span_fill(xa, ya, xb, yb, c, a * cov);
                }
            }
        }
        true
    }

    pub fn rect(&mut self, r: R, c: Rgb, a: f32) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let (x0, y0, x1, y1) = self.device(r);
        if self.spans(x0, y0, x1, y1, c, a) {
            return;
        }
        if let Some(rect) = Rect::from_xywh(r.x, r.y, r.w, r.h) {
            self.fill(&PathBuilder::from_rect(rect), &paint(c, a));
        }
    }

    /// The four corners of a rounded rect of radius `rad` as paths (each
    /// the part of the shape in its rad x rad square), in logical units.
    fn corners(r: R, rad: f32) -> Option<tiny_skia::Path> {
        let (x, y, w, h) = (r.x, r.y, r.w, r.h);
        let k = 0.4477 * rad;
        let mut pb = PathBuilder::new();
        // Top left, top right, bottom right, bottom left: the same curves
        // as `rounded`.
        pb.move_to(x + rad, y + rad);
        pb.line_to(x, y + rad);
        pb.cubic_to(x, y + k, x + k, y, x + rad, y);
        pb.close();
        pb.move_to(x + w - rad, y + rad);
        pb.line_to(x + w - rad, y);
        pb.cubic_to(x + w - k, y, x + w, y + k, x + w, y + rad);
        pb.close();
        pb.move_to(x + w - rad, y + h - rad);
        pb.line_to(x + w, y + h - rad);
        pb.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - rad, y + h);
        pb.close();
        pb.move_to(x + rad, y + h - rad);
        pb.line_to(x + rad, y + h);
        pb.cubic_to(x + k, y + h, x, y + h - k, x, y + h - rad);
        pb.close();
        pb.finish()
    }

    /// A rounded rect on whole pixels with a whole-pixel radius: its
    /// three bands as spans; true when done (the corners are left to the
    /// caller).
    fn rounded_spans(&mut self, r: R, rad: f32, c: Rgb, a: f32) -> bool {
        let (x0, y0, x1, y1) = self.device(r);
        let rd = rad * self.scale;
        let whole = |v: f32| (v - v.round()).abs() < 1e-4;
        if !(whole(x0) && whole(y0) && whole(x1) && whole(y1) && whole(rd)) {
            return false;
        }
        let (x0, y0, x1, y1, rd) = (x0.round(), y0.round(), x1.round(), y1.round(), rd.round());
        self.span_fill(x0, y0 + rd, x1, y1 - rd, c, a);
        self.span_fill(x0 + rd, y0, x1 - rd, y0 + rd, c, a);
        self.span_fill(x0 + rd, y1 - rd, x1 - rd, y1, c, a);
        true
    }

    fn rounded(r: R, rad: f32) -> Option<tiny_skia::Path> {
        let rad = rad.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
        let mut pb = PathBuilder::new();
        let (x, y, w, h) = (r.x, r.y, r.w, r.h);
        let k = 0.4477 * rad;
        pb.move_to(x + rad, y);
        pb.line_to(x + w - rad, y);
        pb.cubic_to(x + w - k, y, x + w, y + k, x + w, y + rad);
        pb.line_to(x + w, y + h - rad);
        pb.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - rad, y + h);
        pb.line_to(x + rad, y + h);
        pb.cubic_to(x + k, y + h, x, y + h - k, x, y + h - rad);
        pb.line_to(x, y + rad);
        pb.cubic_to(x, y + k, x + k, y, x + rad, y);
        pb.close();
        pb.finish()
    }

    pub fn rrect(&mut self, r: R, rad: f32, c: Rgb, a: f32) {
        let rad = rad.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
        if rad <= 0.0 {
            return self.rect(r, c, a);
        }
        if self.rounded_spans(r, rad, c, a) {
            if let Some(p) = Self::corners(r, rad) {
                self.fill(&p, &paint(c, a));
            }
            return;
        }
        if let Some(p) = Self::rounded(r, rad) {
            self.fill(&p, &paint(c, a));
        }
    }

    pub fn rrect_stroke(&mut self, r: R, rad: f32, c: Rgb, a: f32, width: f32) {
        if let Some(p) = Self::rounded(r, rad) {
            self.stroke(&p, &paint(c, a), width);
        }
    }

    /// A vertical gradient in a rounded rectangle.
    pub fn gradient(&mut self, r: R, rad: f32, top: Rgb, bottom: Rgb) {
        let rad = rad.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
        if self.gradient_rows(r, rad, top, bottom) {
            return;
        }
        let Some(path) = Self::rounded(r, rad) else {
            return;
        };
        let Some(shader) = LinearGradient::new(
            Point::from_xy(0.0, r.y),
            Point::from_xy(0.0, r.bottom()),
            vec![
                GradientStop::new(0.0, color(top, 1.0)),
                GradientStop::new(1.0, color(bottom, 1.0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            self.rrect(r, rad, top, 1.0);
            return;
        };
        let mut p = Paint {
            shader,
            ..Paint::default()
        };
        p.anti_alias = true;
        self.fill(&path, &p);
    }

    /// A vertical gradient on whole pixels (and a whole-pixel radius):
    /// one colour per row written straight into the pixmap (it is opaque),
    /// the corners as paths with the gradient. True when done.
    fn gradient_rows(&mut self, r: R, rad: f32, top: Rgb, bottom: Rgb) -> bool {
        let (fx0, fy0, fx1, fy1) = self.device(r);
        let rd = rad * self.scale;
        let whole = |v: f32| (v - v.round()).abs() < 1e-4;
        if !(whole(fx0) && whole(fy0) && whole(fx1) && whole(fy1) && whole(rd)) {
            return false;
        }
        if fx1 <= fx0 || fy1 <= fy0 {
            return true;
        }
        let (x0, y0, x1, y1, rd) = (
            fx0.round(),
            fy0.round(),
            fx1.round(),
            fy1.round(),
            rd.round(),
        );
        // The clip, in device pixels, cuts the rows.
        let (mut cx0, mut cy0, mut cx1, mut cy1) = (
            0.0f32,
            0.0f32,
            self.pm.width() as f32,
            self.pm.height() as f32,
        );
        if let Some(cl) = self.clip {
            let (a, b, c, d) = self.device(cl);
            if !(whole(a) && whole(b) && whole(c) && whole(d)) {
                return false;
            }
            cx0 = cx0.max(a.round());
            cy0 = cy0.max(b.round());
            cx1 = cx1.min(c.round());
            cy1 = cy1.min(d.round());
        }
        let pw = self.pm.width() as usize;
        let h = (y1 - y0).max(1.0);
        let lerp = |a: u8, b: u8, t: f32| -> u8 {
            ((a as f32 + (b as f32 - a as f32) * t) + 0.5).clamp(0.0, 255.0) as u8
        };
        {
            let pixels = self.pm.pixels_mut();
            let mut y = y0.max(cy0);
            while y < y1.min(cy1) {
                // The bands: full width away from the corners.
                let corner = y < y0 + rd || y >= y1 - rd;
                let (ra, rb) = if corner { (x0 + rd, x1 - rd) } else { (x0, x1) };
                let (ra, rb) = (ra.max(cx0), rb.min(cx1));
                if rb > ra {
                    let t = ((y + 0.5 - y0) / h).clamp(0.0, 1.0);
                    if let Some(px) = tiny_skia::PremultipliedColorU8::from_rgba(
                        lerp(top.0, bottom.0, t),
                        lerp(top.1, bottom.1, t),
                        lerp(top.2, bottom.2, t),
                        255,
                    ) {
                        let row = y as usize * pw;
                        pixels[row + ra as usize..row + rb as usize].fill(px);
                    }
                }
                y += 1.0;
            }
        }
        if rd > 0.0 {
            if let (Some(path), Some(shader)) = (
                Self::corners(r, rad),
                LinearGradient::new(
                    Point::from_xy(0.0, r.y),
                    Point::from_xy(0.0, r.bottom()),
                    vec![
                        GradientStop::new(0.0, color(top, 1.0)),
                        GradientStop::new(1.0, color(bottom, 1.0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ),
            ) {
                let mut p = Paint {
                    shader,
                    ..Paint::default()
                };
                p.anti_alias = true;
                self.fill(&path, &p);
            }
        }
        true
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgb, a: f32) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, r.max(0.1)) {
            self.fill(&p, &paint(c, a));
        }
    }

    /// A radial-ish shaded disc: a vertical gradient clipped to a circle.
    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, top: Rgb, bottom: Rgb) {
        let Some(path) = PathBuilder::from_circle(cx, cy, r.max(0.1)) else {
            return;
        };
        let Some(shader) = LinearGradient::new(
            Point::from_xy(cx - r * 0.4, cy - r),
            Point::from_xy(cx + r * 0.4, cy + r),
            vec![
                GradientStop::new(0.0, color(top, 1.0)),
                GradientStop::new(1.0, color(bottom, 1.0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let mut p = Paint {
            shader: shader as Shader,
            ..Paint::default()
        };
        p.anti_alias = true;
        self.fill(&path, &p);
    }

    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, c: Rgb, a: f32, width: f32) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, r.max(0.1)) {
            self.stroke(&p, &paint(c, a), width);
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, a: f32, width: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(p) = pb.finish() {
            self.stroke(&p, &paint(c, a), width);
        }
    }

    /// A connected line through `pts` (one stroke: far cheaper than many
    /// `line` calls for curves).
    pub fn polyline(&mut self, pts: &[(f32, f32)], c: Rgb, a: f32, width: f32) {
        if pts.len() < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for (x, y) in &pts[1..] {
            pb.line_to(*x, *y);
        }
        if let Some(p) = pb.finish() {
            self.stroke(&p, &paint(c, a), width);
        }
    }

    /// An arc from angle `a0` to `a1` (radians, 0 = up, clockwise).
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, c: Rgb, a: f32, width: f32) {
        if (a1 - a0).abs() < 1e-3 {
            return;
        }
        let steps = (((a1 - a0).abs() * r / 3.0).ceil() as usize).clamp(4, 96);
        let mut pb = PathBuilder::new();
        for i in 0..=steps {
            let t = a0 + (a1 - a0) * i as f32 / steps as f32;
            let (x, y) = (cx + r * t.sin(), cy - r * t.cos());
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if let Some(p) = pb.finish() {
            self.stroke(&p, &paint(c, a), width);
        }
    }

    pub fn polygon(&mut self, pts: &[(f32, f32)], c: Rgb, a: f32) {
        let mut pb = PathBuilder::new();
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(*x, *y);
            } else {
                pb.line_to(*x, *y);
            }
        }
        pb.close();
        if let Some(p) = pb.finish() {
            self.fill(&p, &paint(c, a));
        }
    }

    /// Many polygons in one colour filled as one path: the same pixels as
    /// `polygon` for each when they do not overlap, at a fraction of the
    /// cost (one fill instead of one per shape). 1.5.2 perf-ui (NIRUDAW).
    pub fn polygons(&mut self, polys: &[[(f32, f32); 6]], c: Rgb, a: f32) {
        if polys.is_empty() {
            return;
        }
        let mut pb = PathBuilder::new();
        for pts in polys {
            for (i, (x, y)) in pts.iter().enumerate() {
                if i == 0 {
                    pb.move_to(*x, *y);
                } else {
                    pb.line_to(*x, *y);
                }
            }
            pb.close();
        }
        if let Some(p) = pb.finish() {
            self.fill(&p, &paint(c, a));
        }
    }

    /// Text at a baseline (`y` is the top of the line box at `size`).
    pub fn text(
        &mut self,
        face: Face,
        size: f32,
        x: f32,
        y: f32,
        align: Align,
        c: Rgb,
        a: f32,
        text: &str,
    ) -> f32 {
        self.text_spaced(face, size, x, y, align, c, a, text, 0.0)
    }

    /// Text with extra letter spacing (logical px), for engraved labels.
    #[allow(clippy::too_many_arguments)]
    pub fn text_spaced(
        &mut self,
        face: Face,
        size: f32,
        x: f32,
        y: f32,
        align: Align,
        c: Rgb,
        a: f32,
        text: &str,
        spacing: f32,
    ) -> f32 {
        let s = self.scale;
        let px = size * s;
        let sp = spacing * s;
        let w = self.fonts.width(face, px, text, sp);
        let (ox, oy) = self.origin;
        let (x, y) = (x - ox, y - oy);
        let mut pen = match align {
            Align::Left => x * s,
            Align::Center => x * s - w * 0.5,
            Align::Right => x * s - w,
        };
        let base = y * s + self.fonts.ascent(face, px);
        let clip = self.clip.map(|r| {
            (
                (r.x - ox) * s,
                (r.y - oy) * s,
                (r.right() - ox) * s,
                (r.bottom() - oy) * s,
            )
        });
        let (pw, ph) = (self.pm.width() as i32, self.pm.height() as i32);
        let alpha = (a.clamp(0.0, 1.0) * 255.0) as u32;
        for ch in text.chars() {
            let g = self.fonts.glyph(face, ch, px);
            let (gw, gh, adv) = (g.w, g.h, g.adv);
            let gx = (pen + g.ox).round() as i32;
            let gy = (base + g.oy).round() as i32;
            let cov = &g.cov;
            let data = self.pm.data_mut();
            for yy in 0..gh as i32 {
                let py = gy + yy;
                if py < 0 || py >= ph {
                    continue;
                }
                for xx in 0..gw as i32 {
                    let pxl = gx + xx;
                    if pxl < 0 || pxl >= pw {
                        continue;
                    }
                    if let Some((x0, y0, x1, y1)) = clip {
                        let (fx, fy) = (pxl as f32, py as f32);
                        if fx < x0 || fy < y0 || fx >= x1 || fy >= y1 {
                            continue;
                        }
                    }
                    let k = cov[yy as usize * gw + xx as usize] as u32 * alpha / 255;
                    if k == 0 {
                        continue;
                    }
                    let i = (py * pw + pxl) as usize * 4;
                    let blend = |d: u8, s: u8| ((d as u32 * (255 - k) + s as u32 * k) / 255) as u8;
                    data[i] = blend(data[i], c.0);
                    data[i + 1] = blend(data[i + 1], c.1);
                    data[i + 2] = blend(data[i + 2], c.2);
                    data[i + 3] = 255;
                }
            }
            pen += adv + sp;
        }
        w / s
    }

    pub fn text_width(&mut self, face: Face, size: f32, text: &str, spacing: f32) -> f32 {
        let s = self.scale;
        self.fonts.width(face, size * s, text, spacing * s) / s
    }

    /// The 8x8 retro font; `px` is the size of one font pixel (logical).
    /// Unlit pixels are drawn in `dim` (an LCD's ghost segments) when set.
    pub fn retro(&mut self, x: f32, y: f32, px: f32, c: Rgb, dim: Option<Rgb>, text: &str) -> f32 {
        self.retro_dots(x, y, px, 0.86, c, dim, text)
    }

    /// The retro font with solid pixels (`fill` 1.0) or LCD dots (< 1).
    #[allow(clippy::too_many_arguments)]
    pub fn retro_dots(
        &mut self,
        x: f32,
        y: f32,
        px: f32,
        fill: f32,
        c: Rgb,
        dim: Option<Rgb>,
        text: &str,
    ) -> f32 {
        let mut pen = x;
        for ch in text.chars() {
            let g = retro::glyph(ch);
            for (row, bits) in g.iter().enumerate().take(7) {
                for col in 0..8 {
                    let on = bits & (0x80 >> col) != 0;
                    let r = R::new(
                        pen + col as f32 * px,
                        y + row as f32 * px,
                        px * fill,
                        px * fill,
                    );
                    if on {
                        self.rect(r, c, 1.0);
                    } else if let Some(d) = dim {
                        self.rect(r, d, 1.0);
                    }
                }
            }
            pen += 8.0 * px;
        }
        pen - x
    }
}

/// Copy a rectangle (device pixels) from one pixmap to another of the same size.
pub fn copy_rect(src: &Pixmap, dst: &mut Pixmap, x: i32, y: i32, w: i32, h: i32) {
    let pw = src.width() as i32;
    let ph = src.height() as i32;
    let x0 = x.clamp(0, pw);
    let y0 = y.clamp(0, ph);
    let x1 = (x + w).clamp(0, pw);
    let y1 = (y + h).clamp(0, ph);
    if x1 <= x0 || y1 <= y0 || dst.width() != src.width() || dst.height() != src.height() {
        return;
    }
    let s = src.data();
    let d = dst.data_mut();
    for yy in y0..y1 {
        let a = ((yy * pw + x0) * 4) as usize;
        let b = ((yy * pw + x1) * 4) as usize;
        d[a..b].copy_from_slice(&s[a..b]);
    }
}

/// Copy a device-pixel rectangle of `src` into a new pixmap.
pub fn crop(src: &Pixmap, x: i32, y: i32, w: i32, h: i32) -> Option<Pixmap> {
    let mut out = Pixmap::new(w.max(1) as u32, h.max(1) as u32)?;
    let (pw, ph) = (src.width() as i32, src.height() as i32);
    let s = src.data();
    let ow = out.width() as usize;
    let d = out.data_mut();
    for yy in 0..h {
        let sy = y + yy;
        if sy < 0 || sy >= ph {
            continue;
        }
        let x0 = x.max(0);
        let x1 = (x + w).min(pw);
        if x1 <= x0 {
            continue;
        }
        let a = ((sy * pw + x0) * 4) as usize;
        let b = ((sy * pw + x1) * 4) as usize;
        let o = (yy as usize * ow + (x0 - x) as usize) * 4;
        d[o..o + (b - a)].copy_from_slice(&s[a..b]);
    }
    Some(out)
}

/// Put a pixmap into `dst` at device pixel (x, y), clipped to `dst`.
pub fn paste(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32) {
    let (pw, ph) = (dst.width() as i32, dst.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let s = src.data();
    let d = dst.data_mut();
    for yy in 0..sh {
        let dy = y + yy;
        if dy < 0 || dy >= ph {
            continue;
        }
        let x0 = x.max(0);
        let x1 = (x + sw).min(pw);
        if x1 <= x0 {
            continue;
        }
        let a = ((yy * sw + (x0 - x)) * 4) as usize;
        let o = ((dy * pw + x0) * 4) as usize;
        let len = ((x1 - x0) * 4) as usize;
        d[o..o + len].copy_from_slice(&s[a..a + len]);
    }
}

#[cfg(test)]
mod rect_tests {
    use super::*;

    /// The largest difference of one channel between two pixmaps.
    fn worst(a: &Pixmap, b: &Pixmap) -> i32 {
        a.data()
            .iter()
            .zip(b.data())
            .map(|(x, y)| (*x as i32 - *y as i32).abs())
            .max()
            .unwrap_or(0)
    }

    /// Draw with the fast paths (`fast`) and as the paths they replace.
    fn both(
        scale: f32,
        clip: Option<R>,
        fast: &dyn Fn(&mut Canvas),
        path: &dyn Fn(&mut Canvas),
    ) -> i32 {
        let mut fonts = Fonts::new();
        let (w, h) = ((64.0 * scale) as u32, (48.0 * scale) as u32);
        let mut a = Pixmap::new(w, h).unwrap();
        let mut b = Pixmap::new(w, h).unwrap();
        a.fill(tiny_skia::Color::from_rgba8(30, 40, 50, 255));
        b.fill(tiny_skia::Color::from_rgba8(30, 40, 50, 255));
        {
            let mut c = Canvas::new(&mut a, scale, &mut fonts);
            c.clip = clip;
            fast(&mut c);
        }
        {
            let mut c = Canvas::new(&mut b, scale, &mut fonts);
            c.clip = clip;
            path(&mut c);
        }
        worst(&a, &b)
    }

    const COL: Rgb = Rgb(200, 120, 60);

    /// NIRUDAW 1.5.2 perf-ui: rectangles, rounded rectangles and
    /// gradients filled as spans give the pixels the anti-aliased paths
    /// gave: the same on whole pixels (within one level of rounding), and
    /// close on fractional edges (exact coverage instead of quantised).
    #[test]
    fn span_fills_look_like_the_paths() {
        for scale in [1.0f32, 2.0] {
            for clip in [None, Some(R::new(3.0, 2.0, 40.0, 30.0))] {
                for (r, al, tol) in [
                    (R::new(0.0, 0.0, 64.0, 48.0), 1.0, 1),
                    (R::new(5.0, 0.0, 1.0, 48.0), 0.38, 1),
                    (R::new(10.0, 7.0, 20.0, 9.0), 0.16, 1),
                    (R::new(-4.0, 40.0, 100.0, 20.0), 0.8, 1),
                    (R::new(2.5, 3.25, 1.0, 20.0), 0.5, 40),
                    (R::new(7.3, 9.6, 30.2, 12.7), 0.9, 70),
                ] {
                    let d = both(scale, clip, &|c| c.rect(r, COL, al), &|c| {
                        if let Some(rect) = Rect::from_xywh(r.x, r.y, r.w, r.h) {
                            c.fill(&PathBuilder::from_rect(rect), &paint(COL, al));
                        }
                    });
                    assert!(d <= tol, "rect {r:?} scale {scale} clip {clip:?}: {d}");
                }
                for (r, rad) in [
                    (R::new(4.0, 4.0, 40.0, 30.0), 4.0),
                    (R::new(10.0, 2.0, 20.0, 8.0), 3.0),
                    (R::new(1.0, 1.0, 10.0, 10.0), 5.0),
                ] {
                    let d = both(scale, clip, &|c| c.rrect(r, rad, COL, 0.6), &|c| {
                        if let Some(p) = Canvas::rounded(r, rad) {
                            c.fill(&p, &paint(COL, 0.6));
                        }
                    });
                    assert!(
                        d <= 2,
                        "rrect {r:?} r{rad} scale {scale} clip {clip:?}: {d}"
                    );
                    let d = both(
                        scale,
                        clip,
                        &|c| c.gradient(r, rad, Rgb(10, 20, 30), Rgb(230, 180, 90)),
                        &|c| {
                            let path = Canvas::rounded(r, rad).unwrap();
                            let shader = LinearGradient::new(
                                Point::from_xy(0.0, r.y),
                                Point::from_xy(0.0, r.bottom()),
                                vec![
                                    GradientStop::new(0.0, color(Rgb(10, 20, 30), 1.0)),
                                    GradientStop::new(1.0, color(Rgb(230, 180, 90), 1.0)),
                                ],
                                SpreadMode::Pad,
                                Transform::identity(),
                            )
                            .unwrap();
                            let mut p = Paint {
                                shader,
                                ..Paint::default()
                            };
                            p.anti_alias = true;
                            c.fill(&path, &p);
                        },
                    );
                    assert!(
                        d <= 3,
                        "gradient {r:?} r{rad} scale {scale} clip {clip:?}: {d}"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod prim_bench {
    use super::*;
    #[test]
    #[ignore]
    fn primitive_costs() {
        let mut fonts = Fonts::new();
        let mut pm = Pixmap::new(1920, 1080).unwrap();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        let mut t = |name: &str, f: &mut dyn FnMut(&mut Canvas)| {
            let n = 200;
            let t0 = std::time::Instant::now();
            for _ in 0..n {
                f(&mut c);
            }
            eprintln!(
                "{name:<40} {:>8.1} us",
                t0.elapsed().as_secs_f64() * 1e6 / n as f64
            );
        };
        t("rect 1920x1000 whole", &mut |c| {
            c.rect(R::new(0.0, 0.0, 1920.0, 1000.0), Rgb(9, 9, 9), 1.0)
        });
        t("rect 110x800 a.5", &mut |c| {
            c.rect(R::new(10.0, 60.0, 110.0, 800.0), Rgb(9, 9, 9), 0.5)
        });
        t("tiny-skia fill_rect 110x800 a.5", &mut |c| {
            let mut p = paint(Rgb(9, 9, 9), 0.5);
            p.anti_alias = false;
            c.pm.fill_rect(
                Rect::from_xywh(10.0, 60.0, 110.0, 800.0).unwrap(),
                &p,
                Transform::identity(),
                None,
            );
        });
        t("tiny-skia fill_rect 1920x1000 opaque", &mut |c| {
            let mut p = paint(Rgb(9, 9, 9), 1.0);
            p.anti_alias = false;
            c.pm.fill_rect(
                Rect::from_xywh(0.0, 0.0, 1920.0, 1000.0).unwrap(),
                &p,
                Transform::identity(),
                None,
            );
        });
        t("rect 1920x1000 frac", &mut |c| {
            c.rect(R::new(0.5, 0.5, 1920.0, 1000.0), Rgb(9, 9, 9), 1.0)
        });
        t("rect 1x900 frac a.3", &mut |c| {
            c.rect(R::new(10.0, 60.5, 1.0, 900.0), Rgb(9, 9, 9), 0.3)
        });
        t("gradient 110x800 r4", &mut |c| {
            c.gradient(
                R::new(10.0, 60.0, 110.0, 800.0),
                4.0,
                Rgb(9, 9, 9),
                Rgb(90, 90, 90),
            )
        });
        t("gradient 110x800 r0", &mut |c| {
            c.gradient(
                R::new(10.0, 60.0, 110.0, 800.0),
                0.0,
                Rgb(9, 9, 9),
                Rgb(90, 90, 90),
            )
        });
        t("rrect 110x800 r4", &mut |c| {
            c.rrect(R::new(10.0, 60.0, 110.0, 800.0), 4.0, Rgb(9, 9, 9), 0.5)
        });
        t("rrect_stroke 110x800 r4", &mut |c| {
            c.rrect_stroke(
                R::new(10.0, 60.0, 110.0, 800.0),
                4.0,
                Rgb(9, 9, 9),
                0.5,
                1.0,
            )
        });
        t("rrect 40x14 r3", &mut |c| {
            c.rrect(R::new(10.0, 60.0, 40.0, 14.0), 3.0, Rgb(9, 9, 9), 0.5)
        });
        t("circle r10", &mut |c| {
            c.circle(100.0, 100.0, 10.0, Rgb(9, 9, 9), 0.5)
        });
        t("arc r10", &mut |c| {
            c.arc(100.0, 100.0, 10.0, 0.5, 4.0, Rgb(9, 9, 9), 0.5, 2.0)
        });
        t("text 20 chars", &mut |c| {
            c.text(
                Face::Sans,
                10.0,
                100.0,
                100.0,
                Align::Left,
                Rgb(200, 200, 200),
                1.0,
                "ABCDEFGHIJ abcdefghi",
            );
        });
        t("text_spaced 10", &mut |c| {
            c.text_spaced(
                Face::Sans,
                8.0,
                100.0,
                100.0,
                Align::Left,
                Rgb(200, 200, 200),
                1.0,
                "VOLUME PAN",
                0.7,
            );
        });
        t("line 100px", &mut |c| {
            c.line(0.0, 0.0, 100.0, 37.0, Rgb(9, 9, 9), 1.0, 1.0)
        });
    }
}
