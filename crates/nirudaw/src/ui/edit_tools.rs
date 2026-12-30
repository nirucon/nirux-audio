//! The Edit view's 1.4 note tools: the note inspector strip (position,
//! length, key, velocity, channel of the selection; drag for relative
//! changes, double-click to type one value for all), mute, swing,
//! groove and record quantize in the quantize strip, the scale view
//! (only the scale's rows), velocity colours, the chord name of the
//! selection and the note menu's tool rows (select, length, transform,
//! view). The edits themselves are `crate::notetools`.
use super::super::edit_draw::{caption, fast_rect};
use super::super::menu::{Menu, Row};
use super::super::view::{Action, Ctx, Mouse};
use super::notemenu::NoteAct;
use super::{fit_row, grid_name, is_triplet, key_name, Drag, EditView, Hw};
use crate::model::{Clip, ClipData, MidiTake};
use crate::notetools::{self as nt, Arp, Field, Groove};
use crate::ops::Op;
use crate::scales;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::TextEdit;
use niruaudio::gui::theme::Rgb;

/// Swing steps of the quantize strip (50 % is straight).
const SWINGS: [f32; 7] = [0.5, 0.54, 0.58, 0.62, 0.66, 0.70, 0.75];

/// What a tool row of the note menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolAct {
    Mute,
    // 1.16 feel
    /// PIN (FEEL): the selection plays as written, or FEEL moves it again.
    Pin,
    /// The selection's chance in percent (1.4).
    Chance(u8),
    /// The selection's ratchet hits (1.4).
    Ratchet(u8),
    /// REROLL CHANCE (1.4.1): the clip's notes with a chance fall
    /// another way (a new seed, one undo step).
    Reroll,
    SelVel(u8, u8),
    SelEvery(usize),
    /// From this beat (clip relative; None: the playhead) on.
    SelAfter(Option<f64>),
    SelInvert,
    Strum(bool, u32),
    Arp(Arp),
    Reverse,
    Invert(u8),
    Speed(f64),
    Fill,
    FixedLen(f64),
    VelSpread(f32),
    Dedupe,
    Overlaps,
    /// A groove from (track, clip); None: back to the grid.
    Groove(Option<(u32, u32)>),
    Inspector,
    ScaleView,
    VelColors,
}

/// An inspector field (dragged or typed), not the MUTE button.
pub(in crate::ui) fn is_field(hw: Hw) -> bool {
    matches!(
        hw,
        Hw::IStart | Hw::ILen | Hw::IKey | Hw::IVel | Hw::ICh | Hw::IChance | Hw::IRatchet
    )
}

fn key_of(ctx: &Ctx, id: &str) -> String {
    let l = ctx.ui.keys.label(id);
    if l == "no key" {
        String::new()
    } else {
        l
    }
}

/// A note name or number typed ("C4", "f#2", "60") as a key.
fn parse_key(s: &str) -> Option<u8> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i32>() {
        return (0..=127).contains(&n).then_some(n as u8);
    }
    let up = s.to_ascii_uppercase();
    let mut ch = up.chars();
    let base = match ch.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = ch.collect();
    let (acc, oct) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix("B") {
        (-1, r)
    } else {
        (0, rest.as_str())
    };
    let o: i32 = oct.trim().parse().ok()?;
    let k = (o + 1) * 12 + base + acc;
    (0..=127).contains(&k).then_some(k as u8)
}

/// A length typed: beats ("0.5", "1.5") or a note value ("1/8", "1/8T",
/// "3/16").
fn parse_len(s: &str) -> Option<f64> {
    let s = s.trim().to_ascii_uppercase();
    let (s, trip) = match s.strip_suffix('T') {
        Some(r) => (r.to_string(), true),
        None => (s, false),
    };
    let v = if let Some((a, b)) = s.split_once('/') {
        let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        if b <= 0.0 {
            return None;
        }
        4.0 * a / b
    } else {
        s.parse::<f64>().ok()?
    };
    let v = if trip { v * 2.0 / 3.0 } else { v };
    (v > 0.0 && v.is_finite()).then_some(v)
}

/// A position typed as the LCD shows it ("3.2.480", "3.2", "3"): the
/// absolute beat.
fn parse_pos(s: &str, tm: &crate::tempo::TempoMap) -> Option<f64> {
    let mut it = s.trim().split(['.', ':', ' ']).filter(|p| !p.is_empty());
    let bar: i64 = it.next()?.parse().ok()?;
    let count: f64 = it.next().map(|c| c.parse().ok()).unwrap_or(Some(1.0))?;
    let tick: f64 = it.next().map(|c| c.parse().ok()).unwrap_or(Some(0.0))?;
    if bar < 1 || count < 1.0 {
        return None;
    }
    let b0 = tm.bar_start(bar - 1);
    let cl = tm.count_len(b0);
    Some(b0 + (count - 1.0) * cl + tick / 960.0 * cl)
}

/// A note colour from its velocity alone: blue soft, green, amber, red
/// loud.
pub(in crate::ui) fn vel_color(vel: u8) -> Rgb {
    const STOPS: [(f32, Rgb); 4] = [
        (0.0, Rgb(70, 110, 200)),
        (0.45, Rgb(80, 180, 120)),
        (0.75, Rgb(226, 178, 64)),
        (1.0, Rgb(224, 72, 56)),
    ];
    let v = vel as f32 / 127.0;
    for w in STOPS.windows(2) {
        if v <= w[1].0 {
            let k = (v - w[0].0) / (w[1].0 - w[0].0);
            return w[0].1.mix(w[1].1, k.clamp(0.0, 1.0));
        }
    }
    STOPS[3].1
}

impl EditView {
    // ------------------------------------------------------------ rows

    /// The scale view's rows from the Edit view's scale (none without a
    /// scale or with the view off).
    pub(in crate::ui) fn sync_rows(&mut self, ctx: &Ctx) {
        let want: Vec<u8> = match (self.scale_view, self.scale(ctx)) {
            (true, Some((root, s))) => (0..=127u8)
                .rev()
                .filter(|&k| scales::contains(s, root % 12, k))
                .collect(),
            _ => Vec::new(),
        };
        if want != self.rows {
            // Keep the key in the middle where it was.
            let mid = self.key_at(self.geo.roll.cy());
            self.rows = want;
            let vis = self.geo.roll.h / self.row_h.max(1.0);
            self.scroll_rows = self.row_of(mid) - vis / 2.0;
            self.clamp_rows();
        }
    }

    pub(in crate::ui) fn toggle_scale_view(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        if self.scale(ctx).is_none() {
            out.push(Action::Say(
                "Choose a scale first (the KEY and scale buttons)".into(),
            ));
            return;
        }
        self.scale_view = !self.scale_view;
        // Bigger rows: there are fewer of them.
        self.row_h = if self.scale_view {
            (self.row_h * 1.4).min(28.0)
        } else {
            (self.row_h / 1.4).max(6.0)
        };
        self.sync_rows(ctx);
        out.push(Action::Say(
            if self.scale_view {
                "Only the scale's rows (Shift+K: every key)"
            } else {
                "Every key"
            }
            .into(),
        ));
    }

    // ------------------------------------------------------------ keys

    /// Shift+M mute, Shift+I inspector, Shift+K scale rows, Shift+V
    /// velocity colours, Ctrl+I invert the selection.
    pub(in crate::ui) fn tools_key(
        &mut self,
        k: &KeyEvent,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        if k.key.is_some() || k.alt {
            return false;
        }
        let Some(ch) = k.ch().map(|c| c.to_ascii_lowercase()) else {
            return false;
        };
        let act = match (k.ctrl, k.shift, ch) {
            (false, true, 'm') => ToolAct::Mute,
            (false, true, 'p') => ToolAct::Pin,
            (false, true, 'i') => ToolAct::Inspector,
            (false, true, 'k') => ToolAct::ScaleView,
            (false, true, 'v') => ToolAct::VelColors,
            (true, false, 'i') => ToolAct::SelInvert,
            _ => return false,
        };
        self.tool_act(act, ctx, out);
        true
    }

    // ------------------------------------------------------------ acts

    /// The span `fill` repeats: whole bars around the selection.
    fn pattern_bars(&self, ctx: &Ctx, c: &Clip, t: &MidiTake) -> Option<(f64, f64)> {
        let (s0, s1) = nt::span(t, &self.sel)?;
        let tm = ctx.tm;
        let a = tm.bar_start(tm.bar_of(c.start + s0).0) - c.start;
        let b = tm.next_bar_line(c.start + s1.max(s0 + 1e-6)) - c.start;
        Some((a.max(0.0), b - a.max(0.0)))
    }

    pub(in crate::ui) fn tool_act(&mut self, a: ToolAct, ctx: &Ctx, out: &mut Vec<Action>) {
        out.push(Action::Redraw);
        let Some(clip) = self.clip(ctx).cloned() else {
            return;
        };
        let t = clip.midi().cloned().unwrap_or_default();
        let has_sel = !self.sel.is_empty();
        let need_sel = |v: &Self, out: &mut Vec<Action>| {
            if v.sel.is_empty() {
                out.push(Action::Say("Select notes first".into()));
                false
            } else {
                true
            }
        };
        match a {
            ToolAct::Mute => {
                if !need_sel(self, out) {
                    return;
                }
                let mut on = false;
                self.edit_take(
                    ctx,
                    out,
                    |t, s| {
                        let (sel, m) = nt::toggle_mute(t, s);
                        on = m;
                        Some(sel)
                    },
                    false,
                );
                out.push(Action::Say(format!(
                    "{} notes {}",
                    self.sel.len(),
                    if on { "muted" } else { "playing again" }
                )));
            }
            // 1.16 feel
            ToolAct::Pin => {
                if !need_sel(self, out) {
                    return;
                }
                let mut on = false;
                self.edit_take(
                    ctx,
                    out,
                    |t, s| {
                        on = !s
                            .iter()
                            .all(|&i| t.notes.get(i).is_some_and(|n| n.pinned()));
                        for &i in s {
                            if let Some(n) = t.notes.get_mut(i) {
                                n.set_pinned(on);
                            }
                        }
                        Some(s.to_vec())
                    },
                    false,
                );
                out.push(Action::Say(format!(
                    "{} notes {}",
                    self.sel.len(),
                    if on {
                        "pinned: FEEL plays them as written"
                    } else {
                        "unpinned: FEEL plays them"
                    }
                )));
            }
            ToolAct::Reroll => {
                let Some(mut c) = self.clip(ctx).cloned() else {
                    return;
                };
                let chancy = c
                    .midi()
                    .is_some_and(|t| t.notes.iter().any(|n| n.chance() < 100 && n.chance() > 0));
                if !chancy {
                    out.push(Action::Say("No notes with a chance in this clip".into()));
                    return;
                }
                c.x.reroll = reroll_next(c.x.reroll, c.id);
                self.commit(c, ctx, out);
                out.push(Action::Say(
                    "Chance rerolled: the notes fall another way (Ctrl+Z goes back)".into(),
                ));
                out.push(Action::Redraw);
            }
            ToolAct::Chance(p) => {
                if !need_sel(self, out) {
                    return;
                }
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(nt::set_field(t, s, nt::Field::Chance(p))),
                    false,
                );
                out.push(Action::Say(if p >= 100 {
                    format!("{} notes always play", self.sel.len())
                } else {
                    format!(
                        "{} notes play on {p}% of the passes (the same in every export)",
                        self.sel.len()
                    )
                }));
            }
            ToolAct::Ratchet(r) => {
                if !need_sel(self, out) {
                    return;
                }
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(nt::set_field(t, s, nt::Field::Ratchet(r))),
                    false,
                );
                out.push(Action::Say(if r <= 1 {
                    format!("{} notes play once", self.sel.len())
                } else {
                    format!(
                        "{} notes repeat {r} times inside their length",
                        self.sel.len()
                    )
                }));
            }
            ToolAct::SelVel(lo, hi) => {
                self.sel = nt::select_velocity(&t, lo, hi);
                out.push(Action::Say(format!(
                    "{} notes with velocity {lo} to {hi}",
                    self.sel.len()
                )));
            }
            ToolAct::SelEvery(n) => {
                self.sel = nt::select_every(&t, &self.sel, n, 0);
                out.push(Action::Say(format!("Every {n}: {} notes", self.sel.len())));
            }
            ToolAct::SelAfter(from) => {
                let at = from.unwrap_or(ctx.status.beat - clip.start);
                self.sel = nt::select_after(&t, at);
                out.push(Action::Say(format!(
                    "{} notes from there on",
                    self.sel.len()
                )));
            }
            ToolAct::SelInvert => {
                self.sel = nt::invert_selection(&t, &self.sel);
                out.push(Action::Say(format!("{} notes selected", self.sel.len())));
            }
            ToolAct::Strum(up, ms) => {
                if !need_sel(self, out) {
                    return;
                }
                let (tm, at) = (ctx.tm, clip.start);
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(nt::strum(t, s, up, ms as f64, tm, at)),
                    false,
                );
                out.push(Action::Say(format!(
                    "Strummed {}, {ms} ms a string",
                    if up { "up" } else { "down" }
                )));
            }
            ToolAct::Arp(mode) => {
                if !need_sel(self, out) {
                    return;
                }
                let rate = self.grid(ctx);
                self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let seed = self.seed;
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(nt::arpeggiate(t, s, mode, rate, seed)),
                    false,
                );
                out.push(Action::Say(format!(
                    "Arpeggio {} in {}",
                    mode.name().to_lowercase(),
                    grid_name(rate)
                )));
            }
            ToolAct::Reverse => {
                self.edit_take(ctx, out, |t, s| Some(nt::reverse(t, s)), true);
            }
            ToolAct::Invert(axis) => {
                self.edit_take(ctx, out, |t, s| Some(nt::invert(t, s, axis)), true);
                out.push(Action::Say(format!("Inverted around {}", key_name(axis))));
            }
            ToolAct::Speed(f) => {
                self.edit_take(ctx, out, |t, s| Some(nt::speed(t, s, f)), true);
                out.push(Action::Say(
                    if f > 1.0 {
                        "Half speed"
                    } else {
                        "Double speed"
                    }
                    .into(),
                ));
            }
            ToolAct::Fill => {
                if !need_sel(self, out) {
                    return;
                }
                let Some((from, len)) = self.pattern_bars(ctx, &clip, &t) else {
                    return;
                };
                let end = match &clip.data {
                    ClipData::Midi { len, looped, .. } => looped.unwrap_or(*len),
                    _ => return,
                };
                if from + len >= end - 1e-9 {
                    out.push(Action::Say(
                        "Nothing to fill: the pattern reaches the clip's end (drag the end in the ruler)"
                            .into(),
                    ));
                    return;
                }
                self.edit_take(
                    ctx,
                    out,
                    |t, s| Some(nt::fill_to(t, s, from, len, end)),
                    false,
                );
                out.push(Action::Say("The pattern repeats to the clip's end".into()));
            }
            ToolAct::FixedLen(l) => {
                self.edit_take(ctx, out, |t, s| Some(nt::fixed_length(t, s, l)), true);
                self.last_len = l;
            }
            ToolAct::VelSpread(f) => {
                self.edit_take(ctx, out, |t, s| Some(nt::velocity_spread(t, s, f)), true);
            }
            ToolAct::Dedupe => {
                let mut n = 0;
                self.edit_take(
                    ctx,
                    out,
                    |t, s| {
                        let (sel, g) = nt::remove_duplicates(t, s);
                        n = g;
                        Some(sel)
                    },
                    true,
                );
                out.push(Action::Say(format!("{n} doubled notes removed")));
            }
            ToolAct::Overlaps => {
                let mut n = 0;
                self.edit_take(
                    ctx,
                    out,
                    |t, s| {
                        let (sel, g) = nt::fix_overlaps(t, s);
                        n = g;
                        Some(sel)
                    },
                    true,
                );
                out.push(Action::Say(format!("{n} overlapping notes shortened")));
            }
            ToolAct::Groove(None) => {
                self.groove = None;
                out.push(Action::Say("Quantize follows the grid".into()));
            }
            ToolAct::Groove(Some((track, id))) => self.load_groove(track, id, ctx, out),
            ToolAct::Inspector => self.istrip = !self.istrip,
            ToolAct::ScaleView => self.toggle_scale_view(ctx, out),
            ToolAct::VelColors => {
                self.vel_colors = !self.vel_colors;
                self.want_draw = true;
            }
        }
        let _ = has_sel;
        // Strips and rows may have changed: lay out again now.
        self.geo = self.layout(self.geo.r, ctx);
    }

    // ------------------------------------------------------------ quantize

    /// Quantize the selection (or every note) at `strength`: to the
    /// groove when one is chosen, else the grid with the swing and mode.
    pub(in crate::ui) fn quantize_at(
        &mut self,
        strength: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let Some(at) = self.clip(ctx).map(|c| c.start) else {
            return false;
        };
        let n = if self.sel.is_empty() {
            "all notes"
        } else {
            "the selection"
        };
        if let Some(g) = self.groove.clone() {
            out.push(Action::Say(format!(
                "Quantize {n} to the groove of {} at {:.0}%",
                g.name,
                strength * 100.0
            )));
            return self.edit_take(
                ctx,
                out,
                |t, s| Some(nt::apply_groove(t, s, &g, strength, strength, at)),
                true,
            );
        }
        let (g, sw, mode) = (self.grid(ctx), self.swing, self.q_mode);
        let swing = if sw > 0.505 {
            format!(", swing {:.0}%", sw * 100.0)
        } else {
            String::new()
        };
        out.push(Action::Say(format!(
            "Quantize {n} ({}) to {} at {:.0}%{swing}",
            mode.name().to_lowercase(),
            grid_name(g),
            strength * 100.0
        )));
        self.edit_take(
            ctx,
            out,
            |t, s| Some(nt::quantize(t, s, g, strength, sw, mode, at)),
            true,
        )
    }

    /// Clips a groove can come from: every other clip with notes or audio
    /// (track, clip, "TRACK · CLIP").
    fn groove_sources(&self, ctx: &Ctx) -> Vec<(u32, u32, String)> {
        let me = self.clip(ctx).map(|c| c.id);
        let mut v = Vec::new();
        for t in ctx.project.tracks.iter() {
            for c in t.clips.iter() {
                if Some(c.id) == me {
                    continue;
                }
                let ok = match &c.data {
                    ClipData::Midi { .. } => c.midi().is_some_and(|m| m.notes.len() >= 2),
                    ClipData::Audio { .. } => true,
                };
                if ok {
                    let name = if c.name.is_empty() {
                        if c.is_midi() {
                            "MIDI".to_string()
                        } else {
                            "AUDIO".to_string()
                        }
                    } else {
                        c.name.to_uppercase()
                    };
                    let tn = super::super::widgets::track_name(t).to_uppercase();
                    v.push((t.id, c.id, format!("{tn} · {name}")));
                }
            }
        }
        v.truncate(24);
        v
    }

    fn open_groove_menu(&mut self, at: R, ctx: &Ctx, out: &mut Vec<Action>) {
        let mut rows =
            vec![
                Row::item("THE GRID (NO GROOVE)", NoteAct::Tool(ToolAct::Groove(None)))
                    .ticked(self.groove.is_none()),
            ];
        let src = self.groove_sources(ctx);
        if src.is_empty() {
            rows.push(Row::off("NO OTHER CLIPS TO TAKE A GROOVE FROM"));
        } else {
            rows.push(Row::Sep);
            for (t, c, name) in src {
                let on = self.groove.as_ref().is_some_and(|g| g.name == name);
                rows.push(Row::item(name, NoteAct::Tool(ToolAct::Groove(Some((t, c))))).ticked(on));
            }
        }
        self.note_menu = Some(Menu::titled(
            "GROOVE FROM A CLIP",
            rows,
            at.x,
            at.bottom() + 2.0,
            self.geo.r,
        ));
        out.push(Action::Redraw);
    }

    /// Make the groove from a clip: its notes, or the hits found in its
    /// audio (a drum loop). One bar, or two when the clip is that long.
    fn load_groove(&mut self, track: u32, id: u32, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(name) = self
            .groove_sources(ctx)
            .into_iter()
            .find(|s| s.0 == track && s.1 == id)
            .map(|s| s.2)
        else {
            return;
        };
        let Some(c) = ctx
            .project
            .track(track)
            .and_then(|t| t.clips.iter().find(|c| c.id == id))
        else {
            return;
        };
        let grid = self.grid(ctx);
        let tm = ctx.tm;
        let bar = tm.bar_len(c.start);
        let g = match &c.data {
            ClipData::Midi { .. } => c
                .midi()
                .and_then(|t| Groove::from_take(&name, t, c.start, grid, bar)),
            ClipData::Audio { .. } => audio_groove(ctx.dir, c, tm, grid, &name),
        };
        match g {
            Some(g) => {
                out.push(Action::Say(format!(
                    "Groove of {name} in {}: Q quantizes to it",
                    grid_name(grid)
                )));
                self.groove = Some(g);
                self.qstrip = true;
            }
            None => out.push(Action::Say(format!(
                "No groove found in {name} (too few hits on the {} grid)",
                grid_name(grid)
            ))),
        }
    }

    // ------------------------------------------------------------ inspector

    /// The inspector strip's fields (after its caption).
    pub(in crate::ui) fn inspector_items(&self, q: R) -> Vec<(Hw, R)> {
        let (y, bh) = (q.y + 4.0, q.h - 8.0);
        let mut x = q.x + 230.0;
        let mut v = Vec::new();
        for (hw, w) in [
            (Hw::IStart, 150.0),
            (Hw::ILen, 120.0),
            (Hw::IKey, 96.0),
            (Hw::IVel, 104.0),
            (Hw::ICh, 76.0),
            (Hw::IChance, 112.0),
            (Hw::IRatchet, 92.0),
            (Hw::IMute, 76.0),
        ] {
            v.push((hw, R::new(x, y, w, bh)));
            x += w + 6.0;
        }
        fit_row(&mut v, q.x + 150.0, q.right() - 8.0);
        v
    }

    fn sel_notes(&self, ctx: &Ctx) -> Vec<crate::model::Note> {
        self.take(ctx)
            .map(|t| {
                self.sel
                    .iter()
                    .filter_map(|&i| t.notes.get(i).copied())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The text of an inspector field: the value (all the same) or the
    /// range of the selection.
    pub(in crate::ui) fn field_text(&self, hw: Hw, ctx: &Ctx) -> String {
        let notes = self.sel_notes(ctx);
        let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
        let label = match hw {
            Hw::IStart => "AT",
            Hw::ILen => "LEN",
            Hw::IKey => "KEY",
            Hw::IVel => "VEL",
            Hw::ICh => "CH",
            Hw::IChance => "CHANCE",
            Hw::IRatchet => "RATCH",
            Hw::IMute => {
                let all = !notes.is_empty() && notes.iter().all(|n| n.muted());
                return if all { "MUTED" } else { "MUTE" }.into();
            }
            _ => "",
        };
        if notes.is_empty() {
            return format!("{label}  -");
        }
        let fmt_len = |l: f64| {
            let g = grid_name(l);
            if g.contains('.') {
                format!("{l:.3}")
            } else {
                g
            }
        };
        let val = |n: &crate::model::Note| -> String {
            match hw {
                Hw::IStart => ctx.tm.format(start + n.0),
                Hw::ILen => fmt_len(n.1),
                Hw::IKey => key_name(n.2),
                Hw::IVel => n.3.to_string(),
                Hw::IChance => format!("{}%", n.chance()),
                Hw::IRatchet => format!("x{}", n.ratchet()),
                _ => (n.ch() + 1).to_string(),
            }
        };
        let first = val(&notes[0]);
        if notes.iter().all(|n| val(n) == first) {
            return format!("{label}  {first}");
        }
        match hw {
            Hw::IVel => {
                let lo = notes.iter().map(|n| n.3).min().unwrap_or(0);
                let hi = notes.iter().map(|n| n.3).max().unwrap_or(0);
                format!("{label}  {lo}-{hi}")
            }
            Hw::IKey => {
                let lo = notes.iter().map(|n| n.2).min().unwrap_or(0);
                let hi = notes.iter().map(|n| n.2).max().unwrap_or(0);
                format!("{label}  {}-{}", key_name(lo), key_name(hi))
            }
            Hw::IStart => {
                let a = notes.iter().map(|n| n.0).fold(f64::MAX, f64::min);
                format!("{label}  {}+", ctx.tm.format(start + a))
            }
            _ => format!("{label}  MIXED"),
        }
    }

    /// Pixels a drag needs for one step of the field.
    pub(in crate::ui) fn inspector_steps(&self, hw: Hw, dy: f32, fine: bool) -> i32 {
        let px = match hw {
            Hw::IVel => {
                if fine {
                    6.0
                } else {
                    2.0
                }
            }
            Hw::ICh | Hw::IRatchet => 12.0,
            Hw::IChance => {
                if fine {
                    12.0
                } else {
                    4.0
                }
            }
            _ => 8.0,
        };
        (dy / px).round() as i32
    }

    /// The selection changed by `steps` of the field (relative).
    pub(in crate::ui) fn inspector_apply(
        &self,
        hw: Hw,
        t: &mut MidiTake,
        sel: &[usize],
        steps: i32,
        ctx: &Ctx,
    ) -> Vec<usize> {
        let g = self.grid(ctx);
        let s = steps as f64;
        let d = match hw {
            Hw::IStart => (s * g, 0.0, 0, 0, 0),
            Hw::ILen => (0.0, s * g, 0, 0, 0),
            Hw::IKey => (0.0, 0.0, steps, 0, 0),
            Hw::IVel => (0.0, 0.0, 0, steps, 0),
            Hw::ICh => (0.0, 0.0, 0, 0, steps),
            // Chance in 5 % steps (1 % with Shift: the drag counts finer).
            Hw::IChance => return nt::nudge_play(t, sel, steps * 5, 0),
            Hw::IRatchet => return nt::nudge_play(t, sel, 0, steps),
            _ => return sel.to_vec(),
        };
        nt::offset(t, sel, d)
    }

    pub(in crate::ui) fn inspector_down(
        &mut self,
        hw: Hw,
        double: bool,
        m: &Mouse,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        out.push(Action::Redraw);
        if self.sel.is_empty() {
            out.push(Action::Say("Select notes first".into()));
            return true;
        }
        if double {
            self.drag = None;
            self.preview = None;
            let v = self.field_text(hw, ctx);
            let v = v.split_once("  ").map(|x| x.1).unwrap_or("");
            let typed = if v.ends_with('+') || v.contains('-') && hw != Hw::IStart || v == "MIXED" {
                ""
            } else {
                v
            };
            let mut ed = TextEdit::new(typed).with_max_len(16);
            ed.select_all();
            self.ityping = Some((hw, ed));
            return true;
        }
        let Some(base) = self.clip(ctx).cloned() else {
            return true;
        };
        self.drag = Some(Drag::Inspect {
            hw,
            y0: m.y,
            base,
            sel: self.sel.clone(),
            fine: m.mods.shift,
        });
        true
    }

    /// Keys while an inspector field is typed in: Enter sets the value on
    /// every selected note, Escape drops it.
    pub(in crate::ui) fn inspector_key(
        &mut self,
        k: &KeyEvent,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let Some((hw, ed)) = self.ityping.as_mut() else {
            return false;
        };
        out.push(Action::Redraw);
        match k.key {
            Some(Key::Escape) => self.ityping = None,
            Some(Key::Enter) => {
                let (hw, text) = (*hw, ed.text().to_string());
                self.ityping = None;
                let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
                let f = match hw {
                    Hw::IStart => parse_pos(&text, ctx.tm).map(|b| Field::Start(b - start)),
                    Hw::ILen => parse_len(&text).map(Field::Len),
                    Hw::IKey => parse_key(&text).map(Field::Key),
                    Hw::IVel => text
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|v| (1..=127).contains(v))
                        .map(Field::Vel),
                    Hw::ICh => text
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|v| (1..=16).contains(v))
                        .map(|c| Field::Ch(c - 1)),
                    Hw::IChance => text
                        .trim()
                        .trim_end_matches('%')
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|v| *v <= 100)
                        .map(Field::Chance),
                    Hw::IRatchet => text
                        .trim()
                        .trim_start_matches(['x', 'X'])
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|v| (1..=8).contains(v))
                        .map(Field::Ratchet),
                    _ => None,
                };
                match f {
                    Some(f) => {
                        self.edit_take(ctx, out, |t, s| Some(nt::set_field(t, s, f)), false);
                    }
                    None => out.push(Action::Say(
                        match hw {
                            Hw::IStart => "Type a position like 3.2.480 (bar.count.tick)",
                            Hw::ILen => "Type a length like 1/8, 1/16T or 0.5 (beats)",
                            Hw::IKey => "Type a key like C4, F#2 or 60",
                            Hw::IVel => "Type a velocity 1 to 127",
                            Hw::IChance => "Type a chance 0 to 100 (percent of the passes it plays)",
                            Hw::IRatchet => "Type the hits 1 to 8 (a ratchet repeats the note inside its length)",
                            _ => "Type a channel 1 to 16",
                        }
                        .into(),
                    )),
                }
            }
            _ => {
                super::super::record::edit_key(ed, k);
            }
        }
        true
    }

    /// Clicks and the wheel on the 1.4 strip controls.
    pub(in crate::ui) fn tools_click(
        &mut self,
        hw: Hw,
        d: i32,
        m: &Mouse,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let r = self
            .geo
            .items
            .iter()
            .find(|i| i.0 == hw)
            .map(|i| i.1)
            .unwrap_or_default();
        match hw {
            Hw::QSwing => {
                let i = SWINGS
                    .iter()
                    .position(|s| (s - self.swing).abs() < 0.005)
                    .unwrap_or(0) as i32;
                self.swing = SWINGS[(i + d).clamp(0, SWINGS.len() as i32 - 1) as usize];
            }
            Hw::QGroove => {
                if matches!(m.ev, super::super::view::MouseEv::Wheel { .. }) {
                    return;
                }
                self.open_groove_menu(r, ctx, out);
            }
            Hw::QRec => {
                let mut c = ctx.project.click.clone();
                c.rec_quantize = if c.rec_quantize > 0.0 {
                    0.0
                } else {
                    self.grid(ctx)
                };
                out.push(Action::Say(if c.rec_quantize > 0.0 {
                    format!(
                        "Recorded notes land on {} (record quantize)",
                        grid_name(c.rec_quantize)
                    )
                } else {
                    "Recorded notes stay as played".into()
                }));
                out.push(Action::Op(Op::SetClick { click: c }));
            }
            Hw::Inspect => self.istrip = !self.istrip,
            Hw::IMute => self.tool_act(ToolAct::Mute, ctx, out),
            hw if is_field(hw) => {
                // The wheel (or a right click): one step, one undo step.
                if self.sel.is_empty() {
                    return;
                }
                let steps = if m.mods.shift && hw == Hw::IKey {
                    d * 12
                } else {
                    d
                };
                let sel = self.sel.clone();
                let Some(mut c) = self.clip(ctx).cloned() else {
                    return;
                };
                if let Some(t) = c.midi_mut() {
                    self.sel = self.inspector_apply(hw, t, &sel, steps, ctx);
                }
                self.commit(c, ctx, out);
            }
            _ => {}
        }
    }

    /// The text of the 1.4 strip buttons (None: not one of them).
    pub(in crate::ui) fn tools_text(&self, hw: Hw, ctx: &Ctx) -> Option<(String, bool)> {
        Some(match hw {
            Hw::QSwing => (
                if self.swing > 0.505 {
                    format!("SWING {:.0}%", self.swing * 100.0)
                } else {
                    "NO SWING".into()
                },
                self.swing > 0.505,
            ),
            Hw::QGroove => match &self.groove {
                Some(g) => (format!("GROOVE {}", g.name), true),
                None => ("GROOVE: GRID".into(), false),
            },
            Hw::QRec => {
                let q = ctx.project.click.rec_quantize;
                if q > 0.0 {
                    (format!("REC Q {}", grid_name(q)), true)
                } else {
                    ("REC Q OFF".into(), false)
                }
            }
            Hw::Inspect => ("INSPECT".into(), self.istrip),
            Hw::IMute => {
                let t = self.field_text(hw, ctx);
                let on = t == "MUTED";
                (t, on)
            }
            hw if is_field(hw) => (self.field_text(hw, ctx), false),
            _ => return None,
        })
    }

    /// The inspector strip: its caption (how many notes, the chord) and
    /// the typed field (the buttons are drawn with the header's).
    pub(in crate::ui) fn draw_inspector(&mut self, c: &mut Canvas, ctx: &Ctx) {
        let Some(q) = self.geo.istrip else {
            return;
        };
        let pal = ctx.pal;
        caption(c, q.x + 18.0, q.y + 9.0, Align::Left, pal, "NOTES");
        let t = self.take(ctx);
        let n = self.sel.len();
        let info = match (n, t.and_then(|t| nt::selection_chord(t, &self.sel))) {
            (0, _) => "NONE SELECTED".to_string(),
            (n, Some(ch)) => format!("{n}  ·  {ch}"),
            (1, None) => "1 NOTE".into(),
            (n, None) => format!("{n} NOTES"),
        };
        let first = self
            .geo
            .items
            .iter()
            .find(|i| i.0 == Hw::IStart)
            .map(|i| i.1.x);
        let room = first.unwrap_or(q.x + 230.0) - (q.x + 70.0) - 8.0;
        let (s, info) = super::super::edit_draw::fit_text(c, Face::Sans, 10.5, 8.0, room, &info);
        c.text(
            Face::Sans,
            s,
            q.x + 70.0,
            q.y + 8.0,
            Align::Left,
            if n > 0 { pal.accent } else { pal.label },
            1.0,
            &info,
        );
        if let Some((hw, ed)) = &mut self.ityping {
            if let Some(&(_, r)) = self.geo.items.iter().find(|i| i.0 == *hw) {
                super::super::widgets::on_top(r.grow(2.0));
                niruaudio::gui::textfield::draw_text_field(
                    c,
                    r,
                    Some(ed),
                    "",
                    true,
                    true,
                    Default::default(),
                    pal,
                );
            }
        }
    }

    /// The selection's chord name in the roll's top right corner (when
    /// the inspector does not show it).
    pub(in crate::ui) fn draw_chord_tag(&self, c: &mut Canvas, ctx: &Ctx) {
        if self.istrip || self.sel.len() < 2 {
            return;
        }
        let Some(name) = self
            .take(ctx)
            .and_then(|t| nt::selection_chord(t, &self.sel))
        else {
            return;
        };
        let pal = ctx.pal;
        let roll = self.geo.roll;
        let w = c.text_width(Face::Sans, 12.0, &name, 0.0) + 18.0;
        let r = R::new(roll.right() - w - 10.0, roll.y + 8.0, w, 22.0);
        c.rrect(r, 4.0, pal.chassis_hi, 0.92);
        c.rrect_stroke(r, 4.0, pal.accent, 0.9, 1.0);
        c.text(
            Face::Sans,
            12.0,
            r.cx(),
            r.y + 3.5,
            Align::Center,
            pal.accent,
            1.0,
            &name,
        );
    }

    /// The scale view's keys: one plain key per row with its name (the
    /// root marked), instead of the piano.
    pub(in crate::ui) fn draw_scale_keys(&mut self, c: &mut Canvas, ctx: &Ctx) {
        let kr = self.geo.keys;
        let pal = ctx.pal;
        let root = self.scale(ctx).map(|s| s.0 % 12).unwrap_or(0);
        fast_rect(c, kr, pal.chassis_lo, 1.0);
        let keep = c.clip.replace(kr);
        let sel_keys: Vec<u8> = self.sel_notes(ctx).iter().map(|n| n.2).collect();
        let rh = self.row_h;
        for &k in &self.rows.clone() {
            let y = self.y_of(k);
            if y > kr.bottom() || y + rh < kr.y {
                continue;
            }
            let r = R::new(kr.x + 1.0, y, kr.w - 2.0, rh - 1.0);
            let blk = super::black(k);
            let face = if blk {
                Rgb(40, 40, 44)
            } else if pal.light {
                Rgb(250, 248, 242)
            } else {
                Rgb(226, 224, 218)
            };
            fast_rect(c, r, face, 1.0);
            if sel_keys.contains(&k) {
                fast_rect(c, r, pal.accent, 0.55);
            }
            if k % 12 == root {
                fast_rect(c, R::new(kr.right() - 4.0, y, 4.0, rh), pal.accent, 1.0);
            }
            if rh >= 9.0 {
                let s = (rh * 0.62).clamp(7.5, 11.0);
                let ink = if blk {
                    Rgb(220, 220, 220)
                } else {
                    Rgb(60, 56, 50)
                };
                c.text(
                    Face::Sans,
                    s,
                    kr.right() - 9.0,
                    y + (rh - s * 1.25) * 0.5,
                    Align::Right,
                    ink,
                    1.0,
                    &key_name(k),
                );
            }
        }
        c.clip = keep;
        fast_rect(c, R::new(kr.right() - 1.0, kr.y, 1.0, kr.h), pal.edge, 1.0);
    }

    /// Alt+click on a ghost note (another track's clip): edit that clip,
    /// keeping the zoom. False when there is no ghost there.
    pub(in crate::ui) fn ghost_jump(
        &mut self,
        x: f32,
        y: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        if !ctx.ui.ghosts {
            return false;
        }
        let me = self.clip(ctx).map(|c| c.id);
        let key = self.key_at(y);
        for t in ctx.project.tracks.iter() {
            for c in t.clips.iter() {
                if Some(c.id) == me {
                    continue;
                }
                let Some(m) = c.midi() else {
                    continue;
                };
                let hit = m.notes.iter().any(|n| {
                    let r = self.note_rect(c.start, n);
                    n.2 == key && x >= r.x && x <= r.right()
                });
                if hit {
                    self.keep_zoom = true;
                    out.push(Action::SelectTrack(Some(t.id)));
                    out.push(Action::EditClip(Some(c.id)));
                    out.push(Action::Say(format!(
                        "Editing {} (Alt+click a ghost note to switch)",
                        super::super::widgets::track_name(t).to_uppercase()
                    )));
                    return true;
                }
            }
        }
        false
    }

    // ------------------------------------------------------------ menu rows

    /// The note menu's tool rows for notes (`pitch`: the clicked key).
    pub(in crate::ui) fn tool_rows(
        &self,
        pitch: u8,
        ctx: &Ctx,
    ) -> (Vec<Row<NoteAct>>, Vec<Row<NoteAct>>) {
        let tool = NoteAct::Tool;
        let g = self.grid(ctx);
        let gn = grid_name(g);
        let select = vec![
            Row::item(
                format!("SAME PITCH ({})", key_name(pitch)),
                NoteAct::SamePitch(pitch),
            ),
            Row::chips(
                "VELOCITY",
                vec![
                    ("SOFT".to_string(), tool(ToolAct::SelVel(1, 47))),
                    ("MID".to_string(), tool(ToolAct::SelVel(48, 95))),
                    ("LOUD".to_string(), tool(ToolAct::SelVel(96, 127))),
                ],
                None,
            ),
            Row::chips(
                "EVERY",
                [2usize, 3, 4]
                    .iter()
                    .map(|n| {
                        (
                            format!("{n}TH").replace("2TH", "2ND").replace("3TH", "3RD"),
                            tool(ToolAct::SelEvery(*n)),
                        )
                    })
                    .collect(),
                None,
            ),
            Row::item("FROM THE PLAYHEAD ON", tool(ToolAct::SelAfter(None))),
            Row::item("INVERT", tool(ToolAct::SelInvert)).key(key_of(ctx, "e_invert")),
        ];
        let lens = [g, 0.25, 0.5, 1.0];
        let mut len_chips: Vec<(String, NoteAct)> = Vec::new();
        for l in lens {
            let n = grid_name(l);
            if !len_chips.iter().any(|c| c.0 == n) {
                len_chips.push((n, tool(ToolAct::FixedLen(l))));
            }
        }
        let length = vec![
            Row::chips("FIXED", len_chips, None),
            Row::item("LEGATO", NoteAct::Legato).key("G"),
            Row::item("SPLIT AT CURSOR", NoteAct::Split).key("S"),
            Row::when("GLUE", self.sel.len() >= 2, NoteAct::Glue).key("J"),
            Row::item("FIX OVERLAPS", tool(ToolAct::Overlaps)),
            Row::item("REMOVE DUPLICATES", tool(ToolAct::Dedupe)),
        ];
        let ms = [10u32, 20, 40, 80];
        let transform = vec![
            Row::chips(
                "STRUM UP",
                ms.iter()
                    .map(|m| (format!("{m} MS"), tool(ToolAct::Strum(true, *m))))
                    .collect(),
                None,
            ),
            Row::chips(
                "STRUM DOWN",
                ms.iter()
                    .map(|m| (format!("{m} MS"), tool(ToolAct::Strum(false, *m))))
                    .collect(),
                None,
            ),
            Row::chips(
                format!("ARPEGGIO {gn}"),
                Arp::ALL
                    .iter()
                    .map(|a| (a.name().to_string(), tool(ToolAct::Arp(*a))))
                    .collect(),
                None,
            ),
            Row::Sep,
            Row::item("REVERSE", tool(ToolAct::Reverse)),
            Row::item(
                format!("INVERT AROUND {}", key_name(pitch)),
                tool(ToolAct::Invert(pitch)),
            ),
            Row::chips(
                "SPEED",
                vec![
                    ("HALF".to_string(), tool(ToolAct::Speed(2.0))),
                    ("DOUBLE".to_string(), tool(ToolAct::Speed(0.5))),
                ],
                None,
            ),
            Row::item("FILL TO THE CLIP END", tool(ToolAct::Fill)),
        ];
        let _ = is_triplet(g);
        // PLAY: chance and ratchet; the chip of the selection's common value
        // is lit.
        let notes = self.sel_notes(ctx);
        let common = |f: fn(&crate::model::Note) -> u8| {
            let v = notes.first().map(f)?;
            notes.iter().all(|n| f(n) == v).then_some(v)
        };
        let chances = [100u8, 75, 50, 25, 10];
        let ratchets = [1u8, 2, 3, 4, 6, 8];
        let ch_on = common(|n| n.chance()).and_then(|v| chances.iter().position(|c| *c == v));
        let ra_on = common(|n| n.ratchet()).and_then(|v| ratchets.iter().position(|c| *c == v));
        let play = vec![
            Row::chips(
                "CHANCE",
                chances
                    .iter()
                    .map(|c| (format!("{c}%"), tool(ToolAct::Chance(*c))))
                    .collect(),
                ch_on,
            ),
            Row::item("REROLL CHANCE", tool(ToolAct::Reroll)),
            Row::chips(
                "RATCHET",
                ratchets
                    .iter()
                    .map(|r| (format!("x{r}"), tool(ToolAct::Ratchet(*r))))
                    .collect(),
                ra_on,
            ),
        ];
        let mut rows = vec![
            Row::sub("SELECT", select),
            Row::sub("LENGTH", length),
            Row::sub("TRANSFORM", transform),
            Row::sub("PLAY (CHANCE, RATCHET)", play),
        ];
        rows.push(Row::Sep);
        (rows, self.view_rows(ctx))
    }

    /// The VIEW rows (both menus).
    pub(in crate::ui) fn view_rows(&self, ctx: &Ctx) -> Vec<Row<NoteAct>> {
        vec![
            Row::item("INSPECTOR", NoteAct::Tool(ToolAct::Inspector))
                .ticked(self.istrip)
                .key(key_of(ctx, "inspector")),
            Row::when(
                "SCALE ROWS ONLY",
                self.scale(ctx).is_some(),
                NoteAct::Tool(ToolAct::ScaleView),
            )
            .ticked(self.scale_view)
            .key(key_of(ctx, "scale_view")),
            Row::item("VELOCITY COLOURS", NoteAct::Tool(ToolAct::VelColors))
                .ticked(self.vel_colors)
                .key(key_of(ctx, "vel_colors")),
        ]
    }
}

/// The next REROLL value: never 0 (0 is the 1.4.0 seed) and never the
/// same twice in a row.
pub fn reroll_next(now: u32, clip: u32) -> u32 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
        .unwrap_or(1);
    let mut r = (t ^ clip.wrapping_mul(0x85eb_ca6b)).wrapping_add(now.wrapping_mul(0x9e37_79b9));
    if r == 0 || r == now {
        r = now.wrapping_add(1).max(1);
    }
    r
}

/// At most this many bars of an audio clip make its groove (folded onto
/// one or two bars, so a long loop averages its bars out).
pub const GROOVE_BARS: f64 = 16.0;
/// And at most this many seconds of it are read.
pub const GROOVE_MAX_SECS: f64 = 90.0;

/// The groove of an audio clip (a drum loop): its onsets over up to
/// `GROOVE_BARS` bars folded onto a two-bar pattern (one bar when the
/// clip is shorter than two).
pub fn audio_groove(
    dir: &std::path::Path,
    c: &crate::model::Clip,
    tm: &crate::tempo::TempoMap,
    grid: f64,
    name: &str,
) -> Option<Groove> {
    let ClipData::Audio { frames, .. } = &c.data else {
        return None;
    };
    let bar = tm.bar_len(c.start);
    let tk = c.audio()?;
    let m = crate::engine::media::Media::open(&dir.join(&tk.file)).ok()?;
    let secs = (tm.beat_to_secs(c.start + bar * GROOVE_BARS + grid) - tm.beat_to_secs(c.start))
        .clamp(0.0, GROOVE_MAX_SECS);
    let most = (secs * m.rate as f64).ceil() as u64 + 1;
    let n = (*frames).min(m.frames.saturating_sub(tk.src)).min(most) as usize;
    let mut mono = Vec::with_capacity(n);
    let k = m.channels.max(1);
    for i in 0..n as u64 {
        let f = tk.src + i;
        let mut s = 0.0;
        for ch in 0..k {
            s += m.sample(f, ch);
        }
        mono.push(s / k as f32);
    }
    let o = nt::audio_onsets(&mono, m.rate as f32);
    let t0 = tm.beat_to_secs(c.start);
    let beats: Vec<(f64, f32)> = o
        .iter()
        .map(|&(s, v)| (tm.secs_to_beat(t0 + s), v))
        .collect();
    let span = tm.secs_to_beat(t0 + n as f64 / m.rate.max(1) as f64) - c.start;
    let len = if span >= bar * 2.0 - grid {
        bar * 2.0
    } else {
        bar
    };
    Groove::from_onsets(name, &beats, grid, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long drum loop: the groove reads past its first two bars (they
    /// are silent here, so 1.4.0 found no groove at all).
    #[test]
    fn a_groove_from_long_audio_reads_more_than_two_bars() {
        let dir = std::env::temp_dir().join(format!("nirudaw-groove-long-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("media")).unwrap();
        let rate = 48000u32;
        let tm = crate::tempo::TempoMap::new(&crate::model::Time::default(), rate);
        let spb = tm.samples_per_beat(0.0);
        let bars = 8.0;
        let n = (spb * 4.0 * bars) as usize;
        let mut x = vec![0.0f32; n];
        // Clicks from bar 3 on: every eighth, the off eighths 0.06 beat late.
        let mut b = 8.0;
        let mut i = 0;
        while b < 4.0 * bars - 0.5 {
            let late = if i % 2 == 1 { 0.06 } else { 0.0 };
            let at = ((b + late) * spb) as usize;
            for k in 0..200.min(n - at) {
                x[at + k] += (1.0 - k as f32 / 200.0) * if k % 2 == 0 { 0.8 } else { -0.8 };
            }
            b += 0.5;
            i += 1;
        }
        crate::engine::media::write_wav_f32(&dir.join("media/loop.wav"), rate, &[&x]).unwrap();
        let c = crate::model::Clip {
            id: 5,
            start: 0.0,
            name: "LOOP".into(),
            mute: false,
            take: 0,
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            data: ClipData::Audio {
                frames: n as u64,
                takes: vec![crate::model::AudioTake {
                    file: "media/loop.wav".into(),
                    src: 0,
                }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        };
        let g = audio_groove(&dir, &c, &tm, 0.5, "LOOP").expect("a groove past bar 2");
        assert_eq!(g.len, 8.0);
        // The off eighths are late, the on eighths straight.
        assert!((g.steps[1].0 - 0.06).abs() < 0.02, "{:?}", g.steps);
        assert!(g.steps[0].0.abs() < 0.02, "{:?}", g.steps);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn typed_keys_lengths_and_positions_parse() {
        assert_eq!(parse_key("C4"), Some(60));
        assert_eq!(parse_key("f#2"), Some(42));
        assert_eq!(parse_key("Bb3"), Some(58));
        assert_eq!(parse_key("60"), Some(60));
        assert_eq!(parse_key("H2"), None);
        assert_eq!(parse_len("1/8"), Some(0.5));
        assert_eq!(parse_len("1/8T"), Some(1.0 / 3.0));
        assert_eq!(parse_len("1.5"), Some(1.5));
        assert_eq!(parse_len("0"), None);
        let tm = crate::tempo::TempoMap::new(&crate::model::Time::default(), 48000);
        assert_eq!(parse_pos("3.2.480", &tm), Some(8.0 + 1.0 + 0.5));
        assert_eq!(parse_pos("2", &tm), Some(4.0));
        assert_eq!(parse_pos("0", &tm), None);
    }

    #[test]
    fn velocity_colours_go_from_cold_to_hot() {
        let (a, b) = (vel_color(1), vel_color(127));
        assert!(a.2 > a.0 && b.0 > b.2);
    }
}
