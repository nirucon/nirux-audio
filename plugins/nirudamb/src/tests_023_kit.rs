//! 0.23 tests: PULSE kits. Pad names (tidy, short, own names in the
//! patch with undo), folders as kits (the rule table against many made-up
//! pack styles), round robin (names, layers, in turn and at random on the
//! audio thread without allocating), the per-pad edit (packing and baked
//! numbers), kit files, missing samples and Find again, Collect, audition
//! with the transport stopped, CHOP TO PULSE and the field recording, the
//! decoders, and that 0.22 states load as they were.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::damb::scope;
use crate::kit::{self, PadEdit, RR_CYCLE, RR_OFF, RR_RANDOM};
use crate::tests::{defaults, instance};
use niruaudio::plugin::Transport;
use std::path::{Path, PathBuf};

const SR: f32 = 48000.0;

fn private_data() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("nirudamb-data-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        std::env::set_var("XDG_DATA_HOME", &d);
        let c = std::env::temp_dir().join(format!("nirudamb-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&c);
        std::env::set_var("XDG_CONFIG_HOME", &c);
    });
}

/// A fresh folder for one test.
fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nd-kit-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A short hit of amplitude `a` (a decaying sine), as a 16-bit WAV.
fn hit_wav(path: &Path, a: f32, len: usize) {
    let x: Vec<f32> = (0..len)
        .map(|i| a * (i as f32 * 0.07).sin() * (-(i as f32) / (len as f32 / 5.0)).exp())
        .collect();
    std::fs::write(path, niruaudio::wav::write(48000, 16, false, &[x])).unwrap();
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, s| a.max(s.abs()))
}

fn pulse_only() -> Vec<f32> {
    let mut v = defaults();
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = 1.0;
    }
    v[P_RUN] = 0.0;
    v[P_HUMAN] = 0.0;
    v[P_SWING] = 0.0;
    v[P_SEND_A] = 0.0;
    v[P_SEND_B] = 0.0;
    v[P_LEVEL] = -6.0;
    v
}

fn stopped() -> Transport {
    Transport {
        playing: false,
        tempo: 120.0,
        beats: Some(0.0),
        ..Default::default()
    }
}

fn step(p: &mut NiruDamb, v: &[f32], n: usize) -> (Vec<f32>, Vec<f32>) {
    let (l, r, _) = step_counted(p, v, n);
    (l, r)
}

/// Render `n` samples; also the heap allocations the audio thread made.
fn step_counted(p: &mut NiruDamb, v: &[f32], n: usize) -> (Vec<f32>, Vec<f32>, u64) {
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let a0 = crate::tests::alloc_count::this_thread();
    for (cl, cr) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        p.damb.process(v, &stopped(), &[], cl, cr, &mut []);
    }
    let a = crate::tests::alloc_count::this_thread() - a0;
    (l, r, a)
}

/// Run until `f` holds (the loader works on its own thread).
fn wait(p: &mut NiruDamb, v: &[f32], what: &str, f: impl Fn(&NiruDamb) -> bool) {
    let t0 = std::time::Instant::now();
    while !f(p) {
        assert!(t0.elapsed().as_secs() < 20, "never: {what}");
        step(p, v, 512);
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
}

// ---------------------------------------------------------------- names

#[test]
fn file_names_become_tidy_pad_names() {
    // Made-up names in the styles packs use.
    let cases = [
        ("01_Kick_Deep", "Kick Deep"),
        ("001 - snare tight", "Snare Tight"),
        ("BD-Low Boom", "Low Boom"),
        ("[Kit 3] Rim Click", "Rim Click"),
        ("(Dry) clap_wide", "Clap Wide"),
        ("XK7_Hat_Closed_02", "Hat Closed 02"),
        ("DRM-snare-ghost", "Snare Ghost"),
        ("KICK_BIG_ROOM", "Kick Big Room"),
        ("kick", "Kick"),
        ("08. Tom Low", "Tom Low"),
        ("12 Perc Wood Block final", "Perc Wood Block"),
        ("Ride Bell 44k 24bit", "Ride Bell"),
        ("Shaker_loose_stereo", "Shaker Loose"),
        ("Kit 2 Crash Dark", "Crash Dark"),
        ("myKickDrum", "MyKickDrum"),
        ("808", "808"),
        ("BD", "BD"),
        ("SD 909", "SD 909"),
        ("Thunder.Roll.Long", "Thunder Roll Long"),
        ("  __Noise   burst__ ", "Noise Burst"),
        ("Ångström_klang", "Ångström Klang"),
        ("03-HH-open", "Open"),
    ];
    for (stem, want) in cases {
        assert_eq!(kit::tidy_name(stem), want, "{stem:?}");
    }
    // A name with nothing left keeps the file's stem.
    assert_eq!(kit::auto_name("/x/001.wav", false).as_deref(), Some("001"));
    assert_eq!(kit::auto_name("", false), None);
    // A round robin pad is named after what its layers share.
    assert_eq!(
        kit::auto_name("/s/Kick_Room_2.wav", true).as_deref(),
        Some("Kick Room")
    );
}

#[test]
fn short_names_fit_the_lanes() {
    assert_eq!(kit::short_name("Kick", 11), "Kick");
    for (name, max) in [
        ("Kick Deep Room", 11),
        ("The Snare of the Night", 11),
        ("Tambourine Shake Loose", 11),
        ("Supercalifragilistic", 8),
        ("Hat Closed 02", 9),
        ("A", 3),
    ] {
        let s = kit::short_name(name, max);
        assert!(s.chars().count() <= max.max(3), "{name} -> {s}");
        assert!(!s.is_empty());
    }
    // Numbers stay whole.
    assert!(kit::short_name("Hat Closed 02", 9).ends_with("02"));
    let k = kit::short_name("Kick Deep Room", 11);
    assert!(k.starts_with('K') && k.chars().count() <= 11, "{k}");
}

#[test]
fn own_names_live_in_the_patch_undo_and_mark_the_project_changed() {
    let p = instance(SR);
    let s = &p.shared;
    // A 0.22 pad: the voice's name.
    for v in 0..PULSE_VOICES {
        assert_eq!(kit::pad_name(s, v), PULSE_NAMES[v]);
        assert!(kit::pad_edit(s, v).is_plain());
    }
    s.set_string(STR_PULSE + 2, "/samples/03_Taiko_Big.wav");
    assert_eq!(kit::pad_name(s, 2), "Taiko Big");
    s.user_log_on
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = s.take_dirty();
    kit::set_user_name(s, 2, "Big Ö drum");
    assert_eq!(kit::pad_name(s, 2), "Big Ö drum");
    assert!(s.take_dirty(), "the host is told the project changed");
    let mut log = Vec::new();
    s.take_data_log(&mut log);
    assert!(
        matches!(log.first(), Some(niruaudio::shared::DataEdit::Begin))
            && matches!(log.last(), Some(niruaudio::shared::DataEdit::End))
            && log.len() > 2,
        "one undo step: {log:?}"
    );
    // The name sticks when the sample changes; an empty name follows the
    // file again.
    s.set_string(STR_PULSE + 2, "/samples/other.wav");
    assert_eq!(kit::pad_name(s, 2), "Big Ö drum");
    kit::set_user_name(s, 2, "");
    assert_eq!(kit::pad_name(s, 2), "Other");
    // Clearing the sample: the voice's own name again.
    s.set_string(STR_PULSE + 2, "");
    assert_eq!(kit::pad_name(s, 2), PULSE_NAMES[2]);
    // Long names are cut at a character, in 24 bytes.
    let w = kit::name_words("ÅÅÅÅÅÅÅÅÅÅÅÅÅÅ");
    assert_eq!(kit::words_name(&w), "ÅÅÅÅÅÅÅÅÅÅÅÅ");
    // In the saved state: the data words.
    kit::set_user_name(s, 5, "Heart");
    let words: Vec<u32> = (0..DATA_LEN).map(|i| s.data_get(i)).collect();
    let q = instance(SR);
    for (i, w) in words.iter().enumerate() {
        q.shared.data_set(i, *w);
    }
    assert_eq!(kit::pad_name(&q.shared, 5), "Heart");
}

// ---------------------------------------------------------------- folders

fn names(list: &[&str]) -> Vec<PathBuf> {
    list.iter()
        .map(|n| PathBuf::from(format!("/pack/{n}")))
        .collect()
}

fn lane_of(plan: &kit::FolderPlan, file: &str) -> Option<usize> {
    plan.lanes.iter().position(|e| {
        e.as_ref()
            .is_some_and(|e| e.path.file_name().unwrap().to_string_lossy() == file)
    })
}

#[test]
fn folders_go_to_lanes_by_the_rule_table() {
    let files = names(&[
        "01_Kick_Deep.wav",
        "02_Snare_Tight.wav",
        "03_HH_Closed.wav",
        "04_Clap_Wide.wav",
        "05_Tom_Low.wav",
        "06_Crash_Dark.wav",
        "07_Shaker.wav",
        "08_Metal_Anvil.wav",
        "09_Noise_Burst.wav",
    ]);
    let plan = kit::plan_files(&files);
    assert_eq!(lane_of(&plan, "01_Kick_Deep.wav"), Some(HEART_V));
    assert_eq!(
        lane_of(&plan, "02_Snare_Tight.wav"),
        Some(0),
        "snare: frame drum"
    );
    assert_eq!(lane_of(&plan, "03_HH_Closed.wav"), Some(4), "hat: chains");
    assert_eq!(lane_of(&plan, "05_Tom_Low.wav"), Some(2), "tom: taiko");
    assert_eq!(lane_of(&plan, "04_Clap_Wide.wav"), Some(3), "clap: bones");
    assert_eq!(
        lane_of(&plan, "06_Crash_Dark.wav"),
        Some(7),
        "crash: thunder"
    );
    assert_eq!(
        lane_of(&plan, "08_Metal_Anvil.wav"),
        Some(6),
        "metal: clank"
    );
    // Eight lanes, nine sounds: one is spare.
    assert_eq!(plan.lanes.iter().flatten().count(), 8);
    assert_eq!(plan.spare.len(), 1);
    // The names are tidy.
    assert_eq!(plan.lanes[HEART_V].as_ref().unwrap().name, "Kick Deep");
}

const HEART_V: usize = 5;

#[test]
fn many_pack_styles_find_their_lanes() {
    // (file, rule kind) for made-up names in many styles.
    let cases = [
        ("BD_808_long.wav", "Kick"),
        ("kick-03.wav", "Kick"),
        ("KD Punchy.aif", "Kick"),
        ("XYZ_Kicks_Hard.flac", "Kick"),
        ("bassdrum soft.wav", "Kick"),
        ("SD_ghost.wav", "Snare"),
        ("snr_crack.wav", "Snare"),
        ("Snare-Brush.wav", "Snare"),
        ("CH_tight.wav", "Hat"),
        ("OH 2.wav", "Hat"),
        ("HiHat_pedal.wav", "Hat"),
        ("hats_loose.ogg", "Hat"),
        ("ClosedHat.wav", "Hat"),
        ("Tom_Hi.wav", "Tom"),
        ("LT soft.wav", "Tom"),
        ("Conga_slap.wav", "Tom"),
        ("Clap_Room.wav", "Clap or rim"),
        ("RimShot.wav", "Clap or rim"),
        ("CP 909.wav", "Clap or rim"),
        ("Perc_Woodblock.wav", "Percussion"),
        ("Clave.wav", "Percussion"),
        ("Cowbell.wav", "Percussion"),
        ("Shaker_fast.wav", "Shaker"),
        ("Tambourine.wav", "Shaker"),
        ("Crash_Long.wav", "Cymbal"),
        ("Ride Bell.wav", "Cymbal"),
        ("china.wav", "Cymbal"),
        ("Anvil_hit.wav", "Metal"),
        ("pipe scrape.wav", "Metal"),
        ("FX_Riser.wav", "Noise or FX"),
        ("Impact Big.wav", "Noise or FX"),
        ("noise_burst.wav", "Noise or FX"),
    ];
    for (f, kind) in cases {
        let stem = Path::new(f)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let r = kit::classify(&stem).map(|r| kit::RULES[r].kind);
        assert_eq!(r, Some(kind), "{f}");
    }
    // Words that only look like one do not count.
    for f in ["Shadow", "Ridge", "Hatchet", "Tomato pad", "Snap pea"] {
        let r = kit::classify(f).map(|r| kit::RULES[r].kind);
        assert!(
            !matches!(r, Some("Cymbal") | Some("Hat") | Some("Tom")) || f == "Snap pea",
            "{f}: {r:?}"
        );
    }
    // Unnamed sounds fill the free lanes in order.
    let plan = kit::plan_files(&names(&["a.wav", "b.wav", "Kick.wav"]));
    assert_eq!(lane_of(&plan, "Kick.wav"), Some(HEART_V));
    assert_eq!(lane_of(&plan, "a.wav"), Some(0));
    assert_eq!(lane_of(&plan, "b.wav"), Some(1));
    // Two kicks: the second goes to the next kick lane.
    let plan = kit::plan_files(&names(&[
        "Kick A.wav",
        "Kick Sub.wav",
        "Kick Top.wav",
        "Kick X.wav",
    ]));
    assert_eq!(lane_of(&plan, "Kick A.wav"), Some(HEART_V));
    assert_eq!(lane_of(&plan, "Kick Sub.wav"), Some(1));
    assert_eq!(lane_of(&plan, "Kick Top.wav"), Some(2));
    assert_eq!(lane_of(&plan, "Kick X.wav"), Some(0), "then any free lane");
}

#[test]
fn round_robin_names_group_into_one_pad() {
    for (s, want) in [
        ("kick_1", Some(("kick", 1))),
        ("Kick-2", Some(("kick", 2))),
        ("kick 03", Some(("kick", 3))),
        ("Snare_RR2", Some(("snare", 2))),
        ("snare rr 4", Some(("snare", 4))),
        ("hat-a", Some(("hat", 1))),
        ("hat_c", Some(("hat", 3))),
        ("kick", None),
        ("808", None),
        ("kick808", None),
        ("hat-z", None),
    ] {
        let got = kit::rr_split(s);
        assert_eq!(got.as_ref().map(|(b, n)| (b.as_str(), *n)), want, "{s}");
    }
    let plan = kit::plan_files(&names(&[
        "Kick_1.wav",
        "Kick_2.wav",
        "Kick_3.wav",
        "Snare-a.wav",
        "Snare-b.wav",
        "Tom 1.wav",
        "Tom 2.wav",
        "Hat_1.wav",
    ]));
    let k = plan.lanes[HEART_V].as_ref().unwrap();
    assert_eq!((k.layers, k.name.as_str()), (3, "Kick"));
    assert_eq!(plan.lanes[0].as_ref().unwrap().layers, 2, "snare a, b");
    // Toms are separate drums, and a lone "_1" is a file of its own.
    let toms = plan
        .lanes
        .iter()
        .flatten()
        .filter(|e| e.name.starts_with("Tom"))
        .count();
    assert_eq!(toms, 2);
    assert!(plan
        .lanes
        .iter()
        .flatten()
        .any(|e| e.name == "Hat 1" && e.layers == 1));
}

// ---------------------------------------------------------------- the edit

#[test]
fn pad_edits_pack_into_two_words() {
    assert_eq!(PadEdit::default().pack(), [0, 0]);
    assert_eq!(PadEdit::unpack([0, 0]), PadEdit::default());
    let e = PadEdit {
        start: 0.25,
        end: 0.75,
        reverse: true,
        rr: RR_RANDOM,
        fade_in_ms: 20.0,
        fade_out_ms: 150.0,
    };
    let w = e.pack();
    let b = PadEdit::unpack(w);
    assert!((b.start - 0.25).abs() < 1e-4 && (b.end - 0.75).abs() < 1e-4);
    assert_eq!(
        (b.reverse, b.rr, b.fade_in_ms, b.fade_out_ms),
        (true, RR_RANDOM, 20.0, 150.0)
    );
    assert_eq!(w, [0x4000_4000, 0x001e_0a05]);
    // Limits.
    let m = PadEdit {
        fade_in_ms: 9999.0,
        fade_out_ms: 9999.0,
        ..Default::default()
    };
    let u = PadEdit::unpack(m.pack());
    assert_eq!((u.fade_in_ms, u.fade_out_ms), (510.0, 1275.0));
    assert!(PadEdit {
        rr: RR_CYCLE,
        ..Default::default()
    }
    .sound_plain());
}

#[test]
fn baking_trims_reverses_and_fades_the_same_every_time() {
    let x: Vec<f32> = (0..48_000)
        .map(|i| ((i % 100) as f32 / 100.0) - 0.5)
        .collect();
    // Plain: the file.
    let s = kit::bake(&[(&x, 48_000.0)], &PadEdit::default(), "p");
    assert_eq!(s.l, x);
    assert!(s.layers.is_empty());
    // Trimmed to the middle half: a short fade where it was cut.
    let e = PadEdit {
        start: 0.25,
        end: 0.75,
        ..Default::default()
    };
    let s = kit::bake(&[(&x, 48_000.0)], &e, "p");
    assert_eq!(s.l.len(), 24_000);
    assert_eq!(s.l[0], 0.0, "faded in from silence");
    assert_eq!(s.l[100], x[12_100]);
    assert_eq!(*s.l.last().unwrap(), 0.0, "faded out");
    // Reversed: the end first.
    let r = kit::bake(
        &[(&x, 48_000.0)],
        &PadEdit {
            reverse: true,
            ..Default::default()
        },
        "p",
    );
    assert_eq!(r.l[0], x[47_999]);
    assert_eq!(r.l[47_999], x[0]);
    // Fades: raised cosine, the sum of the samples is a golden number.
    let f = kit::bake(
        &[(&vec![1.0f32; 4800], 48_000.0)],
        &PadEdit {
            fade_in_ms: 10.0,
            fade_out_ms: 20.0,
            ..Default::default()
        },
        "p",
    );
    let sum: f64 = f.l.iter().map(|v| *v as f64).sum();
    assert!((sum - (4800.0 - 240.0 - 480.0)).abs() < 1.0, "{sum}");
    assert_eq!(f.l[0], 0.0);
    assert!((f.l[480] - 1.0).abs() < 1e-6);
    assert!((f.l[240] - 0.5).abs() < 1e-3, "half way: {}", f.l[240]);
    // Layers of another rate are brought to the first's, one after another.
    let a = vec![0.5f32; 1000];
    let b = vec![0.25f32; 500];
    let s = kit::bake(
        &[(&a, 48_000.0), (&b, 24_000.0)],
        &PadEdit {
            rr: RR_CYCLE,
            ..Default::default()
        },
        "p",
    );
    assert_eq!(s.layers, vec![(0, 1000), (1000, 2000)]);
    assert!(!s.rr_random);
    assert_eq!(s.l[1500], 0.25);
}

// ---------------------------------------------------------------- the engine

#[test]
fn round_robin_plays_layers_in_turn_and_at_random_without_allocating() {
    let dir = temp("rr");
    for (k, a) in [(1, 0.2f32), (2, 0.5), (3, 0.9)] {
        hit_wav(&dir.join(format!("Kick_{k}.wav")), a, 2400);
    }
    hit_wav(&dir.join("Kick Other.wav"), 0.1, 2400);
    let first = dir.join("Kick_1.wav");
    let layers = kit::rr_layers(&first);
    assert_eq!(layers.len(), 3, "{layers:?}");
    let mut p = instance(SR);
    let v = pulse_only();
    p.shared.apply(&v, "test", false);
    let e = PadEdit {
        rr: RR_CYCLE,
        ..Default::default()
    };
    kit::set_pad_edit(&p.shared, 5, &e);
    p.shared.set_string(STR_PULSE + 5, first.to_str().unwrap());
    wait(&mut p, &v, "three layers", |p| {
        p.damb.pulse.samples[5]
            .as_ref()
            .is_some_and(|s| s.layers.len() == 3)
    });
    assert_eq!(p.shared.scope[scope::PAD_LAYERS + 5].get(), 3.0);
    // Levels settled.
    step(&mut p, &v, 24_000);
    // Six hits: 1 2 3 1 2 3 by their loudness.
    let mut peaks = Vec::new();
    let mut allocs = 0;
    for _ in 0..6 {
        p.damb.pulse.play(0, 5, 1.0);
        let (l, _, d) = step_counted(&mut p, &v, 4096);
        allocs += d;
        peaks.push(peak(&l));
    }
    assert_eq!(allocs, 0, "round robin allocated on the audio thread");
    assert!(peaks[0] < peaks[1] && peaks[1] < peaks[2], "{peaks:?}");
    assert!(peaks[3] < peaks[4] && peaks[4] < peaks[5], "{peaks:?}");
    for k in 0..3 {
        let (a, b) = (peaks[k], peaks[k + 3]);
        assert!((a - b).abs() < 0.1 * a, "layer {k} again: {peaks:?}");
    }
    // At random: never the same layer twice in a row, and the same order
    // every time (the seed).
    let order = |seed_run: usize| -> Vec<u8> {
        let mut p = instance(SR);
        p.shared.apply(&v, "test", false);
        kit::set_pad_edit(
            &p.shared,
            5,
            &PadEdit {
                rr: RR_RANDOM,
                ..Default::default()
            },
        );
        p.shared.set_string(STR_PULSE + 5, first.to_str().unwrap());
        wait(&mut p, &v, "random layers", |p| {
            p.damb.pulse.samples[5]
                .as_ref()
                .is_some_and(|s| s.rr_random)
        });
        let _ = seed_run;
        (0..12)
            .map(|_| {
                p.damb.pulse.play(0, 5, 1.0);
                step(&mut p, &v, 512);
                p.damb.pulse.rr_last[5]
            })
            .collect()
    };
    let a = order(0);
    assert_eq!(a, order(1));
    assert!(a.windows(2).all(|w| w[0] != w[1]), "{a:?}");
    assert!((0..3u8).all(|k| a.contains(&k)), "{a:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_edited_pad_plays_its_slice_backwards() {
    let dir = temp("edit");
    // A ramp up: reversed, the hit starts loud.
    let x: Vec<f32> = (0..9600).map(|i| i as f32 / 9600.0 * 0.8).collect();
    let path = dir.join("ramp.wav");
    std::fs::write(&path, niruaudio::wav::write(48000, 32, true, &[x])).unwrap();
    let mut p = instance(SR);
    let v = pulse_only();
    p.shared.apply(&v, "test", false);
    kit::set_pad_edit(
        &p.shared,
        1,
        &PadEdit {
            reverse: true,
            end: 0.5,
            ..Default::default()
        },
    );
    p.shared.set_string(STR_PULSE + 1, path.to_str().unwrap());
    wait(&mut p, &v, "the baked pad", |p| {
        p.damb.pulse.samples[1]
            .as_ref()
            .is_some_and(|s| s.l.len() == 4800)
    });
    let s = p.damb.pulse.samples[1].clone().unwrap();
    assert!(
        s.l[100] > 0.35 && s.l[4700] < 0.02,
        "{} {}",
        s.l[100],
        s.l[4700]
    );
    assert_eq!(s.l[0], 0.0, "a cut inside the sound fades in");
    // The patch state keeps the edit: a patch made from it bakes the same.
    let words = kit::edit_words(&p.shared, 1);
    assert_eq!(
        kit::PadEdit::unpack(words).end,
        kit::pad_edit(&p.shared, 1).end
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clicking_a_pad_plays_it_with_the_transport_stopped() {
    let mut p = instance(SR);
    let v = pulse_only();
    p.shared.apply(&v, "test", false);
    step(&mut p, &v, 1024);
    let before = p.damb.pulse.log.len();
    // The editor's click: the hand-off's queue, read on the audio thread.
    crate::live::play_pulse(&p.shared, 3, 0.85);
    let (l, r, allocs) = step_counted(&mut p, &v, 4096);
    assert_eq!(allocs, 0);
    assert_eq!(p.damb.pulse.log.len(), before + 1);
    assert_eq!(p.damb.pulse.log.last().map(|h| h.1), Some(3));
    assert!(peak(&l).max(peak(&r)) > 1e-3, "heard");
}

// ---------------------------------------------------------------- kits

#[test]
fn kits_save_and_load_with_names_and_edits() {
    private_data();
    let dir = temp("kitfile");
    hit_wav(&dir.join("Kick.wav"), 0.5, 1200);
    let p = instance(SR);
    let s = &p.shared;
    s.set_string(STR_PULSE + 5, dir.join("Kick.wav").to_str().unwrap());
    kit::set_user_name(s, 5, "Boom \"quoted\"");
    let e = PadEdit {
        start: 0.1,
        fade_out_ms: 50.0,
        ..Default::default()
    };
    kit::set_pad_edit(s, 5, &e);
    let k = kit::kit_of(s, "Night Kit");
    let text = kit::write_kit(&k, Some(&dir));
    assert!(text.starts_with("# NIRUDAMB kit"));
    assert!(text.contains("pad6_rel = \"Kick.wav\""), "{text}");
    let back = kit::parse_kit(&text, Some(&dir));
    assert_eq!(back, k);
    // Moved with its samples: found by the relative path.
    let moved = temp("kitfile-moved");
    std::fs::copy(dir.join("Kick.wav"), moved.join("Kick.wav")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let back = kit::parse_kit(&text, Some(&moved));
    assert_eq!(back.pads[5].path, moved.join("Kick.wav").to_string_lossy());
    // Into another patch: one step, names and edits along.
    let q = instance(SR);
    kit::apply_kit(&q.shared, &back);
    assert_eq!(kit::pad_name(&q.shared, 5), "Boom \"quoted\"");
    assert_eq!(kit::pad_edit(&q.shared, 5).pack(), e.pack());
    assert_eq!(q.shared.string(STR_PULSE + 5), back.pads[5].path);
    // The kits folder.
    let path = kit::save_kit(s, "Night/Kit").unwrap();
    assert!(path.ends_with("kits/Night Kit.kit"), "{path:?}");
    assert!(kit::list_kits().iter().any(|(n, _)| n == "Night/Kit"));
    let r = kit::read_kit(&path).unwrap();
    assert_eq!(r.pads[5].name, "Boom \"quoted\"");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&moved);
}

#[test]
fn missing_samples_are_marked_and_found_again() {
    let dir = temp("missing");
    let a = dir.join("a");
    let b = dir.join("b").join("deeper");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    hit_wav(&a.join("Snare Tight.wav"), 0.4, 3000);
    hit_wav(&a.join("Kick.wav"), 0.7, 2000);
    let mut p = instance(SR);
    let v = pulse_only();
    p.shared.apply(&v, "test", false);
    p.shared
        .set_string(STR_PULSE, a.join("Snare Tight.wav").to_str().unwrap());
    p.shared
        .set_string(STR_PULSE + 5, a.join("Kick.wav").to_str().unwrap());
    // The loader signs the files (size and hash).
    wait(&mut p, &v, "signed", |p| {
        p.shared.data_get(pad_word(5, PAD_HASH)) != 0
    });
    wait(&mut p, &v, "signed", |p| {
        p.shared.data_get(pad_word(0, PAD_HASH)) != 0
    });
    assert_eq!(p.shared.scope[scope::PAD_MISSING].get(), 0.0);
    // Moved: the snare keeps its name, the kick is renamed.
    std::fs::rename(a.join("Snare Tight.wav"), b.join("Snare Tight.wav")).unwrap();
    std::fs::rename(a.join("Kick.wav"), b.join("renamed.wav")).unwrap();
    wait(&mut p, &v, "marked missing", |p| {
        p.shared.scope[scope::PAD_MISSING].get() as u32 == 0b10_0001
    });
    let miss = kit::missing(&p.shared);
    assert_eq!(miss.len(), 2);
    let roots = kit::find_roots(&miss, None);
    assert_eq!(roots[0], a, "nearest first");
    let found = kit::find_again(&miss, &roots);
    assert_eq!(found.len(), 2, "{found:?}");
    let get = |slot: usize| found.iter().find(|f| f.0 == slot).map(|f| f.1.clone());
    assert_eq!(
        get(STR_PULSE),
        Some(b.join("Snare Tight.wav").to_string_lossy().to_string())
    );
    assert_eq!(
        get(STR_PULSE + 5),
        Some(b.join("renamed.wav").to_string_lossy().to_string()),
        "by size and hash"
    );
    // A file of the same name but other content is not taken.
    let other = kit::Missing {
        slot: STR_PULSE + 1,
        path: a.join("Snare Tight.wav").to_string_lossy().to_string(),
        size: 12,
        hash: 34,
    };
    assert!(kit::find_again(&[other], &roots).is_empty());
    for (slot, f) in &found {
        p.shared.set_string(*slot, f);
    }
    wait(&mut p, &v, "nothing missing", |p| {
        p.shared.scope[scope::PAD_MISSING].get() == 0.0
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn collect_copies_samples_and_the_set_moves_whole() {
    let dir = temp("collect");
    let src = dir.join("src");
    let rr = dir.join("rr");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&rr).unwrap();
    hit_wav(&src.join("Drone.wav"), 0.3, 1000);
    hit_wav(&rr.join("Hat_1.wav"), 0.3, 1000);
    hit_wav(&rr.join("Hat_2.wav"), 0.4, 1000);
    // A second file of the same name from elsewhere.
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    hit_wav(&other.join("Drone.wav"), 0.6, 1000);
    // A user patch file that uses them, and a set list naming it.
    let patch = format!(
        "name = \"My Patch\"\n[strings]\nsample1 = \"{}\"\nsample2 = \"{}\"\n",
        src.join("Drone.wav").display(),
        other.join("Drone.wav").display()
    );
    let ppath = dir.join("My Patch.toml");
    std::fs::write(&ppath, &patch).unwrap();
    let set = dir.join("gig.txt");
    std::fs::write(
        &set,
        crate::live::write_set(
            "Gig",
            &[ppath.to_string_lossy().to_string(), "Blood Altar".into()],
        ),
    )
    .unwrap();
    let dest = dir.join("Gig collected");
    let files = vec![
        (
            STR_SAMPLE,
            src.join("Drone.wav").to_string_lossy().to_string(),
            false,
        ),
        (
            STR_PULSE + 4,
            rr.join("Hat_1.wav").to_string_lossy().to_string(),
            true,
        ),
    ];
    let (name, refs) = crate::live::parse_set(&std::fs::read_to_string(&set).unwrap());
    let known = crate::live::known_patches(crate::FACTORY);
    let res = kit::collect(&dest, &files, Some((&set, &name, &refs)), &known);
    assert!(res.failed.is_empty(), "{:?}", res.failed);
    let samples = dest.join("samples");
    assert!(samples.join("Drone.wav").is_file());
    assert!(
        samples.join("Drone 2.wav").is_file(),
        "the other drone kept apart"
    );
    assert!(
        samples.join("Hat_2.wav").is_file(),
        "round robin layers along"
    );
    assert_eq!(res.copied, 4);
    assert!(res.slots.contains(&(
        STR_SAMPLE,
        samples.join("Drone.wav").to_string_lossy().to_string()
    )));
    // The patch, written relative, and the set naming it by file.
    let pt = std::fs::read_to_string(dest.join("My Patch.toml")).unwrap();
    assert!(pt.contains("sample1 = \"samples/Drone.wav\""), "{pt}");
    assert!(pt.contains("sample2 = \"samples/Drone 2.wav\""), "{pt}");
    let new_set = res.set.unwrap();
    let (_, nrefs) = crate::live::parse_set(&std::fs::read_to_string(&new_set).unwrap());
    assert_eq!(
        nrefs,
        vec!["./My Patch.toml".to_string(), "Blood Altar".to_string()]
    );
    // Moved elsewhere, the set still opens its patch.
    let moved = dir.join("moved");
    std::fs::rename(&dest, &moved).unwrap();
    let r = kit::set_refs(nrefs, Some(&moved));
    assert_eq!(r[0], moved.join("./My Patch.toml").to_string_lossy());
    assert_eq!(r[1], "Blood Altar");
    let p =
        niruaudio::preset::parse_preset(&PARAMS, &std::fs::read_to_string(&r[0]).unwrap(), false);
    let s1 = p
        .strings
        .iter()
        .find(|(k, _)| k == "sample1")
        .map(|(_, v)| v.clone())
        .unwrap();
    let full = niruaudio::preset::resolve_path(&s1, Some(&moved));
    assert!(Path::new(&full).is_file(), "{full}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- chop

/// Clicks at known places in a quiet drone.
fn clicks(at: &[usize], len: usize) -> Vec<f32> {
    let mut x: Vec<f32> = (0..len).map(|i| 0.002 * (i as f32 * 0.01).sin()).collect();
    for &a in at {
        for k in 0..2400 {
            if a + k < len {
                x[a + k] += 0.7 * (k as f32 * 0.3).sin() * (-(k as f32) / 400.0).exp();
            }
        }
    }
    x
}

#[test]
fn chop_finds_the_hits() {
    let at = [0, 12_000, 30_000, 41_000, 70_000];
    let x = clicks(&at, 96_000);
    let a = crate::chop::analyse(&x, 48_000.0);
    let o = crate::chop::onsets(&a, 0.5, 8);
    assert_eq!(o.len(), at.len(), "{o:?}");
    for (g, w) in o.iter().zip(at) {
        assert!(g.abs_diff(w) < 400, "{g} vs {w}");
    }
    // Fewer slices: the strongest; the start is always one.
    let o3 = crate::chop::onsets(&a, 0.5, 3);
    assert_eq!(o3.len(), 3);
    assert_eq!(o3[0], o[0]);
    // The slices end where the sound dies, before the next.
    let sl = crate::chop::slices(&a, &o);
    for (k, (s, e)) in sl.iter().enumerate() {
        assert!(e > s);
        if k + 1 < sl.len() {
            assert!(*e <= sl[k + 1].0);
        }
        assert!(e - s < 20_000, "silent tail cut: {s} {e}");
    }
    // Written as WAVs with fades.
    let dir = temp("chop");
    let files =
        crate::chop::write_slices(std::slice::from_ref(&x), 48_000.0, &sl, &dir, "Loop 1").unwrap();
    assert_eq!(files.len(), 5);
    let w = niruaudio::wav::parse(&std::fs::read(&files[1]).unwrap()).unwrap();
    assert_eq!(w.channels[0][0], 0.0);
    assert!(peak(&w.channels[0]) > 0.3);
    // Silence and very short sounds do not panic.
    let z = crate::chop::analyse(&[0.0; 100], 48_000.0);
    assert_eq!(crate::chop::onsets(&z, 1.0, 8), vec![0]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_field_recording_starts_at_once_and_lands_in_the_chops_folder() {
    private_data();
    let mut p = instance(SR);
    let v = pulse_only();
    p.shared.apply(&v, "test", false);
    step(&mut p, &v, 512);
    let h = crate::live::handoff_for(&p.shared).unwrap();
    h.kit
        .field_secs
        .store(1, std::sync::atomic::Ordering::Release);
    let input = clicks(&[1000, 20_000], 48_000 + 4096);
    let mut pos = 0;
    let t0 = std::time::Instant::now();
    let mut allocs = 0;
    let mut saw = false;
    loop {
        let done = h.kit.field_done.lock().unwrap().clone();
        if let Some(path) = done {
            assert!(path.contains("chops"), "{path}");
            let (ch, rate) = crate::audiofile::decode(Path::new(&path)).unwrap();
            assert_eq!(rate, 48_000);
            assert_eq!(ch[0].len(), 48_000);
            assert!(peak(&ch[0]) > 0.1, "the input was recorded");
            let a = crate::chop::analyse(&crate::chop::mono(&ch), 48_000.0);
            assert!(crate::chop::onsets(&a, 0.5, 8).len() >= 2);
            let _ = std::fs::remove_file(&path);
            break;
        }
        assert!(t0.elapsed().as_secs() < 30, "no field recording");
        let st = p.shared.scope[scope::RS_STATE].get();
        saw |= st == crate::live::RS_RECORDING;
        // The input: the buffer the host passes in.
        let mut l: Vec<f32> = (0..256)
            .map(|i| input.get(pos + i).copied().unwrap_or(0.0))
            .collect();
        let mut r = l.clone();
        let a0 = crate::tests::alloc_count::this_thread();
        p.damb.process(&v, &stopped(), &[], &mut l, &mut r, &mut []);
        if st == crate::live::RS_RECORDING {
            allocs += crate::tests::alloc_count::this_thread() - a0;
            pos += 256;
        } else {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    assert!(saw);
    assert_eq!(allocs, 0);
    assert_eq!(p.shared.scope[scope::RS_STATE].get(), crate::live::RS_IDLE);
}

// ---------------------------------------------------------------- files

#[test]
fn aiff_and_wav_decode_alike() {
    let dir = temp("aiff");
    let x: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    std::fs::write(
        dir.join("a.aif"),
        crate::audiofile::write_aiff(44_100, &[x.clone(), x.clone()]),
    )
    .unwrap();
    std::fs::write(
        dir.join("a.wav"),
        niruaudio::wav::write(44_100, 16, false, &[x.clone(), x.clone()]),
    )
    .unwrap();
    let (a, ra) = crate::audiofile::decode(&dir.join("a.aif")).unwrap();
    let (w, rw) = crate::audiofile::decode(&dir.join("a.wav")).unwrap();
    assert_eq!((ra, rw), (44_100, 44_100));
    assert_eq!(a.len(), 2);
    for (p, q) in a[0].iter().zip(&w[0]) {
        assert!((p - q).abs() < 1e-4);
    }
    // Not audio, missing, empty: an error, never a panic.
    std::fs::write(dir.join("bad.wav"), b"hello").unwrap();
    assert!(crate::audiofile::decode(&dir.join("bad.wav")).is_err());
    assert_eq!(
        crate::audiofile::decode(&dir.join("none.wav")).unwrap_err(),
        "not found"
    );
    assert!(crate::audiofile::is_audio(Path::new("x.FLAC")));
    assert!(!crate::audiofile::is_audio(Path::new("x.txt")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_states_load_as_they_were() {
    // A 0.22 patch: no pad words, plain samples play as before.
    let p = instance(SR);
    for v in 0..PULSE_VOICES {
        assert_eq!(kit::user_name(&p.shared, v), "");
        assert_eq!(kit::edit_of(None, v), PadEdit::default());
        assert_eq!(kit::edit_of(Some(&[0u32; 10]), v), PadEdit::default());
    }
    // A plain pad is the mono file, the same as 0.22 loaded it.
    let dir = temp("old");
    hit_wav(&dir.join("x.wav"), 0.5, 500);
    let mut cache = crate::live::SampleCache::default();
    let path = dir.join("x.wav").to_string_lossy().to_string();
    let a = kit::pad_sample(&mut cache, &path, &PadEdit::default()).unwrap();
    let b = cache.get_mono(&path).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    assert_eq!(kit::edit_of(None, 0).rr, RR_OFF);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- the page

fn key_text(d: &mut crate::tests::mouse::Driver, t: &str, shift: bool) {
    let c = t.chars().next().unwrap();
    let ev = niruaudio::gui::keys::KeyEvent {
        sym: c as u32,
        base: c.to_ascii_lowercase() as u32,
        text: Some(t.to_string()),
        shift,
        ..Default::default()
    };
    d.ed.key_event(&ev);
    d.ed.tick();
}

fn key_of(d: &mut crate::tests::mouse::Driver, k: niruaudio::gui::keys::Key) {
    d.ed.key_event(&niruaudio::gui::keys::KeyEvent::key(k));
    d.ed.tick();
}

#[test]
fn the_kit_page_works_by_keys_and_mouse() {
    use crate::tests::mouse::{display_rect, Driver, Shown, ONE_AT_A_TIME};
    use crate::ui_kit as uk;
    use niruaudio::gui::keys::Key;
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    private_data();
    let mut d = Driver::new(Shown::Embedded(1.0), false);
    d.go(crate::PAGE_KIT as usize);
    let s = d.shared.clone();
    let r = display_rect(uk::KIT);
    let l = uk::layout(r);
    // 3 picks pad 3; F2 renames it, typing replaces the name, Enter keeps.
    key_text(&mut d, "3", false);
    assert_eq!(crate::ui_pulse::selected_voice(), 2);
    d.ed.key_event(&niruaudio::gui::keys::KeyEvent {
        sym: 0xffbf,
        ..Default::default()
    });
    d.ed.tick();
    assert!(uk::typing());
    for ch in "Deep Drum".chars() {
        key_text(&mut d, &ch.to_string(), ch.is_uppercase());
    }
    key_of(&mut d, Key::Enter);
    assert!(!uk::typing());
    assert_eq!(kit::pad_name(&s, 2), "Deep Drum");
    // Esc cancels a rename.
    d.ed.key_event(&niruaudio::gui::keys::KeyEvent {
        sym: 0xffbf,
        ..Default::default()
    });
    key_text(&mut d, "x", false);
    key_of(&mut d, Key::Escape);
    assert_eq!(kit::pad_name(&s, 2), "Deep Drum");
    // A: the file's (here the voice's) name again.
    key_text(&mut d, "a", false);
    assert_eq!(kit::pad_name(&s, 2), PULSE_NAMES[2]);
    // R reverses, O cycles round robin, Tab and Right move a field.
    key_text(&mut d, "r", false);
    assert!(kit::pad_edit(&s, 2).reverse);
    key_text(&mut d, "o", false);
    assert_eq!(kit::pad_edit(&s, 2).rr, RR_CYCLE);
    key_of(&mut d, Key::Tab);
    key_of(&mut d, Key::Left);
    assert!((kit::pad_edit(&s, 2).end - 0.99).abs() < 1e-3);
    // The mouse: REVERSE, a round robin mode, a pad row.
    d.click(l.reverse.cx(), l.reverse.cy());
    assert!(!kit::pad_edit(&s, 2).reverse);
    d.click(l.rr.x + l.rr.w * 5.0 / 6.0, l.rr.cy());
    assert_eq!(kit::pad_edit(&s, 2).rr, RR_RANDOM);
    d.click(l.rows[6].x + 100.0, l.rows[6].cy());
    assert_eq!(crate::ui_pulse::selected_voice(), 6);
    // Double-click on the name renames inline.
    let (nx, ny) = (l.names[6].cx(), l.names[6].cy());
    d.click(nx, ny);
    d.click(nx, ny);
    assert_eq!(uk::renaming(uk::Place::Kit), Some(6));
    key_of(&mut d, Key::Escape);
    // Shift+K: save the kit by name.
    key_text(&mut d, "K", true);
    assert!(uk::typing() && uk::dialog_open());
    for ch in "Test Kit 023".chars() {
        key_text(&mut d, &ch.to_string(), ch.is_uppercase());
    }
    key_of(&mut d, Key::Enter);
    assert!(!uk::dialog_open());
    let saved = kit::kits_dir().unwrap().join("Test Kit 023.kit");
    assert!(saved.is_file());
    // K: the list; Esc closes it.
    key_text(&mut d, "k", false);
    assert!(uk::dialog_open());
    key_of(&mut d, Key::Escape);
    assert!(!uk::dialog_open());
    // A folder: the preview; Enter applies it.
    let dir = temp("page-folder");
    hit_wav(&dir.join("01_Kick.wav"), 0.5, 1200);
    hit_wav(&dir.join("02_Snare.wav"), 0.5, 1200);
    s.set_string(STR_KIT_FOLDER, dir.to_str().unwrap());
    d.ed.tick();
    assert!(uk::dialog_open());
    key_of(&mut d, Key::Enter);
    assert!(!uk::dialog_open());
    assert_eq!(
        s.string(STR_PULSE + 5),
        dir.join("01_Kick.wav").to_string_lossy()
    );
    assert_eq!(kit::pad_name(&s, 0), "Snare");
    // C: the chop dialog (nothing to chop yet); Esc closes it.
    key_text(&mut d, "c", false);
    assert!(uk::dialog_open());
    key_of(&mut d, Key::Escape);
    assert!(!uk::dialog_open());
    // Every tool button answers.
    for (i, b) in l.tools.iter().enumerate() {
        d.click(b.cx(), b.cy());
        if uk::dialog_open() {
            key_of(&mut d, Key::Escape);
        }
        let _ = i;
    }
    let _ = std::fs::remove_file(&saved);
    let _ = std::fs::remove_dir_all(&dir);
}
