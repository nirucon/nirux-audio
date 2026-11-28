//! Optional AI advice. Nothing here runs unless the user presses ASK AI and
//! then SEND. The request is a short text description of the mix (names,
//! roles, priorities, levels, eight-band spectra, masking, the balance,
//! the genre and the user's goal); audio is never sent.
//!
//! The HTTP call is made by the system `curl` on a background thread. The
//! URL, the headers and the API key go to curl as a config on its standard
//! input (`curl --config -`), so the key never appears in the process
//! list; the body goes through a private temporary file (mode 0600) that is
//! deleted afterwards.
use crate::analysis::{band_freq, BANDS};
use crate::json::{self, quote, Value};
use crate::mix::{fmt_hz, Action, Report, Suggestion};
use crate::params::*;
use crate::registry::fix;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
    DeepSeek,
    Compatible,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::DeepSeek => "deepseek",
            Provider::Compatible => "openai-compatible",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub provider: Provider,
    pub model: String,
    pub api_key: String,
    pub base_url: String,
    pub max_tokens: u32,
}

pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-5-5";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-4o-mini";
pub const DEFAULT_DEEPSEEK_MODEL: &str = "deepseek-chat";

pub fn config_dir() -> PathBuf {
    niruaudio::gui::theme::config_home().join("nirux-audio")
}

pub fn config_path() -> PathBuf {
    config_dir().join("ai.toml")
}

pub fn example_path() -> PathBuf {
    config_dir().join("ai.example.toml")
}

pub const EXAMPLE: &str = r#"# NIRUMIX: optional AI advice. Copy this file to ai.toml and fill it in.
# NIRUMIX sends a short text description of the mix (track names, roles,
# levels, spectra in eight bands, masking, your goal) only when you press
# ASK AI and then SEND. Audio is never sent.
#
# provider = "anthropic", "openai", "deepseek" or "openai-compatible"
provider = "anthropic"
model = "claude-sonnet-5-5"
# The key itself:
# api_key = "..."
# or, safer, a file that holds only the key (chmod 600):
api_key_file = "~/.config/nirux-audio/anthropic.key"
# or the name of an environment variable that holds it:
# api_key_env = "ANTHROPIC_API_KEY"
#
# For "openai-compatible" (a local server such as llama.cpp, Ollama or
# LM Studio), the base URL that /chat/completions is added to:
# base_url = "http://127.0.0.1:11434/v1"
#
# max_tokens = 4000
"#;

/// Write the example config (no key) if there is none yet.
pub fn write_example() -> Option<PathBuf> {
    let p = example_path();
    if p.exists() {
        return Some(p);
    }
    std::fs::create_dir_all(config_dir()).ok()?;
    std::fs::write(&p, EXAMPLE).ok()?;
    Some(p)
}

fn expand(p: &str, base: &Path) -> PathBuf {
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

/// Read a config text. `base` resolves a relative `api_key_file`.
pub fn parse_config(text: &str, base: &Path) -> Result<Config, String> {
    let pairs = niruaudio::gui::theme::flat_toml(text, "");
    let get = |k: &str| {
        pairs
            .iter()
            .rev()
            .find(|(a, _)| a == k)
            .map(|(_, v)| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let provider = match get("provider")
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("anthropic") | Some("claude") => Provider::Anthropic,
        Some("openai") | Some("chatgpt") => Provider::OpenAi,
        Some("deepseek") => Provider::DeepSeek,
        Some("openai-compatible") | Some("compatible") | Some("local") => Provider::Compatible,
        Some(other) => return Err(format!("unknown provider \"{other}\"")),
        None => return Err("no provider in ai.toml".into()),
    };
    let model = match (get("model"), provider) {
        (Some(m), _) => m,
        (None, Provider::Anthropic) => DEFAULT_ANTHROPIC_MODEL.into(),
        (None, Provider::OpenAi) => DEFAULT_OPENAI_MODEL.into(),
        (None, Provider::DeepSeek) => DEFAULT_DEEPSEEK_MODEL.into(),
        (None, Provider::Compatible) => return Err("set model in ai.toml".into()),
    };
    let mut api_key = get("api_key").unwrap_or_default();
    if api_key.is_empty() {
        if let Some(f) = get("api_key_file") {
            let path = expand(&f, base);
            api_key = std::fs::read_to_string(&path)
                .map_err(|_| format!("cannot read the key file {}", path.display()))?
                .trim()
                .to_string();
        } else if let Some(e) = get("api_key_env") {
            api_key = std::env::var(&e).unwrap_or_default().trim().to_string();
        }
    }
    if api_key
        .chars()
        .any(|c| c.is_control() || c == '"' || c == '\\')
    {
        return Err("the API key has characters a key cannot have".into());
    }
    if api_key.is_empty() && provider != Provider::Compatible {
        return Err("no API key (api_key, api_key_file or api_key_env)".into());
    }
    let base_url = match (get("base_url"), provider) {
        (Some(u), _) => u.trim_end_matches('/').to_string(),
        (None, Provider::Anthropic) => "https://api.anthropic.com".into(),
        (None, Provider::OpenAi) => "https://api.openai.com/v1".into(),
        (None, Provider::DeepSeek) => "https://api.deepseek.com".into(),
        (None, Provider::Compatible) => return Err("set base_url in ai.toml".into()),
    };
    if !(base_url.starts_with("https://") || base_url.starts_with("http://")) {
        return Err("base_url must start with https:// or http://".into());
    }
    let max_tokens = get("max_tokens")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(4000)
        .clamp(256, 32000);
    Ok(Config {
        provider,
        model,
        api_key,
        base_url,
        max_tokens,
    })
}

/// The user's config, or why there is none.
pub fn load_config() -> Result<Config, String> {
    let p = config_path();
    let text = std::fs::read_to_string(&p).map_err(|_| "no ai.toml".to_string())?;
    parse_config(&text, &config_dir())
}

/// An HTTP request, ready for curl.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

pub fn build_request(cfg: &Config, prompt: &str) -> Request {
    let messages = format!("[{{\"role\":\"user\",\"content\":{}}}]", quote(prompt));
    match cfg.provider {
        Provider::Anthropic => Request {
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
            let limit = if cfg.provider == Provider::OpenAi {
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
pub(crate) struct TempBody(pub(crate) PathBuf);

impl TempBody {
    pub(crate) fn new(body: &str) -> std::io::Result<TempBody> {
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
        let path = dir.join(format!("nirumix-ai-{}-{nanos}.json", std::process::id()));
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

/// The model's text from a provider's response.
pub fn extract_text(provider: Provider, status: u32, body: &str) -> Result<String, String> {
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
        Provider::Anthropic => {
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

/// The AI's advice: its explanation and its suggestions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Advice {
    pub text: String,
    pub suggestions: Vec<Suggestion>,
    /// The suggestion list was complete (not cut off or missing).
    pub complete: bool,
}

fn suggestion_from(v: &Value) -> Option<Suggestion> {
    let track = v.get("track")?.as_str()?.trim().to_string();
    if track.is_empty() {
        return None;
    }
    let action = Action::parse(v.get("action").and_then(Value::as_str).unwrap_or("info"))?;
    let num = |k: &str| v.get(k).and_then(Value::as_f64).map(|x| x as f32);
    let freq = num("freq").or_else(|| num("frequency")).unwrap_or(0.0);
    let mut gain = num("gain_db").or_else(|| num("gain")).unwrap_or(0.0);
    if action == Action::Width {
        gain = num("width").unwrap_or(gain);
    }
    let q = num("q").unwrap_or(1.0);
    if !(freq.is_finite() && gain.is_finite() && q.is_finite()) {
        return None;
    }
    let needs_freq = matches!(
        action,
        Action::Eq
            | Action::LowShelf
            | Action::HighShelf
            | Action::HighPass
            | Action::MonoBass
            | Action::Unmask
    );
    if needs_freq && !(20.0..=20000.0).contains(&freq) {
        return None;
    }
    let band = num("band")
        .filter(|b| (1.0..=4.0).contains(b))
        .map(|b| b.round() as u8);
    let reason = v
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .chars()
        .take(200)
        .collect();
    Some(Suggestion {
        track,
        action,
        band,
        freq,
        gain_db: gain.clamp(-24.0, 200.0),
        q: q.clamp(0.3, 8.0),
        reason,
        score: 0.0,
        ai: true,
    })
}

/// Read the model's answer: plain text plus a JSON list of suggestions
/// (in a ```json block or bare). Tolerates a missing, cut-off or broken
/// list: the text is kept and so are the complete suggestions.
pub fn parse_advice(answer: &str) -> Advice {
    let lower = answer.to_ascii_lowercase();
    // Where the list starts: a ```json fence, else a '[' that opens a
    // list of objects.
    let mut start = None;
    if let Some(f) = lower.find("```json") {
        if let Some(b) = answer[f..].find('[') {
            start = Some((f, f + b));
        }
    }
    if start.is_none() {
        let bytes = answer.as_bytes();
        for (i, &c) in bytes.iter().enumerate() {
            if c == b'[' {
                let rest = answer[i + 1..].trim_start();
                if rest.starts_with('{') || rest.starts_with(']') {
                    start = Some((i, i));
                    break;
                }
            }
        }
    }
    let (text, suggestions, complete) = match start {
        Some((cut, at)) => {
            let (vals, complete) = json::parse_array_lenient(&answer[at..]);
            let sugs: Vec<Suggestion> = vals.iter().filter_map(suggestion_from).collect();
            // The explanation: before the list, or after it if there is
            // nothing before.
            let mut text = answer[..cut].trim().to_string();
            if text.is_empty() {
                if let Some(end) = answer[at..].find("]") {
                    text = answer[at + end + 1..]
                        .trim()
                        .trim_start_matches("```")
                        .trim()
                        .to_string();
                }
            }
            (text, sugs, complete)
        }
        None => (answer.trim().to_string(), Vec::new(), false),
    };
    let mut suggestions = suggestions;
    for (i, s) in suggestions.iter_mut().enumerate() {
        s.score = 10.0 - i as f32 * 0.1;
    }
    Advice {
        text: clean_text(&text),
        suggestions,
        complete,
    }
}

/// Markdown left over in the explanation, removed for the LCD-style view.
fn clean_text(t: &str) -> String {
    let mut out = String::new();
    for line in t.lines() {
        let l = line.trim().trim_start_matches('#').trim();
        let l = l.replace("**", "").replace('`', "");
        if l.is_empty() && out.ends_with("\n\n") {
            continue;
        }
        out.push_str(&l);
        out.push('\n');
    }
    out.trim().to_string()
}

/// Eight coarse bands for the description.
pub const SUMMARY_BANDS: [(&str, f32, f32); 8] = [
    ("sub", 20.0, 60.0),
    ("bass", 60.0, 120.0),
    ("upper bass", 120.0, 250.0),
    ("low mids", 250.0, 500.0),
    ("mids", 500.0, 2000.0),
    ("upper mids", 2000.0, 4000.0),
    ("presence", 4000.0, 8000.0),
    ("air", 8000.0, 20000.0),
];

pub fn summary_bands(spec: &[f32; BANDS]) -> [f32; 8] {
    std::array::from_fn(|b| {
        let (_, lo, hi) = SUMMARY_BANDS[b];
        let p: f64 = (0..BANDS)
            .filter(|&k| band_freq(k) >= lo && band_freq(k) < hi)
            .map(|k| 10f64.powf(spec[k] as f64 / 10.0))
            .sum();
        crate::analysis::db_pow(p)
    })
}

fn fixes_text(f: &[f32; 8]) -> String {
    if f[fix::FIXES_ON] < 0.5 {
        return "fixes bypassed".into();
    }
    let mut parts = Vec::new();
    if f[fix::TRIM].abs() > 0.05 {
        parts.push(format!("trim {:+.1} dB", f[fix::TRIM]));
    }
    if f[fix::HPF] > 20.5 {
        parts.push(format!("high-pass {}", fmt_hz(f[fix::HPF])));
    }
    if f[fix::EQ_SUM] > 0.05 {
        parts.push(format!("EQ in use ({:.1} dB total)", f[fix::EQ_SUM]));
    }
    if (f[fix::WIDTH] - 100.0).abs() > 0.5 {
        parts.push(format!("width {:.0} %", f[fix::WIDTH]));
    }
    if f[fix::MONO] > 20.5 {
        parts.push(format!("mono below {}", fmt_hz(f[fix::MONO])));
    }
    if f[fix::UNMASK] > 0.05 {
        parts.push(format!(
            "unmask {:.0} dB at {}",
            f[fix::UNMASK],
            fmt_hz(f[fix::UNMASK_FREQ])
        ));
    }
    if parts.is_empty() {
        "no fixes".into()
    } else {
        parts.join(", ")
    }
}

/// The text sent to the AI.
pub fn build_prompt(report: &Report, goal: &str) -> String {
    let mut p = String::new();
    p.push_str(
        "You are an experienced mixing engineer. NIRUMIX, a mix assistant plugin in a DAW, \
measured the tracks below (each measured at the end of its own track, before the fader). \
Give practical advice for this mix.\n\
Answer with a short plain-English explanation (at most 8 sentences), then a JSON array \
of at most 8 suggestions in a ```json block. Each suggestion is an object: \
{\"track\": the exact track name, \"action\": one of \"gain\", \"eq\", \"low_shelf\", \
\"high_shelf\", \"highpass\", \"mono_bass\", \"width\", \"unmask\", \"info\", \
\"band\": 1 to 4 or null, \"freq\": Hz, \"gain_db\": dB (for width: the target width in \
percent, 100 is unchanged), \"q\": number, \"reason\": a short reason}. \
NIRUMIX can only do these on each track: change the trim, a 4-band EQ (bells, band 1 also \
a low shelf, band 4 a high shelf), a high-pass, mono below a frequency, stereo width, and \
Unmask (a dynamic dip at freq that ducks the track only while a higher-priority track plays \
there; gain_db is its depth). Use \"info\" for anything else.\n\n",
    );
    p.push_str(&format!("Genre profile: {}.\n", GENRES[report.genre]));
    let goal = goal.trim();
    if !goal.is_empty() {
        p.push_str(&format!(
            "The user's goal: \"{}\".\n",
            goal.replace('"', "'")
        ));
    }
    if report.mix_lufs > -100.0 {
        p.push_str(&format!(
            "Mix: {:.1} LUFS, peak {:.1} dBFS ({}).\n",
            report.mix_lufs,
            report.mix_peak,
            if report.master.is_some() {
                "measured on the master"
            } else {
                "sum of the tracks"
            }
        ));
    }
    p.push_str("\nTracks (priority 1 low to 5 high; spectrum levels in dB per band):\n");
    for (i, t) in report.tracks.iter().enumerate() {
        let s = &t.stats;
        p.push_str(&format!(
            "{}. \"{}\": {}, priority {}",
            i + 1,
            t.name,
            ROLES[t.role].to_lowercase(),
            t.priority
        ));
        if !t.has_data {
            p.push_str(", no signal yet.\n");
            continue;
        }
        p.push_str(&format!(
            ", {:.1} LUFS, peak {:.1} dBFS, crest {:.0} dB, width {:.0} %, correlation {:.2}, low-end correlation {:.2}; {}.\n   Spectrum: ",
            s.lufs_long,
            s.peak,
            s.crest,
            s.width * 100.0,
            s.corr,
            s.low_corr,
            fixes_text(&t.fix)
        ));
        let b = summary_bands(&s.spec_long);
        let parts: Vec<String> = SUMMARY_BANDS
            .iter()
            .zip(b.iter())
            .map(|((n, lo, hi), v)| {
                format!("{n} {}-{} {:.0}", fmt_hz(*lo), fmt_hz(*hi), v.max(-99.0))
            })
            .collect();
        p.push_str(&parts.join(", "));
        p.push_str(".\n");
    }
    if !report.masking.is_empty() {
        p.push_str("\nMasking NIRUMIX found (severity 0 to 2):\n");
        for m in report.masking.iter().take(8) {
            p.push_str(&format!(
                "- \"{}\" masks \"{}\" at {} ({} to {}), severity {:.2}\n",
                report.tracks[m.masker].name,
                report.tracks[m.victim].name,
                fmt_hz(m.freq),
                fmt_hz(m.lo),
                fmt_hz(m.hi),
                m.severity
            ));
        }
    }
    if !report.balance.is_empty() {
        p.push_str("\nLevel against the genre's role targets (dB, + is too loud):\n");
        for r in &report.balance {
            p.push_str(&format!(
                "- \"{}\": {:+.1}\n",
                report.tracks[r.track].name, r.dev
            ));
        }
    }
    if !report.suggestions.is_empty() {
        p.push_str("\nNIRUMIX's own suggestions (improve on them or confirm them):\n");
        for s in report.suggestions.iter().take(8) {
            p.push_str(&format!("- {}\n", s.summary()));
        }
    }
    p
}

/// One line for the LCD and the preview: where it goes and what.
pub fn preview_line(cfg: &Config, prompt: &str, tracks: usize) -> String {
    format!(
        "SENDS {:.1} KB OF TEXT TO {} ({}): {} TRACKS, ROLES, LEVELS, SPECTRA, MASKING, GOAL. NO AUDIO.",
        prompt.len() as f32 / 1024.0,
        cfg.provider.name().to_uppercase(),
        cfg.model,
        tracks
    )
}
