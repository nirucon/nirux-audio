//! Pictures of the editor for checking the layout:
//!   cargo run -p nirusoundscapes --example snap -- THEME OUT.png [SCALE] [MENU]
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let theme = a.first().map(String::as_str).unwrap_or("niru-noir");
    let out = a
        .get(1)
        .map(String::as_str)
        .unwrap_or("nirusoundscapes.png");
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    niruaudio::devtools::snap::<nirusoundscapes::NiruSoundscapes>(
        theme,
        std::path::Path::new(out),
        scale,
        a.get(3).map(String::as_str),
    );
}
