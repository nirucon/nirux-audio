//! Editor settings shared by every NIRUX audio plugin:
//! `$XDG_CONFIG_HOME/nirux-audio/config.toml`.
//!
//! ```toml
//! scale = 1.25        # 0.75, 0.9, 1, 1.25, 1.5 or 2; absent: from the DPI
//! theme = "auto"      # or a NIRUX theme name such as "niru-nord"
//! animate = true      # turn the tape reels
//! auto_preview = true # file menus play a file when it is selected
//! show_hidden = false # the file browser shows hidden files
//! sort = "name"       # the file browser's order: name, date, length, size
//! sort_desc = false   # ... reversed
//! app_window = "fill" # a standalone app (NIRUMASTERLAB): "fill" the tile
//!                     # a tiling window manager gives it, or "float" at
//!                     # its own size (a dialog window)
//! cheeks = "walnut"   # wood cheeks beside each plugin's panel: "walnut",
//!                     # "ebony" or "off" (the panel itself never changes)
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
    /// File menus play the selected file (a click, the arrow keys);
    /// a double click or Enter loads it.
    pub auto_preview: bool,
    /// The file browser shows hidden files and folders.
    pub show_hidden: bool,
    /// The file browser's order ("name", "date", "length", "size").
    pub sort: String,
    pub sort_desc: bool,
    /// A standalone app's window: "fill" (default) or "float".
    pub app_window: String,
    /// Wood cheeks beside a plugin's panel: "walnut" (default), "ebony"
    /// or "off" (`super::cheeks`).
    pub cheeks: String,
    stamp: Option<SystemTime>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            scale: 1.0,
            scale_set: false,
            theme: "auto".into(),
            animate: true,
            auto_preview: true,
            show_hidden: false,
            sort: "name".into(),
            sort_desc: false,
            app_window: "fill".into(),
            cheeks: "walnut".into(),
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
    /// A standalone app floats at its own size instead of filling a tile.
    pub fn app_floats(&self) -> bool {
        self.app_window == "float"
    }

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
                    "auto_preview" => s.auto_preview = v != "false",
                    "show_hidden" => s.show_hidden = v == "true",
                    "sort" => s.sort = v,
                    "sort_desc" => s.sort_desc = v == "true",
                    "app_window" => {
                        s.app_window = if v == "float" { "float" } else { "fill" }.into()
                    }
                    "cheeks" => {
                        s.cheeks = match v.as_str() {
                            "ebony" | "off" => v,
                            _ => "walnut".into(),
                        }
                    }
                    _ => {}
                }
            }
        }
        s.stamp = stamp();
        s
    }

    pub fn save(&mut self) {
        let text = format!(
            "# NIRUX audio plugin editors (all plugins share this file)\nscale = {}\ntheme = \"{}\"\nanimate = {}\nauto_preview = {}\nshow_hidden = {}\nsort = \"{}\"\nsort_desc = {}\napp_window = \"{}\"\ncheeks = \"{}\"\n",
            self.scale,
            self.theme,
            self.animate,
            self.auto_preview,
            self.show_hidden,
            self.sort,
            self.sort_desc,
            self.app_window,
            self.cheeks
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
        let changed = fresh.scale != self.scale
            || fresh.theme != self.theme
            || fresh.animate != self.animate
            || fresh.auto_preview != self.auto_preview
            || fresh.cheeks != self.cheeks;
        let keep_scale = !fresh.scale_set;
        let old_scale = self.scale;
        *self = fresh;
        if keep_scale {
            self.scale = old_scale;
        }
        changed
    }
}
