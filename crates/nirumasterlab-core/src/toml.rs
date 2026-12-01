//! A small TOML reader and writer for project files: tables (`[album]`),
//! arrays of tables (`[[track]]`), dotted table names, and values that
//! are strings (basic and literal), integers, floats, booleans and
//! arrays of those (on one line or several). Comments with `#`. That is
//! the subset NIRUMASTERLAB writes, and what people write by hand in it.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Num(f64),
    Bool(bool),
    Array(Vec<Value>),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            Value::Bool(b) => Some(*b as u8 as f64),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            Value::Num(n) => Some(*n != 0.0),
            _ => None,
        }
    }
}

/// One table: its name (`album`, `track`), whether it came from `[[..]]`,
/// and its keys in file order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub name: String,
    pub array: bool,
    pub entries: Vec<(String, Value)>,
}

impl Table {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn str(&self, key: &str) -> String {
        self.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }
    pub fn num(&self, key: &str, default: f64) -> f64 {
        self.get(key).and_then(Value::as_f64).unwrap_or(default)
    }
    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(default)
    }
    pub fn nums(&self, key: &str) -> Vec<f64> {
        match self.get(key) {
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_f64).collect(),
            Some(v) => v.as_f64().into_iter().collect(),
            None => Vec::new(),
        }
    }
    pub fn strs(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            Some(Value::Str(s)) => vec![s.clone()],
            _ => Vec::new(),
        }
    }
}

/// A parsed document: the keys before any table are in a table named "".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub tables: Vec<Table>,
}

impl Doc {
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.name == name && !t.array)
    }
    pub fn array(&self, name: &str) -> Vec<&Table> {
        self.tables
            .iter()
            .filter(|t| t.name == name && t.array)
            .collect()
    }
}

fn err(line: usize, msg: &str) -> String {
    format!("line {line}: {msg}")
}

struct Cursor<'a> {
    s: &'a [u8],
    i: usize,
    line: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    /// Spaces, and with `newlines` also line breaks and comments.
    fn skip(&mut self, newlines: bool) {
        while let Some(c) = self.peek() {
            match c {
                b' ' | b'\t' | b'\r' => self.i += 1,
                b'\n' if newlines => {
                    self.i += 1;
                    self.line += 1;
                }
                b'#' if newlines => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        let q = self.peek().unwrap_or(b'"');
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = self
                .peek()
                .ok_or_else(|| err(self.line, "unterminated string"))?;
            self.i += 1;
            if c == q {
                break;
            }
            if c == b'\n' {
                return Err(err(self.line, "line break in a string"));
            }
            if c == b'\\' && q == b'"' {
                let e = self
                    .peek()
                    .ok_or_else(|| err(self.line, "unterminated string"))?;
                self.i += 1;
                match e {
                    b'n' => out.push(b'\n'),
                    b't' => out.push(b'\t'),
                    b'r' => out.push(b'\r'),
                    b'"' => out.push(b'"'),
                    b'\\' => out.push(b'\\'),
                    b'u' | b'U' => {
                        let n = if e == b'u' { 4 } else { 8 };
                        let hex = self
                            .s
                            .get(self.i..self.i + n)
                            .ok_or_else(|| err(self.line, "bad escape"))?;
                        self.i += n;
                        let code = u32::from_str_radix(&String::from_utf8_lossy(hex), 16)
                            .map_err(|_| err(self.line, "bad escape"))?;
                        let ch =
                            char::from_u32(code).ok_or_else(|| err(self.line, "bad escape"))?;
                        let mut b = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                    }
                    _ => return Err(err(self.line, "bad escape")),
                }
            } else {
                out.push(c);
            }
        }
        String::from_utf8(out).map_err(|_| err(self.line, "not UTF-8"))
    }

    fn value(&mut self) -> Result<Value, String> {
        match self.peek() {
            Some(b'"') | Some(b'\'') => Ok(Value::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                loop {
                    self.skip(true);
                    match self.peek() {
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        None => return Err(err(self.line, "unterminated array")),
                        _ => {}
                    }
                    items.push(self.value()?);
                    self.skip(true);
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b']') => {}
                        _ => return Err(err(self.line, "expected , or ]")),
                    }
                }
                Ok(Value::Array(items))
            }
            _ => {
                let start = self.i;
                while let Some(c) = self.peek() {
                    if matches!(c, b',' | b']' | b'\n' | b'#' | b' ' | b'\t' | b'\r') {
                        break;
                    }
                    self.i += 1;
                }
                let word = String::from_utf8_lossy(&self.s[start..self.i]).to_string();
                match word.as_str() {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    w => w
                        .replace('_', "")
                        .parse::<f64>()
                        .map(Value::Num)
                        .map_err(|_| err(self.line, &format!("bad value {w:?}"))),
                }
            }
        }
    }

    fn key(&mut self) -> Result<String, String> {
        if matches!(self.peek(), Some(b'"') | Some(b'\'')) {
            return self.string();
        }
        let start = self.i;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.' {
                self.i += 1;
            } else {
                break;
            }
        }
        if self.i == start {
            return Err(err(self.line, "expected a key"));
        }
        Ok(String::from_utf8_lossy(&self.s[start..self.i]).to_string())
    }
}

pub fn parse(text: &str) -> Result<Doc, String> {
    let mut c = Cursor {
        s: text.as_bytes(),
        i: 0,
        line: 1,
    };
    let mut doc = Doc {
        tables: vec![Table::default()],
    };
    loop {
        c.skip(true);
        let Some(ch) = c.peek() else { break };
        if ch == b'[' {
            c.i += 1;
            let array = c.peek() == Some(b'[');
            if array {
                c.i += 1;
            }
            c.skip(false);
            let name = c.key()?;
            c.skip(false);
            for _ in 0..(1 + array as usize) {
                if c.peek() != Some(b']') {
                    return Err(err(c.line, "expected ]"));
                }
                c.i += 1;
            }
            doc.tables.push(Table {
                name,
                array,
                entries: Vec::new(),
            });
        } else {
            let key = c.key()?;
            c.skip(false);
            if c.peek() != Some(b'=') {
                return Err(err(c.line, "expected ="));
            }
            c.i += 1;
            c.skip(false);
            let v = c.value()?;
            c.skip(false);
            if !matches!(c.peek(), None | Some(b'\n') | Some(b'#')) {
                return Err(err(c.line, "text after a value"));
            }
            if let Some(t) = doc.tables.last_mut() {
                t.entries.retain(|(k, _)| *k != key);
                t.entries.push((key, v));
            }
        }
    }
    Ok(doc)
}

/// A TOML basic string.
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// A number written short and exactly enough (up to 6 decimals).
pub fn num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

pub fn nums(v: &[f64]) -> String {
    let items: Vec<String> = v.iter().map(|x| num(*x)).collect();
    format!("[{}]", items.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_projects_use() {
        let text = r#"
# a comment
format = 1
name = "Night \"Album\" å"

[album]
title = 'Literal \ path'
year = 2026
loud = -14.5
gapless = true
marks = [1.5, 3,
   4.25]  # spread over lines

[[track]]
file = "a.wav"
[[track]]
file = "b.flac"
tags = ["x", "y"]
"#;
        let d = parse(text).unwrap();
        let top = d.table("").unwrap();
        assert_eq!(top.num("format", 0.0), 1.0);
        assert_eq!(top.str("name"), "Night \"Album\" \u{e5}");
        let a = d.table("album").unwrap();
        assert_eq!(a.str("title"), "Literal \\ path");
        assert_eq!(a.num("loud", 0.0), -14.5);
        assert!(a.bool("gapless", false));
        assert_eq!(a.nums("marks"), vec![1.5, 3.0, 4.25]);
        let t = d.array("track");
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].str("file"), "b.flac");
        assert_eq!(t[1].strs("tags"), vec!["x", "y"]);
    }

    #[test]
    fn errors_name_the_line() {
        let e = parse("a = 1\nb = \n").unwrap_err();
        assert!(e.starts_with("line 2"), "{e}");
        assert!(parse("[x\n").is_err());
        assert!(parse("a = \"open\n").is_err());
    }

    #[test]
    fn written_strings_and_numbers_read_back() {
        for s in ["plain", "quote \" and \\ back", "tab\tnew\nline", "\u{1}"] {
            let d = parse(&format!("k = {}\n", quote(s))).unwrap();
            assert_eq!(d.table("").unwrap().str("k"), s);
        }
        for v in [0.0, -14.0, 1.5, -0.123456, 48000.0, 1e-3] {
            let d = parse(&format!("k = {}\n", num(v))).unwrap();
            assert!((d.table("").unwrap().num("k", 9.0) - v).abs() < 1e-6, "{v}");
        }
    }
}
