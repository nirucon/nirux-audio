//! A scripted provider for tests and recorded answers. A fixture is JSON:
//!
//! ```json
//! {"schema_version": 1, "model": "mock",
//!  "replies": [
//!    {"expect": "mix check", "text": "The bass masks the kick.",
//!     "tool_calls": [{"id": "c1", "name": "propose_ops", "arguments": {}}],
//!     "usage": {"input_tokens": 900, "output_tokens": 120}}
//!  ]}
//! ```
//!
//! Replies are given in order; `expect` (optional) must occur in the last
//! user message. The mock never touches the network.
use crate::exchange::{Client, Error, ErrorKind, Exchange, Reply, ToolCall, Usage};
use crate::json::{self, Value};
use crate::models::Caps;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub struct FixtureReply {
    pub expect: Option<String>,
    pub reply: Reply,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fixture {
    pub schema_version: u32,
    pub model: String,
    pub replies: Vec<FixtureReply>,
}

impl Fixture {
    pub fn parse(text: &str) -> Result<Fixture, String> {
        let v = json::parse(text)?;
        let schema_version = v
            .get("schema_version")
            .and_then(Value::as_f64)
            .ok_or("the fixture has no schema_version")? as u32;
        if schema_version > crate::SCHEMA_VERSION {
            return Err(format!(
                "fixture schema {schema_version} is newer than this build"
            ));
        }
        let model = v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("mock")
            .to_string();
        let mut replies = Vec::new();
        for r in v.get("replies").and_then(Value::as_arr).unwrap_or(&[]) {
            let calls = r
                .get("tool_calls")
                .and_then(Value::as_arr)
                .unwrap_or(&[])
                .iter()
                .map(|c| ToolCall {
                    id: c
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    name: c
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    arguments: c
                        .get("arguments")
                        .cloned()
                        .unwrap_or(Value::Obj(Vec::new())),
                })
                .collect();
            let n = |k: &str| {
                r.get("usage")
                    .and_then(|u| u.get(k))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as u32
            };
            replies.push(FixtureReply {
                expect: r.get("expect").and_then(Value::as_str).map(str::to_string),
                reply: Reply {
                    text: r
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    tool_calls: calls,
                    usage: Usage {
                        input_tokens: n("input_tokens"),
                        output_tokens: n("output_tokens"),
                    },
                    cost: None,
                },
            });
        }
        Ok(Fixture {
            schema_version,
            model,
            replies,
        })
    }

    pub fn load(path: &std::path::Path) -> Result<Fixture, String> {
        let t = std::fs::read_to_string(path)
            .map_err(|_| format!("cannot read the fixture {}", path.display()))?;
        Fixture::parse(&t)
    }
}

/// The scripted provider. It keeps every exchange it was sent, so tests
/// can check what would have left the machine.
pub struct MockProvider {
    name: String,
    caps: Caps,
    replies: Mutex<std::collections::VecDeque<FixtureReply>>,
    sent: Mutex<Vec<Exchange>>,
}

impl MockProvider {
    pub fn new(name: &str, caps: Caps, fixture: Fixture) -> MockProvider {
        MockProvider {
            name: name.to_string(),
            caps,
            replies: Mutex::new(fixture.replies.into()),
            sent: Mutex::new(Vec::new()),
        }
    }

    /// Every exchange sent so far.
    pub fn sent(&self) -> Vec<Exchange> {
        self.sent.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Attachments received so far: how many, and their bytes in all.
    pub fn attachments_seen(&self) -> (usize, usize) {
        let sent = self.sent();
        let all: Vec<_> = sent.iter().flat_map(|e| e.attachments()).collect();
        (all.len(), all.iter().map(|a| a.data.len()).sum())
    }

    /// Replies not used yet.
    pub fn left(&self) -> usize {
        self.replies.lock().map(|r| r.len()).unwrap_or(0)
    }
}

impl Client for MockProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn caps(&self) -> Caps {
        self.caps
    }

    fn send(&self, ex: &Exchange) -> Result<Reply, Error> {
        if let Ok(mut s) = self.sent.lock() {
            s.push(ex.clone());
        }
        let next = self
            .replies
            .lock()
            .ok()
            .and_then(|mut r| r.pop_front())
            .ok_or_else(|| Error::new(ErrorKind::Provider, "mock: no reply left"))?;
        if let Some(e) = &next.expect {
            if !ex.last_user().contains(e.as_str()) {
                return Err(Error::new(
                    ErrorKind::Provider,
                    format!("mock: expected a request with {e:?}"),
                ));
            }
        }
        let mut reply = next.reply;
        reply.cost = self.caps.cost(reply.usage);
        Ok(reply)
    }
}
