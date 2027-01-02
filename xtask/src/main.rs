//! Build helpers for the NIRUX audio plugins. xtask does not link the
//! plugins (each exports the same entry points); it asks the built libraries.
//!
//!   xtask bundle [OUT]               build every plugin as CLAP, VST3 (and LV2) in OUT;
//!                                    prints "slug NAME lv2" per plugin
//!   xtask hosttest DIR [PLUGIN]      load the bundles in DIR as a host does (editors on $DISPLAY)
//!   xtask snap PLUGIN THEME OUT.png [SCALE] [MENU]
//!                                    draw an editor without a window (runs the plugin's example)
//!   xtask gate DIST [PLUGIN..] [--bless] [--quick] [--jobs N] [--out DIR]
//!                                    the audio quality gate (see gate.rs)
//!   xtask list                       the plugin slugs
mod gate;
mod hosttest;

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Every plugin in the package (its crate and library are named the same).
/// A new plugin is one entry here and one in uninstall.sh.
const PLUGINS: &[&str] = &[
    "nirutape",
    "niruverb",
    "nirudelay",
    "nirueq",
    "nirufx",
    "niruvoc",
    "nirunam",
    "nirumaster",
    "nirudark",
    "nirusynth",
    "nirubeat",
    "nirutune",
    "nirumix",
    "nirusample",
    "niruspace",
    "nirugate",
    "nirutuner",
    "nirudrone",
    "nirudist",
    "nirulofi",
    "nirucomp",
    "nirusoundscapes",
    "nirumood",
    "nirustrip",
    "nirudrums",
    "nirumasterlab",
    "niruutil",
    "nirurepair",
    "nirushape",
    "niruref",
    "nirukeys",
    "nirudamb",
    "niru4tdarkness",
    "nirudecay",
    "niruomen",
    "nirudds",
    "nirupulse",
    "nirusvartsynth",
    "nirurig",
    "nirurack",
    "nirubass",
    "nirutrigger",
    "nirusmarteq",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn cargo() -> Command {
    let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.current_dir(root());
    c
}

struct Built {
    name: String,
    lv2: bool,
    lib: *mut c_void,
}

/// Ask a built library what it is.
fn describe(lib_path: &Path) -> Built {
    unsafe {
        let c = CString::new(lib_path.to_string_lossy().as_bytes()).unwrap();
        let lib = libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        assert!(!lib.is_null(), "cannot load {}", lib_path.display());
        let f = libc::dlsym(lib, c"niruaudio_describe".as_ptr());
        assert!(
            !f.is_null(),
            "{} is not a NIRUX audio plugin",
            lib_path.display()
        );
        let f: extern "C" fn() -> *const c_char = std::mem::transmute(f);
        let d = CStr::from_ptr(f()).to_string_lossy().into_owned();
        let mut parts = d.split('\t');
        let name = parts.next().unwrap_or("").to_string();
        let _slug = parts.next();
        let lv2 = parts.next() == Some("1");
        Built { name, lv2, lib }
    }
}

fn bundle(out: &Path) {
    let status = cargo()
        .args(["build", "--release", "--locked"])
        .args(PLUGINS.iter().flat_map(|p| ["-p", p]))
        .args(["-p", "niruhost"])
        .status()
        .expect("cargo");
    assert!(status.success(), "the build failed");
    // NIRUDAW hosts every plugin in its own process, so it is its own
    // workspace (crates/nirudaw): niruaudio's `embed` feature there would
    // otherwise remove the plugin entry points from the libraries above.
    let status = cargo()
        .args(["build", "--release", "--locked", "--manifest-path"])
        .arg(root().join("crates/nirudaw/Cargo.toml"))
        .arg("--target-dir")
        .arg(
            std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| root().join("target")),
        )
        .status()
        .expect("cargo");
    assert!(status.success(), "the NIRUDAW build failed");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("target"));
    // NIRUDAW once more for x86-64-v3 (AVX2, Haswell and every Zen), in a
    // target folder of its own: `nirudaw` starts it when the processor
    // has it (niruaudio::simd). Same samples, the vector code is wider.
    let v3_target = target.join("x86-64-v3");
    let status = cargo()
        .args(["build", "--release", "--locked", "--manifest-path"])
        .arg(root().join("crates/nirudaw/Cargo.toml"))
        .arg("--target-dir")
        .arg(&v3_target)
        .env("RUSTFLAGS", "-C target-cpu=x86-64-v3")
        .status()
        .expect("cargo");
    assert!(status.success(), "the NIRUDAW x86-64-v3 build failed");
    std::fs::create_dir_all(out).unwrap();
    for slug in PLUGINS {
        let lib = target.join("release").join(format!("lib{slug}.so"));
        let b = describe(&lib);
        let name = &b.name;
        std::fs::copy(&lib, out.join(format!("{name}.clap"))).unwrap();
        let _ = std::fs::remove_dir_all(out.join(format!("{name}.vst3")));
        let vst3 = out.join(format!("{name}.vst3/Contents/x86_64-linux"));
        std::fs::create_dir_all(&vst3).unwrap();
        std::fs::copy(&lib, vst3.join(format!("{name}.so"))).unwrap();
        let lv2 = out.join(format!("{name}.lv2"));
        let _ = std::fs::remove_dir_all(&lv2);
        if b.lv2 {
            std::fs::create_dir_all(&lv2).unwrap();
            std::fs::copy(&lib, lv2.join(format!("{slug}.so"))).unwrap();
            unsafe {
                let f = libc::dlsym(b.lib, c"niruaudio_write_lv2".as_ptr());
                let f: unsafe extern "C" fn(*const c_char) -> bool = std::mem::transmute(f);
                let dir = CString::new(lv2.to_string_lossy().as_bytes()).unwrap();
                assert!(f(dir.as_ptr()), "writing the LV2 files of {name} failed");
            }
        }
        // A REAPER MIDI note-name file for plugins that name their keys.
        unsafe {
            let f = libc::dlsym(b.lib, c"niruaudio_note_names".as_ptr());
            if !f.is_null() {
                let f: extern "C" fn() -> *const c_char = std::mem::transmute(f);
                let text = CStr::from_ptr(f()).to_string_lossy().into_owned();
                if !text.is_empty() {
                    let dir = out.join("midi-note-names");
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(dir.join(format!("{name}.txt")), text).unwrap();
                }
            }
        }
        println!("{slug} {name} {}", if b.lv2 { 1 } else { 0 });
    }
    // Tools the `nirux-audio` command runs (`nirux-audio kits`).
    for tool in TOOLS {
        let bin = target.join("release").join(tool);
        if bin.exists() {
            let dir = out.join("bin");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::copy(&bin, dir.join(tool)).unwrap();
        }
    }
    for helper in HELPERS {
        let bin = target.join("release").join(helper);
        assert!(bin.exists(), "the helper {helper} was not built");
        let dir = out.join("helpers");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(&bin, dir.join(helper)).unwrap();
    }
    std::fs::copy(
        v3_target.join("release/nirudaw"),
        out.join("helpers/nirudaw-v3"),
    )
    .unwrap();
    for app in APPS {
        let bin = target.join("release").join(app);
        assert!(bin.exists(), "the app {app} was not built");
        let dir = out.join("apps");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(&bin, dir.join(app)).unwrap();
        for ext in ["desktop", "svg"] {
            let src = root().join("assets").join(format!("{app}.{ext}"));
            std::fs::copy(&src, dir.join(format!("{app}.{ext}")))
                .unwrap_or_else(|e| panic!("{}: {e}", src.display()));
        }
    }
    // The NIRUBASS sounds as REAPER FX chains (written by NIRUDAW, which
    // has every plugin and its states).
    let chains = out.join("reaper-fxchains/NIRUBASS");
    let ok = Command::new(out.join("apps/nirudaw"))
        .arg("bass-sounds")
        .arg("--reaper")
        .arg(&chains)
        .env("NIRUAUDIO_SIMD", "sse2")
        .stdout(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    assert!(ok, "nirudaw bass-sounds --reaper failed");
}

/// Helper programs an app starts, installed next to the apps in
/// ~/.local/bin (NIRUMASTERLAB's plugin host, from crates/niruhost;
/// NIRURACK's ADD FROM TONE3000 helper; and nirudaw-v3, NIRUDAW's
/// x86-64-v3 build, copied in `bundle`).
const HELPERS: &[&str] = &["nirumasterlab-host", "nirurack-fetch"];

/// Command-line tools built with the plugins (bin targets of plugin
/// crates), installed to ~/.local/lib/nirux-audio/.
const TOOLS: &[&str] = &["nirux-audio-kits"];

/// Apps built with the plugins (bin targets of plugin crates), installed
/// to ~/.local/bin with a desktop entry and an icon from assets/.
const APPS: &[&str] = &[
    "nirumasterlab",
    "nirudamb",
    "niru4tdarkness",
    "nirupulse",
    "nirudrone",
    "nirusvartsynth",
    "nirurig",
    "nirurack",
    "nirudaw",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("bundle") => bundle(&PathBuf::from(
            args.get(1).map(String::as_str).unwrap_or("dist"),
        )),
        Some("snap") if args.len() >= 4 => {
            let status = cargo()
                .args([
                    "run",
                    "-q",
                    "--release",
                    "-p",
                    &args[1],
                    "--example",
                    "snap",
                    "--",
                ])
                .args(&args[2..])
                .status()
                .expect("cargo");
            std::process::exit(status.code().unwrap_or(1));
        }
        Some("hosttest") if args.len() >= 2 => {
            let dir = PathBuf::from(&args[1]);
            let gui = std::env::var_os("DISPLAY").is_some();
            for slug in PLUGINS {
                if args.get(2).is_some_and(|only| only != slug) {
                    continue;
                }
                let clap = dir.join(format!("{}.clap", slug.to_uppercase()));
                if !clap.exists() {
                    continue;
                }
                let b = describe(&clap);
                let name = &b.name;
                let params = hosttest::clap(clap.to_str().unwrap(), gui, slug);
                hosttest::vst3(
                    dir.join(format!("{name}.vst3/Contents/x86_64-linux/{name}.so"))
                        .to_str()
                        .unwrap(),
                    gui,
                    &params,
                );
                if b.lv2 {
                    hosttest::lv2(
                        dir.join(format!("{name}.lv2/{slug}.so")).to_str().unwrap(),
                        gui,
                        &params,
                    );
                }
            }
            println!("all host tests passed");
        }
        Some("gate") if args.len() >= 2 => {
            gate::run(&root(), PLUGINS, &args[1..], |p| {
                let b = describe(p);
                (b.name, b.lv2)
            });
        }
        Some("list") => {
            for slug in PLUGINS {
                println!("{slug}");
            }
        }
        _ => {
            eprintln!("usage: xtask bundle [OUT] | hosttest DIR [PLUGIN] | gate DIST [PLUGIN..] [--bless] [--quick] | snap PLUGIN THEME OUT.png [SCALE] [MENU] | list");
            std::process::exit(2);
        }
    }
}
