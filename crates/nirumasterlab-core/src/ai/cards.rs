//! Action cards: what the model proposed, as commands the user applies
//! or skips one card at a time. A card is one undo step (all its
//! commands together). Before a card is shown its times are refined by
//! the audio ([`prepare`]) and it is checked against the project as it
//! will be when the cards before it are applied (a title for track 3
//! that only exists after a split above it waits for that card).
use super::refine::{self, Kind};
use crate::command::{time_text, Command};
use crate::project::Project;
use crate::timeline::Lengths;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Pending,
    Applied,
    Skipped,
    /// It does not fit the project (the reason).
    Invalid(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub title: String,
    pub why: String,
    pub commands: Vec<Command>,
    /// What a time from the text means (an onset, a quiet point).
    pub time_kind: Option<Kind>,
    /// Each command's time as the model wrote it ("1:42"), for precision.
    pub typed: Vec<String>,
    /// How the times were refined ("1:42 -> 1:42.31: the nearest quiet
    /// point").
    pub refined: Vec<String>,
    pub state: State,
    /// It only fits once the cards before it are applied.
    pub needs_earlier: bool,
}

impl Card {
    pub fn new(
        title: String,
        why: String,
        commands: Vec<Command>,
        time_kind: Option<Kind>,
        typed: Vec<String>,
    ) -> Card {
        Card {
            title,
            why,
            commands,
            time_kind,
            typed,
            refined: Vec::new(),
            state: State::Pending,
            needs_earlier: false,
        }
    }

    /// Whether it changes the sound (A/B is offered).
    pub fn is_sound(&self) -> bool {
        self.commands.iter().any(Command::is_sound)
    }

    /// The change in words, one line per command.
    pub fn lines(&self, p: &Project) -> Vec<String> {
        self.commands.iter().map(|c| c.describe(p)).collect()
    }

    /// The undo step's name: "AI: " and the title.
    pub fn label(&self) -> String {
        format!("AI: {}", self.title)
    }

    /// Apply every command to `p` (all or nothing).
    pub fn apply(&self, p: &mut Project, lens: &Lengths) -> Result<Vec<String>, String> {
        self.apply_lens(p, lens).map(|x| x.0)
    }

    /// [`apply`](Card::apply), and the lengths after it (a split makes a
    /// track).
    pub fn apply_lens(
        &self,
        p: &mut Project,
        lens: &Lengths,
    ) -> Result<(Vec<String>, Lengths), String> {
        let mut q = p.clone();
        let mut said = Vec::new();
        let mut l = lens.clone();
        for c in &self.commands {
            let before = q.clone();
            said.push(c.apply(&mut q, &l)?);
            l = lengths_after(&l, c, &before, &q);
        }
        *p = q;
        Ok((said, l))
    }
}

/// The lengths after a command: a move moves its track's lengths (a song
/// start adds no track, so nothing else changes them). `before` is the
/// project the command was applied to (its numbers count songs).
pub fn lengths_after(lens: &Lengths, c: &Command, before: &Project, p: &Project) -> Lengths {
    let mut file = lens.file.clone();
    match c {
        Command::MoveTrack { from, to } => {
            let songs = before.songs();
            let (Some(a), Some(b)) = (songs.get(from - 1), songs.get(to - 1)) else {
                return lens.clone();
            };
            if a.0 < file.len() && b.0 < file.len() {
                let f = file.remove(a.0);
                file.insert(b.0, f);
            }
        }
        _ => return lens.clone(),
    }
    Lengths::from_files(p, file)
}

/// The audio of a track of a project (for refining times).
pub type AudioOf<'a> = dyn Fn(&Project, usize) -> Option<(Vec<f32>, Vec<f32>, u32)> + 'a;

/// Refine the cards' times by the audio and check each against the
/// project as the cards before it leave it (in order, as APPLY ALL does).
pub fn prepare(cards: &mut [Card], project: &Project, lens: &Lengths, audio: &AudioOf) {
    let mut sim = project.clone();
    let mut l = lens.clone();
    for card in cards.iter_mut() {
        for (k, c) in card.commands.iter_mut().enumerate() {
            let Command::AddMarker { track, at, .. } = c else {
                continue;
            };
            // The song's track and where the song starts in it: the
            // audio is the track's, the time the song's.
            let Some(&(ti, song)) = sim.songs().get(track.wrapping_sub(1)) else {
                continue;
            };
            let base = crate::command::song_base(&sim, ti, song);
            let typed = card.typed.get(k).cloned().unwrap_or_default();
            let kind = if refine::is_precise(&typed) {
                Kind::Exact
            } else {
                card.time_kind.unwrap_or(Kind::Quiet)
            };
            if kind == Kind::Exact {
                continue;
            }
            if let Some((a, b, rate)) = audio(&sim, ti) {
                let r = refine::refine(&a, &b, rate, base + *at, kind);
                let got = (r.at - base).max(0.0);
                if (got - *at).abs() >= 0.005 {
                    card.refined.push(format!(
                        "{} -> {}: {}",
                        time_text(*at),
                        time_text(got),
                        r.why
                    ));
                    *at = (got * 1000.0).round() / 1000.0;
                } else {
                    card.refined.push(format!("{}: {}", time_text(*at), r.why));
                }
            }
        }
        let alone = card
            .commands
            .iter()
            .try_for_each(|c| c.check(project).map(|_| ()));
        match card.apply_lens(&mut sim, &l) {
            Ok((_, after)) => {
                card.needs_earlier = alone.is_err();
                l = after;
            }
            Err(e) => card.state = State::Invalid(e),
        }
    }
}

/// The cards with their undo: for code that has no history of its own
/// (tests, scripts). The app keeps its own history (one step a card).
#[derive(Clone, Debug, Default)]
pub struct Deck {
    pub cards: Vec<Card>,
    /// (card, the project before it) for each applied card, newest last.
    undo: Vec<(usize, Project)>,
}

impl Deck {
    pub fn new(cards: Vec<Card>) -> Deck {
        Deck {
            cards,
            undo: Vec::new(),
        }
    }

    /// Apply card `k` (pending only): one step. Returns the lengths after.
    pub fn apply(&mut self, k: usize, p: &mut Project, lens: &Lengths) -> Result<Lengths, String> {
        let c = self.cards.get(k).ok_or("no such card")?;
        if c.state != State::Pending {
            return Err("the card is not pending".into());
        }
        let before = p.clone();
        let (_, l) = c.apply_lens(p, lens)?;
        self.undo.push((k, before));
        self.cards[k].state = State::Applied;
        Ok(l)
    }

    pub fn skip(&mut self, k: usize) {
        if let Some(c) = self.cards.get_mut(k) {
            if c.state == State::Pending {
                c.state = State::Skipped;
            }
        }
    }

    /// Take the newest applied card back (it is pending again).
    pub fn undo(&mut self, p: &mut Project) -> Option<usize> {
        let (k, before) = self.undo.pop()?;
        *p = before;
        self.cards[k].state = State::Pending;
        Some(k)
    }

    /// Apply every pending card in order; the ones that fail are marked.
    pub fn apply_all(&mut self, p: &mut Project, lens: &Lengths) -> usize {
        let mut l = lens.clone();
        let mut n = 0;
        for k in 0..self.cards.len() {
            if self.cards[k].state != State::Pending {
                continue;
            }
            match self.apply(k, p, &l) {
                Ok(after) => {
                    n += 1;
                    l = after;
                }
                Err(e) => self.cards[k].state = State::Invalid(e),
            }
        }
        n
    }
}
