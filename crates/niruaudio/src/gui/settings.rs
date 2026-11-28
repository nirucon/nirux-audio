//! Editor settings shared by every NIRUX audio plugin:
//! `$XDG_CONFIG_HOME/nirux-audio/config.toml`.
//!
//! ```toml
//! scale = 1.25        # 0.75, 0.9, 1, 1.25, 1.5 or 2; absent: from the DPI
//! theme = "auto"      # or a NIRUX theme name such as "niru-nord"
//! animate = true      # turn the tape reels
//! ```
use super::theme::{config_home, flat_toml};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub scale: f32,
    /// Whether `scale` came from the file (otherwise it follows the DPI).
    pub scale_set: bool,
    pub theme: String,
    pub animate: bool,
    stamp: Option<SystemTime>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            scale: 1.0,
            scale_set: false,
            theme: "auto".into(),
            animate: true,
            stamp: None,
        }
    }
}

pub fn path() -> PathBuf {
    config_home().join("nirux-audio/config.toml")
}

fn stamp() -> Option<SystemTime> {
    fs::metadata(path()).and_then(|m| m.modified()).ok()
}

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings::default();
        if let Ok(text) = fs::read_to_string(path()) {
            for (k, v) in flat_toml(&text, "") {
                match k.as_str() {
                    "scale" => {
                        if let Ok(x) = v.parse::<f32>() {
                            if (0.75..=3.0).contains(&x) {
                                s.scale = x;
                                s.scale_set = true;
                            }
                        }
                    }
                    "theme" => {
                        if !v.is_empty() {
                            s.theme = v;
                        }
                    }
                    "animate" => s.animate = v != "false",
                    _ => {}
                }
            }
        }
        s.stamp = stamp();
        s
    }

    pub fn save(&mut self) {
        let text = format!(
            "# NIRUX audio plugin editors (all plugins share this file)\nscale = {}\ntheme = \"{}\"\nanimate = {}\n",
            self.scale, self.theme, self.animate
        );
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let tmp = p.with_extension("tmp");
        if fs::write(&tmp, text).is_ok() && fs::rename(&tmp, &p).is_ok() {
            self.scale_set = true;
            self.stamp = stamp();
        }
    }

    /// Re-read when another plugin window changed the file.
    pub fn reload_if_changed(&mut self) -> bool {
        let st = stamp();
        if st == self.stamp {
            return false;
        }
        let fresh = Settings::load();
        let changed =
            fresh.scale != self.scale || fresh.theme != self.theme || fresh.animate != self.animate;
        let keep_scale = !fresh.scale_set;
        let old_scale = self.scale;
        *self = fresh;
        if keep_scale {
            self.scale = old_scale;
        }
        changed
    }
}
