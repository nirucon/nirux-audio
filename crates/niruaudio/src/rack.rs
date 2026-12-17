//! An offline rack for listening renders (feature `snap`): one plugin
//! with a factory preset and settings, run block by block with a song
//! transport, notes in and out as plain text files. A program can link
//! only one plugin (each exports the same entry points), so a chain of
//! plugins is rendered in steps: notes to a file, the file through an
//! instrument to a WAV, the WAV through an effect.
use crate::param::find;
use crate::plugin::{new_shared, Context, Note, NoteKind, Plugin, Transport};
use crate::preset::parse_preset;
use crate::shared::Shared;
use std::path::Path;
use std::sync::Arc;

pub const BLOCK: usize = 256;

/// Stereo audio, left and right.
pub type Stereo = (Vec<f32>, Vec<f32>);
/// Notes at sample times.
pub type Timed = Vec<(u64, Note)>;

pub struct Unit<P: Plugin> {
    pub p: P,
    pub s: Arc<Shared>,
    pub sr: f32,
}

impl<P: Plugin> Unit<P> {
    /// `preset` by name ("" for the defaults), then `set` as key=value.
    pub fn new(sr: f32, preset: &str, set: &[String]) -> Self {
        let s = new_shared::<P>();
        let params = P::params();
        let mut values: Vec<f32> = params.iter().map(|p| p.default).collect();
        let mut data = None;
        if !preset.is_empty() {
            let p = P::factory_presets()
                .iter()
                .map(|t| parse_preset(params, t, true))
                .find(|p| p.name == preset)
                .unwrap_or_else(|| panic!("no preset {preset}"));
            values = p.values.clone();
            data = p.data.clone();
        }
        for kv in set {
            let (k, v) = kv
                .split_once('=')
                .unwrap_or_else(|| panic!("{kv}: key=value"));
            let i = find(params, k).unwrap_or_else(|| panic!("no parameter {k}"));
            values[i] = params[i].parse(v).unwrap_or_else(|| panic!("{k} = {v}"));
        }
        s.apply(&values, "rack", false);
        if let (Some(d), true) = (data, P::presets_load_data()) {
            s.set_data_hex(&d);
        }
        let p = P::new(sr, BLOCK, s.clone());
        Unit { p, s, sr }
    }

    /// Set one value (key=value) as the host would.
    pub fn set(&self, kv: &str) {
        let params = P::params();
        let (k, v) = kv.split_once('=').unwrap();
        let i = find(params, k).unwrap();
        self.s.set(i, params[i].parse(v).unwrap());
    }

    pub fn run(&mut self, tr: Transport, notes: &[Note], l: &mut [f32], r: &mut [f32]) {
        let vals = self.s.snapshot();
        let ctx = Context {
            transport: tr,
            shared: &self.s,
            sample_rate: self.sr,
            notes,
            block_offset: 0,
            sidechain: None,
        };
        self.p.process(&vals, &ctx, l, r);
    }

    pub fn take_notes(&mut self, out: &mut Vec<Note>) {
        out.clear();
        self.p.take_notes(&mut |n| out.push(n));
    }

    /// Render `secs` with `input` (silence past its end), `events` at
    /// their sample times, the transport playing for `play_secs` at
    /// `bpm`; `hook(sample, unit)` runs before every block. Returns the
    /// audio and the notes the plugin sent (at sample times).
    pub fn render(
        &mut self,
        input: Option<&Stereo>,
        events: &[(u64, Note)],
        secs: f32,
        play_secs: f32,
        bpm: f64,
        mut hook: impl FnMut(usize, &Self),
    ) -> (Stereo, Timed) {
        let n = (secs * self.sr) as usize;
        let play = (play_secs * self.sr) as usize;
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        if let Some((il, ir)) = input {
            let m = il.len().min(n);
            l[..m].copy_from_slice(&il[..m]);
            r[..m].copy_from_slice(&ir[..m]);
        }
        let mut next = 0;
        let mut notes = Vec::with_capacity(1024);
        let mut sent = Vec::new();
        let mut out = Vec::with_capacity(1024);
        let mut at = 0;
        while at < n {
            let b = BLOCK.min(n - at);
            hook(at, self);
            notes.clear();
            while next < events.len() && (events[next].0 as usize) < at + b {
                let (t, nt) = events[next];
                notes.push(Note {
                    offset: (t as usize).saturating_sub(at) as u32,
                    ..nt
                });
                next += 1;
            }
            let tr = transport(at < play, bpm, at, self.sr);
            self.run(tr, &notes, &mut l[at..at + b], &mut r[at..at + b]);
            self.take_notes(&mut out);
            for nt in &out {
                sent.push((at as u64 + nt.offset as u64, *nt));
            }
            at += b;
        }
        ((l, r), sent)
    }
}

pub fn transport(playing: bool, bpm: f64, at: usize, sr: f32) -> Transport {
    Transport {
        offline: true,
        playing,
        tempo: bpm,
        beats: Some(at as f64 / sr as f64 * bpm / 60.0),
        tsig: Some((4, 4)),
        bar_start: None,
    }
}

/// Notes as text, a line each: "SAMPLE CHANNEL on|off KEY VELOCITY".
pub fn write_events(path: &Path, ev: &[(u64, Note)]) {
    let mut s = String::new();
    for (t, n) in ev {
        match n.kind {
            NoteKind::On { key, velocity } => {
                s.push_str(&format!("{t} {} on {key} {velocity:.4}\n", n.channel))
            }
            NoteKind::Off { key, .. } => s.push_str(&format!("{t} {} off {key} 0\n", n.channel)),
            _ => {}
        }
    }
    std::fs::write(path, s).unwrap();
}

pub fn read_events(path: &Path) -> Vec<(u64, Note)> {
    let text = std::fs::read_to_string(path).unwrap();
    let mut v = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 5 {
            continue;
        }
        let key: u8 = f[3].parse().unwrap();
        let vel: f32 = f[4].parse().unwrap();
        let kind = if f[2] == "on" {
            NoteKind::On { key, velocity: vel }
        } else {
            NoteKind::Off { key, velocity: 0.0 }
        };
        v.push((
            f[0].parse().unwrap(),
            Note {
                offset: 0,
                channel: f[1].parse().unwrap(),
                kind,
            },
        ));
    }
    v.sort_by_key(|e| e.0);
    v
}

/// A standard MIDI file (format 0, 960 ticks a quarter).
pub fn write_midi(path: &Path, ev: &[(u64, Note)], bpm: f64, sr: f32) {
    let per_sample = bpm / 60.0 / sr as f64 * 960.0;
    let mut d = vec![0u8, 0xff, 0x51, 3];
    d.extend_from_slice(&((60_000_000.0 / bpm) as u32).to_be_bytes()[1..]);
    let vlq = |mut v: u32, out: &mut Vec<u8>| {
        let mut buf = vec![(v & 0x7f) as u8];
        v >>= 7;
        while v > 0 {
            buf.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        buf.reverse();
        out.extend_from_slice(&buf);
    };
    let mut last = 0u32;
    for (t, n) in ev {
        let (st, a, b) = match n.kind {
            NoteKind::On { key, velocity } => (
                0x90,
                key,
                (velocity * 127.0).round().clamp(1.0, 127.0) as u8,
            ),
            NoteKind::Off { key, .. } => (0x80, key, 0),
            _ => continue,
        };
        let tick = ((*t as f64 * per_sample) as u32).max(last);
        vlq(tick - last, &mut d);
        last = tick;
        d.extend_from_slice(&[st | (n.channel & 15), a, b]);
    }
    d.extend_from_slice(&[0, 0xff, 0x2f, 0]);
    let mut f = b"MThd".to_vec();
    f.extend_from_slice(&6u32.to_be_bytes());
    f.extend_from_slice(&[0, 0, 0, 1, 0x03, 0xc0]);
    f.extend_from_slice(b"MTrk");
    f.extend_from_slice(&(d.len() as u32).to_be_bytes());
    f.extend_from_slice(&d);
    std::fs::write(path, f).unwrap();
}

/// A stereo 32-bit float WAV (no level change: for the steps between).
pub fn write_wav(path: &Path, sr: f32, l: Vec<f32>, r: Vec<f32>) {
    std::fs::write(path, crate::wav::write(sr as u32, 32, true, &[l, r])).unwrap();
}

pub fn read_wav(path: &Path) -> (f32, Vec<f32>, Vec<f32>) {
    let w = crate::wav::parse(&std::fs::read(path).unwrap()).unwrap();
    let l = w.channels[0].clone();
    let r = w.channels.get(1).cloned().unwrap_or_else(|| l.clone());
    (w.sample_rate as f32, l, r)
}

/// Command-line helpers: positional arguments and `key=value` settings
/// (an `@SECONDS:key=value` setting is applied at that time instead).
pub fn split_args(args: &[String]) -> (Vec<String>, Vec<String>, Vec<(f32, String)>) {
    let mut pos = Vec::new();
    let mut set = Vec::new();
    let mut at = Vec::new();
    for a in args {
        if let Some(rest) = a.strip_prefix('@') {
            let (t, kv) = rest.split_once(':').unwrap();
            at.push((t.parse().unwrap(), kv.to_string()));
        } else if a.contains('=') {
            set.push(a.clone());
        } else {
            pos.push(a.clone());
        }
    }
    (pos, set, at)
}

/// The `rack` example of every plugin that takes part in a listening
/// render:
///
/// ```text
/// rack PRESET SECS PLAY_SECS BPM OUT.wav [IN.wav] [EVENTS.txt]
///      [notes=NOTES.txt] [midi=NOTES.mid] [key=value ...] [@SECONDS:key=value ...]
/// ```
///
/// PRESET is a factory preset name ("-" for the defaults); the transport
/// plays for PLAY_SECS of SECS at BPM. An IN.wav is the audio input, an
/// EVENTS.txt the notes in; `notes=` and `midi=` keep the notes the
/// plugin sent.
pub fn cli<P: Plugin>() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (pos, set, at) = split_args(&args);
    let mut notes_out = None;
    let mut midi_out = None;
    let mut values = Vec::new();
    for kv in set {
        if let Some(p) = kv.strip_prefix("notes=") {
            notes_out = Some(p.to_string());
        } else if let Some(p) = kv.strip_prefix("midi=") {
            midi_out = Some(p.to_string());
        } else {
            values.push(kv);
        }
    }
    let [preset, secs, play, bpm, out, rest @ ..] = &pos[..] else {
        eprintln!("usage: PRESET SECS PLAY_SECS BPM OUT.wav [IN.wav] [EVENTS.txt] [key=value ...]");
        std::process::exit(2);
    };
    let mut input = None;
    let mut events = Vec::new();
    let mut sr = 48000.0;
    for f in rest {
        if f.ends_with(".wav") {
            let (s, l, r) = read_wav(Path::new(f));
            sr = s;
            input = Some((l, r));
        } else {
            events = read_events(Path::new(f));
        }
    }
    let preset = if preset == "-" { "" } else { preset.as_str() };
    let mut u = Unit::<P>::new(sr, preset, &values);
    let (secs, play, bpm): (f32, f32, f64) = (
        secs.parse().unwrap(),
        play.parse().unwrap(),
        bpm.parse().unwrap(),
    );
    let mut todo: Vec<(usize, String)> = at
        .into_iter()
        .map(|(t, kv)| ((t * sr) as usize, kv))
        .collect();
    todo.sort_by_key(|t| t.0);
    let ((l, r), sent) = u.render(input.as_ref(), &events, secs, play, bpm, |s, unit| {
        while let Some((t, kv)) = todo.first() {
            if *t > s {
                break;
            }
            unit.set(kv);
            todo.remove(0);
        }
    });
    write_wav(Path::new(out), sr, l, r);
    if let Some(p) = notes_out {
        write_events(Path::new(&p), &sent);
    }
    if let Some(p) = midi_out {
        write_midi(Path::new(&p), &sent, bpm, sr);
    }
}
