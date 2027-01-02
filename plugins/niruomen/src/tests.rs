use crate::engine::Engine;
use crate::gen::{self, Cfg, Held, Scratch, REST, TIED};
use crate::params::*;
use crate::*;
use niruaudio::music::Scale;
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::preset::parse_preset;

const SR: f32 = 48000.0;

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn engine() -> Engine {
    Engine::new(SR, niruaudio::plugin::new_shared::<NiruOmen>())
}

fn tr(playing: bool, beats: f64) -> Transport {
    Transport {
        offline: true,
        playing,
        tempo: 120.0,
        beats: Some(beats),
        tsig: Some((4, 4)),
        bar_start: None,
    }
}

/// (sample time, channel, key, on) for every note over `bars` bars from
/// `from_bar`, in blocks of `block`.
fn play(
    e: &mut Engine,
    v: &[f32],
    from_bar: f64,
    bars: f64,
    block: usize,
) -> Vec<(u64, u8, u8, bool)> {
    let per_beat = SR as f64 / 2.0;
    let start = (from_bar * 4.0 * per_beat) as u64;
    let total = (bars * 4.0 * per_beat) as u64;
    let mut out = Vec::new();
    let mut at = 0u64;
    while at < total {
        let n = (block as u64).min(total - at) as usize;
        let t = start + at;
        e.process(v, &tr(true, t as f64 / per_beat), &[], n);
        for nt in &e.out {
            let (key, on) = match nt.kind {
                NoteKind::On { key, .. } => (key, true),
                NoteKind::Off { key, .. } => (key, false),
                _ => continue,
            };
            out.push((t + nt.offset as u64, nt.channel, key, on));
        }
        at += n as u64;
    }
    out
}

fn ons(ev: &[(u64, u8, u8, bool)]) -> Vec<(u64, u8, u8)> {
    ev.iter().filter(|e| e.3).map(|e| (e.0, e.1, e.2)).collect()
}

#[test]
fn it_plays_on_four_channels_in_the_key() {
    let mut v = defaults();
    v[lane(PEDAL, L_ON)] = 1.0;
    let mut e = engine();
    let ev = play(&mut e, &v, 0.0, 64.0, 512);
    let on = ons(&ev);
    let scale = Scale::new(9, 0);
    for ch in 0..4u8 {
        let n = on.iter().filter(|o| o.1 == ch).count();
        assert!(n > 4, "channel {ch}: {n} notes");
    }
    for o in &on {
        assert!(scale.contains(o.2 as i32), "{} is not in A aeolian", o.2);
    }
    // Slow: a few notes a bar, not a stream.
    assert!(on.len() < 64 * 12, "{} notes", on.len());
}

#[test]
fn the_same_seed_plays_the_same_music_whatever_the_block() {
    let v = defaults();
    let a = play(&mut engine(), &v, 0.0, 32.0, 64);
    let b = play(&mut engine(), &v, 0.0, 32.0, 1000);
    assert_eq!(ons(&a), ons(&b));
    let mut w = v.clone();
    w[SEED] = 7.0;
    let c = play(&mut engine(), &w, 0.0, 32.0, 512);
    assert_ne!(ons(&a), ons(&c));
}

#[test]
fn a_locate_lands_in_the_same_music() {
    let v = defaults();
    let whole = ons(&play(&mut engine(), &v, 0.0, 40.0, 512));
    let part = ons(&play(&mut engine(), &v, 24.0, 16.0, 512));
    let from = (24.0 * 4.0 * SR as f64 / 2.0) as u64 + 2;
    let tail: Vec<_> = whole.into_iter().filter(|o| o.0 >= from).collect();
    let part: Vec<_> = part.into_iter().filter(|o| o.0 >= from).collect();
    assert_eq!(tail, part);
}

#[test]
fn lock_repeats_every_cycle() {
    let mut v = defaults();
    v[LOCK] = 1.0;
    v[CYCLE] = 0.0; // 4 bars
    v[HUMANIZE] = 0.0;
    let on = ons(&play(&mut engine(), &v, 0.0, 16.0, 512));
    let cyc = (4.0 * 4.0 * SR as f64 / 2.0) as u64;
    let first: Vec<_> = on
        .iter()
        .filter(|o| o.0 < cyc)
        .map(|o| (o.0, o.1, o.2))
        .collect();
    let third: Vec<_> = on
        .iter()
        .filter(|o| o.0 >= 2 * cyc && o.0 < 3 * cyc)
        .map(|o| (o.0 - 2 * cyc, o.1, o.2))
        .collect();
    assert!(!first.is_empty());
    // The same notes (to a sample of rounding).
    let norm = |v: &[(u64, u8, u8)]| {
        let mut v: Vec<_> = v.iter().map(|o| ((o.0 + 2) / 4, o.1, o.2)).collect();
        v.sort();
        v
    };
    assert_eq!(norm(&first), norm(&third));
}

/// Every note that starts ends, on the same channel, and none twice.
fn check_pairs(ev: &[(u64, u8, u8, bool)]) {
    let mut on = [[false; 128]; 16];
    for e in ev {
        let s = &mut on[e.1 as usize][e.2 as usize];
        if e.3 {
            *s = true;
        } else {
            assert!(*s, "off without on: {e:?}");
            *s = false;
        }
    }
    for (ch, keys) in on.iter().enumerate() {
        for (k, s) in keys.iter().enumerate() {
            assert!(!s, "channel {ch} key {k} is left hanging");
        }
    }
}

#[test]
fn nothing_hangs_when_the_transport_stops_or_settings_move() {
    let mut v = defaults();
    v[lane(PEDAL, L_ON)] = 1.0;
    v[lane(CHORDS, L_LENGTH)] = 200.0;
    let mut e = engine();
    let mut ev = play(&mut e, &v, 0.0, 7.3, 333);
    // The key moves: what sounds ends at once.
    v[ROOT] = 2.0;
    ev.extend(play(&mut e, &v, 7.3, 5.1, 333));
    assert!(e.sounding() || !ev.is_empty());
    v[lane(MELODY, L_CHANNEL)] = 5.0;
    ev.extend(play(&mut e, &v, 12.4, 3.0, 333));
    // A jump back.
    ev.extend(play(&mut e, &v, 2.0, 3.3, 333));
    // Stop.
    e.process(&v, &tr(false, 0.0), &[], 512);
    for nt in &e.out {
        if let NoteKind::Off { key, .. } = nt.kind {
            ev.push((u64::MAX, nt.channel, key, false));
        }
    }
    assert!(!e.sounding());
    // Times are not ordered across the jump: check pairs in emit order.
    check_pairs(&ev);
}

#[test]
fn run_off_and_hold() {
    let mut v = defaults();
    v[lane(CHORDS, L_LENGTH)] = 200.0;
    let mut e = engine();
    let mut ev = play(&mut e, &v, 0.0, 6.0, 512);
    // Hold: nothing new starts and nothing ends.
    v[HOLD] = 1.0;
    let held = play(&mut e, &v, 6.0, 8.0, 512);
    assert!(held.is_empty(), "{held:?}");
    v[HOLD] = 0.0;
    ev.extend(play(&mut e, &v, 14.0, 4.0, 512));
    v[RUN] = 0.0;
    ev.extend(play(&mut e, &v, 18.0, 1.0, 512));
    assert!(!e.sounding());
    check_pairs(&ev);
}

#[test]
fn the_free_clock_runs_without_the_transport() {
    let mut v = defaults();
    v[CLOCK] = CLK_FREE as f32;
    v[TEMPO] = 15.0; // 120
    let mut e = engine();
    let mut n = 0;
    for _ in 0..(20 * SR as usize / 512) {
        e.process(&v, &tr(false, 0.0), &[], 512);
        n += e
            .out
            .iter()
            .filter(|x| matches!(x.kind, NoteKind::On { .. }))
            .count();
    }
    assert!(n > 5, "{n}");
}

#[test]
fn thru_and_follow() {
    let mut v = defaults();
    v[FOLLOW] = FOL_CHORD as f32;
    v[lane(MELODY, L_ON)] = 0.0;
    v[lane(BASS, L_ON)] = 0.0;
    let mut e = engine();
    // Hold C, E flat and G.
    let held: Vec<Note> = [60u8, 63, 67]
        .iter()
        .map(|k| Note {
            offset: 0,
            channel: 0,
            kind: NoteKind::On {
                key: *k,
                velocity: 0.8,
            },
        })
        .collect();
    e.process(&v, &tr(true, 0.0), &held, 64);
    // Thru: the input comes out first.
    assert_eq!(e.out.iter().filter(|n| n.channel == 0).count(), 3);
    let ev = play(&mut e, &v, 0.0 + 64.0 / SR as f64 / 2.0 / 4.0, 16.0, 512);
    let chord: Vec<u8> = ons(&ev)
        .iter()
        .filter(|o| o.1 == 1)
        .map(|o| o.2 % 12)
        .collect();
    assert!(!chord.is_empty());
    for pc in chord {
        assert!([0, 3, 7].contains(&pc), "{pc}");
    }
}

#[test]
fn chords_move_by_small_steps() {
    let prev = [57, 60, 64];
    // To D minor (D F A): the nearest voicing.
    let next = gen::lead_for_test(&prev, &[2, 5, 9], 57);
    let moved: i32 = prev.iter().zip(&next).map(|(a, b)| (a - b).abs()).sum();
    assert!(moved <= 6, "{next:?}");
    // The chord lane over a cycle never jumps far.
    let v = defaults();
    let cfg = Cfg::new(&v, 4.0, None, Held::default());
    let mut sc = Scratch::default();
    let mut last: Option<Vec<u8>> = None;
    for k in 0..32 {
        if let Some(h) = gen::step(&cfg, CHORDS, k as f64 * cfg.lanes[CHORDS].step, &mut sc) {
            let keys: Vec<u8> = h.keys[..h.n].to_vec();
            if let Some(p) = &last {
                let lo = |x: &[u8]| *x.iter().min().unwrap() as i32;
                assert!((lo(p) - lo(&keys)).abs() <= 12, "{p:?} -> {keys:?}");
            }
            last = Some(keys);
        }
    }
}

#[test]
fn phrases_return_with_memory() {
    let mut v = defaults();
    v[MEMORY] = 100.0;
    v[VARY] = 0.0;
    let cfg = Cfg::new(&v, 4.0, None, Held::default());
    let a = gen::phrase_for_test(&cfg, 0, 0);
    let b = gen::phrase_for_test(&cfg, 0, 1);
    assert_eq!(a, b);
    v[MEMORY] = 0.0;
    let cfg = Cfg::new(&v, 4.0, None, Held::default());
    let a = gen::phrase_for_test(&cfg, 0, 0);
    let b = gen::phrase_for_test(&cfg, 0, 1);
    assert_ne!(a, b);
    assert!(a.iter().any(|e| *e != REST && *e != TIED));
}

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l == "[params]" {
                in_params = true;
                continue;
            }
            if in_params && !l.is_empty() && !l.starts_with('#') {
                let (k, v) = l.split_once('=').unwrap();
                let i = niruaudio::param::find(&PARAMS, k.trim())
                    .unwrap_or_else(|| panic!("{}: {k}", p.name));
                let v = v.trim().trim_matches('"');
                assert!(PARAMS[i].parse(v).is_some(), "{}: {k} = {v}", p.name);
            }
        }
        // Every preset makes music in 16 bars.
        let mut e = engine();
        let mut vals = p.values.clone();
        vals[CLOCK] = CLK_HOST as f32;
        let ev = play(&mut e, &vals, 0.0, 16.0, 512);
        assert!(ons(&ev).len() >= 4, "{} is silent", p.name);
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
}

#[test]
fn the_editor_uses_every_parameter() {
    let spec = editor_spec();
    let mut used = vec![false; PARAMS.len()];
    for w in &spec.widgets {
        if let Widget::Knob { param, .. }
        | Widget::Switch { param, .. }
        | Widget::Toggle { param, .. } = w
        {
            used[*param] = true;
        }
    }
    let missing: Vec<&str> = used
        .iter()
        .enumerate()
        .filter(|(_, u)| !**u)
        .map(|(i, _)| PARAMS[i].key)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn keys_are_unique() {
    let mut keys = std::collections::HashSet::new();
    for p in PARAMS.iter() {
        assert!(keys.insert(p.key), "{}", p.key);
        assert!(p.short.len() <= 8, "{}", p.short);
    }
}

#[test]
fn no_step_is_played_twice() {
    let v = defaults();
    for block in [64, 333, 512, 1000] {
        let on = ons(&play(&mut engine(), &v, 0.0, 32.0, block));
        let mut seen = std::collections::HashSet::new();
        for o in &on {
            assert!(
                seen.insert((o.0 / 64, o.1, o.2)),
                "block {block}: {o:?} twice"
            );
        }
    }
}

// ---------------------------------------------------------------- 1.21 DUNGEON

/// A fingerprint of everything a setting plays over 32 bars (ons and
/// offs, time, channel, key).
fn fingerprint(v: &[f32]) -> u64 {
    let ev = play(&mut engine(), v, 0.0, 32.0, 512);
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for e in &ev {
        for x in [e.0, e.1 as u64, e.2 as u64, e.3 as u64] {
            h = (h ^ x).wrapping_mul(0x100_0000_01b3);
        }
    }
    h ^ ev.len() as u64
}

fn preset(name: &str) -> Vec<f32> {
    let text = FACTORY
        .iter()
        .find(|t| parse_preset(&PARAMS, t, true).name == name)
        .unwrap_or_else(|| panic!("{name}"));
    let mut v = parse_preset(&PARAMS, text, true).values;
    v[CLOCK] = CLK_HOST as f32;
    v
}

#[test]
fn omen_plays_exactly_what_it_played_before_dungeon() {
    // Taken from 0.70.0 (NIRUDAW 1.20), before the DUNGEON mode.
    let want: [(&str, u64); 17] = [
        ("Init", 0x696863f6c442d826),
        ("Vigil in Aeolian", 0xf91aa14a07a2f0e4),
        ("Procession of the Hooded", 0x4abbc233f68d40c0),
        ("Locrian Catacomb", 0x5ef059cdebea5bac),
        ("Hungarian Requiem", 0xeb95b3af2f58291d),
        ("Whole-Tone Fog", 0x8321f6d7d1712b40),
        ("Rain on the Detective", 0x249a84214a9313d),
        ("Smoke and Minor Sixths", 0x9db4d14a2ea977a5),
        ("Foundry Bells", 0x7f96814dc5019811),
        ("Rite of the Iron Choir", 0x6a0f3280b2308eb1),
        ("Sermon in a Dead Tongue", 0x845038614c993734),
        ("Pedal and Ash", 0x9e74d3c63376656c),
        ("The Same Dream Again", 0xe92431c59d2b832b),
        ("Follow My Hand", 0xec91a119bf9a59fe),
        ("Free-Time Ritual", 0xd3fb596b153136b3),
        ("Bass and Bones", 0xeb3adbc36a90743b),
        ("(pedal)", 0xb087412a45065d9b),
    ];
    assert_eq!(fingerprint(&defaults()), want[0].1);
    for (name, fp) in &want[..16] {
        assert_eq!(fingerprint(&preset(name)), *fp, "{name}");
    }
    let mut v = defaults();
    v[lane(PEDAL, L_ON)] = 1.0;
    assert_eq!(fingerprint(&v), want[16].1);
    // A state saved before 1.21 (57 values) is OMEN with the new lanes off.
    let old: Vec<f32> = defaults()[..57].to_vec();
    let cfg = Cfg::new(&old, 4.0, None, Held::default());
    assert!(!cfg.dungeon);
    assert!(!cfg.lanes[FANFARE].on && !cfg.lanes[DOUBLE].on && !cfg.lanes[DRUMS].on);
    // The dungeon lanes' settings do nothing in OMEN.
    let mut v = defaults();
    v[FAN_FIG] = 1.0;
    v[DRM_FIG] = 2.0;
    v[DBL_INT] = 3.0;
    assert_eq!(fingerprint(&v), want[0].1);
}

#[test]
fn dungeon_plays_seven_lanes_on_the_nirudds_layout() {
    let v = preset("Torchlit Procession");
    let mut e = engine();
    let mut ev = play(&mut e, &v, 0.0, 64.0, 512);
    let on = ons(&ev);
    let scale = Scale::new(2, 0); // D aeolian
    let per = |ch: u8| on.iter().filter(|o| o.1 == ch).count();
    // Melody 1, chords 2, bass 3, pedal 4, fanfare 5, double 6, drums 10.
    for ch in [0u8, 1, 2, 3, 4, 5, 9] {
        assert!(per(ch) > 2, "channel {}: {} notes", ch + 1, per(ch));
    }
    for o in on.iter().filter(|o| o.1 != 9) {
        assert!(scale.contains(o.2 as i32), "ch {} key {}", o.1 + 1, o.2);
    }
    use crate::params::drum_keys as dk;
    let kit = [
        dk::WAR_LOW,
        dk::WAR,
        dk::SNARE,
        dk::TIMP_LOW,
        dk::TIMP_HIGH,
        dk::CRASH,
        dk::GONG,
    ];
    for o in on.iter().filter(|o| o.1 == 9) {
        assert!(kit.contains(&o.2), "drum key {}", o.2);
    }
    // The double is the melody an octave below, note for note.
    let mel: Vec<u8> = on.iter().filter(|o| o.1 == 0).map(|o| o.2).collect();
    let dbl: Vec<u8> = on.iter().filter(|o| o.1 == 5).map(|o| o.2 + 12).collect();
    assert_eq!(mel, dbl);
    // Slow and dark: a procession, not a stream.
    assert!(per(9) < 64 * 6, "{} drum hits", per(9));
    e.process(&v, &tr(false, 0.0), &[], 512);
    for nt in &e.out {
        if let NoteKind::Off { key, .. } = nt.kind {
            ev.push((u64::MAX, nt.channel, key, false));
        }
    }
    check_pairs(&ev);
}

#[test]
fn dungeon_harmony_walks_modal_progressions_in_parallel_fifths() {
    let mut v = defaults();
    v[MODE] = MODE_DUNGEON as f32;
    v[VOICING] = VOI_OPEN as f32;
    v[MEMORY] = 0.0;
    v[lane(CHORDS, L_RATE)] = 3.0; // a bar
    v[lane(CHORDS, L_REST)] = 0.0;
    let cfg = Cfg::new(&v, 4.0, None, Held::default());
    assert!(cfg.dungeon);
    let mut sc = Scratch::default();
    // Every group of four chords is one of the progressions (from the
    // tonic), in A aeolian.
    let mut roots = Vec::new();
    for k in 0..16 {
        let (r, _) = sc.chord_at(&cfg, k as f64 * 4.0);
        roots.push(r);
    }
    for g in roots.chunks(4) {
        assert_eq!(g[0], 0, "{roots:?}");
        assert!(g.iter().all(|d| (0..7).contains(d)), "{roots:?}");
    }
    assert!(roots.iter().any(|r| *r != 0), "it moves: {roots:?}");
    // Open fifths: root, fifth, octave (or root and octave where the
    // scale's fifth is diminished), the same shape on every chord.
    let mut shapes = 0;
    for k in 0..16 {
        if let Some(h) = gen::step(&cfg, CHORDS, k as f64 * 4.0, &mut sc) {
            let mut keys: Vec<i32> = h.keys[..h.n].iter().map(|k| *k as i32).collect();
            keys.sort();
            let iv: Vec<i32> = keys.iter().map(|k| k - keys[0]).collect();
            assert!(iv == [0, 7, 12] || iv == [0, 12], "{keys:?}");
            shapes += 1;
        }
    }
    assert!(shapes > 8);
    // Bare fifths: two notes.
    v[VOICING] = VOI_BARE as f32;
    let cfg = Cfg::new(&v, 4.0, None, Held::default());
    let h = gen::step(&cfg, CHORDS, 0.0, &mut Scratch::default()).unwrap();
    assert_eq!(h.n, 2);
    assert_eq!(h.keys[1] as i32 - h.keys[0] as i32, 7);
}

#[test]
fn fanfares_start_on_their_period_and_the_gong_opens_a_cycle() {
    let mut v = defaults();
    v[MODE] = MODE_DUNGEON as f32;
    v[FAN_REST] = 0.0;
    v[FAN_RATE] = 1.0; // 4 bars
    v[FAN_FIG] = 0.0; // Call
    v[SILENCE] = 0.0;
    v[HUMANIZE] = 0.0;
    v[lane(MELODY, L_ON)] = 0.0;
    let cfg = Cfg::new(&v, 4.0, None, Held::default());
    let mut sc = Scratch::default();
    let mut starts = Vec::new();
    for k in 0..(16 * 16) {
        let t = k as f64 * gen::FIG_CELL;
        if gen::step(&cfg, FANFARE, t, &mut sc).is_some() {
            starts.push(t);
        }
    }
    // The call: four notes at 0, 1.5, 2 and 4 quarters of every 4 bars.
    assert_eq!(starts.len(), 16, "{starts:?}");
    for (i, t) in starts.iter().enumerate() {
        let period = (i / 4) as f64 * 16.0;
        assert_eq!(*t - period, [0.0, 1.5, 2.0, 4.0][i % 4], "{starts:?}");
    }
    // The drums: the cycle starts with the war drum (and most often the gong).
    let h = gen::step(&cfg, DRUMS, 0.0, &mut sc).unwrap();
    assert_eq!(h.keys[0], crate::params::drum_keys::WAR_LOW);
    // Drums off, fanfare off: nothing on those lanes.
    v[DRM_ON] = 0.0;
    v[FAN_ON] = 0.0;
    let cfg = Cfg::new(&v, 4.0, None, Held::default());
    assert!(gen::step(&cfg, DRUMS, 0.0, &mut sc).is_none());
    assert!(gen::step(&cfg, FANFARE, 0.0, &mut sc).is_none());
}

#[test]
fn dungeon_is_the_same_whatever_the_block_and_never_hangs() {
    for name in [
        "Torchlit Procession",
        "War Drums Below",
        "Before the Storm",
        "Abyss Throne",
    ] {
        let v = preset(name);
        let a = play(&mut engine(), &v, 0.0, 24.0, 64);
        let b = play(&mut engine(), &v, 0.0, 24.0, 1000);
        assert_eq!(ons(&a), ons(&b), "{name}");
        let on = ons(&a);
        let mut seen = std::collections::HashSet::new();
        for o in &on {
            assert!(seen.insert((o.0 / 64, o.1, o.2)), "{name}: {o:?} twice");
        }
    }
    // Switching the mode and the figures mid-song ends what sounds.
    let mut v = preset("Torchlit Procession");
    let mut e = engine();
    let mut ev = play(&mut e, &v, 0.0, 6.3, 333);
    v[MODE] = MODE_OMEN as f32;
    ev.extend(play(&mut e, &v, 6.3, 4.0, 333));
    v[MODE] = MODE_DUNGEON as f32;
    v[DRM_FIG] = 2.0;
    ev.extend(play(&mut e, &v, 10.3, 4.0, 333));
    v[FAN_CH] = 7.0;
    ev.extend(play(&mut e, &v, 14.3, 4.0, 333));
    e.process(&v, &tr(false, 0.0), &[], 512);
    for nt in &e.out {
        if let NoteKind::Off { key, .. } = nt.kind {
            ev.push((u64::MAX, nt.channel, key, false));
        }
    }
    assert!(!e.sounding());
    check_pairs(&ev);
}
