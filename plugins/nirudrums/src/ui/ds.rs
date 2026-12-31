//! NIRUDRUMS 2.0: the KIT view of a NIRU-DS kit. The browser lists every
//! pack's kit maps (one click loads pack, kit map and its character) and
//! the user's saved kits; the right side shows the kit's drums with their
//! pack, level, tune, pan, velocity curve and mic layer levels; clicking a
//! drum plays it and turns the list into the swap list (the same kind of
//! drum from every pack first). Every change is a text slot change the
//! loader applies (trims live, a swap or a mic layer turned on or off by
//! loading again off the audio thread) and can be undone with Ctrl+Z.
use super::*;
use crate::kit::NONE;
use crate::loader::{KitInfo, S_CHARACTER, S_KIT, S_KITMAP, S_KITPREFS, S_KITSPEC};
use crate::pack::{self, KitSpec, INDEX};
use niruaudio::drumpack as dp;
use niruaudio::gui::keys::KeyEvent;

/// (kit, kitmap, character, kitspec): what an undo step brings back.
type Snap = [String; 4];

#[derive(Default)]
pub struct State {
    scroll: usize,
    /// The drum the swap list is for.
    sel: Option<usize>,
    swap_scroll: usize,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// The missing-pack text the user has closed.
    dismissed: String,
    drag: Option<CellDrag>,
    /// The pack index as the list last saw it (packs, done).
    seen: (usize, bool),
    gen: u64,
}

#[derive(Clone, Copy)]
struct CellDrag {
    row: usize,
    col: usize,
    y: f32,
    v0: f32,
    fine: bool,
}

// ------------------------------------------------------------ geometry

const X0: f32 = 356.0;
const HEAD_Y: f32 = 166.0;
const ROW0: f32 = 176.0;
const ROW: f32 = 18.0;
pub const ROWS: usize = 16;
const NAME_W: f32 = 150.0;
const PACK_X: f32 = 512.0;
const COLS: [f32; 7] = [610.0, 660.0, 710.0, 760.0, 810.0, 860.0, 910.0];
const COL_W: f32 = 46.0;
const COL_NAMES: [&str; 7] = ["LEVEL", "TUNE", "PAN", "CURVE", "ROOM", "CRUSH", "FAR"];
/// The mic layer of each mic column (by name).
const MIC_COLS: [&str; 3] = ["Room", "Crushed", "Far"];
const SAVE_R: R = R::new(876.0, 100.0, 82.0, 20.0);
const MATCH_R: R = R::new(786.0, 100.0, 86.0, 20.0);
const AUD_R: R = R::new(696.0, 100.0, 86.0, 20.0);
const CHAR_Y: f32 = 142.0;
const DIALOG_R: R = R::new(390.0, 190.0, 540.0, 150.0);
const OK_R: R = R::new(840.0, 306.0, 80.0, 22.0);

fn row_r(k: usize) -> R {
    R::new(X0 - 4.0, ROW0 + k as f32 * ROW, 608.0, ROW)
}

fn cell_r(k: usize, col: usize) -> R {
    R::new(COLS[col], ROW0 + k as f32 * ROW + 1.0, COL_W, ROW - 2.0)
}

fn char_r(i: usize) -> R {
    R::new(436.0 + i as f32 * 74.0, CHAR_Y, 70.0, 18.0)
}

// ---------------------------------------------------------------- state

fn info_of(shared: &Shared) -> KitInfo {
    loader::info(shared)
        .map(|i| i.lock().map(|i| i.clone()).unwrap_or_default())
        .unwrap_or_default()
}

/// Whether the kit view shows a NIRU-DS kit.
pub fn active(shared: &Shared) -> bool {
    loader::info(shared)
        .and_then(|i| i.lock().ok().map(|i| i.spec.is_some()))
        .unwrap_or(false)
}

fn snap(shared: &Shared) -> Snap {
    [
        shared.string(S_KIT),
        shared.string(S_KITMAP),
        shared.string(S_CHARACTER),
        shared.string(S_KITSPEC),
    ]
}

fn restore(shared: &Shared, s: &Snap) {
    shared.set_strings(&[
        (S_KIT, &s[0]),
        (S_KITMAP, &s[1]),
        (S_CHARACTER, &s[2]),
        (S_KITSPEC, &s[3]),
    ]);
}

/// Remember the kit before a change (Ctrl+Z brings it back).
pub fn push_undo(shared: &Shared) {
    let s = snap(shared);
    with_browse(shared, |b| {
        if b.ds.undo.last() != Some(&s) {
            b.ds.undo.push(s);
            if b.ds.undo.len() > 100 {
                b.ds.undo.remove(0);
            }
        }
        b.ds.redo.clear();
    });
}

/// The kit as it is now (the text slot, else what was loaded).
fn current_spec(shared: &Shared) -> Option<KitSpec> {
    let loaded = info_of(shared).spec;
    let t = shared.string(S_KITSPEC);
    if t.is_empty() {
        return loaded;
    }
    let mut s = KitSpec::parse(&t);
    if let Some(l) = &loaded {
        s.fill_mics(l);
    }
    Some(s)
}

fn write_spec(shared: &Shared, s: &KitSpec) {
    shared.set_string(S_KITSPEC, &s.text());
}

/// Load a pack's kit map (the browser's one click).
pub fn pick_pack_kit(shared: &Shared, dir: &Path, kit: &str) {
    push_undo(shared);
    shared.set_strings(&[
        (S_KIT, &dp::pack_ref(dir)),
        (S_KITMAP, kit),
        (S_CHARACTER, ""),
        (S_KITSPEC, ""),
    ]);
    with_browse(shared, |b| {
        b.ds.sel = None;
        b.ds.scroll = 0;
    });
    shared.set_status(&format!("Loading {kit}. Ctrl+Z goes back"));
}

/// Load a kit of the library.
pub fn pick_my_kit(shared: &Shared, file: &Path) {
    let Ok(t) = std::fs::read_to_string(file) else {
        shared.set_status("Could not read that kit");
        return;
    };
    let k = KitSpec::parse(&t);
    let Some(first) = k.pieces.first() else {
        shared.set_status("That kit has no drums");
        return;
    };
    push_undo(shared);
    shared.set_strings(&[
        (S_KIT, &first.pack),
        (S_KITMAP, ""),
        (S_CHARACTER, ""),
        (S_KITSPEC, &k.text()),
    ]);
    with_browse(shared, |b| {
        b.ds.sel = None;
        b.ds.scroll = 0;
    });
    shared.set_status(&format!("Loading {}. Ctrl+Z goes back", k.name));
}

fn undo(shared: &Shared, redo: bool) -> bool {
    let cur = snap(shared);
    let s = with_browse(shared, |b| {
        let (from, to) = if redo {
            (&mut b.ds.redo, &mut b.ds.undo)
        } else {
            (&mut b.ds.undo, &mut b.ds.redo)
        };
        let s = from.pop()?;
        to.push(cur);
        b.ds.gen += 1;
        Some(s)
    });
    match s {
        Some(s) => {
            restore(shared, &s);
            shared.set_status(if redo {
                "Redone"
            } else {
                "Undone (Ctrl+Shift+Z redoes)"
            });
            true
        }
        None => {
            shared.set_status(if redo {
                "Nothing to redo"
            } else {
                "Nothing to undo"
            });
            true
        }
    }
}

/// Ctrl+Z, Ctrl+Shift+Z (Ctrl+Y) and Escape (close the swap list).
pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    if view(shared) != KIT_VIEW {
        return false;
    }
    let t = ev.text.as_deref().unwrap_or("").to_ascii_lowercase();
    if ev.ctrl && t == "z" {
        return undo(shared, ev.shift);
    }
    if ev.ctrl && t == "y" {
        return undo(shared, true);
    }
    if ev.key == Some(niruaudio::gui::keys::Key::Escape) {
        let open = with_browse(shared, |b| b.ds.sel.take().is_some());
        return open;
    }
    false
}

// ------------------------------------------------------- browser rows

/// The packs' kit maps and the user's kits, before the other kits.
pub fn kit_entries() -> Vec<Entry> {
    let (packs, done, _) = INDEX.poll();
    let mut out = Vec::new();
    for p in &packs {
        for k in &p.kits {
            out.push(Entry {
                name: pack::kit_label(&p.name, k),
                path: p.dir.clone(),
                kind: EntryKind::PackKit(k.clone()),
            });
        }
    }
    if !done {
        out.push(Entry {
            name: "Reading drum packs...".into(),
            path: PathBuf::new(),
            kind: EntryKind::Note,
        });
    }
    for (name, file) in pack::library() {
        out.push(Entry {
            name,
            path: file,
            kind: EntryKind::MyKit,
        });
    }
    out
}

/// Whether the pack list changed since the browser built its rows.
pub(super) fn index_changed(b: &mut Browse) -> bool {
    let (packs, done, _) = INDEX.poll();
    let now = (packs.len(), done);
    if now != b.ds.seen {
        b.ds.seen = now;
        return true;
    }
    false
}

/// Whether `e` is the kit that is loaded.
pub fn is_loaded(shared: &Shared, e: &Entry) -> bool {
    match &e.kind {
        EntryKind::PackKit(k) => {
            shared.string(S_KITSPEC).is_empty()
                && shared.string(S_KITMAP).eq_ignore_ascii_case(k)
                && dp::resolve_pack(&shared.string(S_KIT), None).is_ok_and(|d| d == e.path)
        }
        EntryKind::MyKit => {
            let t = shared.string(S_KITSPEC);
            !t.is_empty()
                && std::fs::read_to_string(&e.path)
                    .is_ok_and(|f| KitSpec::parse(&f).load_key() == KitSpec::parse(&t).load_key())
        }
        _ => false,
    }
}

// ------------------------------------------------------------ drawing

fn fmt_cell(col: usize, v: Option<f32>, audience: bool) -> String {
    match (col, v) {
        (_, None) => "Off".into(),
        (0, Some(v)) => {
            if v <= -36.0 {
                "Off".into()
            } else {
                format!("{v:+.1}")
            }
        }
        (1, Some(v)) => format!("{v:+.1}"),
        (2, Some(v)) => {
            let v = if audience { -v } else { v };
            let p = (v * 100.0).round() as i32;
            match p {
                0 => "C".into(),
                p if p < 0 => format!("L{}", -p),
                p => format!("R{p}"),
            }
        }
        (3, Some(v)) => {
            let p = (v * 100.0).round() as i32;
            if p == 0 {
                "0".into()
            } else {
                format!("{p:+}")
            }
        }
        (_, Some(v)) => format!("{v:+.0}"),
    }
}

/// The value of column `col` of drum `p` (None: off; for a mic column
/// the outer None says the drum has no such mic layer).
fn value(p: &pack::SpecPiece, col: usize) -> Option<Option<f32>> {
    match col {
        0 => Some(Some(p.level_db)),
        1 => Some(Some(p.tune)),
        2 => Some(Some(p.pan)),
        3 => Some(Some(p.curve)),
        c => {
            let want = MIC_COLS[c - 4];
            p.mics
                .iter()
                .find(|(n, _)| crate::formats::mic_bus(n) == crate::formats::mic_bus(want))
                .map(|m| m.1)
        }
    }
}

fn default_of(col: usize) -> f32 {
    match col {
        0..=3 => 0.0,
        _ => 0.0,
    }
}

fn range_of(col: usize) -> (f32, f32) {
    match col {
        0 => (-36.0, 12.0),
        1 => (-12.0, 12.0),
        2 | 3 => (-1.0, 1.0),
        _ => (-37.0, 6.0),
    }
}

fn set_value(p: &mut pack::SpecPiece, col: usize, v: f32) {
    let (lo, hi) = range_of(col);
    let v = v.clamp(lo, hi);
    match col {
        0 => p.level_db = (v * 10.0).round() / 10.0,
        1 => p.tune = (v * 10.0).round() / 10.0,
        2 => p.pan = (v * 100.0).round() / 100.0,
        3 => p.curve = (v * 100.0).round() / 100.0,
        c => {
            let want = MIC_COLS[c - 4];
            if let Some(m) = p
                .mics
                .iter_mut()
                .find(|(n, _)| crate::formats::mic_bus(n) == crate::formats::mic_bus(want))
            {
                // Dragged to the bottom: off (not loaded at all).
                m.1 = if v <= -36.5 { None } else { Some(v.round()) };
            }
        }
    }
}

fn short_pack_name(r: &str) -> String {
    let n = Path::new(r)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| r.to_string());
    n.strip_prefix("NIRU-DS-").unwrap_or(&n).to_string()
}

/// The right side of the KIT view for a NIRU-DS kit.
pub fn draw(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let info = info_of(shared);
    let Some(spec) = info.spec.clone() else {
        return;
    };
    let (scroll, sel) = with_browse(shared, |b| (b.ds.scroll, b.ds.sel));
    let no_match = no_match(shared);
    let audience = shared.get(AUDIENCE) >= 0.5;
    let n = clip_text(c, Face::Sans, 13.0, 320.0, &spec.name);
    c.text(Face::Sans, 13.0, X0, 104.0, Align::Left, pal.text, 1.0, &n);
    button(c, AUD_R, pal, audience, "AUDIENCE");
    button(c, MATCH_R, pal, !no_match, "MATCH LEVEL");
    button(c, SAVE_R, pal, false, "SAVE KIT");
    let mut packs: Vec<String> = Vec::new();
    for p in &spec.pieces {
        if !packs.contains(&p.pack) {
            packs.push(p.pack.clone());
        }
    }
    let line = format!(
        "{} drums from {} pack{}   RAM {} of {}{}",
        spec.pieces.len(),
        packs.len(),
        if packs.len() == 1 { "" } else { "s" },
        mb(info.ram),
        mb(info.full),
        if info.streaming {
            format!("   streaming, {:.0} ms heads", info.head_ms)
        } else {
            "   all in RAM".into()
        }
    );
    let t = clip_text(c, Face::Sans, 9.0, 600.0, &line);
    c.text(Face::Sans, 9.0, X0, 124.0, Align::Left, pal.label, 1.0, &t);
    // Characters of the kit's pack (RAW, ROOM, GATED...).
    let chars = shared_pack(shared)
        .map(|p| p.characters)
        .unwrap_or_default();
    if chars.len() > 1 {
        engraved(c, X0, CHAR_Y + 5.0, Align::Left, pal, "Character", 7.5);
        let cur = shared.string(S_CHARACTER);
        let start = dp_default_char(&chars);
        for (i, ch) in chars.iter().take(7).enumerate() {
            let lit = if cur.is_empty() {
                *ch == start
            } else {
                cur.eq_ignore_ascii_case(ch)
            };
            button(c, char_r(i), pal, lit, &ch.to_uppercase());
        }
    } else {
        let hint = if info.missing.is_empty() {
            "Click a drum to hear it and swap it for one from any pack."
        } else {
            "Some drums did not load: their pack is not on this computer."
        };
        let col = if info.missing.is_empty() {
            pal.label
        } else {
            pal.warn
        };
        c.text(
            Face::Sans,
            9.0,
            X0,
            CHAR_Y + 3.0,
            Align::Left,
            col,
            1.0,
            hint,
        );
    }
    // The table.
    engraved(c, X0, HEAD_Y, Align::Left, pal, "Drum", 7.5);
    engraved(c, PACK_X, HEAD_Y, Align::Left, pal, "Pack", 7.5);
    for (k, n) in COL_NAMES.iter().enumerate() {
        engraved(c, COLS[k] + COL_W * 0.5, HEAD_Y, Align::Center, pal, n, 7.5);
    }
    for (k, (i, p)) in spec
        .pieces
        .iter()
        .enumerate()
        .skip(scroll)
        .take(ROWS)
        .enumerate()
    {
        let r = row_r(k);
        if sel == Some(i) {
            c.rect(r, pal.accent, 0.16);
        } else if k % 2 == 0 {
            c.rect(r, Rgb::BLACK, if pal.light { 0.04 } else { 0.1 });
        }
        lamp(c, X0 + 4.0, r.cy(), 3.0, pal, 0.5);
        let label = piece_label(shared, p);
        let keys = p
            .keys
            .iter()
            .flat_map(|(_, k)| k.iter().copied())
            .min()
            .map(|k| format!("{k} "))
            .unwrap_or_default();
        let t = clip_text(c, Face::Sans, 10.0, NAME_W - 24.0, &label);
        c.text(
            Face::Mono,
            7.5,
            X0 + 12.0,
            r.y + 5.0,
            Align::Left,
            pal.label,
            0.8,
            &keys,
        );
        c.text(
            Face::Sans,
            10.0,
            X0 + 30.0,
            r.y + 3.5,
            Align::Left,
            pal.text,
            1.0,
            &t,
        );
        let pk = clip_text(c, Face::Sans, 9.0, 94.0, &short_pack_name(&p.pack));
        let matched = if p.match_db.is_some() { " =" } else { "" };
        c.text(
            Face::Sans,
            9.0,
            PACK_X,
            r.y + 4.5,
            Align::Left,
            pal.label,
            1.0,
            &format!("{pk}{matched}"),
        );
        for col in 0..7 {
            let cr = cell_r(k, col);
            match value(p, col) {
                None => {
                    c.text(
                        Face::Mono,
                        8.0,
                        cr.cx(),
                        cr.y + 3.0,
                        Align::Center,
                        pal.label,
                        0.4,
                        "-",
                    );
                }
                Some(v) => {
                    inset(c, cr, pal);
                    let changed = match v {
                        None => true,
                        Some(x) => col < 4 && (x - default_of(col)).abs() > 1e-4,
                    };
                    let colr = if changed { pal.accent } else { pal.text };
                    c.text(
                        Face::Mono,
                        8.5,
                        cr.cx(),
                        cr.y + 2.5,
                        Align::Center,
                        colr,
                        if v.is_none() { 0.6 } else { 1.0 },
                        &fmt_cell(col, v, audience),
                    );
                }
            }
        }
    }
    let total = spec.pieces.len();
    if total > ROWS {
        let frac = ROWS as f32 / total as f32;
        let h = ROWS as f32 * ROW * frac;
        let y = ROW0 + (ROWS as f32 * ROW - h) * (scroll as f32 / (total - ROWS) as f32).min(1.0);
        c.rect(R::new(962.0, y, 2.0, h), pal.accent, 0.6);
    }
    let foot = "Drag a value up or down (Shift: fine), double-click resets.   Ctrl+Z undoes.";
    c.text(
        Face::Sans,
        8.5,
        X0,
        ROW0 + ROWS as f32 * ROW + 2.0,
        Align::Left,
        pal.label,
        0.9,
        foot,
    );
}

fn dp_default_char(chars: &[String]) -> String {
    // drumpack's starting character: RAW when there is one, else the
    // first (as `default_character`).
    chars
        .iter()
        .find(|c| c.eq_ignore_ascii_case("RAW"))
        .or(chars.first())
        .cloned()
        .unwrap_or_default()
}

/// A drum's label from the pack index (its id until the packs are read).
fn piece_label(_shared: &Shared, p: &pack::SpecPiece) -> String {
    let dir = dp::resolve_pack(&p.pack, None).ok();
    dir.and_then(|d| INDEX.pack(&d))
        .and_then(|ix| {
            ix.pieces
                .iter()
                .find(|x| x.0 == p.piece)
                .map(|x| x.1.clone())
        })
        .unwrap_or_else(|| p.piece.replace('_', " "))
}

/// The index of the pack the kit came from (slot `kit`).
fn shared_pack(shared: &Shared) -> Option<pack::PackIndex> {
    let d = dp::resolve_pack(&shared.string(S_KIT), None).ok()?;
    INDEX.pack(&d)
}

/// The swap list in place of the browser.
pub fn swapping(shared: &Shared) -> bool {
    with_browse(shared, |b| b.ds.sel.is_some()) && active(shared)
}

fn swap_rows(shared: &Shared) -> (String, Vec<pack::SwapRow>) {
    let Some(spec) = info_of(shared).spec else {
        return (String::new(), Vec::new());
    };
    let sel = with_browse(shared, |b| b.ds.sel).unwrap_or(0);
    let Some(p) = spec.pieces.get(sel) else {
        return (String::new(), Vec::new());
    };
    let (packs, _, _) = INDEX.poll();
    let mut rows = pack::swap_list(&packs, &p.role);
    // The drum's own pack first among the same kind.
    if let Ok(own) = dp::resolve_pack(&p.pack, None) {
        rows.sort_by_key(|r| (!r.3, r.0 != own));
    }
    (piece_label(shared, p), rows)
}

pub fn draw_swap(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    screen(c, LIST_R, pal);
    let (label, rows) = swap_rows(shared);
    let (scroll, sel) = with_browse(shared, |b| (b.ds.swap_scroll, b.ds.sel.unwrap_or(0)));
    let cur = info_of(shared)
        .spec
        .and_then(|s| s.pieces.get(sel).cloned());
    // Row 0: back, and what is swapped.
    let y = LIST_R.y + 3.0;
    c.rect(
        R::new(LIST_R.x + 2.0, y, LIST_R.w - 4.0, ROW_H - 1.0),
        pal.lcd_on,
        0.1,
    );
    let head = clip_text(
        c,
        Face::Sans,
        10.0,
        LIST_R.w - 70.0,
        &format!("Swap {label} for:"),
    );
    c.text(
        Face::Sans,
        10.0,
        LIST_R.x + 8.0,
        y + 2.0,
        Align::Left,
        pal.lcd_on,
        1.0,
        &head,
    );
    c.text(
        Face::Mono,
        7.5,
        LIST_R.right() - 8.0,
        y + 4.0,
        Align::Right,
        pal.lcd_on,
        0.9,
        "BACK",
    );
    if rows.is_empty() {
        c.text(
            Face::Sans,
            10.0,
            LIST_R.x + 8.0,
            y + 22.0,
            Align::Left,
            pal.lcd_on,
            0.8,
            "Reading drum packs...",
        );
    }
    for (k, row) in rows.iter().skip(scroll).take(LIST_ROWS - 1).enumerate() {
        let y = LIST_R.y + 3.0 + (k + 1) as f32 * ROW_H;
        let now = cur.as_ref().is_some_and(|p| {
            p.piece == row.1 && dp::resolve_pack(&p.pack, None).is_ok_and(|d| d == row.0)
        });
        if now {
            c.rect(
                R::new(LIST_R.x + 2.0, y, LIST_R.w - 4.0, ROW_H - 1.0),
                pal.lcd_on,
                0.16,
            );
        }
        let n = clip_text(c, Face::Sans, 10.0, LIST_R.w - 60.0, &row.2);
        c.text(
            Face::Sans,
            10.0,
            LIST_R.x + 8.0,
            y + 2.0,
            Align::Left,
            pal.lcd_on,
            if row.3 { 1.0 } else { 0.55 },
            &n,
        );
        c.text(
            Face::Mono,
            7.5,
            LIST_R.right() - 8.0,
            y + 4.0,
            Align::Right,
            pal.lcd_on,
            if now { 0.4 } else { 0.9 },
            if now { "IN KIT" } else { "USE" },
        );
    }
    if rows.len() + 1 > LIST_ROWS {
        let frac = (LIST_ROWS - 1) as f32 / rows.len() as f32;
        let h = (LIST_R.h - 6.0) * frac;
        let max = rows.len() - (LIST_ROWS - 1);
        let y = LIST_R.y + 3.0 + (LIST_R.h - 6.0 - h) * (scroll as f32 / max as f32).min(1.0);
        c.rect(R::new(LIST_R.right() - 4.0, y, 2.0, h), pal.lcd_on, 0.5);
    }
    let foot = "Click a name to hear it, USE to swap it in.";
    c.text(
        Face::Sans,
        8.5,
        LIST_R.x,
        LIST_R.bottom() + 6.0,
        Align::Left,
        pal.label,
        1.0,
        foot,
    );
}

/// The edited kit (`kitspec`) moved to character `ch` with its swaps and
/// trims (`pack::keep_edits`); None: nothing edited, or it cannot be kept.
fn edits_in_character(shared: &Shared, ch: &str) -> Option<String> {
    let t = shared.string(S_KITSPEC);
    if t.is_empty() {
        return None;
    }
    let cur = KitSpec::parse(&t);
    let dir = dp::resolve_pack(&shared.string(S_KIT), None).ok()?;
    let d = dp::read(&dir).ok()?;
    let km = shared.string(S_KITMAP);
    let km = if km.eq_ignore_ascii_case(pack::AUTO_KIT) {
        String::new()
    } else {
        km
    };
    let old = pack::spec_of(&d, &km, &shared.string(S_CHARACTER)).ok()?;
    let new = pack::spec_of(&d, &km, ch).ok()?;
    pack::keep_edits(&cur, &old, &new).map(|s| s.text())
}

/// MATCH LEVEL is off (on by default). 2.0.1: kept with the project in
/// the `kitprefs` text slot (2.0.0 forgot it when the editor closed).
pub fn no_match(shared: &Shared) -> bool {
    shared
        .string(S_KITPREFS)
        .split_whitespace()
        .any(|w| w == "match=off")
}

/// MATCH LEVEL off (`true`) or on, in the `kitprefs` slot (other words
/// there stay).
pub fn set_no_match(shared: &Shared, off: bool) {
    let mut words: Vec<String> = shared
        .string(S_KITPREFS)
        .split_whitespace()
        .filter(|w| !w.starts_with("match="))
        .map(str::to_string)
        .collect();
    if off {
        words.push("match=off".into());
    }
    shared.set_string(S_KITPREFS, &words.join(" "));
}

/// The missing-pack text to show (empty: none, or closed).
fn missing_text(shared: &Shared) -> String {
    let info = info_of(shared);
    let state = shared.scope[SC_STATE].get() as i32;
    let t = if !info.missing.is_empty() {
        info.missing.clone()
    } else if state == 3 && info.error.contains("nirux samples sync") {
        info.error.clone()
    } else {
        String::new()
    };
    if t.is_empty() || with_browse(shared, |b| b.ds.dismissed == t) {
        return String::new();
    }
    t
}

pub fn draw_dialog(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let t = missing_text(shared);
    if t.is_empty() {
        return;
    }
    let r = DIALOG_R;
    c.rrect(r.grow(3.0), 7.0, Rgb::BLACK, 0.5);
    c.rrect(r, 6.0, pal.panel, 1.0);
    c.rrect_stroke(r, 6.0, pal.warn, 0.8, 1.5);
    c.text(
        Face::Sans,
        12.0,
        r.x + 16.0,
        r.y + 12.0,
        Align::Left,
        pal.warn,
        1.0,
        "Drum pack missing",
    );
    for (k, line) in wrap(c, &t, r.w - 32.0).iter().take(6).enumerate() {
        c.text(
            Face::Sans,
            10.0,
            r.x + 16.0,
            r.y + 34.0 + k as f32 * 15.0,
            Align::Left,
            pal.text,
            1.0,
            line,
        );
    }
    button(c, OK_R, pal, true, "OK");
}

// -------------------------------------------------------------- mouse

/// The KIT view's NIRU-DS parts; None when the point is not theirs.
pub fn mouse(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> Option<bool> {
    // The dialog first.
    if !missing_text(shared).is_empty() {
        if let MouseEvent::Down { .. } = ev {
            if OK_R.contains(x, y) {
                let t = missing_text(shared);
                with_browse(shared, |b| {
                    b.ds.dismissed = t;
                    b.ds.gen += 1;
                });
                return Some(true);
            }
            if DIALOG_R.contains(x, y) {
                return Some(true);
            }
        }
    }
    if swapping(shared) && LIST_R.contains(x, y) {
        return Some(mouse_swap(ev, x, y, shared));
    }
    let drag = with_browse(shared, |b| b.ds.drag);
    if !active(shared) {
        return None;
    }
    match ev {
        MouseEvent::Drag => {
            let d = drag?;
            let (lo, hi) = range_of(d.col);
            let span = (hi - lo) * if d.fine { 1.0 / 800.0 } else { 1.0 / 160.0 };
            let mut dv = (d.y - y) * span;
            if d.col == 2 && shared.get(AUDIENCE) >= 0.5 {
                dv = -dv;
            }
            edit_cell(shared, d.row, d.col, d.v0 + dv);
            Some(true)
        }
        MouseEvent::Up => {
            let d = with_browse(shared, |b| b.ds.drag.take())?;
            if let Some(s) = current_spec(shared) {
                if let Some(p) = s.pieces.get(d.row) {
                    let v = value(p, d.col).flatten();
                    shared.set_status(&format!(
                        "{} {} {}. Ctrl+Z undoes it",
                        piece_label(shared, p),
                        COL_NAMES[d.col].to_lowercase(),
                        fmt_cell(d.col, v, shared.get(AUDIENCE) >= 0.5)
                    ));
                }
            }
            Some(true)
        }
        MouseEvent::Wheel { dy, shift } => {
            if !(X0 - 4.0..964.0).contains(&x) || !(ROW0..ROW0 + ROWS as f32 * ROW).contains(&y) {
                return None;
            }
            let k = ((y - ROW0) / ROW) as usize;
            let row = with_browse(shared, |b| b.ds.scroll) + k;
            if let Some(col) = (0..7).find(|&c| cell_r(k, c).contains(x, y)) {
                let spec = current_spec(shared)?;
                let p = spec.pieces.get(row)?;
                if let Some(Some(v)) = value(p, col) {
                    let (lo, hi) = range_of(col);
                    let step = (hi - lo) * if shift { 0.005 } else { 0.025 };
                    push_undo(shared);
                    edit_cell(shared, row, col, v + dy.signum() * step);
                    return Some(true);
                }
            }
            let n = info_of(shared).spec.map(|s| s.pieces.len()).unwrap_or(0);
            with_browse(shared, |b| {
                let s = b.ds.scroll as f32 - dy.signum() * 3.0;
                b.ds.scroll = s.clamp(0.0, n.saturating_sub(ROWS) as f32) as usize;
                b.ds.gen += 1;
            });
            Some(true)
        }
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            if SAVE_R.contains(x, y) {
                save_kit(shared);
                return Some(true);
            }
            if MATCH_R.contains(x, y) {
                let was_off = no_match(shared);
                set_no_match(shared, !was_off);
                with_browse(shared, |b| b.ds.gen += 1);
                shared.set_status(if was_off {
                    "MATCH LEVEL on: a swapped drum comes in as loud as the one it replaces"
                } else {
                    "MATCH LEVEL off: a swapped drum plays at its own level"
                });
                return Some(true);
            }
            if AUD_R.contains(x, y) {
                let v = if shared.get(AUDIENCE) >= 0.5 {
                    0.0
                } else {
                    1.0
                };
                shared.edit(AUDIENCE, v, Gesture::Single);
                return Some(true);
            }
            let chars = shared_pack(shared)
                .map(|p| p.characters)
                .unwrap_or_default();
            if chars.len() > 1 {
                if let Some(i) = (0..chars.len().min(7)).find(|&i| char_r(i).contains(x, y)) {
                    push_undo(shared);
                    // 2.0.1: swaps and trims stay (2.0.0 reset them).
                    match edits_in_character(shared, &chars[i]) {
                        Some(spec) => {
                            shared.set_strings(&[
                                (S_CHARACTER, chars[i].as_str()),
                                (S_KITSPEC, spec.as_str()),
                            ]);
                            shared.set_status(&format!(
                                "Character {}: your swaps and trims are kept. Ctrl+Z undoes it",
                                chars[i]
                            ));
                        }
                        None => {
                            shared.set_strings(&[(S_CHARACTER, &chars[i]), (S_KITSPEC, "")]);
                            shared.set_status(&format!(
                                "Character {}: the kit map's drums in it. Ctrl+Z undoes it",
                                chars[i]
                            ));
                        }
                    }
                    return Some(true);
                }
            }
            if !(X0 - 4.0..964.0).contains(&x) || !(ROW0..ROW0 + ROWS as f32 * ROW).contains(&y) {
                return None;
            }
            let k = ((y - ROW0) / ROW) as usize;
            let row = with_browse(shared, |b| b.ds.scroll) + k;
            let spec = current_spec(shared)?;
            let p = spec.pieces.get(row)?.clone();
            if let Some(col) = (0..7).find(|&c| cell_r(k, c).contains(x, y)) {
                let Some(v) = value(&p, col) else {
                    return Some(true);
                };
                push_undo(shared);
                if double || button == 3 {
                    let nv = if col >= 4 {
                        // A mic layer: off and on again.
                        if v.is_none() {
                            0.0
                        } else {
                            -40.0
                        }
                    } else {
                        default_of(col)
                    };
                    edit_cell(shared, row, col, nv);
                    let s = current_spec(shared)?;
                    let nv = s.pieces.get(row).and_then(|p| value(p, col)).flatten();
                    shared.set_status(&format!(
                        "{} {} {}. Ctrl+Z undoes it",
                        piece_label(shared, &p),
                        COL_NAMES[col].to_lowercase(),
                        fmt_cell(col, nv, shared.get(AUDIENCE) >= 0.5)
                    ));
                    return Some(true);
                }
                let v0 = v.unwrap_or(-37.0);
                with_browse(shared, |b| {
                    b.ds.drag = Some(CellDrag {
                        row,
                        col,
                        y,
                        v0,
                        fine: shift,
                    })
                });
                return Some(true);
            }
            // The drum: hear it, and the swap list for it.
            if let Some(f) = audition_of(&p) {
                shared.request_preview(&f.to_string_lossy());
            }
            with_browse(shared, |b| {
                b.ds.sel = Some(row);
                b.ds.swap_scroll = 0;
                b.ds.gen += 1;
            });
            shared.set_status(&format!(
                "{}: pick another on the left (USE), Esc keeps it",
                piece_label(shared, &p)
            ));
            Some(true)
        }
        MouseEvent::Move => None,
    }
}

fn audition_of(p: &pack::SpecPiece) -> Option<PathBuf> {
    let d = dp::resolve_pack(&p.pack, None).ok()?;
    INDEX
        .pack(&d)?
        .pieces
        .into_iter()
        .find(|x| x.0 == p.piece)?
        .3
}

fn edit_cell(shared: &Shared, row: usize, col: usize, v: f32) {
    let Some(mut s) = current_spec(shared) else {
        return;
    };
    let Some(p) = s.pieces.get_mut(row) else {
        return;
    };
    set_value(p, col, v);
    write_spec(shared, &s);
}

fn mouse_swap(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let (_, rows) = swap_rows(shared);
    match ev {
        MouseEvent::Wheel { dy, .. } => {
            with_browse(shared, |b| {
                let s = b.ds.swap_scroll as f32 - dy.signum() * 3.0;
                let max = rows.len().saturating_sub(LIST_ROWS - 1) as f32;
                b.ds.swap_scroll = s.clamp(0.0, max) as usize;
                b.ds.gen += 1;
            });
            true
        }
        MouseEvent::Down { .. } => {
            let Some(k) = list_row(x, y) else {
                return true;
            };
            if k == 0 {
                with_browse(shared, |b| {
                    b.ds.sel = None;
                    b.ds.gen += 1;
                });
                return true;
            }
            let scroll = with_browse(shared, |b| b.ds.swap_scroll);
            let Some(row) = rows.get(scroll + k - 1).cloned() else {
                return true;
            };
            if x > LIST_R.right() - 50.0 {
                swap_in(shared, &row.0, &row.1);
            } else if let Some(f) = &row.4 {
                shared.request_preview(&f.to_string_lossy());
                shared.set_status(&format!("{}: USE swaps it in", row.2));
            }
            true
        }
        _ => true,
    }
}

fn swap_in(shared: &Shared, dir: &Path, piece: &str) {
    let info = info_of(shared);
    let Some(mut spec) = current_spec(shared) else {
        return;
    };
    let sel = with_browse(shared, |b| b.ds.sel.unwrap_or(0));
    let no_match = no_match(shared);
    let Ok(d) = dp::read(dir) else {
        shared.set_status("Could not read that pack");
        return;
    };
    let old = spec.pieces.get(sel).cloned();
    let match_to = if no_match {
        None
    } else {
        old.as_ref()
            .and_then(|o| o.match_db.or_else(|| info.loudness.get(sel).copied()))
            .filter(|l| *l > -100.0)
    };
    if let Err(e) = pack::swap(&mut spec, sel, &d, piece, match_to) {
        shared.set_status(&e);
        return;
    }
    push_undo(shared);
    write_spec(shared, &spec);
    let was = old.map(|o| piece_label(shared, &o)).unwrap_or_default();
    shared.set_status(&format!(
        "{was} swapped for {}{}. Ctrl+Z undoes it",
        piece.replace('_', " "),
        if match_to.is_some() {
            " (level matched)"
        } else {
            ""
        }
    ));
}

fn save_kit(shared: &Shared) {
    let Some(mut spec) = current_spec(shared) else {
        return;
    };
    if spec.name.trim().is_empty() {
        spec.name = "My kit".into();
    }
    match pack::save(&spec) {
        Ok(p) => {
            shared.set_status(&format!(
                "Saved {} in your kits ({})",
                spec.name,
                p.parent()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default()
            ));
            with_browse(shared, |b| {
                b.kits = None;
                b.gen += 1;
            });
        }
        Err(e) => shared.set_status(&format!("Not saved: {e}")),
    }
}

// --------------------------------------------------------------- help

pub fn help(x: f32, y: f32, shared: &Shared) -> Option<String> {
    if swapping(shared) && LIST_R.contains(x, y) {
        let k = list_row(x, y)?;
        return Some(if k == 0 {
            "Back to the kits (Esc)".into()
        } else if x > LIST_R.right() - 50.0 {
            "Swap it in: same keys, output and trims".into()
        } else {
            "Hear it".into()
        });
    }
    if !active(shared) {
        return None;
    }
    if SAVE_R.contains(x, y) {
        return Some("Keep this kit in your kits".into());
    }
    if MATCH_R.contains(x, y) {
        return Some("Swaps come in as loud as before".into());
    }
    if AUD_R.contains(x, y) {
        return Some(PARAMS[AUDIENCE].help.to_string());
    }
    if (0..7).any(|i| char_r(i).contains(x, y)) && y < HEAD_Y {
        return Some("The pack's kit in another character".into());
    }
    if !(ROW0..ROW0 + ROWS as f32 * ROW).contains(&y) {
        return None;
    }
    let k = ((y - ROW0) / ROW) as usize;
    if let Some(col) = (0..7).find(|&c| cell_r(k, c).contains(x, y)) {
        return Some(
            match col {
                0 => "This drum's level in dB",
                1 => "Pitch in semitones",
                2 => "Its close mic left or right",
                3 => "Velocity curve: up plays harder",
                4 => "Room mic level (bottom: off)",
                5 => "Crushed mic level (bottom: off)",
                _ => "Far mic level (bottom: off)",
            }
            .into(),
        );
    }
    if x < PACK_X {
        return Some("Hear it and swap it".into());
    }
    Some("The pack it comes from (= level matched)".into())
}

pub fn look(h: &mut u64, shared: &Shared) {
    let (packs, done, _) = INDEX.poll();
    mix(h, packs.len() as u64);
    mix(h, done as u64);
    mix(h, with_browse(shared, |b| b.ds.gen));
    for s in [S_KIT, S_KITMAP, S_CHARACTER, S_KITSPEC] {
        for ch in shared.string(s).bytes() {
            mix(h, ch as u64);
        }
    }
    let _ = NONE;
}
