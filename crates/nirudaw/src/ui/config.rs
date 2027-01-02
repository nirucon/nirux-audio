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
    /// 1.5.1 clock: the TIME row under the bars is switched off.
    #[serde(default)]
    pub hide_time_row: bool,
    /// 1.5.1 clock: Record does not page along with the playhead.
    #[serde(default)]
    pub no_follow: bool,
    /// 1.5.1 clock: the one-time hints already shown (ui/clock.rs HINTS).
    #[serde(default)]
    pub hints_seen: Vec<String>,
    /// 1.6.2 snap: SNAP GRID/BAR/FREE, the grid, ADAPTIVE and magnetic
    /// (None: the defaults, SNAP GRID with ADAPTIVE).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap: Option<super::snap::Saved>,
    /// 1.6.3 rec: audio splits and trims do not snap to zero crossings.
    #[serde(default)]
    pub no_zero: bool,
    /// 1.11.0 tools: the commands run last from TOOLS or COMMANDS (first
    /// the latest), shown first in COMMANDS.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_cmds: Vec<String>,
    /// 1.17 session: the SESSION line (what is left) hidden in the status
    /// line (Settings > TIME: SESSION LINE).
    #[serde(default)]
    pub no_session_line: bool,
    /// 1.19 mix: the CONSOLE shows returns only by their plate, in track
    /// order (Settings > TIME: RETURNS), not right of the master.
    #[serde(default)]
    pub returns_plate: bool,
    // 1.19 editx
    /// RIPPLE OFF, TRACK or ALL in Record.
    #[serde(default, skip_serializing_if = "is_off")]
    pub ripple: crate::editx::RippleMode,
    /// COLOUR RULES (Settings > TRACKS); None: the built-in ones, empty:
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour_rules: Option<Vec<crate::editx::ColourRule>>,
}

fn is_off(m: &crate::editx::RippleMode) -> bool {
    *m == crate::editx::RippleMode::Off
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
        c.hide_time_row = true;
        c.no_follow = true;
        c.hints_seen = vec!["rec_mode_150".into()];
        let t = serde_json::to_string(&c).unwrap();
        let back: UiConfig = serde_json::from_str(&t).unwrap();
        assert_eq!(back, c);
        // An old or empty file still loads.
        let e: UiConfig = serde_json::from_str("{}").unwrap();
        assert!(e.setups.is_empty());
        // A 1.5.0 file: the TIME row on, following on, no hint seen.
        let old: UiConfig = serde_json::from_str(r#"{"lcd_time":true,"split":0.5}"#).unwrap();
        assert!(old.lcd_time && !old.hide_time_row && !old.no_follow);
        assert!(old.hints_seen.is_empty());
    }
}
