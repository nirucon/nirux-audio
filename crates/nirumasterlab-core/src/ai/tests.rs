//! AI ASSIST without a network: a scripted model (niruai's mock) answers
//! with canned replies, so every test is deterministic.
use super::cards::{prepare, Deck, State};
use super::payload::{outgoing, Input};
use super::tasks::{exchange, parse_answer, Task};
use super::*;
use crate::command::Command;
use crate::project::{Project, Track};
use crate::timeline::{compose_track, Lengths};
use niruai::{Caps, ErrorKind, Fixture, MockProvider};

const RATE: u32 = 8000;

/// A file holding two songs (synthetic): a drone until `split - 0.4` s,
/// near silence, then hi-hat ticks from `split` s to the end.
fn two_songs(path: &std::path::Path, split: f64, secs: f64) {
    let n = (RATE as f64 * secs) as usize;
    let mut l = vec![0.0f32; n];
    for (i, v) in l.iter_mut().enumerate() {
        let t = i as f64 / RATE as f64;
        if t < split - 0.4 {
            *v = 0.3 * (2.0 * std::f64::consts::PI * 110.0 * t).sin() as f32;
        } else if t >= split {
            let ph = (t - split) % 0.5;
            if ph < 0.03 {
                *v = (0.6 * (1.0 - ph / 0.03)) as f32
                    * (2.0 * std::f64::consts::PI * 2500.0 * t).sin() as f32;
            }
            *v += 0.1 * (2.0 * std::f64::consts::PI * 82.0 * t).sin() as f32;
        } else {
            *v = 1e-4;
        }
    }
    crate::wav::write_file(
        path,
        RATE,
        &[&l, &l],
        crate::wav::SampleFormat::Float32,
        &Default::default(),
    )
    .unwrap();
}

struct Job {
    dir: std::path::PathBuf,
    project: Project,
    lens: Lengths,
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The owner's kind of job: two continuous files, two songs each.
fn job(tag: &str) -> Job {
    let dir = std::env::temp_dir().join(format!("nmlab-ai-{tag}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let f1 = dir.join("FC side 1.wav");
    let f2 = dir.join("FC side 2.wav");
    // Split points as in the e-mail: 1:42.477 and 1:00.950.
    two_songs(&f1, 102.477, 110.0);
    two_songs(&f2, 60.95, 70.0);
    let mut project = Project::default();
    for f in [&f1, &f2] {
        project.tracks.push(Track {
            file: f.to_string_lossy().to_string(),
            ..Default::default()
        });
    }
    let lens = Lengths::from_files(&project, vec![vec![110.0], vec![70.0]]);
    Job { dir, project, lens }
}

fn mock(replies: &str) -> MockProvider {
    let f = Fixture::parse(&format!(
        r#"{{"schema_version":1,"model":"mock","replies":{replies}}}"#
    ))
    .unwrap();
    MockProvider::new(
        "Mock",
        Caps {
            text: true,
            tools: true,
            ..Caps::default()
        },
        f,
    )
}

fn entry() -> niruai::ModelEntry {
    niruai::ModelList::parse(
        "schema = 1\n[[model]]\nname = \"Mock\"\nprovider = \"mock\"\nfixture = \"none.json\"\ntools = true\n",
    )
    .unwrap()
    .models
    .remove(0)
}

fn on() -> Settings {
    Settings {
        enabled: true,
        level: Level::Step,
        ..Settings::default()
    }
}

fn input(p: &Project, names: bool) -> Input<'_> {
    Input {
        project: p,
        master: &p.master,
        lengths: vec![110.0, 70.0],
        mixes: vec![None, None],
        masters: vec![None, None],
        profiles: vec![None, None],
        checks: vec!["Digital: OK".into()],
        names,
    }
}

const EMAIL: &str = "Hej! Här kommer masterfilerna till Funeral Curse EP. Två filer, fyra låtar:
fil 1: The Hill of Čachtice, sen Blood for the Countess (bytet är vid hi-hat-inräkningen på 1:42.477).
fil 2: Nacht und Nebel, sen The Black Mist (bytet på 1:00.950). Kan du lägga in kyrkklockor på 0:24 i första låten?
Vi vill ha Bandcamp, 12\" vinyl och kassett (C60).";

/// What a model would answer to the e-mail (canned).
const BRIEF_REPLY: &str = r#"Här är jobbet: ```json
{"say": "Fyra låtar från två filer. Jag delar filerna, sätter titlar och leveranser.",
 "cards": [
  {"title": "Split file 2", "why": "The e-mail: the change is at 1:00.950", "time_kind": "exact",
   "commands": [{"op": "split_track", "track": 2, "at": "1:00.950"}]},
  {"title": "Split file 1", "why": "The hi-hat count-in at 1:42", "time_kind": "onset",
   "commands": [{"op": "split_track", "track": 1, "at": "1:42"}]},
  {"title": "Title 1", "why": "", "commands": [{"op": "set_track", "track": 1, "field": "title", "value": "The Hill of Čachtice"}]},
  {"title": "Title 2", "why": "", "commands": [{"op": "set_track", "track": 2, "field": "title", "value": "Blood for the Countess"}]},
  {"title": "Title 3", "why": "", "commands": [{"op": "set_track", "track": 3, "field": "title", "value": "Nacht und Nebel"}]},
  {"title": "Title 4", "why": "", "commands": [{"op": "set_track", "track": 4, "field": "title", "value": "The Black Mist"}]},
  {"title": "Artist", "why": "", "commands": [{"op": "set_album", "field": "artist", "value": "Funeral Curse"}]},
  {"title": "Deliverables", "why": "Bandcamp, 12-inch vinyl, cassette",
   "commands": [{"op": "set_deliverables", "formats": ["bandcamp", "vinyl", "cassette"], "vinyl_size": 12, "tape_kind": "C60"}]},
  {"title": "Church bells", "why": "Recorded sound: a NIRUDAW round trip",
   "commands": [{"op": "add_note", "text": "Add church bells", "track": 1, "at": "0:24"}]},
  {"title": "Bad", "commands": [{"op": "delete_file", "path": "/"}]}
 ]}
```"#;

#[test]
fn a_client_brief_becomes_the_job() {
    let mut j = job("brief");
    let m = mock(&format!(
        "[{{\"expect\":\"kyrkklockor\",\"text\":{}}}]",
        niruai::json::quote(BRIEF_REPLY)
    ));
    let data = outgoing(&input(&j.project, false));
    let ex = exchange(Task::Brief, &data.text, EMAIL);
    let ledger = niruai::Ledger::open(&j.dir.join("assist"));
    let reply = send_with(&on(), &entry(), &ex, &ledger, || {
        Ok(Box::new(mock(&format!(
            "[{{\"text\":{}}}]",
            niruai::json::quote(BRIEF_REPLY)
        ))))
    })
    .unwrap();
    // The scripted model saw the e-mail (the expect line) as well.
    use niruai::Client;
    assert!(m.send(&ex).is_ok());
    let mut a = parse_answer(Task::Brief, &reply.text);
    assert!(a.say.starts_with("Fyra låtar"));
    assert_eq!(a.cards.len(), 9, "the unknown command is dropped");
    assert_eq!(a.dropped.len(), 1);
    let audio = |p: &Project, i: usize| compose_track(p, i).ok();
    prepare(&mut a.cards, &j.project, &j.lens, &audio);
    // The exact time is kept; "1:42" at the count-in moved to the onset.
    // A split in the e-mail is a song start (a track marker).
    assert_eq!(
        a.cards[0].commands[0],
        Command::AddMarker {
            track: 2,
            at: 60.95,
            title: String::new(),
        }
    );
    let Command::AddMarker { at, .. } = a.cards[1].commands[0] else {
        panic!()
    };
    assert!((at - 102.477).abs() < 0.02, "{at}");
    assert!(
        a.cards[1].refined[0].contains("onset"),
        "{:?}",
        a.cards[1].refined
    );
    // Titles 3 and 4 wait for the splits above them.
    assert!(a.cards[4].needs_earlier && a.cards[5].needs_earlier);
    assert!(!a.cards[2].needs_earlier);
    assert!(a.cards.iter().all(|c| c.state == State::Pending));
    let mut deck = Deck::new(a.cards);
    let before = j.project.clone();
    let n = deck.apply_all(&mut j.project, &j.lens);
    assert_eq!(n, 9);
    let p = &j.project;
    // Two files, four songs: each file is mastered as one piece and cut
    // on its song start when the files are written.
    assert_eq!(p.tracks.len(), 2);
    let titles: Vec<String> = p
        .songs()
        .iter()
        .map(|&(i, k)| p.tracks[i].song_title(k))
        .collect();
    assert_eq!(
        titles,
        [
            "The Hill of Čachtice",
            "Blood for the Countess",
            "Nacht und Nebel",
            "The Black Mist"
        ]
    );
    assert_eq!(p.tracks[0].markers.len(), 1);
    assert!((p.tracks[0].markers[0].at - 102.477).abs() < 0.02);
    assert_eq!(p.tracks[1].markers.len(), 1);
    assert!((p.tracks[1].markers[0].at - 60.95).abs() < 1e-9);
    assert_eq!(p.album.artist, "Funeral Curse");
    assert!(p.deliver.digital && p.deliver.vinyl && p.deliver.tape && !p.deliver.cd);
    assert_eq!(p.notes[0].start, Some(24.0));
    // Each card is one undo step, newest first.
    assert_eq!(deck.undo(&mut j.project), Some(8));
    assert!(j.project.notes.is_empty());
    assert_eq!(deck.cards[8].state, State::Pending);
    for _ in 0..8 {
        deck.undo(&mut j.project);
    }
    assert_eq!(j.project, before);
    // The whole job survives a save.
    deck.apply_all(&mut j.project, &j.lens);
    let file = j.dir.join("FC.nmlab");
    j.project.save(&file).unwrap();
    let back = Project::load(&file).unwrap();
    assert_eq!(back.tracks.len(), 2);
    assert_eq!(back.songs().len(), 4);
    assert_eq!(back.tracks[0].title, "The Hill of Čachtice");
    assert_eq!(back.tracks[1].markers[0].title, "The Black Mist");
    assert_eq!(back.notes, j.project.notes);
}

#[test]
fn nothing_is_sent_on_manual_or_off_and_never_audio() {
    let j = job("privacy");
    let mut p = j.project.clone();
    p.tracks[0].title = "The Hill of Čachtice".into();
    p.album.artist = "Funeral Curse".into();
    p.notes.push(crate::project::Note {
        text: "Bells on The Hill of Čachtice".into(),
        track: 1,
        ..Default::default()
    });
    let data = outgoing(&input(&p, false));
    // No names without the opt-in, not even in notes; no file names.
    for name in ["Čachtice", "Funeral Curse", "FC side"] {
        assert!(!data.text.contains(name), "{name} in {}", data.text);
    }
    assert!(data.summary.contains("no names") && data.summary.contains("no audio"));
    let named = outgoing(&input(&p, true));
    assert!(named.text.contains("Čachtice") && named.text.contains("FC side 1.wav"));
    let ex = exchange(Task::Feedback, &data.text, "too harsh");
    for (settings, why) in [
        (Settings::default(), "off"),
        (
            Settings {
                enabled: true,
                level: Level::Manual,
                ..Settings::default()
            },
            "manual",
        ),
    ] {
        let mut made = false;
        let ledger = niruai::Ledger::open(&j.dir.join("assist"));
        let r = send_with(&settings, &entry(), &ex, &ledger, || {
            made = true;
            Ok(Box::new(mock("[]")))
        });
        assert_eq!(r.unwrap_err().kind, ErrorKind::Off, "{why}");
        assert!(!made, "{why}: no adapter is made");
    }
    // On: what the model gets has no attachment and is numbers and text.
    let m = std::sync::Arc::new(mock(r#"[{"text":"{\"say\":\"ok\"}"}]"#));
    struct Shared(std::sync::Arc<MockProvider>);
    impl niruai::Client for Shared {
        fn name(&self) -> &str {
            "Mock"
        }
        fn caps(&self) -> Caps {
            self.0.caps()
        }
        fn send(&self, ex: &niruai::Exchange) -> Result<niruai::Reply, niruai::Error> {
            self.0.send(ex)
        }
    }
    let ledger = niruai::Ledger::open(&j.dir.join("assist"));
    let m2 = m.clone();
    send_with(&on(), &entry(), &ex, &ledger, move || {
        Ok(Box::new(Shared(m2)))
    })
    .unwrap();
    assert_eq!(m.attachments_seen(), (0, 0));
    let sent = m.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].needs().audio_in.eq(&false));
    // Small: numbers, not samples (the two files are 180 s of audio).
    assert!(
        sent[0].outgoing_bytes() < 64 * 1024,
        "{}",
        sent[0].outgoing_bytes()
    );
}

#[test]
fn feedback_finds_the_place_and_proposes_moves() {
    let j = job("feedback");
    let a = crate::analysis::analyze(
        &compose_track(&j.project, 0).unwrap().0,
        &compose_track(&j.project, 0).unwrap().1,
        RATE,
    );
    let (l, r, rate) = compose_track(&j.project, 0).unwrap();
    let prof = super::measure::profile(&l, &r, rate);
    let inp = Input {
        project: &j.project,
        master: &j.project.master,
        lengths: vec![110.0, 70.0],
        mixes: vec![Some(&a), None],
        masters: vec![None, None],
        profiles: vec![Some(&prof), None],
        checks: Vec::new(),
        names: false,
    };
    let data = outgoing(&inp);
    assert!(data.text.contains("\"rows\"") && data.text.contains("\"spots\""));
    assert!(data.text.contains("low_vs_modern_db"));
    let ex = exchange(
        Task::Feedback,
        &data.text,
        "the lows get boomy when the double kicks come in",
    );
    assert!(ex.system.contains("weight ("), "the settings list is there");
    let canned = r#"{"say": "From 1:42 the low band is 5 dB above the rest of track 1.",
      "cards": [{"title": "Less weight", "why": "The lows from 1:42", "commands": [{"op": "set_param", "key": "weight", "value": -15}]},
                {"title": "Target", "commands": [{"op": "set_target", "lufs": -12}]}]}"#;
    let mut ans = parse_answer(Task::Feedback, canned);
    assert!(ans.say.contains("1:42"));
    assert!(ans.cards.iter().all(|c| c.is_sound()));
    prepare(&mut ans.cards, &j.project, &j.lens, &|_: &Project, _| None);
    let mut p = j.project.clone();
    let mut deck = Deck::new(ans.cards);
    deck.apply(0, &mut p, &j.lens).unwrap();
    assert_eq!(p.master[crate::params::WEIGHT], -15.0);
    deck.skip(1);
    assert_eq!(deck.cards[1].state, State::Skipped);
    assert!(deck.apply(1, &mut p, &j.lens).is_err());
    deck.undo(&mut p);
    assert_eq!(p, j.project);
}

#[test]
fn explain_and_reply_answers() {
    // Plain text is the explanation (in the user's language).
    let a = parse_answer(
        Task::Explain,
        "PLR är skillnaden mellan topp och ljudstyrka.",
    );
    assert!(a.say.starts_with("PLR är"));
    assert!(a.cards.is_empty());
    let a = parse_answer(
        Task::Reply,
        r#"{"say":"Draft below","reply":"Hi!\n\nThe master is done: four songs, Bandcamp, vinyl and a C60."}"#,
    );
    assert!(a.reply.contains("C60"));
    let a = parse_answer(Task::Reply, "Hej! Mastern är klar.");
    assert_eq!(a.reply, "Hej! Mastern är klar.");
    for t in Task::ALL {
        let ex = exchange(t, "{}", "x");
        assert!(ex.system.contains("ONE JSON object"));
        assert_eq!(Task::parse(&t.label().to_lowercase()), Some(t));
    }
}

#[test]
fn settings_round_trip_and_default_off() {
    let d = Settings::default();
    assert!(!d.enabled && !d.active() && !d.names);
    let s = Settings {
        enabled: true,
        level: Level::Full,
        names: true,
        monthly_cap: Some(12.5),
        model_master: "Claude Code".into(),
        model_help: "Claude Haiku 5.5".into(),
    };
    assert_eq!(Settings::parse(&s.text()), s);
    assert_eq!(Settings::parse("junk\nenabled = true").level, Level::Step);
    let none = Settings {
        monthly_cap: None,
        ..s.clone()
    };
    assert_eq!(Settings::parse(&none.text()), none);
    // The shipped list reads, and has a default for mastering.
    let list = niruai::ModelList::parse(DEFAULT_MODELS).unwrap();
    assert!(list.default_for("master").is_some());
}
