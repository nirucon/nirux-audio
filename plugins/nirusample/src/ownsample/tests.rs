//! SAMPLE MY INSTRUMENT tests, on generated hits only (never a real
//! recording).
use super::auto::{self, AutoPlan, MidiOut};
use super::process::{self, loop_quality};
use super::write::{self, check_pack};
use super::*;
use crate::audio::Job;

const SR: f32 = 48_000.0;

/// A little deterministic noise.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// A drum-like hit: a pitched thump with a noisy attack, decaying over
/// `decay` seconds.
fn drum(len_s: f32, amp: f32, hz: f32, decay: f32, n: &mut Noise) -> Vec<f32> {
    let len = (len_s * SR) as usize;
    (0..len)
        .map(|i| {
            let t = i as f32 / SR;
            let env = (-t / decay).exp();
            let click = if t < 0.004 {
                n.next() * (1.0 - t / 0.004)
            } else {
                0.0
            };
            amp * env * (0.8 * (std::f32::consts::TAU * hz * t).sin() + 0.4 * click)
        })
        .collect()
}

/// A recording: noise at -70 dBFS with `hits` (onset seconds, samples)
/// added. Returns the samples and the onsets in frames.
fn recording(total_s: f32, hits: &[(f32, Vec<f32>)]) -> (Vec<f32>, Vec<usize>) {
    let mut n = Noise(0x1234_5678);
    let len = (total_s * SR) as usize;
    let mut x: Vec<f32> = (0..len).map(|_| n.next() * 0.000_3).collect();
    let mut at = Vec::new();
    for (t, h) in hits {
        let a = (t * SR) as usize;
        at.push(a);
        for (k, v) in h.iter().enumerate() {
            if a + k < len {
                x[a + k] += v;
            }
        }
    }
    (x, at)
}

/// Feed `x` as stereo (the same on both sides) in blocks of 512 frames.
fn feed_all(s: &mut Session, x: &[f32]) {
    s.start_pass();
    for c in x.chunks(512) {
        let inter: Vec<f32> = c.iter().flat_map(|v| [*v, *v]).collect();
        s.feed_interleaved(&inter, 2);
    }
    s.end_pass();
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "nirusample-own-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn perc_plan() -> Plan {
    let mut p = Plan::new(Kind::Percussion);
    p.name = "Test Drum".into();
    p.zones = vec!["CENTER".into(), "EDGE".into()];
    p.layers = 3;
    p.rrs = 2;
    p
}

/// The hits of `plan` in the wizard's order, 0.9 s apart, louder per
/// layer, a lower pitch for the center.
fn perc_hits(plan: &Plan) -> Vec<(f32, Vec<f32>)> {
    let mut n = Noise(99);
    let amps = [0.08, 0.25, 0.7];
    plan.cells()
        .iter()
        .enumerate()
        .map(|(k, c)| {
            let hz = if c.row == 0 { 90.0 } else { 240.0 };
            (
                0.5 + k as f32 * 0.9,
                drum(0.8, amps[c.layer as usize - 1], hz, 0.08, &mut n),
            )
        })
        .collect()
}

#[test]
fn the_grid_asks_in_order() {
    let p = perc_plan();
    let cells = p.cells();
    assert_eq!(cells.len(), 2 * 3 * 2);
    assert_eq!(
        cells[0],
        Cell {
            row: 0,
            layer: 1,
            rr: 1
        }
    );
    assert_eq!(
        cells[1],
        Cell {
            row: 0,
            layer: 1,
            rr: 2
        }
    );
    assert_eq!(
        cells[6],
        Cell {
            row: 1,
            layer: 1,
            rr: 1
        }
    );
    assert_eq!(p.ask(cells[3]), "Hit CENTER, MEDIUM, take 2 of 2");
    assert_eq!(p.rows()[1].key, PERC_BASE_KEY + 1);
    let mut q = Plan::new(Kind::Pitched);
    q.lo = 48;
    q.hi = 60;
    q.step = 4;
    assert_eq!(q.notes(), vec![48, 52, 56, 60]);
    assert_eq!(note_name(60), "C4");
    assert_eq!(note_name(46), "A#2");
    assert_eq!(file_name("  shaman drum_2 "), "SHAMAN-DRUM-2");
}

#[test]
fn hits_go_to_their_cells_and_trim_at_the_attack() {
    let plan = perc_plan();
    let (x, truth) = recording(0.5 + 12.0 * 0.9 + 1.0, &perc_hits(&plan));
    let mut s = Session::new(plan.clone(), SR);
    feed_all(&mut s, &x);
    assert!(s.done(), "{} of 12", s.filled());
    for (k, h) in s.hits.iter().enumerate() {
        let h = h.unwrap();
        let d = h.at as i64 - truth[k] as i64;
        assert!(d.abs() <= (0.004 * SR) as i64, "cell {k}: {d} frames off");
    }
    assert!(s.layer_order_problems().is_empty());
    let (smp, rep) = process::process(&s, &Job::new());
    assert_eq!(smp.len(), 12);
    assert!(
        rep.noise_floor_db < -60.0 && rep.noise_floor_db > -85.0,
        "{}",
        rep.noise_floor_db
    );
    for (k, x) in smp.iter().enumerate() {
        // Starts at the attack: the pre-roll is 2 ms, never over 5.
        let pre = truth[k] as i64 - x.from as i64;
        assert!((0..=(0.005 * SR) as i64).contains(&pre), "{k}: pre {pre}");
        // The tail ends before the next hit and long after the attack.
        let next = truth.get(k + 1).copied().unwrap_or(usize::MAX);
        assert!(x.to < next, "{k}");
        assert!(x.to - x.from > (0.2 * SR) as usize, "{k}: too short");
        assert!(!x.cut_short);
        // The tail fades to nothing.
        let last = *x.audio.ch[0].last().unwrap();
        assert!(last.abs() < 1e-4);
    }
    // One gain: the loudest at -1 dBFS and the layers rising.
    let peak = smp.iter().map(|x| x.audio.peak()).fold(0.0f32, f32::max);
    assert!((20.0 * peak.log10() + 1.0).abs() < 0.05, "{peak}");
    for row in 0..2 {
        let lv: Vec<f32> = (1..=3)
            .map(|l| {
                smp.iter()
                    .filter(|x| x.cell.row == row && x.cell.layer == l)
                    .map(|x| x.audio.peak())
                    .fold(0.0, f32::max)
            })
            .collect();
        assert!(lv[0] < lv[1] && lv[1] < lv[2], "{lv:?}");
        // Relative dynamics kept: 0.08 : 0.7 is about -19 dB.
        let rel = 20.0 * (lv[0] / lv[2]).log10();
        assert!((rel + 18.8).abs() < 1.5, "{rel}");
    }
}

#[test]
fn a_percussion_pack_is_valid_and_plays_each_zone_on_its_key() {
    let plan = perc_plan();
    let (x, _) = recording(0.5 + 12.0 * 0.9 + 1.0, &perc_hits(&plan));
    let mut s = Session::new(plan.clone(), SR);
    feed_all(&mut s, &x);
    let (smp, _) = process::process(&s, &Job::new());
    let home = tmp("perc");
    let dir = write::target_dir(&plan, &home);
    assert_eq!(dir, home.join("TEST-DRUM"));
    let w = write::write_pack(&plan, &smp, &dir, "test").unwrap();
    assert_eq!(w.files.len(), 12);
    assert!(!w.stereo, "the same on both sides is mono");
    assert!(dir.join("TEST-DRUM_C2_v1_rr1.wav").is_file());
    assert!(dir.join("TEST-DRUM_C#2_v3_rr2.wav").is_file());
    assert!(dir.join("TEST-DRUM.sfz").is_file());
    let bad = check_pack(&dir);
    assert!(bad.is_empty(), "{bad:?}");
    let d = crate::multi::pack::read(&dir).unwrap();
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!(d.format, "SFZ");
    let z = &d.arts[0].zones;
    assert_eq!(z.len(), 12);
    for zz in z {
        assert_eq!(zz.lokey, zz.hikey);
        assert_eq!(zz.keytrack, 0.0);
        assert_eq!(zz.seq_len, 2);
    }
    let center_loud = z
        .iter()
        .find(|zz| zz.lokey == 36 && zz.hivel == 127 && zz.seq_pos == 1)
        .unwrap();
    assert_eq!(center_loud.lovel, 85);
    // The names also read without the SFZ (the spec's own way).
    std::fs::remove_file(dir.join("TEST-DRUM.sfz")).unwrap();
    let d = crate::multi::pack::read(&dir).unwrap();
    assert_eq!(d.format, "NIRU pack");
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    assert_eq!(d.toml.kind, "percussion");
    assert_eq!(d.toml.zones, vec!["CENTER=C2", "EDGE=C#2"]);
    // Written again (a redo): the marker lets it, another pack is safe.
    write::write_pack(&plan, &smp, &dir, "test").unwrap();
    let other = home.join("OTHER");
    std::fs::create_dir_all(&other).unwrap();
    assert!(write::write_pack(&plan, &smp, &other, "test").is_err());
    let mut p2 = plan.clone();
    p2.name = "Other".into();
    assert_eq!(write::target_dir(&p2, &home), home.join("OTHER-2"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn rolls_on_a_ringing_drum_are_separate_hits() {
    let mut plan = perc_plan();
    plan.zones = vec!["CENTER".into()];
    plan.layers = 1;
    plan.rrs = 5;
    let mut n = Noise(7);
    // Hits 150 ms apart, each while the last one still rings (long decay).
    let hits: Vec<(f32, Vec<f32>)> = (0..5)
        .map(|k| (0.5 + k as f32 * 0.15, drum(1.5, 0.5, 80.0, 0.6, &mut n)))
        .collect();
    let (x, truth) = recording(3.0, &hits);
    let mut s = Session::new(plan, SR);
    feed_all(&mut s, &x);
    assert!(s.done(), "{}", s.filled());
    for (k, h) in s.hits.iter().enumerate() {
        let d = h.unwrap().at as i64 - truth[k] as i64;
        assert!(d.abs() <= (0.004 * SR) as i64, "{k}: {d}");
    }
    let (smp, rep) = process::process(&s, &Job::new());
    // All but the last were cut by the next hit: the wizard says so.
    assert!(smp[..4].iter().all(|x| x.cut_short));
    assert!(rep.notes.iter().any(|n| n.contains("still ringing")));
}

#[test]
fn redo_replaces_one_cell_and_sorting_fixes_the_layers() {
    let mut plan = perc_plan();
    plan.zones = vec!["CENTER".into()];
    plan.rrs = 1;
    let mut n = Noise(3);
    // Played loud, soft, medium: the layers are out of order.
    let amps = [0.7, 0.08, 0.25];
    let hits: Vec<(f32, Vec<f32>)> = amps
        .iter()
        .enumerate()
        .map(|(k, a)| (0.5 + k as f32 * 0.9, drum(0.8, *a, 100.0, 0.08, &mut n)))
        .collect();
    let (x, _) = recording(3.5, &hits);
    let mut s = Session::new(plan.clone(), SR);
    feed_all(&mut s, &x);
    assert!(s.done());
    assert!(!s.layer_order_problems().is_empty());
    let (_, rep) = process::process(&s, &Job::new());
    assert!(
        rep.notes.iter().any(|n| n.contains("SORT BY LEVEL")),
        "{:?}",
        rep.notes
    );
    // Sorted by level: soft, medium, loud.
    s.plan.sort_layers = true;
    let a = s.assigned();
    let peaks: Vec<f32> = a.iter().map(|(_, h)| h.peak).collect();
    assert!(peaks[0] < peaks[1] && peaks[1] < peaks[2], "{peaks:?}");
    assert_eq!(a[0].0.layer, 1);
    // REDO the first cell: the next hit goes there, the rest stay.
    s.plan.sort_layers = false;
    let before = s.hits.clone();
    s.redo(0);
    assert_eq!(s.next, Some(0));
    let (y, _) = recording(1.5, &[(0.4, drum(0.8, 0.06, 100.0, 0.08, &mut n))]);
    feed_all(&mut s, &y);
    assert!(s.done());
    assert_ne!(s.hits[0], before[0]);
    assert_eq!(s.hits[1..], before[1..]);
    assert!(s.hits[0].unwrap().at > x.len() - 10);
    assert!(s.layer_order_problems().is_empty() || s.hits[0].unwrap().peak < 0.1);
}

/// A harmonic tone at `hz` (three partials) with an envelope.
fn tone(hz: f32, amp: f32, hold_s: f32, rel_s: f32, lfo: f32) -> Vec<f32> {
    let len = ((hold_s + rel_s) * SR) as usize;
    (0..len)
        .map(|i| {
            let t = i as f32 / SR;
            let att = (t / 0.01).min(1.0);
            let rel = if t > hold_s {
                (-(t - hold_s) / (rel_s * 0.2)).exp()
            } else {
                1.0
            };
            let wob = 1.0 + 0.1 * (std::f32::consts::TAU * lfo * t).sin();
            let p = std::f32::consts::TAU * hz * t;
            amp * att * rel * wob * (p.sin() + 0.4 * (2.0 * p).sin() + 0.2 * (3.0 * p).sin()) / 1.6
        })
        .collect()
}

fn hz(k: u8) -> f32 {
    440.0 * 2f32.powf((k as f32 - 69.0) / 12.0)
}

#[test]
fn pitched_notes_are_named_by_their_pitch() {
    let mut plan = Plan::new(Kind::Pitched);
    plan.name = "Test Harp".into();
    plan.lo = 48;
    plan.hi = 56;
    plan.step = 4;
    plan.layers = 2;
    plan.rrs = 1;
    // C3, E3 and (played a semitone high) G#3 -> A3... the third row is
    // planned G#3 (56) but played A3 (57).
    let played = [48u8, 48, 52, 52, 57, 57];
    let hits: Vec<(f32, Vec<f32>)> = played
        .iter()
        .enumerate()
        .map(|(k, n)| {
            let amp = if k % 2 == 0 { 0.2 } else { 0.6 };
            (0.5 + k as f32 * 2.0, tone(hz(*n), amp, 1.0, 0.6, 0.0))
        })
        .collect();
    let (x, truth) = recording(13.0, &hits);
    let mut s = Session::new(plan.clone(), SR);
    feed_all(&mut s, &x);
    assert!(s.done(), "{}", s.filled());
    for (k, h) in s.hits.iter().enumerate() {
        let d = h.unwrap().at as i64 - truth[k] as i64;
        assert!(d.abs() <= (0.01 * SR) as i64, "{k}: {d}");
    }
    let (smp, rep) = process::process(&s, &Job::new());
    let keys: Vec<u8> = smp.iter().map(|x| x.key).collect();
    assert_eq!(keys, vec![48, 48, 52, 52, 57, 57], "{:?}", rep.notes);
    assert!(
        rep.notes.iter().any(|n| n.contains("heard A3")),
        "{:?}",
        rep.notes
    );
    let home = tmp("pitched");
    let dir = write::target_dir(&plan, &home);
    write::write_pack(&plan, &smp, &dir, "test").unwrap();
    assert!(dir.join("TEST-HARP_A3_v2.wav").is_file());
    assert!(!dir.join("TEST-HARP.sfz").exists());
    assert!(check_pack(&dir).is_empty(), "{:?}", check_pack(&dir));
    let d = crate::multi::pack::read(&dir).unwrap();
    assert_eq!(d.format, "NIRU pack");
    assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn drones_get_a_clean_loop_in_the_file() {
    let mut plan = Plan::new(Kind::Drone);
    plan.name = "Test Drone".into();
    plan.lo = 45;
    plan.hi = 45;
    let (x, _) = recording(9.0, &[(0.5, tone(hz(45), 0.4, 6.0, 1.5, 0.5))]);
    let mut s = Session::new(plan.clone(), SR);
    feed_all(&mut s, &x);
    assert!(s.done());
    let (smp, _) = process::process(&s, &Job::new());
    let (l0, l1, q) = smp[0].loop_pts.expect("a loop");
    assert!(l1 > l0 + SR as usize, "{l0}..{l1}");
    assert!(q > 0.9, "seam {q}");
    // The metric: a loop put at random is worse.
    let m = smp[0].audio.mono();
    let bad = loop_quality(&m, SR, l0 + 313, l1 - 1187);
    assert!(bad < q, "{bad} vs {q}");
    let home = tmp("drone");
    let dir = write::target_dir(&plan, &home);
    let w = write::write_pack(&plan, &smp, &dir, "test").unwrap();
    let (meta, _) = crate::meta::read_meta_file(&w.files[0]).unwrap();
    let (a, b) = meta.loop_points.expect("smpl loop");
    assert!((a as i64 - l0 as i64).abs() <= 2 && (b as i64 - l1 as i64).abs() <= 2);
    assert!(check_pack(&dir).is_empty());
    let text = std::fs::read_to_string(dir.join("pack.toml")).unwrap();
    assert!(text.contains("sustain = \"loop\""));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn denoise_is_gentle_and_optional() {
    let mut plan = perc_plan();
    plan.zones = vec!["CENTER".into()];
    plan.layers = 1;
    plan.rrs = 2;
    plan.denoise = true;
    let mut n = Noise(5);
    let hits: Vec<(f32, Vec<f32>)> = (0..2)
        .map(|k| (1.0 + k as f32 * 1.0, drum(0.8, 0.5, 120.0, 0.1, &mut n)))
        .collect();
    let (x, _) = recording(3.5, &hits);
    let mut s = Session::new(plan, SR);
    feed_all(&mut s, &x);
    let (smp, rep) = process::process(&s, &Job::new());
    assert!(rep.denoised, "{:?}", rep.notes);
    assert_eq!(smp.len(), 2);
    assert!(smp.iter().all(|x| x.audio.peak() > 0.5));
}

/// A loopback "synth": what it is sent comes back as tones after its
/// latency, at the note's pitch and the velocity's level.
struct Loopback {
    latency: usize,
    now: usize,
    /// (start frame, note, velocity, off frame)
    notes: Vec<(usize, u8, u8, Option<usize>)>,
}

impl MidiOut for Loopback {
    fn send(&mut self, msg: [u8; 3]) -> Result<(), String> {
        match msg[0] & 0xF0 {
            0x90 => self
                .notes
                .push((self.now + self.latency, msg[1], msg[2], None)),
            0x80 => {
                let off = self.now + self.latency;
                if let Some(n) = self
                    .notes
                    .iter_mut()
                    .rev()
                    .find(|n| n.1 == msg[1] && n.3.is_none())
                {
                    n.3 = Some(off);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Loopback {
    fn render(&self, from: usize, n: usize) -> Vec<f32> {
        (from..from + n)
            .map(|i| {
                let mut v = 0.000_2 * ((i as f32 * 0.37).sin());
                for &(s, note, vel, off) in &self.notes {
                    if i < s {
                        continue;
                    }
                    let t = (i - s) as f32 / SR;
                    let att = (t / 0.005).min(1.0);
                    let rel = match off {
                        Some(o) if i > o => (-((i - o) as f32 / SR) / 0.15).exp(),
                        _ => 1.0,
                    };
                    if rel < 1e-5 {
                        continue;
                    }
                    let a = vel as f32 / 127.0 * 0.5;
                    v += a * att * rel * (std::f32::consts::TAU * hz(note) * t).sin();
                }
                v
            })
            .collect()
    }
}

#[test]
fn midi_autosampling_through_a_loopback_compensates_the_latency() {
    let ap = AutoPlan {
        name: "Loop Synth".into(),
        lo: 48,
        hi: 60,
        step: 6,
        velocities: auto::velocities(3),
        rrs: 1,
        note_s: 0.6,
        release_s: 0.8,
        channel: 2,
        sustains: false,
    };
    assert_eq!(ap.velocities, vec![42, 84, 127]);
    let latency = (0.031 * SR) as usize;
    let mut fake = Loopback {
        latency,
        now: 0,
        notes: Vec::new(),
    };
    let mut run = auto::Run::new(ap.clone(), SR);
    let mut rec: Vec<f32> = Vec::new();
    loop {
        fake.now = rec.len();
        let done = run.tick(rec.len(), &mut fake).unwrap();
        if done {
            break;
        }
        let chunk = fake.render(rec.len(), 256);
        rec.extend_from_slice(&chunk);
        assert!(rec.len() < 60 * SR as usize, "runs away");
    }
    // Channel 2, every note on and off sent.
    assert_eq!(fake.notes.len(), 3 * 3);
    assert!(fake.notes.iter().all(|n| n.3.is_some()));
    let (s, lat) = auto::to_session(&ap, &run.steps, vec![rec], SR);
    // Notes go out at the first block at or after their frame (256 here).
    assert!(
        lat >= latency && lat <= latency + 256 + 48,
        "latency {lat} vs {latency}"
    );
    assert!(s.done());
    let (smp, rep) = process::process(&s, &Job::new());
    assert_eq!(smp.len(), 9);
    for (k, x) in smp.iter().enumerate() {
        let truth = fake.notes[k].0;
        let pre = truth as i64 - x.from as i64;
        assert!((0..=(0.005 * SR) as i64).contains(&pre), "{k}: pre {pre}");
        assert_eq!(x.key, fake.notes[k].1, "{:?}", rep.notes);
        // It keeps the release, and stops before the next note.
        assert!(
            x.to - x.from > (0.7 * SR) as usize,
            "{k}: {}..{} truth {truth} {:?}",
            x.from,
            x.to,
            fake.notes[k]
        );
        if let Some(next) = fake.notes.get(k + 1) {
            assert!(x.to <= next.0);
        }
    }
    let v: Vec<f32> = smp.iter().take(3).map(|x| x.audio.peak()).collect();
    assert!(v[0] < v[1] && v[1] < v[2], "{v:?}");
    // Cancel sends all notes off.
    let mut run2 = auto::Run::new(ap, SR);
    fake.notes.clear();
    fake.now = (0.6 * SR) as usize;
    run2.tick(fake.now, &mut fake).unwrap();
    assert_eq!(fake.notes.len(), 1);
    run2.stop(&mut fake);
    assert!(fake.notes[0].3.is_some());
}

#[test]
fn a_session_is_kept_and_read_back() {
    let plan = perc_plan();
    let (x, _) = recording(0.5 + 12.0 * 0.9 + 1.0, &perc_hits(&plan));
    let mut s = Session::new(plan, SR);
    feed_all(&mut s, &x);
    let d = tmp("keep");
    super::keep::save(&s, &d).unwrap();
    let t = super::keep::load(&d).unwrap();
    assert_eq!(t.plan, s.plan);
    assert_eq!(t.hits, s.hits);
    assert_eq!(t.onsets, s.onsets);
    assert_eq!(t.pass_ends, s.pass_ends);
    assert_eq!(t.frames(), s.frames());
    assert!((t.audio[0][1000] - s.audio[0][1000]).abs() < 1e-7);
    let _ = std::fs::remove_dir_all(&d);
}

// ------------------------------------------------ the page in the plugin

mod in_plugin {
    use super::super::page::{self, Act};
    use super::*;
    use crate::params::*;
    use crate::NiruSample;
    use niruaudio::plugin::{Context, Plugin, Transport};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    /// A private home (instrument home, data dir) for one test.
    struct Home(std::path::PathBuf);
    impl Home {
        fn new(name: &str) -> Home {
            let d =
                std::env::temp_dir().join(format!("nirusample-own-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("data")).unwrap();
            std::env::set_var("XDG_DATA_HOME", d.join("data"));
            std::env::set_var("XDG_CONFIG_HOME", d.join("config"));
            std::env::set_var("HOME", &d);
            Home(d)
        }
    }
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ctx(shared: &niruaudio::shared::Shared) -> Context<'_> {
        Context {
            transport: Transport::default(),
            shared,
            sample_rate: SR,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        }
    }

    #[test]
    fn the_wizard_records_the_track_input_and_makes_a_pack_that_plays() {
        let _g = crate::tests::serial();
        let h = Home::new("wizard");
        let shared = niruaudio::plugin::new_shared::<NiruSample>();
        let mut p = NiruSample::new(SR, 512, shared.clone());
        let s = p.studio.clone();
        {
            let mut w = s.own.lock().unwrap();
            w.plan.zones = vec!["CENTER".into(), "RIM".into()];
            w.plan.layers = 2;
            w.plan.rrs = 1;
        }
        shared.set_string(page::SLOT_OWN_NAME, "Frame Drum");
        page::act(&s, Act::Record);
        assert!(page::owns_recording(&s));
        assert_eq!(s.rec.load(Ordering::Acquire), crate::studio::REC_ON);
        // Four hits, soft and loud on each zone, through the track input.
        let mut n = Noise(11);
        let hits: Vec<(f32, Vec<f32>)> = [(90.0, 0.1), (90.0, 0.6), (300.0, 0.1), (300.0, 0.6)]
            .iter()
            .enumerate()
            .map(|(k, (hz, a))| (0.4 + k as f32 * 0.8, drum(0.7, *a, *hz, 0.07, &mut n)))
            .collect();
        let (x, _) = recording(4.0, &hits);
        let v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
        for c in x.chunks(256) {
            let mut l = c.to_vec();
            let mut r = c.to_vec();
            p.process(&v, &ctx(&shared), &mut l, &mut r);
            s.work();
            if !page::owns_recording(&s) {
                break;
            }
        }
        // All four cells filled: it stopped by itself.
        assert!(!page::owns_recording(&s));
        assert_eq!(s.rec.load(Ordering::Acquire), crate::studio::REC_IDLE);
        {
            let w = s.own.lock().unwrap();
            let se = w.session.as_ref().unwrap();
            assert!(se.done());
            assert!(se.layer_order_problems().is_empty());
        }
        // The RECORD page's take was never touched.
        assert!(s.state().take.data.is_empty());
        page::act(&s, Act::Make);
        let t = Instant::now();
        while s.own.lock().unwrap().busy || s.is_busy() {
            s.work();
            assert!(t.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        let dir = crate::multi::home::home().join("FRAME-DRUM");
        assert!(
            dir.join("FRAME-DRUM_C2_v1.wav").is_file(),
            "{:?}",
            s.own.lock().unwrap().report
        );
        assert!(dir.join("FRAME-DRUM_C#2_v2.wav").is_file());
        assert!(write::check_pack(&dir).is_empty());
        // Played in MULTI at once, and the raw session kept in the data dir.
        assert_eq!(shared.get(MODE) as usize, M_MULTI);
        assert!(!shared.string(crate::multi::SLOT_PACK).is_empty());
        let kept = h.0.join("data/nirux-audio/own-instruments/FRAME-DRUM");
        assert!(kept.join("recording.wav").is_file());
        assert!(kept.join("session.txt").is_file());
        // RESUME brings it back.
        s.own.lock().unwrap().session = None;
        page::act(&s, Act::Resume);
        assert!(s.own.lock().unwrap().session.as_ref().unwrap().done());
        // REDO a cell: the next hit goes there.
        page::act(&s, Act::Cell(1));
        page::act(&s, Act::Redo);
        assert!(!s.own.lock().unwrap().session.as_ref().unwrap().done());
    }

    #[test]
    fn the_page_draws_and_every_button_has_help() {
        let _g = crate::tests::serial();
        let _h = Home::new("draw");
        let shared = niruaudio::plugin::new_shared::<NiruSample>();
        let p = NiruSample::new(SR, 512, shared.clone());
        let mut ed = niruaudio::gui::Editor::new(
            niruaudio::plugin::editor_spec::<NiruSample>(),
            NiruSample::info(),
            NiruSample::params(),
            NiruSample::factory_presets(),
            shared.clone(),
            1.0,
        );
        let rect = crate::PAGE_RECT;
        shared.scope[crate::sample::S_PAGE].set(crate::studio::PAGE_OWN as f32);
        for k in 0..4 {
            page::act(&p.studio, Act::Kind(k));
            ed.tick();
            // Walk the page: every button answers the hover help.
            let mut found = 0;
            for yy in (0..rect.h as i32).step_by(6) {
                for xx in (0..rect.w as i32).step_by(10) {
                    if page::help(xx as f32, yy as f32, rect, &shared).is_some() {
                        found += 1;
                    }
                }
            }
            assert!(found > 100, "kind {k}: {found}");
        }
        drop(p);
    }
}
