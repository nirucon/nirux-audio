//! The HTTP providers. The call is made by the system `curl`: the URL,
//! the headers and the API key go to curl as a config on its standard
//! input (`curl --config -`), so the key never appears in the process
//! list; the body goes through a private temporary file (mode 0600) that
//! is deleted afterwards. Blocking: call [`send`] on a background thread.
//!
//! Moved here from NIRUMIX (`plugins/nirumix/src/ai.rs`) in NIRUDAW 1.6.0
//! so NIRUMIX and NIRUDAW ASSIST share one implementation.
use crate::json::{self, quote, Value};
use std::path::{Path, PathBuf};

/// The wire family of an HTTP provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    Anthropic,
    OpenAi,
    Google,
    DeepSeek,
    Mistral,
    /// Any server with OpenAI's /chat/completions (llama.cpp, Ollama,
    /// LM Studio, OpenRouter and others).
    Compatible,
}

impl Api {
    pub fn name(self) -> &'static str {
        match self {
            Api::Anthropic => "anthropic",
            Api::OpenAi => "openai",
            Api::Google => "google",
            Api::DeepSeek => "deepseek",
            Api::Mistral => "mistral",
            Api::Compatible => "openai-compatible",
        }
    }

    /// The provider names a config may use (old NIRUMIX spellings too).
    pub fn parse(s: &str) -> Option<Api> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "anthropic" | "claude" => Api::Anthropic,
            "openai" | "chatgpt" => Api::OpenAi,
            "google" | "gemini" => Api::Google,
            "deepseek" => Api::DeepSeek,
            "mistral" => Api::Mistral,
            "openai-compatible" | "compatible" | "local" => Api::Compatible,
            _ => return None,
        })
    }

    /// The provider's own API address; none for openai-compatible.
    pub fn default_base_url(self) -> Option<&'static str> {
        match self {
            Api::Anthropic => Some("https://api.anthropic.com"),
            Api::OpenAi => Some("https://api.openai.com/v1"),
            Api::Google => Some("https://generativelanguage.googleapis.com/v1beta"),
            Api::DeepSeek => Some("https://api.deepseek.com"),
            Api::Mistral => Some("https://api.mistral.ai/v1"),
            Api::Compatible => None,
        }
    }

    /// Whether a request needs a key (local servers often take none).
    pub fn needs_key(self) -> bool {
        self != Api::Compatible
    }
}

/// One resolved HTTP model: everything a request needs, the key included.
/// Never written anywhere; [`std::fmt::Debug`] hides the key.
#[derive(Clone, PartialEq)]
pub struct ApiConfig {
    pub provider: Api,
    pub model: String,
    pub api_key: String,
    pub base_url: String,
    pub max_tokens: u32,
}

impl std::fmt::Debug for ApiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiConfig")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field(
                "api_key",
                &if self.api_key.is_empty() { "" } else { "<set>" },
            )
            .field("base_url", &self.base_url)
            .field("max_tokens", &self.max_tokens)
            .finish()
    }
}

/// `~/x` and paths relative to `base`.
pub fn expand_path(p: &str, base: &Path) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h).join(rest);
        }
    }
    let pb = PathBuf::from(p);
    if pb.is_absolute() {
        pb
    } else {
        base.join(pb)
    }
}

/// Whether a key has only characters a key can have (it goes into a curl
/// config line).
pub fn key_is_clean(key: &str) -> bool {
    !key.chars().any(|c| c.is_control() || c == '"' || c == '\\')
}

/// Read an API key file. It must be the user's own and readable by no one
/// else (chmod 600), so a key never sits in a world-readable file. The
/// error never contains the key.
pub fn read_key_file(path: &Path) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).map_err(|_| format!("no key file {}", path.display()))?;
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "the key file {} can be read by others: run chmod 600 on it",
            path.display()
        ));
    }
    let key = std::fs::read_to_string(path)
        .map_err(|_| format!("cannot read the key file {}", path.display()))?
        .trim()
        .to_string();
    if key.is_empty() {
        return Err(format!("the key file {} is empty", path.display()));
    }
    if !key_is_clean(&key) {
        return Err("the API key has characters a key cannot have".into());
    }
    Ok(key)
}

/// An HTTP request, ready for curl.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// A request with one user message (NIRUMIX's ASK AI).
pub fn build_request(cfg: &ApiConfig, prompt: &str) -> Request {
    let messages = format!("[{{\"role\":\"user\",\"content\":{}}}]", quote(prompt));
    match cfg.provider {
        Api::Anthropic => Request {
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
            body: format!(
                "{{\"model\":{},\"max_tokens\":{},\"messages\":{messages}}}",
                quote(&cfg.model),
                cfg.max_tokens
            ),
        },
        Api::Google => Request {
            url: format!(
                "{}/models/{}:generateContent",
                cfg.base_url.trim_end_matches('/'),
                cfg.model
            ),
            headers: vec![
                ("x-goog-api-key".into(), cfg.api_key.clone()),
                ("content-type".into(), "application/json".into()),
            ],
            body: format!(
                "{{\"contents\":[{{\"role\":\"user\",\"parts\":[{{\"text\":{}}}]}}],\"generationConfig\":{{\"maxOutputTokens\":{}}}}}",
                quote(prompt),
                cfg.max_tokens
            ),
        },
        _ => {
            let url = if cfg.base_url.ends_with("/chat/completions") {
                cfg.base_url.clone()
            } else {
                format!("{}/chat/completions", cfg.base_url)
            };
            let mut headers = vec![("content-type".into(), "application/json".into())];
            if !cfg.api_key.is_empty() {
                headers.push(("authorization".into(), format!("Bearer {}", cfg.api_key)));
            }
            // OpenAI's newer models take max_completion_tokens.
            let limit = if cfg.provider == Api::OpenAi {
                "max_completion_tokens"
            } else {
                "max_tokens"
            };
            Request {
                url,
                headers,
                body: format!(
                    "{{\"model\":{},\"{limit}\":{},\"messages\":{messages}}}",
                    quote(&cfg.model),
                    cfg.max_tokens
                ),
            }
        }
    }
}

/// A string for a curl config file (double quotes, backslash escapes).
fn curl_quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The config curl reads on its standard input: the URL, the headers
/// (with the key) and the body file.
pub fn curl_config(req: &Request, body_file: &Path) -> String {
    let mut c = String::new();
    c.push_str(&format!("url = {}\n", curl_quote(&req.url)));
    c.push_str("request = \"POST\"\n");
    for (k, v) in &req.headers {
        c.push_str(&format!("header = {}\n", curl_quote(&format!("{k}: {v}"))));
    }
    c.push_str(&format!(
        "data-binary = {}\n",
        curl_quote(&format!("@{}", body_file.display()))
    ));
    c.push_str("silent\nshow-error\nconnect-timeout = 15\nmax-time = 180\n");
    c.push_str("write-out = \"\\n%{http_code}\"\n");
    c
}

/// The whole argument list curl is started with: nothing secret.
pub const CURL_ARGS: [&str; 2] = ["--config", "-"];

/// A temporary file only we can read, deleted on drop.
pub struct TempBody(pub PathBuf);

impl TempBody {
    pub fn new(body: &str) -> std::io::Result<TempBody> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = dir.join(format!("niruai-{}-{nanos}.json", std::process::id()));
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let t = TempBody(path);
        f.write_all(body.as_bytes())?;
        Ok(t)
    }
}

impl Drop for TempBody {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Send the request with curl and return (HTTP status, response body).
/// Blocking: call it on a background thread.
pub fn send(req: &Request) -> Result<(u32, String), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let body = TempBody::new(&req.body).map_err(|e| format!("temporary file: {e}"))?;
    crate::net::note_call();
    let mut child = Command::new("curl")
        .args(CURL_ARGS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "curl is not installed".to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(curl_config(req, &body.0).as_bytes())
            .map_err(|e| format!("curl: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("curl: {e}"))?;
    drop(body);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (resp, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
    let code = code.trim().parse::<u32>().unwrap_or(0);
    if code == 0 {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim().trim_start_matches("curl: ");
        return Err(if err.is_empty() {
            "no answer".into()
        } else {
            err.chars().take(120).collect()
        });
    }
    Ok((code, resp.to_string()))
}

/// The config for a GET (a model list): the URL and headers, no body.
pub fn curl_get_config(url: &str, headers: &[(String, String)]) -> String {
    let mut c = String::new();
    c.push_str(&format!("url = {}\n", curl_quote(url)));
    for (k, v) in headers {
        c.push_str(&format!("header = {}\n", curl_quote(&format!("{k}: {v}"))));
    }
    c.push_str("silent\nshow-error\nconnect-timeout = 15\nmax-time = 60\n");
    c.push_str("write-out = \"\\n%{http_code}\"\n");
    c
}

/// A GET with curl (the key on standard input, as for [`send`]); returns
/// (HTTP status, body). Blocking.
pub fn get(url: &str, headers: &[(String, String)]) -> Result<(u32, String), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    crate::net::note_call();
    let mut child = Command::new("curl")
        .args(CURL_ARGS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "curl is not installed".to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(curl_get_config(url, headers).as_bytes())
            .map_err(|e| format!("curl: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("curl: {e}"))?;
    split_status(&out.stdout, &out.stderr)
}

fn split_status(stdout: &[u8], stderr: &[u8]) -> Result<(u32, String), String> {
    let text = String::from_utf8_lossy(stdout).into_owned();
    let (resp, code) = text.rsplit_once('\n').unwrap_or(("", text.as_str()));
    let code = code.trim().parse::<u32>().unwrap_or(0);
    if code == 0 {
        let err = String::from_utf8_lossy(stderr);
        let err = err.trim().trim_start_matches("curl: ");
        return Err(if err.is_empty() {
            "no answer".into()
        } else {
            err.chars().take(120).collect()
        });
    }
    Ok((code, resp.to_string()))
}

/// The model's text from a provider's response.
pub fn extract_text(provider: Api, status: u32, body: &str) -> Result<String, String> {
    let v = json::parse(body).map_err(|_| {
        if status >= 400 {
            format!("HTTP {status}")
        } else {
            "the answer is not JSON".to_string()
        }
    })?;
    if let Some(e) = v.get("error") {
        let msg = e
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| e.as_str())
            .unwrap_or("error");
        return Err(format!(
            "{}: {}",
            status,
            msg.chars().take(140).collect::<String>()
        ));
    }
    if status >= 400 {
        return Err(format!("HTTP {status}"));
    }
    let text = match provider {
        Api::Anthropic => {
            if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
                return Err("the model declined to answer".into());
            }
            let blocks = v.get("content").and_then(Value::as_arr).unwrap_or(&[]);
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        }
        Api::Google => v
            .get("candidates")
            .and_then(|c| c.at(0))
            .and_then(|c| c.get("content"))
            .and_then(|c| c.get("parts"))
            .and_then(Value::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => v
            .get("choices")
            .and_then(|c| c.at(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    };
    if text.trim().is_empty() {
        return Err("an empty answer".into());
    }
    Ok(text)
}
