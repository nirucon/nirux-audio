//! 1.6.2 sizes: track heights in steps (COMPACT, MEDIUM, LARGE, XL) and
//! saved views of the Record view (the track heights, where it was
//! scrolled and how far it was zoomed), kept in the project.
//!
//! Heights and views are how the project looks, not how it sounds: they
//! are saved with the project but are not undo steps, and they never
//! touch the engine's program (bit-identical audio).
use serde::{Deserialize, Serialize};

/// The smallest and the largest track header (logical pixels).
pub const MIN_H: u16 = 28;
pub const MAX_H: u16 = 240;

/// A size step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Size {
    Compact,
    Medium,
    Large,
    Xl,
}

pub const SIZES: [Size; 4] = [Size::Compact, Size::Medium, Size::Large, Size::Xl];

impl Size {
    /// The header height of the step.
    pub fn height(self) -> u16 {
        match self {
            Size::Compact => 32,
            Size::Medium => 64,
            Size::Large => 110,
            Size::Xl => 180,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Size::Compact => "COMPACT",
            Size::Medium => "MEDIUM",
            Size::Large => "LARGE",
            Size::Xl => "XL",
        }
    }

    /// The letter on the SIZE chip.
    pub fn short(self) -> &'static str {
        match self {
            Size::Compact => "S",
            Size::Medium => "M",
            Size::Large => "L",
            Size::Xl => "XL",
        }
    }

    /// The step a height is nearest to.
    pub fn of(h: u16) -> Size {
        let mut best = Size::Medium;
        let mut d = u16::MAX;
        for s in SIZES {
            let e = s.height().abs_diff(h);
            if e < d {
                d = e;
                best = s;
            }
        }
        best
    }

    /// The next step up (`up`) or down from height `h`: a height between
    /// two steps goes to the nearer one in that direction.
    pub fn step(h: u16, up: bool) -> Size {
        if up {
            SIZES
                .iter()
                .copied()
                .find(|s| s.height() > h)
                .unwrap_or(Size::Xl)
        } else {
            SIZES
                .iter()
                .rev()
                .copied()
                .find(|s| s.height() < h)
                .unwrap_or(Size::Compact)
        }
    }
}

/// A saved look of the Record view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    /// 1 to 4 (F5 to F8).
    pub slot: u8,
    pub name: String,
    /// 1.6.3 rec: the name was typed (saving the view again keeps it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named: bool,
    /// Track id and header height; tracks added since keep theirs.
    #[serde(default)]
    pub heights: Vec<(u32, u16)>,
    #[serde(default)]
    pub scroll_y: f32,
    #[serde(default)]
    pub scroll_x: f64,
    /// Pixels per beat.
    #[serde(default)]
    pub ppb: f32,
    // 1.19 editx
    /// LAYOUTS: the rest of the screen as it was (None: only Record's
    /// look, as before 1.19).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
}

/// A view's layout (1.19 LAYOUTS): what the main window showed, the Mix
/// look, the detached windows and where they were, the panel open and
/// the Edit split.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// The main window's view (None: whatever it shows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<crate::ui::view::ViewId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<crate::ui::mix::MixMode>,
    /// The detached views with their places (monitor by name).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<crate::ui::config::Placement>,
    /// The panel open (`ui::app::PanelKind` names that need nothing
    /// more: TRACKS, NOTES, MARKERS...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
    /// The Edit split under Record, and its share.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub split: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_share: Option<f32>,
}

/// The view slots (F5 to F8).
pub const SLOTS: u8 = 4;

/// Heights in range.
pub fn clamp(h: u16) -> u16 {
    h.clamp(MIN_H, MAX_H)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_up_and_down_from_any_height() {
        assert_eq!(Size::step(64, true), Size::Large);
        assert_eq!(Size::step(64, false), Size::Compact);
        assert_eq!(Size::step(80, false), Size::Medium);
        assert_eq!(Size::step(80, true), Size::Large);
        assert_eq!(Size::step(180, true), Size::Xl);
        assert_eq!(Size::step(32, false), Size::Compact);
        assert_eq!(Size::of(70), Size::Medium);
        assert_eq!(Size::of(150), Size::Xl);
        assert_eq!(Size::of(40), Size::Compact);
        for s in SIZES {
            assert_eq!(clamp(s.height()), s.height());
        }
    }
}
