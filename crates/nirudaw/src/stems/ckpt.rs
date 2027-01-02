//! A reader for the TensorFlow checkpoint the separation model comes in
//! (a "tensor bundle": `model.index`, an SSTable of tensor names to
//! their place in `model.data-00000-of-00001`). Only what the model
//! needs: uncompressed blocks, one shard, float tensors.
use std::collections::HashMap;
use std::path::Path;

/// A tensor's shape and its place in the data file.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub dtype: u64,
    pub shape: Vec<usize>,
    pub offset: u64,
    pub size: u64,
}

fn varint(b: &[u8], i: &mut usize) -> Result<u64, String> {
    let mut r = 0u64;
    let mut s = 0;
    loop {
        let c = *b.get(*i).ok_or("index: cut short")?;
        *i += 1;
        if s > 63 {
            return Err("index: bad number".into());
        }
        r |= ((c & 0x7f) as u64) << s;
        s += 7;
        if c < 0x80 {
            return Ok(r);
        }
    }
}

/// Key/value pairs.
type Pairs = Vec<(Vec<u8>, Vec<u8>)>;

/// The key/value pairs of one SSTable block at `off`, `len` bytes.
fn block(d: &[u8], off: usize, len: usize) -> Result<Pairs, String> {
    let end = off
        .checked_add(len)
        .filter(|e| *e < d.len())
        .ok_or("index: block outside the file")?;
    if d[end] != 0 {
        return Err("index: compressed blocks are not read".into());
    }
    let b = &d[off..end];
    if b.len() < 4 {
        return Err("index: short block".into());
    }
    let restarts = u32::from_le_bytes(b[b.len() - 4..].try_into().unwrap_or([0; 4])) as usize;
    let data_end = b
        .len()
        .checked_sub(4 + 4 * restarts)
        .ok_or("index: bad restarts")?;
    let mut i = 0;
    let mut last: Vec<u8> = Vec::new();
    let mut out = Vec::new();
    while i < data_end {
        let shared = varint(b, &mut i)? as usize;
        let own = varint(b, &mut i)? as usize;
        let vlen = varint(b, &mut i)? as usize;
        if shared > last.len() || i + own + vlen > data_end {
            return Err("index: bad entry".into());
        }
        let mut k = last[..shared].to_vec();
        k.extend_from_slice(&b[i..i + own]);
        i += own;
        let v = b[i..i + vlen].to_vec();
        i += vlen;
        last = k.clone();
        out.push((k, v));
    }
    Ok(out)
}

/// The fields of a protobuf message: (field number, varint or bytes).
fn fields(v: &[u8]) -> Result<Vec<(u64, u64, Vec<u8>)>, String> {
    let mut i = 0;
    let mut out = Vec::new();
    while i < v.len() {
        let tag = varint(v, &mut i)?;
        let (num, wire) = (tag >> 3, tag & 7);
        match wire {
            0 => out.push((num, varint(v, &mut i)?, Vec::new())),
            1 | 5 => {
                let n = if wire == 1 { 8 } else { 4 };
                if i + n > v.len() {
                    return Err("index: cut short".into());
                }
                i += n;
            }
            2 => {
                let n = varint(v, &mut i)? as usize;
                if i + n > v.len() {
                    return Err("index: cut short".into());
                }
                out.push((num, 0, v[i..i + n].to_vec()));
                i += n;
            }
            _ => return Err("index: unknown field type".into()),
        }
    }
    Ok(out)
}

/// A BundleEntryProto: dtype 1, shape 2 (dims 2, size 1), shard 3,
/// offset 4, size 5.
fn entry(v: &[u8]) -> Result<Entry, String> {
    let mut e = Entry {
        dtype: 0,
        shape: Vec::new(),
        offset: 0,
        size: 0,
    };
    for (num, x, bytes) in fields(v)? {
        match num {
            1 => e.dtype = x,
            2 => {
                for (n2, _, dim) in fields(&bytes)? {
                    if n2 == 2 {
                        for (n3, size, _) in fields(&dim)? {
                            if n3 == 1 {
                                e.shape.push(size as usize);
                            }
                        }
                    }
                }
            }
            3 if x != 0 => return Err("index: more than one shard".into()),
            4 => e.offset = x,
            5 => e.size = x,
            _ => {}
        }
    }
    Ok(e)
}

/// The tensors named in an index file's bytes.
pub fn parse_index(d: &[u8]) -> Result<HashMap<String, Entry>, String> {
    if d.len() < 48 {
        return Err("index: too short".into());
    }
    let foot = &d[d.len() - 48..];
    if foot[40..] != 0xdb4775248b80fb57u64.to_le_bytes() {
        return Err("index: not a TensorFlow checkpoint index".into());
    }
    let mut i = 0;
    let _meta_off = varint(foot, &mut i)?;
    let _meta_len = varint(foot, &mut i)?;
    let idx_off = varint(foot, &mut i)? as usize;
    let idx_len = varint(foot, &mut i)? as usize;
    let mut out = HashMap::new();
    for (_, handle) in block(d, idx_off, idx_len)? {
        let mut j = 0;
        let off = varint(&handle, &mut j)? as usize;
        let len = varint(&handle, &mut j)? as usize;
        for (k, v) in block(d, off, len)? {
            if k.is_empty() {
                continue; // the header
            }
            let name = String::from_utf8_lossy(&k).into_owned();
            out.insert(name, entry(&v)?);
        }
    }
    Ok(out)
}

/// A checkpoint: its index and its data file read into memory.
pub struct Ckpt {
    pub index: HashMap<String, Entry>,
    data: Vec<u8>,
}

impl Ckpt {
    /// `dir/model.index` and `dir/model.data-00000-of-00001`.
    pub fn open(dir: &Path) -> Result<Ckpt, String> {
        let idx = std::fs::read(dir.join("model.index"))
            .map_err(|e| format!("{}: {e}", dir.join("model.index").display()))?;
        let index = parse_index(&idx)?;
        let data_path = dir.join("model.data-00000-of-00001");
        let data =
            std::fs::read(&data_path).map_err(|e| format!("{}: {e}", data_path.display()))?;
        Ok(Ckpt { index, data })
    }

    /// Float tensor `name` with its shape (checked against `shape`).
    pub fn tensor(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>, String> {
        let e = self
            .index
            .get(name)
            .ok_or_else(|| format!("the model has no {name}"))?;
        if e.dtype != 1 {
            return Err(format!("{name}: not float"));
        }
        if e.shape != shape {
            return Err(format!("{name}: shape {:?}, expected {shape:?}", e.shape));
        }
        let n: usize = shape.iter().product();
        if e.size as usize != n * 4 {
            return Err(format!("{name}: size {}", e.size));
        }
        let s = e.offset as usize;
        let bytes = self
            .data
            .get(s..s + n * 4)
            .ok_or_else(|| format!("{name}: outside the data file"))?;
        Ok(bytes
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_varint(v: &mut Vec<u8>, mut x: u64) {
        loop {
            let b = (x & 0x7f) as u8;
            x >>= 7;
            if x == 0 {
                v.push(b);
                return;
            }
            v.push(b | 0x80);
        }
    }

    /// A block of entries (no shared prefixes) and its trailer.
    fn make_block(entries: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
        let mut b = Vec::new();
        for (k, v) in entries {
            put_varint(&mut b, 0);
            put_varint(&mut b, k.len() as u64);
            put_varint(&mut b, v.len() as u64);
            b.extend_from_slice(k);
            b.extend_from_slice(v);
        }
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b
    }

    /// A small index like TensorFlow writes: one data block, the index
    /// block, the footer.
    pub fn fake_index(tensors: &[(&str, Vec<usize>, u64)]) -> Vec<u8> {
        let mut entries: Vec<(&[u8], Vec<u8>)> = vec![(b"", vec![8, 1])];
        for (name, shape, off) in tensors {
            let mut shp = Vec::new();
            for d in shape {
                let mut dim = Vec::new();
                put_varint(&mut dim, 8); // field 1, varint
                put_varint(&mut dim, *d as u64);
                put_varint(&mut shp, 18); // field 2, bytes
                put_varint(&mut shp, dim.len() as u64);
                shp.extend(dim);
            }
            let mut e = vec![8, 1]; // dtype float
            put_varint(&mut e, 18);
            put_varint(&mut e, shp.len() as u64);
            e.extend(shp);
            put_varint(&mut e, 32); // offset
            put_varint(&mut e, *off);
            put_varint(&mut e, 40); // size
            put_varint(&mut e, shape.iter().product::<usize>() as u64 * 4);
            entries.push((name.as_bytes(), e));
        }
        let mut d = make_block(&entries);
        let data_len = d.len();
        d.extend_from_slice(&[0, 0, 0, 0, 0]); // type + crc
        let mut handle = Vec::new();
        put_varint(&mut handle, 0);
        put_varint(&mut handle, data_len as u64);
        let idx = make_block(&[(b"z", handle)]);
        let idx_off = d.len();
        d.extend_from_slice(&idx);
        d.extend_from_slice(&[0, 0, 0, 0, 0]);
        let mut foot = Vec::new();
        put_varint(&mut foot, 0);
        put_varint(&mut foot, 0);
        put_varint(&mut foot, idx_off as u64);
        put_varint(&mut foot, idx.len() as u64);
        foot.resize(40, 0);
        foot.extend_from_slice(&0xdb4775248b80fb57u64.to_le_bytes());
        d.extend(foot);
        d
    }

    #[test]
    fn an_index_gives_names_shapes_and_places() {
        let d = fake_index(&[
            ("conv2d/kernel", vec![5, 5, 2, 16], 64),
            ("conv2d/bias", vec![16], 0),
        ]);
        let ix = parse_index(&d).unwrap();
        assert_eq!(ix["conv2d/kernel"].shape, vec![5, 5, 2, 16]);
        assert_eq!(ix["conv2d/kernel"].offset, 64);
        assert_eq!(ix["conv2d/kernel"].size, 3200);
        assert_eq!(ix["conv2d/bias"].shape, vec![16]);
        assert!(parse_index(&d[..40]).is_err());
        let mut bad = d.clone();
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert!(parse_index(&bad).is_err());
    }
}
