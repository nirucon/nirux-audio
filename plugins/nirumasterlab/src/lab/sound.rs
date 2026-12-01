//! The sound panel on the Master page: user presets (save, save as new,
//! rename, delete, star, the modified mark), snapshots (named versions
//! switched level matched) and templates (everything but the audio).
//!
//! User presets are the kit's plain preset files in
//! `~/.local/share/nirux-audio/presets/nirumasterlab/`, shared with the
//! plugin; a style puts one in a subfolder and the category
//! "User/<style>" (the preset menu lists it so).
use crate::lab::app::app;
use crate::lab::fields::{self, scratch, set_scratch, FieldId};
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, ink, mono, panel, txt, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::preset::{self, Preset};
use niruaudio::shared::Shared;
use nirumasterlab_core::params::PARAMS;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

pub const ID_SOUND: u32 = 17;

const SAVE: u32 = 1;
const SAVE_NEW: u32 = 2;
const RENAME: u32 = 3;
const DELETE: u32 = 4;
const STAR: u32 = 5;
const SNAP: u32 = 6;
const SNAP_PICK: u32 = 7;
const SNAP_DEL: u32 = 8;
const MATCH: u32 = 9;
const TEMPLATE_SAVE: u32 = 10;
const TEMPLATE_PICK: u32 = 11;
const STYLE_PICK: u32 = 12;

const SLUG: &str = "nirumasterlab";

/// A delete waits for a second click.
static ARMED: Mutex<Option<(u32, usize, Instant)>> = Mutex::new(None);

fn user_dir() -> Option<PathBuf> {
    preset::user_dir(SLUG)
}

fn user_presets() -> Vec<Preset> {
    user_dir()
        .map(|d| preset::list_user(&PARAMS, &d))
        .unwrap_or_default()
}

fn current_user(shared: &Shared) -> Option<Preset> {
    let name = shared.preset_name();
    user_presets().into_iter().find(|p| p.name == name)
}

fn is_factory(name: &str) -> bool {
    nirumasterlab_core::presets::factory()
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case(name))
}

/// The styles a user preset can be filed under: the factory categories.
pub fn styles() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for p in nirumasterlab_core::presets::factory() {
        if !v.contains(&p.category) && p.category != "Start" {
            v.push(p.category.clone());
        }
    }
    v
}

fn favorites() -> niruaudio::browser::NameList {
    niruaudio::browser::NameList::load(Some(niruaudio::browser::favorites_path(SLUG)))
}

/// Write the current sound as user preset `name` (style: a subfolder).
fn write_preset(
    shared: &Shared,
    name: &str,
    style: &str,
    path: Option<PathBuf>,
) -> Result<(), String> {
    let dir = user_dir().ok_or("no home folder")?;
    let style = style.trim();
    let category = if style.is_empty() {
        "User".to_string()
    } else {
        format!("User/{style}")
    };
    let path = path.unwrap_or_else(|| {
        let d = if style.is_empty() {
            dir.clone()
        } else {
            dir.join(preset::file_stem(style))
        };
        d.join(format!("{}.toml", preset::file_stem(name)))
    });
    let values = shared.snapshot();
    let data = (!shared.data.is_empty()).then(|| shared.data_hex());
    preset::save_user_full(
        &PARAMS,
        &preset::UserSave {
            dir: &dir,
            name,
            values: &values,
            data: data.as_deref(),
            category: &category,
            path: Some(&path),
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let mut mark = shared.preset.lock().unwrap_or_else(|e| e.into_inner());
    mark.name = name.to_string();
    mark.values = shared.snapshot();
    Ok(())
}

/// SAVE: overwrite the user preset in use (a factory preset is never
/// overwritten: then it saves as new under the typed name).
fn save(shared: &Shared) {
    let Some(a) = app() else { return };
    match current_user(shared) {
        Some(p) => {
            let style = p.category.strip_prefix("User/").unwrap_or("").to_string();
            match write_preset(shared, &p.name, &style, p.path.clone()) {
                Ok(()) => a.status(&format!("Preset {} saved", p.name)),
                Err(e) => a.status(&e),
            }
        }
        None => save_preset_as(),
    }
}

/// SAVE AS NEW with the typed name and style.
pub fn save_preset_as() {
    let Some(a) = app() else { return };
    let shared = a.shared.clone();
    let name = scratch(FieldId::PresetName).trim().to_string();
    if name.is_empty() {
        a.status("Type a name for the preset first");
        return;
    }
    if is_factory(&name) {
        a.status("That name belongs to a factory preset");
        return;
    }
    if user_presets()
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case(&name))
    {
        a.status("A user preset has that name: SAVE overwrites it, RENAME renames");
        return;
    }
    let style = scratch(FieldId::PresetStyle);
    match write_preset(&shared, &name, &style, None) {
        Ok(()) => {
            a.status(&format!("Preset {name} saved"));
            set_scratch(FieldId::PresetName, "");
        }
        Err(e) => a.status(&e),
    }
    a.changed();
}

fn rename(shared: &Shared) {
    let Some(a) = app() else { return };
    let Some(p) = current_user(shared) else {
        a.status("Only your own presets can be renamed");
        return;
    };
    let new = scratch(FieldId::PresetName).trim().to_string();
    if new.is_empty() || new == p.name {
        a.status("Type the new name first");
        return;
    }
    if is_factory(&new)
        || user_presets()
            .iter()
            .any(|q| q.name.eq_ignore_ascii_case(&new))
    {
        a.status("That name is taken");
        return;
    }
    let Some(old) = p.path.clone() else { return };
    let style = p.category.strip_prefix("User/").unwrap_or("").to_string();
    // The values of the file (not the knobs now) keep the preset as it is.
    let path = old.with_file_name(format!("{}.toml", preset::file_stem(&new)));
    let dir = user_dir().unwrap_or_default();
    let category = if style.is_empty() {
        "User".to_string()
    } else {
        format!("User/{style}")
    };
    let res = preset::save_user_full(
        &PARAMS,
        &preset::UserSave {
            dir: &dir,
            name: &new,
            values: &p.values,
            data: p.data.as_deref(),
            tags: &p.tags,
            category: &category,
            path: Some(&path),
            ..Default::default()
        },
    );
    match res {
        Ok(_) => {
            if path != old {
                let _ = std::fs::remove_file(&old);
            }
            let mut fav = favorites();
            if fav.contains(&p.name) {
                let _ = fav.toggle(&p.name);
                let _ = fav.toggle(&new);
            }
            if let Ok(mut m) = shared.preset.lock() {
                if m.name == p.name {
                    m.name = new.clone();
                }
            }
            a.status(&format!("Renamed to {new}"));
            set_scratch(FieldId::PresetName, "");
        }
        Err(e) => a.status(&e.to_string()),
    }
}

fn delete(shared: &Shared) {
    let Some(a) = app() else { return };
    let Some(p) = current_user(shared) else {
        a.status("Only your own presets can be deleted");
        return;
    };
    if let Some(path) = &p.path {
        match std::fs::remove_file(path) {
            Ok(()) => {
                let mut fav = favorites();
                if fav.contains(&p.name) {
                    let _ = fav.toggle(&p.name);
                }
                if let Ok(mut m) = shared.preset.lock() {
                    // The sound stays; it is just not a saved preset now.
                    m.name = format!("{} (deleted)", p.name);
                }
                a.status(&format!("Preset {} deleted", p.name));
            }
            Err(e) => a.status(&e.to_string()),
        }
    }
}

pub fn save_template() {
    let Some(a) = app() else { return };
    let name = scratch(FieldId::TemplateName).trim().to_string();
    if name.is_empty() {
        a.status("Type a name for the template first");
        return;
    }
    let Some(dir) = nirumasterlab_core::project::templates_dir() else {
        return;
    };
    match a.project_now().save_template(&dir, &name) {
        Ok(_) => {
            a.status(&format!("Template {name} saved"));
            set_scratch(FieldId::TemplateName, "");
        }
        Err(e) => a.status(&e),
    }
    a.changed();
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_SOUND);
    let Some(a) = app() else { return };
    let x = rect.x + 10.0;
    let w = rect.w - 20.0;
    // Preset.
    let name = shared.preset_name();
    let modified = shared.modified();
    let user = current_user(shared);
    let fav = favorites().contains(&name);
    panel(
        c,
        R::new(rect.x + 2.0, rect.y + 2.0, rect.w - 4.0, 92.0),
        pal,
        "PRESET",
    );
    let shown = format!(
        "{}{}{}",
        if fav { "* " } else { "" },
        if name.is_empty() { "Init" } else { &name },
        if modified { "  (modified)" } else { "" }
    );
    let shown = fit(c, &shown, 10.0, w - 70.0);
    c.text(
        Face::Sans,
        10.0,
        x,
        rect.y + 20.0,
        Align::Left,
        ink(pal),
        1.0,
        &shown,
    );
    let kind = match &user {
        Some(p) => p.category.clone(),
        None if is_factory(&name) => "factory".to_string(),
        None => "not saved".to_string(),
    };
    c.text(
        Face::Sans,
        8.0,
        rect.right() - 10.0,
        rect.y + 21.0,
        Align::Right,
        ink(pal),
        0.6,
        &kind.to_uppercase(),
    );
    let half = (w - 8.0) / 2.0;
    fields::field(
        c,
        ID_SOUND,
        R::new(x, rect.y + 34.0, half, 30.0),
        pal,
        "NEW NAME",
        FieldId::PresetName,
        &scratch(FieldId::PresetName),
        "A name for SAVE AS NEW or RENAME (Enter saves as new)",
    );
    fields::field(
        c,
        ID_SOUND,
        R::new(x + half + 8.0, rect.y + 34.0, half - 20.0, 30.0),
        pal,
        "STYLE (OPTIONAL)",
        FieldId::PresetStyle,
        &scratch(FieldId::PresetStyle),
        "A style subfolder: Doom, Black metal ... (click > for the list)",
    );
    btn(
        c,
        ID_SOUND,
        R::new(rect.right() - 28.0, rect.y + 45.0, 18.0, 19.0),
        pal,
        ">",
        false,
        Act::Cmd(STYLE_PICK),
        "Next factory style",
    );
    let armed = ARMED
        .lock()
        .ok()
        .and_then(|g| *g)
        .filter(|(_, _, t)| t.elapsed().as_secs_f32() < 3.0);
    let bw = (w - 16.0) / 5.0;
    for (k, (label, cmd, help)) in [
        (
            "SAVE",
            SAVE,
            "Overwrite your preset (a factory one saves as new)",
        ),
        (
            "AS NEW",
            SAVE_NEW,
            "Save as a new user preset (name, style)",
        ),
        ("RENAME", RENAME, "Rename your preset to the typed name"),
        (
            if armed.is_some_and(|x| x.0 == DELETE) {
                "SURE?"
            } else {
                "DELETE"
            },
            DELETE,
            "Delete your preset (click twice)",
        ),
        ("STAR", STAR, "Add to or remove from the favorites"),
    ]
    .into_iter()
    .enumerate()
    {
        btn(
            c,
            ID_SOUND,
            R::new(x + k as f32 * (bw + 4.0), rect.y + 68.0, bw, 20.0),
            pal,
            label,
            cmd == STAR && fav,
            Act::Cmd(cmd),
            help,
        );
    }
    // Snapshots.
    let sy = rect.y + 100.0;
    let st = a.state();
    let snaps: Vec<(String, Option<f32>)> = st
        .project
        .snapshots
        .iter()
        .map(|s| (s.name.clone(), st.snap_lufs.get(&s.name).copied()))
        .collect();
    let active = st.snapshot;
    let matched = st.snap_match;
    drop(st);
    let rows = (((rect.bottom() - 64.0) - (sy + 46.0)) / 17.0).max(1.0) as usize;
    let snap_h = 46.0 + rows.min(snaps.len().max(1)) as f32 * 17.0 + 6.0;
    panel(
        c,
        R::new(rect.x + 2.0, sy, rect.w - 4.0, snap_h),
        pal,
        "SNAPSHOTS (VERSIONS OF THE SOUND)",
    );
    fields::field(
        c,
        ID_SOUND,
        R::new(x, sy + 14.0, w - 150.0, 26.0),
        pal,
        "",
        FieldId::SnapshotName,
        &scratch(FieldId::SnapshotName),
        "A snapshot name (Enter takes it)",
    );
    btn(
        c,
        ID_SOUND,
        R::new(rect.right() - 146.0, sy + 15.0, 60.0, 22.0),
        pal,
        "TAKE",
        false,
        Act::Cmd(SNAP),
        "Keep the sound now as a snapshot (same name: replaced)",
    );
    btn(
        c,
        ID_SOUND,
        R::new(rect.right() - 82.0, sy + 15.0, 72.0, 22.0),
        pal,
        "MATCHED",
        matched,
        Act::Cmd(MATCH),
        "Play snapshots level matched to the first one",
    );
    if snaps.is_empty() {
        txt(
            c,
            x,
            sy + 46.0,
            pal,
            0.6,
            "None yet: TAKE keeps the sound; click one to switch.",
        );
    }
    for (k, (n, l)) in snaps.iter().enumerate().take(rows) {
        let y = sy + 44.0 + k as f32 * 17.0;
        let r = R::new(x - 4.0, y - 2.0, w - 26.0, 16.0);
        if active == Some(k) {
            c.rrect(r, 3.0, ink(pal), 0.14);
        }
        mono(
            c,
            x,
            y,
            Align::Left,
            pal,
            0.7,
            &format!("{}", (b'A' + (k % 26) as u8) as char),
        );
        let label = fit(c, n, 9.5, w - 110.0);
        txt(c, x + 16.0, y - 1.0, pal, 1.0, &label);
        mono(
            c,
            x + w - 34.0,
            y,
            Align::Right,
            pal,
            0.7,
            &l.map(|v| format!("{v:.1} LUFS")).unwrap_or_default(),
        );
        crate::lab::widgets::hit(
            ID_SOUND,
            r,
            Act::Row(SNAP_PICK, k),
            "Switch to this snapshot",
        );
        let armed_here = armed.is_some_and(|x| x.0 == SNAP_DEL && x.1 == k);
        btn(
            c,
            ID_SOUND,
            R::new(x + w - 22.0, y - 2.0, 22.0, 15.0),
            pal,
            if armed_here { "?" } else { "X" },
            false,
            Act::Row(SNAP_DEL, k),
            "Delete this snapshot (click twice)",
        );
    }
    // Templates.
    let ty = rect.bottom() - 58.0;
    panel(
        c,
        R::new(rect.x + 2.0, ty, rect.w - 4.0, 56.0),
        pal,
        "TEMPLATES (ALL BUT THE AUDIO)",
    );
    fields::field(
        c,
        ID_SOUND,
        R::new(x, ty + 14.0, w - 160.0, 24.0),
        pal,
        "",
        FieldId::TemplateName,
        &scratch(FieldId::TemplateName),
        "A template name (Enter saves it)",
    );
    btn(
        c,
        ID_SOUND,
        R::new(rect.right() - 156.0, ty + 15.0, 66.0, 22.0),
        pal,
        "SAVE",
        false,
        Act::Cmd(TEMPLATE_SAVE),
        "Save the master, targets, deliverables and metadata defaults",
    );
    btn(
        c,
        ID_SOUND,
        R::new(rect.right() - 86.0, ty + 15.0, 76.0, 22.0),
        pal,
        "NEW FROM",
        false,
        Act::Cmd(TEMPLATE_PICK),
        "Start a new project from a template",
    );
    let list = nirumasterlab_core::project::templates_dir()
        .map(|d| nirumasterlab_core::project::list_templates(&d))
        .unwrap_or_default();
    let line = if list.is_empty() {
        "No templates yet".to_string()
    } else {
        format!("{}: {}", list.len(), list.join(", "))
    };
    let line = fit(c, &line, 9.0, w);
    c.text(
        Face::Sans,
        9.0,
        x,
        ty + 41.0,
        Align::Left,
        ink(pal),
        0.6,
        &line,
    );
    let _ = caption;
}

fn arm(what: u32, k: usize) -> bool {
    let mut g = ARMED.lock().unwrap_or_else(|e| e.into_inner());
    let ok = g.is_some_and(|(w, i, t)| w == what && i == k && t.elapsed().as_secs_f32() < 3.0);
    *g = if ok {
        None
    } else {
        Some((what, k, Instant::now()))
    };
    ok
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(ID_SOUND, x, y) else {
        return false;
    };
    match act {
        Act::Cmd(SAVE) => save(shared),
        Act::Cmd(SAVE_NEW) => save_preset_as(),
        Act::Cmd(RENAME) => rename(shared),
        Act::Cmd(DELETE) => {
            if arm(DELETE, 0) {
                delete(shared);
            }
        }
        Act::Cmd(STAR) => {
            let name = shared.preset_name();
            let mut f = favorites();
            let _ = f.toggle(&name);
        }
        Act::Cmd(STYLE_PICK) => {
            let s = styles();
            let cur = scratch(FieldId::PresetStyle);
            let k = s.iter().position(|x| *x == cur).map(|k| k + 1).unwrap_or(0);
            set_scratch(
                FieldId::PresetStyle,
                s.get(k).map(String::as_str).unwrap_or(""),
            );
        }
        Act::Cmd(SNAP) => {
            let mut name = scratch(FieldId::SnapshotName).trim().to_string();
            if name.is_empty() {
                let n = a.state().project.snapshots.len();
                name = format!("Version {}", (b'A' + (n % 26) as u8) as char);
            }
            a.take_snapshot(&name);
            set_scratch(FieldId::SnapshotName, "");
        }
        Act::Cmd(MATCH) => {
            {
                let mut st = a.state();
                st.snap_match = !st.snap_match;
            }
            a.update_match_gain();
        }
        Act::Row(SNAP_PICK, k) => a.recall_snapshot(k),
        Act::Row(SNAP_DEL, k) => {
            if arm(SNAP_DEL, k) {
                a.delete_snapshot(k);
            }
        }
        Act::Cmd(TEMPLATE_SAVE) => save_template(),
        Act::Cmd(TEMPLATE_PICK) => {
            if let Some(d) = nirumasterlab_core::project::templates_dir() {
                let _ = std::fs::create_dir_all(&d);
                a.state().pending = crate::lab::app::Pending::NewFromTemplate;
                a.browse(
                    crate::lab::app::Pending::NewFromTemplate,
                    "New project from a template",
                    &[nirumasterlab_core::project::TEMPLATE_EXT],
                    false,
                    "templates",
                );
            }
        }
        _ => return false,
    }
    a.changed();
    true
}
