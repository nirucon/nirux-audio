//! Loading models and impulse responses off the audio thread, and handing
//! them over without locks: the loader builds everything (weights, state,
//! resamplers, FFT spectra, buffers), settles the model on silence, and
//! posts it in a mailbox the audio thread opens with `try_lock`. The audio
//! thread leaves the old one in the same mailbox; the loader drops it.
use crate::engines::nam::cab::{self, Convolver, Ir};
use crate::engines::nam::delay::Delay;
use crate::engines::nam::model::{self as nam, Arch, Net};
use crate::engines::nam::resample::{self, Pair};
use crate::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The longest block the engines process at once.
pub const MAXB: usize = 512;
/// Rate assumed for the reported latency (nearly every NAM model is 48 kHz).
pub const NOMINAL_RATE: u32 = 48000;

// Slots of `Shared::scope` the editor's display reads.
pub const S_MODEL: usize = 0; // 0 none, 1 loaded, 2 failed
pub const S_ARCH: usize = 1;
pub const S_RATE: usize = 2;
pub const S_LOUD: usize = 3; // NaN when the file does not say
pub const S_WEIGHTS: usize = 4;
pub const S_SIZE: usize = 5; // 1 standard, 2 lite, 3 feather, 4 nano, 5 A2
pub const S_EXTRA: usize = 6; // latency not reported to the host
pub const S_IR: usize = 7; // 0 none, 1 loaded, 2 failed
pub const S_IR_RATE: usize = 8;
pub const S_IR_LEN: usize = 9; // seconds
pub const S_IR_CH: usize = 10;
pub const S_GEN: usize = 11; // moves when the display must redraw
pub const S_WAVE: usize = 12;
pub const WAVE_BINS: usize = 96;
pub const SCOPE_LEN: usize = S_WAVE + WAVE_BINS;

pub const SIZE_NAMES: [&str; 6] = ["", "Standard", "Lite", "Feather", "Nano", "A2"];

/// A model ready to play at the host rate.
pub struct AmpEngine {
    nets: Vec<Net>,
    pairs: Vec<Pair>,
    pad: Vec<Delay>,
    pad_len: usize,
    /// Host samples from input to output.
    pub latency: usize,
    /// dB to bring the model to the -18 dB reference (0 when unknown).
    pub norm_db: f32,
    out: Vec<f32>,
}

impl AmpEngine {
    pub fn new(file: &nam::NamFile, host: f32) -> Result<AmpEngine, String> {
        let mut nets = Vec::new();
        for _ in 0..2 {
            let mut n = file.build()?;
            n.prewarm();
            nets.push(n);
        }
        let host_rate = host.round() as u32;
        let model_rate = file.sample_rate.round() as u32;
        let pairs = if host_rate != model_rate {
            (0..2)
                .map(|_| Pair::new(host_rate, model_rate, MAXB))
                .collect()
        } else {
            Vec::new()
        };
        let natural = resample::pair_latency(host_rate, model_rate);
        let reported = resample::pair_latency(host_rate, NOMINAL_RATE);
        let pad_len = reported.saturating_sub(natural);
        Ok(AmpEngine {
            nets,
            pairs,
            pad: (0..2).map(|_| Delay::new(pad_len)).collect(),
            pad_len,
            latency: natural + pad_len,
            norm_db: file
                .loudness
                .map(|l| (-18.0 - l as f32).clamp(-30.0, 30.0))
                .unwrap_or(0.0),
            out: vec![0.0; MAXB],
        })
    }

    /// Channel `c` (0 or 1) through the model, in place (n <= MAXB).
    pub fn process(&mut self, c: usize, x: &mut [f32]) {
        let n = x.len();
        let net = &mut self.nets[c];
        if let Some(p) = self.pairs.get_mut(c) {
            let k = p.down(x);
            net.process(&p.mid_in[..k], &mut p.mid_out[..k]);
            p.up(k, x);
        } else {
            net.process(x, &mut self.out[..n]);
            x.copy_from_slice(&self.out[..n]);
        }
        self.pad[c].run(self.pad_len, x);
    }
}

/// An impulse response ready to convolve at the host rate.
pub struct CabEngine {
    pub conv: Convolver,
}

struct Swap<T> {
    new: Option<Option<Box<T>>>,
    old: Option<Box<T>>,
}

/// One-way delivery of engines to the audio thread.
pub struct Mailbox<T> {
    slot: Mutex<Swap<T>>,
    pending: AtomicBool,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Mailbox {
            slot: Mutex::new(Swap {
                new: None,
                old: None,
            }),
            pending: AtomicBool::new(false),
        }
    }
}

impl<T> Mailbox<T> {
    /// Loader: deliver `v` (None: remove), replacing anything undelivered.
    pub fn post(&self, v: Option<Box<T>>) {
        let (stale, trash) = {
            let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            let stale = s.new.replace(v);
            (stale, s.old.take())
        };
        self.pending.store(true, Ordering::Release);
        drop(stale);
        drop(trash);
    }

    /// Loader: drop what the audio thread handed back.
    pub fn collect(&self) {
        let trash = self
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .old
            .take();
        drop(trash);
    }

    pub fn pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// Audio thread: hand back an engine for the loader to drop with its
    /// next delivery, never blocking or freeing. False (and `v` kept)
    /// when the slot is busy: try again later.
    pub fn give_back(&self, v: &mut Option<Box<T>>) -> bool {
        if v.is_none() {
            return true;
        }
        let Ok(mut s) = self.slot.try_lock() else {
            return false;
        };
        if s.old.is_some() {
            return false;
        }
        s.old = v.take();
        true
    }

    /// `give_back` that waits (a second at most) while the loader holds
    /// the slot: offline renders only, so the hand-back never depends on
    /// thread timing.
    pub fn give_back_wait(&self, v: &mut Option<Box<T>>) -> bool {
        let mut done = false;
        crate::settle::wait_for(Duration::from_secs(1), || {
            done = self.give_back(v);
            done
        });
        done
    }

    /// `take` that waits (a second at most) while the loader holds the
    /// slot or has not collected the last one: offline renders only, so
    /// a delivery is taken in the block it is first seen.
    pub fn take_wait(&self, cur: &mut Option<Box<T>>) -> bool {
        let mut took = false;
        crate::settle::wait_for(Duration::from_secs(1), || {
            if !self.pending() {
                return true;
            }
            took = self.take(cur);
            took
        });
        took
    }

    /// Audio thread: swap in a delivery, never blocking or freeing.
    /// Returns whether `cur` changed.
    pub fn take(&self, cur: &mut Option<Box<T>>) -> bool {
        if !self.pending() {
            return false;
        }
        let Ok(mut s) = self.slot.try_lock() else {
            return false;
        };
        if s.old.is_some() {
            return false; // the loader has not collected the last one yet
        }
        match s.new.take() {
            Some(v) => {
                s.old = std::mem::replace(cur, v);
                self.pending.store(false, Ordering::Release);
                true
            }
            None => {
                self.pending.store(false, Ordering::Release);
                false
            }
        }
    }
}

fn short(e: &str) -> String {
    let e = e.trim();
    if e.chars().count() > 34 {
        let s: String = e.chars().take(33).collect();
        format!("{s}.")
    } else {
        e.to_string()
    }
}

fn rate_text(r: f64) -> String {
    let k = r / 1000.0;
    if (k - k.round()).abs() < 0.01 {
        format!("{} kHz", k.round())
    } else {
        format!("{k:.1} kHz")
    }
}

fn bump(shared: &Shared) {
    let g = &shared.scope[S_GEN];
    g.set(g.get() + 1.0);
}

/// Read, check and build a model (on the loader thread).
pub fn load_model(path: &str, host: f32) -> Result<(nam::NamFile, AmpEngine), String> {
    let text = std::fs::read_to_string(path).map_err(|_| "cannot read model".to_string())?;
    let file = nam::parse_file(&text)?;
    let engine = AmpEngine::new(&file, host)?;
    Ok((file, engine))
}

/// Read, convert and prepare an impulse response (on the loader thread).
pub fn load_ir(
    path: &str,
    host: f32,
) -> Result<(crate::engines::nam::wav::Wav, Ir, CabEngine), String> {
    let bytes = std::fs::read(path).map_err(|_| "cannot read IR".to_string())?;
    let wav = crate::engines::nam::wav::parse(&bytes)?;
    let host_rate = host.round() as u32;
    let channels: Vec<Vec<f32>> = wav
        .channels
        .iter()
        .map(|c| resample::offline(c, wav.sample_rate, host_rate))
        .collect();
    let ir = Ir::new(channels, host);
    let conv = Convolver::new(&ir);
    Ok((wav, ir, CabEngine { conv }))
}

pub struct Loader {
    pub quit: Arc<AtomicBool>,
    /// The strings generation whose model and IR are handed over (an
    /// offline render waits for it, 1.6.3).
    pub settled: Arc<crate::settle::Settled>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

/// Start the loader thread for an instance at `host` Hz.
pub fn spawn(
    shared: Arc<Shared>,
    host: f32,
    amp: Arc<Mailbox<AmpEngine>>,
    cab: Arc<Mailbox<CabEngine>>,
) -> Loader {
    let quit = Arc::new(AtomicBool::new(false));
    let q = quit.clone();
    let settled = Arc::new(crate::settle::Settled::new());
    let done = settled.clone();
    let run = move || {
        let mut seen = u64::MAX;
        let mut loaded = [String::new(), String::new()];
        while !q.load(Ordering::Acquire) {
            let g = shared.strings_gen.load(Ordering::Acquire);
            if g != seen {
                seen = g;
                let model = shared.string(0);
                if model != loaded[0] {
                    loaded[0] = model.clone();
                    model_slot(&shared, &model, host, &amp);
                }
                let ir = shared.string(1);
                if ir != loaded[1] {
                    loaded[1] = ir.clone();
                    ir_slot(&shared, &ir, host, &cab);
                }
                done.mark(g);
            }
            amp.collect();
            cab.collect();
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    if std::thread::Builder::new()
        .name("nirunam-loader".into())
        .spawn(run)
        .is_err()
    {
        quit.store(true, Ordering::Release);
    }
    Loader { quit, settled }
}

fn model_slot(shared: &Shared, path: &str, host: f32, amp: &Mailbox<AmpEngine>) {
    let sc = &shared.scope;
    if path.is_empty() {
        amp.post(None);
        sc[S_MODEL].set(0.0);
        bump(shared);
        return;
    }
    match load_model(path, host) {
        Ok((file, engine)) => {
            let natural =
                resample::pair_latency(host.round() as u32, file.sample_rate.round() as u32);
            let reported = resample::pair_latency(host.round() as u32, NOMINAL_RATE);
            sc[S_MODEL].set(1.0);
            sc[S_ARCH].set(file.arch().code());
            sc[S_RATE].set(file.sample_rate as f32);
            sc[S_LOUD].set(file.loudness.map(|v| v as f32).unwrap_or(f32::NAN));
            sc[S_WEIGHTS].set(file.weights.len() as f32);
            let size = match file.size_name() {
                "Standard" => 1.0,
                "Lite" => 2.0,
                "Feather" => 3.0,
                "Nano" => 4.0,
                "A2" => 5.0,
                _ => 0.0,
            };
            sc[S_SIZE].set(size);
            sc[S_EXTRA].set(natural.saturating_sub(reported) as f32);
            amp.post(Some(Box::new(engine)));
            bump(shared);
            let arch = if file.arch() == Arch::WaveNet && !file.size_name().is_empty() {
                format!("WaveNet {}", file.size_name())
            } else {
                file.arch().name().to_string()
            };
            shared.set_status(&format!("{arch} {} loaded", rate_text(file.sample_rate)));
        }
        Err(e) => {
            amp.post(None);
            sc[S_MODEL].set(2.0);
            bump(shared);
            shared.set_status(&short(&e));
        }
    }
}

fn ir_slot(shared: &Shared, path: &str, host: f32, cab: &Mailbox<CabEngine>) {
    let sc = &shared.scope;
    if path.is_empty() {
        cab.post(None);
        sc[S_IR].set(0.0);
        bump(shared);
        return;
    }
    match load_ir(path, host) {
        Ok((wav, ir, engine)) => {
            sc[S_IR].set(1.0);
            sc[S_IR_RATE].set(wav.sample_rate as f32);
            sc[S_IR_LEN].set(ir.len() as f32 / host);
            sc[S_IR_CH].set(wav.file_channels as f32);
            let env = cab::envelope(&ir, host, WAVE_BINS, 0.25);
            for (k, v) in env.iter().enumerate() {
                sc[S_WAVE + k].set(*v);
            }
            cab.post(Some(Box::new(engine)));
            bump(shared);
            shared.set_status(&format!("Cab IR loaded, {:.2} s", ir.len() as f32 / host));
        }
        Err(e) => {
            cab.post(None);
            sc[S_IR].set(2.0);
            bump(shared);
            shared.set_status(&short(&e));
        }
    }
}
