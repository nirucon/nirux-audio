//! Drum mode of the Edit view (HITS): the notes of a drum track as hits
//! on named rows, one grid long each, drawn as diamonds shaded by their
//! velocity. A click draws or deletes a hit, a drag along a row draws (or
//! deletes) a run, Alt+click accents. ALL DRUMS shows every HITS track in
//! one grid, a row per track and key (one NIRUSAMPLE per drum, as in
//! REAPER), and a gesture there is one undo step over all their clips.
//!
//! The hits stay real notes (`Note`, one grid long): exports and the
//! REAPER project see notes. A track is in HITS when its `DrumView` says
//! so, or by itself for the drum machines and NIRUSAMPLE slices or drums
//! (`Track::hits`).
use super::edit::{key_name, snap_beat, track_color, Drag, EditView, BAND_START};
use super::edit_draw::{cut, fast_rect, grid_lines, note_color};
use super::view::{Action, Ctx, Mouse, MouseEv};
use crate::model::{
    clip_end, state_param, Clip, ClipData, DrumView, HitsMode, MidiTake, Note, Track, TrackKind,
};
use crate::ops::{Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::TextEdit;
use niruaudio::gui::theme::Rgb;

/// A plain hit's velocity and an accent's.
pub const HIT_VEL: u8 = 100;
pub const ACCENT_VEL: u8 = 127;
/// Velocities from this up are drawn as accents.
pub const ACCENT_FROM: u8 = 120;
/// NIRUSAMPLE's first slice key (C1).
const SLICE_KEY: u8 = 24;
/// Row heights (logical pixels).
const ROW_MIN: f32 = 18.0;
const ROW_MAX: f32 = 30.0;
/// A few rows (up to `FEW`) stand taller (1.6.3 edmix: 48, was 42;
/// 1.17: 72, and up to `ROW_MAX_VERY_FEW` for four rows or fewer, so a
/// few drums fill the height instead of leaving most of it empty).
pub(super) const ROW_MAX_FEW: f32 = 72.0;
const ROW_MAX_VERY_FEW: f32 = 96.0;
const FEW: usize = 8;
/// Rows a wheel click (or a smooth scroll of the same size) moves.
pub(super) const WHEEL_ROWS: f32 = 3.0;

/// One row of the drum grid: a key of a track, written in one clip.
#[derive(Clone, Debug, PartialEq)]
pub struct DrumRow {
    pub track: u32,
    /// The clip the row writes in (None: the track has none there yet;
    /// the first hit makes one).
    pub clip: Option<u32>,
    pub key: u8,
    pub name: String,
    pub color: u8,
    // 1.16 drummer
    /// The limb group (cymbals, drums, feet) of a kit's row.
    pub group: Option<crate::drummer::Group>,
}

/// Drum edits sent and not back from the engine yet.
#[derive(Clone, Debug)]
pub(super) struct DrumPending {
    version: u64,
    /// The project's clips when the edit was sent (by id).
    bases: Vec<Clip>,
    /// How many clips the project had (a new clip arrives).
    count: usize,
    clips: Vec<(u32, Clip)>,
}

fn clip_count(ctx: &Ctx) -> usize {
    ctx.project.tracks.iter().map(|t| t.clips.len()).sum()
}

/// A track's row names: the user's, the instrument's pads, the slices.
fn row_name(t: &Track, key: u8) -> String {
    if let Some(n) = t.drum.names.get(&key) {
        return n.clone();
    }
    // 1.17 roles: the kit map DRUMMER keeps names the drum.
    if let Some(slot) = t
        .drum
        .roles
        .get(&key)
        .and_then(|s| crate::drummer::Slot::parse(s))
    {
        return slot.label();
    }
    let entry = t
        .instrument
        .as_ref()
        .and_then(|s| crate::plugins::find(&s.plugin));
    if let Some(n) = entry.and_then(|e| e.note_names.iter().find(|(k, _)| *k == key)) {
        // "36 Kick" (NIRUDRUMS writes the key first): the name.
        let name = n.1.trim_start_matches(|c: char| c.is_ascii_digit()).trim();
        return if name.is_empty() { n.1 } else { name }.to_uppercase();
    }
    if slices(t).is_some() && key >= SLICE_KEY {
        return format!("SLICE {}", key - SLICE_KEY + 1);
    }
    // NIRUSAMPLE with one sample: its name; played on other keys than the
    // root (Keys trigger), with the semitones.
    if let Some((name, root)) = sample_name(t) {
        return match root {
            Some(r) if r != key => format!("{name} {:+}", key as i32 - r as i32),
            _ => name,
        };
    }
    // 1.17 roles: a drum kit's row says the drum (General MIDI), not a
    // note name; the note and its number are in the row's corner.
    role_name(t, key).unwrap_or_else(|| key_name(key))
}

// 1.17 roles
/// The General MIDI drum of `key` on a kit's rows ("KICK", "SNARE",
/// "HAT CLOSED"); None for pad machines, slices and other instruments.
pub(super) fn role_name(t: &Track, key: u8) -> Option<String> {
    if !limb_rows(t) {
        return None;
    }
    crate::drummer::gm_slot(key).map(|s| s.label())
}

/// The row's small corner text: the note name and its number ("C2 36").
pub(super) fn key_tag(key: u8) -> String {
    format!("{} {key}", key_name(key))
}

/// NIRUSAMPLE's sample (its file name, upper case) and the key it plays
/// at its own pitch (None: the Drum trigger plays it so on every key).
fn sample_name(t: &Track) -> Option<(String, Option<u8>)> {
    let s = t.instrument.as_ref().filter(|s| s.plugin == "nirusample")?;
    let path = s
        .state
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == "string.sample").then(|| v.trim().trim_matches('"').to_string())
        })?;
    let stem = std::path::Path::new(&path)
        .file_stem()?
        .to_string_lossy()
        .trim()
        .to_string();
    if stem.is_empty() {
        return None;
    }
    let name: String = stem.replace(['_', '-'], " ").to_uppercase();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if state_param(&s.state, "trigger") == Some("Drum") {
        return Some((name, None));
    }
    let root = state_param(&s.state, "root").and_then(|r| (0..128u8).find(|&k| key_name(k) == r));
    Some((name, Some(root.unwrap_or(60))))
}

/// NIRUSAMPLE in Slice mode: its number of slices.
fn slices(t: &Track) -> Option<u8> {
    let s = t.instrument.as_ref().filter(|s| s.plugin == "nirusample")?;
    if state_param(&s.state, "mode") != Some("Slice") {
        return None;
    }
    Some(
        state_param(&s.state, "slices")
            .and_then(|v| v.parse().ok())
            .unwrap_or(16u8)
            .min(64),
    )
}

/// The instrument names its rows (pads or slices).
fn named_rows(t: &Track) -> bool {
    slices(t).is_some()
        || t.instrument
            .as_ref()
            .and_then(|s| crate::plugins::find(&s.plugin))
            .is_some_and(|e| !e.note_names.is_empty())
}

/// The rows a track offers when every row shows: its pads, its slices,
/// or two octaves of pads from C2.
fn candidate_keys(t: &Track) -> Vec<u8> {
    let entry = t
        .instrument
        .as_ref()
        .and_then(|s| crate::plugins::find(&s.plugin));
    if let Some(e) = entry.filter(|e| !e.note_names.is_empty()) {
        return e.note_names.iter().map(|n| n.0).collect();
    }
    if let Some(n) = slices(t) {
        return (0..n).map(|i| SLICE_KEY + i).collect();
    }
    // 1.7.0 timing: one sample on the Keys trigger: its root, where it
    // plays at its own pitch (on other keys it would be pitched and
    // slower: late). Rows of keys already played stay.
    if let Some((_, Some(root))) = sample_name(t) {
        return vec![root];
    }
    (36..=51).collect()
}

// 1.7.0 timing
/// USED ROWS of a one-sample NIRUSAMPLE on the Keys trigger keep its root
/// row (where it plays at its own pitch).
fn with_root(t: &Track, mut used: Vec<u8>) -> Vec<u8> {
    if let Some(root) = sample_root(t) {
        used.push(root);
    }
    used
}

/// NIRUSAMPLE with one sample on the Keys trigger: the key it plays at its
/// own pitch (`super::drumhint`).
pub(super) fn sample_root(t: &Track) -> Option<u8> {
    sample_name(t).and_then(|(_, r)| r)
}

/// The key a hit of a one-sound track goes to with no notes yet: a drum
/// machine's first pad, NIRUSAMPLE's root on the Keys trigger (1.7.0),
/// else C4 (NIRUSAMPLE's Drum trigger plays its own pitch on any key).
// 1.16 drummer
/// Whether a track's rows are a drum kit's, in limb order: NIRUDRUMS, a
/// MIDI track that NIRUSAMPLE piece tracks play (or no instrument),
/// rows DRUMMER wrote or named drum rows; not slices, one sample or a
/// pad machine with its own layout.
pub(super) fn limb_rows(t: &Track) -> bool {
    if !t.drum.roles.is_empty() {
        return true;
    }
    if slices(t).is_some() || sample_root(t).is_some() {
        return false;
    }
    match t.instrument.as_ref().map(|s| s.plugin.as_str()) {
        Some("nirudrums") | None => true,
        Some("nirupulse") | Some("nirubeat") => false,
        Some(_) => !t.drum.names.is_empty() && t.auto_hits(),
    }
}

fn default_key(t: &Track) -> u8 {
    if let Some(root) = sample_root(t) {
        return root;
    }
    if t.auto_hits() && slices(t).is_none() {
        let k = candidate_keys(t);
        if t.instrument
            .as_ref()
            .is_some_and(|s| crate::model::DRUM_PLUGINS.contains(&s.plugin.as_str()))
        {
            return k.first().copied().unwrap_or(36);
        }
    }
    60
}

fn used_keys(c: Option<&Clip>) -> Vec<u8> {
    let mut v: Vec<u8> = c
        .and_then(|c| c.midi())
        .map(|t| t.notes.iter().map(|n| n.2).collect())
        .unwrap_or_default();
    v.sort_unstable();
    v.dedup();
    v
}

/// The clip length grows to the bar line after its last hit.
fn grow(c: &mut Clip, ctx: &Ctx) {
    let start = c.start;
    if let ClipData::Midi { len, takes, looped } = &mut c.data {
        let take = c.take.min(takes.len().saturating_sub(1));
        let end = takes
            .get(take)
            .map(|t| t.notes.iter().fold(0.0f64, |a, n| a.max(n.end())))
            .unwrap_or(0.0);
        if looped.is_none() && end > *len + 1e-9 {
            *len = ctx.tm.next_bar_line(start + end) - start;
        }
    }
}

impl EditView {
    /// The shown clip is MIDI on a track in HITS.
    pub(super) fn hits_on(&self, ctx: &Ctx) -> bool {
        self.clip(ctx).is_some_and(|c| c.is_midi()) && self.track(ctx).is_some_and(|t| t.hits())
    }

    /// NOTES or HITS for the shown track (Shift+D): one undo step.
    pub(super) fn toggle_hits(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(t) = self.track(ctx) else {
            return;
        };
        let on = !t.hits();
        let mut d = t.drum.clone();
        d.mode = if on == t.auto_hits() {
            HitsMode::Auto
        } else if on {
            HitsMode::Hits
        } else {
            HitsMode::Notes
        };
        self.set_drum(t.id, d, ctx, out);
        if on && super::drumhint::to_drum(t, out) {
            return;
        }
        out.push(Action::Say(
            if on {
                "Drum hits (Shift+D: notes)"
            } else {
                "Notes (Shift+D: drum hits)"
            }
            .into(),
        ));
    }

    /// Only the rows with hits, or every row.
    pub(super) fn toggle_used_rows(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        let used = self.drum_used_rows(ctx);
        if let Some(t) = self.track(ctx) {
            let mut d = t.drum.clone();
            d.only_used = !used;
            d.all_rows = used;
            self.set_drum(t.id, d, ctx, out);
        }
    }

    /// USED ROWS: chosen, or by default when the clip had hits as it was
    /// first shown (so the first hit in an empty clip keeps every row) and
    /// the rows have no names of their own (a drum machine's pads and
    /// NIRUSAMPLE's slices all show: they are the kit).
    pub(super) fn drum_used_rows(&self, ctx: &Ctx) -> bool {
        let Some(t) = self.track(ctx) else {
            return false;
        };
        if t.drum.only_used || t.drum.all_rows {
            return t.drum.only_used;
        }
        if named_rows(t) {
            return false;
        }
        let Some(shown) = self.clip(ctx) else {
            return false;
        };
        match self.drum_auto {
            Some((id, had)) if id == shown.id => had,
            _ => !used_keys(Some(shown)).is_empty(),
        }
    }

    /// Remember whether the shown clip has hits as it is first shown.
    pub(super) fn drum_auto_note(&mut self, ctx: &Ctx) {
        let Some(shown) = self.clip(ctx) else {
            return;
        };
        if self.drum_auto.is_none_or(|(id, _)| id != shown.id) {
            self.drum_auto = Some((shown.id, !used_keys(Some(shown)).is_empty()));
        }
    }

    fn set_drum(&mut self, id: u32, d: DrumView, _ctx: &Ctx, out: &mut Vec<Action>) {
        self.drum_scroll = 0.0;
        out.push(Action::Op(Op::SetTrack {
            id,
            field: TrackField::Drum(d),
        }));
        out.push(Action::Redraw);
    }

    /// The clip a row reads and writes: the gesture's copy, a sent edit,
    /// the shown clip, the project's.
    pub(super) fn row_clip(&self, ctx: &Ctx, track: u32, id: Option<u32>) -> Option<Clip> {
        let wanted =
            |t: u32, c: &Clip| t == track && (Some(c.id) == id || (id.is_none() && c.id == 0));
        if let Some((_, c)) = self.drum_work.iter().find(|(t, c)| wanted(*t, c)) {
            return Some(c.clone());
        }
        if let Some(p) = &self.drum_pending {
            if let Some((_, c)) = p.clips.iter().find(|(t, c)| wanted(*t, c)) {
                return Some(c.clone());
            }
        }
        let id = id?;
        if Some(id) == ctx.ui.edit_clip {
            return self.clip(ctx).cloned();
        }
        ctx.project.find_clip(id).map(|(_, c)| c.as_ref().clone())
    }

    /// A drum edit came back (or something else changed the clips).
    pub(super) fn drum_sync(&mut self, ctx: &Ctx) {
        let Some(p) = &self.drum_pending else {
            return;
        };
        let changed = p.bases.iter().any(|b| {
            ctx.project
                .find_clip(b.id)
                .is_none_or(|(_, c)| c.as_ref() != b)
        });
        if changed || clip_count(ctx) != p.count || ctx.version > p.version + 90 {
            self.drum_pending = None;
        }
    }

    /// The rows of the grid, top down.
    pub fn drum_rows(&self, ctx: &Ctx) -> Vec<DrumRow> {
        let Some(me) = self.track(ctx) else {
            return Vec::new();
        };
        let Some(shown) = self.clip(ctx) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        if !self.kit {
            let c = self.row_clip(ctx, me.id, Some(shown.id));
            let used = used_keys(c.as_ref());
            let only_used = self.drum_used_rows(ctx) && !used.is_empty();
            let mut keys = if only_used {
                with_root(me, used)
            } else {
                let mut k = candidate_keys(me);
                k.extend(used);
                k
            };
            // 1.16 drummer: every row of a kit the track plays.
            if !only_used && limb_rows(me) {
                if let Some(kit) = self
                    .drummer_kit(ctx)
                    .filter(|k| k.from != crate::drummer::KitFrom::Gm)
                {
                    keys.extend(kit.rows.iter().map(|r| r.0));
                }
            }
            keys.sort_unstable_by(|a, b| b.cmp(a));
            keys.dedup();
            // 1.16 drummer: a kit's rows by limb: cymbals, hi-hat and
            // ride at the top, snare and toms, kick and pedal at the
            // bottom.
            let groups = if limb_rows(me) {
                let used = used_keys(c.as_ref());
                let g = self.drummer_order(ctx, &mut keys, |k| row_name(me, k));
                // A whole kit shows its main rows: the rare ways to play
                // (chokes, flams, a second key of a drum) only when they
                // have hits or a name, or with every row chosen.
                let mut kept = Vec::new();
                let mut kg = Vec::new();
                for (k, (gr, rare)) in keys.iter().zip(g) {
                    let show = !rare
                        || only_used
                        || me.drum.all_rows
                        || used.contains(k)
                        || me.drum.names.contains_key(k);
                    if show {
                        kept.push(*k);
                        kg.push(gr);
                    }
                }
                keys = kept;
                kg
            } else {
                vec![None; keys.len()]
            };
            let kit = groups
                .iter()
                .any(|g| g.is_some())
                .then(|| self.drummer_kit(ctx))
                .flatten();
            for (key, group) in keys.into_iter().zip(groups) {
                let name = match (&kit, me.drum.names.get(&key)) {
                    (_, Some(n)) => n.clone(),
                    (Some(k), None) if k.from != crate::drummer::KitFrom::Gm => k
                        .name(key)
                        .map(str::to_string)
                        .unwrap_or_else(|| row_name(me, key)),
                    _ => row_name(me, key),
                };
                rows.push(DrumRow {
                    track: me.id,
                    clip: Some(shown.id),
                    key,
                    name,
                    color: me.color,
                    group,
                });
            }
            return rows;
        }
        // Every HITS track, a row per key it plays there.
        let (s0, s1) = (shown.start, clip_end(shown, ctx.tm));
        for t in ctx.project.tracks.iter() {
            if t.kind != TrackKind::Instrument || !(t.hits() || t.id == me.id) {
                continue;
            }
            let id = if t.id == me.id {
                Some(shown.id)
            } else {
                let over: Vec<&std::sync::Arc<Clip>> = t
                    .clips
                    .iter()
                    .filter(|c| {
                        c.is_midi() && c.start < s1 - 1e-9 && clip_end(c, ctx.tm) > s0 + 1e-9
                    })
                    .collect();
                over.iter()
                    .find(|c| (c.start - s0).abs() < 1e-9)
                    .or(over.first())
                    .map(|c| c.id)
            };
            let c = self.row_clip(ctx, t.id, id);
            let mut keys = used_keys(c.as_ref());
            if keys.is_empty() {
                keys.push(default_key(t));
            }
            keys.reverse();
            let many = keys.len() > 1;
            for key in keys {
                let name = match t.drum.names.get(&key) {
                    Some(n) => n.clone(),
                    None if many => {
                        format!("{} · {}", super::widgets::track_name(t), row_name(t, key))
                    }
                    None => super::widgets::track_name(t),
                };
                rows.push(DrumRow {
                    track: t.id,
                    clip: id,
                    key,
                    name,
                    color: t.color,
                    group: None,
                });
            }
        }
        rows
    }

    // 1.17 loop ghosts
    /// The hits drawn dimmed around the shown clip: its loop's repeats
    /// (the source's hits again) and the track's other clips in view, as
    /// (where the notes start, the note, how strong).
    fn drum_ghosts(&self, ctx: &Ctx, shown: &Clip) -> Vec<(f64, Note, f32)> {
        let mut v = Vec::new();
        if self.kit {
            return v;
        }
        if let (Some(src), Some(t)) = (shown.loop_len(), shown.midi()) {
            for p in super::edit::loopghost::passes(shown)
                .iter()
                .filter(|p| p.k > 1)
            {
                for n in t.notes.iter().filter(|n| n.0 < src && p.from + n.0 < p.to) {
                    v.push((p.from, *n, 0.55));
                }
            }
        }
        let roll = self.geo.roll;
        let (b0, b1) = (self.beat_at(roll.x), self.beat_at(roll.right()));
        for gc in super::edit::loopghost::neighbours(self, ctx, b0, b1) {
            if let Some(t) = gc.played_midi() {
                v.extend(t.notes.into_iter().map(|n| (gc.start, n, 0.4)));
            }
        }
        v
    }

    // ----- geometry -----

    pub(super) fn drum_row_h(&self, n: usize) -> f32 {
        // A few rows (USED ROWS of a one-sound drum) may stand taller.
        let max = if n <= 4 {
            ROW_MAX_VERY_FEW
        } else if n <= FEW {
            ROW_MAX_FEW
        } else {
            ROW_MAX
        };
        (self.geo.roll.h / n.max(1) as f32).clamp(ROW_MIN, max)
    }

    fn clamp_drum(&mut self, n: usize) {
        let vis = self.geo.roll.h / self.drum_row_h(n);
        self.drum_scroll = self.drum_scroll.clamp(0.0, (n as f32 - vis).max(0.0));
    }

    pub(super) fn drum_row_y(&self, i: usize, n: usize) -> f32 {
        self.geo.roll.y + (i as f32 - self.drum_scroll) * self.drum_row_h(n)
    }

    pub(super) fn drum_row_at(&self, y: f32, n: usize) -> Option<usize> {
        let r = self.geo.roll;
        if y < r.y || y >= r.bottom() {
            return None;
        }
        let i = ((y - r.y) / self.drum_row_h(n) + self.drum_scroll).floor();
        (i >= 0.0 && (i as usize) < n).then_some(i as usize)
    }

    /// The grid line nearest x (the diamonds sit on the lines): hits are
    /// always on the grid.
    fn cell_at(&self, ctx: &Ctx, x: f32) -> f64 {
        snap_beat(ctx.tm, self.beat_at(x), self.grid(ctx), false)
    }

    /// The hit of `row` in the cell starting at `b` (index in the take).
    fn hit_in(&self, c: &Clip, key: u8, b: f64, grid: f64) -> Option<usize> {
        let t = c.midi()?;
        t.notes.iter().position(|n| {
            let s = c.start + n.0;
            n.2 == key && s >= b - grid * 0.5 && s < b + grid * 0.5
        })
    }

    /// The working copy of a row's clip for a gesture (a new clip when
    /// the track has none there: as long as the shown one).
    fn work_clip(&mut self, ctx: &Ctx, row: &DrumRow) -> Option<usize> {
        let found = self.drum_work.iter().position(|(t, c)| {
            *t == row.track && (Some(c.id) == row.clip || (row.clip.is_none() && c.id == 0))
        });
        if found.is_some() {
            return found;
        }
        let c = match self.row_clip(ctx, row.track, row.clip) {
            Some(c) => c,
            None => {
                let shown = self.clip(ctx)?;
                Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start: shown.start,
                    name: String::new(),
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        looped: None,
                        len: clip_end(shown, ctx.tm) - shown.start,
                        takes: vec![MidiTake::default()],
                    },
                }
            }
        };
        self.drum_work.push((row.track, c));
        Some(self.drum_work.len() - 1)
    }

    /// Draw (or with `erase` delete) the hit of `row` in the cell at `b`.
    /// `accent`: an accented hit. Returns whether anything changed.
    fn drum_put(&mut self, ctx: &Ctx, row: &DrumRow, b: f64, erase: bool, accent: bool) -> bool {
        let grid = self.grid(ctx);
        let Some(w) = self.work_clip(ctx, row) else {
            return false;
        };
        let at = self.hit_in(&self.drum_work[w].1, row.key, b, grid);
        // 1.17 human velocities: a player's velocity for a plain hit
        // (VEL 100 or another fixed one when HUMAN is off).
        let human = (!accent && self.vel_human)
            .then(|| ctx.project.track(row.track))
            .flatten()
            .map(|t| {
                let seed = self.drum_work[w].1.id as u64 ^ (row.track as u64) << 32;
                crate::humanvel::for_hit(
                    ctx.project,
                    ctx.tm,
                    t,
                    row.key,
                    b,
                    crate::humanvel::Class::Normal,
                    seed,
                )
            });
        let vel = if accent {
            ACCENT_VEL
        } else {
            human.unwrap_or(self.hit_vel)
        };
        let c = &mut self.drum_work[w].1;
        let start = c.start;
        let src = match &c.data {
            ClipData::Midi {
                looped: Some(src), ..
            } => Some(*src),
            _ => None,
        };
        let Some(t) = c.midi_mut() else {
            return false;
        };
        match (at, erase) {
            (Some(i), true) => {
                t.notes.remove(i);
                true
            }
            (None, false) => {
                let rel = b - start;
                // Before the clip, or past a looped clip's source: no.
                if rel < -1e-9 || src.is_some_and(|s| rel >= s - 1e-9) {
                    return false;
                }
                let chan = t.notes.first().map(|n| n.ch()).unwrap_or(0);
                t.notes
                    .push(Note(rel.max(0.0), grid, row.key, vel, chan.into()));
                t.sort();
                true
            }
            _ => false,
        }
    }

    // ----- events -----

    /// A press in the rows or the grid (None: not drum mode's).
    pub(super) fn drum_down(
        &mut self,
        button: u8,
        double: bool,
        m: &Mouse,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> Option<bool> {
        let (x, y) = (m.x, m.y);
        let g = self.geo.clone();
        if !g.keys.contains(x, y) && !g.roll.contains(x, y) {
            return None;
        }
        let rows = self.drum_rows(ctx);
        let Some(i) = self.drum_row_at(y, rows.len()) else {
            return Some(true);
        };
        let row = rows[i].clone();
        let me = self.track(ctx).map(|t| t.id);
        if g.keys.contains(x, y) {
            if button == 1 && double {
                let ry = self.drum_row_y(i, rows.len());
                let rr = R::new(
                    g.keys.x + 8.0,
                    ry + 1.0,
                    g.keys.w - 12.0,
                    self.drum_row_h(rows.len()) - 2.0,
                );
                let mut ed = TextEdit::new(&row.name).with_max_len(24);
                ed.select_all();
                self.drum_rename = Some((row.track, row.key, ed, rr));
            } else if button == 1 && Some(row.track) == me {
                self.audition_short(row.key, ctx, out);
            }
            out.push(Action::Redraw);
            return Some(true);
        }
        if button != 1 && button != 3 {
            return Some(true);
        }
        let b = self.cell_at(ctx, x);
        let grid = self.grid(ctx);
        let existing = self
            .row_clip(ctx, row.track, row.clip)
            .and_then(|c| self.hit_in(&c, row.key, b, grid).map(|n| (c, n)));
        self.drum_work.clear();
        // 1.7.0 edit: the selection with the mouse. The shown clip's hits
        // are the ones that can be selected.
        let mine = Some(row.track) == me && row.clip.is_some() && row.clip == ctx.ui.edit_clip;
        let mine_hit = existing.as_ref().filter(|_| mine).map(|e| e.1);
        if button == 1 && m.mods.ctrl {
            // Ctrl+drag: a band over rows and cells (Ctrl+Shift adds);
            // Ctrl+click on a hit: in or out of the selection.
            let prev = if m.mods.shift {
                self.sel.clone()
            } else {
                Vec::new()
            };
            self.drag = Some(Drag::HitBand {
                x0: x,
                y0: y,
                x1: x,
                y1: y,
                prev,
                live: false,
                toggle: mine_hit,
            });
            return Some(true);
        }
        if let Some(n) = mine_hit.filter(|n| button == 1 && self.sel.contains(n)) {
            // A selected hit: a drag moves the selection (Alt copies);
            // a click without a move stays a click.
            if let Some((c, _)) = existing {
                self.drag = Some(Drag::HitMove {
                    x0: x,
                    y0: y,
                    base: c,
                    sel: self.sel.clone(),
                    hit: n,
                    row: i,
                    copy: m.mods.alt,
                    moved: false,
                });
                return Some(true);
            }
        }
        if button == 1 && m.mods.alt {
            // Accent on or off (a new hit: an accented one).
            if let Some((_, n)) = existing {
                self.drum_accent(ctx, &row, n);
                self.drum_commit(ctx, out);
                out.push(Action::Redraw);
                return Some(true);
            }
        }
        let erase = button == 3 || existing.is_some();
        let accent = button == 1 && m.mods.alt;
        if self.drum_put(ctx, &row, b, erase, accent) && !erase && Some(row.track) == me {
            self.audition_short(row.key, ctx, out);
        }
        self.drag = Some(Drag::Hits {
            row: i,
            erase,
            accent,
            last: b,
        });
        out.push(Action::Redraw);
        Some(true)
    }

    /// A drag along the row: every cell passed gets a hit (or loses it).
    /// Into another row: that row's cell under the pointer too (a stroke
    /// down ALL DRUMS writes one hit per track, in one undo step).
    pub(super) fn drum_drag(&mut self, x: f32, y: f32, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(Drag::Hits {
            row,
            erase,
            accent,
            last,
        }) = self.drag.clone()
        else {
            return;
        };
        let rows = self.drum_rows(ctx);
        let Some(r) = rows.get(row).cloned() else {
            return;
        };
        let grid = self.grid(ctx);
        let b = self.cell_at(ctx, x).max(0.0);
        if let Some(now) = self.drum_row_at(y, rows.len()).filter(|&i| i != row) {
            let nr = rows[now].clone();
            self.drum_put(ctx, &nr, b, erase, accent);
            self.drag = Some(Drag::Hits {
                row: now,
                erase,
                accent,
                last: b,
            });
            out.push(Action::Redraw);
            return;
        }
        if (b - last).abs() < 1e-9 {
            return;
        }
        let n = ((b - last).abs() / grid).round() as i64;
        let dir = if b > last { 1.0 } else { -1.0 };
        for k in 1..=n.min(4096) {
            let cell = last + dir * k as f64 * grid;
            self.drum_put(ctx, &r, cell, erase, accent);
        }
        self.drag = Some(Drag::Hits {
            row,
            erase,
            accent,
            last: b,
        });
        out.push(Action::Redraw);
    }

    pub(super) fn drum_up(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        self.drag = None;
        self.drum_commit(ctx, out);
        out.push(Action::Redraw);
    }

    /// Hit `n` of `row` accented, or plain again (`hit_vel`).
    fn drum_accent(&mut self, ctx: &Ctx, row: &DrumRow, n: usize) {
        let Some(w) = self.work_clip(ctx, row) else {
            return;
        };
        let mut hv = self.hit_vel;
        // 1.17 human velocities: plain again is what a player would play.
        if self.vel_human {
            let c = &self.drum_work[w].1;
            if let (Some(t), Some(at)) = (
                ctx.project.track(row.track),
                c.midi().and_then(|m| m.notes.get(n)).map(|x| c.start + x.0),
            ) {
                let seed = c.id as u64 ^ (row.track as u64) << 32;
                hv = crate::humanvel::for_hit(
                    ctx.project,
                    ctx.tm,
                    t,
                    row.key,
                    at,
                    crate::humanvel::Class::Normal,
                    seed,
                );
            }
        }
        if let Some(note) = self.drum_work[w]
            .1
            .midi_mut()
            .and_then(|t| t.notes.get_mut(n))
        {
            note.3 = if note.3 >= ACCENT_FROM {
                hv
            } else {
                ACCENT_VEL
            };
        }
    }

    // 1.7.0 edit
    /// A frame of a HITS band or of the selected hits dragged.
    pub(super) fn hit_sel_drag(&mut self, m: &Mouse, ctx: &Ctx) {
        let (x, y) = (m.x, m.y);
        let Some(mut d) = self.drag.take() else {
            return;
        };
        let rows = self.drum_rows(ctx);
        let n = rows.len();
        let grid = self.grid(ctx);
        let shown = ctx.ui.edit_clip;
        let me = self.track(ctx).map(|t| t.id);
        let mine = |r: &DrumRow| Some(r.track) == me && r.clip.is_some() && r.clip == shown;
        match &mut d {
            Drag::HitBand {
                x0,
                y0,
                x1,
                y1,
                prev,
                live,
                ..
            } => {
                if *live || (x - *x0).abs() >= BAND_START || (y - *y0).abs() >= BAND_START {
                    *live = true;
                    *x1 = x;
                    *y1 = y;
                    let ra = self.drum_row_at(y0.min(y).max(self.geo.roll.y), n);
                    let rb = self.drum_row_at(y0.max(y).min(self.geo.roll.bottom() - 0.5), n);
                    let (c0, c1) = (self.cell_at(ctx, x0.min(x)), self.cell_at(ctx, x0.max(x)));
                    let keys: Vec<u8> = match (ra, rb) {
                        (Some(a), Some(b)) => (a..=b)
                            .filter(|&i| mine(&rows[i]))
                            .map(|i| rows[i].key)
                            .collect(),
                        _ => Vec::new(),
                    };
                    let mut s = prev.clone();
                    if let Some(c) = self.clip(ctx) {
                        if let Some(t) = c.midi() {
                            for (i, nt) in t.notes.iter().enumerate() {
                                let at = c.start + nt.0;
                                if keys.contains(&nt.2)
                                    && at >= c0 - grid * 0.5
                                    && at < c1 + grid * 0.5
                                    && !s.contains(&i)
                                {
                                    s.push(i);
                                }
                            }
                        }
                    }
                    s.sort_unstable();
                    self.sel = s;
                }
            }
            Drag::HitMove {
                x0,
                y0,
                base,
                sel,
                row,
                copy,
                moved,
                ..
            } => {
                if !*moved && (x - *x0).abs() < BAND_START && (y - *y0).abs() < BAND_START {
                    self.drag = Some(d);
                    return;
                }
                *moved = true;
                // Whole cells (an off-grid hit keeps its push or pull),
                // and rows of the same clip; Shift keeps to one of them.
                let mut db = ((self.beat_at(x) - self.beat_at(*x0)) / grid).round() * grid;
                let now = self
                    .drum_row_at(y.clamp(self.geo.roll.y, self.geo.roll.bottom() - 0.5), n)
                    .unwrap_or(*row);
                let mut dr = now as i64 - *row as i64;
                if m.mods.shift {
                    if (x - *x0).abs() > (y - *y0).abs() {
                        dr = 0;
                    } else {
                        db = 0.0;
                    }
                }
                let row_of = |k: u8| rows.iter().position(|r| mine(r) && r.key == k);
                let mut c = base.clone();
                if let Some(t) = c.midi_mut() {
                    let mut idx = sel.clone();
                    if *copy {
                        let n0 = t.notes.len();
                        let copies: Vec<Note> = sel.iter().map(|&i| t.notes[i]).collect();
                        t.notes.extend(copies);
                        idx = (n0..t.notes.len()).collect();
                    }
                    // Every hit must land on a row of this clip, or none
                    // changes rows.
                    let to: Option<Vec<u8>> = idx
                        .iter()
                        .map(|&i| {
                            let r = row_of(t.notes[i].2)? as i64 + dr;
                            let r = rows.get(usize::try_from(r).ok()?)?;
                            mine(r).then_some(r.key)
                        })
                        .collect();
                    if let Some(keys) = to.filter(|_| dr != 0) {
                        for (&i, k) in idx.iter().zip(keys) {
                            t.notes[i].2 = k;
                        }
                    }
                    self.sel = crate::midiedit::nudge(t, &idx, db, 0);
                }
                self.preview = Some(c);
            }
            _ => {}
        }
        self.drag = Some(d);
    }

    /// The end of a HITS band or move: a Ctrl+click toggles its hit, a
    /// click on a selected hit is a click (delete; Alt: the accent).
    pub(super) fn hit_sel_up(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        let d = self.drag.take();
        let preview = self.preview.take();
        match d {
            Some(Drag::HitBand {
                live: false,
                toggle: Some(n),
                ..
            }) => {
                if let Some(p) = self.sel.iter().position(|&i| i == n) {
                    self.sel.remove(p);
                } else {
                    self.sel.push(n);
                    self.sel.sort_unstable();
                }
            }
            Some(Drag::HitMove { moved: true, .. }) => {
                if let Some(c) = preview {
                    self.commit(c, ctx, out);
                }
            }
            Some(Drag::HitMove {
                moved: false,
                base,
                hit,
                row,
                copy,
                ..
            }) => {
                let rows = self.drum_rows(ctx);
                if let (Some(r), Some(nt)) = (
                    rows.get(row).cloned(),
                    base.midi().and_then(|t| t.notes.get(hit)).copied(),
                ) {
                    self.drum_work.clear();
                    if copy {
                        self.drum_accent(ctx, &r, hit);
                    } else {
                        let b = self.cell_at(ctx, self.x_of(base.start + nt.0));
                        self.drum_put(ctx, &r, b, true, false);
                    }
                    self.drum_commit(ctx, out);
                }
            }
            _ => {}
        }
        out.push(Action::Redraw);
    }

    /// The gesture's clips become one Op (a Batch over several tracks).
    pub(super) fn drum_commit(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        let work = std::mem::take(&mut self.drum_work);
        if work.is_empty() {
            return;
        }
        let shown = ctx.ui.edit_clip;
        // 1.7.0 edit: the selection stays on its hits when hits came or
        // went before them.
        if let (Some(old), Some(new)) = (
            self.clip(ctx).and_then(|c| c.midi()),
            work.iter()
                .find(|(_, c)| Some(c.id) == shown)
                .and_then(|(_, c)| c.midi()),
        ) {
            self.sel = keep_sel(old, new, &self.sel);
        }
        if work.len() == 1 && work[0].1.id != 0 && Some(work[0].1.id) == shown {
            // Only the shown clip: the usual edit (its local copy too).
            self.commit(work[0].1.clone(), ctx, out);
            return;
        }
        let mut ops = Vec::new();
        let mut bases = Vec::new();
        let mut kept = Vec::new();
        for (track, mut c) in work {
            grow(&mut c, ctx);
            if c.id == 0 {
                if c.midi().is_some_and(|t| !t.notes.is_empty()) {
                    ops.push(Op::AddClip {
                        track,
                        clip: c.clone(),
                    });
                    kept.push((track, c));
                }
                continue;
            }
            let base = ctx.project.find_clip(c.id).map(|(_, b)| b.as_ref().clone());
            if base.as_ref() == Some(&c) {
                continue;
            }
            ops.push(Op::SetClip { clip: c.clone() });
            bases.extend(base);
            kept.push((track, c));
        }
        let op = match ops.len() {
            0 => return,
            1 => ops.pop().expect("one op"),
            _ => Op::Batch { ops },
        };
        out.push(Action::Op(op));
        self.drum_pending = Some(DrumPending {
            version: ctx.version,
            bases,
            count: clip_count(ctx),
            clips: kept,
        });
    }

    /// Rows scroll with the wheel: three rows a click (1.16.1; a big kit
    /// such as one of 70 drums was slow at one).
    pub(super) fn drum_wheel(&mut self, d: f32, ctx: &Ctx) {
        self.drum_scroll_by(-d * WHEEL_ROWS, ctx);
    }

    /// The rows move down by `rows` (up when negative), kept in range.
    pub(super) fn drum_scroll_by(&mut self, rows: f32, ctx: &Ctx) {
        let n = self.drum_rows(ctx).len();
        self.drum_n = n;
        self.drum_scroll += rows;
        self.clamp_drum(n);
    }

    /// PgUp/PgDn: a page of rows (all but one row of what is shown).
    pub(super) fn drum_page(&mut self, dir: f32, ctx: &Ctx) {
        let n = self.drum_rows(ctx).len();
        let vis = self.geo.roll.h / self.drum_row_h(n);
        self.drum_scroll_by(dir * (vis - 1.0).max(1.0), ctx);
    }

    /// The rows shown in the grid now (for the scroll bar).
    pub(super) fn drum_visible(&self) -> f32 {
        self.geo.roll.h / self.drum_row_h(self.drum_n)
    }

    /// The scroll bar set the first row shown.
    pub(super) fn drum_scroll_to(&mut self, pos: f32) {
        self.drum_scroll = pos;
        self.clamp_drum(self.drum_n);
    }

    /// Keys of the row name field: Enter keeps the name, Escape drops it.
    pub(super) fn drum_rename_key(
        &mut self,
        k: &KeyEvent,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let Some((track, key, ed, _)) = &mut self.drum_rename else {
            return false;
        };
        match k.key {
            Some(Key::Escape) => self.drum_rename = None,
            Some(Key::Enter) => {
                let (track, key) = (*track, *key);
                let name = ed.text().trim().to_string();
                self.drum_rename = None;
                if let Some(t) = ctx.project.track(track) {
                    let mut d = t.drum.clone();
                    if name.is_empty() {
                        d.names.remove(&key);
                    } else {
                        d.names.insert(key, name);
                    }
                    if d != t.drum {
                        self.set_drum(track, d, ctx, out);
                    }
                }
            }
            _ => {
                super::record::edit_key(ed, k);
            }
        }
        out.push(Action::Redraw);
        true
    }

    // ----- drawing -----

    pub(super) fn draw_drum(&mut self, c: &mut Canvas, ctx: &Ctx, shown: &Clip) {
        self.drum_auto_note(ctx);
        let g = self.geo.clone();
        let pal = ctx.pal;
        let rows = self.drum_rows(ctx);
        let n = rows.len();
        self.drum_n = n;
        self.clamp_drum(n);
        let rh = self.drum_row_h(n);
        let (roll, kr) = (g.roll, g.keys);
        let stripe_a = pal
            .panel
            .mix(pal.inset, if pal.light { 0.15 } else { 0.35 });
        let stripe_b = stripe_a.mix(pal.inset, 0.35);
        fast_rect(c, kr, pal.chassis_lo, 1.0);
        fast_rect(c, roll, stripe_b, 1.0);
        let hover_row = self
            .hover
            .filter(|&(x, y)| kr.contains(x, y) || roll.contains(x, y))
            .and_then(|(_, y)| self.drum_row_at(y, n));
        let keep = c.clip;
        for (i, row) in rows.iter().enumerate() {
            let y = self.drum_row_y(i, n);
            if y + rh < roll.y || y > roll.bottom() {
                continue;
            }
            let col = if i % 2 == 0 { stripe_a } else { stripe_b };
            if let Some(r) = cut(R::new(roll.x, y, roll.w, rh - 1.0), roll) {
                fast_rect(c, r, col, 1.0);
            }
            if let Some(r) = cut(R::new(roll.x, y + rh - 1.0, roll.w, 1.0), roll) {
                fast_rect(c, r, pal.edge, 0.5);
            }
            // 1.16 drummer: a line between the limb groups, and the
            // group's name at the roll's right edge.
            if let Some(gr) = row.group {
                let first = i == 0 || rows[i - 1].group != row.group;
                if first {
                    if i > 0 {
                        let line = R::new(kr.x, y - 1.0, kr.w + roll.w, 2.0);
                        if let Some(r) = cut(line, R::new(kr.x, roll.y, kr.w + roll.w, roll.h)) {
                            fast_rect(c, r, pal.label, 0.55);
                        }
                    }
                    if y >= roll.y {
                        c.clip = Some(roll);
                        c.text(
                            Face::Sans,
                            7.5,
                            roll.right() - 6.0,
                            y + 2.0,
                            Align::Right,
                            pal.label,
                            0.75,
                            gr.label(),
                        );
                        c.clip = keep;
                    }
                }
            }
            // The row's name.
            let lr = R::new(kr.x, y, kr.w, rh);
            c.clip = Some(kr);
            if hover_row == Some(i) {
                fast_rect(c, R::new(lr.x, lr.y, lr.w, rh - 1.0), pal.accent, 0.10);
            }
            fast_rect(c, R::new(lr.x, lr.y + rh - 1.0, lr.w, 1.0), pal.edge, 0.7);
            let tcol = track_color(row.color, pal);
            c.rrect(R::new(lr.x + 3.0, y + 3.0, 3.0, rh - 7.0), 1.0, tcol, 0.9);
            let renaming =
                matches!(&self.drum_rename, Some((t, k, _, _)) if *t == row.track && *k == row.key);
            if renaming {
                let rr = R::new(lr.x + 8.0, y + 1.0, lr.w - 12.0, rh - 2.0);
                if let Some((_, _, ed, r)) = &mut self.drum_rename {
                    *r = rr;
                    super::widgets::on_top(rr.grow(2.0));
                    niruaudio::gui::textfield::draw_text_field(
                        c,
                        rr,
                        Some(ed),
                        "",
                        true,
                        true,
                        Default::default(),
                        pal,
                    );
                }
            } else {
                let size = (rh * 0.42).clamp(8.5, 11.0);
                super::widgets::text_in(
                    c,
                    R::new(
                        lr.x + 10.0,
                        y + (rh - size * 1.3) / 2.0,
                        lr.w - 52.0,
                        size * 1.3,
                    ),
                    Face::Sans,
                    size,
                    Align::Left,
                    pal.text,
                    1.0,
                    &row.name,
                );
                c.text(
                    Face::Sans,
                    8.0,
                    lr.right() - 6.0,
                    y + (rh - 10.0) / 2.0,
                    Align::Right,
                    pal.label,
                    0.9,
                    &key_tag(row.key),
                );
            }
            c.clip = keep;
        }
        c.clip = keep;
        fast_rect(c, R::new(kr.right() - 1.0, kr.y, 1.0, kr.h), pal.edge, 1.0);
        // Time grid.
        let grid = self.grid(ctx);
        let (b0, b1) = (self.beat_at(roll.x), self.beat_at(roll.right()));
        for (b, lvl) in grid_lines(ctx.tm, b0, b1, grid, self.ppb) {
            let x = self.x_of(b).round();
            let (col, a) = match lvl {
                0 => (pal.edge.mix(pal.label, 0.25), 0.95),
                1 => (pal.edge, 0.55),
                _ => (pal.edge, 0.25),
            };
            if let Some(r) = cut(R::new(x, roll.y, 1.0, roll.h), roll) {
                fast_rect(c, r, col, a);
            }
        }
        // Outside the shown clip.
        let (xs, xe) = (self.x_of(shown.start), self.x_of(clip_end(shown, ctx.tm)));
        let shade = if pal.light { 0.10 } else { 0.32 };
        for r in [
            R::new(roll.x, roll.y, xs - roll.x, roll.h),
            R::new(xe, roll.y, roll.right() - xe, roll.h),
        ] {
            if let Some(r) = cut(r, roll) {
                fast_rect(c, r, Rgb::BLACK, shade);
            }
        }
        // The hits.
        let cell_px = (grid * self.ppb as f64) as f32;
        let half = (rh * 0.34).min(cell_px * 0.42).max(3.0);
        let me = self.track(ctx).map(|t| t.id);
        c.clip = Some(roll);
        let mut cache: Vec<(u32, Option<u32>, Option<Clip>)> = Vec::new();
        // 1.17 loop ghosts: the shown clip's repeats and the track's
        // other clips, as hollow dimmed hits (read-only).
        let ghosts = self.drum_ghosts(ctx, shown);
        for (i, row) in rows.iter().enumerate() {
            let y = self.drum_row_y(i, n);
            if y + rh < roll.y || y > roll.bottom() {
                continue;
            }
            if Some(row.track) == me {
                let gcol = track_color(row.color, pal);
                let cy = y + rh / 2.0 - 0.5;
                let gh = half * 0.8;
                for (at, nt, a) in ghosts.iter().filter(|g| g.1 .2 == row.key) {
                    let x = self.x_of(at + nt.0);
                    if x + half < roll.x || x - half > roll.right() {
                        continue;
                    }
                    let ring = [
                        (x, cy - gh),
                        (x + gh, cy),
                        (x, cy + gh),
                        (x - gh, cy),
                        (x, cy - gh),
                    ];
                    c.polygon(&ring[..4], gcol, a * 0.45);
                    c.polyline(&ring, gcol, *a, 1.0);
                }
            }
            let clip = match cache.iter().find(|e| e.0 == row.track && e.1 == row.clip) {
                Some(e) => e.2.clone(),
                None => {
                    let cl = self.row_clip(ctx, row.track, row.clip);
                    cache.push((row.track, row.clip, cl.clone()));
                    cl
                }
            };
            let Some(cl) = clip else {
                continue;
            };
            let Some(t) = cl.midi() else {
                continue;
            };
            let base = track_color(row.color, pal);
            let cy = y + rh / 2.0 - 0.5;
            for (k, nt) in t.notes.iter().enumerate() {
                if nt.2 != row.key {
                    continue;
                }
                let x = self.x_of(cl.start + nt.0);
                if x + half < roll.x || x - half > roll.right() {
                    continue;
                }
                let sel = Some(row.track) == me && cl.id == shown.id && self.sel.contains(&k);
                let mut col = note_color(base, nt.3, pal);
                if sel {
                    // 1.7.0 edit: a selected hit stands out (lighter).
                    col = col.mix(Rgb::WHITE, 0.4);
                }
                let pts = [
                    (x, cy - half),
                    (x + half, cy),
                    (x, cy + half),
                    (x - half, cy),
                ];
                // A muted hit is an outline over a faint body; a hit with
                // a chance below 100 % fades with it (1.4).
                let alpha = if nt.muted() {
                    0.2
                } else if sel {
                    1.0
                } else {
                    0.45 + 0.55 * nt.chance() as f32 / 100.0
                };
                // 1.16 drummer: a ghost note (soft) is small and hollow.
                if nt.3 < super::edit::drummer::GHOST_BELOW && !sel {
                    let gh = half * 0.62;
                    let ring = [
                        (x, cy - gh),
                        (x + gh, cy),
                        (x, cy + gh),
                        (x - gh, cy),
                        (x, cy - gh),
                    ];
                    c.polygon(&ring[..4], col, alpha * 0.35);
                    c.polyline(&ring, col, alpha.max(0.7), 1.2);
                    continue;
                }
                c.polygon(&pts, col, alpha);
                if nt.muted() {
                    let mut ring = pts.to_vec();
                    ring.push(pts[0]);
                    c.polyline(&ring, col, 0.9, 1.0);
                }
                if nt.3 >= ACCENT_FROM || sel {
                    let ring = if sel { pal.accent } else { pal.text };
                    let o = half + if sel { 2.5 } else { 2.0 };
                    c.polyline(
                        &[
                            (x, cy - o),
                            (x + o, cy),
                            (x, cy + o),
                            (x - o, cy),
                            (x, cy - o),
                        ],
                        ring,
                        0.95,
                        if sel { 2.0 } else { 1.2 },
                    );
                }
            }
        }
        // 1.16 drummer: LIMB CHECK marks: a soft orange line and a dot
        // over the roll where two hands and two feet cannot play it.
        if !self.kit {
            let flags = self.limb_flags(ctx);
            let start = shown.start;
            let warn = pal.warn;
            for f in &flags {
                let x = self.x_of(start + f.at);
                if x < roll.x || x > roll.right() {
                    continue;
                }
                fast_rect(c, R::new(x - 0.5, roll.y, 1.0, roll.h), warn, 0.28);
                c.circle(x, roll.y + 5.0, 3.5, warn, 0.95);
            }
        }
        if !self.kit {
            self.draw_loop_labels(c, ctx, shown);
        }
        // 1.7.0 edit: the band of a Ctrl+drag.
        if let Some(Drag::HitBand {
            x0,
            y0,
            x1,
            y1,
            live: true,
            ..
        }) = &self.drag
        {
            let b = R::new(x0.min(*x1), y0.min(*y1), (x1 - x0).abs(), (y1 - y0).abs());
            if let Some(r) = cut(b, roll) {
                fast_rect(c, r, pal.accent, 0.12);
                c.rrect_stroke(r, 0.0, pal.accent, 0.9, 1.0);
            }
        }
        // 1.6.3 edmix: a few USED ROWS leave room; say where the rest are.
        let below = self.drum_row_y(n, n);
        if !self.kit && roll.bottom() - below > 90.0 && self.drum_used_rows(ctx) {
            c.text(
                Face::Sans,
                10.0,
                roll.cx(),
                below + 28.0,
                Align::Center,
                pal.label,
                0.55,
                "ROWS: USED shows the drums with hits. Click it for every drum (ROWS: ALL)",
            );
        }
        c.clip = keep;
        super::drumhint::draw(self, c, ctx);
    }
}

// 1.7.0 edit
/// The selection `sel` of take `old` in take `new` after hits were added
/// or deleted (the same notes, by place and key; their velocities may
/// have changed). The same number of notes: the same indices.
pub(super) fn keep_sel(old: &MidiTake, new: &MidiTake, sel: &[usize]) -> Vec<usize> {
    if old.notes.len() == new.notes.len() {
        return sel.to_vec();
    }
    let same = |a: &Note, b: &Note| a.0 == b.0 && a.1 == b.1 && a.2 == b.2 && a.4 == b.4;
    let mut v = Vec::new();
    for &i in sel {
        let Some(n) = old.notes.get(i) else {
            continue;
        };
        if let Some(j) = (0..new.notes.len()).find(|j| !v.contains(j) && same(n, &new.notes[*j])) {
            v.push(j);
        }
    }
    v.sort_unstable();
    v
}

/// The mouse events of drum mode in the roll (Some: taken).
pub(super) fn drum_mouse(
    v: &mut EditView,
    m: &Mouse,
    ctx: &Ctx,
    out: &mut Vec<Action>,
) -> Option<bool> {
    match m.ev {
        MouseEv::Down { button, double } => {
            if v.geo.items.iter().any(|(_, r)| r.contains(m.x, m.y)) {
                return None;
            }
            if let Some(t) = super::drumhint::down(v, m, ctx, out) {
                return Some(t);
            }
            v.drum_down(button, double, m, ctx, out)
        }
        MouseEv::Drag if matches!(v.drag, Some(Drag::Hits { .. })) => {
            v.drum_drag(m.x, m.y, ctx, out);
            Some(true)
        }
        MouseEv::Up { .. } if matches!(v.drag, Some(Drag::Hits { .. })) => {
            v.drum_up(ctx, out);
            Some(true)
        }
        MouseEv::Drag if matches!(v.drag, Some(Drag::HitBand { .. } | Drag::HitMove { .. })) => {
            v.hit_sel_drag(m, ctx);
            out.push(Action::Redraw);
            Some(true)
        }
        MouseEv::Up { .. }
            if matches!(v.drag, Some(Drag::HitBand { .. } | Drag::HitMove { .. })) =>
        {
            v.hit_sel_up(ctx, out);
            Some(true)
        }
        MouseEv::Wheel { dy, .. }
            if !m.mods.ctrl
                && !m.mods.shift
                && dy != 0.0
                && v.geo.keys.union(&v.geo.roll).contains(m.x, m.y) =>
        {
            v.drum_wheel(dy, ctx);
            out.push(Action::Redraw);
            Some(true)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_params_are_read_from_the_params_table() {
        let st = "format = \"x\"\npreset = \"Init\"\n\n[params]\nmode = \"Slice\"\nslices = \"8\"\ntrigger = \"Drum\"\n";
        assert_eq!(state_param(st, "mode"), Some("Slice"));
        assert_eq!(state_param(st, "slices"), Some("8"));
        assert_eq!(state_param(st, "preset"), None);
        let mut t = Track::new(1, "S", TrackKind::Instrument);
        t.instrument = Some(crate::model::Slot {
            id: 2,
            plugin: "nirusample".into(),
            state: st.into(),
            bypass: false,
        });
        assert!(t.auto_hits() && t.hits());
        assert_eq!(slices(&t), Some(8));
        assert_eq!(candidate_keys(&t), (24..32).collect::<Vec<u8>>());
        assert_eq!(row_name(&t, 26), "SLICE 3");
        t.drum.mode = HitsMode::Notes;
        assert!(!t.hits());
        t.drum.names.insert(26, "SNARE".into());
        assert_eq!(row_name(&t, 26), "SNARE");
    }

    #[test]
    fn a_track_with_drum_settings_round_trips_and_old_ones_load() {
        let mut t = Track::new(3, "KICK", TrackKind::Instrument);
        let plain = serde_json::to_string(&t).unwrap();
        assert!(!plain.contains("drum"), "{plain}");
        t.drum.mode = HitsMode::Hits;
        t.drum.names.insert(60, "BOOM".into());
        let j = serde_json::to_string(&t).unwrap();
        let back: Track = serde_json::from_str(&j).unwrap();
        assert_eq!(back.drum, t.drum);
        let old: Track = serde_json::from_str(&plain).unwrap();
        assert!(old.drum.is_default());
    }

    /// 1.17 roles: a kit's rows say the drum (the kit map, else General
    /// MIDI), the note is only in the corner; pad machines keep theirs.
    #[test]
    fn drum_rows_name_the_drum_not_the_note() {
        let mut t = Track::new(1, "DRUMS", TrackKind::Instrument);
        t.drum.mode = HitsMode::Hits;
        assert!(limb_rows(&t));
        assert_eq!(row_name(&t, 36), "KICK");
        assert_eq!(row_name(&t, 38), "SNARE");
        assert_eq!(row_name(&t, 42), "HAT CLOSED");
        assert_eq!(key_tag(36), format!("{} 36", key_name(36)));
        // The kit map wins over General MIDI.
        t.drum.roles.insert(
            40,
            crate::drummer::Slot::new(crate::drummer::Drum::Tom, crate::drummer::Art::Hit, 2)
                .text(),
        );
        assert_eq!(row_name(&t, 40), "TOM 3");
        // A name you give wins over both.
        t.drum.names.insert(36, "BOOM".into());
        assert_eq!(row_name(&t, 36), "BOOM");
        // A pad machine keeps its own names or the note.
        t.instrument = Some(crate::model::Slot {
            id: 2,
            plugin: "nirusynth".into(),
            state: String::new(),
            bypass: false,
        });
        t.drum.roles.clear();
        assert!(!limb_rows(&t));
        assert_eq!(row_name(&t, 38), key_name(38));
    }
}
