fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => println!("nirudaw {}", env!("CARGO_PKG_VERSION")),
        _ => std::process::exit(nirudaw::ui::run(&args)),
    }
}
