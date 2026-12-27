//! MAKE KIT FROM TRACKS and NEW KIT FROM FOLDER: the GM keys from names,
//! the merge of the clips, the kit file NIRUDRUMS reads, one undo step,
//! and a kit that plays as the tracks did.
use super::*;
use crate::model::{Clip, ClipData, MidiTake, Note, Project, TrackKind};
use crate::ops::{History, Op};
use niruaudio::plugin::{Note as PNote, NoteKind, Transport};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "nirudaw-kit-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn keys(names: &[(&str, &str)]) -> Vec<u8> {
    let v: Vec<(String, String)> = names
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    assign_keys(&v)
}

#[test]
fn pieces_get_gm_keys_from_their_track_or_sample_names() {
    assert_eq!(
        keys(&[
            ("KICK", ""),
            ("SNARE", ""),
            ("HH", ""),
            ("OPEN HAT", ""),
            ("CRASH", ""),
            ("RIDE", ""),
            ("CLAP", ""),
            ("RIM", ""),
            ("SNARE RIMSHOT", ""),
            ("TAMBOURINE", ""),
            ("COWBELL", ""),
            ("SHAKER", ""),
        ]),
        [36, 38, 42, 46, 49, 51, 39, 37, 40, 54, 56, 70]
    );
    // The sample's name when the track's says nothing.
    assert_eq!(
        keys(&[("AUDIO 3", "Deep_Kick-01"), ("INST 2", "sd_tight")]),
        [36, 38]
    );
    // The track's name wins over the sample's.
    assert_eq!(keys(&[("SNARE", "kick_layer")]), [38]);
    // Toms high to low, the floor tom last, whatever order they come in.
    assert_eq!(
        keys(&[("FLOOR TOM", ""), ("TOM 1", ""), ("TOM 2", "")]),
        [43, 48, 45]
    );
    assert_eq!(
        keys(&[
            ("TOM 1", ""),
            ("TOM 2", ""),
            ("TOM 3", ""),
            ("FLOOR TOM", "")
        ]),
        [48, 45, 43, 41]
    );
    assert_eq!(
        keys(&[
            ("TOM 1", ""),
            ("TOM 2", ""),
            ("TOM 3", ""),
            ("TOM 4", ""),
            ("TOM 5", ""),
            ("FLOOR", "")
        ]),
        [50, 48, 47, 45, 43, 41]
    );
    // A second kick, snare, crash: their GM neighbours; unknown sounds
    // and a seventh tom: free keys from 60 up.
    assert_eq!(
        keys(&[
            ("KICK", ""),
            ("KICK 2", ""),
            ("SNARE", ""),
            ("SNARE 2", ""),
            ("CRASH", ""),
            ("CRASH", ""),
            ("BOOM", ""),
            ("PERC", ""),
        ]),
        [36, 35, 38, 40, 49, 57, 60, 61]
    );
    // A bongo takes 60 first: the unknown ones go around it.
    assert_eq!(keys(&[("FX", ""), ("BONGO", "")]), [61, 60]);
    // Never the same key twice.
    let many: Vec<(String, String)> = (0..40)
        .map(|k| (format!("KICK {k}"), String::new()))
        .collect();
    let k = assign_keys(&many);
    let mut d = k.clone();
    d.sort_unstable();
    d.dedup();
    assert_eq!(d.len(), k.len());
}

#[test]
fn row_names_and_slugs() {
    assert_eq!(row_name("Big_kick-02"), "BIG KICK 02");
    assert_eq!(slug("036 BIG KICK!"), "036-big-kick");
    assert_eq!(slug("..."), "kit");
}

fn midi(start: f64, len: f64, notes: Vec<Note>, looped: Option<f64>, mute: bool) -> Clip {
    Clip {
        id: 0,
        start,
        name: String::new(),
        mute,
        take: 0,
        data: ClipData::Midi {
            len,
            takes: vec![MidiTake {
                notes,
                cc: Vec::new(),
            }],
            looped,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    }
}

fn add_track(p: &mut Project, name: &str, plugin: &str, state: &str) -> u32 {
    let before: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
    crate::ops::apply(
        p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: name.into(),
            plugin: Some(plugin.into()),
            index: None,
        },
    )
    .unwrap();
    let t = p
        .tracks
        .iter()
        .find(|t| !before.contains(&t.id))
        .unwrap()
        .clone();
    if !state.is_empty() {
        let slot = t.instrument.as_ref().unwrap().id;
        crate::ops::apply(
            p,
            &Op::SetSlotState {
                id: slot,
                state: state.into(),
            },
        )
        .unwrap();
    }
    t.id
}

fn add_clip(p: &mut Project, track: u32, clip: Clip) {
    crate::ops::apply(p, &Op::AddClip { track, clip }).unwrap();
}

#[test]
fn clips_merge_on_the_keys_at_the_same_times_and_velocities() {
    let mut p = Project::new("merge");
    let kick = add_track(&mut p, "KICK", "nirusample", "");
    let snare = add_track(&mut p, "SNARE", "nirusample", "");
    // Kick: bars 1-2 (notes on C4, as the drum grid writes them) and a
    // looped clip at bar 5 (one beat repeated over 4 beats).
    add_clip(
        &mut p,
        kick,
        midi(
            0.0,
            8.0,
            vec![Note(0.0, 0.25, 60, 110, 0), Note(4.5, 0.25, 60, 64, 0)],
            None,
            false,
        ),
    );
    add_clip(
        &mut p,
        kick,
        midi(
            16.0,
            4.0,
            vec![Note(0.0, 0.25, 60, 100, 0), Note(2.0, 0.25, 60, 1, 0)],
            Some(1.0),
            false,
        ),
    );
    // Snare: overlaps the first kick clip; a muted clip plays nothing; a
    // note past its clip's end does not play either.
    add_clip(
        &mut p,
        snare,
        midi(
            6.0,
            4.0,
            vec![Note(1.0, 0.5, 62, 90, 0), Note(5.0, 0.5, 62, 90, 0)],
            None,
            false,
        ),
    );
    add_clip(
        &mut p,
        snare,
        midi(24.0, 4.0, vec![Note(0.0, 0.5, 60, 90, 0)], None, true),
    );
    let clips = merge_clips(&p, &[(kick, 36), (snare, 38)]);
    assert_eq!(clips.len(), 2, "{clips:?}");
    // 0..10: both tracks' notes.
    assert_eq!(clips[0].start, 0.0);
    let ClipData::Midi { len, looped, .. } = &clips[0].data else {
        panic!()
    };
    assert_eq!((*len, *looped), (10.0, None));
    assert_eq!(
        clips[0].midi().unwrap().notes,
        vec![
            Note(0.0, 0.25, 36, 110, 0),
            Note(4.5, 0.25, 36, 64, 0),
            Note(7.0, 0.5, 38, 90, 0)
        ]
    );
    // 16..20: the loop written out (its 2.0 note is past the source).
    assert_eq!(clips[1].start, 16.0);
    let n = &clips[1].midi().unwrap().notes;
    assert_eq!(
        n.iter().map(|n| (n.0, n.2, n.3)).collect::<Vec<_>>(),
        [
            (0.0, 36, 100),
            (1.0, 36, 100),
            (2.0, 36, 100),
            (3.0, 36, 100)
        ]
    );
}

#[test]
fn veltrack_follows_nirusample_velocity() {
    assert_eq!(veltrack_for(0.0), 0.0);
    assert!((veltrack_for(1.0) - 100.0).abs() < 0.01);
    let t = veltrack_for(0.6) / 100.0;
    assert!(t > 0.2 && t < 0.6, "{t}");
    // Within 3.5 dB of NIRUSAMPLE's curve from velocity 25 up.
    for v in [0.2f32, 0.4, 0.6, 0.8, 1.0] {
        let ns = 1.0 - 0.6 + 0.6 * v * v;
        let nd = v.powf(2.0 * t);
        let d = 20.0 * (ns / nd).log10();
        assert!(d.abs() < 3.5, "v {v}: {d} dB");
    }
}

/// A one-shot: a decaying tone at `hz`, mono, 48 kHz.
fn write_hit(path: &Path, hz: f32, secs: f32, amp: f32) {
    let rate = 48_000.0;
    let n = (secs * rate) as usize;
    let s: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            amp * (std::f32::consts::TAU * hz * t).sin() * (-t / (secs * 0.3)).exp()
        })
        .collect();
    crate::engine::media::write_wav_f32(path, 48_000, &[&s]).unwrap();
}

/// NIRUSAMPLE's Init playing `path` with the Drum trigger, and `set`.
fn sample_state(path: &Path, set: &[(&str, f32)]) -> String {
    let e = crate::plugins::find("nirusample").unwrap();
    let base = e.default_state();
    let st = e.preset_state(&base, "Init").unwrap_or(base);
    let st = set_string(&st, "sample", &path.to_string_lossy());
    e.with_values(&st, |v| {
        let mut v = v.to_vec();
        v[nirusample::params::TRIGGER] = nirusample::params::T_DRUM as f32;
        for (k, x) in set {
            v[e.param(k).unwrap()] = *x;
        }
        v
    })
}

/// A project with three NIRUSAMPLE drum tracks and their clips.
fn drum_project(dir: &Path) -> (Project, Vec<u32>) {
    let mut p = Project::new("kit");
    let mut ids = Vec::new();
    for (name, hz, secs, set, hits) in [
        ("KICK", 55.0, 0.4, vec![], vec![0.0, 1.0, 2.0, 3.0]),
        (
            "SNARE",
            190.0,
            0.3,
            vec![("start", 5.0), ("output", -3.0)],
            vec![1.0, 3.0],
        ),
        (
            "HAT",
            3000.0,
            0.08,
            vec![("velocity", 100.0)],
            vec![0.5, 1.5, 2.5, 3.5],
        ),
    ] {
        let wav = dir.join(format!("{}.wav", name.to_lowercase()));
        write_hit(&wav, hz, secs, 0.8);
        let id = add_track(&mut p, name, "nirusample", &sample_state(&wav, &set));
        let notes = hits
            .iter()
            .map(|b| Note(*b, 0.25, 60, 127, 0))
            .collect::<Vec<_>>();
        add_clip(&mut p, id, midi(0.0, 4.0, notes, None, false));
        ids.push(id);
    }
    (p, ids)
}

#[test]
fn a_kit_from_tracks_is_one_undo_step() {
    let dir = tmp("undo");
    let (mut p, ids) = drum_project(&dir);
    // One more track that is not a piece: it stays as it is.
    let synth = add_track(&mut p, "SYNTH", "nirusynth", "");
    let sources: Vec<Source> = p.tracks.iter().filter_map(|t| Source::of(t)).collect();
    assert_eq!(sources.len(), 3);
    let w = write_kit(&dir, &sources, 48_000.0).unwrap();
    assert_eq!(w.rel, "media/kits/drum-kit");
    assert!(w.sfz.ends_with("media/kits/drum-kit/drum-kit.sfz"));
    assert_eq!(
        w.pieces
            .iter()
            .map(|x| (x.key, x.label.as_str()))
            .collect::<Vec<_>>(),
        [(36, "KICK"), (38, "SNARE"), (42, "HAT")]
    );
    let op = kit_ops(&p, &w).unwrap();
    let before = p.clone();
    let mut h = History::default();
    h.apply(&mut p, &op).unwrap();
    // The kit where the kick was, then the folder with the old tracks
    // (muted), then the synth.
    let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        ["DRUM KIT", PARTS_FOLDER, "KICK", "SNARE", "HAT", "SYNTH"]
    );
    let kit = p.tracks[0].clone();
    let st = &kit.instrument.as_ref().unwrap().state;
    assert_eq!(kit.instrument.as_ref().unwrap().plugin, "nirudrums");
    assert!(st.contains("drum-kit.sfz"), "{st}");
    assert_eq!(crate::model::state_param(st, "mapping"), Some("Kit"));
    let e = crate::plugins::find("nirudrums").unwrap();
    let mut v = Vec::new();
    e.with_values(st, |x| {
        v = x.to_vec();
        x.to_vec()
    });
    use nirudrums::params as dp;
    assert_eq!(
        (v[dp::HUMANIZE], v[dp::VARIATION], v[dp::LOOKAHEAD]),
        (0.0, 0.0, 0.0)
    );
    assert_eq!(
        v[dp::bus_param(8, dp::B_PAN)],
        0.0,
        "the hi-hat in the middle"
    );
    assert!(kit.hits(), "a drum grid");
    assert_eq!(
        kit.drum
            .names
            .iter()
            .map(|(k, n)| (*k, n.as_str()))
            .collect::<Vec<_>>(),
        [(36, "KICK"), (38, "SNARE"), (42, "HAT")]
    );
    assert_eq!(kit.clips.len(), 1);
    let n = &kit.clips[0].midi().unwrap().notes;
    assert_eq!(n.len(), 10);
    assert!(n.iter().all(|n| n.3 == 127));
    assert_eq!(
        n.iter()
            .filter(|n| n.2 == 42)
            .map(|n| n.0)
            .collect::<Vec<_>>(),
        [0.5, 1.5, 2.5, 3.5]
    );
    let folder = p.tracks[1].id;
    for id in &ids {
        let t = p.track(*id).unwrap();
        assert!(t.mute && t.x.parent == Some(folder), "{}", t.name);
    }
    assert!(p.tracks[1].x.collapsed);
    assert!(!p.track(synth).unwrap().mute);
    // One step back: the project as it was.
    h.undo(&mut p).unwrap();
    assert_eq!(p, before);
    assert!(!h.can_undo());
    let _ = std::fs::remove_dir_all(dir);
}

/// The notes of a clip as one plugin's notes, block by block.
fn play(slot: &mut dyn crate::plugins::Slot, hits: &[(usize, u8, f32)], n: usize) -> [Vec<f32>; 2] {
    const B: usize = 256;
    let tr = Transport {
        offline: true,
        playing: true,
        tempo: 120.0,
        ..Default::default()
    };
    let mut out = [vec![0.0; n], vec![0.0; n]];
    let mut at = 0;
    while at < n {
        let len = B.min(n - at);
        let notes: Vec<PNote> = hits
            .iter()
            .filter(|h| h.0 >= at && h.0 < at + len)
            .map(|h| PNote {
                offset: (h.0 - at) as u32,
                kind: NoteKind::On {
                    key: h.1,
                    velocity: h.2,
                },
                channel: 0,
            })
            .collect();
        let (l, r) = out.split_at_mut(1);
        slot.process(
            &mut l[0][at..at + len],
            &mut r[0][at..at + len],
            &notes,
            tr,
            &[],
        );
        at += len;
    }
    out
}

/// The merged kit plays what the three tracks played: the sum of their
/// hits (full velocity, Drum trigger, a start offset and an output
/// level), within -60 dB.
#[test]
fn the_kit_renders_as_the_sum_of_the_tracks() {
    let dir = tmp("render");
    let (p, ids) = drum_project(&dir);
    let sources: Vec<Source> = p.tracks.iter().filter_map(|t| Source::of(t)).collect();
    let w = write_kit(&dir, &sources, 48_000.0).unwrap();
    let rate = 48_000.0f32;
    let n = 3 * 48_000;
    // The song starts a quarter second in (the tracks have played a
    // while, as in a song: their levels have settled).
    let lead = 12_000usize;
    let e = crate::plugins::find("nirusample").unwrap();
    let d = crate::plugins::find("nirudrums").unwrap();
    let state = made_kit_state(&w.sfz).unwrap();
    let mut sum = [vec![0.0f32; n], vec![0.0f32; n]];
    let mut kit_hits = Vec::new();
    let err_db = |a: &[Vec<f32>; 2], b: &[Vec<f32>; 2]| {
        let (mut err, mut all) = (0.0f64, 0.0f64);
        for c in 0..2 {
            for i in 0..n {
                err += ((a[c][i] - b[c][i]) as f64).powi(2);
                all += (b[c][i] as f64).powi(2);
            }
        }
        (10.0 * (err / all.max(1e-30)).log10(), all)
    };
    for (id, key) in &w.parts {
        let t = p.track(*id).unwrap();
        let hits: Vec<(usize, u8, f32)> = t.clips[0]
            .midi()
            .unwrap()
            .notes
            .iter()
            .map(|nt| (lead + (nt.0 * 0.5 * rate as f64) as usize, 60, 1.0))
            .collect();
        let mut s = e.instantiate(&t.instrument.as_ref().unwrap().state, rate, 512);
        let o = play(&mut *s, &hits, n);
        for c in 0..2 {
            for i in 0..n {
                sum[c][i] += o[c][i];
            }
        }
        let mine: Vec<(usize, u8, f32)> = hits.iter().map(|h| (h.0, *key, h.2)).collect();
        // Each piece alone too (a message that says which one is off).
        let mut k = d.instantiate(&state, rate, 512);
        let alone = play(&mut *k, &mine, n);
        let (db, _) = err_db(&alone, &o);
        eprintln!("{} on {key}: {db:.1} dB", t.name);
        assert!(db < -60.0, "{}: {db} dB", t.name);
        kit_hits.extend(mine);
    }
    assert_eq!(ids.len(), 3);
    let mut k = d.instantiate(&state, rate, 512);
    assert_eq!(k.latency(), 0, "no look-ahead");
    let kit = play(&mut *k, &kit_hits, n);
    let (db, all) = err_db(&kit, &sum);
    assert!(all > 1.0, "the tracks are heard: {all}");
    eprintln!("kit against the tracks: {db:.1} dB");
    assert!(db < -60.0, "{db} dB");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_kit_file_is_what_nirudrums_reads() {
    let dir = tmp("sfz");
    let pieces = [
        KitPiece {
            key: 36,
            file: "036-big-kick.wav".into(),
            label: "BIG KICK".into(),
            volume_db: -6.0,
            pan: 0.0,
            veltrack: 100.0,
        },
        KitPiece {
            key: 60,
            file: "060-boom.wav".into(),
            label: "BOOM = 2 <x>".into(),
            volume_db: 0.0,
            pan: -0.5,
            veltrack: 0.0,
        },
    ];
    for p in &pieces {
        write_hit(&dir.join(&p.file), 100.0, 0.1, 0.5);
    }
    let sfz = dir.join("kit.sfz");
    std::fs::write(&sfz, sfz_text("kit", &pieces)).unwrap();
    let d = nirudrums::formats::sfz(&sfz).unwrap();
    let k = &d.kit;
    let kick = &k.instruments[k.key_map[36] as usize];
    assert_eq!(kick.name, "BIG KICK");
    assert!((kick.regions[0].gain - 0.501).abs() < 0.01);
    assert_eq!(kick.regions[0].veltrack, 1.0);
    let boom = &k.instruments[k.key_map[60] as usize];
    assert_eq!(boom.name, "BOOM   2  x");
    assert_eq!(boom.regions[0].pan, -0.5);
    assert_eq!(boom.regions[0].veltrack, 0.0);
    assert_eq!(boom.art, None, "a free key: percussion");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_folder_kit_names_its_rows_and_small_folders_are_copied() {
    let dir = tmp("folder");
    let src = dir.join("My Kit");
    std::fs::create_dir_all(src.join("Cymbals")).unwrap();
    for f in [
        "Kick_Hard.wav",
        "Snare.wav",
        "HiHat Closed.wav",
        "Rack Tom.wav",
        "Floor Tom.wav",
        "Cymbals/Crash.wav",
    ] {
        write_hit(&src.join(f), 100.0, 0.05, 0.5);
    }
    std::fs::write(src.join("readme.txt"), b"x").unwrap();
    let rows = folder_rows(&src);
    assert_eq!(
        rows.iter()
            .map(|(k, n)| (*k, n.as_str()))
            .collect::<Vec<_>>(),
        [
            (36, "KICK"),
            (38, "SNARE"),
            (42, "HIHAT CLOSED"),
            (45, "FLOOR TOM"),
            (48, "RACK TOM"),
            (49, "CYMBALS")
        ]
    );
    let project = dir.join("song");
    std::fs::create_dir_all(&project).unwrap();
    let (kit, copied) = folder_kit(&project, &src).unwrap();
    assert!(copied);
    assert_eq!(kit, project.join("media/kits/my-kit"));
    assert!(kit.join("Cymbals/Crash.wav").is_file());
    assert!(!kit.join("readme.txt").exists());
    assert_eq!(folder_rows(&kit), rows);
    // A folder in the project is used where it is.
    assert_eq!(folder_kit(&project, &kit).unwrap(), (kit.clone(), false));
    assert!(folder_kit(&project, &dir.join("nothing")).is_err());
    // The track: named after the folder, its rows after the files.
    let p = Project::new("f");
    let op = folder_ops(&p, &kit, &src, None).unwrap();
    let mut q = p.clone();
    crate::ops::apply(&mut q, &op).unwrap();
    let t = &q.tracks[0];
    assert_eq!(t.name, "MY KIT");
    let st = &t.instrument.as_ref().unwrap().state;
    assert_eq!(
        string_slot(st, "kit").as_deref(),
        Some(kit.to_str().unwrap())
    );
    assert_eq!(t.drum.names.get(&36).map(String::as_str), Some("KICK"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn kit_files_are_used_while_a_plugin_names_their_folder() {
    use crate::taketools::{kit_folder, project_uses};
    assert_eq!(
        kit_folder("media/kits/drum-kit/036-kick.wav").as_deref(),
        Some("media/kits/drum-kit")
    );
    assert_eq!(kit_folder("media/kits/drum-kit"), None);
    assert_eq!(kit_folder("media/rec-1.wav"), None);
    let mut p = Project::new("u");
    let file = "media/kits/drum-kit/036-kick.wav";
    assert!(!project_uses(&p, file));
    let st = drums_state(Path::new("/x/song/media/kits/drum-kit/drum-kit.sfz")).unwrap();
    add_track(&mut p, "DRUM KIT", "nirudrums", &st);
    assert!(project_uses(&p, file));
    assert!(!project_uses(&p, "media/kits/drum-kit-2/036-kick.wav"));
    // A folder kit named without a file.
    let mut q = Project::new("u");
    let st = drums_state(Path::new("/x/song/media/kits/my-kit")).unwrap();
    add_track(&mut q, "MY KIT", "nirudrums", &st);
    assert!(project_uses(&q, "media/kits/my-kit/Toms/Tom 1.wav"));
}

#[test]
fn set_string_replaces_or_adds_the_slot() {
    let st = "format = x\nstring.kit = \"\"\n[params]\noutput = 0\n";
    let s = set_string(st, "kit", "/a \"b\"/c");
    assert_eq!(string_slot(&s, "kit").as_deref(), Some("/a \"b\"/c"));
    assert!(s.contains("[params]"));
    let s = set_string("format = x\n[params]\n", "kit", "/k");
    assert_eq!(s, "format = x\nstring.kit = \"/k\"\n[params]\n");
}
