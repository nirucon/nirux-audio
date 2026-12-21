//! The panels that slide over the view inside the window (nothing opens a
//! popup): the project panel, the first-start device chooser, Settings,
//! Export, a new track and the plugin picker. Each panel is drawn
//! immediately and records where its controls are for the next click.
use super::app::PanelKind;
use super::conn::EngineState;
use super::keymap::{self, Chord};
use super::record::edit_key;
use super::view::{Ctx, Mouse, MouseEv};
use super::widgets::{self as w, Glyph};
use crate::ipc::*;
use crate::model::{ClickOut, TimeMode, TrackKind};
use crate::ops::Op;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::{draw_text_field, TextEdit};
use niruaudio::gui::theme::{Palette, Rgb};
use std::time::Instant;

/// What a panel wants done.
#[derive(Clone, Debug, PartialEq)]
pub enum PanelOut {
    Send(ToEngine),
    Op(Op),
    Say(String, bool),
    Select(u32),
    /// Settings > Keys: give an action a key (swap: the actions that had
    /// it get the old keys), or reset one or every action.
    BindKey(&'static str, Chord, bool),
    ResetKeys(Option<&'static str>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    SaveAs,
    NewName,
    Filter,
    Addr,
    TrackName,
}

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Close,
    Tab(u8),
    Field(Field),
    Save,
    SaveAs,
    Template(Template),
    Open(usize, bool),
    Device(usize),
    Rate(u32),
    Buffer(u32),
    Cue(Option<(u32, u32)>),
    Latency,
    LatOut,
    LatIn,
    Measure,
    Back,
    Learn(String),
    LearnCancel,
    Lead(bool),
    Follow,
    StopFollow,
    TakeOver,
    Find,
    Peer(usize),
    ClockMode(&'static str),
    ClockPort,
    TimeMode(TimeMode),
    ClickOut(ClickOut),
    LoopTakes,
    What(ExportWhat),
    Format(ExportFormat),
    Norm(Option<f32>),
    Tail,
    Range(Option<usize>),
    Go,
    Rpp,
    Kind(u8),
    Pick(usize),
    Stereo(bool),
    Add,
    KeyCapture(&'static str),
    KeyReset(&'static str),
    KeyResetAll,
    KeyLearn(&'static str),
    KeyForget(&'static str),
    KeySwap,
    KeyTake,
    KeyCancel,
    PadsLive(bool),
}

pub struct Panels {
    open: Option<PanelKind>,
    first_start: bool,
    opened: Instant,
    /// The panel was drawn where it stops (the slide is over).
    settled: bool,
    /// Height the first-start chooser needs (from its last draw).
    modal_h: std::cell::Cell<f32>,
    hits: Vec<(R, Hit)>,
    focus: Option<Field>,
    save_as: TextEdit,
    new_name: TextEdit,
    filter: TextEdit,
    addr: TextEdit,
    track_name: TextEdit,
    sel: usize,
    scroll: usize,
    tab: u8,
    latency_page: bool,
    lat_out: u32,
    lat_in: u32,
    what: ExportWhat,
    format: ExportFormat,
    norm: Option<f32>,
    tail: bool,
    /// Region: None the loop, Some(i) part i.
    range: Option<usize>,
    kind: u8,
    stereo: bool,
    /// Settings > Keys: the action waiting for its new key, and a key
    /// that is taken (the action, the key) waiting for swap or cancel.
    capture: Option<&'static str>,
    conflict: Option<(&'static str, Chord)>,
}

const SLIDE_MS: f32 = 140.0;

/// The settings tab with the keys.
const KEYS_TAB: u8 = 4;

/// What MIDI learn binds for a key action: the engine's own action when
/// there is one ("record"), else the key ("key:zoom_in").
fn learn_name(id: &str) -> String {
    match keymap::find(id).and_then(|d| d.engine) {
        Some(e) => e.to_string(),
        None => format!("key:{id}"),
    }
}

/// The actions MIDI learn offers (the engine's names, `controllers::Action::name`).
fn learn_actions() -> Vec<(String, String)> {
    use crate::controllers::Action as A;
    let mut v = vec![
        A::PlayStop,
        A::Play,
        A::Stop,
        A::Record,
        A::Rewind,
        A::Forward,
        A::Loop,
        A::Click,
        A::CountIn,
        A::Panic,
        A::PrevPart,
        A::NextPart,
        A::Hold,
        A::LiveRecord,
        A::Undo,
        A::ArmSelected,
        A::Marker,
        A::PrevTrack,
        A::NextTrack,
        A::MasterVolume,
        A::ClickVolume,
    ];
    for i in 0..8 {
        v.push(A::TrackVolume(i));
    }
    v.into_iter()
        .map(|a| {
            if let A::TrackVolume(i) = a {
                return (a.name(), format!("TRACK {} VOLUME", i + 1));
            }
            let n = a.name();
            let label = n.replace(['_', ':'], " ").to_uppercase();
            (n, label)
        })
        .collect()
}

impl Default for Panels {
    fn default() -> Self {
        Self::new()
    }
}

impl Panels {
    pub fn new() -> Panels {
        Panels {
            open: None,
            first_start: false,
            opened: Instant::now(),
            settled: true,
            modal_h: std::cell::Cell::new(220.0),
            hits: Vec::new(),
            focus: None,
            save_as: TextEdit::new("").with_max_len(60),
            new_name: TextEdit::new("").with_max_len(60),
            filter: TextEdit::new("").with_max_len(30),
            addr: TextEdit::new("").with_max_len(80),
            track_name: TextEdit::new("").with_max_len(32),
            sel: 0,
            scroll: 0,
            tab: 0,
            latency_page: false,
            lat_out: 0,
            lat_in: 0,
            what: ExportWhat::Mix,
            format: ExportFormat::Wav24,
            norm: None,
            tail: true,
            range: None,
            kind: 0,
            stereo: false,
            capture: None,
            conflict: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Clicks outside do not close it (the first-start chooser).
    pub fn modal(&self) -> bool {
        self.first_start && self.open == Some(PanelKind::Devices)
    }

    pub fn sliding(&self) -> bool {
        self.open.is_some() && !self.settled
    }

    pub fn close(&mut self) {
        if !self.modal() {
            self.open = None;
            self.focus = None;
        }
    }

    /// Open a panel; returns what to ask the engine for.
    pub fn show(&mut self, kind: PanelKind, first_start: bool) -> Vec<ToEngine> {
        if self.open.as_ref() != Some(&kind) {
            self.opened = Instant::now();
            self.settled = false;
        }
        self.first_start = first_start;
        self.sel = 0;
        self.scroll = 0;
        self.latency_page = false;
        self.focus = match kind {
            PanelKind::Picker { .. } => {
                self.filter.set_text("");
                Some(Field::Filter)
            }
            _ => None,
        };
        let ask = match kind {
            PanelKind::Project => vec![ToEngine::ListProjects],
            PanelKind::Devices => vec![ToEngine::Devices],
            PanelKind::Settings => vec![ToEngine::Devices, ToEngine::ClockPorts],
            _ => Vec::new(),
        };
        self.open = Some(kind);
        ask
    }

    /// Where the panel is: from the right of the view area, sliding in.
    pub fn rect(&self, area: R) -> R {
        if self.modal() {
            let wd = area.w.min(620.0);
            let ht = area.h.min(self.modal_h.get());
            return R::new(area.cx() - wd * 0.5, area.cy() - ht * 0.5, wd, ht);
        }
        let wide = self.open == Some(PanelKind::Settings) && self.tab == KEYS_TAB;
        let wd = if wide {
            (area.w * 0.6).clamp(560.0, 820.0).min(area.w)
        } else {
            (area.w * 0.42).clamp(400.0, 560.0).min(area.w)
        };
        let t = (self.opened.elapsed().as_secs_f32() * 1000.0 / SLIDE_MS).min(1.0);
        let ease = 1.0 - (1.0 - t) * (1.0 - t);
        R::new(area.right() - wd * ease, area.y, wd, area.h)
    }

    fn hit(&mut self, r: R, h: Hit) {
        self.hits.push((r, h));
    }

    fn btn(&mut self, c: &mut Canvas, r: R, pal: &Palette, label: &str, lit: bool, h: Hit) {
        w::button(c, r, pal, label, false, lit);
        self.hit(r, h);
    }

    fn field(&mut self, c: &mut Canvas, r: R, pal: &Palette, f: Field) {
        let focused = self.focus == Some(f);
        let ed = match f {
            Field::SaveAs => &self.save_as,
            Field::NewName => &self.new_name,
            Field::Filter => &self.filter,
            Field::Addr => &self.addr,
            Field::TrackName => &self.track_name,
        };
        draw_text_field(
            c,
            r,
            Some(ed),
            "",
            focused,
            focused,
            Default::default(),
            pal,
        );
        self.hit(r, Hit::Field(f));
    }

    fn edit_mut(&mut self, f: Field) -> &mut TextEdit {
        match f {
            Field::SaveAs => &mut self.save_as,
            Field::NewName => &mut self.new_name,
            Field::Filter => &mut self.filter,
            Field::Addr => &mut self.addr,
            Field::TrackName => &mut self.track_name,
        }
    }

    // ------------------------------------------------------------ drawing

    pub fn draw(&mut self, c: &mut Canvas, r: R, st: &EngineState, ctx: &Ctx) {
        let Some(kind) = self.open.clone() else {
            return;
        };
        let pal = ctx.pal;
        self.hits.clear();
        if self.opened.elapsed().as_secs_f32() * 1000.0 >= SLIDE_MS || self.modal() {
            self.settled = true;
        }
        if self.modal() {
            // Dim everything behind the chooser.
            c.rect(
                R::new(0.0, r.y - 4000.0, 20000.0, 20000.0),
                Rgb::BLACK,
                0.55,
            );
        }
        // Shadow, chassis, title.
        c.rect(R::new(r.x - 10.0, r.y, 10.0, r.h), Rgb::BLACK, 0.18);
        c.rect(R::new(r.x - 4.0, r.y, 4.0, r.h), Rgb::BLACK, 0.25);
        w::plate(c, r, pal);
        c.rect(R::new(r.x, r.y, 1.0, r.h), pal.edge, 1.0);
        let title = match &kind {
            PanelKind::Project => "PROJECT",
            PanelKind::Devices => "AUDIO DEVICE",
            PanelKind::Settings => "SETTINGS",
            PanelKind::Export => "EXPORT",
            PanelKind::NewTrack => "NEW TRACK",
            PanelKind::Picker {
                instrument: true, ..
            } => "INSTRUMENT",
            PanelKind::Picker { .. } => "EFFECT",
        };
        c.retro_dots(r.x + 16.0, r.y + 14.0, 1.6, 1.0, pal.text, None, title);
        for (k, a) in [1.0f32, 0.7, 0.45].iter().enumerate() {
            c.rect(
                R::new(r.x + 17.0 + k as f32 * 9.0, r.y + 31.0, 7.0, 3.0),
                pal.accent,
                *a,
            );
        }
        if !self.modal() {
            let cr = R::new(r.right() - 36.0, r.y + 10.0, 26.0, 24.0);
            w::glyph_button(c, cr, pal, Glyph::Close, false, false, pal.accent);
            self.hit(cr, Hit::Close);
        }
        let body = R::new(r.x + 16.0, r.y + 46.0, r.w - 32.0, r.h - 58.0);
        match kind {
            PanelKind::Project => self.draw_project(c, body, st, pal),
            PanelKind::Devices => self.draw_devices(c, body, st, pal),
            PanelKind::Settings => self.draw_settings(c, body, st, ctx),
            PanelKind::Export => self.draw_export(c, body, st, ctx),
            PanelKind::NewTrack => self.draw_new_track(c, body, pal),
            PanelKind::Picker { instrument, .. } => self.draw_picker(c, body, instrument, pal),
        }
    }

    fn section(c: &mut Canvas, x: f32, y: f32, pal: &Palette, text: &str) {
        w::caps(c, x, y, Align::Left, pal, text, 8.0);
    }

    fn draw_project(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) {
        let mut y = b.y;
        Self::section(c, b.x, y, pal, "This project");
        y += 16.0;
        let name = if st.project.name.is_empty() {
            "no project"
        } else {
            st.project.name.as_str()
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w - 110.0, 22.0),
            Face::Sans,
            13.0,
            Align::Left,
            pal.text,
            1.0,
            &format!("{name}{}", if st.dirty { "  (not saved)" } else { "" }),
        );
        self.btn(
            c,
            R::new(b.right() - 100.0, y, 100.0, 24.0),
            pal,
            "SAVE  Ctrl+S",
            false,
            Hit::Save,
        );
        y += 32.0;
        self.field(c, R::new(b.x, y, b.w - 110.0, 24.0), pal, Field::SaveAs);
        if self.save_as.is_empty() && self.focus != Some(Field::SaveAs) {
            c.text(
                Face::Sans,
                9.5,
                b.x + 6.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "a new name ...",
            );
        }
        self.btn(
            c,
            R::new(b.right() - 100.0, y, 100.0, 24.0),
            pal,
            "SAVE AS",
            false,
            Hit::SaveAs,
        );
        y += 40.0;
        Self::section(c, b.x, y, pal, "New project");
        y += 16.0;
        self.field(c, R::new(b.x, y, b.w, 24.0), pal, Field::NewName);
        if self.new_name.is_empty() && self.focus != Some(Field::NewName) {
            c.text(
                Face::Sans,
                9.5,
                b.x + 6.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "name (or leave empty for a dated name)",
            );
        }
        y += 30.0;
        let bw = (b.w - 12.0) / 3.0;
        for (i, (t, label)) in [
            (Template::Empty, "EMPTY"),
            (Template::SynthAndAudio, "SYNTH + AUDIO"),
            (Template::Ensamverk, "ENSAMVERK"),
        ]
        .iter()
        .enumerate()
        {
            self.btn(
                c,
                R::new(b.x + i as f32 * (bw + 6.0), y, bw, 28.0),
                pal,
                label,
                false,
                Hit::Template(*t),
            );
        }
        y += 34.0;
        c.text(
            Face::Sans,
            8.5,
            b.x,
            y,
            Align::Left,
            pal.label,
            1.0,
            "ENSAMVERK: drone, melody, pulse, texture and four send busses, parts with hold.",
        );
        y += 24.0;
        Self::section(c, b.x, y, pal, "Open");
        y += 16.0;
        let list = R::new(b.x, y, b.w, b.bottom() - y);
        w::well(c, list, pal);
        let rows = ((list.h - 8.0) / 34.0).floor().max(1.0) as usize;
        if st.projects.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                list.x + 10.0,
                list.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "No saved projects yet.",
            );
        }
        if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        for (k, p) in st.projects.iter().enumerate().skip(self.scroll).take(rows) {
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * 34.0,
                list.w - 8.0,
                32.0,
            );
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.18);
            }
            let open_w = if p.autosave { 110.0 } else { 0.0 };
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 2.0, rr.w - 16.0 - open_w, 16.0),
                Face::Sans,
                11.0,
                Align::Left,
                pal.text,
                1.0,
                &p.name,
            );
            c.text(
                Face::Mono,
                8.0,
                rr.x + 8.0,
                rr.y + 19.0,
                Align::Left,
                pal.label,
                1.0,
                &ago(p.modified),
            );
            self.hit(R::new(rr.x, rr.y, rr.w - open_w, rr.h), Hit::Open(k, false));
            if p.autosave {
                let ar = R::new(rr.right() - 106.0, rr.y + 5.0, 102.0, 22.0);
                self.btn(c, ar, pal, "AUTOSAVE NEWER", true, Hit::Open(k, true));
            }
        }
    }

    fn draw_devices(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) {
        let mut y = b.y;
        if self.first_start {
            c.text(
                Face::Sans,
                12.0,
                b.x,
                y,
                Align::Left,
                pal.text,
                1.0,
                "Choose the sound device to play and record with.",
            );
            y += 18.0;
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "The computer alone works too. You can change it later in Settings.",
            );
            y += 26.0;
        }
        y = self.device_list(c, R::new(b.x, y, b.w, b.bottom() - y), st, pal);
        if self.first_start {
            // The chooser is as tall as what it shows.
            let want = ((y - b.y) + 46.0 + 24.0).max(200.0);
            if (want - self.modal_h.get()).abs() > 1.0 {
                self.modal_h.set(want);
                // Drawn again at the new size.
                self.settled = false;
            }
        }
    }

    /// The device list; returns the y below it.
    fn device_list(&mut self, c: &mut Canvas, b: R, st: &EngineState, pal: &Palette) -> f32 {
        let (list, current) = match &st.devices {
            Some((l, cur, _)) => (l.clone(), cur.clone()),
            None => (Vec::new(), None),
        };
        let mut y = b.y;
        if list.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "Looking for devices ...",
            );
            return y + 20.0;
        }
        let rows = list.len().min(((b.h - 40.0) / 42.0).max(1.0) as usize);
        for (k, d) in list.iter().enumerate().take(rows) {
            let rr = R::new(b.x, y, b.w, 38.0);
            let on = current.as_ref().is_some_and(|c| c.id == d.id);
            w::well(c, rr, pal);
            if k == self.sel && self.open == Some(PanelKind::Devices) {
                c.rrect(rr, 4.0, pal.accent, 0.15);
            }
            w::lamp(c, rr.x + 14.0, rr.cy(), 4.0, pal, on);
            w::text_in(
                c,
                R::new(rr.x + 28.0, rr.y + 3.0, rr.w - 40.0, 16.0),
                Face::Sans,
                11.5,
                Align::Left,
                pal.text,
                1.0,
                &d.name,
            );
            let info = format!(
                "{}  ·  {} in, {} out{}",
                d.backend.to_uppercase(),
                d.inputs,
                d.outputs,
                if d.bluetooth { "  ·  BLUETOOTH" } else { "" }
            );
            c.text(
                Face::Sans,
                8.5,
                rr.x + 28.0,
                rr.y + 21.0,
                Align::Left,
                if d.bluetooth {
                    Rgb(236, 176, 64)
                } else {
                    pal.label
                },
                1.0,
                &info,
            );
            self.hit(rr, Hit::Device(k));
            y += 42.0;
        }
        if list.iter().any(|d| d.bluetooth) {
            y += 4.0;
            let wr = R::new(b.x, y, b.w, 34.0);
            c.rrect(wr, 4.0, Rgb(236, 176, 64), 0.15);
            c.rrect_stroke(wr, 4.0, Rgb(236, 176, 64), 0.7, 1.0);
            c.text(
                Face::Sans,
                9.5,
                wr.x + 10.0,
                wr.y + 4.0,
                Align::Left,
                pal.text,
                1.0,
                "Bluetooth: recordings will not line up with the music,",
            );
            c.text(
                Face::Sans,
                9.5,
                wr.x + 10.0,
                wr.y + 18.0,
                Align::Left,
                pal.text,
                1.0,
                "and playing live lags. Fine for listening.",
            );
            y += 40.0;
        }
        y
    }

    fn tabs(&mut self, c: &mut Canvas, b: R, pal: &Palette, names: &[&str]) {
        let tw = (b.w - 4.0 * (names.len() as f32 - 1.0)) / names.len() as f32;
        for (i, n) in names.iter().enumerate() {
            let r = R::new(b.x + i as f32 * (tw + 4.0), b.y, tw, 24.0);
            self.btn(c, r, pal, n, self.tab == i as u8, Hit::Tab(i as u8));
        }
    }

    fn draw_settings(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        self.tabs(
            c,
            b,
            pal,
            &["DEVICE", "CONTROLLERS", "MIRROR", "TIME", "KEYS"],
        );
        let mut y = b.y + 36.0;
        let s = &st.status;
        match self.tab {
            0 if self.latency_page => {
                self.btn(
                    c,
                    R::new(b.x, y, 80.0, 22.0),
                    pal,
                    "< BACK",
                    false,
                    Hit::Back,
                );
                y += 32.0;
                Self::section(c, b.x, y, pal, "Latency measurement");
                y += 16.0;
                for line in [
                    "Connect an output to an input with a cable.",
                    "NIRUDAW plays short clicks and listens for them;",
                    "the round trip moves recordings to the right place.",
                ] {
                    c.text(Face::Sans, 10.0, b.x, y, Align::Left, pal.text, 1.0, line);
                    y += 16.0;
                }
                y += 10.0;
                let outs = st
                    .devices
                    .as_ref()
                    .and_then(|d| d.1.as_ref())
                    .map(|d| d.outputs)
                    .unwrap_or(2)
                    .max(1);
                let ins = st
                    .devices
                    .as_ref()
                    .and_then(|d| d.1.as_ref())
                    .map(|d| d.inputs)
                    .unwrap_or(2)
                    .max(1);
                self.lat_out %= outs;
                self.lat_in %= ins;
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "OUTPUT",
                );
                self.btn(
                    c,
                    R::new(b.x + 80.0, y, 70.0, 24.0),
                    pal,
                    &format!("{}", self.lat_out + 1),
                    false,
                    Hit::LatOut,
                );
                c.text(
                    Face::Sans,
                    10.0,
                    b.x + 170.0,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "INPUT",
                );
                self.btn(
                    c,
                    R::new(b.x + 230.0, y, 70.0, 24.0),
                    pal,
                    &format!("{}", self.lat_in + 1),
                    false,
                    Hit::LatIn,
                );
                y += 36.0;
                self.btn(
                    c,
                    R::new(b.x, y, 140.0, 28.0),
                    pal,
                    "MEASURE",
                    true,
                    Hit::Measure,
                );
            }
            0 => {
                Self::section(c, b.x, y, pal, "Device");
                y += 16.0;
                let ny = self.device_list(c, R::new(b.x, y, b.w, (b.h * 0.42).max(100.0)), st, pal);
                y = ny + 6.0;
                let cur = st.devices.as_ref().and_then(|d| d.1.clone());
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "RATE",
                );
                for (k, rate) in [44100u32, 48000, 96000].iter().enumerate() {
                    let r = R::new(b.x + 70.0 + k as f32 * 66.0, y, 62.0, 22.0);
                    self.btn(
                        c,
                        r,
                        pal,
                        &format!("{:.1}k", *rate as f32 / 1000.0).replace(".0k", "k"),
                        s.rate == *rate,
                        Hit::Rate(*rate),
                    );
                }
                y += 28.0;
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "BUFFER",
                );
                for (k, buf) in [64u32, 128, 256, 512, 1024].iter().enumerate() {
                    let r = R::new(b.x + 70.0 + k as f32 * 54.0, y, 50.0, 22.0);
                    self.btn(
                        c,
                        r,
                        pal,
                        &format!("{buf}"),
                        s.buffer == *buf,
                        Hit::Buffer(*buf),
                    );
                }
                y += 28.0;
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "CUE",
                );
                let outs = cur.as_ref().map(|d| d.outputs).unwrap_or(2);
                let mut x = b.x + 70.0;
                self.btn(
                    c,
                    R::new(x, y, 62.0, 22.0),
                    pal,
                    "OFF",
                    false,
                    Hit::Cue(None),
                );
                x += 66.0;
                let mut ch = 2;
                while ch + 1 < outs && x + 62.0 < b.right() {
                    self.btn(
                        c,
                        R::new(x, y, 62.0, 22.0),
                        pal,
                        &format!("{}-{}", ch + 1, ch + 2),
                        false,
                        Hit::Cue(Some((ch, ch + 1))),
                    );
                    x += 66.0;
                    ch += 2;
                }
                y += 36.0;
                self.btn(
                    c,
                    R::new(b.x, y, 220.0, 24.0),
                    pal,
                    "LATENCY MEASUREMENT >",
                    false,
                    Hit::Latency,
                );
            }
            1 => {
                // MIDI clock out (to a drum machine or sampler).
                Self::section(c, b.x, y, pal, "MIDI clock out");
                y += 16.0;
                let (mode, port) = match &st.clock_ports {
                    Some((_, cur, mode)) => (mode.as_str(), cur.as_str()),
                    None => ("off", ""),
                };
                for (k, (m, l)) in [
                    ("off", "OFF"),
                    ("leader", "WHEN LEADING"),
                    ("always", "ALWAYS"),
                ]
                .iter()
                .enumerate()
                {
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 112.0, y, 106.0, 24.0),
                        pal,
                        l,
                        mode == *m,
                        Hit::ClockMode(m),
                    );
                }
                y += 30.0;
                let port_label = if port.is_empty() {
                    "TO: ALL HARDWARE OUTPUTS".to_string()
                } else {
                    format!("TO: {}", port.to_uppercase())
                };
                self.btn(
                    c,
                    R::new(b.x, y, b.w.min(330.0), 24.0),
                    pal,
                    &port_label,
                    false,
                    Hit::ClockPort,
                );
                y += 36.0;
                Self::section(c, b.x, y, pal, "AKAI MPK mini 3: the pads in the Live view");
                y += 16.0;
                for (k, (on, l)) in [(false, "PLAY NOTES"), (true, "CHOOSE PARTS 1 TO 8")]
                    .iter()
                    .enumerate()
                {
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 176.0, y, 170.0, 24.0),
                        pal,
                        l,
                        st.pads_live == *on,
                        Hit::PadsLive(*on),
                    );
                }
                y += 32.0;
                for line in [
                    "MPK mini 3: the keys play the armed (or selected) instrument, K1 to K8",
                    "its main controls, the joystick bends and modulates. nanoKONTROL2:",
                    "faders, knobs, S, M, R for eight tracks (the eight that hold the",
                    "selected one), the transport, TRACK < > select. Every action and its",
                    "control is in the KEYS tab, with LEARN.",
                ] {
                    c.text(Face::Sans, 9.0, b.x, y, Align::Left, pal.label, 1.0, line);
                    y += 13.0;
                }
                y += 10.0;
                Self::section(
                    c,
                    b.x,
                    y,
                    pal,
                    "MIDI learn: choose an action, move a control",
                );
                y += 18.0;
                if !s.learning.is_empty() {
                    let lr = R::new(b.x, y, b.w, 26.0);
                    c.rrect(lr, 4.0, pal.accent, 0.2);
                    c.text(
                        Face::Sans,
                        10.0,
                        lr.x + 8.0,
                        lr.y + 7.0,
                        Align::Left,
                        pal.text,
                        1.0,
                        &format!("Waiting for a control: {}", s.learning),
                    );
                    self.btn(
                        c,
                        R::new(lr.right() - 80.0, lr.y + 2.0, 76.0, 22.0),
                        pal,
                        "CANCEL",
                        false,
                        Hit::LearnCancel,
                    );
                    y += 32.0;
                }
                let acts = learn_actions();
                let rows = ((b.bottom() - y) / 24.0).floor().max(1.0) as usize;
                let cols = 2;
                let cw = (b.w - 8.0) / cols as f32;
                for (k, (name, label)) in acts.iter().enumerate() {
                    let col = k / rows;
                    if col >= cols {
                        break;
                    }
                    let row = k % rows;
                    let r = R::new(
                        b.x + col as f32 * (cw + 8.0),
                        y + row as f32 * 24.0,
                        cw,
                        22.0,
                    );
                    w::text_in(
                        c,
                        R::new(r.x + 4.0, r.y, r.w - 64.0, r.h),
                        Face::Sans,
                        9.5,
                        Align::Left,
                        pal.text,
                        1.0,
                        label,
                    );
                    self.btn(
                        c,
                        R::new(r.right() - 58.0, r.y + 1.0, 56.0, 20.0),
                        pal,
                        "LEARN",
                        s.learning == *name,
                        Hit::Learn(name.clone()),
                    );
                }
            }
            2 => {
                Self::section(c, b.x, y, pal, "Mirror: a backup laptop follows this one");
                y += 18.0;
                let mirror = if s.mirror.is_empty() {
                    "INDEPENDENT".to_string()
                } else {
                    s.mirror.clone()
                };
                let lr = R::new(b.x, y, b.w, 34.0);
                w::lcd(c, lr, pal);
                w::lcd_text(
                    c,
                    lr.shrink(6.0),
                    1.6,
                    pal,
                    Align::Left,
                    &mirror
                        .chars()
                        .take(((lr.w - 12.0) / 12.8) as usize)
                        .collect::<String>(),
                );
                y += 44.0;
                let leading = s.mirror.starts_with("LEADING");
                self.btn(
                    c,
                    R::new(b.x, y, 150.0, 26.0),
                    pal,
                    if leading { "LEADING: ON" } else { "LEAD: OFF" },
                    leading,
                    Hit::Lead(!leading),
                );
                let following =
                    s.mirror.starts_with("FOLLOW") || s.mirror.starts_with("LEADER LOST");
                self.btn(
                    c,
                    R::new(b.x + 160.0, y, 150.0, 26.0),
                    pal,
                    "TAKE OVER",
                    following,
                    Hit::TakeOver,
                );
                y += 40.0;
                Self::section(c, b.x, y, pal, "Follow a leader");
                y += 16.0;
                self.btn(
                    c,
                    R::new(b.x, y, 150.0, 26.0),
                    pal,
                    "FIND LEADERS",
                    false,
                    Hit::Find,
                );
                self.btn(
                    c,
                    R::new(b.x + 160.0, y, 150.0, 26.0),
                    pal,
                    "STOP FOLLOWING",
                    false,
                    Hit::StopFollow,
                );
                y += 34.0;
                let list_h = 3.0 * 34.0 + 8.0;
                let lr = R::new(b.x, y, b.w, list_h);
                w::well(c, lr, pal);
                match &st.peers {
                    None => {
                        c.text(
                            Face::Sans,
                            9.5,
                            lr.x + 10.0,
                            lr.y + 10.0,
                            Align::Left,
                            pal.label,
                            1.0,
                            "Press FIND LEADERS to look on the network.",
                        );
                    }
                    Some(l) if l.is_empty() => {
                        c.text(
                            Face::Sans,
                            9.5,
                            lr.x + 10.0,
                            lr.y + 10.0,
                            Align::Left,
                            pal.label,
                            1.0,
                            "No leader found. Is LEAD on there, and the firewall open?",
                        );
                    }
                    Some(l) => {
                        for (k, p) in l.iter().enumerate().take(3) {
                            let rr =
                                R::new(lr.x + 4.0, lr.y + 4.0 + k as f32 * 34.0, lr.w - 8.0, 32.0);
                            w::text_in(
                                c,
                                R::new(rr.x + 8.0, rr.y + 2.0, rr.w - 110.0, 16.0),
                                Face::Sans,
                                11.0,
                                Align::Left,
                                pal.text,
                                1.0,
                                &p.name,
                            );
                            c.text(
                                Face::Mono,
                                8.0,
                                rr.x + 8.0,
                                rr.y + 19.0,
                                Align::Left,
                                pal.label,
                                1.0,
                                &format!("{}  {}  {}", p.host, p.addr, p.version),
                            );
                            self.btn(
                                c,
                                R::new(rr.right() - 96.0, rr.y + 5.0, 92.0, 22.0),
                                pal,
                                "FOLLOW",
                                false,
                                Hit::Peer(k),
                            );
                        }
                    }
                }
                y += list_h + 10.0;
                Self::section(c, b.x, y, pal, "Or type the leader's address (ip:port)");
                y += 16.0;
                self.field(c, R::new(b.x, y, b.w - 110.0, 24.0), pal, Field::Addr);
                self.btn(
                    c,
                    R::new(b.right() - 100.0, y, 100.0, 24.0),
                    pal,
                    "FOLLOW",
                    false,
                    Hit::Follow,
                );
                y += 34.0;
                for line in [
                    "Take over makes this laptop independent at once, without stopping.",
                    "Firewall: UDP 47690 open on the follower, TCP 47691 on the leader.",
                ] {
                    c.text(Face::Sans, 9.0, b.x, y, Align::Left, pal.label, 1.0, line);
                    y += 15.0;
                }
            }
            KEYS_TAB => self.draw_keys(c, b, y, st, ctx),
            _ => {
                let p = ctx.project;
                Self::section(c, b.x, y, pal, "Time");
                y += 16.0;
                self.btn(
                    c,
                    R::new(b.x, y, 150.0, 26.0),
                    pal,
                    "BARS AND BEATS",
                    p.time.mode == TimeMode::Bars,
                    Hit::TimeMode(TimeMode::Bars),
                );
                self.btn(
                    c,
                    R::new(b.x + 156.0, y, 150.0, 26.0),
                    pal,
                    "FREE TIME",
                    p.time.mode == TimeMode::Free,
                    Hit::TimeMode(TimeMode::Free),
                );
                y += 32.0;
                c.text(
                    Face::Sans,
                    9.0,
                    b.x,
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    "Free time: minutes and seconds, no grid, no click.",
                );
                y += 26.0;
                Self::section(c, b.x, y, pal, "Click");
                y += 16.0;
                for (k, (o, l)) in [
                    (ClickOut::Main, "MAIN"),
                    (ClickOut::Cue, "CUE"),
                    (ClickOut::Both, "BOTH"),
                ]
                .iter()
                .enumerate()
                {
                    self.btn(
                        c,
                        R::new(b.x + k as f32 * 86.0, y, 80.0, 24.0),
                        pal,
                        l,
                        p.click.out == *o,
                        Hit::ClickOut(*o),
                    );
                }
                y += 34.0;
                Self::section(c, b.x, y, pal, "Loop recording");
                y += 16.0;
                self.btn(
                    c,
                    R::new(b.x, y, 220.0, 24.0),
                    pal,
                    if p.click.loop_takes {
                        "A TAKE PER PASS"
                    } else {
                        "LAST PASS REPLACES"
                    },
                    p.click.loop_takes,
                    Hit::LoopTakes,
                );
            }
        }
    }

    /// Settings > Keys: every action, its keys and its controls; click
    /// the keys to give a new one, LEARN for a controller.
    fn draw_keys(&mut self, c: &mut Canvas, b: R, mut y: f32, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let keys = &ctx.ui.keys;
        self.field(
            c,
            R::new(b.x, y, (b.w - 140.0).min(320.0), 24.0),
            pal,
            Field::Filter,
        );
        if self.filter.text().is_empty() && self.focus != Some(Field::Filter) {
            c.text(
                Face::Sans,
                10.0,
                b.x + 8.0,
                y + 6.0,
                Align::Left,
                pal.label,
                0.8,
                "Search actions and keys",
            );
        }
        self.btn(
            c,
            R::new(b.right() - 120.0, y, 120.0, 24.0),
            pal,
            "RESET ALL",
            false,
            Hit::KeyResetAll,
        );
        y += 32.0;
        let note = match &keys.error {
            Some(e) => format!("keys.toml could not be read: {e}"),
            None => format!("Saved in {}", keys.path().display()),
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w, 14.0),
            Face::Sans,
            9.0,
            Align::Left,
            if keys.error.is_some() {
                pal.warn
            } else {
                pal.label
            },
            1.0,
            &note,
        );
        y += 20.0;
        // A prompt while a key is awaited or taken.
        if let Some(id) = self.capture {
            let label = keymap::find(id).map(|d| d.label).unwrap_or(id);
            let pr = R::new(b.x, y, b.w, 30.0);
            c.rrect(pr, 4.0, pal.accent, 0.22);
            let text = match &self.conflict {
                Some((_, chord)) => {
                    let who: Vec<&str> =
                        keys.conflicts(id, chord).iter().map(|d| d.label).collect();
                    format!("{chord} is used by: {}", who.join(", "))
                }
                None => format!("Press the new key for \"{label}\" (Esc: cancel)"),
            };
            let bw = if self.conflict.is_some() { 230.0 } else { 80.0 };
            w::text_in(
                c,
                R::new(pr.x + 8.0, pr.y, pr.w - bw - 12.0, pr.h),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                &text,
            );
            if self.conflict.is_some() {
                let r1 = R::new(pr.right() - 228.0, pr.y + 4.0, 70.0, 22.0);
                self.btn(c, r1, pal, "SWAP", true, Hit::KeySwap);
                let r2 = R::new(pr.right() - 154.0, pr.y + 4.0, 70.0, 22.0);
                self.btn(c, r2, pal, "TAKE", false, Hit::KeyTake);
            }
            let r3 = R::new(pr.right() - 80.0, pr.y + 4.0, 76.0, 22.0);
            self.btn(c, r3, pal, "CANCEL", false, Hit::KeyCancel);
            y += 36.0;
        }
        if !st.status.learning.is_empty() {
            let lr = R::new(b.x, y, b.w, 26.0);
            c.rrect(lr, 4.0, pal.accent, 0.2);
            c.text(
                Face::Sans,
                10.0,
                lr.x + 8.0,
                lr.y + 7.0,
                Align::Left,
                pal.text,
                1.0,
                "Move a control for it: a pad, a button, a pedal",
            );
            let cr = R::new(lr.right() - 80.0, lr.y + 2.0, 76.0, 22.0);
            self.btn(c, cr, pal, "CANCEL", false, Hit::LearnCancel);
            y += 32.0;
        }
        let q = self.filter.text().trim().to_lowercase();
        let list: Vec<&'static keymap::ActionDef> = keymap::ACTIONS
            .iter()
            .filter(|d| {
                q.is_empty()
                    || d.label.to_lowercase().contains(&q)
                    || d.id.contains(&q)
                    || keys.label(d.id).to_lowercase().contains(&q)
                    || d.scope.name().to_lowercase().contains(&q)
            })
            .collect();
        let row_h = 34.0;
        let rows = (((b.bottom() - y) / row_h).floor() as usize).max(1);
        self.sel = self.sel.min(list.len().saturating_sub(rows));
        let start = self.sel;
        let key_w = 150.0;
        let btn_w = 62.0;
        for (k, d) in list.iter().enumerate().skip(start).take(rows) {
            let ry = y + (k - start) as f32 * row_h;
            let r = R::new(b.x, ry, b.w, row_h - 4.0);
            if (k - start) % 2 == 0 {
                c.rrect(r, 3.0, Rgb::BLACK, 0.12);
            }
            let tx = r.right() - key_w - 2.0 * btn_w - 16.0;
            w::text_in(
                c,
                R::new(r.x + 6.0, r.y + 1.0, tx - r.x - 10.0, 16.0),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                d.label,
            );
            let name = learn_name(d.id);
            let learned = st
                .bindings
                .iter()
                .find(|b| b.0 == name)
                .map(|b| b.1.clone());
            let def = d
                .engine
                .and_then(crate::controllers::Action::parse)
                .map(|a| crate::controllers::default_label(&a))
                .unwrap_or_default();
            let mut sub = d.scope.name().to_string();
            if let Some(l) = &learned {
                sub.push_str(&format!("  ·  learned: {l}"));
            } else if !def.is_empty() {
                sub.push_str(&format!("  ·  {def}"));
            }
            w::text_in(
                c,
                R::new(r.x + 6.0, r.y + 16.0, tx - r.x - 10.0, 13.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &sub,
            );
            let lit = self.capture == Some(d.id);
            let label = if lit {
                "PRESS A KEY".to_string()
            } else {
                keys.label(d.id)
            };
            let kr = R::new(tx, r.y + 4.0, key_w, 22.0);
            self.btn(
                c,
                kr,
                pal,
                &label,
                lit || keys.is_changed(d.id),
                Hit::KeyCapture(d.id),
            );
            let learning = st.status.learning == name;
            let lr = R::new(tx + key_w + 6.0, r.y + 4.0, btn_w, 22.0);
            self.btn(c, lr, pal, "LEARN", learning, Hit::KeyLearn(d.id));
            let rr = R::new(tx + key_w + btn_w + 12.0, r.y + 4.0, btn_w, 22.0);
            if keys.is_changed(d.id) {
                self.btn(c, rr, pal, "RESET", false, Hit::KeyReset(d.id));
            } else if learned.is_some() {
                self.btn(c, rr, pal, "FORGET", false, Hit::KeyForget(d.id));
            }
        }
        if list.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y + 8.0,
                Align::Left,
                pal.label,
                1.0,
                "Nothing matches",
            );
        }
    }

    fn draw_export(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let mut y = b.y;
        let row = |s: &mut Self, c: &mut Canvas, y: f32, items: Vec<(String, bool, Hit)>| {
            let bw = ((b.w - 6.0 * (items.len() as f32 - 1.0)) / items.len() as f32).min(130.0);
            for (k, (l, lit, h)) in items.into_iter().enumerate() {
                s.btn(
                    c,
                    R::new(b.x + k as f32 * (bw + 6.0), y, bw, 26.0),
                    pal,
                    &l,
                    lit,
                    h,
                );
            }
        };
        Self::section(c, b.x, y, pal, "What");
        y += 16.0;
        row(
            self,
            c,
            y,
            vec![
                (
                    "MIX".into(),
                    self.what == ExportWhat::Mix,
                    Hit::What(ExportWhat::Mix),
                ),
                (
                    "REGION".into(),
                    self.what == ExportWhat::Region,
                    Hit::What(ExportWhat::Region),
                ),
                (
                    "STEMS".into(),
                    self.what == ExportWhat::Stems,
                    Hit::What(ExportWhat::Stems),
                ),
            ],
        );
        y += 32.0;
        let note = match self.what {
            ExportWhat::Mix => "the whole song through the master".to_string(),
            ExportWhat::Region => "the loop range or a part".to_string(),
            ExportWhat::Stems => {
                "stems: tracks and busses, one file each (before the master)".to_string()
            }
        };
        c.text(Face::Sans, 9.0, b.x, y, Align::Left, pal.label, 1.0, &note);
        y += 20.0;
        if self.what == ExportWhat::Region {
            let p = ctx.project;
            let mut items = vec![("LOOP".to_string(), self.range.is_none(), Hit::Range(None))];
            for (i, part) in p.parts.iter().enumerate().take(5) {
                items.push((
                    part.name.clone(),
                    self.range == Some(i),
                    Hit::Range(Some(i)),
                ));
            }
            row(self, c, y, items);
            y += 34.0;
        }
        Self::section(c, b.x, y, pal, "Format");
        y += 16.0;
        row(
            self,
            c,
            y,
            vec![
                (
                    "WAV 24".into(),
                    self.format == ExportFormat::Wav24,
                    Hit::Format(ExportFormat::Wav24),
                ),
                (
                    "WAV 32 FLOAT".into(),
                    self.format == ExportFormat::Wav32f,
                    Hit::Format(ExportFormat::Wav32f),
                ),
                (
                    "FLAC 24".into(),
                    self.format == ExportFormat::Flac24,
                    Hit::Format(ExportFormat::Flac24),
                ),
            ],
        );
        y += 40.0;
        Self::section(c, b.x, y, pal, "Loudness");
        y += 16.0;
        let norms: [(Option<f32>, &str); 5] = [
            (None, "AS IT IS"),
            (Some(-23.0), "-23"),
            (Some(-16.0), "-16"),
            (Some(-14.0), "-14"),
            (Some(-9.0), "-9"),
        ];
        row(
            self,
            c,
            y,
            norms
                .iter()
                .map(|(v, l)| (l.to_string(), self.norm == *v, Hit::Norm(*v)))
                .collect(),
        );
        y += 32.0;
        c.text(
            Face::Sans,
            9.0,
            b.x,
            y,
            Align::Left,
            pal.label,
            1.0,
            "LUFS integrated; the true peak stays under -1 dBTP.",
        );
        y += 24.0;
        self.btn(
            c,
            R::new(b.x, y, 200.0, 26.0),
            pal,
            if self.tail {
                "TAIL: RING OUT"
            } else {
                "TAIL: CUT AT THE END"
            },
            self.tail,
            Hit::Tail,
        );
        y += 44.0;
        let busy = st.progress.as_ref().is_some_and(|p| p.1 < 1.0);
        self.btn(
            c,
            R::new(b.x, y, b.w, 34.0),
            pal,
            if busy { "EXPORTING ..." } else { "EXPORT" },
            true,
            Hit::Go,
        );
        y += 44.0;
        if let Some((what, done)) = &st.progress {
            let pr = R::new(b.x, y, b.w, 12.0);
            c.rrect(pr, 3.0, Rgb::BLACK, 0.5);
            c.rrect(
                R::new(pr.x, pr.y, pr.w * done.clamp(0.0, 1.0), pr.h),
                3.0,
                pal.accent,
                1.0,
            );
            c.text(
                Face::Sans,
                9.0,
                b.x,
                y + 16.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("{what}: {:.0} %", done * 100.0),
            );
            y += 40.0;
        }
        y = y.max(b.bottom() - 60.0);
        Self::section(c, b.x, y, pal, "For REAPER");
        y += 16.0;
        self.btn(
            c,
            R::new(b.x, y, 240.0, 26.0),
            pal,
            "REAPER PROJECT (.RPP)",
            false,
            Hit::Rpp,
        );
    }

    fn new_track_items() -> Vec<&'static crate::plugins::Entry> {
        crate::plugins::instruments().collect()
    }

    fn draw_new_track(&mut self, c: &mut Canvas, b: R, pal: &Palette) {
        let mut y = b.y;
        let bw = (b.w - 12.0) / 3.0;
        for (k, l) in ["INSTRUMENT", "AUDIO", "BUS"].iter().enumerate() {
            self.btn(
                c,
                R::new(b.x + k as f32 * (bw + 6.0), y, bw, 28.0),
                pal,
                l,
                self.kind == k as u8,
                Hit::Kind(k as u8),
            );
        }
        y += 38.0;
        Self::section(c, b.x, y, pal, "Name (optional)");
        y += 16.0;
        self.field(c, R::new(b.x, y, b.w, 24.0), pal, Field::TrackName);
        y += 36.0;
        match self.kind {
            0 => {
                Self::section(c, b.x, y, pal, "Instrument  (Up/Down, Enter)");
                y += 16.0;
                let items = Self::new_track_items();
                self.list(
                    c,
                    R::new(b.x, y, b.w, b.bottom() - y),
                    pal,
                    &items
                        .iter()
                        .map(|e| (e.name.to_string(), e.description.to_string()))
                        .collect::<Vec<_>>(),
                );
            }
            1 => {
                Self::section(c, b.x, y, pal, "Input");
                y += 16.0;
                self.btn(
                    c,
                    R::new(b.x, y, 140.0, 26.0),
                    pal,
                    "MONO  IN 1",
                    !self.stereo,
                    Hit::Stereo(false),
                );
                self.btn(
                    c,
                    R::new(b.x + 146.0, y, 140.0, 26.0),
                    pal,
                    "STEREO  IN 1/2",
                    self.stereo,
                    Hit::Stereo(true),
                );
                y += 40.0;
                self.btn(
                    c,
                    R::new(b.x, y, b.w, 32.0),
                    pal,
                    "ADD AUDIO TRACK  (Enter)",
                    true,
                    Hit::Add,
                );
            }
            _ => {
                c.text(
                    Face::Sans,
                    10.0,
                    b.x,
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    "A bus takes sends from other tracks (reverb, delay).",
                );
                y += 24.0;
                self.btn(
                    c,
                    R::new(b.x, y, b.w, 32.0),
                    pal,
                    "ADD BUS  (Enter)",
                    true,
                    Hit::Add,
                );
            }
        }
    }

    fn picker_items(&self, instrument: bool) -> Vec<&'static crate::plugins::Entry> {
        let f = self.filter.text().to_lowercase();
        let all: Vec<&'static crate::plugins::Entry> = if instrument {
            crate::plugins::instruments().collect()
        } else {
            crate::plugins::effects().collect()
        };
        all.into_iter()
            .filter(|e| {
                f.is_empty()
                    || e.name.to_lowercase().contains(&f)
                    || e.description.to_lowercase().contains(&f)
                    || e.slug.contains(&f)
            })
            .collect()
    }

    fn draw_picker(&mut self, c: &mut Canvas, b: R, instrument: bool, pal: &Palette) {
        let mut y = b.y;
        self.field(c, R::new(b.x, y, b.w, 24.0), pal, Field::Filter);
        if self.filter.is_empty() {
            c.text(
                Face::Sans,
                9.5,
                b.x + 8.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "type to search ...",
            );
        }
        y += 34.0;
        let items: Vec<(String, String)> = self
            .picker_items(instrument)
            .iter()
            .map(|e| (e.name.to_string(), e.description.to_string()))
            .collect();
        self.list(c, R::new(b.x, y, b.w, b.bottom() - y), pal, &items);
    }

    /// A list with a name and a description per row, `sel` lit.
    fn list(&mut self, c: &mut Canvas, r: R, pal: &Palette, items: &[(String, String)]) {
        w::well(c, r, pal);
        let rh = 36.0;
        let rows = ((r.h - 8.0) / rh).floor().max(1.0) as usize;
        if !items.is_empty() {
            self.sel = self.sel.min(items.len() - 1);
        }
        if self.sel >= self.scroll + rows {
            self.scroll = self.sel + 1 - rows;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        for (k, (name, desc)) in items.iter().enumerate().skip(self.scroll).take(rows) {
            let rr = R::new(
                r.x + 4.0,
                r.y + 4.0 + (k - self.scroll) as f32 * rh,
                r.w - 8.0,
                rh - 2.0,
            );
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.2);
            }
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 2.0, rr.w - 16.0, 16.0),
                Face::Sans,
                11.0,
                Align::Left,
                if k == self.sel { pal.accent } else { pal.text },
                1.0,
                name,
            );
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 18.0, rr.w - 16.0, 13.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                desc,
            );
            self.hit(rr, Hit::Pick(k));
        }
        if items.len() > rows {
            let k = rows as f32 / items.len() as f32;
            let th = (r.h - 8.0) * k;
            let ty =
                r.y + 4.0 + (r.h - 8.0 - th) * self.scroll as f32 / (items.len() - rows) as f32;
            c.rrect(R::new(r.right() - 5.0, ty, 3.0, th), 1.5, pal.label, 0.7);
        }
        if items.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                r.x + 10.0,
                r.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "Nothing matches.",
            );
        }
    }

    // ------------------------------------------------------------ input

    pub fn mouse(
        &mut self,
        m: &Mouse,
        r: R,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        match m.ev {
            MouseEv::Down { double, .. } => {
                let hit = self
                    .hits
                    .iter()
                    .rev()
                    .find(|(hr, _)| hr.contains(m.x, m.y))
                    .map(|(_, h)| h.clone());
                match hit {
                    Some(Hit::Field(f)) => {
                        self.focus = Some(f);
                        let e = self.edit_mut(f);
                        e.press(m.x, m.mods.shift, double);
                    }
                    Some(h) => {
                        if let Hit::Pick(k) = h {
                            let again = self.sel == k;
                            self.sel = k;
                            if double || again {
                                self.activate(Hit::Pick(k), st, ctx, out);
                            }
                        } else {
                            self.activate(h, st, ctx, out);
                        }
                    }
                    None => self.focus = None,
                }
                true
            }
            MouseEv::Drag => {
                if let Some(f) = self.focus {
                    self.edit_mut(f).drag(m.x);
                }
                true
            }
            MouseEv::Wheel { dy, .. } => {
                if dy > 0.0 {
                    self.sel = self.sel.saturating_sub(3);
                } else {
                    self.sel += 3;
                }
                let _ = r;
                true
            }
            _ => true,
        }
    }

    /// Keys while a panel is open: true when taken.
    pub fn key(
        &mut self,
        k: &KeyEvent,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        let Some(kind) = self.open.clone() else {
            return false;
        };
        // Settings > Keys waits for a new key.
        if let Some(id) = self.capture {
            if k.key == Some(Key::Escape) && !k.ctrl {
                self.capture = None;
                self.conflict = None;
                return true;
            }
            if self.conflict.is_some() {
                return true;
            }
            if let Some(chord) = Chord::of(k) {
                if ctx.ui.keys.conflicts(id, &chord).is_empty() {
                    out.push(PanelOut::BindKey(id, chord, false));
                    self.capture = None;
                } else {
                    self.conflict = Some((id, chord));
                }
            }
            return true;
        }
        if k.key == Some(Key::Escape) {
            if self.focus.is_some() && !matches!(kind, PanelKind::Picker { .. }) {
                self.focus = None;
            } else {
                self.close();
            }
            return true;
        }
        let list_len = match &kind {
            PanelKind::Project => st.projects.len(),
            PanelKind::Devices => st.devices.as_ref().map(|d| d.0.len()).unwrap_or(0),
            PanelKind::NewTrack if self.kind == 0 => Self::new_track_items().len(),
            PanelKind::Picker { instrument, .. } => self.picker_items(*instrument).len(),
            _ => 0,
        };
        match k.key {
            Some(Key::Up) if list_len > 0 => {
                self.sel = self.sel.saturating_sub(1);
                return true;
            }
            Some(Key::Down) if list_len > 0 => {
                self.sel = (self.sel + 1).min(list_len - 1);
                return true;
            }
            Some(Key::PageDown) if list_len > 0 => {
                self.sel = (self.sel + 8).min(list_len - 1);
                return true;
            }
            Some(Key::PageUp) => {
                self.sel = self.sel.saturating_sub(8);
                return true;
            }
            Some(Key::Enter) => {
                let h = match (&kind, self.focus) {
                    (_, Some(Field::SaveAs)) => Some(Hit::SaveAs),
                    (_, Some(Field::NewName)) => Some(Hit::Template(Template::Empty)),
                    (_, Some(Field::Addr)) => Some(Hit::Follow),
                    (PanelKind::Project, _) if list_len > 0 => Some(Hit::Open(self.sel, false)),
                    (PanelKind::Devices, _) if list_len > 0 => Some(Hit::Device(self.sel)),
                    (PanelKind::NewTrack, _) if self.kind == 0 => Some(Hit::Pick(self.sel)),
                    (PanelKind::NewTrack, _) => Some(Hit::Add),
                    (PanelKind::Picker { .. }, _) if list_len > 0 => Some(Hit::Pick(self.sel)),
                    (PanelKind::Export, _) => Some(Hit::Go),
                    _ => None,
                };
                if let Some(h) = h {
                    self.activate(h, st, ctx, out);
                }
                return true;
            }
            Some(Key::Tab) if matches!(kind, PanelKind::NewTrack) => {
                self.kind = (self.kind + if k.shift { 2 } else { 1 }) % 3;
                self.sel = 0;
                return true;
            }
            _ => {}
        }
        // Typing goes to the focused field; in the new-track panel typing
        // names the track; in the picker it searches.
        let f = self.focus.or(match kind {
            PanelKind::NewTrack => Some(Field::TrackName),
            PanelKind::Picker { .. } => Some(Field::Filter),
            PanelKind::Settings if self.tab == KEYS_TAB => Some(Field::Filter),
            _ => None,
        });
        if let Some(f) = f {
            if k.ctrl && !k.ctrl_letter('a') && k.paste.is_none() {
                return false;
            }
            let before = self.edit_mut(f).text().to_string();
            let taken = edit_key(self.edit_mut(f), k);
            if taken {
                self.focus = Some(f);
                if f == Field::Filter && self.filter.text() != before {
                    self.sel = 0;
                    self.scroll = 0;
                }
                return true;
            }
        }
        // Everything else waits while a modal chooser is open.
        self.modal()
    }

    fn activate(&mut self, h: Hit, st: &EngineState, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let send = |out: &mut Vec<PanelOut>, m: ToEngine| out.push(PanelOut::Send(m));
        let cur_dev = st.devices.as_ref().and_then(|d| d.1.clone());
        match h {
            Hit::Close => self.close(),
            Hit::Tab(t) => {
                if t == 1 {
                    send(out, ToEngine::ClockPorts);
                }
                self.tab = t;
                self.latency_page = false;
                self.focus = None;
            }
            Hit::Field(f) => self.focus = Some(f),
            Hit::Save => send(out, ToEngine::Save),
            Hit::SaveAs => {
                let name = self.save_as.text().trim().to_string();
                if name.is_empty() {
                    self.focus = Some(Field::SaveAs);
                    out.push(PanelOut::Say("type a name to save as".into(), false));
                } else {
                    send(out, ToEngine::SaveAs { name });
                    self.save_as.set_text("");
                    self.close();
                }
            }
            Hit::Template(t) => {
                let mut name = self.new_name.text().trim().to_string();
                if name.is_empty() {
                    name = default_name(t);
                }
                send(out, ToEngine::New { name, template: t });
                self.new_name.set_text("");
                self.close();
            }
            Hit::Open(k, autosave) => {
                if let Some(p) = st.projects.get(k) {
                    send(
                        out,
                        ToEngine::Open {
                            dir: p.dir.clone(),
                            autosave,
                        },
                    );
                    self.close();
                }
            }
            Hit::Device(k) => {
                if let Some((list, _, _)) = &st.devices {
                    if let Some(d) = list.get(k) {
                        send(
                            out,
                            ToEngine::OpenDevice {
                                choice: DeviceChoice {
                                    id: d.id.clone(),
                                    rate: None,
                                    buffer: if d.bluetooth { Some(1024) } else { None },
                                },
                            },
                        );
                        if self.first_start {
                            self.first_start = false;
                            self.open = None;
                        }
                    }
                }
            }
            Hit::Rate(rate) => {
                if let Some(d) = cur_dev {
                    send(
                        out,
                        ToEngine::OpenDevice {
                            choice: DeviceChoice {
                                id: d.id,
                                rate: Some(rate),
                                buffer: None,
                            },
                        },
                    );
                }
            }
            Hit::Buffer(buffer) => {
                if let Some(d) = cur_dev {
                    send(
                        out,
                        ToEngine::OpenDevice {
                            choice: DeviceChoice {
                                id: d.id,
                                rate: None,
                                buffer: Some(buffer),
                            },
                        },
                    );
                }
            }
            Hit::Cue(ch) => send(out, ToEngine::SetCue { channels: ch }),
            Hit::Latency => self.latency_page = true,
            Hit::Back => self.latency_page = false,
            Hit::LatOut => self.lat_out += 1,
            Hit::LatIn => self.lat_in += 1,
            Hit::Measure => send(
                out,
                ToEngine::MeasureLatency {
                    out: self.lat_out,
                    input: self.lat_in,
                },
            ),
            Hit::Learn(a) => send(out, ToEngine::Learn { action: Some(a) }),
            Hit::PadsLive(on) => send(out, ToEngine::SetPadsLive { on }),
            Hit::KeyCapture(id) => {
                self.capture = Some(id);
                self.conflict = None;
            }
            Hit::KeyCancel => {
                self.capture = None;
                self.conflict = None;
            }
            Hit::KeySwap | Hit::KeyTake => {
                if let Some((id, chord)) = self.conflict.take() {
                    out.push(PanelOut::BindKey(id, chord, h == Hit::KeySwap));
                }
                self.capture = None;
            }
            Hit::KeyReset(id) => out.push(PanelOut::ResetKeys(Some(id))),
            Hit::KeyResetAll => out.push(PanelOut::ResetKeys(None)),
            Hit::KeyLearn(id) => send(
                out,
                ToEngine::Learn {
                    action: Some(learn_name(id)),
                },
            ),
            Hit::KeyForget(id) => send(
                out,
                ToEngine::Forget {
                    action: learn_name(id),
                },
            ),
            Hit::LearnCancel => send(out, ToEngine::Learn { action: None }),
            Hit::Lead(on) => send(
                out,
                ToEngine::Mirror {
                    cmd: MirrorCmd::Lead { on },
                },
            ),
            Hit::Follow => {
                let a = self.addr.text().trim().to_string();
                if a.is_empty() {
                    self.focus = Some(Field::Addr);
                } else {
                    send(
                        out,
                        ToEngine::Mirror {
                            cmd: MirrorCmd::Follow { addr: Some(a) },
                        },
                    );
                }
            }
            Hit::StopFollow => send(
                out,
                ToEngine::Mirror {
                    cmd: MirrorCmd::Follow { addr: None },
                },
            ),
            Hit::ClockMode(m) => {
                send(out, ToEngine::SetClock { mode: m.into() });
                send(out, ToEngine::ClockPorts);
            }
            Hit::ClockPort => {
                // All hardware outputs first, then each port in turn.
                let (list, cur) = match &st.clock_ports {
                    Some((l, c, _)) => (l.clone(), c.clone()),
                    None => (Vec::new(), String::new()),
                };
                let mut all = vec![String::new()];
                all.extend(list);
                let i = all.iter().position(|p| *p == cur).unwrap_or(0);
                let next = all[(i + 1) % all.len()].clone();
                send(out, ToEngine::SetClockPort { port: next });
                send(out, ToEngine::ClockPorts);
            }
            Hit::Find => send(
                out,
                ToEngine::Mirror {
                    cmd: MirrorCmd::Discover,
                },
            ),
            Hit::Peer(k) => {
                if let Some(p) = st.peers.as_ref().and_then(|l| l.get(k)) {
                    send(
                        out,
                        ToEngine::Mirror {
                            cmd: MirrorCmd::Follow {
                                addr: Some(p.addr.clone()),
                            },
                        },
                    );
                }
            }
            Hit::TakeOver => send(
                out,
                ToEngine::Mirror {
                    cmd: MirrorCmd::TakeOver,
                },
            ),
            Hit::TimeMode(mode) => {
                let mut t = ctx.project.time.clone();
                if t.mode != mode {
                    t.mode = mode;
                    out.push(PanelOut::Op(Op::SetTime { time: t }));
                }
            }
            Hit::ClickOut(o) => {
                let mut c = ctx.project.click.clone();
                c.out = o;
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::LoopTakes => {
                let mut c = ctx.project.click.clone();
                c.loop_takes = !c.loop_takes;
                out.push(PanelOut::Op(Op::SetClick { click: c }));
            }
            Hit::What(x) => self.what = x,
            Hit::Format(f) => self.format = f,
            Hit::Norm(n) => self.norm = n,
            Hit::Tail => self.tail = !self.tail,
            Hit::Range(r) => self.range = r,
            Hit::Go => {
                let range = match self.what {
                    ExportWhat::Region => match self.range {
                        None => Some((ctx.project.looping.start, ctx.project.looping.end)),
                        Some(i) => ctx.project.parts.get(i).map(|p| (p.start, p.end)),
                    },
                    _ => None,
                };
                send(
                    out,
                    ToEngine::Export {
                        spec: ExportSpec {
                            what: self.what,
                            format: self.format,
                            range,
                            normalize: self.norm,
                            tail: self.tail,
                            dir: None,
                        },
                    },
                );
            }
            Hit::Rpp => send(out, ToEngine::ExportRpp),
            Hit::Kind(k) => {
                self.kind = k;
                self.sel = 0;
            }
            Hit::Stereo(s) => self.stereo = s,
            Hit::Add => self.add_track(None, ctx, out),
            Hit::Pick(k) => match self.open.clone() {
                Some(PanelKind::NewTrack) => {
                    let items = Self::new_track_items();
                    if let Some(e) = items.get(k) {
                        self.add_track(Some(e.slug), ctx, out);
                    }
                }
                Some(PanelKind::Picker {
                    track,
                    instrument,
                    index,
                }) => {
                    let items = self.picker_items(instrument);
                    if let Some(e) = items.get(k) {
                        out.push(PanelOut::Op(Op::AddSlot {
                            track,
                            plugin: e.slug.to_string(),
                            instrument,
                            index,
                            state: String::new(),
                        }));
                        out.push(PanelOut::Say(format!("{} added", e.name), false));
                        self.close();
                    }
                }
                _ => {}
            },
        }
    }

    fn add_track(&mut self, plugin: Option<&str>, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let p = ctx.project;
        let typed = self.track_name.text().trim().to_uppercase();
        let (kind, default) = match self.kind {
            0 => (
                TrackKind::Instrument,
                plugin
                    .and_then(crate::plugins::find)
                    .map(|e| e.name.replace("NIRU", "").trim().to_string())
                    .unwrap_or_else(|| "SYNTH".into()),
            ),
            1 => (
                TrackKind::Audio,
                format!(
                    "AUDIO {}",
                    p.tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Audio)
                        .count()
                        + 1
                ),
            ),
            _ => (
                TrackKind::Bus,
                format!(
                    "BUS {}",
                    p.tracks.iter().filter(|t| t.kind == TrackKind::Bus).count() + 1
                ),
            ),
        };
        let name = if typed.is_empty() {
            if default.is_empty() {
                "TRACK".into()
            } else {
                default
            }
        } else {
            typed
        };
        let name = unique_name(&name, p.tracks.iter().map(|t| t.name.as_str()));
        // After the selected track (busses go to the end).
        let index = if kind == TrackKind::Bus {
            None
        } else {
            ctx.ui
                .track
                .and_then(|t| p.track_index(t))
                .filter(|i| p.tracks[*i].kind != TrackKind::Bus)
                .map(|i| i + 1)
        };
        let mut ops = vec![Op::AddTrack {
            kind,
            name: name.clone(),
            plugin: plugin.map(String::from),
            index,
        }];
        if kind == TrackKind::Audio && self.stereo {
            // The new track's id is the project's next id.
            let id = p.next_id + 1;
            ops.push(Op::SetTrack {
                id,
                field: crate::ops::TrackField::Input(crate::model::Input { audio: vec![0, 1] }),
            });
        }
        let op = if ops.len() == 1 {
            ops.remove(0)
        } else {
            Op::Batch { ops }
        };
        out.push(PanelOut::Op(op));
        out.push(PanelOut::Select(p.next_id + 1));
        out.push(PanelOut::Say(format!("{name} added"), false));
        self.track_name.set_text("");
        self.close();
    }
}

/// `name`, or `name 2`, `name 3` ... when a track has it already.
fn unique_name<'a>(name: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let free = |n: &str| !taken.clone().any(|t| t.eq_ignore_ascii_case(n));
    if free(name) {
        return name.to_string();
    }
    (2..1000)
        .map(|k| format!("{name} {k}"))
        .find(|n| free(n))
        .unwrap_or_else(|| name.to_string())
}

/// A dated name for a new project.
fn default_name(t: Template) -> String {
    let secs = local_secs();
    let days = secs / 86400;
    let (y, m, d) = civil(days as i64);
    let base = match t {
        Template::Ensamverk => "Ensamverk",
        _ => "Song",
    };
    format!(
        "{base} {y:04}-{m:02}-{d:02} {:02}{:02}",
        (secs / 3600) % 24,
        (secs / 60) % 60
    )
}

/// Seconds since 1970 in local time (the UTC offset from libc).
fn local_secs() -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let t = now as libc::time_t;
    // SAFETY: localtime_r writes only into `tm`.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
    if ok {
        (now as i64 + tm.tm_gmtoff as i64).max(0) as u64
    } else {
        now
    }
}

/// Days since 1970-01-01 to (year, month, day).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// "2 hours ago", "3 days ago", "2026-12-01".
fn ago(t: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let d = now.saturating_sub(t);
    if d < 120 {
        "just now".into()
    } else if d < 7200 {
        format!("{} minutes ago", d / 60)
    } else if d < 172800 {
        format!("{} hours ago", d / 3600)
    } else if d < 14 * 86400 {
        format!("{} days ago", d / 86400)
    } else {
        let (y, m, dd) = civil((t / 86400) as i64);
        format!("{y:04}-{m:02}-{dd:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_drone_is_drone_2() {
        let names = ["DRONE", "DRONE 2", "PULSE"];
        assert_eq!(unique_name("DRONE", names.iter().copied()), "DRONE 3");
        assert_eq!(unique_name("BASS", names.iter().copied()), "BASS");
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(civil(0), (1970, 1, 1));
        // 2026-12-21
        assert_eq!(civil(20808), (2026, 12, 21));
    }

    #[test]
    fn the_learn_list_uses_the_engine_names() {
        let l = learn_actions();
        assert!(l.iter().any(|(n, _)| n == "play"));
        for (n, _) in &l {
            assert!(crate::controllers::Action::parse(n).is_some(), "{n}");
        }
    }

    #[test]
    fn a_panel_slides_in_from_the_right() {
        let mut p = Panels::new();
        p.show(PanelKind::Export, false);
        let area = R::new(0.0, 50.0, 1366.0, 700.0);
        let r = p.rect(area);
        assert!(r.right() >= area.right() - 0.5);
        assert!(r.w >= 400.0 && r.w <= 560.0);
        // The first-start chooser is modal and centred.
        p.show(PanelKind::Devices, true);
        assert!(p.modal());
        let m = p.rect(area);
        assert!((m.cx() - area.cx()).abs() < 1.0);
        p.close();
        assert!(p.is_open());
    }
}
