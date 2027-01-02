//! 1.15 perf: `nirudaw rtbench`, a reproducible real-time benchmark of
//! the engine (docs/NIRUDAW-DESIGN.md, "The real-time benchmark").
//!
//! It generates a heavy project in a temporary folder (generated audio
//! only: noise, tones and chords, never a recording), then plays it the
//! way a device does: a driver thread at SCHED_FIFO wakes at absolute
//! times every `frames / rate` seconds (as PipeWire's driver does) and
//! calls the real audio path (`Rt::process_io`) with the worker pool
//! the DAW makes. With `--jack` the same engine runs as a JACK client
//! instead (PipeWire's JACK or a JACK server), and the device decides
//! the block (its output is silence: nothing plays through the
//! speakers). It records the armed inputs to disk through the real
//! recording path while it plays, then stops and measures the engine
//! at rest.
//!
//! What it reports: each block's DSP time against the block's time (p50,
//! p99, p99.9, max), the blocks that missed their deadline, how late the
//! driver woke, the CPU and wakeups of the engine's threads playing and
//! at rest, the heaviest tracks and plugins, page faults on the audio
//! thread, the memory and how long the project took to load.
use super::host::{pair, Host};
use super::media::{write_wav_f32, StreamWriter};
use super::rt::{cb_quantile, mono_ns, Cmd, RecordSet, Rt, Status};
use crate::model::*;
use crate::ops::{apply, Op, TrackField};
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Generated clips are this long (s).
const CLIP_SECS: f64 = 8.0;
/// The project's tempo (beats a second = BPM / 60).
const BPM: f64 = 120.0;
/// Device input channels the driver hands the engine.
const INPUTS: usize = 8;

/// The benchmark's options.
#[derive(Clone, Debug, Serialize)]
pub struct Opts {
    /// The device block (frames).
    pub frames: usize,
    pub rate: u32,
    /// Seconds measured while playing (after `warm` seconds).
    pub secs: f64,
    pub warm: f64,
    /// Seconds measured stopped, after playing.
    pub idle: f64,
    /// Playback audio tracks (each with clips and plugins).
    pub tracks: usize,
    /// Armed, monitored input tracks (amp and channel strip on each).
    pub armed: usize,
    /// Worker threads (None: the DAW's automatic count).
    pub workers: Option<usize>,
    /// The driver thread's SCHED_FIFO priority (0: normal class).
    pub prio: i32,
    /// Busy threads in the normal class on the other cores (a stand-in
    /// for stress-ng: they stream through 16 MB each).
    pub load: usize,
    /// Record the armed inputs to disk while playing.
    pub record: bool,
    /// Run as a JACK client instead of the built-in driver.
    pub jack: bool,
    /// The CPU wake limit held while it runs (us; 0: none), as the
    /// engine does (`cpuwake`).
    pub cpu_wake: u32,
    /// 1.15.1: the rig scene instead of the mixing project: two guitars
    /// and a bass through NIRURIG (NAM pedal, NAM amp and IR, generated
    /// models), eight NIRUSAMPLE drum tracks and `armed` guitar inputs
    /// through NIRURIG (`rig_project`).
    pub rig: bool,
    /// 1.18 antic: anticipative rendering (the tracks nothing live
    /// reaches are rendered this many ms ahead; None: off).
    pub ahead_ms: Option<u32>,
    /// 1.19 cpu: time every plugin (as while the Mix view or the CPU
    /// popover shows; the heaviest plugins need it). `--no-plugin-times`
    /// measures without, as NIRUDAW runs when neither shows.
    pub plugin_times: bool,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts {
            frames: 128,
            rate: 48_000,
            secs: 20.0,
            warm: 3.0,
            idle: 5.0,
            tracks: 40,
            armed: 8,
            workers: None,
            prio: 83,
            load: 0,
            record: true,
            jack: false,
            cpu_wake: crate::cpuwake::DEFAULT_US,
            rig: false,
            ahead_ms: None,
            plugin_times: true,
        }
    }
}

/// 1.18 antic: the anticipative renderer over a phase.
#[derive(Clone, Debug, Default, Serialize)]
pub struct AheadPhase {
    /// On at all (the rest is zero when not).
    pub on: bool,
    /// Tracks rendered ahead at the phase's end.
    pub tracks: u32,
    /// Slices the audio thread rendered a ring chunk itself (the ring ran
    /// empty), slices the tracks ahead were silent for (never expected),
    /// the ring off the transport's position, primings and the blocks the
    /// transport waited for them.
    pub inline_fallbacks: u64,
    pub underruns: u64,
    pub resyncs: u64,
    pub primes: u64,
    pub holds: u64,
    /// The shallowest the ring got while playing (ms; -1: not known).
    pub low_ms: f64,
    /// The renderer's time (% of one core).
    pub cpu: f64,
}

/// Quantiles of the blocks' DSP time (share of the block's time).
#[derive(Clone, Debug, Default, Serialize)]
pub struct Blocks {
    pub count: u64,
    pub p50: f64,
    pub p99: f64,
    pub p999: f64,
    pub max: f64,
    /// Blocks whose DSP took longer than the block lasts.
    pub over: u64,
    /// The mean DSP time (share of the block's time).
    pub mean: f64,
}

/// One thread group's cost over a phase.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Threads {
    pub name: String,
    pub threads: usize,
    /// CPU, % of one core.
    pub cpu: f64,
    /// Context switches a second (each is a wakeup or a preemption).
    pub switches: f64,
}

/// One phase (playing, or stopped).
#[derive(Clone, Debug, Default, Serialize)]
pub struct Phase {
    pub secs: f64,
    pub blocks: Blocks,
    /// The driver woke this late (us): p50, p99, max (built-in driver).
    pub wake_us: [f64; 3],
    /// Deadline misses: the block was not done by the next wakeup
    /// (built-in driver), or the device's xruns (JACK).
    pub misses: u64,
    /// The whole process, % of one core (the load threads left out).
    pub process_cpu: f64,
    pub process_switches: f64,
    pub threads: Vec<Threads>,
    /// Page faults on the audio thread (minor, major).
    pub audio_faults: [u64; 2],
    /// 1.15.1: where the slowest blocks go (built-in driver).
    pub spikes: Spikes,
    /// 1.16.0: tracks whose sleeping plugins were woken ahead of their
    /// sound (`Status::prewakes`).
    pub prewakes: u64,
    /// 1.17: single-thread probe slices of the worker switch
    /// (`Status::dsp_probes`), and the audio thread's waits that found a
    /// worker held up (`Status::dsp_stalls`).
    pub probes: u64,
    pub stalls: u64,
    /// 1.17: heavy slices one thread carried with a pool there, by
    /// reason (`Status::dsp_solo`).
    pub solo: [u64; 6],
    /// 1.18 antic.
    pub ahead: AheadPhase,
}

/// The whole report.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub version: String,
    pub cpu: String,
    pub driver: String,
    pub frames: usize,
    pub rate: u32,
    pub budget_us: f64,
    pub tracks: usize,
    pub plugins: usize,
    pub workers: usize,
    pub load_threads: usize,
    /// The CPU wake limit: "50 us", "off" or "not allowed".
    pub cpu_wake: String,
    /// The audio thread's and the workers' real-time priority (0: the
    /// normal class).
    pub audio_prio: i32,
    pub worker_prio: i32,
    /// Generating the media (s) and loading the project (compile and
    /// make every plugin, s).
    pub generate_secs: f64,
    pub load_secs: f64,
    pub playing: Phase,
    pub stopped: Phase,
    /// The heaviest tracks while playing: (name, % of one core).
    pub heavy_tracks: Vec<(String, f64)>,
    /// The tracks' time while playing (% of one core): those that could
    /// be rendered ahead (not armed or monitored, not busses) and the
    /// rest, which must run at the device block (the 1.6 design).
    pub ahead_able: f64,
    pub live_tracks: f64,
    /// The heaviest tracks while stopped: (name, % of one core).
    pub stopped_tracks: Vec<(String, f64)>,
    /// Per plugin: (name, instances, % of one core in all, per instance).
    pub plugins_cpu: Vec<(String, usize, f64, f64)>,
    /// Resident memory at the end (MB): all, anonymous (not the media
    /// files' pages), the peak.
    pub rss_mb: f64,
    pub anon_mb: f64,
    pub peak_mb: f64,
    /// Frames the recorders dropped (the disk was late).
    pub rec_dropped: u64,
    pub recorded_secs: f64,
    /// 1.21 perf: `RLIMIT_RTPRIO` (soft) of the run, None unlimited. 0
    /// means no thread may run real time: the numbers are not comparable
    /// (see [`rtprio_warning`]).
    pub rtprio_limit: Option<i32>,
    /// 1.21 perf: the hard limit (whether the fix needs sudo).
    pub rtprio_hard_limit: Option<i32>,
}

fn op(p: &mut Project, o: Op) -> Result<(), String> {
    apply(p, &o).map(|_| ()).map_err(|e| format!("{o:?}: {e}"))
}

fn last_id(p: &Project) -> u32 {
    p.tracks.iter().map(|t| t.id).max().unwrap_or(0)
}

/// A small deterministic noise source.
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    }
}

/// Four generated stems (`CLIP_SECS` each, mono): drums (decaying noise
/// bursts and a kick), bass (a saw-ish line), chords (detuned saws) and a
/// "voice" (filtered noise with a moving formant). Peak about -6 dBFS.
pub fn stems(rate: u32) -> Vec<(&'static str, Vec<f32>)> {
    let n = (CLIP_SECS * rate as f64) as usize;
    let sr = rate as f32;
    let beat = (sr * 60.0 / BPM as f32) as usize;
    let mut rng = Lcg(7);
    let drums: Vec<f32> = (0..n)
        .map(|i| {
            let t = (i % beat) as f32 / sr;
            let kick = (std::f32::consts::TAU * (50.0 + 120.0 * (-t * 30.0).exp()) * t).sin()
                * (-t * 8.0).exp();
            let hat = rng.next() * (-((i % (beat / 2)) as f32 / sr) * 40.0).exp() * 0.3;
            0.45 * kick + hat
        })
        .collect();
    let notes = [41.0f32, 41.0, 44.0, 39.0];
    let saw = |f: f32, i: usize| (i as f32 * f / sr).fract() * 2.0 - 1.0;
    let bass: Vec<f32> = (0..n)
        .map(|i| {
            let m = notes[(i / (beat * 4)) % notes.len()];
            let f = 440.0 * 2f32.powf((m - 69.0) / 12.0);
            0.4 * saw(f, i)
        })
        .collect();
    let chords: Vec<f32> = (0..n)
        .map(|i| {
            let m = notes[(i / (beat * 4)) % notes.len()] + 24.0;
            [0.0, 4.0, 7.0, 12.1]
                .iter()
                .map(|d| saw(440.0 * 2f32.powf((m + d - 69.0) / 12.0), i))
                .sum::<f32>()
                * 0.12
        })
        .collect();
    let mut lp = 0.0f32;
    let mut voice: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let a = 0.05 + 0.04 * (t * 1.3).sin();
            lp += (rng.next() - lp) * a;
            lp * (0.5 + 0.5 * (t * 2.0).sin().abs())
        })
        .collect();
    // Filtered noise has no fixed peak: set it to -6 dBFS.
    let peak = voice.iter().fold(1e-9f32, |m, v| m.max(v.abs()));
    voice.iter_mut().for_each(|v| *v *= 0.5 / peak);
    vec![
        ("drums", drums),
        ("bass", bass),
        ("chords", chords),
        ("voice", voice),
    ]
}

/// The benchmark project in `dir` (media written there): busses DRUMS
/// (NIRUCOMP), MUSIC (NIRUEQ), VERB (NIRUVERB) and DELAY (NIRUDELAY);
/// `armed` input tracks with NIRURIG and NIRUSTRIP, monitoring their
/// input, sending to VERB; `tracks` audio tracks playing the stems
/// through NIRUSTRIP and NIRUCOMP (every fourth also NIRUTAPE), into a
/// bus, with a send to VERB and every third to DELAY.
pub fn project(dir: &Path, o: &Opts, secs: f64) -> Result<Project, String> {
    std::fs::create_dir_all(dir.join("media")).map_err(|e| e.to_string())?;
    let st = stems(o.rate);
    for (name, x) in &st {
        write_wav_f32(&dir.join(format!("media/{name}.wav")), o.rate, &[x])?;
    }
    let frames = (CLIP_SECS * o.rate as f64) as u64;
    let clip_beats = CLIP_SECS * BPM / 60.0;
    let clips = (secs / CLIP_SECS).ceil() as usize + 1;
    let mut p = Project::new("rtbench");
    let bus = |p: &mut Project, name: &str, fx: &str| -> Result<u32, String> {
        op(
            p,
            Op::AddTrack {
                kind: TrackKind::Bus,
                name: name.into(),
                plugin: None,
                index: None,
            },
        )?;
        let id = last_id(p);
        slot(p, id, fx)?;
        Ok(id)
    };
    let drums = bus(&mut p, "DRUMS", "nirucomp")?;
    let music = bus(&mut p, "MUSIC", "nirueq")?;
    let verb = bus(&mut p, "VERB", "niruverb")?;
    let delay = bus(&mut p, "DELAY", "nirudelay")?;
    for k in 0..o.armed {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: format!("IN {}", k + 1),
                plugin: None,
                index: None,
            },
        )?;
        let id = last_id(&p);
        for f in [
            TrackField::Input(Input {
                audio: vec![(k % INPUTS) as u16],
                name: None,
            }),
            TrackField::Arm(true),
            TrackField::Monitor(Monitor::On),
        ] {
            op(&mut p, Op::SetTrack { id, field: f })?;
        }
        slot(&mut p, id, if k % 2 == 0 { "nirurig" } else { "nirustrip" })?;
        slot(&mut p, id, "nirustrip")?;
        send(&mut p, id, verb, -14.0)?;
    }
    for k in 0..o.tracks {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: format!("PLAY {}", k + 1),
                plugin: None,
                index: None,
            },
        )?;
        let id = last_id(&p);
        let (stem, _) = st[k % st.len()];
        for c in 0..clips {
            let clip = Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: c as f64 * clip_beats,
                name: String::new(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames,
                    takes: vec![AudioTake {
                        file: format!("media/{stem}.wav"),
                        src: 0,
                    }],
                    fade_in: 64,
                    fade_out: 64,
                    gain_db: -6.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
            };
            op(&mut p, Op::AddClip { track: id, clip })?;
        }
        slot(&mut p, id, "nirustrip")?;
        slot(&mut p, id, "nirucomp")?;
        if k % 4 == 3 {
            slot(&mut p, id, "nirutape")?;
        }
        let out = if stem == "drums" { drums } else { music };
        op(
            &mut p,
            Op::SetTrack {
                id,
                field: TrackField::Output(Some(out)),
            },
        )?;
        send(&mut p, id, verb, -18.0)?;
        if k % 3 == 0 {
            send(&mut p, id, delay, -20.0)?;
        }
    }
    Ok(p)
}

/// 1.15.1: a standard WaveNet NAM model (the published "Standard" size:
/// 16 and 8 channels, kernel 3, ten dilations per array, 13802
/// weights) with small random weights: what a real capture costs to
/// play, never its sound (no capture is shipped or downloaded).
pub fn standard_nam(seed: u32) -> String {
    let dil = "[1, 2, 4, 8, 16, 32, 64, 128, 256, 512]";
    let config = format!(
        r#"{{"layers": [
          {{"input_size": 1, "condition_size": 1, "head_size": 8, "channels": 16, "kernel_size": 3,
            "dilations": {dil}, "activation": "Tanh", "gated": false, "head_bias": false}},
          {{"input_size": 16, "condition_size": 1, "head_size": 1, "channels": 8, "kernel_size": 3,
            "dilations": {dil}, "activation": "Tanh", "gated": false, "head_bias": true}}],
          "head": null, "head_scale": 0.02}}"#
    );
    let mut rng = Lcg(seed);
    let w: Vec<String> = (0..13802)
        .map(|_| format!("{:.6}", rng.next() * 0.06))
        .collect();
    format!(
        r#"{{"version": "0.5.4", "architecture": "WaveNet", "config": {config}, "weights": [{}], "sample_rate": 48000, "metadata": {{"name": "rtbench generated", "loudness": -20.0}}}}"#,
        w.join(", ")
    )
}

/// One drum hit (generated): a pitched, decaying sine with a noise
/// burst; `tone` 0 is a kick, higher is brighter and shorter.
fn hit(rate: u32, freq: f32, decay: f32, noise: f32, seed: u32) -> Vec<f32> {
    let sr = rate as f32;
    let n = (sr * 0.6) as usize;
    let mut rng = Lcg(seed);
    (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let s = (std::f32::consts::TAU * freq * (1.0 + 2.0 * (-t * 40.0).exp()) * t).sin();
            0.6 * (s * (1.0 - noise) + rng.next() * noise) * (-t * decay).exp()
        })
        .collect()
}

/// The NIRURIG state of a guitar like the owner's metal rig: a NAM pedal
/// (RELIC) into a NAM amp at 4x, a user IR, a boost in the loop and the
/// room reverb; the files are the generated ones in `media`.
fn rig_state(params: &str, strings: &[(&str, &Path)]) -> String {
    let mut s = String::from(
        "format = \"nirux-audio-state 1\"\nplugin = \"io.github.nirucon.nirurig\"\nversion = \"0.65.0\"\npreset = \"rtbench\"\nmodified = \"1\"\n",
    );
    for (k, v) in strings {
        s.push_str(&format!("string.{k} = \"{}\"\n", v.display()));
    }
    s.push_str("\n[params]\n");
    s.push_str(params);
    s
}

const RIG_GUITAR: &str =
    "p1_type = \"Relic (NAM pedal)\"\np1_on = 1\np1_a = 55\np1_b = 64\np1_c = 50\np1_d = 100\n\
l1_type = \"Torch (boost)\"\nl1_on = 1\nl1_a = 0\nl1_b = 38\nl1_c = 56\nl1_d = 46\n\
amp = \"NAM Capture\"\nquality = \"4x\"\ncab = \"User IR\"\ncab_low = 110\n\
rev_on = 1\nrev_space = \"Room\"\nrev_decay = 900\nrev_mix = 8\nroom = 10\noutput = 0\n";
const RIG_BASS: &str = "p1_type = \"Grave Fuzz (fuzz)\"\np1_on = 1\np1_a = 55\np1_b = 40\np1_c = 42\np1_d = 80\n\
amp = \"NAM Capture\"\nchannel = \"III\"\nquality = \"4x\"\ncab = \"Bass 1x15\"\ncab_low = 25\nrev_on = 0\nroom = 8\nwidth = 0\n";

/// 1.15.1: the rig scene (`--rig`), shaped like the owner's recording
/// project: GIT L and GIT R (audio clips) and BASS each through NIRURIG
/// with a NAM capture (two guitars: NAM pedal, NAM amp, IR; the bass: a
/// fuzz, a NAM amp, the bass cab), playing 8 s and resting 8 s, a GIT bus with NIRUVERB, eight drum
/// tracks playing NIRUSAMPLE (generated hits, a beat in sixteenths) into
/// a DRUMS bus with NIRUCOMP, and `armed` monitored guitar inputs through
/// the guitar rig. Generated media only.
pub fn rig_project(dir: &Path, o: &Opts, secs: f64) -> Result<Project, String> {
    let media = dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| e.to_string())?;
    let st = stems(o.rate);
    for (name, x) in &st {
        write_wav_f32(&media.join(format!("{name}.wav")), o.rate, &[x])?;
    }
    let amp = media.join("rig-amp.nam");
    let pedal = media.join("rig-pedal.nam");
    let bass_amp = media.join("rig-bass.nam");
    for (f, seed) in [(&amp, 11), (&pedal, 12), (&bass_amp, 13)] {
        std::fs::write(f, standard_nam(seed)).map_err(|e| e.to_string())?;
    }
    // A cabinet IR: 200 ms of decaying noise.
    let ir = media.join("rig-cab.wav");
    let mut rng = Lcg(21);
    let n = o.rate as usize / 5;
    let cab: Vec<f32> = (0..n)
        .map(|i| rng.next() * (-(i as f32) / (o.rate as f32 * 0.02)).exp())
        .collect();
    write_wav_f32(&ir, o.rate, &[&cab])?;
    let guitar = rig_state(
        RIG_GUITAR,
        &[("nam", &amp), ("p1_nam", &pedal), ("ir", &ir)],
    );
    let bass = rig_state(RIG_BASS, &[("nam", &bass_amp)]);
    let frames = (CLIP_SECS * o.rate as f64) as u64;
    let clip_beats = CLIP_SECS * BPM / 60.0;
    let clips = (secs / CLIP_SECS).ceil() as usize + 1;
    let mut p = Project::new("rtbench rig");
    let bus = |p: &mut Project, name: &str, fx: &str| -> Result<u32, String> {
        op(
            p,
            Op::AddTrack {
                kind: TrackKind::Bus,
                name: name.into(),
                plugin: None,
                index: None,
            },
        )?;
        let id = last_id(p);
        slot(p, id, fx)?;
        Ok(id)
    };
    let drums = bus(&mut p, "DRUMS", "nirucomp")?;
    let gits = bus(&mut p, "GIT", "niruverb")?;
    let set_state = |p: &mut Project, id: u32, k: usize, state: &str| {
        if let Some(t) = p.tracks.iter_mut().find(|t| t.id == id) {
            if let Some(s) = std::sync::Arc::make_mut(t).fx.get_mut(k) {
                s.state = state.to_string();
            }
        }
    };
    for k in 0..o.armed {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: format!("IN {}", k + 1),
                plugin: None,
                index: None,
            },
        )?;
        let id = last_id(&p);
        for f in [
            TrackField::Input(Input {
                audio: vec![(k % INPUTS) as u16],
                name: None,
            }),
            TrackField::Arm(true),
            TrackField::Monitor(Monitor::On),
            TrackField::Output(Some(gits)),
        ] {
            op(&mut p, Op::SetTrack { id, field: f })?;
        }
        slot(&mut p, id, "nirurig")?;
        set_state(&mut p, id, 0, &guitar);
    }
    // GIT L, GIT R and BASS: clips through the rig.
    for (name, stem, state, out) in [
        ("GIT L", "chords", &guitar, Some(gits)),
        ("GIT R", "chords", &guitar, Some(gits)),
        ("BASS", "bass", &bass, None),
    ] {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.into(),
                plugin: None,
                index: None,
            },
        )?;
        let id = last_id(&p);
        // Every other clip: the guitars and the bass rest for 8 s (a song
        // part with drums alone), as in a real song; their rigs fall
        // asleep there and are checked now and then.
        for c in (0..clips).step_by(2) {
            let clip = Clip {
                color: None,
                comp: Vec::new(),
                x: Default::default(),
                id: 0,
                start: c as f64 * clip_beats,
                name: String::new(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames,
                    takes: vec![AudioTake {
                        file: format!("media/{stem}.wav"),
                        src: 0,
                    }],
                    fade_in: 64,
                    fade_out: 64,
                    gain_db: 0.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
            };
            op(&mut p, Op::AddClip { track: id, clip })?;
        }
        slot(&mut p, id, "nirurig")?;
        set_state(&mut p, id, 0, state);
        if out.is_some() {
            op(
                &mut p,
                Op::SetTrack {
                    id,
                    field: TrackField::Output(out),
                },
            )?;
        }
    }
    // Eight drum tracks: NIRUSAMPLE on a generated hit, a beat each.
    let kit: [(&str, f32, f32, f32, &[usize]); 8] = [
        ("KICK", 55.0, 9.0, 0.05, &[0, 6, 8, 10]),
        ("SNARE", 190.0, 18.0, 0.6, &[4, 12]),
        ("HIHAT", 900.0, 60.0, 0.95, &[0, 2, 4, 6, 8, 10, 12, 14]),
        ("TOM 1", 140.0, 14.0, 0.15, &[13]),
        ("TOM 2", 100.0, 12.0, 0.15, &[14]),
        ("CRASH", 600.0, 4.0, 0.9, &[0]),
        ("RIDE", 700.0, 8.0, 0.85, &[1, 3, 5, 7, 9, 11, 13, 15]),
        ("PERC", 320.0, 25.0, 0.4, &[3, 11]),
    ];
    let bars = (secs * BPM / 60.0 / 4.0).ceil() as usize + 1;
    for (k, (name, freq, decay, noise, steps)) in kit.iter().enumerate() {
        let f = media.join(format!("hit-{k}.wav"));
        write_wav_f32(
            &f,
            o.rate,
            &[&hit(o.rate, *freq, *decay, *noise, 31 + k as u32)],
        )?;
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: (*name).into(),
                plugin: Some("nirusample".into()),
                index: None,
            },
        )?;
        let id = last_id(&p);
        if let Some(t) = p.tracks.iter_mut().find(|t| t.id == id) {
            if let Some(s) = std::sync::Arc::make_mut(t).instrument.as_mut() {
                s.state = format!(
                    "format = \"nirux-audio-state 1\"\nplugin = \"io.github.nirucon.nirusample\"\nversion = \"0.65.0\"\npreset = \"rtbench\"\nmodified = \"1\"\nstring.sample = \"{}\"\n\n[params]\nmode = \"Classic\"\nroot = \"C4\"\n",
                    f.display()
                );
            }
        }
        let mut notes = Vec::new();
        for b in 0..bars {
            for s in steps.iter() {
                notes.push(Note(b as f64 * 4.0 + *s as f64 * 0.25, 0.2, 60, 100, 0));
            }
        }
        let clip = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start: 0.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len: bars as f64 * 4.0,
                takes: vec![MidiTake {
                    notes,
                    cc: Vec::new(),
                }],
                looped: None,
            },
        };
        op(&mut p, Op::AddClip { track: id, clip })?;
        op(
            &mut p,
            Op::SetTrack {
                id,
                field: TrackField::Output(Some(drums)),
            },
        )?;
    }
    Ok(p)
}

fn slot(p: &mut Project, track: u32, plugin: &str) -> Result<(), String> {
    op(
        p,
        Op::AddSlot {
            track,
            plugin: plugin.into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    )
}

fn send(p: &mut Project, track: u32, to: u32, level_db: f32) -> Result<(), String> {
    op(
        p,
        Op::AddSend {
            track,
            to,
            level_db,
            pre: false,
        },
    )
}

/// One thread's counters from /proc.
#[derive(Clone, Debug, Default)]
struct Task {
    name: String,
    run_ns: u64,
    switches: u64,
    minflt: u64,
    majflt: u64,
}

fn tasks() -> Vec<(u32, Task)> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc/self/task") else {
        return v;
    };
    for e in rd.flatten() {
        let Some(tid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let base = e.path();
        let mut t = Task::default();
        if let Ok(s) = std::fs::read_to_string(base.join("schedstat")) {
            t.run_ns = s
                .split_whitespace()
                .next()
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
        }
        if let Ok(s) = std::fs::read_to_string(base.join("status")) {
            for l in s.lines() {
                if let Some(v) = l.strip_prefix("Name:") {
                    t.name = v.trim().to_string();
                } else if let Some(v) = l
                    .strip_prefix("voluntary_ctxt_switches:")
                    .or_else(|| l.strip_prefix("nonvoluntary_ctxt_switches:"))
                {
                    t.switches += v.trim().parse::<u64>().unwrap_or(0);
                }
            }
        }
        if let Ok(s) = std::fs::read_to_string(base.join("stat")) {
            // Fields after the ")" of the name: 3 state ... 10 minflt,
            // 12 majflt (1-based in proc(5)).
            if let Some(rest) = s.rsplit_once(')').map(|x| x.1) {
                let f: Vec<&str> = rest.split_whitespace().collect();
                t.minflt = f.get(7).and_then(|x| x.parse().ok()).unwrap_or(0);
                t.majflt = f.get(9).and_then(|x| x.parse().ok()).unwrap_or(0);
            }
        }
        v.push((tid, t));
    }
    v
}

/// The group a thread's name belongs to.
fn group(name: &str) -> String {
    if name.starts_with("nirudaw-dsp") {
        "dsp workers".into()
    } else if name == "rtbench-audio" {
        "audio thread".into()
    } else if name.starts_with("nirudaw-rec") {
        "recorders".into()
    } else if name.starts_with("nirudaw-ah") {
        "ahead render".into()
    } else if name.starts_with("nirudaw-prefet") {
        "prefetch".into()
    } else if name == "rtbench-load" {
        "load".into()
    } else if name.starts_with("nirudaw") || name.starts_with("rtbench") {
        "engine main".into()
    } else {
        "plugins and other".into()
    }
}

/// The difference of two task snapshots over `secs`, by group.
fn costs(a: &[(u32, Task)], b: &[(u32, Task)], secs: f64) -> (Vec<Threads>, f64, f64) {
    let mut out: Vec<Threads> = Vec::new();
    let (mut cpu, mut sw) = (0.0, 0.0);
    for (tid, tb) in b {
        let ta = a
            .iter()
            .find(|(t, _)| t == tid)
            .map(|x| x.1.clone())
            .unwrap_or_default();
        let g = group(&tb.name);
        let c = tb.run_ns.saturating_sub(ta.run_ns) as f64 / (secs * 1e9) * 100.0;
        let s = tb.switches.saturating_sub(ta.switches) as f64 / secs;
        if g != "load" {
            cpu += c;
            sw += s;
        }
        match out.iter_mut().find(|t| t.name == g) {
            Some(t) => {
                t.threads += 1;
                t.cpu += c;
                t.switches += s;
            }
            None => out.push(Threads {
                name: g,
                threads: 1,
                cpu: c,
                switches: s,
            }),
        }
    }
    for t in &mut out {
        t.cpu = (t.cpu * 10.0).round() / 10.0;
        t.switches = t.switches.round();
    }
    out.sort_by(|x, y| y.cpu.total_cmp(&x.cpu));
    (out, (cpu * 10.0).round() / 10.0, sw.round())
}

/// What the driver thread shares with the control thread.
struct Drive {
    /// Blocks done.
    blocks: AtomicU64,
    stop: AtomicBool,
    /// The driver's thread id (for its page faults).
    tid: AtomicU64,
    /// Deadline misses so far.
    misses: AtomicU64,
    /// Got the real-time class it asked for.
    rt: AtomicBool,
}

/// Per-block data the built-in driver keeps (preallocated: the driver
/// never allocates while it runs).
struct Trace {
    wake_ns: Vec<u32>,
    /// 1.15.1: each block's time in the engine (ns), and each track's
    /// part of it (`ntr` values a block, from `Status::track_ns`).
    block_ns: Vec<u32>,
    parts: Vec<u32>,
    ntr: usize,
    /// 1.16.0: the song position at each block's start (frames).
    pos: Vec<i64>,
}

/// 1.15.1: what the slowest blocks spend their time on, against the
/// typical ones: the slowest 1 % of the blocks of a phase and the middle
/// tenth (p45 to p55), each track's mean share of the block (and the
/// engine's own time outside the tracks), and how far apart the slow
/// blocks come (the commonest gaps, in blocks: a cost that comes back
/// every N blocks shows as N).
#[derive(Clone, Debug, Default, Serialize)]
pub struct Spikes {
    pub slow_blocks: usize,
    /// Mean block time, share of the block: slowest 1 %, middle tenth.
    pub slow: f64,
    pub typical: f64,
    /// (track, slow %, typical %), the largest difference first.
    pub tracks: Vec<(String, f64, f64)>,
    /// The engine outside the tracks (mixing, meters, master).
    pub engine: (f64, f64),
    /// (gap in blocks, how often), commonest first.
    pub gaps: Vec<(usize, usize)>,
    /// 1.16.0 (`--rig`): where the slowest blocks and the blocks over the
    /// budget fall against the nearest start of the guitar and bass clips
    /// (blocks after it, negative before): (bin start, blocks), the bins
    /// of `FROM_START`.
    pub from_start: Vec<(i64, usize)>,
    pub over_from_start: Vec<(i64, usize)>,
    /// (blocks from a clip start, mean block %, max block %) for the
    /// blocks just before and after the clip starts of the phase.
    pub around_start: Vec<(i64, f64, f64)>,
}

/// How many of the blocks `set` start this far from the nearest multiple
/// of `period` frames (a clip start), in blocks: below -64, -64 to -17,
/// -16 to -1, 0, 1, 2 to 3, 4 to 7, 8 to 15, 16 to 63, 64 to 255, 256 or
/// more.
fn from_start(t: &Trace, set: &[usize], period: i64, frames: i64) -> Vec<(i64, usize)> {
    if period <= 0 || frames <= 0 {
        return Vec::new();
    }
    let mut v: Vec<(i64, usize)> = FROM_START.iter().map(|b| (*b, 0)).collect();
    for &i in set {
        let Some(&p) = t.pos.get(i) else { continue };
        let mut d = p.rem_euclid(period);
        if d > period / 2 {
            d -= period;
        }
        let d = d.div_euclid(frames);
        let k = FROM_START.iter().rposition(|b| d >= *b).unwrap_or(0);
        v[k].1 += 1;
    }
    v
}

/// The blocks from `AROUND.0` to `AROUND.1` around each clip start:
/// (offset, mean %, max %).
fn around_start(
    t: &Trace,
    a: usize,
    b: usize,
    period: i64,
    frames: i64,
    pct: &dyn Fn(f64) -> f64,
) -> Vec<(i64, f64, f64)> {
    if period <= 0 || frames <= 0 {
        return Vec::new();
    }
    let mut acc = vec![(0.0f64, 0.0f64, 0usize); (AROUND.1 - AROUND.0 + 1) as usize];
    for i in a..b.min(t.pos.len()) {
        let mut d = t.pos[i].rem_euclid(period);
        if d > period / 2 {
            d -= period;
        }
        let d = d.div_euclid(frames);
        if (AROUND.0..=AROUND.1).contains(&d) {
            let e = &mut acc[(d - AROUND.0) as usize];
            let v = t.block_ns[i] as f64;
            e.0 += v;
            e.1 = e.1.max(v);
            e.2 += 1;
        }
    }
    acc.iter()
        .enumerate()
        .filter(|(_, e)| e.2 > 0)
        .map(|(k, e)| (k as i64 + AROUND.0, pct(e.0 / e.2 as f64), pct(e.1)))
        .collect()
}

const AROUND: (i64, i64) = (-20, 10);

/// The bins of `from_start` (each from its value to the next).
const FROM_START: [i64; 11] = [i64::MIN, -64, -16, 0, 1, 2, 4, 8, 16, 64, 256];

#[allow(clippy::too_many_arguments)]
fn spikes(
    t: &Trace,
    a: usize,
    b: usize,
    budget_ns: f64,
    names: &[String],
    period: i64,
    frames: i64,
) -> Spikes {
    let b = b.min(t.block_ns.len());
    if a >= b || t.ntr == 0 {
        return Spikes::default();
    }
    let mut idx: Vec<usize> = (a..b).collect();
    idx.sort_by_key(|i| t.block_ns[*i]);
    let n = idx.len();
    let slow: Vec<usize> = idx[n - (n / 100).max(1)..].to_vec();
    let typical: Vec<usize> = idx[n * 45 / 100..(n * 55 / 100).max(n * 45 / 100 + 1)].to_vec();
    let pct = |v: f64| (v / budget_ns * 1000.0).round() / 10.0;
    let mean = |set: &[usize], f: &dyn Fn(usize) -> f64| {
        set.iter().map(|i| f(*i)).sum::<f64>() / set.len() as f64
    };
    let part = |i: usize, k: usize| t.parts[i * t.ntr + k] as f64;
    let mut tracks: Vec<(String, f64, f64)> = (0..t.ntr.min(names.len()))
        .map(|k| {
            (
                names[k].clone(),
                pct(mean(&slow, &|i| part(i, k))),
                pct(mean(&typical, &|i| part(i, k))),
            )
        })
        .collect();
    tracks.sort_by(|x, y| (y.1 - y.2).total_cmp(&(x.1 - x.2)));
    tracks.truncate(6);
    let outside = |i: usize| {
        let sum: f64 = (0..t.ntr).map(|k| part(i, k)).sum();
        (t.block_ns[i] as f64 - sum).max(0.0)
    };
    let mut sorted = slow.clone();
    sorted.sort_unstable();
    let mut gaps: std::collections::BTreeMap<usize, usize> = Default::default();
    for w in sorted.windows(2) {
        *gaps.entry(w[1] - w[0]).or_default() += 1;
    }
    let mut gaps: Vec<(usize, usize)> = gaps.into_iter().collect();
    gaps.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
    gaps.truncate(5);
    let over: Vec<usize> = (a..b)
        .filter(|i| t.block_ns[*i] as f64 > budget_ns)
        .collect();
    Spikes {
        from_start: from_start(t, &slow, period, frames),
        over_from_start: from_start(t, &over, period, frames),
        around_start: around_start(t, a, b, period, frames, &pct),
        slow_blocks: slow.len(),
        slow: pct(mean(&slow, &|i| t.block_ns[i] as f64)),
        typical: pct(mean(&typical, &|i| t.block_ns[i] as f64)),
        tracks,
        engine: (pct(mean(&slow, &outside)), pct(mean(&typical, &outside))),
        gaps,
    }
}

/// SCHED_FIFO at `prio` for this thread, the way PipeWire's module-rt
/// and rtkit do it: `sched_setscheduler` on the thread with
/// `SCHED_RESET_ON_FORK` (1.15.1: so the engine sees what it sees under
/// PipeWire; through `pthread_setschedparam` glibc kept a copy that hid
/// the 1.15.0 bug).
fn set_fifo(prio: i32) -> bool {
    if prio <= 0 {
        return false;
    }
    let p = libc::sched_param {
        sched_priority: prio,
    };
    // SAFETY: plain call on this thread (pid 0).
    unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &p) == 0 }
}

/// The built-in driver: wakes every block at absolute times, as a sound
/// server's driver does, and runs the audio path.
fn driver(
    mut rt: Rt,
    o: Opts,
    d: Arc<Drive>,
    total: u64,
    status: Arc<Status>,
    ntr: usize,
) -> (Rt, Trace) {
    d.rt.store(set_fifo(o.prio), Ordering::SeqCst);
    // SAFETY: gettid has no preconditions.
    d.tid
        .store(unsafe { libc::gettid() } as u64, Ordering::SeqCst);
    let n = o.frames;
    let period = (n as f64 * 1e9 / o.rate as f64) as u64;
    // The input: the stems, one per channel, read round.
    let st = stems(o.rate);
    let ins: Vec<Vec<f32>> = (0..INPUTS).map(|c| st[c % st.len()].1.clone()).collect();
    let len = ins[0].len();
    let mut outs: Vec<Vec<f32>> = (0..4).map(|_| vec![0.0; n]).collect();
    let mut aux: niruio::multi::Aux = Default::default();
    let mut hw: niruio::multi::Hw = Default::default();
    let mut trace = Trace {
        wake_ns: Vec::with_capacity(total as usize + 16),
        block_ns: Vec::with_capacity(total as usize + 16),
        parts: Vec::with_capacity((total as usize + 16) * ntr),
        ntr,
        pos: Vec::with_capacity(total as usize + 16),
    };
    let mut last = vec![0u64; ntr];
    let mut at = 0usize;
    let mut next = mono_ns() + period;
    while !d.stop.load(Ordering::Relaxed) {
        sleep_until(next);
        let woke = mono_ns();
        if at + n > len {
            at = 0;
        }
        let slices: [&[f32]; INPUTS] = std::array::from_fn(|c| &ins[c][at..at + n]);
        let pos0 = status.pos.load(Ordering::Relaxed);
        at += n;
        let [a, b, c, e] = &mut outs[..] else {
            unreachable!()
        };
        rt.process_io(&slices, [a, b, c, e], &mut aux, &mut hw);
        let end = mono_ns();
        if trace.wake_ns.len() < trace.wake_ns.capacity() {
            trace
                .wake_ns
                .push(woke.saturating_sub(next).min(u32::MAX as u64) as u32);
            trace
                .block_ns
                .push(end.saturating_sub(woke).min(u32::MAX as u64) as u32);
            trace.pos.push(pos0);
            for (k, l) in last.iter_mut().enumerate() {
                let v = status.track_ns[k].load(Ordering::Relaxed);
                // A phase starts the counts at 0 again.
                trace
                    .parts
                    .push(v.saturating_sub(*l).min(u32::MAX as u64) as u32);
                *l = v;
            }
        }
        // The block must be ready by the next wakeup; a late one is an
        // xrun: start again from now, as a server does.
        if end > next + period {
            d.misses.fetch_add(1, Ordering::Relaxed);
            next = end + period;
        } else {
            next += period;
        }
        d.blocks.fetch_add(1, Ordering::Release);
    }
    (rt, trace)
}

fn sleep_until(ns: u64) {
    let ts = libc::timespec {
        tv_sec: (ns / 1_000_000_000) as libc::time_t,
        tv_nsec: (ns % 1_000_000_000) as libc::c_long,
    };
    // SAFETY: a valid timespec; EINTR just wakes early.
    unsafe {
        libc::clock_nanosleep(
            libc::CLOCK_MONOTONIC,
            libc::TIMER_ABSTIME,
            &ts,
            std::ptr::null_mut(),
        )
    };
}

/// The JACK client: the same audio path, the device's block.
struct JackSource {
    rt: Rt,
    d: Arc<Drive>,
    seen: bool,
}

impl niruio::multi::MultiSource for JackSource {
    fn render(&mut self, inputs: &[&[f32]], outputs: [&mut [f32]; 4]) {
        if !self.seen {
            self.seen = true;
            // SAFETY: gettid has no preconditions.
            self.d
                .tid
                .store(unsafe { libc::gettid() } as u64, Ordering::SeqCst);
        }
        self.d.blocks.fetch_add(1, Ordering::Release);
        let mut aux: niruio::multi::Aux = Default::default();
        let mut hw: niruio::multi::Hw = Default::default();
        let [a, b, c, e] = outputs;
        self.rt.process_io(
            inputs,
            [&mut *a, &mut *b, &mut *c, &mut *e],
            &mut aux,
            &mut hw,
        );
        // 1.17: silent, a benchmark never plays through the speakers.
        for o in [a, b, c, e] {
            o.fill(0.0);
        }
    }
}

/// Busy threads in the normal class: each streams through 16 MB (cache
/// and memory pressure, like `stress-ng --vm`), until `stop`.
fn load_threads(n: usize, stop: &Arc<AtomicBool>) -> Vec<std::thread::JoinHandle<()>> {
    (0..n)
        .filter_map(|k| {
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("rtbench-load".into())
                .spawn(move || {
                    let mut buf = vec![k as u64; 2 << 20];
                    let mut x = 1u64;
                    while !stop.load(Ordering::Relaxed) {
                        for v in buf.iter_mut().step_by(8) {
                            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(*v);
                            *v = x;
                        }
                    }
                    std::hint::black_box(&buf);
                })
                .ok()
        })
        .collect()
}

fn mem() -> (f64, f64, f64) {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = |k: &str| {
        s.lines()
            .find_map(|l| l.strip_prefix(k))
            .and_then(|v| v.split_whitespace().next())
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            / 1024.0
    };
    let r = |x: f64| (x * 10.0).round() / 10.0;
    (r(kb("VmRSS:")), r(kb("RssAnon:")), r(kb("VmHWM:")))
}

fn blocks(st: &Status, before: &[u32], budget_ns: f64) -> Blocks {
    let h = st.cb.since(before);
    let count: u64 = h.iter().map(|&c| c as u64).sum();
    let over: u64 = h
        .iter()
        .enumerate()
        .filter(|(k, _)| *k >= super::rt::CB_STEPS)
        .map(|(_, &c)| c as u64)
        .sum();
    let r = |x: f64| (x * 1000.0).round() / 1000.0;
    Blocks {
        count,
        p50: r(cb_quantile(&h, 0.5)),
        p99: r(cb_quantile(&h, 0.99)),
        p999: r(cb_quantile(&h, 0.999)),
        max: r(st.cb.take_max() as f64 / budget_ns),
        over,
        mean: r(hist_mean(&h)),
    }
}

/// The weighted mean of a histogram (bin centres), share of the block.
fn hist_mean(h: &[u32]) -> f64 {
    let n: u64 = h.iter().map(|&c| c as u64).sum();
    if n == 0 {
        return 0.0;
    }
    h.iter()
        .enumerate()
        .map(|(k, &c)| (k as f64 + 0.5) / super::rt::CB_STEPS as f64 * c as f64)
        .sum::<f64>()
        / n as f64
}

fn pct_u32(v: &[u32], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_unstable();
    s[((s.len() - 1) as f64 * q).round() as usize] as f64
}

/// Run the benchmark in a temporary folder (removed after).
pub fn run(o: &Opts) -> Result<Report, String> {
    let dir = std::env::temp_dir().join(format!("nirudaw-rtbench-{}", std::process::id()));
    run_at(o, &dir)
}

/// Run the benchmark in `dir` (made, and removed after).
pub fn run_at(o: &Opts, dir: &Path) -> Result<Report, String> {
    let _ = std::fs::remove_dir_all(dir);
    let r = run_in(o, dir);
    let _ = std::fs::remove_dir_all(dir);
    r
}

fn run_in(o: &Opts, dir: &Path) -> Result<Report, String> {
    let t0 = Instant::now();
    let total_secs = o.warm + o.secs + o.idle + 1.0;
    let p = if o.rig {
        rig_project(dir, o, total_secs)?
    } else {
        project(dir, o, total_secs)?
    };
    let generate_secs = t0.elapsed().as_secs_f64();
    let rate = o.rate as f32;
    let (mut host, mut rt) = pair(rate, None);
    let workers = o.workers.unwrap_or_else(crate::engine::pool::auto_workers);
    rt.set_pool(crate::engine::pool::Pool::new(workers, 9), false);
    let nworkers = rt.workers();
    // 1.18 antic
    rt.set_ahead(
        o.ahead_ms
            .and_then(|ms| crate::engine::ahead::Config::from(true, Some(ms), None)),
        true,
    );
    let t1 = Instant::now();
    host.sync(&p, dir);
    let load_secs = t1.elapsed().as_secs_f64();
    let plugins = host.slots.len();
    let mut wake = crate::cpuwake::CpuWake::default();
    wake.set(Some(o.cpu_wake).filter(|us| *us > 0));
    let cpu_wake = match wake.state {
        crate::cpuwake::Wake::Held(us) => format!("{us} us"),
        crate::cpuwake::Wake::Denied => "not allowed".into(),
        crate::cpuwake::Wake::Off => "off".into(),
    };
    let stop_load = Arc::new(AtomicBool::new(false));
    let loaders = load_threads(o.load, &stop_load);
    let st = host.status.clone();
    st.fx_time.store(o.plugin_times, Ordering::Relaxed);
    let budget = o.frames as f64 * 1e9 / o.rate as f64;
    let d = Arc::new(Drive {
        blocks: AtomicU64::new(0),
        stop: AtomicBool::new(false),
        tid: AtomicU64::new(0),
        misses: AtomicU64::new(0),
        rt: AtomicBool::new(false),
    });
    let total_blocks = (total_secs * o.rate as f64 / o.frames as f64) as u64 + 64;
    // Start the device.
    enum Dev {
        Own(std::thread::JoinHandle<(Rt, Trace)>),
        Jack(Box<niruio::multi::MultiOutput>),
    }
    let dev = if o.jack {
        let mo = niruio::multi::MultiOptions {
            rate: o.rate,
            client_name: "nirudaw-rtbench".into(),
            backend: niruio::audio::Backend::Jack,
            buffer_frames: Some(o.frames as u32),
            jack_lib: std::env::var("NIRUDAW_LIBJACK").ok(),
            ..Default::default()
        };
        let src = JackSource {
            rt,
            d: d.clone(),
            seen: false,
        };
        Dev::Jack(Box::new(niruio::multi::MultiOutput::open(
            &mo,
            Box::new(src),
        )?))
    } else {
        let (oc, dc) = (o.clone(), d.clone());
        let (sc, ntr) = (host.status.clone(), p.tracks.len().min(st.track_ns.len()));
        Dev::Own(
            std::thread::Builder::new()
                .name("rtbench-audio".into())
                .spawn(move || driver(rt, oc, dc, total_blocks, sc, ntr))
                .map_err(|e| e.to_string())?,
        )
    };
    let driver_name = match &dev {
        Dev::Own(_) => format!("built-in driver, SCHED_FIFO {}", o.prio),
        Dev::Jack(m) => format!("{} {}", m.backend_name(), m.device()),
    };
    let frames = match &dev {
        Dev::Jack(m) => m.buffer_frames() as usize,
        Dev::Own(_) => o.frames,
    };
    let budget = if o.jack {
        frames as f64 * 1e9 / o.rate as f64
    } else {
        budget
    };
    let xruns = |dev: &Dev| match dev {
        Dev::Jack(m) => m.xruns(),
        Dev::Own(_) => d.misses.load(Ordering::Relaxed),
    };
    let wait = |host: &mut Host, secs: f64| {
        let until = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < until {
            host.collect();
            while host.events.pop().is_some() {}
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    host.send(Cmd::Play);
    // Recording: one writer per armed track.
    let mut writers = Vec::new();
    if o.record && o.armed > 0 {
        let mut inputs = Vec::new();
        for (k, t) in p.tracks.iter().filter(|t| t.arm).enumerate() {
            let (w, tap) =
                StreamWriter::create(&dir.join(format!("media/rec-{k}.wav")), 1, o.rate, 10.0)?;
            writers.push(w);
            inputs.push((t.id, tap));
        }
        host.send(Cmd::Record(
            Box::new(RecordSet {
                inputs,
                outputs: vec![],
                master: None,
                start: 0,
                frames: 0,
                punch: None,
                punch_h: 0,
                fly: true,
                count: false,
                x: Default::default(),
            }),
            false,
        ));
    }
    wait(&mut host, o.warm);
    // Playing.
    let audio_tid = d.tid.load(Ordering::SeqCst) as u32;
    let phase = |host: &mut Host, secs: f64, dev: &Dev| -> (Phase, (usize, usize)) {
        for a in st.track_ns.iter().chain(st.slot_ns.iter()) {
            a.store(0, Ordering::Relaxed);
        }
        let h0 = st.cb.snapshot();
        st.cb.take_max();
        let x0 = xruns(dev);
        let p0 = st.prewakes.load(Ordering::Relaxed);
        let (pr0, sl0) = (
            st.dsp_probes.load(Ordering::Relaxed),
            st.dsp_stalls.load(Ordering::Relaxed),
        );
        let solo0: [u64; 6] = std::array::from_fn(|k| st.dsp_solo[k].load(Ordering::Relaxed));
        let ah = |s: &Status| {
            [
                s.ahead_inline.load(Ordering::Relaxed),
                s.ahead_underruns.load(Ordering::Relaxed),
                s.ahead_resyncs.load(Ordering::Relaxed),
                s.ahead_primes.load(Ordering::Relaxed),
                s.ahead_holds.load(Ordering::Relaxed),
                s.ahead_work_ns.load(Ordering::Relaxed),
            ]
        };
        let a0 = ah(&st);
        st.ahead_low.store(u64::MAX, Ordering::Relaxed);
        let w0 = d.blocks.load(Ordering::Relaxed) as usize;
        let ta = tasks();
        let t = Instant::now();
        wait(host, secs);
        let el = t.elapsed().as_secs_f64();
        let tb = tasks();
        let (threads, cpu, sw) = costs(&ta, &tb, el);
        let fault = |v: &[(u32, Task)]| {
            v.iter()
                .find(|(t, _)| *t == audio_tid)
                .map(|x| [x.1.minflt, x.1.majflt])
                .unwrap_or_default()
        };
        let (fa, fb) = (fault(&ta), fault(&tb));
        let ph = Phase {
            secs: (el * 10.0).round() / 10.0,
            blocks: blocks(&st, &h0, budget),
            wake_us: [0.0; 3],
            misses: xruns(dev) - x0,
            process_cpu: cpu,
            process_switches: sw,
            threads,
            audio_faults: [fb[0].saturating_sub(fa[0]), fb[1].saturating_sub(fa[1])],
            spikes: Spikes::default(),
            prewakes: st.prewakes.load(Ordering::Relaxed) - p0,
            probes: st.dsp_probes.load(Ordering::Relaxed) - pr0,
            stalls: st.dsp_stalls.load(Ordering::Relaxed) - sl0,
            solo: std::array::from_fn(|k| st.dsp_solo[k].load(Ordering::Relaxed) - solo0[k]),
            ahead: {
                let a1 = ah(&st);
                let low = st.ahead_low.load(Ordering::Relaxed);
                AheadPhase {
                    on: o.ahead_ms.is_some(),
                    tracks: st.ahead_tracks.load(Ordering::Relaxed),
                    inline_fallbacks: a1[0] - a0[0],
                    underruns: a1[1] - a0[1],
                    resyncs: a1[2] - a0[2],
                    primes: a1[3] - a0[3],
                    holds: a1[4] - a0[4],
                    low_ms: if low == u64::MAX {
                        -1.0
                    } else {
                        (low as f64 / o.rate as f64 * 10000.0).round() / 10.0
                    },
                    cpu: ((a1[5] - a0[5]) as f64 / (el * 1e9) * 1000.0).round() / 10.0,
                }
            },
        };
        (ph, (w0, d.blocks.load(Ordering::Relaxed) as usize))
    };
    let (mut playing, w_play) = phase(&mut host, o.secs, &dev);
    // The heaviest tracks and plugins of the playing phase.
    let ns = playing.secs * 1e9;
    let mut heavy: Vec<(String, f64)> = p
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let v = st
                .track_ns
                .get(i)
                .map(|a| a.load(Ordering::Relaxed))
                .unwrap_or(0);
            (t.name.clone(), (v as f64 / ns * 1000.0).round() / 10.0)
        })
        .collect();
    let (mut ahead_able, mut live_tracks) = (0.0, 0.0);
    for (t, (_, v)) in p.tracks.iter().zip(heavy.iter()) {
        if t.kind != TrackKind::Bus && !t.arm && t.monitor != Monitor::On {
            ahead_able += v;
        } else {
            live_tracks += v;
        }
    }
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    let (ahead_able, live_tracks) = (r1(ahead_able), r1(live_tracks));
    heavy.sort_by(|a, b| b.1.total_cmp(&a.1));
    heavy.truncate(6);
    let mut per: Vec<(String, usize, f64, f64)> = Vec::new();
    for info in host.slots.values() {
        let v = st
            .slot_ns
            .get(info.idx)
            .map(|a| a.load(Ordering::Relaxed))
            .unwrap_or(0) as f64
            / ns
            * 100.0;
        match per.iter_mut().find(|x| x.0 == info.entry.name) {
            Some(x) => {
                x.1 += 1;
                x.2 += v;
            }
            None => per.push((info.entry.name.to_string(), 1, v, 0.0)),
        }
    }
    for x in &mut per {
        x.3 = (x.2 / x.1 as f64 * 100.0).round() / 100.0;
        x.2 = (x.2 * 10.0).round() / 10.0;
    }
    per.sort_by(|a, b| b.2.total_cmp(&a.2));
    // Stop (and the recording), then measure at rest.
    if !writers.is_empty() {
        host.send(Cmd::StopRecord);
    }
    host.send(Cmd::Stop);
    wait(&mut host, 1.0);
    let (mut stopped, w_stop) = phase(&mut host, o.idle, &dev);
    let sns = stopped.secs * 1e9;
    let mut stopped_tracks: Vec<(String, f64)> = p
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let v = st
                .track_ns
                .get(i)
                .map(|a| a.load(Ordering::Relaxed))
                .unwrap_or(0);
            (t.name.clone(), (v as f64 / sns * 1000.0).round() / 10.0)
        })
        .filter(|x| x.1 > 0.0)
        .collect();
    stopped_tracks.sort_by(|a, b| b.1.total_cmp(&a.1));
    stopped_tracks.truncate(8);
    let audio_prio = st.audio_prio.load(Ordering::Relaxed).max(0);
    let worker_prio = st.worker_prio.load(Ordering::Relaxed);
    // Stop the device.
    let trace = match dev {
        Dev::Own(h) => {
            d.stop.store(true, Ordering::SeqCst);
            let (rt, trace) = h
                .join()
                .map_err(|_| "the driver thread panicked".to_string())?;
            drop(rt);
            Some(trace)
        }
        Dev::Jack(m) => {
            drop(m);
            None
        }
    };
    stop_load.store(true, Ordering::SeqCst);
    for l in loaders {
        let _ = l.join();
    }
    let names: Vec<String> = p.tracks.iter().map(|t| t.name.clone()).collect();
    // The guitar and bass clips start every other clip (`rig_project`).
    let period = if o.rig {
        (2.0 * CLIP_SECS * o.rate as f64) as i64
    } else {
        0
    };
    if let Some(t) = trace {
        for (ph, (a, b)) in [(&mut playing, w_play), (&mut stopped, w_stop)] {
            let s = &t.wake_ns[a.min(t.wake_ns.len())..b.min(t.wake_ns.len())];
            let us = |q: f64| (pct_u32(s, q) / 100.0).round() / 10.0;
            ph.wake_us = [us(0.5), us(0.99), us(1.0)];
            // The first block of a phase holds the counts of the one before.
            ph.spikes = spikes(&t, a + 1, b, budget, &names, period, frames as i64);
        }
    }
    drop(wake);
    let mut recorded = 0u64;
    for w in writers {
        recorded = recorded.max(w.finish()?);
    }
    let (rss, anon, peak) = mem();
    Ok(Report {
        version: env!("CARGO_PKG_VERSION").into(),
        cpu: crate::engine::topo::machine().plan(None).summary(),
        driver: driver_name,
        frames,
        rate: o.rate,
        budget_us: (budget / 100.0).round() / 10.0,
        tracks: p.tracks.len(),
        plugins,
        workers: nworkers,
        load_threads: o.load,
        cpu_wake,
        audio_prio,
        worker_prio,
        generate_secs: (generate_secs * 100.0).round() / 100.0,
        load_secs: (load_secs * 100.0).round() / 100.0,
        playing,
        stopped,
        heavy_tracks: heavy,
        ahead_able,
        live_tracks,
        stopped_tracks,
        plugins_cpu: per,
        rss_mb: rss,
        anon_mb: anon,
        peak_mb: peak,
        rec_dropped: st.rec_dropped.load(Ordering::Relaxed),
        recorded_secs: (recorded as f64 / o.rate as f64 * 10.0).round() / 10.0,
        rtprio_limit: crate::engine::pool::rtprio_limits().0,
        rtprio_hard_limit: crate::engine::pool::rtprio_limits().1,
    })
}

/// The report in words (a table per phase).
/// `from_start`'s bins as text ("0:3 1:0 2..3:1 ...").
fn bins(v: &[(i64, usize)]) -> String {
    let mut s = String::new();
    for (k, (b, c)) in v.iter().enumerate() {
        let next = v.get(k + 1).map(|x| x.0);
        let name = match (*b, next) {
            (i64::MIN, Some(n)) => format!("<{n}"),
            (b, Some(n)) if n == b + 1 => format!("{b}"),
            (b, Some(n)) => format!("{b}..{}", n - 1),
            (b, None) => format!(">={b}"),
        };
        s += &format!(" {name}:{c}");
    }
    s
}

/// 1.21 perf: the loud warning for a process whose real-time priority
/// limit (`RLIMIT_RTPRIO`, `ulimit -r`) is 0 (`soft`; `hard` for the fix),
/// None when real time is allowed. Such a run measures a machine that
/// cannot give the audio threads SCHED_FIFO (the workers never, the audio
/// thread only through rtkit): othala's Tailscale SSH logins have it, and
/// their numbers were far worse than the desktop's.
pub fn rtprio_warning(soft: Option<i32>, hard: Option<i32>) -> Option<String> {
    if soft != Some(0) {
        return None;
    }
    let fix = if hard == Some(0) {
        "sudo prlimit --pid $$ --rtprio=95 (the hard limit is 0 too)"
    } else {
        "prlimit --pid $$ --rtprio=95"
    };
    Some(format!(
        "WARNING: the real-time priority limit of this process is 0 (ulimit -r).\n\
         WARNING: the audio thread and the workers cannot run SCHED_FIFO (the audio thread only through rtkit),\n\
         WARNING: so these numbers are worse than the machine's and not comparable. A Tailscale SSH login has this limit.\n\
         WARNING: fix it in the shell that starts nirudaw: {fix}\n\
         WARNING: or run from a desktop login (PAM limits for the audio group, rtkit).\n"
    ))
}

/// 1.21 perf: whether a process named `comm` runs (a look through
/// `/proc`; `niruscreensaver` raised the worst blocks on studio).
pub fn process_running(comm: &str) -> bool {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return false;
    };
    dir.flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .bytes()
            .all(|b| b.is_ascii_digit())
            && std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim() == comm)
    })
}

/// 1.21 perf: the note when an animated screensaver runs beside a
/// measurement (studio mode keeps it off from NIRUWM 0.61).
pub fn screensaver_note() -> Option<String> {
    process_running("niruscreensaver").then(|| {
        "WARNING: NIRUSCREENSAVER is running: an animated screensaver raises the worst blocks (`niructl studio on` keeps it off from NIRUWM 0.61)\n".to_string()
    })
}

pub fn text(r: &Report) -> String {
    let mut s = String::new();
    let pc = |x: f64| format!("{:.1}%", x * 100.0);
    let warn = rtprio_warning(r.rtprio_limit, r.rtprio_hard_limit);
    if let Some(w) = &warn {
        s += w;
    }
    s += &format!(
        "NIRUDAW {} rtbench: {} frames at {} Hz ({:.0} us a block), {}\n",
        r.version, r.frames, r.rate, r.budget_us, r.driver
    );
    s += &format!("cpu: {}\n", r.cpu);
    s += &format!(
        "project: {} tracks, {} plugins; {} dsp workers; {} load threads\n",
        r.tracks, r.plugins, r.workers, r.load_threads
    );
    s += &format!(
        "real time: audio thread {}, workers {}\n",
        prio(r.audio_prio),
        if r.workers == 0 {
            "none".into()
        } else {
            prio(r.worker_prio)
        }
    );
    s += &format!("cpu wake limit: {}\n", r.cpu_wake);
    s += &format!(
        "load: media {:.2} s, project (compile, every plugin) {:.2} s\n",
        r.generate_secs, r.load_secs
    );
    for (name, ph) in [("PLAYING", &r.playing), ("STOPPED", &r.stopped)] {
        let b = &ph.blocks;
        s += &format!(
            "{name} {:.1} s, {} blocks: DSP mean {} p50 {} p99 {} p99.9 {} max {}; over {} ; misses {}\n",
            ph.secs,
            b.count,
            pc(b.mean),
            pc(b.p50),
            pc(b.p99),
            pc(b.p999),
            pc(b.max),
            b.over,
            ph.misses
        );
        s += &format!(
            "  wake late p50 {:.1} us p99 {:.1} us max {:.1} us; audio thread page faults {} minor {} major\n",
            ph.wake_us[0], ph.wake_us[1], ph.wake_us[2], ph.audio_faults[0], ph.audio_faults[1]
        );
        s += &format!(
            "  process {:.1}% of a core, {:.0} switches/s; {} tracks woken ahead of their sound; {} single-thread probes, {} worker stalls\n",
            ph.process_cpu, ph.process_switches, ph.prewakes, ph.probes, ph.stalls
        );
        let a = &ph.ahead;
        if a.on {
            s += &format!(
                "  anticipative: {} tracks ahead, renderer {:.1}% of a core, shallowest {:.1} ms; ahead_underruns {} inline_fallbacks {} resyncs {} primes {} hold blocks {}\n",
                a.tracks, a.cpu, a.low_ms, a.underruns, a.inline_fallbacks, a.resyncs, a.primes, a.holds
            );
        }
        for t in &ph.threads {
            s += &format!(
                "    {:<18} {:>2} threads {:>6.1}% {:>7.0}/s\n",
                t.name, t.threads, t.cpu, t.switches
            );
        }
        let sp = &ph.spikes;
        if sp.slow_blocks > 0 {
            s += &format!(
                "  slowest 1 % ({} blocks) {:.1}% against {:.1}% typical; engine outside the tracks {:.1}% against {:.1}%\n",
                sp.slow_blocks, sp.slow, sp.typical, sp.engine.0, sp.engine.1
            );
            s += "   tracks in them (slow/typical %):";
            for (n, a, b) in &sp.tracks {
                s += &format!(" {n} {a:.1}/{b:.1}");
            }
            s += "\n   gaps between them (blocks x times):";
            for (g, c) in &sp.gaps {
                s += &format!(" {g}x{c}");
            }
            s += "\n";
            if !sp.from_start.is_empty() || !sp.over_from_start.is_empty() {
                s += "   blocks from the nearest clip start (slowest 1 %):";
                s += &bins(&sp.from_start);
                s += "\n   blocks from the nearest clip start (over the budget):";
                s += &bins(&sp.over_from_start);
                s += "\n   around the clip starts (block: mean/max %):";
                for (k, m, x) in &sp.around_start {
                    s += &format!(" {k:+}:{m:.0}/{x:.0}");
                }
                s += "\n";
            }
        }
    }
    s += &format!(
        "tracks: {:.1}% of a core could be rendered ahead, {:.1}% must run live (armed, monitored, busses)\n",
        r.ahead_able, r.live_tracks
    );
    s += "heaviest tracks (% of a core):";
    for (n, v) in &r.heavy_tracks {
        s += &format!(" {n} {v:.1}");
    }
    s += "\nstopped, heaviest tracks (% of a core):";
    for (n, v) in &r.stopped_tracks {
        s += &format!(" {n} {v:.1}");
    }
    s += "\nplugins (instances, % of a core in all, each):\n";
    for (n, k, all, each) in &r.plugins_cpu {
        s += &format!("  {n:<16} {k:>3} {all:>6.1}% {each:>6.2}%\n");
    }
    s += &format!(
        "memory: {:.1} MB resident ({:.1} MB anonymous), peak {:.1} MB\n",
        r.rss_mb, r.anon_mb, r.peak_mb
    );
    s += &format!(
        "recorded {:.1} s per armed track, {} frames dropped\n",
        r.recorded_secs, r.rec_dropped
    );
    if let Some(w) = &warn {
        s += w;
        s += "results: INVALID (the real-time priority limit is 0)\n";
    }
    s
}

fn prio(p: i32) -> String {
    if p > 0 {
        format!("SCHED_FIFO {p}")
    } else {
        "normal class (not real time)".into()
    }
}

/// `nirudaw rtbench ...`.
pub fn cli(args: &[String]) -> i32 {
    const USAGE: &str = "rtbench [--frames N] [--rate HZ] [--secs S] [--warm S] [--idle S] [--tracks N] [--armed N] [--workers N|auto] [--prio N] [--load N] [--cpu-wake US] [--rig] [--no-record] [--jack] [--anticipative] [--ahead-ms MS] [--no-plugin-times] [--json]";
    let mut o = Opts::default();
    let mut json = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut num = || it.next().and_then(|v| v.trim().parse::<f64>().ok());
        let ok = match a.as_str() {
            "--frames" => num().map(|v| o.frames = (v as usize).clamp(16, 4096)),
            "--rate" => num().map(|v| o.rate = v as u32),
            "--secs" => num().map(|v| o.secs = v.max(1.0)),
            "--warm" => num().map(|v| o.warm = v.max(0.0)),
            "--idle" => num().map(|v| o.idle = v.max(1.0)),
            "--tracks" => num().map(|v| o.tracks = v as usize),
            "--armed" => num().map(|v| o.armed = (v as usize).min(32)),
            "--workers" => match it.next().map(String::as_str) {
                Some("auto") => {
                    o.workers = None;
                    Some(())
                }
                Some(v) => v.parse::<usize>().ok().map(|n| o.workers = Some(n)),
                None => None,
            },
            "--prio" => num().map(|v| o.prio = (v as i32).clamp(0, 99)),
            "--load" => num().map(|v| o.load = v as usize),
            "--cpu-wake" => num().map(|v| o.cpu_wake = v as u32),
            "--rig" => {
                o.rig = true;
                Some(())
            }
            // 1.18 antic
            "--anticipative" => {
                o.ahead_ms = Some(o.ahead_ms.unwrap_or(crate::engine::ahead::DEFAULT_MS));
                Some(())
            }
            "--ahead-ms" => num().map(|v| o.ahead_ms = Some(v as u32)),
            "--no-record" => {
                o.record = false;
                Some(())
            }
            // 1.19 cpu
            "--no-plugin-times" => {
                o.plugin_times = false;
                Some(())
            }
            "--jack" => {
                o.jack = true;
                Some(())
            }
            "--json" => {
                json = true;
                Some(())
            }
            _ => None,
        };
        if ok.is_none() {
            eprintln!("usage: nirudaw {USAGE}");
            return 2;
        }
    }
    // 1.21 perf: say it before the run, so it can be stopped at once.
    let (soft, hard) = crate::engine::pool::rtprio_limits();
    if let Some(w) = rtprio_warning(soft, hard) {
        eprint!("{w}");
    }
    if let Some(w) = screensaver_note() {
        eprint!("{w}");
    }
    match run(&o) {
        Ok(r) => {
            if json {
                match serde_json::to_string_pretty(&r) {
                    Ok(t) => println!("{t}"),
                    Err(e) => {
                        eprintln!("nirudaw rtbench: {e}");
                        return 1;
                    }
                }
            } else {
                print!("{}", text(&r));
            }
            0
        }
        Err(e) => {
            eprintln!("nirudaw rtbench: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bench_project_has_the_tracks_and_plugins_asked_for() {
        let dir = crate::engine::tests::tmp("rtbench-project");
        let o = Opts {
            tracks: 6,
            armed: 2,
            ..Opts::default()
        };
        let p = project(&dir, &o, 10.0).unwrap();
        assert_eq!(p.tracks.len(), 4 + 2 + 6);
        assert_eq!(p.tracks.iter().filter(|t| t.arm).count(), 2);
        let armed: Vec<_> = p.tracks.iter().filter(|t| t.arm).collect();
        assert_eq!(armed[1].input.audio, vec![1]);
        assert!(armed.iter().all(|t| t.monitor == Monitor::On));
        assert_eq!(armed[0].fx[0].plugin, "nirurig");
        // Every playback track covers the run with clips and has its
        // plugins, a bus and the VERB send.
        for t in p.tracks.iter().filter(|t| t.name.starts_with("PLAY")) {
            assert_eq!(t.clips.len(), 3);
            assert!(t.fx.len() >= 2 && t.output.is_some() && !t.sends.is_empty());
        }
        for s in ["drums", "bass", "chords", "voice"] {
            assert!(dir.join(format!("media/{s}.wav")).exists());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_stems_are_sound_and_never_clip() {
        for (name, x) in stems(48_000) {
            let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.1 && peak < 0.9, "{name} {peak}");
        }
    }

    #[test]
    fn a_short_run_reports_every_phase() {
        let base = crate::engine::tests::tmp("rtbench-run");
        let o = Opts {
            frames: 256,
            secs: 1.0,
            warm: 0.5,
            idle: 1.0,
            tracks: 4,
            armed: 1,
            workers: Some(1),
            prio: 0,
            ..Opts::default()
        };
        let r = run_at(&o, &base.join("run")).unwrap();
        assert!(r.playing.blocks.count > 100, "{r:?}");
        assert!(r.stopped.blocks.count > 100, "{r:?}");
        assert!(r.playing.blocks.p99 >= r.playing.blocks.p50);
        assert!(r.recorded_secs > 1.0, "{r:?}");
        assert!(r.plugins_cpu.iter().any(|x| x.0 == "NIRUSTRIP"), "{r:?}");
        assert!(text(&r).contains("PLAYING"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_zero_rtprio_limit_is_warned_about_loudly() {
        assert!(rtprio_warning(None, None).is_none());
        assert!(rtprio_warning(Some(95), Some(95)).is_none());
        let w = rtprio_warning(Some(0), Some(95)).unwrap();
        assert!(
            w.contains("prlimit --pid $$ --rtprio=95") && !w.contains("sudo"),
            "{w}"
        );
        let w = rtprio_warning(Some(0), Some(0)).unwrap();
        assert!(w.contains("sudo prlimit"), "{w}");
        assert!(w.lines().all(|l| l.starts_with("WARNING: ")), "{w}");
        let r = Report {
            rtprio_limit: Some(0),
            ..Report::default()
        };
        let t = text(&r);
        assert!(
            t.starts_with("WARNING: the real-time priority limit"),
            "{t}"
        );
        assert!(t.contains("results: INVALID"), "{t}");
        let ok = Report {
            rtprio_limit: Some(95),
            ..Report::default()
        };
        assert!(!text(&ok).contains("WARNING"));
        // This test's own process is found; a made-up name is not.
        let me = std::fs::read_to_string("/proc/self/comm").unwrap();
        assert!(process_running(me.trim()));
        assert!(!process_running("no-such-prog-x"));
    }

    // 1.18 antic
    #[test]
    fn a_short_anticipative_run_reports_its_counters() {
        let base = crate::engine::tests::tmp("rtbench-ahead");
        let o = Opts {
            frames: 256,
            secs: 1.5,
            warm: 0.5,
            idle: 1.0,
            tracks: 6,
            armed: 1,
            workers: Some(1),
            prio: 0,
            ahead_ms: Some(100),
            ..Opts::default()
        };
        let r = run_at(&o, &base.join("run")).unwrap();
        let a = &r.playing.ahead;
        assert!(a.on);
        assert!(a.tracks >= 6, "{a:?}");
        assert!(a.cpu > 0.0, "{a:?}");
        assert!(r.recorded_secs > 1.5, "{r:?}");
        assert!(text(&r).contains("ahead_underruns"));
        assert!(
            r.playing.threads.iter().any(|t| t.name == "ahead render"),
            "{r:?}"
        );
        let _ = std::fs::remove_dir_all(base);
    }
}
