//! The Help page (F1 or ?): how to master an album in five steps, the
//! words explained (a glossary), and every key grouped by task. F1 or ?
//! over a control whose meaning is in the glossary opens its entry (a
//! knob through the kit's `hover_param`, a control on the app's own
//! displays through the help line under the mouse).
use crate::lab::summary::wrap;
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, ink, txt, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::params::*;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const ID_HELP: u32 = 22;

const SECTION: u32 = 1;
const ENTRY: u32 = 2;

pub const GUIDE: usize = 0;
pub const GLOSSARY: usize = 1;
pub const KEYS: usize = 2;
const SECTIONS: [&str; 3] = [
    "MASTER AN ALBUM IN 5 STEPS",
    "WORDS EXPLAINED",
    "KEYS AND MOUSE",
];

static SHOWN: AtomicUsize = AtomicUsize::new(GUIDE);
/// The glossary entry lit (usize::MAX: none).
static PICKED: AtomicUsize = AtomicUsize::new(usize::MAX);

/// The five steps, each a title and a few plain sentences.
pub const STEPS: &[(&str, &str)] = &[
    (
        "1 Files",
        "On the Start page, drop the mixes (24-bit or 32-bit float WAV, no limiter on the master bus, peaks around -3 dBFS) or their folder on the window, or press ADD FILES. Each shows as a song with its length and a check of what came in.",
    ),
    (
        "2 What is it",
        "Single, EP or album (AUTO counts as the stores do), the artist, title, year and genre, and where it goes: tick Bandcamp, streaming, CD, 12-inch or 7-inch vinyl, cassette. The files for each are made; the Deliver page has every detail.",
    ),
    (
        "3 Tracks and joins",
        "The order (UP, DN), the titles (click to type) and how each song joins the one before: a gap, no gap or a crossfade. A file holding several songs gets a marker where each starts.",
    ),
    (
        "4 Sound",
        "The style the mixes suggest plays at once (* marks it); [ and ] try the others, 1 2 3 set how loud. WHAT BOTHERS YOU? Tick it in plain words (too boomy, harsh, thin...) and A/B without and with at the same loudness. The Master page has every knob.",
    ),
    (
        "5 Deliver",
        "What will be made, the checks in plain words with a FIX button where one helps, and RENDER (Ctrl+R): the folder opens when it is done. Every render is kept as a version (v1, v2...) with a note; GO BACK to one, or compare two level matched. PACKAGE makes MP3 previews, a summary and a feedback sheet for the client; READ THE CLIENT'S FEEDBACK puts their comments on the timeline.",
    ),
];

/// A glossary entry: the term, its explanation, and words in a control's
/// help line that point at it (lower case).
pub struct Entry {
    pub term: &'static str,
    pub text: &'static str,
    pub words: &'static [&'static str],
}

pub const GLOSSARY_ENTRIES: &[Entry] = &[
    Entry {
        term: "Song start (track marker)",
        text: "Where a new song starts inside one mix file that holds more than one (Shift+M or SONG START on the Timeline). The file is mastered as one piece, with no restart or level jump at the join; the songs are cut from it only when the files are written: their own numbers, titles and ISRCs, digital files that join gaplessly to the sample, CD tracks on the nearest CD frame, and vinyl and tape sides that keep the file whole. BEFORE THE ATTACK puts it 10 ms before the first clear hit (a count-in); J plays across the join.",
        words: &["song start", "track marker"],
    },
    Entry {
        term: "LUFS",
        text: "Loudness Units relative to Full Scale: how loud a song sounds on average, measured as streaming services and broadcasters do (ITU BS.1770). -9 LUFS is louder than -14 LUFS. The loudness target and the meters use it.",
        words: &["lufs", "loudness", "target"],
    },
    Entry {
        term: "LU",
        text: "Loudness Unit: one step on the LUFS scale, the same size as a decibel. \"3 LU louder\" means 3 dB louder in loudness.",
        words: &[" lu ", " lu)", " lu,", "spread"],
    },
    Entry {
        term: "True peak",
        text: "The highest level the waveform reaches between the samples, as a player's converter rebuilds it. Plain sample peaks can miss it, and codecs and cheap players can clip above 0 dBTP.",
        words: &["true peak", "ceiling"],
    },
    Entry {
        term: "dBTP",
        text: "Decibels true peak: the true peak against full scale. A ceiling of -1 dBTP keeps the highest true peak 1 dB under clipping, the usual rule for streaming.",
        words: &["dbtp"],
    },
    Entry {
        term: "PLR (peak to loudness)",
        text: "Peak to loudness ratio: the true peak minus the loudness, in dB. 12 dB or more keeps the punch; under about 8 dB the master is very dense and squashed.",
        words: &["plr", "peak to loudness"],
    },
    Entry {
        term: "LRA (loudness range)",
        text: "How far the loudness moves between the quiet and loud parts of a song, in LU. Ambient and classical often have 10 LU or more, dense metal 3 to 5.",
        words: &["lra", "loudness range"],
    },
    Entry {
        term: "Crest factor",
        text: "The peak level minus the average (RMS) level, in dB: how spiky the sound is. Limiting and clipping lower it.",
        words: &["crest"],
    },
    Entry {
        term: "Dither",
        text: "Very quiet noise added when the word length is cut (24 to 16 bits for CD), so the quietest details fade away smoothly instead of turning into distortion. Only at the very last step.",
        words: &["dither"],
    },
    Entry {
        term: "Noise shaping",
        text: "Dither whose noise is moved up to where the ear hears it least, so it sounds quieter. Used once, at the final 16-bit step.",
        words: &["noise shaping", "shaped"],
    },
    Entry {
        term: "M/S (mid and side)",
        text: "Mid is what both speakers share (the centre), side is the difference between them (the width). Width, Side air and Mono below work on mid and side.",
        words: &["mid/side", "m/s", "side", "width", "mono", "stereo"],
    },
    Entry {
        term: "ISRC",
        text: "International Standard Recording Code: a 12-character code per recording (CC-XXX-YY-NNNNN) from your national ISRC agency or distributor. It goes into the files, the DDP and the CD.",
        words: &["isrc"],
    },
    Entry {
        term: "UPC / EAN",
        text: "The barcode number of the release (12 or 13 digits). Distributors and CD plants ask for it; it goes into the DDP as the disc's catalogue number.",
        words: &["upc", "ean", "barcode", "catalog"],
    },
    Entry {
        term: "DDP",
        text: "Disc Description Protocol: the folder a CD plant presses from, an image of the whole disc with its track starts, ISRCs and CD-Text, and a checksum. Safer than a burnt CD-R.",
        words: &["ddp"],
    },
    Entry {
        term: "CD-Text",
        text: "The album, artist and song titles written on the CD itself, shown by players that read it.",
        words: &["cd-text", "cd text"],
    },
    Entry {
        term: "PQ sheet",
        text: "The list of a CD's track starts, lengths, pauses and ISRCs. The plant checks the disc against it. NIRUMASTERLAB writes it with the plant papers.",
        words: &["pq sheet", "pq"],
    },
    Entry {
        term: "Pregap",
        text: "The pause before a track starts on a CD (index 0). Usually 2 seconds before track 1; songs that run into each other have none.",
        words: &["pregap", "index", "gap"],
    },
    Entry {
        term: "AI ASSIST",
        text: "Optional AI help (Ctrl+Alt+A), off until you turn it on. Paste a client's e-mail and get the job as action cards (titles, order, split points moved to the audio's nearest onset or gap, deliverables, notes); say what you hear and get the places and the moves; ask what a check means; draft a reply. WHAT WILL BE SENT shows every request first: numbers and your text, never audio. Every card is one undo step.",
        words: &["ai assist", "action card", "what will be sent", "client's e-mail"],
    },
    Entry {
        term: "MCP",
        text: "Model Context Protocol: how an agent program (Claude Code, OpenCode) uses an app's tools. nirumasterlab mcp lets one run a whole job without the window: claude mcp add nirumasterlab -- nirumasterlab mcp. It never deletes files and writes only the project and its deliverables.",
        words: &["mcp", "agent"],
    },
    Entry {
        term: "Codec",
        text: "The method that makes a file smaller (MP3, AAC, Opus). It leaves out what it expects you not to hear and can raise the peaks, so the codec check measures the true peak after encoding.",
        words: &["codec", "mp3", "aac", "opus"],
    },
    Entry {
        term: "Normalisation",
        text: "Streaming services turn loud songs down (and some turn quiet ones up) to about the same loudness: Spotify and YouTube about -14 LUFS, Apple Music -16. A master far louder only gets turned down and loses punch.",
        words: &["normalis", "normaliz", "platform", "streaming"],
    },
    Entry {
        term: "Limiter push (Drive)",
        text: "How hard the master is pushed into the limiter, on top of what the loudness target already sets. More push is louder and denser; the limiter keeps the ceiling.",
        words: &["drive", "push", "limiter"],
    },
    Entry {
        term: "Streaming check (ADM style)",
        text: "An AAC round trip like Apple's Digital Masters check: the master is encoded and decoded again, and the true peak and clipping after it are reported per song.",
        words: &["adm", "apple digital", "round trip"],
    },
    Entry {
        term: "Between songs (track or album level)",
        text: "Even (track level): every song is set to the loudness target. Keep the album's dynamics (album level): the loudest song lands on the target and the others keep their distance to it, so a quiet interlude stays quiet.",
        words: &["between songs", "album level", "track level", "level match", "album's dynamics"],
    },
    // 0.15: listening, the detail layer, codecs and streaming.
    Entry {
        term: "Level matched",
        text: "Two sounds compared at the same loudness: the louder one is turned down to the quieter, in the monitor only (never in a render). Louder almost always sounds better at first, so this is how a fair choice is made.",
        words: &["level matched", "same loudness", "compensated"],
    },
    Entry {
        term: "Delta",
        text: "Hold D: only what the master adds or takes away, the mix brought to the master's level and subtracted. Silence means the mastering changes nothing there; harsh or pumping sounds show what to turn down.",
        words: &["delta", "only what the master changes"],
    },
    Entry {
        term: "Loop",
        text: "The part of a song played over and over while you decide (L). It starts on the loudest 15 seconds; drag the position bar to choose your own range, kept per track in the project.",
        words: &["loop", "loudest 15"],
    },
    Entry {
        term: "Variants",
        text: "Up to four complete sounds kept side by side (Alt+1 to Alt+4), each the master and every track's settings. MAKE 3 VARIANTS fills them from the mixes; they play level matched to each other.",
        words: &["variant"],
    },
    Entry {
        term: "Blind compare",
        text: "The candidates' names are hidden behind letters in a shuffled order, so you choose by ear alone. REVEAL shows which letter was which. Star (F) the ones you like and compare them with C.",
        words: &["blind", "shuffled order", "reveal", "starred"],
    },
    Entry {
        term: "Band solo",
        text: "Hear only the part of the sound one band works on (an EQ band, a multiband band, the mid or side region) while the master plays. Listening only: it is never rendered, saved or measured.",
        words: &["solo", "soloed", "hear only the", "shelf works on", "de-esser works on"],
    },
    Entry {
        term: "Stage on/off (bypass)",
        text: "Every stage of the chain has its own ON switch on the Advanced page, so you can hear what one stage does by turning it off. A stage switched off is skipped in the render too.",
        words: &["stage on", "every stage", "switched off", "is skipped"],
    },
    Entry {
        term: "Multiband",
        text: "A compressor split into low, mid and high bands that each hold their own peaks. Threshold, ratio, attack and release per band; at the far left they follow Amount (Auto).",
        words: &["multiband", "band's level", "per band"],
    },
    Entry {
        term: "Look-ahead",
        text: "How far ahead the limiter sees the peaks coming. Longer is cleaner and more transparent; shorter lets the first moment of a hit through, punchier with a little more grit.",
        words: &["look-ahead", "lookahead"],
    },
    Entry {
        term: "Limiter character",
        text: "How the limiter catches peaks: clean and transparent, or with more colour and density. The ceiling is the same in every character.",
        words: &["limiter character", "catches peaks"],
    },
    Entry {
        term: "Punch",
        text: "Lifts the attack of each hit (drums, picked notes) after the glue, so a dense master keeps its impact. 0 turns it off; the speed sets how long the lifted attack lasts.",
        words: &["punch", "lifted attack"],
    },
    Entry {
        term: "Restore",
        text: "A repair for a mix that was limited or clipped too hard before mastering: flattened peaks are rebuilt (declip) and the attacks lifted again. Offered as a FIX on the Ready page; per clip on the Timeline.",
        words: &["restore", "over-limited", "declip"],
    },
    Entry {
        term: "Problem spots",
        text: "Places in the mixes that need a mastering decision, found against each song's own balance: lows piling up (double kicks getting boomy), a harsh top, sharp S sounds, out of phase moments, level jumps, quiet passages a limiter would pump, clipping. On the Ready page (Problem spots): PLAY loops the place, B compares before and after at equal loudness, FIX works only at that place (the rest of the song stays as it was) and UNDO takes it away; both are one step. The places are amber marks on the Timeline's scan lane, and the reports list them with their times.",
        words: &["problem spot", "only at those places", "only where it is", "only here", "where it happens"],
    },
    Entry {
        term: "Codec listening",
        text: "The loop encoded and decoded with a real encoder (MP3, AAC, Opus) and played in place of the master, sample aligned. X switches between codec and master at once, Shift+X plays only what the codec changes. On the Deliver page.",
        words: &["listen through", "hear it as", "what the codec changes", "codec's difference", "as a codec"],
    },
    Entry {
        term: "Streaming preview",
        text: "Hear the master at the level a platform plays it: its loudness measured offline and turned down (or up) as the platform does, per track or for the album. \"Spotify turns this down by 4.2 dB\" is that gain.",
        words: &["streaming preview", "platform's level", "turns this down", "album at one gain"],
    },
    Entry {
        term: "Version (v1, v2)",
        text: "Every setting of a job as it was at a render (or when you press KEEP AS A VERSION NOW), with a note of what changed. GO BACK puts every setting back as it was; HEAR and COMPARE A/B play two versions' sound at the same loudness. They are kept in the project file.",
        words: &["version"],
    },
    Entry {
        term: "Client package",
        text: "A folder and a .zip to send to the band or label: MP3 previews (320 kbit/s or V0) with plain ASCII names, Summary.txt and Summary.pdf (the songs, their times, the loudness and what each streaming platform does with it, what to listen for, the version notes) and Feedback.txt, a sheet for comments with times.",
        words: &["client package"],
    },
    Entry {
        term: "Feedback sheet",
        text: "Feedback.txt in the client package: one comment per line under each song, with a time (1:42 too loud) or a range (0:24-0:31 bells too quiet). READ THE CLIENT'S FEEDBACK turns the lines into notes at those times: flags on the Timeline and a list on Start's DELIVER step.",
        words: &["feedback", "the note"],
    },
    Entry {
        term: "What bothers you",
        text: "Plain complaints on Start's SOUND step. Each moves the macros a little from the sound before the first tick: too boomy takes Weight down, muddy adds Clarity, thin adds Weight, harsh adds Clarity and takes some Air, dull adds Air, sharp S sounds raise the de-esser, quiet or squashed move the target 2 LU, wide or narrow move Width. A and B compare without and with them at the same loudness.",
        words: &["bothers", "the fixes"],
    },
    Entry {
        term: "Spectrogram",
        text: "The spectrum over time: low notes at the bottom, high at the top, brighter where there is more energy. Shows a ringing note, a hiss or a sudden bright spot that a moment's spectrum hides.",
        words: &["spectrogram"],
    },
    Entry {
        term: "Vectorscope",
        text: "The stereo picture as a shape: a vertical line is mono, a wide cloud is wide stereo, a horizontal shape means the channels cancel. The correlation meter under it should stay above zero.",
        words: &["vectorscope", "correlation"],
    },
    Entry {
        term: "PSR (peak to short-term)",
        text: "Peak to short-term loudness ratio: the true peak minus the 3-second loudness, moment by moment. It shows where a song is squashed (low PSR) while PLR is one number for the whole song.",
        words: &["psr", "peak to short-term"],
    },
];

/// The keys, grouped by task.
pub const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "PLAY AND COMPARE",
        &[
            ("Space", "Play or stop"),
            ("B", "Before or after, at equal loudness"),
            ("Shift+B", "Leave before/after (the master as it is)"),
            ("R", "The reference track, level matched"),
            ("Shift+R / Alt+R", "The next / the reference before"),
            ("Home", "To the start of the album"),
        ],
    ),
    (
        "PAGES",
        &[
            ("Ctrl+1", "Start"),
            ("Ctrl+2", "Album"),
            ("Ctrl+3", "Timeline"),
            ("Ctrl+4", "Master"),
            ("Ctrl+5", "Ready"),
            ("Ctrl+6", "Deliver"),
            ("Ctrl+7", "Advanced (Bands, Output: its row)"),
            ("Ctrl+8", "Tonal"),
            ("Ctrl+9", "Inserts"),
            ("F1 or ?", "Help; over a control: what its word means"),
            ("Escape", "Close the MORE menu or the help"),
        ],
    ),
    (
        "PROJECT AND UNDO",
        &[
            ("Ctrl+Z / Ctrl+Y", "Undo / redo (also Ctrl+Shift+Z)"),
            ("Ctrl+S", "Save the project"),
            ("Ctrl+O / Ctrl+N", "Open / new project"),
            ("Ctrl+R", "Render every deliverable"),
            ("Drop files", "Mixes or a folder from a file manager"),
        ],
    ),
    (
        "LISTENING (HEARD AT ONCE, LEVEL MATCHED)",
        &[
            ("L", "Loop the loudest 15 s (Timeline: Shift+L)"),
            ("Drag the position bar", "Loop that range (kept per track)"),
            ("[ / ]", "The style before / after (same target)"),
            ("1 / 2 / 3", "Dynamic / Balanced / Loud"),
            ("Alt+1 ... Alt+4", "Variant 1 to 4"),
            ("P", "Listen through all styles in turn"),
            ("F", "Star what plays"),
            ("C", "Compare the starred (Deliver: next codec)"),
            ("Hold D", "Delta: only what the master changes"),
            ("Hold O", "The original mix, level matched"),
        ],
    ),
    (
        "CODEC (ON THE DELIVER PAGE)",
        &[
            ("C", "Next codec: MP3 320, MP3 128, AAC, Opus"),
            ("Shift+C", "Codec off: the master again"),
            ("X", "The codec or the master, at once"),
            ("Shift+X", "Only what the codec changes"),
        ],
    ),
    (
        "DETAIL (MOUSE)",
        &[
            ("Click a band's SOLO", "Hear only that band; never rendered"),
            ("Click BANDS / OUTPUT", "Advanced's row: EQ curve, dither"),
            ("Click LIVE ANALYSIS", "Master: spectrum, vectorscope, PSR"),
        ],
    ),
    (
        "AI ASSIST (OPTIONAL, OFF UNTIL TURNED ON)",
        &[
            ("Ctrl+Alt+A", "AI ASSIST (again: back to the page before)"),
            (
                "Ctrl+V (AI ASSIST)",
                "Paste the client's e-mail (CLIENT BRIEF)",
            ),
            (
                "Ctrl+Enter",
                "Send what WHAT WILL BE SENT shows (Escape: send nothing)",
            ),
        ],
    ),
    (
        "TEXT FIELDS",
        &[
            ("Click", "Edit in place; Shift+click selects"),
            ("Tab / Shift+Tab", "Next / previous field"),
            ("Enter / Escape", "Keep / undo the typing"),
            ("Ctrl+A, C, X, V", "Select all, copy, cut, paste"),
            ("Middle click", "Paste the selection (X primary)"),
            ("Wheel on a number", "Change it (Shift: finer)"),
        ],
    ),
    (
        "THE FIVE STEPS (START PAGE)",
        &[
            ("Alt+Right / Alt+Left", "The next step / the step before"),
            ("Page Down / Page Up", "The next step / the step before"),
            ("Tab or Down", "The next control (a ring shows it)"),
            ("Shift+Tab or Up", "The control before"),
            (
                "Enter (Start)",
                "Press it, or type in a field; with none, NEXT",
            ),
        ],
    ),
    (
        "ALBUM",
        &[
            ("Up / Down", "Select a track"),
            ("Enter", "Play from the selected track"),
            ("Delete", "Remove the selected track"),
            (
                "J",
                "Hear the join after the selected track (5 s each side)",
            ),
            ("Ctrl+C / Ctrl+V", "Copy / paste track settings"),
        ],
    ),
    (
        "TIMELINE",
        &[
            ("Home / End", "Playhead to the start / end"),
            ("Left / Right", "Nudge the selected clip (Shift: 1 s)"),
            ("Up / Down", "Previous / next clip"),
            ("S", "Split at the playhead"),
            ("M", "CD index mark at the playhead"),
            ("T", "Track start (index 1) at the playhead"),
            ("Shift+M", "Song start (track marker) at the playhead"),
            ("J", "Hear the join: 5 s before and after it"),
            (
                "Delete",
                "Delete the selected song start, else join the clip back",
            ),
            ("+ / -", "Zoom in / out; 0: the whole album"),
            ("G", "Snap on or off (CD frames, edges, grid)"),
            ("L", "Play the selected range (loop off)"),
            ("Ctrl+C / Ctrl+V", "Copy / paste settings"),
        ],
    ),
    (
        "TIMELINE MOUSE",
        &[
            ("Click the ruler", "Move the playhead; double: play"),
            ("Drag the ruler", "Select a range"),
            ("Drag a clip", "Move it and what follows (ripple)"),
            ("Drag out of the lane", "Up or down, then drop: reorder"),
            ("Drag a clip's edge", "Trim; the audio stays in place"),
            ("Drag a corner handle", "Fade in or out"),
            ("Drag the gain line", "Clip gain (Shift: fine)"),
            ("Drag a marker", "CD start, pregap or index mark"),
            ("Drag a triangle", "Move a song start (or its label)"),
            ("Wheel / Shift+wheel", "Scroll / zoom"),
        ],
    ),
];

/// The page keys as listed (for the test that they match the tabs).
pub fn page_keys() -> Vec<(String, String)> {
    SHORTCUTS
        .iter()
        .filter(|g| g.0 == "PAGES")
        .flat_map(|g| g.1.iter().map(|(k, w)| (k.to_string(), w.to_string())))
        .collect()
}

/// The glossary entry a help line or a parameter points at.
pub fn entry_for_text(text: &str) -> Option<usize> {
    let t = format!(" {} ", text.to_lowercase());
    // The longest matching word wins ("true peak" over "peak").
    let mut best: Option<(usize, usize)> = None;
    for (i, e) in GLOSSARY_ENTRIES.iter().enumerate() {
        for w in e.words {
            if t.contains(w) && best.is_none_or(|b| w.len() > b.1) {
                best = Some((i, w.len()));
            }
        }
    }
    best.map(|b| b.0)
}

/// The glossary entry of a parameter (a knob or switch).
pub fn entry_for_param(p: usize) -> Option<usize> {
    let term = match p {
        LOUDNESS => "LUFS",
        CEILING => "dBTP",
        DRIVE | LIM_RELEASE | CLIP => "Limiter push (Drive)",
        WIDTH | SIDE_AIR | MONO_BELOW => "M/S (mid and side)",
        DITHER => "Dither",
        LEVEL_MATCH => "Between songs (track or album level)",
        PLATFORM => "Normalisation",
        PREVIEW => "Codec",
        _ => {
            let info = PARAMS.get(p)?;
            return entry_for_text(&format!("{} {}", info.name, info.help));
        }
    };
    GLOSSARY_ENTRIES.iter().position(|e| e.term == term)
}

/// Show the Help page at a section (and a glossary entry).
pub fn show(shared: &Shared, section: usize, entry: Option<usize>) {
    SHOWN.store(section.min(KEYS), Ordering::Relaxed);
    PICKED.store(entry.unwrap_or(usize::MAX), Ordering::Relaxed);
    crate::lab::set_page(shared, crate::lab::PAGE_HELP);
}

pub fn look() -> u64 {
    (SHOWN.load(Ordering::Relaxed) as u64) << 40 ^ PICKED.load(Ordering::Relaxed) as u64
}

pub fn draw(c: &mut Canvas, rect: R, pal: &Palette) {
    clear_hits(ID_HELP);
    let shown = SHOWN.load(Ordering::Relaxed);
    let x0 = rect.x + 16.0;
    let mut bx = x0;
    for (i, s) in SECTIONS.iter().enumerate() {
        let w = c.text_width(Face::Sans, 8.0, s, 0.7) + 34.0;
        btn(
            c,
            ID_HELP,
            R::new(bx, rect.y + 8.0, w, 22.0),
            pal,
            s,
            i == shown,
            Act::Pick(SECTION, i),
            "A part of the help",
        );
        bx += w + 6.0;
    }
    c.text(
        Face::Sans,
        8.5,
        rect.right() - 16.0,
        rect.y + 14.0,
        Align::Right,
        ink(pal),
        0.6,
        "F1 or ? over a control explains its word. F1 again: back to the page",
    );
    let body = R::new(rect.x, rect.y + 40.0, rect.w, rect.h - 40.0);
    match shown {
        GUIDE => draw_guide(c, body, pal),
        GLOSSARY => draw_glossary(c, body, pal),
        _ => draw_keys(c, body, pal),
    }
}

fn draw_guide(c: &mut Canvas, rect: R, pal: &Palette) {
    let x = rect.x + 16.0;
    let w = (rect.w * 0.62).min(720.0);
    let mut y = rect.y + 4.0;
    for (n, (title, text)) in STEPS.iter().enumerate() {
        c.circle(x + 11.0, y + 11.0, 11.0, pal.accent, 0.9);
        c.text(
            Face::Sans,
            12.0,
            x + 11.0,
            y + 3.0,
            Align::Center,
            pal.lcd_bg,
            1.0,
            &format!("{}", n + 1),
        );
        c.text_spaced(
            Face::Sans,
            10.0,
            x + 32.0,
            y + 4.0,
            Align::Left,
            ink(pal),
            1.0,
            &title.to_uppercase(),
            1.0,
        );
        y += 22.0;
        for l in wrap(c, text, 9.5, w) {
            txt(c, x + 32.0, y, pal, 0.85, &l);
            y += 14.0;
        }
        y += 14.0;
    }
    let sx = x + w + 60.0;
    if sx + 200.0 < rect.right() {
        caption(c, sx, rect.y + 6.0, pal, "SEE ALSO");
        let tips = [
            "Hover over any control: a line explains it.",
            "F1 over it: the word in WORDS EXPLAINED.",
            "The Ready tab names what to fix before you release.",
            "Ctrl+Z takes back any step, knob turns too.",
            "PRO (top right) shows every page as a tab.",
        ];
        for (i, t) in tips.iter().enumerate() {
            let lines = wrap(c, t, 9.0, rect.right() - sx - 16.0);
            for (k, l) in lines.iter().enumerate() {
                c.text(
                    Face::Sans,
                    9.0,
                    sx,
                    rect.y + 22.0 + i as f32 * 32.0 + k as f32 * 13.0,
                    Align::Left,
                    ink(pal),
                    0.75,
                    l,
                );
            }
        }
    }
}

fn draw_glossary(c: &mut Canvas, rect: R, pal: &Palette) {
    let picked = PICKED.load(Ordering::Relaxed);
    let gap = 24.0;
    // Two columns with the term beside its text when they fit; else three
    // with the term above it. The entries flow down each column in turn.
    let layout = |c: &mut Canvas, cols: usize| {
        let col_w = (rect.w - 32.0 - gap * (cols as f32 - 1.0)) / cols as f32;
        let beside = cols == 2;
        let term_w = if beside { 150.0 } else { 0.0 };
        let mut out = Vec::with_capacity(GLOSSARY_ENTRIES.len());
        let (mut col, mut y) = (0usize, rect.y + 2.0);
        for e in GLOSSARY_ENTRIES {
            let lines = wrap(c, e.text, 8.5, col_w - term_w - 8.0);
            let text_h = 12.0 * lines.len().max(1) as f32;
            let h = if beside { text_h } else { text_h + 12.0 } + 6.0;
            if y + h > rect.bottom() - 2.0 && y > rect.y + 2.0 {
                col += 1;
                y = rect.y + 2.0;
            }
            out.push((col, y, h, lines));
            y += h + 2.0;
        }
        let fits = out.last().is_none_or(|l| l.0 < cols);
        (fits, col_w, term_w, out)
    };
    let mut lay = layout(c, 2);
    if !lay.0 {
        lay = layout(c, 3);
    }
    let (_, col_w, term_w, placed) = lay;
    for (i, (e, (col, y, h, lines))) in GLOSSARY_ENTRIES.iter().zip(placed).enumerate() {
        let x = rect.x + 16.0 + col as f32 * (col_w + gap);
        let r = R::new(x - 4.0, y - 2.0, col_w + 8.0, h);
        if i == picked {
            c.rrect(r, 3.0, pal.accent, 0.3);
        }
        c.text(Face::Sans, 9.0, x, y, Align::Left, ink(pal), 1.0, e.term);
        let ty = if term_w > 0.0 { y } else { y + 12.0 };
        for (k, l) in lines.iter().enumerate() {
            c.text(
                Face::Sans,
                8.5,
                x + term_w,
                ty + k as f32 * 12.0,
                Align::Left,
                ink(pal),
                0.8,
                l,
            );
        }
        crate::lab::widgets::hit(ID_HELP, r, Act::Pick(ENTRY, i), "");
    }
}

fn draw_keys(c: &mut Canvas, rect: R, pal: &Palette) {
    // The groups flow down the columns; as many columns as they need
    // (two in a tall window, three in a short one).
    let line = 14.0;
    let fits = |cols: usize| {
        let mut col = 0usize;
        let mut y = 0.0;
        for (_, rows) in SHORTCUTS {
            let h = (rows.len() + 1) as f32 * line + 6.0;
            if y > 0.0 && y + h > rect.h - 8.0 {
                col += 1;
                y = 0.0;
            }
            y += h;
        }
        col < cols
    };
    let cols = (2..=4).find(|&n| fits(n)).unwrap_or(4);
    let x0 = rect.x + 16.0;
    let col_w = (rect.w - 32.0 - 16.0 * (cols as f32 - 1.0)) / cols as f32;
    let key_w = (col_w * 0.42).min(170.0);
    let mut col = 0usize;
    let mut y = rect.y + 2.0;
    for (title, rows) in SHORTCUTS {
        let h = (rows.len() + 1) as f32 * line + 6.0;
        if y > rect.y + 2.0 && y + h > rect.bottom() - 6.0 {
            col += 1;
            y = rect.y + 2.0;
        }
        let x = x0 + col as f32 * (col_w + 16.0);
        caption(c, x, y, pal, title);
        y += line;
        for (k, what) in rows.iter() {
            let kt = fit(c, k, 9.0, key_w - 6.0);
            c.text(Face::Mono, 9.0, x, y, Align::Left, ink(pal), 1.0, &kt);
            let wt = fit(c, what, 9.0, col_w - key_w);
            txt(c, x + key_w, y - 1.0, pal, 0.85, &wt);
            y += line;
        }
        y += 6.0;
    }
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, shared: &Shared) -> bool {
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    match find(ID_HELP, x, y).map(|h| h.1) {
        Some(Act::Pick(SECTION, i)) => {
            SHOWN.store(i, Ordering::Relaxed);
            PICKED.store(usize::MAX, Ordering::Relaxed);
        }
        Some(Act::Pick(ENTRY, i)) => PICKED.store(i, Ordering::Relaxed),
        _ => return false,
    }
    let _ = shared;
    if let Some(a) = crate::lab::app::app() {
        a.changed();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glossary_has_the_words_and_controls_point_at_them() {
        let want = [
            "LUFS",
            "LU",
            "True peak",
            "dBTP",
            "PLR",
            "LRA",
            "Crest",
            "Dither",
            "Noise shaping",
            "M/S",
            "ISRC",
            "UPC",
            "DDP",
            "CD-Text",
            "PQ sheet",
            "Pregap",
            "Codec",
            "Normalisation",
        ];
        for w in want {
            assert!(
                GLOSSARY_ENTRIES.iter().any(|e| e.term.starts_with(w)),
                "no {w}"
            );
        }
        let term = |i: Option<usize>| i.map(|i| GLOSSARY_ENTRIES[i].term);
        assert_eq!(term(entry_for_param(LOUDNESS)), Some("LUFS"));
        assert_eq!(term(entry_for_param(CEILING)), Some("dBTP"));
        assert_eq!(term(entry_for_param(DITHER)), Some("Dither"));
        assert_eq!(term(entry_for_param(WIDTH)), Some("M/S (mid and side)"));
        assert_eq!(term(entry_for_param(DRIVE)), Some("Limiter push (Drive)"));
        assert_eq!(
            term(entry_for_text("The highest true peak after MP3")),
            Some("True peak")
        );
        assert_eq!(
            term(entry_for_text("PLR 7.2 dB: very dense")),
            Some("PLR (peak to loudness)")
        );
        assert_eq!(
            term(entry_for_text("A DDP image for the plant")),
            Some("DDP")
        );
        assert_eq!(term(entry_for_text("Play or stop")), None);
        // 0.15: the new controls' help lines and knobs point at theirs.
        for (line, want) in [
            (
                "Hold: only what the master changes (the mix level matched and taken away)",
                "Delta",
            ),
            (
                "Auditions at the same loudness (monitor only, never in a render)",
                "Level matched",
            ),
            (
                "The loop back on the loudest 15 seconds of the track",
                "Loop",
            ),
            (
                "Hear this variant (Alt+number); empty or Shift+click: keep the sound here",
                "Variants",
            ),
            (
                "Hide the names: letters in a shuffled order until REVEAL",
                "Blind compare",
            ),
            ("Hear only what the Low shelf works on", "Band solo"),
            ("Hear only the multiband's low band", "Band solo"),
            (
                "Chain: every stage on or off, in signal order",
                "Stage on/off (bypass)",
            ),
            (
                "Hear only what the codec changes (Shift+X)",
                "Codec listening",
            ),
            (
                "Hear it as AAC 256 (Apple Music, iTunes)",
                "Codec listening",
            ),
            (
                "Hear this platform's level (Preview: Streaming)",
                "Streaming preview",
            ),
            (
                "Live: spectrum against the style target, spectrogram",
                "Spectrogram",
            ),
            ("VECTORSCOPE AND CORRELATION", "Vectorscope"),
            ("PSR now", "PSR (peak to short-term)"),
            ("Restore on track 2", "Restore"),
        ] {
            assert_eq!(term(entry_for_text(line)), Some(want), "{line}");
        }
        for (p, want) in [
            (LIM_LOOKAHEAD, "Look-ahead"),
            (LIM_CHARACTER, "Limiter character"),
            (DITHER_SHAPE, "Noise shaping"),
            (PUNCH, "Punch"),
            (MS_ON, "M/S (mid and side)"),
            (MB_BANDS[0], "Multiband"),
        ] {
            assert_eq!(term(entry_for_param(p)), Some(want), "{}", PARAMS[p].key);
        }
        // Every entry says something and the steps are five.
        assert!(GLOSSARY_ENTRIES.iter().all(|e| e.text.len() > 40));
        assert_eq!(STEPS.len(), 5);
    }
}
