//! 0.21 stem recording (`stems.rs`): the engine's taps, the take's files
//! and `session.txt`, the bar line start, the audio thread's half
//! allocating nothing.
#![allow(clippy::needless_range_loop)]
use crate::params::*;
use crate::stems::*;
use crate::tests::{defaults, instance};
use crate::{NiruDamb, FACTORY};
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;

/// The app's transport: free running on the patch's own tempo.
fn app_transport() -> Transport {
    Transport {
        offline: false,
        playing: true,
        tempo: 0.0,
        beats: None,
        ..Default::default()
    }
}

fn preset(name: &str) -> (Vec<f32>, Option<String>) {
    for t in FACTORY.iter() {
        let p = niruaudio::preset::parse_preset(&PARAMS, t, true);
        if p.name == name {
            return (p.values, p.data);
        }
    }
    panic!("no preset {name}");
}

/// A busy patch (six channels and PULSE) as the app plays it.
fn busy() -> (NiruDamb, Vec<f32>) {
    let (mut v, d) = preset("Ceremony of Ash");
    let p = instance(SR);
    if let Some(d) = d {
        p.shared.set_data_hex(&d);
    }
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = 0.0;
        v[ch(c, C_OUT)] = 1.0; // Main+Own: the aux outs carry the tap too.
    }
    v[P_RUN] = 1.0;
    v[P_MUTE] = 0.0;
    v[P_OUT] = 1.0;
    v[TEMPO] = 120.0;
    p.shared.apply(&v, "test", false);
    let mut p = p;
    p.damb.standalone = true;
    (p, v)
}

fn chord_notes(pos: usize, end: usize, out: &mut Vec<Note>) {
    out.clear();
    for (i, k) in [36u8, 48, 55, 60, 63, 67].iter().enumerate() {
        let at = 100 + i * 7;
        if at >= pos && at < end {
            out.push(Note {
                offset: (at - pos) as u32,
                kind: NoteKind::On {
                    key: *k,
                    velocity: 0.8,
                },
                channel: 0,
            });
        }
    }
}

/// Render `n` samples in `block`s with the stems armed; returns the mix,
/// each block's stems and each channel's (and PULSE's) own output.
#[allow(clippy::type_complexity)]
fn render_stems(
    p: &mut NiruDamb,
    v: &[f32],
    n: usize,
    block: usize,
    on: bool,
) -> (Vec<f32>, Vec<f32>, Vec<[Vec<f32>; 2]>, Vec<[Vec<f32>; 2]>) {
    p.damb.stems = Some(Box::new(StemBufs::new()));
    p.damb.stems.as_mut().unwrap().on = on;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut stems: Vec<[Vec<f32>; 2]> = (0..STEMS).map(|_| [vec![0.0; n], vec![0.0; n]]).collect();
    let mut own: Vec<[Vec<f32>; 2]> = (0..CHANNELS + 1)
        .map(|_| [vec![0.0; n], vec![0.0; n]])
        .collect();
    let mut notes = Vec::new();
    let mut pos = 0;
    let mut ab: Vec<[Vec<f32>; 2]> = (0..CHANNELS + 1)
        .map(|_| [vec![0.0; block], vec![0.0; block]])
        .collect();
    while pos < n {
        let len = block.min(n - pos);
        chord_notes(pos, pos + len, &mut notes);
        {
            let mut aux: Vec<(&mut [f32], &mut [f32])> = ab
                .iter_mut()
                .map(|[a, b]| (&mut a[..len], &mut b[..len]))
                .collect();
            p.damb.process(
                v,
                &app_transport(),
                &notes,
                &mut l[pos..pos + len],
                &mut r[pos..pos + len],
                &mut aux,
            );
        }
        let s = p.damb.stems.as_ref().unwrap();
        for k in 0..STEMS {
            stems[k][0][pos..pos + len].copy_from_slice(&s.l[k][..len]);
            stems[k][1][pos..pos + len].copy_from_slice(&s.r[k][..len]);
        }
        for k in 0..CHANNELS + 1 {
            own[k][0][pos..pos + len].copy_from_slice(&ab[k][0][..len]);
            own[k][1][pos..pos + len].copy_from_slice(&ab[k][1][..len]);
        }
        pos += len;
    }
    (l, r, stems, own)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, s| a.max(s.abs()))
}

#[test]
fn each_stem_is_its_channel_and_pulse_and_the_mix_does_not_move() {
    let n = (SR * 6.0) as usize;
    let (mut a, v) = busy();
    let (l0, r0, _, _) = render_stems(&mut a, &v, n, 256, false);
    let (mut b, v) = busy();
    let (l1, r1, stems, own) = render_stems(&mut b, &v, n, 256, true);
    // Armed or not, the mix is the same bit for bit.
    assert_eq!(l0, l1);
    assert_eq!(r0, r1);
    // Each channel's stem nulls against its own output (Main+Own: the
    // tap at the own gain, which glides to 1 from 0 at the start, 20 ms
    // a step: settled after a second), and PULSE's too.
    let from = (SR * 1.0) as usize;
    for k in 0..CHANNELS + 1 {
        let mut worst = 0.0f32;
        for s in 0..2 {
            for i in from..n {
                worst = worst.max((stems[k][s][i] - own[k][s][i]).abs());
            }
        }
        let pk = peak(&stems[k][0][from..]).max(peak(&stems[k][1][from..]));
        eprintln!("stem {k}: peak {pk:.4}, worst difference {worst:e}");
        assert!(
            worst <= 1e-6 * pk.max(1e-3),
            "stem {k} differs from its own output by {worst}"
        );
        assert!(pk > 1e-4, "stem {k} is silent");
    }
    // The FX return sounds (the patch sends to the delay and reverb).
    let fx = &stems[FX_STEM];
    assert!(peak(&fx[0][from..]) > 1e-3, "the FX return is silent");
}

#[test]
fn stems_sum_to_the_mix_when_the_master_bus_is_flat() {
    let n = (SR * 4.0) as usize;
    let (mut p, mut v) = busy();
    for (id, x) in [
        (DARKNESS, 0.0),
        (TAPE, 0.0),
        (WOW, 0.0),
        (FLUTTER, 0.0),
        (HISS, 0.0),
        (SWEEP, 0.0),
        (TREM, 0.0),
        (MOD, 0.0),
        (DIST, 0.0),
        (WIDTH, 100.0),
        (LIMITER, 0.0),
        (MASTER, 0.0),
        (DISTANCE, 0.0),
        (SPACE, 0.0),
        (BREATH, 0.0),
        (FREEZE, 0.0),
    ] {
        v[id] = x;
    }
    p.shared.apply(&v, "flat", false);
    let (l, r, stems, _) = render_stems(&mut p, &v, n, 256, true);
    let from = (SR * 0.5) as usize;
    let mut diff = 0.0f64;
    let mut sig = 0.0f64;
    for i in from..n {
        for (s, m) in [(0, &l), (1, &r)] {
            let sum: f32 = (0..STEMS).map(|k| stems[k][s][i]).sum();
            diff += ((sum - m[i]) as f64).powi(2);
            sig += (m[i] as f64).powi(2);
        }
    }
    let ratio_db = 10.0 * (diff / sig.max(1e-20)).log10();
    eprintln!("stems minus mix with a flat master: {ratio_db:.1} dB");
    // Darkness at zero still keeps a gentle top filter and weight: the
    // stems are close to the mix, not identical.
    assert!(ratio_db < -20.0, "{ratio_db:.1} dB");
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("nd-stems-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn info() -> SessionInfo {
    SessionInfo {
        patch: "Ceremony of Ash".into(),
        set: String::new(),
        tempo: 120.0,
        meter: (4, 4),
        key: "free".into(),
        rate: 48000,
        started: "2026-12-12 02:00:00".into(),
    }
}

/// Run the app's audio path: arm at `arm` (samples), stop at `n`.
fn take(
    format: StemFormat,
    block: usize,
    arm: usize,
    n: usize,
) -> (std::path::PathBuf, Vec<f32>, StemTake) {
    let dir = temp_dir(&format!("{format:?}-{block}"));
    let (mut p, v) = busy();
    p.damb.stems = Some(Box::new(StemBufs::new()));
    let (mut rec, mut tap) = StemRecorder::new(SR as u32);
    let names = file_names(&["Drone", "Choir", "Sub", "Metal", "Strings", "Texture"]);
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut notes = Vec::new();
    let mut pos = 0;
    let mut allocs = 0;
    while pos < n {
        if pos >= arm && !rec.recording() {
            rec.start(&dir, &names, format, info()).unwrap();
        }
        let len = block.min(n - pos);
        chord_notes(pos, pos + len, &mut notes);
        let a0 = crate::tests::alloc_count::this_thread();
        p.damb.stems.as_mut().unwrap().on = tap.armed();
        p.damb.process(
            &v,
            &app_transport(),
            &notes,
            &mut l[pos..pos + len],
            &mut r[pos..pos + len],
            &mut [],
        );
        let bpm = p.shared.scope[crate::damb::scope::BPM].get();
        tap.push(
            &l[pos..pos + len],
            &r[pos..pos + len],
            p.damb.stems.as_ref().unwrap(),
            p.damb.bar_in_block,
            bpm,
        );
        if pos > arm {
            allocs += crate::tests::alloc_count::this_thread() - a0;
        }
        pos += len;
        if rec.recording() && pos % (block * 64) == 0 {
            // The writer drains as it would in real time.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    assert_eq!(allocs, 0, "the audio thread allocated while recording");
    let t = rec.stop().unwrap();
    let mut mix = l;
    mix.extend(r);
    (dir, mix, t)
}

#[test]
fn a_take_starts_on_the_bar_with_every_file_the_same_length() {
    // 120 BPM in 4/4: a bar is 96000 samples; armed at 10000, the take
    // starts at 96000.
    let n = 300_000;
    for (format, block) in [(StemFormat::Float32, 256), (StemFormat::Pcm24, 64)] {
        let (dir, mix, t) = take(format, block, 10_000, n);
        let (l, r) = mix.split_at(n);
        assert_eq!(t.dropped, 0);
        assert_eq!(t.frames, (n - 96_000) as u64, "{format:?}");
        assert!(t.error.is_none());
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), FILES + 1, "{names:?}");
        assert_eq!(names[0], "00 Mix.wav");
        assert_eq!(names[1], "01 Ch1 Drone.wav");
        assert_eq!(names[7], "07 PULSE.wav");
        assert_eq!(names[8], "08 FX Return.wav");
        assert_eq!(names[9], "session.txt");
        for f in &names[..FILES] {
            let bytes = std::fs::read(dir.join(f)).unwrap();
            let w = niruaudio::wav::parse(&bytes).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert_eq!(w.sample_rate, 48000);
            assert_eq!(w.file_channels, 2);
            assert_eq!(w.channels[0].len(), n - 96_000, "{f}");
            let riff = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
            assert_eq!(riff + 8, bytes.len(), "{f}: RIFF size");
            assert_eq!(
                u16::from_le_bytes([bytes[20], bytes[21]]),
                if format == StemFormat::Float32 { 3 } else { 1 }
            );
            assert_eq!(
                u16::from_le_bytes([bytes[34], bytes[35]]),
                if format == StemFormat::Float32 {
                    32
                } else {
                    24
                }
            );
        }
        // The mix file is the output from the bar line on.
        let w = niruaudio::wav::parse(&std::fs::read(dir.join("00 Mix.wav")).unwrap()).unwrap();
        let tol = if format == StemFormat::Float32 {
            0.0
        } else {
            1.0 / 8_388_607.0
        };
        let mut worst = 0.0f32;
        for i in 0..n - 96_000 {
            worst = worst.max((w.channels[0][i] - l[96_000 + i].clamp(-1.0, 1.0)).abs());
            worst = worst.max((w.channels[1][i] - r[96_000 + i].clamp(-1.0, 1.0)).abs());
        }
        assert!(worst <= tol, "{format:?}: the mix file is off by {worst}");
        let text = std::fs::read_to_string(dir.join("session.txt")).unwrap();
        for want in [
            "Patch: Ceremony of Ash",
            "Tempo: 120 BPM",
            "Time signature: 4/4",
            "Key: free",
            "Sample rate: 48000 Hz",
            format.name(),
            "on a bar line",
            "08 FX Return.wav",
            "Length: 0:04.25",
        ] {
            assert!(text.contains(want), "session.txt lacks {want:?}:\n{text}");
        }
        assert!(!text.contains("changed during the take"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn nothing_is_written_before_the_bar_and_large_blocks_are_counted() {
    let s = StemBufs::new();
    let (mut rec, mut tap) = StemRecorder::with_ring(48000, 1.0);
    let dir = temp_dir("bar");
    rec.start(
        &dir,
        &file_names(&["A", "B", "C", "D", "E", "F"]),
        StemFormat::Float32,
        info(),
    )
    .unwrap();
    let mut s = s;
    s.on = true;
    let z = vec![0.1f32; 512];
    tap.push(&z, &z, &s, None, 120.0);
    assert!(rec.waiting());
    tap.push(&z, &z, &s, Some(500), 120.0);
    assert!(!rec.waiting());
    let big = vec![0.0f32; MAX_BLOCK + 1];
    tap.push(&big, &big, &s, None, 121.0);
    let t = rec.stop().unwrap();
    assert_eq!(t.frames, 12);
    assert_eq!(t.dropped, MAX_BLOCK as u64 + 1);
    assert!(t.tempo_moved);
    let text = std::fs::read_to_string(dir.join("session.txt")).unwrap();
    assert!(text.contains("changed during the take"), "{text}");
    assert!(text.contains("Dropped:"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_names_are_clean_and_numbered() {
    let n = file_names(&["Drone", "Ch/oir", "Sub", "Metal", "Strings", "Texture"]);
    assert_eq!(n[0], "00 Mix.wav");
    assert_eq!(n[2], "02 Ch2 Ch oir.wav");
    assert_eq!(n[6], "06 Ch6 Texture.wav");
    assert_eq!(n[7], "07 PULSE.wav");
    assert_eq!(n[8], "08 FX Return.wav");
    assert_eq!(clean_name("  a:b\n "), "a b");
    assert_eq!(clean_name(""), "Untitled");
    let _ = defaults();
}
