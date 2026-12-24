//! Recipes: ready-made prompts as files the user can edit, add to and
//! keep per project. A recipe is a small header, a `---` line and the
//! prompt:
//!
//! ```text
//! name = "Mix check"
//! scope = "numbers"            # comma separated: numbers, names,
//!                              # plugin_settings, lyrics, audio
//! task = "mix"                 # picks the default model: help, mix, master
//! output = "advice"            # answer, advice or actions
//! variables = "goal"           # comma separated, filled in as {goal}
//! ---
//! Check this mix. The goal: {goal}
//! ```
//!
//! Sources, later ones winning by file name: the built-in recipes, then
//! `$NIRUDAW_CONFIG/assist/recipes/`, then `PROJECT/assist/recipes/`.
use super::Scope;
use std::path::{Path, PathBuf};

/// What a recipe's answer is used as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Text only (usage help).
    Answer,
    /// Advice with reasons, no ops.
    Advice,
    /// Action cards (proposed ops).
    Actions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Builtin,
    User,
    Project,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    /// The file name without `.recipe`.
    pub id: String,
    pub name: String,
    pub scope: Vec<Scope>,
    pub default_task: String,
    pub output: Output,
    pub variables: Vec<String>,
    pub prompt: String,
    pub source: Source,
}

/// The built-in recipes (id, text).
pub const BUILTIN: &[(&str, &str)] = &[
    (
        "mix-check",
        include_str!("../../assist/recipes/mix-check.recipe"),
    ),
    (
        "how-do-i",
        include_str!("../../assist/recipes/how-do-i.recipe"),
    ),
    (
        "explain-plugin",
        include_str!("../../assist/recipes/explain-plugin.recipe"),
    ),
    // 1.6.0 assist-tools
    (
        "compare-reference",
        include_str!("../../assist/recipes/compare-reference.recipe"),
    ),
    (
        "dark-ambient-mix",
        include_str!("../../assist/recipes/dark-ambient-mix.recipe"),
    ),
    (
        "full-mix",
        include_str!("../../assist/recipes/full-mix.recipe"),
    ),
    (
        "gain-staging",
        include_str!("../../assist/recipes/gain-staging.recipe"),
    ),
    (
        "harshness",
        include_str!("../../assist/recipes/harshness.recipe"),
    ),
    (
        "low-end",
        include_str!("../../assist/recipes/low-end.recipe"),
    ),
    (
        "master-target",
        include_str!("../../assist/recipes/master-target.recipe"),
    ),
    (
        "mono-width",
        include_str!("../../assist/recipes/mono-width.recipe"),
    ),
    (
        "prep-for-master",
        include_str!("../../assist/recipes/prep-for-master.recipe"),
    ),
    (
        "session-cleanup",
        include_str!("../../assist/recipes/session-cleanup.recipe"),
    ),
    (
        "vocal-placement",
        include_str!("../../assist/recipes/vocal-placement.recipe"),
    ),
];

fn unquote(v: &str) -> String {
    let v = v.trim();
    v.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(v)
        .replace("\\\"", "\"")
}

fn list(v: &str) -> Vec<String> {
    unquote(v)
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

impl Recipe {
    pub fn parse(id: &str, text: &str, source: Source) -> Result<Recipe, String> {
        let (head, prompt) = text
            .split_once("\n---\n")
            .or_else(|| text.split_once("\n---\r\n"))
            .ok_or_else(|| format!("{id}: no --- line before the prompt"))?;
        let mut r = Recipe {
            id: id.to_string(),
            name: id.to_string(),
            scope: vec![Scope::Numbers],
            default_task: "mix".into(),
            output: Output::Advice,
            variables: Vec::new(),
            prompt: prompt.trim().to_string(),
            source,
        };
        for line in head.lines() {
            let line = line.split(" #").next().unwrap_or("").trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| format!("{id}: expected key = value: {line}"))?;
            match k.trim() {
                "name" => r.name = unquote(v),
                "scope" => {
                    let mut s = vec![Scope::Numbers];
                    for w in list(v) {
                        s.push(
                            Scope::parse(&w).ok_or_else(|| format!("{id}: unknown scope {w:?}"))?,
                        );
                    }
                    s.sort();
                    s.dedup();
                    r.scope = s;
                }
                "task" => r.default_task = unquote(v),
                "output" => {
                    r.output = match unquote(v).as_str() {
                        "answer" => Output::Answer,
                        "advice" => Output::Advice,
                        "actions" => Output::Actions,
                        o => return Err(format!("{id}: unknown output {o:?}")),
                    }
                }
                "variables" => r.variables = list(v),
                _ => {} // from a newer build
            }
        }
        if r.prompt.is_empty() {
            return Err(format!("{id}: an empty prompt"));
        }
        Ok(r)
    }

    /// The prompt with its variables filled in (missing ones left empty).
    pub fn fill(&self, vars: &[(&str, &str)]) -> String {
        let mut p = self.prompt.clone();
        for v in &self.variables {
            let val = vars
                .iter()
                .find(|(k, _)| k == v)
                .map(|(_, x)| *x)
                .unwrap_or("");
            p = p.replace(&format!("{{{v}}}"), val);
        }
        p
    }
}

/// `$NIRUDAW_CONFIG/assist/recipes`.
pub fn user_dir() -> PathBuf {
    super::dir().join("recipes")
}

fn read_dir(dir: &Path, source: Source, out: &mut Vec<Recipe>, errors: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "recipe"))
        .collect();
    files.sort();
    for f in files {
        let id = f
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        match std::fs::read_to_string(&f)
            .map_err(|e| e.to_string())
            .and_then(|t| Recipe::parse(&id, &t, source))
        {
            Ok(r) => {
                out.retain(|o| o.id != r.id);
                out.push(r);
            }
            Err(e) => errors.push(e),
        }
    }
}

/// Every recipe (built-in, the user's, the project's) and the files that
/// could not be read.
pub fn load_all(project_dir: Option<&Path>) -> (Vec<Recipe>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for (id, text) in BUILTIN {
        match Recipe::parse(id, text, Source::Builtin) {
            Ok(r) => out.push(r),
            Err(e) => errors.push(e),
        }
    }
    read_dir(&user_dir(), Source::User, &mut out, &mut errors);
    if let Some(d) = project_dir {
        read_dir(
            &d.join("assist").join("recipes"),
            Source::Project,
            &mut out,
            &mut errors,
        );
    }
    (out, errors)
}
