//! MIDI from hits, for NIRUDRUMS: one note per hit, a note number per
//! slot, the velocity from the hit.
use crate::detect::Hit;

/// One note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidiNote {
    /// The start (samples from the start of the audio, sub-sample).
    pub pos: f64,
    /// The length (samples): to the next hit on the same key, at most a
    /// quarter of a second.
    pub len: f64,
    pub key: u8,
    /// 1..127, the loudest hit 127.
    pub velocity: u8,
    /// The slot (class) it came from.
    pub slot: u8,
}

/// General MIDI drum keys for slot names (kick 36, snare 38, toms 48, 45,
/// 43, conga 62, 63, 64 ...): a default note per slot.
pub fn gm_note(name: &str, index: usize) -> u8 {
    let n = name.to_ascii_lowercase();
    let has = |w: &str| n.contains(w);
    if has("kick") || has("sub") || has("boom") {
        36
    } else if has("rim") {
        37
    } else if has("snare") || has("noise") {
        38
    } else if has("clap") {
        39
    } else if has("hat") {
        42
    } else if has("ride") {
        51
    } else if has("crash") || has("cymbal") || has("cymbow") {
        49
    } else if has("slap") || has("mute") {
        62
    } else if has("open") || has("conga") {
        63
    } else if has("low") && has("tom") || has("floor") {
        43
    } else if has("tom") {
        [48, 45, 43, 41][index % 4]
    } else {
        [36, 38, 48, 45, 43, 42, 49, 51][index % 8]
    }
}

/// One note per hit: a classified hit plays its slot's note
/// (`notes_per_slot[class]`, skipped when there is none); an unclassified
/// hit plays the first slot's note. Velocities are scaled so the loudest
/// hit is 127. `sr` gives the longest note.
pub fn to_midi(hits: &[Hit], notes_per_slot: &[u8], sr: f32) -> Vec<MidiNote> {
    if notes_per_slot.is_empty() {
        return Vec::new();
    }
    let vmax = hits
        .iter()
        .map(|h| h.velocity)
        .fold(0.0f32, f32::max)
        .max(1e-6);
    let mut v: Vec<MidiNote> = hits
        .iter()
        .filter_map(|h| {
            let slot = h.class.unwrap_or(0) as usize;
            let key = *notes_per_slot.get(slot)?;
            let vel = (1.0 + 126.0 * (h.velocity / vmax).clamp(0.0, 1.0)).round() as u8;
            Some(MidiNote {
                pos: h.pos.max(0.0),
                len: 0.0,
                key: key.min(127),
                velocity: vel.clamp(1, 127),
                slot: slot as u8,
            })
        })
        .collect();
    v.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    let cap = 0.25 * sr.max(8000.0) as f64;
    for i in 0..v.len() {
        let next = v[i + 1..]
            .iter()
            .find(|n| n.key == v[i].key)
            .map(|n| n.pos - v[i].pos)
            .unwrap_or(cap);
        v[i].len = next.min(cap).max(1.0);
    }
    v
}

/// The notes as a Standard MIDI File (format 0, one track, 960 ticks a
/// quarter at `bpm`), for a drum track or a file to drop anywhere.
pub fn to_smf(notes: &[MidiNote], sr: f32, bpm: f64, channel: u8) -> Vec<u8> {
    let ppq = 960u32;
    let tick = |samples: f64| -> u64 {
        (samples / sr as f64 * bpm / 60.0 * ppq as f64)
            .round()
            .max(0.0) as u64
    };
    let mut ev: Vec<(u64, u8, u8, u8)> = Vec::new();
    for n in notes {
        let on = tick(n.pos);
        let off = tick(n.pos + n.len).max(on + 1);
        ev.push((on, 0x90 | (channel & 15), n.key, n.velocity));
        ev.push((off, 0x80 | (channel & 15), n.key, 0));
    }
    // Offs before ons at the same tick.
    ev.sort_by_key(|e| (e.0, e.1 & 0xf0 == 0x90));
    let mut trk: Vec<u8> = Vec::new();
    let vlq = |mut v: u64, out: &mut Vec<u8>| {
        let mut buf = [0u8; 10];
        let mut i = 9;
        buf[i] = (v & 0x7f) as u8;
        v >>= 7;
        while v > 0 {
            i -= 1;
            buf[i] = 0x80 | (v & 0x7f) as u8;
            v >>= 7;
        }
        out.extend_from_slice(&buf[i..]);
    };
    // Tempo.
    let us = (60_000_000.0 / bpm.max(1.0)).round() as u32;
    trk.extend_from_slice(&[0x00, 0xff, 0x51, 0x03]);
    trk.extend_from_slice(&us.to_be_bytes()[1..]);
    let mut last = 0u64;
    for (t, st, k, v) in ev {
        vlq(t - last, &mut trk);
        last = t;
        trk.extend_from_slice(&[st, k, v]);
    }
    trk.extend_from_slice(&[0x00, 0xff, 0x2f, 0x00]);
    let mut f = Vec::new();
    f.extend_from_slice(b"MThd");
    f.extend_from_slice(&6u32.to_be_bytes());
    f.extend_from_slice(&0u16.to_be_bytes());
    f.extend_from_slice(&1u16.to_be_bytes());
    f.extend_from_slice(&(ppq as u16).to_be_bytes());
    f.extend_from_slice(b"MTrk");
    f.extend_from_slice(&(trk.len() as u32).to_be_bytes());
    f.extend_from_slice(&trk);
    f
}
