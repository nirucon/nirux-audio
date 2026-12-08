#![allow(clippy::needless_range_loop)]
use super::*;
use crate::engine::scope;
use crate::pattern::*;
use niruaudio::dsp::{db_to_gain, gain_to_db, Noise};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;

const SR: f32 = 48000.0;

struct Pre {
    values: Vec<f32>,
    data: String,
}

fn preset_named(name: &str) -> Pre {
    FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true))
        .find(|p| p.name == name)
        .map(|p| Pre {
            values: p.values,
            data: p.data.unwrap_or_default(),
        })
        .unwrap_or_else(|| panic!("{name}"))
}

fn plugin(sr: f32, v: &[f32], data: &str) -> (NiruShape, Arc<Shared>) {
    let shared = niruaudio::plugin::new_shared::<NiruShape>();
    shared.sample_rate.set(sr);
    for (i, x) in v.iter().enumerate() {
        shared.set(i, *x);
    }
    shared.set_data_hex(data);
    let p = NiruShape::new(sr, 512, shared.clone());
    (p, shared)
}

struct Run<'a> {
    transport: Transport,
    sidechain: Option<&'a [f32]>,
    block: usize,
}

impl Default for Run<'_> {
    fn default() -> Self {
        Run {
            transport: Transport::default(),
            sidechain: None,
            block: 256,
        }
    }
}

fn playing(bpm: f64, beats: f64) -> Transport {
    Transport {
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        ..Default::default()
    }
}

fn run_with(
    p: &mut NiruShape,
    shared: &Shared,
    v: &[f32],
    il: &[f32],
    ir: &[f32],
    o: &Run,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = il.to_vec();
    let mut r = ir.to_vec();
    let rate = shared.sample_rate.get();
    let mut start = 0;
    while start < l.len() {
        let end = (start + o.block).min(l.len());
        let mut tr = o.transport;
        if let Some(b) = tr.beats {
            tr.beats = Some(b + start as f64 / rate as f64 * tr.bpm() / 60.0);
        }
        let sc = o.sidechain.map(|s| (&s[start..end], &s[start..end]));
        let ctx = Context {
            transport: tr,
            shared,
            sample_rate: rate,
            notes: &[],
            block_offset: 0,
            sidechain: sc,
        };
        p.process(v, &ctx, &mut l[start..end], &mut r[start..end]);
        start = end;
    }
    for (a, b) in l.iter().zip(&r) {
        assert!(a.is_finite() && b.is_finite());
    }
    (l, r)
}

fn run_pre(pre: &Pre, input: &[f32], o: &Run) -> (Vec<f32>, Vec<f32>) {
    let (mut p, s) = plugin(SR, &pre.values, &pre.data);
    run_with(&mut p, &s, &pre.values, input, input, o)
}

fn dc(n: usize) -> Vec<f32> {
    vec![0.5; n]
}

fn sine(f: f32, db_peak: f32, n: usize) -> Vec<f32> {
    let a = db_to_gain(db_peak);
    (0..n)
        .map(|i| a * (TAU * f * i as f32 / SR).sin())
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// A preset made from the defaults with some values changed.
fn with(changes: &[(usize, f32)]) -> Vec<f32> {
    let mut v = defaults();
    for &(i, x) in changes {
        v[i] = x;
    }
    v
}

fn data(f: impl FnOnce(&mut DataBuilder)) -> String {
    let mut d = DataBuilder::default();
    f(&mut d);
    d.hex()
}

#[test]
fn nodes_and_steps_round_trip() {
    for k in 0..200u32 {
        let h = hash(k);
        let n = Node {
            x: (h & 0xfff) as u16,
            y: ((h >> 12) & 0x3ff) as f32 / 1023.0,
            tension: ((h >> 22) % 255) as f32 / 127.0 - 1.0,
            hold: h & 1 == 1,
        };
        let m = Node::decode(n.encode());
        assert_eq!(m.x, n.x);
        assert!((m.y - n.y).abs() < 1e-3 && (m.tension - n.tension).abs() < 0.01);
        assert_eq!(m.hold, n.hold);
    }
    let st = Steps::parse("X.x-.xx.X..x.x.xX.x--.x.Xx.x.x-.");
    assert_eq!(Steps::from_words(st.words()), st);
    // A pattern of all-zero words is the default; a written one reads back.
    let d = DataBuilder::default();
    let s = read_shape(|i| d.words[i], LANE_VOL, 0);
    assert_eq!(s.nodes(), default_shape(LANE_VOL, 0).nodes());
    let mut d = DataBuilder::default();
    d.shape(
        LANE_PAN,
        2,
        &[Node::new(100, 0.25), Node::new(3000, 0.75).step()],
    );
    let s = read_shape(|i| d.words[i], LANE_PAN, 2);
    assert_eq!(s.n, 2);
    assert!((s.value(0.5) - 0.5).abs() < 0.2);
    assert!((s.value(0.8) - 0.75).abs() < 1e-3, "a hold node holds");
}

#[test]
fn curves_interpolate_and_bend() {
    let s = Shape::from_nodes(&[Node::new(0, 0.0), Node::new(2048, 1.0)]);
    assert!((s.value(0.25) - 0.5).abs() < 1e-3);
    assert!(
        (s.value(0.75) - 0.5).abs() < 1e-3,
        "wraps back to the first node"
    );
    let up = Shape::from_nodes(&[Node::new(0, 0.0).curve(1.0), Node::new(2048, 1.0)]);
    let down = Shape::from_nodes(&[Node::new(0, 0.0).curve(-1.0), Node::new(2048, 1.0)]);
    assert!(up.value(0.25) < 0.1 && down.value(0.25) > 0.7);
}

#[test]
fn silence_in_gives_silence_out() {
    let x = vec![0.0; 96000];
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let pre = Pre {
            values: p.values,
            data: p.data.unwrap_or_default(),
        };
        let (l, r) = run_pre(
            &pre,
            &x,
            &Run {
                transport: playing(120.0, 0.0),
                ..Default::default()
            },
        );
        assert!(
            l.iter().chain(&r).all(|v| v.abs() < 1e-6),
            "{}: silence in, silence out",
            p.name
        );
    }
}

#[test]
fn stable_at_every_rate_with_extreme_settings() {
    let mut noise = Noise::new(7);
    for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
        for k in 0..12u32 {
            let mut v = defaults();
            for (i, p) in PARAMS.iter().enumerate() {
                let h = hash(k * 977 + i as u32);
                v[i] = match h % 3 {
                    0 => p.min,
                    1 => p.max,
                    _ => p.min + (p.max - p.min) * (h % 1000) as f32 / 1000.0,
                };
                if matches!(
                    p.kind,
                    niruaudio::param::Kind::Choice(_) | niruaudio::param::Kind::Toggle
                ) {
                    v[i] = v[i].round();
                }
            }
            let n = (sr * 0.6) as usize;
            let x: Vec<f32> = (0..n).map(|_| noise.next() * 0.7).collect();
            let (mut p, s) = plugin(sr, &v, "");
            let o = Run {
                transport: playing(40.0 + k as f64 * 20.0, 1.3),
                sidechain: Some(&x),
                block: 64 + 97 * k as usize,
            };
            let (l, r) = run_with(&mut p, &s, &v, &x, &x, &o);
            let peak = l.iter().chain(&r).fold(0.0f32, |a, b| a.max(b.abs()));
            // Resonant filter and +24 dB output at most.
            assert!(peak < 0.7 * 16.0 * 6.0, "{sr} {k}: {peak}");
        }
    }
}

/// Where the volume dips in each beat (pump on DC), in samples after the beat.
fn dips(out: &[f32], spb: f64, first_beat_at: f64) -> Vec<f64> {
    let mut v = Vec::new();
    let mut b = first_beat_at;
    while b + spb < out.len() as f64 {
        let a = b as usize;
        let e = (b + spb * 0.5) as usize;
        let (i, _) =
            out[a..e].iter().enumerate().fold(
                (0, f32::MAX),
                |m, (i, x)| if *x < m.1 { (i, *x) } else { m },
            );
        v.push(i as f64);
        b += spb;
    }
    v
}

#[test]
fn shapes_lock_to_the_song_position() {
    let mut pre = preset_named("Pump 1/4");
    pre.values[SMOOTH] = 0.5;
    for bpm in [70.0, 120.0, 143.0] {
        let start = 2.37; // beats
        let spb = SR as f64 * 60.0 / bpm;
        let x = dc((spb * 6.0) as usize);
        let (l, _) = run_pre(
            &pre,
            &x,
            &Run {
                transport: playing(bpm, start),
                ..Default::default()
            },
        );
        // The first whole beat after 2.37 is beat 3.
        let first = (3.0 - start) * spb;
        for d in dips(&l, spb, first) {
            assert!(
                d < 0.003 * SR as f64,
                "{bpm} BPM: the dip is {d} samples after the beat"
            );
        }
        assert!(l.iter().fold(1.0f32, |a, b| a.min(*b)) < 0.25 * 0.5);
    }
}

#[test]
fn shapes_run_free_at_the_host_tempo_when_stopped() {
    let mut pre = preset_named("Pump 1/4");
    pre.values[SMOOTH] = 0.5;
    let bpm = 100.0;
    let spb = SR as f64 * 60.0 / bpm;
    let x = dc((spb * 5.0) as usize);
    let (l, _) = run_pre(
        &pre,
        &x,
        &Run {
            transport: Transport {
                tempo: bpm,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    for d in dips(&l, spb, 0.0) {
        assert!(d < 0.003 * SR as f64, "free clock: {d}");
    }
}

#[test]
fn the_trance_gate_follows_its_steps() {
    let pre = preset_named("Trance Gate 1/16");
    let spb = SR as f64 * 0.5; // 120 BPM
    let step = spb / 4.0;
    let x = dc((step * 16.0) as usize);
    let (l, _) = run_pre(
        &pre,
        &x,
        &Run {
            transport: playing(120.0, 0.0),
            ..Default::default()
        },
    );
    let pat = gate_template(0);
    let plain = db_to_gain(-5.0);
    for s in 1..16 {
        // In the open part (after the attack) and in the closed part.
        let open_at = (s as f64 * step + step * 0.3) as usize;
        let closed_at = (s as f64 * step + step * 0.95) as usize;
        let g = l[open_at] / 0.5;
        match pat.0[s] {
            ACCENT => assert!((g - 1.0).abs() < 0.02, "step {s}: {g}"),
            ON => assert!((g - plain).abs() < 0.03, "step {s}: {g} vs {plain}"),
            _ => assert!(g < 0.02, "step {s} is off: {g}"),
        }
        assert!(
            l[closed_at] / 0.5 < 0.05,
            "step {s} closes after its length"
        );
    }
}

#[test]
fn stutter_repeats_the_slice_on_time() {
    let pre = preset_named("Bar End Repeat");
    let spb = 24000usize; // 120 BPM
    let mut noise = Noise::new(3);
    let x: Vec<f32> = (0..spb * 4 + 2000).map(|_| noise.next() * 0.5).collect();
    let (l, _) = run_pre(
        &pre,
        &x,
        &Run {
            transport: playing(120.0, 0.0),
            ..Default::default()
        },
    );
    let step0 = spb * 7 / 2; // the last eighth of the bar
    let rep = spb / 8; // a thirty-second
    let fade = (0.003 * SR) as usize;
    // Before: dry. The first slice: live. Then the slice again and again.
    for t in 1000..step0 {
        assert!((l[t] - x[t]).abs() < 1e-6, "dry before the stutter");
    }
    for t in step0..step0 + rep {
        assert!((l[t] - x[t]).abs() < 1e-6, "the slice plays live first");
    }
    let mut checked = 0;
    for k in 1..4 {
        for i in fade + 2..rep {
            let t = step0 + k * rep + i;
            assert!((l[t] - x[step0 + i]).abs() < 1e-5, "repeat {k} at {i}");
            checked += 1;
        }
    }
    assert!(checked > 3000);
    // Next bar: dry again (after the declick).
    let t = spb * 4 + 500;
    assert!((l[t] - x[t]).abs() < 1e-3);
}

#[test]
fn stutter_edges_do_not_click() {
    let mut pre = preset_named("Bar End Repeat");
    pre.values[STUT_EDGE] = 2.0;
    let x = sine(173.0, -6.0, 24000 * 4 + 4000);
    let (l, _) = run_pre(
        &pre,
        &x,
        &Run {
            transport: playing(120.0, 0.0),
            ..Default::default()
        },
    );
    let dry = max_step(&x);
    let wet = max_step(&l);
    assert!(
        wet < dry * 1.6,
        "a repeat seam steps {wet} (the sine {dry})"
    );
}

#[test]
fn a_sidechain_hit_restarts_the_shape() {
    let pre = preset_named("Kick Retrigger Duck");
    let n = SR as usize * 3;
    let x = dc(n);
    let hits = [10000usize, 41000, 80000, 97000];
    let mut sc = vec![0.0f32; n];
    for &h in &hits {
        for i in 0..200 {
            sc[h + i] = 0.8 * (TAU * 60.0 * i as f32 / SR).sin().signum();
        }
    }
    let (l, _) = run_pre(
        &pre,
        &x,
        &Run {
            transport: playing(120.0, 0.0),
            sidechain: Some(&sc),
            ..Default::default()
        },
    );
    for &h in &hits {
        let w = &l[h..h + 300];
        let m = w.iter().fold(1.0f32, |a, b| a.min(*b));
        assert!(m < 0.1, "dips at the hit at {h}: {m}");
        assert!(l[h - 5] > 0.3, "up before the hit at {h}: {}", l[h - 5]);
    }
    // One-shot: a quarter note (24000 samples) after the last hit it stays up.
    let tail = &l[97000 + 26000..];
    assert!(tail.iter().all(|v| (*v - 0.5).abs() < 0.01));
    // Without the sidechain the input itself is the key (DC never re-arms).
    let (l2, _) = run_pre(&pre, &x, &Run::default());
    assert!(l2[SR as usize..].iter().all(|v| (*v - 0.5).abs() < 0.01));
}

#[test]
fn curve_jumps_and_pattern_switches_are_smoothed() {
    // A square volume shape at full depth with the shortest smoothing.
    let v = with(&[
        (VOL_PATTERN, 3.0),
        (VOL_DEPTH, 100.0),
        (SMOOTH, 0.5),
        (VOL_RATE, RATE_1_16 as f32),
    ]);
    let x = dc(48000);
    let (mut p, s) = plugin(SR, &v, "");
    let (l, _) = run_with(&mut p, &s, &v, &x, &x, &Run::default());
    let step = max_step(&l) / 0.5;
    assert!(step < 0.05, "a jump of the curve is rounded: {step}");
    // Switching patterns and rates while running.
    let mut v2 = v.clone();
    v2[SMOOTH] = 4.0;
    let (mut p, s) = plugin(SR, &v2, "");
    let mut out = Vec::new();
    for k in 0..40 {
        v2[VOL_PATTERN] = (k % 4) as f32;
        v2[VOL_RATE] = (k % 15) as f32;
        let (a, _) = run_with(&mut p, &s, &v2, &x[..1200], &x[..1200], &Run::default());
        out.extend(a);
    }
    let step = max_step(&out) / 0.5;
    assert!(step < 0.01, "switches glide: {step}");
}

#[test]
fn the_envelope_follower_moves_depth() {
    // Depth 0, the envelope adds depth on loud input.
    let v = with(&[
        (VOL_DEPTH, 0.0),
        (ENV_AMOUNT, 100.0),
        (ENV_TARGET, ENV_VOL as f32),
    ]);
    let quiet = sine(200.0, -70.0, 96000);
    let loud = sine(200.0, -3.0, 96000);
    let spread = |x: &[f32]| {
        let (mut p, s) = plugin(SR, &v, "");
        let (l, _) = run_with(&mut p, &s, &v, x, x, &Run::default());
        let frames: Vec<f32> = l[48000..]
            .chunks(480)
            .map(|c| rms(c) / rms(&x[..480]))
            .collect();
        let lo = frames.iter().fold(f32::MAX, |a, b| a.min(*b));
        let hi = frames.iter().fold(0.0f32, |a, b| a.max(*b));
        gain_to_db(hi) - gain_to_db(lo.max(1e-6))
    };
    assert!(spread(&quiet) < 0.5, "quiet: no pumping");
    assert!(spread(&loud) > 6.0, "loud: the envelope adds depth");
}

#[test]
fn filter_types_cut_where_they_should() {
    // A flat shape at the bottom: LP and BP at Min, HP at Max.
    let d = data(|d| {
        d.shape(LANE_FLT, 0, &[Node::new(0, 0.0)]);
    });
    let level = |ftype: f32, f: f32| {
        let v = with(&[
            (VOL_ON, 0.0),
            (FLT_ON, 1.0),
            (FLT_TYPE, ftype),
            (FLT_MIN, 300.0),
            (FLT_MAX, 3000.0),
            (FLT_RESO, 0.0),
        ]);
        let x = sine(f, -6.0, 48000);
        let (mut p, s) = plugin(SR, &v, &d);
        let (l, _) = run_with(&mut p, &s, &v, &x, &x, &Run::default());
        gain_to_db(rms(&l[24000..]) / rms(&x[24000..]))
    };
    assert!(level(0.0, 100.0) > -1.0 && level(0.0, 6000.0) < -25.0, "LP");
    assert!(
        level(2.0, 10000.0) > -1.0 && level(2.0, 300.0) < -25.0,
        "HP"
    );
    assert!(level(1.0, 300.0) > -2.0 && level(1.0, 5000.0) < -15.0, "BP");
}

#[test]
fn pan_swings_between_the_sides() {
    let v = with(&[
        (VOL_ON, 0.0),
        (PAN_ON, 1.0),
        (PAN_PATTERN, 2.0),
        (PAN_RATE, RATE_1_4 as f32),
    ]);
    let x = dc(24000);
    let (mut p, s) = plugin(SR, &v, "");
    let (l, r) = run_with(&mut p, &s, &v, &x, &x, &Run::default());
    // Square: first half right (y = 1), second half left.
    assert!(l[6000] < 0.01 && (r[6000] - 0.5).abs() < 0.01);
    assert!(r[18000] < 0.01 && (l[18000] - 0.5).abs() < 0.01);
}

#[test]
fn mix_and_output() {
    let v = with(&[(MIX, 0.0), (OUTPUT, -6.0)]);
    let x = sine(440.0, -6.0, 9600);
    let (mut p, s) = plugin(SR, &v, "");
    let (l, _) = run_with(&mut p, &s, &v, &x, &x, &Run::default());
    let g = gain_to_db(rms(&l[4800..]) / rms(&x[4800..]));
    assert!((g + 6.0).abs() < 0.05, "{g}");
}

#[test]
fn the_display_edits_shapes_and_steps() {
    let shared = niruaudio::plugin::new_shared::<NiruShape>();
    let rect = DISPLAY;
    let p = display::plot(rect);
    let down = |b: u8| MouseEvent::Down {
        button: b,
        shift: false,
        double: false,
    };
    // Volume page, pattern A (the pump: 3 nodes). Add a node at 3/8.
    let before = read_shape(|i| shared.data_get(i), LANE_VOL, 0).n;
    let (x, y) = (p.x + p.w * 0.375, p.y + p.h * 0.5);
    assert!(display::mouse(down(1), x, y, rect, &shared));
    display::mouse(MouseEvent::Up, x, y, rect, &shared);
    let s = read_shape(|i| shared.data_get(i), LANE_VOL, 0);
    assert_eq!(s.n, before + 1);
    let node = s
        .nodes()
        .iter()
        .find(|n| n.x == 1536)
        .expect("snapped to 1/16");
    assert!((node.y - 0.5).abs() < 0.01);
    // Drag it down.
    display::mouse(down(1), x, y, rect, &shared);
    display::mouse(MouseEvent::Drag, x, p.y + p.h * 0.9, rect, &shared);
    display::mouse(MouseEvent::Up, x, p.y + p.h * 0.9, rect, &shared);
    let s = read_shape(|i| shared.data_get(i), LANE_VOL, 0);
    let node = s.nodes().iter().find(|n| n.x == 1536).unwrap();
    assert!((node.y - 0.1).abs() < 0.01, "{}", node.y);
    // Right-click deletes it.
    display::mouse(down(3), x, p.y + p.h * 0.9, rect, &shared);
    assert_eq!(read_shape(|i| shared.data_get(i), LANE_VOL, 0).n, before);
    // A template button.
    let (r, _) = display::buttons(PAGE_VOL, rect)[4];
    display::mouse(down(1), r.cx(), r.cy(), rect, &shared);
    assert_eq!(
        read_shape(|i| shared.data_get(i), LANE_VOL, 0).nodes(),
        template(4).nodes()
    );
    // Gate page: click step 1 on, paint to step 3, right-click an accent.
    shared.scope[scope::PAGE].set(PAGE_GATE as f32);
    shared.set(GATE_PATTERN, 3.0);
    let (r, _) = display::buttons(PAGE_GATE, rect)[5];
    display::mouse(down(1), r.cx(), r.cy(), rect, &shared);
    let cw = p.w / 16.0;
    let cy = p.cy();
    display::mouse(down(1), p.x + cw * 1.5, cy, rect, &shared);
    display::mouse(MouseEvent::Drag, p.x + cw * 3.5, cy, rect, &shared);
    display::mouse(MouseEvent::Up, p.x + cw * 3.5, cy, rect, &shared);
    display::mouse(down(3), p.x + cw * 6.5, cy, rect, &shared);
    let st = read_gate(|i| shared.data_get(i), 3);
    assert_eq!(&st.0[..8], &[OFF, ON, ON, ON, OFF, OFF, ACCENT, OFF]);
    // Help everywhere in the plot.
    assert!(display::help(p.cx(), p.cy(), rect, &shared).is_some());
}

#[test]
fn factory_presets_are_complete_and_unique() {
    assert!(FACTORY.len() >= 24);
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User");
        assert_eq!(
            p.data.as_deref().map(str::len),
            Some(DATA_LEN * 8),
            "{}",
            p.name
        );
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l == "[params]" {
                in_params = true;
                continue;
            }
            if in_params && !l.is_empty() && !l.starts_with('#') {
                let (k, v) = l.split_once('=').unwrap();
                let i = niruaudio::param::find(&PARAMS, k.trim())
                    .unwrap_or_else(|| panic!("{}: {k}", p.name));
                let v = v.trim().trim_matches('"');
                let x = PARAMS[i]
                    .parse(v)
                    .unwrap_or_else(|| panic!("{}: {k} = {v}", p.name));
                assert!(x >= PARAMS[i].min && x <= PARAMS[i].max, "{}: {k}", p.name);
            }
        }
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    let cats: Vec<String> = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true).category)
        .collect();
    for (i, c) in cats.iter().enumerate() {
        if i > 0 && cats[i - 1] != *c {
            assert!(!cats[..i].contains(c), "category {c} is split");
        }
    }
    for c in [
        "Industrial",
        "Death industrial",
        "Ritual",
        "Gate",
        "Pan",
        "Filter",
    ] {
        assert!(cats.iter().any(|x| x == c), "{c}");
    }
}

/// Level per 10 ms frame (dB), both channels.
/// and of the highs (the first difference), so filters count too.
fn frames_db(l: &[f32], r: &[f32]) -> Vec<f32> {
    let hl: Vec<f32> = l.windows(2).map(|w| w[1] - w[0]).collect();
    l.chunks(480)
        .zip(r.chunks(480))
        .zip(hl.chunks(480))
        .flat_map(|((a, b), h)| {
            [
                gain_to_db(rms(a).max(1e-5)),
                gain_to_db(rms(b).max(1e-5)),
                gain_to_db(rms(h).max(1e-5)),
            ]
        })
        .collect()
}

#[test]
fn presets_differ_and_do_something() {
    // Drums-like input: noise bursts on the beat with a tone between, and the
    // same on the sidechain.
    let n = SR as usize * 4;
    let mut noise = Noise::new(11);
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i % 24000;
            let burst = if t < 2400 {
                1.0 - t as f32 / 2400.0
            } else {
                0.0
            };
            noise.next() * 0.5 * burst + 0.2 * (TAU * 110.0 * i as f32 / SR).sin()
        })
        .collect();
    let dry = frames_db(&x, &x);
    let mut seen: Vec<(String, Vec<f32>, Vec<f32>)> = Vec::new();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let pre = Pre {
            values: p.values,
            data: p.data.unwrap_or_default(),
        };
        let (l, r) = run_pre(
            &pre,
            &x,
            &Run {
                transport: playing(120.0, 0.0),
                sidechain: Some(&x),
                ..Default::default()
            },
        );
        let e = frames_db(&l, &r);
        let d = e.iter().zip(&dry).map(|(a, b)| (a - b).abs()).sum::<f32>() / e.len() as f32;
        let wave_diff = l.iter().zip(&x).map(|(a, b)| (a - b).abs()).sum::<f32>() / n as f32;
        assert!(
            d > 0.5 || wave_diff > 0.01,
            "{} changes the sound: {d} dB",
            p.name
        );
        for (name, o, ow) in &seen {
            let diff = e.iter().zip(o).map(|(a, b)| (a - b).abs()).sum::<f32>() / e.len() as f32;
            let wd = l.iter().zip(ow).map(|(a, b)| (a - b).abs()).sum::<f32>() / n as f32;
            assert!(
                diff > 0.3 || wd > 0.01,
                "{} is like {name}: {diff} dB, {wd}",
                p.name
            );
        }
        seen.push((p.name, e, l));
    }
}

#[test]
fn parameters_have_keys_short_names_and_help() {
    let mut keys = std::collections::HashSet::new();
    for p in PARAMS.iter() {
        assert!(keys.insert(p.key), "{}", p.key);
        assert!(p.short.len() <= 8, "{}", p.short);
        assert!(p
            .key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
        assert!(
            !p.help.is_empty() && p.help.chars().count() < 40,
            "{}: {}",
            p.key,
            p.help
        );
        assert!(!p.help.contains('\u{2013}') && !p.help.contains('\u{2014}'));
    }
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    assert_eq!(spec.widget_page.len(), spec.widgets.len());
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<(R, u8)> = Vec::new();
    for (w, &pg) in spec.widgets.iter().zip(&spec.widget_page) {
        let r = match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                R::new(x - 30.0, y - size * 0.5 - 17.0, 60.0, size + 34.0)
            }
            Widget::Switch { param, rect, .. } => {
                used[*param] = true;
                R::new(rect.x, rect.y - 15.0, rect.w, rect.h + 15.0)
            }
            Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                *rect
            }
            Widget::Display { rect, .. } => *rect,
            Widget::Group { rect, .. } => {
                assert!(rect.right() <= spec.width - 12.0 && rect.bottom() <= spec.height - 20.0);
                continue;
            }
            _ => continue,
        };
        assert!(r.x >= 12.0 && r.right() <= spec.width - 12.0, "{r:?}");
        assert!(r.y >= 56.0 && r.bottom() <= spec.height - 20.0, "{r:?}");
        assert!(!spec.page_tabs.intersects(&r), "{r:?} under the tabs");
        for (o, op) in &boxes {
            let same = *op == pg || *op == ALL_PAGES || pg == ALL_PAGES;
            assert!(!(same && o.intersects(&r)), "{o:?} overlaps {r:?}");
        }
        boxes.push((r, pg));
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
}

#[test]
fn the_plugin_fills_the_scope() {
    let pre = preset_named("Ritual Circle");
    let (mut p, s) = plugin(SR, &pre.values, &pre.data);
    let x = sine(220.0, -12.0, 48000);
    let _ = run_with(
        &mut p,
        &s,
        &pre.values,
        &x,
        &x,
        &Run {
            transport: playing(90.0, 0.0),
            ..Default::default()
        },
    );
    assert!((s.scope[scope::BPM].get() - 90.0).abs() < 1e-3);
    assert_eq!(s.scope[scope::CLOCK].get(), 1.0);
    let ph = s.scope[scope::PHASE + 2].get();
    assert!(ph > 0.0 && ph < 1.0);
    assert!(s.scope[scope::ENV].get() > 0.1);
    let _ = p.engine();
}

#[test]
fn cost_is_low() {
    // Every lane on: volume, filter, pan, gate, stutter and the envelope.
    let mut pre = preset_named("Corroded Signal");
    pre.values[VOL_ON] = 1.0;
    pre.values[PAN_ON] = 1.0;
    pre.values[ENV_AMOUNT] = 50.0;
    let (mut p, s) = plugin(SR, &pre.values, &pre.data);
    let mut noise = Noise::new(5);
    let x: Vec<f32> = (0..96000).map(|_| noise.next() * 0.3).collect();
    let o = Run {
        transport: playing(120.0, 0.0),
        ..Default::default()
    };
    let mut best = f64::MAX;
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let y = run_with(&mut p, &s, &pre.values, &x, &x, &o);
        best = best.min(start.elapsed().as_secs_f64());
        assert!(y.0[0].is_finite());
    }
    let share = best / 2.0 * 100.0;
    eprintln!("NIRUSHAPE every lane: {share:.2} % of a core at 48 kHz stereo");
    if !cfg!(debug_assertions) {
        assert!(share < 1.5, "{share} % of a core");
    }
    // The default (volume only).
    let v = defaults();
    let (mut p, s) = plugin(SR, &v, "");
    let mut best = f64::MAX;
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let _ = run_with(&mut p, &s, &v, &x, &x, &o);
        best = best.min(start.elapsed().as_secs_f64());
    }
    eprintln!("NIRUSHAPE default: {:.2} % of a core", best / 2.0 * 100.0);
}
