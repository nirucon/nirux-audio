//! One request from the ASSIST panel (1.6.0 ui): the conversation with
//! the model, tools included, as the send thread runs it.
//!
//! An HTTP API model gets the tools in the exchange and its tool calls
//! are answered here, through the running NIRUDAW (`AssistCmd::Tool` on
//! the engine socket, source "assist"), until it answers without one. An
//! agent program gets `nirudaw mcp --source assist` instead and calls the
//! same tools itself. Either way a `propose_ops` call becomes a pending
//! card in the engine, shown in the panel; nothing is applied from here.
//! The same checks as [`super::send`] come first: off or MANUAL refuses,
//! a missing capability refuses, a paid model is held to the monthly cap
//! (its estimate) before any key is read, and what every turn cost is
//! counted afterwards.
use super::run::{self, Step};
use super::{dir, is_paid, ledger, mcp_command, AssistSettings};
use niruai::{Caps, Client, Error, ErrorKind, Exchange, ModelEntry, Reply};
use serde_json::Value;
use std::sync::Mutex;

/// The most model turns one request may take (each tool round is one).
pub const MAX_TURNS: usize = 16;

/// What a request gave back.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    /// The final answer (its cost is the whole request's).
    pub reply: Reply,
    /// The tool calls an HTTP API model made (an agent's calls go through
    /// `nirudaw mcp` and are not seen here).
    pub steps: Vec<Step>,
    /// The model was an agent program.
    pub via_mcp: bool,
}

/// The MCP command for an agent program the panel starts: its cards wait
/// in the panel, named by the entry.
pub fn panel_mcp_command(model: &str) -> Vec<String> {
    let mut v = mcp_command();
    v.extend([
        "--model".to_string(),
        model.to_string(),
        "--source".to_string(),
        "assist".to_string(),
    ]);
    v
}

/// A tool call through the running NIRUDAW, as the panel's model makes
/// it (source "assist": the card waits for the user).
pub fn engine_tool(model: &str) -> impl FnMut(&str, &Value) -> Result<Value, String> + '_ {
    move |name, args| match crate::control::connect(false) {
        Ok(s) => super::mcp::engine_call(s, name, args, model, "assist"),
        Err(e) => Err(format!("NIRUDAW's engine is not reachable: {e}")),
    }
}

/// Counts what every turn cost.
struct Counted {
    inner: Box<dyn Client>,
    cost: Mutex<Option<f64>>,
}

impl Client for Counted {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn caps(&self) -> Caps {
        self.inner.caps()
    }
    fn send(&self, ex: &Exchange) -> Result<Reply, Error> {
        let r = self.inner.send(ex)?;
        if let Some(c) = r.cost {
            if let Ok(mut g) = self.cost.lock() {
                *g = Some(g.unwrap_or(0.0) + c);
            }
        }
        Ok(r)
    }
    fn via_mcp(&self) -> bool {
        self.inner.via_mcp()
    }
}

/// Run one request (see the module text).
pub fn request(
    settings: &AssistSettings,
    entry: &ModelEntry,
    ex: Exchange,
    tool: &mut dyn FnMut(&str, &Value) -> Result<Value, String>,
) -> Result<Answer, Error> {
    check(settings, entry, &ex)?;
    request_with(settings, entry, ex, &ledger(), tool, || {
        niruai::client(entry, &dir(), &panel_mcp_command(&entry.name))
    })
}

/// The checks before anything is made: off or MANUAL, and capabilities.
pub fn check(settings: &AssistSettings, entry: &ModelEntry, ex: &Exchange) -> Result<(), Error> {
    if !settings.active() {
        return Err(Error::new(ErrorKind::Off, "ASSIST is off"));
    }
    let missing = entry.caps.missing(&ex.needs());
    if !missing.is_empty() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!("{} has no {}", entry.name, missing.join(", ")),
        ));
    }
    Ok(())
}

/// [`request`] after its checks, with the ledger and the adapter given.
pub(crate) fn request_with(
    settings: &AssistSettings,
    entry: &ModelEntry,
    ex: Exchange,
    ledger: &niruai::Ledger,
    tool: &mut dyn FnMut(&str, &Value) -> Result<Value, String>,
    make: impl FnOnce() -> Result<Box<dyn Client>, Error>,
) -> Result<Answer, Error> {
    let month = niruai::ledger::this_month();
    let paid = is_paid(entry);
    if paid {
        ledger.check(
            settings.monthly_cap,
            niruai::chat::estimate_cost(&entry.caps, &ex),
            &month,
        )?;
    }
    let client = Counted {
        inner: make()?,
        cost: Mutex::new(None),
    };
    let via_mcp = client.via_mcp();
    let task = ex.task.clone();
    let r = if via_mcp {
        client.send(&ex).map(|r| (r, Vec::new()))
    } else {
        run::drive(&client, ex, tool, MAX_TURNS)
    };
    let cost = client.cost.lock().ok().and_then(|g| *g);
    if paid {
        if let Some(c) = cost {
            // Counted even when a later turn failed: it was spent.
            let _ = ledger.record(&month, c, &entry.name, &task);
        }
    }
    let (mut reply, steps) = r?;
    reply.cost = cost.or(reply.cost);
    Ok(Answer {
        reply,
        steps,
        via_mcp,
    })
}
