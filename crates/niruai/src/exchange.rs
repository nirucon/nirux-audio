//! The provider-neutral request and answer. Every adapter (an HTTP API,
//! an AGENT CLI, the mock) turns an [`Exchange`] into its own wire format
//! and its answer back into a [`Reply`], so recipes, tools and the UI never
//! see a provider's format. Every exchange carries [`SCHEMA_VERSION`]; a
//! change that old fixtures or tools cannot read raises it.
use crate::json::Value;
use crate::models::Caps;

/// The version of the exchange and tool schema (tools, tool calls,
/// proposed ops). Raised on any change old readers cannot follow.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    /// The result of a tool call (`Message::tool_call_id` says which).
    Tool,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

/// A file sent with a user message (an audio excerpt): its MIME type
/// ("audio/wav") and bytes. Only models with the matching capability get
/// one (`Exchange::needs`), and only after the user approved it.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub mime: String,
    pub data: Vec<u8>,
}

impl Attachment {
    pub fn is_audio(&self) -> bool {
        self.mime.starts_with("audio/")
    }

    /// The bytes it takes on the wire (base64).
    pub fn wire_bytes(&self) -> usize {
        self.data.len().div_ceil(3) * 4
    }

    /// The format name the OpenAI family takes ("wav", "mp3").
    pub fn format(&self) -> &str {
        match self.mime.as_str() {
            "audio/mpeg" | "audio/mp3" => "mp3",
            _ => "wav",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: String,
    /// For `Role::Tool`: the call this answers.
    pub tool_call_id: Option<String>,
    /// For `Role::Assistant`: the calls the model made in this turn.
    pub tool_calls: Vec<ToolCall>,
    /// For `Role::User`: files sent with the text (audio excerpts).
    pub attachments: Vec<Attachment>,
}

impl Message {
    pub fn user(text: &str) -> Message {
        Message {
            role: Role::User,
            content: text.to_string(),
            tool_call_id: None,
            tool_calls: Vec::new(),
            attachments: Vec::new(),
        }
    }

    pub fn tool_result(id: &str, text: &str) -> Message {
        Message {
            role: Role::Tool,
            content: text.to_string(),
            tool_call_id: Some(id.to_string()),
            tool_calls: Vec::new(),
            attachments: Vec::new(),
        }
    }
}

/// A tool the model may call. `input_schema` is a JSON Schema (text), the
/// form Anthropic, OpenAI, Google and MCP all take.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: String,
}

/// A call the model made.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// Limits for one exchange.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub max_output_tokens: u32,
    /// The most this one request may cost (USD); None: no limit beyond
    /// the monthly cap the caller keeps.
    pub max_cost: Option<f64>,
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            max_output_tokens: 4000,
            max_cost: None,
        }
    }
}

/// One request: a task ("help", "mix", "master" or a recipe's own), a
/// system text, the conversation so far, the tools on offer and a budget.
#[derive(Clone, Debug, PartialEq)]
pub struct Exchange {
    pub schema_version: u32,
    pub task: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub budget: Budget,
}

impl Exchange {
    pub fn new(task: &str, system: &str) -> Exchange {
        Exchange {
            schema_version: SCHEMA_VERSION,
            task: task.to_string(),
            system: system.to_string(),
            messages: Vec::new(),
            tools: Vec::new(),
            budget: Budget::default(),
        }
    }

    pub fn user(mut self, text: &str) -> Exchange {
        self.messages.push(Message::user(text));
        self
    }

    /// Attach audio (`mime`, e.g. "audio/wav") to the last user message
    /// (a new, empty one when there is none).
    pub fn with_audio(mut self, mime: &str, data: Vec<u8>) -> Exchange {
        let a = Attachment {
            mime: mime.to_string(),
            data,
        };
        match self
            .messages
            .iter_mut()
            .rev()
            .find(|m| m.role == Role::User)
        {
            Some(m) => m.attachments.push(a),
            None => {
                let mut m = Message::user("");
                m.attachments.push(a);
                self.messages.push(m);
            }
        }
        self
    }

    /// Every attachment, in order.
    pub fn attachments(&self) -> impl Iterator<Item = &Attachment> {
        self.messages.iter().flat_map(|m| m.attachments.iter())
    }

    /// The capabilities a model needs for this exchange.
    pub fn needs(&self) -> Caps {
        Caps {
            text: true,
            tools: !self.tools.is_empty(),
            audio_in: self.attachments().any(Attachment::is_audio),
            ..Caps::default()
        }
    }

    /// The last user message (what a recipe asked), for logs and mocks.
    pub fn last_user(&self) -> &str {
        self.messages
            .iter()
            .rev()
            .find(|m| m.role == Role::User)
            .map(|m| m.content.as_str())
            .unwrap_or("")
    }

    /// The bytes that would leave the machine (system, messages, tool
    /// descriptions): for the "what will be sent" preview and the cost.
    pub fn outgoing_bytes(&self) -> usize {
        self.system.len()
            + self
                .messages
                .iter()
                .map(|m| {
                    m.content.len()
                        + m.tool_calls
                            .iter()
                            .map(|c| c.arguments.to_json().len())
                            .sum::<usize>()
                        + m.attachments
                            .iter()
                            .map(Attachment::wire_bytes)
                            .sum::<usize>()
                })
                .sum::<usize>()
            + self
                .tools
                .iter()
                .map(|t| t.name.len() + t.description.len() + t.input_schema.len())
                .sum::<usize>()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

/// An answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
    /// What the request cost (USD) when the model's price is known.
    pub cost: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The module is off or on MANUAL: nothing was sent.
    Off,
    /// The model list or an entry is wrong.
    Config,
    /// No key, or a key file others can read.
    Key,
    /// curl or the network failed.
    Network,
    /// The provider answered with an error.
    Provider,
    /// The model declined.
    Refused,
    /// The request would pass a cost limit.
    Budget,
    /// The model lacks a capability the exchange needs.
    Unsupported,
    /// An AGENT CLI is missing or failed.
    Program,
}

/// An error a user can read. Never contains a key.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Error {
        Error {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// A provider adapter. `send` blocks: call it on a background thread.
pub trait Client: Send + Sync {
    /// The model list entry's name.
    fn name(&self) -> &str;
    fn caps(&self) -> Caps;
    fn send(&self, ex: &Exchange) -> Result<Reply, Error>;
    /// Whether the tools come through the nirudaw MCP server (an agent
    /// program) instead of the exchange's tool list.
    fn via_mcp(&self) -> bool {
        false
    }
}
