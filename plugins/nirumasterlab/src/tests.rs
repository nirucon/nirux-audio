use super::*;
use niruaudio::plugin::{new_shared, Transport};
use nirumasterlab_core::presets;

fn ctx<'a>(shared: &'a Shared, sr: f32, playing: bool) -> Context<'a> {
    Context {
        transport: Transport {
            playing,
            ..Default::default()
        },
        shared,
        sample_rate: sr,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    }
}

fn run(
    p: &mut NiruMasterLab,
    shared: &Shared,
    values: &[f32],
    l: &mut [f32],
    r: &mut [f32],
    sr: f32,
) {
    for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        p.process(values, &ctx(shared, sr, true), a, b);
    }
}

#[test]
fn every_parameter_is_on_the_editor() {
    let spec = editor_spec();
    for (i, p) in PARAMS.iter().enumerate() {
        let used = spec.widgets.iter().any(|w| match w {
            Widget::Knob { param, .. }
            | Widget::Switch { param, .. }
            | Widget::Toggle { param, .. } => *param == i,
            _ => false,
        });
        assert!(used, "{} is not on the editor", p.key);
    }
    assert_eq!(spec.widget_page.len(), spec.widgets.len());
}

#[test]
fn silence_in_gives_silence_out() {
    let sr = 48000.0;
    let shared = new_shared::<NiruMasterLab>();
    let mut p = NiruMasterLab::new(sr, 512, shared.clone());
    let values = shared.snapshot();
    let mut l = vec![0.0f32; 48000];
    let mut r = l.clone();
    run(&mut p, &shared, &values, &mut l, &mut r, sr);
    assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
}

#[test]
fn latency_is_reported_exactly() {
    let sr = 48000.0;
    let shared = new_shared::<NiruMasterLab>();
    let mut p = NiruMasterLab::new(sr, 512, shared.clone());
    let mut values = shared.snapshot();
    values[LEVEL_MODE] = 1.0;
    let mut l = vec![0.0f32; 8192];
    l[100] = 0.25;
    let mut r = l.clone();
    run(&mut p, &shared, &values, &mut l, &mut r, sr);
    let pos = l
        .iter()
        .enumerate()
        .fold(
            (0, 0.0f32),
            |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
        )
        .0;
    assert_eq!(pos - 100, p.latency() as usize);
}

#[test]
fn stable_at_every_rate_with_extreme_settings() {
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 192000.0] {
        let shared = new_shared::<NiruMasterLab>();
        let mut p = NiruMasterLab::new(sr, 512, shared.clone());
        let mut values = shared.snapshot();
        for (i, info) in PARAMS.iter().enumerate() {
            if i != PREVIEW && i != COMPARE {
                values[i] = info.max;
            }
        }
        values[LEVEL_MODE] = 1.0;
        let (mut l, mut r) = presets::test_mix(sr, 2.0);
        run(&mut p, &shared, &values, &mut l, &mut r, sr);
        assert!(
            l.iter()
                .chain(r.iter())
                .all(|v| v.is_finite() && v.abs() <= 1.0),
            "{sr}"
        );
        for v in values.iter_mut() {
            *v = 0.0;
        }
        for (i, info) in PARAMS.iter().enumerate() {
            values[i] = info.min;
        }
        let (mut l, mut r) = presets::test_mix(sr, 2.0);
        run(&mut p, &shared, &values, &mut l, &mut r, sr);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "{sr} min");
    }
}

#[test]
fn every_preview_mode_runs_and_differs() {
    let sr = 48000.0;
    let (l0, r0) = presets::test_mix(sr, 6.0);
    let mut outs = Vec::new();
    for mode in 0..PREVIEWS.len() {
        let shared = new_shared::<NiruMasterLab>();
        let mut p = NiruMasterLab::new(sr, 512, shared.clone());
        let mut values = shared.snapshot();
        values[LEVEL_MODE] = 1.0;
        values[DRIVE] = 6.0;
        values[PREVIEW] = mode as f32;
        values[PLATFORM] = 1.0;
        let (mut l, mut r) = (l0.clone(), r0.clone());
        run(&mut p, &shared, &values, &mut l, &mut r, sr);
        assert!(l.iter().all(|v| v.is_finite()));
        outs.push(l);
    }
    for m in 1..outs.len() {
        let d: f32 = outs[0][48000..]
            .iter()
            .zip(&outs[m][48000..])
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(d > 1.0, "preview {} changes nothing ({d})", PREVIEWS[m]);
    }
}

#[test]
fn bypass_compare_plays_the_dry_mix_in_time() {
    let sr = 48000.0;
    let shared = new_shared::<NiruMasterLab>();
    let mut p = NiruMasterLab::new(sr, 512, shared.clone());
    let mut values = shared.snapshot();
    values[COMPARE] = 2.0;
    values[WARMTH] = 80.0;
    // A master louder than the mix: the mix plays as it is.
    values[LEVEL_MODE] = 1.0;
    values[DRIVE] = 6.0;
    let (l0, r0) = presets::test_mix(sr, 2.0);
    let (mut l, mut r) = (l0.clone(), r0.clone());
    run(&mut p, &shared, &values, &mut l, &mut r, sr);
    let lat = p.latency() as usize;
    for i in 48000..48100 {
        assert!((l[i] - l0[i - lat]).abs() < 1e-6);
    }
}

/// Before and after play at the same loudness: the louder one is turned
/// down (a loud master in Matched, a loud mix in Bypass), nothing up.
#[test]
fn before_and_after_play_at_equal_loudness() {
    let sr = 48000.0;
    let (l0, r0) = presets::test_mix(sr, 10.0);
    let mix = nirumasterlab_core::offline::integrated(&l0, &r0, 48000);
    let play = |drive: f32, compare: f32| {
        let shared = new_shared::<NiruMasterLab>();
        let mut p = NiruMasterLab::new(sr, 512, shared.clone());
        let mut values = shared.snapshot();
        values[LEVEL_MODE] = 1.0;
        values[DRIVE] = drive;
        values[COMPARE] = compare;
        let (mut l, mut r) = (l0.clone(), r0.clone());
        run(&mut p, &shared, &values, &mut l, &mut r, sr);
        nirumasterlab_core::offline::integrated(&l[48000 * 4..], &r[48000 * 4..], 48000)
    };
    // A loud master: after is turned down to the mix, before is the mix.
    let loud = play(10.0, 0.0);
    assert!(loud > mix + 5.0, "{loud} vs {mix}");
    let after = play(10.0, 1.0);
    let before = play(10.0, 2.0);
    assert!((after - before).abs() < 1.0, "{after} vs {before}");
    assert!((before - mix).abs() < 0.3, "{before} vs {mix}");
    // A quiet master: before is turned down to it.
    let quiet = play(-8.0, 0.0);
    assert!(quiet < mix - 4.0);
    let after = play(-8.0, 1.0);
    let before = play(-8.0, 2.0);
    assert!((after - quiet).abs() < 0.3, "{after} vs {quiet}");
    assert!((before - quiet).abs() < 1.0, "{before} vs {quiet}");
}

#[test]
fn auto_level_learns_the_target() {
    let sr = 48000.0;
    let shared = new_shared::<NiruMasterLab>();
    let mut p = NiruMasterLab::new(sr, 512, shared.clone());
    let mut values = shared.snapshot();
    values[LOUDNESS] = -12.0;
    values[GLUE] = 30.0;
    let (l0, r0) = presets::test_mix(sr, 60.0);
    let (l1, r1): (Vec<f32>, Vec<f32>) =
        l0.iter().zip(&r0).map(|(a, b)| (a * 0.3, b * 0.3)).unzip();
    let (mut l, mut r) = (l1.clone(), r1.clone());
    run(&mut p, &shared, &values, &mut l, &mut r, sr);
    assert_eq!(shared.data_get(engine::DATA_FLAGS), 1, "learned");
    // Play it again from the top: the level is now right.
    p.engine.reset_meters();
    let (mut l, mut r) = (l1, r1);
    run(&mut p, &shared, &values, &mut l, &mut r, sr);
    let got = nirumasterlab_core::offline::integrated(&l[48000 * 5..], &r[48000 * 5..], 48000);
    assert!((got + 12.0).abs() < 0.6, "{got}");
    // A new instance with the saved data starts with the learned level.
    let mut q = NiruMasterLab::new(sr, 512, shared.clone());
    assert!((q.engine.auto_drive - p.engine.auto_drive).abs() < 1e-6);
    let mut z = vec![0.0f32; 512];
    let mut z2 = z.clone();
    q.process(&values, &ctx(&shared, sr, false), &mut z, &mut z2);
}

#[test]
fn every_factory_preset_loads() {
    for text in presets::FACTORY {
        let pr = niruaudio::preset::parse_preset(&PARAMS, text, true);
        assert_eq!(pr.values.len(), PARAMS.len(), "{}", pr.name);
    }
}

/// The cost of one instance at 48 kHz with a busy preset (release only).
#[test]
fn cost_is_low() {
    if cfg!(debug_assertions) {
        return;
    }
    let sr = 48000.0;
    let shared = new_shared::<NiruMasterLab>();
    let mut p = NiruMasterLab::new(sr, 512, shared.clone());
    let pr = presets::factory()
        .into_iter()
        .find(|p| p.name == "Doom Weight")
        .unwrap();
    let mut values = pr.values.clone();
    values[TAPE] = 40.0;
    values[CLIP] = 30.0;
    let secs = 20.0;
    let (mut l, mut r) = presets::test_mix(sr, secs);
    // This thread's own CPU time, so tests running in parallel (CI) do not
    // count; wall time when the kernel does not tell.
    let thread_ns = || {
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok())
    };
    let t = std::time::Instant::now();
    let c0 = thread_ns();
    run(&mut p, &shared, &values, &mut l, &mut r, sr);
    let spent = match (c0, thread_ns()) {
        (Some(a), Some(b)) if b > a => (b - a) as f64 / 1e9,
        _ => t.elapsed().as_secs_f64(),
    };
    let cpu = spent / secs as f64 * 100.0;
    eprintln!("NIRUMASTERLAB at 48 kHz: {cpu:.2} % of one core");
    assert!(cpu < 8.0, "{cpu}");
}
