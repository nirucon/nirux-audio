use crate::json;
use crate::*;
use std::path::Path;

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("niruai-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const LIST: &str = r#"# The model list.
schema = 1

[defaults]
help = "Claude Haiku 5.5"
mix = "Claude Sonnet 5.5"

[[model]]
name = "Claude Sonnet 5.5"
provider = "anthropic"
model_id = "claude-sonnet-5-5"   # an id, kept as data
key_file = "~/.config/nirudaw/assist/anthropic.key"
tools = true
image_in = true
context = 200_000
price_in = 3
price_out = 15

[[model]]
name = "Claude Haiku 5.5"
provider = "anthropic"
model_id = "claude-haiku-5-5"
key_file = "keys/a.key"
tools = true

[[model]]
name = "OpenCode \"DeepSeek\""
provider = "agent-cli"
program = "opencode"
model_id = "deepseek/deepseek-chat"
tools = true

[[model]]
name = "Local"
provider = "openai-compatible"
model_id = "qwen"
base_url = "http://127.0.0.1:11434/v1/"

[future]
something = "a newer build's key"
"#;

#[test]
fn the_model_list_reads_and_round_trips() {
    let l = ModelList::parse(LIST).unwrap();
    assert_eq!(l.models.len(), 4);
    let s = l.get("Claude Sonnet 5.5").unwrap();
    assert_eq!(s.provider, Provider::Anthropic);
    assert_eq!(s.model_id, "claude-sonnet-5-5");
    assert_eq!(s.caps.context, 200_000);
    assert!(s.caps.tools && s.caps.image_in && !s.caps.audio_in && s.caps.text);
    assert_eq!(s.caps.price_out, Some(15.0));
    let o = l.get("OpenCode \"DeepSeek\"").unwrap();
    assert_eq!(
        o.provider,
        Provider::AgentCli {
            program: CliProgram::OpenCode
        }
    );
    assert!(o.provider.is_subscription());
    assert_eq!(l.default_for("help").unwrap().name, "Claude Haiku 5.5");
    assert_eq!(l.default_for("master").unwrap().name, "Claude Sonnet 5.5");
    let again = ModelList::parse(&l.to_toml()).unwrap();
    assert_eq!(again, l);
    // Through a file.
    let d = tmpdir("list");
    let p = d.join("assist/models.toml");
    assert_eq!(ModelList::load(&p).unwrap(), ModelList::default());
    l.save(&p).unwrap();
    assert_eq!(ModelList::load(&p).unwrap(), l);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn bad_model_lists_are_refused() {
    assert!(ModelList::parse("[[model]]\nprovider = \"anthropic\"\n").is_err());
    assert!(ModelList::parse("[[model]]\nname = \"x\"\nprovider = \"skynet\"\n").is_err());
    assert!(ModelList::parse("[[model]]\nname = \"x\"\nprovider = \"agent-cli\"\n").is_err());
    assert!(ModelList::parse("schema = 99\n").is_err());
    assert!(ModelList::parse("[[model]]\nname = \"x\nprovider = \"mock\"\n").is_err());
    let two = "[[model]]\nname = \"a\"\nprovider = \"openai\"\n[[model]]\nname = \"a\"\nprovider = \"openai\"\n";
    assert!(ModelList::parse(two).is_err());
}

#[test]
fn keys_come_only_from_private_files() {
    use std::os::unix::fs::PermissionsExt;
    let d = tmpdir("keys");
    std::fs::create_dir_all(d.join("keys")).unwrap();
    let k = d.join("keys/a.key");
    std::fs::write(&k, "sk-test-SECRET\n").unwrap();
    std::fs::set_permissions(&k, std::fs::Permissions::from_mode(0o644)).unwrap();
    let l = ModelList::parse(LIST).unwrap();
    let h = l.get("Claude Haiku 5.5").unwrap();
    let e = h.api_config(&d).unwrap_err();
    assert!(e.contains("chmod 600") && !e.contains("SECRET"), "{e}");
    std::fs::set_permissions(&k, std::fs::Permissions::from_mode(0o600)).unwrap();
    let c = h.api_config(&d).unwrap();
    assert_eq!(c.api_key, "sk-test-SECRET");
    assert_eq!(c.base_url, "https://api.anthropic.com");
    assert!(!format!("{c:?}").contains("SECRET"));
    assert!(h.has_key(&d));
    // A local server needs no key; its URL is cleaned.
    let local = l.get("Local").unwrap().api_config(&d).unwrap();
    assert_eq!(local.api_key, "");
    assert_eq!(local.base_url, "http://127.0.0.1:11434/v1");
    // An agent is not an API model.
    assert!(l
        .get("OpenCode \"DeepSeek\"")
        .unwrap()
        .api_config(&d)
        .is_err());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn agents_are_found_by_their_program_only() {
    let d = tmpdir("find");
    let bin = d.join("fakeagent");
    std::fs::write(&bin, "#!/bin/sh\n").unwrap();
    assert!(models::find_program(bin.to_str().unwrap()).is_none());
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        models::find_program(bin.to_str().unwrap()),
        Some(bin.clone())
    );
    let e = ModelEntry {
        name: "x".into(),
        provider: Provider::AgentCli {
            program: CliProgram::Other(bin.display().to_string()),
        },
        model_id: String::new(),
        key_file: None,
        base_url: String::new(),
        caps: Caps::default(),
        max_tokens: 4000,
    };
    assert!(e.available());
    let gone = ModelEntry {
        provider: Provider::AgentCli {
            program: CliProgram::Other("/nonexistent/agent".into()),
        },
        ..e.clone()
    };
    assert!(!gone.available());
    // With no key anywhere, an installed agent is suggested first.
    let mut l = ModelList::parse(LIST).unwrap();
    l.upsert(e);
    let s = l.suggest("help", &d).unwrap();
    assert!(s.provider.is_subscription() && s.available(), "{s:?}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_mock_answers_in_order_and_records() {
    let f = Fixture::parse(
        r#"{"schema_version":1,"model":"m","replies":[
        {"expect":"mix check","text":"Bass masks kick.","usage":{"input_tokens":1000000,"output_tokens":0},
         "tool_calls":[{"id":"c1","name":"propose_ops","arguments":{"ops":[{"op":"set_volume","track":2,"db":-3}]}}]},
        {"text":"second"}]}"#,
    )
    .unwrap();
    let caps = Caps {
        text: true,
        tools: true,
        price_in: Some(3.0),
        price_out: Some(15.0),
        ..Caps::default()
    };
    let m = MockProvider::new("mock", caps, f);
    let before = net::calls();
    let ex = Exchange::new("mix", "You help with mixes.").user("run the mix check");
    assert_eq!(ex.schema_version, SCHEMA_VERSION);
    let r = m.send(&ex).unwrap();
    assert_eq!(r.text, "Bass masks kick.");
    assert_eq!(r.tool_calls[0].name, "propose_ops");
    assert_eq!(
        r.tool_calls[0].arguments.to_json(),
        r#"{"ops":[{"op":"set_volume","track":2,"db":-3}]}"#
    );
    assert_eq!(r.cost, Some(3.0));
    assert_eq!(m.send(&ex).unwrap().text, "second");
    assert!(m.send(&ex).is_err());
    assert_eq!(m.sent().len(), 3);
    assert_eq!(net::calls(), before, "the mock never calls the network");
    // A request that does not match the script.
    let f = Fixture::parse(r#"{"schema_version":1,"replies":[{"expect":"master","text":"x"}]}"#)
        .unwrap();
    let m = MockProvider::new("mock", caps, f);
    assert!(m.send(&ex).is_err());
    assert!(Fixture::parse(r#"{"schema_version":2,"replies":[]}"#).is_err());
}

#[test]
fn capabilities_are_negotiated() {
    let mut ex = Exchange::new("mix", "s").user("u");
    let plain = Caps {
        text: true,
        ..Caps::default()
    };
    assert!(plain.missing(&ex.needs()).is_empty());
    ex.tools.push(ToolSpec {
        name: "read_project".into(),
        description: "d".into(),
        input_schema: "{}".into(),
    });
    assert_eq!(plain.missing(&ex.needs()), vec!["tools"]);
    assert!(ex.outgoing_bytes() > 0);
}

#[test]
fn google_and_mistral_requests() {
    let c = ApiConfig {
        provider: Api::Google,
        model: "gemini-x".into(),
        api_key: "SECRET".into(),
        base_url: Api::Google.default_base_url().unwrap().into(),
        max_tokens: 1000,
    };
    let r = http::build_request(&c, "hi \"there\"");
    assert!(r.url.ends_with("/models/gemini-x:generateContent"));
    assert!(!r.body.contains("SECRET"));
    let b = json::parse(&r.body).unwrap();
    assert_eq!(
        b.get("contents")
            .and_then(|c| c.at(0))
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.at(0))
            .and_then(|p| p.get("text"))
            .and_then(json::Value::as_str),
        Some("hi \"there\"")
    );
    let ans = r#"{"candidates":[{"content":{"parts":[{"text":"a"},{"text":"b"}]}}]}"#;
    assert_eq!(http::extract_text(Api::Google, 200, ans).unwrap(), "a\nb");
    let m = ApiConfig {
        provider: Api::Mistral,
        base_url: Api::Mistral.default_base_url().unwrap().into(),
        ..c
    };
    let r = http::build_request(&m, "x");
    assert_eq!(r.url, "https://api.mistral.ai/v1/chat/completions");
    assert!(r
        .headers
        .contains(&("authorization".into(), "Bearer SECRET".into())));
    let conf = http::curl_config(&r, Path::new("/b"));
    assert!(http::CURL_ARGS.iter().all(|a| !a.contains("SECRET")));
    assert!(conf.contains("Bearer SECRET"));
}

#[test]
fn json_writes_what_it_reads() {
    let t = r#"{"a":[1,2.5,true,null,"x\"y"],"b":{"c":-3}}"#;
    assert_eq!(json::parse(t).unwrap().to_json(), t);
}
