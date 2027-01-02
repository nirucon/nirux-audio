//! STEM SPLIT's tests. Without the model (CI) the pipeline runs with
//! stand-in nets: the spectrum, masks, pieces, resampling and the rest
//! are checked on synthetic mixtures. With the model installed
//! (`nirudaw stems install`, or `NIRUDAW_STEMS_DIR`) the real nets are
//! checked too; `NIRUDAW_STEMS_REF` points at TensorFlow's logits for
//! them (`tools/stems-ref.py`).
use super::net::Tensor;
use super::split::{separate, Control, Model, Net};
use super::*;
use std::sync::atomic::Ordering;

/// A net that gives every bin the same logit.
struct Flat(f32);

impl Net for Flat {
    fn logits(&self, x: &Tensor, _: usize, step: &mut dyn FnMut() -> bool) -> Option<Tensor> {
        step().then(|| Tensor {
            d: vec![self.0; x.d.len()],
            ..x.clone()
        })
    }
}

/// A net that knows its source lives in bins `lo..hi` (an oracle: the
/// pipeline around the nets is what is tested).
struct Band(usize, usize);

impl Net for Band {
    fn logits(&self, x: &Tensor, _: usize, step: &mut dyn FnMut() -> bool) -> Option<Tensor> {
        let mut t = x.clone();
        for (i, v) in t.d.iter_mut().enumerate() {
            let bin = (i / 2) % x.f;
            *v = if (self.0..self.1).contains(&bin) {
                12.0
            } else {
                -12.0
            };
        }
        step().then_some(t)
    }
}

fn model(nets: Vec<Box<dyn Net>>) -> Model {
    let sources = ["VOCALS", "DRUMS", "BASS", "OTHER", "PIANO"][..nets.len()].to_vec();
    Model {
        sources,
        softmax: false,
        nets,
    }
}

fn ctl() -> Control {
    let c = Control::default();
    c.threads.store(2, Ordering::Relaxed);
    c
}

fn sine(n: usize, rate: u32, hz: f64, amp: f32) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin() as f32)
        .collect()
}

/// Energy ratio (dB) of `want` to the error `got - want`, over the middle.
fn snr(got: &[f32], want: &[f32]) -> f64 {
    let (a, b) = (want.len() / 10, want.len() * 9 / 10);
    let mut s = 0.0f64;
    let mut e = 0.0f64;
    for i in a..b {
        s += (want[i] as f64).powi(2);
        e += (got[i] as f64 - want[i] as f64).powi(2);
    }
    10.0 * (s / e.max(1e-30)).log10()
}

/// The lag (samples) where `a` and `b` line up best, within +-`reach`.
fn best_lag(a: &[f32], b: &[f32], reach: i64) -> i64 {
    let mut best = (f64::MIN, 0);
    for lag in -reach..=reach {
        let mut s = 0.0f64;
        for i in 0..a.len() as i64 {
            let j = i + lag;
            if j >= 0 && (j as usize) < b.len() {
                s += a[i as usize] as f64 * b[j as usize] as f64;
            }
        }
        if s > best.0 {
            best = (s, lag);
        }
    }
    best.1
}

#[test]
fn even_masks_give_quarters_that_line_up_and_add_back_to_the_recording() {
    for rate in [44100u32, 48000] {
        let n = rate as usize * 30; // three pieces
        let mut l = sine(n, rate, 220.0, 0.3);
        let r = sine(n, rate, 3300.0, 0.2);
        // A soft click (band-limited) at a known frame.
        let at = n / 2 + 17;
        for k in 0..64 {
            let x = (k as f32 - 32.0) / 6.0;
            l[at - 32 + k] += 0.8 * (-x * x).exp();
        }
        let m = model(
            (0..4)
                .map(|_| Box::new(Flat(0.0)) as Box<dyn Net>)
                .collect(),
        );
        let st = separate(&m, &[l.clone(), r.clone()], rate, &ctl())
            .unwrap()
            .unwrap();
        assert_eq!(st.len(), 4);
        for s in &st {
            assert_eq!(s.len(), 2);
            assert_eq!(s[0].len(), n);
        }
        let q: Vec<f32> = l.iter().map(|x| x / 4.0).collect();
        for s in &st[..3] {
            let db = snr(&s[0], &q);
            assert!(
                db > if rate == 44100 { 70.0 } else { 45.0 },
                "{rate}: {db:.1} dB"
            );
            assert_eq!(
                best_lag(&q[at - 2000..at + 2000], &s[0][at - 2000..at + 2000], 8),
                0
            );
        }
        // The stems add up to the recording (OTHER is the rest).
        for ch in 0..2 {
            let x = if ch == 0 { &l } else { &r };
            for i in (0..n).step_by(997) {
                let sum: f32 = st.iter().map(|s| s[ch][i]).sum();
                assert!((sum - x[i]).abs() < 1e-5, "{rate} ch {ch} at {i}");
            }
        }
    }
}

#[test]
fn band_masks_separate_a_synthetic_mixture() {
    let rate = 44100;
    let n = rate as usize * 40;
    // "Bass" 80 Hz, "vocals" 1 kHz with vibrato, "drums" noise bursts high
    // up; OTHER the rest.
    let bass = sine(n, rate, 80.0, 0.3);
    let voc: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / rate as f64;
            0.2 * (2.0 * std::f64::consts::PI * (1000.0 * t + 3.0 * (5.0 * t).sin())).sin() as f32
        })
        .collect();
    let mut seed = 9u32;
    let mut hat = vec![0f32; n];
    for (i, h) in hat.iter_mut().enumerate() {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let env = (-((i % 11025) as f32) / 900.0).exp();
        *h = ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * env * 0.3;
    }
    // Keep the "drums" above 6 kHz (a crude high-pass: differences).
    let mut drums = vec![0f32; n];
    for i in 3..n {
        drums[i] = hat[i] - 3.0 * hat[i - 1] + 3.0 * hat[i - 2] - hat[i - 3];
    }
    let mix: Vec<f32> = (0..n).map(|i| bass[i] + voc[i] + drums[i]).collect();
    // Bins are 10.77 Hz at 44.1 kHz and 4096 points.
    let m = model(vec![
        Box::new(Band(80, 110)),   // 860..1180 Hz: vocals
        Box::new(Band(557, 1024)), // 6 kHz up: drums
        Box::new(Band(2, 14)),     // 20..150 Hz: bass
        Box::new(Flat(-12.0)),
    ]);
    let st = separate(&m, std::slice::from_ref(&mix), rate, &ctl())
        .unwrap()
        .unwrap();
    assert_eq!(st[0].len(), 1, "mono in, mono out");
    let gain = |est: &[f32], src: &[f32]| snr(est, src) - snr(&mix, src);
    let (gv, gb) = (gain(&st[0][0], &voc), gain(&st[2][0], &bass));
    assert!(gv > 20.0 && gb > 20.0, "vocals {gv:.1} dB, bass {gb:.1} dB");
    assert_eq!(
        best_lag(
            &bass[n / 2..n / 2 + 4000],
            &st[2][0][n / 2..n / 2 + 4000],
            50
        ),
        0
    );
}

#[test]
fn a_cancelled_or_paused_split_stops() {
    let m = model(
        (0..4)
            .map(|_| Box::new(Flat(0.0)) as Box<dyn Net>)
            .collect(),
    );
    let c = ctl();
    c.cancel.store(true, Ordering::Relaxed);
    let x = sine(44100 * 5, 44100, 100.0, 0.5);
    assert!(separate(&m, std::slice::from_ref(&x), 44100, &c)
        .unwrap()
        .is_none());
    // Paused, then cancelled from another thread: it waits, then stops.
    let c = std::sync::Arc::new(ctl());
    c.pause.store(true, Ordering::Relaxed);
    let c2 = c.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(
            c2.progress.load(Ordering::Relaxed),
            0,
            "nothing done while paused"
        );
        c2.cancel.store(true, Ordering::Relaxed);
    });
    assert!(separate(&m, &[x], 44100, &c).unwrap().is_none());
    h.join().unwrap();
}

#[test]
fn the_stems_are_written_as_media_files_of_the_range() {
    let dir = std::env::temp_dir().join(format!("nirudaw-stems-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let x = sine(48000 * 6, 48000, 440.0, 0.5);
    crate::engine::media::write_wav_f32(&dir.join("media/take.wav"), 48000, &[&x]).unwrap();
    let m = model(
        (0..4)
            .map(|_| Box::new(Flat(0.0)) as Box<dyn Net>)
            .collect(),
    );
    let r = Req {
        dir: dir.clone(),
        file: "media/take.wav".into(),
        from: 48000,
        to: 48000 * 4,
        kind: Kind::Four,
        name: "Guitar Take!".into(),
    };
    let st = run_with(&r, &m, &ctl()).unwrap().unwrap();
    assert_eq!(st.len(), 4);
    assert_eq!(st[0].file, "media/guitar-take-vocals.wav");
    assert_eq!(st[3].source, "OTHER");
    let mut sum = vec![0f32; 48000 * 3];
    for s in &st {
        assert_eq!(s.frames, 48000 * 3);
        let md = crate::engine::media::Media::open(&dir.join(&s.file)).unwrap();
        assert_eq!((md.frames, md.channels, md.rate), (48000 * 3, 1, 48000));
        for (i, v) in sum.iter_mut().enumerate() {
            *v += md.sample(i as u64, 0);
        }
    }
    for i in (0..sum.len()).step_by(101) {
        assert!((sum[i] - x[48000 + i]).abs() < 1e-5);
    }
    // A second split does not overwrite the first.
    let st2 = run_with(&r, &m, &ctl()).unwrap().unwrap();
    assert_eq!(st2[0].file, "media/guitar-take-vocals-2.wav");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_memory_guess_grows_with_the_length() {
    let a = memory_need(Kind::Four, 48000 * 60, 48000, 2);
    let b = memory_need(Kind::Four, 48000 * 240, 48000, 2);
    assert!(b > a && b < 2_500_000_000, "{a} {b}");
    assert!(memory_need(Kind::Five, 48000 * 240, 48000, 2) > b);
    assert!(time_guess(240.0, 4) < time_guess(240.0, 1));
}

#[test]
fn the_models_folder_follows_the_environment() {
    // Only read here (the variable is set for the real-model tests).
    let d = models_dir();
    assert!(d.ends_with("nirudaw/models") || std::env::var_os("NIRUDAW_STEMS_DIR").is_some());
    assert!(model_dir(Kind::Five).ends_with("spleeter-5stems"));
}

// ---------------------------------------------------------------- the model

fn real(k: Kind) -> Option<Model> {
    if !installed(k) {
        eprintln!("{} not installed: skipped", k.spec().id);
        return None;
    }
    Some(load(k).expect("the model loads"))
}

fn read_f32(p: &std::path::Path) -> Vec<f32> {
    std::fs::read(p)
        .unwrap()
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

#[test]
fn the_nets_match_tensorflow() {
    let Some(refdir) = std::env::var_os("NIRUDAW_STEMS_REF").map(std::path::PathBuf::from) else {
        eprintln!("NIRUDAW_STEMS_REF not set: skipped");
        return;
    };
    for (k, j, sub) in [(Kind::Four, 0, "ref4"), (Kind::Five, 1, "ref5")] {
        let Some(m) = real(k) else { continue };
        let x = read_f32(&refdir.join(sub).join("input.f32"));
        let want = read_f32(&refdir.join(sub).join("logits.f32"));
        let input = Tensor {
            t: 64,
            f: 1024,
            c: 2,
            d: x,
        };
        let got = m.nets[j].logits(&input, 4, &mut || true).unwrap();
        let mut worst = 0f32;
        for (a, b) in got.d.iter().zip(&want) {
            worst = worst.max((a - b).abs() / (1.0 + b.abs()));
        }
        eprintln!("{sub}: worst relative difference {worst:e}");
        assert!(worst < 2e-3, "{sub}: {worst}");
    }
}

/// A synthetic song: a kick and hats, a bass line, a sung-like line
/// (a pulse train through vowel formants, vibrato), pad chords.
pub fn synthetic_song(rate: u32, secs: f64) -> [Vec<f32>; 4] {
    let n = (rate as f64 * secs) as usize;
    let sr = rate as f64;
    let tau = std::f64::consts::TAU;
    let beat = 0.5; // 120 BPM
    let mut drums = vec![0f32; n];
    let mut bass = vec![0f32; n];
    let mut voc = vec![0f32; n];
    let mut pad = vec![0f32; n];
    let mut seed = 1u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f64 / (1u32 << 24) as f64 - 0.5
    };
    let mut hp = (0.0, 0.0);
    let roots = [55.0, 43.65, 49.0, 41.2];
    // Formant resonators (two-pole) for "a" and "o".
    let mut fs = [(0.0f64, 0.0f64); 3];
    let mut phase = 0.0f64;
    for i in 0..n {
        let t = i as f64 / sr;
        let bt = t / beat;
        let in_beat = (bt.fract()) * beat;
        // Kick on every beat: a falling sine.
        let kf = 50.0 + 90.0 * (-in_beat * 30.0).exp();
        let kick = (tau * kf * in_beat).sin() * (-in_beat * 9.0).exp();
        // Hats on the off-beats: high-passed noise.
        let off = ((bt + 0.5).fract()) * beat;
        let w = noise();
        let h = w - hp.0;
        hp = (w, h);
        let hat = h * (-off * 60.0).exp() * 0.5;
        // Snare on 2 and 4.
        let bar = bt / 4.0;
        let sn_t = ((bt - 1.0) / 2.0).fract() * 2.0 * beat;
        let snare = (noise() * 0.6 + 0.4 * (tau * 190.0 * sn_t).sin()) * (-sn_t * 18.0).exp();
        drums[i] = (0.7 * kick + hat + 0.5 * snare) as f32 * 0.6;
        // Bass: the chord's root in eighths, a soft square.
        let root = roots[(bar as usize) % 4];
        let e = ((bt * 2.0).fract()) * beat / 2.0;
        let sq = (tau * root * t).sin() + (tau * 2.0 * root * t).sin() * 0.3;
        bass[i] = (sq * (0.4 + 0.6 * (-e * 6.0).exp()) * 0.35) as f32;
        // Pads: the chord an octave and a fifth up, slow.
        let p = (tau * root * 4.0 * t).sin()
            + (tau * root * 6.0 * t).sin()
            + (tau * root * 5.04 * t).sin();
        pad[i] = (p * 0.06) as f32;
        // The voice: phrases of two bars, a pulse train at a melody.
        let mel = [220.0, 246.9, 261.6, 293.7, 261.6, 246.9, 220.0, 196.0][(bt as usize) % 8];
        let sing = (bar % 2.0) < 1.6;
        let f0 = mel * (1.0 + 0.01 * (tau * 5.5 * t).sin());
        phase += f0 / sr;
        let pulse = if phase >= 1.0 {
            phase -= 1.0;
            1.0
        } else {
            0.0
        };
        let vowel = if (bt as usize) % 2 == 0 {
            [700.0, 1200.0, 2600.0]
        } else {
            [450.0, 800.0, 2830.0]
        };
        let mut y = 0.0;
        for (k, st) in fs.iter_mut().enumerate() {
            let rr: f64 = 0.995;
            let c = 2.0 * rr * (tau * vowel[k] / sr).cos();
            let out = pulse + c * st.0 - rr * rr * st.1;
            *st = (out, st.0);
            y += out * [1.0, 0.5, 0.25][k];
        }
        voc[i] = if sing { (y * 0.02) as f32 } else { 0.0 };
    }
    [voc, drums, bass, pad]
}

#[test]
fn the_model_separates_a_synthetic_song() {
    let Some(m) = real(Kind::Four) else { return };
    let rate = 44100;
    let [voc, drums, bass, pad] = synthetic_song(rate, 30.0);
    let mix: Vec<f32> = (0..voc.len())
        .map(|i| voc[i] + drums[i] + bass[i] + pad[i])
        .collect();
    let c = ctl();
    c.threads.store(default_threads(), Ordering::Relaxed);
    let t0 = std::time::Instant::now();
    let st = separate(&m, &[mix.clone(), mix.clone()], rate, &c)
        .unwrap()
        .unwrap();
    let took = t0.elapsed().as_secs_f64();
    let gain = |est: &[f32], src: &[f32]| snr(est, src) - snr(&mix, src);
    let g = [
        gain(&st[0][0], &voc),
        gain(&st[1][0], &drums),
        gain(&st[2][0], &bass),
        gain(&st[3][0], &pad),
    ];
    eprintln!(
        "30 s in {took:.1} s; gain over the mix: vocals {:.1} dB, drums {:.1} dB, bass {:.1} dB, other {:.1} dB",
        g[0], g[1], g[2], g[3]
    );
    assert!(g[1] > 3.0 && g[2] > 3.0, "drums and bass separate: {g:?}");
    // In time with the source: the hats and snare's edges (differences)
    // line up to the sample.
    let n = mix.len();
    let d = |x: &[f32]| x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<f32>>();
    let (a, b) = (
        d(&drums[n / 2..n / 2 + 22050]),
        d(&st[1][0][n / 2..n / 2 + 22050]),
    );
    assert_eq!(best_lag(&a, &b, 64), 0);
}

/// `NIRUDAW_STEMS_SONG=FILE` writes the synthetic song (4 minutes, 48 kHz
/// stereo) for timing `nirudaw stems split`.
#[test]
fn write_the_synthetic_song() {
    let Some(p) = std::env::var_os("NIRUDAW_STEMS_SONG") else {
        return;
    };
    let [voc, drums, bass, pad] = synthetic_song(48000, 240.0);
    let l: Vec<f32> = (0..voc.len())
        .map(|i| voc[i] + drums[i] + bass[i] * 0.9 + pad[i] * 1.2)
        .collect();
    let r: Vec<f32> = (0..voc.len())
        .map(|i| voc[i] + drums[i] * 0.9 + bass[i] + pad[i] * 0.8)
        .collect();
    crate::engine::media::write_wav_f32(std::path::Path::new(&p), 48000, &[&l, &r]).unwrap();
}
