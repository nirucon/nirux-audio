//! The 0.7 additions: kits are sounds only (choosing one leaves the
//! patterns alone), the pattern library (factory kits, genre packs, the
//! user's own files) and the fat layered voice types and their kits.
//! Files are written only in temporary folders (`library::set_dir`).
use super::*;
use crate::library::{self, PatData, Save, Set, Source};
use crate::views::{self, Item};
use std::sync::Mutex;

/// The tests that use the library folder run one at a time.
static LIB_LOCK: Mutex<()> = Mutex::new(());

/// The number of types of each voice in 0.6 (0.7 types come after).
pub(super) const TYPES_06: [usize; VOICES] = [6, 5, 7, 5, 6, 6, 4, 5, 5, 6, 6, 5];
/// The kits of 0.6 (0.7 kits come after).
pub(super) const KITS_06: usize = 25;

fn hit(v: usize, k: usize, snap: f32, secs: f32) -> Vec<f32> {
    let mut rig = Rig::new(48000.0);
    rig.vset(v, F_TYPE, k as f32);
    rig.vset(v, F_SNAP, snap);
    rig.vset(v, F_ROOM, 0.0);
    rig.set(TAPE, 0.0);
    rig.set(GLUE, 0.0);
    rig.play_notes(&[(24 + v as u8, 1.0)], secs)
}

fn span(x: &[f32], a: f32, b: f32) -> &[f32] {
    let sr = 48000.0;
    &x[((a * sr) as usize).min(x.len())..((b * sr) as usize).min(x.len())]
}

/// The level (dB) of a band around `f` (a two-pole band pass).
fn band_db(x: &[f32], f: f32) -> f32 {
    let mut svf = voices::Svf::default();
    svf.set(48000.0, f, 2.0);
    let y: Vec<f32> = x.iter().map(|v| svf.tick(*v).1).collect();
    db(rms(&y))
}

fn type_index(v: usize, name: &str) -> usize {
    TYPES[v].iter().position(|t| *t == name).expect(name)
}

#[test]
#[ignore]
fn analyse_types() {
    let list: Vec<(usize, &str)> = std::env::var("TYPES")
        .unwrap_or_default()
        .split(',')
        .filter_map(|e| {
            let (v, t) = e.split_once(':')?;
            let v = VOICE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(v))?;
            Some((
                v,
                TYPES[v]
                    .iter()
                    .copied()
                    .find(|n| n.eq_ignore_ascii_case(t))?,
            ))
        })
        .collect();
    let bands = [
        35.0, 50.0, 70.0, 100.0, 150.0, 220.0, 400.0, 800.0, 1600.0, 3200.0, 6400.0,
    ];
    for (v, t) in list {
        let x = hit(v, type_index(v, t), 50.0, 4.0);
        let pk = db(peak(&x));
        eprintln!(
            "{} {t}: peak {pk:.1} decay {:.2} s centroid {:.0}",
            VOICE_NAMES[v],
            decay40(&x, 48000.0),
            centroid(&x, 48000.0)
        );
        for (a, b) in [
            (0.0, 0.03),
            (0.03, 0.12),
            (0.12, 0.3),
            (0.3, 0.6),
            (0.6, 1.2),
        ] {
            let w = span(&x, a, b);
            let line: Vec<String> = bands
                .iter()
                .map(|f| format!("{:5.0}", band_db(w, *f) - pk))
                .collect();
            eprintln!(
                "  {a:4.2}-{b:4.2} rms {:5.1} | {}",
                db(rms(w)) - pk,
                line.join(" ")
            );
        }
    }
}

// ------------------------------------------------- kits are sounds only

fn editor(shared: &Arc<Shared>) -> niruaudio::gui::Editor {
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruBeat>(),
        NiruBeat::info(),
        &PARAMS,
        FACTORY,
        shared.clone(),
        1.0,
    );
    ed.preview_theme("niru-noir", 1.0);
    ed.tick();
    ed
}

fn press(ed: &mut niruaudio::gui::Editor, x: f32, y: f32) {
    ed.mouse_down(1, x, y, false);
    ed.mouse_up(1);
    ed.tick();
}

/// A new instance has an empty grid and plays nothing of its own; MIDI
/// still plays. Choosing a kit in the editor's preset menu changes the
/// sounds and leaves the patterns, the chain and the groove settings.
#[test]
fn a_new_instance_is_empty_and_kits_leave_the_patterns() {
    // The preset arrows walk the factory kits only: the user's own
    // presets (a real home has some) stay out of it.
    let root = std::env::temp_dir().join(format!("nirubeat-presets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    niruaudio::preset::set_user_root(Some(root.clone()));
    let shared = new_shared::<NiruBeat>();
    let mut p = NiruBeat::new(48000.0, 512, shared.clone());
    assert!((0..seq::DATA_LEN).all(|i| shared.data_get(i) == 0));
    assert_eq!(shared.get(PLAY), 0.0, "Host: an empty grid is silent");
    let values = shared.snapshot();
    let mut silent = true;
    for k in 0..200 {
        let ctx = Context {
            transport: Transport {
                playing: true,
                tempo: 120.0,
                beats: Some(k as f64 * 512.0 / 48000.0 * 2.0),
                ..Default::default()
            },
            shared: &shared,
            sample_rate: 48000.0,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
        p.process(&values, &ctx, &mut l, &mut r);
        silent &= peak(&l) == 0.0;
    }
    assert!(silent, "a new instance plays nothing on its own");
    assert!(!NiruBeat::presets_load_data());
    assert!(niruaudio::plugin::editor_spec::<NiruBeat>().presets_keep_data);
    for k in [PATTERN, PLAY, SWING, HUMANIZE, SONG] {
        assert!(
            PARAMS[k].keep,
            "{} stays when a kit is chosen",
            PARAMS[k].key
        );
    }
    for v in 0..VOICES {
        assert!(!PARAMS[voice_param(v, F_TYPE)].keep);
    }
    // The user's pattern C, a chain and a groove.
    seq::set_step(
        &shared,
        2,
        KICK,
        3,
        seq::Step {
            on: true,
            accent: true,
            ..Default::default()
        },
    );
    seq::set_song_text(&shared, "CCA");
    shared.set(PATTERN, 2.0);
    shared.set(SWING, 33.0);
    shared.set(PLAY, 2.0);
    let before = shared.data_hex();
    // The next kit through the LCD's arrow until Ritual (a new instance
    // shows Init).
    let lcd = niruaudio::gui::editor::lcd_rect(display::W);
    let mut ed = editor(&shared);
    for _ in 0..3 {
        if shared.preset_name() != "Ritual" {
            press(&mut ed, lcd.right() - 11.0, lcd.cy());
        }
    }
    assert_eq!(shared.preset_name(), "Ritual");
    assert_eq!(
        TYPES[WAR][shared.get(voice_param(WAR, F_TYPE)) as usize],
        "Taiko",
        "the sounds changed"
    );
    assert_eq!(shared.data_hex(), before, "the patterns stayed");
    assert_eq!(seq::song_text(&shared), "CCA");
    assert_eq!(shared.get(PATTERN), 2.0);
    assert_eq!(shared.get(SWING), 33.0);
    assert_eq!(shared.get(PLAY), 2.0);
    // A saved project still restores everything.
    let state = save_state::<NiruBeat>(&shared);
    let other = new_shared::<NiruBeat>();
    let _q = NiruBeat::new(48000.0, 512, other.clone());
    assert!(load_state::<NiruBeat>(&other, &state));
    assert_eq!(other.data_hex(), before);
    assert_eq!(other.get(SWING), 33.0);
    assert_eq!(
        other.get(voice_param(WAR, F_TYPE)),
        shared.get(voice_param(WAR, F_TYPE))
    );
    // MIDI still plays on the empty grid.
    let mut rig = Rig::new(48000.0);
    let x = rig.play_notes(&[(36, 1.0)], 0.3);
    assert!(peak(&x) > 0.1);
    let _ = std::fs::remove_dir_all(&root);
}

// ------------------------------------------------------ the library

/// The step count of `text` (as `seq::parse_lane` reads it).
fn steps(text: &str) -> usize {
    seq::parse_lane(text).1
}

#[test]
fn the_genre_packs_are_complete_grooves() {
    let names: Vec<&str> = packs::PACKS.iter().map(|p| p.name).collect();
    for want in [
        "Doom Half-Time",
        "Funeral Doom",
        "EBM",
        "Martial Industrial",
        "Goth 4/4",
        "80s Drum Machine",
        "Ritual and Tribal",
        "Death Industrial",
        "Odd Meters",
    ] {
        assert!(names.contains(&want), "{want}");
    }
    let (mut acc, mut flam, mut rat, mut chance) = (0, 0, 0, 0);
    for pk in packs::PACKS {
        assert!(!pk.info.is_empty() && pk.info.len() <= 34, "{}", pk.info);
        assert_eq!(pk.patterns.len(), 8, "{}", pk.name);
        let mut slots = 0u8;
        for p in pk.patterns {
            slots |= 1 << p.slot;
            assert!(p.len >= 1 && p.len <= 32 && p.res < 4);
            assert!(p.lanes.len() >= 2, "{} {}", pk.name, p.slot);
            for (v, t) in p.lanes {
                assert_eq!(
                    steps(t),
                    p.len,
                    "{} {} {}",
                    pk.name,
                    PATTERNS[p.slot],
                    VOICE_NAMES[*v]
                );
                // A modifier follows a hit (it would do nothing after a rest).
                let mut last_hit = false;
                for c in t.chars() {
                    match c {
                        'x' | 'X' => last_hit = true,
                        '?' | ':' | ';' | 'f' | '2' | '3' => {
                            assert!(last_hit, "{} {}: {t}", pk.name, PATTERNS[p.slot]);
                            last_hit = false;
                        }
                        _ => last_hit = false,
                    }
                }
                let lane = seq::Lane(seq::parse_lane(t).0 .0);
                for s in 0..p.len {
                    let st = lane.get(s);
                    acc += st.accent as u32;
                    flam += (st.ratchet == 1) as u32;
                    rat += (st.ratchet >= 2) as u32;
                    chance += (st.prob > 0) as u32;
                }
            }
        }
        assert_eq!(slots, 0xff, "{}: every slot A to H", pk.name);
    }
    eprintln!("packs: {acc} accents, {flam} flams, {rat} ratchets, {chance} chance steps");
    assert!(acc > 200 && flam >= 8 && rat >= 15 && chance >= 15);
    // Odd meters really are odd.
    let odd = packs::PACKS
        .iter()
        .find(|p| p.name == "Odd Meters")
        .unwrap();
    let lens: Vec<usize> = odd.patterns.iter().map(|p| p.len).collect();
    assert!(lens.iter().filter(|l| *l % 4 != 0).count() >= 5, "{lens:?}");
    // The library holds them as sets.
    assert_eq!(library::pack_sets().len(), packs::PACKS.len());
    for s in library::pack_sets() {
        assert_eq!(s.mask(), 0xff, "{}", s.name);
    }
}

/// Every factory kit's patterns are in the library under its name, as the
/// kit's preset carries them.
#[test]
fn every_kit_brings_its_patterns_to_the_library() {
    let sets = library::kit_sets();
    assert_eq!(sets.len(), FACTORY.len());
    for (set, text) in sets.iter().zip(FACTORY) {
        let rig = Rig::new(48000.0);
        let p = parse_preset(&PARAMS, text, true);
        assert_eq!(set.name, p.name);
        rig.preset(&p.name);
        for k in 0..seq::PATTERN_COUNT {
            let d = PatData::read(&rig.shared, k);
            assert_eq!(set.pats[k].is_some(), !d.is_empty(), "{} {k}", p.name);
            if let Some(s) = set.pats[k] {
                assert_eq!(s, d, "{} {}", p.name, PATTERNS[k]);
            }
        }
        assert_eq!(set.swing, Some(p.values[SWING]));
        assert!(set.count() >= 1);
    }
    assert!(sets.iter().filter(|s| s.info.contains("BPM")).count() >= 24);
}

/// LOAD ALL replaces A to H and the groove, a letter fills the pattern
/// shown; nothing else changes (no sound, no chain).
#[test]
fn loading_changes_only_the_patterns() {
    let shared = new_shared::<NiruBeat>();
    let rig = Rig::new(48000.0);
    rig.preset("Velvet Doom");
    let sounds = rig.shared.snapshot();
    shared.apply(&sounds, "Velvet Doom", false);
    seq::set_song_text(&shared, "ABBA");
    // Something in H that the set leaves empty.
    seq::set_step(
        &shared,
        7,
        GONG,
        0,
        seq::Step {
            on: true,
            ..Default::default()
        },
    );
    let set = library::pack_sets()
        .iter()
        .find(|s| s.name == "EBM")
        .unwrap();
    let mut few = set.clone();
    few.pats[7] = None;
    library::load_all(&shared, &few);
    for (k, want) in set.pats.iter().enumerate().take(7) {
        assert_eq!(Some(PatData::read(&shared, k)), *want);
    }
    assert!(PatData::read(&shared, 7).is_empty(), "slot H emptied");
    assert_eq!(seq::song_text(&shared), "ABBA");
    let now = shared.snapshot();
    for (i, (a, b)) in sounds.iter().zip(&now).enumerate() {
        if i != SWING && i != HUMANIZE {
            assert_eq!(a, b, "{} changed", PARAMS[i].key);
        }
    }
    assert_eq!(shared.get(HUMANIZE), set.humanize.unwrap());
    // One pattern: Funeral Doom's C into the pattern shown (F).
    let fd = library::pack_sets()
        .iter()
        .find(|s| s.name == "Funeral Doom")
        .unwrap();
    shared.set(PATTERN, 5.0);
    let before: Vec<PatData> = (0..8).map(|k| PatData::read(&shared, k)).collect();
    assert!(library::load_one(
        &shared,
        fd,
        2,
        display::pattern_shown(&shared)
    ));
    for (k, old) in before.iter().enumerate() {
        let want = if k == 5 { fd.pats[2].unwrap() } else { *old };
        assert_eq!(PatData::read(&shared, k), want, "{k}");
    }
    assert_eq!(seq::header(&shared, 5), (12, 1));
    // A kit's set through the library plays its groove.
    let mut rig = Rig::new(48000.0);
    let kit = library::kit_sets()
        .iter()
        .find(|s| s.name == "Init")
        .unwrap();
    library::load_all(&rig.shared, kit);
    rig.play_host(120.0, 0.0, 2.0, 512);
    assert!(!hits_of(&rig, SNARE).is_empty());
}

fn tmp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("nirubeat-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn pattern_files_round_trip_and_never_overwrite() {
    // Every step a lane can hold, written and read back.
    let mut lane = seq::Lane::default();
    let mut s = 0;
    for accent in [false, true] {
        for prob in 0..4 {
            for ratchet in 0..4 {
                if s < 32 {
                    lane.set(
                        s,
                        seq::Step {
                            on: true,
                            accent,
                            prob,
                            ratchet,
                        },
                    );
                }
                s += 1;
            }
        }
    }
    assert_eq!(
        library::parse_tokens(&library::lane_tokens(&lane.0, 32)),
        lane.0
    );
    let mut set = Set::empty("Every \"step\" 1");
    let mut d = PatData {
        header: seq::encode_header(32, 3),
        ..Default::default()
    };
    d.lanes[SNARE] = lane.0;
    d.lanes[GONG][0] = 1;
    set.pats[4] = Some(d);
    set.pats[0] = Some(PatData::from_text(12, 2, &[(KICK, "X..x?.Xf.x2.")]));
    set.swing = Some(25.0);
    set.humanize = Some(10.0);
    let text = library::to_text(&set);
    let back = library::parse(&text).expect("parses");
    assert_eq!(back.pats, set.pats);
    assert_eq!(
        (back.swing, back.humanize, back.one),
        (Some(25.0), Some(10.0), false)
    );
    assert_eq!(back.name, "Every step 1");
    assert!(library::parse("# nothing\nname = \"x\"\n").is_none());
    // Files: never overwritten, listed, loaded into another instance.
    let _g = LIB_LOCK.lock();
    let dir = tmp_dir("patterns");
    let shared = new_shared::<NiruBeat>();
    library::load_all(
        &shared,
        library::pack_sets()
            .iter()
            .find(|s| s.name == "Goth 4/4")
            .unwrap(),
    );
    let a = library::save_into(&dir, &shared, "Goth night", Save::All).unwrap();
    let b = library::save_into(&dir, &shared, "Goth night", Save::All).unwrap();
    shared.set(PATTERN, 3.0);
    let c = library::save_into(&dir, &shared, "Open hats!", Save::One(3)).unwrap();
    assert_eq!(a.file_name().unwrap(), "goth-night.nbpat");
    assert_eq!(b.file_name().unwrap(), "goth-night-2.nbpat");
    assert_eq!(c.file_name().unwrap(), "open-hats.nbpat");
    let first = std::fs::read_to_string(&a).unwrap();
    assert!(first.contains("hat_closed = x . x ."), "{first}");
    let list = library::scan(&dir);
    let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Goth night", "Goth night 2", "Open hats!"]);
    assert!(list[2].one && list[2].mask() == 1 << 3);
    let other = new_shared::<NiruBeat>();
    library::load_all(&other, &list[0]);
    assert_eq!(other.data_hex(), shared.data_hex());
    library::load_one(&other, &list[2], 3, 0);
    assert_eq!(PatData::read(&other, 0), PatData::read(&shared, 3));
    assert!(library::save_into(&dir, &new_shared::<NiruBeat>(), "Empty", Save::All).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

fn lib_item(pred: impl Fn(&Item) -> bool) -> Item {
    *views::lib_items()
        .iter()
        .find(|it| pred(it))
        .expect("an item")
}

fn click_at(shared: &Shared, it: &Item, x: f32, y: f32) -> bool {
    let down = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    let _ = it;
    let id = [display::COLUMN]
        .into_iter()
        .chain((0..VOICES as u32).map(|v| display::ROW0 + v))
        .find(|&id| display::tile_rect(id).unwrap().contains(x, y))
        .expect("a tile");
    let r = display::tile_rect(id).unwrap();
    display::mouse(id, down, x - r.x, y - r.y, r, shared)
}

/// The PATTERNS view with the mouse, and SAVE through the LCD's text entry.
#[test]
fn the_patterns_view_loads_and_saves_with_the_mouse() {
    let _g = LIB_LOCK.lock();
    let dir = tmp_dir("view");
    library::set_dir(Some(dir.clone()));
    let shared = new_shared::<NiruBeat>();
    let mut ed = editor(&shared);
    let vr = views::view_rect(views::PATTERNS_VIEW);
    press(&mut ed, vr.cx(), vr.cy());
    assert_eq!(views::view(&shared), views::PATTERNS_VIEW);
    // Kits: page 2, then a letter of the first row loads into A.
    let next = lib_item(|it| matches!(it, Item::LibNext(_)));
    let b = views::bounds(&next);
    assert!(click_at(&shared, &next, b.cx(), b.cy()));
    assert_eq!(views::lib_page(&shared), 1);
    let row = views::lib_row_rect(0);
    let idx = views::lib_index(&shared, 0);
    let set = library::kit_sets()[idx].clone();
    let k = (0..8).find(|&k| set.pats[k].is_some()).unwrap();
    let l = views::lib_letter(k);
    assert!(click_at(
        &shared,
        &Item::LibRow(row, 0),
        row.x + l.cx(),
        row.y + l.cy()
    ));
    assert_eq!(Some(PatData::read(&shared, 0)), set.pats[k]);
    let status = shared.status.lock().unwrap().clone();
    assert!(status.contains(&set.name), "{status}");
    // Packs: LOAD ALL on the second row.
    let src = lib_item(|it| matches!(it, Item::LibSource(_, 1)));
    let b = views::bounds(&src);
    assert!(click_at(&shared, &src, b.cx(), b.cy()));
    assert_eq!(views::lib_source(&shared), Source::Packs);
    assert_eq!(views::lib_page(&shared), 0);
    let row = views::lib_row_rect(1);
    let la = views::LIB_LOAD_ALL;
    assert!(click_at(
        &shared,
        &Item::LibRow(row, 1),
        row.x + la.cx(),
        row.y + la.cy()
    ));
    let pack = &library::pack_sets()[1];
    for (k, want) in pack.pats.iter().enumerate() {
        assert_eq!(Some(PatData::read(&shared, k)), *want);
    }
    // SAVE ALL: the LCD asks for a name; Escape saves nothing.
    let save = lib_item(|it| matches!(it, Item::LibSave(_, 1)));
    let b = views::bounds(&save);
    press(&mut ed, b.cx(), b.cy());
    assert!(ed.has_entry(), "the LCD takes the name");
    ed.key(None, false, true, false);
    ed.tick();
    ed.tick();
    assert!(library::scan(&dir).is_empty());
    press(&mut ed, b.cx(), b.cy());
    for ch in "Crawl".chars() {
        ed.key(Some(ch), false, false, false);
    }
    ed.key(None, true, false, false);
    ed.tick();
    ed.tick();
    let list = library::scan(&dir);
    assert_eq!(list.len(), 1, "saved once");
    assert_eq!(list[0].name, "Crawl");
    assert_eq!(list[0].pats, pack.pats);
    // My patterns lists it; its letter loads into the pattern shown.
    let mine = lib_item(|it| matches!(it, Item::LibSource(_, 2)));
    let b = views::bounds(&mine);
    assert!(click_at(&shared, &mine, b.cx(), b.cy()));
    assert_eq!(library::count(Source::User), 1);
    shared.set(PATTERN, 6.0);
    let row = views::lib_row_rect(0);
    let l = views::lib_letter(1);
    assert!(click_at(
        &shared,
        &Item::LibRow(row, 0),
        row.x + l.cx(),
        row.y + l.cy()
    ));
    assert_eq!(Some(PatData::read(&shared, 6)), pack.pats[1]);
    // The view redraws little when a row changes.
    ed.tick();
    let l = views::lib_letter(2);
    assert!(click_at(
        &shared,
        &Item::LibRow(row, 0),
        row.x + l.cx(),
        row.y + l.cy()
    ));
    let t = Instant::now();
    let dirty = ed.tick();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    eprintln!("a frame after loading: {} rects, {ms:.2} ms", dirty.len());
    assert!(ed.tick().is_empty(), "still: nothing is drawn");
    library::set_dir(None);
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------- the fat voice types

/// Clangs or strokes: 3 ms windows that rise 3 dB over the one before.
fn onsets(x: &[f32]) -> usize {
    let hop = 144;
    let lv: Vec<f32> = x.chunks(hop).map(|c| db(peak(c))).collect();
    lv.windows(2)
        .filter(|w| w[1] >= w[0] + 3.0 && w[1] > db(peak(x)) - 24.0)
        .count()
}

/// The time (s) of the loudest sample.
fn peak_at(x: &[f32]) -> f32 {
    let i = x
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);
    i as f32 / 48000.0
}

/// The 0.7 types sound like what they are named: the kicks and snares
/// are kicks and snares with more body, sub and room.
#[test]
fn fat_types_have_their_character() {
    let sr = 48000.0;
    let mut fails = Vec::new();
    let mut check = |ok: bool, what: String| {
        eprintln!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            fails.push(what);
        }
    };
    let new = [
        "Doom", "Layer", "Ensemble", "Cassa", "Kettle", "Cannon", "Floor", "Crash", "Impact",
    ];
    for v in 0..VOICES {
        for (k, name) in TYPES[v].iter().enumerate() {
            check(
                new.contains(name) == (k >= TYPES_06[v]),
                format!("{} {name} at {k}", VOICE_NAMES[v]),
            );
        }
    }
    let rel = |x: &[f32], a: f32, b: f32, f: f32| band_db(span(x, a, b), f) - db(peak(x));
    let tail = |x: &[f32], a: f32, b: f32| db(rms(span(x, a, b))) - db(peak(x));
    // Doom: a kick (its pitch, its beater), with more sub and room than Boom.
    let doom = hit(KICK, type_index(KICK, "Doom"), 50.0, 2.0);
    let boom = hit(KICK, 0, 50.0, 2.0);
    let f = pitch(span(&doom, 0.03, 0.33), sr, 34.0, 90.0);
    check((f - 56.0).abs() < 4.0, format!("Doom at {f:.0} Hz"));
    let (sd, sb) = (rel(&doom, 0.15, 0.5, 42.0), rel(&boom, 0.15, 0.5, 42.0));
    check(
        sd > sb + 2.0,
        format!("Doom sub {sd:.1} dB, Boom {sb:.1} dB"),
    );
    // The beater: a bright attack (above 2 kHz) that is gone after it.
    let top = |x: &[f32], a: f32, b: f32| {
        let (mut f1, mut f2) = (voices::Svf::default(), voices::Svf::default());
        f1.set(sr, 2000.0, 0.7);
        f2.set(sr, 2000.0, 0.7);
        let y: Vec<f32> = span(x, a, b)
            .iter()
            .map(|v| f2.tick(f1.tick(*v).2).2)
            .collect();
        db(rms(&y)) - db(peak(x))
    };
    let (bd, bb, bl) = (
        top(&doom, 0.0, 0.01),
        top(&boom, 0.0, 0.01),
        top(&doom, 0.1, 0.2),
    );
    check(
        bd > bb && bd > bl + 20.0,
        format!("Doom beater {bd:.1} dB (Boom {bb:.1} dB), after it {bl:.1} dB"),
    );
    let (rd, rb) = (tail(&doom, 0.35, 0.7), tail(&boom, 0.35, 0.7));
    check(
        rd > rb + 3.0,
        format!("Doom room {rd:.1} dB, Boom {rb:.1} dB"),
    );
    // Layer: a punch with a long sub boom under it.
    let layer = hit(KICK, type_index(KICK, "Layer"), 50.0, 2.0);
    let punch = hit(KICK, 1, 50.0, 2.0);
    let (sl, sp) = (rel(&layer, 0.1, 0.4, 46.0), rel(&punch, 0.1, 0.4, 46.0));
    check(
        sl > sp + 8.0,
        format!("Layer boom {sl:.1} dB, Punch {sp:.1} dB"),
    );
    // Doom snare: a fatter body than Natural and a hall that rings on.
    let sdoom = hit(SNARE, type_index(SNARE, "Doom"), 50.0, 2.0);
    let nat = hit(SNARE, 0, 50.0, 2.0);
    let (bd, bn) = (rel(&sdoom, 0.0, 0.06, 150.0), rel(&nat, 0.0, 0.06, 150.0));
    check(
        bd > bn + 2.0,
        format!("Doom snare body {bd:.1} dB, Natural {bn:.1} dB"),
    );
    let (hd, hn) = (tail(&sdoom, 0.4, 0.8), tail(&nat, 0.4, 0.8));
    check(
        hd > hn + 30.0,
        format!("Doom snare hall {hd:.1} dB, Natural {hn:.1} dB"),
    );
    let cen = centroid(&sdoom, sr);
    check(cen > 2000.0, format!("Doom snare centroid {cen:.0} Hz"));
    // Cannon: held open longer than Gothic, then shut; more low end.
    let can = hit(SNARE, type_index(SNARE, "Cannon"), 50.0, 1.0);
    let got = hit(SNARE, type_index(SNARE, "Gothic"), 50.0, 1.0);
    let held = tail(&can, 0.3, 0.38);
    let shut = db(peak(span(&can, 0.5, 0.7))) - db(peak(&can));
    check(
        held > -20.0 && shut < -60.0,
        format!("Cannon held {held:.1}, shut {shut:.1}"),
    );
    let (lc, lg) = (rel(&can, 0.0, 0.1, 120.0), rel(&got, 0.0, 0.1, 120.0));
    check(
        lc > lg + 3.0,
        format!("Cannon low {lc:.1} dB, Gothic {lg:.1} dB"),
    );
    let (dc, dg) = (tail(&can, 0.05, 0.25), tail(&got, 0.05, 0.25));
    check(
        dc > dg + 3.0,
        format!("Cannon dense {dc:.1} dB, Gothic {dg:.1} dB"),
    );
    // Ensemble: three drums a few ms apart.
    let ens = hit(WAR, type_index(WAR, "Ensemble"), 50.0, 2.0);
    // The mallets of the three (above the skins).
    let mut svf = voices::Svf::default();
    svf.set(sr, 1500.0, 0.7);
    let top: Vec<f32> = ens.iter().map(|x| svf.tick(*x).2).collect();
    let n = onsets(span(&top, 0.0, 0.06));
    check(n >= 2, format!("Ensemble: {n} strokes after the first"));
    let taiko = hit(WAR, 0, 50.0, 2.0);
    let (we, wt) = (tail(&ens, 0.0, 0.3), tail(&taiko, 0.0, 0.3));
    check(
        we > wt + 3.0,
        format!("Ensemble weight {we:.1} dB, Taiko {wt:.1} dB"),
    );
    // Cassa: a long, deep boom.
    let cassa = hit(WAR, type_index(WAR, "Cassa"), 50.0, 4.0);
    let d = decay40(&cassa, sr);
    check(d > 1.3, format!("Cassa decay {d:.2} s"));
    // Kettle on the War Drum and the toms: the Tune knob sets the note.
    for (v, f0) in [(WAR, 87.3), (TOM_LO, 87.3), (TOM_HI, 130.8)] {
        let k = type_index(v, "Kettle");
        let mut rig = Rig::new(sr);
        rig.vset(v, F_TYPE, k as f32);
        rig.vset(v, F_TUNE, 7.0);
        rig.vset(v, F_ROOM, 0.0);
        let x = rig.play_notes(&[(24 + v as u8, 1.0)], 1.0);
        let f = pitch(span(&x, 0.1, 0.5), sr, f0 * 1.1, f0 * 2.0);
        let want = f0 * 2f32.powf(7.0 / 12.0);
        check(
            (f / want - 1.0).abs() < 0.03,
            format!("{} Kettle +7: {f:.1} Hz, want {want:.1}", VOICE_NAMES[v]),
        );
    }
    // Floor: deeper and longer than the analog tom, with a sub.
    for v in [TOM_LO, TOM_HI] {
        let fl = hit(v, type_index(v, "Floor"), 50.0, 2.0);
        let an = hit(v, 0, 50.0, 2.0);
        let (df, da) = (decay40(&fl, sr), decay40(&an, sr));
        check(
            df > da + 0.2,
            format!("{} Floor decay {df:.2} s, Analog {da:.2} s", VOICE_NAMES[v]),
        );
    }
    // Crash: bright, long; Swell brings it in later.
    let struck = hit(GONG, type_index(GONG, "Crash"), 0.0, 5.0);
    let swell = hit(GONG, type_index(GONG, "Crash"), 100.0, 5.0);
    let cen = centroid(&struck, sr);
    check(cen > 5000.0, format!("Crash centroid {cen:.0} Hz"));
    let d = decay40(&struck, sr);
    check(d > 2.0, format!("Crash decay {d:.2} s"));
    let (ps, pw) = (peak_at(&struck), peak_at(&swell));
    check(
        pw > ps + 0.5,
        format!("Crash peak at {ps:.2} s, swelled {pw:.2} s"),
    );
    // Impact: the sub falls, the metal rings.
    let imp = hit(GONG, type_index(GONG, "Impact"), 50.0, 3.0);
    let lo = rel(&imp, 0.5, 1.2, 30.0);
    check(lo > -30.0, format!("Impact sub at 30 Hz {lo:.1} dB"));
    let early = pitch(span(&imp, 0.02, 0.12), sr, 25.0, 120.0);
    let late = pitch(span(&imp, 0.8, 1.3), sr, 20.0, 120.0);
    check(
        late < early,
        format!("Impact falls from {early:.0} to {late:.0} Hz"),
    );
    assert!(fails.is_empty(), "{fails:#?}");
}

/// The 0.7 kits: fat, built from the 0.7 types, seven or eight patterns
/// with accents, flams and ratchets, in their own categories after the
/// others.
#[test]
fn fat_kits_bring_the_new_types_and_groove() {
    assert!(FACTORY.len() >= KITS_06 + 4);
    let fat = [
        "Doom", "Layer", "Ensemble", "Cassa", "Kettle", "Cannon", "Floor", "Crash", "Impact",
    ];
    let mut cats = Vec::new();
    for text in &FACTORY[KITS_06..] {
        let p = parse_preset(&PARAMS, text, true);
        cats.push(p.category.clone());
        let kinds: Vec<&str> = (0..VOICES)
            .map(|v| TYPES[v][p.values[voice_param(v, F_TYPE)] as usize])
            .collect();
        let n = kinds.iter().filter(|k| fat.contains(k)).count();
        assert!(n >= 3, "{}: {n} fat types", p.name);
        // A kick and a snare that are fat ones.
        assert!(
            fat.contains(&kinds[KICK]) && fat.contains(&kinds[SNARE]),
            "{}",
            p.name
        );
        let set = library::kit_sets()
            .iter()
            .find(|s| s.name == p.name)
            .unwrap();
        assert!(set.count() >= 7, "{}: {} patterns", p.name, set.count());
        let (mut acc, mut rat) = (0, 0);
        for d in set.pats.iter().flatten() {
            for lane in &d.lanes {
                let l = seq::Lane(*lane);
                for s in 0..d.len() {
                    acc += l.get(s).accent as u32;
                    rat += (l.get(s).ratchet > 0) as u32;
                }
            }
        }
        assert!(
            acc >= 15 && rat >= 4,
            "{}: {acc} accents, {rat} ratchets",
            p.name
        );
        assert!(set.info.contains("BPM"), "{}", p.name);
    }
    for c in &cats {
        let earlier: Vec<String> = FACTORY[..KITS_06]
            .iter()
            .map(|t| parse_preset(&PARAMS, t, true).category)
            .collect();
        assert!(!earlier.contains(c), "{c} is an older category");
    }
}
