//! From a model list entry to a working client, and "fetch models".
use crate::agent::{AgentClient, AgentSetup};
use crate::chat::ApiClient;
use crate::exchange::{Client, Error, ErrorKind};
use crate::fetch::{self, Fetched};
use crate::mock::{Fixture, MockProvider};
use crate::models::{CliProgram, ModelEntry, Provider};
use std::path::Path;
use std::time::Duration;

/// How long an agent program may take for one answer.
pub const AGENT_TIMEOUT: Duration = Duration::from_secs(300);

/// The adapter for an entry. `base` resolves relative key and fixture
/// files (the list's directory); `mcp` is the MCP server command agents
/// get (`["/path/nirudaw", "mcp"]`). API keys are read here, at request
/// time, and kept only in the client.
pub fn client(entry: &ModelEntry, base: &Path, mcp: &[String]) -> Result<Box<dyn Client>, Error> {
    match &entry.provider {
        Provider::Mock { fixture } => {
            let f = Fixture::load(&base.join(fixture))
                .or_else(|_| Fixture::load(fixture))
                .map_err(|e| Error::new(ErrorKind::Config, e))?;
            Ok(Box::new(MockProvider::new(&entry.name, entry.caps, f)))
        }
        Provider::AgentCli { program } => {
            let path = program.find().ok_or_else(|| {
                Error::new(
                    ErrorKind::Program,
                    format!("{} is not installed", program.binary()),
                )
            })?;
            Ok(Box::new(AgentClient::new(
                &entry.name,
                entry.caps,
                AgentSetup {
                    program: program.clone(),
                    path,
                    model: entry.model_id.clone(),
                    mcp: mcp.to_vec(),
                    timeout: AGENT_TIMEOUT,
                },
            )))
        }
        _ => {
            let cfg = entry.api_config(base).map_err(|e| {
                let kind = if e.contains("key") {
                    ErrorKind::Key
                } else {
                    ErrorKind::Config
                };
                Error::new(kind, e)
            })?;
            Ok(Box::new(ApiClient::new(&entry.name, cfg, entry.caps)))
        }
    }
}

/// The models a provider offers now, as new entries modelled on `entry`.
/// Blocking (a request, or `opencode models`).
pub fn fetch_models(entry: &ModelEntry, base: &Path) -> Result<Vec<ModelEntry>, String> {
    let found: Vec<Fetched> = match &entry.provider {
        Provider::AgentCli {
            program: CliProgram::OpenCode,
        } => {
            let path = CliProgram::OpenCode
                .find()
                .ok_or("opencode is not installed")?;
            let inv = crate::agent::Invocation {
                args: vec!["models".into()],
                env: Vec::new(),
                stdin: String::new(),
                files: Vec::new(),
            };
            let dir = crate::agent::RunDir::new().map_err(|e| format!("run directory: {e}"))?;
            let out = crate::agent::run_program(
                &path,
                &inv,
                &dir.0,
                Duration::from_secs(90),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .map_err(|e| e.message)?;
            if !out.success {
                return Err(format!("opencode models failed: {}", out.stderr_tail));
            }
            fetch::parse_opencode_models(&out.stdout)
        }
        Provider::AgentCli { program } => {
            return Err(format!(
                "{} has no model list to fetch: type a model id",
                program.binary()
            ))
        }
        Provider::Mock { .. } => return Err("the mock has no model list".into()),
        _ => {
            let cfg = entry.api_config(base)?;
            let (url, headers) = fetch::list_request(&cfg);
            let (status, body) = crate::http::get(&url, &headers)?;
            fetch::parse_list(cfg.provider, status, &body)?
        }
    };
    if found.is_empty() {
        return Err("the provider listed no chat models".into());
    }
    Ok(fetch::entries_from(entry, &found))
}
