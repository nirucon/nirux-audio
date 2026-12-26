//! 1.6.5 io: a device's input and output channels as the musician knows
//! them: a name for each ("GUITAR DI", "MONITORS"), two neighbours
//! linked into a stereo pair (1+2, 3+4 ...), channels hidden from the
//! menus. Kept per device in devices.json (`Profiles::io`, keyed by the
//! device id), so a Focusrite and a Behringer each keep their own.
//!
//! The engine builds an [`IoView`] of the device in use (inputs from the
//! INPUT DEVICE when one is chosen) and sends it to the UI, which shows
//! it in Settings, I/O and in the track's IN menu. A track keeps its
//! channel numbers and, beside them, the name it was set to
//! (`Input::name`): opened on another device, it moves to the channel
//! with that name there ([`follow`]).
use serde::{Deserialize, Serialize};

fn is_false(b: &bool) -> bool {
    !*b
}

/// One channel's settings (all default: unnamed, shown, mono).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chan {
    /// The musician's name ("" is none: the port's own name, if it is a
    /// good one, else just the number).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Left out of the menus.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// This channel and the next are one stereo pair (set on the first,
    /// an odd channel: 1+2, 3+4 ...).
    #[serde(default, skip_serializing_if = "is_false")]
    pub stereo: bool,
}

impl Chan {
    pub fn is_default(&self) -> bool {
        *self == Chan::default()
    }
}

/// A device's channels (index 0 is channel 1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceIo {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Chan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<Chan>,
}

/// The longest name.
pub const NAME_MAX: usize = 24;

/// A change to one side of the device in use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum IoChange {
    /// A channel's name ("" back to none).
    Name { input: bool, ch: u16, name: String },
    /// Show or hide a channel (both of a pair).
    Hidden { input: bool, ch: u16, hidden: bool },
    /// Link a channel with its neighbour into a stereo pair, or unlink
    /// (either channel of the pair may be given).
    Stereo { input: bool, ch: u16, on: bool },
    /// Every channel of the side back to unnamed, shown and mono.
    Reset { input: bool },
}

impl IoChange {
    /// The change is to the inputs (else the outputs).
    pub fn input(&self) -> bool {
        match self {
            IoChange::Name { input, .. }
            | IoChange::Hidden { input, .. }
            | IoChange::Stereo { input, .. }
            | IoChange::Reset { input } => *input,
        }
    }
}

impl DeviceIo {
    pub fn is_default(&self) -> bool {
        self.inputs.iter().all(Chan::is_default) && self.outputs.iter().all(Chan::is_default)
    }

    pub fn side(&self, input: bool) -> &[Chan] {
        if input {
            &self.inputs
        } else {
            &self.outputs
        }
    }

    fn side_mut(&mut self, input: bool) -> &mut Vec<Chan> {
        if input {
            &mut self.inputs
        } else {
            &mut self.outputs
        }
    }

    /// Channel `ch`'s settings.
    pub fn chan(&self, input: bool, ch: usize) -> Chan {
        self.side(input).get(ch).cloned().unwrap_or_default()
    }

    /// Apply `c` on a side of `count` channels (a channel past the end
    /// is refused). Returns whether anything changed.
    pub fn apply(&mut self, c: &IoChange, count: usize) -> bool {
        let before = self.clone();
        let side = self.side_mut(c.input());
        let grow = |side: &mut Vec<Chan>, ch: usize| {
            if side.len() <= ch {
                side.resize(ch + 1, Chan::default());
            }
        };
        match c {
            IoChange::Name { ch, name, .. } if (*ch as usize) < count => {
                let ch = *ch as usize;
                grow(side, ch);
                side[ch].name = clean_name(name);
            }
            IoChange::Hidden { ch, hidden, .. } if (*ch as usize) < count => {
                let first = pair_start(side, *ch as usize);
                let last = if side.get(first).is_some_and(|c| c.stereo) {
                    first + 1
                } else {
                    first
                };
                grow(side, last);
                for c in &mut side[first..=last] {
                    c.hidden = *hidden;
                }
            }
            IoChange::Stereo { ch, on, .. } => {
                let first = (*ch as usize) & !1;
                if first + 1 < count {
                    grow(side, first + 1);
                    side[first].stereo = *on;
                    side[first + 1].stereo = false;
                    // A pair is shown or hidden as one.
                    if *on {
                        let h = side[first].hidden && side[first + 1].hidden;
                        side[first].hidden = h;
                        side[first + 1].hidden = h;
                    }
                }
            }
            IoChange::Reset { .. } => side.clear(),
            _ => {}
        }
        while side.last().is_some_and(Chan::is_default) {
            side.pop();
        }
        *self != before
    }
}

/// The first channel of the pair `ch` is in (itself when it is mono).
fn pair_start(side: &[Chan], ch: usize) -> usize {
    if ch % 2 == 1 && side.get(ch - 1).is_some_and(|c| c.stereo) {
        ch - 1
    } else {
        ch
    }
}

/// A name as kept: trimmed, one line, at most `NAME_MAX` characters.
pub fn clean_name(name: &str) -> String {
    let one: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    one.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(NAME_MAX)
        .collect()
}

/// A port's own name when it says something ("Mic 1", "Line 3", "SPDIF
/// L"); none for the numbers and speaker positions every card has
/// ("capture_1", "capture_FL", "playback_AUX3", "L").
pub fn port_name(port: &str) -> String {
    let short = port.rsplit_once(':').map(|(_, p)| p).unwrap_or(port);
    let bare = short
        .strip_prefix("capture_")
        .or_else(|| short.strip_prefix("playback_"))
        .or_else(|| short.strip_prefix("in_"))
        .or_else(|| short.strip_prefix("out_"))
        .unwrap_or(short);
    let up = bare.to_ascii_uppercase();
    let plain = up.chars().all(|c| c.is_ascii_digit())
        || [
            "FL", "FR", "FC", "LFE", "RL", "RR", "SL", "SR", "SIDE_L", "SIDE_R", "MONO", "L", "R",
            "LEFT", "RIGHT", "UNKNOWN",
        ]
        .contains(&up.as_str())
        || (up.starts_with("AUX") && up[3..].chars().all(|c| c.is_ascii_digit()));
    if plain || bare.is_empty() {
        String::new()
    } else {
        clean_name(&bare.replace('_', " "))
    }
}

/// The device in use as the UI shows it: where the inputs come from,
/// where the outputs go, and every channel of both.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IoView {
    /// The device the inputs come from (its full name; "" none).
    pub in_device: String,
    /// The device the outputs go to (its full name).
    pub out_device: String,
    /// The input ports (short names), one per input channel.
    pub in_ports: Vec<String>,
    pub out_ports: Vec<String>,
    /// Each input channel's settings (as many as `in_ports`).
    pub inputs: Vec<Chan>,
    pub outputs: Vec<Chan>,
}

/// One choice for a track's input (or an output pair): its channels,
/// the name and the label shown ("IN 1  GUITAR DI", "IN 3/4  SYNTH").
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub chans: Vec<u16>,
    pub name: String,
    pub label: String,
}

impl IoView {
    /// The view of the device in use: inputs `ins` of the input device
    /// (with that device's settings `in_io`), outputs `outs` with
    /// `out_io`.
    pub fn new(
        in_device: &str,
        ins: &[String],
        in_io: &DeviceIo,
        out_device: &str,
        outs: &[String],
        out_io: &DeviceIo,
    ) -> IoView {
        let fill = |ports: &[String], io: &DeviceIo, input: bool| -> Vec<Chan> {
            let mut v: Vec<Chan> = (0..ports.len()).map(|k| io.chan(input, k)).collect();
            // A pair needs both channels.
            if let Some(last) = v.last_mut() {
                if ports.len() % 2 == 1 {
                    last.stereo = false;
                }
            }
            for k in (1..v.len()).step_by(2) {
                v[k].stereo = false;
            }
            v
        };
        IoView {
            in_device: in_device.to_string(),
            out_device: out_device.to_string(),
            in_ports: ins.to_vec(),
            out_ports: outs.to_vec(),
            inputs: fill(ins, in_io, true),
            outputs: fill(outs, out_io, false),
        }
    }

    pub fn side(&self, input: bool) -> (&[String], &[Chan]) {
        if input {
            (&self.in_ports, &self.inputs)
        } else {
            (&self.out_ports, &self.outputs)
        }
    }

    pub fn count(&self, input: bool) -> usize {
        self.side(input).0.len()
    }

    /// Channel `ch`'s name: the musician's, else the port's own, else "".
    pub fn name(&self, input: bool, ch: usize) -> String {
        let (ports, chans) = self.side(input);
        match chans.get(ch) {
            Some(c) if !c.name.is_empty() => c.name.clone(),
            _ => ports.get(ch).map(|p| port_name(p)).unwrap_or_default(),
        }
    }

    /// Channel `ch` is the first of a stereo pair.
    pub fn stereo(&self, input: bool, ch: usize) -> bool {
        let (ports, chans) = self.side(input);
        ch + 1 < ports.len() && chans.get(ch).is_some_and(|c| c.stereo)
    }

    /// Channel `ch` is the second of a stereo pair.
    pub fn second(&self, input: bool, ch: usize) -> bool {
        ch % 2 == 1 && self.stereo(input, ch - 1)
    }

    pub fn hidden(&self, input: bool, ch: usize) -> bool {
        self.side(input).1.get(ch).is_some_and(|c| c.hidden)
    }

    /// The label for channels `chans`: "IN 1  GUITAR DI" (named), "IN 3/4"
    /// (not), "OUT 1/2  MONITORS". The name is the pair's when `chans` is
    /// a linked pair, the channel's when it is one channel.
    pub fn label(&self, input: bool, chans: &[u16]) -> String {
        let tag = if input { "IN" } else { "OUT" };
        let name = |a: usize| self.name(input, a);
        match chans {
            [] => format!("{tag} -"),
            [a] => with_name(format!("{tag} {}", a + 1), &name(*a as usize)),
            [a, b, ..] => {
                let n = if *b == *a + 1 && self.stereo(input, *a as usize) {
                    name(*a as usize)
                } else {
                    String::new()
                };
                with_name(format!("{tag} {}/{}", a + 1, b + 1), &n)
            }
        }
    }

    /// The choices for a track's input (or an output pair when
    /// `!input`): each shown mono channel and each shown stereo pair as
    /// one entry, in channel order; then the neighbours not linked as
    /// pairs (3/4 ...), so a stereo source still finds them. Hidden
    /// channels are left out.
    pub fn entries(&self, input: bool) -> Vec<Entry> {
        let n = self.count(input);
        let mut v = Vec::new();
        let mut ch = 0;
        while ch < n {
            if self.stereo(input, ch) {
                if !self.hidden(input, ch) {
                    let chans = vec![ch as u16, ch as u16 + 1];
                    v.push(Entry {
                        label: self.label(input, &chans),
                        name: self.name(input, ch),
                        chans,
                    });
                }
                ch += 2;
            } else {
                if !self.hidden(input, ch) {
                    let chans = vec![ch as u16];
                    v.push(Entry {
                        label: self.label(input, &chans),
                        name: self.name(input, ch),
                        chans,
                    });
                }
                ch += 1;
            }
        }
        let mut ch = 0;
        while ch + 1 < n {
            if !self.stereo(input, ch) && !self.hidden(input, ch) && !self.hidden(input, ch + 1) {
                let chans = vec![ch as u16, ch as u16 + 1];
                v.push(Entry {
                    label: self.label(input, &chans),
                    name: String::new(),
                    chans,
                });
            }
            ch += 2;
        }
        v
    }

    /// The channels named `name` here, as wide as `width` (1 mono, 2 a
    /// pair): a track set to "GUITAR DI" on one device finds it on
    /// another.
    pub fn find(&self, input: bool, name: &str, width: usize) -> Option<Vec<u16>> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        self.entries(input)
            .into_iter()
            .chain(self.hidden_entries(input))
            .find(|e| e.chans.len() == width && e.name.eq_ignore_ascii_case(name))
            .map(|e| e.chans)
    }

    /// The hidden channels' entries (a name still finds them).
    fn hidden_entries(&self, input: bool) -> Vec<Entry> {
        let n = self.count(input);
        let mut v = Vec::new();
        let mut ch = 0;
        while ch < n {
            let w = if self.stereo(input, ch) { 2 } else { 1 };
            if self.hidden(input, ch) {
                let chans: Vec<u16> = (ch..ch + w).map(|k| k as u16).collect();
                v.push(Entry {
                    label: self.label(input, &chans),
                    name: self.name(input, ch),
                    chans,
                });
            }
            ch += w;
        }
        v
    }
}

fn with_name(tag: String, name: &str) -> String {
    if name.is_empty() {
        tag
    } else {
        format!("{tag}  {name}")
    }
}

/// Where a track's input goes on the device in use: the channels with
/// its name, when they are not the ones it has (None: it stays).
pub fn follow(view: &IoView, input: &crate::model::Input) -> Option<Vec<u16>> {
    let name = input.name.as_deref()?;
    let to = view.find(true, name, input.audio.len().max(1))?;
    (to != input.audio).then_some(to)
}

/// The name a track keeps for the channels it is set to (None: they
/// have none).
pub fn name_for(view: &IoView, chans: &[u16]) -> Option<String> {
    let n = match chans {
        [a] => view.name(true, *a as usize),
        [a, b] if *b == *a + 1 && view.stereo(true, *a as usize) => view.name(true, *a as usize),
        _ => String::new(),
    };
    (!n.is_empty()).then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ports(p: &str, n: usize) -> Vec<String> {
        (1..=n).map(|k| format!("{p}_{k}")).collect()
    }

    #[test]
    fn channels_are_named_linked_and_hidden() {
        let mut io = DeviceIo::default();
        assert!(io.apply(
            &IoChange::Name {
                input: true,
                ch: 0,
                name: "  Guitar\tDI ".into()
            },
            4
        ));
        assert_eq!(io.inputs[0].name, "Guitar DI");
        assert!(io.apply(
            &IoChange::Stereo {
                input: true,
                ch: 3,
                on: true
            },
            4
        ));
        assert!(io.chan(true, 2).stereo && !io.chan(true, 3).stereo);
        // Hiding the second of a pair hides both.
        io.apply(
            &IoChange::Hidden {
                input: true,
                ch: 3,
                hidden: true,
            },
            4,
        );
        assert!(io.inputs[2].hidden && io.inputs[3].hidden);
        // Past the end: refused.
        assert!(!io.apply(
            &IoChange::Name {
                input: true,
                ch: 9,
                name: "X".into()
            },
            4
        ));
        // A pair at the last odd channel: refused.
        assert!(!io.apply(
            &IoChange::Stereo {
                input: false,
                ch: 2,
                on: true
            },
            3
        ));
        // Back to nothing: nothing is kept.
        io.apply(&IoChange::Reset { input: true }, 4);
        assert!(io.is_default());
        assert_eq!(serde_json::to_string(&io).unwrap(), "{}");
    }

    #[test]
    fn the_menu_shows_names_pairs_and_not_hidden_channels() {
        let mut io = DeviceIo::default();
        for c in [
            IoChange::Name {
                input: true,
                ch: 0,
                name: "GUITAR DI".into(),
            },
            IoChange::Stereo {
                input: true,
                ch: 2,
                on: true,
            },
            IoChange::Name {
                input: true,
                ch: 2,
                name: "SYNTH".into(),
            },
            IoChange::Hidden {
                input: true,
                ch: 5,
                hidden: true,
            },
        ] {
            io.apply(&c, 6);
        }
        let v = IoView::new(
            "Scarlett",
            &ports("capture", 6),
            &io,
            "Scarlett",
            &ports("playback", 4),
            &DeviceIo::default(),
        );
        let labels: Vec<String> = v.entries(true).into_iter().map(|e| e.label).collect();
        assert_eq!(
            labels,
            ["IN 1  GUITAR DI", "IN 2", "IN 3/4  SYNTH", "IN 5", "IN 1/2",]
        );
        assert_eq!(v.label(true, &[5]), "IN 6");
        assert_eq!(v.label(false, &[0, 1]), "OUT 1/2");
        assert_eq!(v.find(true, "synth", 2), Some(vec![2, 3]));
        assert_eq!(v.find(true, "synth", 1), None);
        assert_eq!(name_for(&v, &[0]), Some("GUITAR DI".into()));
        assert_eq!(name_for(&v, &[0, 1]), None);
        assert_eq!(name_for(&v, &[2, 3]), Some("SYNTH".into()));
    }

    #[test]
    fn a_named_input_follows_to_another_device() {
        let mut focusrite = DeviceIo::default();
        focusrite.apply(
            &IoChange::Name {
                input: true,
                ch: 0,
                name: "GUITAR DI".into(),
            },
            2,
        );
        let mut behringer = DeviceIo::default();
        behringer.apply(
            &IoChange::Name {
                input: true,
                ch: 4,
                name: "Guitar DI".into(),
            },
            8,
        );
        let none = DeviceIo::default();
        let f = IoView::new("F", &ports("capture", 2), &focusrite, "F", &[], &none);
        let b = IoView::new("B", &ports("capture", 8), &behringer, "B", &[], &none);
        let mut input = crate::model::Input {
            audio: vec![0],
            name: Some("GUITAR DI".into()),
        };
        assert_eq!(follow(&f, &input), None);
        assert_eq!(follow(&b, &input), Some(vec![4]));
        input.audio = vec![4];
        assert_eq!(follow(&f, &input), Some(vec![0]));
        // No name, or a name not there: it stays on its number.
        input.name = None;
        assert_eq!(follow(&b, &input), None);
        input.name = Some("VOCAL".into());
        assert_eq!(follow(&b, &input), None);
    }

    #[test]
    fn ports_name_themselves_only_when_it_says_something() {
        assert_eq!(port_name("system:capture_1"), "");
        assert_eq!(port_name("alsa_input.usb:capture_FL"), "");
        assert_eq!(port_name("Scarlett:capture_AUX3"), "");
        assert_eq!(port_name("L"), "");
        assert_eq!(port_name("UMC1820:capture_Mic_1"), "Mic 1");
        assert_eq!(port_name("card:playback_SPDIF_L"), "SPDIF L");
    }

    #[test]
    fn a_track_input_without_a_name_is_written_as_before() {
        use crate::model::Input;
        // An old project's input: no name field.
        let old: Input = serde_json::from_str(r#"{"audio":[2,3]}"#).unwrap();
        assert_eq!(old, Input::of(vec![2, 3]));
        // Written back exactly as before.
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"audio":[2,3]}"#);
        let named = Input {
            audio: vec![0],
            name: Some("GUITAR DI".into()),
        };
        let text = serde_json::to_string(&named).unwrap();
        assert_eq!(text, r#"{"audio":[0],"name":"GUITAR DI"}"#);
        assert_eq!(serde_json::from_str::<Input>(&text).unwrap(), named);
    }

    #[test]
    fn old_devices_files_load_and_unchanged_ones_write_nothing_new() {
        let io: DeviceIo = serde_json::from_str("{}").unwrap();
        assert!(io.is_default());
        let c: Chan = serde_json::from_str(r#"{"name":"MIC"}"#).unwrap();
        assert_eq!(c.name, "MIC");
        assert!(!c.hidden && !c.stereo);
    }
}
