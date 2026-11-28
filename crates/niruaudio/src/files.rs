//! File libraries for plugins that load files (NAM models, impulse
//! responses): `~/.local/share/nirux-audio/<library>/`, importing single
//! files or whole zip archives (as downloaded from tone3000.com).
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// `$XDG_DATA_HOME/nirux-audio/<library>`.
pub fn library_dir(library: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("nirux-audio").join(library))
}

fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Every file with one of `exts` under `dir` (three levels deep), sorted.
pub fn list(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    fn walk(dir: &Path, exts: &[&str], depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 3 {
                    walk(&p, exts, depth + 1, out);
                }
            } else if has_ext(&p, exts) {
                out.push(p);
            }
            if out.len() > 5000 {
                return;
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, exts, 0, &mut out);
    out.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    out
}

/// A name safe as one path component.
fn clean(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_start_matches('.').to_string();
    if s.is_empty() {
        "import".into()
    } else {
        s
    }
}

/// Import a file (copied into the library) or a zip archive (its matching
/// files go to a folder named after the archive). Returns the imported
/// files, in archive order.
pub fn import(src: &Path, library: &Path, exts: &[&str]) -> io::Result<Vec<PathBuf>> {
    fs::create_dir_all(library)?;
    let is_zip = src
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if !is_zip {
        if !has_ext(src, exts) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a supported file",
            ));
        }
        let name = clean(&src.file_name().unwrap_or_default().to_string_lossy());
        let dst = library.join(name);
        if src != dst {
            fs::copy(src, &dst)?;
        }
        return Ok(vec![dst]);
    }
    let stem = clean(&src.file_stem().unwrap_or_default().to_string_lossy());
    let folder = library.join(stem);
    let data = fs::read(src)?;
    let mut out = Vec::new();
    for entry in zip_entries(&data)? {
        let rel = Path::new(&entry.name);
        if !has_ext(rel, exts) || entry.name.ends_with('/') {
            continue;
        }
        // Only plain relative paths: no "..", no absolute paths.
        let parts: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(clean(&s.to_string_lossy())),
                _ => None,
            })
            .collect();
        if parts.is_empty() || rel.components().any(|c| matches!(c, Component::ParentDir)) {
            continue;
        }
        // macOS archives carry "__MACOSX/._name" resource forks.
        if parts.iter().any(|p| p == "__MACOSX" || p.starts_with("._")) {
            continue;
        }
        let bytes = entry.read(&data)?;
        let mut dst = folder.clone();
        for p in &parts {
            dst.push(p);
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dst, bytes)?;
        out.push(dst);
    }
    if out.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the zip holds no supported files",
        ));
    }
    Ok(out)
}

struct ZipEntry {
    name: String,
    method: u16,
    compressed: usize,
    size: usize,
    local_offset: usize,
}

fn u16_at(d: &[u8], i: usize) -> io::Result<u16> {
    d.get(i..i + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| bad("truncated zip"))
}

fn u32_at(d: &[u8], i: usize) -> io::Result<u32> {
    d.get(i..i + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| bad("truncated zip"))
}

fn bad(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.to_string())
}

/// The central directory of a zip archive (no ZIP64, which model packs do not need).
fn zip_entries(d: &[u8]) -> io::Result<Vec<ZipEntry>> {
    // The end-of-central-directory record is in the last 64 KiB + 22 bytes.
    let start = d.len().saturating_sub(65557);
    let eocd = (start..d.len().saturating_sub(21))
        .rev()
        .find(|&i| d[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or_else(|| bad("not a zip archive"))?;
    let count = u16_at(d, eocd + 10)? as usize;
    let mut p = u32_at(d, eocd + 16)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(d, p)? != 0x0201_4b50 {
            return Err(bad("broken zip directory"));
        }
        let method = u16_at(d, p + 10)?;
        let compressed = u32_at(d, p + 20)? as usize;
        let size = u32_at(d, p + 24)? as usize;
        let name_len = u16_at(d, p + 28)? as usize;
        let extra_len = u16_at(d, p + 30)? as usize;
        let comment_len = u16_at(d, p + 32)? as usize;
        let local_offset = u32_at(d, p + 42)? as usize;
        let name = d
            .get(p + 46..p + 46 + name_len)
            .ok_or_else(|| bad("truncated zip"))?;
        out.push(ZipEntry {
            name: String::from_utf8_lossy(name).replace('\\', "/"),
            method,
            compressed,
            size,
            local_offset,
        });
        p += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

impl ZipEntry {
    fn read(&self, d: &[u8]) -> io::Result<Vec<u8>> {
        let h = self.local_offset;
        if u32_at(d, h)? != 0x0403_4b50 {
            return Err(bad("broken zip entry"));
        }
        let name_len = u16_at(d, h + 26)? as usize;
        let extra_len = u16_at(d, h + 28)? as usize;
        let at = h + 30 + name_len + extra_len;
        let raw = d
            .get(at..at + self.compressed)
            .ok_or_else(|| bad("truncated zip entry"))?;
        if self.size > 512 << 20 {
            return Err(bad("a file in the zip is too large"));
        }
        match self.method {
            0 => Ok(raw.to_vec()),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, self.size.max(1))
                .map_err(|_| bad("could not unpack a file in the zip")),
            _ => Err(bad("unsupported zip compression")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zip made by hand: one stored file and one deflated file.
    fn make_zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflate) in files {
            let body = if *deflate {
                miniz_oxide::deflate::compress_to_vec(data, 6)
            } else {
                data.to_vec()
            };
            let offset = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0]);
            out.extend_from_slice(&(if *deflate { 8u16 } else { 0 }).to_le_bytes());
            out.extend_from_slice(&[0; 8]); // time, date, crc
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&body);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
            central.extend_from_slice(&(if *deflate { 8u16 } else { 0 }).to_le_bytes());
            central.extend_from_slice(&[0; 8]);
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&[0; 2]);
        out
    }

    #[test]
    fn imports_files_and_zips_safely() {
        let tmp = std::env::temp_dir().join(format!("niruaudio-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let lib = tmp.join("lib");
        let big = vec![b'x'; 5000];
        let zip = make_zip(&[
            ("Amp Pack/Clean.nam", b"{\"a\":1}", false),
            ("Amp Pack/Crunch.nam", &big, true),
            ("../evil.nam", b"no", false),
            ("__MACOSX/._Clean.nam", b"no", false),
            ("readme.txt", b"hi", false),
        ]);
        let zp = tmp.join("My Pack.zip");
        fs::write(&zp, zip).unwrap();
        let got = import(&zp, &lib, &["nam"]).unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(fs::read(&got[1]).unwrap(), big);
        assert!(got[0].starts_with(lib.join("My Pack")));
        assert!(!tmp.join("evil.nam").exists());
        let single = tmp.join("Cab.wav");
        fs::write(&single, b"RIFF").unwrap();
        let got = import(&single, &lib, &["wav"]).unwrap();
        assert_eq!(got, vec![lib.join("Cab.wav")]);
        assert_eq!(list(&lib, &["nam"]).len(), 2);
        fs::remove_dir_all(&tmp).unwrap();
    }
}
