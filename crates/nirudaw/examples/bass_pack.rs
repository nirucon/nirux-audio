//! The NIRUBASS listening pack (development only): the bass sounds played
//! through NIRUDAW's own offline render (NIRUBASS, NIRURIG, the effects,
//! sends and returns), 24-bit WAV at 48 kHz.
//!
//!   bass_pack riffs OUT          the test riff in every voice and tuning,
//!                                each through its best sound, plus a slow
//!                                doom demo and an ambient demo
//!   bass_pack follow-make DIR    a BASS FOLLOW project: NIRUDRUMS, a
//!                                synthetic distorted guitar, an empty BASS
//!                                track with a sound
//!   bass_pack follow-render DIR OUT_MIX OUT_BASS
//!                                that project, the mix and the bass alone
//!   bass_pack measure OUT        LUFS and true peak of every WAV in OUT
//!                                (and OUT/dry), each kept under -1 dBTP
//!
//! The captures are the ones installed here (the NIRURIG packs); without
//! them LEVIATHAN stands in.
use nirubass::perform::{Layout, Tuning};
use nirudaw::bass_sounds::{self, BassSound};
use nirudaw::engine::host;
use nirudaw::model::*;
use nirudaw::ops::{apply, Op};
use std::path::{Path, PathBuf};

const RATE: u32 = 48000;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| a.get(i).cloned().unwrap_or_else(usage);
    match a.first().map(String::as_str) {
        Some("riffs") => riffs(Path::new(&arg(1))),
        Some("follow-make") => follow_make(Path::new(&arg(1))),
        Some("follow-render") => {
            follow_render(Path::new(&arg(1)), Path::new(&arg(2)), Path::new(&arg(3)))
        }
        Some("measure") => measure(Path::new(&arg(1))),
        _ => {
            usage();
        }
    }
}

fn usage() -> String {
    eprintln!("bass_pack riffs OUT | follow-make DIR | follow-render DIR MIX BASS | measure OUT");
    std::process::exit(2);
}

fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{e}"));
}

fn project(name: &str, bpm: f64) -> Project {
    let mut p = Project::new(name);
    p.sample_rate = RATE;
    p.time.tempo[0].bpm = bpm;
    p
}

/// A NIRUBASS track playing `voice`, `tuning`, `strings` with sound `s`
/// (its chain, sends and returns). Returns the track's id.
fn bass_track(
    p: &mut Project,
    name: &str,
    s: &BassSound,
    voice: usize,
    tuning: Tuning,
    strings: usize,
) -> u32 {
    let id = p.next_id + 1;
    op(
        p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: name.into(),
            plugin: Some("nirubass".into()),
            index: None,
        },
    );
    let slot = p.track(id).and_then(|t| t.instrument.as_ref()).unwrap().id;
    op(
        p,
        Op::SetSlotState {
            id: slot,
            state: s.bass_with(voice, tuning, strings),
        },
    );
    let (ops, _) = bass_sounds::chain_ops(p, id, s).unwrap();
    op(p, Op::Batch { ops });
    id
}

fn midi_clip(start: f64, len: f64, notes: Vec<Note>) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len,
            takes: vec![MidiTake { notes, cc: vec![] }],
        },
    }
}

/// (beat, key, velocity, length) notes as a clip on `track`.
fn notes(p: &mut Project, track: u32, n: &[(f64, u8, u8, f64)], len: f64) {
    let v = n
        .iter()
        .map(|&(at, key, vel, l)| Note(at, l, key, vel, 0))
        .collect();
    op(
        p,
        Op::AddClip {
            track,
            clip: midi_clip(0.0, len, v),
        },
    );
}

/// The project rendered from beat 0 for `beats` and `tail` seconds.
fn render(p: &Project, dir: &Path, beats: f64, tail: f64) -> (Vec<f32>, Vec<f32>) {
    let tm = nirudaw::tempo::TempoMap::new(&p.time, RATE);
    let frames = (tm.beat_to_sample(beats) + tail * RATE as f64).round() as usize;
    host::render(p, dir, RATE as f32, 0, frames, 512)
}

fn write(path: &Path, l: Vec<f32>, r: Vec<f32>) {
    std::fs::write(path, niruaudio::wav::write(RATE, 24, false, &[l, r])).unwrap();
    println!("{}", path.display());
}

/// The sound each voice plays the riff through, per tuning (E, B, F#).
const BEST: [[&str; 3]; 7] = [
    ["B-15 WARM", "BLACK DOOM DRIVE", "FUNERAL WALL"],
    ["SWEDISH SAW", "SLUDGE PICK", "ABYSS"],
    ["PROG RICK", "STONER FUZZ", "STONER FUZZ"],
    ["RICK GROWL", "RICK GROWL", "RICK GROWL"],
    ["POST-ROCK JAZZ", "POST-METAL GRIND", "POST-METAL GRIND"],
    ["MOTOWN FLATS", "CLASSIC DOOM FLATS", "AMBIENT SUB"],
    ["FRETLESS DRONE", "FRETLESS DRONE", "FRETLESS DRONE"],
];

fn slug(s: &str) -> String {
    s.to_ascii_lowercase()
        .replace('#', "sharp")
        .replace([' ', '/'], "-")
}

fn riffs(out: &Path) {
    std::fs::create_dir_all(out).unwrap();
    let tmp = out.join(".work");
    std::fs::create_dir_all(&tmp).unwrap();
    for (vi, voice) in nirubass::play::VOICES.iter().enumerate() {
        for t in Tuning::ALL {
            let strings = if t == Tuning::E { 4 } else { 5 };
            let s = bass_sounds::find(BEST[vi][t.index()]).unwrap();
            let mut p = project("riff", 76.0);
            let id = bass_track(&mut p, "BASS", &s, vi, t, strings);
            let low = Layout::new(t, strings).open_key(0);
            notes(&mut p, id, &bass_sounds::riff(low), 16.0);
            let (l, r) = render(&p, &tmp, 16.0, 3.0);
            let name = format!(
                "{:02}-{}-{}-{}str--{}.wav",
                vi + 1,
                slug(voice),
                slug(t.name()),
                strings,
                slug(&s.name)
            );
            write(&out.join(name), l, r);
        }
    }
    // A slow doom demo: F#, FUNERAL WALL, 52 BPM, 32 beats.
    let s = bass_sounds::find("FUNERAL WALL").unwrap();
    let mut p = project("doom", 52.0);
    let id = bass_track(&mut p, "BASS", &s, s.voice, s.tuning, s.strings);
    let lo = Layout::new(s.tuning, s.strings).open_key(0);
    notes(&mut p, id, &doom(lo), 34.0);
    let (l, r) = render(&p, &tmp, 34.0, 3.0);
    write(&out.join("demo-doom-fsharp--funeral-wall.wav"), l, r);
    // An ambient demo: B, FRETLESS DRONE, 60 BPM, 38 beats.
    let s = bass_sounds::find("FRETLESS DRONE").unwrap();
    let mut p = project("ambient", 60.0);
    let id = bass_track(&mut p, "BASS", &s, s.voice, s.tuning, s.strings);
    let lo = Layout::new(s.tuning, s.strings).open_key(0);
    notes(&mut p, id, &ambient(lo), 38.0);
    let (l, r) = render(&p, &tmp, 38.0, 4.0);
    write(&out.join("demo-ambient-b--fretless-drone.wav"), l, r);
    let _ = std::fs::remove_dir_all(&tmp);
}

// Keyswitches (NIRUBASS): palm mute, harmonic, slide in, slide out, let ring.
const PM: u8 = 84;
const HARM: u8 = 86;
const SLIDE_IN: u8 = 88;
const SLIDE_OUT: u8 = 89;
const RING: u8 = 92;

/// A slow doom riff from the open low string `lo` (F#0 on FUNERAL WALL):
/// held low notes, a half step rub, a slide in, a fifth, palm muted
/// chugs and the octave left ringing. 34 beats.
fn doom(lo: u8) -> Vec<(f64, u8, u8, f64)> {
    let mut n = Vec::new();
    for half in 0..2 {
        let b = half as f64 * 16.0;
        n.push((b, lo, 120, 3.8));
        n.push((b + 4.0, lo + 1, 105, 1.9));
        n.push((b + 6.0, lo, 110, 1.9));
        n.push((b + 8.0, lo + 3, 108, 1.9));
        n.push((b + 10.0, SLIDE_IN, 100, 1.9));
        n.push((b + 10.0, lo + 6, 112, 1.9));
        if half == 0 {
            n.push((b + 12.0, lo, 120, 3.8));
            n.push((b + 12.0, lo + 7, 100, 3.8));
        } else {
            // Palm muted chugs, then the octave rings out.
            n.push((b + 12.0, PM, 100, 1.95));
            for k in 0..4 {
                n.push((b + 12.0 + 0.5 * k as f64, lo, 100 + 8 * (k % 2) as u8, 0.4));
            }
            n.push((b + 14.0, RING, 100, 4.0));
            n.push((b + 14.0, lo, 124, 4.0));
            n.push((b + 14.0, lo + 12, 104, 4.0));
            n.push((b + 17.5, SLIDE_OUT, 100, 0.5));
        }
    }
    n
}

/// An ambient line from the open low string `lo` (B0 on FRETLESS DRONE):
/// long glides up the neck (overlapping notes are legato, on the fretless
/// glides), harmonics, a low drone under it all. 38 beats.
fn ambient(lo: u8) -> Vec<(f64, u8, u8, f64)> {
    // B minor from B0: degrees in semitones over `lo`.
    vec![
        (0.0, lo, 90, 12.0),
        (2.0, lo + 19, 84, 4.5),
        // Glides: each starts before the last ends.
        (6.0, lo + 21, 80, 4.5),
        (10.0, lo + 17, 82, 4.0),
        (13.5, lo + 19, 78, 5.0),
        (16.0, lo + 7, 88, 10.0),
        (19.0, HARM, 90, 2.5),
        (19.0, lo + 24, 86, 2.5),
        (22.0, HARM, 90, 2.5),
        (22.0, lo + 31, 80, 2.5),
        (25.0, lo + 26, 80, 4.0),
        (28.5, lo + 24, 76, 4.0),
        (28.0, lo, 92, 10.0),
        (32.0, lo + 19, 74, 5.5),
        (36.5, SLIDE_OUT, 90, 1.0),
    ]
}

// ---------------------------------------------------------------- BASS FOLLOW

const FOLLOW_BPM: f64 = 70.0;
const FOLLOW_BEATS: f64 = 32.0;
/// The guitar riff's roots (beat, semitones over E1 = 28, held beats):
/// E, F, G, E, then the same a fifth up over the second half, a doom riff
/// in E for the B tuning's bass to find.
const GUITAR: &[(f64, i32, f64)] = &[
    (0.0, 0, 3.0),
    (3.0, 1, 1.0),
    (4.0, 3, 2.0),
    (6.0, 0, 2.0),
    (8.0, 0, 3.0),
    (11.0, 1, 1.0),
    (12.0, 5, 2.0),
    (14.0, 3, 2.0),
    (16.0, 7, 3.0),
    (19.0, 8, 1.0),
    (20.0, 10, 2.0),
    (22.0, 7, 2.0),
    (24.0, 0, 3.0),
    (27.0, 1, 1.0),
    (28.0, 3, 2.0),
    (30.0, 0, 2.0),
];

/// A distorted guitar playing power chords (root, fifth, octave) from the
/// riff: plucked strings (Karplus-Strong), a hard clipper, a speaker-like
/// low pass. Mono, at RATE.
fn guitar() -> Vec<f32> {
    let spb = 60.0 / FOLLOW_BPM * RATE as f64;
    let n = (FOLLOW_BEATS * spb) as usize + RATE as usize;
    let mut out = vec![0.0f32; n];
    let mut seed: u32 = 0x1234_5678;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    for &(at, semi, held) in GUITAR {
        // E2 (40) is the guitar's low string; the chord one octave over E1.
        let root = 40 + semi;
        let start = (at * spb) as usize;
        let len = (held * spb) as usize;
        for (k, iv) in [0, 7, 12].iter().enumerate() {
            let f = 440.0 * 2f64.powf((root + iv - 69) as f64 / 12.0);
            let period = (RATE as f64 / f).round() as usize;
            let mut line: Vec<f32> = (0..period).map(|_| rnd() * 0.5).collect();
            let mut i = 0;
            // Each string a few ms later (a strum).
            let s0 = start + k * 180;
            for t in 0..len.min(n - s0.min(n)) {
                let a = line[i];
                let b = line[(i + 1) % period];
                line[i] = 0.4985 * (a + b);
                i = (i + 1) % period;
                // The hand mutes the chord in its last 40 ms.
                let fade = ((len - t) as f32 / (0.04 * RATE as f32)).min(1.0);
                out[s0 + t] += a * fade;
            }
        }
    }
    // Drive, clip and a cab's low pass.
    let mut lp = 0.0f32;
    let mut lp2 = 0.0f32;
    for x in out.iter_mut() {
        let y = (*x * 9.0).tanh();
        lp += 0.25 * (y - lp);
        lp2 += 0.25 * (lp - lp2);
        *x = lp2 * 0.35;
    }
    out
}

/// A doom beat for NIRUDRUMS (General MIDI keys): kick on the guitar's
/// accents, snare on 3, crash on the bars that start a phrase, ride.
fn drums() -> Vec<(f64, u8, u8, f64)> {
    let mut n = Vec::new();
    for bar in 0..(FOLLOW_BEATS / 4.0) as usize {
        let b = bar as f64 * 4.0;
        n.push((b, 36, 118, 0.25));
        n.push((b + 1.5, 36, 96, 0.25));
        n.push((b + 2.0, 38, 112, 0.25));
        n.push((b + 3.0, 36, 100, 0.25));
        n.push((b + 3.5, 36, 92, 0.25));
        if bar % 2 == 0 {
            n.push((b, 49, 110, 0.5));
        }
        for k in 0..4 {
            n.push((b + k as f64, 51, 80 + 10 * u8::from(k == 0), 0.25));
        }
    }
    n
}

fn follow_make(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    let mut p = project("BASS FOLLOW DEMO", FOLLOW_BPM);
    // Drums.
    let drums_id = p.next_id + 1;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "DRUMS".into(),
            plugin: Some("nirudrums".into()),
            index: None,
        },
    );
    notes(&mut p, drums_id, &drums(), FOLLOW_BEATS);
    // The guitar (audio in media/).
    let p = nirudaw::project::create_in(dir, p).unwrap();
    let mut p = p;
    let g = guitar();
    let frames = g.len() as u64;
    std::fs::write(
        dir.join("media/guitar.wav"),
        niruaudio::wav::write(RATE, 24, false, &[g]),
    )
    .unwrap();
    let gid = p.next_id + 1;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "GUITAR".into(),
            plugin: None,
            index: None,
        },
    );
    op(
        &mut p,
        Op::AddClip {
            track: gid,
            clip: Clip {
                id: 0,
                start: 0.0,
                name: "GUITAR".into(),
                mute: false,
                take: 0,
                data: ClipData::Audio {
                    frames,
                    takes: vec![AudioTake {
                        file: "media/guitar.wav".into(),
                        src: 0,
                    }],
                    fade_in: 0,
                    fade_out: 0,
                    gain_db: 0.0,
                    fade_curve: 0,
                    looped: None,
                    ext: Default::default(),
                },
                color: None,
                comp: Vec::new(),
                x: Default::default(),
            },
        },
    );
    // A little space on the guitar, panned left; the bass: SLUDGE PICK in
    // B on five strings, no notes yet (BASS FOLLOW writes them).
    op(
        &mut p,
        Op::SetTrack {
            id: gid,
            field: nirudaw::ops::TrackField::Pan(-0.3),
        },
    );
    let s = bass_sounds::find("SLUDGE PICK").unwrap();
    bass_track(&mut p, "BASS", &s, s.voice, s.tuning, s.strings);
    nirudaw::project::save(dir, &p).unwrap();
    println!("{}", dir.display());
}

fn follow_render(dir: &Path, mix: &Path, bass: &Path) {
    let p = nirudaw::project::load(dir, false).unwrap();
    let (l, r) = render(&p, dir, FOLLOW_BEATS, 3.0);
    write(mix, l, r);
    // The bass alone: the other tracks muted (its returns play).
    let mut q = p.clone();
    let others: Vec<u32> = q
        .tracks
        .iter()
        .filter(|t| t.name != "BASS" && t.kind != TrackKind::Bus)
        .map(|t| t.id)
        .collect();
    for id in others {
        if let Some(t) = q.track_mut(id) {
            t.mute = true;
        }
    }
    let (l, r) = render(&q, dir, FOLLOW_BEATS, 3.0);
    write(bass, l, r);
}

// ---------------------------------------------------------------- measure

fn wavs(d: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "wav"))
        .collect();
    v.sort();
    v
}

/// Every WAV in `out` and `out/dry`: LUFS and true peak; a file over
/// -1 dBTP is turned down to -1.2 dBTP (said in the table). Prints a
/// tab-separated table: file, LUFS, dBTP, seconds, trim.
fn measure(out: &Path) {
    let mut files = wavs(out);
    files.extend(wavs(&out.join("dry")));
    for f in files {
        let w = niruaudio::wav::parse(&std::fs::read(&f).unwrap()).unwrap();
        let l = w.channels[0].clone();
        let r = w.channels.get(1).cloned().unwrap_or_else(|| l.clone());
        let mut s = nirudaw::assist::measure::stats(&l, &r, w.sample_rate);
        let mut trim = 0.0;
        if s.true_peak > -1.0 {
            trim = -1.2 - s.true_peak;
            let g = 10f32.powf(trim / 20.0);
            let l: Vec<f32> = l.iter().map(|x| x * g).collect();
            let r: Vec<f32> = r.iter().map(|x| x * g).collect();
            s = nirudaw::assist::measure::stats(&l, &r, w.sample_rate);
            std::fs::write(&f, niruaudio::wav::write(w.sample_rate, 24, false, &[l, r])).unwrap();
        }
        let rel = f.strip_prefix(out).unwrap_or(&f);
        println!(
            "{}\t{:.1}\t{:.1}\t{:.1}\t{:.1}",
            rel.display(),
            s.lufs,
            s.true_peak,
            s.seconds,
            trim
        );
    }
}
