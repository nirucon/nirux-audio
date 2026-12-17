//! Level WAV files to the same loudness for a listening pack:
//!   level LUFS OUT_DIR IN.wav... (writes 24-bit WAVs of the same names
//!   and OUT_DIR/levels.txt; a file is turned down further if its peak
//!   would pass -1 dBFS)
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let target: f32 = a[0].parse().unwrap();
    let out = Path::new(&a[1]);
    std::fs::create_dir_all(out).unwrap();
    let mut log = String::new();
    for f in &a[2..] {
        let (sr, mut l, mut r) = niruaudio::rack::read_wav(Path::new(f));
        let before = nirumasterlab_core::offline::integrated(&l, &r, sr as u32);
        let mut g = 10f32.powf((target - before) / 20.0);
        let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
        if peak * g > 0.891 {
            g = 0.891 / peak;
        }
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= g;
        }
        let after = nirumasterlab_core::offline::integrated(&l, &r, sr as u32);
        let secs = l.len() as f32 / sr;
        let name = Path::new(f)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let line = format!(
            "{name:54} {:>2}:{:02}  {after:6.1} LUFS  peak {:6.1} dBFS\n",
            secs as u32 / 60,
            secs as u32 % 60,
            20.0 * (peak * g).max(1e-9).log10()
        );
        eprint!("{line}");
        log.push_str(&line);
        let bytes = niruaudio::wav::write(sr as u32, 24, false, &[l, r]);
        std::fs::write(out.join(&name), bytes).unwrap();
    }
    std::fs::write(out.join("levels.txt"), log).unwrap();
}
