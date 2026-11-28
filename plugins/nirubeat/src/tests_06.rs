//! The 0.6 additions: the heavy industrial and goth voice types and kits,
//! the new patterns of the add-on kits, the hover help of NIRUBEAT's own
//! controls, and the promise that the 0.4 and 0.5 add-on types and kits
//! sound exactly as they did.
//!
//! `addon_fingerprints.txt` was written by `write_addon_fingerprints`
//! before the 0.6 types existed: every add-on type of 0.4 and 0.5 hit
//! alone, and every filled pattern of the add-on kits as released, as the
//! level of each 50 ms window and the level of its first difference.
use super::*;

/// The number of types of each voice in 0.5 (0.6 types come after).
const TYPES_05: [usize; VOICES] = [4, 5, 5, 4, 5, 5, 4, 4, 4, 5, 5, 5];
/// The kits of 0.5 (0.6 kits come after).
const KITS_05: usize = 22;
const LEGACY_KITS: usize = 12;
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

fn filled_patterns(rig: &Rig) -> Vec<usize> {
    (0..seq::PATTERN_COUNT)
        .filter(|&p| (0..VOICES).any(|v| Lane::read(&rig.shared, p, v).0[0] != 0))
        .collect()
}

fn kit_name(i: usize) -> String {
    parse_preset(&PARAMS, FACTORY[i], true).name
}

fn type_take(v: usize, k: usize, vel: f32) -> Vec<(f32, f32)> {
    let sr = 48000.0;
    let mut rig = Rig::new(sr);
    rig.vset(v, F_TYPE, k as f32);
    let secs = if v == GONG { 6.0 } else { 2.5 };
    let x = rig.play_notes(&[(24 + v as u8, vel)], secs);
    fingerprint(&x, sr)
}

fn kit_take(name: &str, p: usize) -> Vec<(f32, f32)> {
    let sr = 48000.0;
    let mut rig = Rig::new(sr);
    rig.preset(name);
    rig.set(PATTERN, p as f32);
    let x = rig.play_host(120.0, 0.0, 4.0, 512);
    fingerprint(&x, sr)
}

/// (label, what to render) of every add-on type and kit pattern of 0.5.
fn addon_labels(only_patterns: Option<&[(String, usize)]>) -> Vec<(String, Vec<(f32, f32)>)> {
    let mut out = Vec::new();
    for v in 0..VOICES {
        for (k, name) in TYPES[v].iter().enumerate().take(TYPES_05[v]).skip(3) {
            for vel in [1.0, 0.5] {
                out.push((
                    format!("type {} {name} {vel}", VOICE_NAMES[v]),
                    type_take(v, k, vel),
                ));
            }
        }
    }
    let kits: Vec<(String, usize)> = match only_patterns {
        Some(list) => list.to_vec(),
        None => (LEGACY_KITS..KITS_05)
            .flat_map(|i| {
                let name = kit_name(i);
                let probe = Rig::new(48000.0);
                probe.preset(&name);
                filled_patterns(&probe)
                    .into_iter()
                    .map(move |p| (name.clone(), p))
            })
            .collect(),
    };
    for (name, p) in kits {
        out.push((format!("kit {name} {}", PATTERNS[p]), kit_take(&name, p)));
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

/// Written once, before the 0.6 types and patterns existed. Never run it
/// again to make a test pass.
#[test]
#[ignore]
fn write_addon_fingerprints() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/addon_fingerprints.txt");
    std::fs::write(path, render_takes(&addon_labels(None))).unwrap();
}

/// Every add-on type and kit pattern of 0.4 and 0.5 renders as released.
#[test]
fn addon_kits_and_types_of_05_are_unchanged() {
    let stored = include_str!("addon_fingerprints.txt");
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
    // The kit patterns stored (the kits may have gained patterns since).
    let kits: Vec<(String, usize)> = want
        .iter()
        .filter_map(|(l, _)| l.strip_prefix("kit "))
        .map(|l| {
            let (name, p) = l.rsplit_once(' ').unwrap();
            let p = PATTERNS.iter().position(|x| *x == p).unwrap();
            (name.to_string(), p)
        })
        .collect();
    assert!(kits.len() >= 45, "{} kit takes", kits.len());
    let got = addon_labels(Some(&kits));
    assert_eq!(got.len(), want.len(), "the number of takes changed");
    let mut fails = Vec::new();
    for ((gl, gf), (wl, wf)) in got.iter().zip(&want) {
        assert_eq!(gl, wl);
        assert_eq!(gf.len(), wf.len(), "{gl}");
        for (w, (g, s)) in gf.iter().zip(wf).enumerate() {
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

/// The level (dB) of a band around `f` (a two-pole band pass).
fn band_db(x: &[f32], f: f32) -> f32 {
    let sr = 48000.0;
    let mut svf = voices::Svf::default();
    svf.set(sr, f, 2.0);
    let y: Vec<f32> = x.iter().map(|v| svf.tick(*v).1).collect();
    db(rms(&y))
}

/// Peak over RMS (dB) of the first `secs`: low when the hit is dense.
fn crest(x: &[f32], secs: f32) -> f32 {
    let w = span(x, 0.0, secs);
    db(peak(w)) - db(rms(w))
}

/// Clangs: 5 ms windows that rise 2 dB over the one before.
fn onsets(x: &[f32]) -> usize {
    let hop = 240;
    let lv: Vec<f32> = x.chunks(hop).map(|c| db(peak(c))).collect();
    lv.windows(2)
        .filter(|w| w[1] >= w[0] + 2.0 && w[1] > db(peak(x)) - 30.0)
        .count()
}

fn type_index(v: usize, name: &str) -> usize {
    TYPES[v].iter().position(|t| *t == name).expect(name)
}

/// The heavy types of 0.6 sound like what they are named.
#[test]
fn heavy_types_have_their_character() {
    let sr = 48000.0;
    let mut fails = Vec::new();
    let mut check = |ok: bool, what: String| {
        eprintln!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            fails.push(what);
        }
    };
    // The 0.6 types come after every 0.5 type of their voice.
    for v in 0..VOICES {
        for (k, name) in TYPES[v].iter().enumerate() {
            let new = [
                "Steel", "Rumble", "Foundry", "Gothic", "Slam", "Huge", "Grit", "Hammer", "Heavy",
            ];
            check(
                new.contains(name) == (k >= TYPES_05[v] && k < super::v07::TYPES_06[v]),
                format!("{} {name} at {k}", VOICE_NAMES[v]),
            );
        }
    }
    // Steel: dense and clipped next to Boom, and Click brings the clang.
    let steel = hit(KICK, type_index(KICK, "Steel"), 0.0, 1.5);
    let boom = hit(KICK, 0, 0.0, 1.5);
    let (cs, cb) = (crest(&steel, 0.25), crest(&boom, 0.25));
    check(
        cs < cb - 1.5,
        format!("Steel crest {cs:.1} dB, Boom {cb:.1} dB"),
    );
    let f = pitch(span(&steel, 0.05, 0.35), sr, 30.0, 70.0);
    check((f - 44.0).abs() < 4.0, format!("Steel at {f:.0} Hz"));
    let clang = hit(KICK, type_index(KICK, "Steel"), 100.0, 0.3);
    let (hi, lo) = (
        band_db(span(&clang, 0.0, 0.1), 1310.0),
        band_db(span(&steel, 0.0, 0.1), 1310.0),
    );
    check(
        hi > lo + 4.0,
        format!("Steel clang {hi:.1} dB, without {lo:.1} dB"),
    );
    // Rumble: a low rumble still loud after the kick.
    let rum = hit(KICK, type_index(KICK, "Rumble"), 50.0, 1.5);
    let punch = hit(KICK, 1, 50.0, 1.5);
    let late = |x: &[f32]| band_db(span(x, 0.25, 0.5), 90.0) - band_db(span(x, 0.0, 0.1), 90.0);
    let (lr, lp) = (late(&rum), late(&punch));
    check(
        lr > lp + 8.0,
        format!("Rumble tail {lr:.1} dB, Punch {lp:.1} dB"),
    );
    // Foundry: the steel sheet rings on after the wires.
    let fou = hit(SNARE, type_index(SNARE, "Foundry"), 50.0, 1.0);
    let nat = hit(SNARE, 0, 50.0, 1.0);
    let ring = |x: &[f32]| band_db(span(x, 0.15, 0.3), 540.0 * 2.03) - db(peak(x));
    let (rf, rn) = (ring(&fou), ring(&nat));
    check(
        rf > rn + 10.0,
        format!("Foundry ring {rf:.1} dB, Natural {rn:.1} dB"),
    );
    // Gothic: held open and loud for a third of a second, then shut.
    let got = hit(SNARE, type_index(SNARE, "Gothic"), 50.0, 1.0);
    let p0 = db(peak(&got));
    let held = db(rms(span(&got, 0.25, 0.32))) - p0;
    let shut = db(peak(span(&got, 0.45, 0.6))) - p0;
    check(held > -28.0, format!("Gothic held at {held:.1} dB"));
    check(shut < -60.0, format!("Gothic shut at {shut:.1} dB"));
    let plate = hit(SNARE, 3, 50.0, 1.0);
    let hp = db(rms(span(&plate, 0.15, 0.24))) - db(peak(&plate));
    let hg = db(rms(span(&got, 0.15, 0.24))) - p0;
    check(
        hg > hp + 2.0,
        format!("Gothic body {hg:.1} dB, Plate {hp:.1} dB"),
    );
    // Slam: a low thud under the clang, driven.
    let slam = hit(CLAP, type_index(CLAP, "Slam"), 50.0, 1.0);
    let clap = hit(CLAP, 0, 50.0, 1.0);
    let low = |x: &[f32]| band_db(span(x, 0.0, 0.15), 80.0) - db(peak(x));
    let (ls, lc) = (low(&slam), low(&clap));
    check(
        ls > lc + 12.0,
        format!("Slam thud {ls:.1} dB, Clap {lc:.1} dB"),
    );
    let clang = band_db(span(&slam, 0.1, 0.25), 290.0 * 2.13) - db(peak(&slam));
    check(clang > -40.0, format!("Slam clang {clang:.1} dB"));
    // Huge: a big tom held by its gate, then shut.
    for v in [TOM_LO, TOM_HI] {
        let huge = hit(v, type_index(v, "Huge"), 50.0, 1.5);
        let p0 = db(peak(&huge));
        let held = db(rms(span(&huge, 0.3, 0.4))) - p0;
        let shut = db(peak(span(&huge, 0.6, 0.8))) - p0;
        check(
            held > -24.0 && shut < -60.0,
            format!("{} Huge held {held:.1}, shut {shut:.1}", VOICE_NAMES[v]),
        );
    }
    // Grit: brighter and denser than the Metal hat.
    let grit = hit(HAT_C, type_index(HAT_C, "Grit"), 50.0, 0.3);
    let metal = hit(HAT_C, 0, 50.0, 0.3);
    let (cg, cm) = (crest(&grit, 0.04), crest(&metal, 0.04));
    check(cg < cm, format!("Grit crest {cg:.1} dB, Metal {cm:.1} dB"));
    let cen = centroid(&grit, sr);
    check(cen > 6000.0, format!("Grit centroid {cen:.0} Hz"));
    // Hammer: the thud, then the girder rings at 410 Hz.
    let ham = hit(METAL, type_index(METAL, "Hammer"), 50.0, 3.0);
    let f = pitch(span(&ham, 0.2, 0.6), sr, 300.0, 520.0);
    check(
        (f - 410.0).abs() < 20.0,
        format!("Hammer rings at {f:.0} Hz"),
    );
    let d = decay40(&ham, sr);
    check(d > 0.6, format!("Hammer decay {d:.2} s"));
    let thud = band_db(span(&ham, 0.0, 0.08), 95.0) - db(peak(&ham));
    let anvil = hit(METAL, 0, 50.0, 3.0);
    let thud_a = band_db(span(&anvil, 0.0, 0.08), 95.0) - db(peak(&anvil));
    check(
        thud > thud_a + 10.0,
        format!("Hammer thud {thud:.1} dB, Anvil {thud_a:.1} dB"),
    );
    // Heavy: big links clanging, lower than the chain.
    let heavy = hit(CHAIN, type_index(CHAIN, "Heavy"), 50.0, 1.0);
    let chain = hit(CHAIN, 0, 50.0, 1.0);
    let n = onsets(&heavy);
    check(n >= 3, format!("Heavy: {n} clangs"));
    let (ch, cc) = (centroid(&heavy, sr), centroid(&chain, sr));
    check(
        ch < cc,
        format!("Heavy centroid {ch:.0} Hz, Chain {cc:.0} Hz"),
    );
    assert!(fails.is_empty(), "{fails:#?}");
}

/// The kits of 0.6: heavy, made of the 0.6 types, several patterns that
/// use accents, flams, ratchets and chance, and one category after the
/// others.
#[test]
fn heavy_kits_bring_the_new_types_and_groove() {
    assert!(FACTORY.len() >= KITS_05 + 3);
    let heavy = [
        "Steel", "Rumble", "Foundry", "Gothic", "Slam", "Huge", "Grit", "Hammer", "Heavy",
    ];
    for text in &FACTORY[KITS_05..super::v07::KITS_06] {
        let p = parse_preset(&PARAMS, text, true);
        assert_eq!(p.category, "Industrial Goth", "{}", p.name);
        let new_types = (0..VOICES)
            .filter(|&v| {
                let k = p.values[voice_param(v, F_TYPE)] as usize;
                heavy.contains(&TYPES[v][k])
            })
            .count();
        assert!(new_types >= 2, "{}: {new_types} heavy types", p.name);
        let rig = Rig::new(48000.0);
        rig.preset(&p.name);
        let pats = filled_patterns(&rig);
        assert!(pats.len() >= 6, "{}: {} patterns", p.name, pats.len());
        let (mut acc, mut rat, mut chance) = (0, 0, 0);
        for &pt in &pats {
            for v in 0..VOICES {
                let lane = Lane::read(&rig.shared, pt, v);
                for s in 0..seq::MAX_STEPS {
                    let st = lane.get(s);
                    acc += st.accent as u32;
                    rat += (st.ratchet > 0) as u32;
                    chance += (st.prob > 0) as u32;
                }
            }
        }
        assert!(
            acc >= 10 && rat >= 3,
            "{}: {acc} accents, {rat} flams and ratchets",
            p.name
        );
        eprintln!(
            "{}: {} patterns, {acc} accents, {rat} flams and ratchets, {chance} chance steps",
            p.name,
            pats.len()
        );
    }
    // The 0.5 kits gained patterns only in slots they left empty.
    let stored = include_str!("addon_fingerprints.txt");
    for i in LEGACY_KITS..KITS_05 {
        let name = kit_name(i);
        let rig = Rig::new(48000.0);
        rig.preset(&name);
        for p in filled_patterns(&rig) {
            let label = format!("kit {name} {}", PATTERNS[p]);
            let released = stored.lines().any(|l| l == label);
            assert!(released || p >= 3, "{label} is new but not in a free slot");
        }
    }
}

/// Every control NIRUBEAT draws itself has a short help line.
#[test]
fn every_control_drawn_by_nirubeat_has_a_help_line() {
    use crate::help::{help, item_help, TYPE_HELP};
    let shared = new_shared::<NiruBeat>();
    let ok = |t: &Option<String>, what: &str| {
        let t = t.as_deref().unwrap_or_else(|| panic!("no help for {what}"));
        assert!(
            !t.is_empty() && t.len() < 40,
            "{what}: {t:?} ({} chars)",
            t.len()
        );
        assert!(
            !t.contains('\u{2013}') && !t.contains('\u{2014}'),
            "{what}: {t}"
        );
    };
    // Type lines name their type.
    for v in 0..VOICES {
        assert_eq!(TYPE_HELP[v].len(), TYPES[v].len(), "{}", VOICE_NAMES[v]);
        for (k, t) in TYPE_HELP[v].iter().enumerate() {
            assert!(t.starts_with(&format!("{}: ", TYPES[v][k])), "{t}");
            ok(&Some(t.to_string()), t);
        }
    }
    let at = |id: u32, r: R, x: f32, y: f32| help(id, x - r.x, y - r.y, r, &shared);
    // The grid view: every cell, the column's parts, the step strip.
    for tool in 0..3 {
        seq::set_ui(&shared, 0, tool);
        for v in 0..VOICES {
            let r = display::row_rect(v);
            for s in 0..16 {
                let x = r.x + (s as f32 + 0.5) * r.w / 16.0;
                ok(&at(display::ROW0 + v as u32, r, x, r.cy()), "a step");
            }
        }
    }
    let col = display::COLUMN_R;
    for v in 0..VOICES {
        let y = col.y + (v as f32 + 0.5) * display::ROW;
        for x in [
            col.x + 8.0,
            col.x + 40.0,
            col.x + 100.0,
            col.x + 135.0,
            col.right() - 15.0,
        ] {
            ok(&at(display::COLUMN, col, x, y), "the column");
        }
    }
    ok(
        &at(display::STRIP, display::STRIP_R, 300.0, 70.0),
        "the strip",
    );
    for k in 0..views::VIEWS {
        let r = views::view_rect(k);
        ok(
            &at(display::VIEW, display::VIEW_R, r.cx(), r.cy()),
            "a view button",
        );
    }
    // The voice panel of every voice: types, knobs, outputs.
    let pr = display::PANEL_R;
    for v in 0..VOICES {
        seq::set_ui(&shared, v, 0);
        let n = TYPES[v].len();
        for (k, line) in TYPE_HELP[v].iter().enumerate() {
            let r = display::type_rect(k, n);
            let t = at(display::PANEL, pr, pr.x + r.cx(), pr.y + r.cy());
            assert_eq!(t.as_deref(), Some(*line));
            assert!(
                r.right() <= pr.w - 4.0,
                "{} type {k} leaves the panel",
                VOICE_NAMES[v]
            );
        }
        for i in 0..display::PANEL_KNOBS.len() {
            let (x, y) = (36.0 + 67.0 * i as f32, 82.0);
            let t = at(display::PANEL, pr, pr.x + x, pr.y + y);
            ok(&t, "a panel knob");
            assert_eq!(
                t.as_deref(),
                Some(PARAMS[voice_param(v, display::PANEL_KNOBS[i])].help)
            );
        }
        for k in 0..OUTPUTS.len() {
            let r = display::out_rect(k);
            ok(
                &at(display::PANEL, pr, pr.x + r.cx(), pr.y + r.cy()),
                "an output button",
            );
        }
        ok(
            &at(display::PANEL, pr, pr.x + 30.0, pr.y + 14.0),
            "the voice name",
        );
        ok(
            &at(display::PANEL, pr, pr.x + 40.0, pr.y + 32.0),
            "the keys",
        );
    }
    // The pattern tools.
    let tr = display::TOOLS_R;
    let mut rects = vec![
        display::T_MINUS,
        display::T_PLUS,
        R::new(31.0, 0.0, 88.0, 22.0),
    ];
    rects.extend((0..4).map(display::res_rect));
    rects.extend((0..3).map(display::tool_rect));
    rects.extend((0..3).map(display::op_rect));
    rects.extend((0..2).map(display::shift_rect));
    for r in rects {
        ok(
            &at(display::TOOLS, tr, tr.x + r.cx(), tr.y + r.cy()),
            "a tool",
        );
    }
    // The mixer and the song view: every item that is not plain text,
    // through the tile under it and through its own overlay.
    for view in [views::MIXER_VIEW, views::SONG_VIEW, views::PATTERNS_VIEW] {
        views::set_view(&shared, view);
        for it in views::items(view) {
            if matches!(it, views::Item::Panel(_) | views::Item::Text(..)) {
                continue;
            }
            let what = format!("{it:?}");
            let b = views::bounds(it);
            let (x, y) = match *it {
                views::Item::Knob { x, y, .. } => (x, y),
                _ => (b.cx(), b.cy()),
            };
            let id = [display::COLUMN]
                .into_iter()
                .chain((0..VOICES as u32).map(|v| display::ROW0 + v))
                .find(|&id| display::tile_rect(id).unwrap().contains(x, y))
                .expect("a tile");
            let tile = display::tile_rect(id).unwrap();
            let t = at(id, tile, x, y);
            ok(&t, &what);
            if !matches!(it, views::Item::Caption(..)) {
                assert_eq!(t, item_help(it, &shared), "{what}");
            }
            for (k, o) in views::overlays().iter().enumerate() {
                if o.view == view && o.rect.contains(x, y) {
                    ok(&at(views::OV0 + k as u32, o.rect, x, y), &what);
                }
            }
        }
    }
}

/// The voice panel fits seven types in a row (more take two rows) and
/// each button picks its type.
#[test]
fn the_panel_picks_every_type() {
    let shared = new_shared::<NiruBeat>();
    for v in 0..VOICES {
        seq::set_ui(&shared, v, 0);
        let n = TYPES[v].len();
        for k in (0..n).rev() {
            let r = display::type_rect(k, n);
            for j in 0..n {
                if j != k {
                    assert!(!r.intersects(&display::type_rect(j, n)), "overlap");
                }
            }
            assert!(r.right() <= display::PANEL_R.w - 4.0 && r.y >= 0.0);
            let down = MouseEvent::Down {
                button: 1,
                shift: false,
                double: false,
            };
            display::mouse(
                display::PANEL,
                down,
                r.cx(),
                r.cy(),
                display::PANEL_R,
                &shared,
            );
            display::mouse(
                display::PANEL,
                MouseEvent::Up,
                r.cx(),
                r.cy(),
                display::PANEL_R,
                &shared,
            );
            assert_eq!(
                shared.get(voice_param(v, F_TYPE)) as usize,
                k,
                "{} {k}",
                VOICE_NAMES[v]
            );
        }
    }
}
