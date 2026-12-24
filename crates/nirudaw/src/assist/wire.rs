//! ASSIST on the engine socket (1.6.0): `ToEngine::Assist { cmd }` and
//! `FromEngine::Assist { ev }`. The ASSIST panel and `nirudaw mcp` both
//! use these, so a card proposed by an agent program shows in the panel
//! like any other.
use super::cards::Card;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "c", rename_all = "snake_case")]
pub enum AssistCmd {
    /// Call a tool (`tools::TOOL_NAMES`) with JSON `args`; answered with
    /// `AssistEvent::Result` carrying the same `call`. `source`: who asks
    /// ("assist": the panel, "mcp": an agent program); `model`: the model
    /// entry's name, for the card.
    Tool {
        call: u64,
        name: String,
        #[serde(default)]
        args: String,
        #[serde(default)]
        source: String,
        #[serde(default)]
        model: String,
    },
    /// Send `AssistEvent::Cards`.
    Cards,
    /// Apply a pending card into the AI version (one undo step).
    Apply { card: u32 },
    /// Apply every pending card, in order (FULL).
    ApplyAll,
    /// Turn a card down.
    Dismiss { card: u32 },
    /// Back to the user's own mix: restore the version kept before the
    /// first card was applied (an undo step itself).
    UserMix,
    /// Undo an applied card: only while its step is the newest in the
    /// undo list (an older card would take newer changes with it).
    Undo { card: u32 },
    /// Back to the AI version: over USER MIX when that is the newest
    /// step (the cards follow), else the newest AI version file.
    AiMix,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "e", rename_all = "snake_case")]
pub enum AssistEvent {
    /// A tool's answer: `json` is the result (ok) or an error text (a JSON
    /// string) the model can read and correct.
    Result { call: u64, ok: bool, json: String },
    /// The cards of the open project (sent to every client when they
    /// change). `ai_mix`: the AI version being built; `user_mix`: the
    /// version file kept before it.
    Cards {
        list: Vec<Card>,
        ai_mix: Option<u32>,
        user_mix: Option<String>,
    },
}

/// What the UI keeps of ASSIST's events (`ui::conn::EngineState::assist`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inbox {
    pub cards: Vec<Card>,
    pub ai_mix: Option<u32>,
    pub user_mix: Option<String>,
    /// Tool answers not taken yet: (call, ok, json).
    pub results: Vec<(u64, bool, String)>,
}

impl Inbox {
    pub fn take(&mut self, ev: AssistEvent) {
        match ev {
            AssistEvent::Result { call, ok, json } => {
                self.results.push((call, ok, json));
                // A caller that went away leaves its answers: keep few.
                if self.results.len() > 64 {
                    self.results.remove(0);
                }
            }
            AssistEvent::Cards {
                list,
                ai_mix,
                user_mix,
            } => {
                self.cards = list;
                self.ai_mix = ai_mix;
                self.user_mix = user_mix;
            }
        }
    }

    /// The answer to `call`, once it came.
    pub fn result(&mut self, call: u64) -> Option<(bool, String)> {
        let i = self.results.iter().position(|r| r.0 == call)?;
        let (_, ok, json) = self.results.remove(i);
        Some((ok, json))
    }
}
