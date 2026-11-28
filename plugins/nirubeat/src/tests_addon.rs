//! The add-on kits and voice types, and the promise that came with them:
//! the kits and voice types of 0.3.0 sound exactly as they did.
//!
//! `legacy_fingerprints.txt` was written by `write_legacy_fingerprints`
//! before the add-on types existed: every 0.3.0 voice type hit alone, and
//! every filled pattern of every 0.3.0 kit, as the level of each 50 ms
//! window and the level of its first difference (the top end).
use super::*;

/// The kits and the voice types of 0.3.0.
const LEGACY_KITS: usize = 12;
const LEGACY_TYPES: usize = 3;
const WIN: f32 = 0.05;

fn fingerprint(x: &[f32], sr: f32) -> Vec<(f32, f32)> {
    let n = (WIN * sr) as usize;
    x.chunks(n)
        .map(|c| {
            let d: Vec<f32> = c.windows(2).map(|w| w[1] - w[0]).collect();
            (db(rms(c)).max(-120.0), db(rms(&d)).max(-120.0))
        })
        .collect()
}

/// The filled patterns of a factory kit.
fn filled_patterns(rig: &Rig) -> Vec<usize> {
    (0..seq::PATTERN_COUNT)
        .filter(|&p| (0..VOICES).any(|v| Lane::read(&rig.shared, p, v).0[0] != 0))
        .collect()
}

fn kit_name(i: usize) -> String {
    parse_preset(&PARAMS, FACTORY[i], true).name
}

/// (label, fingerprint) of everything 0.3.0 had.
fn legacy_takes() -> Vec<(String, Vec<(f32, f32)>)> {
    let sr = 48000.0;
    let mut out = Vec::new();
    for v in 0..VOICES {
        for (k, type_name) in TYPES[v].iter().enumerate().take(LEGACY_TYPES) {
            for vel in [1.0, 0.5] {
                let mut rig = Rig::new(sr);
                rig.vset(v, F_TYPE, k as f32);
                let secs = if v == GONG { 6.0 } else { 2.5 };
                let x = rig.play_notes(&[(24 + v as u8, vel)], secs);
                out.push((
                    format!("type {} {} {vel}", VOICE_NAMES[v], type_name),
                    fingerprint(&x, sr),
                ));
            }
        }
    }
    for i in 0..LEGACY_KITS {
        let name = kit_name(i);
        let probe = Rig::new(sr);
        probe.preset(&name);
        for p in filled_patterns(&probe) {
            let mut rig = Rig::new(sr);
            rig.preset(&name);
            rig.set(PATTERN, p as f32);
            let x = rig.play_host(120.0, 0.0, 4.0, 512);
            out.push((format!("kit {name} {}", PATTERNS[p]), fingerprint(&x, sr)));
        }
    }
    out
}

fn render_takes(takes: &[(String, Vec<(f32, f32)>)]) -> String {
    let mut s = String::new();
    for (label, fp) in takes {
        s.push_str(label);
        s.push('\n');
        let line: Vec<String> = fp.iter().map(|(a, b)| format!("{a:.3},{b:.3}")).collect();
        s.push_str(&line.join(" "));
        s.push('\n');
    }
    s
}

#[test]
#[ignore]
fn write_legacy_fingerprints() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/legacy_fingerprints.txt");
    std::fs::write(path, render_takes(&legacy_takes())).unwrap();
}

/// Every 0.3.0 voice type and kit renders as it did in 0.3.0.
#[test]
fn existing_kits_and_types_are_unchanged() {
    let stored = include_str!("legacy_fingerprints.txt");
    let mut lines = stored.lines();
    let mut want = Vec::new();
    while let (Some(label), Some(data)) = (lines.next(), lines.next()) {
        let fp: Vec<(f32, f32)> = data
            .split(' ')
            .map(|p| {
                let (a, b) = p.split_once(',').unwrap();
                (a.parse().unwrap(), b.parse().unwrap())
            })
            .collect();
        want.push((label.to_string(), fp));
    }
    let got = legacy_takes();
    assert_eq!(got.len(), want.len(), "the number of takes changed");
    let mut fails = Vec::new();
    for ((gl, gf), (wl, wf)) in got.iter().zip(&want) {
        assert_eq!(gl, wl);
        assert_eq!(gf.len(), wf.len(), "{gl}");
        for (w, (g, s)) in gf.iter().zip(wf).enumerate() {
            // Below -90 dB the room's tail is not part of the promise.
            let loud = g.0 > -90.0 || s.0 > -90.0;
            if loud && ((g.0 - s.0).abs() > 0.02 || (g.1 - s.1).abs() > 0.02) {
                fails.push(format!("{gl}: window {w}: {g:?} != {s:?}"));
                break;
            }
        }
    }
    assert!(fails.is_empty(), "{fails:#?}");
}

/// One dry hit of voice `v`, type `k` (room, tape and glue off).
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

/// Seconds from the start to the loudest 10 ms.
fn peak_time(x: &[f32]) -> f32 {
    let n = 480;
    let (at, _) =
        x.chunks(n).enumerate().fold(
            (0, 0.0f32),
            |b, (i, c)| if peak(c) > b.1 { (i, peak(c)) } else { b },
        );
    at as f32 * 0.01
}

/// The number of separate bursts: runs of 10 ms windows within `db_rel`
/// of the peak, apart by at least one quieter window.
fn bursts(x: &[f32], db_rel: f32) -> usize {
    let p = peak(x);
    let mut count = 0;
    let mut inside = false;
    for c in x.chunks(480) {
        let loud = db(peak(c) / p) > db_rel;
        if loud && !inside {
            count += 1;
        }
        inside = loud;
    }
    count
}

/// The magnitude of `x` at `f` Hz (48 kHz), Hann windowed.
fn goertzel(x: &[f32], f: f32) -> f32 {
    let w = std::f32::consts::TAU * f / 48000.0;
    let (mut re, mut im) = (0.0f32, 0.0f32);
    for (i, v) in x.iter().enumerate() {
        let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / x.len() as f32).cos();
        re += v * hann * (w * i as f32).cos();
        im += v * hann * (w * i as f32).sin();
    }
    (re * re + im * im).sqrt()
}

/// The level of the first difference against the level (dB): about +3
/// for white noise, lower the darker the sound.
fn brightness(x: &[f32]) -> f32 {
    let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    db(rms(&d)) - db(rms(x))
}

/// How many times the level (40 ms windows) rises 3 dB or more from a
/// dip: the swells of a swirl, however it decays.
fn swells(x: &[f32]) -> usize {
    let lv: Vec<f32> = x.chunks(1920).map(|c| db(rms(c))).collect();
    let mut count = 0;
    let mut low = f32::MAX;
    let mut high = f32::MIN;
    let mut falling = true;
    for &l in &lv {
        if falling {
            low = low.min(l);
            if l > low + 3.0 {
                count += 1;
                falling = false;
                high = l;
            }
        } else {
            high = high.max(l);
            if l < high - 3.0 {
                falling = true;
                low = l;
            }
        }
    }
    count
}

/// Every add-on type has the pitch, decay and character it claims.
#[test]
fn addon_types_have_their_character() {
    let sr = 48000.0;
    let mut fails: Vec<String> = Vec::new();
    let mut check = |ok: bool, what: String| {
        eprintln!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            fails.push(what);
        }
    };
    let near = |got: f32, want: f32, tol: f32| (got / want - 1.0).abs() <= tol;

    // Kick Tape: 52 Hz, darker than Boom.
    let tape = hit(KICK, 3, 50.0, 2.0);
    let boom = hit(KICK, 0, 50.0, 2.0);
    let f = pitch(span(&tape, 0.05, 0.35), sr, 35.0, 80.0);
    check(near(f, 52.0, 0.08), format!("Kick Tape pitch {f:.0} Hz"));
    let (ct, cb) = (centroid(&tape, sr), centroid(&boom, sr));
    check(
        ct < cb * 0.8,
        format!("Kick Tape centroid {ct:.0} < Boom {cb:.0}"),
    );

    // War Drum Odaiko: 52 Hz, and the bloom keeps it up longer than Taiko.
    let oda = hit(WAR, 3, 50.0, 4.0);
    let taiko = hit(WAR, 0, 50.0, 4.0);
    let f = pitch(span(&oda, 0.1, 0.5), sr, 35.0, 80.0);
    check(near(f, 52.0, 0.08), format!("Odaiko pitch {f:.0} Hz"));
    let bloom = |x: &[f32]| db(rms(span(x, 0.3, 0.6)) / peak(x));
    let (bo, bt) = (bloom(&oda), bloom(&taiko));
    check(
        bo > bt + 3.0,
        format!("Odaiko bloom {bo:.1} dB > Taiko {bt:.1} dB"),
    );

    // War Drum Thunder: a slow swell, low, long, rumbling.
    let th = hit(WAR, 4, 50.0, 6.0);
    let t = peak_time(&th);
    check(t > 0.1, format!("Thunder peaks late: {t:.2} s"));
    let d = decay40(&th, sr);
    check(d > 1.5, format!("Thunder decay {d:.2} s"));
    let top = brightness(span(&th, 0.5, 1.5));
    check(top < -20.0, format!("Thunder is low: top {top:.1} dB"));

    // Snare Plate: rings bright until the gate shuts it.
    let plate = hit(SNARE, 3, 50.0, 1.0);
    let p = peak(&plate);
    let open = db(peak(span(&plate, 0.18, 0.24)) / p);
    let shut = db(peak(span(&plate, 0.33, 0.5)) / p);
    check(
        open > -30.0,
        format!("Plate open before the gate: {open:.1} dB"),
    );
    check(
        shut < -50.0,
        format!("Plate shut after the gate: {shut:.1} dB"),
    );
    // The plate rings at its modes: peaks where Gated has plain noise.
    let gated = hit(SNARE, 1, 50.0, 1.0);
    let ring = |x: &[f32]| {
        let x = span(x, 0.08, 0.22);
        let r = [1.31f32, 1.73, 2.08, 2.47, 2.95, 3.42];
        let mut on = 0.0;
        let mut off = 0.0;
        for w in r.windows(2) {
            on += goertzel(x, 1100.0 * w[0]);
            off += goertzel(x, 1100.0 * (w[0] * w[1]).sqrt());
        }
        db(on / off)
    };
    let (rp, rg) = (ring(&plate), ring(&gated));
    check(
        rp > rg + 6.0,
        format!("Plate rings {rp:.1} dB (Gated {rg:.1} dB)"),
    );

    // Snare Dusty: duller than Natural, crackle in its tail.
    let dusty = hit(SNARE, 4, 50.0, 1.5);
    let nat = hit(SNARE, 0, 50.0, 1.5);
    let (cd, cn) = (centroid(&dusty, sr), centroid(&nat, sr));
    check(
        cd < cn * 0.6,
        format!("Dusty centroid {cd:.0} < Natural {cn:.0}"),
    );
    let tail = span(&dusty, 0.4, 0.9);
    let crest = peak(tail) / rms(tail).max(1e-9);
    check(
        crest > 5.0 && db(peak(tail)) > -70.0,
        format!("Dusty crackle: crest {crest:.1}, {:.0} dB", db(peak(tail))),
    );

    // Clap Steam: rises in pitch as it hisses.
    let steam = hit(CLAP, 3, 50.0, 1.5);
    let (c0, c1) = (
        centroid(span(&steam, 0.0, 0.05), sr),
        centroid(span(&steam, 0.15, 0.25), sr),
    );
    check(c1 > c0 * 1.3, format!("Steam rises: {c0:.0} -> {c1:.0} Hz"));

    // Toms Synth: the pitch falls a long way to the tom's note.
    for (v, f0) in [(TOM_LO, 92.0), (TOM_HI, 150.0)] {
        let x = hit(v, 3, 50.0, 1.5);
        let early = pitch(span(&x, 0.005, 0.045), sr, f0 * 0.8, f0 * 4.0);
        let late = pitch(span(&x, 0.35, 0.65), sr, f0 * 0.7, f0 * 1.5);
        check(
            early > late * 1.5 && near(late, f0, 0.08),
            format!("{} Synth falls {early:.0} -> {late:.0} Hz", VOICE_NAMES[v]),
        );
        // Slit: a wooden note at 1.6 times the tom, ringing longer than Log.
        let slit = hit(v, 4, 50.0, 1.5);
        let log = hit(v, 2, 50.0, 1.5);
        let f = pitch(span(&slit, 0.03, 0.33), sr, f0, f0 * 2.4);
        check(
            near(f, f0 * 1.6, 0.06),
            format!("{} Slit {f:.0} Hz", VOICE_NAMES[v]),
        );
        let (ds, dl) = (decay40(&slit, sr), decay40(&log, sr));
        check(
            ds > dl * 1.5,
            format!("{} Slit {ds:.2} s > Log {dl:.2} s", VOICE_NAMES[v]),
        );
    }

    // Frame Drum Bodhran: the hand bends the tone up, more with Slap.
    for (snap, bend) in [(50.0, 1.21), (100.0, 1.36)] {
        let x = hit(FRAME, 3, snap, 1.5);
        let early = pitch(span(&x, 0.0, 0.04), sr, 60.0, 160.0);
        let late = pitch(span(&x, 0.25, 0.5), sr, 60.0, 160.0);
        check(
            near(late, 92.0 * bend, 0.05) && early < late * 0.92,
            format!("Bodhran at Slap {snap}: {early:.0} -> {late:.0} Hz"),
        );
    }

    // Hats Dust: still a hat, but darker than Metal; the open one crackles.
    for v in [HAT_C, HAT_O] {
        let dust = hit(v, 3, 50.0, 1.5);
        let metal = hit(v, 0, 50.0, 1.5);
        let (cd, cm) = (centroid(&dust, sr), centroid(&metal, sr));
        check(
            cd > 4000.0 && cd < cm * 0.75,
            format!("{} Dust centroid {cd:.0} (Metal {cm:.0})", VOICE_NAMES[v]),
        );
    }

    // Metal Stone: 620 Hz, short and dead.
    let stone = hit(METAL, 3, 50.0, 1.0);
    let f = pitch(span(&stone, 0.002, 0.06), sr, 450.0, 800.0);
    check(near(f, 620.0, 0.06), format!("Stone {f:.0} Hz"));
    let d = decay40(&stone, sr);
    check(d < 0.2, format!("Stone decay {d:.2} s"));

    // Metal Scrape: builds up, then the pitch sinks as it drags.
    let scr = hit(METAL, 4, 50.0, 2.5);
    let t = peak_time(&scr);
    check(
        t > 0.08,
        format!("Scrape peaks after the drag starts: {t:.2} s"),
    );
    let early = pitch(span(&scr, 0.1, 0.3), sr, 250.0, 380.0);
    let late = pitch(span(&scr, 0.6, 1.0), sr, 250.0, 380.0);
    check(
        late < early * 0.985 && near(early, 310.0, 0.06),
        format!("Scrape sinks {early:.0} -> {late:.0} Hz"),
    );

    // Chain Antler: clacks in separate shaken bursts.
    let ant = hit(CHAIN, 3, 50.0, 1.5);
    let b = bursts(&ant, -30.0);
    check(b >= 3, format!("Antler bursts: {b}"));

    // Chain Brush: a slow swirl, rising and falling more than once.
    let br = hit(CHAIN, 4, 50.0, 2.0);
    let t = peak_time(&br);
    check(t > 0.02, format!("Brush swells in: {t:.2} s"));
    let b = swells(span(&br, 0.0, 1.2));
    check(b >= 3, format!("Brush swirls: {b}"));
    let d = decay40(&br, sr);
    check((0.6..2.5).contains(&d), format!("Brush decay {d:.2} s"));

    // Gong Roll: a crescendo of soft strokes on a 72 Hz tam-tam.
    let roll = hit(GONG, 3, 50.0, 8.0);
    let t = peak_time(&roll);
    check(t > 0.8, format!("Roll peaks late: {t:.2} s"));
    let rise = db(rms(span(&roll, 1.0, 1.5)) / rms(span(&roll, 0.0, 0.5)));
    check(rise > 6.0, format!("Roll swells {rise:.1} dB"));
    let f = pitch(span(&roll, 1.5, 2.5), sr, 50.0, 115.0);
    check(near(f, 72.0, 0.06), format!("Roll {f:.0} Hz"));

    // Gong Temple: 147 Hz, long, lower than the bowl.
    let tem = hit(GONG, 4, 50.0, 12.0);
    let f = pitch(span(&tem, 0.1, 0.6), sr, 100.0, 220.0);
    check(near(f, 147.0, 0.05), format!("Temple {f:.0} Hz"));
    let d = decay40(&tem, sr);
    check(d > 4.0, format!("Temple decay {d:.2} s"));

    assert!(fails.is_empty(), "{fails:#?}");
}

/// The add-on kits: pattern A within the RMS window of the others and
/// every filled pattern peaking at or below -1.5 dBFS (100 BPM).
#[test]
fn addon_kits_are_level_matched_on_every_pattern() {
    let sr = 48000.0;
    let mut fails = Vec::new();
    for i in LEGACY_KITS..FACTORY.len() {
        let name = kit_name(i);
        let probe = Rig::new(sr);
        probe.preset(&name);
        for p in filled_patterns(&probe) {
            let mut rig = Rig::new(sr);
            rig.preset(&name);
            rig.set(PATTERN, p as f32);
            let x = rig.play_host(100.0, 0.0, 8.0, 512);
            let (r, pk) = (db(rms(&x)), db(peak(&x)));
            eprintln!(
                "{name:>20} {}: {r:6.1} dB RMS {pk:6.1} dB peak",
                PATTERNS[p]
            );
            if pk > -1.5 {
                fails.push(format!("{name} {}: peak {pk:.1} dB", PATTERNS[p]));
            }
            if p == 0 && !(-24.0..=-15.0).contains(&r) {
                fails.push(format!("{name} A: {r:.1} dB RMS"));
            }
        }
    }
    assert!(fails.is_empty(), "{fails:#?}");
}

/// Each add-on kit brings add-on voice types, and none sounds like
/// another kit: pattern A's level and top end, window by window, differ
/// from every other kit's by several dB on average.
#[test]
fn addon_kits_are_new_and_differ_from_every_other_kit() {
    let sr = 48000.0;
    let takes: Vec<(String, Vec<(f32, f32)>)> = (0..FACTORY.len())
        .map(|i| {
            let name = kit_name(i);
            let mut rig = Rig::new(sr);
            rig.preset(&name);
            let x = rig.play_host(100.0, 0.0, 6.0, 512);
            (name, fingerprint(&x, sr))
        })
        .collect();
    let mut fails = Vec::new();
    for i in LEGACY_KITS..FACTORY.len() {
        let p = parse_preset(&PARAMS, FACTORY[i], true);
        let addon_types = (0..VOICES)
            .filter(|&v| p.values[voice_param(v, F_TYPE)] >= 3.0)
            .count();
        if addon_types < 2 {
            fails.push(format!("{}: {addon_types} add-on types", p.name));
        }
        let (name, a) = &takes[i];
        let mut closest = (f32::MAX, "");
        for (j, (other, b)) in takes.iter().enumerate() {
            if i == j {
                continue;
            }
            let d = a
                .iter()
                .zip(b)
                .map(|(x, y)| (x.0 - y.0).abs().min(40.0) + (x.1 - y.1).abs().min(40.0))
                .sum::<f32>()
                / (2 * a.len()) as f32;
            if d < closest.0 {
                closest = (d, other);
            }
            if d < 4.0 {
                fails.push(format!("{name} and {other} differ by only {d:.1} dB"));
            }
        }
        eprintln!("{name}: closest is {} at {:.1} dB", closest.1, closest.0);
    }
    assert!(fails.is_empty(), "{fails:#?}");
}

/// The menu groups kits by category in file order: every category is one
/// run, and the add-on categories come after the 0.3.0 ones.
#[test]
fn kit_categories_are_grouped_and_addons_come_last() {
    let cats: Vec<String> = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true).category)
        .collect();
    let mut seen: Vec<&String> = Vec::new();
    for c in &cats {
        if seen.last() != Some(&c) {
            assert!(!seen.contains(&c), "{c} is split in the menu");
            seen.push(c);
        }
    }
    let legacy = &cats[..LEGACY_KITS];
    for c in &cats[LEGACY_KITS..] {
        assert!(!legacy.contains(c), "add-on category {c} is a 0.3.0 one");
    }
}
