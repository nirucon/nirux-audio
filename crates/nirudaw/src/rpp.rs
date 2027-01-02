//! REAPER project export (.RPP), the escape hatch (docs/NIRUDAW-DESIGN.md,
//! 10). (Owner: the offline work.)
//!
//! What goes over to REAPER 7:
//!
//! * **Where**: the file is written in the project folder as
//!   `<dir>/<name>.RPP` (not in `export/`), because REAPER resolves
//!   relative media paths against the folder of the .RPP: the items say
//!   `media/<file>.wav` and the project folder can be moved or copied as a
//!   whole.
//! * **Tempo and meter**: `TEMPO` has the first tempo and meter. Tempo and
//!   meter changes become a `TEMPOENVEX` envelope with square points (one
//!   point per tempo change and per meter change, the meter moved to its
//!   bar line as NIRUDAW plays it). Free time is 60 BPM 4/4.
//! * **Markers and parts**: markers as `MARKER` lines, parts as regions
//!   (a start and an end `MARKER` with the region flag).
//! * **Tracks** in the project's order with `NAME`, `VOLPAN` (fader and
//!   input gain together, pan), `MUTESOLO` (solo in place), `IPHASE`,
//!   `MAINSEND` (0 when the track plays into a bus), and on each bus an
//!   `AUXRECV` per send (post fader, or post FX for pre fader sends) and
//!   per track that plays into it.
//! * **Plugins**: an `FXCHAIN` (the master's `MASTERFXLIST`) with each slot
//!   as the same nirux-audio CLAP plugin: `<CLAP "CLAP: NAME (NIRUX)"
//!   <clap id> ""`, the instrument first, a `BYPASS` line per slot. The
//!   kit's state text goes base64 encoded into a `STATE` block. The exact
//!   layout of REAPER's CLAP state chunk is a best effort (REAPER writes
//!   the plugin's own state stream there; the kit's CLAP build saves its
//!   state text): if REAPER does not take it, the plugin loads with its
//!   defaults.
//! * **Items**: audio items with `POSITION`/`LENGTH` in seconds through
//!   the tempo map, `SOFFS`, fades, clip gain as the take's `VOLPAN` and
//!   `<SOURCE WAVE` with the relative file; MIDI items with `<SOURCE MIDI`,
//!   `HASDATA 1 960 QN` and `E` lines (delta ticks, 960 per quarter note,
//!   status and data bytes in hex) for notes, controllers, pitch bend and
//!   channel pressure, ending with an all-notes-off at the item's end.
//!   Only the take that plays goes over.
//! * **Not exported**: automation lanes, the master limiter (REAPER has
//!   none built in; put NIRUMASTER on the master), click and count-in,
//!   loop and punch, track colours, Live settings.
use crate::export::safe_name;
use crate::model::{db_to_gain, Clip, ClipData, Project, Slot, Track, TrackKind};
use crate::tempo::TempoMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// MIDI ticks per quarter note in the items.
pub const PPQ: u32 = 960;

/// Write `<dir>/<name>.RPP` (in the project folder, not `export/`, so relative media paths
/// work); returns its path.
pub fn write(p: &Project, dir: &Path) -> Result<PathBuf, String> {
    let path = dir.join(format!("{}.RPP", safe_name(&p.name)));
    let text = render(p);
    let tmp = path.with_extension("RPP.part");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// A string as REAPER quotes it: double quotes, or single quotes or
/// backticks when the text has double quotes.
fn quote(s: &str) -> String {
    let s = s.replace(['\n', '\r'], " ");
    if !s.contains('"') {
        format!("\"{s}\"")
    } else if !s.contains('\'') {
        format!("'{s}'")
    } else if !s.contains('`') {
        format!("`{s}`")
    } else {
        format!("\"{}\"", s.replace('"', "'"))
    }
}

/// A stable GUID from a kind and an id.
fn guid(kind: u32, id: u32) -> String {
    format!("{{4E495255-{kind:04X}-4000-8000-{id:012X}}}")
}

/// Standard base64 (RFC 4648, with padding).
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn f(x: f64) -> String {
    let s = format!("{x:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" || s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// The text of the .RPP.
pub fn render(p: &Project) -> String {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let mut o = String::new();
    let _ = writeln!(o, "<REAPER_PROJECT 0.1 \"7.0/nirudaw\" 0");
    let _ = writeln!(o, "  RIPPLE 0");
    // 1.19 editx: the project's NOTES (REAPER's Project Notes).
    if !p.notes.trim().is_empty() {
        let _ = writeln!(o, "  <NOTES 0 2");
        for line in p.notes.lines() {
            let _ = writeln!(o, "    |{line}");
        }
        let _ = writeln!(o, "  >");
    }
    let _ = writeln!(o, "  SAMPLERATE {} 0 0", p.sample_rate);
    let (num, den) = tm.meter_at(0.0);
    let _ = writeln!(o, "  TEMPO {} {num} {den}", f(tm.bpm_at(0.0)));
    tempo_env(p, &tm, &mut o);
    let _ = writeln!(
        o,
        "  MASTER_VOLUME {} 0 -1 -1 1",
        f(db_to_gain(p.master.volume_db) as f64)
    );
    if !p.master.fx.is_empty() {
        let _ = writeln!(o, "  <MASTERFXLIST");
        fx_chain_body(p.master.fx.iter(), 0, &mut o, "    ");
        let _ = writeln!(o, "  >");
    }
    let mut n = 1;
    for m in &p.markers {
        let _ = writeln!(
            o,
            "  MARKER {n} {} {} 0",
            f(tm.beat_to_secs(m.beat)),
            quote(&m.name)
        );
        n += 1;
    }
    for part in &p.parts {
        let _ = writeln!(
            o,
            "  MARKER {n} {} {} 1",
            f(tm.beat_to_secs(part.start)),
            quote(&part.name)
        );
        let _ = writeln!(o, "  MARKER {n} {} \"\" 1", f(tm.beat_to_secs(part.end)));
        n += 1;
    }
    // The songs of a set as regions too (over their parts' regions).
    for song in &p.songs {
        let _ = writeln!(
            o,
            "  MARKER {n} {} {} 1",
            f(tm.beat_to_secs(song.start)),
            quote(&format!("SONG {}", song.name))
        );
        let _ = writeln!(o, "  MARKER {n} {} \"\" 1", f(tm.beat_to_secs(song.end)));
        n += 1;
    }
    for t in &p.tracks {
        track(p, &tm, t, &mut o);
    }
    let _ = writeln!(o, ">");
    o
}

/// Tempo and meter changes as a square tempo envelope (nothing for a
/// single tempo and meter).
fn tempo_env(p: &Project, tm: &TempoMap, o: &mut String) {
    if tm.free {
        return;
    }
    // (beat, meter change, a ramp from here).
    type Pt = (f64, Option<(u32, u32)>, bool);
    let mut pts: Vec<Pt> = Vec::new();
    for t in &p.time.tempo {
        pts.push((t.beat.max(0.0), None, t.ramp));
    }
    for m in &p.time.meter {
        let b = tm.next_bar_line(m.beat.max(0.0));
        // A meter change inside a ramp keeps the glide going (1.5.0).
        pts.push((b, Some(tm.meter_at(b)), tm.ramping_at(b)));
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<Pt> = Vec::new();
    for (b, m, ramp) in pts {
        match merged.last_mut() {
            Some(last) if (last.0 - b).abs() < 1e-9 => {
                last.1 = last.1.or(m);
                last.2 |= ramp;
            }
            _ => merged.push((b, m, ramp)),
        }
    }
    if merged.len() <= 1 {
        return;
    }
    let _ = writeln!(o, "  <TEMPOENVEX");
    let _ = writeln!(o, "    ACT 1 -1");
    let _ = writeln!(o, "    VIS 1 0 1");
    let _ = writeln!(o, "    LANEHEIGHT 0 0");
    let _ = writeln!(o, "    ARM 0");
    let _ = writeln!(o, "    DEFSHAPE 1 -1 -1");
    for (b, m, ramp) in merged {
        let secs = f(tm.beat_to_secs(b));
        let bpm = f(tm.bpm_at(b));
        // Shape 0: linear (a ramp to the next point), 1: square (a step).
        let shape = if ramp { 0 } else { 1 };
        match m {
            Some((num, den)) => {
                let _ = writeln!(o, "    PT {secs} {bpm} {shape} {} 0 1", num + den * 65536);
            }
            None => {
                let _ = writeln!(o, "    PT {secs} {bpm} {shape}");
            }
        }
    }
    let _ = writeln!(o, "  >");
}

/// The CLAP id and display name of a slot's plugin.
fn clap_of(s: &Slot) -> (String, String) {
    match crate::plugins::find(&s.plugin) {
        Some(e) => (e.clap_id.to_string(), e.name.to_string()),
        None => (format!("com.nirux.{}", s.plugin), s.plugin.to_uppercase()),
    }
}

fn fx_chain_body<'a>(slots: impl Iterator<Item = &'a Slot>, track: u32, o: &mut String, ind: &str) {
    let _ = writeln!(o, "{ind}SHOW 0");
    let _ = writeln!(o, "{ind}LASTSEL 0");
    let _ = writeln!(o, "{ind}DOCKED 0");
    fx_slots(slots, track, o, ind);
}

// 1.12.0 bass sounds
/// The plugins of an FX chain as a REAPER FX chain file (`.RfxChain`) has
/// them: the slots without the chain's window lines.
pub fn fx_chain_slots<'a>(slots: impl Iterator<Item = &'a Slot>, track: u32, o: &mut String) {
    fx_slots(slots, track, o, "");
}

fn fx_slots<'a>(slots: impl Iterator<Item = &'a Slot>, track: u32, o: &mut String, ind: &str) {
    for s in slots {
        let (id, name) = clap_of(s);
        let state = if s.state.is_empty() {
            crate::plugins::find(&s.plugin)
                .map(|e| e.default_state())
                .unwrap_or_default()
        } else {
            s.state.clone()
        };
        let _ = writeln!(o, "{ind}BYPASS {} 0 0", u8::from(s.bypass));
        let _ = writeln!(
            o,
            "{ind}<CLAP {} {id} \"\"",
            quote(&format!("CLAP: {name} (NIRUX)"))
        );
        let _ = writeln!(o, "{ind}  CFG 4 760 1 \"\"");
        let _ = writeln!(o, "{ind}  <STATE");
        let b = base64(state.as_bytes());
        for line in b.as_bytes().chunks(128) {
            let _ = writeln!(o, "{ind}    {}", String::from_utf8_lossy(line));
        }
        let _ = writeln!(o, "{ind}  >");
        let _ = writeln!(o, "{ind}>");
        let _ = writeln!(o, "{ind}FLOATPOS 0 0 0 0");
        let _ = writeln!(o, "{ind}FXID {}", guid(3, s.id ^ (track << 20)));
        let _ = writeln!(o, "{ind}WAK 0 0");
    }
}

fn track(p: &Project, tm: &TempoMap, t: &Track, o: &mut String) {
    let _ = writeln!(o, "  <TRACK {}", guid(1, t.id));
    let _ = writeln!(o, "    NAME {}", quote(&t.name));
    let vol = db_to_gain(t.volume_db) * db_to_gain(t.gain_db);
    // 1.6.1 route: REAPER gets the VCA faders' levels and mutes folded
    // into their members (the VCA itself is an empty track at unity).
    let vcas = || {
        t.x.vcas
            .iter()
            .filter_map(|v| p.track(*v))
            .filter(|v| v.kind == TrackKind::Vca)
    };
    let vol = if t.kind == TrackKind::Vca {
        1.0
    } else {
        vcas().fold(vol, |g, v| g * db_to_gain(v.volume_db))
    };
    let mute = t.mute || vcas().any(|v| v.mute);
    let _ = writeln!(
        o,
        "    VOLPAN {} {} -1 -1 1",
        f(vol as f64),
        f(t.pan as f64)
    );
    let _ = writeln!(
        o,
        "    MUTESOLO {} {} 0",
        u8::from(mute),
        if t.solo { 2 } else { 0 }
    );
    let _ = writeln!(o, "    IPHASE {}", u8::from(t.phase));
    // 1.6.2 folders: REAPER folders (a folder starts with ISBUS 1 1, its
    // last track closes the levels it ends with ISBUS 2 -n); a track that
    // plays into its folder uses REAPER's parent send.
    let _ = writeln!(o, "    ISBUS {}", folder_depth(p, t));
    let _ = writeln!(o, "    NCHAN 2");
    let _ = writeln!(o, "    TRACKID {}", guid(1, t.id));
    let into_bus = t.output.is_some_and(|b| p.track(b).is_some()) && !parent_send(t);
    let _ = writeln!(o, "    MAINSEND {} 0", u8::from(!into_bus));
    // What plays into this track (a bus): sends and outputs.
    if t.kind == TrackKind::Bus {
        for (si, src) in p.tracks.iter().enumerate() {
            for s in src.sends.iter().filter(|s| s.to == t.id) {
                let mode = if s.pre { 3 } else { 0 };
                let _ = writeln!(
                    o,
                    "    AUXRECV {si} {mode} {} 0 0 0 0 0 0 -1:U 0 -1 ''",
                    f(db_to_gain(s.level_db) as f64)
                );
            }
            if src.output == Some(t.id) && !parent_send(src) {
                let _ = writeln!(o, "    AUXRECV {si} 0 1 0 0 0 0 0 0 -1:U 0 -1 ''");
            }
        }
    }
    if t.slots().next().is_some() {
        let _ = writeln!(o, "    <FXCHAIN");
        fx_chain_body(t.slots(), t.id, o, "      ");
        let _ = writeln!(o, "    >");
    }
    for c in &t.clips {
        item(p, tm, c, o);
    }
    let _ = writeln!(o, "  >");
}

// 1.6.2 folders
/// Whether `t` plays into the folder it is in (REAPER's parent send).
fn parent_send(t: &Track) -> bool {
    t.x.parent.is_some() && t.output == t.x.parent
}

/// REAPER's ISBUS fields for `t`: "1 1" opens a folder (one with tracks),
/// "2 -n" on the last track of n folders closes them, "0 0" otherwise.
fn folder_depth(p: &Project, t: &Track) -> String {
    if !p.has_folders() {
        return "0 0".into();
    }
    if t.x.folder && !p.children(t.id).is_empty() {
        return "1 1".into();
    }
    let i = p.track_index(t.id).unwrap_or(0);
    let next = p.tracks.get(i + 1).map(|n| p.depth(n.id)).unwrap_or(0);
    let here = p.depth(t.id);
    if here > next {
        format!("2 -{}", here - next)
    } else {
        "0 0".into()
    }
}

fn item(p: &Project, tm: &TempoMap, c: &Clip, o: &mut String) {
    // A looped audio clip goes out as one item per repeat.
    if let (Some(lp), ClipData::Audio { frames, .. }) = (crate::audioedit::audio_loop(c), &c.data) {
        let segs = crate::audioedit::segments(*frames, Some(lp));
        let last = segs.len().saturating_sub(1);
        for (k, (off, len, ph)) in segs.into_iter().enumerate() {
            let mut n = c.clone();
            n.start = crate::audioedit::beat_at(c, off, tm);
            if let ClipData::Audio {
                frames,
                takes,
                fade_in,
                fade_out,
                looped,
                ..
            } = &mut n.data
            {
                for t in takes.iter_mut() {
                    t.src += ph;
                }
                *frames = len;
                *looped = None;
                *fade_in = if k == 0 { (*fade_in).min(len) } else { 0 };
                *fade_out = if k == last { (*fade_out).min(len) } else { 0 };
            }
            item(p, tm, &n, o);
        }
        return;
    }
    let pos = tm.beat_to_secs(c.start);
    let rate = p.sample_rate.max(1) as f64;
    let _ = writeln!(o, "    <ITEM");
    let _ = writeln!(o, "      POSITION {}", f(pos));
    match &c.data {
        ClipData::Audio {
            frames,
            fade_in,
            fade_out,
            gain_db,
            ..
        } => {
            let Some(take) = c.audio() else {
                let _ = writeln!(o, "    >");
                return;
            };
            let _ = writeln!(o, "      LENGTH {}", f(*frames as f64 / rate));
            let _ = writeln!(o, "      FADEIN 1 {} 0 1 0 0 0", f(*fade_in as f64 / rate));
            let _ = writeln!(
                o,
                "      FADEOUT 1 {} 0 1 0 0 0",
                f(*fade_out as f64 / rate)
            );
            let _ = writeln!(o, "      MUTE {} 0", u8::from(c.mute));
            let _ = writeln!(o, "      IGUID {}", guid(2, c.id));
            let _ = writeln!(o, "      NAME {}", quote(&c.name));
            let _ = writeln!(o, "      VOLPAN 1 0 {} -1", f(db_to_gain(*gain_db) as f64));
            let _ = writeln!(o, "      SOFFS {}", f(take.src as f64 / rate));
            let _ = writeln!(o, "      PLAYRATE 1 1 0 -1 0 0.0025");
            let _ = writeln!(o, "      <SOURCE WAVE");
            let _ = writeln!(o, "        FILE {}", quote(&take.file));
            let _ = writeln!(o, "      >");
        }
        ClipData::Midi { len, .. } => {
            let end = tm.beat_to_secs(c.start + len);
            let _ = writeln!(o, "      LENGTH {}", f(end - pos));
            let _ = writeln!(o, "      MUTE {} 0", u8::from(c.mute));
            let _ = writeln!(o, "      IGUID {}", guid(2, c.id));
            let _ = writeln!(o, "      NAME {}", quote(&c.name));
            let _ = writeln!(o, "      VOLPAN 1 0 1 -1");
            let _ = writeln!(o, "      SOFFS 0");
            let _ = writeln!(o, "      <SOURCE MIDI");
            let _ = writeln!(o, "        HASDATA 1 {PPQ} QN");
            let _ = writeln!(o, "        CCINTERP 32");
            for line in midi_events(c) {
                let _ = writeln!(o, "        {line}");
            }
            let _ = writeln!(o, "      >");
        }
    }
    let _ = writeln!(o, "    >");
}

/// The `E` lines of a MIDI clip: delta ticks from the previous event (the
/// first from the item start), then status and data bytes in hex; an
/// all-notes-off (CC 123) at the clip's end closes it.
pub fn midi_events(c: &Clip) -> Vec<String> {
    // A looped clip goes out with its repeats written as notes.
    let played = c.played_midi();
    let (Some(take), ClipData::Midi { len, .. }) = (played.as_ref(), &c.data) else {
        return Vec::new();
    };
    let tick = |b: f64| (b.max(0.0) * PPQ as f64).round() as u64;
    let end = tick(*len);
    // (tick, order: 0 off, 1 controller, 2 on, bytes).
    let mut ev: Vec<(u64, u8, [u8; 3])> = Vec::new();
    for n in &take.notes {
        if n.0 >= *len || n.1 <= 0.0 || n.muted() {
            continue;
        }
        // Ratchets go out as their hits; chance is NIRUDAW's own, so
        // REAPER gets every note.
        let ch = n.ch();
        for (at, l) in n.hits() {
            if at >= *len {
                break;
            }
            let on = tick(at);
            let off = tick(at + l).min(end).max(on + 1);
            ev.push((on, 2, [0x90 | ch, n.2 & 127, n.3.clamp(1, 127)]));
            ev.push((off, 0, [0x80 | ch, n.2 & 127, 0]));
        }
    }
    for lane in &take.cc {
        let ch = crate::smf::lane_channel(take, lane);
        for &(b, v) in &lane.points {
            if b > *len {
                continue;
            }
            let msg = crate::smf::lane_msg(lane, v, ch);
            ev.push((tick(b).min(end), 1, msg));
        }
    }
    ev.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut out = Vec::with_capacity(ev.len() + 1);
    let mut at = 0u64;
    for (t, _, m) in ev {
        out.push(format!(
            "E {} {:02x} {:02x} {:02x}",
            t - at,
            m[0],
            m[1],
            m[2]
        ));
        at = t;
    }
    out.push(format!("E {} b0 7b 00", end.saturating_sub(at)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::ops::{apply, Op};

    /// A chunk of the parsed file: its first line's words, its lines and
    /// its sub-chunks.
    #[derive(Debug, Default)]
    struct Chunk {
        head: Vec<String>,
        lines: Vec<String>,
        kids: Vec<Chunk>,
    }

    impl Chunk {
        fn name(&self) -> &str {
            self.head.first().map(|s| s.as_str()).unwrap_or("")
        }
        fn all(&self, name: &str) -> Vec<&Chunk> {
            let mut v = Vec::new();
            for k in &self.kids {
                if k.name() == name {
                    v.push(k);
                }
                v.extend(k.all(name));
            }
            v
        }
        fn kids(&self, name: &str) -> Vec<&Chunk> {
            self.kids.iter().filter(|k| k.name() == name).collect()
        }
        fn line(&self, key: &str) -> Option<Vec<String>> {
            self.lines
                .iter()
                .map(|l| words(l))
                .find(|w| w.first().map(|s| s.as_str()) == Some(key))
        }
        fn lines_of(&self, key: &str) -> Vec<Vec<String>> {
            self.lines
                .iter()
                .map(|l| words(l))
                .filter(|w| w.first().map(|s| s.as_str()) == Some(key))
                .collect()
        }
    }

    /// Words of a line, quotes (", ', `) kept together and removed.
    fn words(l: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut it = l.trim().chars().peekable();
        while let Some(&c) = it.peek() {
            if c.is_whitespace() {
                it.next();
                continue;
            }
            let mut w = String::new();
            if c == '"' || c == '\'' || c == '`' {
                it.next();
                for d in it.by_ref() {
                    if d == c {
                        break;
                    }
                    w.push(d);
                }
            } else {
                while let Some(&d) = it.peek() {
                    if d.is_whitespace() {
                        break;
                    }
                    w.push(d);
                    it.next();
                }
            }
            out.push(w);
        }
        out
    }

    /// Parse the chunk structure; panics on unbalanced `<`/`>`.
    fn parse(text: &str) -> Chunk {
        let mut stack: Vec<Chunk> = vec![Chunk::default()];
        for l in text.lines() {
            let t = l.trim();
            if t.is_empty() {
                continue;
            }
            if let Some(rest) = t.strip_prefix('<') {
                stack.push(Chunk {
                    head: words(rest),
                    ..Chunk::default()
                });
            } else if t == ">" {
                let c = stack.pop().unwrap();
                assert!(!stack.is_empty(), "too many >");
                stack.last_mut().unwrap().kids.push(c);
            } else {
                stack.last_mut().unwrap().lines.push(t.to_string());
            }
        }
        assert_eq!(stack.len(), 1, "unclosed chunks");
        let mut root = stack.pop().unwrap();
        assert_eq!(root.kids.len(), 1);
        root.kids.pop().unwrap()
    }

    fn op(p: &mut Project, o: Op) {
        apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
    }

    fn id_of(p: &Project, name: &str) -> u32 {
        p.tracks.iter().find(|t| t.name == name).unwrap().id
    }

    fn project() -> Project {
        let mut p = Project::new("Ensamverk \"01\"");
        p.time.tempo = vec![
            TempoPoint {
                beat: 0.0,
                bpm: 120.0,
                ramp: false,
            },
            TempoPoint {
                beat: 8.0,
                bpm: 60.0,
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
                beat: 16.0,
                num: 6,
                den: 8,
            },
        ];
        for (kind, name, plugin) in [
            (TrackKind::Instrument, "DRONE", Some("nirudrone")),
            (TrackKind::Audio, "VOX", None),
            (TrackKind::Bus, "ROOM", None),
            (TrackKind::Bus, "GROUP", None),
        ] {
            op(
                &mut p,
                Op::AddTrack {
                    kind,
                    name: name.into(),
                    plugin: plugin.map(String::from),
                    index: None,
                },
            );
        }
        let (drone, vox, room, group) = (
            id_of(&p, "DRONE"),
            id_of(&p, "VOX"),
            id_of(&p, "ROOM"),
            id_of(&p, "GROUP"),
        );
        for (track, plugin) in [(drone, "nirutape"), (room, "niruspace"), (drone, "nirueq")] {
            op(
                &mut p,
                Op::AddSlot {
                    track,
                    plugin: plugin.into(),
                    instrument: false,
                    index: None,
                    state: String::new(),
                },
            );
        }
        op(
            &mut p,
            Op::AddSlot {
                track: 0,
                plugin: "nirumaster".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
        op(
            &mut p,
            Op::AddSend {
                track: drone,
                to: room,
                level_db: -6.0,
                pre: false,
            },
        );
        op(
            &mut p,
            Op::AddSend {
                track: vox,
                to: room,
                level_db: 0.0,
                pre: true,
            },
        );
        {
            let t = p.track_mut(vox).unwrap();
            t.output = Some(group);
            t.volume_db = -6.0;
            t.pan = -0.5;
            t.mute = true;
            t.phase = true;
        }
        {
            let t = p.track_mut(drone).unwrap();
            t.solo = true;
            t.fx[1].bypass = true;
        }
        op(
            &mut p,
            Op::AddClip {
                track: drone,
                clip: Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start: 4.0,
                    name: "notes".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        looped: None,
                        len: 4.0,
                        takes: vec![MidiTake {
                            notes: vec![
                                Note(0.0, 1.0, 60, 100, 0),
                                Note(0.5, 0.25, 64, 90, 1),
                                Note(3.5, 2.0, 67, 80, 0),
                            ],
                            cc: vec![
                                CcLane {
                                    cc: 74,
                                    key: None,
                                    points: vec![(0.0, 0.0), (1.0, 1.0)],
                                },
                                CcLane {
                                    cc: CC_PITCHBEND,
                                    key: None,
                                    points: vec![(2.0, 0.0)],
                                },
                            ],
                        }],
                    },
                },
            },
        );
        op(
            &mut p,
            Op::AddClip {
                track: vox,
                clip: Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: 0,
                    start: 10.0,
                    name: "take 1".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Audio {
                        frames: 96000,
                        takes: vec![AudioTake {
                            file: "media/rec-001.wav".into(),
                            src: 24000,
                        }],
                        fade_in: 480,
                        fade_out: 4800,
                        gain_db: -6.0,
                        fade_curve: 0,
                        looped: None,
                        ext: Default::default(),
                    },
                },
            },
        );
        p.markers.push(Marker {
            color: None,
            id: 90,
            name: "drop".into(),
            beat: 6.0,
        });
        p.parts.push(Part {
            id: 91,
            name: "INTRO".into(),
            start: 0.0,
            end: 8.0,
            hold: true,
            change: Change::Bar,
            fade_ms: 0,
            color: 0,
        });
        p.songs.push(Song {
            id: 92,
            name: "Night Drive".into(),
            start: 0.0,
            end: 16.0,
            key: String::new(),
            color: 0,
        });
        p
    }

    // 1.19 editx
    #[test]
    fn project_notes_go_out_as_reapers_project_notes() {
        let mut p = project();
        assert!(!render(&p).contains("<NOTES"));
        p.notes = "Tuning: D standard\nTo do: vocals".into();
        let out = render(&p);
        assert!(out.contains("  <NOTES 0 2\n    |Tuning: D standard\n    |To do: vocals\n  >\n"));
        let root = parse(&out);
        assert_eq!(root.kids("NOTES").len(), 1);
    }

    #[test]
    fn a_tempo_ramp_is_a_linear_envelope_point() {
        let mut p = project();
        p.time.tempo[0].ramp = true;
        let root = parse(&render(&p));
        let env = &root.kids("TEMPOENVEX")[0];
        let pts = env.lines_of("PT");
        // 120 -> 60 over 8 beats: linear shape (0) at 0, square after.
        assert_eq!(pts[0][3], "0");
        assert_eq!(pts[1][3], "1");
        // 8 beats gliding 120 -> 60 take 8 ln 2 s (about 5.545).
        let secs: f64 = pts[1][1].parse().unwrap();
        assert!((secs - 8.0 * std::f64::consts::LN_2).abs() < 1e-3, "{secs}");
    }

    /// A meter change in the middle of a ramp keeps the ramp's shape
    /// (1.5.0): the point is linear and carries the tempo reached there.
    #[test]
    fn a_meter_change_inside_a_ramp_keeps_it_gliding() {
        let mut p = project();
        p.time.tempo[0].ramp = true;
        p.time.meter = vec![
            MeterPoint {
                beat: 0.0,
                num: 4,
                den: 4,
            },
            MeterPoint {
                beat: 4.0,
                num: 3,
                den: 4,
            },
        ];
        let root = parse(&render(&p));
        let pts = root.kids("TEMPOENVEX")[0].lines_of("PT");
        // 0 (ramp), beat 4 (meter, still ramping), beat 8 (60, a step).
        assert_eq!(pts.len(), 3, "{pts:?}");
        assert_eq!(pts[1][3], "0");
        assert_eq!(pts[1][4], (3 + 4 * 65536).to_string());
        assert_eq!(pts[1][2], "90");
        assert_eq!(pts[2][3], "1");
    }

    #[test]
    fn the_project_parses_back() {
        let p = project();
        let text = render(&p);
        let root = parse(&text);
        assert_eq!(root.name(), "REAPER_PROJECT");
        assert_eq!(root.line("TEMPO").unwrap(), vec!["TEMPO", "120", "4", "4"]);
        // Tempo and meter changes: 0, beat 8 (tempo, 4 s), beat 16 (meter,
        // 4 s + 8 beats at 60 = 12 s).
        let env = &root.kids("TEMPOENVEX")[0];
        let pts = env.lines_of("PT");
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[1][1..3], ["4".to_string(), "60".to_string()]);
        assert_eq!(pts[2][1], "12");
        assert_eq!(pts[2][4], (6 + 8 * 65536).to_string());
        // A marker and a region (start and end).
        let marks = root.lines_of("MARKER");
        assert_eq!(marks.len(), 5);
        assert_eq!(marks[0][2..], ["3", "drop", "0"]);
        assert_eq!(marks[1][2..], ["0", "INTRO", "1"]);
        assert_eq!(marks[2][1..], ["2", "4", "", "1"]);
        // The song as a region of its own.
        assert_eq!(marks[3][1..], ["3", "0", "SONG Night Drive", "1"]);
        assert_eq!(marks[4][1..], ["3", "12", "", "1"]);
        // Master FX.
        assert_eq!(root.kids("MASTERFXLIST")[0].kids("CLAP").len(), 1);
        // Tracks.
        let tracks = root.kids("TRACK");
        assert_eq!(tracks.len(), 4);
        let names: Vec<String> = tracks
            .iter()
            .map(|t| t.line("NAME").unwrap()[1].clone())
            .collect();
        assert_eq!(names, vec!["DRONE", "VOX", "ROOM", "GROUP"]);
        // DRONE: soloed, instrument first, three plugins, the EQ bypassed.
        let drone = tracks[0];
        assert_eq!(
            drone.line("MUTESOLO").unwrap(),
            vec!["MUTESOLO", "0", "2", "0"]
        );
        let chain = &drone.kids("FXCHAIN")[0];
        let fx = chain.kids("CLAP");
        assert_eq!(fx.len(), 3);
        assert_eq!(fx[0].head[1], "CLAP: NIRUDRONE (NIRUX)");
        assert_eq!(
            fx[0].head[2],
            crate::plugins::find("nirudrone").unwrap().clap_id
        );
        assert!(fx[1].head[1].contains("NIRUTAPE"));
        let bypass: Vec<String> = chain
            .lines_of("BYPASS")
            .iter()
            .map(|w| w[1].clone())
            .collect();
        assert_eq!(bypass, vec!["0", "0", "1"]);
        // The state is the kit's state text in base64.
        let st = &fx[0].kids("STATE")[0];
        let b64: String = st.lines.concat();
        let want = crate::plugins::find("nirudrone").unwrap().default_state();
        assert_eq!(b64, base64(want.as_bytes()));
        assert_eq!(drone.line("MAINSEND").unwrap()[1], "1");
        // VOX: into GROUP (no main send), -6 dB, pan, mute, phase.
        let vox = tracks[1];
        assert_eq!(vox.line("MAINSEND").unwrap()[1], "0");
        let vp = vox.line("VOLPAN").unwrap();
        assert!((vp[1].parse::<f32>().unwrap() - 0.501187).abs() < 1e-4);
        assert_eq!(vp[2], "-0.5");
        assert_eq!(vox.line("MUTESOLO").unwrap()[1], "1");
        assert_eq!(vox.line("IPHASE").unwrap()[1], "1");
        assert!(vox.kids("FXCHAIN").is_empty());
        // ROOM gets two sends: DRONE post fader at -6 dB, VOX pre fader.
        let room = tracks[2].lines_of("AUXRECV");
        assert_eq!(room.len(), 2);
        assert_eq!(room[0][1..3], ["0".to_string(), "0".to_string()]);
        assert!((room[0][3].parse::<f32>().unwrap() - 0.501187).abs() < 1e-4);
        assert_eq!(room[1][1..3], ["1".to_string(), "3".to_string()]);
        // GROUP gets VOX's output.
        let group = tracks[3].lines_of("AUXRECV");
        assert_eq!(group.len(), 1);
        assert_eq!(group[0][1], "1");
        // Items: every FX and item counted.
        assert_eq!(root.all("CLAP").len(), 5);
        assert_eq!(root.all("ITEM").len(), 2);
        // The audio item: beat 10 is 4 s + 2 s; 2 s long; offset 0.5 s.
        let it = &vox.kids("ITEM")[0];
        assert_eq!(it.line("POSITION").unwrap()[1], "6");
        assert_eq!(it.line("LENGTH").unwrap()[1], "2");
        assert_eq!(it.line("SOFFS").unwrap()[1], "0.5");
        assert_eq!(it.line("FADEIN").unwrap()[2], "0.01");
        assert_eq!(it.line("FADEOUT").unwrap()[2], "0.1");
        assert!((it.line("VOLPAN").unwrap()[3].parse::<f32>().unwrap() - 0.501187).abs() < 1e-4);
        let src = &it.kids("SOURCE")[0];
        assert_eq!(src.head[1], "WAVE");
        assert_eq!(src.line("FILE").unwrap()[1], "media/rec-001.wav");
    }

    #[test]
    fn midi_items_have_their_events() {
        let p = project();
        let root = parse(&render(&p));
        let drone = root.kids("TRACK")[0];
        let it = &drone.kids("ITEM")[0];
        // Beat 4 at 120 BPM is 2 s; 4 beats: 2 s at 120 to beat 8.
        assert_eq!(it.line("POSITION").unwrap()[1], "2");
        assert_eq!(it.line("LENGTH").unwrap()[1], "2");
        let src = &it.kids("SOURCE")[0];
        assert_eq!(src.head[1], "MIDI");
        assert_eq!(
            src.line("HASDATA").unwrap(),
            vec!["HASDATA", "1", "960", "QN"]
        );
        let e = src.lines_of("E");
        // Absolute ticks and messages.
        let mut at = 0u64;
        let ev: Vec<(u64, String)> = e
            .iter()
            .map(|w| {
                at += w[1].parse::<u64>().unwrap();
                (at, w[2..].join(" "))
            })
            .collect();
        let want: Vec<(u64, &str)> = vec![
            (0, "b0 4a 00"),
            (0, "90 3c 64"),
            (480, "91 40 5a"),
            (720, "81 40 00"),
            (960, "80 3c 00"),
            (960, "b0 4a 7f"),
            (1920, "e0 00 40"),
            (3360, "90 43 50"),
            // Cut at the clip's end, then all notes off.
            (3840, "80 43 00"),
            (3840, "b0 7b 00"),
        ];
        let got: Vec<(u64, &str)> = ev.iter().map(|(t, s)| (*t, s.as_str())).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn write_puts_it_in_the_project_folder() {
        let d = crate::export::tests::tmp("rpp");
        let p = project();
        let path = write(&p, &d).unwrap();
        assert_eq!(path, d.join("Ensamverk_01.RPP"));
        let text = std::fs::read_to_string(&path).unwrap();
        let root = parse(&text);
        assert_eq!(root.kids("TRACK").len(), 4);
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.6.2 folders
    #[test]
    fn folders_go_out_as_reaper_folders() {
        use crate::ops::{apply, Op};
        let mut p = Project::new("f");
        for n in ["KICK", "OH L", "OH R", "VOX"] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: n.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let id = |p: &Project, n: &str| p.tracks.iter().find(|t| t.name == n).unwrap().id;
        let (l, r) = (id(&p, "OH L"), id(&p, "OH R"));
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![l, r],
                name: "OH".into(),
                index: None,
            },
        )
        .unwrap();
        let (k, oh) = (id(&p, "KICK"), id(&p, "OH"));
        apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![k, oh],
                name: "DRUMS".into(),
                index: None,
            },
        )
        .unwrap();
        let root = parse(&render(&p));
        let tr = root.kids("TRACK");
        let isbus: Vec<String> = tr
            .iter()
            .map(|t| t.line("ISBUS").unwrap()[1..].join(" "))
            .collect();
        // DRUMS, KICK, OH, OH L, OH R (closes OH and DRUMS), VOX.
        assert_eq!(isbus, ["1 1", "0 0", "1 1", "0 0", "2 -2", "0 0"]);
        // Parent sends, no receives on the folders for their own tracks.
        for t in &tr[1..5] {
            assert_eq!(t.line("MAINSEND").unwrap()[1], "1");
        }
        assert!(tr[0].lines_of("AUXRECV").is_empty());
        assert!(tr[2].lines_of("AUXRECV").is_empty());
    }

    #[test]
    fn helpers() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(quote("a b"), "\"a b\"");
        assert_eq!(quote("say \"hi\""), "'say \"hi\"'");
        assert_eq!(quote("it's \"x\""), "`it's \"x\"`");
        assert_eq!(f(2.0), "2");
        assert_eq!(f(0.5), "0.5");
        assert_eq!(f(-0.0), "0");
        // Free time: 60 BPM, no envelope.
        let mut p = Project::new("free");
        p.time.mode = TimeMode::Free;
        let root = parse(&render(&p));
        assert_eq!(root.line("TEMPO").unwrap()[1], "60");
        assert!(root.kids("TEMPOENVEX").is_empty());
        assert!(root.kids("TRACK").is_empty());
    }
}
