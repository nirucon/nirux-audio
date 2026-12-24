//! "Fetch models": a provider's own model list, merged into the user's
//! list as new entries. Existing entries are never changed, so the user's
//! edits (names, prices, capabilities, defaults) stay as they are.
use crate::http::{Api, ApiConfig};
use crate::json::{self, Value};
use crate::models::{CliProgram, ModelEntry, ModelList, Provider};

/// One model a provider offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Fetched {
    pub id: String,
    /// The provider's display name, when it has one.
    pub display: String,
}

/// The address and headers that list a provider's models (a GET).
pub fn list_request(cfg: &ApiConfig) -> (String, Vec<(String, String)>) {
    let base = cfg.base_url.trim_end_matches('/');
    match cfg.provider {
        Api::Anthropic => (
            format!(
                "{}/v1/models?limit=1000",
                base.trim_end_matches("/v1/messages")
            ),
            vec![
                ("x-api-key".into(), cfg.api_key.clone()),
                ("anthropic-version".into(), "2023-06-01".into()),
            ],
        ),
        Api::Google => (
            format!("{base}/models?pageSize=1000"),
            vec![("x-goog-api-key".into(), cfg.api_key.clone())],
        ),
        _ => {
            let base = base.trim_end_matches("/chat/completions");
            let mut h = Vec::new();
            if !cfg.api_key.is_empty() {
                h.push(("authorization".into(), format!("Bearer {}", cfg.api_key)));
            }
            (format!("{base}/models"), h)
        }
    }
}

/// Model ids that are not chat models (embeddings, speech, images).
fn not_chat(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    [
        "embed",
        "whisper",
        "tts",
        "dall-e",
        "moderation",
        "image",
        "transcribe",
        "realtime",
        "ocr",
        "aqa",
        "imagen",
        "veo",
    ]
    .iter()
    .any(|w| id.contains(w))
}

/// A provider's model list answer.
pub fn parse_list(api: Api, status: u32, body: &str) -> Result<Vec<Fetched>, String> {
    let v = json::parse(body).map_err(|_| format!("HTTP {status}: not a model list"))?;
    if let Some(e) = v.get("error") {
        let msg = e
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| e.as_str())
            .unwrap_or("error");
        return Err(format!(
            "{status}: {}",
            msg.chars().take(140).collect::<String>()
        ));
    }
    if status >= 400 {
        return Err(format!("HTTP {status}"));
    }
    let mut out = Vec::new();
    match api {
        Api::Google => {
            for m in v.get("models").and_then(Value::as_arr).unwrap_or(&[]) {
                let chat = m
                    .get("supportedGenerationMethods")
                    .and_then(Value::as_arr)
                    .map(|a| a.iter().any(|x| x.as_str() == Some("generateContent")))
                    .unwrap_or(true);
                let id = m
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim_start_matches("models/");
                if chat && !id.is_empty() && !not_chat(id) {
                    out.push(Fetched {
                        id: id.to_string(),
                        display: m
                            .get("displayName")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    });
                }
            }
        }
        _ => {
            for m in v.get("data").and_then(Value::as_arr).unwrap_or(&[]) {
                let id = m.get("id").and_then(Value::as_str).unwrap_or("");
                if !id.is_empty() && !not_chat(id) {
                    out.push(Fetched {
                        id: id.to_string(),
                        display: m
                            .get("display_name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    });
                }
            }
        }
    }
    Ok(out)
}

/// `opencode models`: one `provider/model` a line.
pub fn parse_opencode_models(out: &str) -> Vec<Fetched> {
    out.lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && l.contains('/')
                && !l.contains(char::is_whitespace)
                && !l.starts_with('/')
        })
        .map(|l| Fetched {
            id: l.to_string(),
            display: String::new(),
        })
        .collect()
}

/// New entries for fetched models, modelled on `template` (the entry the
/// user fetched from: its provider, key file, address and capabilities).
pub fn entries_from(template: &ModelEntry, fetched: &[Fetched]) -> Vec<ModelEntry> {
    fetched
        .iter()
        .map(|f| {
            let name = match &template.provider {
                Provider::AgentCli { .. } => format!("{} {}", template.name, f.id),
                _ if !f.display.trim().is_empty() => f.display.trim().to_string(),
                _ => f.id.clone(),
            };
            ModelEntry {
                name,
                model_id: f.id.clone(),
                // Prices differ per model: never copied.
                caps: crate::models::Caps {
                    price_in: None,
                    price_out: None,
                    context: 0,
                    ..template.caps
                },
                ..template.clone()
            }
        })
        .collect()
}

fn same_model(a: &ModelEntry, b: &ModelEntry) -> bool {
    a.provider == b.provider && a.model_id.trim() == b.model_id.trim() && a.base_url == b.base_url
}

/// Add the entries the list does not have yet (same provider, model id
/// and address, or the same name), keeping every existing entry as it
/// is. Returns how many were added.
pub fn merge(list: &mut ModelList, new: Vec<ModelEntry>) -> usize {
    let mut added = 0;
    for mut e in new {
        if list.models.iter().any(|m| same_model(m, &e)) {
            continue;
        }
        if list.get(&e.name).is_some() {
            e.name = format!("{} ({})", e.name, e.model_id);
            if list.get(&e.name).is_some() {
                continue;
            }
        }
        list.models.push(e);
        added += 1;
    }
    added
}

/// Whether "fetch models" works for an entry, and how.
pub fn can_fetch(entry: &ModelEntry) -> bool {
    match &entry.provider {
        Provider::AgentCli { program } => *program == CliProgram::OpenCode,
        Provider::Mock { .. } => false,
        _ => true,
    }
}
