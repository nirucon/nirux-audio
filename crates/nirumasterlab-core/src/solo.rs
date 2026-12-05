//! Band solo ("listen"): hear only the part of the sound one band works
//! on, while the master plays. Listening only: it is never saved, never
//! rendered and never part of a measurement. The real-time engine runs it
//! after the meters, so they keep showing the whole master.
//!
//! The multiband's own bands are soloed inside the multiband (the band
//! as it is compressed, after its crossovers); every other band is heard
//! through a filter around the band: a low-pass under a low shelf, a
//! band-pass around a bell or a dynamic band, a high-pass over a high
//! shelf or the de-esser. M/S bands are heard in their channel only (mid
//! in the centre, side as a side signal).
use crate::chain::Settings;
use crate::filters::{cascade, Coefs, Fade, Section};
use std::f64::consts::FRAC_1_SQRT_2;

/// What is soloed (0: nothing).
pub const NONE: u32 = 0;
pub const EQ_LOW: u32 = 1;
pub const EQ_MID: u32 = 2;
pub const EQ_HIGH: u32 = 3;
pub const MUD: u32 = 4;
pub const HARSH: u32 = 5;
pub const ESS: u32 = 6;
pub const MB_LOW: u32 = 7;
pub const MB_MID: u32 = 8;
pub const MB_HIGH: u32 = 9;
pub const MID_LOW: u32 = 10;
pub const MID_BELL: u32 = 11;
pub const MID_HIGH: u32 = 12;
pub const SIDE_LOW: u32 = 13;
pub const SIDE_BELL: u32 = 14;
pub const SIDE_HIGH: u32 = 15;
pub const COUNT: u32 = 16;

/// Short names (buttons) and what each one plays (hover help).
pub fn name(code: u32) -> (&'static str, &'static str) {
    match code {
        EQ_LOW => ("LOW", "Hear only what the Low shelf works on"),
        EQ_MID => ("MID", "Hear only the Mid band around Mid Hz"),
        EQ_HIGH => ("HIGH", "Hear only what the High shelf works on"),
        MUD => ("MUD", "Hear only the band Clarity watches for mud"),
        HARSH => ("HARSH", "Hear only the band Clarity watches for harshness"),
        ESS => ("ESS", "Hear only what the de-esser works on"),
        MB_LOW => ("SOLO", "Hear only the multiband's low band"),
        MB_MID => ("SOLO", "Hear only the multiband's mid band"),
        MB_HIGH => ("SOLO", "Hear only the multiband's high band"),
        MID_LOW => ("LOW", "Hear only the mid's low shelf region"),
        MID_BELL => ("BELL", "Hear only the mid's bell band"),
        MID_HIGH => ("HIGH", "Hear only the mid's high shelf region"),
        SIDE_LOW => ("LOW", "Hear only the side's low shelf region"),
        SIDE_BELL => ("BELL", "Hear only the side's bell band"),
        SIDE_HIGH => ("HIGH", "Hear only the side's high shelf region"),
        _ => ("OFF", "Hear the whole master"),
    }
}

/// The multiband band a code solos.
pub fn mb_band(code: u32) -> Option<usize> {
    match code {
        MB_LOW => Some(0),
        MB_MID => Some(1),
        MB_HIGH => Some(2),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Low(f32),
    Band(f32, f32),
    High(f32),
}

/// Which channel a listen filter plays.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Chan {
    Stereo,
    Mid,
    Side,
}

fn shape(code: u32, s: &Settings) -> Option<(Shape, Chan)> {
    let t = &s.tone;
    let d = &s.dynamics;
    let ms = &s.ms;
    let ess_chan = match d.deess_mode {
        1 => Chan::Mid,
        2 => Chan::Side,
        _ => Chan::Stereo,
    };
    Some(match code {
        EQ_LOW => (Shape::Low(t.low_freq), Chan::Stereo),
        EQ_MID => (Shape::Band(t.mid_freq, t.mid_q.max(0.3)), Chan::Stereo),
        EQ_HIGH => (Shape::High(t.high_freq), Chan::Stereo),
        MUD => (Shape::Band(d.mud_freq, 1.2), Chan::Stereo),
        HARSH => (Shape::Band(d.res_freq, 2.0), Chan::Stereo),
        ESS => (Shape::High(d.deess_freq * 0.85), ess_chan),
        MID_LOW => (Shape::Low(ms.mid.low_freq), Chan::Mid),
        MID_BELL => (Shape::Band(ms.mid.bell_freq, 1.0), Chan::Mid),
        MID_HIGH => (Shape::High(ms.mid.high_freq), Chan::Mid),
        SIDE_LOW => (Shape::Low(ms.side.low_freq), Chan::Side),
        SIDE_BELL => (Shape::Band(ms.side.bell_freq, 1.0), Chan::Side),
        SIDE_HIGH => (Shape::High(ms.side.high_freq), Chan::Side),
        _ => return None,
    })
}

fn band_pass(sr: f32, f: f32, q: f32) -> Coefs {
    let f = f.clamp(20.0, sr * 0.45);
    let w = 2.0 * std::f64::consts::PI * f as f64 / sr as f64;
    let alpha = w.sin() / (2.0 * q as f64);
    let a0 = 1.0 + alpha;
    Coefs {
        b0: alpha / a0,
        b1: 0.0,
        b2: -alpha / a0,
        a1: -2.0 * w.cos() / a0,
        a2: (1.0 - alpha) / a0,
    }
}

fn design(sr: f32, sh: Shape) -> [Coefs; 2] {
    let top = sr * 0.45;
    match sh {
        Shape::Low(f) => {
            let f = f.clamp(20.0, top);
            [
                Coefs::low_pass(sr, f, FRAC_1_SQRT_2),
                Coefs::low_pass(sr, f, FRAC_1_SQRT_2),
            ]
        }
        Shape::High(f) => {
            let f = f.clamp(20.0, top);
            [
                Coefs::high_pass(sr, f, FRAC_1_SQRT_2),
                Coefs::high_pass(sr, f, FRAC_1_SQRT_2),
            ]
        }
        Shape::Band(f, q) => {
            let c = band_pass(sr, f, q);
            [c, c]
        }
    }
}

/// The listen filter of the real-time engine. Allocation free; a change
/// fades the old choice out and the new one in (15 ms each way).
pub struct BandSolo {
    sr: f32,
    cur: u32,
    fade: Fade,
    s: [[Section; 2]; 2],
    designed: Option<(Shape, Chan)>,
}

impl BandSolo {
    pub fn new(sr: f32) -> Self {
        BandSolo {
            sr,
            cur: NONE,
            fade: Fade::new(0.0, sr, 15.0),
            s: [[Section::default(); 2]; 2],
            designed: None,
        }
    }

    /// Whether a listen filter is playing or fading.
    pub fn active(&self) -> bool {
        self.cur != NONE || self.fade.v > 0.0
    }

    pub fn reset(&mut self) {
        for ch in self.s.iter_mut() {
            for s in ch.iter_mut() {
                s.reset();
            }
        }
    }

    /// Play `code` over the master in `l`, `r` (in place).
    pub fn process(&mut self, code: u32, s: &Settings, l: &mut [f32], r: &mut [f32]) {
        let code = if code >= COUNT || mb_band(code).is_some() {
            NONE
        } else {
            code
        };
        if code == NONE && self.cur == NONE && self.fade.v <= 0.0 {
            return;
        }
        let mut sh = shape(self.cur, s);
        for i in 0..l.len() {
            // Fade out before a change, then in with the new choice.
            let target = if code == self.cur && code != NONE {
                1.0
            } else {
                0.0
            };
            let f = self.fade.next(target);
            if f <= 0.0 && code != self.cur {
                self.cur = code;
                self.reset();
                sh = shape(code, s);
            }
            if let Some(x) = sh {
                if self.designed != Some(x) {
                    let c = design(self.sr, x.0);
                    for ch in self.s.iter_mut() {
                        for (sec, c) in ch.iter_mut().zip(c) {
                            sec.c = c;
                        }
                    }
                    self.designed = Some(x);
                }
            }
            let Some((_, chan)) = sh else {
                continue;
            };
            let (a, b) = (l[i] as f64, r[i] as f64);
            let (ya, yb) = match chan {
                Chan::Stereo => (cascade(&mut self.s[0], a), cascade(&mut self.s[1], b)),
                Chan::Mid => {
                    let m = cascade(&mut self.s[0], 0.5 * (a + b));
                    (m, m)
                }
                Chan::Side => {
                    let sd = cascade(&mut self.s[0], 0.5 * (a - b));
                    (sd, -sd)
                }
            };
            let f = f as f64;
            l[i] = (a + (ya - a) * f) as f32;
            r[i] = (b + (yb - b) * f) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{Profile, TrackTone};
    use crate::params::defaults;

    fn tone(sr: f32, f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (std::f32::consts::TAU * f * i as f32 / sr).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn listening_to_the_low_band_keeps_lows_and_drops_highs() {
        let sr = 48000.0;
        let s = Settings::new(
            &defaults(),
            Profile::Master,
            &TrackTone::default(),
            0.0,
            0.0,
        );
        for (f, keep) in [(40.0, true), (5000.0, false)] {
            let mut ls = BandSolo::new(sr);
            let mut l = tone(sr, f, 48000);
            let mut r = l.clone();
            for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                ls.process(EQ_LOW, &s, a, b);
            }
            let g = rms(&l[24000..]) / rms(&tone(sr, f, 48000)[24000..]);
            if keep {
                assert!(g > 0.8, "{f}: {g}");
            } else {
                assert!(g < 0.01, "{f}: {g}");
            }
        }
    }

    #[test]
    fn nothing_soloed_is_untouched_and_off_fades_back() {
        let sr = 48000.0;
        let s = Settings::new(
            &defaults(),
            Profile::Master,
            &TrackTone::default(),
            0.0,
            0.0,
        );
        let mut ls = BandSolo::new(sr);
        let x = tone(sr, 3000.0, 4800);
        let (mut l, mut r) = (x.clone(), x.clone());
        ls.process(NONE, &s, &mut l, &mut r);
        assert_eq!(l, x);
        // Solo, then off again: after the fade the master is back, exactly.
        let (mut l, mut r) = (x.clone(), x.clone());
        ls.process(HARSH, &s, &mut l, &mut r);
        assert!(ls.active());
        let (mut l, mut r) = (x.clone(), x.clone());
        ls.process(NONE, &s, &mut l, &mut r);
        assert!(!ls.active());
        let (mut l, mut r) = (x.clone(), x.clone());
        ls.process(NONE, &s, &mut l, &mut r);
        assert_eq!(l, x);
        assert_eq!(r, x);
    }

    #[test]
    fn side_listening_plays_only_the_side() {
        let sr = 48000.0;
        let s = Settings::new(
            &defaults(),
            Profile::Master,
            &TrackTone::default(),
            0.0,
            0.0,
        );
        let mut ls = BandSolo::new(sr);
        // A centred 1 kHz tone: the side bell hears nothing of it.
        let x = tone(sr, 1000.0, 48000);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            ls.process(SIDE_BELL, &s, a, b);
        }
        assert!(rms(&l[24000..]) < 1e-3, "{}", rms(&l[24000..]));
    }
}
