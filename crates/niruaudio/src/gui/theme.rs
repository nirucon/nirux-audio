//! Colours from the desktop: the NIRUX theme in the NIRU session, the
//! current Omarchy theme elsewhere when there is one, and Niru Noir as the
//! fallback, the same order NIRUAMP uses. The five theme colours are turned
//! into the deck's palette (chassis, LCD, LEDs, knob rings) so every NIRUX
//! audio plugin looks like the same family on every theme.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn hex(s: &str) -> Option<Rgb> {
        let s = s.trim().trim_matches('"').trim_start_matches('#');
        let s = if s.len() == 8 { &s[..6] } else { s };
        if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let n = u32::from_str_radix(s, 16).ok()?;
        Some(Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
    }

    pub fn mix(self, o: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb(f(self.0, o.0), f(self.1, o.1), f(self.2, o.2))
    }

    pub fn luma(self) -> f32 {
        (0.2126 * self.0 as f32 + 0.7152 * self.1 as f32 + 0.0722 * self.2 as f32) / 255.0
    }

    pub fn saturation(self) -> f32 {
        let mx = self.0.max(self.1).max(self.2) as f32;
        let mn = self.0.min(self.1).min(self.2) as f32;
        if mx <= 0.0 {
            0.0
        } else {
            (mx - mn) / mx
        }
    }

    pub const BLACK: Rgb = Rgb(0, 0, 0);
    pub const WHITE: Rgb = Rgb(255, 255, 255);
}

/// The five colours a NIRUX theme defines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeColors {
    pub background: Rgb,
    pub foreground: Rgb,
    pub muted: Rgb,
    pub border: Rgb,
    pub focus: Rgb,
}

pub struct Builtin {
    pub name: &'static str,
    pub label: &'static str,
    pub colors: [&'static str; 5],
}

/// The NIRUX themes (the same table as NIRUX and NIRUAMP).
pub const BUILTINS: &[Builtin] = &[
    Builtin {
        name: "niru-noir",
        label: "Niru Noir",
        colors: ["0f0f10", "e5e5e5", "a8a8a8", "2a2a2d", "5a5a60"],
    },
    Builtin {
        name: "niru-nord",
        label: "Niru Nord",
        colors: ["2e3440", "eceff4", "9aa5b1", "3b4252", "88c0d0"],
    },
    Builtin {
        name: "niru-satie",
        label: "Niru Satie",
        colors: ["141414", "dedad4", "8f8b86", "2a2724", "b08d7d"],
    },
    Builtin {
        name: "niru-carl-larsson",
        label: "Niru Carl Larsson",
        colors: ["f3ece0", "3b3228", "7d6f5f", "d8cdbb", "a63d2f"],
    },
    Builtin {
        name: "niru-forest-vigil",
        label: "Niru Forest Vigil",
        colors: ["0b100c", "d8ded2", "96a292", "2b362c", "8aa87e"],
    },
    Builtin {
        name: "niru-blood-of-urdr",
        label: "Niru Blood of Urdr",
        colors: ["120808", "e8d6cf", "b09a92", "3a1d1b", "c96050"],
    },
    Builtin {
        name: "niru-root-and-stone",
        label: "Niru Root and Stone",
        colors: ["17100b", "eadfd2", "b5a08c", "3a2a1e", "c19768"],
    },
    Builtin {
        name: "niru-blue-horizon",
        label: "Niru Blue Horizon",
        colors: ["0b1821", "dce6eb", "93a6b2", "243846", "86aec8"],
    },
    Builtin {
        name: "niru-the-norns",
        label: "Niru The Norns",
        colors: ["111110", "ece9e4", "a6a19b", "3b3936", "c9c2b9"],
    },
    Builtin {
        name: "niru-winter-nights",
        label: "Niru Winter Nights",
        colors: ["1f232b", "ead9c3", "b9aa9a", "4e5157", "d8c4aa"],
    },
];

impl Builtin {
    pub fn theme(&self) -> ThemeColors {
        let c = |i: usize| Rgb::hex(self.colors[i]).unwrap_or_default();
        ThemeColors {
            background: c(0),
            foreground: c(1),
            muted: c(2),
            border: c(3),
            focus: c(4),
        }
    }
}

pub fn builtin(name: &str) -> Option<&'static Builtin> {
    BUILTINS.iter().find(|b| b.name == name)
}

/// The deck's palette, derived from the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub light: bool,
    /// The faceplate and its shades.
    pub chassis: Rgb,
    pub chassis_hi: Rgb,
    pub chassis_lo: Rgb,
    pub panel: Rgb,
    pub inset: Rgb,
    pub edge: Rgb,
    pub text: Rgb,
    pub label: Rgb,
    pub accent: Rgb,
    /// The retro LCD.
    pub lcd_bg: Rgb,
    pub lcd_on: Rgb,
    pub lcd_dim: Rgb,
    /// LEDs.
    pub led: Rgb,
    pub led_off: Rgb,
    pub warn: Rgb,
    /// Knob caps.
    pub knob: Rgb,
    pub knob_hi: Rgb,
    /// VU faces (a warm cream tinted by the accent).
    pub vu_top: Rgb,
    pub vu_bottom: Rgb,
    pub ink: Rgb,
    pub needle_red: Rgb,
}

impl Palette {
    pub fn from_theme(t: &ThemeColors) -> Palette {
        let light = t.background.luma() > 0.55;
        // An accent that reads on the panel and has some colour: a grey
        // accent (Niru Noir) gets the NIRUX amber.
        let mut accent = t.focus;
        if accent.saturation() < 0.18 {
            accent = Rgb(232, 168, 72);
        }
        if !light && accent.luma() < 0.45 {
            accent = accent.mix(Rgb::WHITE, 0.3);
        }
        let graphite = Rgb(30, 31, 34);
        let chassis = if light {
            t.background
                .mix(Rgb::WHITE, 0.25)
                .mix(Rgb(200, 196, 188), 0.25)
        } else {
            graphite.mix(t.background, 0.45)
        };
        let text = if light {
            t.foreground
        } else {
            t.foreground.mix(Rgb::WHITE, 0.15)
        };
        let lcd_on = {
            let c = accent.mix(Rgb::WHITE, 0.25);
            if light {
                accent.mix(Rgb::WHITE, 0.15)
            } else {
                c
            }
        };
        let lcd_bg = Rgb(8, 10, 9).mix(accent, 0.07);
        Palette {
            light,
            chassis,
            chassis_hi: chassis.mix(Rgb::WHITE, if light { 0.35 } else { 0.10 }),
            chassis_lo: chassis.mix(Rgb::BLACK, if light { 0.12 } else { 0.30 }),
            panel: chassis.mix(Rgb::BLACK, if light { 0.05 } else { 0.18 }),
            inset: chassis.mix(Rgb::BLACK, if light { 0.20 } else { 0.48 }),
            edge: if light {
                t.border.mix(Rgb::BLACK, 0.15)
            } else {
                chassis.mix(Rgb::WHITE, 0.16)
            },
            text,
            label: t.muted.mix(text, if light { 0.25 } else { 0.15 }),
            accent: if light {
                accent.mix(Rgb::BLACK, 0.1)
            } else {
                accent
            },
            lcd_bg,
            lcd_on,
            lcd_dim: lcd_bg.mix(lcd_on, 0.13),
            led: accent.mix(Rgb::WHITE, 0.2),
            led_off: chassis.mix(Rgb::BLACK, 0.35).mix(accent, 0.12),
            warn: Rgb(226, 88, 64),
            knob: if light {
                Rgb(58, 56, 54)
            } else {
                Rgb(44, 45, 48).mix(t.background, 0.2)
            },
            knob_hi: if light {
                Rgb(110, 106, 100)
            } else {
                Rgb(96, 98, 102)
            },
            vu_top: Rgb(250, 236, 196).mix(accent, 0.08),
            vu_bottom: Rgb(226, 198, 138).mix(accent, 0.10),
            ink: Rgb(40, 34, 28),
            needle_red: Rgb(196, 52, 40),
        }
    }
}

/// Where the colours came from, for the settings menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub colors: ThemeColors,
    pub label: String,
    pub source: &'static str,
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/".into())
}

pub fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".config"))
}

/// `key = value` pairs of a flat TOML file; `section` limits it to one
/// table ("" is the top level).
pub fn flat_toml(text: &str, section: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name.trim().to_string();
            continue;
        }
        if current != section {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            // Strip a trailing comment outside the quotes.
            let v = if let Some(rest) = v.strip_prefix('"') {
                rest.split('"').next().unwrap_or("").to_string()
            } else {
                v.split('#').next().unwrap_or("").trim().to_string()
            };
            out.push((k.trim().trim_matches('"').to_string(), v));
        }
    }
    out
}

fn get<'a>(pairs: &'a [(String, String)], keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| pairs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str()))
}

/// True inside the NIRU session (NIRUWM), from the session environment.
fn niru_session() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let session = std::env::var("DESKTOP_SESSION").unwrap_or_default();
    desktop
        .split(':')
        .any(|d| d.eq_ignore_ascii_case("niru") || d.eq_ignore_ascii_case("niruwm"))
        || session.eq_ignore_ascii_case("niruwm")
        || session.ends_with("/niruwm")
}

fn omarchy_dir() -> Option<PathBuf> {
    [
        home().join(".local/state/omarchy/current/theme"),
        home().join(".local/state/omarchy/current"),
        config_home().join("omarchy/current/theme"),
    ]
    .into_iter()
    .find(|d| d.join("colors.toml").is_file())
}

fn read_omarchy(dir: &Path) -> Option<Resolved> {
    let text = fs::read_to_string(dir.join("colors.toml")).ok()?;
    let p = flat_toml(&text, "");
    let bg = Rgb::hex(get(&p, &["background"])?)?;
    let fg = Rgb::hex(get(&p, &["foreground"])?)?;
    let focus = get(&p, &["accent", "blue", "color4"])
        .and_then(Rgb::hex)
        .unwrap_or(fg.mix(bg, 0.35));
    let muted = get(&p, &["dark_foreground", "muted", "color8", "bright_black"])
        .and_then(Rgb::hex)
        .unwrap_or(fg.mix(bg, 0.38));
    let border = get(&p, &["selection", "lighter_background", "color8"])
        .and_then(Rgb::hex)
        .unwrap_or(bg.mix(fg, 0.16));
    let name = [
        Some(dir.join("theme.name")),
        dir.parent().map(|p| p.join("theme.name")),
    ]
    .into_iter()
    .flatten()
    .find_map(|p| fs::read_to_string(p).ok())
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
    .unwrap_or_else(|| "Omarchy".into());
    Some(Resolved {
        colors: ThemeColors {
            background: bg,
            foreground: fg,
            muted,
            border,
            focus,
        },
        label: name,
        source: "Omarchy",
    })
}

fn niruwm_dir() -> PathBuf {
    config_home().join("niruwm")
}

/// The NIRUX theme by name: a user theme file wins over the builtin.
pub fn read_nirux(name: &str) -> Option<Resolved> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let custom = niruwm_dir().join("themes").join(format!("{name}.toml"));
    let mut resolved = if let Ok(text) = fs::read_to_string(&custom) {
        let p = flat_toml(&text, "");
        let c = |k: &str| get(&p, &[k]).and_then(Rgb::hex);
        Resolved {
            colors: ThemeColors {
                background: c("background")?,
                foreground: c("foreground")?,
                muted: c("muted")?,
                border: c("border")?,
                focus: c("focus")?,
            },
            label: get(&p, &["name"]).unwrap_or(name).to_string(),
            source: "NIRUX",
        }
    } else {
        let b = builtin(name)?;
        Resolved {
            colors: b.theme(),
            label: b.label.to_string(),
            source: "NIRUX",
        }
    };
    // The appearance contract may override semantic colours.
    if let Ok(text) = fs::read_to_string(niruwm_dir().join("appearance.toml")) {
        if flat_toml(&text, "")
            .iter()
            .any(|(k, v)| k == "schema" && v == "1")
        {
            let p = flat_toml(&text, "colors");
            let c = &mut resolved.colors;
            for (key, slot) in [
                ("background", &mut c.background),
                ("foreground", &mut c.foreground),
                ("muted", &mut c.muted),
                ("border", &mut c.border),
                ("focus", &mut c.focus),
            ] {
                if let Some(v) = get(&p, &[key]).and_then(Rgb::hex) {
                    *slot = v;
                }
            }
        }
    }
    Some(resolved)
}

fn nirux_configured() -> Option<String> {
    let text = fs::read_to_string(niruwm_dir().join("config.toml")).ok()?;
    get(&flat_toml(&text, ""), &["theme"]).map(str::to_string)
}

/// The colours to use. `choice` is the editor setting: "auto" or a NIRUX
/// theme name.
pub fn resolve(choice: &str) -> Resolved {
    if choice != "auto" {
        if let Some(r) = read_nirux(choice) {
            return r;
        }
    }
    let nirux = nirux_configured();
    if niru_session() || omarchy_dir().is_none() {
        if let Some(r) = nirux.as_deref().and_then(read_nirux) {
            return r;
        }
    }
    if let Some(r) = omarchy_dir().as_deref().and_then(read_omarchy) {
        return r;
    }
    if let Some(r) = nirux.as_deref().and_then(read_nirux) {
        return r;
    }
    let b = &BUILTINS[0];
    Resolved {
        colors: b.theme(),
        label: b.label.into(),
        source: "default",
    }
}

/// Modification times of the files the theme comes from, to notice a
/// theme change cheaply (a few `stat` calls per second at most).
pub fn stamp() -> Vec<Option<SystemTime>> {
    let mut paths = vec![
        niruwm_dir().join("config.toml"),
        niruwm_dir().join("appearance.toml"),
    ];
    if let Some(name) = nirux_configured() {
        paths.push(niruwm_dir().join("themes").join(format!("{name}.toml")));
    }
    for d in [
        home().join(".local/state/omarchy/current/theme"),
        home().join(".local/state/omarchy/current"),
        config_home().join("omarchy/current/theme"),
    ] {
        paths.push(d.join("colors.toml"));
        paths.push(d.join("theme.name"));
    }
    paths
        .iter()
        .map(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_toml_reads_sections_and_comments() {
        let t = "theme = \"niru-nord\" # the theme\n[colors]\nfocus = \"#88c0d0\"\n[other]\nfocus = 1\n";
        assert_eq!(get(&flat_toml(t, ""), &["theme"]), Some("niru-nord"));
        assert_eq!(get(&flat_toml(t, "colors"), &["focus"]), Some("#88c0d0"));
    }

    #[test]
    fn every_builtin_makes_a_readable_palette() {
        for b in BUILTINS {
            let p = Palette::from_theme(&b.theme());
            let contrast = (p.text.luma() - p.chassis.luma()).abs();
            assert!(contrast > 0.4, "{}: text on chassis {contrast}", b.name);
            assert!(p.lcd_on.luma() - p.lcd_bg.luma() > 0.3, "{}: lcd", b.name);
            assert!(
                p.accent.saturation() > 0.15,
                "{}: accent has colour",
                b.name
            );
        }
        assert!(Palette::from_theme(&builtin("niru-carl-larsson").unwrap().theme()).light);
    }
}
