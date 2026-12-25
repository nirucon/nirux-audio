//! WaveNet, as NeuralAmpModelerCore runs it (`NAM/wavenet`): layer arrays of
//! dilated convolutions with a mix-in of the input, an activation (plain,
//! gated or blended), a 1x1 back to the residual stream and a sum of every
//! layer into a head. Covers the classic files (standard, lite, feather,
//! nano: version 0.5) and the newer options (bottleneck, per-layer kernel
//! sizes and activations, grouped convolutions, head1x1 and layer1x1,
//! a head convolution with a kernel, the post-stack head). FiLM and a
//! conditioning DSP are refused with a clear message.
use super::act::Act;
use super::kern::{self, conv_gemm, Gemm, Hist, Weights, CH, RB};
use crate::engines::nam::json::Json;

#[derive(Clone, Debug, PartialEq)]
pub enum Gating {
    None,
    /// act(top) * secondary(bottom).
    Gated(Act),
    /// a * act(top) + (1 - a) * top, with a = secondary(bottom).
    Blended(Act),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerCfg {
    pub kernel: usize,
    pub dilation: usize,
    pub act: Act,
    pub gating: Gating,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArrayCfg {
    pub input_size: usize,
    pub condition_size: usize,
    pub channels: usize,
    pub bottleneck: usize,
    pub head_size: usize,
    pub head_kernel: usize,
    pub head_dilation: usize,
    pub head_bias: bool,
    pub groups_input: usize,
    pub groups_mixin: usize,
    /// Groups of the layer1x1 (None: inactive, the residual is the input).
    pub layer1x1: Option<usize>,
    /// (out channels, groups) of the head1x1.
    pub head1x1: Option<(usize, usize)>,
    pub layers: Vec<LayerCfg>,
}

impl ArrayCfg {
    /// What each layer adds into the head.
    pub fn head_in(&self) -> usize {
        self.head1x1.map(|h| h.0).unwrap_or(self.bottleneck)
    }

    pub fn receptive_field(&self) -> usize {
        self.layers
            .iter()
            .map(|l| l.dilation * (l.kernel - 1))
            .sum::<usize>()
            + self.head_dilation * (self.head_kernel - 1)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeadCfg {
    pub channels: usize,
    pub out_channels: usize,
    pub kernels: Vec<usize>,
    pub act: Act,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WaveNetCfg {
    pub arrays: Vec<ArrayCfg>,
    pub head: Option<HeadCfg>,
}

fn int(j: &Json, k: &str) -> Result<usize, String> {
    j.field(k)
        .and_then(Json::as_usize)
        .ok_or_else(|| format!("missing {k}"))
}

fn int_or(j: &Json, k: &str, d: usize) -> Result<usize, String> {
    match j.field(k) {
        None => Ok(d),
        Some(v) => v.as_usize().ok_or_else(|| format!("bad {k}")),
    }
}

fn ints(j: &Json, k: &str) -> Result<Vec<usize>, String> {
    j.field(k)
        .and_then(Json::as_arr)
        .ok_or_else(|| format!("missing {k}"))?
        .iter()
        .map(|v| v.as_usize().ok_or_else(|| format!("bad {k}")))
        .collect()
}

/// Per-layer values given once or as a list.
fn per_layer<T: Clone>(
    j: Option<&Json>,
    n: usize,
    what: &str,
    one: impl Fn(&Json) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    match j {
        Some(Json::Arr(a)) => {
            if a.len() != n {
                return Err(format!("{what}: {} values for {n} layers", a.len()));
            }
            a.iter().map(one).collect()
        }
        Some(v) => Ok(vec![one(v)?; n]),
        None => Err(format!("missing {what}")),
    }
}

impl WaveNetCfg {
    pub fn from_json(c: &Json) -> Result<WaveNetCfg, String> {
        if c.field("condition_dsp").is_some() {
            return Err("WaveNet with a conditioning DSP is not supported".into());
        }
        if int_or(c, "in_channels", 1)? != 1 {
            return Err("only mono models are supported".into());
        }
        let layers = c
            .field("layers")
            .and_then(Json::as_arr)
            .filter(|a| !a.is_empty())
            .ok_or("WaveNet without layers")?;
        let mut arrays = Vec::new();
        for l in layers {
            for key in [
                "conv_pre_film",
                "conv_post_film",
                "input_mixin_pre_film",
                "input_mixin_post_film",
                "activation_pre_film",
                "activation_post_film",
                "layer1x1_post_film",
                "head1x1_post_film",
            ] {
                let active = match l.field(key) {
                    None | Some(Json::Bool(false)) => false,
                    Some(f) => f.field("active").and_then(Json::as_bool).unwrap_or(true),
                };
                if active {
                    return Err("WaveNet with FiLM is not supported".into());
                }
            }
            if l.field("slimmable").is_some_and(|s| s.is_obj()) {
                return Err("slimmable WaveNet is not supported".into());
            }
            let channels = int(l, "channels")?;
            let bottleneck = int_or(l, "bottleneck", channels)?;
            let dilations = ints(l, "dilations")?;
            let n = dilations.len();
            if n == 0 {
                return Err("a layer array without layers".into());
            }
            let kernels = match (l.field("kernel_size"), l.field("kernel_sizes")) {
                (Some(k), None) => vec![k.as_usize().ok_or("bad kernel_size")?; n],
                (None, Some(_)) => {
                    let k = ints(l, "kernel_sizes")?;
                    if k.len() != n {
                        return Err("kernel_sizes and dilations differ in length".into());
                    }
                    k
                }
                _ => return Err("needs kernel_size or kernel_sizes".into()),
            };
            let acts = per_layer(l.field("activation"), n, "activation", Act::from_json)?;
            let gating: Vec<Gating> = if let Some(g) = l.field("gating_mode") {
                let modes = per_layer(Some(g), n, "gating_mode", |v| {
                    v.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "bad gating_mode".to_string())
                })?;
                let second = l.field("secondary_activation");
                let mut out = Vec::with_capacity(n);
                for (i, m) in modes.iter().enumerate() {
                    let sec = || -> Result<Act, String> {
                        match second {
                            None => Ok(Act::Sigmoid),
                            Some(Json::Arr(a)) => match a.get(i) {
                                Some(Json::Null) | None => Ok(Act::Sigmoid),
                                Some(v) => Act::from_json(v),
                            },
                            Some(v) => Act::from_json(v),
                        }
                    };
                    out.push(match m.as_str() {
                        "none" => Gating::None,
                        "gated" => Gating::Gated(sec()?),
                        "blended" => Gating::Blended(sec()?),
                        other => return Err(format!("unknown gating_mode {other}")),
                    });
                }
                out
            } else if l.field("gated").and_then(Json::as_bool) == Some(true) {
                vec![Gating::Gated(Act::Sigmoid); n]
            } else {
                vec![Gating::None; n]
            };
            let layer1x1 = match l.field("layer1x1") {
                None => Some(1),
                Some(v) => {
                    if v.field("active").and_then(Json::as_bool).unwrap_or(true) {
                        Some(int_or(v, "groups", 1)?)
                    } else {
                        None
                    }
                }
            };
            if layer1x1.is_none() && bottleneck != channels {
                return Err("bottleneck differs from channels without a layer1x1".into());
            }
            let head1x1 = match l.field("head1x1") {
                Some(v) if v.field("active").and_then(Json::as_bool) == Some(true) => {
                    Some((int(v, "out_channels")?, int_or(v, "groups", 1)?))
                }
                _ => None,
            };
            let (head_size, head_kernel, head_dilation, head_bias) = match l.field("head") {
                Some(h) if h.is_obj() => (
                    int(h, "out_channels")?,
                    int(h, "kernel_size")?,
                    int_or(h, "head_dilation", 1)?,
                    h.field("bias")
                        .and_then(Json::as_bool)
                        .ok_or("missing head bias")?,
                ),
                _ => (
                    int(l, "head_size")?,
                    1,
                    1,
                    l.field("head_bias")
                        .and_then(Json::as_bool)
                        .ok_or("missing head_bias")?,
                ),
            };
            let cfg = ArrayCfg {
                input_size: int(l, "input_size")?,
                condition_size: int(l, "condition_size")?,
                channels,
                bottleneck,
                head_size,
                head_kernel,
                head_dilation,
                head_bias,
                groups_input: int_or(l, "groups_input", 1)?,
                groups_mixin: int_or(l, "groups_input_mixin", 1)?,
                layer1x1,
                head1x1,
                layers: (0..n)
                    .map(|i| LayerCfg {
                        kernel: kernels[i],
                        dilation: dilations[i],
                        act: acts[i].clone(),
                        gating: gating[i].clone(),
                    })
                    .collect(),
            };
            arrays.push(cfg);
        }
        let head = match c.field("head") {
            None => None,
            Some(h) => Some(HeadCfg {
                channels: int(h, "channels")?,
                out_channels: int(h, "out_channels")?,
                kernels: ints(h, "kernel_sizes")?,
                act: Act::from_json(h.field("activation").ok_or("head without activation")?)?,
            }),
        };
        let cfg = WaveNetCfg { arrays, head };
        cfg.check()?;
        Ok(cfg)
    }

    /// Shapes that must agree (as the reference checks them).
    pub fn check(&self) -> Result<(), String> {
        for (i, a) in self.arrays.iter().enumerate() {
            let bad = |what: &str| Err(format!("layer array {i}: {what}"));
            if a.channels == 0 || a.bottleneck == 0 || a.head_size == 0 || a.head_kernel == 0 {
                return bad("zero size");
            }
            if a.channels > 256 || a.bottleneck > 256 || a.head_size > 256 || a.layers.len() > 256 {
                return bad("too large");
            }
            if a.condition_size != 1 {
                return bad("the condition must be the mono input");
            }
            for l in &a.layers {
                if l.kernel == 0 || l.kernel > 64 || l.dilation == 0 || l.dilation > 65536 {
                    return bad("bad kernel or dilation");
                }
            }
            if i == 0 {
                if a.input_size != 1 {
                    return bad("the first array must take the mono input");
                }
            } else {
                let p = &self.arrays[i - 1];
                if a.input_size != p.channels {
                    return bad("input size differs from the previous channels");
                }
                if a.channels != p.head_size || a.head_in() != p.head_size {
                    return bad("channels differ from the previous head size");
                }
            }
        }
        let last = self.arrays.last().ok_or("no layer arrays")?;
        match &self.head {
            None if last.head_size != 1 => Err("the last head size must be 1".into()),
            Some(h) if h.out_channels != 1 || h.kernels.is_empty() || h.channels == 0 => {
                Err("the head must have one output".into())
            }
            Some(h) if h.kernels.iter().any(|&k| k == 0 || k > 64) => Err("bad head kernel".into()),
            _ => Ok(()),
        }
    }

    /// Zero samples to run after loading so the state settles.
    pub fn prewarm(&self) -> usize {
        1 + self
            .arrays
            .iter()
            .map(ArrayCfg::receptive_field)
            .sum::<usize>()
            + self
                .head
                .as_ref()
                .map(|h| h.kernels.iter().map(|k| k - 1).sum::<usize>())
                .unwrap_or(0)
    }
}

struct Layer {
    hist: Hist,
    conv: Gemm,
    mixin: Gemm,
    l1: Option<Gemm>,
    h1: Option<Gemm>,
    act: Act,
    gating: Gating,
    bottleneck: usize,
}

struct Array {
    rechannel: Gemm,
    layers: Vec<Layer>,
    head_hist: Hist,
    head_conv: Gemm,
    /// The last layer's residual output ([channels][CH]).
    out: Vec<f32>,
    /// The head convolution's output ([head_size padded][CH]).
    head_out: Vec<f32>,
    channels: usize,
    head_in: usize,
}

struct HeadConv {
    hist: Hist,
    conv: Gemm,
    act: Act,
    cin: usize,
}

pub struct WaveNet {
    arrays: Vec<Array>,
    head: Vec<HeadConv>,
    head_scale: f32,
    fma: bool,
    cond: Vec<f32>,
    z: Vec<f32>,
    tmp: Vec<f32>,
    /// The post-stack head's working block.
    work: Vec<f32>,
    pub prewarm: usize,
}

impl WaveNet {
    pub fn new(cfg: &WaveNetCfg, weights: &[f32]) -> Result<WaveNet, String> {
        let mut w = Weights::new(weights);
        let mut arrays = Vec::new();
        let mut zrows = RB;
        for a in &cfg.arrays {
            let (rw, _) = w.conv1d(a.input_size, a.channels, 1, 1, false)?;
            let rechannel = kern::mix_gemm(a.input_size, a.channels, &rw, None);
            let mut layers = Vec::new();
            for l in &a.layers {
                let zc = if l.gating == Gating::None {
                    a.bottleneck
                } else {
                    2 * a.bottleneck
                };
                let hist = Hist::new(a.channels, l.dilation * (l.kernel - 1));
                let (cw, cb) = w.conv1d(a.channels, zc, l.kernel, a.groups_input, true)?;
                let conv = conv_gemm(
                    a.channels,
                    zc,
                    l.kernel,
                    l.dilation,
                    &cw,
                    cb.as_deref(),
                    hist.stride,
                );
                let (mw, _) = w.conv1d(a.condition_size, zc, 1, a.groups_mixin, false)?;
                let mixin = kern::mix_gemm(a.condition_size, zc, &mw, None);
                let l1 = match a.layer1x1 {
                    Some(g) => {
                        let (lw, lb) = w.conv1d(a.bottleneck, a.channels, 1, g, true)?;
                        Some(kern::mix_gemm(a.bottleneck, a.channels, &lw, lb.as_deref()))
                    }
                    None => None,
                };
                let h1 = match a.head1x1 {
                    Some((out, g)) => {
                        let (hw, hb) = w.conv1d(a.bottleneck, out, 1, g, true)?;
                        Some(kern::mix_gemm(a.bottleneck, out, &hw, hb.as_deref()))
                    }
                    None => None,
                };
                zrows = zrows
                    .max(kern::round_up(zc, RB))
                    .max(kern::round_up(a.channels, RB))
                    .max(kern::round_up(a.head_in(), RB));
                layers.push(Layer {
                    hist,
                    conv,
                    mixin,
                    l1,
                    h1,
                    act: l.act.clone(),
                    gating: l.gating.clone(),
                    bottleneck: a.bottleneck,
                });
            }
            let head_in = a.head_in();
            let head_hist = Hist::new(head_in, a.head_dilation * (a.head_kernel - 1));
            let (hw, hb) = w.conv1d(head_in, a.head_size, a.head_kernel, 1, a.head_bias)?;
            let head_conv = conv_gemm(
                head_in,
                a.head_size,
                a.head_kernel,
                a.head_dilation,
                &hw,
                hb.as_deref(),
                head_hist.stride,
            );
            arrays.push(Array {
                rechannel,
                layers,
                head_hist,
                head_conv,
                out: vec![0.0; kern::round_up(a.channels, RB) * CH],
                head_out: vec![0.0; kern::round_up(a.head_size, RB) * CH],
                channels: a.channels,
                head_in,
            });
        }
        let mut head = Vec::new();
        let mut wrows = RB;
        if let Some(h) = &cfg.head {
            let mut cin = cfg.arrays.last().map(|a| a.head_size).unwrap_or(1);
            for (i, &k) in h.kernels.iter().enumerate() {
                let cout = if i + 1 == h.kernels.len() {
                    h.out_channels
                } else {
                    h.channels
                };
                let hist = Hist::new(cin, k - 1);
                let (cw, cb) = w.conv1d(cin, cout, k, 1, true)?;
                let conv = conv_gemm(cin, cout, k, 1, &cw, cb.as_deref(), hist.stride);
                wrows = wrows
                    .max(kern::round_up(cin, RB))
                    .max(kern::round_up(cout, RB));
                head.push(HeadConv {
                    hist,
                    conv,
                    act: h.act.clone(),
                    cin,
                });
                cin = cout;
            }
        }
        let head_scale = w.one()?;
        w.finish()?;
        Ok(WaveNet {
            arrays,
            head,
            head_scale,
            fma: kern::has_fma(),
            cond: vec![0.0; RB * CH],
            z: vec![0.0; zrows * CH],
            tmp: vec![0.0; zrows * CH],
            work: vec![0.0; wrows * CH],
            prewarm: cfg.prewarm(),
        })
    }

    pub fn reset(&mut self) {
        for a in &mut self.arrays {
            for l in &mut a.layers {
                l.hist.reset();
            }
            a.head_hist.reset();
        }
        for h in &mut self.head {
            h.hist.reset();
        }
    }

    /// Use the portable kernels even where FMA exists (for tests).
    pub fn set_fma(&mut self, on: bool) {
        self.fma = on && kern::has_fma();
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        for (i, o) in input.chunks(CH).zip(output.chunks_mut(CH)) {
            if self.fma {
                #[cfg(target_arch = "x86_64")]
                // SAFETY: `fma` is only set when the CPU has AVX2 and FMA.
                unsafe {
                    self.block_fma(i, o)
                }
                #[cfg(not(target_arch = "x86_64"))]
                self.block::<true>(i, o);
            } else {
                self.block::<false>(i, o);
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn block_fma(&mut self, input: &[f32], output: &mut [f32]) {
        self.block::<true>(input, output);
    }

    #[inline(always)]
    fn block<const F: bool>(&mut self, input: &[f32], output: &mut [f32]) {
        let n = input.len();
        self.cond[..n].copy_from_slice(input);
        let (z, tmp) = (&mut self.z, &mut self.tmp);
        for ai in 0..self.arrays.len() {
            let (before, rest) = self.arrays.split_at_mut(ai);
            let a = &mut rest[0];
            let prev = before.last();
            // The head accumulator starts from the previous array's head.
            a.head_hist.prepare();
            for r in 0..a.head_in {
                let dst = a.head_hist.cur(r, n);
                match prev {
                    Some(p) => dst.copy_from_slice(&p.head_out[r * CH..r * CH + n]),
                    None => dst.fill(0.0),
                }
            }
            // Rechannel into the first layer's history.
            let src: &[f32] = match prev {
                Some(p) => &p.out,
                None => &self.cond,
            };
            a.rechannel.run::<F>(src, 0, n, tmp, false);
            {
                let h = &mut a.layers[0].hist;
                h.prepare();
                for r in 0..a.channels {
                    h.cur(r, n).copy_from_slice(&tmp[r * CH..r * CH + n]);
                }
            }
            let nl = a.layers.len();
            for li in 0..nl {
                let (cur, next) = a.layers.split_at_mut(li + 1);
                let l = &mut cur[li];
                let b = l.bottleneck;
                l.conv.run::<F>(&l.hist.data, l.hist.pos, n, z, false);
                l.mixin.run::<F>(&self.cond, 0, n, z, true);
                match &l.gating {
                    Gating::None => {
                        for r in 0..b {
                            l.act.apply(&mut z[r * CH..r * CH + n], r);
                        }
                    }
                    Gating::Gated(sec) | Gating::Blended(sec) => {
                        let blend = matches!(l.gating, Gating::Blended(_));
                        let (top, bottom) = z.split_at_mut(b * CH);
                        for r in 0..b {
                            let t = &mut top[r * CH..r * CH + n];
                            let g = &mut bottom[r * CH..r * CH + n];
                            sec.apply(g, r);
                            if blend {
                                for (t, g) in t.iter_mut().zip(g.iter()) {
                                    let pre = *t;
                                    let act = l.act.one(pre, r);
                                    *t = g * act + (1.0 - g) * pre;
                                }
                            } else {
                                l.act.apply(t, r);
                                for (t, g) in t.iter_mut().zip(g.iter()) {
                                    *t *= g;
                                }
                            }
                        }
                    }
                }
                // Into the head.
                if let Some(h1) = &l.h1 {
                    h1.run::<F>(z, 0, n, tmp, false);
                    for r in 0..a.head_in {
                        add(a.head_hist.cur(r, n), &tmp[r * CH..r * CH + n]);
                    }
                } else {
                    for r in 0..a.head_in {
                        add(a.head_hist.cur(r, n), &z[r * CH..r * CH + n]);
                    }
                }
                // The residual to the next layer.
                if let Some(l1) = &l.l1 {
                    l1.run::<F>(z, 0, n, tmp, false);
                } else {
                    tmp[..a.channels * CH].fill(0.0);
                }
                let dst_hist = next.first_mut().map(|nl| {
                    nl.hist.prepare();
                    &mut nl.hist
                });
                match dst_hist {
                    Some(d) => {
                        for r in 0..a.channels {
                            let x = l.hist.cur_ref(r, n);
                            let y = &tmp[r * CH..r * CH + n];
                            for ((o, x), y) in d.cur(r, n).iter_mut().zip(x).zip(y) {
                                *o = x + y;
                            }
                        }
                    }
                    None => {
                        for r in 0..a.channels {
                            let x = l.hist.cur_ref(r, n);
                            let y = &tmp[r * CH..r * CH + n];
                            for ((o, x), y) in a.out[r * CH..r * CH + n].iter_mut().zip(x).zip(y) {
                                *o = x + y;
                            }
                        }
                    }
                }
                l.hist.advance(n);
            }
            a.head_conv.run::<F>(
                &a.head_hist.data,
                a.head_hist.pos,
                n,
                &mut a.head_out,
                false,
            );
            a.head_hist.advance(n);
        }
        let last = self.arrays.last().expect("a layer array");
        let s = self.head_scale;
        if self.head.is_empty() {
            for (o, v) in output.iter_mut().zip(&last.head_out[..n]) {
                *o = s * v;
            }
            return;
        }
        let work = &mut self.work;
        for r in 0..self.head[0].cin {
            for (o, v) in work[r * CH..r * CH + n]
                .iter_mut()
                .zip(&last.head_out[r * CH..r * CH + n])
            {
                *o = s * v;
            }
        }
        for h in &mut self.head {
            h.hist.prepare();
            for r in 0..h.cin {
                let x = &mut work[r * CH..r * CH + n];
                h.act.apply(x, r);
                h.hist.cur(r, n).copy_from_slice(x);
            }
            h.conv.run::<F>(&h.hist.data, h.hist.pos, n, work, false);
            h.hist.advance(n);
        }
        output.copy_from_slice(&work[..n]);
    }
}

#[inline(always)]
fn add(dst: &mut [f32], src: &[f32]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d += s;
    }
}
