//! Regression tests for NIRUDAMB 0.20 (phase 2, worker C): PULSE edits
//! heard in the same pass, time signatures, the PULSE aux output, the
//! LIVE page's PULSE state and the PULSE edge cases.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::damb::scope;
use crate::pulse::{self, Step};
use crate::tests::instance;
use crate::tests_fix::{hits, pulse_only, set_pattern};
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;
const BLOCK: usize = 256;

/// A host playing at `bpm`, `beats` in, with a time signature and the
/// bar start it reports (None: it gives none).
fn host(bpm: f64, beats: f64, tsig: Option<(u32, u32)>, bar_start: Option<f64>) -> Transport {
    Transport {
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        tsig,
        bar_start,
        ..Default::default()
    }
}

/// Play from sample `from` to `to` in blocks, the host's song position
/// counting from sample 0. `bar_start` gives the host's bar start for a
/// position (None: it gives none).
#[allow(clippy::too_many_arguments)]
fn play(
    p: &mut NiruDamb,
    v: &[f32],
    from: usize,
    to: usize,
    bpm: f64,
    tsig: Option<(u32, u32)>,
    bar_start: &dyn Fn(f64) -> Option<f64>,
) {
    let spb = 60.0 / bpm * SR as f64;
    let mut l = vec![0.0; BLOCK];
    let mut r = vec![0.0; BLOCK];
    let mut pos = from;
    while pos < to {
        let b = pos as f64 / spb;
        let t = host(bpm, b, tsig, bar_start(b));
        p.damb.process(v, &t, &[], &mut l, &mut r, &mut []);
        pos += BLOCK;
    }
}

fn no_bar_start(_: f64) -> Option<f64> {
    None
}

/// Hits of `voice` in quarter notes from the start.
fn hit_beats(p: &NiruDamb, voice: usize, bpm: f64) -> Vec<f64> {
    let spb = 60.0 / bpm * SR as f64;
    hits(p, voice).iter().map(|h| *h as f64 / spb).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.002
}

/// Item 3 (audit repro `audit_g_edit_latency`): a step set ahead of the
/// play position in the current bar is heard in this pass, not one bar
/// late. 0.19.0: the step at beat 3 set at beat 1.2 was first heard at
/// beat 7 (the next bar), at 40 and at 120 BPM.
#[test]
fn a_step_set_ahead_is_heard_in_this_pass() {
    for bpm in [40.0, 120.0] {
        let mut p = instance(SR);
        set_pattern(&p, 0, "res=1/16 v4=4...............");
        let v = pulse_only();
        let spb = 60.0 / bpm * SR as f64;
        let n0 = (1.2 * spb) as usize / BLOCK * BLOCK;
        play(&mut p, &v, 0, n0, bpm, None, &no_bar_start);
        pulse::set_step(
            &p.shared,
            0,
            3,
            12,
            Step {
                vel: 5,
                prob: 0,
                ratchet: 0,
            },
        );
        play(
            &mut p,
            &v,
            n0,
            (8.5 * spb) as usize,
            bpm,
            None,
            &no_bar_start,
        );
        let h = hit_beats(&p, 3, bpm);
        eprintln!("bpm {bpm}: hits at beats {h:.3?}");
        let want = [0.0, 3.0, 4.0, 7.0, 8.0];
        assert_eq!(h.len(), want.len(), "bpm {bpm}: {h:.3?}");
        for (a, b) in h.iter().zip(want) {
            assert!(near(*a, b), "bpm {bpm}: hit at {a:.3}, want {b} ({h:.3?})");
        }
        // Taken off again ahead of the play position: not heard.
        let mut p = instance(SR);
        set_pattern(&p, 0, "res=1/16 v4=4...........4...");
        play(&mut p, &v, 0, n0, bpm, None, &no_bar_start);
        pulse::set_step(&p.shared, 0, 3, 12, Step::default());
        play(
            &mut p,
            &v,
            n0,
            (3.5 * spb) as usize,
            bpm,
            None,
            &no_bar_start,
        );
        let h = hit_beats(&p, 3, bpm);
        assert_eq!(
            h.len(),
            1,
            "bpm {bpm}: the step taken off still played: {h:.3?}"
        );
    }
}

/// The time signatures tested, with a bar's length in quarter notes.
const METERS: [((u32, u32), f64); 4] = [((3, 4), 3.0), ((5, 4), 5.0), ((6, 8), 3.0), ((7, 8), 3.5)];

/// A lane one bar long (sixteenths) with only its first step on.
fn one_bar_lane(bar: f64, voice: usize, code: char) -> String {
    let steps = (bar / 0.25).round() as usize;
    let mut s = format!("v{}={code}", voice + 1);
    s.push_str(&".".repeat(steps - 1));
    s
}

/// A lane one bar long with every step on.
fn full_lane(bar: f64, voice: usize) -> String {
    let steps = (bar / 0.25).round() as usize;
    format!("v{}={}", voice + 1, "3".repeat(steps))
}

/// Item 5: in 3/4, 5/4, 6/8 and 7/8 (from the host) a one-bar pattern
/// restarts on every bar line, a scene's pattern change and an auto
/// fill land on bar lines. 0.19.0 counted 4/4 bars whatever the host
/// said: the pattern change and the fill came on 4-beat lines.
#[test]
fn time_signatures_put_patterns_changes_and_fills_on_bar_lines() {
    let bpm = 120.0;
    let spb = 60.0 / bpm * SR as f64;
    for (ts, bar) in METERS {
        // A one-bar pattern, scene 2 a second pattern on another voice.
        let mut p = instance(SR);
        set_pattern(&p, 0, &format!("res=1/16 {}", one_bar_lane(bar, 0, '7')));
        set_pattern(&p, 1, &format!("res=1/16 {}", full_lane(bar, 1)));
        pulse::set_scene_pattern(&p.shared, 1, Some(1));
        let mut v = pulse_only();
        // Scene 2 asked for in the middle of bar 2.
        let change = ((2.0 * bar + 0.4 * bar) * spb) as usize / BLOCK * BLOCK;
        play(&mut p, &v, 0, change, bpm, Some(ts), &no_bar_start);
        v[SCENE] = 1.0;
        play(
            &mut p,
            &v,
            change,
            (5.5 * bar * spb) as usize,
            bpm,
            Some(ts),
            &no_bar_start,
        );
        let h0 = hit_beats(&p, 0, bpm);
        let h1 = hit_beats(&p, 1, bpm);
        eprintln!("{ts:?}: voice 1 {h0:.3?}, voice 2 first {:.3?}", h1.first());
        // Bars 0, 1, 2 play pattern 1 (its step 0 on each bar line).
        assert_eq!(h0.len(), 3, "{ts:?}: {h0:.3?}");
        for (k, b) in h0.iter().enumerate() {
            assert!(near(*b, k as f64 * bar), "{ts:?}: bar {k} at {b:.3}");
        }
        // The new scene's pattern from the next bar line on.
        assert!(
            near(h1[0], 3.0 * bar),
            "{ts:?}: scene change heard at {:.3}, want {}",
            h1[0],
            3.0 * bar
        );
        // Auto fill every 4 bars: the fill plays bar 3 (and 7), from its
        // bar line to the next.
        let mut p = instance(SR);
        set_pattern(&p, 0, &format!("res=1/16 {}", one_bar_lane(bar, 0, '7')));
        set_pattern(&p, PAT_FILL, &format!("res=1/16 {}", full_lane(bar, 2)));
        let mut v = pulse_only();
        v[P_FILL] = 1.0;
        play(
            &mut p,
            &v,
            0,
            (8.0 * bar * spb) as usize,
            bpm,
            Some(ts),
            &no_bar_start,
        );
        let f = hit_beats(&p, 2, bpm);
        let steps = (bar / 0.25).round() as usize;
        assert_eq!(f.len(), 2 * steps, "{ts:?}: fill hits {f:.3?}");
        assert!(near(f[0], 3.0 * bar), "{ts:?}: fill starts at {:.3}", f[0]);
        assert!(f[steps - 1] < 4.0 * bar, "{ts:?}: fill runs past its bar");
        assert!(
            near(f[steps], 7.0 * bar),
            "{ts:?}: second fill {:.3}",
            f[steps]
        );
        // The engine says which bar of the pass it is on.
        assert_eq!(p.shared.scope[scope::METER_NUM].get() as u32, ts.0);
        assert_eq!(p.shared.scope[scope::METER_DEN].get() as u32, ts.1);
    }
}

/// Item 5: the host's bar start sets the bar grid (a time signature that
/// changes in the song, a bar 0 that is not at beat 0).
#[test]
fn the_hosts_bar_start_sets_the_grid() {
    let bpm = 120.0;
    let spb = 60.0 / bpm * SR as f64;
    let mut p = instance(SR);
    set_pattern(&p, 0, &format!("res=1/16 {}", one_bar_lane(3.0, 0, '7')));
    let v = pulse_only();
    // 3/4 bars from beat 1.0: 1, 4, 7, ...
    let bs = |b: f64| Some(1.0 + ((b - 1.0) / 3.0).floor() * 3.0);
    play(&mut p, &v, 0, (11.5 * spb) as usize, bpm, Some((3, 4)), &bs);
    let h = hit_beats(&p, 0, bpm);
    let want = [1.0, 4.0, 7.0, 10.0];
    assert_eq!(h.len(), want.len(), "{h:.3?}");
    for (a, b) in h.iter().zip(want) {
        assert!(near(*a, b), "hit at {a:.3}, want {b} ({h:.3?})");
    }
}

fn private_data() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("nirudamb-data-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        std::env::set_var("XDG_DATA_HOME", &d);
    });
}

/// Item 5: Resample in 3/4 starts on a bar line and records 3/4 bars.
/// 0.19.0 waited for a 4-beat line and recorded 4 beats a bar.
#[test]
fn resample_in_three_four_records_three_beat_bars() {
    private_data();
    let mut v = crate::tests::defaults();
    for k in 0..CHANNELS {
        v[ch(k, C_MUTE)] = if k == 0 { 0.0 } else { 1.0 };
    }
    v[ch(0, C_SOURCE)] = SRC_DRONE as f32;
    v[RS_SOURCE] = 0.0;
    v[RS_DEST] = 5.0;
    v[RS_BARS] = 1.0; // two bars
    v[P_RUN] = 0.0;
    let mut p = instance(SR);
    p.shared.apply(&v, "test", false);
    let bpm = 120.0;
    let spb = 60.0 / bpm * SR as f64;
    let mut pos = 0usize;
    let mut l = vec![0.0f32; BLOCK];
    let mut r = vec![0.0f32; BLOCK];
    let mut step = |p: &mut NiruDamb, notes: &[Note], pos: &mut usize| {
        let t = host(bpm, *pos as f64 / spb, Some((3, 4)), None);
        p.damb.process(&v, &t, notes, &mut l, &mut r, &mut []);
        *pos += BLOCK;
    };
    let chord = [Note {
        offset: 0,
        kind: NoteKind::On {
            key: 48,
            velocity: 0.8,
        },
        channel: 0,
    }];
    step(&mut p, &chord, &mut pos);
    // To beat 4.1: past a 4/4 line, inside the second 3/4 bar.
    while (pos as f64) < 4.1 * spb {
        step(&mut p, &[], &mut pos);
    }
    p.shared.scope[scope::RS_STATE].set(live::RS_ASK);
    let t0 = std::time::Instant::now();
    let mut started = None;
    loop {
        let st = p.shared.scope[scope::RS_STATE].get();
        if st == live::RS_IDLE && started.is_some() {
            break;
        }
        assert!(t0.elapsed().as_secs() < 30, "stuck in state {st}");
        let at = pos;
        step(&mut p, &[], &mut pos);
        if started.is_none() && p.shared.scope[scope::RS_STATE].get() == live::RS_RECORDING {
            started = Some(at);
        }
        if p.shared.scope[scope::RS_STATE].get() != live::RS_RECORDING {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    // It started in the block holding beat 6 (the 3/4 bar line), not 8.
    let s = started.unwrap() as f64 / spb;
    assert!(
        s <= 6.0 && s + BLOCK as f64 / spb > 6.0,
        "recording started in the block at beat {s:.3}"
    );
    let path = p.shared.string(STR_SAMPLE + 5);
    let w = niruaudio::wav::parse(&std::fs::read(&path).unwrap()).unwrap();
    let want = (6.0 * spb) as usize + (crate::sampler::XFADE_S * SR) as usize;
    assert_eq!(w.channels[0].len(), want, "two 3/4 bars and the crossfade");
}

/// Item 6: PULSE's Output sends it to the main mix, its own aux output
/// (the 7th, "PULSE") or both, like the channels' Output.
#[test]
fn pulse_output_main_own_or_both() {
    assert_eq!(NiruDamb::aux_outputs().len(), CHANNELS + 1);
    assert_eq!(NiruDamb::aux_outputs()[CHANNELS], "PULSE");
    assert_eq!(PARAMS[P_OUT].key, "pulse_out");
    let bpm = 120.0;
    let spb = 60.0 / bpm * SR as f64;
    let mut energy = Vec::new();
    for out in 0..3 {
        let mut p = instance(SR);
        set_pattern(&p, 0, "res=1/16 v1=7...7...7...7...");
        let mut v = pulse_only();
        v[P_OUT] = out as f32;
        let mut bufs: Vec<Vec<f32>> = (0..2 * (CHANNELS + 1)).map(|_| vec![0.0; BLOCK]).collect();
        let mut l = vec![0.0; BLOCK];
        let mut r = vec![0.0; BLOCK];
        let (mut main, mut own) = (0.0f64, 0.0f64);
        let mut pos = 0;
        while pos < (4.0 * spb) as usize {
            let t = host(bpm, pos as f64 / spb, None, None);
            {
                let mut it = bufs.iter_mut();
                let mut aux: Vec<(&mut [f32], &mut [f32])> = (0..CHANNELS + 1)
                    .map(|_| {
                        let a = it.next().unwrap();
                        let b = it.next().unwrap();
                        (&mut a[..], &mut b[..])
                    })
                    .collect();
                p.damb.process(&v, &t, &[], &mut l, &mut r, &mut aux);
            }
            // Skip the first 20 ms (the glide from the default).
            if pos as f32 > 0.02 * SR {
                main += l
                    .iter()
                    .chain(r.iter())
                    .map(|x| (*x as f64).powi(2))
                    .sum::<f64>();
                own += bufs[2 * CHANNELS]
                    .iter()
                    .chain(bufs[2 * CHANNELS + 1].iter())
                    .map(|x| (*x as f64).powi(2))
                    .sum::<f64>();
            }
            pos += BLOCK;
        }
        eprintln!("out {out}: main {main:.4}, own {own:.4}");
        energy.push((main, own));
    }
    let (m0, o0) = energy[0];
    let (m1, o1) = energy[1];
    let (m2, o2) = energy[2];
    assert!(m0 > 1.0 && o0 == 0.0, "Main: {m0} {o0}");
    assert!(m1 > 1.0 && o1 > 1.0, "Main+Own: {m1} {o1}");
    assert!(o2 > 1.0, "Own: {o2}");
    // Own: only the master's sends (none here) and nothing dry in main.
    assert!(m2 < m0 * 1e-3, "Own still in main: {m2} against {m0}");
}

/// Item 10: the LIVE page shows PULSE running or stopped, its pattern
/// and the bar in its pass.
#[test]
fn live_page_shows_the_pulse_state() {
    let bpm = 120.0;
    let spb = 60.0 / bpm * SR as f64;
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v1=7...............");
    set_pattern(&p, PAT_FILL, "res=1/16 v3=3333333333333333");
    let mut v = pulse_only();
    v[P_FILL] = 1.0; // every 4 bars
    let mut seen = Vec::new();
    let mut pos = 0;
    while pos < (16.0 * 4.0 * spb) as usize {
        play(&mut p, &v, pos, pos + BLOCK, bpm, None, &no_bar_start);
        let sc = &p.shared.scope;
        let s = crate::ui::live_pulse_text(sc).0;
        if seen.last() != Some(&s) {
            seen.push(s);
        }
        pos += BLOCK;
    }
    eprintln!("{seen:?}");
    assert_eq!(
        seen[..4],
        [
            "PULSE 1   BAR 1/4",
            "PULSE 1   BAR 2/4",
            "PULSE 1   BAR 3/4",
            "PULSE FILL   BAR 4/4"
        ]
    );
    v[P_RUN] = 0.0;
    play(&mut p, &v, pos, pos + BLOCK, bpm, None, &no_bar_start);
    let (s, lit) = crate::ui::live_pulse_text(&p.shared.scope);
    assert_eq!((s.as_str(), lit), ("PULSE STOPPED", false));
}

/// Item 15a: a hit of the last bar that lands after the bar line (here a
/// swung three-hit ratchet on step 16) is heard when the next bar plays a
/// pattern of another resolution. 0.19.0 dropped it.
#[test]
fn late_hits_cross_into_a_bar_of_another_resolution() {
    let bpm = 120.0;
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v2=7...............");
    pulse::set_step(
        &p.shared,
        0,
        0,
        15,
        Step {
            vel: 7,
            prob: 0,
            ratchet: 3,
        },
    );
    // The variation (every 2nd bar) at 1/8.
    set_pattern(&p, PAT_VAR, "res=1/8 v2=7.......");
    let mut v = pulse_only();
    v[P_SWING] = 100.0;
    v[P_VAR] = 2.0;
    let spb = 60.0 / bpm * SR as f64;
    play(
        &mut p,
        &v,
        0,
        (7.9 * spb) as usize,
        bpm,
        None,
        &no_bar_start,
    );
    // (From beat 1: the song's start plays the tail of step 16 before it.)
    let h: Vec<f64> = hit_beats(&p, 0, bpm)
        .into_iter()
        .filter(|b| *b > 1.0)
        .collect();
    eprintln!("voice 1: {h:.3?}");
    // Step 15 at 3.75, swung by half a step: 3.875, then 3.958 and
    // 4.042 (past the bar line).
    let want = [3.875, 3.875 + 0.25 / 3.0, 3.875 + 0.5 / 3.0];
    assert_eq!(h.len(), 3, "{h:.3?}");
    for (a, b) in h.iter().zip(want) {
        assert!(near(*a, b), "hit at {a:.3}, want {b:.3} ({h:.3?})");
    }
    // Same resolution: unchanged (the late hit was never lost there).
    let mut p = instance(SR);
    set_pattern(&p, 0, "res=1/16 v2=7...............");
    pulse::set_step(
        &p.shared,
        0,
        0,
        15,
        Step {
            vel: 7,
            prob: 0,
            ratchet: 3,
        },
    );
    set_pattern(&p, PAT_VAR, "res=1/16 v2=7...............");
    play(
        &mut p,
        &v,
        0,
        (7.9 * spb) as usize,
        bpm,
        None,
        &no_bar_start,
    );
    let n = hit_beats(&p, 0, bpm).iter().filter(|b| **b > 1.0).count();
    assert_eq!(n, 3);
}

/// Item 15b: two clicks on PULSE voices in one block are both heard.
/// 0.19.0 had one scope slot: the second click replaced the first.
#[test]
fn two_editor_clicks_in_one_block_both_play() {
    let mut p = instance(SR);
    let mut v = pulse_only();
    v[P_RUN] = 0.0;
    live::play_pulse(&p.shared, 2, 0.85);
    live::play_pulse(&p.shared, 2, 0.85);
    live::play_pulse(&p.shared, 5, 0.85);
    play(&mut p, &v, 0, BLOCK, 120.0, None, &no_bar_start);
    assert_eq!(p.damb.pulse.played[2], 2, "both clicks on voice 3");
    assert_eq!(p.damb.pulse.played[5], 1);
    play(&mut p, &v, BLOCK, 2 * BLOCK, 120.0, None, &no_bar_start);
    assert_eq!(p.damb.pulse.played[2], 2, "played once each");
}

/// Item 15d: a full editor note queue still takes every note-off (and a
/// panic). 0.19.0 refused them once note-ons had filled it.
#[test]
fn a_full_note_queue_keeps_room_for_note_offs() {
    let q = live::NoteQueue::new();
    let mut ons = 0;
    while q.push(true, (ons % 128) as u8, 100) {
        ons += 1;
        assert!(ons < 1000);
    }
    for k in 0..128u8 {
        assert!(
            q.push(false, k, 0),
            "note-off {k} refused with {ons} note-ons queued"
        );
    }
    // Everything comes out in order.
    let mut n = 0;
    while let Some((on, _, _)) = q.pop() {
        assert_eq!(on, n < ons);
        n += 1;
    }
    assert_eq!(n, ons + 128);
    // Room for a panic too, once offs are taken.
    for _ in 0..200 {
        q.push(true, 60, 100);
    }
    assert!(q.push_panic());
}

/// The app's time signature setting steps through its list and reads
/// back from app.conf text.
#[test]
fn app_meter_setting() {
    use crate::ui::{next_meter, parse_meter, METERS};
    let mut m = (4, 4);
    let mut seen = Vec::new();
    for _ in 0..METERS.len() {
        m = next_meter(m);
        seen.push(m);
    }
    assert_eq!(m, (4, 4));
    assert!(seen.contains(&(7, 8)) && seen.contains(&(6, 8)));
    assert_eq!(parse_meter(" 7/8 "), Some((7, 8)));
    assert_eq!(parse_meter("9/7"), None);
    assert_eq!(next_meter((9, 7)), (4, 4));
    assert_eq!(niruaudio::plugin::meter_beats((7, 8)), 3.5);
    assert_eq!(niruaudio::plugin::meter_beats((0, 4)), 4.0);
}
