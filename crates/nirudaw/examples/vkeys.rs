//! A virtual MIDI keyboard for UI tests: `vkeys CLIENT SECONDS [WAIT|FILE]` opens the
//! ALSA port "CLIENT: keys", waits a moment and plays a slow C minor
//! arpeggio for SECONDS. Prints "ready" when the port is open.
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let client = args
        .first()
        .cloned()
        .unwrap_or_else(|| "nirudaw-vkeys".into());
    let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4.0);
    // Third argument: a number of seconds to wait, or a file to wait for.
    let wait = args.get(2).cloned().unwrap_or_else(|| "1".into());
    let keys = match niruio::midi::VirtualKeys::open(&client, "keys") {
        Ok(k) => k,
        Err(e) => {
            eprintln!("vkeys: {e}");
            std::process::exit(1);
        }
    };
    println!("ready");
    match wait.parse::<f64>() {
        Ok(s) => std::thread::sleep(Duration::from_secs_f64(s)),
        Err(_) => {
            while !std::path::Path::new(&wait).exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
    let t = Instant::now();
    let notes = [60u8, 63, 67, 72];
    let mut i = 0;
    while t.elapsed().as_secs_f64() < secs {
        let k = notes[i % notes.len()];
        let _ = keys.send([0x90, k, 96]);
        std::thread::sleep(Duration::from_millis(220));
        let _ = keys.send([0x80, k, 0]);
        std::thread::sleep(Duration::from_millis(30));
        i += 1;
    }
    std::thread::sleep(Duration::from_millis(200));
}
