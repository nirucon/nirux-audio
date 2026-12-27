//! Pictures of the editor for checking the layout:
//!   cargo run -p nirurig --example snap -- THEME OUT.png [SCALE] [MENU]
//! NIRUAUDIO_SNAP_PAGE=1 shows the RIG page, 2 the POST page.
//! NIRURIG_SNAP_BROWSER="SOURCE|SEARCH|SELECTED" opens the preset browser
//! on a source with a search typed and a preset under the keyboard.
//! NIRURIG_SNAP_PICKER="SLOT|HOVER" opens the pedal type picker on a slot
//! (0 to 5) with a kind index under the mouse.
//! NIRURIG_SNAP_STRINGS="p1_nam=pack/stem;pack_nam=..." sets text slots,
//! NIRURIG_SNAP_SCOPE="2112=3;2118=1" display states (engine::SC_*).
//! NIRURIG_SNAP_STAGE=1 shows the stage view (1.4); NIRUAUDIO_SNAP_PAGE=3
//! the LIVE page, 4 the MIDI page; NIRURIG_SNAP_BROWSER="banks" or
//! "set:FILE" the live sources.
fn main() {
    let strings: Vec<(usize, String)> = std::env::var("NIRURIG_SNAP_STRINGS")
        .unwrap_or_default()
        .split(';')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            let i = nirurig::params::STRINGS
                .iter()
                .position(|s| *s == k.trim())?;
            Some((i, v.trim().to_string()))
        })
        .collect();
    let mut scope: Vec<(usize, f32)> = std::env::var("NIRURIG_SNAP_SCOPE")
        .unwrap_or_default()
        .split(';')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((k.trim().parse().ok()?, v.trim().parse().ok()?))
        })
        .collect();
    // NIRURIG_SNAP_STAGE=1: the stage view (1.4).
    if std::env::var("NIRURIG_SNAP_STAGE").is_ok_and(|v| v == "1") {
        scope.push((nirurig::live::sc(nirurig::live::L_STAGE), 1.0));
    }
    if !strings.is_empty() || !scope.is_empty() {
        nirurig::ui::preview_state(strings, scope);
    }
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
