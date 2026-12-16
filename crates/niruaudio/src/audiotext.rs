//! Audio as text (NIRUDAMB's loops, 0.23; shared since 0.26): 16-bit
//! samples, each plane as differences, deflated and in base64, for a
//! plugin's state. Never on the audio thread.

/// A loop's audio outside the engine (0.23): kept in a plugin's state,
/// chopped to PULSE.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoopAudio {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub rate: f32,
}

/// The longest encoded text a state keeps per looper (characters): about
/// 32 s of stereo at 48 kHz after deflate. A loop over it is not kept.
pub const KEEP_MAX_CHARS: usize = 12 << 20;

/// A loop as text for a plugin's state: `L1 rate frames channels` and the
/// 16-bit samples (dithered, the left and right planes each as
/// differences from the sample before) deflated and in base64. Mono when
/// both sides are the same. Not on the audio thread.
pub fn encode(a: &LoopAudio) -> String {
    let n = if a.r.is_empty() {
        a.l.len()
    } else {
        a.l.len().min(a.r.len())
    };
    let mono = a.r.is_empty() || a.l[..n] == a.r[..n];
    let chans: Vec<&[f32]> = if mono {
        vec![&a.l[..n]]
    } else {
        vec![&a.l[..n], &a.r[..n]]
    };
    let mut raw = Vec::with_capacity(n * 2 * chans.len());
    let mut rng = 0x2545_f491u32;
    for ch in chans.iter() {
        let mut prev = 0i16;
        for &x in ch.iter() {
            // TPDF dither of one bit.
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            let d1 = (rng & 0xffff) as f32 / 65536.0;
            let d2 = (rng >> 16) as f32 / 65536.0;
            let v = (x.clamp(-1.0, 1.0) * 32767.0 + d1 - d2).round();
            let q = v.clamp(-32768.0, 32767.0) as i16;
            raw.extend_from_slice(&q.wrapping_sub(prev).to_le_bytes());
            prev = q;
        }
    }
    let z = miniz_oxide::deflate::compress_to_vec(&raw, 6);
    format!(
        "L1 {} {} {} {}",
        a.rate.round() as u32,
        n,
        chans.len(),
        b64_encode(&z)
    )
}

/// A loop from `encode`'s text (None when it is not one).
pub fn decode(text: &str) -> Option<LoopAudio> {
    let mut it = text.split_ascii_whitespace();
    if it.next()? != "L1" {
        return None;
    }
    let rate: u32 = it.next()?.parse().ok()?;
    let n: usize = it.next()?.parse().ok()?;
    let ch: usize = it.next()?.parse().ok()?;
    if !(1..=2).contains(&ch) || n == 0 || n > 400 * 192_000 || !(8000..=768_000).contains(&rate) {
        return None;
    }
    let z = b64_decode(it.next()?)?;
    let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(&z, n * 2 * ch).ok()?;
    if raw.len() != n * 2 * ch {
        return None;
    }
    let mut planes = vec![Vec::with_capacity(n); ch];
    for (k, p) in planes.iter_mut().enumerate() {
        let mut prev = 0i16;
        for i in 0..n {
            let o = (k * n + i) * 2;
            let d = i16::from_le_bytes([raw[o], raw[o + 1]]);
            prev = prev.wrapping_add(d);
            p.push(prev as f32 / 32767.0);
        }
    }
    let l = planes.remove(0);
    let r = planes.pop().unwrap_or_else(|| l.clone());
    Some(LoopAudio {
        l,
        r,
        rate: rate as f32,
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let w = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                s.push(B64[(w >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut rev = [255u8; 256];
    for (i, &c) in B64.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut w, mut bits) = (0u32, 0u32);
    for ch in s.bytes() {
        if ch == b'=' {
            break;
        }
        let v = rev[ch as usize];
        if v == 255 {
            return None;
        }
        let v = v as u32;
        w = w << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((w >> bits & 0xff) as u8);
        }
    }
    Some(out)
}
