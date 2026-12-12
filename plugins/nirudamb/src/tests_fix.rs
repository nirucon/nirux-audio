//! Regression tests for the 0.19.0 audit's findings (0.19.1 and on).
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::tests::instance;
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;

fn secs(s: f64) -> usize {
    (s * SR as f64) as usize
}

/// A factory patch by name: its values, with its data line applied.
pub(crate) fn patch(p: &NiruDamb, name: &str) -> Vec<f32> {
    let t = FACTORY
        .iter()
        .find(|t| t.contains(&format!("name = \"{name}\"")))
        .unwrap_or_else(|| panic!("no patch {name}"));
    let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
    p.shared.apply(&pr.values, &pr.name, false);
    if let Some(d) = &pr.data {
        p.shared.set_data_hex(d);
    }
    pr.values.clone()
}

pub(crate) fn patch_names() -> Vec<String> {
    FACTORY
        .iter()
        .map(|t| niruaudio::preset::parse_preset(&PARAMS, t, true).name)
        .collect()
}

fn host(bpm: f64, beats: f64) -> Transport {
    Transport {
        offline: false,
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        ..Default::default()
    }
}

/// Audit 1 (critical): Shimmer Down's feedback ran away in Grain
/// Reliquary and Backward Liturgy (the bus fell to -100 dB after about
/// 12 s, then to digital zero). Every patch held as a chord for 60 s
/// stays finite and never goes silent (Live Input plays the audio input,
/// silent here, and is left out), and the shimmer loop decays once the
/// notes are let go.
#[test]
fn every_patch_held_60s_stays_alive() {
    let _alone = crate::tests::alone();
    let names: Vec<String> = patch_names()
        .into_iter()
        .filter(|n| n != "Live Input")
        .collect();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(12);
    let chunks: Vec<Vec<String>> = (0..threads)
        .map(|t| names.iter().skip(t).step_by(threads).cloned().collect())
        .collect();
    let fails: Vec<String> = std::thread::scope(|s| {
        let hs: Vec<_> = chunks
            .iter()
            .map(|chunk| {
                s.spawn(move || {
                    let mut fails = Vec::new();
                    for name in chunk {
                        if let Some(f) = hold_60s(name) {
                            fails.push(f);
                        }
                    }
                    fails
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(fails.is_empty(), "{fails:#?}");
}

/// Holds a five-note chord for 60 s with the host transport running:
/// None when the patch stays finite and audible all the way.
fn hold_60s(name: &str) -> Option<String> {
    let mut p = instance(SR);
    let v = patch(&p, name);
    let bpm = v[TEMPO] as f64;
    let bs = 512;
    let mut l = vec![0.0; bs];
    let mut r = vec![0.0; bs];
    let mut pos = 0;
    let mut win_pk = 0.0f32;
    let mut win_n = 0;
    let mut quietest = f32::MAX;
    while pos < secs(60.0) {
        let mut ev = Vec::new();
        if pos == 0 {
            for (k, vel) in [(36u8, 0.8f32), (43, 0.7), (48, 0.7), (55, 0.6), (60, 0.6)] {
                ev.push(Note {
                    offset: 0,
                    kind: NoteKind::On {
                        key: k,
                        velocity: vel,
                    },
                    channel: 0,
                });
            }
        }
        let tsec = pos as f64 / SR as f64;
        p.damb.process(
            &v,
            &host(bpm, tsec * bpm / 60.0),
            &ev,
            &mut l,
            &mut r,
            &mut [],
        );
        if l.iter().chain(&r).any(|s| !s.is_finite()) {
            return Some(format!("{name}: non-finite at {tsec:.1} s"));
        }
        win_pk = l.iter().chain(&r).fold(win_pk, |a, s| a.max(s.abs()));
        win_n += bs;
        if win_n >= secs(1.0) {
            if tsec > 3.0 {
                quietest = quietest.min(win_pk);
            }
            win_pk = 0.0;
            win_n = 0;
        }
        pos += bs;
    }
    let db = 20.0 * quietest.max(1e-9).log10();
    // A held chord: never below -50 dBFS in any second after the first 3.
    (db < -50.0).then(|| format!("{name}: a second at {db:.1} dBFS while held"))
}

/// Held 40 s and let go: per second peaks (dBFS) of the main out.
fn shimmer_run(v: &[f32]) -> Vec<f32> {
    let mut p = instance(SR);
    let _ = patch(&p, "Grain Reliquary");
    let bs = 256;
    let mut l = vec![0.0; bs];
    let mut r = vec![0.0; bs];
    let mut pos = 0;
    let mut out = Vec::new();
    let mut win = 0.0f32;
    let mut wn = 0;
    let keys = [36u8, 43, 48, 55, 60];
    while pos < secs(90.0) {
        let tsec = pos as f64 / SR as f64;
        let mut ev = Vec::new();
        for k in keys {
            let kind = if pos == 0 {
                NoteKind::On {
                    key: k,
                    velocity: 0.9,
                }
            } else if pos == secs(40.0) / bs * bs {
                NoteKind::Off {
                    key: k,
                    velocity: 0.0,
                }
            } else {
                continue;
            };
            ev.push(Note {
                offset: 0,
                kind,
                channel: 0,
            });
        }
        p.damb
            .process(v, &host(90.0, tsec * 1.5), &ev, &mut l, &mut r, &mut []);
        assert!(
            l.iter().chain(&r).all(|s| s.is_finite()),
            "non-finite at {tsec:.1}"
        );
        win = l.iter().chain(&r).fold(win, |a, s| a.max(s.abs()));
        wn += bs;
        if wn >= secs(1.0) {
            out.push(20.0 * win.max(1e-9).log10());
            win = 0.0;
            wn = 0;
        }
        pos += bs;
    }
    out
}

/// The shimmer loop pushed to 100: held it stays up, let go it decays
/// (the loop's limiter never holds it up). With the longest reverb and
/// the most return as well it stays bounded and still falls.
#[test]
fn shimmer_loop_is_bounded_and_decays() {
    let p = instance(SR);
    let mut v = patch(&p, "Grain Reliquary");
    v[SHIMMER] = 100.0;
    let a = shimmer_run(&v);
    let held = a[3..39].iter().cloned().fold(f32::MAX, f32::min);
    eprintln!(
        "shimmer 100: quietest held second {held:.1} dBFS, 45 s after release {:.1} dBFS",
        a[84]
    );
    assert!(held > -40.0, "held chord fell to {held:.1} dBFS");
    assert!(
        a[84] < -60.0,
        "still {:.1} dBFS 45 s after the release",
        a[84]
    );
    v[REVERB_DECAY] = 30000.0;
    v[REVERB_RETURN] = 150.0;
    let b = shimmer_run(&v);
    let held = b[3..39].iter().cloned().fold(f32::MAX, f32::min);
    eprintln!(
        "shimmer 100, 30 s decay, return 150: held {held:.1}, after release {:.1} then {:.1} dBFS",
        b[45], b[84]
    );
    assert!(held > -40.0, "held chord fell to {held:.1} dBFS");
    assert!(
        b[84] < b[45] - 15.0,
        "the tail does not fall: {:.1} then {:.1}",
        b[45],
        b[84]
    );
}

pub(crate) fn pulse_only() -> Vec<f32> {
    let mut v = crate::tests::defaults();
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = 1.0;
    }
    v[P_RUN] = 1.0;
    v[P_HUMAN] = 0.0;
    v[P_SWING] = 0.0;
    v[P_SEND_A] = 0.0;
    v[P_SEND_B] = 0.0;
    v[P_LEVEL] = -6.0;
    v
}

pub(crate) fn set_pattern(p: &NiruDamb, pat: usize, text: &str) {
    let w = crate::pulse::pattern_words(text).unwrap();
    let b = crate::pulse::pattern_base(pat);
    for (i, x) in w.iter().enumerate() {
        p.shared.data_set(b + i, *x);
    }
}

pub(crate) fn hits(p: &NiruDamb, voice: usize) -> Vec<u64> {
    p.damb
        .pulse
        .log
        .iter()
        .filter(|h| h.1 == voice)
        .map(|h| h.0)
        .collect()
}

/// A small repeatable jitter in [-1, 1).
fn jitter(k: u64) -> f64 {
    let mut x = k.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5bd1_e995;
    x ^= x >> 29;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 32;
    (x % 2_000_000) as f64 / 1_000_000.0 - 1.0
}

/// How the app followed MIDI clock in 0.19.0: the song position was the
/// tick count at the block's start (it stood still between ticks).
struct OldFollow {
    ticks: u64,
}

/// Plays PULSE (sixteenths on voice 4) from a simulated MIDI clock: ticks
/// at `bpm` with up to `jit_ms` of jitter, Start before the first; the app
/// renders a block when its time has come and hands the engine what came
/// in during the last one (`crate::clockin::ClockIn`, or the 0.19.0 way).
/// Returns the hits (samples) and the expected sixteenths (samples).
fn clock_run(bpm: f64, block: usize, jit_ms: f64, old: bool, secs_: f64) -> (Vec<u64>, Vec<f64>) {
    let mut p = instance(SR);
    p.damb.standalone = true;
    set_pattern(&p, 0, "res=1/16 v4=4444444444444444");
    let v = pulse_only();
    let mut l = vec![0.0; block];
    let mut r = vec![0.0; block];
    let tick_ns = 60e9 / bpm / 24.0;
    // The first tick 100 ms in (Start just before it).
    let t_first = 100e6;
    let n = secs(secs_);
    let block_ns = block as f64 * 1e9 / SR as f64;
    let mut follow = crate::clockin::ClockIn::new();
    let mut oldf = OldFollow { ticks: 0 };
    let mut started = false;
    let mut k: u64 = 0;
    let mut pos = 0;
    while pos < n {
        // The callback for this block runs when the block before it has
        // played: events up to now came in during the last block.
        let now = (pos + block) as f64 * 1e9 / SR as f64;
        if !started && now >= t_first - 1e6 {
            follow.message([0xfa, 0, 0], (t_first - 1e6) as u64);
            started = true;
        }
        loop {
            let tk = t_first + k as f64 * tick_ns + jit_ms * 1e6 * jitter(k);
            if tk > now {
                break;
            }
            follow.message([0xf8, 0, 0], tk as u64);
            if started {
                oldf.ticks = k + 1;
            }
            k += 1;
        }
        let t = if old {
            let bpm_m = follow.bpm();
            Transport {
                offline: false,
                playing: bpm_m > 0.0,
                tempo: bpm_m,
                beats: (bpm_m > 0.0).then_some(oldf.ticks.saturating_sub(1) as f64 / 24.0),
                ..Default::default()
            }
        } else {
            match follow.block((now - block_ns) as u64, block, SR, v[TEMPO] as f64) {
                Some((b, tempo)) => Transport {
                    offline: false,
                    playing: true,
                    tempo,
                    beats: Some(b),
                    ..Default::default()
                },
                None => Transport {
                    offline: false,
                    playing: false,
                    tempo: 0.0,
                    beats: None,
                    ..Default::default()
                },
            }
        };
        if t.playing {
            p.damb.process(&v, &t, &[], &mut l, &mut r, &mut []);
        } else {
            // Before the clock starts: PULSE waits (no hits counted).
            let stop = Transport {
                offline: false,
                playing: false,
                tempo: bpm,
                beats: Some(0.0),
                ..Default::default()
            };
            let mut q = v.clone();
            q[P_RUN] = 0.0;
            p.damb.process(&q, &stop, &[], &mut l, &mut r, &mut []);
        }
        pos += block;
    }
    let step = 6.0 * tick_ns * SR as f64 / 1e9;
    let first = t_first * SR as f64 / 1e9;
    let want: Vec<f64> = (0..)
        .map(|i| first + i as f64 * step)
        .take_while(|s| *s < n as f64 - 2.0 * block as f64)
        .collect();
    (hits(&p, 3), want)
}

/// Each expected sixteenth matched to one hit: (missing, extra, worst
/// error in ms; the first beat, while the tempo is learnt, is left out of
/// the worst and returned last).
fn clock_score(h: &[u64], want: &[f64]) -> (usize, usize, f64, f64) {
    let tol = 0.03 * SR as f64;
    let mut used = vec![false; h.len()];
    let mut missing = 0;
    let mut worst = 0.0f64;
    let mut first = 0.0f64;
    for (wi, w) in want.iter().enumerate() {
        let best = h
            .iter()
            .enumerate()
            .filter(|(i, _)| !used[*i])
            .map(|(i, x)| (i, (*x as f64 - w).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match best {
            Some((i, e)) if e <= tol => {
                used[i] = true;
                if wi < 4 {
                    first = first.max(e);
                } else {
                    worst = worst.max(e);
                }
            }
            _ => missing += 1,
        }
    }
    let last = want.last().copied().unwrap_or(0.0) + tol;
    let extra = h
        .iter()
        .enumerate()
        .filter(|(i, x)| !used[*i] && (**x as f64) < last)
        .count();
    let ms = 1000.0 / SR as f64;
    (missing, extra, worst * ms, first * ms)
}

/// Audit 2: the app follows MIDI clock between ticks. At buffers of 64,
/// 256 and 1024 samples (and a tick jitter of 0.5 ms) every sixteenth is
/// heard once, within a millisecond of its tick. The 0.19.0 way (the tick
/// count at a block's start) doubles or loses hits and is off by up to a
/// block: the same check fails on it.
#[test]
fn midi_clock_follow_hits_every_step_once() {
    for (bpm, block) in [
        (120.0, 64usize),
        (120.0, 256),
        (120.0, 1024),
        (90.0, 256),
        (174.0, 128),
    ] {
        let (h, want) = clock_run(bpm, block, 0.5, false, 8.0);
        let (missing, extra, worst, first) = clock_score(&h, &want);
        eprintln!(
            "MIDI clock {bpm} BPM, block {block}: {} hits for {} steps, {missing} missing, {extra} extra, worst {worst:.2} ms (first beat {first:.2} ms)",
            h.len(),
            want.len()
        );
        assert_eq!((missing, extra), (0, 0), "{bpm} BPM block {block}");
        assert!(worst < 1.0, "{bpm} BPM block {block}: {worst:.2} ms off");
        // The clock only ticks from Start: the first beat runs on the
        // patch's tempo until two ticks came.
        assert!(
            first < 3.0,
            "{bpm} BPM block {block}: first beat {first:.2} ms off"
        );
        let (h, want) = clock_run(bpm, block, 0.5, true, 8.0);
        let (m0, e0, w0, f0) = clock_score(&h, &want);
        eprintln!(
            "  0.19.0 follow: {m0} missing, {e0} extra, worst {:.2} ms",
            w0.max(f0)
        );
        assert!(m0 + e0 > 0 || w0 >= 1.0, "the old follow passes?");
    }
}

/// Stop, Song Position Pointer and Continue: PULSE goes on from the
/// pointer's sixteenth, on the first tick after Continue.
#[test]
fn midi_clock_song_position_and_continue() {
    let mut c = crate::clockin::ClockIn::new();
    let tick = 60e9 / 120.0 / 24.0;
    c.message([0xfa, 0, 0], 0);
    for k in 0..48u64 {
        c.message([0xf8, 0, 0], 1_000_000 + (k as f64 * tick) as u64);
    }
    let (b, _) = c
        .block(1_000_000 + (47.5 * tick) as u64, 64, SR, 100.0)
        .unwrap();
    assert!((b - 47.5 / 24.0).abs() < 0.01, "{b}");
    c.message([0xfc, 0, 0], 2_000_000_000);
    assert!(c.block(2_100_000_000, 64, SR, 100.0).is_none());
    // Bar 3 (sixteenth 32, beat 8).
    c.message([0xf2, 32, 0], 2_200_000_000);
    c.message([0xfb, 0, 0], 2_300_000_000);
    assert!(
        c.block(2_300_000_000, 64, SR, 100.0).is_none(),
        "waits for a tick"
    );
    let t0 = 2_310_000_000u64;
    for k in 0..4u64 {
        c.message([0xf8, 0, 0], t0 + (k as f64 * tick) as u64);
    }
    let (b, tempo) = c.block(t0 + (3.0 * tick) as u64, 64, SR, 100.0).unwrap();
    assert!((b - (8.0 + 3.0 / 24.0)).abs() < 0.01, "{b}");
    assert!((tempo - 120.0).abs() < 120.0 * 0.09, "{tempo}");
    // Blocks run on without a gap or a step back.
    let mut last = b + 64.0 * tempo / 60.0 / SR as f64;
    for i in 1..50u64 {
        let (b, tempo) = c
            .block(t0 + (3.0 * tick) as u64 + i * 1_333_333, 64, SR, 100.0)
            .unwrap();
        assert!((b - last).abs() < 1e-9, "block {i}: {b} after {last}");
        last = b + 64.0 * tempo / 60.0 / SR as f64;
    }
}

/// Runs blocks until `done` holds (the loader works on its own thread).
fn run_until(p: &mut NiruDamb, what: &str, mut done: impl FnMut(&NiruDamb) -> bool) {
    let mut l = vec![0.0; 512];
    let mut r = vec![0.0; 512];
    let t0 = std::time::Instant::now();
    while !done(p) {
        assert!(t0.elapsed().as_secs() < 20, "timed out: {what}");
        let v = p.shared.snapshot();
        p.damb
            .process(&v, &Transport::default(), &[], &mut l, &mut r, &mut []);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Audit 3: `nirudamb --set FILE` opened the last session (or the factory
/// patch) and kept it; the set's first patch never loaded. Now the set's
/// first patch plays and the session is not loaded.
#[test]
fn app_set_list_opens_its_first_patch() {
    let dir = std::env::temp_dir().join(format!("nd-fix-set-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let set = dir.join("gig.nset");
    std::fs::write(
        &set,
        crate::live::write_set("Gig", &["Ossuary Rite".into(), "Whiteout".into()]),
    )
    .unwrap();
    // A session that is Blood Altar.
    let s0 = niruaudio::plugin::new_shared::<NiruDamb>();
    let p0 = instance(SR);
    let ba = patch(&p0, "Blood Altar");
    s0.apply(&ba, "Blood Altar", false);
    let session = niruaudio::plugin::save_state::<NiruDamb>(&s0);
    let want = {
        let p = instance(SR);
        patch(&p, "Ossuary Rite")
    };
    let differs: Vec<usize> = (0..COUNT)
        .filter(|&i| i != PATCH && !PARAMS[i].keep && (want[i] - ba[i]).abs() > 1e-3)
        .collect();
    assert!(!differs.is_empty());

    let shared = niruaudio::plugin::new_shared::<NiruDamb>();
    let first = crate::app_start(&shared, Some(&session), set.to_str());
    assert!(first);
    let mut p = NiruDamb::new(SR, 1024, shared.clone());
    p.damb.standalone = false;
    if first {
        p.damb.load_on_bank = Some(0);
    }
    run_until(&mut p, "the set's first patch", |p| {
        p.damb.bank.as_ref().is_some_and(|b| b.name == "Gig")
            && differs
                .iter()
                .all(|&i| (p.damb.vals[i] - want[i]).abs() < 1e-3)
    });
    assert_eq!(shared.get(PATCH), 0.0);

    // Without a set list the session is what plays.
    let shared = niruaudio::plugin::new_shared::<NiruDamb>();
    assert!(!crate::app_start(&shared, Some(&session), None));
    assert!(differs
        .iter()
        .all(|&i| (shared.get(i) - ba[i]).abs() < 1e-3));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Audit 5: a note held on a MIDI keyboard that is unplugged never got
/// its note-off and played on. The app now lets go of every key (and the
/// pedal) a port held once the port leaves the list.
#[test]
fn unplugged_device_lets_its_notes_go() {
    use crate::routing::{route_block, SlotMasks, SlotNotes};
    let mut p = instance(SR);
    p.damb.standalone = true;
    let v = patch(&p, "Init");
    let masks = SlotMasks::new();
    masks.set_present([1u16, 2].into_iter());
    let mut held = SlotNotes::default();
    let mut notes = Vec::new();
    let mut block = |p: &mut NiruDamb,
                     held: &mut SlotNotes,
                     input: &[(u16, [u8; 3])],
                     masks: &SlotMasks|
     -> f32 {
        let mut l = [0.0f32; 256];
        let mut r = [0.0f32; 256];
        let mut pending: Vec<(Note, u16)> = Vec::new();
        for (slot, d) in input {
            held.message(*slot, *d);
            pending.push((Note::from_midi(0, *d).unwrap(), *slot));
        }
        held.release_gone(masks.present(), |n, s| pending.push((n, s)));
        route_block(&mut pending, masks, &mut notes, &mut p.damb);
        p.damb
            .process(&v, &Transport::default(), &notes, &mut l, &mut r, &mut []);
        l.iter().chain(&r).fold(0.0f32, |a, s| a.max(s.abs()))
    };
    // Slot 2 holds C3 and E3 with the pedal down; slot 1 holds G3.
    block(
        &mut p,
        &mut held,
        &[
            (2, [0x90, 48, 100]),
            (2, [0x90, 52, 100]),
            (2, [0xb0, 64, 127]),
            (1, [0x90, 55, 90]),
        ],
        &masks,
    );
    for _ in 0..40 {
        block(&mut p, &mut held, &[], &masks);
    }
    assert!(p.damb.key_held(48) && p.damb.key_held(52) && p.damb.key_held(55));
    // Slot 2 unplugged.
    masks.set_present([1u16].into_iter());
    block(&mut p, &mut held, &[], &masks);
    assert!(
        !p.damb.key_held(48) && !p.damb.key_held(52),
        "the unplugged keyboard's notes stick"
    );
    assert!(p.damb.key_held(55), "the other keyboard's note goes on");
    // Its sound dies away (the pedal was lifted too): Init's release.
    let mut last = 0.0f32;
    for i in 0..(secs(12.0) / 256) {
        last = block(
            &mut p,
            &mut held,
            if i == 0 { &[(1, [0x80, 55, 0])] } else { &[] },
            &masks,
        );
    }
    assert!(last < 1e-3, "still {last} after 12 s");
}

/// Audit 6: the octave and velocity under KEYS ("C3 V100") sat under the
/// octave buttons, and the key map's lane names were about 6 px. The label
/// has a line of its own and the names fit their groups at 7 px or more,
/// on MIX and LIVE.
#[test]
fn keymap_text_is_clear_of_the_buttons_and_readable() {
    use niruaudio::gui::canvas::{Face, Fonts, R};
    let mut fonts = Fonts::new();
    for (what, r) in [
        ("MIX", R::new(12.0, 400.0, 980.0 - 24.0 - 24.0, 70.0)),
        (
            "LIVE",
            crate::ui::live_keymap(R::new(0.0, 0.0, 980.0 - 48.0, 470.0)),
        ),
    ] {
        let km = crate::ui2::keymap_layout(r);
        // The label: 9 px text, its baseline 4 px above the buttons.
        let base = km.down.y - 4.0;
        let top = base - 9.0 * 0.78;
        assert!(
            top >= km.toggle.bottom(),
            "{what}: the label runs into KEYS"
        );
        assert!(
            base <= km.down.y && base <= km.up.y,
            "{what}: the label runs into - and +"
        );
        assert!(km.lanes.h >= 22.0, "{what}: lanes {}", km.lanes.h);
        for (name, w) in crate::ui2::lane_groups(&km) {
            let tw = fonts.width(Face::Mono, 7.0, name, 0.0);
            assert!(tw <= w - 2.0, "{what}: {name} is {tw} px wide in {w}");
        }
    }
}

/// The F1 sheet never leaves a heading at the bottom of a column (0.20's
/// new lines put "PULSE" there), in the plugin and in the app.
#[test]
fn help_headings_never_end_a_column() {
    for app in [false, true] {
        let lines = crate::ui2::help_lines(app);
        let starts = crate::ui2::help_starts(&lines, 3);
        for &b in &starts {
            assert!(
                b > 0 && !lines[b - 1].starts_with('#'),
                "app {app}: heading {:?} ends a column",
                lines[b - 1]
            );
        }
        // Every column fits in the sheet (the body under its title): the
        // lines tighten a little when needed, never below 85 %.
        let k = crate::ui2::help_scale(&lines, &starts);
        assert!(k >= 0.85, "app {app}: the sheet is too full ({k})");
        let mut from = 0;
        for &b in starts.iter().chain(std::iter::once(&lines.len())) {
            let h = crate::ui2::help_column_h(&lines[from..b]) * k;
            assert!(
                h <= crate::ui2::HELP_ROOM + 0.01,
                "app {app}: a column runs over"
            );
            from = b;
        }
    }
}
