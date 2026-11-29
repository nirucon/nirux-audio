//! Presets and saved state, in one small, readable text format (a subset
//! of TOML), so a preset file can be read and edited by hand:
//!
//! ```toml
//! # Warm and close: a vocal that sits in front.
//! name = "Vocal Warmth"
//! category = "Vocals"
//! tags = "vocal, warm"
//! [params]
//! drive = 35
//! speed = "15 ips"
//! ```
//!
//! Values are read by key: a key the plugin no longer has is ignored and a
//! key that is missing keeps its default, so presets and projects survive
//! new versions. Choices are written by name.
//!
//! The first `#` line is the preset's description, which the preset
//! browser searches. `tags` is optional: without it the browser derives
//! tags from the category, the name and the description
//! (`crate::browser::derive_tags`).
use crate::param::{find, Kind, ParamInfo};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub category: String,
    pub values: Vec<f32>,
    pub factory: bool,
    pub path: Option<PathBuf>,
    /// Saved data words as hex (`Plugin::data_len`), e.g. drum patterns.
    pub data: Option<String>,
    /// Lower-case tags: the `tags` field, or derived when it is absent.
    pub tags: Vec<String>,
    /// Whether `tags` came from the file.
    pub tags_given: bool,
    /// The first `#` comment line, without the `#`.
    pub comment: String,
}

/// Header fields that are not parameters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    pub fields: Vec<(String, String)>,
}

impl Header {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if let Some(inner) = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::new();
        let mut esc = false;
        for c in inner.chars() {
            if esc {
                out.push(match c {
                    'n' => '\n',
                    't' => '\t',
                    other => other,
                });
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else {
                out.push(c);
            }
        }
        out
    } else {
        v.to_string()
    }
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Parse a preset or state text. Unknown lines are skipped.
pub fn parse(params: &[ParamInfo], text: &str) -> (Header, Vec<f32>) {
    let mut values: Vec<f32> = params.iter().map(|p| p.default).collect();
    let mut header = Header::default();
    let mut in_params = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_params = line == "[params]";
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = unquote(v);
        if in_params {
            if let Some(i) = find(params, k) {
                if let Some(x) = params[i].parse(&v) {
                    values[i] = x;
                }
            }
        } else {
            header.fields.push((k.to_string(), v));
        }
    }
    (header, values)
}

/// Write values (and header fields) in the preset format.
pub fn write(params: &[ParamInfo], header: &[(&str, &str)], values: &[f32]) -> String {
    let mut out = String::new();
    for (k, v) in header {
        out.push_str(&format!("{k} = {}\n", quote(v)));
    }
    out.push_str("\n[params]\n");
    for (p, v) in params.iter().zip(values) {
        let v = p.sanitize(*v);
        let text = match p.kind {
            Kind::Choice(o) => quote(o[v as usize]),
            Kind::Toggle => if v >= 0.5 { "1" } else { "0" }.to_string(),
            Kind::Float { .. } => {
                let s = format!("{v:.4}");
                let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
                if s == "-0" {
                    "0".into()
                } else {
                    s
                }
            }
        };
        out.push_str(&format!("{} = {text}\n", p.key));
    }
    out
}

/// The first `#` comment line of a preset text (before `[params]`).
pub fn comment(text: &str) -> String {
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            break;
        }
        if let Some(c) = line.strip_prefix('#') {
            let c = c.trim();
            if !c.is_empty() {
                return c.to_string();
            }
        }
    }
    String::new()
}

pub fn parse_preset(params: &[ParamInfo], text: &str, factory: bool) -> Preset {
    let (h, values) = parse(params, text);
    let name = h.get("name").unwrap_or("Untitled").to_string();
    let category = h.get("category").unwrap_or("User").to_string();
    let comment = comment(text);
    let given = h
        .get("tags")
        .map(crate::browser::parse_tags)
        .filter(|t| !t.is_empty());
    let tags_given = given.is_some();
    let tags = given.unwrap_or_else(|| crate::browser::derive_tags(&category, &name, &comment));
    Preset {
        name,
        category,
        values,
        factory,
        path: None,
        data: h.get("data").map(str::to_string),
        tags,
        tags_given,
        comment,
    }
}

/// `$XDG_DATA_HOME/nirux-audio/presets/<plugin>/`.
pub fn user_dir(plugin: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("nirux-audio/presets").join(plugin))
}

/// A file name from a preset name: letters, digits, space, `-` and `_`.
pub fn file_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() {
        "Untitled".into()
    } else {
        s
    }
}

pub fn list_user(params: &[ParamInfo], dir: &Path) -> Vec<Preset> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("toml") {
            continue;
        }
        if let Ok(text) = fs::read_to_string(&path) {
            let mut p = parse_preset(params, &text, false);
            if p.category == "User" || p.category.is_empty() {
                p.category = "User".into();
            }
            p.path = Some(path);
            out.push(p);
        }
    }
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

/// Save a user preset; returns its path. An existing file of the same
/// name is replaced (atomically).
pub fn save_user(
    params: &[ParamInfo],
    dir: &Path,
    name: &str,
    values: &[f32],
) -> std::io::Result<PathBuf> {
    save_user_with_data(params, dir, name, values, None)
}

/// Save a user preset that also carries data words (hex).
pub fn save_user_with_data(
    params: &[ParamInfo],
    dir: &Path,
    name: &str,
    values: &[f32],
    data: Option<&str>,
) -> std::io::Result<PathBuf> {
    save_user_tagged(params, dir, name, values, data, &[])
}

/// Save a user preset with data words and tags (the editor passes the tags
/// of the preset it was made from, so it shows up when browsing by tag).
pub fn save_user_tagged(
    params: &[ParamInfo],
    dir: &Path,
    name: &str,
    values: &[f32],
    data: Option<&str>,
    tags: &[String],
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.toml", file_stem(name)));
    let mut header = vec![("name", name), ("category", "User")];
    let tag_text = tags.join(", ");
    if !tag_text.is_empty() {
        header.push(("tags", &tag_text));
    }
    if let Some(d) = data {
        header.push(("data", d));
    }
    let text = write(params, &header, values);
    let tmp = dir.join(format!(".{}.tmp", file_stem(name)));
    fs::write(&tmp, text)?;
    fs::rename(&tmp, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::Unit;
    static P: [ParamInfo; 3] = [
        ParamInfo::float("drive", "Drive", "Drive", 0.0, 100.0, 30.0, Unit::Percent),
        ParamInfo::choice(
            "speed",
            "Speed",
            "Speed",
            &["7.5 ips", "15 ips", "30 ips"],
            1,
        ),
        ParamInfo::toggle("auto", "Auto gain", "Auto", true),
    ];

    #[test]
    fn round_trip_and_tolerance() {
        let text = write(
            &P,
            &[("name", "Say \"hi\""), ("category", "Vocals")],
            &[42.5, 2.0, 0.0],
        );
        let p = parse_preset(&P, &text, true);
        assert_eq!(p.name, "Say \"hi\"");
        assert_eq!(p.category, "Vocals");
        assert_eq!(p.values, vec![42.5, 2.0, 0.0]);
        // Unknown keys are ignored, missing keys keep defaults.
        let (_, v) = parse(&P, "[params]\nold = 3\nspeed = \"7.5 ips\"\n");
        assert_eq!(v, vec![30.0, 0.0, 1.0]);
    }

    #[test]
    fn user_presets_on_disk() {
        let dir =
            std::env::temp_dir().join(format!("niruaudio-preset-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        save_user(&P, &dir, "My/Vox", &[10.0, 0.0, 1.0]).unwrap();
        let list = list_user(&P, &dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "My/Vox");
        assert!(list[0].path.as_ref().unwrap().ends_with("My_Vox.toml"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tags_field_and_old_presets() {
        // An old preset without tags still loads, with derived tags.
        let old = "# A slow doom bass for the low end.\nname = \"Tar\"\ncategory = \"Bass\"\n\n[params]\ndrive = 50\n";
        let p = parse_preset(&P, old, true);
        assert_eq!(p.name, "Tar");
        assert_eq!(p.values, vec![50.0, 1.0, 1.0]);
        assert_eq!(p.comment, "A slow doom bass for the low end.");
        assert!(!p.tags_given);
        assert_eq!(p.tags, vec!["bass", "doom"]);
        // A given field wins over derived tags.
        let new = "name = \"Tar\"\ncategory = \"Bass\"\ntags = \"Sweep, ritual\"\n[params]\n";
        let p = parse_preset(&P, new, true);
        assert!(p.tags_given);
        assert_eq!(p.tags, vec!["sweep", "ritual"]);
        // An empty field counts as none.
        let p = parse_preset(&P, "name = \"Bell\"\ntags = \"\"\n", true);
        assert_eq!(p.tags, vec!["bell"]);
        // A comment after [params] is not the description.
        assert_eq!(comment("name = \"x\"\n[params]\n# not this\n"), "");
        // A saved state (no tags, a preset key) still parses as before.
        let (h, _) = parse(&P, "preset = \"Tar\"\n[params]\ndrive = 2\n");
        assert_eq!(h.get("preset"), Some("Tar"));
        // User presets keep tags.
        let dir = std::env::temp_dir().join(format!("niruaudio-tag-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let tags = ["doom".to_string(), "pad".to_string()];
        save_user_tagged(&P, &dir, "Mine", &[1.0, 0.0, 0.0], None, &tags).unwrap();
        let list = list_user(&P, &dir);
        assert_eq!(list[0].tags, vec!["doom", "pad"]);
        assert!(list[0].tags_given);
        assert_eq!(list[0].category, "User");
        fs::remove_dir_all(&dir).unwrap();
    }
}
