//! 1.20 kits: STRIP KITS, sets of strip presets made to work together,
//! put on several tracks at once with the routing they need.
//!
//! A kit is a list of parts. A part is a job in the band (a role: kick,
//! snare, the left rhythm guitar, the lead vocal, the drum bus ...) with
//! the strip it gets, the bus it plays into, its place in the kit's
//! BALANCE and (for NIRUSMARTEQ) the role and style its smart EQ starts
//! from. A kit may also bring shared returns (the DRUMS kit's DRUM ROOM,
//! a genre kit's VERB and DLY), made when the project has none of that
//! name.
//!
//! Applying a kit: every target track (the picked tracks, a folder's
//! tracks or the whole project) is matched by its name (KICK, SNR, GTR L,
//! VOX, BAS, English and Swedish words) to a part (`propose`); the owner
//! can change each row in the panel; a track without a part is left
//! alone. `apply_ops` makes one `Op::Batch` (one undo step): the returns
//! the project lacks, a folder for a bus part nothing matched (when there
//! are at least two tracks for it), the routing into it, then each
//! track's strip through `strips::apply_ops` (REPLACE: an amp stays
//! first).
//!
//! The genre band kits carve the spectrum so the parts leave room for
//! each other: every part's chain starts with a KIT EQ (NIRUEQ) that, for
//! instance, takes the low end out of the guitars for the bass, dips the
//! bass where the kick's sub sits and opens a presence pocket for the
//! vocal in the guitars and pads. Static EQ only: no analysis.
//!
//! The user's kits are `NAME.json` in `config_dir()/kits/`
//! (`$NIRUDAW_CONFIG/kits` in tests): self contained, each part carries
//! its whole strip. A project copies a kit when it is applied and never
//! links to the file.
use crate::mixlevel::Avg;
use crate::model::{Project, Track, TrackKind};
use crate::ops::{apply, Op, TrackField};
use crate::strips::{self, Return, StripPreset};
use crate::templates::TSlot;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The NIRUSMARTEQ a part's chain starts with: which role and style its
/// target curve is (1.20: NIRUSMARTEQ is its own plugin, built beside
/// the kits; `smarteq_slot` puts it in when it is there).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartEq {
    /// The role ("kick", "vocal", "toms" ... `SMARTEQ_ROLES`).
    pub role: String,
    /// The genre style ("doom", "black_metal" ... `SMARTEQ_STYLES`); none:
    /// the plugin's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

/// A shared return a kit brings (made when the project has none).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KitReturn {
    /// Its name; sends of the kit's strips find it by this name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Return>,
    #[serde(default)]
    pub fx: Vec<TSlot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_db: Option<f32>,
}

/// A part of a kit: a job in the band and its strip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KitPart {
    /// The role it is for (`ROLES`; a saved kit may have its own words).
    pub role: String,
    /// Other roles it also takes (OVERHEADS takes the hi-hat).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// Track names it was saved from: a track of exactly that name gets
    /// this part first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// 1.21: words of track names this part takes before the roles are
    /// looked at (the DUNGEON SYNTH kit: ORGAN*, CHOIR*, BRASS*). Each
    /// entry is words that must all be in the name; a word ending in `*`
    /// is the start of one (as `ROLES`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    pub strip: StripPreset,
    /// The bus part (its role) this part plays into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
    /// 1.20 NIRUSMARTEQ: the role and style of the smart EQ this part
    /// starts with (ignored while the plugin is not there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smarteq: Option<SmartEq>,
    /// BALANCE: where this part sits against the kit's other parts
    /// (dB, the Mix meters' average; only the differences count).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_db: Option<f32>,
}

impl KitPart {
    pub fn is_bus(&self) -> bool {
        self.strip.bus
    }

    /// Whether it takes role `r`.
    pub fn takes(&self, r: &str) -> bool {
        self.role == r || self.also.iter().any(|a| a == r)
    }

    /// Whether its own words find track-name words `w`.
    pub fn named_by(&self, w: &[String]) -> bool {
        self.words
            .iter()
            .any(|a| a.split_whitespace().all(|p| word_hit(w, p)))
    }

    /// The name the lists show ("KICK", "GUITAR WALL L").
    pub fn label(&self) -> String {
        self.strip.name.clone()
    }
}

/// A kit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kit {
    pub name: String,
    /// GROUP, GENRE or USER.
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub description: String,
    /// The genre (NIRUSMARTEQ style of its parts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub returns: Vec<KitReturn>,
    #[serde(default)]
    pub parts: Vec<KitPart>,
    #[serde(skip)]
    pub factory: bool,
}

impl Kit {
    /// The part for role `r` (its own role first, then one that also
    /// takes it).
    pub fn part_for(&self, r: &str) -> Option<usize> {
        self.parts
            .iter()
            .position(|p| p.role == r)
            .or_else(|| self.parts.iter().position(|p| p.takes(r)))
    }

    /// Whether any part has a BALANCE target.
    pub fn balances(&self) -> bool {
        self.parts.iter().any(|p| p.balance_db.is_some())
    }

    /// The parts in a few words ("KICK, SNARE, TOMS ... DRUM BUS").
    pub fn summary(&self) -> String {
        let v: Vec<String> = self.parts.iter().map(|p| p.label()).collect();
        v.join(", ")
    }
}

// ---------------------------------------------------------------- roles

/// The roles a track can be found as, in the order they are tried (a
/// more particular word first: BASS DRUM is a kick, LEAD VOX a vocal).
/// Each alias is words that must all be in the name; a word ending in
/// `*` is the start of one. Swedish letters are read as a, a, o.
const ROLES: &[(&str, &[&[&str]])] = &[
    (
        "kick",
        &[
            &["KICK*"],
            &["KIK"],
            &["KCK"],
            &["BD"],
            &["BASS", "DRUM*"],
            &["BASSDRUM*"],
            &["BASTRUMMA*"],
            &["BAS", "TRUMMA*"],
            &["KAGGE*"],
        ],
    ),
    (
        "snare",
        &[&["SNARE*"], &["SNR"], &["SN"], &["SD"], &["VIRVEL*"]],
    ),
    (
        "tom",
        &[
            &["TOM*"],
            &["FLOOR*"],
            &["FT"],
            &["RT"],
            &["GOLVTOM*"],
            &["PUKA*"],
        ],
    ),
    (
        "oh",
        &[
            &["OH*"],
            &["OVERHEAD*"],
            &["OVH"],
            &["CYM*"],
            &["HH"],
            &["HAT*"],
            &["HIHAT*"],
            &["RIDE"],
            &["CRASH*"],
        ],
    ),
    ("room", &[&["ROOM*"], &["RUM"], &["RUMMET"], &["RUMMIK*"]]),
    (
        "frame_drum",
        &[
            &["FRAME*"],
            &["RAMTRUMMA*"],
            &["SHAMAN*"],
            &["BODHRAN"],
            &["TRUMMA"],
            &["DRUM"],
            &["TAIKO"],
        ],
    ),
    (
        "perc",
        &[
            &["PERC*"],
            &["RATTLE*"],
            &["SKALLR*"],
            &["SHAKER*"],
            &["BELL*"],
            &["KLOCK*"],
            &["CHIME*"],
            &["GONG*"],
            &["CLAP*"],
            &["METAL", "HIT*"],
        ],
    ),
    (
        "bass_amp",
        &[
            &["BASS", "AMP*"],
            &["BAS", "AMP*"],
            &["BASSAMP*"],
            &["BASS", "DRIVE*"],
            &["BASS", "DIST*"],
            &["BAS", "DIST*"],
            &["BASS", "MIC*"],
            &["BASS", "CAB*"],
            &["BASS", "FUZZ*"],
            &["BASS", "OD"],
        ],
    ),
    (
        "bass_di",
        &[&["BASS*"], &["BAS"], &["BASGITARR*"], &["BASGURA*"]],
    ),
    (
        "vox_scream",
        &[
            &["SCREAM*"],
            &["SCR"],
            &["GROWL*"],
            &["SKRIK*"],
            &["SHRIEK*"],
            &["HARSH*"],
            &["GUTTURAL*"],
        ],
    ),
    (
        "vox_double",
        &[
            &["DBL"],
            &["DOUBLE*"],
            &["BV"],
            &["BVS"],
            &["BACKING*"],
            &["KOR"],
            &["KOREN"],
            &["HARMON*"],
            &["STAMMA*"],
            &["CHOIR*"],
            &["CHANT*"],
        ],
    ),
    (
        "narration",
        &[
            &["NARR*"],
            &["SPOKEN"],
            &["SPEECH"],
            &["BERATTAR*"],
            &["TAL"],
            &["RECIT*"],
            &["POEM*"],
            &["DIKT*"],
        ],
    ),
    (
        "vox_lead",
        &[
            &["VOX*"],
            &["VOC*"],
            &["VOCAL*"],
            &["SANG"],
            &["SING*"],
            &["VOICE"],
            &["ROST"],
            &["LEADSANG*"],
        ],
    ),
    (
        "drone",
        &[&["DRONE*"], &["BRUS"], &["NOISE*"], &["RUMBLE*"], &["HUM"]],
    ),
    (
        "pad",
        &[
            &["PAD*"],
            &["TEXTUR*"],
            &["ATMO*"],
            &["SOUNDSCAPE*"],
            &["FX"],
            &["STRINGS*"],
            &["STRAK*"],
        ],
    ),
    (
        "keys",
        &[
            &["KEY*"],
            &["SYNTH*"],
            &["PIANO*"],
            &["ORGAN*"],
            &["ORGEL*"],
            &["MELLOTRON*"],
            &["RHODES"],
        ],
    ),
    (
        "natural",
        &[
            &["FLUTE*"],
            &["FLOJT*"],
            &["HORN*"],
            &["LUR*"],
            &["NYCKELHARP*"],
            &["HARP*"],
            &["JAW*"],
            &["MUNGIG*"],
            &["LYRE"],
            &["LYRA"],
            &["TALHARP*"],
            &["FIDDLE*"],
            &["FIOL*"],
            &["KANTELE*"],
            &["VIOLIN*"],
            &["CELLO*"],
            &["ACOUSTIC*"],
            &["AKUSTISK*"],
            &["MANDOLIN*"],
        ],
    ),
    ("gtr_lead", &[&["LEAD*"], &["SOLO*"], &["LEADGIT*"]]),
    (
        "gtr",
        &[
            &["GTR*"],
            &["GUITAR*"],
            &["GIT*"],
            &["GITARR*"],
            &["RHYTHM*"],
            &["RYTM*"],
            &["RIFF*"],
        ],
    ),
];

/// The bus roles (tried for busses and folders, and for a name with BUS
/// in it).
const BUS_ROLES: &[(&str, &[&[&str]])] = &[
    (
        "drum_bus",
        &[&["DRUM*"], &["TRUMMOR*"], &["KIT"], &["DRM*"]],
    ),
    (
        "gtr_bus",
        &[&["GTR*"], &["GUITAR*"], &["GIT*"], &["GITARR*"]],
    ),
    (
        "vox_bus",
        &[&["VOX*"], &["VOC*"], &["VOCAL*"], &["SANG*"], &["KOR*"]],
    ),
    ("bass_bus", &[&["BASS*"], &["BAS"]]),
];

/// The words of a track name: upper case, a/a/o for the Swedish letters,
/// split at anything not a letter or digit and where letters meet
/// digits ("VOX2" is VOX, 2).
pub fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut digit = false;
    for ch in name.chars() {
        let c = match ch {
            'å' | 'Å' | 'ä' | 'Ä' | 'à' | 'á' | 'À' | 'Á' => 'A',
            'ö' | 'Ö' | 'ø' | 'Ø' | 'ó' | 'Ó' => 'O',
            'é' | 'É' | 'è' | 'È' => 'E',
            'ü' | 'Ü' => 'U',
            c => c.to_ascii_uppercase(),
        };
        if c.is_ascii_alphanumeric() {
            let d = c.is_ascii_digit();
            if !cur.is_empty() && d != digit {
                out.push(std::mem::take(&mut cur));
            }
            digit = d;
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn word_hit(w: &[String], pat: &str) -> bool {
    match pat.strip_suffix('*') {
        Some(stem) => w.iter().any(|x| x.starts_with(stem)),
        None => w.iter().any(|x| x == pat),
    }
}

fn find_role(w: &[String], table: &[(&'static str, &[&[&str]])]) -> Option<&'static str> {
    table
        .iter()
        .find(|(_, aliases)| aliases.iter().any(|a| a.iter().all(|p| word_hit(w, p))))
        .map(|(r, _)| *r)
}

/// The side a name says (L: -1, R: +1).
fn side(w: &[String]) -> Option<i8> {
    if w.iter()
        .any(|x| matches!(x.as_str(), "L" | "LEFT" | "LFT" | "VANSTER" | "VA"))
    {
        Some(-1)
    } else if w
        .iter()
        .any(|x| matches!(x.as_str(), "R" | "RIGHT" | "RGT" | "HOGER" | "HO"))
    {
        Some(1)
    } else {
        None
    }
}

/// A number 2 or more in the name ("VOX 2").
fn second(w: &[String]) -> bool {
    w.iter()
        .any(|x| x.chars().all(|c| c.is_ascii_digit()) && x.parse::<u32>().is_ok_and(|n| n >= 2))
}

/// What track `t` is by its name and kind (None: nothing known).
/// Guitars come back as "gtr_l", "gtr_r", or "gtr" without a side.
pub fn role_of(t: &Track) -> Option<&'static str> {
    if t.kind == TrackKind::Vca || (Return::of(t).is_some() && !t.x.folder) {
        return None;
    }
    let w = words(&t.name);
    let bussy = t.kind == TrackKind::Bus || t.x.folder;
    if bussy || w.iter().any(|x| x == "BUS" || x == "GRP" || x == "GROUP") {
        if let Some(r) = find_role(&w, BUS_ROLES) {
            return Some(r);
        }
        if bussy {
            return None;
        }
    }
    let r = find_role(&w, ROLES)?;
    Some(match r {
        "gtr" => match side(&w) {
            Some(-1) => "gtr_l",
            Some(_) => "gtr_r",
            None => "gtr",
        },
        "vox_lead" if second(&w) => "vox_double",
        r => r,
    })
}

/// Other parts a role may use when the kit has none for it.
fn fallback(role: &str) -> &'static [&'static str] {
    match role {
        "vox_double" => &["vox_lead"],
        "vox_scream" => &["vox_lead"],
        "narration" => &["vox_lead"],
        "bass_amp" => &["bass_di"],
        "bass_di" => &["bass_amp"],
        "gtr_lead" => &["gtr_l"],
        "drone" => &["pad"],
        "keys" => &["pad"],
        "pad" => &["drone", "keys"],
        "frame_drum" => &["tom"],
        _ => &[],
    }
}

// ---------------------------------------------------------------- plan

/// A row of the confirm list: a track and the part it gets (None: left
/// alone).
#[derive(Clone, Debug, PartialEq)]
pub struct PlanRow {
    pub track: u32,
    pub part: Option<usize>,
    /// What its name says it is.
    pub role: Option<&'static str>,
}

/// The tracks a kit goes on: the picked tracks (a folder among them with
/// its tracks), the tracks of folder `anchor`, or every track (busses and
/// folders included, VCAs and returns not). With the words for the
/// panel's head.
pub fn targets(p: &Project, anchor: Option<u32>, picked: &[u32]) -> (Vec<u32>, String) {
    let ok = |t: &Track| t.kind != TrackKind::Vca && (t.x.folder || Return::of(t).is_none());
    let mut want: Vec<u32> = Vec::new();
    let words;
    if picked.len() >= 2 {
        for &id in picked {
            want.push(id);
            if p.is_folder(id) {
                want.extend(p.descendants(id));
            }
        }
        words = format!("{} PICKED TRACKS", picked.len());
    } else if let Some(f) = anchor.filter(|a| p.is_folder(*a)) {
        want.push(f);
        want.extend(p.descendants(f));
        let name = p
            .track(f)
            .map(|t| crate::ui::widgets::track_name(t))
            .unwrap_or_default();
        words = format!("FOLDER {name}");
    } else {
        want.extend(p.tracks.iter().map(|t| t.id));
        words = "ALL TRACKS".to_string();
    }
    let v: Vec<u32> = p
        .tracks
        .iter()
        .filter(|t| want.contains(&t.id) && ok(t))
        .map(|t| t.id)
        .collect();
    (v, words)
}

/// The rows for kit `k` on `tracks`: each track's part by its name (a
/// part saved from a track of that very name first), guitars without a
/// side taking L and R in turn, a second plain vocal the doubles.
pub fn propose(p: &Project, k: &Kit, tracks: &[u32]) -> Vec<PlanRow> {
    let mut rows = Vec::new();
    let mut next_side = -1i8;
    let mut lead_taken = false;
    for &id in tracks {
        let Some(t) = p.track(id) else {
            continue;
        };
        let bussy = t.kind == TrackKind::Bus || t.x.folder;
        let mut role = role_of(t);
        let named = k
            .parts
            .iter()
            .position(|pt| {
                pt.is_bus() == bussy
                    && pt
                        .names
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(t.name.trim()))
            })
            .or_else(|| {
                // A part's own words (1.21), before the roles.
                let w = words(&t.name);
                k.parts
                    .iter()
                    .position(|pt| pt.is_bus() == bussy && pt.named_by(&w))
            });
        if role == Some("gtr") {
            let want = if next_side < 0 { "gtr_l" } else { "gtr_r" };
            if k.part_for(want).is_some() {
                role = Some(want);
                next_side = -next_side;
            }
        }
        if role == Some("vox_lead") {
            if lead_taken && k.part_for("vox_double").is_some() {
                role = Some("vox_double");
            }
            lead_taken = true;
        }
        let part = named.or_else(|| {
            let r = role?;
            let fit = |i: usize| k.parts[i].is_bus() == bussy;
            k.part_for(r).filter(|&i| fit(i)).or_else(|| {
                fallback(r)
                    .iter()
                    .find_map(|f| k.part_for(f).filter(|&i| fit(i)))
            })
        });
        rows.push(PlanRow {
            track: id,
            part,
            role,
        });
    }
    rows
}

/// The parts row `r`'s track may get (busses for a bus or folder, the
/// others for the rest), None (left alone) first.
pub fn choices(p: &Project, k: &Kit, track: u32) -> Vec<Option<usize>> {
    let bussy = p
        .track(track)
        .is_some_and(|t| t.kind == TrackKind::Bus || t.x.folder);
    let mut v = vec![None];
    v.extend(
        (0..k.parts.len())
            .filter(|&i| k.parts[i].is_bus() == bussy)
            .map(Some),
    );
    v
}

/// How a kit is put on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opts {
    /// Make a folder for a bus part no track matched.
    pub busses: bool,
    /// Start each chain with NIRUSMARTEQ (when it is there).
    pub smarteq: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            busses: true,
            smarteq: true,
        }
    }
}

/// A bus part's folder to be made: the part and the tracks going in.
#[derive(Clone, Debug, PartialEq)]
pub struct NewBus {
    pub part: usize,
    pub name: String,
    pub members: Vec<u32>,
}

/// Where the rows of a bus part's members go: the track the bus part is
/// on, else the folder they all are in (it gets the bus part), else a
/// new folder (at least two of them, none in a folder yet).
#[derive(Clone, Debug, PartialEq)]
enum BusAt {
    Track(u32),
    New(NewBus),
}

fn bus_plan(p: &Project, k: &Kit, rows: &[PlanRow], opts: Opts) -> Vec<(usize, BusAt)> {
    let mut out = Vec::new();
    for (bi, bp) in k.parts.iter().enumerate().filter(|(_, pt)| pt.is_bus()) {
        let members: Vec<u32> = rows
            .iter()
            .filter(|r| {
                r.part
                    .and_then(|i| k.parts[i].bus.as_deref())
                    .is_some_and(|b| bp.takes(b))
            })
            .map(|r| r.track)
            .collect();
        if let Some(r) = rows.iter().find(|r| r.part == Some(bi)) {
            out.push((bi, BusAt::Track(r.track)));
            continue;
        }
        if members.is_empty() {
            continue;
        }
        let parent = p.folder_of(members[0]);
        if let Some(f) = parent.filter(|f| {
            members.iter().all(|m| p.folder_of(*m) == Some(*f))
                && !rows.iter().any(|r| r.track == *f && r.part.is_some())
                && p.children(*f).len() == members.len()
        }) {
            out.push((bi, BusAt::Track(f)));
            continue;
        }
        let free: Vec<u32> = members
            .iter()
            .copied()
            .filter(|m| p.folder_of(*m).is_none())
            .collect();
        if opts.busses && free.len() >= 2 {
            out.push((
                bi,
                BusAt::New(NewBus {
                    part: bi,
                    name: bus_name(bp),
                    members: free,
                }),
            ));
        }
    }
    out
}

/// A new bus folder's name: DRUM BUS is DRUMS, GUITAR BUS GUITARS ...
fn bus_name(bp: &KitPart) -> String {
    match bp.role.as_str() {
        "drum_bus" => "DRUMS".into(),
        "gtr_bus" => "GUITARS".into(),
        "vox_bus" => "VOCALS".into(),
        "bass_bus" => "BASS".into(),
        _ => bp.strip.name.clone(),
    }
}

/// The folders applying the rows would make (for the confirm list).
pub fn new_busses(p: &Project, k: &Kit, rows: &[PlanRow], opts: Opts) -> Vec<NewBus> {
    bus_plan(p, k, rows, opts)
        .into_iter()
        .filter_map(|(_, b)| match b {
            BusAt::New(n) => Some(n),
            _ => None,
        })
        .collect()
}

/// The bus a kit return is in `p`: by its name, a standard VERB or DLY
/// also by kind.
fn return_in(p: &Project, r: &KitReturn) -> Option<u32> {
    let name = r.name.trim();
    let by_name = p
        .tracks
        .iter()
        .find(|b| b.kind == TrackKind::Bus && b.name.trim().eq_ignore_ascii_case(name));
    if let Some(b) = by_name {
        return Some(b.id);
    }
    let kind = r.kind?;
    if name != kind.plugin().0 {
        return None;
    }
    p.tracks
        .iter()
        .find(|b| b.kind == TrackKind::Bus && Return::of(b) == Some(kind))
        .map(|b| b.id)
}

/// What applying a kit makes: one op, the tracks it made, the words.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    pub op: Op,
    pub made: Vec<u32>,
    /// The tracks that got a part.
    pub tracks: Vec<u32>,
    pub say: String,
}

/// The ops that put kit `k` on `rows` (one Batch).
pub fn apply_ops(p: &Project, k: &Kit, rows: &[PlanRow], opts: Opts) -> Result<Applied, String> {
    let mut q = p.clone();
    let mut ops: Vec<Op> = Vec::new();
    let push = |q: &mut Project, o: Op, ops: &mut Vec<Op>| -> Result<(), String> {
        apply(q, &o)?;
        ops.push(o);
        Ok(())
    };
    let mut made = Vec::new();
    let mut done = Vec::new();
    // The shared returns first (the strips' sends find them by name).
    for r in &k.returns {
        if return_in(&q, r).is_some() {
            continue;
        }
        let name = crate::ui::newtrack::unique_name(&q, r.name.trim());
        let before: Vec<u32> = q.tracks.iter().map(|t| t.id).collect();
        push(
            &mut q,
            Op::AddTrack {
                kind: TrackKind::Bus,
                name,
                plugin: None,
                index: None,
            },
            &mut ops,
        )?;
        let Some(bus) = q
            .tracks
            .iter()
            .map(|t| t.id)
            .find(|id| !before.contains(id))
        else {
            continue;
        };
        for f in
            r.fx.iter()
                .filter(|f| crate::plugins::find(&f.plugin).is_some())
        {
            push(
                &mut q,
                Op::AddSlot {
                    track: bus,
                    plugin: f.plugin.clone(),
                    instrument: false,
                    index: None,
                    state: f.state.clone(),
                },
                &mut ops,
            )?;
        }
        if let Some(v) = r.volume_db {
            push(
                &mut q,
                Op::SetTrack {
                    id: bus,
                    field: TrackField::Volume(v),
                },
                &mut ops,
            )?;
        }
        made.push(bus);
    }
    // The busses: a new folder for a bus part nothing matched, its
    // members routed in.
    let mut rows: Vec<PlanRow> = rows.to_vec();
    for (bi, at) in bus_plan(&q, k, &rows, opts) {
        let bus = match at {
            BusAt::Track(t) => t,
            BusAt::New(n) => {
                let before: Vec<u32> = q.tracks.iter().map(|t| t.id).collect();
                let name = crate::ui::newtrack::unique_name(&q, &n.name);
                push(
                    &mut q,
                    Op::NewFolder {
                        ids: n.members.clone(),
                        name,
                        index: None,
                    },
                    &mut ops,
                )?;
                let Some(f) = q
                    .tracks
                    .iter()
                    .map(|t| t.id)
                    .find(|id| !before.contains(id))
                else {
                    continue;
                };
                made.push(f);
                rows.push(PlanRow {
                    track: f,
                    part: Some(bi),
                    role: Some("bus"),
                });
                f
            }
        };
        // Members that play straight to the master go into the bus (one
        // routed elsewhere on purpose keeps that).
        let bp = &k.parts[bi];
        for r in rows.iter().filter(|r| {
            r.track != bus
                && r.part
                    .and_then(|i| k.parts[i].bus.as_deref())
                    .is_some_and(|b| bp.takes(b))
        }) {
            let Some(t) = q.track(r.track) else {
                continue;
            };
            if t.output.is_some() || t.x.parent.is_some() || q.ancestors(bus).contains(&r.track) {
                continue;
            }
            let o = if q.is_folder(bus) {
                Op::SetParent {
                    id: r.track,
                    parent: Some(bus),
                    index: None,
                }
            } else {
                Op::SetTrack {
                    id: r.track,
                    field: TrackField::Output(Some(bus)),
                }
            };
            push(&mut q, o, &mut ops)?;
        }
    }
    // The strips.
    let mut missing = 0;
    for r in &rows {
        let Some(i) = r.part else {
            continue;
        };
        let pt = &k.parts[i];
        let Some(t) = q.track(r.track) else {
            continue;
        };
        if t.kind == TrackKind::Vca {
            continue;
        }
        let a = strips::apply_ops(&q, r.track, &pt.strip, strips::Mode::Replace)?;
        if a.say.contains("unknown plugin") {
            missing += 1;
        }
        if let Op::Batch { ops: more } = a.op {
            for o in more {
                push(&mut q, o, &mut ops)?;
            }
        }
        made.extend(a.made);
        // A strip that brings its own NIRUSMARTEQ (a kit saved from
        // tracks that had one, maybe learned) keeps it: never a second.
        let has_own = q
            .track(r.track)
            .is_some_and(|t| t.fx.iter().any(|s| s.plugin == SMARTEQ_SLUG));
        if opts.smarteq && !has_own {
            if let Some(se) = &pt.smarteq {
                if let Some(slot) = smarteq_slot(se) {
                    let at = q.track(r.track).map(|t| {
                        t.fx.iter()
                            .take_while(|s| strips::is_amp(&s.plugin))
                            .count()
                    });
                    push(
                        &mut q,
                        Op::AddSlot {
                            track: r.track,
                            plugin: slot.plugin,
                            instrument: false,
                            index: at,
                            state: slot.state,
                        },
                        &mut ops,
                    )?;
                }
            }
        }
        done.push(r.track);
    }
    if done.is_empty() {
        return Err("no track matches a part of the kit".into());
    }
    let mut say = format!(
        "Kit {} on {} track(s) (Ctrl+Z takes it back)",
        k.name,
        done.len()
    );
    let new_names: Vec<String> = made
        .iter()
        .filter_map(|id| q.track(*id).map(|b| b.name.clone()))
        .collect();
    if !new_names.is_empty() {
        say.push_str(&format!(", new {}", new_names.join(", ")));
    }
    if missing > 0 {
        say.push_str(&format!(", {missing} strip(s) with an unknown plugin"));
    }
    Ok(Applied {
        op: Op::Batch { ops },
        made,
        tracks: done,
        say,
    })
}

// ---------------------------------------------------------------- NIRUSMARTEQ hook

/// The roles a kit gives NIRUSMARTEQ (its stable ids,
/// `nirusmarteq::targets::ROLE_IDS`), with other words a kit file may use
/// for them.
pub const SMARTEQ_ROLES: &[(&str, &[&str])] = &[
    ("vocal", &["vox", "leadvocal", "voice"]),
    ("scream", &["growl", "harsh"]),
    ("guitar", &["gtr", "rhythmguitar"]),
    ("bass", &["bassdi", "bassguitar"]),
    ("kick", &["bassdrum"]),
    ("snare", &[]),
    ("toms", &["tom"]),
    ("overheads", &["oh", "overhead", "cymbals"]),
    ("room", &["rooms"]),
    ("drone", &[]),
    ("pad", &["pads"]),
    ("keys", &["piano"]),
    ("frame_drum", &["framedrum", "ritualdrum", "drum"]),
    ("perc", &["percussion"]),
    ("acoustic", &["natural", "acousticguitar", "strings"]),
    ("narration", &["spoken", "speech"]),
    ("drum_bus", &["drumbus", "drums"]),
    ("guitar_bus", &["guitarbus", "guitars"]),
    ("vocal_bus", &["vocalbus", "vocals"]),
    ("bass_bus", &["bassbus"]),
    // 1.21 DUNGEON SYNTH kits.
    ("chant", &["choir"]),
    ("synth", &[]),
    ("texture", &["atmos", "atmosphere"]),
    ("mix_bus", &["mixbus"]),
];

/// The styles (the kits' genres). NIRUSMARTEQ reads each by its id;
/// death_doom is its DOOM / DEATH-DOOM style (one curve for both, see
/// plugins/nirusmarteq/NOTES.md).
pub const SMARTEQ_STYLES: &[&str] = &[
    "black_metal",
    "doom",
    "death_doom",
    "post_black",
    "dark_ambient",
    "ambient",
    "pagan",
];

/// NIRUSMARTEQ's `role` value for a kit's role: its id, or one of the
/// other words `SMARTEQ_ROLES` has for it.
pub fn smarteq_role_value(role: &str) -> Option<usize> {
    use nirusmarteq::api::role_index;
    role_index(role).or_else(|| {
        let w = role.trim().to_ascii_lowercase();
        SMARTEQ_ROLES
            .iter()
            .find(|(r, also)| *r == w || also.contains(&w.as_str()))
            .and_then(|(r, _)| role_index(r))
    })
}

/// NIRUSMARTEQ set to `se`'s role and style, or None while the plugin is
/// not in this build (the kit then plays without it). The values are the
/// plugin's own (`nirusmarteq::api`); a role or style it does not know
/// leaves that choice at its default. The rest is the plugin's default:
/// NEUTRAL until LEARN, every band off, so the slot sounds like nothing
/// until it has listened.
pub fn smarteq_slot(se: &SmartEq) -> Option<TSlot> {
    let e = crate::plugins::find(SMARTEQ_SLUG)?;
    let base = e.default_state();
    let mut set: Vec<(usize, f32)> = Vec::new();
    if let (Some(i), Some(r)) = (e.param("role"), smarteq_role_value(&se.role)) {
        set.push((i, r as f32));
    }
    let style = se.style.as_deref().and_then(nirusmarteq::api::style_index);
    if let (Some(i), Some(s)) = (e.param("style"), style) {
        set.push((i, s as f32));
    }
    let state = e.with_values(&base, |v| {
        let mut v = v.to_vec();
        for (i, x) in &set {
            v[*i] = *x;
        }
        v
    });
    Some(TSlot {
        plugin: SMARTEQ_SLUG.into(),
        state,
        bypass: false,
    })
}

/// NIRUSMARTEQ's plugin slug.
pub const SMARTEQ_SLUG: &str = "nirusmarteq";

/// Whether NIRUSMARTEQ is in this build.
pub fn has_smarteq() -> bool {
    crate::plugins::find(SMARTEQ_SLUG).is_some()
}

// ---------------------------------------------------------------- BALANCE

/// A fader BALANCE suggests: the track, its fader now and the one
/// suggested.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub track: u32,
    pub from: f32,
    pub to: f32,
}

/// How far BALANCE moves a fader at most, and the smallest move it
/// shows.
pub const BALANCE_MAX: f32 = 9.0;
const BALANCE_MIN: f32 = 0.5;

/// BALANCE: each row's fader moved toward its part's target against the
/// others (the average of the moves is zero, so the whole stays as loud
/// as it was). `avg`: the Mix meters' average of a track while the song
/// played (after its fader), trusted with enough readings. Busses are
/// left as they are.
pub fn balance(
    p: &Project,
    k: &Kit,
    rows: &[PlanRow],
    avg: &dyn Fn(u32) -> Option<Avg>,
) -> Vec<Move> {
    let mut have: Vec<(u32, f32, f32)> = Vec::new();
    for r in rows {
        let Some(pt) = r.part.map(|i| &k.parts[i]) else {
            continue;
        };
        let (Some(target), false) = (pt.balance_db, pt.is_bus()) else {
            continue;
        };
        let Some(db) = avg(r.track)
            .filter(|a| a.reads >= crate::mixlevel::STAGE_MIN_READS)
            .and_then(|a| a.db())
        else {
            continue;
        };
        if db < -70.0 {
            continue;
        }
        have.push((r.track, target, db));
    }
    if have.len() < 2 {
        return Vec::new();
    }
    let mean = have.iter().map(|(_, t, m)| t - m).sum::<f32>() / have.len() as f32;
    let mut out = Vec::new();
    for (id, t, m) in have {
        let Some(tr) = p.track(id) else {
            continue;
        };
        let d = (t - m - mean).clamp(-BALANCE_MAX, BALANCE_MAX);
        let d = (d * 2.0).round() / 2.0;
        if d.abs() < BALANCE_MIN {
            continue;
        }
        let to = ((tr.volume_db + d) * 10.0).round() / 10.0;
        out.push(Move {
            track: id,
            from: tr.volume_db,
            to: to.clamp(-60.0, 12.0),
        });
    }
    out
}

/// The moves as one undo step.
pub fn balance_op(moves: &[Move]) -> Option<Op> {
    (!moves.is_empty()).then(|| Op::Batch {
        ops: moves
            .iter()
            .map(|m| Op::SetTrack {
                id: m.track,
                field: TrackField::Volume(m.to),
            })
            .collect(),
    })
}

// ---------------------------------------------------------------- SAVE KIT

impl Kit {
    /// Tracks `tracks` of `p` as a kit named `name`: each track's strip
    /// (as SAVE STRIP AS keeps it), its role by its name (else its name),
    /// its bus when that is one of the tracks too, and the returns they
    /// send to that are not among them.
    pub fn of(p: &Project, tracks: &[u32], name: &str) -> Kit {
        let mut parts: Vec<KitPart> = Vec::new();
        let mut returns: Vec<KitReturn> = Vec::new();
        let chosen: Vec<&Track> = p
            .tracks
            .iter()
            .filter(|t| tracks.contains(&t.id) && t.kind != TrackKind::Vca)
            .map(|t| t.as_ref())
            .collect();
        let role_id = |t: &Track| -> String {
            role_of(t)
                .map(|r| r.to_string())
                .unwrap_or_else(|| strips::clean_name(&t.name).to_lowercase())
        };
        for t in &chosen {
            let mut strip = StripPreset::of(p, t, &t.name, true);
            strip.category = "KIT".into();
            let into = t.x.parent.or(t.output);
            let bus = into
                .and_then(|b| chosen.iter().find(|c| c.id == b))
                .map(|b| role_id(b));
            for s in &t.sends {
                let Some(b) = p.track(s.to) else {
                    continue;
                };
                if chosen.iter().any(|c| c.id == b.id)
                    || returns.iter().any(|r| r.name.eq_ignore_ascii_case(&b.name))
                {
                    continue;
                }
                returns.push(KitReturn {
                    name: b.name.clone(),
                    kind: Return::of(b),
                    fx: b
                        .fx
                        .iter()
                        .map(|s| TSlot {
                            plugin: s.plugin.clone(),
                            state: s.state.clone(),
                            bypass: s.bypass,
                        })
                        .collect(),
                    volume_db: Some(b.volume_db),
                });
            }
            let role = role_id(t);
            parts.push(KitPart {
                smarteq: smarteq_role(&role).map(|r| SmartEq {
                    role: r.into(),
                    style: None,
                }),
                role,
                also: Vec::new(),
                names: vec![t.name.trim().to_string()],
                words: Vec::new(),
                strip,
                bus,
                balance_db: None,
            });
        }
        Kit {
            name: strips::clean_name(name),
            category: "USER".into(),
            description: String::new(),
            style: None,
            returns,
            parts,
            factory: false,
        }
    }
}

/// The NIRUSMARTEQ role of a kit role.
pub fn smarteq_role(role: &str) -> Option<&'static str> {
    Some(match role {
        "kick" => "kick",
        "snare" => "snare",
        "tom" => "toms",
        "oh" => "overheads",
        "room" => "room",
        "drum_bus" => "drum_bus",
        "gtr" | "gtr_l" | "gtr_r" | "gtr_lead" => "guitar",
        "gtr_bus" => "guitar_bus",
        "vox_lead" | "vox_double" => "vocal",
        "vox_scream" => "scream",
        "vox_bus" => "vocal_bus",
        "narration" => "narration",
        "bass_di" | "bass_amp" => "bass",
        "bass_bus" => "bass_bus",
        "drone" => "drone",
        "pad" => "pad",
        "keys" => "keys",
        "frame_drum" => "frame_drum",
        "perc" => "perc",
        "natural" => "acoustic",
        // 1.21 DUNGEON SYNTH kits.
        "organ" => "keys",
        "choir" => "chant",
        "strings" => "pad",
        "brass" | "lead" => "synth",
        "atmos" => "texture",
        "dds_bus" => "mix_bus",
        _ => return None,
    })
}

// ---------------------------------------------------------------- files

/// A name a kit file can have.
pub fn clean_name(name: &str) -> String {
    strips::clean_name(name)
}

/// `config_dir()/kits`.
pub fn dir() -> PathBuf {
    crate::devices::config_dir().join("kits")
}

fn file_in(dir: &std::path::Path, name: &str) -> PathBuf {
    dir.join(format!("{}.json", crate::project::folder_name(name)))
}

/// The user's kits (read now).
pub fn user() -> Vec<Kit> {
    user_in(&dir())
}

pub fn user_in(dir: &std::path::Path) -> Vec<Kit> {
    let mut v: Vec<Kit> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|t| serde_json::from_str::<Kit>(&t).ok())
        .filter(|k| !k.parts.is_empty())
        .map(|mut k| {
            k.factory = false;
            k.category = "USER".into();
            for pt in &mut k.parts {
                pt.strip.factory = false;
            }
            k
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Keep `k` as a user kit (it replaces one of the same name).
pub fn save(k: &Kit) -> Result<PathBuf, String> {
    save_in(&dir(), k)
}

pub fn save_in(d: &std::path::Path, k: &Kit) -> Result<PathBuf, String> {
    let name = clean_name(&k.name);
    if name.is_empty() {
        return Err("a kit needs a name".into());
    }
    if k.parts.is_empty() {
        return Err("a kit needs at least one track".into());
    }
    let mut k = k.clone();
    k.name = name.clone();
    k.category = "USER".into();
    std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    let f = file_in(d, &name);
    let text = serde_json::to_string_pretty(&k).map_err(|e| e.to_string())?;
    let tmp = f.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &f).map_err(|e| format!("{}: {e}", f.display()))?;
    Ok(f)
}

/// Delete user kit `name`.
pub fn delete(name: &str) -> Result<(), String> {
    let f = file_in(&dir(), name);
    std::fs::remove_file(&f).map_err(|e| format!("{}: {e}", f.display()))
}

/// Every kit: the factory ones, then the user's.
pub fn all() -> Vec<Kit> {
    let mut v = factory();
    v.extend(user());
    v
}

/// Kit `name` (any case).
pub fn find(name: &str) -> Option<Kit> {
    all()
        .into_iter()
        .find(|k| k.name.eq_ignore_ascii_case(name.trim()))
}

#[path = "kits_factory.rs"]
mod factory_defs;
pub use factory_defs::{factory, CATEGORIES};

#[cfg(test)]
#[path = "kits_tests.rs"]
mod tests;
