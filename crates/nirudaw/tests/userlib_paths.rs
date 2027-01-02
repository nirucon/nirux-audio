//! 1.17 library sync: where the user library resolves, from the real
//! program (`nirudaw library --json`), under the environments NIRUVAULT
//! knows (niruvault `userlib::Dirs` follows the same rules).
use std::path::{Path, PathBuf};
use std::process::Command;

fn paths(home: &Path, env: &[(&str, &Path)]) -> serde_json::Value {
    let mut c = Command::new(env!("CARGO_BIN_EXE_nirudaw"));
    c.arg("library")
        .arg("--json")
        .env("HOME", home)
        .env_remove("NIRUDAW_CONFIG")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env("NIRUDAW_NIRUVAULT", "none");
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}

fn p(v: &serde_json::Value, k: &str) -> PathBuf {
    PathBuf::from(v[k].as_str().unwrap_or_else(|| panic!("no {k} in {v}")))
}

#[test]
fn the_user_library_resolves_where_niruvault_looks() {
    let home = std::env::temp_dir().join(format!("nirudaw-userlib-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    // Plain: everything in ~/.config/nirudaw, presets in ~/.local/share.
    let v = paths(&home, &[]);
    let cfg = home.join(".config/nirudaw");
    assert_eq!(p(&v, "strips"), cfg.join("strips"));
    assert_eq!(p(&v, "templates"), cfg.join("templates"));
    assert_eq!(p(&v, "project-templates"), cfg.join("project-templates"));
    assert_eq!(p(&v, "recipes"), cfg.join("assist/recipes"));
    assert_eq!(p(&v, "phrases"), cfg.join("drum-phrases.json"));
    assert_eq!(p(&v, "quantize"), cfg.join("quantize-presets.json"));
    assert_eq!(p(&v, "keys"), cfg.join("keys.toml"));
    // 1.19 editx
    assert_eq!(p(&v, "chains"), cfg.join("action-chains.json"));
    // 1.19 browse
    assert_eq!(p(&v, "stars"), cfg.join("media-stars.txt"));
    assert_eq!(p(&v, "desk"), cfg.join("ui.json"));
    assert_eq!(p(&v, "settings"), cfg.join("settings.json"));
    assert_eq!(p(&v, "devices"), cfg.join("devices.json"));
    assert_eq!(p(&v, "controllers"), cfg.join("controllers.json"));
    assert_eq!(
        p(&v, "presets"),
        home.join(".local/share/nirux-audio/presets")
    );
    assert_eq!(
        v["desk_keys"],
        serde_json::json!([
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
            "colour_rules"
        ])
    );
    assert_eq!(
        v["settings_keys"],
        serde_json::json!(["artist", "retro_secs"])
    );
    // $NIRUDAW_CONFIG holds all of the settings, ui.json too;
    // $XDG_DATA_HOME moves the presets.
    let over = home.join("over");
    let data = home.join("data");
    let v = paths(
        &home,
        &[("NIRUDAW_CONFIG", &over), ("XDG_DATA_HOME", &data)],
    );
    for k in ["strips", "phrases", "keys", "desk", "settings", "devices"] {
        assert!(p(&v, k).starts_with(&over), "{k}: {v}");
    }
    assert_eq!(p(&v, "presets"), data.join("nirux-audio/presets"));
    // $XDG_CONFIG_HOME moves only ui.json (the rest stays in ~/.config).
    let xdg = home.join("xdg");
    let v = paths(&home, &[("XDG_CONFIG_HOME", &xdg)]);
    assert_eq!(p(&v, "desk"), xdg.join("nirudaw/ui.json"));
    assert_eq!(p(&v, "stars"), xdg.join("nirudaw/media-stars.txt"));
    assert_eq!(p(&v, "chains"), cfg.join("action-chains.json"));
    assert_eq!(p(&v, "strips"), cfg.join("strips"));
    let _ = std::fs::remove_dir_all(&home);
}
