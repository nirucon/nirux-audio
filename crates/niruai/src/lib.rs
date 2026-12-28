//! NIRUAI: the suite's shared, optional AI client.
//!
//! Nothing in this crate runs on its own: no thread, no timer, no network
//! call. A request leaves the machine only when a caller (NIRUMIX's SEND,
//! NIRUDAW ASSIST) asks for it, and every network call is counted in
//! [`net::calls`] so tests can prove that an "off" module never calls.
//!
//! - [`json`]: a small JSON reader and writer, tolerant of model output.
//! - [`http`]: the HTTP providers (Anthropic, OpenAI, Google, DeepSeek,
//!   Mistral, openai-compatible): requests, the curl config on standard
//!   input (keys never in argv), the private body file, the answer's text.
//! - [`models`]: the model list (`models.toml`): providers, capabilities,
//!   prices, a default model per task, AGENT CLI entries.
//! - [`exchange`]: the provider-neutral request ([`Exchange`]) and answer
//!   ([`Reply`]) with a schema version, tools and tool calls, and the
//!   [`Client`] trait every provider adapter implements.
//! - [`mock`]: a scripted provider for tests and recorded answers.
//! - [`chat`]: the HTTP adapters (exchange to each wire format and back).
//! - [`agent`]: the AGENT CLI adapter (Claude Code, OpenCode, Codex run
//!   as programs with the nirudaw MCP server; never their credentials).
//! - [`connect`]: an entry to a client; "fetch models".
//! - [`fetch`]: model list answers, merged without touching user edits.
//! - [`ledger`]: the monthly spend behind the cost cap.
//! - [`probe`]: "test this model".
//! - [`base64`]: the encoder for attachments (audio excerpts).
//! - [`gate`]: the send gate every app's ASSIST shares (off and MANUAL
//!   refuse, capabilities, the monthly cap, the spend count).
//! - [`mcp`]: a small MCP server core (stdio JSON-RPC) for an app's tools.
pub mod agent;
pub mod base64;
pub mod chat;
pub mod connect;
pub mod exchange;
pub mod fetch;
pub mod gate;
pub mod http;
pub mod json;
pub mod ledger;
pub mod mcp;
pub mod mock;
pub mod models;
pub mod net;
pub mod probe;

pub use agent::{AgentClient, AgentSetup};
pub use chat::ApiClient;
pub use connect::{client, fetch_models};
pub use exchange::{
    Attachment, Budget, Client, Error, ErrorKind, Exchange, Message, Reply, Role, ToolCall,
    ToolSpec, Usage, SCHEMA_VERSION,
};
pub use http::{Api, ApiConfig, Request};
pub use ledger::Ledger;
pub use mock::{Fixture, MockProvider};
pub use models::{Caps, CliProgram, ModelEntry, ModelList, Provider};
pub use probe::{test_model, ProbeReport};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_core;
