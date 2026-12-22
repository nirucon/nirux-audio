//! Presets as the track headers and the preset list show them: the
//! preset a plugin's state names, the plugin's presets (factory and the
//! user's, cached for a few seconds so the headers draw without reading
//! the disk), stepping to the previous or next one, and the favorites and
//! recent lists the plugins' own windows keep (the same files).
use crate::plugins::{Entry, PresetItem};
use niruaudio::browser::{self, NameList};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The user's presets are read again after this long.
const FRESH: Duration = Duration::from_secs(5);

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(HashMap::new());
}

/// The presets of a plugin (factory first, then the user's).
pub fn list(e: &'static Entry) -> Rc<Vec<PresetItem>> {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((at, l)) = c.get(e.slug) {
            if at.elapsed() < FRESH {
                return l.clone();
            }
        }
        let l = Rc::new(e.preset_items());
        c.insert(e.slug, (Instant::now(), l.clone()));
        l
    })
}

/// Read the user's presets again at the next `list` (the list opened).
pub fn refresh(e: &'static Entry) {
    CACHE.with(|c| {
        c.borrow_mut().remove(e.slug);
    });
}

thread_local! {
    static VARY: std::cell::Cell<(f32, u32)> = const { std::cell::Cell::new((0.2, 1)) };
}

/// How much a preset variation moves (0..1, 20 % at first).
pub fn vary_amount() -> f32 {
    VARY.with(|v| v.get().0)
}

/// Change the variation amount by `d` (steps of 5 %): the new amount.
pub fn vary_amount_step(d: i32) -> f32 {
    VARY.with(|v| {
        let (a, s) = v.get();
        let a = ((a + 0.05 * d as f32) * 20.0).round() / 20.0;
        let a = a.clamp(0.05, 1.0);
        v.set((a, s));
        a
    })
}

/// The message that varies slot `slot` once more (a new seed each time).
pub fn vary_msg(slot: u32) -> crate::ipc::ToEngine {
    VARY.with(|v| {
        let (a, s) = v.get();
        v.set((a, s.wrapping_add(1)));
        crate::ipc::ToEngine::VaryPreset {
            slot,
            amount: a,
            seed: s.wrapping_mul(2_654_435_761),
        }
    })
}

/// Each plugin's list and when it was read.
type Cache = HashMap<&'static str, (Instant, Rc<Vec<PresetItem>>)>;

/// The preset a state text names, and whether the sound was changed
/// since it was loaded ("Init" for an empty state: the defaults).
pub fn state_preset(state: &str) -> (String, bool) {
    let mut name = None;
    let mut modified = false;
    for line in state.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            break;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        let v = v.strip_prefix('"').unwrap_or(v);
        let v = v.strip_suffix('"').unwrap_or(v);
        match k.trim() {
            "preset" => name = Some(v.replace("\\\"", "\"").replace("\\\\", "\\")),
            "modified" => modified = v == "1",
            _ => {}
        }
    }
    (name.unwrap_or_else(|| "Init".into()), modified)
}

/// The preset `d` places from `current` in `names`, wrapping around; the
/// first (or the last, going back) when `current` is not there.
pub fn step(names: &[&str], current: &str, d: i32) -> Option<String> {
    browser::step(names, current, d).map(str::to_string)
}

/// The preset after (or before) the one `state` names among every preset
/// of the plugin.
pub fn next(e: &'static Entry, state: &str, d: i32) -> Option<String> {
    let l = list(e);
    let names: Vec<&str> = l.iter().map(|p| p.name.as_str()).collect();
    step(&names, &state_preset(state).0, d)
}

/// The plugin the track header's chip and preset field are for: the
/// instrument, or the first effect of an audio track or bus.
pub fn track_slot(t: &crate::model::Track) -> Option<&crate::model::Slot> {
    t.instrument.as_ref().or(t.fx.first())
}

/// The message that steps `slot`'s preset by `d` (None: no presets).
pub fn step_msg(slot: &crate::model::Slot, d: i32) -> Option<(crate::ipc::ToEngine, String)> {
    let e = crate::plugins::find(&slot.plugin)?;
    let name = next(e, &slot.state, d)?;
    Some((
        crate::ipc::ToEngine::Preset {
            slot: slot.id,
            name: name.clone(),
        },
        name,
    ))
}

/// The favorites of a plugin (shared with its window).
pub fn favorites(slug: &str) -> NameList {
    NameList::load(Some(browser::favorites_path(slug)))
}

/// The presets loaded lately (shared with its window).
pub fn recent(slug: &str) -> NameList {
    NameList::load(Some(browser::recent_path(slug)))
}

/// The rows of the preset list: favorites (starred), the recent ones,
/// then every preset (by category), filtered by `query`. (name, category
/// or section, favorite).
pub fn rows(
    items: &[PresetItem],
    fav: &NameList,
    rec: &NameList,
    query: &str,
) -> Vec<(String, String, bool)> {
    let words = browser::query_words(query);
    let hit = |p: &PresetItem| {
        words.is_empty()
            || browser::matches(&words, &format!("{} {}", p.name, p.category).to_lowercase())
    };
    let mut out = Vec::new();
    if words.is_empty() {
        for n in &fav.names {
            if items.iter().any(|p| &p.name == n) {
                out.push((n.clone(), "FAVORITE".into(), true));
            }
        }
        for n in rec.names.iter().take(browser::RECENT) {
            if items.iter().any(|p| &p.name == n) && !fav.contains(n) {
                out.push((n.clone(), "RECENT".into(), false));
            }
        }
    }
    for p in items.iter().filter(|p| hit(p)) {
        out.push((p.name.clone(), p.category.clone(), fav.contains(&p.name)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepping_wraps_and_starts_at_an_end() {
        let n = ["A", "B", "C"];
        assert_eq!(step(&n, "B", 1).as_deref(), Some("C"));
        assert_eq!(step(&n, "C", 1).as_deref(), Some("A"));
        assert_eq!(step(&n, "A", -1).as_deref(), Some("C"));
        assert_eq!(step(&n, "x", 1).as_deref(), Some("A"));
        assert_eq!(step(&n, "x", -1).as_deref(), Some("C"));
        assert_eq!(step(&[], "x", 1), None);
    }

    #[test]
    fn a_state_names_its_preset() {
        let st = "format = \"nirux-audio-state 1\"\npreset = \"Dark \\\"Pad\\\"\"\nmodified = \"1\"\n\n[params]\npreset = \"no\"\n";
        assert_eq!(state_preset(st), ("Dark \"Pad\"".to_string(), true));
        assert_eq!(state_preset(""), ("Init".to_string(), false));
    }

    #[test]
    fn the_next_preset_of_a_real_plugin_is_its_second() {
        let e = crate::plugins::find("nirusynth").unwrap();
        let l = list(e);
        let st = e.preset_state("", &l[0].name).unwrap();
        assert_eq!(next(e, &st, 1), Some(l[1].name.clone()));
        assert_eq!(next(e, &st, -1), Some(l[l.len() - 1].name.clone()));
    }

    #[test]
    fn favorites_and_recent_come_first_and_a_search_filters() {
        let items: Vec<PresetItem> = ["Bass One", "Pad Two", "Lead Three"]
            .iter()
            .map(|n| PresetItem {
                name: n.to_string(),
                category: "Factory".into(),
                factory: true,
            })
            .collect();
        let fav = NameList {
            path: None,
            names: vec!["Pad Two".into()],
        };
        let rec = NameList {
            path: None,
            names: vec!["Lead Three".into(), "Pad Two".into(), "Gone".into()],
        };
        let r = rows(&items, &fav, &rec, "");
        let names: Vec<&str> = r.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(
            names,
            ["Pad Two", "Lead Three", "Bass One", "Pad Two", "Lead Three"]
        );
        let r = rows(&items, &fav, &rec, "lead");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].0, "Lead Three");
    }
}
