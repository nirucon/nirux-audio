//! 1.6.0 ui: ASSIST's UI state against the mock provider.
use super::*;
use crate::ui::edit_tests::{demo, tmpdir};

const FIXTURE: &str = r#"{"schema_version": 1, "model": "mock", "replies": [
 {"text": "The drone masks the melody around 200 Hz.",
  "tool_calls": [
   {"id": "c1", "name": "propose_ops", "arguments":
     {"schema_version": 1, "reason": "The drone sits on top of the melody: down 3 dB.",
      "ops": [{"op": "set_volume", "track": 1, "db": -3.0}]}},
   {"id": "c2", "name": "propose_ops", "arguments":
     {"schema_version": 1, "reason": "Widen the melody a little.",
      "ops": [{"op": "set_pan", "track": 2, "pan": -0.2}]}}
  ],
  "usage": {"input_tokens": 900, "output_tokens": 120}}
]}"#;

/// An ASSIST on STEP whose only model is the mock (help and mix).
fn on(name: &str, level: Level) -> (AssistUi, crate::ui::edit_tests::Fx, PathBuf) {
    let d = tmpdir(name);
    let fx = demo(&d);
    let fixture = d.join("fixture.json");
    std::fs::write(&fixture, FIXTURE).unwrap();
    let mut a = AssistUi::new();
    a.dir = d.join("assist");
    a.settings.enabled = true;
    a.settings.level = level;
    a.models = ModelList::parse(&format!(
        "schema = 1\n[defaults]\nhelp = \"Mock\"\nmix = \"Mock\"\n\n[[model]]\nname = \"Mock\"\nprovider = \"mock\"\nfixture = \"{}\"\ntools = true\nprice_in = 3.0\nprice_out = 15.0\n",
        fixture.display()
    ))
    .unwrap();
    a.refresh_usable();
    let (r, _) = recipes::load_all(None);
    a.recipes = r;
    a.loaded = true;
    (a, fx, d)
}

/// Wait (at most 5 s) for the answer.
fn answered(a: &mut AssistUi, p: &Project) -> Vec<Out> {
    let st = crate::ipc::Status::default();
    let t = Instant::now();
    let mut outs = Vec::new();
    while a.waiting().is_some() && t.elapsed() < Duration::from_secs(5) {
        outs.extend(a.poll(p, &st).1);
        std::thread::sleep(Duration::from_millis(5));
    }
    outs
}

#[test]
fn off_by_default_nothing_is_read_built_or_sent() {
    let d = tmpdir("assist-ui-off");
    let fx = demo(&d);
    let calls = niruai::net::calls();
    let mut a = AssistUi::new();
    assert!(!a.enabled());
    assert!(a.models.models.is_empty(), "the list is not read while off");
    assert!(a.prepare(Kind::Ask, "how do I loop", &fx.p).is_err());
    assert!(a.prepared.is_none());
    assert!(a.send().is_empty());
    assert!(a.waiting().is_none());
    assert!(!a.busy());
    assert_eq!(niruai::net::calls(), calls);
    assert!(AssistSettings::default().is_default());
}

#[test]
fn manual_level_sends_nothing() {
    let (mut a, fx, _d) = on("assist-ui-manual", Level::Manual);
    let e = a.prepare(Kind::Ask, "how do I loop", &fx.p).unwrap_err();
    assert!(e.contains("MANUAL"), "{e}");
    a.test_model();
    assert!(a.waiting().is_none());
    assert!(a.test_line.contains("MANUAL"));
}

#[test]
fn the_preview_is_the_exact_text_numbers_only_with_the_manual() {
    let (mut a, fx, _d) = on("assist-ui-preview", Level::Step);
    a.prepare(Kind::Ask, "how do I record a loop", &fx.p)
        .unwrap();
    let p = a.prepared.clone().unwrap();
    assert_eq!(p.bytes, p.ex.outgoing_bytes());
    assert!(p.text.contains(SYSTEM));
    assert!(p.text.contains("FROM THE NIRUDAW MANUAL"));
    assert!(p.text.contains("how do I record a loop"));
    // Numbers only: no track or project names leave by default.
    assert!(!p.text.contains("DRONE"), "a track name was in the text");
    assert!(
        !p.text.contains("Ensamverk"),
        "the project name was in the text"
    );
    assert!(p.out.preview_text.contains("no names"));
    // The estimate comes from the entry's prices.
    let est = a.estimate().unwrap();
    assert!(est > 0.0 && est < 0.2, "{est}");
    // Names when allowed.
    a.settings.allow.push(Scope::Names);
    a.prepared = None;
    a.prepare(Kind::Ask, "how do I record a loop", &fx.p)
        .unwrap();
    assert!(a.prepared.as_ref().unwrap().text.contains("DRONE"));
}

#[test]
fn a_recipe_round_trip_with_the_mock_makes_cards_and_step_applies_one() {
    let (mut a, fx, _d) = on("assist-ui-step", Level::Step);
    let i = a.recipes.iter().position(|r| r.id == "mix-check").unwrap();
    let id = a.recipes[i].id.clone();
    a.prepare(Kind::Recipe(id, Output::Actions), "darker", &fx.p)
        .unwrap();
    assert!(!a.prepared.as_ref().unwrap().ex.tools.is_empty());
    assert!(a.prepared.as_ref().unwrap().text.contains("darker"));
    assert!(a.send().is_empty());
    answered(&mut a, &fx.p);
    assert_eq!(a.cards.len(), 2, "{:?}", a.chat);
    assert_eq!(a.page, Page::Cards);
    assert!(a.chat.iter().any(|l| l.who == Who::Assist));
    assert!(a.cards.iter().all(|c| c.can_apply()));
    assert!(
        a.spend.usd > 0.0,
        "the mock's usage is counted against the cap"
    );
    let st = crate::ipc::Status::default();
    let v = a.apply(0, &fx.p, &st);
    // The mix before it is kept, then the change as one step.
    assert_eq!(v[0], Out::Send(ToEngine::Save));
    assert!(matches!(&v[1], Out::Op(Op::Batch { ops }) if ops.len() == 1));
    assert_eq!(a.cards[0].state, CardState::Applied);
    // A second card does not keep another version.
    let v2 = a.apply(1, &fx.p, &st);
    assert!(!v2.contains(&Out::Send(ToEngine::Save)));
    // FULL's apply-all is not offered on STEP.
    assert!(a.apply_all(&fx.p, &st).is_empty());
    assert_eq!(
        a.undo(0),
        vec![Out::Send(ToEngine::UndoSteps { steps: -1 })]
    );
    assert_eq!(a.cards[0].state, CardState::Proposed);
}

#[test]
fn full_applies_every_card_into_one_ai_mix_and_undoes_it_together() {
    let (mut a, fx, _d) = on("assist-ui-full", Level::Full);
    let reply: Reply = niruai::Fixture::parse(FIXTURE).unwrap().replies[0]
        .reply
        .clone();
    a.cards = cards_from(&reply, &fx.p);
    assert_eq!(a.cards.len(), 2);
    a.skip(1);
    let st = crate::ipc::Status::default();
    let v = a.apply_all(&fx.p, &st);
    assert_eq!(v[0], Out::Send(ToEngine::Save));
    let batches: Vec<&Out> = v.iter().filter(|o| matches!(o, Out::Op(_))).collect();
    assert_eq!(batches.len(), 1, "one undo step: {v:?}");
    assert!(a.chat.last().unwrap().text.starts_with("AI mix 1"));
    assert_eq!(a.mix_n, 2);
    assert_eq!(
        a.cards[1].state,
        CardState::Skipped,
        "a skipped card stays out"
    );
    assert_eq!(
        a.undo(0),
        vec![Out::Send(ToEngine::UndoSteps { steps: -1 })]
    );
    assert!(a.cards.iter().all(|c| c.state != CardState::Applied));
}

#[test]
fn ab_is_level_matched_once_both_sides_were_measured() {
    let (mut a, fx, _d) = on("assist-ui-ab", Level::Step);
    let reply: Reply = niruai::Fixture::parse(FIXTURE).unwrap().replies[0]
        .reply
        .clone();
    a.cards = cards_from(&reply, &fx.p);
    let mut st = crate::ipc::Status {
        playing: true,
        lufs_s: -14.0,
        ..Default::default()
    };
    let long_ago = Instant::now() - Duration::from_secs(4);
    // A measured.
    a.cards[0].since = Some(long_ago);
    a.poll(&fx.p, &st);
    assert_eq!(a.cards[0].lufs_a, Some(-14.0));
    // B heard (unmatched first), measured 2 dB quieter.
    let v = a.ab(0, &fx.p);
    assert!(matches!(&v[0], Out::Op(Op::Batch { ops }) if ops.len() == 1));
    assert_eq!(a.cards[0].state, CardState::Comparing);
    st.lufs_s = -16.0;
    a.cards[0].since = Some(long_ago);
    let (_, outs) = a.poll(&fx.p, &st);
    assert_eq!(a.cards[0].trim_db, Some(2.0));
    // B again with the master trimmed up 2 dB: the old B taken back first.
    assert_eq!(outs[0], Out::Send(ToEngine::UndoSteps { steps: -1 }));
    match &outs[1] {
        Out::Op(Op::Batch { ops }) => {
            assert_eq!(ops.len(), 2, "the change and the master trim");
            assert!(matches!(
                ops[1],
                Op::SetMaster {
                    field: crate::ops::MasterField::Volume(v)
                } if (v - (fx.p.master.volume_db + 2.0)).abs() < 1e-4
            ));
        }
        o => panic!("{o:?}"),
    }
    // Back to A, then APPLY keeps only the change (no trim).
    assert_eq!(
        a.ab(0, &fx.p),
        vec![Out::Send(ToEngine::UndoSteps { steps: -1 })]
    );
    a.ab(0, &fx.p);
    let v = a.apply(0, &fx.p, &st);
    assert_eq!(v[0], Out::Send(ToEngine::UndoSteps { steps: -1 }));
    assert!(v
        .iter()
        .any(|o| matches!(o, Out::Op(Op::Batch { ops }) if ops.len() == 1)));
    // Closing the panel while hearing B goes back to A.
    a.cards[1].state = CardState::Proposed;
    a.ab(1, &fx.p);
    assert_eq!(a.end_compare().len(), 1);
    assert_eq!(a.cards[1].state, CardState::Proposed);
}

#[test]
fn a_bad_proposal_is_a_card_that_cannot_be_applied() {
    let d = tmpdir("assist-ui-bad");
    let fx = demo(&d);
    let r = Reply {
        text: r#"Here: {"schema_version": 1, "reason": "x", "ops": [{"op": "set_volume", "track": 99, "db": -3}]}
and {"schema_version": 1, "reason": "y", "ops": [{"op": "delete_everything"}]}"#
        .into(),
        ..Default::default()
    };
    let cards = cards_from(&r, &fx.p);
    assert_eq!(cards.len(), 2, "proposals in an agent's text are read too");
    assert!(cards.iter().all(|c| !c.can_apply()));
    assert!(!cards[0].problems.is_empty());
    let mut a = AssistUi::new();
    a.cards = cards;
    assert!(a.apply(0, &fx.p, &crate::ipc::Status::default()).is_empty());
    assert!(a.ab(1, &fx.p).is_empty());
}

#[test]
fn the_monthly_cap_stops_a_request_before_it_is_sent() {
    let (mut a, fx, _d) = on("assist-ui-cap", Level::Step);
    a.settings.monthly_cap = Some(1.0);
    a.spend = Spend {
        month: month_now(),
        usd: 0.999,
    };
    a.prepare(Kind::Ask, "how do I loop", &fx.p).unwrap();
    assert!(a.blocked().is_some());
    let v = a.send();
    assert!(matches!(&v[0], Out::Say(s, true) if s.contains("cap")));
    assert!(a.waiting().is_none(), "nothing was sent");
    assert!(a.prepared.is_some(), "the preview stays");
}

#[test]
fn spend_is_per_calendar_month() {
    let d = tmpdir("assist-ui-spend");
    write_spend(
        &d,
        &Spend {
            month: "2026-11".into(),
            usd: 4.5,
        },
    )
    .unwrap();
    assert_eq!(read_spend(&d, "2026-11").usd, 4.5);
    assert_eq!(read_spend(&d, "2026-12").usd, 0.0);
    assert_eq!(month_of(0), "1970-01");
    assert_eq!(month_of(1_766_534_400), "2025-12");
    assert_eq!(month_of(1_798_070_400), "2026-12");
}

#[test]
fn the_help_text_is_the_manual_sections_that_match() {
    let m = manual_excerpt("how do I punch in on a loop", MANUAL_BUDGET);
    assert!(!m.is_empty());
    assert!(m.len() <= MANUAL_BUDGET);
    assert!(m.to_lowercase().contains("punch"));
    assert!(manual_excerpt("the and how", MANUAL_BUDGET).is_empty());
}

#[test]
fn agents_show_only_when_installed_and_are_suggested_without_keys() {
    let d = tmpdir("assist-ui-agent");
    let bin = d.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let prog = bin.join("fake-agent");
    std::fs::write(&prog, "#!/bin/sh\necho OK\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&prog, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut a = AssistUi::new();
    a.dir = d.join("assist");
    a.models = ModelList::parse(&format!(
        "schema = 1\n[defaults]\nmix = \"API\"\n\n[[model]]\nname = \"API\"\nprovider = \"anthropic\"\nmodel_id = \"claude-sonnet-5-5\"\nkey_file = \"{0}/none.key\"\n\n[[model]]\nname = \"Gone\"\nprovider = \"agent-cli\"\nprogram = \"{0}/bin/missing-agent\"\n\n[[model]]\nname = \"Here\"\nprovider = \"agent-cli\"\nprogram = \"{1}\"\n",
        d.display(),
        prog.display()
    ))
    .unwrap();
    a.refresh_usable();
    let names: Vec<&str> = a
        .shown_models()
        .iter()
        .map(|&i| a.models.models[i].name.as_str())
        .collect();
    assert_eq!(names, ["API", "Here"], "a missing program is not shown");
    assert_eq!(a.agent_suggestion().map(|m| m.name.as_str()), Some("Here"));
    assert_eq!(a.model_for("mix").map(|m| m.name.as_str()), Some("Here"));
    // A key file makes the API model the one used.
    std::fs::write(d.join("none.key"), "sk-test\n").unwrap();
    assert!(a.agent_suggestion().is_none());
}

#[test]
fn settings_off_stay_out_of_settings_json() {
    let s = crate::devices::Settings::default();
    let j = serde_json::to_string(&s).unwrap();
    assert!(!j.contains("assist"), "{j}");
}
