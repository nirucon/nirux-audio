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
//!
//! A preset may also carry text slots (`Plugin::preset_strings`, such as
//! the sample file of each drum voice) in a `[strings]` section, keyed like
//! the slots:
//!
//! ```toml
//! name = "My Kit"
//! [strings]
//! sample_kick = "~/Music/Drums/Kick.wav"
//! [params]
//! kick_level = -3
//! ```
//!
//! A path there is absolute, starts with `~/` (the home folder) or is
//! relative to the folder of the preset file (`resolve_path`). Older
//! versions read the section as unknown header lines and ignore it.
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
    /// Text slots from the `[strings]` section: (slot key, value as
    /// written in the file).
    pub strings: Vec<(String, String)>,
}

impl Preset {
    /// The value of text slot `key` as written in the file.
    pub fn string(&self, key: &str) -> Option<&str> {
        self.strings
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Text slot `key` as a path to open: `~/` expanded, a relative path
    /// joined to the folder of the preset file (`resolve_path`).
    pub fn string_path(&self, key: &str) -> String {
        match self.string(key) {
            Some(v) => resolve_path(v, self.path.as_deref().and_then(Path::parent)),
            None => String::new(),
        }
    }
}

/// The header prefix of text slots in a parsed text (`string.KEY`): saved
/// state writes them as header lines, presets in a `[strings]` section.
pub const STRING_PREFIX: &str = "string.";

/// The home folder, if known.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// A path as written in a preset, made openable: empty stays empty, `~/`
/// (or `~` alone) is the home folder, an absolute path stays, and anything
/// else is relative to `base` (the folder of the preset file) when given.
pub fn resolve_path(value: &str, base: Option<&Path>) -> String {
    // Not trimmed: a file name may start with a space.
    let v = value;
    if v.trim().is_empty() {
        return String::new();
    }
    if v == "~" || v.starts_with("~/") {
        if let Some(h) = home() {
            let rest = v.trim_start_matches('~').trim_start_matches('/');
            if rest.is_empty() {
                return h.to_string_lossy().into_owned();
            }
            return h.join(rest).to_string_lossy().into_owned();
        }
        return v.to_string();
    }
    let p = Path::new(v);
    if p.is_absolute() {
        return v.to_string();
    }
    match base {
        Some(b) => b.join(p).to_string_lossy().into_owned(),
        None => v.to_string(),
    }
}

/// A path written so it survives a move to another computer with the
/// same layout: inside the home folder it becomes `~/...`, otherwise it is
/// left as it is.
pub fn portable_path(path: &str) -> String {
    if let Some(h) = home() {
        if let Ok(rest) = Path::new(path).strip_prefix(&h) {
            if rest.as_os_str().is_empty() {
                return "~".into();
            }
            return format!("~/{}", rest.to_string_lossy());
        }
    }
    path.to_string()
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

pub(crate) fn unquote(v: &str) -> String {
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
    let mut in_strings = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_params = line == "[params]";
            in_strings = line == "[strings]";
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = unquote(v);
        if in_strings {
            header.fields.push((format!("{STRING_PREFIX}{k}"), v));
        } else if in_params {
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

/// The parameter keys a preset or state text has lines for.
pub fn param_keys(text: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut in_params = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_params = line == "[params]";
            continue;
        }
        if !in_params || line.starts_with('#') {
            continue;
        }
        if let Some((k, _)) = line.split_once('=') {
            keys.push(k.trim().to_string());
        }
    }
    keys
}

/// Write values (and header fields) in the preset format.
pub fn write(params: &[ParamInfo], header: &[(&str, &str)], values: &[f32]) -> String {
    write_full(params, header, &[], values)
}

/// Write values, header fields and text slots (a `[strings]` section,
/// left out when there are none).
pub fn write_full(
    params: &[ParamInfo],
    header: &[(&str, &str)],
    strings: &[(&str, &str)],
    values: &[f32],
) -> String {
    let mut out = String::new();
    for (k, v) in header {
        out.push_str(&format!("{k} = {}\n", quote(v)));
    }
    if !strings.is_empty() {
        out.push_str("\n[strings]\n");
        for (k, v) in strings {
            out.push_str(&format!("{k} = {}\n", quote(v)));
        }
    }
    out.push_str("\n[params]\n");
    for (p, v) in params.iter().zip(values) {
        let v = p.sanitize(*v);
        let text = match p.kind {
            Kind::Choice(o) => quote(o[v as usize]),
            Kind::Toggle => if v >= 0.5 { "1" } else { "0" }.to_string(),
            Kind::Float { .. } => {
                // The shortest text that reads back to exactly this value:
                // a reopened project must sound exactly as it was saved
                // (four decimals changed small values by up to 20 %).
                let s = format!("{v}");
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
    let strings = h
        .fields
        .iter()
        .filter_map(|(k, v)| {
            k.strip_prefix(STRING_PREFIX)
                .map(|k| (k.to_string(), v.clone()))
        })
        .collect();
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
        strings,
    }
}

static USER_ROOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Tests: user presets are kept in `root/<plugin>/` instead of the user's
/// data folder, for the whole process (no environment variable is
/// changed, so tests running beside it are not disturbed). The plugins
/// never call this.
#[doc(hidden)]
pub fn set_user_root(root: Option<PathBuf>) {
    *USER_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = root;
}

/// `$XDG_DATA_HOME/nirux-audio/presets/<plugin>/`.
pub fn user_dir(plugin: &str) -> Option<PathBuf> {
    if let Some(r) = &*USER_ROOT.lock().unwrap_or_else(|e| e.into_inner()) {
        return Some(r.join(plugin));
    }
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

/// The user presets in `dir` and its subfolders (three levels), read
/// fresh from disk on every call, so a file dropped in shows up the next
/// time the menu opens. A preset's category is its `category` field; a
/// preset without one (or with "User") in a subfolder takes the folder's
/// name ("Vintage/Goth" for two levels), at the top it is "User". Hidden
/// files and folders are skipped.
pub fn list_user(params: &[ParamInfo], dir: &Path) -> Vec<Preset> {
    fn walk(params: &[ParamInfo], root: &Path, dir: &Path, depth: usize, out: &mut Vec<Preset>) {
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let hidden = path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if hidden {
                continue;
            }
            if path.is_dir() {
                if depth < 3 {
                    walk(params, root, &path, depth + 1, out);
                }
                continue;
            }
            if path.extension().and_then(|x| x.to_str()) != Some("toml") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let mut p = parse_preset(params, &text, false);
            if p.category == "User" || p.category.trim().is_empty() {
                let folder = path
                    .parent()
                    .and_then(|d| d.strip_prefix(root).ok())
                    .map(|r| r.to_string_lossy().into_owned())
                    .unwrap_or_default();
                p.category = if folder.is_empty() {
                    "User".into()
                } else {
                    folder
                };
            }
            p.path = Some(path);
            out.push(p);
            if out.len() >= 4000 {
                return;
            }
        }
    }
    let mut out = Vec::new();
    walk(params, dir, dir, 0, &mut out);
    out.sort_by_key(|p| (p.category.to_lowercase(), p.name.to_lowercase()));
    // Names are the presets' identity in the menus: a later file with a
    // name already taken is left out.
    let mut seen: Vec<String> = Vec::new();
    out.retain(|p| {
        let k = p.name.to_lowercase();
        if seen.contains(&k) {
            false
        } else {
            seen.push(k);
            true
        }
    });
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
    save_user_full(
        params,
        &UserSave {
            dir,
            name,
            values,
            data,
            tags,
            ..Default::default()
        },
    )
}

/// Everything a saved user preset can hold.
pub struct UserSave<'a> {
    /// The user preset folder.
    pub dir: &'a Path,
    pub name: &'a str,
    pub values: &'a [f32],
    pub data: Option<&'a str>,
    pub tags: &'a [String],
    /// Text slots: (slot key, value). Empty values are left out.
    pub strings: &'a [(&'a str, String)],
    /// The category ("" or "User": User).
    pub category: &'a str,
    /// Write here instead of `dir/<name>.toml` (replacing a preset file
    /// in its own subfolder).
    pub path: Option<&'a Path>,
}

impl Default for UserSave<'_> {
    fn default() -> Self {
        UserSave {
            dir: Path::new(""),
            name: "",
            values: &[],
            data: None,
            tags: &[],
            strings: &[],
            category: "",
            path: None,
        }
    }
}

/// Save a user preset; returns its path. The file is replaced atomically.
pub fn save_user_full(params: &[ParamInfo], s: &UserSave) -> std::io::Result<PathBuf> {
    let path = match s.path {
        Some(p) => p.to_path_buf(),
        None => s.dir.join(format!("{}.toml", file_stem(s.name))),
    };
    let dir = path.parent().unwrap_or(s.dir).to_path_buf();
    fs::create_dir_all(&dir)?;
    let category = if s.category.trim().is_empty() {
        "User"
    } else {
        s.category
    };
    let mut header = vec![("name", s.name), ("category", category)];
    let tag_text = s.tags.join(", ");
    if !tag_text.is_empty() {
        header.push(("tags", &tag_text));
    }
    if let Some(d) = s.data {
        header.push(("data", d));
    }
    let strings: Vec<(&str, &str)> = s
        .strings
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| (*k, v.as_str()))
        .collect();
    let text = write_full(params, &header, &strings, s.values);
    let stem = path
        .file_stem()
        .map(|x| x.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_stem(s.name));
    let tmp = dir.join(format!(".{stem}.tmp"));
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
    #[test]
    fn strings_section_round_trip_and_old_readers() {
        let text = write_full(
            &P,
            &[("name", "Kit"), ("category", "Vintage: Goth")],
            &[
                ("sample_kick", "~/Music/K i c k.wav"),
                ("sample_snare", "sn/Snare.wav"),
            ],
            &[1.0, 2.0, 1.0],
        );
        assert!(text.contains("[strings]\nsample_kick = \"~/Music/K i c k.wav\""));
        let p = parse_preset(&P, &text, false);
        assert_eq!(p.values, vec![1.0, 2.0, 1.0]);
        assert_eq!(p.string("sample_kick"), Some("~/Music/K i c k.wav"));
        assert_eq!(p.string("sample_snare"), Some("sn/Snare.wav"));
        assert_eq!(p.string("sample_gong"), None);
        // Without the section: no strings, and nothing else changes.
        let plain = write(&P, &[("name", "Kit")], &[1.0, 2.0, 1.0]);
        assert_eq!(
            plain,
            write_full(&P, &[("name", "Kit")], &[], &[1.0, 2.0, 1.0])
        );
        assert!(parse_preset(&P, &plain, false).strings.is_empty());
        // A reader before 0.10 saw the section as header lines: the
        // parameters it reads are the same.
        let (_, v) = parse(&P, &text);
        assert_eq!(v, vec![1.0, 2.0, 1.0]);
        // Saved state keeps its `string.` header lines.
        let (h, _) = parse(&P, "string.sample_kick = \"/a.wav\"\n[params]\n");
        assert_eq!(h.get("string.sample_kick"), Some("/a.wav"));
    }

    #[test]
    fn paths_resolve_from_home_and_the_kit_folder() {
        let Some(home) = home() else { return };
        let h = home.to_string_lossy().into_owned();
        assert_eq!(resolve_path("", None), "");
        assert_eq!(
            resolve_path("/abs/k.wav", Some(Path::new("/x"))),
            "/abs/k.wav"
        );
        assert_eq!(
            resolve_path("~/Music/k.wav", None),
            format!("{h}/Music/k.wav")
        );
        assert_eq!(resolve_path("~", None), h);
        assert_eq!(
            resolve_path("k/k.wav", Some(Path::new("/kits/a"))),
            "/kits/a/k/k.wav"
        );
        assert_eq!(
            resolve_path("../s/k.wav", Some(Path::new("/kits/a"))),
            "/kits/a/../s/k.wav"
        );
        assert_eq!(resolve_path("k.wav", None), "k.wav");
        assert_eq!(portable_path(&format!("{h}/Music/k.wav")), "~/Music/k.wav");
        assert_eq!(portable_path("/opt/k.wav"), "/opt/k.wav");
        let p = Preset {
            path: Some(PathBuf::from("/kits/a/My.toml")),
            strings: vec![("s".into(), "k.wav".into()), ("t".into(), "~/x.wav".into())],
            ..parse_preset(&P, "name = \"My\"\n", false)
        };
        assert_eq!(p.string_path("s"), "/kits/a/k.wav");
        assert_eq!(p.string_path("t"), format!("{h}/x.wav"));
        assert_eq!(p.string_path("u"), "");
    }

    #[test]
    fn user_kits_in_subfolders_are_listed_with_categories() {
        let dir = std::env::temp_dir().join(format!("niruaudio-sub-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Vintage Goth/deeper")).unwrap();
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        save_user(&P, &dir, "Top", &[1.0, 0.0, 0.0]).unwrap();
        let kit = write_full(
            &P,
            &[("name", "TR808"), ("category", "Vintage: Goth")],
            &[("sample_kick", "Kick.wav")],
            &[2.0, 0.0, 0.0],
        );
        fs::write(dir.join("Vintage Goth/TR808.toml"), &kit).unwrap();
        fs::write(
            dir.join("Vintage Goth/deeper/Plain.toml"),
            "name = \"Plain\"\n",
        )
        .unwrap();
        fs::write(dir.join(".hidden/Hidden.toml"), "name = \"Hidden\"\n").unwrap();
        // A second file with a name already taken is left out.
        fs::write(dir.join("Vintage Goth/Again.toml"), "name = \"top\"\n").unwrap();
        let list = list_user(&P, &dir);
        let names: Vec<(&str, &str)> = list
            .iter()
            .map(|p| (p.name.as_str(), p.category.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("Top", "User"),
                ("Plain", "Vintage Goth/deeper"),
                ("TR808", "Vintage: Goth")
            ]
        );
        let kit = &list[2];
        assert_eq!(
            kit.string_path("sample_kick"),
            dir.join("Vintage Goth/Kick.wav").to_string_lossy()
        );
        // Saving in place keeps the file where it is, with its strings.
        let strings = [
            ("sample_kick", "~/K.wav".to_string()),
            ("sample_snare", String::new()),
        ];
        let path = save_user_full(
            &P,
            &UserSave {
                dir: &dir,
                name: "TR808",
                values: &[3.0, 0.0, 0.0],
                strings: &strings,
                category: &kit.category,
                path: kit.path.as_deref(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(path, dir.join("Vintage Goth/TR808.toml"));
        let again = list_user(&P, &dir);
        assert_eq!(again[2].values[0], 3.0);
        assert_eq!(again[2].category, "Vintage: Goth");
        assert_eq!(
            again[2].strings,
            vec![("sample_kick".to_string(), "~/K.wav".to_string())]
        );
        assert!(!dir.join("TR808.toml").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
