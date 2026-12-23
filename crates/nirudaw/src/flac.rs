//! A small FLAC encoder for ARCHIVE (1.5.0, `mediatools`): fixed
//! predictors (orders 0 to 4), partitioned Rice coding (RICE2 parameters),
//! constant and verbatim subframes, independent or left/side, side/right
//! and mid/side stereo, CRC-8/CRC-16 and the MD5 of the samples in
//! STREAMINFO, so `flac -t` and every decoder accept the files. Decoding
//! is claxon's (`decode_ints`).
//!
//! Only integer samples: NIRUDAW's media are 32-bit float WAV, and a file
//! goes to FLAC only when every sample is exactly an integer of 16 or 24
//! bits over 2^15 or 2^23 (`int_grid`), so it comes back bit for bit.
use std::io::Write;
use std::path::Path;

/// Frames per FLAC block.
pub const BLOCK: usize = 4096;

/// The bit depth (16 or 24) at which every sample of `chans` is exactly
/// an integer over 2^(bits-1) that comes back to the same float bits,
/// else None (a float file stays a float WAV).
pub fn int_grid(chans: &[Vec<f32>]) -> Option<u32> {
    let mut all16 = true;
    for c in chans {
        for &x in c {
            let v = x * 8_388_608.0;
            if !(-8_388_608.0..=8_388_607.0).contains(&v) || v != v.trunc() {
                return None;
            }
            let i = v as i32;
            if (i as f32 / 8_388_608.0).to_bits() != x.to_bits() {
                // -0.0 and the like.
                return None;
            }
            if i & 0xff != 0 {
                all16 = false;
            }
        }
    }
    Some(if all16 { 16 } else { 24 })
}

/// The integers of `chans` at `bits` (see `int_grid`).
pub fn to_ints(chans: &[Vec<f32>], bits: u32) -> Vec<Vec<i32>> {
    let scale = (1u32 << (bits - 1)) as f32;
    chans
        .iter()
        .map(|c| c.iter().map(|&x| (x * scale) as i32).collect())
        .collect()
}

/// Back to floats (exactly the floats `to_ints` was given).
pub fn to_floats(ints: &[Vec<i32>], bits: u32) -> Vec<Vec<f32>> {
    let scale = (1u32 << (bits - 1)) as f32;
    ints.iter()
        .map(|c| c.iter().map(|&i| i as f32 / scale).collect())
        .collect()
}

// ------------------------------------------------------------------ bits

struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn new() -> Bits {
        Bits {
            out: Vec::new(),
            acc: 0,
            n: 0,
        }
    }

    /// The low `bits` (at most 32) of `v`.
    fn put(&mut self, v: u64, bits: u32) {
        if bits == 0 {
            return;
        }
        let v = if bits >= 64 {
            v
        } else {
            v & ((1u64 << bits) - 1)
        };
        self.acc = (self.acc << bits) | v;
        self.n += bits;
        while self.n >= 8 {
            self.n -= 8;
            self.out.push((self.acc >> self.n) as u8);
        }
        if self.n == 0 {
            self.acc = 0;
        } else {
            self.acc &= (1u64 << self.n) - 1;
        }
    }

    fn signed(&mut self, v: i64, bits: u32) {
        self.put(v as u64, bits);
    }

    /// `q` zeros and a one.
    fn unary(&mut self, mut q: u64) {
        while q >= 32 {
            self.put(0, 32);
            q -= 32;
        }
        self.put(1, q as u32 + 1);
    }

    fn align(&mut self) {
        if self.n > 0 {
            let pad = 8 - self.n;
            self.put(0, pad);
        }
    }
}

// ------------------------------------------------------------------- crc

fn crc8(d: &[u8]) -> u8 {
    let mut c = 0u8;
    for &b in d {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
        }
    }
    c
}

fn crc16(d: &[u8]) -> u16 {
    let mut c = 0u16;
    for &b in d {
        c ^= (b as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
        }
    }
    c
}

// ------------------------------------------------------------------- md5

/// MD5 (RFC 1321) of a stream, fed in pieces.
pub struct Md5 {
    s: [u32; 4],
    buf: Vec<u8>,
    len: u64,
}

impl Default for Md5 {
    fn default() -> Self {
        Md5 {
            s: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476],
            buf: Vec::with_capacity(64),
            len: 0,
        }
    }
}

const MD5_K: [u32; 64] = {
    // floor(abs(sin(i + 1)) * 2^32)
    [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ]
};
const MD5_R: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

impl Md5 {
    fn block(&mut self, b: &[u8]) {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        }
        let [mut a, mut bb, mut c, mut d] = self.s;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((bb & c) | (!bb & d), i),
                1 => ((d & bb) | (!d & c), (5 * i + 1) % 16),
                2 => (bb ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (bb | !d), (7 * i) % 16),
            };
            let t = d;
            d = c;
            c = bb;
            bb = bb.wrapping_add(
                a.wrapping_add(f)
                    .wrapping_add(MD5_K[i])
                    .wrapping_add(m[g])
                    .rotate_left(MD5_R[i]),
            );
            a = t;
        }
        self.s[0] = self.s[0].wrapping_add(a);
        self.s[1] = self.s[1].wrapping_add(bb);
        self.s[2] = self.s[2].wrapping_add(c);
        self.s[3] = self.s[3].wrapping_add(d);
    }

    pub fn update(&mut self, mut d: &[u8]) {
        self.len += d.len() as u64;
        if !self.buf.is_empty() {
            let take = (64 - self.buf.len()).min(d.len());
            self.buf.extend_from_slice(&d[..take]);
            d = &d[take..];
            if self.buf.len() == 64 {
                let b = std::mem::take(&mut self.buf);
                self.block(&b);
                self.buf = b;
                self.buf.clear();
            }
        }
        while d.len() >= 64 {
            self.block(&d[..64]);
            d = &d[64..];
        }
        self.buf.extend_from_slice(d);
    }

    pub fn finish(mut self) -> [u8; 16] {
        let bits = self.len.wrapping_mul(8);
        let mut pad = vec![0x80u8];
        while (self.buf.len() + pad.len()) % 64 != 56 {
            pad.push(0);
        }
        pad.extend_from_slice(&bits.to_le_bytes());
        let len = self.len;
        self.update(&pad);
        self.len = len;
        let mut out = [0u8; 16];
        for (i, w) in self.s.iter().enumerate() {
            out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        out
    }
}

// --------------------------------------------------------------- encoder

/// The residual of fixed predictor `order` (0..=4) at sample `i` (i >=
/// order).
#[inline]
fn fixed_res(x: &[i64], i: usize, order: usize) -> i64 {
    match order {
        0 => x[i],
        1 => x[i] - x[i - 1],
        2 => x[i] - 2 * x[i - 1] + x[i - 2],
        3 => x[i] - 3 * x[i - 1] + 3 * x[i - 2] - x[i - 3],
        _ => x[i] - 4 * x[i - 1] + 6 * x[i - 2] - 4 * x[i - 3] + x[i - 4],
    }
}

#[inline]
fn zigzag(r: i64) -> u64 {
    ((r << 1) ^ (r >> 63)) as u64
}

/// The best Rice parameter for `n` values summing to `sum` (zigzagged)
/// and its estimated bits.
fn rice_param(sum: u64, n: u64) -> (u32, u64) {
    let mut best = (0u32, u64::MAX);
    let est = |k: u32| n * (k as u64 + 1) + (sum >> k);
    let guess = if n == 0 || sum <= n {
        0
    } else {
        63 - (sum / n).leading_zeros()
    };
    for k in guess.saturating_sub(1)..=(guess + 1).min(30) {
        let b = est(k);
        if b < best.1 {
            best = (k, b);
        }
    }
    best
}

/// A planned fixed subframe: its order, partition order and parameters,
/// and the estimated bits.
struct Plan {
    order: usize,
    porder: u32,
    params: Vec<u32>,
    bits: u64,
}

/// The cheapest fixed predictor and partitioning for `x` at `bps`.
fn plan_fixed(x: &[i64], bps: u32) -> Option<Plan> {
    let n = x.len();
    let mut best: Option<Plan> = None;
    // The finest partitioning tried: 2^8 partitions or fewer.
    let max_p = (0..=8u32)
        .rev()
        .find(|p| n % (1usize << p) == 0)
        .unwrap_or(0);
    for order in 0..=4usize.min(n.saturating_sub(1)) {
        let fine = 1usize << max_p;
        let plen = n / fine;
        // Sums of zigzagged residuals per finest partition.
        let mut sums = vec![0u64; fine];
        let mut counts = vec![0u64; fine];
        for i in order..n {
            let k = i / plen;
            sums[k] += zigzag(fixed_res(x, i, order));
            counts[k] += 1;
        }
        let mut p = max_p;
        loop {
            let parts = 1usize << p;
            let ok = n / parts > order;
            if ok {
                let mut bits = 0u64;
                let mut params = Vec::with_capacity(parts);
                for j in 0..parts {
                    let (k, b) = rice_param(sums[j], counts[j]);
                    params.push(k);
                    bits += b + 5;
                }
                bits += order as u64 * bps as u64 + 8 + 2 + 4;
                if best.as_ref().is_none_or(|b| bits < b.bits) {
                    best = Some(Plan {
                        order,
                        porder: p,
                        params,
                        bits,
                    });
                }
            }
            if p == 0 {
                break;
            }
            // Merge pairs for the next coarser partitioning.
            let half = parts / 2;
            for j in 0..half {
                sums[j] = sums[2 * j] + sums[2 * j + 1];
                counts[j] = counts[2 * j] + counts[2 * j + 1];
            }
            sums.truncate(half);
            counts.truncate(half);
            p -= 1;
        }
    }
    best
}

/// The estimated bits of `x` as its best subframe.
fn subframe_bits(x: &[i64], bps: u32) -> u64 {
    if x.iter().all(|v| *v == x[0]) {
        return 8 + bps as u64;
    }
    let verbatim = 8 + x.len() as u64 * bps as u64;
    plan_fixed(x, bps).map_or(verbatim, |p| p.bits.min(verbatim))
}

fn write_subframe(w: &mut Bits, x: &[i64], bps: u32) {
    if x.iter().all(|v| *v == x[0]) {
        w.put(0, 8); // constant
        w.signed(x[0], bps);
        return;
    }
    let verbatim = x.len() as u64 * bps as u64;
    match plan_fixed(x, bps) {
        Some(p) if p.bits < verbatim => {
            w.put(0, 1);
            w.put(0b001000 | p.order as u64, 6);
            w.put(0, 1);
            for &v in &x[..p.order] {
                w.signed(v, bps);
            }
            // RICE2 (5-bit parameters).
            w.put(1, 2);
            w.put(p.porder as u64, 4);
            let parts = 1usize << p.porder;
            let plen = x.len() / parts;
            for (j, &k) in p.params.iter().enumerate() {
                w.put(k as u64, 5);
                let from = if j == 0 { p.order } else { j * plen };
                for i in from..(j + 1) * plen {
                    let u = zigzag(fixed_res(x, i, p.order));
                    w.unary(u >> k);
                    w.put(u, k);
                }
            }
        }
        _ => {
            w.put(0b0000_0010, 8); // verbatim
            for &v in x {
                w.signed(v, bps);
            }
        }
    }
}

/// A frame number coded like UTF-8 (up to 36 bits).
fn utf8_num(w: &mut Bits, v: u64) {
    if v < 0x80 {
        w.put(v, 8);
        return;
    }
    let n: u32 = match v {
        0..=0x7ff => 2,
        0x800..=0xffff => 3,
        0x1_0000..=0x1f_ffff => 4,
        0x20_0000..=0x3ff_ffff => 5,
        0x400_0000..=0x7fff_ffff => 6,
        _ => 7,
    };
    let lead = ((0xff00u16 >> n) as u8) | (v >> (6 * (n - 1))) as u8;
    w.put(lead as u64, 8);
    for i in (0..n - 1).rev() {
        w.put(0x80 | ((v >> (6 * i)) & 0x3f), 8);
    }
}

fn encode_frame(num: u64, chans: &[&[i32]], bps: u32) -> Vec<u8> {
    let n = chans[0].len();
    let x: Vec<Vec<i64>> = chans
        .iter()
        .map(|c| c.iter().map(|&v| v as i64).collect())
        .collect();
    // Stereo: the cheapest of independent, left/side, side/right, mid/side.
    let (assign, subs): (u64, Vec<(Vec<i64>, u32)>) = if x.len() == 2 {
        let (l, r) = (&x[0], &x[1]);
        let side: Vec<i64> = l.iter().zip(r).map(|(a, b)| a - b).collect();
        let mid: Vec<i64> = l.iter().zip(r).map(|(a, b)| (a + b) >> 1).collect();
        let bl = subframe_bits(l, bps);
        let br = subframe_bits(r, bps);
        let bs = subframe_bits(&side, bps + 1);
        let bm = subframe_bits(&mid, bps);
        let opts = [bl + br, bl + bs, bs + br, bm + bs];
        let best = (0..4).min_by_key(|&i| opts[i]).unwrap_or(0);
        match best {
            1 => (8, vec![(l.clone(), bps), (side, bps + 1)]),
            2 => (9, vec![(side, bps + 1), (r.clone(), bps)]),
            3 => (10, vec![(mid, bps), (side, bps + 1)]),
            _ => (1, vec![(l.clone(), bps), (r.clone(), bps)]),
        }
    } else {
        (
            x.len() as u64 - 1,
            x.iter().map(|c| (c.clone(), bps)).collect(),
        )
    };
    let mut w = Bits::new();
    w.put(0x3ffe, 14);
    w.put(0, 1);
    w.put(0, 1); // fixed block size
    w.put(0b0111, 4); // block size - 1 in 16 bits after the number
    w.put(0, 4); // sample rate from STREAMINFO
    w.put(assign, 4);
    w.put(if bps == 16 { 0b100 } else { 0b110 }, 3);
    w.put(0, 1);
    utf8_num(&mut w, num);
    w.put((n - 1) as u64, 16);
    let c8 = crc8(&w.out);
    w.put(c8 as u64, 8);
    for (s, b) in &subs {
        write_subframe(&mut w, s, *b);
    }
    w.align();
    let c16 = crc16(&w.out);
    w.put(c16 as u64, 16);
    w.out
}

/// Write `chans` (integers of `bps` bits, 16 or 24) at `rate` as a FLAC
/// file at `path` (through a .part file renamed at the end).
pub fn write(path: &Path, rate: u32, bps: u32, chans: &[Vec<i32>]) -> Result<u64, String> {
    if chans.is_empty() || chans.len() > 8 || !(bps == 16 || bps == 24) {
        return Err("FLAC: 1 to 8 channels of 16 or 24 bits".into());
    }
    let n = chans.iter().map(|c| c.len()).min().unwrap_or(0);
    let mut md5 = Md5::default();
    let bytes = bps as usize / 8;
    let mut buf = Vec::with_capacity(BLOCK * chans.len() * bytes);
    let mut frames: Vec<u8> = Vec::new();
    let mut num = 0u64;
    let mut at = 0usize;
    while at < n {
        let len = BLOCK.min(n - at);
        buf.clear();
        for i in at..at + len {
            for c in chans {
                buf.extend_from_slice(&c[i].to_le_bytes()[..bytes]);
            }
        }
        md5.update(&buf);
        let refs: Vec<&[i32]> = chans.iter().map(|c| &c[at..at + len]).collect();
        frames.extend_from_slice(&encode_frame(num, &refs, bps));
        num += 1;
        at += len;
    }
    let mut head = Bits::new();
    head.out.extend_from_slice(b"fLaC");
    head.put(1, 1); // last metadata block
    head.put(0, 7); // STREAMINFO
    head.put(34, 24);
    let bl = BLOCK.min(n.max(16)) as u64;
    head.put(bl, 16);
    head.put(bl, 16);
    head.put(0, 24);
    head.put(0, 24);
    head.put(rate as u64, 20);
    head.put(chans.len() as u64 - 1, 3);
    head.put(bps as u64 - 1, 5);
    head.put((n as u64) >> 32, 4);
    head.put(n as u64 & 0xffff_ffff, 32);
    for b in md5.finish() {
        head.put(b as u64, 8);
    }
    let tmp = path.with_extension("flac.part");
    let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(&head.out)
        .and_then(|_| f.write_all(&frames))
        .and_then(|_| f.sync_data())
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok((head.out.len() + frames.len()) as u64)
}

/// A FLAC file's integers per channel, its rate and bit depth (claxon).
pub fn decode_ints(path: &Path) -> Result<(Vec<Vec<i32>>, u32, u32), String> {
    let mut r = claxon::FlacReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let info = r.streaminfo();
    let ch = info.channels as usize;
    let mut out: Vec<Vec<i32>> = (0..ch)
        .map(|_| Vec::with_capacity(info.samples.unwrap_or(0) as usize))
        .collect();
    for (i, s) in r.samples().enumerate() {
        let s = s.map_err(|e| format!("{}: {e}", path.display()))?;
        out[i % ch].push(s);
    }
    Ok((out, info.sample_rate, info.bits_per_sample))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nirudaw-flac-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn noise(n: usize, seed: u32, amp: i32) -> Vec<i32> {
        let mut s = seed;
        (0..n)
            .map(|i| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let t = (i as f32 * 0.013).sin() * amp as f32 * 0.6;
                (t as i32 + ((s >> 8) as i32 % (amp / 8 + 1))).clamp(-amp, amp - 1)
            })
            .collect()
    }

    #[test]
    fn md5_matches_the_rfc_examples() {
        let hex = |d: [u8; 16]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let h = |s: &str| {
            let mut m = Md5::default();
            m.update(s.as_bytes());
            hex(m.finish())
        };
        assert_eq!(h(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(h("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            h("12345678901234567890123456789012345678901234567890123456789012345678901234567890"),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
        // In pieces.
        let mut m = Md5::default();
        m.update(b"1234567890123456789012345678901234567890");
        m.update(b"1234567890123456789012345678901234567890");
        assert_eq!(hex(m.finish()), "57edf4a22be3c955ac49da2e2107b67a");
    }

    #[test]
    fn every_kind_of_block_decodes_to_the_same_samples() {
        let d = tmp("round");
        // 24-bit stereo noise + tone, a silent stretch (constant
        // subframes), extremes (verbatim), and an odd last block.
        let n = BLOCK * 3 + 1234;
        let mut l = noise(n, 1, 1 << 23);
        let mut r = noise(n, 7, 1 << 23);
        for i in BLOCK..2 * BLOCK {
            l[i] = 0;
            r[i] = 0;
        }
        for i in 0..400 {
            l[2 * BLOCK + i] = if i % 2 == 0 { 8_388_607 } else { -8_388_608 };
            r[2 * BLOCK + i] = l[2 * BLOCK + i];
        }
        let f = d.join("a.flac");
        let size = write(&f, 48000, 24, &[l.clone(), r.clone()]).unwrap();
        assert!(size < (n * 6) as u64, "it compresses: {size}");
        let (got, rate, bps) = decode_ints(&f).unwrap();
        assert_eq!((rate, bps), (48000, 24));
        assert_eq!(got, vec![l, r]);
        // 16-bit mono over several blocks.
        let m = noise(BLOCK * 2 + 77, 5, 1 << 15);
        let f3 = d.join("c.flac");
        write(&f3, 48000, 16, std::slice::from_ref(&m)).unwrap();
        let (got, _, _) = decode_ints(&f3).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].len(), m.len());
        let bad = got[0].iter().zip(&m).position(|(a, b)| a != b);
        assert_eq!(bad, None, "first difference");
        // 16-bit mono, and a file shorter than one block.
        let m = noise(999, 3, 1 << 15);
        let f2 = d.join("b.flac");
        write(&f2, 44100, 16, std::slice::from_ref(&m)).unwrap();
        let (got, rate, bps) = decode_ints(&f2).unwrap();
        assert_eq!((rate, bps), (44100, 16));
        assert_eq!(got, vec![m]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn only_floats_on_an_integer_grid_go_to_flac() {
        let a = vec![vec![0.5f32, -1.0, 0.25, 3.0 / 32768.0]];
        assert_eq!(int_grid(&a), Some(16));
        let b = vec![vec![0.5f32, 5.0 / 8_388_608.0]];
        assert_eq!(int_grid(&b), Some(24));
        assert_eq!(int_grid(&[vec![0.1f32]]), None, "not on a grid");
        assert_eq!(int_grid(&[vec![-0.0f32]]), None, "negative zero");
        assert_eq!(
            int_grid(&[vec![1.0f32]]),
            None,
            "full scale +1 does not fit"
        );
        let ints = to_ints(&b, 24);
        let back = to_floats(&ints, 24);
        assert_eq!(back[0][1].to_bits(), b[0][1].to_bits());
    }

    #[test]
    fn frame_numbers_past_127_are_coded_like_utf8() {
        for (v, want) in [
            (0x7fu64, vec![0x7f]),
            (0x80, vec![0xc2, 0x80]),
            (0x7ff, vec![0xdf, 0xbf]),
            (0x800, vec![0xe0, 0xa0, 0x80]),
            (0x10000, vec![0xf0, 0x90, 0x80, 0x80]),
        ] {
            let mut w = Bits::new();
            utf8_num(&mut w, v);
            assert_eq!(w.out, want, "{v:#x}");
        }
    }
}
