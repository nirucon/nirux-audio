//! LSTM, ConvNet and Linear models (NeuralAmpModelerCore `lstm`, `convnet`,
//! `linear`), mono in and out.
use super::act::{sigmoid, tanh, Act};
use super::kern::{self, conv_gemm, fma, Gemm, Hist, Weights, CH, RB};
use crate::engines::nam::json::Json;

fn int(j: &Json, k: &str) -> Result<usize, String> {
    j.field(k)
        .and_then(Json::as_usize)
        .ok_or_else(|| format!("missing {k}"))
}

fn mono(c: &Json) -> Result<(), String> {
    for k in ["in_channels", "out_channels"] {
        if let Some(v) = c.field(k) {
            if v.as_usize() != Some(1) {
                return Err("only mono models are supported".into());
            }
        }
    }
    Ok(())
}

// LSTM =======================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct LstmCfg {
    pub layers: usize,
    pub input: usize,
    pub hidden: usize,
}

impl LstmCfg {
    pub fn from_json(c: &Json) -> Result<LstmCfg, String> {
        mono(c)?;
        let cfg = LstmCfg {
            layers: int(c, "num_layers")?,
            input: int(c, "input_size")?,
            hidden: int(c, "hidden_size")?,
        };
        if cfg.input != 1 {
            return Err("only mono LSTMs are supported".into());
        }
        if cfg.hidden == 0 || cfg.hidden > 512 || cfg.layers > 16 {
            return Err("LSTM size out of range".into());
        }
        Ok(cfg)
    }
}

struct Cell {
    input: usize,
    hidden: usize,
    /// Column-major (one column of 4H per input of [x; h]).
    wt: Vec<f32>,
    b: Vec<f32>,
    xh: Vec<f32>,
    c: Vec<f32>,
    ifgo: Vec<f32>,
    h0: Vec<f32>,
    c0: Vec<f32>,
}

pub struct Lstm {
    cells: Vec<Cell>,
    head_w: Vec<f32>,
    head_b: f32,
    fma: bool,
    /// Half a second, as the reference settles an LSTM.
    pub prewarm: usize,
}

impl Lstm {
    pub fn new(cfg: &LstmCfg, weights: &[f32], sample_rate: f64) -> Result<Lstm, String> {
        let mut w = Weights::new(weights);
        let h = cfg.hidden;
        let mut cells = Vec::new();
        for i in 0..cfg.layers {
            let input = if i == 0 { cfg.input } else { h };
            let cols = input + h;
            // Row-major (4H x cols) in the file, as PyTorch stores it.
            let rm = w.take(4 * h * cols)?;
            let mut wt = vec![0.0; 4 * h * cols];
            for r in 0..4 * h {
                for c in 0..cols {
                    wt[c * 4 * h + r] = rm[r * cols + c];
                }
            }
            let b = w.take(4 * h)?.to_vec();
            let h0 = w.take(h)?.to_vec();
            let c0 = w.take(h)?.to_vec();
            let mut xh = vec![0.0; cols];
            xh[input..].copy_from_slice(&h0);
            cells.push(Cell {
                input,
                hidden: h,
                wt,
                b,
                xh,
                c: c0.clone(),
                ifgo: vec![0.0; 4 * h],
                h0,
                c0,
            });
        }
        let head_w = w.take(h)?.to_vec();
        let head_b = w.one()?;
        w.finish()?;
        Ok(Lstm {
            cells,
            head_w,
            head_b,
            fma: kern::has_fma(),
            prewarm: ((0.5 * sample_rate) as usize).max(1),
        })
    }

    pub fn reset(&mut self) {
        for c in &mut self.cells {
            let i = c.input;
            c.xh[i..].copy_from_slice(&c.h0);
            c.c.copy_from_slice(&c.c0);
        }
    }

    pub fn set_fma(&mut self, on: bool) {
        self.fma = on && kern::has_fma();
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        if self.fma {
            #[cfg(target_arch = "x86_64")]
            // SAFETY: `fma` is only set when the CPU has AVX2 and FMA.
            unsafe {
                self.run_fma(input, output)
            }
            #[cfg(not(target_arch = "x86_64"))]
            self.run::<true>(input, output);
        } else {
            self.run::<false>(input, output);
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn run_fma(&mut self, input: &[f32], output: &mut [f32]) {
        self.run::<true>(input, output);
    }

    #[inline(always)]
    fn run<const F: bool>(&mut self, input: &[f32], output: &mut [f32]) {
        for (x, y) in input.iter().zip(output.iter_mut()) {
            if self.cells.is_empty() {
                *y = *x;
                continue;
            }
            let mut prev_h: Option<usize> = None;
            for ci in 0..self.cells.len() {
                let (before, rest) = self.cells.split_at_mut(ci);
                let c = &mut rest[0];
                match prev_h {
                    None => c.xh[0] = *x,
                    Some(_) => {
                        let p = &before[ci - 1];
                        let (pi, ph) = (p.input, p.hidden);
                        c.xh[..ph].copy_from_slice(&p.xh[pi..pi + ph]);
                    }
                }
                prev_h = Some(ci);
                let h4 = 4 * c.hidden;
                c.ifgo.copy_from_slice(&c.b);
                for (j, &v) in c.xh.iter().enumerate() {
                    let col = &c.wt[j * h4..(j + 1) * h4];
                    for (a, w) in c.ifgo.iter_mut().zip(col) {
                        *a = fma::<F>(*w, v, *a);
                    }
                }
                let h = c.hidden;
                let (i_, rest) = c.ifgo.split_at(h);
                let (f_, rest) = rest.split_at(h);
                let (g_, o_) = rest.split_at(h);
                for (k, cell) in c.c.iter_mut().enumerate() {
                    *cell = sigmoid(f_[k]) * *cell + sigmoid(i_[k]) * tanh(g_[k]);
                }
                let inp = c.input;
                for ((hk, o), cell) in c.xh[inp..inp + h].iter_mut().zip(o_).zip(&c.c) {
                    *hk = sigmoid(*o) * tanh(*cell);
                }
            }
            let last = self.cells.last().expect("a cell");
            let hs = &last.xh[last.input..];
            let mut acc = self.head_b;
            for (w, v) in self.head_w.iter().zip(hs) {
                acc = fma::<F>(*w, *v, acc);
            }
            *y = acc;
        }
    }
}

// ConvNet ====================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct ConvNetCfg {
    pub channels: usize,
    pub dilations: Vec<usize>,
    pub batchnorm: bool,
    pub act: Act,
    pub groups: usize,
}

impl ConvNetCfg {
    pub fn from_json(c: &Json) -> Result<ConvNetCfg, String> {
        mono(c)?;
        let dilations: Vec<usize> = c
            .field("dilations")
            .and_then(Json::as_arr)
            .ok_or("missing dilations")?
            .iter()
            .map(|v| {
                v.as_usize()
                    .filter(|&d| d > 0 && d <= 65536)
                    .ok_or("bad dilation")
            })
            .collect::<Result<_, _>>()?;
        let cfg = ConvNetCfg {
            channels: int(c, "channels")?,
            dilations,
            batchnorm: c
                .field("batchnorm")
                .and_then(Json::as_bool)
                .ok_or("missing batchnorm")?,
            act: Act::from_json(c.field("activation").ok_or("missing activation")?)?,
            groups: match c.field("groups") {
                None => 1,
                Some(g) => g.as_usize().ok_or("bad groups")?,
            },
        };
        if cfg.dilations.is_empty() || cfg.channels == 0 || cfg.channels > 256 {
            return Err("ConvNet size out of range".into());
        }
        Ok(cfg)
    }

    pub fn prewarm(&self) -> usize {
        1 + self.dilations.iter().sum::<usize>()
    }
}

struct Block {
    hist: Hist,
    conv: Gemm,
    /// Batch norm folded into a scale and an offset per channel.
    bn: Option<(Vec<f32>, Vec<f32>)>,
    cin: usize,
}

pub struct ConvNet {
    blocks: Vec<Block>,
    act: Act,
    channels: usize,
    head_w: Vec<f32>,
    head_b: f32,
    out: Vec<f32>,
    fma: bool,
    pub prewarm: usize,
}

impl ConvNet {
    pub fn new(cfg: &ConvNetCfg, weights: &[f32]) -> Result<ConvNet, String> {
        let mut w = Weights::new(weights);
        let ch = cfg.channels;
        let mut blocks = Vec::new();
        for (i, &d) in cfg.dilations.iter().enumerate() {
            let cin = if i == 0 { 1 } else { ch };
            let hist = Hist::new(cin, d);
            let (cw, cb) = w.conv1d(cin, ch, 2, cfg.groups, !cfg.batchnorm)?;
            let conv = conv_gemm(cin, ch, 2, d, &cw, cb.as_deref(), hist.stride);
            let bn = if cfg.batchnorm {
                let mean = w.take(ch)?;
                let var = w.take(ch)?;
                let wt = w.take(ch)?;
                let bias = w.take(ch)?;
                let eps = w.one()?;
                let scale: Vec<f32> = (0..ch).map(|k| wt[k] / (eps + var[k]).sqrt()).collect();
                let loc = (0..ch).map(|k| bias[k] - scale[k] * mean[k]).collect();
                Some((scale, loc))
            } else {
                None
            };
            blocks.push(Block {
                hist,
                conv,
                bn,
                cin,
            });
        }
        let head_w = w.take(ch)?.to_vec();
        let head_b = w.one()?;
        w.finish()?;
        Ok(ConvNet {
            blocks,
            act: cfg.act.clone(),
            channels: ch,
            head_w,
            head_b,
            out: vec![0.0; kern::round_up(ch, RB) * CH],
            fma: kern::has_fma(),
            prewarm: cfg.prewarm(),
        })
    }

    pub fn reset(&mut self) {
        for b in &mut self.blocks {
            b.hist.reset();
        }
    }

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
        let ch = self.channels;
        {
            let h = &mut self.blocks[0].hist;
            h.prepare();
            h.cur(0, n).copy_from_slice(input);
        }
        for bi in 0..self.blocks.len() {
            let (cur, next) = self.blocks.split_at_mut(bi + 1);
            let b = &mut cur[bi];
            debug_assert!(b.cin <= b.hist.rows);
            b.conv
                .run::<F>(&b.hist.data, b.hist.pos, n, &mut self.out, false);
            b.hist.advance(n);
            for r in 0..ch {
                let row = &mut self.out[r * CH..r * CH + n];
                if let Some((s, l)) = &b.bn {
                    for v in row.iter_mut() {
                        *v = *v * s[r] + l[r];
                    }
                }
                self.act.apply(row, r);
            }
            if let Some(nb) = next.first_mut() {
                nb.hist.prepare();
                for r in 0..ch {
                    nb.hist
                        .cur(r, n)
                        .copy_from_slice(&self.out[r * CH..r * CH + n]);
                }
            }
        }
        for (t, y) in output.iter_mut().enumerate().take(n) {
            let mut acc = self.head_b;
            for r in 0..ch {
                acc = fma::<F>(self.head_w[r], self.out[r * CH + t], acc);
            }
            *y = acc;
        }
    }
}

// Linear =====================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct LinearCfg {
    pub receptive_field: usize,
    pub bias: bool,
}

impl LinearCfg {
    pub fn from_json(c: &Json) -> Result<LinearCfg, String> {
        mono(c)?;
        let cfg = LinearCfg {
            receptive_field: int(c, "receptive_field")?,
            bias: c
                .field("bias")
                .and_then(Json::as_bool)
                .ok_or("missing bias")?,
        };
        if cfg.receptive_field == 0 || cfg.receptive_field > 1 << 20 {
            return Err("Linear size out of range".into());
        }
        Ok(cfg)
    }
}

/// y[n] = bias + sum_j w[j] x[n - j].
pub struct Linear {
    /// Reversed, so a window of the history dots straight with it.
    rev: Vec<f32>,
    bias: f32,
    hist: Vec<f32>,
    pos: usize,
}

impl Linear {
    pub fn new(cfg: &LinearCfg, weights: &[f32]) -> Result<Linear, String> {
        let mut w = Weights::new(weights);
        let rf = cfg.receptive_field;
        let mut rev = w.take(rf)?.to_vec();
        rev.reverse();
        let bias = if cfg.bias { w.one()? } else { 0.0 };
        w.finish()?;
        Ok(Linear {
            rev,
            bias,
            hist: vec![0.0; rf + 8 * CH],
            pos: rf - 1,
        })
    }

    pub fn reset(&mut self) {
        self.hist.fill(0.0);
        self.pos = self.rev.len() - 1;
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        let rf = self.rev.len();
        for (x, y) in input.iter().zip(output.iter_mut()) {
            // `pos` is where the next sample goes; rf - 1 older ones precede it.
            if self.pos >= self.hist.len() {
                let p = self.pos;
                self.hist.copy_within(p + 1 - rf..p, 0);
                self.pos = rf - 1;
            }
            let at = self.pos;
            self.hist[at] = *x;
            self.pos += 1;
            let win = &self.hist[at + 1 - rf..=at];
            let mut acc = [0.0f32; 8];
            let mut chunks = win.chunks_exact(8);
            let mut wch = self.rev.chunks_exact(8);
            for (a, b) in (&mut chunks).zip(&mut wch) {
                for k in 0..8 {
                    acc[k] += a[k] * b[k];
                }
            }
            let mut s: f32 = acc.iter().sum();
            for (a, b) in chunks.remainder().iter().zip(wch.remainder()) {
                s += a * b;
            }
            *y = self.bias + s;
        }
    }
}
