//! Voice cues: a tiny formant speech synthesizer that says the next
//! part's name a bar before it and counts in ("one, two, three, four").
//!
//! No samples ship and nothing is fetched: every word is a short list of
//! phonemes (ARPAbet-like), each with formant targets taken from the
//! classic tables (Peterson and Barney, Klatt 1980). A buzz source runs
//! through a cascade of formant resonators for voiced sounds, noise runs
//! through parallel resonators for hiss and bursts. Formant tracks are
//! smoothed across the phoneme borders, which is what makes consonants
//! audible as consonants. The words are rendered once per sample rate, off
//! the audio thread (the bank is cached for the life of the process), and
//! the audio thread only copies them into the click.
use std::sync::{Arc, Mutex, OnceLock};

/// The words the voice knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Word {
    Intro,
    Verse,
    Chorus,
    Bridge,
    Outro,
    Solo,
    Break,
    End,
    Pre,
    Part,
    Drop,
    Hook,
    One,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
}

pub const WORDS: [Word; 20] = [
    Word::Intro,
    Word::Verse,
    Word::Chorus,
    Word::Bridge,
    Word::Outro,
    Word::Solo,
    Word::Break,
    Word::End,
    Word::Pre,
    Word::Part,
    Word::Drop,
    Word::Hook,
    Word::One,
    Word::Two,
    Word::Three,
    Word::Four,
    Word::Five,
    Word::Six,
    Word::Seven,
    Word::Eight,
];

/// No word (an empty place in a phrase).
pub const NONE: u8 = 255;
/// A phrase: up to three words.
pub type Phrase = [u8; 3];

impl Word {
    pub fn text(self) -> &'static str {
        match self {
            Word::Intro => "INTRO",
            Word::Verse => "VERSE",
            Word::Chorus => "CHORUS",
            Word::Bridge => "BRIDGE",
            Word::Outro => "OUTRO",
            Word::Solo => "SOLO",
            Word::Break => "BREAK",
            Word::End => "END",
            Word::Pre => "PRE",
            Word::Part => "PART",
            Word::Drop => "DROP",
            Word::Hook => "HOOK",
            Word::One => "ONE",
            Word::Two => "TWO",
            Word::Three => "THREE",
            Word::Four => "FOUR",
            Word::Five => "FIVE",
            Word::Six => "SIX",
            Word::Seven => "SEVEN",
            Word::Eight => "EIGHT",
        }
    }

    /// The count word for 1..=8.
    pub fn number(n: u32) -> Option<Word> {
        Some(match n {
            1 => Word::One,
            2 => Word::Two,
            3 => Word::Three,
            4 => Word::Four,
            5 => Word::Five,
            6 => Word::Six,
            7 => Word::Seven,
            8 => Word::Eight,
            _ => return None,
        })
    }

    fn phones(self) -> &'static [(Ph, f32)] {
        use Ph::*;
        // (phoneme, duration factor); 1.4 marks the stressed vowel.
        match self {
            Word::Intro => &[(IH, 1.3), (N, 0.9), (T, 0.8), (R, 0.9), (OW, 1.4)],
            Word::Verse => &[(V, 1.0), (ER, 1.6), (S, 1.2)],
            Word::Chorus => &[(K, 1.0), (AO, 1.4), (R, 0.9), (AX, 0.8), (S, 1.1)],
            Word::Bridge => &[(B, 1.0), (R, 1.0), (IH, 1.4), (JH, 1.1)],
            Word::Outro => &[(AW, 1.3), (T, 0.8), (R, 0.9), (OW, 1.3)],
            Word::Solo => &[(S, 1.0), (OW, 1.3), (L, 1.0), (OW, 1.3)],
            Word::Break => &[(B, 1.0), (R, 1.0), (EY, 1.4), (K, 1.0)],
            Word::End => &[(EH, 1.6), (N, 1.2), (D, 1.0)],
            Word::Pre => &[(P, 1.0), (R, 1.0), (IY, 1.5)],
            Word::Part => &[(P, 1.0), (AA, 1.5), (R, 0.9), (T, 1.0)],
            Word::Drop => &[(D, 1.0), (R, 1.0), (AA, 1.5), (P, 1.0)],
            Word::Hook => &[(HH, 1.0), (UH, 1.5), (K, 1.0)],
            Word::One => &[(W, 1.0), (AH, 1.4), (N, 1.3)],
            Word::Two => &[(T, 1.0), (UW, 1.7)],
            Word::Three => &[(TH, 1.0), (R, 1.0), (IY, 1.7)],
            Word::Four => &[(F, 1.0), (AO, 1.5), (R, 1.3)],
            Word::Five => &[(F, 1.0), (AY, 1.5), (V, 1.1)],
            Word::Six => &[(S, 1.0), (IH, 1.4), (K, 0.9), (S, 1.2)],
            Word::Seven => &[(S, 1.0), (EH, 1.4), (V, 0.8), (AX, 0.8), (N, 1.2)],
            Word::Eight => &[(EY, 1.7), (T, 1.0)],
        }
    }
}

/// What a part's name says: its known words and a number ("VERSE 2"
/// says "verse two", "PRE-CHORUS" says "pre chorus"). A name with no known
/// word says "part" and its place (1..8) in the song.
pub fn phrase_for(name: &str, index: usize) -> Phrase {
    let mut out = [NONE; 3];
    let mut n = 0;
    let up = name.to_uppercase();
    // Split letters from digits too ("VERSE2").
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut digit = false;
    for ch in up.chars() {
        if ch.is_ascii_alphanumeric() {
            let d = ch.is_ascii_digit();
            if !cur.is_empty() && d != digit {
                tokens.push(std::mem::take(&mut cur));
            }
            digit = d;
            cur.push(ch);
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    for t in &tokens {
        if n == out.len() {
            break;
        }
        let w = if let Ok(v) = t.parse::<u32>() {
            Word::number(v)
        } else {
            WORDS.iter().copied().find(|w| {
                w.text() == t
                    || matches!(
                        (w, t.as_str()),
                        (Word::Chorus, "REFRAIN" | "REF")
                            | (Word::Intro, "IN")
                            | (Word::Outro, "OUT" | "CODA")
                            | (Word::End, "ENDING")
                            | (Word::Break, "BREAKDOWN")
                    )
            })
        };
        if let Some(w) = w {
            out[n] = w as u8;
            n += 1;
        }
    }
    if n == 0 {
        out[0] = Word::Part as u8;
        if let Some(w) = Word::number(index as u32 + 1) {
            out[1] = w as u8;
        }
    }
    out
}

/// The phrase as text (what the voice says, for the UI and the tests).
pub fn phrase_text(p: &Phrase) -> String {
    p.iter()
        .filter(|w| **w != NONE)
        .map(|w| WORDS[*w as usize].text())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every word rendered at one sample rate.
pub struct Bank {
    pub rate: u32,
    pub words: Vec<Vec<f32>>,
}

impl Bank {
    pub fn word(&self, w: u8) -> &[f32] {
        self.words.get(w as usize).map(|v| &v[..]).unwrap_or(&[])
    }
}

/// The bank for `rate`, rendered on first use (a few milliseconds) and
/// kept for the life of the process, so the audio thread never frees it.
pub fn bank(rate: u32) -> Arc<Bank> {
    static CACHE: OnceLock<Mutex<Vec<Arc<Bank>>>> = OnceLock::new();
    let c = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let mut c = c.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(b) = c.iter().find(|b| b.rate == rate) {
        return b.clone();
    }
    let b = Arc::new(Bank {
        rate,
        words: WORDS.iter().map(|w| say(*w, rate as f32)).collect(),
    });
    c.push(b.clone());
    b
}

// ---------------------------------------------------------------- synth

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::upper_case_acronyms)]
enum Ph {
    IY,
    IH,
    EH,
    AH,
    AA,
    AO,
    UH,
    UW,
    ER,
    AX,
    OW,
    EY,
    AY,
    AW,
    W,
    R,
    L,
    N,
    B,
    D,
    P,
    T,
    K,
    V,
    F,
    TH,
    S,
    HH,
    JH,
}

#[derive(Clone, Copy)]
enum Class {
    Vowel,
    Glide,
    Nasal,
    /// Hiss: voiced?, noise shape.
    Fric(bool, Hiss),
    /// Stop: voiced?, burst shape.
    Stop(bool, Hiss),
    /// Affricate (JH): a voiced stop into a voiced hush.
    Affr,
    Aspirate,
}

/// Noise shapes (gains of the parallel resonators).
#[derive(Clone, Copy)]
enum Hiss {
    /// Flat and weak (F, V, TH, P, B).
    Flat,
    /// S: high.
    S,
    /// SH: mid high.
    Sh,
    /// T, D: high-mid burst.
    T,
    /// K: compact burst near F2/F3.
    K,
    /// P, B: a diffuse, falling burst (low, around the locus F2).
    Lab,
}

struct Spec {
    class: Class,
    /// Formant targets (start, end for diphthongs).
    f: [f32; 3],
    f_end: Option<[f32; 3]>,
    /// Base duration, ms.
    ms: f32,
    /// Voicing level.
    av: f32,
}

fn spec(p: Ph) -> Spec {
    use Class::*;
    use Ph::*;
    let v = |f: [f32; 3], ms: f32| Spec {
        class: Vowel,
        f,
        f_end: None,
        ms,
        av: 1.0,
    };
    let dip = |f: [f32; 3], e: [f32; 3], ms: f32| Spec {
        class: Vowel,
        f,
        f_end: Some(e),
        ms,
        av: 1.0,
    };
    let c = |class: Class, f: [f32; 3], ms: f32, av: f32| Spec {
        class,
        f,
        f_end: None,
        ms,
        av,
    };
    match p {
        IY => v([280.0, 2250.0, 2950.0], 130.0),
        IH => v([400.0, 1950.0, 2550.0], 95.0),
        EH => v([490.0, 1880.0, 2500.0], 110.0),
        AH => v([640.0, 1200.0, 2400.0], 105.0),
        AA => v([720.0, 1100.0, 2450.0], 140.0),
        AO => v([570.0, 860.0, 2400.0], 140.0),
        UH => v([450.0, 1050.0, 2250.0], 95.0),
        UW => v([310.0, 900.0, 2250.0], 130.0),
        ER => v([470.0, 1300.0, 1650.0], 130.0),
        AX => v([500.0, 1450.0, 2450.0], 60.0),
        OW => dip([540.0, 1050.0, 2350.0], [380.0, 800.0, 2300.0], 160.0),
        EY => dip([500.0, 1800.0, 2500.0], [330.0, 2150.0, 2700.0], 160.0),
        AY => dip([720.0, 1250.0, 2550.0], [420.0, 1950.0, 2600.0], 180.0),
        AW => dip([720.0, 1250.0, 2550.0], [430.0, 900.0, 2300.0], 180.0),
        W => c(Glide, [290.0, 650.0, 2150.0], 70.0, 0.75),
        R => c(Glide, [330.0, 1100.0, 1400.0], 70.0, 0.85),
        L => c(Glide, [320.0, 1050.0, 2800.0], 75.0, 0.75),
        N => c(Nasal, [270.0, 1650.0, 2600.0], 70.0, 0.4),
        B => c(Stop(true, Hiss::Lab), [220.0, 1000.0, 2150.0], 70.0, 0.0),
        D => c(Stop(true, Hiss::T), [220.0, 1650.0, 2650.0], 65.0, 0.0),
        P => c(Stop(false, Hiss::Lab), [400.0, 1000.0, 2150.0], 75.0, 0.0),
        T => c(Stop(false, Hiss::T), [400.0, 1650.0, 2650.0], 70.0, 0.0),
        K => c(Stop(false, Hiss::K), [350.0, 1900.0, 2600.0], 75.0, 0.0),
        V => c(Fric(true, Hiss::Flat), [250.0, 1100.0, 2100.0], 70.0, 0.45),
        F => c(Fric(false, Hiss::Flat), [340.0, 1100.0, 2100.0], 105.0, 0.0),
        TH => c(Fric(false, Hiss::Flat), [320.0, 1300.0, 2550.0], 105.0, 0.0),
        S => c(Fric(false, Hiss::S), [320.0, 1400.0, 2550.0], 115.0, 0.0),
        HH => c(Aspirate, [500.0, 1500.0, 2500.0], 70.0, 0.0),
        JH => c(Affr, [270.0, 1850.0, 2700.0], 140.0, 0.0),
    }
}

/// One frame (1 ms) of synth controls.
#[derive(Clone, Copy, Default)]
struct Frame {
    f: [f32; 3],
    /// Voicing, aspiration (through the formants), frication (parallel).
    av: f32,
    asp: f32,
    af: f32,
    /// Noise shape gains: flat, mid (~2.6 kHz), high (~3.6 kHz), top
    /// (~5.5 kHz), F2 band, low (~0.9 kHz, the lips' burst).
    hiss: [f32; 6],
    /// Nasal murmur (F1 wider and lower).
    nasal: f32,
}

fn hiss_gains(h: Hiss) -> [f32; 6] {
    match h {
        Hiss::Flat => [0.35, 0.0, 0.0, 0.15, 0.0, 0.0],
        Hiss::S => [0.0, 0.0, 0.04, 0.45, 0.0, 0.0],
        Hiss::Sh => [0.0, 1.0, 0.6, 0.25, 0.0, 0.0],
        Hiss::T => [0.1, 0.0, 0.6, 0.7, 0.0, 0.0],
        Hiss::K => [0.05, 0.35, 0.2, 0.0, 1.0, 0.0],
        Hiss::Lab => [0.15, 0.0, 0.0, 0.0, 0.0, 1.0],
    }
}

/// The word at `rate`, normalised, with short fades.
pub fn say(word: Word, rate: f32) -> Vec<f32> {
    let frames = plan(word.phones());
    render(&frames, rate)
}

/// The phoneme list turned into 1 ms frames: step targets first, then the
/// formant tracks are smoothed so they glide between the targets.
fn plan(phones: &[(Ph, f32)]) -> Vec<Frame> {
    let mut out: Vec<Frame> = Vec::new();
    let n = phones.len();
    for (i, &(p, k)) in phones.iter().enumerate() {
        let s = spec(p);
        let last = i + 1 == n;
        let next_vowel = phones
            .get(i + 1)
            .map(|(q, _)| matches!(spec(*q).class, Class::Vowel))
            .unwrap_or(false);
        // A stop before R or L (BR, PR, PL): a cluster, so the liquid is
        // short and the aspiration brief.
        let cluster = phones
            .get(i + 1)
            .is_some_and(|(q, _)| matches!(q, Ph::R | Ph::L));
        let after_stop = i > 0
            && matches!(s.class, Class::Glide)
            && matches!(spec(phones[i - 1].0).class, Class::Stop(..));
        // Phrase-final lengthening.
        let mut ms = s.ms * k * if last { 1.25 } else { 1.0 } * if after_stop { 0.7 } else { 1.0 };
        let push = |out: &mut Vec<Frame>, len: f32, fr: &dyn Fn(f32) -> Frame| {
            let m = len.round().max(1.0) as usize;
            for j in 0..m {
                out.push(fr(j as f32 / m as f32));
            }
        };
        let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };
        match s.class {
            Class::Vowel => {
                let e = s.f_end.unwrap_or(s.f);
                if last {
                    ms *= 1.1;
                }
                push(&mut out, ms, &|t| Frame {
                    f: lerp3(s.f, e, t),
                    av: 1.0,
                    ..Default::default()
                });
            }
            Class::Glide | Class::Nasal => {
                let nasal = matches!(s.class, Class::Nasal);
                push(&mut out, ms, &|_| Frame {
                    f: s.f,
                    av: s.av,
                    nasal: if nasal { 1.0 } else { 0.0 },
                    ..Default::default()
                });
            }
            Class::Fric(voiced, h) => {
                let af = match h {
                    Hiss::S => 0.55,
                    _ => 0.22,
                };
                push(&mut out, ms, &|_| Frame {
                    f: s.f,
                    av: if voiced { s.av } else { 0.0 },
                    af: if voiced { af * 0.6 } else { af },
                    hiss: hiss_gains(h),
                    ..Default::default()
                });
            }
            Class::Aspirate => {
                // HH takes the next vowel's formants.
                let f = phones.get(i + 1).map(|(q, _)| spec(*q).f).unwrap_or(s.f);
                push(&mut out, ms, &|_| Frame {
                    f,
                    asp: 0.5,
                    ..Default::default()
                });
            }
            Class::Stop(voiced, h) => {
                // Closure (a low voice bar when voiced), burst, then
                // aspiration for an unvoiced stop before a vowel.
                // A word-initial voiced stop keeps a longer voice bar.
                let close = ms * if i == 0 && !voiced { 0.5 } else { 0.8 };
                push(&mut out, close, &|_| Frame {
                    f: s.f,
                    av: if voiced { 0.2 } else { 0.0 },
                    ..Default::default()
                });
                // Labial bursts are diffuse and need more level to be
                // heard as a burst at all.
                let labial = if matches!(h, Hiss::Lab) { 2.6 } else { 1.0 };
                let burst_gain = if voiced { 0.5 } else { 0.9 } * labial;
                push(&mut out, 9.0, &|t| Frame {
                    f: s.f,
                    af: burst_gain * (1.0 - t * 0.6),
                    hiss: hiss_gains(h),
                    ..Default::default()
                });
                let asp_ms = if voiced {
                    0.0
                } else if cluster {
                    18.0
                } else if next_vowel {
                    45.0
                } else {
                    30.0
                };
                if asp_ms > 0.0 {
                    let nf = phones.get(i + 1).map(|(q, _)| spec(*q).f).unwrap_or(s.f);
                    push(&mut out, asp_ms, &|t| Frame {
                        f: lerp3(s.f, nf, t),
                        asp: 0.35 * (1.0 - 0.5 * t),
                        af: 0.08 * (1.0 - t),
                        hiss: hiss_gains(h),
                        ..Default::default()
                    });
                }
            }
            Class::Affr => {
                // D closure, then a voiced SH.
                push(&mut out, 45.0, &|_| Frame {
                    f: s.f,
                    av: 0.12,
                    ..Default::default()
                });
                push(&mut out, ms - 45.0, &|t| Frame {
                    f: s.f,
                    av: 0.3,
                    af: 0.45 * (1.0 - 0.4 * t),
                    hiss: hiss_gains(Hiss::Sh),
                    ..Default::default()
                });
            }
        }
    }
    // Formant tracks glide: a centred moving average (about 36 ms), and
    // the amplitudes a short one (6 ms) so onsets stay crisp.
    let smooth = |out: &mut Vec<Frame>,
                  w: usize,
                  get: &dyn Fn(&Frame) -> [f32; 3],
                  set: &dyn Fn(&mut Frame, [f32; 3])| {
        let src: Vec<[f32; 3]> = out.iter().map(get).collect();
        let n = src.len();
        for (i, fr) in out.iter_mut().enumerate() {
            let a = i.saturating_sub(w / 2);
            let b = (i + w / 2 + 1).min(n);
            let mut s = [0.0f32; 3];
            for v in &src[a..b] {
                for (acc, x) in s.iter_mut().zip(v) {
                    *acc += x;
                }
            }
            let m = (b - a) as f32;
            set(fr, [s[0] / m, s[1] / m, s[2] / m]);
        }
    };
    smooth(&mut out, 36, &|f| f.f, &|f, v| f.f = v);
    smooth(&mut out, 6, &|f| [f.av, f.asp, f.af], &|f, v| {
        f.av = v[0];
        f.asp = v[1];
        f.af = v[2];
    });
    out
}

/// A two-pole resonator (Klatt's).
#[derive(Clone, Copy, Default)]
struct Res {
    a: f32,
    b: f32,
    c: f32,
    y1: f32,
    y2: f32,
}

impl Res {
    fn set(&mut self, f: f32, bw: f32, rate: f32) {
        let t = 1.0 / rate;
        let r = (-std::f32::consts::PI * bw * t).exp();
        self.c = -r * r;
        self.b = 2.0 * r * (2.0 * std::f32::consts::PI * f * t).cos();
        self.a = 1.0 - self.b - self.c;
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.a * x + self.b * self.y1 + self.c * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// A small, deterministic noise source.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// The buzz's level against the hiss (calibrated: a vowel about 15 dB
/// over an S).
const VOICE_GAIN: f32 = 14.0;
const FRIC_GAIN: f32 = 0.35;

fn render(frames: &[Frame], rate: f32) -> Vec<f32> {
    let per = (rate / 1000.0).max(1.0);
    let total = (frames.len() as f32 * per) as usize;
    let mut out = Vec::with_capacity(total + 64);
    let mut cas = [Res::default(); 5];
    let mut par = [Res::default(); 5];
    let nyq = rate * 0.45;
    // Fixed high formants and the noise bands.
    let hi = [(3400.0f32, 250.0f32), (4100.0, 300.0)];
    let bands = [(2600.0f32, 500.0f32), (3600.0, 700.0), (5600.0, 1800.0)];
    for (k, (f, bw)) in hi.iter().enumerate() {
        cas[3 + k].set(f.min(nyq), *bw, rate);
    }
    // The diffuse low burst of P and B.
    let mut low = Res::default();
    low.set(900.0, 1400.0, rate);
    for (k, (f, bw)) in bands.iter().enumerate() {
        par[1 + k].set(f.min(nyq), *bw, rate);
    }
    let mut noise = Noise(0x2545_f491);
    let mut phase = 0.0f32;
    let n = frames.len().max(1);
    let mut last_f = [0.0f32; 3];
    let mut last_flow = 0.0f32;
    let mut last_x = 0.0f32;
    for i in 0..total {
        let fi = ((i as f32 / per) as usize).min(n - 1);
        let fr = frames[fi];
        // F0: a falling statement contour, 128 Hz down to 96 Hz.
        let pos = fi as f32 / n as f32;
        let f0 = 128.0 - 32.0 * pos;
        if fr.f != last_f {
            let nb = 1.0 + fr.nasal;
            cas[0].set(
                fr.f[0] * (1.0 - 0.1 * fr.nasal),
                60.0 * nb + 20.0 * fr.nasal,
                rate,
            );
            cas[1].set(fr.f[1].min(nyq), 90.0 * nb, rate);
            cas[2].set(fr.f[2].min(nyq), 150.0, rate);
            par[0].set(fr.f[1].min(nyq), 200.0, rate);
            par[4].set(fr.f[2].min(nyq), 250.0, rate);
            last_f = fr.f;
        }
        phase += f0 / rate;
        if phase >= 1.0 {
            phase -= 1.0;
        }
        // Rosenberg glottal flow (opening 40 %, closing 10 %), then its
        // derivative (the lips radiate the change of flow).
        let flow = if phase < 0.4 {
            0.5 * (1.0 - (std::f32::consts::PI * phase / 0.4).cos())
        } else if phase < 0.5 {
            (std::f32::consts::FRAC_PI_2 * (phase - 0.4) / 0.1).cos()
        } else {
            0.0
        };
        let g = (flow - last_flow) * VOICE_GAIN * (rate / 16000.0);
        last_flow = flow;
        let nz = noise.next();
        // Voicing, with a little breath in it, and aspiration both go
        // through the formant cascade.
        let mut x = g * fr.av + nz * (fr.asp + 0.02 * fr.av);
        for r in cas.iter_mut() {
            x = r.run(x);
        }
        // A gentle lift of the upper formants (+6 dB/oct above ~1 kHz)
        // keeps F2 and F3, which carry the vowel, audible.
        let voiced = x - 0.9 * last_x;
        last_x = x;
        // Frication through the parallel bands.
        let h = fr.hiss;
        let nf = nz * fr.af;
        let fric = nf * h[0] * 0.5
            + low.run(nf) * h[5]
            + par[1].run(nf) * h[1]
            + par[2].run(nf) * h[2]
            + par[3].run(nf) * h[3]
            + par[0].run(nf) * h[4]
            + par[4].run(nf) * h[4] * 0.6;
        out.push(voiced + fric * FRIC_GAIN);
    }
    // DC and rumble out (one-pole high-pass at ~90 Hz), then normalise.
    let a = (-2.0 * std::f32::consts::PI * 90.0 / rate).exp();
    let (mut x1, mut y1) = (0.0f32, 0.0f32);
    for s in out.iter_mut() {
        let y = a * (y1 + *s - x1);
        x1 = *s;
        y1 = y;
        *s = y;
    }
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak > 0.0 {
        let k = 0.8 / peak;
        out.iter_mut().for_each(|v| *v *= k);
    }
    let fade = ((rate * 0.004) as usize).min(out.len() / 2);
    for j in 0..fade {
        let g = j as f32 / fade as f32;
        out[j] *= g;
        let m = out.len() - 1 - j;
        out[m] *= g;
    }
    out
}

// ------------------------------------------------------- the engine side

/// The voice cues of a compiled program: the words, the cue points on
/// the timeline (a bar before each part) and each part's phrase.
pub struct PVoice {
    pub bank: Arc<Bank>,
    /// The voice's level against the click.
    pub gain: f32,
    /// (sample where the voice starts, what it says), sorted.
    pub cues: Vec<(i64, Phrase)>,
    /// Each part's phrase (Live says it when a change is queued).
    pub parts: Vec<Phrase>,
}

/// The voice cues for project `p` at `rate` (None with the voice off).
/// Renders the words the first time (off the audio thread).
pub fn compile(
    p: &crate::model::Project,
    tm: &crate::tempo::TempoMap,
    rate: f32,
) -> Option<PVoice> {
    if !p.click.voice || tm.free {
        return None;
    }
    let parts: Vec<Phrase> = p
        .parts
        .iter()
        .enumerate()
        .map(|(i, q)| phrase_for(&q.name, i))
        .collect();
    let mut cues: Vec<(i64, Phrase)> = Vec::new();
    for (q, ph) in p.parts.iter().zip(&parts) {
        let before = (q.start - 1e-6).max(0.0);
        let at = q.start - tm.bar_len(before);
        // The first part at the start: the count-in speaks there.
        if at < -1e-9 {
            continue;
        }
        cues.push((tm.beat_to_sample(at).round() as i64, *ph));
    }
    cues.sort_by_key(|c| c.0);
    Some(PVoice {
        bank: bank(rate.round() as u32),
        gain: 10f32.powf(p.click.voice_db / 20.0),
        cues,
        parts,
    })
}

/// The count word that starts at sample `s` while counting in (1 on each
/// bar's first count), on the count lines. Before the timeline's
/// start (s < 0) it counts in the first meter, like the click.
pub fn count_at(tm: &crate::tempo::TempoMap, s: i64) -> Option<u32> {
    if s < 0 {
        let (num, den) = tm.meter_at(0.0);
        let step = (tm.samples_per_beat(0.0) * 4.0 / den as f64).round() as i64;
        if step <= 0 || (-s) % step != 0 {
            return None;
        }
        let n = (-s) / step;
        let per_bar = num.max(1) as i64;
        return Some((per_bar - (n - 1) % per_bar) as u32);
    }
    if s == 0 {
        return Some(1);
    }
    // A count begins at `s` when sample s - 1 is still in the one before.
    let (bar0, c0, _) = tm.bar_of(tm.sample_to_beat(s as f64 - 1.0));
    let (bar1, c1, f1) = tm.bar_of(tm.sample_to_beat(s as f64));
    ((bar1, c1) != (bar0, c0) && f1 < 0.5).then_some(c1 + 1)
}

/// Silence between the words of a phrase, seconds.
const WORD_GAP_S: f32 = 0.04;

/// The audio thread's voice: the phrase it is saying and where.
/// Allocation-free: it only reads the program's bank.
#[derive(Default)]
pub struct Player {
    phrase: Phrase,
    word: usize,
    at: usize,
    gap: usize,
    active: bool,
    /// The Live change it has announced (-1: none).
    announced: i64,
}

/// What the audio thread knows for one block.
pub struct Block<'a> {
    pub tm: &'a crate::tempo::TempoMap,
    pub parts: &'a [crate::engine::program::PPart],
    /// The block's first sample on the timeline.
    pub pos: i64,
    /// The click sounds (playing with the click on, or counting in).
    pub on: bool,
    pub counting: bool,
    /// A plain count-in (1.5.0): the recording's start and the count
    /// there (`rt::count_step`); the words count in its meter.
    pub count_to: Option<(i64, (u32, f64))>,
    /// In Live: the part a change is queued to (-1: none).
    pub live_next: Option<i64>,
    /// The click's level (the voice follows it).
    pub gain: f32,
}

impl Player {
    pub fn say(&mut self, p: Phrase) {
        if p[0] == NONE {
            return;
        }
        self.phrase = p;
        self.word = 0;
        self.at = 0;
        self.gap = 0;
        self.active = true;
    }

    /// Whether it is saying something.
    pub fn speaking(&self) -> bool {
        self.active
    }

    /// The voice for one block, added into `out` (the click's buffer).
    pub fn run(&mut self, v: &PVoice, b: &Block, out: &mut [f32]) {
        if !b.on {
            self.active = false;
            self.announced = -1;
            return;
        }
        let len = out.len();
        // Live: a queued change is said at once (the timeline's cues do
        // not tell where Live goes).
        let mut timeline = true;
        if let Some(next) = b.live_next {
            if next >= 0 {
                timeline = false;
                if next != self.announced {
                    self.announced = next;
                    if let Some(p) = v.parts.get(next as usize) {
                        self.say(*p);
                    }
                }
            } else {
                self.announced = -1;
                // A held part loops: the cue before the next part would
                // come every pass.
                timeline = !b
                    .parts
                    .iter()
                    .any(|q| q.hold && b.pos >= q.start && b.pos < q.end);
            }
        }
        let gain = b.gain * v.gain;
        let mut k = 0usize;
        while k < len {
            let s = b.pos + k as i64;
            // Something new to say starts at this sample.
            if b.counting {
                let n = match b.count_to {
                    Some((start, cs)) if s < start => super::rt::count_back(cs, start, s)
                        .map(|n| (cs.0 as i64 - (n - 1) % cs.0 as i64) as u32),
                    _ => count_at(b.tm, s),
                };
                if let Some(w) = n.and_then(Word::number) {
                    self.say([w as u8, NONE, NONE]);
                }
            } else if timeline && s >= 0 {
                let i = v.cues.partition_point(|c| c.0 < s);
                if let Some(c) = v.cues.get(i).filter(|c| c.0 == s) {
                    self.say(c.1);
                }
            }
            // How far it can play before the next sample that may start
            // something: a count, a cue, the end of the block.
            let end = if b.counting {
                k + 1
            } else {
                let i = v.cues.partition_point(|c| c.0 <= s);
                v.cues
                    .get(i)
                    .map(|c| (c.0 - b.pos).clamp(k as i64 + 1, len as i64) as usize)
                    .unwrap_or(len)
            };
            self.play(v, &mut out[k..end], gain);
            k = end;
        }
    }

    fn play(&mut self, v: &PVoice, out: &mut [f32], gain: f32) {
        let mut i = 0;
        while self.active && i < out.len() {
            if self.gap > 0 {
                let n = self.gap.min(out.len() - i);
                self.gap -= n;
                i += n;
                continue;
            }
            let w = self.phrase.get(self.word).copied().unwrap_or(NONE);
            if w == NONE {
                self.active = false;
                break;
            }
            let data = v.bank.word(w);
            let n = (data.len().saturating_sub(self.at)).min(out.len() - i);
            for (o, x) in out[i..i + n].iter_mut().zip(&data[self.at..self.at + n]) {
                *o += x * gain;
            }
            self.at += n;
            i += n;
            if self.at >= data.len() {
                self.word += 1;
                self.at = 0;
                self.gap = (WORD_GAP_S * v.bank.rate as f32) as usize;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Change, Part, Project};
    use crate::tempo::TempoMap;

    #[test]
    fn part_names_become_phrases() {
        let t = |n: &str, i| phrase_text(&phrase_for(n, i));
        assert_eq!(t("VERSE 2", 0), "VERSE TWO");
        assert_eq!(t("Chorus", 0), "CHORUS");
        assert_eq!(t("PRE-CHORUS", 0), "PRE CHORUS");
        assert_eq!(t("verse2", 0), "VERSE TWO");
        assert_eq!(t("REFRAIN", 0), "CHORUS");
        assert_eq!(t("THE LONG DRONE", 2), "PART THREE");
        assert_eq!(t("PART 12", 0), "PART");
    }

    #[test]
    fn every_word_renders_short_and_not_silent() {
        let b = bank(48000);
        assert_eq!(b.words.len(), WORDS.len());
        for (w, d) in WORDS.iter().zip(&b.words) {
            let secs = d.len() as f32 / 48000.0;
            assert!(secs > 0.15 && secs < 0.9, "{w:?}: {secs} s");
            let peak = d.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.5 && peak <= 0.81, "{w:?}: peak {peak}");
            assert!(d.iter().all(|v| v.is_finite()));
        }
        // The cache hands out the same bank.
        assert!(Arc::ptr_eq(&b, &bank(48000)));
    }

    fn song() -> Project {
        let mut p = Project::new("cues");
        let part = |id, name: &str, start, end| Part {
            id,
            name: name.into(),
            start,
            end,
            hold: false,
            change: Change::Bar,
            fade_ms: 0,
            color: 0,
        };
        p.parts = vec![
            part(1, "INTRO", 0.0, 16.0),
            part(2, "VERSE 1", 16.0, 32.0),
            part(3, "CHORUS", 32.0, 48.0),
        ];
        p
    }

    #[test]
    fn a_cue_comes_one_bar_before_each_part_but_the_first() {
        let p = song();
        let tm = TempoMap::new(&p.time, 48000);
        let v = compile(&p, &tm, 48000.0).unwrap();
        let at: Vec<(f64, String)> = v
            .cues
            .iter()
            .map(|c| (tm.sample_to_beat(c.0 as f64), phrase_text(&c.1)))
            .collect();
        // 4/4: a bar is 4 beats.
        assert_eq!(
            at,
            vec![
                (12.0, "VERSE ONE".to_string()),
                (28.0, "CHORUS".to_string())
            ]
        );
        let mut off = p.clone();
        off.click.voice = false;
        assert!(compile(&off, &tm, 48000.0).is_none());
    }

    #[test]
    fn the_count_in_counts_each_bar_from_one() {
        let p = Project::new("c");
        let tm = TempoMap::new(&p.time, 48000);
        let beat = tm.samples_per_beat(0.0).round() as i64;
        let counts: Vec<u32> = (1..=8)
            .rev()
            .filter_map(|n| count_at(&tm, -n * beat))
            .collect();
        assert_eq!(counts, vec![1, 2, 3, 4, 1, 2, 3, 4]);
        assert_eq!(count_at(&tm, -beat + 1), None);
        // Counting in later in the song: the bar's own counts.
        let bar = 4 * beat;
        assert_eq!(count_at(&tm, 0), Some(1));
        assert_eq!(count_at(&tm, 8 * bar - 1), None);
        assert_eq!(count_at(&tm, 8 * bar), Some(1));
        assert_eq!(count_at(&tm, 8 * bar + beat), Some(2));
        assert_eq!(count_at(&tm, 8 * bar + 7), None);
    }

    #[test]
    fn the_player_speaks_at_the_cue_and_only_when_the_click_sounds() {
        let p = song();
        let tm = TempoMap::new(&p.time, 48000);
        let v = compile(&p, &tm, 48000.0).unwrap();
        let cue = v.cues[0].0;
        let run = |on: bool, live: Option<i64>| {
            let mut pl = Player::default();
            let mut heard = Vec::new();
            let mut pos = cue - 1024;
            for _ in 0..80 {
                let mut buf = [0.0f32; 512];
                pl.run(
                    &v,
                    &Block {
                        tm: &tm,
                        parts: &[],
                        pos,
                        on,
                        counting: false,
                        count_to: None,
                        live_next: live,
                        gain: 1.0,
                    },
                    &mut buf,
                );
                heard.extend_from_slice(&buf);
                pos += 512;
            }
            heard
        };
        let h = run(true, None);
        // Silent before the cue, the voice right at it.
        assert!(h[..1024].iter().all(|x| *x == 0.0));
        assert!(h[1024..1024 + 4800].iter().any(|x| x.abs() > 0.01));
        // "verse one": two words, both there.
        let words = v.bank.word(Word::Verse as u8).len() + v.bank.word(Word::One as u8).len();
        let loud = h.iter().filter(|x| x.abs() > 1e-6).count();
        assert!(loud > words / 2, "{loud} of {words}");
        // No click, no voice.
        assert!(run(false, None).iter().all(|x| *x == 0.0));
        // Live with a change queued: it says that part at once and not the
        // timeline's cue.
        let mut pl = Player::default();
        let mut buf = [0.0f32; 512];
        pl.run(
            &v,
            &Block {
                tm: &tm,
                parts: &[],
                pos: 100,
                on: true,
                counting: false,
                count_to: None,
                live_next: Some(2),
                gain: 1.0,
            },
            &mut buf,
        );
        assert!(pl.speaking());
        assert_eq!(pl.phrase, v.parts[2]);
    }
}
