//! The built-in mix assistant: masking between tracks, the level balance
//! against a genre profile, headroom, low-end mono, rumble and a ranked
//! list of concrete suggestions. Pure functions of the track list, so the
//! editor, the AI description and the tests all use the same logic.
use crate::analysis::{band_freq, BANDS, FLOOR_DB};
use crate::params::role::*;
use crate::params::*;
use crate::registry::{fix, TrackView};

/// What a suggestion does on its track's NIRUMIX.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Change Trim by `gain_db`.
    Gain,
    /// A bell at `freq` with `gain_db` and `q`.
    Eq,
    LowShelf,
    HighShelf,
    /// High-pass at `freq`.
    HighPass,
    /// Mono below `freq`.
    MonoBass,
    /// Width to `gain_db` percent.
    Width,
    /// Unmask at `freq` with depth `|gain_db|` and `q`.
    Unmask,
    /// Advice only.
    Info,
}

pub const ACTIONS: [(Action, &str); 9] = [
    (Action::Gain, "gain"),
    (Action::Eq, "eq"),
    (Action::LowShelf, "low_shelf"),
    (Action::HighShelf, "high_shelf"),
    (Action::HighPass, "highpass"),
    (Action::MonoBass, "mono_bass"),
    (Action::Width, "width"),
    (Action::Unmask, "unmask"),
    (Action::Info, "info"),
];

impl Action {
    pub fn name(self) -> &'static str {
        ACTIONS
            .iter()
            .find(|a| a.0 == self)
            .map(|a| a.1)
            .unwrap_or("info")
    }

    /// Read an action name, tolerant of case, spaces and common synonyms.
    pub fn parse(s: &str) -> Option<Action> {
        let s: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c == ' ' || c == '-' { '_' } else { c })
            .collect();
        let a = match s.as_str() {
            "gain" | "trim" | "level" | "volume" | "fader" => Action::Gain,
            "eq" | "bell" | "peak" | "cut" | "boost" | "dip" => Action::Eq,
            "low_shelf" | "lowshelf" => Action::LowShelf,
            "high_shelf" | "highshelf" => Action::HighShelf,
            "highpass" | "high_pass" | "hpf" | "low_cut" | "lowcut" => Action::HighPass,
            "mono_bass" | "monobass" | "mono" => Action::MonoBass,
            "width" | "stereo_width" => Action::Width,
            "unmask" | "dynamic_eq" | "sidechain" => Action::Unmask,
            "info" | "note" | "none" => Action::Info,
            _ => return None,
        };
        Some(a)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// The track's name as shown.
    pub track: String,
    pub action: Action,
    /// EQ band 1..4, if the suggestion names one.
    pub band: Option<u8>,
    pub freq: f32,
    pub gain_db: f32,
    pub q: f32,
    pub reason: String,
    pub score: f32,
    /// From the AI rather than the built-in analysis.
    pub ai: bool,
}

pub fn fmt_hz(f: f32) -> String {
    if f >= 995.0 {
        let k = f / 1000.0;
        if (k - k.round()).abs() < 0.05 {
            format!("{:.0} kHz", k)
        } else {
            format!("{k:.1} kHz")
        }
    } else if f >= 100.0 {
        format!("{:.0} Hz", (f / 10.0).round() * 10.0)
    } else {
        format!("{f:.0} Hz")
    }
}

fn fmt_db(d: f32) -> String {
    let a = d.abs();
    if (a - a.round()).abs() < 0.05 {
        format!("{a:.0}")
    } else {
        format!("{a:.1}")
    }
}

pub fn round_half(x: f32) -> f32 {
    (x * 2.0).round() * 0.5
}

impl Suggestion {
    pub fn new(track: &str, action: Action, freq: f32, gain_db: f32, q: f32) -> Self {
        Suggestion {
            track: track.into(),
            action,
            band: None,
            freq,
            gain_db,
            q,
            reason: String::new(),
            score: 0.0,
            ai: false,
        }
    }

    fn because(mut self, reason: String, score: f32) -> Self {
        self.reason = reason;
        self.score = score;
        self
    }

    /// Whether applying it would change something.
    pub fn actionable(&self) -> bool {
        self.action != Action::Info
    }

    /// The short line shown in the list: what to do.
    pub fn summary(&self) -> String {
        let t = &self.track;
        let g = self.gain_db;
        match self.action {
            Action::Gain if g >= 0.0 => format!("{t}: raise {} dB", fmt_db(g)),
            Action::Gain => format!("{t}: lower {} dB", fmt_db(g)),
            Action::Eq => format!(
                "{t}: {} {} dB at {}, Q {:.1}",
                if g < 0.0 { "dip" } else { "boost" },
                fmt_db(g),
                fmt_hz(self.freq),
                self.q
            ),
            Action::LowShelf => format!("{t}: low shelf {g:+.1} dB at {}", fmt_hz(self.freq)),
            Action::HighShelf => format!("{t}: high shelf {g:+.1} dB at {}", fmt_hz(self.freq)),
            Action::HighPass => format!("{t}: high-pass at {}", fmt_hz(self.freq)),
            Action::MonoBass => format!("{t}: mono below {}", fmt_hz(self.freq)),
            Action::Width => format!("{t}: width {:.0} %", g),
            Action::Unmask => format!(
                "{t}: Unmask {} dB at {}",
                fmt_db(g.abs().max(1.0)),
                fmt_hz(self.freq)
            ),
            Action::Info => {
                if self.reason.is_empty() {
                    t.clone()
                } else {
                    format!("{t}: {}", self.reason)
                }
            }
        }
    }

    /// A stable key, to remember that it was applied.
    pub fn key(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |x: u64| {
            h ^= x;
            h = h.wrapping_mul(0x0100_0000_01b3);
        };
        for b in self.track.to_lowercase().bytes() {
            mix(b as u64);
        }
        mix(self.action as u64);
        mix((self.freq.max(1.0).log2() * 6.0).round() as i64 as u64);
        mix((self.gain_db * 2.0).round() as i64 as u64);
        mix(self.ai as u64);
        h
    }

    /// Whether `name` is this suggestion's track.
    pub fn is_for(&self, name: &str) -> bool {
        self.track.trim().eq_ignore_ascii_case(name.trim())
    }
}

/// How much a collision between two roles matters at `f` (symmetric).
pub fn pair_weight(a: usize, b: usize, f: f32) -> f32 {
    let has = |x: usize| a == x || b == x;
    let both = |x: usize, y: usize| (a == x && b == y) || (a == y && b == x);
    let vocal = |x: usize| x == VOCAL || x == BACKING;
    let mut w: f32 = 1.0;
    if both(KICK, BASS) && f < 130.0 {
        w = w.max(1.8);
    }
    let vs = |x: usize, y: usize| vocal(x) && (y == GUITAR || y == SYNTH);
    if (vs(a, b) || vs(b, a)) && (900.0..4500.0).contains(&f) {
        w = w.max(1.6);
    }
    if has(PAD) && (180.0..550.0).contains(&f) {
        w = w.max(1.4);
    }
    if both(BASS, GUITAR) && (90.0..320.0).contains(&f) {
        w = w.max(1.3);
    }
    if both(SNARE, GUITAR) && ((150.0..300.0).contains(&f) || (2000.0..5000.0).contains(&f)) {
        w = w.max(1.2);
    }
    if ((vocal(a) && b == FX) || (vocal(b) && a == FX)) && (1000.0..6000.0).contains(&f) {
        w = w.max(1.3);
    }
    if both(VOCAL, BACKING) && (1000.0..5000.0).contains(&f) {
        w = w.max(1.2);
    }
    // Below 40 Hz and above 12 kHz collisions are heard less.
    if !(40.0..12000.0).contains(&f) {
        w *= 0.6;
    }
    w
}

/// A collision: `masker` covers `victim` around `freq`.
#[derive(Clone, Debug, PartialEq)]
pub struct Masking {
    pub masker: usize,
    pub victim: usize,
    pub freq: f32,
    pub lo: f32,
    pub hi: f32,
    pub severity: f32,
    pub bands: [f32; BANDS],
}

#[derive(Clone, Debug, PartialEq)]
pub struct BalanceRow {
    pub track: usize,
    pub level: f32,
    pub target: f32,
    pub dev: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub tracks: Vec<TrackView>,
    pub masking: Vec<Masking>,
    pub balance: Vec<BalanceRow>,
    pub suggestions: Vec<Suggestion>,
    /// Mix loudness (the master's, else the power sum of the tracks).
    pub mix_lufs: f32,
    pub mix_peak: f32,
    pub master: Option<usize>,
    pub genre: usize,
}

/// Each role's level relative to the others for a genre, in LU (the
/// fitted reference level is 0; louder is higher).
/// Columns: Kick, Snare, Drums bus, Bass, Guitar, Vocal lead, Backing
/// vocal, Synth/Keys, Pad/Drone, FX/Ambience, Percussion, Master, Other.
pub const TARGETS: [[f32; 13]; 10] = [
    // Doom/Sludge: the guitar wall and the bass carry it, vocals sit in.
    [
        -3.0, -4.0, -1.0, -2.0, 0.0, -3.0, -8.0, -7.0, -6.0, -10.0, -9.0, 0.0, -6.0,
    ],
    // Death industrial: noise, synths and metal percussion up front.
    [
        -2.0, -4.0, 0.0, -4.0, -3.0, -4.0, -8.0, 0.0, -3.0, -4.0, -2.0, 0.0, -5.0,
    ],
    // Dark ambient: drones and textures lead, voices are buried.
    [
        -6.0, -8.0, -5.0, -5.0, -6.0, -5.0, -9.0, -2.0, 0.0, -2.0, -5.0, 0.0, -4.0,
    ],
    // Goth rock: the vocal and a prominent bass.
    [
        -3.0, -2.0, -1.0, -1.0, -4.0, 0.0, -6.0, -4.0, -7.0, -10.0, -9.0, 0.0, -6.0,
    ],
    // Black metal: guitars forward, a thin bass.
    [
        -4.0, -4.0, -1.0, -6.0, 0.0, -3.0, -8.0, -6.0, -6.0, -10.0, -9.0, 0.0, -6.0,
    ],
    // Folk/Pagan: the voice and the drums of the ritual.
    [
        -4.0, -5.0, -2.0, -4.0, -2.0, 0.0, -4.0, -5.0, -6.0, -8.0, -3.0, 0.0, -5.0,
    ],
    // Rock/Pop reference.
    [
        -2.0, -2.0, 0.0, -3.0, -4.0, 0.0, -7.0, -6.0, -9.0, -11.0, -9.0, 0.0, -6.0,
    ],
    // Lofi noir: the keys and a close voice lead; dusty, soft drums, the
    // upright bass under them, the room kept low.
    [
        -5.0, -6.0, -3.0, -3.0, -4.0, -1.0, -7.0, 0.0, -5.0, -6.0, -8.0, 0.0, -5.0,
    ],
    // Retro dark: big gated drums, a driving synth bass and the lead synth
    // up front, pads behind, the voice one layer among them.
    [
        -1.0, -2.0, 0.0, -2.0, -5.0, -3.0, -8.0, 0.0, -5.0, -8.0, -6.0, 0.0, -5.0,
    ],
    // Pagan/Martial (pagan and martial industrial): war drums and metal
    // percussion carry it, chants and
    // synths over them, noise and ambience close behind.
    [
        -2.0, -3.0, 0.0, -3.0, -4.0, -2.0, -5.0, -2.0, -4.0, -5.0, -1.0, 0.0, -5.0,
    ],
];

/// Drum tracks relative to their bus, when a Drums bus is in the picture.
fn member_offset(role: usize) -> Option<f32> {
    match role {
        KICK => Some(-3.0),
        SNARE => Some(-4.0),
        PERC => Some(-8.0),
        _ => None,
    }
}

/// Below this a role rarely needs anything (a high-pass suggestion).
fn hpf_cut(role: usize) -> Option<f32> {
    match role {
        SNARE => Some(70.0),
        GUITAR => Some(45.0),
        VOCAL => Some(80.0),
        BACKING => Some(110.0),
        FX => Some(90.0),
        PERC => Some(80.0),
        _ => None,
    }
}

pub fn smooth3(db: &[f32; BANDS]) -> [f32; BANDS] {
    let p: Vec<f64> = db.iter().map(|d| 10f64.powf(*d as f64 / 10.0)).collect();
    std::array::from_fn(|k| {
        let lo = k.saturating_sub(1);
        let hi = (k + 1).min(BANDS - 1);
        let s: f64 = p[lo..=hi].iter().sum::<f64>() / (hi - lo + 1) as f64;
        crate::analysis::db_pow(s)
    })
}

fn max_of(a: &[f32]) -> f32 {
    a.iter().cloned().fold(FLOOR_DB, f32::max)
}

/// How much `a` masks `b` per band (0..~2), before priorities.
pub fn mask_bands(a: &TrackView, b: &TrackView) -> [f32; BANDS] {
    let la = smooth3(&a.stats.spec_long);
    let lb = smooth3(&b.stats.spec_long);
    mask_smoothed(&la, &lb, a.role, b.role)
}

/// `mask_bands` on spectra already smoothed with `smooth3`.
fn mask_smoothed(la: &[f32; BANDS], lb: &[f32; BANDS], ra: usize, rb: usize) -> [f32; BANDS] {
    let (ma, mb) = (max_of(la), max_of(lb));
    let raw: [f32; BANDS] = std::array::from_fn(|k| {
        if la[k] < -90.0 || lb[k] < -90.0 {
            return 0.0;
        }
        let imp = ((lb[k] - (mb - 20.0)) / 14.0).clamp(0.0, 1.0);
        let pres = ((la[k] - (ma - 24.0)) / 12.0).clamp(0.0, 1.0);
        let cover = ((la[k] - lb[k] + 8.0) / 12.0).clamp(0.0, 1.0);
        imp * pres * cover * pair_weight(ra, rb, band_freq(k))
    });
    std::array::from_fn(|k| {
        let lo = k.saturating_sub(1);
        let hi = (k + 1).min(BANDS - 1);
        raw[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32
    })
}

fn has_bus(tracks: &[TrackView]) -> bool {
    tracks.iter().any(|t| t.role == DRUM_BUS && t.has_data)
}

fn in_bus(tracks: &[TrackView], i: usize) -> bool {
    member_offset(tracks[i].role).is_some() && has_bus(tracks)
}

/// Find the collisions between all pairs, worst first.
pub fn masking(tracks: &[TrackView]) -> Vec<Masking> {
    let bus = has_bus(tracks);
    let smoothed: Vec<[f32; BANDS]> = tracks.iter().map(|t| smooth3(&t.stats.spec_long)).collect();
    let mut out = Vec::new();
    for (i, a) in tracks.iter().enumerate() {
        for (j, b) in tracks.iter().enumerate() {
            if i == j || !a.has_data || !b.has_data || a.role == MASTER || b.role == MASTER {
                continue;
            }
            let member = |t: &TrackView| member_offset(t.role).is_some();
            if bus && ((a.role == DRUM_BUS && member(b)) || (b.role == DRUM_BUS && member(a))) {
                continue;
            }
            let bands = mask_smoothed(&smoothed[i], &smoothed[j], a.role, b.role);
            let (k, peak) =
                bands
                    .iter()
                    .enumerate()
                    .fold((0, 0.0f32), |m, (k, v)| if *v > m.1 { (k, *v) } else { m });
            if peak <= 0.05 {
                continue;
            }
            let (mut k0, mut k1) = (k, k);
            while k0 > 0 && bands[k0 - 1] >= 0.5 * peak {
                k0 -= 1;
            }
            while k1 + 1 < BANDS && bands[k1 + 1] >= 0.5 * peak {
                k1 += 1;
            }
            let width = ((k1 - k0 + 1) as f32 / 3.0).min(1.0).sqrt();
            let prio = (1.0 + 0.25 * (b.priority as f32 - a.priority as f32)).clamp(0.4, 2.0);
            let severity = peak * prio * width;
            if severity < 0.3 {
                continue;
            }
            // The centre: the band-weighted geometric mean of the region.
            let (mut sw, mut sl) = (0.0f32, 0.0f32);
            for (kk, v) in bands.iter().enumerate().take(k1 + 1).skip(k0) {
                sw += v;
                sl += v * band_freq(kk).ln();
            }
            out.push(Masking {
                masker: i,
                victim: j,
                freq: (sl / sw.max(1e-9)).exp(),
                lo: crate::analysis::band_edge(k0),
                hi: crate::analysis::band_edge(k1 + 1),
                severity,
                bands,
            });
        }
    }
    out.sort_by(|a, b| b.severity.total_cmp(&a.severity));
    out
}

/// A bell's Q for a bandwidth from `lo` to `hi`.
pub fn q_for(lo: f32, hi: f32) -> f32 {
    let bw = (hi / lo.max(1.0)).log2().max(0.3);
    let r = 2f32.powf(bw);
    (r.sqrt() / (r - 1.0)).clamp(0.7, 4.0)
}

/// The level balance against the genre's role targets.
pub fn balance(tracks: &[TrackView], genre: usize) -> Vec<BalanceRow> {
    let t = &TARGETS[genre.min(TARGETS.len() - 1)];
    let main: Vec<usize> = (0..tracks.len())
        .filter(|&i| tracks[i].has_data && tracks[i].role != MASTER && !in_bus(tracks, i))
        .collect();
    let mut rows = Vec::new();
    if main.is_empty() {
        return rows;
    }
    let (mut sw, mut s) = (0.0f32, 0.0f32);
    for &i in &main {
        let w = tracks[i].priority as f32;
        sw += w;
        s += w * (tracks[i].stats.lufs_long - t[tracks[i].role]);
    }
    let c = s / sw;
    for &i in &main {
        let level = tracks[i].stats.lufs_long;
        let target = c + t[tracks[i].role];
        rows.push(BalanceRow {
            track: i,
            level,
            target,
            dev: level - target,
        });
    }
    // Drum tracks inside a bus are balanced against the bus.
    if let Some(bus) = tracks.iter().position(|x| x.role == DRUM_BUS && x.has_data) {
        for i in 0..tracks.len() {
            if let (true, Some(off)) = (tracks[i].has_data, member_offset(tracks[i].role)) {
                let level = tracks[i].stats.lufs_long;
                let target = tracks[bus].stats.lufs_long + off;
                rows.push(BalanceRow {
                    track: i,
                    level,
                    target,
                    dev: level - target,
                });
            }
        }
    }
    rows
}

fn low_mono_hz(role: usize) -> f32 {
    match role {
        KICK | BASS | DRUM_BUS => 120.0,
        PAD | FX => 80.0,
        _ => 100.0,
    }
}

/// Everything the assistant has to say about the mix.
pub fn analyse(tracks: Vec<TrackView>, genre: usize) -> Report {
    let genre = genre.min(GENRES.len() - 1);
    let mask = masking(&tracks);
    let bal = balance(&tracks, genre);
    let master = tracks.iter().position(|t| t.role == MASTER && t.has_data);
    let (mix_lufs, mix_peak) = match master {
        Some(m) => (tracks[m].stats.lufs_long, tracks[m].stats.peak),
        None => {
            let mut e = 0.0f64;
            let mut pk = FLOOR_DB;
            for (i, t) in tracks.iter().enumerate() {
                if t.has_data && !in_bus(&tracks, i) {
                    e += 10f64.powf(t.stats.lufs_long as f64 / 10.0);
                    pk = pk.max(t.stats.peak);
                }
            }
            (
                if e > 0.0 {
                    10.0 * e.log10() as f32
                } else {
                    -200.0
                },
                pk,
            )
        }
    };
    let mut sug: Vec<Suggestion> = Vec::new();
    let name = |i: usize| tracks[i].name.as_str();

    // Masking: cut the masker where it covers the victim. One track that
    // covers several others in the same place "crowds" that range.
    let mut used = vec![false; mask.len()];
    for a in 0..mask.len() {
        if used[a] {
            continue;
        }
        let m = &mask[a];
        let group: Vec<usize> = (a..mask.len())
            .filter(|&b| {
                !used[b] && mask[b].masker == m.masker && (mask[b].freq / m.freq).log2().abs() < 0.6
            })
            .collect();
        for &b in &group {
            used[b] = true;
        }
        let total: f32 = group.iter().map(|&b| mask[b].severity).sum();
        let q = q_for(m.lo, m.hi);
        if group.len() >= 2 {
            let victims: Vec<&str> = group.iter().map(|&b| name(mask[b].victim)).collect();
            let gain = -round_half((2.0 + 1.5 * (total - 1.0).clamp(0.0, 1.0)).min(4.5));
            sug.push(
                Suggestion::new(name(m.masker), Action::Eq, m.freq, gain, q.min(1.4)).because(
                    format!(
                        "{} crowds {} ({} to {}): it covers {}",
                        name(m.masker),
                        fmt_hz(m.freq),
                        fmt_hz(m.lo),
                        fmt_hz(m.hi),
                        victims.join(", ")
                    ),
                    total * 1.1,
                ),
            );
        } else {
            let gain = -round_half(1.5 + 2.5 * m.severity.min(1.2));
            let victim = &tracks[m.victim];
            sug.push(
                Suggestion::new(name(m.masker), Action::Eq, m.freq, gain, q).because(
                    format!(
                        "{} masks {} at {} ({} to {})",
                        name(m.masker),
                        victim.name,
                        fmt_hz(m.freq),
                        fmt_hz(m.lo),
                        fmt_hz(m.hi)
                    ),
                    m.severity * (1.0 + 0.1 * victim.priority as f32),
                ),
            );
        }
        // Unmask as the dynamic alternative: only ducks for a track with a
        // higher priority, and only if this track does not use it yet.
        let masker = &tracks[m.masker];
        let victim = &tracks[m.victim];
        if victim.priority > masker.priority && masker.fix[fix::UNMASK] < 0.1 {
            sug.push(
                Suggestion::new(name(m.masker), Action::Unmask, m.freq, 6.0, q.min(2.0)).because(
                    format!(
                        "{} masks {} at {}: duck it only while {} plays (or sidechain)",
                        masker.name,
                        victim.name,
                        fmt_hz(m.freq),
                        victim.name
                    ),
                    m.severity * 0.8,
                ),
            );
        }
    }

    // Balance.
    for r in &bal {
        if r.dev.abs() > 2.0 {
            let t = &tracks[r.track];
            let gain = round_half(-r.dev * 0.75).clamp(-9.0, 9.0);
            let gain = if gain.abs() < 1.0 {
                gain.signum()
            } else {
                gain
            };
            let against = if member_offset(t.role).is_some() && has_bus(&tracks) {
                "in the drum bus".to_string()
            } else {
                format!("for {}", GENRES[genre])
            };
            sug.push(
                Suggestion::new(&t.name, Action::Gain, 1000.0, gain, 1.0).because(
                    format!(
                        "{} is {} dB {} its target {against}",
                        t.name,
                        fmt_db(r.dev),
                        if r.dev < 0.0 { "below" } else { "above" }
                    ),
                    (r.dev.abs() - 1.0) / 3.0 * (0.7 + 0.1 * t.priority as f32),
                ),
            );
        }
    }

    for t in tracks.iter() {
        if !t.has_data {
            continue;
        }
        let st = &t.stats;
        // Headroom and gain staging.
        if st.peak > -1.0 {
            if t.role == MASTER {
                sug.push(
                    Suggestion::new(&t.name, Action::Info, 0.0, 0.0, 1.0).because(
                        format!(
                            "peaks at {:.1} dBFS: pull the tracks down about {} dB or limit on the master",
                            st.peak,
                            fmt_db((st.peak + 3.0).max(1.0))
                        ),
                        1.3,
                    ),
                );
            } else {
                let gain = -round_half(st.peak + 6.0).max(1.0);
                sug.push(
                    Suggestion::new(&t.name, Action::Gain, 1000.0, gain, 1.0).because(
                        format!(
                            "{} peaks at {:.1} dBFS: leave headroom for the bus and the master",
                            t.name, st.peak
                        ),
                        1.2,
                    ),
                );
            }
        } else if t.role != MASTER && st.lufs_long < -42.0 {
            let gain = round_half((-26.0 - st.lufs_long).min(12.0));
            sug.push(
                Suggestion::new(&t.name, Action::Gain, 1000.0, gain, 1.0).because(
                    format!(
                        "{} is very quiet ({:.0} LUFS): raise it for healthier gain staging",
                        t.name, st.lufs_long
                    ),
                    0.4,
                ),
            );
        }
        if t.role == MASTER && st.lufs_s > -6.0 {
            sug.push(
                Suggestion::new(&t.name, Action::Info, 0.0, 0.0, 1.0).because(
                    format!(
                        "very loud ({:.1} LUFS short-term): heavy limiting flattens the dynamics",
                        st.lufs_s
                    ),
                    0.3,
                ),
            );
        }
        // Polarity.
        if st.corr < -0.1 && st.width > 0.2 {
            sug.push(
                Suggestion::new(&t.name, Action::Info, 0.0, 0.0, 1.0).because(
                    format!(
                        "the channels work against each other (correlation {:.2}): check the polarity",
                        st.corr
                    ),
                    1.0,
                ),
            );
        }
        // Low-end mono.
        let max = max_of(&st.spec_long);
        let low = (0..BANDS)
            .filter(|&k| band_freq(k) < crate::analysis::LOW_HZ)
            .map(|k| st.spec_long[k])
            .fold(FLOOR_DB, f32::max);
        if low > max - 24.0 && (st.low_side > -12.0 || st.low_corr < 0.6) {
            if t.role == MASTER {
                sug.push(
                    Suggestion::new(&t.name, Action::Info, 0.0, 0.0, 1.0).because(
                        format!(
                            "the low end is not mono (correlation {:.2} below 150 Hz): mono the bass tracks",
                            st.low_corr
                        ),
                        0.8,
                    ),
                );
            } else if t.fix[fix::MONO] <= 21.0 {
                let heavy = matches!(t.role, KICK | BASS | DRUM_BUS);
                sug.push(
                    Suggestion::new(&t.name, Action::MonoBass, low_mono_hz(t.role), 0.0, 1.0)
                        .because(
                            format!(
                                "{} has stereo content below 150 Hz (correlation {:.2}): keep the low end mono",
                                t.name, st.low_corr
                            ),
                            if heavy { 0.9 } else { 0.5 },
                        ),
                );
            }
        }
        // Rumble a role rarely needs.
        if let Some(cut) = hpf_cut(t.role) {
            let below = (0..BANDS)
                .filter(|&k| band_freq(k) < cut * 0.8)
                .map(|k| st.spec_long[k])
                .fold(FLOOR_DB, f32::max);
            if below > max - 18.0 && t.fix[fix::HPF] < cut * 0.7 {
                sug.push(
                    Suggestion::new(&t.name, Action::HighPass, cut, 0.0, 0.7).because(
                        format!(
                            "{} has energy below {} that a {} rarely needs",
                            t.name,
                            fmt_hz(cut),
                            ROLES[t.role].to_lowercase()
                        ),
                        0.7,
                    ),
                );
            }
        }
        // Crest factor of drums and the master.
        let drums = matches!(t.role, KICK | SNARE | DRUM_BUS | PERC);
        if (drums && st.crest < 8.0) || (t.role == MASTER && st.crest < 6.0) {
            sug.push(
                Suggestion::new(&t.name, Action::Info, 0.0, 0.0, 1.0).because(
                    format!(
                        "crest factor {:.0} dB: {} squashed; ease the compression",
                        st.crest,
                        if drums {
                            "the drums may be"
                        } else {
                            "the mix is"
                        }
                    ),
                    0.35,
                ),
            );
        }
    }

    sug.sort_by(|a, b| b.score.total_cmp(&a.score));
    // One suggestion per track, action and place.
    let mut out: Vec<Suggestion> = Vec::new();
    for s in sug {
        let dup = out.iter().any(|o| {
            o.track == s.track
                && o.action == s.action
                && (s.action != Action::Eq || (o.freq / s.freq).log2().abs() < 0.4)
                && (s.action != Action::Info || o.reason == s.reason)
        });
        if !dup && s.score.is_finite() {
            out.push(s);
        }
    }
    out.truncate(12);
    Report {
        tracks,
        masking: mask,
        balance: bal,
        suggestions: out,
        mix_lufs,
        mix_peak,
        master,
        genre,
    }
}
