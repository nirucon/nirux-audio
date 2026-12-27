//! Engine tests of tempo and meter changes (1.5.0): the click across
//! meter changes, the count-in into a change, audio kept in time by a
//! retime, MIDI following the beats.
use super::host::{pair, render, Host};
use super::media::write_wav_f32;
use super::rt::{Cmd, Event, RecordSet, Rt};
use super::tests::tmp;
use crate::model::*;
use crate::ops::{apply, Op};
use crate::tempo::TempoMap;

fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
}

fn tp(beat: f64, bpm: f64, ramp: bool) -> TempoPoint {
    TempoPoint { beat, bpm, ramp }
}

fn mp(beat: f64, num: u32, den: u32) -> MeterPoint {
    MeterPoint { beat, num, den }
}

/// Run `blocks` blocks of `n` and keep the cue output (the click).
fn cue(rt: &mut Rt, host: &mut Host, blocks: usize, n: usize) -> Vec<f32> {
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut out = Vec::with_capacity(blocks * n);
    for _ in 0..blocks {
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        out.extend_from_slice(&c);
        host.collect();
    }
    out
}

/// Where clicks start (a sound after at least 2000 silent samples) and
/// whether each is an accent (its peak against the others).
fn onsets(x: &[f32]) -> Vec<(usize, bool)> {
    let mut v = Vec::new();
    let mut quiet = usize::MAX / 2;
    for (i, s) in x.iter().enumerate() {
        if *s == 0.0 {
            quiet += 1;
            continue;
        }
        if quiet >= 2000 {
            let peak = x[i..(i + 200).min(x.len())]
                .iter()
                .fold(0.0f32, |m, s| m.max(s.abs()));
            v.push((i - 1, peak));
        }
        quiet = 0;
    }
    let top = v.iter().map(|o| o.1).fold(0.0f32, f32::max);
    v.into_iter().map(|(i, p)| (i, p > top * 0.8)).collect()
}

fn click_project() -> Project {
    let mut p = Project::new("click");
    p.master.limiter = false;
    p.click.on = true;
    p.click.voice = false;
    p.click.out = ClickOut::Cue;
    p
}

/// The click counts in each meter and accents the first count of every
/// bar, also right after a change (4/4, then 3/4 at bar 3, 7/8 at bar 6).
#[test]
fn the_click_accents_every_bar_across_meter_changes() {
    let d = tmp("click-meter");
    let mut p = click_project();
    p.time.meter = vec![mp(0.0, 4, 4), mp(8.0, 3, 4), mp(17.0, 7, 8)];
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    // 1.7.0 timing: the click is as late as the mix.
    let md = host.mix_delay;
    host.send(Cmd::Play);
    let x = cue(&mut rt, &mut host, 1100, 480);
    let got: Vec<(usize, bool)> = onsets(&x[..520_000 + md])
        .into_iter()
        .map(|(i, a)| (i - md, a))
        .collect();
    let mut want = Vec::new();
    // 4/4 at 120: a quarter is 24000 samples.
    for k in 0..8 {
        want.push((k * 24_000, k % 4 == 0));
    }
    // 3/4 from beat 8 (sample 192000), three bars.
    for k in 0..9 {
        want.push((192_000 + k * 24_000, k % 3 == 0));
    }
    // 7/8 from beat 17 (sample 408000): an eighth is 12000 samples.
    for k in 0..10 {
        want.push((408_000 + k * 12_000, k % 7 == 0));
    }
    // The click of the music starts on the sample before the count's
    // first sample (as since 1.0); a plain count-in exactly on it.
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (g, w) in got.iter().zip(&want) {
        assert!(g.0.abs_diff(w.0) <= 1 && g.1 == w.1, "{g:?} vs {w:?}");
    }
    let _ = std::fs::remove_dir_all(d);
}

/// A count-in into a recording that starts on a tempo and meter change
/// counts one bar of the new meter at the new tempo (1.5.0), with no
/// clicks of the music before it, then the recording starts on time.
#[test]
fn a_count_in_counts_the_tempo_and_meter_where_recording_starts() {
    let d = tmp("count-meter");
    let run = |voice: bool| {
        let mut p = click_project();
        p.click.on = false;
        p.click.voice = voice;
        p.click.count_in = 1;
        p.time.tempo = vec![tp(0.0, 120.0, false), tp(8.0, 90.0, false)];
        p.time.meter = vec![mp(0.0, 4, 4), mp(8.0, 3, 4)];
        let (mut host, mut rt) = pair(48000.0, None);
        host.sync(&p, &d);
        assert_eq!(host.mix_delay, super::dsp::limiter_look(48000.0));
        // Beat 8 is 4 s in at 120 BPM.
        host.send(Cmd::Record(
            Box::new(RecordSet {
                inputs: vec![],
                outputs: vec![],
                master: None,
                start: 192_000,
                frames: 0,
                punch: None,
                punch_h: 0,
                fly: false,
                count: true,
                x: Default::default(),
            }),
            false,
        ));
        let x = cue(&mut rt, &mut host, 250, 480);
        let mut started = None;
        while let Some(e) = host.events.pop() {
            if let Event::RecordStarted { sample } = e {
                started = Some(sample);
            }
        }
        (x, started)
    };
    let (x, started) = run(false);
    // Three quarters at 90 BPM (32000 samples each) before sample
    // 192000: playing starts at 96000.
    assert_eq!(started, Some(192_000));
    // 1.7.0 timing: the counts come out the mix delay late.
    let md = super::dsp::limiter_look(48000.0);
    assert_eq!(
        onsets(&x),
        vec![(md, true), (32_000 + md, false), (64_000 + md, false)]
    );
    // The voice counts "1 2 3" on those counts.
    let (v, _) = run(true);
    let diff: Vec<f32> = v.iter().zip(&x).map(|(a, b)| a - b).collect();
    for k in 0..3 {
        let s = k * 32_000 + md;
        let e: f32 = diff[s..s + 4800].iter().map(|x| x * x).sum();
        assert!(e > 0.05, "count {}: {e}", k + 1);
    }
    let quiet: f32 = diff[96_000 + md..].iter().map(|x| x * x).sum();
    assert!(quiet < 1e-6, "no words after the count-in: {quiet}");
    let _ = std::fs::remove_dir_all(d);
}

fn noise(n: usize, mut seed: u32) -> Vec<f32> {
    (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        })
        .collect()
}

fn audio_clip(file: &str, start: f64, frames: u64) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: vec![AudioTake {
                file: file.into(),
                src: 0,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    }
}

/// Audio after a tempo or meter edit plays at exactly the same samples
/// (bit for bit, automation of the track included) when the edit is a
/// Retime; the plain SetTime of 1.3 moves it with the beats.
#[test]
fn a_retime_keeps_audio_bit_identical() {
    let d = tmp("retime");
    write_wav_f32(&d.join("media/n.wav"), 48000, &[&noise(60_000, 7)]).unwrap();
    let mut p = Project::new("retime");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "N".into(),
            plugin: None,
            index: None,
        },
    );
    let a = p.tracks[0].id;
    for start in [1.0, 10.0, 21.5] {
        op(
            &mut p,
            Op::AddClip {
                track: a,
                clip: audio_clip("media/n.wav", start, 40_000),
            },
        );
    }
    op(
        &mut p,
        Op::SetLane {
            track: a,
            lane: Lane {
                target: Target::Volume,
                points: vec![(0.0, 0.0), (12.0, -12.0), (24.0, 0.0)],
                on: true,
            },
        },
    );
    let frames = 900_000;
    let (l0, r0) = render(&p, &d, 48000.0, 0, frames, 512);
    let edits = [
        Time {
            tempo: vec![tp(0.0, 120.0, false), tp(4.0, 75.0, false)],
            ..p.time.clone()
        },
        Time {
            tempo: vec![tp(0.0, 120.0, true), tp(16.0, 170.0, false)],
            meter: vec![mp(0.0, 4, 4), mp(8.0, 7, 8)],
            ..p.time.clone()
        },
    ];
    for time in edits {
        let mut q = p.clone();
        op(
            &mut q,
            Op::Retime {
                time: time.clone(),
                step: false,
            },
        );
        let (l, r) = render(&q, &d, 48000.0, 0, frames, 512);
        assert!(
            l.iter().zip(&l0).all(|(a, b)| a.to_bits() == b.to_bits())
                && r.iter().zip(&r0).all(|(a, b)| a.to_bits() == b.to_bits()),
            "retimed audio moved ({:?})",
            time.tempo
        );
        // The 1.3 op moves the audio with the beats.
        let mut s = p.clone();
        op(&mut s, Op::SetTime { time });
        let (l, _) = render(&s, &d, 48000.0, 0, frames, 512);
        assert!(l.iter().zip(&l0).any(|(a, b)| a != b));
    }
    let _ = std::fs::remove_dir_all(d);
}

/// MIDI follows the beats across a jump and a ramp: a note on beat 12
/// sounds where the new map puts beat 12.
#[test]
fn midi_follows_the_beats_across_tempo_changes() {
    let d = tmp("retime-midi");
    let mut p = Project::new("midi");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "SYNTH".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        },
    );
    let t = p.tracks[0].id;
    op(
        &mut p,
        Op::AddClip {
            track: t,
            clip: Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: 8.0,
                name: String::new(),
                mute: false,
                take: 0,
                data: ClipData::Midi {
                    looped: None,
                    len: 8.0,
                    takes: vec![MidiTake {
                        notes: vec![Note(4.0, 1.0, 69, 110, 0)],
                        cc: vec![],
                    }],
                },
            },
        },
    );
    let first = |p: &Project| {
        let (l, r) = render(p, &d, 48000.0, 0, 600_000, 256);
        l.iter()
            .zip(&r)
            .position(|(a, b)| a.abs().max(b.abs()) > 1e-4)
            .expect("the note sounds")
    };
    // 120 BPM: beat 12 is sample 288000 (plus the synth's attack).
    let lag = first(&p) as f64 - 288_000.0;
    assert!((0.0..2000.0).contains(&lag), "{lag}");
    let time = Time {
        tempo: vec![
            tp(0.0, 120.0, true),
            tp(6.0, 60.0, false),
            tp(10.0, 90.0, false),
        ],
        ..p.time.clone()
    };
    op(&mut p, Op::Retime { time, step: false });
    let tm = TempoMap::new(&p.time, 48_000);
    let want = tm.beat_to_sample(12.0);
    let at = first(&p) as f64;
    assert!((at - want - lag).abs() <= 2.0, "{at} vs {want} + {lag}");
    assert!((want - 288_000.0).abs() > 10_000.0);
    let _ = std::fs::remove_dir_all(d);
}
