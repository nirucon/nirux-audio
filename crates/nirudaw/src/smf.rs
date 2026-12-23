//! Standard MIDI files (.mid): read format 0 and 1 (tempo and meter map
//! included), write format 1. Times are beats (quarter notes) on both
//! sides, so a file keeps its bars whatever the project's tempo is.
//!
//! Import: one `SmfTrack` per file track that plays something (a format 0
//! file is split by channel). Export: a tempo track (tempo map, meters,
//! the name) and one track per NIRUDAW track or clip set.
use crate::model::{
    Clip, ClipData, MidiTake, Project, Time, TrackKind, CC_PITCHBEND, CC_PRESSURE, CC_PROGRAM,
};

/// Ticks per quarter note written.
pub const PPQ: u32 = 960;

/// The file extensions taken as MIDI files.
pub fn is_midi_file(p: &std::path::Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "mid" | "midi" | "smf" | "kar"
        )
    })
}

/// One track of a file: its name, channel messages at beats, and its end.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmfTrack {
    pub name: String,
    pub events: Vec<(f64, [u8; 3])>,
    /// The last event or the end-of-track mark (beats).
    pub end: f64,
}

impl SmfTrack {
    pub fn has_notes(&self) -> bool {
        self.events
            .iter()
            .any(|e| e.1[0] & 0xf0 == 0x90 && e.1[2] > 0)
    }

    /// The channels its notes play on.
    pub fn channels(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self
            .events
            .iter()
            .filter(|e| e.1[0] & 0xf0 == 0x90)
            .map(|e| e.1[0] & 15)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// A read file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Smf {
    pub format: u16,
    pub tracks: Vec<SmfTrack>,
    /// (beat, BPM), in time order; empty: the file says nothing (120).
    pub tempo: Vec<(f64, f64)>,
    /// (beat, numerator, denominator).
    pub meter: Vec<(f64, u32, u32)>,
}

impl Smf {
    /// The tempo and meter map as the project keeps it (None: the file
    /// has neither).
    pub fn time(&self) -> Option<Time> {
        if self.tempo.is_empty() && self.meter.is_empty() {
            return None;
        }
        let mut t = Time::default();
        if !self.tempo.is_empty() {
            t.tempo.clear();
            for &(b, bpm) in &self.tempo {
                if t.tempo.last().is_some_and(|p| (p.beat - b).abs() < 1e-9) {
                    t.tempo.pop();
                }
                if t.tempo.last().is_some_and(|p| (p.bpm - bpm).abs() < 1e-6) {
                    continue;
                }
                t.tempo.push(crate::model::TempoPoint {
                    beat: b,
                    bpm: bpm.clamp(10.0, 400.0),
                    ramp: false,
                });
            }
            if t.tempo.first().is_none_or(|p| p.beat > 0.0) {
                t.tempo.insert(
                    0,
                    crate::model::TempoPoint {
                        beat: 0.0,
                        bpm: 120.0,
                        ramp: false,
                    },
                );
            }
        }
        if !self.meter.is_empty() {
            t.meter.clear();
            for &(b, n, d) in &self.meter {
                if t.meter.last().is_some_and(|m| (m.beat - b).abs() < 1e-9) {
                    t.meter.pop();
                }
                if t.meter.last().is_some_and(|m| m.num == n && m.den == d) {
                    continue;
                }
                t.meter.push(crate::model::MeterPoint {
                    beat: b,
                    num: n.max(1),
                    den: d.max(1),
                });
            }
            if t.meter.first().is_none_or(|m| m.beat > 0.0) {
                t.meter.insert(
                    0,
                    crate::model::MeterPoint {
                        beat: 0.0,
                        num: 4,
                        den: 4,
                    },
                );
            }
        }
        Some(t)
    }

    /// The tracks that play notes (a format 0 file, or any one track
    /// with notes on several channels, split by channel).
    pub fn playing(&self) -> Vec<SmfTrack> {
        let mut out = Vec::new();
        for t in &self.tracks {
            if !t.has_notes() {
                continue;
            }
            let chans = t.channels();
            if chans.len() > 1 && self.format == 0 {
                for ch in chans {
                    let events: Vec<(f64, [u8; 3])> = t
                        .events
                        .iter()
                        .filter(|e| e.1[0] & 15 == ch)
                        .copied()
                        .collect();
                    let name = if ch == 9 {
                        "DRUMS".to_string()
                    } else if t.name.is_empty() {
                        format!("CH {}", ch + 1)
                    } else {
                        format!("{} {}", t.name, ch + 1)
                    };
                    out.push(SmfTrack {
                        name,
                        events,
                        end: t.end,
                    });
                }
            } else {
                out.push(t.clone());
            }
        }
        out
    }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Result<u8, String> {
        let v = *self.b.get(self.i).ok_or("the file ends too early")?;
        self.i += 1;
        Ok(v)
    }
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.i.checked_add(n).ok_or("bad length")?;
        let s = self.b.get(self.i..end).ok_or("the file ends too early")?;
        self.i = end;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let s = self.take(2)?;
        Ok(u16::from_be_bytes([s[0], s[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let s = self.take(4)?;
        Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn var(&mut self) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..4 {
            let b = self.u8()?;
            v = v << 7 | (b & 0x7f) as u32;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err("a bad variable-length number".into())
    }
}

/// Read a standard MIDI file.
pub fn read(bytes: &[u8]) -> Result<Smf, String> {
    let mut r = Reader { b: bytes, i: 0 };
    // RIFF MIDI (.rmi) wraps the same data.
    if bytes.starts_with(b"RIFF") {
        if let Some(p) = bytes.windows(4).position(|w| w == b"MThd") {
            r.i = p;
        }
    }
    if r.take(4)? != b"MThd" {
        return Err("not a MIDI file".into());
    }
    let hlen = r.u32()? as usize;
    let format = r.u16()?;
    let ntrks = r.u16()?;
    let division = r.u16()?;
    if hlen > 6 {
        r.take(hlen - 6)?;
    }
    if division & 0x8000 != 0 {
        return Err("SMPTE-timed MIDI files are not supported".into());
    }
    if format > 1 {
        return Err("format 2 MIDI files (separate patterns) are not supported".into());
    }
    let ppq = division.max(1) as f64;
    let mut smf = Smf {
        format,
        ..Default::default()
    };
    for _ in 0..ntrks {
        if r.i + 8 > bytes.len() {
            break;
        }
        let id = r.take(4)?.to_vec();
        let len = r.u32()? as usize;
        let end = (r.i + len).min(bytes.len());
        if id != b"MTrk" {
            r.i = end;
            continue;
        }
        let mut t = SmfTrack::default();
        let mut tick: u64 = 0;
        let mut running: u8 = 0;
        let mut sub = Reader {
            b: &bytes[..end],
            i: r.i,
        };
        while sub.i < end {
            tick += sub.var()? as u64;
            let beat = tick as f64 / ppq;
            let mut st = sub.u8()?;
            let first;
            if st < 0x80 {
                if running == 0 {
                    return Err("a data byte without a status".into());
                }
                first = Some(st);
                st = running;
            } else {
                first = None;
            }
            match st {
                0xff => {
                    let ty = sub.u8()?;
                    let n = sub.var()? as usize;
                    let d = sub.take(n)?;
                    match ty {
                        0x03 if t.name.is_empty() => {
                            t.name = String::from_utf8_lossy(d).trim().to_string();
                        }
                        0x51 if d.len() == 3 => {
                            let us = (d[0] as u32) << 16 | (d[1] as u32) << 8 | d[2] as u32;
                            if us > 0 {
                                smf.tempo.push((beat, 60_000_000.0 / us as f64));
                            }
                        }
                        0x58 if d.len() >= 2 => {
                            let den = 1u32 << d[1].min(6);
                            smf.meter.push((beat, d[0].max(1) as u32, den));
                        }
                        0x2f => {
                            t.end = t.end.max(beat);
                            break;
                        }
                        _ => {}
                    }
                }
                0xf0 | 0xf7 => {
                    let n = sub.var()? as usize;
                    sub.take(n)?;
                }
                0x80..=0xef => {
                    running = st;
                    let a = match first {
                        Some(a) => a,
                        None => sub.u8()?,
                    };
                    let one = matches!(st & 0xf0, 0xc0 | 0xd0);
                    let b = if one { 0 } else { sub.u8()? };
                    t.events.push((beat, [st, a & 0x7f, b & 0x7f]));
                    t.end = t.end.max(beat);
                }
                _ => return Err(format!("unknown status byte {st:02x}")),
            }
        }
        r.i = end;
        smf.tracks.push(t);
    }
    let by_beat = |a: &(f64, f64), b: &(f64, f64)| a.0.total_cmp(&b.0);
    smf.tempo.sort_by(by_beat);
    smf.meter.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(smf)
}

// ---------------------------------------------------------------- writing

fn midi_len(c: &Clip) -> f64 {
    match &c.data {
        ClipData::Midi { len, .. } => *len,
        _ => 0.0,
    }
}

/// The messages a clip plays, at beats from `origin`, with an order for
/// equal times (0 off, 1 controller, 2 on).
pub fn clip_events(c: &Clip, origin: f64) -> Vec<(f64, u8, [u8; 3])> {
    let mut ev = Vec::new();
    let played = c.played_midi();
    let (Some(take), ClipData::Midi { len, .. }) = (played.as_ref(), &c.data) else {
        return ev;
    };
    take_events(take, *len, c.start - origin, &mut ev);
    ev
}

/// The messages of `take` (its first `len` beats) at `at` + its beats.
pub fn take_events(take: &MidiTake, len: f64, at: f64, ev: &mut Vec<(f64, u8, [u8; 3])>) {
    for n in &take.notes {
        if n.0 >= len || n.1 <= 0.0 || n.muted() {
            continue;
        }
        // Ratchets are written as their hits; chance is NIRUDAW's own, so
        // a MIDI file has every note.
        let ch = n.ch();
        for (h, l) in n.hits() {
            if h >= len {
                break;
            }
            let on = at + h;
            let off = at + (h + l).min(len);
            ev.push((on, 2, [0x90 | ch, n.2 & 127, n.3.clamp(1, 127)]));
            ev.push((off.max(on), 0, [0x80 | ch, n.2 & 127, 0]));
        }
    }
    for lane in &take.cc {
        let ch = lane_channel(take, lane);
        for &(b, v) in &lane.points {
            if b > len {
                continue;
            }
            ev.push((at + b.max(0.0), 1, lane_msg(lane, v, ch)));
        }
    }
}

/// The channel a lane plays on: poly aftertouch on the channel of its
/// key's notes, the rest on channel 1 (as before).
pub fn lane_channel(take: &MidiTake, lane: &crate::model::CcLane) -> u8 {
    match lane.key {
        Some(k) => take
            .notes
            .iter()
            .find(|n| n.2 == k)
            .map(|n| n.ch())
            .unwrap_or(0),
        None => 0,
    }
}

/// The message a lane's point sends (`ch`: `lane_channel`).
pub fn lane_msg(lane: &crate::model::CcLane, v: f32, ch: u8) -> [u8; 3] {
    match lane.key {
        Some(k) => [
            0xa0 | (ch & 15),
            k & 127,
            (v.clamp(0.0, 1.0) * 127.0).round() as u8,
        ],
        None => lane_message(lane.cc, v),
    }
}

/// The message a controller lane's point sends.
pub fn lane_message(cc: u8, v: f32) -> [u8; 3] {
    match cc {
        CC_PITCHBEND => {
            let x = ((v.clamp(-1.0, 1.0) * 8192.0) as i32 + 8192).clamp(0, 16383);
            [0xe0, (x & 127) as u8, (x >> 7) as u8]
        }
        CC_PRESSURE => [0xd0, (v.clamp(0.0, 1.0) * 127.0).round() as u8, 0],
        CC_PROGRAM => [0xc0, (v.clamp(0.0, 1.0) * 127.0).round() as u8, 0],
        cc => [0xb0, cc & 127, (v.clamp(0.0, 1.0) * 127.0).round() as u8],
    }
}

fn var(out: &mut Vec<u8>, mut v: u32) {
    let mut buf = [0u8; 5];
    let mut n = 0;
    loop {
        buf[n] = (v & 0x7f) as u8;
        n += 1;
        v >>= 7;
        if v == 0 {
            break;
        }
    }
    for k in (0..n).rev() {
        out.push(buf[k] | if k > 0 { 0x80 } else { 0 });
    }
}

fn chunk(out: &mut Vec<u8>, body: &[u8]) {
    out.extend_from_slice(b"MTrk");
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
}

fn meta(body: &mut Vec<u8>, delta: u32, ty: u8, data: &[u8]) {
    var(body, delta);
    body.push(0xff);
    body.push(ty);
    var(body, data.len() as u32);
    body.extend_from_slice(data);
}

fn tick(b: f64) -> u64 {
    (b.max(0.0) * PPQ as f64).round() as u64
}

/// One track to write: a name and messages at beats (with the order key
/// of `clip_events`), and where it ends.
pub struct Out {
    pub name: String,
    pub events: Vec<(f64, u8, [u8; 3])>,
    pub end: f64,
}

/// A format 1 file: the tempo track (name, tempo map from `from` on,
/// meters) and the tracks. Ramps are written as steps every 16th.
pub fn write(name: &str, time: &Time, from: f64, tracks: &[Out]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(tracks.len() as u16 + 1).to_be_bytes());
    out.extend_from_slice(&(PPQ as u16).to_be_bytes());
    let end = tracks.iter().map(|t| t.end).fold(0.0, f64::max);
    // The tempo track.
    let tm = crate::tempo::TempoMap::new(time, 48_000);
    let mut ev: Vec<(u64, Vec<u8>, u8)> = Vec::new();
    let tempo = |bpm: f64| {
        let us = (60_000_000.0 / bpm.clamp(10.0, 400.0)).round() as u32;
        vec![(us >> 16) as u8, (us >> 8) as u8, us as u8]
    };
    // Each 16th step of a ramp gets the tempo that takes exactly as long
    // as the ramp does over it (1.5.0), so the file keeps time with the
    // project at every step instead of drifting late.
    let step_bpm = |b: f64, e: f64| {
        let secs = tm.beat_to_secs(e) - tm.beat_to_secs(b);
        if secs > 0.0 {
            (e - b) * 60.0 / secs
        } else {
            tm.bpm_at(b)
        }
    };
    let ramp_at = |b: f64| -> Option<f64> {
        let k = time.tempo.iter().rposition(|p| p.beat <= b + 1e-9)?;
        let p = &time.tempo[k];
        let next = time.tempo.get(k + 1)?.beat;
        (p.ramp && next > b + 1e-9).then(|| (b + 0.25).min(next))
    };
    ev.push((
        0,
        tempo(match ramp_at(from) {
            Some(e) => step_bpm(from, e),
            None => tm.bpm_at(from),
        }),
        0x51,
    ));
    for (k, p) in time.tempo.iter().enumerate() {
        let next = time.tempo.get(k + 1).map(|q| q.beat).unwrap_or(p.beat);
        if p.ramp && next > p.beat + 1e-9 {
            let mut b = p.beat;
            while b < next - 1e-9 {
                let e = (b + 0.25).min(next);
                if b > from + 1e-9 && b < end + from {
                    ev.push((tick(b - from), tempo(step_bpm(b, e)), 0x51));
                }
                b += 0.25;
            }
        } else if p.beat > from + 1e-9 && p.beat < end + from {
            ev.push((tick(p.beat - from), tempo(p.bpm), 0x51));
        }
    }
    let msig = |n: u32, d: u32| {
        let dd = (d.max(1) as f64).log2().round() as u8;
        vec![n.clamp(1, 255) as u8, dd, 24, 8]
    };
    let (n0, d0) = tm.meter_at(from);
    ev.push((0, msig(n0, d0), 0x58));
    for m in &time.meter {
        if m.beat > from + 1e-9 && m.beat < end + from {
            ev.push((tick(m.beat - from), msig(m.num, m.den), 0x58));
        }
    }
    ev.sort_by_key(|e| e.0);
    let mut body = Vec::new();
    meta(&mut body, 0, 0x03, name.as_bytes());
    let mut at = 0u64;
    for (t, d, ty) in ev {
        meta(&mut body, (t - at) as u32, ty, &d);
        at = t;
    }
    meta(&mut body, (tick(end) - at.min(tick(end))) as u32, 0x2f, &[]);
    chunk(&mut out, &body);
    for t in tracks {
        let mut ev: Vec<(u64, u8, [u8; 3])> =
            t.events.iter().map(|e| (tick(e.0), e.1, e.2)).collect();
        ev.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut body = Vec::new();
        meta(&mut body, 0, 0x03, t.name.as_bytes());
        let mut at = 0u64;
        for (tk, _, m) in ev {
            var(&mut body, (tk - at) as u32);
            at = tk;
            body.push(m[0]);
            body.push(m[1] & 0x7f);
            if !matches!(m[0] & 0xf0, 0xc0 | 0xd0) {
                body.push(m[2] & 0x7f);
            }
        }
        let e = tick(t.end).max(at);
        meta(&mut body, (e - at) as u32, 0x2f, &[]);
        chunk(&mut out, &body);
    }
    out
}

/// Clips as one file: one file track per NIRUDAW track they are on, the
/// first clip's start at beat 0, the project's tempo and meter from
/// there.
pub fn write_clips(p: &Project, ids: &[u32]) -> Option<Vec<u8>> {
    let clips: Vec<(&crate::model::Track, &Clip)> = ids
        .iter()
        .filter_map(|id| p.find_clip(*id))
        .filter(|(_, c)| c.is_midi())
        .map(|(t, c)| (&**t, &**c))
        .collect();
    let origin = clips
        .iter()
        .map(|(_, c)| c.start)
        .fold(f64::INFINITY, f64::min);
    if !origin.is_finite() {
        return None;
    }
    let mut tracks: Vec<(u32, Out)> = Vec::new();
    for (t, c) in clips {
        let ev = clip_events(c, origin);
        let end = c.start - origin + midi_len(c);
        match tracks.iter_mut().find(|(id, _)| *id == t.id) {
            Some((_, o)) => {
                o.events.extend(ev);
                o.end = o.end.max(end);
            }
            None => tracks.push((
                t.id,
                Out {
                    name: if t.name.is_empty() {
                        c.name.clone()
                    } else {
                        t.name.clone()
                    },
                    events: ev,
                    end,
                },
            )),
        }
    }
    let tracks: Vec<Out> = tracks.into_iter().map(|t| t.1).collect();
    Some(write(&p.name, &p.time, origin, &tracks))
}

/// The whole project's MIDI: every instrument track with MIDI clips (its
/// unmuted clips, as they play), the tempo map and meters.
pub fn write_project(p: &Project) -> Option<Vec<u8>> {
    let mut tracks = Vec::new();
    for t in p.tracks.iter().filter(|t| t.kind == TrackKind::Instrument) {
        let mut events = Vec::new();
        let mut end: f64 = 0.0;
        for c in t.clips.iter().filter(|c| c.is_midi() && !c.mute) {
            events.extend(clip_events(c, 0.0));
            end = end.max(c.start + midi_len(c));
        }
        if events.is_empty() {
            continue;
        }
        tracks.push(Out {
            name: t.name.clone(),
            events,
            end,
        });
    }
    if tracks.is_empty() {
        return None;
    }
    Some(write(&p.name, &p.time, 0.0, &tracks))
}

/// A free file name in `dir`: "<base>.mid", "<base> 2.mid", ...
pub fn free_name(dir: &std::path::Path, base: &str) -> std::path::PathBuf {
    let base = crate::project::folder_name(base);
    let mut p = dir.join(format!("{base}.mid"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{base} {k}.mid"));
        k += 1;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use std::sync::Arc;

    fn clip(start: f64, notes: Vec<Note>, len: f64) -> Clip {
        Clip {
            id: 7,
            start,
            name: "A".into(),
            mute: false,
            take: 0,
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            data: ClipData::Midi {
                len,
                looped: None,
                takes: vec![MidiTake {
                    notes,
                    cc: vec![
                        CcLane {
                            cc: 1,
                            key: None,
                            points: vec![(0.0, 0.0), (1.5, 1.0)],
                        },
                        CcLane {
                            cc: CC_PITCHBEND,
                            key: None,
                            points: vec![(2.0, -1.0), (3.0, 0.0)],
                        },
                        CcLane {
                            cc: CC_PROGRAM,
                            key: None,
                            points: vec![(0.0, 5.0 / 127.0)],
                        },
                    ],
                }],
            },
        }
    }

    #[test]
    fn a_clip_survives_a_round_trip_through_a_midi_file() {
        let mut p = Project::new("Song");
        p.time.tempo = vec![
            TempoPoint {
                beat: 0.0,
                bpm: 90.0,
                ramp: false,
            },
            TempoPoint {
                beat: 8.0,
                bpm: 140.0,
                ramp: false,
            },
        ];
        p.time.meter.push(MeterPoint {
            beat: 8.0,
            num: 3,
            den: 4,
        });
        let notes = vec![
            Note(0.0, 1.0, 60, 100, 0),
            Note(0.5, 0.25, 64, 80, 0),
            Note(3.75, 0.25, 36, 127, 9),
        ];
        let c = clip(0.0, notes.clone(), 12.0);
        let mut t = Track::new(1, "LEAD", TrackKind::Instrument);
        t.clips.push(Arc::new(c));
        p.tracks.push(Arc::new(t));
        let bytes = write_project(&p).unwrap();
        let smf = read(&bytes).unwrap();
        assert_eq!(smf.format, 1);
        assert_eq!(smf.tracks.len(), 2);
        let time = smf.time().unwrap();
        assert_eq!(time.tempo.len(), 2);
        assert!((time.tempo[0].bpm - 90.0).abs() < 0.01);
        assert!((time.tempo[1].beat - 8.0).abs() < 1e-9);
        assert!((time.tempo[1].bpm - 140.0).abs() < 0.01);
        assert_eq!(time.meter.len(), 2);
        assert_eq!((time.meter[1].num, time.meter[1].den), (3, 4));
        let play = smf.playing();
        assert_eq!(play.len(), 1);
        assert_eq!(play[0].name, "LEAD");
        let take = crate::control::midi_take(&play[0].events, 12.0);
        assert_eq!(take.notes, notes);
        let mw = take.lane(1).unwrap();
        assert_eq!(mw.points, vec![(0.0, 0.0), (1.5, 1.0)]);
        let pb = take.lane(CC_PITCHBEND).unwrap();
        assert!((pb.points[0].1 + 1.0).abs() < 1e-3);
        let pc = take.lane(CC_PROGRAM).unwrap();
        assert_eq!(pc.points, vec![(0.0, 5.0 / 127.0)]);
        assert!((play[0].end - 12.0).abs() < 1e-9);
    }

    /// Poly aftertouch (1.4.1) goes out as A0 messages on its key's
    /// channel and comes back as the key's lane.
    #[test]
    fn poly_aftertouch_writes_and_reads() {
        let mut c = clip(0.0, vec![Note(0.0, 2.0, 62, 90, 3)], 4.0);
        if let ClipData::Midi { takes, .. } = &mut c.data {
            takes[0].poly_lane_mut(62).points = vec![(0.5, 0.25), (1.0, 1.0)];
        }
        let mut p = Project::new("Poly");
        let mut t = Track::new(1, "KEYS", TrackKind::Instrument);
        t.clips.push(Arc::new(c.clone()));
        p.tracks.push(Arc::new(t));
        let smf = read(&write_clips(&p, &[7]).unwrap()).unwrap();
        let ev = &smf.playing()[0].events;
        assert!(ev.iter().any(|e| e.1 == [0xa3, 62, 127]), "{ev:?}");
        let take = crate::control::midi_take(ev, 4.0);
        let l = take.poly_lane(62).expect("poly lane");
        assert_eq!(l.points.len(), 2);
        assert!((l.points[0].1 - 32.0 / 127.0).abs() < 1e-6);
        // And the engine plays them.
        let tm = crate::tempo::TempoMap::new(&p.time, 48000);
        let (mut out, mut gated) = (Vec::new(), Vec::new());
        crate::engine::program::clip_midi(&c, &tm, &mut out, &mut gated);
        assert!(out.iter().any(|e| e.1 == [0xa3, 62, 127]), "{out:?}");
    }

    #[test]
    fn a_format_0_file_splits_by_channel_and_running_status_reads() {
        // Hand-made: 96 PPQ, running status, notes on channels 1 and 10,
        // note-off as note-on velocity 0, a sysex, tempo 100.
        let trk: Vec<u8> = vec![
            0x00, 0xff, 0x51, 0x03, 0x09, 0x27, 0xc0, // 600000 us = 100 BPM
            0x00, 0xf0, 0x02, 0x7e, 0xf7, // sysex
            0x00, 0x90, 0x3c, 0x40, // C4 on ch1
            0x60, 0x3c, 0x00, // running status: off after 1 beat
            0x00, 0x99, 0x24, 0x7f, // kick ch10
            0x30, 0x24, 0x00, // off after half a beat
            0x00, 0xff, 0x2f, 0x00,
        ];
        let mut f = b"MThd".to_vec();
        f.extend_from_slice(&6u32.to_be_bytes());
        f.extend_from_slice(&0u16.to_be_bytes());
        f.extend_from_slice(&1u16.to_be_bytes());
        f.extend_from_slice(&96u16.to_be_bytes());
        f.extend_from_slice(b"MTrk");
        f.extend_from_slice(&(trk.len() as u32).to_be_bytes());
        f.extend_from_slice(&trk);
        let smf = read(&f).unwrap();
        assert!((smf.tempo[0].1 - 100.0).abs() < 1e-6);
        let play = smf.playing();
        assert_eq!(play.len(), 2);
        assert_eq!(play[1].name, "DRUMS");
        let a = crate::control::midi_take(&play[0].events, 4.0);
        assert_eq!(a.notes, vec![Note(0.0, 1.0, 60, 64, 0)]);
        let d = crate::control::midi_take(&play[1].events, 4.0);
        assert_eq!(d.notes, vec![Note(1.0, 0.5, 36, 127, 9)]);
    }

    /// A map with a jump, a ramp and meter changes written and read
    /// back (1.5.0): the meters land on their bars and the file keeps
    /// time with the project at every 16th of the ramp.
    #[test]
    fn a_tempo_map_with_a_ramp_and_meters_keeps_time_in_a_file() {
        use crate::model::MeterPoint;
        use crate::tempo::TempoMap;
        let mut p = Project::new("Song");
        p.time.tempo = vec![
            TempoPoint {
                beat: 0.0,
                bpm: 100.0,
                ramp: false,
            },
            TempoPoint {
                beat: 8.0,
                bpm: 60.0,
                ramp: true,
            },
            TempoPoint {
                beat: 24.0,
                bpm: 140.0,
                ramp: false,
            },
        ];
        p.time.meter = vec![
            MeterPoint {
                beat: 0.0,
                num: 4,
                den: 4,
            },
            MeterPoint {
                beat: 8.0,
                num: 7,
                den: 8,
            },
            MeterPoint {
                beat: 22.0,
                num: 3,
                den: 4,
            },
        ];
        let c = clip(
            0.0,
            vec![Note(0.0, 1.0, 60, 100, 0), Note(31.0, 1.0, 62, 100, 0)],
            32.0,
        );
        let mut t = Track::new(1, "KEYS", TrackKind::Instrument);
        t.clips.push(Arc::new(c));
        p.tracks.push(Arc::new(t));
        let smf = read(&write_project(&p).unwrap()).unwrap();
        let back = smf.time().unwrap();
        let (a, b) = (TempoMap::new(&p.time, 48_000), TempoMap::new(&back, 48_000));
        let mut x = 0.0;
        while x <= 32.0 {
            let d = (a.beat_to_secs(x) - b.beat_to_secs(x)).abs();
            assert!(d < 0.0005, "beat {x}: {d} s apart");
            x += 0.25;
        }
        assert_eq!(b.bpm_at(4.0), 100.0);
        assert!((b.bpm_at(30.0) - 140.0).abs() < 0.001);
        assert_eq!(
            back.meter
                .iter()
                .map(|m| (m.beat, m.num, m.den))
                .collect::<Vec<_>>(),
            vec![(0.0, 4, 4), (8.0, 7, 8), (22.0, 3, 4)]
        );
        for bar in 0..8 {
            assert_eq!(a.bar_start(bar), b.bar_start(bar), "bar {}", bar + 1);
        }
    }

    #[test]
    fn clips_export_from_their_start_with_the_tempo_there() {
        let mut p = Project::new("Song");
        p.time.tempo.push(TempoPoint {
            beat: 16.0,
            bpm: 77.0,
            ramp: false,
        });
        let c = clip(16.0, vec![Note(0.0, 2.0, 50, 90, 2)], 4.0);
        let mut t = Track::new(1, "BASS", TrackKind::Instrument);
        t.clips.push(Arc::new(c));
        p.tracks.push(Arc::new(t));
        let smf = read(&write_clips(&p, &[7]).unwrap()).unwrap();
        assert!((smf.tempo[0].1 - 77.0).abs() < 0.01);
        let take = crate::control::midi_take(&smf.playing()[0].events, 4.0);
        assert_eq!(take.notes, vec![Note(0.0, 2.0, 50, 90, 2)]);
        assert!(read(b"nope").is_err());
        assert!(is_midi_file(std::path::Path::new("/a/b.MID")));
    }
}
