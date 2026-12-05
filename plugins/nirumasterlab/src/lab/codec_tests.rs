//! Listening through a codec and the streaming preview, with a generated
//! album: the codec region plays sample aligned with the master, its
//! difference cancels, it loops, the fallback without encoders says so;
//! the streaming gain comes from the measured loudness.
use crate::lab::app::{self, App};
use crate::lab::codec_view::{self, NO_TOOLS};
use crate::lab::player::{CodecClip, Player, HEAR_CODEC, HEAR_DIFFERENCE, HEAR_MASTER};
use crate::lab::*;
use nirumasterlab_core::codec::Codec;
use nirumasterlab_core::output::Source;
use nirumasterlab_core::params::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait(f: impl Fn() -> bool, secs: u64) -> bool {
    let t = Instant::now();
    while t.elapsed().as_secs() < secs {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f()
}

/// Play from the start until `frames` and give the left channel.
fn play(p: &mut Player, a: &App, frames: usize) -> Vec<f32> {
    a.ctl.seek.store(0, Ordering::Relaxed);
    a.ctl.playing.store(true, Ordering::Relaxed);
    let mut out = Vec::with_capacity(frames);
    let (mut l, mut r) = (vec![0.0f32; 480], vec![0.0f32; 480]);
    while out.len() < frames {
        p.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    a.ctl.playing.store(false, Ordering::Relaxed);
    out.truncate(frames);
    out
}

fn db(x: &[f32], y: &[f32]) -> f64 {
    let e: f64 = x.iter().zip(y).map(|(a, b)| ((a - b) as f64).powi(2)).sum();
    let s: f64 = x.iter().map(|a| (*a as f64).powi(2)).sum();
    10.0 * (e / s.max(1e-30)).log10()
}

#[test]
fn codec_listening_is_aligned_loops_and_falls_back() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-codec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let project = demo_project(&dir, 2, 6.0);
    let shared = new_shared();
    let (a, rx) = App::install(shared.clone(), Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(|| a.measured(), 180), "the masters were measured");
    // The first track's audio composed and in the program.
    assert!(wait(
        || {
            let st = a.state();
            st.keys.first().is_some_and(|k| st.audio.contains_key(k))
        },
        60
    ));
    a.refresh_program();
    let mut p = Player::new(48000.0, shared.clone(), a.ctl.clone());
    let rate = 48000usize;
    let (from, to) = (1.0, 4.0);
    let end = rate * 5;

    // Without encoders: an approximation that says what to install.
    NO_TOOLS.store(true, Ordering::Relaxed);
    let (clip, done) = codec_view::make(&a, Codec::Mp3Cbr320, 0, from, to).unwrap();
    NO_TOOLS.store(false, Ordering::Relaxed);
    assert!(done.approx);
    assert!(done.note.contains("approximation") && done.note.contains("install"));
    assert_eq!(clip.coded_l.len(), clip.master_l.len());
    assert_eq!(clip.master_l.len(), 3 * rate);
    assert_eq!(clip.from, rate as u64);

    // The master as it plays.
    a.ctl.codec_hear.store(HEAR_MASTER, Ordering::Relaxed);
    let live = play(&mut p, &a, end);
    // The offline master of the region in place of the master: sample
    // aligned, so it matches the live master closely.
    let same = CodecClip {
        coded_l: clip.master_l.clone(),
        coded_r: clip.master_r.clone(),
        ..clip
    };
    let (ml, mr) = (same.master_l.clone(), same.master_r.clone());
    a.ctl.set_codec(Some(Arc::new(same)));
    a.ctl.codec_hear.store(HEAR_CODEC, Ordering::Relaxed);
    let heard = play(&mut p, &a, 4 * rate - 2000);
    let lat = p.latency();
    let (x0, x1) = (rate + lat + 4800, 4 * rate - 4800);
    let e = db(&live[x0..x1], &heard[x0..x1]);
    assert!(e < -30.0, "the clip lines up with the master: {e:.1} dB");
    // One sample off would not.
    let off = db(&live[x0..x1], &heard[x0 + 1..x1 + 1]);
    assert!(off > e + 6.0, "{off:.1} vs {e:.1}");

    // The difference of a clip equal to the master is silence.
    a.ctl.codec_hear.store(HEAR_DIFFERENCE, Ordering::Relaxed);
    let diff = play(&mut p, &a, 4 * rate - 2000);
    let peak = diff[x0..x1].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak < 1e-6, "{peak}");
    // Before the region the master plays.
    let pre = db(&live[2400..rate - 2400], &diff[2400..rate - 2400]);
    assert!(pre < -30.0, "{pre}");

    // The region loops while the codec is heard.
    a.ctl.codec_hear.store(HEAR_CODEC, Ordering::Relaxed);
    let _ = play(&mut p, &a, 4 * rate + lat + 9600);
    let pos = a.ctl.pos.load(Ordering::Relaxed) as usize;
    assert!(
        pos >= rate + lat && pos < 4 * rate + lat,
        "looped back into the region: {pos}"
    );
    // Back to the master: the playhead runs on.
    a.ctl.codec_hear.store(HEAR_MASTER, Ordering::Relaxed);
    let _ = play(&mut p, &a, end);
    assert!(a.ctl.pos.load(Ordering::Relaxed) as usize >= end);
    let _ = (ml, mr);

    // A real encoder when there is one: aligned with the master.
    if nirumasterlab_core::codec::Tools::detect()
        .missing(Codec::Mp3Cbr320, 48000)
        .is_none()
    {
        let (clip, done) = codec_view::make(&a, Codec::Mp3Cbr320, 0, from, to).unwrap();
        assert!(!done.approx, "{}", done.note);
        assert!(done.diff_db < -15.0, "{}", done.diff_db);
        assert!(done.tp_coded.is_finite());
        let _ = clip;
    }

    // The keys: C starts listening (on its thread), Shift+C stops.
    NO_TOOLS.store(true, Ordering::Relaxed);
    codec_view::cycle(&a, false);
    assert!(wait(|| codec_view::listening().done.is_some(), 60));
    assert_eq!(a.ctl.codec_hear.load(Ordering::Relaxed), HEAR_CODEC);
    codec_view::hear(&a, HEAR_MASTER);
    assert_eq!(a.ctl.codec_hear.load(Ordering::Relaxed), HEAR_MASTER);
    codec_view::cycle(&a, true);
    assert!(codec_view::listening().done.is_none());
    NO_TOOLS.store(false, Ordering::Relaxed);
    // Listening never touched what the masters are measured with.
    let saved = a.project_now().to_toml();
    assert!(
        !saved.to_lowercase().contains("mp3 320"),
        "nothing of it in the project"
    );

    a.quit.store(true, Ordering::Release);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_streaming_preview_plays_the_measured_gain_at_once() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-stream-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let project = demo_project(&dir, 2, 6.0);
    let shared = new_shared();
    let (a, rx) = App::install(shared.clone(), Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(|| a.measured(), 180));
    assert!(wait(
        || {
            let st = a.state();
            st.keys.first().is_some_and(|k| st.audio.contains_key(k))
        },
        60
    ));
    a.refresh_program();
    let (integ, tp) = {
        let st = a.state();
        let m = st.info(0).and_then(|x| x.master.clone()).unwrap();
        (m.integrated, m.true_peak)
    };
    // Deezer, by the measured loudness.
    codec_view::set_platform(&shared, 6);
    assert_eq!(shared.get(PREVIEW).round() as usize, PREVIEW_STREAM);
    let want = nirumasterlab_core::deliver::streaming(6).preview_gain(integ, tp);
    let mut p = Player::new(48000.0, shared.clone(), a.ctl.clone());
    a.ctl.seek.store(0, Ordering::Relaxed);
    a.ctl.playing.store(true, Ordering::Relaxed);
    let (mut l, mut r) = (vec![0.0f32; 480], vec![0.0f32; 480]);
    // Half a second in, the meters' gain is already the measured one.
    for _ in 0..60 {
        p.render(&mut l, &mut r);
    }
    let got = shared.scope[crate::ui::scope::STREAM_GAIN].get();
    assert!((got - want).abs() < 0.01, "{got} vs {want}");
    let (g, s) = codec_view::stream_now(&a, &shared).unwrap();
    assert!((g - want).abs() < 1e-4);
    assert!(s.starts_with("Deezer "), "{s}");
    // The album as one (Spotify has album normalisation).
    codec_view::set_platform(&shared, 0);
    a.ctl.album_norm.store(true, Ordering::Relaxed);
    a.refresh_program();
    let (_, s) = codec_view::stream_now(&a, &shared).unwrap();
    assert!(s.contains("the album"), "{s}");
    a.ctl.album_norm.store(false, Ordering::Relaxed);
    a.ctl.playing.store(false, Ordering::Relaxed);
    a.quit.store(true, Ordering::Release);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}
