//! The model list: `models.toml` (NIRUDAW keeps it in
//! `$NIRUDAW_CONFIG/assist/models.toml`). Adding a future model is a new
//! entry, never a code change; the shipped entries are data too.
//!
//! ```toml
//! schema = 1
//!
//! [defaults]
//! help = "Claude Haiku 5.5"
//! mix = "Claude Sonnet 5.5"
//!
//! [[model]]
//! name = "Claude Sonnet 5.5"
//! provider = "anthropic"
//! model_id = "claude-sonnet-5-5"
//! key_file = "~/.config/nirudaw/assist/anthropic.key"
//! tools = true
//! image_in = true
//!
//! [[model]]
//! name = "Claude Code"
//! provider = "agent-cli"
//! program = "claude"
//! ```
//!
//! An AGENT CLI entry runs a coding agent the user already has (Claude
//! Code, OpenCode, Codex) as a program, on their own subscription. NIRUAI
//! only finds the program; it never reads the program's credential files.
use crate::exchange::Usage;
use crate::http::{expand_path, read_key_file, Api, ApiConfig};
use std::path::{Path, PathBuf};

/// An agent program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliProgram {
    /// Claude Code: `claude -p`.
    Claude,
    /// OpenCode: `opencode run -m provider/model`.
    OpenCode,
    /// Codex: `codex exec`.
    Codex,
    /// Any other program (a name on PATH or a path).
    Other(String),
}

impl CliProgram {
    pub fn parse(s: &str) -> CliProgram {
        match s.trim() {
            "claude" | "claude-code" => CliProgram::Claude,
            "opencode" => CliProgram::OpenCode,
            "codex" => CliProgram::Codex,
            other => CliProgram::Other(other.to_string()),
        }
    }

    /// The program's file name (or the path given).
    pub fn binary(&self) -> &str {
        match self {
            CliProgram::Claude => "claude",
            CliProgram::OpenCode => "opencode",
            CliProgram::Codex => "codex",
            CliProgram::Other(p) => p,
        }
    }

    /// Where the program is: PATH first, then the places their installers
    /// use. Only looks at file names and the executable bit.
    pub fn find(&self) -> Option<PathBuf> {
        find_program(self.binary())
    }
}

fn executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// A program by name or path, as a shell would find it, plus
/// `~/.local/bin`, `~/.opencode/bin`, `~/.npm-global/bin`, `~/.cargo/bin`.
pub fn find_program(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        let p = expand_path(name, Path::new("/"));
        return executable(&p).then_some(p);
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
        for d in [
            ".local/bin",
            ".opencode/bin",
            ".npm-global/bin",
            ".cargo/bin",
        ] {
            dirs.push(h.join(d));
        }
    }
    dirs.into_iter()
        .map(|d| d.join(name))
        .find(|p| executable(p))
}

/// Who answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Provider {
    Anthropic,
    OpenAi,
    Google,
    DeepSeek,
    Mistral,
    OpenAiCompatible,
    /// A coding agent run as a program; the entry's `model_id` (may be
    /// empty: the program's own default) goes to its model option.
    AgentCli {
        program: CliProgram,
    },
    /// Scripted answers from a fixture file (tests, demos).
    Mock {
        fixture: PathBuf,
    },
}

impl Provider {
    /// The HTTP wire family, for API providers.
    pub fn api(&self) -> Option<Api> {
        Some(match self {
            Provider::Anthropic => Api::Anthropic,
            Provider::OpenAi => Api::OpenAi,
            Provider::Google => Api::Google,
            Provider::DeepSeek => Api::DeepSeek,
            Provider::Mistral => Api::Mistral,
            Provider::OpenAiCompatible => Api::Compatible,
            _ => return None,
        })
    }

    /// The name in models.toml.
    pub fn name(&self) -> &'static str {
        match self {
            Provider::AgentCli { .. } => "agent-cli",
            Provider::Mock { .. } => "mock",
            p => p.api().map(Api::name).unwrap_or(""),
        }
    }

    /// It runs on the user's subscription (an agent program), not a key.
    pub fn is_subscription(&self) -> bool {
        matches!(self, Provider::AgentCli { .. })
    }
}

/// What a model can do, and its price.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caps {
    pub text: bool,
    pub audio_in: bool,
    pub image_in: bool,
    pub tools: bool,
    /// The context window in tokens; 0: unknown.
    pub context: u32,
    /// USD per million input tokens, when known.
    pub price_in: Option<f64>,
    /// USD per million output tokens, when known.
    pub price_out: Option<f64>,
}

impl Caps {
    /// What `need` asks for that these lack (names), empty when it fits.
    pub fn missing(&self, need: &Caps) -> Vec<&'static str> {
        let mut m = Vec::new();
        for (want, have, name) in [
            (need.text, self.text, "text"),
            (need.audio_in, self.audio_in, "audio in"),
            (need.image_in, self.image_in, "image in"),
            (need.tools, self.tools, "tools"),
        ] {
            if want && !have {
                m.push(name);
            }
        }
        m
    }

    /// What `usage` costs, when the prices are known.
    pub fn cost(&self, usage: Usage) -> Option<f64> {
        Some(
            self.price_in? * usage.input_tokens as f64 / 1e6
                + self.price_out? * usage.output_tokens as f64 / 1e6,
        )
    }
}

/// One model the user can choose.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelEntry {
    /// Shown in the UI and used by `[defaults]`; unique in the list.
    pub name: String,
    pub provider: Provider,
    pub model_id: String,
    /// The key file as written (`~/...` allowed); the key is read only
    /// when a request is made, and never stored anywhere else.
    pub key_file: Option<String>,
    /// Empty: the provider's own address.
    pub base_url: String,
    pub caps: Caps,
    pub max_tokens: u32,
}

impl ModelEntry {
    /// An HTTP model resolved for a request: the key read from its file.
    /// `base` resolves a relative key file (the list's directory).
    pub fn api_config(&self, base: &Path) -> Result<ApiConfig, String> {
        let api = self
            .provider
            .api()
            .ok_or_else(|| format!("{} is not an API model", self.name))?;
        let api_key = match &self.key_file {
            Some(f) if !f.trim().is_empty() => read_key_file(&expand_path(f.trim(), base))?,
            _ if api.needs_key() => return Err(format!("{} has no key_file", self.name)),
            _ => String::new(),
        };
        let base_url = if self.base_url.trim().is_empty() {
            api.default_base_url()
                .ok_or_else(|| format!("{} needs a base_url", self.name))?
                .to_string()
        } else {
            self.base_url.trim().trim_end_matches('/').to_string()
        };
        if !(base_url.starts_with("https://") || base_url.starts_with("http://")) {
            return Err("base_url must start with https:// or http://".into());
        }
        if self.model_id.trim().is_empty() {
            return Err(format!("{} has no model_id", self.name));
        }
        Ok(ApiConfig {
            provider: api,
            model: self.model_id.trim().to_string(),
            api_key,
            base_url,
            max_tokens: self.max_tokens.clamp(256, 64000),
        })
    }

    /// Whether the entry can be offered now: an AGENT CLI only when its
    /// program is installed. Does not read any key.
    pub fn available(&self) -> bool {
        match &self.provider {
            Provider::AgentCli { program } => program.find().is_some(),
            _ => true,
        }
    }

    /// Whether a key file is set and present (not read).
    pub fn has_key(&self, base: &Path) -> bool {
        self.key_file
            .as_deref()
            .map(|f| !f.trim().is_empty() && expand_path(f.trim(), base).is_file())
            .unwrap_or(false)
    }
}

/// The whole list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelList {
    pub models: Vec<ModelEntry>,
    /// Task ("help", "mix", "master", or a recipe's own) to entry name.
    pub defaults: Vec<(String, String)>,
}

/// The models.toml format version.
pub const LIST_SCHEMA: u32 = 1;

impl ModelList {
    pub fn get(&self, name: &str) -> Option<&ModelEntry> {
        self.models.iter().find(|m| m.name == name)
    }

    /// The default entry for a task, else for "mix", else the first.
    pub fn default_for(&self, task: &str) -> Option<&ModelEntry> {
        let named = |t: &str| {
            self.defaults
                .iter()
                .find(|(k, _)| k == t)
                .and_then(|(_, n)| self.get(n))
        };
        named(task)
            .or_else(|| named("mix"))
            .or_else(|| self.models.first())
    }

    pub fn set_default(&mut self, task: &str, name: &str) {
        self.defaults.retain(|(k, _)| k != task);
        self.defaults.push((task.to_string(), name.to_string()));
    }

    /// Add or replace (by name).
    pub fn upsert(&mut self, e: ModelEntry) {
        match self.models.iter_mut().find(|m| m.name == e.name) {
            Some(m) => *m = e,
            None => self.models.push(e),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.models.retain(|m| m.name != name);
    }

    /// The model to suggest for a task: its default when that one can be
    /// used now (an API model with a key, an installed agent), else the
    /// first installed AGENT CLI (no key needed), else the default.
    pub fn suggest(&self, task: &str, base: &Path) -> Option<&ModelEntry> {
        let usable = |m: &ModelEntry| match &m.provider {
            Provider::AgentCli { .. } => m.available(),
            Provider::Mock { .. } => true,
            p => !p.api().map(Api::needs_key).unwrap_or(true) || m.has_key(base),
        };
        match self.default_for(task) {
            Some(d) if usable(d) => Some(d),
            d => self
                .models
                .iter()
                .find(|m| m.provider.is_subscription() && m.available())
                .or(d),
        }
    }

    pub fn parse(text: &str) -> Result<ModelList, String> {
        let mut list = ModelList::default();
        let mut section = String::new();
        let mut cur: Option<Vec<(String, TomlValue)>> = None;
        let flush = |cur: &mut Option<Vec<(String, TomlValue)>>, list: &mut ModelList| {
            if let Some(kv) = cur.take() {
                let e = entry_from(&kv)?;
                if list.get(&e.name).is_some() {
                    return Err(format!("two models are called {:?}", e.name));
                }
                list.models.push(e);
            }
            Ok::<(), String>(())
        };
        for (no, raw) in text.lines().enumerate() {
            let line = strip_comment(raw).trim().to_string();
            if line.is_empty() {
                continue;
            }
            if line == "[[model]]" {
                flush(&mut cur, &mut list)?;
                cur = Some(Vec::new());
                section = "model".into();
                continue;
            }
            if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                flush(&mut cur, &mut list)?;
                section = s.trim().to_string();
                continue;
            }
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| format!("line {}: expected key = value", no + 1))?;
            let k = k.trim().to_string();
            let v = parse_value(v.trim()).map_err(|e| format!("line {}: {e}", no + 1))?;
            match section.as_str() {
                "model" => {
                    if let Some(kv) = cur.as_mut() {
                        kv.push((k, v));
                    }
                }
                "defaults" => {
                    if let TomlValue::Str(n) = v {
                        list.set_default(&k, &n);
                    }
                }
                "" if k == "schema" => {
                    if let TomlValue::Num(n) = v {
                        if n as u32 > LIST_SCHEMA {
                            return Err(format!("models.toml schema {n} is newer than this build"));
                        }
                    }
                }
                // Unknown sections and keys: from a newer build; ignored.
                _ => {}
            }
        }
        flush(&mut cur, &mut list)?;
        Ok(list)
    }

    pub fn to_toml(&self) -> String {
        let mut o = format!("schema = {LIST_SCHEMA}\n");
        if !self.defaults.is_empty() {
            o.push_str("\n[defaults]\n");
            for (k, n) in &self.defaults {
                o.push_str(&format!("{k} = {}\n", toml_str(n)));
            }
        }
        for m in &self.models {
            o.push_str("\n[[model]]\n");
            o.push_str(&format!("name = {}\n", toml_str(&m.name)));
            o.push_str(&format!("provider = {}\n", toml_str(m.provider.name())));
            match &m.provider {
                Provider::AgentCli { program } => {
                    o.push_str(&format!("program = {}\n", toml_str(program.binary())))
                }
                Provider::Mock { fixture } => o.push_str(&format!(
                    "fixture = {}\n",
                    toml_str(&fixture.display().to_string())
                )),
                _ => {}
            }
            if !m.model_id.is_empty() {
                o.push_str(&format!("model_id = {}\n", toml_str(&m.model_id)));
            }
            if let Some(k) = &m.key_file {
                o.push_str(&format!("key_file = {}\n", toml_str(k)));
            }
            if !m.base_url.is_empty() {
                o.push_str(&format!("base_url = {}\n", toml_str(&m.base_url)));
            }
            let c = &m.caps;
            o.push_str(&format!(
                "text = {}\naudio_in = {}\nimage_in = {}\ntools = {}\n",
                c.text, c.audio_in, c.image_in, c.tools
            ));
            if c.context > 0 {
                o.push_str(&format!("context = {}\n", c.context));
            }
            if let Some(p) = c.price_in {
                o.push_str(&format!("price_in = {p}\n"));
            }
            if let Some(p) = c.price_out {
                o.push_str(&format!("price_out = {p}\n"));
            }
            o.push_str(&format!("max_tokens = {}\n", m.max_tokens));
        }
        o
    }

    /// Read a list; a missing file is an empty list.
    pub fn load(path: &Path) -> Result<ModelList, String> {
        match std::fs::read_to_string(path) {
            Ok(t) => ModelList::parse(&t).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ModelList::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Write the list (through a temporary file, then a rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml())?;
        std::fs::rename(&tmp, path)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum TomlValue {
    Str(String),
    Num(f64),
    Bool(bool),
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in line.char_indices() {
        match c {
            '\\' if in_str && !esc => {
                esc = true;
                continue;
            }
            '"' if !esc => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
        esc = false;
    }
    line
}

fn parse_value(v: &str) -> Result<TomlValue, String> {
    if let Some(body) = v.strip_prefix('"') {
        let mut o = String::new();
        let mut chars = body.chars();
        loop {
            match chars.next() {
                None => return Err("a string without its closing quote".into()),
                Some('"') => break,
                Some('\\') => match chars.next() {
                    Some('n') => o.push('\n'),
                    Some('t') => o.push('\t'),
                    Some('"') => o.push('"'),
                    Some('\\') => o.push('\\'),
                    other => return Err(format!("unknown escape {other:?}")),
                },
                Some(c) => o.push(c),
            }
        }
        if !chars.as_str().trim().is_empty() {
            return Err("text after a string".into());
        }
        return Ok(TomlValue::Str(o));
    }
    match v {
        "true" => return Ok(TomlValue::Bool(true)),
        "false" => return Ok(TomlValue::Bool(false)),
        _ => {}
    }
    v.replace('_', "")
        .parse::<f64>()
        .map(TomlValue::Num)
        .map_err(|_| format!("not a string, number or boolean: {v}"))
}

fn toml_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn entry_from(kv: &[(String, TomlValue)]) -> Result<ModelEntry, String> {
    let get = |k: &str| kv.iter().rev().find(|(a, _)| a == k).map(|(_, v)| v);
    let s = |k: &str| match get(k) {
        Some(TomlValue::Str(v)) => Some(v.trim().to_string()),
        _ => None,
    };
    let b = |k: &str, d: bool| match get(k) {
        Some(TomlValue::Bool(v)) => *v,
        _ => d,
    };
    let n = |k: &str| match get(k) {
        Some(TomlValue::Num(v)) if v.is_finite() && *v >= 0.0 => Some(*v),
        _ => None,
    };
    let name = s("name")
        .filter(|n| !n.is_empty())
        .ok_or("a model without a name")?;
    let pname = s("provider").ok_or_else(|| format!("{name} has no provider"))?;
    let provider = match pname.to_ascii_lowercase().as_str() {
        "agent-cli" | "agent" | "cli" => Provider::AgentCli {
            program: CliProgram::parse(
                &s("program").ok_or_else(|| format!("{name}: an agent-cli entry needs program"))?,
            ),
        },
        "mock" => Provider::Mock {
            fixture: PathBuf::from(
                s("fixture").ok_or_else(|| format!("{name}: mock needs fixture"))?,
            ),
        },
        p => match Api::parse(p) {
            Some(Api::Anthropic) => Provider::Anthropic,
            Some(Api::OpenAi) => Provider::OpenAi,
            Some(Api::Google) => Provider::Google,
            Some(Api::DeepSeek) => Provider::DeepSeek,
            Some(Api::Mistral) => Provider::Mistral,
            Some(Api::Compatible) => Provider::OpenAiCompatible,
            None => return Err(format!("{name}: unknown provider {p:?}")),
        },
    };
    Ok(ModelEntry {
        name,
        provider,
        model_id: s("model_id").unwrap_or_default(),
        key_file: s("key_file").filter(|k| !k.is_empty()),
        base_url: s("base_url").unwrap_or_default(),
        caps: Caps {
            text: b("text", true),
            audio_in: b("audio_in", false),
            image_in: b("image_in", false),
            tools: b("tools", false),
            context: n("context").unwrap_or(0.0) as u32,
            price_in: n("price_in"),
            price_out: n("price_out"),
        },
        max_tokens: n("max_tokens").map(|v| v as u32).unwrap_or(4000),
    })
}
