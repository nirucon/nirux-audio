//! Amp and cab voicings as data: a small TOML subset (sections, numbers,
//! strings, booleans and arrays of numbers) parsed into the structures the
//! engine plays. The built-in amps and cabs are files in `data/`, and a
//! preset pack can bring more of the same kind (see `packs.rs`), so a new
//! amp built from the engine's blocks needs no new plugin.
//!
//! An amp file:
//!
//! ```toml
//! id = "fjord"            # unique within its pack
//! name = "FJORD"          # on the amp's front
//! family = "modern"       # british, american, modern, clean, chime, raw, bass
//! tagline = "..."         # one line under the name
//! tubes = "both"          # default power tubes: 6l6, el34, both, el84, ss
//! panel = "#202328"       # skin colours: panel, face, knob, lamp, logo, text
//! stack = "fmv"           # fmv (passive, with r1..r4, c1..c3) or active
//! ...
//! [channel1]              # up to four channels
//! name = "BREAKUP"
//! gain = [24, 20, 18]     # dB per triode stage
//! ...
//! ```
//!
//! Every key has a default, so a pack only writes what it changes. The
//! keys are documented in NOTES.md.

/// A parsed value.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Num(f64),
    Str(String),
    Bool(bool),
    List(Vec<f64>),
}

/// A parsed file: the top-level keys, then each section's.
#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub top: Vec<(String, Val)>,
    pub sections: Vec<(String, Vec<(String, Val)>)>,
}

fn parse_num(s: &str) -> Option<f64> {
    let s = s.trim().replace('_', "");
    s.parse::<f64>().ok()
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    v.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(v)
        .replace("\\\"", "\"")
}

/// Strip a comment that is not inside a string.
fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

/// Parse the TOML subset; errors name the line.
pub fn parse(text: &str) -> Result<Doc, String> {
    let mut doc = Doc::default();
    let mut cur: Option<usize> = None;
    for (n, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            doc.sections.push((name.trim().to_string(), Vec::new()));
            cur = Some(doc.sections.len() - 1);
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("line {}: expected key = value", n + 1));
        };
        let key = k.trim().to_string();
        let v = v.trim();
        let val = if v.starts_with('"') {
            Val::Str(unquote(v))
        } else if v == "true" || v == "false" {
            Val::Bool(v == "true")
        } else if let Some(inner) = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let mut out = Vec::new();
            for part in inner.split(',') {
                let p = part.trim();
                if p.is_empty() {
                    continue;
                }
                out.push(parse_num(p).ok_or_else(|| format!("line {}: not a number", n + 1))?);
            }
            Val::List(out)
        } else {
            Val::Num(parse_num(v).ok_or_else(|| format!("line {}: not a number", n + 1))?)
        };
        match cur {
            Some(i) => doc.sections[i].1.push((key, val)),
            None => doc.top.push((key, val)),
        }
    }
    Ok(doc)
}

/// Lookup helpers over a list of keys.
pub struct Keys<'a>(pub &'a [(String, Val)]);

impl Keys<'_> {
    fn get(&self, k: &str) -> Option<&Val> {
        self.0
            .iter()
            .rev()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v)
    }
    pub fn num(&self, k: &str, d: f64) -> f64 {
        match self.get(k) {
            Some(Val::Num(v)) => *v,
            Some(Val::Bool(b)) => f64::from(u8::from(*b)),
            _ => d,
        }
    }
    pub fn f(&self, k: &str, d: f32) -> f32 {
        self.num(k, d as f64) as f32
    }
    pub fn str(&self, k: &str, d: &str) -> String {
        match self.get(k) {
            Some(Val::Str(s)) => s.clone(),
            _ => d.to_string(),
        }
    }
    pub fn list(&self, k: &str) -> Option<Vec<f64>> {
        match self.get(k) {
            Some(Val::List(v)) => Some(v.clone()),
            Some(Val::Num(v)) => Some(vec![*v]),
            _ => None,
        }
    }
}

/// A colour from "#rrggbb".
pub fn color(s: &str, d: (u8, u8, u8)) -> (u8, u8, u8) {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return d;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    match (p(0), p(2), p(4)) {
        (Some(r), Some(g), Some(b)) => (r, g, b),
        _ => d,
    }
}

// ---- Amps -------------------------------------------------------------------------

pub const MAX_STAGES: usize = 6;
pub const MAX_CHANNELS: usize = 4;

/// Power tube characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tubes {
    T6L6,
    El34,
    Both,
    El84,
    Solid,
}

impl Tubes {
    pub fn from_name(s: &str) -> Tubes {
        match s.to_ascii_lowercase().as_str() {
            "el34" => Tubes::El34,
            "both" => Tubes::Both,
            "el84" => Tubes::El84,
            "ss" | "solid" | "solid state" => Tubes::Solid,
            _ => Tubes::T6L6,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Tubes::T6L6 => "6L6",
            Tubes::El34 => "EL34",
            Tubes::Both => "6L6+EL34",
            Tubes::El84 => "EL84",
            Tubes::Solid => "SOLID STATE",
        }
    }
}

/// One triode stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    /// Gain into the stage, dB.
    pub gain_db: f32,
    /// Operating point: positive leans to grid conduction (earlier, harder
    /// clipping on the positive side), negative toward cutoff.
    pub bias: f32,
    /// The coupling capacitor before the stage (high-pass), Hz.
    pub hp: f32,
    /// The Miller and plate roll-off after the stage (low-pass), Hz.
    pub lp: f32,
    /// The cathode bypass capacitor: a low shelf (frequency, dB) below
    /// which the stage has less gain (0 dB: fully bypassed).
    pub shelf_hz: f32,
    pub shelf_db: f32,
    /// Blocking: how far loud notes push the bias (sputter and bloom).
    pub blocking: f32,
    /// Saturation knees, positive and negative half.
    pub knee_pos: f32,
    pub knee_neg: f32,
}

impl Default for Stage {
    fn default() -> Self {
        Stage {
            gain_db: 20.0,
            bias: 0.0,
            hp: 30.0,
            lp: 12000.0,
            shelf_hz: 0.0,
            shelf_db: 0.0,
            blocking: 0.2,
            knee_pos: 0.55,
            knee_neg: 1.4,
        }
    }
}

/// A channel of an amp.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub name: String,
    /// A high-pass at the input, Hz (tightens high gain).
    pub tight: f32,
    /// The gain knob's range, dB, and the stage it sits before.
    pub drive_lo: f32,
    pub drive_hi: f32,
    pub drive_at: usize,
    /// A voicing peak before the stages (frequency, dB, Q).
    pub mid_hz: f32,
    pub mid_db: f32,
    pub mid_q: f32,
    /// The bright switch: a high shelf (frequency, dB).
    pub bright_hz: f32,
    pub bright_db: f32,
    pub stages: Vec<Stage>,
    /// Gain after the tone stack into the power amp, dB.
    pub stack_db: f32,
    /// A trim for this channel, dB (level matching between channels).
    pub trim_db: f32,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            name: "NORMAL".into(),
            tight: 20.0,
            drive_lo: -12.0,
            drive_hi: 18.0,
            drive_at: 1,
            mid_hz: 800.0,
            mid_db: 0.0,
            mid_q: 0.7,
            bright_hz: 3000.0,
            bright_db: 6.0,
            stages: vec![Stage::default(), Stage::default()],
            stack_db: 12.0,
            trim_db: 0.0,
        }
    }
}

/// The tone stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stack {
    /// The passive Fender/Marshall/Vox network (David Yeh's analysis):
    /// R1 treble pot, R2 bass pot, R3 mid pot, R4 slope resistor, C1 to C3.
    Fmv {
        r1: f64,
        r2: f64,
        r3: f64,
        r4: f64,
        c1: f64,
        c2: f64,
        c3: f64,
    },
    /// Active shelves and a mid peak (bass amps, solid state).
    Active {
        bass_hz: f32,
        mid_hz: f32,
        treble_hz: f32,
        range_db: f32,
        mid_q: f32,
    },
}

/// A whole amp.
#[derive(Clone, Debug, PartialEq)]
pub struct AmpVoicing {
    pub id: String,
    pub name: String,
    pub family: String,
    pub tagline: String,
    pub tubes: Tubes,
    /// Skin colours.
    pub panel: (u8, u8, u8),
    pub face: (u8, u8, u8),
    pub knob: (u8, u8, u8),
    pub lamp: (u8, u8, u8),
    pub logo: (u8, u8, u8),
    pub text: (u8, u8, u8),
    pub stack: Stack,
    /// The mid knob's span on the stack's mid pot (0..1 each).
    pub mid_lo: f32,
    pub mid_hi: f32,
    /// Power amp: drive range of the master knob (dB), sag, presence and
    /// depth corners, the output transformer's band.
    pub power_lo: f32,
    pub power_hi: f32,
    pub sag: f32,
    pub presence_hz: f32,
    pub presence_db: f32,
    pub depth_hz: f32,
    pub depth_db: f32,
    pub xfmr_lo: f32,
    pub xfmr_hi: f32,
    pub trim_db: f32,
    pub channels: Vec<Channel>,
}

fn stages_from(k: &Keys) -> Vec<Stage> {
    let gains = k.list("gain").unwrap_or_else(|| vec![20.0, 20.0]);
    let n = gains.len().clamp(1, MAX_STAGES);
    let pick = |key: &str, i: usize, d: f32| -> f32 {
        match k.list(key) {
            Some(v) if !v.is_empty() => *v.get(i).unwrap_or(v.last().unwrap()) as f32,
            _ => d,
        }
    };
    let base = Stage::default();
    (0..n)
        .map(|i| Stage {
            gain_db: gains[i] as f32,
            bias: pick("bias", i, base.bias),
            hp: pick("hp", i, base.hp),
            lp: pick("lp", i, base.lp),
            shelf_hz: pick("shelf_hz", i, base.shelf_hz),
            shelf_db: pick("shelf_db", i, base.shelf_db),
            blocking: pick("blocking", i, base.blocking),
            knee_pos: pick("knee_pos", i, base.knee_pos),
            knee_neg: pick("knee_neg", i, base.knee_neg),
        })
        .collect()
}

/// An amp from its file.
pub fn amp_from_text(text: &str) -> Result<AmpVoicing, String> {
    let doc = parse(text)?;
    let t = Keys(&doc.top);
    let id = t.str("id", "");
    if id.is_empty() {
        return Err("the amp has no id".into());
    }
    let stack = if t.str("stack", "fmv") == "active" {
        Stack::Active {
            bass_hz: t.f("bass_hz", 80.0),
            mid_hz: t.f("mid_hz", 700.0),
            treble_hz: t.f("treble_hz", 3500.0),
            range_db: t.f("range_db", 12.0),
            mid_q: t.f("mid_q", 0.8),
        }
    } else {
        Stack::Fmv {
            r1: t.num("r1", 250e3),
            r2: t.num("r2", 1e6),
            r3: t.num("r3", 25e3),
            r4: t.num("r4", 56e3),
            c1: t.num("c1", 250e-12),
            c2: t.num("c2", 20e-9),
            c3: t.num("c3", 20e-9),
        }
    };
    let mut channels = Vec::new();
    for (name, keys) in &doc.sections {
        if !name.starts_with("channel") || channels.len() >= MAX_CHANNELS {
            continue;
        }
        let k = Keys(keys);
        let d = Channel::default();
        channels.push(Channel {
            name: k.str("name", &d.name),
            tight: k.f("tight", d.tight),
            drive_lo: k.f("drive_lo", d.drive_lo),
            drive_hi: k.f("drive_hi", d.drive_hi),
            drive_at: (k.num("drive_at", d.drive_at as f64).max(0.0) as usize).min(MAX_STAGES),
            mid_hz: k.f("mid_hz", d.mid_hz),
            mid_db: k.f("mid_db", d.mid_db),
            mid_q: k.f("mid_q", d.mid_q),
            bright_hz: k.f("bright_hz", d.bright_hz),
            bright_db: k.f("bright_db", d.bright_db),
            stages: stages_from(&k),
            stack_db: k.f("stack_db", d.stack_db),
            trim_db: k.f("trim_db", d.trim_db),
        });
    }
    if channels.is_empty() {
        channels.push(Channel::default());
    }
    Ok(AmpVoicing {
        id,
        name: t.str("name", "AMP"),
        family: t.str("family", "british"),
        tagline: t.str("tagline", ""),
        tubes: Tubes::from_name(&t.str("tubes", "6l6")),
        panel: color(&t.str("panel", ""), (32, 30, 30)),
        face: color(&t.str("face", ""), (180, 170, 150)),
        knob: color(&t.str("knob", ""), (24, 24, 24)),
        lamp: color(&t.str("lamp", ""), (255, 60, 30)),
        logo: color(&t.str("logo", ""), (230, 220, 200)),
        text: color(&t.str("text", ""), (20, 20, 20)),
        stack,
        mid_lo: t.f("mid_lo", 0.0).clamp(0.0, 1.0),
        mid_hi: t.f("mid_hi", 1.0).clamp(0.0, 1.0),
        power_lo: t.f("power_lo", -18.0),
        power_hi: t.f("power_hi", 12.0),
        sag: t.f("sag", 0.5),
        presence_hz: t.f("presence_hz", 3500.0),
        presence_db: t.f("presence_db", 6.0),
        depth_hz: t.f("depth_hz", 90.0),
        depth_db: t.f("depth_db", 6.0),
        xfmr_lo: t.f("xfmr_lo", 45.0),
        xfmr_hi: t.f("xfmr_hi", 9000.0),
        trim_db: t.f("trim_db", 0.0),
        channels,
    })
}

// ---- Cabs ----------------------------------------------------------------------------

/// A speaker cabinet, modelled.
#[derive(Clone, Debug, PartialEq)]
pub struct CabVoicing {
    pub id: String,
    pub name: String,
    /// Speakers: how many and their size in inches (drawing and spread).
    pub speakers: u32,
    pub size: f32,
    /// The low resonance and its Q; an open back adds dipole low loss.
    pub res_hz: f32,
    pub res_q: f32,
    pub open: f32,
    pub open_hz: f32,
    /// The speaker's high roll-off: corner and order.
    pub hf_hz: f32,
    pub hf_order: f32,
    /// The dust cap's presence peak (shrinks toward the edge).
    pub cap_hz: f32,
    pub cap_db: f32,
    /// Cone peaks and dips: (Hz, dB, Q) each.
    pub peaks: Vec<(f32, f32, f32)>,
    /// Box reflections: delays (ms) and levels (dB).
    pub box_ms: Vec<f32>,
    pub box_db: Vec<f32>,
    /// Distance between neighbouring cones, metres (0: one speaker).
    pub spread_m: f32,
    /// Skin.
    pub tolex: (u8, u8, u8),
    pub grille: (u8, u8, u8),
    pub piping: (u8, u8, u8),
}

/// A cab from its file.
pub fn cab_from_text(text: &str) -> Result<CabVoicing, String> {
    let doc = parse(text)?;
    let t = Keys(&doc.top);
    let id = t.str("id", "");
    if id.is_empty() {
        return Err("the cab has no id".into());
    }
    let pf = t.list("peaks_hz").unwrap_or_default();
    let pd = t.list("peaks_db").unwrap_or_default();
    let pq = t.list("peaks_q").unwrap_or_default();
    let peaks = pf
        .iter()
        .enumerate()
        .map(|(i, f)| {
            (
                *f as f32,
                *pd.get(i).unwrap_or(&0.0) as f32,
                *pq.get(i).unwrap_or(&1.0) as f32,
            )
        })
        .collect();
    let to_f32 = |v: Option<Vec<f64>>| -> Vec<f32> {
        v.unwrap_or_default()
            .into_iter()
            .map(|x| x as f32)
            .collect()
    };
    Ok(CabVoicing {
        id,
        name: t.str("name", "CAB"),
        speakers: t.num("speakers", 1.0).clamp(1.0, 8.0) as u32,
        size: t.f("size", 12.0),
        res_hz: t.f("res_hz", 100.0),
        res_q: t.f("res_q", 1.2),
        open: t.f("open", 0.0).clamp(0.0, 1.0),
        open_hz: t.f("open_hz", 160.0),
        hf_hz: t.f("hf_hz", 5000.0),
        hf_order: t.f("hf_order", 4.0),
        cap_hz: t.f("cap_hz", 3200.0),
        cap_db: t.f("cap_db", 4.0),
        peaks,
        box_ms: to_f32(t.list("box_ms")),
        box_db: to_f32(t.list("box_db")),
        spread_m: t.f("spread_m", 0.0),
        tolex: color(&t.str("tolex", ""), (24, 22, 22)),
        grille: color(&t.str("grille", ""), (60, 56, 50)),
        piping: color(&t.str("piping", ""), (200, 190, 170)),
    })
}

/// The built-in amps, in `AMPS` order.
pub static AMP_FILES: [&str; 7] = [
    include_str!("../data/amps/thames.toml"),
    include_str!("../data/amps/canyon.toml"),
    include_str!("../data/amps/fjord.toml"),
    include_str!("../data/amps/silverline.toml"),
    include_str!("../data/amps/chime.toml"),
    include_str!("../data/amps/crypt.toml"),
    include_str!("../data/amps/leviathan.toml"),
];

/// The built-in cabs, in `CABS` order.
pub static CAB_FILES: [&str; 7] = [
    include_str!("../data/cabs/british412.toml"),
    include_str!("../data/cabs/american412.toml"),
    include_str!("../data/cabs/open212.toml"),
    include_str!("../data/cabs/combo112.toml"),
    include_str!("../data/cabs/bass115.toml"),
    include_str!("../data/cabs/bass810.toml"),
    include_str!("../data/cabs/radio.toml"),
];

/// Every built-in amp, parsed once.
pub fn builtin_amps() -> &'static [AmpVoicing] {
    static V: std::sync::OnceLock<Vec<AmpVoicing>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        AMP_FILES
            .iter()
            .map(|t| amp_from_text(t).expect("built-in amp"))
            .collect()
    })
}

/// Every built-in cab, parsed once.
pub fn builtin_cabs() -> &'static [CabVoicing] {
    static V: std::sync::OnceLock<Vec<CabVoicing>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        CAB_FILES
            .iter()
            .map(|t| cab_from_text(t).expect("built-in cab"))
            .collect()
    })
}
