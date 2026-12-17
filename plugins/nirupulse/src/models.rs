//! The synthesized sounds: thirty models of big, dark percussion, each a
//! recipe on the suite's drum building blocks (`engines::beat::inst`, from
//! NIRUBEAT). A recipe tunes one `Inst` for one player of one hit; the pad
//! around it adds the space (distance, ensemble, swell), the character and
//! the sends. Nothing here runs anything but arithmetic: allocation-free.
use niruaudio::engines::beat::inst::{k60, kglide, Events, FMode, Inst, TICK};

pub const MODEL_COUNT: usize = 30;

pub const MODEL_NAMES: [&str; MODEL_COUNT] = [
    // Skins.
    "Frame Drum",
    "War Drum",
    "Great Drum",
    "Heartbeat",
    "Floor Stomp",
    "Tomb Drum",
    // Metal.
    "Anvil",
    "Chains",
    "Dark Bell",
    "Gong",
    "Rust Sheet",
    "Iron Pipe",
    // Wood and bone.
    "Bone Rattle",
    "Wood Log",
    "Cave Clap",
    "Skull Knock",
    // Earth and weather.
    "Thunder",
    "Sub Drop",
    "Rockfall",
    "Wind Whoosh",
    "Mine Drip",
    // Industrial.
    "Iron Door",
    "Steam Burst",
    "Piston",
    // Body.
    "Breath",
    "Chest Thump",
    // Noir.
    "Felt Kick",
    "Brushed Skin",
    "Rim Shadow",
    "Upright Thud",
];

/// One line about each model (the picker's hover help).
pub const MODEL_HELP: [&str; MODEL_COUNT] = [
    "A hand on a wide frame: a warm thump and its rings",
    "A hard beater on a slack hide: slap and growl",
    "A huge drum struck once: a slow, deep boom",
    "A double beat, low and soft, felt more than heard",
    "Feet on a wooden floor, many at once",
    "A drum in a stone vault: dull, heavy, closed",
    "A hammer on an anvil: a bright strike and its ring",
    "Heavy chains dropped and settling",
    "A dark bell, slow to fade",
    "A large gong: the swell after the strike",
    "A rusted sheet of iron, shaken and struck",
    "A long iron pipe struck at one end",
    "Dry bones rattled in a hand",
    "A hollow log struck with a stick",
    "One clap in a cave",
    "A knock on something hard and hollow",
    "Thunder rolling in from far away",
    "A deep falling sub, a floor dropping away",
    "Stones falling and settling",
    "A gust of wind rushing past",
    "A drop of water in a mine",
    "A heavy iron door slammed shut",
    "A burst of steam from a valve",
    "A piston's stroke, metal on metal",
    "A breath in, close to the microphone",
    "A fist on a chest",
    "A soft felt beater on a big drum",
    "Brushes swept across a skin",
    "A rim click in a dark room",
    "A thud on the body of an upright bass",
];

/// The groups the source picker shows: a name and the models in it.
pub const GROUPS: [(&str, usize, usize); 7] = [
    ("SKINS", 0, 6),
    ("METAL", 6, 12),
    ("WOOD AND BONE", 12, 16),
    ("EARTH AND WEATHER", 16, 21),
    ("INDUSTRIAL", 21, 24),
    ("BODY", 24, 26),
    ("NOIR", 26, 30),
];

/// The group of model `m`.
pub fn group_of(m: usize) -> usize {
    GROUPS
        .iter()
        .position(|g| (g.1..g.2).contains(&m))
        .unwrap_or(0)
}

/// What a recipe needs to know about one player of one hit.
#[derive(Clone, Copy, Debug)]
pub struct Strike {
    /// Pitch as a ratio (1 = the model's own).
    pub tune: f32,
    /// The decay as a factor on the model's own (a quarter to four times).
    pub decay: f32,
    /// 0..1, 0.5 the model's own colour: darker and softer, or harder.
    pub tone: f32,
    /// How hard (0..1): a harder hit is bigger and brighter.
    pub hard: f32,
    /// The level (0..1, after the pad's velocity sensitivity).
    pub gain: f32,
    pub seed: u32,
}

/// Each model's level trim, measured so a hit at full velocity with the
/// knobs at noon sits near the same loudness (`examples/models.rs --trim`
/// measures it: the loudest 400 ms of a hit at velocity 0.8).
const TRIM: [f32; MODEL_COUNT] = [
    0.842, 0.511, 0.464, 1.595, 1.257, 0.892, 0.795, 0.842, 0.348, 0.979, 1.573, 0.621, 1.144,
    1.175, 7.193, 1.290, 1.275, 0.540, 1.049, 3.873, 1.957, 0.523, 3.095, 1.105, 8.035, 1.634,
    1.082, 4.324, 1.869, 0.957,
];

/// The pitch a model sounds at (Hz), for the swell's tone.
pub const BASE_HZ: [f32; MODEL_COUNT] = [
    88.0, 58.0, 40.0, 50.0, 68.0, 50.0, 520.0, 220.0, 130.0, 62.0, 150.0, 310.0, 600.0, 180.0,
    1100.0, 380.0, 60.0, 32.0, 140.0, 400.0, 820.0, 55.0, 900.0, 62.0, 700.0, 78.0, 54.0, 180.0,
    330.0, 55.0,
];

/// How long a model rings at its natural decay (seconds), for a reversed
/// hit's length.
pub const RING_S: [f32; MODEL_COUNT] = [
    1.0, 1.5, 3.0, 0.6, 0.8, 2.0, 2.0, 1.5, 6.0, 7.0, 2.5, 2.5, 0.9, 0.6, 2.0, 0.4, 4.5, 2.4, 2.0,
    1.8, 1.4, 1.5, 1.0, 1.0, 1.0, 0.5, 0.8, 0.6, 0.6, 1.0,
];

/// The decay knob (0..100, 50 natural) as a factor (1/4 to 4).
pub fn decay_scale(d: f32) -> f32 {
    2f32.powf((d.clamp(0.0, 100.0) - 50.0) / 25.0)
}

/// Tune `i` for model `m` and strike `s` (the recipes). The hit starts at
/// once; `i` is overwritten.
pub fn strike(i: &mut Inst, m: usize, s: &Strike, sr: f32) {
    *i = Inst::new(sr, s.seed | 1);
    i.active = true;
    let m = m.min(MODEL_COUNT - 1);
    i.gain = s.gain.clamp(0.0, 1.5);
    i.trim = TRIM[m];
    i.life_min = (0.05 * sr) as u32;
    let tr = s.tune.clamp(0.125, 8.0);
    let dk = s.decay.clamp(0.2, 5.0);
    let t = s.tone.clamp(0.0, 1.0);
    let hard = s.hard.clamp(0.0, 1.0);
    // Brightness around the model's own: the tone knob and how hard.
    let bright = (0.45 + t) * (0.75 + 0.5 * hard);
    let ms = |x: f32| x * 0.001;
    let nyq = sr * 0.45;
    let cap = |hz: f32| hz.min(nyq);
    match m {
        // ------------------------------------------------ skins
        0 => {
            // Frame Drum: a hand on a wide frame, a warm thump and its rings.
            let f0 = 88.0 * tr;
            i.set_body(f0, 1.25 + 0.2 * hard, ms(20.0), 0.55 * dk, 1.0);
            for (r, g, d) in [
                (1.59, 0.28, 0.4),
                (2.13, 0.18, 0.3),
                (2.68, 0.1, 0.22),
                (3.2, 0.06, 0.16),
            ] {
                i.add_mode(f0 * r, g, d * dk, 0.0);
            }
            i.set_click(
                0.35 * bright,
                ms(9.0),
                FMode::Band,
                cap(1400.0 * bright),
                0.8,
            );
            i.set_room(0.05, 0.01, 0.9 * dk, FMode::Low, 500.0, 0.7, None);
        }
        1 => {
            // War Drum: a hard beater on a slack hide, a slap and a growl.
            let f0 = 58.0 * tr;
            i.set_body(f0, 2.0 + 0.6 * hard, ms(35.0), 1.1 * dk, 1.0);
            i.sat = 0.5;
            for (r, g, d) in [(1.47, 0.3, 0.8), (2.02, 0.18, 0.6), (2.4, 0.1, 0.45)] {
                i.add_mode(f0 * r, g, d * dk, 0.0);
            }
            i.set_noise(0.3 * bright, 0.0, 0.25 * dk, FMode::Band, 900.0, 0.7);
            i.buzz = 0.4;
            i.set_click(0.6 * bright, ms(12.0), FMode::Low, cap(900.0 * bright), 0.7);
            i.set_room(0.08, 0.02, 1.4 * dk, FMode::Low, 350.0, 0.7, None);
        }
        2 => {
            // Great Drum: a ceremonial drum taller than a man, struck slowly.
            let f0 = 40.0 * tr;
            i.set_body(f0, 1.5 + 0.3 * hard, ms(120.0), 2.6 * dk, 1.0);
            i.sat = 0.3;
            i.set_sub(30.0 * tr, 1.3, 0.2, 0.01, 2.2 * dk, 0.5);
            for (r, g, d) in [
                (1.5, 0.25, 1.6),
                (1.98, 0.18, 1.2),
                (2.44, 0.12, 0.9),
                (2.9, 0.08, 0.7),
            ] {
                i.add_mode(f0 * r, g, d * dk, 0.0);
            }
            i.set_click(0.3 * bright, ms(30.0), FMode::Low, 500.0 + 800.0 * t, 0.7);
            i.set_room(
                0.12,
                0.04,
                2.6 * dk,
                FMode::Low,
                260.0,
                0.7,
                Some((FMode::High, 50.0)),
            );
            i.life_min = (0.2 * sr) as u32;
        }
        3 => {
            // Heartbeat: lub, then dub a fifth of a second later.
            let f0 = 50.0 * tr;
            i.set_body(f0, 1.6, ms(25.0), 0.22 * dk, 0.9);
            i.add_mode(48.0 * tr, 0.0, 0.25 * dk, 0.0);
            i.add_mode(72.0 * tr, 0.0, 0.15 * dk, 0.0);
            i.st_gain[0] = 0.7;
            i.st_gain[1] = 0.45;
            i.add_strike(190.0, 0.75, 0, 2);
            i.post_f.set(sr, FMode::Low, 260.0 + 500.0 * t, 0.7);
            i.set_click(0.25 * bright, ms(15.0), FMode::Low, 180.0, 0.7);
            i.life_min = (0.4 * sr) as u32;
        }
        4 => {
            // Floor Stomp: a heel on old planks, the boards ring.
            let f0 = 68.0 * tr;
            i.set_body(f0, 2.5, ms(10.0), 0.18 * dk, 0.9);
            for (r, g, d) in [
                (140.0, 0.4, 0.12),
                (233.0, 0.25, 0.09),
                (371.0, 0.15, 0.07),
                (512.0, 0.1, 0.05),
            ] {
                i.add_mode(r * tr, g, d * dk, 0.0);
            }
            i.set_noise(0.35 * bright, 0.0, 0.08 * dk, FMode::Band, 600.0, 0.8);
            i.set_room(0.06, 0.005, 0.6 * dk, FMode::Band, 300.0, 0.6, None);
            i.set_click(
                0.5 * bright,
                ms(6.0),
                FMode::Band,
                cap(1200.0 * bright),
                0.8,
            );
        }
        5 => {
            // Tomb Drum: a deep drum under earth and stone, all muffled.
            let f0 = 50.0 * tr;
            i.set_body(f0, 1.3, ms(60.0), 0.9 * dk, 1.0);
            i.post_f.set(sr, FMode::Low, 400.0 + 500.0 * t, 0.6);
            i.set_noise(0.2, 5.0, 0.5 * dk, FMode::Low, 180.0, 0.7);
            i.set_room(0.1, 0.03, 1.8 * dk, FMode::Low, 200.0, 0.7, None);
            i.set_click(0.2 * bright, ms(20.0), FMode::Low, 300.0, 0.7);
        }
        // ------------------------------------------------ metal
        6 => {
            // Anvil: a hammer on cold iron.
            let f0 = 520.0 * tr;
            for (r, g, d) in [
                (1.0, 0.5, 1.8),
                (2.76, 0.35, 1.2),
                (5.4, 0.22, 0.8),
                (8.93, 0.12, 0.5),
            ] {
                i.add_mode(cap(f0 * r), g * (0.7 + 0.3 * t), d * dk, 0.0);
            }
            i.set_body(f0 * 0.5, 1.2, ms(4.0), 0.08 * dk, 0.3);
            i.set_click(
                0.6 * bright,
                ms(3.0),
                FMode::Band,
                cap(2400.0 * bright),
                0.7,
            );
            i.post_f.set(sr, FMode::Low, cap(2600.0 + 5000.0 * t), 0.6);
        }
        7 => {
            // Chains: a heavy chain dropped and dragged.
            i.events = Events::Chain;
            i.noise_f.set(sr, FMode::Band, cap(2200.0 * tr), 0.7);
            i.ev_rate = (120.0 + 300.0 * t) / sr;
            i.ev_rate_k = k60(0.9 * dk, sr);
            i.ev_lo = 900.0 * tr;
            i.ev_hi = cap(3800.0 * tr);
            i.ev_t60 = 0.08;
            i.grain_lvl = 0.25;
            i.grain_k = k60(ms(3.0), sr);
            i.set_body(90.0 * tr, 1.5, ms(15.0), 0.2 * dk, 0.4);
            i.post_f.set(sr, FMode::Low, cap(3500.0 + 3000.0 * t), 0.6);
            i.life_min = (0.6 * dk * sr) as u32;
        }
        8 => {
            // Dark Bell: a cracked bell in a tower, hum and strike tone.
            let f0 = 130.0 * tr;
            let p: [(f32, f32, f32); 8] = [
                (0.5, 0.45, 6.0),
                (1.0, 0.5, 4.0),
                (1.19, 0.35, 3.2),
                (1.5, 0.2, 2.5),
                (2.0, 0.3, 2.2),
                (2.52, 0.12, 1.5),
                (2.98, 0.1, 1.2),
                (4.0, 0.05, 0.8),
            ];
            for (r, g, d) in p {
                i.add_mode(cap(f0 * r), g, d * dk, 0.0);
            }
            // A crack: the hum and the prime beat against a twin.
            for (r, g, d) in [(0.503, 0.25, 5.0), (1.004, 0.25, 3.5)] {
                i.add_mode(f0 * r, g, d * dk, 0.0);
            }
            i.set_click(0.25 * bright, ms(4.0), FMode::Band, 1800.0, 0.7);
            i.post_f.set(sr, FMode::Low, cap(2200.0 + 3500.0 * t), 0.6);
            i.life_min = (0.5 * sr) as u32;
        }
        9 => {
            // Gong: a soft mallet on a great gong; it blooms after the hit.
            let f0 = 62.0 * tr;
            let r = [
                1.0, 1.52, 2.08, 2.33, 2.9, 3.48, 4.1, 4.73, 5.3, 6.1, 6.9, 7.8,
            ];
            for (k, rk) in r.iter().enumerate() {
                let g = 0.3 / (1.0 + 0.45 * k as f32);
                let d = 7.0 - 0.45 * k as f32;
                i.add_mode(cap(f0 * rk), g * 0.4, d * dk, 0.9 - 0.05 * k as f32);
            }
            i.set_ex(0.25, 2.0 * dk, FMode::Band, 300.0 + 400.0 * t, 0.6);
            i.set_body(f0 * 0.5, 1.1, ms(40.0), 2.5 * dk, 0.45);
            i.wob = 0.004;
            i.wob_k = kglide(3.0, sr / TICK as f32);
            i.wob_inc = std::f32::consts::TAU * 0.35 / (sr / TICK as f32);
            i.post_f.set(sr, FMode::Low, cap(2500.0 + 3000.0 * t), 0.6);
            i.life_min = (0.8 * sr) as u32;
        }
        10 => {
            // Rust Sheet: a sheet of rusted iron shaken in the wind.
            let f0 = 150.0 * tr;
            let r = [1.0, 1.37, 1.81, 2.24, 2.79, 3.31, 3.97, 4.6, 5.33, 6.2];
            for (k, rk) in r.iter().enumerate() {
                i.add_mode(
                    cap(f0 * rk),
                    0.12 / (1.0 + 0.2 * k as f32),
                    (1.6 - 0.1 * k as f32) * dk,
                    0.6,
                );
            }
            i.set_ex(0.02, 1.2 * dk, FMode::Band, 800.0, 0.5);
            i.set_noise(0.25, 0.0, 0.9 * dk, FMode::Band, 500.0, 0.6);
            i.set_am(3, 0.4, 5.0, 0.6, 12.0, 0.05);
            i.post_f.set(sr, FMode::Low, cap(2500.0 + 3000.0 * t), 0.6);
            i.life_min = (0.3 * sr) as u32;
        }
        11 => {
            // Iron Pipe: a long pipe struck in a dark hall.
            let f0 = 310.0 * tr;
            for (r, g, d) in [
                (1.0, 0.6, 2.2),
                (2.76, 0.3, 1.4),
                (5.4, 0.12, 0.8),
                (8.93, 0.05, 0.5),
            ] {
                i.add_mode(cap(f0 * r), g, d * dk, 0.0);
            }
            i.set_click(
                0.4 * bright,
                ms(3.0),
                FMode::Band,
                cap(1600.0 * bright),
                0.8,
            );
            i.clean_top = true;
            i.post_f.set(sr, FMode::Low, cap(2200.0 + 4000.0 * t), 0.6);
        }
        // ------------------------------------------------ wood and bone
        12 => {
            // Bone Rattle: bones on a cord, shaken once.
            i.events = Events::Rattle;
            i.noise_f.set(sr, FMode::Band, 1100.0 * tr, 0.8);
            i.ev_rate = (140.0 + 260.0 * t) / sr;
            i.ev_rate_k = k60(0.7 * dk, sr);
            i.ev_lo = 600.0 * tr;
            i.ev_hi = cap(2400.0 * tr);
            i.ev_t60 = 0.045;
            i.shake_inc = 5.2 / sr;
            i.grain_lvl = 0.25;
            i.grain_k = k60(ms(2.5), sr);
            i.set_click(0.4, ms(5.0), FMode::Band, 1000.0, 0.8);
            i.post_f.set(sr, FMode::Low, cap(3000.0 + 3000.0 * t), 0.6);
            i.life_min = (0.45 * dk * sr) as u32;
        }
        13 => {
            // Wood Log: a hollow log struck with a branch.
            let f0 = 180.0 * tr;
            for (r, g, d) in [
                (1.0, 0.8, 0.35),
                (1.62, 0.3, 0.2),
                (2.7, 0.18, 0.12),
                (3.9, 0.1, 0.08),
            ] {
                i.add_mode(cap(f0 * r), g, d * dk, 0.0);
            }
            i.set_body(f0 * 0.5, 1.4, ms(6.0), 0.1 * dk, 0.4);
            i.set_click(
                0.6 * bright,
                ms(4.0),
                FMode::Band,
                cap(1500.0 * bright),
                0.9,
            );
            i.set_room(0.04, 0.005, 0.5 * dk, FMode::Band, 400.0, 0.7, None);
        }
        14 => {
            // Cave Clap: hands clapped once in a cave, the walls answer.
            i.set_noise(0.0, 0.0, 0.25 * dk, FMode::Band, 1100.0 * tr.sqrt(), 0.9);
            i.noise_f2
                .set(sr, FMode::Low, cap(2600.0 + 2000.0 * t), 0.7);
            i.bursts = 3;
            i.burst_gap = (0.011 * sr) as u32;
            i.burst_k = k60(0.012, sr);
            i.tail_level = 0.3;
            i.set_room(
                0.22,
                0.03,
                2.4 * dk,
                FMode::Band,
                900.0,
                0.5,
                Some((FMode::High, 200.0)),
            );
            i.life_min = (0.1 * sr) as u32;
        }
        15 => {
            // Skull Knock: knuckles on a hollow skull.
            let f0 = 380.0 * tr;
            for (r, g, d) in [(1.0, 0.8, 0.14), (1.53, 0.4, 0.09), (2.9, 0.2, 0.05)] {
                i.add_mode(cap(f0 * r), g, d * dk, 0.0);
            }
            i.set_body(f0 * 0.45, 1.3, ms(4.0), 0.07 * dk, 0.5);
            i.set_click(
                0.5 * bright,
                ms(4.0),
                FMode::Band,
                cap(1800.0 * bright),
                0.9,
            );
        }
        // ------------------------------------------------ earth and weather
        16 => {
            // Thunder: a crack over the hills and the long roll after it.
            i.set_noise(0.9, 40.0, 3.5 * dk, FMode::Low, 140.0 + 200.0 * t, 0.7);
            i.noise_f2.set(sr, FMode::Low, 320.0 + 300.0 * t, 0.7);
            i.set_am(1, 0.5, 1.3, 0.7, 6.0, 0.12);
            i.set_sub(38.0 * tr, 1.6, 0.4, 0.05, 2.5 * dk, 0.5);
            i.set_click(
                0.35 * bright,
                ms(60.0),
                FMode::Band,
                cap(900.0 * bright),
                0.5,
            );
            i.set_room(
                0.3,
                0.15,
                5.0 * dk,
                FMode::Low,
                220.0,
                0.7,
                Some((FMode::High, 35.0)),
            );
            i.life_min = (1.0 * sr) as u32;
        }
        17 => {
            // Sub Drop: a falling sine under everything.
            i.set_body(32.0 * tr, 3.0, ms(180.0), 2.2 * dk, 1.0);
            i.sat = 0.15;
            i.set_click(0.1 * bright, ms(10.0), FMode::Low, 200.0, 0.7);
            i.life_min = (0.3 * sr) as u32;
        }
        18 => {
            // Rockfall: stones tumbling down a slope.
            i.events = Events::Bones;
            i.noise_f.set(sr, FMode::Band, 400.0 * tr, 0.7);
            i.ev_rate = (60.0 + 120.0 * t) / sr;
            i.ev_rate_k = k60(1.2 * dk, sr);
            i.ev_att = (0.15 * sr) as u32;
            i.ev_lo = 140.0 * tr;
            i.ev_hi = 700.0 * tr;
            i.ev_t60 = 0.09;
            i.grain_lvl = 0.4;
            i.grain_k = k60(ms(4.0), sr);
            i.set_body(70.0 * tr, 1.5, ms(30.0), 0.4 * dk, 0.6);
            i.set_room(0.12, 0.05, 1.6 * dk, FMode::Low, 260.0, 0.7, None);
            i.post_f.set(sr, FMode::Low, 1800.0 + 2000.0 * t, 0.6);
            i.life_min = (1.0 * dk * sr) as u32;
        }
        19 => {
            // Wind Whoosh: a gust that rises and breaks.
            i.set_noise(1.0, 350.0, 1.4 * dk, FMode::Band, 300.0 * tr, 0.5);
            i.noise_sweep = 300.0 * tr;
            i.noise_sweep_end = cap((900.0 + 900.0 * t) * tr);
            i.noise_sweep_k = kglide(0.35, sr / TICK as f32);
            i.noise_f2.set(sr, FMode::Low, 2500.0 + 1500.0 * t, 0.7);
            i.set_am(1, 0.3, 0.7, 0.5, 3.0, 0.2);
            i.life_min = (0.6 * sr) as u32;
        }
        20 => {
            // Mine Drip: a drop into still water deep underground.
            let f0 = 820.0 * tr;
            i.set_body(cap(f0), 0.55, ms(6.0), 0.07 * dk, 0.8);
            i.add_mode(cap(f0 * 1.0), 0.25, 0.25 * dk, 0.0);
            i.add_mode(cap(f0 * 1.48), 0.1, 0.15 * dk, 0.0);
            i.set_room(
                0.12,
                0.01,
                1.6 * dk,
                FMode::Band,
                1200.0,
                0.8,
                Some((FMode::High, 300.0)),
            );
            i.post_f.set(sr, FMode::Low, cap(3000.0 + 3000.0 * t), 0.6);
        }
        // ------------------------------------------------ industrial
        21 => {
            // Iron Door: a bunker door slammed shut.
            let f0 = 55.0 * tr;
            i.set_body(f0, 2.8, ms(15.0), 0.5 * dk, 1.0);
            i.sat = 0.7;
            for (r, g, d) in [
                (210.0, 0.3, 1.1),
                (359.0, 0.22, 0.8),
                (531.0, 0.14, 0.5),
                (714.0, 0.08, 0.3),
            ] {
                i.add_mode(cap(r * tr), g, d * dk, 0.0);
            }
            i.set_noise(0.5 * bright, 0.0, 0.3 * dk, FMode::Band, 1100.0, 0.7);
            i.set_dist(1.5, 0.1, hard);
            i.set_click(
                0.7 * bright,
                ms(5.0),
                FMode::Band,
                cap(2200.0 * bright),
                0.8,
            );
            i.set_room(0.1, 0.01, 1.2 * dk, FMode::Low, 400.0, 0.7, None);
            i.post_f.set(sr, FMode::Low, cap(3000.0 + 4000.0 * t), 0.6);
        }
        22 => {
            // Steam Burst: a valve opens and spits.
            i.set_noise(0.7, 8.0, 0.7 * dk, FMode::Band, cap(1800.0 * tr), 0.6);
            i.noise_f2
                .set(sr, FMode::Low, cap(3500.0 + 2500.0 * t), 0.7);
            i.set_am(1, 0.25, 9.0, 0.4, 20.0, 0.03);
            i.set_body(70.0 * tr, 1.6, ms(15.0), 0.15 * dk, 0.5);
            i.life_min = (0.2 * sr) as u32;
        }
        23 => {
            // Piston: down and back, iron against iron.
            let f0 = 62.0 * tr;
            i.set_body(f0, 2.0, ms(12.0), 0.25 * dk, 1.0);
            for (r, g, d) in [(300.0, 0.25, 0.3), (470.0, 0.18, 0.22), (890.0, 0.1, 0.15)] {
                i.add_mode(cap(r * tr), g, d * dk, 0.0);
            }
            i.st_gain[0] = 0.5;
            i.st_gain[1] = 0.4;
            i.st_gain[2] = 0.3;
            i.st_click = 0.4;
            i.add_strike(120.0, 0.8, 0, 3);
            i.set_click(
                0.5 * bright,
                ms(4.0),
                FMode::Band,
                cap(1700.0 * bright),
                0.8,
            );
            i.post_f.set(sr, FMode::Low, cap(2800.0 + 3000.0 * t), 0.6);
            i.life_min = (0.25 * sr) as u32;
        }
        // ------------------------------------------------ body
        24 => {
            // Breath: a slow exhale close to the ear.
            i.set_noise(
                0.8,
                60.0,
                0.5 * dk,
                FMode::Band,
                (700.0 + 700.0 * t) * tr.sqrt(),
                0.5,
            );
            i.noise_f2.set(sr, FMode::Low, 2200.0 + 1500.0 * t, 0.7);
            i.set_am(1, 0.2, 2.5, 0.4, 7.0, 0.05);
            i.life_min = (0.2 * sr) as u32;
        }
        25 => {
            // Chest Thump: a fist on a chest.
            let f0 = 78.0 * tr;
            i.set_body(f0, 1.4, ms(12.0), 0.18 * dk, 1.0);
            i.set_noise(0.2, 0.0, 0.05 * dk, FMode::Low, 300.0, 0.7);
            i.post_f.set(sr, FMode::Low, 500.0 + 700.0 * t, 0.7);
            i.set_click(0.2 * bright, ms(5.0), FMode::Low, 400.0, 0.7);
        }
        // ------------------------------------------------ noir
        26 => {
            // Felt Kick: a felt beater on a deep bass drum in a small club.
            let f0 = 54.0 * tr;
            i.set_body(f0, 1.8 + 0.4 * hard, ms(25.0), 0.45 * dk, 1.0);
            i.set_click(0.15 * bright, ms(12.0), FMode::Low, 400.0, 0.7);
            i.set_room(0.05, 0.01, 0.7 * dk, FMode::Low, 300.0, 0.7, None);
        }
        27 => {
            // Brushed Skin: a wire brush swept across a snare, wires loose.
            i.set_noise(
                0.5,
                25.0,
                0.35 * dk,
                FMode::Band,
                (1800.0 + 1500.0 * t) * tr.sqrt(),
                0.6,
            );
            i.noise_f2.set(sr, FMode::Low, 4500.0 + 2000.0 * t, 0.7);
            i.set_body(180.0 * tr, 1.1, ms(10.0), 0.12 * dk, 0.35);
            i.set_am(1, 0.3, 6.0, 0.3, 10.0, 0.03);
        }
        28 => {
            // Rim Shadow: a stick on the rim in a smoky room.
            let f0 = 820.0 * tr;
            for (r, g, d) in [(1.0, 0.6, 0.06), (2.1, 0.3, 0.04), (3.4, 0.15, 0.03)] {
                i.add_mode(cap(f0 * r), g, d * dk, 0.0);
            }
            i.set_body(330.0 * tr, 1.2, ms(3.0), 0.05 * dk, 0.4);
            i.set_click(
                0.45 * bright,
                ms(2.0),
                FMode::Band,
                cap(2200.0 * bright),
                0.8,
            );
            i.set_room(0.06, 0.005, 0.5 * dk, FMode::Band, 800.0, 0.7, None);
            i.post_f.set(sr, FMode::Low, cap(3500.0 + 3000.0 * t), 0.6);
        }
        _ => {
            // Upright Thud: the heel of a hand on a double bass's belly.
            let f0 = 55.0 * tr;
            i.set_body(f0, 1.1, ms(10.0), 0.9 * dk, 0.9);
            i.b2 = 0.3;
            i.b2_ratio = 2.0;
            i.b2_k = k60(0.5 * dk, sr);
            i.set_noise(0.2 * bright, 0.0, 0.04, FMode::Band, 700.0, 0.8);
            i.set_click(0.25 * bright, ms(5.0), FMode::Low, 900.0, 0.7);
            i.post_f.set(sr, FMode::Low, 700.0 + 900.0 * t, 0.6);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every model sounds, stays finite, ends, and has no DC or wild peak.
    #[test]
    fn every_model_sounds_and_ends() {
        let sr = 48000.0;
        for (m, name) in MODEL_NAMES.iter().enumerate() {
            let mut i = Inst::new(sr, 1);
            strike(
                &mut i,
                m,
                &Strike {
                    tune: 1.0,
                    decay: 1.0,
                    tone: 0.5,
                    hard: 1.0,
                    gain: 1.0,
                    seed: 7,
                },
                sr,
            );
            let mut out = vec![0.0f32; (sr * 30.0) as usize];
            i.render(&mut out, &[]);
            let peak = out.iter().fold(0.0f32, |a, s| a.max(s.abs()));
            assert!(out.iter().all(|s| s.is_finite()), "{}", name);
            assert!(peak > 0.01 && peak < 8.0, "{} peak {peak}", name);
            assert!(!i.active, "{} still rings after 30 s", name);
        }
    }
}
