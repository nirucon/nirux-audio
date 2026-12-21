//! A stand-in engine for the UI's tests and pictures (no sound):
//! `cargo run --example fake_engine -- [--first-start] [--template empty|synth|ensamverk] DIR`.
//! It listens on `ipc::socket_path()` (set `NIRUDAW_SOCKET` to use another
//! socket) and keeps its demo media in DIR.
use nirudaw::ipc::Template;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let first = args.iter().any(|a| a == "--first-start");
    let t = match args
        .iter()
        .position(|a| a == "--template")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
    {
        Some("empty") => Template::Empty,
        Some("synth") => Template::SynthAndAudio,
        _ => Template::Ensamverk,
    };
    let mut dir = std::env::temp_dir()
        .join("nirudaw-fake")
        .display()
        .to_string();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--template" {
            i += 1;
        } else if !args[i].starts_with("--") {
            dir = args[i].clone();
        }
        i += 1;
    }
    let dir = std::path::PathBuf::from(dir);
    let fake = nirudaw::ui::fake::Fake::new(&dir, t, first);
    if let Err(e) = fake.serve(&nirudaw::ipc::socket_path()) {
        eprintln!("fake engine: {e}");
        std::process::exit(1);
    }
}
