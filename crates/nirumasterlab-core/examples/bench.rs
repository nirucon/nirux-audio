//! Cost of each block of the chain at 48 kHz (release build):
//!   cargo run --release -p nirumasterlab-core --example bench
use nirumasterlab_core::blocks::*;
use std::time::Instant;
fn main() {
    let sr = 48000.0;
    let secs = 20.0;
    let (l0, r0) = nirumasterlab_core::presets::test_mix(sr, secs);
    let l0: Vec<f64> = l0.iter().map(|v| *v as f64).collect();
    let r0: Vec<f64> = r0.iter().map(|v| *v as f64).collect();
    let report = |name: &str, f: &mut dyn FnMut(&mut [f64], &mut [f64])| {
        let (mut l, mut r) = (l0.clone(), r0.clone());
        let t = Instant::now();
        for (a, b) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
            f(a, b);
        }
        println!(
            "{name:<10} {:.2} %",
            t.elapsed().as_secs_f64() / secs as f64 * 100.0
        );
    };
    let mut dc = DcBlock::new(sr);
    report("dc", &mut |a, b| {
        for i in 0..a.len() {
            let (x, y) = dc.tick(true, a[i], b[i]);
            a[i] = x;
            b[i] = y;
        }
    });
    let mut eq = ToneEq::new(sr);
    let ts = ToneSettings {
        low_db: 2.0,
        high_db: 1.0,
        tilt_db: -1.0,
        bloom_db: 0.5,
        soft_top_db: -0.5,
        dip_db: -0.5,
        lowcut: 25.0,
        mid_db: 0.5,
        ..Default::default()
    };
    eq.jump(&ts);
    report("tone eq", &mut |a, b| {
        eq.update(&ts);
        for i in 0..a.len() {
            let (x, y) = eq.tick(a[i], b[i]);
            a[i] = x;
            b[i] = y;
        }
    });
    let mut d = DynEq::new(sr);
    let ds = DynSettings {
        mud_freq: 300.0,
        mud_depth: 3.0,
        mud_static: 0.3,
        res_freq: 3500.0,
        res_depth: 3.0,
        deess_freq: 7000.0,
        deess_depth: 3.0,
        deess_mode: 0,
    };
    report("dyn eq", &mut |a, b| d.process(&ds, a, b));
    let mut mb = Multiband::new(sr);
    let ms = MbSettings {
        amount: [0.4; 3],
        xlow: 150.0,
        xhigh: 4000.0,
        ..Default::default()
    };
    mb.jump(&ms);
    report("multiband", &mut |a, b| mb.process(&ms, None, a, b));
    let mut g = Glue::new(sr);
    let gs = GlueSettings {
        amount: 0.5,
        ratio: 2.0,
        attack_ms: 10.0,
        release_ms: 0.0,
        mix: 1.0,
    };
    g.jump(&gs);
    report("glue", &mut |a, b| g.process(&gs, a, b));
    let mut w = Warmth::new(sr);
    let ws = WarmthSettings {
        amount: 0.4,
        kind: 0,
    };
    w.jump(&ws);
    report("warmth", &mut |a, b| w.process(&ws, a, b));
    let mut w0 = Warmth::new(sr);
    let ws0 = WarmthSettings {
        amount: 0.0,
        kind: 0,
    };
    report("warmth off", &mut |a, b| w0.process(&ws0, a, b));
    let mut t = Tape::new(sr);
    let tps = TapeSettings {
        amount: 0.4,
        speed: 2,
        formula: 3,
        wow: 1.0,
        hiss_db: None,
    };
    t.jump(&tps);
    report("tape", &mut |a, b| t.process(&tps, a, b));
    let mut t0 = Tape::new(sr);
    let tps0 = TapeSettings { amount: 0.0, ..tps };
    report("tape off", &mut |a, b| t0.process(&tps0, a, b));
    let mut st = Stereo::new(sr);
    let ss = StereoSettings {
        side: 1.2,
        mono_below: 120.0,
        side_air_db: 1.0,
    };
    st.jump(&ss);
    report("stereo", &mut |a, b| st.process(&ss, a, b));
    let mut lim = nirumasterlab_core::limiter::Limiter::new(sr);
    lim.set(true, 6.0, -1.0, 150.0, true);
    report("limiter", &mut |a, b| {
        for i in 0..a.len() {
            let (x, y) = lim.tick(a[i] as f32, b[i] as f32);
            a[i] = x as f64;
            b[i] = y as f64;
        }
    });
    let mut live = nirumasterlab_core::analysis::Live::new(sr);
    report("live meter", &mut |a, b| {
        let x: Vec<f32> = a.iter().map(|v| *v as f32).collect();
        let y: Vec<f32> = b.iter().map(|v| *v as f32).collect();
        live.process(&x, &y);
    });
}
