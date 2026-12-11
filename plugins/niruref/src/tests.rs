use super::*;
use meter::{Analyzer, Stats, FLOOR};
use niruaudio::dsp::{db_to_gain, Noise};
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;
use std::path::PathBuf;

const SR: f32 = 48000.0;

fn preset(i: usize) -> Vec<f32> {
    parse_preset(&PARAMS, FACTORY[i], true).values
}

fn plugin(sr: f32, v: &[f32]) -> (NiruRef, Arc<Shared>) {
    let shared = niruaudio::plugin::new_shared::<NiruRef>();
    shared.sample_rate.set(sr);
    for (i, x) in v.iter().enumerate() {
        shared.set(i, *x);
    }
    let p = NiruRef::new(sr, 512, shared.clone());
    (p, shared)
}

fn playing() -> Transport {
    Transport {
        playing: true,
        tempo: 120.0,
        beats: None,
        offline: false,
        ..Default::default()
    }
}

/// Run stereo input through the plugin in `block` pieces.
fn run(
    p: &mut NiruRef,
    shared: &Shared,
    v: &[f32],
    l: &mut [f32],
    r: &mut [f32],
    transport: Transport,
    block: usize,
) {
    let mut at = 0;
    while at < l.len() {
        let e = (at + block).min(l.len());
        let mut t = transport;
        if let Some(b) = transport.beats {
            t.beats = Some(b + at as f64 / SR as f64 * transport.bpm() / 60.0);
        }
        let ctx = Context {
            transport: t,
            shared,
            sample_rate: SR,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        p.process(v, &ctx, &mut l[at..e], &mut r[at..e]);
        at = e;
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("niruref-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn noise(n: usize, seed: u32, amp: f32) -> (Vec<f32>, Vec<f32>) {
    let mut a = Noise::new(seed);
    let mut b = Noise::new(seed + 99);
    let l: Vec<f32> = (0..n).map(|_| amp * a.next()).collect();
    let r: Vec<f32> = (0..n).map(|_| amp * b.next()).collect();
    (l, r)
}

/// Noise with little content near the top (a two-tap average).
fn soft_noise(n: usize, seed: u32, amp: f32) -> (Vec<f32>, Vec<f32>) {
    let (l, r) = noise(n + 1, seed, amp);
    let f = |x: &[f32]| {
        x.windows(2)
            .map(|w| 0.5 * (w[0] + w[1]))
            .collect::<Vec<f32>>()
    };
    (f(&l), f(&r))
}

fn sine(n: usize, sr: f32, hz: f32, amp: f32, phase: f32) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (TAU * hz * i as f32 / sr + phase).sin())
        .collect()
}

/// Write a reference, load it into slot 0 and wait for the plugin to have it.
fn load_ref(p: &mut NiruRef, shared: &Shared, path: &std::path::Path) {
    shared.set_string(0, &path.to_string_lossy());
    let v = shared.snapshot();
    for _ in 0..3000 {
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        run(p, shared, &v, &mut l, &mut r, Transport::default(), 64);
        if p.has_reference() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the reference did not load");
}

fn write_wav(path: &std::path::Path, rate: u32, l: &[f32], r: &[f32]) {
    std::fs::write(
        path,
        niruaudio::wav::write(rate, 32, true, &[l.to_vec(), r.to_vec()]),
    )
    .unwrap();
}

/// Integrated loudness of a stereo signal as the plugin measures it.
fn measure(sr: f32, l: &[f32], r: &[f32]) -> Stats {
    let mut a = Analyzer::new(sr);
    a.process(l, r);
    a.stats
}

#[test]
fn silence_in_gives_silence_out() {
    for i in 0..FACTORY.len() {
        let v = preset(i);
        let (mut p, s) = plugin(SR, &v);
        let (mut l, mut r) = (vec![0.0f32; 48000], vec![0.0f32; 48000]);
        run(&mut p, &s, &v, &mut l, &mut r, playing(), 256);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0), "preset {i}");
    }
}

#[test]
fn the_mix_passes_bit_for_bit_with_no_latency() {
    let dir = temp_dir("bitexact");
    let (rl, rr) = noise(48000 * 3, 5, 0.2);
    let f = dir.join("ref.wav");
    write_wav(&f, 48000, &rl, &rr);
    for i in 0..FACTORY.len() {
        let v = preset(i);
        if v[MATCH] as usize == MATCH_TARGET || v[MONO] >= 0.5 {
            continue;
        }
        for with_ref in [false, true] {
            let (mut p, s) = plugin(SR, &v);
            if with_ref {
                load_ref(&mut p, &s, &f);
            }
            let (l0, r0) = noise(48000 * 2, 7, 0.3);
            let (mut l, mut r) = (l0.clone(), r0.clone());
            for block in [64, 333, 1024] {
                run(&mut p, &s, &v, &mut l, &mut r, playing(), block);
                assert!(
                    l == l0 && r == r0,
                    "preset {i} ref {with_ref} block {block}"
                );
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    // No latency, no tail.
    let (p, _) = plugin(SR, &defaults());
    assert_eq!(p.latency(), 0);
    assert_eq!(p.tail_samples(), 0);
}

#[test]
fn loudness_of_known_signals() {
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        // EBU Tech 3341: a stereo 1 kHz sine at -23 dBFS reads -23.0 LUFS.
        let amp = db_to_gain(-23.0);
        let n = (sr * 10.0) as usize;
        let x = sine(n, sr, 997.0, amp, 0.0);
        let s = measure(sr, &x, &x);
        for (name, v) in [("M", s.momentary), ("S", s.short), ("I", s.integrated)] {
            assert!((v + 23.0).abs() < 0.1, "{sr} {name} {v}");
        }
        // Gating: -36 dBFS, then -23, then -36 again: -23.0 integrated
        // (the quiet parts fall under the relative gate).
        let q = db_to_gain(-36.0);
        let mut x = sine((sr * 5.0) as usize, sr, 997.0, q, 0.0);
        x.extend(sine((sr * 20.0) as usize, sr, 997.0, amp, 0.0));
        x.extend(sine((sr * 5.0) as usize, sr, 997.0, q, 0.0));
        let s = measure(sr, &x, &x);
        assert!(
            (s.integrated + 23.0).abs() < 0.1,
            "{sr} gated {}",
            s.integrated
        );
        // Silence around it does not count (absolute gate).
        let mut y = vec![0.0f32; (sr * 5.0) as usize];
        y.extend(sine((sr * 10.0) as usize, sr, 997.0, amp, 0.0));
        y.extend(vec![0.0f32; (sr * 5.0) as usize]);
        let s = measure(sr, &y, &y);
        // (The 400 ms blocks across the edges count, as BS.1770 says.)
        assert!(
            (s.integrated + 23.0).abs() < 0.2,
            "{sr} silence {}",
            s.integrated
        );
        assert!((s.seconds - 10.3).abs() < 0.5, "{}", s.seconds);
    }
    // One channel only: 3 dB less.
    let x = sine(480000, SR, 997.0, db_to_gain(-23.0), 0.0);
    let z = vec![0.0; x.len()];
    let s = measure(SR, &x, &z);
    assert!((s.integrated + 26.01).abs() < 0.1, "{}", s.integrated);
}

#[test]
fn true_peak_finds_peaks_between_samples() {
    // A sine at a quarter of the rate, 45 degrees off: samples at -3 dB,
    // the waveform at 0 dBTP.
    for sr in [44100.0f32, 48000.0] {
        let x = sine(48000, sr, sr / 4.0, 1.0, TAU / 8.0);
        let s = measure(sr, &x, &x);
        assert!(s.true_peak.abs() < 0.6, "{sr}: {}", s.true_peak);
        let sample_peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(20.0 * sample_peak.log10() < -1.0);
        // A 1 kHz sine at -6 dBFS: -6 dBTP.
        let y = sine(48000, sr, 1000.0, db_to_gain(-6.0), 0.3);
        let s = measure(sr, &y, &y);
        assert!((s.true_peak + 6.0).abs() < 0.1, "{}", s.true_peak);
        // PLR is the true peak over the integrated loudness.
        assert!((s.plr - (s.true_peak - s.integrated)).abs() < 1e-3);
    }
    // Crest: a sine has 3 dB.
    let y = sine(SR as usize * 6, SR, 440.0, 0.5, 0.0);
    let s = measure(SR, &y, &y);
    assert!((s.crest - 3.01).abs() < 0.1, "{}", s.crest);
}

#[test]
fn correlation_and_width() {
    let (a, b) = noise(48000 * 4, 3, 0.3);
    let s = measure(SR, &a, &a);
    assert!(s.correlation > 0.999 && s.width < 0.1, "{s:?}");
    let neg: Vec<f32> = a.iter().map(|x| -x).collect();
    let s = measure(SR, &a, &neg);
    assert!(s.correlation < -0.999 && s.width > 99.9, "{s:?}");
    let s = measure(SR, &a, &b);
    assert!(
        s.correlation.abs() < 0.05 && (s.width - 50.0).abs() < 3.0,
        "{s:?}"
    );
    // Wide highs over mono lows: the low width stays small.
    let low = sine(48000 * 4, SR, 50.0, 0.5, 0.0);
    let (l, r): (Vec<f32>, Vec<f32>) = (0..low.len())
        .map(|i| (low[i] + 0.1 * a[i], low[i] - 0.1 * a[i]))
        .unzip();
    let s = measure(SR, &l, &r);
    assert!(s.low_width < s.width * 0.1 && s.width > 0.1, "{s:?}");
}

#[test]
fn the_spectrum_puts_a_tone_in_its_band() {
    for sr in [44100.0f32, 48000.0, 192000.0] {
        let x = sine((sr * 3.0) as usize, sr, 1000.0, 0.5, 0.0);
        let mut a = Analyzer::new(sr);
        a.process(&x, &x);
        let mut s = [FLOOR; BANDS];
        a.spectrum_db(&mut s);
        let k = (0..BANDS).max_by(|&i, &j| s[i].total_cmp(&s[j])).unwrap();
        assert!(
            (meter::band_hz(k) / 1000.0 - 1.0).abs() < 0.07,
            "{sr} band {k}"
        );
        // Power of a 0.5 sine: -9.03 dB, give or take the band edges.
        let total = 10.0 * s.iter().map(|v| 10f32.powf(v / 10.0)).sum::<f32>().log10();
        assert!((total + 9.03).abs() < 0.5, "{sr} total {total}");
        // A 40 Hz tone lands in the 40 Hz band even with few bins there.
        let x = sine((sr * 3.0) as usize, sr, 40.0, 0.5, 0.0);
        let mut a = Analyzer::new(sr);
        a.process(&x, &x);
        a.spectrum_db(&mut s);
        let k = (0..BANDS).max_by(|&i, &j| s[i].total_cmp(&s[j])).unwrap();
        assert!(
            (meter::band_hz(k) / 40.0 - 1.0).abs() < 0.13,
            "{sr} low band {k}"
        );
    }
}

#[test]
fn loads_resamples_and_matches_loudness() {
    let dir = temp_dir("match");
    // A 44.1 kHz reference 10 dB louder than the mix (both without
    // content near the top, which a rate change would move).
    let (rl, rr) = soft_noise(44100 * 8, 21, 0.3);
    let f = dir.join("loud.wav");
    write_wav(&f, 44100, &rl, &rr);
    let ref_i = measure(44100.0, &rl, &rr).integrated;
    let mut v = defaults();
    v[MATCH] = MATCH_INTEGRATED as f32;
    // Free running loops the 8 s file through the whole test.
    v[SYNC] = SYNC_FREE as f32;
    let (mut p, s) = plugin(SR, &v);
    load_ref(&mut p, &s, &f);
    // Resampled to 48 kHz: the length follows the rate.
    let len = s.scope[scope::REF_LEN].get();
    assert!((len - 8.0).abs() < 0.01, "{len}");
    let file_i = s.scope[scope::FILE_STATS + stat::INTEGRATED].get();
    assert!((file_i - ref_i).abs() < 0.2, "{file_i} {ref_i}");
    assert_eq!(s.scope[scope::REF_RATE].get(), 44100.0);
    // The mix, 10 dB quieter, for 6 seconds; then listen to the reference.
    let (ml, mr) = soft_noise(48000 * 6, 4, 0.3 * db_to_gain(-10.0));
    let (mut l, mut r) = (ml.clone(), mr.clone());
    run(&mut p, &s, &v, &mut l, &mut r, playing(), 512);
    let mix_i = p.mix_stats().integrated;
    assert!((mix_i - file_i + 10.0).abs() < 0.3, "{mix_i} {file_i}");
    let (rg, mg) = p.gains_db();
    assert!(
        (rg - (mix_i - file_i)).abs() < 0.1 && mg == 0.0,
        "{rg} {mg}"
    );
    v[LISTEN] = 1.0;
    let (mut l, mut r) = soft_noise(48000 * 2, 4, 0.3 * db_to_gain(-10.0));
    run(&mut p, &s, &v, &mut l, &mut r, playing(), 512);
    let heard = measure(SR, &l[48000..], &r[48000..]).integrated;
    assert!((heard - mix_i).abs() < 0.5, "heard {heard}, mix {mix_i}");

    // Target: both at -18 LUFS.
    v[MATCH] = MATCH_TARGET as f32;
    v[TARGET] = -18.0;
    v[LISTEN] = 0.0;
    let (mut l, mut r) = (ml.clone(), mr.clone());
    run(&mut p, &s, &v, &mut l, &mut r, playing(), 512);
    let (mut l, mut r) = (ml.clone(), mr.clone());
    run(&mut p, &s, &v, &mut l, &mut r, playing(), 512);
    let mix_out = measure(SR, &l[48000 * 3..], &r[48000 * 3..]).integrated;
    assert!((mix_out + 18.0).abs() < 0.5, "mix at target: {mix_out}");
    v[LISTEN] = 1.0;
    let (mut l, mut r) = (ml.clone(), mr.clone());
    run(&mut p, &s, &v, &mut l, &mut r, playing(), 512);
    let ref_out = measure(SR, &l[48000..], &r[48000..]).integrated;
    assert!((ref_out + 18.0).abs() < 0.5, "ref at target: {ref_out}");

    // Short-term matching follows the mix as it plays.
    v[MATCH] = MATCH_SHORT as f32;
    v[TARGET] = -14.0;
    v[LISTEN] = 0.0;
    let (mut l, mut r) = (ml.clone(), mr.clone());
    run(&mut p, &s, &v, &mut l, &mut r, playing(), 512);
    let (rg, mg) = p.gains_db();
    assert!(
        (rg + 10.0).abs() < 0.6 && mg.abs() < 0.01,
        "short {rg} {mg}"
    );

    // Offline renders get the mix, untouched, even while listening.
    v[LISTEN] = 1.0;
    let (mut l, mut r) = (ml.clone(), mr.clone());
    let off = Transport {
        offline: true,
        ..playing()
    };
    run(&mut p, &s, &v, &mut l, &mut r, off, 512);
    assert!(l == ml && r == mr);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_crossfade_does_not_click() {
    let dir = temp_dir("fade");
    // Reference: 220 Hz; mix: 330 Hz, same level, different phase.
    let n = 48000 * 4;
    let x = sine(n, SR, 220.0, 0.4, 0.0);
    let f = dir.join("tone.wav");
    write_wav(&f, 48000, &x, &x);
    for fade in [5.0f32, 30.0, 300.0] {
        let mut v = defaults();
        v[MATCH] = MATCH_OFF as f32;
        v[FADE] = fade;
        let (mut p, s) = plugin(SR, &v);
        load_ref(&mut p, &s, &f);
        let m = sine(n, SR, 330.0, 0.4, 1.0);
        let (mut l, mut r) = (m.clone(), m.clone());
        // Switch at 1 s, back at 2.5 s (automation, sample accurate here
        // by splitting the run).
        let cuts = [0usize, 48000, 120000, n];
        for w in cuts.windows(2) {
            let k = cuts.iter().position(|c| *c == w[0]).unwrap();
            v[LISTEN] = if k == 1 { 1.0 } else { 0.0 };
            let (a, b) = (w[0], w[1]);
            let (ll, rr) = (&mut l[a..b], &mut r[a..b]);
            run(&mut p, &s, &v, ll, rr, playing(), 256);
        }
        // The largest second difference anywhere stays near that of the
        // tones themselves (a step would be far larger).
        let d2 = |x: &[f32]| {
            x.windows(3)
                .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
                .fold(0.0f32, f32::max)
        };
        let steady = d2(&m[1000..40000]).max(d2(&x[1000..40000]));
        let all = d2(&l[100..]);
        assert!(all < steady * 2.0, "fade {fade}: {all} vs {steady}");
        // And the reference is what plays in the middle.
        let mid = &l[90000..100000];
        let e: f32 = mid
            .iter()
            .zip(&x[90000..100000])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(e < 1e-3, "fade {fade}: {e}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn playback_follows_the_song_position_and_loops() {
    let dir = temp_dir("pos");
    // A ramp: the value tells the position.
    let n = 48000 * 10;
    let ramp: Vec<f32> = (0..n).map(|i| i as f32 / n as f32 * 0.5).collect();
    let f = dir.join("ramp.wav");
    write_wav(&f, 48000, &ramp, &ramp);
    let mut v = defaults();
    v[MATCH] = MATCH_OFF as f32;
    v[LISTEN] = 1.0;
    v[FADE] = 1.0;
    let (mut p, s) = plugin(SR, &v);
    load_ref(&mut p, &s, &f);
    // The host plays from beat 8 (4 s at 120 BPM).
    let t = Transport {
        beats: Some(8.0),
        ..playing()
    };
    let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
    run(&mut p, &s, &v, &mut l, &mut r, t, 480);
    let got = l[4000];
    let want = ramp[4 * 48000 + 4000];
    assert!((got - want).abs() < 1e-5, "{got} {want}");
    // With a 2 s start offset.
    v[OFFSET] = 2000.0;
    let (mut p, s) = plugin(SR, &v);
    load_ref(&mut p, &s, &f);
    let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
    run(&mut p, &s, &v, &mut l, &mut r, t, 480);
    assert!((l[4000] - ramp[6 * 48000 + 4000]).abs() < 1e-5);
    // A 1 s loop from 2 s: at song 4.1 s we hear 2.1 s.
    v[LOOP] = 1000.0;
    let (mut p, s) = plugin(SR, &v);
    load_ref(&mut p, &s, &f);
    let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
    run(&mut p, &s, &v, &mut l, &mut r, t, 480);
    assert!((l[4800 - 1] - ramp[2 * 48000 + 4800 - 1]).abs() < 1e-5);
    // Past the end of the file (Song, no loop): silence.
    v[LOOP] = 0.0;
    v[OFFSET] = 0.0;
    let (mut p, s) = plugin(SR, &v);
    load_ref(&mut p, &s, &f);
    let late = Transport {
        beats: Some(30.0),
        ..playing()
    };
    let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
    run(&mut p, &s, &v, &mut l, &mut r, late, 480);
    assert!(l.iter().all(|x| *x == 0.0));
    // Free: starts at the offset when the transport starts and loops the file.
    v[SYNC] = SYNC_FREE as f32;
    v[OFFSET] = 9000.0;
    let (mut p, s) = plugin(SR, &v);
    load_ref(&mut p, &s, &f);
    let (mut l, mut r) = (vec![0.0f32; 96000], vec![0.0f32; 96000]);
    run(&mut p, &s, &v, &mut l, &mut r, late, 480);
    assert!((l[24000] - ramp[9 * 48000 + 24000]).abs() < 1e-5);
    assert!((l[72000] - ramp[9 * 48000 + 24000]).abs() < 1e-5, "looped");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn decodes_formats_into_the_player() {
    // WAV at 44.1 kHz mono, FLAC and MP3 from the decoder's own tests and
    // test files: through `engine::load` to 48 kHz stereo.
    let dir = temp_dir("formats");
    let x = sine(44100, 44100.0, 440.0, 0.5, 0.0);
    let w = dir.join("mono.wav");
    std::fs::write(
        &w,
        niruaudio::wav::write(44100, 16, false, std::slice::from_ref(&x)),
    )
    .unwrap();
    let (l, r, a, rate, ch) = engine::load(&w.to_string_lossy(), 48000.0).unwrap();
    assert_eq!((rate, ch), (44100, 1));
    assert!((l.len() as i64 - 48000).abs() < 4 && l == r);
    // -6 dBFS sine on both channels: -9.03 + 3.01 - 0.69 (K is flat at 440 Hz).
    assert!(
        (a.stats.integrated + 6.7).abs() < 0.2,
        "{}",
        a.stats.integrated
    );
    let mp3 = dir.join("tone.mp3");
    std::fs::write(&mp3, include_bytes!("../testdata/sine440.mp3")).unwrap();
    let (l, _, _, rate, _) = engine::load(&mp3.to_string_lossy(), 48000.0).unwrap();
    assert_eq!(rate, 44100);
    assert!((l.len() as f32 / 48000.0 - 0.5).abs() < 0.01);
    let ogg = dir.join("tone.ogg");
    std::fs::write(&ogg, include_bytes!("../testdata/sine440.ogg")).unwrap();
    assert!(engine::load(&ogg.to_string_lossy(), 96000.0).is_ok());
    assert!(engine::load(&dir.join("missing.flac").to_string_lossy(), 48000.0).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_broken_file_is_reported_and_plays_nothing() {
    let dir = temp_dir("broken");
    let f = dir.join("junk.flac");
    std::fs::write(&f, [7u8; 500]).unwrap();
    let (mut p, s) = plugin(SR, &defaults());
    s.set_string(0, &f.to_string_lossy());
    for _ in 0..400 {
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        run(
            &mut p,
            &s,
            &defaults(),
            &mut l,
            &mut r,
            Transport::default(),
            64,
        );
        if s.scope[scope::LOAD_FLAGS].get() as u32 & engine::FLAG_ERROR != 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(s.scope[scope::LOAD_FLAGS].get() as u32 & engine::FLAG_ERROR != 0);
    assert!(!p.has_reference());
    std::fs::remove_dir_all(&dir).unwrap();
}

fn stats(i: f32, plr: f32, width: f32, low_width: f32) -> Stats {
    Stats {
        momentary: i,
        short: i,
        integrated: i,
        true_peak: i + plr,
        plr,
        crest: plr,
        correlation: 0.6,
        width,
        low_width,
        seconds: 30.0,
    }
}

fn flat(tilt: &dyn Fn(f32) -> f32) -> [f32; BANDS] {
    let mut s = [0.0f32; BANDS];
    for (k, v) in s.iter_mut().enumerate() {
        *v = -30.0 + tilt(meter::band_hz(k));
    }
    s
}

#[test]
fn guidance_says_what_matters() {
    let refs = stats(-12.0, 9.0, 30.0, 4.0);
    let rs = flat(&|_| 0.0);
    // 3 dB less low end: said; nothing else.
    let ms = flat(&|f| {
        if (50.0..120.0).contains(&f) {
            -3.0
        } else {
            0.0
        }
    });
    let mix = stats(-12.0, 9.0, 30.0, 4.0);
    let inp = guide::Input {
        mix: &mix,
        reference: &refs,
        mix_spec: &ms,
        ref_spec: &rs,
        has_reference: true,
        strictness: 1,
    };
    let lines = guide::lines(&inp, 5);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("Your mix has 2.")
            && lines[0].contains("dB less low end (50 to 120 Hz)"),
        "{lines:?}"
    );
    // Relaxed: 3 dB is not worth a word.
    let lines = guide::lines(
        &guide::Input {
            strictness: 2,
            ..inp
        },
        5,
    );
    assert!(lines[0].starts_with("Close to the reference"), "{lines:?}");
    // Equal: close.
    let lines = guide::lines(
        &guide::Input {
            mix_spec: &rs,
            ..inp
        },
        5,
    );
    assert!(lines[0].starts_with("Close to the reference"), "{lines:?}");
    // Quieter, squashed, narrower, wide lows, hot peaks: all said, at most 5.
    let mut m2 = stats(-16.0, 5.0, 15.0, 25.0);
    m2.true_peak = 0.4;
    let air = flat(&|f| if f > 8000.0 { 5.0 } else { 0.0 });
    let lines = guide::lines(
        &guide::Input {
            mix: &m2,
            mix_spec: &air,
            ..inp
        },
        9,
    );
    let all = lines.join("\n");
    for want in [
        "more air above 8 kHz",
        "LU quieter",
        "more compressed",
        "narrower",
        "mono bass",
        "True peak reaches +0.4",
    ] {
        assert!(all.contains(want), "{want} not in {all}");
    }
    assert_eq!(
        guide::lines(
            &guide::Input {
                mix: &m2,
                mix_spec: &air,
                ..inp
            },
            3
        )
        .len(),
        3
    );
    // No reference, no mix.
    let lines = guide::lines(
        &guide::Input {
            has_reference: false,
            ..inp
        },
        5,
    );
    assert!(lines[0].starts_with("Load a reference"));
    let silent = Stats::default();
    let lines = guide::lines(
        &guide::Input {
            mix: &silent,
            ..inp
        },
        5,
    );
    assert!(lines[0].starts_with("Play your mix"));
    // No long dashes anywhere.
    assert!(!all.contains('\u{2013}') && !all.contains('\u{2014}'));
}

#[test]
fn stable_at_every_rate_with_extreme_settings() {
    let dir = temp_dir("stable");
    let (rl, rr) = noise(44100 * 3, 8, 0.9);
    let f = dir.join("r.wav");
    write_wav(&f, 44100, &rl, &rr);
    let mut seed = Noise::new(42);
    for sr in [44100.0f32, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0] {
        for k in 0..4 {
            let mut v = defaults();
            for (i, p) in PARAMS.iter().enumerate() {
                let x = 0.5 + 0.5 * seed.next();
                v[i] = if k == 0 {
                    p.min
                } else if k == 1 {
                    p.max
                } else {
                    p.from_normalized(x)
                };
            }
            v[SLOT] = 0.0;
            let shared = niruaudio::plugin::new_shared::<NiruRef>();
            for (i, x) in v.iter().enumerate() {
                shared.set(i, *x);
            }
            let mut p = NiruRef::new(sr, 512, shared.clone());
            load_ref(&mut p, &shared, &f);
            let n = (sr * 1.5) as usize;
            let (mut l, mut r) = noise(n, 3 + k, 1.0);
            l[100] = f32::NAN;
            r[200] = f32::INFINITY;
            l[300] = 1e30;
            let mut at = 0;
            while at < n {
                let e = (at + 1000).min(n);
                let ctx = Context {
                    transport: Transport {
                        playing: true,
                        tempo: 60.0,
                        beats: Some(at as f64 / sr as f64),
                        offline: false,
                        ..Default::default()
                    },
                    shared: &shared,
                    sample_rate: sr,
                    notes: &[],
                    block_offset: 0,
                    sidechain: None,
                };
                p.process(&v, &ctx, &mut l[at..e], &mut r[at..e]);
                at = e;
            }
            // The analysis survives junk; the mix path passes what it gets.
            let st = p.mix_stats();
            assert!(
                st.integrated.is_finite() && st.true_peak.is_finite(),
                "{sr} {st:?}"
            );
            assert!(l[1000..]
                .iter()
                .chain(&r[1000..])
                .all(|x| x.is_finite() && x.abs() < 1e31));
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User", "{} has a category", p.name);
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
                assert!(!PARAMS[i].keep, "{}: {k} is a project setting", p.name);
                let v = v.trim().trim_matches('"');
                let x = PARAMS[i]
                    .parse(v)
                    .unwrap_or_else(|| panic!("{}: {k} = {v}", p.name));
                assert!(x >= PARAMS[i].min && x <= PARAMS[i].max, "{}: {k}", p.name);
            }
        }
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    assert!(FACTORY.len() >= 12);
    let cats: Vec<String> = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true).category)
        .collect();
    for (i, c) in cats.iter().enumerate() {
        if i > 0 && cats[i - 1] != *c {
            assert!(!cats[..i].contains(c), "category {c} is split");
        }
    }
    // Presets differ.
    let vals: Vec<Vec<f32>> = (0..FACTORY.len()).map(preset).collect();
    for i in 0..vals.len() {
        for j in 0..i {
            assert_ne!(vals[i], vals[j], "{i} and {j} are the same");
        }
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
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<R> = Vec::new();
    let mut slots = [false; 4];
    for w in &spec.widgets {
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
            Widget::File { slot, rect, .. } => {
                slots[*slot] = true;
                R::new(rect.x, rect.y - 14.0, rect.w, rect.h + 14.0)
            }
            Widget::Display { rect, .. } | Widget::Vu { rect, .. } | Widget::Reduction { rect } => {
                *rect
            }
            Widget::Group { rect, .. } => {
                assert!(rect.right() <= spec.width - 12.0 && rect.bottom() <= spec.height - 20.0);
                continue;
            }
            _ => continue,
        };
        assert!(r.x >= 12.0 && r.right() <= spec.width - 12.0, "{r:?}");
        assert!(r.y >= 56.0 && r.bottom() <= spec.height - 18.0, "{r:?}");
        for o in &boxes {
            assert!(!o.intersects(&r), "{o:?} overlaps {r:?}");
        }
        boxes.push(r);
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    assert!(slots.iter().all(|u| *u));
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
    for id in [display::SPECTRUM, display::METERS, display::GUIDE] {
        let h = display::help(
            id,
            0.0,
            0.0,
            R::new(0.0, 0.0, 1.0, 1.0),
            &niruaudio::plugin::new_shared::<NiruRef>(),
        )
        .unwrap();
        assert!(h.chars().count() < 40);
    }
}

#[test]
fn the_plugin_publishes_its_measurements() {
    let dir = temp_dir("publish");
    let (rl, rr) = noise(48000 * 5, 30, 0.2);
    let f = dir.join("r.wav");
    write_wav(&f, 48000, &rl, &rr);
    let v = defaults();
    let (mut p, s) = plugin(SR, &v);
    load_ref(&mut p, &s, &f);
    let (mut l, mut r) = noise(48000 * 4, 31, 0.1);
    run(&mut p, &s, &v, &mut l, &mut r, playing(), 512);
    let sd = display::sides(&s);
    assert!(sd.has_reference);
    assert!(
        sd.mix.integrated > -40.0 && sd.reference.integrated > -40.0,
        "{:?}",
        sd.mix
    );
    assert!(sd.mix_spec.iter().all(|x| *x > FLOOR + 1.0));
    assert!(sd.ref_spec.iter().all(|x| *x > FLOOR + 1.0));
    assert!(s.scope[scope::FLAGS].get() as u32 & engine::FLAG_PLAYING != 0);
    assert!(s.scope[scope::PLAY_POS].get() > 3.9);
    // A click on the meters starts the measurement again.
    display::mouse(
        display::METERS,
        MouseEvent::Down {
            button: 1,
            shift: false,
            double: false,
        },
        0.0,
        0.0,
        R::new(0.0, 0.0, 1.0, 1.0),
        &s,
    );
    let (mut l, mut r) = noise(4800, 31, 0.1);
    run(&mut p, &s, &v, &mut l, &mut r, playing(), 512);
    assert!(p.mix_stats().seconds < 0.2);
    // A click on the guidance switches to the reference.
    display::mouse(
        display::GUIDE,
        MouseEvent::Down {
            button: 1,
            shift: false,
            double: false,
        },
        0.0,
        0.0,
        R::new(0.0, 0.0, 1.0, 1.0),
        &s,
    );
    assert_eq!(s.get(LISTEN), 1.0);
    assert!(p.busy());
    assert!(NiruRef::lcd_note(&s).starts_with('R'));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cost_is_low() {
    let dir = temp_dir("cost");
    let (rl, rr) = noise(48000 * 4, 9, 0.3);
    let f = dir.join("r.wav");
    write_wav(&f, 48000, &rl, &rr);
    let mut v = defaults();
    v[LISTEN] = 1.0;
    v[MONO] = 1.0;
    let (mut p, s) = plugin(SR, &v);
    load_ref(&mut p, &s, &f);
    let (l0, r0) = noise(96000, 2, 0.3);
    let mut best = f64::MAX;
    for _ in 0..5 {
        let (mut l, mut r) = (l0.clone(), r0.clone());
        let start = std::time::Instant::now();
        run(&mut p, &s, &v, &mut l, &mut r, playing(), 256);
        best = best.min(start.elapsed().as_secs_f64());
    }
    let share = best / 2.0 * 100.0;
    eprintln!("NIRUREF listening and analysing both: {share:.2} % of a core at 48 kHz stereo");
    // Mix only, no reference.
    let (mut p, s) = plugin(SR, &defaults());
    let mut best2 = f64::MAX;
    for _ in 0..5 {
        let (mut l, mut r) = (l0.clone(), r0.clone());
        let start = std::time::Instant::now();
        run(&mut p, &s, &defaults(), &mut l, &mut r, playing(), 256);
        best2 = best2.min(start.elapsed().as_secs_f64());
    }
    let share2 = best2 / 2.0 * 100.0;
    eprintln!("NIRUREF analysing the mix only: {share2:.2} % of a core at 48 kHz stereo");
    if !cfg!(debug_assertions) {
        assert!(share < 2.0 && share2 < 1.2, "{share} {share2} % of a core");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// How long loading a five minute song takes (run with --ignored).
#[test]
#[ignore]
fn load_time() {
    let dir = temp_dir("loadtime");
    let (l, r) = soft_noise(44100 * 300, 3, 0.2);
    let f = dir.join("long.wav");
    write_wav(&f, 44100, &l, &r);
    let t = std::time::Instant::now();
    let got = engine::load(&f.to_string_lossy(), 48000.0).unwrap();
    eprintln!(
        "NIRUREF loads 5 minutes (44.1 to 48 kHz) in {:.2} s",
        t.elapsed().as_secs_f64()
    );
    assert!(got.0.len() > 48000 * 299);
    std::fs::remove_dir_all(&dir).unwrap();
}
