//! 1.17 library sync: the user library, what NIRUVAULT keeps the same on
//! every computer of the owner (`niruvault library`). NIRUDAW itself does
//! not sync anything; this module names where its user library lives, so
//! `nirudaw library` can show it and the tests can hold NIRUVAULT's copy
//! of these rules (niruvault `userlib::Dirs`) to the truth:
//!
//! - `<config>/strips/*.json`: strip presets (`strips::dir`);
//! - `<config>/kits/*.json`: strip kits (1.20, `kits::dir`), one file
//!   each like the strips;
//! - `<config>/templates/*.json`: track templates (`templates::dir`);
//! - `<config>/project-templates/*.json`: project templates;
//! - `<config>/assist/recipes/*.recipe`: ASSIST recipes;
//! - `<config>/drum-phrases.json`: DRUMMER phrases, one entry each;
//! - `<config>/quantize-presets.json`: quantize presets, one entry each;
//! - `<config>/keys.toml`: changed key bindings, one key each;
//! - `<config>/action-chains.json`: ACTION CHAINS (1.19), one entry
//!   each;
//! - `<ui>/media-stars.txt`: the media explorer's favourites (1.19), one
//!   line each;
//! - `<ui>/ui.json`: only [`DESK_KEYS`] and the entries of [`DESK_MAPS`];
//! - `<config>/settings.json`: only [`SETTINGS_KEYS`];
//! - `<data>/nirux-audio/presets/<plugin>/*.toml`: plugin presets (saved
//!   NIRUDRUMS kits, master presets of NIRUMASTER, NIRURIG sounds,
//!   NIRUEQ and NIRUSMARTEQ presets...);
//! - `<xdg>/nirux-audio/nirusmarteq/styles/*.toml`: NIRUSMARTEQ's own
//!   styles (1.20, `nirusmarteq::styles::dir`; `<xdg>` is
//!   `$XDG_CONFIG_HOME` or `~/.config`);
//! - `<config>/references/`: the reference songs and their
//!   `library.json` (1.20, `refs::library_dir`), a NIRUVAULT library of
//!   its own (`nirudaw-references`, synced as a folder, any size).
//!
//! `<config>` is `$NIRUDAW_CONFIG` or `~/.config/nirudaw`; `<ui>` is
//! `$NIRUDAW_CONFIG`, else `$XDG_CONFIG_HOME/nirudaw`, else
//! `~/.config/nirudaw`; `<data>` is `$XDG_DATA_HOME` or `~/.local/share`.
//!
//! Never synced, as they belong to one computer: `devices.json` (audio
//! device, rate, buffer, channel names, I/O), `controllers.json` (MIDI
//! hardware), `setlist.json`, `part-clipboard.json`, ASSIST's models and
//! keys, the other keys of `settings.json` and `ui.json` (MIDI and clock
//! ports, window places, threads, the machine profile, recent commands)
//! and `~/.local/share/nirudaw` (captures, NAM input, loopback reports),
//! the second copy folder (`settings.json` `second_copy`, 1.20) and a
//! project's record journal (`recjournal.json`, 1.20).
//!
//! NIRUVAULT writes these files only while no NIRUDAW runs (NIRUDAW
//! rewrites `ui.json`, `settings.json` and `keys.toml` from memory), and
//! NIRUDAW asks it to put waiting changes in place as it starts, before it
//! reads them ([`crate::vault::library_before_start`]).
use std::path::PathBuf;

/// The keys of `ui.json` that follow the owner (`ui::config::UiConfig`).
pub const DESK_KEYS: &[&str] = &[
    "lcd_time",
    "split",
    "hide_time_row",
    "no_follow",
    "hints_seen",
    "snap",
    "no_zero",
    // 1.19 mix
    "returns_plate",
    // 1.19 editx
    "ripple",
    "colour_rules",
];
/// Objects of `ui.json` synced entry by entry (per screen setup).
pub const DESK_MAPS: &[&str] = &["mix_modes"];
/// The keys of `settings.json` that follow the owner (`devices::Settings`).
pub const SETTINGS_KEYS: &[&str] = &["artist", "retro_secs"];

/// Where the user library is on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Paths {
    pub strips: PathBuf,
    // 1.20 kits
    pub kits: PathBuf,
    pub templates: PathBuf,
    pub project_templates: PathBuf,
    pub recipes: PathBuf,
    pub phrases: PathBuf,
    pub quantize: PathBuf,
    pub keys: PathBuf,
    // 1.19 editx
    pub chains: PathBuf,
    /// 1.19 browse: the media explorer's favourites.
    pub stars: PathBuf,
    pub ui: PathBuf,
    pub settings: PathBuf,
    pub presets: PathBuf,
    /// 1.20: NIRUSMARTEQ's own styles.
    pub smarteq_styles: PathBuf,
    /// 1.20: the reference songs (a library of their own).
    pub references: PathBuf,
    /// Never synced: this computer's devices.
    pub devices: PathBuf,
    /// Never synced: this computer's MIDI controllers.
    pub controllers: PathBuf,
}

/// The paths, from the functions that read and write them.
pub fn paths() -> Paths {
    let presets = niruaudio::preset::user_dir("nirudrums")
        .and_then(|d| d.parent().map(|p| p.to_path_buf()))
        .unwrap_or_default();
    Paths {
        strips: crate::strips::dir(),
        kits: crate::kits::dir(),
        templates: crate::templates::dir(),
        project_templates: crate::projtemplates::dir(),
        recipes: crate::assist::recipes::user_dir(),
        phrases: crate::drummer::phrase::file(),
        quantize: crate::quantize::presets_path(),
        keys: crate::ui::keymap::Keymap::load().path().to_path_buf(),
        chains: crate::ui::chains::path(),
        stars: crate::ui::config::dir().join("media-stars.txt"),
        ui: crate::ui::config::dir().join("ui.json"),
        settings: crate::devices::Settings::path(),
        presets,
        smarteq_styles: nirusmarteq::styles::dir().unwrap_or_default(),
        references: crate::refs::library_dir(),
        devices: crate::devices::config_dir().join("devices.json"),
        controllers: crate::devices::config_dir().join("controllers.json"),
    }
}

/// `nirudaw library [--json]`: what NIRUVAULT keeps the same on every
/// computer, and where.
pub fn cli(args: &[String]) -> i32 {
    let p = paths();
    let rows: Vec<(&str, &PathBuf, &str)> = vec![
        ("strips", &p.strips, "strip presets"),
        ("kits", &p.kits, "strip kits"),
        ("templates", &p.templates, "track templates"),
        (
            "project-templates",
            &p.project_templates,
            "project templates",
        ),
        ("recipes", &p.recipes, "ASSIST recipes"),
        ("phrases", &p.phrases, "DRUMMER phrases"),
        ("quantize", &p.quantize, "quantize presets"),
        ("keys", &p.keys, "key bindings"),
        ("chains", &p.chains, "action chains"),
        ("stars", &p.stars, "favourites in the media explorer"),
        ("desk", &p.ui, "desk settings (some keys)"),
        (
            "settings",
            &p.settings,
            "export artist, retro capture (some keys)",
        ),
        (
            "presets",
            &p.presets,
            "saved kits, master presets, plugin presets",
        ),
        (
            "smarteq-styles",
            &p.smarteq_styles,
            "NIRUSMARTEQ own styles",
        ),
        (
            "references",
            &p.references,
            "reference songs (a library of its own)",
        ),
    ];
    if args.iter().any(|a| a == "--json") {
        let mut m = serde_json::Map::new();
        for (k, v, _) in &rows {
            m.insert((*k).into(), serde_json::json!(v));
        }
        m.insert("devices".into(), serde_json::json!(p.devices));
        m.insert("controllers".into(), serde_json::json!(p.controllers));
        m.insert("desk_keys".into(), serde_json::json!(DESK_KEYS));
        m.insert("desk_maps".into(), serde_json::json!(DESK_MAPS));
        m.insert("settings_keys".into(), serde_json::json!(SETTINGS_KEYS));
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::Value::Object(m)).unwrap_or_default()
        );
        return 0;
    }
    println!("The user library (NIRUVAULT keeps it the same on every computer: niruvault library status):");
    for (k, v, what) in rows {
        println!("  {k:<18} {}  ({what})", v.display());
    }
    println!(
        "Never synced (this computer's): {}, {}",
        p.devices.display(),
        p.controllers.display()
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys_of(v: &serde_json::Value) -> Vec<String> {
        v.as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// NIRUVAULT syncs these keys by name: a rename here must be a rename
    /// there too.
    #[test]
    fn the_synced_keys_are_real_fields() {
        let ui = crate::ui::config::UiConfig {
            split: Some(0.5),
            snap: Some(Default::default()),
            hints_seen: vec!["x".into()],
            ripple: crate::editx::RippleMode::Track,
            colour_rules: Some(Vec::new()),
            ..Default::default()
        };
        let mut u = serde_json::to_value(&ui).unwrap();
        u["mix_modes"] = serde_json::json!({});
        let uk = keys_of(&u);
        for k in DESK_KEYS.iter().chain(DESK_MAPS) {
            assert!(uk.contains(&k.to_string()), "ui.json has no {k}: {uk:?}");
        }
        assert!(uk.contains(&"setups".to_string()), "window places stay");
        let s = serde_json::to_value(crate::devices::Settings::default()).unwrap();
        let sk = keys_of(&s);
        for k in SETTINGS_KEYS {
            assert!(
                sk.contains(&k.to_string()),
                "settings.json has no {k}: {sk:?}"
            );
        }
        for machine in ["midi_in", "clock", "editors"] {
            assert!(!SETTINGS_KEYS.contains(&machine));
        }
    }

    /// Phrases and quantize presets are arrays of entries with a `name`
    /// (NIRUVAULT syncs them entry by entry).
    #[test]
    fn phrases_and_quantize_presets_are_named_entries() {
        let p = crate::drummer::phrase::Phrase {
            name: "PHRASE 1".into(),
            beats: 4.0,
            hits: vec![],
        };
        let v = serde_json::to_value(vec![p]).unwrap();
        assert_eq!(v[0]["name"], "PHRASE 1");
        let q = crate::quantize::builtin().remove(0);
        let v = serde_json::to_value(vec![q]).unwrap();
        assert!(v[0]["name"].is_string());
    }
}
