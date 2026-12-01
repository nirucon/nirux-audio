//! Pure Rust FLAC encoder and metadata reader.
//!
//! Design:
//! - The stream uses a fixed block size of 4096 samples per channel (the last
//!   block may be shorter). Every frame is independent, so frames are encoded
//!   in parallel with `std::thread::scope`. Worker threads take small jobs of
//!   consecutive frames from a shared counter, and the results are put back
//!   in order. The MD5 signature is computed on its own thread at the same
//!   time.
//! - Each channel of a frame becomes one subframe of type CONSTANT (digital
//!   silence or DC), FIXED (predictor order 0 to 4) or VERBATIM, whichever is
//!   smallest. Common trailing zero bits ("wasted bits") are removed first.
//! - FIXED residuals use partitioned Rice coding. For every predictor order
//!   the partition order 0..=8 is searched with an estimated cost per
//!   partition, then the cost of the chosen layout is computed exactly, so
//!   the order, stereo mode and VERBATIM decisions use exact bit counts.
//!   The 5-bit parameter form (RICE2) is used when a partition needs a Rice
//!   parameter above 14. Escape codes are never written (some decoders, such
//!   as claxon, do not support them, and VERBATIM covers the same case).
//! - Stereo input tries independent, left/side, right/side and mid/side
//!   coding and keeps the smallest. The side channel carries one extra bit.
//! - Metadata: STREAMINFO, VORBIS_COMMENT, an optional PICTURE (type 3, front
//!   cover) and 8192 bytes of PADDING so tags can be edited in place later.
//!
//! Limits: 1 or 2 channels, 8 to 24 bits per sample, sample rates up to
//! 655350 Hz, fewer than 2^36 samples per channel. LPC subframes are not
//! used, so files are a few percent larger than what `flac -8` makes, but
//! they decode with any FLAC decoder.

use crate::md5::Md5;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Samples per channel in every frame except the last one.
pub const BLOCK_SIZE: usize = 4096;
/// Size of the PADDING block written after the other metadata.
pub const PADDING_BYTES: usize = 8192;
/// Vendor string used when `FlacMeta::vendor` is empty.
pub const DEFAULT_VENDOR: &str = "NIRUMASTERLAB";

/// Highest sample rate. STREAMINFO has 20 bits, but common decoders (claxon
/// among them) follow the older limit of 655350 Hz.
pub const MAX_RATE: u32 = 655_350;

const MAX_PARTITION_ORDER: u32 = 8;
const MAX_FIXED_ORDER: usize = 4;
/// Frames handed to a worker thread at a time.
const FRAMES_PER_JOB: usize = 8;
/// Largest Rice parameter for the 4-bit form; 15 is the escape code.
const RICE1_MAX_PARAM: u32 = 14;
/// Largest Rice parameter for the 5-bit form; 31 is the escape code.
const RICE2_MAX_PARAM: u32 = 30;

/// Cover art for the PICTURE metadata block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub mime: String,
    pub description: String,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub data: Vec<u8>,
}

impl Picture {
    /// PNG or JPEG: reads mime, width, height and colour depth from the header.
    pub fn from_file(path: &std::path::Path) -> Result<Picture, String> {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Picture::from_bytes(data)
    }

    /// PNG or JPEG: reads mime, width, height and colour depth from the header.
    pub fn from_bytes(data: Vec<u8>) -> Result<Picture, String> {
        let info = parse_image_header(&data)?;
        Ok(Picture {
            mime: info.mime.to_string(),
            description: String::new(),
            width: info.width,
            height: info.height,
            depth: info.depth,
            data,
        })
    }
}

struct ImageInfo {
    mime: &'static str,
    width: u32,
    height: u32,
    depth: u32,
    /// Palette size for indexed images, 0 otherwise.
    colors: u32,
}

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn be16(b: &[u8], at: usize) -> u32 {
    u32::from(u16::from_be_bytes([b[at], b[at + 1]]))
}

fn parse_image_header(data: &[u8]) -> Result<ImageInfo, String> {
    if data.starts_with(&PNG_SIGNATURE) {
        parse_png(data)
    } else if data.starts_with(&[0xFF, 0xD8]) {
        parse_jpeg(data)
    } else {
        Err("unsupported picture format (PNG or JPEG required)".into())
    }
}

fn parse_png(data: &[u8]) -> Result<ImageInfo, String> {
    if data.len() < 33 || &data[12..16] != b"IHDR" {
        return Err("PNG: missing IHDR chunk".into());
    }
    let width = be32(data, 16);
    let height = be32(data, 20);
    let bit_depth = u32::from(data[24]);
    let color_type = data[25];
    // Same rules as libFLAC: an indexed image always has 8-bit RGB samples
    // in its palette, and the number of colours comes from the PLTE chunk.
    let (depth, indexed) = match color_type {
        0 => (bit_depth, false),
        2 => (bit_depth * 3, false),
        3 => (24, true),
        4 => (bit_depth * 2, false),
        6 => (bit_depth * 4, false),
        _ => return Err(format!("PNG: unknown colour type {color_type}")),
    };
    let mut colors = 0;
    if indexed {
        let mut at = 8;
        while at + 8 <= data.len() {
            let len = be32(data, at) as usize;
            let kind = &data[at + 4..at + 8];
            if kind == b"PLTE" {
                colors = (len / 3) as u32;
                break;
            }
            if kind == b"IDAT" || kind == b"IEND" {
                break;
            }
            at = at.saturating_add(12).saturating_add(len);
        }
    }
    if width == 0 || height == 0 {
        return Err("PNG: zero width or height".into());
    }
    Ok(ImageInfo {
        mime: "image/png",
        width,
        height,
        depth,
        colors,
    })
}

fn parse_jpeg(data: &[u8]) -> Result<ImageInfo, String> {
    let mut at = 2;
    loop {
        // Find the next marker, skipping fill bytes.
        while at < data.len() && data[at] != 0xFF {
            at += 1;
        }
        while at < data.len() && data[at] == 0xFF {
            at += 1;
        }
        if at >= data.len() {
            return Err("JPEG: no frame header found".into());
        }
        let marker = data[at];
        at += 1;
        match marker {
            // Markers without a length field.
            0x01 | 0xD0..=0xD8 => continue,
            0xD9 | 0xDA => return Err("JPEG: no frame header before image data".into()),
            _ => {}
        }
        if at + 2 > data.len() {
            return Err("JPEG: truncated header".into());
        }
        let len = be16(data, at) as usize;
        let is_sof = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_sof {
            if len < 8 || at + 8 > data.len() {
                return Err("JPEG: truncated frame header".into());
            }
            let precision = u32::from(data[at + 2]);
            let height = be16(data, at + 3);
            let width = be16(data, at + 5);
            let components = u32::from(data[at + 7]);
            if width == 0 || height == 0 {
                return Err("JPEG: zero width or height".into());
            }
            return Ok(ImageInfo {
                mime: "image/jpeg",
                width,
                height,
                depth: precision * components,
                colors: 0,
            });
        }
        if len < 2 {
            return Err("JPEG: bad segment length".into());
        }
        at += len;
    }
}

/// Metadata written into the stream.
#[derive(Default, Clone, Debug)]
pub struct FlacMeta {
    /// Vendor string of the VORBIS_COMMENT block ("NIRUMASTERLAB" when empty).
    pub vendor: String,
    /// Tags written as `NAME=value`. Names are ASCII 0x20..=0x7D without `=`.
    pub tags: Vec<(String, String)>,
    /// Front cover, written as a PICTURE block of type 3.
    pub picture: Option<Picture>,
}

/// Parsed metadata of a FLAC stream (for tests and reports).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlacInfo {
    pub rate: u32,
    pub channels: u32,
    pub bits: u32,
    pub total_samples: u64,
    pub md5: [u8; 16],
    pub vendor: String,
    pub tags: Vec<(String, String)>,
    /// Mime type, width, height and data size in bytes of the first picture.
    pub picture: Option<(String, u32, u32, usize)>,
}

// ---------------------------------------------------------------------------
// Checksums
// ---------------------------------------------------------------------------

const fn crc8_table() -> [u8; 256] {
    let mut table = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u8;
        let mut j = 0;
        while j < 8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
            j += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const fn crc16_table() -> [u16; 256] {
    let mut table = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut j = 0;
        while j < 8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
            j += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC8_TABLE: [u8; 256] = crc8_table();
static CRC16_TABLE: [u16; 256] = crc16_table();

fn crc8(data: &[u8]) -> u8 {
    data.iter()
        .fold(0u8, |c, &b| CRC8_TABLE[usize::from(c ^ b)])
}

fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |c, &b| {
        (c << 8) ^ CRC16_TABLE[usize::from((c >> 8) as u8 ^ b)]
    })
}

// ---------------------------------------------------------------------------
// Bit writer
// ---------------------------------------------------------------------------

/// MSB first bit writer. `acc` holds `n` pending bits (fewer than 32 between
/// calls); bits above them are stale and ignored.
struct BitWriter {
    buf: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn new(buf: Vec<u8>) -> Self {
        BitWriter { buf, acc: 0, n: 0 }
    }

    /// Writes the low `bits` bits of `v` (`bits` at most 32).
    #[inline]
    fn write(&mut self, v: u32, bits: u32) {
        debug_assert!(bits <= 32);
        if bits == 0 {
            return;
        }
        let v = u64::from(v) & ((1u64 << bits) - 1);
        self.acc = (self.acc << bits) | v;
        self.n += bits;
        if self.n >= 32 {
            self.n -= 32;
            let out = (self.acc >> self.n) as u32;
            self.buf.extend_from_slice(&out.to_be_bytes());
        }
    }

    /// Writes `u` as a Rice code with parameter `k` (at most 30).
    #[inline]
    fn write_rice(&mut self, u: u32, k: u32) {
        let q = u >> k;
        let low = (1u32 << k) | (u & ((1u32 << k) - 1));
        if q + k < 32 {
            self.write(low, q + k + 1);
        } else {
            let mut zeros = q;
            while zeros >= 32 {
                self.write(0, 32);
                zeros -= 32;
            }
            self.write(0, zeros);
            self.write(low, k + 1);
        }
    }

    /// Pads with zero bits to a byte boundary and returns the buffer.
    fn finish(mut self) -> Vec<u8> {
        let pad = (8 - self.n % 8) % 8;
        self.write(0, pad);
        while self.n >= 8 {
            self.n -= 8;
            self.buf.push((self.acc >> self.n) as u8);
        }
        self.buf
    }
}

// ---------------------------------------------------------------------------
// Frame header
// ---------------------------------------------------------------------------

/// Frame header code for the sample rate plus the number of extra bytes
/// (0, 1 or 2) and their value.
fn rate_code(rate: u32) -> (u8, usize, u32) {
    match rate {
        88_200 => (1, 0, 0),
        176_400 => (2, 0, 0),
        192_000 => (3, 0, 0),
        8_000 => (4, 0, 0),
        16_000 => (5, 0, 0),
        22_050 => (6, 0, 0),
        24_000 => (7, 0, 0),
        32_000 => (8, 0, 0),
        44_100 => (9, 0, 0),
        48_000 => (10, 0, 0),
        96_000 => (11, 0, 0),
        r if r % 1000 == 0 && r / 1000 <= 255 => (12, 1, r / 1000),
        r if r <= 65_535 => (13, 2, r),
        r if r % 10 == 0 && r / 10 <= 65_535 => (14, 2, r / 10),
        _ => (0, 0, 0),
    }
}

/// Frame header code for the sample size (0 means "from STREAMINFO").
fn size_code(bits: u32) -> u8 {
    match bits {
        8 => 1,
        12 => 2,
        16 => 4,
        20 => 5,
        24 => 6,
        _ => 0,
    }
}

fn block_size_code(n: usize) -> u8 {
    match n {
        192 => 1,
        576 => 2,
        1152 => 3,
        2304 => 4,
        4608 => 5,
        256 => 8,
        512 => 9,
        1024 => 10,
        2048 => 11,
        4096 => 12,
        8192 => 13,
        16384 => 14,
        32768 => 15,
        n if n <= 256 => 6,
        _ => 7,
    }
}

/// UTF-8 style coding of the frame number (up to 36 bits).
fn push_utf8_number(v: u64, out: &mut Vec<u8>) {
    if v < 0x80 {
        out.push(v as u8);
        return;
    }
    let mut n = 2u32;
    while n < 7 && v >= 1u64 << (5 * n + 1) {
        n += 1;
    }
    let lead = ((0xFF00u16 >> n) & 0xFF) as u8;
    out.push(lead | (v >> (6 * (n - 1))) as u8);
    for i in (0..n - 1).rev() {
        out.push(0x80 | ((v >> (6 * i)) & 0x3F) as u8);
    }
}

struct StreamParams {
    rate: u32,
    bits: u32,
}

fn frame_header(n: usize, frame_no: u64, channel_code: u8, p: &StreamParams) -> Vec<u8> {
    let mut h = Vec::with_capacity(16 + n * 8);
    h.extend_from_slice(&[0xFF, 0xF8]);
    let bs = block_size_code(n);
    let (rc, rate_bytes, rate_value) = rate_code(p.rate);
    h.push((bs << 4) | rc);
    h.push((channel_code << 4) | (size_code(p.bits) << 1));
    push_utf8_number(frame_no, &mut h);
    match bs {
        6 => h.push((n - 1) as u8),
        7 => h.extend_from_slice(&((n - 1) as u16).to_be_bytes()),
        _ => {}
    }
    match rate_bytes {
        1 => h.push(rate_value as u8),
        2 => h.extend_from_slice(&(rate_value as u16).to_be_bytes()),
        _ => {}
    }
    let c = crc8(&h);
    h.push(c);
    h
}

// ---------------------------------------------------------------------------
// Subframe analysis
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Constant(i32),
    Verbatim,
    Fixed {
        order: usize,
        part_order: u32,
        rice2: bool,
    },
}

/// How one subframe will be coded, with its exact size in bits.
#[derive(Clone)]
struct Plan {
    kind: Kind,
    /// Bits per sample of this channel, including the side channel extra bit.
    bits: u32,
    wasted: u32,
    cost: u64,
    params: [u8; 1 << MAX_PARTITION_ORDER],
}

/// Per-thread buffers reused across frames.
struct Scratch {
    diff: [Vec<i32>; MAX_FIXED_ORDER + 1],
    zig: Vec<u32>,
    sums: Vec<u64>,
    side: Vec<i32>,
    mid: Vec<i32>,
}

impl Scratch {
    fn new() -> Self {
        Scratch {
            diff: std::array::from_fn(|_| Vec::with_capacity(BLOCK_SIZE)),
            zig: Vec::with_capacity(BLOCK_SIZE),
            sums: vec![0; 1 << MAX_PARTITION_ORDER],
            side: Vec::with_capacity(BLOCK_SIZE),
            mid: Vec::with_capacity(BLOCK_SIZE),
        }
    }
}

#[inline]
fn zigzag(r: i32) -> u32 {
    ((r << 1) ^ (r >> 31)) as u32
}

/// Best Rice parameter and estimated bits for `count` values summing to `sum`.
#[inline]
fn rice_estimate(sum: u64, count: u64) -> (u32, u64) {
    if count == 0 {
        return (0, 0);
    }
    let mean = sum / count;
    let k0 = if mean == 0 {
        0
    } else {
        (63 - mean.leading_zeros()).min(RICE2_MAX_PARAM)
    };
    let mut best = (0, u64::MAX);
    for k in k0.saturating_sub(1)..=(k0 + 1).min(RICE2_MAX_PARAM) {
        // sum(u >> k) is about (sum >> k) minus half a unit per value.
        let quotients = if k == 0 {
            sum
        } else {
            (sum >> k).saturating_sub(count / 2)
        };
        let bits = count * u64::from(k + 1) + quotients;
        if bits < best.1 {
            best = (k, bits);
        }
    }
    best
}

/// Chooses partition order and Rice parameters for residual `zig` (the
/// zigzag coded residual of block positions `order..n`). Returns the exact
/// size in bits of the residual section, without the 2-bit method field.
fn plan_partitions(
    zig: &[u32],
    n: usize,
    order: usize,
    sums: &mut [u64],
    params: &mut [u8; 1 << MAX_PARTITION_ORDER],
) -> (u64, u32, bool) {
    let mut pmax = 0u32;
    while pmax < MAX_PARTITION_ORDER && n % (1 << (pmax + 1)) == 0 && (n >> (pmax + 1)) >= order {
        pmax += 1;
    }
    let size = n >> pmax;
    let parts = 1usize << pmax;
    for (j, s) in sums.iter_mut().take(parts).enumerate() {
        let start = (j * size).max(order) - order;
        let end = (j + 1) * size - order;
        *s = zig[start..end].iter().map(|&u| u64::from(u)).sum();
    }

    let mut best_cost = u64::MAX;
    let mut best_order = 0;
    let mut p = pmax;
    loop {
        let parts = 1usize << p;
        let size = (n >> p) as u64;
        let mut cost = 0u64;
        let mut max_k = 0;
        let mut ks = [0u8; 1 << MAX_PARTITION_ORDER];
        for j in 0..parts {
            let count = if j == 0 { size - order as u64 } else { size };
            let (k, bits) = rice_estimate(sums[j], count);
            ks[j] = k as u8;
            max_k = max_k.max(k);
            cost += bits;
        }
        cost += parts as u64 * if max_k > RICE1_MAX_PARAM { 5 } else { 4 };
        if cost < best_cost {
            best_cost = cost;
            best_order = p;
            params[..parts].copy_from_slice(&ks[..parts]);
        }
        if p == 0 {
            break;
        }
        for j in 0..parts / 2 {
            sums[j] = sums[2 * j] + sums[2 * j + 1];
        }
        p -= 1;
    }

    // Exact size of the chosen layout.
    let parts = 1usize << best_order;
    let size = n >> best_order;
    let rice2 = params[..parts]
        .iter()
        .any(|&k| u32::from(k) > RICE1_MAX_PARAM);
    let mut bits = 4 + parts as u64 * if rice2 { 5 } else { 4 };
    for (j, &k) in params[..parts].iter().enumerate() {
        let start = (j * size).max(order) - order;
        let end = (j + 1) * size - order;
        let k = u32::from(k);
        let q: u64 = zig[start..end].iter().map(|&u| u64::from(u >> k)).sum();
        bits += q + (end - start) as u64 * u64::from(k + 1);
    }
    (bits, best_order, rice2)
}

/// Finds the smallest coding of one channel of a frame.
fn analyze(x: &[i32], bits: u32, s: &mut Scratch) -> Plan {
    let n = x.len();
    let mut plan = Plan {
        kind: Kind::Constant(x[0]),
        bits,
        wasted: 0,
        cost: 8 + u64::from(bits),
        params: [0; 1 << MAX_PARTITION_ORDER],
    };
    if x.iter().all(|&v| v == x[0]) {
        return plan;
    }
    let or = x.iter().fold(0i32, |a, &v| a | v);
    let wasted = or.trailing_zeros().min(bits - 1);
    let sample_bits = bits - wasted;
    let header = 8 + u64::from(wasted);
    plan.kind = Kind::Verbatim;
    plan.wasted = wasted;
    plan.cost = header + n as u64 * u64::from(sample_bits);

    s.diff[0].clear();
    s.diff[0].extend(x.iter().map(|&v| v >> wasted));
    let max_order = MAX_FIXED_ORDER.min(n - 1);
    let mut params = [0u8; 1 << MAX_PARTITION_ORDER];
    for order in 0..=max_order {
        if order > 0 {
            let (lower, upper) = s.diff.split_at_mut(order);
            let prev = &lower[order - 1];
            let cur = &mut upper[0];
            cur.clear();
            cur.resize(n, 0);
            for i in order..n {
                cur[i] = prev[i] - prev[i - 1];
            }
        }
        s.zig.clear();
        s.zig
            .extend(s.diff[order][order..].iter().map(|&r| zigzag(r)));
        let (res_bits, part_order, rice2) =
            plan_partitions(&s.zig, n, order, &mut s.sums, &mut params);
        let cost = header + (order as u64) * u64::from(sample_bits) + 2 + res_bits;
        if cost < plan.cost {
            plan.cost = cost;
            plan.kind = Kind::Fixed {
                order,
                part_order,
                rice2,
            };
            plan.params = params;
        }
    }
    plan
}

/// Order `order` fixed predictor residual of `x` at index `i` (i >= order).
#[inline]
fn fixed_residual(x: &[i32], order: usize, i: usize) -> i32 {
    match order {
        0 => x[i],
        1 => x[i] - x[i - 1],
        2 => x[i] - 2 * x[i - 1] + x[i - 2],
        3 => x[i] - 3 * x[i - 1] + 3 * x[i - 2] - x[i - 3],
        _ => x[i] - 4 * x[i - 1] + 6 * x[i - 2] - 4 * x[i - 3] + x[i - 4],
    }
}

fn write_subframe(bw: &mut BitWriter, x: &[i32], plan: &Plan, s: &mut Scratch) {
    let type_code = match plan.kind {
        Kind::Constant(_) => 0,
        Kind::Verbatim => 1,
        Kind::Fixed { order, .. } => 8 | order as u32,
    };
    // One zero padding bit and the 6-bit type.
    bw.write(type_code, 7);
    if plan.wasted > 0 {
        // Flag, then wasted - 1 zero bits and a one.
        bw.write(1, 1);
        bw.write(1, plan.wasted);
    } else {
        bw.write(0, 1);
    }
    let w = plan.wasted;
    let sample_bits = plan.bits - w;
    match plan.kind {
        Kind::Constant(v) => bw.write(v as u32, plan.bits),
        Kind::Verbatim => {
            for &v in x {
                bw.write((v >> w) as u32, sample_bits);
            }
        }
        Kind::Fixed {
            order,
            part_order,
            rice2,
        } => {
            let shifted = &mut s.diff[0];
            shifted.clear();
            shifted.extend(x.iter().map(|&v| v >> w));
            for &v in &shifted[..order] {
                bw.write(v as u32, sample_bits);
            }
            bw.write(u32::from(rice2), 2);
            bw.write(part_order, 4);
            let param_bits = if rice2 { 5 } else { 4 };
            let n = x.len();
            let size = n >> part_order;
            for (j, &k) in plan.params[..1usize << part_order].iter().enumerate() {
                let k = u32::from(k);
                bw.write(k, param_bits);
                let start = (j * size).max(order);
                for i in start..(j + 1) * size {
                    bw.write_rice(zigzag(fixed_residual(shifted, order, i)), k);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Frames
// ---------------------------------------------------------------------------

fn encode_frame(chans: &[&[i32]], frame_no: u64, p: &StreamParams, s: &mut Scratch) -> Vec<u8> {
    let n = chans[0].len();
    let (code, a, b, plan_a, plan_b);
    if chans.len() == 1 {
        let plan = analyze(chans[0], p.bits, s);
        let h = frame_header(n, frame_no, 0, p);
        let mut bw = BitWriter::new(h);
        write_subframe(&mut bw, chans[0], &plan, s);
        return finish_frame(bw);
    }
    let (left, right) = (chans[0], chans[1]);
    let mut side = std::mem::take(&mut s.side);
    let mut mid = std::mem::take(&mut s.mid);
    side.clear();
    mid.clear();
    for (&l, &r) in left.iter().zip(right) {
        side.push(l - r);
        mid.push((l + r) >> 1);
    }
    let pl = analyze(left, p.bits, s);
    let pr = analyze(right, p.bits, s);
    let ps = analyze(&side, p.bits + 1, s);
    let pm = analyze(&mid, p.bits, s);
    let options = [
        pl.cost + pr.cost,
        pl.cost + ps.cost,
        ps.cost + pr.cost,
        pm.cost + ps.cost,
    ];
    let best = (0..4).min_by_key(|&i| options[i]).unwrap_or(0);
    match best {
        0 => {
            (code, a, b, plan_a, plan_b) = (1, left, right, &pl, &pr);
        }
        1 => {
            (code, a, b, plan_a, plan_b) = (8, left, &side[..], &pl, &ps);
        }
        2 => {
            (code, a, b, plan_a, plan_b) = (9, &side[..], right, &ps, &pr);
        }
        _ => {
            (code, a, b, plan_a, plan_b) = (10, &mid[..], &side[..], &pm, &ps);
        }
    }
    let h = frame_header(n, frame_no, code, p);
    let mut bw = BitWriter::new(h);
    write_subframe(&mut bw, a, plan_a, s);
    write_subframe(&mut bw, b, plan_b, s);
    s.side = side;
    s.mid = mid;
    finish_frame(bw)
}

fn finish_frame(bw: BitWriter) -> Vec<u8> {
    let mut frame = bw.finish();
    let c = crc16(&frame);
    frame.extend_from_slice(&c.to_be_bytes());
    frame
}

// ---------------------------------------------------------------------------
// Metadata
// ---------------------------------------------------------------------------

const BLOCK_STREAMINFO: u8 = 0;
const BLOCK_PADDING: u8 = 1;
const BLOCK_VORBIS_COMMENT: u8 = 4;
const BLOCK_PICTURE: u8 = 6;
const MAX_BLOCK_LEN: usize = (1 << 24) - 1;

fn push_block(out: &mut Vec<u8>, kind: u8, last: bool, body: &[u8]) -> Result<(), String> {
    if body.len() > MAX_BLOCK_LEN {
        return Err(format!(
            "metadata block of type {kind} is too large ({} bytes, limit {MAX_BLOCK_LEN})",
            body.len()
        ));
    }
    out.push(kind | if last { 0x80 } else { 0 });
    out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    Ok(())
}

fn push_le_string(out: &mut Vec<u8>, s: &[u8]) -> Result<(), String> {
    let len = u32::try_from(s.len()).map_err(|_| "metadata string too long".to_string())?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s);
    Ok(())
}

fn push_be_string(out: &mut Vec<u8>, s: &[u8]) -> Result<(), String> {
    let len = u32::try_from(s.len()).map_err(|_| "metadata string too long".to_string())?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(s);
    Ok(())
}

fn vorbis_comment(meta: &FlacMeta) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    let vendor = if meta.vendor.is_empty() {
        DEFAULT_VENDOR
    } else {
        &meta.vendor
    };
    push_le_string(&mut body, vendor.as_bytes())?;
    body.extend_from_slice(&(meta.tags.len() as u32).to_le_bytes());
    for (name, value) in &meta.tags {
        let valid = !name.is_empty()
            && name
                .bytes()
                .all(|b| (0x20..=0x7D).contains(&b) && b != b'=');
        if !valid {
            return Err(format!("invalid tag name {name:?}"));
        }
        push_le_string(&mut body, format!("{name}={value}").as_bytes())?;
    }
    Ok(body)
}

fn picture_block(pic: &Picture) -> Result<Vec<u8>, String> {
    // The colour count is not part of `Picture`; it is read from the data.
    let colors = parse_image_header(&pic.data).map(|i| i.colors).unwrap_or(0);
    let mut body = Vec::with_capacity(pic.data.len() + 64);
    body.extend_from_slice(&3u32.to_be_bytes());
    if !pic.mime.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return Err(format!("invalid picture mime type {:?}", pic.mime));
    }
    push_be_string(&mut body, pic.mime.as_bytes())?;
    push_be_string(&mut body, pic.description.as_bytes())?;
    for v in [pic.width, pic.height, pic.depth, colors] {
        body.extend_from_slice(&v.to_be_bytes());
    }
    push_be_string(&mut body, &pic.data)?;
    Ok(body)
}

struct StreamInfoFields {
    min_frame: u32,
    max_frame: u32,
    rate: u32,
    channels: u32,
    bits: u32,
    total: u64,
    md5: [u8; 16],
}

fn streaminfo(f: &StreamInfoFields) -> Vec<u8> {
    let mut b = Vec::with_capacity(34);
    b.extend_from_slice(&(BLOCK_SIZE as u16).to_be_bytes());
    b.extend_from_slice(&(BLOCK_SIZE as u16).to_be_bytes());
    b.extend_from_slice(&f.min_frame.to_be_bytes()[1..]);
    b.extend_from_slice(&f.max_frame.to_be_bytes()[1..]);
    let packed = (u64::from(f.rate) << 44)
        | (u64::from(f.channels - 1) << 41)
        | (u64::from(f.bits - 1) << 36)
        | f.total;
    b.extend_from_slice(&packed.to_be_bytes());
    b.extend_from_slice(&f.md5);
    b
}

/// MD5 of the samples interleaved as little-endian signed integers of
/// ceil(bits / 8) bytes, as the FLAC format defines it.
fn audio_md5(channels: &[Vec<i32>], bits: u32) -> [u8; 16] {
    let bytes = bits.div_ceil(8) as usize;
    let mut md5 = Md5::new();
    let len = channels[0].len();
    let mut buf = Vec::with_capacity(16384 * bytes * channels.len());
    let mut start = 0;
    while start < len {
        let end = (start + 16384).min(len);
        buf.clear();
        for i in start..end {
            for ch in channels {
                buf.extend_from_slice(&ch[i].to_le_bytes()[..bytes]);
            }
        }
        md5.update(&buf);
        start = end;
    }
    md5.finish()
}

// ---------------------------------------------------------------------------
// Encoder entry point
// ---------------------------------------------------------------------------

/// Encoded frames of one job of consecutive frames.
struct JobOutput {
    job: usize,
    bytes: Vec<u8>,
    min_frame: u32,
    max_frame: u32,
}

/// `channels`: 1 or 2 channels of equal length, integer samples within `bits` (8..=24; 16 and 24 matter most).
pub fn encode(
    channels: &[Vec<i32>],
    rate: u32,
    bits: u32,
    meta: &FlacMeta,
) -> Result<Vec<u8>, String> {
    if channels.is_empty() || channels.len() > 2 {
        return Err(format!(
            "FLAC encoder supports 1 or 2 channels, got {}",
            channels.len()
        ));
    }
    if !(8..=24).contains(&bits) {
        return Err(format!("unsupported bit depth {bits} (8 to 24)"));
    }
    if rate == 0 || rate > MAX_RATE {
        return Err(format!(
            "unsupported sample rate {rate} (1 to {MAX_RATE} Hz)"
        ));
    }
    let len = channels[0].len();
    if channels.iter().any(|c| c.len() != len) {
        return Err("channels have different lengths".into());
    }
    if len as u64 >= 1u64 << 36 {
        return Err("too many samples".into());
    }
    let lo = -(1i32 << (bits - 1));
    let hi = (1i32 << (bits - 1)) - 1;
    for (c, ch) in channels.iter().enumerate() {
        if let Some(i) = ch.iter().position(|&v| v < lo || v > hi) {
            return Err(format!(
                "sample {} of channel {c} is {} and does not fit in {bits} bits",
                i, ch[i]
            ));
        }
    }

    let params = StreamParams { rate, bits };
    let frames = len.div_ceil(BLOCK_SIZE);
    let jobs = frames.div_ceil(FRAMES_PER_JOB);
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, jobs.max(1));
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<JobOutput>> = Mutex::new(Vec::with_capacity(jobs));

    let md5 = std::thread::scope(|scope| {
        let md5 = scope.spawn(|| audio_md5(channels, bits));
        for _ in 0..threads {
            scope.spawn(|| {
                let mut s = Scratch::new();
                let mut local = Vec::new();
                loop {
                    let job = next.fetch_add(1, Ordering::Relaxed);
                    if job >= jobs {
                        break;
                    }
                    let mut out = Vec::new();
                    let (mut min_f, mut max_f) = (u32::MAX, 0u32);
                    let first = job * FRAMES_PER_JOB;
                    for f in first..(first + FRAMES_PER_JOB).min(frames) {
                        let a = f * BLOCK_SIZE;
                        let b = (a + BLOCK_SIZE).min(len);
                        let chans: Vec<&[i32]> = channels.iter().map(|c| &c[a..b]).collect();
                        let frame = encode_frame(&chans, f as u64, &params, &mut s);
                        min_f = min_f.min(frame.len() as u32);
                        max_f = max_f.max(frame.len() as u32);
                        out.extend_from_slice(&frame);
                    }
                    local.push(JobOutput {
                        job,
                        bytes: out,
                        min_frame: min_f,
                        max_frame: max_f,
                    });
                }
                if let Ok(mut r) = results.lock() {
                    r.extend(local);
                }
            });
        }
        md5.join()
    })
    .map_err(|_| "MD5 thread panicked".to_string())?;

    let mut results = results
        .into_inner()
        .map_err(|_| "encoder thread panicked".to_string())?;
    if results.len() != jobs {
        return Err("encoder thread failed".into());
    }
    results.sort_unstable_by_key(|r| r.job);
    let (mut min_frame, mut max_frame) = (u32::MAX, 0);
    let mut audio_len = 0;
    for r in &results {
        min_frame = min_frame.min(r.min_frame);
        max_frame = max_frame.max(r.max_frame);
        audio_len += r.bytes.len();
    }
    if results.is_empty() {
        min_frame = 0;
    }
    if max_frame >= 1 << 24 {
        // Cannot happen with 4096-sample blocks, but STREAMINFO has 24 bits.
        return Err("frame too large".into());
    }

    let info = StreamInfoFields {
        min_frame,
        max_frame,
        rate,
        channels: channels.len() as u32,
        bits,
        total: len as u64,
        md5,
    };
    let comment = vorbis_comment(meta)?;
    let picture = meta.picture.as_ref().map(picture_block).transpose()?;
    let meta_len = 4 + 38 + 4 + comment.len() + picture.as_ref().map_or(0, |p| p.len() + 4);
    let mut out = Vec::with_capacity(meta_len + 4 + PADDING_BYTES + audio_len);
    out.extend_from_slice(b"fLaC");
    push_block(&mut out, BLOCK_STREAMINFO, false, &streaminfo(&info))?;
    push_block(&mut out, BLOCK_VORBIS_COMMENT, false, &comment)?;
    if let Some(p) = &picture {
        push_block(&mut out, BLOCK_PICTURE, false, p)?;
    }
    push_block(&mut out, BLOCK_PADDING, true, &[0u8; PADDING_BYTES])?;
    for r in &results {
        out.extend_from_slice(&r.bytes);
    }
    Ok(out)
}

/// The body of a PICTURE metadata block (front cover), as it also goes
/// base64 encoded into `METADATA_BLOCK_PICTURE` of Ogg files.
pub fn picture_block_bytes(pic: &Picture) -> Result<Vec<u8>, String> {
    picture_block(pic)
}

// ---------------------------------------------------------------------------
// CUESHEET
// ---------------------------------------------------------------------------

const BLOCK_CUESHEET: u8 = 5;

/// One track of a CUESHEET block. Offsets are in samples from the start
/// of the stream; index offsets are relative to the track's offset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CueTrack {
    pub number: u8,
    pub offset: u64,
    /// 12 characters or empty.
    pub isrc: String,
    /// (index number, offset from the track offset).
    pub indexes: Vec<(u8, u64)>,
}

/// A CUESHEET block for a file that is not a CD image (`is_cd` clear, no
/// lead-in, offsets need not sit on CD frames, lead-out number 255).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CueSheet {
    /// The media catalogue number (the UPC/EAN), up to 128 ASCII bytes.
    pub catalog: String,
    pub tracks: Vec<CueTrack>,
    /// The lead-out offset: the number of samples.
    pub lead_out: u64,
}

fn cuesheet_block(c: &CueSheet) -> Result<Vec<u8>, String> {
    if c.tracks.is_empty() || c.tracks.len() > 99 {
        return Err("a cue sheet needs 1 to 99 tracks".into());
    }
    if c.catalog.len() > 128 || !c.catalog.is_ascii() {
        return Err("the catalogue number must be ASCII, at most 128 bytes".into());
    }
    let mut b = Vec::with_capacity(400 + c.tracks.len() * 60);
    b.extend_from_slice(c.catalog.as_bytes());
    b.resize(128, 0);
    b.extend_from_slice(&0u64.to_be_bytes()); // lead-in
    b.push(0); // not a CD, 7 reserved bits
    b.extend_from_slice(&[0u8; 258]);
    b.push(c.tracks.len() as u8 + 1);
    let mut prev = 0u64;
    for t in &c.tracks {
        if t.number == 0 || t.number == 255 {
            return Err("cue sheet track numbers are 1 to 254".into());
        }
        if t.offset < prev || t.offset > c.lead_out {
            return Err("cue sheet tracks must be in order".into());
        }
        prev = t.offset;
        if t.indexes.is_empty() || t.indexes.len() > 100 {
            return Err("a cue sheet track needs at least one index".into());
        }
        b.extend_from_slice(&t.offset.to_be_bytes());
        b.push(t.number);
        let isrc = t.isrc.as_bytes();
        if !(isrc.is_empty() || isrc.len() == 12) || !t.isrc.is_ascii() {
            return Err("a cue sheet ISRC has 12 characters".into());
        }
        let mut f = isrc.to_vec();
        f.resize(12, 0);
        b.extend_from_slice(&f);
        b.push(0); // audio, no pre-emphasis
        b.extend_from_slice(&[0u8; 13]);
        b.push(t.indexes.len() as u8);
        for (n, off) in &t.indexes {
            b.extend_from_slice(&off.to_be_bytes());
            b.push(*n);
            b.extend_from_slice(&[0u8; 3]);
        }
    }
    // The lead-out track.
    b.extend_from_slice(&c.lead_out.to_be_bytes());
    b.push(255);
    b.extend_from_slice(&[0u8; 12]);
    b.push(0);
    b.extend_from_slice(&[0u8; 13]);
    b.push(0);
    Ok(b)
}

/// The CUESHEET block of a FLAC stream, if it has one.
pub fn read_cuesheet(bytes: &[u8]) -> Result<Option<CueSheet>, String> {
    if !bytes.starts_with(b"fLaC") {
        return Err("not a FLAC stream (missing fLaC marker)".into());
    }
    let mut at = 4;
    loop {
        if at + 4 > bytes.len() {
            return Err("truncated metadata".into());
        }
        let last = bytes[at] & 0x80 != 0;
        let kind = bytes[at] & 0x7F;
        let len = (be32(bytes, at) & 0x00FF_FFFF) as usize;
        at += 4;
        let body = bytes.get(at..at + len).ok_or("truncated metadata block")?;
        at += len;
        if kind == BLOCK_CUESHEET {
            let mut c = Cursor { b: body, at: 0 };
            let cat = c.take(128)?;
            let catalog = String::from_utf8_lossy(cat)
                .trim_end_matches('\0')
                .to_string();
            c.take(8 + 1 + 258)?;
            let n = c.take(1)?[0] as usize;
            let mut sheet = CueSheet {
                catalog,
                ..Default::default()
            };
            for _ in 0..n {
                let off = u64::from_be_bytes(c.take(8)?.try_into().map_err(|_| "cuesheet")?);
                let number = c.take(1)?[0];
                let isrc = String::from_utf8_lossy(c.take(12)?)
                    .trim_end_matches('\0')
                    .to_string();
                c.take(14)?;
                let k = c.take(1)?[0] as usize;
                let mut idx = Vec::with_capacity(k);
                for _ in 0..k {
                    let o = u64::from_be_bytes(c.take(8)?.try_into().map_err(|_| "cuesheet")?);
                    let num = c.take(1)?[0];
                    c.take(3)?;
                    idx.push((num, o));
                }
                if number == 255 || number == 170 {
                    sheet.lead_out = off;
                } else {
                    sheet.tracks.push(CueTrack {
                        number,
                        offset: off,
                        isrc,
                        indexes: idx,
                    });
                }
            }
            return Ok(Some(sheet));
        }
        if last {
            return Ok(None);
        }
    }
}

// ---------------------------------------------------------------------------
// Streaming writer
// ---------------------------------------------------------------------------

/// Frames encoded in parallel at a time by [`FlacWriter`].
const STREAM_FRAMES: usize = 64;

/// A FLAC file written in pieces (an album that should not sit in memory
/// as integers at once): the same frames as [`encode`], encoded
/// `STREAM_FRAMES` at a time on worker threads; STREAMINFO (sizes, sample
/// count, MD5) is filled in by [`FlacWriter::finish`]. Writes to
/// `<name>.part` and renames into place at the end.
pub struct FlacWriter {
    out: std::io::BufWriter<std::fs::File>,
    part: std::path::PathBuf,
    dest: std::path::PathBuf,
    params: StreamParams,
    channels: usize,
    pending: Vec<Vec<i32>>,
    frame_no: u64,
    total: u64,
    min_frame: u32,
    max_frame: u32,
    md5: Md5,
    done: bool,
}

impl FlacWriter {
    pub fn create(
        path: &std::path::Path,
        rate: u32,
        bits: u32,
        channels: usize,
        meta: &FlacMeta,
        cuesheet: Option<&CueSheet>,
    ) -> Result<FlacWriter, String> {
        use std::io::Write;
        if channels == 0 || channels > 2 {
            return Err(format!(
                "FLAC encoder supports 1 or 2 channels, got {channels}"
            ));
        }
        if !(8..=24).contains(&bits) {
            return Err(format!("unsupported bit depth {bits} (8 to 24)"));
        }
        if rate == 0 || rate > MAX_RATE {
            return Err(format!(
                "unsupported sample rate {rate} (1 to {MAX_RATE} Hz)"
            ));
        }
        let comment = vorbis_comment(meta)?;
        let picture = meta.picture.as_ref().map(picture_block).transpose()?;
        let cue = cuesheet.map(cuesheet_block).transpose()?;
        let mut head = Vec::new();
        head.extend_from_slice(b"fLaC");
        let info = StreamInfoFields {
            min_frame: 0,
            max_frame: 0,
            rate,
            channels: channels as u32,
            bits,
            total: 0,
            md5: [0; 16],
        };
        push_block(&mut head, BLOCK_STREAMINFO, false, &streaminfo(&info))?;
        push_block(&mut head, BLOCK_VORBIS_COMMENT, false, &comment)?;
        if let Some(p) = &picture {
            push_block(&mut head, BLOCK_PICTURE, false, p)?;
        }
        if let Some(c) = &cue {
            push_block(&mut head, BLOCK_CUESHEET, false, c)?;
        }
        push_block(&mut head, BLOCK_PADDING, true, &[0u8; PADDING_BYTES])?;
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = std::path::PathBuf::from(part);
        let f = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let mut out = std::io::BufWriter::with_capacity(1 << 20, f);
        if let Err(e) = out.write_all(&head) {
            let _ = std::fs::remove_file(&part);
            return Err(e.to_string());
        }
        Ok(FlacWriter {
            out,
            part,
            dest: path.to_path_buf(),
            params: StreamParams { rate, bits },
            channels,
            pending: vec![Vec::new(); channels],
            frame_no: 0,
            total: 0,
            min_frame: u32::MAX,
            max_frame: 0,
            md5: Md5::new(),
            done: false,
        })
    }

    /// Append samples (one slice per channel, equal lengths, within the
    /// bit depth).
    pub fn write(&mut self, chans: &[&[i32]]) -> Result<(), String> {
        if chans.len() != self.channels {
            return Err("the channel count changed".into());
        }
        let n = chans[0].len();
        if chans.iter().any(|c| c.len() != n) {
            return Err("channels have different lengths".into());
        }
        let lo = -(1i32 << (self.params.bits - 1));
        let hi = (1i32 << (self.params.bits - 1)) - 1;
        if chans.iter().any(|c| c.iter().any(|&v| v < lo || v > hi)) {
            return Err(format!(
                "a sample does not fit in {} bits",
                self.params.bits
            ));
        }
        // The MD5 of the interleaved little-endian samples.
        let bytes = self.params.bits.div_ceil(8) as usize;
        let mut buf = Vec::with_capacity(n * bytes * self.channels);
        for i in 0..n {
            for c in chans {
                buf.extend_from_slice(&c[i].to_le_bytes()[..bytes]);
            }
        }
        self.md5.update(&buf);
        for (p, c) in self.pending.iter_mut().zip(chans) {
            p.extend_from_slice(c);
        }
        self.total += n as u64;
        if self.total >= 1u64 << 36 {
            return Err("too many samples".into());
        }
        let whole = self.pending[0].len() / BLOCK_SIZE;
        if whole >= STREAM_FRAMES {
            self.flush_frames(whole)?;
        }
        Ok(())
    }

    /// Encode the first `frames` blocks of the pending samples (the last
    /// one may be short when finishing).
    fn flush_frames(&mut self, frames: usize) -> Result<(), String> {
        use std::io::Write;
        let len = self.pending[0].len();
        let upto = (frames * BLOCK_SIZE).min(len);
        if upto == 0 {
            return Ok(());
        }
        let count = upto.div_ceil(BLOCK_SIZE);
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, count);
        let per = count.div_ceil(threads);
        let pending = &self.pending;
        let params = &self.params;
        let first_no = self.frame_no;
        let parts: Vec<Vec<Vec<u8>>> = std::thread::scope(|sc| {
            let hs: Vec<_> = (0..threads)
                .map(|t| {
                    sc.spawn(move || {
                        let mut s = Scratch::new();
                        let mut v = Vec::new();
                        for f in t * per..((t + 1) * per).min(count) {
                            let a = f * BLOCK_SIZE;
                            let b = (a + BLOCK_SIZE).min(upto);
                            let ch: Vec<&[i32]> = pending.iter().map(|c| &c[a..b]).collect();
                            v.push(encode_frame(&ch, first_no + f as u64, params, &mut s));
                        }
                        v
                    })
                })
                .collect();
            hs.into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        let mut written = 0;
        for frame in parts.into_iter().flatten() {
            self.min_frame = self.min_frame.min(frame.len() as u32);
            self.max_frame = self.max_frame.max(frame.len() as u32);
            self.out.write_all(&frame).map_err(|e| e.to_string())?;
            written += 1;
        }
        if written != count {
            return Err("encoder thread failed".into());
        }
        self.frame_no += count as u64;
        for p in self.pending.iter_mut() {
            p.drain(..upto);
        }
        Ok(())
    }

    /// Encode what is left, fill in STREAMINFO and move the file into
    /// place.
    pub fn finish(mut self) -> Result<u64, String> {
        use std::io::{Seek, SeekFrom, Write};
        let left = self.pending[0].len().div_ceil(BLOCK_SIZE);
        self.flush_frames(left)?;
        if self.frame_no == 0 {
            self.min_frame = 0;
        }
        if self.max_frame >= 1 << 24 {
            return Err("frame too large".into());
        }
        let md5 = std::mem::take(&mut self.md5).finish();
        let info = StreamInfoFields {
            min_frame: self.min_frame,
            max_frame: self.max_frame,
            rate: self.params.rate,
            channels: self.channels as u32,
            bits: self.params.bits,
            total: self.total,
            md5,
        };
        self.out.flush().map_err(|e| e.to_string())?;
        let f = self.out.get_mut();
        f.seek(SeekFrom::Start(8)).map_err(|e| e.to_string())?;
        f.write_all(&streaminfo(&info)).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        std::fs::rename(&self.part, &self.dest).map_err(|e| e.to_string())?;
        self.done = true;
        Ok(self.total)
    }
}

impl Drop for FlacWriter {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

// ---------------------------------------------------------------------------
// Metadata reader
// ---------------------------------------------------------------------------

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&e| e <= self.b.len())
            .ok_or("truncated metadata block")?;
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn le32(&mut self) -> Result<u32, String> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn be32(&mut self) -> Result<u32, String> {
        let s = self.take(4)?;
        Ok(be32(s, 0))
    }
    fn le_string(&mut self) -> Result<String, String> {
        let n = self.le32()? as usize;
        let s = self.take(n)?;
        String::from_utf8(s.to_vec()).map_err(|_| "metadata string is not UTF-8".to_string())
    }
    fn be_bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.be32()? as usize;
        self.take(n)
    }
}

/// Parsed metadata of a FLAC stream (for tests and reports).
pub fn read_info(bytes: &[u8]) -> Result<FlacInfo, String> {
    if !bytes.starts_with(b"fLaC") {
        return Err("not a FLAC stream (missing fLaC marker)".into());
    }
    let mut at = 4;
    let mut info: Option<FlacInfo> = None;
    let mut vendor = String::new();
    let mut tags = Vec::new();
    let mut picture = None;
    loop {
        if at + 4 > bytes.len() {
            return Err("truncated metadata".into());
        }
        let last = bytes[at] & 0x80 != 0;
        let kind = bytes[at] & 0x7F;
        let len = (be32(bytes, at) & 0x00FF_FFFF) as usize;
        at += 4;
        if at + len > bytes.len() {
            return Err("truncated metadata block".into());
        }
        let body = &bytes[at..at + len];
        at += len;
        match kind {
            BLOCK_STREAMINFO => {
                if len < 34 {
                    return Err("STREAMINFO too short".into());
                }
                let packed = u64::from_be_bytes(body[10..18].try_into().map_err(|_| "STREAMINFO")?);
                let mut md5 = [0u8; 16];
                md5.copy_from_slice(&body[18..34]);
                info = Some(FlacInfo {
                    rate: (packed >> 44) as u32,
                    channels: ((packed >> 41) & 7) as u32 + 1,
                    bits: ((packed >> 36) & 31) as u32 + 1,
                    total_samples: packed & ((1u64 << 36) - 1),
                    md5,
                    vendor: String::new(),
                    tags: Vec::new(),
                    picture: None,
                });
            }
            BLOCK_VORBIS_COMMENT => {
                let mut c = Cursor { b: body, at: 0 };
                vendor = c.le_string()?;
                let count = c.le32()?;
                for _ in 0..count {
                    let entry = c.le_string()?;
                    match entry.split_once('=') {
                        Some((k, v)) => tags.push((k.to_string(), v.to_string())),
                        None => return Err(format!("tag without '=': {entry:?}")),
                    }
                }
            }
            BLOCK_PICTURE if picture.is_none() => {
                let mut c = Cursor { b: body, at: 0 };
                let _type = c.be32()?;
                let mime = String::from_utf8(c.be_bytes()?.to_vec())
                    .map_err(|_| "picture mime type is not UTF-8".to_string())?;
                let _description = c.be_bytes()?;
                let width = c.be32()?;
                let height = c.be32()?;
                let _depth = c.be32()?;
                let _colors = c.be32()?;
                let data = c.be_bytes()?;
                picture = Some((mime, width, height, data.len()));
            }
            _ => {}
        }
        if last {
            break;
        }
    }
    let mut info = info.ok_or("missing STREAMINFO block")?;
    info.vendor = vendor;
    info.tags = tags;
    info.picture = picture;
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor as IoCursor;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::AtomicU64;

    /// A real 2x3 RGB PNG.
    const PNG: [u8; 74] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x03, 0x08, 0x02, 0x00, 0x00, 0x00, 0x36,
        0x88, 0x49, 0xd6, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0x00, 0x44, 0x60, 0x02, 0x4e, 0x03, 0x00, 0x3e, 0xd6, 0x05, 0xfb, 0x58, 0x82,
        0xcf, 0x46, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    /// Deterministic xorshift generator.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        /// Uniform over the full range of a `bits`-bit signed sample.
        fn sample(&mut self, bits: u32) -> i32 {
            ((self.next() >> 11) as i64 % (1i64 << bits) - (1i64 << (bits - 1))) as i32
        }
    }

    fn noise(len: usize, bits: u32, seed: u64) -> Vec<i32> {
        let mut r = Rng(seed | 1);
        (0..len).map(|_| r.sample(bits)).collect()
    }

    fn sine(len: usize, bits: u32, rate: u32, freq: f64, amp: f64) -> Vec<i32> {
        let peak = f64::from((1i32 << (bits - 1)) - 1) * amp;
        (0..len)
            .map(|i| {
                (peak * (2.0 * std::f64::consts::PI * freq * i as f64 / f64::from(rate)).sin())
                    .round() as i32
            })
            .collect()
    }

    fn temp_path(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "nirumasterlab-flac-test-{}-{n}-{tag}.flac",
            std::process::id()
        ))
    }

    /// Independent MD5 of the input: build the whole byte stream first.
    fn reference_md5(channels: &[Vec<i32>], bits: u32) -> [u8; 16] {
        let bytes = (bits as usize).div_ceil(8);
        let mut pcm = Vec::new();
        for i in 0..channels[0].len() {
            for ch in channels {
                let v = ch[i] as i64;
                for b in 0..bytes {
                    pcm.push((v >> (8 * b)) as u8);
                }
            }
        }
        crate::md5::digest(&pcm)
    }

    fn claxon_check(flac: &[u8], channels: &[Vec<i32>], rate: u32, bits: u32) {
        let mut reader = claxon::FlacReader::new(IoCursor::new(flac)).expect("claxon open");
        let si = reader.streaminfo();
        assert_eq!(si.sample_rate, rate);
        assert_eq!(si.channels, channels.len() as u32);
        assert_eq!(si.bits_per_sample, bits);
        assert_eq!(si.samples, Some(channels[0].len() as u64));
        assert_eq!(si.min_block_size, BLOCK_SIZE as u16);
        assert_eq!(si.max_block_size, BLOCK_SIZE as u16);
        assert_eq!(si.md5sum, reference_md5(channels, bits));
        let decoded: Vec<i32> = reader
            .samples()
            .map(|s| s.expect("claxon sample"))
            .collect();
        let nch = channels.len();
        assert_eq!(decoded.len(), channels[0].len() * nch);
        for (i, &v) in decoded.iter().enumerate() {
            let want = channels[i % nch][i / nch];
            assert_eq!(v, want, "claxon sample {} channel {}", i / nch, i % nch);
        }
    }

    fn ffmpeg_check(flac: &[u8], channels: &[Vec<i32>], bits: u32, tag: &str) {
        let ffmpeg = std::path::Path::new("/usr/bin/ffmpeg");
        if !ffmpeg.exists() {
            eprintln!("ffmpeg missing, skipping ffmpeg check");
            return;
        }
        let path = temp_path(tag);
        std::fs::write(&path, flac).expect("write temp file");
        let out = Command::new(ffmpeg)
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(&path)
            .args(["-map", "0:a", "-f", "s32le", "-"])
            .output();
        // Also run the reference decoder when it is installed.
        let flac_tool = Command::new("flac").args(["-t", "-s"]).arg(&path).output();
        let _ = std::fs::remove_file(&path);
        let out = out.expect("run ffmpeg");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "ffmpeg failed: {stderr}");
        assert!(stderr.trim().is_empty(), "ffmpeg reported: {stderr}");
        let nch = channels.len();
        assert_eq!(out.stdout.len(), channels[0].len() * nch * 4);
        for (i, c) in out.stdout.chunks_exact(4).enumerate() {
            let v = i32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            let want = channels[i % nch][i / nch] << (32 - bits);
            assert_eq!(v, want, "ffmpeg sample {} channel {}", i / nch, i % nch);
        }
        match flac_tool {
            Ok(o) => assert!(
                o.status.success(),
                "flac -t failed: {}",
                String::from_utf8_lossy(&o.stderr)
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => panic!("could not run flac: {e}"),
        }
    }

    /// Encodes and checks the result with claxon, read_info and ffmpeg.
    fn roundtrip(channels: &[Vec<i32>], rate: u32, bits: u32, tag: &str) -> Vec<u8> {
        let flac = encode(channels, rate, bits, &FlacMeta::default()).expect("encode");
        claxon_check(&flac, channels, rate, bits);
        let info = read_info(&flac).expect("read_info");
        assert_eq!(info.rate, rate);
        assert_eq!(info.bits, bits);
        assert_eq!(info.channels, channels.len() as u32);
        assert_eq!(info.total_samples, channels[0].len() as u64);
        assert_eq!(info.md5, reference_md5(channels, bits));
        ffmpeg_check(&flac, channels, bits, tag);
        flac
    }

    fn pcm_size(channels: &[Vec<i32>], bits: u32) -> usize {
        channels.len() * channels[0].len() * (bits as usize).div_ceil(8)
    }

    #[test]
    fn white_noise_16_and_24_bit() {
        let len = 3 * BLOCK_SIZE + 123;
        let ch = vec![noise(len, 16, 1), noise(len, 16, 2)];
        let f = roundtrip(&ch, 44_100, 16, "noise16");
        // Incompressible input must not grow much (VERBATIM fallback).
        assert!(f.len() < pcm_size(&ch, 16) + 9000 + 200);
        let ch = vec![noise(10_000, 24, 3), noise(10_000, 24, 4)];
        let f = roundtrip(&ch, 96_000, 24, "noise24");
        assert!(f.len() < pcm_size(&ch, 24) + 9000 + 200);
    }

    #[test]
    fn sines_compress_well() {
        let len = 5 * BLOCK_SIZE + 77;
        let ch = vec![
            sine(len, 16, 48_000, 440.0, 0.8),
            sine(len, 16, 48_000, 1234.5, 0.5),
        ];
        let f = roundtrip(&ch, 48_000, 16, "sine16");
        let ratio = (f.len() - PADDING_BYTES) as f64 / pcm_size(&ch, 16) as f64;
        eprintln!("16-bit sine ratio {ratio:.3}");
        assert!(ratio < 0.45, "16-bit sine ratio {ratio}");
        let ch = vec![
            sine(len, 24, 192_000, 1000.0, 0.9),
            sine(len, 24, 192_000, 997.0, 0.9),
        ];
        let f = roundtrip(&ch, 192_000, 24, "sine24");
        let ratio = (f.len() - PADDING_BYTES) as f64 / pcm_size(&ch, 24) as f64;
        eprintln!("24-bit sine ratio {ratio:.3}");
        assert!(ratio < 0.6, "24-bit sine ratio {ratio}");
    }

    #[test]
    fn full_scale_square_wave() {
        for bits in [16u32, 24] {
            let hi = (1i32 << (bits - 1)) - 1;
            let lo = -(1i32 << (bits - 1));
            let sq: Vec<i32> = (0..20_000)
                .map(|i| if (i / 50) % 2 == 0 { hi } else { lo })
                .collect();
            let inv: Vec<i32> = sq.iter().map(|&v| if v == hi { lo } else { hi }).collect();
            let ch = vec![sq, inv];
            let f = roundtrip(&ch, 44_100, bits, "square");
            assert!(f.len() - PADDING_BYTES < pcm_size(&ch, bits) / 4);
        }
    }

    #[test]
    fn silence_and_dc_use_constant_subframes() {
        let len = BLOCK_SIZE + 1;
        let ch = vec![vec![0; len], vec![0; len]];
        let f = roundtrip(&ch, 44_100, 16, "silence");
        // Two frames of a few bytes each after the metadata.
        assert!(f.len() < PADDING_BYTES + 200, "silence size {}", f.len());
        let ch = vec![vec![1234; len], vec![-5000; len]];
        let f = roundtrip(&ch, 48_000, 16, "dc");
        assert!(f.len() < PADDING_BYTES + 200, "dc size {}", f.len());
        let ch = vec![vec![(1 << 23) - 1; len], vec![-(1 << 23); len]];
        roundtrip(&ch, 48_000, 24, "dc24");
    }

    #[test]
    fn mono_files() {
        let len = 2 * BLOCK_SIZE + 999;
        let s = sine(len, 24, 88_200, 300.0, 0.7);
        let n = noise(len, 8, 9);
        let ch = vec![s.iter().zip(&n).map(|(a, b)| a + b).collect::<Vec<_>>()];
        roundtrip(&ch, 88_200, 24, "mono24");
        roundtrip(&[noise(5000, 16, 11)], 44_100, 16, "mono16");
    }

    #[test]
    fn odd_lengths() {
        for len in [1usize, 2, 3, 5, 16, 255, 256, 257, 4095, 4096, 4097, 8193] {
            let ch = vec![
                noise(len, 16, len as u64),
                sine(len, 16, 44_100, 100.0, 0.5),
            ];
            roundtrip(&ch, 44_100, 16, "len");
        }
        roundtrip(&[noise(1, 24, 5)], 96_000, 24, "len1mono");
    }

    #[test]
    fn sample_rates() {
        for rate in [
            44_100u32, 48_000, 88_200, 96_000, 192_000, 22_050, 32_000, 37_800, 50_000, 8_000,
            11_025, 176_400, 352_800, 384_000, 655_350, 100_001,
        ] {
            let len = BLOCK_SIZE + 500;
            let ch = vec![
                sine(len, 16, rate, 440.0, 0.5),
                noise(len, 16, u64::from(rate)),
            ];
            roundtrip(&ch, rate, 16, "rate");
        }
    }

    #[test]
    fn bit_depths() {
        for bits in [8u32, 12, 16, 20, 24] {
            let len = BLOCK_SIZE + 10;
            let ch = vec![sine(len, bits, 44_100, 440.0, 0.9), noise(len, bits, 7)];
            roundtrip(&ch, 44_100, bits, "bits");
        }
        // Depths without a frame header code are read from STREAMINFO. claxon
        // does not support that, so only read_info and ffmpeg check them.
        for bits in [10u32, 17, 23] {
            let len = BLOCK_SIZE + 10;
            let ch = vec![sine(len, bits, 44_100, 440.0, 0.9), noise(len, bits, 8)];
            let f = encode(&ch, 44_100, bits, &FlacMeta::default()).expect("encode");
            let info = read_info(&f).expect("read_info");
            assert_eq!(info.bits, bits);
            assert_eq!(info.md5, reference_md5(&ch, bits));
            ffmpeg_check(&f, &ch, bits, "oddbits");
        }
    }

    #[test]
    fn wasted_bits_and_stereo_modes() {
        let len = 3 * BLOCK_SIZE;
        // 16-bit audio inside 24 bits: the low 8 bits are wasted.
        let ch = vec![
            sine(len, 16, 48_000, 440.0, 0.8)
                .iter()
                .map(|v| v << 8)
                .collect(),
            noise(len, 16, 3)
                .iter()
                .map(|v| v << 8)
                .collect::<Vec<i32>>(),
        ];
        let f = roundtrip(&ch, 48_000, 24, "wasted");
        assert!(f.len() < pcm_size(&ch, 24) * 2 / 3 + PADDING_BYTES);
        // Identical channels: the side channel is silent.
        let s = noise(len, 16, 21);
        let f = roundtrip(&[s.clone(), s.clone()], 44_100, 16, "same");
        assert!(f.len() < len * 2 + PADDING_BYTES + 500);
        // Inverted channels and full-scale extremes stress mid and side.
        let inv: Vec<i32> = s.iter().map(|&v| (-v).min(32767)).collect();
        roundtrip(&[s.clone(), inv], 44_100, 16, "inverted");
        let hi: Vec<i32> = (0..len)
            .map(|i| if i % 3 == 0 { 32767 } else { -32768 })
            .collect();
        let lo: Vec<i32> = hi
            .iter()
            .map(|&v| if v > 0 { -32768 } else { 32767 })
            .collect();
        roundtrip(&[hi, lo], 44_100, 16, "extremes");
        // A correlated pair, where left/side or mid/side should win.
        let a = sine(len, 24, 96_000, 220.0, 0.6);
        let b: Vec<i32> = a.iter().zip(noise(len, 6, 5)).map(|(x, n)| x + n).collect();
        roundtrip(&[a, b], 96_000, 24, "correlated");
    }

    #[test]
    fn md5_matches_independent_computation() {
        let ch = vec![noise(7777, 24, 31), noise(7777, 24, 32)];
        let f = encode(&ch, 96_000, 24, &FlacMeta::default()).unwrap();
        let info = read_info(&f).unwrap();
        assert_eq!(info.md5, reference_md5(&ch, 24));
        // A known vector: the MD5 of no audio is the MD5 of the empty string.
        let empty = encode(&[vec![], vec![]], 44_100, 16, &FlacMeta::default()).unwrap();
        let info = read_info(&empty).unwrap();
        assert_eq!(info.total_samples, 0);
        assert_eq!(
            crate::md5::hex(&info.md5),
            "d41d8cd98f00b204e9800998ecf8427e"
        );
        // Negative 8-bit samples are one byte each, two's complement.
        let ch = vec![vec![-1, 0, 1, -128, 127]];
        let f = encode(&ch, 8000, 8, &FlacMeta::default()).unwrap();
        assert_eq!(
            read_info(&f).unwrap().md5,
            crate::md5::digest(&[0xFF, 0x00, 0x01, 0x80, 0x7F])
        );
    }

    #[test]
    fn tags_vendor_and_picture() {
        let picture = Picture::from_bytes(PNG.to_vec()).unwrap();
        let meta = FlacMeta {
            vendor: "NIRUMASTERLAB test vendor".into(),
            tags: vec![
                ("TITLE".into(), "Svart katedral".into()),
                ("ARTIST".into(), "Nirü & Co, åäö 日本".into()),
                ("COMMENT".into(), "a=b=c".into()),
                ("REPLAYGAIN_TRACK_GAIN".into(), "-6.50 dB".into()),
            ],
            picture: Some(picture),
        };
        let len = BLOCK_SIZE * 2 + 3;
        let ch = vec![
            sine(len, 16, 44_100, 440.0, 0.5),
            sine(len, 16, 44_100, 660.0, 0.5),
        ];
        let f = encode(&ch, 44_100, 16, &meta).unwrap();
        claxon_check(&f, &ch, 44_100, 16);
        let reader = claxon::FlacReader::new(IoCursor::new(&f[..])).unwrap();
        assert_eq!(reader.vendor(), Some("NIRUMASTERLAB test vendor"));
        let tags: Vec<(String, String)> = reader
            .tags()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert_eq!(tags, meta.tags);
        let info = read_info(&f).unwrap();
        assert_eq!(info.vendor, meta.vendor);
        assert_eq!(info.tags, meta.tags);
        assert_eq!(
            info.picture,
            Some(("image/png".to_string(), 2, 3, PNG.len()))
        );
        ffmpeg_check(&f, &ch, 16, "tags");

        // Block layout: STREAMINFO, VORBIS_COMMENT, PICTURE, PADDING (last).
        let mut at = 4;
        let mut kinds = Vec::new();
        loop {
            let last = f[at] & 0x80 != 0;
            let len = (be32(&f, at) & 0xFF_FFFF) as usize;
            kinds.push((f[at] & 0x7F, len, last));
            at += 4 + len;
            if last {
                break;
            }
        }
        assert_eq!(kinds.len(), 4);
        assert_eq!(kinds[0], (0, 34, false));
        assert_eq!((kinds[1].0, kinds[1].2), (4, false));
        assert_eq!((kinds[2].0, kinds[2].2), (6, false));
        assert_eq!(kinds[3], (1, PADDING_BYTES, true));
        assert_eq!(&f[at..at + 2], &[0xFF, 0xF8]);
        // Picture type 3 (front cover).
        let pic_at = 4 + 38 + 4 + kinds[1].1;
        assert_eq!(be32(&f, pic_at + 4), 3);

        // Without picture and with an empty vendor.
        let f = encode(&ch, 44_100, 16, &FlacMeta::default()).unwrap();
        let reader = claxon::FlacReader::new(IoCursor::new(&f[..])).unwrap();
        assert_eq!(reader.vendor(), Some(DEFAULT_VENDOR));
        assert_eq!(reader.tags().count(), 0);
        assert_eq!(read_info(&f).unwrap().picture, None);
    }

    #[test]
    fn picture_headers() {
        let p = Picture::from_bytes(PNG.to_vec()).unwrap();
        assert_eq!(
            (p.mime.as_str(), p.width, p.height, p.depth),
            ("image/png", 2, 3, 24)
        );
        // JPEG with APP0 and a baseline frame header, 640x480, 3 components.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        jpeg.extend_from_slice(b"JFIF\0\x01\x01\x00\x00\x01\x00\x01\x00\x00");
        jpeg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01, 0xE0, 0x02, 0x80, 0x03]);
        jpeg.extend_from_slice(&[1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9]);
        let p = Picture::from_bytes(jpeg.clone()).unwrap();
        assert_eq!(
            (p.mime.as_str(), p.width, p.height, p.depth),
            ("image/jpeg", 640, 480, 24)
        );
        let path = temp_path("cover").with_extension("jpg");
        std::fs::write(&path, &jpeg).unwrap();
        let from_file = Picture::from_file(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(from_file.unwrap(), p);
        assert!(Picture::from_bytes(b"GIF89a....".to_vec()).is_err());
        assert!(Picture::from_bytes(vec![0xFF, 0xD8, 0xFF, 0xD9]).is_err());
        assert!(Picture::from_file(std::path::Path::new("/nonexistent/cover.png")).is_err());
    }

    #[test]
    fn invalid_input_is_rejected() {
        let m = FlacMeta::default();
        assert!(encode(&[], 44_100, 16, &m).is_err());
        assert!(encode(&[vec![0], vec![0], vec![0]], 44_100, 16, &m).is_err());
        assert!(encode(&[vec![0, 1], vec![0]], 44_100, 16, &m).is_err());
        assert!(encode(&[vec![32768]], 44_100, 16, &m).is_err());
        assert!(encode(&[vec![-32769]], 44_100, 16, &m).is_err());
        assert!(encode(&[vec![0]], 44_100, 25, &m).is_err());
        assert!(encode(&[vec![0]], 44_100, 7, &m).is_err());
        assert!(encode(&[vec![0]], 0, 16, &m).is_err());
        assert!(encode(&[vec![0]], 655_351, 16, &m).is_err());
        let bad = FlacMeta {
            tags: vec![("A=B".into(), "x".into())],
            ..FlacMeta::default()
        };
        assert!(encode(&[vec![0]], 44_100, 16, &bad).is_err());
        assert!(read_info(b"RIFF....").is_err());
        assert!(read_info(b"fLaC\x80\x00\x00\x22").is_err());
    }

    #[test]
    fn frame_header_codes() {
        let mut v = Vec::new();
        push_utf8_number(0x7F, &mut v);
        push_utf8_number(0x80, &mut v);
        push_utf8_number(0x7FF, &mut v);
        push_utf8_number(0x800, &mut v);
        assert_eq!(v, [0x7F, 0xC2, 0x80, 0xDF, 0xBF, 0xE0, 0xA0, 0x80]);
        let mut v = Vec::new();
        push_utf8_number((1 << 36) - 1, &mut v);
        assert_eq!(v, [0xFE, 0xBF, 0xBF, 0xBF, 0xBF, 0xBF, 0xBF]);
        assert_eq!(rate_code(44_100), (9, 0, 0));
        assert_eq!(rate_code(50_000), (12, 1, 50));
        assert_eq!(rate_code(37_800), (13, 2, 37_800));
        assert_eq!(rate_code(352_800), (14, 2, 35_280));
        assert_eq!(rate_code(705_601), (0, 0, 0));
        // CRC check values for "123456789".
        assert_eq!(crc8(b"123456789"), 0xF4);
        assert_eq!(crc16(b"123456789"), 0xFEE8);
    }

    /// Run with: cargo test --release -- --ignored --nocapture speed
    #[test]
    #[ignore]
    fn speed() {
        let rate = 96_000u32;
        let secs = 120usize;
        let len = rate as usize * secs;
        let mut r = Rng(77);
        let mut l = Vec::with_capacity(len);
        let mut rr = Vec::with_capacity(len);
        for i in 0..len {
            let t = i as f64 / f64::from(rate);
            let music = 0.3 * (2.0 * std::f64::consts::PI * 110.0 * t).sin()
                + 0.2 * (2.0 * std::f64::consts::PI * 440.0 * t * (1.0 + 0.001 * t)).sin()
                + 0.1 * (2.0 * std::f64::consts::PI * 3520.0 * t).sin();
            let base = (music * 8_000_000.0) as i32;
            l.push(base + r.sample(12));
            rr.push((base as f64 * 0.8) as i32 + r.sample(12));
        }
        let ch = vec![l, rr];
        let start = std::time::Instant::now();
        let f = encode(&ch, rate, 24, &FlacMeta::default()).unwrap();
        let el = start.elapsed().as_secs_f64();
        eprintln!(
            "96 kHz 24-bit stereo, {secs} s: {el:.3} s, {:.0}x realtime, ratio {:.3}",
            secs as f64 / el,
            f.len() as f64 / pcm_size(&ch, 24) as f64
        );
        claxon_check(&f, &ch, rate, 24);
    }

    /// The streaming writer gives the same stream as `encode` (apart from
    /// the CUESHEET block) for any way the samples are handed in, and the
    /// cue sheet reads back (also through ffmpeg, which shows it as
    /// chapters).
    #[test]
    fn streaming_writer_and_cuesheet() {
        let len = BLOCK_SIZE * (STREAM_FRAMES + 5) + 77;
        let ch = vec![
            sine(len, 24, 48_000, 440.0, 0.5),
            sine(len, 24, 48_000, 660.0, 0.4),
        ];
        let meta = FlacMeta {
            vendor: "v".into(),
            tags: vec![("TITLE".into(), "Album åäö".into())],
            picture: Some(Picture::from_bytes(PNG.to_vec()).unwrap()),
        };
        let whole = encode(&ch, 48_000, 24, &meta).unwrap();
        let sheet = CueSheet {
            catalog: "0123456789012".into(),
            tracks: vec![
                CueTrack {
                    number: 1,
                    offset: 0,
                    isrc: "SEABC2600001".into(),
                    indexes: vec![(1, 0)],
                },
                CueTrack {
                    number: 2,
                    offset: 100_000,
                    isrc: String::new(),
                    indexes: vec![(0, 0), (1, 48_000), (2, 60_000)],
                },
            ],
            lead_out: len as u64,
        };
        for (k, piece) in [(0usize, 1000usize), (1, BLOCK_SIZE * 70), (2, len)] {
            let path = temp_path(&format!("stream{k}"));
            let mut w = FlacWriter::create(&path, 48_000, 24, 2, &meta, Some(&sheet)).unwrap();
            let mut at = 0;
            while at < len {
                let b = (at + piece).min(len);
                w.write(&[&ch[0][at..b], &ch[1][at..b]]).unwrap();
                at = b;
            }
            assert_eq!(w.finish().unwrap(), len as u64);
            let f = std::fs::read(&path).unwrap();
            assert_eq!(read_cuesheet(&f).unwrap(), Some(sheet.clone()));
            assert_eq!(read_info(&f).unwrap(), read_info(&whole).unwrap());
            // The audio frames are the same bytes.
            let tail = |x: &[u8]| x.len() - x.windows(2).position(|w| w == [0xff, 0xf8]).unwrap();
            assert_eq!(tail(&f), tail(&whole));
            assert_eq!(&f[f.len() - 1000..], &whole[whole.len() - 1000..]);
            claxon_check(&f, &ch, 48_000, 24);
            if k == 0 && std::path::Path::new("/usr/bin/ffprobe").exists() {
                let o = Command::new("ffprobe")
                    .args(["-v", "error", "-show_chapters", "-of", "compact"])
                    .arg(&path)
                    .output()
                    .unwrap();
                let t = String::from_utf8_lossy(&o.stdout);
                // ffmpeg shows the CUESHEET's tracks as chapters.
                assert_eq!(t.lines().count(), 2, "{t}");
                assert!(t.contains("start=100000"), "{t}");
            }
            let _ = std::fs::remove_file(&path);
        }
        assert_eq!(read_cuesheet(&whole).unwrap(), None);
        // Bad sheets are refused.
        let mut bad = sheet.clone();
        bad.tracks[1].offset = len as u64 + 1;
        assert!(cuesheet_block(&bad).is_err());
        bad = sheet.clone();
        bad.tracks[0].indexes.clear();
        assert!(cuesheet_block(&bad).is_err());
        let path = temp_path("bad");
        assert!(FlacWriter::create(&path, 48_000, 25, 2, &meta, None).is_err());
        let mut w = FlacWriter::create(&path, 48_000, 16, 2, &meta, None).unwrap();
        assert!(w.write(&[&[40_000], &[0]]).is_err());
        drop(w);
        assert!(!path.exists());
    }
}
