//! 1.10.0 texture: the dialogs of the texture clip effects (REVERSE
//! REVERB, TAPE STOP, TAPE START, VARISPEED, FREEZE and LOFI; the sound
//! is `crate::texture`). They open from CLIP EFFECTS (Alt+right-click a
//! clip, Alt+X), the clip's PROCESS menu (TEXTURE) and PROCESS SELECTION.
//!
//! The worker reads up to 20 s of the clip (its start, its end and two
//! seconds at the play position). Every change of a setting renders a
//! preview of the result from them on a worker thread (one at a time, a
//! change while it runs starts the next run when it is done), drawn over
//! the original and played with PLAY or Space. APPLY sends the effect to
//! the engine: a new take of the clip (or of the selection), one undo
//! step.
use super::*;
use crate::texture as tx;
use std::sync::Arc;

/// The longest input the preview reads and renders (seconds).
pub(super) const PREVIEW_S: f64 = 20.0;
/// FREEZE: the longest moment GRAB takes (ms; the play position's window).
const GRAB_MAX_MS: f32 = 2000.0;
/// FREEZE in a selection: the longest moment (seconds).
const MOMENT_MAX_S: f64 = 60.0;

impl Tool {
    /// A texture clip effect (1.10.0).
    pub fn is_texture(self) -> bool {
        matches!(
            self,
            Tool::RevVerb
                | Tool::TapeStop
                | Tool::TapeStart
                | Tool::Varispeed
                | Tool::Freeze
                | Tool::Lofi
        )
    }
}

/// The texture tools in their menu order.
pub const TOOLS: [Tool; 6] = [
    Tool::RevVerb,
    Tool::TapeStop,
    Tool::TapeStart,
    Tool::Varispeed,
    Tool::Freeze,
    Tool::Lofi,
];

/// What the loader read for the preview.
pub(super) struct Audio {
    /// The first `PREVIEW_S` of the range and its last.
    head: Arc<Vec<Vec<f32>>>,
    tail: Arc<Vec<Vec<f32>>>,
    /// `GRAB_MAX_MS` from the play position (when it is in the range).
    play: Option<Arc<Vec<Vec<f32>>>>,
    rate: u32,
}

/// The dialog's state between previews.
pub(super) struct Tex {
    audio: Arc<Audio>,
    /// The last preview: the result, the input it was made from and the
    /// frame of the result where that input starts.
    out: Option<Arc<Vec<Vec<f32>>>>,
    shown: Option<(Arc<Vec<Vec<f32>>>, usize)>,
    rx: Option<mpsc::Receiver<Option<Vec<Vec<f32>>>>>,
    asked: Option<ClipFx>,
    dirty: bool,
    want_play: bool,
    pub(super) played: bool,
    sends: Vec<Action>,
}

// The rows.
const RV_LEN: usize = 0;
const RV_BEATS: usize = 1;
const RV_SPACE: usize = 2;
const RV_TONE: usize = 3;
const RV_DRY: usize = 4;
const TP_TIME: usize = 0;
const TP_BEATS: usize = 1;
const TP_CURVE: usize = 2;
const TP_AFTER: usize = 3;
const VS_ST: usize = 0;
const VS_CENTS: usize = 1;
const FZ_MODE: usize = 0;
const FZ_LEN: usize = 1;
const FZ_BEATS: usize = 2;
const FZ_SMEAR: usize = 3;
const FZ_DRIFT: usize = 4;
/// FREEZE on a whole clip only (a selection is its own moment).
const FZ_FROM: usize = 5;
const FZ_GRAB: usize = 6;
const LF_PRESET: usize = 0;
const LF_BITS: usize = 1;
const LF_RATE: usize = 2;
const LF_AA: usize = 3;
const LF_MEDIUM: usize = 4;
const LF_WOW: usize = 5;
const LF_HISS: usize = 6;
const LF_WEAR: usize = 7;
const LF_TOP: usize = 8;
const LF_MIX: usize = 9;

const RV_IN_BEATS: [&str; 5] = ["OFF", "1 BEAT", "2 BEATS", "1 BAR", "2 BARS"];
const TP_IN_BEATS: [&str; 5] = ["OFF", "1/4 BAR", "1/2 BAR", "1 BAR", "2 BARS"];
const FZ_IN_BEATS: [&str; 6] = ["OFF", "1 BAR", "2 BARS", "4 BARS", "8 BARS", "16 BARS"];
const SPACE_NAMES: [&str; 5] = ["PLATE", "HALL", "CATHEDRAL", "CAVE", "ABYSS"];
const AFTER: [&str; 2] = ["IN TIME", "DELAYED"];
const FZ_MODES: [&str; 2] = ["SPECTRAL", "GRAINS"];
const FZ_FROMS: [&str; 2] = ["CLIP START", "PLAY POSITION"];
const LF_PRESETS: [&str; 6] = [
    "CUSTOM",
    "CASSETTE DUB",
    "8-BIT",
    "WORN VHS",
    "RADIO",
    "DEMO TAPE",
];
const LF_BIT_NAMES: [&str; 9] = ["OFF", "16", "14", "12", "10", "8", "6", "5", "4"];
const LF_MEDIA: [&str; 5] = ["OFF", "VINYL", "AM RADIO", "VHS", "FILM"];

/// The settings of a texture tool (FREEZE's FROM and GRAB last: a
/// selection drops them).
pub(super) fn params(t: Tool) -> Vec<Param> {
    match t {
        Tool::RevVerb => vec![
            Param::new("LENGTH", "s", 1.0, 8.0, 2.0).steps(0.5, 0.1, 1),
            Param::choice("IN BEATS", &RV_IN_BEATS, 0),
            Param::choice("SPACE", &SPACE_NAMES, 2),
            Param::new("TONE", "%", 0.0, 100.0, 25.0),
            Param::new("DRY", "%", 0.0, 100.0, 100.0),
        ],
        Tool::TapeStop | Tool::TapeStart => {
            let mut v = vec![
                Param::new("TIME", "s", 0.2, 4.0, 1.0).steps(0.1, 0.05, 2),
                Param::choice("IN BEATS", &TP_IN_BEATS, 0),
                Param::choice("CURVE", &tx::CURVES, 0),
            ];
            if t == Tool::TapeStart {
                v.push(Param::choice("AFTER THE RAMP", &AFTER, 0));
            }
            v
        }
        Tool::Varispeed => vec![
            Param::new("SEMITONES", "", -24.0, 12.0, -5.0),
            Param::new("CENTS", "", -50.0, 50.0, 0.0),
        ],
        Tool::Freeze => vec![
            Param::choice("MODE", &FZ_MODES, 0),
            Param::new("LENGTH", "s", 1.0, 300.0, 16.0).steps(1.0, 0.1, 1),
            Param::choice("IN BEATS", &FZ_IN_BEATS, 0),
            Param::new("SMEAR", "%", 0.0, 100.0, 50.0),
            Param::new("DRIFT", "cents", 0.0, 100.0, 12.0),
            Param::choice("FROM", &FZ_FROMS, 0),
            Param::new("GRAB", "ms", 50.0, GRAB_MAX_MS, 300.0).steps(10.0, 1.0, 0),
        ],
        Tool::Lofi => {
            let d = tx::PRESETS[0].1;
            vec![
                Param::choice("PRESET", &LF_PRESETS, 1),
                Param::choice("BITS", &LF_BIT_NAMES, bits_index(d.bits)),
                Param::new("RATE", "kHz", 4.0, tx::RATE_OFF_KHZ, d.khz).steps(1.0, 0.1, 1),
                Param::choice("ANTI-ALIAS", &tx::AAS, d.aa as usize),
                Param::choice("MEDIUM", &LF_MEDIA, media_index(d.medium)),
                Param::new("WOW & FLUTTER", "%", 0.0, 100.0, d.wow),
                Param::new("HISS", "%", 0.0, 100.0, d.hiss),
                Param::new("WEAR", "%", 0.0, 100.0, d.wear),
                Param::new("TOP", "kHz", 2.0, tx::TOP_OPEN_KHZ, d.top_khz).steps(0.5, 0.1, 1),
                Param::new("MIX", "%", 0.0, 100.0, d.mix),
            ]
        }
        _ => Vec::new(),
    }
}

fn bits_index(b: u8) -> usize {
    tx::BITS.iter().position(|x| *x == b).unwrap_or(0)
}

fn media_index(m: u8) -> usize {
    tx::MEDIA.iter().position(|x| x.1 == m).unwrap_or(0)
}

/// The loader: the range's start and end (`PREVIEW_S` each) and the
/// moment at the play position `play` (frames of the clip).
pub(super) fn load(
    dir: &std::path::Path,
    files: &[(String, u64)],
    a: u64,
    b: u64,
    play: Option<u64>,
    prog: &std::sync::atomic::AtomicU32,
) -> Result<Loaded, String> {
    use crate::engine::media::Media;
    let (file, src) = files.first().ok_or("no take")?;
    let m = Media::open(&dir.join(file))?;
    let rate = m.rate.max(1);
    let read = |x: u64, y: u64| -> Arc<Vec<Vec<f32>>> {
        let s = (src + x).min(m.frames);
        let e = (src + y).min(m.frames).max(s);
        Arc::new(
            (0..m.channels.clamp(1, 2))
                .map(|ch| {
                    (s..e)
                        .map(|f| {
                            let v = m.sample(f, ch);
                            if v.is_finite() {
                                v
                            } else {
                                0.0
                            }
                        })
                        .collect()
                })
                .collect(),
        )
    };
    let pv = (PREVIEW_S * rate as f64) as u64;
    let head = read(a, b.min(a + pv));
    prog.store(500, std::sync::atomic::Ordering::Relaxed);
    let tail = read(b.saturating_sub(pv).max(a), b);
    let grab = (GRAB_MAX_MS as f64 / 1000.0 * rate as f64) as u64;
    let play = play
        .filter(|p| *p >= a && *p + 64 < b)
        .map(|p| read(p, b.min(p + grab)));
    prog.store(1000, std::sync::atomic::Ordering::Relaxed);
    Ok(Loaded {
        feats: Vec::new(),
        mono: Vec::new(),
        tempo: None,
        beats: None,
        pitch: Vec::new(),
        align: None,
        vocal: None,
        heard: None,
        drums: None,
        refs: Vec::new(),
        tex: Some(Arc::new(Audio {
            head,
            tail,
            play,
            rate,
        })),
    })
}

/// A clip's frame at the play position, if it is inside the clip.
pub(super) fn play_frame(c: &Clip, ctx: &Ctx) -> Option<u64> {
    let s = ctx.tm.beat_to_sample(ctx.status.beat) - ctx.tm.beat_to_sample(c.start);
    (s >= 0.0 && (s as u64) < clip_frames(c)).then_some(s as u64)
}

impl Dialog {
    fn tv(&self, i: usize) -> f32 {
        self.params.get(i).map(|p| p.value).unwrap_or(0.0)
    }

    fn tc(&self, i: usize) -> usize {
        self.tv(i).round().max(0.0) as usize
    }

    /// Beats from an IN BEATS row (0: OFF).
    fn in_beats(&self, row: usize, ctx: &Ctx) -> f64 {
        let k = self.tc(row);
        let start = ctx
            .project
            .find_clip(self.clip)
            .map(|(_, c)| c.start)
            .unwrap_or(0.0);
        let bar = ctx.tm.bar_len(start).max(1.0);
        match (self.tool, k) {
            (_, 0) => 0.0,
            (Tool::RevVerb, 1) => 1.0,
            (Tool::RevVerb, 2) => 2.0,
            (Tool::RevVerb, 3) => bar,
            (Tool::RevVerb, _) => 2.0 * bar,
            (Tool::Freeze, k) => bar * (1u32 << (k - 1).min(4)) as f64,
            (_, 1) => bar / 4.0,
            (_, 2) => bar / 2.0,
            (_, 3) => bar,
            _ => 2.0 * bar,
        }
    }

    /// Seconds from a length row, or its IN BEATS when that is on.
    fn secs_of(&self, len: usize, beats: usize, ctx: &Ctx) -> f32 {
        let b = self.in_beats(beats, ctx);
        if b <= 0.0 {
            return self.tv(len);
        }
        let start = ctx
            .project
            .find_clip(self.clip)
            .map(|(_, c)| c.start)
            .unwrap_or(0.0);
        let s = b * 60.0 / ctx.tm.bpm_at(start).max(1.0);
        let (lo, hi) = match self.tool {
            Tool::RevVerb => (0.25, 16.0),
            Tool::Freeze => (0.5, 600.0),
            _ => (0.05, 8.0),
        };
        (s as f32).clamp(lo, hi)
    }

    fn lofi_of(&self) -> tx::Lofi {
        tx::Lofi {
            bits: tx::BITS[self.tc(LF_BITS).min(tx::BITS.len() - 1)],
            khz: self.tv(LF_RATE),
            aa: self.tc(LF_AA).min(2) as u8,
            medium: tx::MEDIA[self.tc(LF_MEDIUM).min(tx::MEDIA.len() - 1)].1,
            wow: self.tv(LF_WOW),
            hiss: self.tv(LF_HISS),
            wear: self.tv(LF_WEAR),
            top_khz: self.tv(LF_TOP),
            mix: self.tv(LF_MIX),
        }
    }

    fn set_lofi(&mut self, l: &tx::Lofi) {
        let set = |p: &mut Vec<Param>, i: usize, v: f32| {
            if let Some(x) = p.get_mut(i) {
                x.set(v);
            }
        };
        set(&mut self.params, LF_BITS, bits_index(l.bits) as f32);
        set(&mut self.params, LF_RATE, l.khz);
        set(&mut self.params, LF_AA, l.aa as f32);
        set(&mut self.params, LF_MEDIUM, media_index(l.medium) as f32);
        set(&mut self.params, LF_WOW, l.wow);
        set(&mut self.params, LF_HISS, l.hiss);
        set(&mut self.params, LF_WEAR, l.wear);
        set(&mut self.params, LF_TOP, l.top_khz);
        set(&mut self.params, LF_MIX, l.mix);
    }

    /// FREEZE: the frame of the clip its moment starts at (FROM).
    fn freeze_at(&self, c: &Clip, ctx: &Ctx) -> u64 {
        if self.tc(FZ_FROM) == 1 {
            play_frame(c, ctx).unwrap_or(0)
        } else {
            0
        }
    }

    /// The effect the settings ask for (`at` FREEZE's frame of the clip).
    pub(super) fn tex_fx(&self, ctx: &Ctx, at: u64) -> ClipFx {
        match self.tool {
            Tool::RevVerb => ClipFx::RevVerb {
                secs: self.secs_of(RV_LEN, RV_BEATS, ctx),
                space: self.tc(RV_SPACE).min(tx::SPACES.len() - 1) as u8,
                tone: self.tv(RV_TONE) / 100.0,
                dry: self.tv(RV_DRY) / 100.0,
            },
            Tool::TapeStop => ClipFx::TapeStop {
                secs: self.secs_of(TP_TIME, TP_BEATS, ctx),
                curve: self.tc(TP_CURVE).min(2) as u8,
            },
            Tool::TapeStart => ClipFx::TapeStart {
                secs: self.secs_of(TP_TIME, TP_BEATS, ctx),
                curve: self.tc(TP_CURVE).min(2) as u8,
                in_time: self.tc(TP_AFTER) == 0,
            },
            Tool::Varispeed => ClipFx::Varispeed {
                semitones: (self.tv(VS_ST) + self.tv(VS_CENTS) / 100.0).clamp(-24.0, 12.0),
            },
            Tool::Freeze => {
                let rate = ctx.project.sample_rate.max(1) as f32;
                let part = self.params.len() <= FZ_FROM;
                let grab_ms = if part {
                    let n = (self.range.1 - self.range.0) as f32;
                    (n / rate * 1000.0).min(MOMENT_MAX_S as f32 * 1000.0)
                } else {
                    self.tv(FZ_GRAB)
                };
                ClipFx::Freeze {
                    at,
                    grab_ms,
                    secs: self.secs_of(FZ_LEN, FZ_BEATS, ctx),
                    smear: self.tv(FZ_SMEAR) / 100.0,
                    drift: self.tv(FZ_DRIFT),
                    grains: self.tc(FZ_MODE) == 1,
                }
            }
            _ => ClipFx::Lofi(self.lofi_of()),
        }
    }

    /// The settings changed (or the audio is in): LOFI's PRESET row, then
    /// a new preview unless the same one was just asked.
    pub(super) fn tex_update(&mut self, ctx: &Ctx) {
        if self.tool == Tool::Lofi {
            let now = self.tc(LF_PRESET);
            let was = self.tex_preset;
            if now != was && now > 0 {
                let p = tx::PRESETS[(now - 1).min(tx::PRESETS.len() - 1)].1;
                self.set_lofi(&p);
            } else if now > 0 && self.lofi_of() != tx::PRESETS[now - 1].1 {
                // A row moved off the preset: CUSTOM.
                if let Some(p) = self.params.get_mut(LF_PRESET) {
                    p.set(0.0);
                }
            }
            self.tex_preset = self.tc(LF_PRESET);
        }
        if self.midi {
            return;
        }
        if self.tex.is_none() {
            let Some(d) = self.data.as_mut() else { return };
            let Some(audio) = d.tex.take() else { return };
            self.tex = Some(Tex {
                audio,
                out: None,
                shown: None,
                rx: None,
                asked: None,
                dirty: false,
                want_play: false,
                played: false,
                sends: Vec::new(),
            });
        }
        let fx = self.tex_fx(ctx, 0);
        let freeze_play =
            self.tool == Tool::Freeze && self.params.len() > FZ_FROM && self.tc(FZ_FROM) == 1;
        let Some(s) = self.tex.as_mut() else { return };
        if s.asked == Some(fx) {
            return;
        }
        if s.rx.is_some() {
            s.dirty = true;
            return;
        }
        s.dirty = false;
        s.asked = Some(fx);
        let a = s.audio.clone();
        // The input: the start (the end for TAPE STOP), FREEZE's moment.
        let (input, fx) = match fx {
            ClipFx::TapeStop { .. } => (a.tail.clone(), fx),
            ClipFx::Freeze {
                grab_ms,
                secs,
                smear,
                drift,
                grains,
                ..
            } => {
                let src = if freeze_play {
                    a.play.clone().unwrap_or(a.head.clone())
                } else {
                    a.head.clone()
                };
                let g = ((grab_ms as f64 / 1000.0 * a.rate as f64) as usize)
                    .max(64)
                    .min(src.first().map(|c| c.len()).unwrap_or(0));
                let m: Vec<Vec<f32>> = src.iter().map(|c| c[..g].to_vec()).collect();
                (
                    Arc::new(m),
                    ClipFx::Freeze {
                        at: 0,
                        grab_ms,
                        secs: secs.min(PREVIEW_S as f32),
                        smear,
                        drift,
                        grains,
                    },
                )
            }
            _ => (a.head.clone(), fx),
        };
        let lead = match fx {
            ClipFx::RevVerb { secs, .. } => (secs as f64 * a.rate as f64) as usize,
            _ => 0,
        };
        s.shown = Some((input.clone(), lead));
        let rate = a.rate;
        let (tx_, rx) = mpsc::channel();
        let ok = std::thread::Builder::new()
            .name("nirudaw-texture-preview".into())
            .spawn(move || {
                let k = input.len().max(1);
                let pre = vec![vec![0.0f32; lead]; k];
                let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if input.first().is_none_or(|c| c.len() < 64) {
                        return None;
                    }
                    tx::render(fx, &input, &pre, rate, true, &mut |_| {}).ok()
                }))
                .ok()
                .flatten();
                let _ = tx_.send(out);
            })
            .is_ok();
        if ok {
            s.rx = Some(rx);
        }
    }

    /// The preview in: true when the look changed.
    pub(super) fn tex_poll(&mut self, ctx: &Ctx) -> bool {
        let Some(s) = self.tex.as_mut() else {
            return false;
        };
        let Some(rx) = &s.rx else { return false };
        match rx.try_recv() {
            Ok(o) => {
                s.rx = None;
                s.out = o.map(Arc::new);
                let again = s.dirty;
                let play = std::mem::take(&mut s.want_play);
                if again {
                    self.tex_update(ctx);
                    if play {
                        if let Some(s) = self.tex.as_mut() {
                            s.want_play = true;
                        }
                    }
                } else if play {
                    self.tex_play();
                }
                true
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                s.rx = None;
                true
            }
        }
    }

    pub(super) fn tex_running(&self) -> bool {
        self.tex.as_ref().is_some_and(|s| s.rx.is_some())
    }

    /// PLAY: the preview through the engine's audition.
    pub(super) fn tex_play(&mut self) {
        let Some(s) = self.tex.as_mut() else { return };
        if s.rx.is_some() || s.out.is_none() {
            s.want_play = true;
            return;
        }
        let Some(out) = s.out.clone() else { return };
        let path = Self::tex_listen_path();
        let refs: Vec<&[f32]> = out.iter().map(|c| c.as_slice()).collect();
        if crate::engine::media::write_wav_f32(&path, s.audio.rate, &refs).is_ok() {
            s.played = true;
            s.sends
                .push(Action::Send(ToEngine::Audition { path: Some(path) }));
            s.sends.push(Action::Say("Playing the preview".into()));
        }
    }

    pub(super) fn tex_sends(&mut self) -> Vec<Action> {
        self.tex
            .as_mut()
            .map(|s| std::mem::take(&mut s.sends))
            .unwrap_or_default()
    }

    pub(super) fn tex_played(&self) -> bool {
        self.tex.as_ref().is_some_and(|s| s.played)
    }

    pub(super) fn tex_listen_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("nirudaw-listen-{}-texture.wav", std::process::id()))
    }

    /// APPLY: the engine renders the effect into a new take of the clip
    /// (of every clip CLIP EFFECTS was opened for), or of the selection.
    pub(super) fn tex_apply(&self, ctx: &Ctx) -> Vec<Action> {
        let mut out = Vec::new();
        let Some((_, c)) = ctx.project.find_clip(self.clip) else {
            return out;
        };
        let fx = self.tex_fx(ctx, self.freeze_at(c, ctx));
        match fx {
            ClipFx::Varispeed { semitones } if semitones.abs() < 0.005 => {
                return vec![Action::Say("Varispeed: no change".into())];
            }
            ClipFx::Lofi(l) if l.is_empty() => {
                return vec![Action::Say("Lofi: every stage is off".into())];
            }
            _ => {}
        }
        if self.tex_played() {
            out.push(Action::Send(ToEngine::Audition { path: None }));
        }
        let part = !self.midi && self.range != (0, clip_frames(c));
        if part {
            out.push(Action::Send(ToEngine::RangeFx {
                clip: self.clip,
                f0: self.range.0,
                f1: self.range.1,
                fx: crate::audioedit::RangeFx::Texture { fx },
            }));
            return out;
        }
        out.push(Action::Send(ToEngine::ClipFx {
            clip: self.clip,
            fx,
        }));
        for id in &self.also {
            let Some((_, o)) = ctx.project.find_clip(*id) else {
                continue;
            };
            let audio = matches!(o.data, ClipData::Audio { .. });
            if !audio && !fx.for_midi() {
                continue;
            }
            let f = match fx {
                ClipFx::Freeze { .. } => self.tex_fx(ctx, self.freeze_at(o, ctx)),
                f => f,
            };
            out.push(Action::Send(ToEngine::ClipFx { clip: *id, fx: f }));
        }
        out
    }

    /// The line under the preview.
    pub(super) fn tex_summary(&self, ctx: &Ctx) -> String {
        if let Some(e) = &self.err {
            return e.clone();
        }
        let rate = ctx.project.sample_rate.max(1) as f64;
        let len = (self.range.1 - self.range.0) as f64 / rate;
        let part = !self.midi
            && ctx
                .project
                .find_clip(self.clip)
                .is_some_and(|(_, c)| self.range != (0, clip_frames(c)));
        let what = if part { "the selection" } else { "the clip" };
        let beats = |s: f32| {
            let start = ctx
                .project
                .find_clip(self.clip)
                .map(|(_, c)| c.start)
                .unwrap_or(0.0);
            s as f64 * ctx.tm.bpm_at(start) / 60.0
        };
        let fx = self.tex_fx(ctx, 0);
        let main = match fx {
            ClipFx::RevVerb { secs, dry, .. } => {
                let dry = if dry < 0.005 {
                    ", only the swell".to_string()
                } else if dry < 0.995 {
                    format!(", the dry part at {:.0} %", dry * 100.0)
                } else {
                    String::new()
                };
                if part {
                    format!(
                        "A {secs:.1} s swell ({:.1} beats) into every sound, laid over the audio before {what}{dry}",
                        beats(secs)
                    )
                } else {
                    format!(
                        "A {secs:.1} s swell ({:.1} beats) into every sound: {what} starts {secs:.1} s earlier{dry}",
                        beats(secs)
                    )
                }
            }
            ClipFx::TapeStop { secs, .. } => format!(
                "Stops over the last {secs:.2} s ({:.2} beats) of {what}, the length kept",
                beats(secs)
            ),
            ClipFx::TapeStart {
                secs,
                curve,
                in_time,
            } => {
                if in_time {
                    format!(
                        "Starts up over the first {secs:.2} s ({:.2} beats), in time after it",
                        beats(secs)
                    )
                } else {
                    let t = (secs as f64 * rate) as usize;
                    let d = tx::start_delay(curve, t) as f64 / rate;
                    format!(
                        "Starts up over the first {secs:.2} s from its first sound, the rest {d:.2} s later"
                    )
                }
            }
            ClipFx::Varispeed { semitones } => {
                let s = tx::speed_of(semitones);
                if self.midi {
                    format!(
                        "{:.1} % speed: the notes {:.2}x as long, moved {:+.0} semitones",
                        s * 100.0,
                        1.0 / s,
                        semitones.round()
                    )
                } else {
                    format!(
                        "{:.1} % speed ({} semitones): {:.2}x as long ({:.1} s)",
                        s * 100.0,
                        crate::clipfx::pitch_label(semitones),
                        1.0 / s,
                        len / s
                    )
                }
            }
            ClipFx::Freeze {
                secs,
                grab_ms,
                grains,
                ..
            } => {
                let kind = if grains {
                    "grain cloud"
                } else {
                    "frozen texture"
                };
                if part {
                    format!(
                        "A {secs:.1} s {kind} of the selection ({:.1} s)",
                        grab_ms / 1000.0
                    )
                } else {
                    let at = ctx
                        .project
                        .find_clip(self.clip)
                        .map(|(_, c)| (self.tc(FZ_FROM) == 1, play_frame(c, ctx)));
                    let from = match at {
                        Some((true, Some(_))) => "the play position",
                        Some((true, None)) => "the clip start (the play position is not in it)",
                        _ => "the clip start",
                    };
                    format!("A {secs:.1} s {kind} of {grab_ms:.0} ms from {from}")
                }
            }
            ClipFx::Lofi(l) => {
                let mut v = Vec::new();
                if l.bits > 0 {
                    v.push(format!("{} bits", l.bits));
                }
                if l.khz < tx::RATE_OFF_KHZ {
                    v.push(format!(
                        "{:.1} kHz {}",
                        l.khz,
                        tx::AAS[(l.aa as usize).min(2)].to_lowercase()
                    ));
                }
                if l.medium != 0 {
                    v.push(LF_MEDIA[media_index(l.medium)].to_lowercase());
                }
                if l.wow > 0.0 || l.hiss > 0.0 || l.wear > 0.0 {
                    v.push("tape".into());
                }
                if l.top_khz < tx::TOP_OPEN_KHZ {
                    v.push(format!("top at {:.1} kHz", l.top_khz));
                }
                if v.is_empty() {
                    "Every stage is off".into()
                } else {
                    let p = self.tc(LF_PRESET);
                    let name = if p > 0 {
                        format!("{}: ", LF_PRESETS[p])
                    } else {
                        String::new()
                    };
                    format!("{name}{}", v.join(", "))
                }
            }
            _ => String::new(),
        };
        let more = if self.also.is_empty() || part {
            String::new()
        } else {
            format!(" (and {} more clips)", self.also.len())
        };
        let busy = if self.tex_running() {
            " · updating"
        } else {
            ""
        };
        let play = if self.midi { "" } else { " · SPACE plays" };
        format!("{main}{more}: a new take{busy}{play}")
    }

    /// The preview: the result (accent) over the original (faint) on one
    /// time line, a mark where the original starts.
    pub(super) fn tex_draw(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        if self.midi {
            w::text_in(
                c,
                pr,
                Face::Sans,
                10.0,
                Align::Center,
                pal.label,
                1.0,
                "MIDI: the notes are stretched and moved",
            );
            return;
        }
        let Some(s) = &self.tex else { return };
        let Some((input, off)) = &s.shown else {
            return;
        };
        let rate = s.audio.rate.max(1) as f64;
        let in_len = input.first().map(|x| x.len()).unwrap_or(0);
        let out_len = s.out.as_ref().and_then(|o| o.first()).map(|x| x.len());
        let span = (off + in_len).max(out_len.unwrap_or(0)).max(1);
        let inner = R::new(pr.x + 4.0, pr.y + 16.0, pr.w - 8.0, pr.h - 22.0);
        let cols = inner.w.max(1.0) as usize;
        let lane = |c: &mut Canvas, ch: &[Vec<f32>], at: usize, col: Rgb, a: f32| {
            let n = ch.first().map(|x| x.len()).unwrap_or(0);
            for x in 0..cols {
                let f0 = x * span / cols;
                let f1 = ((x + 1) * span / cols).max(f0 + 1);
                if f1 <= at || f0 >= at + n {
                    continue;
                }
                let (a0, a1) = (f0.saturating_sub(at), (f1 - at.min(f1)).min(n));
                let mut pk = 0.0f32;
                for chan in ch {
                    for v in &chan[a0..a1.max(a0)] {
                        pk = pk.max(v.abs());
                    }
                }
                let h = (pk.min(1.0) * inner.h * 0.5).max(0.5);
                c.rect(
                    R::new(inner.x + x as f32, inner.cy() - h, 1.0, 2.0 * h),
                    col,
                    a,
                );
            }
        };
        lane(c, input, *off, pal.label, 0.35);
        if let Some(o) = &s.out {
            lane(c, o, 0, pal.accent, 0.85);
        }
        if *off > 0 {
            let x = inner.x + inner.w * (*off as f32 / span as f32);
            c.line(x, pr.y + 2.0, x, pr.bottom() - 2.0, pal.text, 0.6, 1.0);
        }
        let head = match self.tool {
            Tool::TapeStop => "THE END",
            Tool::Freeze => "THE MOMENT, THEN THE TEXTURE",
            _ => "THE START",
        };
        let txt = if out_len.is_none() && s.rx.is_some() {
            "RENDERING THE PREVIEW ...".to_string()
        } else {
            format!(
                "PREVIEW · {head} · {:.1} S",
                out_len.unwrap_or(span) as f64 / rate
            )
        };
        c.text(
            Face::Sans,
            8.0,
            pr.x + 6.0,
            pr.y + 3.0,
            Align::Left,
            pal.label,
            1.0,
            &txt,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir, Fx, AUDIO};

    fn sound(fx: &mut Fx) {
        let rate = fx.p.sample_rate;
        let n = 3 * rate as usize;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let e = (-(t % 0.5) * 8.0).exp();
                0.4 * e * (std::f32::consts::TAU * 196.0 * t).sin()
            })
            .collect();
        crate::engine::media::write_wav_f32(&fx.dir.join("media/voice-001.wav"), rate, &[&x, &x])
            .expect("wav");
        let mut c = fx.clip(AUDIO);
        if let ClipData::Audio { frames, takes, .. } = &mut c.data {
            *frames = n as u64;
            takes.truncate(1);
            takes[0].src = 0;
        }
        c.take = 0;
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c }).unwrap();
    }

    pub(in crate::ui) fn open_tex(fx: &Fx, tool: Tool, range: Option<(u64, u64)>) -> Dialog {
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(
            Req {
                clip: AUDIO,
                tool,
                range,
            },
            &ctx,
            &mut out,
        )
        .expect("a dialog");
        let t = std::time::Instant::now();
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 60, "the preview hangs");
        }
        assert!(d.err.is_none(), "{:?}", d.err);
        d
    }

    fn sent(out: &[Action]) -> Vec<ToEngine> {
        out.iter()
            .filter_map(|a| match a {
                Action::Send(m) => Some(m.clone()),
                _ => None,
            })
            .collect()
    }

    /// Every texture dialog previews (a result drawn from the clip), moves
    /// with the keys, plays its preview, and APPLY sends one effect for
    /// the clip; a selection sends it for the range only.
    #[test]
    fn texture_dialogs_preview_and_send_one_effect() {
        let dir = tmpdir("texture-dialogs");
        let mut fx = demo(&dir);
        sound(&mut fx);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let space = KeyEvent {
            text: Some(" ".into()),
            ..Default::default()
        };
        for t in TOOLS {
            let mut d = open_tex(&fx, t, None);
            let s = d.tex.as_ref().expect("the audio");
            let out = s.out.as_ref().expect("a preview");
            assert!(
                out[0].iter().any(|v| v.abs() > 0.01),
                "{t:?}: silent preview"
            );
            assert!(!d.summary(&fx.ctx()).is_empty());
            // PLAY: the preview to the audition, no undo step.
            assert!(d.key(&space, &fx.ctx()).is_none());
            let sends = d.take_sends();
            assert!(
                sends
                    .iter()
                    .any(|a| matches!(a, Action::Send(ToEngine::Audition { path: Some(_) }))),
                "{t:?}"
            );
            let out = d.key(&enter, &fx.ctx()).expect("applied");
            let s = sent(&out);
            assert!(
                s.iter()
                    .any(|m| matches!(m, ToEngine::ClipFx { clip: AUDIO, fx } if fx.is_texture())),
                "{t:?}: {s:?}"
            );
            // The audition stops with APPLY.
            assert!(s
                .iter()
                .any(|m| matches!(m, ToEngine::Audition { path: None })));
            let _ = d.stop();
        }
        // A selection: the range only.
        let rate = fx.p.sample_rate as u64;
        let mut d = open_tex(&fx, Tool::TapeStop, Some((rate / 2, 2 * rate)));
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        let s = sent(&out);
        assert!(
            s.iter().any(|m| matches!(
                m,
                ToEngine::RangeFx { clip: AUDIO, f0, f1, fx: crate::audioedit::RangeFx::Texture { .. } }
                    if *f0 == rate / 2 && *f1 == 2 * rate
            )),
            "{s:?}"
        );
        // FREEZE in a selection: the selection is the moment (no FROM, GRAB).
        let d = open_tex(&fx, Tool::Freeze, Some((rate / 2, rate)));
        assert_eq!(d.params.len(), FZ_FROM);
        match d.tex_fx(&fx.ctx(), 0) {
            ClipFx::Freeze { grab_ms, .. } => assert!((grab_ms - 500.0).abs() < 1.0, "{grab_ms}"),
            f => panic!("{f:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pictures of every texture dialog over Record (`NIRUDAW_SHOTS=<dir>`).
    #[test]
    fn texture_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("texture-shots");
        let mut fx = demo(&dir);
        sound(&mut fx);
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            let short = if theme == "niru-noir" {
                "noir"
            } else {
                "light"
            };
            for (w, h) in [(1920.0f32, 1080.0f32), (1280.0, 720.0)] {
                if short == "light" && w < 1900.0 {
                    continue;
                }
                for t in TOOLS {
                    let d = open_tex(&fx, t, None);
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
                    rv.draw(&mut c, r, &ctx);
                    d.draw(&mut c, r, &ctx);
                    let name = t.name().to_lowercase().replace(' ', "-");
                    pm.save_png(outd.join(format!("texture-{name}-{w}-{short}.png")))
                        .unwrap();
                }
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// VARISPEED in semitones and cents; IN BEATS overrides the seconds;
    /// LOFI's PRESET sets the rows and a moved row makes it CUSTOM.
    #[test]
    fn texture_settings_map_to_the_effect() {
        let dir = tmpdir("texture-settings");
        let mut fx = demo(&dir);
        sound(&mut fx);
        let ctx = fx.ctx();
        let mut d = open_tex(&fx, Tool::Varispeed, None);
        d.params[VS_ST].set(-12.0);
        d.params[VS_CENTS].set(-30.0);
        assert_eq!(d.tex_fx(&ctx, 0), ClipFx::Varispeed { semitones: -12.3 });
        let mut d = open_tex(&fx, Tool::TapeStop, None);
        d.params[TP_BEATS].set(3.0); // 1 BAR
        let bpm = ctx.tm.bpm_at(fx.clip(AUDIO).start);
        let bar = ctx.tm.bar_len(fx.clip(AUDIO).start);
        match d.tex_fx(&ctx, 0) {
            ClipFx::TapeStop { secs, .. } => {
                assert!((secs as f64 - bar * 60.0 / bpm).abs() < 1e-3, "{secs}")
            }
            f => panic!("{f:?}"),
        }
        let mut d = open_tex(&fx, Tool::Lofi, None);
        d.params[LF_PRESET].set(2.0); // 8-BIT
        d.update(&ctx);
        assert_eq!(d.tex_fx(&ctx, 0), ClipFx::Lofi(tx::PRESETS[1].1));
        d.params[LF_HISS].set(50.0);
        d.update(&ctx);
        assert_eq!(d.tc(LF_PRESET), 0, "custom");
        let _ = std::fs::remove_dir_all(dir);
    }
}
