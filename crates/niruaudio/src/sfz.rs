//! SFZ text: comments, `#include` and `#define`, the headers and their
//! inheritance (`<control>`, `<global>`, `<master>`, `<group>`,
//! `<region>`), and opcodes whose values may hold spaces. What the
//! opcodes mean is the player's business: NIRUDRUMS reads drum kits,
//! NIRUSAMPLE instruments. Moved here from NIRUDRUMS (0.12).
use std::path::{Path, PathBuf};

/// "c4" = 60, "c#4", "db4", or a number.
pub fn key(v: &str) -> Option<i32> {
    let v = v.trim();
    if let Ok(n) = v.parse::<i32>() {
        return Some(n);
    }
    let b = v.to_ascii_lowercase();
    let mut ch = b.chars();
    let base = match ch.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest: String = ch.collect();
    let (acc, num) = if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix('b').filter(|r| !r.is_empty()) {
        (-1, r)
    } else {
        (0, rest.as_str())
    };
    let oct: i32 = num.parse().ok()?;
    Some((oct + 1) * 12 + base + acc)
}

fn strip_comments(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    loop {
        let line = rest.find("//");
        let block = rest.find("/*");
        match (line, block) {
            (None, None) => {
                out.push_str(rest);
                break;
            }
            (Some(l), b) if b.is_none_or(|b| l < b) => {
                out.push_str(&rest[..l]);
                rest = &rest[l..];
                rest = rest.find('\n').map(|e| &rest[e..]).unwrap_or("");
            }
            (_, Some(b)) => {
                out.push_str(&rest[..b]);
                rest = &rest[b + 2..];
                rest = rest.find("*/").map(|e| &rest[e + 2..]).unwrap_or("");
                out.push(' ');
            }
            _ => break,
        }
    }
    out
}

fn read_text(p: &Path) -> Result<String, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// Expand #include and #define (paths relative to the main file's folder).
fn expand(path: &Path, base: &Path, defs: &mut Vec<(String, String)>, depth: usize) -> String {
    let Ok(t) = read_text(path) else {
        return String::new();
    };
    let t = strip_comments(&t);
    let mut out = String::new();
    for line in t.lines() {
        let l = line.trim();
        if let Some(r) = l.strip_prefix("#define") {
            let mut it = r.split_whitespace();
            if let (Some(k), Some(v)) = (it.next(), it.next()) {
                defs.push((k.to_string(), v.to_string()));
            }
            continue;
        }
        if let Some(r) = l.strip_prefix("#include") {
            let f = r.trim().trim_matches('"');
            if depth < 8 {
                out.push_str(&expand(
                    &base.join(f.replace('\\', "/")),
                    base,
                    defs,
                    depth + 1,
                ));
            }
            out.push('\n');
            continue;
        }
        let mut line = line.to_string();
        if line.contains('$') {
            // Longest names first so $KEY2 is not read as $KEY.
            let mut d = defs.clone();
            d.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
            for (k, v) in &d {
                line = line.replace(k.as_str(), v);
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Opcodes of one header's body: `name=value`, values may hold spaces
/// (sample paths) up to the next opcode.
pub fn opcodes(body: &str) -> Vec<(String, String)> {
    let b = body.as_bytes();
    let mut starts = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            let mut k = i;
            while k > 0 && (b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_') {
                k -= 1;
            }
            if k < i && (k == 0 || b[k - 1].is_ascii_whitespace()) {
                starts.push((k, i));
            }
        }
        i += 1;
    }
    let mut out = Vec::new();
    for (n, &(k, eq)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map(|s| s.0).unwrap_or(b.len());
        let key = body[k..eq].to_ascii_lowercase();
        let val = body[eq + 1..end].trim().to_string();
        out.push((key, val));
    }
    out
}

/// The opcodes in effect for a region (inherited ones first, so the last
/// one of a name wins).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ops {
    pub ops: Vec<(String, String)>,
}

impl Ops {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.ops
            .iter()
            .rev()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.as_str())
    }
    pub fn num(&self, k: &str) -> Option<f32> {
        self.get(k).and_then(|v| v.trim().parse::<f32>().ok())
    }
    pub fn key(&self, k: &str) -> Option<i32> {
        self.get(k).and_then(key)
    }
}

/// An SFZ file read into its regions.
#[derive(Clone, Debug, Default)]
pub struct Sfz {
    /// The folder of the file: sample paths are relative to it.
    pub dir: PathBuf,
    pub control: Ops,
    pub regions: Vec<Ops>,
}

impl Sfz {
    /// `<control> default_path`, with forward slashes.
    pub fn default_path(&self) -> String {
        self.control
            .get("default_path")
            .unwrap_or("")
            .replace('\\', "/")
    }

    /// `<control> note_offset` plus 12 x `octave_offset`.
    pub fn note_offset(&self) -> i32 {
        self.control.num("note_offset").unwrap_or(0.0) as i32
            + 12 * self.control.num("octave_offset").unwrap_or(0.0) as i32
    }

    /// Where a region's `sample` is.
    pub fn sample_path(&self, sample: &str) -> PathBuf {
        self.dir
            .join(self.default_path())
            .join(sample.replace('\\', "/"))
    }
}

/// Read an SFZ file.
pub fn parse(path: &Path) -> Sfz {
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut defs = Vec::new();
    let text = expand(path, &dir, &mut defs, 0);
    let mut control: Vec<(String, String)> = Vec::new();
    let mut global: Vec<(String, String)> = Vec::new();
    let mut master: Vec<(String, String)> = Vec::new();
    let mut group: Vec<(String, String)> = Vec::new();
    let mut regions: Vec<Ops> = Vec::new();
    let mut rest = text.as_str();
    let mut current = String::new();
    loop {
        let (body, next) = match rest.find('<') {
            Some(i) => (&rest[..i], Some(i)),
            None => (rest, None),
        };
        let ops = opcodes(body);
        match current.as_str() {
            "control" => control.extend(ops),
            "global" => global.extend(ops),
            "master" => master.extend(ops),
            "group" => group.extend(ops),
            "region" => {
                let mut all = Vec::new();
                all.extend(global.iter().cloned());
                all.extend(master.iter().cloned());
                all.extend(group.iter().cloned());
                all.extend(ops);
                regions.push(Ops { ops: all });
            }
            _ => {}
        }
        let Some(i) = next else { break };
        let Some(e) = rest[i..].find('>') else { break };
        let h = rest[i + 1..i + e].trim().to_ascii_lowercase();
        match h.as_str() {
            "global" => {
                global.clear();
                master.clear();
                group.clear();
            }
            "master" => {
                master.clear();
                group.clear();
            }
            "group" => group.clear(),
            _ => {}
        }
        current = h;
        rest = &rest[i + e + 1..];
    }
    Sfz {
        dir,
        control: Ops { ops: control },
        regions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sfz_opcodes_with_spaces() {
        let o = opcodes(" sample=Kick Hard 01.wav key=36 lovel=1 hivel=64 ");
        assert_eq!(
            o,
            vec![
                ("sample".to_string(), "Kick Hard 01.wav".to_string()),
                ("key".into(), "36".into()),
                ("lovel".into(), "1".into()),
                ("hivel".into(), "64".into()),
            ]
        );
        assert_eq!(strip_comments("a // b\nc /* d */ e"), "a \nc   e");
    }

    #[test]
    fn keys_headers_includes_and_defines() {
        assert_eq!(key("c4"), Some(60));
        assert_eq!(key("C#2"), Some(37));
        assert_eq!(key("db4"), Some(61));
        assert_eq!(key("b-1"), Some(11));
        assert_eq!(key("64"), Some(64));
        assert_eq!(key("h3"), None);
        let dir = std::env::temp_dir().join(format!("niruaudio-sfz-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("inc.sfz"), "<region> sample=b.wav key=$K2\n").unwrap();
        std::fs::write(
            dir.join("main.sfz"),
            "// a comment\n#define $K 60\n#define $K2 62\n<control> default_path=Samples\\\n\
             <global> volume=-3 /* block\n comment */\n<group> lovel=10 hivel=90\n\
             <region> sample=My Sample A.wav key=$K tune=-5\n#include \"inc.sfz\"\n",
        )
        .unwrap();
        let s = parse(&dir.join("main.sfz"));
        assert_eq!(s.regions.len(), 2);
        let a = &s.regions[0];
        assert_eq!(a.get("sample"), Some("My Sample A.wav"));
        assert_eq!(a.key("key"), Some(60));
        assert_eq!(a.num("volume"), Some(-3.0));
        assert_eq!(a.num("lovel"), Some(10.0));
        assert_eq!(s.regions[1].key("key"), Some(62));
        assert_eq!(s.regions[1].num("hivel"), Some(90.0));
        assert_eq!(
            s.sample_path("My Sample A.wav"),
            dir.join("Samples/My Sample A.wav")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
