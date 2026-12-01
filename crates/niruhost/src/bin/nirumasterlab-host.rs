//! The NIRUMASTERLAB plugin host helper: one process per hosted plugin
//! (started by the app), the plugin scan helper and a self test.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(niruhost::host::main_with_args(&args));
}
