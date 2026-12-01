//! iTunes-style metadata for MP4 audio (M4A): writing and reading the
//! `moov/udta/meta/ilst` atoms of a file ffmpeg encoded.
//!
//! Why our own writer: ffmpeg's `ipod` muxer writes the common atoms from
//! `-metadata`, but it drops keys it does not know (the ISRC, the label,
//! the catalogue number: they only come out as QuickTime `mdta` keys with
//! `-movflags use_metadata_tags`, which iTunes, Apple Music and most
//! taggers do not read), it writes no `rtng` (explicit) atom, and every
//! value would pass through a command line. So ffmpeg encodes without
//! metadata and [`retag`] replaces the metadata afterwards, the same way
//! for every file.
//!
//! What [`retag`] does:
//!
//! * The top-level boxes are kept in order, except that `moov` moves to
//!   just after `ftyp` (a "fast start" file: players and web servers can
//!   start before the whole file is read), and an old top-level `free`
//!   box right before `moov` is dropped.
//! * Inside `moov`, any `udta/meta` is replaced by a new one: a `meta`
//!   full box holding an `hdlr` of type `mdir` (manufacturer `appl`, as
//!   iTunes writes it) and the `ilst`. Other `udta` children are kept.
//! * Every chunk offset (`stco`, `co64` in every `trak`) is moved by the
//!   distance the media data moved. A 32-bit offset that would overflow
//!   is an error (ffmpeg uses `co64` for such files).
//!
//! The `ilst` items: each is a box named after the key (`©nam`, `trkn`,
//! ...) holding a `data` box with a type (1 UTF-8 text, 0 binary for
//! `trkn` and `disk`, 21 a signed integer for `rtng`, 13 JPEG or 14 PNG
//! for `covr`) and a zero locale. Freeform items (`----`) hold a `mean`
//! ("com.apple.iTunes"), a `name` and the `data` box, as iTunes and
//! MusicBrainz Picard write them.

/// An `ilst` value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// `trkn` and `disk`: the number and the total.
    Pair(u16, u16),
    /// A one byte integer (`rtng`: 1 explicit, 2 clean).
    Byte(u8),
    /// `covr`: JPEG or PNG data.
    Image(Vec<u8>),
}

/// One item: the atom name ("©nam", "aART", "trkn") or a freeform key
/// written as "----:MEAN:NAME" ("----:com.apple.iTunes:ISRC").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub value: Value,
}

impl Item {
    pub fn text(key: &str, v: &str) -> Item {
        Item {
            key: key.into(),
            value: Value::Text(v.into()),
        }
    }
    /// A freeform item under "com.apple.iTunes".
    pub fn itunes(name: &str, v: &str) -> Item {
        Item::text(&format!("----:com.apple.iTunes:{name}"), v)
    }
}

// ------------------------------------------------------------------ boxes

#[derive(Clone, Copy, Debug)]
struct BoxRef {
    kind: [u8; 4],
    /// The whole box, header included.
    start: usize,
    end: usize,
    /// Where the body starts.
    body: usize,
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn be64(b: &[u8], at: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[at..at + 8]);
    u64::from_be_bytes(a)
}

/// The boxes in `data[from..to]`.
fn boxes(data: &[u8], from: usize, to: usize) -> Result<Vec<BoxRef>, String> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        if at + 8 > to {
            return Err("a truncated MP4 box".into());
        }
        let size32 = be32(data, at) as u64;
        let mut kind = [0u8; 4];
        kind.copy_from_slice(&data[at + 4..at + 8]);
        let (size, body) = match size32 {
            0 => ((to - at) as u64, at + 8),
            1 => {
                if at + 16 > to {
                    return Err("a truncated MP4 box".into());
                }
                (be64(data, at + 8), at + 16)
            }
            s => (s, at + 8),
        };
        let end = (at as u64)
            .checked_add(size)
            .filter(|&e| e <= to as u64 && size >= (body - at) as u64)
            .ok_or_else(|| format!("a broken MP4 box {:?}", String::from_utf8_lossy(&kind)))?
            as usize;
        out.push(BoxRef {
            kind,
            start: at,
            end,
            body,
        });
        at = end;
    }
    Ok(out)
}

fn put_box(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
}

/// A key's four bytes ("©nam" is A9 6E 61 6D: the name is Latin-1).
fn atom_name(key: &str) -> Result<[u8; 4], String> {
    let b: Vec<u8> = key
        .chars()
        .map(|c| {
            if (c as u32) < 256 {
                Ok(c as u8)
            } else {
                Err(())
            }
        })
        .collect::<Result<_, _>>()
        .map_err(|_| format!("not an MP4 atom name: {key}"))?;
    if b.len() != 4 {
        return Err(format!("not an MP4 atom name: {key}"));
    }
    Ok([b[0], b[1], b[2], b[3]])
}

fn data_box(kind: u32, payload: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(payload.len() + 16);
    b.extend_from_slice(&kind.to_be_bytes()); // version 0 and the type
    b.extend_from_slice(&[0, 0, 0, 0]); // locale
    b.extend_from_slice(payload);
    let mut out = Vec::with_capacity(b.len() + 8);
    put_box(&mut out, b"data", &b);
    out
}

/// The `ilst` box.
pub fn ilst(items: &[Item]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    for it in items {
        let data = match &it.value {
            Value::Text(s) => data_box(1, s.as_bytes()),
            Value::Pair(n, t) => {
                let mut p = vec![0u8, 0];
                p.extend_from_slice(&n.to_be_bytes());
                p.extend_from_slice(&t.to_be_bytes());
                if it.key == "trkn" {
                    p.extend_from_slice(&[0, 0]);
                }
                data_box(0, &p)
            }
            Value::Byte(v) => data_box(21, &[*v]),
            Value::Image(img) => {
                let t = if img.starts_with(&[0xff, 0xd8, 0xff]) {
                    13
                } else if img.starts_with(b"\x89PNG\r\n\x1a\n") {
                    14
                } else {
                    return Err("the cover must be a JPEG or PNG picture".into());
                };
                data_box(t, img)
            }
        };
        let mut item = Vec::new();
        if let Some(rest) = it.key.strip_prefix("----:") {
            let (mean, name) = rest
                .split_once(':')
                .ok_or_else(|| format!("a freeform key needs a mean and a name: {}", it.key))?;
            let mut m = vec![0u8; 4];
            m.extend_from_slice(mean.as_bytes());
            put_box(&mut item, b"mean", &m);
            let mut n = vec![0u8; 4];
            n.extend_from_slice(name.as_bytes());
            put_box(&mut item, b"name", &n);
            item.extend_from_slice(&data);
            put_box(&mut body, b"----", &item);
        } else {
            put_box(&mut body, &atom_name(&it.key)?, &data);
        }
    }
    let mut out = Vec::new();
    put_box(&mut out, b"ilst", &body);
    Ok(out)
}

/// `meta` (a full box): `hdlr` mdir/appl and the `ilst`.
fn meta_box(items: &[Item]) -> Result<Vec<u8>, String> {
    let mut hdlr = vec![0u8; 8]; // version, flags, pre_defined
    hdlr.extend_from_slice(b"mdir");
    hdlr.extend_from_slice(b"appl");
    hdlr.extend_from_slice(&[0u8; 8]);
    hdlr.push(0); // empty name
    let mut body = vec![0u8; 4];
    put_box(&mut body, b"hdlr", &hdlr);
    body.extend_from_slice(&ilst(items)?);
    let mut out = Vec::new();
    put_box(&mut out, b"meta", &body);
    Ok(out)
}

/// Copy a container, moving chunk offsets by `delta` and recursing into
/// the boxes on the way to `stco`/`co64`.
fn rebuild(data: &[u8], b: BoxRef, delta: i64, out: &mut Vec<u8>) -> Result<(), String> {
    match &b.kind {
        b"trak" | b"mdia" | b"minf" | b"stbl" | b"edts" => {
            let mut body = Vec::with_capacity(b.end - b.body);
            for c in boxes(data, b.body, b.end)? {
                rebuild(data, c, delta, &mut body)?;
            }
            put_box(out, &b.kind, &body);
        }
        b"stco" | b"co64" => {
            let wide = &b.kind == b"co64";
            let body = &data[b.body..b.end];
            if body.len() < 8 {
                return Err("a broken chunk offset table".into());
            }
            let n = be32(body, 4) as usize;
            let w = if wide { 8 } else { 4 };
            if body.len() < 8 + n * w {
                return Err("a broken chunk offset table".into());
            }
            let mut nb = body[..8].to_vec();
            for k in 0..n {
                let at = 8 + k * w;
                let v = if wide {
                    be64(body, at) as i64
                } else {
                    be32(body, at) as i64
                };
                let v = v + delta;
                if v < 0 {
                    return Err("a chunk offset outside the file".into());
                }
                if wide {
                    nb.extend_from_slice(&(v as u64).to_be_bytes());
                } else {
                    let v = u32::try_from(v).map_err(|_| "a chunk offset past 4 GiB")?;
                    nb.extend_from_slice(&v.to_be_bytes());
                }
            }
            nb.extend_from_slice(&body[8 + n * w..]);
            put_box(out, &b.kind, &nb);
        }
        _ => out.extend_from_slice(&data[b.start..b.end]),
    }
    Ok(())
}

/// A new `moov` with the metadata replaced and the offsets moved.
fn new_moov(data: &[u8], moov: BoxRef, items: &[Item], delta: i64) -> Result<Vec<u8>, String> {
    let mut body = Vec::with_capacity(moov.end - moov.body + 4096);
    let mut udta_rest: Vec<u8> = Vec::new();
    for c in boxes(data, moov.body, moov.end)? {
        if &c.kind == b"udta" {
            for u in boxes(data, c.body, c.end)? {
                if &u.kind != b"meta" {
                    udta_rest.extend_from_slice(&data[u.start..u.end]);
                }
            }
        } else {
            rebuild(data, c, delta, &mut body)?;
        }
    }
    udta_rest.extend_from_slice(&meta_box(items)?);
    put_box(&mut body, b"udta", &udta_rest);
    let mut out = Vec::with_capacity(body.len() + 8);
    if body.len() + 8 > u32::MAX as usize {
        return Err("the MP4 header is too large".into());
    }
    put_box(&mut out, b"moov", &body);
    Ok(out)
}

/// Replace the metadata of an MP4 file and put `moov` first (see the
/// module notes).
pub fn retag(data: &[u8], items: &[Item]) -> Result<Vec<u8>, String> {
    let top = boxes(data, 0, data.len())?;
    let moov = *top
        .iter()
        .find(|b| &b.kind == b"moov")
        .ok_or("not an MP4 file (no moov)")?;
    if top.iter().filter(|b| &b.kind == b"moov").count() != 1 {
        return Err("an MP4 file with more than one moov".into());
    }
    if top.first().map(|b| &b.kind) != Some(b"ftyp") {
        return Err("not an MP4 file (no ftyp)".into());
    }
    // The new order: ftyp, moov, the rest (a free box ffmpeg left in front
    // of the old moov goes away with it).
    let mut rest: Vec<BoxRef> = Vec::new();
    for (k, b) in top.iter().enumerate().skip(1) {
        if &b.kind == b"moov" {
            continue;
        }
        let before_moov = top.get(k + 1).map(|n| &n.kind == b"moov").unwrap_or(false);
        if &b.kind == b"free" && before_moov {
            continue;
        }
        rest.push(*b);
    }
    // The moov size does not depend on the offsets: build once to learn it.
    let size = new_moov(data, moov, items, 0)?.len();
    let ftyp = top[0];
    let mdat_old = top
        .iter()
        .find(|b| &b.kind == b"mdat")
        .ok_or("an MP4 file without media data")?
        .start as i64;
    let mut pos = (ftyp.end - ftyp.start + size) as i64;
    let mut mdat_new = None;
    for b in &rest {
        if &b.kind == b"mdat" && mdat_new.is_none() {
            mdat_new = Some(pos);
        }
        pos += (b.end - b.start) as i64;
    }
    let delta = mdat_new.unwrap_or(mdat_old) - mdat_old;
    // With several mdat boxes all of them must move by the same distance.
    let mut check_old = Vec::new();
    for b in &top {
        if &b.kind == b"mdat" {
            check_old.push(b.start as i64);
        }
    }
    let mut check_new = Vec::new();
    let mut p = (ftyp.end - ftyp.start + size) as i64;
    for b in &rest {
        if &b.kind == b"mdat" {
            check_new.push(p);
        }
        p += (b.end - b.start) as i64;
    }
    if check_old
        .iter()
        .zip(&check_new)
        .any(|(a, b)| b - a != delta)
    {
        return Err("the media data boxes would move apart".into());
    }
    let moov_new = new_moov(data, moov, items, delta)?;
    debug_assert_eq!(moov_new.len(), size);
    let mut out = Vec::with_capacity(data.len() + moov_new.len());
    out.extend_from_slice(&data[ftyp.start..ftyp.end]);
    out.extend_from_slice(&moov_new);
    for b in &rest {
        out.extend_from_slice(&data[b.start..b.end]);
    }
    Ok(out)
}

// ------------------------------------------------------------------ reading

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// The `ilst` items of an MP4 file.
pub fn read(data: &[u8]) -> Result<Vec<Item>, String> {
    let top = boxes(data, 0, data.len())?;
    let moov = top
        .iter()
        .find(|b| &b.kind == b"moov")
        .ok_or("not an MP4 file (no moov)")?;
    let find = |from: usize, to: usize, k: &[u8; 4]| -> Result<Option<BoxRef>, String> {
        Ok(boxes(data, from, to)?.into_iter().find(|b| &b.kind == k))
    };
    let Some(udta) = find(moov.body, moov.end, b"udta")? else {
        return Ok(Vec::new());
    };
    let Some(meta) = find(udta.body, udta.end, b"meta")? else {
        return Ok(Vec::new());
    };
    // meta is a full box: 4 bytes of version and flags first.
    let Some(il) = find(meta.body + 4, meta.end, b"ilst")? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for it in boxes(data, il.body, il.end)? {
        let kids = boxes(data, it.body, it.end)?;
        let mut key = latin1(&it.kind);
        if &it.kind == b"----" {
            let get = |k: &[u8; 4]| {
                kids.iter()
                    .find(|b| &b.kind == k)
                    .map(|b| String::from_utf8_lossy(&data[b.body + 4..b.end]).into_owned())
                    .unwrap_or_default()
            };
            key = format!("----:{}:{}", get(b"mean"), get(b"name"));
        }
        let Some(d) = kids.iter().find(|b| &b.kind == b"data") else {
            continue;
        };
        if d.end < d.body + 8 {
            return Err("a broken data atom".into());
        }
        let t = be32(data, d.body) & 0x00ff_ffff;
        let p = &data[d.body + 8..d.end];
        let value = match (t, key.as_str()) {
            (1, _) => Value::Text(String::from_utf8_lossy(p).into_owned()),
            (13 | 14, _) => Value::Image(p.to_vec()),
            (_, "trkn" | "disk") if p.len() >= 6 => Value::Pair(
                u16::from_be_bytes([p[2], p[3]]),
                u16::from_be_bytes([p[4], p[5]]),
            ),
            (21, _) if !p.is_empty() => Value::Byte(p[p.len() - 1]),
            _ => continue,
        };
        out.push(Item { key, value });
    }
    Ok(out)
}

/// The text of `key` in `items`.
pub fn text<'a>(items: &'a [Item], key: &str) -> Option<&'a str> {
    items.iter().find_map(|i| match (&i.value, i.key == key) {
        (Value::Text(s), true) => Some(s.as_str()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny MP4-shaped file: ftyp, free, mdat, moov (with one trak
    /// holding stco and co64 tables and an old udta/meta).
    fn fake(mdat_payload: &[u8]) -> Vec<u8> {
        let mut f = Vec::new();
        put_box(&mut f, b"ftyp", b"M4A \0\0\x02\0M4A isom");
        put_box(&mut f, b"free", &[0u8; 8]);
        let mdat_at = f.len() as u32;
        put_box(&mut f, b"mdat", mdat_payload);
        let first = mdat_at + 8;
        let mut stco = vec![0u8; 4];
        stco.extend_from_slice(&2u32.to_be_bytes());
        stco.extend_from_slice(&first.to_be_bytes());
        stco.extend_from_slice(&(first + 4).to_be_bytes());
        let mut co64 = vec![0u8; 4];
        co64.extend_from_slice(&1u32.to_be_bytes());
        co64.extend_from_slice(&(first as u64 + 2).to_be_bytes());
        let mut stbl = Vec::new();
        put_box(&mut stbl, b"stco", &stco);
        put_box(&mut stbl, b"co64", &co64);
        let mut minf = Vec::new();
        put_box(&mut minf, b"stbl", &stbl);
        let mut mdia = Vec::new();
        put_box(&mut mdia, b"minf", &minf);
        let mut trak = Vec::new();
        put_box(&mut trak, b"mdia", &mdia);
        let mut moov = Vec::new();
        put_box(&mut moov, b"mvhd", &[0u8; 100]);
        put_box(&mut moov, b"trak", &trak);
        let old = meta_box(&[Item::text("©too", "Lavf")]).unwrap();
        let mut udta = Vec::new();
        put_box(&mut udta, b"chpl", b"keep");
        udta.extend_from_slice(&old);
        put_box(&mut moov, b"udta", &udta);
        put_box(&mut f, b"moov", &moov);
        f
    }

    fn offsets(data: &[u8]) -> Vec<u64> {
        let mut v = Vec::new();
        fn walk(data: &[u8], from: usize, to: usize, v: &mut Vec<u64>) {
            for b in boxes(data, from, to).unwrap() {
                match &b.kind {
                    b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" => walk(data, b.body, b.end, v),
                    b"stco" => {
                        let n = be32(data, b.body + 4) as usize;
                        for k in 0..n {
                            v.push(be32(data, b.body + 8 + 4 * k) as u64);
                        }
                    }
                    b"co64" => {
                        let n = be32(data, b.body + 4) as usize;
                        for k in 0..n {
                            v.push(be64(data, b.body + 8 + 8 * k));
                        }
                    }
                    _ => {}
                }
            }
        }
        walk(data, 0, data.len(), &mut v);
        v
    }

    #[test]
    fn retag_moves_moov_first_and_fixes_offsets() {
        let payload = b"ABCDEFGHIJ";
        let f = fake(payload);
        let items = vec![
            Item::text("©nam", "Svart katedral"),
            Item::text("©ART", "Åsa Ödlund"),
            Item {
                key: "trkn".into(),
                value: Value::Pair(3, 9),
            },
            Item {
                key: "disk".into(),
                value: Value::Pair(1, 1),
            },
            Item {
                key: "rtng".into(),
                value: Value::Byte(1),
            },
            Item {
                key: "covr".into(),
                value: Value::Image(b"\x89PNG\r\n\x1a\nxx".to_vec()),
            },
            Item::itunes("ISRC", "SEABC2600001"),
        ];
        let out = retag(&f, &items).unwrap();
        let top: Vec<[u8; 4]> = boxes(&out, 0, out.len())
            .unwrap()
            .iter()
            .map(|b| b.kind)
            .collect();
        // ffmpeg's free box (room for the header) stays in front of mdat.
        assert_eq!(top, vec![*b"ftyp", *b"moov", *b"free", *b"mdat"]);
        // Every offset still points at the same payload bytes.
        let before = offsets(&f);
        let after = offsets(&out);
        assert_eq!(before.len(), 3);
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(f[*a as usize], out[*b as usize]);
        }
        assert_eq!(out[after[0] as usize..after[0] as usize + 10], payload[..]);
        let got = read(&out).unwrap();
        assert_eq!(got, items);
        assert_eq!(text(&got, "©ART"), Some("Åsa Ödlund"));
        // The other udta child stays, the old metadata is gone.
        assert!(out.windows(4).any(|w| w == b"chpl"));
        assert!(!out.windows(4).any(|w| w == b"Lavf"));
        // Retagging again is stable.
        let again = retag(&out, &items).unwrap();
        assert_eq!(again, out);
    }

    #[test]
    fn broken_files_are_refused() {
        assert!(retag(b"", &[]).is_err());
        assert!(retag(b"\0\0\0\x10ftypM4A \0\0\0\0", &[]).is_err());
        let mut f = fake(b"x");
        f.truncate(f.len() - 3);
        assert!(retag(&f, &[]).is_err());
        assert!(ilst(&[Item::text("toolong", "x")]).is_err());
        assert!(ilst(&[Item {
            key: "covr".into(),
            value: Value::Image(b"GIF89a".to_vec())
        }])
        .is_err());
    }
}
