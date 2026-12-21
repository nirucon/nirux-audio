//! The UI process: X11 windows and the four views (docs/NIRUDAW-DESIGN.md,
//! 8 and 9). (Owner: the UI work; the Edit and Live views: the editor
//! work.)
pub mod edit;
mod edit_audio;
mod edit_draw;
#[cfg(test)]
mod edit_tests;
pub mod live;
pub mod view;

/// Run the UI: connect to the engine (starting it when it is not
/// running), open the main window, return the exit code.
pub fn run(_args: &[String]) -> i32 {
    eprintln!("nirudaw: the UI is not built yet");
    1
}
