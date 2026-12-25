//! The plugin as a whole: silence, every voice, MIDI, the sequencer's
//! timing, saved patterns, routing, samples, extremes, presets, the
//! editor and the cost.
use super::*;
use niruaudio::gui::Widget;
use niruaudio::plugin::{load_state, new_shared, save_state, Note, Transport};
use niruaudio::preset::parse_preset;
use seq::{Lane, Step};
use std::time::{Duration, Instant};

struct Rig {
    p: NiruBeat,
    shared: Arc<Shared>,
    sr: f32,
    aux: Vec<Vec<f32>>,
}

impl Rig {
    fn new(sr: f32) -> Rig {
        let shared = new_shared::<NiruBeat>();
        let p = NiruBeat::new(sr, 4096, shared.clone());
        // The tests build their own patterns on a blank grid.
        for i in 0..seq::DATA_LEN {
            shared.data_set(i, 0);
        }
        Rig {
            p,
            shared,
            sr,
            aux: (0..AUX.len() * 2).map(|_| vec![0.0; 4096]).collect(),
        }
    }

    fn set(&self, i: usize, v: f32) {
        self.shared.set(i, v);
    }

    fn vset(&self, v: usize, f: usize, x: f32) {
        self.shared.set(voice_param(v, f), x);
    }

    fn preset(&self, name: &str) {
        let p = FACTORY
            .iter()
            .map(|t| parse_preset(&PARAMS, t, true))
            .find(|p| p.name == name)
            .expect("a factory kit");
        self.shared.apply(&p.values, &p.name, false);
        self.shared.set_data_hex(p.data.as_deref().unwrap_or(""));
    }

    /// One block with a transport and notes; returns (main l, main r).
    fn block(
        &mut self,
        n: usize,
        t: Transport,
        notes: &[Note],
        offset: usize,
    ) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        for b in self.aux.iter_mut() {
            b[..n].fill(0.0);
        }
        let ctx = Context {
            transport: t,
            shared: &self.shared,
            sample_rate: self.sr,
            notes,
            block_offset: offset,
            sidechain: None,
        };
        let values = self.shared.snapshot();
        let mut it = self.aux.iter_mut();
        let mut buses: Vec<AuxBus> = Vec::new();
        while let (Some(a), Some(b)) = (it.next(), it.next()) {
            buses.push((&mut a[..n], &mut b[..n]));
        }
        self.p
            .process_aux(&values, &ctx, &mut l, &mut r, &mut buses);
        (l, r)
    }

    /// `secs` of audio with the transport stopped and `notes` at the start.
    fn play_notes(&mut self, notes: &[(u8, f32)], secs: f32) -> Vec<f32> {
        let total = (secs * self.sr) as usize;
        let mut out = Vec::with_capacity(total);
        let mut first = true;
        while out.len() < total {
            let n = 512.min(total - out.len());
            let ns: Vec<Note> = if first {
                notes
                    .iter()
                    .map(|&(key, velocity)| Note {
                        offset: 0,
                        kind: NoteKind::On { key, velocity },
                        channel: 9,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            first = false;
            let (l, r) = self.block(n, Transport::default(), &ns, 0);
            out.extend(l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)));
        }
        out
    }

    /// Play with the host at `bpm` from `beats`, in blocks of `bs`.
    fn play_host(&mut self, bpm: f64, beats: f64, secs: f32, bs: usize) -> Vec<f32> {
        let total = (secs * self.sr) as usize;
        let mut out = Vec::with_capacity(total);
        let dp = bpm / 60.0 / self.sr as f64;
        while out.len() < total {
            let n = bs.min(total - out.len());
            let t = Transport {
                playing: true,
                tempo: bpm,
                beats: Some(beats + out.len() as f64 * dp),
                ..Default::default()
            };
            let (l, _) = self.block(n, t, &[], 0);
            out.extend(l);
        }
        out
    }
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The strongest frequency between `lo` and `hi` Hz (Goertzel scan).
fn pitch(x: &[f32], sr: f32, lo: f32, hi: f32) -> f32 {
    let mut best = (0.0, lo);
    let mut f = lo;
    while f <= hi {
        let w = std::f32::consts::TAU * f / sr;
        let (c, s) = (w.cos(), w.sin());
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, v) in x.iter().enumerate() {
            let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / x.len() as f32).cos();
            let (nr, ni) = (re * c - im * s + v * hann, re * s + im * c);
            re = nr;
            im = ni;
        }
        let m = re * re + im * im;
        if m > best.0 {
            best = (m, f);
        }
        f *= 1.005;
    }
    best.1
}

/// Seconds from the peak until the level is 40 dB below it.
fn decay40(x: &[f32], sr: f32) -> f32 {
    let p = peak(x);
    let at = x.iter().position(|v| v.abs() == p).unwrap_or(0);
    let hop = (sr * 0.005) as usize;
    let mut last = at;
    let mut i = at;
    while i + hop < x.len() {
        if peak(&x[i..i + hop]) > p * 0.01 {
            last = i + hop;
        }
        i += hop;
    }
    (last - at) as f32 / sr
}

fn centroid(x: &[f32], sr: f32) -> f32 {
    let n = 2048.min(x.len());
    let mut num = 0.0;
    let mut den = 0.0;
    let mut k = 1;
    while k < n / 2 {
        let f = k as f32 * sr / n as f32;
        let w = std::f32::consts::TAU * k as f32 / n as f32;
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, v) in x[..n].iter().enumerate() {
            re += v * (w * i as f32).cos();
            im -= v * (w * i as f32).sin();
        }
        let m = (re * re + im * im).sqrt();
        num += f * m;
        den += m;
        k += 4;
    }
    num / den.max(1e-12)
}

#[test]
fn silence_without_notes_and_when_stopped() {
    let mut rig = Rig::new(48000.0);
    rig.preset("Ritual");
    // Host mode, transport stopped: nothing at all.
    let total = 96000;
    let mut got = 0.0f32;
    let mut done = 0;
    while done < total {
        let t = Transport {
            playing: false,
            tempo: 90.0,
            beats: Some(4.0),
            ..Default::default()
        };
        let (l, r) = rig.block(512, t, &[], 0);
        got = got.max(peak(&l)).max(peak(&r));
        for b in &rig.aux {
            got = got.max(peak(b));
        }
        done += 512;
    }
    assert_eq!(got, 0.0);
    assert_eq!(rig.p.hit_count, 0);
    // Off mode with the host playing: nothing either.
    rig.set(PLAY, 2.0);
    let out = rig.play_host(90.0, 0.0, 2.0, 512);
    assert_eq!(peak(&out), 0.0);
    // Host playing an empty pattern: nothing.
    rig.set(PLAY, 0.0);
    rig.set(PATTERN, 7.0);
    let out = rig.play_host(90.0, 0.0, 2.0, 512);
    assert_eq!(peak(&out), 0.0);
    // A fresh instance with notes: sound, then it dies away to silence.
    let mut rig = Rig::new(48000.0);
    let out = rig.play_notes(&[(36, 1.0)], 6.0);
    assert!(peak(&out) > 0.1);
    assert!(
        peak(&out[out.len() - 4800..]) < 1e-5,
        "{}",
        peak(&out[out.len() - 4800..])
    );
}

/// The pitch each type should show (Hz), or None for noise and metal.
fn expected_pitch(v: usize, k: usize) -> Option<f32> {
    match (v, k) {
        (KICK, 3) => Some(52.0),
        (WAR, 3) => Some(52.0),
        (TOM_LO, 4) => Some(92.0 * 1.6),
        (TOM_HI, 4) => Some(150.0 * 1.6),
        (METAL, 3) => Some(620.0),
        (GONG, 4) => Some(147.0),
        (KICK, 6) => Some(56.0),
        (WAR, 6) => Some(46.0),
        (WAR, 7) => Some(87.3),
        (TOM_LO, 6) => Some(74.0),
        (TOM_HI, 6) => Some(110.0),
        (TOM_LO, 7) => Some(87.3),
        (TOM_HI, 7) => Some(130.8),
        // Add-on types that glide (Synth, Bodhran, Scrape) or have no
        // one pitch are measured in `addon`.
        (_, 3..) => None,
        (KICK, 0) => Some(47.0),
        (KICK, 1) => Some(55.0),
        (KICK, 2) => Some(42.0),
        (WAR, 0) => Some(68.0),
        (WAR, 1) => Some(98.0),
        (WAR, 2) => Some(40.0),
        (TOM_LO, 0) | (TOM_LO, 1) => Some(92.0),
        (TOM_HI, 0) | (TOM_HI, 1) => Some(150.0),
        (TOM_LO, 2) => Some(92.0 * 2.4),
        (TOM_HI, 2) => Some(150.0 * 2.4),
        (FRAME, 0) | (FRAME, 2) => Some(82.0),
        (METAL, 0) => Some(780.0),
        (METAL, 1) => Some(360.0),
        (GONG, 0) => Some(98.0),
        (GONG, 2) => Some(285.0),
        _ => None,
    }
}

/// The decay (to -40 dB) each type should roughly have, in seconds.
fn expected_decay(v: usize, k: usize) -> (f32, f32) {
    match (v, k) {
        (CLAP, 3) => (0.25, 0.8),
        (CHAIN, 4) => (0.5, 2.5),
        (METAL, 3) => (0.04, 0.25),
        (WAR, 4) => (1.2, 4.0),
        (GONG, 3) => (2.0, 12.0),
        (KICK, 0) => (0.4, 1.5),
        (KICK, 6) => (0.5, 1.6),
        (KICK, 7) => (0.4, 1.2),
        (SNARE, 7) => (0.6, 2.0),
        (SNARE, 8) => (0.3, 0.6),
        (TOM_LO | TOM_HI, 6) => (0.5, 1.6),
        (TOM_LO | TOM_HI, 7) => (0.8, 3.0),
        (KICK, _) => (0.15, 0.9),
        (WAR, _) => (0.6, 4.0),
        (SNARE, 1) => (0.1, 0.4),
        (SNARE, _) => (0.08, 0.5),
        (CLAP, _) => (0.03, 0.35),
        (TOM_LO | TOM_HI, 2) => (0.05, 0.4),
        (TOM_LO | TOM_HI, _) => (0.2, 0.9),
        (FRAME, 1) => (0.05, 0.4),
        (FRAME, _) => (0.25, 1.2),
        (HAT_C, _) => (0.02, 0.15),
        (HAT_O, _) => (0.2, 1.4),
        (METAL, _) => (0.4, 3.0),
        (CHAIN, _) => (0.1, 0.8),
        _ => (2.0, 12.0),
    }
}

#[test]
fn every_voice_type_sounds_at_its_pitch_and_decay() {
    let sr = 48000.0;
    eprintln!("voice / type: peak dBFS, decay to -40 dB, pitch, centroid");
    let mut fails = Vec::new();
    for v in 0..VOICES {
        for (k, name) in TYPES[v].iter().enumerate() {
            let mut rig = Rig::new(sr);
            rig.vset(v, F_TYPE, k as f32);
            rig.vset(v, F_ROOM, 0.0);
            rig.set(TAPE, 0.0);
            rig.set(GLUE, 0.0);
            let secs = if v == GONG { 14.0 } else { 4.0 };
            let out = rig.play_notes(&[(24 + v as u8, 1.0)], secs);
            let pk = peak(&out);
            let d = decay40(&out, sr);
            let at = out.iter().position(|x| x.abs() > pk * 0.1).unwrap_or(0);
            // The earth drum glides down slowly: listen after the sweep.
            let from = if (v, k) == (WAR, 2) { 0.4 } else { 0.02 };
            let win = &out[at + (from * sr) as usize..at + ((from + 0.3) * sr) as usize];
            let f = expected_pitch(v, k).map(|f| pitch(win, sr, f * 0.6, f * 1.6));
            let cen = centroid(&out[at..], sr);
            eprintln!(
                "{:>10} / {:<8} {:6.1} dB  {:5.2} s  {:>8}  {:6.0} Hz",
                VOICE_NAMES[v],
                name,
                db(pk),
                d,
                f.map(|f| format!("{f:.0} Hz")).unwrap_or_default(),
                cen
            );
            let who = format!("{} {name}", VOICE_NAMES[v]);
            if !(-12.0..=-4.0).contains(&db(pk)) {
                fails.push(format!("{who}: peak {:.1} dB", db(pk)));
            }
            let (lo, hi) = expected_decay(v, k);
            if d < lo || d > hi {
                fails.push(format!("{who}: decay {d:.2} s"));
            }
            if let (Some(got), Some(want)) = (f, expected_pitch(v, k)) {
                if (got / want - 1.0).abs() > 0.08 {
                    fails.push(format!("{who}: {got:.0} Hz, want {want}"));
                }
            }
            if (v == HAT_C || v == HAT_O) && cen < 4000.0 {
                fails.push(format!("{who}: hat centroid {cen:.0}"));
            }
        }
    }
    assert!(fails.is_empty(), "{fails:#?}");
}

#[test]
fn tune_and_decay_knobs_do_what_they_say() {
    let sr = 48000.0;
    let measure = |tune: f32, decay: f32| {
        let mut rig = Rig::new(sr);
        rig.vset(TOM_LO, F_TUNE, tune);
        rig.vset(TOM_LO, F_DECAY, decay);
        rig.vset(TOM_LO, F_ROOM, 0.0);
        let out = rig.play_notes(&[(28, 1.0)], 5.0);
        let win = &out[(0.1 * sr) as usize..(0.4 * sr) as usize];
        let f0 = 92.0 * 2f32.powf(tune / 12.0);
        (pitch(win, sr, f0 * 0.7, f0 * 1.4), decay40(&out, sr))
    };
    let (f_mid, d_mid) = measure(0.0, 50.0);
    let (f_up, _) = measure(12.0, 50.0);
    let (_, d_long) = measure(0.0, 75.0);
    assert!((f_up / f_mid - 2.0).abs() < 0.08, "{f_mid} {f_up}");
    assert!((d_long / d_mid - 2.0).abs() < 0.5, "{d_mid} {d_long}");
}

#[test]
fn midi_notes_trigger_their_voices() {
    let mut rig = Rig::new(48000.0);
    for key in 0..128u8 {
        let before = rig.p.hit_count;
        let trace = rig.p.trace.len();
        let note = Note {
            offset: 7,
            kind: NoteKind::On { key, velocity: 0.8 },
            channel: 9,
        };
        rig.block(64, Transport::default(), &[note], 0);
        match note_voice(key) {
            Some(v) => {
                assert_eq!(rig.p.hit_count, before + 1, "key {key}");
                assert_eq!(rig.p.trace[trace].1 as usize, v, "key {key}");
                assert_eq!(rig.p.trace[trace].0, rig.p.played - 64 + 7, "key {key}");
            }
            None => assert_eq!(rig.p.hit_count, before, "key {key}"),
        }
    }
    // The documented maps.
    assert_eq!(note_voice(36), Some(KICK));
    assert_eq!(note_voice(38), Some(SNARE));
    assert_eq!(note_voice(39), Some(CLAP));
    assert_eq!(note_voice(41), Some(TOM_LO));
    assert_eq!(note_voice(45), Some(TOM_LO));
    assert_eq!(note_voice(42), Some(HAT_C));
    assert_eq!(note_voice(46), Some(HAT_O));
    assert_eq!(note_voice(49), Some(GONG));
    for (v, &key) in GM_NOTE.iter().enumerate() {
        assert_eq!(note_voice(24 + v as u8), Some(v));
        assert_eq!(note_voice(key), Some(v));
    }
    // A closed hat chokes the open hat.
    let mut rig = Rig::new(48000.0);
    rig.vset(HAT_O, F_ROOM, 0.0);
    rig.vset(HAT_C, F_LEVEL, -48.0);
    let open = rig.play_notes(&[(46, 1.0)], 0.3);
    let mut rig2 = Rig::new(48000.0);
    rig2.vset(HAT_O, F_ROOM, 0.0);
    rig2.vset(HAT_C, F_LEVEL, -48.0);
    rig2.play_notes(&[(46, 1.0)], 0.05);
    let after = rig2.play_notes(&[(42, 1.0)], 0.25);
    let tail = (0.1 * 48000.0) as usize;
    assert!(peak(&open[(0.05 * 48000.0) as usize + tail..]) > 0.01);
    assert!(peak(&after[tail..]) < 1e-4, "{}", peak(&after[tail..]));
}

/// One voice on given steps of pattern `p`.
fn lane_on(shared: &Shared, p: usize, v: usize, steps: &[usize]) {
    let mut lane = Lane::default();
    for &s in steps {
        lane.set(
            s,
            Step {
                on: true,
                ..Default::default()
            },
        );
    }
    lane.write(shared, p, v);
}

fn hits_of(rig: &Rig, v: usize) -> Vec<u64> {
    rig.p
        .trace
        .iter()
        .filter(|h| h.1 as usize == v)
        .map(|h| h.0)
        .collect()
}

#[test]
fn the_sequencer_hits_exact_samples() {
    let sr = 48000.0;
    // 120 BPM at 48 kHz: a sixteenth is 6000 samples.
    let mut rig = Rig::new(sr);
    lane_on(&rig.shared, 0, KICK, &[0, 4, 8, 12]);
    lane_on(&rig.shared, 0, SNARE, &[3, 11]);
    rig.play_host(120.0, 0.0, 4.0, 441);
    let want: Vec<u64> = (0..8).map(|k| k * 24000).collect();
    assert_eq!(hits_of(&rig, KICK), want);
    let want: Vec<u64> = (0..2)
        .flat_map(|b| [b * 96000 + 18000, b * 96000 + 66000])
        .collect();
    assert_eq!(hits_of(&rig, SNARE), want);

    // Starting mid-step, at an odd position: the next step lands exactly.
    let mut rig = Rig::new(sr);
    lane_on(&rig.shared, 0, KICK, &(0..16).collect::<Vec<_>>());
    let start = 1.1; // quarter notes: 52800 samples in
    rig.play_host(120.0, start, 0.5, 300);
    // Steps at 1.25, 1.5, 1.75 and 2.0 beats -> (b - 1.1) * 24000.
    let want: Vec<u64> = [1.25f64, 1.5, 1.75, 2.0]
        .iter()
        .map(|b| ((b - start) * 24000.0).round() as u64)
        .collect();
    assert_eq!(hits_of(&rig, KICK), want);

    // A loop: the host jumps back to beat 0 after 1.5 beats; the pattern
    // follows at once.
    let mut rig = Rig::new(sr);
    lane_on(&rig.shared, 0, KICK, &[0, 2]);
    let dp = 120.0 / 60.0 / sr as f64;
    let mut abs = 0u64;
    let mut pos = 0.0f64;
    for _ in 0..200 {
        let n = 480;
        let t = Transport {
            playing: true,
            tempo: 120.0,
            beats: Some(pos),
            ..Default::default()
        };
        rig.block(n, t, &[], 0);
        abs += n as u64;
        pos += n as f64 * dp;
        if pos >= 1.5 - 1e-9 {
            pos = 0.0;
        }
    }
    assert_eq!(abs, 96000);
    let hits = hits_of(&rig, KICK);
    // Each 1.5-beat loop (36000 samples) has the steps at 0 and 0.5 beats.
    for (i, h) in hits.iter().enumerate() {
        let lp = i as u64 / 2;
        let want = lp * 36000 + if i % 2 == 0 { 0 } else { 12000 };
        assert_eq!(*h, want, "hit {i}");
    }
    assert_eq!(hits.len(), 6);

    // Swing moves the odd steps later by half the swing of a step.
    let mut rig = Rig::new(sr);
    rig.set(SWING, 50.0);
    lane_on(&rig.shared, 0, HAT_C, &[0, 1, 2, 3]);
    rig.play_host(120.0, 0.0, 0.6, 512);
    assert_eq!(
        hits_of(&rig, HAT_C),
        vec![0, 6000 + 1500, 12000, 18000 + 1500]
    );

    // A slice inside the host block (the kit splits blocks at automation):
    // the position counts from the host block's start.
    let mut rig = Rig::new(sr);
    lane_on(&rig.shared, 0, KICK, &[1]);
    let t = Transport {
        playing: true,
        tempo: 120.0,
        beats: Some(0.2), // 4800 samples before the step at 0.25 beats
        ..Default::default()
    };
    rig.block(1000, t, &[], 0);
    rig.block(1000, t, &[], 1000);
    rig.block(4000, t, &[], 2000);
    assert_eq!(hits_of(&rig, KICK), vec![1200]);

    // The pattern parameter picks the pattern; ratchets and flams add hits.
    let mut rig = Rig::new(sr);
    lane_on(&rig.shared, 0, KICK, &[0]);
    let mut lane = Lane::default();
    lane.set(
        0,
        Step {
            on: true,
            ratchet: 3,
            ..Default::default()
        },
    );
    lane.set(
        4,
        Step {
            on: true,
            ratchet: 1,
            ..Default::default()
        },
    );
    lane.write(&rig.shared, 3, SNARE);
    rig.set(PATTERN, 3.0);
    rig.play_host(120.0, 0.0, 0.6, 512);
    assert!(hits_of(&rig, KICK).is_empty());
    let sn = hits_of(&rig, SNARE);
    assert_eq!(&sn[..4], &[0, 2000, 4000, 24000]);
    // The flam's main hit 18 ms after its grace note.
    assert!((sn[4] as i64 - 24864).abs() <= 1, "{sn:?}");
    assert_eq!(sn.len(), 5);

    // Stopped transport: no hits; Free mode runs on its own.
    let mut rig = Rig::new(sr);
    lane_on(&rig.shared, 0, KICK, &[0, 4, 8, 12]);
    rig.play_notes(&[], 1.0);
    assert_eq!(rig.p.hit_count, 0);
    rig.set(PLAY, 1.0);
    rig.play_notes(&[], 1.0);
    assert_eq!(hits_of(&rig, KICK), vec![48000, 72000]);
}

#[test]
fn probability_steps_fire_about_as_often_as_they_say() {
    let mut rig = Rig::new(48000.0);
    let mut lane = Lane::default();
    for s in 0..16 {
        lane.set(
            s,
            Step {
                on: true,
                prob: 2,
                ..Default::default()
            },
        );
    }
    lane.write(&rig.shared, 0, HAT_C);
    rig.play_host(240.0, 0.0, 30.0, 512);
    let n = hits_of(&rig, HAT_C).len() as f32;
    // 30 s at 240 BPM: 480 sixteenths, half of them.
    assert!((n / 480.0 - 0.5).abs() < 0.08, "{n}");
}

#[test]
fn patterns_survive_save_and_load() {
    let shared = new_shared::<NiruBeat>();
    for p in 0..seq::PATTERN_COUNT {
        for v in 0..VOICES {
            let mut lane = Lane::default();
            for s in 0..32 {
                if (s * 7 + v * 3 + p) % 5 == 0 {
                    lane.set(
                        s,
                        Step {
                            on: true,
                            accent: s % 3 == 0,
                            prob: (s % 4) as u8,
                            ratchet: ((s + v) % 4) as u8,
                        },
                    );
                }
            }
            lane.write(&shared, p, v);
        }
        seq::set_header(&shared, p, 5 + p * 3, p % 4);
    }
    seq::set_ui(&shared, 7, 2);
    shared.set_string(3, "/somewhere/clap.wav");
    let text = save_state::<NiruBeat>(&shared);
    let other = new_shared::<NiruBeat>();
    assert!(load_state::<NiruBeat>(&other, &text));
    for i in 0..seq::DATA_LEN {
        assert_eq!(shared.data_get(i), other.data_get(i), "word {i}");
    }
    assert_eq!(seq::header(&other, 4), (17, 0));
    assert_eq!(seq::selected_voice(&other), 7);
    assert_eq!(other.string(3), "/somewhere/clap.wav");
    let st = seq::step(&other, 2, 5, 0);
    assert_eq!(st, seq::step(&shared, 2, 5, 0));
}

#[test]
fn routing_moves_a_voice_off_the_main_mix() {
    for (out, v) in [
        (1usize, KICK),
        (2, SNARE),
        (3, TOM_LO),
        (4, HAT_O),
        (5, METAL),
        (6, CHAIN),
        (7, GONG),
    ] {
        let mut rig = Rig::new(48000.0);
        rig.vset(v, F_OUT, out as f32);
        rig.vset(v, F_ROOM, 60.0);
        let key = 24 + v as u8;
        let note = Note {
            offset: 0,
            kind: NoteKind::On { key, velocity: 1.0 },
            channel: 0,
        };
        let mut main = 0.0f32;
        let mut aux = 0.0f32;
        let mut others = 0.0f32;
        for k in 0..40 {
            let ns = if k == 0 { vec![note] } else { vec![] };
            let (l, r) = rig.block(512, Transport::default(), &ns, 0);
            main = main.max(peak(&l)).max(peak(&r));
            for (b, buf) in rig.aux.iter().enumerate() {
                if b / 2 == out - 1 {
                    aux = aux.max(peak(&buf[..512]));
                } else {
                    others = others.max(peak(&buf[..512]));
                }
            }
        }
        assert_eq!(main, 0.0, "voice {v} leaks into main");
        assert_eq!(others, 0.0);
        assert!(aux > 0.05, "voice {v} on output {out}: {aux}");
        // Back on Main it is there again.
        rig.vset(v, F_OUT, 0.0);
        let (l, _) = rig.block(512, Transport::default(), &[note], 0);
        assert!(peak(&l) > 0.01);
    }
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("nirubeat-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn samples_load_through_the_loader_and_play() {
    let dir = tmp("samples");
    // A 1 kHz tone at 44.1 kHz, played in a 48 kHz instance.
    let tone: Vec<f32> = (0..8820)
        .map(|i| 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / 44100.0).sin())
        .collect();
    let path = dir.join("tone.wav");
    std::fs::write(
        &path,
        wav::write(44100, 24, false, std::slice::from_ref(&tone)),
    )
    .unwrap();
    let mut rig = Rig::new(48000.0);
    rig.vset(CLAP, F_ROOM, 0.0);
    rig.set(TAPE, 0.0);
    rig.set(GLUE, 0.0);
    // Pick it in the editor's slot with Clap selected.
    seq::set_ui(&rig.shared, CLAP, 0);
    let start = Instant::now();
    loop {
        rig.block(256, Transport::default(), &[], 0);
        if rig.shared.string(samples::EDIT_SLOT).is_empty()
            && start.elapsed() > Duration::from_millis(100)
        {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.shared
        .set_string(samples::EDIT_SLOT, path.to_str().unwrap());
    let start = Instant::now();
    while !rig.p.has_sample(CLAP) {
        rig.block(256, Transport::default(), &[], 0);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "loading timed out"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(rig.shared.string(CLAP), path.to_str().unwrap());
    assert_eq!(rig.shared.scope[samples::S_SAMPLE + CLAP].get(), 1.0);
    let out = rig.play_notes(&[(39, 1.0)], 0.3);
    let f = pitch(&out[2000..8000], 48000.0, 800.0, 1200.0);
    assert!((f - 1000.0).abs() < 15.0, "{f}");
    // 0.2 s at 44.1 kHz is 0.2 s at 48 kHz too.
    let end = out.iter().rposition(|v| v.abs() > 1e-3).unwrap_or(0);
    assert!((end as f32 / 48000.0 - 0.2).abs() < 0.01, "{end}");
    // Selecting another voice shows its (empty) slot; clearing removes it.
    seq::set_ui(&rig.shared, KICK, 0);
    let start = Instant::now();
    while !rig.shared.string(samples::EDIT_SLOT).is_empty() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.shared.set_string(CLAP, "");
    let start = Instant::now();
    while rig.p.has_sample(CLAP) {
        rig.block(256, Transport::default(), &[], 0);
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(2));
    }
    // A broken file: a status, and the synthesised clap stays.
    let bad = dir.join("bad.wav");
    std::fs::write(&bad, b"RIFF0000WAVEjunk").unwrap();
    rig.shared.set_string(CLAP, bad.to_str().unwrap());
    let start = Instant::now();
    while rig.shared.scope[samples::S_SAMPLE + CLAP].get() != 2.0 {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.block(256, Transport::default(), &[], 0);
    assert!(!rig.p.has_sample(CLAP));
    let out = rig.play_notes(&[(39, 1.0)], 0.3);
    assert!(peak(&out) > 0.05);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn extremes_stay_finite_at_every_rate() {
    for sr in [44100.0f32, 48000.0, 88200.0, 96000.0, 192000.0] {
        for corner in 0..4 {
            let mut rig = Rig::new(sr);
            rig.preset("Blood Rite"); // busy and driven
            let mut noise = Noise::new(corner + 11);
            for (i, p) in PARAMS.iter().enumerate() {
                if i == PLAY || i == PATTERN {
                    continue;
                }
                let n = match corner {
                    0 => 0.0,
                    1 => 1.0,
                    _ => 0.5 + 0.5 * noise.next(),
                };
                if p.key.ends_with("_mute") || p.key.ends_with("_out") || p.key.ends_with("_level")
                {
                    continue;
                }
                rig.shared.set_normalized(i, n);
            }
            let out = rig.play_host(190.0, 0.0, 2.0, 333);
            assert!(out.iter().all(|v| v.is_finite()), "{sr} {corner}");
            assert!(peak(&out) < 16.0, "{sr} {corner}: {}", peak(&out));
            assert!(peak(&out) > 1e-3, "{sr} {corner}: silent");
        }
    }
}

#[test]
fn factory_presets_parse_and_their_patterns_apply() {
    let mut names = std::collections::HashSet::new();
    assert!((29..=32).contains(&FACTORY.len()));
    for text in FACTORY.iter() {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User");
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l == "[params]" {
                in_params = true;
                continue;
            }
            if in_params && !l.is_empty() && !l.starts_with('#') {
                let (k, v) = l.split_once('=').unwrap();
                let idx = niruaudio::param::find(&PARAMS, k.trim())
                    .unwrap_or_else(|| panic!("{}: {k}", p.name));
                let v = v.trim().trim_matches('"');
                assert!(PARAMS[idx].parse(v).is_some(), "{}: {k} = {v}", p.name);
            }
        }
        let data = p.data.expect("a kit carries its patterns");
        assert_eq!(data.len(), seq::DATA_LEN * 8);
        let rig = Rig::new(48000.0);
        rig.preset(&parse_preset(&PARAMS, text, true).name);
        let hits: u32 = (0..VOICES)
            .map(|v| Lane::read(&rig.shared, 0, v).0[0].count_ones())
            .sum();
        assert!(hits >= 4, "{}: pattern A has {hits} hits", p.name);
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
}

/// Kits play at similar levels, without clipping hard.
#[test]
fn kits_are_level_matched() {
    eprintln!("kit: pattern A for 8 s at 100 BPM, RMS and peak");
    for text in FACTORY.iter() {
        let mut rig = Rig::new(48000.0);
        rig.preset(&parse_preset(&PARAMS, text, true).name);
        let out = rig.play_host(100.0, 0.0, 8.0, 512);
        let name = parse_preset(&PARAMS, text, true).name;
        eprintln!(
            "{:>16}: {:6.1} dB RMS {:6.1} dB peak",
            name,
            db(rms(&out)),
            db(peak(&out))
        );
        assert!(
            (-24.0..=-15.0).contains(&db(rms(&out))),
            "{name}: {}",
            db(rms(&out))
        );
        assert!(db(peak(&out)) < 0.0, "{name}: peak {}", db(peak(&out)));
    }
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = display::editor_spec();
    assert!(spec.width <= 1120.0 && spec.height <= 640.0);
    for w in &spec.widgets {
        let r = match w {
            Widget::Knob { x, y, size, .. } => {
                R::new(x - size / 2.0, y - size / 2.0, *size, size + 20.0)
            }
            Widget::Switch { rect, .. }
            | Widget::Toggle { rect, .. }
            | Widget::Display { rect, .. }
            | Widget::Group { rect, .. }
            | Widget::File { rect, .. } => *rect,
            _ => continue,
        };
        assert!(
            r.x >= 0.0 && r.right() <= spec.width && r.bottom() <= spec.height,
            "{r:?}"
        );
    }
    let used = display::used_params();
    let missing: Vec<&str> = PARAMS
        .iter()
        .zip(&used)
        .filter(|(_, u)| !**u)
        .map(|(p, _)| p.key)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    assert!(!NiruBeat::lv2());
    assert_eq!(NiruBeat::aux_outputs().len(), OUTPUTS.len() - 1);
    for p in PARAMS.iter() {
        assert!(p.short.len() <= 8, "{}", p.short);
    }
}

#[test]
fn the_grid_edits_steps_with_the_mouse() {
    let shared = new_shared::<NiruBeat>();
    let r = display::GRID_R;
    let down = |button, shift| MouseEvent::Down {
        button,
        shift,
        double: false,
    };
    // Click the 3rd step of the snare row: on.
    let cw = r.w / 16.0;
    let (x, y) = (2.5 * cw, 2.5 * 24.0);
    assert!(display::mouse(
        display::GRID,
        down(1, false),
        x,
        y,
        r,
        &shared
    ));
    assert!(seq::step(&shared, 0, SNARE, 2).on);
    assert_eq!(seq::selected_voice(&shared), SNARE);
    // Drag across: paints on.
    display::mouse(display::GRID, MouseEvent::Drag, 5.5 * cw, y, r, &shared);
    display::mouse(display::GRID, MouseEvent::Up, 5.5 * cw, y, r, &shared);
    assert!(seq::step(&shared, 0, SNARE, 5).on);
    // Right click: accent.
    display::mouse(display::GRID, down(3, false), x, y, r, &shared);
    assert!(seq::step(&shared, 0, SNARE, 2).accent);
    // Clicking again turns it off.
    display::mouse(display::GRID, down(1, false), x, y, r, &shared);
    display::mouse(display::GRID, MouseEvent::Up, x, y, r, &shared);
    assert_eq!(seq::step(&shared, 0, SNARE, 2), Step::default());
    // The voice panel turns knobs as parameters.
    let p = voice_param(SNARE, F_TUNE);
    let pr = display::PANEL_R;
    let (kx, ky) = (36.0, 82.0);
    display::mouse(display::PANEL, down(1, false), kx, ky, pr, &shared);
    display::mouse(display::PANEL, MouseEvent::Drag, kx, ky - 55.0, pr, &shared);
    display::mouse(display::PANEL, MouseEvent::Up, kx, ky - 55.0, pr, &shared);
    assert!(shared.get(p) > 5.0, "{}", shared.get(p));
    let mut edits = Vec::new();
    shared.take_edits(&mut edits, true);
    assert!(edits.len() >= 3);
    // The mute button in the column.
    let cr = display::COLUMN_R;
    display::mouse(
        display::COLUMN,
        down(1, false),
        cr.w - 16.0,
        4.0 * 24.0 + 12.0,
        cr,
        &shared,
    );
    assert_eq!(shared.get(voice_param(4, F_MUTE)), 1.0);
    // Tools: length and resolution.
    let tr = display::TOOLS_R;
    display::mouse(display::TOOLS, down(1, false), 135.0, 10.0, tr, &shared);
    assert_eq!(seq::header(&shared, 0), (17, 0));
    display::mouse(display::TOOLS, down(1, false), 60.0, 35.0, tr, &shared);
    assert_eq!(seq::header(&shared, 0), (17, 1));
}

/// The time this thread spent on a CPU (Linux: from the scheduler, so
/// other work on the machine does not count), else the wall clock.
struct CpuClock(Option<u64>, Instant);

impl CpuClock {
    fn cpu_ns() -> Option<u64> {
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .ok()?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    }

    fn now() -> CpuClock {
        CpuClock(Self::cpu_ns(), Instant::now())
    }

    fn elapsed(&self) -> Duration {
        match (self.0, Self::cpu_ns()) {
            (Some(a), Some(b)) => Duration::from_nanos(b.saturating_sub(a)),
            _ => self.1.elapsed(),
        }
    }
}

/// A busy pattern with every voice, at 48 kHz.
#[test]
fn cost() {
    let sr = 48000.0;
    let mut rig = Rig::new(sr);
    rig.preset("Ritual");
    for v in 0..VOICES {
        let steps: Vec<usize> = (0..16).filter(|s| (s + v) % 2 == 0).collect();
        lane_on(&rig.shared, 0, v, &steps);
    }
    rig.set(DRIVE, 30.0);
    rig.set(GLUE, 40.0);
    rig.set(TAPE, 40.0);
    rig.play_host(140.0, 0.0, 1.0, 512);
    let secs = 10.0;
    let t = CpuClock::now();
    rig.play_host(140.0, 4.0, secs, 512);
    let share = t.elapsed().as_secs_f64() / secs as f64 * 100.0;
    eprintln!(
        "NIRUBEAT, all twelve voices on every other sixteenth at 140 BPM: {share:.2} % of a core"
    );
    if !cfg!(debug_assertions) {
        assert!(share < 6.0, "{share}");
    }
    // A kit as shipped, and an idle instance with the host stopped.
    for name in [
        "Ritual",
        "Gothic 1983",
        "Blood Rite",
        "Catacomb",
        "Monolith",
        "Bone Orchard",
        "Smoke Room Noir",
        "Slaughter Hall",
        "Black Basilica",
        "Velvet Doom",
        "Gated Cathedral 1985",
    ] {
        let mut rig = Rig::new(sr);
        rig.preset(name);
        rig.play_host(120.0, 0.0, 1.0, 512);
        let t = CpuClock::now();
        rig.play_host(120.0, 2.0, secs, 512);
        let share = t.elapsed().as_secs_f64() / secs as f64 * 100.0;
        eprintln!("NIRUBEAT, {name} pattern A at 120 BPM: {share:.2} % of a core");
    }
    let mut rig = Rig::new(sr);
    rig.preset("Ritual");
    let t = CpuClock::now();
    rig.play_notes(&[], secs);
    let share = t.elapsed().as_secs_f64() / secs as f64 * 100.0;
    eprintln!("NIRUBEAT, idle with the host stopped: {share:.3} % of a core");
    if !cfg!(debug_assertions) {
        assert!(share < 0.5, "{share}");
    }
}

/// The editor while the host plays: the step moves every sixteenth.
#[test]
fn a_playing_frame_is_cheap() {
    let shared = new_shared::<NiruBeat>();
    let p = parse_preset(&PARAMS, FACTORY[1], true);
    shared.apply(&p.values, &p.name, false);
    shared.set_data_hex(p.data.as_deref().unwrap_or(""));
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruBeat>(),
        NiruBeat::info(),
        &PARAMS,
        FACTORY,
        shared.clone(),
        1.0,
    );
    ed.preview_theme("niru-noir", 1.0);
    ed.tick();
    let frames = 64;
    let mut times = Vec::new();
    for k in 0..frames {
        shared.scope[SC_STEP].set((k % 32) as f32);
        shared.scope[SC_FLASH + k % VOICES].set(1.0);
        shared.scope[SC_FLASH + (k + 6) % VOICES].set(0.0);
        let t = Instant::now();
        ed.tick();
        times.push(t.elapsed());
    }
    // The median frame (other work on the machine only adds time).
    times.sort();
    let ms = times[frames / 2].as_secs_f64() * 1000.0;
    eprintln!("a frame with the play position moving: {ms:.2} ms");
    // An edit redraws one row of the grid.
    let mut edit = Duration::ZERO;
    for k in 0..16 {
        let st = seq::step(&shared, 0, k % VOICES, k);
        let before = display::look(display::ROW0 + (k % VOICES) as u32, &shared);
        seq::set_step(&shared, 0, k % VOICES, k, Step { on: !st.on, ..st });
        let after = display::look(display::ROW0 + (k % VOICES) as u32, &shared);
        assert_ne!(
            before,
            after,
            "{k} {:?}",
            seq::step(&shared, 0, k % VOICES, k)
        );
        let t = Instant::now();
        let dirty = ed.tick();
        edit += t.elapsed();
        // Only pixels of its row go to the window (since 0.10 the changed
        // strips of it, not the whole row).
        let row = display::row_rect(k % VOICES);
        assert!(!dirty.is_empty());
        for (x, y, w, h) in dirty {
            assert!(
                x as f32 >= row.x - 1.0
                    && y as f32 >= row.y - 1.0
                    && (x + w) as f32 <= row.right() + 1.0
                    && (y + h) as f32 <= row.bottom() + 1.0,
                "an edit redraws in its row"
            );
        }
    }
    let edit_ms = edit.as_secs_f64() * 1000.0 / 16.0;
    eprintln!("a frame after a step edit: {edit_ms:.2} ms");
    if !cfg!(debug_assertions) {
        assert!(ms < 1.0, "{ms}");
        assert!(edit_ms < 1.5, "{edit_ms}");
    }
}

#[path = "tests_addon.rs"]
mod addon;
#[path = "tests_010.rs"]
mod v010;
#[path = "tests_05.rs"]
mod v05;
#[path = "tests_06.rs"]
mod v06;
#[path = "tests_07.rs"]
mod v07;

#[test]
fn an_offline_render_waits_for_the_samples() {
    let dir = tmp("offline");
    let tone: Vec<f32> = (0..4410)
        .map(|i| 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / 44100.0).sin())
        .collect();
    let path = dir.join("tone.wav");
    std::fs::write(
        &path,
        wav::write(44100, 24, false, std::slice::from_ref(&tone)),
    )
    .unwrap();
    let mut rig = Rig::new(48000.0);
    rig.shared.set_string(CLAP, path.to_str().unwrap());
    // The first offline block already plays the sample: no sleeping here.
    let t = Transport {
        offline: true,
        ..Transport::default()
    };
    rig.block(256, t, &[], 0);
    assert!(rig.p.has_sample(CLAP));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 1.6.3: offline renders from fresh instances are the same every time,
/// however the loader's timing falls (the sample is taken in the first
/// block even while the loader holds its mailbox).
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let dir = tmp("offline-rep");
    let tone: Vec<f32> = (0..4410)
        .map(|i| 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / 44100.0).sin())
        .collect();
    let path = dir.join("tone.wav");
    std::fs::write(
        &path,
        wav::write(44100, 24, false, std::slice::from_ref(&tone)),
    )
    .unwrap();
    let take = |pause_ms: u64| {
        let mut rig = Rig::new(48000.0);
        std::thread::sleep(Duration::from_millis(pause_ms));
        rig.shared.set_string(CLAP, path.to_str().unwrap());
        let t = Transport {
            offline: true,
            ..Transport::default()
        };
        let note = Note {
            offset: 7,
            kind: NoteKind::On {
                key: 24 + CLAP as u8,
                velocity: 0.8,
            },
            channel: 0,
        };
        let mut out = Vec::new();
        for k in 0..40 {
            let notes: &[Note] = if k == 0 {
                std::slice::from_ref(&note)
            } else {
                &[]
            };
            let (l, r) = rig.block(256, t, notes, 0);
            out.extend(l);
            out.extend(r);
        }
        assert!(rig.p.has_sample(CLAP));
        out
    };
    let a = take(0);
    assert!(a.iter().any(|x| x.abs() > 1e-3), "it plays");
    for pause in [0, 3, 40] {
        let b = take(pause);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
