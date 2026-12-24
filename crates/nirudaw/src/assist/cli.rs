//! `nirudaw assist ...`: the model list from a terminal (1.6.0 core).
//!
//! - `nirudaw assist models`: the entries, which can be used now, the
//!   defaults per task.
//! - `nirudaw assist test NAME`: "test this model" (one tiny request).
//! - `nirudaw assist fetch NAME`: add the provider's models to the list.
//! - `nirudaw assist spend`: this month's spend and the cap.
//! - `nirudaw assist ask [--model NAME] [--send] QUESTION`: a help
//!   question about the running NIRUDAW's project; without `--send` only
//!   "what will be sent" is printed (1.6.0 ui).
//! - `nirudaw assist recipe ID [--model NAME] [--send] [GOAL]`: a recipe
//!   the same way; its proposals become cards in the running NIRUDAW.
//! - `nirudaw assist cards | apply ID|all | skip ID | undo ID | user-mix`:
//!   the running NIRUDAW's action cards.
//!
//! Every command that can reach a model needs ASSIST turned on in
//! Settings (`assist.enabled`); keys are never printed.
use super::*;

const USAGE: &str = "usage: nirudaw assist models | test NAME | fetch NAME | spend
       nirudaw assist ask [--model NAME] [--send] QUESTION
       nirudaw assist recipe ID [--model NAME] [--send] [GOAL]
       nirudaw assist cards | apply ID|all | skip ID | undo ID | user-mix
";

pub fn run(args: &[String]) -> i32 {
    let settings = crate::devices::Settings::load().assist;
    match args.first().map(String::as_str) {
        Some("models") => models(),
        Some("test") if args.len() >= 2 => test(&settings, &args[1..].join(" ")),
        Some("fetch") if args.len() >= 2 => fetch(&settings, &args[1..].join(" ")),
        Some("spend") => {
            let (spent, cap) = month_spend(&settings);
            match cap {
                Some(c) => println!("this month: ${spent:.2} of a ${c:.2} cap"),
                None => println!("this month: ${spent:.2} (no monthly cap set)"),
            }
            0
        }
        Some("ask") => request_cmd(&settings, None, &args[1..]),
        Some("recipe") if args.len() >= 2 => request_cmd(&settings, Some(&args[1]), &args[2..]),
        Some("cards") => cards_cmd(None),
        Some("apply") if args.len() == 2 => match args[1].as_str() {
            "all" => cards_cmd(Some(wire::AssistCmd::ApplyAll)),
            n => card_id(n).map_or(2, |card| cards_cmd(Some(wire::AssistCmd::Apply { card }))),
        },
        Some("skip") if args.len() == 2 => {
            card_id(&args[1]).map_or(2, |card| cards_cmd(Some(wire::AssistCmd::Dismiss { card })))
        }
        Some("undo") if args.len() == 2 => {
            card_id(&args[1]).map_or(2, |card| cards_cmd(Some(wire::AssistCmd::Undo { card })))
        }
        Some("user-mix") => cards_cmd(Some(wire::AssistCmd::UserMix)),
        _ => {
            eprint!("{USAGE}");
            2
        }
    }
}

fn card_id(s: &str) -> Option<u32> {
    let n = s.parse().ok();
    if n.is_none() {
        eprintln!("nirudaw assist: {s:?} is not a card number");
    }
    n
}

/// The running NIRUDAW's project and folder.
fn engine_project() -> Result<(Project, std::path::PathBuf), String> {
    use crate::ipc::{send, Framer, FromEngine, ToEngine};
    let mut s = crate::control::connect(false)
        .map_err(|_| "NIRUDAW is not running (start it first)".to_string())?;
    send(
        &mut s,
        &ToEngine::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            pid: std::process::id(),
        },
    )
    .map_err(|e| e.to_string())?;
    let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(500)));
    let t = std::time::Instant::now();
    let mut f = Framer::default();
    while t.elapsed() < std::time::Duration::from_secs(20) {
        let _ = f.fill(&mut s);
        while let Some(m) = f.next::<FromEngine>() {
            if let Ok(FromEngine::Project { project, dir, .. }) = m {
                return Ok((project, dir));
            }
        }
    }
    Err("NIRUDAW did not answer".into())
}

/// Send an ASSIST command (or none) and print the cards after it.
fn cards_cmd(cmd: Option<wire::AssistCmd>) -> i32 {
    use crate::ipc::{send, Framer, FromEngine, ToEngine};
    let Ok(mut s) = crate::control::connect(false) else {
        eprintln!("nirudaw assist: NIRUDAW is not running");
        return 1;
    };
    let changes = cmd.is_some();
    for c in cmd.into_iter().chain([wire::AssistCmd::Cards]) {
        if send(&mut s, &ToEngine::Assist { cmd: c }).is_err() {
            eprintln!("nirudaw assist: NIRUDAW went away");
            return 1;
        }
        if changes {
            // Let the engine finish the change before the list is asked.
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
    let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(500)));
    let t = std::time::Instant::now();
    let mut f = Framer::default();
    let mut last = None;
    while t.elapsed() < std::time::Duration::from_secs(if changes { 3 } else { 10 }) {
        let _ = f.fill(&mut s);
        while let Some(m) = f.next::<FromEngine>() {
            match m {
                Ok(FromEngine::Message { text, error }) => {
                    if error {
                        eprintln!("{text}");
                    } else {
                        println!("{text}");
                    }
                }
                Ok(FromEngine::Assist {
                    ev:
                        wire::AssistEvent::Cards {
                            list,
                            ai_mix,
                            user_mix,
                        },
                }) => last = Some((list, ai_mix, user_mix)),
                _ => {}
            }
        }
        if last.is_some() && !changes {
            break;
        }
    }
    let Some((list, ai_mix, user_mix)) = last else {
        eprintln!("nirudaw assist: no cards came (is ASSIST on, at STEP or FULL?)");
        return 1;
    };
    if let Some(n) = ai_mix {
        println!(
            "AI mix {n}; your mix is kept as {}",
            user_mix.as_deref().unwrap_or("?")
        );
    }
    if list.is_empty() {
        println!("no cards");
    }
    for c in &list {
        println!(
            "card {} [{:?}] {}{}",
            c.id,
            c.state,
            if c.model.is_empty() { "" } else { "from " },
            c.model
        );
        println!("  why: {}", c.reason);
        for l in &c.lines {
            println!("  - {l}");
        }
        if let Some(ch) = &c.change {
            println!("  measured change: {ch}");
        }
        for k in &c.check {
            println!("  the meters disagree: {k}");
        }
    }
    0
}

/// `ask` and `recipe`: build the request as the panel does, print what
/// will be sent, and with `--send` send it and print the answer.
fn request_cmd(settings: &AssistSettings, recipe: Option<&String>, args: &[String]) -> i32 {
    use crate::ui::assist_ui::{exact_text, AssistUi, Kind};
    if !settings.active() {
        eprintln!("nirudaw assist: ASSIST is off or on MANUAL (Settings > ASSIST)");
        return 1;
    }
    let mut model = None;
    let mut go = false;
    let mut words = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--model" => model = it.next().cloned(),
            "--send" => go = true,
            w => words.push(w.to_string()),
        }
    }
    let input = words.join(" ");
    let (project, pdir) = match engine_project() {
        Ok(x) => x,
        Err(e) => {
            eprintln!("nirudaw assist: {e}");
            return 1;
        }
    };
    let mut a = AssistUi::new();
    a.load();
    a.load_lists(Some(&pdir));
    let kind = match recipe {
        None => Kind::Ask,
        Some(id) => match a.recipes.iter().find(|r| &r.id == id) {
            Some(r) => Kind::Recipe(r.id.clone(), r.output),
            None => {
                eprintln!(
                    "nirudaw assist: no recipe {id:?}; there are: {}",
                    a.recipes
                        .iter()
                        .map(|r| r.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                return 1;
            }
        },
    };
    if let Some(m) = &model {
        if a.models.get(m).is_none() {
            eprintln!("nirudaw assist: no model called {m:?} (see nirudaw assist models)");
            return 1;
        }
        let task = match &kind {
            Kind::Ask => "help".to_string(),
            Kind::Recipe(id, _) => a
                .recipes
                .iter()
                .find(|r| &r.id == id)
                .map(|r| r.default_task.clone())
                .unwrap_or_else(|| "mix".into()),
        };
        a.models.set_default(&task, m);
    }
    if let Err(e) = a.prepare(kind, &input, &project) {
        eprintln!("nirudaw assist: {e}");
        return 1;
    }
    let Some(p) = a.prepared.clone() else {
        return 1;
    };
    let cost = if p.entry.provider.is_subscription() {
        "on your own subscription".to_string()
    } else {
        a.estimate()
            .map(|c| format!("about ${c:.3}"))
            .unwrap_or_else(|| "cost unknown".into())
    };
    println!(
        "WHAT WILL BE SENT: to {}, {:.1} KB, {cost}; {}",
        p.entry.name,
        p.bytes as f64 / 1024.0,
        p.out.preview_text
    );
    if !go {
        println!("{}", exact_text(&p.ex));
        println!("(add --send to send it)");
        return 0;
    }
    if let Some(why) = a.blocked() {
        eprintln!("nirudaw assist: {why}");
        return 1;
    }
    let t = std::time::Instant::now();
    let name = p.entry.name.clone();
    let mut tool = request::engine_tool(&name);
    match request::request(settings, &p.entry, p.ex, &mut tool) {
        Ok(ans) => {
            println!("answer ({:.1} s):", t.elapsed().as_secs_f32());
            println!("{}", ans.reply.text.trim());
            for st in &ans.steps {
                println!(
                    "tool {} {}: {}",
                    st.name,
                    if st.ok { "ok" } else { "refused" },
                    st.result.chars().take(160).collect::<String>()
                );
            }
            if let Some(c) = ans.reply.cost {
                println!("cost: ${c:.4}");
            }
            if ans.via_mcp || ans.steps.iter().any(|s| s.name == "propose_ops") {
                cards_cmd(None);
            }
            0
        }
        Err(e) => {
            eprintln!("nirudaw assist: {e}");
            1
        }
    }
}

fn models() -> i32 {
    let list = match load_models() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("nirudaw assist: {e}");
            return 1;
        }
    };
    let base = dir();
    for m in &list.models {
        let state = match &m.provider {
            Provider::AgentCli { program } => match program.find() {
                Some(_) => "installed, uses your own login".to_string(),
                None => "not installed (hidden)".to_string(),
            },
            Provider::Mock { .. } => "mock".to_string(),
            _ if m.has_key(&base) => "key file present".to_string(),
            _ => "no key file".to_string(),
        };
        let model = if m.model_id.is_empty() {
            "(the program's default)".to_string()
        } else {
            m.model_id.clone()
        };
        println!(
            "{:<34} {:<17} {:<34} {state}",
            m.name,
            m.provider.name(),
            model
        );
    }
    for (task, name) in &list.defaults {
        println!("default for {task}: {name}");
    }
    0
}

fn find(name: &str) -> Result<ModelEntry, String> {
    let list = load_models()?;
    list.get(name)
        .cloned()
        .ok_or_else(|| format!("no model called {name:?} (see nirudaw assist models)"))
}

fn test(settings: &AssistSettings, name: &str) -> i32 {
    let entry = match find(name) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("nirudaw assist: {e}");
            return 1;
        }
    };
    match test_model(settings, &entry) {
        Ok(r) => {
            println!("{}: {}", entry.name, if r.ok { "OK" } else { "FAILED" });
            println!("time: {} ms", r.millis);
            match r.tools_ok {
                Some(true) => println!("tool calls: work"),
                Some(false) => println!("tool calls: the model did not call the tool"),
                None => println!("tool calls: not tested"),
            }
            println!("answer: {}", r.reply);
            if r.input_tokens + r.output_tokens > 0 {
                println!("tokens: {} in, {} out", r.input_tokens, r.output_tokens);
            }
            if let Some(c) = r.cost {
                println!("cost: ${c:.4}");
            } else if entry.provider.is_subscription() {
                println!("cost: on your own subscription");
            }
            if r.ok {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!("nirudaw assist: {e}");
            1
        }
    }
}

fn fetch(settings: &AssistSettings, name: &str) -> i32 {
    match fetch_models(settings, name) {
        Ok(n) => {
            println!("{n} new models added to {}", models_path().display());
            0
        }
        Err(e) => {
            eprintln!("nirudaw assist: {e}");
            1
        }
    }
}
