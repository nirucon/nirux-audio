//! Tests of the Edit and Live views: coordinate maps, hit testing,
//! gestures and keys turning into the right Ops (no X needed), offscreen
//! pictures (`NIRUDAW_SHOTS=<dir>`) and the draw time.
use super::edit::*;
use super::live::{LiveHit, LiveView};
use super::view::*;
use crate::ipc::{LiveCmd, Status, ToEngine, TransportCmd};
use crate::model::*;
use crate::ops::Op;
use crate::tempo::TempoMap;
use niruaudio::gui::canvas::{Canvas, Fonts, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{builtin, Palette};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) struct Fx {
    pub p: Project,
    pub tm: TempoMap,
    pub st: Status,
    pub pal: Palette,
    pub ui: UiState,
    pub dir: PathBuf,
    pub version: u64,
    pub rec: crate::ui::reclive::LiveTakes,
    pub setlist: crate::ipc::SetlistInfo,
}

impl Fx {
    pub fn ctx(&self) -> Ctx<'_> {
        Ctx {
            project: &self.p,
            dir: &self.dir,
            tm: &self.tm,
            status: &self.st,
            pal: &self.pal,
            ui: &self.ui,
            version: self.version,
            rec: &self.rec,
            editors: &[],
            setlist: &self.setlist,
        }
    }

    /// Do what the frame and the engine would do with the actions.
    pub fn apply(&mut self, out: &[Action]) {
        for a in out {
            match a {
                Action::Op(op) => {
                    crate::ops::apply(&mut self.p, op).expect("op applies");
                    self.tm = TempoMap::new(&self.p.time, self.p.sample_rate);
                }
                Action::Ui(ch) => match ch.clone() {
                    UiChange::Snap(v) => self.ui.snap = v,
                    UiChange::Zero(v) => self.ui.zero = v,
                    UiChange::Grid(v) => self.ui.grid = v,
                    UiChange::Scale(v) => self.ui.scale = v,
                    UiChange::ScaleLock(v) => self.ui.scale_lock = v,
                    UiChange::Ghosts(v) => self.ui.ghosts = v,
                    UiChange::Strength(v) => self.ui.strength = v,
                    UiChange::MixMode(_) => {}
                    UiChange::TimeRow(v) => self.ui.time_row = v,
                    UiChange::Follow(v) => self.ui.follow = v,
                    UiChange::CueView(_) => {}
                    UiChange::SnapMode(m) => {
                        self.ui.snap = m != crate::ui::snap::SnapMode::Free;
                        self.ui.bar = m == crate::ui::snap::SnapMode::Bar;
                    }
                    UiChange::Adaptive(v) => self.ui.adaptive = v,
                    UiChange::Magnetic(v) => self.ui.magnetic = v,
                    // 1.19 editx
                    UiChange::Ripple(v) => self.ui.ripple = v,
                    UiChange::Layout(..) | UiChange::Notes(_) => {}
                },
                // 1.6.5 tracks: the picked tracks, as the frame keeps them.
                Action::SelectTracks { tracks, primary } => {
                    let mut v: Vec<u32> = Vec::new();
                    for id in tracks {
                        if !v.contains(id) {
                            v.push(*id);
                        }
                    }
                    self.ui.tracks = if v.len() > 1 { v } else { Vec::new() };
                    self.ui.track = *primary;
                }
                _ => {}
            }
        }
        self.version += 1;
    }

    // 1.5.2 integ
    /// What the engine does with the actions' ops (control.rs
    /// `apply_grouped`, `link_hook`, `apply`): the edit group's copies,
    /// then the linked parts' copies, one undo step each in `h`. The
    /// messages, or the refusal.
    pub fn apply_engine(
        &mut self,
        out: &[Action],
        h: &mut crate::ops::History,
    ) -> Result<Vec<String>, String> {
        use crate::links::{hook, Hook};
        let mut said = Vec::new();
        for a in out {
            let Action::Op(op) = a else { continue };
            for o in crate::groups::expand(&self.p, op.clone()) {
                let mut post = self.p.clone();
                crate::ops::apply(&mut post, &o)?;
                let o = match hook(&self.p, &post, &o, false) {
                    Hook::Keep => o,
                    Hook::Also(more, text) => {
                        said.push(text);
                        let mut ops = vec![o];
                        ops.extend(more);
                        Op::Batch { ops }
                    }
                    Hook::Refuse(t) => return Err(t),
                };
                h.apply(&mut self.p, &o)?;
                self.tm = TempoMap::new(&self.p.time, self.p.sample_rate);
            }
        }
        self.version += 1;
        Ok(said)
    }

    // 1.5.2 integ
    /// A part over the bars `a..b`, copied to bar line `to` and linked
    /// with its copy (one engine edit). The copy's start in beats.
    /// The demo's own parts go, and so do its clips across `a` or `b`
    /// (a linked part's edges must cut the same music).
    pub fn link_copy(&mut self, a: f64, b: f64, to: f64) -> f64 {
        self.p.parts.clear();
        let tm = self.tm.clone();
        for t in self.p.tracks.iter_mut() {
            Arc::make_mut(t).clips.retain(|c| {
                let e = clip_end(c, &tm);
                let across = |x: f64| c.start < x - 1e-9 && e > x + 1e-9;
                !across(a) && !across(b)
            });
        }
        self.p.parts.push(Part {
            id: 7700,
            name: "CHORUS".into(),
            start: a,
            end: b,
            hold: false,
            change: Change::Bar,
            fade_ms: 0,
            color: 0,
        });
        let mut h = crate::ops::History::default();
        let op = Op::Batch {
            ops: vec![
                Op::CopyTime {
                    start: a,
                    end: b,
                    to,
                },
                Op::LinkParts {
                    from: 7700,
                    starts: vec![to],
                },
            ],
        };
        self.apply_engine(&[Action::Op(op)], &mut h)
            .expect("linked");
        assert_eq!(crate::links::members(&self.p, 7700).len(), 2, "linked");
        to
    }

    /// The parts linked with part 7700 (`link_copy`), it included.
    pub fn linked(&self) -> usize {
        crate::links::members(&self.p, 7700).len()
    }

    pub fn theme(&mut self, name: &str) {
        self.pal = Palette::from_theme(&builtin(name).expect("theme").theme());
    }

    pub fn clip(&self, id: u32) -> Clip {
        self.p.find_clip(id).expect("clip").1.as_ref().clone()
    }
}

fn midi_clip(id: u32, start: f64, len: f64, name: &str, notes: Vec<Note>, cc: Vec<CcLane>) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id,
        start,
        name: name.into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len,
            takes: vec![MidiTake { notes, cc }],
        },
    }
}

fn track(id: u32, name: &str, kind: TrackKind, plugin: Option<&str>, color: u8) -> Track {
    let mut t = Track::new(id, name, kind);
    t.color = color;
    t.instrument = plugin.map(|p| Slot {
        id: id + 100,
        plugin: p.into(),
        state: String::new(),
        bypass: false,
    });
    t
}

pub(crate) const DRONE: u32 = 11;
pub(crate) const MELODY: u32 = 21;
pub(crate) const BEAT: u32 = 31;
pub(crate) const AUDIO: u32 = 41;

/// A realistic project: a drone, a melody with chords and controller
/// lanes, drums, an audio clip with fades (its file in `dir`), and parts.
pub(crate) fn demo(dir: &Path) -> Fx {
    let mut p = Project::new("Ensamverk 01");
    p.time.tempo[0].bpm = 72.0;
    // DRONE: one long note and a fifth.
    let mut d = track(1, "DRONE", TrackKind::Instrument, Some("nirudrone"), 0);
    d.clips.push(Arc::new(midi_clip(
        DRONE,
        0.0,
        32.0,
        "drone",
        vec![Note(0.0, 32.0, 38, 90, 0), Note(8.0, 24.0, 45, 70, 0)],
        vec![],
    )));
    // MELODY in D minor: chords per bar and a line above them.
    let mut m = track(
        2,
        "MELODY",
        TrackKind::Instrument,
        Some("nirusvartsynth"),
        1,
    );
    let chords: [[u8; 3]; 8] = [
        [50, 53, 57],
        [46, 50, 53],
        [53, 57, 60],
        [48, 52, 55],
        [50, 53, 57],
        [46, 50, 53],
        [45, 49, 52],
        [50, 53, 57],
    ];
    let mut notes = Vec::new();
    for (bar, ch) in chords.iter().enumerate() {
        for (i, &k) in ch.iter().enumerate() {
            notes.push(Note(bar as f64 * 4.0, 3.75, k, 62 + i as u8 * 6, 0));
        }
    }
    let line: [(f64, f64, u8, u8); 22] = [
        (0.0, 1.0, 69, 96),
        (1.0, 0.5, 72, 84),
        (1.5, 0.5, 70, 70),
        (2.0, 2.0, 69, 104),
        (4.0, 1.5, 65, 88),
        (5.5, 0.5, 67, 60),
        (6.0, 2.0, 69, 110),
        (8.0, 0.75, 72, 92),
        (8.75, 0.25, 74, 50),
        (9.0, 1.0, 76, 118),
        (10.0, 1.0, 74, 90),
        (11.0, 1.0, 72, 80),
        (12.0, 3.0, 67, 100),
        (16.0, 1.0, 69, 96),
        (17.0, 1.0, 74, 112),
        (18.0, 2.0, 77, 124),
        (20.0, 1.5, 76, 90),
        (21.5, 0.5, 74, 64),
        (22.0, 2.0, 70, 86),
        (24.0, 2.0, 69, 98),
        (26.0, 2.0, 73, 104),
        (28.0, 4.0, 74, 116),
    ];
    for (s, l, k, v) in line {
        notes.push(Note(s, l, k, v, 0));
    }
    notes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    let modw: Vec<(f64, f32)> = (0..=128)
        .map(|i| {
            let b = i as f64 * 0.25;
            (b, (0.5 + 0.4 * (b * 0.35).sin()) as f32)
        })
        .collect();
    let pb = vec![
        (0.0, 0.0),
        (8.75, 0.0),
        (9.0, 0.35),
        (9.25, 0.5),
        (10.0, 0.0),
        (21.0, 0.0),
        (21.5, -0.6),
        (22.0, 0.0),
    ];
    let k2: Vec<(f64, f32)> = (0..=64)
        .map(|i| (i as f64 * 0.5, (i as f32 / 64.0) * 0.8 + 0.1))
        .collect();
    m.clips.push(Arc::new(midi_clip(
        MELODY,
        0.0,
        32.0,
        "melody",
        notes,
        vec![
            CcLane {
                cc: 1,
                key: None,
                points: modw,
            },
            CcLane {
                cc: CC_PITCHBEND,
                key: None,
                points: pb,
            },
            CcLane {
                cc: 71,
                key: None,
                points: k2,
            },
        ],
    )));
    // BEAT: NIRUDRUMS (named keys).
    let mut b = track(3, "BEAT", TrackKind::Instrument, Some("nirudrums"), 2);
    let mut dn = Vec::new();
    for i in 0..32 {
        let s = i as f64 * 0.5;
        if i % 4 == 0 {
            dn.push(Note(s, 0.25, 36, 112, 9));
        }
        if i % 8 == 4 {
            dn.push(Note(s, 0.25, 38, 104, 9));
        }
        dn.push(Note(s, 0.125, 42, if i % 2 == 0 { 90 } else { 58 }, 9));
    }
    dn.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    b.clips
        .push(Arc::new(midi_clip(BEAT, 16.0, 16.0, "beat", dn, vec![])));
    // AUDIO: a recorded phrase with fades and a little gain.
    let mut a = track(4, "VOICE", TrackKind::Audio, None, 3);
    std::fs::create_dir_all(dir.join("media")).expect("media dir");
    let rate = 48000;
    let n = rate as usize * 14;
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut seed: u32 = 1;
    for i in 0..n {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
        let t = i as f32 / rate as f32;
        // Phrases: swells every 1.7 s.
        let env = ((t * 3.7).sin().abs() * (t * 0.9).sin().abs()).powf(1.5);
        let tone = (t * 220.0 * std::f32::consts::TAU).sin() * 0.6 + noise * 0.4;
        l[i] = tone * env * 0.8;
        r[i] = (tone * 0.9 - noise * 0.1) * env * 0.7;
    }
    crate::engine::media::write_wav_f32(&dir.join("media/voice-001.wav"), rate, &[&l, &r])
        .expect("wav");
    a.clips.push(Arc::new(Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: AUDIO,
        start: 4.0,
        name: "voice".into(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames: rate as u64 * 9,
            takes: vec![
                AudioTake {
                    file: "media/voice-001.wav".into(),
                    src: rate as u64,
                },
                AudioTake {
                    file: "media/voice-001.wav".into(),
                    src: rate as u64 * 2,
                },
            ],
            fade_in: rate as u64 / 2,
            fade_out: rate as u64 * 2,
            gain_db: -3.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    }));
    p.tracks = vec![Arc::new(d), Arc::new(m), Arc::new(b), Arc::new(a)];
    let part = |id, name: &str, s: f64, e: f64, hold, color| Part {
        id,
        name: name.into(),
        start: s,
        end: e,
        hold,
        change: Change::Bar,
        fade_ms: 0,
        color,
    };
    p.parts = vec![
        part(51, "Intro", 0.0, 16.0, true, 0),
        part(52, "Build", 16.0, 32.0, true, 1),
        part(53, "Core", 32.0, 64.0, true, 2),
        part(54, "Decay", 64.0, 80.0, false, 5),
    ];
    p.next_id = 100;
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let ui = UiState {
        edit_clip: Some(MELODY),
        track: Some(2),
        view: ViewId::Edit,
        ..UiState::default()
    };
    let pal = Palette::from_theme(&builtin("niru-noir").expect("noir").theme());
    Fx {
        p,
        tm,
        st: Status::default(),
        pal,
        ui,
        dir: dir.to_path_buf(),
        version: 1,
        rec: Default::default(),
        setlist: Default::default(),
    }
}

pub(crate) fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nirudaw-edit-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("tmp");
    d
}

const VIEW: R = R::new(0.0, 0.0, 1366.0, 700.0);

fn ms(ev: MouseEv, x: f32, y: f32) -> Mouse {
    Mouse {
        ev,
        x,
        y,
        mods: Mods::default(),
    }
}

fn down(x: f32, y: f32) -> Mouse {
    ms(
        MouseEv::Down {
            button: 1,
            double: false,
        },
        x,
        y,
    )
}

fn with(mut m: Mouse, shift: bool, ctrl: bool, alt: bool) -> Mouse {
    m.mods = Mods { shift, ctrl, alt };
    m
}

/// A view that has laid itself out on `VIEW`.
fn view(fx: &Fx) -> EditView {
    let mut v = EditView::new();
    let mut out = Vec::new();
    v.mouse(&ms(MouseEv::Move, 1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    v
}

/// The centre of note `i` of the shown clip.
fn note_at(v: &EditView, fx: &Fx, i: usize) -> (f32, f32) {
    let c = fx.clip(fx.ui.edit_clip.unwrap());
    let n = c.midi().unwrap().notes[i];
    let r = v.note_rect(c.start, &n);
    (r.x + r.w * 0.4, r.cy())
}

fn ops(out: &[Action]) -> Vec<&Op> {
    out.iter()
        .filter_map(|a| match a {
            Action::Op(o) => Some(o),
            _ => None,
        })
        .collect()
}

macro_rules! gesture {
    ($v:ident, $fx:ident, $from:expr, $to:expr, $mods:expr $(,)?) => {{
        let (from, to, mods) = ($from, $to, $mods);
        gesture_fn(&mut $v, &mut $fx, from, to, mods)
    }};
}

fn gesture_fn(
    v: &mut EditView,
    fx: &mut Fx,
    from: Mouse,
    to: (f32, f32),
    mods: Mods,
) -> Vec<Action> {
    let mut out = Vec::new();
    v.mouse(&from, VIEW, &fx.ctx(), &mut out);
    let steps = 6;
    for i in 1..=steps {
        let f = i as f32 / steps as f32;
        let mut m = ms(
            MouseEv::Drag,
            from.x + (to.0 - from.x) * f,
            from.y + (to.1 - from.y) * f,
        );
        m.mods = mods;
        v.mouse(&m, VIEW, &fx.ctx(), &mut out);
    }
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, to.0, to.1),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    out
}

fn key(v: &mut EditView, fx: &mut Fx, k: KeyEvent) -> Vec<Action> {
    let mut out = Vec::new();
    let taken = v.key(&k, &fx.ctx(), &mut out);
    assert!(taken, "key {k:?} not taken");
    fx.apply(&out);
    out
}

fn text(t: &str) -> KeyEvent {
    KeyEvent::text(t)
}

fn kshift(mut k: KeyEvent) -> KeyEvent {
    k.shift = true;
    k
}

fn kctrl(mut k: KeyEvent) -> KeyEvent {
    k.ctrl = true;
    k
}

fn kalt(mut k: KeyEvent) -> KeyEvent {
    k.alt = true;
    k
}

fn notes(fx: &Fx) -> Vec<Note> {
    fx.clip(fx.ui.edit_clip.unwrap())
        .midi()
        .unwrap()
        .notes
        .clone()
}

#[test]
fn coordinates_round_trip() {
    let d = tmpdir("coords");
    let fx = demo(&d);
    let v = view(&fx);
    for b in [0.0, 1.25, 7.5, 31.0] {
        assert!((v.beat_at(v.x_of(b)) - b).abs() < 1e-3);
    }
    for k in [0u8, 38, 60, 61, 127] {
        let y = v.y_of(k) + v.row_h * 0.5;
        if v.geo.roll.contains(v.geo.roll.x + 1.0, y) {
            assert_eq!(v.key_at(y), k);
        }
    }
    // The roll sits right of the keys and above the lanes.
    let g = &v.geo;
    assert_eq!(g.keys.right(), g.roll.x);
    assert!(g.lanes.len() >= 3, "the melody's lanes show");
    assert!(
        g.lanes.iter().any(|l| l.0 == 71),
        "a lane with data is added"
    );
    assert!(g.lanes[0].2.y >= g.roll.bottom() - 0.5);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn grids_snap_and_name() {
    let tm = TempoMap::new(&Time::default(), 48000);
    assert_eq!(snap_beat(&tm, 1.13, 0.25, false), 1.25);
    assert_eq!(snap_beat(&tm, 1.13, 0.25, true), 1.0);
    assert_eq!(grid_name(0.25), "1/16");
    assert_eq!(grid_name(1.0 / 3.0), "1/8T");
    assert_eq!(grid_name(4.0), "1/1");
    assert!(is_triplet(1.0 / 6.0));
    assert!(!is_triplet(0.5));
    assert_eq!(key_name(60), "C4");
    assert_eq!(key_name(37), "C#2");
}

#[test]
fn hit_testing_finds_notes_and_edges() {
    let d = tmpdir("hit");
    let fx = demo(&d);
    let v = view(&fx);
    let ctx = fx.ctx();
    let (x, y) = note_at(&v, &fx, 0);
    assert_eq!(v.hit_note(&ctx, x, y), Some((0, Zone::Body)));
    let c = fx.clip(MELODY);
    let n = c.midi().unwrap().notes[0];
    let r = v.note_rect(c.start, &n);
    assert_eq!(
        v.hit_note(&ctx, r.right() - 2.0, r.cy()),
        Some((0, Zone::Right))
    );
    assert_eq!(v.hit_note(&ctx, r.x + 2.0, r.cy()), Some((0, Zone::Left)));
    // An empty row.
    let y = v.y_of(120) + 2.0;
    assert_eq!(v.hit_note(&ctx, x, y), None);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn clicks_select_and_shift_adds() {
    let d = tmpdir("select");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let (x, y) = note_at(&v, &fx, 3);
    let out = gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert!(ops(&out).is_empty(), "a click does not edit");
    assert_eq!(v.selection(), &[3]);
    let (x2, y2) = note_at(&v, &fx, 0);
    gesture!(
        v,
        fx,
        with(down(x2, y2), true, false, false),
        (x2, y2),
        Mods::default()
    );
    let mut s = v.selection().to_vec();
    s.sort();
    assert_eq!(s, vec![0, 3]);
    key(&mut v, &mut fx, kctrl(text("a")));
    assert_eq!(v.selection().len(), notes(&fx).len());
    key(&mut v, &mut fx, KeyEvent::key(Key::Escape));
    assert!(v.selection().is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_heard_note_sounds_while_the_mouse_holds_it() {
    let d = tmpdir("hold");
    let fx = demo(&d);
    let mut v = view(&fx);
    let (x, y) = note_at(&v, &fx, 3);
    let key = notes(&fx)[3].2;
    let mut out = Vec::new();
    v.mouse(&down(x, y), VIEW, &fx.ctx(), &mut out);
    let s = sent(&out);
    assert!(
        s.iter().any(
            |m| matches!(m, ToEngine::Note { key: k, ms, .. } if *k == key && *ms == HOLD_MAX_MS)
        ),
        "{s:?}"
    );
    // For the clip's own track: another armed track must not take it.
    let track = v.track(&fx.ctx()).map(|t| t.id);
    assert!(track.is_some());
    assert!(
        s.iter()
            .all(|m| !matches!(m, ToEngine::Note { track: t, .. } if *t != track)),
        "{s:?}"
    );
    assert!(!s.iter().any(|m| matches!(m, ToEngine::NoteRelease { .. })));
    let mut out = Vec::new();
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, x, y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    let s = sent(&out);
    assert!(
        s.iter().any(|m| matches!(m, ToEngine::NoteRelease { key: k, min_ms } if *k == key && *min_ms == HOLD_MIN_MS)),
        "{s:?}"
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn dragging_a_note_moves_it_by_grid_and_semitones_in_one_op() {
    let d = tmpdir("move");
    let mut fx = demo(&d);
    fx.ui.grid = 0.5;
    let mut v = view(&fx);
    let before = notes(&fx);
    // The first chord's root (50 at beat 0).
    let i = before.iter().position(|n| n.2 == 50 && n.0 == 0.0).unwrap();
    let (x, y) = note_at(&v, &fx, i);
    let to = (x + v.ppb * 1.1, y - v.row_h * 2.0);
    let out = gesture!(v, fx, down(x, y), to, Mods::default());
    assert_eq!(ops(&out).len(), 1, "one Op per gesture");
    assert!(matches!(ops(&out)[0], Op::SetClip { .. }));
    let after = notes(&fx);
    assert_eq!(after.len(), before.len());
    assert!(after
        .iter()
        .any(|n| n.2 == 52 && (n.0 - 1.0).abs() < 1e-9 && n.1 == 3.75));
    // Alt copies: the original stays.
    let i = after.iter().position(|n| n.2 == 69 && n.0 == 0.0).unwrap();
    let (x, y) = note_at(&v, &fx, i);
    let out = gesture!(
        v,
        fx,
        with(down(x, y), false, false, true),
        (x + v.ppb * 4.0, y),
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    assert_eq!(ops(&out).len(), 1);
    let n2 = notes(&fx);
    assert_eq!(n2.len(), after.len() + 1);
    assert!(n2.iter().any(|n| n.2 == 69 && n.0 == 0.0));
    assert!(n2.iter().any(|n| n.2 == 69 && (n.0 - 4.0).abs() < 1e-9));
    // Shift keeps the move on one axis.
    let i = n2.iter().position(|n| n.2 == 72 && n.0 == 1.0).unwrap();
    let (x, y) = note_at(&v, &fx, i);
    gesture!(
        v,
        fx,
        with(down(x, y), true, false, false),
        (x + v.ppb * 2.0, y - v.row_h * 0.9),
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert!(notes(&fx)
        .iter()
        .any(|n| n.2 == 72 && (n.0 - 3.0).abs() < 1e-9));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn double_click_draws_a_note_of_the_last_length_and_drag_sets_it() {
    let d = tmpdir("draw");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let before = notes(&fx).len();
    let x = v.x_of(13.1);
    let y = v.y_of(62) + v.row_h * 0.5;
    let out = gesture!(
        v,
        fx,
        ms(
            MouseEv::Down {
                button: 1,
                double: true
            },
            x,
            y
        ),
        (x, y),
        Mods::default(),
    );
    assert_eq!(ops(&out).len(), 1);
    let n = notes(&fx);
    assert_eq!(n.len(), before + 1);
    assert!(n
        .iter()
        .any(|n| n.2 == 62 && (n.0 - 13.0).abs() < 1e-9 && (n.1 - 1.0).abs() < 1e-9));
    // Draw mode: click and drag the end to 2 beats.
    key(&mut v, &mut fx, text("d"));
    let x = v.x_of(14.0) + 1.0;
    let y = v.y_of(64) + v.row_h * 0.5;
    gesture!(v, fx, down(x, y), (v.x_of(16.0), y), Mods::default());
    assert!(notes(&fx)
        .iter()
        .any(|n| n.2 == 64 && (n.0 - 14.0).abs() < 1e-9 && (n.1 - 2.0).abs() < 1e-9));
    assert!((v.last_len - 2.0).abs() < 1e-9, "the length is remembered");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn scale_lock_snaps_drawn_notes() {
    let d = tmpdir("lock");
    let mut fx = demo(&d);
    fx.ui.scale = Some((2, "Minor".into()));
    fx.ui.scale_lock = true;
    let mut v = view(&fx);
    // F# is not in D minor: it becomes F or G.
    let x = v.x_of(13.0) + 2.0;
    let y = v.y_of(66) + v.row_h * 0.5;
    gesture!(
        v,
        fx,
        ms(
            MouseEv::Down {
                button: 1,
                double: true
            },
            x,
            y
        ),
        (x, y),
        Mods::default(),
    );
    let n = notes(&fx);
    assert!(!n.iter().any(|n| n.2 == 66));
    assert!(n
        .iter()
        .any(|n| (n.2 == 65 || n.2 == 67) && (n.0 - 13.0).abs() < 1e-9));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn edges_resize_notes() {
    let d = tmpdir("resize");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let n = notes(&fx);
    let i = n.iter().position(|n| n.2 == 69 && n.0 == 2.0).unwrap();
    let c = fx.clip(MELODY);
    let r = v.note_rect(c.start, &n[i]);
    // Right edge: from 4.0 to 5.0.
    gesture!(
        v,
        fx,
        down(r.right() - 2.0, r.cy()),
        (v.x_of(5.0), r.cy()),
        Mods::default()
    );
    let n = notes(&fx);
    assert!(n
        .iter()
        .any(|n| n.2 == 69 && n.0 == 2.0 && (n.1 - 3.0).abs() < 1e-9));
    // Left edge: the start moves, the end stays.
    let i = n.iter().position(|n| n.2 == 69 && n.0 == 2.0).unwrap();
    let r = v.note_rect(0.0, &n[i]);
    gesture!(
        v,
        fx,
        down(r.x + 2.0, r.cy()),
        (v.x_of(3.0), r.cy()),
        Mods::default()
    );
    assert!(notes(&fx)
        .iter()
        .any(|n| n.2 == 69 && (n.0 - 3.0).abs() < 1e-9 && (n.end() - 5.0).abs() < 1e-9));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_rubber_band_selects_and_right_drag_erases() {
    let d = tmpdir("band");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    // Around the first bar's chord (keys 50..57) only.
    let x0 = v.x_of(0.0) + 2.0;
    let y0 = v.y_of(58);
    let out = gesture!(
        v,
        fx,
        down(x0, y0),
        (v.x_of(0.5), v.y_of(49)),
        Mods::default()
    );
    assert!(ops(&out).is_empty());
    let n = notes(&fx);
    let mut keys: Vec<u8> = v.selection().iter().map(|&i| n[i].2).collect();
    keys.sort();
    assert_eq!(keys, vec![50, 53, 57]);
    let before = n.len();
    let (x, y) = note_at(&v, &fx, v.selection()[0]);
    let mut out = Vec::new();
    v.mouse(
        &ms(
            MouseEv::Down {
                button: 3,
                double: false,
            },
            x,
            y,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    // A right drag (a plain right click opens the note menu).
    v.mouse(&ms(MouseEv::Drag, x + 5.0, y), VIEW, &fx.ctx(), &mut out);
    v.mouse(
        &ms(MouseEv::Up { button: 3 }, x + 5.0, y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(v.note_menu.is_none());
    fx.apply(&out);
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(notes(&fx).len(), before - 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn keys_edit_the_selection() {
    let d = tmpdir("keys");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let n = notes(&fx);
    let i = n.iter().position(|n| n.2 == 69 && n.0 == 0.0).unwrap();
    let (x, y) = note_at(&v, &fx, i);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    let sel_key = |v: &EditView, fx: &Fx| notes(fx)[v.selection()[0]];
    // Up: a semitone; Shift+Up: an octave.
    let out = key(&mut v, &mut fx, KeyEvent::key(Key::Up));
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(sel_key(&v, &fx).2, 70);
    key(&mut v, &mut fx, kshift(KeyEvent::key(Key::Down)));
    assert_eq!(sel_key(&v, &fx).2, 58);
    // Right: by the grid (a sixteenth); Alt+Right: longer by the grid.
    key(&mut v, &mut fx, KeyEvent::key(Key::Right));
    assert!((sel_key(&v, &fx).0 - 0.25).abs() < 1e-9);
    key(&mut v, &mut fx, kalt(KeyEvent::key(Key::Right)));
    assert!((sel_key(&v, &fx).1 - 1.25).abs() < 1e-9);
    // Ctrl+Up: louder.
    let vel = sel_key(&v, &fx).3;
    key(&mut v, &mut fx, kctrl(KeyEvent::key(Key::Up)));
    assert_eq!(sel_key(&v, &fx).3, (vel + 8).min(127));
    // Q: back on the grid.
    key(&mut v, &mut fx, text("q"));
    assert!(sel_key(&v, &fx).0.abs() < 1e-9 || (sel_key(&v, &fx).0 - 0.25).abs() < 1e-9);
    // Ctrl+D duplicates after the selection; Delete removes.
    let before = notes(&fx).len();
    key(&mut v, &mut fx, kctrl(text("d")));
    assert_eq!(notes(&fx).len(), before + 1);
    key(&mut v, &mut fx, KeyEvent::key(Key::Delete));
    assert_eq!(notes(&fx).len(), before);
    // Copy and paste at the play position.
    key(&mut v, &mut fx, KeyEvent::key(Key::Tab));
    assert_eq!(v.selection().len(), 1);
    key(&mut v, &mut fx, kctrl(text("c")));
    fx.st.beat = 30.0;
    key(&mut v, &mut fx, kctrl(text("v")));
    let n = notes(&fx);
    assert_eq!(n.len(), before + 1);
    assert!(n.iter().any(|n| (n.0 - 30.0).abs() < 1e-9));
    // Numbers choose the grid, T makes it a triplet.
    key(&mut v, &mut fx, text("4"));
    assert_eq!(fx.ui.grid, 0.5);
    key(&mut v, &mut fx, text("t"));
    assert!((fx.ui.grid - 1.0 / 3.0).abs() < 1e-9);
    // Shift+Q opens the quantize strip, Escape closes it.
    key(&mut v, &mut fx, kshift(text("Q")));
    assert!(v.qstrip);
    key(&mut v, &mut fx, KeyEvent::key(Key::Escape));
    assert!(!v.qstrip);
    // Keys the view leaves to the frame.
    let mut out = Vec::new();
    assert!(!v.key(&text(" "), &fx.ctx(), &mut out));
    assert!(!v.key(&text("r"), &fx.ctx(), &mut out));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn transpose_follows_the_scale_when_locked() {
    let d = tmpdir("tscale");
    let mut fx = demo(&d);
    fx.ui.scale = Some((2, "Minor".into()));
    fx.ui.scale_lock = true;
    let mut v = view(&fx);
    let n = notes(&fx);
    // A (69) up in D minor is A# (70, B flat): in the scale.
    let i = n.iter().position(|n| n.2 == 69 && n.0 == 0.0).unwrap();
    let (x, y) = note_at(&v, &fx, i);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    key(&mut v, &mut fx, KeyEvent::key(Key::Up));
    assert_eq!(notes(&fx)[v.selection()[0]].2, 70);
    // B flat up: C (72), B is not in the scale.
    key(&mut v, &mut fx, KeyEvent::key(Key::Up));
    assert_eq!(notes(&fx)[v.selection()[0]].2, 72);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn split_join_legato_humanize() {
    let d = tmpdir("split");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let n = notes(&fx);
    let i = n.iter().position(|n| n.2 == 67 && n.0 == 12.0).unwrap();
    let (x, y) = note_at(&v, &fx, i);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    fx.st.beat = 13.0;
    let before = notes(&fx).len();
    key(&mut v, &mut fx, text("s"));
    assert_eq!(notes(&fx).len(), before + 1);
    assert_eq!(v.selection().len(), 2, "both halves stay selected");
    key(&mut v, &mut fx, text("j"));
    assert_eq!(notes(&fx).len(), before);
    // Ctrl+click splits at the click.
    let n = notes(&fx);
    let i = n.iter().position(|n| n.2 == 67 && n.0 == 12.0).unwrap();
    let c = fx.clip(MELODY);
    let r = v.note_rect(c.start, &n[i]);
    let mut out = Vec::new();
    v.mouse(
        &with(down(v.x_of(14.0), r.cy()), false, true, false),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, v.x_of(14.0), r.cy()),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    assert_eq!(notes(&fx).len(), before + 1);
    assert!(notes(&fx)
        .iter()
        .any(|n| n.2 == 67 && (n.0 - 14.0).abs() < 1e-9));
    // G and H make one Op each (on every note: nothing selected).
    v.sel.clear();
    let out = key(&mut v, &mut fx, text("g"));
    assert_eq!(ops(&out).len(), 1);
    let out = key(&mut v, &mut fx, text("h"));
    assert_eq!(ops(&out).len(), 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn lanes_draw_freehand_lines_and_erase() {
    let d = tmpdir("lanes");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let (_, _, area) = v
        .geo
        .lanes
        .iter()
        .copied()
        .find(|l| l.0 == CC_PITCHBEND)
        .unwrap();
    // Freehand over beats 2..6 at the top: pitch bend near +1.
    let y = area.y + 4.0;
    let out = gesture!(
        v,
        fx,
        down(v.x_of(2.0), y),
        (v.x_of(6.0), y),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1);
    let c = fx.clip(MELODY);
    let l = c.midi().unwrap().lane(CC_PITCHBEND).unwrap();
    let inside: Vec<_> = l.points.iter().filter(|p| p.0 > 2.5 && p.0 < 5.5).collect();
    assert!(!inside.is_empty() && inside.iter().all(|p| p.1 > 0.9));
    // Right drag erases.
    let mut out = Vec::new();
    v.mouse(
        &ms(
            MouseEv::Down {
                button: 3,
                double: false,
            },
            v.x_of(2.0),
            y,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    v.mouse(
        &ms(MouseEv::Drag, v.x_of(6.0), y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    v.mouse(
        &ms(MouseEv::Up { button: 3 }, v.x_of(6.0), y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    let c = fx.clip(MELODY);
    let l = c.midi().unwrap().lane(CC_PITCHBEND).unwrap();
    assert!(!l.points.iter().any(|p| p.0 > 2.5 && p.0 < 5.5));
    // Shift+drag: a line in the mod wheel lane from 0 to 1.
    let (_, _, area) = v.geo.lanes.iter().copied().find(|l| l.0 == 1).unwrap();
    gesture!(
        v,
        fx,
        with(down(v.x_of(8.0), area.bottom() - 4.0), true, false, false),
        (v.x_of(12.0), area.y + 4.0),
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    let c = fx.clip(MELODY);
    let l = c.midi().unwrap().lane(1).unwrap();
    let mid = l.points.iter().find(|p| (p.0 - 10.0).abs() < 0.07).unwrap();
    assert!(
        (mid.1 - 0.5).abs() < 0.08,
        "the line passes the middle: {mid:?}"
    );
    // Velocity line over all notes of bar 3 (nothing selected).
    v.sel.clear();
    let (_, _, area) = v
        .geo
        .lanes
        .iter()
        .copied()
        .find(|l| l.0 == LANE_VEL)
        .unwrap();
    gesture!(
        v,
        fx,
        with(down(v.x_of(8.0), area.bottom() - 4.0), true, false, false),
        (v.x_of(12.0), area.y + 4.0),
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    let n = notes(&fx);
    let a = n.iter().find(|n| n.0 == 8.0).unwrap().3;
    let b = n.iter().find(|n| n.0 == 11.0).unwrap().3;
    assert!(a < 20 && b > 85, "velocities rise along the line: {a} {b}");
    let _ = std::fs::remove_dir_all(d);
}

/// POLY AT (1.4.1): drawing in the lane writes the pressure of the
/// selected note's key only.
#[test]
fn the_poly_at_lane_draws_the_selected_notes_key() {
    let d = tmpdir("poly");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    v.lanes = vec![crate::model::CC_POLY];
    let mut out = Vec::new();
    // Another size makes it lay out again (with the lane).
    v.mouse(
        &ms(MouseEv::Move, 2.0, 2.0),
        R::new(0.0, 0.0, 1366.0, 701.0),
        &fx.ctx(),
        &mut out,
    );
    v.mouse(&ms(MouseEv::Move, 2.0, 2.0), VIEW, &fx.ctx(), &mut out);
    let n0 = notes(&fx)[0];
    v.sel = vec![0];
    let (_, _, area) = v
        .geo
        .lanes
        .iter()
        .copied()
        .find(|l| l.0 == crate::model::CC_POLY)
        .unwrap();
    let y = area.y + 4.0;
    let sel = v.sel.clone();
    gesture!(
        v,
        fx,
        down(v.x_of(n0.0), y),
        (v.x_of(n0.0 + 0.5), y),
        Mods::default()
    );
    v.sel = sel;
    let c = fx.clip(MELODY);
    let t = c.midi().unwrap();
    let l = t.poly_lane(n0.2).expect("the key's pressure");
    assert!(!l.points.is_empty() && l.points.iter().all(|p| p.1 > 0.9));
    assert_eq!(
        t.cc.iter()
            .filter(|l| l.cc == crate::model::CC_POLY)
            .count(),
        1,
        "only that key"
    );
    assert!(
        t.lane(crate::model::CC_POLY).is_none(),
        "no plain lane left"
    );
    // It is written apart (1.4.0 opens the file) and reads back.
    let json = serde_json::to_string(t).unwrap();
    assert!(json.contains("\"poly\""), "{json}");
    let back: crate::model::MidiTake = serde_json::from_str(&json).unwrap();
    assert_eq!(back.cc.len(), t.cc.len());
    assert_eq!(
        back.poly_lane(n0.2).map(|l| l.points.len()),
        Some(l.points.len())
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn lanes_are_added_and_removed() {
    let d = tmpdir("lanes2");
    let fx = demo(&d);
    let mut v = view(&fx);
    let n = v.lanes.len();
    v.add_lane(None);
    assert_eq!(v.lanes.len(), n + 1);
    let mut out = Vec::new();
    v.mouse(
        &ms(MouseEv::Move, 2.0, 2.0),
        R::new(0.0, 0.0, 1366.0, 701.0),
        &fx.ctx(),
        &mut out,
    );
    let (_, label, _) = v.geo.lanes[0];
    v.mouse(
        &down(label.right() - 10.0, label.y + 10.0),
        R::new(0.0, 0.0, 1366.0, 701.0),
        &fx.ctx(),
        &mut out,
    );
    assert_eq!(v.lanes.len(), n);
    let names: Vec<String> = [1u8, CC_PITCHBEND, 70, 129, LANE_VEL]
        .iter()
        .map(|&c| lane_name(c, &[]))
        .collect();
    assert_eq!(
        names,
        vec![
            "MOD WHEEL",
            "PITCH BEND",
            "K1 (CC 70)",
            "PRESSURE",
            "VELOCITY"
        ]
    );
    // The instrument's knob names.
    let knobs = crate::plugins::find("nirusvartsynth").unwrap().hw_knobs;
    if !knobs.is_empty() {
        assert!(lane_name(70, knobs).starts_with("K1 "));
        assert!(!lane_name(70, knobs).contains("CC"));
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn header_controls_change_the_shared_state() {
    let d = tmpdir("header");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let find = |v: &EditView, hw: Hw| v.geo.items.iter().find(|i| i.0 == hw).unwrap().1;
    let r = find(&v, Hw::Scale);
    let out = gesture!(
        v,
        fx,
        down(r.cx(), r.cy()),
        (r.cx(), r.cy()),
        Mods::default()
    );
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Ui(UiChange::Scale(Some(_))))));
    assert!(fx.ui.scale.is_some());
    let r = find(&v, Hw::Root);
    gesture!(
        v,
        fx,
        down(r.cx(), r.cy()),
        (r.cx(), r.cy()),
        Mods::default()
    );
    assert_eq!(fx.ui.scale.as_ref().unwrap().0, 1);
    let r = find(&v, Hw::Lock);
    gesture!(
        v,
        fx,
        down(r.cx(), r.cy()),
        (r.cx(), r.cy()),
        Mods::default()
    );
    assert!(fx.ui.scale_lock);
    let r = find(&v, Hw::Grid);
    gesture!(
        v,
        fx,
        down(r.cx(), r.cy()),
        (r.cx(), r.cy()),
        Mods::default()
    );
    assert_eq!(fx.ui.grid, 0.125, "a click makes the grid finer");
    let r = find(&v, Hw::Ghosts);
    gesture!(
        v,
        fx,
        down(r.cx(), r.cy()),
        (r.cx(), r.cy()),
        Mods::default()
    );
    assert!(!fx.ui.ghosts);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_view_shows_its_edit_until_the_engine_has_it() {
    let d = tmpdir("pending");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let (x, y) = note_at(&v, &fx, 0);
    v.mouse(&down(x, y), VIEW, &fx.ctx(), &mut Vec::new());
    let mut out = Vec::new();
    v.key(&KeyEvent::key(Key::Delete), &fx.ctx(), &mut out);
    let before = notes(&fx).len();
    // Not applied yet: the view draws its own copy.
    let shown = v.take(&fx.ctx()).unwrap().notes.len();
    assert_eq!(shown, before - 1);
    fx.apply(&out);
    assert_eq!(v.take(&fx.ctx()).unwrap().notes.len(), before - 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn zoom_and_scroll() {
    let d = tmpdir("zoom");
    let fx = demo(&d);
    let mut v = view(&fx);
    let x = v.geo.roll.cx();
    let b = v.beat_at(x);
    let p0 = v.ppb;
    let mut out = Vec::new();
    v.mouse(
        &with(
            ms(MouseEv::Wheel { dx: 0.0, dy: 1.0 }, x, v.geo.roll.cy()),
            false,
            true,
            false,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(v.ppb > p0);
    assert!(
        (v.beat_at(x) - b).abs() < 1e-3,
        "the beat under the pointer stays"
    );
    let r0 = v.row_h;
    v.mouse(
        &with(
            ms(MouseEv::Wheel { dx: 0.0, dy: 1.0 }, x, v.geo.roll.cy()),
            true,
            true,
            false,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(v.row_h > r0);
    let s0 = v.scroll_rows;
    v.mouse(
        &ms(MouseEv::Wheel { dx: 0.0, dy: -1.0 }, x, v.geo.roll.cy()),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(v.scroll_rows > s0 || s0 >= 127.0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn takes_switch_with_brackets() {
    let d = tmpdir("takes");
    let mut fx = demo(&d);
    fx.ui.edit_clip = Some(AUDIO);
    let mut v = view(&fx);
    assert!(v.geo.items.iter().any(|i| i.0 == Hw::TakeNext));
    key(&mut v, &mut fx, text("]"));
    assert_eq!(fx.clip(AUDIO).take, 1);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn audio_trims_fades_gain_and_split() {
    let d = tmpdir("audio");
    let mut fx = demo(&d);
    fx.ui.edit_clip = Some(AUDIO);
    // Exact frames here (zero crossings have a test of their own).
    fx.ui.zero = false;
    let mut v = view(&fx);
    assert!(v.geo.audio);
    let ctx_rate = fx.tm.rate;
    let c = fx.clip(AUDIO);
    let y = v.geo.roll.y + v.geo.roll.h * 0.7;
    // Trim the start by a beat (72 BPM: 40000 frames).
    let xs = v.x_of(c.start);
    let ctx = fx.ctx();
    assert_eq!(v.audio_grab(&ctx, xs + 1.0, y), Some(AudioGrab::TrimStart));
    let out = gesture!(v, fx, down(xs + 1.0, y), (v.x_of(5.0), y), Mods::default());
    assert_eq!(ops(&out).len(), 1);
    let c2 = fx.clip(AUDIO);
    let per_beat = ctx_rate * 60.0 / 72.0;
    assert!((c2.start - 5.0).abs() < 1e-6);
    assert_eq!(c2.audio().unwrap().src, 48000 + per_beat as u64);
    let ClipData::Audio {
        frames,
        fade_in,
        takes,
        ..
    } = &c2.data
    else {
        panic!()
    };
    assert_eq!(*frames, 48000 * 9 - per_beat as u64);
    assert_eq!(takes[1].src, 96000 + per_beat as u64, "every take moves");
    let fi0 = *fade_in;
    // The fade-in handle at the top.
    let xfi = v.x_of_frame(&fx.ctx(), &c2, fi0 as f64);
    let top = v.geo.roll.y + 6.0;
    let ctx = fx.ctx();
    assert_eq!(v.audio_grab(&ctx, xfi, top), Some(AudioGrab::FadeIn));
    gesture!(v, fx, down(xfi, top), (xfi + 40.0, top), Mods::default());
    let ClipData::Audio { fade_in, .. } = &fx.clip(AUDIO).data else {
        panic!()
    };
    assert!(*fade_in > fi0);
    // The gain line.
    let gy = v.gain_y(-3.0);
    let gx = v.x_of(8.0);
    let ctx = fx.ctx();
    assert_eq!(v.audio_grab(&ctx, gx, gy), Some(AudioGrab::Gain));
    gesture!(v, fx, down(gx, gy), (gx, v.gain_y(0.0)), Mods::default());
    let ClipData::Audio { gain_db, .. } = &fx.clip(AUDIO).data else {
        panic!()
    };
    assert!(gain_db.abs() < 0.3, "gain {gain_db}");
    // Up/Down change the gain by a dB.
    key(&mut v, &mut fx, KeyEvent::key(Key::Down));
    let ClipData::Audio { gain_db, .. } = &fx.clip(AUDIO).data else {
        panic!()
    };
    assert!((gain_db + 1.0).abs() < 0.3);
    // Ctrl+click splits there; S at the play position.
    let mut out = Vec::new();
    v.mouse(
        &with(down(v.x_of(8.0), y), false, true, false),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(out.iter().any(|a| matches!(a, Action::Op(Op::SplitClips { ids, at }) if ids == &vec![AUDIO] && (*at - 8.0).abs() < 1e-9)));
    fx.st.beat = 7.0;
    let out = key(&mut v, &mut fx, text("s"));
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Op(Op::SplitClips { .. }))));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_playhead_turns_the_page_while_following() {
    let d = tmpdir("follow");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    v.zoom_x(4.0, v.geo.roll.x);
    fx.st.playing = true;
    fx.st.beat = 30.0;
    let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let drawn = v.overlay(&mut c, VIEW, &fx.ctx());
    assert!(drawn.is_empty());
    assert!(v.needs_draw());
    v.draw(&mut c, VIEW, &fx.ctx());
    assert!(!v.needs_draw());
    let drawn = v.overlay(&mut c, VIEW, &fx.ctx());
    assert_eq!(drawn.len(), 1);
    let x = v.x_of(30.0);
    assert!(x > v.geo.roll.x && x < v.geo.roll.right());
    let _ = std::fs::remove_dir_all(d);
}

// ----- Live -----

fn live_keys(fx: &Fx, lv: &mut LiveView, k: KeyEvent) -> Vec<Action> {
    let mut out = Vec::new();
    assert!(lv.key(&k, &fx.ctx(), &mut out), "{k:?}");
    out
}

fn sent(out: &[Action]) -> Vec<ToEngine> {
    out.iter()
        .filter_map(|a| match a {
            Action::Send(m) => Some(m.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn live_keys_send_live_commands() {
    let d = tmpdir("livekeys");
    let mut fx = demo(&d);
    fx.st.part = 0;
    fx.st.next_part = 1;
    let mut lv = LiveView::new();
    let live = |cmd| ToEngine::Live { cmd };
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, KeyEvent::key(Key::Right))),
        vec![live(LiveCmd::Next)]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, KeyEvent::key(Key::PageDown))),
        vec![live(LiveCmd::Next)]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, KeyEvent::key(Key::Left))),
        vec![live(LiveCmd::Prev)]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, KeyEvent::key(Key::Enter))),
        vec![live(LiveCmd::Go { index: 1 })]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, text("h"))),
        vec![live(LiveCmd::Hold)]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, text("r"))),
        vec![live(LiveCmd::Record { on: true })]
    );
    fx.st.live_recording = true;
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, text("r"))),
        vec![live(LiveCmd::Record { on: false })]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, text("3"))),
        vec![live(LiveCmd::Go { index: 2 })]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, text(" "))),
        vec![ToEngine::Transport {
            cmd: TransportCmd::Toggle
        }]
    );
    let f3 = KeyEvent {
        sym: 0xffc0,
        ..Default::default()
    };
    // F3 is the Mix view in Live too (the frame takes it), never panic.
    let mut out = Vec::new();
    assert!(!lv.key(&f3, &fx.ctx(), &mut out));
    assert!(out.is_empty());
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, kctrl(KeyEvent::key(Key::Escape)))),
        vec![ToEngine::Panic]
    );
    // A part that does not exist, and keys left to the frame.
    let mut out = Vec::new();
    assert!(!lv.key(&text("9"), &fx.ctx(), &mut out));
    assert!(!lv.key(&kctrl(text("s")), &fx.ctx(), &mut out));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn live_mode_follows_the_view_and_tiles_go() {
    let d = tmpdir("livemouse");
    let mut fx = demo(&d);
    let mut lv = LiveView::new();
    let mut out = Vec::new();
    lv.shown(true, &fx.ctx(), &mut out);
    lv.shown(false, &fx.ctx(), &mut out);
    assert_eq!(
        sent(&out),
        vec![
            ToEngine::Live {
                cmd: LiveCmd::Mode { on: true }
            },
            ToEngine::Live {
                cmd: LiveCmd::Mode { on: false }
            }
        ]
    );
    let r = R::new(0.0, 0.0, 1366.0, 700.0);
    let g = LiveView::layout(r, 4);
    assert_eq!(g.tiles.len(), 4);
    for (i, t) in g.tiles.iter().enumerate() {
        assert_eq!(LiveView::hit(r, 4, t.cx(), t.cy()), Some(LiveHit::Part(i)));
        assert!(t.bottom() <= r.bottom() + 0.5, "tile {i} inside");
    }
    let rec = g.buttons.iter().find(|b| b.0 == LiveHit::Record).unwrap().1;
    let mut out = Vec::new();
    lv.mouse(&down(rec.cx(), rec.cy()), r, &fx.ctx(), &mut out);
    assert_eq!(
        sent(&out),
        vec![ToEngine::Live {
            cmd: LiveCmd::Record { on: true }
        }]
    );
    let t = g.tiles[3];
    let mut out = Vec::new();
    lv.mouse(&down(t.cx(), t.cy()), r, &fx.ctx(), &mut out);
    assert_eq!(
        sent(&out),
        vec![ToEngine::Live {
            cmd: LiveCmd::Go { index: 3 }
        }]
    );
    // The pending change reads as a bar number.
    fx.st.part = 0;
    fx.st.next_part = 1;
    fx.st.change_at = Some(16.0);
    assert_eq!(
        LiveView::pending_text(&fx.ctx()).as_deref(),
        Some("BUILD AT BAR 5")
    );
    // The countdown to the next part: none while stopped or holding.
    assert_eq!(LiveView::bars_to_next(&fx.ctx()), None);
    fx.st.playing = true;
    fx.st.beat = 13.0;
    assert_eq!(LiveView::bars_to_next(&fx.ctx()), Some(1));
    fx.st.change_at = None;
    assert_eq!(LiveView::bars_to_next(&fx.ctx()), None);
    fx.st.part = 3;
    fx.st.beat = 66.0;
    assert_eq!(LiveView::bars_to_next(&fx.ctx()), Some(4));
    let _ = std::fs::remove_dir_all(d);
}

// ----- pictures and draw time -----

/// Draw `view` like the frame does (a top bar and a status line around
/// it) and save a PNG.
pub(crate) fn shot(view: &mut dyn View, fx: &Fx, w: f32, h: f32, scale: f32, path: &Path) {
    let mut pm = tiny_skia::Pixmap::new((w * scale) as u32, (h * scale) as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, scale, &mut fonts);
    let pal = &fx.pal;
    c.rect(R::new(0.0, 0.0, w, h), pal.chassis, 1.0);
    c.rect(R::new(0.0, 40.0, w, 1.0), pal.edge, 1.0);
    c.rect(R::new(0.0, h - 24.0, w, 1.0), pal.edge, 1.0);
    let r = R::new(0.0, 41.0, w, h - 65.0);
    let ctx = fx.ctx();
    view.draw(&mut c, r, &ctx);
    view.overlay(&mut c, r, &ctx);
    let hint = view.hint(&ctx);
    c.text(
        niruaudio::gui::canvas::Face::Sans,
        10.5,
        10.0,
        h - 19.0,
        niruaudio::gui::canvas::Align::Left,
        pal.label,
        1.0,
        &hint,
    );
    pm.save_png(path).expect("png");
}

#[test]
fn pictures() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let d = tmpdir("shots");
    let mut fx = demo(&d);
    fx.ui.scale = Some((2, "Minor".into()));
    fx.st.playing = true;
    fx.st.beat = 10.5;
    fx.st.cpu = 0.07;
    for theme in ["niru-noir", "niru-carl-larsson"] {
        fx.theme(theme);
        let short = if theme == "niru-noir" {
            "noir"
        } else {
            "light"
        };
        for (w, h, scale) in [
            (1366.0, 768.0, 1.0),
            (1920.0, 1080.0, 1.0),
            (1366.0, 768.0, 2.0),
        ] {
            let tag = format!("{short}-{}x{}@{}", w as u32, h as u32, scale as u32);
            // The melody with a selection.
            fx.ui.edit_clip = Some(MELODY);
            let mut v = EditView::new();
            let mut o = Vec::new();
            v.mouse(
                &ms(MouseEv::Move, 1.0, 50.0),
                R::new(0.0, 41.0, w, h - 65.0),
                &fx.ctx(),
                &mut o,
            );
            let n = notes(&fx);
            let i = n.iter().position(|n| n.2 == 76).unwrap();
            let (x, y) = note_at(&v, &fx, i);
            v.mouse(
                &down(x, y),
                R::new(0.0, 41.0, w, h - 65.0),
                &fx.ctx(),
                &mut o,
            );
            v.mouse(
                &ms(MouseEv::Up { button: 1 }, x, y),
                R::new(0.0, 41.0, w, h - 65.0),
                &fx.ctx(),
                &mut o,
            );
            v.hover = None;
            if w > 1500.0 {
                v.qstrip = true;
            }
            shot(
                &mut v,
                &fx,
                w,
                h,
                scale,
                &out.join(format!("edit-midi-{tag}.png")),
            );
            // Drums with named keys.
            fx.ui.edit_clip = Some(BEAT);
            let mut v = EditView::new();
            shot(
                &mut v,
                &fx,
                w,
                h,
                scale,
                &out.join(format!("edit-drums-{tag}.png")),
            );
            // Audio.
            fx.ui.edit_clip = Some(AUDIO);
            let mut v = EditView::new();
            shot(
                &mut v,
                &fx,
                w,
                h,
                scale,
                &out.join(format!("edit-audio-{tag}.png")),
            );
            // Live: Build holding, Core pending, recording.
            fx.st.part = 1;
            fx.st.next_part = 2;
            fx.st.beat = 26.5;
            fx.st.change_at = Some(32.0);
            fx.st.live_recording = true;
            fx.st.rec_seconds = 83.4;
            fx.st.live = true;
            let mut lv = LiveView::new();
            shot(
                &mut lv,
                &fx,
                w,
                h,
                scale,
                &out.join(format!("live-{tag}.png")),
            );
            fx.st.live_recording = false;
            fx.st.change_at = None;
            fx.st.part = 0;
            fx.st.next_part = 1;
            fx.st.beat = 10.5;
            fx.st.mirror = if scale > 1.0 {
                "FOLLOWING othala +0.3 ms".into()
            } else {
                String::new()
            };
            let mut lv = LiveView::new();
            shot(
                &mut lv,
                &fx,
                w,
                h,
                scale,
                &out.join(format!("live-idle-{tag}.png")),
            );
            fx.st.mirror.clear();
            // The setlist band, show mode and the CPU warning.
            fx.setlist = demo_setlist();
            fx.st.show = true;
            fx.st.cpu_peak = 0.78;
            fx.st.playing = true;
            let mut lv = LiveView::new();
            shot(
                &mut lv,
                &fx,
                w,
                h,
                scale,
                &out.join(format!("live-setlist-{tag}.png")),
            );
            // The big stage view.
            fx.st.cpu_peak = 0.2;
            fx.st.part = 1;
            fx.st.next_part = 2;
            fx.st.beat = 26.5;
            let mut lv = LiveView::new();
            let mut o = Vec::new();
            lv.key(&KeyEvent::text("v"), &fx.ctx(), &mut o);
            shot(
                &mut lv,
                &fx,
                w,
                h,
                scale,
                &out.join(format!("live-big-{tag}.png")),
            );
            fx.setlist = Default::default();
            fx.st.show = false;
            fx.st.part = 0;
            fx.st.next_part = 1;
            fx.st.beat = 10.5;
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

fn demo_setlist() -> crate::ipc::SetlistInfo {
    let song = |n: &str| crate::ipc::SongInfo {
        name: n.into(),
        dir: PathBuf::from(format!("/music/{n}")),
        missing: false,
    };
    crate::ipc::SetlistInfo {
        songs: vec![
            song("Ash Procession"),
            song("Night Drive"),
            song("Salt Cistern"),
            song("Lanternless"),
        ],
        current: Some(1),
        ready: Some(2),
        loading: None,
    }
}

#[test]
fn live_setlist_keys_band_and_show_lock() {
    use crate::ipc::SetlistCmd;
    let d = tmpdir("livesetlist");
    let mut fx = demo(&d);
    fx.setlist = demo_setlist();
    let mut lv = LiveView::new();
    let song = |cmd| ToEngine::Setlist { cmd };
    let shift = |k: Key| {
        let mut e = KeyEvent::key(k);
        e.shift = true;
        e
    };
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, shift(Key::Right))),
        vec![song(SetlistCmd::Next)]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, shift(Key::PageUp))),
        vec![song(SetlistCmd::Prev)]
    );
    // Right alone is still the next part.
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, KeyEvent::key(Key::Right))),
        vec![ToEngine::Live { cmd: LiveCmd::Next }]
    );
    assert_eq!(
        sent(&live_keys(&fx, &mut lv, KeyEvent::text("g"))),
        vec![ToEngine::GoodMarker]
    );
    // The band: its left opens the setlist, its right goes on.
    let r = VIEW;
    let g = LiveView::layout_with(r, fx.p.parts.len(), true);
    let b = g.band.unwrap();
    assert!(g.now.y > b.bottom());
    let mut out = Vec::new();
    lv.mouse(&down(b.right() - 20.0, b.cy()), r, &fx.ctx(), &mut out);
    assert_eq!(sent(&out), vec![song(SetlistCmd::Next)]);
    // Show mode keys (after the changed keys are mapped back).
    let ctrl = |c: char| {
        let mut e = KeyEvent::text(&c.to_string());
        e.ctrl = true;
        e
    };
    use crate::ui::app::show_locked_key;
    assert!(show_locked_key(&KeyEvent::key(Key::Delete)).is_some());
    assert!(show_locked_key(&ctrl('z')).is_some());
    assert!(show_locked_key(&ctrl('o')).is_some());
    assert!(show_locked_key(&KeyEvent::text("n")).is_some());
    assert!(show_locked_key(&KeyEvent::text(" ")).is_none());
    assert!(show_locked_key(&KeyEvent::key(Key::Right)).is_none());
    assert!(show_locked_key(&ctrl('s')).is_none(), "saving stays");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn draw_time_with_2000_notes() {
    let d = tmpdir("perf");
    let mut fx = demo(&d);
    let mut notes = Vec::new();
    let mut seed: u32 = 7;
    for i in 0..2000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let k = 40 + (seed >> 26) as u8;
        notes.push(Note(
            i as f64 * 0.0625,
            0.25,
            k,
            40 + (seed >> 25 & 63) as u8,
            0,
        ));
    }
    let cc: Vec<(f64, f32)> = (0..2000)
        .map(|i| (i as f64 * 0.0625, (i % 100) as f32 / 100.0))
        .collect();
    let id = fx.p.new_id();
    let t = Arc::make_mut(&mut fx.p.tracks[1]);
    t.clips.push(Arc::new(midi_clip(
        id,
        32.0,
        128.0,
        "many",
        notes,
        vec![CcLane {
            cc: 1,
            key: None,
            points: cc,
        }],
    )));
    fx.ui.edit_clip = Some(id);
    fx.st.beat = 40.0;
    for (w, h, scale) in [(1920.0f32, 1080.0f32, 1.0f32), (1920.0, 1080.0, 2.0)] {
        let mut pm = tiny_skia::Pixmap::new((w * scale) as u32, (h * scale) as u32).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, scale, &mut fonts);
        let mut v = EditView::new();
        let r = R::new(0.0, 0.0, w, h);
        v.draw(&mut c, r, &fx.ctx());
        // The fastest of the runs: a busy test host only adds to a run.
        let n = 10;
        let ms = (0..n)
            .map(|_| {
                let t0 = std::time::Instant::now();
                v.draw(&mut c, r, &fx.ctx());
                t0.elapsed().as_secs_f64() * 1000.0
            })
            .fold(f64::MAX, f64::min);
        let t1 = std::time::Instant::now();
        for _ in 0..n {
            v.overlay(&mut c, r, &fx.ctx());
        }
        let oms = t1.elapsed().as_secs_f64() * 1000.0 / n as f64;
        eprintln!("edit view, 2000 notes, {w}x{h} @{scale}: draw {ms:.2} ms, overlay {oms:.3} ms");
        assert!(ms < 150.0, "draw took {ms:.1} ms");
    }
    let _ = std::fs::remove_dir_all(d);
}

// ----- drum mode (HITS) -----

/// A NIRUSAMPLE track playing one drum (trigger Drum), with a clip at
/// 16..32 when `clip` is Some (its id).
fn drum_track(fx: &mut Fx, id: u32, name: &str, color: u8, clip: Option<u32>) {
    let mut t = track(id, name, TrackKind::Instrument, Some("nirusample"), color);
    if let Some(s) = t.instrument.as_mut() {
        s.state = "format = \"nirusample\"\n\n[params]\ntrigger = \"Drum\"\n".into();
    }
    if let Some(c) = clip {
        t.clips
            .push(Arc::new(midi_clip(c, 16.0, 16.0, name, vec![], vec![])));
    }
    fx.p.tracks.push(Arc::new(t));
}

/// The centre of the cell at `beat` in the row of (track, key).
fn cell(v: &EditView, fx: &Fx, track: u32, key: u8, beat: f64) -> (f32, f32) {
    let rows = v.drum_rows(&fx.ctx());
    let n = rows.len();
    let i = rows
        .iter()
        .position(|r| r.track == track && r.key == key)
        .unwrap_or_else(|| panic!("no row {track}/{key} in {rows:?}"));
    let y = v.drum_row_y(i, n) + v.drum_row_h(n) / 2.0;
    let x = v.x_of(beat) + v.ppb * fx.ui.grid as f32 * 0.4;
    (x, y)
}

fn beat_fx(name: &str) -> (Fx, EditView) {
    let d = tmpdir(name);
    let mut fx = demo(&d);
    fx.ui.edit_clip = Some(BEAT);
    fx.ui.track = Some(3);
    let v = view(&fx);
    (fx, v)
}

fn hits_of(fx: &Fx, clip: u32, key: u8) -> Vec<Note> {
    fx.clip(clip)
        .midi()
        .unwrap()
        .notes
        .iter()
        .filter(|n| n.2 == key)
        .copied()
        .collect()
}

#[test]
fn drum_tracks_open_in_hits_by_themselves() {
    let (fx, v) = beat_fx("drum-auto");
    assert!(v.geo.hits, "NIRUDRUMS shows hits");
    let rows = v.drum_rows(&fx.ctx());
    let kick = rows.iter().find(|r| r.key == 36).expect("a kick row");
    assert!(kick.name.contains("KICK"), "{kick:?}");
    // A melody stays a piano roll; NIRUPULSE and NIRUSAMPLE slices or
    // drums are hits.
    let mut fx = fx;
    fx.ui.edit_clip = Some(MELODY);
    assert!(!view(&fx).geo.hits);
    let p = track(9, "PULSE", TrackKind::Instrument, Some("nirupulse"), 0);
    assert!(p.hits());
    let mut s = track(8, "S", TrackKind::Instrument, Some("nirusample"), 0);
    assert!(!s.hits());
    s.instrument.as_mut().unwrap().state = "[params]\nmode = \"Slice\"\n".into();
    assert!(s.hits());
}

#[test]
fn a_click_draws_a_hit_one_grid_long_and_a_click_on_it_deletes_it() {
    let (mut fx, mut v) = beat_fx("drum-click");
    v.vel_human = false; // 1.17: a fixed VEL (HUMAN is tested on its own)
    let grid = fx.ui.grid;
    assert!(hits_of(&fx, BEAT, 37).is_empty());
    let (x, y) = cell(&v, &fx, 3, 37, 17.0);
    let out = gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(ops(&out).len(), 1, "{out:?}");
    let h = hits_of(&fx, BEAT, 37);
    assert_eq!(h.len(), 1);
    assert_eq!((h[0].0, h[0].1, h[0].3), (1.0, grid, super::drum::HIT_VEL));
    assert_eq!(h[0].4, 9, "the channel of the clip's other notes");
    // Again on it: gone (and a kick of the pattern too).
    let mut v = view(&fx);
    let out = gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(ops(&out).len(), 1);
    assert!(hits_of(&fx, BEAT, 37).is_empty());
    let kicks = hits_of(&fx, BEAT, 36).len();
    let (x, y) = cell(&v, &fx, 3, 36, 16.0);
    gesture!(v, fx, down(x, y), (x, y), Mods::default());
    assert_eq!(hits_of(&fx, BEAT, 36).len(), kicks - 1);
}

#[test]
fn a_drag_along_a_row_draws_a_run_on_the_grid() {
    let (mut fx, mut v) = beat_fx("drum-run");
    let (x0, y) = cell(&v, &fx, 3, 39, 16.0);
    let (x1, _) = cell(&v, &fx, 3, 39, 17.75);
    let out = gesture!(v, fx, down(x0, y), (x1, y), Mods::default());
    assert_eq!(ops(&out).len(), 1, "one undo step");
    let h = hits_of(&fx, BEAT, 39);
    let starts: Vec<f64> = h.iter().map(|n| n.0).collect();
    assert_eq!(starts, vec![0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75]);
    // A right drag back over them deletes the run.
    let mut v = view(&fx);
    let mut out = Vec::new();
    let r = ms(
        MouseEv::Down {
            button: 3,
            double: false,
        },
        x0,
        y,
    );
    v.mouse(&r, VIEW, &fx.ctx(), &mut out);
    v.mouse(&ms(MouseEv::Drag, x1, y), VIEW, &fx.ctx(), &mut out);
    v.mouse(
        &ms(MouseEv::Up { button: 3 }, x1, y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    assert!(hits_of(&fx, BEAT, 39).is_empty());
}

#[test]
fn alt_click_accents_a_hit() {
    let (mut fx, mut v) = beat_fx("drum-accent");
    let alt = Mods {
        shift: false,
        ctrl: false,
        alt: true,
    };
    // A new accented hit.
    let (x, y) = cell(&v, &fx, 3, 37, 18.0);
    gesture!(v, fx, with(down(x, y), false, false, true), (x, y), alt);
    assert_eq!(hits_of(&fx, BEAT, 37)[0].3, super::drum::ACCENT_VEL);
    // Alt+click on it: plain again; on a plain kick: accented.
    let mut v = view(&fx);
    v.vel_human = false; // 1.17: plain is the fixed VEL
    gesture!(v, fx, with(down(x, y), false, false, true), (x, y), alt);
    assert_eq!(hits_of(&fx, BEAT, 37)[0].3, super::drum::HIT_VEL);
    let k = hits_of(&fx, BEAT, 36)[0];
    assert!(k.3 < super::drum::ACCENT_FROM);
    let (x, y) = cell(&v, &fx, 3, 36, 16.0 + k.0);
    gesture!(v, fx, with(down(x, y), false, false, true), (x, y), alt);
    assert_eq!(hits_of(&fx, BEAT, 36)[0].3, super::drum::ACCENT_VEL);
}

#[test]
fn one_grid_for_several_drum_tracks_writes_each_tracks_clip_in_one_step() {
    let d = tmpdir("drum-kit");
    let mut fx = demo(&d);
    drum_track(&mut fx, 5, "KICK", 4, Some(61));
    drum_track(&mut fx, 6, "SNARE", 5, Some(62));
    drum_track(&mut fx, 7, "HAT", 6, None);
    fx.ui.edit_clip = Some(61);
    fx.ui.track = Some(5);
    let mut v = view(&fx);
    // One track's rows first; ALL DRUMS shows every drum track.
    assert!(v.geo.hits);
    let hx = v.geo.items.iter().find(|i| i.0 == Hw::Kit).unwrap().1;
    let (hx, hy) = (hx.cx(), hx.cy());
    let mut out = Vec::new();
    v.mouse(&down(hx, hy), VIEW, &fx.ctx(), &mut out);
    assert!(v.kit);
    let rows = v.drum_rows(&fx.ctx());
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"KICK") && names.contains(&"SNARE") && names.contains(&"HAT"));
    assert!(rows.iter().any(|r| r.track == 3), "NIRUDRUMS too");
    assert!(rows.iter().all(|r| r.track != 2), "not the melody");
    // A stroke down the rows of KICK, SNARE and HAT at beat 20.
    let a = cell(&v, &fx, 5, 60, 20.0);
    let b = cell(&v, &fx, 7, 60, 20.0);
    let before = fx.p.tracks.iter().map(|t| t.clips.len()).sum::<usize>();
    let out = gesture!(v, fx, down(a.0, a.1), b, Mods::default());
    let o = ops(&out);
    assert_eq!(o.len(), 1, "one undo step: {o:?}");
    let Op::Batch { ops: inner } = o[0] else {
        panic!("a batch: {o:?}");
    };
    assert_eq!(inner.len(), 3, "{inner:?}");
    assert_eq!(hits_of(&fx, 61, 60).len(), 1);
    assert_eq!(hits_of(&fx, 62, 60).len(), 1);
    assert_eq!(hits_of(&fx, 61, 60)[0].0, 4.0);
    // HAT had no clip: one was made, as long as the shown one.
    assert_eq!(
        fx.p.tracks.iter().map(|t| t.clips.len()).sum::<usize>(),
        before + 1
    );
    let hat = fx.p.track(7).unwrap();
    assert_eq!(hat.clips.len(), 1);
    let hc = hat.clips[0].clone();
    assert_eq!((hc.start, clip_end(&hc, &fx.tm)), (16.0, 32.0));
    assert_eq!(hc.midi().unwrap().notes[0].0, 4.0);
    // Undo takes it back in one step (the engine keeps the inverse; here:
    // the Batch is one Op).
}

#[test]
fn shift_d_turns_hits_on_and_off_and_the_project_keeps_it() {
    let d = tmpdir("drum-toggle");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    assert!(!v.geo.hits);
    let out = key(&mut v, &mut fx, kshift(text("D")));
    assert!(matches!(
        ops(&out)[..],
        [Op::SetTrack {
            field: crate::ops::TrackField::Drum(_),
            ..
        }]
    ));
    let t = fx.p.track(2).unwrap();
    assert_eq!(t.drum.mode, HitsMode::Hits);
    assert!(view(&fx).geo.hits);
    // Saved and loaded with the project.
    let j = serde_json::to_string(&fx.p).unwrap();
    let back: Project = serde_json::from_str(&j).unwrap();
    assert!(back.track(2).unwrap().hits());
    // Back to notes: AUTO again (a melody plays notes).
    let mut v = view(&fx);
    key(&mut v, &mut fx, kshift(text("D")));
    assert_eq!(fx.p.track(2).unwrap().drum.mode, HitsMode::Auto);
    assert!(!view(&fx).geo.hits);
    // A drum machine to notes: NOTES.
    fx.ui.edit_clip = Some(BEAT);
    let mut v = view(&fx);
    key(&mut v, &mut fx, kshift(text("D")));
    assert_eq!(fx.p.track(3).unwrap().drum.mode, HitsMode::Notes);
    assert!(!view(&fx).geo.hits);
}

#[test]
fn row_names_are_renamed_by_a_double_click_and_used_rows_filter() {
    let (mut fx, mut v) = beat_fx("drum-rename");
    let rows = v.drum_rows(&fx.ctx());
    let n = rows.len();
    let i = rows.iter().position(|r| r.key == 38).unwrap();
    let y = v.drum_row_y(i, n) + 6.0;
    let x = v.geo.keys.x + 30.0;
    let mut out = Vec::new();
    let dbl = ms(
        MouseEv::Down {
            button: 1,
            double: true,
        },
        x,
        y,
    );
    v.mouse(&dbl, VIEW, &fx.ctx(), &mut out);
    assert!(v.typing());
    let mut out = Vec::new();
    for ch in ["B", "O", "O", "M"] {
        v.key(&text(ch), &fx.ctx(), &mut out);
    }
    v.key(&KeyEvent::key(Key::Enter), &fx.ctx(), &mut out);
    fx.apply(&out);
    assert!(!v.typing());
    assert_eq!(
        fx.p.track(3)
            .unwrap()
            .drum
            .names
            .get(&38)
            .map(|s| s.as_str()),
        Some("BOOM")
    );
    let v = view(&fx);
    let rows = v.drum_rows(&fx.ctx());
    assert_eq!(rows.iter().find(|r| r.key == 38).unwrap().name, "BOOM");
    // USED ROWS: only the kick, snare and hat of the pattern.
    assert!(rows.len() > 3);
    let mut v = v;
    let ur = v.geo.items.iter().find(|i| i.0 == Hw::Used).unwrap().1;
    let (ux, uy) = (ur.cx(), ur.cy());
    let mut out = Vec::new();
    v.mouse(&down(ux, uy), VIEW, &fx.ctx(), &mut out);
    fx.apply(&out);
    let v = view(&fx);
    let keys: Vec<u8> = v.drum_rows(&fx.ctx()).iter().map(|r| r.key).collect();
    assert_eq!(keys, vec![42, 38, 36]);
}

#[test]
fn draw_time_of_drum_mode_with_2000_hits() {
    let d = tmpdir("drum-perf");
    let mut fx = demo(&d);
    let mut notes = Vec::new();
    for i in 0..2000 {
        let k = [36u8, 38, 42, 46, 49][i % 5];
        notes.push(Note((i / 5) as f64 * 0.25, 0.25, k, 40 + (i % 88) as u8, 9));
    }
    let t = Arc::make_mut(&mut fx.p.tracks[2]);
    Arc::make_mut(&mut t.clips[0]).data = ClipData::Midi {
        looped: None,
        len: 100.0,
        takes: vec![MidiTake { notes, cc: vec![] }],
    };
    fx.ui.edit_clip = Some(BEAT);
    fx.st.beat = 20.0;
    let (w, h) = (1920.0f32, 1080.0f32);
    let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let mut v = EditView::new();
    let r = R::new(0.0, 0.0, w, h);
    v.draw(&mut c, r, &fx.ctx());
    assert!(v.geo.hits);
    // The fastest of the runs: a busy test host only adds to a run.
    let ms = (0..10)
        .map(|_| {
            let t0 = std::time::Instant::now();
            v.draw(&mut c, r, &fx.ctx());
            t0.elapsed().as_secs_f64() * 1000.0
        })
        .fold(f64::MAX, f64::min);
    eprintln!("drum mode, 2000 hits, {w}x{h}: draw {ms:.2} ms");
    assert!(ms < 150.0, "draw took {ms:.1} ms");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn generate_writes_a_suggestion_and_a_new_seed_replaces_it() {
    let d = tmpdir("generate");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let base = notes(&fx);
    // Shift+drag in the ruler: the range (bars 2 and 3 of the clip).
    let c = fx.clip(fx.ui.edit_clip.unwrap());
    let (b0, b1) = (c.start + 4.0, c.start + 12.0);
    let y = v.geo.ruler.cy();
    gesture!(
        v,
        fx,
        with(down(v.x_of(b0), y), true, false, false),
        (v.x_of(b1), y),
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert!(v.gstrip, "the strip opens with a range");
    let out = key(&mut v, &mut fx, kalt(text("g")));
    assert_eq!(ops(&out).len(), 1, "one undo step");
    let first = notes(&fx);
    assert!(first.len() > base.len(), "notes written");
    let made: Vec<&Note> = first.iter().filter(|n| !base.contains(n)).collect();
    assert!(made
        .iter()
        .all(|n| n.0 + c.start >= b0 - 1e-6 && n.0 + c.start + n.1 <= b1 + 1e-6));
    // Again with a new seed: the old suggestion goes, the clip's own
    // notes stay.
    let seed = v.gen.seed;
    key(&mut v, &mut fx, kalt(kshift(text("G"))));
    assert_eq!(v.gen.seed, seed + 1);
    let second = notes(&fx);
    assert!(base.iter().all(|n| second.contains(n)));
    assert!(first
        .iter()
        .filter(|n| !base.contains(n))
        .any(|n| !second.contains(n)));
    // Shift+G hides the strip.
    key(&mut v, &mut fx, kshift(text("G")));
    assert!(!v.gstrip);
}

/// Pictures of the 1.2.0 creative tools (`NIRUDAW_SHOTS=<dir>`): the
/// Generate strip, the clip effects menu with the VARY chip, REF in Mix.
#[test]
fn creative_pictures() {
    use super::mix::MixView;
    use super::peaks::PeakCache;
    use super::record::RecordView;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let d = tmpdir("cshots");
    let mut fx = demo(&d);
    fx.ui.scale = Some((2, "Minor".into()));
    fx.st.beat = 10.5;
    for theme in ["niru-noir", "niru-carl-larsson"] {
        fx.theme(theme);
        let short = if theme == "niru-noir" {
            "noir"
        } else {
            "light"
        };
        let (w, h) = (1366.0, 768.0);
        let r = R::new(0.0, 41.0, w, h - 65.0);
        // Edit: a range over bars 2..3 and a suggestion in it.
        let mut fx2 = demo(&d);
        fx2.pal = fx.pal;
        fx2.ui.scale = fx.ui.scale.clone();
        fx2.ui.edit_clip = Some(MELODY);
        let mut v = EditView::new();
        let mut o = Vec::new();
        v.mouse(&ms(MouseEv::Move, 1.0, 50.0), r, &fx2.ctx(), &mut o);
        let c = fx2.clip(MELODY);
        let y = v.geo.ruler.cy();
        let (x0, x1) = (v.x_of(c.start + 16.0), v.x_of(c.start + 24.0));
        v.mouse(
            &with(down(x0, y), true, false, false),
            r,
            &fx2.ctx(),
            &mut o,
        );
        let mut m = ms(MouseEv::Drag, x1, y);
        m.mods.shift = true;
        v.mouse(&m, r, &fx2.ctx(), &mut o);
        v.mouse(&ms(MouseEv::Up { button: 1 }, x1, y), r, &fx2.ctx(), &mut o);
        fx2.apply(&o);
        let mut o = Vec::new();
        v.key(&kalt(text("g")), &fx2.ctx(), &mut o);
        fx2.apply(&o);
        shot(
            &mut v,
            &fx2,
            w,
            h,
            1.0,
            &out.join(format!("creative-edit-generate-{short}.png")),
        );
        // Record: the clip effects menu over a selected clip.
        fx.ui.clips = vec![MELODY];
        let mut rv = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let mut o = Vec::new();
        rv.mouse(&ms(MouseEv::Move, 600.0, 300.0), r, &fx.ctx(), &mut o);
        rv.key(&kalt(text("x")), &fx.ctx(), &mut o);
        shot(
            &mut rv,
            &fx,
            w,
            h,
            1.0,
            &out.join(format!("creative-record-clipfx-{short}.png")),
        );
        // Mix: a reference heard.
        fx.st.reference = Some(crate::ipc::RefStatus {
            name: "Lustmord - Heresy.flac".into(),
            on: true,
            lufs: -11.2,
            gain_db: -4.3,
            matched: true,
            ..Default::default()
        });
        let mut mv = MixView::new(Default::default());
        shot(
            &mut mv,
            &fx,
            w,
            h,
            1.0,
            &out.join(format!("creative-mix-ref-{short}.png")),
        );
        fx.st.reference = None;
        fx.ui.clips.clear();
    }
}

// ----- the header's buttons fit -----

/// Every header button in the view, apart, right of the title's least
/// room, none past the right edge; the title keeps room for itself.
fn assert_header_fits(v: &EditView, r: R, what: &str) {
    let g = &v.geo;
    let row: Vec<(Hw, R)> = g
        .items
        .iter()
        .filter(|(_, b)| b.y < g.header.bottom())
        .cloned()
        .collect();
    assert!(!row.is_empty(), "{what}: no buttons");
    for (hw, b) in &row {
        assert!(
            b.x >= r.x + 8.0 + TITLE_MIN - 0.5,
            "{what}: {hw:?} {b:?} in the title"
        );
        assert!(
            b.right() <= r.right() - 7.5,
            "{what}: {hw:?} {b:?} past {}",
            r.right()
        );
        assert!(b.w >= 20.0, "{what}: {hw:?} too narrow {b:?}");
    }
    for (i, (ha, a)) in row.iter().enumerate() {
        for (hb, b) in row.iter().skip(i + 1) {
            assert!(!a.intersects(b), "{what}: {ha:?} {a:?} on {hb:?} {b:?}");
        }
    }
}

// 1.17 loop ghosts
/// A looped clip: the editor draws its repeats (no panic, nothing
/// edited), and a click on a repeat scrolls back to the source and says
/// which pass it was, with no edit.
#[test]
fn a_click_on_a_loop_repeat_goes_back_to_the_source() {
    let d = tmpdir("loopghost");
    let mut fx = demo(&d);
    {
        let t = Arc::make_mut(&mut fx.p.tracks[1]);
        let c = Arc::make_mut(&mut t.clips[0]);
        assert_eq!(c.id, MELODY);
        if let ClipData::Midi { looped, .. } = &mut c.data {
            *looped = Some(8.0);
        }
    }
    fx.ui.edit_clip = Some(MELODY);
    fx.ui.track = Some(2);
    let before = notes(&fx);
    let (w, h) = (1600.0f32, 900.0f32);
    let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let mut v = EditView::new();
    let r = R::new(0.0, 0.0, w, h);
    v.draw(&mut c, r, &fx.ctx());
    v.scroll_b = 8.0;
    v.draw(&mut c, r, &fx.ctx());
    let roll = v.geo.roll;
    let x = v.x_of(12.0);
    assert!(x > roll.x && x < roll.right(), "beat 12 in view");
    let mut out = Vec::new();
    v.mouse(&down(x, roll.cy()), VIEW, &fx.ctx(), &mut out);
    assert!(ops(&out).is_empty(), "a repeat is not edited: {out:?}");
    assert!(
        (v.scroll_b - 0.0).abs() < 1e-9,
        "back to the source: {}",
        v.scroll_b
    );
    assert!(
        out.iter()
            .any(|a| matches!(a, Action::Say(t) if t.starts_with("LOOP 2 OF 4"))),
        "{out:?}"
    );
    assert_eq!(notes(&fx), before);
    let _ = std::fs::remove_dir_all(d);
}

// 1.17 toolbar
/// The header's groups: VIEW, WRITE, GRID and PLAY in that order under
/// their labels, each button on its group's plate, the plates apart; a
/// narrow Edit puts them on two rows and everything still fits.
#[test]
fn the_header_groups_fit_and_wrap_when_narrow() {
    let d = tmpdir("hdrgroups");
    let mut fx = demo(&d);
    for (clip, track, hits) in [(MELODY, 2, false), (BEAT, 3, true)] {
        fx.ui.edit_clip = Some(clip);
        fx.ui.track = Some(track);
        for wd in [1920.0f32, 1280.0, 1000.0, 800.0, 700.0] {
            let r = R::new(0.0, 0.0, wd - 14.0, 600.0);
            let mut v = view(&fx);
            v.geo = v.layout(r, &fx.ctx());
            assert_eq!(v.geo.hits, hits);
            let what = format!("{} {wd}", if hits { "hits" } else { "notes" });
            assert_header_fits(&v, r, &what);
            let g = &v.geo;
            let names: Vec<&str> = g.groups.iter().map(|p| p.0).collect();
            assert_eq!(names, ["VIEW", "WRITE", "GRID", "PLAY"], "{what}");
            for (i, (_, a)) in g.groups.iter().enumerate() {
                assert!(
                    a.bottom() <= g.header.bottom() + 0.5,
                    "{what}: a plate below"
                );
                for (_, b) in g.groups.iter().skip(i + 1) {
                    let apart = a.right() <= b.x + 1.0
                        || b.right() <= a.x + 1.0
                        || a.bottom() <= b.y + 1.0
                        || b.bottom() <= a.y + 1.0;
                    assert!(apart, "{what}: plates on each other {a:?} {b:?}");
                }
            }
            for (hw, b) in g.items.iter().filter(|(hw, _)| *hw != Hw::AddLane) {
                assert!(
                    g.groups.iter().any(|(_, p)| p.x <= b.x + 0.5
                        && b.right() <= p.right() + 0.5
                        && p.y <= b.y
                        && b.bottom() <= p.bottom() + 0.5),
                    "{what}: {hw:?} {b:?} on no plate"
                );
            }
            let two = g.header.h > super::edit::HEADER_H_GROUPS + 1.0;
            assert_eq!(two, wd <= 1000.0, "{what}: two rows only when narrow");
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_edit_header_fits_at_1280_in_notes_hits_and_takes() {
    let d = tmpdir("hdrfit");
    let mut fx = demo(&d);
    fx.ui.edit_clip = Some(MELODY);
    fx.ui.track = Some(2);
    for wd in [1920.0f32, 1366.0, 1280.0, 1100.0] {
        let r = R::new(0.0, 0.0, wd - 14.0, 600.0);
        let mut v = view(&fx);
        v.geo = v.layout(r, &fx.ctx());
        assert!(!v.geo.hits);
        assert_header_fits(&v, r, &format!("notes {wd}"));
    }
    // Takes add arrows; still in.
    {
        let (_, t) = fx.p.find_clip(MELODY).unwrap();
        let mut c = (**t).clone();
        if let ClipData::Midi { takes, .. } = &mut c.data {
            let first = takes[0].clone();
            takes.push(first);
        }
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c }).unwrap();
    }
    for wd in [1366.0f32, 1280.0] {
        let r = R::new(0.0, 0.0, wd - 14.0, 600.0);
        let mut v = view(&fx);
        v.geo = v.layout(r, &fx.ctx());
        assert!(v.geo.items.iter().any(|i| i.0 == Hw::TakeNext));
        assert_header_fits(&v, r, &format!("takes {wd}"));
    }
    // Drum mode.
    let (mut fx, _) = beat_fx("hdrfit-hits");
    for t in fx.p.tracks.iter_mut() {
        Arc::make_mut(t).drum.mode = HitsMode::Hits;
    }
    for wd in [1920.0f32, 1280.0, 1000.0] {
        let r = R::new(0.0, 0.0, wd - 14.0, 600.0);
        let mut v = view(&fx);
        v.geo = v.layout(r, &fx.ctx());
        assert!(v.geo.hits, "hits on");
        assert_header_fits(&v, r, &format!("hits {wd}"));
        assert_eq!(v.geo.items[0].0, Hw::Hits);
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_track_without_a_name_shows_its_instrument() {
    let mut t = track(9, "  ", TrackKind::Instrument, Some("nirusample"), 0);
    let e = crate::plugins::find("nirusample").unwrap();
    assert_eq!(crate::ui::widgets::track_name(&t), e.name);
    t.instrument = None;
    assert_eq!(crate::ui::widgets::track_name(&t), "INSTRUMENT");
    t.name = "KICK".into();
    assert_eq!(crate::ui::widgets::track_name(&t), "KICK");
    let b = track(10, "", TrackKind::Bus, None, 0);
    assert_eq!(crate::ui::widgets::track_name(&b), "BUS");
}

#[test]
fn live_without_parts_shows_the_song_and_how_to_make_parts() {
    let d = tmpdir("live-noparts");
    let mut fx = demo(&d);
    fx.p.parts.clear();
    let mut lv = LiveView::new();
    let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    lv.draw(&mut c, VIEW, &fx.ctx());
    drop(c);
    let (song, hint) = LiveView::empty_stage(&fx.ctx()).expect("empty stage");
    assert_eq!(song, "ENSAMVERK 01");
    assert!(
        hint.contains("PARTS lane") && hint.contains("Record"),
        "{hint}"
    );
    // With parts: the usual stage.
    let fx2 = demo(&d);
    assert!(!fx2.p.parts.is_empty());
    assert!(LiveView::empty_stage(&fx2.ctx()).is_none());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn f_follows_and_shift_f_is_left_for_the_fx_panel() {
    let d = tmpdir("shiftf");
    let fx = demo(&d);
    let mut v = view(&fx);
    let was = v.follow;
    let mut out = Vec::new();
    assert!(
        !v.key(&kshift(text("F")), &fx.ctx(), &mut out),
        "Shift+F must reach the FX panel"
    );
    assert_eq!(v.follow, was);
    assert!(v.key(&text("f"), &fx.ctx(), &mut out));
    assert_eq!(v.follow, !was);
}

/// A NIRUSAMPLE drum with its sample, a clip with hits on one key, opens
/// on that one row named after the sample; USED ROWS shows every row and
/// back, and the choice is kept on the track.
#[test]
fn a_sample_drum_opens_on_its_used_row_named_after_the_sample() {
    let d = tmpdir("drum-named");
    let mut fx = demo(&d);
    let mut t = track(5, "SNARE", TrackKind::Instrument, Some("nirusample"), 4);
    if let Some(s) = t.instrument.as_mut() {
        s.state = "format = \"nirusample\"\nstring.sample = \"/x/Boss DR-55/Snar_tight.wav\"\n\n[params]\nroot = \"C4\"\ntrigger = \"Keys\"\n".into();
    }
    t.drum.mode = crate::model::HitsMode::Hits;
    let hits = (0..4)
        .map(|i| Note(i as f64 + 0.5, 0.25, 56, 100, 0))
        .collect();
    t.clips.push(Arc::new(midi_clip(
        61,
        16.0,
        16.0,
        "SNARE T1",
        hits,
        vec![],
    )));
    fx.p.tracks.push(Arc::new(t));
    fx.ui.edit_clip = Some(61);
    fx.ui.track = Some(5);
    let mut v = view(&fx);
    assert!(v.geo.hits);
    let rows = v.drum_rows(&fx.ctx());
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    // 1.7.0 timing: with the root (its own pitch) kept above it.
    assert_eq!(
        names,
        ["SNAR TIGHT", "SNAR TIGHT -4"],
        "the used row and the root, the sample's name"
    );
    // USED ROWS is lit; a click shows every row (the root as the name).
    let used = v.geo.items.iter().find(|i| i.0 == Hw::Used).unwrap().1;
    let mut out = Vec::new();
    v.mouse(&down(used.cx(), used.cy()), VIEW, &fx.ctx(), &mut out);
    fx.apply(&out);
    let v = view(&fx);
    let rows = v.drum_rows(&fx.ctx());
    assert!(fx.p.track(5).unwrap().drum.all_rows);
    // 1.7.0 timing: on the Keys trigger every row is the root (its own
    // pitch), first, and the rows of keys already played (pitched).
    let names: Vec<(u8, &str)> = rows.iter().map(|r| (r.key, r.name.as_str())).collect();
    assert_eq!(names, [(60, "SNAR TIGHT"), (56, "SNAR TIGHT -4")]);
    // An empty clip of a one-sound drum shows every row, and the first
    // hit keeps them (the default is taken as the clip is first shown).
    let mut fx2 = demo(&d);
    drum_track(&mut fx2, 6, "KICK", 5, Some(62));
    fx2.ui.edit_clip = Some(62);
    fx2.ui.track = Some(6);
    let mut v2 = view(&fx2);
    let n0 = v2.drum_rows(&fx2.ctx()).len();
    assert!(n0 > 1);
    v2.drum_auto_note(&fx2.ctx());
    let (x, y) = cell(&v2, &fx2, 6, 40, 16.0);
    gesture!(v2, fx2, down(x, y), (x, y), Mods::default());
    assert_eq!(hits_of(&fx2, 62, 40).len(), 1);
    assert_eq!(v2.drum_rows(&fx2.ctx()).len(), n0, "rows stay");
    // NIRUDRUMS keeps its named pads even with hits.
    let (fx3, v3) = beat_fx("drum-named-pads");
    assert!(v3.drum_rows(&fx3.ctx()).len() > 4);
    let _ = std::fs::remove_dir_all(d);
}

/// Shift with a single letter is never the plain key in Edit: Shift+F
/// (the FX panel) and Shift+H pass through; Shift+Q stays the strip.
#[test]
fn shifted_letters_are_not_the_plain_keys_in_edit() {
    let d = tmpdir("shift-letters");
    let fx = demo(&d);
    let mut v = view(&fx);
    for ch in ["h", "s", "t", "j", "f"] {
        let mut out = Vec::new();
        let k = kshift(text(&ch.to_uppercase()));
        let taken = v.key(&k, &fx.ctx(), &mut out);
        assert!(!taken, "Shift+{ch} taken by Edit: {out:?}");
    }
    let mut out = Vec::new();
    assert!(v.key(&kshift(text("Q")), &fx.ctx(), &mut out));
    // 1.4: Shift+M mute, Shift+I inspector, Shift+K scale rows, Shift+V
    // velocity colours are Edit's own.
    for ch in ["M", "I", "K", "V"] {
        let mut out = Vec::new();
        assert!(v.key(&kshift(text(ch)), &fx.ctx(), &mut out), "Shift+{ch}");
    }
    let _ = std::fs::remove_dir_all(d);
}

/// A right click (no drag) on a note opens the note menu; its rows act
/// as one undo step; on empty space it has PASTE HERE, SELECT ALL and
/// INSERT BAR.
#[test]
fn a_right_click_opens_the_note_menu() {
    use super::edit::notemenu::NoteAct;
    use super::menu::Row;
    let d = tmpdir("notemenu");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let before = notes(&fx);
    let (x, y) = note_at(&v, &fx, 0);
    let rclick = |v: &mut EditView, fx: &Fx, x: f32, y: f32| {
        let mut out = Vec::new();
        v.mouse(
            &ms(
                MouseEv::Down {
                    button: 3,
                    double: false,
                },
                x,
                y,
            ),
            VIEW,
            &fx.ctx(),
            &mut out,
        );
        v.mouse(
            &ms(MouseEv::Up { button: 3 }, x, y),
            VIEW,
            &fx.ctx(),
            &mut out,
        );
        out
    };
    let out = rclick(&mut v, &fx, x, y);
    assert!(ops(&out).is_empty(), "a click deletes nothing");
    let m = v.note_menu.as_ref().expect("the note menu");
    assert!(m.at.right() <= VIEW.right() && m.at.bottom() <= VIEW.bottom());
    assert_eq!(v.selection(), &[0]);
    let row = |v: &EditView, want: &NoteAct| {
        v.note_menu
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .position(|r| matches!(r, Row::Item { act: Some(a), .. } if a == want))
            .expect("the row")
    };
    // DELETE: one op, the note gone.
    let i = row(&v, &NoteAct::Delete);
    let r = v.note_menu.as_ref().unwrap().row_rect(i);
    let mut out = Vec::new();
    v.mouse(&down(r.cx(), r.cy()), VIEW, &fx.ctx(), &mut out);
    fx.apply(&out);
    assert_eq!(ops(&out).len(), 1);
    assert_eq!(notes(&fx).len(), before.len() - 1);
    assert!(v.note_menu.is_none());
    // The keys: Escape closes.
    let (x, y) = note_at(&v, &fx, 0);
    rclick(&mut v, &fx, x, y);
    assert!(v.note_menu.is_some());
    key(
        &mut v,
        &mut fx,
        KeyEvent {
            key: Some(Key::Escape),
            ..Default::default()
        },
    );
    assert!(v.note_menu.is_none());
    // Empty space: INSERT BAR moves the later notes a bar on.
    let n = notes(&fx);
    let roll = v.geo.roll;
    let (ex, ey) = (roll.x + 3.0, roll.y + 4.0);
    assert!(v.hit_note(&fx.ctx(), ex, ey).is_none());
    let bar = (v.beat_at(ex) / 4.0).floor() * 4.0;
    rclick(&mut v, &fx, ex, ey);
    let m = v.note_menu.as_ref().expect("the menu");
    assert!(
        matches!(&m.rows[0], Row::Item { act: None, .. }),
        "nothing to paste"
    );
    let i = row(&v, &NoteAct::InsertBar(bar, 4.0));
    let r = v.note_menu.as_ref().unwrap().row_rect(i);
    let mut out = Vec::new();
    v.mouse(&down(r.cx(), r.cy()), VIEW, &fx.ctx(), &mut out);
    fx.apply(&out);
    assert_eq!(ops(&out).len(), 1);
    let mut want: Vec<f64> = n
        .iter()
        .map(|x| if x.0 >= bar - 1e-9 { x.0 + 4.0 } else { x.0 })
        .collect();
    let mut got: Vec<f64> = notes(&fx).iter().map(|x| x.0).collect();
    want.sort_by(f64::total_cmp);
    got.sort_by(f64::total_cmp);
    assert_eq!(got, want);
    let _ = std::fs::remove_dir_all(d);
}

// ------------------------------------------------------------ 1.4 tools

fn menu_labels<A>(m: &super::menu::Menu<A>) -> Vec<String> {
    use super::menu::Row;
    m.rows
        .iter()
        .map(|r| match r {
            Row::Item { label, .. } | Row::Sub { label, .. } | Row::Chips { label, .. } => {
                label.clone()
            }
            _ => String::new(),
        })
        .collect()
}

fn item_rect(v: &EditView, hw: Hw) -> R {
    v.geo
        .items
        .iter()
        .find(|i| i.0 == hw)
        .map(|i| i.1)
        .unwrap_or_else(|| panic!("{hw:?} not shown"))
}

/// The inspector: a drag on VEL changes every selected velocity by the
/// same steps (one Op), a double-click on KEY types one key for all.
#[test]
fn the_inspector_drags_relative_and_types_absolute_values() {
    let d = tmpdir("inspector");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    // The Dm chord of bar 1.
    let n = notes(&fx);
    let chord: Vec<usize> = (0..n.len())
        .filter(|&i| n[i].0 == 0.0 && [50, 53, 57].contains(&n[i].2))
        .collect();
    assert_eq!(chord.len(), 3);
    v.sel = chord.clone();
    key(&mut v, &mut fx, kshift(text("I")));
    assert!(v.istrip);
    assert_eq!(v.field_text(Hw::IKey, &fx.ctx()), "KEY  D3-A3");
    let vels: Vec<u8> = v.selection().iter().map(|&i| notes(&fx)[i].3).collect();
    let r = item_rect(&v, Hw::IVel);
    // 20 px up: +10.
    let out = gesture!(
        v,
        fx,
        down(r.cx(), r.cy()),
        (r.cx(), r.cy() - 20.0),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1);
    let now: Vec<u8> = v.selection().iter().map(|&i| notes(&fx)[i].3).collect();
    assert_eq!(now, vels.iter().map(|v| v + 10).collect::<Vec<_>>());
    // Double-click KEY, type C5, Enter: every selected note is C5.
    let r = item_rect(&v, Hw::IKey);
    let mut out = Vec::new();
    let dbl = ms(
        MouseEv::Down {
            button: 1,
            double: true,
        },
        r.cx(),
        r.cy(),
    );
    v.mouse(&dbl, VIEW, &fx.ctx(), &mut out);
    assert!(v.ityping.is_some());
    key(&mut v, &mut fx, text("C5"));
    let out = key(&mut v, &mut fx, KeyEvent::key(Key::Enter));
    assert_eq!(ops(&out).len(), 1);
    assert!(v.selection().iter().all(|&i| notes(&fx)[i].2 == 72));
    assert!(v.ityping.is_none());
    // The wheel on CH: channel 2 for all; MUTE mutes them.
    let r = item_rect(&v, Hw::ICh);
    let mut out = Vec::new();
    v.mouse(
        &ms(MouseEv::Wheel { dx: 0.0, dy: 1.0 }, r.cx(), r.cy()),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    assert!(v.selection().iter().all(|&i| notes(&fx)[i].ch() == 1));
    assert_eq!(v.field_text(Hw::ICh, &fx.ctx()), "CH  2");
    let _ = std::fs::remove_dir_all(d);
}

/// Shift+M mutes the selection (and back); a muted note keeps its place.
#[test]
fn shift_m_mutes_notes_and_ctrl_i_inverts_the_selection() {
    let d = tmpdir("mute-notes");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    v.sel = vec![0, 1];
    let out = key(&mut v, &mut fx, kshift(text("M")));
    assert_eq!(ops(&out).len(), 1);
    let n = notes(&fx);
    assert_eq!(n.iter().filter(|n| n.muted()).count(), 2);
    let total = n.len();
    key(&mut v, &mut fx, kctrl(text("i")));
    assert_eq!(v.selection().len(), total - 2);
    key(&mut v, &mut fx, kctrl(text("i")));
    key(&mut v, &mut fx, kshift(text("M")));
    assert!(notes(&fx).iter().all(|n| !n.muted()));
    let _ = std::fs::remove_dir_all(d);
}

/// The scale view: only the scale's rows; a note drawn lands in the
/// scale; the rows come back without it.
#[test]
fn the_scale_view_shows_only_the_scale_rows() {
    let d = tmpdir("scale-rows");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    // No scale: says so, nothing changes.
    let out = key(&mut v, &mut fx, kshift(text("K")));
    assert!(out.iter().any(|a| matches!(a, Action::Say(_))));
    assert!(!v.scale_view);
    fx.ui.scale = Some((2, "Minor".into()));
    key(&mut v, &mut fx, kshift(text("K")));
    let mut out = Vec::new();
    v.mouse(&ms(MouseEv::Move, 1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    assert!(v.scale_view);
    let s = crate::scales::find("Minor").unwrap();
    let n_scale = (0..=127u8)
        .filter(|&k| crate::scales::contains(s, 2, k))
        .count();
    assert_eq!(v.rows.len(), n_scale);
    // Every row is a key of the scale, top to bottom.
    let roll = v.geo.roll;
    let mut last = 128u8;
    let mut y = roll.y + v.row_h / 2.0;
    while y < roll.bottom() {
        let k = v.key_at(y);
        assert!(crate::scales::contains(s, 2, k));
        assert!(k < last);
        last = k;
        y += v.row_h;
    }
    // A double-click draws in the scale.
    let (x, y) = (roll.x + roll.w * 0.97, roll.cy());
    let mut out = Vec::new();
    v.mouse(
        &ms(
            MouseEv::Down {
                button: 1,
                double: true,
            },
            x,
            y,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, x, y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    assert!(notes(&fx)
        .iter()
        .all(|n| crate::scales::contains(s, 2, n.2) || n.0 < 31.0));
    key(&mut v, &mut fx, kshift(text("K")));
    let mut out = Vec::new();
    v.mouse(&ms(MouseEv::Move, 1.0, 1.0), VIEW, &fx.ctx(), &mut out);
    assert!(v.rows.is_empty());
    let _ = std::fs::remove_dir_all(d);
}

/// Ctrl+drag a selected note's right edge: the selection stretches from
/// its start (twice as long when the end goes twice as far).
#[test]
fn ctrl_dragging_an_edge_stretches_the_selection() {
    let d = tmpdir("stretch");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let n = notes(&fx);
    let a = n.iter().position(|n| n.2 == 69 && n.0 == 0.0).unwrap();
    let b = n.iter().position(|n| n.2 == 72 && n.0 == 1.0).unwrap();
    v.sel = vec![a, b];
    // The selection spans 0..1.5; its end edge (note b) to 3.0.
    let c = fx.clip(MELODY);
    let r = v.note_rect(c.start, &n[b]);
    let to = v.x_of(3.0);
    let out = gesture!(
        v,
        fx,
        with(down(r.right() - 2.0, r.cy()), false, true, false),
        (to - 2.0 + (r.right() - 2.0 - v.x_of(1.5)), r.cy()),
        Mods {
            ctrl: true,
            ..Mods::default()
        }
    );
    assert_eq!(ops(&out).len(), 1);
    let n = notes(&fx);
    let got: Vec<(f64, f64)> = v.selection().iter().map(|&i| (n[i].0, n[i].1)).collect();
    assert_eq!(got, vec![(0.0, 2.0), (2.0, 1.0)]);
    let _ = std::fs::remove_dir_all(d);
}

/// A groove taken from another clip moves the notes there on Q; record
/// quantize is a click setting.
#[test]
fn a_groove_from_a_clip_and_record_quantize() {
    let d = tmpdir("groove");
    let mut fx = demo(&d);
    // A "played" clip on the drum track: every second eighth late.
    let ons: Vec<Note> = (0..8)
        .map(|i| {
            let late = if i % 2 == 1 { 0.06 } else { 0.0 };
            Note(
                i as f64 * 0.5 + late,
                0.2,
                36,
                if i % 2 == 1 { 70 } else { 120 },
                9,
            )
        })
        .collect();
    let mut gc = midi_clip(77, 0.0, 4.0, "FEEL", ons, vec![]);
    gc.start = 0.0;
    let tid = fx.p.tracks[0].id;
    fx.apply(&[Action::Op(Op::AddClip {
        track: tid,
        clip: gc,
    })]);
    let gid = fx.p.tracks[0]
        .clips
        .iter()
        .find(|c| c.name == "FEEL")
        .map(|c| c.id)
        .expect("the groove clip");
    let mut v = view(&fx);
    fx.ui.grid = 0.5;
    v.tool_act(
        tools::ToolAct::Groove(Some((tid, gid))),
        &fx.ctx(),
        &mut Vec::new(),
    );
    let g = v.groove.clone().expect("a groove");
    assert!(g.name.contains("FEEL"));
    assert!(v.qstrip);
    // A note on the off eighth moves 0.06 late.
    let n = notes(&fx);
    let i = n.iter().position(|n| n.0 == 5.5).unwrap();
    v.sel = vec![i];
    fx.ui.strength = 1.0;
    key(&mut v, &mut fx, text("q"));
    let moved = notes(&fx)[v.selection()[0]];
    assert!((moved.0 - 5.56).abs() < 1e-6, "{}", moved.0);
    // Record quantize: the REC Q button sets the grid on the click.
    let mut out = Vec::new();
    let r = item_rect(&v, Hw::QRec);
    v.mouse(&down(r.cx(), r.cy()), VIEW, &fx.ctx(), &mut out);
    fx.apply(&out);
    assert_eq!(fx.p.click.rec_quantize, 0.5);
    let _ = std::fs::remove_dir_all(d);
}

/// The note menu on a note has the 1.4 groups, each with rows.
#[test]
fn the_note_menu_has_select_length_transform_and_view() {
    let d = tmpdir("menu-14");
    let mut fx = demo(&d);
    let mut v = view(&fx);
    let (x, y) = note_at(&v, &fx, 0);
    let mut out = Vec::new();
    let rd = ms(
        MouseEv::Down {
            button: 3,
            double: false,
        },
        x,
        y,
    );
    v.mouse(&rd, VIEW, &fx.ctx(), &mut out);
    v.mouse(
        &ms(MouseEv::Up { button: 3 }, x, y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    fx.apply(&out);
    let m = v.note_menu.as_ref().expect("menu");
    let labels = menu_labels(m);
    for want in ["MUTE", "SELECT", "LENGTH", "TRANSFORM", "VIEW", "VELOCITY"] {
        assert!(labels.iter().any(|l| l == want), "{want} in {labels:?}");
    }
    let _ = std::fs::remove_dir_all(d);
}

/// Offscreen pictures of the 1.4 tools (`NIRUDAW_SHOTS=<dir>`).
#[test]
fn tool_pictures() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let d = tmpdir("tool-shots");
    let mut fx = demo(&d);
    fx.ui.scale = Some((2, "Minor".into()));
    for theme in ["niru-noir", "niru-carl-larsson"] {
        fx.theme(theme);
        let short = if theme == "niru-noir" {
            "noir"
        } else {
            "light"
        };
        for (w, h) in [(1920.0, 1080.0), (1280.0, 720.0)] {
            let r = R::new(0.0, 41.0, w, h - 65.0);
            let mut v = EditView::new();
            let mut o = Vec::new();
            v.mouse(&ms(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
            let n = notes(&fx);
            v.sel = (0..n.len())
                .filter(|&i| n[i].0 == 0.0 && n[i].2 < 60)
                .collect();
            v.istrip = true;
            v.qstrip = true;
            v.swing = 0.58;
            v.vel_colors = true;
            let name = |s: &str| out.join(format!("tools-{s}-{short}-{}.png", w as u32));
            shot(&mut v, &fx, w, h, 1.0, &name("inspector"));
            v.scale_view = true;
            v.row_h = 18.0;
            shot(&mut v, &fx, w, h, 1.0, &name("scale-rows"));
            v.istrip = false;
            v.qstrip = false;
            v.vel_colors = false;
            // A muted pair and the chord tag.
            let mut c = fx.clip(MELODY);
            if let Some(t) = c.midi_mut() {
                for n in t.notes.iter_mut().filter(|n| n.0 >= 16.0 && n.0 < 20.0) {
                    n.set_muted(true);
                }
            }
            let mut fx2 = demo(&d);
            fx2.pal = fx.pal;
            fx2.ui.scale = fx.ui.scale.clone();
            fx2.apply(&[Action::Op(Op::SetClip { clip: c })]);
            let mut v2 = EditView::new();
            v2.mouse(&ms(MouseEv::Move, 1.0, 1.0), r, &fx2.ctx(), &mut o);
            let n = notes(&fx2);
            v2.sel = (0..n.len())
                .filter(|&i| n[i].0 == 0.0 && n[i].2 < 60)
                .collect();
            shot(&mut v2, &fx2, w, h, 1.0, &name("muted-chord"));
            // The note menu with TRANSFORM open.
            let (x, y) = {
                let c = fx2.clip(MELODY);
                let nn = c.midi().unwrap().notes[v2.sel[0]];
                let rr = v2.note_rect(c.start, &nn);
                (rr.x + 6.0, rr.cy())
            };
            let rd = ms(
                MouseEv::Down {
                    button: 3,
                    double: false,
                },
                x,
                y,
            );
            v2.mouse(&rd, r, &fx2.ctx(), &mut o);
            v2.mouse(&ms(MouseEv::Up { button: 3 }, x, y), r, &fx2.ctx(), &mut o);
            if let Some(m) = v2.note_menu.as_mut() {
                let i = menu_labels(m)
                    .iter()
                    .position(|l| l == "TRANSFORM")
                    .unwrap();
                let rr = m.row_rect(i);
                m.hover_at(rr.cx(), rr.cy());
            }
            shot(&mut v2, &fx2, w, h, 1.0, &name("menu"));
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_audio_editor_selects_cuts_slips_and_has_a_menu() {
    use crate::ui::clipmenu::ClipAct;
    use crate::ui::menu::Row;
    let d = tmpdir("audio14");
    let mut fx = demo(&d);
    fx.ui.edit_clip = Some(AUDIO);
    fx.ui.zero = false;
    fx.ui.snap = false;
    let mut v = view(&fx);
    let y = v.geo.roll.y + v.geo.roll.h * 0.6;
    let c = fx.clip(AUDIO);
    // A right click on the wave: the clip menu (the owner's bug: nothing
    // happened), with SPLIT HERE and no rows Edit cannot do.
    let mut out = Vec::new();
    v.mouse(
        &ms(
            MouseEv::Down {
                button: 3,
                double: false,
            },
            v.x_of(8.0),
            y,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    let m = v.au.menu.as_ref().expect("a menu");
    let labels: Vec<String> = m
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Item { label, .. } | Row::Sub { label, .. } | Row::Chips { label, .. } => {
                Some(label.clone())
            }
            _ => None,
        })
        .collect();
    assert!(labels.iter().any(|l| l == "SPLIT HERE"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "RENAME" || l == "OPEN IN EDIT"));
    key(&mut v, &mut fx, KeyEvent::key(Key::Escape));
    assert!(v.au.menu.is_none());
    // A drag on the wave selects; Delete takes it out in one step and
    // closes the gap.
    let (x0, x1) = (v.x_of(8.0), v.x_of(10.0));
    let out = gesture!(v, fx, down(x0, y), (x1, y), Mods::default());
    assert!(ops(&out).is_empty(), "a selection changes nothing");
    let s = v.au.sel.expect("a selection");
    let per_beat = fx.tm.rate * 60.0 / 72.0;
    assert!(
        (s.len() as f64 - 2.0 * per_beat).abs() < 200.0,
        "{}",
        s.len()
    );
    // The menu now leads with the selection's edits.
    let mut out = Vec::new();
    v.mouse(
        &ms(
            MouseEv::Down {
                button: 3,
                double: false,
            },
            v.x_of(9.0),
            y,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(v.au.menu.as_ref().unwrap().rows.iter().any(|r| matches!(
        r,
        Row::Item {
            act: Some(ClipAct::Range(..)),
            ..
        }
    )));
    key(&mut v, &mut fx, KeyEvent::key(Key::Escape));
    let track_frames = |fx: &Fx| -> u64 {
        let tid = fx.p.find_clip(AUDIO).unwrap().0.id;
        fx.p.track(tid)
            .unwrap()
            .clips
            .iter()
            .filter_map(|c| match &c.data {
                ClipData::Audio { frames, .. } => Some(*frames),
                _ => None,
            })
            .sum()
    };
    let before = track_frames(&fx);
    let frames0 = match fx.clip(AUDIO).data {
        ClipData::Audio { frames, .. } => frames,
        _ => 0,
    };
    let out = key(&mut v, &mut fx, KeyEvent::key(Key::Delete));
    assert_eq!(ops(&out).len(), 1, "one undo step");
    let ClipData::Audio { frames, .. } = fx.clip(AUDIO).data else {
        panic!()
    };
    assert!(frames < frames0, "the clip ends at the range");
    assert_eq!(
        track_frames(&fx),
        before - s.len(),
        "the rest follows at once"
    );
    assert!(v.au.sel.is_none());
    // Alt+click splits there; Alt+drag slips the audio inside the clip.
    let mut out = Vec::new();
    let xs = v.x_of(c.start + 2.0);
    v.mouse(
        &with(down(xs, y), false, false, true),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, xs, y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Op(Op::SplitClips { .. }))));
    let src0 = fx.clip(AUDIO).audio().unwrap().src;
    let out = gesture!(
        v,
        fx,
        with(down(xs, y), false, false, true),
        (xs + 30.0, y),
        Mods::default()
    );
    assert_eq!(ops(&out).len(), 1);
    assert!(
        fx.clip(AUDIO).audio().unwrap().src < src0,
        "the audio moved later"
    );
    assert_eq!(fx.clip(AUDIO).start, c.start, "the clip stays");
    // The arrows nudge the clip by the grid; Shift by 10 ms.
    let out = key(&mut v, &mut fx, KeyEvent::key(Key::Right));
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Op(Op::MoveClips { beats, .. }) if *beats > 0.0)));
    let mut k = KeyEvent::key(Key::Left);
    k.shift = true;
    let out = key(&mut v, &mut fx, k);
    let ms10 = 0.01 * 72.0 / 60.0;
    assert!(out.iter().any(
        |a| matches!(a, Action::Op(Op::MoveClips { beats, .. }) if (*beats + ms10).abs() < 1e-6)
    ));
    // Alt+wheel: a taller wave, not a louder clip.
    let mut out = Vec::new();
    v.mouse(
        &with(
            ms(MouseEv::Wheel { dx: 0.0, dy: 1.0 }, xs, y),
            false,
            false,
            true,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert_eq!(v.au.vzoom, 2.0);
    assert!(ops(&out).is_empty());
    let _ = std::fs::remove_dir_all(d);
}

/// Chance and ratchet notes (marks, the inspector, the PLAY submenu) and
/// the audio range menu with PROCESS SELECTION: the menus stay inside the
/// view at 1280x720 and 1920x1080 in both looks (pictures with
/// `NIRUDAW_SHOTS=<dir>`).
#[test]
fn chance_ratchet_and_range_menus_fit() {
    use crate::ui::menu::Row;
    let out_dir = std::env::var_os("NIRUDAW_SHOTS").map(PathBuf::from);
    if let Some(o) = &out_dir {
        std::fs::create_dir_all(o).unwrap();
    }
    let d = tmpdir("more-shots");
    let inside = |rs: Vec<R>, r: R, what: &str| {
        for q in rs {
            assert!(
                q.x >= r.x - 0.5
                    && q.y >= r.y - 0.5
                    && q.right() <= r.right() + 0.5
                    && q.bottom() <= r.bottom() + 0.5,
                "{what}: {q:?} outside {r:?}"
            );
        }
    };
    for theme in ["niru-noir", "niru-carl-larsson"] {
        let short = if theme == "niru-noir" {
            "noir"
        } else {
            "light"
        };
        for (w, h) in [(1920.0, 1080.0), (1280.0, 720.0)] {
            let r = R::new(0.0, 41.0, w, h - 65.0);
            let name = |s: &str| {
                out_dir
                    .as_ref()
                    .map(|o| o.join(format!("more-{s}-{short}-{}.png", w as u32)))
            };
            // The melody: notes from beat 16 to 24 get chances and ratchets.
            let mut fx = demo(&d);
            fx.theme(theme);
            let mut c = fx.clip(MELODY);
            if let Some(t) = c.midi_mut() {
                for (k, n) in t
                    .notes
                    .iter_mut()
                    .filter(|n| n.0 >= 4.0 && n.0 < 12.0)
                    .enumerate()
                {
                    if k % 2 == 0 {
                        n.set_chance(50);
                    } else {
                        n.set_ratchet(4);
                    }
                }
            }
            fx.apply(&[Action::Op(Op::SetClip { clip: c })]);
            fx.ui.edit_clip = Some(MELODY);
            let mut v = EditView::new();
            let mut o = Vec::new();
            // The inspector is on before the first layout (as when it is
            // switched on with Shift+I).
            v.istrip = true;
            v.mouse(&ms(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
            let n = notes(&fx);
            v.sel = (0..n.len())
                .filter(|&i| n[i].0 >= 4.0 && n[i].0 < 12.0)
                .collect();
            assert!(v.sel.len() >= 2);
            assert_eq!(v.field_text(Hw::IChance, &fx.ctx()), "CHANCE  MIXED");
            if let Some(p) = name("chance-ratchet") {
                shot(&mut v, &fx, w, h, 1.0, &p);
            }
            // The note menu with PLAY open.
            let roll = v.geo.roll;
            let rr = v
                .sel
                .iter()
                .map(|&i| v.note_rect(fx.clip(MELODY).start, &n[i]))
                .find(|q| roll.contains(q.x + 4.0, q.cy()))
                .expect("a selected note in view");
            let (x, y) = (rr.x + 4.0, rr.cy());
            v.mouse(
                &ms(
                    MouseEv::Down {
                        button: 3,
                        double: false,
                    },
                    x,
                    y,
                ),
                r,
                &fx.ctx(),
                &mut o,
            );
            v.mouse(&ms(MouseEv::Up { button: 3 }, x, y), r, &fx.ctx(), &mut o);
            let m = v.note_menu.as_mut().expect("the note menu");
            let labels = menu_labels(m);
            let i = labels
                .iter()
                .position(|l| l.starts_with("PLAY"))
                .unwrap_or_else(|| panic!("PLAY: {labels:?} at {x},{y} {rr:?}"));
            let pr = m.row_rect(i);
            m.hover_at(pr.cx(), pr.cy());
            let sub = m.sub.as_ref().expect("PLAY opens");
            assert!(matches!(sub.1.rows[0], Row::Chips { .. }));
            inside(m.rects(), r, "note menu");
            if let Some(p) = name("play-menu") {
                shot(&mut v, &fx, w, h, 1.0, &p);
            }
            // The audio clip: a range and its menu (PROCESS SELECTION).
            let mut fx = demo(&d);
            fx.theme(theme);
            fx.ui.edit_clip = Some(AUDIO);
            fx.ui.zero = false;
            fx.ui.snap = false;
            let mut v = EditView::new();
            v.mouse(&ms(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
            let y = v.geo.roll.y + v.geo.roll.h * 0.6;
            let (x0, x1) = (v.x_of(8.0), v.x_of(10.0));
            v.mouse(&down(x0, y), r, &fx.ctx(), &mut o);
            v.mouse(&ms(MouseEv::Drag, x1, y), r, &fx.ctx(), &mut o);
            v.mouse(&ms(MouseEv::Up { button: 1 }, x1, y), r, &fx.ctx(), &mut o);
            assert!(v.au.sel.is_some(), "a range");
            // Right click near the bottom right: the worst place for a tall menu.
            let (mx, my) = (v.x_of(9.0), v.geo.roll.bottom() - 10.0);
            v.mouse(
                &ms(
                    MouseEv::Down {
                        button: 3,
                        double: false,
                    },
                    mx,
                    my,
                ),
                r,
                &fx.ctx(),
                &mut o,
            );
            let m = v.au.menu.as_ref().expect("the range menu");
            let labels = menu_labels(m);
            assert!(
                labels.iter().any(|l| l.starts_with("PROCESS")),
                "{labels:?}"
            );
            inside(m.rects(), r, "range menu");
            if let Some(p) = name("range-menu") {
                shot(&mut v, &fx, w, h, 1.0, &p);
            }
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

// 1.7.0 edit (after the macros it uses)
#[path = "edit_mouse_tests.rs"]
mod mouse17;

// 1.9.0 edit
#[path = "edit19_tests.rs"]
mod edit19;

// 1.12.0 bass
#[path = "edit_bass_tests.rs"]
mod bass_tests;

// 1.16 drummer
#[path = "edit_drummer_tests.rs"]
mod drummer_tests;

// ----- 1.16.1 drum scroll -----

/// A drum track (no plugin) with hits on 90 keys: more rows than the
/// grid shows, as a big kit (MORBID has about 70).
fn big_kit(name: &str) -> (Fx, PathBuf) {
    let d = tmpdir(name);
    let mut fx = demo(&d);
    let mut t = track(7, "KIT", TrackKind::Instrument, None, 2);
    t.drum.mode = HitsMode::Hits;
    let hits = (0..90u8)
        .map(|k| Note((k % 16) as f64 * 0.25, 0.25, 30 + k, 100, 0))
        .collect();
    t.clips
        .push(Arc::new(midi_clip(71, 0.0, 4.0, "KIT", hits, vec![])));
    fx.p.tracks.push(Arc::new(t));
    fx.ui.edit_clip = Some(71);
    fx.ui.track = Some(7);
    fx.version += 1;
    (fx, d)
}

#[test]
fn drum_rows_scroll_with_the_touchpad_wheel_keys_and_a_bar() {
    let (mut fx, d) = big_kit("drum-scroll");
    let mut v = view(&fx);
    assert!(v.geo.hits, "drum mode");
    let n = v.drum_rows(&fx.ctx()).len();
    assert!(n >= 90, "{n} rows");
    assert_eq!(v.drum_n, n);
    let roll = v.geo.roll;
    let (x, y) = (roll.x + roll.w * 0.5, roll.cy());
    // The bar: shown because the rows do not all fit.
    let vb = v.vbar().expect("drum rows bar");
    assert!(vb.vertical && vb.needed());
    assert!(vb.at.right() <= roll.right() + 0.5);
    // Smooth scrolling (XI2, a touchpad or a smooth wheel) moves the rows
    // (1.16.0 only moved the piano roll's hidden rows).
    let mut out = Vec::new();
    assert!(v.mouse(
        &ms(MouseEv::Smooth { dx: 0.0, dy: -1.0 }, x, y),
        VIEW,
        &fx.ctx(),
        &mut out
    ));
    assert!((v.drum_scroll - 3.0).abs() < 1e-4, "{}", v.drum_scroll);
    // Over the row names too.
    let keys = v.geo.keys;
    v.mouse(
        &ms(MouseEv::Smooth { dx: 0.0, dy: -0.5 }, keys.cx(), y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!((v.drum_scroll - 4.5).abs() < 1e-4, "{}", v.drum_scroll);
    // The classic wheel: three rows a click.
    v.mouse(
        &ms(MouseEv::Wheel { dx: 0.0, dy: -1.0 }, x, y),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!((v.drum_scroll - 7.5).abs() < 1e-4, "{}", v.drum_scroll);
    // Up/Down with nothing selected: a row.
    key(&mut v, &mut fx, KeyEvent::key(Key::Up));
    assert!((v.drum_scroll - 6.5).abs() < 1e-4, "{}", v.drum_scroll);
    key(&mut v, &mut fx, KeyEvent::key(Key::Down));
    assert!((v.drum_scroll - 7.5).abs() < 1e-4, "{}", v.drum_scroll);
    // PgDn: a page (all but a row of what shows), PgUp back.
    let vis = v.drum_visible();
    key(&mut v, &mut fx, KeyEvent::key(Key::PageDown));
    assert!(
        (v.drum_scroll - (7.5 + vis - 1.0)).abs() < 1e-3,
        "{} vis {vis}",
        v.drum_scroll
    );
    key(&mut v, &mut fx, KeyEvent::key(Key::PageUp));
    assert!((v.drum_scroll - 7.5).abs() < 1e-3, "{}", v.drum_scroll);
    // Never past the last row.
    for _ in 0..10 {
        key(&mut v, &mut fx, KeyEvent::key(Key::PageDown));
    }
    let max = n as f32 - vis;
    assert!(
        (v.drum_scroll - max).abs() < 1e-3,
        "{} max {max}",
        v.drum_scroll
    );
    // The last row is on screen.
    let last = v.drum_row_y(n - 1, n);
    assert!(last >= roll.y && last < roll.bottom(), "{last}");
    // The bar's thumb drags back to the top.
    let mut pm = tiny_skia::Pixmap::new(VIEW.w as u32, VIEW.h as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    v.draw(&mut c, VIEW, &fx.ctx());
    drop(c);
    let t = v.vbar().unwrap().thumb();
    v.mouse(
        &ms(
            MouseEv::Down {
                button: 1,
                double: false,
            },
            t.cx(),
            t.cy(),
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    v.mouse(
        &ms(MouseEv::Drag, t.cx(), roll.y - 400.0),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, 0.0, 0.0),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(v.drum_scroll.abs() < 1e-3, "{}", v.drum_scroll);
    // A click in the trough below the thumb pages down.
    let b = v.vbar().unwrap();
    v.mouse(
        &ms(
            MouseEv::Down {
                button: 1,
                double: false,
            },
            b.at.cx(),
            b.at.bottom() - 3.0,
        ),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    v.mouse(
        &ms(MouseEv::Up { button: 1 }, 0.0, 0.0),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert!(v.drum_scroll > 1.0, "{}", v.drum_scroll);
    // No hit was added or removed on the way.
    let c = fx.clip(71);
    assert_eq!(c.midi().unwrap().notes.len(), 90);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_kit_that_fits_has_no_drum_bar_and_does_not_scroll() {
    let (mut fx, d) = big_kit("drum-fit");
    let t = fx.p.tracks.iter_mut().find(|t| t.id == 7).unwrap();
    let t = Arc::make_mut(t);
    let c = Arc::make_mut(&mut t.clips[0]);
    if let ClipData::Midi { takes, .. } = &mut c.data {
        takes[0].notes.retain(|n| n.2 >= 36 && n.2 <= 40);
    }
    fx.version += 1;
    let mut v = view(&fx);
    assert!(v.geo.hits);
    assert!(v.vbar().is_none(), "{} rows fit", v.drum_n);
    let roll = v.geo.roll;
    let mut out = Vec::new();
    v.mouse(
        &ms(MouseEv::Smooth { dx: 0.0, dy: -2.0 }, roll.cx(), roll.cy()),
        VIEW,
        &fx.ctx(),
        &mut out,
    );
    assert_eq!(v.drum_scroll, 0.0);
    key(&mut v, &mut fx, KeyEvent::key(Key::PageDown));
    assert_eq!(v.drum_scroll, 0.0);
    let _ = std::fs::remove_dir_all(d);
}

/// The Edit view in Record's lower pane (a short rect): the wheel, the
/// touchpad and the bar work there too.
#[test]
fn drum_rows_scroll_in_the_record_split_pane() {
    let (fx, d) = big_kit("drum-split");
    let pane = R::new(0.0, 420.0, 1366.0, 300.0);
    let mut v = EditView::new();
    let mut out = Vec::new();
    v.mouse(&ms(MouseEv::Move, 1.0, 430.0), pane, &fx.ctx(), &mut out);
    assert!(v.geo.hits);
    let roll = v.geo.roll;
    assert!(roll.y >= pane.y && roll.bottom() <= pane.bottom() + 0.5);
    assert!(v.vbar().is_some(), "bar in the pane");
    v.mouse(
        &ms(MouseEv::Smooth { dx: 0.0, dy: -2.0 }, roll.cx(), roll.cy()),
        pane,
        &fx.ctx(),
        &mut out,
    );
    assert!((v.drum_scroll - 6.0).abs() < 1e-4, "{}", v.drum_scroll);
    let _ = std::fs::remove_dir_all(d);
}

// 1.19 spectrum
#[test]
fn spectrum_shows_the_clip_as_a_spectrogram_made_in_the_background() {
    let d = tmpdir("spectrum");
    let mut fx = demo(&d);
    fx.ui.edit_clip = Some(AUDIO);
    let mut v = view(&fx);
    assert!(v.geo.audio);
    let b = v
        .geo
        .items
        .iter()
        .find(|i| i.0 == Hw::Spectrum)
        .map(|i| i.1)
        .expect("SPECTRUM in the audio header");
    let mut out = Vec::new();
    v.mouse(&down(b.cx(), b.cy()), VIEW, &fx.ctx(), &mut out);
    assert!(v.au.spectrum);
    let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
    let mut fonts = Fonts::new();
    let roll = v.geo.roll;
    let colours = |pm: &tiny_skia::Pixmap| {
        let mut set = std::collections::HashSet::new();
        let w = pm.width() as usize;
        for y in (roll.y as usize + 10..roll.bottom() as usize - 10).step_by(3) {
            for x in (roll.x as usize + 30..roll.right() as usize).step_by(5) {
                let p = pm.pixels()[y * w + x];
                set.insert((p.red(), p.green(), p.blue()));
            }
        }
        set.len()
    };
    {
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, VIEW, &fx.ctx());
    }
    // It arrives from the worker; then it is drawn over the roll.
    let cache = super::spectro::cache();
    let t = std::time::Instant::now();
    while cache.made.load(std::sync::atomic::Ordering::Acquire) < 2
        && t.elapsed() < std::time::Duration::from_secs(30)
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    {
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, VIEW, &fx.ctx());
    }
    if let Some(out) = std::env::var_os("NIRUDAW_SHOTS") {
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        pm.save_png(out.join("edit-spectrum.png")).unwrap();
    }
    let spec = colours(&pm);
    assert!(spec > 40, "a spectrogram has many shades: {spec}");
    // Off again: the wave (few colours).
    v.mouse(&down(b.cx(), b.cy()), VIEW, &fx.ctx(), &mut out);
    assert!(!v.au.spectrum);
    {
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, VIEW, &fx.ctx());
    }
    assert!(colours(&pm) < spec);
    let _ = std::fs::remove_dir_all(d);
}
