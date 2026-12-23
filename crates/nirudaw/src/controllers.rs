//! Controller maps (AKAI MPK mini 3, KORG nanoKONTROL2, Behringer FCB1010)
//! and MIDI learn (docs/NIRUDAW-DESIGN.md, 6). (Owner: the offline work.)
//!
//! The control thread calls [`Controllers::handle`] for every MIDI message
//! from every port. `Some(hit)` means the message is a control and must not
//! reach an instrument; `None` means it is not one of ours (play it, if the
//! port plays the input track, see [`Controllers::port_role`]).
//!
//! # Default maps
//!
//! **KORG nanoKONTROL2**, factory scene, channel 1, on the raw port (its
//! name contains `nanoKONTROL2`), and the same CC numbers on channel 16 on
//! the NIRUNANOK2 service's virtual port `NIRUX nanoKONTROL2` (its REAPER
//! layer). Both ports have role 1 (control only).
//!
//! | CC | Action | | CC | Action |
//! | --- | --- | --- | --- | --- |
//! | 0..7 | `TrackVolume(0..7)` (fader, see [`fader_db`]) | | 41 | `Play` |
//! | 16..23 | `TrackPan(0..7)` (knob, see [`knob_pan`]) | | 42 | `Stop` |
//! | 32..39 | `TrackSolo(0..7)` | | 43 | `Rewind` |
//! | 48..55 | `TrackMute(0..7)` | | 44 | `Forward` |
//! | 64..71 | `TrackArm(0..7)` | | 45 | `Record` |
//! | 58 | `PrevTrack` | | 46 | `Loop` (cycle) |
//! | 59 | `NextTrack` | | 60 | `Marker` (marker set) |
//! | 61 | `PrevPart` (marker <) | | 62 | `NextPart` (marker >) |
//!
//! Buttons on channel 1 are in the owner's TOGGLE mode: each press sends
//! 127 and 0 in turn, so every change of value is a press, except a 0 that
//! follows a 127 on the same CC within [`RELEASE_MS`] ms: that is the
//! release of a button in momentary mode and is ignored. On channel 16
//! (NIRUNANOK2) a press is CC 127 then CC 0: only the 127 is a press.
//!
//! While the NIRUX port is there (NIRUNANOK2 runs) the raw nanoKONTROL2
//! port is ignored, so a press never counts twice. NIRUNANOK2 0.2 keeps its
//! REAPER layer while NIRUDAW has the focus (`daw_classes`).
//!
//! **Behringer FCB1010** (stock firmware, Program Change on channel 1,
//! from any port but the MPK's). Outside Live the studio map, the same
//! as reaper-suite's FCB bank 0 ([`fcb_studio`]):
//!
//! | PC | Action | | PC | Action |
//! | --- | --- | --- | --- | --- |
//! | 0 | `Record` (E: record, or again) | | 10 | `PrevTrack` |
//! | 1 | `Stop` (Alt+E: stop, keep) | | 11 | `NextTrack` |
//! | 2 | `RecordKeep` (Shift+E) | | 12 | `ArmSelected` |
//! | 3 | `PlayStop` | | 13 | `MonitorSelected` |
//! | 4 | `Undo` | | 14 | `MuteSelected` |
//! | 5 | `Click` | | 15 | `SoloSelected` |
//! | 6 | `CountIn` | | 16 | `PrevTake` |
//! | 7 | `Rewind` | | 17 | `NextTake` |
//! | 8 | `Loop` | | 18 | nothing (learn) |
//! | 9 | `Marker` | | 19 | `Panic` |
//!
//! In Live the show map ([`fcb_program`]):
//!
//! | PC | Action | | PC | Action |
//! | --- | --- | --- | --- | --- |
//! | 0 | `PrevPart` | | 10 | `Record` |
//! | 1 | `NextPart` | | 11 | `Stop` |
//! | 2 | `PlayStop` | | 12 | `CountIn` |
//! | 3 | `Hold` | | 13 | `PrevTrack` |
//! | 4 | `LiveRecord` | | 14 | `NextTrack` |
//! | 5 | `Click` | | 15 | `ArmSelected` |
//! | 6 | `Undo` | | 16 | `Rewind` |
//! | 7 | `Marker` | | 17 | `Forward` |
//! | 8 | `Loop` | | 18 | `PrevSong` (setlist) |
//! | 9 | `Panic` | | 19 | `NextSong` (setlist) |
//!
//! In Live the marker (PC 7, nanoKONTROL2 MARKER SET) drops a good-moment
//! marker (`GoodMarker`).
//!
//! Expression pedals: CC 27 `MasterVolume`, CC 28 `ClickVolume` (channel
//! 1, value 0..1, a fader curve: [`fader_db`]).
//!
//! **AKAI MPK mini 3** (port name contains `MPK mini`): role 0. Keys,
//! joystick (pitch bend, CC 1) and knobs CC 70..77 (the instruments' own
//! K1..K8, written as automation while AutoWrite is on) go to the armed or
//! selected instrument. In Live, with "MPK pads choose parts" on, pads 1 to
//! 8 (channel 10, notes 36..43) choose the parts (`GoPart`) and bank B
//! pads 1 to 3 (notes 44..46) are the previous song, the next song and a
//! good-moment marker ([`mpk_live_pad`]).
//!
//! # Learn
//!
//! [`Controllers::learn`] with an action makes the next CC, Program Change
//! or note-on from any port bind to it, for that port only. Learned
//! bindings are saved to `<config>/controllers.json` (`$NIRUDAW_CONFIG`
//! or `~/.config/nirudaw`) and win over the defaults.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// What a controller can do in NIRUDAW.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Play,
    Stop,
    PlayStop,
    Record,
    Rewind,
    Forward,
    Loop,
    Click,
    CountIn,
    Panic,
    PrevPart,
    NextPart,
    Hold,
    LiveRecord,
    Undo,
    Marker,
    PrevTrack,
    NextTrack,
    /// Arm (or disarm) the selected track.
    ArmSelected,
    /// REAPER's Shift+E: keep the take, record again on top.
    RecordKeep,
    /// Input monitoring, mute, solo of the selected track.
    MonitorSelected,
    MuteSelected,
    SoloSelected,
    /// The previous or next take of the clip under the play position on
    /// the selected track.
    PrevTake,
    NextTake,
    /// Live: go to part n (0-based).
    GoPart(usize),
    /// A good-moment marker (also in a running Live take).
    GoodMarker,
    /// The setlist's next or previous song.
    NextSong,
    PrevSong,
    // 1.5.0 recmode
    /// The record mode: FROM CURSOR, PUNCH RANGE, PUNCH CLIP, round.
    RecMode,
    /// Play the punch pass without recording.
    Rehearse,
    /// The punch range's in or out at the play position (PUNCH RANGE).
    PunchIn,
    PunchOut,
    /// The punch range off (back to FROM CURSOR).
    PunchClear,
    /// A key of the window (an id of `ui::keymap::ACTIONS`): the engine
    /// passes it to the window, which does what the key does.
    Key(String),
    /// The n-th track (0-based in the project's order, busses included).
    TrackVolume(usize),
    TrackPan(usize),
    TrackMute(usize),
    TrackSolo(usize),
    TrackArm(usize),
    MasterVolume,
    ClickVolume,
    /// A plugin parameter (slot id, parameter key).
    Param {
        slot: u32,
        param: String,
    },
}

impl Action {
    /// Whether the action follows a value (faders, knobs, pedals,
    /// parameters) rather than presses.
    pub fn continuous(&self) -> bool {
        matches!(
            self,
            Action::TrackVolume(_)
                | Action::TrackPan(_)
                | Action::MasterVolume
                | Action::ClickVolume
                | Action::Param { .. }
        )
    }

    /// The action from its JSON text (`"play"`, `{"track_volume":3}`,
    /// `{"param":{"slot":12,"param":"drive"}}`) or from the short form
    /// `track_volume:3` / `param:12:drive` (what `Request::Learn` carries).
    pub fn parse(s: &str) -> Option<Action> {
        let s = s.trim();
        if let Ok(a) = serde_json::from_str::<Action>(s) {
            return Some(a);
        }
        if let Ok(a) = serde_json::from_value::<Action>(serde_json::Value::String(s.into())) {
            return Some(a);
        }
        if let Some(id) = s.strip_prefix("key:") {
            return (!id.is_empty()).then(|| Action::Key(id.to_string()));
        }
        let mut it = s.splitn(3, ':');
        let name = it.next()?;
        let a = it.next()?;
        if name == "param" {
            let slot = a.parse().ok()?;
            let param = it.next()?.to_string();
            return Some(Action::Param { slot, param });
        }
        let n: usize = a.parse().ok()?;
        Some(match name {
            "track_volume" => Action::TrackVolume(n),
            "track_pan" => Action::TrackPan(n),
            "track_mute" => Action::TrackMute(n),
            "track_solo" => Action::TrackSolo(n),
            "track_arm" => Action::TrackArm(n),
            "go_part" => Action::GoPart(n),
            _ => return None,
        })
    }

    /// The short form `parse` reads (`play`, `track_volume:3`,
    /// `param:12:drive`).
    pub fn name(&self) -> String {
        match self {
            Action::TrackVolume(n) => format!("track_volume:{n}"),
            Action::TrackPan(n) => format!("track_pan:{n}"),
            Action::TrackMute(n) => format!("track_mute:{n}"),
            Action::TrackSolo(n) => format!("track_solo:{n}"),
            Action::TrackArm(n) => format!("track_arm:{n}"),
            Action::GoPart(n) => format!("go_part:{n}"),
            Action::Key(id) => format!("key:{id}"),
            Action::Param { slot, param } => format!("param:{slot}:{param}"),
            other => match serde_json::to_value(other) {
                Ok(serde_json::Value::String(s)) => s,
                _ => String::new(),
            },
        }
    }
}

/// A controller message that means an action: `value` 0..1 for
/// continuous controls (faders, pedals), `press` for buttons (true on the
/// press; buttons in toggle mode count every change as a press).
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub action: Action,
    pub value: f32,
    pub press: bool,
}

/// A 0 that follows a 127 on the same button within this many
/// milliseconds is a momentary button's release (ignored).
pub const RELEASE_MS: u64 = 150;

/// The CC value (0..127, as `value * 127`) where a fader is at unity
/// (0 dB): 100, about 0.787 of the travel.
pub const FADER_UNITY: f32 = 100.0 / 127.0;

/// The top of a fader: +6 dB.
pub const FADER_MAX_DB: f32 = 6.0;

/// The fader curve for controller faders and pedals: `v` 0..1 (a `Hit`'s
/// value) to dB. `dB = 60 * log10(v / FADER_UNITY)` (a cubic gain law,
/// `gain = (v / unity)^3`), capped at +6 dB: unity at CC 100 (0.787),
/// -6 dB near CC 79, -20 dB near CC 46, +6 dB at the top. `v <= 0` gives
/// -144 dB (the model's silence, `db_to_gain` makes it 0).
pub fn fader_db(v: f32) -> f32 {
    if v <= 0.0 {
        return -144.0;
    }
    (60.0 * (v / FADER_UNITY).log10()).clamp(-144.0, FADER_MAX_DB)
}

/// The inverse of [`fader_db`] (for soft takeover and drawing): dB to a
/// fader position 0..1.
pub fn fader_pos(db: f32) -> f32 {
    if db <= -144.0 {
        return 0.0;
    }
    (FADER_UNITY * 10f32.powf(db.min(FADER_MAX_DB) / 60.0)).clamp(0.0, 1.0)
}

/// A knob's value (0..1) as a pan -1..1 with CC 64 exactly centre.
pub fn knob_pan(v: f32) -> f32 {
    let cc = (v * 127.0).round();
    ((cc - 64.0) / 63.0).clamp(-1.0, 1.0)
}

/// What a learned binding listens to (`ch` 0..15).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Cc { ch: u8, cc: u8 },
    Program { ch: u8, program: u8 },
    Note { ch: u8, key: u8 },
}

/// A learned binding: a control on one port that means `action`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// The port's name as the MIDI reader reports it.
    pub port: String,
    pub source: Source,
    pub action: Action,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    bindings: Vec<Binding>,
}

/// The configuration folder: `$NIRUDAW_CONFIG` or `~/.config/nirudaw`.
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("NIRUDAW_CONFIG").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/nirudaw")
}

/// The maps in use: the defaults plus what was learned
/// (`~/.config/nirudaw/controllers.json`).
pub struct Controllers {
    path: PathBuf,
    bindings: Vec<Binding>,
    learning: Option<Action>,
    learned: Option<Binding>,
    /// (port, channel, cc) -> (last value, when, ms).
    last: HashMap<(String, u8, u8), (u8, u64)>,
    epoch: Instant,
    /// The last error saving the bindings (after a learn).
    pub error: Option<String>,
    /// The Live view is shown: the FCB1010 steps the parts
    /// ([`fcb_program`]), else it records as in REAPER ([`fcb_studio`]);
    /// with `pads_live` the MPK mini's pads choose the parts.
    pub live: bool,
    pub pads_live: bool,
    /// The NIRUNANOK2 service's port is there: the nanoKONTROL2 is read
    /// from it only (the service passes it on while NIRUDAW has the
    /// focus), never from the raw port as well.
    pub nano_service: bool,
}

fn is_nano(port: &str) -> bool {
    port.to_ascii_lowercase().contains("nanokontrol2")
}

/// The NIRUNANOK2 service's port ("NIRUX nanoKONTROL2").
pub fn is_nirux_nano(port: &str) -> bool {
    port.to_ascii_lowercase().contains("nirux nanokontrol2")
}

fn is_mpk(port: &str) -> bool {
    port.to_ascii_lowercase().contains("mpk mini")
}

/// The nanoKONTROL2 factory scene: CC to action.
fn nano(cc: u8) -> Option<Action> {
    let i = (cc & 7) as usize;
    Some(match cc {
        0..=7 => Action::TrackVolume(i),
        16..=23 => Action::TrackPan(i),
        32..=39 => Action::TrackSolo(i),
        48..=55 => Action::TrackMute(i),
        64..=71 => Action::TrackArm(i),
        41 => Action::Play,
        42 => Action::Stop,
        43 => Action::Rewind,
        44 => Action::Forward,
        45 => Action::Record,
        46 => Action::Loop,
        58 => Action::PrevTrack,
        59 => Action::NextTrack,
        60 => Action::Marker,
        61 => Action::PrevPart,
        62 => Action::NextPart,
        _ => return None,
    })
}

/// The FCB1010's Program Changes (channel 1) to actions while recording
/// and mixing: the same as reaper-suite's FCB1010 layout in REAPER, so the
/// pedal does the same in both. Bank 0 "Record": 1 throw the take away and
/// record again (E), 2 stop and keep (Alt+E), 3 keep and record again
/// (Shift+E), 4 play/stop, 5 undo, 6 click, 7 count-in, 8 back a bar, 9
/// loop, 10 marker. Bank 1 "Tracks": 11 previous track, 12 next track, 13
/// arm, 14 input monitoring, 15 mute, 16 solo, 17 previous take, 18 next
/// take, 19 nothing (REAPER: send to MASTERLAB), 20 panic.
pub fn fcb_studio(pc: u8) -> Option<Action> {
    Some(match pc {
        0 => Action::Record,
        1 => Action::Stop,
        2 => Action::RecordKeep,
        3 => Action::PlayStop,
        4 => Action::Undo,
        5 => Action::Click,
        6 => Action::CountIn,
        7 => Action::Rewind,
        8 => Action::Loop,
        9 => Action::Marker,
        10 => Action::PrevTrack,
        11 => Action::NextTrack,
        12 => Action::ArmSelected,
        13 => Action::MonitorSelected,
        14 => Action::MuteSelected,
        15 => Action::SoloSelected,
        16 => Action::PrevTake,
        17 => Action::NextTake,
        19 => Action::Panic,
        _ => return None,
    })
}

/// The FCB1010's Program Changes (channel 1) in the Live view.
pub fn fcb_program(pc: u8) -> Option<Action> {
    Some(match pc {
        0 => Action::PrevPart,
        1 => Action::NextPart,
        2 => Action::PlayStop,
        3 => Action::Hold,
        4 => Action::LiveRecord,
        5 => Action::Click,
        6 => Action::Undo,
        7 => Action::Marker,
        8 => Action::Loop,
        9 => Action::Panic,
        10 => Action::Record,
        11 => Action::Stop,
        12 => Action::CountIn,
        13 => Action::PrevTrack,
        14 => Action::NextTrack,
        15 => Action::ArmSelected,
        16 => Action::Rewind,
        17 => Action::Forward,
        18 => Action::PrevSong,
        19 => Action::NextSong,
        _ => return None,
    })
}

/// The MPK mini's pads in Live with "MPK pads choose parts" on: bank A
/// (notes 36 to 43) the parts, bank B pads 1 to 3 (44 to 46) the
/// previous song, the next song and a good-moment marker.
pub fn mpk_live_pad(key: u8) -> Option<Action> {
    Some(match key {
        36..=43 => Action::GoPart((key - 36) as usize),
        44 => Action::PrevSong,
        45 => Action::NextSong,
        46 => Action::GoodMarker,
        _ => return None,
    })
}

/// How a button's CC values count as presses.
#[derive(Clone, Copy, PartialEq)]
enum Buttons {
    /// Every change is a press, except a quick 0 after a 127.
    Toggle,
    /// Only a value > 0 is a press.
    Momentary,
}

impl Controllers {
    /// The defaults and the bindings learned before.
    pub fn load() -> Controllers {
        Controllers::with_path(&config_dir().join("controllers.json"))
    }

    /// The defaults and the bindings stored in `path` (missing or broken:
    /// none learned).
    pub fn with_path(path: &Path) -> Controllers {
        let file: File = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Controllers {
            path: path.to_path_buf(),
            bindings: file.bindings,
            learning: None,
            learned: None,
            last: HashMap::new(),
            epoch: Instant::now(),
            error: None,
            live: false,
            pads_live: false,
            nano_service: false,
        }
    }

    /// 0: the port plays the input track (keyboards, the MPK); 1: the
    /// port is a control surface only (nanoKONTROL2, its NIRUNANOK2
    /// port).
    pub fn port_role(&self, port_name: &str) -> u8 {
        if is_nano(port_name) {
            1
        } else {
            0
        }
    }

    /// What a message from `port_name` means (None: nothing; while
    /// learning, the message is bound and None comes back).
    pub fn handle(&mut self, port_name: &str, data: [u8; 3]) -> Option<Hit> {
        let now = self.epoch.elapsed().as_millis() as u64;
        self.handle_at(port_name, data, now)
    }

    /// `handle` with the time given (milliseconds on any steady clock;
    /// for tests).
    pub fn handle_at(&mut self, port: &str, data: [u8; 3], now_ms: u64) -> Option<Hit> {
        let status = data[0] & 0xF0;
        let ch = data[0] & 0x0F;
        let (d1, d2) = (data[1] & 0x7F, data[2] & 0x7F);
        // The raw nanoKONTROL2 port while NIRUNANOK2 runs: the service
        // owns it and sends on its own port what is meant for NIRUDAW.
        if self.nano_service && is_nano(port) && !is_nirux_nano(port) {
            return None;
        }
        let source = match status {
            0xB0 => Source::Cc { ch, cc: d1 },
            0xC0 => Source::Program { ch, program: d1 },
            0x90 if d2 > 0 => Source::Note { ch, key: d1 },
            _ => return None,
        };
        // Track button changes first: a release is never learned or used.
        let mut release = false;
        let mut changed = true;
        if let Source::Cc { cc, .. } = source {
            let key = (port.to_string(), ch, cc);
            let prev = self.last.insert(key, (d2, now_ms));
            if let Some((v, t)) = prev {
                changed = v != d2;
                release = d2 == 0 && v == 127 && now_ms.saturating_sub(t) <= RELEASE_MS;
            }
        }
        if let Some(action) = self.learning.take() {
            if release {
                self.learning = Some(action);
                return None;
            }
            let b = Binding {
                port: port.to_string(),
                source,
                action,
            };
            self.bindings
                .retain(|x| !(x.port == b.port && x.source == b.source));
            self.bindings.push(b.clone());
            self.learned = Some(b);
            self.error = self.save().err();
            return None;
        }
        // Learned bindings win.
        if let Some(b) = self
            .bindings
            .iter()
            .find(|b| b.port == port && b.source == source)
        {
            let action = b.action.clone();
            return hit(action, source, d2, release, changed, Buttons::Toggle);
        }
        // Defaults.
        match source {
            Source::Cc { ch, cc } if is_nano(port) && (ch == 0 || ch == 15) => {
                let buttons = if ch == 15 {
                    Buttons::Momentary
                } else {
                    Buttons::Toggle
                };
                hit(nano(cc)?, source, d2, release, changed, buttons)
            }
            // The MPK mini's pads (channel 10, the factory notes 36 to 43)
            // choose parts 1 to 8 in the Live view when set so.
            Source::Note { ch: 9, key } if self.live && self.pads_live && is_mpk(port) => {
                if let Some(action) = mpk_live_pad(key) {
                    hit(action, source, d2, false, true, Buttons::Toggle)
                } else {
                    None
                }
            }
            Source::Program { ch: 0, program } if !is_mpk(port) => hit(
                if self.live {
                    fcb_program(program)?
                } else {
                    fcb_studio(program)?
                },
                source,
                d2,
                false,
                true,
                Buttons::Toggle,
            ),
            Source::Cc { ch: 0, cc } if !is_mpk(port) && !is_nano(port) => {
                let action = match cc {
                    27 => Action::MasterVolume,
                    28 => Action::ClickVolume,
                    _ => return None,
                };
                hit(action, source, d2, release, changed, Buttons::Toggle)
            }
            _ => None,
        }
    }

    /// Wait for the next control moved and bind it to `action` (None:
    /// stop waiting).
    pub fn learn(&mut self, action: Option<Action>) {
        self.learning = action;
    }

    pub fn learning(&self) -> Option<&Action> {
        self.learning.as_ref()
    }

    /// The binding the last learn made (once; for the status line).
    pub fn take_learned(&mut self) -> Option<Binding> {
        self.learned.take()
    }

    /// The learned bindings.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// Remove learned binding `index` and save. Returns it.
    pub fn remove(&mut self, index: usize) -> Option<Binding> {
        if index >= self.bindings.len() {
            return None;
        }
        let b = self.bindings.remove(index);
        self.error = self.save().err();
        Some(b)
    }

    /// Remove every learned binding of `action` (the defaults come back)
    /// and save. Returns how many went.
    pub fn forget(&mut self, action: &Action) -> usize {
        let n = self.bindings.len();
        self.bindings.retain(|b| &b.action != action);
        let gone = n - self.bindings.len();
        if gone > 0 {
            self.error = self.save().err();
        }
        gone
    }

    /// Remove every learned binding and save.
    pub fn clear(&mut self) {
        self.bindings.clear();
        self.error = self.save().err();
    }

    /// Write the learned bindings (atomic: a temporary file, then rename).
    pub fn save(&self) -> Result<(), String> {
        let file = File {
            bindings: self.bindings.clone(),
        };
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// What a learned binding listens to, for people: "nanoKONTROL2: CC 41",
/// "UM-ONE: program 3", "MPK mini 3: note C3 (ch 10)".
pub fn source_label(b: &Binding) -> String {
    let port = b
        .port
        .split(':')
        .next()
        .unwrap_or(&b.port)
        .trim()
        .to_string();
    let what = match b.source {
        Source::Cc { ch, cc } => format!("CC {cc} (ch {})", ch + 1),
        Source::Program { ch, program } => format!("program {program} (ch {})", ch + 1),
        Source::Note { ch, key } => format!("note {key} (ch {})", ch + 1),
    };
    format!("{port}: {what}")
}

/// What the controllers do for `action` without learning (for Settings):
/// "nanoKONTROL2 REC, FCB1010 switch 1".
pub fn default_label(action: &Action) -> String {
    let mut v = Vec::new();
    let nano = [
        (41, "PLAY"),
        (42, "STOP"),
        (43, "<<"),
        (44, ">>"),
        (45, "REC"),
        (46, "CYCLE"),
        (58, "TRACK <"),
        (59, "TRACK >"),
        (60, "MARKER SET"),
        (61, "MARKER <"),
        (62, "MARKER >"),
    ];
    for (cc, name) in nano {
        if nano_action(cc).as_ref() == Some(action) {
            v.push(format!("nanoKONTROL2 {name}"));
        }
    }
    for pc in 0..20u8 {
        if fcb_studio(pc).as_ref() == Some(action) {
            v.push(format!("FCB1010 PC {pc}"));
        }
        if fcb_program(pc).as_ref() == Some(action) {
            v.push(format!("FCB1010 PC {pc} (Live)"));
        }
    }
    match action {
        Action::MasterVolume => v.push("FCB1010 pedal A (CC 27)".into()),
        Action::ClickVolume => v.push("FCB1010 pedal B (CC 28)".into()),
        Action::GoPart(i) => v.push(format!("MPK pad {} (Live)", i + 1)),
        Action::PrevSong => v.push("MPK bank B pad 1 (Live)".into()),
        Action::NextSong => v.push("MPK bank B pad 2 (Live)".into()),
        Action::GoodMarker => v.push("MPK bank B pad 3 (Live)".into()),
        _ => {}
    }
    v.join(", ")
}

fn nano_action(cc: u8) -> Option<Action> {
    nano(cc)
}

/// The hit a message makes for `action`.
fn hit(
    action: Action,
    source: Source,
    v: u8,
    release: bool,
    changed: bool,
    buttons: Buttons,
) -> Option<Hit> {
    let value = v as f32 / 127.0;
    if action.continuous() {
        return Some(Hit {
            action,
            value,
            press: false,
        });
    }
    let press = match source {
        Source::Program { .. } | Source::Note { .. } => true,
        Source::Cc { .. } => match buttons {
            Buttons::Momentary => v > 0,
            Buttons::Toggle => changed && !release,
        },
    };
    if !press {
        return None;
    }
    Some(Hit {
        action,
        value: 1.0,
        press: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NANO: &str = "nanoKONTROL2:nanoKONTROL2 _ CTRL 20:0";
    const NIRUX: &str = "NIRUX nanoKONTROL2";
    const FCB: &str = "UM-ONE:UM-ONE MIDI 1 24:0";
    const MPK: &str = "MPK mini 3:MPK mini 3 MIDI 1 28:0";

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirudaw-ctl-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        d.join("controllers.json")
    }

    fn ctl(name: &str) -> Controllers {
        Controllers::with_path(&tmp(name))
    }

    fn act(h: Option<Hit>) -> Option<Action> {
        h.map(|h| h.action)
    }

    #[test]
    fn roles() {
        let c = ctl("roles");
        assert_eq!(c.port_role(NANO), 1);
        assert_eq!(c.port_role(NIRUX), 1);
        assert_eq!(c.port_role(MPK), 0);
        assert_eq!(c.port_role(FCB), 0);
    }

    #[test]
    fn nano_faders_knobs_and_transport() {
        let mut c = ctl("nano");
        let h = c.handle_at(NANO, [0xB0, 3, 100], 0).unwrap();
        assert_eq!(h.action, Action::TrackVolume(3));
        assert!(!h.press);
        assert!((fader_db(h.value)).abs() < 1e-4);
        assert_eq!(
            act(c.handle_at(NANO, [0xB0, 21, 64], 0)),
            Some(Action::TrackPan(5))
        );
        assert_eq!(knob_pan(64.0 / 127.0), 0.0);
        assert_eq!(knob_pan(0.0), -1.0);
        assert_eq!(knob_pan(1.0), 1.0);
        let table = [
            (32, Action::TrackSolo(0)),
            (39, Action::TrackSolo(7)),
            (48, Action::TrackMute(0)),
            (55, Action::TrackMute(7)),
            (64, Action::TrackArm(0)),
            (71, Action::TrackArm(7)),
            (41, Action::Play),
            (42, Action::Stop),
            (43, Action::Rewind),
            (44, Action::Forward),
            (45, Action::Record),
            (46, Action::Loop),
            (58, Action::PrevTrack),
            (59, Action::NextTrack),
            (60, Action::Marker),
            (61, Action::PrevPart),
            (62, Action::NextPart),
        ];
        for (cc, a) in table {
            let h = c.handle_at(NANO, [0xB0, cc, 127], 0).unwrap();
            assert_eq!(h.action, a, "cc {cc}");
            assert!(h.press);
        }
        // Not in the map; other channels are not the factory scene.
        assert_eq!(c.handle_at(NANO, [0xB0, 10, 127], 0), None);
        assert_eq!(c.handle_at(NANO, [0xB3, 41, 127], 0), None);
        // Notes from the surface are nothing.
        assert_eq!(c.handle_at(NANO, [0x90, 60, 100], 0), None);
    }

    #[test]
    fn toggle_buttons_count_every_change() {
        let mut c = ctl("toggle");
        // Toggle mode: 127 (press), much later 0 (the next press).
        assert!(c.handle_at(NANO, [0xB0, 41, 127], 1000).is_some());
        assert!(c.handle_at(NANO, [0xB0, 41, 0], 2000).is_some());
        assert!(c.handle_at(NANO, [0xB0, 41, 127], 2500).is_some());
        // Momentary: 127 then a quick 0 is one press.
        assert!(c
            .handle_at(NANO, [0xB0, 41, 0], 2500 + RELEASE_MS)
            .is_none());
        // The same value again is no change.
        assert!(c.handle_at(NANO, [0xB0, 41, 0], 5000).is_none());
        // A 0 after a 127 on another CC does not count as its release.
        assert!(c.handle_at(NANO, [0xB0, 42, 127], 6000).is_some());
        assert!(c.handle_at(NANO, [0xB0, 41, 127], 6010).is_some());
        assert!(c.handle_at(NANO, [0xB0, 42, 0], 6020).is_none());
        assert!(c.handle_at(NANO, [0xB0, 41, 0], 6400).is_some());
    }

    #[test]
    fn nirunanok2_port_on_channel_16() {
        let mut c = ctl("nirux");
        let h = c.handle_at(NIRUX, [0xBF, 41, 127], 0).unwrap();
        assert_eq!(h.action, Action::Play);
        assert!(h.press);
        // The 0 is the release, even when held long.
        assert!(c.handle_at(NIRUX, [0xBF, 41, 0], 5000).is_none());
        assert!(c.handle_at(NIRUX, [0xBF, 41, 127], 6000).is_some());
        let h = c.handle_at(NIRUX, [0xBF, 7, 64], 0).unwrap();
        assert_eq!(h.action, Action::TrackVolume(7));
        assert!((h.value - 64.0 / 127.0).abs() < 1e-6);
    }

    #[test]
    fn the_fcb1010_records_as_in_reaper_outside_live() {
        let mut c = ctl("fcb-studio");
        // reaper-suite's bank 0: E, Alt+E, Shift+E, play, undo ...
        for (pc, a) in [
            (0, Action::Record),
            (1, Action::Stop),
            (2, Action::RecordKeep),
            (3, Action::PlayStop),
            (4, Action::Undo),
            (12, Action::ArmSelected),
            (16, Action::PrevTake),
            (19, Action::Panic),
        ] {
            assert_eq!(act(c.handle_at(FCB, [0xC0, pc, 0], 0)), Some(a), "{pc}");
        }
        assert_eq!(c.handle_at(FCB, [0xC0, 18, 0], 0), None);
        c.live = true;
        assert_eq!(
            act(c.handle_at(FCB, [0xC0, 0, 0], 0)),
            Some(Action::PrevPart)
        );
    }

    #[test]
    fn mpk_pads_choose_parts_in_live_when_set() {
        let mut c = ctl("pads");
        assert_eq!(c.handle_at(MPK, [0x99, 37, 100], 0), None);
        c.live = true;
        c.pads_live = true;
        assert_eq!(
            act(c.handle_at(MPK, [0x99, 37, 100], 0)),
            Some(Action::GoPart(1))
        );
        // Bank B: previous song, next song, a good moment.
        for (key, a) in [
            (44, Action::PrevSong),
            (45, Action::NextSong),
            (46, Action::GoodMarker),
        ] {
            assert_eq!(act(c.handle_at(MPK, [0x99, key, 100], 0)), Some(a));
        }
        assert_eq!(c.handle_at(MPK, [0x99, 50, 100], 0), None);
        // A keyboard key on channel 1 still plays.
        assert_eq!(c.handle_at(MPK, [0x90, 37, 100], 0), None);
    }

    #[test]
    fn the_raw_nanokontrol2_is_quiet_while_nirunanok2_runs() {
        let mut c = ctl("svc");
        assert_eq!(
            act(c.handle_at(NANO, [0xB0, 41, 127], 0)),
            Some(Action::Play)
        );
        c.nano_service = true;
        assert_eq!(c.handle_at(NANO, [0xB0, 41, 0], 400), None);
        assert_eq!(
            act(c.handle_at(NIRUX, [0xBF, 41, 127], 0)),
            Some(Action::Play)
        );
        assert_eq!(
            Action::parse("key:zoom_in"),
            Some(Action::Key("zoom_in".into()))
        );
        assert_eq!(Action::Key("fit".into()).name(), "key:fit");
    }

    #[test]
    fn fcb1010_programs_and_pedals() {
        let mut c = ctl("fcb");
        c.live = true;
        let table = [
            (0, Action::PrevPart),
            (1, Action::NextPart),
            (2, Action::PlayStop),
            (3, Action::Hold),
            (4, Action::LiveRecord),
            (5, Action::Click),
            (6, Action::Undo),
            (7, Action::Marker),
            (8, Action::Loop),
            (9, Action::Panic),
            (10, Action::Record),
            (11, Action::Stop),
            (12, Action::CountIn),
            (13, Action::PrevTrack),
            (14, Action::NextTrack),
            (15, Action::ArmSelected),
            (16, Action::Rewind),
            (17, Action::Forward),
        ];
        for (pc, a) in table {
            // The same program twice is two presses.
            for _ in 0..2 {
                let h = c.handle_at(FCB, [0xC0, pc, 0], 0).unwrap();
                assert_eq!(h.action, a);
                assert!(h.press);
            }
        }
        // PC 18 and 19: the setlist's songs.
        assert_eq!(
            c.handle_at(FCB, [0xC0, 18, 0], 0).unwrap().action,
            Action::PrevSong
        );
        assert_eq!(
            c.handle_at(FCB, [0xC0, 19, 0], 0).unwrap().action,
            Action::NextSong
        );
        assert_eq!(c.handle_at(FCB, [0xC0, 20, 0], 0), None);
        assert_eq!(c.handle_at(FCB, [0xC1, 2, 0], 0), None);
        let h = c.handle_at(FCB, [0xB0, 27, 127], 0).unwrap();
        assert_eq!(h.action, Action::MasterVolume);
        assert_eq!(h.value, 1.0);
        // Pedals send every value, also 0 right after 127.
        let h = c.handle_at(FCB, [0xB0, 27, 0], 10).unwrap();
        assert_eq!(h.value, 0.0);
        assert_eq!(
            act(c.handle_at(FCB, [0xB0, 28, 50], 0)),
            Some(Action::ClickVolume)
        );
    }

    #[test]
    fn the_mpk_plays() {
        let mut c = ctl("mpk");
        for d in [
            [0xB0, 70, 64],
            [0xC0, 2, 0],
            [0x99, 36, 100],
            [0x90, 60, 100],
            [0xB0, 27, 3],
        ] {
            assert_eq!(c.handle_at(MPK, d, 0), None);
        }
    }

    #[test]
    fn fader_curve() {
        assert_eq!(fader_db(0.0), -144.0);
        assert!(fader_db(FADER_UNITY).abs() < 1e-4);
        assert!((fader_db(1.0) - 6.0).abs() < 0.3);
        assert!(fader_db(0.5) < -10.0 && fader_db(0.5) > -14.0);
        for db in [-60.0, -20.0, -6.0, 0.0, 3.0] {
            assert!((fader_db(fader_pos(db)) - db).abs() < 1e-3, "{db}");
        }
        // Monotonic over the 128 steps.
        let mut prev = f32::NEG_INFINITY;
        for v in 0..128 {
            let d = fader_db(v as f32 / 127.0);
            assert!(d >= prev);
            prev = d;
        }
    }

    #[test]
    fn learn_binds_saves_and_wins() {
        let path = tmp("learn");
        let mut c = Controllers::with_path(&path);
        c.learn(Some(Action::Click));
        assert_eq!(c.learning(), Some(&Action::Click));
        // The next control moved (a nanoKONTROL2 play button) binds.
        assert_eq!(c.handle_at(NANO, [0xB0, 41, 127], 0), None);
        assert_eq!(c.learning(), None);
        let b = c.take_learned().unwrap();
        assert_eq!(b.port, NANO);
        assert_eq!(b.source, Source::Cc { ch: 0, cc: 41 });
        // Its release (toggle rule) is ignored, then it is Click, not Play.
        assert_eq!(c.handle_at(NANO, [0xB0, 41, 0], 50), None);
        assert_eq!(
            act(c.handle_at(NANO, [0xB0, 41, 127], 1000)),
            Some(Action::Click)
        );
        // Port specific: the NIRUNANOK2 port's play is still Play.
        assert_eq!(
            act(c.handle_at(NIRUX, [0xBF, 41, 127], 0)),
            Some(Action::Play)
        );
        // Saved and loaded again.
        assert!(c.error.is_none());
        let mut d = Controllers::with_path(&path);
        assert_eq!(d.bindings().len(), 1);
        assert_eq!(
            act(d.handle_at(NANO, [0xB0, 41, 127], 0)),
            Some(Action::Click)
        );
        // Remove it: the default comes back.
        assert_eq!(d.remove(0).unwrap().action, Action::Click);
        assert_eq!(
            act(d.handle_at(NANO, [0xB0, 41, 0], 1000)),
            Some(Action::Play)
        );
        assert_eq!(Controllers::with_path(&path).bindings().len(), 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn learn_notes_programs_and_parameters() {
        let path = tmp("learn2");
        let mut c = Controllers::with_path(&path);
        // A pad of the MPK as a button.
        c.learn(Some(Action::PlayStop));
        c.handle_at(MPK, [0x99, 40, 90], 0);
        assert_eq!(
            act(c.handle_at(MPK, [0x99, 40, 10], 10)),
            Some(Action::PlayStop)
        );
        // Note off and other pads are not it.
        assert_eq!(c.handle_at(MPK, [0x89, 40, 0], 20), None);
        assert_eq!(c.handle_at(MPK, [0x99, 40, 0], 20), None);
        assert_eq!(c.handle_at(MPK, [0x99, 41, 90], 20), None);
        // A knob to a plugin parameter.
        let p = Action::Param {
            slot: 12,
            param: "drive".into(),
        };
        c.learn(Some(p.clone()));
        c.handle_at(MPK, [0xB0, 70, 3], 0);
        let h = c.handle_at(MPK, [0xB0, 70, 127], 5).unwrap();
        assert_eq!(h.action, p);
        assert_eq!(h.value, 1.0);
        let h = c.handle_at(MPK, [0xB0, 70, 0], 6).unwrap();
        assert_eq!(h.value, 0.0);
        // A program change overrides the FCB default on that port only.
        c.learn(Some(Action::Undo));
        c.handle_at(FCB, [0xC0, 2, 0], 0);
        assert_eq!(act(c.handle_at(FCB, [0xC0, 2, 0], 0)), Some(Action::Undo));
        assert_eq!(
            act(c.handle_at("other", [0xC0, 2, 0], 0)),
            Some(Action::RecordKeep)
        );
        // Learning again on the same control replaces it.
        c.learn(Some(Action::Panic));
        c.handle_at(FCB, [0xC0, 2, 0], 0);
        assert_eq!(c.bindings().len(), 3);
        assert_eq!(c.forget(&Action::Panic), 1);
        assert_eq!(
            act(c.handle_at(FCB, [0xC0, 2, 0], 0)),
            Some(Action::RecordKeep)
        );
        // Cancel.
        c.learn(Some(Action::Stop));
        c.learn(None);
        assert_eq!(
            act(c.handle_at(FCB, [0xC0, 2, 0], 0)),
            Some(Action::RecordKeep)
        );
        c.clear();
        assert!(c.bindings().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn actions_by_name() {
        for a in [
            Action::Play,
            Action::LiveRecord,
            Action::TrackVolume(3),
            Action::TrackArm(0),
            Action::MasterVolume,
            Action::Param {
                slot: 9,
                param: "mix".into(),
            },
        ] {
            assert_eq!(Action::parse(&a.name()), Some(a.clone()), "{}", a.name());
            let json = serde_json::to_string(&a).unwrap();
            assert_eq!(Action::parse(&json), Some(a));
        }
        assert_eq!(Action::parse("nope"), None);
        assert_eq!(Action::parse("track_volume:x"), None);
    }

    #[test]
    fn a_broken_file_means_no_bindings() {
        let path = tmp("broken");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{nope").unwrap();
        assert!(Controllers::with_path(&path).bindings().is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
