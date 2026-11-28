//! The factory kits as source: their knobs and their patterns written as
//! step text (see `seq::parse_lane`). The preset files are generated from
//! here (`cargo test -p nirubeat --release write_kit_presets -- --ignored`)
//! and a test keeps them equal.
use crate::params::*;
use crate::seq::{self, PATTERN_COUNT};

pub struct Pattern {
    pub slot: usize,
    pub len: usize,
    /// 0 = 1/16, 1 = 1/8, 2 = 1/16T, 3 = 1/32.
    pub res: usize,
    pub lanes: &'static [(usize, &'static str)],
}

pub struct Kit {
    pub file: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub comment: &'static str,
    pub params: &'static [(&'static str, &'static str)],
    pub patterns: &'static [Pattern],
}

const fn p16(slot: usize, lanes: &'static [(usize, &'static str)]) -> Pattern {
    Pattern {
        slot,
        len: 16,
        res: 0,
        lanes,
    }
}

const fn pat(
    slot: usize,
    len: usize,
    res: usize,
    lanes: &'static [(usize, &'static str)],
) -> Pattern {
    Pattern {
        slot,
        len,
        res,
        lanes,
    }
}

const A: usize = 0;
const B: usize = 1;
const C: usize = 2;
const D: usize = 3;
const E: usize = 4;
const F: usize = 5;
const G: usize = 6;
const H: usize = 7;

pub static KITS: &[Kit] = &[
    Kit {
        file: "01-init.toml",
        name: "Init",
        category: "Start",
        comment: "A plain start: every voice at noon and a simple 4/4 beat to build on.",
        params: &[],
        patterns: &[p16(
            A,
            &[
                (KICK, "x...x...x...x..."),
                (SNARE, "....x.......x..."),
                (HAT_C, "x.x.x.x.x.x.x.x."),
            ],
        )],
    },
    Kit {
        file: "02-ritual.toml",
        name: "Ritual",
        category: "Ritual",
        comment: "War drums, frame drum and bones around a fire, a gong every second bar (80 to 100 BPM).",
        params: &[
            ("war_type", "Taiko"),
            ("war_tune", "-2"),
            ("war_decay", "62"),
            ("war_room", "35"),
            ("frame_type", "Bass"),
            ("frame_snap", "65"),
            ("frame_pan", "-25"),
            ("frame_room", "30"),
            ("tom_low_type", "Skin"),
            ("tom_low_tune", "-3"),
            ("tom_low_pan", "30"),
            ("tom_high_type", "Skin"),
            ("tom_high_pan", "-35"),
            ("chain_type", "Bones"),
            ("chain_snap", "45"),
            ("chain_pan", "40"),
            ("chain_level", "-6"),
            ("chain_room", "40"),
            ("gong_type", "Gong"),
            ("gong_snap", "45"),
            ("gong_level", "-5"),
            ("gong_room", "40"),
            ("metal_type", "Pipe"),
            ("metal_level", "-12"),
            ("metal_pan", "-50"),
            ("kick_type", "Thud"),
            ("kick_level", "-6"),
            ("room", "50"),
            ("room_decay", "3500"),
            ("room_dark", "60"),
            ("tape", "30"),
            ("glue", "25"),
            ("humanize", "25"),
            ("output", "-2.3"),
        ],
        patterns: &[
            pat(
                A,
                32,
                0,
                &[
                    (WAR, "X.......X.x.....X.......X...x.x."),
                    (FRAME, "x..x..x.x..x..x.x..x..x.x..x.x.x"),
                    (TOM_LO, "....x..........x....x.......x..."),
                    (CHAIN, "..x?...x:..x?...x:..x?...x:..x?."),
                    (GONG, "X..............................."),
                ],
            ),
            pat(
                B,
                32,
                0,
                &[
                    (WAR, "X..xX...X..xX.x.X..xX...X..xX.xx"),
                    (FRAME, "x.xx.xx.x.xx.xx.x.xx.xx.x.xx.xxx"),
                    (TOM_HI, "......x:.......x......x:....x.x."),
                    (TOM_LO, "....x.......x.......x.......x..."),
                    (CHAIN, "..x...x...x?..x...x...x...x?..x."),
                    (GONG, "X..............................."),
                ],
            ),
            p16(
                C,
                &[
                    (WAR, "X...X...X.x.XxXx"),
                    (TOM_LO, "..x...x...x.x.x."),
                    (TOM_HI, ".x...x...x.x.x.x"),
                    (FRAME, "x.x.x.x.xxxxxxxx"),
                ],
            ),
            pat(
                D,
                32,
                0,
                &[
                    (WAR, "X..............................."),
                    (FRAME, "........x...............x..x...."),
                    (CHAIN, "....x;......x;......x;......x;.."),
                    (GONG, "X..............................."),
                ],
            ),
            pat(
                E,
                32,
                0,
                &[
                    (WAR, "X...............X..............."),
                    (FRAME, "x..x..x.x..x..x.x..x..x.x..x..x."),
                ],
            ),
            p16(
                F,
                &[
                    (WAR, "X.xxX.xxX.xxX2x3"),
                    (FRAME, "xxxxxxxxxxxxxxxx"),
                    (TOM_LO, "x...x...x...x..."),
                    (TOM_HI, "..x...x...x...x."),
                    (METAL, "X.......X......."),
                    (CHAIN, ".x.x.x.x.x.x.x.x"),
                ],
            ),
        ],
    },
    Kit {
        file: "03-pagan-gathering.toml",
        name: "Pagan Gathering",
        category: "Ritual",
        comment: "A folk circle in 6/8: frame drums, log drums, hand claps, a shaker and a bell (twelve steps, 90 to 120 BPM).",
        params: &[
            ("frame_type", "Bass"),
            ("frame_snap", "75"),
            ("frame_level", "0"),
            ("tom_low_type", "Log"),
            ("tom_low_pan", "-35"),
            ("tom_high_type", "Log"),
            ("tom_high_pan", "35"),
            ("tom_high_tune", "3"),
            ("war_type", "Taiko"),
            ("war_level", "-3"),
            ("war_room", "30"),
            ("clap_type", "Clap"),
            ("clap_snap", "70"),
            ("clap_room", "40"),
            ("clap_level", "-4"),
            ("chain_type", "Shaker"),
            ("chain_level", "-8"),
            ("chain_pan", "25"),
            ("gong_type", "Bell"),
            ("gong_level", "-8"),
            ("gong_room", "45"),
            ("room", "45"),
            ("room_decay", "2400"),
            ("room_dark", "45"),
            ("tape", "25"),
            ("glue", "25"),
            ("humanize", "40"),
            ("output", "-2.5"),
        ],
        patterns: &[
            pat(
                A,
                12,
                0,
                &[
                    (FRAME, "X.xx.xX.x.x."),
                    (WAR, "X.....x....."),
                    (TOM_LO, "...x.....x.."),
                    (TOM_HI, ".x...x.x...x"),
                    (CHAIN, "x.x.x.x.x.x."),
                ],
            ),
            pat(
                B,
                12,
                0,
                &[
                    (FRAME, "X.xx.xX.xx.x"),
                    (WAR, "X.....X....."),
                    (CLAP, "...x.....x.."),
                    (TOM_HI, ".x.x.x.x.x.x"),
                    (CHAIN, "xxxxxxxxxxxx"),
                ],
            ),
            pat(
                C,
                12,
                0,
                &[
                    (FRAME, "XxxXxxXxxXxx"),
                    (WAR, "X..X..X..X.."),
                    (TOM_LO, "......x.x.xx"),
                    (TOM_HI, "x.x.x......."),
                ],
            ),
            pat(
                D,
                12,
                0,
                &[
                    (GONG, "X..........."),
                    (FRAME, "x.....x....."),
                    (CHAIN, "x:.x:.x:.x:."),
                ],
            ),
        ],
    },
    Kit {
        file: "04-foundry.toml",
        name: "Foundry",
        category: "Industrial",
        comment: "Industrial metal: anvils, chains, a punched kick and a machine snare, driven hard (100 to 130 BPM).",
        params: &[
            ("kick_type", "Punch"),
            ("kick_drive", "45"),
            ("kick_tune", "-2"),
            ("kick_room", "5"),
            ("snare_type", "Machine"),
            ("snare_drive", "35"),
            ("snare_tone", "40"),
            ("clap_type", "Crack"),
            ("clap_pan", "20"),
            ("metal_type", "Anvil"),
            ("metal_tune", "-5"),
            ("metal_level", "-4"),
            ("metal_pan", "-30"),
            ("metal_room", "35"),
            ("chain_type", "Chain"),
            ("chain_snap", "60"),
            ("chain_pan", "35"),
            ("chain_level", "-3"),
            ("tom_low_type", "Analog"),
            ("tom_low_drive", "30"),
            ("hat_closed_type", "Rust"),
            ("hat_closed_level", "-5"),
            ("hat_open_type", "Rust"),
            ("hat_open_level", "-8"),
            ("war_type", "Earth"),
            ("war_drive", "40"),
            ("war_level", "-4"),
            ("drive", "35"),
            ("glue", "50"),
            ("tape", "30"),
            ("room", "35"),
            ("room_decay", "1800"),
            ("room_dark", "40"),
            ("output", "-0.3"),
        ],
        patterns: &[
            p16(
                A,
                &[
                    (KICK, "X...x...X...x..."),
                    (SNARE, "....X.......X..."),
                    (METAL, "..x...x:..x...X."),
                    (CHAIN, "....x.......x.x."),
                    (HAT_C, "x.xxx.xxx.xxx.xx"),
                ],
            ),
            p16(
                B,
                &[
                    (KICK, "X..xx...X..xx.x."),
                    (SNARE, "....X..x....X..."),
                    (CLAP, "....x.......x..x"),
                    (METAL, "x.x...x...x.X.x."),
                    (CHAIN, "..x...x...x...x."),
                    (HAT_C, "xxxxxxxxxxxxxxxx"),
                ],
            ),
            p16(
                C,
                &[
                    (KICK, "X...X...X...X.X."),
                    (SNARE, "....X.......X2X3"),
                    (TOM_LO, "........x.x.x.xx"),
                    (METAL, "X.......X.x.X.X."),
                    (CHAIN, "x.x.x.x.x.x.x.x."),
                ],
            ),
            p16(
                D,
                &[
                    (WAR, "X..............."),
                    (METAL, "....x.......x..."),
                    (CHAIN, "x?..x?..x?..x?.."),
                ],
            ),
            p16(
                E,
                &[
                    (KICK, "X.......X......."),
                    (METAL, "....x.......x..."),
                    (HAT_C, "..x...x...x...x."),
                ],
            ),
            p16(
                F,
                &[
                    (KICK, "XxxxXxxxXxxxXxxx"),
                    (WAR, "X.......X......."),
                    (SNARE, "....X.......X..."),
                    (METAL, "x.x.x.x.x.x.x.x."),
                    (CHAIN, ".x.x.x.x.x.x.x.x"),
                    (HAT_O, "..x...x...x...x."),
                ],
            ),
        ],
    },
    Kit {
        file: "05-machine-liturgy.toml",
        name: "Machine Liturgy",
        category: "Industrial",
        comment: "A mechanical mass: rigid sixteenths, tuned pipes, rusty hats, bones and a bell on the one (100 to 125 BPM).",
        params: &[
            ("kick_type", "Thud"),
            ("kick_drive", "25"),
            ("kick_snap", "60"),
            ("snare_type", "Machine"),
            ("snare_tone", "55"),
            ("metal_type", "Pipe"),
            ("metal_tune", "-2"),
            ("metal_level", "-6"),
            ("metal_pan", "-25"),
            ("metal_room", "40"),
            ("hat_closed_type", "Rust"),
            ("hat_closed_decay", "35"),
            ("hat_closed_level", "-6"),
            ("hat_open_type", "Rust"),
            ("hat_open_level", "-9"),
            ("clap_type", "Crack"),
            ("clap_level", "-3"),
            ("gong_type", "Bell"),
            ("gong_tune", "-5"),
            ("gong_level", "-7"),
            ("gong_room", "50"),
            ("chain_type", "Bones"),
            ("chain_snap", "70"),
            ("chain_pan", "30"),
            ("chain_level", "-5"),
            ("room", "40"),
            ("room_decay", "2200"),
            ("room_dark", "45"),
            ("drive", "20"),
            ("glue", "40"),
            ("tape", "20"),
            ("output", "-0.2"),
        ],
        patterns: &[
            p16(
                A,
                &[
                    (KICK, "x..x..x...x..x.."),
                    (CLAP, "....x.......x..."),
                    (METAL, "x...x.....x...x."),
                    (HAT_C, "xxxxxxxxxxxxxxxx"),
                    (CHAIN, "..x...x...x...x."),
                    (GONG, "X..............."),
                ],
            ),
            p16(
                B,
                &[
                    (KICK, "x..x..x...x..x.x"),
                    (SNARE, "....x.......x..."),
                    (CLAP, "....x.......x..."),
                    (METAL, "x.x.x...x.x.x..."),
                    (HAT_C, "xxx.xxx.xxx.xxx."),
                    (HAT_O, "...x...x...x...x"),
                ],
            ),
            pat(
                C,
                32,
                3,
                &[
                    (KICK, "x.......x.......x.......x...x..."),
                    (HAT_C, "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"),
                    (SNARE, "........x...............x...x.xx"),
                    (METAL, "x...x...x...x...x.x.x.x.x.x.x.x."),
                ],
            ),
            p16(
                D,
                &[
                    (GONG, "X..............."),
                    (METAL, "x.......x......."),
                    (CHAIN, "....x.......x..."),
                ],
            ),
        ],
    },
    Kit {
        file: "06-blood-rite.toml",
        name: "Blood Rite",
        category: "Death Industrial",
        comment: "Fast and brutal death industrial: driven kick blasts, machine snare, sheet metal and chains (140 to 190 BPM).",
        params: &[
            ("kick_type", "Punch"),
            ("kick_drive", "65"),
            ("kick_decay", "30"),
            ("kick_tune", "-3"),
            ("kick_snap", "70"),
            ("kick_room", "0"),
            ("snare_type", "Machine"),
            ("snare_drive", "55"),
            ("snare_tone", "45"),
            ("snare_room", "15"),
            ("war_type", "Earth"),
            ("war_drive", "50"),
            ("war_level", "-3"),
            ("metal_type", "Sheet"),
            ("metal_drive", "35"),
            ("metal_level", "-3"),
            ("metal_room", "30"),
            ("chain_type", "Chain"),
            ("chain_snap", "85"),
            ("chain_drive", "30"),
            ("chain_pan", "30"),
            ("clap_type", "Crack"),
            ("clap_drive", "40"),
            ("clap_pan", "-20"),
            ("hat_closed_type", "Rust"),
            ("hat_closed_drive", "40"),
            ("hat_closed_level", "-6"),
            ("tom_low_type", "Analog"),
            ("tom_low_drive", "45"),
            ("tom_high_type", "Analog"),
            ("tom_high_drive", "45"),
            ("drive", "55"),
            ("glue", "60"),
            ("tape", "40"),
            ("room", "25"),
            ("room_decay", "1200"),
            ("room_dark", "50"),
            ("output", "-1.7"),
        ],
        patterns: &[
            p16(
                A,
                &[
                    (KICK, "XxxxXxxxXxxxXxxx"),
                    (SNARE, "..x...x...x...x."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                    (CHAIN, "....x.......x..."),
                ],
            ),
            p16(
                B,
                &[
                    (KICK, "X.xxX.xxX.xxX.xx"),
                    (SNARE, "....X.......X..."),
                    (CLAP, "....x.......x..."),
                    (METAL, "X.......X......."),
                    (CHAIN, "x.x.x.x.x.x.x.x."),
                ],
            ),
            p16(
                C,
                &[
                    (KICK, "XxxxXxxxXxxxXxxx"),
                    (SNARE, "x3x3x3x3X3X3X3X3"),
                    (TOM_HI, "x.x.x.x........."),
                    (TOM_LO, "........x.x.x.x."),
                ],
            ),
            p16(
                D,
                &[
                    (WAR, "X.......X......."),
                    (METAL, "X..............."),
                    (CHAIN, "x;x;x;x;x;x;x;x;"),
                ],
            ),
            p16(
                E,
                &[
                    (KICK, "X..X..X..X..X.X."),
                    (SNARE, "....X.......X..."),
                    (METAL, "..x...x...x...x."),
                ],
            ),
        ],
    },
    Kit {
        file: "07-gothic-1983.toml",
        name: "Gothic 1983",
        category: "Gothic",
        comment: "A cold drum machine: punchy kick, gated snare, crisp hats, straight 4/4 with eighths (120 to 150 BPM).",
        params: &[
            ("kick_type", "Punch"),
            ("kick_tune", "2"),
            ("kick_decay", "38"),
            ("kick_snap", "40"),
            ("kick_room", "8"),
            ("snare_type", "Gated"),
            ("snare_decay", "55"),
            ("snare_snap", "60"),
            ("snare_room", "35"),
            ("snare_level", "-1"),
            ("clap_type", "Clap"),
            ("clap_level", "-6"),
            ("clap_room", "30"),
            ("hat_closed_type", "Machine"),
            ("hat_closed_decay", "40"),
            ("hat_closed_level", "-4"),
            ("hat_closed_pan", "15"),
            ("hat_open_type", "Machine"),
            ("hat_open_level", "-6"),
            ("hat_open_pan", "15"),
            ("tom_low_type", "Analog"),
            ("tom_low_pan", "25"),
            ("tom_high_type", "Analog"),
            ("tom_high_pan", "-25"),
            ("room", "40"),
            ("room_decay", "1600"),
            ("room_dark", "30"),
            ("tape", "15"),
            ("glue", "30"),
            ("output", "-2.4"),
        ],
        patterns: &[
            p16(
                A,
                &[
                    (KICK, "x...x...x...x..."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                ],
            ),
            p16(
                B,
                &[
                    (KICK, "x...x...x...x.x."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x.x.x.x.x.x.x..."),
                    (HAT_O, "..............x."),
                ],
            ),
            p16(
                C,
                &[
                    (KICK, "x...x...x...x..."),
                    (SNARE, "....X.......X..."),
                    (CLAP, "....x.......x..."),
                    (HAT_C, "xxxxxxxxxxxxxxxx"),
                ],
            ),
            p16(
                D,
                &[
                    (KICK, "x...x...x...x..."),
                    (SNARE, "....X.......X.x."),
                    (TOM_HI, "........x.x....."),
                    (TOM_LO, "............x.xx"),
                    (HAT_C, "x.x.x.x........."),
                ],
            ),
            p16(
                E,
                &[
                    (KICK, "x...x...x...x..."),
                    (HAT_C, "..x...x...x...x."),
                ],
            ),
            p16(
                F,
                &[
                    (KICK, "x...x...x...x..."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                    (HAT_O, "..x...x...x...x."),
                ],
            ),
        ],
    },
    Kit {
        file: "08-wasteland-march.toml",
        name: "Wasteland March",
        category: "Martial",
        comment: "A martial march over ruins: timpani, field snare with flams and rolls, dragging chains (80 to 110 BPM).",
        params: &[
            ("war_type", "Timpani"),
            ("war_tune", "-3"),
            ("war_room", "40"),
            ("snare_type", "Natural"),
            ("snare_snap", "75"),
            ("snare_tune", "-2"),
            ("snare_room", "40"),
            ("kick_type", "Boom"),
            ("kick_decay", "45"),
            ("kick_level", "-3"),
            ("tom_low_type", "Skin"),
            ("tom_low_tune", "-4"),
            ("chain_type", "Chain"),
            ("chain_snap", "35"),
            ("chain_decay", "70"),
            ("chain_level", "-6"),
            ("chain_pan", "-35"),
            ("metal_type", "Anvil"),
            ("metal_tune", "-9"),
            ("metal_level", "-10"),
            ("metal_room", "50"),
            ("metal_pan", "35"),
            ("gong_type", "Gong"),
            ("gong_level", "-6"),
            ("room", "50"),
            ("room_decay", "3000"),
            ("room_dark", "55"),
            ("tape", "30"),
            ("glue", "35"),
            ("humanize", "20"),
            ("output", "-4.5"),
        ],
        patterns: &[
            p16(
                A,
                &[
                    (WAR, "X.......X......."),
                    (KICK, "X...x...X...x..."),
                    (SNARE, "Xf..x.xxXf..x.x2"),
                    (CHAIN, "........x:......"),
                ],
            ),
            p16(
                B,
                &[
                    (WAR, "X.......X...x.x."),
                    (KICK, "X...x...X...x..."),
                    (SNARE, "Xf.xx.xxXf.xx.xx"),
                    (TOM_LO, "............x.x."),
                    (METAL, "X..............."),
                ],
            ),
            p16(
                C,
                &[
                    (SNARE, "x2x2x2x2x3x3X3X3"),
                    (WAR, "X.......X...X.X."),
                    (TOM_LO, "x...x...x.x.x.x."),
                ],
            ),
            pat(
                D,
                32,
                0,
                &[
                    (WAR, "X...............X..............."),
                    (SNARE, "Xf..............Xf.............."),
                    (CHAIN, "....x:......x:......x:......x:.."),
                    (GONG, "X..............................."),
                ],
            ),
        ],
    },
    Kit {
        file: "09-catacomb.toml",
        name: "Catacomb",
        category: "Dark Ambient",
        comment: "Distant, dark and reverberant: earth drum, singing bowl, far snares and chains in a stone vault (60 to 80 BPM).",
        params: &[
            ("kick_type", "Boom"),
            ("kick_tone", "35"),
            ("kick_decay", "65"),
            ("kick_room", "40"),
            ("war_type", "Earth"),
            ("war_snap", "70"),
            ("war_room", "60"),
            ("snare_type", "Natural"),
            ("snare_tone", "28"),
            ("snare_room", "80"),
            ("snare_level", "-6"),
            ("frame_type", "Bendir"),
            ("frame_room", "60"),
            ("frame_pan", "-30"),
            ("gong_type", "Bowl"),
            ("gong_snap", "60"),
            ("gong_room", "60"),
            ("gong_level", "-6"),
            ("metal_type", "Pipe"),
            ("metal_tune", "-7"),
            ("metal_room", "80"),
            ("metal_level", "-8"),
            ("metal_pan", "40"),
            ("chain_type", "Chain"),
            ("chain_room", "80"),
            ("chain_level", "-8"),
            ("chain_pan", "-45"),
            ("tom_low_type", "Skin"),
            ("tom_low_room", "70"),
            ("tom_low_tone", "35"),
            ("room", "75"),
            ("room_decay", "7000"),
            ("room_dark", "75"),
            ("tape", "25"),
            ("glue", "15"),
            ("humanize", "35"),
            ("output", "-1.8"),
        ],
        patterns: &[
            pat(
                A,
                32,
                0,
                &[
                    (WAR, "X...............x.......x?......"),
                    (KICK, "........x...............x?......"),
                    (SNARE, "............x?..............x;.."),
                    (FRAME, "......x?..........x?.......x;..."),
                    (METAL, "....................x;.........."),
                    (CHAIN, "..........x;..............x;...."),
                    (GONG, "X..............................."),
                ],
            ),
            pat(
                B,
                32,
                0,
                &[
                    (WAR, "X.......x.......X.......x...x..."),
                    (TOM_LO, "....x?..........x?.........x;..."),
                    (FRAME, "..x?..x?..x?..x?..x?..x?..x?..x?"),
                    (SNARE, "............x...............x..."),
                    (CHAIN, "......x;.......x;.......x;......"),
                ],
            ),
            pat(
                C,
                32,
                0,
                &[
                    (GONG, "X..............................."),
                    (METAL, "........x;..............x;......"),
                ],
            ),
            p16(
                D,
                &[
                    (WAR, "X.......X...X.X."),
                    (TOM_LO, "....x.x.....x.xx"),
                    (FRAME, "x.x.x.x.x.x.xxxx"),
                ],
            ),
        ],
    },
    Kit {
        file: "10-noir.toml",
        name: "Noir",
        category: "Noir",
        comment: "Smoky jazz noir: soft wire snare, felt kick, a ride-like hat and a brush swirl, swung (70 to 110 BPM).",
        params: &[
            ("kick_type", "Thud"),
            ("kick_tone", "30"),
            ("kick_level", "-1"),
            ("kick_snap", "25"),
            ("snare_type", "Natural"),
            ("snare_snap", "85"),
            ("snare_decay", "62"),
            ("snare_tone", "38"),
            ("snare_level", "-2"),
            ("snare_room", "35"),
            ("hat_open_type", "Metal"),
            ("hat_open_tone", "36"),
            ("hat_open_decay", "45"),
            ("hat_open_snap", "75"),
            ("hat_open_level", "-4"),
            ("hat_open_pan", "30"),
            ("hat_closed_type", "Metal"),
            ("hat_closed_tone", "35"),
            ("hat_closed_level", "-6"),
            ("hat_closed_pan", "30"),
            ("chain_type", "Shaker"),
            ("chain_snap", "20"),
            ("chain_decay", "70"),
            ("chain_tone", "30"),
            ("chain_level", "-6"),
            ("chain_pan", "-20"),
            ("tom_low_type", "Skin"),
            ("tom_low_tone", "38"),
            ("tom_low_level", "-2"),
            ("metal_type", "Pipe"),
            ("metal_tune", "5"),
            ("metal_level", "-12"),
            ("metal_pan", "35"),
            ("swing", "62"),
            ("velocity", "85"),
            ("room", "45"),
            ("room_decay", "1800"),
            ("room_dark", "55"),
            ("tape", "35"),
            ("glue", "20"),
            ("humanize", "30"),
            ("output", "5.3"),
        ],
        patterns: &[
            p16(
                A,
                &[
                    (HAT_O, "x...x.x.x...x.x."),
                    (HAT_C, "....x.......x..."),
                    (KICK, "x.........x?...."),
                    (SNARE, "..x;.x..x;x?.x.."),
                    (CHAIN, "....x.......x..."),
                ],
            ),
            p16(
                B,
                &[
                    (HAT_O, "x...x.x.x...x.x."),
                    (HAT_C, "....x.......x..."),
                    (KICK, "x.......x.....x?"),
                    (SNARE, "....x..x;...x.x;"),
                    (CHAIN, "x;..x...x;..x..."),
                    (METAL, "x..............."),
                ],
            ),
            p16(
                C,
                &[
                    (HAT_O, "x...x...x...x..."),
                    (SNARE, "..x.x.xxx.x.xxxx"),
                    (TOM_LO, "........x...x.x."),
                    (KICK, "x...........x..."),
                ],
            ),
            p16(
                D,
                &[
                    (CHAIN, "x...x...x...x..."),
                    (HAT_O, "x.......x......."),
                    (KICK, "x..............."),
                ],
            ),
        ],
    },
    Kit {
        file: "11-ashes.toml",
        name: "Ashes",
        category: "Doom",
        comment: "Half-time doom: a long boom, snare on three, open hats on the beat, a swelling gong (60 to 80 BPM).",
        params: &[
            ("kick_type", "Boom"),
            ("kick_decay", "78"),
            ("kick_tune", "-3"),
            ("kick_snap", "40"),
            ("kick_room", "20"),
            ("snare_type", "Gated"),
            ("snare_decay", "70"),
            ("snare_tune", "-3"),
            ("snare_room", "55"),
            ("war_type", "Earth"),
            ("war_level", "-4"),
            ("war_room", "40"),
            ("gong_type", "Gong"),
            ("gong_snap", "70"),
            ("gong_level", "-4"),
            ("gong_room", "50"),
            ("hat_open_type", "Metal"),
            ("hat_open_decay", "60"),
            ("hat_open_tone", "40"),
            ("hat_open_level", "-8"),
            ("hat_closed_type", "Metal"),
            ("hat_closed_tone", "40"),
            ("hat_closed_level", "-8"),
            ("tom_low_type", "Analog"),
            ("tom_low_tune", "-5"),
            ("tom_high_type", "Analog"),
            ("tom_high_tune", "-4"),
            ("room", "60"),
            ("room_decay", "5000"),
            ("room_dark", "65"),
            ("tape", "35"),
            ("glue", "35"),
            ("output", "-1.6"),
        ],
        patterns: &[
            p16(
                A,
                &[
                    (KICK, "X.........x....."),
                    (SNARE, "........X......."),
                    (HAT_O, "x...x...x...x..."),
                ],
            ),
            p16(
                B,
                &[
                    (KICK, "X.........x.x..."),
                    (SNARE, "........X......."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                    (WAR, "X..............."),
                ],
            ),
            p16(
                C,
                &[
                    (KICK, "X..............."),
                    (SNARE, "........X......x"),
                    (TOM_HI, "..........x.x..."),
                    (TOM_LO, "..............xx"),
                ],
            ),
            pat(
                D,
                32,
                0,
                &[
                    (GONG, "X..............................."),
                    (WAR, "X...............X..............."),
                    (HAT_O, "x.......x.......x.......x......."),
                ],
            ),
        ],
    },
    Kit {
        file: "12-funeral-doom.toml",
        name: "Funeral Doom",
        category: "Doom",
        comment: "Funeral doom at a crawl: timpani and boom kick, a distant snare, a bell tolling every two bars (40 to 60 BPM).",
        params: &[
            ("kick_type", "Boom"),
            ("kick_decay", "85"),
            ("kick_tune", "-5"),
            ("kick_room", "30"),
            ("war_type", "Timpani"),
            ("war_tune", "-7"),
            ("war_decay", "70"),
            ("war_room", "50"),
            ("snare_type", "Natural"),
            ("snare_decay", "75"),
            ("snare_tone", "35"),
            ("snare_room", "70"),
            ("snare_tune", "-4"),
            ("gong_type", "Bell"),
            ("gong_tune", "-8"),
            ("gong_decay", "70"),
            ("gong_level", "-6"),
            ("gong_room", "60"),
            ("hat_open_type", "Metal"),
            ("hat_open_tone", "30"),
            ("hat_open_decay", "70"),
            ("hat_open_level", "-12"),
            ("metal_type", "Pipe"),
            ("metal_tune", "-12"),
            ("metal_level", "-12"),
            ("metal_room", "70"),
            ("room", "70"),
            ("room_decay", "8000"),
            ("room_dark", "70"),
            ("tape", "30"),
            ("glue", "20"),
            ("humanize", "20"),
            ("output", "-4.6"),
        ],
        patterns: &[
            pat(
                A,
                32,
                1,
                &[
                    (KICK, "X.......x.......X.......x......."),
                    (WAR, "X...............X..............."),
                    (SNARE, "....X.......X.......X.......X..."),
                    (HAT_O, "x...x...x...x...x...x...x...x..."),
                    (GONG, "X..............................."),
                ],
            ),
            pat(
                B,
                16,
                1,
                &[
                    (KICK, "X.......X...x..."),
                    (SNARE, "....X.......X..."),
                    (METAL, "..x;......x;...."),
                    (HAT_O, "x.x.x.x.x.x.x.x."),
                ],
            ),
            pat(
                C,
                16,
                0,
                &[
                    (KICK, "X..............."),
                    (WAR, "X.......X.x.X.xx"),
                    (SNARE, "............x.xx"),
                ],
            ),
            pat(
                D,
                32,
                1,
                &[
                    (GONG, "X..............................."),
                    (WAR, "X..............................."),
                ],
            ),
        ],
    },
];

const _: () = {
    let _ = (G, H, PATTERN_COUNT);
};

/// The pattern data of a kit as hex words.
pub fn data_hex(kit: &Kit) -> String {
    let shared = niruaudio::plugin::new_shared::<crate::NiruBeat>();
    for p in kit.patterns {
        seq::set_header(&shared, p.slot, p.len, p.res);
        for (v, text) in p.lanes {
            let (lane, steps) = seq::parse_lane(text);
            assert_eq!(steps, p.len, "{} {} {}", kit.name, p.slot, VOICE_NAMES[*v]);
            lane.write(&shared, p.slot, *v);
        }
    }
    shared.data_hex()
}

/// The preset file of a kit.
pub fn render(kit: &Kit) -> String {
    let mut out = format!(
        "# {}\nname = \"{}\"\ncategory = \"{}\"\ndata = \"{}\"\n\n[params]\n",
        kit.comment,
        kit.name,
        kit.category,
        data_hex(kit)
    );
    for (k, v) in kit.params {
        let quoted = v.parse::<f32>().is_err();
        if quoted {
            out.push_str(&format!("{k} = \"{v}\"\n"));
        } else {
            out.push_str(&format!("{k} = {v}\n"));
        }
    }
    out
}

#[test]
#[ignore]
fn write_kit_presets() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("presets");
    for kit in KITS {
        std::fs::write(dir.join(kit.file), render(kit)).unwrap();
    }
}

#[test]
fn presets_are_the_kits() {
    assert_eq!(KITS.len(), crate::FACTORY.len());
    for (kit, text) in KITS.iter().zip(crate::FACTORY) {
        assert_eq!(
            &render(kit),
            text,
            "{} is out of date: run write_kit_presets",
            kit.file
        );
    }
}
