//! Build helpers for the NIRUX audio plugins.
//!
//!   cargo run -p xtask -- bundle [OUT]        build every plugin as CLAP, VST3 and LV2 in OUT (dist)
//!   cargo run -p xtask --features snap -- snap PLUGIN THEME OUT.png [SCALE] [MENU]
//!                                             draw a plugin's editor without a window
//!   cargo run -p xtask -- hosttest DIR         load the bundles in DIR as a host does (CLAP, VST3, editor on $DISPLAY)
//!   cargo run -p xtask -- list                list the plugins
mod hosttest;

use niruaudio::plugin::Plugin;
#[cfg(feature = "snap")]
use niruaudio::shared::Shared;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(feature = "snap")]
use std::sync::Arc;

/// Every plugin in the package: (slug, crate library name).
const PLUGINS: &[(&str, &str)] = &[("nirutape", "nirutape")];

fn ttl<P: Plugin>(slug: &str) -> Vec<(String, String)> {
    niruaudio::wrap::lv2::lv2_ttl::<P>(&format!("{slug}.so"))
}

fn ttl_for(slug: &str) -> Vec<(String, String)> {
    match slug {
        "nirutape" => ttl::<nirutape::NiruTape>(slug),
        _ => panic!("unknown plugin {slug}"),
    }
}

fn name_for(slug: &str) -> &'static str {
    match slug {
        "nirutape" => nirutape::NiruTape::info().name,
        _ => panic!("unknown plugin {slug}"),
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn bundle(out: &Path) {
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["build", "--release", "--locked"])
        .args(PLUGINS.iter().flat_map(|(_, c)| ["-p", c]))
        .current_dir(root())
        .status()
        .expect("cargo");
    assert!(status.success(), "the build failed");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("target"));
    std::fs::create_dir_all(out).unwrap();
    for (slug, krate) in PLUGINS {
        let lib = target.join("release").join(format!("lib{krate}.so"));
        let name = name_for(slug);
        // CLAP: the library itself.
        let clap = out.join(format!("{name}.clap"));
        std::fs::copy(&lib, &clap).unwrap();
        // VST3: a bundle directory.
        let vst3 = out.join(format!("{name}.vst3/Contents/x86_64-linux"));
        let _ = std::fs::remove_dir_all(out.join(format!("{name}.vst3")));
        std::fs::create_dir_all(&vst3).unwrap();
        std::fs::copy(&lib, vst3.join(format!("{name}.so"))).unwrap();
        // LV2: the library and its Turtle files.
        let lv2 = out.join(format!("{name}.lv2"));
        let _ = std::fs::remove_dir_all(&lv2);
        std::fs::create_dir_all(&lv2).unwrap();
        std::fs::copy(&lib, lv2.join(format!("{slug}.so"))).unwrap();
        for (file, text) in ttl_for(slug) {
            std::fs::write(lv2.join(file), text).unwrap();
        }
        println!("{name}: {}", out.display());
    }
}

#[cfg(feature = "snap")]
fn snap<P: Plugin>(theme: &str, out: &Path, scale: f32, menu: Option<&str>) {
    let shared = Arc::new(Shared::new(P::params()));
    // Load the second factory preset so the picture shows a real setting.
    if let Some(text) = P::factory_presets().get(1) {
        let p = niruaudio::preset::parse_preset(P::params(), text, true);
        shared.apply(&p.values, &p.name, false);
    }
    let m = &shared.meters;
    for c in 0..2 {
        m.in_rms[c].set(niruaudio::dsp::db_to_gain(-17.0));
        m.out_rms[c].set(niruaudio::dsp::db_to_gain(-19.5));
    }
    m.reduction.set(2.4);
    let mut ed = niruaudio::gui::Editor::new(
        P::editor(),
        P::info(),
        P::params(),
        P::factory_presets(),
        shared.clone(),
        scale,
    );
    ed.preview_theme(theme, scale);
    // Let the needles settle and the reels turn a little.
    let mut spent = std::time::Duration::ZERO;
    for k in 0..40 {
        m.activity
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Moving levels, like music.
        let lvl = niruaudio::dsp::db_to_gain(-20.0 + 6.0 * ((k as f32) * 0.7).sin());
        for c in 0..2 {
            m.in_rms[c].set(lvl);
            m.out_rms[c].set(lvl * 0.9);
        }
        std::thread::sleep(std::time::Duration::from_millis(33));
        let t = std::time::Instant::now();
        ed.tick();
        spent += t.elapsed();
    }
    eprintln!(
        "a moving frame takes {:.2} ms (at 30 fps: {:.1} % of a core)",
        spent.as_secs_f64() * 1000.0 / 40.0,
        spent.as_secs_f64() / 40.0 * 30.0 * 100.0
    );
    if let Some(menu) = menu {
        ed.preview_menu(menu);
        // Keep the reels and needles moving under the open menu.
        for _ in 0..12 {
            m.activity
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(40));
            ed.tick();
        }
    }
    ed.pixmap().save_png(out).expect("png");
    println!("{}", out.display());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("bundle") => bundle(&PathBuf::from(
            args.get(1).map(String::as_str).unwrap_or("dist"),
        )),
        Some("snap") if args.len() >= 4 => {
            let scale = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1.0);
            let menu = args.get(5).map(String::as_str);
            #[cfg(feature = "snap")]
            match args[1].as_str() {
                "nirutape" => {
                    snap::<nirutape::NiruTape>(&args[2], Path::new(&args[3]), scale, menu)
                }
                other => panic!("unknown plugin {other}"),
            }
            #[cfg(not(feature = "snap"))]
            {
                let _ = (scale, menu);
                eprintln!("snap needs: cargo run -p xtask --features snap -- snap ...");
                std::process::exit(2);
            }
        }
        Some("hosttest") if args.len() >= 2 => {
            // A bundle directory from `bundle`: test every plugin in it.
            let dir = PathBuf::from(&args[1]);
            let gui = std::env::var_os("DISPLAY").is_some();
            for (slug, _) in PLUGINS {
                let name = name_for(slug);
                hosttest::clap(dir.join(format!("{name}.clap")).to_str().unwrap(), gui);
                hosttest::vst3(
                    dir.join(format!("{name}.vst3/Contents/x86_64-linux/{name}.so"))
                        .to_str()
                        .unwrap(),
                    gui,
                );
                let params = match *slug {
                    "nirutape" => nirutape::NiruTape::params().len(),
                    _ => 0,
                };
                hosttest::lv2(
                    dir.join(format!("{name}.lv2/{slug}.so")).to_str().unwrap(),
                    gui,
                    params,
                );
            }
            println!("all host tests passed");
        }
        Some("list") => {
            for (slug, _) in PLUGINS {
                println!("{slug} {}", name_for(slug));
            }
        }
        _ => {
            eprintln!(
                "usage: xtask bundle [OUT] | snap PLUGIN THEME OUT.png [SCALE] [MENU] | list"
            );
            std::process::exit(2);
        }
    }
}
