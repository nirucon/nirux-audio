use super::*;
use crate::engine::media::write_wav_f32;
use crate::model::{AudioTake, Clip, Slot, Track, TrackKind};
use std::sync::Arc;

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "nirudaw-mt-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(d.join("media")).unwrap();
    d
}

fn clip(id: u32, start: f64, files: &[&str], frames: u64) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: files
                .iter()
                .map(|f| AudioTake {
                    file: f.to_string(),
                    src: 0,
                })
                .collect(),
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    }
}

/// `n` frames of a tone with noise on a 2^(bits-1) grid (bits 0: plain
/// floats).
fn signal(n: usize, seed: u32, bits: u32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|i| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = 0.4 * (i as f32 * 0.031 * (1.0 + seed as f32 * 0.1)).sin()
                + ((s >> 9) as f32 / (1u32 << 23) as f32 - 0.5) * 0.05;
            if bits == 0 {
                x
            } else {
                let q = (1u32 << (bits - 1)) as f32;
                // + 0.0: no -0.0, as an integer file never has.
                (x * q).round() / q + 0.0
            }
        })
        .collect()
}

fn state_with(key: &str, path: &str) -> String {
    format!(
        "format = \"nirux-audio-state 1\"\nplugin = \"x\"\n{key} = \"{path}\"\n\n[params]\ngain = 1\n"
    )
}

#[test]
fn collect_copies_outside_files_in_and_points_the_plugins_there() {
    let d = tmp("collect");
    let out = tmp("collect-outside");
    std::fs::write(out.join("kick.wav"), b"KICKDATA").unwrap();
    std::fs::write(out.join("hall.wav"), b"IR").unwrap();
    let kick = out.join("kick.wav").display().to_string();
    let mut p = Project::new("C");
    let mut t = Track::new(1, "DRUMS", TrackKind::Instrument);
    t.instrument = Some(Slot {
        id: 2,
        plugin: "nirusample".into(),
        state: state_with("string.sample", &kick),
        bypass: false,
    });
    t.fx.push(Slot {
        id: 3,
        plugin: "nirusample".into(),
        // The same file twice: one copy.
        state: state_with("string.sample", &kick),
        bypass: false,
    });
    p.tracks.push(Arc::new(t));
    p.master.fx.push(Slot {
        id: 4,
        plugin: "niruspace".into(),
        state: state_with("string.ir", &out.join("hall.wav").display().to_string()),
        bypass: false,
    });
    let o = outside_files(&d, &p);
    assert_eq!(o.len(), 2, "{o:?}");
    assert_eq!(o[0].track, "DRUMS");
    assert_eq!(o[1].track, "MASTER");
    assert_eq!(o[0].bytes, 8);
    let c = collect(&d, &p).unwrap();
    assert_eq!((c.copied, c.bytes, c.relinked), (2, 10, 0));
    assert_eq!(c.ops.len(), 3, "every slot that names a file");
    for op in &c.ops {
        crate::ops::apply(&mut p, op).unwrap();
    }
    let st = &p.tracks[0].instrument.as_ref().unwrap().state;
    let copy = d.join("media/collected/kick.wav");
    assert!(
        st.contains(&format!("string.sample = \"{}\"", copy.display())),
        "{st}"
    );
    assert!(
        st.contains("[params]\ngain = 1"),
        "the rest of the state stays"
    );
    assert_eq!(std::fs::read(&copy).unwrap(), b"KICKDATA");
    assert!(out.join("kick.wav").exists(), "the original stays");
    // Nothing is outside any more: a second COLLECT does nothing.
    assert!(outside_files(&d, &p).is_empty());
    assert_eq!(collect(&d, &p).unwrap(), Collected::default());

    // The folder moved: the names point at the old folder, which is gone;
    // COLLECT points them at the copies of the new one.
    let moved = d.with_file_name(format!(
        "{}-moved",
        d.file_name().unwrap().to_string_lossy()
    ));
    std::fs::rename(&d, &moved).unwrap();
    let o = outside_files(&moved, &p);
    assert!(o.iter().all(|x| x.missing) && o.len() == 2, "{o:?}");
    let c = collect(&moved, &p).unwrap();
    assert_eq!((c.copied, c.relinked), (0, 3));
    for op in &c.ops {
        crate::ops::apply(&mut p, op).unwrap();
    }
    assert!(outside_files(&moved, &p).is_empty());
    assert!(p.tracks[0].fx[0]
        .state
        .contains(&moved.join("media/collected/kick.wav").display().to_string()));
    // A different file of the same name gets its own copy.
    std::fs::write(out.join("kick2.wav"), b"OTHER").unwrap();
    std::fs::create_dir_all(out.join("b")).unwrap();
    std::fs::write(out.join("b/kick.wav"), b"OTHERKICK").unwrap();
    let mut t = (*p.tracks[0]).clone();
    t.fx[0].state = state_with(
        "string.sample",
        &out.join("b/kick.wav").display().to_string(),
    );
    p.tracks[0] = Arc::new(t);
    let c = collect(&moved, &p).unwrap();
    assert_eq!(c.copied, 1);
    assert!(moved.join("media/collected/kick-2.wav").is_file());
    let _ = std::fs::remove_dir_all(moved);
    let _ = std::fs::remove_dir_all(out);
}

#[test]
fn a_state_text_is_rewritten_with_its_quoting() {
    let s = "a = \"1\"\nstring.ir = \"/x/y \\\"q\\\".wav\"\n[params]\n";
    let slots = string_slots(s);
    assert_eq!(slots[0].2, "/x/y \"q\".wav");
    let n = set_slot(s, slots[0].0, &slots[0].1, "/new/a\\b.wav");
    assert_eq!(n, "a = \"1\"\nstring.ir = \"/new/a\\\\b.wav\"\n[params]\n");
    assert_eq!(string_slots(&n)[0].2, "/new/a\\b.wav");
}

/// A project with three audio files: 24-bit stereo, 16-bit mono and
/// plain float; one more file nothing uses.
fn three_files(d: &Path) -> Project {
    let n = 48000 + 777;
    let a = [signal(n, 1, 24), signal(n, 2, 24)];
    write_wav_f32(&d.join("media/a.wav"), 48000, &[&a[0], &a[1]]).unwrap();
    let b = signal(n, 3, 16);
    write_wav_f32(&d.join("media/b.wav"), 48000, &[&b]).unwrap();
    let c = signal(n, 4, 0);
    write_wav_f32(&d.join("media/c.wav"), 48000, &[&c, &c]).unwrap();
    write_wav_f32(&d.join("media/unused.wav"), 48000, &[&c]).unwrap();
    let mut p = Project::new("ARCH");
    let mut t1 = Track::new(1, "GTR", TrackKind::Audio);
    t1.clips.push(Arc::new(clip(
        10,
        0.0,
        &["media/a.wav", "media/b.wav"],
        n as u64,
    )));
    let mut t2 = Track::new(2, "VOC", TrackKind::Audio);
    t2.clips
        .push(Arc::new(clip(11, 1.5, &["media/c.wav"], n as u64 - 100)));
    p.tracks.push(Arc::new(t1));
    p.tracks.push(Arc::new(t2));
    p.next_id = 20;
    p
}

#[test]
fn an_archive_is_flac_where_lossless_and_renders_bit_for_bit() {
    let home = tmp("home");
    let d = home.join("ARCH");
    std::fs::create_dir_all(d.join("media")).unwrap();
    let p = three_files(&d);
    crate::project::save(&d, &p).unwrap();
    let to = home.join("ARCH archive");
    let mut steps = Vec::new();
    let info = archive(&d, &p, &to, &mut |f| steps.push(f)).unwrap();
    assert_eq!(steps.last().copied(), Some(1.0));
    let kinds: Vec<(&str, u32)> = info
        .files
        .iter()
        .map(|f| (f.file.as_str(), f.bits))
        .collect();
    assert_eq!(
        kinds,
        vec![("media/a.wav", 24), ("media/b.wav", 16), ("media/c.wav", 0)]
    );
    assert!(info.stored_bytes < info.wav_bytes, "{info:?}");
    assert!(to.join("media/a.wav.flac").is_file());
    assert!(!to.join("media/a.wav").exists());
    assert!(to.join("media/c.wav").is_file(), "floats stay WAV");
    assert!(!to.join("media/unused.wav").exists(), "nothing unused");
    assert!(!to.join("versions").exists() && !to.join("autosave.json").exists());
    assert!(is_archive(&to));
    assert!(disk_report(&to, &p, |_| 0).archive);
    // Opening it restores the WAV files exactly and drops the FLAC.
    let q = crate::project::load(&to, false).unwrap();
    assert!(!is_archive(&to));
    assert_eq!(q, p);
    for f in ["a", "b", "c"] {
        let x = read_media(&d.join(format!("media/{f}.wav"))).unwrap();
        let y = read_media(&to.join(format!("media/{f}.wav"))).unwrap();
        assert_eq!(x.1, y.1);
        let bits = |v: &Vec<Vec<f32>>| -> Vec<Vec<u32>> {
            v.iter()
                .map(|c| c.iter().map(|s| s.to_bits()).collect())
                .collect()
        };
        assert_eq!(bits(&x.0), bits(&y.0), "{f}.wav bit for bit");
    }
    assert!(!to.join("media/a.wav.flac").exists());
    let render =
        |dir: &Path, p: &Project| crate::engine::host::render(p, dir, 48000.0, 0, 48000 * 3, 512);
    assert_eq!(render(&d, &p), render(&to, &q), "the render is the same");
    // A second open is a plain open.
    assert_eq!(restore(&to).unwrap(), 0);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn a_broken_archive_is_not_opened_half() {
    let d = tmp("broken");
    let p = three_files(&d);
    let to = d.with_file_name(format!("{}-arch", d.file_name().unwrap().to_string_lossy()));
    archive(&d, &p, &to, &mut |_| {}).unwrap();
    std::fs::remove_file(to.join("media/b.wav.flac")).unwrap();
    assert!(crate::project::load(&to, false).is_err());
    assert!(is_archive(&to), "still an archive: nothing was lost");
    let _ = std::fs::remove_dir_all(d);
    let _ = std::fs::remove_dir_all(to);
}

#[test]
fn the_disk_report_counts_each_track_and_what_keeps_unused_files() {
    let d = tmp("disk");
    let mut p = three_files(&d);
    std::fs::create_dir_all(d.join("live")).unwrap();
    std::fs::write(d.join("live/x.wav"), vec![0u8; 3000]).unwrap();
    std::fs::create_dir_all(d.join("versions")).unwrap();
    // A saved version keeps unused.wav.
    let mut old = p.clone();
    let mut t = (*old.tracks[1]).clone();
    t.clips
        .push(Arc::new(clip(12, 8.0, &["media/unused.wav"], 1000)));
    old.tracks[1] = Arc::new(t);
    std::fs::write(
        d.join("versions/project-20260101-000000.json"),
        serde_json::to_vec(&old).unwrap(),
    )
    .unwrap();
    std::fs::write(d.join("versions/auto-20260101-000001.json"), b"{}").unwrap();
    // Take 2 (b.wav) does not play.
    let r = disk_report(&d, &p, |_| 0);
    let sz = |f: &str| std::fs::metadata(d.join(f)).unwrap().len();
    assert_eq!(r.tracks[0].playing, sz("media/a.wav"));
    assert_eq!(r.tracks[0].idle, sz("media/b.wav"));
    assert_eq!((r.tracks[0].takes, r.tracks[0].idle_takes), (2, 1));
    assert_eq!(r.tracks[1].playing, sz("media/c.wav"));
    assert_eq!(
        r.media,
        ["a", "b", "c", "unused"]
            .iter()
            .map(|f| sz(&format!("media/{f}.wav")))
            .sum::<u64>()
    );
    assert_eq!(r.unused.saved.len(), 1, "{:?}", r.unused);
    assert!(r.unused.free.is_empty());
    assert_eq!(r.saved_versions.0, 1);
    assert_eq!(r.auto_versions, (1, 2));
    assert!(r
        .other
        .iter()
        .any(|o| o.0 == "Live recordings" && o.1 == 3000));
    assert!(r.total >= r.media + 3000);
    // Without that version the file is free.
    std::fs::remove_file(d.join("versions/project-20260101-000000.json")).unwrap();
    let r = disk_report(&d, &p, |_| 0);
    assert_eq!(r.unused.free.len(), 1);
    // A take comped in plays.
    let mut c = (*p.tracks[0].clips[0]).clone();
    c.comp = vec![(0.0, 0), (1000.0, 1)];
    let mut t = (*p.tracks[0]).clone();
    t.clips[0] = Arc::new(c);
    p.tracks[0] = Arc::new(t);
    let r = disk_report(&d, &p, |_| 0);
    assert_eq!((r.tracks[0].idle, r.tracks[0].idle_takes), (0, 0));
    let _ = std::fs::remove_dir_all(d);
}
