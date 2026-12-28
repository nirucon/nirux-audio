//! 1.12.0 bass-follow: BASS FOLLOW's dialog (`crate::bassfollow` does
//! the work; `nirudaw bass-follow` is the same from a shell).
//!
//! Opened from a track's menu (BASS FOLLOW...), TOOLS > MIDI, COMMANDS
//! or Ctrl+Alt+B, for the selected instrument track (a NIRUBASS track).
//! RHYTHM is what the line plays on (the kick of a drum track, the hits
//! of a guitar, a MIDI track's notes, or none), PITCH where its roots
//! come from (the guitar's roots, a MIDI track's chords, or THE KEY with
//! a chord picked per part), RANGE where it goes (the selection, a song,
//! a part, every song, every part, the whole project), then the STYLE
//! and how it plays.
//!
//! The preview shows the rhythm's hits on top (chugs short and in the
//! warning colour), the roots below them (each stretch named, faint when
//! the detection is unsure) and the line at the bottom over the bass's
//! range (the lowest string drawn), with the keyswitches marked under
//! their notes. PREVIEW (Space) renders the sources and the line (through
//! the track's own instrument) and plays them; A/B (A) flips to the
//! sources alone. APPLY adds the line as a MIDI clip in one undo step
//! (the track's clips under it are muted, not deleted); CANCEL (Esc)
//! leaves everything as it was.
use super::*;
use crate::bassfollow::source::{self as bsrc, Found, Line, Pitch, Rhythm};
use crate::bassfollow::{self as bf, Bass, Octave, Settings, Style};
use crate::tempo::TempoMap;
use std::sync::Arc;

pub(super) const RHYTHM: &str = "RHYTHM";
pub(super) const PITCH: &str = "PITCH";
pub(super) const RANGE: &str = "RANGE";
pub(super) const STYLE: &str = "STYLE";
pub(super) const TUNING: &str = "TUNING";
pub(super) const OCTAVE: &str = "OCTAVE";
pub(super) const DENSITY: &str = "DENSITY";
pub(super) const FILLS: &str = "FILLS AT PART ENDS";
pub(super) const HUMANIZE: &str = "HUMANIZE";
pub(super) const STRICT: &str = "STRICTNESS";
pub(super) const SENS: &str = "SENSITIVITY";
pub(super) const KEYSW: &str = "KEYSWITCHES";
pub(super) const SEED: &str = "SEED";
/// THE KEY's rows: a root per part (the first eight parts of the range).
const PART_ROWS: [&str; 8] = [
    "PART 1", "PART 2", "PART 3", "PART 4", "PART 5", "PART 6", "PART 7", "PART 8",
];
const OFF_ON: [&str; 2] = ["OFF", "ON"];
/// The rows before the part rows.
const BASE_ROWS: usize = 13;
/// The longest stretch PREVIEW renders and plays (seconds).
const LISTEN_S: f64 = 30.0;

/// The track and time selection a request is for.
type Want = Option<(Option<u32>, Option<(f64, f64)>)>;

thread_local! {
    /// What `open` is asked for.
    static WANT: std::cell::Cell<Want> = const { std::cell::Cell::new(None) };
}

/// Ask for BASS FOLLOW on `track` (None: the bass track it finds) with
/// the time selection `sel` (beats), shown once the frame takes the
/// request.
pub fn request(track: Option<u32>, sel: Option<(f64, f64)>) {
    WANT.with(|w| w.set(Some((track, sel))));
    REQ.with(|r| {
        *r.borrow_mut() = Some(Req {
            clip: 0,
            tool: Tool::BassFollow,
            range: None,
        })
    });
}

/// The time selection for a request made without one (the frame knows
/// the Record view's).
pub fn set_selection(sel: Option<(f64, f64)>) {
    WANT.with(|w| {
        if let Some((t, None)) = w.get() {
            w.set(Some((t, sel)));
        }
    });
}

/// RHYTHM, PITCH, RANGE and SENSITIVITY: what a read is for.
type ReadKey = (usize, usize, usize, u32);

/// PREVIEW's sound: the line it was made for, the sources alone and the
/// line alone (stereo), from project sample `s0`.
pub(super) struct Heard {
    line: Line,
    src: (Vec<f32>, Vec<f32>),
    bass: (Vec<f32>, Vec<f32>),
}

pub(super) struct State {
    pub target: u32,
    pub rhythms: Vec<Rhythm>,
    pub pitches: Vec<Pitch>,
    pub ranges: Vec<Vec<(f64, f64)>>,
    /// The parts the part rows are for (id, name).
    pub parts: Vec<(u32, String)>,
    read: Option<(ReadKey, Found)>,
    rx: Option<(ReadKey, mpsc::Receiver<Result<Found, String>>)>,
    pub err: Option<String>,
    pub line: Option<Line>,
    /// The style DENSITY was last set for.
    style: Style,
    heard: Option<Arc<Heard>>,
    hrx: Option<mpsc::Receiver<Heard>>,
}

/// The rows (their choices are set when the dialog opens).
pub(super) fn params() -> Vec<Param> {
    let s = Settings::default();
    vec![
        Param::named(RHYTHM, vec!["NONE".into()]),
        Param::named(PITCH, vec!["THE KEY".into()]),
        Param::named(RANGE, vec!["THE PROJECT".into()]),
        Param::choice(STYLE, &bf::STYLES, 0),
        Param::choice(TUNING, &bf::TUNINGS, 0),
        Param::choice(OCTAVE, &bf::OCTAVES, 0),
        Param::new(DENSITY, "%", 0.0, 100.0, s.density * 100.0),
        Param::choice(FILLS, &OFF_ON, 1),
        Param::new(HUMANIZE, "%", 0.0, 100.0, s.humanize * 100.0),
        Param::new(STRICT, "%", 0.0, 100.0, s.strict * 100.0),
        Param::new(SENS, "%", 0.0, 100.0, 50.0),
        Param::choice(KEYSW, &OFF_ON, 1),
        Param::new(SEED, "", 1.0, 99.0, 1.0),
    ]
}

/// The ranges a line can go over, with their names: the selection, the
/// loop, each song, every song, each part, every part, the project.
fn ranges(
    p: &crate::model::Project,
    sel: Option<(f64, f64)>,
    tm: &TempoMap,
) -> (Vec<Vec<(f64, f64)>>, Vec<String>) {
    let mut v: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut n: Vec<String> = Vec::new();
    if let Some(s) = sel.filter(|s| s.1 > s.0 + 1e-6) {
        v.push(vec![s]);
        n.push("THE SELECTION".into());
    }
    if p.looping.on && p.looping.end > p.looping.start {
        v.push(vec![(p.looping.start, p.looping.end)]);
        n.push("THE LOOP".into());
    }
    let mut songs = p.songs.clone();
    songs.sort_by(|a, b| a.start.total_cmp(&b.start));
    for s in &songs {
        v.push(vec![(s.start, s.end)]);
        n.push(format!("SONG {}", s.name.to_uppercase()));
    }
    if songs.len() > 1 {
        v.push(songs.iter().map(|s| (s.start, s.end)).collect());
        n.push("EVERY SONG".into());
    }
    let mut parts = p.parts.clone();
    parts.sort_by(|a, b| a.start.total_cmp(&b.start));
    for x in &parts {
        v.push(vec![(x.start, x.end)]);
        n.push(format!("PART {}", x.name.to_uppercase()));
    }
    if parts.len() > 1 {
        v.push(parts.iter().map(|x| (x.start, x.end)).collect());
        n.push("EVERY PART".into());
    }
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for t in &p.tracks {
        for c in t.clips.iter().filter(|c| !c.mute) {
            lo = lo.min(c.start);
            hi = hi.max(crate::model::clip_end(c, tm));
        }
    }
    if hi > lo {
        // From the bar line before the first clip.
        let a = tm.bar_start(tm.bar_of(lo.max(0.0) + 1e-9).0).max(0.0);
        v.push(vec![(a, hi)]);
        n.push("THE WHOLE PROJECT".into());
    }
    (v, n)
}

/// The dialog (None: no instrument track to write to).
pub(super) fn open(ctx: &Ctx, out: &mut Vec<Action>) -> Option<Dialog> {
    let p = ctx.project;
    let (track, sel) = WANT.with(|w| w.take()).unwrap_or((None, None));
    let Some(target) = bsrc::target_of(p, track.or(ctx.ui.track)) else {
        out.push(Action::Say(
            "Bass follow: make an instrument track (NIRUBASS) for the bass first".into(),
        ));
        return None;
    };
    let t = p.track(target)?.clone();
    if ctx.tm.free {
        out.push(Action::Say(
            "Bass follow: the project is in minutes and seconds (BARS first)".into(),
        ));
        return None;
    }
    // The selected clips' span stands for a selection too.
    let sel = sel.or_else(|| {
        let (mut a, mut b) = (f64::MAX, f64::MIN);
        for id in &ctx.ui.clips {
            if let Some((_, c)) = p.find_clip(*id) {
                a = a.min(c.start);
                b = b.max(crate::model::clip_end(c, ctx.tm));
            }
        }
        (b > a).then_some((a, b))
    });
    let (ranges, rnames) = ranges(p, sel, ctx.tm);
    if ranges.is_empty() {
        out.push(Action::Say(
            "Bass follow: nothing to follow yet (record or draw the drums or a guitar)".into(),
        ));
        return None;
    }
    let rh = bsrc::rhythms(p, target);
    let pi = bsrc::pitches(p, target);
    let mut d = Dialog::midi_varispeed(0, "", &t.name, ctx);
    d.tool = Tool::BassFollow;
    d.midi = false;
    d.name = t.name.clone();
    d.params = params();
    d.params[0] = Param::named(RHYTHM, rh.iter().map(|x| x.1.clone()).collect());
    d.params[1] = Param::named(PITCH, pi.iter().map(|x| x.1.clone()).collect());
    d.params[2] = Param::named(RANGE, rnames);
    if let Some(b) = bsrc::bass_of(&t) {
        d.bf_set(TUNING, b.index() as f32);
    }
    d.bf_set(KEYSW, if bsrc::plays_nirubass(&t) { 1.0 } else { 0.0 });
    // The style the sources suggest: the kick when there is one, the
    // guitar's own rhythm when it is the only source.
    let style = match rh.first().map(|x| x.0) {
        Some(Rhythm::MidiKick(_) | Rhythm::AudioKick(..)) => Style::FollowKick,
        Some(Rhythm::AudioHits(_)) => Style::DoubleGuitar,
        _ => Style::DoomHold,
    };
    d.bf_set(STYLE, style.index() as f32);
    d.bf_set(DENSITY, style.density() * 100.0);
    d.bf = Some(State {
        target,
        rhythms: rh.into_iter().map(|x| x.0).collect(),
        pitches: pi.into_iter().map(|x| x.0).collect(),
        ranges,
        parts: Vec::new(),
        read: None,
        rx: None,
        err: None,
        line: None,
        style,
        heard: None,
        hrx: None,
    });
    d.bf_rows(ctx);
    d.bf_update(ctx);
    Some(d)
}

impl Dialog {
    fn bf_v(&self, label: &str) -> f32 {
        self.params
            .iter()
            .find(|p| p.label == label)
            .map(|p| p.value)
            .unwrap_or(0.0)
    }

    fn bf_i(&self, label: &str) -> usize {
        self.bf_v(label).round().max(0.0) as usize
    }

    fn bf_set(&mut self, label: &str, v: f32) {
        if let Some(p) = self.params.iter_mut().find(|p| p.label == label) {
            p.set(v);
        }
    }

    fn bf_key(&self) -> ReadKey {
        (
            self.bf_i(RHYTHM),
            self.bf_i(PITCH),
            self.bf_i(RANGE),
            self.bf_v(SENS).round().max(0.0) as u32,
        )
    }

    fn bf_settings(&self) -> Settings {
        Settings {
            style: Style::of(self.bf_i(STYLE)),
            density: self.bf_v(DENSITY) / 100.0,
            octave: Octave::of(self.bf_i(OCTAVE)),
            fills: self.bf_i(FILLS) == 1,
            humanize: self.bf_v(HUMANIZE) / 100.0,
            strict: self.bf_v(STRICT) / 100.0,
            bass: Bass::of(self.bf_i(TUNING)),
            keyswitches: self.bf_i(KEYSW) == 1,
            seed: self.bf_v(SEED).round().max(1.0) as u32,
        }
    }

    fn bf_pitch(&self) -> Pitch {
        self.bf
            .as_ref()
            .and_then(|s| s.pitches.get(self.bf_i(PITCH)).copied())
            .unwrap_or(Pitch::Key)
    }

    fn bf_rhythm(&self) -> Rhythm {
        self.bf
            .as_ref()
            .and_then(|s| s.rhythms.get(self.bf_i(RHYTHM)).copied())
            .unwrap_or(Rhythm::None)
    }

    fn bf_spans(&self) -> Vec<(f64, f64)> {
        self.bf
            .as_ref()
            .and_then(|s| s.ranges.get(self.bf_i(RANGE)).cloned())
            .unwrap_or_default()
    }

    /// THE KEY's part rows: one per part of the range (eight at most),
    /// AUTO or a root (named by its degree in the key).
    fn bf_rows(&mut self, ctx: &Ctx) {
        let pitch = self.bf_pitch();
        let spans = self.bf_spans();
        let p = ctx.project;
        let mut parts: Vec<(u32, String)> = Vec::new();
        if pitch == Pitch::Key {
            for s in &spans {
                for x in bsrc::parts_in(p, *s) {
                    if !parts.iter().any(|q| q.0 == x.id) {
                        parts.push((x.id, x.name.clone()));
                    }
                }
            }
            parts.truncate(PART_ROWS.len());
        }
        let same = self
            .bf
            .as_ref()
            .is_some_and(|s| s.parts == parts && self.params.len() == BASE_ROWS + parts.len());
        if same {
            return;
        }
        let key = spans
            .first()
            .and_then(|s| bsrc::song_key(p, *s))
            .unwrap_or_else(|| bf::Key::minor(Bass::of(self.bf_i(TUNING)).open_keys()[0] % 12));
        self.params.truncate(BASE_ROWS);
        for (i, (_, name)) in parts.iter().enumerate() {
            let mut names = vec![format!("{}: AUTO", name.to_uppercase())];
            for k in 0..12u8 {
                let pc = (key.tonic + k) % 12;
                names.push(format!(
                    "{}: {} ({})",
                    name.to_uppercase(),
                    bf::pc_name(pc),
                    degree(k)
                ));
            }
            self.params.push(Param::named(PART_ROWS[i], names));
        }
        if self.sel >= self.params.len() {
            self.sel = 0;
        }
        if let Some(s) = self.bf.as_mut() {
            s.parts = parts;
        }
    }

    /// The part rows' picks (part id, root).
    fn bf_picks(&self, ctx: &Ctx) -> Vec<(u32, Option<u8>)> {
        let Some(st) = &self.bf else {
            return Vec::new();
        };
        let spans = self.bf_spans();
        let key = spans
            .first()
            .and_then(|s| bsrc::song_key(ctx.project, *s))
            .unwrap_or_else(|| bf::Key::minor(Bass::of(self.bf_i(TUNING)).open_keys()[0] % 12));
        st.parts
            .iter()
            .enumerate()
            .map(|(i, (id, _))| {
                let v = self.bf_i(PART_ROWS[i]);
                (*id, (v > 0).then(|| (key.tonic + (v as u8 - 1)) % 12))
            })
            .collect()
    }

    /// A setting changed: read the sources again (on a worker) when
    /// RHYTHM, PITCH, RANGE or SENSITIVITY did; the line again from
    /// what was read for the rest.
    pub(super) fn bf_update(&mut self, ctx: &Ctx) {
        // A new style starts from its own density.
        let style = Style::of(self.bf_i(STYLE));
        if self.bf.as_ref().is_some_and(|s| s.style != style) {
            self.bf_set(DENSITY, style.density() * 100.0);
            if let Some(s) = self.bf.as_mut() {
                s.style = style;
            }
        }
        self.bf_rows(ctx);
        let key = self.bf_key();
        let spans = self.bf_spans();
        let (rhythm, pitch) = (self.bf_rhythm(), self.bf_pitch());
        let s = self.bf_settings();
        let picks = self.bf_picks(ctx);
        let Some(st) = self.bf.as_mut() else { return };
        let ok = st.read.as_ref().is_some_and(|r| r.0 == key);
        if !ok {
            if st.rx.as_ref().is_some_and(|r| r.0 == key) {
                return;
            }
            let (dir, p) = (ctx.dir.to_path_buf(), ctx.project.clone());
            let sens = key.3 as f32 / 100.0;
            let prog = self.prog.clone();
            prog.store(0, std::sync::atomic::Ordering::Relaxed);
            let (tx, rx) = mpsc::channel();
            st.line = None;
            st.err = None;
            if std::thread::Builder::new()
                .name("nirudaw-bass-follow".into())
                .spawn(move || {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        bsrc::read(&dir, &p, rhythm, pitch, &spans, sens, &mut |f| {
                            prog.store((f * 1000.0) as u32, std::sync::atomic::Ordering::Relaxed)
                        })
                    }))
                    .unwrap_or_else(|_| Err("the sources could not be read".into()));
                    let _ = tx.send(r);
                })
                .is_ok()
            {
                st.rx = Some((key, rx));
            }
            return;
        }
        let Some((_, f)) = &st.read else { return };
        let line = bsrc::line(ctx.project, &spans, pitch, f, &s, &picks, None);
        let changed = st.line.as_ref() != Some(&line);
        st.line = Some(line);
        if changed && self.listen.is_some() {
            self.bf_render(ctx);
        }
    }

    pub(super) fn bf_busy(&self) -> bool {
        self.bf
            .as_ref()
            .is_some_and(|s| s.rx.is_some() || s.hrx.is_some())
    }

    pub(super) fn bf_poll(&mut self, ctx: &Ctx) -> bool {
        let mut redraw = false;
        let mut got = false;
        let mut play = false;
        if let Some(st) = self.bf.as_mut() {
            if let Some((key, rx)) = st.rx.take() {
                match rx.try_recv() {
                    Ok(Ok(f)) => {
                        st.read = Some((key, f));
                        got = true;
                    }
                    Ok(Err(e)) => st.err = Some(e),
                    Err(mpsc::TryRecvError::Empty) => st.rx = Some((key, rx)),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        st.err = Some("the sources could not be read".into())
                    }
                }
                redraw = true;
            }
            if let Some(rx) = st.hrx.take() {
                match rx.try_recv() {
                    Ok(h) => {
                        play = st.line.as_ref() == Some(&h.line);
                        st.heard = Some(Arc::new(h));
                    }
                    Err(mpsc::TryRecvError::Empty) => st.hrx = Some(rx),
                    Err(mpsc::TryRecvError::Disconnected) => {}
                }
                redraw = true;
            }
        }
        if got {
            self.bf_update(ctx);
        }
        let stale = self.bf.as_ref().is_some_and(|s| {
            s.hrx.is_none()
                && s.line.is_some()
                && s.heard.as_ref().map(|h| &h.line) != s.line.as_ref()
        });
        if play {
            self.bf_play(ctx);
        } else if self.listen.is_some() && stale {
            // The line changed while the last one rendered.
            self.bf_render(ctx);
        }
        redraw
    }

    pub(super) fn bf_ready(&self) -> bool {
        self.bf
            .as_ref()
            .is_some_and(|s| s.line.as_ref().is_some_and(|l| l.count() > 0))
    }

    /// What PREVIEW renders: from the first range's start, at most
    /// `LISTEN_S` of it.
    fn bf_listen_span(&self, ctx: &Ctx) -> Option<(f64, f64)> {
        let s = *self.bf_spans().first()?;
        let t0 = ctx.tm.beat_to_secs(s.0);
        let b = ctx.tm.secs_to_beat(t0 + LISTEN_S).min(s.1);
        Some((s.0, b))
    }

    /// Render PREVIEW's sound for the line as it is (on a worker).
    fn bf_render(&mut self, ctx: &Ctx) {
        let Some(span) = self.bf_listen_span(ctx) else {
            return;
        };
        let (rhythm, pitch) = (self.bf_rhythm(), self.bf_pitch());
        let Some(st) = self.bf.as_mut() else { return };
        if st.hrx.is_some() {
            return;
        }
        let Some(line) = st.line.clone() else { return };
        let sources: Vec<u32> = [rhythm.track(), pitch.track()]
            .into_iter()
            .flatten()
            .collect();
        let (dir, p, target) = (ctx.dir.to_path_buf(), ctx.project.clone(), st.target);
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("nirudaw-bass-preview".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    bsrc::preview(&dir, &p, target, &sources, &line, span.0, span.1)
                }));
                if let Ok((src, bass)) = r {
                    let _ = tx.send(Heard { line, src, bass });
                }
            })
            .is_ok()
        {
            st.hrx = Some(rx);
        }
    }

    /// The files PREVIEW plays (with the bass, or the sources alone).
    pub(super) fn bf_listen_path(&self, bass: bool) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "nirudaw-listen-{}-bass-{}.wav",
            std::process::id(),
            if bass { "b" } else { "a" }
        ))
    }

    /// PREVIEW: the sound rendered for the line (A/B: the sources alone);
    /// rendered first when the line changed.
    pub(super) fn bf_play(&mut self, ctx: &Ctx) {
        let Some(with) = self.listen else { return };
        let Some(st) = &self.bf else { return };
        let Some(h) = st
            .heard
            .clone()
            .filter(|h| st.line.as_ref() == Some(&h.line))
        else {
            self.bf_render(ctx);
            return;
        };
        let rate = ctx.project.sample_rate.max(8000);
        let n = h.src.0.len().min(h.src.1.len());
        let mix = |a: &[f32], b: Option<&[f32]>| -> Vec<f32> {
            (0..n)
                .map(|i| a[i] + b.and_then(|b| b.get(i)).copied().unwrap_or(0.0))
                .collect()
        };
        let (l, r) = if with {
            (
                mix(&h.src.0, Some(&h.bass.0)),
                mix(&h.src.1, Some(&h.bass.1)),
            )
        } else {
            (mix(&h.src.0, None), mix(&h.src.1, None))
        };
        // Both sides at one level: a loud sum is turned down for both.
        let peak = (0..n)
            .map(|i| {
                (h.src.0[i] + h.bass.0.get(i).copied().unwrap_or(0.0))
                    .abs()
                    .max((h.src.1[i] + h.bass.1.get(i).copied().unwrap_or(0.0)).abs())
            })
            .fold(0.0f32, f32::max);
        let g = if peak > 0.9 { 0.9 / peak } else { 1.0 };
        let l: Vec<f32> = l.iter().map(|v| v * g).collect();
        let r: Vec<f32> = r.iter().map(|v| v * g).collect();
        let path = self.bf_listen_path(with);
        if crate::engine::media::write_wav_f32(&path, rate, &[&l, &r]).is_ok() {
            self.sends
                .push(Action::Send(ToEngine::Audition { path: Some(path) }));
        }
    }

    pub(super) fn bf_summary(&self, ctx: &Ctx) -> String {
        let Some(st) = &self.bf else {
            return String::new();
        };
        if st.rx.is_some() {
            return "Listening to the sources ...".into();
        }
        if let Some(e) = &st.err {
            return e.clone();
        }
        let Some(l) = &st.line else {
            return String::new();
        };
        let s = self.bf_settings();
        let (lo, _) = s.bass.range();
        let spans = self.bf_spans();
        let bars: f64 = spans
            .iter()
            .map(|sp| {
                let (a, b) = (ctx.tm.bar_of(sp.0 + 1e-9), ctx.tm.bar_of(sp.1 - 1e-9));
                (b.0 - a.0 + 1) as f64
            })
            .sum();
        let n = l.count();
        if n == 0 {
            return match self.bf_rhythm() {
                Rhythm::None if s.style.on_hits() && s.style != Style::RootFifth => {
                    format!("{} needs a RHYTHM (a kick or a guitar)", s.style.name())
                }
                _ => "Nothing to follow in this range (no hits or no roots)".into(),
            };
        }
        let sure = if l.chords.is_empty() {
            1.0
        } else {
            l.chords.iter().map(|c| c.conf).sum::<f32>() / l.chords.len() as f32
        };
        let changes = l.chords.len();
        let mut t = format!(
            "{n} notes over {bars:.0} bars · key {} ({}) · {changes} root {} ",
            l.key.name(),
            l.key_from.to_lowercase(),
            if changes == 1 { "stretch" } else { "stretches" }
        );
        if matches!(self.bf_pitch(), Pitch::Guitar(_)) {
            t.push_str(&format!("{:.0} % sure ", sure * 100.0));
        }
        t.push_str(&format!(
            "· lowest {} (the low string {})",
            l.lowest().map(bf::key_name).unwrap_or_default(),
            bf::key_name(lo)
        ));
        if st.hrx.is_some() {
            t.push_str(" · rendering the preview ...");
        }
        t
    }

    pub(super) fn bf_apply(&mut self, ctx: &Ctx) -> Option<Vec<Action>> {
        let st = self.bf.as_ref()?;
        let line = st.line.as_ref().filter(|l| l.count() > 0)?;
        let op = bsrc::apply_op(ctx.project, st.target, line);
        let muted = match &op {
            Op::Batch { ops } => ops
                .iter()
                .filter(|o| matches!(o, Op::SetClip { .. }))
                .count(),
            _ => 0,
        };
        let name = ctx
            .project
            .track(st.target)
            .map(|t| t.name.clone())
            .unwrap_or_default();
        let mut say = format!(
            "Bass follow: {} notes of {} on {}",
            line.count(),
            Style::of(self.bf_i(STYLE)).name(),
            name
        );
        if muted > 0 {
            say.push_str(&format!(
                ", {muted} {} under it muted",
                if muted == 1 { "clip" } else { "clips" }
            ));
        }
        say.push_str(" (Ctrl+Z undoes)");
        let mut out = Vec::new();
        if self.listen.is_some() {
            out.push(Action::Send(ToEngine::Audition { path: None }));
        }
        out.push(Action::Op(op));
        out.push(Action::Say(say));
        Some(out)
    }

    pub(super) fn bf_draw_buttons(&self, c: &mut Canvas, l: &Layout, ctx: &Ctx) {
        if !self.bf_ready() {
            return;
        }
        let pal = ctx.pal;
        w::button(
            c,
            l.listen,
            pal,
            if self.listen.is_some() {
                "STOP"
            } else {
                "PREVIEW"
            },
            self.hover == Some(Hit::Listen),
            self.listen.is_some(),
        );
        w::button(
            c,
            l.ab,
            pal,
            match self.listen {
                Some(false) => "A/B: SOURCE ONLY",
                _ => "A/B: WITH BASS",
            },
            self.hover == Some(Hit::Ab),
            self.listen == Some(false),
        );
    }

    /// The hits, the roots and the line.
    pub(super) fn bf_draw(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(st) = &self.bf else { return };
        if st.rx.is_some() {
            let p = self.prog.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
            let bar = R::new(pr.x + pr.w * 0.25, pr.cy() - 3.0, pr.w * 0.5, 6.0);
            c.rrect(bar, 3.0, pal.chassis_lo, 1.0);
            c.rrect(
                R::new(bar.x, bar.y, bar.w * p.clamp(0.0, 1.0), 6.0),
                3.0,
                pal.accent,
                0.9,
            );
            return;
        }
        let spans = self.bf_spans();
        let (Some(b0), Some(b1)) = (
            spans.iter().map(|s| s.0).reduce(f64::min),
            spans.iter().map(|s| s.1).reduce(f64::max),
        ) else {
            return;
        };
        let tm = ctx.tm;
        let x_of = |b: f64| pr.x + 4.0 + ((b - b0) / (b1 - b0).max(1e-6)) as f32 * (pr.w - 8.0);
        let lane_h = (pr.h * 0.22).round();
        let hits_r = R::new(pr.x, pr.y + 14.0, pr.w, lane_h);
        let roots_r = R::new(pr.x, hits_r.bottom() + 2.0, pr.w, 16.0);
        let notes_r = R::new(
            pr.x,
            roots_r.bottom() + 6.0,
            pr.w,
            pr.bottom() - roots_r.bottom() - 10.0,
        );
        // Bar lines (when they are not too dense) and the ranges.
        let mut bars = Vec::new();
        let mut b = tm.bar_start(tm.bar_of(b0 + 1e-9).0);
        while b <= b1 + 1e-6 && bars.len() < 4000 {
            bars.push(b);
            let nb = tm.next_bar_line(b + 1e-6);
            if nb <= b {
                break;
            }
            b = nb;
        }
        if (bars.len() as f32) < pr.w / 5.0 {
            for b in &bars {
                let x = x_of(*b).round() + 0.5;
                c.line(x, pr.y + 12.0, x, pr.bottom() - 2.0, pal.edge, 0.5, 1.0);
            }
        }
        for e in spans.iter().flat_map(|s| bsrc::ends(ctx.project, *s)) {
            let x = x_of(e).round() + 0.5;
            c.line(x, pr.y + 12.0, x, pr.bottom() - 2.0, pal.accent, 0.35, 1.0);
        }
        let label = |c: &mut Canvas, r: R, t: &str| {
            w::text_in(
                c,
                R::new(r.x + 6.0, r.y, 300.0, 12.0),
                Face::Sans,
                8.0,
                Align::Left,
                pal.label,
                1.0,
                t,
            );
        };
        // The rhythm.
        let rhythm_name = match self.bf_rhythm() {
            Rhythm::None => "RHYTHM: THE STYLE'S GRID",
            Rhythm::MidiKick(_) | Rhythm::AudioKick(..) => "KICK",
            Rhythm::AudioHits(_) => "HITS (SHORT: CHUGS)",
            Rhythm::MidiNotes(_) => "NOTES",
        };
        label(c, R::new(pr.x, pr.y + 2.0, pr.w, 12.0), rhythm_name);
        let s = self.bf_settings();
        if let Some((_, f)) = &st.read {
            let hits = if s.style == Style::DoubleGuitar && !f.ghits.is_empty() {
                &f.ghits
            } else {
                &f.hits
            };
            for h in hits {
                if h.beat < b0 || h.beat > b1 {
                    continue;
                }
                let x = x_of(h.beat).round() + 0.5;
                let k = h.vel as f32 / 127.0;
                let (len, col) = if h.chug {
                    (lane_h * 0.45 * k.max(0.3), pal.warn)
                } else {
                    (lane_h * 0.9 * k.max(0.3), pal.text)
                };
                c.line(x, hits_r.bottom() - len, x, hits_r.bottom(), col, 0.8, 1.2);
            }
        }
        // The roots.
        if let Some(l) = &st.line {
            for ch in &l.chords {
                let (xa, xb) = (x_of(ch.start.max(b0)), x_of(ch.end.min(b1)));
                if xb - xa < 1.0 {
                    continue;
                }
                let a = 0.25 + 0.6 * ch.conf.clamp(0.0, 1.0);
                let r = R::new(xa + 0.5, roots_r.y, (xb - xa - 1.0).max(1.0), roots_r.h);
                c.rrect(r, 2.0, pal.accent, a * 0.35);
                if r.w > 14.0 {
                    w::text_in(
                        c,
                        r,
                        Face::Sans,
                        8.5,
                        Align::Center,
                        pal.text,
                        a.max(0.6),
                        bf::pc_name(ch.root),
                    );
                }
            }
            // The line: a piano roll over the bass's range.
            let (lo, hi) = s.bass.range();
            let (k0, k1) = (lo as f32 - 1.0, (lo as f32 + 30.0).min(hi as f32 + 1.0));
            let y_of = |k: f32| notes_r.bottom() - (k - k0) / (k1 - k0) * notes_r.h;
            let low_y = y_of(lo as f32).round() + 0.5;
            c.line(
                notes_r.x,
                low_y,
                notes_r.right(),
                low_y,
                pal.label,
                0.6,
                1.0,
            );
            w::text_in(
                c,
                R::new(notes_r.x + 6.0, low_y - 12.0, 300.0, 11.0),
                Face::Sans,
                8.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("LOW STRING {}", bf::key_name(lo)),
            );
            for (_, notes) in &l.lines {
                for n in notes {
                    if n.key() >= bf::arts::LOWEST {
                        let (xa, xb) = (x_of(n.start()), x_of(n.end()));
                        let y = notes_r.bottom() - 2.0;
                        c.line(xa, y, xb.max(xa + 2.0), y, pal.warn, 0.9, 2.0);
                        continue;
                    }
                    let k = (n.key() as f32).min(k1);
                    let (xa, xb) = (x_of(n.start()), x_of(n.end()));
                    let y = y_of(k + 0.5);
                    let h = (notes_r.h / (k1 - k0)).clamp(2.0, 6.0);
                    let a = 0.4 + 0.6 * n.vel() as f32 / 127.0;
                    c.rrect(
                        R::new(xa, y - h / 2.0, (xb - xa).max(1.5), h),
                        1.0,
                        pal.accent,
                        a,
                    );
                }
            }
            label(
                c,
                R::new(notes_r.x, notes_r.y - 2.0, pr.w, 12.0),
                "BASS (UNDERLINED: KEYSWITCHES)",
            );
        }
    }
}

/// A root's degree in the key (semitones from the tonic): "I", "bII" ...
fn degree(k: u8) -> &'static str {
    [
        "I", "bII", "II", "bIII", "III", "IV", "bV", "V", "bVI", "VI", "bVII", "VII",
    ][k as usize % 12]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bassfollow::tests::{band, tmp};
    use crate::ui::edit_tests::{demo, Fx};

    /// The band project (a guitar riff in E, a drum mix, an empty BASS
    /// instrument track) as the frame would show it, BASS selected.
    fn band_fx(dir: &std::path::Path) -> Fx {
        let mut fx = demo(dir);
        let (p, ..) = band(dir);
        fx.tm = TempoMap::new(&p.time, p.sample_rate);
        fx.ui.track = p.tracks.iter().find(|t| t.name == "BASS").map(|t| t.id);
        fx.ui.clips.clear();
        fx.p = p;
        fx
    }

    fn wait(d: &mut Dialog, ctx: &Ctx) {
        let t = std::time::Instant::now();
        while d.busy() {
            d.poll(ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 120, "the dialog hangs");
        }
        d.poll(ctx);
    }

    fn open_for(fx: &Fx) -> Dialog {
        request(fx.ui.track, None);
        let r = take_request().expect("a request");
        assert_eq!(r.tool, Tool::BassFollow);
        let mut out = Vec::new();
        let d = Dialog::new(r, &fx.ctx(), &mut out).expect("the dialog");
        assert!(out.is_empty(), "{out:?}");
        d
    }

    fn audition(out: &[Action]) -> Option<std::path::PathBuf> {
        out.iter().find_map(|x| match x {
            Action::Send(ToEngine::Audition { path: Some(p) }) => Some(p.clone()),
            _ => None,
        })
    }

    /// The rows start from the sources, the line follows the settings,
    /// PREVIEW and A/B play two files, APPLY is one undo step.
    #[test]
    fn bass_follow_dialog_previews_and_applies_one_step() {
        let t = tmp("dialog");
        let mut fx = band_fx(&t.0);
        let bass = fx.ui.track.unwrap();
        let ctx = fx.ctx();
        let mut d = open_for(&fx);
        assert_eq!(d.params[0].text(), "KICK OF DRUMS");
        assert_eq!(d.params[1].text(), "ROOTS OF GUITAR");
        assert_eq!(d.params[2].text(), "THE WHOLE PROJECT");
        assert_eq!(Style::of(d.bf_i(STYLE)), Style::FollowKick);
        // An empty instrument track: no NIRUBASS, so no keyswitches.
        assert_eq!(d.bf_i(KEYSW), 0);
        wait(&mut d, &ctx);
        assert!(d.bf_ready(), "{}", d.bf_summary(&ctx));
        let sum = d.bf_summary(&ctx);
        assert!(
            sum.contains("notes") && sum.contains("key E minor"),
            "{sum}"
        );
        let n_kick = d.bf.as_ref().unwrap().line.as_ref().unwrap().count();
        // A new style plays from what was read (no new read).
        d.bf_set(STYLE, Style::DoomHold.index() as f32);
        d.update(&ctx);
        assert!(!d.busy());
        assert_eq!(d.bf_v(DENSITY), Style::DoomHold.density() * 100.0);
        let n_doom = d.bf.as_ref().unwrap().line.as_ref().unwrap().count();
        assert!(n_doom < n_kick, "{n_doom} {n_kick}");
        // Never below the tuning's lowest string.
        d.bf_set(TUNING, 4.0);
        d.update(&ctx);
        let l = d.bf.as_ref().unwrap().line.clone().unwrap();
        assert!(l.lowest().unwrap() >= 18);
        // PREVIEW (Space): rendered, then played; A/B (A): the sources.
        assert!(d.key(&KeyEvent::text(" "), &ctx).is_none());
        wait(&mut d, &ctx);
        let with = audition(&d.take_sends()).expect("the preview plays");
        assert!(with.exists());
        assert!(d.key(&KeyEvent::text("a"), &ctx).is_none());
        let without = audition(&d.take_sends()).expect("A/B plays");
        assert_ne!(with, without);
        // The sides differ by the bass only.
        let (a, b) = (
            std::fs::read(&with).unwrap(),
            std::fs::read(&without).unwrap(),
        );
        assert_eq!(a.len(), b.len());
        assert_ne!(a, b, "the bass is heard");
        // APPLY (Enter): one Op, one undo step.
        let before = fx.p.clone();
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &ctx).expect("applied");
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|a| match a {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1);
        assert!(out.iter().any(
            |a| matches!(a, Action::Say(s) if s.contains("Bass follow") && s.contains("DOOM HOLD"))
        ));
        let _ = d.stop();
        assert!(!with.exists() && !without.exists());
        let mut h = crate::ops::History::default();
        h.apply(&mut fx.p, ops[0]).unwrap();
        let c = &fx.p.track(bass).unwrap().clips;
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].midi().unwrap().notes.len(), l.lines[0].1.len());
        h.undo(&mut fx.p).expect("one undo");
        assert_eq!(fx.p, before, "one undo step takes it all back");
        assert!(!h.can_undo());
    }

    /// CANCEL and Esc leave the project alone; no instrument track: a
    /// message, no dialog.
    #[test]
    fn bass_follow_cancels_and_needs_a_bass_track() {
        let t = tmp("cancel");
        let fx = band_fx(&t.0);
        let ctx = fx.ctx();
        let mut d = open_for(&fx);
        wait(&mut d, &ctx);
        let esc = KeyEvent {
            key: Some(Key::Escape),
            ..Default::default()
        };
        let out = d.key(&esc, &ctx).expect("closed");
        assert!(out.iter().all(|a| !matches!(a, Action::Op(_))));
        let mut fx2 = band_fx(&t.0);
        let bass = fx2.ui.track.unwrap();
        crate::ops::apply(&mut fx2.p, &Op::RemoveTrack { id: bass }).ok();
        if fx2.p.track(bass).is_none() {
            fx2.ui.track = None;
            request(None, None);
            let r = take_request().unwrap();
            let mut out = Vec::new();
            assert!(Dialog::new(r, &fx2.ctx(), &mut out).is_none());
            assert!(out
                .iter()
                .any(|a| matches!(a, Action::Say(s) if s.contains("instrument track"))));
        }
    }

    /// BASS FOLLOW's pictures (`NIRUDAW_SHOTS=<dir>`): FOLLOW KICK from
    /// the band, DOOM HOLD and THE KEY with parts, at 1366x768 and
    /// 1920x1080 in the default theme and a light one.
    #[test]
    fn bass_follow_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let t = tmp("shots");
        for theme in ["niru-noir", "niru-carl-larsson"] {
            for (w, h) in [(1366.0f32, 768.0f32), (1920.0, 1080.0)] {
                let mut fx = band_fx(&t.0);
                fx.theme(theme);
                // Two parts, so the fills and THE KEY's rows show.
                fx.p.parts = vec![
                    crate::model::Part {
                        id: 501,
                        name: "Riff".into(),
                        start: 0.0,
                        end: 17.0,
                        hold: false,
                        change: Default::default(),
                        fade_ms: 0,
                        color: 1,
                    },
                    crate::model::Part {
                        id: 502,
                        name: "Doom".into(),
                        start: 17.0,
                        end: 32.0,
                        hold: false,
                        change: Default::default(),
                        fade_ms: 0,
                        color: 2,
                    },
                ];
                let short = if theme == "niru-noir" {
                    "noir"
                } else {
                    "light"
                };
                let shot = |d: &Dialog, fx: &Fx, name: &str| {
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
                    pm.save_png(outd.join(format!("{name}-{short}-{}x{}.png", w as u32, h as u32)))
                        .unwrap();
                };
                let ctx = fx.ctx();
                let mut d = open_for(&fx);
                // Where the guitar plays: the parts' range.
                let ri = d.params[2]
                    .names
                    .iter()
                    .position(|n| n == "EVERY PART")
                    .unwrap();
                d.params[2].set(ri as f32);
                d.bf_set(KEYSW, 1.0);
                d.update(&ctx);
                wait(&mut d, &ctx);
                shot(&d, &fx, "bass-follow-kick");
                d.bf_set(STYLE, Style::DoubleGuitar.index() as f32);
                d.update(&ctx);
                shot(&d, &fx, "bass-follow-double-guitar");
                d.bf_set(STYLE, Style::DoomHold.index() as f32);
                d.bf_set(TUNING, 4.0);
                d.update(&ctx);
                shot(&d, &fx, "bass-follow-doom-hold");
                let pk = d.params[1]
                    .names
                    .iter()
                    .position(|n| n.starts_with("THE KEY"))
                    .unwrap();
                d.params[1].set(pk as f32);
                d.bf_set(STYLE, Style::Walking.index() as f32);
                d.update(&ctx);
                wait(&mut d, &ctx);
                let p2 = d.params.iter().position(|p| p.label == "PART 2").unwrap();
                d.params[p2].set(6.0);
                d.update(&ctx);
                shot(&d, &fx, "bass-follow-key-walking");
            }
        }
    }
}
