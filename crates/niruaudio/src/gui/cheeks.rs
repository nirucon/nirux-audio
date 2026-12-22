//! Wood cheeks: two narrow wooden side pieces drawn OUTSIDE a plugin's
//! panel, the way hardware sits between wooden end cheeks. The window gets
//! wider by two cheeks; the panel itself, its size and where every control
//! sits (hit-testing) stay exactly as without them.
//!
//! The wood is drawn once per size and scale and kept (no cost per
//! frame). Each plugin's grain comes from its name, so no two plugins
//! share the same piece of wood. Chosen in the shared editor settings
//! (`cheeks = "walnut" | "ebony" | "off"`, default walnut). NIRUDAMB has
//! its own cheeks and NIRUMASTERLAB is an app, so neither gets these.
use super::canvas::{Canvas, Fonts, R};
use super::theme::Rgb;
use tiny_skia::Pixmap;

/// The width of one cheek in logical pixels (scale 1).
pub const CHEEK: f32 = 13.0;

/// Plugins that never get the shared cheeks.
const EXCLUDED: &[&str] = &["nirudamb", "nirumasterlab"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wood {
    Walnut,
    Ebony,
}

impl Wood {
    /// The setting's value: "walnut" (also anything unknown), "ebony" or
    /// "off" (None).
    pub fn parse(v: &str) -> Option<Wood> {
        match v.trim() {
            "off" | "none" | "false" => None,
            "ebony" => Some(Wood::Ebony),
            _ => Some(Wood::Walnut),
        }
    }

    /// (top, bottom, dark grain, light grain, knot)
    fn colours(self) -> (Rgb, Rgb, Rgb, Rgb, Rgb) {
        match self {
            Wood::Walnut => (
                Rgb(70, 42, 24),
                Rgb(36, 20, 11),
                Rgb(20, 10, 5),
                Rgb(110, 70, 40),
                Rgb(26, 13, 6),
            ),
            Wood::Ebony => (
                Rgb(38, 33, 30),
                Rgb(14, 12, 11),
                Rgb(4, 3, 3),
                Rgb(72, 62, 54),
                Rgb(6, 5, 4),
            ),
        }
    }
}

/// Whether a plugin (by slug) gets the shared cheeks at all.
pub fn applies(slug: &str) -> bool {
    !EXCLUDED.contains(&slug)
}

/// The wood a plugin shows with the setting `value` (None: no cheeks).
pub fn wood_for(slug: &str, value: &str) -> Option<Wood> {
    if applies(slug) {
        Wood::parse(value)
    } else {
        None
    }
}

/// One cheek's width in device pixels at `scale`.
pub fn width(scale: f32) -> u32 {
    (CHEEK * scale).round().max(1.0) as u32
}

/// The window's extra width (both cheeks, device pixels).
pub fn extra(wood: Option<Wood>, scale: f32) -> u32 {
    if wood.is_some() {
        2 * width(scale)
    } else {
        0
    }
}

/// A stable seed from the plugin's name (FNV-1a), different per side.
pub fn seed(slug: &str, right: bool) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in slug
        .bytes()
        .chain(std::iter::once(if right { b'R' } else { b'L' }))
    {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h | 1
}

/// Draw one cheek: `w` x `h` device pixels at `scale`.
pub fn draw(wood: Wood, slug: &str, right: bool, scale: f32, w: u32, h: u32) -> Option<Pixmap> {
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    let mut fonts = Fonts::new();
    let s = scale.max(0.1);
    let mut c = Canvas::new(&mut pm, s, &mut fonts);
    let r = R::new(0.0, 0.0, w as f32 / s, h as f32 / s);
    paint(&mut c, r, wood, slug, right);
    drop(c);
    Some(pm)
}

/// Paint a cheek (or any wooden piece: a desk's frame, an armrest) into
/// `r` of a canvas; the grain comes from `slug`.
pub fn paint(c: &mut Canvas, r: R, wood: Wood, slug: &str, right: bool) {
    let (top, bottom, dark, light, knot) = wood.colours();
    c.gradient(r, 0.0, top, bottom);
    // Grain: long wavy lines, a deterministic pattern from the seed.
    let mut st = seed(slug, right).wrapping_mul(2_654_435_761) | 1;
    let mut next = || {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        (st % 10_000) as f32 / 10_000.0
    };
    let lines = ((r.w / 2.2) as usize).max(3);
    let wave = 0.012 + 0.02 * next();
    for i in 0..lines {
        let x0 = r.x + (i as f32 + next()) * r.w / lines as f32;
        let amp = 0.4 + 1.0 * next();
        let phase = next() * 6.0;
        let is_dark = next() < 0.55;
        let steps = ((r.h / 12.0) as usize).clamp(12, 120);
        let pts: Vec<(f32, f32)> = (0..=steps)
            .map(|k| {
                let y = r.y + r.h * k as f32 / steps as f32;
                (x0 + amp * (phase + y * wave).sin(), y)
            })
            .collect();
        let col = if is_dark { dark } else { light };
        c.polyline(&pts, col, 0.16 + 0.2 * next(), 0.8);
    }
    // A knot, somewhere different on every piece.
    let ky = r.y + r.h * (0.2 + 0.6 * next());
    let kx = r.x + r.w * (0.3 + 0.4 * next());
    c.ring(kx, ky, r.w * 0.16, knot, 0.35, 1.1);
    c.ring(kx, ky, r.w * 0.07, knot, 0.25, 0.8);
    // Polish: a soft highlight down the middle, a lit outer edge and a
    // dark seam where the cheek meets the panel.
    c.rect(
        R::new(r.x + r.w * 0.38, r.y, r.w * 0.14, r.h),
        Rgb::WHITE,
        0.05,
    );
    let (outer, inner) = if right {
        (r.right() - 1.0, r.x)
    } else {
        (r.x, r.right() - 1.5)
    };
    c.rect(R::new(outer, r.y, 1.0, r.h), Rgb::WHITE, 0.08);
    c.rect(R::new(inner, r.y, 1.5, r.h), Rgb::BLACK, 0.55);
    // Brass screws near the top and bottom.
    if r.h > 60.0 {
        let sr = (r.w * 0.24).min(3.2);
        for y in [r.y + 16.0, r.bottom() - 16.0] {
            c.circle(r.cx(), y, sr, Rgb(150, 120, 70), 1.0);
            c.circle(r.cx(), y - sr * 0.3, sr * 0.55, Rgb(196, 164, 104), 0.35);
            c.line(
                r.cx() - sr * 0.7,
                y,
                r.cx() + sr * 0.7,
                y,
                Rgb(70, 50, 25),
                1.0,
                0.9,
            );
        }
    }
}

/// Both cheeks as BGRX bytes (X11 order), kept for a size and scale.
pub struct Cache {
    pub key: (Wood, u32, u32, u32),
    pub left: Vec<u8>,
    pub right: Vec<u8>,
}

impl Cache {
    pub fn build(wood: Wood, slug: &str, scale: f32, w: u32, h: u32) -> Option<Cache> {
        let bgrx = |pm: Pixmap| -> Vec<u8> {
            let mut out = Vec::with_capacity(pm.data().len());
            for px in pm.data().chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            out
        };
        Some(Cache {
            key: (wood, w, h, scale.to_bits()),
            left: bgrx(draw(wood, slug, false, scale, w, h)?),
            right: bgrx(draw(wood, slug, true, scale, w, h)?),
        })
    }
}

/// A picture of an editor with its cheeks (for snapshots): `content`
/// between a left and a right cheek.
pub fn compose(content: &Pixmap, wood: Wood, slug: &str, scale: f32) -> Option<Pixmap> {
    let cw = width(scale);
    let (w, h) = (content.width(), content.height());
    let mut out = Pixmap::new(w + 2 * cw, h)?;
    let l = draw(wood, slug, false, scale, cw, h)?;
    let r = draw(wood, slug, true, scale, cw, h)?;
    super::canvas::paste(&mut out, &l, 0, 0);
    super::canvas::paste(&mut out, content, cw as i32, 0);
    super::canvas::paste(&mut out, &r, (cw + w) as i32, 0);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_reads_walnut_ebony_and_off() {
        assert_eq!(Wood::parse("walnut"), Some(Wood::Walnut));
        assert_eq!(Wood::parse("ebony"), Some(Wood::Ebony));
        assert_eq!(Wood::parse("off"), None);
        assert_eq!(Wood::parse("oak?"), Some(Wood::Walnut));
        assert_eq!(wood_for("nirudamb", "walnut"), None);
        assert_eq!(wood_for("nirumasterlab", "ebony"), None);
        assert_eq!(wood_for("nirutape", "ebony"), Some(Wood::Ebony));
    }

    #[test]
    fn cheeks_are_narrow_and_scale() {
        assert_eq!(width(1.0), 13);
        assert_eq!(width(2.0), 26);
        assert_eq!(extra(Some(Wood::Walnut), 1.25), 32);
        assert_eq!(extra(None, 2.0), 0);
    }

    #[test]
    fn every_plugin_gets_its_own_grain() {
        let a = draw(Wood::Walnut, "nirutape", false, 1.0, 13, 400).unwrap();
        let b = draw(Wood::Walnut, "nirucomp", false, 1.0, 13, 400).unwrap();
        let a2 = draw(Wood::Walnut, "nirutape", false, 1.0, 13, 400).unwrap();
        assert_ne!(a.data(), b.data(), "two plugins share a piece of wood");
        assert_eq!(a.data(), a2.data(), "the wood is not stable");
        assert_ne!(seed("nirutape", false), seed("nirutape", true));
    }

    #[test]
    fn compose_puts_the_panel_between_the_cheeks_unchanged() {
        let mut content = Pixmap::new(40, 30).unwrap();
        content.fill(tiny_skia::Color::from_rgba8(10, 200, 30, 255));
        let out = compose(&content, Wood::Ebony, "niruverb", 1.0).unwrap();
        assert_eq!((out.width(), out.height()), (40 + 26, 30));
        let px = out.pixel(13, 0).unwrap();
        assert_eq!((px.red(), px.green(), px.blue()), (10, 200, 30));
        let px = out.pixel(13 + 39, 29).unwrap();
        assert_eq!((px.red(), px.green(), px.blue()), (10, 200, 30));
    }
}
