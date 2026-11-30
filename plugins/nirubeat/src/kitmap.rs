//! Sample kits from folders of WAV files.
//!
//! A file becomes a drum role by its name (`role_of`): the name is cut into
//! words (at spaces, `_`, `-`, between letters and digits and at a capital
//! after a small letter), and the words are matched against the names drum
//! machines use (BD, Kick, BassDrum, SD, Snare, Rim, CP, CH, OH, HT, Conga,
//! CB, Tamb, CY and so on). A file named only by a number is classified by
//! its sound instead (`role_by_sound`), and only used where no named file
//! fills a voice.
//!
//! The roles then go to NIRUBEAT's twelve voices (`assign`), with the most
//! representative take of each (`pick`), and every voice gets a level that
//! puts it near the loudness of the synthesised voices (`level_for`). The
//! same roles give an SFZ map on General MIDI keys for NIRUDRUMS
//! (`gm_map`).
//!
//! Nothing here runs on the audio thread: the `nirux-audio kits` command
//! and NIRUBEAT's MAKE KIT FROM FOLDER (on the loader thread) call it.
use crate::params::*;
use niruaudio::dsp::{Biquad, Shape};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Kick,
    /// A great drum: taiko, daiko, surdo, timpani, a big tom.
    BigDrum,
    Snare,
    Rim,
    Clap,
    /// A finger snap.
    Snap,
    HatClosed,
    HatPedal,
    HatOpen,
    /// A hi-hat that does not say whether it is open.
    Hat,
    Tom,
    Conga,
    Bongo,
    Timbale,
    /// Tabla, djembe, darbuka, frame drums.
    HandDrum,
    Clave,
    Cowbell,
    Agogo,
    Block,
    Triangle,
    Bell,
    RideBell,
    Tamb,
    Shaker,
    Maraca,
    Cabasa,
    Guiro,
    Crash,
    Ride,
    China,
    Splash,
    Cymbal,
    Gong,
    Perc,
    /// Not a single drum hit (a loop, a fill, a bass note, an effect
    /// that is not percussion): never used.
    Skip,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Kick => "Kick",
            Role::BigDrum => "Big drum",
            Role::Snare => "Snare",
            Role::Rim => "Rim",
            Role::Clap => "Clap",
            Role::Snap => "Snap",
            Role::HatClosed => "Hat closed",
            Role::HatPedal => "Hat pedal",
            Role::HatOpen => "Hat open",
            Role::Hat => "Hat",
            Role::Tom => "Tom",
            Role::Conga => "Conga",
            Role::Bongo => "Bongo",
            Role::Timbale => "Timbale",
            Role::HandDrum => "Hand drum",
            Role::Clave => "Clave",
            Role::Cowbell => "Cowbell",
            Role::Agogo => "Agogo",
            Role::Block => "Block",
            Role::Triangle => "Triangle",
            Role::Bell => "Bell",
            Role::RideBell => "Ride bell",
            Role::Tamb => "Tambourine",
            Role::Shaker => "Shaker",
            Role::Maraca => "Maracas",
            Role::Cabasa => "Cabasa",
            Role::Guiro => "Guiro",
            Role::Crash => "Crash",
            Role::Ride => "Ride",
            Role::China => "China",
            Role::Splash => "Splash",
            Role::Cymbal => "Cymbal",
            Role::Gong => "Gong",
            Role::Perc => "Perc",
            Role::Skip => "Skip",
        }
    }
}

/// What a name says: the role, a height (-1 low, 0 mid, 1 high) when it
/// says one, and how good a take it sounds like (higher is plainer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Named {
    pub role: Role,
    pub height: Option<i8>,
    pub quality: i32,
    /// The name said "floor", "deep" or "big" (a War Drum candidate).
    pub big: bool,
    /// A conga or tom named "mute".
    pub muted: bool,
}

/// The words of a file stem: lower case, cut at non-letters, between
/// letters and digits and before a capital that follows a small letter.
pub fn words(stem: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in stem.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev = None;
            continue;
        }
        if let Some(p) = prev {
            let cut = (p.is_ascii_digit() != c.is_ascii_digit())
                || (p.is_lowercase() && c.is_uppercase());
            if cut && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
        cur.extend(c.to_lowercase());
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn is_num(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| c.is_ascii_digit())
}

/// How a word of a name is matched.
#[derive(Clone, Copy, PartialEq)]
enum M {
    /// The whole word.
    Is,
    /// The word starts with it ("RIDED0", "Agog").
    Starts,
    /// The word contains it ("Bobsnare", "Hndclap").
    Has,
}

/// Words that name a drum, most specific first. `weak` words (a generic
/// "perc", "bass", "cy") give way to a specific word anywhere in the name.
const WORDS: &[(&str, M, Role, bool)] = &[
    ("ridebell", M::Has, Role::RideBell, false),
    ("bassdrum", M::Has, Role::Kick, false),
    ("snaredrum", M::Has, Role::Snare, false),
    ("fingercym", M::Has, Role::Cymbal, false),
    ("fingersnap", M::Has, Role::Snap, false),
    ("handclap", M::Has, Role::Clap, false),
    ("handclp", M::Has, Role::Clap, false),
    ("floortom", M::Has, Role::Tom, false),
    ("deeptom", M::Has, Role::Tom, false),
    ("bigtom", M::Has, Role::Tom, false),
    ("crashcym", M::Has, Role::Crash, false),
    ("ridecym", M::Has, Role::Ride, false),
    ("cymride", M::Has, Role::Ride, false),
    ("woodblock", M::Has, Role::Block, false),
    ("rimshot", M::Has, Role::Rim, false),
    ("sidestick", M::Has, Role::Rim, false),
    ("crosstix", M::Has, Role::Rim, false),
    ("percstk", M::Has, Role::Rim, false),
    ("kick", M::Has, Role::Kick, false),
    ("bdrum", M::Has, Role::Kick, false),
    ("snare", M::Has, Role::Snare, false),
    ("snre", M::Has, Role::Snare, false),
    ("clap", M::Has, Role::Clap, false),
    ("conga", M::Has, Role::Conga, false),
    ("bongo", M::Has, Role::Bongo, false),
    ("cowbel", M::Has, Role::Cowbell, false),
    ("cabasa", M::Has, Role::Cabasa, false),
    ("shaker", M::Has, Role::Shaker, false),
    ("maraca", M::Has, Role::Maraca, false),
    ("tambou", M::Has, Role::Tamb, false),
    ("tambor", M::Has, Role::Tamb, false),
    ("tambur", M::Has, Role::Tamb, false),
    ("timbale", M::Has, Role::Timbale, false),
    ("agogo", M::Has, Role::Agogo, false),
    ("triangle", M::Has, Role::Triangle, false),
    ("crash", M::Has, Role::Crash, false),
    ("splash", M::Has, Role::Splash, false),
    ("china", M::Has, Role::China, false),
    ("chinese", M::Has, Role::China, false),
    ("cymbal", M::Has, Role::Cymbal, false),
    ("timpani", M::Has, Role::BigDrum, false),
    ("taiko", M::Has, Role::BigDrum, false),
    ("daiko", M::Has, Role::BigDrum, false),
    ("surdo", M::Has, Role::BigDrum, false),
    ("djembe", M::Has, Role::HandDrum, false),
    ("darbuka", M::Has, Role::HandDrum, false),
    ("tabla", M::Has, Role::HandDrum, false),
    ("tsuzumi", M::Has, Role::HandDrum, false),
    ("pandiero", M::Has, Role::HandDrum, false),
    ("bodhran", M::Has, Role::HandDrum, false),
    ("guiro", M::Has, Role::Guiro, false),
    ("quijada", M::Has, Role::Guiro, false),
    ("qjada", M::Has, Role::Guiro, false),
    ("clave", M::Has, Role::Clave, false),
    ("castanet", M::Has, Role::Clave, false),
    ("castinet", M::Has, Role::Clave, false),
    ("gong", M::Has, Role::Gong, false),
    ("cup", M::Is, Role::RideBell, false),
    ("kik", M::Starts, Role::Kick, false),
    ("kck", M::Is, Role::Kick, false),
    ("bd", M::Starts, Role::Kick, false),
    ("sd", M::Is, Role::Snare, false),
    ("sn", M::Is, Role::Snare, false),
    ("snr", M::Starts, Role::Snare, false),
    ("snar", M::Starts, Role::Snare, false),
    ("sst", M::Starts, Role::Rim, false),
    ("rs", M::Is, Role::Rim, false),
    ("rim", M::Starts, Role::Rim, false),
    ("stick", M::Starts, Role::Rim, false),
    ("st", M::Is, Role::Rim, false),
    ("xstick", M::Is, Role::Rim, false),
    ("cp", M::Is, Role::Clap, false),
    ("clp", M::Starts, Role::Clap, false),
    ("hcp", M::Is, Role::Clap, false),
    ("snap", M::Starts, Role::Snap, false),
    ("fsnap", M::Is, Role::Snap, false),
    ("finger", M::Is, Role::Snap, false),
    ("tom", M::Starts, Role::Tom, false),
    ("htom", M::Starts, Role::Tom, false),
    ("mtom", M::Starts, Role::Tom, false),
    ("ltom", M::Starts, Role::Tom, false),
    ("etom", M::Starts, Role::Tom, false),
    ("ttom", M::Is, Role::Tom, false),
    ("hitom", M::Is, Role::Tom, false),
    ("lotom", M::Is, Role::Tom, false),
    ("midtom", M::Is, Role::Tom, false),
    ("symtom", M::Starts, Role::Tom, false),
    ("tm", M::Is, Role::Tom, false),
    ("ht", M::Is, Role::Tom, false),
    ("mt", M::Is, Role::Tom, false),
    ("lt", M::Is, Role::Tom, false),
    ("cong", M::Starts, Role::Conga, false),
    ("cnga", M::Is, Role::Conga, false),
    ("cng", M::Starts, Role::Conga, false),
    ("lcnga", M::Is, Role::Conga, false),
    ("mhcng", M::Is, Role::Conga, false),
    ("ohcng", M::Is, Role::Conga, false),
    ("hicon", M::Is, Role::Conga, false),
    ("locon", M::Is, Role::Conga, false),
    ("bngo", M::Starts, Role::Bongo, false),
    ("timb", M::Starts, Role::Timbale, false),
    ("tmbl", M::Starts, Role::Timbale, false),
    ("htimb", M::Is, Role::Timbale, false),
    ("ltimb", M::Is, Role::Timbale, false),
    ("tymp", M::Starts, Role::BigDrum, false),
    ("cowb", M::Starts, Role::Cowbell, false),
    ("cow", M::Is, Role::Cowbell, false),
    ("cb", M::Is, Role::Cowbell, false),
    ("hicow", M::Is, Role::Cowbell, false),
    ("locow", M::Is, Role::Cowbell, false),
    ("agog", M::Starts, Role::Agogo, false),
    ("hagog", M::Is, Role::Agogo, false),
    ("lagog", M::Is, Role::Agogo, false),
    ("clav", M::Starts, Role::Clave, false),
    ("clv", M::Starts, Role::Clave, false),
    ("tri", M::Is, Role::Triangle, false),
    ("block", M::Starts, Role::Block, false),
    ("hiblock", M::Is, Role::Block, false),
    ("loblock", M::Is, Role::Block, false),
    ("wood", M::Starts, Role::Block, false),
    ("log", M::Is, Role::Block, false),
    ("bell", M::Starts, Role::Bell, false),
    ("slbell", M::Is, Role::Bell, false),
    ("tamb", M::Starts, Role::Tamb, false),
    ("tam", M::Is, Role::Tamb, false),
    ("shak", M::Starts, Role::Shaker, false),
    ("caxixi", M::Is, Role::Shaker, false),
    ("mara", M::Starts, Role::Maraca, false),
    ("marca", M::Is, Role::Maraca, false),
    ("crs", M::Starts, Role::Crash, false),
    ("csh", M::Starts, Role::Crash, false),
    ("ride", M::Starts, Role::Ride, false),
    ("rid", M::Is, Role::Ride, false),
    ("rd", M::Is, Role::Ride, false),
    ("ri", M::Is, Role::Ride, false),
    ("chna", M::Is, Role::China, false),
    ("cym", M::Starts, Role::Cymbal, false),
    ("cy", M::Is, Role::Cymbal, true),
    ("bass", M::Is, Role::Kick, true),
    ("sub", M::Is, Role::Kick, true),
    ("boom", M::Starts, Role::Kick, true),
    ("thud", M::Is, Role::Kick, true),
    ("perc", M::Starts, Role::Perc, true),
    ("per", M::Is, Role::Perc, true),
    ("pec", M::Is, Role::Perc, true),
    ("pc", M::Is, Role::Perc, true),
    ("p", M::Is, Role::Perc, true),
    ("percussion", M::Is, Role::Perc, true),
    ("misc", M::Is, Role::Perc, true),
    ("fx", M::Is, Role::Perc, true),
    ("noise", M::Is, Role::Perc, true),
    ("drum", M::Is, Role::Perc, true),
    ("hit", M::Is, Role::Perc, true),
];

/// Names (or words) that are not one drum hit: never used.
const SKIP: &[&str] = &[
    "loop", "groove", "fill", "pattern", "synbass", "scratch", "whistle", "whstl", "cuica",
    "vibra", "kalimba", "talk", "voice", "laser", "bleep", "blip", "glitch", "warble", "stab",
    "chime", "sleigh", "thriller", "boing", "opcl", "clop", "hoo", "uut", "bbend", "flex", "beat",
];

fn word_role(w: &str) -> Option<(Role, bool)> {
    WORDS.iter().find_map(|&(k, m, r, weak)| {
        let hit = match m {
            M::Is => w == k,
            M::Starts => w.starts_with(k),
            M::Has => w.contains(k),
        };
        hit.then_some((r, weak))
    })
}

/// A hi-hat by its words: the hat word and a mark for open, closed or the
/// pedal anywhere in the name ("Hat_O01", "hh brs_op1", "Hi Hat Closed").
fn hat_role(ws: &[String], compact: &str) -> Option<Role> {
    let sub = |p: &str| compact.contains(p);
    let is = |list: &[&str]| ws.iter().any(|w| list.contains(&w.as_str()));
    let starts = |list: &[&str]| ws.iter().any(|w| list.iter().any(|k| w.starts_with(k)));
    if sub("hhtamb") {
        return None;
    }
    if sub("openhat") || sub("openhh") || sub("ophat") || sub("hhopen") || sub("hhv4open") {
        return Some(Role::HatOpen);
    }
    if sub("closedhat")
        || sub("closehat")
        || sub("closedhh")
        || sub("hhclos")
        || sub("clhat")
        || sub("clhh")
    {
        return Some(Role::HatClosed);
    }
    if sub("hhpedal") || sub("pedalhh") {
        return Some(Role::HatPedal);
    }
    if is(&["ohh", "oph", "ophh", "oh", "oht", "hato"]) || starts(&["hho", "ophh"]) {
        return Some(Role::HatOpen);
    }
    if is(&["chh", "chat", "cht", "ch", "hatc", "chhl", "chhs"]) || starts(&["hhc", "chh"]) {
        return Some(Role::HatClosed);
    }
    if is(&["hhp", "hatp", "phh"]) {
        return Some(Role::HatPedal);
    }
    let hat = is(&[
        "hh", "hat", "hats", "hhat", "hihat", "hihats", "halfhat", "hhv", "brighthh",
    ]) || sub("hihat");
    if !hat {
        return None;
    }
    if is(&["o", "op"]) || starts(&["open"]) {
        Some(Role::HatOpen)
    } else if is(&["c", "cl", "cls"]) || starts(&["clos"]) {
        Some(Role::HatClosed)
    } else if is(&["p"]) || starts(&["pedal", "ped"]) {
        Some(Role::HatPedal)
    } else {
        Some(Role::Hat)
    }
}

/// The role a name gives, or None when the name says nothing (a number,
/// a word no drum machine uses for a drum).
pub fn role_of(stem: &str) -> Option<Named> {
    let ws = words(stem);
    let compact: String = stem
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let has = |w: &str| ws.iter().any(|x| x == w);
    let sub = |p: &str| compact.contains(p);
    if !ws.iter().any(|w| !is_num(w)) {
        return None;
    }
    let skip = ws.iter().any(|w| {
        SKIP.iter()
            .any(|k| w.starts_with(k) || (k.len() >= 5 && w.contains(k)))
    }) || (has("bass") && (has("slap") || has("synth") || has("syn")));
    // The 909 tune/attack/decay names: BT0A0D0 (bass), ST0T0S0 (snare).
    let tr909 = |p: u8| {
        let s = compact.as_bytes();
        let d = |c: u8| c.is_ascii_digit() || c == b'a';
        s.len() == 7 && s[0] == p && s[1] == b't' && d(s[2]) && d(s[4]) && d(s[6])
    };
    // A letter and a number: "K1" (Fairlight), "Heavy S2" (RX5).
    let lettered = ws.windows(2).find_map(|p| {
        if !is_num(&p[1]) {
            return None;
        }
        match p[0].as_str() {
            "k" => Some(Role::Kick),
            "s" => Some(Role::Snare),
            "t" => Some(Role::Tom),
            _ => None,
        }
    });
    // The 909 toms: LT0D0 to HTADA (tune and decay 0 to A).
    let tom909 = {
        let s = compact.as_bytes();
        let d = |c: u8| c.is_ascii_digit() || c == b'a';
        if s.len() == 5 && s[1] == b't' && d(s[2]) && s[3] == b'd' && d(s[4]) {
            match s[0] {
                b'l' => Some(-1),
                b'm' => Some(0),
                b'h' => Some(1),
                _ => None,
            }
        } else {
            None
        }
    };
    let mut weak = None;
    let role = if skip {
        Role::Skip
    } else if let Some(r) = hat_role(&ws, &compact) {
        r
    } else if tom909.is_some() {
        Role::Tom
    } else if tr909(b'b') {
        Role::Kick
    } else if tr909(b's') {
        Role::Snare
    } else if let Some(r) = (0..ws.len()).filter(|&i| !is_num(&ws[i])).find_map(|i| {
        // Two words that belong together first ("Bass" "Drum", "Ride"
        // "Bell"), then the word itself; the leftmost drum word wins.
        if let Some(next) = ws.get(i + 1).filter(|w| !is_num(w)) {
            if let Some((r, false)) = word_role(&format!("{}{next}", ws[i])) {
                return Some(r);
            }
        }
        let (r, is_weak) = word_role(&ws[i])?;
        if is_weak {
            weak.get_or_insert(r);
            None
        } else {
            Some(r)
        }
    }) {
        r
    } else if let Some(r) = lettered {
        r
    } else {
        weak?
    };

    // The height a name gives.
    let mut height = None;
    for w in &ws {
        let h = match w.as_str() {
            "lo" | "low" | "l" | "ll" | "lll" | "floor" | "deep" | "big" | "bottom" => Some(-1),
            "mid" | "med" | "medium" | "m" | "mi" => Some(0),
            "hi" | "high" | "h" | "hh" | "hhh" | "top" => Some(1),
            // Words with the height inside them.
            "htom" | "tomhi" | "hitom" | "tomh" | "tomhh" | "symtomhi" | "hiconga" | "hicon"
            | "congah" | "congahh" | "cngah" | "bngoh" | "agogh" | "hagog" | "tmblh" | "htimb"
            | "hiblock" | "conghi" | "bongohi" | "ohcng" | "mhcng" | "hicow" | "tambh"
            | "timbalehi" => Some(1),
            "mtom" | "midtom" | "tomm" | "midconga" | "cngad" => Some(0),
            "ltom" | "tomlo" | "lotom" | "toml" | "tomll" | "symtomlo" | "floortom" | "deeptom"
            | "bigtom" | "lowconga" | "locon" | "congal" | "congall" | "congalll" | "cngal"
            | "bngol" | "agogl" | "lagog" | "tmbll" | "ltimb" | "lcnga" | "loblock" | "conglo"
            | "bongolo" | "locow" | "tambl" | "timbalelo" => Some(-1),
            _ => None,
        };
        if h.is_some() {
            height = h;
        }
    }
    if role == Role::Tom && tom909.is_some() {
        height = tom909;
    }
    if role == Role::Tom && height.is_none() {
        height = ws.iter().find_map(|w| match w.as_str() {
            "ht" => Some(1),
            "mt" => Some(0),
            "lt" => Some(-1),
            _ => None,
        });
    }
    if role == Role::Tom && compact.starts_with("tom") && compact.contains("lo") && height.is_none()
    {
        height = Some(-1);
    }
    let big = has("floor")
        || has("deep")
        || has("big")
        || sub("floortom")
        || sub("bigtom")
        || sub("deeptom");
    let muted = has("mute") || has("muted") || has("mut") || sub("congmut") || has("mhcng");
    Some(Named {
        role,
        height,
        quality: quality(&ws, &compact),
        big,
        muted,
    })
}

/// How plain a take sounds by its name: effects, rooms, rolls and soft
/// hits lose, "real", "dry" and "standard" win.
fn quality(ws: &[String], compact: &str) -> i32 {
    let mut q = 0;
    for w in ws {
        q += match w.as_str() {
            "fx" | "rev" | "reverse" | "verb" | "verby" | "reverb" | "delay" | "roll" | "rolls"
            | "flam" | "loop" | "revamb" | "revbeat" => -3,
            "gate" | "gated" | "amb" | "ambo" | "ambient" | "room" | "dist" | "distort"
            | "distorted" | "od" | "crunch" | "brush" | "brs" | "mute" | "muted" | "dirty"
            | "noisy" | "lofi" | "filter" | "swich" | "swish" => -2,
            "soft" | "lite" | "light" | "ghost" | "long" | "hard" | "heavy" | "hevy" | "huge"
            | "nasty" | "trash" | "splat" | "fat" | "tube" | "eq" | "click" | "klick" | "kl" => -1,
            "real" | "dry" | "std" | "standard" | "orig" | "original" | "normal" | "natural"
            | "acoustic" | "med" | "medium" | "clean" => 1,
            _ => 0,
        };
    }
    if compact.contains("verb") || compact.starts_with("rev") || compact.starts_with("fx") {
        q -= 2;
    }
    q
}

/// What a sound measures like (`analyse`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Features {
    /// Seconds until the level stays 40 dB below the peak.
    pub dur: f32,
    pub peak_db: f32,
    /// RMS over the first 150 ms after the onset, dB.
    pub rms_db: f32,
    /// Energy fractions below 150 Hz, 150 Hz to 1 kHz, 1 to 5 kHz and above.
    pub low: f32,
    pub mid: f32,
    pub upper: f32,
    pub high: f32,
    /// The pitch of the body, Hz (0: none found).
    pub pitch: f32,
    /// Bursts in the first 60 ms (`bursts`).
    pub bursts: u32,
}

/// Measure a mono sound at `rate` Hz.
pub fn analyse(x: &[f32], rate: u32) -> Features {
    let sr = rate.max(1) as f32;
    let peak = x.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
    if x.is_empty() || peak < 1e-6 {
        return Features {
            peak_db: -120.0,
            rms_db: -120.0,
            ..Default::default()
        };
    }
    let peak_db = 20.0 * peak.log10();
    // The onset: the first sample above -30 dB of the peak.
    let onset = x.iter().position(|v| v.abs() > peak * 0.0316).unwrap_or(0);
    // Duration: the last 10 ms block above -40 dB.
    let blk = ((sr * 0.01) as usize).max(1);
    let floor = peak * 0.01;
    let mut last = onset;
    for (k, ch) in x.chunks(blk).enumerate() {
        if ch.iter().any(|v| v.abs() > floor) {
            last = (k + 1) * blk;
        }
    }
    let dur = (last.saturating_sub(onset)) as f32 / sr;
    let win = &x[onset..(onset + (0.15 * sr) as usize).min(x.len())];
    let rms = (win.iter().map(|v| v * v).sum::<f32>() / win.len().max(1) as f32).sqrt();
    let rms_db = 20.0 * rms.max(1e-9).log10();
    // Bands over the first 400 ms.
    let body = &x[onset..(onset + (0.4 * sr) as usize).min(x.len())];
    let mut lp = Biquad::default();
    lp.design(Shape::LowPass, sr, 150.0, 0.707, 0.0);
    let mut lp2 = Biquad::default();
    lp2.design(Shape::LowPass, sr, 1000.0, 0.707, 0.0);
    let mut lp3 = Biquad::default();
    lp3.design(Shape::LowPass, sr, 5000.0, 0.707, 0.0);
    let (mut e0, mut e1, mut e2, mut e3) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for &v in body {
        let a = lp.tick(v);
        let b = lp2.tick(v);
        let c = lp3.tick(v);
        e0 += (a * a) as f64;
        e1 += ((b - a) * (b - a)) as f64;
        e2 += ((c - b) * (c - b)) as f64;
        e3 += ((v - c) * (v - c)) as f64;
    }
    let tot = (e0 + e1 + e2 + e3).max(1e-12);
    Features {
        dur,
        peak_db,
        rms_db,
        low: (e0 / tot) as f32,
        mid: (e1 / tot) as f32,
        upper: (e2 / tot) as f32,
        high: (e3 / tot) as f32,
        pitch: pitch(&x[onset..], sr),
        bursts: bursts(&x[onset..], sr),
    }
}

/// The body's pitch by autocorrelation (40 Hz to 1 kHz) over 15 to 100 ms
/// after the onset; 0 when nothing is clearly periodic.
fn pitch(x: &[f32], sr: f32) -> f32 {
    let a = (0.015 * sr) as usize;
    let b = ((0.1 * sr) as usize).min(x.len());
    if b <= a + 64 {
        return 0.0;
    }
    let w = &x[a..b];
    let e: f32 = w.iter().map(|v| v * v).sum();
    if e < 1e-9 {
        return 0.0;
    }
    let lo = ((sr / 1000.0) as usize).max(1);
    let hi = ((sr / 40.0) as usize).min(w.len() / 2);
    let r = |lag: usize| {
        let n = w.len() - lag;
        let mut s = 0.0;
        for i in 0..n {
            s += w[i] * w[i + lag];
        }
        s / e * (w.len() as f32 / n as f32)
    };
    // Past the first dip below zero, the highest peak is the period (a
    // smooth low sound correlates with itself at every short lag).
    let mut lag = 1;
    while lag < hi && r(lag) > 0.0 {
        lag += 1;
    }
    let mut best = (0.0f32, 0usize);
    for l in lag.max(lo)..hi {
        let v = r(l);
        if v > best.0 {
            best = (v, l);
        }
    }
    if best.0 > 0.5 && best.1 > 0 {
        sr / best.1 as f32
    } else {
        0.0
    }
}

/// How many bursts the first 60 ms have (a hand clap has three or four,
/// a snare one): rises after a dip to half the level before it.
fn bursts(x: &[f32], sr: f32) -> u32 {
    // The noise above 800 Hz in 2 ms steps: the body of a drum does not
    // count, only the bursts of noise.
    let mut hp = Biquad::default();
    hp.design(Shape::HighPass, sr, 800.0, 0.707, 0.0);
    let blk = ((sr * 0.002) as usize).max(1);
    let n = ((0.06 * sr) as usize).min(x.len());
    let y: Vec<f32> = x[..n].iter().map(|&v| hp.tick(v)).collect();
    let env: Vec<f32> = y
        .chunks(blk)
        .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let top = env.iter().fold(0.0f32, |m, &v| m.max(v));
    if top <= 0.0 {
        return 0;
    }
    let (mut n, mut cur, mut armed, mut dip) = (1, 0.0f32, false, 0.0f32);
    for &e in &env {
        if !armed {
            if e > cur {
                cur = e;
            } else if e < 0.5 * cur {
                armed = true;
                dip = e;
            }
        } else {
            dip = dip.min(e);
            if e > 2.0 * dip.max(1e-6) && e > 0.3 * top {
                n += 1;
                armed = false;
                cur = e;
            }
        }
    }
    n
}

/// A role from the sound alone, for files named only by a number.
pub fn role_by_sound(f: &Features) -> Role {
    let lowmid = f.low + f.mid;
    if f.peak_db < -90.0 || f.dur < 0.01 {
        return Role::Skip;
    }
    if f.low > 0.5 && f.dur > 0.08 && (f.pitch == 0.0 || f.pitch < 110.0) {
        return Role::Kick;
    }
    // Long pitched sounds (synth drums, bells): a tom low down, a bell up.
    if f.pitch > 0.0 && f.dur > 0.6 && f.high < 0.3 {
        return if f.pitch < 450.0 {
            Role::Tom
        } else {
            Role::Bell
        };
    }
    if f.high > 0.4 {
        return if f.dur < 0.2 {
            Role::HatClosed
        } else if f.dur < 1.2 {
            Role::HatOpen
        } else {
            Role::Crash
        };
    }
    if lowmid > 0.75 && f.pitch > 60.0 && f.pitch < 450.0 && f.dur > 0.12 {
        return Role::Tom;
    }
    if f.dur < 0.12 && f.pitch > 350.0 {
        return Role::Rim;
    }
    if (f.upper + f.high) > 0.45 && f.dur < 0.6 {
        return if f.bursts >= 3 {
            Role::Clap
        } else {
            Role::Snare
        };
    }
    if f.pitch > 450.0 && f.dur < 0.8 {
        return Role::Cowbell;
    }
    if f.dur > 1.5 && f.upper + f.high > 0.3 {
        return Role::Cymbal;
    }
    Role::Perc
}

/// A sample file and what is known about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cand {
    pub path: PathBuf,
    /// The name without the extension.
    pub stem: String,
    pub role: Role,
    pub height: Option<i8>,
    pub quality: i32,
    pub big: bool,
    pub muted: bool,
    /// The role came from the sound, not the name.
    pub by_sound: bool,
    pub feat: Features,
}

/// Read and measure one file (None: not a readable WAV).
pub fn read_features(path: &Path) -> Option<Features> {
    let bytes = std::fs::read(path).ok()?;
    let wav = crate::wav::parse(&bytes).ok()?;
    let n = wav
        .channels
        .first()?
        .len()
        .min(wav.sample_rate as usize * 6);
    let k = wav.channels.len() as f32;
    let mono: Vec<f32> = (0..n)
        .map(|i| wav.channels.iter().map(|c| c[i]).sum::<f32>() / k)
        .collect();
    Some(analyse(&mono, wav.sample_rate))
}

/// Make candidates from files: by name, or by sound for numbers;
/// `feat` measures a file (the files are read on the caller's thread).
pub fn candidates(files: &[PathBuf], feat: &mut dyn FnMut(&Path) -> Option<Features>) -> Vec<Cand> {
    let mut out = Vec::new();
    for p in files {
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(f) = feat(p) else {
            continue;
        };
        // A name that only says "perc", "fx" or "drum" is heard instead.
        let (role, height, quality, big, muted, by_sound) = match role_of(&stem) {
            Some(n) if n.role == Role::Perc => {
                (role_by_sound(&f), None, n.quality - 4, false, false, true)
            }
            Some(n) => (n.role, n.height, n.quality, n.big, n.muted, false),
            None => (role_by_sound(&f), None, -5, false, false, true),
        };
        if role == Role::Skip || f.peak_db < -90.0 {
            continue;
        }
        out.push(Cand {
            path: p.clone(),
            stem,
            role,
            height,
            quality,
            big,
            muted,
            by_sound,
            feat: f,
        });
    }
    out
}

/// Natural order of names: "Kick2" before "Kick10".
pub fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    words(s)
        .into_iter()
        .map(|w| {
            if is_num(&w) {
                (0, w.parse::<u64>().unwrap_or(u64::MAX), String::new())
            } else {
                (1, 0, w)
            }
        })
        .collect()
}

/// The most representative take among `c` (the plainest names first):
/// one file is itself; of two (velocity layers, a hard and a soft hit)
/// the louder; of more (decay or tune variants, a bank of kicks) the one
/// with the median length.
pub fn pick<'a>(c: &[&'a Cand]) -> Option<&'a Cand> {
    let best_q = c.iter().map(|x| x.quality).max()?;
    let mut top: Vec<&Cand> = c.iter().copied().filter(|x| x.quality == best_q).collect();
    top.sort_by_key(|a| natural_key(&a.stem));
    match top.len() {
        0 => None,
        1 => Some(top[0]),
        2 => {
            if top[1].feat.rms_db > top[0].feat.rms_db + 1.0 {
                Some(top[1])
            } else {
                Some(top[0])
            }
        }
        n => {
            let mut by_len = top.clone();
            by_len.sort_by(|a, b| a.feat.dur.total_cmp(&b.feat.dur));
            Some(by_len[(n - 1) / 2])
        }
    }
}

/// A voice's sample in a kit.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub path: PathBuf,
    pub role: Role,
    pub by_sound: bool,
    /// Semitones (a second tom made from the one tom there is).
    pub tune: f32,
    pub feat: Features,
}

impl Pick {
    fn of(c: &Cand) -> Pick {
        Pick {
            path: c.path.clone(),
            role: c.role,
            by_sound: c.by_sound,
            tune: 0.0,
            feat: c.feat,
        }
    }
}

/// The pitch used to sort drums of one kind low to high: the name's
/// height first, then the measured pitch.
fn sort_key(c: &Cand) -> (i32, i32) {
    (
        c.height.map(|h| h as i32).unwrap_or(0),
        (c.feat.pitch.max(0.0) * 10.0) as i32,
    )
}

/// Which takes a kit prefers: the most representative (`rank` 0), the
/// next ones in turn (a second kit of a big machine), or the takes of a
/// name family ("real", "808") where the family has one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pref {
    pub rank: usize,
    pub family: Option<String>,
}

/// Takes of one kind, the most representative first, then the plainest
/// and most typical ones (quality, then length near the median).
pub fn ranked<'a>(c: &[&'a Cand]) -> Vec<&'a Cand> {
    let Some(first) = pick(c) else {
        return Vec::new();
    };
    let best_q = c.iter().map(|x| x.quality).max().unwrap_or(0);
    let mut lens: Vec<f32> = c.iter().map(|x| x.feat.dur).collect();
    lens.sort_by(f32::total_cmp);
    let median = lens[(lens.len() - 1) / 2];
    let mut rest: Vec<&Cand> = c
        .iter()
        .copied()
        .filter(|x| !std::ptr::eq(*x, first) && x.quality >= best_q - 2)
        .collect();
    rest.sort_by(|a, b| {
        b.quality
            .cmp(&a.quality)
            .then(
                (a.feat.dur - median)
                    .abs()
                    .total_cmp(&(b.feat.dur - median).abs()),
            )
            .then(natural_key(&a.stem).cmp(&natural_key(&b.stem)))
    });
    let mut out = vec![first];
    out.extend(rest);
    out
}

/// The take a kit with preference `p` uses among `c`.
pub fn choose<'a>(c: &[&'a Cand], p: &Pref) -> Option<&'a Cand> {
    if c.is_empty() {
        return None;
    }
    if let Some(f) = &p.family {
        let fam: Vec<&Cand> = c
            .iter()
            .copied()
            .filter(|x| words(&x.stem).iter().any(|w| w == f))
            .collect();
        if !fam.is_empty() {
            return pick(&fam);
        }
    }
    if p.rank == 0 {
        return pick(c);
    }
    let r = ranked(c);
    r.get(p.rank % r.len()).copied()
}

/// Map candidates to the twelve voices. Named files come first; files
/// classified by their sound only fill voices no named file fills.
pub fn assign(cands: &[Cand]) -> [Option<Pick>; VOICES] {
    assign_pref(cands, &Pref::default())
}

/// `assign` with a preference for other takes (`Pref`).
pub fn assign_pref(cands: &[Cand], pref: &Pref) -> [Option<Pick>; VOICES] {
    let named: Vec<&Cand> = cands.iter().filter(|c| !c.by_sound).collect();
    let mut out = assign_from(&named, &mut Vec::new(), pref);
    if out.iter().any(Option::is_none) && cands.iter().any(|c| c.by_sound) {
        let mut used: Vec<PathBuf> = out.iter().flatten().map(|p| p.path.clone()).collect();
        let guessed: Vec<&Cand> = cands
            .iter()
            .filter(|c| c.by_sound && !used.contains(&c.path))
            .collect();
        let extra = assign_from(&guessed, &mut used, pref);
        for (v, e) in extra.into_iter().enumerate() {
            if out[v].is_none() {
                out[v] = e;
            }
        }
        // A guessed kit drum must not be the only one of a pair if a
        // named one is missing: nothing else to do; the kit says which
        // voices were guessed.
    }
    out
}

fn assign_from(cands: &[&Cand], used: &mut Vec<PathBuf>, pref: &Pref) -> [Option<Pick>; VOICES] {
    macro_rules! ch {
        ($c:expr) => {
            choose($c, pref)
        };
    }
    let mut out: [Option<Pick>; VOICES] = Default::default();
    let of = |roles: &[Role], used: &[PathBuf]| -> Vec<&Cand> {
        cands
            .iter()
            .copied()
            .filter(|c| roles.contains(&c.role) && !used.contains(&c.path))
            .collect()
    };
    let take =
        |v: usize, c: Option<&Cand>, used: &mut Vec<PathBuf>, out: &mut [Option<Pick>; VOICES]| {
            if let Some(c) = c {
                used.push(c.path.clone());
                out[v] = Some(Pick::of(c));
                true
            } else {
                false
            }
        };
    // Kick, snare, clap, hats.
    let kicks = of(&[Role::Kick], used);
    let kick = ch!(&kicks);
    take(KICK, kick, used, &mut out);
    let snare = ch!(&of(&[Role::Snare], used));
    take(SNARE, snare, used, &mut out);
    let clap = ch!(&of(&[Role::Clap], used)).or_else(|| ch!(&of(&[Role::Snap], used)));
    take(CLAP, clap, used, &mut out);
    let hc = ch!(&of(&[Role::HatClosed], used));
    if !take(HAT_C, hc, used, &mut out) {
        // A hat that does not say: the shortest is the closed one.
        let mut hats = of(&[Role::Hat], used);
        hats.sort_by(|a, b| a.feat.dur.total_cmp(&b.feat.dur));
        // A bank of hats that do not say: the shortest ones are closed
        // (another kit takes the next short one).
        let short = hats.iter().filter(|h| h.feat.dur < 0.25).count().max(1);
        let h = hats
            .get(pref.rank % short)
            .copied()
            .or_else(|| ch!(&of(&[Role::HatPedal], used)));
        take(HAT_C, h, used, &mut out);
    }
    let ho = ch!(&of(&[Role::HatOpen], used));
    if !take(HAT_O, ho, used, &mut out) {
        let closed = out[HAT_C].as_ref().map(|p| p.feat.dur).unwrap_or(0.0);
        let mut hats = of(&[Role::Hat], used);
        hats.sort_by(|a, b| b.feat.dur.total_cmp(&a.feat.dur));
        let long = hats
            .iter()
            .filter(|h| h.feat.dur > closed * 1.5 && h.feat.dur > 0.15)
            .count();
        let h = if long == 0 {
            None
        } else {
            hats.get(pref.rank % long).copied()
        };
        take(HAT_O, h, used, &mut out);
    }

    // War Drum: a great drum, a floor tom, a second kick, a low conga.
    let war = ch!(&of(&[Role::BigDrum], used))
        .or_else(|| {
            pick(
                &of(&[Role::Tom], used)
                    .into_iter()
                    .filter(|c| c.big)
                    .collect::<Vec<_>>(),
            )
        })
        .or_else(|| {
            // The longest other kick (the boomiest).
            let mut ks: Vec<&Cand> = of(&[Role::Kick], used)
                .into_iter()
                .filter(|k| k.quality >= -2)
                .collect();
            ks.sort_by(|a, b| b.feat.dur.total_cmp(&a.feat.dur));
            if ks.is_empty() {
                None
            } else {
                ks.get(pref.rank % ks.len().min(3)).copied()
            }
        });
    take(WAR, war, used, &mut out);

    // Toms: the lowest and the highest (a single tom also plays high,
    // tuned up a fourth); timbales when there are no toms.
    let mut toms = of(&[Role::Tom], used);
    if toms.is_empty() {
        toms = of(&[Role::Timbale], used);
    }
    // Only the plainest takes ("Fx LtShot" is no low tom).
    if let Some(q) = toms.iter().map(|c| c.quality).max() {
        toms.retain(|c| c.quality >= q - 1);
    }
    if !toms.is_empty() {
        toms.sort_by_key(|c| sort_key(c));
        let lo_h = sort_key(toms[0]).0;
        let hi_h = sort_key(toms[toms.len() - 1]).0;
        let named_heights = toms.iter().any(|c| c.height.is_some());
        let (lo, hi): (Vec<&Cand>, Vec<&Cand>) = if named_heights && lo_h != hi_h {
            (
                toms.iter()
                    .copied()
                    .filter(|c| sort_key(c).0 == lo_h)
                    .collect(),
                toms.iter()
                    .copied()
                    .filter(|c| sort_key(c).0 == hi_h)
                    .collect(),
            )
        } else if toms.len() >= 2 {
            // By measured pitch: the lowest and the highest of a few
            // toms; in a big bank a quarter in from each end (the
            // extremes are often odd ones).
            let n = toms.len();
            if n >= 5 {
                // Another kit moves a step in from each end.
                let off = (n / 4 + pref.rank).min(n / 2 - 1);
                (vec![toms[off]], vec![toms[n - 1 - off]])
            } else {
                (vec![toms[0]], vec![toms[n - 1]])
            }
        } else {
            (vec![toms[0]], Vec::new())
        };
        let l = ch!(&lo);
        take(TOM_LO, l, used, &mut out);
        let h = pick(
            &hi.into_iter()
                .filter(|c| !used.contains(&c.path))
                .collect::<Vec<_>>(),
        );
        if !take(TOM_HI, h, used, &mut out) {
            if let Some(p) = out[TOM_LO].clone() {
                out[TOM_HI] = Some(Pick { tune: 5.0, ..p });
            }
        }
    }
    if out[WAR].is_none() {
        // The lowest of three or more toms, or a low conga.
        let mut rest = of(&[Role::Tom], used);
        rest.sort_by_key(|c| sort_key(c));
        let w = rest.first().copied().or_else(|| {
            let mut cg = of(&[Role::Conga, Role::Bongo], used);
            cg.sort_by_key(|c| sort_key(c));
            cg.first().copied().filter(|c| c.height == Some(-1))
        });
        take(WAR, w, used, &mut out);
    }

    // Frame Drum: a hand drum first, then a rim or a tambourine.
    let frame = {
        let mut cg = of(&[Role::Conga], used);
        cg.retain(|c| !c.muted);
        ch!(&cg)
            .or_else(|| ch!(&of(&[Role::Conga], used)))
            .or_else(|| ch!(&of(&[Role::Bongo], used)))
            .or_else(|| ch!(&of(&[Role::HandDrum], used)))
            .or_else(|| ch!(&of(&[Role::Timbale], used)))
            .or_else(|| ch!(&of(&[Role::Rim], used)))
            .or_else(|| ch!(&of(&[Role::Tamb], used)))
    };
    take(FRAME, frame, used, &mut out);
    // A rim on Metal only when Frame Drum has none (not the same rim
    // twice at two velocities).
    let frame_rim = out[FRAME].as_ref().is_some_and(|p| p.role == Role::Rim);
    let metal_roles: &[Role] = if frame_rim {
        &[
            Role::Cowbell,
            Role::Agogo,
            Role::Clave,
            Role::Block,
            Role::Triangle,
            Role::Bell,
            Role::RideBell,
        ]
    } else {
        &[
            Role::Cowbell,
            Role::Agogo,
            Role::Clave,
            Role::Block,
            Role::Triangle,
            Role::Bell,
            Role::RideBell,
            Role::Rim,
        ]
    };
    let metal = metal_roles.iter().find_map(|r| ch!(&of(&[*r], used)));
    take(METAL, metal, used, &mut out);
    let chain = [
        Role::Shaker,
        Role::Maraca,
        Role::Cabasa,
        Role::Tamb,
        Role::Guiro,
    ]
    .iter()
    .find_map(|r| ch!(&of(&[*r], used)));
    take(CHAIN, chain, used, &mut out);
    let gong = [
        Role::Gong,
        Role::Crash,
        Role::China,
        Role::Cymbal,
        Role::Ride,
        Role::Splash,
    ]
    .iter()
    .find_map(|r| ch!(&of(&[*r], used)));
    take(GONG, gong, used, &mut out);
    // Still empty and a plain percussion hit left: Frame Drum, then Metal.
    for v in [FRAME, METAL, CHAIN] {
        if out[v].is_none() {
            let p = ch!(&of(&[Role::Perc], used));
            take(v, p, used, &mut out);
        }
    }
    out
}

/// Name families: a word (not a drum word) that names takes of at least
/// three kinds of drum, a kick or a snare among them ("real" in
/// "BassDrum_Real", "Sd Real_1", "hh real_cl"; "808"), most kinds first.
pub fn families(cands: &[Cand]) -> Vec<String> {
    let kind = |r: Role| match r {
        Role::Kick => Some(0),
        Role::Snare => Some(1),
        Role::Clap => Some(2),
        Role::HatClosed | Role::HatOpen | Role::Hat | Role::HatPedal => Some(3),
        Role::Tom => Some(4),
        Role::Rim => Some(5),
        Role::Crash | Role::Ride | Role::Cymbal => Some(6),
        _ => None,
    };
    let mut found: Vec<(String, [bool; 7])> = Vec::new();
    for c in cands.iter().filter(|c| !c.by_sound) {
        let Some(k) = kind(c.role) else { continue };
        for w in words(&c.stem) {
            let numeric = is_num(&w);
            let ok = if numeric {
                // Machine names such as 808 and 909, not take numbers.
                w.len() == 3 && !w.starts_with('0')
            } else {
                w.len() >= 3 && word_role(&w).is_none() && !SKIP.iter().any(|s| w.starts_with(s))
            };
            if !ok
                || matches!(
                    w.as_str(),
                    "open" | "closed" | "close" | "hat" | "low" | "high" | "mid"
                )
            {
                continue;
            }
            match found.iter_mut().find(|e| e.0 == w) {
                Some(e) => e.1[k] = true,
                None => {
                    let mut m = [false; 7];
                    m[k] = true;
                    found.push((w, m));
                }
            }
        }
    }
    let mut out: Vec<(String, usize)> = found
        .into_iter()
        .filter(|(_, m)| m[0] || m[1])
        .map(|(w, m)| (w, m.iter().filter(|x| **x).count()))
        .filter(|(_, n)| *n >= 3)
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.into_iter().map(|(w, _)| w).collect()
}

/// How many takes the deepest of kick, snare and closed hat has (how
/// many different kits a machine can give).
pub fn depth(cands: &[Cand]) -> usize {
    [Role::Kick, Role::Snare, Role::HatClosed]
        .iter()
        .map(|r| cands.iter().filter(|c| !c.by_sound && c.role == *r).count())
        .max()
        .unwrap_or(0)
}

/// Up to `max` kits from one set of files, each a different coherent
/// choice: the most representative takes first, then a kit per name
/// family ("Real", "808"), then the next takes of every kind in turn
/// (kit 2 has the second kick, snare and hat). A kit whose kick, snare
/// and closed hat are all the same as an earlier one's is left out.
/// Each comes with its name suffix ("" for the first).
pub fn variants(cands: &[Cand], max: usize) -> Vec<(String, Kit)> {
    let kit = |pref: &Pref| Kit {
        picks: assign_pref(cands, pref),
        files: cands.len(),
    };
    let core = |k: &Kit| [KICK, SNARE, HAT_C].map(|v| k.picks[v].as_ref().map(|p| p.path.clone()));
    let mut out = vec![(String::new(), kit(&Pref::default()))];
    let mut seen = vec![core(&out[0].1)];
    let mut add = |name: String, k: Kit, out: &mut Vec<(String, Kit)>| {
        let c = core(&k);
        if out.len() < max && !seen.contains(&c) {
            seen.push(c);
            out.push((name, k));
        }
    };
    for f in families(cands) {
        let k = kit(&Pref {
            rank: 0,
            family: Some(f.clone()),
        });
        let mut label: String = f.clone();
        if let Some(c) = label.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        add(label, k, &mut out);
    }
    for rank in 1..max * 3 {
        if out.len() >= max {
            break;
        }
        let k = kit(&Pref { rank, family: None });
        let n = out.len() + 1;
        add(format!("{n}"), k, &mut out);
    }
    out
}

/// The loudness each voice is matched to: RMS over the first 150 ms, dB,
/// near the synthesised voices at 0 dB.
pub const TARGET_RMS: [f32; VOICES] = [
    -15.0, -16.0, -17.0, -18.0, -18.0, -18.0, -20.0, -24.0, -24.0, -22.0, -24.0, -24.0,
];

/// A voice level (dB, as the Level knob) for a sample: near the voice's
/// target loudness, its peak at most -3 dBFS, rounded to half a dB.
pub fn level_for(v: usize, f: &Features) -> f32 {
    let mut l = TARGET_RMS[v] - f.rms_db;
    l = l.min(-3.0 - f.peak_db);
    ((l * 2.0).round() / 2.0).clamp(-47.5, 6.0)
}

/// A kit made from a folder: a sample (or none) per voice and its level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kit {
    pub picks: [Option<Pick>; VOICES],
    /// Files considered (WAV files that read).
    pub files: usize,
}

impl Kit {
    pub fn mapped(&self) -> usize {
        self.picks.iter().filter(|p| p.is_some()).count()
    }

    pub fn guessed(&self) -> usize {
        self.picks.iter().flatten().filter(|p| p.by_sound).count()
    }

    /// The parameter values: defaults, each sample voice at its level
    /// (and tune), and the voices without a sample muted, so the kit
    /// plays only its own sounds (unmute one to hear its synth again).
    pub fn values(&self) -> Vec<f32> {
        let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
        for (voice, p) in self.picks.iter().enumerate() {
            match p {
                Some(p) => {
                    v[voice_param(voice, F_LEVEL)] = level_for(voice, &p.feat);
                    v[voice_param(voice, F_TUNE)] = p.tune;
                }
                None => v[voice_param(voice, F_MUTE)] = 1.0,
            }
        }
        v
    }
}

/// Every WAV file under `dir`, `depth` levels down, in natural order.
pub fn wav_files(dir: &Path, depth: usize) -> Vec<PathBuf> {
    fn walk(d: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                if depth > 0 {
                    walk(&p, depth - 1, out);
                }
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| x.eq_ignore_ascii_case("wav"))
            {
                out.push(p);
            }
            if out.len() >= 5000 {
                return;
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, depth, &mut out);
    out.sort_by_key(|a| natural_key(&a.to_string_lossy()));
    out
}

/// Make a kit from files (measured on this thread).
pub fn kit_from_files(files: &[PathBuf]) -> Kit {
    let cands = candidates(files, &mut |p| read_features(p));
    Kit {
        files: cands.len(),
        picks: assign(&cands),
    }
}

/// An SFZ map for NIRUDRUMS: (key, label, candidate indices). The General
/// MIDI keys get the kit's takes and the best take of every other kind;
/// every sound left over goes to keys 84 to 127 (`EXTRA_KEYS`), grouped by
/// kind (kicks first, then snares, claps, rims, hats, toms, percussion and
/// cymbals); when there are more of them than keys, a key plays several
/// sounds of one kind in turn (a round robin). No file is lost and none
/// is on two keys.
pub fn gm_map(cands: &[Cand], kit: &Kit) -> Vec<(u8, String, Vec<usize>)> {
    let mut out: Vec<(u8, String, Vec<usize>)> = gm_main(cands, kit)
        .into_iter()
        .map(|(k, l, i)| (k, l, vec![i]))
        .collect();
    let used: Vec<usize> = out.iter().flat_map(|e| e.2.clone()).collect();
    let keys: Vec<u8> = EXTRA_KEYS
        .filter(|k| !out.iter().any(|e| e.0 == *k))
        .collect();
    let mut groups: Vec<(Role, Vec<usize>)> = Vec::new();
    for r in EXTRA_ORDER {
        let mut ix: Vec<usize> = (0..cands.len())
            .filter(|i| cands[*i].role == *r && !used.contains(i))
            .collect();
        ix.sort_by_key(|&i| natural_key(&cands[i].stem));
        if !ix.is_empty() {
            groups.push((*r, ix));
        }
    }
    groups.truncate(keys.len());
    let total: usize = groups.iter().map(|g| g.1.len()).sum();
    if total == 0 {
        return out;
    }
    // Keys per kind: one per sound when they fit, else shared fairly.
    let mut per: Vec<usize> = if total <= keys.len() {
        groups.iter().map(|g| g.1.len()).collect()
    } else {
        groups
            .iter()
            .map(|g| (keys.len() * g.1.len() / total).max(1))
            .collect()
    };
    while per.iter().sum::<usize>() > keys.len() {
        if let Some(i) = (0..per.len())
            .filter(|&i| per[i] > 1)
            .max_by_key(|&i| per[i])
        {
            per[i] -= 1;
        } else {
            break;
        }
    }
    while total > keys.len() && per.iter().sum::<usize>() < keys.len() {
        let i = (0..per.len())
            .max_by(|&a, &b| {
                let x = groups[a].1.len() as f32 / per[a] as f32;
                let y = groups[b].1.len() as f32 / per[b] as f32;
                x.total_cmp(&y)
            })
            .unwrap_or(0);
        per[i] += 1;
    }
    let mut k = 0;
    for ((r, ix), n) in groups.iter().zip(per) {
        for j in 0..n {
            let mine: Vec<usize> = ix.iter().copied().skip(j).step_by(n).collect();
            if mine.is_empty() || k >= keys.len() {
                continue;
            }
            out.push((keys[k], format!("{} extra {}", r.label(), j + 1), mine));
            k += 1;
        }
    }
    out.sort_by_key(|e| e.0);
    out
}

/// The keys of the sounds an SFZ map has beyond General MIDI.
pub const EXTRA_KEYS: std::ops::RangeInclusive<u8> = 84..=127;

/// The order kinds of extra sounds take the keys from 84 up.
const EXTRA_ORDER: &[Role] = &[
    Role::Kick,
    Role::BigDrum,
    Role::Snare,
    Role::Clap,
    Role::Snap,
    Role::Rim,
    Role::HatClosed,
    Role::HatPedal,
    Role::Hat,
    Role::HatOpen,
    Role::Tom,
    Role::Conga,
    Role::Bongo,
    Role::Timbale,
    Role::HandDrum,
    Role::Cowbell,
    Role::Agogo,
    Role::Clave,
    Role::Block,
    Role::Triangle,
    Role::Bell,
    Role::Tamb,
    Role::Shaker,
    Role::Maraca,
    Role::Cabasa,
    Role::Guiro,
    Role::Perc,
    Role::Crash,
    Role::Cymbal,
    Role::China,
    Role::Splash,
    Role::Ride,
    Role::RideBell,
    Role::Gong,
];

/// The General MIDI part of `gm_map`: (key, label, candidate index).
fn gm_main(cands: &[Cand], kit: &Kit) -> Vec<(u8, String, usize)> {
    let mut out: Vec<(u8, String, usize)> = Vec::new();
    let mut used: Vec<usize> = Vec::new();
    let idx_of = |p: &Path| cands.iter().position(|c| c.path == p);
    let put = |key: u8,
               label: &str,
               i: Option<usize>,
               out: &mut Vec<(u8, String, usize)>,
               used: &mut Vec<usize>| {
        if let Some(i) = i {
            if !out.iter().any(|e| e.0 == key) && !used.contains(&i) {
                out.push((key, label.to_string(), i));
                used.push(i);
            }
        }
    };
    // The voices of the NIRUBEAT kit keep their takes.
    let voice_key: [(usize, u8, &str); 9] = [
        (KICK, 36, "Kick"),
        (SNARE, 38, "Snare"),
        (CLAP, 39, "Clap"),
        (HAT_C, 42, "Hat closed"),
        (HAT_O, 46, "Hat open"),
        (WAR, 35, "Kick 2"),
        (METAL, 56, "Cowbell"),
        (CHAIN, 82, "Shaker"),
        (GONG, 49, "Crash"),
    ];
    for (v, key, label) in voice_key {
        if let Some(p) = &kit.picks[v] {
            if p.tune != 0.0 {
                continue;
            }
            let label = match (v, p.role) {
                (WAR, Role::Kick) => "Kick 2",
                (WAR, _) | (METAL, _) | (CHAIN, _) | (GONG, _) => p.role.label(),
                _ => label,
            };
            let key = match (v, p.role) {
                (METAL, r) => gm_key(r, None).unwrap_or(key),
                (CHAIN, r) => gm_key(r, None).unwrap_or(key),
                (GONG, r) => gm_key(r, None).unwrap_or(key),
                (WAR, Role::Kick) | (WAR, Role::BigDrum) => 35,
                (WAR, r) => gm_key(r, None).unwrap_or(key),
                _ => key,
            };
            put(key, label, idx_of(&p.path), &mut out, &mut used);
        }
    }
    // Toms: up to six, low to high.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let toms: Vec<usize> = (0..cands.len())
        .filter(|&i| cands[i].role == Role::Tom && !used.contains(&i))
        .collect();
    for &i in &toms {
        let key = tom_group(&cands[i]);
        match groups.iter_mut().find(|g| tom_group(&cands[g[0]]) == key) {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    let mut reps: Vec<usize> = groups
        .iter()
        .filter_map(|g| {
            let cs: Vec<&Cand> = g.iter().map(|&i| &cands[i]).collect();
            pick(&cs).and_then(|c| idx_of(&c.path))
        })
        .collect();
    reps.sort_by_key(|&i| sort_key(&cands[i]));
    if reps.len() > 6 {
        let n = reps.len();
        reps = (0..6).map(|k| reps[k * (n - 1) / 5]).collect();
    }
    let keys: &[u8] = match reps.len() {
        1 => &[45],
        2 => &[45, 50],
        3 => &[43, 47, 50],
        4 => &[41, 45, 47, 50],
        5 => &[41, 43, 45, 48, 50],
        _ => &[41, 43, 45, 47, 48, 50],
    };
    for (k, &i) in reps.iter().enumerate() {
        put(
            keys[k],
            &format!("Tom {}", k + 1),
            Some(i),
            &mut out,
            &mut used,
        );
    }
    // The rest: the best take of each role on its key.
    let roles = [
        Role::Rim,
        Role::HatPedal,
        Role::Snare,
        Role::Crash,
        Role::Cymbal,
        Role::Ride,
        Role::RideBell,
        Role::China,
        Role::Splash,
        Role::Tamb,
        Role::Cowbell,
        Role::Conga,
        Role::Bongo,
        Role::Timbale,
        Role::Agogo,
        Role::Cabasa,
        Role::Maraca,
        Role::Clave,
        Role::Block,
        Role::Triangle,
        Role::Shaker,
        Role::Gong,
        Role::Kick,
        Role::BigDrum,
        Role::Clap,
        Role::HatClosed,
        Role::HatOpen,
    ];
    for r in roles {
        for h in [Some(1i8), Some(-1), None] {
            let mut second = false;
            let Some(mut key) = gm_key(r, h) else {
                continue;
            };
            if out.iter().any(|e| e.0 == key) {
                // A second crash or snare has a key of its own.
                match second_key(r) {
                    Some(k) if !out.iter().any(|e| e.0 == k) => {
                        key = k;
                        second = true;
                    }
                    _ => continue,
                }
            }
            let cs: Vec<&Cand> = cands
                .iter()
                .enumerate()
                .filter(|(i, c)| {
                    c.role == r
                        && !used.contains(i)
                        && (h.is_none() || c.height == h || c.height.is_none())
                })
                .map(|(_, c)| c)
                .collect();
            let label = match h {
                _ if second => format!("{} 2", r.label()),
                Some(1) if has_pair(r) => format!("{} high", r.label()),
                Some(-1) if has_pair(r) => format!("{} low", r.label()),
                _ => r.label().to_string(),
            };
            put(
                key,
                &label,
                pick(&cs).and_then(|c| idx_of(&c.path)),
                &mut out,
                &mut used,
            );
        }
    }
    out.sort_by_key(|e| e.0);
    out
}

/// The General MIDI key for a second drum of a kind.
fn second_key(r: Role) -> Option<u8> {
    match r {
        Role::Crash | Role::Cymbal => Some(57),
        Role::Snare => Some(40),
        Role::Ride => Some(59),
        Role::Kick | Role::BigDrum => Some(35),
        _ => None,
    }
}

fn has_pair(r: Role) -> bool {
    matches!(
        r,
        Role::Conga | Role::Bongo | Role::Timbale | Role::Agogo | Role::Block
    )
}

fn tom_group(c: &Cand) -> String {
    if let Some(h) = c.height {
        return format!("h{h}");
    }
    // "Tom1", "Tom 2a Hi": the first number names the drum.
    match words(&c.stem).into_iter().find(|w| is_num(w)) {
        Some(n) => format!("n{}", n.trim_start_matches('0')),
        None => c.stem.to_lowercase(),
    }
}

/// The General MIDI key of a role (`height` for the pairs: 1 high,
/// -1 low).
pub fn gm_key(r: Role, height: Option<i8>) -> Option<u8> {
    let hi = height != Some(-1);
    Some(match r {
        Role::Kick => 36,
        Role::BigDrum => 35,
        Role::Snare => 38,
        Role::Rim => 37,
        Role::Clap => 39,
        Role::HatClosed => 42,
        Role::HatPedal => 44,
        Role::HatOpen => 46,
        Role::Crash => 49,
        Role::Cymbal => 49,
        Role::Ride => 51,
        Role::RideBell => 53,
        Role::China => 52,
        Role::Splash => 55,
        Role::Tamb => 54,
        Role::Cowbell => 56,
        Role::Bongo => {
            if hi {
                60
            } else {
                61
            }
        }
        Role::Conga => {
            if hi {
                63
            } else {
                64
            }
        }
        Role::Timbale => {
            if hi {
                65
            } else {
                66
            }
        }
        Role::Agogo => {
            if hi {
                67
            } else {
                68
            }
        }
        Role::Cabasa => 69,
        Role::Maraca => 70,
        Role::Clave => 75,
        Role::Block => {
            if hi {
                76
            } else {
                77
            }
        }
        Role::Triangle => 81,
        Role::Shaker => 82,
        Role::Gong => 52,
        _ => return None,
    })
}
