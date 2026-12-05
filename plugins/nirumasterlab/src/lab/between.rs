//! "Between songs": Even (track level, every song on the loudness
//! target) or Keep the album's dynamics (album level, the loudest song
//! on the target and the others keep their distance). The same control
//! on the Start page (a choice for MASTER ALBUM, the style's default
//! until changed) and in the Master page's Assist panel (the master's
//! Level match, one undo step), in step with Advanced's switch.
use crate::lab::app::{app, App};
use crate::lab::widgets::{btn, caption, Act};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use nirumasterlab_core::easy::STYLES;
use nirumasterlab_core::params::LEVEL_MATCH;

/// The hit code of the two buttons (`Act::Pick(BETWEEN, 0 or 1)`).
pub const BETWEEN: u32 = 140;

pub const EVEN: &str = "EVEN";
pub const KEEP: &str = "KEEP THE ALBUM'S DYNAMICS";

/// The control: a caption and two buttons in `r`: about 36 px high with
/// the caption above, or one row (under 30 px) with it on the left.
pub fn draw(c: &mut Canvas, id: u32, r: R, pal: &Palette, album: bool, default: bool) {
    let row = r.h < 30.0;
    let label = match (default == album, row) {
        (true, false) => "BETWEEN SONGS (THE STYLE'S CHOICE)",
        (true, true) => "BETWEEN SONGS (STYLE'S)",
        _ => "BETWEEN SONGS",
    };
    let (r, by) = if row {
        caption(c, r.x, r.y + 6.0, pal, label);
        let cw = 124.0;
        (R::new(r.x + cw, r.y, r.w - cw, r.h), r.y)
    } else {
        caption(c, r.x, r.y, pal, label);
        (r, r.y + 12.0)
    };
    let w1 = ((r.w - 6.0) * if row { 0.3 } else { 0.36 }).round();
    btn(
        c,
        id,
        R::new(r.x, by, w1, 22.0),
        pal,
        EVEN,
        !album,
        Act::Pick(BETWEEN, 0),
        "Even: every song set to the loudness target (track level)",
    );
    btn(
        c,
        id,
        R::new(r.x + w1 + 6.0, by, r.w - w1 - 6.0, 22.0),
        pal,
        if row { "KEEP ALBUM DYNAMICS" } else { KEEP },
        album,
        Act::Pick(BETWEEN, 1),
        "Keep the album's dynamics: quiet songs stay quieter (album level)",
    );
}

/// The choice a click on the control made, if it was one.
pub fn clicked(act: Act) -> Option<bool> {
    match act {
        Act::Pick(BETWEEN, k) => Some(k == 1),
        _ => None,
    }
}

/// The Start page's choice for `style`: the one made there for that
/// style, else the style's default.
pub fn start_value(choice: Option<(usize, bool)>, style: usize) -> bool {
    match choice {
        Some((k, v)) if k == style => v,
        _ => STYLES.get(style).is_some_and(|s| s.album_dynamics),
    }
}

/// The Start page's control (one call there): draws it, the click is
/// `start_click`.
pub fn draw_start(c: &mut Canvas, id: u32, r: R, pal: &Palette, style: usize) {
    let Some(a) = app() else { return };
    let choice = a.state().qs_between;
    let default = STYLES.get(style).is_some_and(|s| s.album_dynamics);
    draw(c, id, r, pal, start_value(choice, style), default);
}

/// A click on the Start page's control; true when it was one.
pub fn start_click(a: &App, act: Act, style: usize) -> bool {
    match clicked(act) {
        Some(v) => {
            a.state().qs_between = Some((style, v));
            true
        }
        None => false,
    }
}

/// The Assist panel's control: the master's Level match.
pub fn draw_assist(c: &mut Canvas, id: u32, r: R, pal: &Palette) {
    let Some(a) = app() else { return };
    let album = a.shared.get(LEVEL_MATCH) >= 0.5;
    let default = STYLES.get(a.style_now()).is_some_and(|s| s.album_dynamics);
    draw(c, id, r, pal, album, default);
}

/// A click on the Assist panel's control; true when it was one.
pub fn assist_click(a: &App, act: Act) -> bool {
    match clicked(act) {
        Some(v) => {
            a.set_between(v);
            true
        }
        None => false,
    }
}

impl App {
    /// Between songs: keep the album's dynamics (album level) or even
    /// (track level), one undoable sound step, heard at once.
    pub fn set_between(&self, album: bool) {
        if (self.shared.get(LEVEL_MATCH) >= 0.5) == album {
            return;
        }
        let label = if album {
            "Between songs: keep the album's dynamics"
        } else {
            "Between songs: even"
        };
        self.edit_sound(label, None, |_, m| {
            m[LEVEL_MATCH] = if album { 1.0 } else { 0.0 };
        });
        self.status(label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nirumasterlab_core::easy::style_index;

    #[test]
    fn the_start_choice_follows_the_style_until_made() {
        let fd = style_index("Funeral Doom").unwrap();
        let bm = style_index("Black Metal").unwrap();
        let jc = style_index("Jazz and Classical").unwrap();
        assert!(start_value(None, fd));
        assert!(start_value(None, jc));
        assert!(!start_value(None, bm));
        // A choice holds for the style it was made for.
        assert!(!start_value(Some((fd, false)), fd));
        assert!(start_value(Some((bm, true)), bm));
        assert!(start_value(Some((bm, false)), fd));
        assert_eq!(clicked(Act::Pick(BETWEEN, 1)), Some(true));
        assert_eq!(clicked(Act::Pick(BETWEEN, 0)), Some(false));
        assert_eq!(clicked(Act::Cmd(BETWEEN)), None);
    }
}

#[cfg(test)]
mod list_tests {
    use nirumasterlab_core::easy::{listed, style_label, STYLES};

    /// The Tonal page, the Start page and the Assist arrows list the
    /// styles from one source in one order with one name each.
    #[test]
    fn style_lists_share_one_order_and_name() {
        let tonal: Vec<String> = crate::lab::sound::styles()
            .iter()
            .map(|c| style_label(c).to_string())
            .collect();
        let start: Vec<String> = listed()
            .into_iter()
            .filter(|&i| STYLES[i].category != "Start")
            .map(|i| STYLES[i].name.to_string())
            .collect();
        assert_eq!(&tonal[..start.len()], &start[..]);
        assert_eq!(tonal.len(), start.len() + 1, "{tonal:?}");
        assert_eq!(tonal.last().map(String::as_str), Some("Delivery"));
    }
}
