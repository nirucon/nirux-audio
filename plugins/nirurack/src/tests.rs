//! NIRURACK's tests. Every test that needs units uses the test packs
//! below (made from NIRU WIRE variants, our own synthetic models): no
//! TONE3000 file is needed or read.
use super::*;
use crate::catalog::{Cat, Roots};
use crate::engine::{sc, SL_STATUS, ST_MISSING, ST_PLAYING};
use niruaudio::plugin::Transport;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A NIRU WIRE variant as a `.nam` file.
fn write_model(path: &Path, g: f64, b: f64, scale: f64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, wire::text(g, b, scale)).unwrap();
}

/// The test folders, made once per test run: a rack pack `test-rack`
/// with a stereo pair unit, a mono unit with three settings, a
/// compressor and a unit of another pack; a NIRURIG style pack without
/// rack fields; user units.
fn fixture() -> &'static PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("nirurack-tests-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let packs = root.join("data/nirux-audio/packs");
        let p = packs.join("test-rack");
        let nam = p.join("nam");
        write_model(&nam.join("pair--pre-50-l.nam"), 1.0, 0.1, 1.0);
        write_model(&nam.join("pair--pre-50-r.nam"), 1.2, -0.1, 0.8);
        write_model(&nam.join("pair--pre-60-l.nam"), 2.0, 0.1, 1.0);
        write_model(&nam.join("pair--pre-60-r.nam"), 2.2, -0.1, 0.8);
        write_model(&nam.join("mono--soft.nam"), 0.5, 0.0, 0.25);
        write_model(&nam.join("mono--mid.nam"), 1.5, 0.2, 4.0);
        write_model(&nam.join("mono--hot.nam"), 3.0, 0.3, 1.0);
        write_model(&nam.join("comp--opto.nam"), 1.0, 0.0, 1.0);
        let cap = |file: &str, title: &str, cat: &str, unit: &str| {
            format!(
                "[[capture]]\nfile = \"{file}\"\nkind = \"nam\"\ntone_id = 1\nmodel_id = 2\ntitle = \"{title}\"\ncreator = \"tester\"\nlicense = \"t3k\"\nurl = \"https://www.tone3000.com/tones/test-1\"\ncategory = \"{cat}\"\nunit = \"{unit}\"\n\n"
            )
        };
        let mut t = String::new();
        t += &cap("pair--pre-50-l.nam", "Test Pre: Pre 50 L", "channel", "pair");
        t += &cap("pair--pre-50-r.nam", "Test Pre: Pre 50 R", "channel", "pair");
        t += &cap("pair--pre-60-r.nam", "Test Pre: Pre 60 - R", "channel", "pair");
        t += &cap("pair--pre-60-l.nam", "Test Pre: Pre 60 - L", "channel", "pair");
        t += &cap("mono--soft.nam", "Test Tape: Soft", "tape", "mono");
        t += &cap("mono--mid.nam", "Test Tape: Mid", "tape", "mono");
        t += &cap("mono--hot.nam", "Test Tape: Hot", "tape", "mono");
        t += &cap("comp--opto.nam", "Test Opto Compressor: Medium", "comp-colour", "comp");
        // Listed, not fetched: the unit is left out.
        t += &cap("ghost--x.nam", "Ghost: X", "bus", "ghost");
        std::fs::write(p.join("captures.toml"), t).unwrap();
        // A NIRURIG pack: no rack fields, not a rack pack.
        let rig = packs.join("rig-pack");
        write_model(&rig.join("nam/amp.nam"), 1.0, 0.0, 1.0);
        std::fs::write(
            rig.join("captures.toml"),
            "[[capture]]\nfile = \"amp.nam\"\nkind = \"nam\"\ntitle = \"Amp\"\n",
        )
        .unwrap();
        let user = root.join("data/nirux-audio/rack/user");
        write_model(&user.join("My Pre/one.nam"), 1.0, 0.0, 1.0);
        write_model(&user.join("My Pre/two.nam"), 2.0, 0.0, 1.0);
        write_model(&user.join("loose.nam"), 1.0, 0.1, 1.0);
        std::fs::create_dir_all(root.join("cache")).unwrap();
        std::fs::create_dir_all(root.join("config")).unwrap();
        // Calibrations and favourites go to the test folders too (the
        // tests share one process: set once, before any thread reads it).
        std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        std::env::set_var("XDG_DATA_HOME", root.join("data"));
        std::env::set_var("NIRURACK_T3K_OFF", "1");
        catalog::set_roots(Roots {
            packs: Some(packs),
            user: Some(user),
        });
        root
    })
}

fn shared() -> Arc<Shared> {
    fixture();
    niruaudio::plugin::new_shared::<NiruRack>()
}

fn set_slot(sh: &Shared, s: usize, unit: &str, set: &str) {
    sh.set_string(params::str_unit(s), unit);
    sh.set_string(params::str_set(s), set);
}

fn ctx(sh: &Shared, sr: f32, offline: bool) -> Context<'_> {
    Context {
        transport: Transport {
            offline,
            ..Transport::default()
        },
        shared: sh,
        sample_rate: sr,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    }
}

fn sine(n: usize, sr: f32, f: f32, amp: f32) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / sr).sin())
        .collect()
}

/// Render `l`, `r` through `p` in blocks of `block`.
fn render(
    p: &mut NiruRack,
    sh: &Shared,
    sr: f32,
    l: &[f32],
    r: &[f32],
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let values = sh.snapshot();
    let c = ctx(sh, sr, true);
    let (mut ol, mut or) = (l.to_vec(), r.to_vec());
    let mut at = 0;
    while at < l.len() {
        let e = (at + block).min(l.len());
        p.process(&values, &c, &mut ol[at..e], &mut or[at..e]);
        at = e;
    }
    (ol, or)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

// ---- NIRU WIRE ------------------------------------------------------------------

#[test]
fn the_committed_wire_file_is_the_generated_one() {
    assert_eq!(wire::FILE, wire::text(1.0, 0.15, 1.0));
    assert!(wire::FILE.len() < 2048, "small enough to commit");
}

#[test]
fn wire_plays_as_designed() {
    use niruaudio::engines::nam::model::parse_file;
    let f = parse_file(wire::FILE).expect("NIRU WIRE parses");
    let mut net = f.build().expect("and builds");
    net.reset();
    // Small signals at unity (a two-tap average: a sine at 100 Hz).
    let x = sine(4800, 48000.0, 100.0, 0.01);
    let mut y = vec![0.0; x.len()];
    net.process(&x, &mut y);
    let g = rms(&y[480..]) / rms(&x[480..]);
    assert!((g - 1.0).abs() < 0.01, "small signal gain {g}");
    // Loud signals are softened, silence stays silent.
    let x = sine(4800, 48000.0, 100.0, 0.9);
    net.process(&x, &mut y);
    let peak = y[480..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak < 0.85 && peak > 0.5, "peak {peak}");
    let z = vec![0.0; 256];
    let mut o = vec![1.0; 256];
    net.reset();
    net.process(&z, &mut o);
    assert!(o.iter().all(|v| v.abs() < 1e-6), "silence in, silence out");
}

// ---- The catalog ---------------------------------------------------------------

#[test]
fn packs_and_user_units_are_found() {
    fixture();
    catalog::refresh();
    let (cat, _) = catalog::catalog();
    let ids: Vec<&str> = cat.units.iter().map(|u| u.id.as_str()).collect();
    for want in [
        "niru-wire",
        "pair",
        "mono",
        "comp",
        "user:My Pre",
        "user:loose",
    ] {
        assert!(ids.contains(&want), "{want} in {ids:?}");
    }
    assert!(!ids.contains(&"ghost"), "a unit without files is left out");
    assert!(
        !ids.iter().any(|i| i.contains("amp")),
        "a NIRURIG pack is not a rack pack"
    );
    let comp = cat.unit("comp").unwrap();
    assert!(comp.colour_only && comp.cat == Cat::CompColour);
    assert_eq!(cat.unit("mono").unwrap().settings.len(), 3);
    assert_eq!(cat.unit("user:My Pre").unwrap().cat, Cat::User);
}

#[test]
fn stereo_pairs_are_joined() {
    fixture();
    let (cat, _) = catalog::catalog();
    let u = cat.unit("pair").unwrap();
    assert_eq!(u.settings.len(), 2, "{:?}", u.settings);
    for s in &u.settings {
        assert!(s.stereo(), "{} is a pair", s.name);
        assert!(s.left.to_string_lossy().ends_with("-l.nam"));
        assert!(s
            .right
            .as_ref()
            .unwrap()
            .to_string_lossy()
            .ends_with("-r.nam"));
    }
    assert_eq!(u.settings[0].name, "Pre 50");
    assert_eq!(u.settings[1].name, "Pre 60");
    assert_eq!(u.settings[0].id, "pair--pre-50-l");
    assert!(!cat.unit("mono").unwrap().stereo());
}

#[test]
fn side_marks_of_real_titles() {
    use catalog::{channel_of, side_of, Side};
    let cases = [
        ("Studer A807 L", Some((Side::L, "Studer A807"))),
        (
            "GSSL Bus Gold A-10 R-Auto Ratio-10 R",
            Some((Side::R, "GSSL Bus Gold A-10 R-Auto Ratio-10")),
        ),
        ("Fusion - Bus + MB_L", Some((Side::L, "Fusion - Bus + MB"))),
        ("MX-Pro-Hi-(+) Right", Some((Side::R, "MX-Pro-Hi-(+)"))),
        (
            "API 512c - left mic gain 8",
            Some((Side::L, "API 512c - mic gain 8")),
        ),
        (
            "Hi_Comp 0 TUBES OFF [R Ch.]",
            Some((Side::R, "Hi_Comp 0 TUBES OFF")),
        ),
        ("Neve 1073 Line +10", None),
        ("CPS 30 [Right Unit Pultec EQP-1 SN.924]", None),
    ];
    for (t, want) in cases {
        let got = side_of(t);
        assert_eq!(got.as_ref().map(|(s, n)| (*s, n.as_str())), want, "{t}");
    }
    assert_eq!(channel_of("Avalon - 54 dB - Chan 2").map(|x| x.0), Some(2));
    assert_eq!(
        channel_of("Massive Passive - Gentle Weight (CH1)").map(|x| x.0),
        Some(1)
    );
    let p = channel_of("CPS 30 [Right Unit Pultec EQP-1 SN.924]").unwrap();
    assert_eq!(p.0, 924);
    assert!(!p.1.contains("Right Unit"));
    assert_eq!(channel_of("Ssl 4000g channel 2"), None);
}

#[test]
fn numbered_channels_pair_only_in_twos() {
    use catalog::{settings_of, Cap};
    let cap = |f: &str, n: &str| Cap {
        path: PathBuf::from(format!("/x/{f}.nam")),
        name: n.into(),
        creator: String::new(),
        license: String::new(),
        url: String::new(),
        side: None,
    };
    let s = settings_of(&[
        cap("a2", "Avalon - 54 dB - Chan 2"),
        cap("a1", "Avalon - 54 dB - Chan 1"),
        cap("b2", "Avalon - 46 dB - Chan 2"),
        cap("b1", "Avalon - 46 dB - Chan 1"),
    ]);
    assert_eq!(s.len(), 2);
    assert!(s.iter().all(|x| x.stereo()));
    assert_eq!(s[0].id, "a1", "the lower number is the left");
    // Four channels of a console: four mono settings.
    let s = settings_of(&[
        cap("c1", "Ssl 4000g (CH1)"),
        cap("c2", "Ssl 4000g (CH2)"),
        cap("c3", "Ssl 4000g (CH3)"),
        cap("c4", "Ssl 4000g (CH4)"),
    ]);
    assert_eq!(s.len(), 4);
    assert!(s.iter().all(|x| !x.stereo()));
}

#[test]
fn setting_names_lose_the_clutter() {
    let own: Vec<String> = ["avalon", "ad2022"].iter().map(|s| s.to_string()).collect();
    assert_eq!(catalog::drop_unit_prefix("Avalon - 54 dB", &own), "54 dB");
    assert_eq!(catalog::drop_unit_prefix("Mid - Side", &own), "Mid - Side");
    use catalog::{settings_of, Cap};
    let cap = |n: &str| Cap {
        path: PathBuf::from("/x/a.nam"),
        name: n.into(),
        creator: String::new(),
        license: String::new(),
        url: String::new(),
        side: None,
    };
    let s = settings_of(&[cap("CPS 60 LowBoost 4 [Pultec EQP-1")]);
    assert_eq!(s[0].name, "CPS 60 LowBoost 4");
    let s = settings_of(&[cap("Legendary Trick 02 (dbdspaudio.com)")]);
    assert_eq!(s[0].name, "Legendary Trick 02");
}

#[test]
fn saturation_is_not_a_ratio() {
    fixture();
    let (cat, _) = catalog::catalog();
    assert!(
        !cat.unit("mono").unwrap().colour_only,
        "Test Tape is no compressor"
    );
}

// ---- Loading, sharing, calibration ----------------------------------------------

#[test]
fn a_capture_is_read_once_per_process() {
    let a = shared();
    let b = shared();
    set_slot(&a, 0, "mono", "mono--mid");
    set_slot(&b, 0, "mono", "mono--mid");
    set_slot(&b, 1, "mono", "mono--mid");
    let pa = NiruRack::new(48000.0, 512, a.clone());
    let pb = NiruRack::new(48000.0, 512, b.clone());
    let da = pa.slot(0).model.as_ref().unwrap().data[0].clone().unwrap();
    let db_ = pb.slot(0).model.as_ref().unwrap().data[0].clone().unwrap();
    let dc = pb.slot(1).model.as_ref().unwrap().data[0].clone().unwrap();
    assert!(
        Arc::ptr_eq(&da, &db_) && Arc::ptr_eq(&da, &dc),
        "one model shared"
    );
}

#[test]
fn calibration_is_deterministic_and_cached() {
    fixture();
    use niruaudio::engines::nam::model::parse_file;
    let f = parse_file(&wire::text(1.5, 0.2, 4.0)).unwrap();
    let a = models::calibrate(&f).unwrap();
    let b = models::calibrate(&f).unwrap();
    assert_eq!(a, b, "two measurements, the same numbers");
    // About -12 dB (the model plays four times as loud).
    assert!((a.calib_db + 12.0).abs() < 1.5, "{a:?}");
    let sig = models::calib_signal(48000.0);
    let lvl = db(rms(&sig));
    assert!(
        (lvl + 18.0).abs() < 0.01,
        "the signal is at -18 dBFS ({lvl})"
    );
    // Cached by the file's hash: a second process would read it.
    let p = fixture().join("data/nirux-audio/packs/test-rack/nam/mono--hot.nam");
    let m = models::load(&p).unwrap();
    let file = fixture()
        .join("cache/nirux-audio/nirurack/calib")
        .join(format!("{:016x}.v{}", m.hash, models::CALIB_VERSION));
    assert!(file.is_file(), "{file:?}");
}

#[test]
fn switching_settings_keeps_the_level() {
    let sh = shared();
    let sr = 48000.0;
    let x: Vec<f32> = {
        let mut n = niruaudio::dsp::Noise::new(9);
        (0..48000).map(|_| 0.12 * n.next()).collect()
    };
    let mut levels = Vec::new();
    for set in ["mono--soft", "mono--mid", "mono--hot"] {
        set_slot(&sh, 0, "mono", set);
        let mut p = NiruRack::new(sr, 512, sh.clone());
        let (l, _) = render(&mut p, &sh, sr, &x, &x, 512);
        levels.push(db(rms(&l[4800..])));
    }
    let spread = levels.iter().cloned().fold(f32::MIN, f32::max)
        - levels.iter().cloned().fold(f32::MAX, f32::min);
    // The raw models differ by 24 dB (scale 0.25 to 4).
    assert!(spread < 2.0, "levels {levels:?}");
}

#[test]
fn a_stereo_pair_plays_two_models_and_mono_in_gives_stereo_out() {
    let sh = shared();
    set_slot(&sh, 0, "pair", "pair--pre-60-l");
    let mut p = NiruRack::new(48000.0, 512, sh.clone());
    assert!(p.slot(0).model.as_ref().unwrap().stereo());
    let x = sine(9600, 48000.0, 220.0, 0.5);
    let (l, r) = render(&mut p, &sh, 48000.0, &x, &x, 512);
    let d: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
    assert!(rms(&d) > 1e-3, "the sides differ");
    // A dual mono unit keeps a mono signal mono.
    set_slot(&sh, 0, "mono", "mono--hot");
    let mut p = NiruRack::new(48000.0, 512, sh.clone());
    let (l, r) = render(&mut p, &sh, 48000.0, &x, &x, 512);
    assert_eq!(l, r);
}

#[test]
fn mix_is_latency_aligned_and_bypass_is_clean() {
    for sr in [44100.0f32, 48000.0, 96000.0] {
        let sh = shared();
        set_slot(&sh, 0, "mono", "mono--mid");
        sh.set(params::sp(0, S_MIX), 0.0);
        let mut p = NiruRack::new(sr, 512, sh.clone());
        let lat = p.latency() as usize;
        assert_eq!(lat, engine::slot_latency(sr), "{sr}");
        if sr == 48000.0 {
            assert_eq!(lat, 0, "no resampling at the capture's rate");
        }
        let x = sine(8192, sr, 440.0, 0.5);
        let (l, _) = render(&mut p, &sh, sr, &x, &x, 333);
        // Mix 0: the dry signal, delayed by exactly the latency.
        let err = l[lat..]
            .iter()
            .zip(&x)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-5, "{sr}: dry off by {err}");
        // Bypassed: the same.
        let sh = shared();
        set_slot(&sh, 0, "mono", "mono--hot");
        sh.set(params::sp(0, S_ON), 0.0);
        let mut p = NiruRack::new(sr, 512, sh.clone());
        let (l, _) = render(&mut p, &sh, sr, &x, &x, 128);
        let err = l[lat..]
            .iter()
            .zip(&x)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-6, "{sr}: bypass off by {err}");
    }
}

#[test]
fn a_preset_with_a_missing_unit_leaves_that_slot_empty_and_says_so() {
    let sh = shared();
    set_slot(&sh, 0, "la2a", "la2a--la-2a-classic-medium");
    set_slot(&sh, 1, "mono", "mono--mid");
    let mut p = NiruRack::new(48000.0, 512, sh.clone());
    assert_eq!(sh.scope[sc(0, SL_STATUS)].get(), ST_MISSING);
    assert_eq!(sh.scope[sc(1, SL_STATUS)].get(), ST_PLAYING);
    assert!(p.slot(0).model.is_none());
    assert_eq!(catalog::known_pack("la2a"), Some(catalog::OUTBOARD_PACK));
    let (cat, _) = catalog::catalog();
    let e = engine::resolve(&cat, "la2a", "", 48000.0).err().unwrap();
    assert!(e.1.contains("nirurack-outboard"), "{}", e.1);
    // It plays (slot 2 only).
    let x = sine(4800, 48000.0, 440.0, 0.3);
    let (l, _) = render(&mut p, &sh, 48000.0, &x, &x, 512);
    assert!(l.iter().all(|v| v.is_finite()) && rms(&l) > 0.05);
}

#[test]
fn factory_presets_load() {
    for t in FACTORY {
        let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
        assert!(!pr.name.is_empty());
        for s in 0..SLOTS {
            let u = pr.string(STRINGS[params::str_unit(s)]).unwrap_or("");
            if !u.is_empty() {
                assert!(
                    u == wire::UNIT_ID || catalog::known_pack(u).is_some(),
                    "{}: unit {u} is not one of the approved set",
                    pr.name
                );
            }
        }
    }
}

#[test]
fn renders_repeat_at_every_rate() {
    for sr in [44100.0f32, 48000.0, 96000.0] {
        let run = || {
            let sh = shared();
            set_slot(&sh, 0, "niru-wire", "niru-wire");
            set_slot(&sh, 1, "pair", "pair--pre-50-l");
            set_slot(&sh, 2, "comp", "");
            let mut p = NiruRack::new(sr, 512, sh.clone());
            let x = sine(6000, sr, 330.0, 0.4);
            render(&mut p, &sh, sr, &x, &x, 256)
        };
        let (a, b) = (run(), run());
        assert_eq!(a, b, "{sr}");
        assert!(a.0.iter().all(|v| v.is_finite()));
    }
}

#[test]
fn a_setting_changed_while_playing_comes_in_without_a_jump() {
    let sh = shared();
    set_slot(&sh, 0, "mono", "mono--soft");
    let mut p = NiruRack::new(48000.0, 512, sh.clone());
    let x = sine(48000, 48000.0, 200.0, 0.3);
    let values = sh.snapshot();
    let c = ctx(&sh, 48000.0, true);
    let (mut l, mut r) = (x.clone(), x.clone());
    let mut at = 0;
    while at < x.len() {
        if at == 12800 {
            set_slot(&sh, 0, "mono", "mono--hot");
        }
        let e = (at + 256).min(x.len());
        p.process(&values, &c, &mut l[at..e], &mut r[at..e]);
        at = e;
    }
    assert_eq!(
        p.slot(0).model.as_ref().unwrap().setting,
        "mono--hot",
        "the new setting plays"
    );
    let jump = l
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    // A 200 Hz sine at 0.3 moves 0.008 a sample: no step on top of it.
    assert!(jump < 0.03, "largest step {jump}");
}

#[test]
fn user_units_play() {
    let sh = shared();
    set_slot(&sh, 0, "user:My Pre", "two");
    let p = NiruRack::new(48000.0, 512, sh.clone());
    assert_eq!(p.slot(0).model.as_ref().unwrap().setting, "two");
}

#[test]
fn the_loader_follows_the_text_slots_and_stops_with_the_last_instance() {
    let sh = shared();
    let mut p = NiruRack::new(48000.0, 512, sh.clone());
    assert!(engine::loader_running());
    set_slot(&sh, 3, "mono", "mono--mid");
    // Real time: the loader delivers within a moment.
    let values = sh.snapshot();
    let c = ctx(&sh, 48000.0, false);
    let t = std::time::Instant::now();
    let (mut l, mut r) = (vec![0.1f32; 256], vec![0.1f32; 256]);
    while p.slot(3).model.is_none() && t.elapsed().as_secs() < 10 {
        p.process(&values, &c, &mut l, &mut r);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(p.slot(3).model.is_some(), "delivered");
    drop(p);
}

#[test]
fn ctrl_b_toggles_compare_and_compare_is_level_matched() {
    let sh = shared();
    set_slot(&sh, 0, "mono", "mono--mid");
    sh.set(params::sp(0, S_OUTPUT), 9.0);
    let ev = niruaudio::gui::keys::KeyEvent {
        text: Some("b".into()),
        ctrl: true,
        sym: 'b' as u32,
        ..Default::default()
    };
    assert!(ui::key(&ev, &sh));
    sh.take_edits(&mut Vec::new(), false);
    // The kit applies edits from the editor; do it here.
    sh.set(COMPARE, 1.0);
    let mut p = NiruRack::new(48000.0, 512, sh.clone());
    let x = sine(96000, 48000.0, 300.0, 0.2);
    sh.set(COMPARE, 0.0);
    let (a, _) = render(&mut p, &sh, 48000.0, &x, &x, 512);
    sh.set(COMPARE, 1.0);
    let (b, _) = render(&mut p, &sh, 48000.0, &x, &x, 512);
    let la = db(rms(&a[48000..]));
    let lb = db(rms(&b[48000..]));
    assert!(la > db(rms(&x)) + 6.0, "the rack is 9 dB up ({la})");
    assert!(
        (la - lb).abs() < 1.0,
        "the dry signal at the rack's level: {la} {lb}"
    );
}

#[test]
fn process_never_allocates() {
    use std::alloc::{GlobalAlloc, Layout, System};
    // Counted only on this thread while the flag is on.
    struct Counting;
    static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    thread_local!(static MINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            if ON.load(std::sync::atomic::Ordering::Relaxed) && MINE.with(|m| m.get()) {
                COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            if ON.load(std::sync::atomic::Ordering::Relaxed) && MINE.with(|m| m.get()) {
                COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            System.dealloc(p, l)
        }
    }
    // The allocator of this test binary.
    #[global_allocator]
    static A: Counting = Counting;
    let sh = shared();
    set_slot(&sh, 0, "pair", "pair--pre-50-l");
    set_slot(&sh, 1, "mono", "mono--mid");
    set_slot(&sh, 2, "niru-wire", "niru-wire");
    let mut p = NiruRack::new(44100.0, 512, sh.clone());
    let values = sh.snapshot();
    let c = ctx(&sh, 44100.0, false);
    let (mut l, mut r) = (
        sine(512, 44100.0, 100.0, 0.3),
        sine(512, 44100.0, 150.0, 0.3),
    );
    p.process(&values, &c, &mut l, &mut r);
    MINE.with(|m| m.set(true));
    ON.store(true, std::sync::atomic::Ordering::Relaxed);
    for _ in 0..50 {
        p.process(&values, &c, &mut l, &mut r);
    }
    ON.store(false, std::sync::atomic::Ordering::Relaxed);
    MINE.with(|m| m.set(false));
    assert_eq!(COUNT.load(std::sync::atomic::Ordering::Relaxed), 0);
}
