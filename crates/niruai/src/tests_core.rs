//! Tests for the provider adapters, agent programs, fetch, ledger and
//! probe (1.6.0 core). No test reaches the network: HTTP answers are
//! recorded fixtures replayed through a transport, and agent programs are
//! small shell scripts standing in for the real ones.
use crate::agent::{self, AgentClient, AgentSetup};
use crate::chat::{self, ApiClient};
use crate::exchange::{Client, ErrorKind, Exchange, Message, Reply, Role, ToolCall, ToolSpec};
use crate::fetch;
use crate::http::{Api, ApiConfig};
use crate::json::{self, Value};
use crate::ledger::{self, Ledger};
use crate::models::{Caps, CliProgram, ModelEntry, ModelList, Provider};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn tmp(tag: &str) -> std::path::PathBuf {
    let thread: String = format!("{:?}", std::thread::current().id())
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    let d = std::env::temp_dir().join(format!("niruai-core-{tag}-{}-{thread}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cfg(api: Api, key: &str) -> ApiConfig {
    ApiConfig {
        provider: api,
        model: "m-1".into(),
        api_key: key.into(),
        base_url: api
            .default_base_url()
            .unwrap_or("http://127.0.0.1:8080/v1")
            .into(),
        max_tokens: 8000,
    }
}

fn tool() -> ToolSpec {
    ToolSpec {
        name: "measure".into(),
        description: "Measure a track.".into(),
        input_schema: r#"{"$schema":"x","type":"object","additionalProperties":false,"properties":{"track":{"type":"integer"}}}"#.into(),
    }
}

/// A conversation with a tool round: user, assistant call, two results.
fn convo() -> Exchange {
    let mut ex = Exchange::new("mix", "You are a mix engineer.").user("check the mix");
    ex.tools.push(tool());
    ex.messages.push(Message {
        role: Role::Assistant,
        content: "Measuring.".into(),
        tool_call_id: None,
        attachments: Vec::new(),
        tool_calls: vec![
            ToolCall {
                id: "c1".into(),
                name: "measure".into(),
                arguments: json::parse(r#"{"track":3}"#).unwrap(),
            },
            ToolCall {
                id: "c2".into(),
                name: "measure".into(),
                arguments: json::parse(r#"{"track":4}"#).unwrap(),
            },
        ],
    });
    ex.messages.push(Message::tool_result("c1", "-14 LUFS"));
    ex.messages.push(Message::tool_result("c2", "-18 LUFS"));
    ex.budget.max_output_tokens = 1000;
    ex
}

fn body(req: &crate::Request) -> Value {
    json::parse(&req.body).expect("the body is JSON")
}

#[test]
fn anthropic_wire_format() {
    let req = chat::exchange_request(&cfg(Api::Anthropic, "k"), &convo());
    assert_eq!(req.url, "https://api.anthropic.com/v1/messages");
    let b = body(&req);
    assert_eq!(
        b.get("system").and_then(Value::as_str),
        Some("You are a mix engineer.")
    );
    // The smaller of the model's 8000 and the exchange's 1000.
    assert_eq!(b.get("max_tokens").and_then(Value::as_f64), Some(1000.0));
    let msgs = b.get("messages").and_then(Value::as_arr).unwrap();
    assert_eq!(msgs.len(), 3, "user, assistant, one user with both results");
    let calls = msgs[1].get("content").and_then(Value::as_arr).unwrap();
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls[1].get("type").and_then(Value::as_str),
        Some("tool_use")
    );
    let results = msgs[2].get("content").and_then(Value::as_arr).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(
        results[1].get("tool_use_id").and_then(Value::as_str),
        Some("c2")
    );
    let tools = b.get("tools").and_then(Value::as_arr).unwrap();
    assert!(tools[0].get("input_schema").is_some());

    let recorded = r#"{"id":"msg_1","type":"message","role":"assistant","content":[
        {"type":"text","text":"The bass masks the kick."},
        {"type":"tool_use","id":"toolu_9","name":"propose_ops","input":{"ops":[{"op":"set_volume","track":3,"db":-2}]}}],
        "stop_reason":"tool_use","usage":{"input_tokens":1200,"output_tokens":80}}"#;
    let r = chat::parse_reply(Api::Anthropic, 200, recorded).unwrap();
    assert_eq!(r.text, "The bass masks the kick.");
    assert_eq!(r.tool_calls[0].name, "propose_ops");
    assert_eq!(r.tool_calls[0].id, "toolu_9");
    assert!(r.tool_calls[0].arguments.get("ops").is_some());
    assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (1200, 80));
    let refused = r#"{"content":[],"stop_reason":"refusal"}"#;
    assert_eq!(
        chat::parse_reply(Api::Anthropic, 200, refused)
            .unwrap_err()
            .kind,
        ErrorKind::Refused
    );
}

#[test]
fn openai_family_wire_format() {
    for api in [Api::OpenAi, Api::DeepSeek, Api::Mistral, Api::Compatible] {
        let key = if api == Api::Compatible { "" } else { "k" };
        let req = chat::exchange_request(&cfg(api, key), &convo());
        assert!(req.url.ends_with("/chat/completions"), "{api:?}");
        assert_eq!(
            req.headers.iter().any(|(k, _)| k == "authorization"),
            !key.is_empty()
        );
        let b = body(&req);
        let limit = if api == Api::OpenAi {
            "max_completion_tokens"
        } else {
            "max_tokens"
        };
        assert_eq!(
            b.get(limit).and_then(Value::as_f64),
            Some(1000.0),
            "{api:?}"
        );
        let msgs = b.get("messages").and_then(Value::as_arr).unwrap();
        assert_eq!(msgs[0].get("role").and_then(Value::as_str), Some("system"));
        assert_eq!(msgs.len(), 5, "system, user, assistant, two tool results");
        let call = msgs[2]
            .get("tool_calls")
            .and_then(|c| c.at(0))
            .and_then(|c| c.get("function"))
            .unwrap();
        // Arguments go as a JSON text.
        let args = call.get("arguments").and_then(Value::as_str).unwrap();
        assert_eq!(
            json::parse(args)
                .unwrap()
                .get("track")
                .and_then(Value::as_f64),
            Some(3.0)
        );
        assert_eq!(
            msgs[4].get("tool_call_id").and_then(Value::as_str),
            Some("c2")
        );
        let f = b
            .get("tools")
            .and_then(|t| t.at(0))
            .and_then(|t| t.get("function"))
            .unwrap();
        assert!(f.get("parameters").is_some());
    }
    let recorded = r#"{"choices":[{"message":{"role":"assistant","content":null,
        "tool_calls":[{"id":"call_1","type":"function","function":{"name":"measure","arguments":"{\"track\":2}"}}]}}],
        "usage":{"prompt_tokens":500,"completion_tokens":20}}"#;
    let r = chat::parse_reply(Api::DeepSeek, 200, recorded).unwrap();
    assert_eq!(r.tool_calls[0].name, "measure");
    assert_eq!(
        r.tool_calls[0]
            .arguments
            .get("track")
            .and_then(Value::as_f64),
        Some(2.0)
    );
    assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (500, 20));
    let text = r#"{"choices":[{"message":{"content":"Cut 300 Hz on the guitar."}}]}"#;
    assert_eq!(
        chat::parse_reply(Api::Mistral, 200, text).unwrap().text,
        "Cut 300 Hz on the guitar."
    );
}

#[test]
fn google_wire_format() {
    let req = chat::exchange_request(&cfg(Api::Google, "k"), &convo());
    assert!(req.url.ends_with("/models/m-1:generateContent"));
    assert!(req.headers.iter().any(|(k, _)| k == "x-goog-api-key"));
    assert!(!req.body.contains("additionalProperties"));
    assert!(!req.body.contains("$schema"));
    let b = body(&req);
    assert!(b.get("systemInstruction").is_some());
    let contents = b.get("contents").and_then(Value::as_arr).unwrap();
    assert_eq!(
        contents[1].get("role").and_then(Value::as_str),
        Some("model")
    );
    // A result names the function of the call it answers.
    let resp = contents[2]
        .get("parts")
        .and_then(|p| p.at(0))
        .and_then(|p| p.get("functionResponse"))
        .unwrap();
    assert_eq!(resp.get("name").and_then(Value::as_str), Some("measure"));
    let recorded = r#"{"candidates":[{"content":{"role":"model","parts":[
        {"text":"Lower the pad."},{"functionCall":{"name":"propose_ops","args":{"ops":[]}}}]},"finishReason":"STOP"}],
        "usageMetadata":{"promptTokenCount":700,"candidatesTokenCount":30}}"#;
    let r = chat::parse_reply(Api::Google, 200, recorded).unwrap();
    assert_eq!(r.text, "Lower the pad.");
    assert_eq!(r.tool_calls[0].name, "propose_ops");
    assert!(!r.tool_calls[0].id.is_empty());
    assert_eq!(r.usage.input_tokens, 700);
}

#[test]
fn provider_errors_are_readable_and_keyless() {
    let e = chat::parse_reply(
        Api::Anthropic,
        401,
        r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
    )
    .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Key);
    assert!(e.message.contains("401"));
    let e =
        chat::parse_reply(Api::OpenAi, 429, r#"{"error":{"message":"Rate limit"}}"#).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Provider);
    let e = chat::parse_reply(Api::OpenAi, 502, "<html>").unwrap_err();
    assert_eq!(e.message, "HTTP 502");
    let e = chat::parse_reply(
        Api::OpenAi,
        200,
        r#"{"choices":[{"message":{"content":""}}]}"#,
    )
    .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Provider);
}

#[test]
fn the_api_client_replays_recorded_answers_and_prices_them() {
    let caps = Caps {
        text: true,
        tools: true,
        price_in: Some(3.0),
        price_out: Some(15.0),
        ..Caps::default()
    };
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let s2 = seen.clone();
    let c = ApiClient::with_transport(
        "Recorded",
        cfg(Api::Anthropic, "sk-test-key"),
        caps,
        Box::new(move |req| {
            s2.lock().unwrap().push(req.body.clone());
            Ok((
                200,
                r#"{"content":[{"type":"text","text":"ok"}],"usage":{"input_tokens":1000000,"output_tokens":100000}}"#
                    .into(),
            ))
        }),
    );
    let before = crate::net::calls_here();
    let r = c.send(&Exchange::new("help", "").user("hi")).unwrap();
    assert_eq!(r.text, "ok");
    assert!((r.cost.unwrap() - 4.5).abs() < 1e-9);
    // The key goes in a header, never in the body.
    assert!(!seen.lock().unwrap()[0].contains("sk-test-key"));
    // A replayed answer is not a network call.
    assert_eq!(crate::net::calls_here(), before);
    // A per-request limit refuses before the transport runs.
    let mut ex = Exchange::new("mix", "").user("x");
    ex.budget.max_cost = Some(0.0001);
    assert_eq!(c.send(&ex).unwrap_err().kind, ErrorKind::Budget);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

const CLAUDE_STREAM: &str = r#"{"type":"system","subtype":"init","cwd":"/run/x","session_id":"s","tools":["mcp__nirudaw__read_project","mcp__nirudaw__measure"],"mcp_servers":[{"name":"nirudaw","status":"connected"}],"model":"claude-haiku-5-5"}
{"type":"assistant","message":{"id":"m1","type":"message","role":"assistant","content":[{"type":"tool_use","id":"toolu_1","name":"mcp__nirudaw__read_project","input":{}}],"usage":{"input_tokens":10,"output_tokens":5}}}
{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_1","type":"tool_result","content":[{"type":"text","text":"read_project: not available"}],"is_error":true}]}}
{"type":"assistant","message":{"id":"m2","type":"message","role":"assistant","content":[{"type":"text","text":"READY"}],"usage":{"input_tokens":20,"output_tokens":2}}}
{"type":"result","subtype":"success","is_error":false,"duration_ms":4100,"num_turns":2,"result":"READY","total_cost_usd":0.0031,"usage":{"input_tokens":30,"cache_read_input_tokens":4000,"cache_creation_input_tokens":0,"output_tokens":7}}
"#;

#[test]
fn claude_code_stream_json_is_read() {
    let r = agent::parse_claude_stream(CLAUDE_STREAM).unwrap();
    assert_eq!(r.text, "READY");
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(r.tool_calls[0].name, "read_project");
    assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (4030, 7));
    let failed = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":"Not logged in"}"#;
    let e = agent::parse_claude_stream(failed).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Program);
    assert!(e.message.contains("Not logged in"));
    assert!(agent::parse_claude_stream("not json\n").is_err());
}

#[test]
fn codex_events_are_read() {
    let out = r#"{"type":"thread.started","thread_id":"t"}
{"type":"item.completed","item":{"id":"i1","type":"mcp_tool_call","server":"nirudaw","tool":"read_project","arguments":{},"status":"completed"}}
{"type":"item.completed","item":{"id":"i2","type":"agent_message","text":"READY"}}
{"type":"turn.completed","usage":{"input_tokens":900,"output_tokens":12}}
"#;
    let r = agent::parse_codex_events(out).unwrap();
    assert_eq!(r.text, "READY");
    assert_eq!(r.tool_calls[0].name, "read_project");
    assert_eq!(r.usage.output_tokens, 12);
}

fn setup(program: CliProgram, path: &std::path::Path) -> AgentSetup {
    AgentSetup {
        program,
        path: path.to_path_buf(),
        model: "provider/model-x".into(),
        mcp: vec!["/opt/nirudaw/nirudaw".into(), "mcp".into()],
        timeout: Duration::from_secs(20),
    }
}

#[test]
fn agent_invocations_keep_the_prompt_out_of_argv() {
    let dir = std::path::Path::new("/run/user/1/niruai-agent-x");
    let prompt = "Mix the song \"Secret Project\" for vinyl.";
    for program in [CliProgram::Claude, CliProgram::OpenCode, CliProgram::Codex] {
        let inv = agent::invocation(&setup(program.clone(), dir), prompt, dir);
        assert!(
            !inv.args.iter().any(|a| a.contains("Secret Project")),
            "{program:?}: the prompt is in argv"
        );
        let delivered = inv.stdin.contains("Secret Project")
            || inv.files.iter().any(|(_, t)| t.contains("Secret Project"));
        assert!(delivered, "{program:?}: the prompt is not delivered");
        assert!(
            inv.args.iter().any(|a| a == "provider/model-x"),
            "{program:?}: no model option"
        );
    }
    let c = agent::invocation(&setup(CliProgram::Claude, dir), prompt, dir);
    let a = |s: &str| c.args.iter().any(|x| x == s);
    assert!(a("-p") && a("stream-json") && a("--verbose") && a("--strict-mcp-config"));
    assert!(a("mcp__nirudaw"), "only the nirudaw MCP tools are allowed");
    let ti = c.args.iter().position(|x| x == "--tools").unwrap();
    assert_eq!(c.args[ti + 1], "", "no built-in tools");
    assert!(!a("--dangerously-skip-permissions"));
    let mcp = &c.files.iter().find(|(n, _)| n == "mcp.json").unwrap().1;
    let v = json::parse(mcp).unwrap();
    let srv = v.get("mcpServers").and_then(|m| m.get("nirudaw")).unwrap();
    assert_eq!(
        srv.get("command").and_then(Value::as_str),
        Some("/opt/nirudaw/nirudaw")
    );
    let o = agent::invocation(&setup(CliProgram::OpenCode, dir), prompt, dir);
    assert!(o.stdin.is_empty());
    assert_eq!(o.env.len(), 1);
    assert_eq!(o.env[0].0, "OPENCODE_CONFIG");
    let oc = &o
        .files
        .iter()
        .find(|(n, _)| n == "opencode.json")
        .unwrap()
        .1;
    let v = json::parse(oc).unwrap();
    assert!(v.get("mcp").and_then(|m| m.get("nirudaw")).is_some());
    assert_eq!(
        v.get("permission")
            .and_then(|p| p.get("bash"))
            .and_then(Value::as_str),
        Some("deny")
    );
    let x = agent::invocation(&setup(CliProgram::Codex, dir), prompt, dir);
    assert_eq!(x.args.last().map(String::as_str), Some("-"));
    assert!(x.args.iter().any(|a| a == "read-only"));
}

/// No adapter source line names an agent's own files (logins, sessions):
/// the adapters start programs and never look at what they keep.
#[test]
fn adapters_never_name_agent_credential_files() {
    let sources = [
        ("agent.rs", include_str!("agent.rs")),
        ("connect.rs", include_str!("connect.rs")),
        ("models.rs", include_str!("models.rs")),
        ("fetch.rs", include_str!("fetch.rs")),
        ("probe.rs", include_str!("probe.rs")),
        ("chat.rs", include_str!("chat.rs")),
    ];
    let banned = [
        ".claude/",
        "\".claude",
        "credentials",
        ".local/share/opencode",
        "auth.json",
        ".codex",
        "oauth",
    ];
    for (file, src) in sources {
        for (no, line) in src.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            for b in banned {
                assert!(
                    !code.to_ascii_lowercase().contains(b),
                    "{file}:{}: names {b:?}",
                    no + 1
                );
            }
        }
    }
}

fn script(dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[test]
fn a_stand_in_claude_runs_in_a_private_directory() {
    let d = tmp("fake-claude");
    let log = d.join("log");
    let out = CLAUDE_STREAM.replace('\'', "");
    let fake = script(
        &d,
        "claude",
        &format!(
            "pwd > {log}; stat -c %a . >> {log}; stat -c %a mcp.json >> {log}; cat > {log}.stdin; printf '%s' '{out}'",
            log = log.display()
        ),
    );
    let c = AgentClient::new(
        "Claude Code",
        Caps {
            text: true,
            tools: true,
            ..Caps::default()
        },
        setup(CliProgram::Claude, &fake),
    );
    assert!(c.via_mcp());
    let before = crate::net::calls_here();
    let ex = Exchange::new("help", "Be brief.").user("How do I punch in?");
    let r = c.send(&ex).unwrap();
    assert_eq!(crate::net::calls_here(), before + 1);
    assert_eq!(r.text, "READY");
    assert_eq!(r.cost, None, "the subscription pays");
    let l = std::fs::read_to_string(&log).unwrap();
    let mut lines = l.lines();
    let run_dir = std::path::PathBuf::from(lines.next().unwrap());
    assert_eq!(lines.next(), Some("700"));
    assert_eq!(lines.next(), Some("600"));
    assert!(!run_dir.exists(), "the run directory is removed");
    let stdin = std::fs::read_to_string(format!("{}.stdin", log.display())).unwrap();
    assert!(stdin.contains("Be brief.") && stdin.contains("How do I punch in?"));
}

#[test]
fn agent_runs_time_out_and_cancel_and_report_failures() {
    let d = tmp("fake-slow");
    let slow = script(&d, "claude", "sleep 30; echo late");
    let mut s = setup(CliProgram::Claude, &slow);
    s.timeout = Duration::from_millis(300);
    let t0 = std::time::Instant::now();
    let c = AgentClient::new("Slow", Caps::default(), s.clone());
    let e = c.send(&Exchange::new("help", "").user("q")).unwrap_err();
    assert!(e.message.contains("no answer within"), "{}", e.message);
    assert!(t0.elapsed() < Duration::from_secs(5));
    s.timeout = Duration::from_secs(30);
    let c = Arc::new(AgentClient::new("Slow", Caps::default(), s));
    let flag = c.cancel_flag();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::SeqCst);
    });
    let t0 = std::time::Instant::now();
    let e = c.send(&Exchange::new("help", "").user("q")).unwrap_err();
    h.join().unwrap();
    assert_eq!(e.message, "cancelled");
    assert!(t0.elapsed() < Duration::from_secs(5));
    let bad = script(&d, "opencode", "echo 'Error: no provider' >&2; exit 3");
    let c = AgentClient::new("Bad", Caps::default(), setup(CliProgram::OpenCode, &bad));
    let e = c.send(&Exchange::new("help", "").user("q")).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Program);
    assert!(e.message.contains("no provider"), "{}", e.message);
    let _ = AtomicBool::new(false);
}

#[test]
fn model_lists_are_fetched_and_merged_without_losing_edits() {
    let a = fetch::parse_list(
        Api::Anthropic,
        200,
        r#"{"data":[{"id":"claude-sonnet-5-5","display_name":"Claude Sonnet 5.5"},{"id":"claude-future-7","display_name":"Claude Future 7"}]}"#,
    )
    .unwrap();
    assert_eq!(a.len(), 2);
    let o = fetch::parse_list(
        Api::OpenAi,
        200,
        r#"{"data":[{"id":"gpt-6"},{"id":"text-embedding-4"},{"id":"whisper-2"}]}"#,
    )
    .unwrap();
    assert_eq!(
        o.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
        ["gpt-6"]
    );
    let g = fetch::parse_list(
        Api::Google,
        200,
        r#"{"models":[{"name":"models/gemini-4-pro","displayName":"Gemini 4 Pro","supportedGenerationMethods":["generateContent"]},{"name":"models/embedding-9","supportedGenerationMethods":["embedContent"]}]}"#,
    )
    .unwrap();
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].id, "gemini-4-pro");
    assert!(fetch::parse_list(Api::OpenAi, 401, r#"{"error":{"message":"bad key"}}"#).is_err());
    let oc = fetch::parse_opencode_models(
        "opencode/big-pickle\ndeepseek/deepseek-flash\n\nsome warning text\n",
    );
    assert_eq!(oc.len(), 2);

    let mut list =
        ModelList::parse(include_str!("../../nirudaw/assist/models.default.toml")).unwrap();
    // The user edited an entry: a price and a different context.
    let sonnet = list
        .models
        .iter_mut()
        .find(|m| m.model_id == "claude-sonnet-5-5")
        .unwrap();
    sonnet.caps.price_in = Some(3.0);
    sonnet.caps.context = 1_000_000;
    let edited = sonnet.clone();
    let template = edited.clone();
    let n = fetch::merge(&mut list, fetch::entries_from(&template, &a));
    assert_eq!(n, 1, "only the new model is added");
    assert_eq!(list.get(&edited.name), Some(&edited));
    let future = list
        .models
        .iter()
        .find(|m| m.model_id == "claude-future-7")
        .unwrap();
    assert_eq!(future.name, "Claude Future 7");
    assert_eq!(future.key_file, edited.key_file);
    assert_eq!(future.caps.price_in, None, "prices are never copied");
    // Fetching again adds nothing.
    assert_eq!(
        fetch::merge(&mut list, fetch::entries_from(&template, &a)),
        0
    );
    // OpenCode entries choose their model with -m.
    let ocode = list.get("OpenCode").unwrap().clone();
    assert!(fetch::can_fetch(&ocode));
    assert!(!fetch::can_fetch(list.get("Claude Code").unwrap()));
    assert_eq!(fetch::merge(&mut list, fetch::entries_from(&ocode, &oc)), 2);
    let e = list.get("OpenCode deepseek/deepseek-flash").unwrap();
    assert_eq!(e.model_id, "deepseek/deepseek-flash");
    assert!(matches!(
        e.provider,
        Provider::AgentCli {
            program: CliProgram::OpenCode
        }
    ));
    let back = ModelList::parse(&list.to_toml()).unwrap();
    assert_eq!(back, list);
}

#[test]
fn the_ledger_keeps_the_monthly_cap() {
    assert_eq!(ledger::month_of(0), "1970-01");
    assert_eq!(ledger::month_of(1_798_070_400), "2026-12"); // 2026-12-24
    assert_eq!(ledger::month_of(1_801_007_999), "2027-01"); // 2027-01-26, the last second
    assert_eq!(ledger::month_of(951_782_400), "2000-02"); // 2000-02-29
    let d = tmp("ledger");
    let l = Ledger::open(&d);
    assert_eq!(l.total("2026-12"), 0.0);
    assert!(l.check(None, Some(100.0), "2026-12").is_ok());
    l.record("2026-12", 1.5, "Claude\tSonnet", "mix\n").unwrap();
    l.record("2026-12", 0.25, "x", "help").unwrap();
    l.record("2026-11", 9.0, "x", "help").unwrap();
    l.record("2026-12", 0.0, "free", "help").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        let m = std::fs::metadata(l.path()).unwrap().permissions().mode();
        assert_eq!(m & 0o777, 0o600);
    }
    assert!((l.total("2026-12") - 1.75).abs() < 1e-9);
    assert_eq!(
        std::fs::read_to_string(l.path()).unwrap().lines().count(),
        3
    );
    assert!(l.check(Some(2.0), Some(0.2), "2026-12").is_ok());
    assert_eq!(
        l.check(Some(2.0), Some(0.3), "2026-12").unwrap_err().kind,
        ErrorKind::Budget
    );
    assert!(l.check(Some(1.75), None, "2026-12").is_err());
    assert!(l.check(Some(1.0), None, "2027-01").is_ok());
}

#[test]
fn test_this_model_reports_answers_and_tool_calls() {
    let caps = Caps {
        text: true,
        tools: true,
        ..Caps::default()
    };
    let api = ApiClient::with_transport(
        "Recorded",
        cfg(Api::OpenAi, "k"),
        caps,
        Box::new(|req| {
            assert!(req.body.contains("\"ready\""));
            Ok((200, r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"c","type":"function","function":{"name":"ready","arguments":"{\"ok\":true}"}}]}}],"usage":{"prompt_tokens":60,"completion_tokens":9}}"#.into()))
        }),
    );
    let r = crate::probe::test_model(&api);
    assert!(r.ok);
    assert_eq!(r.tools_ok, Some(true));
    assert_eq!(r.output_tokens, 9);
    let d = tmp("probe");
    let out = CLAUDE_STREAM.replace('\'', "");
    let fake = script(
        &d,
        "claude",
        &format!("cat > /dev/null; printf '%s' '{out}'"),
    );
    let agent = AgentClient::new("Claude Code", caps, setup(CliProgram::Claude, &fake));
    let r = crate::probe::test_model(&agent);
    assert!(r.ok && r.tools_ok == Some(true), "{r:?}");
    let failing = ApiClient::with_transport(
        "Down",
        cfg(Api::Anthropic, "k"),
        Caps::default(),
        Box::new(|_| Err("Could not resolve host".into())),
    );
    let r = crate::probe::test_model(&failing);
    assert!(!r.ok);
    assert!(r.reply.contains("resolve"));
    assert_eq!(r.tools_ok, None);
    let _: Reply = Reply::default();
}

#[test]
fn clients_come_from_entries_and_need_their_program_or_key() {
    let d = tmp("connect");
    let entry = ModelEntry {
        name: "Nobody".into(),
        provider: Provider::AgentCli {
            program: CliProgram::Other("/nonexistent/agent-x".into()),
        },
        model_id: String::new(),
        key_file: None,
        base_url: String::new(),
        caps: Caps::default(),
        max_tokens: 4000,
    };
    let e = crate::connect::client(&entry, &d, &[]).err().unwrap();
    assert_eq!(e.kind, ErrorKind::Program);
    let api = ModelEntry {
        name: "Key".into(),
        provider: Provider::Anthropic,
        model_id: "m".into(),
        key_file: Some(d.join("missing.key").display().to_string()),
        ..entry.clone()
    };
    let before = crate::net::calls_here();
    assert_eq!(
        crate::connect::client(&api, &d, &[]).err().unwrap().kind,
        ErrorKind::Key
    );
    let fake = script(&d, "agent-x", "cat");
    let other = ModelEntry {
        provider: Provider::AgentCli {
            program: CliProgram::Other(fake.display().to_string()),
        },
        ..entry
    };
    let c = crate::connect::client(&other, &d, &[]).unwrap();
    let r = c.send(&Exchange::new("help", "").user("echo me")).unwrap();
    assert_eq!(r.text, "echo me");
    assert_eq!(crate::net::calls_here(), before + 1);
}

/// Recorded from a live OpenCode 1.19 run (ids replaced): one MCP tool
/// call that failed, then the answer.
#[test]
fn opencode_json_events_are_read_from_a_recorded_run() {
    let r = agent::parse_opencode_events(include_str!("fixtures/opencode-run.jsonl")).unwrap();
    assert_eq!(r.text, "READY");
    assert_eq!(r.tool_calls.len(), 1);
    assert_eq!(r.tool_calls[0].name, "read_project");
    assert_eq!(r.tool_calls[0].id, "call_1");
    assert_eq!(r.usage.input_tokens, 8448 + 1792 + 363 + 9984);
    assert_eq!(r.usage.output_tokens, 28);
    let err = r#"{"type":"error","error":{"name":"ProviderAuthError","data":{"message":"No API key for deepseek"}}}"#;
    let e = agent::parse_opencode_events(err).unwrap_err();
    assert!(e.message.contains("No API key"));
}

#[test]
fn audio_attachments_on_the_wire() {
    let wav = vec![b'R', b'I', b'F', b'F', 1, 2, 3];
    let ex = Exchange::new("mix", "sys")
        .user("listen")
        .with_audio("audio/wav", wav.clone());
    assert!(ex.needs().audio_in, "audio needs audio_in");
    assert!(!Exchange::new("mix", "sys").user("x").needs().audio_in);
    assert_eq!(
        ex.outgoing_bytes(),
        3 + 6 + wav.len().div_ceil(3) * 4,
        "the base64 size counts"
    );
    let b64 = crate::base64::encode(&wav);
    // OpenAI family: text and input_audio parts.
    for api in [Api::OpenAi, Api::DeepSeek, Api::Mistral] {
        let b = body(&chat::exchange_request(&cfg(api, "k"), &ex));
        let msgs = b.get("messages").and_then(Value::as_arr).unwrap();
        let parts = msgs[1].get("content").and_then(Value::as_arr).unwrap();
        assert_eq!(parts[0].get("text").and_then(Value::as_str), Some("listen"));
        assert_eq!(
            parts[1].get("type").and_then(Value::as_str),
            Some("input_audio")
        );
        let ia = parts[1].get("input_audio").unwrap();
        assert_eq!(ia.get("data").and_then(Value::as_str), Some(b64.as_str()));
        assert_eq!(ia.get("format").and_then(Value::as_str), Some("wav"));
    }
    // Google: inline_data.
    let b = body(&chat::exchange_request(&cfg(Api::Google, "k"), &ex));
    let c = b.get("contents").and_then(Value::as_arr).unwrap();
    let parts = c[0].get("parts").and_then(Value::as_arr).unwrap();
    let inline = parts[1].get("inline_data").unwrap();
    assert_eq!(
        inline.get("mime_type").and_then(Value::as_str),
        Some("audio/wav")
    );
    assert_eq!(
        inline.get("data").and_then(Value::as_str),
        Some(b64.as_str())
    );
    // Anthropic: refused before any transport.
    let called = Arc::new(AtomicBool::new(false));
    let c2 = called.clone();
    let client = ApiClient::with_transport(
        "a",
        cfg(Api::Anthropic, "k"),
        Caps::default(),
        Box::new(move |_| {
            c2.store(true, Ordering::SeqCst);
            Ok((200, String::new()))
        }),
    );
    let e = client.send(&ex).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Unsupported);
    assert!(!called.load(Ordering::SeqCst));
    // with_audio with no user message makes one.
    let ex = Exchange::new("mix", "sys").with_audio("audio/wav", vec![1]);
    assert_eq!(ex.messages.len(), 1);
    assert_eq!(ex.attachments().count(), 1);
}

#[test]
fn the_mock_sees_attachments() {
    let f = crate::Fixture::parse(r#"{"schema_version":1,"replies":[{"text":"heard"}]}"#).unwrap();
    let m = crate::MockProvider::new("m", Caps::default(), f);
    let ex = Exchange::new("mix", "s")
        .user("x")
        .with_audio("audio/wav", vec![0; 10]);
    assert_eq!(m.send(&ex).unwrap().text, "heard");
    assert_eq!(m.attachments_seen(), (1, 10));
}
