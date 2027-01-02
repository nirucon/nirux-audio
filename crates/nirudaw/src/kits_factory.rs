//! 1.20 kits: the factory kits. Group kits (DRUMS, GUITAR PACK, VOCALS,
//! BASS) and genre band kits (DOOM, BLACK METAL, DEATH/DOOM, POST-BLACK,
//! DARK AMBIENT, PAGAN/RITUAL), built from the factory strips and the
//! plugins' own presets. Every part's chain starts with a KIT EQ
//! (NIRUEQ from INIT) that carves its room in the band: the guitars
//! leave the low end to the bass, the bass dips where the kick's sub
//! sits, the guitars and pads open a presence pocket for the vocal.
use super::{Kit, KitPart, KitReturn, SmartEq};
use crate::strips::{self, Return, StripPreset, StripSend};
use crate::templates::TSlot;

type Set = &'static [(&'static str, f32)];

/// A plugin with a preset and values over it.
type Fx = (&'static str, &'static str, Set);

fn slot(plugin: &str, preset: &str, set: &[(&str, f32)]) -> Option<TSlot> {
    Some(TSlot {
        plugin: plugin.into(),
        state: strips::state_of(plugin, preset, set)?,
        bypass: false,
    })
}

/// The KIT EQ: NIRUEQ from INIT with `set` (24 dB/oct low cut when a
/// low cut is set, 12 dB/oct high cut when a high cut is).
fn kit_eq(set: &[(&str, f32)]) -> Option<TSlot> {
    if set.is_empty() {
        return None;
    }
    let mut v: Vec<(&str, f32)> = Vec::new();
    if set.iter().any(|(k, _)| *k == "lowcut_freq") {
        v.push(("lowcut_slope", 3.0));
    }
    if set.iter().any(|(k, _)| *k == "highcut_freq") {
        v.push(("highcut_slope", 2.0));
    }
    v.extend_from_slice(set);
    slot("nirueq", "Init", &v)
}

/// Factory strip `name`.
fn fs(name: &str) -> StripPreset {
    strips::factory()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("factory strip {name}"))
}

/// A strip of the kit's own.
fn own(
    name: &str,
    description: &str,
    fx: &[Fx],
    sends: &[(Return, f32)],
    volume: f32,
    pan: Option<f32>,
    bus: bool,
) -> StripPreset {
    StripPreset {
        name: name.into(),
        category: "KIT".into(),
        description: description.into(),
        fx: fx.iter().filter_map(|(p, pr, s)| slot(p, pr, s)).collect(),
        sends: sends
            .iter()
            .map(|(k, db)| StripSend {
                to: k.plugin().0.into(),
                kind: Some(*k),
                level_db: *db,
                pre: false,
            })
            .collect(),
        volume_db: Some(volume),
        pan,
        color: None,
        bus,
        factory: true,
    }
}

/// A part: role, strip, then the builder calls.
fn part(role: &str, strip: StripPreset) -> KitPart {
    KitPart {
        role: role.into(),
        also: Vec::new(),
        names: Vec::new(),
        words: Vec::new(),
        smarteq: super::smarteq_role(role).map(|r| SmartEq {
            role: r.into(),
            style: None,
        }),
        strip,
        bus: None,
        balance_db: None,
    }
}

impl KitPart {
    fn carve(mut self, set: &[(&str, f32)]) -> Self {
        if let Some(eq) = kit_eq(set) {
            self.strip.fx.insert(0, eq);
        }
        self
    }
    fn into_bus(mut self, b: &str) -> Self {
        self.bus = Some(b.into());
        self
    }
    fn bal(mut self, db: f32) -> Self {
        self.balance_db = Some(db);
        self
    }
    fn also(mut self, r: &[&str]) -> Self {
        self.also = r.iter().map(|x| x.to_string()).collect();
        self
    }
    /// Track-name words it takes before the roles (1.21).
    fn words(mut self, w: &[&str]) -> Self {
        self.words = w.iter().map(|x| x.to_string()).collect();
        self
    }
    fn pan(mut self, p: f32) -> Self {
        self.strip.pan = Some(p);
        self
    }
    /// Its sends: (return name, kind, level).
    fn sends(mut self, s: &[(&str, Return, f32)]) -> Self {
        self.strip.sends = s
            .iter()
            .map(|(to, k, db)| StripSend {
                to: (*to).into(),
                kind: Some(*k),
                level_db: *db,
                pre: false,
            })
            .collect();
        self
    }
}

/// A fully wet return: low and high cut, then `fx` at mix 100.
fn ret(name: &str, kind: Return, fx: Fx, lowcut: f32, highcut: f32) -> KitReturn {
    let mut v = Vec::new();
    v.extend(slot(
        "nirueq",
        "Init",
        &[
            ("lowcut_slope", 3.0),
            ("lowcut_freq", lowcut),
            ("highcut_slope", 2.0),
            ("highcut_freq", highcut),
        ],
    ));
    let mut set: Vec<(&str, f32)> = fx.2.to_vec();
    set.push(("mix", 100.0));
    v.extend(slot(fx.0, fx.1, &set));
    KitReturn {
        name: name.into(),
        kind: Some(kind),
        fx: v,
        volume_db: Some(0.0),
    }
}

fn kit(name: &str, category: &str, description: &str, style: Option<&str>) -> Kit {
    Kit {
        name: name.into(),
        category: category.into(),
        description: description.into(),
        style: style.map(|s| s.into()),
        returns: Vec::new(),
        parts: Vec::new(),
        factory: true,
    }
}

/// Each part's NIRUSMARTEQ gets the kit's style.
fn styled(mut k: Kit) -> Kit {
    for p in &mut k.parts {
        if let Some(se) = &mut p.smarteq {
            se.style = k.style.clone();
        }
        p.strip.factory = true;
    }
    k
}

// ---------------------------------------------------------------- shared strips

fn toms() -> StripPreset {
    own(
        "TOMS",
        "Toms: bleed gated out, box taken out, thunder",
        &[
            ("nirugate", "Tom Cleaner", &[]),
            (
                "nirueq",
                "Init",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 60.0),
                    ("lm_freq", 420.0),
                    ("lm_gain", -3.0),
                    ("lm_q", 1.2),
                ],
            ),
            ("nirucomp", "Tom Thunder", &[("output", -5.0)]),
        ],
        &[],
        0.0,
        None,
        false,
    )
}

fn overheads() -> StripPreset {
    own(
        "OVERHEADS",
        "Overheads and hats: the kick and toms left to their mics, tamed",
        &[
            (
                "nirueq",
                "Init",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 220.0)],
            ),
            ("nirucomp", "Overheads Tame", &[("output", -1.0)]),
        ],
        &[],
        -2.0,
        None,
        false,
    )
}

fn lead_guitar() -> StripPreset {
    own(
        "GUITAR LEAD",
        "Lead guitar after NIRURIG: focus, level, echo and a little hall",
        &[
            (
                "nirueq",
                "Init",
                &[
                    ("lowcut_slope", 3.0),
                    ("lowcut_freq", 110.0),
                    ("hm_freq", 1800.0),
                    ("hm_gain", 2.0),
                    ("hm_q", 0.9),
                ],
            ),
            ("nirucomp", "Guitar Wall", &[]),
        ],
        &[(Return::Delay, -14.0), (Return::Reverb, -18.0)],
        -1.0,
        None,
        false,
    )
}

fn doubles() -> StripPreset {
    own(
        "VOCAL DOUBLE",
        "Doubles and backing vocals: thinner, even, under the lead",
        &[
            (
                "nirueq",
                "Vocal Presence",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 150.0)],
            ),
            ("nirucomp", "Backing Vocals", &[]),
        ],
        &[(Return::Reverb, -12.0)],
        -5.0,
        None,
        false,
    )
}

fn bass_bus() -> StripPreset {
    own(
        "BASS BUS",
        "For a bus of basses: rumble out, the low end held together",
        &[
            (
                "nirueq",
                "Init",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 30.0)],
            ),
            ("nirucomp", "Bass Even", &[]),
        ],
        &[],
        0.0,
        None,
        true,
    )
}

fn frame_drum() -> StripPreset {
    own(
        "FRAME DRUM",
        "Frame and shaman drums: a ritual channel, the skin's body, a stone room",
        &[
            ("nirustrip", "Ritual Drum Channel", &[]),
            ("nirueq", "Pagan Frame Drum", &[]),
        ],
        &[(Return::Reverb, -12.0)],
        0.0,
        None,
        false,
    )
}

fn perc() -> StripPreset {
    own(
        "PERCUSSION",
        "Rattles, bells and small hits: lows out, softened, a lot of room",
        &[
            (
                "nirueq",
                "Init",
                &[("lowcut_slope", 3.0), ("lowcut_freq", 200.0)],
            ),
            ("nirucomp", "Beat Glue", &[("output", -5.0)]),
        ],
        &[(Return::Reverb, -10.0)],
        -3.0,
        None,
        false,
    )
}

fn natural() -> StripPreset {
    own(
        "NATURAL",
        "Flutes, lyres, fiddles and acoustic strings: warm, even, in the room",
        &[
            ("nirustrip", "Pagan Acoustic", &[]),
            ("nirucomp", "Acoustic Strum", &[]),
        ],
        &[(Return::Reverb, -12.0)],
        -1.0,
        None,
        false,
    )
}

fn narration() -> StripPreset {
    own(
        "NARRATION",
        "A narrating voice: close, warm valve, steady, a little room",
        &[
            ("nirustrip", "Broadcast Valve Voice", &[]),
            ("nirucomp", "Clean Vocal Level", &[]),
        ],
        &[(Return::Reverb, -20.0)],
        0.0,
        Some(0.0),
        false,
    )
}

fn chant() -> StripPreset {
    own(
        "CHANT",
        "Chants and choirs: the chest kept, glued, a big hall behind",
        &[
            ("nirueq", "Ritual Chant Body", &[]),
            ("nirucomp", "Doom Chant", &[]),
        ],
        &[(Return::Reverb, -9.0), (Return::Delay, -20.0)],
        -2.0,
        None,
        false,
    )
}

fn industrial() -> StripPreset {
    own(
        "INDUSTRIAL HITS",
        "Death industrial hits and metal: the strip's grind, squashed",
        &[
            ("nirustrip", "Death Industrial Strip", &[]),
            ("nirucomp", "Industrial Squash", &[]),
        ],
        &[(Return::Reverb, -12.0)],
        -2.0,
        None,
        false,
    )
}

fn keys() -> StripPreset {
    own(
        "KEYS",
        "Keys, organs and synths: analog desk colour, breathing, a hall",
        &[
            ("nirustrip", "Synth Bus Analog", &[]),
            ("nirucomp", "Pad Breathe", &[]),
        ],
        &[(Return::Reverb, -14.0)],
        -2.0,
        None,
        false,
    )
}

// ---------------------------------------------------------------- group kits

fn drums_kit() -> Kit {
    let mut k = kit(
        "DRUMS",
        "GROUP",
        "A miked kit: kick, snare, toms, overheads, room and the drum bus, a shared drum room",
        None,
    );
    k.returns.push(ret(
        "DRUM ROOM",
        Return::Reverb,
        ("niruverb", "Drum Room", &[]),
        150.0,
        9000.0,
    ));
    let room = |db: f32| [("DRUM ROOM", Return::Reverb, db)];
    k.parts = vec![
        part("kick", fs("KICK")).into_bus("drum_bus").bal(0.0),
        part("snare", fs("SNARE"))
            .sends(&room(-14.0))
            .into_bus("drum_bus")
            .bal(-1.0),
        part("tom", toms())
            .sends(&room(-16.0))
            .into_bus("drum_bus")
            .bal(-4.0),
        part("oh", overheads())
            .also(&["hat"])
            .into_bus("drum_bus")
            .bal(-8.0),
        part("room", fs("ROOM")).into_bus("drum_bus").bal(-10.0),
        part("drum_bus", fs("DRUM BUS")),
    ];
    k
}

fn guitar_kit() -> Kit {
    let mut k = kit(
        "GUITAR PACK",
        "GROUP",
        "Rhythm guitars left and right, a lead, the guitar bus",
        None,
    );
    k.parts = vec![
        part("gtr_l", fs("GUITAR WALL L"))
            .into_bus("gtr_bus")
            .bal(0.0),
        part("gtr_r", fs("GUITAR WALL R"))
            .into_bus("gtr_bus")
            .bal(0.0),
        part("gtr_lead", lead_guitar()).into_bus("gtr_bus").bal(1.0),
        part("gtr_bus", fs("GUITAR BUS")),
    ];
    k
}

fn vocal_kit() -> Kit {
    let mut k = kit(
        "VOCALS",
        "GROUP",
        "Lead vocal, doubles, screams and the vocal bus, shared hall and echo",
        None,
    );
    k.parts = vec![
        part("vox_lead", fs("VOCAL CLEAN"))
            .into_bus("vox_bus")
            .bal(0.0),
        part("vox_double", doubles()).into_bus("vox_bus").bal(-7.0),
        part("vox_scream", fs("VOCAL SCREAM"))
            .into_bus("vox_bus")
            .bal(-1.0),
        part("narration", fs("VOCAL WHISPER"))
            .into_bus("vox_bus")
            .bal(0.0),
        part("vox_bus", fs("VOCAL BUS")),
    ];
    k
}

fn bass_kit() -> Kit {
    let mut k = kit(
        "BASS",
        "GROUP",
        "A DI bass and its amp or drive side, summed on a bass bus",
        None,
    );
    k.parts = vec![
        part("bass_di", fs("BASS DI")).into_bus("bass_bus").bal(0.0),
        part("bass_amp", fs("BASS DRIVE"))
            .into_bus("bass_bus")
            .bal(-3.0),
        part("bass_bus", bass_bus()),
    ];
    k
}

// ---------------------------------------------------------------- band kits

/// A metal band kit's carving and balance.
struct Band {
    name: &'static str,
    style: &'static str,
    description: &'static str,
    verb: Fx,
    dly: Fx,
    vocal: &'static str,
    kick: Set,
    snare: Set,
    bass: Set,
    gtr: Set,
    lead: Set,
    vox: Set,
    scream: Set,
    pad: Set,
    drone: Set,
    /// Pan of the rhythm guitars.
    wide: f32,
    /// BALANCE: kick, snare, toms, OH, room, bass DI, bass amp, rhythm
    /// guitars, lead, vocal, doubles, scream, pad, drone, keys.
    bal: [f32; 15],
}

const DOOM: Band = Band {
    name: "DOOM",
    style: "doom",
    description:
        "Slow and heavy: guitars wall up from 90 Hz, bass owns the weight, a cavern for all",
    verb: ("niruverb", "Doom Riff Cavern", &[]),
    dly: ("nirudelay", "Doom Riff Echo", &[]),
    vocal: "VOCAL DARK",
    kick: &[
        ("lowcut_freq", 28.0),
        ("lm_freq", 380.0),
        ("lm_gain", -2.0),
        ("lm_q", 1.4),
    ],
    snare: &[("lowcut_freq", 90.0)],
    bass: &[
        ("lowcut_freq", 35.0),
        ("lm_freq", 58.0),
        ("lm_gain", -2.0),
        ("lm_q", 1.4),
        ("highcut_freq", 6000.0),
    ],
    gtr: &[
        ("lowcut_freq", 90.0),
        ("lm_freq", 250.0),
        ("lm_gain", -1.5),
        ("hm_freq", 2800.0),
        ("hm_gain", -2.0),
        ("hm_q", 1.2),
        ("highcut_freq", 9000.0),
    ],
    lead: &[
        ("lowcut_freq", 120.0),
        ("hm_freq", 2800.0),
        ("hm_gain", -1.0),
    ],
    vox: &[
        ("lowcut_freq", 100.0),
        ("lm_freq", 300.0),
        ("lm_gain", -1.0),
        ("hm_freq", 3000.0),
        ("hm_gain", 1.5),
    ],
    scream: &[
        ("lowcut_freq", 120.0),
        ("hm_freq", 2600.0),
        ("hm_gain", 1.0),
    ],
    pad: &[
        ("lowcut_freq", 180.0),
        ("hm_freq", 3000.0),
        ("hm_gain", -2.5),
        ("hm_q", 0.9),
        ("output", 3.0),
    ],
    drone: &[("lowcut_freq", 60.0), ("lm_freq", 120.0), ("lm_gain", -2.0)],
    wide: 0.7,
    bal: [
        0.0, -1.0, -3.0, -8.0, -10.0, -1.0, -3.0, -1.0, -2.0, -1.0, -7.0, -1.0, -9.0, -8.0, -7.0,
    ],
};

const BLACK: Band = Band {
    name: "BLACK METAL",
    style: "black_metal",
    description: "Cold and fast: thin bright guitars wide, fizz tamed, clicky kick, a frozen hall",
    verb: ("niruverb", "Cathedral of Ash", &[]),
    dly: ("nirudelay", "Dotted Eighth", &[]),
    vocal: "VOCAL SCREAM",
    kick: &[
        ("lowcut_freq", 35.0),
        ("hm_freq", 4500.0),
        ("hm_gain", 2.5),
        ("hm_q", 1.2),
    ],
    snare: &[
        ("lowcut_freq", 120.0),
        ("hm_freq", 5000.0),
        ("hm_gain", 1.0),
    ],
    bass: &[
        ("lowcut_freq", 40.0),
        ("lm_freq", 60.0),
        ("lm_gain", -1.5),
        ("lm_q", 1.4),
        ("highcut_freq", 4500.0),
    ],
    gtr: &[
        ("lowcut_freq", 140.0),
        ("hm_freq", 2800.0),
        ("hm_gain", -1.5),
        ("hm_q", 1.2),
        ("highcut_freq", 8500.0),
    ],
    lead: &[("lowcut_freq", 150.0), ("highcut_freq", 9000.0)],
    vox: &[
        ("lowcut_freq", 120.0),
        ("hm_freq", 3000.0),
        ("hm_gain", 1.5),
    ],
    scream: &[
        ("lowcut_freq", 160.0),
        ("hm_freq", 2500.0),
        ("hm_gain", 1.5),
    ],
    pad: &[
        ("lowcut_freq", 220.0),
        ("hm_freq", 2800.0),
        ("hm_gain", -2.0),
        ("hm_q", 0.9),
        ("output", 3.0),
    ],
    drone: &[("lowcut_freq", 80.0)],
    wide: 0.85,
    bal: [
        -3.0, -1.0, -4.0, -6.0, -12.0, -4.0, -6.0, 0.0, -2.0, -1.0, -7.0, -1.5, -8.0, -10.0, -8.0,
    ],
};

const DEATH_DOOM: Band = Band {
    name: "DEATH/DOOM",
    style: "death_doom",
    description: "Crushing: scooped guitars from 100 Hz, growls up front, kick punching through",
    verb: ("niruverb", "Death Growl Chamber", &[]),
    dly: ("nirudelay", "Death Vocal Throw", &[]),
    vocal: "VOCAL SCREAM",
    kick: &[("lowcut_freq", 30.0), ("hm_freq", 3500.0), ("hm_gain", 2.0)],
    snare: &[("lowcut_freq", 100.0)],
    bass: &[
        ("lowcut_freq", 38.0),
        ("lm_freq", 60.0),
        ("lm_gain", -2.0),
        ("lm_q", 1.4),
        ("highcut_freq", 5500.0),
    ],
    gtr: &[
        ("lowcut_freq", 100.0),
        ("lm_freq", 400.0),
        ("lm_gain", -2.5),
        ("lm_q", 0.9),
        ("hm_freq", 2500.0),
        ("hm_gain", -1.5),
        ("highcut_freq", 9000.0),
    ],
    lead: &[("lowcut_freq", 120.0)],
    vox: &[
        ("lowcut_freq", 100.0),
        ("hm_freq", 2800.0),
        ("hm_gain", 1.5),
    ],
    scream: &[
        ("lowcut_freq", 100.0),
        ("lm_freq", 300.0),
        ("lm_gain", -1.5),
        ("hm_freq", 2000.0),
        ("hm_gain", 1.5),
    ],
    pad: &[
        ("lowcut_freq", 200.0),
        ("hm_freq", 2500.0),
        ("hm_gain", -2.0),
        ("output", 3.0),
    ],
    drone: &[("lowcut_freq", 60.0)],
    wide: 0.75,
    bal: [
        0.0, -1.0, -3.0, -8.0, -10.0, -2.0, -4.0, -0.5, -2.0, -1.0, -7.0, 0.0, -9.0, -9.0, -8.0,
    ],
};

const POST_BLACK: Band = Band {
    name: "POST-BLACK",
    style: "post_black",
    description:
        "Wide and bright: shimmering guitar walls, buried screams, pads and a glacier hall",
    verb: ("niruverb", "Frozen Glacier", &[]),
    dly: ("nirudelay", "Ambient Wash", &[]),
    vocal: "VOCAL SCREAM",
    kick: &[("lowcut_freq", 32.0), ("hm_freq", 4000.0), ("hm_gain", 1.5)],
    snare: &[("lowcut_freq", 110.0)],
    bass: &[
        ("lowcut_freq", 38.0),
        ("lm_freq", 58.0),
        ("lm_gain", -1.5),
        ("lm_q", 1.4),
        ("highcut_freq", 5000.0),
    ],
    gtr: &[
        ("lowcut_freq", 130.0),
        ("hm_freq", 3000.0),
        ("hm_gain", -1.5),
        ("highcut_freq", 10000.0),
    ],
    lead: &[("lowcut_freq", 140.0)],
    vox: &[
        ("lowcut_freq", 110.0),
        ("hm_freq", 3000.0),
        ("hm_gain", 1.5),
    ],
    scream: &[
        ("lowcut_freq", 150.0),
        ("hm_freq", 2500.0),
        ("hm_gain", 1.0),
    ],
    pad: &[
        ("lowcut_freq", 200.0),
        ("hm_freq", 3000.0),
        ("hm_gain", -2.0),
        ("output", 3.0),
    ],
    drone: &[("lowcut_freq", 70.0)],
    wide: 0.9,
    bal: [
        -2.0, -1.5, -4.0, -5.0, -9.0, -3.0, -5.0, 0.0, -1.0, -1.0, -7.0, -3.0, -5.0, -8.0, -5.0,
    ],
};

fn band(b: &Band) -> Kit {
    let mut k = kit(b.name, "GENRE", b.description, Some(b.style));
    k.returns = vec![
        ret("VERB", Return::Reverb, b.verb, 200.0, 8000.0),
        ret("DLY", Return::Delay, b.dly, 250.0, 6000.0),
    ];
    let a = b.bal;
    let gtr = |s: &str, pan: f32| part(if pan < 0.0 { "gtr_l" } else { "gtr_r" }, fs(s)).pan(pan);
    k.parts = vec![
        part("kick", fs("KICK"))
            .carve(b.kick)
            .into_bus("drum_bus")
            .bal(a[0]),
        part("snare", fs("SNARE"))
            .carve(b.snare)
            .into_bus("drum_bus")
            .bal(a[1]),
        part("tom", toms()).into_bus("drum_bus").bal(a[2]),
        part("oh", overheads())
            .also(&["hat"])
            .into_bus("drum_bus")
            .bal(a[3]),
        part("room", fs("ROOM")).into_bus("drum_bus").bal(a[4]),
        part("drum_bus", fs("DRUM BUS")),
        part("bass_di", fs("BASS DI")).carve(b.bass).bal(a[5]),
        part("bass_amp", fs("BASS DRIVE")).carve(b.bass).bal(a[6]),
        gtr("GUITAR WALL L", -b.wide)
            .carve(b.gtr)
            .into_bus("gtr_bus")
            .bal(a[7]),
        gtr("GUITAR WALL R", b.wide)
            .carve(b.gtr)
            .into_bus("gtr_bus")
            .bal(a[7]),
        part("gtr_lead", lead_guitar())
            .carve(b.lead)
            .into_bus("gtr_bus")
            .bal(a[8]),
        part("gtr_bus", fs("GUITAR BUS")),
        part("vox_lead", fs(b.vocal))
            .carve(if b.vocal == "VOCAL SCREAM" {
                b.scream
            } else {
                b.vox
            })
            .into_bus("vox_bus")
            .bal(a[9]),
        part("vox_double", doubles())
            .carve(b.vox)
            .into_bus("vox_bus")
            .bal(a[10]),
        part("vox_scream", fs("VOCAL SCREAM"))
            .carve(b.scream)
            .into_bus("vox_bus")
            .bal(a[11]),
        part("vox_bus", fs("VOCAL BUS")),
        part("pad", fs("PAD")).carve(b.pad).bal(a[12]),
        part("drone", fs("DRONE")).carve(b.drone).bal(a[13]),
        part("keys", keys()).carve(b.pad).bal(a[14]),
    ];
    // A clean vocal in a screaming genre is a clean vocal still.
    if b.vocal == "VOCAL SCREAM" {
        k.parts[12] = part("vox_lead", fs("VOCAL CLEAN"))
            .carve(b.vox)
            .into_bus("vox_bus")
            .bal(a[9]);
    }
    styled(k)
}

fn dark_ambient_kit() -> Kit {
    let mut k = kit(
        "DARK AMBIENT",
        "GENRE",
        "Dark ambient and death industrial: drones own the low end, pads above, voices in a pocket",
        Some("dark_ambient"),
    );
    k.returns = vec![
        ret(
            "VERB",
            Return::Reverb,
            ("niruverb", "Endless Void", &[]),
            120.0,
            7000.0,
        ),
        ret(
            "DLY",
            Return::Delay,
            ("nirudelay", "Tape Loop Decay", &[]),
            200.0,
            5000.0,
        ),
    ];
    let pocket: Set = &[("hm_freq", 3000.0), ("hm_gain", -2.0), ("hm_q", 0.9)];
    k.parts = vec![
        part("drone", fs("DRONE"))
            .carve(&[("lowcut_freq", 25.0), ("lm_freq", 250.0), ("lm_gain", -1.5)])
            .bal(0.0),
        part("pad", fs("PAD"))
            .carve(&[
                ("lowcut_freq", 180.0),
                ("lm_freq", 300.0),
                ("lm_gain", -1.5),
                ("hm_freq", 3000.0),
                ("hm_gain", -2.0),
                ("hm_q", 0.9),
                ("output", 3.0),
            ])
            .bal(-2.0),
        part("keys", keys())
            .carve(&[("lowcut_freq", 150.0), pocket[0], pocket[1], pocket[2]])
            .bal(-4.0),
        part("perc", industrial())
            .also(&["kick", "snare", "tom", "frame_drum"])
            .carve(&[("lowcut_freq", 45.0), ("hm_freq", 3000.0), ("hm_gain", 1.0)])
            .bal(-3.0),
        part("gtr", fs("GUITAR AMBIENT"))
            .also(&["gtr_l", "gtr_r", "gtr_lead"])
            .carve(&[("lowcut_freq", 150.0), pocket[0], pocket[1], pocket[2]])
            .bal(-3.0),
        part("narration", narration())
            .carve(&[
                ("lowcut_freq", 100.0),
                ("hm_freq", 3200.0),
                ("hm_gain", 2.0),
            ])
            .bal(-1.0),
        part("vox_lead", fs("VOCAL WHISPER"))
            .also(&["vox_double", "vox_scream"])
            .carve(&[("hm_freq", 3200.0), ("hm_gain", 1.5)])
            .bal(-1.0),
        part("bass_di", fs("BASS DRIVE"))
            .also(&["bass_amp"])
            .carve(&[("lowcut_freq", 35.0), ("highcut_freq", 3000.0)])
            .bal(-3.0),
    ];
    styled(k)
}

fn pagan_kit() -> Kit {
    let mut k = kit(
        "PAGAN/RITUAL",
        "GENRE",
        "Frame drums, natural instruments, chants and a narrating voice in a stave church",
        Some("pagan"),
    );
    k.returns = vec![
        ret(
            "VERB",
            Return::Reverb,
            ("niruverb", "Stave Church", &[]),
            150.0,
            8000.0,
        ),
        ret(
            "DLY",
            Return::Delay,
            ("nirudelay", "Tape Echo Chants", &[]),
            250.0,
            6000.0,
        ),
    ];
    k.parts = vec![
        part("frame_drum", frame_drum())
            .also(&["tom", "kick"])
            .carve(&[("lowcut_freq", 40.0), ("lm_freq", 400.0), ("lm_gain", -2.0)])
            .bal(0.0),
        part("perc", perc()).also(&["oh", "snare"]).bal(-8.0),
        part("natural", natural())
            .also(&["gtr", "gtr_l", "gtr_r", "gtr_lead", "keys"])
            .carve(&[
                ("lowcut_freq", 110.0),
                ("hm_freq", 3000.0),
                ("hm_gain", -1.5),
                ("hm_q", 1.0),
            ])
            .bal(-3.0),
        part("narration", narration())
            .carve(&[
                ("lowcut_freq", 90.0),
                ("lm_freq", 250.0),
                ("lm_gain", -1.0),
                ("hm_freq", 2800.0),
                ("hm_gain", 1.5),
            ])
            .bal(-1.0),
        part("vox_double", chant())
            .also(&["vox_scream"])
            .carve(&[
                ("lowcut_freq", 110.0),
                ("hm_freq", 3000.0),
                ("hm_gain", -1.0),
            ])
            .bal(-4.0),
        part("vox_lead", fs("VOCAL DARK"))
            .carve(&[("hm_freq", 2800.0), ("hm_gain", 1.5)])
            .bal(-1.0),
        part("drone", fs("DRONE"))
            .also(&["pad"])
            .carve(&[
                ("lowcut_freq", 30.0),
                ("hm_freq", 3000.0),
                ("hm_gain", -2.0),
            ])
            .bal(-6.0),
        part("bass_di", fs("BASS DI"))
            .also(&["bass_amp"])
            .carve(&[("lowcut_freq", 35.0)])
            .bal(-3.0),
    ];
    styled(k)
}

fn ambient_kit() -> Kit {
    let mut k = kit(
        "AMBIENT",
        "GENRE",
        "Light ambient: open pads and guitars, soft keys, long echoes, a voice in front",
        Some("ambient"),
    );
    k.returns = vec![
        ret(
            "VERB",
            Return::Reverb,
            ("niruverb", "Frozen Choir", &[]),
            150.0,
            9000.0,
        ),
        ret(
            "DLY",
            Return::Delay,
            ("nirudelay", "Ambient Wash", &[]),
            250.0,
            7000.0,
        ),
    ];
    k.parts = vec![
        part("pad", fs("PAD"))
            .also(&["drone"])
            .carve(&[
                ("lowcut_freq", 80.0),
                ("hm_freq", 3000.0),
                ("hm_gain", -1.5),
            ])
            .bal(0.0),
        part("keys", keys())
            .carve(&[
                ("lowcut_freq", 100.0),
                ("hm_freq", 3000.0),
                ("hm_gain", -1.5),
            ])
            .bal(-2.0),
        part("gtr", fs("GUITAR AMBIENT"))
            .also(&["gtr_l", "gtr_r", "gtr_lead", "natural"])
            .carve(&[("lowcut_freq", 130.0)])
            .bal(-2.0),
        part("vox_lead", fs("VOCAL CLEAN"))
            .also(&["vox_double", "narration"])
            .carve(&[("hm_freq", 3000.0), ("hm_gain", 1.0)])
            .bal(0.0),
        part("perc", perc())
            .also(&["kick", "snare", "oh", "frame_drum"])
            .bal(-6.0),
        part("bass_di", fs("BASS DI"))
            .also(&["bass_amp"])
            .carve(&[("lowcut_freq", 35.0)])
            .bal(-3.0),
    ];
    styled(k)
}

// ---------------------------------------------------------------- dungeon synth

/// A DUNGEON SYNTH kit (1.21): the parts of a dungeon synth piece as
/// NIRUDDS plays them on its own tracks (multi-out) or as separate
/// instruments: organ, choir, strings, brass, a lead, the drone, drums
/// and the atmosphere, into one bus with a cassette on it, and a big dark
/// reverb and a murky delay of their own.
struct Dungeon {
    name: &'static str,
    description: &'static str,
    /// The strips' name start ("DUNGEON", "WINTER").
    tag: &'static str,
    verb: (&'static str, &'static str, f32, f32),
    dly: (&'static str, &'static str, f32, f32),
    bus: &'static [Fx],
    /// KIT EQ per part: organ, choir, strings, brass, lead, drone, drums,
    /// atmosphere.
    carve: [Set; 8],
    /// BALANCE per part, same order.
    bal: [f32; 8],
    /// Sends to the reverb per part, same order (dB).
    wet: [f32; 8],
}

const DUNGEON: Dungeon = Dungeon {
    name: "DUNGEON SYNTH",
    description:
        "Dungeon synth: organ, choir, strings, brass, drone and war drums into a cassette, a crypt",
    tag: "DUNGEON",
    verb: ("CRYPT", "The Abyss", 150.0, 5500.0),
    dly: ("CRYPT DLY", "BBD Murk", 250.0, 4000.0),
    bus: &[
        ("nirutape", "Lo-fi Cassette", &[]),
        ("nirucomp", "Drone Glue", &[]),
    ],
    carve: [
        &[("lowcut_freq", 45.0), ("lm_freq", 300.0), ("lm_gain", -1.5)],
        &[
            ("lowcut_freq", 120.0),
            ("hm_freq", 3000.0),
            ("hm_gain", -1.5),
        ],
        &[
            ("lowcut_freq", 90.0),
            ("lm_freq", 250.0),
            ("lm_gain", -1.0),
            ("hm_freq", 3500.0),
            ("hm_gain", -2.0),
        ],
        &[
            ("lowcut_freq", 100.0),
            ("lm_freq", 350.0),
            ("lm_gain", -1.5),
            ("highcut_freq", 9000.0),
        ],
        &[
            ("lowcut_freq", 150.0),
            ("hm_freq", 2800.0),
            ("hm_gain", 1.0),
        ],
        &[("lowcut_freq", 25.0), ("lm_freq", 250.0), ("lm_gain", -1.5)],
        &[("lowcut_freq", 35.0), ("lm_freq", 400.0), ("lm_gain", -2.0)],
        &[
            ("lowcut_freq", 60.0),
            ("hm_freq", 3000.0),
            ("hm_gain", -2.0),
            ("highcut_freq", 9000.0),
        ],
    ],
    bal: [-1.0, -3.0, -2.0, -3.0, -1.0, -1.0, -2.0, -7.0],
    wet: [-10.0, -7.0, -9.0, -9.0, -11.0, -12.0, -8.0, -6.0],
};

const DUNGEON_WINTER: Dungeon = Dungeon {
    name: "DUNGEON WINTER",
    description:
        "Winter dungeon synth: colder and wider, air on the strings and choir, a frozen hall, tape",
    tag: "WINTER",
    verb: ("FROST", "Frozen Glacier", 200.0, 8000.0),
    dly: ("FROST DLY", "Frozen Loop", 300.0, 6000.0),
    bus: &[
        ("nirutape", "4-Track Demo 1987", &[]),
        ("nirucomp", "Pad Breathe", &[]),
    ],
    carve: [
        &[("lowcut_freq", 70.0), ("lm_freq", 300.0), ("lm_gain", -2.0)],
        &[
            ("lowcut_freq", 150.0),
            ("lm_freq", 300.0),
            ("lm_gain", -1.5),
        ],
        &[
            ("lowcut_freq", 120.0),
            ("lm_freq", 250.0),
            ("lm_gain", -2.0),
        ],
        &[
            ("lowcut_freq", 110.0),
            ("lm_freq", 350.0),
            ("lm_gain", -1.5),
            ("highcut_freq", 10000.0),
        ],
        &[
            ("lowcut_freq", 180.0),
            ("hm_freq", 3000.0),
            ("hm_gain", 1.0),
        ],
        &[("lowcut_freq", 30.0), ("lm_freq", 250.0), ("lm_gain", -2.0)],
        &[("lowcut_freq", 40.0), ("lm_freq", 400.0), ("lm_gain", -2.5)],
        &[("lowcut_freq", 80.0), ("lm_freq", 300.0), ("lm_gain", -1.5)],
    ],
    bal: [-2.0, -2.0, -1.0, -4.0, -1.0, -2.0, -4.0, -5.0],
    wet: [-9.0, -6.0, -7.0, -9.0, -10.0, -12.0, -9.0, -5.0],
};

fn dungeon_kit(d: &Dungeon) -> Kit {
    let mut k = kit(d.name, "GENRE", d.description, Some("dark_ambient"));
    k.returns = vec![
        ret(
            d.verb.0,
            Return::Reverb,
            ("niruverb", d.verb.1, &[]),
            d.verb.2,
            d.verb.3,
        ),
        ret(
            d.dly.0,
            Return::Delay,
            ("nirudelay", d.dly.1, &[]),
            d.dly.2,
            d.dly.3,
        ),
    ];
    let name = |what: &str| format!("{} {what}", d.tag);
    let strip = |what: &str, desc: &str, fx: &[Fx], vol: f32| {
        own(&name(what), desc, fx, &[], vol, None, false)
    };
    let sends = |i: usize, dly: Option<f32>| {
        let mut v = vec![(d.verb.0, Return::Reverb, d.wet[i])];
        if let Some(db) = dly {
            v.push((d.dly.0, Return::Delay, db));
        }
        v
    };
    let bus_role = "dds_bus";
    let mut parts = vec![
        part(
            "organ",
            strip(
                "ORGAN",
                "Organs and harmoniums: the weight of a funeral organ, breathing",
                &[
                    ("nirustrip", "Funeral Organ Weight", &[]),
                    ("nirucomp", "Pad Breathe", &[]),
                ],
                -2.0,
            ),
        )
        .words(&["ORGAN*", "ORGEL*", "ORGL*", "HARMONIUM*", "PIPE*"])
        .also(&["keys"])
        .sends(&sends(0, None)),
        part(
            "choir",
            strip(
                "CHOIR",
                "Choirs and voices: warm, glued, far back in the vault",
                &[
                    ("nirustrip", "Choir and Strings Warmth", &[]),
                    ("nirucomp", "Doom Chant", &[]),
                ],
                -2.0,
            ),
        )
        .words(&[
            "CHOIR*", "KOR", "KOREN", "KORER", "CHANT*", "VOICES", "ROSTER", "AAH*", "OOH*",
        ])
        .also(&["vox_double", "vox_lead"])
        .sends(&sends(1, Some(-20.0))),
        part(
            "strings",
            strip(
                "STRINGS",
                "String ensembles and cellos: warmth, the top softened",
                &[
                    ("nirustrip", "Choir and Strings Warmth", &[]),
                    ("nirucomp", "Pad Breathe", &[]),
                ],
                -2.0,
            ),
        )
        .words(&[
            "STRING*",
            "STRAK*",
            "VIOLIN*",
            "VIOLA*",
            "CELLO*",
            "FIOL*",
            "ENSEMBLE*",
        ])
        .also(&["pad", "natural"])
        .sends(&sends(2, None)),
        part(
            "brass",
            strip(
                "BRASS",
                "Horns, trumpets and tubas: fanfares with an edge, a long hall",
                &[
                    ("nirustrip", "Retro Dark Lead", &[]),
                    ("nirucomp", "Synth Lead", &[]),
                ],
                -3.0,
            ),
        )
        .words(&[
            "BRASS*", "HORN*", "TRUMPET*", "TROMBON*", "TUBA*", "FANFAR*", "MASSING*", "LUR*",
        ])
        .sends(&sends(3, Some(-18.0))),
        part(
            "lead",
            strip(
                "LEAD",
                "The melody: flutes, recorders, harpsichord, a synth lead, with an echo",
                &[
                    ("nirustrip", "Retro Dark Lead", &[]),
                    ("nirucomp", "Synth Lead", &[]),
                ],
                -1.0,
            ),
        )
        .words(&[
            "FLUTE*",
            "FLOJT*",
            "RECORDER*",
            "BLOCKFLOJT*",
            "LEAD*",
            "MELOD*",
            "HARPSICH*",
            "CEMBAL*",
            "HARP*",
            "BELLS",
        ])
        .also(&["natural", "gtr_lead"])
        .sends(&sends(4, Some(-14.0))),
        part("drone", fs("DRONE"))
            .words(&["BORDUN*", "PEDAL*", "DRONE*"])
            .also(&["bass_di", "bass_amp"])
            .sends(&sends(5, None)),
        part(
            "perc",
            strip(
                "DRUMS",
                "War drums, timpani and gongs: weight kept, a stone room",
                &[
                    ("nirustrip", "Ritual Drum Channel", &[]),
                    ("nirucomp", "Doom Drum Weight", &[]),
                ],
                -2.0,
            ),
        )
        .words(&[
            "TIMP*", "PAUK*", "WAR", "WARDRUM*", "DRUM*", "TRUMM*", "GONG*", "TAIKO*", "TAMTAM*",
            "PERC*",
        ])
        .also(&["kick", "snare", "tom", "frame_drum", "oh", "room"])
        .sends(&sends(6, None)),
        part(
            "atmos",
            strip(
                "ATMOS",
                "Wind, rain, caves and noise beds: the dark drone strip, glued, very wet",
                &[
                    ("nirustrip", "Dark Ambient Drone", &[]),
                    ("nirucomp", "Drone Glue", &[]),
                ],
                -4.0,
            ),
        )
        .words(&[
            "ATMO*",
            "AMBIEN*",
            "WIND*",
            "VIND*",
            "STORM*",
            "FOG*",
            "DIMMA*",
            "RAIN*",
            "REGN*",
            "FIELD*",
            "SOUNDSCAPE*",
            "TEXTUR*",
            "NOISE*",
            "CAVE*",
            "GROTTA*",
            "FX",
        ])
        .sends(&sends(7, Some(-16.0))),
    ];
    for (i, p) in parts.iter_mut().enumerate() {
        *p = p.clone().carve(d.carve[i]).bal(d.bal[i]).into_bus(bus_role);
    }
    parts.push(
        part(
            bus_role,
            own(
                &name("BUS"),
                "The whole piece on a cassette: tape colour and a slow glue",
                d.bus,
                &[],
                0.0,
                None,
                true,
            ),
        )
        .words(&[
            "DUNGEON*",
            "DDS",
            "NIRUDDS",
            "SYNTH*",
            "ORCH*",
            "ORKEST*",
            "KEYS*",
            "ENSEMBLE*",
        ]),
    );
    k.parts = parts;
    styled(k)
}

thread_local! {
    static FACTORY: std::cell::RefCell<Option<std::rc::Rc<Vec<Kit>>>> =
        const { std::cell::RefCell::new(None) };
}

/// The kits that ship with NIRUDAW (built once per thread).
pub fn factory() -> Vec<Kit> {
    FACTORY.with(|c| {
        let mut c = c.borrow_mut();
        c.get_or_insert_with(|| std::rc::Rc::new(build()))
            .as_ref()
            .clone()
    })
}

fn build() -> Vec<Kit> {
    let mut v = vec![
        styled(drums_kit()),
        styled(guitar_kit()),
        styled(vocal_kit()),
        styled(bass_kit()),
        band(&DOOM),
        band(&BLACK),
        band(&DEATH_DOOM),
        band(&POST_BLACK),
        dark_ambient_kit(),
        pagan_kit(),
        ambient_kit(),
        dungeon_kit(&DUNGEON),
        dungeon_kit(&DUNGEON_WINTER),
    ];
    for k in &mut v {
        k.factory = true;
    }
    v
}

/// The categories, in the panel's order.
pub const CATEGORIES: &[&str] = &["GROUP", "GENRE", "USER"];
