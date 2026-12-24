//! `nirudaw mcp`: an MCP server on standard input and output (JSON-RPC
//! 2.0, one message per line), so agent programs (Claude Code, OpenCode,
//! Codex) can use NIRUDAW's tools on the user's own subscription. It
//! talks to a running NIRUDAW through the same socket as `nirudaw ctl`.
//!
//! This build answers `initialize`, `ping` and `tools/list`; `tools/call`
//! says the tool is not wired yet.
use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// The MCP protocol version offered when the client asks for none.
pub const PROTOCOL: &str = "2025-06-18";

/// The answer to one message (None: a notification, no answer).
pub fn handle(line: &str) -> Option<String> {
    let msg: Value =
        match serde_json::from_str(line) {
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
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
            json!({"isError": true, "content": [{"type":"text","text": format!("{name}: not available in this build yet")}]})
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

/// Serve until standard input closes.
pub fn run(_args: &[String]) -> i32 {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(a) = handle(&line) {
            if writeln!(out, "{a}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
    0
}
