//! The four things AI ASSIST does, each one request and one answer:
//!
//! - CLIENT BRIEF: a pasted e-mail becomes a proposed job (order, titles,
//!   artist and album, deliverables, song starts inside files, special requests).
//! - FEEDBACK: plain feedback ("the lows get boomy when the double kicks
//!   come in") becomes the places it means and moves to fix them.
//! - EXPLAIN: reports, warnings and settings in plain words.
//! - REPLY: a draft reply to the client.
//!
//! The model answers with one JSON object (`say`, `cards`, `reply`);
//! [`parse_answer`] reads it, tolerant of text around it, and every
//! command in it is read by the command layer (unknown ones are dropped
//! with a line saying so). Nothing is applied here.
use super::cards::Card;
use crate::command::{Command, ALBUM_FIELDS, FORMATS, TRACK_FIELDS, TRACK_NUMBERS};
use crate::params::PARAMS;
use niruai::json::{self, Value};
use niruai::Exchange;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Brief,
    Feedback,
    Explain,
    Reply,
}

impl Task {
    pub const ALL: [Task; 4] = [Task::Brief, Task::Feedback, Task::Explain, Task::Reply];

    pub fn label(self) -> &'static str {
        match self {
            Task::Brief => "CLIENT BRIEF",
            Task::Feedback => "FEEDBACK",
            Task::Explain => "EXPLAIN",
            Task::Reply => "REPLY",
        }
    }

    /// The model list task: explanations go to the help model.
    pub fn model_task(self) -> &'static str {
        match self {
            Task::Explain => "help",
            _ => "master",
        }
    }

    /// What the input asks for, as a hint in the empty field.
    pub fn hint(self) -> &'static str {
        match self {
            Task::Brief => "Paste the client's e-mail (Ctrl+V or PASTE)",
            Task::Feedback => {
                "What do you hear? (\"the lows get boomy when the double kicks come in\")"
            }
            Task::Explain => "What should be explained? (\"what does PLR mean\", \"the CD check\")",
            Task::Reply => "Anything to say in the reply? (optional)",
        }
    }

    pub fn parse(s: &str) -> Option<Task> {
        match s.trim().to_ascii_lowercase().as_str() {
            "brief" | "client brief" | "client_brief" => Some(Task::Brief),
            "feedback" => Some(Task::Feedback),
            "explain" => Some(Task::Explain),
            "reply" => Some(Task::Reply),
            _ => None,
        }
    }
}

/// The settings a card may change, for the model: key, range, what it is.
pub fn settable() -> String {
    let mut o = String::new();
    for (i, p) in PARAMS.iter().enumerate() {
        if p.keep || crate::params::is_listening(i) {
            continue;
        }
        o.push_str(&format!("{} ({} to {}): {}\n", p.key, p.min, p.max, p.help));
    }
    o
}

const ANSWER: &str = "Answer with ONE JSON object and nothing else:
{\"say\": \"...\", \"cards\": [{\"title\": \"...\", \"why\": \"...\", \"time_kind\": \"onset|quiet|exact\", \"commands\": [{\"op\": ...}]}], \"reply\": \"\"}
- say: a short answer in the user's language (Swedish if the user wrote Swedish, else English). Plain words, no markdown.
- cards: changes you propose. The user applies or skips each card; nothing changes without OK. One card per thing the user may want on its own. Cards are applied in order.
- time_kind: only on a card whose time comes from the user's text: onset (a count-in, a hit, where something starts), quiet (a break, a gap) or exact (a time given to the millisecond).
- Never propose deleting files. Keep the user's spelling and letters exactly (for example Č, ä, ø).";

/// The commands in words, for the model and the MCP `change` tool.
pub fn commands_text() -> String {
    format!(
        "Commands (tracks are numbered from 1 as the album counts songs: a song that starts inside a file is a track; times are \"m:ss.mmm\" into the track):
{{\"op\":\"set_album\",\"field\":F,\"value\":\"...\"}} F one of {}
{{\"op\":\"set_track\",\"track\":N,\"field\":F,\"value\":\"...\"}} F one of {} or a number: {}
{{\"op\":\"move_track\",\"from\":N,\"to\":M}}
{{\"op\":\"add_marker\",\"track\":N,\"at\":\"1:42.477\",\"title\":\"...\"}} a file holding several songs: a new song starts there (a song start; the file is mastered as one piece and cut on the sample). The rest of track N becomes track N+1 (with the title when given) and the tracks after it move up one
{{\"op\":\"set_style\",\"style\":\"Black Metal\"}} a style by name
{{\"op\":\"set_target\",\"lufs\":-11}} or {{\"op\":\"set_target\",\"word\":\"Dynamic|Balanced|Loud\"}}
{{\"op\":\"set_param\",\"key\":K,\"value\":X}} a setting below (the macros are loudness, weight, warmth, air, glue, width, clarity, tape)
{{\"op\":\"set_deliverables\",\"formats\":[...],\"vinyl_size\":12,\"vinyl_rpm\":33,\"tape_kind\":\"C60\"}} formats from {}
{{\"op\":\"add_note\",\"text\":\"...\",\"track\":N,\"at\":\"0:24\"}} a note for the job (track and at optional)",
        ALBUM_FIELDS.join(", "),
        TRACK_FIELDS.join(", "),
        TRACK_NUMBERS
            .iter()
            .map(|x| x.0)
            .collect::<Vec<_>>()
            .join(", "),
        FORMATS.join(", "),
    )
}

/// The system text for a task.
pub fn system(task: Task) -> String {
    let what = match task {
        Task::Brief => "The user pasted a client's e-mail about a mastering job. Propose the job as cards:
- the track order and each track's title (one card per title), the artist and the album title;
- the deliverables (Bandcamp, vinyl, cassette, CD and so on) as one set_deliverables card;
- song starts: when a file holds several songs (the e-mail says where one ends), an add_marker card at that time. Put the add_marker cards FIRST and from the LAST track to the first, so the track numbers before each stay the same; then number the titles as the tracks will be after every song start;
- special requests (\"add church bells at 0:24\") as add_note cards with the track and time; when it needs recording or sound design, say in why that it is a NIRUDAW round trip (open the track in NIRUDAW, add it there, send it back);
- a style or target only when the e-mail asks for one.
Use the track list and times in the data: \"seconds\" is each file's length, \"same_file_as_track\" marks tracks from one file, \"songs_inside\" lists the songs that already start inside a file (with their track numbers).",
        Task::Feedback => "The user tells you what they hear. First find where in the music it is: the rows (each track's level and band levels over time) and spots (places that stand out) in the data. Say when (\"2:10 to 2:40 in track 3: the low band is 4 dB above the rest of the song\"). Then propose small moves as cards: set_param on the macros or the dynamic EQ, multiband and de-esser settings, or set_target. One move per card, small steps (a macro by 10 to 20, a gain by 1 to 2 dB).",
        Task::Explain => "Explain what the user asks about (a report, a warning, a check, a setting, a word) in plain words for a musician, using the project's numbers when they help. Put the explanation in say. No cards unless the user asks for a change.",
        Task::Reply => "Draft a reply to the client from the person mastering: what was done (the style, the loudness, the deliverables, the songs that start inside a file, the notes), what to listen for, and the versions. Put the draft in reply as plain text (no markdown), in the language the client wrote (the user's text has the e-mail when there is one), friendly and short. No cards.",
    };
    let mut o = format!(
        "You are AI ASSIST in NIRUMASTERLAB, an app for mastering albums. You get the project as JSON numbers (never audio) and the user's text.\n\n{what}\n\n{ANSWER}\n\n{}",
        commands_text()
    );
    if task == Task::Feedback {
        o.push_str("\n\nSettings for set_param:\n");
        o.push_str(&settable());
    }
    o
}

/// The request: the system text, the project data and the user's text.
pub fn exchange(task: Task, data: &str, user_text: &str) -> Exchange {
    let mut ex = Exchange::new(task.model_task(), &system(task));
    ex.budget.max_output_tokens = 4000;
    let what = match task {
        Task::Brief => "The client's e-mail",
        Task::Feedback => "What I hear",
        Task::Explain => "Explain",
        Task::Reply => "For the reply",
    };
    ex.user(&format!(
        "Project data:\n{data}\n\n{what}:\n{}",
        if user_text.trim().is_empty() {
            "(nothing)"
        } else {
            user_text.trim()
        }
    ))
}

/// A read answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub say: String,
    pub cards: Vec<Card>,
    pub reply: String,
    /// What could not be read (a command the app does not know).
    pub dropped: Vec<String>,
}

/// The JSON object in a model's answer: a ```json block, or the first
/// `{` that reads as an object.
pub fn find_object(text: &str) -> Option<Value> {
    if let Some(p) = text.find("```") {
        let rest = &text[p + 3..];
        let rest = rest.strip_prefix("json").unwrap_or(rest);
        if let Some(e) = rest.find("```") {
            if let Ok(v) = json::parse(rest[..e].trim()) {
                return Some(v);
            }
        }
    }
    for (i, _) in text.match_indices('{') {
        if let Ok((v, _)) = json::parse_prefix(&text[i..]) {
            if matches!(v, Value::Obj(_)) {
                return Some(v);
            }
        }
    }
    None
}

/// Read an answer. Plain text without JSON is taken as `say` (an
/// explanation), or as the reply for REPLY.
pub fn parse_answer(task: Task, text: &str) -> Answer {
    let Some(v) = find_object(text) else {
        let t = text.trim().to_string();
        return if task == Task::Reply {
            Answer {
                reply: t,
                ..Default::default()
            }
        } else {
            Answer {
                say: t,
                ..Default::default()
            }
        };
    };
    let get = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let mut a = Answer {
        say: get("say"),
        reply: get("reply"),
        ..Default::default()
    };
    for (k, c) in v
        .get("cards")
        .and_then(Value::as_arr)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let mut cmds = Vec::new();
        let mut times = Vec::new();
        let list = c.get("commands").cloned().unwrap_or_else(|| {
            // A card that is itself one command.
            if c.get("op").is_some() {
                Value::Arr(vec![c.clone()])
            } else {
                Value::Arr(Vec::new())
            }
        });
        for raw in list.as_arr().unwrap_or(&[]) {
            match Command::from_json(raw) {
                Ok(cmd) => {
                    let typed = raw
                        .get("at")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    times.push(typed);
                    cmds.push(cmd);
                }
                Err(e) => a.dropped.push(format!("card {}: {e}", k + 1)),
            }
        }
        if cmds.is_empty() {
            continue;
        }
        let title = c
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        a.cards.push(Card::new(
            if title.is_empty() {
                format!("Card {}", a.cards.len() + 1)
            } else {
                title
            },
            c.get("why")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            cmds,
            c.get("time_kind")
                .and_then(Value::as_str)
                .map(super::refine::Kind::parse),
            times,
        ));
    }
    if a.say.is_empty() && a.reply.is_empty() && a.cards.is_empty() {
        a.say = text.trim().to_string();
    }
    a
}
