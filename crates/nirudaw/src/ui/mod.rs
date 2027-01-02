//! The UI process: X11 windows and the four views (docs/NIRUDAW-DESIGN.md,
//! 8 and 9). (Owner: the UI work; the Edit and Live views: the editor
//! work.)
pub mod app;
// 1.5.2 perf-ui
pub mod bench;
pub mod chains; // 1.19 editx
pub mod checklist;
pub mod clickset; // 1.6.4 click
pub mod clipmenu;
// 1.11.0 tools (cmdpal, cmds) and proj (comps_ui)
pub mod cmdpal;
pub mod cmds;
pub mod comps_ui;
// 1.5.1 align
pub mod aligntools;
// 1.6.0 ui
pub mod assist_ui;
pub mod autolanes; // 1.12.0 auto
pub mod cliptools;
pub mod clock;
pub mod config;
pub mod conn;
pub mod console;
pub mod diskpanel;
mod drum;
mod drumhint; // 1.7.0 timing
pub mod edit;
mod edit_audio;
mod edit_comp;
mod edit_draw;
mod edit_env;
mod edit_nav; // 1.11.0 nav
#[cfg(test)]
mod edit_tests;
mod edit_warp; // 1.10.0 quant
#[cfg(test)]
mod edit_warp_tests; // 1.10.0 quant
#[cfg(test)]
mod edmix_tests; // 1.6.3 edmix
#[doc(hidden)]
pub mod fake;
pub mod feelui; // 1.16 feel
pub mod folders_ui; // 1.6.2 folders
pub mod fxcpu; // 1.19 cpu + mix
pub mod gang; // 1.19 mix
pub mod glide;
pub mod handles;
pub mod inserts; // 1.6.6 mix
pub mod keymap;
pub mod kitsui; // 1.20 kits
pub mod lanes;
pub mod live;
pub mod loadui;
pub mod lyrics_lane;
pub mod mediaindex; // 1.19 browse
pub mod menu;
pub mod mix;
pub mod mixlook; // 1.17 mix
pub mod mixvers_ui; // 1.17 mix
#[cfg(test)]
mod nav_tests; // 1.11.0 nav
pub mod newtrack; // 1.6.6 tracks
pub mod outs_ui; // 1.6.1 outs
pub mod panels;
pub mod peaks;
#[cfg(test)]
mod peaks_tests; // 1.7.0 perf
pub mod perfpop;
pub mod presets;
pub mod quitask; // 1.12.1 quit
pub mod reclive;
pub mod record;
pub mod recover; // 1.20 recover
pub mod refs_ui; // 1.20 refs
pub mod routing; // 1.19 mix
pub mod samples;
pub mod scrollbar; // 1.11.0 nav
pub mod seg;
pub mod sessionline; // 1.17 session
pub mod shapes;
pub mod sizes; // 1.6.2 sizes
pub mod smooth; // 1.11.0 nav
pub mod snap; // 1.6.2 snap
pub mod songs_lane;
pub mod spectro; // 1.19 spectrum
pub mod stripsui; // 1.8.0 strips
pub mod taketools;
pub mod tempo_lane;
pub mod trackexport;
pub mod trackmenu;
pub mod view;
pub mod widgets;
pub mod win;
pub mod xfbox;
pub mod zoomgroup; // 1.11.0 tools

/// Run the UI: connect to the engine (starting it when it is not
/// running), open the main window, return the exit code.
///
/// `--no-engine-start` (or `NIRUDAW_NO_SPAWN=1`) only connects: the UI
/// waits for an engine someone else starts (tests use the fake engine).
pub fn run(args: &[String]) -> i32 {
    // 1.17 library sync: library changes from other computers first.
    let _ = crate::vault::library_before_start();
    let spawn = !args.iter().any(|a| a == "--no-engine-start")
        && std::env::var_os("NIRUDAW_NO_SPAWN").is_none();
    match app::App::new(spawn) {
        Ok(mut a) => a.run(),
        Err(e) => {
            eprintln!("nirudaw: {e}");
            1
        }
    }
}
