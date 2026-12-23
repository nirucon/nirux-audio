//! EXPORT TRACK... and EXPORT CLIP...: the small menu of choices the
//! track menu turns into (how it sounds, which time, which format), then
//! one file "<Project> - <TRACK>" in the project's export folder. The
//! choices are remembered for the next export.
use super::menu::{Menu, Out, Row};
use crate::ipc::{
    ExportFormat, ExportSpec, ExportWhat, ToEngine, TrackJob, TrackRange, TrackSound,
};
use niruaudio::gui::canvas::R;
use std::cell::{Cell, RefCell};

/// The choices of a track export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opts {
    pub sound: TrackSound,
    pub range: TrackRange,
    pub format: ExportFormat,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            sound: TrackSound::Fx,
            range: TrackRange::Song,
            format: ExportFormat::Wav24,
        }
    }
}

thread_local! {
    static LAST: Cell<Opts> = Cell::new(Opts::default());
    /// The clips of an EXPORT CLIP... being chosen (empty: the track).
    static CLIPS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// The export chosen in the track menu, for `trackmenu::act`.
    static READY: RefCell<Option<ToEngine>> = const { RefCell::new(None) };
}

/// Keep the export chosen until the view acts on the track menu's pick.
pub fn set_ready(m: ToEngine) {
    READY.with(|r| *r.borrow_mut() = Some(m));
}

/// The export chosen (once).
pub fn take_ready() -> Option<ToEngine> {
    READY.with(|r| r.borrow_mut().take())
}

/// The choices last used.
pub fn last() -> Opts {
    LAST.with(|l| l.get())
}

/// What a row of the export menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpAct {
    Sound(TrackSound),
    Range(TrackRange),
    Format(ExportFormat),
    Go,
}

const SOUNDS: [(&str, TrackSound); 3] = [
    ("WITH FX", TrackSound::Fx),
    ("DRY", TrackSound::Dry),
    ("MASTER", TrackSound::Master),
];
const RANGES: [(&str, TrackRange); 3] = [
    ("SONG", TrackRange::Song),
    ("LOOP", TrackRange::Loop),
    ("PART", TrackRange::Part),
];

fn formats() -> Vec<(&'static str, ExportFormat)> {
    let mut v = vec![
        ("WAV 24", ExportFormat::Wav24),
        ("WAV 32F", ExportFormat::Wav32f),
    ];
    if crate::mp3::available() {
        v.push(("MP3 320", ExportFormat::Mp3Cbr320));
    }
    v
}

/// The rows for `o` (`clips`: an EXPORT CLIP, its time is the clips').
pub fn rows(o: &Opts, clips: bool) -> Vec<Row<ExpAct>> {
    let mut v = vec![Row::chips(
        "SOUND",
        SOUNDS
            .iter()
            .map(|(n, s)| (n.to_string(), ExpAct::Sound(*s)))
            .collect(),
        SOUNDS.iter().position(|(_, s)| *s == o.sound),
    )];
    if clips {
        v.push(Row::chips(
            "RANGE",
            vec![("THE CLIPS".to_string(), ExpAct::Range(TrackRange::Clips))],
            Some(0),
        ));
    } else {
        v.push(Row::chips(
            "RANGE",
            RANGES
                .iter()
                .map(|(n, r)| (n.to_string(), ExpAct::Range(*r)))
                .collect(),
            RANGES.iter().position(|(_, r)| *r == o.range),
        ));
    }
    let f = formats();
    v.push(Row::chips(
        "FORMAT",
        f.iter()
            .map(|(n, x)| (n.to_string(), ExpAct::Format(*x)))
            .collect(),
        f.iter().position(|(_, x)| *x == o.format),
    ));
    v.push(Row::Sep);
    v.push(Row::item("EXPORT", ExpAct::Go).key("Enter"));
    v
}

/// The export menu for track `name` at (x, y); `clips` given: EXPORT
/// CLIP of those. The highlight starts on EXPORT (Return exports).
pub fn open(name: &str, clips: &[u32], x: f32, y: f32, bounds: R) -> Menu<ExpAct> {
    CLIPS.with(|c| *c.borrow_mut() = clips.to_vec());
    let title = if clips.is_empty() {
        format!("EXPORT {}", name.to_uppercase())
    } else {
        format!("EXPORT CLIP OF {}", name.to_uppercase())
    };
    let mut m = Menu::titled(&title, rows(&last(), !clips.is_empty()), x, y, bounds);
    m.hover = Some(super::menu::Pos {
        row: m.rows.len() - 1,
        col: 0,
    });
    m
}

/// A choice was made: Some(message) when it exports, None while the
/// menu stays (it is rebuilt with the new choice).
pub fn pick(m: &mut Menu<ExpAct>, a: ExpAct, track: u32) -> Option<ToEngine> {
    let mut o = last();
    match a {
        ExpAct::Sound(s) => o.sound = s,
        ExpAct::Range(r) => o.range = r,
        ExpAct::Format(f) => o.format = f,
        ExpAct::Go => {
            let clips = CLIPS.with(|c| std::mem::take(&mut *c.borrow_mut()));
            let mut range = o.range;
            if !clips.is_empty() {
                range = TrackRange::Clips;
            }
            return Some(ToEngine::ExportTracks {
                spec: ExportSpec {
                    what: ExportWhat::Mix,
                    format: o.format,
                    range: None,
                    normalize: None,
                    tail: true,
                    dir: None,
                    artist: None,
                    gap: 0.0,
                },
                job: TrackJob {
                    tracks: vec![track],
                    sound: o.sound,
                    range,
                    clips,
                },
            });
        }
    }
    LAST.with(|l| l.set(o));
    let clips = CLIPS.with(|c| !c.borrow().is_empty());
    let hover = m.hover;
    m.rows = rows(&o, clips);
    m.hover = hover;
    None
}

/// Drive the export menu with what a click or key did: Some(Ok(msg))
/// export, Some(Err(())) closed, None still open.
pub fn out(m: &mut Menu<ExpAct>, o: Out<ExpAct>, track: u32) -> Option<Result<ToEngine, ()>> {
    match o {
        Out::Keep => None,
        Out::Close => {
            CLIPS.with(|c| c.borrow_mut().clear());
            Some(Err(()))
        }
        Out::Pick(a) => pick(m, a, track).map(Ok),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::gui::keys::{Key, KeyEvent};

    fn key(k: Key) -> KeyEvent {
        KeyEvent {
            key: Some(k),
            ..Default::default()
        }
    }

    #[test]
    fn the_export_menu_remembers_choices_and_exports_on_return() {
        let b = R::new(0.0, 0.0, 1280.0, 720.0);
        let mut m = open("snare", &[], 1200.0, 700.0, b);
        assert!(m.at.right() <= 1280.0 && m.at.bottom() <= 720.0);
        assert_eq!(m.title, "EXPORT SNARE");
        // DRY by the mouse: the menu stays and shows it.
        let d = m.cell_rect(0, 1);
        let o = m.click(d.cx(), d.cy());
        assert!(out(&mut m, o, 7).is_none());
        assert!(matches!(&m.rows[0], Row::Chips { on: Some(1), .. }));
        // Return on a chip picks it; down to EXPORT, Return exports.
        for _ in 0..3 {
            m.key(&key(Key::Down));
        }
        let o = m.key(&key(Key::Enter));
        let Some(Ok(ToEngine::ExportTracks { job, spec })) = out(&mut m, o, 7) else {
            panic!("exports");
        };
        assert_eq!(job.tracks, vec![7]);
        assert_eq!(job.sound, TrackSound::Dry);
        assert_eq!(job.range, TrackRange::Song);
        assert!(job.clips.is_empty() && spec.tail);
        // Remembered.
        assert_eq!(last().sound, TrackSound::Dry);
        // EXPORT CLIP: the clips' time.
        let mut m = open("snare", &[3, 4], 10.0, 10.0, b);
        let o = m.key(&key(Key::Enter));
        let Some(Ok(ToEngine::ExportTracks { job, .. })) = out(&mut m, o, 7) else {
            panic!("exports");
        };
        assert_eq!(job.clips, vec![3, 4]);
        assert_eq!(job.range, TrackRange::Clips);
        LAST.with(|l| l.set(Opts::default()));
    }
}
