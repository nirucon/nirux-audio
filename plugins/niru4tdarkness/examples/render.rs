//! The listening pack: factory presets playing a slow phrase, and a demo
//! song made only with the instrument (with a bounce), rendered offline
//! and level matched:
//!   cargo run --release -p niru4tdarkness --example render -- OUT_DIR
//! Writes 24-bit WAV files and `levels.txt` (file, preset, LUFS, peak).
use niru4tdarkness as four_t;
#[path = "common/audition.rs"]
mod audition;

use audition::{ev, Ev, SR};
use four_t::engine::{scope, sget, sset};
use four_t::params::*;
use niruaudio::preset::parse_preset;

/// The presets in the pack, with a snapshot walk where they have one.
const PACK: [&str; 16] = [
    "Abyssal Floor",
    "Leviathan Breath",
    "Black Glass Hymn",
    "Wet Asphalt",
    "Harmon at Midnight",
    "Bone Lantern",
    "Gong of the Drowned",
    "Foundry at Dusk",
    "Monks in the Well",
    "Bowed Cymbal Fog",
    "Felt and Ashes",
    "Vibes After Hours",
    "Low Section Lament",
    "Night Walk Bass",
    "Rain on Glass",
    "Cello in the Cellar",
];

/// The pack's common level: low enough that the piano's attacks need no
/// limiting to get there.
const TARGET: f32 = -19.5;

/// Four minor chords of 8 s on the preset's root, a bass under them and
/// a slow melody over them; then the tail.
fn piece(root: u8) -> Vec<Ev> {
    let r = 48 + root; // C3..B3
    let chords: [[i32; 3]; 4] = [[0, 3, 7], [8, 12, 15], [5, 8, 12], [7, 10, 14]];
    let bass = [0i32, -4, 5, 7];
    let mut v = Vec::new();
    for (i, c) in chords.iter().enumerate() {
        let t0 = i as f32 * 8.0;
        for &o in c {
            let k = (r as i32 + o) as u8;
            v.push(ev(t0, k, 0.7, true, 0));
            v.push(ev(t0 + 7.8, k, 0.0, false, 0));
        }
        let b = (r as i32 - 12 + bass[i]).clamp(28, 47) as u8;
        v.push(ev(t0, b, 0.8, true, 0));
        v.push(ev(t0 + 7.9, b, 0.0, false, 0));
    }
    let mel = [7i32, 3, 5, 2, 0, 3, 7, 10, 12, 10, 7, 5, 3, 2, 0, -2];
    for (i, &m) in mel.iter().enumerate() {
        let t0 = 1.0 + i as f32 * 2.0;
        if t0 > 31.0 {
            break;
        }
        let up = if (i / 4) % 2 == 1 { 24 } else { 12 };
        let k = (r as i32 + up + m) as u8;
        v.push(ev(t0, k, 0.75, true, 0));
        v.push(ev(t0 + 1.8, k, 0.0, false, 0));
    }
    v
}

fn level(l: &mut [f32], r: &mut [f32]) -> (f32, f32) {
    let lufs = audition::lufs(l, r);
    let peak = audition::peak(l, r);
    let mut g = 10f32.powf((TARGET - lufs) / 20.0);
    let max = 10f32.powf(-0.5 / 20.0);
    if peak * g > max {
        g = max / peak;
    }
    for x in l.iter_mut().chain(r.iter_mut()) {
        *x *= g;
    }
    (audition::lufs(l, r), 20.0 * (audition::peak(l, r)).log10())
}

fn save(dir: &str, file: &str, l: Vec<f32>, r: Vec<f32>) {
    let bytes = niruaudio::wav::write(SR as u32, 24, false, &[l, r]);
    std::fs::write(format!("{dir}/{file}"), bytes).expect("write wav");
}

fn stem(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn preset(name: &str) -> niruaudio::preset::Preset {
    four_t::FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true))
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("no preset {name}"))
}

fn render_preset(name: &str) -> (Vec<f32>, Vec<f32>) {
    let p = preset(name);
    let (mut f, s, _h) = audition::instance(&p.values, p.data.as_deref());
    let snaps: Vec<usize> = (1..8).filter(|&k| four_t::snap::stored(&s, k)).collect();
    let root = p.values[ROOT] as u8;
    let mut next = 0;
    audition::render_with(&mut f, &s, 42.0, &piece(root), false, |t, s| {
        // Walk the snapshots at 12 s and 24 s.
        let at = [12.0, 24.0];
        if next < snaps.len().min(2) && t >= at[next] {
            s.set(SNAPSHOT, snaps[next] as f32);
            next += 1;
        }
    })
}

// ---------------------------------------------------------------- the song

const BPM: f32 = 63.0;

fn beat(b: f32) -> f32 {
    b * 60.0 / BPM
}

/// A harmonic minor walk on A: Am, F, Dm, E, two bars each, from `b0`.
fn progression(v: &mut Vec<Ev>, b0: f32, chords_on: bool, bass_on: bool) {
    let ch: [[u8; 3]; 4] = [[57, 60, 64], [53, 57, 60], [50, 53, 57], [52, 56, 59]];
    let bass = [33u8, 29, 38, 40];
    for i in 0..4 {
        let t0 = beat(b0 + i as f32 * 8.0);
        let t1 = beat(b0 + i as f32 * 8.0 + 7.8);
        if chords_on {
            for &k in &ch[i] {
                v.push(ev(t0, k, 0.65, true, 0));
                v.push(ev(t1, k, 0.0, false, 0));
            }
        }
        if bass_on {
            v.push(ev(t0, bass[i], 0.8, true, 0));
            v.push(ev(t1, bass[i], 0.0, false, 0));
        }
    }
}

fn melody(v: &mut Vec<Ev>, b0: f32, notes: &[(f32, f32, u8)]) {
    for &(at, len, k) in notes {
        v.push(ev(beat(b0 + at), k, 0.7, true, 0));
        v.push(ev(beat(b0 + at + len), k, 0.0, false, 0));
    }
}

fn set(s: &niruaudio::shared::Shared, spec: &[(usize, f32)]) {
    for &(id, v) in spec {
        s.set(id, v);
    }
}

fn song() -> (Vec<f32>, Vec<f32>, String) {
    let mut v = defaults();
    let cfg: &[(usize, f32)] = &[
        (TEMPO, BPM),
        (SCALE, 4.0), // Harmonic Minor
        (ROOT, 9.0),
        (REV_SPACE, 3.0), // Hall
        (REV_DECAY, 9000.0),
        (DLY_SYNC, 4.0),
        (DLY_FEEDBACK, 35.0),
        (DLY_RETURN, -14.0),
        (TAPE_HISS, 6.0),
        // Track 1: a Fathom drone for the low keys.
        (tp(0, T_SOURCE), SRC_ABYSS as f32),
        (tp(0, T_DARKNESS), 55.0),
        (tp(0, T_ATTACK), 1500.0),
        (tp(0, T_RELEASE), 4000.0),
        (tp(0, T_CUTOFF), 2000.0),
        (tp(0, T_ARM), 1.0),
        (tp(0, T_KEY_HI), 47.0),
        (tp(0, T_FADER), -6.0),
        (tp(0, T_TRIM), 10.0),
        // Track 2: the low string section on the chords.
        (tp(1, T_SOURCE), SRC_STRINGS as f32),
        (tp(1, T_ATTACK), 1200.0),
        (tp(1, T_RELEASE), 3000.0),
        (tp(1, T_SEND_A), 45.0),
        (tp(1, T_ARM), 1.0),
        (tp(1, T_KEY_LO), 48.0),
        (tp(1, T_KEY_HI), 71.0),
        (tp(1, T_FADER), -8.0),
        (tp(1, T_TRIM), 10.0),
        // Track 3: felt piano for the melody, waiting.
        (tp(2, T_SOURCE), SRC_PIANO as f32),
        (tp(2, T_VARIANT), 2.0), // Night Felt
        (tp(2, T_LENGTH), 70.0),
        (tp(2, T_SEND_A), 40.0),
        (tp(2, T_SEND_B), 25.0),
        (tp(2, T_KEY_LO), 72.0),
        (tp(2, T_FADER), -8.0),
        (tp(2, T_TRIM), 10.0),
        // Track 4 gets the bounce.
        (tp(3, T_TRIM), 0.0),
        (BOUNCE_TO, 3.0),
        (BOUNCE_LEN, 3.0), // 8 bars
        (BOUNCE_FROM, 1.0),
        (BOUNCE_FROM + 1, 1.0),
        (BOUNCE_FROM + 2, 0.0),
        (BOUNCE_FROM + 3, 0.0),
    ];
    for &(id, x) in cfg {
        v[id] = x;
    }
    let (mut f, s, h) = audition::instance(&v, None);
    let mut evs = Vec::new();
    // Intro bar: the drone alone. Bars 2 to 9: the walk, bounced.
    evs.push(ev(0.0, 33, 0.8, true, 0));
    evs.push(ev(beat(3.8), 33, 0.0, false, 0));
    progression(&mut evs, 4.0, true, true);
    // Bars 10 to 25: the loop plays twice; a ghost choir and the piano.
    progression(&mut evs, 36.0 + 32.0, true, false);
    let mel: [(f32, f32, u8); 12] = [
        (2.0, 3.0, 76),
        (6.0, 2.0, 72),
        (10.0, 3.0, 74),
        (14.0, 2.0, 77),
        (18.0, 3.0, 76),
        (22.0, 2.0, 74),
        (26.0, 4.0, 80),
        (30.0, 2.0, 81),
        (34.0, 3.0, 84),
        (38.0, 2.0, 83),
        (42.0, 3.0, 81),
        (46.0, 6.0, 76),
    ];
    melody(&mut evs, 36.0, &mel);
    melody(&mut evs, 68.0, &mel[4..]);
    // Bars 26 to 33: the gong under the last walk, then everything sinks.
    for (b, k) in [(100.0, 33u8), (108.0, 29), (116.0, 38), (124.0, 40)] {
        evs.push(ev(beat(b), k, 0.9, true, 0));
        evs.push(ev(beat(b + 6.0), k, 0.0, false, 0));
    }
    progression(&mut evs, 100.0, true, false);
    melody(
        &mut evs,
        100.0,
        &[
            (4.0, 6.0, 76),
            (12.0, 4.0, 77),
            (20.0, 4.0, 74),
            (26.0, 8.0, 76),
        ],
    );
    let total = beat(132.0) + 14.0;
    let mut log = String::new();
    let mut asked = false;
    let mut turned = false;
    let mut loaded = false;
    let (l, r) = audition::render_with(&mut f, &s, total, &evs, true, |t, s| {
        let b = t as f32 * BPM / 60.0;
        if !asked && b >= 2.0 {
            sset(s, scope::BOUNCE_REQ, 1.0);
            asked = true;
        }
        four_t::bounce::service(s, &h);
        if !turned && sget(s, scope::BOUNCE_STATE) == four_t::bounce::ST_DONE {
            turned = true;
            log.push_str(&format!(
                "bounce done at beat {b:.2}: {}\n",
                s.status.lock().unwrap()
            ));
            // The loader's part: decode the bounce for track 4.
            if let Ok(a) = four_t::loader::load_track(s, 3) {
                loaded = a.is_some();
                h.put(3, a);
            }
            // The freed tracks get new parts.
            set(
                s,
                &[
                    (tp(0, T_SOURCE), SRC_CHOIR as f32),
                    (tp(0, T_VARIANT), 2.0), // Ghost Choir
                    (tp(0, T_ATTACK), 2500.0),
                    (tp(0, T_RELEASE), 5000.0),
                    (tp(0, T_SEND_A), 60.0),
                    (tp(0, T_KEY_LO), 48.0),
                    (tp(0, T_KEY_HI), 71.0),
                    (tp(0, T_MUTE), 0.0),
                    (tp(0, T_ARM), 1.0),
                    (tp(0, T_FADER), -12.0),
                    (tp(0, T_PAN), -20.0),
                    (tp(1, T_SOURCE), SRC_METAL as f32),
                    (tp(1, T_VARIANT), 5.0), // Struck Gong
                    (tp(1, T_DARKNESS), 55.0),
                    (tp(1, T_LENGTH), 75.0),
                    (tp(1, T_SEND_A), 60.0),
                    (tp(1, T_KEY_LO), 0.0),
                    (tp(1, T_KEY_HI), 47.0),
                    (tp(1, T_MUTE), 0.0),
                    (tp(1, T_ARM), 0.0),
                    (tp(1, T_FADER), -10.0),
                    (tp(2, T_ARM), 1.0),
                ],
            );
        }
        // The gong joins for the last walk.
        if b >= 99.5 {
            s.set(tp(1, T_ARM), 1.0);
            s.set(tp(0, T_ARM), 0.0);
        }
        // The fall: the loop and the choir fade, the reverb grows.
        if b >= 116.0 {
            let k = ((b - 116.0) / 16.0).clamp(0.0, 1.0);
            s.set(tp(3, T_FADER), -6.0 - 40.0 * k);
            s.set(REV_DECAY, 9000.0 + 21000.0 * k);
            s.set(REV_SHIMMER, 60.0 * k);
        }
    });
    log.push_str(&format!(
        "bounce on track 4: {} ({} characters), loaded: {loaded}\n",
        !s.string(STR_BOUNCE + 3).is_empty(),
        s.string(STR_BOUNCE + 3).len()
    ));
    (l, r, log)
}

fn main() {
    let dir = std::env::args().nth(1).expect("OUT_DIR");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let mut levels = String::new();
    let results: Vec<(usize, Vec<f32>, Vec<f32>)> = std::thread::scope(|sc| {
        let hs: Vec<_> = PACK
            .iter()
            .enumerate()
            .map(|(i, n)| {
                sc.spawn(move || {
                    let (l, r) = render_preset(n);
                    (i, l, r)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (i, mut l, mut r) in results {
        let file = format!("{:02}-{}.wav", i + 1, stem(PACK[i]));
        let (lufs, peak) = level(&mut l, &mut r);
        levels.push_str(&format!(
            "{file:34} {:24} {lufs:6.1} LUFS  peak {peak:5.1} dBFS\n",
            PACK[i]
        ));
        save(&dir, &file, l, r);
    }
    let (mut l, mut r, log) = song();
    let (lufs, peak) = level(&mut l, &mut r);
    let secs = l.len() as f32 / SR;
    levels.push_str(&format!(
        "{:34} {:24} {lufs:6.1} LUFS  peak {peak:5.1} dBFS  {secs:.0} s\n",
        "demo-song.wav", "(demo song)"
    ));
    save(&dir, "demo-song.wav", l, r);
    std::fs::write(format!("{dir}/levels.txt"), &levels).unwrap();
    print!("{levels}{log}");
}
