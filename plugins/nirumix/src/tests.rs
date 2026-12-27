use super::*;
use crate::ai::{Config, Provider};
use crate::analysis::{band_freq, Analyser, Stats, BANDS};
use crate::mix::{Action, Suggestion};
use crate::registry::{TrackView, SLOTS, TIMEOUT_MS};
use niruaudio::preset::parse_preset;
use std::sync::Mutex;

/// Tests that use the process-wide registry run one at a time.
static REGISTRY: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

fn ctx(shared: &Shared) -> Context<'_> {
    Context {
        transport: Default::default(),
        shared,
        sample_rate: 48000.0,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    }
}

fn values_with(changes: &[(usize, f32)]) -> Vec<f32> {
    let mut v = defaults();
    for &(i, x) in changes {
        v[i] = x;
    }
    v
}

/// Stats with a spectrum that peaks at `f0` (and falls 12 dB per octave
/// squared away from it), at loudness `lufs`.
fn peaked(f0: f32, lufs: f32) -> Stats {
    let mut s = Stats {
        lufs_long: lufs,
        lufs_s: lufs,
        lufs_m: lufs,
        peak: lufs + 10.0,
        crest: 12.0,
        width: 0.3,
        corr: 0.8,
        low_corr: 0.95,
        low_side: -30.0,
        sound: true,
        ..Stats::default()
    };
    for k in 0..BANDS {
        let o = (band_freq(k) / f0).log2();
        let v = (lufs - 4.0 - 12.0 * o * o).max(-110.0);
        s.spec[k] = v;
        s.spec_long[k] = v;
    }
    s
}

// ---------------------------------------------------------------- registry

#[test]
fn registry_add_remove_and_timeout() {
    let _g = lock();
    let shareds: Vec<_> = (0..3)
        .map(|_| niruaudio::plugin::new_shared::<NiruMix>())
        .collect();
    let mut inst: Vec<NiruMix> = shareds
        .iter()
        .map(|s| NiruMix::new(48000.0, 256, s.clone()))
        .collect();
    let ids: Vec<u64> = inst.iter().map(|p| p.registration().unwrap().id).collect();
    let slots: Vec<usize> = inst
        .iter()
        .map(|p| p.registration().unwrap().slot)
        .collect();
    assert_eq!(
        slots.iter().collect::<std::collections::HashSet<_>>().len(),
        3
    );
    // Every instance sees the other two, and knows which one is itself.
    let me = Arc::as_ptr(&shareds[1]) as usize;
    let snap = registry::snapshot(me, registry::now_ms());
    for id in &ids {
        assert!(snap.iter().any(|t| t.id == *id), "{id} missing");
    }
    let mine: Vec<&TrackView> = snap.iter().filter(|t| t.mine).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].id, ids[1]);
    // Roles and names come from the instance.
    shareds[0].set(ROLE, role::BASS as f32);
    let v = shareds[0].snapshot();
    let (mut l, mut r) = (vec![0.1f32; 256], vec![0.1f32; 256]);
    inst[0].process(&v, &ctx(&shareds[0]), &mut l, &mut r);
    let snap = registry::snapshot(0, registry::now_ms());
    let t = snap.iter().find(|t| t.id == ids[0]).unwrap();
    assert_eq!(t.role, role::BASS);
    assert_eq!(t.name, "Bass");
    // Removing one leaves the others.
    let gone = inst.remove(2);
    drop(gone);
    let snap = registry::snapshot(0, registry::now_ms());
    assert!(!snap.iter().any(|t| t.id == ids[2]));
    assert!(snap.iter().any(|t| t.id == ids[0]));
    assert_eq!(SLOTS[slots[2]].owner.load(Ordering::Relaxed), 0);
    // A track that stopped processing long ago times out of the picture,
    // and its slot can be taken over.
    let later = registry::now_ms() + TIMEOUT_MS + 1000;
    let snap = registry::snapshot(0, later);
    assert!(!snap.iter().any(|t| t.id == ids[0] || t.id == ids[1]));
    let mut pinned = Vec::new();
    while let Some(s) = registry::pin_track("filler", role::OTHER, 1, &Stats::default()) {
        pinned.push(s);
    }
    let taken = registry::claim(999_999, later).expect("a stale slot is reclaimed");
    assert!(slots[..2].contains(&taken));
    assert!(!inst.iter().all(|p| p.registration().unwrap().owns()));
    // Clean up: the stale owner no longer clears what it lost.
    SLOTS[taken].owner.store(0, Ordering::Relaxed);
    for s in pinned {
        registry::unpin(s);
    }
    drop(inst);
    let snap = registry::snapshot(0, registry::now_ms());
    assert!(!snap.iter().any(|t| ids.contains(&t.id)));
}

#[test]
fn unnamed_tracks_get_role_names() {
    let mut t = vec![
        TrackView::synthetic("", role::GUITAR, 3, Stats::default()),
        TrackView::synthetic("", role::GUITAR, 3, Stats::default()),
        TrackView::synthetic("Vox", role::VOCAL, 5, Stats::default()),
        TrackView::synthetic("", role::BASS, 3, Stats::default()),
    ];
    registry::name_unnamed(&mut t);
    let names: Vec<&str> = t.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Guitar 1", "Guitar 2", "Vox", "Bass"]);
}

// ---------------------------------------------------------------- analysis

#[test]
fn analyser_measures_level_spectrum_and_stereo() {
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        let n = (sr * 4.0) as usize;
        let a = 0.1f32;
        let s: Vec<f32> = (0..n)
            .map(|i| a * (std::f32::consts::TAU * 1000.0 * i as f32 / sr).sin())
            .collect();
        let mut an = Analyser::new(sr);
        an.feed(&s, &s);
        let st = &an.stats;
        // A 1 kHz sine in both channels reads close to its peak level.
        assert!(
            (st.lufs_s - 20.0 * a.log10()).abs() < 1.0,
            "{sr}: {}",
            st.lufs_s
        );
        assert!((st.peak - 20.0 * a.log10()).abs() < 0.2);
        assert!((st.crest - 3.0).abs() < 0.3, "{}", st.crest);
        assert!(st.width < 0.01 && st.corr > 0.99);
        let (k, lvl) =
            st.spec.iter().enumerate().fold(
                (0, f32::MIN),
                |b, (k, v)| if *v > b.1 { (k, *v) } else { b },
            );
        assert!(
            (band_freq(k) / 1000.0 - 1.0).abs() < 0.15,
            "{sr}: {}",
            band_freq(k)
        );
        assert!((lvl - 20.0 * a.log10()).abs() < 1.5, "{sr}: {lvl}");
        // Out of phase: correlation -1, all side.
        let inv: Vec<f32> = s.iter().map(|x| -x).collect();
        let mut an = Analyser::new(sr);
        an.feed(&s, &inv);
        assert!(an.stats.corr < -0.99 && an.stats.width > 1.9);
    }
    // Silence measures as nothing.
    let mut an = Analyser::new(48000.0);
    an.feed(&vec![0.0; 96000], &vec![0.0; 96000]);
    assert!(an.stats.lufs_long < -100.0 && !an.stats.sound);
    assert!(an.stats.spec.iter().all(|v| v.is_finite()));
}

#[test]
fn demo_signals_measure_like_their_roles() {
    let bass = demo::stats(role::BASS, 1.0);
    let vocal = demo::stats(role::VOCAL, 1.0);
    let lo = |s: &Stats| s.spec_long[analysis::band_of(60.0)];
    let mid = |s: &Stats| s.spec_long[analysis::band_of(1500.0)];
    assert!(lo(&bass) > mid(&bass) + 10.0);
    assert!(mid(&vocal) > lo(&vocal) + 10.0);
    // The demo bass is a little stereo in the low end.
    assert!(bass.low_corr < 0.99);
}

// ---------------------------------------------------------------- the mix

#[test]
fn masking_finds_an_overlap_and_not_separated_tracks() {
    let bass = TrackView::synthetic("Bass", role::BASS, 3, peaked(60.0, -16.0));
    let kick = TrackView::synthetic("Kick", role::KICK, 4, peaked(60.0, -16.0));
    let vocal = TrackView::synthetic("Vox", role::VOCAL, 5, peaked(2000.0, -16.0));
    let m = mix::masking(&[bass.clone(), kick.clone(), vocal.clone()]);
    let bk = m
        .iter()
        .find(|m| m.masker == 0 && m.victim == 1)
        .expect("bass masks kick");
    assert!(bk.freq > 40.0 && bk.freq < 90.0, "{}", bk.freq);
    assert!(bk.lo < 60.0 && bk.hi > 60.0);
    // Kick is the higher priority: the bass covering it matters more than
    // the other way round.
    let kb = m.iter().find(|m| m.masker == 1 && m.victim == 0);
    assert!(kb.is_none_or(|kb| kb.severity < bk.severity));
    // Nothing between the low tracks and the vocal.
    assert!(!m.iter().any(|m| m.masker == 2 || m.victim == 2), "{m:?}");
    // The suggestion: dip the bass around 60 Hz, and Unmask as the
    // dynamic alternative.
    let r = mix::analyse(vec![bass, kick, vocal], 0);
    let s = r
        .suggestions
        .iter()
        .find(|s| s.track == "Bass" && s.action == Action::Eq)
        .expect("an EQ dip on the bass");
    assert!(s.gain_db < -1.0 && s.freq > 40.0 && s.freq < 90.0);
    assert!(s.reason.contains("masks Kick"), "{}", s.reason);
    assert!(r
        .suggestions
        .iter()
        .any(|s| s.track == "Bass" && s.action == Action::Unmask));
}

#[test]
fn a_pad_that_covers_several_tracks_crowds_the_range() {
    let pad = TrackView::synthetic("Pad", role::PAD, 2, peaked(300.0, -14.0));
    let gtr = TrackView::synthetic("Gtr", role::GUITAR, 3, peaked(300.0, -16.0));
    let vox = TrackView::synthetic("Vox", role::VOCAL, 5, peaked(350.0, -16.0));
    let r = mix::analyse(vec![pad, gtr, vox], 0);
    let s = r
        .suggestions
        .iter()
        .find(|s| s.track == "Pad" && s.action == Action::Eq)
        .unwrap();
    assert!(s.reason.contains("crowds"), "{}", s.reason);
    assert!(s.freq > 200.0 && s.freq < 500.0);
}

#[test]
fn balance_targets_depend_on_the_genre() {
    let tracks = |g: f32, b: f32, v: f32| {
        vec![
            TrackView::synthetic("Gtr", role::GUITAR, 3, peaked(400.0, g)),
            TrackView::synthetic("Bass", role::BASS, 3, peaked(80.0, b)),
            TrackView::synthetic("Vox", role::VOCAL, 5, peaked(2500.0, v)),
        ]
    };
    let gain = |r: &mix::Report, name: &str| {
        r.suggestions
            .iter()
            .find(|s| s.track == name && s.action == Action::Gain)
            .map(|s| s.gain_db)
    };
    // Exactly on the Doom targets (guitar 0, bass -2, vocal -3): nothing.
    let r = mix::analyse(tracks(-14.0, -16.0, -17.0), 0);
    assert!(r.balance.iter().all(|b| b.dev.abs() < 0.01));
    assert_eq!(gain(&r, "Vox"), None);
    // A buried vocal is too low for Doom, and even more for Goth rock.
    let doom = mix::analyse(tracks(-14.0, -16.0, -22.0), 0);
    let goth = mix::analyse(tracks(-14.0, -16.0, -22.0), 3);
    let d = gain(&doom, "Vox").expect("raise the vocal");
    let g = gain(&goth, "Vox").expect("raise the vocal");
    assert!(d > 0.0 && g > d, "{d} {g}");
    let s = doom.suggestions.iter().find(|s| s.track == "Vox").unwrap();
    assert!(s.reason.contains("below its target"), "{}", s.reason);
    // Dark ambient wants the guitar further back than Doom does.
    let amb = mix::analyse(tracks(-14.0, -16.0, -17.0), 2);
    let row = |r: &mix::Report, i: usize| r.balance.iter().find(|b| b.track == i).unwrap().dev;
    assert!(row(&amb, 0) > row(&r, 0));
    // Every genre has its targets (0.6 added Lofi noir, Retro dark and
    // Pagan/Martial), and the names fit under the Genre knob.
    assert_eq!(GENRES.len(), mix::TARGETS.len());
    assert!(GENRES.iter().skip(7).all(|g| g.len() <= 13), "{GENRES:?}");
    let t = |g: &str, r: usize| mix::TARGETS[GENRES.iter().position(|x| *x == g).unwrap()][r];
    // Lofi noir: keys over guitar; Retro dark: kick louder than in Lofi
    // noir; Pagan/Martial: percussion near the top.
    assert!(t("Lofi noir", role::SYNTH) > t("Lofi noir", role::GUITAR));
    assert!(t("Retro dark", role::KICK) > t("Lofi noir", role::KICK));
    assert!(t("Pagan/Martial", role::PERC) > t("Doom/Sludge", role::PERC) + 5.0);
}

#[test]
fn headroom_rumble_and_low_end_checks() {
    let mut hot = peaked(80.0, -10.0);
    hot.peak = -0.2;
    hot.low_corr = 0.3;
    hot.low_side = -3.0;
    let mut vox = peaked(1500.0, -18.0);
    // Rumble at 40 Hz.
    for (k, v) in vox.spec_long.iter_mut().enumerate() {
        if band_freq(k) < 60.0 {
            *v = -24.0;
        }
    }
    let r = mix::analyse(
        vec![
            TrackView::synthetic("Bass", role::BASS, 3, hot),
            TrackView::synthetic("Vox", role::VOCAL, 5, vox),
        ],
        6,
    );
    let find = |t: &str, a: Action| r.suggestions.iter().find(|s| s.track == t && s.action == a);
    let g = find("Bass", Action::Gain).expect("headroom");
    assert!(g.gain_db <= -5.0, "{}", g.gain_db);
    let m = find("Bass", Action::MonoBass).expect("mono the low end");
    assert_eq!(m.freq, 120.0);
    let h = find("Vox", Action::HighPass).expect("high-pass the vocal");
    assert_eq!(h.freq, 80.0);
    assert!(r.suggestions.len() <= 12);
    for s in &r.suggestions {
        assert!(s.score.is_finite() && s.freq.is_finite() && s.gain_db.is_finite());
    }
}

// ---------------------------------------------------------------- applying

#[test]
fn applying_suggestions_and_undo() {
    let shared = niruaudio::plugin::new_shared::<NiruMix>();
    let before = shared.snapshot();
    let mut s = Suggestion::new("Bass", Action::Eq, 60.0, -3.0, 1.4);
    let ch = apply::apply(&shared, &s).unwrap();
    assert_eq!(shared.get(EQ1_FREQ), 60.0);
    assert_eq!(shared.get(EQ1_GAIN), -3.0);
    assert!((shared.get(EQ1_Q) - 1.4).abs() < 1e-6);
    assert!(ch
        .iter()
        .all(|c| [EQ1_FREQ, EQ1_GAIN, EQ1_Q].contains(&c.param)));
    // A second dip near the first goes into the same band.
    s.freq = 65.0;
    s.gain_db = -1.5;
    let ch2 = apply::apply(&shared, &s).unwrap();
    assert_eq!(shared.get(EQ1_GAIN), -4.5);
    assert_eq!(shared.get(EQ2_GAIN), 0.0);
    // A dip in the mids takes the mid band.
    let mid = Suggestion::new("Bass", Action::Eq, 2500.0, -2.0, 1.0);
    let ch3 = apply::apply(&shared, &mid).unwrap();
    assert_eq!(shared.get(EQ3_GAIN), -2.0);
    let gain = Suggestion::new("Bass", Action::Gain, 0.0, 2.5, 1.0);
    let ch4 = apply::apply(&shared, &gain).unwrap();
    assert_eq!(shared.get(TRIM), 2.5);
    let un = Suggestion::new("Bass", Action::Unmask, 60.0, 6.0, 1.4);
    let ch5 = apply::apply(&shared, &un).unwrap();
    assert_eq!(shared.get(UNMASK), 6.0);
    assert_eq!(shared.get(UNMASK_FREQ), 60.0);
    let hp = Suggestion::new("Bass", Action::HighPass, 30.0, 0.0, 0.7);
    let ch6 = apply::apply(&shared, &hp).unwrap();
    assert_eq!(shared.get(HPF), 30.0);
    let info = Suggestion::new("Bass", Action::Info, 0.0, 0.0, 1.0);
    assert!(apply::apply(&shared, &info).is_err());
    for c in [ch6, ch5, ch4, ch3, ch2, ch] {
        apply::undo(&shared, &c);
    }
    assert_eq!(shared.snapshot(), before);
    // Every change reached the host's queue.
    let mut edits = Vec::new();
    shared.take_edits(&mut edits, true);
    assert!(edits.len() > 20);
}

#[test]
fn apply_and_undo_from_the_list_only_for_this_track() {
    let _g = lock();
    let shared = niruaudio::plugin::new_shared::<NiruMix>();
    shared.set_string(STR_NAME, "Bass");
    let u = ui::ui_for(&shared);
    let mut u = u.lock().unwrap();
    u.list = vec![
        Suggestion::new("Kick", Action::Gain, 0.0, 3.0, 1.0),
        Suggestion::new("bass", Action::MonoBass, 120.0, 0.0, 1.0),
    ];
    let msg = ui::apply_index(&mut u, &shared, 0);
    assert!(msg.contains("KICK"), "{msg}");
    assert_eq!(shared.get(TRIM), 0.0);
    let msg = ui::apply_index(&mut u, &shared, 1);
    assert!(msg.starts_with("APPLIED"), "{msg}");
    assert_eq!(shared.get(MONO_BASS), 120.0);
    assert_eq!(u.applied.len(), 1);
    ui::undo_last(&mut u, &shared);
    assert_eq!(shared.get(MONO_BASS), 20.0);
    assert!(u.applied.is_empty());
}

// ---------------------------------------------------------------- unmask

#[test]
fn duck_amount_follows_the_key() {
    assert_eq!(dsp::duck_amount(-120.0, -20.0), 0.0);
    assert_eq!(dsp::duck_amount(-50.0, -20.0), 0.0);
    assert_eq!(dsp::duck_amount(-20.0, -20.0), 1.0);
    let half = dsp::duck_amount(-35.0, -20.0);
    assert!(half > 0.3 && half < 0.7);
}

fn band_noise(sr: f32, f: f32, n: usize, seed: u32) -> Vec<f32> {
    let mut nz = niruaudio::dsp::Noise::new(seed);
    let mut bp = analysis::Bq::bandpass(sr, f, 1.0);
    (0..n).map(|_| 0.5 * bp.tick(nz.next())).collect()
}

#[test]
fn unmask_ducks_only_while_the_higher_priority_track_plays() {
    let _g = lock();
    let sr = 48000.0;
    let key_sh = niruaudio::plugin::new_shared::<NiruMix>();
    let me_sh = niruaudio::plugin::new_shared::<NiruMix>();
    let mut key = NiruMix::new(sr, 256, key_sh.clone());
    let mut me = NiruMix::new(sr, 256, me_sh.clone());
    let kv = values_with(&[(PRIORITY, 4.0), (ROLE, role::VOCAL as f32)]);
    let mv = values_with(&[
        (PRIORITY, 1.0),
        (UNMASK, 6.0),
        (UNMASK_FREQ, 500.0),
        (UNMASK_Q, 1.0),
    ]);
    let block = 256;
    let total = (sr * 1.0) as usize;
    let my_sig = band_noise(sr, 500.0, total, 3);
    let key_sig = band_noise(sr, 500.0, total, 9);
    let run = |key: &mut NiruMix, me: &mut NiruMix, kv: &[f32], key_on: bool| -> (f32, f32) {
        let mut max_duck = 0.0f32;
        let mut e = 0.0f64;
        for (b, chunk) in my_sig.chunks(block).enumerate() {
            let src = &key_sig[b * block..b * block + chunk.len()];
            let (mut kl, mut kr): (Vec<f32>, Vec<f32>) = if key_on {
                (src.to_vec(), src.to_vec())
            } else {
                (vec![0.0; chunk.len()], vec![0.0; chunk.len()])
            };
            key.process(kv, &ctx(&key_sh), &mut kl, &mut kr);
            let (mut l, mut r) = (chunk.to_vec(), chunk.to_vec());
            me.process(&mv, &ctx(&me_sh), &mut l, &mut r);
            max_duck = max_duck.max(me.chain().duck_db);
            if b * block > total / 2 {
                e += l.iter().map(|x| (x * x) as f64).sum::<f64>();
            }
        }
        (max_duck, e as f32)
    };
    let (quiet_duck, e_free) = run(&mut key, &mut me, &kv, false);
    assert!(quiet_duck < 0.05, "ducked without a key: {quiet_duck}");
    let (duck, e_ducked) = run(&mut key, &mut me, &kv, true);
    assert!(duck > 4.0, "duck {duck}");
    assert!(e_ducked < e_free * 0.7, "{e_ducked} {e_free}");
    // The key stops: the dip goes away.
    let (_, e_after) = run(&mut key, &mut me, &kv, false);
    assert!(me.chain().duck_db < 0.1, "{}", me.chain().duck_db);
    assert!((e_after / e_free - 1.0).abs() < 0.1);
    // A key with a lower priority never ducks.
    let low = values_with(&[(PRIORITY, 0.0)]);
    let (low_duck, _) = run(&mut key, &mut me, &low, true);
    assert!(low_duck < 0.05, "{low_duck}");
    // The slot shows whom it ducked for.
    let (_, _) = run(&mut key, &mut me, &kv, true);
    let ks = key.registration().unwrap().slot as u32;
    let snap = registry::snapshot(Arc::as_ptr(&me_sh) as usize, registry::now_ms());
    let mine = snap.iter().find(|t| t.mine).unwrap();
    assert_eq!(mine.duck_key, ks);
}

fn offline_ctx(shared: &Shared) -> Context<'_> {
    let mut c = ctx(shared);
    c.transport.offline = true;
    c
}

/// One offline bounce of a ducked track against a vocal key, fresh
/// instances: the ducked track's output. `key_first`: the order the two
/// run in every block; `nap`: a wall-clock pause in the middle (longer
/// than `KEY_MS`); `live`: a loud live instance plays meanwhile.
fn bounce(key_first: bool, nap: bool, live: bool, block: usize) -> (Vec<f32>, f32) {
    let sr = 48000.0;
    let key_sh = niruaudio::plugin::new_shared::<NiruMix>();
    let me_sh = niruaudio::plugin::new_shared::<NiruMix>();
    let live_sh = niruaudio::plugin::new_shared::<NiruMix>();
    let mut key = NiruMix::new(sr, 4096, key_sh.clone());
    let mut me = NiruMix::new(sr, 4096, me_sh.clone());
    let mut other = NiruMix::new(sr, 4096, live_sh.clone());
    let kv = values_with(&[(PRIORITY, 3.0), (ROLE, role::VOCAL as f32)]);
    let lv = values_with(&[(PRIORITY, 4.0), (ROLE, role::VOCAL as f32)]);
    let mv = values_with(&[
        (PRIORITY, 1.0),
        (UNMASK, 6.0),
        (UNMASK_FREQ, 500.0),
        (UNMASK_Q, 1.0),
    ]);
    let total = 24_000;
    let my_sig = band_noise(sr, 500.0, total, 3);
    // The vocal comes in after a quarter of a second.
    let key_sig: Vec<f32> = band_noise(sr, 500.0, total, 9)
        .into_iter()
        .enumerate()
        .map(|(i, x)| if i < 12_000 { 0.0 } else { x })
        .collect();
    let loud = band_noise(sr, 500.0, block, 21);
    let mut out = Vec::new();
    let mut duck = 0.0f32;
    for (b, chunk) in my_sig.chunks(block).enumerate() {
        let src = &key_sig[b * block..b * block + chunk.len()];
        let (mut kl, mut kr) = (src.to_vec(), src.to_vec());
        let (mut l, mut r) = (chunk.to_vec(), chunk.to_vec());
        if live {
            let (mut a, mut c) = (loud[..chunk.len()].to_vec(), loud[..chunk.len()].to_vec());
            other.process(&lv, &ctx(&live_sh), &mut a, &mut c);
        }
        if key_first {
            key.process(&kv, &offline_ctx(&key_sh), &mut kl, &mut kr);
            me.process(&mv, &offline_ctx(&me_sh), &mut l, &mut r);
        } else {
            me.process(&mv, &offline_ctx(&me_sh), &mut l, &mut r);
            key.process(&kv, &offline_ctx(&key_sh), &mut kl, &mut kr);
        }
        if nap && b == total / block / 2 {
            std::thread::sleep(std::time::Duration::from_millis(registry::KEY_MS + 100));
        }
        duck = duck.max(me.chain().duck_db);
        out.extend_from_slice(&l);
        out.extend_from_slice(&r);
    }
    (out, duck)
}

// 1.9.0 determinism
#[test]
fn offline_unmask_is_the_same_bit_for_bit_whatever_the_order_clock_or_live_tracks() {
    let _g = lock();
    for block in [256, 333] {
        let (a, duck) = bounce(true, false, false, block);
        assert!(duck > 3.0, "the key ducks offline too: {duck}");
        let (b, _) = bounce(false, false, false, block);
        assert!(a == b, "the order the tracks run in changed the bounce");
        let (c, _) = bounce(true, true, false, block);
        assert!(a == c, "a slow moment (wall clock) changed the bounce");
        let (d, _) = bounce(false, false, true, block);
        assert!(a == d, "a live instance keyed the bounce");
    }
}

#[test]
fn live_tracks_never_key_from_an_offline_render() {
    let _g = lock();
    let sr = 48000.0;
    let key_sh = niruaudio::plugin::new_shared::<NiruMix>();
    let me_sh = niruaudio::plugin::new_shared::<NiruMix>();
    let mut key = NiruMix::new(sr, 256, key_sh.clone());
    let mut me = NiruMix::new(sr, 256, me_sh.clone());
    let kv = values_with(&[(PRIORITY, 4.0), (ROLE, role::VOCAL as f32)]);
    let mv = values_with(&[(PRIORITY, 1.0), (UNMASK, 6.0), (UNMASK_FREQ, 500.0)]);
    let sig = band_noise(sr, 500.0, 24_000, 5);
    let mut duck = 0.0f32;
    for chunk in sig.chunks(256) {
        let (mut kl, mut kr) = (chunk.to_vec(), chunk.to_vec());
        key.process(&kv, &offline_ctx(&key_sh), &mut kl, &mut kr);
        let (mut l, mut r) = (chunk.to_vec(), chunk.to_vec());
        me.process(&mv, &ctx(&me_sh), &mut l, &mut r);
        duck = duck.max(me.chain().duck_db);
    }
    assert!(duck < 0.05, "a live track ducked for a bounce: {duck}");
}

// ---------------------------------------------------------------- the sound

#[test]
fn silence_in_silence_out_and_neutral_by_default() {
    let sr = 48000.0;
    let shared = niruaudio::plugin::new_shared::<NiruMix>();
    let mut p = NiruMix::unregistered(sr);
    let v = defaults();
    let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
    p.process(&v, &ctx(&shared), &mut l, &mut r);
    assert!(l.iter().chain(r.iter()).all(|x| *x == 0.0));
    // Default settings change nothing.
    let x = band_noise(sr, 1000.0, 4800, 1);
    let (mut l, mut r) = (x.clone(), x.clone());
    p.process(&v, &ctx(&shared), &mut l, &mut r);
    let err = l
        .iter()
        .zip(&x)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(err < 1e-5, "{err}");
}

#[test]
fn fixes_do_what_they_claim() {
    let sr = 48000.0;
    let shared = niruaudio::plugin::new_shared::<NiruMix>();
    let tone = |f: f32| -> Vec<f32> {
        (0..48000)
            .map(|i| 0.25 * (std::f32::consts::TAU * f * i as f32 / sr).sin())
            .collect()
    };
    let level = |v: &[f32], f: f32, stereo: bool| -> (f32, f32) {
        let mut p = NiruMix::unregistered(sr);
        let x = tone(f);
        let (mut l, mut r) = if stereo {
            (x.clone(), x.iter().map(|s| -s).collect())
        } else {
            (x.clone(), x.clone())
        };
        p.process(v, &ctx(&shared), &mut l, &mut r);
        let rms = |y: &[f32]| (y[24000..].iter().map(|s| s * s).sum::<f32>() / 24000.0).sqrt();
        let db = |y: &[f32]| 20.0 * (rms(y) / (0.25 / 2f32.sqrt())).log10();
        (db(&l), db(&r))
    };
    // Trim.
    let (l, _) = level(&values_with(&[(TRIM, -6.0)]), 1000.0, false);
    assert!((l + 6.0).abs() < 0.1, "{l}");
    // A bell dips its frequency and leaves the others.
    let v = values_with(&[(EQ2_FREQ, 300.0), (EQ2_GAIN, -6.0), (EQ2_Q, 2.0)]);
    assert!((level(&v, 300.0, false).0 + 6.0).abs() < 0.3);
    assert!(level(&v, 3000.0, false).0.abs() < 0.3);
    // High-pass.
    let v = values_with(&[(HPF, 100.0)]);
    assert!(level(&v, 30.0, false).0 < -30.0);
    assert!(level(&v, 1000.0, false).0.abs() < 0.2);
    // Mono bass removes side content below its frequency only.
    let v = values_with(&[(MONO_BASS, 150.0)]);
    assert!(level(&v, 40.0, true).0 < -20.0);
    assert!(level(&v, 2000.0, true).0.abs() < 0.3);
    // Width 0 makes anything mono; "Fixes" off undoes everything.
    assert!(level(&values_with(&[(WIDTH, 0.0)]), 1000.0, true).0 < -60.0);
    let off = values_with(&[(TRIM, -12.0), (WIDTH, 0.0), (HPF, 500.0), (FIXES, 0.0)]);
    assert!(level(&off, 100.0, true).0.abs() < 0.1);
    // Shelves.
    let v = values_with(&[(EQ1_FREQ, 200.0), (EQ1_GAIN, 6.0), (EQ1_SHELF, 1.0)]);
    assert!((level(&v, 40.0, false).0 - 6.0).abs() < 0.5);
    let v = values_with(&[(EQ4_FREQ, 5000.0), (EQ4_GAIN, -6.0), (EQ4_SHELF, 1.0)]);
    assert!((level(&v, 15000.0, false).0 + 6.0).abs() < 0.5);
}

#[test]
fn stable_and_finite_at_every_rate_with_extreme_settings() {
    let shared = niruaudio::plugin::new_shared::<NiruMix>();
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        for (k, v) in [
            values_with(&[
                (TRIM, 24.0),
                (HPF, 1000.0),
                (EQ1_GAIN, 15.0),
                (EQ1_Q, 8.0),
                (EQ1_FREQ, 20.0),
                (EQ2_GAIN, -15.0),
                (EQ2_Q, 0.3),
                (EQ3_GAIN, 15.0),
                (EQ3_FREQ, 20000.0),
                (EQ4_GAIN, 15.0),
                (EQ4_SHELF, 1.0),
                (WIDTH, 200.0),
                (MONO_BASS, 400.0),
                (UNMASK, 12.0),
                (UNMASK_Q, 4.0),
            ]),
            values_with(&[
                (TRIM, -24.0),
                (WIDTH, 0.0),
                (EQ1_SHELF, 1.0),
                (EQ1_GAIN, -15.0),
            ]),
        ]
        .iter()
        .enumerate()
        {
            let mut p = NiruMix::unregistered(sr);
            let mut nz = niruaudio::dsp::Noise::new(5);
            let mut peak = 0.0f32;
            for b in 0..(sr as usize / 64) {
                // Settings jump every few blocks.
                let vv: Vec<f32> = if b % 50 < 25 { v.clone() } else { defaults() };
                let mut l: Vec<f32> = (0..64).map(|_| 0.5 * nz.next()).collect();
                let mut r: Vec<f32> = (0..64).map(|_| 0.5 * nz.next()).collect();
                p.process(&vv, &ctx(&shared), &mut l, &mut r);
                for x in l.iter().chain(r.iter()) {
                    assert!(x.is_finite(), "{sr} {k}");
                    peak = peak.max(x.abs());
                }
            }
            assert!(peak < 400.0, "{sr} {k}: {peak}");
            assert!(p.chain().fast_db.iter().all(|x| x.is_finite()));
        }
    }
}

// ---------------------------------------------------------------- the AI

fn cfg(provider: Provider) -> Config {
    let base = std::path::Path::new("/nonexistent");
    let text = match provider {
        Provider::Anthropic => "provider = \"anthropic\"\napi_key = \"sk-test-SECRET\"\n",
        Provider::OpenAi => "provider = \"openai\"\nmodel = \"gpt-test\"\napi_key = \"sk-test-SECRET\"\n",
        Provider::DeepSeek => "provider = \"deepseek\"\napi_key = \"sk-test-SECRET\"\n",
        Provider::Compatible => {
            "provider = \"openai-compatible\"\nmodel = \"local\"\nbase_url = \"http://127.0.0.1:8080/v1/\"\n"
        }
        Provider::Google | Provider::Mistral => unreachable!(),
    };
    ai::parse_config(text, base).unwrap()
}

#[test]
fn ai_config_reading() {
    let base = std::path::Path::new("/nonexistent");
    assert!(ai::parse_config("", base).is_err());
    assert!(ai::parse_config("provider = \"anthropic\"\n", base).is_err());
    assert!(ai::parse_config("provider = \"skynet\"\napi_key = \"x\"\n", base).is_err());
    let c = cfg(Provider::Anthropic);
    assert_eq!(c.model, "claude-sonnet-5-5");
    assert_eq!(c.base_url, "https://api.anthropic.com");
    assert_eq!(cfg(Provider::DeepSeek).model, "deepseek-chat");
    assert_eq!(cfg(Provider::Compatible).api_key, "");
    // A key from a file.
    let dir = std::env::temp_dir().join(format!("nirumix-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("k"), "sk-from-file\n").unwrap();
    let c = ai::parse_config("provider = \"openai\"\napi_key_file = \"k\"\n", &dir).unwrap();
    assert_eq!(c.api_key, "sk-from-file");
    std::fs::remove_dir_all(&dir).unwrap();
    // The example has no key in it.
    assert!(ai::parse_config(ai::EXAMPLE, base).is_err());
    assert!(!ai::EXAMPLE.contains("sk-"));
}

#[test]
fn ai_requests_and_curl_configs_for_each_provider() {
    let prompt = "Mix with \"quotes\", a back\\slash,\nnew lines and ünïcode.";
    for (p, url, auth) in [
        (
            Provider::Anthropic,
            "https://api.anthropic.com/v1/messages",
            "x-api-key: sk-test-SECRET",
        ),
        (
            Provider::OpenAi,
            "https://api.openai.com/v1/chat/completions",
            "authorization: Bearer sk-test-SECRET",
        ),
        (
            Provider::DeepSeek,
            "https://api.deepseek.com/chat/completions",
            "authorization: Bearer sk-test-SECRET",
        ),
        (
            Provider::Compatible,
            "http://127.0.0.1:8080/v1/chat/completions",
            "",
        ),
    ] {
        let c = cfg(p);
        let req = ai::build_request(&c, prompt);
        assert_eq!(req.url, url);
        let body = json::parse(&req.body).expect("valid JSON");
        assert_eq!(
            body.get("model").and_then(|v| v.as_str()),
            Some(c.model.as_str())
        );
        let msg = body.get("messages").and_then(|m| m.at(0)).unwrap();
        assert_eq!(msg.get("role").and_then(|v| v.as_str()), Some("user"));
        assert_eq!(msg.get("content").and_then(|v| v.as_str()), Some(prompt));
        let limit = match p {
            Provider::OpenAi => "max_completion_tokens",
            _ => "max_tokens",
        };
        assert_eq!(body.get(limit).and_then(|v| v.as_f64()), Some(4000.0));
        // The key is only in the headers, never in the body.
        assert!(!req.body.contains("SECRET"));
        if p == Provider::Anthropic {
            assert!(req
                .headers
                .contains(&("anthropic-version".into(), "2023-06-01".into())));
            assert!(req
                .headers
                .contains(&("content-type".into(), "application/json".into())));
        }
        let conf = ai::curl_config(&req, std::path::Path::new("/run/user/1/b.json"));
        assert!(conf.contains(&format!("url = \"{url}\"")), "{conf}");
        assert!(conf.contains("data-binary = \"@/run/user/1/b.json\""));
        assert!(conf.contains("request = \"POST\""));
        if auth.is_empty() {
            assert!(!conf.contains("authorization"));
        } else {
            assert!(conf.contains(&format!("header = \"{auth}\"")), "{conf}");
        }
        // Every line is a curl option; nothing secret is on the command line.
        assert!(ai::CURL_ARGS.iter().all(|a| !a.contains("SECRET")));
        assert_eq!(ai::CURL_ARGS, ["--config", "-"]);
    }
    // Quotes in a URL are escaped for curl.
    let mut c = cfg(Provider::Compatible);
    c.base_url = "http://h/\"x".into();
    let conf = ai::curl_config(&ai::build_request(&c, "p"), std::path::Path::new("/b"));
    assert!(
        conf.contains("url = \"http://h/\\\"x/chat/completions\""),
        "{conf}"
    );
}

#[test]
fn the_request_body_file_is_private_and_removed() {
    use std::os::unix::fs::PermissionsExt;
    let t = ai::TempBody::new("{}").unwrap();
    let path = t.0.clone();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    drop(t);
    assert!(!path.exists());
}

#[test]
fn the_description_has_the_mix_and_no_audio() {
    let mut bass = TrackView::synthetic("Bass DI", role::BASS, 3, peaked(60.0, -16.0));
    bass.fix[registry::fix::FIXES_ON] = 1.0;
    bass.fix[registry::fix::WIDTH] = 100.0;
    bass.fix[registry::fix::TRIM] = -2.0;
    let kick = TrackView::synthetic("Kick", role::KICK, 4, peaked(60.0, -16.0));
    let r = mix::analyse(vec![bass, kick], 0);
    let p = ai::build_prompt(&r, "heavier but \"clearer\" low end");
    assert!(p.contains("\"Bass DI\": bass, priority 3"));
    assert!(p.contains("Genre profile: Doom/Sludge"));
    assert!(p.contains("heavier but 'clearer' low end"));
    assert!(p.contains("masks \"Kick\""));
    assert!(p.contains("trim -2.0 dB"));
    assert!(p.contains("```json"));
    assert!(p.len() < 8000);
    let line = ai::preview_line(&cfg(Provider::Anthropic), &p, 2);
    assert!(line.contains("ANTHROPIC") && line.contains("NO AUDIO"));
}

#[test]
fn ai_answers_valid_partial_and_malformed() {
    let anthropic = r#"{"id":"m","type":"message","content":[{"type":"thinking","thinking":""},{"type":"text","text":"The bass and kick fight at 60 Hz.\n\n```json\n[{\"track\":\"Bass DI\",\"action\":\"eq\",\"band\":2,\"freq\":60,\"gain_db\":-2.5,\"q\":1.4,\"reason\":\"room for the kick\"},{\"track\":\"Lead Vox\",\"action\":\"gain\",\"freq\":null,\"gain_db\":\"+2 dB\",\"q\":1,\"reason\":\"buried\"},{\"track\":\"Pad\",\"action\":\"width\",\"width\":140,\"reason\":\"wider\"},{\"track\":\"X\",\"action\":\"teleport\"}]\n```"}],"stop_reason":"end_turn"}"#;
    let t = ai::extract_text(Provider::Anthropic, 200, anthropic).unwrap();
    let a = ai::parse_advice(&t);
    assert_eq!(a.text, "The bass and kick fight at 60 Hz.");
    assert!(a.complete);
    assert_eq!(a.suggestions.len(), 3, "{:?}", a.suggestions);
    let s = &a.suggestions[0];
    assert_eq!(
        (s.track.as_str(), s.action, s.band, s.freq, s.gain_db),
        ("Bass DI", Action::Eq, Some(2), 60.0, -2.5)
    );
    assert!(s.ai);
    assert_eq!(a.suggestions[1].gain_db, 2.0);
    assert_eq!(a.suggestions[2].action, Action::Width);
    assert_eq!(a.suggestions[2].gain_db, 140.0);
    // An AI suggestion applies like a built-in one (band 2 as asked).
    let shared = niruaudio::plugin::new_shared::<NiruMix>();
    apply::apply(&shared, s).unwrap();
    assert_eq!(shared.get(EQ2_FREQ), 60.0);
    assert_eq!(shared.get(EQ2_GAIN), -2.5);
    // OpenAI shape, bare list, cut off in the middle.
    let openai = r#"{"choices":[{"index":0,"message":{"role":"assistant","content":"Advice.\n[{\"track\":\"Kick\",\"action\":\"highpass\",\"freq\":30,\"reason\":\"sub\"},{\"track\":\"Bass\",\"act"}}],"finish_reason":"length"}"#;
    let t = ai::extract_text(Provider::OpenAi, 200, openai).unwrap();
    let a = ai::parse_advice(&t);
    assert_eq!(a.text, "Advice.");
    assert!(!a.complete);
    assert_eq!(a.suggestions.len(), 1);
    assert_eq!(a.suggestions[0].action, Action::HighPass);
    // No list at all, or a broken one: the text stays.
    let a = ai::parse_advice("Just turn the vocal up a bit.");
    assert_eq!(a.text, "Just turn the vocal up a bit.");
    assert!(a.suggestions.is_empty() && !a.complete);
    let a = ai::parse_advice("Hmm.\n```json\n[{\"track\": \"A\", \"freq\": ]\n```");
    assert_eq!(a.text, "Hmm.");
    assert!(a.suggestions.is_empty());
    // Errors from the services.
    let err =
        r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
    let e = ai::extract_text(Provider::Anthropic, 401, err).unwrap_err();
    assert!(e.contains("invalid x-api-key"), "{e}");
    let e = ai::extract_text(
        Provider::OpenAi,
        429,
        r#"{"error":{"message":"Rate limit"}}"#,
    )
    .unwrap_err();
    assert!(e.contains("Rate limit"));
    assert!(ai::extract_text(Provider::OpenAi, 502, "<html>bad gateway</html>").is_err());
    let refusal = r#"{"content":[],"stop_reason":"refusal"}"#;
    assert!(ai::extract_text(Provider::Anthropic, 200, refusal).is_err());
    assert!(ai::extract_text(Provider::DeepSeek, 200, r#"{"choices":[]}"#).is_err());
}

#[test]
fn json_reader() {
    let v = json::parse(r#" {"a": [1, -2.5e1, true, null, "xé\n😀"], "b": {}} tail"#).unwrap();
    let a = v.get("a").unwrap();
    assert_eq!(a.at(1).unwrap().as_f64(), Some(-25.0));
    assert_eq!(a.at(4).unwrap().as_str(), Some("xé\n😀"));
    assert!(json::parse("[1, 2").is_err());
    assert!(json::parse("{\"a\" 1}").is_err());
    let deep = "[".repeat(200);
    assert!(json::parse(&deep).is_err());
    assert_eq!(json::quote("a\"b\\c\n\u{1}"), "\"a\\\"b\\\\c\\n\\u0001\"");
    assert_eq!(json::Value::Str("1.2 kHz".into()).as_f64(), Some(1200.0));
}

// ---------------------------------------------------------------- presets and editor

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User", "{} has a category", p.name);
        assert!(text.starts_with('#'), "{} says what it is for", p.name);
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l == "[params]" {
                in_params = true;
                continue;
            }
            if in_params && !l.is_empty() && !l.starts_with('#') {
                let (k, v) = l.split_once('=').unwrap();
                let i = niruaudio::param::find(&PARAMS, k.trim())
                    .unwrap_or_else(|| panic!("{}: {k}", p.name));
                let v = v.trim().trim_matches('"');
                assert!(PARAMS[i].parse(v).is_some(), "{}: {k} = {v}", p.name);
            }
        }
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    assert_eq!(FACTORY.len(), 16);
    // Presets set roles: all but Init differ in role or priority or fixes.
    let all: Vec<Vec<f32>> = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true).values)
        .collect();
    for i in 0..all.len() {
        for j in i + 1..all.len() {
            assert_ne!(all[i], all[j], "{i} and {j} are the same");
        }
    }
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    assert!(spec.width <= 1120.0 && spec.height <= 640.0);
    let mut used = vec![false; PARAMS.len()];
    let mut rects = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                rects.push(R::new(x - 32.0, y - size * 0.5 - 17.0, 64.0, size + 34.0));
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                rects.push(R::new(rect.x, rect.y - 15.0, rect.w, rect.h + 15.0));
            }
            Widget::Display { rect, .. } => rects.push(*rect),
            _ => {}
        }
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    for (i, a) in rects.iter().enumerate() {
        assert!(a.x >= 0.0 && a.right() <= spec.width && a.bottom() <= spec.height);
        for b in &rects[i + 1..] {
            assert!(!a.intersects(b), "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn display_looks_are_stable_when_idle() {
    let _g = lock();
    let shared = niruaudio::plugin::new_shared::<NiruMix>();
    for id in [ui::MIX, ui::LIST, ui::TRACK, ui::UNMASK_METER] {
        let a = NiruMix::display_look(id, &shared);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(NiruMix::display_look(id, &shared), a, "display {id}");
    }
    let before = NiruMix::display_look(ui::UNMASK_METER, &shared);
    shared.set(UNMASK, 5.0);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_ne!(NiruMix::display_look(ui::UNMASK_METER, &shared), before);
}

#[test]
fn zero_latency_and_no_tail() {
    let p = NiruMix::unregistered(48000.0);
    assert_eq!(p.latency(), 0);
    assert_eq!(p.tail_samples(), 0);
}

/// One instance with every fix working, plus its share of the analysis
/// thread, costs little (run with --release).
#[test]
fn cost_is_low() {
    let sr = 48000.0;
    let shared = niruaudio::plugin::new_shared::<NiruMix>();
    let v = values_with(&[
        (HPF, 60.0),
        (EQ1_GAIN, -3.0),
        (EQ2_GAIN, 2.0),
        (EQ3_GAIN, -2.0),
        (EQ4_GAIN, 1.0),
        (WIDTH, 120.0),
        (MONO_BASS, 120.0),
        (UNMASK, 6.0),
        (TRIM, -2.0),
    ]);
    let mut p = NiruMix::unregistered(sr);
    let x = band_noise(sr, 500.0, 48000, 4);
    // The best of three runs, so other work on the machine does not count.
    let mut dsp = f64::MAX;
    let mut analysis = f64::MAX;
    for _ in 0..3 {
        let start = std::time::Instant::now();
        for _ in 0..10 {
            let (mut l, mut r) = (x.clone(), x.clone());
            for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                p.process(&v, &ctx(&shared), a, b);
            }
        }
        dsp = dsp.min(start.elapsed().as_secs_f64());
        let mut an = Analyser::new(sr);
        let start = std::time::Instant::now();
        for _ in 0..10 {
            an.feed(&x, &x);
        }
        analysis = analysis.min(start.elapsed().as_secs_f64());
    }
    eprintln!(
        "NIRUMIX: audio {:.2} %, analysis {:.2} % of a core",
        dsp * 10.0,
        analysis * 10.0
    );
    if !cfg!(debug_assertions) {
        assert!(
            dsp + analysis < 0.15,
            "{dsp} + {analysis} s for 10 s of audio"
        );
    }
}
