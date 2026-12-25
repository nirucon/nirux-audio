//! The loader thread and its hand-off to the audio thread.
//!
//! It watches the pads' sample slots: it decodes what changed (up to four
//! layers a pad), trims the silence at both ends, levels each layer, mixes
//! it to mono, makes a reversed copy and hands it over with `try_lock`;
//! the audio thread hands the old audio back so it is freed here, never
//! on the audio thread. It also keeps what the editor shows of each pad:
//! the layers' names, which files are missing, and a waveform (of the
//! sample, or of the synthesized sound rendered offline).
use crate::engine::{sget, sset};
use crate::models::{self, decay_scale, Strike, MODEL_COUNT, RING_S};
use crate::params::*;
use niruaudio::engines::beat::inst::Inst;
use niruaudio::shared::Shared;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// A pad's sample: its layers one after another (`spans`), mono, at the
/// file's rate, and the same reversed layer by layer.
#[derive(Default)]
pub struct PadSample {
    pub fwd: Vec<f32>,
    pub rev: Vec<f32>,
    pub spans: Vec<(usize, usize)>,
    pub rate: f32,
}

pub type SampleRef = Option<Arc<PadSample>>;

/// Old samples waiting to be freed off the audio thread.
pub const TRASH: usize = 16;

pub struct Hand {
    inbox: Mutex<[Option<SampleRef>; PADS]>,
    trash: Mutex<[Option<Arc<PadSample>>; TRASH]>,
    pub stop: AtomicBool,
    /// The strings generation whose pad samples are all in the inbox (an
    /// offline render waits for it, 1.6.3).
    pub settled: niruaudio::settle::Settled,
    /// A loader thread serves this hand (`spawn`): only then does an
    /// offline render wait for it.
    pub served: AtomicBool,
}

impl Default for Hand {
    fn default() -> Self {
        Self::new()
    }
}

impl Hand {
    pub fn new() -> Self {
        Hand {
            inbox: Mutex::new(Default::default()),
            trash: Mutex::new(Default::default()),
            stop: AtomicBool::new(false),
            settled: niruaudio::settle::Settled::new(),
            served: AtomicBool::new(false),
        }
    }

    /// The loader puts a new sample for pad `p`.
    pub fn put(&self, p: usize, s: SampleRef) {
        if let Some(mut ib) = lock_soft(&self.inbox) {
            ib[p] = Some(s);
        }
    }

    /// Audio thread: swap in new samples with `swap(pad, new) -> old`;
    /// the old goes to the trash (kept in `keep` when the trash is busy).
    pub fn poll(
        &self,
        keep: &mut [Option<Arc<PadSample>>; TRASH],
        mut swap: impl FnMut(usize, SampleRef) -> SampleRef,
    ) {
        if let Ok(mut ib) = self.inbox.try_lock() {
            for (p, slot) in ib.iter_mut().enumerate() {
                if let Some(new) = slot.take() {
                    if let Some(old) = swap(p, new) {
                        if let Some(k) = keep.iter_mut().find(|k| k.is_none()) {
                            *k = Some(old);
                        } else {
                            // Never free on the audio thread.
                            std::mem::forget(old);
                        }
                    }
                }
            }
        }
        if keep.iter().any(|k| k.is_some()) {
            if let Ok(mut tr) = self.trash.try_lock() {
                for k in keep.iter_mut() {
                    if k.is_some() {
                        if let Some(free) = tr.iter_mut().find(|x| x.is_none()) {
                            *free = k.take();
                        }
                    }
                }
            }
        }
    }

    fn empty_trash(&self) {
        if let Some(mut tr) = lock_soft(&self.trash) {
            for x in tr.iter_mut() {
                *x = None;
            }
        }
    }
}

/// Lock a mutex the audio thread shares, from another thread, without
/// ever waiting in the kernel (see NIRU 4T DARKNESS's loader).
pub fn lock_soft<T>(m: &Mutex<T>) -> Option<std::sync::MutexGuard<'_, T>> {
    loop {
        match m.try_lock() {
            Ok(g) => return Some(g),
            Err(std::sync::TryLockError::Poisoned(_)) => return None,
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_micros(100))
            }
        }
    }
}

/// The waveform's columns.
pub const WAVE_COLS: usize = 240;

/// What the editor shows of one pad.
#[derive(Clone, Default)]
pub struct PadInfo {
    /// The layers' files ("" none) and names.
    pub files: [String; LAYERS],
    pub names: [String; LAYERS],
    /// A layer's file could not be found (or read: the reason).
    pub missing: [Option<String>; LAYERS],
    /// Peak per column, 0..1, of the first layer or the synthesized hit.
    pub wave: Vec<f32>,
    /// The waveform's length in seconds.
    pub wave_s: f32,
    pub loading: bool,
}

impl PadInfo {
    pub fn layers(&self) -> usize {
        self.files.iter().filter(|f| !f.is_empty()).count()
    }
    pub fn any_missing(&self) -> bool {
        self.missing.iter().any(Option::is_some)
    }
}

/// Every instance's pad information, found by its `Shared`.
type Registry = Vec<(Weak<Shared>, Arc<Mutex<[PadInfo; PADS]>>)>;
static REGISTRY: Mutex<Registry> = Mutex::new(Vec::new());

/// The pad information of the instance that owns `shared`.
pub fn info_for(shared: &Shared) -> Option<Arc<Mutex<[PadInfo; PADS]>>> {
    let mut reg = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    reg.retain(|(w, _)| w.strong_count() > 0);
    reg.iter()
        .find(|(w, _)| std::ptr::eq(w.as_ptr(), shared))
        .map(|(_, i)| i.clone())
}

/// One pad's information (a copy), for the editor.
pub fn pad_info(shared: &Shared, p: usize) -> PadInfo {
    info_for(shared)
        .and_then(|i| i.lock().ok().map(|g| g[p.min(PADS - 1)].clone()))
        .unwrap_or_default()
}

fn register(shared: &Arc<Shared>) -> Arc<Mutex<[PadInfo; PADS]>> {
    let info = Arc::new(Mutex::new(Default::default()));
    let mut reg = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    reg.retain(|(w, _)| w.strong_count() > 0);
    reg.push((Arc::downgrade(shared), info.clone()));
    info
}

/// Trim, level and mix to mono one decoded layer. None when silent.
pub fn prepare(ch: &[Vec<f32>]) -> Option<Vec<f32>> {
    let n = ch.iter().map(Vec::len).min()?;
    if n == 0 {
        return None;
    }
    let k = 1.0 / ch.len() as f32;
    let mut x: Vec<f32> = (0..n)
        .map(|i| ch.iter().map(|c| c[i]).sum::<f32>() * k)
        .collect();
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak < 1e-5 || !peak.is_finite() {
        return None;
    }
    // Trim: from just before the first sample over -48 dB of the peak to
    // the last over -66 dB.
    let on = peak * 0.004;
    let off = peak * 0.0005;
    let start = x.iter().position(|v| v.abs() > on).unwrap_or(0);
    let start = start.saturating_sub(16);
    let end = x
        .iter()
        .rposition(|v| v.abs() > off)
        .map_or(n, |e| (e + 1).min(n));
    let mut x: Vec<f32> = x.drain(start..end.max(start + 2)).collect();
    // Level: peaks to -3 dBFS, but loud dense files a little lower (by
    // their first 300 ms's RMS), so a pad lands near a synthesized one.
    let probe = x.len().min(14_400);
    let rms = (x[..probe].iter().map(|v| v * v).sum::<f32>() / probe.max(1) as f32).sqrt();
    let crest = peak / rms.max(1e-6);
    let mut g = 0.708 / peak;
    if crest < 4.0 {
        g *= (crest / 4.0).max(0.45);
    }
    for v in x.iter_mut() {
        *v *= g;
    }
    // Fades: 1 ms in (only when the start was cut), 8 ms out.
    let fi = if start > 0 { 48.min(x.len() / 4) } else { 0 };
    for (i, v) in x.iter_mut().take(fi).enumerate() {
        *v *= i as f32 / fi as f32;
    }
    let fo = 384.min(x.len() / 4);
    let len = x.len();
    for i in 0..fo {
        x[len - 1 - i] *= i as f32 / fo as f32;
    }
    Some(x)
}

/// Bring a layer to `rate` (layers of other rates are resampled).
fn to_rate(x: Vec<f32>, from: u32, rate: u32) -> Vec<f32> {
    if from == rate {
        x
    } else {
        niruaudio::samplekit::resample(&x, from as f32, rate as f32)
    }
}

/// The peak per column of `x`.
fn columns(x: &[f32]) -> Vec<f32> {
    let mut w = vec![0.0f32; WAVE_COLS];
    if x.is_empty() {
        return w;
    }
    for (c, o) in w.iter_mut().enumerate() {
        let a = c * x.len() / WAVE_COLS;
        let b = ((c + 1) * x.len() / WAVE_COLS).max(a + 1).min(x.len());
        *o = x[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    }
    let top = w.iter().fold(0.0f32, |m, v| m.max(*v)).max(1e-6);
    for o in w.iter_mut() {
        *o = (*o / top).sqrt();
    }
    w
}

/// Decode a pad's layers. (sample, info's files/names/missing/wave).
pub fn load_pad(shared: &Shared, p: usize) -> (SampleRef, PadInfo) {
    let mut info = PadInfo::default();
    let mut layers: Vec<(Vec<f32>, u32)> = Vec::new();
    for l in 0..LAYERS {
        let raw = shared.string(str_slot(p, l));
        if raw.is_empty() {
            continue;
        }
        let path = niruaudio::preset::resolve_path(&raw, None);
        info.files[l] = path.clone();
        info.names[l] = niruaudio::samplekit::auto_name(&path, false).unwrap_or_else(|| {
            Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        match niruaudio::audiofile::decode(Path::new(&path)) {
            Ok((ch, rate)) => match prepare(&ch) {
                Some(x) => {
                    if let Some((size, hash)) = niruaudio::samplekit::file_sig(Path::new(&path)) {
                        shared.data_set(sig_word(p, l), size);
                        shared.data_set(sig_word(p, l) + 1, hash);
                    }
                    layers.push((x, rate.max(1)));
                }
                None => info.missing[l] = Some("silent".into()),
            },
            Err(e) => info.missing[l] = Some(e),
        }
    }
    if layers.is_empty() {
        return (None, info);
    }
    let rate = layers[0].1;
    let mut fwd = Vec::new();
    let mut spans = Vec::new();
    for (k, (x, r)) in layers.into_iter().enumerate() {
        let x = to_rate(x, r, rate);
        if k == 0 {
            info.wave = columns(&x);
            info.wave_s = x.len() as f32 / rate as f32;
        }
        let a = fwd.len();
        fwd.extend_from_slice(&x);
        spans.push((a, fwd.len()));
        // A guard sample so the interpolation never reads the next layer.
        fwd.push(0.0);
    }
    let mut rev = fwd.clone();
    for &(a, b) in &spans {
        rev[a..b].reverse();
    }
    (
        Some(Arc::new(PadSample {
            fwd,
            rev,
            spans,
            rate: rate as f32,
        })),
        info,
    )
}

/// The waveform of a synthesized pad (rendered offline at a low rate).
pub fn model_wave(v: &[f32], p: usize) -> (Vec<f32>, f32) {
    let src = v[pp(p, P_SOURCE)] as usize;
    if src < SRC_FIRST_MODEL {
        return (Vec::new(), 0.0);
    }
    let m = (src - SRC_FIRST_MODEL).min(MODEL_COUNT - 1);
    let sr = 12_000.0;
    let tune = 2f32.powf(v[pp(p, P_PITCH)] / 12.0);
    let decay = decay_scale(v[pp(p, P_DECAY)]);
    let secs = (RING_S[m] * decay / tune.sqrt()).clamp(0.3, 8.0);
    let mut i = Inst::new(sr, 1);
    models::strike(
        &mut i,
        m,
        &Strike {
            tune,
            decay,
            tone: v[pp(p, P_TONE)] * 0.01,
            hard: 0.8,
            gain: 1.0,
            seed: 0x5eed,
        },
        sr,
    );
    let mut x = vec![0.0f32; (secs * sr) as usize];
    i.render(&mut x, &[]);
    if v[pp(p, P_REVERSE)] >= 0.5 {
        x.reverse();
    }
    (columns(&x), secs)
}

/// What decided a pad's waveform when the loader last looked.
#[derive(Clone, PartialEq, Default)]
struct Seen {
    files: [String; LAYERS],
    shape: [u32; 5],
}

fn shape(v: &[f32], p: usize) -> [u32; 5] {
    [
        v[pp(p, P_SOURCE)].to_bits(),
        v[pp(p, P_PITCH)].to_bits(),
        v[pp(p, P_DECAY)].to_bits(),
        v[pp(p, P_TONE)].to_bits(),
        v[pp(p, P_REVERSE)].to_bits(),
    ]
}

/// The loader thread: runs until `hand.stop`.
/// Start the loader thread for `hand` (None if no thread could be made).
pub fn spawn(shared: Arc<Shared>, hand: Arc<Hand>) -> Option<std::thread::JoinHandle<()>> {
    hand.served.store(true, Ordering::Release);
    let h2 = hand.clone();
    let t = std::thread::Builder::new()
        .name("nirupulse-loader".into())
        .spawn(move || run(shared, h2))
        .ok();
    if t.is_none() {
        hand.served.store(false, Ordering::Release);
    }
    t
}

pub fn run(shared: Arc<Shared>, hand: Arc<Hand>) {
    let info = register(&shared);
    let mut seen: [Option<Seen>; PADS] = Default::default();
    let mut tick = 0u32;
    while !hand.stop.load(Ordering::Acquire) {
        // Read first, so a change made meanwhile is never marked as done.
        let gen = shared.strings_gen.load(Ordering::Acquire);
        let v = shared.snapshot();
        let mut changed = false;
        for (p, s) in seen.iter_mut().enumerate() {
            let files: [String; LAYERS] = std::array::from_fn(|l| shared.string(str_slot(p, l)));
            let now = Seen {
                files: files.clone(),
                shape: shape(&v, p),
            };
            let old = s.clone().unwrap_or_default();
            if s.as_ref() == Some(&now) {
                continue;
            }
            *s = Some(now.clone());
            changed = true;
            let files_changed = old.files != now.files || old.shape == [0; 5];
            if files_changed {
                if let Ok(mut g) = info.lock() {
                    g[p].loading = files.iter().any(|f| !f.is_empty());
                }
                let (smp, mut pi) = load_pad(&shared, p);
                hand.put(p, smp);
                if v[pp(p, P_SOURCE)] as usize != SRC_SAMPLE || pi.wave.is_empty() {
                    let (w, secs) = model_wave(&v, p);
                    if !w.is_empty() {
                        pi.wave = w;
                        pi.wave_s = secs;
                    }
                }
                if let Ok(mut g) = info.lock() {
                    g[p] = pi;
                }
            } else if v[pp(p, P_SOURCE)] as usize != SRC_SAMPLE {
                let (w, secs) = model_wave(&v, p);
                if let Ok(mut g) = info.lock() {
                    g[p].wave = w;
                    g[p].wave_s = secs;
                }
            } else if old.shape[0] != now.shape[0] {
                // Back to the sample: its own waveform again.
                let (_, pi) = load_pad(&shared, p);
                if let Ok(mut g) = info.lock() {
                    g[p].wave = pi.wave;
                    g[p].wave_s = pi.wave_s;
                }
            }
        }
        hand.settled.mark(gen);
        if changed {
            let g = sget(&shared, crate::engine::scope::INFO_GEN);
            sset(&shared, crate::engine::scope::INFO_GEN, (g + 1.0) % 1e6);
            shared.wake();
        }
        tick = tick.wrapping_add(1);
        if tick % 8 == 0 {
            hand.empty_trash();
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    hand.empty_trash();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_trims_and_levels() {
        let mut x = vec![0.0f32; 4800];
        for (i, v) in x.iter_mut().enumerate().skip(1000).take(2000) {
            *v = 0.1 * (i as f32 * 0.05).sin() * (-((i - 1000) as f32) / 400.0).exp();
        }
        let y = prepare(&[x]).unwrap();
        assert!(y.len() < 2600, "{}", y.len());
        let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.708).abs() < 0.05, "{peak}");
        assert!(prepare(&[vec![0.0; 100]]).is_none());
        assert!(prepare(&[]).is_none());
    }

    #[test]
    fn columns_are_bounded() {
        let w = columns(&[0.5, -1.0, 0.25]);
        assert_eq!(w.len(), WAVE_COLS);
        assert!(w.iter().all(|v| (0.0..=1.0).contains(v)));
    }
}
