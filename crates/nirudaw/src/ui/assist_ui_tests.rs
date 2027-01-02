//! 1.6.0 ui: ASSIST's UI state against the mock provider.
use super::*;
use crate::assist::cards::Cards;
use crate::ui::edit_tests::{demo, tmpdir};
use std::sync::Mutex;

/// A mix recipe: two relative proposals, then a closing answer (the
/// tool loop sends the tool results back in between).
const FIXTURE: &str = r#"{"schema_version": 1, "model": "mock", "replies": [
 {"text": "The drone masks the melody around 200 Hz.",
  "tool_calls": [
   {"id": "c1", "name": "propose_ops", "arguments":
     {"schema_version": 1, "reason": "The drone sits on top of the melody: down 3 dB.",
      "ops": [{"op": "change_volume", "track": 1, "delta_db": -3.0}]}},
   {"id": "c2", "name": "propose_ops", "arguments":
     {"schema_version": 1, "reason": "Move the melody a little left.",
      "ops": [{"op": "set_pan", "track": 2, "pan": -0.2}]}}
  ],
  "usage": {"input_tokens": 900, "output_tokens": 120}},
 {"text": "Two changes are in the cards.",
  "usage": {"input_tokens": 1000, "output_tokens": 20}}
]}"#;

/// An ASSIST on `level` whose only model is the mock (help and mix).
fn on(name: &str, level: Level) -> (AssistUi, crate::ui::edit_tests::Fx, PathBuf) {
    on_with(name, level, "")
}

fn on_with(
    name: &str,
    level: Level,
    extra: &str,
) -> (AssistUi, crate::ui::edit_tests::Fx, PathBuf) {
    let d = tmpdir(name);
    let fx = demo(&d);
    let fixture = d.join("fixture.json");
    std::fs::write(&fixture, FIXTURE).unwrap();
    let mut a = AssistUi::new();
    a.dir = d.join("assist");
    a.settings.enabled = true;
    a.settings.level = level;
    a.models = ModelList::parse(&format!(
        "schema = 1\n[defaults]\nhelp = \"Mock\"\nmix = \"Mock\"\n\n[[model]]\nname = \"Mock\"\nprovider = \"mock\"\nfixture = \"{}\"\ntools = true\nprice_in = 3.0\nprice_out = 15.0\n{extra}",
        fixture.display()
    ))
    .unwrap();
    a.refresh_usable();
    let (r, _) = recipes::load_all(None);
    a.recipes = r;
    a.loaded = true;
    (a, fx, d)
}

/// The engine's answer to propose_ops, for tests: the calls are kept.
/// The tool calls a test saw: (name, arguments).
type Seen = Arc<Mutex<Vec<(String, Value)>>>;

fn recording_tool() -> (ToolFn, Seen) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let f: ToolFn = Arc::new(move |name: &str, args: &Value| {
        let mut g = s2.lock().unwrap();
        g.push((name.to_string(), args.clone()));
        Ok(serde_json::json!({"card": g.len(), "ops": 1, "state": "pending"}))
    });
    (f, seen)
}

/// Wait (at most 5 s) for the answer.
fn answered(a: &mut AssistUi, p: &Project, inbox: &Inbox) -> Vec<Out> {
    let st = crate::ipc::Status::default();
    let t = Instant::now();
    let mut outs = Vec::new();
    while a.waiting().is_some() && t.elapsed() < Duration::from_secs(5) {
        outs.extend(a.poll(p, &st, inbox).1);
        std::thread::sleep(Duration::from_millis(5));
    }
    outs
}

/// The engine's cards for two proposals on the demo project.
fn inbox(p: &Project) -> Inbox {
    let mut cards = Cards::default();
    for (reason, ops) in [
        (
            "Down 3 dB.",
            r#"[{"op": "change_volume", "track": 1, "delta_db": -3.0}]"#,
        ),
        (
            "A little left.",
            r#"[{"op": "set_pan", "track": 2, "pan": -0.2}]"#,
        ),
    ] {
        let prop = Proposal::parse(&format!(
            r#"{{"schema_version": 1, "reason": "{reason}", "ops": {ops}}}"#
        ))
        .unwrap();
        cards.add(p, prop, "assist", "Mock");
    }
    Inbox {
        cards: cards.list,
        ..Default::default()
    }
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
    assert!(a.send(&Inbox::default()).is_empty());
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
    assert!(
        SYSTEM.contains("delta_db") && SYSTEM.contains("Read the current values"),
        "relative changes are asked for"
    );
    assert!(p.text.contains("FROM THE NIRUDAW MANUAL"));
    assert!(p.text.contains("how do I record a loop"));
    // Numbers only: no track or project names leave by default (1.19:
    // looked for in the project's part; the manual's own words, such as
    // SAMPLE MY INSTRUMENT's DRONE / TEXTURE kind, may say DRONE).
    let project = p
        .text
        .split_once("THE PROJECT (JSON):")
        .map(|(_, r)| r)
        .expect("the project part");
    assert!(!project.contains("DRONE"), "a track name was in the text");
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
fn a_recipe_runs_the_tool_loop_and_its_proposals_go_to_the_engine() {
    let (mut a, fx, _d) = on("assist-ui-step", Level::Step);
    let (tool, seen) = recording_tool();
    a.tool = Some(tool);
    let i = a.recipes.iter().position(|r| r.id == "mix-check").unwrap();
    let id = a.recipes[i].id.clone();
    a.prepare(Kind::Recipe(id, Output::Actions), "darker", &fx.p)
        .unwrap();
    assert!(!a.prepared.as_ref().unwrap().ex.tools.is_empty());
    assert!(a.prepared.as_ref().unwrap().text.contains("darker"));
    assert!(a.send(&Inbox::default()).is_empty());
    let outs = answered(&mut a, &fx.p, &Inbox::default());
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls.len(), 2, "{:?}", a.chat);
    assert!(calls.iter().all(|(n, _)| n == "propose_ops"));
    assert_eq!(calls[0].1["ops"][0]["op"], "change_volume");
    assert_eq!(a.page, Page::Cards);
    assert!(outs.contains(&cmd(AssistCmd::Cards)), "{outs:?}");
    assert!(a
        .chat
        .iter()
        .any(|l| l.who == Who::Assist && l.text.contains("cards")));
    // The mock is not a paid model: nothing is counted.
    assert_eq!(a.spend.usd, 0.0);
}

#[test]
fn every_turn_of_a_paid_request_is_counted() {
    let d = tmpdir("assist-ui-paid");
    let entry = ModelList::parse(
        "schema = 1\n[[model]]\nname = \"API\"\nprovider = \"anthropic\"\nmodel_id = \"x\"\ntools = true\nprice_in = 3.0\nprice_out = 15.0\n",
    )
    .unwrap()
    .models
    .remove(0);
    let settings = AssistSettings {
        enabled: true,
        level: Level::Step,
        ..Default::default()
    };
    let caps = entry.caps;
    let mut ex = Exchange::new("mix", SYSTEM).user("mix it");
    ex.tools = assist::tools::specs();
    let ledger = niruai::Ledger::open(&d);
    let mut tool = |_: &str, _: &Value| Ok(serde_json::json!({"card": 1}));
    let a = request::request_with(&settings, &entry, ex, &ledger, &mut tool, || {
        Ok(Box::new(niruai::MockProvider::new(
            "API",
            caps,
            niruai::Fixture::parse(FIXTURE).unwrap(),
        )))
    })
    .unwrap();
    assert_eq!(a.steps.len(), 2);
    // Two turns: 900 + 1000 tokens in, 120 + 20 out, at $3 and $15.
    let want = (1900.0 * 3.0 + 140.0 * 15.0) / 1e6;
    assert!(
        (a.reply.cost.unwrap() - want).abs() < 1e-9,
        "{:?}",
        a.reply.cost
    );
    let month = niruai::ledger::this_month();
    assert!((ledger.total(&month) - want).abs() < 1e-9);
    // Past the cap: refused before the adapter is made.
    let capped = AssistSettings {
        monthly_cap: Some(want),
        ..settings
    };
    let mut ex = Exchange::new("mix", SYSTEM).user("again");
    ex.tools = assist::tools::specs();
    let r = request::request_with(&capped, &entry, ex, &ledger, &mut tool, || {
        panic!("no adapter may be made past the cap")
    });
    assert!(r.is_err());
}

#[test]
fn cards_are_the_engines_apply_skip_undo_and_user_mix_go_to_it() {
    let (mut a, fx, _d) = on("assist-ui-cards", Level::Step);
    let mut ib = inbox(&fx.p);
    let (c1, c2) = (ib.cards[0].id, ib.cards[1].id);
    assert_eq!(a.apply(c1), vec![cmd(AssistCmd::Apply { card: c1 })]);
    assert_eq!(a.skip(c2), vec![cmd(AssistCmd::Dismiss { card: c2 })]);
    assert_eq!(a.undo(c1), vec![cmd(AssistCmd::Undo { card: c1 })]);
    // FULL's apply-all is not offered on STEP.
    assert!(a.apply_all().is_empty());
    a.settings.level = Level::Full;
    assert_eq!(a.apply_all(), vec![cmd(AssistCmd::ApplyAll)]);
    // USER MIX and back to the newest AI version file.
    assert_eq!(a.user_mix(), vec![cmd(AssistCmd::UserMix)]);
    assert!(a.on_user_mix);
    ib.cards[0].state = CardState::Applied;
    ib.cards[0].version = Some("ai-mix-1-20261224-150000.json".into());
    ib.cards[1].state = CardState::Applied;
    ib.cards[1].version = Some("ai-mix-1-20261224-150100.json".into());
    assert!(a.ai_mix(&ib).is_empty(), "no AI version yet");
    ib.ai_mix = Some(1);
    assert_eq!(a.ai_mix(&ib), vec![cmd(AssistCmd::AiMix)]);
    assert!(!a.on_user_mix);
    // An applied card is not heard as B again.
    assert!(a.ab(c1, &ib, &fx.p).is_empty());
}

#[test]
fn ab_is_level_matched_once_both_sides_were_measured() {
    let (mut a, fx, _d) = on("assist-ui-ab", Level::Step);
    let ib = inbox(&fx.p);
    let id = ib.cards[0].id;
    let mut st = crate::ipc::Status {
        playing: true,
        lufs_s: -14.0,
        ..Default::default()
    };
    // B heard (unmatched first): one plain batch, the card itself.
    let v = a.ab(id, &ib, &fx.p);
    assert!(matches!(&v[0], Out::Op(Op::Batch { ops }) if ops.len() == 1));
    assert!(a.comparing(id));
    // A was not measured yet: B is measured, then A, then B matched.
    let long_ago = Instant::now() - Duration::from_secs(4);
    st.lufs_s = -16.0;
    a.ab[0].since = Some(long_ago);
    a.poll(&fx.p, &st, &ib);
    assert_eq!(a.ab[0].lufs_b, Some(-16.0));
    assert_eq!(
        a.ab(id, &ib, &fx.p),
        vec![Out::Send(ToEngine::UndoSteps { steps: -1 })],
        "back to A"
    );
    st.lufs_s = -14.0;
    a.ab[0].since = Some(long_ago);
    a.poll(&fx.p, &st, &ib);
    assert_eq!(a.ab[0].trim_db, Some(2.0));
    // B again: the change and the master trim up 2 dB.
    let v = a.ab(id, &ib, &fx.p);
    match &v[0] {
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
    // APPLY takes B back first, so the trim does not stay, then the
    // engine applies the card into the AI version.
    let v = a.apply(id);
    assert_eq!(
        v,
        vec![
            Out::Send(ToEngine::UndoSteps { steps: -1 }),
            cmd(AssistCmd::Apply { card: id })
        ]
    );
    // Closing the panel while hearing B goes back to A.
    let other = ib.cards[1].id;
    a.ab(other, &ib, &fx.p);
    assert_eq!(a.end_compare().len(), 1);
    assert!(!a.comparing(other));
}

#[test]
fn a_proposal_written_as_text_goes_to_the_engine_once() {
    let (mut a, _fx, _d) = on("assist-ui-text", Level::Step);
    let ans = Answer {
        reply: niruai::Reply {
            text: r#"Here: {"schema_version": 1, "reason": "x", "ops": [{"op": "change_volume", "track": 1, "delta_db": -2}]}"#.into(),
            ..Default::default()
        },
        steps: Vec::new(),
        via_mcp: true,
    };
    let kind = Kind::Recipe("mix-check".into(), Output::Actions);
    let outs = a.answer(
        kind.clone(),
        "Agent",
        true,
        Duration::ZERO,
        Ok(ans.clone()),
        false,
    );
    let tools: Vec<&Out> = outs
        .iter()
        .filter(|o| {
            matches!(o, Out::Send(ToEngine::Assist { cmd: AssistCmd::Tool { name, source, .. } }) if name == "propose_ops" && source == "assist")
        })
        .collect();
    assert_eq!(tools.len(), 1, "{outs:?}");
    // The agent already proposed through MCP: the text is not sent again.
    let outs = a.answer(kind, "Agent", true, Duration::ZERO, Ok(ans), true);
    assert!(!outs.iter().any(|o| matches!(
        o,
        Out::Send(ToEngine::Assist {
            cmd: AssistCmd::Tool { .. }
        })
    )));
    assert_eq!(a.page, Page::Cards);
}

#[test]
fn the_monthly_cap_stops_a_request_before_it_is_sent() {
    let (mut a, fx, _d) = on_with(
        "assist-ui-cap",
        Level::Step,
        "\n[[model]]\nname = \"API\"\nprovider = \"anthropic\"\nmodel_id = \"x\"\ntools = true\nprice_in = 3.0\nprice_out = 15.0\n",
    );
    a.models.set_default("help", "API");
    a.settings.monthly_cap = Some(1.0);
    niruai::Ledger::open(&a.dir)
        .record(&niruai::ledger::this_month(), 0.999, "Mock", "mix")
        .unwrap();
    a.refresh_spend();
    assert!((a.spend.usd - 0.999).abs() < 1e-9);
    a.prepare(Kind::Ask, "how do I loop", &fx.p).unwrap();
    assert!(a.blocked().is_some());
    let v = a.send(&Inbox::default());
    assert!(matches!(&v[0], Out::Say(s, true) if s.contains("cap")));
    assert!(a.waiting().is_none(), "nothing was sent");
    assert!(a.prepared.is_some(), "the preview stays");
}

#[test]
fn test_this_model_uses_the_probe() {
    let (mut a, fx, _d) = on("assist-ui-test", Level::Step);
    let fixture = a.dir.parent().unwrap().join("probe.json");
    std::fs::write(
        &fixture,
        r#"{"schema_version": 1, "replies": [{"text": "READY"}]}"#,
    )
    .unwrap();
    a.models.models[0].provider = niruai::Provider::Mock {
        fixture: fixture.clone(),
    };
    a.test_model();
    let t = Instant::now();
    while a.waiting().is_some() && t.elapsed() < Duration::from_secs(5) {
        a.poll(&fx.p, &Default::default(), &Inbox::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(a.test_line.contains("OK in"), "{}", a.test_line);
    assert!(a.test_line.contains("READY"), "{}", a.test_line);
}

#[test]
fn recipes_can_be_edited_and_added() {
    let (a, _fx, d) = on("assist-ui-recipes", Level::Step);
    let user = d.join("recipes");
    let i = a.recipes.iter().position(|r| r.id == "mix-check").unwrap();
    let f = a.recipe_file(i, &user).unwrap();
    assert_eq!(f, user.join("mix-check.recipe"));
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains("propose_ops"), "the built-in is copied");
    // Edited by the user: kept as it is the next time.
    std::fs::write(&f, text.replace("three to five", "two")).unwrap();
    a.recipe_file(i, &user).unwrap();
    assert!(std::fs::read_to_string(&f).unwrap().contains("two"));
    let n = a.new_recipe(&user).unwrap();
    let n2 = a.new_recipe(&user).unwrap();
    assert_ne!(n, n2, "a new one never replaces another");
    let r = Recipe::parse(
        "my-recipe",
        &std::fs::read_to_string(&n).unwrap(),
        recipes::Source::User,
    )
    .unwrap();
    assert_eq!(r.output, Output::Actions);
    assert_eq!(r.variables, ["goal"]);
}

#[test]
fn an_audio_excerpt_is_attached_only_when_approved_and_only_for_audio_models() {
    let (mut a, fx, d) = on_with(
        "assist-ui-audio",
        Level::Step,
        "\n[[model]]\nname = \"Ears\"\nprovider = \"mock\"\nfixture = \"x.json\"\ntools = true\naudio_in = true\n",
    );
    // Without audio: the button refuses.
    a.prepare(Kind::Ask, "how do I loop", &fx.p).unwrap();
    let v = a.toggle_audio(&fx.p, &d);
    assert!(matches!(&v[0], Out::Say(s, true) if s.contains("no audio")));
    assert!(a.prepared.as_ref().unwrap().audio.is_none());
    // An audio model: attached on approval, with its size in the preview.
    a.set_default("help", "Ears");
    a.prepared = None;
    a.prepare(Kind::Ask, "how do I loop", &fx.p).unwrap();
    let before = a.prepared.as_ref().unwrap().bytes;
    assert!(a.toggle_audio(&fx.p, &d).is_empty());
    let p = a.prepared.clone().unwrap();
    assert!(p
        .audio
        .as_deref()
        .is_some_and(|s| s.contains("audio excerpt")));
    assert!(p.bytes > before + 10_000, "{} vs {before}", p.bytes);
    assert!(p.text.contains("[ATTACHED: audio/wav"));
    assert!(p.ex.needs().audio_in);
    // And off again: nothing attached.
    a.toggle_audio(&fx.p, &d);
    let p = a.prepared.clone().unwrap();
    assert!(p.audio.is_none());
    assert_eq!(p.bytes, before);
    assert!(!p.ex.needs().audio_in);
}

#[test]
fn a_card_shows_what_the_re_measurement_found() {
    let d = tmpdir("assist-ui-change");
    let fx = demo(&d);
    let mut c = inbox(&fx.p).cards.remove(0);
    assert!(change_text(&c, &fx.p).is_none());
    c.change = Some(serde_json::json!({"lufs": -1.2, "true_peak": -0.8,
        "masking": [{"a": 1, "b": 2, "band": "mid", "before": 6.0, "after": 2.1}]}));
    let t = change_text(&c, &fx.p).unwrap();
    assert!(t.starts_with("-1.2 LU, peak -0.8 dB"), "{t}");
    assert!(t.contains("6.0 > 2.1 dB"), "{t}");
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
fn an_agent_the_panel_starts_proposes_into_the_panel() {
    let cmd = request::panel_mcp_command("Claude Code");
    assert_eq!(cmd[1], "mcp");
    assert_eq!(&cmd[2..], ["--model", "Claude Code", "--source", "assist"]);
}

#[test]
fn settings_off_stay_out_of_settings_json() {
    let s = crate::devices::Settings::default();
    let j = serde_json::to_string(&s).unwrap();
    assert!(!j.contains("assist"), "{j}");
}
