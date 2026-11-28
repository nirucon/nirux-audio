//! Pictures of the editor for checking the layout:
//!   cargo run -p nirumix --example snap -- THEME OUT.png [SCALE] [MENU]
//! A small synthetic doom mix is put in the registry first, so the Mix view
//! has tracks to show. NIRUMIX_VIEW=0..3 shows another view, and
//! NIRUMIX_KEYBOARD=text the on-screen keyboard.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirumix.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    nirumix::demo::populate();
    if let Some(v) = std::env::var("NIRUMIX_VIEW")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
    {
        nirumix::ui::FORCE_VIEW.store(v, std::sync::atomic::Ordering::Relaxed);
    }
    if let Ok(t) = std::env::var("NIRUMIX_KEYBOARD") {
        if let Ok(mut k) = nirumix::ui::FORCE_KEYBOARD.lock() {
            *k = Some(t);
        }
    }
    niruaudio::devtools::snap::<nirumix::NiruMix>(
        theme,
        std::path::Path::new(out),
        scale,
        a.get(3).map(String::as_str),
    );
}
