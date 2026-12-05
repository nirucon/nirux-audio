//! Listening as the listener will hear it: through a real codec (MP3 320,
//! MP3 128, AAC 256, Opus 160) and through a streaming platform's
//! loudness normalisation.
//!
//! Codec: a region of the track under the playhead (the loop or the
//! selection, else about 25 s around the playhead) is rendered offline,
//! encoded and decoded with the encoder the exports use (lame or ffmpeg)
//! on a thread of its own, and played in place of the master in that
//! region, sample aligned, looping. X switches between the codec and the
//! master at once, Shift+X plays the codec's difference (what the codec
//! changes). Without an encoder the band an encoder keeps is imitated
//! and labelled an approximation.
//!
//! Streaming: the platform's gain comes from the measured integrated
//! loudness of the track (or the album, where the platform normalises
//! albums), not from a meter that drifts while it plays.
//!
//! Everything here is listening only: never saved in the project, never
//! part of what the masters are measured with.
use crate::lab::app::{app, App, State};
use crate::lab::player::{CodecClip, HEAR_CODEC, HEAR_DIFFERENCE, HEAR_MASTER};
use crate::lab::widgets::{btn, caption, clear_hits, find, ink, txt, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::KeyEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::{Gesture, Shared};
use nirumasterlab_core::codec::{Codec, Tools};
use nirumasterlab_core::codec_audition as audition;
use nirumasterlab_core::deliver;
use nirumasterlab_core::offline::Level;
use nirumasterlab_core::params::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The streaming control on the Master page.
pub const ID_STREAM: u32 = 61;

// Pick kinds (widgets::Act::Pick).
const PICK_CODEC: u32 = 6100;
const PICK_HEAR: u32 = 6101;
const PICK_PLATFORM: u32 = 6102;
const PICK_ALBUM: u32 = 6103;
const PICK_PACKAGE: u32 = 6104;

/// Seconds around the playhead without a loop, and the most of a loop.
pub const AROUND: f64 = 25.0;
pub const MAX_REGION: f64 = 30.0;

/// The album's loudness and highest true peak from each track's
/// (integrated, true peak, seconds); -inf when nothing is measured.
pub fn album_level(levels: &[(f32, f32, f64)]) -> (f32, f32) {
    let l: Vec<(f32, f64)> = levels.iter().map(|x| (x.0, x.2)).collect();
    let tp = levels
        .iter()
        .filter(|x| x.0 > -70.0)
        .map(|x| x.1)
        .fold(f32::NEG_INFINITY, f32::max);
    (deliver::album_loudness(&l), tp)
}

// ------------------------------------------------------------ codec

/// What the codec listening did last.
#[derive(Clone, Debug, Default)]
pub struct Listening {
    /// Being encoded now.
    pub busy: Option<Codec>,
    /// The clip the player has.
    pub done: Option<Done>,
    /// The last message (a missing tool, an error).
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Done {
    pub codec: Codec,
    pub approx: bool,
    pub note: String,
    pub tp_master: f32,
    pub tp_coded: f32,
    pub diff_db: f32,
    pub track: usize,
    /// The region in seconds from the track's start.
    pub from: f64,
    pub to: f64,
    /// The settings generation it was made with.
    pub gen: u64,
}

static LISTEN: Mutex<Option<Listening>> = Mutex::new(None);
/// Pretend no encoder is installed (tests of the fallback).
pub static NO_TOOLS: AtomicBool = AtomicBool::new(false);

/// The encoders, when known, without waiting (the first look runs the
/// tools' version checks on a thread of its own, never on the window's).
fn tools_known() -> Option<Tools> {
    static KNOWN: std::sync::OnceLock<Tools> = std::sync::OnceLock::new();
    static ASKED: AtomicBool = AtomicBool::new(false);
    if NO_TOOLS.load(Ordering::Relaxed) {
        return Some(Tools::NONE);
    }
    if let Some(t) = KNOWN.get() {
        return Some(*t);
    }
    if !ASKED.swap(true, Ordering::AcqRel) {
        let _ = std::thread::Builder::new()
            .name("nirumasterlab-tools".into())
            .spawn(|| {
                let _ = KNOWN.set(Tools::detect());
                if let Some(a) = app() {
                    a.changed();
                }
            });
    }
    None
}

fn tools() -> Tools {
    if NO_TOOLS.load(Ordering::Relaxed) {
        Tools::NONE
    } else {
        Tools::detect()
    }
}
/// The newest request; an older one finishing is dropped.
static REQ: AtomicU64 = AtomicU64::new(0);

pub fn listening() -> Listening {
    LISTEN
        .lock()
        .map(|g| g.clone().unwrap_or_default())
        .unwrap_or_default()
}

fn update(f: impl FnOnce(&mut Listening)) {
    if let Ok(mut g) = LISTEN.lock() {
        f(g.get_or_insert_with(Listening::default));
    }
}

/// The loop to listen in (timeline seconds): the timeline's selection
/// when there is one, else the listening loop (LOOP, L) while it is on.
/// `looping` is `App::looping()`, read before the state is locked.
pub fn listen_loop(
    st: &State,
    lay: &nirumasterlab_core::timeline::Layout,
    looping: bool,
) -> Option<(f64, f64)> {
    st.range.or_else(|| {
        if !looping {
            return None;
        }
        let i = st.selected;
        let (a, b) = crate::lab::listen::loop_of(st, lay, i)?;
        let s = lay.tracks.get(i)?.start;
        Some((s + a, s + b))
    })
}

/// What is heard in the codec's region now.
pub fn hearing(a: &App) -> u64 {
    a.ctl.codec_hear.load(Ordering::Relaxed)
}

/// The region and the track for listening: the track under the
/// playhead (or the selected one), and the region in its seconds.
fn region_now(a: &App) -> Option<(usize, f64, f64, f64)> {
    let pos = a.playhead();
    let looping = a.looping();
    let st = a.state();
    let lay = st.layout();
    let n = st.project.tracks.len();
    if n == 0 {
        return None;
    }
    let i = st
        .loaded
        .filter(|&i| i < n)
        .or_else(|| lay.tracks.iter().rposition(|s| pos >= s.start))
        .unwrap_or(st.selected)
        .min(n - 1);
    let span = lay.tracks.get(i)?;
    let len = span.end - span.start;
    let sel = listen_loop(&st, &lay, looping).map(|(x, y)| (x - span.start, y - span.start));
    let (from, to) = audition::region(len, pos - span.start, sel, AROUND, MAX_REGION);
    Some((i, from, to, span.start))
}

/// Listen as `codec` (None: back to the master). Renders and encodes on
/// its own thread; the master keeps playing meanwhile.
pub fn listen_as(a: &Arc<App>, codec: Option<Codec>) {
    let id = REQ.fetch_add(1, Ordering::AcqRel) + 1;
    let Some(codec) = codec else {
        a.ctl.codec_hear.store(HEAR_MASTER, Ordering::Relaxed);
        a.ctl.set_codec(None);
        update(|l| {
            l.busy = None;
            l.done = None;
            l.message.clear();
        });
        a.status("Listening to the master");
        a.changed();
        return;
    };
    let Some((track, from, to, start)) = region_now(a) else {
        a.status("Add a track first");
        return;
    };
    update(|l| {
        l.busy = Some(codec);
        l.message.clear();
    });
    a.status(&format!("Encoding {} for listening...", codec.name()));
    a.changed();
    let a2 = a.clone();
    let _ = std::thread::Builder::new()
        .name("nirumasterlab-codec".into())
        .spawn(move || {
            let r = make(&a2, codec, track, from, to);
            if REQ.load(Ordering::Acquire) != id {
                return;
            }
            match r {
                Ok((clip, done)) => {
                    a2.ctl.set_codec(Some(Arc::new(clip)));
                    a2.ctl.codec_hear.store(HEAR_CODEC, Ordering::Relaxed);
                    // Into the region if the playhead is elsewhere.
                    let p = a2.playhead();
                    if p < start + from || p >= start + to {
                        a2.seek_time(start + from);
                    }
                    a2.ctl.playing.store(true, Ordering::Relaxed);
                    a2.status(&format!(
                        "{}{}, X: master",
                        codec.name(),
                        if done.approx { " (approximation)" } else { "" }
                    ));
                    update(|l| {
                        l.busy = None;
                        l.done = Some(done);
                    });
                }
                Err(e) => {
                    a2.status(&e);
                    update(|l| {
                        l.busy = None;
                        l.message = e;
                    });
                }
            }
            a2.changed();
        });
}

/// Render the region, encode and decode it (the work of `listen_as`).
pub(crate) fn make(
    a: &App,
    codec: Codec,
    track: usize,
    from: f64,
    to: f64,
) -> Result<(CodecClip, Done), String> {
    let gen = a.shared.generation();
    let mut values = a.shared.snapshot();
    values[PREVIEW] = 0.0;
    let (p, audio, rate, tone, level) = {
        let st = a.state();
        let t = st.project.tracks.get(track).ok_or("No such track")?;
        let audio = st.keys.get(track).and_then(|k| st.audio.get(k)).cloned();
        let manual = values[LEVEL_MODE] >= 0.5;
        let inf = st.info(track);
        let level = if manual {
            Level::Manual
        } else if let Some(l) = &st.project.level_lock {
            Level::Fixed {
                auto_in: l.auto_in,
                drive: l.drive + t.offset + values[DRIVE],
            }
        } else if let Some(x) = inf.filter(|x| x.master.is_some()) {
            Level::Fixed {
                auto_in: x.auto_in,
                drive: x.auto_drive + values[DRIVE],
            }
        } else {
            Level::Auto {
                target: values[LOUDNESS] + t.offset,
            }
        };
        (
            st.project.clone(),
            audio,
            st.out_rate,
            st.project.tone_of(track),
            level,
        )
    };
    let (l, r) = match audio {
        Some(c) => (c.l.clone(), c.r.clone()),
        None => {
            let (l, r, from_rate) = nirumasterlab_core::timeline::compose_track(&p, track)?;
            if from_rate == rate {
                (l, r)
            } else {
                nirumasterlab_core::src::convert_stereo(&l, &r, from_rate, rate)
            }
        }
    };
    let f0 = (from * rate as f64) as usize;
    let f1 = (to * rate as f64) as usize;
    let (mut ml, mut mr) = audition::render_region(&values, &tone, &l, &r, rate, level, f0, f1);
    if ml.is_empty() {
        return Err("Nothing to listen to there".into());
    }
    audition::edge_fades(&mut ml, rate);
    audition::edge_fades(&mut mr, rate);
    let au = audition::audition(ml, mr, rate, codec, tools());
    let done = Done {
        codec,
        approx: au.approx,
        note: au.note.clone(),
        tp_master: au.tp_master,
        tp_coded: au.tp_coded,
        diff_db: au.diff_db,
        track,
        from,
        to: from + au.master_l.len() as f64 / rate as f64,
        gen,
    };
    let clip = CodecClip {
        track,
        from: f0 as u64,
        master_l: au.master_l,
        master_r: au.master_r,
        coded_l: au.coded_l,
        coded_r: au.coded_r,
    };
    Ok((clip, done))
}

/// The worker's look at the Preview switch: its "Codec" (the band-limit
/// approximation) becomes the real encoder when there is one.
pub fn poll(a: &Arc<App>) {
    static SEEN: AtomicBool = AtomicBool::new(false);
    let codec = a.shared.get(PREVIEW).round() as usize == PREVIEW_CODEC;
    if codec == SEEN.swap(codec, Ordering::Relaxed) || !codec {
        return;
    }
    if tools().missing(Codec::Mp3Cbr320, 48_000).is_none() {
        a.shared.edit(PREVIEW, PREVIEW_OFF as f32, Gesture::Single);
        SEEN.store(false, Ordering::Relaxed);
        listen_as(a, Some(Codec::Mp3Cbr320));
    } else {
        a.status("Codec preview: an approximation (the band an encoder keeps); install lame or ffmpeg for the real one");
    }
}

/// Hear the codec, the master or the codec's difference.
pub fn hear(a: &App, mode: u64) {
    let has = listening().done.is_some();
    if !has && mode != HEAR_MASTER {
        a.status("Choose a codec to listen through first (C)");
        return;
    }
    a.ctl.codec_hear.store(mode, Ordering::Relaxed);
    a.status(match mode {
        HEAR_CODEC => "Hearing the codec",
        HEAR_DIFFERENCE => "The codec's difference only",
        _ => "Hearing the master",
    });
    a.changed();
}

/// The codec after the one heard (C), or off (Shift+C).
pub fn cycle(a: &Arc<App>, off: bool) {
    if off {
        listen_as(a, None);
        return;
    }
    let l = listening();
    let cur = l.busy.or(l.done.as_ref().map(|d| d.codec));
    let next = match cur.and_then(|c| Codec::LISTEN.iter().position(|x| *x == c)) {
        None => Some(Codec::LISTEN[0]),
        Some(k) if k + 1 < Codec::LISTEN.len() => Some(Codec::LISTEN[k + 1]),
        Some(_) => None,
    };
    listen_as(a, next);
}

/// The keys: C (next codec), Shift+C (off), X (codec / master), Shift+X
/// (the difference).
pub fn key(ev: &KeyEvent) -> bool {
    if ev.ctrl || ev.alt {
        return false;
    }
    let Some(a) = app() else { return false };
    match ev.ch().map(|c| c.to_ascii_lowercase()) {
        Some('c') => cycle(a, ev.shift),
        Some('x') if ev.shift => {
            let m = if hearing(a) == HEAR_DIFFERENCE {
                HEAR_CODEC
            } else {
                HEAR_DIFFERENCE
            };
            hear(a, m);
        }
        Some('x') => {
            let m = if hearing(a) == HEAR_MASTER {
                HEAR_CODEC
            } else {
                HEAR_MASTER
            };
            hear(a, m);
        }
        _ => return false,
    }
    true
}

/// The codec listening panel (on the Deliver page, display `id`).
pub fn draw_panel(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, id: u32) {
    let Some(a) = app() else { return };
    let l = listening();
    let heard = hearing(a);
    caption(
        c,
        r.x,
        r.y,
        pal,
        "LISTEN AS A CODEC (C: NEXT, X: A/B, SHIFT+X: DIFFERENCE)",
    );
    let cur = l.busy.or(l.done.as_ref().map(|d| d.codec));
    let mut x = r.x;
    let y = r.y + 13.0;
    let w = ((r.w - 16.0) / 5.0).min(84.0);
    btn(
        c,
        id,
        R::new(x, y, w, 20.0),
        pal,
        "OFF",
        cur.is_none(),
        Act::Pick(PICK_CODEC, usize::MAX),
        "Back to the master",
    );
    x += w + 4.0;
    for (k, codec) in Codec::LISTEN.iter().enumerate() {
        let help = match codec {
            Codec::Mp3Cbr320 => "Hear the master as an MP3 at 320 kbit/s",
            Codec::Mp3Cbr128 => "Hear it as a 128 kbit/s MP3 (low bit rate)",
            Codec::Aac256 => "Hear it as AAC 256 (Apple Music, iTunes)",
            _ => "Hear it as Opus 160 (YouTube and others)",
        };
        btn(
            c,
            id,
            R::new(x, y, w, 20.0),
            pal,
            &codec.name().to_uppercase(),
            cur == Some(*codec),
            Act::Pick(PICK_CODEC, k),
            help,
        );
        x += w + 4.0;
    }
    let y2 = y + 26.0;
    let mut x = r.x;
    for (k, (name, mode, help)) in [
        ("CODEC", HEAR_CODEC, "Hear the codec in its region (X)"),
        (
            "MASTER",
            HEAR_MASTER,
            "Hear the master instead, in time (X)",
        ),
        (
            "DIFFERENCE",
            HEAR_DIFFERENCE,
            "Hear only what the codec changes (Shift+X)",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let bw = if k == 2 { 92.0 } else { 70.0 };
        btn(
            c,
            id,
            R::new(x, y2, bw, 20.0),
            pal,
            name,
            l.done.is_some() && heard == mode,
            Act::Pick(PICK_HEAR, mode as usize),
            help,
        );
        x += bw + 4.0;
    }
    // The listening package for clients and plants (from the last render).
    let pw = ((r.right() - x - 8.0) / 2.0).min(110.0);
    for (k, (name, help)) in [
        (
            "PACKAGE FLAC",
            "A folder for clients: FLAC, MD5, an offline player, PQ, loudness",
        ),
        (
            "PACKAGE OPUS",
            "The same with small Opus files (ffmpeg with libopus)",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        btn(
            c,
            id,
            R::new(r.right() - (2 - k) as f32 * (pw + 4.0), y2, pw, 20.0),
            pal,
            name,
            false,
            Act::Pick(PICK_PACKAGE, k),
            help,
        );
    }
    let mut ty = y2 + 26.0;
    let mut line = |c: &mut Canvas, s: &str, warn: bool| {
        let s = crate::lab::widgets::fit(c, s, 9.5, r.w);
        if warn {
            c.text(Face::Sans, 9.5, r.x, ty, Align::Left, pal.warn, 1.0, &s);
        } else {
            txt(c, r.x, ty, pal, 0.9, &s);
        }
        ty += 14.0;
    };
    if let Some(b) = l.busy {
        line(
            c,
            &format!("Encoding {} (the master keeps playing)...", b.name()),
            false,
        );
    } else if let Some(d) = &l.done {
        let what = if d.approx {
            "approximation"
        } else {
            "real encoder"
        };
        line(
            c,
            &format!(
                "{} ({what}): true peak {:+.2} dBTP after decoding, master {:+.2}{}",
                d.codec.name(),
                d.tp_coded,
                d.tp_master,
                if d.tp_coded > 0.0 { ", CLIPS" } else { "" }
            ),
            d.tp_coded > 0.0,
        );
        line(
            c,
            &format!(
                "Track {} {}-{}, loops. What it changes: {:.0} dB below the master.",
                d.track + 1,
                crate::lab::widgets::mmss(d.from),
                crate::lab::widgets::mmss(d.to),
                -d.diff_db
            ),
            false,
        );
        if d.approx {
            line(c, &d.note, true);
        }
        if d.gen != shared.generation() {
            line(
                c,
                "The sound changed since: C or the codec again to encode anew",
                true,
            );
        }
    } else if !l.message.is_empty() {
        line(c, &l.message, true);
    } else if let Some(t) = tools_known() {
        let missing: Vec<String> = Codec::LISTEN
            .iter()
            .filter_map(|c| t.missing(*c, 48_000).map(|w| format!("{}: {w}", c.name())))
            .collect();
        if missing.is_empty() {
            line(
                c,
                "Every codec here is the real encoder (the exports' own).",
                false,
            );
        } else {
            for m in missing.iter().take(2) {
                line(c, &format!("{m} (heard as an approximation)"), true);
            }
        }
    } else {
        line(c, "Looking for the encoders...", false);
    }
}

/// A click on the codec panel (display `id`'s hits).
pub fn mouse_panel(id: u32, ev: MouseEvent, x: f32, y: f32) -> bool {
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some(a) = app() else { return false };
    match find(id, x, y).map(|h| h.1) {
        Some(Act::Pick(PICK_CODEC, k)) => listen_as(a, Codec::LISTEN.get(k).copied()),
        Some(Act::Pick(PICK_HEAR, m)) => hear(a, m as u64),
        Some(Act::Pick(PICK_PACKAGE, k)) => crate::lab::listen_package::start(
            a,
            if k == 1 {
                crate::lab::listen_package::Kind::Opus
            } else {
                crate::lab::listen_package::Kind::Flac
            },
        ),
        _ => return false,
    }
    a.changed();
    true
}

// ------------------------------------------------------------ streaming

/// The platform chosen, and whether the album plays as one.
fn platform(shared: &Shared) -> usize {
    (shared.get(PLATFORM).round().max(0.0) as usize).min(deliver::STREAMING.len() - 1)
}

/// The gain the streaming preview plays for the track under the
/// playhead now, and its sentence.
pub fn stream_now(a: &App, shared: &Shared) -> Option<(f32, String)> {
    let p = deliver::streaming(platform(shared));
    let album = a.ctl.album_norm.load(Ordering::Relaxed) && p.album;
    let st = a.state();
    let n = st.project.tracks.len();
    let levels: Vec<(f32, f32, f64)> = (0..n)
        .map(|i| {
            st.info(i)
                .and_then(|x| x.master.as_ref())
                .map(|m| (m.integrated, m.true_peak, m.seconds))
                .unwrap_or((f32::NEG_INFINITY, f32::NEG_INFINITY, 0.0))
        })
        .collect();
    let cur = st.loaded.unwrap_or(st.selected);
    drop(st);
    let (l, tp) = if album {
        album_level(&levels)
    } else {
        levels.get(cur).map(|x| (x.0, x.1))?
    };
    if l <= -70.0 {
        return None;
    }
    Some((p.preview_gain(l, tp), p.sentence(l, tp, album)))
}

/// The streaming control: the platform (arrows, click or wheel), track
/// or album normalisation, and the gain it plays.
pub fn draw_stream(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_STREAM);
    let Some(a) = app() else { return };
    let k = platform(shared);
    let p = deliver::streaming(k);
    let on = shared.get(PREVIEW).round() as usize == PREVIEW_STREAM;
    c.text_spaced(
        Face::Sans,
        8.0,
        r.cx(),
        r.y,
        Align::Center,
        pal.label,
        0.9,
        "STREAMING PREVIEW (PLATFORM)",
        0.6,
    );
    let y = r.y + 16.0;
    let h = 24.0;
    btn(
        c,
        ID_STREAM,
        R::new(r.x, y, 24.0, h),
        pal,
        "<",
        false,
        Act::Pick(
            PICK_PLATFORM,
            (k + deliver::STREAMING.len() - 1) % deliver::STREAMING.len(),
        ),
        "The platform before (the wheel too)",
    );
    let nw = 118.0;
    btn(
        c,
        ID_STREAM,
        R::new(r.x + 28.0, y, nw, h),
        pal,
        &p.name.to_uppercase(),
        on,
        Act::Pick(PICK_PLATFORM, k + 1000),
        "Hear this platform's level (Preview: Streaming)",
    );
    btn(
        c,
        ID_STREAM,
        R::new(r.x + 32.0 + nw, y, 24.0, h),
        pal,
        ">",
        false,
        Act::Pick(PICK_PLATFORM, (k + 1) % deliver::STREAMING.len()),
        "The next platform (the wheel too)",
    );
    let album = a.ctl.album_norm.load(Ordering::Relaxed);
    let mut x = r.x + 62.0 + nw;
    for (name, v, help) in [
        ("TRACK", false, "Each track at the platform's level"),
        (
            "ALBUM",
            true,
            "The album at one gain, as when an album is played",
        ),
    ] {
        btn(
            c,
            ID_STREAM,
            R::new(x, y, 52.0, h),
            pal,
            name,
            album == v && (p.album || !v),
            Act::Pick(PICK_ALBUM, v as usize),
            help,
        );
        x += 56.0;
    }
    let read = match stream_now(a, shared) {
        Some(_) if p.lufs.is_none() => "no normalisation".to_string(),
        Some((g, _)) if g < -0.05 => format!("down {:.1} dB", -g),
        Some((g, _)) if g > 0.05 => format!("up {g:.1} dB"),
        Some(_) => "as it is".to_string(),
        None => "measuring...".to_string(),
    };
    let read = if album && !p.album {
        format!("{read} (track only)")
    } else {
        read
    };
    let read = crate::lab::widgets::fit(c, &read, 9.0, (r.right() - x - 4.0).max(10.0));
    c.text(
        Face::Mono,
        9.0,
        x + 4.0,
        y + h * 0.5 - 5.0,
        Align::Left,
        ink(pal),
        if on { 1.0 } else { 0.6 },
        &read,
    );
    crate::lab::widgets::hit(
        ID_STREAM,
        R::new(x, y, (r.right() - x).max(0.0), h),
        Act::Pick(PICK_PLATFORM, usize::MAX),
        "What the platform does: Report, LOUDNESS for every track",
    );
}

/// Pick platform `k` and hear it.
pub fn set_platform(shared: &Shared, k: usize) {
    shared.edit(
        PLATFORM,
        (k % deliver::STREAMING.len()) as f32,
        Gesture::Single,
    );
    if shared.get(PREVIEW).round() as usize != PREVIEW_STREAM {
        shared.edit(PREVIEW, PREVIEW_STREAM as f32, Gesture::Single);
    }
}

pub fn mouse_stream(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    match ev {
        MouseEvent::Down { button: 1, .. } => match find(ID_STREAM, x, y).map(|h| h.1) {
            Some(Act::Pick(PICK_PLATFORM, usize::MAX)) => {
                if let Some((_, s)) = stream_now(a, shared) {
                    a.status(&s);
                }
            }
            Some(Act::Pick(PICK_PLATFORM, k)) if k >= 1000 => {
                // The name: streaming preview on or off.
                if shared.get(PREVIEW).round() as usize == PREVIEW_STREAM {
                    shared.edit(PREVIEW, PREVIEW_OFF as f32, Gesture::Single);
                } else {
                    set_platform(shared, k - 1000);
                }
            }
            Some(Act::Pick(PICK_PLATFORM, k)) => set_platform(shared, k),
            Some(Act::Pick(PICK_ALBUM, v)) => {
                let k = platform(shared);
                if v == 1 && !deliver::streaming(k).album {
                    a.status(&format!(
                        "{} has no album normalisation: every track plays at its level",
                        deliver::streaming(k).name
                    ));
                }
                a.ctl.album_norm.store(v == 1, Ordering::Relaxed);
                a.refresh_program();
            }
            _ => return false,
        },
        MouseEvent::Wheel { dy, .. } => {
            let n = deliver::STREAMING.len();
            let k = platform(shared);
            set_platform(
                shared,
                if dy > 0.0 {
                    (k + n - 1) % n
                } else {
                    (k + 1) % n
                },
            );
        }
        _ => return false,
    }
    if let Some((_, s)) = stream_now(a, shared) {
        a.status(&s);
    }
    a.changed();
    true
}

pub fn look_stream(shared: &Shared) -> u64 {
    let base = crate::lab::views::look_base();
    let album = app().is_some_and(|a| a.ctl.album_norm.load(Ordering::Relaxed));
    base ^ (shared.get(PLATFORM).to_bits() as u64).rotate_left(7)
        ^ (shared.get(PREVIEW).to_bits() as u64).rotate_left(23)
        ^ album as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_level_is_the_power_mean_and_the_highest_peak() {
        let (l, tp) = album_level(&[
            (-10.0, -1.0, 100.0),
            (-16.0, -3.0, 100.0),
            (f32::NEG_INFINITY, 5.0, 10.0),
        ]);
        assert!((l - deliver::album_loudness(&[(-10.0, 100.0), (-16.0, 100.0)])).abs() < 1e-5);
        assert_eq!(tp, -1.0);
        let (l, tp) = album_level(&[]);
        assert!(l < -70.0 && tp == f32::NEG_INFINITY);
    }
}
