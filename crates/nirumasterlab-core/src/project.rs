//! Projects: an album (or a single), its tracks, the master settings and
//! the deliverables, saved as human-readable TOML (`.nmlab`) with paths
//! relative to the project file where possible, so a project folder can
//! be moved or copied to another machine.
use crate::params::{self, PARAMS};
use crate::toml::{self, num, quote};
use std::path::{Component, Path, PathBuf};

pub const EXT: &str = "nmlab";
pub const FORMAT: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Album {
    pub title: String,
    pub artist: String,
    pub genre: String,
    pub year: String,
    /// UPC or EAN (13 digits) for the CD and the digital release.
    pub upc: String,
    pub copyright: String,
    pub comment: String,
    /// A front cover (JPEG or PNG) for FLAC and MP3 files.
    pub cover: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// The mix file as written in the project (relative or absolute).
    pub file: String,
    pub title: String,
    pub artist: String,
    pub composer: String,
    pub isrc: String,
    /// Track chain: gain into the chain, level relative to the album
    /// target (LU, Track mode), tilt, low and air (dB).
    pub trim: f32,
    pub offset: f32,
    pub tilt: f32,
    pub low: f32,
    pub air: f32,
    /// Silence before the track (seconds; the pregap on a CD).
    pub gap: f64,
    /// Overlap with the previous track (seconds, equal power).
    pub crossfade: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Edit points in the mix file (seconds; end 0 = to the end).
    pub start: f64,
    pub end: f64,
    /// CD index marks inside the track (seconds after its start).
    pub indexes: Vec<f64>,
    /// Vinyl or tape side ("A", "B", ...); empty: placed automatically.
    pub side: String,
}

impl Default for Track {
    fn default() -> Self {
        Track {
            file: String::new(),
            title: String::new(),
            artist: String::new(),
            composer: String::new(),
            isrc: String::new(),
            trim: 0.0,
            offset: 0.0,
            tilt: 0.0,
            low: 0.0,
            air: 0.0,
            gap: 2.0,
            crossfade: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            start: 0.0,
            end: 0.0,
            indexes: Vec::new(),
            side: String::new(),
        }
    }
}

impl Track {
    pub fn tone(&self) -> crate::chain::TrackTone {
        crate::chain::TrackTone {
            trim_db: self.trim,
            tilt_db: self.tilt,
            low_db: self.low,
            air_db: self.air,
        }
    }

    /// The name to show: the title, else the file name without extension.
    pub fn name(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.clone();
        }
        Path::new(&self.file)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Deliver {
    /// The output folder (relative to the project file).
    pub folder: String,
    pub digital: bool,
    pub digital_rate: u32,
    pub digital_bits: u32,
    pub wav: bool,
    pub flac: bool,
    pub mp3: bool,
    /// "V0" or "320".
    pub mp3_mode: String,
    /// True-peak ceiling for digital (dBTP); 0: automatic (-1, or -2 for
    /// masters louder than -10 LUFS).
    pub digital_ceiling: f32,
    pub cd: bool,
    pub ddp: bool,
    pub cue: bool,
    pub cd_text: bool,
    /// CD ceiling (dBTP).
    pub cd_ceiling: f32,
    pub vinyl: bool,
    /// 7, 10 or 12 inch.
    pub vinyl_size: u32,
    /// 33 or 45.
    pub vinyl_rpm: u32,
    pub tape: bool,
    /// "C46", "C60", "C90", "Reel 15 ips", "Reel 7.5 ips".
    pub tape_kind: String,
    /// The level of 0 VU in dBFS for the reference tones.
    pub tape_zero_vu: f32,
    pub tape_tones: bool,
}

impl Default for Deliver {
    fn default() -> Self {
        Deliver {
            folder: "Deliverables".into(),
            digital: true,
            digital_rate: 48000,
            digital_bits: 24,
            wav: true,
            flac: true,
            mp3: true,
            mp3_mode: "V0".into(),
            digital_ceiling: 0.0,
            cd: true,
            ddp: true,
            cue: true,
            cd_text: true,
            cd_ceiling: -0.5,
            vinyl: false,
            vinyl_size: 12,
            vinyl_rpm: 33,
            tape: false,
            tape_kind: "C60".into(),
            tape_zero_vu: -18.0,
            tape_tones: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// Where the project lives (None until saved).
    pub path: Option<PathBuf>,
    pub album: Album,
    /// The album chain: one value per parameter.
    pub master: Vec<f32>,
    /// The preset the master settings came from.
    pub preset: String,
    pub tracks: Vec<Track>,
    /// Reference tracks for A/B (files).
    pub references: Vec<String>,
    pub deliver: Deliver,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            path: None,
            album: Album::default(),
            master: params::defaults(),
            preset: String::new(),
            tracks: Vec::new(),
            references: Vec::new(),
            deliver: Deliver::default(),
        }
    }
}

/// `path` relative to `base` when they share a root ("../Mixes/a.wav"),
/// else absolute.
pub fn relative(path: &Path, base: &Path) -> String {
    let p: Vec<Component> = path.components().collect();
    let b: Vec<Component> = base.components().collect();
    if p.first() != b.first() || !path.is_absolute() {
        return path.to_string_lossy().to_string();
    }
    let common = p.iter().zip(b.iter()).take_while(|(a, b)| a == b).count();
    // Only climb a little: far away files keep their absolute path.
    if b.len() - common > 3 {
        return path.to_string_lossy().to_string();
    }
    let mut out = PathBuf::new();
    for _ in common..b.len() {
        out.push("..");
    }
    for c in &p[common..] {
        out.push(c.as_os_str());
    }
    out.to_string_lossy().to_string()
}

impl Project {
    /// The folder relative paths start from.
    pub fn base(&self) -> PathBuf {
        self.path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
    }

    /// A path from the project as an absolute path (`~/` works too).
    pub fn resolve(&self, p: &str) -> PathBuf {
        if p.is_empty() {
            return PathBuf::new();
        }
        if let Some(rest) = p.strip_prefix("~/") {
            if let Some(h) = std::env::var_os("HOME") {
                return PathBuf::from(h).join(rest);
            }
        }
        let path = Path::new(p);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.base().join(path)
        }
    }

    pub fn track_path(&self, i: usize) -> PathBuf {
        self.tracks
            .get(i)
            .map(|t| self.resolve(&t.file))
            .unwrap_or_default()
    }

    /// The deliverables folder.
    pub fn out_dir(&self) -> PathBuf {
        self.resolve(&self.deliver.folder)
    }

    /// The text of the project file.
    pub fn to_toml(&self) -> String {
        let base = self.base();
        let rel = |p: &str| -> String {
            if p.is_empty() {
                return String::new();
            }
            let abs = self.resolve(p);
            relative(&abs, &base)
        };
        let mut o = String::new();
        o.push_str("# NIRUMASTERLAB project. Plain TOML: safe to edit by hand.\n");
        o.push_str(&format!("format = {FORMAT}\n"));
        let a = &self.album;
        o.push_str("\n[album]\n");
        for (k, v) in [
            ("title", &a.title),
            ("artist", &a.artist),
            ("genre", &a.genre),
            ("year", &a.year),
            ("upc", &a.upc),
            ("copyright", &a.copyright),
            ("comment", &a.comment),
        ] {
            o.push_str(&format!("{k} = {}\n", quote(v)));
        }
        o.push_str(&format!("cover = {}\n", quote(&rel(&a.cover))));
        o.push_str("\n# The album chain: the same keys as a NIRUMASTERLAB preset.\n[master]\n");
        o.push_str(&format!("preset = {}\n", quote(&self.preset)));
        for (i, p) in PARAMS.iter().enumerate() {
            let v = self.master.get(i).copied().unwrap_or(p.default);
            o.push_str(&format!("{} = {}\n", p.key, num(p.sanitize(v) as f64)));
        }
        let d = &self.deliver;
        o.push_str("\n[deliver]\n");
        o.push_str(&format!("folder = {}\n", quote(&rel(&d.folder))));
        let b = |x: bool| if x { "true" } else { "false" };
        o.push_str(&format!(
            "digital = {}\ndigital_rate = {}\ndigital_bits = {}\nwav = {}\nflac = {}\nmp3 = {}\nmp3_mode = {}\ndigital_ceiling = {}\n",
            b(d.digital),
            d.digital_rate,
            d.digital_bits,
            b(d.wav),
            b(d.flac),
            b(d.mp3),
            quote(&d.mp3_mode),
            num(d.digital_ceiling as f64)
        ));
        o.push_str(&format!(
            "cd = {}\nddp = {}\ncue = {}\ncd_text = {}\ncd_ceiling = {}\n",
            b(d.cd),
            b(d.ddp),
            b(d.cue),
            b(d.cd_text),
            num(d.cd_ceiling as f64)
        ));
        o.push_str(&format!(
            "vinyl = {}\nvinyl_size = {}\nvinyl_rpm = {}\n",
            b(d.vinyl),
            d.vinyl_size,
            d.vinyl_rpm
        ));
        o.push_str(&format!(
            "tape = {}\ntape_kind = {}\ntape_zero_vu = {}\ntape_tones = {}\n",
            b(d.tape),
            quote(&d.tape_kind),
            num(d.tape_zero_vu as f64),
            b(d.tape_tones)
        ));
        for t in &self.tracks {
            o.push_str("\n[[track]]\n");
            o.push_str(&format!("file = {}\n", quote(&rel(&t.file))));
            for (k, v) in [
                ("title", &t.title),
                ("artist", &t.artist),
                ("composer", &t.composer),
                ("isrc", &t.isrc),
                ("side", &t.side),
            ] {
                if !v.is_empty() {
                    o.push_str(&format!("{k} = {}\n", quote(v)));
                }
            }
            for (k, v, def) in [
                ("trim", t.trim as f64, 0.0),
                ("offset", t.offset as f64, 0.0),
                ("tilt", t.tilt as f64, 0.0),
                ("low", t.low as f64, 0.0),
                ("air", t.air as f64, 0.0),
                ("gap", t.gap, f64::NAN),
                ("crossfade", t.crossfade, 0.0),
                ("fade_in", t.fade_in, 0.0),
                ("fade_out", t.fade_out, 0.0),
                ("start", t.start, 0.0),
                ("end", t.end, 0.0),
            ] {
                if v != def {
                    o.push_str(&format!("{k} = {}\n", num(v)));
                }
            }
            if !t.indexes.is_empty() {
                o.push_str(&format!("indexes = {}\n", toml::nums(&t.indexes)));
            }
        }
        for r in &self.references {
            o.push_str("\n[[reference]]\n");
            o.push_str(&format!("file = {}\n", quote(&rel(r))));
        }
        o
    }

    /// Read a project; `path` is where it was read from (for relative paths).
    pub fn from_toml(text: &str, path: Option<&Path>) -> Result<Project, String> {
        let doc = toml::parse(text)?;
        let top = doc.table("").cloned().unwrap_or_default();
        let format = top.num("format", 1.0) as u32;
        if format > FORMAT {
            return Err(format!(
                "this project was saved by a newer NIRUMASTERLAB (format {format})"
            ));
        }
        let mut p = Project {
            path: path.map(Path::to_path_buf),
            ..Default::default()
        };
        if let Some(a) = doc.table("album") {
            p.album = Album {
                title: a.str("title"),
                artist: a.str("artist"),
                genre: a.str("genre"),
                year: match a.get("year") {
                    Some(toml::Value::Num(n)) => format!("{}", *n as i64),
                    _ => a.str("year"),
                },
                upc: a.str("upc"),
                copyright: a.str("copyright"),
                comment: a.str("comment"),
                cover: a.str("cover"),
            };
        }
        if let Some(m) = doc.table("master") {
            p.preset = m.str("preset");
            for (i, info) in PARAMS.iter().enumerate() {
                match m.get(info.key) {
                    Some(toml::Value::Num(v)) => p.master[i] = info.sanitize(*v as f32),
                    Some(toml::Value::Str(s)) => {
                        if let Some(v) = info.parse(s) {
                            p.master[i] = v;
                        }
                    }
                    Some(toml::Value::Bool(b)) => p.master[i] = *b as u8 as f32,
                    _ => {}
                }
            }
        }
        if let Some(d) = doc.table("deliver") {
            let def = Deliver::default();
            p.deliver = Deliver {
                folder: if d.str("folder").is_empty() {
                    def.folder.clone()
                } else {
                    d.str("folder")
                },
                digital: d.bool("digital", def.digital),
                digital_rate: d.num("digital_rate", def.digital_rate as f64) as u32,
                digital_bits: d.num("digital_bits", def.digital_bits as f64) as u32,
                wav: d.bool("wav", def.wav),
                flac: d.bool("flac", def.flac),
                mp3: d.bool("mp3", def.mp3),
                mp3_mode: if d.str("mp3_mode").is_empty() {
                    def.mp3_mode.clone()
                } else {
                    d.str("mp3_mode")
                },
                digital_ceiling: d.num("digital_ceiling", def.digital_ceiling as f64) as f32,
                cd: d.bool("cd", def.cd),
                ddp: d.bool("ddp", def.ddp),
                cue: d.bool("cue", def.cue),
                cd_text: d.bool("cd_text", def.cd_text),
                cd_ceiling: d.num("cd_ceiling", def.cd_ceiling as f64) as f32,
                vinyl: d.bool("vinyl", def.vinyl),
                vinyl_size: d.num("vinyl_size", def.vinyl_size as f64) as u32,
                vinyl_rpm: d.num("vinyl_rpm", def.vinyl_rpm as f64) as u32,
                tape: d.bool("tape", def.tape),
                tape_kind: if d.str("tape_kind").is_empty() {
                    def.tape_kind.clone()
                } else {
                    d.str("tape_kind")
                },
                tape_zero_vu: d.num("tape_zero_vu", def.tape_zero_vu as f64) as f32,
                tape_tones: d.bool("tape_tones", def.tape_tones),
            };
        }
        for t in doc.array("track") {
            let def = Track::default();
            p.tracks.push(Track {
                file: t.str("file"),
                title: t.str("title"),
                artist: t.str("artist"),
                composer: t.str("composer"),
                isrc: t.str("isrc"),
                trim: t.num("trim", 0.0) as f32,
                offset: t.num("offset", 0.0) as f32,
                tilt: t.num("tilt", 0.0) as f32,
                low: t.num("low", 0.0) as f32,
                air: t.num("air", 0.0) as f32,
                gap: t.num("gap", def.gap).max(0.0),
                crossfade: t.num("crossfade", 0.0).max(0.0),
                fade_in: t.num("fade_in", 0.0).max(0.0),
                fade_out: t.num("fade_out", 0.0).max(0.0),
                start: t.num("start", 0.0).max(0.0),
                end: t.num("end", 0.0).max(0.0),
                indexes: t.nums("indexes"),
                side: t.str("side"),
            });
        }
        for r in doc.array("reference") {
            let f = r.str("file");
            if !f.is_empty() {
                p.references.push(f);
            }
        }
        Ok(p)
    }

    pub fn load(path: &Path) -> Result<Project, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        };
        Project::from_toml(&text, Some(&abs))
    }

    /// Save to `path` (atomically), making stored paths relative to it.
    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        // Resolve every path against the old location first.
        let abs_tracks: Vec<PathBuf> = (0..self.tracks.len()).map(|i| self.track_path(i)).collect();
        let abs_refs: Vec<PathBuf> = self.references.iter().map(|r| self.resolve(r)).collect();
        let cover = if self.album.cover.is_empty() {
            None
        } else {
            Some(self.resolve(&self.album.cover))
        };
        // A relative output folder of a project never saved stays relative
        // to wherever the project is saved.
        let folder = if self.path.is_none() && Path::new(&self.deliver.folder).is_relative() {
            PathBuf::from(&self.deliver.folder)
        } else {
            self.out_dir()
        };
        self.path = Some(path.to_path_buf());
        for (t, a) in self.tracks.iter_mut().zip(abs_tracks) {
            t.file = a.to_string_lossy().to_string();
        }
        self.references = abs_refs
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        if let Some(c) = cover {
            self.album.cover = c.to_string_lossy().to_string();
        }
        self.deliver.folder = if folder.is_absolute() {
            folder.to_string_lossy().to_string()
        } else {
            path.parent()
                .unwrap_or(Path::new("."))
                .join(&folder)
                .to_string_lossy()
                .to_string()
        };
        let text = self.to_toml();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("nmlab.part");
        std::fs::write(&tmp, &text).map_err(|e| format!("cannot write: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("cannot write: {e}"))?;
        // Keep the in-memory paths as written (relative).
        if let Ok(p) = Project::from_toml(&text, Some(path)) {
            self.tracks = p.tracks;
            self.references = p.references;
            self.album.cover = p.album.cover;
            self.deliver.folder = p.deliver.folder;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_round_trip_with_relative_paths() {
        let dir = std::env::temp_dir().join(format!("nmlab-proj-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Mixes")).unwrap();
        let mut p = Project::default();
        p.album.title = "Ashes \"of\" the Moor".into();
        p.album.year = "2026".into();
        p.album.upc = "0123456789012".into();
        p.master[params::LOUDNESS] = -16.0;
        p.master[params::TAPE] = 35.0;
        p.preset = "Funeral Doom Slow".into();
        p.tracks.push(Track {
            file: dir.join("Mixes/01 Intro.wav").to_string_lossy().to_string(),
            title: "Intro".into(),
            isrc: "SEABC2600001".into(),
            offset: -3.0,
            gap: 0.0,
            indexes: vec![12.5],
            ..Default::default()
        });
        p.tracks.push(Track {
            file: "/elsewhere/far/away/deep/b.flac".into(),
            crossfade: 1.5,
            side: "B".into(),
            ..Default::default()
        });
        p.references
            .push(dir.join("ref.wav").to_string_lossy().to_string());
        let file = dir.join("Album").join("album.nmlab");
        p.save(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("file = \"../Mixes/01 Intro.wav\""), "{text}");
        assert!(text.contains("/elsewhere/far/away/deep/b.flac"));
        let q = Project::load(&file).unwrap();
        assert_eq!(q.album, p.album);
        assert_eq!(q.master, p.master);
        assert_eq!(q.tracks, p.tracks);
        assert_eq!(q.deliver, p.deliver);
        assert_eq!(q.track_path(0), dir.join("Album/../Mixes/01 Intro.wav"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hand_written_projects_load() {
        let text = r#"
[album]
title = "Hand"
year = 1994
[master]
loudness = -12
warmth_kind = "Transformer"
dc_block = false
[[track]]
file = "/x/a.wav"
"#;
        let p = Project::from_toml(text, None).unwrap();
        assert_eq!(p.album.year, "1994");
        assert_eq!(p.master[params::LOUDNESS], -12.0);
        assert_eq!(p.master[params::WARMTH_KIND], 2.0);
        assert_eq!(p.master[params::DC_BLOCK], 0.0);
        assert_eq!(p.tracks[0].gap, 2.0);
        assert!(Project::from_toml("format = 9\n", None).is_err());
    }
}
