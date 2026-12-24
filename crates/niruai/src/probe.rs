//! "Test this model": one tiny fixed request that shows whether a model
//! answers, how fast, and whether its tool calls work.
use crate::exchange::{Client, Exchange, ToolSpec};

/// The probe's tool for API models (agents use the nirudaw MCP tools).
pub const PROBE_TOOL: &str = "ready";

#[derive(Clone, Debug, PartialEq)]
pub struct ProbeReport {
    pub ok: bool,
    pub millis: u128,
    /// The start of the answer (or the error).
    pub reply: String,
    /// Whether the model called a tool; None when it was not offered.
    pub tools_ok: Option<bool>,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cost: Option<f64>,
}

/// The probe exchange for a client.
pub fn probe_exchange(via_mcp: bool, with_tools: bool) -> Exchange {
    let mut ex = Exchange::new(
        "test",
        "This is a short connection test from NIRUDAW ASSIST. Keep the answer to one word.",
    );
    ex.budget.max_output_tokens = 300;
    if !with_tools {
        return ex.user("Reply with the single word READY.");
    }
    if via_mcp {
        ex.user(
            "Call the nirudaw MCP tool read_project exactly once (no arguments; an error from it is fine), then reply with the single word READY.",
        )
    } else {
        ex.tools.push(ToolSpec {
            name: PROBE_TOOL.into(),
            description: "Say that you are ready.".into(),
            input_schema:
                r#"{"type":"object","properties":{"ok":{"type":"boolean"}},"required":["ok"]}"#
                    .into(),
        });
        ex.user("Call the tool ready once with ok set to true.")
    }
}

/// Run the probe. A tool call counts as an answer for API models (the
/// model stops to wait for the tool's result).
pub fn test_model(client: &dyn Client) -> ProbeReport {
    let with_tools = client.caps().tools;
    let via_mcp = client.via_mcp();
    let ex = probe_exchange(via_mcp, with_tools);
    let start = std::time::Instant::now();
    let r = client.send(&ex);
    let millis = start.elapsed().as_millis();
    match r {
        Ok(reply) => {
            let called = reply.tool_calls.iter().any(|c| {
                if via_mcp {
                    c.name == "read_project"
                } else {
                    c.name == PROBE_TOOL
                }
            });
            let text_ok = reply.text.to_ascii_uppercase().contains("READY");
            ProbeReport {
                ok: text_ok || called,
                millis,
                reply: reply.text.trim().chars().take(200).collect(),
                tools_ok: with_tools.then_some(called),
                input_tokens: reply.usage.input_tokens,
                output_tokens: reply.usage.output_tokens,
                cost: reply.cost,
            }
        }
        Err(e) => ProbeReport {
            ok: false,
            millis,
            reply: e.message,
            tools_ok: None,
            input_tokens: 0,
            output_tokens: 0,
            cost: None,
        },
    }
}
