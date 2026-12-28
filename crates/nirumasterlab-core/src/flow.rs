//! The five-step flow (0.60): a plain path through a mastering job that
//! needs no other page. 1 FILES (the mixes), 2 WHAT IS IT (single, EP or
//! album, the names, where it goes), 3 TRACKS AND JOINS (order, titles,
//! gaps and crossfades), 4 SOUND (the style and target the mixes suggest,
//! and "what bothers you" in plain words) and 5 DELIVER (what will be
//! made, the checks, one RENDER button).
//!
//! Everything here is pure: what each step still needs (`todo`), whether
//! it is done, where the flow opens, the release kind from the lengths,
//! the destinations as deliverables and the plain complaints as moves of
//! the macros. The app's `lab/flow_view` draws it and keeps the step on
//! screen; the project keeps what the user chose (`Flow`) so reopening a
//! job months later shows the same flow.
use crate::params::{self, PARAMS};
use crate::project::{Deliver, Project};

/// The steps, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Step {
    Files,
    What,
    Tracks,
    Sound,
    Deliver,
}

impl Step {
    pub const ALL: [Step; 5] = [
        Step::Files,
        Step::What,
        Step::Tracks,
        Step::Sound,
        Step::Deliver,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Step {
        Step::ALL[i.min(4)]
    }

    /// The step's name on its button.
    pub fn name(self) -> &'static str {
        match self {
            Step::Files => "FILES",
            Step::What => "WHAT IS IT",
            Step::Tracks => "TRACKS AND JOINS",
            Step::Sound => "SOUND",
            Step::Deliver => "DELIVER",
        }
    }

    /// The step's question, in plain words.
    pub fn question(self) -> &'static str {
        match self {
            Step::Files => "Which mixes are you mastering?",
            Step::What => "What are you releasing, and where does it go?",
            Step::Tracks => "Are the songs in order, named, and joined the way you want?",
            Step::Sound => "How should it sound?",
            Step::Deliver => "Ready to make the files?",
        }
    }

    pub fn next(self) -> Option<Step> {
        Step::ALL.get(self.index() + 1).copied()
    }

    pub fn back(self) -> Option<Step> {
        self.index().checked_sub(1).map(Step::from_index)
    }
}

/// What the app knows that the project does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    /// Every mix is read (none failed to open).
    pub files_ok: bool,
    /// Every mix is measured (the suggestion needs it).
    pub measured: bool,
    /// The last render was made with these settings.
    pub rendered: bool,
}

/// What a step still needs, in plain words (empty: nothing).
pub fn todo(step: Step, p: &Project, f: &Facts) -> Vec<String> {
    let mut v = Vec::new();
    match step {
        Step::Files => {
            if p.tracks.is_empty() {
                v.push("add the mixes".into());
            } else if !f.files_ok {
                v.push("a mix cannot be read: replace or remove it".into());
            }
        }
        Step::What => {
            if p.album.title.trim().is_empty() {
                v.push("the title".into());
            }
            if p.album.artist.trim().is_empty() {
                v.push("the artist".into());
            }
            if destinations(p).is_empty() {
                v.push("where it goes".into());
            }
        }
        Step::Tracks => {
            // Every song, the ones track markers start too (album numbers).
            for (n, (i, k)) in p.songs().into_iter().enumerate() {
                let t = &p.tracks[i];
                let title = if k == 0 {
                    &t.title
                } else {
                    &t.markers[k - 1].title
                };
                if title.trim().is_empty() {
                    v.push(format!("a title for song {}", n + 1));
                }
            }
        }
        Step::Sound => {
            if p.style.trim().is_empty() {
                v.push("choose a style".into());
            }
            if !f.measured && !p.tracks.is_empty() {
                v.push("wait while the mixes are measured".into());
            }
        }
        Step::Deliver => {
            if !f.rendered {
                v.push("render".into());
            }
        }
    }
    v
}

/// A step is done when it needs nothing and the user has been through it
/// (NEXT); FILES needs only its files and DELIVER only its render.
pub fn done(step: Step, p: &Project, f: &Facts) -> bool {
    let seen = match step {
        Step::Files | Step::Deliver => true,
        s => p.flow.seen[s.index()],
    };
    seen && todo(step, p, f).is_empty()
}

/// Whether a step can be opened: everything after FILES needs songs.
pub fn can_enter(step: Step, p: &Project) -> bool {
    step == Step::Files || !p.tracks.is_empty()
}

/// Where the flow opens: the first step not done (DELIVER when all are).
pub fn first_open(p: &Project, f: &Facts) -> Step {
    Step::ALL
        .into_iter()
        .find(|&s| !done(s, p, f))
        .unwrap_or(Step::Deliver)
}

/// The steps done, out of five.
pub fn progress(p: &Project, f: &Facts) -> usize {
    Step::ALL.iter().filter(|&&s| done(s, p, f)).count()
}

/// NEXT from `step`: it counts as seen; gives the step to show (the same
/// one when the next cannot be entered yet).
pub fn go_next(p: &mut Project, step: Step) -> Step {
    p.flow.seen[step.index()] = true;
    match step.next() {
        Some(n) if can_enter(n, p) => n,
        _ => step,
    }
}

/// BACK from `step`.
pub fn go_back(step: Step) -> Step {
    step.back().unwrap_or(step)
}

// ---------------------------------------------------------------- release kind

/// Single, EP or album.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Single,
    Ep,
    Album,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Single, Kind::Ep, Kind::Album];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Single => "single",
            Kind::Ep => "ep",
            Kind::Album => "album",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Single => "Single",
            Kind::Ep => "EP",
            Kind::Album => "Album",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL
            .into_iter()
            .find(|k| k.key().eq_ignore_ascii_case(s.trim()))
    }
}

/// The kind the stores use for these lengths (seconds per song): one to
/// three songs under 30 minutes is a single unless one is 10 minutes or
/// longer (an EP); up to six songs under 30 minutes is an EP; the rest
/// is an album.
pub fn kind_for(lengths: &[f64]) -> Kind {
    let n = lengths.len();
    let total: f64 = lengths.iter().sum();
    let long = lengths.iter().any(|&s| s >= 600.0);
    if n <= 3 && total < 1800.0 && !long {
        Kind::Single
    } else if n <= 6 && total < 1800.0 {
        Kind::Ep
    } else {
        Kind::Album
    }
}

/// The kind chosen, else the one the lengths suggest.
pub fn kind_of(p: &Project, lengths: &[f64]) -> Kind {
    Kind::parse(&p.album.kind).unwrap_or_else(|| kind_for(lengths))
}

// ---------------------------------------------------------------- destinations

/// Where the release goes (the tick boxes of step 2). Each maps to the
/// deliverables of the bundle with the same name; several add up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    Bandcamp,
    Streaming,
    Cd,
    Vinyl12,
    Vinyl7,
    Cassette,
}

impl Dest {
    pub const ALL: [Dest; 6] = [
        Dest::Bandcamp,
        Dest::Streaming,
        Dest::Cd,
        Dest::Vinyl12,
        Dest::Vinyl7,
        Dest::Cassette,
    ];

    /// The same keys as the bundles (`easy::Bundle::key`).
    pub fn key(self) -> &'static str {
        match self {
            Dest::Bandcamp => "bandcamp",
            Dest::Streaming => "streaming",
            Dest::Cd => "cd",
            Dest::Vinyl12 => "lp12",
            Dest::Vinyl7 => "single7",
            Dest::Cassette => "c60",
        }
    }

    pub fn parse(s: &str) -> Option<Dest> {
        Dest::ALL.into_iter().find(|d| d.key() == s.trim())
    }

    pub fn name(self) -> &'static str {
        match self {
            Dest::Bandcamp => "Bandcamp",
            Dest::Streaming => "Streaming",
            Dest::Cd => "CD",
            Dest::Vinyl12 => "12-inch vinyl",
            Dest::Vinyl7 => "7-inch vinyl",
            Dest::Cassette => "Cassette",
        }
    }

    /// What gets made for it.
    pub fn help(self) -> &'static str {
        match self {
            Dest::Bandcamp => "24-bit WAV, FLAC and MP3 to upload",
            Dest::Streaming => "24-bit WAV for a distributor (Spotify, Apple Music...)",
            Dest::Cd => "A DDP image for the plant, CUE/BIN, CD-Text",
            Dest::Vinyl12 => "Two sides at 33 rpm for the cutting engineer",
            Dest::Vinyl7 => "Two sides at 45 rpm for the cutting engineer",
            Dest::Cassette => "Two C60 sides with reference tones",
        }
    }

    /// The bundle that makes the same.
    pub fn bundle(self) -> crate::easy::Bundle {
        use crate::easy::Bundle;
        match self {
            Dest::Bandcamp => Bundle::BandcampStreaming,
            Dest::Streaming => Bundle::SpotifyApple,
            Dest::Cd => Bundle::CdDdp,
            Dest::Vinyl12 => Bundle::Lp12,
            Dest::Vinyl7 => Bundle::Single7,
            Dest::Cassette => Bundle::CassetteC60,
        }
    }
}

/// The destinations as ticked; a project that never ticked any shows
/// what its deliverables already make.
pub fn destinations(p: &Project) -> Vec<Dest> {
    if p.flow.release_on_set {
        return p.flow.release_on.clone();
    }
    from_deliver(&p.deliver)
}

/// What deliverables already make, as destinations.
pub fn from_deliver(d: &Deliver) -> Vec<Dest> {
    let mut v = Vec::new();
    if d.digital && d.flac && d.mp3 {
        v.push(Dest::Bandcamp);
    } else if d.digital && d.wav {
        v.push(Dest::Streaming);
    }
    if d.cd {
        v.push(Dest::Cd);
    }
    if d.vinyl {
        v.push(if d.vinyl_size == 7 {
            Dest::Vinyl7
        } else {
            Dest::Vinyl12
        });
    }
    if d.tape {
        v.push(Dest::Cassette);
    }
    v
}

/// Tick or untick a destination: the list changes (12-inch and 7-inch
/// are one vinyl deliverable, so ticking one unticks the other) and the
/// deliverables follow. Rates, ceilings, folder and names are kept.
pub fn set_destination(p: &mut Project, dest: Dest, on: bool) {
    let mut v = destinations(p);
    v.retain(|&d| d != dest);
    if on {
        if dest == Dest::Vinyl12 {
            v.retain(|&d| d != Dest::Vinyl7);
        }
        if dest == Dest::Vinyl7 {
            v.retain(|&d| d != Dest::Vinyl12);
        }
        v.push(dest);
    }
    // In the order of the boxes.
    v.sort_by_key(|d| Dest::ALL.iter().position(|x| x == d));
    p.flow.release_on = v.clone();
    p.flow.release_on_set = true;
    apply_destinations(&mut p.deliver, &v);
}

/// The deliverables for these destinations: each bundle's, added up.
pub fn apply_destinations(d: &mut Deliver, dests: &[Dest]) {
    let keep = d.clone();
    // Everything the bundles switch, off (as `Bundle::apply` starts).
    d.digital = false;
    d.cd = false;
    d.vinyl = false;
    d.tape = false;
    d.aac = false;
    d.opus = false;
    d.album_file = false;
    d.adm_report = false;
    for dest in dests {
        let mut one = keep.clone();
        dest.bundle().apply(&mut one);
        if one.digital {
            d.digital = true;
            d.digital_bits = one.digital_bits;
            d.wav |= one.wav;
            d.flac |= one.flac;
            d.mp3 |= one.mp3;
            d.mp3_mode = one.mp3_mode.clone();
            d.adm_report |= one.adm_report;
        }
        if one.cd {
            d.cd = true;
            d.ddp = one.ddp;
            d.cue = one.cue;
            d.cd_text = one.cd_text;
            d.plant_docs |= one.plant_docs;
        }
        if one.vinyl {
            d.vinyl = true;
            d.vinyl_size = one.vinyl_size;
            d.vinyl_rpm = one.vinyl_rpm;
        }
        if one.tape {
            d.tape = true;
            d.tape_kind = one.tape_kind.clone();
            d.tape_tones = one.tape_tones;
        }
    }
    // Only the streaming deliverable: just WAV (a distributor's upload).
    if dests.contains(&Dest::Streaming) && !dests.contains(&Dest::Bandcamp) {
        d.flac = false;
        d.mp3 = false;
    }
}

// ---------------------------------------------------------------- what bothers you

/// A plain complaint about the master (step 4's tick boxes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bother {
    Boomy,
    Muddy,
    Thin,
    Harsh,
    Dull,
    Sibilant,
    Quiet,
    Squashed,
    Wide,
    Narrow,
}

impl Bother {
    pub const ALL: [Bother; 10] = [
        Bother::Boomy,
        Bother::Muddy,
        Bother::Thin,
        Bother::Harsh,
        Bother::Dull,
        Bother::Sibilant,
        Bother::Quiet,
        Bother::Squashed,
        Bother::Wide,
        Bother::Narrow,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Bother::Boomy => "boomy",
            Bother::Muddy => "muddy",
            Bother::Thin => "thin",
            Bother::Harsh => "harsh",
            Bother::Dull => "dull",
            Bother::Sibilant => "sibilant",
            Bother::Quiet => "quiet",
            Bother::Squashed => "squashed",
            Bother::Wide => "wide",
            Bother::Narrow => "narrow",
        }
    }

    pub fn parse(s: &str) -> Option<Bother> {
        Bother::ALL.into_iter().find(|b| b.key() == s.trim())
    }

    /// The tick box's words.
    pub fn name(self) -> &'static str {
        match self {
            Bother::Boomy => "Too boomy",
            Bother::Muddy => "Muddy, cloudy",
            Bother::Thin => "Too thin",
            Bother::Harsh => "Too harsh",
            Bother::Dull => "Too dull, dark",
            Bother::Sibilant => "Sharp S sounds",
            Bother::Quiet => "Too quiet",
            Bother::Squashed => "Squashed, tiring",
            Bother::Wide => "Too wide",
            Bother::Narrow => "Too narrow",
        }
    }

    /// What it changes, in words (the hover line).
    pub fn help(self) -> &'static str {
        match self {
            Bother::Boomy => "Less Weight and a little more Clarity",
            Bother::Muddy => "More Clarity: less mud in the low mids",
            Bother::Thin => "More Weight: more body in the lows",
            Bother::Harsh => "More Clarity on the harsh band, a little less Air",
            Bother::Dull => "More Air on the top",
            Bother::Sibilant => "More De-ess on the S sounds",
            Bother::Quiet => "2 LU louder (the A/B stays level matched: listen for density)",
            Bother::Squashed => "2 LU quieter and less Glue: more punch",
            Bother::Wide => "Less Width, the lows centred",
            Bother::Narrow => "More Width",
        }
    }

    /// The moves: (parameter, change). The macros are -100 to 100 or 0
    /// to 100; Loudness is in LU.
    pub fn moves(self) -> &'static [(usize, f32)] {
        use params::*;
        match self {
            Bother::Boomy => &[(WEIGHT, -20.0), (CLARITY, 10.0)],
            Bother::Muddy => &[(CLARITY, 25.0)],
            Bother::Thin => &[(WEIGHT, 25.0)],
            Bother::Harsh => &[(CLARITY, 15.0), (AIR, -15.0)],
            Bother::Dull => &[(AIR, 25.0)],
            Bother::Sibilant => &[(DEESS, 30.0)],
            Bother::Quiet => &[(LOUDNESS, 2.0)],
            Bother::Squashed => &[(LOUDNESS, -2.0), (GLUE, -15.0)],
            Bother::Wide => &[(WIDTH, -15.0), (MONO_BELOW, 0.0)],
            Bother::Narrow => &[(WIDTH, 15.0)],
        }
    }

    /// Two complaints that pull the same control the other way.
    pub fn opposite(self) -> Option<Bother> {
        match self {
            Bother::Boomy => Some(Bother::Thin),
            Bother::Thin => Some(Bother::Boomy),
            Bother::Harsh => Some(Bother::Dull),
            Bother::Dull => Some(Bother::Harsh),
            Bother::Quiet => Some(Bother::Squashed),
            Bother::Squashed => Some(Bother::Quiet),
            Bother::Wide => Some(Bother::Narrow),
            Bother::Narrow => Some(Bother::Wide),
            _ => None,
        }
    }
}

/// The master's values with the complaints' moves on top of `base`, each
/// kept in its parameter's range. "Too wide" also turns Mono below on
/// when it is off (the lows centred).
pub fn with_bothers(base: &[f32], bothers: &[Bother]) -> Vec<f32> {
    let mut v = base.to_vec();
    for b in bothers {
        for &(i, d) in b.moves() {
            if i >= v.len() {
                continue;
            }
            if i == params::MONO_BELOW {
                if v[i] <= PARAMS[i].min {
                    v[i] = 120.0;
                }
                continue;
            }
            v[i] = PARAMS[i].sanitize((v[i] + d).clamp(PARAMS[i].min, PARAMS[i].max));
        }
    }
    v
}

/// Tick or untick a complaint; ticking one unticks its opposite.
pub fn toggle_bother(list: &mut Vec<Bother>, b: Bother) {
    if list.contains(&b) {
        list.retain(|&x| x != b);
    } else {
        if let Some(o) = b.opposite() {
            list.retain(|&x| x != o);
        }
        list.push(b);
        list.sort_by_key(|x| Bother::ALL.iter().position(|y| y == x));
    }
}

// ---------------------------------------------------------------- kept in the project

/// What the flow keeps in the project (`[flow]`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    /// The steps the user went through with NEXT.
    pub seen: [bool; 5],
    /// The destinations ticked (`release_on_set`: ticked at least once,
    /// else they follow the deliverables).
    pub release_on: Vec<Dest>,
    pub release_on_set: bool,
    /// The complaints ticked and the master before them (A in the A/B).
    pub bothers: Vec<Bother>,
    pub base: Vec<f32>,
}

impl Flow {
    pub fn is_empty(&self) -> bool {
        *self == Flow::default()
    }

    /// The `[flow]` table (nothing when empty).
    pub fn to_toml(&self) -> String {
        use crate::toml::{nums, quote};
        if self.is_empty() {
            return String::new();
        }
        let mut o = String::from("\n# The five-step flow: what was chosen there.\n[flow]\n");
        let seen: Vec<&str> = self
            .seen
            .iter()
            .map(|&b| if b { "true" } else { "false" })
            .collect();
        o.push_str(&format!("seen = [{}]\n", seen.join(", ")));
        if self.release_on_set {
            let v: Vec<String> = self.release_on.iter().map(|d| quote(d.key())).collect();
            o.push_str(&format!("release_on = [{}]\n", v.join(", ")));
        }
        if !self.bothers.is_empty() {
            let v: Vec<String> = self.bothers.iter().map(|b| quote(b.key())).collect();
            o.push_str(&format!("bothers = [{}]\n", v.join(", ")));
        }
        if !self.base.is_empty() {
            let v: Vec<f64> = self.base.iter().map(|&x| x as f64).collect();
            o.push_str(&format!("base = {}\n", nums(&v)));
        }
        o
    }

    pub fn from_table(t: &crate::toml::Table) -> Flow {
        let mut f = Flow::default();
        if let Some(crate::toml::Value::Array(v)) = t.get("seen") {
            for (i, x) in v.iter().take(5).enumerate() {
                f.seen[i] = x.as_bool().unwrap_or(false);
            }
        }
        if t.get("release_on").is_some() {
            f.release_on_set = true;
            f.release_on = t
                .strs("release_on")
                .iter()
                .filter_map(|s| Dest::parse(s))
                .collect();
        }
        f.bothers = t
            .strs("bothers")
            .iter()
            .filter_map(|s| Bother::parse(s))
            .collect();
        f.base = t.nums("base").iter().map(|&x| x as f32).collect();
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::easy::Bundle;
    use crate::project::Track;

    fn songs(n: usize) -> Project {
        let mut p = Project::default();
        for i in 0..n {
            p.tracks.push(Track {
                file: format!("mix{i}.wav"),
                title: format!("Song {}", i + 1),
                ..Default::default()
            });
        }
        // Nothing ticked yet (a default project's deliverables would
        // show as ticks).
        p.flow.release_on_set = true;
        p
    }

    fn facts() -> Facts {
        Facts {
            files_ok: true,
            measured: true,
            rendered: false,
        }
    }

    #[test]
    fn a_new_project_opens_on_files_and_only_files_can_be_entered() {
        let p = Project::default();
        let f = Facts::default();
        assert_eq!(first_open(&p, &f), Step::Files);
        assert_eq!(todo(Step::Files, &p, &f), vec!["add the mixes".to_string()]);
        assert!(can_enter(Step::Files, &p));
        for s in &Step::ALL[1..] {
            assert!(!can_enter(*s, &p), "{s:?}");
        }
        let mut q = p.clone();
        // NEXT with nothing in stays on FILES.
        assert_eq!(go_next(&mut q, Step::Files), Step::Files);
        assert_eq!(progress(&p, &f), 0);
    }

    #[test]
    fn steps_complete_in_order_and_back_and_forth_keeps_them() {
        let mut p = songs(4);
        let mut f = facts();
        // FILES is done by its files alone.
        assert!(done(Step::Files, &p, &f));
        assert_eq!(first_open(&p, &f), Step::What);
        // WHAT IS IT: the names and where it goes.
        let left = todo(Step::What, &p, &f);
        assert!(left.contains(&"the title".to_string()));
        assert!(left.contains(&"the artist".to_string()));
        p.album.title = "Nacht".into();
        p.album.artist = "Funeral Curse".into();
        assert_eq!(todo(Step::What, &p, &f), vec!["where it goes".to_string()]);
        set_destination(&mut p, Dest::Bandcamp, true);
        assert!(todo(Step::What, &p, &f).is_empty());
        // Not done until the user went through it.
        assert!(!done(Step::What, &p, &f));
        assert_eq!(go_next(&mut p, Step::What), Step::Tracks);
        assert!(done(Step::What, &p, &f));
        // Back and forth: what was done stays done.
        assert_eq!(go_back(Step::Tracks), Step::What);
        assert_eq!(go_back(Step::Files), Step::Files);
        assert!(done(Step::What, &p, &f));
        // TRACKS: a missing title is named.
        p.tracks[2].title.clear();
        assert_eq!(
            todo(Step::Tracks, &p, &f),
            vec!["a title for song 3".to_string()]
        );
        p.tracks[2].title = "Nacht und Nebel".into();
        assert_eq!(go_next(&mut p, Step::Tracks), Step::Sound);
        // SOUND: a style, and the mixes measured.
        f.measured = false;
        assert_eq!(todo(Step::Sound, &p, &f).len(), 2);
        f.measured = true;
        p.style = "Black Metal".into();
        assert_eq!(go_next(&mut p, Step::Sound), Step::Deliver);
        assert_eq!(first_open(&p, &f), Step::Deliver);
        assert!(!done(Step::Deliver, &p, &f));
        f.rendered = true;
        assert!(done(Step::Deliver, &p, &f));
        assert_eq!(progress(&p, &f), 5);
        // All done opens on DELIVER; NEXT there stays.
        assert_eq!(first_open(&p, &f), Step::Deliver);
        assert_eq!(go_next(&mut p, Step::Deliver), Step::Deliver);
        // A change that needs a new render undoes only DELIVER.
        f.rendered = false;
        assert_eq!(progress(&p, &f), 4);
        assert_eq!(first_open(&p, &f), Step::Deliver);
        // A song removed to none: back to FILES, the rest cannot open.
        p.tracks.clear();
        assert_eq!(first_open(&p, &f), Step::Files);
        assert!(!can_enter(Step::Sound, &p));
    }

    #[test]
    fn an_unreadable_mix_holds_files() {
        let p = songs(2);
        let f = Facts {
            files_ok: false,
            ..facts()
        };
        assert!(!done(Step::Files, &p, &f));
        assert_eq!(first_open(&p, &f), Step::Files);
    }

    #[test]
    fn the_kind_follows_the_stores_rules() {
        assert_eq!(kind_for(&[200.0]), Kind::Single);
        assert_eq!(kind_for(&[200.0, 180.0, 240.0]), Kind::Single);
        // One song of ten minutes or more makes an EP.
        assert_eq!(kind_for(&[620.0]), Kind::Ep);
        // The example job: four songs, about 13 minutes.
        assert_eq!(kind_for(&[102.5, 230.0, 61.0, 400.0]), Kind::Ep);
        assert_eq!(kind_for(&[300.0; 7]), Kind::Album);
        assert_eq!(kind_for(&[400.0; 5]), Kind::Album);
        let mut p = songs(1);
        assert_eq!(kind_of(&p, &[200.0]), Kind::Single);
        p.album.kind = "album".into();
        assert_eq!(kind_of(&p, &[200.0]), Kind::Album);
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.key()), Some(k));
        }
    }

    #[test]
    fn one_destination_makes_what_its_bundle_makes() {
        for dest in Dest::ALL {
            let mut p = songs(1);
            p.deliver.folder = "~/Music/Masters".into();
            p.deliver.name_template = "{n} {title}".into();
            let mut want = p.deliver.clone();
            dest.bundle().apply(&mut want);
            set_destination(&mut p, dest, true);
            assert_eq!(p.deliver, want, "{dest:?}");
            assert_eq!(destinations(&p), vec![dest]);
            assert_eq!(Dest::parse(dest.key()), Some(dest));
            // What the deliverables make reads back as the same box.
            assert_eq!(from_deliver(&want), vec![dest], "{dest:?}");
        }
    }

    #[test]
    fn destinations_add_up_and_vinyl_sizes_exclude_each_other() {
        // The example job: Bandcamp, 12-inch vinyl and a C60.
        let mut p = songs(4);
        for d in [Dest::Bandcamp, Dest::Vinyl12, Dest::Cassette] {
            set_destination(&mut p, d, true);
        }
        let d = &p.deliver;
        assert!(d.digital && d.wav && d.flac && d.mp3 && d.adm_report);
        assert!(d.vinyl && d.vinyl_size == 12 && d.vinyl_rpm == 33);
        assert!(d.tape && d.tape_kind == "C60" && d.tape_tones);
        assert!(!d.cd);
        assert_eq!(
            destinations(&p),
            vec![Dest::Bandcamp, Dest::Vinyl12, Dest::Cassette]
        );
        // 7-inch replaces 12-inch.
        set_destination(&mut p, Dest::Vinyl7, true);
        assert_eq!(
            destinations(&p),
            vec![Dest::Bandcamp, Dest::Vinyl7, Dest::Cassette]
        );
        assert_eq!((p.deliver.vinyl_size, p.deliver.vinyl_rpm), (7, 45));
        // Unticking removes only its own.
        set_destination(&mut p, Dest::Bandcamp, false);
        assert!(!p.deliver.digital && p.deliver.vinyl && p.deliver.tape);
        set_destination(&mut p, Dest::Streaming, true);
        assert!(p.deliver.digital && p.deliver.wav && !p.deliver.flac && !p.deliver.mp3);
        // Rates and the folder are kept.
        p.deliver.digital_rate = 96000;
        set_destination(&mut p, Dest::Cd, true);
        assert_eq!(p.deliver.digital_rate, 96000);
        assert!(p.deliver.cd && p.deliver.ddp);
        // An old project shows what its deliverables make.
        let mut q = songs(1);
        q.flow.release_on_set = false;
        Bundle::Everything.apply(&mut q.deliver);
        assert!(destinations(&q).contains(&Dest::Cd));
    }

    #[test]
    fn complaints_move_the_macros_within_range() {
        let mut base = params::defaults();
        base[params::WEIGHT] = 90.0;
        base[params::LOUDNESS] = -10.0;
        let v = with_bothers(&base, &[Bother::Thin, Bother::Quiet]);
        assert_eq!(v[params::WEIGHT], 100.0);
        assert!((v[params::LOUDNESS] - -8.0).abs() < 1e-4);
        // Nothing ticked: the same sound.
        assert_eq!(with_bothers(&base, &[]), base);
        let v = with_bothers(&base, &[Bother::Wide]);
        assert!(v[params::WIDTH] < base[params::WIDTH]);
        assert!(v[params::MONO_BELOW] > PARAMS[params::MONO_BELOW].min);
        let v = with_bothers(&base, &[Bother::Sibilant, Bother::Harsh]);
        assert!(v[params::DEESS] > base[params::DEESS]);
        assert!(v[params::CLARITY] > base[params::CLARITY]);
        assert!(v[params::AIR] < base[params::AIR]);
        // Opposites exclude each other.
        let mut l = vec![Bother::Boomy];
        toggle_bother(&mut l, Bother::Thin);
        assert_eq!(l, vec![Bother::Thin]);
        toggle_bother(&mut l, Bother::Harsh);
        toggle_bother(&mut l, Bother::Muddy);
        assert_eq!(l, vec![Bother::Muddy, Bother::Thin, Bother::Harsh]);
        toggle_bother(&mut l, Bother::Thin);
        assert_eq!(l, vec![Bother::Muddy, Bother::Harsh]);
        for b in Bother::ALL {
            assert_eq!(Bother::parse(b.key()), Some(b));
            // Every move is a real parameter, never a listening one.
            for (i, _) in b.moves() {
                assert!(*i < params::COUNT && !params::LISTENING.contains(i));
            }
        }
    }

    #[test]
    fn the_flow_table_round_trips() {
        let mut f = Flow::default();
        assert!(f.to_toml().is_empty());
        f.seen = [false, true, true, false, false];
        f.release_on = vec![Dest::Bandcamp, Dest::Vinyl12, Dest::Cassette];
        f.release_on_set = true;
        f.bothers = vec![Bother::Harsh, Bother::Sibilant];
        f.base = params::defaults();
        let doc = crate::toml::parse(&f.to_toml()).unwrap();
        let back = Flow::from_table(doc.table("flow").unwrap());
        assert_eq!(back, f);
        // Ticked then all unticked stays "set" (an empty list).
        let mut g = Flow {
            release_on_set: true,
            ..Default::default()
        };
        let doc = crate::toml::parse(&g.to_toml()).unwrap();
        assert_eq!(Flow::from_table(doc.table("flow").unwrap()), g);
        g.release_on_set = false;
        assert!(g.is_empty());
    }
}
