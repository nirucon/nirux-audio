//! Pictures of the editor for checking the layout:
//!   cargo run -p niru4tdarkness --example snap -- THEME OUT.png [SCALE] [MENU]
//! NIRUAUDIO_SNAP_PAGE=N picks the page; NIRU4T_SNAP_APP=1 draws the
//! standalone app's editor with its LIVE and SETUP pages.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("niru4tdarkness.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    if std::env::var("NIRU4T_SNAP_APP").as_deref() == Ok("1") {
        niru4tdarkness::STANDALONE.store(true, std::sync::atomic::Ordering::Release);
    }
    niruaudio::devtools::snap::<niru4tdarkness::Niru4T>(
        theme,
        std::path::Path::new(out),
        scale,
        a.get(3).map(String::as_str),
    );
}
