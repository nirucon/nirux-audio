//! `nirudaw assist ...`: the model list from a terminal (1.6.0 core).
//!
//! - `nirudaw assist models`: the entries, which can be used now, the
//!   defaults per task.
//! - `nirudaw assist test NAME`: "test this model" (one tiny request).
//! - `nirudaw assist fetch NAME`: add the provider's models to the list.
//! - `nirudaw assist spend`: this month's spend and the cap.
//!
//! Every command that can reach a model needs ASSIST turned on in
//! Settings (`assist.enabled`); keys are never printed.
use super::*;

const USAGE: &str = "usage: nirudaw assist models | test NAME | fetch NAME | spend\n";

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
        _ => {
            eprint!("{USAGE}");
            2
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
