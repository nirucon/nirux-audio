//! The AI ASSIST page with a generated album and canned answers (no
//! model, no network): cards apply and undo as one step each, follow
//! Ctrl+Z, A/B leaves one step, MANUAL sends nothing, the request has no
//! names unless allowed and never audio.
use super::*;
use crate::lab::app::{self, App};
use crate::lab::*;
use nirumasterlab_core::params::*;
use std::time::Duration;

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

fn setup(dir: &std::path::Path) -> (Arc<App>, std::thread::JoinHandle<()>) {
    let _ = std::fs::remove_dir_all(dir);
    let project = demo_project(dir, 3, 6.0);
    let shared = new_shared();
    let (a, rx) = App::install(shared, Default::default(), 48000, String::new());
    let a2 = a.clone();
    let w = std::thread::spawn(move || app::worker(a2, rx));
    a.set_project(project);
    assert!(wait(|| a.measured(), 180), "the masters were measured");
    (a, w)
}

const CANNED: &str = r#"{"say": "Tre låtar. Titel, artist, en anteckning och lite mindre bas.",
 "cards": [
  {"title": "Title 1", "commands": [{"op": "set_track", "track": 1, "field": "title", "value": "The Hill of Čachtice"}]},
  {"title": "Artist", "commands": [{"op": "set_album", "field": "artist", "value": "Funeral Curse"}]},
  {"title": "Less weight", "why": "The lows", "commands": [{"op": "set_param", "key": "weight", "value": -20}]},
  {"title": "Bells", "commands": [{"op": "add_note", "text": "Church bells", "track": 1, "at": "0:02"}]}
 ]}"#;

#[test]
fn cards_apply_undo_and_ab_as_one_step_each() {
    let _one = TEST_APP.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("nmlab-aiview-{}", std::process::id()));
    let (a, w) = setup(&dir);
    *view() = View::default();
    view().settings = Settings {
        enabled: true,
        level: Level::Step,
        ..Settings::default()
    };
    // MANUAL sends nothing and shows nothing to send.
    view().settings.level = Level::Manual;
    view().task = Task::Feedback;
    set_scratch(FieldId::AiAsk, "too harsh");
    ask();
    assert!(view().pending.is_none() && !view().preparing);
    assert!(view().error.contains("MANUAL"));
    view().settings.level = Level::Step;

    // What would be sent: no names (not allowed), no audio, small.
    let s = view().settings.clone();
    let p = build(&a, Task::Feedback, "too harsh", &s).expect("a request");
    assert!(!p.data.text.contains("Procession"), "a demo title");
    assert!(p.data.text.contains("\"rows\""), "the rows over time");
    assert_eq!(p.ex.attachments().count(), 0);
    assert!(p.ex.outgoing_bytes() < 96 * 1024);
    assert!(p.ex.last_user().contains("too harsh"));

    // A paste: the e-mail on CLIENT BRIEF, one line in the field else.
    let shared = a.shared.clone();
    assert!(key(&KeyEvent::paste("Hej!\r\nTvå filer."), &shared));
    assert_eq!(scratch(FieldId::AiAsk), "Hej! Två filer.");
    assert!(view().brief.is_empty());
    view().task = Task::Brief;
    assert!(key(&KeyEvent::paste("Hej!\r\nTvå filer."), &shared));
    assert_eq!(view().brief, "Hej!\nTvå filer.");
    view().task = Task::Feedback;

    // The answer: four cards.
    answered(&a, Task::Feedback, CANNED);
    assert_eq!(view().cards.len(), 4);
    assert!(view().say.starts_with("Tre låtar"));
    let depth = a.state().history.depth();

    // APPLY: one step; UNDO on the card takes it back.
    apply(0);
    assert_eq!(a.state().project.tracks[0].title, "The Hill of Čachtice");
    assert_eq!(a.state().history.depth(), depth + 1);
    assert_eq!(view().cards[0].state, State::Applied);
    undo(0);
    assert_eq!(a.state().project.tracks[0].title, "Procession");
    assert_eq!(view().cards[0].state, State::Pending);
    // Ctrl+Z on an applied card: the card follows.
    apply(0);
    apply(1);
    assert_eq!(a.state().project.album.artist, "Funeral Curse");
    a.undo();
    sync_cards(&a);
    assert_eq!(view().cards[1].state, State::Pending);
    assert_eq!(view().cards[0].state, State::Applied);
    // UNDO on a card that is not the newest change says so.
    apply(1);
    undo(0);
    assert_eq!(view().cards[0].state, State::Applied);

    // A/B on the sound card: B, A, B, then APPLY keeps it as one step.
    let w0 = a.shared.get(WEIGHT);
    let d = a.state().history.depth();
    ab(2);
    assert_eq!(a.shared.get(WEIGHT), -20.0);
    assert_eq!(view().hearing, Some((2, Side::B)));
    sync_cards(&a);
    assert_eq!(
        view().cards[2].state,
        State::Pending,
        "hearing B is not applied"
    );
    ab(2);
    assert_eq!(a.shared.get(WEIGHT), w0);
    assert_eq!(view().hearing, Some((2, Side::A)));
    ab(2);
    assert_eq!(a.shared.get(WEIGHT), -20.0);
    // Both sides are in the listening log, so they are level matched.
    assert!(a
        .listen()
        .log
        .iter()
        .any(|e| e.label == "Before the AI card"));
    apply(2);
    assert_eq!(view().cards[2].state, State::Applied);
    assert_eq!(view().hearing, None);
    assert_eq!(a.state().history.depth(), d + 1);
    a.undo();
    assert_eq!(a.shared.get(WEIGHT), w0);
    a.redo();
    assert_eq!(a.shared.get(WEIGHT), -20.0);

    // SKIP, and a skipped card cannot be applied.
    skip(3);
    apply(3);
    assert_eq!(view().cards[3].state, State::Skipped);
    assert!(a.state().project.notes.is_empty());

    // FULL: APPLY ALL takes what is left (each its own step).
    answered(&a, Task::Brief, CANNED);
    assert_eq!(view().cards.len(), 8);
    let d = a.state().history.depth();
    apply_all();
    let applied = view().cards[4..]
        .iter()
        .filter(|c| c.state == State::Applied)
        .count();
    // Title 1, artist and weight are already so: no step, still applied
    // or left; the note is new.
    assert!(applied >= 1);
    assert_eq!(a.state().project.notes.len(), 1);
    assert!(a.state().history.depth() > d);
    a.quit.store(true, std::sync::atomic::Ordering::Release);
    let _ = w.join();
    *view() = View::default();
    let _ = std::fs::remove_dir_all(&dir);
}
