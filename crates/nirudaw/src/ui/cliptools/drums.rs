//! 1.5.2 drums: DRUMS TO MIDI's dialog (the hits are found by
//! `crate::drumsmidi`). The hits of a kick, snare or tom track's clip
//! (or a selection of it) become a MIDI clip for NIRUDRUMS on a new
//! track or the project's NIRUDRUMS track, in one undo step. LAYER keeps
//! the audio playing, REPLACE mutes it (a selection is split out first).
use super::*;
use crate::drumsmidi::{self as dm, Piece};
use crate::model::{MidiTake, Note, TrackKind};
use std::sync::Arc;

/// MODE's choices.
/// LAYER keeps the audio playing, REPLACE mutes it.
pub(super) const MODES: [&str; 2] = ["LAYER", "REPLACE"];
/// TO's choices (when the project has a NIRUDRUMS track).
pub(super) const TARGETS: [&str; 2] = ["NEW TRACK", "DRUM TRACK"];

// The settings' rows.
const PIECE: usize = 0;
const SENS: usize = 1;
const BLEED: usize = 2;
const GAP: usize = 3;
const DYN: usize = 4;
const MODE: usize = 5;
const TO: usize = 6;

/// What the dialog keeps between previews.
pub(super) struct State {
    /// The PIECE that MIN GAP was set for.
    pub piece: usize,
    /// Whether the track's name said the piece (else the sound does).
    pub named: bool,
    /// The marks clicked: kept or skipped (`drumsmidi::merge`).
    pub user: Vec<dm::Hit>,
    /// The other close mics compared for bleed (track names).
    pub mics: Vec<String>,
    /// The project's NIRUDRUMS track.
    pub target: Option<u32>,
}

pub(super) fn params() -> Vec<Param> {
    vec![
        Param::choice("PIECE", &dm::PIECES, 0),
        Param::new("SENSITIVITY", "%", 0.0, 100.0, 50.0),
        Param::new("BLEED", "%", 0.0, 100.0, 50.0),
        Param::new("MIN GAP", "ms", 5.0, 200.0, Piece::Kick.gap_ms()).steps(5.0, 1.0, 0),
        Param::new("DYNAMICS", "dB", 12.0, 60.0, 30.0).steps(1.0, 0.5, 1),
        Param::choice("MODE", &MODES, 0),
    ]
}

/// The files to read (this clip first, then the other close mics at the
/// same moment: frame offsets into each file, possibly before its start)
/// and the dialog's state. Err: no NIRUDRUMS.
pub(super) fn setup(
    ctx: &Ctx,
    t: &crate::model::Track,
    c: &Clip,
) -> Result<(Vec<(String, i64)>, State), String> {
    let main = c.audio().ok_or("DRUMS TO MIDI: an audio clip")?;
    let mut files = vec![(main.file.clone(), main.src as i64)];
    let s0 = ctx.tm.beat_to_sample(c.start);
    let mates = if ctx.status.groups_off {
        Vec::new()
    } else {
        crate::groups::mates(ctx.project, t.id)
    };
    let mut mics = Vec::new();
    for o in &ctx.project.tracks {
        if o.id == t.id || o.kind != TrackKind::Audio || dm::room_name(&o.name) {
            continue;
        }
        if dm::piece_of_name(&o.name).is_none() && !mates.contains(&o.id) {
            continue;
        }
        let Some(x) = crate::groups::partner(ctx.project, c, o.id, true) else {
            continue;
        };
        let Some(k) = x.audio() else { continue };
        let off = (s0 - ctx.tm.beat_to_sample(x.start)).round() as i64;
        files.push((k.file.clone(), k.src as i64 + off));
        mics.push(o.name.clone());
    }
    let named = dm::piece_of_name(&c.name).or_else(|| dm::piece_of_name(&t.name));
    let target = ctx
        .project
        .tracks
        .iter()
        .find(|x| {
            x.kind == TrackKind::Instrument
                && x.instrument
                    .as_ref()
                    .is_some_and(|s| s.plugin == "nirudrums")
        })
        .map(|x| x.id);
    if target.is_none() && !crate::plugins::find("nirudrums").is_some_and(|e| e.instrument()) {
        return Err("DRUMS TO MIDI: NIRUDRUMS is not here".into());
    }
    Ok((
        files,
        State {
            piece: named.map(|p| p.index()).unwrap_or(0),
            named: named.is_some(),
            user: Vec::new(),
            mics,
            target,
        },
    ))
}

/// The worker: the mono sound of each file over frames `a..b` of the
/// clip (silence where a file has none), measured.
pub(super) fn load(
    dir: &std::path::Path,
    files: &[(String, i64)],
    a: u64,
    b: u64,
    prog: &std::sync::atomic::AtomicU32,
) -> Result<Loaded, String> {
    use crate::engine::media::Media;
    let n = (b - a) as usize;
    let mut rate = 0;
    let mut sounds: Vec<Vec<f32>> = Vec::new();
    let all = files.len() as f32 + 2.0;
    let step = |k: f32| {
        prog.store(
            ((k / all) * 1000.0) as u32,
            std::sync::atomic::Ordering::Relaxed,
        )
    };
    for (i, (file, src)) in files.iter().enumerate() {
        let mut x = vec![0.0f32; n];
        match Media::open(&dir.join(file)) {
            Ok(m) if i == 0 || m.rate == rate => {
                if i == 0 {
                    rate = m.rate;
                }
                let k = m.channels.clamp(1, 2);
                for (j, v) in x.iter_mut().enumerate() {
                    let f = src + a as i64 + j as i64;
                    if f < 0 || f as u64 >= m.frames {
                        continue;
                    }
                    let s = (0..k).map(|ch| m.sample(f as u64, ch)).sum::<f32>() / k as f32;
                    *v = if s.is_finite() { s } else { 0.0 };
                }
            }
            Err(e) if i == 0 => return Err(e),
            // Another mic that cannot be read is silence (no bleed from it).
            _ => {}
        }
        sounds.push(x);
        step(i as f32 + 1.0);
    }
    let main = sounds.remove(0);
    let f = at::analyze(std::slice::from_ref(&main), rate.max(1), &mut |_| {});
    step(all - 1.0);
    let prep = dm::prepare(&main, &sounds, rate.max(1));
    Ok(Loaded {
        feats: vec![f],
        mono: Vec::new(),
        tempo: None,
        beats: None,
        pitch: Vec::new(),
        drums: Some(Arc::new(prep)),
        align: None,
        vocal: None,
        heard: None,
        refs: Vec::new(),
        tex: None,
    })
}

impl Dialog {
    fn drum_settings(&self) -> dm::Settings {
        let v = |i: usize| self.params.get(i).map(|p| p.value).unwrap_or(0.0);
        dm::Settings {
            sens: v(SENS) / 100.0,
            bleed: v(BLEED) / 100.0,
            gap_ms: v(GAP),
            dyn_db: v(DYN),
        }
    }

    fn drum_prep(&self) -> Option<Arc<dm::Prep>> {
        self.data.as_ref().and_then(|d| d.drums.clone())
    }

    /// The piece from the sound when the name did not say.
    pub(super) fn drums_tune(&mut self) {
        let Some(p) = self.drum_prep() else { return };
        let Some(st) = &mut self.drum else { return };
        let piece = if st.named {
            Piece::of(st.piece)
        } else {
            dm::piece_of_sound(&p)
        };
        st.piece = piece.index();
        self.params[PIECE].set(piece.index() as f32);
        self.params[GAP].set(piece.gap_ms());
    }

    /// The hits from the settings and the marks clicked.
    pub(super) fn drums_preview(&mut self) -> Preview {
        let piece = self.params[PIECE].value.round().max(0.0) as usize;
        if let Some(st) = &mut self.drum {
            // A new PIECE brings its retrigger hold.
            if piece != st.piece {
                st.piece = piece;
                self.params[GAP].set(Piece::of(piece).gap_ms());
            }
        }
        let Some(p) = self.drum_prep() else {
            return Preview::None;
        };
        let found = dm::find(&p, &self.drum_settings());
        let user = self.drum.as_ref().map(|s| s.user.as_slice()).unwrap_or(&[]);
        Preview::Drums(dm::merge(found, user, p.rate))
    }

    /// A click on mark `i`: kept becomes skipped and back.
    pub(super) fn drums_toggle(&mut self, i: usize, ctx: &Ctx) {
        let Preview::Drums(h) = &self.preview else {
            return;
        };
        let Some(mut m) = h.get(i).copied() else {
            return;
        };
        m.user = Some(!m.kept());
        self.drums_mark(m);
        self.update(ctx);
    }

    /// A click between marks: a hit there (its attack found nearby).
    pub(super) fn drums_add(&mut self, f: u64, ctx: &Ctx) {
        let Some(p) = self.drum_prep() else { return };
        let tol = (p.rate as u64 * 3 / 1000).max(1);
        let (h, near) = {
            let Preview::Drums(all) = &self.preview else {
                return;
            };
            let h = dm::added(&p, f, &self.drum_settings(), dm::top_of(all));
            let near = all
                .iter()
                .position(|x| x.at.abs_diff(h.at) <= tol)
                .map(|i| (i, all[i].kept()));
            (h, near)
        };
        match near {
            // A hit found there already: kept.
            Some((i, false)) => self.drums_toggle(i, ctx),
            Some(_) => {}
            None => {
                self.drums_mark(h);
                self.update(ctx);
            }
        }
    }

    fn drums_mark(&mut self, m: dm::Hit) {
        let rate = self.drum_prep().map(|p| p.rate).unwrap_or(48_000);
        let tol = (rate as u64 * 3 / 1000).max(1);
        if let Some(st) = &mut self.drum {
            st.user.retain(|u| u.at.abs_diff(m.at) > tol);
            st.user.push(m);
        }
    }

    pub(super) fn drums_summary(&self, h: &[dm::Hit]) -> String {
        let piece = Piece::of(self.params[PIECE].value.round().max(0.0) as usize);
        let kept = h.iter().filter(|x| x.kept()).count();
        let held = h.iter().filter(|x| x.bleed.is_some() && !x.kept()).count();
        let mics = self.drum.as_ref().map(|s| s.mics.as_slice()).unwrap_or(&[]);
        let from = if mics.is_empty() {
            " (no other kick, snare or tom track to compare)".to_string()
        } else {
            format!(", {held} held back as bleed")
        };
        let mode = if self.params[MODE].value.round() >= 1.0 {
            "audio muted"
        } else {
            "audio kept"
        };
        format!(
            "{kept} {} hits as key {}{from}, {mode}: click a mark to skip or keep it, between marks to add one",
            piece.name(),
            piece.key()
        )
    }

    /// The mark at `x` of the preview (4 px).
    pub(super) fn drums_mark_at(&self, pr: R, x: f32) -> Option<usize> {
        let Preview::Drums(h) = &self.preview else {
            return None;
        };
        h.iter()
            .enumerate()
            .map(|(i, m)| (i, (self.x_of(pr, m.at) - x).abs()))
            .filter(|(_, d)| *d <= 4.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    pub(super) fn drums_draw(&self, c: &mut Canvas, pr: R, ctx: &Ctx, h: &[dm::Hit]) {
        let pal = ctx.pal;
        for (i, m) in h.iter().enumerate() {
            let x = self.x_of(pr, m.at).round() + 0.5;
            if x < pr.x || x > pr.right() {
                continue;
            }
            let hot = self.hover == Some(Hit::Mark(i));
            if m.kept() {
                // Its height is its velocity.
                let top = pr.bottom() - 3.0 - (pr.h - 8.0) * (m.vel as f32 / 127.0);
                c.line(
                    x,
                    pr.bottom() - 2.0,
                    x,
                    top,
                    pal.accent,
                    0.95,
                    if hot { 2.5 } else { 1.5 },
                );
                c.rect(R::new(x - 2.5, top - 2.5, 5.0, 5.0), pal.accent, 1.0);
                if m.user == Some(true) {
                    // Added or kept by a click: ringed.
                    c.rrect_stroke(
                        R::new(x - 4.5, top - 4.5, 9.0, 9.0),
                        1.0,
                        pal.text,
                        0.9,
                        1.0,
                    );
                }
            } else {
                // Held back as bleed: a faint mark, a hollow box. Skipped
                // by a click: crossed out.
                let y = pr.y + 6.0;
                c.line(
                    x,
                    pr.bottom() - 2.0,
                    x,
                    y,
                    pal.text,
                    if hot { 0.8 } else { 0.35 },
                    1.0,
                );
                c.rrect_stroke(R::new(x - 3.0, y - 3.0, 6.0, 6.0), 1.0, pal.text, 0.7, 1.0);
                if m.user == Some(false) {
                    c.line(x - 4.0, y - 4.0, x + 4.0, y + 4.0, pal.accent, 1.0, 1.5);
                    c.line(x - 4.0, y + 4.0, x + 4.0, y - 4.0, pal.accent, 1.0, 1.5);
                }
            }
        }
    }

    /// APPLY: the notes (one undo step) and what is said.
    pub(super) fn drums_ops(
        &self,
        ctx: &Ctx,
        track: u32,
        c: &Clip,
        h: &[dm::Hit],
    ) -> Result<(Op, String), String> {
        let v = |i: usize| self.params.get(i).map(|p| p.value.round()).unwrap_or(0.0);
        let piece = Piece::of(v(PIECE).max(0.0) as usize);
        let key = piece.key();
        let kept: Vec<&dm::Hit> = h.iter().filter(|x| x.kept()).collect();
        if kept.is_empty() {
            return Err("DRUMS TO MIDI: no hits to write".into());
        }
        let tm = ctx.tm;
        let rate = ctx.project.sample_rate.max(1) as f64;
        let s0 = tm.beat_to_sample(c.start);
        let a = s0 + self.range.0 as f64;
        let z = s0 + self.range.1 as f64;
        let start = tm.sample_to_beat(a);
        let len = tm.sample_to_beat(z) - start;
        let off = dm::OFFSET_MS * rate / 1000.0;
        let beat = |at: u64| tm.sample_to_beat(a + at as f64 + off) - start;
        let mut notes: Vec<Note> = Vec::new();
        for (i, m) in kept.iter().enumerate() {
            let b = beat(m.at);
            if b < 0.0 || b >= len {
                continue;
            }
            let next = kept.get(i + 1).map(|n| beat(n.at)).unwrap_or(len);
            let l = (next - b).clamp(1.0 / 256.0, 0.25);
            notes.push(Note(b, l, key, m.vel.clamp(1, 127), 9));
        }
        let mut sim = ctx.project.clone();
        let mut ops: Vec<Op> = Vec::new();
        let push = |sim: &mut crate::model::Project, ops: &mut Vec<Op>, op: Op| -> bool {
            if crate::ops::apply(sim, &op).is_ok() {
                ops.push(op);
                true
            } else {
                false
            }
        };
        let st = self.drum.as_ref();
        let existing = st
            .and_then(|s| s.target)
            .filter(|_| self.params.get(TO).is_some_and(|p| p.value.round() >= 1.0));
        let tid = match existing {
            Some(id) => id,
            None => {
                let index = ctx
                    .project
                    .tracks
                    .iter()
                    .position(|x| x.id == track)
                    .map(|i| i + 1);
                let before: Vec<u32> = sim.tracks.iter().map(|x| x.id).collect();
                let add = Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: "NIRUDRUMS".into(),
                    plugin: Some("nirudrums".into()),
                    index,
                };
                if !push(&mut sim, &mut ops, add) {
                    return Err("DRUMS TO MIDI: no NIRUDRUMS track could be made".into());
                }
                let t = sim
                    .tracks
                    .iter()
                    .find(|x| !before.contains(&x.id))
                    .ok_or("DRUMS TO MIDI: the new track is missing")?;
                let id = t.id;
                // The hits as played: no humanize (the timing is the
                // drummer's already).
                let slot = t.instrument.clone();
                let unique = |id: u32| {
                    sim.tracks
                        .iter()
                        .flat_map(|t| t.instrument.iter().chain(&t.fx))
                        .filter(|s| s.id == id)
                        .count()
                        == 1
                };
                if let (Some(slot), Some(e)) = (
                    slot.filter(|s| unique(s.id)),
                    crate::plugins::find("nirudrums"),
                ) {
                    if let Some(hz) = e.param("humanize") {
                        let state = e.with_values(&slot.state, |v| {
                            let mut v = v.to_vec();
                            if let Some(x) = v.get_mut(hz) {
                                *x = 0.0;
                            }
                            v
                        });
                        push(&mut sim, &mut ops, Op::SetSlotState { id: slot.id, state });
                    }
                }
                id
            }
        };
        // The same span on that track already: this piece's notes in it
        // are replaced (so one clip holds the kit, a piece at a time).
        let same = sim.track(tid).and_then(|t| {
            t.clips
                .iter()
                .find(|x| {
                    (x.start - start).abs() < 1e-6
                        && matches!(&x.data, ClipData::Midi { len: l, .. } if (l - len).abs() < 1e-6)
                })
                .cloned()
        });
        let n = notes.len();
        let merged = match same {
            Some(x) => {
                let mut m = (*x).clone();
                if let ClipData::Midi { takes, .. } = &mut m.data {
                    if takes.is_empty() {
                        takes.push(MidiTake::default());
                    }
                    let k = m.take.min(takes.len() - 1);
                    let t = &mut takes[k];
                    t.notes.retain(|o| o.key() != key);
                    t.notes.extend(notes);
                    t.notes.sort_by(|p, q| p.0.total_cmp(&q.0));
                }
                push(&mut sim, &mut ops, Op::SetClip { clip: m });
                true
            }
            None => {
                let clip = Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start,
                    // On the drum track the clip gathers the kit.
                    name: if existing.is_some() {
                        "DRUMS FROM AUDIO".into()
                    } else {
                        format!("{} MIDI", self.name.to_uppercase())
                            .chars()
                            .take(32)
                            .collect()
                    },
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        len,
                        takes: vec![MidiTake {
                            notes,
                            cc: Vec::new(),
                        }],
                        looped: None,
                    },
                };
                push(&mut sim, &mut ops, Op::AddClip { track: tid, clip });
                false
            }
        };
        // REPLACE: the audio of the range muted (a selection split out).
        let replace = v(MODE) >= 1.0;
        if replace {
            let c_end = tm.sample_to_beat(s0 + clip_frames(c) as f64);
            let end = start + len;
            if end < c_end - 1e-9 {
                push(
                    &mut sim,
                    &mut ops,
                    Op::SplitClips {
                        ids: vec![c.id],
                        at: end,
                    },
                );
            }
            if start > c.start + 1e-9 {
                push(
                    &mut sim,
                    &mut ops,
                    Op::SplitClips {
                        ids: vec![c.id],
                        at: start,
                    },
                );
            }
            let part = sim.track(track).and_then(|t| {
                t.clips
                    .iter()
                    .find(|x| (x.start - start).abs() < 1e-6 && !x.is_midi())
                    .cloned()
            });
            if let Some(p) = part {
                let mut m = (*p).clone();
                m.mute = true;
                push(&mut sim, &mut ops, Op::SetClip { clip: m });
            }
        }
        let say = format!(
            "Drums to MIDI: {n} {} {} on {}{}{} (Ctrl+Z undoes)",
            piece.name(),
            if n == 1 { "note" } else { "notes" },
            if existing.is_some() {
                "the NIRUDRUMS track"
            } else {
                "a new NIRUDRUMS track"
            },
            if merged {
                ", in the clip already there"
            } else {
                ""
            },
            if replace {
                ", the audio muted"
            } else {
                ", the audio kept"
            },
        );
        Ok((Op::Batch { ops }, say))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drumsmidi::synth;
    use crate::ui::edit_tests::{demo, tmpdir, Fx, AUDIO};

    const KICK_CLIP: u32 = 9001;
    const KICK_TRACK: u32 = 9000;
    const BEAT: u32 = 3;
    const TOM_TRACK: u32 = 9002;
    const TOM_CLIP: u32 = 9003;

    /// The demo with its VOICE track named SNARE playing the synthetic
    /// snare mic, and KICK IN and TOM 2 tracks with clips at the same
    /// place playing the kick and tom mics.
    fn kit_fx(dir: &std::path::Path) -> (Fx, synth::Kit) {
        let mut fx = demo(dir);
        let k = synth::kit();
        let rate = fx.p.sample_rate;
        let w = |name: &str, x: &[f32]| {
            crate::engine::media::write_wav_f32(&fx.dir.join(name), rate, &[x, x]).expect("wav")
        };
        w("media/voice-001.wav", &k.snare_mic);
        w("media/kick-001.wav", &k.kick_mic);
        let mut c = fx.clip(AUDIO);
        if let ClipData::Audio { frames, takes, .. } = &mut c.data {
            *frames = k.snare_mic.len() as u64;
            takes.truncate(1);
            takes[0].src = 0;
        }
        c.take = 0;
        c.name = String::new();
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c.clone() }).unwrap();
        let i = fx.p.tracks.iter().position(|t| t.id == 4).unwrap();
        std::sync::Arc::make_mut(&mut fx.p.tracks[i]).name = "SNARE".into();
        w("media/tom-001.wav", &k.tom_mic);
        for (n, (tid, cid, name, file)) in [
            (KICK_TRACK, KICK_CLIP, "KICK IN", "media/kick-001.wav"),
            (TOM_TRACK, TOM_CLIP, "TOM 2", "media/tom-001.wav"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut t = (*fx.p.tracks[i]).clone();
            t.id = tid;
            t.name = name.into();
            let mut kc = c.clone();
            kc.id = cid;
            if let ClipData::Audio { takes, .. } = &mut kc.data {
                takes[0].file = file.into();
            }
            t.clips = vec![Arc::new(kc)];
            fx.p.tracks.insert(i + 1 + n, Arc::new(t));
        }
        // (The demo's ids run past its counter.)
        fx.p.next_id = 10_000;
        fx.version += 1;
        (fx, k)
    }

    fn open(fx: &Fx, clip: u32, range: Option<(u64, u64)>) -> Dialog {
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(
            Req {
                clip,
                tool: Tool::Drums,
                range,
            },
            &ctx,
            &mut out,
        )
        .unwrap_or_else(|| panic!("a dialog: {out:?}"));
        let t = std::time::Instant::now();
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 60, "the analysis hangs");
        }
        assert!(d.err.is_none(), "{:?}", d.err);
        d
    }

    fn hits(d: &Dialog) -> Vec<dm::Hit> {
        match &d.preview {
            Preview::Drums(h) => h.clone(),
            p => panic!("{p:?}"),
        }
    }

    fn enter(d: &mut Dialog, fx: &Fx) -> Vec<Action> {
        let k = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        d.key(&k, &fx.ctx()).expect("applied")
    }

    fn the_op(out: &[Action]) -> Op {
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|a| match a {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1, "one undo step: {out:?}");
        ops[0].clone()
    }

    /// The MIDI clips of track `id`.
    fn midi_on(fx: &Fx, id: u32) -> Vec<Clip> {
        fx.p.track(id)
            .map(|t| {
                t.clips
                    .iter()
                    .filter(|c| c.is_midi())
                    .map(|c| (**c).clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn notes(c: &Clip) -> Vec<Note> {
        match &c.data {
            ClipData::Midi { takes, .. } => takes[c.take].notes.clone(),
            _ => Vec::new(),
        }
    }

    /// The snare mic, to a new NIRUDRUMS track: every hit and ghost note
    /// on its sample, the kick's leak held back, softer ghosts, no
    /// humanize, one undo step that takes it all back.
    #[test]
    fn the_snare_becomes_notes_on_a_new_nirudrums_track() {
        let dir = tmpdir("drums-new");
        let (mut fx, k) = kit_fx(&dir);
        let mut d = open(&fx, AUDIO, None);
        assert_eq!(
            Piece::of(d.params[PIECE].value as usize),
            Piece::Snare,
            "from SNARE"
        );
        assert_eq!(d.params[GAP].value, Piece::Snare.gap_ms());
        assert_eq!(d.params.len(), 7, "TO: the demo has a NIRUDRUMS track");
        let h = hits(&d);
        let held = h.iter().filter(|x| x.bleed.is_some()).count();
        assert!(held >= 10, "the kick's leak held back: {held}");
        let s = d.summary(&fx.ctx());
        assert!(
            s.contains("21 snare hits") && s.contains("held back"),
            "{s}"
        );
        d.params[TO].set(0.0);
        let out = enter(&mut d, &fx);
        let op = the_op(&out);
        let before = fx.p.clone();
        let mut hist = crate::ops::History::default();
        hist.apply(&mut fx.p, &op).unwrap();
        fx.tm = crate::tempo::TempoMap::new(&fx.p.time, fx.p.sample_rate);
        assert_eq!(fx.p.tracks.len(), before.tracks.len() + 1);
        let t =
            fx.p.tracks
                .iter()
                .find(|t| !before.tracks.iter().any(|b| b.id == t.id))
                .unwrap();
        assert_eq!(t.kind, TrackKind::Instrument);
        let slot = t.instrument.clone().expect("NIRUDRUMS");
        assert_eq!(slot.plugin, "nirudrums");
        let e = crate::plugins::find("nirudrums").unwrap();
        let hz = e.param("humanize").unwrap();
        e.with_values(&slot.state, |v| {
            assert_eq!(v[hz], 0.0, "no humanize");
            v.to_vec()
        });
        // Just after the SNARE track.
        let at = fx.p.tracks.iter().position(|x| x.id == t.id).unwrap();
        assert_eq!(fx.p.tracks[at - 1].id, 4);
        let m = midi_on(&fx, t.id);
        assert_eq!(m.len(), 1);
        let n = notes(&m[0]);
        let mut truth: Vec<usize> = k.snares.iter().chain(&k.ghosts).copied().collect();
        truth.sort();
        assert_eq!(n.len(), truth.len());
        assert!(n.iter().all(|x| x.key() == 38 && x.ch() == 9));
        // Each note on its hit's sample.
        let audio = fx.clip(AUDIO);
        let s0 = fx.tm.beat_to_sample(audio.start);
        let mut worst: f64 = 0.0;
        let mut sum = 0.0;
        for (x, t) in n.iter().zip(&truth) {
            let at = fx.tm.beat_to_sample(m[0].start + x.start());
            let err = (at - (s0 + *t as f64)).abs() * 1000.0 / fx.p.sample_rate as f64;
            worst = worst.max(err);
            sum += err;
        }
        eprintln!(
            "drums to midi, snare: {} notes, timing mean {:.4} ms max {:.4} ms",
            n.len(),
            sum / n.len() as f64,
            worst
        );
        assert!(worst < 0.5, "{worst} ms");
        // Ghost notes softer.
        let vel = |t: usize| n[truth.iter().position(|x| *x == t).unwrap()].vel();
        assert!(vel(k.ghosts[0]) + 40 < vel(k.snares[0]));
        // LAYER: the audio plays on.
        assert!(!fx.clip(AUDIO).mute);
        // One undo step back to before.
        hist.undo(&mut fx.p).unwrap();
        assert_eq!(fx.p, before);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The kick, then the snare, to the project's NIRUDRUMS track: one
    /// clip holds both pieces; REPLACE mutes the audio; a second run on
    /// the same piece replaces its notes rather than doubling them.
    #[test]
    fn kick_and_snare_share_the_drum_tracks_clip_and_replace_mutes() {
        let dir = tmpdir("drums-kit");
        let (mut fx, k) = kit_fx(&dir);
        let before = midi_on(&fx, BEAT).len();
        let mut d = open(&fx, KICK_CLIP, None);
        assert_eq!(Piece::of(d.params[PIECE].value as usize), Piece::Kick);
        d.params[MODE].set(1.0);
        let out = enter(&mut d, &fx);
        let _ = the_op(&out);
        fx.apply(&out);
        assert!(fx.clip(KICK_CLIP).mute, "REPLACE mutes the kick's audio");
        let mut d = open(&fx, AUDIO, None);
        let out = enter(&mut d, &fx);
        fx.apply(&out);
        assert!(!fx.clip(AUDIO).mute);
        let m = midi_on(&fx, BEAT);
        assert_eq!(m.len(), before + 1, "one new clip for the kit");
        let kit = m
            .iter()
            .find(|c| notes(c).iter().any(|n| n.key() == 36))
            .unwrap();
        let n = notes(kit);
        let kicks = n.iter().filter(|x| x.key() == 36).count();
        let snares = n.iter().filter(|x| x.key() == 38).count();
        assert_eq!(
            (kicks, snares),
            (k.kicks.len(), k.snares.len() + k.ghosts.len())
        );
        assert!(n.windows(2).all(|w| w[0].start() <= w[1].start()));
        // The tom too: its fill as key 45, none of the kick or snare.
        let mut d = open(&fx, TOM_CLIP, None);
        assert_eq!(Piece::of(d.params[PIECE].value as usize), Piece::Tom2);
        let out = enter(&mut d, &fx);
        fx.apply(&out);
        let n = notes(midi_on(&fx, BEAT).iter().find(|c| c.id == kit.id).unwrap());
        assert_eq!(n.iter().filter(|x| x.key() == 45).count(), k.toms.len());
        // Again on the kick: its notes replaced, not doubled.
        let mut d = open(&fx, KICK_CLIP, None);
        let out = enter(&mut d, &fx);
        fx.apply(&out);
        let n = notes(midi_on(&fx, BEAT).iter().find(|c| c.id == kit.id).unwrap());
        assert_eq!(n.iter().filter(|x| x.key() == 36).count(), k.kicks.len());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A selection: the notes of that part only, and REPLACE splits it
    /// out and mutes just that part. Marks: a click skips a hit, a click
    /// between marks adds one.
    #[test]
    fn a_selection_and_the_marks() {
        let dir = tmpdir("drums-part");
        let (mut fx, k) = kit_fx(&dir);
        let (a, b) = (k.snares[2] as u64 - 2400, k.snares[6] as u64 + 2400);
        let mut d = open(&fx, AUDIO, Some((a, b)));
        let h = hits(&d);
        let kept = h.iter().filter(|x| x.kept()).count();
        let inside = k
            .snares
            .iter()
            .chain(&k.ghosts)
            .filter(|t| (**t as u64) >= a && (**t as u64) < b)
            .count();
        assert_eq!(kept, inside);
        // Click the first kept mark: skipped.
        let area = R::new(0.0, 0.0, 1280.0, 720.0);
        let l = d.layout(area);
        let i = h.iter().position(|x| x.kept()).unwrap();
        let x = d.x_of(l.preview, h[i].at);
        let click = |x: f32, y: f32| Mouse {
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            x,
            y,
            mods: Default::default(),
        };
        assert!(d
            .mouse(&click(x, l.preview.cy()), area, &fx.ctx())
            .is_none());
        assert_eq!(hits(&d).iter().filter(|x| x.kept()).count(), kept - 1);
        // A click on a held-back leak keeps it.
        let hh = hits(&d);
        let j = hh.iter().position(|x| x.bleed.is_some()).unwrap();
        let x = d.x_of(l.preview, hh[j].at);
        d.mouse(&click(x, l.preview.cy()), area, &fx.ctx());
        assert_eq!(hits(&d).iter().filter(|x| x.kept()).count(), kept);
        // The settings move: the marks stay.
        d.params[SENS].set(60.0);
        d.update(&fx.ctx());
        assert_eq!(hits(&d).iter().filter(|x| x.kept()).count(), kept);
        d.params[MODE].set(1.0);
        d.params[TO].set(0.0);
        let out = enter(&mut d, &fx);
        let _ = the_op(&out);
        fx.apply(&out);
        // The audio: before, the part (muted), after.
        let t = fx.p.track(4).unwrap();
        let audio: Vec<&Arc<Clip>> = t.clips.iter().filter(|c| !c.is_midi()).collect();
        assert_eq!(audio.len(), 3, "split out");
        assert_eq!(audio.iter().filter(|c| c.mute).count(), 1);
        let s0 = fx.tm.beat_to_sample(fx.clip(AUDIO).start);
        let part = audio.iter().find(|c| c.mute).unwrap();
        let ps = fx.tm.beat_to_sample(part.start);
        assert!((ps - (s0 + a as f64)).abs() < 1.0, "{ps} {}", s0 + a as f64);
        let new =
            fx.p.tracks
                .iter()
                .find(|t| t.name == "NIRUDRUMS" && t.id != BEAT)
                .unwrap();
        let m = midi_on(&fx, new.id);
        assert_eq!(m.len(), 1);
        assert!((fx.tm.beat_to_sample(m[0].start) - ps).abs() < 1.0);
        assert_eq!(notes(&m[0]).len(), kept);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Old projects: nothing in them changes until it is applied.
    #[test]
    fn an_old_project_is_not_touched() {
        let dir = tmpdir("drums-old");
        let (fx, _) = kit_fx(&dir);
        let before = fx.p.clone();
        let mut d = open(&fx, AUDIO, None);
        let k = KeyEvent {
            key: Some(Key::Escape),
            ..Default::default()
        };
        assert!(d.key(&k, &fx.ctx()).unwrap().is_empty());
        assert_eq!(fx.p, before);
        // A MIDI clip cannot be converted.
        let mut out = Vec::new();
        let midi =
            fx.p.tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .find(|c| c.is_midi())
                .unwrap()
                .id;
        assert!(Dialog::new(
            Req {
                clip: midi,
                tool: Tool::Drums,
                range: None
            },
            &fx.ctx(),
            &mut out
        )
        .is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `NIRUDAW_SHOTS=<dir>`: the dialog (both themes) and the result.
    #[test]
    fn drums_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use niruaudio::gui::canvas::Fonts;
        let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("drums-shots");
        let (mut fx, k) = kit_fx(&dir);
        let shot = |fx: &Fx, d: Option<&Dialog>, w: f32, h: f32, name: &str| {
            let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            let r = R::new(0.0, 41.0, w, h - 65.0);
            let mut rv = RecordView::new(
                Default::default(),
                std::rc::Rc::new(RefCell::new(PeakCache::new())),
            );
            let ctx = fx.ctx();
            crate::ui::view::View::draw(&mut rv, &mut c, r, &ctx);
            if let Some(d) = d {
                d.draw(&mut c, r, &ctx);
            }
            pm.save_png(outd.join(name)).unwrap();
        };
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            let short = if theme == "niru-noir" {
                "noir"
            } else {
                "light"
            };
            let mut d = open(&fx, AUDIO, None);
            shot(
                &fx,
                Some(&d),
                1920.0,
                1080.0,
                &format!("drums-snare-1920-{short}.png"),
            );
            // Zoomed on two bars, a mark skipped and the bleed visible.
            let f0 = k.snares[1] as u64 - 30_000;
            d.view = (f0, f0 + 120_000);
            let h = hits(&d);
            if let Some(i) = h.iter().position(|x| x.kept() && x.at > f0) {
                d.drums_toggle(i, &fx.ctx());
            }
            shot(
                &fx,
                Some(&d),
                1366.0,
                768.0,
                &format!("drums-snare-zoom-1366-{short}.png"),
            );
            let d = open(&fx, KICK_CLIP, None);
            shot(
                &fx,
                Some(&d),
                1366.0,
                768.0,
                &format!("drums-kick-1366-{short}.png"),
            );
        }
        // After: kick and snare on the NIRUDRUMS track.
        fx.theme("niru-noir");
        for c in [KICK_CLIP, AUDIO, TOM_CLIP] {
            let mut d = open(&fx, c, None);
            let out = enter(&mut d, &fx);
            fx.apply(&out);
        }
        shot(&fx, None, 1920.0, 1080.0, "drums-after-1920-noir.png");
        // The kit clip in the editor: the hits as drum notes.
        let kit = midi_on(&fx, BEAT)
            .into_iter()
            .find(|c| notes(c).iter().any(|n| n.key() == 36))
            .unwrap();
        fx.ui.edit_clip = Some(kit.id);
        let (w, h) = (1920.0f32, 1080.0f32);
        let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
        let mut v = crate::ui::edit::EditView::new();
        crate::ui::view::View::draw(&mut v, &mut c, R::new(0.0, 41.0, w, h - 65.0), &fx.ctx());
        pm.save_png(outd.join("drums-after-editor-1920-noir.png"))
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    // 1.5.2 integ
    /// DRUMS TO MIDI on an edit group (kick, snare and tom mics grouped),
    /// through the engine: REPLACE mutes the kick's audio only, the
    /// group's snare and tom clips stay as they were (each mic is
    /// converted on its own), a selection splits only the kick, and the
    /// notes are the same as without the group.
    #[test]
    fn drums_to_midi_on_an_edit_group_touches_only_its_mic() {
        let dir = tmpdir("drums-integ-group");
        let (mut fx, k) = kit_fx(&dir);
        for id in [4, KICK_TRACK, TOM_TRACK] {
            let i = fx.p.tracks.iter().position(|t| t.id == id).unwrap();
            Arc::make_mut(&mut fx.p.tracks[i]).x.group = Some(1);
        }
        fx.version += 1;
        let snare = fx.clip(AUDIO);
        let tom = fx.clip(TOM_CLIP);
        let mut h = crate::ops::History::default();
        let mut d = open(&fx, KICK_CLIP, None);
        d.params[MODE].set(1.0);
        let out = enter(&mut d, &fx);
        fx.apply_engine(&out, &mut h).expect("applied");
        assert!(fx.clip(KICK_CLIP).mute, "the kick's audio muted");
        assert_eq!(fx.clip(AUDIO), snare, "the grouped snare mic untouched");
        assert_eq!(fx.clip(TOM_CLIP), tom, "the grouped tom mic untouched");
        assert!(
            midi_on(&fx, BEAT)
                .iter()
                .any(|c| notes(c).iter().filter(|n| n.key() == 36).count() == k.kicks.len()),
            "the kick's notes, as without the group"
        );
        // A selection on the snare: only the snare is split and muted.
        let rate = fx.p.sample_rate as u64;
        let tracks = |fx: &Fx, id: u32| fx.p.track(id).unwrap().clips.len();
        let (nk, nt) = (tracks(&fx, KICK_TRACK), tracks(&fx, TOM_TRACK));
        let mut d = open(&fx, AUDIO, Some((rate * 2, rate * 4)));
        d.params[MODE].set(1.0);
        let out = enter(&mut d, &fx);
        fx.apply_engine(&out, &mut h).expect("applied");
        assert_eq!(tracks(&fx, 4), 3, "the snare split out");
        assert_eq!(tracks(&fx, KICK_TRACK), nk, "the kick not split");
        assert_eq!(tracks(&fx, TOM_TRACK), nt, "the tom not split");
        assert_eq!(fx.clip(TOM_CLIP), tom);
        // Both undo steps take it all back.
        h.undo(&mut fx.p).unwrap();
        h.undo(&mut fx.p).unwrap();
        assert_eq!(fx.clip(AUDIO), snare);
        assert!(!fx.clip(KICK_CLIP).mute);
        let _ = std::fs::remove_dir_all(dir);
    }

    // 1.5.2 integ
    /// DRUMS TO MIDI inside a linked part, through the engine: the notes
    /// come in the linked copy too (NEW TRACK and DRUM TRACK alike), the
    /// parts stay linked, one undo step takes it all back.
    #[test]
    fn drums_to_midi_in_a_linked_part_comes_in_its_copy() {
        let dir = tmpdir("drums-integ-link");
        let (mut fx, k) = kit_fx(&dir);
        let c = fx.clip(KICK_CLIP);
        let end = crate::model::clip_end(&c, &fx.tm);
        let a = 0.0;
        assert!(c.start >= a);
        let b = fx.tm.next_bar_line(end + 1e-6);
        let to = fx.link_copy(a, b, b);
        let copy_kick = |fx: &Fx| {
            fx.p.track(KICK_TRACK)
                .unwrap()
                .clips
                .iter()
                .find(|x| (x.start - (c.start + to - a)).abs() < 1e-6)
                .map(|x| (**x).clone())
                .expect("the kick in the copy")
        };
        let kicks_at = |fx: &Fx, tid: u32, from: f64, until: f64| -> usize {
            fx.p.track(tid)
                .map(|t| {
                    t.clips
                        .iter()
                        .filter(|x| x.is_midi() && x.start >= from - 1e-6 && x.start < until)
                        .map(|x| notes(x).iter().filter(|n| n.key() == 36).count())
                        .sum()
                })
                .unwrap_or(0)
        };
        // NEW TRACK, REPLACE.
        let mut h = crate::ops::History::default();
        let before = fx.p.clone();
        let mut d = open(&fx, KICK_CLIP, None);
        d.params[MODE].set(1.0);
        if let Some(p) = d.params.get_mut(TO) {
            p.set(0.0);
        }
        let out = enter(&mut d, &fx);
        let said = fx.apply_engine(&out, &mut h).expect("applied");
        assert_eq!(fx.linked(), 2, "still linked: {said:?}");
        let new =
            fx.p.tracks
                .iter()
                .find(|t| t.name == "NIRUDRUMS" && !before.tracks.iter().any(|x| x.id == t.id))
                .expect("a new NIRUDRUMS track")
                .id;
        assert_eq!(kicks_at(&fx, new, a, b), k.kicks.len());
        assert_eq!(
            kicks_at(&fx, new, to, to + b - a),
            k.kicks.len(),
            "{said:?}"
        );
        assert!(fx.clip(KICK_CLIP).mute && copy_kick(&fx).mute);
        h.undo(&mut fx.p).unwrap();
        assert_eq!(fx.p.tracks, before.tracks);
        assert_eq!(fx.linked(), 2);
        // DRUM TRACK, LAYER.
        let mut d = open(&fx, KICK_CLIP, None);
        let out = enter(&mut d, &fx);
        let said = fx.apply_engine(&out, &mut h).expect("applied");
        assert_eq!(fx.linked(), 2, "still linked: {said:?}");
        let here = kicks_at(&fx, BEAT, a, b);
        assert!(here >= k.kicks.len());
        assert_eq!(kicks_at(&fx, BEAT, to, to + b - a), here, "{said:?}");
        assert!(!copy_kick(&fx).mute);
        let _ = std::fs::remove_dir_all(dir);
    }
}
