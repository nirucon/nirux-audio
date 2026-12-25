#![allow(dead_code)]
//! The optimised engine against a deliberately simple reference written
//! straight from the math (per sample, in f64, with the whole past kept
//! in plain vectors and its own reading of the weight list), on random
//! models of every architecture; tiny models checked by hand; weight
//! counts checked against the file.
use super::act::Act;
use super::other::{ConvNetCfg, LstmCfg};
use super::wavenet::{Gating, WaveNetCfg};
use super::*;

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }
    pub fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

fn weights_json(n: usize, scale: f64, rng: &mut Rng) -> String {
    let w: Vec<String> = (0..n)
        .map(|_| format!("{:.7}", rng.uniform() * scale))
        .collect();
    format!("[{}]", w.join(", "))
}

/// A whole `.nam` document around a config with `n` random weights.
pub fn nam_text(arch: &str, config: &str, n: usize, seed: u64, extra: &str) -> String {
    let mut rng = Rng::new(seed);
    format!(
        r#"{{"version": "0.5.4", "architecture": "{arch}", "config": {config},
            "weights": {}, "sample_rate": 48000, "metadata": {{"loudness": -21.5, "name": "Test"{extra}}}}}"#,
        weights_json(n, 0.4, &mut rng)
    )
}

// The weight counts, from the layer shapes (independent of the engine).

fn wavenet_count(c: &WaveNetCfg) -> usize {
    let mut n = 0;
    for a in &c.arrays {
        n += a.channels * a.input_size;
        for l in &a.layers {
            let zc = if l.gating == Gating::None {
                a.bottleneck
            } else {
                2 * a.bottleneck
            };
            n += zc * (a.channels / a.groups_input) * l.kernel + zc;
            n += zc * (a.condition_size / a.groups_mixin);
            if let Some(g) = a.layer1x1 {
                n += a.channels * (a.bottleneck / g) + a.channels;
            }
            if let Some((o, g)) = a.head1x1 {
                n += o * (a.bottleneck / g) + o;
            }
        }
        n += a.head_size * a.head_in() * a.head_kernel + if a.head_bias { a.head_size } else { 0 };
    }
    if let Some(h) = &c.head {
        let mut cin = c.arrays.last().unwrap().head_size;
        for (i, k) in h.kernels.iter().enumerate() {
            let cout = if i + 1 == h.kernels.len() {
                h.out_channels
            } else {
                h.channels
            };
            n += cout * cin * k + cout;
            cin = cout;
        }
    }
    n + 1
}

fn lstm_count(c: &LstmCfg) -> usize {
    let h = c.hidden;
    (0..c.layers)
        .map(|i| {
            let inp = if i == 0 { c.input } else { h };
            4 * h * (inp + h) + 4 * h + 2 * h
        })
        .sum::<usize>()
        + h
        + 1
}

fn convnet_count(c: &ConvNetCfg) -> usize {
    let ch = c.channels;
    c.dilations
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let cin = if i == 0 { 1 } else { ch };
            ch * (cin / c.groups) * 2 + if c.batchnorm { 4 * ch + 1 } else { ch }
        })
        .sum::<usize>()
        + ch
        + 1
}

/// Parse a config alone and count its weights.
pub fn count_for(arch: &str, config: &str) -> usize {
    let j = crate::engines::nam::json::parse(config).unwrap();
    match arch {
        "WaveNet" => wavenet_count(&WaveNetCfg::from_json(&j).unwrap()),
        "LSTM" => lstm_count(&LstmCfg::from_json(&j).unwrap()),
        "ConvNet" => convnet_count(&ConvNetCfg::from_json(&j).unwrap()),
        "Linear" => {
            let c = other::LinearCfg::from_json(&j).unwrap();
            c.receptive_field + c.bias as usize
        }
        _ => unreachable!(),
    }
}

pub fn model(arch: &str, config: &str, seed: u64) -> NamFile {
    let n = count_for(arch, config);
    parse_file(&nam_text(arch, config, n, seed, "")).unwrap()
}

// The reference ================================================================

fn act64(a: &Act, x: f64, row: usize) -> f64 {
    let sig = |v: f64| 1.0 / (1.0 + (-v).exp());
    match a {
        Act::Tanh => x.tanh(),
        Act::Hardtanh => x.clamp(-1.0, 1.0),
        Act::Fasttanh => super::act::fast_tanh(x as f32) as f64,
        Act::ReLU => x.max(0.0),
        Act::LeakyReLU(s) => {
            if x > 0.0 {
                x
            } else {
                *s as f64 * x
            }
        }
        Act::PReLU(s) => {
            if x > 0.0 {
                x
            } else {
                s[row % s.len()] as f64 * x
            }
        }
        Act::Sigmoid => sig(x),
        Act::SiLU => x * sig(x),
        Act::Hardswish => x * (x + 3.0).clamp(0.0, 6.0) / 6.0,
        Act::LeakyHardtanh {
            min,
            max,
            min_slope,
            max_slope,
        } => {
            let (mn, mx) = (*min as f64, *max as f64);
            if x < mn {
                (x - mn) * *min_slope as f64 + mn
            } else if x > mx {
                (x - mx) * *max_slope as f64 + mx
            } else {
                x
            }
        }
        Act::Softsign => x / (1.0 + x.abs()),
    }
}

struct Take<'a>(&'a [f32], usize);

impl Take<'_> {
    fn next(&mut self) -> f64 {
        self.1 += 1;
        self.0[self.1 - 1] as f64
    }
    /// A PyTorch conv weight (out, in / groups, k), flattened row-major,
    /// as w[k][o][i] with zeros between groups, then its bias.
    fn conv(&mut self, cin: usize, cout: usize, k: usize, groups: usize, bias: bool) -> Conv {
        let (ipg, opg) = (cin / groups, cout / groups);
        let flat: Vec<f64> = (0..cout * ipg * k).map(|_| self.next()).collect();
        let mut w = vec![vec![vec![0.0; cin]; cout]; k];
        for (kk, wk) in w.iter_mut().enumerate() {
            for (o, wo) in wk.iter_mut().enumerate() {
                for j in 0..ipg {
                    wo[(o / opg) * ipg + j] = flat[(o * ipg + j) * k + kk];
                }
            }
        }
        let b = if bias {
            (0..cout).map(|_| self.next()).collect()
        } else {
            vec![0.0; cout]
        };
        Conv { w, b, dilation: 1 }
    }
}

struct Conv {
    w: Vec<Vec<Vec<f64>>>,
    b: Vec<f64>,
    dilation: usize,
}

impl Conv {
    /// The causal convolution at the newest frame of `hist` (one Vec per frame).
    fn at(&self, hist: &[Vec<f64>]) -> Vec<f64> {
        let k = self.w.len();
        let t = hist.len() - 1;
        let mut out = self.b.clone();
        for (kk, wk) in self.w.iter().enumerate() {
            let back = self.dilation * (k - 1 - kk);
            if back > t {
                continue; // before the start: zeros
            }
            let x = &hist[t - back];
            for (o, wo) in wk.iter().enumerate() {
                for (i, w) in wo.iter().enumerate() {
                    out[o] += w * x[i];
                }
            }
        }
        out
    }
}

struct RefLayer {
    conv: Conv,
    mixin: Conv,
    l1: Option<Conv>,
    h1: Option<Conv>,
    hist: Vec<Vec<f64>>,
}

struct RefArray {
    rechannel: Conv,
    layers: Vec<RefLayer>,
    head: Conv,
    head_hist: Vec<Vec<f64>>,
}

pub struct RefWaveNet {
    cfg: WaveNetCfg,
    arrays: Vec<RefArray>,
    post: Vec<(Conv, Vec<Vec<f64>>)>,
    scale: f64,
}

impl RefWaveNet {
    pub fn new(cfg: &WaveNetCfg, w: &[f32]) -> RefWaveNet {
        let mut t = Take(w, 0);
        let mut arrays = Vec::new();
        for a in &cfg.arrays {
            let rechannel = t.conv(a.input_size, a.channels, 1, 1, false);
            let mut layers = Vec::new();
            for l in &a.layers {
                let zc = if l.gating == Gating::None {
                    a.bottleneck
                } else {
                    2 * a.bottleneck
                };
                let mut conv = t.conv(a.channels, zc, l.kernel, a.groups_input, true);
                conv.dilation = l.dilation;
                let mixin = t.conv(a.condition_size, zc, 1, a.groups_mixin, false);
                let l1 = a
                    .layer1x1
                    .map(|g| t.conv(a.bottleneck, a.channels, 1, g, true));
                let h1 = a.head1x1.map(|(o, g)| t.conv(a.bottleneck, o, 1, g, true));
                layers.push(RefLayer {
                    conv,
                    mixin,
                    l1,
                    h1,
                    hist: Vec::new(),
                });
            }
            let mut head = t.conv(a.head_in(), a.head_size, a.head_kernel, 1, a.head_bias);
            head.dilation = a.head_dilation;
            arrays.push(RefArray {
                rechannel,
                layers,
                head,
                head_hist: Vec::new(),
            });
        }
        let mut post = Vec::new();
        if let Some(h) = &cfg.head {
            let mut cin = cfg.arrays.last().unwrap().head_size;
            for (i, &k) in h.kernels.iter().enumerate() {
                let cout = if i + 1 == h.kernels.len() {
                    h.out_channels
                } else {
                    h.channels
                };
                post.push((t.conv(cin, cout, k, 1, true), Vec::new()));
                cin = cout;
            }
        }
        let scale = t.next();
        assert_eq!(t.1, w.len(), "the reference reads every weight");
        RefWaveNet {
            cfg: cfg.clone(),
            arrays,
            post,
            scale,
        }
    }

    pub fn sample(&mut self, u: f64) -> f64 {
        let cond = vec![u];
        let mut prev_out = vec![u];
        let mut prev_head: Option<Vec<f64>> = None;
        for (a, ra) in self.cfg.arrays.iter().zip(self.arrays.iter_mut()) {
            let mut x = ra.rechannel.at(&[prev_out.clone()]);
            let mut head = prev_head.clone().unwrap_or_else(|| vec![0.0; a.head_in()]);
            for (l, rl) in a.layers.iter().zip(ra.layers.iter_mut()) {
                rl.hist.push(x.clone());
                let conv = rl.conv.at(&rl.hist);
                let mix = rl.mixin.at(std::slice::from_ref(&cond));
                let z: Vec<f64> = conv.iter().zip(&mix).map(|(a, b)| a + b).collect();
                let b = a.bottleneck;
                let act: Vec<f64> = (0..b)
                    .map(|r| match &l.gating {
                        Gating::None => act64(&l.act, z[r], r),
                        Gating::Gated(s) => act64(&l.act, z[r], r) * act64(s, z[b + r], r),
                        Gating::Blended(s) => {
                            let al = act64(s, z[b + r], r);
                            al * act64(&l.act, z[r], r) + (1.0 - al) * z[r]
                        }
                    })
                    .collect();
                let to_head = match &rl.h1 {
                    Some(h1) => h1.at(std::slice::from_ref(&act)),
                    None => act.clone(),
                };
                for (h, v) in head.iter_mut().zip(&to_head) {
                    *h += v;
                }
                if let Some(l1) = &rl.l1 {
                    let r = l1.at(std::slice::from_ref(&act));
                    for (x, r) in x.iter_mut().zip(&r) {
                        *x += r;
                    }
                }
            }
            ra.head_hist.push(head);
            prev_head = Some(ra.head.at(&ra.head_hist));
            prev_out = x;
        }
        let mut v: Vec<f64> = prev_head.unwrap().iter().map(|h| h * self.scale).collect();
        if let Some(h) = &self.cfg.head {
            for (conv, hist) in &mut self.post {
                let a: Vec<f64> = v
                    .iter()
                    .enumerate()
                    .map(|(r, x)| act64(&h.act, *x, r))
                    .collect();
                hist.push(a);
                v = conv.at(hist);
            }
        }
        v[0]
    }
}

type RefCell = (Vec<Vec<f64>>, Vec<f64>, Vec<f64>, Vec<f64>);
/// A convolution, its batch norm (mean, var, weight, bias, eps) and its past input.
type RefBlock = (Conv, Option<Vec<[f64; 5]>>, Vec<Vec<f64>>);

pub struct RefLstm {
    h: usize,
    /// (weights, biases, hidden state, cell state) per layer.
    cells: Vec<RefCell>,
    head_w: Vec<f64>,
    head_b: f64,
}

impl RefLstm {
    pub fn new(c: &LstmCfg, w: &[f32]) -> RefLstm {
        let mut t = Take(w, 0);
        let h = c.hidden;
        let mut cells = Vec::new();
        for i in 0..c.layers {
            let cols = if i == 0 { c.input } else { h } + h;
            let wm: Vec<Vec<f64>> = (0..4 * h)
                .map(|_| (0..cols).map(|_| t.next()).collect())
                .collect();
            let b = (0..4 * h).map(|_| t.next()).collect();
            let h0 = (0..h).map(|_| t.next()).collect();
            let c0 = (0..h).map(|_| t.next()).collect();
            cells.push((wm, b, h0, c0));
        }
        let head_w = (0..h).map(|_| t.next()).collect();
        let head_b = t.next();
        assert_eq!(t.1, w.len());
        RefLstm {
            h,
            cells,
            head_w,
            head_b,
        }
    }

    pub fn sample(&mut self, u: f64) -> f64 {
        let sig = |v: f64| 1.0 / (1.0 + (-v).exp());
        let h = self.h;
        let mut x = vec![u];
        for (wm, b, hs, cs) in &mut self.cells {
            let xh: Vec<f64> = x.iter().chain(hs.iter()).copied().collect();
            let g: Vec<f64> = (0..4 * h)
                .map(|r| b[r] + wm[r].iter().zip(&xh).map(|(a, b)| a * b).sum::<f64>())
                .collect();
            for k in 0..h {
                cs[k] = sig(g[h + k]) * cs[k] + sig(g[k]) * g[2 * h + k].tanh();
                hs[k] = sig(g[3 * h + k]) * cs[k].tanh();
            }
            x = hs.clone();
        }
        self.head_b + self.head_w.iter().zip(&x).map(|(a, b)| a * b).sum::<f64>()
    }
}

pub struct RefConvNet {
    cfg: ConvNetCfg,
    blocks: Vec<RefBlock>,
    head_w: Vec<f64>,
    head_b: f64,
}

impl RefConvNet {
    pub fn new(c: &ConvNetCfg, w: &[f32]) -> RefConvNet {
        let mut t = Take(w, 0);
        let ch = c.channels;
        let mut blocks = Vec::new();
        for (i, &d) in c.dilations.iter().enumerate() {
            let cin = if i == 0 { 1 } else { ch };
            let mut conv = t.conv(cin, ch, 2, c.groups, !c.batchnorm);
            conv.dilation = d;
            let bn = if c.batchnorm {
                let mut v = vec![[0.0; 5]; ch];
                for field in 0..4 {
                    for x in v.iter_mut() {
                        x[field] = t.next();
                    }
                }
                let eps = t.next();
                v.iter_mut().for_each(|x| x[4] = eps);
                Some(v)
            } else {
                None
            };
            blocks.push((conv, bn, Vec::new()));
        }
        let head_w = (0..ch).map(|_| t.next()).collect();
        let head_b = t.next();
        assert_eq!(t.1, w.len());
        RefConvNet {
            cfg: c.clone(),
            blocks,
            head_w,
            head_b,
        }
    }

    pub fn sample(&mut self, u: f64) -> f64 {
        let mut x = vec![u];
        for (conv, bn, hist) in &mut self.blocks {
            hist.push(x);
            let mut y = conv.at(hist);
            if let Some(bn) = bn {
                for (v, [mean, var, w, b, eps]) in y.iter_mut().zip(bn.iter()) {
                    *v = (*v - mean) / (var + eps).sqrt() * w + b;
                }
            }
            x = y
                .iter()
                .enumerate()
                .map(|(r, v)| act64(&self.cfg.act, *v, r))
                .collect();
        }
        self.head_b + self.head_w.iter().zip(&x).map(|(a, b)| a * b).sum::<f64>()
    }
}

enum RefNet {
    W(RefWaveNet),
    L(RefLstm),
    C(RefConvNet),
    Lin(Vec<f64>, f64, Vec<f64>),
}

impl RefNet {
    fn new(f: &NamFile) -> RefNet {
        match &f.cfg {
            Cfg::WaveNet(c) => RefNet::W(RefWaveNet::new(c, &f.weights)),
            Cfg::Lstm(c) => RefNet::L(RefLstm::new(c, &f.weights)),
            Cfg::ConvNet(c) => RefNet::C(RefConvNet::new(c, &f.weights)),
            Cfg::Linear(c) => {
                let w: Vec<f64> = f.weights[..c.receptive_field]
                    .iter()
                    .map(|v| *v as f64)
                    .collect();
                let b = if c.bias {
                    f.weights[c.receptive_field] as f64
                } else {
                    0.0
                };
                RefNet::Lin(w, b, Vec::new())
            }
        }
    }

    fn sample(&mut self, u: f64) -> f64 {
        match self {
            RefNet::W(m) => m.sample(u),
            RefNet::L(m) => m.sample(u),
            RefNet::C(m) => m.sample(u),
            RefNet::Lin(w, b, hist) => {
                hist.push(u);
                let t = hist.len() - 1;
                *b + w
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j <= t)
                    .map(|(j, w)| w * hist[t - j])
                    .sum::<f64>()
            }
        }
    }
}

/// Engine and reference on the same signal, in blocks of varied sizes,
/// both with the portable and the FMA kernels. Returns the worst error
/// relative to max(1, |reference|).
fn compare(f: &NamFile, samples: usize, seed: u64) -> f64 {
    let mut worst = 0.0f64;
    for fast in [false, true] {
        let mut net = f.build().unwrap();
        net.set_fma(fast);
        net.prewarm();
        let mut r = RefNet::new(f);
        for _ in 0..net.prewarm_samples() {
            r.sample(0.0);
        }
        let mut rng = Rng::new(seed);
        let input: Vec<f32> = (0..samples)
            .map(|i| (0.6 * rng.uniform() + 0.3 * (i as f64 * 0.05).sin()) as f32)
            .collect();
        let mut out = vec![0.0f32; samples];
        let sizes = [1usize, 7, 128, 300, 64, 13, 512, 2, 129];
        let mut at = 0;
        let mut k = 0;
        while at < samples {
            let n = sizes[k % sizes.len()].min(samples - at);
            net.process(&input[at..at + n], &mut out[at..at + n]);
            at += n;
            k += 1;
        }
        for (x, y) in input.iter().zip(&out) {
            let want = r.sample(*x as f64);
            assert!(y.is_finite());
            worst = worst.max((*y as f64 - want).abs() / want.abs().max(1.0));
        }
    }
    worst
}

const STD_DIL: &str = "[1, 2, 4, 8, 16, 32, 64, 128, 256, 512]";

fn classic(ch: usize, dil1: &str, dil2: &str, gated: bool) -> String {
    format!(
        r#"{{"layers": [
          {{"input_size": 1, "condition_size": 1, "head_size": {h}, "channels": {ch}, "kernel_size": 3,
            "dilations": {dil1}, "activation": "Tanh", "gated": {gated}, "head_bias": false}},
          {{"input_size": {ch}, "condition_size": 1, "head_size": 1, "channels": {h}, "kernel_size": 3,
            "dilations": {dil2}, "activation": "Tanh", "gated": {gated}, "head_bias": true}}],
          "head": null, "head_scale": 0.02}}"#,
        h = ch / 2
    )
}

pub fn standard_config() -> String {
    classic(16, STD_DIL, STD_DIL, false)
}

pub fn nano_config() -> String {
    classic(4, STD_DIL, STD_DIL, false)
}

pub fn a2_config(ch: usize) -> String {
    format!(
        r#"{{"layers": [{{"input_size": 1, "condition_size": 1,
            "head": {{"out_channels": 1, "kernel_size": 16, "bias": true}}, "channels": {ch},
            "kernel_sizes": [6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 15, 15, 6, 6, 6, 6, 6, 6, 6],
            "dilations": [1, 3, 7, 17, 41, 101, 239, 1, 3, 7, 17, 41, 101, 239, 1, 13, 1, 3, 7, 17, 41, 101, 239],
            "activation": {{"type": "LeakyReLU", "negative_slope": 0.01}}, "bottleneck": {ch},
            "head1x1": {{"active": false, "out_channels": 1, "groups": 1}},
            "layer1x1": {{"active": true, "groups": 1}}, "groups_input": 1, "groups_input_mixin": 1,
            "conv_pre_film": {{"active": false, "shift": true, "groups": 1}},
            "gating_mode": "none", "secondary_activation": null, "slimmable": null}}],
            "head": null, "head_scale": 0.01}}"#
    )
}

/// Every newer option at once (except FiLM).
fn features_config() -> String {
    r#"{"layers": [
        {"input_size": 1, "condition_size": 1, "head_size": 4, "channels": 4, "bottleneck": 6,
         "kernel_sizes": [2, 3, 1], "dilations": [1, 3, 2],
         "activation": [{"type": "PReLU", "negative_slopes": [0.1, 0.2, 0.3, 0.4, 0.5, 0.6]}, "SiLU", "Softsign"],
         "gating_mode": ["gated", "blended", "none"],
         "secondary_activation": ["Hardswish", {"type": "LeakyHardtanh", "min_val": 0.0, "max_val": 0.9,
             "min_slope": 0.0, "max_slope": 0.02}, null],
         "groups_input": 2, "groups_input_mixin": 1,
         "layer1x1": {"active": true, "groups": 2},
         "head1x1": {"active": true, "out_channels": 4, "groups": 2},
         "head_bias": true},
        {"input_size": 4, "condition_size": 1, "channels": 4, "bottleneck": 4,
         "kernel_size": 3, "dilations": [1, 5],
         "activation": "Hardtanh", "gating_mode": "none",
         "layer1x1": {"active": false, "groups": 1},
         "head": {"out_channels": 3, "kernel_size": 3, "head_dilation": 2, "bias": false}}],
      "head": {"channels": 5, "out_channels": 1, "kernel_sizes": [3, 1, 2],
               "activation": {"type": "LeakyReLU", "negative_slope": 0.05}},
      "head_scale": 0.5}"#
        .into()
}

#[test]
fn wavenet_matches_the_reference() {
    let lite1 = "[1, 2, 4, 8, 16, 32, 64]";
    let lite2 = "[128, 256, 512, 1, 2, 4, 8, 16, 32, 64, 128, 256, 512]";
    let cases = [
        ("standard", standard_config()),
        ("lite", classic(12, lite1, lite2, false)),
        ("feather", classic(8, STD_DIL, STD_DIL, false)),
        ("nano", nano_config()),
        ("gated", classic(4, "[1, 2, 4]", "[8, 16]", true)),
        ("a2", a2_config(3)),
        ("features", features_config()),
    ];
    for (i, (name, cfg)) in cases.iter().enumerate() {
        let f = model("WaveNet", cfg, i as u64 + 1);
        let err = compare(&f, 3000, 7 + i as u64);
        eprintln!("WaveNet {name}: worst error {err:.2e}");
        assert!(err < 1e-5, "{name}: {err}");
    }
}

#[test]
fn lstm_convnet_and_linear_match_the_reference() {
    let cases = [
        (
            "LSTM",
            r#"{"input_size": 1, "hidden_size": 8, "num_layers": 1}"#,
        ),
        (
            "LSTM",
            r#"{"input_size": 1, "hidden_size": 5, "num_layers": 3}"#,
        ),
        (
            "ConvNet",
            r#"{"channels": 6, "dilations": [1, 2, 4, 8], "batchnorm": true, "activation": "Tanh"}"#,
        ),
        (
            "ConvNet",
            r#"{"channels": 4, "dilations": [1, 3, 9], "batchnorm": false, "activation": "ReLU"}"#,
        ),
        ("Linear", r#"{"receptive_field": 37, "bias": true}"#),
        ("Linear", r#"{"receptive_field": 1, "bias": false}"#),
    ];
    for (i, (arch, cfg)) in cases.iter().enumerate() {
        let n = count_for(arch, cfg);
        let mut text = nam_text(arch, cfg, n, 20 + i as u64, "");
        if *arch == "ConvNet" && cfg.contains("true") {
            // Batch norm variances must be positive: rebuild with |weights|
            // for those (simplest: all weights positive).
            text = text.replace("-", "");
        }
        let f = parse_file(&text).unwrap();
        let err = compare(&f, 2500, 3 + i as u64);
        eprintln!("{arch} {cfg}: worst error {err:.2e}");
        assert!(err < 1e-5, "{arch}: {err}");
    }
}

#[test]
fn weight_counts_must_match_exactly() {
    for (arch, cfg) in [
        ("WaveNet", standard_config()),
        ("WaveNet", a2_config(8)),
        ("WaveNet", features_config()),
        (
            "LSTM",
            r#"{"input_size": 1, "hidden_size": 16, "num_layers": 2}"#.into(),
        ),
        (
            "ConvNet",
            r#"{"channels": 4, "dilations": [1, 2], "batchnorm": false, "activation": "Tanh"}"#
                .into(),
        ),
        ("Linear", r#"{"receptive_field": 8, "bias": true}"#.into()),
    ] {
        let n = count_for(arch, &cfg);
        assert!(parse_file(&nam_text(arch, &cfg, n, 1, ""))
            .unwrap()
            .build()
            .is_ok());
        for wrong in [n - 1, n + 1] {
            let f = parse_file(&nam_text(arch, &cfg, wrong, 1, "")).unwrap();
            let e = f
                .build()
                .err()
                .unwrap_or_else(|| panic!("{arch} took {wrong} of {n}"));
            assert!(e.contains("weights"), "{e}");
        }
    }
    // The known sizes of the published standard WaveNet.
    let j = crate::engines::nam::json::parse(&standard_config()).unwrap();
    assert_eq!(wavenet_count(&WaveNetCfg::from_json(&j).unwrap()), 13802);
    let j = crate::engines::nam::json::parse(&a2_config(8)).unwrap();
    assert_eq!(wavenet_count(&WaveNetCfg::from_json(&j).unwrap()), 12146);
}

#[test]
fn tiny_models_by_hand() {
    // Linear: y[n] = 0.1 + 0.5 x[n] - 0.25 x[n-1] + 0.125 x[n-2].
    let f = parse_file(
        r#"{"version": "0.5.0", "architecture": "Linear", "config": {"receptive_field": 3, "bias": true},
            "weights": [0.5, -0.25, 0.125, 0.1]}"#,
    )
    .unwrap();
    let mut net = f.build().unwrap();
    let mut out = [0.0; 4];
    net.process(&[1.0, 0.0, 0.0, 0.0], &mut out);
    assert_eq!(out, [0.6, -0.15, 0.225, 0.1]);

    // A one-channel WaveNet: x = 2u; z = 0.5 x[t-1] + 1.0 x[t] + 0.1 - u
    // = u[t-1] + u[t] + 0.1; head = relu(z); y = 2 (0.5 relu(z) + 0.25).
    let f = parse_file(
        r#"{"version": "0.5.4", "architecture": "WaveNet", "config": {"layers": [
            {"input_size": 1, "condition_size": 1, "head_size": 1, "channels": 1, "kernel_size": 2,
             "dilations": [1], "activation": "ReLU", "gated": false, "head_bias": true}],
            "head": null, "head_scale": 0.02},
            "weights": [2.0, 0.5, 1.0, 0.1, -1.0, 3.0, 0.0, 0.5, 0.25, 2.0]}"#,
    )
    .unwrap();
    let mut net = f.build().unwrap();
    net.prewarm();
    let mut out = [0.0; 3];
    net.process(&[1.0, -2.0, 3.0], &mut out);
    for (o, want) in out.iter().zip([1.6, 0.5, 1.6]) {
        assert!((o - want).abs() < 1e-6, "{out:?}");
    }

    // An LSTM with one hidden unit, written out in full.
    let w = [
        0.3f64, -0.2, 0.5, 0.1, 0.7, 0.4, -0.6, 0.9, 0.05, -0.1, 0.2, 0.0, 0.25, -0.5, 1.5, 0.1,
    ];
    let ws: Vec<String> = w.iter().map(|v| v.to_string()).collect();
    let f = parse_file(&format!(
        r#"{{"version": "0.5.4", "architecture": "LSTM", "config": {{"input_size": 1, "hidden_size": 1,
            "num_layers": 1}}, "weights": [{}]}}"#,
        ws.join(", ")
    ))
    .unwrap();
    let mut net = f.build().unwrap();
    let sig = |v: f64| 1.0 / (1.0 + (-v).exp());
    let (mut h, mut c) = (w[12], w[13]);
    for x in [0.5f64, -1.0, 0.25] {
        // Rows i, f, g, o of [x, h], then the biases.
        let g = |r: usize| w[2 * r] * x + w[2 * r + 1] * h + w[8 + r];
        c = sig(g(1)) * c + sig(g(0)) * g(2).tanh();
        h = sig(g(3)) * c.tanh();
        let want = w[14] * h + w[15];
        let mut y = [0.0f32];
        net.process(&[x as f32], &mut y);
        assert!((y[0] as f64 - want).abs() < 1e-6, "{} {want}", y[0]);
    }
}

#[test]
fn files_parse_with_their_metadata() {
    let f = parse_file(&nam_text(
        "WaveNet",
        &standard_config(),
        13802,
        5,
        ", \"gear_make\": \"X\"",
    ))
    .unwrap();
    assert_eq!(f.arch(), Arch::WaveNet);
    assert_eq!(f.size_name(), "Standard");
    assert_eq!(f.loudness, Some(-21.5));
    assert_eq!(f.sample_rate, 48000.0);
    assert_eq!(f.name, "Test");
    let lite = classic(12, "[1, 2, 4, 8, 16, 32, 64]", STD_DIL, false);
    assert_eq!(model("WaveNet", &lite, 1).size_name(), "Lite");
    assert_eq!(model("WaveNet", &nano_config(), 1).size_name(), "Nano");
    assert_eq!(model("WaveNet", &a2_config(3), 1).size_name(), "A2");
    // Version, FiLM, broken files.
    let text = nam_text("WaveNet", &nano_config(), 10, 1, "").replace("0.5.4", "0.4.0");
    assert!(parse_file(&text).unwrap_err().contains("version"));
    let film = a2_config(3).replace(
        r#""conv_pre_film": {"active": false"#,
        r#""conv_pre_film": {"active": true"#,
    );
    let text = nam_text("WaveNet", &film, 10, 1, "");
    assert!(parse_file(&text).unwrap_err().contains("FiLM"));
    assert!(parse_file("{\"weights\": [1, 2]}").is_err());
    assert!(parse_file("not json").is_err());
    // A container plays its last (full size) model.
    let small = nam_text(
        "WaveNet",
        &nano_config(),
        count_for("WaveNet", &nano_config()),
        1,
        "",
    );
    let full = nam_text(
        "WaveNet",
        &a2_config(3),
        count_for("WaveNet", &a2_config(3)),
        2,
        "",
    );
    let c = format!(
        r#"{{"version": "0.7.0", "architecture": "SlimmableContainer", "weights": [], "sample_rate": 48000.0,
            "config": {{"submodels": [{{"max_value": 0.5, "model": {small}}}, {{"max_value": 1.0, "model": {full}}}]}},
            "metadata": {{"loudness": -26.0}}}}"#
    );
    let f = parse_file(&c).unwrap();
    assert!(matches!(&f.cfg, Cfg::WaveNet(w) if w.arrays[0].layers.len() == 23));
    assert!(f.build().is_ok());
}

/// CPU per model size, 48 kHz mono, 64-sample blocks (printed; the
/// standard WaveNet must stay well inside real time).
#[test]
fn cost_per_model_size() {
    let lite1 = "[1, 2, 4, 8, 16, 32, 64]";
    let lite2 = "[128, 256, 512, 1, 2, 4, 8, 16, 32, 64, 128, 256, 512]";
    let cases = [
        ("WaveNet", "standard", standard_config()),
        ("WaveNet", "lite", classic(12, lite1, lite2, false)),
        ("WaveNet", "feather", classic(8, STD_DIL, STD_DIL, false)),
        ("WaveNet", "nano", nano_config()),
        ("WaveNet", "A2 full (8 ch)", a2_config(8)),
        (
            "LSTM",
            "LSTM 1x16",
            r#"{"input_size": 1, "hidden_size": 16, "num_layers": 1}"#.into(),
        ),
    ];
    let secs = 3.0;
    let n = (48000.0 * secs) as usize;
    let input: Vec<f32> = (0..n).map(|i| 0.3 * (i as f32 * 0.0577).sin()).collect();
    let mut out = vec![0.0; n];
    for (arch, name, cfg) in cases {
        for fast in [true, false] {
            let f = model(arch, &cfg, 3);
            let mut net = f.build().unwrap();
            net.set_fma(fast);
            let t = std::time::Instant::now();
            for (i, o) in input.chunks(64).zip(out.chunks_mut(64)) {
                net.process(i, o);
            }
            let share = t.elapsed().as_secs_f64() / secs * 100.0;
            eprintln!(
                "{name:>16} {}: {share:.2} % of a core",
                if fast { "AVX2/FMA" } else { "portable" }
            );
            if !cfg!(debug_assertions) && name == "standard" && fast {
                assert!(share < 15.0, "{share}");
            }
        }
    }
}

/// Real files (e.g. NeuralAmpModelerCore's example_models) when
/// NIRUNAM_MODELS names a folder: each must load, use every weight and
/// match the reference.
#[test]
fn real_model_files_when_given() {
    let Some(dir) = std::env::var_os("NIRUNAM_MODELS") else {
        return;
    };
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("nam") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        match parse_file(&text) {
            Ok(f) => {
                let err = compare(&f, 4000, 9);
                let mut net = f.build().unwrap();
                net.prewarm();
                let n = 48000;
                let input: Vec<f32> = (0..n).map(|i| 0.3 * (i as f32 * 0.0577).sin()).collect();
                let mut out = vec![0.0; n];
                let t = std::time::Instant::now();
                for (i, o) in input.chunks(64).zip(out.chunks_mut(64)) {
                    net.process(i, o);
                }
                let share = t.elapsed().as_secs_f64() * 100.0;
                let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                eprintln!(
                    "{}: {} {} {} weights, loudness {:?}, error {err:.1e}, {share:.2} % of a core, peak {peak:.3}",
                    p.display(),
                    f.arch().name(),
                    f.size_name(),
                    f.weights.len(),
                    f.loudness
                );
                assert!(err < 1e-5);
            }
            Err(e) => eprintln!("{}: refused: {e}", p.display()),
        }
    }
}
