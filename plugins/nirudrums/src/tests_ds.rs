//! NIRUDRUMS 2.0: NIRU-DS packs (docs/DRUMPACK.md v1.1). Kits from a
//! pack's kit map with their mic layers on the Room, Crushed and Far
//! channels, the SFZ loader's stacked regions, kits mixed from different
//! packs (rates, mono, MATCH LEVEL, swaps that keep keys and outputs,
//! the kit library, missing packs), live trims and the loader thread.
//! Every pack here is generated: the names are made up.
use crate::kit::*;
use crate::loader::{self, Mode};
use crate::pack::{self, KitSpec, Packs};
use crate::params::*;
use crate::tests::{hit, on, put, tmp, Rig};
use crate::*;
use niruaudio::drumpack as dp;
use niruaudio::plugin::Transport;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A pack: `rate`, mono or stereo, a kick (3 layers x 2 takes) and a
/// snare (3 x 2) and a hat (closed and open), each in its group folder;
/// with `room`, the kick and the snare also in `RoomOnly/` (their sound
/// starts 300 frames late). Its kit map (SFZ) stacks the room regions at
/// -6 dB. `amp`: the kick's hardest layer peak.
fn ds_pack(root: &Path, name: &str, rate: u32, stereo: bool, room: bool, amp: f32) -> PathBuf {
    let dir = root.join(name);
    let chans = |x: Vec<f32>| -> Vec<Vec<f32>> {
        if stereo {
            vec![x.clone(), x]
        } else {
            vec![x]
        }
    };
    let mut sfz = String::from("<group> loop_mode=one_shot\n");
    let tops = [(1, 50), (51, 100), (101, 127)];
    let mut seed = 1;
    for (folder, stem, key, f, a) in [
        ("Kicks", "Stone", 36u8, 60.0f32, amp),
        ("Snares", "Ash", 38, 200.0, 0.4),
    ] {
        for v in 1..=3u32 {
            for rr in 1..=2u32 {
                seed += 1;
                let lvl = a * v as f32 / 3.0;
                let x = hit(rate, f + rr as f32, lvl, 0.3, seed);
                let file = format!("{stem}_v{v}_rr{rr}.wav");
                put(
                    &dir.join(folder).join(&file),
                    rate,
                    24,
                    false,
                    &chans(x.clone()),
                );
                let (lo, hi) = tops[v as usize - 1];
                sfz.push_str(&format!(
                    "<region> key={key} lovel={lo} hivel={hi} seq_length=2 seq_position={rr} sample={folder}/{file}\n"
                ));
                if room {
                    let mut y = vec![0.0; 300];
                    y.extend(x.iter().map(|s| s * 0.5));
                    put(
                        &dir.join("RoomOnly").join(&file),
                        rate,
                        24,
                        false,
                        &chans(y),
                    );
                    sfz.push_str(&format!(
                        "<region> key={key} volume=-6 lovel={lo} hivel={hi} seq_length=2 seq_position={rr} sample=RoomOnly/{file}\n"
                    ));
                }
            }
        }
    }
    for (art, key) in [("Closed", 42u8), ("Open", 46)] {
        seed += 1;
        let file = format!("Dusk_{art}_v1_rr1.wav");
        put(
            &dir.join("Hats").join(&file),
            rate,
            24,
            false,
            &chans(hit(rate, 3000.0, 0.3, 0.3, seed)),
        );
        sfz.push_str(&format!("<region> key={key} sample=Hats/{file}\n"));
    }
    std::fs::write(
        dir.join(format!("{}.sfz", name.trim_start_matches("NIRU-DS-"))),
        sfz,
    )
    .unwrap();
    dir
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn load_spec(spec: &KitSpec) -> (KitData, KitSpec) {
    let mut packs = Packs::default();
    let (d, made) = pack::desc(spec, &mut packs, None).unwrap();
    assert!(made.missing.is_empty(), "{:?}", made.missing);
    let k = loader::build(d, Mode::Never, 48000.0, &mut |_, _| true).unwrap();
    (k, made.spec)
}

/// A rig with the kit and its trims set from the spec.
fn rig_for(k: KitData, spec: &KitSpec) -> Rig {
    let mut rig = Rig::new(48000.0, None);
    let k = Arc::new(k);
    let trims = Arc::new(Trims::default());
    for i in 0..spec.pieces.len() {
        for (f, v) in spec.trims_of(i).iter().enumerate() {
            trims.set(i, f, *v);
        }
    }
    rig.mail
        .post(Box::new(loader::Loaded::with_trims(k.clone(), trims)));
    rig.run(&[], 256);
    assert!(Arc::ptr_eq(&rig.e.kit.as_ref().unwrap().data, &k));
    rig
}

fn alpha_spec(dir: &Path) -> KitSpec {
    let d = dp::read(dir).unwrap();
    pack::spec_of(&d, "", "").unwrap()
}

#[test]
fn a_pack_kit_map_loads_in_one_go_with_its_room_mic_on_the_room_channel() {
    let t = tmp("ds-room");
    let a = ds_pack(&t, "NIRU-DS-ALPHA", 48000, true, true, 0.3);
    let spec = alpha_spec(&a);
    let roles: Vec<&str> = spec.pieces.iter().map(|p| p.role.as_str()).collect();
    assert_eq!(roles, ["kick", "snare", "hihat"]);
    let kick = &spec.pieces[0];
    assert_eq!(kick.keys, [(String::new(), vec![36])]);
    assert_eq!(kick.mics, [("Room".to_string(), Some(-6.0))]);
    let (k, spec) = load_spec(&spec);
    assert!(k.own_map && k.no_synth_room);
    // The kick's hits: two takes per layer (the room regions are mics of
    // the same hits, not round robins).
    let ins = &k.instruments[k.key_map[36] as usize];
    assert_eq!(ins.layers.len(), 3);
    assert!(ins.layers.iter().all(|l| l.rr.len() == 2));
    let mut rig = rig_for(k, &spec);
    let o = rig.run(&[(0, on(36, 1.0))], 24000);
    let close = peak(&o.aux[B_KICK][0]);
    let room = peak(&o.aux[B_ROOM][0]);
    assert!(close > 0.05, "{close}");
    // Room file at half level, -6 dB in the map: about -12 dB.
    let rel = db(room) - db(close);
    assert!((rel + 12.0).abs() < 1.5, "room {rel:.1} dB");
    // It starts later (the far mic's delay is never trimmed).
    let first = |x: &[f32]| x.iter().position(|v| v.abs() > 1e-5).unwrap();
    assert!(first(&o.aux[B_ROOM][0]) >= first(&o.aux[B_KICK][0]) + 250);
    // The hat has no room mic: nothing on Room, no made-up room either.
    rig.run(&[], 48000);
    let o = rig.run(&[(0, on(42, 1.0))], 12000);
    assert!(peak(&o.aux[B_HIHAT][0]) > 0.01);
    assert_eq!(peak(&o.aux[B_ROOM][0]), 0.0);
    // The room level is live: -60 dB on the kick's room.
    let mut spec2 = spec.clone();
    spec2.pieces[0].mics[0].1 = Some(-60.0);
    assert_eq!(spec2.load_key(), spec.load_key(), "a level is no reload");
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn a_mic_layer_that_is_off_is_not_read() {
    let t = tmp("ds-off");
    let a = ds_pack(&t, "NIRU-DS-ALPHA", 48000, true, true, 0.3);
    let mut spec = alpha_spec(&a);
    let (all, _) = load_spec(&spec);
    for p in spec.pieces.iter_mut() {
        for m in p.mics.iter_mut() {
            m.1 = None;
        }
    }
    assert_ne!(spec.load_key(), alpha_spec(&a).load_key());
    let (close, _) = load_spec(&spec);
    assert!(all
        .files
        .iter()
        .any(|f| f.path.to_string_lossy().contains("RoomOnly")));
    assert!(!close
        .files
        .iter()
        .any(|f| f.path.to_string_lossy().contains("RoomOnly")));
    assert!(close.full_bytes < all.full_bytes * 2 / 3);
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn the_sfz_loader_plays_stacked_regions_together() {
    let t = tmp("ds-sfz");
    let a = ds_pack(&t, "NIRU-DS-ALPHA", 48000, false, true, 0.3);
    let k =
        loader::load_path(&a.join("ALPHA.sfz"), Mode::Never, 48000.0, &mut |_, _| true).unwrap();
    let ins = &k.instruments[k.key_map[36] as usize];
    assert!(
        ins.layers.iter().all(|l| l.rr.len() == 2),
        "{:?}",
        ins.layers
    );
    let s = &k.samples[ins.regions[0].sample as usize];
    assert_eq!(s.chans.len(), 2, "close and room in one hit");
    let rooms = s
        .chans
        .iter()
        .filter(|c| k.channels[c.kit_ch as usize].bus == B_ROOM)
        .count();
    assert_eq!(rooms, 1);
    // No sample is loaded twice (the room regions' own samples are gone).
    let used: std::collections::HashSet<u32> = k
        .instruments
        .iter()
        .flat_map(|i| i.regions.iter().map(|r| r.sample))
        .collect();
    assert_eq!(used.len(), k.samples.len());
    // The room keeps its delay and its -6 dB.
    let mut rig = Rig::new(48000.0, Some(k));
    let o = rig.run(&[(0, on(36, 1.0))], 24000);
    let rel = db(peak(&o.aux[B_ROOM][0])) - db(peak(&o.aux[B_KICK][0]));
    assert!((rel + 12.0).abs() < 1.5, "{rel}");
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn mixed_packs_play_at_any_rate_mono_in_the_middle_without_a_made_up_room() {
    let t = tmp("ds-mixed");
    let a = ds_pack(&t, "NIRU-DS-ALPHA", 48000, true, true, 0.3);
    let b = ds_pack(&t, "NIRU-DS-BETA", 44100, false, false, 0.9);
    let mut spec = alpha_spec(&a);
    let db_ = dp::read(&b).unwrap();
    let kick_b = db_
        .pieces
        .iter()
        .find(|p| p.role == "kick")
        .unwrap()
        .id
        .clone();
    pack::swap(&mut spec, 0, &db_, &kick_b, None).unwrap();
    assert!(spec.pieces[0].mics.is_empty());
    let (k, spec) = load_spec(&spec);
    let ins = &k.instruments[k.key_map[36] as usize];
    let s = &k.samples[ins.regions[0].sample as usize];
    assert_eq!(s.src_rate, 44100, "converted on load");
    let mut rig = rig_for(k, &spec);
    let o = rig.run(&[(0, on(36, 1.0))], 24000);
    let (l, r) = (&o.aux[B_KICK][0], &o.aux[B_KICK][1]);
    assert!(peak(l) > 0.1);
    // Mono in the middle: both sides the same.
    assert!(l.iter().zip(r).all(|(a, b)| (a - b).abs() < 1e-5));
    // 0.3 s at 44.1 kHz lasts 0.3 s at 48 kHz (after the 1200 frames
    // of look-ahead).
    let last = l.iter().rposition(|v| v.abs() > 1e-4).unwrap();
    assert!((15000..16000).contains(&last), "{last}");
    // No room for a drum whose pack has no room mic.
    assert_eq!(peak(&o.aux[B_ROOM][0]), 0.0);
    // The snare of the first pack still has its room.
    rig.run(&[], 48000);
    let o = rig.run(&[(0, on(38, 1.0))], 24000);
    assert!(peak(&o.aux[B_ROOM][0]) > 0.005);
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn match_level_brings_a_swapped_drum_to_the_one_it_replaces() {
    let t = tmp("ds-match");
    let a = ds_pack(&t, "NIRU-DS-ALPHA", 48000, true, false, 0.3);
    let b = ds_pack(&t, "NIRU-DS-BETA", 48000, true, false, 0.9);
    let spec0 = alpha_spec(&a);
    let (k0, s0) = load_spec(&spec0);
    let want = k0.loudness[0];
    let mut rig = rig_for(k0, &s0);
    let p0 = peak(&rig.run(&[(0, on(36, 1.0))], 12000).aux[B_KICK][0]);
    let db_ = dp::read(&b).unwrap();
    let kick_b = db_
        .pieces
        .iter()
        .find(|p| p.role == "kick")
        .unwrap()
        .id
        .clone();
    let play = |m: Option<f32>| {
        let mut s = spec0.clone();
        pack::swap(&mut s, 0, &db_, &kick_b, m).unwrap();
        let (k, s) = load_spec(&s);
        let mut rig = rig_for(k, &s);
        peak(&rig.run(&[(0, on(36, 1.0))], 12000).aux[B_KICK][0])
    };
    let matched = play(Some(want));
    let own = play(None);
    assert!(
        (db(matched) - db(p0)).abs() < 1.0,
        "{} {}",
        db(matched),
        db(p0)
    );
    assert!(db(own) - db(p0) > 8.0, "{} {}", db(own), db(p0));
    // The library keeps it.
    let mut s = spec0.clone();
    pack::swap(&mut s, 0, &db_, &kick_b, Some(want)).unwrap();
    let back = KitSpec::parse(&s.text());
    assert!((back.pieces[0].match_db.unwrap() - want).abs() < 0.01);
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn a_swap_keeps_role_keys_trims_and_output() {
    let t = tmp("ds-swap");
    let a = ds_pack(&t, "NIRU-DS-ALPHA", 48000, true, true, 0.3);
    let b = ds_pack(&t, "NIRU-DS-BETA", 48000, true, false, 0.3);
    let mut spec = alpha_spec(&a);
    spec.pieces[1].keys = vec![(String::new(), vec![38, 40])];
    spec.pieces[1].level_db = -3.0;
    spec.pieces[1].tune = 2.0;
    spec.pieces[1].pan = -0.2;
    spec.pieces[1].curve = 0.5;
    let db_ = dp::read(&b).unwrap();
    let snare_b = db_
        .pieces
        .iter()
        .find(|p| p.role == "snare")
        .unwrap()
        .id
        .clone();
    pack::swap(&mut spec, 1, &db_, &snare_b, None).unwrap();
    let p = &spec.pieces[1];
    assert_eq!(p.role, "snare");
    assert_eq!(p.keys, [(String::new(), vec![38, 40])]);
    assert_eq!((p.level_db, p.tune, p.pan, p.curve), (-3.0, 2.0, -0.2, 0.5));
    assert_eq!(p.pack, dp::pack_ref(&b));
    let (k, spec) = load_spec(&spec);
    // Both keys, the same instrument, the Snare output.
    assert_eq!(k.key_map[38], k.key_map[40]);
    let ins = &k.instruments[k.key_map[38] as usize];
    assert_eq!(ins.piece, P_SNARE);
    assert_eq!(ins.trim, 1);
    let mut rig = rig_for(k, &spec);
    let o = rig.run(&[(0, on(40, 1.0))], 12000);
    assert!(peak(&o.aux[B_SNARE][0]) > 0.01);
    // Panned left by its own pan.
    assert!(peak(&o.aux[B_SNARE][0]) > peak(&o.aux[B_SNARE][1]) * 1.1);
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn saved_kits_go_to_the_library_and_name_what_is_missing() {
    let t = tmp("ds-lib");
    let a = ds_pack(&t, "NIRU-DS-ALPHA", 48000, true, true, 0.3);
    let b = ds_pack(&t, "NIRU-DS-BETA", 44100, false, false, 0.5);
    let mut spec = alpha_spec(&a);
    spec.name = "My Doom/Kit".into();
    let db_ = dp::read(&b).unwrap();
    let kick_b = db_
        .pieces
        .iter()
        .find(|p| p.role == "kick")
        .unwrap()
        .id
        .clone();
    pack::swap(&mut spec, 0, &db_, &kick_b, Some(-10.0)).unwrap();
    spec.pieces[2].pan = 0.25;
    let lib = t.join("lib/kits");
    let file = pack::save_in(&lib, &spec).unwrap();
    assert!(file.starts_with(&lib), "never in a pack folder");
    assert!(!std::fs::read_dir(&a).unwrap().any(|e| e
        .unwrap()
        .path()
        .extension()
        .is_some_and(|x| x == "toml")));
    let list = pack::library_in(&lib);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].0, "My Doom/Kit");
    let back = KitSpec::parse(&std::fs::read_to_string(&list[0].1).unwrap());
    assert_eq!(back, spec);
    // The second pack goes away: its kick is named, the rest plays.
    std::fs::rename(&b, t.join("gone")).unwrap();
    let mut packs = Packs::default();
    let (d, made) = pack::desc(&back, &mut packs, None).unwrap();
    assert_eq!(made.missing, [format!("{kick_b} (NIRU-DS-BETA)")]);
    let text = pack::missing_text(&made);
    assert!(text.contains("nirux samples sync"), "{text}");
    assert!(text.contains(&kick_b));
    let k = loader::build(d, Mode::Never, 48000.0, &mut |_, _| true).unwrap();
    assert_eq!(k.key_map[36], NONE);
    let mut rig = rig_for(k, &made.spec);
    let o = rig.run(&[(0, on(38, 1.0))], 12000);
    assert!(peak(&o.aux[B_SNARE][0]) > 0.01);
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn the_swap_list_puts_the_same_role_first() {
    let t = tmp("ds-list");
    ds_pack(&t, "NIRU-DS-ALPHA", 48000, true, true, 0.3);
    ds_pack(&t, "NIRU-DS-BETA", 44100, false, false, 0.5);
    std::fs::create_dir_all(t.join("not a pack")).unwrap();
    let dirs = pack::packs_in(&t);
    assert_eq!(dirs.len(), 2);
    let mut packs = Packs::default();
    let c = pack::candidates(&mut packs, &dirs, "kick");
    assert!(c.len() >= 6);
    assert!(c[0].same_role && c[1].same_role && !c[2].same_role);
    assert!(c[0].label.starts_with("ALPHA"));
    let d = packs.get(&dirs[0]).unwrap();
    let f = pack::audition_file(&d, &c[0].piece).unwrap();
    assert!(f.to_string_lossy().contains("_v3_"), "the hardest layer");
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn version_one_parameters_keep_their_places() {
    // 1.x: 15 globals, 13 pieces x 6, 15 channels x 8.
    assert_eq!(bus_param(14, B_SAT), 15 + 13 * 6 + 14 * 8 + 7);
    assert_eq!(PARAMS[bus_param(14, B_SAT)].key, "ch_perc_sat");
    assert_eq!(PARAMS[bus_param(15, B_LEVEL)].key, "ch_tom5_level");
    assert_eq!(PARAMS[AUDIENCE].key, "audience");
    assert_eq!(COUNT, 15 + 13 * 6 + 19 * 8 + 1);
    // The fifteen 1.x outputs first, in their order.
    let aux = NiruDrums::aux_outputs();
    assert_eq!(&aux[..3], ["Kick", "Kick Out", "Snare"]);
    assert_eq!(aux[14], "Percussion");
    assert_eq!(&aux[15..], ["Tom 5", "Tom 6", "Crushed", "Far"]);
    assert_eq!(STRINGS[0], "kit");
}

#[test]
fn audience_view_mirrors_the_kit() {
    let mut rig = Rig::new(48000.0, None);
    let o = rig.run(&[(0, on(42, 1.0))], 12000);
    let (l, r) = (peak(&o.l), peak(&o.r));
    assert!(l > r * 1.2, "hats on the drummer's left");
    rig.run(&[], 48000);
    rig.v[AUDIENCE] = 1.0;
    let o = rig.run(&[(0, on(42, 1.0))], 12000);
    assert!(peak(&o.r) > peak(&o.l) * 1.2, "and on the audience's right");
}

fn wait_for(plug: &mut NiruDrums, shared: &Shared, what: impl Fn(&NiruDrums) -> bool) {
    let v = shared.snapshot();
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    let t = std::time::Instant::now();
    while !what(plug) {
        let ctx = Context {
            transport: Transport::default(),
            shared,
            sample_rate: 48000.0,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        plug.process_aux(&v, &ctx, &mut l, &mut r, &mut []);
        assert!(t.elapsed() < Duration::from_secs(20), "not loaded");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_plugin_loads_a_pack_from_its_text_slots_and_trims_live() {
    let t = tmp("ds-thread");
    let a = ds_pack(&t, "NIRU-DS-ALPHA", 48000, true, true, 0.3);
    let shared = niruaudio::plugin::new_shared::<NiruDrums>();
    let mut plug = NiruDrums::new(48000.0, 256, shared.clone());
    shared.set_strings(&[
        (loader::S_KIT, &a.to_string_lossy()),
        (loader::S_KITMAP, "ALPHA"),
    ]);
    wait_for(&mut plug, &shared, |p| {
        p.engine().kit.as_ref().unwrap().data.format == "NIRU-DS"
    });
    let data = plug.engine().kit.as_ref().unwrap().data.clone();
    // The outputs it plays into: Kick, Snare, Hi-hat, Room.
    let t0 = std::time::Instant::now();
    while shared.string(loader::S_OUTPUTS).is_empty() && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        shared.string(loader::S_OUTPUTS),
        format!("{B_KICK},{B_SNARE},{B_HIHAT},{B_ROOM}")
    );
    let info = loader::info(&shared).unwrap();
    let mut spec = info.lock().unwrap().spec.clone().unwrap();
    // A trim: no reload, the trims change.
    spec.pieces[0].level_db = -12.0;
    shared.set_string(loader::S_KITSPEC, &spec.text());
    let trims = plug.engine().kit.as_ref().unwrap().trims.clone();
    wait_for(&mut plug, &shared, |_| trims.get(0, 0) == -12.0);
    assert!(Arc::ptr_eq(
        &plug.engine().kit.as_ref().unwrap().data,
        &data
    ));
    // A mic layer off: a new kit without it.
    spec.pieces[0].mics[0].1 = None;
    shared.set_string(loader::S_KITSPEC, &spec.text());
    wait_for(&mut plug, &shared, |p| {
        !Arc::ptr_eq(&p.engine().kit.as_ref().unwrap().data, &data)
    });
    // A pack that is not here: the dialog's text.
    shared.set_strings(&[
        (loader::S_KIT, "NIRU-DS-NOWHERE"),
        (loader::S_KITMAP, "X"),
        (loader::S_KITSPEC, ""),
    ]);
    let t0 = std::time::Instant::now();
    while !info.lock().unwrap().error.contains("nirux samples sync") {
        assert!(t0.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(plug);
    std::fs::remove_dir_all(&t).unwrap();
}

fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|k| k.parse::<f64>().ok())
        })
        .unwrap_or(0.0)
        / 1024.0
}

/// A real pack (NIRUDRUMS_DS_PACK=folder): every kit map with all mic
/// layers and close only; RAM, RSS, load and switch times. Run alone:
/// `cargo test --release -p nirudrums real_ds_pack -- --ignored --nocapture`.
#[test]
#[ignore]
fn real_ds_pack() {
    let Some(dir) = std::env::var_os("NIRUDRUMS_DS_PACK").map(PathBuf::from) else {
        return;
    };
    let t = std::time::Instant::now();
    let d = dp::read(&dir).unwrap();
    eprintln!(
        "{}: {} files, {} pieces, {} mic layers, read in {:.2} s",
        d.name,
        d.files.len(),
        d.pieces.len(),
        d.mics.len(),
        t.elapsed().as_secs_f64()
    );
    let names = pack::kit_names(&d);
    eprintln!("kits: {names:?}, characters {:?}", dp::characters(&d));
    let base = rss_mb();
    for (label, close_only) in [("all mics", false), ("close only", true)] {
        let mut spec = pack::spec_of(&d, &names[0], "").unwrap();
        if close_only {
            for p in spec.pieces.iter_mut() {
                for m in p.mics.iter_mut() {
                    m.1 = None;
                }
            }
        }
        let t = std::time::Instant::now();
        let mut packs = Packs::default();
        let (desc, made) = pack::desc(&spec, &mut packs, None).unwrap();
        let k = loader::build(desc, Mode::Auto, 48000.0, &mut |_, _| true).unwrap();
        let secs = t.elapsed().as_secs_f64();
        let l = loader::Loaded::new(Arc::new(k));
        eprintln!(
            "{label}: {} drums, {} hits, {} files, {} channels, RAM {:.0} MB of {:.0} MB full, streaming {}, head {} frames, load {secs:.2} s, RSS {:.0} MB (+{:.0}), outputs {:?}, missing {:?}",
            spec.pieces.len(),
            l.data.samples.len(),
            l.data.files.len(),
            l.data.channels.len(),
            l.ram() as f64 / 1048576.0,
            l.data.full_bytes as f64 / 1048576.0,
            l.data.streaming,
            l.data.head_frames,
            rss_mb(),
            rss_mb() - base,
            loader::outputs_of(&l.data),
            made.missing,
        );
        drop(l);
    }
    // Switching kits within the pack (the loader thread does this while
    // the old kit plays).
    let mut packs = Packs::default();
    for n in &names {
        let spec = pack::spec_of(&d, n, "").unwrap();
        let t = std::time::Instant::now();
        let (desc, _) = pack::desc(&spec, &mut packs, None).unwrap();
        let k = loader::build(desc, Mode::Auto, 48000.0, &mut |_, _| true).unwrap();
        eprintln!(
            "switch to {n}: {:.2} s, {} drums, RAM {:.0} MB, RSS {:.0} MB",
            t.elapsed().as_secs_f64(),
            spec.pieces.len(),
            k.ram_bytes as f64 / 1048576.0,
            rss_mb()
        );
    }
}

/// NIRUDAW's sleep (and its pre-wake) goes by `Status`: a kit playing
/// only on its own outputs (every channel's MAIN off, stems) is sound,
/// and it still goes to sleep when it stops.
#[test]
fn a_kit_on_its_own_outputs_only_does_not_fall_asleep() {
    use niruaudio::plugin::{Instance, Note, Status};
    let shared = niruaudio::plugin::new_shared::<NiruDrums>();
    for b in 0..BUSES {
        shared.set(bus_param(b, B_MAIN), 0.0);
    }
    let mut inst = Instance::<NiruDrums>::new(shared.clone());
    inst.activate(48000.0, 512);
    let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
    let mut aux: Vec<Vec<f32>> = (0..BUSES * 2).map(|_| vec![0.0; 512]).collect();
    let mut run = |k: usize, note: bool| {
        let notes: Vec<Note> = if note {
            vec![Note {
                offset: 0,
                kind: on(36, 1.0),
                channel: 9,
            }]
        } else {
            Vec::new()
        };
        let outs = [l.as_mut_ptr(), r.as_mut_ptr()];
        let ptrs: Vec<[*mut f32; 2]> = aux
            .chunks_mut(2)
            .map(|c| {
                let (a, b) = c.split_at_mut(1);
                [a[0].as_mut_ptr(), b[0].as_mut_ptr()]
            })
            .collect();
        let tr = Transport {
            playing: true,
            tempo: 120.0,
            beats: Some(k as f64 * 512.0 / 48000.0 * 2.0),
            ..Default::default()
        };
        let st = unsafe {
            inst.process_full(
                &[],
                &outs,
                &notes,
                &ptrs,
                &[],
                512,
                tr,
                &mut std::iter::empty(),
            )
        };
        (st, l.iter().fold(0.0f32, |m, x| m.max(x.abs())))
    };
    // Three seconds of kicks every half second: silent main, sound.
    let mut last = Status::Silent;
    for k in 0..282 {
        let (st, main) = run(k, k % 47 == 0);
        assert_eq!(main, 0.0, "the main mix is off");
        last = st;
    }
    assert!(
        last == Status::Sound,
        "asleep while it plays on its outputs"
    );
    // Then nothing: it sleeps.
    for k in 282..282 + 470 {
        last = run(k, false).0;
    }
    assert!(last == Status::Silent);
    inst.deactivate();
}

/// The KIT view with two packs in the sample root: one click loads a
/// pack's kit, a click on a drum opens the swap list, USE swaps it,
/// Ctrl+Z brings it back, a drag changes a level, SAVE KIT saves.
#[test]
fn the_kit_view_loads_swaps_undoes_and_saves() {
    use niruaudio::gui::editor::MouseEvent;
    use niruaudio::gui::keys::KeyEvent;
    let t = tmp("ds-ui");
    let root = t.join("NIRU Drum Samples");
    ds_pack(&root, "NIRU-DS-ALPHA", 48000, true, true, 0.3);
    ds_pack(&root, "NIRU-DS-BETA", 44100, false, false, 0.9);
    // Only this test sets these (the others use absolute pack paths).
    std::env::set_var("NIRU_SAMPLE_ROOT", &root);
    std::env::set_var("XDG_DATA_HOME", t.join("data"));
    pack::INDEX.rescan();
    let t0 = std::time::Instant::now();
    while !pack::INDEX.poll().1 {
        assert!(t0.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    let shared = niruaudio::plugin::new_shared::<NiruDrums>();
    let mut plug = NiruDrums::new(48000.0, 256, shared.clone());
    let m = ui::MAIN_R;
    let click = |x: f32, y: f32| {
        let down = MouseEvent::Down {
            button: 1,
            shift: false,
            double: false,
        };
        ui::mouse(ui::MAIN, down, x - m.x, y - m.y, m, &shared);
        ui::mouse(ui::MAIN, MouseEvent::Up, x - m.x, y - m.y, m, &shared);
    };
    let e = ui::browser_entry(&shared, 0).unwrap();
    assert_eq!(e.name, "ALPHA");
    assert_eq!(e.kind, ui::EntryKind::PackKit("ALPHA".into()));
    click(60.0, ui::LIST_R.y + 3.0 + 5.0);
    assert_eq!(
        shared.string(loader::S_KIT),
        "NIRU-DS-ALPHA",
        "relative to the root"
    );
    wait_for(&mut plug, &shared, |p| {
        p.engine().kit.as_ref().unwrap().data.format == pack::FORMAT
    });
    let spec_now = |s: &Shared| loader::info(s).unwrap().lock().unwrap().spec.clone();
    let t0 = std::time::Instant::now();
    while spec_now(&shared).is_none() {
        assert!(t0.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    // The kick: the swap list, its own pack first, then the other kick.
    click(400.0, 176.0 + 9.0);
    assert!(ui::ds::swapping(&shared));
    click(
        ui::LIST_R.right() - 20.0,
        ui::LIST_R.y + 3.0 + 2.0 * ui::ROW_H + 5.0,
    );
    let beta = |s: &Shared| spec_now(s).is_some_and(|k| k.pieces[0].pack == "NIRU-DS-BETA");
    wait_for(&mut plug, &shared, |_| beta(&shared));
    let k = spec_now(&shared).unwrap();
    assert!(
        k.pieces[0].match_db.is_some(),
        "MATCH LEVEL is on by default"
    );
    assert_eq!(k.pieces[0].keys, [(String::new(), vec![36])]);
    // Ctrl+Z: the kit map's kick again.
    let z = KeyEvent {
        text: Some("z".into()),
        ctrl: true,
        ..Default::default()
    };
    assert!(ui::ds::key(&z, &shared));
    wait_for(&mut plug, &shared, |_| !beta(&shared));
    // A drag up on the snare's level.
    let (x, y) = (610.0 + 20.0, 176.0 + 18.0 + 8.0);
    let down = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    ui::mouse(ui::MAIN, down, x - m.x, y - m.y, m, &shared);
    ui::mouse(
        ui::MAIN,
        MouseEvent::Drag,
        x - m.x,
        y - 20.0 - m.y,
        m,
        &shared,
    );
    ui::mouse(
        ui::MAIN,
        MouseEvent::Up,
        x - m.x,
        y - 20.0 - m.y,
        m,
        &shared,
    );
    let up = |s: &Shared| spec_now(s).is_some_and(|k| k.pieces[1].level_db > 3.0);
    wait_for(&mut plug, &shared, |_| up(&shared));
    // SAVE KIT: in the library, listed first in KITS after the packs.
    click(880.0, 105.0);
    let lib = pack::library();
    assert_eq!(lib.len(), 1);
    assert!(lib[0].1.starts_with(t.join("data")));
    std::env::remove_var("NIRU_SAMPLE_ROOT");
    std::env::remove_var("XDG_DATA_HOME");
    drop(plug);
    std::fs::remove_dir_all(&t).unwrap();
}

#[test]
fn the_reaper_script_builds_a_track_for_every_output() {
    let lua = include_str!("../reaper/NIRUDRUMS - Build multichannel tracks.lua");
    let a = lua.find("local OUTPUTS = {").unwrap();
    let b = a + lua[a..].find('}').unwrap();
    let names: Vec<&str> = lua[a..b].split('"').skip(1).step_by(2).collect();
    assert_eq!(names, BUS_NAMES);
}

// ----- 2.0.1 -----

/// MATCH LEVEL is kept with the project (the `kitprefs` text slot), so
/// it is the same after the project opens again; it is on by default.
#[test]
fn match_level_off_is_saved_with_the_project() {
    let shared = niruaudio::plugin::new_shared::<NiruDrums>();
    assert!(!ui::ds::no_match(&shared), "on by default");
    ui::ds::set_no_match(&shared, true);
    assert!(ui::ds::no_match(&shared));
    let text = niruaudio::plugin::save_state::<NiruDrums>(&shared);
    assert!(text.contains("match=off"), "{text}");
    let back = niruaudio::plugin::new_shared::<NiruDrums>();
    assert!(niruaudio::plugin::load_state::<NiruDrums>(&back, &text));
    assert!(ui::ds::no_match(&back), "off again after loading");
    ui::ds::set_no_match(&back, false);
    assert!(!ui::ds::no_match(&back));
    assert_eq!(back.string(loader::S_KITPREFS), "");
    // A 2.0.0 project (no kitprefs): on.
    let old = text.replace("string.kitprefs", "string.unknown");
    let o = niruaudio::plugin::new_shared::<NiruDrums>();
    assert!(niruaudio::plugin::load_state::<NiruDrums>(&o, &old));
    assert!(!ui::ds::no_match(&o));
}

fn piece(pack: &str, id: &str, role: &str, key: u8) -> pack::SpecPiece {
    let mut p = pack::SpecPiece::new(pack, id, role);
    p.keys = vec![(String::new(), vec![key])];
    p
}

/// A character change keeps a swapped drum and the trims of the others;
/// the unswapped drums take the new character's mic levels.
#[test]
fn a_character_change_keeps_swaps_and_trims() {
    let base = |room: f32| KitSpec {
        name: "PACK / KIT".into(),
        pieces: ["kick", "snare", "hihat"]
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut p = piece("A", &format!("{}_A", r.to_uppercase()), r, 36 + i as u8);
                p.mics = vec![("Room".into(), Some(room))];
                p
            })
            .collect(),
    };
    let (old, new) = (base(-6.0), base(0.0));
    // Nothing edited: nothing to keep (the kit map is taken as it is).
    assert!(pack::keep_edits(&old, &old, &new).is_none());
    let mut cur = KitSpec::parse(&old.text());
    // The snare swapped for another pack's, the kick 3 dB down and tuned.
    cur.pieces[1] = piece("B", "SNARE_B", "snare", 38);
    cur.pieces[1].match_db = Some(-12.0);
    cur.pieces[0].level_db = -3.0;
    cur.pieces[0].tune = 1.5;
    let cur = KitSpec::parse(&cur.text());
    let k = pack::keep_edits(&cur, &old, &new).expect("edits kept");
    assert_eq!(k.pieces[1], cur.pieces[1], "the swap stays");
    assert_eq!(k.pieces[0].piece, "KICK_A");
    assert_eq!(k.pieces[0].level_db, -3.0);
    assert_eq!(k.pieces[0].tune, 1.5);
    assert_eq!(
        k.pieces[0].mics,
        vec![("Room".to_string(), Some(0.0))],
        "the new character's mics"
    );
    assert_eq!(k.pieces[2], new.pieces[2]);
    // A mic level the user changed stays.
    let mut cur2 = cur.clone();
    cur2.pieces[2].mics = vec![("Room".into(), Some(-20.0))];
    let k2 = pack::keep_edits(&cur2, &old, &new).unwrap();
    assert_eq!(k2.pieces[2].mics, vec![("Room".to_string(), Some(-20.0))]);
    // Kits that do not line up: not kept.
    let mut short = new.clone();
    short.pieces.pop();
    assert!(pack::keep_edits(&cur, &old, &short).is_none());
}
