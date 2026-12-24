//! The HTTP chat adapters: an [`Exchange`] (system, conversation, tools)
//! to each provider's wire format, and its answer back to a [`Reply`]
//! (text, tool calls, usage). Three wire families cover the providers:
//! Anthropic's messages, Google's generateContent, and OpenAI's chat
//! completions (OpenAI, DeepSeek, Mistral, openai-compatible servers).
//!
//! The request goes out through [`crate::http::send`] (curl, key on
//! standard input). [`ApiClient`] takes another transport in tests, so
//! recorded answers are replayed without a network.
use crate::exchange::{
    Attachment, Client, Error, ErrorKind, Exchange, Reply, Role, ToolCall, Usage,
};
use crate::http::{Api, ApiConfig, Request};
use crate::json::{self, Value};
use crate::models::Caps;

fn s(v: &str) -> Value {
    Value::Str(v.to_string())
}

fn obj(kv: Vec<(&str, Value)>) -> Value {
    Value::Obj(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// A tool's JSON Schema as a value (an empty object schema when the text
/// is not JSON).
fn schema(text: &str, google: bool) -> Value {
    let v = json::parse(text).unwrap_or_else(|_| obj(vec![("type", s("object"))]));
    if google {
        strip_for_google(v)
    } else {
        v
    }
}

/// Google takes an OpenAPI subset: no `$schema`, `additionalProperties`
/// or `$ref`.
fn strip_for_google(v: Value) -> Value {
    match v {
        Value::Obj(o) => Value::Obj(
            o.into_iter()
                .filter(|(k, _)| !matches!(k.as_str(), "$schema" | "additionalProperties" | "$ref"))
                .map(|(k, v)| (k, strip_for_google(v)))
                .collect(),
        ),
        Value::Arr(a) => Value::Arr(a.into_iter().map(strip_for_google).collect()),
        v => v,
    }
}

/// The request for an exchange. `max_tokens` is the smaller of the
/// model's and the exchange's budget.
pub fn exchange_request(cfg: &ApiConfig, ex: &Exchange) -> Request {
    let max_tokens = cfg.max_tokens.min(ex.budget.max_output_tokens.max(1));
    match cfg.provider {
        Api::Anthropic => anthropic_request(cfg, ex, max_tokens),
        Api::Google => google_request(cfg, ex, max_tokens),
        _ => openai_request(cfg, ex, max_tokens),
    }
}

fn anthropic_request(cfg: &ApiConfig, ex: &Exchange, max_tokens: u32) -> Request {
    let mut messages: Vec<Value> = Vec::new();
    for m in &ex.messages {
        match m.role {
            Role::User => messages.push(obj(vec![("role", s("user")), ("content", s(&m.content))])),
            Role::Assistant => {
                let mut blocks = Vec::new();
                if !m.content.is_empty() {
                    blocks.push(obj(vec![("type", s("text")), ("text", s(&m.content))]));
                }
                for c in &m.tool_calls {
                    blocks.push(obj(vec![
                        ("type", s("tool_use")),
                        ("id", s(&c.id)),
                        ("name", s(&c.name)),
                        ("input", c.arguments.clone()),
                    ]));
                }
                messages.push(obj(vec![
                    ("role", s("assistant")),
                    ("content", Value::Arr(blocks)),
                ]));
            }
            Role::Tool => {
                let block = obj(vec![
                    ("type", s("tool_result")),
                    ("tool_use_id", s(m.tool_call_id.as_deref().unwrap_or(""))),
                    ("content", s(&m.content)),
                ]);
                // Results of one turn go in one user message.
                let merged = match messages.last_mut() {
                    Some(Value::Obj(last)) if is_tool_results(last) => {
                        if let Some((_, Value::Arr(a))) =
                            last.iter_mut().find(|(k, _)| k == "content")
                        {
                            a.push(block.clone());
                        }
                        true
                    }
                    _ => false,
                };
                if !merged {
                    messages.push(obj(vec![
                        ("role", s("user")),
                        ("content", Value::Arr(vec![block])),
                    ]));
                }
            }
        }
    }
    let mut body = vec![
        ("model", s(&cfg.model)),
        ("max_tokens", Value::Num(max_tokens as f64)),
    ];
    if !ex.system.is_empty() {
        body.push(("system", s(&ex.system)));
    }
    body.push(("messages", Value::Arr(messages)));
    if !ex.tools.is_empty() {
        body.push((
            "tools",
            Value::Arr(
                ex.tools
                    .iter()
                    .map(|t| {
                        obj(vec![
                            ("name", s(&t.name)),
                            ("description", s(&t.description)),
                            ("input_schema", schema(&t.input_schema, false)),
                        ])
                    })
                    .collect(),
            ),
        ));
    }
    Request {
        url: if cfg.base_url.ends_with("/v1/messages") {
            cfg.base_url.clone()
        } else {
            format!("{}/v1/messages", cfg.base_url)
        },
        headers: vec![
            ("x-api-key".into(), cfg.api_key.clone()),
            ("anthropic-version".into(), "2023-06-01".into()),
            ("content-type".into(), "application/json".into()),
        ],
        body: obj(body).to_json(),
    }
}

fn is_tool_results(o: &[(String, Value)]) -> bool {
    let role = o.iter().find(|(k, _)| k == "role").map(|(_, v)| v);
    let content = o.iter().find(|(k, _)| k == "content").map(|(_, v)| v);
    role == Some(&s("user"))
        && matches!(content, Some(Value::Arr(a)) if a.iter().all(|b| b.get("type") == Some(&s("tool_result"))))
}

fn openai_audio(a: &Attachment) -> Value {
    obj(vec![
        ("type", s("input_audio")),
        (
            "input_audio",
            obj(vec![
                ("data", s(&crate::base64::encode(&a.data))),
                ("format", s(a.format())),
            ]),
        ),
    ])
}

fn openai_request(cfg: &ApiConfig, ex: &Exchange, max_tokens: u32) -> Request {
    let mut messages: Vec<Value> = Vec::new();
    if !ex.system.is_empty() {
        messages.push(obj(vec![("role", s("system")), ("content", s(&ex.system))]));
    }
    for m in &ex.messages {
        messages.push(match m.role {
            Role::User if !m.attachments.is_empty() => {
                // Text and audio parts (input_audio, base64).
                let mut parts = vec![obj(vec![("type", s("text")), ("text", s(&m.content))])];
                for a in &m.attachments {
                    parts.push(openai_audio(a));
                }
                obj(vec![("role", s("user")), ("content", Value::Arr(parts))])
            }
            Role::User => obj(vec![("role", s("user")), ("content", s(&m.content))]),
            Role::Assistant => {
                let mut kv = vec![
                    ("role", s("assistant")),
                    (
                        "content",
                        if m.content.is_empty() && !m.tool_calls.is_empty() {
                            Value::Null
                        } else {
                            s(&m.content)
                        },
                    ),
                ];
                if !m.tool_calls.is_empty() {
                    kv.push((
                        "tool_calls",
                        Value::Arr(
                            m.tool_calls
                                .iter()
                                .map(|c| {
                                    obj(vec![
                                        ("id", s(&c.id)),
                                        ("type", s("function")),
                                        (
                                            "function",
                                            obj(vec![
                                                ("name", s(&c.name)),
                                                ("arguments", s(&c.arguments.to_json())),
                                            ]),
                                        ),
                                    ])
                                })
                                .collect(),
                        ),
                    ));
                }
                obj(kv)
            }
            Role::Tool => obj(vec![
                ("role", s("tool")),
                ("tool_call_id", s(m.tool_call_id.as_deref().unwrap_or(""))),
                ("content", s(&m.content)),
            ]),
        });
    }
    // OpenAI's newer models take max_completion_tokens.
    let limit = if cfg.provider == Api::OpenAi {
        "max_completion_tokens"
    } else {
        "max_tokens"
    };
    let mut body = vec![
        ("model", s(&cfg.model)),
        (limit, Value::Num(max_tokens as f64)),
        ("messages", Value::Arr(messages)),
    ];
    if !ex.tools.is_empty() {
        body.push((
            "tools",
            Value::Arr(
                ex.tools
                    .iter()
                    .map(|t| {
                        obj(vec![
                            ("type", s("function")),
                            (
                                "function",
                                obj(vec![
                                    ("name", s(&t.name)),
                                    ("description", s(&t.description)),
                                    ("parameters", schema(&t.input_schema, false)),
                                ]),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ));
    }
    let mut headers = vec![("content-type".into(), "application/json".into())];
    if !cfg.api_key.is_empty() {
        headers.push(("authorization".into(), format!("Bearer {}", cfg.api_key)));
    }
    Request {
        url: if cfg.base_url.ends_with("/chat/completions") {
            cfg.base_url.clone()
        } else {
            format!("{}/chat/completions", cfg.base_url)
        },
        headers,
        body: obj(body).to_json(),
    }
}

fn google_request(cfg: &ApiConfig, ex: &Exchange, max_tokens: u32) -> Request {
    // Google has no call ids: a result names its function, found through
    // the call it answers.
    let name_of = |id: &str| {
        ex.messages
            .iter()
            .flat_map(|m| m.tool_calls.iter())
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
            .unwrap_or_default()
    };
    let mut contents: Vec<Value> = Vec::new();
    for m in &ex.messages {
        let (role, part) = match m.role {
            Role::User => {
                let mut parts = vec![obj(vec![("text", s(&m.content))])];
                for a in &m.attachments {
                    parts.push(obj(vec![(
                        "inline_data",
                        obj(vec![
                            ("mime_type", s(&a.mime)),
                            ("data", s(&crate::base64::encode(&a.data))),
                        ]),
                    )]));
                }
                ("user", parts)
            }
            Role::Assistant => {
                let mut parts = Vec::new();
                if !m.content.is_empty() {
                    parts.push(obj(vec![("text", s(&m.content))]));
                }
                for c in &m.tool_calls {
                    parts.push(obj(vec![(
                        "functionCall",
                        obj(vec![("name", s(&c.name)), ("args", c.arguments.clone())]),
                    )]));
                }
                ("model", parts)
            }
            Role::Tool => (
                "user",
                vec![obj(vec![(
                    "functionResponse",
                    obj(vec![
                        ("name", s(&name_of(m.tool_call_id.as_deref().unwrap_or("")))),
                        ("response", obj(vec![("content", s(&m.content))])),
                    ]),
                )])],
            ),
        };
        contents.push(obj(vec![("role", s(role)), ("parts", Value::Arr(part))]));
    }
    let mut body = Vec::new();
    if !ex.system.is_empty() {
        body.push((
            "systemInstruction",
            obj(vec![(
                "parts",
                Value::Arr(vec![obj(vec![("text", s(&ex.system))])]),
            )]),
        ));
    }
    body.push(("contents", Value::Arr(contents)));
    if !ex.tools.is_empty() {
        body.push((
            "tools",
            Value::Arr(vec![obj(vec![(
                "functionDeclarations",
                Value::Arr(
                    ex.tools
                        .iter()
                        .map(|t| {
                            obj(vec![
                                ("name", s(&t.name)),
                                ("description", s(&t.description)),
                                ("parameters", schema(&t.input_schema, true)),
                            ])
                        })
                        .collect(),
                ),
            )])]),
        ));
    }
    body.push((
        "generationConfig",
        obj(vec![("maxOutputTokens", Value::Num(max_tokens as f64))]),
    ));
    Request {
        url: format!(
            "{}/models/{}:generateContent",
            cfg.base_url.trim_end_matches('/'),
            cfg.model
        ),
        headers: vec![
            ("x-goog-api-key".into(), cfg.api_key.clone()),
            ("content-type".into(), "application/json".into()),
        ],
        body: obj(body).to_json(),
    }
}

/// The error kind for an HTTP status.
fn kind_for(status: u32) -> ErrorKind {
    match status {
        401 | 403 => ErrorKind::Key,
        402 => ErrorKind::Budget,
        _ => ErrorKind::Provider,
    }
}

fn num(v: Option<&Value>) -> u32 {
    v.and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as u32
}

/// A provider's answer as a [`Reply`] (text, tool calls, usage; the cost
/// is filled in by the caller, who knows the price).
pub fn parse_reply(api: Api, status: u32, body: &str) -> Result<Reply, Error> {
    let v = json::parse(body).map_err(|_| {
        if status >= 400 {
            Error::new(kind_for(status), format!("HTTP {status}"))
        } else {
            Error::new(ErrorKind::Provider, "the answer is not JSON")
        }
    })?;
    // Google sends a list of objects when the body was an array.
    let v = match v {
        Value::Arr(mut a) if !a.is_empty() => a.remove(0),
        v => v,
    };
    if let Some(e) = v.get("error") {
        let msg = e
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| e.as_str())
            .unwrap_or("error");
        let msg: String = msg.chars().take(160).collect();
        let status = if status == 0 { 400 } else { status };
        let kind = if status == 429 {
            ErrorKind::Provider
        } else {
            kind_for(status)
        };
        return Err(Error::new(kind, format!("{status}: {msg}")));
    }
    if status >= 400 {
        return Err(Error::new(kind_for(status), format!("HTTP {status}")));
    }
    let mut reply = Reply::default();
    match api {
        Api::Anthropic => {
            if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
                return Err(Error::new(
                    ErrorKind::Refused,
                    "the model declined to answer",
                ));
            }
            let mut text = Vec::new();
            for b in v.get("content").and_then(Value::as_arr).unwrap_or(&[]) {
                match b.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(t) = b.get("text").and_then(Value::as_str) {
                            text.push(t.to_string());
                        }
                    }
                    Some("tool_use") => reply.tool_calls.push(ToolCall {
                        id: str_of(b.get("id")),
                        name: str_of(b.get("name")),
                        arguments: b.get("input").cloned().unwrap_or(Value::Obj(Vec::new())),
                    }),
                    _ => {}
                }
            }
            reply.text = text.join("\n");
            let u = v.get("usage");
            reply.usage = Usage {
                input_tokens: num(u.and_then(|u| u.get("input_tokens"))),
                output_tokens: num(u.and_then(|u| u.get("output_tokens"))),
            };
        }
        Api::Google => {
            let cand = v.get("candidates").and_then(|c| c.at(0));
            if cand
                .and_then(|c| c.get("finishReason"))
                .and_then(Value::as_str)
                == Some("SAFETY")
            {
                return Err(Error::new(
                    ErrorKind::Refused,
                    "the model declined to answer",
                ));
            }
            let mut text = Vec::new();
            let parts = cand
                .and_then(|c| c.get("content"))
                .and_then(|c| c.get("parts"))
                .and_then(Value::as_arr)
                .unwrap_or(&[]);
            for (i, p) in parts.iter().enumerate() {
                if let Some(t) = p.get("text").and_then(Value::as_str) {
                    text.push(t.to_string());
                }
                if let Some(f) = p.get("functionCall") {
                    let name = str_of(f.get("name"));
                    reply.tool_calls.push(ToolCall {
                        id: format!("g{i}-{name}"),
                        name,
                        arguments: f.get("args").cloned().unwrap_or(Value::Obj(Vec::new())),
                    });
                }
            }
            reply.text = text.join("\n");
            let u = v.get("usageMetadata");
            reply.usage = Usage {
                input_tokens: num(u.and_then(|u| u.get("promptTokenCount"))),
                output_tokens: num(u.and_then(|u| u.get("candidatesTokenCount"))),
            };
        }
        _ => {
            let m = v
                .get("choices")
                .and_then(|c| c.at(0))
                .and_then(|c| c.get("message"));
            if let Some(r) = m.and_then(|m| m.get("refusal")).and_then(Value::as_str) {
                if !r.is_empty() {
                    return Err(Error::new(
                        ErrorKind::Refused,
                        "the model declined to answer",
                    ));
                }
            }
            reply.text = m
                .and_then(|m| m.get("content"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            for c in m
                .and_then(|m| m.get("tool_calls"))
                .and_then(Value::as_arr)
                .unwrap_or(&[])
            {
                let f = c.get("function");
                let args = f
                    .and_then(|f| f.get("arguments"))
                    .map(|a| match a {
                        // The arguments are a JSON text; some servers
                        // send the object itself.
                        Value::Str(t) => json::parse(t).unwrap_or(Value::Obj(Vec::new())),
                        other => other.clone(),
                    })
                    .unwrap_or(Value::Obj(Vec::new()));
                reply.tool_calls.push(ToolCall {
                    id: str_of(c.get("id")),
                    name: str_of(f.and_then(|f| f.get("name"))),
                    arguments: args,
                });
            }
            let u = v.get("usage");
            reply.usage = Usage {
                input_tokens: num(u.and_then(|u| u.get("prompt_tokens"))),
                output_tokens: num(u.and_then(|u| u.get("completion_tokens"))),
            };
        }
    }
    if reply.text.trim().is_empty() && reply.tool_calls.is_empty() {
        return Err(Error::new(ErrorKind::Provider, "an empty answer"));
    }
    Ok(reply)
}

fn str_of(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_string()
}

/// How a request travels: curl in use, a recorded answer in tests.
pub type Transport = dyn Fn(&Request) -> Result<(u32, String), String> + Send + Sync;

/// An HTTP model as a [`Client`].
pub struct ApiClient {
    name: String,
    cfg: ApiConfig,
    caps: Caps,
    transport: Box<Transport>,
}

impl ApiClient {
    /// A client that sends through curl ([`crate::http::send`]).
    pub fn new(name: &str, cfg: ApiConfig, caps: Caps) -> ApiClient {
        ApiClient::with_transport(name, cfg, caps, Box::new(crate::http::send))
    }

    pub fn with_transport(
        name: &str,
        cfg: ApiConfig,
        caps: Caps,
        transport: Box<Transport>,
    ) -> ApiClient {
        ApiClient {
            name: name.to_string(),
            cfg,
            caps,
            transport,
        }
    }
}

/// The cost estimate of an exchange before it is sent: its text at about
/// four bytes a token, and the whole output budget.
pub fn estimate_cost(caps: &Caps, ex: &Exchange) -> Option<f64> {
    caps.cost(Usage {
        input_tokens: (ex.outgoing_bytes() / 4) as u32,
        output_tokens: ex.budget.max_output_tokens,
    })
}

impl Client for ApiClient {
    fn name(&self) -> &str {
        &self.name
    }

    fn caps(&self) -> Caps {
        self.caps
    }

    fn send(&self, ex: &Exchange) -> Result<Reply, Error> {
        if let (Some(max), Some(est)) = (ex.budget.max_cost, estimate_cost(&self.caps, ex)) {
            if est > max {
                return Err(Error::new(
                    ErrorKind::Budget,
                    format!("this request may cost ${est:.3}, over its limit of ${max:.3}"),
                ));
            }
        }
        if self.cfg.provider == Api::Anthropic && ex.attachments().next().is_some() {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "this provider takes no audio",
            ));
        }
        let req = exchange_request(&self.cfg, ex);
        let (status, body) =
            (self.transport)(&req).map_err(|e| Error::new(ErrorKind::Network, e))?;
        let mut reply = parse_reply(self.cfg.provider, status, &body)?;
        reply.cost = self.caps.cost(reply.usage);
        Ok(reply)
    }
}
