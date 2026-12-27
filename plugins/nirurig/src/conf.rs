//! The live layer's files (1.4): a small TOML subset for the MIDI
//! mappings, the banks, the set lists and the live state under
//! `~/.config/nirurig/`. Top-level keys, `[section]` and `[[array]]`
//! tables, strings, numbers, booleans and lists of strings or numbers,
//! `#` comments. Written back in the same subset, so a file the user
//! edits by hand stays readable.
use std::fmt::Write as _;
use std::path::PathBuf;

/// A value.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Num(f64),
    Str(String),
    Bool(bool),
    List(Vec<Val>),
}

impl Val {
    pub fn num(&self) -> Option<f64> {
        match self {
            Val::Num(v) => Some(*v),
            Val::Bool(b) => Some(*b as u8 as f64),
            Val::Str(s) => s.trim().parse().ok(),
            Val::List(_) => None,
        }
    }

    pub fn text(&self) -> Option<String> {
        match self {
            Val::Str(s) => Some(s.clone()),
            Val::Num(v) => Some(fmt_num(*v)),
            Val::Bool(b) => Some(if *b { "on" } else { "off" }.into()),
            Val::List(_) => None,
        }
    }

    /// On or off: a boolean, a number (not 0) or a word (on, yes, true).
    pub fn flag(&self) -> Option<bool> {
        match self {
            Val::Bool(b) => Some(*b),
            Val::Num(v) => Some(*v != 0.0),
            Val::Str(s) => match s.trim().to_lowercase().as_str() {
                "on" | "yes" | "true" | "1" => Some(true),
                "off" | "no" | "false" | "0" => Some(false),
                _ => None,
            },
            Val::List(_) => None,
        }
    }

    /// A list's strings (a single string is a list of one).
    pub fn texts(&self) -> Vec<String> {
        match self {
            Val::List(v) => v.iter().filter_map(Val::text).collect(),
            other => other.text().into_iter().collect(),
        }
    }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// A table: its name ("" for the top), whether it is one of an
/// `[[array]]`, and its keys in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub name: String,
    pub array: bool,
    pub keys: Vec<(String, Val)>,
}

impl Table {
    pub fn new(name: &str, array: bool) -> Table {
        Table {
            name: name.into(),
            array,
            keys: Vec::new(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Val> {
        self.keys.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Val::num)
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.get(key).and_then(Val::text)
    }

    pub fn flag(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Val::flag)
    }

    pub fn texts(&self, key: &str) -> Vec<String> {
        self.get(key).map(Val::texts).unwrap_or_default()
    }

    pub fn set(&mut self, key: &str, v: Val) {
        match self.keys.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = v,
            None => self.keys.push((key.into(), v)),
        }
    }

    pub fn set_num(&mut self, key: &str, v: f64) {
        self.set(key, Val::Num(v));
    }

    pub fn set_text(&mut self, key: &str, v: &str) {
        self.set(key, Val::Str(v.into()));
    }

    pub fn set_texts(&mut self, key: &str, v: &[String]) {
        self.set(
            key,
            Val::List(v.iter().map(|s| Val::Str(s.clone())).collect()),
        );
    }
}

/// A parsed file: the top table first, then the others in file order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub tables: Vec<Table>,
}

impl Doc {
    pub fn top(&self) -> &Table {
        static EMPTY: Table = Table {
            name: String::new(),
            array: false,
            keys: Vec::new(),
        };
        self.tables
            .first()
            .filter(|t| t.name.is_empty())
            .unwrap_or(&EMPTY)
    }

    pub fn top_mut(&mut self) -> &mut Table {
        if self.tables.first().is_none_or(|t| !t.name.is_empty()) {
            self.tables.insert(0, Table::default());
        }
        &mut self.tables[0]
    }

    /// The tables of the `[[name]]` array (or the one `[name]`).
    pub fn all(&self, name: &str) -> impl Iterator<Item = &Table> {
        let name = name.to_string();
        self.tables.iter().filter(move |t| t.name == name)
    }

    pub fn push(&mut self, t: Table) {
        if self.tables.is_empty() {
            self.tables.push(Table::default());
        }
        self.tables.push(t);
    }
}

/// Strip a comment that is not inside a string.
fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in line.char_indices() {
        match c {
            '\\' if in_str => esc = !esc,
            '"' if !esc => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => esc = false,
        }
        if c != '\\' {
            esc = false;
        }
    }
    line
}

fn parse_str(s: &str) -> Option<String> {
    let inner = s.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// Split a list's items at commas outside strings.
fn split_items(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut in_str = false;
    let mut esc = false;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '\\' if in_str => {
                esc = !esc;
                continue;
            }
            '"' if !esc => in_str = !in_str,
            ',' if !in_str => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        esc = false;
    }
    out.push(&s[start..]);
    out.into_iter().filter(|t| !t.trim().is_empty()).collect()
}

fn parse_val(s: &str) -> Option<Val> {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return split_items(inner)
            .into_iter()
            .map(parse_val)
            .collect::<Option<Vec<_>>>()
            .map(Val::List);
    }
    if s.starts_with('"') {
        return parse_str(s).map(Val::Str);
    }
    match s {
        "true" => return Some(Val::Bool(true)),
        "false" => return Some(Val::Bool(false)),
        _ => {}
    }
    s.replace('_', "").parse::<f64>().ok().map(Val::Num)
}

/// Parse a file. A line that cannot be read is skipped and named in the
/// second list (so one typo does not lose the whole file).
pub fn parse(text: &str) -> (Doc, Vec<String>) {
    let mut doc = Doc {
        tables: vec![Table::default()],
    };
    let mut bad = Vec::new();
    // A list may run over several lines.
    let mut pending: Option<(usize, String, String)> = None;
    for (n, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if let Some((at, key, mut acc)) = pending.take() {
            acc.push(' ');
            acc.push_str(line);
            if line.ends_with(']') {
                match parse_val(&acc) {
                    Some(v) => doc.tables.last_mut().unwrap().keys.push((key, v)),
                    None => bad.push(format!("line {}: cannot read the list", at + 1)),
                }
            } else {
                pending = Some((at, key, acc));
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            doc.tables.push(Table::new(name.trim(), true));
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            doc.tables.push(Table::new(name.trim(), false));
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            bad.push(format!("line {}: no key = value", n + 1));
            continue;
        };
        let key = k.trim().trim_matches('"').to_string();
        let v = v.trim();
        if v.starts_with('[') && !v.ends_with(']') {
            pending = Some((n, key, v.to_string()));
            continue;
        }
        match parse_val(v) {
            Some(val) => doc.tables.last_mut().unwrap().keys.push((key, val)),
            None => bad.push(format!("line {}: cannot read the value of {key}", n + 1)),
        }
    }
    if let Some((at, _, _)) = pending {
        bad.push(format!("line {}: the list is not closed", at + 1));
    }
    (doc, bad)
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_val(v: &Val) -> String {
    match v {
        Val::Num(x) => fmt_num(*x),
        Val::Str(s) => quote(s),
        Val::Bool(b) => b.to_string(),
        Val::List(items) => {
            let parts: Vec<String> = items.iter().map(write_val).collect();
            format!("[{}]", parts.join(", "))
        }
    }
}

/// Write a file, `head` as its comment lines at the top.
pub fn write(doc: &Doc, head: &str) -> String {
    let mut out = String::new();
    for l in head.lines() {
        let _ = writeln!(out, "# {l}");
    }
    for (i, t) in doc.tables.iter().enumerate() {
        if t.name.is_empty() {
            if !t.keys.is_empty() && !out.is_empty() {
                out.push('\n');
            }
        } else {
            if i > 0 || !out.is_empty() {
                out.push('\n');
            }
            if t.array {
                let _ = writeln!(out, "[[{}]]", t.name);
            } else {
                let _ = writeln!(out, "[{}]", t.name);
            }
        }
        for (k, v) in &t.keys {
            let key = if k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                k.clone()
            } else {
                quote(k)
            };
            let _ = writeln!(out, "{key} = {}", write_val(v));
        }
    }
    out
}

/// `~/.config/nirurig/` (`$XDG_CONFIG_HOME/nirurig`). None in tests that
/// did not set their own (nothing of the user's is read or written).
pub fn dir() -> Option<PathBuf> {
    if let Some(d) = TEST_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(d);
    }
    if cfg!(test) {
        return None;
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nirurig"))
}

static TEST_DIR: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Tests and pictures: read and write the live files in `d` (None: back
/// to the normal place).
pub fn set_dir(d: Option<PathBuf>) {
    *TEST_DIR.lock().unwrap_or_else(|e| e.into_inner()) = d;
}

/// Read `name` in the config dir.
pub fn read(name: &str) -> Option<String> {
    std::fs::read_to_string(dir()?.join(name)).ok()
}

/// Write `name` in the config dir (through a temporary file, so a crash
/// never leaves half a file).
pub fn save(name: &str, text: &str) -> Result<(), String> {
    let d = dir().ok_or("no config folder")?;
    let path = d.join(name);
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// When `name` last changed (None: missing).
pub fn stamp(name: &str) -> Option<std::time::SystemTime> {
    std::fs::metadata(dir()?.join(name)).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_of_tables_lists_and_strings() {
        let text = r#"
# a comment
profile = "fcb1010"   # trailing
size = 10
spill = true
[[bank]]
name = "GIG \"A\""
presets = ["Metal Z", "Fields, Clean",
  "Void"]
[[bank]]
name = "TWO"
presets = []
[stage]
key = "F11"
"#;
        let (doc, bad) = parse(text);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(doc.top().text("profile").as_deref(), Some("fcb1010"));
        assert_eq!(doc.top().num("size"), Some(10.0));
        assert_eq!(doc.top().flag("spill"), Some(true));
        let banks: Vec<&Table> = doc.all("bank").collect();
        assert_eq!(banks.len(), 2);
        assert_eq!(banks[0].text("name").as_deref(), Some("GIG \"A\""));
        assert_eq!(
            banks[0].texts("presets"),
            vec!["Metal Z", "Fields, Clean", "Void"]
        );
        assert!(banks[1].texts("presets").is_empty());
        let out = write(&doc, "head line");
        assert!(out.starts_with("# head line\n"));
        let (again, bad) = parse(&out);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(again, doc, "{out}");
    }

    #[test]
    fn a_bad_line_is_skipped_and_named() {
        let (doc, bad) = parse("a = 1\nthis is wrong\nb = \"x\"\nc = [1, 2\n");
        assert_eq!(doc.top().num("a"), Some(1.0));
        assert_eq!(doc.top().text("b").as_deref(), Some("x"));
        assert_eq!(bad.len(), 2, "{bad:?}");
        assert!(bad[0].contains("line 2"));
    }
}
