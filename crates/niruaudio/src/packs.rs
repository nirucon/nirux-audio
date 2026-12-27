//! Capture packs on disk, shared by the plugins that play them (NIRURIG's
//! preset packs, NIRURACK's outboard units): the data folder, the packs
//! folder and a reader for a pack's `captures.toml`.
//!
//! A pack is a folder in `~/.local/share/nirux-audio/packs/<pack>/`. Its
//! `captures.toml` lists the captures it uses, one `[[capture]]` table
//! each, with plain string or number values:
//!
//! ```toml
//! [[capture]]
//! file = "la2a--la-2a-classic-medium.nam"
//! kind = "nam"
//! title = "Teletronix LA-2A: Classic Medium"
//! creator = "..."
//! license = "t3k"
//! url = "https://www.tone3000.com/tones/..."
//! ```
//!
//! The files themselves are fetched to each machine (`nam/`, `irs/`) and
//! are never part of a release.
use std::path::{Path, PathBuf};

/// `$XDG_DATA_HOME/nirux-audio` (or `~/.local/share/nirux-audio`).
pub fn data_root() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d).join("nirux-audio"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/nirux-audio"))
}

/// `$XDG_CACHE_HOME/nirux-audio` (or `~/.cache/nirux-audio`).
pub fn cache_root() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_CACHE_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d).join("nirux-audio"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/nirux-audio"))
}

/// `$XDG_CONFIG_HOME/nirux-audio` (or `~/.config/nirux-audio`).
pub fn config_root() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d).join("nirux-audio"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/nirux-audio"))
}

/// The packs folder (`<data>/packs`).
pub fn packs_root() -> Option<PathBuf> {
    data_root().map(|d| d.join("packs"))
}

/// One `[[capture]]` table: its keys and values in file order (strings
/// unquoted, numbers as written).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureEntry {
    pub fields: Vec<(String, String)>,
}

impl CaptureEntry {
    /// The value of `key`, "" when missing.
    pub fn get(&self, key: &str) -> &str {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    }
}

/// The `[[capture]]` tables of a `captures.toml` text, in order. Other
/// tables and keys outside a capture are skipped; a `#` after a number is
/// a comment; a string keeps its `\"` and `\\` escapes undone.
pub fn parse_captures(text: &str) -> Vec<CaptureEntry> {
    let mut out = Vec::new();
    let mut cur: Option<CaptureEntry> = None;
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if l.starts_with('[') {
            if let Some(c) = cur.take() {
                out.push(c);
            }
            let name = l.trim_start_matches('[').trim_end_matches(']').trim();
            if l.starts_with("[[") && name == "capture" {
                cur = Some(CaptureEntry::default());
            }
            continue;
        }
        let Some(c) = cur.as_mut() else {
            continue;
        };
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let v = v.trim();
        let value = match v.strip_prefix('"') {
            Some(rest) => {
                let mut s = String::new();
                let mut esc = false;
                for ch in rest.chars() {
                    if esc {
                        s.push(match ch {
                            'n' => '\n',
                            't' => '\t',
                            o => o,
                        });
                        esc = false;
                    } else if ch == '\\' {
                        esc = true;
                    } else if ch == '"' {
                        break;
                    } else {
                        s.push(ch);
                    }
                }
                s
            }
            None => v.split('#').next().unwrap_or("").trim().to_string(),
        };
        c.fields.push((k.trim().to_string(), value));
    }
    if let Some(c) = cur {
        out.push(c);
    }
    out
}

/// A pack folder's `captures.toml`, empty when it has none.
pub fn read_captures(pack_dir: &Path) -> Vec<CaptureEntry> {
    std::fs::read_to_string(pack_dir.join("captures.toml"))
        .map(|t| parse_captures(&t))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_capture_tables() {
        let t = r#"
# a comment
name = "outside"

[[capture]]
file = "a.nam"
kind = "nam"
tone_id = 79572   # the tone
title = "Neve 1073: Line \"+10\""

[other]
file = "not this"

[[capture]]
file = "b.nam"
category = "tape"
"#;
        let c = parse_captures(t);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].get("file"), "a.nam");
        assert_eq!(c[0].get("tone_id"), "79572");
        assert_eq!(c[0].get("title"), "Neve 1073: Line \"+10\"");
        assert_eq!(c[0].get("missing"), "");
        assert_eq!(c[1].get("category"), "tape");
        assert_eq!(c[1].get("file"), "b.nam");
    }
}
