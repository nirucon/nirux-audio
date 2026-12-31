//! Hover help for the controls NIRUDRUMS draws itself: one short line.
use crate::params::PARAMS;
use crate::ui::{self, Act, EntryKind, Item};
use niruaudio::gui::canvas::R;
use niruaudio::shared::Shared;

pub fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let (x, y) = (x + rect.x, y + rect.y);
    match id {
        ui::TABS => {
            const H: [&str; 4] = [
                "Choose a kit; tune and balance pieces",
                "Fifteen channels on their own outputs",
                "The virtual drummer's feel",
                "MIDI note layouts and the hi-hat",
            ];
            (0..4)
                .find(|&k| ui::tab_rect(k).contains(x, y))
                .map(|k| H[k].to_string())
        }
        ui::METERS => Some("Output levels (host outputs 1/2 to 31/32)".into()),
        _ => {
            let v = ui::view(shared);
            if v == ui::KIT_VIEW {
                if let Some(h) = ui::ds::help(x, y, shared) {
                    return Some(h);
                }
                if let Some(row) = ui::list_row(x, y) {
                    return ui::browser_entry(shared, row).map(|e| match e.kind {
                        EntryKind::Up => "Up one folder".to_string(),
                        EntryKind::Dir => "Open this folder".to_string(),
                        EntryKind::Kit(t) => format!("Load this {} kit", t.to_lowercase()),
                        EntryKind::PackKit(_) => "Load this kit of the drum pack".to_string(),
                        EntryKind::MyKit => "Load this kit you saved".to_string(),
                        EntryKind::Note => "The packs are read in the background".to_string(),
                    });
                }
            }
            let it = ui::hit_item(v, x, y)?;
            Some(match *it {
                Item::Button { act, .. } => match act {
                    Act::Source(0) => "Kits found on this computer",
                    Act::Source(_) => "Browse folders for a kit",
                    Act::Builtin => "The built-in starter kit",
                    Act::Rescan => "Look for kits again",
                    Act::OpenLibrary => "Put kit folders here",
                    Act::Places => "Your places, search, favourites",
                    Act::View(_) => "",
                }
                .to_string(),
                Item::Radio { p, label, .. } if p == crate::params::DRUMMER => match label {
                    "Tight Studio" => "Session player on a click",
                    "Live Doom" => "Heavy, behind, slow breathing time",
                    "Laid-back Goth" => "Cold and steady, the snare lags",
                    "Driving Rock" => "Hats push, fat backbeat",
                    "Sloppy Punk" => "Rushing, loose, tires fast",
                    _ => "Tribal toms, deep accents",
                }
                .to_string(),
                _ => {
                    let p = it.param()?;
                    PARAMS[p].help.to_string()
                }
            })
        }
    }
}
