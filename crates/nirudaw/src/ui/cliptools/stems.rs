//! 1.21 stems: STEM SPLIT's dialog (`crate::stems` does the work;
//! `nirudaw stems split` is the same from a shell).
//!
//! Opened from an audio clip's PROCESS > STEMS or PROCESS SELECTION >
//! STEMS. MODEL picks 4 STEMS (vocals, drums, bass, other) or 5 STEMS
//! (and piano); THREADS how many cores it may use (at low priority).
//! Without the model on this computer APPLY (Enter) fetches it first,
//! once, its size shown; then APPLY splits on a worker thread with a
//! progress bar; CANCEL (Esc) stops it. It never runs while the project
//! records: it will not start, and a split running waits until the
//! recording stops. When it is done APPLY adds the stems as new audio
//! tracks in a folder under the track, time-aligned to the frame, and
//! mutes the clip (or the selection): one undo step.
use super::*;
use crate::model::{AudioTake, TrackKind};
use crate::stems::{self as st, split::Control, Kind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub(super) const MODEL: &str = "MODEL";
pub(super) const THREADS: &str = "THREADS";
const MODELS: [&str; 2] = ["4 STEMS", "5 STEMS (+ PIANO)"];
/// Frames read around a selection (the clip pieces may round by one).
const MARGIN: u64 = 64;

pub(super) fn params() -> Vec<Param> {
    vec![
        Param::choice(MODEL, &MODELS, 0),
        Param::new(THREADS, "", 1.0, 16.0, st::default_threads() as f32).steps(1.0, 1.0, 0),
    ]
}

enum Done {
    Fetched(Result<(), String>),
    Split(Result<Option<Vec<st::Stem>>, String>),
}

struct Job {
    ctl: Arc<Control>,
    /// Bytes fetched (the download).
    bytes: Arc<AtomicU64>,
    fetch: Option<Kind>,
    rx: mpsc::Receiver<Done>,
    started: std::time::Instant,
}

pub(super) struct State {
    /// The project folder (the stems are in its media folder).
    dir: std::path::PathBuf,
    /// The recording read: file, first file frame, frames (the stems
    /// start at that file frame).
    file: String,
    base: u64,
    frames: u64,
    rate: u32,
    channels: usize,
    looped: bool,
    /// The whole clip (not a selection).
    whole: bool,
    job: Option<Job>,
    /// The stems written and the model and time they took.
    done: Option<(Vec<st::Stem>, Kind, f64)>,
    applied: bool,
    paused: bool,
}

/// The dialog for `r` (an audio clip, a range of it).
pub(super) fn open(r: &Req, ctx: &Ctx, out: &mut Vec<Action>) -> Option<Dialog> {
    let (t, c) = ctx.project.find_clip(r.clip)?;
    let say = |out: &mut Vec<Action>, s: &str| out.push(Action::Say(format!("Stem split: {s}")));
    let ClipData::Audio { frames, looped, .. } = &c.data else {
        say(out, "an audio clip");
        return None;
    };
    if !c.comp.is_empty() {
        say(out, "flatten the comp first (RENDER CLIP)");
        return None;
    }
    let Some(take) = c.audio() else {
        say(out, "the clip has no recording");
        return None;
    };
    let range = r
        .range
        .map(|(a, b)| (a.min(*frames), b.min(*frames)))
        .filter(|(a, b)| b > a)
        .unwrap_or((0, *frames));
    let whole = range == (0, *frames);
    if looped.is_some() && !whole {
        say(out, "unloop it first (RENDER CLIP)");
        return None;
    }
    let m = match crate::engine::media::Media::open(&ctx.dir.join(&take.file)) {
        Ok(m) => m,
        Err(e) => {
            say(out, &e);
            return None;
        }
    };
    // What the clip plays of its file: a looped clip its source, else
    // its frames (a selection with a margin each side).
    let (base, end) = match looped {
        Some((len, _)) => (take.src, take.src + len),
        None if whole => (take.src, take.src + frames),
        None => (
            (take.src + range.0).saturating_sub(MARGIN),
            take.src + range.1 + MARGIN,
        ),
    };
    let end = end.min(m.frames);
    if end <= base {
        say(out, "the recording is shorter than the clip");
        return None;
    }
    let mut d = Dialog::midi_varispeed(r.clip, &c.name, &t.name, ctx);
    d.tool = Tool::Stems;
    d.midi = false;
    d.range = range;
    d.params = params();
    d.st = Some(State {
        dir: ctx.dir.to_path_buf(),
        file: take.file.clone(),
        base,
        frames: end - base,
        rate: m.rate,
        channels: m.channels.clamp(1, 2),
        looped: looped.is_some(),
        whole,
        job: None,
        done: None,
        applied: false,
        paused: false,
    });
    Some(d)
}

fn mb(b: u64) -> String {
    format!("{:.0} MB", b as f64 / 1e6)
}

fn mins(s: f64) -> String {
    if s < 90.0 {
        format!("{:.0} s", s.max(1.0))
    } else {
        format!("{:.0} min", s / 60.0)
    }
}

impl Dialog {
    fn st_kind(&self) -> Kind {
        let i = self
            .params
            .iter()
            .find(|p| p.label == MODEL)
            .map(|p| p.value.round() as usize)
            .unwrap_or(0);
        if i == 1 {
            Kind::Five
        } else {
            Kind::Four
        }
    }

    fn st_threads(&self) -> u32 {
        self.params
            .iter()
            .find(|p| p.label == THREADS)
            .map(|p| p.value.round().max(1.0) as u32)
            .unwrap_or(1)
    }

    pub(super) fn st_busy(&self) -> bool {
        self.st.as_ref().is_some_and(|s| s.job.is_some())
    }

    /// Ready for APPLY: nothing running (APPLY fetches, splits or adds).
    pub(super) fn st_ready(&self) -> bool {
        self.st.as_ref().is_some_and(|s| s.job.is_none())
    }

    pub(super) fn st_apply_label(&self) -> &'static str {
        let Some(s) = &self.st else { return "APPLY" };
        if s.job.is_some() {
            "WORKING"
        } else if s.done.as_ref().is_some_and(|d| d.1 == self.st_kind()) {
            "ADD STEMS"
        } else if !st::installed(self.st_kind()) {
            "DOWNLOAD"
        } else {
            "SPLIT"
        }
    }

    /// The worker's news; a recording holds a split that runs.
    pub(super) fn st_poll(&mut self, ctx: &Ctx) -> bool {
        let recording = ctx.status.recording || ctx.status.live_recording;
        let kind = self.st_kind();
        let Some(s) = self.st.as_mut() else {
            return false;
        };
        let Some(job) = &s.job else {
            return false;
        };
        job.ctl.pause.store(recording, Ordering::Relaxed);
        s.paused = recording;
        match job.rx.try_recv() {
            Ok(Done::Fetched(r)) => {
                s.job = None;
                match r {
                    Ok(()) => {
                        self.err = None;
                        // Straight on to the split.
                        self.st_start(ctx);
                    }
                    Err(e) => self.err = Some(format!("The model could not be fetched: {e}")),
                }
                true
            }
            Ok(Done::Split(r)) => {
                let job = s.job.take();
                let took = job
                    .map(|j| j.started.elapsed().as_secs_f64())
                    .unwrap_or(0.0);
                match r {
                    Ok(Some(stems)) => {
                        s.done = Some((stems, kind, took));
                        self.err = None;
                    }
                    Ok(None) => self.err = Some("Stopped".into()),
                    Err(e) => self.err = Some(e),
                }
                true
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                s.job = None;
                self.err = Some("The split stopped".into());
                true
            }
        }
    }

    /// Fetch the model or split (APPLY before there are stems).
    fn st_start(&mut self, ctx: &Ctx) {
        if ctx.status.recording || ctx.status.live_recording {
            self.err =
                Some("Stem split does not run while recording: stop the recording first".into());
            return;
        }
        let kind = self.st_kind();
        let threads = self.st_threads();
        let name = self.name.clone();
        let dir = ctx.dir.to_path_buf();
        let Some(s) = self.st.as_mut() else { return };
        if s.job.is_some() {
            return;
        }
        // Stems of the other model are dropped.
        if let Some((old, _, _)) = s.done.take() {
            for x in old {
                let _ = std::fs::remove_file(dir.join(&x.file));
            }
        }
        let ctl = Arc::new(Control::default());
        ctl.threads.store(threads, Ordering::Relaxed);
        let bytes = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();
        let fetch = !st::installed(kind);
        if !fetch {
            let need = st::memory_need(kind, s.frames, s.rate, s.channels);
            if let Some(free) = st::memory_free() {
                if need as f64 > free as f64 * 0.8 {
                    self.err = Some(format!(
                        "Stem split needs about {:.1} GB and {:.1} GB are free: split a selection (a song at a time)",
                        need as f64 / 1e9,
                        free as f64 / 1e9
                    ));
                    return;
                }
            }
        }
        let req = st::Req {
            dir,
            file: s.file.clone(),
            from: s.base,
            to: s.base + s.frames,
            kind,
            name,
        };
        let (c2, b2) = (ctl.clone(), bytes.clone());
        let spawned = std::thread::Builder::new()
            .name("nirudaw-stems".into())
            .spawn(move || {
                st::lower_priority();
                let done = if fetch {
                    Done::Fetched(st::install(
                        kind,
                        &|b| b2.store(b, Ordering::Relaxed),
                        &c2.cancel,
                    ))
                } else {
                    Done::Split(st::run(&req, &c2))
                };
                let _ = tx.send(done);
            });
        if let Err(e) = spawned {
            self.err = Some(format!("Stem split: {e}"));
            return;
        }
        self.err = None;
        s.job = Some(Job {
            ctl,
            bytes,
            fetch: fetch.then_some(kind),
            rx,
            started: std::time::Instant::now(),
        });
    }

    pub(super) fn st_summary(&self, _ctx: &Ctx) -> String {
        let Some(s) = &self.st else {
            return String::new();
        };
        if let Some(e) = &self.err {
            return e.clone();
        }
        let kind = self.st_kind();
        let spec = kind.spec();
        let secs = s.frames as f64 / s.rate.max(1) as f64;
        if let Some(j) = &s.job {
            if let Some(k) = j.fetch {
                return format!(
                    "Fetching the model: {} of {} (once; then it works offline)",
                    mb(j.bytes.load(Ordering::Relaxed)),
                    mb(k.spec().bytes)
                );
            }
            let p = j.ctl.progress.load(Ordering::Relaxed) as f64 / 1000.0;
            if s.paused {
                return "Waiting: the project is recording (the split goes on when it stops)"
                    .into();
            }
            let spent = j.started.elapsed().as_secs_f64();
            let left = if p > 0.03 {
                spent / p * (1.0 - p)
            } else {
                st::time_guess(secs, self.st_threads())
            };
            return format!(
                "Splitting into {} at low priority: {:.0} %, about {} left (CANCEL stops)",
                spec.sources.join(", "),
                p * 100.0,
                mins(left)
            );
        }
        if let Some((stems, k, took)) = &s.done {
            if *k == kind {
                return format!(
                    "Split in {}: APPLY adds {} tracks in a folder under the track, time-aligned, and mutes the {} (Ctrl+Z undoes)",
                    mins(*took),
                    stems.len(),
                    if self.st_whole() { "clip" } else { "selection" }
                );
            }
        }
        let guess = st::time_guess(secs, self.st_threads());
        if !st::installed(kind) {
            return format!(
                "The {} model is not on this computer: APPLY fetches it once ({}, {} on disk, Spleeter by Deezer, MIT), then splits {} in about {}",
                spec.label,
                mb(spec.bytes),
                mb(spec.files.iter().map(|f| f.2).sum()),
                mins(secs),
                mins(guess)
            );
        }
        format!(
            "APPLY splits {} of {} into {} (about {}, offline){}",
            mins(secs),
            if s.looped { "the loop" } else { "audio" },
            spec.sources.join(", "),
            mins(guess),
            if s.channels == 1 { "; mono stems" } else { "" }
        )
    }

    fn st_whole(&self) -> bool {
        self.st.as_ref().is_some_and(|s| s.whole)
    }

    /// APPLY: fetch, split, or (stems there) the tracks, one undo step.
    pub(super) fn st_apply(&mut self, ctx: &Ctx) -> Option<Vec<Action>> {
        let kind = self.st_kind();
        let s = self.st.as_ref()?;
        if s.job.is_some() {
            return None;
        }
        if !s.done.as_ref().is_some_and(|d| d.1 == kind) {
            self.st_start(ctx);
            return None;
        }
        match self.st_ops(ctx) {
            Ok((op, say)) => {
                if let Some(s) = self.st.as_mut() {
                    s.applied = true;
                }
                Some(vec![Action::Op(op), Action::Say(say)])
            }
            Err(e) => {
                self.err = Some(e);
                None
            }
        }
    }

    /// The new tracks, their clips, the folder and the muted source.
    fn st_ops(&self, ctx: &Ctx) -> Result<(Op, String), String> {
        let s = self.st.as_ref().ok_or("no split")?;
        let (stems, _, _) = s.done.as_ref().ok_or("no stems")?;
        let (t, c) = ctx.project.find_clip(self.clip).ok_or("the clip is gone")?;
        let (track, tname) = (t.id, t.name.clone());
        let c = (**c).clone();
        let frames = clip_frames(&c);
        let whole = self.range == (0, frames);
        let piece = if whole {
            c.clone()
        } else {
            pieces(&c, &[self.range], 0, ctx)
                .into_iter()
                .next()
                .ok_or("the selection is empty")?
        };
        let src = piece.audio().map(|k| k.src).ok_or("no recording")?;
        if src < s.base {
            return Err("the clip moved in its recording: split it again".into());
        }
        let mut sim = ctx.project.clone();
        let mut ops: Vec<Op> = Vec::new();
        let push =
            |sim: &mut crate::model::Project, ops: &mut Vec<Op>, op: Op| -> Result<(), String> {
                crate::ops::apply(sim, &op).map_err(|e| e.to_string())?;
                ops.push(op);
                Ok(())
            };
        let index = sim.tracks.iter().position(|x| x.id == track).map(|i| i + 1);
        let mut ids = Vec::new();
        for (k, stem) in stems.iter().enumerate() {
            let before: Vec<u32> = sim.tracks.iter().map(|x| x.id).collect();
            push(
                &mut sim,
                &mut ops,
                Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: stem.source.to_string(),
                    plugin: None,
                    index: index.map(|i| i + k),
                },
            )?;
            let id = sim
                .tracks
                .iter()
                .find(|x| !before.contains(&x.id))
                .map(|x| x.id)
                .ok_or("the new track is missing")?;
            ids.push(id);
            let mut clip = piece.clone();
            clip.id = 0;
            clip.mute = false;
            clip.take = 0;
            clip.comp.clear();
            clip.x = Default::default();
            clip.name = format!("{} {}", self.name, stem.source)
                .chars()
                .take(40)
                .collect();
            if let ClipData::Audio { takes, .. } = &mut clip.data {
                *takes = vec![AudioTake {
                    file: stem.file.clone(),
                    src: src - s.base,
                }];
            }
            push(&mut sim, &mut ops, Op::AddClip { track: id, clip })?;
        }
        push(
            &mut sim,
            &mut ops,
            Op::NewFolder {
                ids: ids.clone(),
                name: format!("{tname} STEMS"),
                index: None,
            },
        )?;
        // The source muted: the clip, or the selection split out of it.
        let mut m = if whole {
            Some(c.clone())
        } else {
            let tm = ctx.tm;
            let s0 = tm.beat_to_sample(c.start);
            let (b0, b1) = (
                tm.sample_to_beat(s0 + self.range.0 as f64),
                tm.sample_to_beat(s0 + self.range.1 as f64),
            );
            if self.range.1 < frames {
                push(
                    &mut sim,
                    &mut ops,
                    Op::SplitClips {
                        ids: vec![c.id],
                        at: b1,
                    },
                )?;
            }
            if self.range.0 > 0 {
                push(
                    &mut sim,
                    &mut ops,
                    Op::SplitClips {
                        ids: vec![c.id],
                        at: b0,
                    },
                )?;
            }
            sim.track(track).and_then(|x| {
                x.clips
                    .iter()
                    .find(|k| (k.start - b0).abs() < 1e-6 && !k.is_midi())
                    .map(|k| (**k).clone())
            })
        };
        if let Some(m) = m.as_mut() {
            m.mute = true;
            push(&mut sim, &mut ops, Op::SetClip { clip: m.clone() })?;
        }
        let say = format!(
            "Stem split: {} in a folder {tname} STEMS, the {} muted (Ctrl+Z undoes)",
            stems
                .iter()
                .map(|x| x.source.to_lowercase())
                .collect::<Vec<_>>()
                .join(", "),
            if whole { "clip" } else { "selection" }
        );
        Ok((Op::Batch { ops }, say))
    }

    /// The dialog closes: a split running stops; stems not added go.
    pub(super) fn st_stop(&mut self) {
        let Some(s) = self.st.as_mut() else { return };
        if let Some(j) = s.job.take() {
            j.ctl.cancel.store(true, Ordering::Relaxed);
        }
        if !s.applied {
            if let Some((stems, _, _)) = s.done.take() {
                for x in stems {
                    let _ = std::fs::remove_file(s.dir.join(&x.file));
                }
            }
        }
    }

    pub(super) fn st_draw(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(s) = &self.st else { return };
        let bar = R::new(pr.x + pr.w * 0.15, pr.cy() - 3.0, pr.w * 0.7, 6.0);
        if let Some(j) = &s.job {
            let p = match j.fetch {
                Some(k) => j.bytes.load(Ordering::Relaxed) as f32 / k.spec().bytes.max(1) as f32,
                None => j.ctl.progress.load(Ordering::Relaxed) as f32 / 1000.0,
            };
            let p = p.clamp(0.0, 1.0);
            c.rrect(bar, 3.0, pal.chassis_lo, 1.0);
            c.rrect(
                R::new(bar.x, bar.y, bar.w * p, 6.0),
                3.0,
                if s.paused { pal.warn } else { pal.accent },
                0.9,
            );
            return;
        }
        // The stems: one lane each, named (or the sources to come).
        let kind = self.st_kind();
        let names: Vec<&str> = match &s.done {
            Some((stems, k, _)) if *k == kind => stems.iter().map(|x| x.source).collect(),
            _ => kind.spec().sources.to_vec(),
        };
        let ready = s.done.as_ref().is_some_and(|d| d.1 == kind);
        let h = (pr.h - 16.0) / names.len().max(1) as f32;
        for (i, n) in names.iter().enumerate() {
            let r = R::new(pr.x + 10.0, pr.y + 8.0 + i as f32 * h, pr.w - 20.0, h - 4.0);
            c.rrect(
                r,
                3.0,
                if ready { pal.accent } else { pal.chassis_lo },
                if ready { 0.18 } else { 0.6 },
            );
            w::text_in(
                c,
                R::new(r.x + 8.0, r.y, r.w - 16.0, r.h),
                Face::Sans,
                9.5,
                Align::Left,
                if ready { pal.text } else { pal.label },
                1.0,
                n,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::{Control, Job};
    use crate::ui::edit_tests::{demo, tmpdir, Fx, AUDIO};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    fn dialog(fx: &Fx, range: Option<(u64, u64)>) -> Dialog {
        let ctx = fx.ctx();
        let mut out = Vec::new();
        Dialog::new(
            Req {
                clip: AUDIO,
                tool: Tool::Stems,
                range,
            },
            &ctx,
            &mut out,
        )
        .expect("the dialog opens")
    }

    /// Stems as the worker leaves them (plain files, no model).
    fn fake_stems(fx: &Fx, d: &mut Dialog) {
        let rate = fx.p.sample_rate;
        let frames = d.st.as_ref().unwrap().frames;
        let mut v = Vec::new();
        for n in ["VOCALS", "DRUMS", "BASS", "OTHER"] {
            let f = format!("media/voice-{}.wav", n.to_lowercase());
            let x = vec![0.1f32; frames as usize];
            crate::engine::media::write_wav_f32(&fx.dir.join(&f), rate, &[&x, &x]).unwrap();
            v.push(crate::stems::Stem {
                source: n,
                file: f,
                frames,
            });
        }
        d.st.as_mut().unwrap().done = Some((v, crate::stems::Kind::Four, 1.0));
    }

    fn one_op(out: &[Action]) -> Op {
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|a| if let Action::Op(o) = a { Some(o) } else { None })
            .collect();
        assert_eq!(ops.len(), 1, "one undo step");
        ops[0].clone()
    }

    #[test]
    fn stem_split_refuses_while_recording_and_adds_a_folder_in_one_step() {
        let dir = tmpdir("stems-apply");
        let mut fx = demo(&dir);
        let mut d = dialog(&fx, None);
        assert!(d.st_ready());
        // Recording: APPLY refuses and nothing starts.
        fx.st.recording = true;
        {
            let ctx = fx.ctx();
            assert!(d.apply(&ctx).is_none());
            assert!(!d.busy());
            let s = d.summary(&ctx);
            assert!(s.contains("while recording"), "{s}");
        }
        fx.st.recording = false;
        fake_stems(&fx, &mut d);
        assert_eq!(d.st_apply_label(), "ADD STEMS");
        let before = fx.p.tracks.len();
        let out = {
            let ctx = fx.ctx();
            d.apply(&ctx).expect("applied")
        };
        let op = one_op(&out);
        fx.apply(&[Action::Op(op)]);
        // Four tracks and their folder, right under the source.
        assert_eq!(fx.p.tracks.len(), before + 5);
        let pos = fx.p.tracks.iter().position(|t| t.name == "VOICE").unwrap();
        let folder = &fx.p.tracks[pos + 1];
        assert_eq!(folder.name, "VOICE STEMS");
        let src = fx.clip(AUDIO);
        assert!(src.mute, "the source is muted, not deleted");
        for (k, n) in ["VOCALS", "DRUMS", "BASS", "OTHER"].iter().enumerate() {
            let t = &fx.p.tracks[pos + 2 + k];
            assert_eq!(&t.name, n);
            assert_eq!(t.x.parent, Some(folder.id), "in the folder");
            let c = &t.clips[0];
            assert_eq!(c.start, src.start, "time-aligned");
            assert_eq!(clip_frames(c), clip_frames(&src));
            assert_eq!(
                c.audio().unwrap().src,
                0,
                "the stem starts where the clip plays"
            );
            assert!(!c.mute);
        }
        // Closing after APPLY keeps the files.
        d.st_stop();
        assert!(dir.join("media/voice-vocals.wav").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stem_split_of_a_selection_lines_up_with_the_muted_part() {
        let dir = tmpdir("stems-sel");
        let mut fx = demo(&dir);
        let rate = fx.p.sample_rate as u64;
        let range = (2 * rate + 123, 5 * rate + 7);
        let mut d = dialog(&fx, Some(range));
        let take_src = fx.clip(AUDIO).audio().unwrap().src;
        let base = d.st.as_ref().unwrap().base;
        assert_eq!(base, take_src + range.0 - super::MARGIN);
        fake_stems(&fx, &mut d);
        let out = {
            let ctx = fx.ctx();
            let say = d.summary(&ctx);
            assert!(say.contains("mutes the selection"), "{say}");
            d.apply(&ctx).unwrap()
        };
        let op = one_op(&out);
        fx.apply(&[Action::Op(op)]);
        let pos = fx.p.tracks.iter().position(|t| t.name == "VOICE").unwrap();
        let voice = &fx.p.tracks[pos];
        assert_eq!(voice.clips.len(), 3, "before, the muted part, after");
        let src = voice.clips.iter().find(|c| c.mute).unwrap().clone();
        let stem = fx.p.tracks[pos + 2].clips[0].clone();
        assert!((stem.start - src.start).abs() < 1e-9);
        assert_eq!(clip_frames(&stem), clip_frames(&src));
        // The stem plays the same recording frames as the muted part.
        assert_eq!(src.audio().unwrap().src, stem.audio().unwrap().src + base);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_the_dialog_removes_stems_not_added() {
        let dir = tmpdir("stems-close");
        let fx = demo(&dir);
        let mut d = dialog(&fx, None);
        fake_stems(&fx, &mut d);
        assert!(dir.join("media/voice-vocals.wav").exists());
        d.st_stop();
        assert!(!dir.join("media/voice-vocals.wav").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stem_split_is_in_process_and_the_selection_menu() {
        let dir = tmpdir("stems-menu");
        let fx = demo(&dir);
        let ctx = fx.ctx();
        let c = fx.clip(AUDIO);
        let rows = rows(&c, &ctx, |a| a);
        let found = |rows: &[Row<ToolAct>]| {
            rows.iter().any(|r| match r {
                Row::Sub { label, rows, .. } if label == STEMS => rows.iter().any(
                    |x| matches!(x, Row::Item { label, .. } if label.starts_with("STEM SPLIT")),
                ),
                _ => false,
            })
        };
        assert!(found(&rows), "PROCESS > STEMS > STEM SPLIT...");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The dialog draws in each state (idle, splitting, done);
    /// NIRUDAW_SHOTS=DIR writes the pictures.
    #[test]
    fn stem_split_pictures() {
        use niruaudio::gui::canvas::Fonts;
        let dir = tmpdir("stems-shots");
        let fx = demo(&dir);
        let shots = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
        for state in ["idle", "split", "done"] {
            let mut d = dialog(&fx, None);
            match state {
                "split" => {
                    let (_tx, rx) = mpsc::channel();
                    let ctl = Arc::new(Control::default());
                    ctl.progress.store(420, Ordering::Relaxed);
                    d.st.as_mut().unwrap().job = Some(Job {
                        ctl,
                        bytes: Arc::new(AtomicU64::new(0)),
                        fetch: None,
                        rx,
                        started: std::time::Instant::now(),
                    });
                    assert_eq!(d.st_apply_label(), "WORKING");
                    assert!(d.busy());
                    let ctx = fx.ctx();
                    assert!(d.summary(&ctx).contains("42 %"), "{}", d.summary(&ctx));
                }
                "done" => fake_stems(&fx, &mut d),
                _ => {}
            }
            let ctx = fx.ctx();
            let (w, h) = (1280.0, 760.0);
            let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            d.draw(&mut c, R::new(0.0, 41.0, w, h - 65.0), &ctx);
            drop(c);
            if let Some(o) = &shots {
                std::fs::create_dir_all(o).unwrap();
                pm.save_png(o.join(format!("stem-split-{state}.png")))
                    .unwrap();
            }
            d.st_stop();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
