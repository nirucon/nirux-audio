//! Bounce, like a cassette four-track: the chosen tracks are recorded
//! (after their faders, before the master) for a number of bars from the
//! next bar line into one track, which then plays the recording as its
//! Tape Loop in step with the song; the other tracks are freed (muted and
//! disarmed) for new parts. The recording is kept in the project or
//! session (the track's bounce text slot).
//!
//! The editor asks (scope `BOUNCE_REQ`); the loader thread makes the
//! buffer and hands it to the audio thread, which records into it and
//! hands it back; the loader saves it and sets the tracks up.
use crate::engine::{scope, sget, sset, Global};
use crate::loader::{Audio, Hand};
use crate::params::*;
use niruaudio::engines::sampler::SampleData;
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;

pub const ST_IDLE: f32 = 0.0;
pub const ST_PREPARE: f32 = 1.0;
pub const ST_ARMED: f32 = 2.0;
pub const ST_REC: f32 = 3.0;
pub const ST_SAVING: f32 = 4.0;
pub const ST_DONE: f32 = 5.0;
pub const ST_ERROR: f32 = 6.0;

/// The longest bounce (seconds): what a project keeps comfortably.
pub const MAX_SECONDS: f64 = 32.0;

pub struct Capture {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub frames: usize,
    pub pos: usize,
    /// The tracks taken (bits) and the one receiving.
    pub mask: u8,
    pub target: usize,
    pub bars: f64,
    pub loop_beats: f64,
    pub start_beat: f64,
    pub rate: f32,
    pub cancelled: bool,
}

pub struct Bounce {
    cap: Option<Box<Capture>>,
    recording: bool,
    state: f32,
    progress: f32,
}

impl Default for Bounce {
    fn default() -> Self {
        Self::new()
    }
}

impl Bounce {
    pub fn new() -> Self {
        Bounce {
            cap: None,
            recording: false,
            state: ST_IDLE,
            progress: 0.0,
        }
    }

    /// A bounce is waiting or recording.
    pub fn busy(&self) -> bool {
        self.cap.is_some()
    }

    fn hand_back(&mut self, hand: &Hand) {
        if self.cap.is_none() {
            return;
        }
        if let Ok(mut out) = hand.bounce_out.try_lock() {
            if out.is_none() {
                *out = self.cap.take();
                self.recording = false;
            }
        }
    }

    /// Audio thread, per slice: pick up a prepared buffer, start at the
    /// bar line, record the chosen tracks, hand the buffer back.
    pub fn capture<'a>(
        &mut self,
        g: &Global,
        sr: f32,
        len: usize,
        track: impl Fn(usize) -> (&'a [f32], &'a [f32]),
        shared: &Shared,
        hand: &Hand,
    ) {
        if self.cap.is_none() {
            if let Ok(mut inb) = hand.bounce_in.try_lock() {
                if let Some(c) = inb.take() {
                    self.cap = Some(c);
                    self.recording = false;
                    self.state = ST_ARMED;
                    self.progress = 0.0;
                }
            }
            if self.cap.is_none() {
                return;
            }
        }
        if hand.cancel.swap(false, Ordering::AcqRel) {
            if let Some(c) = self.cap.as_mut() {
                c.cancelled = true;
            }
            self.state = ST_IDLE;
        }
        let Some(c) = self.cap.as_mut() else {
            return;
        };
        if c.cancelled || c.pos >= c.frames {
            self.hand_back(hand);
            return;
        }
        let mut from = 0;
        if !self.recording {
            let spb = sr as f64 * 60.0 / g.bpm.max(1.0);
            if g.playing {
                let bar = g.bar_beats.max(0.25);
                let next = (g.beats / bar).ceil() * bar;
                let wait = ((next - g.beats) * spb).round() as usize;
                if wait >= len {
                    return;
                }
                from = wait;
                c.start_beat = next;
            } else {
                c.start_beat = g.beats;
            }
            c.loop_beats = c.bars * g.bar_beats;
            c.rate = sr;
            self.recording = true;
            self.state = ST_REC;
        }
        for i in from..len {
            if c.pos >= c.frames {
                break;
            }
            let (mut a, mut b) = (0.0, 0.0);
            for t in 0..TRACKS {
                if c.mask & (1 << t) != 0 {
                    let (l, r) = track(t);
                    a += l[i];
                    b += r[i];
                }
            }
            c.l[c.pos] = a;
            c.r[c.pos] = b;
            c.pos += 1;
        }
        self.progress = c.pos as f32 / c.frames.max(1) as f32;
        if c.pos >= c.frames {
            self.state = ST_SAVING;
            self.hand_back(hand);
        }
        let _ = shared;
    }

    /// The editor's view (audio thread, with the meters).
    pub fn publish(&self, s: &Shared) {
        if self.cap.is_some() {
            sset(s, scope::BOUNCE_STATE, self.state);
            sset(s, scope::BOUNCE_PROGRESS, self.progress);
        }
    }
}

/// The tracks a bounce takes (bits), from the four toggles.
pub fn mask_of(v: &[f32]) -> u8 {
    let mut m = 0;
    for t in 0..TRACKS {
        if v[BOUNCE_FROM + t] >= 0.5 {
            m |= 1 << t;
        }
    }
    m
}

/// How many bars fit (the asked number, halved until under the limit).
pub fn fit_bars(bars: f64, bar_beats: f64, bpm: f64) -> f64 {
    let mut b = bars;
    while b > 1.0 && b * bar_beats * 60.0 / bpm.max(1.0) > MAX_SECONDS {
        b *= 0.5;
    }
    b
}

/// Text for a track's bounce slot: a header line and the audio.
pub fn encode(c: &Capture) -> Result<String, String> {
    let body = codec_encode(&c.l[..c.pos], &c.r[..c.pos], c.rate)?;
    Ok(format!(
        "4TB1 {} {} {}\n{}",
        c.rate, c.loop_beats, c.start_beat, body
    ))
}

pub fn decode(text: &str) -> Result<Audio, String> {
    let (head, body) = text.split_once('\n').ok_or("not a bounce")?;
    let mut it = head.split_whitespace();
    if it.next() != Some("4TB1") {
        return Err("not a bounce".into());
    }
    let mut num = || -> Result<f64, String> {
        it.next()
            .and_then(|s| s.parse::<f64>().ok())
            .ok_or_else(|| "a damaged bounce".to_string())
    };
    let rate = num()? as f32;
    let loop_beats = num()?;
    let start_beat = num()?;
    let a = niruaudio::audiotext::decode(body).ok_or("a damaged bounce")?;
    let _ = rate;
    Ok(Audio {
        data: SampleData {
            l: a.l,
            r: a.r,
            rate: a.rate,
            path: String::new(),
            ..Default::default()
        },
        loop_beats,
        start_beat,
        name: "BOUNCE".into(),
    })
}

fn codec_encode(l: &[f32], r: &[f32], rate: f32) -> Result<String, String> {
    let t = niruaudio::audiotext::encode(&niruaudio::audiotext::LoopAudio {
        l: l.to_vec(),
        r: r.to_vec(),
        rate,
    });
    if t.len() > niruaudio::audiotext::KEEP_MAX_CHARS {
        return Err("too long to keep".into());
    }
    Ok(t)
}

/// The loader's part, every pass: make a buffer when asked, cancel,
/// save a finished bounce and set the tracks up.
pub fn service(shared: &Shared, hand: &Hand) {
    let req = sget(shared, scope::BOUNCE_REQ);
    if req >= 0.5 {
        sset(shared, scope::BOUNCE_REQ, 0.0);
        if req >= 1.5 {
            if let Some(mut inb) = crate::loader::lock_soft(&hand.bounce_in) {
                inb.take();
            }
            hand.cancel.store(true, Ordering::Release);
            sset(shared, scope::BOUNCE_STATE, ST_IDLE);
            shared.set_status("Bounce cancelled");
        } else {
            prepare(shared, hand);
        }
    }
    let done = crate::loader::lock_soft(&hand.bounce_out).and_then(|mut o| o.take());
    if let Some(c) = done {
        if c.cancelled || c.pos == 0 {
            sset(shared, scope::BOUNCE_STATE, ST_IDLE);
            return;
        }
        finish(shared, &c);
    }
}

fn prepare(shared: &Shared, hand: &Hand) {
    let v = shared.snapshot();
    let mask = mask_of(&v);
    let target = (v[BOUNCE_TO] as usize).min(TRACKS - 1);
    if mask == 0 {
        sset(shared, scope::BOUNCE_STATE, ST_ERROR);
        shared.set_status("Bounce: choose the tracks to take");
        return;
    }
    let bpm = match sget(shared, scope::BPM) {
        b if b > 1.0 => b as f64,
        _ => v[TEMPO] as f64,
    };
    let bar_beats = match sget(shared, scope::BAR_BEATS) {
        b if b > 0.1 => b as f64,
        _ => 4.0,
    };
    let asked = BOUNCE_BAR_N[(v[BOUNCE_LEN] as usize).min(BOUNCE_BAR_N.len() - 1)];
    let bars = fit_bars(asked, bar_beats, bpm);
    let sr = match sget(shared, scope::SR) {
        s if s > 1000.0 => s,
        _ => 48000.0,
    };
    let frames = (bars * bar_beats * 60.0 / bpm * sr as f64).round() as usize;
    let c = Box::new(Capture {
        l: vec![0.0; frames],
        r: vec![0.0; frames],
        frames,
        pos: 0,
        mask,
        target,
        bars,
        loop_beats: bars * bar_beats,
        start_beat: 0.0,
        rate: sr,
        cancelled: false,
    });
    hand.cancel.store(false, Ordering::Release);
    if let Some(mut inb) = crate::loader::lock_soft(&hand.bounce_in) {
        *inb = Some(c);
    }
    sset(shared, scope::BOUNCE_STATE, ST_PREPARE);
    sset(shared, scope::BOUNCE_PROGRESS, 0.0);
    if bars < asked {
        shared.set_status(&format!(
            "Bounce: {} bars fit at this tempo (32 s at most)",
            bars
        ));
    }
}

fn names(mask: u8) -> String {
    (0..TRACKS)
        .filter(|t| mask & (1 << t) != 0)
        .map(|t| (t + 1).to_string())
        .collect::<Vec<_>>()
        .join("+")
}

fn finish(shared: &Shared, c: &Capture) {
    let text = match encode(c) {
        Ok(t) => t,
        Err(e) => {
            sset(shared, scope::BOUNCE_STATE, ST_ERROR);
            shared.set_status(&format!("Bounce: {e}"));
            return;
        }
    };
    let v = shared.snapshot();
    let t = c.target;
    // The receiving track plays the recording plainly, in step.
    let mut sa = 0.0f32;
    let mut sb = 0.0f32;
    let mut n = 0.0f32;
    for s in 0..TRACKS {
        if c.mask & (1 << s) != 0 {
            sa += v[tp(s, T_SEND_A)];
            sb += v[tp(s, T_SEND_B)];
            n += 1.0;
        }
    }
    let set = |row: usize, x: f32| shared.set_from_audio(tp(t, row), x);
    shared.set_string(STR_BOUNCE + t, &text);
    set(T_SOURCE, SRC_TAPE as f32);
    set(T_VARIANT, 0.0);
    set(T_DARKNESS, 0.0);
    set(T_MOTION, 0.0);
    set(T_TEXTURE, 0.0);
    set(T_LENGTH, 100.0);
    set(T_CUTOFF, 18000.0);
    set(T_RESO, 0.0);
    set(T_ATTACK, 1.0);
    set(T_SUSTAIN, 100.0);
    set(T_RELEASE, 200.0);
    set(T_OCTAVE, 3.0);
    set(T_TUNE, 0.0);
    set(T_FX1, 0.0);
    set(T_FX2, 0.0);
    set(T_TRIM, 0.0);
    set(T_EQ_LOW, 0.0);
    set(T_EQ_MID, 0.0);
    set(T_EQ_HIGH, 0.0);
    set(T_PAN, 0.0);
    set(T_FADER, 0.0);
    set(T_MUTE, 0.0);
    set(T_SEND_A, sa / n.max(1.0));
    set(T_SEND_B, sb / n.max(1.0));
    let freed = c.mask & !(1 << t);
    for s in 0..TRACKS {
        if freed & (1 << s) != 0 {
            shared.set_from_audio(tp(s, T_MUTE), 1.0);
            shared.set_from_audio(tp(s, T_ARM), 0.0);
        }
    }
    shared.mark_dirty();
    sset(shared, scope::BOUNCE_STATE, ST_DONE);
    shared.set_status(&if freed != 0 {
        format!(
            "Bounced {} to track {} ({} bars); {} free",
            names(c.mask),
            t + 1,
            c.bars,
            names(freed)
        )
    } else {
        format!(
            "Bounced {} to track {} ({} bars)",
            names(c.mask),
            t + 1,
            c.bars
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_bounces_are_shortened_to_fit() {
        assert_eq!(fit_bars(8.0, 4.0, 120.0), 8.0); // 16 s
        assert_eq!(fit_bars(32.0, 4.0, 60.0), 8.0); // 32 s
        assert_eq!(fit_bars(1.0, 4.0, 5.0), 1.0);
    }
}
