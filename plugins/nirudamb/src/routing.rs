//! The standalone app's MIDI device routing: which NIRUDAMB channels (and
//! the global controls) each MIDI device plays. Devices are remembered by
//! their name ("client: port"), so a keyboard or a pedal that is unplugged
//! and plugged in again, or that comes back after a restart, gets its
//! routing back. A device never seen before plays everything, as before
//! 0.19.
//!
//! The audio thread reads one mask per port slot (`SlotMasks`, atomics)
//! and hands the engine a word per note (`route_word`, see
//! `Damb::routed`).
use niruaudio::plugin::{Note, NoteKind};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Bits 0..5: channels 1 to 6. Bit 6: PULSE (its live notes, when PULSE
/// Notes is on). Bit 7: the global controls (patch and scene changes,
/// keyswitches, panic, learned controllers, program change).
pub const ROUTE_CHANNELS: u32 = 0x3f;
pub const ROUTE_PULSE_BIT: u32 = 1 << 6;
pub const ROUTE_GLOBAL_BIT: u32 = 1 << 7;
/// Everything: a device's routing until it is changed.
pub const ROUTE_DEFAULT: u32 = 0xff;
/// Port slots the audio thread can tell apart.
pub const SLOTS: usize = 256;

/// The engine's routing word for a note from `slot` (`Damb::routed`):
/// the targets in the low byte, the port slot in the next.
pub fn route_word(mask: u32, slot: u16) -> u32 {
    (mask & ROUTE_DEFAULT) | ((slot as u32).min(0xff) << 8)
}

/// The saved routing of every device the app has been told about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Routes {
    /// (device name, mask), in the order they were first changed.
    pub saved: Vec<(String, u32)>,
}

impl Routes {
    /// The mask of a device (the default for one never changed).
    pub fn mask_for(&self, key: &str) -> u32 {
        self.saved
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, m)| *m)
            .unwrap_or(ROUTE_DEFAULT)
    }

    pub fn set(&mut self, key: &str, mask: u32) {
        let mask = mask & ROUTE_DEFAULT;
        match self.saved.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = mask,
            None => self.saved.push((key.to_string(), mask)),
        }
    }

    /// Toggle one target bit (0..5 channels, 6 PULSE, 7 global); bit 8
    /// turns the whole device on (everything) or off (nothing).
    pub fn toggle(&mut self, key: &str, bit: u8) {
        let m = self.mask_for(key);
        let new = if bit >= 8 {
            if m == 0 {
                ROUTE_DEFAULT
            } else {
                0
            }
        } else {
            m ^ (1 << bit)
        };
        self.set(key, new);
    }

    /// The `app.conf` value of one device: "ff Client: Port".
    pub fn line(key: &str, mask: u32) -> String {
        format!("{:02x} {}", mask & ROUTE_DEFAULT, key)
    }

    /// Read one `route = ...` value (ignores what it cannot read).
    pub fn read_line(&mut self, v: &str) {
        let v = v.trim();
        let Some((hex, key)) = v.split_once(' ') else {
            return;
        };
        if let Ok(m) = u32::from_str_radix(hex.trim(), 16) {
            let key = key.trim();
            if !key.is_empty() {
                self.set(key, m);
            }
        }
    }
}

/// The mask of each port slot, for the audio thread (lock-free). A slot
/// nobody filled in (a port that appeared a moment ago) plays everything.
pub struct SlotMasks {
    m: [AtomicU32; SLOTS],
    /// Bit n: the port in slot n is plugged in (all set until known).
    present: AtomicU64,
}

/// Marks a slot as filled in (the mask is in the low bits).
const SET: u32 = 1 << 31;

impl SlotMasks {
    pub fn new() -> Self {
        SlotMasks {
            m: std::array::from_fn(|_| AtomicU32::new(0)),
            present: AtomicU64::new(u64::MAX),
        }
    }

    /// The slots plugged in now (bit n: slot n; from the port list).
    pub fn set_present(&self, slots: impl Iterator<Item = u16>) {
        let bits = slots
            .filter(|s| (*s as usize) < HELD_SLOTS)
            .fold(0u64, |b, s| b | 1 << s);
        self.present.store(bits, Ordering::Relaxed);
    }

    /// Real-time safe.
    pub fn present(&self) -> u64 {
        self.present.load(Ordering::Relaxed)
    }

    pub fn set(&self, slot: u16, mask: u32) {
        if let Some(a) = self.m.get(slot as usize) {
            a.store(SET | (mask & ROUTE_DEFAULT), Ordering::Relaxed);
        }
    }

    /// Real-time safe.
    pub fn get(&self, slot: u16) -> u32 {
        match self.m.get(slot as usize) {
            Some(a) => {
                let w = a.load(Ordering::Relaxed);
                if w & SET != 0 {
                    w & ROUTE_DEFAULT
                } else {
                    ROUTE_DEFAULT
                }
            }
            None => ROUTE_DEFAULT,
        }
    }

    /// Fill in every port's mask from the saved routing.
    pub fn refresh<'a>(&self, routes: &Routes, ports: impl Iterator<Item = (u16, &'a str)>) {
        for (slot, key) in ports {
            self.set(slot, routes.mask_for(key));
        }
    }
}

impl Default for SlotMasks {
    fn default() -> Self {
        Self::new()
    }
}

/// One row of the SETUP page's routing table: the connected ports first
/// (in the sequencer's order), then devices remembered but not present.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteRow {
    /// What the page shows.
    pub label: String,
    /// What the routing is remembered by.
    pub key: String,
    pub mask: u32,
    pub activity: u32,
    pub connected: bool,
}

/// The table's rows: `ports` as (key, label, activity, present).
pub fn rows(routes: &Routes, ports: &[(String, String, u32, bool)]) -> Vec<RouteRow> {
    let mut out: Vec<RouteRow> = ports
        .iter()
        .map(|(key, label, act, present)| RouteRow {
            label: label.clone(),
            key: key.clone(),
            mask: routes.mask_for(key),
            activity: *act,
            connected: *present,
        })
        .collect();
    for (key, mask) in &routes.saved {
        if !out.iter().any(|r| &r.key == key) {
            out.push(RouteRow {
                label: key.clone(),
                key: key.clone(),
                mask: *mask,
                activity: 0,
                connected: false,
            });
        }
    }
    out
}

/// Slots whose held notes are followed (the MIDI input's own slots).
pub const HELD_SLOTS: usize = 64;

/// The notes and sustain pedals each port slot holds down (audio thread,
/// no allocation): when a device is unplugged its notes are let go and its
/// pedal lifted, since their note-offs will never come.
pub struct SlotNotes {
    keys: Box<[[u128; 16]; HELD_SLOTS]>,
    pedal: [u16; HELD_SLOTS],
    busy: u64,
}

impl Default for SlotNotes {
    fn default() -> Self {
        SlotNotes {
            keys: Box::new([[0; 16]; HELD_SLOTS]),
            pedal: [0; HELD_SLOTS],
            busy: 0,
        }
    }
}

impl SlotNotes {
    /// A MIDI message from `slot`.
    pub fn message(&mut self, slot: u16, data: [u8; 3]) {
        let s = slot as usize;
        if s >= HELD_SLOTS {
            return;
        }
        let ch = (data[0] & 0x0f) as usize;
        let bit = 1u128 << (data[1] & 0x7f);
        match data[0] & 0xf0 {
            0x90 if data[2] > 0 => self.keys[s][ch] |= bit,
            0x80 | 0x90 => self.keys[s][ch] &= !bit,
            0xb0 if data[1] == 64 => {
                if data[2] >= 64 {
                    self.pedal[s] |= 1 << ch;
                } else {
                    self.pedal[s] &= !(1 << ch);
                }
            }
            // All notes off, all sound off.
            0xb0 if data[1] == 123 || data[1] == 120 => self.keys[s][ch] = 0,
            _ => {}
        }
        let held = self.pedal[s] != 0 || self.keys[s].iter().any(|k| *k != 0);
        if held {
            self.busy |= 1 << s;
        } else {
            self.busy &= !(1 << s);
        }
    }

    /// For every slot holding something that is not in `present`: a
    /// note-off for each key it holds and a pedal lift on each channel it
    /// held the pedal on, through `out(note, slot)` (at offset 0).
    pub fn release_gone(&mut self, present: u64, mut out: impl FnMut(Note, u16)) {
        let mut gone = self.busy & !present;
        while gone != 0 {
            let s = gone.trailing_zeros() as usize;
            gone &= gone - 1;
            for ch in 0..16u8 {
                let mut k = self.keys[s][ch as usize];
                while k != 0 {
                    let key = k.trailing_zeros() as u8;
                    k &= k - 1;
                    out(
                        Note {
                            offset: 0,
                            kind: NoteKind::Off { key, velocity: 0.0 },
                            channel: ch,
                        },
                        s as u16,
                    );
                }
                if self.pedal[s] >> ch & 1 == 1 {
                    out(
                        Note {
                            offset: 0,
                            kind: NoteKind::Cc(64, 0.0),
                            channel: ch,
                        },
                        s as u16,
                    );
                }
                self.keys[s][ch as usize] = 0;
            }
            self.pedal[s] = 0;
            self.busy &= !(1 << s);
        }
    }
}

/// Put a block's notes in time order (keeping the order of notes at the
/// same place: an insertion sort, no allocation on the audio thread) and
/// tell the engine where each one may go: the channels its device is
/// routed to (`Damb::routed`).
pub fn route_block(
    pending: &mut [(Note, u16)],
    masks: &SlotMasks,
    notes: &mut Vec<Note>,
    damb: &mut crate::damb::Damb,
) {
    for i in 1..pending.len() {
        let mut j = i;
        while j > 0 && pending[j - 1].0.offset > pending[j].0.offset {
            pending.swap(j - 1, j);
            j -= 1;
        }
    }
    notes.clear();
    for (i, (note, slot)) in pending.iter().enumerate() {
        notes.push(*note);
        if i < crate::damb::MAX_ROUTED {
            damb.routed[i] = route_word(masks.get(*slot), *slot);
        }
    }
    damb.nrouted = pending.len().min(crate::damb::MAX_ROUTED);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_device_plays_everything_and_a_saved_one_keeps_its_routing() {
        let mut r = Routes::default();
        assert_eq!(r.mask_for("Keys A: Port 1"), ROUTE_DEFAULT);
        r.toggle("Keys A: Port 1", 2);
        assert_eq!(r.mask_for("Keys A: Port 1"), ROUTE_DEFAULT & !(1 << 2));
        r.toggle("Pedal: Port 1", 8);
        assert_eq!(r.mask_for("Pedal: Port 1"), 0);
        r.toggle("Pedal: Port 1", 8);
        assert_eq!(r.mask_for("Pedal: Port 1"), ROUTE_DEFAULT);
        // Saved and read back, as app.conf does.
        let mut back = Routes::default();
        for (k, m) in &r.saved {
            back.read_line(&Routes::line(k, *m));
        }
        assert_eq!(back, r);
        back.read_line("zz broken");
        back.read_line("");
        assert_eq!(back, r);
    }

    #[test]
    fn an_unplugged_device_gets_its_routing_back_by_name() {
        let mut r = Routes::default();
        r.set("Pedal: Port 1", ROUTE_GLOBAL_BIT);
        let masks = SlotMasks::new();
        // Plugged in at slot 3.
        masks.refresh(&r, [(3u16, "Pedal: Port 1")].into_iter());
        assert_eq!(masks.get(3), ROUTE_GLOBAL_BIT);
        // Unplugged: the row stays, dimmed.
        let rows = rows(&r, &[]);
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].connected);
        assert_eq!(rows[0].mask, ROUTE_GLOBAL_BIT);
        // Back at another slot: same routing.
        masks.refresh(&r, [(7u16, "Pedal: Port 1")].into_iter());
        assert_eq!(masks.get(7), ROUTE_GLOBAL_BIT);
        // A slot nobody filled in plays everything.
        assert_eq!(masks.get(9), ROUTE_DEFAULT);
        assert_eq!(masks.get(u16::MAX), ROUTE_DEFAULT);
        assert_eq!(route_word(ROUTE_GLOBAL_BIT, 7), ROUTE_GLOBAL_BIT | 7 << 8);
    }
}
