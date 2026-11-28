//! The interface a NIRUX audio plugin implements once; the wrappers turn
//! it into CLAP, VST3 and LV2.
use crate::param::ParamInfo;
use crate::shared::{Meters, Shared};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub struct PluginInfo {
    pub name: &'static str,
    /// Lower case, used for files and directories ("nirutape").
    pub slug: &'static str,
    pub vendor: &'static str,
    pub url: &'static str,
    pub version: &'static str,
    pub description: &'static str,
    /// Reverse-DNS CLAP id.
    pub clap_id: &'static str,
    pub clap_features: &'static [&'static str],
    /// The VST3 class id (16 bytes).
    pub vst3_cid: [u8; 16],
    /// VST3 sub-categories, e.g. "Fx|Distortion".
    pub vst3_category: &'static str,
    pub lv2_uri: &'static str,
    /// The LV2 plugin class, e.g. "lv2:DistortionPlugin".
    pub lv2_class: &'static str,
}

/// What the host tells the plugin about the current block.
#[derive(Clone, Copy, Debug, Default)]
pub struct Transport {
    /// Rendering offline (faster than real time).
    pub offline: bool,
    /// The transport is playing (unknown hosts: true).
    pub playing: bool,
}

pub trait Plugin: Send + 'static {
    fn info() -> &'static PluginInfo;
    fn params() -> &'static [ParamInfo];
    /// Factory presets in the preset text format.
    fn factory_presets() -> &'static [&'static str];
    /// The editor: its size in logical pixels and how it is laid out.
    fn editor() -> crate::gui::EditorSpec;

    fn new(sample_rate: f32, max_block: usize) -> Self;
    fn reset(&mut self);
    /// Process a stereo block in place with the current plain values.
    fn process(&mut self, values: &[f32], transport: Transport, l: &mut [f32], r: &mut [f32]);
    /// Whether the plugin makes sound from silence (noise, tails), which
    /// keeps the host from putting it to sleep.
    fn self_noise(_values: &[f32]) -> bool {
        false
    }
    /// Gain reduction to show (dB, positive), read after `process`.
    fn reduction_db(&self) -> f32 {
        0.0
    }
    /// Reported latency in samples.
    fn latency(&self) -> u32 {
        0
    }
}

/// The format-independent half of a plugin instance, owned by a wrapper.
pub struct Instance<P: Plugin> {
    pub shared: Arc<Shared>,
    pub plugin: Option<P>,
    pub values: Vec<f32>,
    pub sample_rate: f32,
    pub max_block: usize,
    scratch: [Vec<f32>; 2],
    /// Samples of silence seen in a row (input and output).
    silent_for: usize,
    vu: [[f32; 2]; 2],
}

/// The result of a block, for formats that let the plugin sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Sound,
    /// Input and output silent long enough: the host may stop calling.
    Silent,
}

impl<P: Plugin> Instance<P> {
    pub fn new(shared: Arc<Shared>) -> Self {
        let values = shared.snapshot();
        Instance {
            shared,
            plugin: None,
            values,
            sample_rate: 48000.0,
            max_block: 4096,
            scratch: [Vec::new(), Vec::new()],
            silent_for: 0,
            vu: [[0.0; 2]; 2],
        }
    }

    pub fn activate(&mut self, sample_rate: f32, max_block: usize) {
        self.sample_rate = sample_rate;
        self.max_block = max_block.max(1);
        self.shared.sample_rate.set(sample_rate);
        self.plugin = Some(P::new(sample_rate, self.max_block));
        self.scratch = [vec![0.0; self.max_block], vec![0.0; self.max_block]];
        self.silent_for = 0;
    }

    pub fn deactivate(&mut self) {
        self.plugin = None;
    }

    pub fn reset(&mut self) {
        if let Some(p) = self.plugin.as_mut() {
            p.reset();
        }
        self.silent_for = 0;
    }

    /// Process `n` samples from `inputs` to `outputs` (1 or 2 channels each;
    /// they may alias). `events` yields (sample offset, parameter, plain
    /// value) sorted by offset; the block is split at each change.
    ///
    /// # Safety
    /// The pointers must be valid for `n` samples.
    pub unsafe fn process(
        &mut self,
        inputs: &[*const f32],
        outputs: &[*mut f32],
        n: usize,
        transport: Transport,
        events: &mut dyn Iterator<Item = (usize, usize, f32)>,
    ) -> Status {
        let _guard = crate::dsp::DenormalGuard::new();
        let shared = self.shared.clone();
        shared.offline.store(transport.offline, Ordering::Relaxed);
        // Current values (editor changes land in the atomics).
        for (i, v) in self.values.iter_mut().enumerate() {
            *v = shared.get(i);
        }
        let Some(plugin) = self.plugin.as_mut() else {
            for o in outputs {
                std::ptr::write_bytes(*o, 0, n);
            }
            return Status::Silent;
        };
        if outputs.is_empty() {
            return Status::Silent;
        }
        let mut pending = events.peekable();
        let mut start = 0;
        let mut in_peak = [0.0f32; 2];
        let mut out_peak = [0.0f32; 2];
        let mut in_sq = [0.0f32; 2];
        let mut out_sq = [0.0f32; 2];
        while start < n {
            while let Some(&(at, idx, v)) = pending.peek() {
                if at > start {
                    break;
                }
                if idx < self.values.len() {
                    shared.set(idx, v);
                    self.values[idx] = shared.get(idx);
                }
                pending.next();
            }
            let mut end = pending.peek().map(|e| e.0.min(n)).unwrap_or(n);
            end = end.min(start + self.max_block);
            if end <= start {
                end = (start + 1).min(n);
            }
            let len = end - start;
            let [sl, sr] = &mut self.scratch;
            let (l, r) = (&mut sl[..len], &mut sr[..len]);
            let in_l = inputs.first().copied().filter(|p| !p.is_null());
            let in_r = inputs.get(1).copied().filter(|p| !p.is_null()).or(in_l);
            match in_l {
                Some(p) => l.copy_from_slice(std::slice::from_raw_parts(p.add(start), len)),
                None => l.fill(0.0),
            }
            match in_r {
                Some(p) => r.copy_from_slice(std::slice::from_raw_parts(p.add(start), len)),
                None => r.fill(0.0),
            }
            for (c, buf) in [&*l, &*r].into_iter().enumerate() {
                for &s in buf.iter() {
                    in_peak[c] = in_peak[c].max(s.abs());
                    in_sq[c] += s * s;
                }
            }
            plugin.process(&self.values, transport, l, r);
            for (c, buf) in [&*l, &*r].into_iter().enumerate() {
                for &s in buf.iter() {
                    out_peak[c] = out_peak[c].max(s.abs());
                    out_sq[c] += s * s;
                }
            }
            if outputs.len() == 1 {
                let o = std::slice::from_raw_parts_mut(outputs[0].add(start), len);
                for k in 0..len {
                    o[k] = 0.5 * (l[k] + r[k]);
                }
            } else {
                std::slice::from_raw_parts_mut(outputs[0].add(start), len).copy_from_slice(l);
                std::slice::from_raw_parts_mut(outputs[1].add(start), len).copy_from_slice(r);
                for o in &outputs[2..] {
                    std::ptr::write_bytes(o.add(start), 0, len);
                }
            }
            start = end;
        }
        for (_, idx, v) in pending {
            if idx < self.values.len() {
                shared.set(idx, v);
            }
        }
        // Meters: peaks are held until the editor reads them, the VU level
        // is a 300 ms average like a real needle.
        let m: &Meters = &shared.meters;
        let k = 1.0 - (-(n as f32) / (0.3 * self.sample_rate)).exp();
        for c in 0..2 {
            Meters::raise_peak(&m.in_peak[c], in_peak[c]);
            Meters::raise_peak(&m.out_peak[c], out_peak[c]);
            let ims = in_sq[c] / n.max(1) as f32;
            let oms = out_sq[c] / n.max(1) as f32;
            self.vu[0][c] += k * (ims - self.vu[0][c]);
            self.vu[1][c] += k * (oms - self.vu[1][c]);
            m.in_rms[c].set(self.vu[0][c].sqrt());
            m.out_rms[c].set(self.vu[1][c].sqrt());
        }
        m.reduction.set(plugin.reduction_db());
        let loud = in_peak[0].max(in_peak[1]).max(out_peak[0]).max(out_peak[1]);
        if loud > 1e-6 {
            m.activity.fetch_add(1, Ordering::Relaxed);
            self.silent_for = 0;
        } else {
            self.silent_for += n;
        }
        // Silent for two seconds and nothing of its own: sleep.
        if self.silent_for > (self.sample_rate * 2.0) as usize && !P::self_noise(&self.values) {
            Status::Silent
        } else {
            Status::Sound
        }
    }
}

/// Saved state: every value by key plus the preset name.
pub fn save_state<P: Plugin>(shared: &Shared) -> String {
    let name = shared.preset_name();
    let modified = if shared.modified() { "1" } else { "0" };
    crate::preset::write(
        P::params(),
        &[
            ("format", "nirux-audio-state 1"),
            ("plugin", P::info().clap_id),
            ("version", P::info().version),
            ("preset", &name),
            ("modified", modified),
        ],
        &shared.snapshot(),
    )
}

/// Load saved state; returns false when the text is not ours.
pub fn load_state<P: Plugin>(shared: &Shared, text: &str) -> bool {
    let (h, values) = crate::preset::parse(P::params(), text);
    if h.get("plugin") != Some(P::info().clap_id) {
        return false;
    }
    let name = h.get("preset").unwrap_or("Init").to_string();
    shared.apply(&values, &name, false);
    if h.get("modified") == Some("1") {
        // Keep "modified" visible: the preset's own values are unknown here,
        // so look them up among the factory presets.
        if let Some(p) = P::factory_presets()
            .iter()
            .map(|t| crate::preset::parse_preset(P::params(), t, true))
            .find(|p| p.name == name)
        {
            shared
                .preset
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values = p.values;
        }
    }
    true
}
