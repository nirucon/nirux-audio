//! Prints a hash of the drone engine's output for many old-style settings
//! (the first 30 parameters at random, everything added since 2.0 at its
//! default) with notes, bends, chokes, all notes off, the host's
//! transport and odd block sizes, through both `Engine::new` (NIRUDRONE)
//! and `Engine::new_dry` (NIRUDAMB's drone). Run it on two versions and
//! compare: equal lines mean bit for bit the same sound.
//!   cargo run --release -p nirudrone --example compat
use niruaudio::engines::drone::dsp::Rng;
use niruaudio::engines::drone::engine::Engine;
use niruaudio::engines::drone::params::PARAMS;
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;
/// The parameters NIRUDRONE 1.x had.
const OLD: usize = 30;

fn note(offset: u32, kind: NoteKind) -> Note {
    Note {
        offset,
        kind,
        channel: 0,
    }
}

fn fnv(h: &mut u64, x: f32) {
    for b in x.to_bits().to_le_bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x1000_0000_01b3);
    }
}

fn main() {
    for case in 0..48u32 {
        let mut rng = Rng::new(case * 7919 + 13);
        let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
        for (i, p) in PARAMS.iter().enumerate().take(OLD) {
            v[i] = p.sanitize(p.min + (p.max - p.min) * rng.unit());
        }
        // Mostly audible settings, some long and some short.
        v[7] = 10.0 + 3000.0 * rng.unit();
        v[8] = 50.0 + 6000.0 * rng.unit();
        v[29] = 0.0;
        for dry in [false, true] {
            let mut e = if dry {
                Engine::new_dry(SR)
            } else {
                Engine::new(SR)
            };
            let secs = 14.0;
            let n = (secs * SR) as usize;
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            let mut pos = 0usize;
            let mut blk = 0usize;
            let keys = [
                36 + (rng.unit() * 24.0) as u8,
                43 + (rng.unit() * 24.0) as u8,
                48 + (rng.unit() * 24.0) as u8,
            ];
            let playing = case % 3 != 0;
            while pos < n {
                let len = [64usize, 333, 512, 17, 1024, 97][blk % 6].min(n - pos);
                let mut notes = Vec::new();
                let at = |s: f32| (s * SR) as usize;
                let mut ev = |t: usize, k: NoteKind| {
                    if t >= pos && t < pos + len {
                        notes.push(note((t - pos) as u32, k));
                    }
                };
                ev(
                    at(0.1),
                    NoteKind::On {
                        key: keys[0],
                        velocity: 0.9,
                    },
                );
                ev(
                    at(0.6),
                    NoteKind::On {
                        key: keys[1],
                        velocity: 0.6,
                    },
                );
                ev(
                    at(1.5),
                    NoteKind::On {
                        key: keys[2],
                        velocity: 1.0,
                    },
                );
                ev(at(3.0), NoteKind::Bend(0.4));
                ev(at(5.0), NoteKind::Bend(-0.2));
                ev(
                    at(6.0),
                    NoteKind::Off {
                        key: keys[1],
                        velocity: 0.0,
                    },
                );
                ev(at(7.0), NoteKind::Choke { key: keys[2] });
                ev(
                    at(8.0),
                    NoteKind::On {
                        key: keys[1] + 5,
                        velocity: 0.7,
                    },
                );
                ev(
                    at(9.5),
                    NoteKind::AllOff {
                        sound: case % 2 == 0,
                    },
                );
                ev(
                    at(11.0),
                    NoteKind::On {
                        key: keys[0],
                        velocity: 0.8,
                    },
                );
                ev(
                    at(12.5),
                    NoteKind::Off {
                        key: keys[0],
                        velocity: 0.0,
                    },
                );
                let t = Transport {
                    playing,
                    tempo: 97.0,
                    beats: playing.then_some(3.0 + pos as f64 / SR as f64 * 97.0 / 60.0),
                    ..Default::default()
                };
                let mut l = vec![0.0f32; len];
                let mut r = vec![0.0f32; len];
                e.process(&v, &t, &notes, &mut l, &mut r);
                for (a, b) in l.iter().zip(&r) {
                    fnv(&mut h, *a);
                    fnv(&mut h, *b);
                }
                pos += len;
                blk += 1;
            }
            println!("{case:2} {} {h:016x}", if dry { "dry" } else { "fx " });
        }
    }
    // The factory presets: a chord held 20 s, then 8 s of tail.
    for text in nirudrone::FACTORY {
        let p = niruaudio::preset::parse_preset(&PARAMS, text, true);
        let mut e = Engine::new(SR);
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let n = (28.0 * SR) as usize;
        let mut pos = 0;
        while pos < n {
            let len = 480.min(n - pos);
            let mut notes = Vec::new();
            for k in [41u8, 48, 53] {
                if pos == 0 {
                    notes.push(note(
                        0,
                        NoteKind::On {
                            key: k,
                            velocity: 0.8,
                        },
                    ));
                }
                let off = (20.0 * SR) as usize;
                if off >= pos && off < pos + len {
                    notes.push(note(
                        (off - pos) as u32,
                        NoteKind::Off {
                            key: k,
                            velocity: 0.0,
                        },
                    ));
                }
            }
            let mut l = vec![0.0f32; len];
            let mut r = vec![0.0f32; len];
            e.process(&p.values, &Transport::default(), &notes, &mut l, &mut r);
            for (a, b) in l.iter().zip(&r) {
                fnv(&mut h, *a);
                fnv(&mut h, *b);
            }
            pos += len;
        }
        println!("preset {:24} {h:016x}", p.name);
    }
}
