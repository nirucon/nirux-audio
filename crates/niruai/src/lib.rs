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
pub mod exchange;
pub mod http;
pub mod json;
pub mod mock;
pub mod models;
pub mod net;

pub use exchange::{
    Budget, Client, Error, ErrorKind, Exchange, Message, Reply, Role, ToolCall, ToolSpec, Usage,
    SCHEMA_VERSION,
};
pub use http::{Api, ApiConfig, Request};
pub use mock::{Fixture, MockProvider};
pub use models::{Caps, CliProgram, ModelEntry, ModelList, Provider};

#[cfg(test)]
mod tests;
