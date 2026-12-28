//! A small MCP server core on standard input and output (JSON-RPC 2.0,
//! one message per line) for the suite's apps: the app gives its tools
//! ([`Tools`]) and this answers `initialize`, `ping`, `tools/list` and
//! `tools/call`. NIRUMASTERLAB's `nirumasterlab mcp` is built on it.
//!
//! Nothing here starts on its own: [`serve`] runs only when the app's
//! `mcp` command is started by the user's agent program.
use crate::exchange::ToolSpec;
use crate::json::{self, Value};
use std::io::{BufRead, Write};

/// The MCP protocol version offered when the client asks for none.
pub const PROTOCOL: &str = "2025-06-18";

/// What an app serves.
pub trait Tools {
    /// The server's name and version (`serverInfo`).
    fn info(&self) -> (String, String);
    /// The instructions the client shows its model.
    fn instructions(&self) -> String;
    fn specs(&self) -> Vec<ToolSpec>;
    /// One call: its result (JSON) or an error a user can read.
    fn call(&mut self, name: &str, args: &Value) -> Result<Value, String>;
}

/// An object from pairs.
pub fn obj(pairs: Vec<(&str, Value)>) -> Value {
    Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

pub fn s(text: &str) -> Value {
    Value::Str(text.to_string())
}

fn text_result(text: &str, error: bool) -> Value {
    obj(vec![
        ("isError", Value::Bool(error)),
        (
            "content",
            Value::Arr(vec![obj(vec![("type", s("text")), ("text", s(text))])]),
        ),
    ])
}

fn answer(id: Value, result: Value) -> String {
    obj(vec![("jsonrpc", s("2.0")), ("id", id), ("result", result)]).to_json()
}

fn error(id: Value, code: i64, message: &str) -> String {
    obj(vec![
        ("jsonrpc", s("2.0")),
        ("id", id),
        (
            "error",
            obj(vec![
                ("code", Value::Num(code as f64)),
                ("message", s(message)),
            ]),
        ),
    ])
    .to_json()
}

/// The answer to one message (None: a notification, no answer).
pub fn handle(tools: &mut dyn Tools, line: &str) -> Option<String> {
    let Ok(msg) = json::parse(line) else {
        return Some(error(Value::Null, -32700, "parse error"));
    };
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    // Notifications (no id) get no answer.
    let id = msg.get("id").cloned()?;
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL);
            let (name, ver) = tools.info();
            obj(vec![
                ("protocolVersion", s(version)),
                (
                    "capabilities",
                    obj(vec![(
                        "tools",
                        obj(vec![("listChanged", Value::Bool(false))]),
                    )]),
                ),
                (
                    "serverInfo",
                    obj(vec![("name", s(&name)), ("version", s(&ver))]),
                ),
                ("instructions", s(&tools.instructions())),
            ])
        }
        "ping" => Value::Obj(Vec::new()),
        "tools/list" => {
            let list = tools
                .specs()
                .iter()
                .map(|t| {
                    obj(vec![
                        ("name", s(&t.name)),
                        ("description", s(&t.description)),
                        (
                            "inputSchema",
                            json::parse(&t.input_schema)
                                .unwrap_or_else(|_| obj(vec![("type", s("object"))])),
                        ),
                    ])
                })
                .collect();
            obj(vec![("tools", Value::Arr(list))])
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            if !tools.specs().iter().any(|t| t.name == name) {
                text_result(&format!("no tool {name:?}"), true)
            } else {
                match tools.call(name, &args) {
                    Ok(v) => text_result(&v.to_json(), false),
                    Err(e) => text_result(&e, true),
                }
            }
        }
        _ => return Some(error(id, -32601, &format!("no method {method}"))),
    };
    Some(answer(id, result))
}

/// Serve until `input` closes.
pub fn serve(tools: &mut dyn Tools, input: impl BufRead, mut out: impl Write) {
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(a) = handle(tools, &line) {
            if writeln!(out, "{a}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo(usize);

    impl Tools for Echo {
        fn info(&self) -> (String, String) {
            ("echo".into(), "1".into())
        }
        fn instructions(&self) -> String {
            "Echoes.".into()
        }
        fn specs(&self) -> Vec<ToolSpec> {
            vec![ToolSpec {
                name: "echo".into(),
                description: "Echo the text".into(),
                input_schema: r#"{"type":"object","properties":{"text":{"type":"string"}}}"#.into(),
            }]
        }
        fn call(&mut self, _name: &str, args: &Value) -> Result<Value, String> {
            self.0 += 1;
            match args.get("text").and_then(Value::as_str) {
                Some(t) => Ok(obj(vec![("text", s(t))])),
                None => Err("no text".into()),
            }
        }
    }

    #[test]
    fn the_protocol_round_trip() {
        let mut t = Echo(0);
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo","arguments":{"text":"Č"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"rm","arguments":{}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":5,"method":"nope"}"#,
            "\n",
            "not json\n",
        );
        let mut out = Vec::new();
        serve(&mut t, input.as_bytes(), &mut out);
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<Value> = text.lines().map(|l| json::parse(l).unwrap()).collect();
        // One answer per request; none for the notification.
        assert_eq!(lines.len(), 6);
        let r = lines[0].get("result").unwrap();
        assert_eq!(
            r.get("protocolVersion").and_then(Value::as_str),
            Some("2025-03-26")
        );
        assert!(r.get("capabilities").and_then(|c| c.get("tools")).is_some());
        let tools = lines[1].get("result").unwrap().get("tools").unwrap();
        assert_eq!(
            tools
                .at(0)
                .and_then(|t| t.get("name"))
                .and_then(Value::as_str),
            Some("echo")
        );
        assert!(tools
            .at(0)
            .unwrap()
            .get("inputSchema")
            .unwrap()
            .get("type")
            .is_some());
        let call = lines[2].get("result").unwrap();
        assert_eq!(call.get("isError"), Some(&Value::Bool(false)));
        let inner = call
            .get("content")
            .and_then(|c| c.at(0))
            .and_then(|c| c.get("text"))
            .and_then(Value::as_str)
            .unwrap();
        assert_eq!(
            json::parse(inner)
                .unwrap()
                .get("text")
                .and_then(Value::as_str),
            Some("Č")
        );
        // An unknown tool is an error result, never called.
        assert_eq!(
            lines[3].get("result").unwrap().get("isError"),
            Some(&Value::Bool(true))
        );
        assert_eq!(t.0, 1);
        assert!(lines[4].get("error").is_some());
        assert_eq!(
            lines[5]
                .get("error")
                .and_then(|e| e.get("code"))
                .and_then(Value::as_f64),
            Some(-32700.0)
        );
    }
}
