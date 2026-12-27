use super::*;
use crate::ops::History;
use crate::presetcheck as pc;
use crate::templates::TSlot;

fn master_plugins(p: &Project) -> Vec<String> {
    p.master.fx.iter().map(|s| s.plugin.clone()).collect()
}

#[test]
fn every_master_preset_builds_its_plugin() {
    assert_eq!(TARGETS.len(), 9);
    assert_eq!(CHARACTERS.len(), 9);
    for t in TARGETS {
        let st = target_state(t).unwrap_or_else(|| panic!("{}", t.name));
        let (name, _) = crate::ui::presets::state_preset(&st);
        assert_eq!(name, t.preset, "{}", t.name);
        assert!(t.description.len() <= 96, "{}", t.name);
    }
    for c in CHARACTERS {
        let (st, maps) = character_state(c, 7, 0.5).unwrap_or_else(|| panic!("{}", c.name));
        assert!(!st.is_empty());
        assert!(!maps.is_empty(), "{}: AMOUNT moves something", c.name);
        let e = crate::plugins::find(c.plugin).unwrap();
        for m in &maps {
            assert!(e.param(&m.param).is_some(), "{}: {}", c.name, m.param);
            let v = crate::macros::param_value(c.plugin, &st, &m.param).unwrap();
            assert!((v - m.value(0.5)).abs() < 1e-3, "{} {}", c.name, m.param);
        }
    }
}

#[test]
fn a_target_replaces_the_one_before_and_characters_stack_before_it() {
    let mut p = Project::new("M");
    let mut h = History::default();
    // A NIRUMASTER put on by hand goes when the first target comes.
    apply(
        &mut p,
        &Op::AddSlot {
            track: 0,
            plugin: "nirumaster".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    )
    .unwrap();
    let (op, say) = target_op(&p, Some("DOOM LOUD")).unwrap();
    assert!(say.contains("DOOM LOUD"));
    h.apply(&mut p, &op).unwrap();
    assert_eq!(master_plugins(&p), ["nirumaster"]);
    assert_eq!(p.master.look.target.as_ref().unwrap().name, "DOOM LOUD");
    let (op, _) = character_op(&p, "HEAT", true).unwrap();
    h.apply(&mut p, &op).unwrap();
    let (op, _) = character_op(&p, "TAPE 15 IPS", true).unwrap();
    h.apply(&mut p, &op).unwrap();
    assert_eq!(master_plugins(&p), ["nirumaster", "nirutape", "nirumaster"]);
    assert!(character_op(&p, "HEAT", true).is_err(), "on once");
    let heat = p.master.look.characters[0].slots[0];
    assert_eq!(p.master.fx[0].id, heat);
    // Another target: the characters stay before it.
    let (op, _) = target_op(&p, Some("STREAMING -14 LUFS")).unwrap();
    h.apply(&mut p, &op).unwrap();
    assert_eq!(master_plugins(&p), ["nirumaster", "nirutape", "nirumaster"]);
    assert_eq!(p.master.fx[0].id, heat);
    let tgt = p.master.look.target.as_ref().unwrap();
    assert_eq!(tgt.name, "STREAMING -14 LUFS");
    assert_eq!(tgt.slots, vec![p.master.fx[2].id]);
    // A character added now goes before the target too.
    let (op, _) = character_op(&p, "SILK", true).unwrap();
    h.apply(&mut p, &op).unwrap();
    assert_eq!(
        master_plugins(&p),
        ["nirumaster", "nirutape", "nirueq", "nirumaster"]
    );
    // Off, one step each; undo brings it back.
    let (op, _) = character_op(&p, "TAPE 15 IPS", false).unwrap();
    h.apply(&mut p, &op).unwrap();
    assert_eq!(master_plugins(&p), ["nirumaster", "nirueq", "nirumaster"]);
    let names: Vec<&str> = p
        .master
        .look
        .characters
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["HEAT", "SILK"]);
    h.undo(&mut p).unwrap();
    assert_eq!(p.master.look.characters.len(), 3);
    // No target.
    let (op, _) = target_op(&p, None).unwrap();
    h.apply(&mut p, &op).unwrap();
    assert!(p.master.look.target.is_none());
    assert_eq!(master_plugins(&p), ["nirumaster", "nirutape", "nirueq"]);
}

#[test]
fn amount_moves_its_parameters_in_one_merged_step() {
    let mut p = Project::new("M");
    let mut h = History::default();
    let (op, _) = character_op(&p, "CASSETTE", true).unwrap();
    h.apply(&mut p, &op).unwrap();
    let id = p.master.look.characters[0].slots[0];
    let wow = |p: &Project| {
        crate::macros::param_value("nirutape", &p.slot(id).unwrap().state, "wow").unwrap()
    };
    assert!((wow(&p) - 35.0).abs() < 1e-3, "{}", wow(&p));
    let after_on = p.clone();
    for a in [0.6, 0.8, 1.0] {
        let op = amount_op(&p, 0, a).unwrap();
        assert_eq!(op.merge_key().as_deref(), Some("amount:0"));
        h.apply(&mut p, &op).unwrap();
    }
    assert_eq!(p.master.look.characters[0].amount, 1.0);
    assert!((wow(&p) - 60.0).abs() < 1e-3);
    // The drag was one step.
    h.undo(&mut p).unwrap();
    assert_eq!(p, after_on);
    assert!(amount_op(&p, 5, 0.5).is_none());
}

#[test]
fn a_preset_plugin_removed_by_hand_turns_it_off_and_old_projects_load() {
    let mut p = Project::new("M");
    for c in ["GLUE", "IRON"] {
        let (op, _) = character_op(&p, c, true).unwrap();
        apply(&mut p, &op).unwrap();
    }
    let (op, _) = target_op(&p, Some("BLACK METAL")).unwrap();
    apply(&mut p, &op).unwrap();
    let glue = p.master.look.characters[0].slots[0];
    apply(&mut p, &Op::RemoveSlot { id: glue }).unwrap();
    assert_eq!(p.master.look.characters.len(), 1);
    assert_eq!(p.master.look.characters[0].name, "IRON");
    let tgt = p.master.look.target.as_ref().unwrap().slots[0];
    apply(&mut p, &Op::RemoveSlot { id: tgt }).unwrap();
    assert!(p.master.look.target.is_none());
    // Saved and read back.
    let text = serde_json::to_string(&p).unwrap();
    let back: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(back.master.look, p.master.look);
    // A project from before 1.8.0 has no look, and writes none.
    let mut old = Project::new("Old");
    let t = serde_json::to_string(&old).unwrap();
    assert!(!t.contains("\"look\""), "{t}");
    let v: Project = serde_json::from_str(&t).unwrap();
    assert!(v.master.look.is_empty());
    old.master.volume_db = -1.0;
    let mut j: serde_json::Value = serde_json::to_value(&old).unwrap();
    j["master"].as_object_mut().unwrap().remove("look");
    let v: Project = serde_json::from_value(j).unwrap();
    assert!(v.master.look.is_empty());
}

fn chain_of(p: &Project) -> Vec<TSlot> {
    p.master
        .fx
        .iter()
        .map(|s| TSlot {
            plugin: s.plugin.clone(),
            state: s.state.clone(),
            bypass: s.bypass,
        })
        .collect()
}

/// Each character at 50 and 100 % on pink noise, the test mix and a sine:
/// the loudness change, THD added and spectrum tilt; on top of every
/// target, no clipping and at most -1 dBTP. `--nocapture` prints tables.
#[test]
fn characters_and_targets_measure_sane() {
    let (nl, nr) = pc::pink(6.0, -20.0, 9);
    let (ml, mr) = pc::mix(6.0, -18.0);
    let (sl, sr) = pc::sine(3.0, 220.0, -12.0);
    let n0 = pc::num(&nl, &nr);
    let m0 = pc::num(&ml, &mr);
    let thd0 = pc::thd(&sl, 220.0);
    let mut bad = Vec::new();
    println!("| CHARACTER    | AMOUNT | NOISE dB | MIX dB | THD % | TILT dB | dBTP |");
    for c in CHARACTERS {
        for a in [0.5f32, 1.0] {
            let (st, _) = character_state(c, 1, a).unwrap();
            let ch = vec![TSlot {
                plugin: c.plugin.into(),
                state: st,
                bypass: false,
            }];
            let (ol, or) = pc::render(&ch, &nl, &nr);
            let n1 = pc::num(&ol, &or);
            let (ol, or) = pc::render(&ch, &ml, &mr);
            let m1 = pc::num(&ol, &or);
            let (ol, _) = pc::render(&ch, &sl, &sr);
            let thd = pc::thd(&ol, 220.0) - thd0;
            println!(
                "| {:<12} | {:>5.0}% | {:>+8.1} | {:>+6.1} | {:>5.2} | {:>+7.1} | {:>4.1} |",
                c.name,
                a * 100.0,
                n1.lufs - n0.lufs,
                m1.lufs - m0.lufs,
                thd,
                n1.tilt - n0.tilt,
                m1.tp
            );
            if !n1.finite || !m1.finite || m1.lufs < -60.0 {
                bad.push(format!("{} {a}: silent or broken", c.name));
            }
            if (m1.lufs - m0.lufs).abs() > 3.0 {
                bad.push(format!("{} {a}: mix {:+.1} dB", c.name, m1.lufs - m0.lufs));
            }
            if m1.peak > 0.0 {
                bad.push(format!("{} {a}: clips {:.1} dBFS", c.name, m1.peak));
            }
        }
    }
    // Every target, alone and with three characters at 100 % before it,
    // on the mix pushed hot (-12 dBFS RMS).
    let (hl, hr) = pc::mix(6.0, -12.0);
    println!("| TARGET                | CHARS | LUFS  | dBTP |");
    for t in TARGETS {
        for chars in [&[][..], &["HEAT", "GLUE", "TAPE 7.5 IPS"][..]] {
            let mut p = Project::new("M");
            for c in chars {
                let (op, _) = character_op(&p, c, true).unwrap();
                apply(&mut p, &op).unwrap();
                let k = p.master.look.characters.len() - 1;
                let op = amount_op(&p, k, 1.0).unwrap();
                apply(&mut p, &op).unwrap();
            }
            let (op, _) = target_op(&p, Some(t.name)).unwrap();
            apply(&mut p, &op).unwrap();
            let (ol, or) = pc::render(&chain_of(&p), &hl, &hr);
            let m = pc::num(&ol, &or);
            println!(
                "| {:<21} | {:>5} | {:>5.1} | {:>4.1} |",
                t.name,
                chars.len(),
                m.lufs,
                m.tp
            );
            if !m.finite || m.lufs < -60.0 {
                bad.push(format!("{}: silent", t.name));
            }
            if m.tp > -0.95 {
                bad.push(format!("{} with {}: {:.2} dBTP", t.name, chars.len(), m.tp));
            }
        }
    }
    let _ = m0;
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
