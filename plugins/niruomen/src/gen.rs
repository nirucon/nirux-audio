//! The composer. Everything here is a pure function of the settings, the
//! seed and the time (in quarter notes from the song's start, or from
//! when a free clock started): the same seed plays the same music on
//! every pass, a locate lands in the middle of the same phrase, and the
//! editor can draw what is coming before it sounds.
//!
//! The music is built in cycles (a number of bars). A cycle has a
//! harmony (a chord on every chord step, moving by fourths, fifths and
//! steps, shaped by the degree weights) and a melody in phrases of about
//! four bars, each a slow walk through the scale with rests and held
//! notes. With Memory, a phrase or a whole harmony returns from earlier
//! (Vary changes it a little each time); with Lock every cycle is the
//! first one again.
use crate::params::*;
use niruaudio::music::{hash, unit, Scale};

pub const REST: i8 = i8::MIN;
pub const TIED: i8 = i8::MIN + 1;
pub const PHRASE_MAX: usize = 16;
pub const HARM_MAX: usize = 128;
pub const VOICES: usize = 5;
/// How far back a returning phrase or harmony may reach.
const DEPTH: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lane {
    pub on: bool,
    pub ch: u8,
    /// The step in quarter notes.
    pub step: f64,
    /// Note length against the step (1 = legato).
    pub len: f32,
    pub rest: f32,
    /// Velocity 0..1.
    pub vel: f32,
    pub oct: i32,
}

/// Notes held on the input (Follow Chord): pitch classes, lowest key
/// first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub n: u8,
    pub pcs: [u8; 8],
}

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub seed: u32,
    pub lock: bool,
    pub scale: Scale,
    /// A bar and a cycle in quarter notes.
    pub bar: f64,
    pub cycle: f64,
    /// The four lanes, then (DUNGEON) fanfare, double and drums; those
    /// three are off in OMEN.
    pub lanes: [Lane; ALL_LANES],
    /// DUNGEON mode: modal progressions for the harmony.
    pub dungeon: bool,
    pub voicing: usize,
    /// How often a fanfare may start, in quarter notes.
    pub fan_period: f64,
    pub fan_fig: usize,
    /// The double's intervals in semitones (0: none).
    pub dbl: [i32; 2],
    pub drm_fig: usize,
    pub drm_fill: f32,
    pub tie: f32,
    pub leap: f32,
    pub range: i32,
    pub memory: f32,
    pub vary: f32,
    pub weights: [f32; DEGREES],
    /// Notes in a chord (2..5).
    pub size: usize,
    pub change: f32,
    pub walk: usize,
    pub drone: usize,
    pub silence: f32,
    pub held: Held,
}

fn ix(v: f32) -> usize {
    v.round().max(0.0) as usize
}

impl Cfg {
    pub fn new(values: &[f32], bar: f64, root: Option<u8>, held: Held) -> Cfg {
        let mut lanes = [Lane {
            on: false,
            ch: 0,
            step: 4.0,
            len: 1.0,
            rest: 0.0,
            vel: 0.6,
            oct: 3,
        }; ALL_LANES];
        for (l, ln) in lanes.iter_mut().enumerate().take(LANES) {
            let g = |p: usize| values[lane(l, p)];
            *ln = Lane {
                on: g(L_ON) >= 0.5,
                ch: ix(g(L_CHANNEL)).min(15) as u8,
                step: RATE_BARS[ix(g(L_RATE)).min(RATE_BARS.len() - 1)] * bar,
                len: (g(L_LENGTH) / 100.0).clamp(0.05, 2.0),
                rest: (g(L_REST) / 100.0).clamp(0.0, 0.95),
                vel: (g(L_VELOCITY) / 100.0).clamp(0.0, 1.0),
                oct: ix(g(L_OCTAVE)).min(OCTAVES.len() - 1) as i32,
            };
        }
        let mut weights = [0.0; DEGREES];
        for (d, w) in weights.iter_mut().enumerate() {
            *w = (values[WEIGHT + d] / 100.0).clamp(0.0, 1.0);
        }
        let root = root.map(|r| r as usize).unwrap_or(ix(values[ROOT]) % 12);
        // DUNGEON's lanes (a state from before 1.21 has no values for
        // them: OMEN, the lanes off).
        let get = |i: usize, d: f32| values.get(i).copied().unwrap_or(d);
        let dungeon = ix(get(MODE, 0.0)) == MODE_DUNGEON;
        let chan = |i: usize| ix(get(i, 0.0)).min(15) as u8;
        let pct = |i: usize| (get(i, 0.0) / 100.0).clamp(0.0, 1.0);
        let mel = lanes[MELODY];
        lanes[FANFARE] = Lane {
            on: dungeon && get(FAN_ON, 0.0) >= 0.5,
            ch: chan(FAN_CH),
            step: FIG_CELL,
            len: 0.92,
            rest: pct(FAN_REST).min(0.95),
            vel: pct(FAN_VEL),
            oct: ix(get(FAN_OCT, 3.0)).min(OCTAVES.len() - 1) as i32,
        };
        lanes[DOUBLE] = Lane {
            on: dungeon && mel.on && get(DBL_ON, 0.0) >= 0.5,
            ch: chan(DBL_CH),
            vel: pct(DBL_VEL),
            ..mel
        };
        lanes[DRUMS] = Lane {
            on: dungeon && get(DRM_ON, 0.0) >= 0.5,
            ch: chan(DRM_CH),
            step: FIG_CELL,
            len: 1.8,
            rest: 0.0,
            vel: pct(DRM_VEL),
            oct: 0,
        };
        Cfg {
            seed: hash(ix(values[SEED]) as u32, 0x0e11) | 1,
            lock: values[LOCK] >= 0.5,
            scale: Scale::new(root, ix(values[SCALE])),
            bar,
            cycle: CYCLE_BARS[ix(values[CYCLE]).min(CYCLE_BARS.len() - 1)] as f64 * bar,
            lanes,
            tie: (values[TIE] / 100.0).clamp(0.0, 0.9),
            leap: (values[LEAP] / 100.0).clamp(0.0, 1.0),
            range: (ix(values[RANGE]).min(RANGES.len() - 1) + 3) as i32,
            memory: (values[MEMORY] / 100.0).clamp(0.0, 1.0),
            vary: (values[VARY] / 100.0).clamp(0.0, 1.0),
            weights,
            size: ix(values[SIZE]).min(SIZES.len() - 1) + 2,
            change: (values[CHANGE] / 100.0).clamp(0.0, 1.0),
            walk: ix(values[WALK]).min(WALKS.len() - 1),
            drone: ix(values[DRONE]).min(DRONES.len() - 1),
            silence: (values[SILENCE] / 100.0).clamp(0.0, 1.0),
            held,
            dungeon,
            voicing: ix(get(VOICING, 0.0)).min(VOICINGS.len() - 1),
            fan_period: FAN_RATE_BARS[ix(get(FAN_RATE, 2.0)).min(FAN_RATE_BARS.len() - 1)] * bar,
            fan_fig: ix(get(FAN_FIG, FAN_ANY as f32)).min(FAN_FIGS.len() - 1),
            dbl: DBL_SEMIS[ix(get(DBL_INT, 0.0)).min(DBL_SEMIS.len() - 1)],
            drm_fig: ix(get(DRM_FIG, 0.0)).min(DRM_FIGS.len() - 1),
            drm_fill: pct(DRM_FILL),
        }
    }

    fn len(&self) -> i32 {
        self.scale.len() as i32
    }

    fn weight(&self, d: i32) -> f32 {
        let k = d.rem_euclid(self.len()) as usize % DEGREES;
        self.weights[k]
    }

    /// The cycle a time is in (its number, which Lock keeps at 0) and
    /// where it starts.
    pub fn cycle_at(&self, t: f64) -> (u64, f64) {
        let n = (t / self.cycle + 1e-9).floor().max(0.0);
        (if self.lock { 0 } else { n as u64 }, n * self.cycle)
    }
}

fn key(tag: u64, a: u64, b: u64) -> u64 {
    tag << 56 ^ (a & 0xff_ffff) << 28 ^ (b & 0xfff_ffff)
}

fn steps_in(span: f64, step: f64) -> usize {
    ((span / step).round() as usize).max(1)
}

/// Pick by weight with a uniform `u`.
fn pick(ws: &[f32], u: f32) -> usize {
    let total: f32 = ws.iter().sum();
    if total <= 0.0 {
        return 0;
    }
    let mut x = u * total;
    for (i, w) in ws.iter().enumerate() {
        if x < *w {
            return i;
        }
        x -= w;
    }
    ws.len() - 1
}

/// Memo of the cycle's harmony for one process call or one picture.
pub struct Scratch {
    ck: Option<u64>,
    h: [i8; HARM_MAX],
    n: usize,
}

impl Default for Scratch {
    fn default() -> Self {
        Scratch {
            ck: None,
            h: [0; HARM_MAX],
            n: 1,
        }
    }
}

// ---- harmony

fn next_chord(c: &Cfg, prev: i8, u: f32) -> i8 {
    let len = c.len();
    let mut ws = [0.0f32; 12];
    for d in 0..len {
        if d == prev as i32 {
            continue;
        }
        let iv = (d - prev as i32).rem_euclid(len);
        let motion = if len >= 7 {
            match iv {
                3 | 4 => 2.0,
                2 | 5 => 1.4,
                _ => 1.0,
            }
        } else {
            1.0
        };
        ws[d as usize] = (0.05 + c.weight(d)) * motion;
    }
    pick(&ws[..len as usize], u) as i8
}

/// DUNGEON's progressions: four chords on scale degrees (0 the tonic),
/// the modal turns of the genre (i VI VII i, i iv i VII ...).
const PROGRESSIONS: [[i8; 4]; 8] = [
    [0, 5, 6, 0],
    [0, 3, 0, 6],
    [0, 6, 5, 6],
    [0, 5, 3, 4],
    [0, 3, 4, 0],
    [0, 6, 3, 0],
    [0, 5, 2, 6],
    [0, 0, 5, 6],
];

/// A progression by the degree weights (the degrees it visits).
fn pick_progression(c: &Cfg, u: f32) -> usize {
    let mut ws = [0.0f32; PROGRESSIONS.len()];
    for (w, p) in ws.iter_mut().zip(PROGRESSIONS.iter()) {
        let sum: f32 = p[1..].iter().map(|d| c.weight(*d as i32)).sum();
        *w = 0.2 + sum / 3.0;
    }
    pick(&ws, u)
}

/// Fill the chord steps from `from` with progressions, four steps each:
/// a group keeps the one before unless Change moves it.
fn dungeon_groups(c: &Cfg, n: usize, u: &dyn Fn(u64) -> f32, out: &mut [i8]) {
    let len = c.len().max(1);
    let mut pat = pick_progression(c, u(3000));
    for g in 0..n.div_ceil(4) {
        if g > 0 && u(3100 + g as u64) < c.change {
            pat = pick_progression(c, u(3200 + g as u64));
        }
        for (i, o) in out
            .iter_mut()
            .enumerate()
            .take((4 * g + 4).min(n))
            .skip(4 * g)
        {
            *o = (PROGRESSIONS[pat][i % 4] as i32 % len) as i8;
        }
    }
}

fn harmony(c: &Cfg, ck: u64, depth: u32, out: &mut [i8; HARM_MAX]) -> usize {
    let n = steps_in(c.cycle, c.lanes[CHORDS].step).min(HARM_MAX);
    let u = |j: u64| unit(c.seed, key(1, ck, j));
    if ck > 0 && depth < DEPTH && u(4000) < c.memory * 0.8 {
        let back = 1 + (ck > 1 && u(4001) < 0.4) as u64;
        harmony(c, ck - back, depth + 1, out);
        if c.dungeon {
            // A returning harmony: now and then a group takes another turn.
            let len = c.len().max(1);
            for g in 0..n.div_ceil(4) {
                if u(5000 + g as u64) < c.vary * 0.5 {
                    let pat = pick_progression(c, u(6000 + g as u64));
                    for (i, o) in out
                        .iter_mut()
                        .enumerate()
                        .take((4 * g + 4).min(n))
                        .skip(4 * g)
                    {
                        *o = (PROGRESSIONS[pat][i % 4] as i32 % len) as i8;
                    }
                }
            }
            return n;
        }
        for i in 1..n {
            if u(5000 + i as u64) < c.vary * 0.5 {
                out[i] = next_chord(c, out[i - 1], u(6000 + i as u64));
            }
        }
        return n;
    }
    if c.dungeon {
        dungeon_groups(c, n, &u, &mut out[..]);
        return n;
    }
    out[0] = 0;
    for i in 1..n {
        out[i] = if u(i as u64) < c.change {
            next_chord(c, out[i - 1], u(1000 + i as u64))
        } else {
            out[i - 1]
        };
    }
    n
}

impl Scratch {
    fn harmony(&mut self, c: &Cfg, ck: u64) -> (&[i8; HARM_MAX], usize) {
        if self.ck != Some(ck) {
            self.n = harmony(c, ck, 0, &mut self.h);
            self.ck = Some(ck);
        }
        (&self.h, self.n)
    }

    /// The chord root (a scale degree) at time `t`, and whether a chord
    /// starts exactly there.
    pub fn chord_at(&mut self, c: &Cfg, t: f64) -> (i32, usize) {
        let (ck, cs) = c.cycle_at(t);
        let step = c.lanes[CHORDS].step;
        let i = ((t - cs) / step + 1e-9).floor().max(0.0) as usize;
        let (h, n) = self.harmony(c, ck);
        let i = i.min(n - 1);
        (h[i] as i32, i)
    }
}

/// The pitch classes of a chord on degree `r` (or the held notes).
fn chord_pcs(c: &Cfg, r: i32, out: &mut [i32; 8]) -> usize {
    if c.held.n > 0 {
        let n = (c.held.n as usize).min(8);
        for k in 0..n {
            out[k] = c.held.pcs[k] as i32;
        }
        return n;
    }
    if c.voicing != VOI_THIRDS {
        out[0] = c.scale.note(r).rem_euclid(12);
        match perfect_fifth(c, r) {
            Some(f) => {
                out[1] = f.rem_euclid(12);
                return 2;
            }
            None => return 1,
        }
    }
    let n = c.size.min(VOICES);
    for (k, o) in out.iter_mut().take(n).enumerate() {
        *o = c.scale.note(r + 2 * k as i32).rem_euclid(12);
    }
    n
}

/// The scale's fifth above degree `r` when it is a perfect one (the key
/// `r` is played at plus 7), else None (a diminished fifth is left out:
/// open fifths stay in the key and never sound the tritone).
fn perfect_fifth(c: &Cfg, r: i32) -> Option<i32> {
    let a = c.scale.note(r);
    let f = c.scale.note(r + 4);
    (f - a == 7).then_some(f)
}

/// Open or bare fifths on degree `r`, near the lane's register: they
/// move in parallel (the medieval sound), no voice leading.
fn fifths_voicing(c: &Cfg, r: i32, center_deg: i32, out: &mut [i32; VOICES]) -> usize {
    let len = c.len();
    // Stay within about a fourth of the register's root.
    let rr = if r > len / 2 { r - len } else { r };
    let root = c.scale.note(center_deg + rr);
    let mut n = 0;
    out[n] = root;
    n += 1;
    if let Some(f) = perfect_fifth(c, center_deg + rr) {
        out[n] = f;
        n += 1;
    }
    if c.voicing == VOI_OPEN || n == 1 {
        out[n] = root + 12;
        n += 1;
    }
    n
}

fn is_chord_tone(c: &Cfg, r: i32, d: i32) -> bool {
    let mut pcs = [0i32; 8];
    let n = chord_pcs(c, r, &mut pcs);
    let pc = c.scale.note(d).rem_euclid(12);
    pcs[..n].contains(&pc)
}

/// Move a voicing to new pitch classes by the smallest steps, kept near
/// `center`.
fn lead(prev: &[i32], pcs: &[i32], center: i32, out: &mut [i32; VOICES]) -> usize {
    let n = pcs.len().min(VOICES);
    let mut used = [false; 8];
    let mut k = 0;
    for &p in prev.iter().take(n) {
        let mut best = (i32::MAX, 0, 0);
        for (j, &pc) in pcs.iter().enumerate().take(n) {
            if used[j] {
                continue;
            }
            let near = p + ((pc - p).rem_euclid(12) + 6).rem_euclid(12) - 6;
            let d = (near - p).abs();
            if d < best.0 {
                best = (d, j, near);
            }
        }
        if best.0 == i32::MAX {
            break;
        }
        used[best.1] = true;
        out[k] = best.2;
        k += 1;
    }
    for (j, &pc) in pcs.iter().enumerate().take(n) {
        if !used[j] && k < VOICES {
            out[k] = center + (pc - center).rem_euclid(12);
            k += 1;
        }
    }
    let v = &mut out[..k];
    v.sort_unstable();
    // Keep it in its register.
    let mean = v.iter().sum::<i32>() as f32 / k.max(1) as f32;
    if mean > center as f32 + 7.0 {
        v[k - 1] -= 12;
    } else if mean < center as f32 - 5.0 {
        v[0] += 12;
    }
    v.sort_unstable();
    k
}

fn root_voicing(c: &Cfg, r: i32, center_deg: i32, out: &mut [i32; VOICES]) -> usize {
    let mut pcs = [0i32; 8];
    let n = chord_pcs(c, r, &mut pcs).min(VOICES);
    if c.held.n > 0 {
        let base = c.scale.note(center_deg);
        for k in 0..n {
            out[k] = base + (pcs[k] - base).rem_euclid(12);
        }
        out[..n].sort_unstable();
        return n;
    }
    for (k, o) in out.iter_mut().take(n).enumerate() {
        *o = c.scale.note(center_deg + r + 2 * k as i32);
    }
    n
}

// ---- melody

fn phrase_len(c: &Cfg) -> usize {
    ((4.0 * c.bar / c.lanes[MELODY].step).round() as usize).clamp(2, PHRASE_MAX)
}

fn phrase(c: &Cfg, ck: u64, p: u64, depth: u32, out: &mut [i8; PHRASE_MAX]) {
    let len = phrase_len(c);
    let half = c.range / 2;
    let u = |j: u64| unit(c.seed, key(2, ck << 12 | p, j));
    if depth < DEPTH && (p > 0 || ck > 0) && u(900) < c.memory {
        if p > 0 && (ck == 0 || u(901) < 0.6) {
            let back = 1 + (p > 1 && u(902) < 0.5) as u64;
            phrase(c, ck, p - back, depth + 1, out);
        } else {
            phrase(c, ck - 1, p, depth + 1, out);
        }
        // Vary it: notes move by a step or two, a rest fills, a note goes.
        let mut last = 0i8;
        for (j, e) in out.iter_mut().enumerate().take(len) {
            let j = j as u64;
            if *e != REST && *e != TIED {
                if u(1000 + j) < c.vary {
                    let by = if u(1100 + j) < 0.7 { 1 } else { 2 };
                    let s = if u(1200 + j) < 0.5 { -by } else { by };
                    *e = (*e as i32 + s).clamp(-half, half) as i8;
                    if u(1300 + j) < 0.15 && j > 0 {
                        *e = REST;
                    }
                }
                if *e != REST {
                    last = *e;
                }
            } else if *e == REST && j > 0 && u(1000 + j) < c.vary * 0.5 {
                *e =
                    (last as i32 + if u(1400 + j) < 0.5 { -1 } else { 1 }).clamp(-half, half) as i8;
                last = *e;
            }
        }
        // Sometimes the whole phrase returns a step or two higher or lower.
        if u(1500) < c.vary * 0.35 {
            let s = if u(1501) < 0.5 { -2 } else { 2 };
            for e in out.iter_mut().take(len) {
                if *e != REST && *e != TIED {
                    *e = (*e as i32 + s).clamp(-half, half) as i8;
                }
            }
        }
        return;
    }
    // A new phrase: a slow walk.
    let len_s = c.len();
    let mut prev: Option<i32> = None;
    let mut ws = [0.0f32; 31];
    for j in 0..len {
        let ju = j as u64 * 8;
        let last_note_slot = j + 1 == len && prev.is_none();
        if j > 0 && !last_note_slot && u(ju) < c.lanes[MELODY].rest {
            out[j] = REST;
            continue;
        }
        if j > 0 && out[j - 1] != REST && prev.is_some() && u(ju + 1) < c.tie {
            out[j] = TIED;
            continue;
        }
        for (k, w) in ws.iter_mut().enumerate().take((2 * half + 1) as usize) {
            let d = k as i32 - half;
            let mv = match prev {
                None => 1.0 / (1.0 + 0.35 * d.abs() as f32),
                Some(pv) => {
                    let iv = (d - pv).abs();
                    match iv {
                        0 => 0.12,
                        1 => 1.0 - 0.6 * c.leap,
                        2 => 0.7 - 0.3 * c.leap,
                        3..=5 => c.leap / (iv - 2) as f32,
                        _ => 0.0,
                    }
                }
            };
            let mut ww = (0.03 + c.weight(d)) * mv;
            if j + 1 == len {
                let deg = d.rem_euclid(len_s);
                if deg == 0 {
                    ww *= 3.0;
                } else if deg == 4 {
                    ww *= 1.5;
                }
            }
            *w = ww;
        }
        let k = pick(&ws[..(2 * half + 1) as usize], u(ju + 2)) as i32;
        let d = k - half;
        out[j] = d as i8;
        prev = Some(d);
    }
}

// ---- steps

/// What a lane plays on one of its steps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    pub n: usize,
    pub keys: [u8; VOICES],
    pub vel: f32,
    /// Length in quarter notes.
    pub len: f64,
}

impl Hit {
    fn push(&mut self, k: i32) {
        if self.n < VOICES {
            self.keys[self.n] = k.clamp(0, 127) as u8;
            self.n += 1;
        }
    }
}

/// Whether the stretch at `t` is one of the long silences.
pub fn silent(c: &Cfg, t: f64) -> bool {
    if c.silence <= 0.0 {
        return false;
    }
    let (ck, cs) = c.cycle_at(t);
    let g = ((t - cs) / (2.0 * c.bar) + 1e-9).floor() as u64;
    g > 0 && unit(c.seed, key(5, ck, g)) < c.silence * 0.45
}

/// The step of `lane` that starts at `t` (a multiple of the lane's step).
pub fn step(c: &Cfg, lane_i: usize, t: f64, sc: &mut Scratch) -> Option<Hit> {
    let ln = c.lanes[lane_i];
    if !ln.on {
        return None;
    }
    match lane_i {
        FANFARE => return fanfare(c, t, sc),
        DRUMS => return drums(c, t),
        DOUBLE => {
            let mut m = step(c, MELODY, t, sc)?;
            let n = m.n;
            let keys = m.keys;
            m.n = 0;
            for &k in &keys[..n] {
                for s in c.dbl {
                    if s != 0 {
                        m.push(k as i32 + s);
                    }
                }
            }
            m.vel = ln.vel;
            return (m.n > 0).then_some(m);
        }
        _ => {}
    }
    if lane_i != PEDAL && silent(c, t) {
        return None;
    }
    let (ck, cs) = c.cycle_at(t);
    let j = ((t - cs) / ln.step + 1e-9).floor().max(0.0) as u64;
    let u = |k: u64| unit(c.seed, key(3 + lane_i as u64, ck, j << 8 | k));
    let len_s = c.len();
    let center = len_s * (ln.oct + 1);
    let mut hit = Hit {
        vel: ln.vel,
        len: ln.step * ln.len as f64,
        ..Hit::default()
    };
    match lane_i {
        MELODY => {
            let pl = phrase_len(c) as u64;
            let (p, pos) = (j / pl, (j % pl) as usize);
            let mut ph = [REST; PHRASE_MAX];
            phrase(c, ck, p, 0, &mut ph);
            let e = ph[pos];
            if e == REST || e == TIED {
                return None;
            }
            let mut d = e as i32;
            // Lean to the chord where a chord starts.
            let (r, ci) = sc.chord_at(c, t);
            let chord_starts = {
                let cst = cs + ci as f64 * c.lanes[CHORDS].step;
                (cst - t).abs() < 1e-6
            };
            if (pos == 0 || chord_starts) && !is_chord_tone(c, r, center + d) && u(1) < 0.6 {
                if is_chord_tone(c, r, center + d - 1) {
                    d -= 1;
                } else if is_chord_tone(c, r, center + d + 1) {
                    d += 1;
                }
            }
            let mut ties = 0;
            for e in ph.iter().take(pl as usize).skip(pos + 1) {
                if *e == TIED {
                    ties += 1;
                } else {
                    break;
                }
            }
            hit.len = ln.step * (1 + ties) as f64 * ln.len as f64;
            if pos == 0 {
                hit.vel = (hit.vel * 1.08).min(1.0);
            }
            hit.push(c.scale.note(center + d));
        }
        CHORDS => {
            if u(0) < ln.rest {
                return None;
            }
            let (h, n) = sc.harmony(c, ck);
            let i = (j as usize).min(n - 1);
            let held = c.held.n > 0;
            if !held && i > 0 && h[i] == h[i - 1] && u(1) < 0.6 {
                // The chord before goes on (when it sounded).
                let up = |k: u64| unit(c.seed, key(3 + CHORDS as u64, ck, (j - 1) << 8 | k));
                if up(0) >= ln.rest {
                    return None;
                }
            }
            // How long: on over the next steps of the same chord.
            let mut steps = 1;
            if !held {
                for k in i + 1..n {
                    let uk = |q: u64| unit(c.seed, key(3 + CHORDS as u64, ck, (k as u64) << 8 | q));
                    if h[k] == h[i] && uk(0) >= ln.rest && uk(1) < 0.6 {
                        steps += 1;
                    } else {
                        break;
                    }
                }
            }
            hit.len = ln.step * steps as f64 * ln.len as f64;
            // Voice-lead from the cycle's first chord.
            let mut v = [0i32; VOICES];
            if !held && c.voicing != VOI_THIRDS {
                let nv = fifths_voicing(c, h[i] as i32, center, &mut v);
                for &k in &v[..nv] {
                    hit.push(k);
                }
                return Some(hit);
            }
            let mut nv = root_voicing(c, h[0] as i32, center, &mut v);
            if !held {
                let mut pcs = [0i32; 8];
                for s in 1..=i {
                    if h[s] == h[s - 1] {
                        continue;
                    }
                    let np = chord_pcs(c, h[s] as i32, &mut pcs);
                    let prev = v;
                    nv = lead(&prev[..nv], &pcs[..np], c.scale.note(center), &mut v);
                }
            }
            for &k in &v[..nv] {
                hit.push(k);
            }
        }
        BASS => {
            let (r, ci) = sc.chord_at(c, t);
            let cst = cs + ci as f64 * c.lanes[CHORDS].step;
            let starts = (cst - t).abs() < 1e-6;
            let rest = if starts { ln.rest * 0.3 } else { ln.rest };
            if u(0) < rest {
                return None;
            }
            let into = ((t - cst) / ln.step + 1e-9).floor().max(0.0) as i32;
            let mut d = r;
            if c.held.n > 0 {
                let pc = c.held.pcs[0] as i32;
                let base = c.scale.note(center);
                hit.push(base + (pc - base).rem_euclid(12));
                return Some(hit);
            }
            match c.walk {
                WALK_FIFTH => {
                    if into % 2 == 1 {
                        d = r + 4;
                    }
                }
                WALK_WALK => {
                    let (r2, _) = sc.chord_at(c, t + ln.step);
                    if r2 != r && !starts {
                        d = if u(1) < 0.5 { r2 - 1 } else { r2 + 1 };
                    } else if !starts {
                        d = r + [0, 2, 4, 0][(hash(c.seed, key(9, ck, j)) % 4) as usize];
                    }
                }
                _ => {}
            }
            // In the octave above the bass's root.
            let n = c.scale.note(center + d.rem_euclid(len_s));
            hit.push(n);
        }
        _ => {
            if u(0) < ln.rest {
                return None;
            }
            let r0 = c.scale.root as i32 + 12 * (ln.oct + 1);
            match c.drone {
                0 => hit.push(r0),
                1 => hit.push(r0 + 7),
                2 => {
                    hit.push(r0);
                    hit.push(r0 + 7);
                }
                _ => {
                    hit.push(r0);
                    hit.push(r0 + 12);
                }
            }
        }
    }
    if hit.n == 0 {
        None
    } else {
        Some(hit)
    }
}

// ---- DUNGEON: fanfares and drums

/// The grid the figures are written on: a sixteenth note (in quarters).
pub const FIG_CELL: f64 = 0.25;

/// A figure's tone against the chord's root.
#[derive(Clone, Copy, PartialEq)]
enum Tone {
    N,
    Root,
    Third,
    Fifth,
    Octave,
    /// The fifth an octave lower (a fourth under the root).
    Under,
}
use Tone::*;

/// A fanfare's note: its cell, its length in cells, up to two tones.
type Ev = (u16, u16, [Tone; 2]);

/// The fanfares (cells of a sixteenth): a call, a herald, a slow
/// procession and a horn call in two voices.
const FIGURES: [&[Ev]; 4] = [
    &[
        (0, 6, [Root, N]),
        (6, 2, [Root, N]),
        (8, 8, [Fifth, N]),
        (16, 14, [Octave, N]),
    ],
    &[
        (0, 2, [Root, N]),
        (2, 2, [Root, N]),
        (4, 2, [Root, N]),
        (6, 2, [Fifth, N]),
        (8, 8, [Octave, N]),
        (16, 4, [Fifth, N]),
        (20, 4, [Third, N]),
        (24, 8, [Root, N]),
    ],
    &[
        (0, 16, [Root, N]),
        (16, 8, [Third, N]),
        (24, 8, [Fifth, N]),
        (32, 16, [Octave, N]),
        (48, 14, [Fifth, Root]),
    ],
    &[
        (0, 8, [Octave, Fifth]),
        (8, 8, [Fifth, Third]),
        (16, 14, [Root, Under]),
    ],
];

fn tone_key(c: &Cfg, r: i32, center: i32, t: Tone) -> Option<i32> {
    let len = c.len();
    let rr = if r > len / 2 { r - len } else { r };
    let root = c.scale.note(center + rr);
    let fifth = perfect_fifth(c, center + rr).unwrap_or(root + 12);
    Some(match t {
        N => return None,
        Root => root,
        Third => c.scale.note(center + rr + 2),
        Fifth => fifth,
        Octave => root + 12,
        Under => fifth - 12,
    })
}

/// The fanfare's note at `t` (a sixteenth of the grid): a figure starts
/// on every period of the lane's rate (unless it rests or a silence
/// falls there), on the chord that sounds where it starts.
fn fanfare(c: &Cfg, t: f64, sc: &mut Scratch) -> Option<Hit> {
    let ln = c.lanes[FANFARE];
    let (ck, cs) = c.cycle_at(t);
    let period = c.fan_period.max(FIG_CELL);
    let pi = ((t - cs) / period + 1e-9).floor().max(0.0);
    let ps = cs + pi * period;
    let cell = ((t - ps) / FIG_CELL).round() as i64;
    let pi = pi as u64;
    if silent(c, ps) || unit(c.seed, key(10, ck, pi)) < ln.rest {
        return None;
    }
    let fig = if c.fan_fig >= FIGURES.len() {
        (hash(c.seed, key(11, ck, pi)) as usize) % FIGURES.len()
    } else {
        c.fan_fig
    };
    let cells_in = (period / FIG_CELL).round() as i64;
    let (at, len, tones) = *FIGURES[fig].iter().find(|e| e.0 as i64 == cell)?;
    if cell >= cells_in {
        return None;
    }
    let (r, _) = sc.chord_at(c, ps);
    let center = c.len() * (ln.oct + 1);
    let end = (at as i64 + len as i64).min(cells_in);
    let mut hit = Hit {
        vel: if at == 0 {
            (ln.vel * 1.1).min(1.0)
        } else {
            ln.vel * 0.9
        },
        len: (end - at as i64) as f64 * FIG_CELL * ln.len as f64,
        ..Hit::default()
    };
    for tn in tones {
        if let Some(k) = tone_key(c, r, center, tn) {
            hit.push(k);
        }
    }
    (hit.n > 0).then_some(hit)
}

/// A drum figure's hit: its cell in the bar, key and strength.
type Beat = (u8, u8, f32);

mod dk {
    pub use crate::params::drum_keys::*;
}

/// The drum figures, one bar each (sixteenths), and their fills for the
/// end of four bars: a procession, a march, war drums, timpani and a
/// slow heartbeat.
const DRUM_BARS: [(&[Beat], &[Beat]); 5] = [
    (
        &[(0, dk::WAR_LOW, 1.0), (8, dk::WAR, 0.6)],
        &[
            (0, dk::WAR_LOW, 1.0),
            (8, dk::WAR, 0.6),
            (12, dk::WAR, 0.55),
            (14, dk::WAR, 0.7),
        ],
    ),
    (
        &[
            (0, dk::WAR_LOW, 1.0),
            (4, dk::SNARE, 0.45),
            (8, dk::WAR, 0.7),
            (12, dk::SNARE, 0.45),
            (14, dk::SNARE, 0.3),
        ],
        &[
            (0, dk::WAR_LOW, 1.0),
            (4, dk::SNARE, 0.45),
            (8, dk::SNARE, 0.5),
            (10, dk::SNARE, 0.6),
            (12, dk::SNARE, 0.7),
            (13, dk::SNARE, 0.75),
            (14, dk::SNARE, 0.85),
            (15, dk::SNARE, 0.9),
        ],
    ),
    (
        &[
            (0, dk::WAR_LOW, 1.0),
            (3, dk::WAR_LOW, 0.6),
            (6, dk::WAR, 0.7),
            (8, dk::WAR_LOW, 1.0),
            (11, dk::WAR_LOW, 0.6),
            (14, dk::WAR, 0.8),
        ],
        &[
            (0, dk::WAR_LOW, 1.0),
            (3, dk::WAR_LOW, 0.6),
            (6, dk::WAR, 0.7),
            (8, dk::TIMP_HIGH, 0.7),
            (10, dk::TIMP_HIGH, 0.75),
            (12, dk::TIMP_LOW, 0.85),
            (14, dk::TIMP_LOW, 0.95),
        ],
    ),
    (
        &[(0, dk::TIMP_LOW, 0.9), (8, dk::TIMP_HIGH, 0.65)],
        &[
            (0, dk::TIMP_LOW, 0.9),
            (8, dk::TIMP_LOW, 0.3),
            (9, dk::TIMP_LOW, 0.38),
            (10, dk::TIMP_LOW, 0.46),
            (11, dk::TIMP_LOW, 0.54),
            (12, dk::TIMP_LOW, 0.62),
            (13, dk::TIMP_LOW, 0.7),
            (14, dk::TIMP_LOW, 0.8),
            (15, dk::TIMP_LOW, 0.9),
        ],
    ),
    (
        &[(0, dk::WAR_LOW, 0.9), (3, dk::WAR_LOW, 0.55)],
        &[(0, dk::WAR_LOW, 0.9), (3, dk::WAR_LOW, 0.55)],
    ),
];
const HEARTBEAT: usize = 4;

/// The drums' hit at `t` (a sixteenth of the grid).
fn drums(c: &Cfg, t: f64) -> Option<Hit> {
    let ln = c.lanes[DRUMS];
    let (ck, cs) = c.cycle_at(t);
    let bi = ((t - cs) / c.bar + 1e-9).floor().max(0.0);
    let bs = cs + bi * c.bar;
    let cell = ((t - bs) / FIG_CELL).round() as i64;
    let bi = bi as u64;
    if !(0..=255).contains(&cell) || silent(c, bs) {
        return None;
    }
    let (plain, fill) = DRUM_BARS[c.drm_fig.min(DRUM_BARS.len() - 1)];
    let filled = bi % 4 == 3 && unit(c.seed, key(12, ck, bi)) < c.drm_fill;
    let bar = if filled { fill } else { plain };
    let mut hit = Hit {
        len: ln.step * ln.len as f64,
        ..Hit::default()
    };
    if let Some(b) = bar.iter().find(|b| b.0 as i64 == cell) {
        hit.push(b.1 as i32);
        hit.vel = ln.vel * b.2;
    }
    // The gong at a cycle's start.
    if bi == 0 && cell == 0 && c.drm_fig != HEARTBEAT && unit(c.seed, key(13, ck, 0)) < 0.7 {
        hit.push(dk::GONG as i32);
        hit.vel = hit.vel.max(ln.vel * 0.7);
    }
    (hit.n > 0).then_some(hit)
}

#[cfg(test)]
pub(crate) fn phrase_for_test(c: &Cfg, ck: u64, p: u64) -> [i8; PHRASE_MAX] {
    let mut out = [REST; PHRASE_MAX];
    phrase(c, ck, p, 0, &mut out);
    out
}

#[cfg(test)]
pub(crate) fn lead_for_test(prev: &[i32], pcs: &[i32], center: i32) -> Vec<i32> {
    let mut out = [0; VOICES];
    let n = lead(prev, pcs, center, &mut out);
    out[..n].to_vec()
}
