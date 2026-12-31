//! Drum pieces of NIRU-DS layered drum packs: names, pieces, kit maps,
//! pack.toml, velocity layers and their crossfade, round robins, chokes,
//! the hi-hat pedal (CC4), and no allocation while they play. Every pack
//! here is generated: three shapes (one like the owner's first layered
//! pack, a minimal one, an odd one with FLAC, unknown groups and a
//! pack.toml), the files constant levels that say which file played.
use crate::engine::Engine;
use crate::multi::drumpack::{self, HatRole, PieceMap};
use crate::multi::inst::{self, Inst, StreamMode};
use crate::multi::{self, Loaded, Streamer};
use crate::params::*;
use crate::tests::serial;
use crate::tests_multi::{ALLOCS, COUNT};
use niruaudio::plugin::{Note, NoteKind};
use niruaudio::stream::{flac, wav};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering as O};
use std::sync::Arc;

const SR: f32 = 48000.0;

pub(crate) struct Tmp(pub(crate) PathBuf);
impl Tmp {
    pub(crate) fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "nirusample-drums-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, O::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The level a file is made of: its code (1..) times 1/1024, so the
/// output says which file played (24-bit files keep it exactly enough).
pub(crate) fn level(code: usize) -> f32 {
    code as f32 / 1024.0
}

/// A constant-level hit of `secs`, mono.
pub(crate) fn hit(code: usize, secs: f32) -> Vec<Vec<f32>> {
    vec![vec![level(code); (secs * SR) as usize]]
}

pub(crate) fn write(p: &Path, ch: &[Vec<f32>], flac_file: bool) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let b = if flac_file {
        flac::encode(48000, 24, ch, 4096, false)
    } else {
        wav::write(48000, 24, false, ch)
    };
    std::fs::write(p, b).unwrap();
}

/// Codes by file name (stem).
pub(crate) struct Codes(pub(crate) Vec<String>);
impl Codes {
    pub(crate) fn add(&mut self, stem: &str) -> usize {
        self.0.push(stem.to_string());
        self.0.len()
    }
    /// The file whose level `x` is.
    pub(crate) fn which(&self, x: f32) -> Option<&str> {
        let k = (x * 1024.0).round() as usize;
        ((x * 1024.0 - k as f32).abs() < 0.02 && k >= 1 && k <= self.0.len())
            .then(|| self.0[k - 1].as_str())
    }
}

/// A pack shaped like NIRU-DS-BLACKWINTER (smaller): group folders,
/// snares in treatment folders, a hi-hat and a ride with articulations,
/// 2 to 5 layers, 1 to 3 takes, kit maps (CSV and SFZ) in the top folder,
/// a Demos folder and loose files that are not drums.
fn winter_pack(root: &Path) -> (PathBuf, Codes) {
    let dir = root.join("NIRU-DS-WINTERLIKE");
    let mut c = Codes(Vec::new());
    let put = |rel: &str, layers: u32, takes: u32, c: &mut Codes| {
        for v in 1..=layers {
            for rr in 1..=takes {
                let stem = format!(
                    "{}_v{v}_rr{rr}",
                    Path::new(rel).file_name().unwrap().to_string_lossy()
                );
                let code = c.add(&stem);
                let parent = Path::new(rel).parent().unwrap();
                write(
                    &dir.join(parent).join(format!("{stem}.wav")),
                    &hit(code, 0.25),
                    false,
                );
            }
        }
    };
    put("KICK/KICK_Stone", 3, 2, &mut c);
    put("SNARE/RAW/SNARE_Iron_RAW", 5, 3, &mut c);
    put("SNARE/GATED/SNARE_Iron_GATED", 5, 3, &mut c);
    put("HAT/HAT_Closed", 5, 3, &mut c);
    put("HAT/HAT_TightClosed", 2, 2, &mut c);
    put("HAT/HAT_Pedal", 3, 2, &mut c);
    put("HAT/HAT_HalfOpen", 5, 2, &mut c);
    put("HAT/HAT_Open", 5, 3, &mut c);
    put("RIDE/RIDE_Bow", 3, 2, &mut c);
    put("RIDE/RIDE_Bell", 3, 2, &mut c);
    put("RIDE/RIDE_Edge", 3, 2, &mut c);
    put("CYM/CYM_Dark16", 4, 3, &mut c);
    put("AUX/AUX_SideStick", 3, 2, &mut c);
    // Not drums.
    write(&dir.join("Demos/demo-KIT.wav"), &hit(999, 0.1), false);
    std::fs::write(dir.join("Demos/demo-KIT.mid"), b"MThd").unwrap();
    write(&dir.join("Humanization.wav"), &hit(999, 0.1), false);
    std::fs::write(
        dir.join("KIT.csv"),
        "MIDI,Instrument,Version,Layers,RR\n36,Stone,,3,2\n38,Iron,RAW,5,3\n40,Iron,GATED,5,3\n\
         37,SideStick,,3,2\n42,Closed,,5,3\n44,Pedal,,3,2\n46,Open,,5,3\n54,TightClosed,,2,2\n\
         56,HalfOpen,,5,2\n51,Bow,,3,2\n53,Bell,,3,2\n59,Edge,,3,2\n49,Dark16,,4,3\n77,Nothing,,1,1\n\
         35,Stone,,4,2\n",
    )
    .unwrap();
    // The SFZ kit: uneven snare layers, the hi-hat in one choke group.
    let mut sfz = String::from("<group> loop_mode=one_shot amp_veltrack=22\n");
    let tops = [(1, 30), (31, 55), (56, 80), (81, 105), (106, 127)];
    for (v, (lo, hi)) in tops.iter().enumerate() {
        for rr in 1..=3 {
            sfz.push_str(&format!(
                "<region> key=38 lovel={lo} hivel={hi} seq_length=3 seq_position={rr} sample=SNARE/RAW/SNARE_Iron_RAW_v{}_rr{rr}.wav\n",
                v + 1
            ));
        }
    }
    for (key, name, layers, takes) in [(42, "Closed", 5, 3), (46, "Open", 5, 3)] {
        for v in 1..=layers {
            let lo = (v - 1) * 127 / layers + 1;
            let hi = v * 127 / layers;
            for rr in 1..=takes {
                sfz.push_str(&format!(
                    "<region> key={key} lovel={lo} hivel={hi} seq_length={takes} seq_position={rr} group=1 off_by=1 off_mode=fast sample=HAT/HAT_{name}_v{v}_rr{rr}.wav\n"
                ));
            }
        }
    }
    for v in 1..=3u32 {
        let lo = (v - 1) * 127 / 3 + 1;
        let hi = v * 127 / 3;
        for rr in 1..=2 {
            sfz.push_str(&format!(
                "<region> key=36 lovel={lo} hivel={hi} seq_length=2 seq_position={rr} sample=KICK/KICK_Stone_v{v}_rr{rr}.wav\n"
            ));
        }
    }
    std::fs::write(dir.join("KIT.sfz"), sfz).unwrap();
    (dir, c)
}

/// An add-on folder in a pack, shaped like a supplement: a folder per
/// piece (`RIDES/Wash20/RIDE_Wash20_v1_rr1.wav`), no articulations, its
/// own CSV map with another header (`MIDI,Ride`) and its own SFZ with
/// uneven velocity ranges and sample paths relative to it.
fn rides_addon(dir: &Path, c: &mut Codes) {
    let add = dir.join("RIDES");
    let names = ["Wash20", "OldRide22", "Mist22"];
    let tops = [(1, 30), (31, 55), (56, 80), (81, 105), (106, 127)];
    let mut sfz = String::from("<group> loop_mode=one_shot amp_veltrack=22\n");
    let mut csv = String::from("MIDI,Ride\n");
    for (i, n) in names.iter().enumerate() {
        let key = 51 + i;
        csv.push_str(&format!("{key},{n}\n"));
        for (v, (lo, hi)) in tops.iter().enumerate() {
            for rr in 1..=3 {
                let stem = format!("RIDE_{n}_v{}_rr{rr}", v + 1);
                let code = c.add(&stem);
                write(
                    &add.join(n).join(format!("{stem}.wav")),
                    &hit(code, 0.05),
                    false,
                );
                sfz.push_str(&format!(
                    "<region> key={key} lovel={lo} hivel={hi} seq_length=3 seq_position={rr} sample={n}/{stem}.wav\n"
                ));
            }
        }
    }
    std::fs::write(add.join("MIDI.csv"), csv).unwrap();
    std::fs::write(add.join("WINTER-RIDES.sfz"), sfz).unwrap();
}

#[test]
fn an_add_on_folder_brings_its_pieces_and_its_own_kit_maps() {
    let _s = serial();
    let t = Tmp::new("addon");
    let (dir, mut c) = winter_pack(&t.0);
    rides_addon(&dir, &mut c);
    assert!(drumpack::is_drum_pack(&dir));
    let d = drumpack::read(&dir).unwrap();
    for id in ["RIDE", "RIDE_Wash20", "RIDE_OldRide22", "RIDE_Mist22"] {
        assert!(d.pieces.iter().any(|p| p.id == id), "{id}");
    }
    let wash = d.pieces.iter().find(|p| p.id == "RIDE_Wash20").unwrap();
    assert_eq!((wash.arts.len(), wash.layers(), wash.takes()), (1, 5, 3));
    assert!(wash.cymbal);
    // Its SFZ's ranges win over an even split.
    assert_eq!(
        drumpack::layer_ranges(&d, wash, &wash.arts[0]),
        [(1, 30), (31, 55), (56, 80), (81, 105), (106, 127)]
    );
    // Four kit maps: the pack's two and the add-on's two, named by path.
    let names: Vec<&str> = d.kits.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(
        names,
        ["KIT", "KIT", "RIDES/MIDI", "RIDES/WINTER-RIDES"],
        "{names:?}"
    );
    for k in &d.kits[2..] {
        let rows: Vec<(u8, &str)> = k
            .rows
            .iter()
            .map(|r| (r.key, d.pieces[r.piece].id.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                (51, "RIDE_Wash20"),
                (52, "RIDE_OldRide22"),
                (53, "RIDE_Mist22")
            ],
            "{}",
            k.name
        );
        assert!(k.warnings.is_empty(), "{:?}", k.warnings);
    }
    // Played from the add-on's SFZ: its ranges and round robins in turn.
    let i = load(&dir, "sfz:RIDES/WINTER-RIDES.sfz:52", "", StreamMode::Never);
    assert_eq!(i.drum.as_ref().unwrap().desc.label, "RIDE OldRide22");
    let mut rig = rig(i);
    let mut v = values();
    v[RR_MODE] = 1.0;
    let mut got = Vec::new();
    for vel in [30u8, 31, 31, 31, 127] {
        got.push(c.which(rig.one(&v, 52, vel)).unwrap_or("none").to_string());
    }
    assert_eq!(
        got,
        [
            "RIDE_OldRide22_v1_rr1",
            "RIDE_OldRide22_v2_rr2",
            "RIDE_OldRide22_v2_rr3",
            "RIDE_OldRide22_v2_rr1",
            "RIDE_OldRide22_v5_rr2"
        ]
    );
    // And as a pack piece (names), on every key.
    let mut rig2 = rig_map(&dir, "RIDE_Mist22", "");
    assert!(c
        .which(rig2.one(&v, 60, 100))
        .unwrap()
        .starts_with("RIDE_Mist22_v4"));
    let (text, ok) = drumpack::check(&dir);
    assert!(ok && text.contains("RIDES/MIDI"), "{text}");
}

/// The smallest layered pack: two pieces, two layers, no round robins.
fn mini_pack(root: &Path) -> (PathBuf, Codes) {
    let dir = root.join("NIRU-DS-MINI");
    let mut c = Codes(Vec::new());
    for (g, n) in [("KICK", "Thud"), ("SNARE", "Crack")] {
        for v in 1..=2 {
            let stem = format!("{g}_{n}_v{v}");
            let code = c.add(&stem);
            write(
                &dir.join(g).join(format!("{stem}.wav")),
                &hit(code, 0.2),
                false,
            );
        }
    }
    (dir, c)
}

/// An odd pack: FLAC, a lower-case hi-hat folder with HH names, groups
/// the table does not know (GONG, FX), a missing layer, uneven takes, a
/// name without layer or take, and a pack.toml that overrides names,
/// roles, ranges, keys, chokes and the defaults.
fn odd_pack(root: &Path) -> (PathBuf, Codes) {
    let dir = root.join("NIRU-DS-ODD");
    let mut c = Codes(Vec::new());
    let put = |rel: &str, c: &mut Codes| {
        let stem = Path::new(rel)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let code = c.add(&stem);
        write(&dir.join(format!("{rel}.flac")), &hit(code, 0.2), true);
    };
    for v in 1..=2 {
        for rr in 1..=2 {
            put(&format!("GONG/GONG_Temple_v{v}_rr{rr}"), &mut c);
        }
    }
    put("FX/FX_Rise_v1", &mut c);
    put("FX/FX_Rise_v2", &mut c);
    put("TOM/TOM_Low_v1_rr1", &mut c);
    put("TOM/TOM_Low_v3_rr1", &mut c);
    put("TOM/TOM_Low_v3_rr2", &mut c);
    for a in ["Closed", "Open"] {
        for v in 1..=2 {
            put(&format!("hihat/HH_{a}_v{v}_rr1"), &mut c);
        }
    }
    put("PERC/Shaker", &mut c);
    std::fs::write(
        dir.join("pack.toml"),
        r#"name = "Odd Kit"
[drums]
crossfade = 6
velocity = 40
round_robin = "cycle"
[piece.GONG_Temple]
name = "Temple Gong"
role = "cymbals"
layers = [90]
[piece.HH]
keys = ["Closed=60", "Open=62+63"]
chokes = ["Closed>Open"]
"#,
    )
    .unwrap();
    (dir, c)
}

/// An old NIRU-DS pack: one sample per sound, treatments as folders.
fn old_pack(root: &Path) -> PathBuf {
    let dir = root.join("NIRU-DS-OLDSTYLE");
    for (k, n) in ["KICK_01_Monolith", "HAT_03_Open", "TOM_04_Floor"]
        .iter()
        .enumerate()
    {
        write(
            &dir.join(format!("WET/{n}_WET.wav")),
            &hit(k + 1, 0.1),
            false,
        );
        write(
            &dir.join(format!("DRY/{n}_DRY.wav")),
            &hit(k + 1, 0.1),
            false,
        );
    }
    dir
}

pub(crate) fn load(dir: &Path, piece: &str, map: &str, mode: StreamMode) -> Inst {
    multi::load_piece(dir, piece, map, SR, mode, &mut |_, _| true).unwrap()
}

pub(crate) struct Rig {
    pub(crate) e: Engine,
    streamer: Arc<Streamer>,
    pool: Option<Arc<niruaudio::stream::Pool>>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.streamer.quit.store(true, O::Release);
    }
}

pub(crate) fn rig(i: Inst) -> Rig {
    let streamer = Streamer::spawn("nirusample-test-stream");
    let i = Arc::new(i);
    let l = Loaded::new(i.clone());
    let pool = if i.streaming {
        streamer.register(i.clone(), l.pool.clone());
        Some(l.pool.clone())
    } else {
        None
    };
    let mut e = Engine::new(SR);
    e.streamer = Some(streamer.clone());
    e.multi = Some(Box::new(l));
    e.multi_changed();
    Rig { e, streamer, pool }
}

/// A drum piece's settings: no velocity level (the layers only), no
/// effects.
pub(crate) fn values() -> Vec<f32> {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    v[MODE] = M_MULTI as f32;
    v[SUSTAIN] = 100.0;
    v[REVERB] = 0.0;
    v[VELOCITY] = 0.0;
    v[VOICES] = 2.0;
    v
}

pub(crate) fn on(key: u8, vel127: u8) -> NoteKind {
    NoteKind::On {
        key,
        velocity: vel127 as f32 / 127.0,
    }
}

impl Rig {
    pub(crate) fn render(&mut self, v: &[f32], ev: &[(usize, NoteKind)], n: usize) -> Vec<f32> {
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        let mut at = 0;
        while at < n {
            let len = 256.min(n - at);
            let notes: Vec<Note> = ev
                .iter()
                .filter(|(t, _)| *t >= at && *t < at + len)
                .map(|(t, k)| Note {
                    offset: (t - at) as u32,
                    kind: *k,
                    channel: 0,
                })
                .collect();
            if let Some(p) = &self.pool {
                niruaudio::stream::wait_filled(p, std::time::Duration::from_secs(5));
            }
            self.e
                .process(v, &notes, &mut l[at..at + len], &mut r[at..at + len]);
            at += len;
        }
        l
    }

    /// One hit alone: the level it plays at (a little after its start).
    pub(crate) fn one(&mut self, v: &[f32], key: u8, vel: u8) -> f32 {
        // Nothing else sounding (the round robin history stays).
        self.e.reset();
        let out = self.render(v, &[(0, on(key, vel))], 2048);
        out[1000]
    }
}

// ---------------------------------------------------------------- names

#[test]
fn names_read_group_name_variant_articulation_layer_and_take() {
    use drumpack::parse_name;
    let n = parse_name("SNARE_FrozenLake_RAW_v3_rr2", Some("SNARE")).unwrap();
    assert_eq!(
        (
            n.group.as_str(),
            n.name.as_str(),
            n.variant.as_str(),
            n.art.clone(),
            n.layer,
            n.take
        ),
        ("SNARE", "FrozenLake", "RAW", None, Some(3), Some(2))
    );
    assert_eq!(n.piece_id(), "SNARE_FrozenLake_RAW");
    let n = parse_name("HAT_HalfOpen_v2_rr1", Some("HAT")).unwrap();
    assert_eq!(
        (n.piece_id().as_str(), n.art.as_deref()),
        ("HAT", Some("HalfOpen"))
    );
    let n = parse_name("RIDE_Bell_v1_rr3", None).unwrap();
    assert_eq!(
        (n.piece_id().as_str(), n.art.as_deref(), n.take),
        ("RIDE", Some("Bell"), Some(3))
    );
    let n = parse_name("KICK_Avalanche_v2_rr1", None).unwrap();
    assert_eq!(
        (n.piece_id().as_str(), n.layer),
        ("KICK_Avalanche", Some(2))
    );
    let n = parse_name("CYM_TrashChina20_v4_rr3", None).unwrap();
    assert_eq!(
        (n.piece_id().as_str(), n.art.clone()),
        ("CYM_TrashChina20", None)
    );
    // Odd ones: two words for the articulation, take before layer, no
    // take, no layer, a named ride's articulation, spaces, lower case, a
    // name with no group of its own (the folder's), nothing but numbers.
    let n = parse_name("HAT_Half_Open_v2", None).unwrap();
    assert_eq!(
        (n.art.as_deref(), n.layer, n.take),
        (Some("HalfOpen"), Some(2), None)
    );
    let n = parse_name("TOM_DeepFloor_rr2_v1", None).unwrap();
    assert_eq!(
        (n.piece_id().as_str(), n.layer, n.take),
        ("TOM_DeepFloor", Some(1), Some(2))
    );
    let n = parse_name("RIDE_Dark22_Bell_v1", None).unwrap();
    assert_eq!(
        (n.piece_id().as_str(), n.art.as_deref()),
        ("RIDE_Dark22", Some("Bell"))
    );
    let n = parse_name("Big Kick v2", Some("KICK")).unwrap();
    assert_eq!((n.piece_id().as_str(), n.layer), ("KICK_BigKick", Some(2)));
    let n = parse_name("gong_temple_v1", Some("GONG")).unwrap();
    assert_eq!(n.piece_id(), "GONG_temple");
    let n = parse_name("HH_Closed_v1_rr1", Some("hihat")).unwrap();
    assert_eq!((n.group.as_str(), n.art.as_deref()), ("HH", Some("Closed")));
    let n = parse_name("Shaker", Some("PERC")).unwrap();
    assert_eq!(
        (n.piece_id().as_str(), n.layer, n.take),
        ("PERC_Shaker", None, None)
    );
    assert!(parse_name("v1_rr2", None).is_none());
    // Groups and articulations come from the table, not from a pack.
    assert_eq!(drumpack::group_kind("HiHat").role, "hihat");
    assert_eq!(drumpack::group_kind("crash").role, "cymbals");
    assert_eq!(drumpack::group_kind("GONG").role, "perc");
    assert_eq!(
        drumpack::art_kind("HAT", "half-open").unwrap().name,
        "HalfOpen"
    );
    assert_eq!(drumpack::art_kind("RIDE", "cup").unwrap().name, "Bell");
    assert!(drumpack::art_kind("KICK", "open").is_none());
}

#[test]
fn a_pack_becomes_pieces_with_their_layers_takes_keys_and_chokes() {
    let t = Tmp::new("pieces");
    let (dir, _) = winter_pack(&t.0);
    assert!(drumpack::is_drum_pack(&dir));
    let d = drumpack::read(&dir).unwrap();
    assert_eq!(d.name, "WINTERLIKE");
    let ids: Vec<&str> = d.pieces.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "KICK_Stone",
            "SNARE_Iron_GATED",
            "SNARE_Iron_RAW",
            "HAT",
            "RIDE",
            "CYM_Dark16",
            "AUX_SideStick"
        ]
    );
    assert!(d.unknown.is_empty(), "{:?}", d.unknown);
    assert_eq!(
        d.files.len(),
        6 + 15 + 15 + 15 + 4 + 6 + 10 + 15 + 18 + 12 + 6,
        "Demos and loose files are not drums"
    );
    let hat = &d.pieces[3];
    assert_eq!(hat.role, "hihat");
    let arts: Vec<(&str, Vec<u8>, usize)> = hat
        .arts
        .iter()
        .map(|a| (a.name.as_str(), a.keys.clone(), a.layers.len()))
        .collect();
    assert_eq!(
        arts,
        [
            ("TightClosed", vec![64], 2),
            ("Closed", vec![42], 5),
            ("Pedal", vec![44], 3),
            ("HalfOpen", vec![66], 5),
            ("Open", vec![46], 5)
        ]
    );
    assert_eq!(
        hat.chokes,
        vec![(
            vec!["TightClosed".to_string(), "Closed".into(), "Pedal".into()],
            vec!["HalfOpen".to_string(), "Open".into()]
        )]
    );
    assert_eq!(hat.layers(), 5);
    assert_eq!(hat.takes(), 3);
    let ride = &d.pieces[4];
    assert_eq!(
        ride.arts
            .iter()
            .map(|a| (a.name.as_str(), a.keys[0]))
            .collect::<Vec<_>>(),
        [("Bow", 51), ("Bell", 53), ("Edge", 59)]
    );
    assert!(d.pieces[5].cymbal && ride.cymbal);
    // A piece with one articulation plays on every key.
    assert_eq!(d.pieces[0].key_text(), "every key");
    // Ranges: the kit SFZ's for the RAW snare (it names those files), an
    // even split for the gated one.
    let raw = &d.pieces[2];
    assert_eq!(
        drumpack::layer_ranges(&d, raw, &raw.arts[0]),
        [(1, 30), (31, 55), (56, 80), (81, 105), (106, 127)]
    );
    let gated = &d.pieces[1];
    assert_eq!(
        drumpack::layer_ranges(&d, gated, &gated.arts[0]),
        [(1, 25), (26, 50), (51, 76), (77, 101), (102, 127)]
    );
    assert_eq!(d.sfz_veltrack, Some(22.0));
}

#[test]
fn kit_maps_in_csv_and_sfz_name_pieces_and_articulations() {
    let t = Tmp::new("kits");
    let (dir, _) = winter_pack(&t.0);
    let d = drumpack::read(&dir).unwrap();
    assert_eq!(d.kits.len(), 2);
    let csv = d
        .kits
        .iter()
        .find(|k| k.kind == drumpack::KitKind::Csv)
        .unwrap();
    let row = |k: &drumpack::KitMap, key: u8| {
        let r = k.rows.iter().find(|r| r.key == key)?;
        let p = &d.pieces[r.piece];
        Some((p.id.clone(), p.arts[r.art].name.clone()))
    };
    assert_eq!(row(csv, 36), Some(("KICK_Stone".into(), "Hit".into())));
    assert_eq!(row(csv, 38), Some(("SNARE_Iron_RAW".into(), "Hit".into())));
    assert_eq!(
        row(csv, 40),
        Some(("SNARE_Iron_GATED".into(), "Hit".into()))
    );
    assert_eq!(row(csv, 42), Some(("HAT".into(), "Closed".into())));
    assert_eq!(row(csv, 54), Some(("HAT".into(), "TightClosed".into())));
    assert_eq!(row(csv, 59), Some(("RIDE".into(), "Edge".into())));
    assert_eq!(row(csv, 49), Some(("CYM_Dark16".into(), "Hit".into())));
    assert_eq!(row(csv, 77), None);
    // What does not match is said: a name with no piece, a layer count
    // that differs from the files.
    assert!(
        csv.warnings.iter().any(|w| w.contains("Nothing")),
        "{:?}",
        csv.warnings
    );
    assert!(csv
        .warnings
        .iter()
        .any(|w| w.contains("key 35") && w.contains("layers")));
    let sfz = d
        .kits
        .iter()
        .find(|k| k.kind == drumpack::KitKind::Sfz)
        .unwrap();
    assert_eq!(
        sfz.rows.iter().map(|r| r.key).collect::<Vec<_>>(),
        [36, 38, 42, 46]
    );
    assert_eq!(row(sfz, 46), Some(("HAT".into(), "Open".into())));
}

#[test]
fn a_minimal_pack_and_an_odd_pack_load_and_old_packs_are_not_drum_packs() {
    let t = Tmp::new("shapes");
    let (mini, _) = mini_pack(&t.0);
    assert!(drumpack::is_drum_pack(&mini));
    let d = drumpack::read(&mini).unwrap();
    assert_eq!(d.pieces.len(), 2);
    let k = &d.pieces[0];
    assert_eq!((k.id.as_str(), k.layers(), k.takes()), ("KICK_Thud", 2, 1));
    assert_eq!(
        drumpack::layer_ranges(&d, k, &k.arts[0]),
        [(1, 63), (64, 127)]
    );
    assert!(k.warnings.is_empty());
    let (odd, _) = odd_pack(&t.0);
    let d = drumpack::read(&odd).unwrap();
    assert_eq!(d.name, "Odd Kit");
    let ids: Vec<&str> = d.pieces.iter().map(|p| p.id.as_str()).collect();
    // PERC is a word of the AUX group; FX and GONG are not in the table.
    assert_eq!(
        ids,
        ["HH", "TOM_Low", "PERC_Shaker", "FX_Rise", "GONG_Temple"]
    );
    let gong = d.pieces.iter().find(|p| p.id == "GONG_Temple").unwrap();
    assert_eq!(
        (gong.label.as_str(), gong.role.as_str()),
        ("Temple Gong", "cymbals")
    );
    assert_eq!(
        drumpack::layer_ranges(&d, gong, &gong.arts[0]),
        [(1, 90), (91, 127)]
    );
    let hh = &d.pieces[0];
    assert_eq!(
        hh.arts
            .iter()
            .map(|a| (a.name.as_str(), a.keys.clone()))
            .collect::<Vec<_>>(),
        [("Closed", vec![60]), ("Open", vec![62, 63])]
    );
    assert_eq!(
        hh.chokes,
        vec![(vec!["Closed".to_string()], vec!["Open".to_string()])]
    );
    let tom = &d.pieces[1];
    assert!(
        tom.warnings.iter().any(|w| w.contains("v2 missing")),
        "{:?}",
        tom.warnings
    );
    assert!(
        tom.warnings.iter().any(|w| w.contains("takes")),
        "{:?}",
        tom.warnings
    );
    // pack.toml's defaults reach the piece.
    let (_, dd) = drumpack::piece_desc(&d, "GONG_Temple", &PieceMap::default()).unwrap();
    assert_eq!((dd.crossfade, dd.velocity, dd.cycle), (6, Some(40.0), true));
    // FLAC plays.
    let i = load(&odd, "GONG_Temple", "", StreamMode::Never);
    assert_eq!(i.samples.len(), 4);
    // The check names what it found and what is wrong.
    let (text, ok) = drumpack::check(&odd);
    assert!(ok);
    for want in [
        "GONG_Temple",
        "TOM_Low",
        "v2 missing",
        "OTHER SOUNDS",
        "GONG 1",
        "48000 Hz",
        "warnings",
    ] {
        assert!(text.contains(want), "{want} in\n{text}");
    }
    let (text, _) = drumpack::check(&mini);
    assert!(text.trim_end().ends_with("OK"), "{text}");
    // Old one-sample packs stay as they are.
    let old = old_pack(&t.0);
    assert!(!drumpack::is_drum_pack(&old));
}

// ---------------------------------------------------------------- playing

#[test]
fn velocity_picks_the_layer_and_the_sfz_ranges_win() {
    let _s = serial();
    let t = Tmp::new("layers");
    let (dir, c) = winter_pack(&t.0);
    let mut rig = rig(load(&dir, "SNARE_Iron_RAW", "", StreamMode::Never));
    let mut v = values();
    v[RR_MODE] = 1.0;
    for (vel, layer) in [
        (1, 1),
        (30, 1),
        (31, 2),
        (55, 2),
        (80, 3),
        (100, 4),
        (106, 5),
        (127, 5),
    ] {
        rig.e.reset();
        rig.e.multi_changed();
        let x = rig.one(&v, 38, vel);
        let f = c.which(x).unwrap_or("none");
        assert!(f.contains(&format!("_v{layer}_")), "velocity {vel}: {f}");
    }
    // Every key plays a piece with one articulation.
    let x = rig.one(&v, 70, 127);
    assert!(c.which(x).is_some_and(|f| f.contains("_v5_")));
    // The velocity curve: + reaches the loud layers sooner.
    v[VEL_CURVE] = 100.0;
    rig.e.multi_changed();
    let x = rig.one(&v, 38, 40);
    let f = c.which(x).unwrap();
    assert!(f.contains("_v4_") || f.contains("_v5_"), "{f}");
    // The Velocity amount scales within the layer: v^(2 s).
    v[VEL_CURVE] = 0.0;
    v[VELOCITY] = 50.0;
    rig.e.multi_changed();
    let x = rig.one(&v, 38, 64);
    let base = level(
        c.0.iter()
            .position(|n| n == "SNARE_Iron_RAW_v3_rr1")
            .unwrap()
            + 1,
    );
    let want = base * (64.0f32 / 127.0).powf(1.0);
    assert!((x - want).abs() < 1e-4, "{x} {want}");
}

#[test]
fn layers_crossfade_near_their_boundary() {
    let _s = serial();
    let t = Tmp::new("xfade");
    let (dir, c) = mini_pack(&t.0);
    let mut rig = rig(load(&dir, "KICK_Thud", "", StreamMode::Never));
    let mut v = values();
    let (a, b) = (level(1), level(2));
    // Off: one layer or the other.
    assert!((rig.one(&v, 36, 63) - a).abs() < 1e-5);
    assert!((rig.one(&v, 36, 64) - b).abs() < 1e-5);
    v[LAYER_XF] = 10.0;
    // Far from the boundary (63.5): still one layer.
    assert!((rig.one(&v, 36, 40) - a).abs() < 1e-5);
    assert!((rig.one(&v, 36, 100) - b).abs() < 1e-5);
    // Near it: both, equal power, the nearer louder.
    for vel in [59u8, 62, 63, 64, 65, 68] {
        let x = rig.one(&v, 36, vel);
        let up = vel as f32 + 0.0;
        let u = if up <= 63.5 {
            (up - (63.5 - 5.0)) / 10.0
        } else {
            ((64.0 - 0.5 + 5.0) - up) / 10.0
        };
        let th = u.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
        let want = if up <= 63.5 {
            a * th.cos() + b * th.sin()
        } else {
            b * th.cos() + a * th.sin()
        };
        assert!((x - want).abs() < 1e-4, "vel {vel}: {x} {want}");
    }
    let _ = c;
}

#[test]
fn round_robins_never_repeat_the_last_take_or_go_in_turn() {
    let _s = serial();
    let t = Tmp::new("rr");
    let (dir, c) = winter_pack(&t.0);
    let mut rig = rig(load(&dir, "SNARE_Iron_GATED", "", StreamMode::Never));
    let mut v = values();
    let take = |rig: &mut Rig, v: &[f32]| {
        let x = rig.one(v, 38, 127);
        let f = c.which(x).unwrap().to_string();
        f[f.len() - 1..].to_string()
    };
    let random: Vec<String> = (0..40).map(|_| take(&mut rig, &v)).collect();
    assert!(random.windows(2).all(|w| w[0] != w[1]), "{random:?}");
    for t in ["1", "2", "3"] {
        assert!(random.iter().any(|x| x == t), "{random:?}");
    }
    // The same from the start (a render is repeatable).
    rig.e.multi_changed();
    let again: Vec<String> = (0..40).map(|_| take(&mut rig, &v)).collect();
    assert_eq!(random, again);
    v[RR_MODE] = 1.0;
    rig.e.multi_changed();
    let cycle: Vec<String> = (0..6).map(|_| take(&mut rig, &v)).collect();
    assert_eq!(cycle, ["1", "2", "3", "1", "2", "3"]);
}

/// The open hat's level in `out` (the closed one is `other`).
fn part(out: &[f32], i: usize, other: f32) -> f32 {
    out[i] - other
}

#[test]
fn closing_hats_choke_open_ones_with_a_short_fade() {
    let _s = serial();
    let t = Tmp::new("choke");
    let (dir, c) = winter_pack(&t.0);
    let mut rig = rig(load(&dir, "HAT", "", StreamMode::Never));
    let mut v = values();
    v[RR_MODE] = 1.0;
    let code = |n: &str| level(c.0.iter().position(|x| x == n).unwrap() + 1);
    let open = code("HAT_Open_v5_rr1");
    let closed = code("HAT_Closed_v5_rr1");
    let at = 4000;
    let out = rig.render(&v, &[(0, on(46, 127)), (at, on(42, 127))], 8000);
    assert!((out[at - 10] - open).abs() < 1e-5);
    // Over 30 ms the open hat fades to nothing, smoothly; the closed one
    // plays on.
    let fade = (0.03 * SR) as usize;
    let mut last = open;
    for i in at..at + fade {
        let o = part(&out, i, closed);
        assert!(o <= last + 1e-6 && o >= -1e-6, "{i}: {o}");
        assert!(last - o < open * 0.01, "no step at {i}");
        last = o;
    }
    assert!(
        (out[at + fade + 50] - closed).abs() < 1e-5,
        "only the closed hat"
    );
    // A closed hat does not choke a closed hat, nor an open one another.
    rig.e.multi_changed();
    let out = rig.render(&v, &[(0, on(42, 127)), (500, on(42, 127))], 3000);
    let c2 = code("HAT_Closed_v5_rr2");
    assert!((out[2000] - (closed + c2)).abs() < 1e-5);
    // The pedal chokes too; a ride does not.
    rig.e.multi_changed();
    let out = rig.render(&v, &[(0, on(46, 127)), (500, on(44, 127))], 4000);
    let pedal = code("HAT_Pedal_v3_rr1");
    assert!((out[3500] - pedal).abs() < 1e-5);
}

#[test]
fn the_pedal_cc4_picks_how_open_the_hat_is_and_closing_it_chokes() {
    let _s = serial();
    let t = Tmp::new("cc4");
    let (dir, c) = winter_pack(&t.0);
    let mut rig = rig(load(&dir, "HAT", "", StreamMode::Never));
    let mut v = values();
    v[RR_MODE] = 1.0;
    v[HAT_CC4] = 1.0;
    let art = |rig: &mut Rig, v: &[f32], cc: f32| {
        rig.e.multi_changed();
        let out = rig.render(v, &[(0, NoteKind::Cc(4, cc)), (10, on(42, 127))], 2048);
        let f = c.which(out[1500]).unwrap_or("none").to_string();
        f.split('_').nth(1).unwrap_or("").to_string()
    };
    assert_eq!(art(&mut rig, &v, 0.0), "Open");
    assert_eq!(art(&mut rig, &v, 1.0), "TightClosed");
    assert_eq!(art(&mut rig, &v, 0.85), "Closed");
    assert_eq!(art(&mut rig, &v, 0.45), "HalfOpen");
    // The pedal key keeps its own sound.
    rig.e.multi_changed();
    let out = rig.render(&v, &[(0, on(44, 127))], 2048);
    assert!(c.which(out[1500]).unwrap().starts_with("HAT_Pedal"));
    // Off: the key's own articulation whatever the pedal says.
    v[HAT_CC4] = 0.0;
    assert_eq!(art(&mut rig, &v, 0.0), "Closed");
    // Closing the pedal on a ringing open hat chokes it.
    v[HAT_CC4] = 1.0;
    rig.e.multi_changed();
    let out = rig.render(
        &v,
        &[
            (0, NoteKind::Cc(4, 0.0)),
            (10, on(46, 127)),
            (2000, NoteKind::Cc(4, 1.0)),
        ],
        6000,
    );
    assert!(out[1500] > 0.0);
    assert!(out[5000].abs() < 1e-6, "{}", out[5000]);
}

#[test]
fn aftertouch_chokes_a_cymbal_and_a_kit_map_picks_the_keys() {
    let _s = serial();
    let t = Tmp::new("cym");
    let (dir, c) = winter_pack(&t.0);
    let mut rig = rig(load(&dir, "CYM_Dark16", "", StreamMode::Never));
    let v = values();
    let out = rig.render(
        &v,
        &[(0, on(49, 127)), (2000, NoteKind::Pressure(1.0))],
        6000,
    );
    assert!(out[1500] > 0.0);
    assert!(out[5000].abs() < 1e-6);
    // A map: the hi-hat on the kit's keys only (others play nothing).
    let mut rig = rig_map(
        &dir,
        "HAT",
        "Closed=42,Open=46,TightClosed=54,HalfOpen=56,Pedal=44",
    );
    let x = rig.one(&v, 54, 127);
    assert!(c.which(x).unwrap().starts_with("HAT_TightClosed"));
    assert_eq!(rig.one(&v, 41, 127), 0.0, "41 is not in the map");
    assert_eq!(rig.one(&v, 36, 127), 0.0);
    // A piece with one articulation on one key.
    let mut rig = rig_map(&dir, "KICK_Stone", "=36");
    assert!(rig.one(&v, 36, 127) > 0.0);
    assert_eq!(rig.one(&v, 38, 127), 0.0);
}

fn rig_map(dir: &Path, piece: &str, map: &str) -> Rig {
    rig(load(dir, piece, map, StreamMode::Never))
}

#[test]
fn an_sfz_kit_piece_plays_those_regions_with_their_chokes() {
    let _s = serial();
    let t = Tmp::new("sfzpiece");
    let (dir, c) = winter_pack(&t.0);
    let i = load(&dir, "sfz:KIT.sfz:42,46", "", StreamMode::Never);
    let d = i.drum.as_ref().unwrap();
    assert_eq!(d.desc.label, "HAT");
    assert!(d.desc.cycle);
    assert_eq!(d.desc.velocity, Some(22.0));
    assert_eq!(
        d.desc
            .arts
            .iter()
            .map(|a| (a.0.as_str(), a.1.clone(), a.3))
            .collect::<Vec<_>>(),
        [
            ("Closed", vec![42], HatRole::Closes),
            ("Open", vec![46], HatRole::Rings)
        ]
    );
    let mut rig = rig(i);
    let mut v = values();
    v[RR_MODE] = 1.0;
    // group=1 off_by=1: any hat chokes any hat, the closed one too.
    let out = rig.render(&v, &[(0, on(42, 127)), (1000, on(42, 127))], 4000);
    let c2 = level(c.0.iter().position(|x| x == "HAT_Closed_v5_rr2").unwrap() + 1);
    assert!((out[3500] - c2).abs() < 1e-5);
    assert_eq!(rig.one(&v, 38, 127), 0.0, "only the keys asked for");
}

#[test]
fn a_streamed_drum_piece_does_not_allocate() {
    let _s = serial();
    let t = Tmp::new("alloc");
    let (dir, _) = winter_pack(&t.0);
    let i = load(&dir, "HAT", "", StreamMode::Always);
    assert!(i.streaming);
    let mut rig = rig(i);
    let mut v = values();
    v[LAYER_XF] = 8.0;
    v[HAT_CC4] = 1.0;
    v[VELOCITY] = 30.0;
    let mut l = vec![0.0; 256];
    let mut r = vec![0.0; 256];
    for b in 0..600 {
        let k = |kind| Note {
            offset: (b * 7 % 200) as u32,
            kind,
            channel: 0,
        };
        let notes: Vec<Note> = match b % 6 {
            0 => vec![k(on(46, 50)), k(NoteKind::Cc(4, 0.0))],
            1 => vec![k(on(42, 96)), k(on(44, 30))],
            2 => vec![k(NoteKind::Cc(4, 1.0)), k(on(45, 64))],
            3 => vec![k(NoteKind::Pressure(1.0)), k(on(41, 100))],
            4 => vec![k(NoteKind::Off {
                key: 46,
                velocity: 0.0,
            })],
            _ => Vec::new(),
        };
        if let Some(p) = &rig.pool {
            niruaudio::stream::wait_filled(p, std::time::Duration::from_secs(5));
        }
        l.fill(0.0);
        r.fill(0.0);
        ALLOCS.store(0, O::Relaxed);
        COUNT.with(|c| c.set(true));
        rig.e.process(&v, &notes, &mut l, &mut r);
        COUNT.with(|c| c.set(false));
        assert_eq!(ALLOCS.load(O::Relaxed), 0, "block {b}");
        drop(notes);
    }
}

#[test]
fn a_piece_loads_through_the_plugin_and_brings_its_settings() {
    use niruaudio::plugin::Plugin;
    let _s = serial();
    let t = Tmp::new("plugin");
    let (dir, _) = winter_pack(&t.0);
    let shared = niruaudio::plugin::new_shared::<crate::NiruSample>();
    let p = crate::NiruSample::new(SR, 256, shared.clone());
    let st = p.multi_status.clone();
    crate::multi::page::choose_piece(&shared, &st, &dir, "HAT");
    assert!(p.wait_pack(60.0));
    // The loader posts it; settings come with a chosen piece.
    let t0 = std::time::Instant::now();
    while st.view().state != multi::V_LOADED && t0.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let view = st.view();
    assert_eq!(view.state, multi::V_LOADED);
    assert!(view.drum);
    assert_eq!(view.piece, "HAT");
    assert_eq!(shared.get(MODE) as usize, M_MULTI);
    assert_eq!(shared.get(VELOCITY), 22.0, "the kit SFZ's amp_veltrack");
    assert_eq!(shared.string(multi::SLOT_PIECE), "HAT");
    let _ = inst::SLOTS;
}
