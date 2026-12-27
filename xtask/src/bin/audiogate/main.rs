//! audiogate: the audio quality gate for one plugin, run by `xtask gate`.
//!
//!   audiogate PLUGIN.clap SLUG GATEDIR OUTDIR [--bless] [--quick]
//!
//! Loads the CLAP build like a host, renders fixed test signals through
//! it and prints one line per finding: `RESULT<TAB>check<TAB>LEVEL<TAB>detail`
//! with LEVEL PASS, INFO, WARN or FAIL. A crash (a panic aborts) is seen
//! by the caller from the exit status and the last `PHASE` line.
//! GATEDIR holds what is compared against (gate/ in the repository):
//! ids/SLUG.txt (parameter ids), golden/SLUG.txt (preset fingerprints),
//! states/SLUG.state (+ .values) saved by an earlier release, config.txt.
mod host;
mod listen;
mod rt;
mod sig;

use host::{Ev, Inst, Job, Lib, Out, Param};
use sig::*;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const RATES: &[f64] = &[44100.0, 48000.0, 96000.0, 192000.0];
const BLOCKS: &[usize] = &[16, 17, 128, 333, 1024, 4096];
/// othala's Xeon W-1250 against a ThinkPad X240's i5-4300U, single
/// thread (PassMark: about 2900 and 1600): the x240 needs about twice the
/// time for the same work.
const X240_FACTOR: f64 = 2.0;

struct Ctx {
    slug: String,
    gate: PathBuf,
    out: PathBuf,
    bless: bool,
    quick: bool,
    cfg: Config,
    fails: usize,
    /// "what<TAB>hash" of every render that compares a sound (matrix and
    /// presets), written to OUT/SLUG.hashes.txt: two runs or two builds
    /// rendered the same bit for bit when the files match.
    hashes: String,
}

#[derive(Default)]
struct Config {
    /// Plugins that make sound from silence with default settings.
    self_noise: Vec<String>,
    /// Golden tolerance in dB.
    tolerance: f64,
    /// CPU budget in percent of one x240 core: (default, heaviest preset).
    budget: BTreeMap<String, (f64, f64)>,
    /// Parameters left out of the click test ("slug:Name"): they change
    /// pitch or time on purpose (a delay time, a tape speed).
    no_click: Vec<String>,
    /// ("slug", "Param name", value): held in every instance.
    fixes: Vec<(String, String, f64)>,
    /// Plugins whose wet path is delayed by modulation on purpose (wow):
    /// the measured delay is reported, not failed.
    wow_delay: Vec<String>,
    /// Plugins whose offline render is another sound by design (NIRUREF
    /// passes the mix through when bouncing): their presets and state are
    /// rendered in real time, every other plugin's offline.
    realtime: Vec<String>,
}

fn read_config(gate: &Path) -> Config {
    let mut c = Config {
        tolerance: 1.0,
        ..Default::default()
    };
    let text = std::fs::read_to_string(gate.join("config.txt")).unwrap_or_default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut w = line.split_whitespace();
        match w.next() {
            Some("self-noise") => c.self_noise.extend(w.map(str::to_string)),
            Some("tolerance") => c.tolerance = w.next().and_then(|v| v.parse().ok()).unwrap_or(1.0),
            Some("budget") => {
                if let (Some(s), Some(a), Some(b)) = (w.next(), w.next(), w.next()) {
                    c.budget.insert(
                        s.to_string(),
                        (a.parse().unwrap_or(5.0), b.parse().unwrap_or(15.0)),
                    );
                }
            }
            Some("wow-delay") => c.wow_delay.extend(w.map(str::to_string)),
            Some("realtime") => c.realtime.extend(w.map(str::to_string)),
            Some("fix") => {
                let rest: Vec<&str> = w.collect();
                if rest.len() >= 3 {
                    if let Ok(v) = rest[rest.len() - 1].parse() {
                        c.fixes
                            .push((rest[0].to_string(), rest[1..rest.len() - 1].join(" "), v));
                    }
                }
            }
            Some("no-click") => {
                let rest: Vec<&str> = w.collect();
                c.no_click.push(rest.join(" "));
            }
            _ => {}
        }
    }
    c
}

impl Ctx {
    fn report(&mut self, check: &str, level: &str, detail: &str) {
        if level == "FAIL" {
            self.fails += 1;
        }
        println!("RESULT\t{check}\t{level}\t{detail}");
        let _ = std::io::stdout().flush();
    }
    /// Whether presets and state render offline (not for `realtime`
    /// plugins).
    fn offline(&self) -> bool {
        !self.cfg.realtime.contains(&self.slug)
    }

    fn phase(&self, p: &str) {
        println!("PHASE\t{p}");
        let _ = std::io::stdout().flush();
    }
}

/// The input for one render: the program for effects, silence plus
/// notes for instruments (a sampler that records also hears the program).
fn stimulus(inst: &Inst, sr: f64, tail: f64) -> (Vec<f32>, Vec<f32>, Vec<(usize, Ev)>) {
    let (l, r) = program(sr, tail);
    if inst.instrument {
        let ev = melody_events(sr);
        if inst.n_ins > 0 {
            (l, r, ev)
        } else {
            (vec![0.0; l.len()], vec![0.0; r.len()], ev)
        }
    } else {
        (l, r, Vec::new())
    }
}

fn render(inst: &Inst, l: &[f32], r: &[f32], ev: &[(usize, Ev)], blocks: &[usize]) -> Out {
    inst.render(&Job {
        in_l: l,
        in_r: r,
        events: ev,
        blocks,
        stopped: false,
    })
}

fn bounded(o: &Out) -> (bool, f32, usize) {
    let fin = finite(&o.l) && finite(&o.r) && o.aux_finite;
    let pk = peak(&o.l).max(peak(&o.r)).max(o.aux_peak);
    (fin, pk, subnormals(&o.l) + subnormals(&o.r))
}

// ------------------------------------------------------------- checks

/// Parameter ids must stay what they were: hosts store automation and
/// state by id.
fn check_ids(c: &mut Ctx, params: &[Param]) {
    let line = |p: &Param| {
        format!(
            "{}\t{}\t{}\t{}\t{}",
            p.id, p.name, p.min, p.max, p.stepped as u8
        )
    };
    let now: Vec<String> = params.iter().map(line).collect();
    let file = c.gate.join("ids").join(format!("{}.txt", c.slug));
    let text = now.join("\n") + "\n";
    let _ = std::fs::write(c.out.join(format!("{}.ids.txt", c.slug)), &text);
    match std::fs::read_to_string(&file) {
        Ok(old) => {
            let mut broken = Vec::new();
            let mut renamed = Vec::new();
            let mut extended = Vec::new();
            for o in old.lines().filter(|l| !l.is_empty()) {
                let f: Vec<&str> = o.split('\t').collect();
                let id: u32 = f[0].parse().unwrap_or(u32::MAX);
                match params.iter().find(|p| p.id == id) {
                    None => broken.push(format!("id {id} ({}) is gone", f[1])),
                    Some(p) => {
                        let n: Vec<String> = line(p).split('\t').map(str::to_string).collect();
                        let grew = n[4] == "1"
                            && f[4] == "1"
                            && n[2] == f[2]
                            && n[3].parse::<f64>().unwrap_or(0.0)
                                > f[3].parse::<f64>().unwrap_or(0.0);
                        if grew {
                            // New entries at the end of a list: saved values
                            // keep their meaning (VST3 automation of it,
                            // stored normalised, does not).
                            extended.push(format!(
                                "id {id} ({}) list {}..{} -> {}..{}",
                                f[1], f[2], f[3], n[2], n[3]
                            ));
                        } else if n[2] != f[2] || n[3] != f[3] || n[4] != f[4] {
                            broken.push(format!(
                                "id {id} ({}) range {}..{} stepped {} became {}..{} stepped {}",
                                f[1], f[2], f[3], f[4], n[2], n[3], n[4]
                            ));
                        } else if n[1] != f[1] {
                            renamed.push(format!("id {id} {} -> {}", f[1], n[1]));
                        }
                    }
                }
            }
            if broken.is_empty() {
                c.report(
                    "ids",
                    "PASS",
                    &format!("{} parameter ids stable", params.len()),
                );
            } else {
                c.report("ids", "FAIL", &broken.join("; "));
            }
            if !extended.is_empty() {
                c.report(
                    "ids",
                    "WARN",
                    &format!(
                        "choices added at the end: {} (VST3 automation lanes of these move)",
                        extended.join("; ")
                    ),
                );
            }
            if !renamed.is_empty() {
                c.report("ids", "WARN", &format!("renamed: {}", renamed.join("; ")));
            }
            if c.bless && broken.is_empty() {
                let _ = std::fs::write(&file, &text);
            }
        }
        Err(_) => {
            let _ = std::fs::create_dir_all(file.parent().unwrap());
            let _ = std::fs::write(&file, &text);
            c.report("ids", "INFO", "no stored ids: recorded the current ones");
        }
    }
}

/// Every rate and block size with the default settings: finite, bounded,
/// no subnormals, the same sound whatever the block size, and no slow
/// blocks in the tail (denormals). Rendered offline (but `realtime`
/// plugins), so outside the real-time check: that covers the presets in
/// real time, clicks, silence, latency and fuzz.
fn check_matrix(c: &mut Ctx, lib: &Lib) {
    let rates: &[f64] = if c.quick { &[48000.0, 192000.0] } else { RATES };
    let mut worst_peak = 0.0f32;
    let mut worst_diff = (-300.0f64, String::new());
    let mut worst_tail = (0.0f64, String::new());
    for &sr in rates {
        let mut reference: Option<Out> = None;
        for &b in BLOCKS {
            c.phase(&format!("matrix {sr} {b}"));
            let mut inst = lib.instance();
            // Offline, as a bounce: the block sizes compare one sound.
            inst.set_offline(c.offline());
            inst.activate(sr, 4096);
            let (l, r, ev) = stimulus(&inst, sr, 2.0);
            let o = render(&inst, &l, &r, &ev, &[b]);
            c.hashes.push_str(&format!(
                "matrix {sr} {b}\t{:016x}\n",
                bits_hash(&o.l, &o.r)
            ));
            let (fin, pk, sub) = bounded(&o);
            if !fin {
                c.report(
                    "matrix",
                    "FAIL",
                    &format!("{sr} Hz block {b}: output not finite"),
                );
                continue;
            }
            if pk > 31.6 {
                c.report(
                    "matrix",
                    "FAIL",
                    &format!("{sr} Hz block {b}: peak {:.1} dBFS", db(pk as f64)),
                );
            }
            if sub > 0 {
                c.report(
                    "matrix",
                    "WARN",
                    &format!("{sr} Hz block {b}: {sub} subnormal output samples"),
                );
            }
            worst_peak = worst_peak.max(pk);
            // The tail (last second) against the busy part: denormals make
            // silent blocks slow.
            let split = o.block_cpu.len() / 2;
            let busy: f64 = o.block_cpu[..split].iter().map(|x| x.1).sum::<f64>()
                / o.block_cpu[..split]
                    .iter()
                    .map(|x| x.0)
                    .sum::<usize>()
                    .max(1) as f64;
            let tail_part = &o.block_cpu[o.block_cpu.len() * 3 / 4..];
            let tail: f64 = tail_part.iter().map(|x| x.1).sum::<f64>()
                / tail_part.iter().map(|x| x.0).sum::<usize>().max(1) as f64;
            if busy > 0.0 && b >= 128 {
                let ratio = tail / busy;
                if ratio > worst_tail.0 {
                    worst_tail = (ratio, format!("{sr} Hz block {b}"));
                }
            }
            match &reference {
                None => reference = Some(o),
                Some(rf) => {
                    let n = rf.l.len().min(o.l.len());
                    let diff: Vec<f32> = (0..n)
                        .flat_map(|i| [rf.l[i] - o.l[i], rf.r[i] - o.r[i]])
                        .collect();
                    let sig: Vec<f32> = (0..n).flat_map(|i| [rf.l[i], rf.r[i]]).collect();
                    let d = db(rms(&diff)) - db(rms(&sig));
                    if d > worst_diff.0 {
                        worst_diff = (d, format!("{sr} Hz block {b} vs 16"));
                    }
                }
            }
        }
    }
    c.report(
        "matrix",
        "INFO",
        &format!(
            "rates {:?}, blocks {:?}: peak {:.1} dBFS",
            rates,
            BLOCKS,
            db(worst_peak as f64)
        ),
    );
    let level = if worst_diff.0 > -20.0 { "WARN" } else { "PASS" };
    c.report(
        "blocksize",
        level,
        &format!(
            "largest difference between block sizes {:.1} dB below the signal ({})",
            -worst_diff.0, worst_diff.1
        ),
    );
    let level = if worst_tail.0 > 4.0 { "FAIL" } else { "PASS" };
    c.report(
        "denormals",
        level,
        &format!(
            "silent tail costs {:.2}x the busy part per sample (worst {})",
            worst_tail.0, worst_tail.1
        ),
    );
}

/// Silence in, silence out (effects with default settings, instruments
/// without notes), unless the plugin makes noise by design.
fn check_silence(c: &mut Ctx, lib: &Lib) {
    c.phase("silence");
    let mut inst = lib.instance();
    inst.activate(48000.0, 512);
    let n = 48000 * 4;
    let z = vec![0.0f32; n];
    let o = render(&inst, &z, &z, &[], &[512]);
    let pk = peak(&o.l[n / 4..]).max(peak(&o.r[n / 4..]));
    let noisy = c.cfg.self_noise.contains(&c.slug);
    let d = db(pk as f64);
    if d < -100.0 {
        c.report("silence", "PASS", &format!("silence in, {d:.0} dBFS out"));
    } else if noisy {
        c.report(
            "silence",
            "INFO",
            &format!("{d:.1} dBFS from silence (noise by design)"),
        );
    } else {
        c.report("silence", "FAIL", &format!("{d:.1} dBFS out of silence"));
    }
}

/// Reported latency against the delay measured with a noise burst.
fn check_latency(c: &mut Ctx, lib: &Lib) {
    if lib.instance().instrument {
        return;
    }
    c.phase("latency");
    let mut inst = lib.instance();
    inst.activate(48000.0, 512);
    let reported = inst.latency() as usize;
    let n = 48000;
    let mut l = vec![0.0f32; n];
    let mut rng = Rng::new(3);
    for v in l.iter_mut().take(24000).skip(4000) {
        *v = rng.bi() * 0.25;
    }
    let o = render(&inst, &l, &l, &[], &[512]);
    let (lag, corr) = best_lag(
        &l[..24000 + reported],
        &o.l[..24000 + reported],
        reported + 2048,
    );
    if corr < 0.5 {
        c.report(
            "latency",
            "INFO",
            &format!("reports {reported}, no clear direct path to measure (correlation {corr:.2})"),
        );
    } else if lag.abs_diff(reported) <= 1 {
        c.report(
            "latency",
            "PASS",
            &format!("reports {reported}, measured {lag}"),
        );
    } else if lag.abs_diff(reported) <= 16 {
        // Minimum-phase filters (zero-latency oversampling) delay the
        // signal by a few samples without a latency to report.
        c.report(
            "latency",
            "INFO",
            &format!("reports {reported}, measured {lag}: group delay of minimum-phase filters"),
        );
    } else if c.cfg.wow_delay.contains(&c.slug) {
        c.report(
            "latency",
            "INFO",
            &format!("reports {reported}, measured {lag}: the wow delay of the default medium (by design)"),
        );
    } else {
        c.report(
            "latency",
            "FAIL",
            &format!("reports {reported} samples, measured {lag} (correlation {corr:.2})"),
        );
    }
}

/// A steady input for the click test.
fn steady(n: usize, sr: f64) -> (Vec<f32>, Vec<f32>) {
    let l: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / sr;
            (0.25 * (std::f64::consts::TAU * 110.0 * t).sin()
                + 0.06 * (std::f64::consts::TAU * 1500.0 * t).sin()) as f32
        })
        .collect();
    let r = l.clone();
    (l, r)
}

/// Each parameter swept up and down while a steady signal plays: the
/// sweep must not have clicks the static settings do not have.
fn check_clicks(c: &mut Ctx, lib: &Lib) {
    let sr = 48000.0;
    let probe = lib.instance();
    let params = probe.infos.clone();
    let instrument = probe.instrument;
    drop(probe);
    let n = (sr * 2.0) as usize;
    let (l, r) = steady(n, sr);
    let (l, r) = if instrument && lib.instance().n_ins == 0 {
        (vec![0.0; n], vec![0.0; n])
    } else {
        (l, r)
    };
    let hold: Vec<(usize, Ev)> = if instrument {
        vec![
            (0, Ev::NoteOn(48, 0.8)),
            (0, Ev::NoteOn(55, 0.8)),
            (0, Ev::NoteOn(60, 0.8)),
        ]
    } else {
        Vec::new()
    };
    let win = (sr * 0.5) as usize..(sr * 1.75) as usize;
    let mut clicks = Vec::new();
    let mut switches = Vec::new();
    let mut tested = 0;
    for p in params.iter().filter(|p| p.automatable) {
        let full = format!("{}:{}", c.slug, p.name);
        let hit = |x: &String| match x.split_once('*') {
            Some((a, b)) => {
                full.len() >= a.len() + b.len() && full.starts_with(a) && full.ends_with(b)
            }
            None => *x == full,
        };
        if c.cfg.no_click.iter().any(hit) {
            continue;
        }
        c.phase(&format!("clicks {}", p.name));
        tested += 1;
        // Static settings.
        let points: Vec<f64> = if p.stepped && p.steps() <= 16 {
            (0..=p.steps()).map(|k| p.min + k as f64).collect()
        } else {
            vec![p.at(0.0), p.at(0.25), p.at(0.5), p.at(0.75), p.at(1.0)]
        };
        let mut reference = 0.0f64;
        for v in &points {
            let mut inst = lib.instance();
            inst.set(&[(p.id, *v)]);
            inst.activate(sr, 256);
            let o = render(&inst, &l, &r, &hold, &[256]);
            reference = reference
                .max(max_d2(&o.l[win.clone()]))
                .max(max_d2(&o.r[win.clone()]));
        }
        // The sweep: from the minimum up and back over 1.25 s, a value
        // every 32 samples.
        let mut ev = hold.clone();
        let (a, b) = (win.start, win.end);
        let half = (b - a) / 2;
        let mut t = a;
        while t < b {
            let x = if t < a + half {
                (t - a) as f64 / half as f64
            } else {
                1.0 - (t - a - half) as f64 / half as f64
            };
            ev.push((t, Ev::Param(p.id, p.at(x))));
            t += 32;
        }
        ev.sort_by_key(|e| e.0);
        let mut inst = lib.instance();
        inst.set(&[(p.id, p.min)]);
        inst.activate(sr, 256);
        let o = render(&inst, &l, &r, &ev, &[256]);
        if !(finite(&o.l) && finite(&o.r)) {
            c.report(
                "automation",
                "FAIL",
                &format!("{}: not finite while swept", p.name),
            );
            continue;
        }
        let (dl, il) = max_d2_at(&o.l[win.clone()]);
        let (dr, ir) = max_d2_at(&o.r[win.clone()]);
        let (swept, at) = if dl >= dr { (dl, il) } else { (dr, ir) };
        let ratio = db(swept) - db(reference.max(1e-6));
        if ratio > 9.0 && swept > 1e-3 {
            // Where: the value the sweep had reached.
            let t = a + at;
            let x = if t < a + half {
                (t - a) as f64 / half as f64
            } else {
                1.0 - (t - a - half) as f64 / half as f64
            };
            let what = format!("{} +{ratio:.0} dB near {}", p.name, fmt_value(p.at(x)));
            if p.stepped {
                switches.push(what);
            } else {
                clicks.push(what);
            }
        }
    }
    if clicks.is_empty() {
        c.report(
            "automation",
            "PASS",
            &format!("{tested} parameters swept without clicks"),
        );
    } else {
        c.report(
            "automation",
            "WARN",
            &format!("clicks while sweeping: {}", clicks.join(", ")),
        );
    }
    if !switches.is_empty() {
        c.report(
            "switches",
            "WARN",
            &format!("clicks when switching: {}", switches.join(", ")),
        );
    }
}

fn fmt_value(v: f64) -> String {
    if v.abs() >= 100.0 || v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}

fn values(inst: &Inst) -> Vec<f64> {
    inst.infos.iter().map(|p| inst.value(p.id)).collect()
}

/// Save, load into a new instance, save again: the same text and the
/// same sound.
fn check_state(c: &mut Ctx, lib: &Lib) {
    c.phase("state");
    let mut rng = Rng::new(11);
    let a = lib.instance();
    let set: Vec<(u32, f64)> = a.infos.iter().map(|p| (p.id, p.at(rng.f()))).collect();
    a.set(&set);
    let s1 = a.save();
    let b = lib.instance();
    if !b.load(&s1) {
        c.report("state", "FAIL", "state load refused its own state");
        return;
    }
    let s2 = b.save();
    let (va, vb) = (values(&a), values(&b));
    let bad: Vec<String> = a
        .infos
        .iter()
        .zip(va.iter().zip(&vb))
        .filter(|(_, (x, y))| (*x - *y).abs() > 1e-4 * (1.0 + x.abs()))
        .map(|(p, (x, y))| format!("{} {x} -> {y}", p.name))
        .collect();
    if !bad.is_empty() {
        c.report(
            "state",
            "FAIL",
            &format!("values changed: {}", bad.join(", ")),
        );
    }
    if s1 != s2 {
        c.report("state", "FAIL", "saving the loaded state gives other text");
    }
    let mut a = a;
    let mut b = b;
    // Offline, as a bounce: what a plugin loads in the background is
    // there before its first sample, so the two renders compare the
    // state and nothing else.
    let offline = c.offline();
    a.set_offline(offline);
    b.set_offline(offline);
    a.activate(48000.0, 512);
    b.activate(48000.0, 512);
    let (l, r, ev) = stimulus(&a, 48000.0, 0.5);
    let oa = render(&a, &l, &r, &ev, &[512]);
    let ob = render(&b, &l, &r, &ev, &[512]);
    let diff: Vec<f32> = oa.l.iter().zip(&ob.l).map(|(x, y)| x - y).collect();
    let d = db(rms(&diff)) - db(rms(&oa.l).max(1e-9));
    if d > -60.0 && rms(&oa.l) > 1e-6 {
        c.report(
            "state",
            "FAIL",
            &format!("the reloaded instance sounds different ({d:.0} dB)"),
        );
    } else if bad.is_empty() && s1 == s2 {
        c.report(
            "state",
            "PASS",
            &format!("{} bytes, values and sound identical", s1.len()),
        );
    }
}

/// State saved by an earlier release (gate/states/SLUG.state) still loads
/// to the same values.
fn check_old_state(c: &mut Ctx, lib: &Lib) {
    c.phase("old state");
    let file = c.gate.join("states").join(format!("{}.state", c.slug));
    let Ok(old) = std::fs::read(&file) else {
        // None yet: write one with deterministic non-default values.
        let inst = lib.instance();
        let mut rng = Rng::new(5);
        let set: Vec<(u32, f64)> = inst.infos.iter().map(|p| (p.id, p.at(rng.f()))).collect();
        inst.set(&set);
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        let _ = std::fs::write(&file, inst.save());
        let vals: Vec<String> = inst
            .infos
            .iter()
            .map(|p| format!("{}\t{}", p.id, inst.value(p.id)))
            .collect();
        let _ = std::fs::write(file.with_extension("values"), vals.join("\n") + "\n");
        c.report(
            "old-state",
            "INFO",
            &format!("recorded a state from {}", lib.version()),
        );
        return;
    };
    let inst = lib.instance();
    if !inst.load(&old) {
        c.report(
            "old-state",
            "FAIL",
            "the earlier release's state does not load",
        );
        return;
    }
    let expect = std::fs::read_to_string(file.with_extension("values")).unwrap_or_default();
    let mut bad = Vec::new();
    for line in expect.lines() {
        let mut f = line.split('\t');
        let (Some(id), Some(v)) = (f.next(), f.next()) else {
            continue;
        };
        let (Ok(id), Ok(v)) = (id.parse::<u32>(), v.parse::<f64>()) else {
            continue;
        };
        let now = inst.value(id);
        if (now - v).abs() > 1e-4 * (1.0 + v.abs()) {
            bad.push(format!("id {id}: {v} -> {now}"));
        }
    }
    if bad.is_empty() {
        c.report(
            "old-state",
            "PASS",
            "state from the earlier release loads to the same values",
        );
    } else {
        c.report("old-state", "FAIL", &bad.join("; "));
    }
}

/// Every factory preset: finite and bounded, its fingerprint against the
/// golden one, and its CPU cost.
fn check_presets(c: &mut Ctx, lib: &Lib) -> (f64, String, f64) {
    let mut golden: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let gfile = c.gate.join("golden").join(format!("{}.txt", c.slug));
    if let Ok(t) = std::fs::read_to_string(&gfile) {
        for line in t.lines() {
            let mut f = line.split('\t');
            if let Some(name) = f.next() {
                golden.insert(name.to_string(), f.filter_map(|v| v.parse().ok()).collect());
            }
        }
    }
    let mut now: Vec<(String, Vec<f64>)> = Vec::new();
    let mut heaviest = (0.0f64, String::new());
    let mut default_cpu = 0.0;
    let mut drift = Vec::new();
    let mut broken = Vec::new();
    let mut i = 0;
    let mut states: Vec<(String, Option<String>)> = vec![("(default)".into(), None)];
    while let Some(s) = lib.preset_state(i) {
        let name = s
            .lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix("preset")
                    .map(|r| r.trim_start_matches([' ', '=']).trim().to_string())
            })
            .unwrap_or(format!("#{i}"));
        states.push((name, Some(s)));
        i += 1;
    }
    let mut seen = std::collections::HashSet::new();
    for (name, st) in &states {
        let mut key = name.clone();
        let mut k = 2;
        while !seen.insert(key.clone()) {
            key = format!("{name} ({k})");
            k += 1;
        }
        c.phase(&format!("preset {key}"));
        // In real time for the CPU cost and the real-time check, then
        // offline, as a bounce, for the fingerprint: the preset's sound,
        // not how soon a loader thread got done on a busy machine
        // (NIRUSPACE's response once came a few blocks late in CI).
        let modes: &[bool] = if c.offline() {
            &[false, true]
        } else {
            &[false]
        };
        let mut last = None;
        let mut failed = false;
        for &offline in modes {
            let mut inst = lib.instance();
            if let Some(s) = st {
                if !inst.load_preset(s.as_bytes()) {
                    broken.push(format!("{key}: does not load"));
                    failed = true;
                    break;
                }
            }
            inst.set_offline(offline);
            inst.activate(48000.0, 512);
            let (l, r, ev) = stimulus(&inst, 48000.0, 1.0);
            let o = render(&inst, &l, &r, &ev, &[512]);
            let (fin, pk, _) = bounded(&o);
            let how = if offline { " offline" } else { "" };
            if !fin {
                broken.push(format!("{key}{how}: not finite"));
                failed = true;
                break;
            }
            if pk > 31.6 {
                broken.push(format!("{key}{how}: peak {:.1} dBFS", db(pk as f64)));
            }
            if !offline {
                let cpu = o.cpu / (o.l.len() as f64 / 48000.0) * 100.0;
                if st.is_none() {
                    default_cpu = cpu;
                }
                if cpu > heaviest.0 {
                    heaviest = (cpu, key.clone());
                }
            }
            last = Some(o);
        }
        let Some(o) = last.filter(|_| !failed) else {
            continue;
        };
        let fp = fingerprint(&o.l, &o.r, 12);
        c.hashes
            .push_str(&format!("preset {key}\t{:016x}\n", bits_hash(&o.l, &o.r)));
        if let Some(g) = golden.get(&key) {
            let worst = g
                .iter()
                .zip(&fp)
                .filter(|(a, b)| **a > -70.0 || **b > -70.0)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            if worst > c.cfg.tolerance || g.len() != fp.len() {
                drift.push(format!("{key} ({worst:.1} dB)"));
            }
        }
        now.push((key, fp));
    }
    let text: String = now
        .iter()
        .map(|(n, fp)| {
            let v: Vec<String> = fp.iter().map(|x| format!("{x:.2}")).collect();
            format!("{n}\t{}\n", v.join("\t"))
        })
        .collect();
    let _ = std::fs::write(c.out.join(format!("{}.golden.txt", c.slug)), &text);
    if golden.is_empty() || c.bless {
        let _ = std::fs::create_dir_all(gfile.parent().unwrap());
        let _ = std::fs::write(&gfile, &text);
    }
    if !broken.is_empty() {
        c.report("presets", "FAIL", &broken.join("; "));
    }
    if golden.is_empty() {
        c.report(
            "golden",
            "INFO",
            &format!("recorded {} fingerprints", now.len()),
        );
    } else if drift.is_empty() {
        c.report(
            "golden",
            "PASS",
            &format!("{} renders match the references", now.len()),
        );
    } else if c.bless {
        c.report(
            "golden",
            "INFO",
            &format!("blessed new references: {}", drift.join(", ")),
        );
    } else {
        c.report(
            "golden",
            "FAIL",
            &format!("sound changed: {}", drift.join(", ")),
        );
    }
    (default_cpu, heaviest.1, heaviest.0)
}

/// FNV-1a over the bits of both channels: renders that are the same bit
/// for bit have the same hash.
fn bits_hash(l: &[f32], r: &[f32]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for x in l.iter().chain(r) {
        for b in x.to_bits().to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

/// The longest the fuzz check waits for a declared tail (seconds).
const FUZZ_TAIL_MAX: f64 = 75.0;

/// How long the fuzz check listens for quiet: 8 s, or the longer of the
/// tails the plugin declared (samples) after the fuzz and with its
/// defaults, plus 2 s, at most `FUZZ_TAIL_MAX`.
fn fuzz_quiet_s(after_fuzz: u32, with_defaults: u32, sr: f64) -> f64 {
    let tail = after_fuzz.max(with_defaults) as f64 / sr;
    (tail + 2.0).clamp(8.0, FUZZ_TAIL_MAX)
}

/// Random settings, block sizes and extreme input: never a NaN, never a
/// crash, and back to quiet afterwards.
fn check_fuzz(c: &mut Ctx, lib: &Lib) {
    for &sr in &[48000.0, 192000.0] {
        c.phase(&format!("fuzz {sr}"));
        let mut inst = lib.instance();
        inst.activate(sr, 4096);
        let mut rng = Rng::new(sr as u64);
        let n = (sr * 4.0) as usize;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        let q = n / 8;
        for i in 0..n {
            let (a, b) = match i / q {
                0 => (rng.bi(), rng.bi()),
                1 => (4.0 * rng.bi(), 4.0 * rng.bi()),
                2 => (1.0, -1.0),
                3 => (0.0, 0.0),
                4 => (if i % 4800 == 0 { 1.0 } else { 0.0 }, 0.0),
                5 => {
                    let s = if (i / 50) % 2 == 0 { 1.0 } else { -1.0 };
                    (s, s)
                }
                6 => (rng.bi() * 1e-30, rng.bi() * 1e-38),
                _ => (rng.bi() * 0.5, rng.bi() * 0.5),
            };
            l[i] = a;
            r[i] = b;
        }
        let mut ev = Vec::new();
        let mut t = 0;
        while t < n {
            for _ in 0..3 {
                let p = &inst.infos[rng.range(0, inst.infos.len() - 1)];
                if p.automatable {
                    ev.push((t, Ev::Param(p.id, p.at(rng.f()))));
                }
            }
            if inst.instrument {
                let key = rng.range(0, 127) as i16;
                ev.push((t, Ev::NoteOn(key, rng.f())));
                ev.push(((t + rng.range(1, 20000)).min(n - 1), Ev::NoteOff(key)));
                if rng.f() < 0.2 {
                    let v = rng.range(0, 16383);
                    ev.push((t, Ev::Midi([0xe0, (v & 0x7f) as u8, (v >> 7) as u8])));
                    ev.push((t, Ev::Midi([0xb0, 1, rng.range(0, 127) as u8])));
                    ev.push((t, Ev::Midi([0xb0, 64, if rng.f() < 0.5 { 0 } else { 127 }])));
                }
            }
            t += rng.range(16, 2400);
        }
        ev.sort_by_key(|e| e.0);
        let blocks: Vec<usize> = (0..200)
            .map(|_| (2.0f64.powf(rng.f() * 12.0)) as usize)
            .map(|b| b.clamp(1, 4096))
            .collect();
        let o = render(&inst, &l, &r, &ev, &blocks);
        let (fin, pk, _) = bounded(&o);
        if !fin {
            c.report("fuzz", "FAIL", &format!("{sr} Hz: output not finite"));
            continue;
        }
        // Random settings include every gain at its maximum and the input
        // is up to +12 dBFS: a lot of level is fine, runaway is not.
        if pk > 1000.0 {
            c.report(
                "fuzz",
                "WARN",
                &format!(
                    "{sr} Hz: peak {:.1} dBFS under extreme input",
                    db(pk as f64)
                ),
            );
        }
        // Back to the defaults and silence: it must calm down within its
        // own declared tail (an instrument whose notes were given a minute
        // of release rings that long on purpose), and at least 8 s, at
        // most `FUZZ_TAIL_MAX` s.
        let declared = inst.tail();
        inst.defaults();
        let quiet_s = fuzz_quiet_s(declared, inst.tail(), sr);
        let quiet_n = (sr * quiet_s) as usize;
        let z = vec![0.0f32; quiet_n];
        let mut off = Vec::new();
        if inst.instrument {
            off.push((0, Ev::Midi([0xb0, 64, 0])));
            off.push((0, Ev::Midi([0xb0, 123, 0])));
            for k in 0..128 {
                off.push((0, Ev::NoteOff(k)));
            }
        }
        // With the transport stopped: a sequencer that follows a playing
        // host (NIRUDAMB's PULSE, on by default) is meant to keep playing.
        let o2 = inst.render(&Job {
            in_l: &z,
            in_r: &z,
            events: &off,
            blocks: &[512],
            stopped: true,
        });
        let (fin2, _, _) = bounded(&o2);
        let end = peak(&o2.l[quiet_n * 15 / 16..]).max(peak(&o2.r[quiet_n * 15 / 16..]));
        if !fin2 {
            c.report(
                "fuzz",
                "FAIL",
                &format!("{sr} Hz: not finite after the fuzz"),
            );
        } else if db(end as f64) > -60.0 && !c.cfg.self_noise.contains(&c.slug) {
            c.report(
                "fuzz",
                "WARN",
                &format!(
                    "{sr} Hz: still {:.0} dBFS {quiet_s:.0} s after the fuzz with defaults and silence",
                    db(end as f64)
                ),
            );
        } else {
            c.report(
                "fuzz",
                "PASS",
                &format!(
                    "{sr} Hz: random settings, blocks 1..4096 and extreme input, quiet within {quiet_s:.0} s"
                ),
            );
        }
    }
}

fn main() {
    rt::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("listen") {
        listen::main(&args[1..]);
        return;
    }
    if args.len() < 4 {
        eprintln!("usage: audiogate PLUGIN.clap SLUG GATEDIR OUTDIR [--bless] [--quick]\n       audiogate listen DIST OUTDIR");
        std::process::exit(2);
    }
    let gate = PathBuf::from(&args[2]);
    let mut c = Ctx {
        slug: args[1].clone(),
        cfg: read_config(&gate),
        gate,
        out: PathBuf::from(&args[3]),
        bless: args.iter().any(|a| a == "--bless"),
        quick: args.iter().any(|a| a == "--quick"),
        fails: 0,
        hashes: String::new(),
    };
    let _ = std::fs::create_dir_all(&c.out);
    let mut lib = Lib::open(&args[0]);
    lib.fixes = c
        .cfg
        .fixes
        .iter()
        .filter(|f| f.0 == c.slug)
        .map(|f| (f.1.clone(), f.2))
        .collect();
    let probe = lib.instance();
    c.report(
        "info",
        "INFO",
        &format!(
            "{} {} parameters, {} inputs, {} outputs{}",
            lib.version(),
            probe.infos.len(),
            probe.n_ins,
            probe.n_outs,
            if probe.instrument { ", instrument" } else { "" }
        ),
    );
    let params = probe.infos.clone();
    drop(probe);
    check_ids(&mut c, &params);
    let rt0 = rt::counts();
    check_matrix(&mut c, &lib);
    check_silence(&mut c, &lib);
    check_latency(&mut c, &lib);
    check_state(&mut c, &lib);
    check_old_state(&mut c, &lib);
    let (default_cpu, heavy_name, heavy_cpu) = check_presets(&mut c, &lib);
    let rt1 = rt::counts();
    if !c.quick {
        check_clicks(&mut c, &lib);
    }
    check_fuzz(&mut c, &lib);
    let rt2 = rt::counts();
    let names = ["allocations", "frees", "futex calls", "mutex locks"];
    let steady: Vec<String> = (0..4)
        .filter(|&k| rt1[k] > rt0[k])
        .map(|k| format!("{} {}", rt1[k] - rt0[k], names[k]))
        .collect();
    let fuzz: Vec<String> = (0..4)
        .filter(|&k| rt2[k] > rt1[k])
        .map(|k| format!("{} {}", rt2[k] - rt1[k], names[k]))
        .collect();
    if steady.is_empty() && fuzz.is_empty() {
        c.report(
            "realtime",
            "PASS",
            "no allocation, free, futex or mutex on the audio thread",
        );
    } else {
        let mut d = String::new();
        if !steady.is_empty() {
            d += &format!("renders: {}", steady.join(", "));
        }
        if !fuzz.is_empty() {
            d += &format!(
                "{}automation/fuzz: {}",
                if d.is_empty() { "" } else { "; " },
                fuzz.join(", ")
            );
        }
        c.report("realtime", "FAIL", &d);
    }
    // CPU: percent of one core here, and the estimate for an x240.
    let instrument = lib.instance().instrument;
    let (bd, bp) = c.cfg.budget.get(&c.slug).copied().unwrap_or(if instrument {
        (20.0, 35.0)
    } else {
        (5.0, 15.0)
    });
    let xd = default_cpu * X240_FACTOR;
    let xp = heavy_cpu * X240_FACTOR;
    let level = if xd > bd || xp > bp { "WARN" } else { "PASS" };
    c.report(
        "cpu",
        level,
        &format!(
            "default {default_cpu:.2}% of a core here (x240 ~{xd:.1}%, budget {bd}%), heaviest preset {heavy_name} {heavy_cpu:.2}% (x240 ~{xp:.1}%, budget {bp}%)"
        ),
    );
    let _ = std::fs::write(
        c.out.join(format!("{}.cpu.txt", c.slug)),
        format!(
            "{}\t{default_cpu:.3}\t{heavy_cpu:.3}\t{heavy_name}\n",
            c.slug
        ),
    );
    let _ = std::fs::write(c.out.join(format!("{}.hashes.txt", c.slug)), &c.hashes);
    println!("DONE\t{}", c.fails);
    std::process::exit(if c.fails > 0 { 1 } else { 0 });
}
