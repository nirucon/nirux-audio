//! The app's tab row. The everyday pages are tabs in the order of the
//! work: Start (the quick start), Album, Timeline, Master, Ready and
//! Deliver. The others (Advanced, Tonal, Inserts, Disc, Report, Help) sit
//! in the MORE menu, which drops down under the row (over the summary
//! bar) without replacing the tabs; PRO shows every page in one row and
//! is remembered. Ctrl+1 to Ctrl+9 follow `ORDER`, the order on screen
//! (the tabs, then the menu), in both modes.
use crate::lab::widgets::{btn, clear_hits, find, Act};
use crate::lab::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};

pub const ID_TABS: u32 = 23;

const PAGE: u32 = 1;
const MORE: u32 = 2;
const PRO: u32 = 4;
/// A page in the MORE menu (its hits live on the summary bar's display).
pub const MENU_PAGE: u32 = 77;

/// Every page in the order shown: the tabs, then the MORE menu. Pro mode
/// shows them all in this order; Ctrl+1..9 go to the first nine.
pub const ORDER: [usize; 13] = [
    PAGE_START,
    PAGE_ALBUM,
    PAGE_TIMELINE,
    PAGE_MASTER,
    PAGE_READY,
    PAGE_DELIVER,
    PAGE_ADVANCED,
    PAGE_TONAL,
    PAGE_INSERTS,
    PAGE_DISC,
    PAGE_REPORT,
    PAGE_AI,
    PAGE_HELP,
];
/// How many of `ORDER` are tabs in the everyday row.
pub const MAIN_LEN: usize = 6;
/// The everyday pages, in order.
pub const MAIN: [usize; MAIN_LEN] = [ORDER[0], ORDER[1], ORDER[2], ORDER[3], ORDER[4], ORDER[5]];
/// The pages in the MORE menu, in order.
pub const MORE_PAGES: [usize; 7] = [
    ORDER[6], ORDER[7], ORDER[8], ORDER[9], ORDER[10], ORDER[11], ORDER[12],
];

/// The MORE menu is open.
static MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub fn menu_open() -> bool {
    MENU_OPEN.load(Ordering::Relaxed)
}

/// Open the MORE menu (the pictures).
pub fn open_menu() {
    MENU_OPEN.store(true, Ordering::Relaxed);
}

pub fn close_menu() -> bool {
    let was = MENU_OPEN.swap(false, Ordering::Relaxed);
    if was {
        if let Some(a) = app::app() {
            a.changed();
        }
    }
    was
}

/// The page Ctrl+`n` goes to (n from 1): the n-th page on screen.
pub fn page_for_ctrl(n: usize) -> Option<usize> {
    (1..=9).contains(&n).then(|| ORDER[n - 1])
}

/// The tabs shown in the row now (the MORE menu holds the rest).
pub fn shown(pro: bool) -> Vec<usize> {
    if pro {
        ORDER.to_vec()
    } else {
        MAIN.to_vec()
    }
}

pub fn name(k: usize) -> &'static str {
    match k {
        PAGE_START => "START",
        PAGE_READY => "READY",
        PAGE_ADVANCED => "ADVANCED",
        PAGE_ALBUM => "ALBUM",
        PAGE_TIMELINE => "TIMELINE",
        PAGE_MASTER => "MASTER",
        PAGE_TONAL => "TONAL",
        PAGE_INSERTS => "INSERTS",
        PAGE_DELIVER => "DELIVER",
        PAGE_DISC => "DISC",
        PAGE_REPORT => "REPORT",
        PAGE_AI => "AI ASSIST",
        _ => "HELP",
    }
}

/// A page's hover line.
fn help(k: usize) -> &'static str {
    match k {
        PAGE_START => "Quick start: songs, style, release, master (Ctrl+1)",
        PAGE_ALBUM => "The songs, their order, gaps and per-song settings (Ctrl+2)",
        PAGE_TIMELINE => "The whole album on a timeline: edits, fades, CD marks (Ctrl+3)",
        PAGE_MASTER => "The sound: meters, style, macros, listening (Ctrl+4)",
        PAGE_READY => "Ready to release: every check and its fix (Ctrl+5)",
        PAGE_DELIVER => "What gets made and where: files, CD, vinyl, tape (Ctrl+6)",
        PAGE_ADVANCED => "Every setting of the master chain (Ctrl+7)",
        PAGE_TONAL => "Tonal balance against the style's curve (Ctrl+8)",
        PAGE_INSERTS => "Your own plugins before or after the master (Ctrl+9)",
        PAGE_DISC => "Read, check and burn a CD image (DDP)",
        PAGE_REPORT => "What the last render made and measured",
        PAGE_AI => "Optional AI help: client briefs, feedback, explanations, replies (Ctrl+Alt+A)",
        _ => "How to master an album, words explained, every key (F1)",
    }
}

pub fn look(shared: &Shared) -> u64 {
    let pro = prefs::get().pro;
    (page(shared) as u64) << 8 | (menu_open() as u64) << 4 | pro as u64 | 0x7ab0_0000
}

/// Where the MORE button sits in the row (for the menu under it).
fn more_rect(rect: R) -> R {
    R::new(rect.right() - 44.0 - 6.0 - 96.0, rect.y + 2.0, 96.0, 24.0)
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_TABS);
    let pg = crate::detail::tab_page(page(shared));
    let pro = prefs::get().pro;
    let tabs = shown(pro);
    let pro_w = 44.0;
    let more_w = if pro { 0.0 } else { 102.0 };
    let avail = rect.w - pro_w - more_w - 6.0;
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
    for (i, &k) in tabs.iter().enumerate() {
        let w = (widths[i] * stretch).floor();
        let r = R::new(x, y, w, 24.0);
        tab(c, r, pal, name(k), k == pg, size);
        crate::lab::widgets::hit(ID_TABS, r, Act::Pick(PAGE, k), help(k));
        x += w + 2.0;
    }
    if !pro {
        // MORE: the menu's pages; one of them shown names it here.
        let on_more = MORE_PAGES.contains(&pg);
        let label = if on_more {
            format!("{} v", name(pg))
        } else if menu_open() {
            "MORE ^".to_string()
        } else {
            "MORE v".to_string()
        };
        btn(
            c,
            ID_TABS,
            more_rect(rect),
            pal,
            &label,
            on_more || menu_open(),
            Act::Cmd(MORE),
            "More pages: Advanced, Tonal, Inserts, Disc, Report, Help",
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

/// The MORE menu, drawn over the summary bar under the tab row: one
/// button per page, starting under the MORE button.
pub fn draw_menu(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let id = crate::lab::summary::ID_SUMMARY;
    clear_hits(id);
    let pg = crate::detail::tab_page(page(shared));
    let bw = 92.0;
    let n = MORE_PAGES.len() as f32;
    let need = n * (bw + 4.0) + 8.0;
    let tabs = crate::lab::frame(rect.w + 32.0, 0.0).tabs;
    let x0 = more_rect(tabs).x.min(rect.right() - need).max(rect.x);
    let back = R::new(x0, rect.y, need, rect.h);
    c.rrect(back, 4.0, Rgb::BLACK, 0.55);
    c.rrect(R::new(back.x, back.y, back.w, 2.0), 1.0, pal.accent, 0.9);
    c.text(
        Face::Sans,
        8.5,
        x0 - 8.0,
        rect.cy() - 5.0,
        Align::Right,
        pal.lcd_on,
        0.7,
        "More pages (Escape closes)",
    );
    for (i, &k) in MORE_PAGES.iter().enumerate() {
        let r = R::new(
            x0 + 4.0 + i as f32 * (bw + 4.0),
            rect.y + 2.0,
            bw,
            rect.h - 4.0,
        );
        btn(
            c,
            id,
            r,
            pal,
            name(k),
            k == pg,
            Act::Pick(MENU_PAGE, k),
            help(k),
        );
    }
}

/// A click on the open menu.
pub fn menu_mouse(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let MouseEvent::Down { button: 1, .. } = ev else {
        return true;
    };
    if let Some((_, Act::Pick(MENU_PAGE, k), _)) = find(crate::lab::summary::ID_SUMMARY, x, y) {
        set_page(shared, k);
    }
    close_menu();
    if let Some(a) = app::app() {
        a.changed();
    }
    true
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
            MENU_OPEN.store(false, Ordering::Relaxed);
            set_page(shared, k);
        }
        Act::Cmd(MORE) => {
            MENU_OPEN.store(!menu_open(), Ordering::Relaxed);
        }
        Act::Cmd(PRO) => {
            prefs::update(|p| p.pro = !p.pro);
            MENU_OPEN.store(false, Ordering::Relaxed);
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
        let all = shown(true);
        // Bands and Output are Advanced's sub-pages: its tab is lit there.
        for k in (0..PAGES.len()).map(crate::detail::tab_page) {
            assert!(all.contains(&k), "Pro misses page {k}");
            assert!(
                MAIN.contains(&k) || MORE_PAGES.contains(&k),
                "easy mode misses page {k}"
            );
            assert_eq!(ORDER.iter().filter(|&&p| p == k).count(), 1, "page {k}");
        }
        // Bands and Output (0.15) are reached from Advanced's own row,
        // shown on all three pages, and keep the Advanced tab lit.
        for k in [PAGE_BANDS, PAGE_OUTPUT] {
            assert_eq!(crate::detail::tab_page(k), PAGE_ADVANCED);
            assert!(crate::detail::APP_SUBPAGES.contains(&k));
        }
        let (wd, pages, _) = crate::lab::widgets_for(1280.0, 800.0);
        for k in crate::detail::APP_SUBPAGES {
            assert!(
                wd.iter().zip(&pages).any(|(w, &p)| p as usize == k
                    && matches!(w, niruaudio::gui::editor::Widget::Display { id, .. }
                        if *id == crate::detail::ID_SUBTABS)),
                "page {k} has the Advanced row"
            );
        }
        let main = shown(false);
        assert_eq!(main, MAIN.to_vec());
        // Ready is an everyday tab, between Master and Deliver.
        let pos = |k: usize| main.iter().position(|&p| p == k).unwrap();
        assert!(pos(PAGE_MASTER) < pos(PAGE_READY) && pos(PAGE_READY) < pos(PAGE_DELIVER));
        assert_eq!(main[0], PAGE_START);
        // The row is the same in both modes, Pro adds the menu's pages.
        assert_eq!(&all[..MAIN_LEN], &MAIN[..]);
        assert_eq!(&all[MAIN_LEN..], &MORE_PAGES[..]);
    }

    #[test]
    fn ctrl_numbers_follow_the_visible_order() {
        let want = [
            (1, PAGE_START),
            (2, PAGE_ALBUM),
            (3, PAGE_TIMELINE),
            (4, PAGE_MASTER),
            (5, PAGE_READY),
            (6, PAGE_DELIVER),
            (7, PAGE_ADVANCED),
            (8, PAGE_TONAL),
            (9, PAGE_INSERTS),
        ];
        for (n, k) in want {
            assert_eq!(page_for_ctrl(n), Some(k), "Ctrl+{n}");
            // The tab's hover line names its key.
            assert!(help(k).contains(&format!("Ctrl+{n}")), "{}", name(k));
            assert_eq!(ORDER[n - 1], k);
        }
        assert_eq!(page_for_ctrl(0), None);
        assert_eq!(page_for_ctrl(10), None);
        // The Help page lists the same keys.
        let keys = crate::lab::help::page_keys();
        for (n, k) in want {
            assert!(
                keys.iter().any(|(key, what)| key == &format!("Ctrl+{n}")
                    && what.to_uppercase().contains(name(k))),
                "Help misses Ctrl+{n}"
            );
        }
    }

    #[test]
    fn the_more_menu_opens_and_closes_without_changing_the_row() {
        MENU_OPEN.store(true, Ordering::Relaxed);
        assert_eq!(shown(false), MAIN.to_vec());
        assert!(close_menu());
        assert!(!close_menu());
        assert!(!menu_open());
    }
}
