//! Measure DI bass recordings (development only):
//!   cargo run --release -p nirubass --example survey -- FILE.wav:KEY ...
//! KEY is the MIDI key the file is mapped to; the octave below is tried
//! too. Prints the fundamental, the inharmonicity, the decays and the
//! spectral centroid of each file.
use nirubass::analysis::*;

fn main() {
    println!("file\tkey\tf0\tB\tpartials\tdecay_db_s\tfund_db_s\tp8_db_s\tcentroid\tbands");
    for a in std::env::args().skip(1) {
        let (path, key) = a.rsplit_once(':').expect("FILE:KEY");
        let key: f64 = key.parse().unwrap();
        let d = std::fs::read(path).unwrap();
        let w = niruaudio::wav::parse(&d).unwrap();
        let sr = w.sample_rate as f32;
        let x = &w.channels[0];
        let on = onset(x);
        let x = &x[on..];
        let start = (sr * 0.08) as usize;
        let len = ((x.len() - start).min((sr * 1.5) as usize)).max(1024);
        let best = [key - 12.0, key]
            .iter()
            .map(|&k| {
                let f = 440.0 * 2f64.powf((k - 69.0) / 12.0);
                let p = partials(x, sr, f, 40, start, len);
                let first = p.found.first().map(|q| q.0 == 1).unwrap_or(false);
                let score = if first { p.found.len() } else { 0 };
                (k, p, score)
            })
            .max_by_key(|t| t.2)
            .unwrap();
        let (k, p, _) = best;
        let bands = bands_db(x, sr, 0, (sr * 0.4) as usize);
        let p8 = p
            .found
            .iter()
            .find(|q| q.0 >= 8)
            .map(|q| q.1)
            .unwrap_or(p.f0 * 8.0);
        println!(
            "{}\t{}\t{:.2}\t{:.2e}\t{}\t{:.1}\t{:.1}\t{:.1}\t{:.0}\t{}",
            std::path::Path::new(path)
                .file_name()
                .unwrap()
                .to_string_lossy(),
            k,
            p.f0,
            p.b,
            p.found.len(),
            decay_db_s(x, sr),
            partial_decay_db_s(x, sr, p.f0),
            partial_decay_db_s(x, sr, p8),
            centroid(x, sr, 0, (sr * 0.3) as usize),
            bands
                .iter()
                .map(|b| format!("{b:.1}"))
                .collect::<Vec<_>>()
                .join(",")
        );
    }
}
