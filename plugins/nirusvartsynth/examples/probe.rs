//! A quick look at a sound: level, peak, centroid, infrasound share, the
//! melody's margin over the bed and render time.
//!   cargo run --release -p nirusvartsynth --example probe [key=value ...]
#[path = "common/audition.rs"]
mod audition;
use audition::*;
use niruaudio::param::find;
use nirusvartsynth::params::*;

fn main() {
    let mut v = defaults();
    let mut wav_out = None;
    for a in std::env::args().skip(1) {
        if let Some(p) = a.strip_prefix("wav=") {
            wav_out = Some(p.to_string());
            continue;
        }
        let (k, t) = a.split_once('=').expect("key=value");
        let i = find(&PARAMS, k).unwrap_or_else(|| panic!("no {k}"));
        v[i] = PARAMS[i].parse(&t.replace('_', " ")).expect("value");
    }
    let t0 = std::time::Instant::now();
    let (l, r) = render(&v, &phrase_events(), SECS);
    let el = t0.elapsed().as_secs_f32();
    let (tl, tr) = (tail(&l), tail(&r));
    let m = mono(&tl, &tr);
    println!(
        "lufs {:.1}  peak {:.1} dBFS  centroid {:.0} Hz  <18Hz {:.5}  <40Hz {:.3}  rt x{:.0}",
        lufs(&tl, &tr),
        20.0 * peak(&l, &r).max(1e-9).log10(),
        centroid(&m),
        share_below(&m, 18.0),
        share_below(&m, 40.0),
        SECS / el
    );
    println!("melody over the rest {:.1} dB", masking_margin(&v));
    let s = stem_report(&v);
    println!(
        "in the melody's bands (dB re melody): bed {:.1}  ghost {:.1}  shadow {:.1}  returns {:.1}",
        s[0], s[1], s[2], s[3]
    );
    if let Some(p) = wav_out {
        std::fs::write(p, wav(&l, &r)).expect("wav");
    }
}
