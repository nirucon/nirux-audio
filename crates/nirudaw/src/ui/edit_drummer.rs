//! 1.16 drummer: DRUMMER in the drum editor (HITS). The B menu writes
//! grooves, fills, phrases and imported MIDI by role on the kit the
//! track plays (`crate::drummer`), fits a part to a new kit, varies it,
//! cleans up pad recordings and turns LIMB CHECK and the rules on and
//! off. Every edit is one undo step.
use super::super::menu::{Menu, Row};
use super::super::view::{Action, Ctx};
use super::notemenu::NoteAct;
use super::{add_notes, EditView};
use crate::drummer::{
    self, grooves, import, limbs, pads, phrase, rules, Hit, KitFrom, KitKeys,
    RULE_ACCENT_AFTER_FILL, RULE_CRASH_CLOSES_HAT,
};
use crate::model::{DrumView, MidiTake, Note, Track};
use crate::ops::{Op, TrackField};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

/// What a DRUMMER menu row does.
#[derive(Clone, Debug, PartialEq)]
pub enum DrumAct {
    /// A starter groove (its index in `grooves::starters`).
    Groove(usize),
    /// A fill at the end of the bar at the playhead (index in
    /// `grooves::fills`).
    Fill(usize),
    /// The next fill in place of the one there.
    SwapFill,
    Vary(phrase::Vary),
    SavePhrase,
    /// A saved phrase (by name) at the bar at the playhead.
    PutPhrase(String),
    Import(PathBuf),
    FitToKit,
    CleanPads,
    LimbCheck,
    Rule(u8),
}

/// The ghost notes: hits softer than this are drawn small and hollow.
pub const GHOST_BELOW: u8 = 50;

/// DRUMMER's state in the Edit view.
#[derive(Default)]
pub struct DrummerUi {
    /// The kit of the shown track (by a hash of what it comes from).
    kit: RefCell<Option<(u64, KitKeys)>>,
    /// LIMB CHECK's marks for the shown take (by a hash of its notes).
    flags: RefCell<Option<(u64, Vec<limbs::Flag>)>>,
}

fn hash_of(f: impl FnOnce(&mut std::collections::hash_map::DefaultHasher)) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    f(&mut h);
    h.finish()
}

impl EditView {
    /// The kit the shown track plays now (cached; read again when the
    /// track's instrument, row names or piece tracks change).
    pub(in crate::ui) fn drummer_kit(&self, ctx: &Ctx) -> Option<KitKeys> {
        let t = self.track(ctx)?;
        let sig = hash_of(|h| {
            t.id.hash(h);
            if let Some(s) = &t.instrument {
                s.plugin.hash(h);
                for k in ["kit", "kitmap", "character"] {
                    crate::drumkit::string_slot(&s.state, k).hash(h);
                }
            }
            t.drum.names.hash(h);
            for p in ctx
                .project
                .tracks
                .iter()
                .filter(|p| p.x.midi_from == Some(t.id))
            {
                p.id.hash(h);
                if let Some(s) = &p.instrument {
                    crate::drumkit::string_slot(&s.state, "piece").hash(h);
                    crate::drumkit::string_slot(&s.state, "piece_map").hash(h);
                }
            }
        });
        if let Some((s, k)) = self.dr.kit.borrow().as_ref() {
            if *s == sig {
                return Some(k.clone());
            }
        }
        let k = drummer::kit_of(ctx.project, t, ctx.dir);
        *self.dr.kit.borrow_mut() = Some((sig, k.clone()));
        Some(k)
    }

    /// Whether the track plays another kit than the one DRUMMER wrote
    /// its part for (FIT TO KIT would move hits).
    pub(in crate::ui) fn drummer_kit_changed(&self, ctx: &Ctx) -> bool {
        let Some(t) = self.track(ctx) else {
            return false;
        };
        if t.drum.roles.is_empty() || self.kit {
            return false;
        }
        let (Some(now), Some(take)) = (self.drummer_kit(ctx), self.take(ctx)) else {
            return false;
        };
        let was = drummer::written_kit(t);
        take.notes.iter().any(|n| match was.slot(n.2) {
            Some(s) => now.key(s).is_some_and(|k| k != n.2),
            None => false,
        })
    }

    /// Rows in limb order (cymbals, drums, feet) with their group, for a
    /// drum track's keys.
    pub(in crate::ui) fn drummer_order(
        &self,
        ctx: &Ctx,
        keys: &mut [u8],
        name: impl Fn(u8) -> String,
    ) -> Vec<(Option<drummer::Group>, bool)> {
        let Some(kit) = self.drummer_kit(ctx) else {
            return vec![(None, false); keys.len()];
        };
        // The kit's slot of a key, else what the row's name says (then
        // it is a rare row: a second key of a drum, or unknown).
        let slot = |k: u8| {
            kit.slot(k)
                .or_else(|| {
                    (kit.from == KitFrom::Gm)
                        .then(|| drummer::gm_slot(k))
                        .flatten()
                })
                .map(|s| (s, false))
                .or_else(|| {
                    drummer::guess(&name(k))
                        .map(|(d, a, i)| (drummer::Slot::new(d, a, i.unwrap_or(0)), true))
                })
        };
        let slots: Vec<(u8, Option<(drummer::Slot, bool)>)> =
            keys.iter().map(|&k| (k, slot(k))).collect();
        let of = |k: u8| slots.iter().find(|x| x.0 == k).and_then(|x| x.1);
        keys.sort_by_key(|&k| match of(k) {
            Some((s, _)) => (s.row_order(), 255 - k),
            // Keys no drum is known for: with the drums, high to low.
            None => ((1, 9, 0, 0), 255 - k),
        });
        keys.iter()
            .map(|&k| match of(k) {
                Some((s, second)) => (Some(s.group()), second || rare_art(s.art)),
                None => (Some(drummer::Group::Drums), true),
            })
            .collect()
    }

    /// LIMB CHECK's marks for the shown take (none when it is off or the
    /// track is no drum track).
    pub(in crate::ui) fn limb_flags(&self, ctx: &Ctx) -> Vec<limbs::Flag> {
        if !self.geo.hits || self.kit || self.track(ctx).is_some_and(|t| t.drum.limb_off) {
            return Vec::new();
        }
        let (Some(c), Some(kit)) = (self.clip(ctx), self.drummer_kit(ctx)) else {
            return Vec::new();
        };
        let Some(t) = c.midi() else {
            return Vec::new();
        };
        let start = c.start;
        let sig = hash_of(|h| {
            start.to_bits().hash(h);
            for n in &t.notes {
                (n.0.to_bits(), n.2, n.3, n.muted()).hash(h);
            }
            kit.rows.len().hash(h);
            ctx.tm.bpm_at(start).to_bits().hash(h);
        });
        if let Some((s, f)) = self.dr.flags.borrow().as_ref() {
            if *s == sig {
                return f.clone();
            }
        }
        let live: Vec<Note> = t.notes.iter().filter(|n| !n.muted()).copied().collect();
        let (hits, _) = drummer::to_hits(&live, &kit);
        let f = limbs::check(&hits, |b| ctx.tm.beat_to_secs(start + b));
        *self.dr.flags.borrow_mut() = Some((sig, f.clone()));
        f
    }

    /// The DRUMMER menu rows.
    pub(in crate::ui) fn drummer_rows(&self, ctx: &Ctx) -> Vec<Row<NoteAct>> {
        let d = |a: DrumAct| NoteAct::Drummer(a);
        let has_sel = !self.sel.is_empty();
        let t = self.track(ctx);
        let off = t.map(|t| t.drum.rules_off).unwrap_or(0);
        let grooves: Vec<Row<NoteAct>> = grooves::starters()
            .iter()
            .enumerate()
            .map(|(i, g)| Row::item(g.name, d(DrumAct::Groove(i))))
            .collect();
        let fills: Vec<Row<NoteAct>> = grooves::fills()
            .iter()
            .enumerate()
            .map(|(i, g)| Row::item(g.name, d(DrumAct::Fill(i))))
            .collect();
        let saved = phrase::load(&phrase::file());
        let mut put: Vec<Row<NoteAct>> = saved
            .iter()
            .map(|p| Row::item(p.name.clone(), d(DrumAct::PutPhrase(p.name.clone()))))
            .collect();
        if put.is_empty() {
            put.push(Row::off("NO PHRASES YET: SELECT HITS, SAVE PHRASE"));
        }
        let pack = t.and_then(|t| pack_dir(ctx, t));
        let mut mids: Vec<Row<NoteAct>> = import::offered(pack.as_deref(), ctx.dir, 40)
            .into_iter()
            .map(|p| {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                Row::item(name, d(DrumAct::Import(p)))
            })
            .collect();
        if mids.is_empty() {
            mids.push(Row::off("NO .MID FILES FOUND (DROP ONE ON THE WINDOW)"));
        }
        vec![
            Row::sub("GROOVE", grooves),
            Row::sub("FILL AT THE PLAYHEAD BAR", fills),
            Row::item("SWAP FILL", d(DrumAct::SwapFill)),
            Row::Sep,
            Row::sub(
                "VARY",
                vec![
                    Row::item("BUSIER", d(DrumAct::Vary(phrase::Vary::Busier))),
                    Row::item("SPARSER", d(DrumAct::Vary(phrase::Vary::Sparser))),
                    Row::item("LONGER (TWICE)", d(DrumAct::Vary(phrase::Vary::Longer))),
                    Row::item("SHORTER (HALF)", d(DrumAct::Vary(phrase::Vary::Shorter))),
                ],
            ),
            Row::when("SAVE PHRASE", has_sel, d(DrumAct::SavePhrase)),
            Row::sub("PUT PHRASE AT THE PLAYHEAD", put),
            Row::sub("IMPORT .MID BY ROLE", mids),
            Row::Sep,
            Row::item("FIT TO KIT", d(DrumAct::FitToKit)),
            Row::item("CLEAN UP PADS", d(DrumAct::CleanPads)),
            Row::Sep,
            Row::item("LIMB CHECK", d(DrumAct::LimbCheck))
                .ticked(!t.is_some_and(|t| t.drum.limb_off))
                .key("Shift+B"),
            Row::item(
                "CRASH CLOSES THE HI-HAT",
                d(DrumAct::Rule(RULE_CRASH_CLOSES_HAT)),
            )
            .ticked(off & RULE_CRASH_CLOSES_HAT == 0),
            Row::item(
                "ACCENT AFTER A FILL",
                d(DrumAct::Rule(RULE_ACCENT_AFTER_FILL)),
            )
            .ticked(off & RULE_ACCENT_AFTER_FILL == 0),
        ]
    }

    /// Where the DRUMMER menu opens: under its button, else at the
    /// pointer.
    pub(in crate::ui) fn drummer_menu_at(&self) -> (f32, f32) {
        if let Some((_, r)) = self
            .geo
            .items
            .iter()
            .find(|(h, _)| *h == super::Hw::Drummer)
        {
            return (r.x, r.bottom() + 2.0);
        }
        self.hover
            .unwrap_or((self.geo.roll.x + 40.0, self.geo.roll.y + 20.0))
    }

    /// Open the DRUMMER menu (B, or the DRUMMER button) at `x, y`.
    pub(in crate::ui) fn open_drummer_menu(
        &mut self,
        x: f32,
        y: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        if self.take(ctx).is_none() {
            out.push(Action::Say("DRUMMER: open a MIDI clip first".into()));
            return;
        }
        let kit = self.drummer_kit(ctx);
        let from = match kit.as_ref().map(|k| k.from) {
            Some(KitFrom::PieceTracks) => "THE PIECE TRACKS",
            Some(KitFrom::Pack) => "THE DRUM PACK",
            Some(KitFrom::Names) => "THE ROW NAMES",
            Some(KitFrom::Plugin) => "NIRUDRUMS",
            _ => "GENERAL MIDI",
        };
        let rows = self.drummer_rows(ctx);
        self.note_menu = Some(Menu::titled(
            &format!("DRUMMER · KIT FROM {from}"),
            rows,
            x,
            y,
            self.geo.r,
        ));
        out.push(Action::Redraw);
    }

    /// The beat range (clip relative) of the bar at the playhead, or of
    /// the clip's last bar when the playhead is outside it.
    fn playhead_bar(&self, ctx: &Ctx) -> Option<(f64, f64)> {
        let c = self.clip(ctx)?;
        let len = crate::model::clip_end(c, ctx.tm) - c.start;
        let mut at = ctx.status.beat;
        if at < c.start || at >= c.start + len {
            at = c.start + (len - 1e-6).max(0.0);
        }
        let b = ctx.tm.bar_start(ctx.tm.bar_of(at).0);
        Some((b - c.start, ctx.tm.bar_len(b)))
    }

    /// The beat range (clip relative) of the selection's bars, else the
    /// whole clip.
    fn sel_bars(&self, ctx: &Ctx) -> Option<(f64, f64)> {
        let c = self.clip(ctx)?;
        let t = c.midi()?;
        let len = crate::model::clip_end(c, ctx.tm) - c.start;
        if self.sel.is_empty() {
            return Some((0.0, len));
        }
        let a = self
            .sel
            .iter()
            .filter_map(|&i| t.notes.get(i).map(|n| n.0))
            .fold(f64::MAX, f64::min);
        let z = self
            .sel
            .iter()
            .filter_map(|&i| t.notes.get(i).map(|n| n.0))
            .fold(0.0f64, f64::max);
        let b0 = ctx.tm.bar_start(ctx.tm.bar_of(c.start + a).0) - c.start;
        let bz = ctx.tm.bar_start(ctx.tm.bar_of(c.start + z).0);
        let b1 = bz + ctx.tm.bar_len(bz) - c.start;
        Some((b0.max(0.0), b1))
    }

    /// Write `hits` over `from..to` of the shown take: the notes there
    /// on keys of the kit go, the hits come in on the kit's keys. One
    /// undo step, with the track's roles kept (FIT TO KIT later).
    fn drummer_write(
        &mut self,
        ctx: &Ctx,
        out: &mut Vec<Action>,
        mut hits: Vec<Hit>,
        (from, to): (f64, f64),
        what: &str,
    ) {
        let (Some(kit), Some(t)) = (self.drummer_kit(ctx), self.track(ctx).cloned()) else {
            return;
        };
        if t.drum.rules_off & RULE_CRASH_CLOSES_HAT == 0 {
            rules::crash_closes_hat(&mut hits);
        }
        // 1.17 human velocities: a player's velocities for the pattern's
        // plain hits, accents and ghosts (VEL 100: as the pattern says).
        if self.vel_human {
            if let Some(c) = self.clip(ctx) {
                let plain = crate::humanvel::with_feel(ctx.project, &t);
                for h in hits.iter_mut() {
                    let Some(class) = crate::humanvel::class_of(h.vel) else {
                        continue;
                    };
                    let (role, open) = crate::humanvel::drummer_role(h.slot.drum, h.slot.art);
                    let abs = c.start + h.at;
                    let (bar, beat, _) = ctx.tm.bar_of(abs.max(0.0));
                    let pos = abs.max(0.0) - ctx.tm.bar_start(bar);
                    h.vel =
                        crate::humanvel::velocity(role, open, pos, beat, class, plain, c.id as u64);
                }
            }
        }
        let (notes, dropped) = drummer::to_notes(&hits, &kit, grooves::PATTERN_TOMS);
        let Some(mut c) = self.clip(ctx).cloned() else {
            return;
        };
        let Some(take) = c.midi_mut() else {
            return;
        };
        let known = |k: u8| {
            kit.slot(k).is_some() || (kit.from == KitFrom::Gm && drummer::gm_slot(k).is_some())
        };
        take.notes
            .retain(|n| !(n.0 >= from - 1e-9 && n.0 < to - 1e-9 && known(n.2)));
        let n = notes.len();
        self.sel = add_notes(take, &notes);
        // The rows with hits show (USED ROWS), in limb order, unless the
        // track chose otherwise.
        if !t.drum.only_used && !t.drum.all_rows {
            self.drum_auto = Some((c.id, true));
        }
        self.commit(c, ctx, out);
        self.with_roles(&t, &kit, out);
        let miss = if dropped > 0 {
            format!(", {dropped} hits left out (the kit has no such drum)")
        } else {
            String::new()
        };
        out.push(Action::Say(format!(
            "{what}: {n} hits on the kit's drums{miss} (Ctrl+Z undoes)"
        )));
        out.push(Action::Redraw);
    }

    /// The clip edit just sent and the track's roles as one undo step.
    fn with_roles(&mut self, t: &Track, kit: &KitKeys, out: &mut Vec<Action>) {
        let roles = kit.roles();
        if t.drum.roles == roles {
            return;
        }
        let drum = DrumView {
            roles,
            ..t.drum.clone()
        };
        let set = Op::SetTrack {
            id: t.id,
            field: TrackField::Drum(drum),
        };
        match out
            .iter()
            .rposition(|a| matches!(a, Action::Op(Op::SetClip { .. })))
        {
            Some(i) => {
                if let Action::Op(clip) = out.remove(i) {
                    out.insert(
                        i,
                        Action::Op(Op::Batch {
                            ops: vec![clip, set],
                        }),
                    );
                }
            }
            None => out.push(Action::Op(set)),
        }
    }

    /// The hits of the shown take in `from..to` (by the kit DRUMMER
    /// last wrote the track with).
    fn hits_in(&self, ctx: &Ctx, from: f64, to: f64) -> Vec<Hit> {
        let (Some(t), Some(take)) = (self.track(ctx), self.take(ctx)) else {
            return Vec::new();
        };
        let kit = self.reading_kit(ctx, t);
        let notes: Vec<Note> = take
            .notes
            .iter()
            .filter(|n| n.0 >= from - 1e-9 && n.0 < to - 1e-9)
            .copied()
            .collect();
        drummer::to_hits(&notes, &kit).0
    }

    /// The kit to read the take's notes by: the one it was written for
    /// when DRUMMER wrote it, else the kit the track plays now.
    fn reading_kit(&self, ctx: &Ctx, t: &Track) -> KitKeys {
        if !t.drum.roles.is_empty() {
            return drummer::written_kit(t);
        }
        self.drummer_kit(ctx).unwrap_or_else(KitKeys::gm)
    }

    pub(in crate::ui) fn drummer_act(&mut self, a: DrumAct, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(t) = self.track(ctx).cloned() else {
            return;
        };
        let accent = t.drum.rules_off & RULE_ACCENT_AFTER_FILL == 0;
        let clip_len = self
            .clip(ctx)
            .map(|c| crate::model::clip_end(c, ctx.tm) - c.start)
            .unwrap_or(0.0);
        match a {
            DrumAct::Groove(i) => {
                let Some(g) = grooves::starters().into_iter().nth(i) else {
                    return;
                };
                let Some((a, b)) = self.sel_bars(ctx) else {
                    return;
                };
                let b = if b - a < g.beats() { a + g.beats() } else { b };
                let hits = g.hits(a, b);
                let what = format!("{} (about {} BPM)", g.name, g.bpm);
                self.drummer_write(ctx, out, hits, (a, b), &what);
            }
            DrumAct::Fill(i) => {
                let Some(f) = grooves::fills().into_iter().nth(i) else {
                    return;
                };
                let Some((bar, len)) = self.playhead_bar(ctx) else {
                    return;
                };
                let end = bar + len;
                let accent = accent && end < clip_len - 1e-9;
                let span = (end - f.beats(), if accent { end + 1e-3 } else { end });
                let mut groove = self.hits_in(ctx, span.0, end);
                if accent {
                    groove.extend(self.hits_in(ctx, end, end + 1e-3));
                }
                let hits = phrase::put_fill(&groove, &f, end, accent);
                self.drummer_write(ctx, out, hits, span, &format!("FILL {}", f.name));
            }
            DrumAct::SwapFill => {
                let fl = grooves::fills();
                let Some((bar, len)) = self.playhead_bar(ctx) else {
                    return;
                };
                let end = bar + len;
                let longest = fl.iter().map(|f| f.beats()).fold(0.0, f64::max);
                let here = self.hits_in(ctx, end - longest, end);
                let next = fl
                    .iter()
                    .enumerate()
                    .find_map(|(i, f)| {
                        phrase::which_fill(&here, end - f.beats(), end, &fl[i..=i]).map(|_| i)
                    })
                    .map(|i| (i + 1) % fl.len())
                    .unwrap_or(0);
                self.drummer_act(DrumAct::Fill(next), ctx, out);
            }
            DrumAct::Vary(how) => {
                let Some((a, b)) = self.sel_bars(ctx) else {
                    return;
                };
                let hits = self.hits_in(ctx, a, b);
                if hits.is_empty() {
                    out.push(Action::Say("VARY: no hits there".into()));
                    return;
                }
                let v = phrase::vary(&hits, a, b - a, how, self.grid(ctx).min(0.25));
                let to = match how {
                    phrase::Vary::Longer => a + 2.0 * (b - a),
                    _ => b,
                };
                let what = match how {
                    phrase::Vary::Busier => "BUSIER",
                    phrase::Vary::Sparser => "SPARSER",
                    phrase::Vary::Longer => "LONGER",
                    phrase::Vary::Shorter => "SHORTER",
                };
                self.drummer_write(ctx, out, v, (a, to), what);
            }
            DrumAct::SavePhrase => {
                let Some((a, b)) = self.sel_bars(ctx) else {
                    return;
                };
                let take = self.take(ctx).cloned().unwrap_or_default();
                let kit = self.reading_kit(ctx, &t);
                let notes: Vec<Note> = self
                    .sel
                    .iter()
                    .filter_map(|&i| take.notes.get(i).copied())
                    .collect();
                let (hits, _) = drummer::to_hits(&notes, &kit);
                let f = phrase::file();
                let name = phrase::free_name(&phrase::load(&f));
                let bar = ctx.tm.bar_len(a);
                let msg = match phrase::Phrase::of(&name, &hits, bar).map(|mut p| {
                    p.beats = p.beats.max(b - a).min(64.0);
                    phrase::save(&f, p)
                }) {
                    Some(Ok(())) => {
                        format!("Saved as {name}: DRUMMER > PUT PHRASE puts it back, on any kit")
                    }
                    Some(Err(e)) => format!("SAVE PHRASE: {e}"),
                    None => "SAVE PHRASE: select some hits first".into(),
                };
                out.push(Action::Say(msg));
            }
            DrumAct::PutPhrase(name) => {
                let Some(p) = phrase::load(&phrase::file())
                    .into_iter()
                    .find(|p| p.name == name)
                else {
                    return;
                };
                let Some((bar, _)) = self.playhead_bar(ctx) else {
                    return;
                };
                let hits = p.hits_at(bar);
                self.drummer_write(ctx, out, hits, (bar, bar + p.beats), &name);
            }
            DrumAct::Import(path) => match import::read_file(&path) {
                Ok(im) => {
                    let (a, _) = self.sel_bars(ctx).unwrap_or((0.0, 0.0));
                    let a = if self.sel.is_empty() { 0.0 } else { a };
                    let hits: Vec<Hit> =
                        im.hits.iter().map(|h| Hit { at: h.at + a, ..*h }).collect();
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    self.drummer_write(ctx, out, hits, (a, a + im.beats), &name);
                }
                Err(e) => out.push(Action::Say(format!("IMPORT .MID: {e}"))),
            },
            DrumAct::FitToKit => {
                let Some(kit) = self.drummer_kit(ctx) else {
                    return;
                };
                let from = drummer::written_kit(&t);
                let mut missing = 0;
                let mut moved = 0;
                let ok = self.edit_take(
                    ctx,
                    out,
                    |take: &mut MidiTake, _| {
                        let (n, m) = drummer::retarget(&take.notes, &from, &kit);
                        moved = n
                            .iter()
                            .zip(&take.notes)
                            .filter(|(a, b)| a.2 != b.2)
                            .count();
                        missing = m;
                        take.notes = n;
                        Some(Vec::new())
                    },
                    true,
                );
                if ok {
                    self.with_roles(&t, &kit, out);
                    let miss = if missing > 0 {
                        format!(", {missing} hits have no drum in this kit (left as they were)")
                    } else {
                        String::new()
                    };
                    out.push(Action::Say(format!(
                        "FIT TO KIT: {moved} hits moved to the kit's keys{miss} (Ctrl+Z undoes)"
                    )));
                }
            }
            DrumAct::CleanPads => {
                let Some(c) = self.clip(ctx) else {
                    return;
                };
                let origin = c.start;
                let grid = self.snap_grid(ctx);
                let strength = ctx.ui.strength;
                let tm = ctx.tm;
                let mut r = pads::Cleaned::default();
                self.edit_take(
                    ctx,
                    out,
                    |take: &mut MidiTake, sel| {
                        r = pads::clean(&mut take.notes, sel, origin, grid, strength, |b| {
                            tm.beat_to_secs(b)
                        });
                        Some(Vec::new())
                    },
                    false,
                );
                out.push(Action::Say(format!(
                    "CLEAN UP PADS: {} double hits gone, {} hits moved {:.0} % to the grid, dynamics kept (Ctrl+Z undoes)",
                    r.doubles,
                    r.moved,
                    strength * 100.0
                )));
            }
            DrumAct::LimbCheck => {
                // Kept per track in the project, as the drum grid's other
                // settings are (on for new tracks and old projects).
                let drum = DrumView {
                    limb_off: !t.drum.limb_off,
                    ..t.drum.clone()
                };
                let off = drum.limb_off;
                out.push(Action::Op(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Drum(drum),
                }));
                out.push(Action::Say(if off {
                    "LIMB CHECK off".into()
                } else {
                    "LIMB CHECK on: orange marks show what two hands and two feet cannot play (only a hint)".into()
                }));
                out.push(Action::Redraw);
            }
            DrumAct::Rule(bit) => {
                let drum = DrumView {
                    rules_off: t.drum.rules_off ^ bit,
                    ..t.drum.clone()
                };
                let on = drum.rules_off & bit == 0;
                let name = if bit == RULE_CRASH_CLOSES_HAT {
                    "CRASH CLOSES THE HI-HAT"
                } else {
                    "ACCENT AFTER A FILL"
                };
                out.push(Action::Op(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Drum(drum),
                }));
                out.push(Action::Say(format!(
                    "{name} {} (for what DRUMMER writes next)",
                    if on { "on" } else { "off" }
                )));
            }
        }
    }
}

/// The ways to play a drum shown only when used (a whole kit stays
/// short enough to see the kick and the crashes at once).
fn rare_art(a: drummer::Art) -> bool {
    use drummer::Art::*;
    matches!(
        a,
        Choke | Flam | Roll | Shank | TightClosed | HalfClosed | FootSplash | Edge | Rim
    )
}

/// The drum pack folder of the kit a track plays (for its demo MIDI).
fn pack_dir(ctx: &Ctx, t: &Track) -> Option<PathBuf> {
    if let Some(k) = crate::drumkit::totracks::kit_path(t, ctx.dir) {
        if k.is_dir() {
            return Some(k);
        }
        return k.parent().map(|p| p.to_path_buf());
    }
    ctx.project
        .tracks
        .iter()
        .filter(|p| p.x.midi_from == Some(t.id))
        .find_map(|p| {
            let s = p.instrument.as_ref()?;
            crate::drumkit::string_slot(&s.state, "pack_abs")
                .filter(|x| !x.is_empty())
                .map(PathBuf::from)
        })
}
