//! 1.10.0 quant in the engine: QUANTIZE AUDIO and the warp markers
//! render each clip of a multitrack recording again from its recording
//! (`warp::base_of`) with one plan, made on the guide's sum, so every mic
//! gets the very same pieces. The renders run on a worker thread; all
//! the clips change in one undo step once all are done.
use super::*;
use crate::warp::{self, How, Warp};

/// The handles a warped take keeps on each side (seconds), as the align
/// takes.
const HANDLE_S: f64 = 1.0;

/// A warp render done: per clip its new take and warp.
pub(super) struct WarpDone {
    what: String,
    replace: bool,
    moved: usize,
    results: Result<Vec<(u32, AudioTake, Warp)>, String>,
}

/// What a warp job asks for.
pub struct WarpJob {
    pub what: String,
    pub clips: Vec<u32>,
    pub guide: Vec<u32>,
    pub marks: Vec<(u64, u64)>,
    pub span: (u64, u64),
    pub how: How,
    pub xf: u64,
    pub replace: bool,
}

/// One clip's part: its id, the recording (file, frame at clip frame 0)
/// and its length.
struct Item {
    id: u32,
    base: String,
    bsrc: u64,
    frames: u64,
}

impl Engine {
    pub(super) fn warp_takes(&mut self, j: WarpJob) {
        let what = j.what.clone();
        let mut items = match items_for(&self.dir, &self.project, &what, &j.clips) {
            Ok(v) => v,
            Err(e) => return self.message(&e, true),
        };
        let Some(frames) = items.first().map(|i| i.frames) else {
            return self.message(&format!("{what}: nothing to move"), false);
        };
        // Tracks recorded together only (the same frames everywhere).
        items.retain(|i| i.frames == frames);
        let dir = self.dir.clone();
        let (tx, rx) = mpsc::channel();
        let (ptx, prx) = mpsc::channel();
        let w2 = what.clone();
        let (replace, moved) = (j.replace, j.marks.iter().filter(|m| m.0 != m.1).count());
        std::thread::Builder::new()
            .name("nirudaw-warp".into())
            .spawn(move || {
                let mut last = Instant::now();
                let mut progress = |f: f32| {
                    if last.elapsed() > Duration::from_millis(100) {
                        last = Instant::now();
                        let _ = ptx.send(FromEngine::Progress {
                            what: w2.clone(),
                            done: f.min(0.999),
                        });
                    }
                };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    render_warps(&dir, &items, &j, &mut progress)
                }))
                .unwrap_or_else(|_| Err("the render failed".into()));
                let _ = ptx.send(FromEngine::Progress {
                    what: w2,
                    done: 1.0,
                });
                let _ = tx.send(WarpDone {
                    what: j.what,
                    replace,
                    moved,
                    results: r,
                });
            })
            .ok();
        self.workers.push(prx);
        self.warp_rx.push(rx);
        self.message(&format!("{what} ..."), false);
    }

    pub(super) fn warp_tick(&mut self) {
        let mut done = Vec::new();
        self.warp_rx.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                done.push(r);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for r in done {
            let results = match r.results {
                Ok(v) => v,
                Err(e) => {
                    self.message(&format!("{}: {e}", r.what), true);
                    continue;
                }
            };
            let mut ops = Vec::new();
            for (id, take, w) in results {
                let Some(c) = self
                    .project
                    .tracks
                    .iter()
                    .find_map(|t| t.clip(id).map(|c| (**c).clone()))
                else {
                    continue;
                };
                if let Some(l) = &self.mirror.leader {
                    l.media(&take.file);
                }
                self.broadcast(&FromEngine::Media {
                    file: take.file.clone(),
                });
                let n = with_warp(c, take, w, r.replace);
                ops.push(Op::SetClip { clip: n });
            }
            let k = ops.len();
            if k > 0 && self.apply(Op::Batch { ops }, None) {
                let on = if k == 1 {
                    String::new()
                } else {
                    format!(" on {k} tracks")
                };
                self.message(
                    &format!(
                        "{}: {} {} moved{on} (Ctrl+Z undoes; the recording stays under TAKES)",
                        r.what,
                        r.moved,
                        if r.moved == 1 { "hit" } else { "hits" }
                    ),
                    false,
                );
            }
        }
    }
}

// 1.11.0 quant2
/// The items of a warp job on clips `clips` of `project` (in `dir`):
/// Err when one is comped or looped, or its recording is gone.
fn items_for(
    dir: &Path,
    project: &Project,
    what: &str,
    clips: &[u32],
) -> Result<Vec<Item>, String> {
    let mut items: Vec<Item> = Vec::new();
    for id in clips {
        let Some(c) = project
            .tracks
            .iter()
            .find_map(|t| t.clip(*id).map(|c| (**c).clone()))
        else {
            continue;
        };
        let ClipData::Audio { frames, looped, .. } = &c.data else {
            continue;
        };
        if !c.comp.is_empty() || looped.is_some() {
            return Err(format!("{what}: flatten the comp or unloop the clip first"));
        }
        let Some((base, bsrc)) = warp::base_of(&c) else {
            continue;
        };
        if !dir.join(&base).exists() {
            return Err(format!(
                "{what}: the recording it was warped from ({base}) is gone; \
                 RENDER CLIP makes the take that plays the recording"
            ));
        }
        items.push(Item {
            id: *id,
            base,
            bsrc,
            frames: *frames,
        });
    }
    Ok(items)
}

// 1.11.0 quant2
/// A warp job done without an engine (`nirudaw quantize --apply`): the
/// renders as the engine makes them, and the clips playing their new
/// takes (one `Op::SetClip` each, for one `Op::Batch`), with the number
/// of hits moved.
pub fn render_offline(
    dir: &Path,
    project: &Project,
    j: WarpJob,
    progress: &mut dyn FnMut(f32),
) -> Result<(Vec<Op>, usize), String> {
    let mut items = items_for(dir, project, &j.what, &j.clips)?;
    let Some(frames) = items.first().map(|i| i.frames) else {
        return Ok((Vec::new(), 0));
    };
    items.retain(|i| i.frames == frames);
    let moved = j.marks.iter().filter(|m| m.0 != m.1).count();
    let results = render_warps(dir, &items, &j, progress)?;
    let mut ops = Vec::new();
    for (id, take, w) in results {
        let Some(c) = project
            .tracks
            .iter()
            .find_map(|t| t.clip(id).map(|c| (**c).clone()))
        else {
            continue;
        };
        ops.push(Op::SetClip {
            clip: with_warp(c, take, w, j.replace),
        });
    }
    Ok((ops, moved))
}

/// Clip `c` playing its new warped take `take` (`replace`: in place of
/// the warped take it plays, else added), with its warp; the warps of
/// takes it no longer has go.
fn with_warp(mut c: Clip, take: AudioTake, w: Warp, replace: bool) -> Clip {
    let was_warped = warp::warp_of(&c).is_some();
    let k = c.take;
    if let ClipData::Audio { takes, ext, .. } = &mut c.data {
        if replace && was_warped && k < takes.len() {
            takes[k] = take;
        } else {
            takes.push(take);
            c.take = takes.len() - 1;
        }
        ext.warps.retain(|x| takes.iter().any(|t| t.file == x.file));
        ext.warps.push(w);
    }
    c
}

/// The renders of a warp job: every item read from its recording over
/// the clip with handles (the same handles for all, so the frames of
/// every new take line up), one plan on the guide, each item rendered
/// with it into a new take.
fn render_warps(
    dir: &Path,
    items: &[Item],
    j: &WarpJob,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<(u32, AudioTake, Warp)>, String> {
    let frames = items.first().map(|i| i.frames).ok_or("no audio")?;
    let mut media = Vec::with_capacity(items.len());
    for i in items {
        media.push(Media::open(&dir.join(&i.base))?);
    }
    let rate = media[0].rate;
    let hand = (HANDLE_S * rate as f64) as u64;
    let h0 = items.iter().map(|i| i.bsrc).min().unwrap_or(0).min(hand);
    let len = (h0 + frames + hand) as usize;
    // Each item's channels over the rendered span, and its mono.
    let mut chans: Vec<Vec<Vec<f32>>> = Vec::with_capacity(items.len());
    for (k, (i, m)) in items.iter().zip(&media).enumerate() {
        let a = i.bsrc - h0;
        let c: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
            .map(|ch| {
                (0..len as u64)
                    .map(|f| {
                        let v = if a + f < m.frames {
                            m.sample(a + f, ch)
                        } else {
                            0.0
                        };
                        if v.is_finite() {
                            v
                        } else {
                            0.0
                        }
                    })
                    .collect()
            })
            .collect();
        chans.push(c);
        progress(0.3 * (k + 1) as f32 / items.len() as f32);
    }
    let mut guide = vec![0.0f32; len];
    for (i, c) in items.iter().zip(&chans) {
        if !j.guide.is_empty() && !j.guide.contains(&i.id) {
            continue;
        }
        let k = c.len().max(1) as f32;
        for (f, g) in guide.iter_mut().enumerate() {
            *g += c.iter().map(|ch| ch[f]).sum::<f32>() / k;
        }
    }
    let mut w = Warp {
        file: String::new(),
        base: String::new(),
        off: 0,
        how: j.how,
        span: (
            j.span.0.min(frames) + h0,
            j.span.1.min(frames).max(j.span.0.min(frames)) + h0,
        ),
        marks: j.marks.iter().map(|(f, t)| (f + h0, t + h0)).collect(),
        xf: j.xf,
    };
    w.tidy((rate as u64 / 100).max(1));
    let plan = warp::plan(&guide, rate, &w);
    progress(0.5);
    let mut out = Vec::with_capacity(items.len());
    for (k, (i, c)) in items.iter().zip(&chans).enumerate() {
        let r = warp::render_chans(c, &plan);
        let (file, _) = write_take(dir, &i.base, "warp", rate, &r)?;
        let mut wi = w.clone();
        wi.file = file.clone();
        wi.base = i.base.clone();
        wi.off = i.bsrc - h0;
        out.push((i.id, AudioTake { file, src: h0 }, wi));
        progress(0.5 + 0.5 * (k + 1) as f32 / items.len() as f32);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A kick-like hit: a falling sine with a click on top.
    fn hit(x: &mut [f32], at: usize, amp: f32) {
        for k in 0..9_000 {
            if at + k >= x.len() {
                break;
            }
            let t = k as f32 / RATE as f32;
            let f = 50.0 + 120.0 * (-t * 40.0).exp();
            x[at + k] += amp * (-t * 9.0).exp() * (t * f * std::f32::consts::TAU).sin();
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nirudaw-warp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("media")).unwrap();
        d
    }

    fn read(dir: &Path, file: &str) -> Vec<f32> {
        let m = Media::open(&dir.join(file)).unwrap();
        (0..m.frames).map(|f| m.sample(f, 0)).collect()
    }

    /// The first frame from `from` where the sound passes `thr`.
    fn onset(x: &[f32], from: usize, thr: f32) -> usize {
        (from..x.len()).find(|i| x[*i].abs() > thr).unwrap()
    }

    /// Two mics of one kit (the room 40 frames late, quieter), hits late
    /// by known amounts: one render moves both by the same pieces, each
    /// from its recording, the takes line up with the clip.
    #[test]
    fn a_multitrack_warp_moves_every_mic_the_same_from_its_recording() {
        let dir = tmp("multi");
        let n = 4 * RATE as usize;
        let late = [0i64, 700, -400, 900];
        let grid: Vec<usize> = (0..4).map(|k| 12_000 + k * 24_000).collect();
        let mut close = vec![0.0f32; n];
        let mut room = vec![0.0f32; n];
        for (g, l) in grid.iter().zip(late) {
            let a = (*g as i64 + l) as usize;
            hit(&mut close, a, 0.8);
            hit(&mut room, a + 40, 0.3);
        }
        for (f, x) in [("media/close.wav", &close), ("media/room.wav", &room)] {
            crate::engine::media::write_wav_f32(&dir.join(f), RATE, &[x]).unwrap();
        }
        // The clips start 0.125 s into their files.
        let src = RATE as u64 / 8;
        let frames = n as u64 - src;
        let items: Vec<Item> = ["media/close.wav", "media/room.wav"]
            .iter()
            .enumerate()
            .map(|(i, f)| Item {
                id: i as u32 + 1,
                base: f.to_string(),
                bsrc: src,
                frames,
            })
            .collect();
        let marks: Vec<(u64, u64)> = grid
            .iter()
            .zip(late)
            .map(|(g, l)| ((*g as i64 + l) as u64 - src, *g as u64 - src))
            .collect();
        let job = WarpJob {
            what: "test".into(),
            clips: vec![1, 2],
            guide: Vec::new(),
            marks: marks.clone(),
            span: (0, frames),
            how: How::Slice,
            xf: 192,
            replace: false,
        };
        let out = render_warps(&dir, &items, &job, &mut |_| {}).unwrap();
        assert_eq!(out.len(), 2);
        let h0 = out[0].1.src;
        assert_eq!(h0, src.min(RATE as u64), "a second of handle");
        let yc = read(&dir, &out[0].1.file);
        let yr = read(&dir, &out[1].1.file);
        for g in &grid {
            // Clip frame g - src is file frame g - src + h0.
            let at = (*g as u64 - src + h0) as usize;
            let c = onset(&yc, at - 600, 0.01);
            let r = onset(&yr, at - 600, 0.004);
            assert!(c.abs_diff(at) <= 2, "close hit at {c}, grid {at}");
            assert_eq!(r - c, 40, "the room keeps its distance");
        }
        // The warp says how it was made, for each from its recording.
        assert_eq!(out[1].2.base, "media/room.wav");
        assert_eq!(out[1].2.off, src - h0);
        assert_eq!(out[0].2.file, out[0].1.file);
        let back: Vec<(u64, u64)> = out[0]
            .2
            .marks
            .iter()
            .map(|(f, t)| (f - h0, t - h0))
            .collect();
        assert_eq!(back, marks);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A warped clip warped again starts from the recording: the same
    /// markers make the same sound, never a render of a render.
    #[test]
    fn a_warp_again_renders_from_the_recording() {
        let dir = tmp("again");
        let n = 3 * RATE as usize;
        let mut x = vec![0.0f32; n];
        for k in 0..5 {
            hit(&mut x, 6_000 + k * 24_000 + (k % 2) * 500, 0.7);
        }
        crate::engine::media::write_wav_f32(&dir.join("media/kick.wav"), RATE, &[&x]).unwrap();
        let mut c = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 7,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: n as u64,
                takes: vec![AudioTake {
                    file: "media/kick.wav".into(),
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
        let marks: Vec<(u64, u64)> = (0..5u64)
            .map(|k| (6_000 + k * 24_000 + (k % 2) * 500, 6_000 + k * 24_000))
            .collect();
        let job = |replace| WarpJob {
            what: "test".into(),
            clips: vec![7],
            guide: Vec::new(),
            marks: marks.clone(),
            span: (0, n as u64),
            how: How::Slice,
            xf: 192,
            replace,
        };
        let item = |c: &Clip| {
            let (base, bsrc) = warp::base_of(c).unwrap();
            vec![Item {
                id: 7,
                base,
                bsrc,
                frames: n as u64,
            }]
        };
        let first = render_warps(&dir, &item(&c), &job(false), &mut |_| {}).unwrap();
        let (_, t1, w1) = first.into_iter().next().unwrap();
        c = with_warp(c, t1.clone(), w1, false);
        assert_eq!(c.takes(), 2, "the recording stays under TAKES");
        assert_eq!(c.take, 1);
        assert_eq!(warp::base_of(&c).unwrap().0, "media/kick.wav");
        let second = render_warps(&dir, &item(&c), &job(true), &mut |_| {}).unwrap();
        let (_, t2, w2) = second.into_iter().next().unwrap();
        assert_ne!(t1.file, t2.file);
        assert_eq!(read(&dir, &t1.file), read(&dir, &t2.file), "the same sound");
        c = with_warp(c, t2.clone(), w2, true);
        assert_eq!(c.takes(), 2, "replaced, not added");
        assert_eq!(c.audio().unwrap().file, t2.file);
        let ClipData::Audio { ext, .. } = &c.data else {
            panic!()
        };
        assert_eq!(ext.warps.len(), 1, "the replaced take's warp went");
        let (m, _) = warp::clip_marks(&c).unwrap();
        assert_eq!(
            m,
            marks
                .iter()
                .map(|(f, t)| (*f as i64, *t as i64))
                .collect::<Vec<_>>()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
