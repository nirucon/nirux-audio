//! A listening pack: every factory preset played offline to a WAV file.
//!   cargo run --release -p nirusvartsynth --example listen -- OUTDIR
//!
//! Each file is 75 s: the bed (D2 and A2) from the start, a slow melody
//! above it for 24 s, then the bed alone while the hall rings out and the
//! ghost (where the preset has one) brings a phrase back. Plus
//! `00-macros.wav`, the defaults with each macro swept up and down in
//! turn, and `00-pads.wav`, the pads (Strike, Freeze, Omen, objects).
#[path = "common/audition.rs"]
mod audition;
use audition::*;
use niruaudio::plugin::NoteKind;
use nirusvartsynth::params::*;
use nirusvartsynth::FACTORY;

fn piece() -> Vec<(f32, NoteKind)> {
    let mut v = bed_events();
    v.extend(melody_events(25.0));
    v
}

fn slug(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "listen".into());
    std::fs::create_dir_all(&out).expect("out dir");
    let presets: Vec<_> = FACTORY
        .iter()
        .map(|t| niruaudio::preset::parse_preset(&PARAMS, t, true))
        .collect();
    std::thread::scope(|sc| {
        for chunk in presets.chunks(presets.len().div_ceil(8)) {
            let out = &out;
            sc.spawn(move || {
                for p in chunk {
                    let k = presets_index(&p.name);
                    let (l, r) = render(&p.values, &piece(), 75.0);
                    let f = format!("{out}/{:02}-{}.wav", k + 1, slug(&p.name));
                    std::fs::write(&f, wav(&l, &r)).expect("write");
                    println!(
                        "{f}  {:.1} LUFS  peak {:.1} dBFS",
                        lufs(&l, &r),
                        20.0 * peak(&l, &r).max(1e-9).log10()
                    );
                }
            });
        }
        // The macros, one after another, on the defaults.
        let out = &out;
        sc.spawn(move || {
            let secs = 8 * 8;
            let mut e = nirusvartsynth::engine::Engine::new(SR);
            let mut v = defaults();
            let n = (SR as usize) * secs;
            let (mut ol, mut or) = (Vec::with_capacity(n), Vec::with_capacity(n));
            let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
            let ev: Vec<(usize, NoteKind)> = piece()
                .into_iter()
                .chain((1..5).flat_map(|k| {
                    melody_events(25.0)
                        .into_iter()
                        .map(move |(t, x)| (t + 24.0 * k as f32, x))
                }))
                .map(|(t, x)| ((t * SR) as usize, x))
                .collect();
            let mut done = 0;
            let t = niruaudio::plugin::Transport::default();
            while done < n {
                let m = 512.min(n - done);
                let s = done as f32 / SR;
                let which = ((s / 8.0) as usize).min(7);
                let u = (s % 8.0) / 8.0;
                v = defaults()
                    .into_iter()
                    .enumerate()
                    .map(|(i, d)| {
                        if i == which {
                            100.0 * (std::f32::consts::PI * u).sin()
                        } else {
                            d
                        }
                    })
                    .collect();
                v[OUTPUT] = -2.0;
                let notes: Vec<_> = ev
                    .iter()
                    .filter(|x| x.0 >= done && x.0 < done + m)
                    .map(|x| note((x.0 - done) as u32, x.1))
                    .collect();
                e.process(&v, &t, &notes, &mut l[..m], &mut r[..m]);
                e.take_sets(|_, _| {});
                ol.extend_from_slice(&l[..m]);
                or.extend_from_slice(&r[..m]);
                done += m;
            }
            std::fs::write(format!("{out}/00-macros.wav"), wav(&ol, &or)).expect("write");
            let _ = v;
        });
        sc.spawn(move || {
            // The pads: Strike, Freeze on and off, Omen twice, objects.
            let mut ev = bed_events();
            ev.extend(melody_events(12.0));
            let pad = |t: f32, key: u8| (t, NoteKind::On { key, velocity: 0.9 });
            let mut padv: Vec<(f32, u8)> =
                vec![(4.0, 37), (8.0, 38), (16.0, 38), (20.0, 40), (30.0, 40)];
            for k in 0..8u8 {
                padv.push((40.0 + 3.0 * k as f32, 44 + k));
            }
            let mut e = nirusvartsynth::engine::Engine::new(SR);
            let v = defaults();
            let n = (SR * 66.0) as usize;
            let (mut ol, mut or) = (Vec::with_capacity(n), Vec::with_capacity(n));
            let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
            let t = niruaudio::plugin::Transport::default();
            let mut done = 0;
            while done < n {
                let m = 512.min(n - done);
                let mut notes: Vec<_> = ev
                    .iter()
                    .map(|(t, x)| ((t * SR) as usize, *x))
                    .filter(|x| x.0 >= done && x.0 < done + m)
                    .map(|x| note((x.0 - done) as u32, x.1))
                    .collect();
                for (t, key) in &padv {
                    let at = (t * SR) as usize;
                    if at >= done && at < done + m {
                        let mut nt = note((at - done) as u32, pad(*t, *key).1);
                        nt.channel = 9;
                        notes.push(nt);
                    }
                }
                notes.sort_by_key(|x| x.offset);
                // The engine keeps its own changes (pads) until the host
                // confirms them; here they are confirmed at once.
                let mut vv = v.clone();
                for (i, x) in e.vals.iter().enumerate() {
                    vv[i] = *x;
                }
                e.process(&vv, &t, &notes, &mut l[..m], &mut r[..m]);
                e.take_sets(|_, _| {});
                ol.extend_from_slice(&l[..m]);
                or.extend_from_slice(&r[..m]);
                done += m;
            }
            std::fs::write(format!("{out}/00-pads.wav"), wav(&ol, &or)).expect("write");
        });
    });
}

fn presets_index(name: &str) -> usize {
    FACTORY
        .iter()
        .position(|t| niruaudio::preset::parse_preset(&PARAMS, t, true).name == name)
        .unwrap_or(0)
}
