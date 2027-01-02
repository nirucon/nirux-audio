//! The INSTRUMENT page: SAMPLE MY INSTRUMENT. On the left what to record
//! (name, kind, zones or notes, layers and takes, the input; HARDWARE for
//! MIDI autosampling), on the right what to play next, the level, the
//! progress grid (a click picks a cell, REDO records it again) and MAKE
//! PACK, which writes the NIRU-INST pack and plays it in MULTI at once.
//!
//! The recording is the studio's own recorder (track input, an audio
//! input or the desktop through PipeWire): while the wizard records, the
//! studio's worker hands every block to [`feed`] instead of the take.
use super::auto::{self, AutoPlan, MidiOut, Run};
use super::{keep, layer_word, note_name, process, write, Kind, Plan, Session, PERC_ZONES};
use crate::params::*;
use crate::studio::{self, Studio, REC_IDLE, SRC_DESKTOP, SRC_INPUT, SRC_TRACK};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{self as kit, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// Text slots (see `STRINGS` in lib.rs).
pub const SLOT_OWN_NAME: usize = 13;
pub const SLOT_OWN_ZONES: usize = 14;

/// What the page and the recorder share.
#[derive(Default)]
pub struct Wizard {
    pub plan: Plan,
    /// HARDWARE: MIDI autosampling.
    pub hardware: bool,
    pub auto: AutoPlan,
    pub midi_outs: Vec<String>,
    pub midi_pick: Option<usize>,
    pub session: Option<Session>,
    /// The wizard owns the studio's recorder.
    pub recording: bool,
    run: Option<Run>,
    midi: Option<Box<dyn MidiOut + Send>>,
    run_audio: Vec<Vec<f32>>,
    /// The threshold start of the RECORD page, given back after.
    thresh_was: Option<bool>,
    /// What MAKE PACK found and where it went.
    pub report: Vec<String>,
    pub made: Option<std::path::PathBuf>,
    pub busy: bool,
    /// The cell filled last (it flashes).
    pub flash: Option<usize>,
    pub level: f32,
    pub hover: Option<Act>,
    pub scroll: usize,
    pub gen: u64,
    seen_strings: u64,
}

impl Wizard {
    fn bump(&mut self) {
        self.gen = self.gen.wrapping_add(1);
    }

    /// The plan the grid shows: the hardware run's, or the plan.
    pub fn grid_plan(&self) -> Plan {
        if let Some(s) = &self.session {
            return s.plan.clone();
        }
        if self.hardware {
            self.auto.plan()
        } else {
            self.plan.clone()
        }
    }

    /// The session has takes: the grid may not change shape.
    pub fn locked(&self) -> bool {
        self.session
            .as_ref()
            .map(|s| s.filled() > 0)
            .unwrap_or(false)
    }
}

/// A MIDI output through the ALSA sequencer.
struct SeqOut(niruio::midi::VirtualKeys);

impl MidiOut for SeqOut {
    fn send(&mut self, msg: [u8; 3]) -> Result<(), String> {
        self.0.send(msg)
    }
}

fn open_midi(name: &str) -> Result<Box<dyn MidiOut + Send>, String> {
    let v = niruio::midi::VirtualKeys::open("NIRUSAMPLE", "autosample")?;
    v.connect_to(name)?;
    Ok(Box::new(SeqOut(v)))
}

/// Whether the wizard records now (the studio's worker asks).
pub fn owns_recording(s: &Studio) -> bool {
    s.own.lock().map(|w| w.recording).unwrap_or(false)
}

/// Keep the name and zones typed in the text slots.
fn sync_strings(s: &Studio, w: &mut Wizard) {
    let g = s.shared.strings_gen.load(Ordering::Acquire);
    if g == w.seen_strings {
        return;
    }
    w.seen_strings = g;
    let name = s.shared.string(SLOT_OWN_NAME);
    if !name.trim().is_empty() {
        w.plan.name = name.trim().to_string();
        w.auto.name = w.plan.name.clone();
        if let Some(se) = w.session.as_mut() {
            se.plan.name = w.plan.name.clone();
        }
    }
    let zones = s.shared.string(SLOT_OWN_ZONES);
    let z: Vec<String> = zones
        .split(',')
        .map(|z| z.trim().to_uppercase())
        .filter(|z| !z.is_empty())
        .take(24)
        .collect();
    if !z.is_empty() && !w.locked() {
        w.plan.zones = z;
    }
}

/// Start recording the next cells (or the hardware run).
pub fn start(s: &Studio) {
    if s.rec.load(Ordering::Acquire) != REC_IDLE {
        s.note("Recording already: stop it first");
        return;
    }
    {
        let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
        sync_strings(s, &mut w);
        if w.busy {
            return;
        }
        if w.hardware {
            let Some(name) = w.midi_pick.and_then(|i| w.midi_outs.get(i)).cloned() else {
                drop(w);
                s.note("Pick a MIDI output first (MIDI OUT)");
                return;
            };
            match open_midi(&name) {
                Ok(m) => w.midi = Some(m),
                Err(e) => {
                    drop(w);
                    s.note(e);
                    return;
                }
            }
            let ap = w.auto.clone();
            w.run = Some(Run::new(ap, s.sr));
            w.run_audio = vec![Vec::new(), Vec::new()];
            w.session = None;
        } else {
            let plan = w.plan.clone();
            let keep_old = w
                .session
                .as_ref()
                .map(|se| se.plan.cells() == plan.cells() && se.plan.kind == plan.kind)
                .unwrap_or(false);
            if !keep_old {
                w.session = Some(Session::new(plan, s.sr));
            }
            let (sort, den, sus) = (w.plan.sort_layers, w.plan.denoise, w.plan.sustains);
            if let Some(se) = w.session.as_mut() {
                se.plan.sort_layers = sort;
                se.plan.denoise = den;
                se.plan.sustains = sus;
                if se.done() {
                    drop(w);
                    s.note("Every cell is recorded: pick one and REDO, or MAKE PACK");
                    return;
                }
                se.start_pass();
            }
        }
        w.recording = true;
        w.report.clear();
        w.bump();
    }
    let was = {
        let mut st = s.state();
        let was = st.thresh_on;
        st.thresh_on = false;
        was
    };
    s.rec_start();
    if s.rec.load(Ordering::Acquire) == REC_IDLE {
        // It did not start (no input chosen, no PipeWire): say so.
        let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
        w.recording = false;
        w.run = None;
        w.midi = None;
        if let Some(se) = w.session.as_mut() {
            se.end_pass();
        }
        w.bump();
        s.state().thresh_on = was;
        return;
    }
    s.own.lock().unwrap_or_else(|e| e.into_inner()).thresh_was = Some(was);
    s.note(if owns_hardware(s) {
        "Autosampling: every note is played and recorded"
    } else {
        "Recording: play what the page asks, each hit is taken by itself"
    });
}

fn owns_hardware(s: &Studio) -> bool {
    s.own.lock().map(|w| w.run.is_some()).unwrap_or(false)
}

/// Stop recording (the last blocks are taken first).
pub fn stop(s: &Studio) {
    if !owns_recording(s) {
        return;
    }
    s.record_step();
    s.rec.store(REC_IDLE, Ordering::Release);
    let cap = s.state().capture.take();
    if let Some(c) = cap {
        c.stop();
    }
    let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
    w.recording = false;
    if let Some(t) = w.thresh_was.take() {
        s.state().thresh_on = t;
    }
    if let Some(mut run) = w.run.take() {
        let mut midi = w.midi.take();
        if let Some(m) = midi.as_mut() {
            run.stop(m.as_mut());
        }
        let audio = std::mem::take(&mut w.run_audio);
        let frames = audio.first().map(Vec::len).unwrap_or(0);
        if frames > 0 {
            let (se, lat) = auto::to_session(&run.ap, &run.steps, audio, s.sr);
            let got = se.filled();
            w.session = Some(se);
            w.report = vec![format!(
                "{got} notes recorded, round trip {:.1} ms",
                lat as f32 * 1000.0 / s.sr
            )];
        }
    } else if let Some(se) = w.session.as_mut() {
        se.end_pass();
    }
    w.bump();
    drop(w);
    s.note("Stopped");
    s.bump();
}

/// The studio's worker: recorded interleaved stereo for the wizard.
pub fn feed(s: &Studio, buf: &[f32], err: Option<String>) {
    let mut finished = false;
    {
        let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
        let peak = buf.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        w.level = w.level.max(peak);
        if w.run.is_some() {
            let mut audio = std::mem::take(&mut w.run_audio);
            if audio.len() < 2 {
                audio = vec![Vec::new(), Vec::new()];
            }
            for f in buf.chunks_exact(2) {
                audio[0].push(f[0]);
                audio[1].push(f[1]);
            }
            let frames = audio[0].len();
            w.run_audio = audio;
            let mut midi = w.midi.take();
            let mut done = false;
            if let (Some(run), Some(m)) = (w.run.as_mut(), midi.as_mut()) {
                match run.tick(frames, m.as_mut()) {
                    Ok(d) => done = d,
                    Err(e) => {
                        s.note(format!("MIDI: {e}"));
                        done = true;
                    }
                }
            }
            w.midi = midi;
            finished = done;
        } else if !buf.is_empty() {
            let mut flash = None;
            if let Some(se) = w.session.as_mut() {
                let got = se.feed_interleaved(buf, 2);
                flash = got.last().copied();
                finished = se.done();
            }
            if flash.is_some() {
                w.flash = flash;
            }
            w.bump();
        }
        if err.is_some() {
            finished = true;
        }
    }
    if let Some(e) = err {
        s.note(e);
    }
    if finished {
        // Not from inside record_step's own call of stop.
        s.rec.store(REC_IDLE, Ordering::Release);
        let cap = s.state().capture.take();
        if let Some(c) = cap {
            c.stop();
        }
        let hw = owns_hardware(s);
        finish_stop(s);
        s.note(if hw {
            "Autosampling done: MAKE PACK"
        } else {
            "Every cell is recorded: MAKE PACK (or REDO a cell)"
        });
    }
    s.bump();
}

/// `stop` without the last drain (the worker is in it already).
fn finish_stop(s: &Studio) {
    let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
    w.recording = false;
    if let Some(t) = w.thresh_was.take() {
        s.state().thresh_on = t;
    }
    if let Some(mut run) = w.run.take() {
        let mut midi = w.midi.take();
        if let Some(m) = midi.as_mut() {
            run.stop(m.as_mut());
        }
        let audio = std::mem::take(&mut w.run_audio);
        let (se, lat) = auto::to_session(&run.ap, &run.steps, audio, s.sr);
        w.report = vec![format!(
            "{} notes recorded, round trip {:.1} ms",
            se.filled(),
            lat as f32 * 1000.0 / s.sr
        )];
        w.session = Some(se);
    } else if let Some(se) = w.session.as_mut() {
        se.end_pass();
    }
    w.bump();
}

/// MAKE PACK: process, write the pack, keep the session, play it in
/// MULTI. Runs on the studio's worker.
pub fn make(s: &Studio) {
    let session = {
        let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
        sync_strings(s, &mut w);
        if w.busy || w.recording {
            return;
        }
        let Some(mut se) = w.session.take() else {
            drop(w);
            s.note("Record something first");
            return;
        };
        se.plan.name = w.plan.name.clone();
        se.plan.sort_layers = w.plan.sort_layers;
        se.plan.denoise = w.plan.denoise;
        w.busy = true;
        w.bump();
        se
    };
    s.run("Make pack", move |s| {
        let (smp, rep) = process::process(&session, &s.job);
        let home = crate::multi::home::home();
        let dir = write::target_dir(&session.plan, &home);
        let source = "Own recording (NIRUSAMPLE, SAMPLE MY INSTRUMENT)";
        let res = write::write_pack(&session.plan, &smp, &dir, source);
        if let Some(k) = keep::dir_for(&session.plan.name) {
            let _ = keep::save(&session, &k);
        }
        let mut lines = Vec::new();
        match &res {
            Ok(wr) => {
                lines.push(format!(
                    "{} samples, {}, noise floor {:.0} dB, gain {:+.1} dB{}",
                    wr.files.len(),
                    if wr.stereo { "stereo" } else { "mono" },
                    rep.noise_floor_db,
                    rep.gain_db,
                    if rep.denoised { ", denoised" } else { "" }
                ));
                lines.push(format!(
                    "Written: {}",
                    niruaudio::preset::portable_path(&wr.dir.to_string_lossy())
                ));
                lines.extend(rep.notes.iter().cloned());
                let bad = write::check_pack(&wr.dir);
                lines.extend(bad.into_iter().map(|b| format!("Check: {b}")));
                load_in_multi(&s.shared, &wr.dir);
            }
            Err(e) => lines.push(format!("Not written: {e}")),
        }
        let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
        w.session = Some(session);
        w.report = lines;
        w.made = res.as_ref().ok().map(|r| r.dir.clone());
        w.busy = false;
        w.bump();
        drop(w);
        s.note(match res {
            Ok(_) => "The pack plays in MULTI now: try it on PLAY",
            Err(_) => "The pack was not written",
        });
    });
}

/// Play the pack in `dir` in MULTI mode (as the PACKS page chooses one).
pub fn load_in_multi(shared: &Shared, dir: &std::path::Path) {
    shared.edit(MODE, M_MULTI as f32, Gesture::Single);
    if let Some(st) = crate::multi::find(shared) {
        crate::multi::page::choose(shared, &st, dir);
    } else {
        let (p, a) = crate::multi::home::slots_for(dir, &crate::multi::home::home());
        shared.set_string(crate::multi::SLOT_PACK_ABS, &a);
        shared.set_string(crate::multi::SLOT_PACK, &p);
    }
}

/// RESUME: the session kept for this name.
pub fn resume(s: &Studio) {
    let name = s
        .own
        .lock()
        .map(|w| w.plan.name.clone())
        .unwrap_or_default();
    let Some(d) = keep::dir_for(&name) else {
        return;
    };
    match keep::load(&d) {
        Ok(se) => {
            let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
            w.plan = se.plan.clone();
            w.hardware = false;
            w.session = Some(se);
            w.report = vec!["The kept session is back: REDO cells or MAKE PACK".into()];
            w.bump();
        }
        Err(_) => s.note(format!("No kept session for {name}")),
    }
}

// ---------------------------------------------------------------- page

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Name,
    Kind(usize),
    Zones,
    ZoneAdd,
    ZoneDel,
    Lo(i32),
    Hi(i32),
    Step(i32),
    Layers(i32),
    Rrs(i32),
    NoteLen(i32),
    Release(i32),
    Channel(i32),
    MidiOut,
    MidiRefresh,
    Sustains,
    Sort,
    Denoise,
    Source,
    SourceRefresh,
    Record,
    Redo,
    New,
    Resume,
    Make,
    Cell(usize),
}

enum It {
    Panel(R, &'static str),
    Button(R, String, bool, Act),
    Text(f32, f32, Align, f32, String, bool),
    Grid(R),
    Meter(R),
    Progress(R),
}

/// The sources the wizard cycles through: (src, input index, label).
fn sources(s: &Studio) -> Vec<(usize, Option<usize>, String)> {
    let st = s.state();
    let mut v = vec![
        (SRC_TRACK, None, "TRACK INPUT".to_string()),
        (SRC_DESKTOP, None, "DESKTOP AUDIO".to_string()),
    ];
    if let Some(g) = &st.graph {
        for (i, n) in g.inputs.iter().enumerate() {
            v.push((SRC_INPUT, Some(i), n.label.to_uppercase()));
        }
    }
    v
}

fn source_label(s: &Studio) -> String {
    let (src, input) = {
        let st = s.state();
        (st.src, st.input)
    };
    sources(s)
        .into_iter()
        .find(|(a, b, _)| *a == src && (src != SRC_INPUT || *b == input))
        .map(|x| x.2)
        .unwrap_or_else(|| "TRACK INPUT".into())
}

fn secs(v: f32) -> String {
    format!("{v:.1} S")
}

fn items(s: &Studio, w: &Wizard, rect: R) -> Vec<It> {
    let mut out = Vec::new();
    let left = R::new(rect.x, rect.y, 300.0, rect.h - 30.0);
    out.push(It::Panel(left, "SAMPLE MY INSTRUMENT"));
    let (x, bw) = (left.x + 10.0, left.w - 20.0);
    let mut y = left.y + 22.0;
    let btn =
        |out: &mut Vec<It>, r: R, t: String, lit: bool, a: Act| out.push(It::Button(r, t, lit, a));
    btn(
        &mut out,
        R::new(x, y, bw, 22.0),
        format!("NAME: {}", w.plan.name.to_uppercase()),
        false,
        Act::Name,
    );
    y += 28.0;
    let kinds = ["PERCUSSION", "PITCHED", "DRONE", "HARDWARE (MIDI)"];
    let cur = if w.hardware {
        3
    } else {
        Kind::ALL
            .iter()
            .position(|k| *k == w.plan.kind)
            .unwrap_or(0)
    };
    for (k, label) in kinds.iter().enumerate() {
        let r = R::new(
            x + (k % 2) as f32 * (bw / 2.0 + 2.0),
            y + (k / 2) as f32 * 26.0,
            bw / 2.0 - 2.0,
            22.0,
        );
        btn(&mut out, r, label.to_string(), cur == k, Act::Kind(k));
    }
    y += 58.0;
    let locked = w.locked();
    // A value row: LABEL  value  [-] [+].
    let row = |out: &mut Vec<It>, y: f32, label: &str, val: String, a: fn(i32) -> Act| {
        out.push(It::Text(
            x,
            y + 5.0,
            Align::Left,
            8.5,
            label.to_string(),
            false,
        ));
        out.push(It::Text(x + 150.0, y + 5.0, Align::Right, 9.0, val, true));
        out.push(It::Button(
            R::new(x + 160.0, y, 56.0, 20.0),
            "-".into(),
            false,
            a(-1),
        ));
        out.push(It::Button(
            R::new(x + 222.0, y, 58.0, 20.0),
            "+".into(),
            false,
            a(1),
        ));
    };
    if w.hardware {
        let ap = &w.auto;
        row(&mut out, y, "LOWEST NOTE", note_name(ap.lo), Act::Lo);
        row(
            &mut out,
            y + 24.0,
            "HIGHEST NOTE",
            note_name(ap.hi),
            Act::Hi,
        );
        row(
            &mut out,
            y + 48.0,
            "EVERY",
            format!("{} ST", ap.step),
            Act::Step,
        );
        row(
            &mut out,
            y + 72.0,
            "VELOCITIES",
            format!("{}", ap.velocities.len()),
            Act::Layers,
        );
        row(&mut out, y + 96.0, "TAKES", format!("{}", ap.rrs), Act::Rrs);
        row(
            &mut out,
            y + 120.0,
            "NOTE HELD",
            secs(ap.note_s),
            Act::NoteLen,
        );
        row(
            &mut out,
            y + 144.0,
            "RELEASE",
            secs(ap.release_s),
            Act::Release,
        );
        row(
            &mut out,
            y + 168.0,
            "MIDI CHANNEL",
            format!("{}", ap.channel),
            Act::Channel,
        );
        let out_name = w
            .midi_pick
            .and_then(|i| w.midi_outs.get(i))
            .cloned()
            .unwrap_or_else(|| "NONE (REFRESH)".into());
        btn(
            &mut out,
            R::new(x, y + 194.0, bw - 80.0, 22.0),
            format!("MIDI OUT: {}", out_name.to_uppercase()),
            w.midi_pick.is_some(),
            Act::MidiOut,
        );
        btn(
            &mut out,
            R::new(x + bw - 74.0, y + 194.0, 74.0, 22.0),
            "REFRESH".into(),
            false,
            Act::MidiRefresh,
        );
        btn(
            &mut out,
            R::new(x, y + 220.0, bw / 2.0 - 2.0, 22.0),
            "SUSTAINS".into(),
            ap.sustains,
            Act::Sustains,
        );
        out.push(It::Text(
            x,
            y + 250.0,
            Align::Left,
            7.5,
            format!("ABOUT {:.0} MIN IN ALL", (ap.seconds() / 60.0).ceil()),
            false,
        ));
    } else {
        let p = &w.plan;
        if p.kind == Kind::Percussion {
            btn(
                &mut out,
                R::new(x, y, bw, 22.0),
                format!("ZONES: {}", p.zones.join(", ")),
                false,
                Act::Zones,
            );
            btn(
                &mut out,
                R::new(x, y + 26.0, bw / 2.0 - 2.0, 20.0),
                "ADD ZONE".into(),
                false,
                Act::ZoneAdd,
            );
            btn(
                &mut out,
                R::new(x + bw / 2.0 + 2.0, y + 26.0, bw / 2.0 - 2.0, 20.0),
                "REMOVE LAST".into(),
                false,
                Act::ZoneDel,
            );
        } else {
            row(&mut out, y, "LOWEST NOTE", note_name(p.lo), Act::Lo);
            row(&mut out, y + 24.0, "HIGHEST NOTE", note_name(p.hi), Act::Hi);
        }
        let y2 = y + 50.0;
        if p.kind != Kind::Percussion {
            row(&mut out, y2, "EVERY", format!("{} ST", p.step), Act::Step);
        }
        row(
            &mut out,
            y2 + 24.0,
            "VELOCITY LAYERS",
            format!("{}", p.layers()),
            Act::Layers,
        );
        row(
            &mut out,
            y2 + 48.0,
            "ROUND ROBINS",
            format!("{}", p.rrs()),
            Act::Rrs,
        );
        let fy = y2 + 76.0;
        if p.kind == Kind::Pitched {
            btn(
                &mut out,
                R::new(x, fy, bw / 3.0 - 3.0, 22.0),
                "SUSTAINS".into(),
                p.sustains,
                Act::Sustains,
            );
        }
        btn(
            &mut out,
            R::new(x + bw / 3.0, fy, bw / 3.0 - 3.0, 22.0),
            "SORT BY LEVEL".into(),
            p.sort_layers,
            Act::Sort,
        );
        btn(
            &mut out,
            R::new(x + 2.0 * bw / 3.0, fy, bw / 3.0, 22.0),
            "DENOISE".into(),
            p.denoise,
            Act::Denoise,
        );
        if locked {
            out.push(It::Text(
                x,
                fy + 30.0,
                Align::Left,
                7.5,
                "THE GRID IS SET WHILE IT HAS TAKES (NEW TO START OVER)".into(),
                false,
            ));
        }
    }
    let sy = left.bottom() - 56.0;
    out.push(It::Text(
        x,
        sy - 12.0,
        Align::Left,
        7.5,
        "RECORD FROM".into(),
        false,
    ));
    btn(
        &mut out,
        R::new(x, sy, bw - 80.0, 22.0),
        source_label(s),
        true,
        Act::Source,
    );
    btn(
        &mut out,
        R::new(x + bw - 74.0, sy, 74.0, 22.0),
        "INPUTS".into(),
        false,
        Act::SourceRefresh,
    );
    out.push(It::Text(
        x,
        sy + 28.0,
        Align::Left,
        7.0,
        "TRACK INPUT: the plugin's own input (the armed track)".into(),
        false,
    ));
    // The right side.
    let rx = rect.x + 312.0;
    let rw = rect.w - 312.0;
    let top = R::new(rx, rect.y, rw, 96.0);
    out.push(It::Panel(top, "NEXT"));
    let plan = w.grid_plan();
    let cells = plan.cells();
    let (prompt, count) = match &w.session {
        _ if w.run.is_some() => (
            "Autosampling: the notes play by themselves".to_string(),
            String::new(),
        ),
        Some(se) => (
            match se.next {
                Some(i) if !se.done() || se.recording => {
                    cells.get(i).map(|c| plan.ask(*c)).unwrap_or_default()
                }
                _ => "Every cell is recorded: MAKE PACK".into(),
            },
            format!("{} OF {}", se.filled(), cells.len()),
        ),
        None => (
            if w.hardware {
                "Pick the MIDI out and the input, then RECORD".into()
            } else {
                cells.first().map(|c| plan.ask(*c)).unwrap_or_default()
            },
            format!("0 OF {}", cells.len()),
        ),
    };
    out.push(It::Text(
        top.x + 12.0,
        top.y + 22.0,
        Align::Left,
        15.0,
        prompt.to_uppercase(),
        true,
    ));
    out.push(It::Text(
        top.right() - 12.0,
        top.y + 24.0,
        Align::Right,
        11.0,
        count,
        true,
    ));
    out.push(It::Meter(R::new(top.x + 12.0, top.y + 50.0, 260.0, 14.0)));
    let by = top.y + 66.0;
    btn(
        &mut out,
        R::new(top.x + 286.0, top.y + 46.0, 110.0, 42.0),
        if w.recording {
            "STOP".into()
        } else {
            "RECORD".into()
        },
        w.recording,
        Act::Record,
    );
    btn(
        &mut out,
        R::new(top.x + 404.0, top.y + 46.0, 70.0, 20.0),
        "REDO".into(),
        false,
        Act::Redo,
    );
    btn(
        &mut out,
        R::new(top.x + 404.0, by + 2.0, 70.0, 20.0),
        "NEW".into(),
        false,
        Act::New,
    );
    btn(
        &mut out,
        R::new(top.x + 480.0, top.y + 46.0, rw - 492.0, 20.0),
        "RESUME".into(),
        false,
        Act::Resume,
    );
    let gr = R::new(
        rx,
        top.bottom() + 8.0,
        rw,
        rect.h - 30.0 - 96.0 - 8.0 - 100.0,
    );
    out.push(It::Panel(gr, "PROGRESS"));
    out.push(It::Grid(R::new(
        gr.x + 8.0,
        gr.y + 22.0,
        gr.w - 16.0,
        gr.h - 28.0,
    )));
    let mk = R::new(rx, gr.bottom() + 8.0, rw, 92.0);
    out.push(It::Panel(mk, "PACK"));
    btn(
        &mut out,
        R::new(mk.x + 10.0, mk.y + 22.0, 130.0, 34.0),
        if w.busy {
            "MAKING...".into()
        } else {
            "MAKE PACK".into()
        },
        w.made.is_some() && !w.busy,
        Act::Make,
    );
    if w.busy {
        out.push(It::Progress(R::new(mk.x + 10.0, mk.y + 62.0, 130.0, 10.0)));
    }
    for (k, l) in w.report.iter().take(5).enumerate() {
        out.push(It::Text(
            mk.x + 150.0,
            mk.y + 20.0 + k as f32 * 13.0,
            Align::Left,
            8.0,
            l.clone(),
            k == 0,
        ));
    }
    if w.report.is_empty() {
        out.push(It::Text(
            mk.x + 150.0,
            mk.y + 24.0,
            Align::Left,
            8.0,
            "Writes a NIRU-INST pack in the instrument home and plays it in MULTI.".into(),
            false,
        ));
        out.push(It::Text(
            mk.x + 150.0,
            mk.y + 38.0,
            Align::Left,
            8.0,
            "The raw session stays on this machine (RESUME brings it back).".into(),
            false,
        ));
    }
    out.push(It::Text(
        rect.x,
        rect.bottom() - 18.0,
        Align::Left,
        9.0,
        s.state().note.clone(),
        false,
    ));
    out
}

/// The grid's cells as drawn: (rect, cell index).
fn grid_cells(w: &Wizard, r: R) -> Vec<(R, usize)> {
    let plan = w.grid_plan();
    let rows = plan.rows();
    let per = (plan.layers() as usize * plan.rrs() as usize).max(1);
    let label_w = 76.0;
    let cw = ((r.w - label_w) / per as f32).clamp(6.0, 26.0);
    let rh = (r.h / rows.len().max(1) as f32).clamp(10.0, 20.0);
    let fit = (r.h / rh).floor().max(1.0) as usize;
    let mut v = Vec::new();
    for (k, row) in (w.scroll..rows.len()).take(fit).enumerate() {
        for j in 0..per {
            let layer_gap = (j / plan.rrs() as usize) as f32 * 4.0;
            v.push((
                R::new(
                    r.x + label_w + j as f32 * cw + layer_gap,
                    r.y + k as f32 * rh,
                    cw - 2.0,
                    rh - 2.0,
                ),
                row * per + j,
            ));
        }
    }
    v
}

fn draw_grid(c: &mut Canvas, r: R, w: &Wizard, pal: &Palette) {
    c.rrect(r, 4.0, pal.lcd_bg, 1.0);
    let plan = w.grid_plan();
    let rows = plan.rows();
    let per = (plan.layers() as usize * plan.rrs() as usize).max(1);
    let hits: Vec<bool> = match &w.session {
        Some(se) => se.hits.iter().map(Option::is_some).collect(),
        None => vec![false; rows.len() * per],
    };
    let next = w.session.as_ref().and_then(|se| se.next);
    let rh = (r.h / rows.len().max(1) as f32).clamp(10.0, 20.0);
    for (cr, i) in grid_cells(w, r) {
        let row = i / per;
        if i % per == 0 {
            c.text(
                Face::Sans,
                8.0,
                r.x + 6.0,
                cr.y + (rh - 2.0) * 0.5 - 5.0,
                Align::Left,
                pal.lcd_on,
                0.9,
                &rows[row].label,
            );
        }
        let on = hits.get(i).copied().unwrap_or(false);
        let alpha = if w.flash == Some(i) { 1.0 } else { 0.75 };
        if on {
            c.rrect(cr, 2.0, pal.lcd_on, alpha);
        } else {
            c.rrect(cr, 2.0, pal.lcd_on, 0.12);
        }
        if next == Some(i) || (w.session.is_none() && i == 0) {
            c.rrect_stroke(cr.grow(1.0), 2.0, pal.warn, 1.0, 1.5);
        }
        if w.hover == Some(Act::Cell(i)) {
            c.rrect_stroke(cr, 2.0, pal.text, 0.6, 1.0);
        }
    }
    // The layer words over the first row's columns.
    if plan.layers() > 1 {
        let cells = grid_cells(w, r);
        for l in 1..=plan.layers() {
            let j = (l as usize - 1) * plan.rrs() as usize;
            if let Some((cr, _)) = cells.get(j) {
                c.text(
                    Face::Sans,
                    6.5,
                    cr.x,
                    r.y - 11.0,
                    Align::Left,
                    pal.label,
                    0.9,
                    layer_word(l, plan.layers()),
                );
            }
        }
    }
    if rows.len() as f32 * rh > r.h + 1.0 {
        c.text(
            Face::Sans,
            7.0,
            r.right() - 6.0,
            r.bottom() - 12.0,
            Align::Right,
            pal.label,
            0.8,
            "SCROLL FOR MORE",
        );
    }
}

fn panel(c: &mut Canvas, r: R, title: &str, pal: &Palette) {
    c.rrect(r, 6.0, pal.panel, 0.55);
    c.rrect_stroke(r, 6.0, Rgb::BLACK, if pal.light { 0.12 } else { 0.35 }, 1.0);
    kit::label(c, r.x + 10.0, r.y + 6.0, Align::Left, pal, title, 8.0);
}

fn button(c: &mut Canvas, r: R, label: &str, lit: bool, hover: bool, pal: &Palette) {
    kit::button(c, r, pal, hover, lit);
    let mut size = 8.5;
    while size > 6.0 && c.text_width(Face::Sans, size, label, 0.3) > r.w - 8.0 {
        size -= 0.5;
    }
    let mut t = label.to_string();
    while t.len() > 3 && c.text_width(Face::Sans, size, &t, 0.3) > r.w - 8.0 {
        t.pop();
    }
    c.text_spaced(
        Face::Sans,
        size,
        r.cx(),
        r.cy() - size * 0.63,
        Align::Center,
        if lit { pal.text } else { pal.label },
        1.0,
        &t,
        0.3,
    );
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(s) = studio::find(shared) else {
        return;
    };
    s.drawn();
    let list = {
        let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
        sync_strings(&s, &mut w);
        items(&s, &w, rect)
    };
    let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
    let level = std::mem::take(&mut w.level);
    for it in &list {
        match it {
            It::Panel(r, t) => panel(c, *r, t, pal),
            It::Button(r, l, lit, a) => button(c, *r, l, *lit, w.hover == Some(*a), pal),
            It::Text(x, y, al, size, t, strong) => {
                let mut t = t.clone();
                let max = if *al == Align::Left {
                    rect.right() - x - 8.0
                } else {
                    600.0
                };
                while t.len() > 3 && c.text_width(Face::Sans, *size, &t, 0.0) > max {
                    t.pop();
                }
                c.text(
                    Face::Sans,
                    *size,
                    *x,
                    *y,
                    *al,
                    if *strong { pal.text } else { pal.label },
                    0.95,
                    &t,
                );
            }
            It::Grid(r) => draw_grid(c, *r, &w, pal),
            It::Meter(r) => {
                c.rrect(*r, 3.0, pal.lcd_bg, 1.0);
                let db = (20.0 * level.max(1e-6).log10()).max(-60.0);
                let f = (db + 60.0) / 60.0;
                let col = if db > -1.0 { pal.warn } else { pal.lcd_on };
                c.rect(
                    R::new(r.x + 2.0, r.y + 2.0, (r.w - 4.0) * f, r.h - 4.0),
                    col,
                    0.85,
                );
            }
            It::Progress(r) => {
                c.rrect(*r, 3.0, pal.lcd_bg, 1.0);
                let f = s.job.progress().clamp(0.0, 1.0);
                c.rect(R::new(r.x, r.y, r.w * f, r.h), pal.accent, 0.9);
            }
        }
    }
}

pub fn look(shared: &Shared) -> u64 {
    let Some(s) = studio::find(shared) else {
        return 0;
    };
    let w = s.own.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = w.gen;
    h = h
        .wrapping_mul(31)
        .wrapping_add(s.gen.load(Ordering::Acquire))
        .wrapping_mul(31)
        .wrapping_add(shared.strings_gen.load(Ordering::Acquire));
    if w.recording || w.busy {
        // The meter and the progress move.
        h = h.wrapping_add(s.now_ms() / 50);
    }
    h
}

fn hit(list: &[It], w: &Wizard, x: f32, y: f32) -> Option<Act> {
    for it in list.iter().rev() {
        match it {
            It::Button(r, _, _, a) if r.contains(x, y) => return Some(*a),
            It::Grid(r) if r.contains(x, y) => {
                return grid_cells(w, *r)
                    .into_iter()
                    .find(|(cr, _)| cr.contains(x, y))
                    .map(|(_, i)| Act::Cell(i));
            }
            _ => {}
        }
    }
    None
}

fn step_u8(v: u8, d: i32, lo: u8, hi: u8) -> u8 {
    (v as i32 + d).clamp(lo as i32, hi as i32) as u8
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let Some(s) = studio::find(shared) else {
        return false;
    };
    let (ax, ay) = (rect.x + x, rect.y + y);
    let list = {
        let w = s.own.lock().unwrap_or_else(|e| e.into_inner());
        items(&s, &w, rect)
    };
    match ev {
        MouseEvent::Move => {
            let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
            let h = hit(&list, &w, ax, ay);
            if w.hover != h {
                w.hover = h;
                w.bump();
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
            let n = w.grid_plan().rows().len();
            w.scroll = if dy > 0.0 {
                w.scroll.saturating_sub(2)
            } else {
                (w.scroll + 2).min(n.saturating_sub(1))
            };
            w.bump();
            true
        }
        MouseEvent::Down { button: 1, .. } => {
            let Some(a) = ({
                let w = s.own.lock().unwrap_or_else(|e| e.into_inner());
                hit(&list, &w, ax, ay)
            }) else {
                return false;
            };
            act(&s, a);
            true
        }
        MouseEvent::Down { button: 3, .. } => {
            // A right click on a cell: REDO it.
            let a = {
                let w = s.own.lock().unwrap_or_else(|e| e.into_inner());
                hit(&list, &w, ax, ay)
            };
            if let Some(Act::Cell(i)) = a {
                act(&s, Act::Cell(i));
                act(&s, Act::Redo);
                return true;
            }
            false
        }
        _ => false,
    }
}

/// Do what a button says (tests call it too).
pub fn act(s: &Arc<Studio>, a: Act) {
    let shared = &s.shared;
    match a {
        Act::Name => shared.request_text("Instrument name", SLOT_OWN_NAME),
        Act::Zones => shared.request_text("Zones, separated by commas", SLOT_OWN_ZONES),
        Act::Record => {
            if owns_recording(s) {
                stop(s);
            } else {
                start(s);
            }
        }
        Act::Make => make(s),
        Act::Resume => resume(s),
        Act::MidiRefresh => {
            let list = niruio::clockout::outputs();
            let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
            let keep = w.midi_pick.and_then(|i| w.midi_outs.get(i)).cloned();
            w.midi_pick = keep
                .and_then(|k| list.iter().position(|x| *x == k))
                .or(if list.is_empty() { None } else { Some(0) });
            w.midi_outs = list;
            if w.midi_outs.is_empty() {
                drop(w);
                s.note("No hardware MIDI output found");
            }
        }
        Act::SourceRefresh => s.refresh_apps(),
        Act::Source => {
            let list = sources(s);
            let cur = {
                let st = s.state();
                list.iter()
                    .position(|(a, b, _)| *a == st.src && (st.src != SRC_INPUT || *b == st.input))
                    .unwrap_or(0)
            };
            let (src, input, _) = list[(cur + 1) % list.len()].clone();
            let mut st = s.state();
            st.src = src;
            st.input = input;
            s.src_track.store(src == SRC_TRACK, Ordering::Release);
            let need = src != SRC_TRACK && st.graph.is_none();
            drop(st);
            if need {
                s.refresh_apps();
            }
        }
        _ => {
            let mut w = s.own.lock().unwrap_or_else(|e| e.into_inner());
            let locked = w.locked() || w.recording;
            match a {
                Act::Kind(k) if !locked => {
                    if k == 3 {
                        w.hardware = true;
                    } else {
                        w.hardware = false;
                        let kind = Kind::ALL[k];
                        if w.plan.kind != kind {
                            let name = w.plan.name.clone();
                            let zones = w.plan.zones.clone();
                            w.plan = Plan::new(kind);
                            w.plan.name = name;
                            w.plan.zones = zones;
                        }
                    }
                    w.session = None;
                    w.scroll = 0;
                }
                Act::ZoneAdd if !locked => {
                    let next = PERC_ZONES
                        .iter()
                        .find(|z| !w.plan.zones.iter().any(|x| x == *z))
                        .map(|z| z.to_string())
                        .unwrap_or_else(|| format!("ZONE {}", w.plan.zones.len() + 1));
                    if w.plan.zones.len() < 24 {
                        w.plan.zones.push(next);
                    }
                    w.session = None;
                }
                Act::ZoneDel if !locked => {
                    if w.plan.zones.len() > 1 {
                        w.plan.zones.pop();
                    }
                    w.session = None;
                }
                Act::Lo(d) | Act::Hi(d) | Act::Step(d) | Act::Layers(d) | Act::Rrs(d)
                    if !locked =>
                {
                    if w.hardware {
                        let ap = &mut w.auto;
                        match a {
                            Act::Lo(_) => ap.lo = step_u8(ap.lo, d, 0, ap.hi),
                            Act::Hi(_) => ap.hi = step_u8(ap.hi, d, ap.lo, 127),
                            Act::Step(_) => ap.step = step_u8(ap.step, d, 1, 12),
                            Act::Layers(_) => {
                                ap.velocities =
                                    auto::velocities(step_u8(ap.velocities.len() as u8, d, 1, 5))
                            }
                            _ => ap.rrs = step_u8(ap.rrs, d, 1, 5),
                        }
                    } else {
                        let p = &mut w.plan;
                        match a {
                            Act::Lo(_) => p.lo = step_u8(p.lo, d, 0, p.hi),
                            Act::Hi(_) => p.hi = step_u8(p.hi, d, p.lo, 127),
                            Act::Step(_) => p.step = step_u8(p.step, d, 1, 12),
                            Act::Layers(_) => {
                                p.layers = step_u8(p.layers(), d, 1, super::MAX_LAYERS)
                            }
                            _ => p.rrs = step_u8(p.rrs(), d, 1, super::MAX_RRS),
                        }
                    }
                    w.session = None;
                }
                Act::NoteLen(d) => {
                    w.auto.note_s = (w.auto.note_s + d as f32 * 0.5).clamp(0.5, 30.0)
                }
                Act::Release(d) => {
                    w.auto.release_s = (w.auto.release_s + d as f32 * 0.5).clamp(0.5, 20.0)
                }
                Act::Channel(d) => w.auto.channel = step_u8(w.auto.channel, d, 1, 16),
                Act::MidiOut => {
                    let n = w.midi_outs.len();
                    if n > 0 {
                        w.midi_pick = Some(w.midi_pick.map(|i| (i + 1) % n).unwrap_or(0));
                    }
                }
                Act::Sustains => {
                    if w.hardware {
                        w.auto.sustains = !w.auto.sustains;
                    } else {
                        w.plan.sustains = !w.plan.sustains;
                    }
                }
                Act::Sort => w.plan.sort_layers = !w.plan.sort_layers,
                Act::Denoise => w.plan.denoise = !w.plan.denoise,
                Act::Cell(i) => {
                    if let Some(se) = w.session.as_mut() {
                        se.select(i);
                    } else if !w.hardware {
                        let mut se = Session::new(w.plan.clone(), s.sr);
                        se.select(i);
                        w.session = Some(se);
                    }
                }
                Act::Redo => {
                    if let Some(se) = w.session.as_mut() {
                        if let Some(i) = se.next {
                            se.redo(i);
                        }
                    }
                }
                Act::New if !w.recording => {
                    w.session = None;
                    w.report.clear();
                    w.made = None;
                    w.scroll = 0;
                }
                _ => {}
            }
            w.bump();
        }
    }
    s.bump();
}

pub fn help(x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let s = studio::find(shared)?;
    let list = {
        let w = s.own.lock().unwrap_or_else(|e| e.into_inner());
        items(&s, &w, rect)
    };
    let w = s.own.lock().unwrap_or_else(|e| e.into_inner());
    let t = match hit(&list, &w, rect.x + x, rect.y + y)? {
        Act::Name => "The instrument's name (the pack's and its files')",
        Act::Kind(0) => "Hits on zones of one instrument: center, edge, rim, rub, muted",
        Act::Kind(1) => "Notes over a range, each named by the pitch it really has",
        Act::Kind(2) => "Long takes (drones, textures): loop points are found",
        Act::Kind(_) => "MIDI autosampling: NIRUSAMPLE plays a synth or MPC and records it",
        Act::Zones => "Type the zones, separated by commas (each gets its own key from C2)",
        Act::ZoneAdd => "One more zone",
        Act::ZoneDel => "Remove the last zone",
        Act::Lo(_) | Act::Hi(_) => "The note range",
        Act::Step(_) => "Sample every N semitones: the notes between play the nearest one",
        Act::Layers(_) => "Velocity layers, soft to loud (3 to 5 sound best)",
        Act::Rrs(_) => "Takes of each layer: round robins, never the same hit twice",
        Act::NoteLen(_) => "How long each note is held (pads: 8 s or more)",
        Act::Release(_) => "How long the release may ring after the note off",
        Act::Channel(_) => "The MIDI channel the notes go out on",
        Act::MidiOut => "The MIDI output the notes go to (click for the next)",
        Act::MidiRefresh => "Look for MIDI outputs again",
        Act::Sustains => "The notes hold (bowed, blown, pads): loops are found",
        Act::Sort => "Sort each zone's takes into the layers by how loud they are",
        Act::Denoise => "Gentle noise reduction (learned from the quiet between takes)",
        Act::Source => "Where the sound comes from (click for the next)",
        Act::SourceRefresh => "List the audio inputs again",
        Act::Record => "Record: play what NEXT asks; every hit is found and put in its cell",
        Act::Redo => "Record the chosen cell again",
        Act::New => "Start over with an empty grid",
        Act::Resume => "Bring back the session kept for this name",
        Act::Make => "Trim, level and name every take, write the pack and play it in MULTI",
        Act::Cell(_) => "A cell: click to record it next, right click to redo it",
    };
    Some(t.into())
}
