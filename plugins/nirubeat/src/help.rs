//! Hover help for the controls NIRUBEAT draws itself (`Plugin::display_help`):
//! the grid, the voice column, the voice panel, the pattern tools, the VIEW
//! buttons, the mixer strips and the song view. One short line each, under
//! 40 characters, in plain English. The kit shows it in the LCD when the
//! mouse rests on the control.
use crate::display::{self, *};
use crate::library;
use crate::params::*;
use crate::seq::{self, MAX_STEPS, RES_NAMES};
use crate::views::{self, Item};
use niruaudio::gui::canvas::R;
use niruaudio::shared::Shared;

/// One line per voice type, in the order of `TYPES`.
pub const TYPE_HELP: [&[&str]; VOICES] = [
    &[
        "Boom: a long, deep sub kick",
        "Punch: short, saturated and hard",
        "Thud: felt beater, dull and round",
        "Tape: round kick, worn tape top",
        "Steel: huge kick, clipped, plate clang",
        "Rumble: distorted, a dark rumble tail",
        "Doom: huge natural kick, sub and room",
        "Layer: 80s machine kick, sub boom",
    ],
    &[
        "Taiko: big drum with skin modes",
        "Timpani: a tuned kettle drum",
        "Earth: deep drum, long sub rumble",
        "Odaiko: great drum, the hall blooms",
        "Thunder: far thunder rolling past",
        "Ensemble: three taiko played as one",
        "Cassa: orchestral bass drum, huge",
        "Kettle: concert timpani, Tune: note",
    ],
    &[
        "Natural: two-tone body and wires",
        "Gated: eighties burst, gate shut",
        "Machine: cold drum machine snare",
        "Plate: gated snare in a bright plate",
        "Dusty: a worn snare with crackle",
        "Foundry: steel sheet snare, driven",
        "Gothic: huge gated goth snare",
        "Doom: big wet snare, long hall",
        "Cannon: huge layered gated snare",
    ],
    &[
        "Clap: four hand claps and a tail",
        "Whip: a crack and a falling swish",
        "Crack: wood or bone struck hard",
        "Steam: a valve hissing, rising",
        "Slam: a steel door slammed, driven",
    ],
    TOM_HELP,
    TOM_HELP,
    &[
        "Bass: open stroke, hand thump",
        "Slap: rim slap, high and short",
        "Bendir: stroke with buzzing wires",
        "Bodhran: goatskin, the tone bends up",
    ],
    HAT_HELP,
    HAT_HELP,
    &[
        "Anvil: struck anvil, beating pairs",
        "Pipe: a hollow metal pipe",
        "Sheet: a thunder sheet, shaken",
        "Stone: slate struck with stone",
        "Scrape: metal dragged on metal",
        "Hammer: sledgehammer on a girder",
    ],
    &[
        "Chain: clinking chain links",
        "Bones: dry wooden clacks",
        "Shaker: noise grains, shaken",
        "Antler: bone rattles in bursts",
        "Brush: wire brushes swirled",
        "Heavy: heavy chain dropped on steel",
    ],
    &[
        "Gong: tam-tam, the swell blooms",
        "Bell: a church bell",
        "Bowl: singing bowl, rubbed swell",
        "Roll: soft mallets rolled on a gong",
        "Temple: a bronze temple bowl",
        "Crash: crash cymbal, Swell: mallets",
        "Impact: cinematic boom and metal",
    ],
];

const TOM_HELP: &[&str] = &[
    "Analog: a swept sine tom",
    "Skin: membrane modes and a stick",
    "Log: a wooden log drum",
    "Synth: cold tom, long pitch fall",
    "Slit: a hollow wooden slit drum",
    "Huge: a big gated eighties tom",
    "Floor: deep floor tom, sub and room",
    "Kettle: a timpani, Tune sets the note",
];

const HAT_HELP: &[&str] = &[
    "Metal: six square oscillators",
    "Machine: a filtered noise hat",
    "Rust: ring-modulated, low and dirty",
    "Dust: worn, crushed, crackle",
    "Grit: ring-modulated and distorted",
];

const VIEW_HELP: [&str; views::VIEWS] = [
    "Grid: edit the steps of the pattern",
    "Mixer: levels, pans, mute and solo",
    "Song: chain patterns, export MIDI",
    "Patterns: load grooves, save yours",
];

const RES_HELP: [&str; 4] = [
    "Steps are sixteenth notes",
    "Steps are eighth notes",
    "Steps are sixteenth triplets",
    "Steps are thirty-second notes",
];

const TOOL_HELP: [&str; 3] = [
    "Right click sets accents",
    "Right click or wheel sets chance",
    "Right click sets flams and ratchets",
];

const OP_HELP: [&str; 3] = [
    "Copy this pattern",
    "Paste the copied pattern here",
    "Clear every step of this pattern",
];

const SHIFT_HELP: [&str; 2] = [
    "Move every step one step earlier",
    "Move every step one step later",
];

/// The help line for the spot `x`, `y` (relative to `rect`) of display `id`.
pub fn help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let (ax, ay) = (rect.x + x, rect.y + y);
    let view = views::view(shared);
    let top_area = display::tile_rect(id).is_some() || views::overlay(id).is_some();
    if top_area {
        return if view == views::GRID_VIEW {
            grid_area(ax, ay, shared)
        } else {
            view_item(view, ax, ay, shared)
        };
    }
    match id {
        VIEW => Some(VIEW_HELP[views::view_at(x)].into()),
        STRIP => Some(
            match view {
                views::MIXER_VIEW => "How to route the extra outputs",
                views::SONG_VIEW => "Song mode follows the host's position",
                views::PATTERNS_VIEW => "Kits change sounds, patterns load here",
                _ => "The steps; the lit one is playing",
            }
            .into(),
        ),
        GRID => grid_area(ax, ay, shared),
        PANEL => panel(x, y, shared),
        TOOLS => tools(x, y),
        display::KIT_BTN => Some("Map a folder of WAVs to the voices".into()),
        display::SAMPLE_NAV => {
            let v = seq::selected_voice(shared);
            Some(match crate::variants::position(shared, v) {
                Some((_, n)) if n > 1 => format!("< >: the {n} samples of this kind"),
                Some(_) => "No other sample of this kind here".into(),
                None => "Steps through samples of one kind".into(),
            })
        }
        _ => None,
    }
}

/// The grid view's area: the voice column and the step rows.
fn grid_area(ax: f32, ay: f32, shared: &Shared) -> Option<String> {
    if COLUMN_R.contains(ax, ay) {
        let (x, y) = (ax - COLUMN_R.x, ay - COLUMN_R.y);
        let v = (y / ROW) as usize;
        if v >= VOICES {
            return None;
        }
        let m = mute_rect(R::new(0.0, 0.0, COLUMN_R.w, COLUMN_R.h), v);
        let t = if m.contains(x, y) {
            "Mute this voice"
        } else if x < 17.0 {
            "Lights on every hit of the voice"
        } else if x >= 118.0 {
            "*: solo, S: sample, a digit: output"
        } else if x >= 86.0 {
            "The voice's General MIDI key"
        } else {
            "Click: select and hear. Wheel: move"
        };
        return Some(t.into());
    }
    if GRID_R.contains(ax, ay) {
        let pat = pattern_shown(shared);
        let (len, _) = seq::header(shared, pat);
        let cols = columns(len);
        let (_, s) = cell_at(ax - GRID_R.x, ay - GRID_R.y, GRID_R, cols)?;
        let t = if s >= len.min(MAX_STEPS) {
            "Past the end: lengthen it with +"
        } else {
            match seq::tool(shared) {
                0 => "Click: on or off. Right: accent",
                1 => "Click: on or off. Right, wheel: chance",
                _ => "Click: on or off. Right: ratchet",
            }
        };
        return Some(t.into());
    }
    None
}

/// The voice panel (`x`, `y` relative to it).
fn panel(x: f32, y: f32, shared: &Shared) -> Option<String> {
    let v = seq::selected_voice(shared);
    let n = TYPES[v].len();
    if let Some(k) = (0..n).find(|&k| type_rect(k, n).contains(x, y)) {
        return Some(TYPE_HELP[v][k].into());
    }
    if PANEL_INFO.contains(x, y) {
        return Some("Synth or sample; its two MIDI keys".into());
    }
    if x < 124.0 && y < 27.0 {
        return Some("The voice the panel edits".into());
    }
    if let Some(i) = knob_at(x, y) {
        return Some(PARAMS[voice_param(v, PANEL_KNOBS[i])].help.into());
    }
    if let Some(k) = (0..OUTPUTS.len()).find(|&k| out_rect(k).contains(x, y)) {
        return Some(if k == 0 {
            "Main: the main mix and the room".into()
        } else {
            format!("Play on the {} output only", OUTPUTS[k])
        });
    }
    if y >= 136.0 && x < 76.0 {
        return Some("Where this voice plays".into());
    }
    if y >= 154.0 {
        return Some("How to route the extra outputs".into());
    }
    None
}

/// The pattern tools (`x`, `y` relative to them).
fn tools(x: f32, y: f32) -> Option<String> {
    if T_MINUS.contains(x, y) {
        return Some("Shorter pattern (Shift: by 4)".into());
    }
    if T_PLUS.contains(x, y) {
        return Some("Longer pattern (Shift: by 4)".into());
    }
    if y < 22.0 {
        return Some("Pattern and length (wheel: length)".into());
    }
    let find = |n: usize, f: fn(usize) -> R| (0..n).find(|&k| f(k).contains(x, y));
    if let Some(k) = find(RES_NAMES.len(), res_rect) {
        return Some(RES_HELP[k].into());
    }
    if let Some(k) = find(3, tool_rect) {
        return Some(TOOL_HELP[k].into());
    }
    if let Some(k) = find(3, op_rect) {
        return Some(OP_HELP[k].into());
    }
    find(2, shift_rect).map(|k| SHIFT_HELP[k].into())
}

/// An item of the mixer, the song or the patterns view (editor
/// coordinates).
fn view_item(view: usize, ax: f32, ay: f32, shared: &Shared) -> Option<String> {
    if let Some(Item::LibRow(r, i)) = views::item_at(view, ax, ay) {
        return row_help(i, ax - r.x, ay - r.y, shared);
    }
    if view == views::PATTERNS_VIEW && GRID_R.contains(ax, ay) && ay > GRID_R.y + 22.0 {
        // Between the rows: the list.
        return Some("Wheel: the next or the last page".into());
    }
    let it = views::item_at(view, ax, ay).or_else(|| {
        views::items(view).iter().copied().find(|it| {
            !matches!(it, Item::Panel(_) | Item::Text(..))
                && views::bounds(it).shrink(1.0).contains(ax, ay)
        })
    })?;
    item_help(&it, shared)
}

/// A row of the pattern list: what a click at `x`, `y` (relative to the
/// row) does.
pub fn row_help(i: usize, x: f32, y: f32, shared: &Shared) -> Option<String> {
    let src = views::lib_source(shared);
    let idx = views::lib_index(shared, i);
    let to = PATTERNS[pattern_shown(shared)];
    let t = library::with_set(src, idx, |set| match views::row_part(x, y) {
        views::RowPart::Letter(k) => match set.pats[k] {
            Some(d) => format!("Load {} ({} steps) into {to}", PATTERNS[k], d.len()),
            None => "This set has no such pattern".into(),
        },
        views::RowPart::LoadAll if !set.one => "Replace A to H with this set".into(),
        _ if set.one => "Click its letter to load it".into(),
        _ => "Click a letter to load one pattern".into(),
    });
    Some(t.unwrap_or_else(|| "An empty row of the list".into()))
}

pub fn item_help(it: &Item, shared: &Shared) -> Option<String> {
    let s: String = match *it {
        Item::Name(_, i) if i < VOICES => "The voice and its General MIDI key".into(),
        Item::Name(..) => "The main output of NIRUBEAT".into(),
        Item::Out(..) => "Output: click next, right click back".into(),
        Item::Knob { param, .. } => PARAMS[param].help.into(),
        Item::Fader(..) => "Level: drag, double click for 0 dB".into(),
        Item::Meter(_, slot) if slot == crate::SC_METER_MAIN => {
            "Peak level of the main output".into()
        }
        Item::Meter(..) => "Peak level of this voice".into(),
        Item::Level(..) => "The level in dB (drag the fader)".into(),
        Item::Mute(..) => PARAMS[voice_param(0, F_MUTE)].help.into(),
        Item::Solo(..) => PARAMS[solo_param(0)].help.into(),
        Item::SongMode(_) => "Play the chain instead of Pattern".into(),
        Item::LenMinus(_) => "Remove the last slot".into(),
        Item::LenPlus(_) => "Add a slot (the last one's pattern)".into(),
        Item::LenShow(_) => "The number of slots in the chain".into(),
        Item::Clear(_) => "Empty the chain".into(),
        Item::SongInfo(_) => "The slot that plays now".into(),
        Item::Slot(_, i) => {
            let len = seq::song_len(shared);
            if i < len {
                format!("Slot {}: click next, right click back", i + 1)
            } else if i == len {
                "Click to add a slot here".into()
            } else {
                "Unused: the chain ends before".into()
            }
        }
        Item::Export(_, 0) => format!(
            "Write pattern {} as a MIDI file",
            PATTERNS[shared.get(PATTERN) as usize % PATTERNS.len()]
        ),
        Item::Export(_, 1) => "Write every pattern as a MIDI file".into(),
        Item::Export(..) => "Write the song chain as a MIDI file".into(),
        Item::OpenFolder(_) => "Open the folder of MIDI files".into(),
        Item::LastPath(_) => "The last MIDI file written".into(),
        Item::Caption(_, "Main out") => "The level of the main output".into(),
        Item::Caption(_, "Chain length") => "The number of slots in the chain".into(),
        Item::Caption(_, "Chain (slots 1 to 32)") => "Each slot plays one pass of a pattern".into(),
        Item::Caption(_, "Load from") => "Where the patterns come from".into(),
        Item::Caption(_, "Save to My patterns") => "Files in your patterns folder".into(),
        Item::Caption(..) => "MIDI files go to ~/Music/NIRUBEAT".into(),
        Item::LibSource(_, 0) => "Patterns of the factory kits".into(),
        Item::LibSource(_, 1) => "Genre packs of eight grooves".into(),
        Item::LibSource(_, _) => "The patterns you saved".into(),
        Item::LibSave(_, 0) => {
            format!("Save pattern {} to a file", PATTERNS[pattern_shown(shared)])
        }
        Item::LibSave(..) => "Save A to H and the groove to a file".into(),
        Item::LibFolder(_) => "Open the folder of your patterns".into(),
        Item::LibTitle(_) => "What the list shows".into(),
        Item::LibPrev(_) => "The page before".into(),
        Item::LibNext(_) => "The next page".into(),
        Item::LibPage(_) => "The page of the list".into(),
        Item::LibRow(r, i) => return row_help(i, r.w * 0.5, r.h * 0.5, shared),
        Item::Text(..) | Item::Panel(_) => return None,
    };
    Some(s)
}
