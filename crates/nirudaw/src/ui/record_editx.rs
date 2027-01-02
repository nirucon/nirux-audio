//! 1.19 editx: the Record view's part of the editing workflow
//! (`crate::editx`): the markers keys (Shift+M a marker at the play
//! position with its name typed, Alt+Left/Right the previous and next
//! marker), LOCK (Ctrl+L, the padlock marks), RIPPLE (Alt+P), the note
//! marks on track headers and clips (the tooltip shows the note) and the
//! full RAZOR: Ctrl+drag over MIDI clips and automation lanes makes a
//! range too, Ctrl+Shift+drag adds one, a lit range drags along time
//! (Alt copies), Delete takes out what is in the ranges.
use super::*;
use crate::editx::Span;

impl RecordView {
    /// Every razor range: the one drawn last and the ones added.
    pub(super) fn all_ranges(&self) -> Vec<(f64, f64, Vec<u32>)> {
        let mut v = self.trange_more.clone();
        if let Some(r) = &self.trange {
            v.push(r.clone());
        }
        v
    }

    /// The razor ranges for `Op::Razor`.
    pub(super) fn razor_spans(&self) -> Vec<Span> {
        self.all_ranges()
            .into_iter()
            .map(|(start, end, tracks)| Span { start, end, tracks })
            .collect()
    }

    fn forget_ranges(&mut self) {
        self.trange = None;
        self.trange_more.clear();
    }

    /// How far a razor drag moves the ranges now (snapped, never before
    /// the song's start); 0 without one.
    pub(super) fn razor_drag_by(&self, g: &Geo, ctx: &Ctx) -> f64 {
        let Some(Drag::RazorMove { x0, x, .. }) = &self.drag else {
            return 0.0;
        };
        let spans = self.all_ranges();
        let Some(first) = spans.iter().map(|r| r.0).reduce(f64::min) else {
            return 0.0;
        };
        let d = self.beat_of(g, *x) - self.beat_of(g, *x0);
        let to = snap((first + d).max(0.0), ctx, ctx.project.free_time());
        to - first
    }

    /// A razor drag let go: the ranges' contents moved (or copied) there.
    pub(super) fn razor_move_up(
        &mut self,
        g: &Geo,
        x0: f32,
        x: f32,
        copy: bool,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        self.drag = Some(Drag::RazorMove { x0, x, copy });
        let by = self.razor_drag_by(g, ctx);
        self.drag = None;
        if by.abs() < 1e-9 {
            out.push(Action::Redraw);
            return;
        }
        out.push(Action::Op(Op::Razor {
            ranges: self.razor_spans(),
            by,
            copy,
        }));
        // The ranges go along with what they hold.
        if let Some(r) = self.trange.as_mut() {
            r.0 += by;
            r.1 += by;
        }
        for r in self.trange_more.iter_mut() {
            r.0 += by;
            r.1 += by;
        }
        out.push(Action::Say(format!(
            "{} the range {}",
            if copy { "Copied" } else { "Moved" },
            span_label(by.abs(), 0.0, ctx)
        )));
        out.push(Action::Redraw);
    }

    /// A press on the timeline that is a razor's: a drag of a lit range
    /// (Alt: copy), Ctrl+Shift+drag (one more range), Ctrl+drag over a
    /// MIDI clip (a range, as over empty lanes). True when taken.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ex_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        g: &Geo,
        row: Option<&Row>,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        if button != 1 || double || row.is_none() {
            return false;
        }
        if !m.mods.ctrl && self.in_trange(g, x, y, ctx) {
            self.drag = Some(Drag::RazorMove {
                x0: x,
                x,
                copy: m.mods.alt,
            });
            out.push(Action::Say(
                "Drag the range along time (Alt: a copy); Delete takes out what is in it".into(),
            ));
            return true;
        }
        if !m.mods.ctrl || m.mods.alt {
            return false;
        }
        let on_midi = self
            .clip_at(g, x, y, ctx)
            .is_some_and(|(_, c, _)| c.is_midi());
        if m.mods.shift && self.trange.is_none() {
            // Ctrl+Shift+drag without a razor range: the audio range
            // across clips, as before.
            return false;
        }
        if m.mods.shift {
            // One more range: the ones there stay.
            if let Some(r) = self.trange.take() {
                self.trange_more.push(r);
            }
        } else if on_midi {
            self.forget_ranges();
        } else {
            // A plain Ctrl+drag starts over (the lanes' own code goes on).
            self.trange_more.clear();
            return false;
        }
        self.sel = None;
        self.drag = Some(Drag::TimeRange {
            x0: x,
            y0: y,
            x1: x,
            y1: y,
        });
        true
    }

    /// The keys of 1.19: Shift+M, Alt+Left/Right, Ctrl+L, Alt+P, and
    /// Delete over razor ranges.
    pub(super) fn ex_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        let p = ctx.project;
        if k.shift && !k.ctrl && !k.alt && ch == Some('m') {
            let (markers, id) = crate::editx::add_marker(p, ctx.status.beat);
            let name = markers
                .iter()
                .find(|m| m.id == id)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            out.push(Action::Op(Op::SetMarkers { markers }));
            let mut ed = TextEdit::new(&name).with_max_len(40);
            ed.select_all();
            self.rename = Some((Rename::Marker(id), ed, R::default()));
            out.push(Action::Say(
                "A marker at the play position: type its name, Enter keeps it (Alt+Left/Right step through the markers)".into(),
            ));
            out.push(Action::Redraw);
            return true;
        }
        if k.alt && !k.ctrl && !k.shift && matches!(k.key, Some(Key::Left) | Some(Key::Right)) {
            let fwd = k.key == Some(Key::Right);
            match crate::editx::marker_step(p, ctx.status.beat, fwd) {
                Some(m) => {
                    let (bar, beat, _) = ctx.tm.bar_of(m.beat + 1e-9);
                    out.push(Action::Send(ToEngine::Transport {
                        cmd: TransportCmd::Locate { beat: m.beat },
                    }));
                    out.push(Action::Say(format!(
                        "{}  (bar {}.{})",
                        m.name,
                        bar + 1,
                        beat + 1
                    )));
                }
                None => out.push(Action::Say(
                    if fwd {
                        "No marker after the play position (Shift+M puts one there)"
                    } else {
                        "No marker before the play position"
                    }
                    .into(),
                )),
            }
            return true;
        }
        if k.ctrl && !k.alt && !k.shift && ch == Some('l') {
            self.toggle_lock(ctx, out);
            return true;
        }
        if k.alt && !k.ctrl && !k.shift && ch == Some('p') {
            let m = ctx.ui.ripple.step(false);
            out.push(Action::Ui(UiChange::Ripple(m)));
            out.push(Action::Say(m.say().into()));
            return true;
        }
        if matches!(k.key, Some(Key::Delete) | Some(Key::Backspace))
            && !k.ctrl
            && !k.alt
            && self.trange.is_some()
        {
            out.push(Action::Op(Op::Razor {
                ranges: self.razor_spans(),
                by: 0.0,
                copy: false,
            }));
            self.forget_ranges();
            out.push(Action::Say(
                "What was in the range is out (Ctrl+Z brings it back)".into(),
            ));
            out.push(Action::Redraw);
            return true;
        }
        false
    }

    /// Ctrl+L: LOCK the selected clips (all locked: unlock them), else
    /// the selected track.
    pub(super) fn toggle_lock(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        let p = ctx.project;
        let clips: Vec<&Arc<Clip>> = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| ctx.ui.clips.contains(&c.id))
            .collect();
        if !clips.is_empty() {
            let on = !clips.iter().all(|c| c.x.lock);
            let ops: Vec<Op> = clips
                .iter()
                .map(|c| {
                    let mut n = (***c).clone();
                    n.x.lock = on;
                    Op::SetClip { clip: n }
                })
                .collect();
            let n = ops.len();
            out.push(Action::Op(if n == 1 {
                ops.into_iter()
                    .next()
                    .unwrap_or(Op::Batch { ops: Vec::new() })
            } else {
                Op::Batch { ops }
            }));
            out.push(Action::Say(format!(
                "{} {} (Ctrl+L again {})",
                if on { "Locked" } else { "Unlocked" },
                if n == 1 {
                    "the clip".to_string()
                } else {
                    format!("{n} clips")
                },
                if on { "unlocks" } else { "locks" }
            )));
            return;
        }
        match ctx.ui.track.and_then(|id| p.track(id)) {
            Some(t) => {
                out.push(Action::Op(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Lock(!t.x.lock),
                }));
                out.push(Action::Say(format!(
                    "{} {}: its clips {}",
                    if t.x.lock { "Unlocked" } else { "Locked" },
                    t.name,
                    if t.x.lock {
                        "can be edited again"
                    } else {
                        "stay where they are"
                    }
                )));
            }
            None => out.push(Action::Say("Select clips or a track to lock".into())),
        }
    }

    /// The tooltip of a note or lock mark under (x, y).
    pub(super) fn ex_tip(&self, x: f32, y: f32) -> Option<(String, R)> {
        self.ex_marks
            .iter()
            .find(|(r, _)| r.grow(2.0).contains(x, y))
            .map(|(r, t)| (t.clone(), *r))
    }

    /// The note and padlock marks of a track header at `x` (the row's
    /// middle `cy`): where they end.
    pub(super) fn ex_header_marks(
        &mut self,
        c: &mut Canvas,
        t: &Track,
        x: f32,
        cy: f32,
        pal: &Palette,
    ) -> f32 {
        let mut x = x;
        if t.x.lock {
            let r = R::new(x, cy - 6.0, 12.0, 12.0);
            w::glyph(c, Glyph::Lock, r.cx(), r.cy(), 10.0, pal.label);
            self.ex_marks.push((
                r,
                format!(
                    "{} is locked: its clips stay as they are (Ctrl+L, the track menu)",
                    t.name
                ),
            ));
            x += 14.0;
        }
        if !t.x.notes.trim().is_empty() {
            let r = R::new(x, cy - 6.0, 12.0, 12.0);
            w::glyph(c, Glyph::Note, r.cx(), r.cy(), 10.0, pal.accent);
            self.ex_marks.push((r, note_tip(&t.x.notes)));
            x += 14.0;
        }
        x
    }

    /// The note and padlock marks in a clip's bottom right corner.
    pub(super) fn ex_clip_marks(
        &mut self,
        c: &mut Canvas,
        vr: R,
        clip: &Clip,
        t: &Track,
        ink: Rgb,
    ) {
        if vr.w < 30.0 || vr.h < 26.0 {
            return;
        }
        let mut x = vr.right() - 14.0;
        let y = vr.bottom() - 13.0;
        if clip.x.lock || t.x.lock {
            let r = R::new(x, y, 11.0, 11.0);
            c.rrect(r.grow(1.0), 2.0, Rgb::BLACK, 0.35);
            w::glyph(c, Glyph::Lock, r.cx(), r.cy(), 9.0, ink);
            self.ex_marks.push((
                r,
                if clip.x.lock {
                    "Locked: it is not moved, trimmed, split or deleted (Ctrl+L, the clip menu)"
                        .into()
                } else {
                    format!("{} is locked", t.name)
                },
            ));
            x -= 14.0;
        }
        if !clip.x.notes.trim().is_empty() {
            let r = R::new(x, y, 11.0, 11.0);
            c.rrect(r.grow(1.0), 2.0, Rgb::BLACK, 0.35);
            w::glyph(c, Glyph::Note, r.cx(), r.cy(), 9.0, ink);
            self.ex_marks.push((r, note_tip(&clip.x.notes)));
        }
    }
}

impl RecordView {
    // 1.21 import
    /// The LOSSY badge in the clip's lower left corner (`vr`: its visible
    /// part): the clip was imported from a lossy file (MP3, Ogg Vorbis).
    /// Its tooltip says which.
    pub(super) fn lossy_badge(&mut self, c: &mut Canvas, vr: R, format: &str) {
        if let Some(r) = lossy_badge_rect(vr) {
            c.rrect(r, 2.0, Rgb::BLACK, 0.5);
            c.text(
                Face::Mono,
                7.0,
                r.cx(),
                r.y + 1.5,
                Align::Center,
                Rgb(236, 200, 120),
                1.0,
                "LOSSY",
            );
            self.ex_marks.push((
                r,
                format!("Imported from {format}, a lossy file: a lossless source sounds better"),
            ));
        }
    }
}

/// Where the LOSSY badge goes on a clip whose visible part is `vr`
/// (None: too small for it).
pub(super) fn lossy_badge_rect(vr: R) -> Option<R> {
    (vr.w >= 64.0 && vr.h >= 26.0).then(|| R::new(vr.x + 4.0, vr.bottom() - 13.0, 32.0, 11.0))
}

/// A note as a tooltip: its first lines.
fn note_tip(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut s = lines
        .iter()
        .take(3)
        .copied()
        .collect::<Vec<_>>()
        .join("  /  ");
    if s.chars().count() > 160 {
        s = s.chars().take(157).collect::<String>() + "...";
    }
    if lines.len() > 3 {
        s.push_str("  ...");
    }
    format!("NOTE: {s}  (Ctrl+Alt+N: NOTES)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir};

    // 1.21 import
    #[test]
    fn the_lossy_badge_sits_in_the_corner_of_a_clip_big_enough() {
        let vr = R::new(100.0, 40.0, 200.0, 60.0);
        let r = lossy_badge_rect(vr).unwrap();
        assert!(vr.contains(r.x, r.y) && vr.contains(r.right(), r.bottom()));
        assert!(r.x < vr.cx(), "the left corner (the marks take the right)");
        assert!(lossy_badge_rect(R::new(0.0, 0.0, 40.0, 60.0)).is_none());
        assert!(lossy_badge_rect(R::new(0.0, 0.0, 200.0, 20.0)).is_none());
    }

    #[test]
    fn a_clip_from_an_mp3_draws_its_lossy_badge_with_a_tooltip() {
        let dir = tmpdir("ex-lossy");
        let mut fx = demo(&dir);
        let audio = crate::ui::edit_tests::AUDIO;
        for t in fx.p.tracks.iter_mut() {
            for c in Arc::make_mut(t).clips.iter_mut() {
                if c.id == audio {
                    if let ClipData::Audio { ext, .. } = &mut Arc::make_mut(c).data {
                        ext.lossy = Some("MP3".into());
                    }
                }
            }
        }
        fx.version += 1;
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let mut pm = tiny_skia::Pixmap::new(1600, 900).unwrap();
        let mut fonts = niruaudio::gui::canvas::Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, R::new(0.0, 41.0, 1600.0, 835.0), &fx.ctx());
        let (r, tip) = v
            .ex_marks
            .iter()
            .find(|m| m.1.contains("MP3"))
            .cloned()
            .expect("the badge's tooltip");
        assert!(tip.contains("lossy"), "{tip}");
        assert_eq!(v.ex_tip(r.cx(), r.cy()).map(|t| t.0), Some(tip));
        // Only that clip has one.
        assert_eq!(
            v.ex_marks.iter().filter(|m| m.1.contains("lossy")).count(),
            1
        );
    }

    fn key(ch: &str, ctrl: bool, alt: bool, shift: bool) -> KeyEvent {
        KeyEvent {
            text: Some(ch.to_string()),
            ctrl,
            alt,
            shift,
            ..Default::default()
        }
    }

    #[test]
    fn shift_m_drops_a_named_marker_at_the_play_position() {
        let dir = tmpdir("ex-marker");
        let mut fx = demo(&dir);
        fx.st.beat = 6.0;
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let mut out = Vec::new();
        assert!(v.ex_key(&key("M", false, false, true), &fx.ctx(), &mut out));
        fx.apply(&out);
        assert!(fx.p.markers.iter().any(|m| m.beat == 6.0));
        assert!(matches!(v.rename, Some((Rename::Marker(_), _, _))));
        // Alt+Left goes back to it from later on.
        fx.st.beat = 9.0;
        let mut out = Vec::new();
        let left = KeyEvent {
            key: Some(Key::Left),
            alt: true,
            ..Default::default()
        };
        assert!(v.ex_key(&left, &fx.ctx(), &mut out));
        assert!(out.iter().any(|a| matches!(
            a,
            Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Locate { beat }
            }) if *beat == 6.0
        )));
    }

    #[test]
    fn ctrl_l_locks_the_selected_clip_and_alt_p_steps_ripple() {
        let dir = tmpdir("ex-lock");
        let mut fx = demo(&dir);
        let id = fx.p.tracks[0].clips[0].id;
        fx.ui.clips = vec![id];
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let mut out = Vec::new();
        assert!(v.ex_key(&key("l", true, false, false), &fx.ctx(), &mut out));
        fx.apply(&out);
        assert!(fx.p.find_clip(id).unwrap().1.x.lock);
        let mut out = Vec::new();
        assert!(v.ex_key(&key("p", false, true, false), &fx.ctx(), &mut out));
        fx.apply(&out);
        assert_eq!(fx.ui.ripple, crate::editx::RippleMode::Track);
    }

    #[test]
    fn delete_over_a_razor_range_takes_out_midi_in_it() {
        let dir = tmpdir("ex-razor");
        let mut fx = demo(&dir);
        let t =
            fx.p.tracks
                .iter()
                .find(|t| t.clips.iter().any(|c| c.is_midi()))
                .unwrap()
                .clone();
        let c = t.clips.iter().find(|c| c.is_midi()).unwrap().clone();
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        v.trange = Some((c.start, c.start + 1.0, vec![t.id]));
        let mut out = Vec::new();
        let del = KeyEvent {
            key: Some(Key::Delete),
            ..Default::default()
        };
        assert!(v.ex_key(&del, &fx.ctx(), &mut out));
        assert!(v.trange.is_none());
        fx.apply(&out);
        let after = fx.p.track(t.id).unwrap();
        assert!(after
            .clips
            .iter()
            .all(|x| clip_end(x, &fx.tm) <= c.start + 1e-6 || x.start >= c.start + 1.0 - 1e-6));
    }
}
