//! The UI's own settings: `<config>/ui.json` (`$NIRUDAW_CONFIG` or
//! `~/.config/nirudaw`): where detached views go per screen setup, and a
//! few display choices.
use super::view::ViewId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A detached view's window: on which monitor, where on it (root pixels
/// relative to the monitor) and how big.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub view: ViewId,
    pub monitor: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiConfig {
    /// Detached views per screen setup (`win::setup_key`).
    #[serde(default)]
    pub setups: BTreeMap<String, Vec<Placement>>,
    /// The position LCD shows time (m:ss.mmm) instead of bars.
    #[serde(default)]
    pub lcd_time: bool,
    /// The share of the Record view the Edit split takes (0.2..0.8).
    #[serde(default)]
    pub split: Option<f32>,
    /// The Mix view's look per screen setup (`win::setup_key`).
    #[serde(default)]
    pub mix_modes: BTreeMap<String, super::mix::MixMode>,
}

pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("NIRUDAW_CONFIG") {
        return PathBuf::from(d);
    }
    niruaudio::gui::theme::config_home().join("nirudaw")
}

impl UiConfig {
    pub fn load() -> UiConfig {
        std::fs::read_to_string(dir().join("ui.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Write atomically (a temporary file renamed over the old one).
    pub fn save(&self) -> Result<(), String> {
        let d = dir();
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = d.join("ui.json.part");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, d.join("ui.json")).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placements_survive_json() {
        let mut c = UiConfig::default();
        c.setups.insert(
            "eDP-1:1366x768+0+0".into(),
            vec![Placement {
                view: ViewId::Mix,
                monitor: "HDMI-1".into(),
                x: 10,
                y: 20,
                w: 800,
                h: 600,
            }],
        );
        c.lcd_time = true;
        let t = serde_json::to_string(&c).unwrap();
        let back: UiConfig = serde_json::from_str(&t).unwrap();
        assert_eq!(back, c);
        // An old or empty file still loads.
        let e: UiConfig = serde_json::from_str("{}").unwrap();
        assert!(e.setups.is_empty());
    }
}
