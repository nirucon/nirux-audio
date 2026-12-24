use super::tools::{Planned, Proposal};
use super::*;
use crate::model::{Project, Track, TrackKind};
use std::sync::Arc;

fn project() -> Project {
    let mut p = Project::new("Test");
    for (name, kind) in [
        ("Vox", TrackKind::Audio),
        ("Bass", TrackKind::Audio),
        ("Verb", TrackKind::Bus),
    ] {
        let id = p.new_id();
        p.tracks.push(Arc::new(Track::new(id, name, kind)));
    }
    p
}

fn mock_entry(dir: &std::path::Path, script: &str) -> ModelEntry {
    let f = dir.join("mock.json");
    std::fs::write(&f, script).unwrap();
    ModelEntry {
        name: "Mock".into(),
        provider: Provider::Mock { fixture: f },
        model_id: String::new(),
        key_file: None,
        base_url: String::new(),
        caps: Caps {
            text: true,
            tools: true,
            ..Caps::default()
        },
        max_tokens: 4000,
    }
}

#[test]
fn off_and_manual_never_reach_a_provider() {
    let d = std::env::temp_dir().join(format!("nirudaw-assist-off-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let e = mock_entry(&d, r#"{"schema_version":1,"replies":[{"text":"hello"}]}"#);
    let ex = Exchange::new("help", "s").user("q");
    let before = niruai::net::calls();
    let off = AssistSettings::default();
    assert!(!off.enabled && off.level == Level::Manual && off.is_default());
    assert_eq!(send(&off, &e, &ex).unwrap_err().kind, ErrorKind::Off);
    let manual = AssistSettings {
        enabled: true,
        ..AssistSettings::default()
    };
    assert_eq!(send(&manual, &e, &ex).unwrap_err().kind, ErrorKind::Off);
    // An API model while off: refused before any key is read or curl runs.
    let api = ModelEntry {
        provider: Provider::Anthropic,
        model_id: "m".into(),
        key_file: Some("/nonexistent/key".into()),
        ..e.clone()
    };
    assert_eq!(send(&off, &api, &ex).unwrap_err().kind, ErrorKind::Off);
    assert_eq!(niruai::net::calls(), before);
    // STEP with the mock answers, still with no network call.
    let step = AssistSettings {
        enabled: true,
        level: Level::Step,
        ..AssistSettings::default()
    };
    assert_eq!(send(&step, &e, &ex).unwrap().text, "hello");
    assert_eq!(niruai::net::calls(), before);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn settings_without_assist_stay_as_they_were() {
    let s = crate::devices::Settings::default();
    let text = serde_json::to_string(&s).unwrap();
    assert!(!text.contains("assist"), "{text}");
    let old: crate::devices::Settings = serde_json::from_str("{}").unwrap();
    assert!(old.assist.is_default());
    let on: AssistSettings =
        serde_json::from_str(r#"{"enabled":true,"level":"full","allow":["names"]}"#).unwrap();
    assert!(on.active());
    assert_eq!(
        on.scopes(&[Scope::Lyrics]),
        vec![Scope::Numbers, Scope::Names, Scope::Lyrics]
    );
}

#[test]
fn the_privacy_gate_sends_numbers_only_by_default() {
    let mut p = project();
    p.name = "Secret Song".into();
    let caps = Caps {
        price_in: Some(3.0),
        price_out: Some(15.0),
        ..Caps::default()
    };
    let o = outgoing(&[Scope::Numbers], &p, &caps);
    assert!(
        !o.text.contains("Vox") && !o.text.contains("Secret Song"),
        "{}",
        o.text
    );
    assert!(o.text.contains("volume_db"));
    assert_eq!(o.bytes, o.text.len());
    assert!(o.preview_text.contains("no names") && o.preview_text.contains("no audio"));
    assert!(o.est_cost.unwrap() > 0.0);
    let named = outgoing(&[Scope::Numbers, Scope::Names], &p, &Caps::default());
    assert!(named.text.contains("Vox") && named.text.contains("Secret Song"));
    assert_eq!(named.est_cost, None);
}

#[test]
fn proposals_are_validated_and_mapped_through_the_allow_list() {
    let p = project();
    let (vox, bass, verb) = (p.tracks[0].id, p.tracks[1].id, p.tracks[2].id);
    let good = format!(
        r#"{{"schema_version":1,"reason":"vocal up, bass to the verb","ops":[
        {{"op":"set_volume","track":{vox},"db":1.5}},
        {{"op":"set_pan","track":{bass},"pan":-0.2}},
        {{"op":"add_send","track":{vox},"to":{verb},"db":-12}},
        {{"op":"add_plugin","track":{vox},"plugin":"nirueq"}},
        {{"op":"set_master_ceiling","db":-1}}]}}"#
    );
    let prop = Proposal::parse(&good).unwrap();
    let plan = prop.plan(&p).unwrap();
    assert_eq!(plan.len(), 5);
    let mut q = p.clone();
    for step in &plan {
        let Planned::Op(op) = step else { panic!() };
        crate::ops::apply(&mut q, op).unwrap();
    }
    assert_eq!(q.tracks[0].volume_db, 1.5);
    assert_eq!(q.tracks[0].sends.len(), 1);
    assert_eq!(q.master.ceiling_db, -1.0);
    // Unknown ops, unknown fields, other versions: not even read.
    for bad in [
        r#"{"schema_version":1,"reason":"","ops":[{"op":"delete_project"}]}"#.to_string(),
        r#"{"schema_version":1,"reason":"","ops":[{"op":"set_mute","track":1,"on":true,"x":1}]}"#
            .into(),
        r#"{"schema_version":2,"reason":"","ops":[]}"#.into(),
        r#"{"schema_version":1,"reason":"","ops":[],"extra":true}"#.into(),
        r#"{"schema_version":1,"reason":"","ops":[{"op":"set_volume","track":"1","db":0}]}"#.into(),
        "not json".into(),
    ] {
        assert!(Proposal::parse(&bad).is_err(), "{bad}");
    }
    // Read but invalid for this project.
    let invalid = format!(
        r#"{{"schema_version":1,"reason":"","ops":[
        {{"op":"set_volume","track":999,"db":0}},
        {{"op":"set_volume","track":{vox},"db":40}},
        {{"op":"add_send","track":{vox},"to":{bass},"db":0}},
        {{"op":"add_plugin","track":{vox},"plugin":"nirusynth"}},
        {{"op":"add_plugin","track":{vox},"plugin":"nosuch"}},
        {{"op":"remove_plugin","slot":12345}},
        {{"op":"set_master_ceiling","db":3}}]}}"#
    );
    let errs = Proposal::parse(&invalid).unwrap().plan(&p).unwrap_err();
    assert_eq!(errs.len(), 7, "{errs:?}");
    assert!(
        Proposal::parse(r#"{"schema_version":1,"reason":"","ops":[]}"#)
            .unwrap()
            .plan(&p)
            .is_err()
    );
}

#[test]
fn proposals_survive_fuzzing() {
    // Random mutations of a valid proposal never panic; whatever parses
    // either validates or reports errors.
    let p = project();
    let base = format!(
        r#"{{"schema_version":1,"reason":"r","ops":[{{"op":"set_volume","track":{},"db":-3}},{{"op":"set_send","track":{},"index":0,"db":-6}}]}}"#,
        p.tracks[0].id, p.tracks[1].id
    );
    let bytes = base.as_bytes();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let alphabet = b"{}[]\":,0123456789-.eE truefalsnul_abcdefghijklmnopqrstuvwxyz";
    for _ in 0..3000 {
        let mut b = bytes.to_vec();
        for _ in 0..(next() % 4 + 1) {
            let i = (next() as usize) % b.len();
            match next() % 3 {
                0 => b[i] = alphabet[(next() as usize) % alphabet.len()],
                1 => {
                    b.remove(i);
                }
                _ => b.insert(i, alphabet[(next() as usize) % alphabet.len()]),
            }
        }
        let text = String::from_utf8_lossy(&b);
        if let Ok(prop) = Proposal::parse(&text) {
            let _ = prop.plan(&p);
        }
    }
}

#[test]
fn recipes_load_and_fill() {
    let (all, errors) = recipes::load_all(None);
    assert!(errors.is_empty(), "{errors:?}");
    let mix = all.iter().find(|r| r.id == "mix-check").unwrap();
    assert_eq!(mix.output, recipes::Output::Actions);
    assert_eq!(mix.scope, vec![Scope::Numbers]);
    assert!(mix.fill(&[("goal", "darker")]).contains("goal: darker"));
    let d = std::env::temp_dir().join(format!("nirudaw-recipes-{}", std::process::id()));
    std::fs::create_dir_all(d.join("assist/recipes")).unwrap();
    std::fs::write(
        d.join("assist/recipes/mix-check.recipe"),
        "name = \"My check\"\nscope = \"names, lyrics\"\ntask = \"master\"\noutput = \"advice\"\n---\nMine.\n",
    )
    .unwrap();
    std::fs::write(d.join("assist/recipes/broken.recipe"), "no header line\n").unwrap();
    let (all, errors) = recipes::load_all(Some(&d));
    let mine = all.iter().find(|r| r.id == "mix-check").unwrap();
    assert_eq!(mine.name, "My check");
    assert_eq!(mine.source, recipes::Source::Project);
    assert_eq!(
        mine.scope,
        vec![Scope::Numbers, Scope::Names, Scope::Lyrics]
    );
    assert_eq!(errors.len(), 1);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_shipped_model_list_is_data() {
    let l = niruai::ModelList::parse(DEFAULT_MODELS).unwrap();
    assert_eq!(l.default_for("help").unwrap().model_id, "claude-haiku-5-5");
    assert_eq!(l.default_for("mix").unwrap().model_id, "claude-sonnet-5-5");
    assert!(l.models.iter().any(|m| m.provider.is_subscription()));
}

#[test]
fn the_mcp_server_lists_the_tools() {
    let init = mcp::handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#).unwrap();
    let v: serde_json::Value = serde_json::from_str(&init).unwrap();
    assert_eq!(v["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(v["result"]["serverInfo"]["name"], "nirudaw");
    assert!(mcp::handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    let list = mcp::handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap();
    let v: serde_json::Value = serde_json::from_str(&list).unwrap();
    let names: Vec<&str> = v["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, tools::TOOL_NAMES);
    for t in v["result"]["tools"].as_array().unwrap() {
        assert_eq!(t["inputSchema"]["type"], "object", "{t}");
    }
    let bad = mcp::handle(r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#).unwrap();
    assert!(bad.contains("-32601"));
    assert!(mcp::handle("garbage").unwrap().contains("-32700"));
}
