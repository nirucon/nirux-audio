//! The preset browser's logic, apart from the drawing: tags (given in a
//! preset file or derived from its category, name and comment), search,
//! favorites and recent presets kept on disk, and stepping through a list.
//!
//! Everything here runs on the editor's thread; nothing is used by the
//! audio thread.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// How many recent presets a plugin keeps.
pub const RECENT: usize = 8;

/// Tags for the kind of sound: (tag, words that give it).
const SOUNDS: &[(&str, &[&str])] = &[
    ("bass", &["bass", "basses", "bassline", "=sub", "808"]),
    ("lead", &["lead", "leads", "solo"]),
    ("pad", &["pad", "pads"]),
    (
        "keys",
        &[
            "keys",
            "ep",
            "rhodes",
            "wurli",
            "clav",
            "clavinet",
            "harpsichord",
        ],
    ),
    ("piano", &["piano", "pianos"]),
    ("organ", &["organ", "organs"]),
    ("bell", &["bell", "bells", "chime", "chimes", "gong"]),
    ("drone", &["drone", "drones", "=hum"]),
    (
        "choir",
        &[
            "choir", "choirs", "=voice", "=voices", "vocal", "vox", "chant",
        ],
    ),
    (
        "strings",
        &["string", "strings", "violin", "viola", "cello", "=bowed"],
    ),
    (
        "brass",
        &["brass", "horn", "horns", "trumpet", "trombone", "tuba"],
    ),
    (
        "arp",
        &["arp", "arps", "arpeggio", "arpeggios", "arpeggiated"],
    ),
    ("sequence", &["sequence", "sequences", "sequencer", "seq"]),
    ("sweep", &["sweep", "sweeps", "sweeping"]),
    ("pulse", &["=pulse", "=pulses", "=pulsing"]),
    (
        "perc",
        &[
            "perc",
            "percussion",
            "drum",
            "drums",
            "kick",
            "snare",
            "tom",
            "toms",
            "hat",
            "hats",
            "cymbal",
            "clap",
            "syndrum",
        ],
    ),
    (
        "fx",
        &[
            "fx", "sfx", "=noise", "=noises", "riser", "impact", "texture", "textures",
        ],
    ),
];

/// Tags for the style.
const STYLES: &[(&str, &[&str])] = &[
    ("doom", &["doom"]),
    ("goth", &["goth", "gothic"]),
    ("ambient", &["ambient"]),
    ("industrial", &["industrial"]),
    ("noir", &["noir"]),
    ("pagan", &["pagan"]),
    ("ritual", &["ritual", "rituals"]),
    ("sid", &["sid", "c64", "commodore"]),
    ("retro", &["retro", "=chip", "chiptune", "8bit"]),
    ("lofi", &["lofi"]),
    ("cinematic", &["cinematic", "film", "score", "trailer"]),
    ("dungeon", &["dungeon"]),
];

/// Whether `tag` is one of the kit's sound or style tags (and which).
pub fn tag_group(tag: &str) -> TagGroup {
    if SOUNDS.iter().any(|(t, _)| *t == tag) {
        TagGroup::Sound
    } else if STYLES.iter().any(|(t, _)| *t == tag) {
        TagGroup::Style
    } else {
        TagGroup::Other
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TagGroup {
    Sound,
    Style,
    Other,
}

/// How a tag is shown in menus.
pub fn tag_label(tag: &str) -> String {
    match tag {
        "fx" => "FX and noise".into(),
        "sid" => "SID".into(),
        "perc" => "Percussion".into(),
        "arp" => "Arpeggio".into(),
        _ => {
            let mut c = tag.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        }
    }
}

/// The `tags` header field: words or phrases separated by commas
/// (`"bass, doom, sweep"`); a TOML array of strings also works. Lower
/// case, trimmed, without duplicates.
pub fn parse_tags(text: &str) -> Vec<String> {
    let t = text.trim();
    let t = t
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(t);
    let mut out: Vec<String> = Vec::new();
    for part in t.split(',') {
        let tag = part
            .trim()
            .trim_matches('"')
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if !tag.is_empty() && !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

/// Lower-case words of a text (letters and digits).
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Tags from the category, the name and the description comment, for a
/// preset without a `tags` field.
/// Words marked `=` in the tables count only in the category and the name:
/// a description that speaks of a pulse wave, a sub oscillator or brown
/// noise is not a pulse, bass or noise preset.
pub fn derive_tags(category: &str, name: &str, comment: &str) -> Vec<String> {
    // "lo-fi", "8 bit": two words that mean one.
    let with_pairs = |mut ws: Vec<String>| {
        let joined: Vec<String> = ws.windows(2).map(|p| format!("{}{}", p[0], p[1])).collect();
        ws.extend(joined);
        ws
    };
    let mut named = words(category);
    named.extend(words(name));
    let named = with_pairs(named);
    let described = with_pairs(words(comment));
    let mut out = Vec::new();
    for (tag, keys) in SOUNDS.iter().chain(STYLES) {
        let hit = keys.iter().any(|k| match k.strip_prefix('=') {
            Some(k) => named.iter().any(|w| w == k),
            None => named.iter().chain(&described).any(|w| w == k),
        });
        if hit {
            out.push(tag.to_string());
        }
    }
    out
}

/// The words of a search, lower case.
pub fn query_words(q: &str) -> Vec<String> {
    q.split_whitespace().map(str::to_lowercase).collect()
}

/// The text a search looks in: name, category, tags and comment, lower case.
pub fn haystack(name: &str, category: &str, tags: &[String], comment: &str) -> String {
    let mut s = format!("{name} | {category} |");
    for t in tags {
        s.push(' ');
        s.push_str(t);
        s.push(' ');
        s.push_str(&tag_label(t));
        s.push(' ');
    }
    s.push_str("| ");
    s.push_str(comment);
    s.to_lowercase()
}

/// Whether every word is somewhere in the haystack.
pub fn matches(words: &[String], hay: &str) -> bool {
    words.iter().all(|w| hay.contains(w.as_str()))
}

/// The hits of a search over (name, haystack) pairs, as indices: presets
/// whose name has every word come first, then the rest, each in bank order.
/// An empty query finds everything.
pub fn search(items: &[(&str, &str)], query: &str) -> Vec<usize> {
    let ws = query_words(query);
    let mut first = Vec::new();
    let mut rest = Vec::new();
    for (i, (name, hay)) in items.iter().enumerate() {
        if !matches(&ws, hay) {
            continue;
        }
        if matches(&ws, &name.to_lowercase()) {
            first.push(i);
        } else {
            rest.push(i);
        }
    }
    first.extend(rest);
    first
}

/// The next name in `list` from `current`, `d` steps on, wrapping around.
/// When `current` is not in the list, forward gives the first and back the
/// last.
pub fn step<'a>(list: &[&'a str], current: &str, d: i32) -> Option<&'a str> {
    if list.is_empty() {
        return None;
    }
    let n = list.len() as i32;
    let i = match list.iter().position(|x| *x == current) {
        Some(i) => (i as i32 + d).rem_euclid(n),
        None if d >= 0 => 0,
        None => n - 1,
    };
    Some(list[i as usize])
}

/// A list the arrows step through: what the user last browsed.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    /// Shown under the preset name ("FAVORITES", "TAG DOOM").
    pub label: String,
    pub names: Vec<String>,
}

/// The names the arrows step through, and a label: the chosen walk while
/// the current preset is in it, otherwise the current preset's category in
/// a large bank, or every preset in a small one. `bank` is (name, category)
/// in menu order.
pub fn step_list<'a>(
    bank: &[(&'a str, &'a str)],
    current: &str,
    walk: Option<&'a Walk>,
    large: bool,
) -> (String, Vec<&'a str>) {
    if let Some(w) = walk {
        if w.names.iter().any(|n| n == current) {
            let names: Vec<&str> = w
                .names
                .iter()
                .map(String::as_str)
                .filter(|n| bank.iter().any(|(b, _)| b == n))
                .collect();
            return (w.label.clone(), names);
        }
    }
    if large {
        if let Some((_, cat)) = bank.iter().find(|(n, _)| *n == current) {
            let names = bank
                .iter()
                .filter(|(_, c)| c == cat)
                .map(|(n, _)| *n)
                .collect();
            return (cat.to_uppercase(), names);
        }
    }
    (String::new(), bank.iter().map(|(n, _)| *n).collect())
}

/// `<config>/nirux-audio/<kind>/<slug>.txt`.
pub fn list_path(config: &Path, kind: &str, slug: &str) -> PathBuf {
    config
        .join("nirux-audio")
        .join(kind)
        .join(format!("{slug}.txt"))
}

/// The favorites of a plugin, in the user's config folder.
pub fn favorites_path(slug: &str) -> PathBuf {
    list_path(&crate::gui::theme::config_home(), "favorites", slug)
}

/// The recently loaded presets of a plugin.
pub fn recent_path(slug: &str) -> PathBuf {
    list_path(&crate::gui::theme::config_home(), "recent", slug)
}

/// Preset names kept in a text file, one per line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NameList {
    /// None: kept in memory only (pictures, tests).
    pub path: Option<PathBuf>,
    pub names: Vec<String>,
}

impl NameList {
    pub fn load(path: Option<PathBuf>) -> NameList {
        let mut l = NameList {
            path,
            names: Vec::new(),
        };
        l.reload();
        l
    }

    /// Read the file again (another instance may have changed it).
    pub fn reload(&mut self) {
        let Some(p) = &self.path else {
            return;
        };
        self.names.clear();
        if let Ok(text) = fs::read_to_string(p) {
            for line in text.lines() {
                let n = line.trim();
                if !n.is_empty() && !self.names.iter().any(|x| x == n) {
                    self.names.push(n.to_string());
                }
            }
        }
    }

    /// Write the file atomically (a temporary file renamed over it).
    pub fn save(&self) -> io::Result<()> {
        let Some(p) = &self.path else {
            return Ok(());
        };
        let dir = p.parent().ok_or_else(|| io::Error::other("no folder"))?;
        fs::create_dir_all(dir)?;
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let tmp = dir.join(format!(
            ".{}.{}.{}.tmp",
            p.file_name().and_then(|f| f.to_str()).unwrap_or("list"),
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let mut text = String::new();
        for n in &self.names {
            text.push_str(n);
            text.push('\n');
        }
        fs::write(&tmp, text)?;
        fs::rename(&tmp, p).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name)
    }

    /// Add or remove `name` (appended at the end) and save; returns whether
    /// it is in the list now.
    pub fn toggle(&mut self, name: &str) -> io::Result<bool> {
        self.reload();
        let now = if let Some(i) = self.names.iter().position(|n| n == name) {
            self.names.remove(i);
            false
        } else {
            self.names.push(name.to_string());
            true
        };
        self.save()?;
        Ok(now)
    }

    /// Put `name` first, keep at most `cap` names, and save.
    pub fn push_front(&mut self, name: &str, cap: usize) -> io::Result<()> {
        self.reload();
        if self.names.first().is_some_and(|n| n == name) {
            return Ok(());
        }
        self.names.retain(|n| n != name);
        self.names.insert(0, name.to_string());
        self.names.truncate(cap);
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_field_is_parsed() {
        assert_eq!(
            parse_tags("bass, Doom ,sweep"),
            vec!["bass", "doom", "sweep"]
        );
        assert_eq!(parse_tags("[\"bass\", \"doom\"]"), vec!["bass", "doom"]);
        assert_eq!(
            parse_tags("  dark   ambient , bass, bass,,"),
            vec!["dark ambient", "bass"]
        );
        assert!(parse_tags("").is_empty());
    }

    #[test]
    fn tags_are_derived() {
        let t = derive_tags(
            "Old School Goth",
            "Syndrum Fall",
            "The electronic tom of 1983: a sine that falls an octave.",
        );
        assert_eq!(t, vec!["perc", "goth"]);
        let t = derive_tags(
            "Drones",
            "Cathedral Drone",
            "Organ pipes, bowed drone and a far choir in a vast stone cathedral.",
        );
        assert_eq!(t, vec!["organ", "drone", "choir"]);
        assert_eq!(
            derive_tags("Lofi Noir", "Smoke Keys", ""),
            vec!["keys", "noir", "lofi"]
        );
        assert_eq!(
            derive_tags("Retro", "Lo-fi 8 bit arp", ""),
            vec!["arp", "retro", "lofi"]
        );
        assert_eq!(
            derive_tags("Retro SID", "C64 Bassline", ""),
            vec!["bass", "sid", "retro"]
        );
        // Words inside other words do not count ("subtle" is not "sub").
        assert!(derive_tags("Start", "Subtle", "a padded room").is_empty());
        // Synthesis words in a description do not tag; in a name they do.
        assert!(derive_tags("Doom", "Tar", "a pulse wave, a sub and brown noise").len() == 1);
        assert_eq!(derive_tags("X", "Sub Pulse", ""), vec!["bass", "pulse"]);
        assert_eq!(tag_group("doom"), TagGroup::Style);
        assert_eq!(tag_group("bass"), TagGroup::Sound);
        assert_eq!(tag_group("wolves"), TagGroup::Other);
        assert_eq!(tag_label("perc"), "Percussion");
        assert_eq!(tag_label("doom"), "Doom");
    }

    #[test]
    fn search_needs_every_word() {
        let hay = [
            haystack(
                "Doom Bass",
                "Bass",
                &["bass".into(), "doom".into()],
                "Low and slow.",
            ),
            haystack(
                "Ash Choir",
                "Pads",
                &["choir".into()],
                "Voices in a doom cathedral.",
            ),
            haystack("Iron Rain", "Drones", &[], "Metal falling."),
        ];
        let items: Vec<(&str, &str)> = [("Doom Bass", 0), ("Ash Choir", 1), ("Iron Rain", 2)]
            .iter()
            .map(|(n, i)| (*n, hay[*i].as_str()))
            .collect();
        assert_eq!(search(&items, "doom"), vec![0, 1]);
        assert_eq!(search(&items, "DOOM cath"), vec![1]);
        assert_eq!(search(&items, "metal"), vec![2]);
        assert_eq!(search(&items, "doom metal"), Vec::<usize>::new());
        assert_eq!(search(&items, ""), vec![0, 1, 2]);
        // A tag's label is searchable too.
        let h = haystack("Thud", "Kit", &["perc".into()], "");
        assert!(matches(&query_words("percussion"), &h));
        // Name hits come first.
        let hay2 = [
            haystack("Pad A", "X", &[], "a choir"),
            haystack("Choir B", "X", &[], ""),
        ];
        let items: Vec<(&str, &str)> = vec![("Pad A", &hay2[0]), ("Choir B", &hay2[1])];
        assert_eq!(search(&items, "choir"), vec![1, 0]);
    }

    #[test]
    fn stepping_wraps_in_a_list() {
        let l = ["a", "b", "c"];
        assert_eq!(step(&l, "a", 1), Some("b"));
        assert_eq!(step(&l, "c", 1), Some("a"));
        assert_eq!(step(&l, "a", -1), Some("c"));
        assert_eq!(step(&l, "x", 1), Some("a"));
        assert_eq!(step(&l, "x", -1), Some("c"));
        assert_eq!(step(&[], "a", 1), None);
    }

    #[test]
    fn arrows_follow_the_category_or_the_walk() {
        let bank = [
            ("Init", "Start"),
            ("B1", "Bass"),
            ("B2", "Bass"),
            ("P1", "Pads"),
            ("B3", "Bass"),
        ];
        // A large bank steps within the category, wrapping.
        let (label, l) = step_list(&bank, "B2", None, true);
        assert_eq!(label, "BASS");
        assert_eq!(l, vec!["B1", "B2", "B3"]);
        assert_eq!(step(&l, "B3", 1), Some("B1"));
        // A small bank steps through everything.
        let (label, l) = step_list(&bank, "B2", None, false);
        assert_eq!(label, "");
        assert_eq!(l.len(), 5);
        // A search or favorites walk wins while the preset is in it; names
        // no longer in the bank are skipped.
        let w = Walk {
            label: "FAVORITES".into(),
            names: vec!["P1".into(), "Gone".into(), "B1".into()],
        };
        let (label, l) = step_list(&bank, "P1", Some(&w), true);
        assert_eq!(label, "FAVORITES");
        assert_eq!(l, vec!["P1", "B1"]);
        assert_eq!(step(&l, "B1", 1), Some("P1"));
        // A preset outside the walk falls back to its category.
        let (label, _) = step_list(&bank, "B2", Some(&w), true);
        assert_eq!(label, "BASS");
    }

    #[test]
    fn favorites_and_recent_persist() {
        let base = std::env::temp_dir().join(format!("niruaudio-browser-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let fav = list_path(&base, "favorites", "nirutest");
        assert!(fav.ends_with("nirux-audio/favorites/nirutest.txt"));
        let mut f = NameList::load(Some(fav.clone()));
        assert!(f.names.is_empty());
        assert!(f.toggle("Doom Bass").unwrap());
        assert!(f.toggle("My \"Own\" Pad").unwrap());
        let again = NameList::load(Some(fav.clone()));
        assert_eq!(again.names, vec!["Doom Bass", "My \"Own\" Pad"]);
        assert!(!f.toggle("Doom Bass").unwrap());
        assert_eq!(
            NameList::load(Some(fav.clone())).names,
            vec!["My \"Own\" Pad"]
        );
        // No temporary files are left behind.
        let left: Vec<_> = fs::read_dir(fav.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(left.is_empty());

        let mut r = NameList::load(Some(list_path(&base, "recent", "nirutest")));
        for i in 0..12 {
            r.push_front(&format!("P{i}"), RECENT).unwrap();
        }
        r.push_front("P5", RECENT).unwrap();
        let back = NameList::load(Some(list_path(&base, "recent", "nirutest")));
        assert_eq!(back.names.len(), RECENT);
        assert_eq!(back.names[0], "P5");
        assert_eq!(back.names[1], "P11");
        assert_eq!(back.names.iter().filter(|n| *n == "P5").count(), 1);
        // A list in memory only writes nothing.
        let mut m = NameList::load(None);
        m.toggle("X").unwrap();
        assert!(m.contains("X"));
        fs::remove_dir_all(&base).unwrap();
    }
}
