//! The 0.5 additions: note names, the mixer (solo, mute, level), the MIDI
//! export, the song chain, the help lines and the new views.
use super::*;
use crate::midi::What;

#[test]
fn note_names_are_complete_and_match_the_trigger_map() {
    let names = NiruBeat::note_names();
    let mut seen = std::collections::HashSet::new();
    for (k, n) in names {
        assert!(seen.insert(*k), "key {k} named twice");
        let v = note_voice(*k).unwrap_or_else(|| panic!("{k} {n} plays nothing"));
        assert_eq!(*n, format!("{k} {}", VOICE_NAMES[v]), "key {k}");
    }
    for key in 0..=127u8 {
        assert_eq!(
            note_voice(key).is_some(),
            seen.contains(&key),
            "key {key}: named and played differ"
        );
    }
    // Every voice is named on its chromatic key and its General MIDI key.
    for (v, &key) in GM_NOTE.iter().enumerate() {
        assert!(seen.contains(&(24 + v as u8)));
        assert_eq!(note_voice(key), Some(v));
    }
    assert!(names.windows(2).all(|w| w[0].0 < w[1].0), "sorted by key");
    assert_eq!(key_name(60), "C4");
    assert_eq!(key_name(36), "C2");
    assert_eq!(key_name(24), "C1");
    assert_eq!(key_name(42), "F#2");
}

#[test]
fn every_parameter_has_a_short_help_line() {
    for p in PARAMS.iter() {
        assert!(!p.help.is_empty(), "{} has no help", p.key);
        assert!(p.help.len() <= 40, "{}: {} chars", p.key, p.help.len());
        assert!(!p.help.contains('\u{2013}') && !p.help.contains('\u{2014}'));
    }
}

#[test]
fn the_appended_parameters_keep_the_old_table() {
    assert_eq!(OLD_COUNT, 145);
    assert_eq!(PARAMS.len(), 145 + 1 + VOICES);
    assert_eq!(PARAMS[voice_param(GONG, F_MUTE)].key, "gong_mute");
    assert_eq!(PARAMS[SONG].key, "song");
    assert_eq!(PARAMS[SONG].default, 0.0, "song mode is off by default");
    for v in 0..VOICES {
        assert!(PARAMS[solo_param(v)].key.ends_with("_solo"));
        assert_eq!(PARAMS[solo_param(v)].default, 0.0);
    }
    let keys: std::collections::HashSet<_> = PARAMS.iter().map(|p| p.key).collect();
    assert_eq!(keys.len(), PARAMS.len());
    // Without solo the gains are the old ones.
    let shared = new_shared::<NiruBeat>();
    let values = shared.snapshot();
    for v in 0..VOICES {
        assert_eq!(strip_targets(&values, v).0, 1.0);
    }
}

/// Peaks of (main, each extra output) for notes on `keys`.
fn render_outs(rig: &mut Rig, keys: &[u8]) -> (f32, Vec<f32>) {
    let notes: Vec<Note> = keys
        .iter()
        .map(|&key| Note {
            offset: 0,
            kind: NoteKind::On { key, velocity: 1.0 },
            channel: 0,
        })
        .collect();
    let mut main = 0.0f32;
    let mut aux = vec![0.0f32; AUX.len()];
    for k in 0..30 {
        let ns = if k == 0 { notes.clone() } else { vec![] };
        let (l, r) = rig.block(512, Transport::default(), &ns, 0);
        main = main.max(peak(&l)).max(peak(&r));
        for (b, buf) in rig.aux.iter().enumerate() {
            aux[b / 2] = aux[b / 2].max(peak(&buf[..512]));
        }
    }
    (main, aux)
}

#[test]
fn mixer_solo_mute_and_level_affect_only_their_voices() {
    // Kick on the Kick output (1), snare on Snare (2), clap on Toms (3).
    let setup = |rig: &Rig| {
        rig.vset(KICK, F_OUT, 1.0);
        rig.vset(SNARE, F_OUT, 2.0);
        rig.vset(CLAP, F_OUT, 3.0);
    };
    let keys = [24, 26, 27];
    let mut rig = Rig::new(48000.0);
    setup(&rig);
    let (_, all) = render_outs(&mut rig, &keys);
    assert!(all[0] > 0.05 && all[1] > 0.05 && all[2] > 0.05, "{all:?}");
    // Solo the snare: only the snare sounds.
    let mut rig = Rig::new(48000.0);
    setup(&rig);
    rig.set(solo_param(SNARE), 1.0);
    let (_, solo) = render_outs(&mut rig, &keys);
    assert_eq!(solo[0], 0.0);
    assert_eq!(solo[2], 0.0);
    assert!((db(solo[1]) - db(all[1])).abs() < 0.5, "{solo:?} {all:?}");
    // Two solos: both sound.
    let mut rig = Rig::new(48000.0);
    setup(&rig);
    rig.set(solo_param(SNARE), 1.0);
    rig.set(solo_param(CLAP), 1.0);
    let (_, two) = render_outs(&mut rig, &keys);
    assert_eq!(two[0], 0.0);
    assert!(two[1] > 0.05 && two[2] > 0.05);
    // Mute the kick: the others stay.
    let mut rig = Rig::new(48000.0);
    setup(&rig);
    rig.vset(KICK, F_MUTE, 1.0);
    let (_, muted) = render_outs(&mut rig, &keys);
    assert_eq!(muted[0], 0.0);
    assert!(muted[1] > 0.05 && muted[2] > 0.05);
    // Level -12 dB on the kick alone (same seeds: the kick is hit first).
    let mut rig = Rig::new(48000.0);
    setup(&rig);
    rig.vset(KICK, F_LEVEL, -12.0);
    let (_, low) = render_outs(&mut rig, &keys);
    assert!(
        (db(low[0]) - db(all[0]) + 12.0).abs() < 0.3,
        "{} {}",
        db(low[0]),
        db(all[0])
    );
    assert!((db(low[1]) - db(all[1])).abs() < 0.5);
    // On the main mix a solo silences the rest too.
    let mut rig = Rig::new(48000.0);
    rig.set(solo_param(HAT_C), 1.0);
    let (main, _) = render_outs(&mut rig, &[24, 26]);
    assert_eq!(main, 0.0);
    let (main, _) = render_outs(&mut rig, &[31]);
    assert!(main > 0.01);
}

/// Absolute editor coordinates to (display id, local x, y, rect).
fn tile_at(x: f32, y: f32) -> (u32, f32, f32, R) {
    let ids = (0..VOICES as u32)
        .map(|v| display::ROW0 + v)
        .chain([display::COLUMN]);
    for id in ids {
        let r = display::tile_rect(id).unwrap();
        if r.contains(x, y) {
            return (id, x - r.x, y - r.y, r);
        }
    }
    panic!("no tile at {x} {y}");
}

fn click(shared: &Shared, x: f32, y: f32, button: u8) -> bool {
    let (id, lx, ly, r) = tile_at(x, y);
    let down = MouseEvent::Down {
        button,
        shift: false,
        double: false,
    };
    let done = display::mouse(id, down, lx, ly, r, shared);
    display::mouse(id, MouseEvent::Up, lx, ly, r, shared);
    done
}

#[test]
fn the_mixer_edits_the_right_voices_with_the_mouse() {
    let shared = new_shared::<NiruBeat>();
    // The VIEW buttons.
    let vr = display::VIEW_R;
    let down = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    display::mouse(display::VIEW, down, vr.w * 0.5, 10.0, vr, &shared);
    assert_eq!(views::view(&shared), views::MIXER_VIEW);
    for v in [KICK, WAR, SNARE, GONG] {
        for it in views::mixer_items() {
            match *it {
                views::Item::Solo(r, u) if u == v => {
                    assert!(click(&shared, r.cx(), r.cy(), 1));
                }
                views::Item::Mute(r, u) if u == v => {
                    assert!(click(&shared, r.cx(), r.cy(), 1));
                }
                views::Item::Out(r, u) if u == v => {
                    assert!(click(&shared, r.cx(), r.cy(), 1));
                }
                _ => {}
            }
        }
        for u in 0..VOICES {
            let on = u == v || (u < v && [KICK, WAR, SNARE, GONG].contains(&u));
            assert_eq!(shared.get(solo_param(u)) >= 0.5, on, "solo {u} after {v}");
            assert_eq!(shared.get(voice_param(u, F_MUTE)) >= 0.5, on, "mute {u}");
            assert_eq!(
                shared.get(voice_param(u, F_OUT)) as usize,
                on as usize,
                "out {u}"
            );
        }
    }
    // A fader drag moves that voice's level only.
    let fr = views::fader_rect(TOM_HI);
    let (id, lx, ly, r) = tile_at(fr.cx(), fr.y + 20.0);
    display::mouse(id, down, lx, ly, r, &shared);
    display::mouse(id, MouseEvent::Drag, lx, ly + 30.0, r, &shared);
    display::mouse(id, MouseEvent::Up, lx, ly + 30.0, r, &shared);
    assert!(shared.get(voice_param(TOM_HI, F_LEVEL)) < -10.0);
    for u in (0..VOICES).filter(|&u| u != TOM_HI) {
        assert_eq!(shared.get(voice_param(u, F_LEVEL)), 0.0);
    }
    // The pan knob of the chain, and the main output fader.
    for it in views::mixer_items() {
        if let views::Item::Knob { x, y, param, .. } = *it {
            if param == voice_param(CHAIN, F_PAN) {
                let (id, lx, ly, r) = tile_at(x, y);
                display::mouse(id, down, lx, ly, r, &shared);
                display::mouse(id, MouseEvent::Drag, lx, ly - 40.0, r, &shared);
                display::mouse(id, MouseEvent::Up, lx, ly - 40.0, r, &shared);
            }
        }
    }
    assert!(shared.get(voice_param(CHAIN, F_PAN)) > 20.0);
    assert_eq!(shared.get(voice_param(METAL, F_PAN)), 0.0);
    let fr = views::fader_rect(VOICES);
    let (id, lx, ly, r) = tile_at(fr.cx(), fr.y + 40.0);
    display::mouse(
        id,
        MouseEvent::Wheel {
            dy: 1.0,
            shift: false,
        },
        lx,
        ly,
        r,
        &shared,
    );
    assert!(shared.get(OUTPUT) > 0.0);
    // Back to the grid: a click edits steps again.
    display::mouse(display::VIEW, down, 5.0, 10.0, vr, &shared);
    assert_eq!(views::view(&shared), views::GRID_VIEW);
    let g = display::GRID_R;
    assert!(click(&shared, g.x + 3.0, g.y + 3.0, 1));
    assert!(seq::step(&shared, 0, KICK, 0).on);
}

// ------------------------------------------------------------------ MIDI

/// A parsed note on: (tick, key, velocity).
type On = (u32, u8, u8);

struct Smf {
    format: u16,
    tracks: u16,
    division: u16,
    ons: Vec<On>,
    offs: Vec<(u32, u8)>,
    tempo: u32,
    markers: Vec<(u32, String)>,
    end: u32,
}

fn parse_smf(b: &[u8]) -> Smf {
    assert_eq!(&b[0..4], b"MThd");
    assert_eq!(u32::from_be_bytes(b[4..8].try_into().unwrap()), 6);
    let be16 = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]);
    let mut s = Smf {
        format: be16(8),
        tracks: be16(10),
        division: be16(12),
        ons: vec![],
        offs: vec![],
        tempo: 0,
        markers: vec![],
        end: 0,
    };
    assert_eq!(&b[14..18], b"MTrk");
    let len = u32::from_be_bytes(b[18..22].try_into().unwrap()) as usize;
    assert_eq!(22 + len, b.len(), "one track, nothing after it");
    let t = &b[22..];
    let mut i = 0;
    let mut now = 0u32;
    let vlq = |i: &mut usize| {
        let mut v = 0u32;
        loop {
            let c = t[*i];
            *i += 1;
            v = (v << 7) | (c & 0x7f) as u32;
            if c & 0x80 == 0 {
                return v;
            }
        }
    };
    let mut ended = false;
    while i < t.len() {
        assert!(!ended, "events after the end of the track");
        now += vlq(&mut i);
        let st = t[i];
        i += 1;
        match st {
            0xff => {
                let kind = t[i];
                i += 1;
                let n = vlq(&mut i) as usize;
                let data = &t[i..i + n];
                i += n;
                match kind {
                    0x51 => s.tempo = u32::from_be_bytes([0, data[0], data[1], data[2]]),
                    0x06 => s
                        .markers
                        .push((now, String::from_utf8(data.to_vec()).unwrap())),
                    0x2f => {
                        ended = true;
                        s.end = now;
                    }
                    _ => {}
                }
            }
            0x99 => {
                s.ons.push((now, t[i], t[i + 1]));
                assert!(t[i + 1] > 0);
                i += 2;
            }
            0x89 => {
                s.offs.push((now, t[i]));
                i += 2;
            }
            x => panic!("unexpected status {x:02x}"),
        }
    }
    assert!(ended, "no end of track");
    s
}

fn step_on(shared: &Shared, p: usize, v: usize, s: usize, st: Step) {
    seq::set_step(shared, p, v, s, Step { on: true, ..st });
}

#[test]
fn midi_export_writes_the_notes_timing_and_velocities() {
    let shared = new_shared::<NiruBeat>();
    // Pattern B: kick on the beats, an accented snare on 2, a closed hat
    // on the second sixteenth (swung), a two-hit ratchet on the hat at 7.
    for s in [0, 4, 8, 12] {
        step_on(&shared, 1, KICK, s, Step::default());
    }
    step_on(
        &shared,
        1,
        SNARE,
        4,
        Step {
            accent: true,
            ..Default::default()
        },
    );
    step_on(&shared, 1, HAT_C, 1, Step::default());
    step_on(
        &shared,
        1,
        HAT_C,
        6,
        Step {
            ratchet: 2,
            ..Default::default()
        },
    );
    shared.set(PATTERN, 1.0);
    shared.set(SWING, 50.0);
    shared.scope[SC_TEMPO].set(100.0);
    let dir = tmp("midi");
    let path = views::export_into(&dir, &shared, What::Pattern(1)).expect("written");
    assert_eq!(
        path.file_name().unwrap().to_string_lossy(),
        "nirubeat-init-pattern-b-100bpm.mid"
    );
    let f = parse_smf(&std::fs::read(&path).unwrap());
    assert_eq!((f.format, f.tracks, f.division), (0, 1, 960));
    assert_eq!(f.tempo, 600_000, "100 BPM");
    assert_eq!(f.markers, vec![(0, "Pattern B".to_string())]);
    // A sixteenth is 240 ticks; swing 50 % moves odd steps by 60.
    let mut want: Vec<On> = vec![
        (0, 36, 104),
        (960, 36, 104),
        (1920, 36, 104),
        (2880, 36, 104),
        (960, 38, 127),
        (300, 42, 104),
        (1440, 42, 104),
        (1560, 42, 83),
    ];
    want.sort();
    let mut got = f.ons.clone();
    got.sort();
    assert_eq!(got, want);
    // Every note ends, after it starts, before the key comes again.
    for &(t, k, _) in &f.ons {
        let off = f
            .offs
            .iter()
            .find(|o| o.1 == k && o.0 > t)
            .expect("a note off");
        let next = f
            .ons
            .iter()
            .filter(|o| o.1 == k && o.0 > t)
            .map(|o| o.0)
            .min();
        assert!(next.is_none_or(|n| off.0 <= n), "{t} {k}");
    }
    assert!(f.end >= 3840, "the file lasts the whole bar: {}", f.end);
    // A second export does not overwrite the first.
    let again = views::export_into(&dir, &shared, What::Pattern(1)).unwrap();
    assert_ne!(again, path);
    assert!(again.to_string_lossy().ends_with("-2.mid"));
    // All patterns: B is the only one with steps; an empty song says so.
    let all = views::export_into(&dir, &shared, What::All).unwrap();
    let f = parse_smf(&std::fs::read(&all).unwrap());
    assert_eq!(f.ons.len(), 8);
    assert!(views::export_into(&dir, &shared, What::Song).is_none());
    assert!(shared.status.lock().unwrap().contains("empty"));
    // The song: B C B, C empty and eight steps long.
    seq::set_header(&shared, 2, 8, 0);
    seq::set_song_text(&shared, "BCB");
    let song = views::export_into(&dir, &shared, What::Song).unwrap();
    let f = parse_smf(&std::fs::read(&song).unwrap());
    assert_eq!(f.ons.len(), 16);
    let second_b = 3840 + 1920;
    assert!(f.ons.contains(&(second_b + 960, 38, 127)));
    assert_eq!(
        f.markers,
        vec![
            (0, "1 B".to_string()),
            (3840, "2 C".to_string()),
            (second_b, "3 B".to_string())
        ]
    );
    // What it plays is what the file says: the same hits on the same ticks.
    let mut rig = Rig::new(48000.0);
    rig.shared.set_data_hex(&shared.data_hex());
    rig.set(PATTERN, 1.0);
    rig.set(SWING, 50.0);
    rig.play_host(100.0, 0.0, 2.3, 512);
    // 100 BPM at 48 kHz: 28800 samples a beat, 30 per tick.
    let mut played: Vec<(u64, u8)> = rig
        .p
        .trace
        .iter()
        .map(|&(s, v)| (s, GM_NOTE[v as usize]))
        .collect();
    played.sort();
    let mut file: Vec<(u64, u8)> = want.iter().map(|&(t, k, _)| (t as u64 * 30, k)).collect();
    file.sort();
    assert_eq!(played, file);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn midi_export_names_and_folders() {
    assert_eq!(
        midi::file_name("Smoke Room Noir", What::All, 82.4),
        "nirubeat-smoke-room-noir-patterns-82bpm.mid"
    );
    assert_eq!(
        midi::file_name("", What::Song, 120.0),
        "nirubeat-song-120bpm.mid"
    );
    assert_eq!(
        midi::file_name("Gothic 1983", What::Pattern(7), 128.0),
        "nirubeat-gothic-1983-pattern-h-128bpm.mid"
    );
}

// ------------------------------------------------------------------ song

#[test]
fn the_song_chain_plays_the_right_patterns_at_the_right_bars() {
    let sr = 48000.0;
    let setup = |rig: &Rig| {
        // A: kick on 1; B: snare on 1; C: a half bar with the hat on 1.
        lane_on(&rig.shared, 0, KICK, &[0]);
        lane_on(&rig.shared, 1, SNARE, &[0]);
        lane_on(&rig.shared, 2, HAT_C, &[0]);
        seq::set_header(&rig.shared, 2, 8, 0);
        seq::set_song_text(&rig.shared, "AABC");
    };
    // 120 BPM: 24000 samples a beat. The chain is 4 + 4 + 4 + 2 beats.
    let beat = 24000u64;
    // Off by default: the chain is there but pattern A loops.
    let mut rig = Rig::new(sr);
    setup(&rig);
    assert_eq!(seq::song_text(&rig.shared), "AABC");
    rig.play_host(120.0, 0.0, 8.0, 512);
    assert_eq!(hits_of(&rig, KICK), vec![0, 4 * beat, 8 * beat, 12 * beat]);
    assert!(hits_of(&rig, SNARE).is_empty());
    // On: A A B C, then again from the top.
    let mut rig = Rig::new(sr);
    setup(&rig);
    rig.set(SONG, 1.0);
    rig.play_host(120.0, 0.0, 10.0, 441);
    assert_eq!(hits_of(&rig, KICK), vec![0, 4 * beat, 14 * beat, 18 * beat]);
    assert_eq!(hits_of(&rig, SNARE), vec![8 * beat]);
    assert_eq!(hits_of(&rig, HAT_C), vec![12 * beat]);
    // Starting in the middle (beat 9, inside B) follows the host position.
    let mut rig = Rig::new(sr);
    setup(&rig);
    rig.set(SONG, 1.0);
    rig.play_host(120.0, 9.0, 3.0, 512);
    assert_eq!(hits_of(&rig, HAT_C), vec![3 * beat]);
    assert_eq!(hits_of(&rig, KICK), vec![5 * beat]);
    assert_eq!(rig.shared.scope[SC_SONG_POS].get(), 0.0, "back at slot 1");
    // A host loop over the third bar plays B every time.
    let mut rig = Rig::new(sr);
    setup(&rig);
    rig.set(SONG, 1.0);
    for _ in 0..3 {
        rig.play_host(120.0, 8.0, 2.0, 512);
    }
    assert_eq!(hits_of(&rig, SNARE), vec![0, 4 * beat, 8 * beat]);
    assert!(hits_of(&rig, KICK).is_empty());
    // Swing and ratchets at an entry's end still land, in the right entry.
    let mut rig = Rig::new(sr);
    setup(&rig);
    rig.set(SONG, 1.0);
    rig.set(SWING, 100.0);
    seq::set_step(
        &rig.shared,
        1,
        SNARE,
        15,
        Step {
            on: true,
            ratchet: 3,
            ..Default::default()
        },
    );
    rig.play_host(120.0, 0.0, 7.5, 333);
    let six = beat / 4;
    let last = 8 * beat + 15 * six + six / 2;
    assert_eq!(
        hits_of(&rig, SNARE),
        vec![8 * beat, last, last + six / 3, last + 2 * six / 3]
    );
    // An empty chain with song mode on plays the Pattern buttons.
    let mut rig = Rig::new(sr);
    setup(&rig);
    seq::set_song_len(&rig.shared, 0);
    rig.set(SONG, 1.0);
    rig.set(PATTERN, 1.0);
    rig.play_host(120.0, 0.0, 2.5, 512);
    assert_eq!(hits_of(&rig, SNARE), vec![0, 4 * beat]);
}

#[test]
fn the_song_view_edits_the_chain() {
    let shared = new_shared::<NiruBeat>();
    views::set_view(&shared, views::SONG_VIEW);
    let slot = |i: usize| views::slot_rect(i);
    // The empty first slot adds the current pattern.
    shared.set(PATTERN, 2.0);
    let r = slot(0);
    click(&shared, r.cx(), r.cy(), 1);
    click(&shared, slot(1).cx(), slot(1).cy(), 1);
    assert_eq!(seq::song_text(&shared), "CC");
    // Click steps a slot's pattern, right click goes back.
    click(&shared, slot(1).cx(), slot(1).cy(), 1);
    click(&shared, slot(1).cx(), slot(1).cy(), 1);
    click(&shared, slot(0).cx(), slot(0).cy(), 3);
    assert_eq!(seq::song_text(&shared), "BE");
    // The second row of slots.
    for _ in 0..16 {
        let i = seq::song_len(&shared);
        click(&shared, slot(i).cx(), slot(i).cy(), 1);
    }
    assert_eq!(seq::song_len(&shared), 18);
    let r = slot(17);
    assert!(r.y > display::row_rect(1).bottom());
    // SONG MODE.
    for it in views::song_items() {
        if let views::Item::SongMode(r) = *it {
            click(&shared, r.cx(), r.cy(), 1);
        }
    }
    assert_eq!(shared.get(SONG), 1.0);
    // The chain is saved with the project.
    let text = save_state::<NiruBeat>(&shared);
    let other = new_shared::<NiruBeat>();
    assert!(load_state::<NiruBeat>(&other, &text));
    assert_eq!(seq::song_text(&other), seq::song_text(&shared));
    assert_eq!(other.get(SONG), 1.0);
    // A project of 0.4 (no chain words, no song key) loads with song off.
    let old = new_shared::<NiruBeat>();
    let short: String = text
        .lines()
        .filter(|l| !l.starts_with("song "))
        .map(|l| {
            if let Some(d) = l.strip_prefix("data = \"") {
                format!("data = \"{}\"", &d[..seq::PATTERN_END * 8])
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(load_state::<NiruBeat>(&old, &short));
    assert_eq!(old.get(SONG), 0.0);
    assert_eq!(seq::song_len(&old), 0);
}

// ---------------------------------------------------------------- editor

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

#[test]
fn the_views_draw_cheaply_while_playing() {
    let shared = new_shared::<NiruBeat>();
    let p = parse_preset(&PARAMS, FACTORY[1], true);
    shared.apply(&p.values, &p.name, false);
    shared.set_data_hex(p.data.as_deref().unwrap_or(""));
    seq::set_song_text(&shared, "AABACAAD");
    let mut ed = editor(&shared);
    for view in [views::MIXER_VIEW, views::SONG_VIEW] {
        views::set_view(&shared, view);
        ed.tick();
        let frames = 64;
        let mut times = Vec::new();
        for k in 0..frames {
            // Every meter moves every frame.
            for v in 0..=VOICES {
                let lvl = 0.5 + 0.45 * ((k + v) as f32 * 0.9).sin();
                shared.scope[SC_METER + v].set(lvl);
            }
            shared.scope[SC_STEP].set((k % 16) as f32);
            shared.scope[SC_SONG_POS].set((k / 8 % 8) as f32);
            let t = Instant::now();
            ed.tick();
            times.push(t.elapsed());
        }
        // The median frame (other work on the machine only adds time).
        times.sort();
        let ms = times[frames / 2].as_secs_f64() * 1000.0;
        eprintln!("view {view}: a playing frame {ms:.2} ms");
        if !cfg!(debug_assertions) {
            assert!(ms < 1.0, "view {view}: {ms}");
        }
        // Still: nothing is drawn.
        ed.tick();
        assert!(
            ed.tick().is_empty(),
            "view {view} redraws when nothing moves"
        );
    }
    // A meter that moves redraws only the rows where its top moves.
    views::set_view(&shared, views::MIXER_VIEW);
    for v in 0..=VOICES {
        shared.scope[SC_METER + v].set(0.0);
    }
    ed.tick();
    shared.scope[SC_METER + SNARE].set(niruaudio::dsp::db_to_gain(-6.0));
    let dirty = ed.tick();
    assert!(!dirty.is_empty() && dirty.len() <= 4, "{}", dirty.len());
}

#[test]
fn a_new_instance_plays_inits_beat_with_the_snare() {
    let shared = new_shared::<NiruBeat>();
    let _p = NiruBeat::new(48000.0, 512, shared.clone());
    let init = parse_preset(&PARAMS, FACTORY[0], true)
        .data
        .expect("Init has a beat");
    assert_eq!(shared.data_hex(), init);
    let mut rig = Rig::new(48000.0);
    rig.shared.set_data_hex(&init);
    rig.play_host(120.0, 0.0, 4.0, 512);
    assert!(!hits_of(&rig, KICK).is_empty());
    assert!(!hits_of(&rig, SNARE).is_empty());
}
