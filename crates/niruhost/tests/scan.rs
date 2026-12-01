//! Scanning: the cache and the blocklist. These run without real plugins
//! (fake files and the helper's crash and hang hooks), plus the test
//! plugins when they are built. One test: the hooks are environment
//! variables of this process.
mod common;

use niruhost::scan::read_cache;
use niruhost::{scan_paths, Format};
use std::cell::Cell;

#[test]
fn cache_and_blocklist() {
    common::init();
    let dir = common::scratch("plugins");
    let cache = common::scratch("cache").join("plugins.tsv");
    // Not an ELF file: blocked with the loader's reason.
    let fake = dir.join("Fake.clap");
    std::fs::write(&fake, b"this is not a shared library").unwrap();
    // Crashes and hangs the scan (test hooks in the helper).
    let crash = dir.join("Crash.clap");
    std::fs::write(&crash, b"x").unwrap();
    let hang = dir.join("Hang.vst3/Contents/x86_64-linux");
    std::fs::create_dir_all(&hang).unwrap();
    std::fs::write(hang.join("Hang.so"), b"x").unwrap();
    let hang = dir.join("Hang.vst3");
    // A VST3 bundle without a Linux binary.
    std::fs::create_dir_all(dir.join("Empty.vst3/Contents")).unwrap();
    // Real plugins when they are built.
    let real = common::plugin_dir();
    let mut copied = 0;
    if let Some(r) = &real {
        for e in std::fs::read_dir(r).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "clap") {
                common::link_or_copy(&p, &dir.join(p.file_name().unwrap()));
                copied += 1;
            }
        }
    }
    std::env::set_var("NIRUHOST_TEST_CRASH", &crash);
    std::env::set_var("NIRUHOST_TEST_HANG", &hang);
    std::env::set_var("NIRUHOST_SCAN_TIMEOUT", "3");

    let calls = Cell::new(0);
    let res = scan_paths(std::slice::from_ref(&dir), &cache, false, &|i, n, _| {
        assert!(i < n);
        calls.set(calls.get() + 1);
    });
    let reason = |p: &std::path::Path| {
        res.blocked
            .iter()
            .find(|b| b.0 == p)
            .map(|b| b.1.clone())
            .unwrap_or_else(|| panic!("{} is not blocked: {:?}", p.display(), res.blocked))
    };
    assert!(reason(&fake).contains("cannot load"), "{}", reason(&fake));
    assert!(reason(&crash).contains("crashed"), "{}", reason(&crash));
    assert!(reason(&hang).contains("hung"), "{}", reason(&hang));
    assert!(reason(&dir.join("Empty.vst3")).contains("no Linux binary"));
    assert_eq!(res.blocked.len(), 4);
    // Instruments are files without effects to insert.
    let n_files = 4 + copied;
    assert!(res.plugins.len() <= copied);
    assert_eq!(calls.get(), n_files);
    if real.is_some() {
        let eq = res
            .plugins
            .iter()
            .find(|d| d.name == "NIRUEQ")
            .expect("NIRUEQ");
        assert_eq!(eq.format, Format::Clap);
        assert_eq!(eq.vendor, "NIRUX");
        assert!(eq.has_gui && !eq.version.is_empty() && !eq.id.is_empty());
    }

    // The cache holds the results and the blocklist.
    let entries = read_cache(&cache);
    assert_eq!(entries.len(), n_files);
    assert_eq!(entries.iter().filter(|e| e.result.is_err()).count(), 4);

    // Without force, nothing is scanned again: with the hooks gone the
    // crash and hang files stay blocked, and a good file whose scan would
    // now crash still comes from the cache.
    std::env::remove_var("NIRUHOST_TEST_HANG");
    let good = dir.join("NIRUEQ.clap");
    std::env::set_var("NIRUHOST_TEST_CRASH", &good);
    let again = scan_paths(std::slice::from_ref(&dir), &cache, false, &|_, _, _| {});
    assert_eq!(again, res, "the second scan came from the cache");

    // A changed file is scanned again even without force.
    std::fs::write(&fake, b"still not a library, but longer now").unwrap();
    let changed = scan_paths(std::slice::from_ref(&dir), &cache, false, &|_, _, _| {});
    assert!(changed.blocked.iter().any(|b| b.0 == fake));

    // With force, everything is retried: the former crash file is now just
    // not loadable, the hang file too, and the good file crashes.
    let forced = scan_paths(std::slice::from_ref(&dir), &cache, true, &|_, _, _| {});
    let why = |p: &std::path::Path| {
        forced
            .blocked
            .iter()
            .find(|b| b.0 == p)
            .map(|b| b.1.clone())
    };
    assert!(why(&crash).unwrap().contains("cannot load"));
    assert!(why(&hang).unwrap().contains("cannot load"));
    if real.is_some() {
        assert!(why(&good).unwrap().contains("crashed"));
    }
    std::env::remove_var("NIRUHOST_TEST_CRASH");
    std::env::remove_var("NIRUHOST_SCAN_TIMEOUT");
    let _ = std::fs::remove_dir_all(&dir);
}
