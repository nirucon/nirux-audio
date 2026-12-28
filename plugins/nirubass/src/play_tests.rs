//! The bassist against a fake engine: riffs from doom to post-rock and
//! the string, fret and articulation each note gets.
use super::*;
use crate::perform::{Layout, Tuning};

const RATE: f32 = 48_000.0;
const BLOCK: u32 = 128;

/// A note: beat, length (beats), key, velocity.
type N = (f64, f64, u8, u8);

/// The engine as a test sees it: every event with its time (samples),
/// and the strings' state, checked as the events come.
#[derive(Default)]
struct Fake {
    now: u64,
    events: Vec<(u64, StringEvent)>,
    bends: Vec<(u64, u8, f32)>,
    /// The fret each string sounds at (None: still).
    strings: [Option<u8>; MAX_STRINGS],
    all_off: Vec<(u64, bool)>,
}

impl EventSink for Fake {
    fn event(&mut self, offset: u32, e: StringEvent) {
        assert!(offset < BLOCK, "{offset} {e:?}");
        let at = self.now + offset as u64;
        if let Some(&(last, _)) = self.events.last() {
            assert!(at >= last, "events in order");
        }
        if let Some(s) = e.string() {
            assert!((s as usize) < MAX_STRINGS);
        }
        match e {
            StringEvent::Pluck {
                string,
                semitone,
                velocity,
                position,
                palm_mute,
                ..
            } => {
                assert!(semitone <= FRETS);
                assert!((0.0..=1.0).contains(&velocity));
                assert!((0.02..=0.5).contains(&position));
                assert!((0.0..=1.0).contains(&palm_mute));
                self.strings[string as usize] = Some(semitone);
            }
            StringEvent::Legato {
                string,
                to_semitone,
                ..
            } => {
                assert!(
                    self.strings[string as usize].is_some(),
                    "legato on a still string: {e:?}"
                );
                self.strings[string as usize] = Some(to_semitone);
            }
            StringEvent::Dead { string, .. } | StringEvent::Harmonic { string, .. } => {
                self.strings[string as usize] = Some(0);
            }
            StringEvent::Release { string }
            | StringEvent::Mute { string, .. }
            | StringEvent::SlideOut { string, .. } => {
                self.strings[string as usize] = None;
            }
            StringEvent::Noise { .. } => {}
        }
        self.events.push((at, e));
    }
    fn bend(&mut self, offset: u32, string: u8, semitones: f32) {
        self.bends
            .push((self.now + offset as u64, string, semitones));
    }
    fn all_off(&mut self, offset: u32, hard: bool) {
        self.all_off.push((self.now + offset as u64, hard));
    }
}

impl Fake {
    /// What was played: (string, fret, how), in order.
    fn plays(&self) -> Vec<(u8, u8, &'static str)> {
        self.events
            .iter()
            .filter_map(|(_, e)| match *e {
                StringEvent::Pluck {
                    string,
                    semitone,
                    palm_mute,
                    ..
                } => Some((
                    string,
                    semitone,
                    if palm_mute >= 0.5 { "pm" } else { "pluck" },
                )),
                StringEvent::Legato {
                    string,
                    to_semitone,
                    kind,
                } => Some((
                    string,
                    to_semitone,
                    match kind {
                        LegatoKind::Hammer => "hammer",
                        LegatoKind::Pull => "pull",
                        LegatoKind::Slide { .. } => "slide",
                    },
                )),
                StringEvent::Dead { string, .. } => Some((string, 0, "dead")),
                StringEvent::Harmonic { string, node, .. } => Some((string, node, "harmonic")),
                _ => None,
            })
            .collect()
    }

    fn count(&self, f: impl Fn(&StringEvent) -> bool) -> usize {
        self.events.iter().filter(|(_, e)| f(e)).count()
    }

    fn plucks(&self) -> Vec<(u64, u8, u8, f32, f32)> {
        self.events
            .iter()
            .filter_map(|&(t, e)| match e {
                StringEvent::Pluck {
                    string,
                    semitone,
                    velocity,
                    position,
                    ..
                } => Some((t, string, semitone, velocity, position)),
                _ => None,
            })
            .collect()
    }
}

fn cfg(tuning: Tuning, strings: usize, style: Style) -> PlayConfig {
    PlayConfig {
        layout: Layout::new(tuning, strings),
        sample_rate: RATE,
        style,
        ..PlayConfig::default()
    }
}

/// MIDI for `notes` at `bpm`: (sample, message), note-offs first at the
/// same time.
fn midi(bpm: f64, notes: &[N]) -> Vec<(u64, [u8; 3])> {
    let spb = 60.0 / bpm * RATE as f64;
    let mut v = Vec::new();
    for &(b, l, k, vel) in notes {
        v.push(((b * spb).round() as u64, [0x90, k, vel]));
        v.push((((b + l) * spb).round() as u64, [0x80, k, 0]));
    }
    v.sort_by_key(|m| (m.0, m.1[0] == 0x90));
    v
}

/// Play `msgs` through a bassist in blocks; `ccs` and the messages
/// are fed in the order given at each time (the bassist orders them).
fn run_with(c: &PlayConfig, r: &Rules, msgs: &[(u64, [u8; 3])]) -> Fake {
    let mut b = Bassist::new(RATE);
    b.configure(c);
    b.set_rules(r);
    let mut fake = Fake::default();
    let end = msgs.iter().map(|m| m.0).max().unwrap_or(0) + RATE as u64;
    let mut i = 0;
    let mut t = 0u64;
    while t < end {
        while i < msgs.len() && msgs[i].0 < t + BLOCK as u64 {
            let n = Note::from_midi((msgs[i].0 - t) as u32, msgs[i].1).unwrap();
            b.midi(&n, &mut fake);
            i += 1;
        }
        b.advance(BLOCK, &mut fake);
        t += BLOCK as u64;
        fake.now = t;
    }
    fake
}

fn run(c: &PlayConfig, bpm: f64, notes: &[N]) -> Fake {
    run_with(c, &Rules::default(), &midi(bpm, notes))
}

/// The same notes through `tab`.
fn tabbed(c: &PlayConfig, bpm: f64, notes: &[N]) -> Vec<Option<TabNote>> {
    let spb = 60.0 / bpm;
    let ins: Vec<TabIn> = notes
        .iter()
        .map(|&(b, l, key, vel)| TabIn {
            start: b * spb,
            end: (b + l) * spb,
            key,
            vel,
        })
        .collect();
    tab(&ins, &[], c, &Rules::default())
}

fn sf(t: &[Option<TabNote>]) -> Vec<(u8, u8)> {
    t.iter().flatten().map(|n| (n.string, n.fret)).collect()
}

// MIDI keys.
const FS0: u8 = 18;
const G0: u8 = 19;
const A0: u8 = 21;
const B0: u8 = 23;
const C1: u8 = 24;
const D1: u8 = 26;
const E1: u8 = 28;
const G1: u8 = 31;
const A1: u8 = 33;
const B1: u8 = 35;
const D2: u8 = 38;
const E2: u8 = 40;

#[test]
fn doom_whole_notes_in_f_sharp_ring_on_the_low_string() {
    // Funeral doom at 50 BPM: F#0, A0, G0, F#0, one bar each.
    let c = cfg(Tuning::FSharp, 4, Style::Finger);
    let notes = [
        (0.0, 4.0, FS0, 110),
        (4.0, 4.0, A0, 105),
        (8.0, 4.0, G0, 110),
        (12.0, 4.0, FS0, 120),
    ];
    let f = run(&c, 50.0, &notes);
    assert_eq!(
        f.plays(),
        vec![
            (0, 0, "pluck"),
            (0, 3, "pluck"),
            (0, 1, "pluck"),
            (0, 0, "pluck")
        ]
    );
    assert_eq!(
        f.count(|e| matches!(e, StringEvent::Release { .. })),
        4,
        "each note ends where it is let go"
    );
    // Written times, nothing humanized by default.
    let p = f.plucks();
    let bar = (60.0 / 50.0 * 4.0 * RATE as f64) as u64;
    for (i, n) in p.iter().enumerate() {
        assert!(n.0.abs_diff(bar * i as u64) <= 1, "{i}: {}", n.0);
    }
    assert_eq!(
        sf(&tabbed(&c, 50.0, &notes)),
        vec![(0, 0), (0, 3), (0, 1), (0, 0)]
    );
}

#[test]
fn sludge_eighths_with_palm_mute_from_cc_21_stay_on_the_b_string() {
    let c = cfg(Tuning::B, 4, Style::Pick);
    // CC 21 at 100 (palm mute), then B0 B0 B0 D1 C1 B0 B0 B0 eighths.
    let keys = [B0, B0, B0, D1, C1, B0, B0, B0];
    let notes: Vec<N> = keys
        .iter()
        .enumerate()
        .map(|(i, &k)| (i as f64 * 0.5, 0.45, k, 100))
        .collect();
    let mut m = vec![(0u64, [0xb0, CC_PALM, 100])];
    m.extend(midi(70.0, &notes));
    let f = run_with(&c, &Rules::default(), &m);
    let plays = f.plays();
    assert_eq!(
        plays.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(),
        vec![
            (0, 0),
            (0, 0),
            (0, 0),
            (0, 3),
            (0, 1),
            (0, 0),
            (0, 0),
            (0, 0)
        ]
    );
    assert!(plays.iter().all(|p| p.2 == "pm"), "{plays:?}");
    // Down and up strokes: never two identical attacks in a row.
    let p = f.plucks();
    for w in p.windows(2) {
        assert!(
            (w[0].3 - w[1].3).abs() > 1e-4 || (w[0].4 - w[1].4).abs() > 1e-4,
            "{w:?}"
        );
    }
}

#[test]
fn a_fast_pick_line_uses_open_strings_and_first_position() {
    // Sixteenths at 180 BPM in E standard: E1 G1 A1 B1 D2 B1 A1 G1.
    let c = cfg(Tuning::E, 4, Style::Pick);
    let keys = [E1, G1, A1, B1, D2, B1, A1, G1];
    let notes: Vec<N> = keys
        .iter()
        .enumerate()
        .map(|(i, &k)| (i as f64 * 0.25, 0.2, k, 96))
        .collect();
    let f = run(&c, 180.0, &notes);
    let want = vec![
        (0, 0),
        (0, 3),
        (1, 0),
        (1, 2),
        (2, 0),
        (1, 2),
        (1, 0),
        (0, 3),
    ];
    assert_eq!(
        f.plays().iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(),
        want
    );
    assert!(
        f.plays().iter().all(|p| p.2 == "pluck"),
        "no legato without overlap"
    );
    assert!(f.events.iter().all(|(_, e)| !matches!(
        e,
        StringEvent::Pluck {
            style: Style::Finger,
            ..
        }
    )));
    assert_eq!(sf(&tabbed(&c, 180.0, &notes)), want);
}

#[test]
fn a_melodic_post_rock_line_stays_in_one_position() {
    // Up the neck in E standard: C#3 B2 A2 F#2 E2 F#2 A2 B2 (eighths).
    let c = cfg(Tuning::E, 4, Style::Finger);
    let keys = [49u8, 47, 45, 42, 40, 42, 45, 47];
    let notes: Vec<N> = keys
        .iter()
        .enumerate()
        .map(|(i, &k)| (i as f64 * 0.5, 0.45, k, 90))
        .collect();
    let t = tabbed(&c, 120.0, &notes);
    let frets: Vec<u8> = t
        .iter()
        .flatten()
        .map(|n| n.fret)
        .filter(|&f| f > 0)
        .collect();
    let (lo, hi) = (*frets.iter().min().unwrap(), *frets.iter().max().unwrap());
    assert!(hi - lo <= SPAN + 1, "one hand position: {t:?}");
    // The sounding pitch is the written one everywhere.
    let open = c.layout.open_keys();
    for (n, k) in t.iter().flatten().zip(keys) {
        assert_eq!(open[n.string as usize] + n.fret, k);
    }
    // And the strings change one at a time.
    for w in t.windows(2) {
        let (a, b) = (w[0].unwrap().string as i32, w[1].unwrap().string as i32);
        assert!((a - b).abs() <= 1, "{t:?}");
    }
    let f = run(&c, 120.0, &notes);
    assert_eq!(
        f.plays().iter().map(|p| (p.0, p.1)).collect::<Vec<_>>(),
        sf(&t),
        "tab and play agree"
    );
}

#[test]
fn a_fretless_glide_line_slides_between_overlapping_notes() {
    let c = PlayConfig {
        fretless: true,
        ..cfg(Tuning::E, 4, Style::Finger)
    };
    // A1 held, then B1, C#2, D2, E2, each overlapping the last a
    // little: one glide up the A string.
    let notes = [
        (0.0, 2.1, A1, 90),
        (2.0, 1.1, B1, 90),
        (3.0, 1.1, 37, 90),
        (4.0, 1.1, D2, 90),
        (5.0, 2.0, E2, 90),
    ];
    let f = run(&c, 80.0, &notes);
    let p = f.plays();
    assert_eq!(
        p,
        vec![
            (1, 0, "pluck"),
            (1, 2, "slide"),
            (1, 4, "slide"),
            (1, 5, "slide"),
            (1, 7, "slide")
        ]
    );
    // A fourth over a held note is a double stop, not a slide.
    let f = run(&c, 80.0, &[(0.0, 2.1, A1, 90), (2.0, 1.0, D2, 90)]);
    assert_eq!(f.plays(), vec![(1, 0, "pluck"), (2, 0, "pluck")]);
    assert!(f.events.iter().all(|(_, e)| !matches!(
        e,
        StringEvent::Legato {
            kind: LegatoKind::Hammer | LegatoKind::Pull,
            ..
        }
    )));
}

#[test]
fn overlapping_notes_hammer_and_pull_and_letting_go_pulls_back() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    // A1 on the E string (5th position, locked by STRING 1), B1
    // hammered over it, let go while A1 is held: a pull-off back.
    let r = Rules::default();
    let mut m = vec![(0u64, [0x90, KS_STRING, 100])];
    m.push((0, [0x90, A1, 100]));
    m.push((20_000, [0x80, KS_STRING, 0]));
    m.push((24_000, [0x90, B1, 100]));
    m.push((36_000, [0x80, B1, 0]));
    m.push((48_000, [0x80, A1, 0]));
    m.sort_by_key(|x| x.0);
    let f = run_with(&c, &r, &m);
    assert_eq!(
        f.plays(),
        vec![(0, 5, "pluck"), (0, 7, "hammer"), (0, 5, "pull")]
    );
    // A note above, a pull-off down to a held lower note.
    let notes = [(0.0, 2.0, 40, 100), (1.0, 0.5, 38, 100)];
    let f = run(&c, 120.0, &notes);
    let p = f.plays();
    assert_eq!(p[1].2, "pull", "{p:?}");
    assert_eq!(p[2].2, "hammer", "back up when the lower is let go: {p:?}");
}

#[test]
fn notes_starting_together_are_a_double_stop_on_two_strings() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    // E1 and B1 (a fifth) together, and A1 + C#2 (a third) together.
    let f = run(&c, 120.0, &[(0.0, 2.0, E1, 100), (0.0, 2.0, B1, 100)]);
    let p = f.plays();
    assert_eq!(p.len(), 2);
    assert_ne!(p[0].0, p[1].0, "{p:?}");
    assert!(p.iter().all(|x| x.2 == "pluck"));
    let f = run(&c, 120.0, &[(0.0, 2.0, A1, 100), (0.0, 2.0, 37, 100)]);
    let p = f.plays();
    assert_ne!(p[0].0, p[1].0, "{p:?}");
    assert!(
        p.iter().all(|x| x.2 == "pluck"),
        "a third together is no hammer"
    );
}

#[test]
fn the_same_string_chokes_and_open_strings_ring_until_the_hand_damps_them() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    // E1 (open E), let go, then A2 on the A string: the hand damps E.
    let f = run(&c, 120.0, &[(0.0, 1.0, E1, 100), (1.0, 1.0, 45, 100)]);
    let mutes: Vec<_> = f
        .events
        .iter()
        .filter_map(|(_, e)| match e {
            StringEvent::Mute { string, .. } => Some(*string),
            _ => None,
        })
        .collect();
    assert_eq!(mutes, vec![0], "{:?}", f.events);
    // With the sustain pedal down the open E rings on.
    let mut m = vec![(0u64, [0xb0, CC_RING, 127])];
    m.extend(midi(120.0, &[(0.0, 1.0, E1, 100), (1.0, 1.0, 45, 100)]));
    let f = run_with(&c, &Rules::default(), &m);
    assert_eq!(f.count(|e| matches!(e, StringEvent::Mute { .. })), 0);
    // Two notes on one string: the second simply replaces the first.
    let f = run(&c, 120.0, &[(0.0, 1.0, G1, 100), (1.0, 1.0, 32, 100)]);
    let p = f.plays();
    assert_eq!(p, vec![(0, 3, "pluck"), (0, 4, "pluck")]);
}

#[test]
fn keyswitches_shape_the_note_whatever_order_they_come_in() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    for ks_first in [true, false] {
        let mut m = Vec::new();
        let both = |k: u8| {
            let on = [(0u64, [0x90, k, 100]), (0, [0x90, A1, 100])];
            if ks_first {
                on.to_vec()
            } else {
                vec![on[1], on[0]]
            }
        };
        m.extend(both(KS_DEAD));
        m.push((12_000, [0x80, A1, 0]));
        m.push((12_000, [0x80, KS_DEAD, 0]));
        // The next note at the keyswitch's end is plain again.
        m.push((12_000, [0x90, B1, 100]));
        m.push((24_000, [0x80, B1, 0]));
        let f = run_with(&c, &Rules::default(), &m);
        assert_eq!(
            f.plays(),
            vec![(1, 0, "dead"), (1, 2, "pluck")],
            "keyswitch first: {ks_first}"
        );
    }
}

#[test]
fn harmonics_palm_mute_and_slides_by_keyswitch() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    let with = |ks: u8, key: u8| {
        run_with(
            &c,
            &Rules::default(),
            &[
                (0, [0x90, ks, 100]),
                (0, [0x90, key, 100]),
                (10_000, [0x80, key, 0]),
                (10_000, [0x80, ks, 0]),
            ],
        )
    };
    // E2 as the 12th-fret harmonic of the E string.
    assert_eq!(with(KS_HARMONIC, E2).plays(), vec![(0, 2, "harmonic")]);
    // B2 (47): the 7th-fret harmonic (node 3) of the E string.
    assert_eq!(with(KS_HARMONIC, 47).plays(), vec![(0, 3, "harmonic")]);
    // No harmonic gives F2: played plainly.
    assert_eq!(with(KS_HARMONIC, 41).plays()[0].2, "pluck");
    assert_eq!(with(KS_PALM, A1).plays(), vec![(1, 0, "pm")]);
    // Slide in to G2: not the open G (nothing to slide on) but the D
    // string's 5th fret, from the 2nd.
    let f = with(KS_SLIDE_IN, 43);
    assert_eq!(f.plays(), vec![(2, 2, "pluck"), (2, 5, "slide")]);
    // Slide out at the end.
    let f = with(KS_SLIDE_OUT, 43);
    assert_eq!(f.count(|e| matches!(e, StringEvent::SlideOut { .. })), 1);
    assert_eq!(f.count(|e| matches!(e, StringEvent::Release { .. })), 0);
}

#[test]
fn very_low_velocities_are_dead_notes_as_set() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    let notes = [(0.0, 0.5, A1, 5), (0.5, 0.5, A1, 60)];
    assert_eq!(
        run(&c, 120.0, &notes).plays(),
        vec![(1, 0, "dead"), (1, 0, "pluck")]
    );
    let off = Rules {
        dead_below: 0,
        ..Rules::default()
    };
    let f = run_with(&c, &off, &midi(120.0, &notes));
    assert_eq!(f.plays()[0].2, "pluck");
}

#[test]
fn a_string_lock_by_keyswitch_or_cc_20() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    // A1 is the open A; locked to string 1 it is the E string's 5th fret.
    let f = run_with(
        &c,
        &Rules::default(),
        &[
            (0, [0x90, KS_STRING, 100]),
            (0, [0x90, A1, 100]),
            (9000, [0x80, A1, 0]),
            (9000, [0x80, KS_STRING, 0]),
        ],
    );
    assert_eq!(f.plays(), vec![(0, 5, "pluck")]);
    // CC 20 at 30: string 2 (the A string) for D2 (5th fret).
    let f = run_with(
        &c,
        &Rules::default(),
        &[
            (0, [0xb0, CC_STRING, 30]),
            (0, [0x90, D2, 100]),
            (9000, [0x80, D2, 0]),
        ],
    );
    assert_eq!(f.plays(), vec![(1, 5, "pluck")]);
    // A lock to a string that cannot play the note is ignored.
    let f = run_with(
        &c,
        &Rules::default(),
        &[
            (0, [0x90, KS_STRING + 3, 100]),
            (0, [0x90, E1, 100]),
            (9000, [0x80, E1, 0]),
        ],
    );
    assert_eq!(f.plays(), vec![(0, 0, "pluck")]);
}

#[test]
fn the_range_follows_the_tuning() {
    // D1 under an E bass: an octave up (the open D), or skipped.
    let c = cfg(Tuning::E, 4, Style::Finger);
    let notes = [(0.0, 1.0, D1, 100)];
    assert_eq!(run(&c, 120.0, &notes).plays(), vec![(2, 0, "pluck")]);
    let t = tabbed(&c, 120.0, &notes);
    assert!(t[0].unwrap().moved);
    let skip = Rules {
        low_notes: LowNotes::Skip,
        ..Rules::default()
    };
    let f = run_with(&c, &skip, &midi(120.0, &notes));
    assert!(f.events.is_empty());
    assert!(skipped(D1, &c, &skip));
    assert!(!skipped(E1, &c, &skip));
    // The same D1 is the F# bass's 8th fret on its low string.
    let c = cfg(Tuning::FSharp, 4, Style::Finger);
    let p = run(&c, 120.0, &notes).plays();
    assert_eq!(p, vec![(1, 3, "pluck")], "B string 3rd fret beats F# 8th");
    // A five-string B: B0 open on the low string.
    let c = cfg(Tuning::B, 5, Style::Finger);
    assert_eq!(
        run(&c, 120.0, &[(0.0, 1.0, B0, 100)]).plays(),
        vec![(0, 0, "pluck")]
    );
    // Keyswitches never sound.
    let f = run(&c, 120.0, &[(0.0, 1.0, KS_PALM, 100)]);
    assert!(f.events.is_empty());
}

#[test]
fn humanize_varies_timing_velocity_and_position_and_never_comes_early() {
    let c = PlayConfig {
        humanize: 1.0,
        ..cfg(Tuning::E, 4, Style::Finger)
    };
    let notes: Vec<N> = (0..16).map(|i| (i as f64 * 0.5, 0.4, A1, 100)).collect();
    let f = run(&c, 120.0, &notes);
    let p = f.plucks();
    assert_eq!(p.len(), 16);
    let spb = 0.5 * RATE as f64;
    let max = (HUMANIZE_MS * 0.001 * RATE) as u64 + 1;
    let mut pushes = Vec::new();
    for (i, n) in p.iter().enumerate() {
        let written = (i as f64 * 0.5 * spb) as u64;
        assert!(n.0 >= written, "never early");
        assert!(n.0 - written <= max, "{} samples late", n.0 - written);
        pushes.push(n.0 - written);
    }
    pushes.sort();
    pushes.dedup();
    assert!(pushes.len() > 8, "the timing varies: {pushes:?}");
    let mut vels: Vec<u32> = p.iter().map(|n| (n.3 * 1e4) as u32).collect();
    vels.sort();
    vels.dedup();
    assert!(vels.len() > 8);
    for w in p.windows(2) {
        assert!((w[0].3, w[0].4) != (w[1].3, w[1].4));
        assert!((w[0].3 - 100.0 / 127.0).abs() < 0.07);
    }
    // At 0 the attacks still alternate (two fingers).
    let c0 = cfg(Tuning::E, 4, Style::Finger);
    let p = run(&c0, 120.0, &notes).plucks();
    for w in p.windows(2) {
        assert!((w[0].4 - w[1].4).abs() > 1e-4);
    }
}

#[test]
fn the_same_midi_plays_the_same_after_reset() {
    let c = PlayConfig {
        humanize: 0.7,
        ..cfg(Tuning::B, 5, Style::Pick)
    };
    let notes: Vec<N> = (0..24)
        .map(|i| (i as f64 * 0.25, 0.3, [B0, D1, E1, 30][i % 4], 90))
        .collect();
    let a = run(&c, 140.0, &notes);
    let b = run(&c, 140.0, &notes);
    assert_eq!(a.events, b.events);
    let mut p = Bassist::new(RATE);
    p.configure(&c);
    let mut fake = Fake::default();
    p.midi(&Note::from_midi(0, [0x90, B0, 100]).unwrap(), &mut fake);
    p.advance(BLOCK, &mut fake);
    p.reset();
    assert!(p.queue.is_empty() && p.inbox.is_empty());
}

#[test]
fn pitch_bend_and_all_notes_off_reach_the_engine() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    let f = run_with(
        &c,
        &Rules::default(),
        &[
            (0, [0x90, A1, 100]),
            (2000, [0xe0, 0, 0x60]),
            (4000, [0xb0, 123, 0]),
        ],
    );
    assert!(
        f.bends.iter().any(|b| b.1 == 1 && b.2 > 0.9),
        "{:?}",
        f.bends
    );
    assert_eq!(f.all_off, vec![(4000, false)]);
    assert_eq!(f.count(|e| matches!(e, StringEvent::Release { .. })), 1);
}

#[test]
fn squeaks_come_with_position_shifts_only() {
    let c = PlayConfig {
        humanize: 1.0,
        ..cfg(Tuning::E, 4, Style::Finger)
    };
    // A shifting line (frets 2 to 9 and back) and a static one.
    let shift: Vec<N> = (0..32)
        .map(|i| (i as f64 * 0.5, 0.45, if i % 2 == 0 { 30 } else { 37 }, 90))
        .collect();
    let still: Vec<N> = (0..32).map(|i| (i as f64 * 0.5, 0.45, 30, 90)).collect();
    let sq = |f: &Fake| {
        f.count(|e| {
            matches!(
                e,
                StringEvent::Noise {
                    kind: NoiseKind::FretSqueak
                }
            )
        })
    };
    // Locked to the E string so the hand must move.
    let mut m = vec![(0u64, [0xb0, CC_STRING, 1])];
    m.extend(midi(120.0, &shift));
    assert!(sq(&run_with(&c, &Rules::default(), &m)) > 3);
    assert_eq!(sq(&run(&c, 120.0, &still)), 0);
}

#[test]
fn the_tab_reads_keyswitches_and_controllers_like_the_player() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    let n = |start: f64, end: f64, key: u8| TabIn {
        start,
        end,
        key,
        vel: 100,
    };
    let notes = [
        n(0.0, 1.0, KS_PALM),
        n(0.0, 1.0, A1),
        n(1.0, 2.0, KS_HARMONIC),
        n(1.0, 2.0, E2),
        n(2.0, 3.0, KS_SLIDE_OUT),
        n(2.0, 3.0, 43),
        n(3.0, 4.0, A1),
        n(3.5, 4.5, B1),
    ];
    let t = tab(
        &notes,
        &[(3.0, CC_STRING, 1.0 / 127.0)],
        &c,
        &Rules::default(),
    );
    assert_eq!(t[0], None);
    assert_eq!(t[1].unwrap().art, Art::PalmMute);
    assert_eq!(t[3].unwrap().art, Art::Harmonic(2));
    assert_eq!((t[3].unwrap().string, t[3].unwrap().fret), (0, 12));
    assert!(t[5].unwrap().slide_out);
    assert_eq!(
        (t[6].unwrap().string, t[6].unwrap().fret),
        (0, 5),
        "CC 20 lock"
    );
    assert_eq!(t[7].unwrap().art, Art::Hammer);
    assert_eq!(Art::Hammer.label(), "H");
    // Every keyswitch has a name above the playing range.
    for (k, name) in KEYSWITCH_NAMES {
        assert!(is_keyswitch(*k) && !name.is_empty());
        assert!(*k > Layout::new(Tuning::E, 5).range().1);
    }
}

#[test]
fn a_flood_of_midi_never_allocates_past_its_room() {
    let c = cfg(Tuning::E, 4, Style::Finger);
    let mut b = Bassist::new(RATE);
    b.configure(&c);
    let mut fake = Fake::default();
    let (ci, cq) = (b.inbox.capacity(), b.queue.capacity());
    for i in 0..5000u32 {
        let k = 28 + (i % 20) as u8;
        let n = Note::from_midi(i % BLOCK, [if i % 2 == 0 { 0x90 } else { 0x80 }, k, 90]);
        b.midi(&n.unwrap(), &mut fake);
    }
    b.advance(BLOCK, &mut fake);
    assert_eq!((b.inbox.capacity(), b.queue.capacity()), (ci, cq));
}

#[test]
fn the_settings_come_from_the_parameters_by_key() {
    use niruaudio::param::{ParamInfo, Unit};
    let p =
        |key: &'static str, max: f32| ParamInfo::float(key, key, key, 0.0, max, 0.0, Unit::None);
    let params = [
        p("tuning", 2.0),
        p("strings", 1.0),
        p("voice", 6.0),
        p("humanize", 100.0),
        p("legato", 1.0),
        p("low_notes", 1.0),
        p("dead_below", 40.0),
    ];
    let (c, r) = setup(&params, &[2.0, 1.0, 6.0, 50.0, 0.0, 1.0, 0.0]);
    assert_eq!(c.layout, Layout::new(Tuning::FSharp, 5));
    assert!(c.fretless);
    assert_eq!(c.style, Style::Finger);
    assert!((c.humanize - 0.5).abs() < 1e-6);
    assert!(!r.legato);
    assert_eq!(r.low_notes, LowNotes::Skip);
    assert_eq!(r.dead_below, 0);
    let (c, r) = setup(&params[..3], &[0.0, 0.0, 3.0]);
    assert_eq!(c.layout, Layout::default());
    assert_eq!(c.style, Style::Pick);
    assert_eq!(r, Rules::default());
    // Nothing known: the defaults.
    assert_eq!(setup(&[], &[]), (PlayConfig::default(), Rules::default()));
}

#[test]
fn the_sample_rate_comes_with_the_config() {
    let mut b = Bassist::new(RATE);
    b.configure(&PlayConfig {
        sample_rate: 96_000.0,
        ..PlayConfig::default()
    });
    assert_eq!(b.rate, 96_000.0);
}
