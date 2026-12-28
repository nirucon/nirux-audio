//! NIRUBASS tracks (1.12.0 bass): what NIRUDAW knows about the bass.
//! The string and fret of each note come from NIRUBASS's own bassist
//! (`nirubass::play::tab`), so the labels in Edit show what is played.
//! Also the keyswitch names, the articulations the note menu writes
//! (keyswitch notes over the chosen notes, one undo step), and the voice
//! and tuning a new BASS track starts with.
use crate::model::{state_param, MidiTake, Note, Track};
use crate::tempo::TempoMap;
use nirubass::perform::{Layout, PlayConfig, Tuning};
use nirubass::play::{self, Rules, TabIn, TabNote};

/// The plugin's slug.
pub const SLUG: &str = "nirubass";

/// A NIRUBASS track.
pub fn is_bass(t: &Track) -> bool {
    t.instrument.as_ref().is_some_and(|s| s.plugin == SLUG)
}

pub use nirubass::play::is_keyswitch;

/// The names of the keys that are not notes (C6 and up).
pub fn key_names() -> &'static [(u8, &'static str)] {
    play::KEYSWITCH_NAMES
}

/// The name of keyswitch `k` (None: a playing key).
pub fn key_name(k: u8) -> Option<&'static str> {
    key_names().iter().find(|n| n.0 == k).map(|n| n.1)
}

/// The bassist's settings on a track's NIRUBASS (its saved state).
pub fn setup(state: &str) -> (PlayConfig, Rules) {
    thread_local! {
        static LAST: std::cell::RefCell<Option<(String, (PlayConfig, Rules))>> =
            const { std::cell::RefCell::new(None) };
    }
    if let Some(hit) = LAST.with(|l| {
        l.borrow()
            .as_ref()
            .filter(|(s, _)| s == state)
            .map(|(_, v)| *v)
    }) {
        return hit;
    }
    let v = match crate::plugins::find(SLUG) {
        // The plugin reads its own parameters (by key, as it plays).
        Some(e) => {
            let mut values = Vec::new();
            e.with_values(state, |v| {
                values = v.to_vec();
                values.clone()
            });
            play::setup(e.params, &values)
        }
        None => setup_text(state),
    };
    LAST.with(|l| *l.borrow_mut() = Some((state.to_string(), v)));
    v
}

/// The settings from the state's text (`tuning = "F#"`), for a build
/// without the plugin linked in.
fn setup_text(state: &str) -> (PlayConfig, Rules) {
    let d = PlayConfig::default();
    let r = Rules::default();
    let p = |k: &str| state_param(state, k).map(|v| v.trim().to_ascii_uppercase());
    let tuning = match p("tuning").as_deref() {
        Some("B") | Some("1") => Tuning::B,
        Some("F#") | Some("2") => Tuning::FSharp,
        _ => Tuning::E,
    };
    let strings = if p("strings").as_deref() == Some("5") {
        5
    } else {
        4
    };
    let voice = p("voice")
        .and_then(|v| {
            play::VOICES
                .iter()
                .position(|n| *n == v)
                .or_else(|| v.parse().ok())
        })
        .unwrap_or(0);
    let cfg = PlayConfig {
        layout: Layout::new(tuning, strings),
        style: if play::PICK_VOICES.contains(&voice) {
            nirubass::perform::Style::Pick
        } else {
            nirubass::perform::Style::Finger
        },
        fretless: voice == play::FRETLESS_VOICE,
        ..d
    };
    let rules = Rules {
        legato: p("legato")
            .map(|v| v != "OFF" && v != "0")
            .unwrap_or(r.legato),
        dead_below: p("dead_below")
            .and_then(|v| v.parse::<f32>().ok())
            .map(|v| v.round().clamp(0.0, 127.0) as u8)
            .unwrap_or(r.dead_below),
        low_notes: if p("low_notes").as_deref() == Some("SKIP") {
            play::LowNotes::Skip
        } else {
            play::LowNotes::OctaveUp
        },
        ..r
    };
    (cfg, rules)
}

/// The settings of a track's NIRUBASS (None: not a bass track).
pub fn track_setup(t: &Track) -> Option<(PlayConfig, Rules)> {
    let s = t.instrument.as_ref().filter(|s| s.plugin == SLUG)?;
    Some(setup(&s.state))
}

/// What the bassist does with each note of `take` (a clip starting at
/// `start` beats): one entry per note, None for keyswitches, muted
/// notes and notes it skips. The string lock (CC 20), palm mute (CC 21)
/// and sustain (CC 64) lanes count too.
pub fn tab(
    take: &MidiTake,
    start: f64,
    tm: &TempoMap,
    cfg: &PlayConfig,
    rules: &Rules,
) -> Vec<Option<TabNote>> {
    let secs = |b: f64| tm.beat_to_secs(start + b);
    let mut ins = Vec::with_capacity(take.notes.len());
    let mut map = Vec::with_capacity(take.notes.len());
    for (i, n) in take.notes.iter().enumerate() {
        if n.muted() {
            continue;
        }
        // A ratchet: its first hit (the others repeat it).
        let len = n.hits().next().map(|h| h.1).unwrap_or(n.1);
        ins.push(TabIn {
            start: secs(n.0),
            end: secs(n.0 + len),
            key: n.2,
            vel: n.3,
        });
        map.push(i);
    }
    let mut ccs = Vec::new();
    for l in &take.cc {
        if matches!(l.cc, play::CC_STRING | play::CC_PALM | play::CC_RING) && l.key.is_none() {
            ccs.extend(l.points.iter().map(|p| (secs(p.0), l.cc, p.1)));
        }
    }
    let got = play::tab(&ins, &ccs, cfg, rules);
    let mut out = vec![None; take.notes.len()];
    for (j, t) in got.into_iter().enumerate() {
        out[map[j]] = t;
    }
    out
}

/// A key's name as the piano roll writes it (C4 = 60, F#0 = 18).
pub fn note_name(k: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[(k % 12) as usize], k as i32 / 12 - 1)
}

/// A string's name: its open note without the octave ("F#", "B", "E").
pub fn string_name(layout: &Layout, string: u8) -> String {
    let k = layout.open_key(string as usize);
    let n = note_name(k);
    n.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-')
        .to_string()
}

/// The label on a note: string and fret ("E|5"), and how it is played
/// ("E|7 H" a hammer-on, "A|0 PM" palm muted, "8VA" when it was moved
/// an octave to fit the bass).
pub fn label(layout: &Layout, t: &TabNote) -> String {
    let mut s = format!("{}|{}", string_name(layout, t.string), t.fret);
    let art = t.art.label();
    if !art.is_empty() {
        s.push(' ');
        s.push_str(art);
    }
    if t.slide_out {
        s.push_str(" \\");
    }
    if t.moved {
        s.push_str(" 8VA");
    }
    s
}

/// What the piano roll writes on note `n` of a bass clip, with `tab`
/// what the bassist does with it: the name (a keyswitch's name, else
/// the key), the tab after it ("E|5 H"; "TOO LOW" for a note it skips),
/// and whether that is a warning.
pub fn note_text(
    n: &Note,
    tab: Option<TabNote>,
    cfg: &PlayConfig,
    rules: &Rules,
) -> (String, String, bool) {
    if let Some(k) = key_name(n.2) {
        return (k.to_string(), String::new(), false);
    }
    let name = note_name(n.2);
    match tab {
        Some(t) => (name, label(&cfg.layout, &t), false),
        None if !n.muted() && play::skipped(n.2, cfg, rules) => (name, "TOO LOW".to_string(), true),
        None => (name, String::new(), false),
    }
}

// ----- articulations -----

/// What the note menu's ARTICULATION writes on the chosen notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Artic {
    PalmMute,
    Dead,
    Harmonic,
    /// Hammer-on or pull-off from the note before.
    Hammer,
    /// Slide from the note before.
    Slide,
    SlideIn,
    SlideOut,
    /// A plain pluck, never legato.
    Pluck,
    LetRing,
    /// Lock to string 1 (the lowest) to 5.
    String(u8),
    /// Take the keyswitches off the chosen notes.
    Clear,
}

impl Artic {
    pub const MENU: [Artic; 9] = [
        Artic::PalmMute,
        Artic::Dead,
        Artic::Harmonic,
        Artic::Hammer,
        Artic::Slide,
        Artic::SlideIn,
        Artic::SlideOut,
        Artic::Pluck,
        Artic::LetRing,
    ];

    /// The keyswitch it writes.
    pub fn key(self) -> Option<u8> {
        Some(match self {
            Artic::PalmMute => play::KS_PALM,
            Artic::Dead => play::KS_DEAD,
            Artic::Harmonic => play::KS_HARMONIC,
            Artic::Hammer => play::KS_HAMMER,
            Artic::Slide => play::KS_SLIDE,
            Artic::SlideIn => play::KS_SLIDE_IN,
            Artic::SlideOut => play::KS_SLIDE_OUT,
            Artic::Pluck => play::KS_PLUCK,
            Artic::LetRing => play::KS_RING,
            Artic::String(s) => play::KS_STRING + s.min(4),
            Artic::Clear => return None,
        })
    }

    pub fn name(self) -> String {
        match self.key() {
            Some(k) => key_name(k).unwrap_or("").to_string(),
            None => "CLEAR".to_string(),
        }
    }

    /// The keyswitches this one replaces on a note: the other ways of
    /// playing it (SLIDE OUT and LET RING go with any of them), or the
    /// other string locks.
    fn group(self) -> Vec<u8> {
        match self {
            Artic::String(_) => (0..5).map(|s| play::KS_STRING + s).collect(),
            Artic::SlideOut => vec![play::KS_SLIDE_OUT],
            Artic::LetRing => vec![play::KS_RING],
            Artic::Clear => key_names().iter().map(|n| n.0).collect(),
            _ => vec![
                play::KS_PALM,
                play::KS_DEAD,
                play::KS_HARMONIC,
                play::KS_HAMMER,
                play::KS_SLIDE,
                play::KS_SLIDE_IN,
                play::KS_PLUCK,
            ],
        }
    }
}

/// How far a note before may end from a hammer-on or slide for it to be
/// held into it (beats); and how far it then overlaps.
const HOLD_GAP: f64 = 2.0;
const HOLD_INTO: f64 = 1.0 / 32.0;

/// What `articulate` did.
#[derive(Clone, Debug, PartialEq)]
pub struct Articulated {
    /// The chosen notes again (their indices after the edit).
    pub sel: Vec<usize>,
    /// Notes before a hammer-on or slide made longer to be held into it.
    pub held: usize,
    /// Chosen notes with no note before them to hammer or slide from.
    pub alone: usize,
}

/// Write `a` on the notes `sel` of `t` (keyswitches are not chosen
/// notes): the keyswitches of its kind come off those notes' time, and a
/// keyswitch note as long as each note goes on. HAMMER and SLIDE also
/// hold the note before into the chosen one, as a player does.
pub fn articulate(t: &mut MidiTake, sel: &[usize], a: Artic) -> Articulated {
    let chosen: Vec<Note> = sel
        .iter()
        .filter_map(|&i| t.notes.get(i).copied())
        .filter(|n| !play::is_keyswitch(n.2))
        .collect();
    let group = a.group();
    let mut held = 0;
    let mut alone = 0;
    let mut add: Vec<Note> = Vec::new();
    for n in &chosen {
        let (s, e) = (n.0, n.end());
        // Cut the keyswitches of the group out of the note's time.
        let mut keep = Vec::with_capacity(t.notes.len());
        for k in t.notes.drain(..) {
            if !group.contains(&k.2) || k.end() <= s + 1e-9 || k.0 >= e - 1e-9 {
                keep.push(k);
                continue;
            }
            if k.0 < s - 1e-9 {
                keep.push(Note(k.0, s - k.0, k.2, k.3, k.4));
            }
            if k.end() > e + 1e-9 {
                keep.push(Note(e, k.end() - e, k.2, k.3, k.4));
            }
        }
        t.notes = keep;
        let Some(key) = a.key() else {
            continue;
        };
        add.push(Note(s, (e - s).max(1e-3), key, 100, n.4 & 15));
        if matches!(a, Artic::Hammer | Artic::Slide) {
            // The playing note before it (the latest to start before).
            let before = t
                .notes
                .iter()
                .enumerate()
                .filter(|(_, m)| !play::is_keyswitch(m.2) && !m.muted() && m.0 < s - 1e-9)
                .max_by(|x, y| x.1 .0.total_cmp(&y.1 .0))
                .map(|(i, m)| (i, *m));
            match before {
                Some((i, m)) if m.end() >= s - HOLD_GAP => {
                    if m.end() < s + HOLD_INTO - 1e-9 {
                        t.notes[i].1 = s + HOLD_INTO - m.0;
                        held += 1;
                    }
                }
                _ => alone += 1,
            }
        }
    }
    t.notes.extend(add);
    t.notes
        .sort_by(|x, y| x.0.total_cmp(&y.0).then(x.2.cmp(&y.2)));
    // The chosen notes again, by what they are.
    let mut used = vec![false; t.notes.len()];
    let mut out = Vec::new();
    for n in &chosen {
        if let Some(i) = (0..t.notes.len()).find(|&i| {
            !used[i] && t.notes[i].0 == n.0 && t.notes[i].2 == n.2 && t.notes[i].3 == n.3
        }) {
            used[i] = true;
            out.push(i);
        }
    }
    out.sort();
    Articulated {
        sel: out,
        held,
        alone,
    }
}

/// What the status line says after `articulate`.
pub fn said(a: Artic, r: &Articulated) -> String {
    let n = r.sel.len();
    let notes = if n == 1 { "note" } else { "notes" };
    let mut s = match a {
        Artic::Clear => format!("Articulations off {n} {notes}"),
        _ => format!("{} on {n} {notes}", a.name()),
    };
    if r.held > 0 {
        s.push_str(&format!(", {} held into it", r.held));
    }
    if r.alone > 0 {
        s.push_str(&format!(" ({} with no note before to play from)", r.alone));
    }
    s.push_str(" (Ctrl+Z undoes it)");
    s
}

// ----- a new bass track -----

/// The tunings a new BASS track offers, with their names.
pub const TUNINGS: [(Tuning, &str); 3] = [
    (Tuning::E, "E STANDARD"),
    (Tuning::B, "B STANDARD"),
    (Tuning::FSharp, "F# STANDARD"),
];

/// The open strings of a tuning as the panel shows them ("F#0 B0 E1 A1").
pub fn strings_text(tuning: Tuning, strings: usize) -> String {
    let l = Layout::new(tuning, strings);
    l.open_keys()[..l.strings]
        .iter()
        .map(|&k| note_name(k))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The NIRUBASS state for a new track: the voice, tuning and strings set
/// on the plugin's defaults (the text form when the plugin is not linked
/// in).
pub fn new_state(voice: usize, tuning: Tuning, strings: usize) -> String {
    let voice = voice.min(play::VOICES.len() - 1);
    let strings_ix = if strings >= 5 { 1.0 } else { 0.0 };
    if let Some(e) = crate::plugins::find(SLUG) {
        let set = [
            ("voice", voice as f32),
            ("tuning", tuning.index() as f32),
            ("strings", strings_ix),
        ];
        return e.with_values(&e.default_state(), |v| {
            let mut v = v.to_vec();
            for (k, x) in set {
                if let Some(slot) = e.param(k).and_then(|i| v.get_mut(i)) {
                    *slot = x;
                }
            }
            v
        });
    }
    format!(
        "[params]\nvoice = \"{}\"\ntuning = \"{}\"\nstrings = \"{}\"\n",
        play::VOICES[voice],
        tuning.name(),
        if strings >= 5 { 5 } else { 4 }
    )
}

/// The rows the piano roll should show first for a bass: from a little
/// under the lowest string to two octaves above it.
pub fn view_keys(cfg: &PlayConfig) -> (u8, u8) {
    let lo = cfg.layout.open_key(0);
    (lo.saturating_sub(2), lo + 26)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CcLane;

    fn take(notes: &[(f64, f64, u8)]) -> MidiTake {
        MidiTake {
            notes: notes
                .iter()
                .map(|&(s, l, k)| Note(s, l, k, 100, 0))
                .collect(),
            cc: Vec::new(),
        }
    }

    fn tm() -> TempoMap {
        TempoMap::new(&crate::model::Time::default(), 48_000)
    }

    fn f_sharp() -> String {
        new_state(0, Tuning::FSharp, 4)
    }

    #[test]
    fn a_new_bass_has_its_voice_and_tuning_and_reads_them_back() {
        let s = new_state(6, Tuning::B, 5);
        let (c, _) = setup(&s);
        assert_eq!(c.layout, Layout::new(Tuning::B, 5));
        assert!(c.fretless);
        let (c, _) = setup(&new_state(3, Tuning::FSharp, 4));
        assert_eq!(c.layout, Layout::new(Tuning::FSharp, 4));
        assert_eq!(c.style, nirubass::perform::Style::Pick);
        assert_eq!(strings_text(Tuning::FSharp, 4), "F#0 B0 E1 A1");
        assert_eq!(strings_text(Tuning::E, 5), "B0 E1 A1 D2 G2");
        // The text form too.
        let (c, r) = setup_text("[params]\nvoice = \"FRETLESS\"\ntuning = \"F#\"\nstrings = \"5\"\nlow_notes = \"Skip\"\n");
        assert_eq!(c.layout, Layout::new(Tuning::FSharp, 5));
        assert!(c.fretless);
        assert_eq!(r.low_notes, play::LowNotes::Skip);
    }

    #[test]
    fn the_tab_shows_string_and_fret_and_skips_keyswitches_and_muted_notes() {
        let (c, r) = setup(&f_sharp());
        let tm = tm();
        let mut t = take(&[
            (0.0, 1.0, 18),
            (1.0, 1.0, 21),
            (2.0, 1.0, play::KS_PALM),
            (2.0, 1.0, 23),
            (3.0, 1.0, 30),
        ]);
        t.notes[4].set_muted(true);
        let tab = tab(&t, 0.0, &tm, &c, &r);
        let l = |i: usize| tab[i].map(|n| label(&c.layout, &n));
        assert_eq!(l(0).as_deref(), Some("F#|0"));
        assert_eq!(l(1).as_deref(), Some("F#|3"));
        assert_eq!(l(2), None, "a keyswitch");
        assert_eq!(l(3).as_deref(), Some("B|0 PM"));
        assert_eq!(l(4), None, "muted: not played");
        // CC 20 locks the string.
        let mut t = take(&[(0.0, 1.0, 23)]);
        t.cc.push(CcLane {
            cc: play::CC_STRING,
            key: None,
            points: vec![(0.0, 1.0 / 127.0)],
        });
        let tab = super::tab(&t, 0.0, &tm, &c, &r);
        assert_eq!(label(&c.layout, &tab[0].unwrap()), "F#|5");
    }

    #[test]
    fn the_roll_writes_names_tabs_and_too_low() {
        let (c, mut r) = setup(&new_state(0, Tuning::E, 4));
        let ks = Note(0.0, 1.0, play::KS_DEAD, 100, 0);
        assert_eq!(note_text(&ks, None, &c, &r).0, "DEAD NOTE");
        let n = Note(0.0, 1.0, 26, 100, 0);
        let t = tab(&take(&[(0.0, 1.0, 26)]), 0.0, &tm(), &c, &r)[0];
        let (name, tb, warn) = note_text(&n, t, &c, &r);
        assert_eq!((name.as_str(), tb.as_str(), warn), ("D1", "D|0 8VA", false));
        r.low_notes = play::LowNotes::Skip;
        let t = tab(&take(&[(0.0, 1.0, 26)]), 0.0, &tm(), &c, &r)[0];
        assert_eq!(t, None);
        assert_eq!(
            note_text(&n, t, &c, &r),
            ("D1".into(), "TOO LOW".into(), true)
        );
    }

    #[test]
    fn keyswitch_rows_have_names_above_the_playing_range() {
        assert_eq!(key_name(play::KS_PALM), Some("PALM MUTE"));
        assert_eq!(key_name(60), None);
        assert!(key_names().iter().all(|n| n.0 >= 84));
        assert_eq!(view_keys(&setup(&f_sharp()).0), (16, 44));
    }

    #[test]
    fn an_articulation_writes_a_keyswitch_over_each_chosen_note() {
        let mut t = take(&[(0.0, 1.0, 33), (1.0, 1.0, 35), (2.0, 2.0, 38)]);
        let a = articulate(&mut t, &[0, 2], Artic::PalmMute);
        let ks: Vec<(f64, f64, u8)> = t
            .notes
            .iter()
            .filter(|n| n.2 >= 84)
            .map(|n| (n.0, n.1, n.2))
            .collect();
        assert_eq!(ks, vec![(0.0, 1.0, 84), (2.0, 2.0, 84)]);
        // The chosen notes stay chosen.
        assert_eq!(
            a.sel.iter().map(|&i| t.notes[i].2).collect::<Vec<_>>(),
            vec![33, 38]
        );
        // DEAD on the first replaces its palm mute; the third keeps its own.
        let s0 = (0..t.notes.len()).find(|&i| t.notes[i].2 == 33).unwrap();
        articulate(&mut t, &[s0], Artic::Dead);
        let ks: Vec<(f64, u8)> = t
            .notes
            .iter()
            .filter(|n| n.2 >= 84)
            .map(|n| (n.0, n.2))
            .collect();
        assert_eq!(ks, vec![(0.0, 85), (2.0, 84)]);
        // CLEAR takes everything off the chosen notes only.
        let s0 = (0..t.notes.len()).find(|&i| t.notes[i].2 == 33).unwrap();
        articulate(&mut t, &[s0], Artic::Clear);
        let ks: Vec<(f64, u8)> = t
            .notes
            .iter()
            .filter(|n| n.2 >= 84)
            .map(|n| (n.0, n.2))
            .collect();
        assert_eq!(ks, vec![(2.0, 84)]);
    }

    #[test]
    fn a_long_keyswitch_is_cut_around_the_note() {
        // One palm mute over four notes; the third gets a harmonic.
        let mut t = take(&[
            (0.0, 4.0, play::KS_PALM),
            (0.0, 1.0, 33),
            (1.0, 1.0, 33),
            (2.0, 1.0, 45),
            (3.0, 1.0, 33),
        ]);
        let i = (0..t.notes.len()).find(|&i| t.notes[i].2 == 45).unwrap();
        articulate(&mut t, &[i], Artic::Harmonic);
        let ks: Vec<(f64, f64, u8)> = t
            .notes
            .iter()
            .filter(|n| n.2 >= 84)
            .map(|n| (n.0, n.1, n.2))
            .collect();
        assert_eq!(ks, vec![(0.0, 2.0, 84), (2.0, 1.0, 86), (3.0, 1.0, 84)]);
        let (c, r) = setup(&new_state(0, Tuning::E, 4));
        let tab = tab(&t, 0.0, &tm(), &c, &r);
        let arts: Vec<play::Art> = tab.iter().flatten().map(|n| n.art).collect();
        use play::Art::*;
        assert_eq!(arts, vec![PalmMute, PalmMute, Harmonic(2), PalmMute]);
    }

    #[test]
    fn hammer_and_slide_hold_the_note_before_into_the_chosen_one() {
        let mut t = take(&[(0.0, 0.9, 33), (1.0, 1.0, 35)]);
        let a = articulate(&mut t, &[1], Artic::Hammer);
        assert_eq!(a.held, 1);
        assert_eq!(a.alone, 0);
        let first = t.notes.iter().find(|n| n.2 == 33).unwrap();
        assert!(first.end() > 1.0, "held into the next: {first:?}");
        let (c, r) = setup(&new_state(0, Tuning::E, 4));
        let tab = tab(&t, 0.0, &tm(), &c, &r);
        let p: Vec<(u8, u8, play::Art)> = tab
            .iter()
            .flatten()
            .map(|n| (n.string, n.fret, n.art))
            .collect();
        assert_eq!(p, vec![(1, 0, play::Art::Pluck), (1, 2, play::Art::Hammer)]);
        // Nothing before it: written, and said.
        let mut t = take(&[(4.0, 1.0, 35)]);
        let a = articulate(&mut t, &[0], Artic::Slide);
        assert_eq!(a.alone, 1);
        // String locks replace each other.
        let mut t = take(&[(0.0, 1.0, 33)]);
        articulate(&mut t, &[0], Artic::String(0));
        let i = (0..t.notes.len()).find(|&i| t.notes[i].2 == 33).unwrap();
        articulate(&mut t, &[i], Artic::String(1));
        let ks: Vec<u8> = t.notes.iter().filter(|n| n.2 >= 84).map(|n| n.2).collect();
        assert_eq!(ks, vec![play::KS_STRING + 1]);
    }
}
