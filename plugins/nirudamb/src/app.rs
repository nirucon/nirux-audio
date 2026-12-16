//! Helpers of the standalone app (`bin/nirudamb.rs`) that the tests can
//! reach: one running app per user, the SETUP page's short device list,
//! what the routing table shows when not every device is heard, and the
//! error shown when there is no window.
use crate::routing::RouteRow;
use std::path::PathBuf;

pub use niruio::app::{advanced_device, claim, Instance, EXIT_NO_WINDOW, EXIT_RUNNING};

/// The lock file that keeps one app running per user.
pub fn lock_path() -> PathBuf {
    niruio::app::lock_path_for("nirudamb")
}

/// What the routing table shows when the app does not hear every device
/// (`--midi none`, or one device chosen with `--midi`): the devices not
/// heard are shown off, as they are.
pub fn mute_unheard(rows: &mut [RouteRow], heard: impl Fn(&RouteRow) -> bool) {
    for r in rows.iter_mut() {
        if !heard(r) {
            r.mask = 0;
        }
    }
}

/// The message for a window that could not be opened.
pub fn no_window_text(err: &str) -> String {
    niruio::app::no_window_text_for("NIRUDAMB", err)
}

/// A desktop notification through notify-send, when there is one.
pub fn notify(summary: &str, body: &str) {
    niruio::app::notify_as("NIRUDAMB", summary, body)
}
