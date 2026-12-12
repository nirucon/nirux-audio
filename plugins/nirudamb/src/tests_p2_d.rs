//! Regression tests for the 0.19 audit's phase 2 items 7 (Space rooms),
//! 9 (the Drone tick and the scene-change bursts) and 16 (the fuzz tail).
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::tests::{defaults, instance};
use crate::tests_fix::patch;
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

fn secs(s: f64) -> usize {
    (s * SR as f64) as usize
}

fn host(bpm: f64, beats: f64) -> Transport {
    Transport {
        offline: false,
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        tsig: None,
        bar_start: None,
    }
}

fn stopped() -> Transport {
    Transport {
        offline: false,
        playing: false,
        tempo: 120.0,
        beats: Some(0.0),
        tsig: None,
        bar_start: None,
    }
}

fn on(key: u8, velocity: f32) -> Note {
    Note {
        offset: 0,
        kind: NoteKind::On { key, velocity },
        channel: 0,
    }
}

/// `n` samples in blocks of 512 on a playing host at the patch tempo,
/// `ev` at the start.
fn play(p: &mut NiruDamb, v: &[f32], ev: &[Note], n: usize) -> (Vec<f32>, Vec<f32>) {
    let bpm = v[TEMPO] as f64;
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    while pos < n {
        let end = (pos + 512).min(n);
        let e: &[Note] = if pos == 0 { ev } else { &[] };
        let t = host(bpm, pos as f64 / SR as f64 * bpm / 60.0);
        p.damb
            .process(v, &t, e, &mut l[pos..end], &mut r[pos..end], &mut []);
        pos = end;
    }
    (l, r)
}

/// The largest second difference in `x[a..b]` against the 99.9th
/// percentile there: about 1.5 for a smooth sound, much more for a
/// one-sample tick.
fn tick_ratio(x: &[f32], a: usize, b: usize) -> f32 {
    let mut d: Vec<f32> = (a.max(2)..b)
        .map(|i| (x[i] - 2.0 * x[i - 1] + x[i - 2]).abs())
        .collect();
    d.sort_by(|p, q| p.partial_cmp(q).unwrap());
    let top = d[d.len() - 1];
    top / d[d.len() * 999 / 1000].max(1e-9)
}

// ------------------------------------------------------------ item 9

/// The Drone on channel 1 of Init ticked at about 25 s: Evolve lifted the
/// strip's Drive off zero and the shaper (not the identity even at the
/// lowest drive) switched in on one sample. It fades in now.
#[test]
fn evolve_lifting_the_drive_off_zero_does_not_tick() {
    if !RELEASE_BUILD {
        return;
    }
    for name in ["Init", "Ring of Saturn"] {
        let mut p = instance(SR);
        let v = if name == "Init" {
            defaults()
        } else {
            patch(&p, name)
        };
        let chord: Vec<Note> = [36u8, 43, 48, 55, 60].iter().map(|k| on(*k, 0.8)).collect();
        let (l, r) = play(&mut p, &v, &chord, secs(26.0));
        for x in [&l, &r] {
            let q = tick_ratio(x, secs(23.5), secs(26.0));
            // 0.19.1: 7.2 (Init) and 7.1 (Ring of Saturn).
            assert!(q < 3.0, "{name}: a tick {q:.1} times the loudest edges");
        }
    }
}

/// The same, quickly: Drive raised from 0 by hand on a held chord. The
/// difference it makes grows from nothing (0.19.1: a step on the first
/// sample, the shaper switched in whole).
#[test]
fn the_strip_drive_fades_in_from_zero() {
    let mut v = defaults();
    for c in 1..CHANNELS {
        v[ch(c, C_MUTE)] = 1.0;
    }
    v[ch(0, C_EVOLVE)] = 0.0;
    let chord: Vec<Note> = [36u8, 48, 55, 60].iter().map(|k| on(*k, 1.0)).collect();
    let mut outs = Vec::new();
    for drive in [0.0, 2.0] {
        let mut p = instance(SR);
        let (mut l, _) = play(&mut p, &v, &chord, secs(2.0));
        let mut v2 = v.clone();
        v2[ch(0, C_DRIVE)] = drive;
        l.extend(play(&mut p, &v2, &[], secs(0.5)).0);
        outs.push(l);
    }
    let d: Vec<f32> = outs[1][secs(2.0) - 1..]
        .iter()
        .zip(&outs[0][secs(2.0) - 1..])
        .map(|(b, a)| b - a)
        .collect();
    assert_eq!(d[0], 0.0);
    let amp = d.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let first = d[..secs(0.005)]
        .windows(2)
        .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    eprintln!("drive difference: {amp:.5}, largest step in the first 5 ms {first:.6}");
    assert!(amp > 1e-3, "the drive did nothing");
    assert!(
        first < 0.02 * amp,
        "a step of {first:.5} as the drive comes in (it grows to {amp:.5})"
    );
}

/// Scene morphs moved mutes the wrong way round: a scene that unmuted a
/// channel let it in only as the morph ended and the next scene, muting
/// it, cut it off at once (a short burst at 15 s in Dead Satellite and
/// Reactor Floor, scenes 7.5 s apart). Unmutes come at the start of the
/// morph, mutes at its end.
#[test]
fn a_scene_unmutes_as_its_morph_starts_and_mutes_as_it_ends() {
    let mut p = instance(SR);
    let mut v = patch(&p, "Reactor Floor");
    let bpm = v[TEMPO] as f64;
    let morph_s = MORPH_BEATS[v[MORPH] as usize] * 60.0 / bpm;
    assert!(morph_s > 1.0);
    let c5 = ch(4, C_MUTE);
    play(&mut p, &v, &[on(48, 0.8)], secs(0.5));
    assert_eq!(p.shared.get(c5), 1.0, "channel 5 starts muted");
    // Scene 2 unmutes channel 5.
    v[SCENE] = 1.0;
    play(&mut p, &v, &[], secs(0.1));
    assert_eq!(p.shared.get(c5), 0.0, "unmuted as the morph starts");
    play(&mut p, &v, &[], secs(morph_s));
    // Scene 3 mutes it again: only once the morph is done.
    v[SCENE] = 2.0;
    play(&mut p, &v, &[], secs(0.5 * morph_s));
    assert_eq!(p.shared.get(c5), 0.0, "still playing half way");
    play(&mut p, &v, &[], secs(0.5 * morph_s + 0.5));
    assert_eq!(p.shared.get(c5), 1.0, "muted as the morph ends");
}

// ------------------------------------------------------------ item 7

/// A room chosen before the loader has made it: 0.19 faded Space out at
/// once and stayed silent until the room arrived (tens of ms, many
/// blocks when rendering faster than real time). The room playing now
/// plays on until the new one is there, then the usual short change.
#[test]
fn a_room_chosen_before_it_is_made_does_not_leave_space_silent() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[SPACE] = 1.0;
    v[SPACE_MIX] = 100.0;
    let wait_for = |p: &mut NiruDamb, v: &[f32], kind: usize| {
        // The loader reads the values the editor and the host see.
        p.shared.apply(v, "test", false);
        for _ in 0..2000 {
            if p.damb.hand_rooms() & (1 << (kind - 1)) != 0
                && !p.damb.master.x.space_busy()
                && p.damb.master.x.has_space()
            {
                return;
            }
            play(p, v, &[], 256);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("room {kind} never arrived");
    };
    wait_for(&mut p, &v, 1);
    play(&mut p, &v, &[on(48, 0.8)], secs(1.0));
    assert!(p.damb.master.x.space_level() > 0.9);
    // Room 4 has not been made yet (the loader waits two seconds before
    // making the rooms nobody chose).
    if p.damb.hand_rooms() & (1 << 3) != 0 {
        eprintln!("room 4 was made already: the test proves nothing here");
    }
    v[SPACE] = 4.0;
    p.shared.apply(&v, "test", false);
    let mut quiet = 0usize;
    let mut worst = 0usize;
    for _ in 0..3000 {
        play(&mut p, &v, &[], 256);
        if p.damb.master.x.space_level() < 0.01 {
            quiet += 1;
            worst = worst.max(quiet);
        } else {
            quiet = 0;
        }
        if p.damb.hand_rooms() & (1 << 3) != 0
            && !p.damb.master.x.space_busy()
            && p.damb.master.x.space_level() > 0.9
        {
            break;
        }
    }
    assert!(p.damb.master.x.space_level() > 0.9, "room 4 never came in");
    // The change itself: a fade out and in, a block or two near silence.
    assert!(worst <= 3, "Space silent for {worst} blocks of 256");
}

/// The rooms nobody chose are made in the background after a while.
#[test]
fn the_other_rooms_are_made_in_the_background() {
    let mut p = instance(SR);
    let v = defaults();
    for _ in 0..1000 {
        if p.damb.hand_rooms() == 0b1111 {
            return;
        }
        play(&mut p, &v, &[], 512);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("rooms made: {:04b}", p.damb.hand_rooms());
}

// ----------------------------------------------------------- item 16

/// A host reset is a hard flush: silence from the next block, with notes
/// on a long release and the reverb and Space ringing.
#[test]
fn a_host_reset_silences_at_once() {
    let mut p = instance(SR);
    let mut v = patch(&p, "Cathedral Breath");
    for c in 0..CHANNELS {
        v[ch(c, C_RELEASE)] = 60000.0;
    }
    let chord: Vec<Note> = [36u8, 48, 55].iter().map(|k| on(*k, 0.9)).collect();
    let (l, _) = play(&mut p, &v, &chord, secs(2.0));
    assert!(l[secs(1.9)..].iter().any(|x| x.abs() > 1e-3));
    niruaudio::plugin::Plugin::reset(&mut p);
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    p.damb.process(&v, &stopped(), &[], &mut l, &mut r, &mut []);
    let pk = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(pk < 1e-6, "{pk} after a reset");
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, a: usize, b: usize) -> usize {
        a + (self.next() % (b - a + 1) as u64) as usize
    }
}

/// The audio gate's fuzz, in short: random settings, notes, controllers
/// and input, then the defaults, all notes off and silence with the
/// transport stopped. It rings out within its declared tail. (The gate's
/// warning, still -31 dBFS 8 s later, was PULSE: on by default, it played
/// the pattern a random patch change had loaded, with the gate's playing
/// transport. The gate now listens with the transport stopped, for the
/// plugin's declared tail.)
#[test]
fn after_random_settings_it_rings_out_within_its_declared_tail() {
    let seeds: &[u64] = if RELEASE_BUILD { &[1, 3, 8] } else { &[1] };
    for &seed in seeds {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut p = instance(SR);
        let mut v = defaults();
        let n = secs(4.0);
        let (mut l, mut r) = (vec![0.0f32; 4096], vec![0.0f32; 4096]);
        let mut offs: Vec<(usize, u8)> = Vec::new();
        let mut pos = 0;
        let mut tail = 0.0f32;
        while pos < n {
            let len = ((2.0f32.powf(rng.f() * 12.0)) as usize)
                .clamp(1, 4096)
                .min(n - pos);
            let mut ev = Vec::new();
            for _ in 0..3 {
                let i = rng.range(0, COUNT - 1);
                if PARAMS[i].automatable {
                    v[i] = PARAMS[i].sanitize(PARAMS[i].from_normalized(rng.f()));
                }
            }
            let key = rng.range(0, 127) as u8;
            ev.push(on(key, rng.f()));
            offs.push((pos + rng.range(1, 20000), key));
            if rng.f() < 0.2 {
                for kind in [
                    NoteKind::Bend(rng.f() * 2.0 - 1.0),
                    NoteKind::Cc(1, rng.f()),
                    NoteKind::Cc(64, if rng.f() < 0.5 { 0.0 } else { 1.0 }),
                ] {
                    ev.push(Note {
                        offset: 0,
                        kind,
                        channel: 0,
                    });
                }
            }
            offs.retain(|(at, k)| {
                let due = *at < pos + len;
                if due {
                    ev.push(Note {
                        offset: 0,
                        kind: NoteKind::Off {
                            key: *k,
                            velocity: 0.0,
                        },
                        channel: 0,
                    });
                }
                !due
            });
            for i in 0..len {
                l[i] = rng.f() * 2.0 - 1.0;
                r[i] = rng.f() * 2.0 - 1.0;
            }
            let t = host(120.0, pos as f64 / SR as f64 * 2.0);
            p.damb
                .process(&v, &t, &ev, &mut l[..len], &mut r[..len], &mut []);
            // The host sees what the instrument set itself (keyswitches).
            for i in 0..COUNT {
                v[i] = p.shared.get(i);
            }
            tail = tail.max(p.damb.tail_s());
            pos += len;
        }
        let v = defaults();
        let mut ev = vec![
            Note {
                offset: 0,
                kind: NoteKind::Cc(64, 0.0),
                channel: 0,
            },
            Note {
                offset: 0,
                kind: NoteKind::AllOff { sound: false },
                channel: 0,
            },
        ];
        for key in 0..128u8 {
            ev.push(Note {
                offset: 0,
                kind: NoteKind::Off { key, velocity: 0.0 },
                channel: 0,
            });
        }
        let quiet = (tail.max(p.damb.tail_s()) + 2.0).clamp(8.0, 75.0);
        let blocks = secs(quiet as f64) / 512;
        let mut end = 0.0f32;
        let mut calm = 0;
        for b in 0..blocks {
            l[..512].fill(0.0);
            r[..512].fill(0.0);
            let e: &[Note] = if b == 0 { &ev } else { &[] };
            p.damb
                .process(&v, &stopped(), e, &mut l[..512], &mut r[..512], &mut []);
            end = l[..512]
                .iter()
                .chain(&r[..512])
                .fold(0.0f32, |m, x| m.max(x.abs()));
            // Two seconds below -100 dBFS: it has rung out.
            calm = if end < 1e-5 { calm + 512 } else { 0 };
            if calm > secs(2.0) {
                break;
            }
        }
        assert!(
            end < 1e-3,
            "seed {seed}: {:.0} dBFS {quiet:.0} s after the fuzz",
            20.0 * end.max(1e-9).log10()
        );
    }
}
