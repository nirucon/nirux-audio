//! The AGENT CLI adapter: a coding agent the user already has (Claude
//! Code, OpenCode, Codex) run as a program, on the user's own login, with
//! NIRUDAW's MCP server (`nirudaw mcp`) attached for the tools.
//!
//! What this adapter does and does not do:
//! - It starts the program and nothing else. It never opens, reads,
//!   copies or forwards the program's own files (logins, sessions,
//!   settings); the program finds its login itself.
//! - The prompt goes on standard input (Claude Code, Codex) or in a
//!   private file the program is told to read (OpenCode), never in argv:
//!   a prompt may carry project names, and argv is visible to all users.
//! - Each run gets its own empty working directory (mode 0700) holding
//!   the MCP config (mode 0600); it is removed afterwards.
//! - Built-in tools that run commands or edit files are switched off where
//!   the program allows it; only the nirudaw MCP tools are allowed.
//! - A run has a time limit and can be cancelled; only the child this
//!   adapter started is killed.
use crate::exchange::{Client, Error, ErrorKind, Exchange, Reply, Role, ToolCall, Usage};
use crate::json::{self, Value};
use crate::models::{Caps, CliProgram};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The MCP server's name in the agent's config, so its tools are
/// `mcp__nirudaw__NAME` (Claude Code) or `nirudaw_NAME` (OpenCode).
pub const MCP_NAME: &str = "nirudaw";

/// How one agent program is run.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentSetup {
    pub program: CliProgram,
    /// The program found on this machine.
    pub path: PathBuf,
    /// The model option (`--model`, `-m`); empty: the program's default.
    pub model: String,
    /// The MCP server command: the nirudaw binary and its arguments
    /// (`["/usr/bin/nirudaw", "mcp"]`); empty: no tools.
    pub mcp: Vec<String>,
    pub timeout: Duration,
}

/// The fixed line OpenCode gets in argv: the prompt itself is attached.
pub const OPENCODE_MESSAGE: &str =
    "Follow the instructions in the attached file prompt.md exactly.";

/// What a run needs on disk, in its own directory.
pub struct Invocation {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// What goes on the program's standard input.
    pub stdin: String,
    /// Files to write in the run directory first (name, text), mode 0600.
    pub files: Vec<(String, String)>,
}

fn quote(s: &str) -> String {
    json::quote(s)
}

/// The MCP config file in each program's own format.
fn mcp_config(program: &CliProgram, mcp: &[String]) -> Option<String> {
    let (cmd, args) = mcp.split_first()?;
    let args = args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(",");
    Some(match program {
        CliProgram::OpenCode => {
            let all = mcp.iter().map(|a| quote(a)).collect::<Vec<_>>().join(",");
            format!(
                concat!(
                    "{{\"$schema\":\"https://opencode.ai/config.json\",",
                    "\"mcp\":{{\"{name}\":{{\"type\":\"local\",\"command\":[{all}],\"enabled\":true}}}},",
                    "\"permission\":{{\"edit\":\"deny\",\"bash\":\"deny\",\"webfetch\":\"deny\"}}}}"
                ),
                name = MCP_NAME,
                all = all
            )
        }
        _ => format!(
            "{{\"mcpServers\":{{\"{MCP_NAME}\":{{\"command\":{},\"args\":[{args}]}}}}}}",
            quote(cmd)
        ),
    })
}

/// The program's arguments, environment and input for one prompt. `dir`
/// is the run's own directory (the config file's place).
pub fn invocation(setup: &AgentSetup, prompt: &str, dir: &Path) -> Invocation {
    let mut files = Vec::new();
    let mut env = Vec::new();
    let mut args: Vec<String> = Vec::new();
    let model = setup.model.trim();
    let cfg = mcp_config(&setup.program, &setup.mcp);
    let mut stdin = prompt.to_string();
    match &setup.program {
        CliProgram::Claude => {
            args.extend(
                [
                    "-p",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                    "--no-session-persistence",
                    // No built-in tools: no commands, no file edits.
                    "--tools",
                    "",
                ]
                .map(String::from),
            );
            if let Some(c) = cfg {
                let f = dir.join("mcp.json");
                files.push(("mcp.json".to_string(), c));
                args.push("--mcp-config".into());
                args.push(f.display().to_string());
                args.push("--strict-mcp-config".into());
                args.push("--allowedTools".into());
                args.push(format!("mcp__{MCP_NAME}"));
            }
            if !model.is_empty() {
                args.push("--model".into());
                args.push(model.to_string());
            }
        }
        CliProgram::OpenCode => {
            if let Some(c) = cfg {
                files.push(("opencode.json".to_string(), c));
                env.push((
                    "OPENCODE_CONFIG".to_string(),
                    dir.join("opencode.json").display().to_string(),
                ));
            }
            files.push(("prompt.md".to_string(), prompt.to_string()));
            stdin.clear();
            args.extend(["run", "--format", "json"].map(String::from));
            if !model.is_empty() {
                args.push("-m".into());
                args.push(model.to_string());
            }
            args.push("--dir".into());
            args.push(dir.display().to_string());
            args.push("-f".into());
            args.push(dir.join("prompt.md").display().to_string());
            args.push("--".into());
            args.push(OPENCODE_MESSAGE.into());
        }
        CliProgram::Codex => {
            args.extend(
                [
                    "exec",
                    "--json",
                    "--skip-git-repo-check",
                    "--sandbox",
                    "read-only",
                ]
                .map(String::from),
            );
            args.push("-C".into());
            args.push(dir.display().to_string());
            if let Some((cmd, rest)) = setup.mcp.split_first() {
                args.push("-c".into());
                args.push(format!("mcp_servers.{MCP_NAME}.command={}", quote(cmd)));
                args.push("-c".into());
                args.push(format!(
                    "mcp_servers.{MCP_NAME}.args=[{}]",
                    rest.iter().map(|a| quote(a)).collect::<Vec<_>>().join(",")
                ));
            }
            if !model.is_empty() {
                args.push("-m".into());
                args.push(model.to_string());
            }
            // "-": read the prompt from standard input.
            args.push("-".into());
        }
        CliProgram::Other(_) => {}
    }
    Invocation {
        args,
        env,
        stdin,
        files,
    }
}

/// The whole exchange as one prompt: agents take text, and the tools come
/// through MCP, not the exchange.
pub fn render_prompt(ex: &Exchange) -> String {
    let mut o = String::new();
    if !ex.system.is_empty() {
        o.push_str(&ex.system);
        o.push_str("\n\n");
    }
    let turns = ex.messages.len();
    for (i, m) in ex.messages.iter().enumerate() {
        let last = i + 1 == turns;
        match m.role {
            Role::User if last && turns == 1 => o.push_str(&m.content),
            Role::User => {
                o.push_str(if last {
                    "User (answer this):\n"
                } else {
                    "User:\n"
                });
                o.push_str(&m.content);
            }
            Role::Assistant => {
                o.push_str("You answered before:\n");
                o.push_str(&m.content);
            }
            Role::Tool => {
                o.push_str("A tool result:\n");
                o.push_str(&m.content);
            }
        }
        o.push_str("\n\n");
    }
    if !ex.tools.is_empty() {
        o.push_str(&format!(
            "Use the {MCP_NAME} MCP tools ({}) for project data and proposals.\n",
            ex.tools
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    o.trim_end().to_string()
}

/// A tool name as NIRUDAW knows it (`mcp__nirudaw__read_project`,
/// `nirudaw_read_project` and `read_project` all give `read_project`).
pub fn plain_tool_name(name: &str) -> String {
    let n = name
        .strip_prefix(&format!("mcp__{MCP_NAME}__"))
        .or_else(|| name.strip_prefix(&format!("{MCP_NAME}_")))
        .unwrap_or(name);
    n.to_string()
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for k in path {
        cur = cur.get(k)?;
    }
    cur.as_str()
}

fn num_at(v: &Value, path: &[&str]) -> u32 {
    let mut cur = v;
    for k in path {
        match cur.get(k) {
            Some(n) => cur = n,
            None => return 0,
        }
    }
    cur.as_f64().unwrap_or(0.0).max(0.0) as u32
}

/// Claude Code's `--output-format stream-json` (one JSON event a line).
pub fn parse_claude_stream(out: &str) -> Result<Reply, Error> {
    let mut reply = Reply::default();
    let mut texts = Vec::new();
    let mut result: Option<String> = None;
    for line in out.lines() {
        let Ok(v) = json::parse(line.trim()) else {
            continue;
        };
        match v.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                let content = v
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_arr)
                    .unwrap_or(&[]);
                for b in content {
                    match b.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(t) = b.get("text").and_then(Value::as_str) {
                                texts.push(t.to_string());
                            }
                        }
                        Some("tool_use") => reply.tool_calls.push(ToolCall {
                            id: b.get("id").and_then(Value::as_str).unwrap_or("").into(),
                            name: plain_tool_name(
                                b.get("name").and_then(Value::as_str).unwrap_or(""),
                            ),
                            arguments: b.get("input").cloned().unwrap_or(Value::Obj(Vec::new())),
                        }),
                        _ => {}
                    }
                }
            }
            Some("result") => {
                if v.get("is_error").and_then(Value::as_bool) == Some(true) {
                    let msg = v
                        .get("result")
                        .and_then(Value::as_str)
                        .or_else(|| v.get("subtype").and_then(Value::as_str))
                        .unwrap_or("the agent failed");
                    return Err(Error::new(
                        ErrorKind::Program,
                        format!("Claude Code: {}", msg.chars().take(160).collect::<String>()),
                    ));
                }
                result = v.get("result").and_then(Value::as_str).map(str::to_string);
                reply.usage = Usage {
                    input_tokens: num_at(&v, &["usage", "input_tokens"])
                        + num_at(&v, &["usage", "cache_read_input_tokens"])
                        + num_at(&v, &["usage", "cache_creation_input_tokens"]),
                    output_tokens: num_at(&v, &["usage", "output_tokens"]),
                };
            }
            _ => {}
        }
    }
    reply.text = result.unwrap_or_else(|| texts.join("\n"));
    if reply.text.trim().is_empty() && reply.tool_calls.is_empty() {
        return Err(Error::new(ErrorKind::Program, "Claude Code gave no answer"));
    }
    Ok(reply)
}

/// OpenCode's `run --format json` events: text parts, tool parts and
/// step totals.
pub fn parse_opencode_events(out: &str) -> Result<Reply, Error> {
    let mut reply = Reply::default();
    let mut texts = Vec::new();
    for line in out.lines() {
        let Ok(v) = json::parse(line.trim()) else {
            continue;
        };
        let part = v.get("part").unwrap_or(&v);
        let ptype = part
            .get("type")
            .and_then(Value::as_str)
            .or_else(|| v.get("type").and_then(Value::as_str));
        match ptype {
            Some("text") => {
                if let Some(t) = part.get("text").and_then(Value::as_str) {
                    texts.push(t.to_string());
                }
            }
            Some("tool") | Some("tool_use") => {
                let name = part
                    .get("tool")
                    .and_then(Value::as_str)
                    .or_else(|| part.get("name").and_then(Value::as_str))
                    .unwrap_or("");
                let id = part
                    .get("callID")
                    .and_then(Value::as_str)
                    .or_else(|| part.get("id").and_then(Value::as_str))
                    .unwrap_or("");
                if !name.is_empty()
                    && !reply
                        .tool_calls
                        .iter()
                        .any(|c| c.id == id && !id.is_empty())
                {
                    reply.tool_calls.push(ToolCall {
                        id: id.to_string(),
                        name: plain_tool_name(name),
                        arguments: part
                            .get("state")
                            .and_then(|s| s.get("input"))
                            .cloned()
                            .unwrap_or(Value::Obj(Vec::new())),
                    });
                }
            }
            Some("step_finish") | Some("step-finish") => {
                reply.usage.input_tokens += num_at(part, &["tokens", "input"])
                    + num_at(part, &["tokens", "cache", "read"])
                    + num_at(part, &["tokens", "cache", "write"]);
                reply.usage.output_tokens += num_at(part, &["tokens", "output"]);
            }
            Some("error") => {
                let msg = str_at(&v, &["error", "data", "message"])
                    .or_else(|| str_at(&v, &["error", "message"]))
                    .or_else(|| str_at(&v, &["error", "name"]))
                    .unwrap_or("the agent failed");
                return Err(Error::new(
                    ErrorKind::Program,
                    format!("OpenCode: {}", msg.chars().take(160).collect::<String>()),
                ));
            }
            _ => {}
        }
    }
    reply.text = texts.join("\n");
    if reply.text.trim().is_empty() && reply.tool_calls.is_empty() {
        return Err(Error::new(ErrorKind::Program, "OpenCode gave no answer"));
    }
    Ok(reply)
}

/// Codex's `exec --json` events (untested against a live Codex: built
/// from its documented event shapes).
pub fn parse_codex_events(out: &str) -> Result<Reply, Error> {
    let mut reply = Reply::default();
    let mut texts = Vec::new();
    for line in out.lines() {
        let Ok(v) = json::parse(line.trim()) else {
            continue;
        };
        match v.get("type").and_then(Value::as_str) {
            Some("item.completed") => {
                let item = v.get("item").unwrap_or(&Value::Null);
                match item.get("type").and_then(Value::as_str) {
                    Some("agent_message") => {
                        if let Some(t) = item.get("text").and_then(Value::as_str) {
                            texts.push(t.to_string());
                        }
                    }
                    Some("mcp_tool_call") => reply.tool_calls.push(ToolCall {
                        id: item.get("id").and_then(Value::as_str).unwrap_or("").into(),
                        name: plain_tool_name(
                            item.get("tool").and_then(Value::as_str).unwrap_or(""),
                        ),
                        arguments: item
                            .get("arguments")
                            .cloned()
                            .unwrap_or(Value::Obj(Vec::new())),
                    }),
                    _ => {}
                }
            }
            Some("turn.completed") => {
                reply.usage.input_tokens += num_at(&v, &["usage", "input_tokens"]);
                reply.usage.output_tokens += num_at(&v, &["usage", "output_tokens"]);
            }
            Some("turn.failed") | Some("error") => {
                let msg = str_at(&v, &["error", "message"])
                    .or_else(|| str_at(&v, &["message"]))
                    .unwrap_or("the agent failed");
                return Err(Error::new(
                    ErrorKind::Program,
                    format!("Codex: {}", msg.chars().take(160).collect::<String>()),
                ));
            }
            _ => {}
        }
    }
    reply.text = texts.join("\n");
    if reply.text.trim().is_empty() && reply.tool_calls.is_empty() {
        return Err(Error::new(ErrorKind::Program, "Codex gave no answer"));
    }
    Ok(reply)
}

/// The answer from a program's standard output.
pub fn parse_output(program: &CliProgram, out: &str) -> Result<Reply, Error> {
    match program {
        CliProgram::Claude => parse_claude_stream(out),
        CliProgram::OpenCode => parse_opencode_events(out),
        CliProgram::Codex => parse_codex_events(out),
        CliProgram::Other(p) => {
            let t = out.trim();
            if t.is_empty() {
                Err(Error::new(
                    ErrorKind::Program,
                    format!("{p} gave no answer"),
                ))
            } else {
                Ok(Reply {
                    text: t.to_string(),
                    ..Reply::default()
                })
            }
        }
    }
}

/// The run's own directory: under `$XDG_RUNTIME_DIR` (else the temp
/// directory), mode 0700, removed on drop.
pub struct RunDir(pub PathBuf);

impl RunDir {
    pub fn new() -> std::io::Result<RunDir> {
        use std::os::unix::fs::DirBuilderExt;
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let p = base.join(format!("niruai-agent-{}-{nanos}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&p)?;
        Ok(RunDir(p))
    }

    /// Write a file only we can read.
    pub fn write(&self, name: &str, text: &str) -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.0.join(name))?;
        f.write_all(text.as_bytes())
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What one run of a program gave.
#[derive(Clone, Debug, PartialEq)]
pub struct RunOutput {
    pub stdout: String,
    /// The last lines of standard error (for a failure message).
    pub stderr_tail: String,
    pub success: bool,
}

/// Run a program with a time limit and a cancel flag. Kills only the
/// child it started.
pub fn run_program(
    path: &Path,
    inv: &Invocation,
    dir: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<RunOutput, Error> {
    crate::net::note_call();
    let mut cmd = Command::new(path);
    cmd.args(&inv.args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in &inv.env {
        cmd.env(k, v);
    }
    // A program that was just written (an update in progress, or a test
    // helper while another thread forks) can briefly fail with ETXTBSY
    // ("text file busy"); try again for a moment before giving up.
    let mut tries = 0;
    let mut child = loop {
        match cmd.spawn() {
            Ok(c) => break c,
            Err(e) if e.raw_os_error() == Some(26) && tries < 50 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) => {
                return Err(Error::new(
                    ErrorKind::Program,
                    format!("cannot start {}: {e}", path.display()),
                ))
            }
        }
    };
    let mut stdin = child.stdin.take();
    let input = inv.stdin.clone();
    let writer = std::thread::spawn(move || {
        if let Some(s) = stdin.as_mut() {
            let _ = s.write_all(input.as_bytes());
        }
        drop(stdin);
    });
    // The pipes are read on their own threads and handed over through
    // channels, so a grandchild that keeps a pipe open (a program the
    // agent started) never holds this call up.
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    let mut out_pipe = child.stdout.take();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_end(&mut b);
        }
        let _ = out_tx.send(b);
    });
    let (err_tx, err_rx) = std::sync::mpsc::channel();
    let mut err_pipe = child.stderr.take();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_end(&mut b);
        }
        let _ = err_tx.send(b);
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {}
            Err(_) => break None,
        }
        let cancelled = cancel.load(Ordering::SeqCst);
        if cancelled || start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::new(
                ErrorKind::Program,
                if cancelled {
                    "cancelled".to_string()
                } else {
                    format!("no answer within {} s", timeout.as_secs())
                },
            ));
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let _ = writer.join();
    let grace = Duration::from_secs(3);
    let stdout =
        String::from_utf8_lossy(&out_rx.recv_timeout(grace).unwrap_or_default()).into_owned();
    let stderr =
        String::from_utf8_lossy(&err_rx.recv_timeout(grace).unwrap_or_default()).into_owned();
    let tail: Vec<&str> = stderr.lines().rev().take(3).collect();
    Ok(RunOutput {
        stdout,
        stderr_tail: tail
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ")
            .chars()
            .take(240)
            .collect(),
        success: status.map(|s| s.success()).unwrap_or(false),
    })
}

/// An agent program as a [`Client`].
pub struct AgentClient {
    name: String,
    caps: Caps,
    setup: AgentSetup,
    cancel: Arc<AtomicBool>,
}

impl AgentClient {
    pub fn new(name: &str, caps: Caps, setup: AgentSetup) -> AgentClient {
        AgentClient {
            name: name.to_string(),
            caps,
            setup,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Set it to stop the run in progress (from another thread).
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub fn setup(&self) -> &AgentSetup {
        &self.setup
    }
}

impl Client for AgentClient {
    fn name(&self) -> &str {
        &self.name
    }

    fn caps(&self) -> Caps {
        self.caps
    }

    fn via_mcp(&self) -> bool {
        !self.setup.mcp.is_empty()
    }

    fn send(&self, ex: &Exchange) -> Result<Reply, Error> {
        if ex.attachments().next().is_some() {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "this provider takes no audio",
            ));
        }
        self.cancel.store(false, Ordering::SeqCst);
        let dir = RunDir::new()
            .map_err(|e| Error::new(ErrorKind::Program, format!("run directory: {e}")))?;
        let inv = invocation(&self.setup, &render_prompt(ex), &dir.0);
        for (n, t) in &inv.files {
            dir.write(n, t)
                .map_err(|e| Error::new(ErrorKind::Program, format!("run directory: {e}")))?;
        }
        let out = run_program(
            &self.setup.path,
            &inv,
            &dir.0,
            self.setup.timeout,
            &self.cancel,
        )?;
        match parse_output(&self.setup.program, &out.stdout) {
            Ok(mut r) => {
                // The user's subscription pays: no cost is counted.
                r.cost = None;
                Ok(r)
            }
            Err(e) if !out.success && !out.stderr_tail.is_empty() => Err(Error::new(
                ErrorKind::Program,
                format!("{} ({})", e.message, out.stderr_tail),
            )),
            Err(e) => Err(e),
        }
    }
}
