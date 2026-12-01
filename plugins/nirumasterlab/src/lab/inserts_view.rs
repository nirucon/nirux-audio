//! The Inserts page: CLAP and VST3 plugins in slots before and after the
//! NIRUMASTERLAB chain (the album) and before each track's chain. Each
//! plugin runs in its own helper process (niruhost): a crash takes only
//! that plugin down. Album inserts play live; a track's inserts are
//! printed into the track when it is loaded (their editor's changes are
//! taken every few seconds). Latency is compensated in playback and in
//! renders, and the states are saved with the project.
use crate::lab::app::{app, App, Job};
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, hit, ink, mono, panel, txt, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::project::Insert;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

const SCAN: u32 = 1;
const RESCAN: u32 = 2;
const ADD_PRE: u32 = 3;
const ADD_POST: u32 = 4;
const ADD_TRACK: u32 = 5;
const PICK: u32 = 10;
// Slot actions: (where, index): where 0 album, 1 track.
const BYPASS: u32 = 20;
const EDIT: u32 = 21;
const UP: u32 = 22;
const DOWN: u32 = 23;
const REMOVE: u32 = 24;

static SCROLL: Mutex<usize> = Mutex::new(0);

fn slot_rows(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    pal: &Palette,
    list: &[(usize, Insert)],
    lat: &dyn Fn(usize) -> Option<u32>,
    base: usize,
) -> f32 {
    let id = crate::lab::views::ID_INSERTS;
    let mut y = y;
    if list.is_empty() {
        txt(c, x, y + 2.0, pal, 0.5, "Empty");
        return y + 20.0;
    }
    for (k, ins) in list {
        let name = fit(
            c,
            &format!("{}  {}", ins.name, ins.format.to_uppercase()),
            9.5,
            w - 300.0,
        );
        txt(
            c,
            x,
            y + 3.0,
            pal,
            if ins.bypass { 0.45 } else { 1.0 },
            &name,
        );
        if let Some(l) = lat(*k) {
            mono(
                c,
                x + w - 286.0,
                y + 4.0,
                Align::Right,
                pal,
                0.7,
                &format!("{l} smp"),
            );
        }
        let mut bx = x + w - 276.0;
        for (label, cmd, lit, help) in [
            (
                "BYPASS",
                BYPASS,
                ins.bypass,
                "Bypass (in time: the latency stays)",
            ),
            ("EDITOR", EDIT, false, "Open the plugin's own editor"),
            ("UP", UP, false, "Earlier in the chain"),
            ("DOWN", DOWN, false, "Later in the chain"),
            ("X", REMOVE, false, "Take the plugin out"),
        ] {
            let bw = if label.len() > 2 { 58.0 } else { 26.0 };
            btn(
                c,
                id,
                R::new(bx, y, bw, 20.0),
                pal,
                label,
                lit,
                Act::Pick(cmd, base + k),
                help,
            );
            bx += bw + 4.0;
        }
        y += 24.0;
    }
    y
}

pub fn draw(c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) {
    let id = crate::lab::views::ID_INSERTS;
    clear_hits(id);
    let Some(a) = app() else { return };
    let st = a.state();
    let lw = rect.w - 360.0;
    let x = rect.x + 10.0;
    let w = lw - 20.0;
    let p = &st.project;
    let lat_of = |key: String| -> Option<u32> {
        st.hosts
            .iter()
            .find(|(h, _)| *h == key)
            .map(|(_, r)| r.latency())
    };
    // The album chain.
    let pre: Vec<(usize, Insert)> = p
        .inserts
        .iter()
        .cloned()
        .enumerate()
        .filter(|(_, i)| !i.post)
        .collect();
    let post: Vec<(usize, Insert)> = p
        .inserts
        .iter()
        .cloned()
        .enumerate()
        .filter(|(_, i)| i.post)
        .collect();
    panel(
        c,
        R::new(rect.x, rect.y, lw, rect.h * 0.55),
        pal,
        "ALBUM CHAIN",
    );
    let mut y = rect.y + 22.0;
    caption(c, x, y, pal, "BEFORE NIRUMASTERLAB (EACH TRACK)");
    btn(
        c,
        id,
        R::new(x + w - 120.0, y - 4.0, 120.0, 20.0),
        pal,
        "ADD HERE",
        false,
        Act::Cmd(ADD_PRE),
        "Insert the plugin picked on the right",
    );
    y += 22.0;
    y = slot_rows(
        c,
        x,
        y,
        w,
        pal,
        &pre,
        &|k| lat_of(format!("album:{k}:A")),
        0,
    );
    y += 6.0;
    c.rect(R::new(x, y, w, 22.0), pal.accent, 0.15);
    c.text(
        Face::Sans,
        9.5,
        x + 8.0,
        y + 4.0,
        Align::Left,
        ink(pal),
        1.0,
        "NIRUMASTERLAB: track chain, macros, limiter",
    );
    y += 32.0;
    caption(c, x, y, pal, "AFTER NIRUMASTERLAB (THE ALBUM)");
    btn(
        c,
        id,
        R::new(x + w - 120.0, y - 4.0, 120.0, 20.0),
        pal,
        "ADD HERE",
        false,
        Act::Cmd(ADD_POST),
        "Insert the plugin picked on the right",
    );
    y += 22.0;
    let _ = slot_rows(
        c,
        x,
        y,
        w,
        pal,
        &post,
        &|k| lat_of(format!("album:{k}:A")),
        0,
    );
    // The selected track.
    let ty = rect.y + rect.h * 0.55 + 8.0;
    let sel = st.selected;
    panel(
        c,
        R::new(rect.x, ty, lw, rect.bottom() - ty),
        pal,
        &format!("TRACK {} (BEFORE ITS CHAIN, PRINTED WHEN LOADED)", sel + 1),
    );
    let tlist: Vec<(usize, Insert)> = p
        .tracks
        .get(sel)
        .map(|t| t.inserts.iter().cloned().enumerate().collect())
        .unwrap_or_default();
    btn(
        c,
        id,
        R::new(x + w - 120.0, ty + 18.0, 120.0, 20.0),
        pal,
        "ADD HERE",
        false,
        Act::Cmd(ADD_TRACK),
        "Insert the plugin picked on the right on this track",
    );
    let _ = slot_rows(
        c,
        x,
        ty + 44.0,
        w,
        pal,
        &tlist,
        &|k| lat_of(format!("track:{sel}:{k}")),
        1000,
    );
    let late = a.ctl.insert_late.load(Ordering::Relaxed);
    let dead = a.ctl.insert_dead.load(Ordering::Relaxed);
    if late > 0 || dead {
        let msg = if dead {
            "A plugin stopped (crashed): it plays dry; change the inserts to start it again"
                .to_string()
        } else {
            format!("{late} blocks were late in a plugin and played dry")
        };
        c.text(
            Face::Sans,
            9.0,
            x,
            rect.bottom() - 14.0,
            Align::Left,
            pal.warn,
            1.0,
            &msg,
        );
    }
    // The plugin list.
    let px = rect.right() - 350.0;
    panel(
        c,
        R::new(px, rect.y, 350.0, rect.h),
        pal,
        &format!(
            "PLUGINS ({} FOUND, {} BLOCKED)",
            st.plugins.len(),
            st.blocked.len()
        ),
    );
    btn(
        c,
        id,
        R::new(px + 8.0, rect.y + 18.0, 100.0, 20.0),
        pal,
        if st.scanning { "SCANNING" } else { "SCAN" },
        st.scanning,
        Act::Cmd(SCAN),
        "Find plugins in ~/.clap, ~/.vst3 and the system folders",
    );
    btn(
        c,
        id,
        R::new(px + 112.0, rect.y + 18.0, 100.0, 20.0),
        pal,
        "RESCAN ALL",
        false,
        Act::Cmd(RESCAN),
        "Scan everything again, the blocked files too",
    );
    let rows = ((rect.h - 70.0) / 16.0).max(1.0) as usize;
    let mut scroll = SCROLL.lock().map(|g| *g).unwrap_or(0);
    scroll = scroll.min(st.plugins.len().saturating_sub(rows));
    if st.plugins.is_empty() {
        txt(
            c,
            px + 10.0,
            rect.y + 50.0,
            pal,
            0.6,
            "SCAN finds CLAP and VST3 effects.",
        );
    }
    for (row, (k, d)) in st
        .plugins
        .iter()
        .enumerate()
        .skip(scroll)
        .take(rows)
        .enumerate()
    {
        let r = R::new(px + 6.0, rect.y + 46.0 + row as f32 * 16.0, 338.0, 15.0);
        if st.plugin_sel == Some(k) {
            c.rrect(r, 2.0, ink(pal), 0.15);
        }
        let label = fit(c, &d.name, 9.0, 220.0);
        c.text(
            Face::Sans,
            9.0,
            r.x + 4.0,
            r.y + 1.0,
            Align::Left,
            ink(pal),
            1.0,
            &label,
        );
        let fmt = match d.format {
            niruhost::Format::Clap => "CLAP",
            niruhost::Format::Vst3 => "VST3",
        };
        let vend = fit(c, &d.vendor, 8.0, 70.0);
        c.text(
            Face::Sans,
            8.0,
            r.right() - 40.0,
            r.y + 2.0,
            Align::Right,
            ink(pal),
            0.6,
            &vend,
        );
        mono(c, r.right() - 4.0, r.y + 1.0, Align::Right, pal, 0.7, fmt);
        hit(
            id,
            r,
            Act::Pick(PICK, k),
            "Pick this plugin, then ADD HERE in a chain",
        );
    }
}

fn picked(a: &App) -> Option<niruhost::PluginDesc> {
    let st = a.state();
    st.plugin_sel.and_then(|k| st.plugins.get(k).cloned())
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, _shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let id = crate::lab::views::ID_INSERTS;
    match ev {
        MouseEvent::Wheel { dy, .. } => {
            if let Ok(mut s) = SCROLL.lock() {
                *s = if dy > 0.0 {
                    s.saturating_sub(3)
                } else {
                    *s + 3
                };
            }
            a.changed();
            true
        }
        MouseEvent::Down { button: 1, .. } => {
            let Some((_, act, _)) = find(id, x, y) else {
                return false;
            };
            let sel = a.state().selected;
            match act {
                Act::Cmd(SCAN) => a.job(Job::ScanPlugins(false)),
                Act::Cmd(RESCAN) => a.job(Job::ScanPlugins(true)),
                Act::Cmd(c @ (ADD_PRE | ADD_POST | ADD_TRACK)) => match picked(a) {
                    Some(d) => {
                        let ins = nirumasterlab_core::inserts::insert_of(&d, c == ADD_POST);
                        if c == ADD_TRACK {
                            a.edit_inserts("Add track insert", |p| {
                                if let Some(t) = p.tracks.get_mut(sel) {
                                    t.inserts.push(ins);
                                }
                            });
                        } else {
                            a.edit_inserts("Add insert", |p| p.inserts.push(ins));
                        }
                    }
                    None => a.status("Pick a plugin in the list first (SCAN finds them)"),
                },
                Act::Pick(PICK, k) => a.state().plugin_sel = Some(k),
                Act::Pick(cmd, code) => {
                    let track = (code >= 1000).then_some(sel);
                    let k = code % 1000;
                    let with =
                        |p: &mut nirumasterlab_core::project::Project,
                         f: &dyn Fn(&mut Vec<Insert>)| match track {
                            Some(t) => {
                                if let Some(tr) = p.tracks.get_mut(t) {
                                    f(&mut tr.inserts)
                                }
                            }
                            None => f(&mut p.inserts),
                        };
                    match cmd {
                        BYPASS => {
                            a.edit_inserts("Bypass", |p| {
                                with(p, &|v| {
                                    if let Some(i) = v.get_mut(k) {
                                        i.bypass = !i.bypass;
                                    }
                                })
                            });
                        }
                        EDIT => a.job(Job::ShowEditor(track, k)),
                        UP | DOWN => {
                            a.edit_inserts("Move insert", |p| {
                                with(p, &|v| {
                                    let to = if cmd == UP {
                                        k.checked_sub(1)
                                    } else {
                                        Some(k + 1)
                                    };
                                    if let Some(to) = to.filter(|t| *t < v.len()) {
                                        v.swap(k, to);
                                    }
                                })
                            });
                        }
                        REMOVE => {
                            a.edit_inserts("Remove insert", |p| {
                                with(p, &|v| {
                                    if k < v.len() {
                                        v.remove(k);
                                    }
                                })
                            });
                            let key = match track {
                                Some(t) => format!("track:{t}:"),
                                None => "album:".into(),
                            };
                            if track.is_some() {
                                a.state().hosts.retain(|(h, _)| !h.starts_with(&key));
                            }
                        }
                        _ => return false,
                    }
                }
                _ => return false,
            }
            a.changed();
            true
        }
        _ => false,
    }
}
