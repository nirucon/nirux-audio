//! Pictures of the editor for checking the layout:
//!   cargo run -p nirurig --example snap -- THEME OUT.png [SCALE] [MENU]
//! NIRUAUDIO_SNAP_PAGE=1 shows the RIG page, 2 the POST page.
//! NIRURIG_SNAP_BROWSER="SOURCE|SEARCH|SELECTED" opens the preset browser
//! on a source with a search typed and a preset under the keyboard.
//! NIRURIG_SNAP_PICKER="SLOT|HOVER" opens the pedal type picker on a slot
//! (0 to 5) with a kind index under the mouse.
fn main() {
    if let Ok(b) = std::env::var("NIRURIG_SNAP_BROWSER") {
        let mut f = b.split('|');
        let src = f.next().unwrap_or("factory");
        let query = f.next().unwrap_or("");
        let sel = f.next().filter(|s| !s.is_empty());
        nirurig::ui::preview_browser(src, query, sel);
    }
    if let Ok(p) = std::env::var("NIRURIG_SNAP_PICKER") {
        let mut f = p.split('|');
        let slot = f.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let hover = f.next().and_then(|s| s.parse().ok());
        nirurig::ui::preview_picker(slot, hover);
    }
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a.get(1).map(String::as_str).unwrap_or("nirurig.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    niruaudio::devtools::snap::<nirurig::NiruRig>(
        theme,
        std::path::Path::new(out),
        scale,
        a.get(3).map(String::as_str),
    );
}
