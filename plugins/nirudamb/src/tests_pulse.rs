//! PULSE, the rhythm channel: timing against the host's transport, the
//! patterns of scenes, fills and variations, polymeter, live notes and
//! triggers, samples, clicks, stuck voices, allocation and cost.
#![allow(clippy::needless_range_loop, clippy::type_complexity)]
use super::*;
use crate::damb::scope;
use crate::pulse::{self, pattern_base, pattern_words};
use crate::tests::{defaults, instance, rms};
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, s| a.max(s.abs()))
}

fn max_jump(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()))
}

/// PULSE alone: every channel muted, no sends, no humanize or swing.
fn pulse_only() -> Vec<f32> {
    let mut v = defaults();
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

fn set_pattern(p: &NiruDamb, pat: usize, text: &str) {
    let w = pattern_words(text).unwrap();
    let b = pattern_base(pat);
    for (i, x) in w.iter().enumerate() {
        p.shared.data_set(b + i, *x);
    }
}

fn playing(bpm: f64, beats: f64) -> Transport {
    Transport {
        offline: false,
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        ..Default::default()
    }
}

/// Render with the transport running from `beats0` at `bpm`, in blocks.
fn run(
    p: &mut NiruDamb,
    v: &[f32],
    n: usize,
    blocks: &[usize],
    bpm: f64,
    beats0: f64,
    notes: &[(usize, NoteKind)],
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut bi = 0;
    let mut ev: Vec<Note> = Vec::new();
    while pos < n {
        let len = blocks[bi % blocks.len()].min(n - pos);
        bi += 1;
        let end = pos + len;
        ev.clear();
        for (at, k) in notes {
            if *at >= pos && *at < end {
                ev.push(Note {
                    offset: (at - pos) as u32,
                    kind: *k,
                    channel: 0,
                });
            }
        }
        let t = playing(bpm, beats0 + pos as f64 / SR as f64 * bpm / 60.0);
        p.damb
            .process(v, &t, &ev, &mut l[pos..end], &mut r[pos..end], &mut []);
        pos = end;
    }
    (l, r)
}

/// Where each hit of voice `voice` landed (samples since the instance
/// was made).
fn hits_of(p: &NiruDamb, voice: usize) -> Vec<u64> {
    p.damb
        .pulse
        .log
        .iter()
        .filter(|h| h.1 == voice)
        .map(|h| h.0)
        .collect()
}

#[test]
fn hits_land_on_the_sample_at_every_tempo_and_block_size() {
    // Quarter notes on the bones, eighths on the clank, a 1/16 T lane on
    // the frame drum: every hit within a sample of its place.
    for bpm in [60.0, 97.3, 128.0, 174.0] {
        let mut first: Option<(Vec<f32>, Vec<(u64, usize)>)> = None;
        for blocks in [&[64usize][..], &[256], &[1000, 37, 512, 3]] {
            let mut p = instance(SR);
            set_pattern(&p, 0, "res=1/16 v4=4... v7=3.3.");
            let v = pulse_only();
            let n = secs(4.0);
            let (l, _) = run(&mut p, &v, n, blocks, bpm, 0.0, &[]);
            let spb = 60.0 / bpm * SR as f64;
            let bones = hits_of(&p, 3);
            let clank = hits_of(&p, 6);
            assert!(bones.len() >= 4, "{bpm}: {} bones", bones.len());
            for (k, at) in bones.iter().enumerate() {
                let want = (k as f64 * spb).ceil();
                assert!(
                    (*at as f64 - want).abs() <= 1.0,
                    "{bpm} {blocks:?}: bones hit {k} at {at}, want {want}"
                );
            }
            for (k, at) in clank.iter().enumerate() {
                let want = (k as f64 * spb * 0.5).ceil();
                assert!(
                    (*at as f64 - want).abs() <= 1.0,
                    "{bpm} {blocks:?}: clank hit {k} at {at}, want {want}"
                );
            }
            assert!(peak(&l) > 1e-3, "{bpm}: silent");
            assert!(l.iter().all(|s| s.is_finite()));
            // The same hits and samples whatever the host's block size.
            let log: Vec<(u64, usize)> = p.damb.pulse.log.iter().map(|h| (h.0, h.1)).collect();
            match &first {
                None => first = Some((l, log)),
                Some((f, flog)) => {
                    assert_eq!(flog, &log, "{bpm}: block size {blocks:?} moves hits");
                    let d = f
                        .iter()
                        .zip(&l)
                        .map(|(a, b)| (a - b).abs())
                        .fold(0.0f32, f32::max);
                    let at = f.iter().zip(&l).position(|(a, b)| a != b);
                    // The hits are the same; the console's own smoothing
                    // differs below -66 dB (see `any_block_size...`).
                    assert!(
                        d < 5e-4,
                        "{bpm}: block size {blocks:?} renders differently by {d} from {at:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_grid_follows_a_tempo_change_and_a_song_position_jump() {
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v4=4...");
    let v = pulse_only();
    // Two seconds at 100, then 150 from where it was.
    let n1 = secs(2.0);
    run(&mut p, &v, n1, &[256], 100.0, 0.0, &[]);
    let b1 = n1 as f64 / SR as f64 * 100.0 / 60.0;
    let before = hits_of(&p, 3).len();
    run(&mut p, &v, secs(2.0), &[256], 150.0, b1, &[]);
    let after: Vec<u64> = hits_of(&p, 3)[before..].to_vec();
    assert!(after.len() >= 4);
    let spb = 60.0 / 150.0 * SR as f64;
    for w in after.windows(2) {
        let d = (w[1] - w[0]) as f64;
        assert!((d - spb).abs() <= 1.0, "a quarter at 150 is {d} samples");
    }
    // The first hit after the change: on the next whole beat.
    let next = b1.ceil();
    let want = n1 as f64 + (next - b1) * spb;
    assert!(
        (after[0] as f64 - want).abs() <= 1.0,
        "first hit at {} want {want}",
        after[0]
    );
    // A jump back (a host loop) plays from there on its grid.
    let k = hits_of(&p, 3).len();
    let base = p.damb.pulse.log.last().map(|h| h.0).unwrap_or(0);
    let _ = base;
    let start = (2 * n1) as u64;
    run(&mut p, &v, secs(1.0), &[512], 120.0, 8.5, &[]);
    let looped = &hits_of(&p, 3)[k..];
    let spb = 60.0 / 120.0 * SR as f64;
    assert!(!looped.is_empty());
    assert!(
        ((looped[0] - start) as f64 - 0.5 * spb).abs() <= 1.0,
        "after the jump to 8.5 the first quarter is at {}",
        looped[0] - start
    );
}

#[test]
fn stopped_transport_and_stop_play_nothing() {
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v4=4...");
    let mut v = pulse_only();
    // The host stopped.
    let mut l = vec![0.0; secs(1.0)];
    let mut r = vec![0.0; secs(1.0)];
    for (cl, cr) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        let t = Transport {
            playing: false,
            tempo: 120.0,
            beats: Some(0.0),
            ..Default::default()
        };
        p.damb.process(&v, &t, &[], cl, cr, &mut []);
    }
    assert!(p.damb.pulse.log.is_empty(), "played while stopped");
    // PULSE stopped, the host playing.
    v[P_RUN] = 0.0;
    run(&mut p, &v, secs(1.0), &[512], 120.0, 0.0, &[]);
    assert!(p.damb.pulse.log.is_empty(), "played while PULSE is stopped");
    assert_eq!(p.damb.pulse.played, [0; 8]);
}

#[test]
fn each_voice_keeps_its_own_length() {
    // 3 steps against 4 against 5: over 60 steps 20, 15 and 12 hits.
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v1=4.. v4=4... v7=4....");
    let v = pulse_only();
    // 60 sixteenths at 120 = 7.5 s; render just short of step 60.
    let spb = 60.0 / 120.0 * SR as f64;
    let n = (60.0 * 0.25 * spb) as usize - 10;
    run(&mut p, &v, n, &[512], 120.0, 0.0, &[]);
    assert_eq!(hits_of(&p, 0).len(), 20);
    assert_eq!(hits_of(&p, 3).len(), 15);
    assert_eq!(hits_of(&p, 6).len(), 12);
}

#[test]
fn velocity_probability_ratchet_and_swing() {
    let mut p = instance(SR);
    // Velocities 7 and 1; a 50 % lane; a two-hit ratchet.
    set_pattern(&p, 0, "res=1/16 v1=7...1... v4=cccccccc v7=D.......");
    let mut v = pulse_only();
    for vi in 0..8 {
        v[pv(vi, PV_VEL)] = 100.0;
    }
    let spb = 60.0 / 120.0 * SR as f64;
    let n = (8.0 * 4.0 * spb) as usize;
    run(&mut p, &v, n, &[256], 120.0, 0.0, &[]);
    let log = &p.damb.pulse.log;
    let frame: Vec<f32> = log.iter().filter(|h| h.1 == 0).map(|h| h.2).collect();
    assert!(frame[0] > frame[1] * 2.0, "velocity 7 vs 1: {frame:?}");
    let bones = hits_of(&p, 3).len();
    // 8 bars x 16 steps at 50 %: about 64.
    assert!((40..=88).contains(&bones), "50 % gave {bones} of 128");
    let clank = hits_of(&p, 6);
    // Two hits per pass of 8 steps: 2 per half bar.
    assert_eq!(clank.len(), 32, "ratchet: {}", clank.len());
    assert!(clank[1] - clank[0] < (spb * 0.25) as u64);
    // Swing moves every second step later.
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v4=4444");
    let mut v = pulse_only();
    v[P_SWING] = 100.0;
    run(&mut p, &v, secs(1.0), &[256], 120.0, 0.0, &[]);
    let h = hits_of(&p, 3);
    let step = spb * 0.25;
    let even = (h[2] - h[0]) as f64;
    assert!((even - 2.0 * step).abs() <= 1.0);
    assert!(
        (h[1] - h[0]) as f64 > step * 1.3,
        "swing did not delay: {h:?}"
    );
}

#[test]
fn humanize_moves_hits_a_little_and_stays_the_same_every_time() {
    let render_log = || {
        let mut p = instance(SR);
        set_pattern(&p, 0, "res=1/16 v4=4...");
        let mut v = pulse_only();
        v[P_HUMAN] = 100.0;
        run(&mut p, &v, secs(3.0), &[256], 120.0, 0.0, &[]);
        hits_of(&p, 3)
    };
    let a = render_log();
    let b = render_log();
    assert_eq!(a, b, "humanize is repeatable (seeded)");
    let spb = 0.5 * SR as f64;
    let mut moved = 0;
    for (k, at) in a.iter().enumerate() {
        let d = *at as f64 - (k as f64 * spb).ceil();
        assert!((-1.0..=0.013 * SR as f64).contains(&d), "{d} samples late");
        if d > 2.0 {
            moved += 1;
        }
    }
    assert!(moved > 0, "humanize moved nothing");
}

#[test]
fn a_scene_changes_the_pattern_on_the_next_bar() {
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v4=4...");
    set_pattern(&p, 1, "res=1/16 v7=4.4.");
    pulse::set_scene_pattern(&p.shared, 0, Some(0));
    pulse::set_scene_pattern(&p.shared, 1, Some(1));
    pulse::set_scene_pattern(&p.shared, 2, None);
    let mut v = pulse_only();
    v[MORPH] = 0.0;
    let spb = 0.5 * SR as f64;
    let bar = (4.0 * spb) as usize;
    // One and a half bars in scene 1, then scene 2.
    let n1 = bar + bar / 2;
    run(&mut p, &v, n1, &[256], 120.0, 0.0, &[]);
    v[SCENE] = 1.0;
    run(&mut p, &v, bar * 2, &[256], 120.0, n1 as f64 / spb, &[]);
    let bones = hits_of(&p, 3);
    let clank = hits_of(&p, 6);
    assert!(
        clank.iter().all(|at| *at as usize >= 2 * bar - 1),
        "{clank:?}"
    );
    assert!(
        bones.iter().all(|at| (*at as usize) < 2 * bar),
        "the old pattern went on: {bones:?}"
    );
    assert!(bones.iter().any(|at| *at as usize > n1), "it cut mid-bar");
    assert!(!clank.is_empty());
    // A scene without rhythm: nothing from its next bar.
    let total = p.damb.pulse.log.len();
    v[SCENE] = 2.0;
    let b0 = (n1 + 2 * bar) as f64 / spb;
    run(&mut p, &v, bar * 3, &[256], 120.0, b0, &[]);
    let start = (n1 + 2 * bar) as u64;
    let next_bar = ((b0 / 4.0).ceil() * 4.0 - b0) * spb;
    assert!(
        p.damb.pulse.log[total..]
            .iter()
            .all(|h| ((h.0 - start) as f64) < next_bar + 1.0),
        "a scene without rhythm played"
    );
}

#[test]
fn fill_variation_and_their_triggers() {
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v4=4...");
    set_pattern(&p, PAT_VAR, "res=1/16 v1=4...");
    set_pattern(&p, PAT_FILL, "res=1/16 v3=4444");
    let mut v = pulse_only();
    let spb = 0.5 * SR as f64;
    let bar = (4.0 * spb) as usize;
    // A fill asked mid-bar plays on the next bar, once.
    run(&mut p, &v, bar / 2, &[256], 120.0, 0.0, &[]);
    p.damb.pulse.fill_ask = true;
    run(&mut p, &v, bar * 3, &[256], 120.0, 2.0, &[]);
    let fill = hits_of(&p, 2);
    assert_eq!(fill.len(), 16, "one bar of fill: {}", fill.len());
    assert!(fill[0] as usize >= bar - 1 && (fill[15] as usize) < 2 * bar);
    // The variation every 2nd bar.
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v4=4...");
    set_pattern(&p, PAT_VAR, "res=1/16 v1=4...");
    v[P_VAR] = 2.0;
    run(&mut p, &v, bar * 4, &[256], 120.0, 0.0, &[]);
    assert_eq!(hits_of(&p, 0).len(), 8);
    assert_eq!(hits_of(&p, 3).len(), 8);
    // Auto fill every 4 bars: the 4th.
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v4=4...");
    set_pattern(&p, PAT_FILL, "res=1/16 v3=4444");
    v[P_VAR] = 0.0;
    v[P_FILL] = 1.0;
    run(&mut p, &v, bar * 4, &[256], 120.0, 0.0, &[]);
    let f = hits_of(&p, 2);
    assert_eq!(f.len(), 16);
    assert!(f[0] as usize >= 3 * bar - 1);
    // Keyswitches: run/stop and fill.
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v4=4...");
    set_pattern(&p, PAT_FILL, "res=1/16 v3=4444");
    let mut v = pulse_only();
    v[KS_ZONE] = 1.0;
    let root = KS_ROOTS[1];
    let on = |k: u8| NoteKind::On {
        key: k,
        velocity: 0.8,
    };
    run(
        &mut p,
        &v,
        bar / 2,
        &[256],
        120.0,
        0.0,
        &[(100, on(root + 25))],
    );
    assert!(p.damb.pulse.fill_ask, "keyswitch 26 asks for a fill");
    let _ = &mut v;
}

#[test]
fn notes_play_the_voices_live() {
    let mut p = instance(SR);
    let mut v = pulse_only();
    v[P_RUN] = 0.0;
    v[P_NOTES] = 3.0; // C2
    let root = NOTE_ROOT_KEYS[3];
    let on = |k: u8| NoteKind::On {
        key: k,
        velocity: 0.9,
    };
    let (l, _) = run(
        &mut p,
        &v,
        secs(1.0),
        &[256],
        120.0,
        0.0,
        &[(1000, on(root)), (5000, on(root + 5)), (9000, on(root + 7))],
    );
    let log = &p.damb.pulse.log;
    assert_eq!(log.len(), 3, "{log:?}");
    assert_eq!((log[0].0, log[0].1), (1000, 0));
    assert_eq!((log[1].0, log[1].1), (5000, 5));
    assert_eq!((log[2].0, log[2].1), (9000, 7));
    assert!(peak(&l) > 1e-3);
    // The channels do not hear PULSE's keys.
    for c in 0..CHANNELS {
        assert_eq!(
            p.shared.scope[scope::CH + c * scope::CH_STRIDE + 2].get(),
            0.0
        );
    }
    // The editor's grid names play a voice too.
    p.shared.scope[scope::PULSE_PLAY_VEL].set(0.8);
    p.shared.scope[scope::PULSE_PLAY].set(3.0);
    run(&mut p, &v, 2048, &[256], 120.0, 0.0, &[]);
    assert_eq!(p.damb.pulse.log.last().map(|h| h.1), Some(2));
}

#[test]
fn every_voice_and_variant_sounds_and_stays_finite() {
    for vi in 0..8 {
        for var in 0..4 {
            let mut p = instance(SR);
            let mut v = pulse_only();
            v[P_RUN] = 0.0;
            v[pv(vi, PV_VARIANT)] = var as f32;
            p.damb.pulse.play(0, vi, 1.0);
            let (l, r) = run(&mut p, &v, secs(1.5), &[512], 120.0, 0.0, &[]);
            assert!(l.iter().chain(&r).all(|s| s.is_finite()));
            let pk = peak(&l).max(peak(&r));
            assert!(pk > 3e-3, "{} {}: silent", PULSE_NAMES[vi], var);
            assert!(pk <= 1.0, "{} {}: {pk}", PULSE_NAMES[vi], var);
        }
    }
}

#[test]
fn a_sample_from_disk_plays_and_loads_off_the_audio_thread() {
    let dir = std::env::temp_dir().join(format!("nd2-pulse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hit.wav");
    let hit: Vec<f32> = (0..4800)
        .map(|i| 0.8 * (i as f32 * 0.05).sin() * (-(i as f32) / 800.0).exp())
        .collect();
    std::fs::write(&path, niruaudio::wav::write(48000, 16, false, &[hit])).unwrap();
    let mut p = instance(SR);
    let mut v = pulse_only();
    v[P_RUN] = 0.0;
    p.shared.apply(&v, "test", false);
    p.shared.set_string(STR_PULSE + 1, path.to_str().unwrap());
    let t0 = std::time::Instant::now();
    while p.damb.pulse.samples[1].is_none() {
        assert!(t0.elapsed().as_secs() < 20, "the sample never arrived");
        run(&mut p, &v, 512, &[512], 120.0, 0.0, &[]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    p.damb.pulse.play(0, 1, 1.0);
    let mut l = vec![0.0f32; secs(0.2)];
    let mut r = vec![0.0f32; secs(0.2)];
    let a0 = crate::tests::alloc_count::this_thread();
    for (cl, cr) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        p.damb
            .process(&v, &playing(120.0, 0.0), &[], cl, cr, &mut []);
    }
    assert_eq!(crate::tests::alloc_count::this_thread() - a0, 0);
    assert!(peak(&l) > 0.01, "the sample is silent");
    // Back to the synthesis.
    p.shared.set_string(STR_PULSE + 1, "");
    let t0 = std::time::Instant::now();
    while p.damb.pulse.samples[1].is_some() {
        assert!(t0.elapsed().as_secs() < 20);
        run(&mut p, &v, 512, &[512], 120.0, 0.0, &[]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nirubeat_kits_give_their_samples() {
    let kit = "name = \"K\"\n[strings]\nsample_kick = \"/k/kick.wav\"\nsample_chain = \"/k/chain.wav\"\nsample_gong = \"/k/gong.wav\"\n";
    let s = crate::ui_pulse::kit_samples(kit, None);
    let n = s.iter().filter(|x| !x.is_empty()).count();
    assert_eq!(n, 3, "{s:?}");
    assert_eq!(s[5], "/k/kick.wav", "kick on the heartbeat");
    assert_eq!(s[7], "/k/gong.wav", "gong on the thunder");
    assert!(s.contains(&"/k/chain.wav".to_string()));
}

#[test]
fn switching_patterns_and_scenes_fast_never_clicks_or_sticks() {
    let mut p = instance(SR);
    for pat in 0..4 {
        let t = [
            "res=1/16 v2=6...5... v1=..3...3.",
            "res=1/8 v3=6.5.6.5. v8=6.......",
            "res=1/16T v4=444444 v5=3.3.3.",
            "res=1/32 v7=4...4...4...4... v6=6...............",
        ][pat];
        set_pattern(&p, pat, t);
    }
    set_pattern(&p, PAT_FILL, "res=1/16 v3=6666");
    for s in 0..8 {
        pulse::set_scene_pattern(&p.shared, s, if s == 7 { None } else { Some(s % 4) });
    }
    let mut v = pulse_only();
    v[P_ROOM] = 40.0;
    v[P_SAT] = 50.0;
    v[P_BITS] = 1.0;
    v[P_RATE] = 2.0;
    v[P_WEAR] = 60.0;
    v[P_PUMP] = 50.0;
    v[P_SWEEP] = 50.0;
    v[P_FX] = 1.0;
    for vi in 0..8 {
        v[pv(vi, PV_FX)] = 30.0;
        v[pv(vi, PV_CHOKE)] = (vi % 3) as f32;
    }
    let n = if RELEASE_BUILD { secs(20.0) } else { secs(6.0) };
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut k = 0usize;
    let mut allocs = 0;
    // Warm up (first touches).
    run(&mut p, &v, secs(0.5), &[256], 113.0, 0.0, &[]);
    let b0 = 0.5 * 113.0 / 60.0;
    while pos < n {
        let end = (pos + 333).min(n);
        if pos % 4096 < 333 {
            match k % 6 {
                0 => v[SCENE] = (k % 8) as f32,
                1 => p.damb.pulse.fill_ask = true,
                2 => v[P_VAR] = (k % 4) as f32,
                3 => v[P_RUN] = if k % 12 == 3 { 0.0 } else { 1.0 },
                4 => v[P_FX] = (k % 10) as f32,
                _ => v[P_MUTE] = if k % 18 == 5 { 1.0 } else { 0.0 },
            }
            k += 1;
        }
        let t = playing(113.0, b0 + pos as f64 / SR as f64 * 113.0 / 60.0);
        let a0 = crate::tests::alloc_count::this_thread();
        p.damb
            .process(&v, &t, &[], &mut l[pos..end], &mut r[pos..end], &mut []);
        allocs += crate::tests::alloc_count::this_thread() - a0;
        pos = end;
    }
    assert_eq!(allocs, 0, "PULSE allocated {allocs} times");
    assert!(l.iter().chain(&r).all(|s| s.is_finite()));
    assert!(peak(&l).max(peak(&r)) <= 1.0);
    // No click: no jump bigger than a drum's own attack makes.
    let j = max_jump(&l).max(max_jump(&r));
    assert!(j < 0.5, "a jump of {j}");
    // Stopped: everything rings out, nothing stays.
    v[P_RUN] = 0.0;
    run(&mut p, &v, secs(12.0), &[4096], 113.0, 0.0, &[]);
    let (l, r) = run(&mut p, &v, secs(1.0), &[4096], 113.0, 0.0, &[]);
    assert!(peak(&l).max(peak(&r)) < 1e-4, "PULSE rings on");
    assert!(p.damb.pulse.idle(), "PULSE never went idle");
}

#[test]
fn a_mute_or_stop_mid_hit_fades_instead_of_cutting() {
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v2=6...............");
    let mut v = pulse_only();
    v[pv(1, PV_DECAY)] = 100.0;
    let (l, _) = run(&mut p, &v, 4000, &[256], 120.0, 0.0, &[]);
    assert!(rms(&l[3000..]) > 1e-3);
    v[P_MUTE] = 1.0;
    let (l2, _) = run(&mut p, &v, 4000, &[256], 120.0, 4000.0 / 24000.0, &[]);
    let j = (l2[0] - l[3999]).abs().max(max_jump(&l2));
    assert!(j < 0.05, "muting jumped {j}");
    // Faded in about 10 ms (a one-pole): -50 dB by 70 ms.
    assert!(
        rms(&l2[3400..]) < 0.004 * rms(&l[3000..]),
        "mute left it sounding"
    );
    // Panic: gone at once, faded.
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v2=6...............");
    v[P_MUTE] = 0.0;
    let (l, _) = run(&mut p, &v, 4000, &[256], 120.0, 0.0, &[]);
    p.damb.panic_pending = true;
    v[P_RUN] = 0.0;
    let (l2, _) = run(&mut p, &v, 4000, &[256], 120.0, 4000.0 / 24000.0, &[]);
    let j = (l2[0] - l[3999]).abs().max(max_jump(&l2[..2000]));
    assert!(j < 0.1, "panic jumped {j}");
    assert!(peak(&l2[2000..]) < 1e-3, "panic left PULSE sounding");
}

#[test]
fn the_pulse_presets_play_rhythm() {
    for name in [
        "Heartbeat Chamber",
        "Ritual Fire",
        "Foundry Clock",
        "Ceremony of Ash",
    ] {
        let t = FACTORY
            .iter()
            .find(|t| t.contains(&format!("name = \"{name}\"")))
            .unwrap();
        let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
        let mut p = instance(SR);
        p.shared.apply(&pr.values, name, false);
        p.shared.set_data_hex(pr.data.as_deref().unwrap());
        let mut v = pr.values.clone();
        // A scene with rhythm.
        v[SCENE] = (0..8)
            .find(|s| {
                pulse::scene_pattern(&p.shared, *s)
                    .is_some_and(|x| pulse::pattern_used(&p.shared, x))
            })
            .unwrap() as f32;
        v[MORPH] = 0.0;
        let (l, r) = run(&mut p, &v, secs(6.0), &[512], 90.0, 0.0, &[]);
        assert!(
            p.damb.pulse.log.len() >= 2,
            "{name}: {} hits",
            p.damb.pulse.log.len()
        );
        assert!(l.iter().chain(&r).all(|s| s.is_finite()));
        assert!(peak(&l).max(peak(&r)) <= 1.0, "{name}");
    }
}

#[test]
fn cost_with_pulse_playing() {
    let _alone = crate::tests::alone();
    // Ceremony of Ash at its busiest scene with every bus effect on.
    let t = FACTORY
        .iter()
        .find(|t| t.contains("name = \"Ceremony of Ash\""))
        .unwrap();
    let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
    let mut p = instance(SR);
    p.shared.apply(&pr.values, "c", false);
    p.shared.set_data_hex(pr.data.as_deref().unwrap());
    let mut v = pr.values.clone();
    v[SCENE] = 4.0;
    v[MORPH] = 0.0;
    v[P_BITS] = 1.0;
    v[P_RATE] = 2.0;
    v[P_WEAR] = 50.0;
    v[P_PUMP] = 50.0;
    v[P_CRUSH] = 20.0;
    v[P_SWEEP] = 50.0;
    v[P_ROOM] = 40.0;
    v[P_FX] = 1.0;
    let n = secs(10.0);
    let on = |k: u8| NoteKind::On {
        key: k,
        velocity: 0.8,
    };
    let notes = [(0, on(48)), (0, on(55)), (0, on(60))];
    let t0 = std::time::Instant::now();
    run(&mut p, &v, n, &[512], 120.0, 0.0, &notes);
    let pct = t0.elapsed().as_secs_f64() / 10.0 * 100.0;
    eprintln!("Ceremony of Ash with PULSE and its bus: {pct:.2} % of a core");
    if RELEASE_BUILD {
        assert!(pct < 25.0, "{pct:.2} %");
    }
}

#[test]
fn pulse_alone_costs_little() {
    let _alone = crate::tests::alone();
    // Against the same console with PULSE stopped (the master's own cost),
    // so a busy machine running other tests moves both.
    let mut cost = [0.0f64; 2];
    for (i, run_it) in [false, true].into_iter().enumerate() {
        let mut p = instance(SR);
        set_pattern(
            &p,
            0,
            "res=1/16 v1=4.4.4.4. v2=6...4... v4=3333 v6=5.......",
        );
        let mut v = pulse_only();
        v[P_RUN] = if run_it { 1.0 } else { 0.0 };
        v[P_SAT] = 40.0;
        v[P_ROOM] = 30.0;
        let t0 = std::time::Instant::now();
        run(&mut p, &v, secs(10.0), &[512], 120.0, 0.0, &[]);
        cost[i] = t0.elapsed().as_secs_f64() / 10.0 * 100.0;
    }
    eprintln!(
        "PULSE stopped {:.2} %, playing {:.2} % of a core",
        cost[0], cost[1]
    );
    if RELEASE_BUILD {
        assert!(cost[1] < cost[0] * 1.6 + 1.0, "{cost:?}");
    }
}

#[test]
fn the_pattern_text_and_the_grid_agree() {
    let w = pattern_words("res=1/8 v1=7.a.B v8=1").unwrap();
    let (res, lens) = pulse::decode_header([w[0], w[1], w[2]]);
    assert_eq!(res, 1);
    assert_eq!(lens[0], 5);
    assert_eq!(lens[7], 1);
    assert_eq!(lens[3], 16);
    let p = instance(SR);
    set_pattern(&p, 2, "res=1/8 v1=7.a.B v8=1");
    let s = |i| pulse::step(&p.shared, 2, 0, i);
    assert_eq!(s(0).vel, 7);
    assert_eq!(s(1).vel, 0);
    assert_eq!((s(2).vel, s(2).prob), (1, 2));
    assert_eq!((s(4).vel, s(4).ratchet), (2, 2));
    assert!(pulse::pattern_used(&p.shared, 2));
    assert!(!pulse::pattern_used(&p.shared, 3));
    for st in 0..PAT_STEPS {
        let x = pulse::Step {
            vel: (st % 8) as u32,
            prob: (st % 4) as u32,
            ratchet: ((st / 4) % 4) as u32,
        };
        pulse::set_step(&p.shared, 5, 6, st, x);
        assert_eq!(pulse::step(&p.shared, 5, 6, st), x);
    }
    // The scene map: none and 1..8.
    pulse::set_scene_pattern(&p.shared, 3, None);
    pulse::set_scene_pattern(&p.shared, 4, Some(7));
    assert_eq!(pulse::scene_pattern(&p.shared, 3), None);
    assert_eq!(pulse::scene_pattern(&p.shared, 4), Some(7));
    assert_eq!(pulse::scene_pattern(&p.shared, 0), Some(0));
}

#[test]
fn a_new_instance_is_made_quickly_after_the_first() {
    // The built-in Space rooms are made with the instance (so a patch
    // renders the same however fast the loader is); their impulse
    // responses are made once per rate in the process.
    let _first = instance(44100.0);
    let t0 = std::time::Instant::now();
    let _p = instance(44100.0);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    eprintln!("a second instance: {ms:.0} ms");
    if RELEASE_BUILD {
        assert!(ms < 400.0, "{ms:.0} ms");
    }
}
