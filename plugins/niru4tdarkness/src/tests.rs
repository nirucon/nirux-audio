//! The instrument as a whole: routing, the pedal, panic, stability,
//! snapshots from program changes, bounce, state.
use crate::engine::{scope, sget, sset, Four};
use crate::loader::Hand;
use crate::params::*;
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::Arc;

pub fn shared() -> Arc<Shared> {
    let mut s = Shared::with_extras(&PARAMS, STR_COUNT, scope::END);
    s.init_data(DATA_LEN);
    Arc::new(s)
}

pub fn four(sr: f32) -> (Four, Arc<Shared>, Arc<Hand>) {
    let s = shared();
    let h = Arc::new(Hand::new());
    (Four::new(sr, s.clone(), h.clone()), s, h)
}

pub fn on(offset: u32, key: u8, vel: f32, ch: u8) -> Note {
    Note {
        offset,
        kind: NoteKind::On { key, velocity: vel },
        channel: ch,
    }
}

pub fn off(offset: u32, key: u8, ch: u8) -> Note {
    Note {
        offset,
        kind: NoteKind::Off { key, velocity: 0.0 },
        channel: ch,
    }
}

pub fn cc(offset: u32, n: u8, v: f32) -> Note {
    Note {
        offset,
        kind: NoteKind::Cc(n, v),
        channel: 0,
    }
}

/// Render `secs` of sound in 256-frame blocks with `notes` at block 0;
/// returns the master and the four track outputs' peaks.
pub fn render(
    f: &mut Four,
    s: &Shared,
    secs: f32,
    notes: &[Note],
    tr: &Transport,
) -> (Vec<f32>, Vec<f32>, [f32; TRACKS]) {
    let sr = f.sample_rate();
    let n = (secs * sr) as usize;
    let mut outl = Vec::with_capacity(n);
    let mut outr = Vec::with_capacity(n);
    let mut peaks = [0.0f32; TRACKS];
    let mut done = 0;
    let mut first = true;
    let mut aux_l = vec![vec![0.0f32; 256]; TRACKS];
    let mut aux_r = vec![vec![0.0f32; 256]; TRACKS];
    while done < n {
        let b = 256.min(n - done);
        let mut l = vec![0.0f32; b];
        let mut r = vec![0.0f32; b];
        let vals = s.snapshot();
        for a in aux_l.iter_mut().chain(aux_r.iter_mut()) {
            a.iter_mut().for_each(|x| *x = 0.0);
        }
        {
            let mut aux: Vec<(&mut [f32], &mut [f32])> = aux_l
                .iter_mut()
                .zip(aux_r.iter_mut())
                .map(|(a, b2)| (&mut a[..b], &mut b2[..b]))
                .collect();
            let ns: &[Note] = if first { notes } else { &[] };
            f.process(&vals, tr, ns, &mut l, &mut r, &mut aux);
        }
        for t in 0..TRACKS {
            for i in 0..b {
                peaks[t] = peaks[t].max(aux_l[t][i].abs()).max(aux_r[t][i].abs());
            }
        }
        first = false;
        outl.extend_from_slice(&l);
        outr.extend_from_slice(&r);
        done += b;
    }
    (outl, outr, peaks)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, v| a.max(v.abs()))
}

fn stopped() -> Transport {
    Transport {
        playing: false,
        tempo: 90.0,
        ..Default::default()
    }
}

#[test]
fn silence_until_a_note_and_then_sound() {
    let (mut f, s, _h) = four(48000.0);
    let (l, _, _) = render(&mut f, &s, 0.5, &[], &stopped());
    assert!(peak(&l) < 1e-6, "silent without notes");
    let (l, r, _) = render(&mut f, &s, 1.0, &[on(0, 57, 0.8, 0)], &stopped());
    assert!(peak(&l) > 1e-3 && peak(&r) > 1e-3);
    assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
}

#[test]
fn armed_tracks_hear_the_keyboard_within_their_ranges() {
    let (mut f, s, _h) = four(48000.0);
    for t in 0..TRACKS {
        s.set(tp(t, T_ARM), if t == 1 || t == 2 { 1.0 } else { 0.0 });
    }
    s.set(tp(2, T_KEY_LO), 60.0);
    let (_, _, p) = render(&mut f, &s, 0.6, &[on(0, 48, 0.9, 0)], &stopped());
    assert!(
        p[0] < 1e-6 && p[3] < 1e-6,
        "unarmed tracks stay silent {p:?}"
    );
    assert!(p[1] > 1e-4, "armed track plays {p:?}");
    assert!(p[2] < 1e-6, "key below the range {p:?}");
}

#[test]
fn one_channel_per_track() {
    let (mut f, s, _h) = four(48000.0);
    s.set(MIDI_MODE, 1.0);
    let (_, _, p) = render(&mut f, &s, 0.6, &[on(0, 50, 0.9, 2)], &stopped());
    assert!(p[2] > 1e-4, "{p:?}");
    assert!(p[0] < 1e-6 && p[1] < 1e-6 && p[3] < 1e-6, "{p:?}");
}

#[test]
fn the_pedal_holds_and_all_notes_off_releases() {
    let (mut f, s, _h) = four(48000.0);
    s.set(tp(0, T_ARM), 1.0);
    s.set(tp(0, T_RELEASE), 50.0);
    let tr = stopped();
    render(&mut f, &s, 0.3, &[cc(0, 64, 1.0), on(0, 55, 0.8, 0)], &tr);
    let (_, _, p) = render(&mut f, &s, 0.5, &[off(0, 55, 0)], &tr);
    assert!(p[0] > 1e-4, "held by the pedal");
    render(&mut f, &s, 0.1, &[cc(0, 64, 0.0)], &tr);
    let (_, _, p) = render(&mut f, &s, 1.5, &[], &tr);
    let (_, _, p2) = render(&mut f, &s, 0.2, &[], &tr);
    assert!(
        p2[0] < p[0] * 0.01 + 1e-6,
        "released after the pedal {p:?} {p2:?}"
    );
}

#[test]
fn stable_at_every_rate() {
    for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
        let (mut f, s, _h) = four(sr);
        for t in 0..TRACKS {
            s.set(tp(t, T_ARM), 1.0);
            s.set(tp(t, T_SOURCE), t as f32 * 2.0);
            s.set(tp(t, T_RESO), 100.0);
            s.set(tp(t, T_CUTOFF), 18000.0);
        }
        s.set(REV_DECAY, 60000.0);
        s.set(DLY_FEEDBACK, 100.0);
        let notes: Vec<Note> = (0..12).map(|i| on(i, 36 + i as u8 * 5, 1.0, 0)).collect();
        let (l, r, _) = render(&mut f, &s, 1.5, &notes, &stopped());
        let c = niruaudio::dsp::db_to_gain(s.get(CEILING));
        assert!(
            l.iter()
                .chain(r.iter())
                .all(|x| x.is_finite() && x.abs() <= c + 1e-5),
            "{sr}"
        );
    }
}

#[test]
fn a_program_change_recalls_a_snapshot() {
    let (mut f, s, _h) = four(48000.0);
    s.set(tp(0, T_DARKNESS), 90.0);
    crate::snap::store(&s, 3);
    s.set(tp(0, T_DARKNESS), 10.0);
    s.set(MORPH_TIME, 0.0);
    let tr = stopped();
    render(&mut f, &s, 0.05, &[], &tr);
    render(
        &mut f,
        &s,
        0.1,
        &[Note {
            offset: 0,
            kind: NoteKind::Program(3),
            channel: 0,
        }],
        &tr,
    );
    render(&mut f, &s, 0.1, &[], &tr);
    assert_eq!(s.get(SNAPSHOT), 3.0);
    assert_eq!(f.effective()[tp(0, T_DARKNESS)], 90.0);
}

#[test]
fn panic_stops_everything() {
    let (mut f, s, _h) = four(48000.0);
    s.set(tp(0, T_ARM), 1.0);
    s.set(tp(0, T_RELEASE), 30000.0);
    let tr = stopped();
    render(&mut f, &s, 0.5, &[on(0, 60, 1.0, 0)], &tr);
    sset(&s, scope::PANIC_REQ, 1.0);
    render(&mut f, &s, 0.05, &[], &tr);
    assert_eq!(sget(&s, scope::PANIC_REQ), 0.0);
    let (_, _, p) = render(&mut f, &s, 0.3, &[], &tr);
    assert!(p[0] < 1e-6, "{p:?}");
}

#[test]
fn bounce_records_the_chosen_tracks_into_one_and_frees_the_others() {
    let (mut f, s, h) = four(48000.0);
    for t in 0..2 {
        s.set(tp(t, T_ARM), 1.0);
    }
    s.set(BOUNCE_LEN, 0.0); // one bar
    s.set(BOUNCE_TO, 3.0);
    s.set(BOUNCE_FROM, 1.0);
    s.set(BOUNCE_FROM + 1, 1.0);
    s.set(BOUNCE_FROM + 2, 0.0);
    s.set(BOUNCE_FROM + 3, 0.0);
    let tr = Transport {
        playing: true,
        tempo: 120.0,
        beats: Some(0.5),
        tsig: Some((4, 4)),
        ..Default::default()
    };
    // The meters give the loader the tempo and the rate.
    render(&mut f, &s, 0.1, &[], &tr);
    sset(&s, scope::BOUNCE_REQ, 1.0);
    crate::bounce::service(&s, &h);
    assert_eq!(sget(&s, scope::BOUNCE_STATE), crate::bounce::ST_PREPARE);
    // A note held through the bar (2 s at 120 BPM), the host moving on.
    let mut pos = 0.5;
    for i in 0..((4.2 * 48000.0) as usize / 256) {
        let t = Transport {
            beats: Some(pos),
            ..tr
        };
        let first = [on(0, 57, 0.9, 0)];
        let notes: &[Note] = if i == 0 { &first } else { &[] };
        render(&mut f, &s, 256.0 / 48000.0, notes, &t);
        pos += 256.0 / 48000.0 * 2.0;
    }
    crate::bounce::service(&s, &h);
    assert_eq!(
        sget(&s, scope::BOUNCE_STATE),
        crate::bounce::ST_DONE,
        "{}",
        s.status.lock().unwrap()
    );
    let text = s.string(STR_BOUNCE + 3);
    let a = crate::bounce::decode(&text).expect("a bounce");
    assert_eq!(a.loop_beats, 4.0);
    assert_eq!(a.start_beat, 4.0, "from the next bar line");
    assert!((a.len() as f32 - 96000.0).abs() < 2.0, "{}", a.len());
    assert!(a.data.l.iter().any(|x| x.abs() > 1e-3), "it holds sound");
    assert_eq!(s.get(tp(3, T_SOURCE)), SRC_TAPE as f32);
    assert_eq!(s.get(tp(0, T_MUTE)), 1.0);
    assert_eq!(s.get(tp(1, T_MUTE)), 1.0);
    assert_eq!(s.get(tp(0, T_ARM)), 0.0);
    // Kept in the state and back after loading it.
    let st = niruaudio::plugin::save_state::<crate::Niru4T>(&s);
    let s2 = shared();
    assert!(niruaudio::plugin::load_state::<crate::Niru4T>(&s2, &st));
    assert_eq!(s2.string(STR_BOUNCE + 3), text);
}

#[test]
fn the_hardware_knobs_are_shown_in_the_editor() {
    use niruaudio::plugin::Plugin;
    let spec = niruaudio::plugin::editor_spec::<crate::Niru4T>();
    let knobs = crate::Niru4T::hw_knobs();
    assert_eq!(knobs.len(), 8);
    // The deck draws its own controls: each K is a control of the deck,
    // where it shows its tag.
    let _ = spec;
    let r = niruaudio::gui::canvas::R::new(0.0, 0.0, 200.0, 400.0);
    let mut on_deck: Vec<usize> = crate::ui_deck::master_controls(r)
        .iter()
        .filter_map(|c| c.param())
        .collect();
    for t in 0..4 {
        on_deck.extend(
            crate::ui_deck::strip_controls(r, t)
                .iter()
                .filter_map(|c| c.param()),
        );
    }
    for k in knobs {
        assert!(on_deck.contains(&k.param), "{} is not on the deck", k.label);
    }
}

/// 1.6.3: an offline render that starts right after the instrument is
/// made (a project just opened, a Tape Loop sample in its state) is the
/// same every time: it waits for the loader instead of playing without
/// the sample for however many blocks the loader took.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let dir = std::env::temp_dir().join(format!("niru4t-offline-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("loop.wav");
    let tone: Vec<f32> = (0..48_000)
        .map(|i| 0.5 * (i as f32 * 0.05).sin() * (i as f32 * 0.0007).cos())
        .collect();
    std::fs::write(&wav, niruaudio::wav::write(48_000, 24, false, &[tone])).unwrap();
    let path = wav.to_string_lossy().into_owned();
    let offline = Transport {
        offline: true,
        playing: false,
        tempo: 90.0,
        ..Default::default()
    };
    let take = |pause_ms: u64| {
        let (mut f, s, h) = four(48000.0);
        let lh = crate::loader::spawn(s.clone(), h.clone()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        // The project's state after the instrument was made.
        s.set(tp(0, T_SOURCE), SRC_TAPE as f32);
        s.set_string(STR_SAMPLE, &path);
        let (l, r, _) = render(&mut f, &s, 0.4, &[on(0, 57, 0.9, 0)], &offline);
        h.stop.store(true, std::sync::atomic::Ordering::Release);
        lh.join().unwrap();
        (l, r)
    };
    let (a, ar) = take(0);
    assert!(peak(&a) > 1e-3, "the loop plays");
    for pause in [0, 3, 50] {
        let (b, br) = take(pause);
        assert!(
            a.iter()
                .chain(&ar)
                .zip(b.iter().chain(&br))
                .all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
