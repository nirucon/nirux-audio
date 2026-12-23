//! The take tools in the UI (1.4.1): the TAKES submenu of the clip menu
//! (play, stars, colour per take; SUGGEST A COMP, TAKES TO TRACKS,
//! DELETE UNUSED TAKES), the stars and colours on the comp lanes, the
//! rating keys and the confirm menu for deleting the takes' files.
use super::clipmenu::ClipAct;
use super::menu::{swatches, Menu, Row};
use super::view::{Action, Ctx};
use crate::ipc::ToEngine;
use crate::model::{Clip, ClipData};
use crate::ops::Op;
use crate::taketools::{self as tt, MediaReport};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Rgb;
use std::cell::RefCell;

thread_local! {
    /// The engine's answer about the files of deleted takes, until a
    /// view opens the confirm menu for it.
    static PENDING: RefCell<Option<MediaReport>> = const { RefCell::new(None) };
}

/// The engine's answer arrived (`FromEngine::MediaUnused`).
pub fn set_pending(r: MediaReport) {
    PENDING.with(|p| *p.borrow_mut() = Some(r));
}

/// The answer waiting for its confirm menu.
pub fn take_pending() -> Option<MediaReport> {
    PENDING.with(|p| p.borrow_mut().take())
}

// 1.5.0 left: the confirm in views without a clip menu (Mix, Live).
/// The confirm menu for the files of deleted takes in a view that has no
/// clip menu of its own (Mix, Live; 1.5.0): it opens when the engine's
/// answer arrives while that view is the one drawn, takes the mouse and
/// the keys while open, and does what Record's and Edit's do.
#[derive(Default)]
pub struct MediaConfirm {
    pub menu: Option<Menu<ClipAct>>,
}

impl MediaConfirm {
    /// Open it in the middle of `bounds` when an answer waits.
    pub fn poll(&mut self, bounds: R) {
        if let Some(rep) = take_pending() {
            self.menu = Some(media_menu(&rep, bounds));
        }
    }

    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn draw(&self, c: &mut Canvas, pal: &niruaudio::gui::theme::Palette) {
        if let Some(m) = &self.menu {
            m.draw(c, pal);
        }
    }

    /// The mouse while it is open (true: taken).
    pub fn mouse(&mut self, m: &super::view::Mouse, out: &mut Vec<Action>) -> bool {
        use super::view::MouseEv;
        let Some(mut menu) = self.menu.take() else {
            return false;
        };
        match m.ev {
            MouseEv::Down { .. } => {
                let o = menu.click(m.x, m.y);
                self.out(menu, o, out);
            }
            MouseEv::Move => {
                if menu.hover_at(m.x, m.y) {
                    out.push(Action::Redraw);
                }
                self.menu = Some(menu);
            }
            _ => self.menu = Some(menu),
        }
        true
    }

    /// A key while it is open (true: taken).
    pub fn key(&mut self, k: &niruaudio::gui::keys::KeyEvent, out: &mut Vec<Action>) -> bool {
        let Some(mut menu) = self.menu.take() else {
            return false;
        };
        let o = menu.key(k);
        self.out(menu, o, out);
        true
    }

    fn out(&mut self, menu: Menu<ClipAct>, o: super::menu::Out<ClipAct>, out: &mut Vec<Action>) {
        use super::menu::Out;
        match o {
            Out::Keep => self.menu = Some(menu),
            Out::Close => out.push(Action::Say("the files stay".into())),
            Out::Pick(ClipAct::DeleteMedia {
                files,
                undo,
                versions,
            }) => out.push(Action::Send(ToEngine::DeleteMedia {
                files,
                undo,
                versions,
            })),
            Out::Pick(_) => out.push(Action::Say("the files stay".into())),
        }
        out.push(Action::Redraw);
    }
}

fn files(n: usize) -> String {
    format!("{n} {}", if n == 1 { "FILE" } else { "FILES" })
}

/// The confirm menu for deleting the files of deleted takes, in the
/// middle of `bounds`. Each choice includes the ones above it.
pub fn media_menu(r: &MediaReport, bounds: R) -> Menu<ClipAct> {
    let mut v: Vec<Row<ClipAct>> = Vec::new();
    let all = |l: &[&[(String, u64)]]| -> Vec<String> {
        l.iter()
            .flat_map(|x| x.iter().map(|f| f.0.clone()))
            .collect()
    };
    if !r.free.is_empty() {
        v.push(Row::item(
            format!(
                "DELETE {} ({}), FORGETS NOTHING",
                files(r.free.len()),
                tt::size_text(tt::bytes(&r.free))
            ),
            ClipAct::DeleteMedia {
                files: all(&[&r.free]),
                undo: false,
                versions: false,
            },
        ));
    }
    if !r.undo.is_empty() {
        let n = r.free.len() + r.undo.len();
        let b = tt::bytes(&r.free) + tt::bytes(&r.undo);
        v.push(Row::item(
            format!(
                "DELETE {} ({}), FORGET {} UNDO {}",
                files(n),
                tt::size_text(b),
                r.undo_steps,
                if r.undo_steps == 1 { "STEP" } else { "STEPS" }
            ),
            ClipAct::DeleteMedia {
                files: all(&[&r.free, &r.undo]),
                undo: true,
                versions: false,
            },
        ));
    }
    if !r.versions.is_empty() {
        let n = r.free.len() + r.undo.len() + r.versions.len();
        let b = tt::bytes(&r.free) + tt::bytes(&r.undo) + tt::bytes(&r.versions);
        v.push(Row::item(
            format!(
                "DELETE {} ({}), FORGET {}{} {}",
                files(n),
                tt::size_text(b),
                if r.undo_steps > 0 {
                    format!("{} UNDO + ", r.undo_steps)
                } else {
                    String::new()
                },
                r.version_files,
                if r.version_files == 1 {
                    "AUTOSAVE"
                } else {
                    "AUTOSAVES"
                }
            ),
            ClipAct::DeleteMedia {
                files: all(&[&r.free, &r.undo, &r.versions]),
                undo: true,
                versions: true,
            },
        ));
    }
    v.push(Row::Sep);
    v.push(Row::item("KEEP THE FILES", ClipAct::KeepMedia));
    v.push(Row::Sep);
    v.push(Row::off("DELETED FILES CANNOT BE BROUGHT BACK"));
    if !r.undo.is_empty() {
        v.push(Row::off("UNDO STEPS THAT USE THEM GO (IT SAVES FIRST)"));
    }
    if !r.versions.is_empty() {
        v.push(Row::off("AUTOSAVE VERSIONS THAT USE THEM GO"));
    }
    if !r.saved.is_empty() {
        v.push(Row::off(format!(
            "KEPT: {} ({}) IN {} SAVED {}",
            files(r.saved.len()),
            tt::size_text(tt::bytes(&r.saved)),
            r.saved_files,
            if r.saved_files == 1 {
                "VERSION"
            } else {
                "VERSIONS"
            }
        )));
        v.push(Row::off(
            "VERSIONS YOU SAVED (CTRL+S) ARE NEVER DELETED HERE",
        ));
    }
    let mut m = Menu::titled("FILES OF THE DELETED TAKES", v, 0.0, 0.0, bounds);
    m.at.x = (bounds.cx() - m.at.w * 0.5).max(bounds.x + 2.0).floor();
    m.at.y = (bounds.cy() - m.at.h * 0.5).max(bounds.y + 2.0).floor();
    m
}

/// The TAKES submenu of a clip with more than one take.
pub fn rows(clip: &Clip, key: &str) -> Vec<Row<ClipAct>> {
    let mut v: Vec<Row<ClipAct>> = Vec::new();
    for k in 0..clip.takes() {
        let i = tt::info(clip, k);
        let plays = clip.comp.is_empty() && k == clip.take;
        let in_comp = !clip.comp.is_empty() && clip.comp.iter().any(|x| x.1 == k);
        let mut label = tt::label(clip, k);
        if plays {
            label.push_str("  (PLAYS)");
        } else if in_comp {
            label.push_str("  (IN COMP)");
        }
        let mut sub = vec![
            Row::item(format!("PLAY TAKE {}", k + 1), ClipAct::Take(k)).ticked(plays),
            Row::chips(
                "STARS",
                ["OFF", "1", "2", "3", "4", "5"]
                    .iter()
                    .enumerate()
                    .map(|(s, n)| (n.to_string(), ClipAct::TakeStars(k, s as u8)))
                    .collect(),
                Some(i.stars.min(5) as usize),
            ),
            swatches(i.color, move |c| ClipAct::TakeColor(k, c)),
            Row::when("NO COLOUR", i.color.is_some(), ClipAct::TakeColor(k, 255)),
        ];
        if !i.clips.is_empty() {
            sub.push(Row::off(format!(
                "INPUT CLIPPED {} {}",
                i.clips.len(),
                if i.clips.len() == 1 { "TIME" } else { "TIMES" }
            )));
        }
        v.push(Row::sub(label, sub));
    }
    v.push(Row::Sep);
    v.push(Row::item("COMP LANES", ClipAct::CompLanes).key(key));
    if !clip.is_midi() {
        v.push(Row::item(
            "SUGGEST A COMP...",
            ClipAct::Tool(super::cliptools::ToolAct::Open(
                super::cliptools::Tool::BestTake,
            )),
        ));
    }
    v.push(Row::item("TAKES TO TRACKS", ClipAct::TakesToTracks));
    v.push(Row::item("DELETE UNUSED TAKES", ClipAct::DropTakes));
    v.push(Row::item(
        "DELETE UNUSED TAKES IN ALL CLIPS",
        ClipAct::DropTakesAll,
    ));
    v
}

/// Change take `k`'s info of clip `id` (one undo step).
pub fn set_info(
    id: u32,
    k: usize,
    ctx: &Ctx,
    out: &mut Vec<Action>,
    f: impl FnOnce(&mut crate::model::TakeInfo),
) {
    let Some((_, c)) = ctx.project.find_clip(id) else {
        return;
    };
    let mut n = (**c).clone();
    tt::set_info(&mut n, k, f);
    if n != **c {
        out.push(Action::Op(Op::SetClip { clip: n }));
    }
}

/// Stars for take `k` of clip `id`, said on the status line.
pub fn rate(id: u32, k: usize, stars: u8, ctx: &Ctx, out: &mut Vec<Action>) {
    set_info(id, k, ctx, out, |i| i.stars = stars.min(5));
    out.push(Action::Say(if stars == 0 {
        format!("take {}: no stars", k + 1)
    } else {
        format!("take {}: {}", k + 1, "*".repeat(stars.min(5) as usize))
    }));
}

/// DELETE UNUSED TAKES of these clips: one undo step, then the engine is
/// asked which of their files may go (the confirm menu follows).
pub fn drop_takes(ids: &[u32], ctx: &Ctx, out: &mut Vec<Action>) {
    let mut ops = Vec::new();
    let mut gone: Vec<String> = Vec::new();
    for id in ids {
        let Some((_, c)) = ctx.project.find_clip(*id) else {
            continue;
        };
        if c.takes() <= tt::used_takes(c).len() {
            continue;
        }
        let (n, files) = tt::drop_unused(c);
        gone.extend(files);
        ops.push(Op::SetClip { clip: n });
    }
    if ops.is_empty() {
        out.push(Action::Say("no unused takes".into()));
        return;
    }
    let n = ops.len();
    out.push(Action::Op(if n == 1 {
        ops.pop().unwrap()
    } else {
        Op::Batch { ops }
    }));
    // Files another clip still plays are not even asked about.
    gone.sort();
    gone.dedup();
    out.push(Action::Say(format!(
        "unused takes deleted in {n} {} (Ctrl+Z brings them back)",
        if n == 1 { "clip" } else { "clips" }
    )));
    if !gone.is_empty() {
        out.push(Action::Send(ToEngine::MediaUnused { files: gone }));
    }
}

/// Every clip of the project with unused takes.
pub fn all_with_unused(ctx: &Ctx) -> Vec<u32> {
    ctx.project
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .filter(|c| c.takes() > tt::used_takes(c).len())
        .map(|c| c.id)
        .collect()
}

/// The left of a comp lane: a stripe in the take's colour, "T2" and its
/// stars.
pub fn draw_lane_label(c: &mut Canvas, lr: R, clip: &Clip, k: usize, light: bool) {
    let i = tt::info(clip, k);
    if let Some(col) = i.color {
        let rgb = super::edit::PALETTE[col as usize % super::edit::PALETTE.len()].1;
        c.rect(R::new(lr.x, lr.y + 1.0, 3.0, lr.h - 2.0), rgb, 0.95);
        c.rect(lr, rgb, 0.10);
    }
    let lh = lr.h;
    let name = format!("T{}", k + 1);
    let rad = (lh * 0.32).clamp(2.5, 4.5);
    let n = i.stars.min(5) as f32;
    // A plate under the label so it reads over the sound.
    let mut w = c.text_width(Face::Mono, 8.0, &name, 0.0) + 8.0;
    if n > 0.0 {
        w += 3.0 + n * (rad * 2.0 + 1.5);
    }
    if !i.clips.is_empty() {
        w += c.text_width(Face::Mono, 7.5, "CLIP", 0.0) + 5.0;
    }
    let ph = (lh - 2.0).min(12.0);
    c.rrect(
        R::new(lr.x + 4.0, lr.cy() - ph * 0.5, w, ph),
        2.0,
        Rgb::BLACK,
        0.82,
    );
    c.text(
        Face::Mono,
        8.0,
        lr.x + 7.0,
        lr.y + (lh - 9.0) * 0.5,
        Align::Left,
        Rgb::WHITE,
        0.85,
        &name,
    );
    let star = if light {
        Rgb(196, 130, 30)
    } else {
        Rgb(244, 196, 84)
    };
    let mut x = lr.x + 7.0 + c.text_width(Face::Mono, 8.0, &name, 0.0) + 3.0;
    let cy = lr.cy();
    for _ in 0..i.stars.min(5) {
        star_shape(c, x + rad, cy, rad, star);
        x += rad * 2.0 + 1.5;
    }
    if !i.clips.is_empty() {
        c.text(
            Face::Mono,
            7.5,
            x + 3.0,
            lr.y + (lh - 9.0) * 0.5,
            Align::Left,
            Rgb(230, 80, 70),
            0.95,
            "CLIP",
        );
    }
}

/// A five-pointed star.
fn star_shape(c: &mut Canvas, cx: f32, cy: f32, r: f32, col: Rgb) {
    let pts: Vec<(f32, f32)> = (0..10)
        .map(|j| {
            let a = -std::f32::consts::FRAC_PI_2 + j as f32 * std::f32::consts::PI / 5.0;
            let rr = if j % 2 == 0 { r } else { r * 0.45 };
            (cx + rr * a.cos(), cy + rr * a.sin())
        })
        .collect();
    c.polygon(&pts, col, 0.95);
}

/// The clip a TAKES TO TRACKS pick works on: audio or MIDI with takes.
pub fn takes_to_tracks(id: u32, ctx: &Ctx, out: &mut Vec<Action>) {
    let Some((t, c)) = ctx.project.find_clip(id) else {
        return;
    };
    if c.takes() < 2 {
        out.push(Action::Say("the clip has one take".into()));
        return;
    }
    let kind = if matches!(c.data, ClipData::Midi { .. }) {
        "MIDI"
    } else {
        "audio"
    };
    out.push(Action::Op(Op::TakesToTracks {
        clip: id,
        states: Vec::new(),
    }));
    out.push(Action::Say(format!(
        "{} {kind} takes of {} on tracks of their own (Ctrl+Z undoes)",
        c.takes(),
        t.name
    )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::clipmenu::act;
    use crate::ui::edit_tests::{demo, tmpdir, AUDIO};

    fn sends(out: &[Action]) -> Vec<&ToEngine> {
        out.iter()
            .filter_map(|a| match a {
                Action::Send(m) => Some(m),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn stars_colours_and_the_takes_menu() {
        let d = tmpdir("taketools-menu");
        let mut fx = demo(&d);
        let mut out = Vec::new();
        act(&ClipAct::TakeStars(1, 3), AUDIO, &fx.ctx(), &mut out);
        act(&ClipAct::TakeColor(1, 4), AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out[..1]);
        let mut out2 = Vec::new();
        act(&ClipAct::TakeColor(1, 4), AUDIO, &fx.ctx(), &mut out2);
        fx.apply(&out2);
        let c = fx.clip(AUDIO);
        assert_eq!(tt::info(&c, 1).stars, 3);
        assert_eq!(tt::info(&c, 1).color, Some(4));
        let rows = rows(&c, "Alt+T");
        let labels: Vec<String> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Sub { label, .. } => Some(label.clone()),
                Row::Item { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(labels[0], "TAKE 1  (PLAYS)");
        assert_eq!(labels[1], "TAKE 2  ***");
        for l in [
            "COMP LANES",
            "SUGGEST A COMP...",
            "TAKES TO TRACKS",
            "DELETE UNUSED TAKES",
            "DELETE UNUSED TAKES IN ALL CLIPS",
        ] {
            assert!(labels.iter().any(|x| x == l), "{l} in {labels:?}");
        }
        // No colour again; 0 stars: the clip is plain.
        let mut out = Vec::new();
        act(&ClipAct::TakeColor(1, 255), AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out);
        let mut out = Vec::new();
        act(&ClipAct::TakeStars(1, 0), AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out);
        assert!(fx.clip(AUDIO).x.is_plain());
        // Takes to tracks: one Op.
        let mut out = Vec::new();
        act(&ClipAct::TakesToTracks, AUDIO, &fx.ctx(), &mut out);
        let n = fx.p.tracks.len();
        fx.apply(&out);
        assert_eq!(fx.p.tracks.len(), n + 2);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn deleting_takes_asks_about_files_only_nothing_else_plays() {
        let d = tmpdir("taketools-drop");
        let mut fx = demo(&d);
        // Both takes share one file: no question about files.
        let mut out = Vec::new();
        act(&ClipAct::DropTakes, AUDIO, &fx.ctx(), &mut out);
        assert!(sends(&out).is_empty());
        // A take of its own file: the engine is asked about it.
        let mut fx2 = demo(&d);
        let mut c = fx2.clip(AUDIO);
        if let ClipData::Audio { takes, .. } = &mut c.data {
            takes[1].file = "media/voice-002.wav".into();
        }
        tt::set_info(&mut c, 0, |i| i.stars = 2);
        fx2.apply(&[Action::Op(Op::SetClip { clip: c })]);
        let mut out = Vec::new();
        act(&ClipAct::DropTakesAll, AUDIO, &fx2.ctx(), &mut out);
        assert_eq!(
            sends(&out),
            vec![&ToEngine::MediaUnused {
                files: vec!["media/voice-002.wav".into()]
            }]
        );
        fx2.apply(&out);
        assert_eq!(tt::info(&fx2.clip(AUDIO), 0).stars, 2, "the stars stay");
        fx.apply(&out);
        // The confirm menu: each choice says what it deletes.
        let r = MediaReport {
            free: vec![("media/a.wav".into(), 2_500_000)],
            undo: vec![("media/b.wav".into(), 1_000_000)],
            undo_steps: 3,
            versions: vec![("media/c.wav".into(), 500_000)],
            version_files: 2,
            saved: vec![("media/g.wav".into(), 700_000)],
            saved_files: 1,
        };
        let m = media_menu(&r, R::new(0.0, 0.0, 1280.0, 720.0));
        let items: Vec<(String, ClipAct)> = m
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Item {
                    label,
                    act: Some(a),
                    ..
                } => Some((label.clone(), a.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(items[0].0, "DELETE 1 FILE (2.5 MB), FORGETS NOTHING");
        assert_eq!(items[1].0, "DELETE 2 FILES (3.5 MB), FORGET 3 UNDO STEPS");
        assert_eq!(
            items[2].0,
            "DELETE 3 FILES (4.0 MB), FORGET 3 UNDO + 2 AUTOSAVES"
        );
        assert_eq!(items[3].1, ClipAct::KeepMedia);
        // The file a saved version keeps is in no choice, only said.
        assert!(items.iter().all(|(_, a)| match a {
            ClipAct::DeleteMedia { files, .. } => !files.iter().any(|f| f.contains("g.wav")),
            _ => true,
        }));
        let offs: Vec<String> = m
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Item {
                    label, act: None, ..
                } => Some(label.clone()),
                _ => None,
            })
            .collect();
        assert!(
            offs.iter()
                .any(|l| l == "KEPT: 1 FILE (700 KB) IN 1 SAVED VERSION"),
            "{offs:?}"
        );
        assert!(matches!(
            &items[1].1,
            ClipAct::DeleteMedia { files, undo: true, versions: false } if files.len() == 2
        ));
        assert!(m.at.x > 100.0 && m.at.right() < 1180.0, "in the middle");
        // The same menu in a view without a clip menu (Mix, Live).
        let mut mc = MediaConfirm::default();
        set_pending(r.clone());
        mc.poll(R::new(0.0, 0.0, 1280.0, 720.0));
        assert!(mc.is_open());
        let row = mc.menu.as_ref().unwrap().row_rect(0);
        let mut out = Vec::new();
        let click = super::super::view::Mouse {
            ev: super::super::view::MouseEv::Down {
                button: 1,
                double: false,
            },
            x: row.cx(),
            y: row.cy(),
            mods: Default::default(),
        };
        assert!(mc.mouse(&click, &mut out));
        assert!(!mc.is_open());
        assert_eq!(
            sends(&out),
            vec![&ToEngine::DeleteMedia {
                files: vec!["media/a.wav".into()],
                undo: false,
                versions: false,
            }]
        );
        let _ = std::fs::remove_dir_all(d);
    }
}
