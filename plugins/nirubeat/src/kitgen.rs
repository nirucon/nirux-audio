//! `nirux-audio kits`: NIRUBEAT kits and NIRUDRUMS SFZ files from a
//! collection of drum machine samples.
//!
//! The collection is `ROOT/<Group>/<Machine>/...` (a machine folder may
//! hold its WAV files, sets or kit folders). Each machine becomes one
//! NIRUBEAT kit, or one per set when its subfolders are kits of their own
//! (`split`), in the category "Vintage: <Group>". The kit files go to
//! NIRUBEAT's user preset folder under `Vintage <Group>/`, the SFZ files to
//! NIRUDRUMS' kit folder under the same name. Kits are user data made on
//! each computer from its own files; nothing is copied.
//!
//! A file the command wrote carries a marker and a hash of its text. A run
//! replaces only files whose hash still matches (nobody changed them); a
//! kit the owner edited, or saved again from NIRUBEAT (which drops the
//! marker), is kept unless `--force` is given.
use crate::kitmap::{self, Cand, Features, Kit};
use crate::params::*;
use niruaudio::preset;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// The marker of files this command writes.
pub const GENERATOR: &str = "nirux-audio kits 1";

/// FNV-1a, 64 bit: the hash of a generated file's text.
pub fn fnv(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// The text without its hash line (`hash = "..."` or `// hash: ...`).
fn without_hash(text: &str) -> String {
    text.lines()
        .filter(|l| !l.starts_with("hash = ") && !l.starts_with("// hash: "))
        .map(|l| format!("{l}\n"))
        .collect()
}

/// The hash a file says it has.
fn stated_hash(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        l.strip_prefix("hash = ")
            .map(|h| h.trim().trim_matches('"').to_string())
            .or_else(|| l.strip_prefix("// hash: ").map(|h| h.trim().to_string()))
    })
}

/// Whether a file is ours and unchanged since we wrote it.
pub fn untouched(text: &str) -> bool {
    text.contains(GENERATOR) && stated_hash(text).is_some_and(|h| h == fnv(&without_hash(text)))
}

/// Put the hash line in after the line that starts with `after`.
fn with_hash(text: &str, after: &str, line: impl Fn(&str) -> String) -> String {
    let h = fnv(text);
    let mut out = String::new();
    let mut done = false;
    for l in text.lines() {
        out.push_str(l);
        out.push('\n');
        if !done && l.starts_with(after) {
            out.push_str(&line(&h));
            out.push('\n');
            done = true;
        }
    }
    out
}

/// One kit to make: its name, the files, the folder the files share.
#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub name: String,
    pub files: Vec<PathBuf>,
    pub folder: PathBuf,
    pub warnings: Vec<String>,
}

/// A machine folder in a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    pub group: String,
    pub name: String,
    pub dir: PathBuf,
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn visible_dirs(d: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(d)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .filter(|p| {
                    let n = name_of(p);
                    !n.starts_with('.') && !n.starts_with('_')
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|a| kitmap::natural_key(&name_of(a)));
    v
}

/// The machines under `root`: `root/<Group>/<Machine>`. A folder directly
/// under the root that holds WAV files itself is a machine in the group
/// "" (the category is then just "Vintage"). Folders starting with `_` or
/// `.` (such as `_zip`) are skipped.
pub fn machines(root: &Path) -> Vec<Machine> {
    let mut out = Vec::new();
    for g in visible_dirs(root) {
        if !kitmap::wav_files(&g, 0).is_empty() {
            out.push(Machine {
                group: String::new(),
                name: name_of(&g),
                dir: g,
            });
            continue;
        }
        for m in visible_dirs(&g) {
            if !kitmap::wav_files(&m, 2).is_empty() {
                out.push(Machine {
                    group: name_of(&g),
                    name: name_of(&m),
                    dir: m,
                });
            }
        }
    }
    out
}

/// A subfolder's name for a kit: words of the machine's name left out
/// ("Simmons_sds5_kits" in "Simmons SDS5" is "Kits").
pub fn set_label(machine: &str, sub: &str) -> String {
    let skip: Vec<String> = machine
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let words: Vec<String> = sub
        .split(['_', ' '])
        .filter(|w| !w.is_empty())
        .filter(|w| w.chars().all(|c| c.is_ascii_digit()) || !skip.contains(&w.to_lowercase()))
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        sub.to_string()
    } else {
        words.join(" ")
    }
}

/// How many voices the named files of `files` fill (a subfolder that
/// fills three or more is a kit of its own).
fn named_voices(files: &[PathBuf], feat: &mut dyn FnMut(&Path) -> Option<Features>) -> usize {
    let c: Vec<Cand> = kitmap::candidates(files, feat)
        .into_iter()
        .filter(|c| !c.by_sound)
        .collect();
    kitmap::assign(&c).iter().filter(|p| p.is_some()).count()
}

/// The kits of a machine: one, or one per set or kit folder. The files
/// directly in the machine folder are a kit, with the subfolders that are
/// not kits of their own added to it (more choices for empty voices);
/// each subfolder that is a kit of its own is another kit.
pub fn split(m: &Machine, feat: &mut dyn FnMut(&Path) -> Option<Features>) -> Vec<Set> {
    let root_files = kitmap::wav_files(&m.dir, 0);
    let subs: Vec<(PathBuf, Vec<PathBuf>)> = visible_dirs(&m.dir)
        .into_iter()
        .map(|d| {
            let f = kitmap::wav_files(&d, 2);
            (d, f)
        })
        .filter(|(_, f)| !f.is_empty())
        .collect();
    if subs.is_empty() {
        return vec![Set {
            name: m.name.clone(),
            files: root_files,
            folder: m.dir.clone(),
            warnings: Vec::new(),
        }];
    }
    let (kits, rest): (Vec<_>, Vec<_>) = subs
        .into_iter()
        .partition(|(_, f)| named_voices(f, feat) >= 3);
    let mut out = Vec::new();
    if !root_files.is_empty() || kits.is_empty() {
        let mut files = root_files;
        for (_, f) in &rest {
            files.extend(f.iter().cloned());
        }
        if files.is_empty() {
            for (_, f) in &kits {
                files.extend(f.iter().cloned());
            }
        }
        out.push(Set {
            name: m.name.clone(),
            files,
            folder: m.dir.clone(),
            warnings: Vec::new(),
        });
    }
    let left_out = if out.is_empty() { rest.len() } else { 0 };
    let single = out.is_empty() && kits.len() == 1;
    for (d, files) in kits {
        let rel = d
            .strip_prefix(&m.dir)
            .unwrap_or(&d)
            .to_string_lossy()
            .into_owned();
        let name = if single {
            m.name.clone()
        } else {
            format!("{} {}", m.name, set_label(&m.name, &rel))
        };
        out.push(Set {
            name,
            files,
            folder: d,
            warnings: Vec::new(),
        });
    }
    if left_out > 0 {
        if let Some(first) = out.first_mut() {
            first
                .warnings
                .push(format!("{left_out} folders that are no kit left out"));
        }
    }
    out
}

/// A path relative to `base` when both are absolute (`..` where needed).
pub fn relative(path: &Path, base: &Path) -> PathBuf {
    let p: Vec<Component> = path.components().collect();
    let b: Vec<Component> = base.components().collect();
    let common = p.iter().zip(b.iter()).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return path.to_path_buf();
    }
    let mut out = PathBuf::new();
    for _ in common..b.len() {
        out.push("..");
    }
    for c in &p[common..] {
        out.push(c.as_os_str());
    }
    out
}

/// The category of a group's kits.
pub fn category(group: &str) -> String {
    if group.is_empty() {
        "Vintage".into()
    } else {
        format!("Vintage: {group}")
    }
}

/// The folder of a group's kits (under the preset or kit folder).
pub fn folder(group: &str) -> String {
    let g: String = group
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if g.trim().is_empty() {
        "Vintage".into()
    } else {
        format!("Vintage {}", g.trim())
    }
}

/// Tags for a group ("Goth and Coldwave": goth, coldwave).
pub fn tags(group: &str) -> Vec<String> {
    let mut t = vec!["vintage".to_string(), "sampled".to_string()];
    for w in group.split(|c: char| !c.is_alphanumeric()) {
        let w = w.to_lowercase();
        if w.len() > 2 && w != "and" && !t.contains(&w) {
            t.push(w);
        }
    }
    t
}

/// The text of a NIRUBEAT kit file for `kit` (paths written with `~/`
/// inside the home folder).
pub fn kit_text(name: &str, cat: &str, group: &str, source: &Path, kit: &Kit) -> String {
    let src = preset::portable_path(&source.to_string_lossy());
    let samples: Vec<(&str, String)> = kit
        .picks
        .iter()
        .enumerate()
        .filter_map(|(v, p)| {
            p.as_ref().map(|p| {
                (
                    crate::samples::STRINGS[v],
                    preset::portable_path(&p.path.to_string_lossy()),
                )
            })
        })
        .collect();
    let refs: Vec<(&str, &str)> = samples.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let tag_text = tags(group).join(", ");
    let header = [
        ("name", name),
        ("category", cat),
        ("tags", tag_text.as_str()),
        ("generator", GENERATOR),
        ("source", src.as_str()),
    ];
    let mut body = format!(
        "# {name}: {} of 12 voices from samples ({}). Made by nirux-audio kits; NIRUBEAT keeps it when you edit it.\n",
        kit.mapped(),
        if group.is_empty() { "vintage" } else { group }
    );
    body.push_str(&preset::write_full(&PARAMS, &header, &refs, &kit.values()));
    with_hash(&body, "generator = ", |h| format!("hash = \"{h}\""))
}

/// The text of an SFZ file for NIRUDRUMS: the kit's sounds on General
/// MIDI keys, the samples relative to the SFZ file's folder.
pub fn sfz_text(
    name: &str,
    sfz_dir: &Path,
    folder: &Path,
    cands: &[Cand],
    kit: &Kit,
) -> (Option<String>, usize) {
    // Names the SFZ format cannot hold: a value ends at the next
    // `key=`, `<` starts a header, `$` a define, `//` a comment, and
    // spaces around a value are dropped.
    let rel = |c: &Cand| {
        c.path
            .strip_prefix(folder)
            .unwrap_or(&c.path)
            .to_string_lossy()
            .into_owned()
    };
    let fits = |r: &str| {
        !(r.contains('=') || r.contains('<') || r.contains('$') || r.contains("//"))
            && r.split('/').all(|part| part == part.trim())
    };
    let usable: Vec<Cand> = cands.iter().filter(|c| fits(&rel(c))).cloned().collect();
    let skipped = cands.len() - usable.len();
    let map = kitmap::gm_map(&usable, kit);
    if map.is_empty() {
        return (None, skipped);
    }
    let base = relative(folder, sfz_dir);
    let mut t = String::new();
    t.push_str(&format!(
        "// {name} for NIRUDRUMS (General MIDI drum keys)\n"
    ));
    t.push_str(&format!("// generator: {GENERATOR}\n"));
    t.push_str(&format!(
        "// Samples: {}\n",
        preset::portable_path(&folder.to_string_lossy())
    ));
    t.push_str("<control>\n");
    let mut dp = base.to_string_lossy().into_owned();
    if !dp.ends_with('/') {
        dp.push('/');
    }
    t.push_str(&format!("default_path={dp}\n\n"));
    for (key, label, ix) in &map {
        for (n, i) in ix.iter().enumerate() {
            let c = &usable[*i];
            let vol = (-6.0 - c.feat.peak_db).min(6.0);
            t.push_str("<region>\n");
            t.push_str(&format!("sample={}\n", rel(c)));
            t.push_str(&format!("key={key}\n"));
            t.push_str(&format!("group_label={label}\n"));
            t.push_str(&format!("volume={vol:.1}\n"));
            if ix.len() > 1 {
                // Several sounds of one kind on a key: in turn.
                t.push_str(&format!(
                    "seq_length={}\nseq_position={}\n",
                    ix.len(),
                    n + 1
                ));
            }
            match key {
                46 => t.push_str("group=1\noff_by=2\n"),
                42 | 44 => t.push_str("group=2\n"),
                _ => {}
            }
            t.push('\n');
        }
    }
    (
        Some(with_hash(&t, "// generator: ", |h| format!("// hash: {h}"))),
        skipped,
    )
}

/// What happened to one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    New,
    Updated,
    Unchanged,
    /// The owner changed it; kept.
    Kept,
    /// Dry run: it would be written.
    Would,
    Failed,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Outcome::New => "new",
            Outcome::Updated => "updated",
            Outcome::Unchanged => "unchanged",
            Outcome::Kept => "kept (edited)",
            Outcome::Would => "would write",
            Outcome::Failed => "failed",
        }
    }
}

/// Write `text` to `path` unless the file there was edited (or `force`).
pub fn put(path: &Path, text: &str, force: bool, dry: bool) -> Outcome {
    let old = std::fs::read_to_string(path).ok();
    if let Some(o) = &old {
        if o == text {
            return Outcome::Unchanged;
        }
        if !force && !untouched(o) {
            return Outcome::Kept;
        }
    }
    if dry {
        return Outcome::Would;
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    if std::fs::create_dir_all(dir).is_err() {
        return Outcome::Failed;
    }
    let tmp = dir.join(format!(".{}.tmp", name_of(path)));
    if std::fs::write(&tmp, text).is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return Outcome::Failed;
    }
    if old.is_some() {
        Outcome::Updated
    } else {
        Outcome::New
    }
}

/// One line of the summary.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kit: String,
    pub group: String,
    pub mapped: usize,
    pub guessed: usize,
    pub files: usize,
    pub kit_file: Outcome,
    pub sfz: Option<Outcome>,
    pub warnings: Vec<String>,
    /// The voice and the sample file name, for the report.
    pub voices: Vec<(usize, String)>,
    /// Every file with its role and measures (`--explain`).
    pub explain: Vec<String>,
    /// The first kit of its set (the others share its files).
    pub first: bool,
}

/// Options of a run.
pub struct Options {
    pub root: PathBuf,
    /// NIRUBEAT's user preset folder.
    pub presets: PathBuf,
    /// NIRUDRUMS' kit folder.
    pub drumkits: PathBuf,
    pub force: bool,
    pub dry: bool,
    pub sfz: bool,
}

/// Make every kit under the root. `progress` hears each kit's name first.
pub fn run(o: &Options, progress: &mut dyn FnMut(&str)) -> Vec<Row> {
    let mut cache: HashMap<PathBuf, Option<Features>> = HashMap::new();
    let mut feat = |p: &Path| -> Option<Features> {
        if let Some(f) = cache.get(p) {
            return *f;
        }
        let f = kitmap::read_features(p);
        cache.insert(p.to_path_buf(), f);
        f
    };
    let mut rows = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for m in machines(&o.root) {
        let sets = split(&m, &mut feat);
        // Up to eight kits a machine: big sets give several variants,
        // a machine of many sets one kit a set.
        let cap = if sets.len() >= MAX_KITS {
            1
        } else {
            MAX_KITS / sets.len().max(1)
        };
        let mut made: Vec<Made> = Vec::new();
        for set in sets {
            progress(&set.name);
            let cands = kitmap::candidates(&set.files, &mut feat);
            let max = if cands.len() >= 40 && kitmap::depth(&cands) >= 3 {
                cap.min(kitmap::depth(&cands))
            } else {
                1
            };
            let vars = kitmap::variants(&cands, max);
            made.push((set, cands, vars));
        }
        let total: usize = made.iter().map(|m| m.2.len()).sum();
        // A machine with several kits gets a submenu of its own.
        let (cat, dir) = if total > 1 {
            (
                format!("{} / {}", category(&m.group), m.name),
                PathBuf::from(folder(&m.group)).join(preset::file_stem(&m.name)),
            )
        } else {
            (category(&m.group), PathBuf::from(folder(&m.group)))
        };
        for (set, cands, vars) in made {
            let count = vars.len();
            for (vi, (suffix, kit)) in vars.into_iter().enumerate() {
                let first = vi == 0;
                let mut warnings = if first {
                    set.warnings.clone()
                } else {
                    Vec::new()
                };
                if first {
                    let unread = set.files.len() - cands.len();
                    let skipped = set
                        .files
                        .iter()
                        .filter(|f| {
                            let stem = f
                                .file_stem()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            kitmap::role_of(&stem).is_some_and(|n| n.role == kitmap::Role::Skip)
                        })
                        .count();
                    if unread > skipped {
                        warnings.push(format!("{} files unreadable or silent", unread - skipped));
                    }
                    if kit.guessed() > 0 {
                        warnings.push(format!("{} voices guessed by sound", kit.guessed()));
                    }
                    if kit.picks[KICK].is_none() {
                        warnings.push("no kick".into());
                    }
                    if kit.picks[SNARE].is_none() {
                        warnings.push("no snare".into());
                    }
                }
                let base = match (suffix.is_empty(), count > 1) {
                    (true, true) => format!("{} 1", set.name),
                    (true, false) => set.name.clone(),
                    (false, _) => format!("{} {suffix}", set.name),
                };
                let mut name = base.clone();
                let mut n = 2;
                while names.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                    name = format!("{base} {n}");
                    n += 1;
                }
                names.push(name.clone());
                let file = format!("{}.toml", preset::file_stem(&name));
                let kit_path = o.presets.join(&dir).join(&file);
                let (kit_file, sfz) = if kit.mapped() == 0 {
                    warnings.push("no drum sounds found, no kit written".into());
                    (Outcome::Failed, None)
                } else {
                    let text = kit_text(&name, &cat, &m.group, &set.folder, &kit);
                    let r = put(&kit_path, &text, o.force, o.dry);
                    // One SFZ a set: its main keys and every other sound.
                    let s = if o.sfz && first {
                        let sdir = o.drumkits.join(folder(&m.group));
                        let (text, skipped) = sfz_text(&set.name, &sdir, &set.folder, &cands, &kit);
                        if skipped > 0 {
                            warnings.push(format!(
                                "{skipped} files left out of the SFZ (spaces around or = in the name)"
                            ));
                        }
                        text.map(|t| {
                            let p = sdir.join(format!("{}.sfz", preset::file_stem(&set.name)));
                            put(&p, &t, o.force, o.dry)
                        })
                    } else {
                        None
                    };
                    (r, s)
                };
                let voices = kit
                    .picks
                    .iter()
                    .enumerate()
                    .filter_map(|(v, p)| {
                        p.as_ref().map(|p| {
                            let f = p.path.strip_prefix(&set.folder).unwrap_or(&p.path);
                            let mut s = f.to_string_lossy().into_owned();
                            if p.by_sound {
                                s.push_str(" (by sound)");
                            }
                            if p.tune != 0.0 {
                                s.push_str(&format!(" (tuned {:+})", p.tune));
                            }
                            s = format!("{:>6.1} dB  {s}", kitmap::level_for(v, &p.feat));
                            (v, s)
                        })
                    })
                    .collect();
                let explain = if first {
                    cands
                        .iter()
                        .map(|c| {
                            let f = c.path.strip_prefix(&set.folder).unwrap_or(&c.path);
                            format!(
                                "{:<28} {:<11}{} q{:+} len {:.2} s, rms {:.0} dB, low {:.2} mid {:.2} upper {:.2} high {:.2}, pitch {:.0}, bursts {}",
                                f.to_string_lossy(),
                                c.role.label(),
                                if c.by_sound { "*" } else { " " },
                                c.quality,
                                c.feat.dur,
                                c.feat.rms_db,
                                c.feat.low,
                                c.feat.mid,
                                c.feat.upper,
                                c.feat.high,
                                c.feat.pitch,
                                c.feat.bursts
                            )
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                rows.push(Row {
                    first,
                    explain,
                    kit: name,
                    group: m.group.clone(),
                    mapped: kit.mapped(),
                    guessed: kit.guessed(),
                    files: kit.files,
                    kit_file,
                    sfz,
                    warnings,
                    voices,
                });
            }
        }
    }
    rows
}

/// A set with its candidates and its kits (name suffix, kit).
type Made = (Set, Vec<Cand>, Vec<(String, Kit)>);

/// Kits a machine gives at most.
pub const MAX_KITS: usize = 8;

/// The summary table.
pub fn table(rows: &[Row]) -> String {
    let w = rows
        .iter()
        .map(|r| r.kit.chars().count())
        .max()
        .unwrap_or(4)
        .max(4);
    let mut out = format!(
        "{:<w$}  {:>6}  {:>5}  {:<14}  {:<14}  {}\n",
        "KIT", "VOICES", "FILES", "NIRUBEAT", "NIRUDRUMS", "WARNINGS"
    );
    let mut group = None;
    for r in rows {
        if group != Some(&r.group) {
            out.push_str(&format!("{}\n", category(&r.group)));
            group = Some(&r.group);
        }
        out.push_str(&format!(
            "{:<w$}  {:>3}/12  {:>5}  {:<14}  {:<14}  {}\n",
            r.kit,
            r.mapped,
            r.files,
            r.kit_file.label(),
            r.sfz.map(|s| s.label()).unwrap_or("-"),
            r.warnings.join("; ")
        ));
    }
    out
}
