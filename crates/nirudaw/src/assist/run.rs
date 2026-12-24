//! The tools, answered (1.6.0): what a model gets back from read_project,
//! measure, get_plugin_params, propose_ops, render_preview and
//! compare_versions. The engine answers them (`control::assist`) for the
//! ASSIST panel and for `nirudaw mcp`; `nirudaw mcp` answers the read-only
//! ones itself from a project folder when no engine runs.
//!
//! Everything a tool returns goes to the model, so it passes the same
//! privacy rules as `assist::outgoing`: numbers always; names, plugin
//! settings and lyrics only within the request's scopes.
use super::cards::{self, Cards};
use super::measure::{self, Measurement};
use super::tools::Proposal;
use super::{AssistSettings, Scope};
use crate::model::Project;
use niruai::{Client, Error, Exchange, ModelEntry, Reply};
use serde_json::{json, Value};
use std::path::Path;

/// What a tool call works on.
pub struct Ctx<'a> {
    pub project: &'a Project,
    pub dir: &'a Path,
    pub scopes: &'a [Scope],
}

/// The tools that render (run on a thread of their own in the engine).
pub fn heavy(name: &str) -> bool {
    matches!(name, "measure" | "render_preview" | "compare_versions")
}

/// The tools `nirudaw mcp` may answer from a project folder alone.
pub fn read_only(name: &str) -> bool {
    matches!(
        name,
        "read_project" | "measure" | "get_plugin_params" | "compare_versions"
    )
}

fn num(args: &Value, k: &str) -> Option<f64> {
    args.get(k).and_then(Value::as_f64)
}

fn check_args(args: &Value, allowed: &[&str]) -> Result<(), String> {
    match args {
        Value::Null => Ok(()),
        Value::Object(m) => {
            for k in m.keys() {
                if !allowed.contains(&k.as_str()) {
                    return Err(format!("unknown argument {k:?}"));
                }
            }
            Ok(())
        }
        _ => Err("the arguments must be an object".into()),
    }
}

/// read_project: the privacy gate's view, the targets and the style
/// profile (numbers).
pub fn read_project(ctx: &Ctx) -> Value {
    let o = super::outgoing(ctx.scopes, ctx.project, &niruai::Caps::default());
    let mut v: Value = serde_json::from_str(&o.text).unwrap_or(json!({}));
    let tm = crate::tempo::TempoMap::new(&ctx.project.time, ctx.project.sample_rate);
    let end = ctx.project.end_beat(&tm);
    v["end_beat"] = json!((end * 100.0).round() / 100.0);
    v["seconds"] = json!(
        (tm.beat_to_sample(end) / ctx.project.sample_rate.max(1) as f64 * 10.0).round() / 10.0
    );
    v["targets"] = json!(measure::targets()
        .iter()
        .map(|t| t.name.clone())
        .collect::<Vec<_>>());
    if let Some(s) = super::style::load() {
        v["style"] = serde_json::to_value(s).unwrap_or(Value::Null);
    }
    v
}

/// get_plugin_params: the parameter list of a slot; the values only when
/// plugin settings may be shared.
pub fn plugin_params(ctx: &Ctx, args: &Value) -> Result<Value, String> {
    check_args(args, &["slot"])?;
    let id = args
        .get("slot")
        .and_then(Value::as_u64)
        .ok_or("slot: a slot id")? as u32;
    let s = ctx.project.slot(id).ok_or(format!("no plugin slot {id}"))?;
    let e = crate::plugins::find(&s.plugin).ok_or(format!("unknown plugin {}", s.plugin))?;
    let values = ctx.scopes.contains(&Scope::PluginSettings).then(|| {
        let mut got = Vec::new();
        e.with_values(&s.state, |v| {
            got = v.to_vec();
            got.clone()
        });
        got
    });
    use niruaudio::param::{Kind, Unit};
    let params: Vec<Value> = e
        .params
        .iter()
        .enumerate()
        .filter(|(_, q)| q.automatable)
        .map(|(i, q)| {
            let unit = match q.unit {
                Unit::Db => "dB",
                Unit::Percent => "%",
                Unit::Signed => "signed",
                Unit::Hz => "Hz",
                Unit::Ms => "ms",
                Unit::Lufs => "LUFS",
                Unit::None => "",
            };
            let mut v = json!({
                "key": q.key, "name": q.name, "min": q.min, "max": q.max,
                "default": q.default, "unit": unit,
            });
            match q.kind {
                Kind::Choice(c) => v["choices"] = json!(c),
                Kind::Toggle => v["toggle"] = json!(true),
                Kind::Float { .. } => {}
            }
            if let Some(vals) = &values {
                if let Some(x) = vals.get(i) {
                    v["value"] = json!(x);
                }
            }
            v
        })
        .collect();
    let mut out = json!({
        "slot": id, "plugin": s.plugin, "bypass": s.bypass, "params": params,
    });
    if values.is_none() {
        out["note"] = json!("values hidden: the user has not shared plugin settings");
    }
    Ok(out)
}

/// propose_ops: a validated proposal becomes a pending card.
pub fn propose(
    ctx: &Ctx,
    args: &Value,
    cards: &mut Cards,
    source: &str,
    model: &str,
) -> Result<u32, String> {
    let p = Proposal::parse(&args.to_string())?;
    // Validated and tried on a scratch copy, so what would fail at APPLY
    // (a send that is there already) goes back to the model now.
    cards::resolve(&p, ctx.project).map_err(|e| e.join("; "))?;
    Ok(cards.add(ctx.project, p, source, model))
}

/// The tracks a proposal touches (measured before and after it).
pub fn touched(p: &Proposal, project: &Project) -> Vec<u32> {
    use super::tools::ProposedOp as P;
    let mut v: Vec<u32> = Vec::new();
    let owner = |slot: u32| {
        project
            .tracks
            .iter()
            .find(|t| t.slots().any(|s| s.id == slot))
            .map(|t| t.id)
    };
    for o in &p.ops {
        let t = match o {
            P::SetVolume { track, .. }
            | P::SetGain { track, .. }
            | P::SetPan { track, .. }
            | P::SetMute { track, .. }
            | P::SetPhase { track, .. }
            | P::AddPlugin { track, .. }
            | P::AddSend { track, .. }
            | P::SetSend { track, .. }
            | P::ChangeVolume { track, .. }
            | P::ChangeGain { track, .. }
            | P::ChangeSend { track, .. } => Some(*track),
            P::BypassPlugin { slot, .. }
            | P::RemovePlugin { slot }
            | P::SetPluginParam { slot, .. } => owner(*slot),
            _ => None,
        };
        if let Some(t) = t.filter(|t| *t != 0 && project.track(*t).is_some()) {
            if !v.contains(&t) {
                v.push(t);
            }
        }
    }
    v.truncate(8);
    v
}

/// The range args of measure and render_preview.
fn beats(ctx: &Ctx, args: &Value) -> (f64, f64) {
    measure::range(ctx.project, num(args, "from_beat"), num(args, "to_beat"))
}

/// measure.
pub fn measure(ctx: &Ctx, args: &Value) -> Result<Measurement, String> {
    check_args(args, &["tracks", "from_beat", "to_beat", "target"])?;
    let tracks: Vec<u32> = match args.get("tracks") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| x.as_u64().map(|x| x as u32).ok_or("tracks: track ids"))
            .collect::<Result<_, _>>()?,
        _ => return Err("tracks: a list of track ids".into()),
    };
    if tracks.len() > 16 {
        return Err("at most 16 tracks at a time".into());
    }
    let target = match args.get("target").and_then(Value::as_str) {
        None => None,
        Some(n) => Some(measure::target(n).ok_or(format!("no target {n:?}"))?),
    };
    let (a, b) = beats(ctx, args);
    measure::measure(ctx.project, ctx.dir, &tracks, a, b, target.as_ref())
}

/// The longest preview (seconds).
pub const PREVIEW_SECS: f64 = 30.0;

/// The preview files of card `id` (before, after), for the panel's A/B.
pub fn preview_files(dir: &Path, id: u32) -> (std::path::PathBuf, std::path::PathBuf) {
    let d = dir.join("assist");
    (
        d.join(format!("preview-{id}-before.wav")),
        d.join(format!("preview-{id}-after.wav")),
    )
}

/// render_preview: card `proposal` rendered before and after over the
/// range (at most `PREVIEW_SECS`), the after level matched to the before
/// so the A/B compares the sound, not the loudness. The files go to
/// `PROJECT/assist/` for the panel; the model gets the numbers.
pub fn render_preview(ctx: &Ctx, args: &Value, cards: &Cards) -> Result<Value, String> {
    check_args(args, &["proposal", "from_beat", "to_beat"])?;
    let id = args
        .get("proposal")
        .and_then(Value::as_u64)
        .ok_or("proposal: a card id")? as u32;
    let card = cards.get(id).ok_or(format!("no card {id}"))?;
    let (_, after) = cards::resolve(&card.proposal, ctx.project).map_err(|e| e.join("; "))?;
    let p = ctx.project;
    let tm = crate::tempo::TempoMap::new(&p.time, p.sample_rate);
    let (a, mut b) = beats(ctx, args);
    let max_b = tm.sample_to_beat(tm.beat_to_sample(a) + PREVIEW_SECS * p.sample_rate as f64);
    b = b.min(max_b);
    let (bl, br) = crate::export::render_range(p, ctx.dir, None, a, b);
    let (mut al, mut ar) = crate::export::render_range(&after, ctx.dir, None, a, b);
    let sb = measure::stats(&bl, &br, p.sample_rate);
    let sa = measure::stats(&al, &ar, p.sample_rate);
    let gain = if sb.silent() || sa.silent() {
        0.0
    } else {
        (sb.lufs - sa.lufs).clamp(-24.0, 24.0)
    };
    let g = 10f32.powf(gain / 20.0);
    for x in al.iter_mut().chain(ar.iter_mut()) {
        *x *= g;
    }
    let (fb, fa) = preview_files(ctx.dir, id);
    if let Some(d) = fb.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    crate::engine::media::write_wav_f32(&fb, p.sample_rate, &[&bl, &br])?;
    crate::engine::media::write_wav_f32(&fa, p.sample_rate, &[&al, &ar])?;
    Ok(json!({
        "proposal": id,
        "from_beat": a,
        "to_beat": b,
        "before": sb,
        "after": sa,
        "level_match_db": (gain * 10.0).round() / 10.0,
    }))
}

/// A version by its name in compare_versions: "current", "AI mix N"
/// ("ai-mix-N") or a file name from the versions list.
pub fn load_named(project: &Project, dir: &Path, name: &str) -> Result<Project, String> {
    let n = name.trim();
    if n.eq_ignore_ascii_case("current") || n.is_empty() {
        return Ok(project.clone());
    }
    let lower = n.to_ascii_lowercase().replace(' ', "-");
    if let Some(k) = lower
        .strip_prefix("ai-mix-")
        .and_then(|k| k.parse::<u32>().ok())
    {
        let f = cards::ai_version_file(dir, k).ok_or(format!("no AI mix {k}"))?;
        return crate::project::load_version(dir, &f);
    }
    crate::project::load_version(dir, n)
}

/// compare_versions: both versions' mix numbers and the change.
pub fn compare(ctx: &Ctx, args: &Value) -> Result<Value, String> {
    check_args(args, &["a", "b"])?;
    let get = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("current");
    let pa = load_named(ctx.project, ctx.dir, get("a"))?;
    let pb = load_named(ctx.project, ctx.dir, get("b"))?;
    let (a0, a1) = measure::range(&pa, None, None);
    let (b0, b1) = measure::range(&pb, None, None);
    let ma = measure::measure(&pa, ctx.dir, &[], a0, a1, None)?;
    let mb = measure::measure(&pb, ctx.dir, &[], b0, b1, None)?;
    Ok(json!({
        "a": ma.mix,
        "b": mb.mix,
        "change": measure::diff(&ma, &mb),
    }))
}

/// Answer a tool that needs no engine state beyond the project (every
/// tool but propose_ops; render_preview needs `cards`).
pub fn call(ctx: &Ctx, name: &str, args: &Value, cards: &Cards) -> Result<Value, String> {
    match name {
        "read_project" => {
            check_args(args, &[])?;
            Ok(read_project(ctx))
        }
        "get_plugin_params" => plugin_params(ctx, args),
        "measure" => measure(ctx, args).map(|m| serde_json::to_value(m).unwrap_or(Value::Null)),
        "render_preview" => render_preview(ctx, args, cards),
        "compare_versions" => compare(ctx, args),
        "propose_ops" => Err("propose_ops needs the running NIRUDAW".into()),
        o => Err(format!("no tool {o:?}")),
    }
}

/// The system text of a second opinion.
pub const SECOND_OPINION: &str =
    "You are a second mixing engineer checking another model's change \
to a song in NIRUDAW. You get the change (ops with a reason) and the measurements before and \
after it, numbers only. Say in at most five short sentences whether the change helped, what it \
may have made worse, and whether you would keep it. Do not propose new ops.";

/// The numbers of an applied card for a second model (no names).
pub fn second_opinion_text(card: &cards::Card) -> String {
    json!({
        "reason": card.reason,
        "ops": card.proposal.ops,
        "before": card.before.as_ref().map(|m| &m.mix),
        "after": card.after.as_ref().map(|m| &m.mix),
        "change": card.change,
    })
    .to_string()
}

/// Ask `entry` (another model than the one that proposed it) about an
/// applied card. Goes out through `assist::send`, so it is refused while
/// ASSIST is off or on MANUAL.
pub fn second_opinion(
    settings: &AssistSettings,
    entry: &ModelEntry,
    card: &cards::Card,
) -> Result<Reply, Error> {
    let ex = Exchange::new("mix", SECOND_OPINION).user(&second_opinion_text(card));
    super::send(settings, entry, &ex)
}

/// `second_opinion` through a given client (tests, or an adapter the
/// caller already holds).
pub fn second_opinion_with(client: &dyn Client, card: &cards::Card) -> Result<Reply, Error> {
    let ex = Exchange::new("mix", SECOND_OPINION).user(&second_opinion_text(card));
    client.send(&ex)
}

/// One tool call a conversation made (for the log and the tests).
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub name: String,
    pub args: Value,
    pub ok: bool,
    pub result: String,
}

/// Run a conversation with tools: send `ex`, answer the model's tool
/// calls with `tool`, send again, until it answers without tool calls (or
/// after `max_turns`). The final reply and every call made.
pub fn drive(
    client: &dyn Client,
    mut ex: Exchange,
    tool: &mut dyn FnMut(&str, &Value) -> Result<Value, String>,
    max_turns: usize,
) -> Result<(Reply, Vec<Step>), Error> {
    let mut steps = Vec::new();
    for _ in 0..max_turns.max(1) {
        let reply = client.send(&ex)?;
        if reply.tool_calls.is_empty() {
            return Ok((reply, steps));
        }
        ex.messages.push(niruai::Message {
            role: niruai::Role::Assistant,
            content: reply.text.clone(),
            tool_call_id: None,
            tool_calls: reply.tool_calls.clone(),
            attachments: Vec::new(),
        });
        for c in &reply.tool_calls {
            let args: Value = serde_json::from_str(&c.arguments.to_json()).unwrap_or(Value::Null);
            let r = tool(&c.name, &args);
            let (ok, text) = match &r {
                Ok(v) => (true, v.to_string()),
                Err(e) => (false, format!("error: {e}")),
            };
            ex.messages.push(niruai::Message::tool_result(&c.id, &text));
            steps.push(Step {
                name: c.name.clone(),
                args,
                ok,
                result: text,
            });
        }
    }
    Err(Error::new(
        niruai::ErrorKind::Provider,
        format!("no answer after {max_turns} turns"),
    ))
}
