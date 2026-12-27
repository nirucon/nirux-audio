//! 1.9.0 hw: hardware inserts on the engine's own test backend. A
//! software cable (`Cable`) takes the insert's hardware sends and plays
//! them back into the device inputs a known number of frames later,
//! across any block size: the routing, MIX lined up with the dry sound,
//! PING sample exact, the feedback safety, the delay compensation that
//! changes while playing (no click, the tracks stay lined up) and the
//! real-time render's capture.
use super::host::{pair, render, Host};
use super::media::write_wav_f32;
use super::rt::{Capture, Cmd, Rt, PDC_XF};
use super::tests::{audio_clip, op, tmp};
use crate::hwinsert::{self, HwInsert, HwRun, Muted, PING_DONE};
use crate::model::*;
use crate::ops::{Op, TrackField};
use niruio::multi::{Hw, HW_SENDS};

const RATE: f32 = 48000.0;

/// The master's look-ahead (every mix is this late, limiter or not).
fn look() -> usize {
    super::dsp::limiter_look(RATE)
}

/// A cable from hardware send `out` back into input `input`, `delay`
/// frames late, with `gain`, and an extra signal on the input (`extra`,
/// by frame).
struct Cable {
    out: usize,
    input: usize,
    delay: usize,
    gain: f32,
    line: Vec<f32>,
    at: usize,
    extra: Option<Box<dyn FnMut(usize) -> f32>>,
}

impl Cable {
    fn new(out: usize, input: usize, delay: usize) -> Cable {
        Cable {
            out,
            input,
            delay,
            gain: 1.0,
            line: Vec::new(),
            at: 0,
            extra: None,
        }
    }

    /// One callback of `n` frames: (main left, main right). As on a real
    /// interface, what goes out in a callback comes back in a later one:
    /// the round trip is at least the buffer.
    fn run(&mut self, rt: &mut Rt, n: usize) -> (Vec<f32>, Vec<f32>) {
        assert!(
            self.delay >= n || self.gain == 0.0,
            "a cable shorter than the buffer"
        );
        let nin = self.input.max(self.out) + 2;
        let mut ins = vec![vec![0.0f32; n]; nin];
        for (k, v) in ins[self.input].iter_mut().enumerate() {
            let i = self.at + k;
            let back = if i >= self.delay {
                self.line.get(i - self.delay).copied().unwrap_or(0.0)
            } else {
                0.0
            };
            let x = self.extra.as_mut().map(|f| f(i)).unwrap_or(0.0);
            *v = back * self.gain + x;
        }
        let mut sends: Vec<Vec<f32>> = vec![vec![0.0; n]; HW_SENDS];
        let (mut l, mut r, mut c, mut d) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        {
            let mut it = sends.iter_mut();
            let mut hw: Hw = std::array::from_fn(|_| it.next().map(|v| v.as_mut_slice()));
            let slices: Vec<&[f32]> = ins.iter().map(|v| v.as_slice()).collect();
            let mut aux: niruio::multi::Aux = Default::default();
            rt.process_io(&slices, [&mut l, &mut r, &mut c, &mut d], &mut aux, &mut hw);
        }
        self.line.extend_from_slice(&sends[self.out]);
        self.at += n;
        (l, r)
    }
}

/// Noise (deterministic), mono.
fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.5
        })
        .collect()
}

fn sine(n: usize, hz: f32, amp: f32) -> Vec<f32> {
    (0..n)
        .map(|k| amp * (std::f32::consts::TAU * hz * k as f32 / RATE).sin())
        .collect()
}

/// A project with audio tracks playing `files` from the start, no
/// limiter, the first track with a hardware insert `h`; (project, the
/// tracks, the insert's slot).
fn project(d: &std::path::Path, sources: &[Vec<f32>], h: &HwInsert) -> (Project, Vec<u32>, u32) {
    let mut p = Project::new("hw");
    p.master.limiter = false;
    let mut ids = Vec::new();
    for (k, x) in sources.iter().enumerate() {
        let rel = format!("media/src{k}.wav");
        write_wav_f32(&d.join(&rel), RATE as u32, &[x]).unwrap();
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: format!("T{k}"),
                plugin: None,
                index: None,
            },
        );
        let id = p.tracks.last().unwrap().id;
        op(
            &mut p,
            Op::AddClip {
                track: id,
                clip: audio_clip(&rel, 0.0, x.len() as u64),
            },
        );
        ids.push(id);
    }
    op(
        &mut p,
        Op::AddSlot {
            track: ids[0],
            plugin: hwinsert::SLUG.into(),
            instrument: false,
            index: None,
            state: h.to_state(),
        },
    );
    let slot = p.tracks[0].fx[0].id;
    (p, ids, slot)
}

/// The insert on, reporting `latency`.
fn enable(host: &mut Host, slot: u32, latency: u32) {
    host.hw_env.insert(
        slot,
        HwRun {
            enabled: true,
            latency,
        },
    );
}

fn play(
    host: &mut Host,
    rt: &mut Rt,
    cable: &mut Cable,
    frames: usize,
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    host.send(Cmd::Locate(0));
    host.send(Cmd::Play);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    while l.len() < frames {
        let (a, b) = cable.run(rt, block);
        l.extend(a);
        r.extend(b);
        host.collect();
    }
    l.truncate(frames);
    r.truncate(frames);
    (l, r)
}

fn mono_insert(mix: f32, flip: bool) -> HwInsert {
    HwInsert {
        out: 2,
        input: 3,
        stereo: false,
        mix,
        flip,
        ..HwInsert::default()
    }
}

#[test]
fn the_return_lines_up_with_the_dry_sound() {
    let d = tmp("hw-route");
    let x = noise(24_000, 9);
    for block in [64usize, 256, 1000] {
        // The round trip: one buffer and 137 frames of converters.
        let trip = block + 137;
        // MIX 50 % with the return flipped: the hardware (a plain cable,
        // as late as the latency) cancels the dry sound to nothing, so the
        // two are lined up to the sample.
        let (p, _, slot) = project(&d, std::slice::from_ref(&x), &mono_insert(0.5, true));
        let (mut host, mut rt) = pair(RATE, None);
        enable(&mut host, slot, trip as u32);
        host.sync(&p, &d);
        let mut cable = Cable::new(2, 3, trip);
        let (l, _) = play(&mut host, &mut rt, &mut cable, 20_000, block);
        let left = l[1000..19_000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(left < 1e-5, "block {block}: {left}");
        // Without the flip, MIX 100 %: exactly the source, as late as
        // the whole mix (the round trip and the master's look-ahead), and
        // the send is the source itself.
        let (p, _, slot) = project(&d, std::slice::from_ref(&x), &mono_insert(1.0, false));
        let (mut host, mut rt) = pair(RATE, None);
        enable(&mut host, slot, trip as u32);
        host.sync(&p, &d);
        let md = host.mix_delay;
        assert_eq!(md, trip + look());
        let mut cable = Cable::new(2, 3, trip);
        let (l, _) = play(&mut host, &mut rt, &mut cable, 20_000, block);
        // A mono source pans to the centre (-3 dB on each side).
        let g = super::dsp::pan_mono(0.0).0;
        for k in [md, md + 500, 9_999, 19_000] {
            assert!((l[k] - g * x[k - md]).abs() < 1e-5, "block {block} at {k}");
        }
        assert!((cable.line[10] - x[10]).abs() < 1e-6);
    }
}

#[test]
fn an_insert_that_is_off_passes_the_dry_sound_and_sends_nothing() {
    let d = tmp("hw-off");
    let x = noise(8_000, 3);
    let (p, _, _) = project(&d, std::slice::from_ref(&x), &mono_insert(1.0, false));
    let (mut host, mut rt) = pair(RATE, None);
    // Not in `hw_env`: off (no device with those channels).
    host.sync(&p, &d);
    assert_eq!(host.mix_delay, look());
    let mut cable = Cable::new(2, 3, 256);
    let (l, _) = play(&mut host, &mut rt, &mut cable, 6_000, 256);
    let g = super::dsp::pan_mono(0.0).0;
    assert!((l[100 + look()] - g * x[100]).abs() < 1e-6);
    assert!(cable.line.iter().all(|v| *v == 0.0));
    // An offline render (an export without the hardware) is the dry sound.
    let (rl, _) = render(&p, &d, RATE, 0, 6_000, 256);
    assert!((rl[100] - g * x[100]).abs() < 1e-6);
}

/// PING through a cable of `delay` frames with callbacks of `block`.
fn ping_with(delay: usize, block: usize, gain: f32) -> Result<u32, hwinsert::PingFail> {
    let d = tmp("hw-ping");
    let (p, _, slot) = project(&d, &[noise(1000, 1)], &mono_insert(1.0, false));
    let (mut host, mut rt) = pair(RATE, None);
    enable(&mut host, slot, 0);
    host.sync(&p, &d);
    let ctl = host.slots[&slot].hw.clone().unwrap();
    let mut cable = Cable::new(2, 3, delay);
    cable.gain = gain;
    if gain == 0.0 {
        cable.delay = 0;
    }
    cable.run(&mut rt, block);
    assert!(ctl.ask_ping(RATE as u32));
    // Stopped: a hardware insert never sleeps, so it runs.
    let mut n = 0;
    while ctl.ping.load(std::sync::atomic::Ordering::Acquire) != PING_DONE {
        cable.run(&mut rt, block);
        n += block;
        assert!(n < 10 * RATE as usize, "the ping did not end");
    }
    ctl.take_ping().unwrap()
}

#[test]
fn ping_finds_the_round_trip_exactly() {
    // A cable of 137 frames, at the buffers it fits in.
    for block in [16usize, 32, 64, 100, 128] {
        assert_eq!(ping_with(137, block, 1.0), Ok(137), "block {block}");
    }
    // At larger buffers the round trip is at least a buffer: 137 frames
    // more than one (as an interface's converters add), found exactly.
    for block in [256usize, 1000, 1024, 2048] {
        let trip = block + 137;
        assert_eq!(
            ping_with(trip, block, 1.0),
            Ok(trip as u32),
            "block {block}"
        );
    }
    for delay in [512usize, 3001, 12_345] {
        assert_eq!(
            ping_with(delay, 256, 0.3),
            Ok(delay as u32),
            "delay {delay}"
        );
    }
    // Polarity flipped by the hardware: still the lag.
    assert_eq!(ping_with(393, 256, -0.5), Ok(393));
    // Nothing comes back.
    assert_eq!(ping_with(393, 256, 0.0), Err(hwinsert::PingFail::Silent));
}

#[test]
fn the_pinged_latency_reaches_the_delay_compensation() {
    let d = tmp("hw-pdc");
    let x = noise(4_000, 2);
    let (p, _, slot) = project(&d, &[x.clone(), x.clone()], &mono_insert(1.0, false));
    let (mut host, _rt) = pair(RATE, None);
    enable(&mut host, slot, 137);
    host.sync(&p, &d);
    assert_eq!(host.mix_delay, 137 + look());
    assert_eq!(host.slots[&slot].latency, 137);
    // Bypassed: nothing to compensate.
    let mut q = p.clone();
    op(&mut q, Op::BypassSlot { id: slot, on: true });
    host.sync(&q, &d);
    assert_eq!(host.mix_delay, look());
}

#[test]
fn a_bus_with_latency_is_lined_up_with_the_tracks() {
    // A hardware insert on a drum bus: the tracks through it and the
    // tracks beside it reach the master together.
    let d = tmp("hw-bus");
    let x = noise(10_000, 5);
    let mut p = Project::new("bus");
    p.master.limiter = false;
    let rel = "media/x.wav";
    write_wav_f32(&d.join(rel), RATE as u32, &[&x]).unwrap();
    for name in ["KICK", "BASS"] {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.into(),
                plugin: None,
                index: None,
            },
        );
        let id = p.tracks.last().unwrap().id;
        op(
            &mut p,
            Op::AddClip {
                track: id,
                clip: audio_clip(rel, 0.0, x.len() as u64),
            },
        );
    }
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Bus,
            name: "DRUMS".into(),
            plugin: None,
            index: None,
        },
    );
    let (kick, bass, bus) = (p.tracks[0].id, p.tracks[1].id, p.tracks[2].id);
    op(
        &mut p,
        Op::SetTrack {
            id: kick,
            field: TrackField::Output(Some(bus)),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: kick,
            field: TrackField::Pan(-1.0),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: bass,
            field: TrackField::Pan(1.0),
        },
    );
    op(
        &mut p,
        Op::AddSlot {
            track: bus,
            plugin: hwinsert::SLUG.into(),
            instrument: false,
            index: None,
            // MIX 0: only the dry sound, delayed by the latency (the
            // cable plays no part).
            state: HwInsert {
                stereo: true,
                ..mono_insert(0.0, false)
            }
            .to_state(),
        },
    );
    let slot = p.track(bus).unwrap().fx[0].id;
    let (mut host, mut rt) = pair(RATE, None);
    enable(&mut host, slot, 300);
    host.sync(&p, &d);
    assert_eq!(host.mix_delay, 300 + look());
    let mut cable = Cable::new(2, 3, 300);
    let (l, r) = play(&mut host, &mut rt, &mut cable, 9_000, 256);
    // KICK (left, through the bus and its 300 frames) against BASS
    // (right): the same shape at the same time.
    let k = (2_000..8_000)
        .max_by(|a, b| l[*a].abs().total_cmp(&l[*b].abs()))
        .unwrap();
    let ratio = l[k] / r[k];
    for i in 2_000..8_000 {
        assert!((l[i] - ratio * r[i]).abs() < 1e-4, "at {i}");
    }
}

#[test]
fn a_latency_change_while_playing_crossfades_and_keeps_the_tracks_together() {
    let d = tmp("hw-live");
    let x = sine(96_000, 220.0, 0.5);
    // Track 0 (left) has the insert at MIX 0 (its dry sound, delayed by
    // the latency it reports); track 1 (right) has nothing.
    let (mut p, ids, slot) = project(&d, &[x.clone(), x.clone()], &mono_insert(0.0, false));
    for (id, pan) in [(ids[0], -1.0), (ids[1], 1.0)] {
        op(
            &mut p,
            Op::SetTrack {
                id,
                field: TrackField::Pan(pan),
            },
        );
    }
    let (mut host, mut rt) = pair(RATE, None);
    enable(&mut host, slot, 0);
    host.sync(&p, &d);
    let mut cable = Cable::new(2, 3, 256);
    host.send(Cmd::Locate(0));
    host.send(Cmd::Play);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let block = 256;
    let mut changed_at = 0;
    while l.len() < 60_000 {
        if l.len() == 20_480 {
            // A PING came back: 137 frames, compensated while it plays.
            enable(&mut host, slot, 137);
            host.sync(&p, &d);
            changed_at = l.len();
        }
        let (a, b) = cable.run(&mut rt, block);
        l.extend(a);
        r.extend(b);
        host.collect();
    }
    assert!(changed_at > 0);
    // No click: the largest step stays that of the sine itself.
    let natural = 0.5 * std::f32::consts::TAU * 220.0 / RATE;
    for ch in [&l, &r] {
        let step = ch
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(step < 1.6 * natural, "step {step} against {natural}");
    }
    // Before and after the crossfade the two tracks are together.
    for i in (1_000..20_000).chain(changed_at + 2 * PDC_XF..59_000) {
        assert!((l[i] - r[i]).abs() < 1e-5, "at {i}: {} {}", l[i], r[i]);
    }
    // And afterwards both are 137 frames later than before.
    let i = 40_000;
    let md = 137 + look();
    assert!((r[i] - x[i - md] * super::dsp::pan_mono(1.0).1).abs() < 1e-4);
}

#[test]
fn offline_renders_are_unchanged_by_the_crossfade() {
    // An offline render jumps to its delays (it starts again when a
    // latency moves): the same samples as before 1.9.0's crossfade.
    let d = tmp("hw-offline");
    let x = noise(12_000, 4);
    let (p, _, _) = project(&d, std::slice::from_ref(&x), &mono_insert(1.0, false));
    let (a, _) = render(&p, &d, RATE, 0, 10_000, 256);
    let (b, _) = render(&p, &d, RATE, 0, 10_000, 1024);
    assert_eq!(a, b);
}

/// The safety with `input` coming in on the return (the send silent).
fn safety(h: HwInsert, input: impl FnMut(usize) -> f32 + 'static) -> Option<Muted> {
    let d = tmp("hw-safe");
    let (p, _, slot) = project(&d, &[vec![0.0; 100]], &h);
    let (mut host, mut rt) = pair(RATE, None);
    enable(&mut host, slot, 0);
    host.sync(&p, &d);
    let ctl = host.slots[&slot].hw.clone().unwrap();
    let mut cable = Cable::new(2, 3, 0);
    cable.gain = 0.0;
    cable.extra = Some(Box::new(input));
    for _ in 0..(RATE as usize / 256) {
        cable.run(&mut rt, 256);
        if ctl.muted().is_some() {
            break;
        }
    }
    let m = ctl.muted();
    if m.is_some() {
        // Muted: the return is not heard (once the master's look-ahead
        // has played out), nothing is sent.
        cable.run(&mut rt, 256);
        let (l, _) = cable.run(&mut rt, 256);
        assert!(l.iter().all(|v| v.abs() < 1e-6));
        assert!(cable.line.iter().all(|v| *v == 0.0));
        // REARM plays again.
        ctl.rearm.store(true, std::sync::atomic::Ordering::Release);
        cable.extra = None;
        cable.run(&mut rt, 256);
        assert!(ctl.muted().is_none());
    }
    m
}

#[test]
fn the_safety_mutes_a_return_that_runs_away() {
    // +12 dB on a return at -4.4 dBFS: +7.6 dBFS for 50 ms.
    let loud = HwInsert {
        return_db: 12.0,
        ..mono_insert(1.0, false)
    };
    let s = sine(48_000, 300.0, 0.6);
    assert_eq!(safety(loud, move |i| s[i % s.len()]), Some(Muted::Level));
    // A howl that rises 4 dB every 10 ms from -70 dBFS with no send.
    let howl = move |i: usize| {
        let db = -70.0 + 4.0 * (i as f32 / 480.0);
        let g = 10f32.powf(db.min(-1.0) / 20.0);
        g * (std::f32::consts::TAU * 1000.0 * i as f32 / RATE).sin()
    };
    assert_eq!(safety(mono_insert(1.0, false), howl), Some(Muted::Runaway));
    // The input clipping for 50 ms.
    assert_eq!(
        safety(mono_insert(1.0, false), |i| if i % 2 == 0 {
            1.0
        } else {
            -1.0
        }),
        Some(Muted::Clip)
    );
    // Music at a sane level never trips it.
    let m = sine(48_000, 110.0, 0.5);
    assert_eq!(
        safety(mono_insert(1.0, false), move |i| m[i % m.len()]),
        None
    );
}

#[test]
fn a_real_time_capture_is_the_export_with_the_insert_bypassed_or_dry() {
    // The live engine's capture of the master (as a real-time export
    // takes it) gives what the offline render gives for the same project.
    let d = tmp("hw-capture");
    let x = noise(20_000, 8);
    let (mut p, _, slot) = project(&d, std::slice::from_ref(&x), &mono_insert(1.0, false));
    p.master.limiter = true;
    op(&mut p, Op::BypassSlot { id: slot, on: true });
    let frames = 18_000;
    let (ol, or) = render(&p, &d, RATE, 0, frames, 256);
    let (mut host, mut rt) = pair(RATE, None);
    host.sync(&p, &d);
    let lat = host.mix_delay;
    let cap = Capture::new(frames + lat, false, 0, RATE, 1e-5);
    host.send(Cmd::Capture(Some(cap)));
    host.send(Cmd::Locate(0));
    host.send(Cmd::Play);
    let mut cable = Cable::new(2, 3, 512);
    let mut got = None;
    for _ in 0..200 {
        cable.run(&mut rt, 512);
        host.collect();
        if let Some(c) = host.captured.take() {
            got = Some(c);
            break;
        }
    }
    let c = got.expect("the capture came back");
    assert!(c.full);
    assert_eq!(c.at, frames + lat);
    for k in [0usize, 100, 9_000, frames - 1] {
        assert!((c.l[k + lat] - ol[k]).abs() < 1e-6, "at {k}");
        assert!((c.r[k + lat] - or[k]).abs() < 1e-6, "at {k}");
    }
    // Cancelled: it comes back at once, not full.
    host.send(Cmd::Capture(Some(Capture::new(
        1_000_000, false, 0, RATE, 1e-5,
    ))));
    cable.run(&mut rt, 512);
    host.send(Cmd::Capture(None));
    cable.run(&mut rt, 512);
    host.collect();
    assert!(host.captured.take().is_some_and(|c| !c.full));
}

#[test]
fn the_settings_survive_the_project_file_and_a_missing_channel_bypasses() {
    let d = tmp("hw-save");
    let h = HwInsert {
        out: 4,
        input: 5,
        stereo: true,
        send_db: -6.0,
        return_db: 3.0,
        mix: 0.7,
        flip: true,
        name: "1176".into(),
        ping: Some(hwinsert::Ping {
            frames: 311,
            device: "UMC1820".into(),
            rate: 48_000,
            buffer: 256,
        }),
    };
    let (p, _, slot) = project(&d, &[noise(100, 1)], &h);
    let text = serde_json::to_string_pretty(&p).unwrap();
    let back: Project = serde_json::from_str(&text).unwrap();
    let s = back.slot(slot).unwrap();
    assert_eq!(s.plugin, hwinsert::SLUG);
    assert_eq!(HwInsert::parse(&s.state), h);
    // The owner's interface: OUT 5/6, IN 6/7, a fresh ping.
    let umc = hwinsert::DeviceIo {
        device: "UMC1820".into(),
        rate: 48_000,
        buffer: 256,
        outputs: 10,
        inputs: 18,
        sends: true,
        taken: vec![(2, "the CUE outputs".into())],
        estimate: 400,
    };
    assert_eq!(hwinsert::check(&h, &umc), Ok(()));
    assert_eq!(hwinsert::latency_on(&h, &umc), 311);
    // A laptop: two outputs. The insert stays, bypassed, with a note.
    let laptop = hwinsert::DeviceIo {
        device: "Built-in".into(),
        outputs: 2,
        inputs: 2,
        sends: true,
        estimate: 900,
        ..umc.clone()
    };
    assert_eq!(
        hwinsert::check(&h, &laptop),
        Err("this device has no OUT 5".into())
    );
    // Another buffer: the ping is stale, the estimate is used.
    let other = hwinsert::DeviceIo {
        buffer: 128,
        ..umc.clone()
    };
    assert!(!h.ping_fresh(&other.device, other.rate, other.buffer));
    assert_eq!(hwinsert::latency_on(&h, &other), 400);
    // The main outputs and a used output are refused; ALSA has no sends.
    let main = HwInsert {
        out: 0,
        ..h.clone()
    };
    assert!(hwinsert::check(&main, &umc).unwrap_err().contains("main"));
    let cue = HwInsert {
        out: 2,
        stereo: false,
        ..h.clone()
    };
    assert!(hwinsert::check(&cue, &umc).unwrap_err().contains("CUE"));
    let alsa = hwinsert::DeviceIo {
        sends: false,
        ..umc
    };
    assert!(hwinsert::check(&h, &alsa).unwrap_err().contains("JACK"));
    // An unreadable state is the defaults.
    assert_eq!(HwInsert::parse("garbage"), HwInsert::default());
}

#[test]
fn a_capture_through_the_engine_is_lined_up_and_written() {
    // CAPTURE as the engine runs it: the click train and the signal out
    // through the insert, the return recorded, lined up by the clicks and
    // checked against a PING over the same cable.
    let d = tmp("hw-cap");
    let (p, _, slot) = project(&d, &[noise(1000, 1)], &mono_insert(1.0, false));
    let (mut host, mut rt) = pair(RATE, None);
    enable(&mut host, slot, 0);
    host.sync(&p, &d);
    let ctl = host.slots[&slot].hw.clone().unwrap();
    let trip = 256 + 137;
    let ping = ping_with(trip, 256, 0.5).unwrap();
    assert_eq!(ping, trip as u32);
    let sig = crate::capture::own_signal(RATE as u32, 6.0);
    let (buf, head) = crate::capture::capture_buf(&sig, RATE as u32);
    let mut cable = Cable::new(2, 3, trip);
    cable.gain = 0.5;
    cable.run(&mut rt, 256);
    assert!(ctl.ask(Box::new(buf), true));
    // A PING asked meanwhile is refused (one at a time).
    assert!(!ctl.ask_ping(RATE as u32));
    let mut guard = 0;
    let got = loop {
        cable.run(&mut rt, 256);
        if let Some(b) = ctl.take_capture() {
            break b;
        }
        // A PING's result is never taken from a CAPTURE.
        assert!(ctl.take_ping().is_none());
        guard += 1;
        assert!(guard < 4000, "the capture did not end");
    };
    let (out, lag) = crate::capture::align(&got, head, sig.len()).unwrap();
    assert_eq!(lag, ping);
    let err = sig
        .iter()
        .zip(&out)
        .map(|(a, b)| (0.5 * a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(err < 1e-6, "{err}");
    let (pk, _) = crate::capture::check_levels(&out).unwrap();
    let meta = crate::capture::Meta {
        name: "CABLE".into(),
        signal: "nirudaw".into(),
        rate: RATE as u32,
        frames: sig.len(),
        ping_frames: ping,
        measured_frames: lag,
        aligned: true,
        input_peak_db: 0.0,
        output_peak_db: pk,
        output_rms_db: 0.0,
        insert: mono_insert(1.0, false),
        device: "test".into(),
        track: "T0".into(),
        made: 0,
    };
    let files = crate::capture::write(&d.join("captures/CABLE"), &sig, &out, &meta).unwrap();
    let (i, _) = niruaudio::audiofile::decode(&files[0]).unwrap();
    let (o, _) = niruaudio::audiofile::decode(&files[1]).unwrap();
    assert_eq!(i[0].len(), o[0].len());
    // 24-bit: the pair still lines up to the frame.
    let k = (0..sig.len())
        .max_by(|a, b| sig[*a].abs().total_cmp(&sig[*b].abs()))
        .unwrap();
    assert!((o[0][k] - 0.5 * i[0][k]).abs() < 1e-4);
}
