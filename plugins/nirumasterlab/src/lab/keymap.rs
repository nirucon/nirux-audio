//! The app's key map (0.15): every keyboard shortcut, the pages where it
//! works and what it does, in one table. `shortcut` in `lab/mod.rs`
//! dispatches them, the Help page lists them (`help::SHORTCUTS`, grouped
//! by task) and the tests check that no two actions share a key on the
//! same page and that every key here is on the Help page.
//!
//! Most keys work on every page. A few belong to one page: the codec keys
//! (C, Shift+C, X, Shift+X) work on the Deliver page, where the codec
//! panel is, so C compares the starred candidates everywhere else; the
//! Timeline and the Album page have their own editing keys (L on the
//! Timeline plays the selected range, Shift+L loops there).
use crate::lab::*;

/// Where a key works.
#[derive(Clone, Copy, Debug)]
pub enum Scope {
    /// Every page.
    All,
    /// Only these pages.
    Only(&'static [usize]),
    /// Every page but these.
    Except(&'static [usize]),
}

impl Scope {
    pub fn covers(self, page: usize) -> bool {
        match self {
            Scope::All => true,
            Scope::Only(p) => p.contains(&page),
            Scope::Except(p) => !p.contains(&page),
        }
    }
}

/// One key: its name as typed ("Shift+X"), where it works, what it does,
/// and the Help page's row that lists it (`help::SHORTCUTS`' key text).
#[derive(Clone, Copy, Debug)]
pub struct Binding {
    pub key: &'static str,
    pub scope: Scope,
    pub action: &'static str,
    pub row: &'static str,
}

const fn b(key: &'static str, scope: Scope, action: &'static str, row: &'static str) -> Binding {
    Binding {
        key,
        scope,
        action,
        row,
    }
}

const TL: &[usize] = &[PAGE_TIMELINE];
const AL: &[usize] = &[PAGE_ALBUM];
const AL_TL: &[usize] = &[PAGE_ALBUM, PAGE_TIMELINE];
const DELIVER: &[usize] = &[PAGE_DELIVER];
const ST: &[usize] = &[PAGE_START];
const AI: &[usize] = &[PAGE_AI];
use Scope::{All, Except, Only};

/// Every key.
pub const BINDINGS: &[Binding] = &[
    // Help and pages.
    b("F1", All, "help or the word under the mouse", "F1 or ?"),
    b("?", All, "help or the word under the mouse", "F1 or ?"),
    b("Escape", All, "close the MORE menu or the help", "Escape"),
    b("Ctrl+1", All, "page Start", "Ctrl+1"),
    b("Ctrl+2", All, "page Album", "Ctrl+2"),
    b("Ctrl+3", All, "page Timeline", "Ctrl+3"),
    b("Ctrl+4", All, "page Master", "Ctrl+4"),
    b("Ctrl+5", All, "page Ready", "Ctrl+5"),
    b("Ctrl+6", All, "page Deliver", "Ctrl+6"),
    b("Ctrl+7", All, "page Advanced", "Ctrl+7"),
    b("Ctrl+8", All, "page Tonal", "Ctrl+8"),
    b("Ctrl+9", All, "page Inserts", "Ctrl+9"),
    // Project and undo.
    b("Ctrl+Z", All, "undo", "Ctrl+Z / Ctrl+Y"),
    b("Ctrl+Y", All, "redo", "Ctrl+Z / Ctrl+Y"),
    b("Ctrl+Shift+Z", All, "redo", "Ctrl+Z / Ctrl+Y"),
    b("Ctrl+S", All, "save", "Ctrl+S"),
    b("Ctrl+O", All, "open a project", "Ctrl+O / Ctrl+N"),
    b("Ctrl+N", All, "new project", "Ctrl+O / Ctrl+N"),
    b("Ctrl+R", All, "render", "Ctrl+R"),
    // AI ASSIST (0.60).
    b("Ctrl+Alt+A", All, "AI ASSIST", "Ctrl+Alt+A"),
    b(
        "Ctrl+V",
        Only(AI),
        "paste the client's e-mail",
        "Ctrl+V (AI ASSIST)",
    ),
    b(
        "Ctrl+Enter",
        Only(AI),
        "send what will be sent",
        "Ctrl+Enter",
    ),
    b(
        "Ctrl+C",
        Only(AL_TL),
        "copy track settings",
        "Ctrl+C / Ctrl+V",
    ),
    b(
        "Ctrl+V",
        Only(AL_TL),
        "paste track settings",
        "Ctrl+C / Ctrl+V",
    ),
    // Play and compare.
    b("Space", All, "play or stop", "Space"),
    b("B", All, "before or after", "B"),
    b("Shift+B", All, "leave before/after", "Shift+B"),
    b("R", All, "the reference track", "R"),
    b("Shift+R", All, "the next reference", "Shift+R / Alt+R"),
    b("Alt+R", All, "the reference before", "Shift+R / Alt+R"),
    b("Home", All, "to the start", "Home"),
    // Listening.
    b("L", Except(TL), "loop on or off", "L"),
    b("Shift+L", All, "loop on or off", "L"),
    b("[", All, "the style before", "[ / ]"),
    b("]", All, "the style after", "[ / ]"),
    b("1", All, "Dynamic", "1 / 2 / 3"),
    b("2", All, "Balanced", "1 / 2 / 3"),
    b("3", All, "Loud", "1 / 2 / 3"),
    b("Alt+1", All, "variant 1", "Alt+1 ... Alt+4"),
    b("Alt+2", All, "variant 2", "Alt+1 ... Alt+4"),
    b("Alt+3", All, "variant 3", "Alt+1 ... Alt+4"),
    b("Alt+4", All, "variant 4", "Alt+1 ... Alt+4"),
    b("P", All, "listen through all styles", "P"),
    b("F", All, "star what plays", "F"),
    b("C", Except(DELIVER), "compare the starred", "C"),
    b("D", All, "hold: the delta", "Hold D"),
    b("O", All, "hold: the original", "Hold O"),
    // Codec listening (Deliver).
    b("C", Only(DELIVER), "the next codec", "C"),
    b("Shift+C", Only(DELIVER), "codec off", "Shift+C"),
    b("X", Only(DELIVER), "codec or master", "X"),
    b(
        "Shift+X",
        Only(DELIVER),
        "only what the codec changes",
        "Shift+X",
    ),
    // The five steps (0.60).
    b(
        "Alt+Right",
        Only(ST),
        "the next step",
        "Alt+Right / Alt+Left",
    ),
    b(
        "Alt+Left",
        Only(ST),
        "the step before",
        "Alt+Right / Alt+Left",
    ),
    b(
        "Page Down",
        Only(ST),
        "the next step",
        "Page Down / Page Up",
    ),
    b(
        "Page Up",
        Only(ST),
        "the step before",
        "Page Down / Page Up",
    ),
    b("Tab", Only(ST), "the next control", "Tab or Down"),
    b("Down", Only(ST), "the next control", "Tab or Down"),
    b(
        "Shift+Tab",
        Only(ST),
        "the control before",
        "Shift+Tab or Up",
    ),
    b("Up", Only(ST), "the control before", "Shift+Tab or Up"),
    b("Enter", Only(ST), "press the control", "Enter (Start)"),
    // Album.
    b("Up", Only(AL), "select the track above", "Up / Down"),
    b("Down", Only(AL), "select the track below", "Up / Down"),
    b("Enter", Only(AL), "play from the selected track", "Enter"),
    b("Delete", Only(AL), "remove the selected track", "Delete"),
    b("J", Only(AL_TL), "hear the join", "J"),
    // Timeline.
    b("End", Only(TL), "playhead to the end", "Home / End"),
    b("Left", Only(TL), "nudge left", "Left / Right"),
    b("Right", Only(TL), "nudge right", "Left / Right"),
    b("Shift+Left", Only(TL), "nudge left 1 s", "Left / Right"),
    b("Shift+Right", Only(TL), "nudge right 1 s", "Left / Right"),
    b("Up", Only(TL), "previous clip", "Up / Down"),
    b("Down", Only(TL), "next clip", "Up / Down"),
    b(
        "Delete",
        Only(TL),
        "delete the song start, else join the clip back",
        "Delete",
    ),
    b("S", Only(TL), "split", "S"),
    b("M", Only(TL), "CD index mark", "M"),
    b("Shift+M", Only(TL), "song start (track marker)", "Shift+M"),
    b("T", Only(TL), "track start", "T"),
    b("+", Only(TL), "zoom in", "+ / -"),
    b("=", Only(TL), "zoom in", "+ / -"),
    b("-", Only(TL), "zoom out", "+ / -"),
    b("0", Only(TL), "the whole album", "+ / -"),
    b("G", Only(TL), "snap", "G"),
    b("L", Only(TL), "play the selected range", "L"),
];

/// The keys that work on `page`.
pub fn on_page(page: usize) -> Vec<&'static Binding> {
    BINDINGS.iter().filter(|b| b.scope.covers(page)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_actions_share_a_key_on_a_page() {
        for (page, name) in PAGES.iter().enumerate() {
            let keys = on_page(page);
            for (i, a) in keys.iter().enumerate() {
                for b in &keys[i + 1..] {
                    assert!(
                        a.key != b.key,
                        "page {} ({}): {} is both {:?} and {:?}",
                        page,
                        name,
                        a.key,
                        a.action,
                        b.action
                    );
                }
            }
        }
    }

    #[test]
    fn every_key_is_on_the_help_page() {
        let rows: Vec<&str> = crate::lab::help::SHORTCUTS
            .iter()
            .flat_map(|g| g.1.iter().map(|r| r.0))
            .collect();
        for b in BINDINGS {
            assert!(
                rows.contains(&b.row),
                "{} ({}) is not listed",
                b.key,
                b.action
            );
        }
        // And the keyboard rows of the Help page are all real keys.
        for g in crate::lab::help::SHORTCUTS {
            if g.0.contains("MOUSE") || g.0 == "TEXT FIELDS" {
                continue;
            }
            for (row, _) in g.1.iter() {
                if row.starts_with("Drag") || row.starts_with("Drop") || row.starts_with("Click") {
                    continue;
                }
                assert!(
                    BINDINGS.iter().any(|b| b.row == *row),
                    "Help lists {row} in {} but no key does it",
                    g.0
                );
            }
        }
    }

    #[test]
    fn the_codec_keys_belong_to_the_deliver_page() {
        for k in ["C", "Shift+C", "X", "Shift+X"] {
            let on = |p: usize| on_page(p).iter().find(|b| b.key == k).map(|b| b.action);
            assert!(on(PAGE_DELIVER).is_some_and(|a| a.contains("codec")), "{k}");
            assert!(on(PAGE_MASTER).is_none_or(|a| !a.contains("codec")), "{k}");
        }
        // The hit codes of Between songs and the variant chips differ (they
        // share the Start page and the Assist panel).
        let chips = crate::lab::listen_view::CHIP..crate::lab::listen_view::CHIP + 64;
        assert!(!chips.contains(&crate::lab::between::BETWEEN));
    }
}
