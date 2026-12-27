//! 1.7.0 perf: waveform overviews on the peak worker. The Edit view asks
//! the worker and draws a light placeholder until the overview is in,
//! a clip change cancels what only Edit waited for, and nothing is built
//! twice. `peak_probe` (ignored; `NIRUDAW_PEAK_PROBE=1`) measures what the
//! UI thread spends opening a 10 minute stereo take in Edit.
use super::edit::EditView;
use super::edit_tests::{demo, tmpdir, Fx, AUDIO};
use super::peaks::PeakCache;
use super::view::{Mouse, MouseEv, View};
use crate::model::*;
use niruaudio::gui::canvas::{Canvas, Fonts, R};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A stereo 32-bit float take of `secs` at 48 kHz (a quiet swell).
fn long_wav(path: &Path, secs: usize) {
    let rate = 48000usize;
    let n = rate * secs;
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut seed: u32 = 3;
    for i in 0..n {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
        let env = 0.2 + 0.6 * ((i / rate) % 7) as f32 / 7.0;
        l[i] = noise * env;
        r[i] = noise * env * 0.8;
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    crate::engine::media::write_wav_f32(path, rate as u32, &[&l, &r]).unwrap();
}

/// Point the demo's AUDIO clip at `file` (whole, `frames` long).
fn point_audio_at(fx: &mut Fx, file: &str, frames: u64) {
    for t in fx.p.tracks.iter_mut() {
        for c in Arc::make_mut(t).clips.iter_mut() {
            if c.id != AUDIO {
                continue;
            }
            let c = Arc::make_mut(c);
            if let ClipData::Audio {
                frames: f,
                takes,
                fade_in,
                fade_out,
                ..
            } = &mut c.data
            {
                *f = frames;
                *takes = vec![AudioTake {
                    file: file.into(),
                    src: 0,
                }];
                *fade_in = 0;
                *fade_out = 0;
            }
        }
    }
    fx.version += 1;
}

/// One frame: the mouse move the frame sends first, then the draw; its
/// time on this (the UI) thread.
fn frame(v: &mut EditView, fx: &Fx, pm: &mut tiny_skia::Pixmap, fonts: &mut Fonts) -> Duration {
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let r = R::new(0.0, 41.0, w, h - 65.0);
    let t = Instant::now();
    let mut o = Vec::new();
    let m = Mouse {
        x: 1.0,
        y: 50.0,
        ev: MouseEv::Move,
        mods: Default::default(),
    };
    v.mouse(&m, r, &fx.ctx(), &mut o);
    let mut c = Canvas::new(pm, 1.0, fonts);
    c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
    v.draw(&mut c, r, &fx.ctx());
    t.elapsed()
}

#[test]
#[ignore]
fn peak_probe() {
    if std::env::var_os("NIRUDAW_PEAK_PROBE").is_none() {
        return;
    }
    let d = tmpdir("peak-probe");
    let file = "media/long-take.wav";
    let secs = 600;
    let t = Instant::now();
    long_wav(&d.join(file), secs);
    eprintln!("probe: wrote {secs} s stereo in {:?}", t.elapsed());
    let mut fx = demo(&d);
    point_audio_at(&mut fx, file, 48000 * secs as u64);
    fx.ui.edit_clip = Some(AUDIO);
    let cache = d.join("media/.peaks");
    let mut pm = tiny_skia::Pixmap::new(1920, 1080).unwrap();
    let mut fonts = Fonts::new();
    for cold in [true, false, true, false, true, false] {
        for worker in [false, true] {
            if cold {
                let _ = std::fs::remove_dir_all(&cache);
            }
            let pc = Rc::new(RefCell::new(PeakCache::new()));
            // `worker`: the frame's cache (the app); else the view's own
            // (tests; before 1.7.0 this read the file on this thread).
            let mut v = if worker {
                EditView::new().with_peaks(pc.clone())
            } else {
                EditView::new()
            };
            let t0 = Instant::now();
            let first = frame(&mut v, &fx, &mut pm, &mut fonts);
            let (mut ui, mut worst, mut frames) = (first, first, 1);
            if worker {
                // The frame loop: wait on the pipe (here: sleep a frame),
                // take what arrived, redraw.
                while pc.borrow().loading(file) && t0.elapsed() < Duration::from_secs(60) {
                    std::thread::sleep(Duration::from_millis(16));
                    let tc = Instant::now();
                    pc.borrow_mut().collect();
                    let took = tc.elapsed();
                    let f = frame(&mut v, &fx, &mut pm, &mut fonts) + took;
                    ui += f;
                    worst = worst.max(f);
                    frames += 1;
                }
            }
            let ready = t0.elapsed();
            let after = frame(&mut v, &fx, &mut pm, &mut fonts);
            eprintln!(
                "probe: {} {}: first frame {:.1} ms, worst frame {:.1} ms, UI thread {:.1} ms over {frames} frames, wave ready after {:.1} ms, next frame {:.1} ms",
                if cold { "cold (no .peaks)" } else { "warm (.peaks)" },
                if worker { "frame's cache" } else { "own cache" },
                first.as_secs_f64() * 1e3,
                worst.as_secs_f64() * 1e3,
                ui.as_secs_f64() * 1e3,
                ready.as_secs_f64() * 1e3,
                after.as_secs_f64() * 1e3,
            );
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A pixmap of one Edit frame.
fn picture(v: &mut EditView, fx: &Fx) -> tiny_skia::Pixmap {
    let mut pm = tiny_skia::Pixmap::new(1366, 768).unwrap();
    let mut fonts = Fonts::new();
    frame(v, fx, &mut pm, &mut fonts);
    pm
}

fn cache_of(v: &EditView) -> Rc<RefCell<PeakCache>> {
    v.peaks.clone().expect("the view made its cache")
}

/// Wait until the worker is done with everything (also what it dropped)
/// and what it built is taken.
fn settle(pc: &Rc<RefCell<PeakCache>>) {
    let t = Instant::now();
    while !pc.borrow().idle() && t.elapsed().as_secs() < 30 {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(pc.borrow_mut().wait(Duration::from_secs(30)));
}

#[test]
fn edit_draws_a_placeholder_then_the_same_wave_as_before() {
    let d = tmpdir("peaks-placeholder");
    let file = "media/take-a.wav";
    long_wav(&d.join(file), 20);
    let mut fx = demo(&d);
    point_audio_at(&mut fx, file, 48000 * 20);
    fx.ui.edit_clip = Some(AUDIO);
    // The first frame asks the worker and does not wait for it.
    let mut v = EditView::new();
    let first = picture(&mut v, &fx);
    let pc = cache_of(&v);
    assert!(pc.borrow().loading(file), "not asked for");
    assert!(pc.borrow().cached(file).is_none());
    // The worker's answer arrives; the next frame draws the wave.
    assert!(pc.borrow_mut().wait(Duration::from_secs(30)));
    assert!(pc.borrow().cached(file).is_some());
    let ready = picture(&mut v, &fx);
    assert!(first.data() != ready.data(), "the wave did not show");
    if let Some(out) = std::env::var_os("NIRUDAW_SHOTS") {
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        first.save_png(out.join("edit-wave-loading.png")).unwrap();
        ready.save_png(out.join("edit-wave-ready.png")).unwrap();
    }
    // What is finally drawn is what a view that had the overview before
    // its first frame draws, pixel for pixel.
    let mut had = EditView::new();
    assert!(had.load_waves(&fx.ctx()));
    let direct = picture(&mut had, &fx);
    assert!(ready.data() == direct.data(), "the wave differs");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_clip_change_cancels_what_only_edit_waited_for() {
    let d = tmpdir("peaks-cancel");
    let (long, short) = ("media/long.wav", "media/short.wav");
    long_wav(&d.join(long), 300);
    long_wav(&d.join(short), 5);
    let mut fx = demo(&d);
    point_audio_at(&mut fx, long, 48000 * 300);
    fx.ui.edit_clip = Some(AUDIO);
    let mut v = EditView::new();
    picture(&mut v, &fx);
    let pc = cache_of(&v);
    assert!(pc.borrow().loading(long));
    // The clip changes before the long take's overview is in.
    point_audio_at(&mut fx, short, 48000 * 5);
    picture(&mut v, &fx);
    assert!(!pc.borrow().loading(long), "the long take is still wanted");
    assert!(pc.borrow().loading(short));
    settle(&pc);
    assert!(pc.borrow().cached(short).is_some());
    assert!(pc.borrow().cached(long).is_none());
    let counts = pc.borrow().counts.clone();
    assert_eq!(
        counts.cancelled.load(std::sync::atomic::Ordering::Relaxed),
        1
    );
    // Dropped part way (or before it began): nothing cached on disk.
    assert!(!d.join("media/.peaks/long.wav.npk").exists());
    // Leaving the audio editor (a MIDI clip) cancels too.
    point_audio_at(&mut fx, long, 48000 * 300);
    picture(&mut v, &fx);
    assert!(pc.borrow().loading(long));
    fx.ui.edit_clip = Some(super::edit_tests::MELODY);
    picture(&mut v, &fx);
    assert!(!pc.borrow().loading(long));
    settle(&pc);
    assert_eq!(
        counts.cancelled.load(std::sync::atomic::Ordering::Relaxed),
        2
    );
    // What Record (or anyone else) also waits for is not cancelled.
    fx.ui.edit_clip = Some(AUDIO);
    picture(&mut v, &fx);
    pc.borrow_mut().get(&d, long);
    point_audio_at(&mut fx, short, 48000 * 5);
    picture(&mut v, &fx);
    assert!(pc.borrow().loading(long), "Record's request went too");
    settle(&pc);
    assert!(pc.borrow().cached(long).is_some());
    assert_eq!(
        counts.cancelled.load(std::sync::atomic::Ordering::Relaxed),
        2
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn an_overview_is_built_once_and_a_stale_one_is_dropped() {
    use std::sync::atomic::Ordering::Relaxed;
    let d = tmpdir("peaks-once");
    let file = "media/take.wav";
    long_wav(&d.join(file), 30);
    let mut fx = demo(&d);
    point_audio_at(&mut fx, file, 48000 * 30);
    fx.ui.edit_clip = Some(AUDIO);
    // Edit and Record ask for the same file over many frames.
    let pc = Rc::new(RefCell::new(PeakCache::new()));
    let mut v = EditView::new().with_peaks(pc.clone());
    for _ in 0..6 {
        picture(&mut v, &fx);
        pc.borrow_mut().get(&d, file);
    }
    settle(&pc);
    for _ in 0..3 {
        picture(&mut v, &fx);
        assert!(pc.borrow_mut().get(&d, file).is_some());
    }
    let counts = pc.borrow().counts.clone();
    assert_eq!(counts.started.load(Relaxed), 1, "built more than once");
    // The file changes while its overview loads: the old answer is
    // dropped and the new file's arrives.
    pc.borrow_mut().invalidate(file);
    assert!(pc.borrow_mut().get(&d, file).is_none());
    let tmp = d.join("media/next.wav");
    long_wav(&tmp, 12);
    std::fs::rename(&tmp, d.join(file)).unwrap();
    pc.borrow_mut().invalidate(file);
    assert!(pc.borrow_mut().get(&d, file).is_none());
    settle(&pc);
    let p = pc.borrow().cached(file).expect("the new overview");
    let frames = p.data[0].len() as u64 * p.step;
    assert!(
        frames.abs_diff(48000 * 12) < p.step,
        "an old overview stayed ({frames} frames)"
    );
    let _ = std::fs::remove_dir_all(&d);
}
