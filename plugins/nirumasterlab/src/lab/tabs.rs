//! The app's tab row. Everyday work needs five pages: Start (the quick
//! start), Album, Timeline, Master and Deliver. The others (Advanced,
//! Tonal, Inserts, Disc, Report, Help) sit behind MORE, which swaps the
//! row for theirs; PRO shows every page in one row and is remembered.
//! Nothing is removed: the pages and their shortcuts (Ctrl+1 to Ctrl+9,
//! F1) are as in 0.13.
use crate::lab::widgets::{btn, clear_hits, find, Act};
use crate::lab::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};

pub const ID_TABS: u32 = 23;

const PAGE: u32 = 1;
const MORE: u32 = 2;
const BACK: u32 = 3;
const PRO: u32 = 4;

/// The everyday pages, in order.
pub const MAIN: [usize; 5] = [
    PAGE_START,
    PAGE_ALBUM,
    PAGE_TIMELINE,
    PAGE_MASTER,
    PAGE_DELIVER,
];
/// The pages under MORE.
pub const MORE_PAGES: [usize; 7] = [
    PAGE_READY,
    3, // Advanced
    PAGE_TONAL,
    PAGE_INSERTS,
    PAGE_DISC,
    PAGE_REPORT,
    PAGE_HELP,
];
/// Every page in Pro mode.
pub const ALL: [usize; 12] = [
    PAGE_START,
    PAGE_ALBUM,
    PAGE_TIMELINE,
    PAGE_MASTER,
    3,
    PAGE_TONAL,
    PAGE_INSERTS,
    PAGE_DELIVER,
    PAGE_DISC,
    PAGE_REPORT,
    PAGE_READY,
    PAGE_HELP,
];

/// The MORE row is open (also while a More page is shown).
static MORE_OPEN: AtomicBool = AtomicBool::new(false);

/// The tabs shown now and whether the row is the MORE row.
pub fn shown(page: usize, pro: bool) -> (Vec<usize>, bool) {
    if pro {
        return (ALL.to_vec(), false);
    }
    let page = crate::detail::tab_page(page);
    let more = MORE_OPEN.load(Ordering::Relaxed) || MORE_PAGES.contains(&page);
    if more {
        (MORE_PAGES.to_vec(), true)
    } else {
        (MAIN.to_vec(), false)
    }
}

fn name(k: usize) -> &'static str {
    match k {
        PAGE_START => "START",
        PAGE_READY => "READY",
        3 => "ADVANCED",
        PAGE_ALBUM => "ALBUM",
        PAGE_TIMELINE => "TIMELINE",
        PAGE_MASTER => "MASTER",
        PAGE_TONAL => "TONAL",
        PAGE_INSERTS => "INSERTS",
        PAGE_DELIVER => "DELIVER",
        PAGE_DISC => "DISC",
        PAGE_REPORT => "REPORT",
        _ => "HELP",
    }
}

pub fn look(shared: &Shared) -> u64 {
    let pro = prefs::get().pro;
    (page(shared) as u64) << 8
        | (MORE_OPEN.load(Ordering::Relaxed) as u64) << 4
        | pro as u64
        | 0x7ab0_0000
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_TABS);
    let pg = crate::detail::tab_page(page(shared));
    let pro = prefs::get().pro;
    let (tabs, more) = shown(pg, pro);
    let pro_w = 44.0;
    let lead_w = if pro { 0.0 } else { 62.0 };
    let avail = rect.w - pro_w - lead_w - 6.0;
    let size = if pro { 7.0 } else { 8.0 };
    let pad = if pro { 9.0 } else { 18.0 };
    let widths: Vec<f32> = tabs
        .iter()
        .map(|&k| c.text_width(Face::Sans, size, name(k), 0.7) + pad)
        .collect();
    let sum: f32 = widths.iter().sum::<f32>() + 2.0 * widths.len() as f32;
    let stretch = (avail / sum).max(0.5);
    let y = rect.y + 2.0;
    let mut x = rect.x;
    if more {
        btn(
            c,
            ID_TABS,
            R::new(x, y, 58.0, 24.0),
            pal,
            "< BACK",
            false,
            Act::Cmd(BACK),
            "Back to the everyday pages",
        );
        x += lead_w;
    }
    for (i, &k) in tabs.iter().enumerate() {
        let w = (widths[i] * stretch).floor();
        let r = R::new(x, y, w, 24.0);
        let help: &'static str = match k {
            PAGE_START => "Quick start: songs, style, release, master",
            PAGE_READY => "Ready to release: every check and its fix",
            _ => "",
        };
        tab(c, r, pal, name(k), k == pg, size);
        crate::lab::widgets::hit(ID_TABS, r, Act::Pick(PAGE, k), help);
        x += w + 2.0;
    }
    if !pro && !more {
        btn(
            c,
            ID_TABS,
            R::new(x, y, 58.0, 24.0),
            pal,
            "MORE >",
            false,
            Act::Cmd(MORE),
            "Advanced, Tonal, Inserts, Disc, Report, Help",
        );
    }
    btn(
        c,
        ID_TABS,
        R::new(rect.right() - pro_w, y, pro_w, 24.0),
        pal,
        "PRO",
        pro,
        Act::Cmd(PRO),
        "Pro mode: every page has its own tab",
    );
}

/// A tab: the kit's button with the page's name, lit when shown.
fn tab(c: &mut Canvas, r: R, pal: &Palette, label: &str, on: bool, size: f32) {
    niruaudio::gui::editor::button(c, r, pal, false, on);
    if on {
        c.circle(r.x + 7.0, r.cy(), 2.5, pal.led, 1.0);
    }
    c.text_spaced(
        Face::Sans,
        size,
        r.cx() + if on { 3.0 } else { 0.0 },
        r.y + r.h * 0.5 - size * 0.6,
        Align::Center,
        pal.text,
        0.95,
        label,
        0.7,
    );
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, shared: &Shared) -> bool {
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(ID_TABS, x, y) else {
        return false;
    };
    match act {
        Act::Pick(PAGE, k) => {
            if MAIN.contains(&k) {
                MORE_OPEN.store(false, Ordering::Relaxed);
            }
            set_page(shared, k);
        }
        Act::Cmd(MORE) => {
            MORE_OPEN.store(true, Ordering::Relaxed);
            // Show the first More page so the row and the page agree.
            set_page(shared, MORE_PAGES[1]);
        }
        Act::Cmd(BACK) => {
            MORE_OPEN.store(false, Ordering::Relaxed);
            set_page(shared, PAGE_MASTER);
        }
        Act::Cmd(PRO) => {
            prefs::update(|p| p.pro = !p.pro);
            MORE_OPEN.store(false, Ordering::Relaxed);
        }
        _ => return false,
    }
    if let Some(a) = app::app() {
        a.changed();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_a_tab_in_both_modes() {
        let (all, _) = shown(PAGE_ALBUM, true);
        for k in (0..PAGES.len()).map(crate::detail::tab_page) {
            assert!(all.contains(&k), "Pro misses page {k}");
            assert!(
                MAIN.contains(&k) || MORE_PAGES.contains(&k),
                "easy mode misses page {k}"
            );
        }
        let (main, more) = shown(PAGE_ALBUM, false);
        assert!(!more && main.contains(&PAGE_TIMELINE) && main.contains(&PAGE_DELIVER));
        // A More page opens the More row.
        let (row, more) = shown(PAGE_TONAL, false);
        assert!(more && row.contains(&PAGE_TONAL));
    }
}
