//! 0.23: the loopers' loops kept in a plugin's state (a REAPER project).
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::looper::{self, LoopAudio, LoopBuf, Phase};
use crate::tests::{alloc_count, defaults, instance};
use niruaudio::plugin::{Note, NoteKind, Transport};
use std::time::{Duration, Instant};

const SR: f32 = 48000.0;

fn host(bpm: f64, beats: f64) -> Transport {
    Transport {
        offline: false,
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        ..Default::default()
    }
}

/// One block of 256 at 120 BPM; returns the allocations made on this
/// thread.
fn block(p: &mut NiruDamb, v: &[f32], notes: &[Note], b: &mut f64) -> u64 {
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let a0 = alloc_count::this_thread();
    p.damb
        .process(v, &host(120.0, *b), notes, &mut l, &mut r, &mut []);
    let a = alloc_count::this_thread() - a0;
    *b += 256.0 * 2.0 / SR as f64;
    a
}

fn one_channel() -> Vec<f32> {
    let mut v = defaults();
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = if c == 0 { 0.0 } else { 1.0 };
    }
    v
}

#[test]
fn a_loop_survives_the_text_round_trip() {
    let n = 48000;
    let l: Vec<f32> = (0..n).map(|i| (i as f32 * 0.013).sin() * 0.7).collect();
    let r: Vec<f32> = (0..n).map(|i| (i as f32 * 0.021).cos() * 0.4).collect();
    let a = LoopAudio {
        l: l.clone(),
        r: r.clone(),
        rate: 44100.0,
    };
    let t = looper::encode(&a);
    assert!(t.starts_with("L1 44100 48000 2 "));
    let b = looper::decode(&t).expect("decodes");
    assert_eq!(b.rate, 44100.0);
    assert_eq!(b.l.len(), n);
    for i in 0..n {
        assert!((b.l[i] - l[i]).abs() < 2.0 / 32767.0, "{i}");
        assert!((b.r[i] - r[i]).abs() < 2.0 / 32767.0, "{i}");
    }
    // The same on both sides is kept once.
    let m = LoopAudio {
        l: l.clone(),
        r: l.clone(),
        rate: 48000.0,
    };
    let tm = looper::encode(&m);
    assert!(tm.starts_with("L1 48000 48000 1 "));
    assert!(tm.len() < t.len());
    let bm = looper::decode(&tm).unwrap();
    assert_eq!(bm.l, bm.r);
    // Not ours, or cut short: nothing.
    assert!(looper::decode("").is_none());
    assert!(looper::decode("L1 48000 10 1 !!!").is_none());
    assert!(looper::decode(&t[..t.len() / 2]).is_none());
    // A full 32 s stereo loop of noise stays under the state's cap.
    let mut x = 1u32;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as f32 / u32::MAX as f32 - 0.5) * 0.5
    };
    let n = (looper::LOOP_MAX_S * 48000.0) as usize;
    let big = LoopAudio {
        l: (0..n).map(|_| noise()).collect(),
        r: (0..n).map(|_| noise()).collect(),
        rate: 48000.0,
    };
    let tb = looper::encode(&big);
    assert!(tb.len() <= looper::KEEP_MAX_CHARS, "{}", tb.len());
}

/// Record one bar on looper 1 and let the loader copy it out; returns the
/// instance, the values and the beat.
fn recorded(keep: bool) -> (NiruDamb, Vec<f32>, f64) {
    let mut p = instance(SR);
    p.handoff()
        .keep_loops
        .store(keep, std::sync::atomic::Ordering::Release);
    let mut v = one_channel();
    p.damb.mem.loops[0].buf = Some(LoopBuf::new(SR));
    let mut b = 0.3;
    let note = [Note {
        offset: 0,
        kind: NoteKind::On {
            key: 50,
            velocity: 0.8,
        },
        channel: 0,
    }];
    block(&mut p, &v, &note, &mut b);
    v[lp(0, LP_STATE)] = looper::L_RECORD as f32;
    v[lp(0, LP_BARS)] = 0.0;
    // A bar at 120 is 2 s: record it (from the next bar line) and play.
    for _ in 0..(5 * 48000 / 256) {
        block(&mut p, &v, &[], &mut b);
    }
    assert_eq!(p.damb.mem.loops[0].phase, Phase::Playing);
    v[lp(0, LP_STATE)] = looper::L_PLAY as f32;
    (p, v, b)
}

#[test]
fn a_plugin_keeps_its_loops_in_its_state_and_gets_them_back() {
    let (mut p, v, mut b) = recorded(true);
    // The loader asks for a copy; the engine fills it a piece a block,
    // without allocating.
    let t0 = Instant::now();
    let mut allocs = 0;
    while p.shared.string(STR_LOOP).is_empty() {
        allocs += block(&mut p, &v, &[], &mut b);
        std::thread::sleep(Duration::from_millis(2));
        assert!(t0.elapsed() < Duration::from_secs(20), "no copy");
    }
    assert_eq!(allocs, 0, "the copy allocated on the audio thread");
    let kept = looper::decode(&p.shared.string(STR_LOOP)).unwrap();
    let len = p.damb.mem.loops[0].len;
    assert_eq!(kept.l.len(), len);
    assert!(kept.l.iter().any(|x| x.abs() > 1e-3), "silent copy");
    for c in 1..CHANNELS {
        assert!(p.shared.string(STR_LOOP + c).is_empty());
    }
    // Saved with the project, opened in a new instance: the loop comes
    // back, and since it was playing, plays from the next bar line.
    let text = niruaudio::plugin::save_state::<NiruDamb>(&p.shared);
    let mut q = instance(SR);
    assert!(niruaudio::plugin::load_state::<NiruDamb>(&q.shared, &text));
    let mut vq = q.shared.snapshot();
    let mut bq = 0.0;
    let t0 = Instant::now();
    while !q.damb.mem.loops[0].has_loop() {
        let a = block(&mut q, &vq, &[], &mut bq);
        assert_eq!(a, 0, "the restore allocated on the audio thread");
        std::thread::sleep(Duration::from_millis(2));
        assert!(t0.elapsed() < Duration::from_secs(20), "no restore");
    }
    let lq = &q.damb.mem.loops[0];
    assert_eq!(lq.len, len);
    let buf = lq.buf.as_ref().unwrap();
    for i in (0..len).step_by(97) {
        assert!((buf.l[i] - kept.l[i]).abs() < 1e-3, "{i}");
    }
    assert!(matches!(lq.phase, Phase::Cued | Phase::Playing));
    assert_eq!(
        q.damb.vals[lp(0, LP_STATE)] as usize,
        looper::L_PLAY,
        "restored as playing"
    );
    // It plays: the next bars carry sound.
    vq[lp(0, LP_STATE)] = looper::L_PLAY as f32;
    vq[ch(0, C_MUTE)] = 1.0;
    let mut peak = 0.0f32;
    for _ in 0..(3 * 48000 / 256) {
        let mut l = [0.0f32; 256];
        let mut r = [0.0f32; 256];
        q.damb
            .process(&vq, &host(120.0, bq), &[], &mut l, &mut r, &mut []);
        bq += 256.0 * 2.0 / SR as f64;
        peak = l.iter().fold(peak, |m, x| m.max(x.abs()));
    }
    assert!(peak > 1e-3, "the restored loop is silent");
    // Clearing it clears the text too.
    let mut v2 = v.clone();
    v2[lp(0, LP_STATE)] = looper::L_EMPTY as f32;
    let t0 = Instant::now();
    while !p.shared.string(STR_LOOP).is_empty() {
        block(&mut p, &v2, &[], &mut b);
        std::thread::sleep(Duration::from_millis(2));
        assert!(t0.elapsed() < Duration::from_secs(20), "text not cleared");
    }
}

#[test]
fn chop_gets_a_copy_of_the_loop_and_the_app_keeps_no_text() {
    let (mut p, v, mut b) = recorded(false);
    let _ = crate::live::loop_audio(&p.shared, 0);
    let t0 = Instant::now();
    let a = loop {
        block(&mut p, &v, &[], &mut b);
        std::thread::sleep(Duration::from_millis(2));
        if let Some(a) = crate::live::loop_audio(&p.shared, 0) {
            break a;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "no copy");
    };
    assert_eq!(a.l.len(), p.damb.mem.loops[0].len);
    assert_eq!(a.rate, SR);
    assert!(p.shared.string(STR_LOOP).is_empty(), "the app keeps WAVs");
}

#[test]
fn old_states_without_loops_still_load() {
    let text = include_str!("../../../gate/states/nirudamb.state");
    let mut p = instance(SR);
    assert!(niruaudio::plugin::load_state::<NiruDamb>(&p.shared, text));
    let v = p.shared.snapshot();
    let mut b = 0.0;
    for _ in 0..40 {
        block(&mut p, &v, &[], &mut b);
    }
    for c in 0..CHANNELS {
        assert!(!p.damb.mem.loops[c].has_loop());
        assert!(p.shared.string(STR_LOOP + c).is_empty());
    }
}
