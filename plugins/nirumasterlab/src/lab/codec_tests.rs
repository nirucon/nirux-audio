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

#[test]
fn the_reference_list_is_kept_switched_and_compared() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-refs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let project = demo_project(&dir, 2, 6.0);
    let shared = new_shared();
    let (a, rx) = App::install(shared.clone(), Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(|| a.measured(), 180));
    // Three references of different lengths and loudness.
    let mut files = Vec::new();
    for (k, (secs, g)) in [(8.0f32, 0.3f32), (10.0, 0.9), (12.0, 0.6)]
        .iter()
        .enumerate()
    {
        let (mut l, mut r) = nirumasterlab_core::presets::test_mix(44100.0, *secs);
        for v in l.iter_mut().chain(r.iter_mut()) {
            *v *= g;
        }
        let f = dir.join(format!("Ref {}.wav", k + 1));
        nirumasterlab_core::wav::write_file(
            &f,
            44100,
            &[&l, &r],
            nirumasterlab_core::wav::SampleFormat::Int24,
            &Default::default(),
        )
        .unwrap();
        files.push(f.to_string_lossy().to_string());
    }
    a.state().project.references = files.clone();
    crate::lab::refs::pick(&a, 1);
    assert!(wait(|| a.state().loaded_ref == Some(1), 60));
    assert_eq!(a.state().project.reference_sel, 1);
    // Level matched to the master under the playhead.
    let gain = a.ctl.ref_gain.get();
    let (m, r) = {
        let st = a.state();
        (
            st.info(0)
                .and_then(|x| x.master.as_ref())
                .unwrap()
                .integrated,
            st.ref_loudness.unwrap(),
        )
    };
    assert!((gain - (m - r)).abs() < 0.01, "{gain} {m} {r}");
    // The same place in the song: half way through the first track.
    let half = {
        let st = a.state();
        let s = &st.layout().tracks[0];
        (s.start + s.end) / 2.0
    };
    a.seek_time(half);
    crate::lab::refs::step(&a, 1);
    assert!(wait(|| a.state().loaded_ref == Some(2), 60));
    assert!(a.ctl.reference.load(Ordering::Relaxed));
    let frames = a.ctl.ref_frames.load(Ordering::Relaxed) as f64;
    let at = a.ctl.ref_seek.load(Ordering::Relaxed) as f64;
    assert!((at / frames - 0.5).abs() < 0.02, "{at} of {frames}");
    crate::lab::refs::step(&a, 1);
    assert!(wait(|| a.state().loaded_ref == Some(0), 60));
    crate::lab::refs::step(&a, -1);
    assert!(wait(|| a.state().loaded_ref == Some(2), 60));
    // The difference in tone, width and punch.
    let (name, d) = crate::lab::refs::difference(&a, false).expect("a difference");
    assert_eq!(name, "Ref 3");
    assert_eq!(d.lines().len(), 4);
    assert!(crate::lab::refs::difference(&a, true).is_some());
    // Reorder and remove follow the chosen one.
    crate::lab::refs::move_ref(&a, 2, -1);
    assert_eq!(a.state().project.references[1], files[2]);
    assert_eq!(a.state().loaded_ref, Some(1));
    assert_eq!(a.state().project.reference_sel, 1);
    a.undo();
    assert_eq!(a.state().project.references, files);
    a.redo();
    crate::lab::refs::remove(&a, 0);
    assert_eq!(a.state().project.references.len(), 2);
    assert_eq!(a.state().loaded_ref, Some(0));
    assert_eq!(a.state().project.reference_sel, 0);
    // Kept in the project: saved and opened again, the chosen one too.
    crate::lab::refs::pick(&a, 1);
    assert!(wait(|| a.state().loaded_ref == Some(1), 60));
    let file = dir.join("Refs.nmlab");
    a.save_to(&file);
    let back = nirumasterlab_core::project::Project::load(&file).unwrap();
    assert_eq!(back.references.len(), 2);
    assert_eq!(back.reference_sel, 1);
    a.open_project(&file);
    assert!(wait(|| a.state().loaded_ref == Some(1), 60));
    // Removing the last one stops the reference.
    crate::lab::refs::remove(&a, 1);
    crate::lab::refs::remove(&a, 0);
    assert!(wait(|| a.state().loaded_ref.is_none(), 30));
    assert!(!a.ctl.reference.load(Ordering::Relaxed));
    a.quit.store(true, Ordering::Release);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_listening_package_plays_offline() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-pack-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut project = demo_project(&dir, 2, 5.0);
    project.deliver.folder = dir.join("Out").to_string_lossy().to_string();
    project.deliver.digital = true;
    project.deliver.wav = true;
    project.deliver.flac = false;
    project.deliver.mp3 = false;
    project.deliver.cd = false;
    project.deliver.vinyl = false;
    project.deliver.tape = false;
    let shared = new_shared();
    let (a, rx) = App::install(shared.clone(), Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(|| a.measured(), 180));
    // Before a render: a clear message.
    let e =
        crate::lab::listen_package::make(&a, crate::lab::listen_package::Kind::Flac).unwrap_err();
    assert!(e.contains("Render first"), "{e}");
    a.rendering.store(true, Ordering::Relaxed);
    a.job(app::Job::Render);
    assert!(wait(|| !a.rendering.load(Ordering::Relaxed), 600));
    assert!(a.state().outcome.is_some(), "rendered");
    // FLAC from the WAV masters.
    let pkg = crate::lab::listen_package::make(&a, crate::lab::listen_package::Kind::Flac).unwrap();
    let html = std::fs::read_to_string(pkg.join("index.html")).unwrap();
    let lower = html.to_lowercase();
    for bad in ["http:", "https:", "//cdn", "@import"] {
        assert!(!lower.contains(bad), "{bad}");
    }
    for addr in nirumasterlab_core::package::addresses(&html) {
        assert!(!addr.contains(':') && !addr.starts_with('/'), "{addr}");
        let file = addr.replace("%20", " ");
        assert!(pkg.join(&file).exists(), "{file} is in the package");
    }
    let sums = std::fs::read_to_string(pkg.join("checksums.md5")).unwrap();
    assert_eq!(sums.lines().count(), 2);
    for l in sums.lines() {
        let (sum, name) = l.split_once("  ").unwrap();
        assert!(name.ends_with(".flac"));
        let f = pkg.join(name);
        assert_eq!(nirumasterlab_core::md5::file_hex(&f).unwrap(), sum);
        let d = nirumasterlab_core::decode::decode_file(&f).unwrap();
        assert_eq!(d.rate, 48000);
        assert!(d.channels[0].len() > 48000 * 4);
    }
    for want in [
        "SEABC2600001",
        "Procession",
        "Ash Field",
        "Report.pdf",
        "LUFS",
    ] {
        assert!(html.contains(want), "{want}");
    }
    assert!(pkg.join("Report.pdf").exists() && pkg.join("Report.html").exists());
    // Opus, when ffmpeg can.
    if nirumasterlab_core::codec::ffmpeg_has_opus() {
        let pkg =
            crate::lab::listen_package::make(&a, crate::lab::listen_package::Kind::Opus).unwrap();
        let sums = std::fs::read_to_string(pkg.join("checksums.md5")).unwrap();
        assert!(sums.lines().all(|l| l.ends_with(".opus")));
    }
    a.quit.store(true, Ordering::Release);
    let _ = w.join();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn references_never_make_a_render_look_old() {
    let mut p = nirumasterlab_core::project::Project::default();
    let k = crate::lab::easy_ops::key_of(&p);
    p.references = vec!["/a.wav".into(), "/b.wav".into()];
    p.reference_sel = 1;
    assert_eq!(crate::lab::easy_ops::key_of(&p), k);
    p.album.title = "Other".into();
    assert_ne!(crate::lab::easy_ops::key_of(&p), k);
}
