//! 1.5.2 perf-dsp: `nirudaw` starts `nirudaw-v3` next to it when the
//! processor has x86-64-v3, and `NIRUAUDIO_SIMD=sse2` keeps the baseline
//! (the path CI checks everywhere).
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

fn setup(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("nirudaw-simd-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_nirudaw"), d.join("nirudaw")).unwrap();
    // A stand-in for the v3 build that says who it is.
    let v3 = d.join("nirudaw-v3");
    std::fs::write(&v3, "#!/bin/sh\necho \"V3 $NIRUDAW_V3_FOR $*\"\n").unwrap();
    std::fs::set_permissions(&v3, std::fs::Permissions::from_mode(0o755)).unwrap();
    d
}

fn run(d: &std::path::Path, simd: Option<&str>) -> String {
    let mut c = Command::new(d.join("nirudaw"));
    c.arg("--version").env_remove("NIRUAUDIO_SIMD");
    if let Some(s) = simd {
        c.env("NIRUAUDIO_SIMD", s);
    }
    String::from_utf8_lossy(&c.output().unwrap().stdout)
        .trim()
        .to_string()
}

#[test]
fn the_forced_baseline_never_starts_the_v3_build() {
    let d = setup("sse2");
    assert_eq!(
        run(&d, Some("sse2")),
        format!("nirudaw {}", env!("CARGO_PKG_VERSION"))
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_v3_build_starts_only_where_the_processor_has_it() {
    let d = setup("v3");
    let got = run(&d, None);
    if niruaudio::simd::detected() >= niruaudio::simd::Level::Avx2
        && niruaudio::simd::compiled() < niruaudio::simd::Level::Avx2
    {
        assert_eq!(
            got,
            format!("V3 {} --version", env!("CARGO_PKG_VERSION")),
            "the v3 build gets the arguments and the version"
        );
    } else {
        assert_eq!(got, format!("nirudaw {}", env!("CARGO_PKG_VERSION")));
    }
    // No v3 file: the baseline runs.
    std::fs::remove_file(d.join("nirudaw-v3")).unwrap();
    assert_eq!(
        run(&d, None),
        format!("nirudaw {}", env!("CARGO_PKG_VERSION"))
    );
    let _ = std::fs::remove_dir_all(d);
}
