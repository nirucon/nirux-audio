//! Writes the factory presets (presets/*.toml) from the table below, with
//! their shapes as data words, and prints the list for `FACTORY`:
//!   cargo run -p nirushape --example genpresets
use nirushape::pattern::{DataBuilder, Node, LANE_FLT, LANE_PAN, LANE_VOL};
use std::fmt::Write;

struct P {
    comment: &'static str,
    name: &'static str,
    category: &'static str,
    tags: &'static str,
    params: &'static [(&'static str, &'static str)],
    data: fn(&mut DataBuilder),
}

fn n(x: u16, y: f32) -> Node {
    Node::new(x, y)
}

/// x in sixteenths of the cycle.
fn s16(k: u16) -> u16 {
    (k * 256).min(4095)
}

const OFF: (&str, &str) = ("vol_on", "0");

fn presets() -> Vec<P> {
    vec![
        P {
            comment: "A clean start: a gentle quarter-note pump on the volume, the other lanes off.",
            name: "Init",
            category: "Start",
            tags: "pump",
            params: &[],
            data: |_| {},
        },
        // Pump and duck.
        P {
            comment: "Sidechain-style pump without a sidechain: deep dip on every beat, quick recovery.",
            name: "Pump 1/4",
            category: "Pump and duck",
            tags: "pump, sidechain, ambient",
            params: &[("vol_depth", "100"), ("smooth", "2")],
            data: |d| {
                d.shape(
                    LANE_VOL,
                    0,
                    &[n(0, 0.0).curve(-0.55), n(1700, 1.0), n(4095, 1.0)],
                );
            },
        },
        P {
            comment: "A light eighth-note bounce for pads and bass, half depth.",
            name: "Pump 1/8 Light",
            category: "Pump and duck",
            tags: "pump, pad, bass",
            params: &[("vol_rate", "1/8"), ("vol_depth", "45"), ("smooth", "2")],
            data: |d| {
                d.shape(LANE_VOL, 0, &[n(0, 0.0).curve(-0.7), n(2600, 1.0), n(4095, 1.0)]);
            },
        },
        P {
            comment: "Ducks the track whenever the kick on the sidechain hits, then swells back; play once per hit.",
            name: "Kick Retrigger Duck",
            category: "Pump and duck",
            tags: "pump, sidechain, doom, industrial",
            params: &[
                ("vol_depth", "100"),
                ("vol_rate", "1/4"),
                ("trig_source", "Sidechain"),
                ("trig_mode", "One-shot"),
                ("trig_threshold", "-30"),
                ("smooth", "1.5"),
            ],
            data: |d| {
                d.shape(LANE_VOL, 0, &[n(0, 0.0).curve(-0.4), n(3000, 1.0), n(4095, 1.0)]);
            },
        },
        P {
            comment: "A drone that breathes in and out over two bars.",
            name: "Drone Breath 2 Bars",
            category: "Pump and duck",
            tags: "drone, ambient, ritual",
            params: &[("vol_rate", "2 bars"), ("vol_depth", "70"), ("vol_pattern", "C")],
            data: |_| {},
        },
        // Gate.
        P {
            comment: "The classic sixteenth-note trance gate with accents on the beat.",
            name: "Trance Gate 1/16",
            category: "Gate",
            tags: "gate, pad, sequence",
            params: &[
                OFF,
                ("gate_on", "1"),
                ("gate_length", "60"),
                ("gate_attack", "0.5"),
                ("gate_release", "8"),
                ("gate_accent", "5"),
            ],
            data: |_| {},
        },
        P {
            comment: "Only the offbeat eighths come through: a chopped, pushing pulse.",
            name: "Offbeat Chop",
            category: "Gate",
            tags: "gate, chop",
            params: &[
                OFF,
                ("gate_on", "1"),
                ("gate_pattern", "C"),
                ("gate_length", "80"),
                ("gate_release", "20"),
            ],
            data: |_| {},
        },
        P {
            comment: "A busy 32-step gate in thirty-seconds with accents and ties, for drones and noise.",
            name: "Accented 32 Gate",
            category: "Gate",
            tags: "gate, noise, industrial",
            params: &[
                OFF,
                ("gate_on", "1"),
                ("gate_rate", "1/32"),
                ("gate_steps", "32"),
                ("gate_length", "55"),
                ("gate_attack", "0.3"),
                ("gate_release", "4"),
                ("gate_accent", "9"),
            ],
            data: |d| {
                d.gate(0, "X.x.xx-.X..x.x.xX.x--.x.Xx.x.x-.");
            },
        },
        P {
            comment: "A rounded tremolo in eighth-note triplets.",
            name: "Triplet Tremolo",
            category: "Gate",
            tags: "tremolo, guitar, noir",
            params: &[("vol_rate", "1/8T"), ("vol_depth", "80"), ("vol_pattern", "C")],
            data: |_| {},
        },
        // Pan.
        P {
            comment: "A slow, wide autopan over one bar.",
            name: "Slow Autopan",
            category: "Pan",
            tags: "pan, pad, ambient",
            params: &[OFF, ("pan_on", "1"), ("pan_depth", "80")],
            data: |_| {},
        },
        P {
            comment: "Hard left and right in eighths, with a short glide so nothing clicks.",
            name: "Ping-pong 1/8",
            category: "Pan",
            tags: "pan, perc",
            params: &[
                OFF,
                ("pan_on", "1"),
                ("pan_pattern", "C"),
                ("pan_rate", "1/4"),
                ("smooth", "3"),
            ],
            data: |_| {},
        },
        P {
            comment: "Ritual circle: the sound walks around you over four bars and swells every two.",
            name: "Ritual Circle",
            category: "Pan",
            tags: "pan, ritual, drone",
            params: &[
                ("vol_rate", "2 bars"),
                ("vol_depth", "40"),
                ("vol_pattern", "C"),
                ("pan_on", "1"),
                ("pan_rate", "4 bars"),
                ("pan_depth", "90"),
            ],
            data: |_| {},
        },
        // Filter.
        P {
            comment: "A resonant low-pass that opens and closes over two bars.",
            name: "Filter Sweep 2 Bars",
            category: "Filter",
            tags: "sweep, pad, drone",
            params: &[
                OFF,
                ("flt_on", "1"),
                ("flt_rate", "2 bars"),
                ("flt_min", "120"),
                ("flt_max", "9000"),
                ("flt_reso", "45"),
            ],
            data: |_| {},
        },
        P {
            comment: "Stepped band-pass in sixteenths: a talking, sequenced wah.",
            name: "Step Wah 1/16",
            category: "Filter",
            tags: "sweep, sequence, retro",
            params: &[
                OFF,
                ("flt_on", "1"),
                ("flt_type", "BP"),
                ("flt_pattern", "D"),
                ("flt_rate", "1/2"),
                ("flt_min", "300"),
                ("flt_max", "4000"),
                ("flt_reso", "70"),
                ("smooth", "3"),
            ],
            data: |d| {
                let ys = [
                    0.2, 0.8, 0.45, 1.0, 0.1, 0.6, 0.35, 0.9, 0.25, 0.7, 0.5, 0.95, 0.15, 0.55,
                    0.4, 0.85,
                ];
                let nodes: Vec<Node> = ys
                    .iter()
                    .enumerate()
                    .map(|(k, y)| n(s16(k as u16), *y).step())
                    .collect();
                d.shape(LANE_FLT, 3, &nodes);
            },
        },
        P {
            comment: "The louder you play, the more the low-pass opens: an envelope filter.",
            name: "Breathing Filter",
            category: "Filter",
            tags: "sweep, guitar, bass",
            params: &[
                OFF,
                ("flt_on", "1"),
                ("flt_pattern", "B"),
                ("flt_rate", "4 bars"),
                ("flt_depth", "25"),
                ("flt_min", "200"),
                ("flt_max", "1200"),
                ("flt_reso", "50"),
                ("env_target", "Cutoff"),
                ("env_amount", "70"),
                ("env_attack", "8"),
                ("env_release", "250"),
            ],
            data: |d| {
                d.shape(LANE_FLT, 1, &[n(0, 0.4)]);
            },
        },
        // Industrial.
        P {
            comment: "A hydraulic press: hard hits on the eighths that cut off, the filter closing with each.",
            name: "Machine Press",
            category: "Industrial",
            tags: "industrial, perc, noise",
            params: &[
                ("vol_rate", "1/8"),
                ("vol_depth", "95"),
                ("flt_on", "1"),
                ("flt_rate", "1/4"),
                ("flt_pattern", "B"),
                ("flt_min", "250"),
                ("flt_max", "12000"),
                ("flt_reso", "35"),
                ("smooth", "1"),
            ],
            data: |d| {
                d.shape(
                    LANE_VOL,
                    0,
                    &[n(0, 1.0).curve(0.6), n(2300, 0.15), n(2900, 0.0).step()],
                );
                d.shape(LANE_FLT, 1, &[n(0, 1.0).curve(-0.6), n(4095, 0.0)]);
            },
        },
        P {
            comment: "A conveyor belt: a mechanical sixteenth gate thrown left and right, repeating at the end of each bar.",
            name: "Factory Conveyor",
            category: "Industrial",
            tags: "industrial, gate, sequence",
            params: &[
                OFF,
                ("gate_on", "1"),
                ("gate_length", "50"),
                ("gate_release", "6"),
                ("pan_on", "1"),
                ("pan_pattern", "C"),
                ("pan_rate", "1/4"),
                ("pan_depth", "60"),
                ("stut_mode", "Pattern"),
                ("stut_grid", "1/8"),
                ("stut_repeat", "1/32"),
            ],
            data: |d| {
                d.gate(0, "x.xxx.x.xx.x.xxx");
            },
        },
        P {
            comment: "Pistons: sixteenth stutters in fills, machine-gun repeats of sixty-fourths.",
            name: "Piston Stutter",
            category: "Industrial",
            tags: "industrial, glitch, perc",
            params: &[
                OFF,
                ("stut_mode", "Pattern"),
                ("stut_pattern", "C"),
                ("stut_grid", "1/16"),
                ("stut_repeat", "1/64"),
                ("stut_edge", "1.5"),
            ],
            data: |_| {},
        },
        // Death industrial.
        P {
            comment: "A broken transmission: a stumbling 32-step gate, a resonant band-pass jumping around, random repeats.",
            name: "Corroded Signal",
            category: "Death industrial",
            tags: "industrial, noise, glitch, dark",
            params: &[
                OFF,
                ("gate_on", "1"),
                ("gate_rate", "1/32"),
                ("gate_steps", "32"),
                ("gate_depth", "85"),
                ("gate_length", "70"),
                ("gate_release", "10"),
                ("flt_on", "1"),
                ("flt_type", "BP"),
                ("flt_pattern", "D"),
                ("flt_rate", "1 bar"),
                ("flt_min", "180"),
                ("flt_max", "5000"),
                ("flt_reso", "60"),
                ("stut_mode", "Random"),
                ("stut_chance", "25"),
                ("stut_grid", "1/8"),
                ("stut_repeat", "1/32"),
            ],
            data: |d| {
                d.gate(0, "x-.x..x--.xx.x...x-x..x.-..xx.x.");
            },
        },
        P {
            comment: "A machine running down: the low-pass closes over four bars, the volume sags in steps, quarters repeat by chance.",
            name: "Dying Machine",
            category: "Death industrial",
            tags: "industrial, drone, dark, sweep",
            params: &[
                ("vol_rate", "1 bar"),
                ("vol_depth", "60"),
                ("flt_on", "1"),
                ("flt_pattern", "B"),
                ("flt_rate", "4 bars"),
                ("flt_min", "90"),
                ("flt_max", "6000"),
                ("flt_reso", "30"),
                ("stut_mode", "Random"),
                ("stut_chance", "35"),
                ("stut_grid", "1/4"),
                ("stut_repeat", "1/16"),
                ("stut_edge", "5"),
            ],
            data: |d| {
                d.shape(
                    LANE_VOL,
                    0,
                    &[
                        n(0, 1.0).step(),
                        n(1024, 0.7).step(),
                        n(2048, 0.85).step(),
                        n(3072, 0.35).step(),
                    ],
                );
            },
        },
        P {
            comment: "A slow bunker throb: deep half-note pulses with a high-pass that rises on each.",
            name: "Bunker Pulse",
            category: "Death industrial",
            tags: "industrial, drone, doom, dark",
            params: &[
                ("vol_rate", "1/2"),
                ("vol_depth", "85"),
                ("flt_on", "1"),
                ("flt_type", "HP"),
                ("flt_rate", "1/2"),
                ("flt_min", "30"),
                ("flt_max", "900"),
                ("flt_reso", "20"),
                ("smooth", "8"),
            ],
            data: |d| {
                d.shape(
                    LANE_VOL,
                    0,
                    &[n(0, 0.0).curve(-0.5), n(900, 1.0).curve(0.4), n(4095, 0.05)],
                );
                d.shape(
                    LANE_FLT,
                    0,
                    &[n(0, 1.0).curve(0.5), n(1800, 0.2).curve(-0.3), n(4095, 1.0)],
                );
            },
        },
        // Ritual.
        P {
            comment: "A procession: the sound rises over two bars and falls back, slowly circling.",
            name: "Procession Swell",
            category: "Ritual",
            tags: "ritual, drone, pagan, pad",
            params: &[
                ("vol_rate", "2 bars"),
                ("vol_depth", "75"),
                ("pan_on", "1"),
                ("pan_rate", "4 bars"),
                ("pan_depth", "45"),
                ("smooth", "10"),
            ],
            data: |d| {
                d.shape(
                    LANE_VOL,
                    0,
                    &[n(0, 0.1).curve(0.5), n(2900, 1.0).curve(-0.3), n(4095, 0.1)],
                );
            },
        },
        P {
            comment: "Hypnotic triplet pulses with soft edges, for chants and frame drums.",
            name: "Trance State 1/8T",
            category: "Ritual",
            tags: "ritual, gate, pagan",
            params: &[
                OFF,
                ("gate_on", "1"),
                ("gate_rate", "1/8T"),
                ("gate_pattern", "B"),
                ("gate_depth", "75"),
                ("gate_length", "65"),
                ("gate_attack", "15"),
                ("gate_release", "80"),
            ],
            data: |d| {
                d.gate(1, "X.xx.xX.x.x.");
            },
        },
        P {
            comment: "Every drum hit opens a breath: volume and low-pass swell once after each hit on the input.",
            name: "Drum Circle Breath",
            category: "Ritual",
            tags: "ritual, perc, drums",
            params: &[
                ("vol_rate", "1/2"),
                ("vol_depth", "80"),
                ("flt_on", "1"),
                ("flt_rate", "1/2"),
                ("flt_min", "300"),
                ("flt_max", "14000"),
                ("flt_reso", "20"),
                ("trig_source", "Input"),
                ("trig_mode", "One-shot"),
                ("trig_threshold", "-20"),
            ],
            data: |d| {
                d.shape(
                    LANE_VOL,
                    0,
                    &[n(0, 1.0).curve(0.4), n(1500, 0.3).curve(-0.4), n(4095, 0.15)],
                );
                d.shape(
                    LANE_FLT,
                    0,
                    &[n(0, 1.0).curve(0.3), n(4095, 0.0)],
                );
            },
        },
        // Stutter.
        P {
            comment: "Random sixteenth stutters at sixty-fourths, about one step in three.",
            name: "Glitch Repeats",
            category: "Stutter",
            tags: "glitch, fx",
            params: &[
                OFF,
                ("stut_mode", "Random"),
                ("stut_chance", "30"),
                ("stut_grid", "1/16"),
                ("stut_repeat", "1/64"),
                ("stut_edge", "1"),
            ],
            data: |_| {},
        },
        P {
            comment: "The last eighth of each bar repeats as thirty-seconds: a fill on any loop.",
            name: "Bar End Repeat",
            category: "Stutter",
            tags: "glitch, fill, drums",
            params: &[
                OFF,
                ("stut_mode", "Pattern"),
                ("stut_grid", "1/8"),
                ("stut_repeat", "1/32"),
            ],
            data: |d| {
                d.stutter(0, ".......x");
            },
        },
    ]
}

fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    s.trim_matches('-').to_string()
}

fn main() {
    let _ = LANE_PAN;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("presets");
    let mut list = String::new();
    for (i, p) in presets().iter().enumerate() {
        let mut d = DataBuilder::default();
        (p.data)(&mut d);
        let mut t = String::new();
        let _ = writeln!(t, "# {}", p.comment);
        let _ = writeln!(t, "name = \"{}\"", p.name);
        let _ = writeln!(t, "category = \"{}\"", p.category);
        let _ = writeln!(t, "tags = \"{}\"", p.tags);
        let _ = writeln!(t, "data = \"{}\"", d.hex());
        let _ = writeln!(t, "\n[params]");
        for (k, v) in p.params {
            let num = v.parse::<f32>().is_ok();
            if num {
                let _ = writeln!(t, "{k} = {v}");
            } else {
                let _ = writeln!(t, "{k} = \"{v}\"");
            }
        }
        let file = format!("{:02}-{}.toml", i + 1, slug(p.name));
        std::fs::write(dir.join(&file), t).unwrap();
        let _ = writeln!(list, "    include_str!(\"../presets/{file}\"),");
    }
    print!("{list}");
}
