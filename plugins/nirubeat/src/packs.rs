//! The genre packs of the PATTERNS view: eight grooves each, written as
//! step text (`seq::parse_lane`: `x` a hit, `X` an accent, `.` a rest;
//! after a hit `?` 50 %, `:` 75 %, `;` 25 %, `f` a flam, `2` / `3` a
//! ratchet, each standing for a rest). They hold only steps: loading one
//! never changes a sound, so they suit any kit.
use crate::params::*;

pub struct Pattern {
    pub slot: usize,
    pub len: usize,
    /// 0 = 1/16, 1 = 1/8, 2 = 1/16T, 3 = 1/32.
    pub res: usize,
    pub lanes: &'static [(usize, &'static str)],
}

pub struct Pack {
    pub name: &'static str,
    /// The tempo (and meter) the grooves are made for.
    pub info: &'static str,
    pub swing: f32,
    pub humanize: f32,
    pub patterns: &'static [Pattern],
}

const fn p(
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

pub static PACKS: &[Pack] = &[
    Pack {
        name: "Doom Half-Time",
        info: "60 to 80 BPM",
        swing: 0.0,
        humanize: 20.0,
        patterns: &[
            // The crawl: the snare on three, a crash on one.
            p(
                A,
                16,
                0,
                &[
                    (KICK, "X.........x....."),
                    (SNARE, "........X......."),
                    (HAT_C, "x...x...x...x..."),
                    (GONG, "X..............."),
                ],
            ),
            // A pickup into the snare, the ride on quarters.
            p(
                B,
                16,
                0,
                &[
                    (KICK, "X.....x...x.x..."),
                    (SNARE, "........X......."),
                    (HAT_O, "x...x...x...x..."),
                    (TOM_LO, "..............x."),
                ],
            ),
            // Double kicks dragging behind the beat, a ghost before one.
            p(
                C,
                16,
                0,
                &[
                    (KICK, "X.x.......xx...."),
                    (SNARE, "........X.....x;"),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                ],
            ),
            // Two bars: the second bar falls down the toms.
            p(
                D,
                32,
                0,
                &[
                    (KICK, "X.........x.....X..........x...."),
                    (SNARE, "........X...............Xf..X.X."),
                    (HAT_O, "x...x...x...x...x...x...x......."),
                    (TOM_HI, "...........................x...."),
                    (TOM_LO, ".............................x.x"),
                    (GONG, "X..............................."),
                ],
            ),
            // The riff: kicks under the guitar, crashes on the accents.
            p(
                E,
                16,
                0,
                &[
                    (KICK, "X..X..X.....X..."),
                    (SNARE, "........X......."),
                    (GONG, "X..X..X........."),
                    (HAT_C, "........x...x..."),
                ],
            ),
            // A shuffle in triplets: one beat is three steps.
            p(
                F,
                24,
                2,
                &[
                    (KICK, "X.....x.....X.....x....x"),
                    (SNARE, "............X..........."),
                    (HAT_O, "x..x..x..x..x..x..x..x.."),
                ],
            ),
            // The breakdown: toms and kick together, a flam on the snare.
            p(
                G,
                16,
                0,
                &[
                    (KICK, "X..x..X..x..X..."),
                    (TOM_LO, "X..x..X..x..X..."),
                    (SNARE, "............Xf.X"),
                    (GONG, "X..............."),
                ],
            ),
            // The fill: snare and toms in sixteenths, a ratchet at the end.
            p(
                H,
                16,
                0,
                &[
                    (SNARE, "X.x.X.x.......x3"),
                    (TOM_HI, "........X.x....."),
                    (TOM_LO, "............X.x."),
                    (KICK, "X...X...X...X..."),
                ],
            ),
        ],
    },
    Pack {
        name: "Funeral Doom",
        info: "40 to 60 BPM, eighths",
        swing: 0.0,
        humanize: 25.0,
        patterns: &[
            // Two bars in eighths: the snare on three, a ride on quarters.
            p(
                A,
                16,
                1,
                &[
                    (KICK, "X.......x......."),
                    (SNARE, "....X.......X..."),
                    (HAT_O, "x.x.x.x.x.x.x.x."),
                    (GONG, "X..............."),
                ],
            ),
            // The toll: a war drum and the gong under a slow snare.
            p(
                B,
                16,
                1,
                &[
                    (WAR, "X.......X......."),
                    (KICK, "X..............."),
                    (SNARE, "........X......."),
                    (GONG, "X..............."),
                ],
            ),
            // A dirge in 3/4.
            p(
                C,
                12,
                1,
                &[
                    (KICK, "X.....X....."),
                    (SNARE, "....X.....X."),
                    (TOM_LO, "..x.....x..."),
                    (HAT_O, "x.x.x.x.x.x."),
                ],
            ),
            // The procession: a dragging kick, toms that may answer.
            p(
                D,
                16,
                1,
                &[
                    (KICK, "X..x....X..x...."),
                    (SNARE, "....X.......X..."),
                    (TOM_LO, "......x:......x."),
                    (GONG, "X.......x;......"),
                ],
            ),
            // Toms and the gong, chains far off.
            p(
                E,
                16,
                1,
                &[
                    (TOM_LO, "X.......x......."),
                    (TOM_HI, "....x.......x..."),
                    (GONG, "X..............."),
                    (CHAIN, "..x;......x;...."),
                ],
            ),
            // Double-time kicks under the dirge (sixteenths).
            p(
                F,
                16,
                0,
                &[
                    (KICK, "X.x.x.x.X.x.x.x."),
                    (SNARE, "........X......."),
                    (HAT_O, "x.......x......."),
                    (GONG, "X..............."),
                ],
            ),
            // Four bars: a war drum tolling, the snare every second bar.
            p(
                G,
                32,
                1,
                &[
                    (KICK, "X...............X..............."),
                    (SNARE, "........X...............X......."),
                    (WAR, "X.......x.......X.......x.....x."),
                    (HAT_O, "x...x...x...x...x...x...x...x..."),
                    (GONG, "X..............................."),
                ],
            ),
            // The last fill, down the toms into the gong.
            p(
                H,
                16,
                0,
                &[
                    (TOM_HI, "X.x.X.x........."),
                    (TOM_LO, "........X.x.X.x."),
                    (SNARE, "X.............Xf"),
                    (KICK, "X.......X......."),
                    (GONG, "...............X"),
                ],
            ),
        ],
    },
    Pack {
        name: "EBM",
        info: "115 to 130 BPM",
        swing: 0.0,
        humanize: 0.0,
        patterns: &[
            // Four on the floor, the clap on the snare, hats between.
            p(
                A,
                16,
                0,
                &[
                    (KICK, "X...X...X...X..."),
                    (SNARE, "....X.......X..."),
                    (CLAP, "....x.......x..."),
                    (HAT_C, "..x...x...x...x."),
                ],
            ),
            // The body beat: a pushed kick, accented hats.
            p(
                B,
                16,
                0,
                &[
                    (KICK, "X..xX...X..xX..."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x.X.x.X.x.X.x.X."),
                ],
            ),
            // The gallop.
            p(
                C,
                16,
                0,
                &[
                    (KICK, "X.xxX.xxX.xxX.xx"),
                    (SNARE, "....X.......X..."),
                    (HAT_O, "..x...x...x...x."),
                ],
            ),
            // Metal on the offbeats, a chain rattle.
            p(
                D,
                16,
                0,
                &[
                    (KICK, "X...X...X...X..."),
                    (SNARE, "....X.......X..."),
                    (METAL, "..x...x...x..x.x"),
                    (CHAIN, "............x2.."),
                ],
            ),
            // Broken: the kick against the hats.
            p(
                E,
                16,
                0,
                &[
                    (KICK, "X..x..X...X..x.."),
                    (SNARE, "....X..x....X..."),
                    (CLAP, "....X.......X..."),
                    (HAT_C, "xxXxxxXxxxXxxxXx"),
                ],
            ),
            // Two bars that build into a snare roll.
            p(
                F,
                32,
                0,
                &[
                    (KICK, "X...X...X...X...X...X...X...X..."),
                    (SNARE, "....X.......X.......X...X.X.XxXX"),
                    (HAT_C, "..x...x...x...x...x...x...x...x."),
                ],
            ),
            // Half-time: the snare on three.
            p(
                G,
                16,
                0,
                &[
                    (KICK, "X.....x.X......."),
                    (SNARE, "........X......."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                    (METAL, "...x.......x...."),
                ],
            ),
            // A machine roll in thirty-seconds.
            p(
                H,
                32,
                3,
                &[
                    (KICK, "X.......X.......X.......X......."),
                    (SNARE, "x.x.x.x.x.x.x.x.xxxxxxxxXXXXXXXX"),
                    (TOM_LO, "........................x...x..."),
                ],
            ),
        ],
    },
    Pack {
        name: "Martial Industrial",
        info: "70 to 100 BPM",
        swing: 0.0,
        humanize: 15.0,
        patterns: &[
            // The march: war drum on the beat, a field snare.
            p(
                A,
                16,
                0,
                &[
                    (WAR, "X.......X......."),
                    (SNARE, "X..xX.x.X..xX.xx"),
                    (KICK, "X.......X......."),
                    (GONG, "X..............."),
                ],
            ),
            // Drum corps: triplet rolls and a flam.
            p(
                B,
                16,
                0,
                &[
                    (SNARE, "X3X3X.x.X3X3Xf.."),
                    (WAR, "X.......X......."),
                    (TOM_LO, "....x.......x..."),
                ],
            ),
            // The call: war drums and an anvil.
            p(
                C,
                16,
                0,
                &[
                    (WAR, "X..X..X.X..X..X."),
                    (METAL, "X..............."),
                    (SNARE, "....x.......x2.."),
                ],
            ),
            // A slow funeral march in eighths.
            p(
                D,
                16,
                1,
                &[
                    (WAR, "X.......X......."),
                    (SNARE, "X3..x.x.X3..x.x."),
                    (KICK, "X...X...X...X..."),
                    (GONG, "X..............."),
                ],
            ),
            // Two bars: war drums, dragging chains, the anvil.
            p(
                E,
                32,
                0,
                &[
                    (WAR, "X...X...X...X.x.X...X...X..xX.x."),
                    (CHAIN, "..x...x?..x...x...x...x?..x...x."),
                    (METAL, "X...............X..............."),
                ],
            ),
            // The triplet march (one beat is three steps).
            p(
                F,
                24,
                2,
                &[
                    (SNARE, "X..x.xX..x.xX..x.xX.xXxX"),
                    (WAR, "X.....X.....X.....X....."),
                    (KICK, "X.....X.....X.....X....."),
                ],
            ),
            // Flams on every beat.
            p(
                G,
                16,
                0,
                &[
                    (SNARE, "Xf..Xf..Xf.xXf.x"),
                    (WAR, "X.......X...X..."),
                    (GONG, "........X......."),
                ],
            ),
            // The ending: everything rolls into the gong.
            p(
                H,
                16,
                0,
                &[
                    (WAR, "X.X.X.X.XXXXXXXX"),
                    (SNARE, "x3x3x3x3X3X3X3X."),
                    (KICK, "X...X...X...X..."),
                    (GONG, "...............X"),
                ],
            ),
        ],
    },
    Pack {
        name: "Goth 4/4",
        info: "120 to 150 BPM",
        swing: 0.0,
        humanize: 10.0,
        patterns: &[
            // Driving: eighth hats, the snare on two and four.
            p(
                A,
                16,
                0,
                &[
                    (KICK, "X...x...X...x..."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                ],
            ),
            // The machine verse: accented sixteenths.
            p(
                B,
                16,
                0,
                &[
                    (KICK, "X.....x.X......."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "XxXxXxXxXxXxXxXx"),
                ],
            ),
            // Tribal floor toms under the hats.
            p(
                C,
                16,
                0,
                &[
                    (TOM_LO, "X..x..x.X..x..x."),
                    (TOM_HI, "....x.......x..."),
                    (KICK, "X.......X......."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                ],
            ),
            // Open hats on the offbeats.
            p(
                D,
                16,
                0,
                &[
                    (KICK, "X...X...X...X..."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x...x...x...x..."),
                    (HAT_O, "..x...x...x...x."),
                ],
            ),
            // The gallop.
            p(
                E,
                16,
                0,
                &[
                    (KICK, "X..xX...X..xX..."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x.xxx.xxx.xxx.xx"),
                ],
            ),
            // Two bars: a verse that ends in a tom fill.
            p(
                F,
                32,
                0,
                &[
                    (KICK, "X...x...X...x...X...x...X......."),
                    (SNARE, "....X.......X.......X.......X.X."),
                    (HAT_C, "x.x.x.x.x.x.x.x.x.x.x.x.x......."),
                    (TOM_HI, "........................X.x....."),
                    (TOM_LO, "............................X.Xx"),
                ],
            ),
            // The ballad: half-time.
            p(
                G,
                16,
                0,
                &[
                    (KICK, "X.........x....."),
                    (SNARE, "........X......."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                    (HAT_O, "..............x."),
                ],
            ),
            // A tom fill with a flam.
            p(
                H,
                16,
                0,
                &[
                    (TOM_HI, "X.x.X.x........."),
                    (TOM_LO, "........X.x.X.x."),
                    (SNARE, "............Xf.."),
                    (KICK, "X..............."),
                ],
            ),
        ],
    },
    Pack {
        name: "80s Drum Machine",
        info: "100 to 130 BPM",
        swing: 8.0,
        humanize: 0.0,
        patterns: &[
            // The classic: accented hats, clap with the snare.
            p(
                A,
                16,
                0,
                &[
                    (KICK, "X......xX......."),
                    (SNARE, "....X.......X..."),
                    (CLAP, "....x.......x..."),
                    (HAT_C, "XxxxXxxxXxxxXxxx"),
                ],
            ),
            // A syncopated kick, the open hat at the end.
            p(
                B,
                16,
                0,
                &[
                    (KICK, "X..x..x...X....."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x.x.x.x.x.x.x..."),
                    (HAT_O, "..............x."),
                ],
            ),
            // Synth pop: four on the floor and open hats.
            p(
                C,
                16,
                0,
                &[
                    (KICK, "X...X...X...X..."),
                    (CLAP, "....X.......X..."),
                    (HAT_O, "..x...x...x...x."),
                    (HAT_C, "x...x...x...x..."),
                ],
            ),
            // A ballad with a gated tom.
            p(
                D,
                16,
                0,
                &[
                    (KICK, "X.......X.x....."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "x.x.x.x.x.x.x.x."),
                    (TOM_LO, "..............x."),
                ],
            ),
            // The fill.
            p(
                E,
                16,
                0,
                &[
                    (TOM_HI, "X.x.x.x........."),
                    (TOM_LO, "........X.x.x.x."),
                    (SNARE, "............x.x3"),
                    (KICK, "X..............."),
                ],
            ),
            // A sixteenth shuffle.
            p(
                F,
                16,
                0,
                &[
                    (KICK, "X.....x...x....."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "xXxXxXxXxXxXxXxX"),
                ],
            ),
            // Two bars with a crash on one.
            p(
                G,
                32,
                0,
                &[
                    (KICK, "X......xX.......X......xX..x...."),
                    (SNARE, "....X.......X.......X.......X..."),
                    (HAT_C, ".x.x.x.x.x.x.x.x.x.x.x.x.x.x.x.x"),
                    (HAT_O, "X..............................."),
                ],
            ),
            // Hand claps on their own.
            p(
                H,
                16,
                0,
                &[
                    (KICK, "X..x..X...X..x.."),
                    (CLAP, "....X..x....X..."),
                    (HAT_C, "..x...x...x...x."),
                ],
            ),
        ],
    },
    Pack {
        name: "Ritual and Tribal",
        info: "80 to 110 BPM",
        swing: 0.0,
        humanize: 30.0,
        patterns: &[
            // 6/8 in twelve steps: frame drum and war drum, a shaker.
            p(
                A,
                12,
                0,
                &[
                    (FRAME, "X..x..X..x.."),
                    (WAR, "X.....X....."),
                    (TOM_HI, ".x...x.x...x"),
                    (CHAIN, "..x..x..x..x"),
                ],
            ),
            // Three against four on the toms.
            p(
                B,
                16,
                0,
                &[
                    (TOM_LO, "X..x..x..x..x..x"),
                    (TOM_HI, "x...x...x...x..."),
                    (WAR, "X.......X......."),
                    (FRAME, "..x...x...x...x."),
                ],
            ),
            // Two bars of procession, a gong at the start.
            p(
                C,
                32,
                0,
                &[
                    (WAR, "X.......X.......X.......X...X.x."),
                    (FRAME, "x.xxx.xxx.xxx.xxx.xxx.xxx.xxx.xx"),
                    (CHAIN, "..x?..x?..x?..x?..x?..x?..x?..x?"),
                    (GONG, "X..............................."),
                ],
            ),
            // The frenzy.
            p(
                D,
                16,
                0,
                &[
                    (FRAME, "XxxxXxxxXxxxXx3."),
                    (TOM_LO, "x..x..x..x..x.x."),
                    (WAR, "X...X...X...X..."),
                ],
            ),
            // Call and answer between the toms.
            p(
                E,
                16,
                0,
                &[
                    (TOM_HI, "X.x.....X.x....."),
                    (TOM_LO, "....X.x.....X.x."),
                    (WAR, "X.......X......."),
                    (CLAP, "......x:......x."),
                ],
            ),
            // A triplet roll on the frame drum.
            p(
                F,
                24,
                2,
                &[
                    (FRAME, "X.xX.xX.xX.xX.xX.xX.xX.x"),
                    (WAR, "X.....X.....X.....X....."),
                    (CHAIN, "..x..x..x..x..x..x..x..x"),
                ],
            ),
            // Five against four.
            p(
                G,
                20,
                0,
                &[
                    (WAR, "X...X...X...X...X..."),
                    (FRAME, "X....X....X....X...."),
                    (TOM_HI, "..x...x...x...x...x."),
                ],
            ),
            // The climax.
            p(
                H,
                16,
                0,
                &[
                    (WAR, "X.X.X.XxX.X.X.Xx"),
                    (TOM_LO, "x.xxx.xxx.xxx.xx"),
                    (TOM_HI, ".x...x...x...x2."),
                    (GONG, "X..............."),
                ],
            ),
        ],
    },
    Pack {
        name: "Death Industrial",
        info: "60 to 90 BPM",
        swing: 0.0,
        humanize: 25.0,
        patterns: &[
            // A heavy pulse, metal and chains that may come.
            p(
                A,
                16,
                0,
                &[
                    (KICK, "X.......X..x...."),
                    (SNARE, "........X......."),
                    (METAL, "....X.........x;"),
                    (CHAIN, "..x?......x?...."),
                ],
            ),
            // Machinery.
            p(
                B,
                16,
                0,
                &[
                    (KICK, "X..x..X..x..X..."),
                    (METAL, "..X...x...X...x."),
                    (CLAP, "....x.......x..."),
                ],
            ),
            // Two bars, sparse, every pass a little different.
            p(
                C,
                32,
                0,
                &[
                    (KICK, "X...........x:..X.......x......."),
                    (METAL, "........X...............X..x;..."),
                    (CHAIN, "....x?......x?......x?......x?.."),
                    (GONG, "X..............................."),
                ],
            ),
            // Pounding.
            p(
                D,
                16,
                0,
                &[
                    (KICK, "X.X.X.X.X.X.X.X."),
                    (SNARE, "....X.......X..."),
                    (METAL, "X.......X......."),
                    (HAT_C, "..x;..x;..x;..x;"),
                ],
            ),
            // Hammering that quickens into ratchets.
            p(
                E,
                16,
                0,
                &[
                    (METAL, "X...X...X...X3X3"),
                    (KICK, "X.......X......."),
                    (CHAIN, "........x......."),
                ],
            ),
            // A grind in thirty-seconds.
            p(
                F,
                32,
                3,
                &[
                    (KICK, "X...X...X...X...X...X...X...X..."),
                    (METAL, "x.x;x.x;x.x;x.x;x.x;x.x;x.x;x.x;"),
                    (CLAP, "........X...............X......."),
                ],
            ),
            // A slow slam with the gong.
            p(
                G,
                16,
                0,
                &[
                    (KICK, "X..............."),
                    (CLAP, "........X......."),
                    (GONG, "X..............."),
                    (METAL, "....x;......x;.."),
                    (CHAIN, "..x?..x?..x?..x?"),
                ],
            ),
            // The blast.
            p(
                H,
                16,
                0,
                &[
                    (KICK, "XxXxXxXxXxXxXxXx"),
                    (SNARE, "x.x.x.x.x.x.x.x."),
                    (METAL, "X.......X......."),
                ],
            ),
        ],
    },
    Pack {
        name: "Odd Meters",
        info: "5/4 to 15/16, 90 to 140 BPM",
        swing: 0.0,
        humanize: 10.0,
        patterns: &[
            // 5/4 as 3 + 2.
            p(
                A,
                20,
                0,
                &[
                    (KICK, "X.......x...X...x..."),
                    (SNARE, "....X.......X......."),
                    (HAT_C, "x.x.x.x.x.x.x.x.x.x."),
                ],
            ),
            // 7/8 as 2 + 2 + 3.
            p(
                B,
                14,
                0,
                &[
                    (KICK, "X...X...X....."),
                    (SNARE, "....X.......x."),
                    (HAT_C, "x.x.x.x.x.x.x."),
                ],
            ),
            // 9/8 as 2 + 2 + 2 + 3.
            p(
                C,
                18,
                0,
                &[
                    (KICK, "X...X...X...X....."),
                    (SNARE, "....x.......X....x"),
                    (HAT_C, "x.x.x.x.x.x.x.x.x."),
                ],
            ),
            // 11/8 as 3 + 3 + 3 + 2.
            p(
                D,
                22,
                0,
                &[
                    (KICK, "X.....X.....X.....X..."),
                    (SNARE, "......X.....X.....x..."),
                    (HAT_C, "x.x.x.x.x.x.x.x.x.x.x."),
                ],
            ),
            // 13/16 as 3 + 3 + 3 + 4.
            p(
                E,
                13,
                0,
                &[
                    (KICK, "X..x..X..x..."),
                    (SNARE, "......X......"),
                    (HAT_C, "x.xx.xx.xx.x."),
                ],
            ),
            // 15/16 as 4 + 4 + 4 + 3.
            p(
                F,
                15,
                0,
                &[
                    (KICK, "X...x...X...x.."),
                    (SNARE, "....X.......X.."),
                    (HAT_O, "x...x...x...x.."),
                ],
            ),
            // 7/4 over two halves.
            p(
                G,
                28,
                0,
                &[
                    (KICK, "X.......x.x.....X.......x..."),
                    (SNARE, "....X.......X.......X...X..."),
                    (HAT_C, "x.x.x.x.x.x.x.x.x.x.x.x.x.x."),
                ],
            ),
            // 3 + 3 + 2 against 4/4.
            p(
                H,
                16,
                0,
                &[
                    (KICK, "X..X..X.X..X..X."),
                    (SNARE, "....X.......X..."),
                    (HAT_C, "xx.xx.x.xx.xx.x."),
                ],
            ),
        ],
    },
];
