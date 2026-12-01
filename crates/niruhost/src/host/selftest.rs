//! `nirumasterlab-host --selftest DIR`: every `.clap` and `.vst3` in DIR,
//! out of process, as the app uses them. One line per plugin; the exit code
//! is 1 when anything failed.
use crate::{render_offline, Processed, Remote};
use std::path::Path;
use std::time::Duration;

/// A test signal: two tones and a little noise, different per channel.
pub fn test_signal(n: usize, rate: f64) -> (Vec<f32>, Vec<f32>) {
    let mut seed = 0x1234_5678u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed as f32 / u32::MAX as f32 - 0.5) * 0.02
    };
    let tau = std::f64::consts::TAU;
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / rate;
        l.push((0.25 * (tau * 220.0 * t).sin() + 0.1 * (tau * 3300.0 * t).sin()) as f32 + noise());
        r.push((0.25 * (tau * 330.0 * t).sin() + 0.1 * (tau * 5100.0 * t).sin()) as f32 + noise());
    }
    (l, r)
}

fn one(d: &crate::PluginDesc, gui: bool) -> Result<String, String> {
    let rate = 48000.0;
    let mut r = Remote::spawn(d, rate, 512)?;
    let lat = r.latency();
    let (l, rr) = test_signal(rate as usize, rate);
    let (ol, or) = render_offline(std::slice::from_mut(&mut r), &l, &rr, 512)?;
    if ol.len() != l.len() || or.len() != rr.len() {
        return Err(format!("{} frames out for {} in", ol.len(), l.len()));
    }
    if !ol
        .iter()
        .chain(&or)
        .all(|v| v.is_finite() && v.abs() < 16.0)
    {
        return Err("the output is not finite or not bounded".into());
    }
    let rms = (ol
        .iter()
        .chain(&or)
        .map(|v| (*v as f64).powi(2))
        .sum::<f64>()
        / (2 * ol.len()) as f64)
        .sqrt();
    let s1 = r.state()?;
    r.set_state(&s1)?;
    let s2 = r.state()?;
    if s1 != s2 {
        return Err(format!(
            "the state changed in a round trip ({} -> {} bytes)",
            s1.len(),
            s2.len()
        ));
    }
    if crate::state_from_text(&crate::state_to_text(&s1)).as_deref() != Some(&s1[..]) {
        return Err("the state did not survive the text form".into());
    }
    // A few realtime blocks.
    let mut late = 0;
    for k in 0..50 {
        let (mut a, mut b) = (
            l[k * 256..(k + 1) * 256].to_vec(),
            rr[k * 256..(k + 1) * 256].to_vec(),
        );
        match r.process(&mut a, &mut b) {
            Processed::Ok => {}
            Processed::Late => late += 1,
            Processed::Dead => return Err("the helper died while playing".into()),
        }
    }
    let mut editor = String::from("no editor");
    if gui && r.has_gui() {
        r.show_editor()?;
        std::thread::sleep(Duration::from_millis(300));
        if !r.editor_open() {
            return Err("the editor did not stay open".into());
        }
        r.hide_editor();
        if r.editor_open() {
            return Err("the editor did not close".into());
        }
        editor = "editor opened and closed".into();
    }
    if !r.alive() {
        return Err("the helper is gone".into());
    }
    Ok(format!(
        "latency {lat}, {} frames, rms {rms:.3}, state {} bytes, {late} late of 50 realtime blocks, {editor}",
        ol.len(),
        s1.len()
    ))
}

pub fn selftest(dir: &Path) -> i32 {
    let tmp = std::env::temp_dir().join(format!("niruhost-selftest-{}", std::process::id()));
    let cache = tmp.join("cache.tsv");
    let gui = std::env::var_os("DISPLAY").is_some();
    let found = crate::scan_paths(&[dir.to_path_buf()], &cache, true, &|_, _, _| {});
    let _ = std::fs::remove_dir_all(&tmp);
    let mut failed = 0;
    for (p, why) in &found.blocked {
        println!("FAIL {}: {why}", p.display());
        failed += 1;
    }
    if found.plugins.is_empty() {
        println!("FAIL no plugins in {}", dir.display());
        return 1;
    }
    for d in &found.plugins {
        let tag = format!("{:<4} {}", d.format.as_str().to_uppercase(), d.name);
        match one(d, gui) {
            Ok(line) => println!("ok   {tag}: {line}"),
            Err(e) => {
                println!("FAIL {tag}: {e}");
                failed += 1;
            }
        }
    }
    println!(
        "{} plugins, {} failed{}",
        found.plugins.len(),
        failed,
        if gui {
            ""
        } else {
            " (no DISPLAY: editors not opened)"
        }
    );
    (failed > 0) as i32
}
