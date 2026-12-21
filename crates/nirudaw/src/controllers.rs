//! Controller maps (AKAI MPK mini 3, KORG nanoKONTROL2, Behringer FCB1010)
//! and MIDI learn (docs/NIRUDAW-DESIGN.md, 6). (Owner: the offline work.)
use serde::{Deserialize, Serialize};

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

/// A controller message that means an action: `value` 0..1 for
/// continuous controls (faders, pedals), `press` for buttons (true on the
/// press; buttons in toggle mode count every change as a press).
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub action: Action,
    pub value: f32,
    pub press: bool,
}

/// The maps in use: the defaults plus what was learned
/// (`~/.config/nirudaw/controllers.json`).
pub struct Controllers {}

impl Controllers {
    pub fn load() -> Controllers {
        unimplemented!("Controllers::load")
    }

    /// 0: the port plays the input track (keyboards, the MPK); 1: the
    /// port is a control surface only (nanoKONTROL2, its NIRUNANOK2
    /// port).
    pub fn port_role(&self, _port_name: &str) -> u8 {
        unimplemented!("Controllers::port_role")
    }

    /// What a message from `port_name` means (None: nothing; while
    /// learning, the message is bound and None comes back).
    pub fn handle(&mut self, _port_name: &str, _data: [u8; 3]) -> Option<Hit> {
        unimplemented!("Controllers::handle")
    }

    /// Wait for the next control moved and bind it to `action` (None:
    /// stop waiting).
    pub fn learn(&mut self, _action: Option<Action>) {
        unimplemented!("Controllers::learn")
    }

    pub fn learning(&self) -> Option<&Action> {
        unimplemented!("Controllers::learning")
    }

    pub fn save(&self) -> Result<(), String> {
        unimplemented!("Controllers::save")
    }
}
