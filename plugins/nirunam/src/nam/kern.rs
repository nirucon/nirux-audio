//! The building blocks of the fast inference: channel-major history
//! buffers and a register-blocked matrix kernel that runs a whole dilated
//! convolution (every tap of every input channel) over a block of frames.
//!
//! Data is laid out as `[channel][frame]`, so a tap is a contiguous run of
//! frames. The kernel computes 4 output channels x 16 frames at a time in
//! registers; with AVX2 and FMA (detected at run time) that is 8
//! accumulator registers and one load per 4 fused multiply-adds.

/// Frames per inner block.
pub const CH: usize = 128;
/// Frames per register tile.
pub const TILE: usize = 16;
/// Output channels per register tile.
pub const RB: usize = 4;

#[inline(always)]
pub fn fma<const F: bool>(a: f32, b: f32, c: f32) -> f32 {
    if F {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// Whether the fast (fused multiply-add) kernels can run here.
pub fn has_fma() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma")
    }
    #[cfg(target_arch = "aarch64")]
    {
        true
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        false
    }
}

pub fn round_up(n: usize, m: usize) -> usize {
    n.div_ceil(m) * m
}

/// The recent input of a convolution, one row per channel. New frames are
/// written at `pos`; when a block would run past the end, the last `look`
/// frames move back to the start (rare: rows hold several blocks).
#[derive(Clone, Debug)]
pub struct Hist {
    pub data: Vec<f32>,
    pub rows: usize,
    pub stride: usize,
    pub look: usize,
    pub pos: usize,
}

impl Hist {
    pub fn new(rows: usize, look: usize) -> Hist {
        let stride = look + 8 * CH + TILE;
        Hist {
            data: vec![0.0; rows.max(1) * stride],
            rows,
            stride,
            look,
            pos: look,
        }
    }

    /// Make room for a block of up to `CH` frames (plus a tile of slack).
    #[inline]
    pub fn prepare(&mut self) {
        if self.pos + CH + TILE > self.stride {
            let (s, p, l) = (self.stride, self.pos, self.look);
            for r in 0..self.rows {
                self.data.copy_within(r * s + p - l..r * s + p, r * s);
            }
            self.pos = l;
        }
    }

    #[inline]
    pub fn advance(&mut self, n: usize) {
        self.pos += n;
    }

    /// The `n` current frames of row `r`.
    #[inline(always)]
    pub fn cur(&mut self, r: usize, n: usize) -> &mut [f32] {
        let at = r * self.stride + self.pos;
        &mut self.data[at..at + n]
    }

    #[inline(always)]
    pub fn cur_ref(&self, r: usize, n: usize) -> &[f32] {
        let at = r * self.stride + self.pos;
        &self.data[at..at + n]
    }

    pub fn reset(&mut self) {
        self.data.fill(0.0);
        self.pos = self.look;
    }
}

/// out[o][t] = bias[o] + sum_s w[o][s] * src[pos + taps[s] + t]: a whole
/// convolution or 1x1 mix as one small matrix product.
#[derive(Clone, Debug)]
pub struct Gemm {
    pub rows: usize,
    pub nsrc: usize,
    /// Weights by block of `RB` rows: [block][source][RB].
    w: Vec<f32>,
    /// One per row, padded to whole blocks.
    bias: Vec<f32>,
    /// Offset of each source from `pos` in the source buffer.
    taps: Vec<isize>,
}

impl Gemm {
    /// `dense` is row-major (rows x taps.len()).
    pub fn new(rows: usize, dense: &[f32], bias: Option<&[f32]>, taps: Vec<isize>) -> Gemm {
        let nsrc = taps.len();
        assert_eq!(dense.len(), rows * nsrc);
        let blocks = rows.div_ceil(RB);
        let mut w = vec![0.0; blocks * nsrc * RB];
        for o in 0..rows {
            for s in 0..nsrc {
                w[((o / RB) * nsrc + s) * RB + o % RB] = dense[o * nsrc + s];
            }
        }
        let mut b = vec![0.0; blocks * RB];
        if let Some(bias) = bias {
            b[..rows].copy_from_slice(bias);
        }
        Gemm {
            rows,
            nsrc,
            w,
            bias: b,
            taps,
        }
    }

    /// Rows rounded up to whole blocks (the rows `run` writes).
    pub fn rows_pad(&self) -> usize {
        round_up(self.rows, RB)
    }

    /// Run over `n` frames into `out` ([row][CH], `rows_pad` rows). With
    /// `add`, accumulate onto `out` instead of starting from the bias.
    /// Frames up to the next whole tile are computed too (and ignored).
    #[inline(always)]
    pub fn run<const F: bool>(
        &self,
        src: &[f32],
        pos: usize,
        n: usize,
        out: &mut [f32],
        add: bool,
    ) {
        let nsrc = self.nsrc;
        for blk in 0..self.rows.div_ceil(RB) {
            let wb = &self.w[blk * nsrc * RB..(blk + 1) * nsrc * RB];
            let mut t0 = 0;
            while t0 < n {
                let mut acc = [[0.0f32; TILE]; RB];
                for (r, a) in acc.iter_mut().enumerate() {
                    let row = blk * RB + r;
                    if add {
                        a.copy_from_slice(&out[row * CH + t0..row * CH + t0 + TILE]);
                    } else {
                        *a = [self.bias[row]; TILE];
                    }
                }
                for (s, &tap) in self.taps.iter().enumerate() {
                    let at = (pos as isize + tap) as usize + t0;
                    let x: &[f32; TILE] = src[at..at + TILE].try_into().unwrap();
                    let w: &[f32; RB] = wb[s * RB..s * RB + RB].try_into().unwrap();
                    for r in 0..RB {
                        for j in 0..TILE {
                            acc[r][j] = fma::<F>(w[r], x[j], acc[r][j]);
                        }
                    }
                }
                for (r, a) in acc.iter().enumerate() {
                    let row = blk * RB + r;
                    out[row * CH + t0..row * CH + t0 + TILE].copy_from_slice(a);
                }
                t0 += TILE;
            }
        }
    }
}

/// Reads a flat weight list in order.
pub struct Weights<'a> {
    w: &'a [f32],
    i: usize,
}

impl<'a> Weights<'a> {
    pub fn new(w: &'a [f32]) -> Self {
        Weights { w, i: 0 }
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [f32], String> {
        if self.i + n > self.w.len() {
            return Err(format!(
                "the model has {} weights but needs more",
                self.w.len()
            ));
        }
        let s = &self.w[self.i..self.i + n];
        self.i += n;
        Ok(s)
    }

    pub fn one(&mut self) -> Result<f32, String> {
        Ok(self.take(1)?[0])
    }

    pub fn used(&self) -> usize {
        self.i
    }

    /// Every weight must be used, no more and no fewer.
    pub fn finish(&self) -> Result<(), String> {
        if self.i != self.w.len() {
            return Err(format!(
                "the model has {} weights, its layout uses {}",
                self.w.len(),
                self.i
            ));
        }
        Ok(())
    }

    /// A PyTorch Conv1d weight (out, in / groups, kernel) and its bias, as
    /// one dense (out x in) matrix per kernel tap: `[k][o][i]`.
    pub fn conv1d(
        &mut self,
        cin: usize,
        cout: usize,
        k: usize,
        groups: usize,
        bias: bool,
    ) -> Result<(Vec<f32>, Option<Vec<f32>>), String> {
        if groups == 0 || cin % groups != 0 || cout % groups != 0 {
            return Err(format!(
                "{cin} or {cout} channels do not split into {groups} groups"
            ));
        }
        let (ipg, opg) = (cin / groups, cout / groups);
        let mut w = vec![0.0; k * cout * cin];
        for g in 0..groups {
            for i in 0..opg {
                for j in 0..ipg {
                    for kk in 0..k {
                        let o = g * opg + i;
                        let c = g * ipg + j;
                        w[(kk * cout + o) * cin + c] = self.one()?;
                    }
                }
            }
        }
        let b = if bias {
            Some(self.take(cout)?.to_vec())
        } else {
            None
        };
        Ok((w, b))
    }
}

/// Gemm weights for a causal dilated convolution reading `Hist` rows
/// (`[k][o][i]` dense weights from `Weights::conv1d`).
pub fn conv_gemm(
    cin: usize,
    cout: usize,
    k: usize,
    dilation: usize,
    w: &[f32],
    bias: Option<&[f32]>,
    stride: usize,
) -> Gemm {
    let mut taps = Vec::with_capacity(cin * k);
    let mut dense = vec![0.0; cout * cin * k];
    let nsrc = cin * k;
    for c in 0..cin {
        for kk in 0..k {
            let s = c * k + kk;
            taps.push((c * stride) as isize - (dilation * (k - 1 - kk)) as isize);
            for o in 0..cout {
                dense[o * nsrc + s] = w[(kk * cout + o) * cin + c];
            }
        }
    }
    Gemm::new(cout, &dense, bias, taps)
}

/// Gemm weights for a 1x1 mix reading a `[row][CH]` block buffer.
pub fn mix_gemm(cin: usize, cout: usize, w: &[f32], bias: Option<&[f32]>) -> Gemm {
    Gemm::new(cout, w, bias, (0..cin).map(|c| (c * CH) as isize).collect())
}
