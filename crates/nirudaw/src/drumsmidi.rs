//! 1.5.2 drums: DRUMS TO MIDI. The hits of a kick, snare or tom close
//! mic become notes for NIRUDRUMS (General MIDI keys), with velocity, so
//! a sample can be layered under each hit or replace it.
//!
//! Everything here is pure (the dialog in `ui/cliptools.rs` previews
//! every setting at once and sends one `Op::Batch`).
//!
//! **Hits.** A 1 ms peak envelope of the whole sound and of the sound
//! above 1.2 kHz (the stick); a hit is where either jumps over the
//! loudest of the 20 ms before it (3 dB at SENSITIVITY 50 %), so a
//! ringing tom tail never fires again while a new stroke over it does,
//! even out of phase with the tail. Hits closer than MIN GAP to the one
//! before are one hit (the retrigger hold). Anything quieter than the
//! noise floor plus 10 dB, or than the track's loud hits minus 39 dB (at
//! 50 %; 24 dB at 0 %, 54 dB at 100 %), is left out.
//!
//! **Timing.** Each hit is placed on the sample where the attack leaves
//! the sound before it: the first sample louder than three times the
//! loudest sample of the 20 ms before (or 1 % of the hit's peak,
//! whichever is higher). Over a loud tail the same is done above 1.2 kHz,
//! where a tom's ring is quiet and the stick is not. NIRUDRUMS starts a
//! sample at its note (its 25 ms look-ahead is reported to the host,
//! which delays the other tracks to match), so the note goes on that
//! sample: `OFFSET_MS` is 0. Synthetic hits land within a sample.
//!
//! **Bleed.** With the other close mics of the kit (the tracks named
//! kick, snare or tom whose clips cover the same time), a hit is held
//! back when another mic has its own hit at the same moment (5 ms before
//! to 2 ms after) and that hit is louder there, each measured against its
//! own mic's loud hits, by more than BLEED's margin (8 dB at 50 %, 14 dB
//! at 0 %, 2 dB at 100 %; BLEED 0 never holds back). A kick's leak at
//! -12 dB in the snare mic is 12 dB down there and 0 dB in the kick mic:
//! held back. A snare hit with the kick is about 0 dB in both: kept. The
//! spectral check: how much of the other mic leaks into this one is
//! measured per band (whole, below 150 Hz, above 1.2 kHz) from the
//! recording itself (the quiet quarter of the other mic's loud hits; a
//! band whose leak varies by 4 dB or more is not used), and a hit that
//! stands 10 dB clear of that leak in any band is kept (a ghost note's
//! wires over the kick). Levels are what the sound rises by (the peak
//! after less the peak of the 10 ms before), so a mic's own ringing tail
//! does not count. Overheads and room mics are never used.
//!
//! **Velocity.** The peak of the first 10 ms against the track's loud
//! hits (the 95th percentile): linear in dB over DYNAMICS, 0 dB = 127,
//! DYNAMICS below = 1. A ghost note 18 dB down reads about 51 at 30 dB.

/// Where a note goes after the attack found (ms): NIRUDRUMS plays a
/// sample's attack at its note.
pub const OFFSET_MS: f64 = 0.0;

/// A drum piece and its key in NIRUDRUMS' General MIDI map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Kick,
    Snare,
    Tom1,
    Tom2,
    Tom3,
    Tom4,
}

/// The pieces as the dialog names them (`Piece::index`).
pub const PIECES: [&str; 6] = [
    "KICK (36)",
    "SNARE (38)",
    "TOM 1 HIGH (48)",
    "TOM 2 (45)",
    "TOM 3 (43)",
    "TOM 4 FLOOR (41)",
];

impl Piece {
    pub const ALL: [Piece; 6] = [
        Piece::Kick,
        Piece::Snare,
        Piece::Tom1,
        Piece::Tom2,
        Piece::Tom3,
        Piece::Tom4,
    ];
    pub fn of(i: usize) -> Piece {
        Piece::ALL[i.min(5)]
    }
    pub fn index(self) -> usize {
        Piece::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
    /// The General MIDI key (NIRUDRUMS' default map).
    pub fn key(self) -> u8 {
        match self {
            Piece::Kick => 36,
            Piece::Snare => 38,
            Piece::Tom1 => 48,
            Piece::Tom2 => 45,
            Piece::Tom3 => 43,
            Piece::Tom4 => 41,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Piece::Kick => "kick",
            Piece::Snare => "snare",
            Piece::Tom1 => "tom 1",
            Piece::Tom2 => "tom 2",
            Piece::Tom3 => "tom 3",
            Piece::Tom4 => "tom 4",
        }
    }
    /// MIN GAP's default (ms): a double kick at 16ths, 200 BPM, is 75 ms
    /// apart; a snare drag or a flam's grace note 20 ms.
    pub fn gap_ms(self) -> f32 {
        match self {
            Piece::Kick => 40.0,
            Piece::Snare => 20.0,
            _ => 30.0,
        }
    }
}

fn words(name: &str) -> Vec<String> {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

/// The piece a track's name says (KICK IN, SNARE TOP, TOM 2, FLOOR ...).
pub fn piece_of_name(name: &str) -> Option<Piece> {
    let w = words(name);
    let has = |k: &[&str]| {
        w.iter()
            .any(|x| k.iter().any(|k| x == k || x.starts_with(k)))
    };
    if room_name(name) {
        return None;
    }
    if has(&["kick", "kik", "bd", "bassdrum"]) || (has(&["bass"]) && has(&["drum"])) {
        return Some(Piece::Kick);
    }
    if has(&["snare", "snr", "sd"]) {
        return Some(Piece::Snare);
    }
    if has(&["floor", "ft"]) {
        return Some(Piece::Tom4);
    }
    if has(&["tom", "rack"]) {
        let joined = name.to_lowercase();
        let num = joined
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .ok();
        return Some(match num {
            Some(1) => Piece::Tom1,
            Some(2) => Piece::Tom2,
            Some(3) => Piece::Tom3,
            Some(n) if n >= 4 => Piece::Tom4,
            _ if has(&["hi", "high"]) => Piece::Tom1,
            _ if has(&["mid"]) => Piece::Tom2,
            _ if has(&["low", "lo"]) => Piece::Tom3,
            _ => Piece::Tom1,
        });
    }
    None
}

/// Overheads, room and ambience mics (they hold the whole kit).
pub fn room_name(name: &str) -> bool {
    let w = words(name);
    w.iter().any(|x| {
        [
            "oh",
            "ohs",
            "overhead",
            "overheads",
            "room",
            "amb",
            "ambience",
            "hat",
            "hats",
            "hh",
            "cym",
            "ride",
            "crash",
            "mono",
            "trash",
        ]
        .contains(&x.as_str())
    })
}

// ---------------------------------------------------------------- filters

/// A 2-pole RBJ filter run once over a whole signal.
fn biquad(x: &[f32], rate: u32, hz: f32, high: bool) -> Vec<f32> {
    let w = std::f64::consts::TAU * hz as f64 / rate.max(1) as f64;
    let (s, c) = w.sin_cos();
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let a = s / (2.0 * q);
    let (b0, b1, b2) = if high {
        ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0)
    } else {
        ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0)
    };
    let (a0, a1, a2) = (1.0 + a, -2.0 * c, 1.0 - a);
    let (b0, b1, b2, a1, a2) = (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0, 0.0, 0.0);
    x.iter()
        .map(|v| {
            let v = *v as f64;
            let y = b0 * v + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = v;
            y2 = y1;
            y1 = y;
            y as f32
        })
        .collect()
}

/// The bands a hit is compared in: the whole sound, below 150 Hz (the
/// kick, the toms' body) and above 1.2 kHz (snare wires, sticks).
pub struct Bands {
    pub full: Vec<f32>,
    pub low: Vec<f32>,
    pub high: Vec<f32>,
}

impl Bands {
    pub fn of(x: &[f32], rate: u32) -> Bands {
        Bands {
            full: x.to_vec(),
            low: biquad(&biquad(x, rate, 150.0, false), rate, 150.0, false),
            high: biquad(&biquad(x, rate, 1200.0, true), rate, 1200.0, true),
        }
    }
    /// The level (dB) each band rises by at sample `t`: the peak from
    /// 0.5 ms before it to 12 ms after, less the peak of the 10 ms before
    /// (what was still ringing there, a kick's tail under a snare's leak,
    /// is not the new sound).
    pub fn level(&self, t: u64, rate: u32) -> [f32; 3] {
        let ms = rate.max(1000) as usize / 1000;
        let a = (t as usize).saturating_sub(ms / 2);
        let pk = |s: &[f32], a: usize, b: usize| {
            let b = b.min(s.len());
            if a < b {
                s[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()))
            } else {
                0.0
            }
        };
        let lv = |s: &[f32]| {
            let now = pk(s, a, t as usize + 12 * ms);
            let before = pk(s, a.saturating_sub(10 * ms), a);
            db((now - before).max(now * 0.05))
        };
        [lv(&self.full), lv(&self.low), lv(&self.high)]
    }
}

fn db(v: f32) -> f32 {
    20.0 * v.max(1e-9).log10()
}

// ------------------------------------------------------------------- hits

/// DRUMS TO MIDI's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// 0..1: how quiet a hit may be (and how small a jump counts).
    pub sens: f32,
    /// 0..1: how hard bleed is held back (0: never).
    pub bleed: f32,
    /// The retrigger hold (ms).
    pub gap_ms: f32,
    /// The velocity range (dB below the loud hits that reads 1).
    pub dyn_db: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            sens: 0.5,
            bleed: 0.5,
            gap_ms: 30.0,
            dyn_db: 30.0,
        }
    }
}

/// A hit: its attack (a sample of the sound), its peak (dB), the
/// velocity and whether it is held back as bleed (from mic `from`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub at: u64,
    pub db: f32,
    pub vel: u8,
    pub bleed: Option<usize>,
    /// The user's choice: Some(true) kept, Some(false) left out.
    pub user: Option<bool>,
}

impl Hit {
    /// Whether it becomes a note.
    pub fn kept(&self) -> bool {
        self.user.unwrap_or(self.bleed.is_none())
    }
}

/// The 1 ms peak envelope.
fn envelope(x: &[f32], ms: usize) -> Vec<f32> {
    x.chunks(ms.max(1))
        .map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs())))
        .collect()
}

fn percentile(v: &[f32], q: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() - 1) as f32 * q.clamp(0.0, 1.0)).round() as usize]
}

/// The attack sample of a hit found near `approx`: the first sample that
/// leaves the sound before it (three times the loudest sample of the
/// 20 ms before, or 1 % of the hit's peak). None: nothing stands out.
pub fn onset(x: &[f32], hi: Option<&[f32]>, approx: usize, rate: u32) -> Option<(u64, f32)> {
    let ms = (rate as usize / 1000).max(1);
    let n = x.len();
    if n == 0 {
        return None;
    }
    let a = approx.saturating_sub(5 * ms).min(n - 1);
    let b = (approx + 10 * ms).min(n);
    let pk = x[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if pk <= 1e-7 {
        return None;
    }
    // Where `s` leaves the 20 ms before the window: the first sample
    // over three times its loudest (or 1 % of the peak). None when the
    // sound before is too loud for that (a ringing tail).
    let leave = |s: &[f32]| -> Option<usize> {
        let pk = s[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let f0 = a.saturating_sub(20 * ms);
        let floor = s[f0..a].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if pk <= 1e-7 || 3.0 * floor >= 0.5 * pk {
            return None;
        }
        let th = (3.0 * floor).max(0.01 * pk);
        (a..b).find(|k| s[*k].abs() > th)
    };
    if let Some(s) = leave(x) {
        return Some((s as u64, pk));
    }
    // Over a tail (a tom struck again while it rings): the stick's
    // attack above 1.2 kHz, where the tail is quiet.
    if let Some(s) = hi.filter(|h| h.len() == n).and_then(leave) {
        return Some((s as u64, pk));
    }
    // Else half way from the tail to the new peak, which a stroke
    // passes in its first samples.
    let f0 = a.saturating_sub(20 * ms);
    let floor = x[f0..a].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let th = floor + 0.5 * (pk - floor).max(0.0);
    let s = (a..b).find(|k| x[*k].abs() > th)?;
    Some((s as u64, pk))
}

/// The hits of `x` (attack samples and peaks), before velocity and bleed.
pub fn candidates(
    x: &[f32],
    hi: Option<&[f32]>,
    rate: u32,
    sens: f32,
    gap_ms: f32,
) -> Vec<(u64, f32)> {
    let ms = (rate as usize / 1000).max(1);
    let env = envelope(x, ms);
    let nb = env.len();
    if nb < 3 {
        return Vec::new();
    }
    let sens = sens.clamp(0.0, 1.0);
    let ratio = 10f32.powf((6.0 - 6.0 * sens) / 20.0);
    // Coarse hits first: loud enough and a jump over the 20 ms before.
    let jumps = |env: &[f32], floor: f32| -> Vec<usize> {
        let mut v = Vec::new();
        let mut j = 1;
        while j < nb {
            let lo = j.saturating_sub(20);
            let before = env[lo..j].iter().copied().fold(0.0f32, f32::max);
            let after = env[j..(j + 4).min(nb)]
                .iter()
                .copied()
                .fold(0.0f32, f32::max);
            if after >= floor && after >= before * ratio && env[j] > before {
                v.push(j);
                j += 4;
            } else {
                j += 1;
            }
        }
        v
    };
    let noise = percentile(&env, 0.1) * 10f32.powf(10.0 / 20.0);
    let mut rough = jumps(&env, noise.max(1e-6));
    // The stick's attack above 1.2 kHz too: a stroke on a ringing tom can
    // meet its tail out of phase, the whole sound hardly rising.
    if let Some(h) = hi.filter(|h| h.len() == x.len()) {
        let eh = envelope(h, ms);
        let nh = percentile(&eh, 0.1) * 10f32.powf(10.0 / 20.0);
        rough.extend(jumps(&eh, nh.max(1e-7)));
        rough.sort_unstable();
        rough.dedup_by(|b, a| *b < *a + 4);
    }
    let peaks: Vec<f32> = rough
        .iter()
        .map(|j| {
            env[*j..(*j + 10).min(nb)]
                .iter()
                .copied()
                .fold(0.0f32, f32::max)
        })
        .collect();
    let top = percentile(&peaks, 0.9);
    if top <= 1e-6 {
        return Vec::new();
    }
    let floor = (top * 10f32.powf(-(24.0 + 30.0 * sens) / 20.0)).max(noise);
    let gap = (gap_ms.max(1.0) as f64 * rate as f64 / 1000.0) as u64;
    let mut out: Vec<(u64, f32)> = Vec::new();
    for (j, p) in rough.iter().zip(&peaks) {
        if *p < floor {
            continue;
        }
        let Some((at, pk)) = onset(x, hi, j * ms, rate) else {
            continue;
        };
        match out.last_mut() {
            // The retrigger hold: one hit (the louder start kept).
            Some(l) if at < l.0 + gap => {
                if pk > l.1 && at <= l.0 + gap / 4 {
                    l.1 = pk;
                }
            }
            _ => out.push((at, pk)),
        }
    }
    out
}

/// Another close mic of the kit: its own hits and how much of it leaks
/// into the mic being converted (dB per band; None: not measured).
pub struct Mic {
    pub hits: Vec<(u64, [f32; 3])>,
    /// Its loud hits' level (dB, the 90th percentile).
    pub top: f32,
    pub leak: [Option<f32>; 3],
}

/// What does not change with the settings: the mic's bands and the other
/// mics (measured once, on the worker).
pub struct Prep {
    pub rate: u32,
    pub bands: Bands,
    pub mics: Vec<Mic>,
}

/// Measure `main` and the other close mics `others` (the same frames).
pub fn prepare(main: &[f32], others: &[Vec<f32>], rate: u32) -> Prep {
    let bands = Bands::of(main, rate);
    let mics = others
        .iter()
        .map(|o| {
            let ob = Bands::of(o, rate);
            let cand = candidates(o, Some(&ob.high), rate, 0.5, 25.0);
            let top = percentile(&cand.iter().map(|c| db(c.1)).collect::<Vec<_>>(), 0.9);
            let hits: Vec<(u64, [f32; 3])> = cand
                .into_iter()
                .map(|(t, _)| (t, ob.level(t, rate)))
                .collect();
            let loud: Vec<&(u64, [f32; 3])> = hits.iter().filter(|h| h.1[0] >= top - 6.0).collect();
            let mut leak = [None; 3];
            for (b, l) in leak.iter_mut().enumerate() {
                // The quiet end: where this mic's own piece sounds at the
                // same moment the difference is larger, never smaller.
                let d: Vec<f32> = loud
                    .iter()
                    .map(|h| bands.level(h.0, rate)[b] - h.1[b])
                    .collect();
                // A band where it varies a lot (the leak lost in the noise
                // or in this mic's own ringing) tells nothing.
                let (q1, q2) = (percentile(&d, 0.25), percentile(&d, 0.5));
                *l = (d.len() >= 3 && q2 - q1 < 4.0).then_some(q1);
            }
            Mic { hits, top, leak }
        })
        .collect();
    Prep { rate, bands, mics }
}

/// The hits with velocity and bleed marked, from the settings.
pub fn find(p: &Prep, s: &Settings) -> Vec<Hit> {
    let rate = p.rate;
    let cand = candidates(&p.bands.full, Some(&p.bands.high), rate, s.sens, s.gap_ms);
    let ms = rate.max(1000) as i64 / 1000;
    let margin = 14.0 - 12.0 * s.bleed.clamp(0.0, 1.0);
    let here: Vec<[f32; 3]> = cand.iter().map(|(t, _)| p.bands.level(*t, rate)).collect();
    // The loud hits' peak (a tom struck again rises less than it peaks).
    let top = percentile(&cand.iter().map(|c| db(c.1)).collect::<Vec<_>>(), 0.9);
    let mut hits: Vec<Hit> = cand
        .iter()
        .zip(&here)
        .map(|((at, pk), here)| {
            let mut bleed = None;
            if s.bleed > 0.0 {
                for (k, m) in p.mics.iter().enumerate() {
                    let t = *at as i64;
                    let Some(h) = m
                        .hits
                        .iter()
                        .filter(|h| (h.0 as i64) >= t - 5 * ms && (h.0 as i64) <= t + 2 * ms)
                        .max_by(|a, b| a.1[0].total_cmp(&b.1[0]))
                    else {
                        continue;
                    };
                    // Each against its own mic's loud hits: louder there.
                    let mine = here[0] - top;
                    let theirs = h.1[0] - m.top;
                    if theirs - mine <= margin {
                        continue;
                    }
                    // Unless it stands clear of that hit's measured leak
                    // in a band (a ghost note's wires over the kick).
                    let clear = (0..3).any(|b| {
                        m.leak[b].is_some_and(|l| here[b] > h.1[b] + l + 6.0 + margin / 2.0)
                    });
                    if !clear {
                        bleed = Some(k);
                        break;
                    }
                }
            }
            Hit {
                at: *at,
                db: db(*pk),
                vel: 0,
                bleed,
                user: None,
            }
        })
        .collect();
    let top = top_of(&hits);
    for h in hits.iter_mut() {
        h.vel = velocity(h.db, top, s.dyn_db);
    }
    hits
}

/// The level velocity is read against: the 95th percentile of the
/// peaks of the hits that are not bleed.
pub fn top_of(h: &[Hit]) -> f32 {
    let kept: Vec<f32> = h
        .iter()
        .filter(|h| h.bleed.is_none())
        .map(|h| h.db)
        .collect();
    if kept.is_empty() {
        0.0
    } else {
        percentile(&kept, 0.95)
    }
}

/// The hits found with the user's marks laid over them: a mark within
/// 3 ms of a hit sets whether it is kept; a kept mark where nothing was
/// found is a hit of its own.
pub fn merge(mut found: Vec<Hit>, user: &[Hit], rate: u32) -> Vec<Hit> {
    let tol = (rate as u64 * 3 / 1000).max(1);
    for u in user {
        match found.iter_mut().find(|h| h.at.abs_diff(u.at) <= tol) {
            Some(h) => h.user = u.user,
            None if u.user == Some(true) => found.push(*u),
            None => {}
        }
    }
    found.sort_by_key(|h| h.at);
    found
}

/// Velocity from a hit's peak (dB) against the loud hits' `top` (dB):
/// linear in dB over `range`, 0 dB = 127, `range` down = 1.
pub fn velocity(db: f32, top: f32, range: f32) -> u8 {
    let r = range.max(1.0);
    let t = ((db - top + r) / r).clamp(0.0, 1.0);
    (1.0 + 126.0 * t).round() as u8
}

/// A hit the user adds by a click near `at`: the attack found around it
/// (within 15 ms), with its velocity against `top`.
pub fn added(p: &Prep, at: u64, s: &Settings, top: f32) -> Hit {
    let rate = p.rate;
    let ms = (rate as usize / 1000).max(1);
    let x = &p.bands.full;
    let a = (at as usize)
        .saturating_sub(15 * ms)
        .min(x.len().saturating_sub(1));
    let (t, pk) = onset(x, Some(&p.bands.high), a + 5 * ms, rate).unwrap_or((at, 0.0));
    Hit {
        at: t,
        db: db(pk),
        vel: velocity(db(pk), top, s.dyn_db),
        bleed: None,
        user: Some(true),
    }
}

/// The piece a mic sounds like when its name says nothing: the share of
/// its hits' level below 150 Hz and above 1.2 kHz.
pub fn piece_of_sound(p: &Prep) -> Piece {
    let hits = candidates(&p.bands.full, Some(&p.bands.high), p.rate, 0.5, 30.0);
    let top = percentile(&hits.iter().map(|h| h.1).collect::<Vec<_>>(), 0.9);
    let loud: Vec<&(u64, f32)> = hits.iter().filter(|h| h.1 >= top * 0.5).collect();
    if loud.is_empty() {
        return Piece::Snare;
    }
    let mut lo = 0.0;
    let mut hi = 0.0;
    for (t, _) in &loud {
        let l = p.bands.level(*t, p.rate);
        lo += l[1] - l[0];
        hi += l[2] - l[0];
    }
    let n = loud.len() as f32;
    let (lo, hi) = (lo / n, hi / n);
    if lo > -1.5 {
        Piece::Kick
    } else if hi > -12.0 {
        Piece::Snare
    } else {
        Piece::Tom2
    }
}

/// Synthetic drums for the tests (here and in the dialog's).
#[cfg(test)]
pub(crate) mod synth {
    pub const RATE: u32 = 48_000;

    /// A tiny deterministic noise.
    pub fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
        let mut s = seed.wrapping_mul(2_654_435_761).max(1);
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                amp * ((s as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect()
    }

    /// A kick: a falling sine (70 to 45 Hz) with a 2 ms click.
    pub fn kick(x: &mut [f32], at: usize, amp: f32) {
        let mut ph = 0.0f32;
        for k in 0..(RATE as usize) {
            if at + k >= x.len() {
                break;
            }
            let t = k as f32 / RATE as f32;
            let hz = 45.0 + 25.0 * (-t * 30.0).exp();
            ph += hz / RATE as f32;
            let click = if k < 96 {
                0.3 * (1.0 - k as f32 / 96.0) * if k % 2 == 0 { 1.0 } else { -1.0 }
            } else {
                0.0
            };
            x[at + k] += amp * ((-t * 9.0).exp() * (ph * std::f32::consts::TAU).sin() + click);
        }
    }

    /// A snare: a 190 Hz body and a noise of wires.
    pub fn snare(x: &mut [f32], at: usize, amp: f32, seed: u32) {
        let n = RATE as usize / 2;
        let w = noise(n, 1.0, seed);
        for k in 0..n {
            if at + k >= x.len() {
                break;
            }
            let t = k as f32 / RATE as f32;
            x[at + k] += amp
                * (0.6 * (-t * 40.0).exp() * (t * 190.0 * std::f32::consts::TAU).sin()
                    + 0.5 * (-t * 25.0).exp() * w[k]);
        }
    }

    /// A tom: a stick click and a long ringing sine (struck again, the
    /// new stroke rings on top of the old one).
    pub fn tom(x: &mut [f32], at: usize, amp: f32, hz: f32) {
        for k in 0..(RATE as usize) {
            if at + k >= x.len() {
                break;
            }
            let t = k as f32 / RATE as f32;
            let click = if k < 48 {
                0.15 * (1.0 - k as f32 / 48.0) * if k % 2 == 0 { 1.0 } else { -1.0 }
            } else {
                0.0
            };
            x[at + k] += amp * ((-t * 4.0).exp() * (t * hz * std::f32::consts::TAU).sin() + click);
        }
    }

    pub struct Kit {
        pub kick_mic: Vec<f32>,
        pub snare_mic: Vec<f32>,
        pub tom_mic: Vec<f32>,
        pub kicks: Vec<usize>,
        pub snares: Vec<usize>,
        pub ghosts: Vec<usize>,
        pub toms: Vec<usize>,
    }

    /// Eight bars of a beat at 100 BPM with ghost notes, a tom fill and
    /// bleed: the kick at -12 dB in the snare mic and -14 dB in the tom
    /// mic, the snare at -20 dB in the kick mic and -12 dB in the tom.
    pub fn kit() -> Kit {
        let beat = RATE as usize * 60 / 100;
        let n = beat * 34;
        let mut km = noise(n, 0.0005, 1);
        let mut sm = noise(n, 0.0005, 2);
        let mut tm = noise(n, 0.0005, 3);
        let (mut kicks, mut snares, mut ghosts, mut toms) = (vec![], vec![], vec![], vec![]);
        let j = |i: usize| (i * 37 % 23) * 7; // a few samples of human
        for bar in 0..7 {
            let b0 = beat * (1 + bar * 4);
            for (k, at) in [b0, b0 + beat * 2 + beat / 2].into_iter().enumerate() {
                let at = at + j(bar * 2 + k);
                let a = 0.8 - 0.1 * k as f32;
                kick(&mut km, at, a);
                kick(&mut sm, at + 40, a * 0.25);
                kick(&mut tm, at + 60, a * 0.2);
                kicks.push(at);
            }
            for (k, at) in [b0 + beat, b0 + beat * 3].into_iter().enumerate() {
                let at = at + j(bar * 3 + k + 1);
                snare(&mut sm, at, 0.7, (bar * 2 + k) as u32 + 10);
                snare(&mut km, at + 30, 0.07, (bar * 2 + k) as u32 + 10);
                snare(&mut tm, at + 50, 0.17, (bar * 2 + k) as u32 + 10);
                snares.push(at);
            }
            // A ghost note 18 dB down, not with the kick.
            let g = b0 + beat * 3 + beat * 3 / 4 + j(bar);
            snare(&mut sm, g, 0.7 * 0.126, 99 + bar as u32);
            ghosts.push(g);
        }
        // A tom fill in the last bar: 16ths ringing into each other.
        let f0 = beat * 29;
        for i in 0..8 {
            let at = f0 + i * beat / 4 + j(i + 40);
            tom(&mut tm, at, 0.6, 110.0);
            tom(&mut sm, at + 50, 0.06, 110.0);
            toms.push(at);
        }
        Kit {
            kick_mic: km,
            snare_mic: sm,
            tom_mic: tm,
            kicks,
            snares,
            ghosts,
            toms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::synth::*;
    use super::*;

    /// Found hits against the truth: (recall, false hits, mean and max
    /// timing error in ms).
    fn score(found: &[u64], truth: &[usize]) -> (usize, usize, f64, f64) {
        let tol = RATE as i64 / 100; // 10 ms
        let mut hit = 0;
        let mut errs = Vec::new();
        for t in truth {
            if let Some(f) = found.iter().find(|f| (**f as i64 - *t as i64).abs() <= tol) {
                hit += 1;
                errs.push((*f as f64 - *t as f64).abs() * 1000.0 / RATE as f64);
            }
        }
        let false_hits = found
            .iter()
            .filter(|f| !truth.iter().any(|t| (**f as i64 - *t as i64).abs() <= tol))
            .count();
        let mean = errs.iter().sum::<f64>() / errs.len().max(1) as f64;
        let max = errs.iter().copied().fold(0.0, f64::max);
        (hit, false_hits, mean, max)
    }

    fn kept(h: &[Hit]) -> Vec<u64> {
        h.iter().filter(|h| h.kept()).map(|h| h.at).collect()
    }

    #[test]
    fn the_snare_mic_keeps_its_hits_and_ghosts_and_holds_back_the_kick() {
        let k = kit();
        let p = prepare(&k.snare_mic, &[k.kick_mic.clone(), k.tom_mic.clone()], RATE);
        let s = Settings {
            gap_ms: Piece::Snare.gap_ms(),
            ..Settings::default()
        };
        let h = find(&p, &s);
        let found = kept(&h);
        let mut truth = k.snares.clone();
        truth.extend(&k.ghosts);
        let (got, false_hits, mean, max) = score(&found, &truth);
        eprintln!(
            "snare: {got}/{} found, {false_hits} false, timing mean {mean:.3} ms max {max:.3} ms, {} held back",
            truth.len(),
            h.iter().filter(|x| x.bleed.is_some()).count()
        );
        assert_eq!(got, truth.len(), "every snare and ghost note");
        assert_eq!(false_hits, 0, "no kick or tom bleed kept");
        assert!(max < 0.5, "sub-ms: {max} ms");
        // Ghost notes are softer than the backbeat.
        let vel = |t: usize| {
            h.iter()
                .find(|x| (x.at as i64 - t as i64).abs() < 480)
                .map(|x| x.vel)
                .unwrap()
        };
        let g = vel(k.ghosts[0]);
        let b = vel(k.snares[0]);
        eprintln!("velocity: backbeat {b}, ghost {g}");
        assert!(g + 40 < b && g > 20, "ghost {g} backbeat {b}");
    }

    #[test]
    fn the_kick_and_the_toms_each_get_their_own_hits() {
        let k = kit();
        let p = prepare(&k.kick_mic, &[k.snare_mic.clone(), k.tom_mic.clone()], RATE);
        let s = Settings {
            gap_ms: Piece::Kick.gap_ms(),
            ..Settings::default()
        };
        let kh = find(&p, &s);
        let (got, false_hits, mean, max) = score(&kept(&kh), &k.kicks);
        eprintln!(
            "kick: {got}/{} found, {false_hits} false, mean {mean:.3} ms max {max:.3} ms",
            k.kicks.len()
        );
        assert_eq!((got, false_hits), (k.kicks.len(), 0));
        assert!(max < 0.5, "{max}");
        let p = prepare(&k.tom_mic, &[k.kick_mic.clone(), k.snare_mic.clone()], RATE);
        let s = Settings {
            gap_ms: Piece::Tom2.gap_ms(),
            ..Settings::default()
        };
        let th = find(&p, &s);
        let (got, false_hits, mean, max) = score(&kept(&th), &k.toms);
        eprintln!(
            "tom: {got}/{} found, {false_hits} false, mean {mean:.3} ms max {max:.3} ms",
            k.toms.len()
        );
        assert_eq!(
            (got, false_hits),
            (k.toms.len(), 0),
            "the fill, no tails, no bleed"
        );
        assert!(max < 0.5, "{max}");
    }

    #[test]
    fn without_the_other_mics_bleed_is_kept_and_bleed_off_keeps_all() {
        let k = kit();
        // Alone, the kick's -12 dB leak looks like a quiet snare hit.
        let p = prepare(&k.snare_mic, &[], RATE);
        let alone = kept(&find(&p, &Settings::default()));
        let (_, false_alone, _, _) = score(&alone, &[k.snares.clone(), k.ghosts.clone()].concat());
        assert!(false_alone > 0, "the leak is found without the kick mic");
        // BLEED 0 with the mics: the same as alone.
        let p = prepare(&k.snare_mic, std::slice::from_ref(&k.kick_mic), RATE);
        let off = kept(&find(
            &p,
            &Settings {
                bleed: 0.0,
                ..Settings::default()
            },
        ));
        assert_eq!(off.len(), alone.len());
    }

    #[test]
    fn a_snare_hit_with_the_kick_is_kept() {
        // The kick and the snare together on every beat: none is bleed.
        let beat = RATE as usize / 2;
        let n = beat * 10;
        let mut km = noise(n, 0.0005, 5);
        let mut sm = noise(n, 0.0005, 6);
        let mut truth = vec![];
        for i in 1..9 {
            let at = i * beat;
            kick(&mut km, at, 0.8);
            kick(&mut sm, at + 40, 0.2);
            if i % 2 == 0 {
                snare(&mut sm, at + 3, 0.7, i as u32);
                snare(&mut km, at + 33, 0.07, i as u32);
                truth.push(at + 3);
            }
        }
        let p = prepare(&sm, &[km], RATE);
        let (got, false_hits, _, _) = score(&kept(&find(&p, &Settings::default())), &truth);
        assert_eq!((got, false_hits), (truth.len(), 0));
    }

    #[test]
    fn velocity_follows_the_level_and_names_give_the_piece() {
        let mut last = 0;
        for d in [-40.0, -30.0, -20.0, -10.0, -3.0, 0.0, 3.0] {
            let v = velocity(d, 0.0, 30.0);
            assert!(v >= last, "{d}: {v}");
            last = v;
        }
        assert_eq!(velocity(0.0, 0.0, 30.0), 127);
        assert_eq!(velocity(-30.0, 0.0, 30.0), 1);
        // Hits of rising level get rising velocities.
        let mut x = noise(RATE as usize * 4, 0.0005, 9);
        let levels = [0.1f32, 0.2, 0.35, 0.5, 0.7, 0.9];
        for (i, a) in levels.iter().enumerate() {
            snare(
                &mut x,
                RATE as usize / 4 + i * RATE as usize / 2,
                *a,
                i as u32,
            );
        }
        let h = find(&prepare(&x, &[], RATE), &Settings::default());
        assert_eq!(h.len(), levels.len());
        assert!(h.windows(2).all(|w| w[1].vel > w[0].vel), "{h:?}");
        for (n, p) in [
            ("KICK IN", Some(Piece::Kick)),
            ("Kick Out", Some(Piece::Kick)),
            ("BD", Some(Piece::Kick)),
            ("SNARE TOP", Some(Piece::Snare)),
            ("snr btm", Some(Piece::Snare)),
            ("TOM 1", Some(Piece::Tom1)),
            ("TOM2", Some(Piece::Tom2)),
            ("RACK TOM", Some(Piece::Tom1)),
            ("FLOOR", Some(Piece::Tom4)),
            ("FT", Some(Piece::Tom4)),
            ("OH L", None),
            ("ROOM", None),
            ("VOC", None),
        ] {
            assert_eq!(piece_of_name(n), p, "{n}");
        }
        let k = kit();
        assert_eq!(
            piece_of_sound(&prepare(&k.kick_mic, &[], RATE)),
            Piece::Kick
        );
        assert_eq!(
            piece_of_sound(&prepare(&k.snare_mic, &[], RATE)),
            Piece::Snare
        );
    }

    #[test]
    fn marks_skip_and_add_hits() {
        let k = kit();
        let p = prepare(&k.snare_mic, std::slice::from_ref(&k.kick_mic), RATE);
        let s = Settings::default();
        let h = find(&p, &s);
        let n = h.iter().filter(|x| x.kept()).count();
        // Skip the first kept hit, keep the first held back one, add one
        // in silence-free space (on a kick's leak at 2 ms off).
        let first = *h.iter().find(|x| x.kept()).unwrap();
        let held = *h.iter().find(|x| !x.kept()).unwrap();
        let mut skip = first;
        skip.user = Some(false);
        let mut keep = held;
        keep.at += 20;
        keep.user = Some(true);
        let add = added(&p, k.kicks[3] as u64 + 200, &s, top_of(&h));
        let m = merge(h, &[skip, keep, add], RATE);
        assert_eq!(
            m.iter().filter(|x| x.kept()).count(),
            n + 1,
            "-1 +1 +0 (the added one is the held-back leak)"
        );
        assert!(!m.iter().find(|x| x.at == first.at).unwrap().kept());
        assert!(m.iter().find(|x| x.at == held.at).unwrap().kept());
        // An added hit finds its attack: within a sample of the leak's.
        assert!(
            add.at.abs_diff(k.kicks[3] as u64 + 40) <= 2,
            "{} {}",
            add.at,
            k.kicks[3] + 40
        );
        assert!(m.windows(2).all(|w| w[0].at <= w[1].at));
    }

    /// A 3-minute track: the time it takes (printed for the report).
    #[test]
    fn three_minutes_of_drums_are_quick() {
        let k = kit();
        let reps = 3 * 60 * RATE as usize / k.snare_mic.len() + 1;
        let long = |v: &Vec<f32>| {
            v.iter()
                .copied()
                .cycle()
                .take(v.len() * reps)
                .collect::<Vec<f32>>()
        };
        let (s, km, tm) = (long(&k.snare_mic), long(&k.kick_mic), long(&k.tom_mic));
        let t = std::time::Instant::now();
        let p = prepare(&s, &[km, tm], RATE);
        let t1 = t.elapsed();
        let h = find(&p, &Settings::default());
        let t2 = t.elapsed() - t1;
        eprintln!(
            "3 min, 2 other mics: prepare {:.0} ms, find {:.0} ms, {} hits",
            t1.as_secs_f64() * 1000.0,
            t2.as_secs_f64() * 1000.0,
            h.len()
        );
        assert!(!h.is_empty());
    }
}
