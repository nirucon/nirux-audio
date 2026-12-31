//! The kit model every format is loaded into: articulations (what a MIDI
//! note asks for), pieces (what the mixer, the tuning and the drummer
//! think in), mic channels routed to the fifteen mixer channels, samples
//! (heads in RAM, the rest streamed), instruments with velocity layers
//! and round robins, and the choice of a sample for a hit.
use crate::params::{BUSES, PIECES};

/// Articulations: the internal targets of the mapping presets.
pub const KICK: u8 = 0;
pub const SNARE: u8 = 1;
pub const SNARE_RIM: u8 = 2;
pub const SNARE_STICK: u8 = 3;
pub const TOM1: u8 = 4;
pub const TOM2: u8 = 5;
pub const TOM3: u8 = 6;
pub const TOM4: u8 = 7;
pub const HAT_CLOSED: u8 = 8;
pub const HAT_TIGHT: u8 = 9;
pub const HAT_HALF: u8 = 10;
pub const HAT_OPEN: u8 = 11;
pub const HAT_PEDAL: u8 = 12;
pub const HAT_SPLASH: u8 = 13;
pub const RIDE: u8 = 14;
pub const RIDE_BELL: u8 = 15;
pub const RIDE_EDGE: u8 = 16;
pub const CRASH1: u8 = 17;
pub const CRASH2: u8 = 18;
pub const CHINA: u8 = 19;
pub const SPLASH: u8 = 20;
pub const TAMBOURINE: u8 = 21;
pub const COWBELL: u8 = 22;
pub const CLAP: u8 = 23;
pub const ART_COUNT: usize = 24;

pub const ART_NAMES: [&str; ART_COUNT] = [
    "Kick",
    "Snare",
    "Snare Rimshot",
    "Snare Side Stick",
    "Tom 1",
    "Tom 2",
    "Tom 3",
    "Tom 4",
    "Hi-hat Closed",
    "Hi-hat Tight",
    "Hi-hat Half Open",
    "Hi-hat Open",
    "Hi-hat Pedal",
    "Hi-hat Foot Splash",
    "Ride",
    "Ride Bell",
    "Ride Edge",
    "Crash 1",
    "Crash 2",
    "China",
    "Splash",
    "Tambourine",
    "Cowbell",
    "Clap",
];

/// Pieces (mixer and tuning groups), the order of `params::PIECE_NAMES`.
pub const P_KICK: usize = 0;
pub const P_SNARE: usize = 1;
pub const P_TOM1: usize = 2;
pub const P_HIHAT: usize = 6;
pub const P_RIDE: usize = 7;
pub const P_CRASH1: usize = 8;
pub const P_CRASH2: usize = 9;
pub const P_CHINA: usize = 10;
pub const P_SPLASH: usize = 11;
pub const P_PERC: usize = 12;

/// Mixer channels (the order of `params::BUS_NAMES`).
pub const B_KICK: usize = 0;
pub const B_KICK_OUT: usize = 1;
pub const B_SNARE: usize = 2;
pub const B_SNARE_BOT: usize = 3;
pub const B_TOM1: usize = 4;
pub const B_HIHAT: usize = 8;
pub const B_RIDE: usize = 9;
pub const B_CYMBALS: usize = 10;
pub const B_OH: usize = 11;
pub const B_ROOM: usize = 12;
pub const B_AMB: usize = 13;
pub const B_PERC: usize = 14;
/// 2.0: appended channels.
pub const B_TOM5: usize = 15;
pub const B_TOM6: usize = 16;
pub const B_CRUSHED: usize = 17;
pub const B_FAR: usize = 18;

pub fn art_piece(a: u8) -> usize {
    match a {
        KICK => P_KICK,
        SNARE | SNARE_RIM | SNARE_STICK => P_SNARE,
        TOM1..=TOM4 => P_TOM1 + (a - TOM1) as usize,
        HAT_CLOSED..=HAT_SPLASH => P_HIHAT,
        RIDE..=RIDE_EDGE => P_RIDE,
        CRASH1 => P_CRASH1,
        CRASH2 => P_CRASH2,
        CHINA => P_CHINA,
        SPLASH => P_SPLASH,
        _ => P_PERC,
    }
}

/// The close mic channel a piece's own sound goes to.
pub fn piece_bus(p: usize) -> usize {
    match p {
        P_KICK => B_KICK,
        P_SNARE => B_SNARE,
        2..=5 => B_TOM1 + (p - P_TOM1),
        P_HIHAT => B_HIHAT,
        P_RIDE => B_RIDE,
        P_CRASH1..=P_SPLASH => B_CYMBALS,
        _ => B_PERC,
    }
}

/// Where a mono close mic of a piece sits when the mixer channel carries
/// several pieces (cymbals): -1 left .. 1 right, drummer's view.
pub fn piece_spot_pan(p: usize) -> f32 {
    match p {
        P_CRASH1 => -0.45,
        P_CRASH2 => 0.4,
        P_CHINA => 0.65,
        P_SPLASH => -0.2,
        _ => 0.0,
    }
}

/// What to play when a kit lacks an articulation.
pub fn art_fallback(a: u8) -> Option<u8> {
    Some(match a {
        SNARE_RIM => SNARE,
        SNARE_STICK => SNARE_RIM,
        TOM4 => TOM3,
        TOM3 => TOM2,
        TOM2 => TOM1,
        HAT_TIGHT => HAT_CLOSED,
        HAT_HALF => HAT_OPEN,
        HAT_SPLASH => HAT_HALF,
        HAT_PEDAL => HAT_CLOSED,
        HAT_OPEN => HAT_HALF,
        RIDE_BELL => RIDE,
        RIDE_EDGE => RIDE,
        RIDE => CRASH1,
        CRASH2 => CRASH1,
        CHINA => CRASH2,
        SPLASH => CRASH1,
        CRASH1 => CRASH2,
        _ => return None,
    })
}

pub fn is_hat(a: u8) -> bool {
    (HAT_CLOSED..=HAT_SPLASH).contains(&a)
}

/// Hi-hat articulations that close the hat (choke a ringing open hat).
pub fn hat_closes(a: u8) -> bool {
    matches!(a, HAT_CLOSED | HAT_TIGHT | HAT_PEDAL)
}

/// Hi-hat articulations that ring open.
pub fn hat_rings(a: u8) -> bool {
    matches!(a, HAT_HALF | HAT_OPEN | HAT_SPLASH)
}

/// The hi-hat articulation for a pedal openness (0 closed .. 1 open).
pub fn hat_for_openness(open: f32) -> u8 {
    if open < 0.12 {
        HAT_CLOSED
    } else if open < 0.3 {
        HAT_TIGHT
    } else if open < 0.65 {
        HAT_HALF
    } else {
        HAT_OPEN
    }
}

fn norm(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect()
}

fn words(n: &str) -> Vec<String> {
    // "OHLeft2" -> "oh", "left", "2": split letters from digits too.
    let mut out = Vec::new();
    for w in n.split_whitespace() {
        let mut cur = String::new();
        let mut digit = None;
        for c in w.chars() {
            let d = c.is_ascii_digit();
            if digit.is_some_and(|x| x != d) && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            digit = Some(d);
            cur.push(c);
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

fn has(ws: &[String], n: &str, keys: &[&str]) -> bool {
    keys.iter()
        .any(|k| ws.iter().any(|w| w == k) || (k.len() >= 4 && n.contains(k)))
}

/// Tom order hints from a name: (floor, number, high/mid/low rank).
pub fn tom_rank(name: &str) -> Option<(u8, u32, u8)> {
    let n = norm(name);
    let ws = words(&n);
    let tom = has(
        &ws,
        &n,
        &[
            "tom", "toms", "ftom", "rtom", "floortom", "racktom", "tomtom", "floor",
        ],
    ) || ws.iter().any(|w| {
        w.starts_with("tom")
            || (w.ends_with("tom")
                && w.len() <= 9
                && ["f", "r", "floor", "rack", "hi", "lo", "mid", "low", "high"]
                    .iter()
                    .any(|p| w.strip_suffix("tom") == Some(*p)))
    });
    if !tom {
        return None;
    }
    let floor = has(&ws, &n, &["floor", "ftom", "fl", "ft", "floortom"])
        || ws.iter().any(|w| w.starts_with("ftom"));
    let num = ws.iter().find_map(|w| w.parse::<u32>().ok()).unwrap_or(0);
    let hml = if has(&ws, &n, &["hi", "high", "hitom"]) {
        0
    } else if has(&ws, &n, &["mid", "middle"]) {
        1
    } else if has(&ws, &n, &["low", "lo"]) {
        2
    } else {
        1
    };
    Some((floor as u8, num, hml))
}

/// An articulation from a name (instrument, group, file or folder);
/// toms come out as TOM1 and are ordered later (`order_toms`).
pub fn art_from_name(name: &str) -> Option<u8> {
    let n = norm(name);
    let ws = words(&n);
    if has(
        &ws,
        &n,
        &[
            "choke", "stop", "grab", "mute", "rest", "stopped", "muted", "whisker",
        ],
    ) {
        return None;
    }
    let hat = has(&ws, &n, &["hihat", "hh", "hat", "hats", "hhat"])
        || n.contains("hi hat")
        || n.contains("highhat")
        || n.contains("hihat");
    if hat {
        let pedal = has(&ws, &n, &["pedal", "foot", "chick", "ped", "pdl"]);
        if has(&ws, &n, &["splash", "spl"]) || (pedal && has(&ws, &n, &["open", "op"])) {
            return Some(HAT_SPLASH);
        }
        if pedal {
            return Some(HAT_PEDAL);
        }
        if has(&ws, &n, &["half", "semi", "semiopen", "halfopen", "hlf"]) {
            return Some(HAT_HALF);
        }
        if has(&ws, &n, &["tight", "closedtight"]) {
            return Some(HAT_TIGHT);
        }
        if has(&ws, &n, &["open", "op", "opn", "loose"]) {
            return Some(HAT_OPEN);
        }
        return Some(HAT_CLOSED);
    }
    if has(&ws, &n, &["kick", "kdrum", "bassdrum", "bd", "kik", "bass"]) {
        return Some(KICK);
    }
    if has(
        &ws,
        &n,
        &[
            "sidestick",
            "xstick",
            "crossstick",
            "cross",
            "side",
            "stick",
            "rimclick",
            "rmclk",
            "rimclk",
            "click",
        ],
    ) && !has(&ws, &n, &["ride", "tom"])
    {
        return Some(SNARE_STICK);
    }
    if has(&ws, &n, &["snare", "sd", "sn", "snr"]) {
        if has(&ws, &n, &["rimshot", "rim", "shot", "rims"]) {
            return Some(SNARE_RIM);
        }
        return Some(SNARE);
    }
    if has(&ws, &n, &["ride", "rd"]) {
        if has(&ws, &n, &["bell", "cup"]) {
            return Some(RIDE_BELL);
        }
        if has(&ws, &n, &["edge", "crash", "shank"]) {
            return Some(RIDE_EDGE);
        }
        return Some(RIDE);
    }
    if has(&ws, &n, &["china", "chn"]) {
        return Some(CHINA);
    }
    if has(&ws, &n, &["splash", "spl"]) {
        return Some(SPLASH);
    }
    if has(&ws, &n, &["crash", "cr", "crsh", "cym", "cymbal"]) {
        if has(&ws, &n, &["2", "r", "right", "b"]) {
            return Some(CRASH2);
        }
        return Some(CRASH1);
    }
    if tom_rank(name).is_some() {
        return Some(TOM1);
    }
    if has(&ws, &n, &["tamb", "tambourine", "tambo"]) {
        return Some(TAMBOURINE);
    }
    if has(&ws, &n, &["cowbell", "cow", "cb"]) {
        return Some(COWBELL);
    }
    if has(&ws, &n, &["clap", "handclap"]) {
        return Some(CLAP);
    }
    None
}

/// A name without a hand mark ("snare-Dyn-LH" -> ("snare dyn", 2)):
/// (the rest, 1 right, 2 left), or None without one.
pub fn hand_of(name: &str) -> Option<(String, u8)> {
    let n = norm(name);
    let ws = words(&n);
    let last = ws.last()?;
    let h = match last.as_str() {
        "rh" | "righthand" => 1,
        "lh" | "lefthand" => 2,
        _ => return None,
    };
    Some((ws[..ws.len() - 1].join(" "), h))
}

/// General MIDI drum keys (and the NIRUDRUMS extras of the GM map).
pub fn art_from_gm(key: u8) -> Option<u8> {
    crate::mapping::MAPS[0].target(key).and_then(|t| t.art())
}

// ------------------------------------------------------------ channels

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChanKind {
    /// The piece's own sound (stereo or mono kits): always at full level.
    Direct,
    /// A close mic; pieces other than `home` are bleed.
    Close,
    Overhead,
    Room,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KitChannel {
    pub name: String,
    pub bus: usize,
    /// Left and right gains into the mixer channel.
    pub gl: f32,
    pub gr: f32,
    pub kind: ChanKind,
    /// The pieces this close mic belongs to (bit per piece).
    pub home: u16,
}

/// Mono into a stereo channel: equal power, `pan` -1..1.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let t = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (t.cos(), t.sin())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Mono,
    Left,
    Right,
}

fn side_of(ws: &[String], n: &str) -> Side {
    let last = ws.last().map(String::as_str).unwrap_or("");
    let first = ws.first().map(String::as_str).unwrap_or("");
    let trimmed = n.trim_end();
    if matches!(last, "l" | "left" | "lft") || first == "l" {
        return Side::Left;
    }
    if matches!(last, "r" | "right" | "rgt") || first == "r" {
        return Side::Right;
    }
    // "OHL", "AmbR", "RoomL", "OH_L2".
    let glued = |suffix: char| {
        ws.iter().any(|w| {
            w.len() >= 3
                && w.ends_with(suffix)
                && [
                    "oh", "amb", "room", "rm", "over", "ohs", "far", "hall", "close", "mid",
                ]
                .iter()
                .any(|p| w[..w.len() - 1].ends_with(p))
        })
    };
    if glued('l') {
        return Side::Left;
    }
    if glued('r') {
        return Side::Right;
    }
    let _ = trimmed;
    Side::Mono
}

/// Route every mic channel of a multi-mic kit by its name.
pub fn route_mics(names: &[String]) -> Vec<KitChannel> {
    let normed: Vec<(String, Vec<String>)> = names
        .iter()
        .map(|n| {
            let s = norm(n);
            let w = words(&s);
            (s, w)
        })
        .collect();
    let is_amb = |n: &str, ws: &[String]| {
        has(ws, n, &["amb", "ambience", "ambient", "ambi"]) || n.starts_with("amb")
    };
    let is_far = |n: &str, ws: &[String]| {
        has(
            ws,
            n,
            &[
                "far", "hall", "trash", "crush", "distant", "mono", "rear", "back",
            ],
        ) && !has(ws, n, &["kick", "kdrum", "bd", "snare"])
    };
    let is_room =
        |n: &str, ws: &[String]| has(ws, n, &["room", "rm", "rooms"]) || n.starts_with("room");
    let has_room = normed.iter().any(|(n, w)| is_room(n, w));
    let mut out = Vec::new();
    let mut kick_seen = 0;
    // Toms: order all tom mics first.
    let mut toms: Vec<(usize, (u8, u32, u8))> = normed
        .iter()
        .enumerate()
        .filter_map(|(i, _)| tom_rank(&names[i]).map(|r| (i, r)))
        .collect();
    toms.sort_by_key(|(i, r)| (r.0, r.1, r.2, *i));
    for (i, (n, ws)) in normed.iter().enumerate() {
        let side = side_of(ws, n);
        let (bus, kind, home) = if has(ws, n, &["oh", "overhead", "overheads", "over", "ohs"])
            || n.starts_with("oh")
            || n.contains("overhead")
        {
            (B_OH, ChanKind::Overhead, 0)
        } else if is_far(n, ws) && (is_amb(n, ws) || is_room(n, ws) || has(ws, n, &["far"])) {
            (B_AMB, ChanKind::Room, 0)
        } else if is_amb(n, ws) {
            (if has_room { B_AMB } else { B_ROOM }, ChanKind::Room, 0)
        } else if is_room(n, ws) {
            (B_ROOM, ChanKind::Room, 0)
        } else if let Some(k) = toms.iter().position(|(j, _)| *j == i) {
            (B_TOM1 + k.min(3), ChanKind::Close, 1 << (P_TOM1 + k.min(3)))
        } else {
            match art_from_name(&names[i]) {
                Some(KICK) => {
                    let out_mic = has(
                        ws,
                        n,
                        &[
                            "out", "outside", "front", "sub", "ext", "reso", "fr", "subkick",
                        ],
                    );
                    let in_mic = has(ws, n, &["in", "inside", "beater", "inner", "bk", "back"]);
                    kick_seen += 1;
                    let b = if out_mic || (!in_mic && kick_seen > 1) {
                        B_KICK_OUT
                    } else {
                        B_KICK
                    };
                    (b, ChanKind::Close, 1 << P_KICK)
                }
                Some(SNARE | SNARE_RIM | SNARE_STICK) => {
                    let bot = has(ws, n, &["bot", "bottom", "under", "btm", "bt", "b"]);
                    (
                        if bot { B_SNARE_BOT } else { B_SNARE },
                        ChanKind::Close,
                        1 << P_SNARE,
                    )
                }
                Some(a) if is_hat(a) => (B_HIHAT, ChanKind::Close, 1 << P_HIHAT),
                Some(RIDE | RIDE_BELL | RIDE_EDGE) => (B_RIDE, ChanKind::Close, 1 << P_RIDE),
                Some(a @ (CRASH1 | CRASH2 | CHINA | SPLASH)) => {
                    (B_CYMBALS, ChanKind::Close, 1 << art_piece(a))
                }
                Some(_) => (B_PERC, ChanKind::Close, 1 << P_PERC),
                None => (B_AMB, ChanKind::Room, 0),
            }
        };
        let (gl, gr) = match side {
            Side::Left => (1.0, 0.0),
            Side::Right => (0.0, 1.0),
            Side::Mono => {
                if bus == B_CYMBALS {
                    let p = (0..PIECES)
                        .find(|p| home & (1 << p) != 0)
                        .map(piece_spot_pan)
                        .unwrap_or(0.0);
                    pan_gains(p)
                } else {
                    pan_gains(0.0)
                }
            }
        };
        out.push(KitChannel {
            name: names[i].clone(),
            bus,
            gl,
            gr,
            kind,
            home,
        });
    }
    // A cymbal mic shared by every cymbal piece when there is only one.
    let cym: Vec<usize> = (0..out.len())
        .filter(|&i| out[i].bus == B_CYMBALS)
        .collect();
    if cym.len() == 1 {
        out[cym[0]].home = (1 << P_CRASH1) | (1 << P_CRASH2) | (1 << P_CHINA) | (1 << P_SPLASH);
    }
    out
}

// ------------------------------------------------------------- samples

pub use niruaudio::stream::{FileInfo, ReadBufs};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleChan {
    pub kit_ch: u16,
    pub file: u32,
    pub file_ch: u16,
}

/// One recorded hit: up to `MAX_CH` mic channels from one or more files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub name: String,
    pub chans: Vec<SampleChan>,
    /// All frames (at the kit's rate).
    pub frames: usize,
    /// Frames in RAM.
    pub head_len: usize,
    /// Planar: `chans.len()` blocks of `head_len` frames.
    pub head: Vec<f32>,
    /// Loudness of the hit (peak of the first 30 ms of its loudest mic, dB).
    pub level_db: f32,
    /// The rate the sample plays at: the host's once converted.
    pub rate: f32,
    /// The rate of its files when they are converted to `rate` (0: they
    /// are at `rate`), and their length in frames.
    pub src_rate: u32,
    pub src_frames: usize,
}

impl Sample {
    pub fn streamed(&self) -> bool {
        self.head_len < self.frames
    }
    #[inline]
    pub fn head_ch(&self, c: usize) -> &[f32] {
        &self.head[c * self.head_len..(c + 1) * self.head_len]
    }
}

/// The largest number of mic channels one sample may have.
pub const MAX_CH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub sample: u32,
    /// Linear gain.
    pub gain: f32,
    /// -1 .. 1.
    pub pan: f32,
    /// Semitones.
    pub tune: f32,
    /// Start offset in frames.
    pub offset: usize,
    /// Release (seconds) when choked or cut.
    pub release: f32,
    /// How much velocity changes the level (SFZ amp_veltrack 0..1).
    pub veltrack: f32,
    /// The hand that played it: 0 unknown, 1 right, 2 left.
    pub hand: u8,
}

impl Region {
    pub fn new(sample: u32) -> Region {
        Region {
            sample,
            gain: 1.0,
            pan: 0.0,
            tune: 0.0,
            offset: 0,
            release: 0.0,
            veltrack: 1.0,
            hand: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Velocity range 0..1 (ranged selection).
    pub lo: f32,
    pub hi: f32,
    /// Position 0..1 among the hits (level selection).
    pub level: f32,
    /// Regions of this layer (round robins), indices into `regions`.
    pub rr: Vec<u32>,
    /// Sequential round robin (SFZ seq_length) rather than random.
    pub sequential: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    /// Velocity ranges with round robins (SFZ, Hydrogen, named WAV layers).
    Ranged,
    /// Every hit has a loudness; the closest ones are chosen, never the
    /// same twice in a row (DrumGizmo power values, unnamed WAV folders).
    Level,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    pub name: String,
    pub art: Option<u8>,
    pub piece: usize,
    pub regions: Vec<Region>,
    pub layers: Vec<Layer>,
    pub select: Select,
    /// Choke group (0: none): a hit chokes the voices whose `off_by` is it.
    pub group: u32,
    pub off_by: u32,
    /// Level range of the hits (level selection), dB.
    pub min_db: f32,
    pub max_db: f32,
    /// 2.0: the kit drum it belongs to (its level, tune, pan and curve in
    /// `Trims`); NONE: none.
    pub trim: u16,
}

impl Instrument {
    pub fn new(name: &str, art: Option<u8>) -> Instrument {
        Instrument {
            name: name.to_string(),
            art,
            piece: art.map(art_piece).unwrap_or(P_PERC),
            regions: Vec::new(),
            layers: Vec::new(),
            select: Select::Ranged,
            group: 0,
            off_by: 0,
            min_db: 0.0,
            max_db: 0.0,
            trim: NONE,
        }
    }

    pub fn round_robins(&self) -> usize {
        match self.select {
            Select::Ranged => self.layers.iter().map(|l| l.rr.len()).max().unwrap_or(0),
            Select::Level => 1,
        }
    }
}

pub const NONE: u16 = u16::MAX;

/// A loaded kit. Immutable once built; shared with the audio thread.
#[derive(Debug)]
pub struct KitData {
    pub name: String,
    pub format: &'static str,
    pub path: String,
    pub rate: f32,
    pub files: Vec<FileInfo>,
    pub samples: Vec<Sample>,
    pub channels: Vec<KitChannel>,
    pub instruments: Vec<Instrument>,
    /// The kit's own note map (DrumGizmo midimap, SFZ keys, Hydrogen order).
    pub key_map: [u16; 128],
    /// Articulation to instrument (before fallbacks).
    pub art_map: [u16; ART_COUNT],
    /// Whether any sample streams from disk.
    pub streaming: bool,
    pub head_frames: usize,
    /// The widest sample (mic channels).
    pub max_chans: usize,
    /// Bytes of sample data in RAM.
    pub ram_bytes: usize,
    /// Bytes of all sample data at full length (as 32-bit floats).
    pub full_bytes: usize,
    pub warnings: Vec<String>,
    /// Explicit chokes: a hit on instrument `.0` stops `.1` (DrumGizmo).
    pub chokes: Vec<(u16, u16)>,
    /// Whether a choke group also stops its own instrument (SFZ off_by).
    pub self_choke: bool,
    /// A unique number for the streamer.
    pub id: u32,
    /// Rate converters to the host rate, by the files' rate.
    pub resamplers: Vec<(u32, std::sync::Arc<crate::resample::Resampler>)>,
    /// 2.0: the kit plays its own note map whatever MAPPING says (NIRU-DS
    /// kits: their keys are GM already, plus the extra articulations).
    pub own_map: bool,
    /// 2.0: no made-up room send for drums without room mics (NIRU-DS: a
    /// drum without mic layers has no room signal).
    pub no_synth_room: bool,
    /// 2.0: per kit drum (`Instrument::trim`): the loudness (dB peak of the
    /// close mic, the hardest layer) after MATCH LEVEL.
    pub loudness: Vec<f32>,
}

impl KitData {
    pub fn empty(name: &str) -> KitData {
        KitData {
            name: name.to_string(),
            format: "",
            path: String::new(),
            rate: 48000.0,
            files: Vec::new(),
            samples: Vec::new(),
            channels: Vec::new(),
            instruments: Vec::new(),
            key_map: [NONE; 128],
            art_map: [NONE; ART_COUNT],
            streaming: false,
            head_frames: 0,
            max_chans: 0,
            ram_bytes: 0,
            full_bytes: 0,
            warnings: Vec::new(),
            chokes: Vec::new(),
            self_choke: false,
            id: 0,
            resamplers: Vec::new(),
            own_map: false,
            no_synth_room: false,
            loudness: Vec::new(),
        }
    }

    /// The converter of a sample (None when it plays at its own rate).
    pub fn resampler(&self, smp: &Sample) -> Option<&crate::resample::Resampler> {
        if smp.src_rate == 0 {
            return None;
        }
        self.resamplers
            .iter()
            .find(|(r, _)| *r == smp.src_rate)
            .map(|(_, r)| &**r)
    }

    /// The instrument for an articulation, following fallbacks.
    pub fn for_art(&self, a: u8) -> Option<usize> {
        let mut cur = a;
        for _ in 0..8 {
            let i = self.art_map[cur as usize];
            if i != NONE {
                return Some(i as usize);
            }
            cur = art_fallback(cur)?;
        }
        None
    }

    /// Fill `art_map` from the instruments' articulations; the first one
    /// wins, a second crash becomes Crash 2, toms are put in order.
    pub fn build_art_map(&mut self) {
        order_toms(&mut self.instruments);
        self.art_map = [NONE; ART_COUNT];
        for (i, ins) in self.instruments.iter_mut().enumerate() {
            let Some(mut a) = ins.art else { continue };
            // Nothing to play (files missing): leave the articulation free.
            if ins.layers.is_empty() {
                continue;
            }
            if self.art_map[a as usize] != NONE {
                a = match a {
                    CRASH1 if self.art_map[CRASH2 as usize] == NONE => CRASH2,
                    RIDE if self.art_map[RIDE_EDGE as usize] == NONE => RIDE_EDGE,
                    _ => continue,
                };
                ins.art = Some(a);
                ins.piece = art_piece(a);
            }
            self.art_map[a as usize] = i as u16;
        }
    }

    pub fn piece_has_sound(&self, p: usize) -> bool {
        self.instruments
            .iter()
            .any(|i| i.piece == p && !i.layers.is_empty())
    }
}

/// Toms named Tom 1, Floor Tom, Hi Tom... become Tom 1 to Tom 4 in order.
pub fn order_toms(ins: &mut [Instrument]) {
    let mut toms: Vec<(usize, (u8, u32, u8))> = ins
        .iter()
        .enumerate()
        .filter(|(_, i)| i.art.is_some_and(|a| (TOM1..=TOM4).contains(&a)))
        .filter_map(|(k, i)| tom_rank(&i.name).map(|r| (k, r)))
        .collect();
    toms.sort_by_key(|(k, r)| (r.0, r.1, r.2, *k));
    for (n, (k, _)) in toms.iter().enumerate() {
        let a = TOM1 + (n.min(3) as u8);
        ins[*k].art = Some(a);
        ins[*k].piece = art_piece(a);
    }
}

// ------------------------------------------------------------ selection

/// What the engine remembers per instrument to avoid repeats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// The last three regions played (+1; 0 is none).
    pub last: [u32; 3],
    pub seq: u32,
}

impl History {
    pub fn push(&mut self, r: usize) {
        self.last = [r as u32 + 1, self.last[0], self.last[1]];
        self.seq = self.seq.wrapping_add(1);
    }
    fn penalty(&self, r: usize) -> f32 {
        let r = r as u32 + 1;
        if self.last[0] == r {
            4.0
        } else if self.last[1] == r {
            1.2
        } else if self.last[2] == r {
            0.4
        } else {
            0.0
        }
    }
}

/// Pick a region for a hit at velocity `v` (0..1). `spread` (0..1) widens
/// the choice around the target loudness; `rnd` gives uniform 0..1 values.
/// Returns (region index, extra gain in dB to match the target loudness).
pub fn choose(
    ins: &Instrument,
    v: f32,
    spread: f32,
    hist: &History,
    mut rnd: impl FnMut() -> f32,
) -> Option<(usize, f32)> {
    choose_hand(ins, v, spread, hist, 0, &mut rnd)
}

/// `choose` for a hand (0 any, 1 right, 2 left): kits that recorded each
/// hand separately alternate hands on fast repeats.
pub fn choose_hand(
    ins: &Instrument,
    v: f32,
    spread: f32,
    hist: &History,
    hand: u8,
    mut rnd: impl FnMut() -> f32,
) -> Option<(usize, f32)> {
    let wrong = |r: usize| {
        let h = ins.regions.get(r).map(|x| x.hand).unwrap_or(0);
        if hand != 0 && h != 0 && h != hand {
            0.9
        } else {
            0.0
        }
    };
    if ins.layers.is_empty() {
        return None;
    }
    match ins.select {
        Select::Ranged => {
            let mut li = ins
                .layers
                .iter()
                .position(|l| v >= l.lo && v <= l.hi + 1e-6);
            if li.is_none() {
                // Outside every range: the nearest layer.
                li = ins
                    .layers
                    .iter()
                    .enumerate()
                    .min_by(|a, b| {
                        let da = (a.1.lo - v).abs().min((a.1.hi - v).abs());
                        let db = (b.1.lo - v).abs().min((b.1.hi - v).abs());
                        da.total_cmp(&db)
                    })
                    .map(|(i, _)| i);
            }
            let l = &ins.layers[li?];
            if l.rr.is_empty() {
                return None;
            }
            let n = l.rr.len();
            let r = if l.sequential {
                l.rr[hist.seq as usize % n] as usize
            } else if n == 1 {
                l.rr[0] as usize
            } else {
                // Random, never the last one, rarely the one before.
                let mut best = (f32::MAX, l.rr[0] as usize);
                for &k in &l.rr {
                    let s = hist.penalty(k as usize) + wrong(k as usize) + rnd();
                    if s < best.0 {
                        best = (s, k as usize);
                    }
                }
                best.1
            };
            Some((r, 0.0))
        }
        Select::Level => {
            let sigma = 0.035 + 0.11 * spread.clamp(0.0, 1.0);
            let mut best = (f32::MAX, 0usize);
            for (k, l) in ins.layers.iter().enumerate() {
                let d = (l.level - v) / sigma;
                let r = l.rr.first().copied().unwrap_or(0) as usize;
                let s = d * d + hist.penalty(r) + wrong(r) + 0.6 * rnd();
                if s < best.0 {
                    best = (s, k);
                }
            }
            let l = &ins.layers[best.1];
            let r = *l.rr.first()? as usize;
            // Smooth the steps between hits: aim at the loudness the
            // velocity asks for, within 9 dB of the chosen hit.
            let target = ins.min_db + v.clamp(0.0, 1.0) * (ins.max_db - ins.min_db);
            let have = ins.min_db + l.level * (ins.max_db - ins.min_db);
            Some((r, (target - have).clamp(-9.0, 9.0)))
        }
    }
}

/// Sort an instrument's hits by loudness into level layers.
pub fn level_layers(ins: &mut Instrument, samples: &[Sample]) {
    ins.select = Select::Level;
    let mut lv: Vec<(f32, usize)> = ins
        .regions
        .iter()
        .enumerate()
        .map(|(k, r)| {
            let s = &samples[r.sample as usize];
            (s.level_db + 20.0 * r.gain.max(1e-6).log10(), k)
        })
        .collect();
    lv.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lo = lv.first().map(|x| x.0).unwrap_or(0.0);
    let hi = lv.last().map(|x| x.0).unwrap_or(0.0);
    ins.min_db = lo;
    ins.max_db = hi;
    let span = (hi - lo).max(1e-3);
    ins.layers = lv
        .iter()
        .map(|&(db, k)| Layer {
            lo: 0.0,
            hi: 1.0,
            level: if hi - lo < 1.0 { 1.0 } else { (db - lo) / span },
            rr: vec![k as u32],
            sequential: false,
        })
        .collect();
}

/// 2.0: the most drums a kit can have.
pub const MAX_TRIMS: usize = 64;

/// 2.0: live per drum trims (level dB, tune semitones, pan -1..1, curve
/// -1..1, then the dB of its Room, Crushed, Far and other mic layers),
/// written by the loader thread when the kit text changes only in them,
/// read by the audio thread at every hit.
pub struct Trims {
    v: [[niruaudio::shared::AtomicF32; TRIM_FIELDS]; MAX_TRIMS],
}

pub const TRIM_FIELDS: usize = 8;

/// The trim field of a mic layer's mixer channel.
#[inline]
pub fn mic_field(bus: usize) -> usize {
    match bus {
        B_ROOM => 4,
        B_CRUSHED => 5,
        B_FAR => 6,
        _ => 7,
    }
}

impl Default for Trims {
    fn default() -> Self {
        Trims {
            v: std::array::from_fn(|_| {
                std::array::from_fn(|_| niruaudio::shared::AtomicF32::new(0.0))
            }),
        }
    }
}

impl Trims {
    pub fn set(&self, i: usize, f: usize, v: f32) {
        if let Some(t) = self.v.get(i).and_then(|t| t.get(f)) {
            t.set(v);
        }
    }
    /// Field `f` of drum `i`; 0 for NONE.
    #[inline]
    pub fn get(&self, i: u16, f: usize) -> f32 {
        self.v
            .get(i as usize)
            .and_then(|t| t.get(f))
            .map(|a| a.get())
            .unwrap_or(0.0)
    }
}

/// A velocity through a curve: -1 softer (v^2) .. 0 straight .. 1
/// harder (v^0.5).
#[inline]
pub fn curve_vel(v: f32, curve: f32) -> f32 {
    if curve == 0.0 {
        return v;
    }
    v.clamp(0.0, 1.0).powf(2f32.powf(-curve))
}

/// Bus count check at compile time.
const _: () = assert!(BUSES == 19);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_articulations() {
        for (n, a) in [
            ("Kdrum", KICK),
            ("Kick In", KICK),
            ("Snare", SNARE),
            ("SnareRimshot", SNARE_RIM),
            ("Snare Rim", SNARE_RIM),
            ("Stick", SNARE_STICK),
            ("HihatClosed", HAT_CLOSED),
            ("Hi-Hat Open", HAT_OPEN),
            ("Closed HH", HAT_CLOSED),
            ("Pedal HH", HAT_PEDAL),
            ("hh_semi_open", HAT_HALF),
            ("Hihat Foot Splash", HAT_SPLASH),
            ("Ride", RIDE),
            ("RideBell", RIDE_BELL),
            ("Ride Jazz", RIDE),
            ("CrashL", CRASH1),
            ("Crash 2", CRASH2),
            ("China", CHINA),
            ("Splash", SPLASH),
            ("Tom1", TOM1),
            ("Floor Tom", TOM1),
            ("Tambourine", TAMBOURINE),
            ("Cowbell", COWBELL),
            ("Hand Clap", CLAP),
            ("HH-pdl", HAT_PEDAL),
            ("snare-RmClk", SNARE_STICK),
            ("Floor-LH", TOM1),
        ] {
            assert_eq!(art_from_name(n), Some(a), "{n}");
        }
        assert_eq!(art_from_name("Crash choke"), None);
        assert_eq!(art_from_name("Something"), None);
    }

    #[test]
    fn toms_are_ordered_rack_then_floor() {
        let mut v: Vec<Instrument> = ["Floor Tom", "Tom Hi", "FTom2", "Tom Mid"]
            .iter()
            .map(|n| Instrument::new(n, art_from_name(n)))
            .collect();
        order_toms(&mut v);
        let arts: Vec<u8> = v.iter().map(|i| i.art.unwrap()).collect();
        assert_eq!(arts, [TOM3, TOM1, TOM4, TOM2]);
    }

    #[test]
    fn mics_route_to_sensible_channels() {
        let names: Vec<String> = [
            "AmbL",
            "AmbR",
            "Hihat",
            "Kdrum_back",
            "Kdrum_front",
            "OHL",
            "OHR",
            "Ride",
            "Snare_bottom",
            "Snare_top",
            "Tom1",
            "Tom2",
            "Tom3",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let r = route_mics(&names);
        let bus: Vec<usize> = r.iter().map(|c| c.bus).collect();
        assert_eq!(
            bus,
            [
                B_ROOM,
                B_ROOM,
                B_HIHAT,
                B_KICK,
                B_KICK_OUT,
                B_OH,
                B_OH,
                B_RIDE,
                B_SNARE_BOT,
                B_SNARE,
                B_TOM1,
                B_TOM1 + 1,
                B_TOM1 + 2
            ]
        );
        assert_eq!((r[0].gl, r[0].gr), (1.0, 0.0));
        assert_eq!((r[6].gl, r[6].gr), (0.0, 1.0));
        assert_eq!(r[5].kind, ChanKind::Overhead);
        assert_eq!(r[9].home, 1 << P_SNARE);
        let two: Vec<String> = ["Room L", "Room R", "Amb L", "Amb R", "Kick In", "Kick Sub"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let r = route_mics(&two);
        let bus: Vec<usize> = r.iter().map(|c| c.bus).collect();
        assert_eq!(bus, [B_ROOM, B_ROOM, B_AMB, B_AMB, B_KICK, B_KICK_OUT]);
    }

    fn ranged(n: usize) -> Instrument {
        let mut ins = Instrument::new("t", Some(SNARE));
        for k in 0..n {
            ins.regions.push(Region::new(k as u32));
        }
        ins.layers.push(Layer {
            lo: 0.0,
            hi: 1.0,
            level: 1.0,
            rr: (0..n as u32).collect(),
            sequential: false,
        });
        ins
    }

    #[test]
    fn round_robin_never_repeats() {
        let ins = ranged(3);
        let mut h = History::default();
        let mut s = 1u32;
        let mut rnd = move || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s >> 8) as f32 / 16_777_216.0
        };
        let mut last = usize::MAX;
        let mut counts = [0; 3];
        for _ in 0..300 {
            let (r, _) = choose(&ins, 0.7, 0.5, &h, &mut rnd).unwrap();
            assert_ne!(r, last);
            counts[r] += 1;
            h.push(r);
            last = r;
        }
        assert!(counts.iter().all(|&c| c > 60), "{counts:?}");
    }
}
