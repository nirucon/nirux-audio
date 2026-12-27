//! 1.8.0 strips and master (tests only): test signals and a plain render
//! of a plugin chain, to check the factory strips and master presets make
//! sound, never clip and keep their level.
use crate::templates::TSlot;

pub const RATE: f32 = 48000.0;
const BLOCK: usize = 512;

/// A small repeatable random generator.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(6364136223846793005).wrapping_add(1))
    }
    pub fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

/// `secs` of stereo pink noise (Paul Kellet's filter) scaled to about
/// `rms_db` dBFS RMS.
pub fn pink(secs: f32, rms_db: f32, seed: u64) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
    for (ch, o) in out.iter_mut().enumerate() {
        let mut g = Rng::new(seed + ch as u64 * 7919);
        let mut b = [0.0f32; 7];
        for x in o.iter_mut() {
            let w = g.next();
            b[0] = 0.99886 * b[0] + w * 0.0555179;
            b[1] = 0.99332 * b[1] + w * 0.0750759;
            b[2] = 0.96900 * b[2] + w * 0.153852;
            b[3] = 0.86650 * b[3] + w * 0.3104856;
            b[4] = 0.55000 * b[4] + w * 0.5329522;
            b[5] = -0.7616 * b[5] - w * 0.0168980;
            *x = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
            b[6] = w * 0.115926;
        }
    }
    let [mut l, mut r] = out;
    scale_rms(&mut l, &mut r, rms_db);
    (l, r)
}

fn scale_rms(l: &mut [f32], r: &mut [f32], rms_db: f32) {
    let ms: f64 = l
        .iter()
        .chain(r.iter())
        .map(|x| (*x as f64) * (*x as f64))
        .sum::<f64>()
        / (l.len() + r.len()).max(1) as f64;
    let g = 10f32.powf(rms_db / 20.0) / (ms.sqrt() as f32).max(1e-9);
    for x in l.iter_mut().chain(r.iter_mut()) {
        *x *= g;
    }
}

/// A one-pole low pass state.
struct Lp(f32, f32);

impl Lp {
    fn new(hz: f32) -> Lp {
        Lp(1.0 - (-2.0 * std::f32::consts::PI * hz / RATE).exp(), 0.0)
    }
    fn run(&mut self, x: f32) -> f32 {
        self.1 += self.0 * (x - self.1);
        self.1
    }
}

/// A two-pole resonator (a formant).
struct Res {
    a1: f32,
    a2: f32,
    g: f32,
    y1: f32,
    y2: f32,
}

impl Res {
    fn new(hz: f32, bw: f32) -> Res {
        let r = (-std::f32::consts::PI * bw / RATE).exp();
        let w = 2.0 * std::f32::consts::PI * hz / RATE;
        Res {
            a1: 2.0 * r * w.cos(),
            a2: -r * r,
            g: 1.0 - r,
            y1: 0.0,
            y2: 0.0,
        }
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.g * x + self.a1 * self.y1 + self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// A rough sung or screamed voice: a glottal pulse train at 110 to 220 Hz
/// with vibrato through three formants, in syllables, with breath noise
/// (`noisy` for a scream: much more noise and grit).
pub fn voice(secs: f32, rms_db: f32, noisy: bool) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let mut g = Rng::new(11);
    let mut f = [
        Res::new(650.0, 90.0),
        Res::new(1100.0, 110.0),
        Res::new(2600.0, 160.0),
    ];
    let mut ph = 0.0f32;
    let mut out = vec![0.0f32; n];
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE;
        let note = [146.8, 164.8, 130.8, 110.0][(t / 0.6) as usize % 4];
        let hz = note * (1.0 + 0.012 * (2.0 * std::f32::consts::PI * 5.5 * t).sin());
        ph += hz / RATE;
        if ph >= 1.0 {
            ph -= 1.0;
        }
        let pulse = if ph < 0.4 {
            (std::f32::consts::PI * ph / 0.4).sin()
        } else {
            0.0
        };
        let syl = ((t % 0.6) / 0.6 * std::f32::consts::PI)
            .sin()
            .max(0.0)
            .sqrt();
        let breath = g.next() * if noisy { 0.6 } else { 0.05 };
        let mut src = pulse + breath;
        if noisy {
            src = (src * 3.0).tanh();
        }
        let y = f[0].run(src) + 0.6 * f[1].run(src) + 0.3 * f[2].run(src);
        *o = y * syl;
    }
    let mut r = out.clone();
    let mut l = out;
    scale_rms(&mut l, &mut r, rms_db);
    (l, r)
}

/// A distorted power chord (as NIRURIG would give), one strum a bar.
pub fn guitar(secs: f32, rms_db: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let mut g = Rng::new(5);
    let mut lp = Lp::new(4500.0);
    let mut phs = [0.0f32; 3];
    let freqs = [82.4, 123.5, 164.8];
    let mut l = vec![0.0f32; n];
    for (i, o) in l.iter_mut().enumerate() {
        let t = i as f32 / RATE;
        let mut s = 0.0;
        for (k, p) in phs.iter_mut().enumerate() {
            *p += freqs[k] * (1.0 + 0.001 * k as f32) / RATE;
            *p -= p.floor();
            s += 2.0 * *p - 1.0;
        }
        let env = 0.4 + 0.6 * (-(t % 2.0) * 1.5).exp();
        let x = ((s * 4.0 + g.next() * 0.05) * env).tanh();
        *o = lp.run(x);
    }
    let mut r = l.clone();
    // A second take, a little apart (a doubled wall).
    let d = (0.012 * RATE) as usize;
    for i in (d..n).rev() {
        r[i] = r[i - d];
    }
    scale_rms(&mut l, &mut r, rms_db);
    (l, r)
}

/// A bass line: a low pass saw on E1 and A1.
pub fn bass(secs: f32, rms_db: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let mut lp = Lp::new(900.0);
    let mut ph = 0.0f32;
    let mut l = vec![0.0f32; n];
    for (i, o) in l.iter_mut().enumerate() {
        let t = i as f32 / RATE;
        let hz = if (t / 1.0) as usize % 2 == 0 {
            41.2
        } else {
            55.0
        };
        ph += hz / RATE;
        ph -= ph.floor();
        let env = 0.5 + 0.5 * (-(t % 0.5) * 4.0).exp();
        *o = lp.run((2.0 * ph - 1.0) * env);
    }
    let mut r = l.clone();
    scale_rms(&mut l, &mut r, rms_db);
    (l, r)
}

/// A drum loop at 120 BPM: kick on 1 and 3, snare on 2 and 4, hats.
pub fn drums(secs: f32, rms_db: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let mut g = Rng::new(3);
    let beat = (0.5 * RATE) as usize;
    let mut l = vec![0.0f32; n];
    for (i, o) in l.iter_mut().enumerate() {
        let k = i % (beat * 2);
        let b = (i / beat) % 2;
        let t = (i % beat) as f32 / RATE;
        let mut x = 0.0;
        if b == 0 {
            let f = 50.0 + 120.0 * (-t * 30.0).exp();
            x += (2.0 * std::f32::consts::PI * f * t).sin() * (-t * 8.0).exp();
        } else {
            x += (g.next() * 0.7 + 0.5 * (2.0 * std::f32::consts::PI * 190.0 * t).sin())
                * (-t * 18.0).exp();
        }
        let h = (k % (beat / 2)) as f32 / RATE;
        x += g.next() * 0.15 * (-h * 60.0).exp();
        *o = x;
    }
    let mut r = l.clone();
    scale_rms(&mut l, &mut r, rms_db);
    (l, r)
}

/// A kick alone (`snare`: a snare alone) at 120 BPM, on every beat.
pub fn hit(secs: f32, rms_db: f32, snare: bool) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let mut g = Rng::new(17);
    let beat = (0.5 * RATE) as usize;
    let mut l = vec![0.0f32; n];
    for (i, o) in l.iter_mut().enumerate() {
        let t = (i % beat) as f32 / RATE;
        *o = if snare {
            (g.next() * 0.7 + 0.5 * (2.0 * std::f32::consts::PI * 190.0 * t).sin())
                * (-t * 18.0).exp()
        } else {
            let f = 50.0 + 120.0 * (-t * 30.0).exp();
            (2.0 * std::f32::consts::PI * f * t).sin() * (-t * 8.0).exp()
        };
    }
    let mut r = l.clone();
    scale_rms(&mut l, &mut r, rms_db);
    (l, r)
}

/// A pad: detuned saws on a minor chord, slow swell.
pub fn pad(secs: f32, rms_db: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let mut lp = [Lp::new(1800.0), Lp::new(1800.0)];
    let freqs = [110.0, 130.8, 164.8, 220.0];
    let mut ph = [[0.0f32; 4]; 2];
    let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
    for (ch, o) in out.iter_mut().enumerate() {
        for (i, x) in o.iter_mut().enumerate() {
            let t = i as f32 / RATE;
            let env = (t / 1.0).min(1.0);
            let mut s = 0.0;
            for (k, p) in ph[ch].iter_mut().enumerate() {
                let det = 1.0 + if ch == 0 { -0.003 } else { 0.003 } * (k as f32 + 1.0);
                *p += freqs[k] * det / RATE;
                *p -= p.floor();
                s += 2.0 * *p - 1.0;
            }
            *x = lp[ch].run(s * 0.25 * env);
        }
    }
    let [mut l, mut r] = out;
    scale_rms(&mut l, &mut r, rms_db);
    (l, r)
}

/// A short test mix: guitars, bass, drums and a voice.
pub fn mix(secs: f32, rms_db: f32) -> (Vec<f32>, Vec<f32>) {
    let parts = [
        guitar(secs, -20.0),
        bass(secs, -20.0),
        drums(secs, -19.0),
        voice(secs, -22.0, false),
    ];
    let n = parts[0].0.len();
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    for (pl, pr) in &parts {
        for i in 0..n {
            l[i] += pl[i];
            r[i] += pr[i];
        }
    }
    scale_rms(&mut l, &mut r, rms_db);
    (l, r)
}

/// A sine of `hz` at `peak_db` dBFS.
pub fn sine(secs: f32, hz: f32, peak_db: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * RATE) as usize;
    let a = 10f32.powf(peak_db / 20.0);
    let l: Vec<f32> = (0..n)
        .map(|i| a * (2.0 * std::f32::consts::PI * hz * i as f32 / RATE).sin())
        .collect();
    (l.clone(), l)
}

/// `l`, `r` through the plugins `chain` (fresh instances, offline, 120
/// BPM playing), with their latency taken off the front.
pub fn render(chain: &[TSlot], l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
    use niruaudio::plugin::Transport;
    let mut slots: Vec<Box<dyn crate::plugins::Slot>> = chain
        .iter()
        .filter(|s| !s.bypass)
        .map(|s| {
            crate::plugins::find(&s.plugin)
                .unwrap_or_else(|| panic!("no plugin {}", s.plugin))
                .instantiate(&s.state, RATE, BLOCK)
        })
        .collect();
    let lat: usize = slots.iter().map(|s| s.latency() as usize).sum();
    let total = l.len() + lat;
    let mut ol = vec![0.0f32; total];
    let mut or = vec![0.0f32; total];
    ol[..l.len()].copy_from_slice(l);
    or[..r.len()].copy_from_slice(r);
    let mut at = 0;
    while at < total {
        let n = BLOCK.min(total - at);
        let beats = at as f64 / RATE as f64 * 2.0;
        let tr = Transport {
            offline: true,
            playing: true,
            tempo: 120.0,
            beats: Some(beats),
            tsig: Some((4, 4)),
            bar_start: Some((beats / 4.0).floor() * 4.0),
        };
        for s in slots.iter_mut() {
            s.process(&mut ol[at..at + n], &mut or[at..at + n], &[], tr, &[]);
        }
        at += n;
    }
    ol.drain(..lat);
    or.drain(..lat);
    (ol, or)
}

/// The numbers of a render: integrated loudness, true peak, sample peak
/// and the spectrum's tilt (the top three bands against the low three,
/// dB).
#[derive(Clone, Copy, Debug)]
pub struct Num {
    pub lufs: f32,
    pub tp: f32,
    pub peak: f32,
    pub tilt: f32,
    pub finite: bool,
}

pub fn num(l: &[f32], r: &[f32]) -> Num {
    let s = crate::assist::measure::stats(l, r, RATE as u32);
    let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
    let b = &s.bands;
    let tilt = if b.len() >= 8 {
        (b[5] + b[6] + b[7]) / 3.0 - (b[0] + b[1] + b[2]) / 3.0
    } else {
        0.0
    };
    Num {
        lufs: s.lufs,
        tp: s.true_peak,
        peak: 20.0 * peak.max(1e-9).log10(),
        tilt,
        finite: l.iter().chain(r.iter()).all(|x| x.is_finite()),
    }
}

/// Total harmonic distortion of a sine of `hz` in `x` (harmonics 2 to 9
/// against the fundamental, %), measured on the last half.
pub fn thd(x: &[f32], hz: f32) -> f32 {
    let x = &x[x.len() / 2..];
    let mag = |f: f32| {
        // Goertzel with a Hann window.
        let n = x.len();
        let w = 2.0 * std::f64::consts::PI * f as f64 / RATE as f64;
        let c = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let win = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
            let s = *v as f64 * win + c * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt()
    };
    let f0 = mag(hz).max(1e-12);
    let h: f64 = (2..10)
        .map(|k| k as f32 * hz)
        .filter(|f| *f < RATE / 2.0 - 1000.0)
        .map(|f| mag(f).powi(2))
        .sum();
    (h.sqrt() / f0 * 100.0) as f32
}

// 1.9.0 outboard
/// The tests that render NIRURACK take turns: the rack's catalog folders
/// are one for the whole process.
static RACK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The packs folder with the real `nirurack-outboard` pack for the tests
/// that play it (`NIRURACK_TEST_PACKS`: a folder holding
/// `nirurack-outboard/`, never in git). None: those tests say so and pass.
pub fn real_packs() -> Option<std::path::PathBuf> {
    let d = std::path::PathBuf::from(std::env::var_os("NIRURACK_TEST_PACKS")?);
    d.join("nirurack-outboard")
        .join("captures.toml")
        .is_file()
        .then_some(d)
}

/// Hold the rack's catalog for a test: the real packs (`packs`), or an
/// empty folder (no unit installed, what CI sees). Every test that renders
/// a NIRURACK takes this.
pub fn rack_roots(packs: Option<&std::path::Path>) -> std::sync::MutexGuard<'static, ()> {
    let g = RACK.lock().unwrap_or_else(|e| e.into_inner());
    let empty = std::env::temp_dir().join(format!("nirudaw-no-rack-{}", std::process::id()));
    nirurack::catalog::set_roots(nirurack::catalog::Roots {
        packs: Some(
            packs
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| empty.join("packs")),
        ),
        user: Some(empty.join("user")),
    });
    g
}

/// FNV-1a of `text` (a fingerprint the tests keep).
pub fn fnv(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The same audio, bit for bit.
pub fn same(a: &(Vec<f32>, Vec<f32>), b: &(Vec<f32>, Vec<f32>)) -> bool {
    let eq = |x: &[f32], y: &[f32]| {
        x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits())
    };
    eq(&a.0, &b.0) && eq(&a.1, &b.1)
}
