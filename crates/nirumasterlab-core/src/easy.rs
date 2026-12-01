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
}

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
        name: "Dark ambient",
        category: "Dark Ambient",
        preset: "Abyssal Space",
        lufs: [-20.0, -17.0, -14.0],
        default: Target::Dynamic,
        mix: prior(0.0, -3.0, 10.0, 0.4),
        words: &["dark ambient", "ambient", "ritual", "soundscape"],
    },
    Style {
        name: "Drone",
        category: "Drone",
        preset: "Drone Monolith",
        lufs: [-16.0, -14.0, -12.0],
        default: Target::Dynamic,
        mix: prior(1.0, -3.0, 8.0, 0.5),
        words: &["drone"],
    },
    Style {
        name: "Dungeon synth",
        category: "Dungeon Synth",
        preset: "Dungeon Tape Hiss",
        lufs: [-18.0, -14.0, -12.0],
        default: Target::Balanced,
        mix: prior(-1.0, -3.0, 6.0, 0.6),
        words: &["dungeon", "medieval", "fantasy synth"],
    },
    Style {
        name: "Funeral doom",
        category: "Funeral Doom",
        preset: "Funeral Procession",
        lufs: [-18.0, -15.0, -12.0],
        default: Target::Balanced,
        mix: prior(2.0, -2.5, 7.0, 0.6),
        words: &["funeral"],
    },
    Style {
        name: "Doom",
        category: "Doom",
        preset: "Doom Weight",
        lufs: [-14.0, -11.0, -9.5],
        default: Target::Balanced,
        mix: prior(2.0, -2.0, 5.0, 0.7),
        words: &["doom"],
    },
    Style {
        name: "Sludge and stoner",
        category: "Sludge and Stoner",
        preset: "Sludge Swamp",
        lufs: [-13.0, -11.0, -9.5],
        default: Target::Loud,
        mix: prior(2.5, -1.5, 4.0, 0.75),
        words: &["sludge", "stoner"],
    },
    Style {
        name: "Death metal",
        category: "Death Metal",
        preset: "Death Metal Modern",
        lufs: [-13.0, -10.5, -9.0],
        default: Target::Loud,
        mix: prior(0.5, 1.0, 3.5, 0.75),
        words: &["death metal", "deathgrind", "grind"],
    },
    Style {
        name: "Black metal",
        category: "Black Metal",
        preset: "Second Wave Frost",
        lufs: [-14.0, -11.0, -9.5],
        default: Target::Balanced,
        mix: prior(-2.0, 1.5, 4.0, 0.7),
        words: &["black metal", "black"],
    },
    Style {
        name: "Death industrial",
        category: "Death Industrial",
        preset: "Rust Furnace",
        lufs: [-14.0, -11.0, -9.0],
        default: Target::Balanced,
        mix: prior(1.5, -1.0, 5.0, 0.65),
        words: &["death industrial", "power electronics", "noise"],
    },
    Style {
        name: "Industrial and EBM",
        category: "Industrial",
        preset: "Steel Pulse EBM",
        lufs: [-13.0, -10.5, -9.0],
        default: Target::Loud,
        mix: prior(1.0, 0.5, 4.0, 0.7),
        words: &["industrial", "ebm", "electro"],
    },
    Style {
        name: "Gothic and darkwave",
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
    },
    Style {
        name: "Pagan and neofolk",
        category: "Pagan and Neofolk",
        preset: "Pagan Hearth",
        lufs: [-18.0, -14.0, -12.0],
        default: Target::Balanced,
        mix: prior(-1.0, 0.0, 7.0, 0.65),
        words: &["pagan", "neofolk", "folk", "nordic"],
    },
    Style {
        name: "Vintage tape",
        category: "Vintage",
        preset: "70s Tape Warmth",
        lufs: [-16.0, -14.0, -11.0],
        default: Target::Balanced,
        mix: prior(0.0, -2.0, 6.0, 0.7),
        words: &["vintage", "70s", "80s", "retro"],
    },
    Style {
        name: "Transparent",
        category: "Start",
        preset: "Transparent Master",
        lufs: [-18.0, -14.0, -10.0],
        default: Target::Balanced,
        mix: prior(0.0, 0.0, 6.0, 0.7),
        words: &[],
    },
];

/// The style index by name (or category), case-insensitive.
pub fn style_index(name: &str) -> Option<usize> {
    let n = name.trim();
    STYLES
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(n) || s.category.eq_ignore_ascii_case(n))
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
        assert_eq!(name("Funeral Doom"), Some("Funeral doom"));
        assert_eq!(name("Doom"), Some("Doom"));
        assert_eq!(name("Atmospheric Black Metal"), Some("Black metal"));
        assert_eq!(name("Dark Ambient"), Some("Dark ambient"));
        assert_eq!(name("Death Industrial"), Some("Death industrial"));
        assert_eq!(name(""), None);
        assert_eq!(name("Jazz"), None);
        assert_eq!(
            style_of_preset("Grave Earth Tape").map(|i| STYLES[i].name),
            Some("Funeral doom")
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
