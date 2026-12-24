//! `nirudaw mcp`: an MCP server on standard input and output (JSON-RPC
//! 2.0, one message per line), so agent programs (Claude Code, OpenCode,
//! Codex) can use NIRUDAW's tools on the user's own subscription.
//!
//! `tools/call` goes to the running NIRUDAW through the same socket as
//! `nirudaw ctl` (`ToEngine::Assist`), so proposals become action cards
//! in its ASSIST panel. With no NIRUDAW running, the read-only tools
//! (read_project, measure, get_plugin_params, compare_versions) answer
//! from a project folder: `nirudaw mcp --project DIR` or
//! `NIRUDAW_PROJECT`. Every call is refused while ASSIST is off or on
//! MANUAL.
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The MCP protocol version offered when the client asks for none.
pub const PROTOCOL: &str = "2025-06-18";

/// The longest a tool call may take (measuring renders the song).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(600);

/// Where tool calls go.
#[derive(Clone, Debug, Default)]
pub struct Server {
    /// The project folder for read-only calls without an engine.
    pub project: Option<PathBuf>,
    /// The model entry's name (`--model NAME`), shown on the cards.
    pub model: String,
    /// Who asks (`--source`): "mcp" (an agent program the user started;
    /// on FULL its proposals are applied at once) or "assist" (an agent
    /// the ASSIST panel started; its cards wait in the panel).
    pub source: String,
}

fn text_result(text: &str, error: bool) -> Value {
    json!({"isError": error, "content": [{"type": "text", "text": text}]})
}

impl Server {
    /// The answer to one message (None: a notification, no answer).
    pub fn handle(&self, line: &str) -> Option<String> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => return Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}})
                    .to_string(),
            ),
        };
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = id?; // notifications (no id) get no answer
        let result = match method {
            "initialize" => {
                let version = msg
                    .pointer("/params/protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(PROTOCOL);
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "nirudaw", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "NIRUDAW ASSIST tools. Changes are only proposed (propose_ops); the user applies them in an AI version of the project.",
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools": super::tools::specs().iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": serde_json::from_str::<Value>(&t.input_schema).unwrap_or(json!({"type":"object"})),
            })).collect::<Vec<_>>()}),
            "tools/call" => {
                let name = msg
                    .pointer("/params/name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let args = msg
                    .pointer("/params/arguments")
                    .cloned()
                    .unwrap_or(Value::Null);
                match self.call(name, &args) {
                    Ok(v) => text_result(&v.to_string(), false),
                    Err(e) => text_result(&e, true),
                }
            }
            _ => {
                return Some(
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":format!("no method {method}")}})
                        .to_string(),
                )
            }
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}).to_string())
    }

    /// One tool call: through the running NIRUDAW, else (read-only tools)
    /// from the project folder.
    pub fn call(&self, name: &str, args: &Value) -> Result<Value, String> {
        if !super::tools::TOOL_NAMES.contains(&name) {
            return Err(format!("no tool {name:?}"));
        }
        if !crate::devices::Settings::load().assist.active() {
            return Err("ASSIST is off in NIRUDAW (turn it on in Settings > ASSIST)".into());
        }
        match crate::control::connect(false) {
            Ok(s) => {
                let source = if self.source.is_empty() {
                    "mcp"
                } else {
                    self.source.as_str()
                };
                engine_call(s, name, args, &self.model, source)
            }
            Err(_) => {
                let Some(dir) = self.project.clone() else {
                    return Err("NIRUDAW is not running (start it, or give nirudaw mcp --project DIR for the read-only tools)".into());
                };
                if !super::run::read_only(name) {
                    return Err(format!("{name} needs the running NIRUDAW"));
                }
                let autosave = dir.join("autosave.json").exists();
                let project = crate::project::load(&dir, autosave)?;
                let s = crate::devices::Settings::load().assist;
                let scopes = s.scopes(&[]);
                let ctx = super::run::Ctx {
                    project: &project,
                    dir: &dir,
                    scopes: &scopes,
                };
                super::run::call(&ctx, name, args, &Default::default())
            }
        }
    }
}

/// A tool call on the engine socket: its answer. `source`: "mcp" or
/// "assist" (`AssistCmd::Tool`).
pub(crate) fn engine_call(
    mut s: std::os::unix::net::UnixStream,
    name: &str,
    args: &Value,
    model: &str,
    source: &str,
) -> Result<Value, String> {
    use crate::assist::wire::{AssistCmd, AssistEvent};
    use crate::ipc::{send, Framer, FromEngine, ToEngine};
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let call = ((std::process::id() as u64) << 32)
        | NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let msg = ToEngine::Assist {
        cmd: AssistCmd::Tool {
            call,
            name: name.into(),
            args: if args.is_null() {
                String::new()
            } else {
                args.to_string()
            },
            source: source.into(),
            model: model.into(),
        },
    };
    send(&mut s, &msg).map_err(|e| format!("NIRUDAW went away: {e}"))?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
    let t = Instant::now();
    let mut f = Framer::default();
    while t.elapsed() < CALL_TIMEOUT {
        let gone = match f.fill(&mut s) {
            Ok(()) => false,
            Err(e) => !matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ),
        };
        while let Some(m) = f.next::<FromEngine>() {
            let Ok(m) = m else { continue };
            if let FromEngine::Assist {
                ev: AssistEvent::Result { call: c, ok, json },
            } = m
            {
                if c != call {
                    continue;
                }
                let v: Value = serde_json::from_str(&json).unwrap_or(Value::String(json));
                return if ok {
                    Ok(v)
                } else {
                    Err(v
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string()))
                };
            }
        }
        if gone {
            return Err("NIRUDAW went away".into());
        }
    }
    Err(format!(
        "{name}: no answer within {} s",
        CALL_TIMEOUT.as_secs()
    ))
}

/// The answer to one message, for a server with no project folder.
pub fn handle(line: &str) -> Option<String> {
    Server::default().handle(line)
}

/// Serve until standard input closes. `--project DIR` (or
/// `NIRUDAW_PROJECT`): the folder for read-only calls without an engine;
/// `--model NAME`: the name the cards show.
pub fn run(args: &[String]) -> i32 {
    let mut srv = Server {
        project: std::env::var_os("NIRUDAW_PROJECT").map(PathBuf::from),
        model: String::new(),
        source: String::new(),
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--project" => srv.project = it.next().map(PathBuf::from),
            "--model" => srv.model = it.next().cloned().unwrap_or_default(),
            "--source" => srv.source = it.next().cloned().unwrap_or_default(),
            _ => {}
        }
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(a) = srv.handle(&line) {
            if writeln!(out, "{a}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
    0
}
