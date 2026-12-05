//! The easy path through NIRUMASTERLAB: styles with their loudness words
//! (Dynamic, Balanced, Loud), deliverable bundles ("Bandcamp +
//! streaming", "CD + DDP", "12-inch LP"...) and the default folder for
//! masters. Pure data and functions, shared by the app's quick start,
//! its Master page and the tests.
//!
//! A style is a family of the factory presets (their category) with the
//! preset a quick start begins from and three loudness targets. The
//! numbers are the presets' own voicing: each style's default word lands
//! near its preset's Loudness, so choosing a style never fights the
//! preset it loads. Loud for a style is about as loud as its loudest
//! factory preset; Dynamic leaves 3 to 6 LU more room.
use crate::project::Deliver;

/// The loudness target in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Dynamic,
    Balanced,
    Loud,
}

impl Target {
    pub const ALL: [Target; 3] = [Target::Dynamic, Target::Balanced, Target::Loud];

    pub fn name(self) -> &'static str {
        match self {
            Target::Dynamic => "Dynamic",
            Target::Balanced => "Balanced",
            Target::Loud => "Loud",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Target::Dynamic => "Room to breathe: quieter, the peaks kept",
            Target::Balanced => "The usual level for the style",
            Target::Loud => "Dense and loud, as loud as the style takes",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Target::Dynamic => 0,
            Target::Balanced => 1,
            Target::Loud => 2,
        }
    }

    pub fn parse(s: &str) -> Option<Target> {
        Target::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(s.trim()))
    }
}

/// A style of the quick start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// The name shown ("Dark ambient").
    pub name: &'static str,
    /// The factory preset category (the tonal target's style).
    pub category: &'static str,
    /// The preset a quick start loads.
    pub preset: &'static str,
    /// Integrated loudness for Dynamic, Balanced and Loud (LUFS).
    pub lufs: [f32; 3],
    pub default: Target,
    /// What a mix of this style typically looks like, for the suggestion
    /// (`suggest`): its low end and top against the modern master curve
    /// (dB), its loudness range (LU) and its stereo correlation.
    pub mix: MixPrior,
    /// Words in an album's genre that point at this style.
    pub words: &'static [&'static str],
    /// The group it is listed under (`GROUPS`).
    pub group: usize,
    /// Between songs: keep the album's dynamics (album level: the loudest
    /// song on the target, the others keep their distance) by default,
    /// rather than every song even on the target (track level).
    pub album_dynamics: bool,
}

/// The groups the styles are listed in (Start, Assist, Tonal, docs).
pub const GROUPS: [&str; 2] = ["Heavy and dark", "General"];
pub const HEAVY: usize = 0;
pub const GENERAL: usize = 1;

/// The typical mix of a style (hand voiced; see `suggest`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixPrior {
    pub low_db: f32,
    pub high_db: f32,
    pub lra: f32,
    pub correlation: f32,
}

const fn prior(low_db: f32, high_db: f32, lra: f32, correlation: f32) -> MixPrior {
    MixPrior {
        low_db,
        high_db,
        lra,
        correlation,
    }
}

pub const STYLES: &[Style] = &[
    Style {
        name: "Dark Ambient",
        category: "Dark Ambient",
        preset: "Abyssal Space",
        lufs: [-20.0, -17.0, -14.0],
        default: Target::Dynamic,
        mix: prior(0.0, -3.0, 10.0, 0.4),
        words: &["dark ambient", "ambient", "ritual", "soundscape"],
        group: HEAVY,
        album_dynamics: true,
    },
    Style {
        name: "Drone",
        category: "Drone",
        preset: "Drone Monolith",
        lufs: [-16.0, -14.0, -12.0],
        default: Target::Dynamic,
        mix: prior(1.0, -3.0, 8.0, 0.5),
        words: &["drone"],
        group: HEAVY,
        album_dynamics: true,
    },
    Style {
        name: "Dungeon Synth",
        category: "Dungeon Synth",
        preset: "Dungeon Tape Hiss",
        lufs: [-18.0, -14.0, -12.0],
        default: Target::Balanced,
        mix: prior(-1.0, -3.0, 6.0, 0.6),
        words: &["dungeon", "medieval", "fantasy synth"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Funeral Doom",
        category: "Funeral Doom",
        preset: "Funeral Procession",
        lufs: [-18.0, -15.0, -12.0],
        default: Target::Balanced,
        mix: prior(2.0, -2.5, 7.0, 0.6),
        words: &["funeral"],
        group: HEAVY,
        album_dynamics: true,
    },
    Style {
        name: "Doom",
        category: "Doom",
        preset: "Doom Weight",
        lufs: [-14.0, -11.0, -9.5],
        default: Target::Balanced,
        mix: prior(2.0, -2.0, 5.0, 0.7),
        words: &["doom"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Sludge and Stoner",
        category: "Sludge and Stoner",
        preset: "Sludge Swamp",
        lufs: [-13.0, -11.0, -9.5],
        default: Target::Loud,
        mix: prior(2.5, -1.5, 4.0, 0.75),
        words: &["sludge", "stoner"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Death Metal",
        category: "Death Metal",
        preset: "Death Metal Modern",
        lufs: [-13.0, -10.5, -9.0],
        default: Target::Loud,
        mix: prior(0.5, 1.0, 3.5, 0.75),
        words: &["death metal", "deathgrind", "grind"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Black Metal",
        category: "Black Metal",
        preset: "Second Wave Frost",
        lufs: [-14.0, -11.0, -9.5],
        default: Target::Balanced,
        mix: prior(-2.0, 1.5, 4.0, 0.7),
        words: &["black metal", "black"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Death Industrial",
        category: "Death Industrial",
        preset: "Rust Furnace",
        lufs: [-14.0, -11.0, -9.0],
        default: Target::Balanced,
        mix: prior(1.5, -1.0, 5.0, 0.65),
        words: &["death industrial", "power electronics", "noise"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Industrial",
        category: "Industrial",
        preset: "Steel Pulse EBM",
        lufs: [-13.0, -10.5, -9.0],
        default: Target::Loud,
        mix: prior(1.0, 0.5, 4.0, 0.7),
        words: &["industrial", "ebm", "electro"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Gothic and Darkwave",
        category: "Gothic and Darkwave",
        preset: "Gothic Rock Velvet",
        lufs: [-14.0, -11.0, -9.5],
        default: Target::Balanced,
        mix: prior(0.0, 0.0, 5.0, 0.65),
        words: &[
            "gothic",
            "goth",
            "darkwave",
            "cold wave",
            "coldwave",
            "post-punk",
        ],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Pagan and Neofolk",
        category: "Pagan and Neofolk",
        preset: "Pagan Hearth",
        lufs: [-18.0, -14.0, -12.0],
        default: Target::Balanced,
        mix: prior(-1.0, 0.0, 7.0, 0.65),
        words: &["pagan", "neofolk", "folk", "nordic"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Vintage",
        category: "Vintage",
        preset: "70s Tape Warmth",
        lufs: [-16.0, -14.0, -11.0],
        default: Target::Balanced,
        mix: prior(0.0, -2.0, 6.0, 0.7),
        words: &["vintage", "70s", "80s", "retro"],
        group: HEAVY,
        album_dynamics: false,
    },
    Style {
        name: "Transparent",
        category: "Start",
        preset: "Transparent Master",
        lufs: [-18.0, -14.0, -10.0],
        default: Target::Balanced,
        mix: prior(0.0, 0.0, 6.0, 0.7),
        words: &[],
        group: GENERAL,
        album_dynamics: false,
    },
    Style {
        name: "Rock",
        category: "Rock",
        preset: "Rock Arena",
        lufs: [-13.0, -10.5, -9.0],
        default: Target::Balanced,
        mix: prior(0.5, 1.5, 6.5, 0.85),
        words: &[
            "rock",
            "punk",
            "grunge",
            "alternative",
            "indie rock",
            "hard rock",
        ],
        group: GENERAL,
        album_dynamics: false,
    },
    Style {
        name: "Pop and Modern",
        category: "Pop and Modern",
        preset: "Modern Pop Sheen",
        lufs: [-12.0, -10.0, -8.5],
        default: Target::Balanced,
        mix: prior(1.5, 3.0, 4.0, 0.8),
        words: &["pop", "r&b", "rnb", "soul", "dance pop", "k-pop"],
        group: GENERAL,
        album_dynamics: false,
    },
    Style {
        name: "Electronic",
        category: "Electronic",
        preset: "Club Master",
        lufs: [-12.0, -10.0, -8.0],
        default: Target::Balanced,
        mix: prior(3.0, 2.0, 3.5, 0.6),
        words: &[
            "electronic",
            "electronica",
            "techno",
            "house",
            "trance",
            "edm",
            "synthwave",
            "drum and bass",
            "dubstep",
        ],
        group: GENERAL,
        album_dynamics: false,
    },
    Style {
        name: "Hip Hop",
        category: "Hip Hop",
        preset: "Hip Hop Boom",
        lufs: [-12.0, -9.5, -8.0],
        default: Target::Balanced,
        mix: prior(4.5, 0.0, 4.5, 0.85),
        words: &[
            "hip hop", "hip-hop", "hiphop", "rap", "trap", "boom bap", "grime",
        ],
        group: GENERAL,
        album_dynamics: false,
    },
    Style {
        name: "Acoustic and Folk",
        category: "Acoustic and Folk",
        preset: "Acoustic Natural",
        lufs: [-18.0, -15.0, -12.0],
        default: Target::Balanced,
        mix: prior(-2.5, 0.5, 9.0, 0.85),
        words: &[
            "acoustic",
            "singer-songwriter",
            "singer songwriter",
            "americana",
            "country",
            "bluegrass",
            "folk rock",
            "indie folk",
        ],
        group: GENERAL,
        album_dynamics: false,
    },
    Style {
        name: "Jazz and Classical",
        category: "Jazz and Classical",
        preset: "Concert Hall",
        lufs: [-23.0, -18.0, -14.0],
        default: Target::Balanced,
        mix: prior(-1.0, -1.5, 13.0, 0.6),
        words: &[
            "jazz",
            "classical",
            "orchestral",
            "orchestra",
            "chamber",
            "opera",
            "choir",
            "piano",
            "soundtrack",
            "score",
        ],
        group: GENERAL,
        album_dynamics: true,
    },
    Style {
        name: "Spoken Word and Podcast",
        category: "Spoken Word and Podcast",
        preset: "Podcast Voice",
        lufs: [-19.0, -16.0, -14.0],
        default: Target::Balanced,
        mix: prior(-3.5, -1.0, 6.0, 0.97),
        words: &[
            "spoken word",
            "spoken",
            "podcast",
            "audiobook",
            "audio book",
            "poetry",
            "speech",
            "radio play",
        ],
        group: GENERAL,
        album_dynamics: false,
    },
];

/// Names styles had before 0.15 (kept in settings files and projects).
const OLD_NAMES: [(&str, &str); 2] = [
    ("Industrial and EBM", "Industrial"),
    ("Vintage tape", "Vintage"),
];

/// The style index by name (or category, or a name from before 0.15),
/// case-insensitive.
pub fn style_index(name: &str) -> Option<usize> {
    let mut n = name.trim();
    if let Some(o) = OLD_NAMES.iter().find(|o| o.0.eq_ignore_ascii_case(n)) {
        n = o.1;
    }
    STYLES
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(n) || s.category.eq_ignore_ascii_case(n))
}

/// The styles in the order they are listed: by group (`GROUPS`), each in
/// its own order. Every list of styles uses this order.
pub fn listed() -> Vec<usize> {
    let mut v: Vec<usize> = (0..STYLES.len()).collect();
    v.sort_by_key(|&i| STYLES[i].group);
    v
}

/// The name a preset category is shown under: its style's name (the
/// "Start" category is the Transparent style), else the category.
pub fn style_label(category: &str) -> &str {
    STYLES
        .iter()
        .find(|s| s.category.eq_ignore_ascii_case(category.trim()))
        .map(|s| s.name)
        .unwrap_or(category)
}

/// The next (or previous, `step` -1) style in the listed order.
pub fn step_style(cur: usize, step: i32) -> usize {
    let l = listed();
    let n = l.len() as i32;
    let at = l.iter().position(|&i| i == cur).unwrap_or(0) as i32;
    l[((at + step) % n + n) as usize % l.len()]
}

/// The style a preset belongs to (by its category), when it has one.
pub fn style_of_preset(preset: &str) -> Option<usize> {
    if let Some(i) = STYLES
        .iter()
        .position(|s| s.preset.eq_ignore_ascii_case(preset.trim()))
    {
        return Some(i);
    }
    let cat = crate::tonal::style_of_preset(preset)?;
    STYLES.iter().position(|s| s.category == cat)
}

/// The style an album's genre names ("Funeral Doom" before "Doom": the
/// longest matching word wins).
pub fn style_of_genre(genre: &str) -> Option<usize> {
    let g = genre.to_lowercase();
    if g.trim().is_empty() {
        return None;
    }
    let mut best: Option<(usize, usize)> = None;
    for (i, s) in STYLES.iter().enumerate() {
        for w in s.words {
            if g.contains(w) && best.is_none_or(|b| w.len() > b.1) {
                best = Some((i, w.len()));
            }
        }
    }
    best.map(|b| b.0)
}

impl Style {
    /// The LUFS of a target word.
    pub fn lufs_of(&self, t: Target) -> f32 {
        self.lufs[t.index()]
    }

    /// The word for a loudness: the nearest of the three when within
    /// 0.75 LU, else None (a custom number).
    pub fn word_of(&self, lufs: f32) -> Option<Target> {
        Target::ALL
            .into_iter()
            .map(|t| (t, (self.lufs_of(t) - lufs).abs()))
            .filter(|(_, d)| *d <= 0.75)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(t, _)| t)
    }

    /// The loudest a master of this style reasonably gets (the "too loud
    /// for the style" warning starts above it).
    pub fn too_loud(&self) -> f32 {
        self.lufs[2] + 1.0
    }
}

// ---------------------------------------------------------------- bundles

/// One-click deliverable sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bundle {
    BandcampStreaming,
    SpotifyApple,
    CdDdp,
    Lp12,
    Single7,
    CassetteC60,
    Everything,
}

impl Bundle {
    pub const ALL: [Bundle; 7] = [
        Bundle::BandcampStreaming,
        Bundle::SpotifyApple,
        Bundle::CdDdp,
        Bundle::Lp12,
        Bundle::Single7,
        Bundle::CassetteC60,
        Bundle::Everything,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Bundle::BandcampStreaming => "Bandcamp + streaming",
            Bundle::SpotifyApple => "Spotify / Apple",
            Bundle::CdDdp => "CD + DDP",
            Bundle::Lp12 => "12-inch LP",
            Bundle::Single7 => "7-inch single",
            Bundle::CassetteC60 => "Cassette C60",
            Bundle::Everything => "Everything",
        }
    }

    /// A stable key for the app's settings file.
    pub fn key(self) -> &'static str {
        match self {
            Bundle::BandcampStreaming => "bandcamp",
            Bundle::SpotifyApple => "streaming",
            Bundle::CdDdp => "cd",
            Bundle::Lp12 => "lp12",
            Bundle::Single7 => "single7",
            Bundle::CassetteC60 => "c60",
            Bundle::Everything => "everything",
        }
    }

    pub fn parse(key: &str) -> Option<Bundle> {
        Bundle::ALL.into_iter().find(|b| b.key() == key.trim())
    }

    /// What it makes, in a line.
    pub fn help(self) -> &'static str {
        match self {
            Bundle::BandcampStreaming => "24-bit WAV, FLAC and MP3, with a streaming check",
            Bundle::SpotifyApple => "24-bit WAV for a distributor, with a streaming check",
            Bundle::CdDdp => "A DDP image for the plant, CUE/BIN and CD-Text",
            Bundle::Lp12 => "Two sides at 33 rpm, 24-bit WAV per side",
            Bundle::Single7 => "Two sides at 45 rpm, 24-bit WAV per side",
            Bundle::CassetteC60 => "Two 30 minute sides with reference tones",
            Bundle::Everything => "Digital, CD, 12-inch vinyl, cassette, AAC and Opus",
        }
    }

    /// The deliverables of the bundle; output folder and names are kept.
    pub fn apply(self, d: &mut Deliver) {
        let none = |d: &mut Deliver| {
            d.digital = false;
            d.cd = false;
            d.vinyl = false;
            d.tape = false;
            d.aac = false;
            d.opus = false;
            d.album_file = false;
            d.adm_report = false;
        };
        let digital = |d: &mut Deliver, wav: bool, flac: bool, mp3: bool| {
            d.digital = true;
            d.digital_bits = 24;
            d.wav = wav;
            d.flac = flac;
            d.mp3 = mp3;
            if d.mp3_mode.is_empty() {
                d.mp3_mode = "V0".into();
            }
            // The streaming check: an AAC round trip and the platforms.
            d.adm_report = true;
        };
        let cd = |d: &mut Deliver| {
            d.cd = true;
            d.ddp = true;
            d.cue = true;
            d.cd_text = true;
            d.plant_docs = true;
        };
        none(d);
        match self {
            Bundle::BandcampStreaming => digital(d, true, true, true),
            Bundle::SpotifyApple => digital(d, true, false, false),
            Bundle::CdDdp => cd(d),
            Bundle::Lp12 => {
                d.vinyl = true;
                d.vinyl_size = 12;
                d.vinyl_rpm = 33;
            }
            Bundle::Single7 => {
                d.vinyl = true;
                d.vinyl_size = 7;
                d.vinyl_rpm = 45;
            }
            Bundle::CassetteC60 => {
                d.tape = true;
                d.tape_kind = "C60".into();
                d.tape_tones = true;
            }
            Bundle::Everything => {
                digital(d, true, true, true);
                cd(d);
                d.vinyl = true;
                d.vinyl_size = 12;
                d.vinyl_rpm = 33;
                d.tape = true;
                d.tape_kind = "C60".into();
                d.tape_tones = true;
                d.aac = true;
                d.opus = true;
            }
        }
    }

    /// The bundle a set of deliverables is, when it is one.
    pub fn detect(d: &Deliver) -> Option<Bundle> {
        Bundle::ALL.into_iter().find(|b| {
            let mut x = d.clone();
            b.apply(&mut x);
            x == *d
        })
    }
}

/// Where masters go unless a project says otherwise: the render adds
/// `<Album>/<format>/` (Digital, CD, Vinyl, Tape) below it.
pub const MASTERS_FOLDER: &str = "~/Music/Masters";

/// A deliverables folder that was never chosen (the core's default or
/// empty): the app moves it to `MASTERS_FOLDER` for new projects.
pub fn is_default_folder(folder: &str) -> bool {
    let f = folder.trim();
    f.is_empty() || f == Deliver::default().folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_has_its_preset_and_category() {
        let presets = crate::presets::factory();
        for s in STYLES {
            let p = presets
                .iter()
                .find(|p| p.name == s.preset)
                .unwrap_or_else(|| panic!("{}: no preset {}", s.name, s.preset));
            assert_eq!(p.category, s.category, "{}", s.name);
            assert!(s.lufs[0] < s.lufs[1] && s.lufs[1] < s.lufs[2], "{}", s.name);
            for v in s.lufs {
                assert!((-24.0..=-6.0).contains(&v), "{} {v}", s.name);
            }
            // The default word lands near the preset's own loudness.
            let own = p.values[crate::params::LOUDNESS];
            assert!(
                (s.lufs_of(s.default) - own).abs() <= 1.5,
                "{}: {} vs the preset's {own}",
                s.name,
                s.lufs_of(s.default)
            );
        }
    }

    #[test]
    fn target_words_map_to_lufs_and_back() {
        let doom = &STYLES[style_index("doom").unwrap()];
        assert_eq!(doom.lufs_of(Target::Dynamic), -14.0);
        assert_eq!(doom.lufs_of(Target::Balanced), -11.0);
        assert_eq!(doom.lufs_of(Target::Loud), -9.5);
        assert_eq!(doom.word_of(-11.2), Some(Target::Balanced));
        assert_eq!(doom.word_of(-9.0), Some(Target::Loud));
        assert_eq!(doom.word_of(-12.5), None);
        let amb = &STYLES[style_index("Dark Ambient").unwrap()];
        assert_eq!(amb.default, Target::Dynamic);
        assert_eq!(amb.lufs_of(amb.default), -20.0);
        let dm = &STYLES[style_index("death metal").unwrap()];
        let bm = &STYLES[style_index("black metal").unwrap()];
        assert_eq!(dm.default, Target::Loud);
        assert_eq!(bm.default, Target::Balanced);
        assert_eq!(Target::parse("loud"), Some(Target::Loud));
        assert_eq!(Target::parse("x"), None);
    }

    #[test]
    fn genre_words_pick_the_most_specific_style() {
        let name = |g: &str| style_of_genre(g).map(|i| STYLES[i].name);
        assert_eq!(name("Funeral Doom"), Some("Funeral Doom"));
        assert_eq!(name("Doom"), Some("Doom"));
        assert_eq!(name("Atmospheric Black Metal"), Some("Black Metal"));
        assert_eq!(name("Dark Ambient"), Some("Dark Ambient"));
        assert_eq!(name("Death Industrial"), Some("Death Industrial"));
        assert_eq!(name(""), None);
        assert_eq!(name("Polka"), None);
        assert_eq!(
            style_of_preset("Grave Earth Tape").map(|i| STYLES[i].name),
            Some("Funeral Doom")
        );
        // The general styles, without taking the dark ones' words.
        assert_eq!(name("Jazz"), Some("Jazz and Classical"));
        assert_eq!(name("Indie Rock"), Some("Rock"));
        assert_eq!(name("Gothic Rock"), Some("Gothic and Darkwave"));
        assert_eq!(name("Stoner Rock"), Some("Sludge and Stoner"));
        assert_eq!(name("Neofolk"), Some("Pagan and Neofolk"));
        assert_eq!(name("Indie Folk"), Some("Acoustic and Folk"));
        assert_eq!(name("EBM"), Some("Industrial"));
        assert_eq!(name("Techno"), Some("Electronic"));
        assert_eq!(name("Hip Hop"), Some("Hip Hop"));
        assert_eq!(name("Podcast"), Some("Spoken Word and Podcast"));
        assert_eq!(name("Synth Pop"), Some("Pop and Modern"));
    }

    /// One name per style everywhere: the style's name is its preset
    /// category (what the preset menu and the Tonal page show), except
    /// Transparent, whose presets sit under "Start" and are shown as
    /// Transparent; old names still find their style.
    #[test]
    fn one_name_per_style_everywhere() {
        let cats: Vec<String> = crate::presets::factory()
            .into_iter()
            .map(|p| p.category)
            .collect();
        let mut names = std::collections::HashSet::new();
        for s in STYLES {
            assert!(names.insert(s.name.to_lowercase()), "{} twice", s.name);
            if s.name != "Transparent" {
                assert_eq!(s.name, s.category);
            }
            assert!(cats.contains(&s.category.to_string()), "{}", s.name);
            assert_eq!(style_label(s.category), s.name);
            assert_eq!(style_index(s.name), style_index(s.category));
            assert!(!s.name.contains('&') && !s.name.contains('/'), "{}", s.name);
        }
        assert_eq!(style_label("Start"), "Transparent");
        assert_eq!(style_label("Delivery"), "Delivery");
        assert_eq!(style_index("Industrial and EBM"), style_index("Industrial"));
        assert_eq!(style_index("Vintage tape"), style_index("Vintage"));
        assert_eq!(style_index("dark ambient"), style_index("Dark Ambient"));
        // Every style is listed once, the heavy group first.
        let l = listed();
        assert_eq!(l.len(), STYLES.len());
        let groups: Vec<usize> = l.iter().map(|&i| STYLES[i].group).collect();
        assert!(groups.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(STYLES[l[0]].group, HEAVY);
        assert!(GROUPS.len() == 2 && STYLES.iter().all(|s| s.group < GROUPS.len()));
        // The arrows walk the listed order and wrap.
        let first = l[0];
        let last = *l.last().unwrap();
        assert_eq!(step_style(last, 1), first);
        assert_eq!(step_style(first, -1), last);
        assert_eq!(step_style(l[3], 1), l[4]);
    }

    #[test]
    fn general_styles_and_the_album_dynamics_default() {
        let general: Vec<&str> = STYLES
            .iter()
            .filter(|s| s.group == GENERAL && s.name != "Transparent")
            .map(|s| s.name)
            .collect();
        assert_eq!(
            general,
            [
                "Rock",
                "Pop and Modern",
                "Electronic",
                "Hip Hop",
                "Acoustic and Folk",
                "Jazz and Classical",
                "Spoken Word and Podcast"
            ]
        );
        let ps = crate::presets::factory();
        for n in &general {
            let k = ps.iter().filter(|p| &p.category == n).count();
            assert_eq!(k, 3, "{n}: {k} presets");
        }
        let album: Vec<&str> = STYLES
            .iter()
            .filter(|s| s.album_dynamics)
            .map(|s| s.name)
            .collect();
        assert_eq!(
            album,
            [
                "Dark Ambient",
                "Drone",
                "Funeral Doom",
                "Jazz and Classical"
            ]
        );
    }

    #[test]
    fn bundles_set_their_deliverables() {
        let mut d = Deliver {
            folder: "/x".into(),
            ..Default::default()
        };
        Bundle::CdDdp.apply(&mut d);
        assert!(d.cd && d.ddp && d.cue && d.cd_text);
        assert!(!d.digital && !d.vinyl && !d.tape);
        assert_eq!(d.folder, "/x");
        Bundle::Lp12.apply(&mut d);
        assert!(d.vinyl && !d.cd);
        assert_eq!((d.vinyl_size, d.vinyl_rpm), (12, 33));
        Bundle::Single7.apply(&mut d);
        assert_eq!((d.vinyl_size, d.vinyl_rpm), (7, 45));
        Bundle::CassetteC60.apply(&mut d);
        assert!(d.tape && d.tape_kind == "C60" && !d.vinyl);
        Bundle::BandcampStreaming.apply(&mut d);
        assert!(d.digital && d.wav && d.flac && d.mp3 && d.adm_report);
        assert_eq!(d.digital_bits, 24);
        Bundle::SpotifyApple.apply(&mut d);
        assert!(d.digital && d.wav && !d.flac && !d.mp3);
        Bundle::Everything.apply(&mut d);
        assert!(d.digital && d.cd && d.vinyl && d.tape && d.aac && d.opus);
        for b in Bundle::ALL {
            let mut x = Deliver::default();
            b.apply(&mut x);
            assert_eq!(Bundle::detect(&x), Some(b), "{}", b.name());
            assert_eq!(Bundle::parse(b.key()), Some(b));
            assert!(!b.help().is_empty());
        }
        // A hand-made set is no bundle.
        let mut x = Deliver::default();
        Bundle::CdDdp.apply(&mut x);
        x.tape = true;
        assert_eq!(Bundle::detect(&x), None);
    }

    #[test]
    fn the_default_folder_is_recognised() {
        assert!(is_default_folder("Deliverables"));
        assert!(is_default_folder(""));
        assert!(!is_default_folder("/home/x/Out"));
        assert!(!is_default_folder(MASTERS_FOLDER));
    }
}
