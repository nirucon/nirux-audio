//! The listening set (development only): one riff per voice and tuning,
//! played by the bassist from MIDI, dry DI, 24-bit WAV at 48 kHz.
//!   cargo run --release -p nirubass --example listen -- OUT_DIR
//! Every riff is the same figure, moved to the tuning: the open low
//! string, a hammer-on, a slide up to the octave, a bend, a fifth double
//! stop, a palm muted run and a dead note, then the low string left
//! ringing. The fretless and the pick voices play it the same way.
use niruaudio::plugin::{Note, NoteKind};
use nirubass::engine::Engine;
use nirubass::params::*;
use nirubass::perform::*;
use nirubass::play::Bassist;
use nirubass::voices::VOICES;

const SR: f32 = 48000.0;
const BPM: f32 = 76.0;

fn beat(b: f32) -> usize {
    (b * 60.0 / BPM * SR) as usize
}

fn riff(low: u8) -> Vec<(usize, NoteKind)> {
    let mut n = Vec::new();
    let on = |n: &mut Vec<(usize, NoteKind)>, at: f32, len: f32, key: u8, vel: f32| {
        n.push((beat(at), NoteKind::On { key, velocity: vel }));
        n.push((beat(at + len), NoteKind::Off { key, velocity: 0.0 }));
    };
    // Bar 1: the open string twice, a hammer-on from the 1st to the 3rd fret.
    on(&mut n, 0.0, 0.9, low, 0.9);
    on(&mut n, 1.0, 0.9, low, 0.7);
    on(&mut n, 2.0, 0.6, low + 1, 0.8);
    on(&mut n, 2.5, 1.4, low + 3, 0.7);
    // Bar 2: a slide from the 5th fret up to the octave, with a bend.
    on(&mut n, 4.0, 1.0, low + 5, 0.85);
    n.push((
        beat(4.9),
        NoteKind::On {
            key: 90,
            velocity: 0.8,
        },
    ));
    on(&mut n, 4.95, 2.0, low + 12, 0.8);
    n.push((
        beat(5.1),
        NoteKind::Off {
            key: 90,
            velocity: 0.0,
        },
    ));
    n.push((beat(6.0), NoteKind::Bend(0.5)));
    n.push((beat(6.6), NoteKind::Bend(0.0)));
    // Bar 3: a fifth double stop, then palm muted eighths.
    on(&mut n, 8.0, 1.8, low, 0.9);
    on(&mut n, 8.0, 1.8, low + 7, 0.8);
    n.push((
        beat(10.0),
        NoteKind::On {
            key: 84,
            velocity: 0.8,
        },
    ));
    for i in 0..4 {
        on(
            &mut n,
            10.0 + 0.5 * i as f32,
            0.4,
            low,
            0.75 + 0.05 * (i % 2) as f32,
        );
    }
    n.push((
        beat(11.95),
        NoteKind::Off {
            key: 84,
            velocity: 0.0,
        },
    ));
    // Bar 4: a dead note, then the low string rings out.
    on(&mut n, 12.0, 0.3, low + 3, 5.0 / 127.0);
    on(&mut n, 12.5, 3.0, low, 1.0);
    n.sort_by_key(|e| e.0);
    n
}

fn main() {
    let out = std::path::PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "nirubass-listen".into()),
    );
    std::fs::create_dir_all(&out).expect("out dir");
    for (vi, voice) in VOICES.iter().enumerate() {
        for t in Tuning::ALL {
            let strings = if t == Tuning::E { 4 } else { 5 };
            let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
            v[VOICE] = vi as f32;
            v[TUNING] = t.index() as f32;
            v[STRINGS] = if strings == 5 { 1.0 } else { 0.0 };
            let l = Layout::new(t, strings);
            let notes = riff(l.open_key(0));
            let len = beat(17.0);
            let mut e = Engine::new(SR, Box::new(Bassist::new(SR)));
            let mut left = vec![0.0f32; len];
            let mut right = vec![0.0f32; 256];
            let mut buf = Vec::with_capacity(64);
            let mut pos = 0;
            while pos < len {
                let n = 256.min(len - pos);
                buf.clear();
                for &(at, kind) in &notes {
                    if at >= pos && at < pos + n {
                        buf.push(Note {
                            offset: (at - pos) as u32,
                            kind,
                            channel: 0,
                        });
                    }
                }
                e.process(&v, &buf, &mut left[pos..pos + n], &mut right[..n]);
                pos += n;
            }
            let peak = left.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let name = format!(
                "{:02}-{}-{}-{}str.wav",
                vi + 1,
                voice.name.to_ascii_lowercase().replace(' ', "-"),
                t.name().replace('#', "sharp").to_ascii_lowercase(),
                strings
            );
            let wav = niruaudio::wav::write(SR as u32, 24, false, &[left.clone(), left]);
            std::fs::write(out.join(&name), wav).expect("write");
            println!("{name}: peak {:.1} dBFS", 20.0 * peak.max(1e-9).log10());
        }
    }
}
