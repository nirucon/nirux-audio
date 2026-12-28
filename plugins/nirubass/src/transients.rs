//! Short attack transients and hand noises derived from CC0 DI
//! recordings (`examples/extract.rs`): Karoryfer Samples' Black And Blue
//! Basses, Growlybass and Swagbass, and FreePats' Finger and Picked Bass
//! YR (Yamaha RBX). Each is high-passed, windowed and normalised, 16-bit
//! at 48 kHz. The recordings themselves are not part of NIRUBASS.

/// One clip: 16-bit little-endian samples at 48 kHz.
#[derive(Clone, Copy, Debug)]
pub struct Clip(pub &'static [u8]);

impl Clip {
    pub fn len(&self) -> usize {
        self.0.len() / 2
    }

    pub fn is_empty(&self) -> bool {
        self.0.len() < 2
    }

    #[inline]
    pub fn at(&self, i: usize) -> f32 {
        let b = self.0;
        if 2 * i + 1 >= b.len() {
            return 0.0;
        }
        i16::from_le_bytes([b[2 * i], b[2 * i + 1]]) as f32 / 32000.0
    }

    /// Linear interpolation at a fractional position.
    #[inline]
    pub fn lerp(&self, pos: f32) -> f32 {
        let i = pos as usize;
        let f = pos - i as f32;
        self.at(i) * (1.0 - f) + self.at(i + 1) * f
    }
}

pub const RATE: f32 = 48000.0;

macro_rules! clip {
    ($f:literal) => {
        Clip(include_bytes!(concat!("../data/", $f, ".raw")))
    };
}

pub static ATTACK_FINGER: [Clip; 2] = [clip!("attack-finger-1"), clip!("attack-finger-2")];
pub static ATTACK_PICK: [Clip; 2] = [clip!("attack-pick-1"), clip!("attack-pick-2")];
pub static ATTACK_JAZZ: [Clip; 2] = [clip!("attack-jazz-1"), clip!("attack-jazz-2")];
pub static ATTACK_FLAT: [Clip; 2] = [clip!("attack-flat-1"), clip!("attack-flat-2")];
pub static RELEASE: [Clip; 3] = [clip!("release-1"), clip!("release-2"), clip!("release-3")];
pub static SQUEAK: [Clip; 2] = [clip!("squeak-1"), clip!("squeak-2")];
pub static DEAD: [Clip; 2] = [clip!("dead-1"), clip!("dead-2")];
pub static HANDMUTE: [Clip; 1] = [clip!("handmute-1")];

/// A clip playing at any sample rate.
#[derive(Clone, Copy, Debug)]
pub struct Player {
    clip: Option<Clip>,
    pos: f32,
    step: f32,
    pub gain: f32,
}

impl Default for Player {
    fn default() -> Self {
        Player {
            clip: None,
            pos: 0.0,
            step: 1.0,
            gain: 0.0,
        }
    }
}

impl Player {
    pub fn start(&mut self, clip: Clip, sr: f32, gain: f32) {
        self.start_at(clip, sr, gain, 1.0);
    }

    /// Start at `speed` times the clip's own speed.
    pub fn start_at(&mut self, clip: Clip, sr: f32, gain: f32, speed: f32) {
        self.clip = Some(clip);
        self.pos = 0.0;
        self.step = RATE / sr * speed;
        self.gain = gain;
    }

    pub fn active(&self) -> bool {
        self.clip.is_some()
    }

    pub fn stop(&mut self) {
        self.clip = None;
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        let Some(c) = self.clip else {
            return 0.0;
        };
        let v = c.lerp(self.pos) * self.gain;
        self.pos += self.step;
        if self.pos as usize + 1 >= c.len() {
            self.clip = None;
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clips_are_short_and_start_and_end_quietly() {
        let all = ATTACK_FINGER
            .iter()
            .chain(&ATTACK_PICK)
            .chain(&ATTACK_JAZZ)
            .chain(&ATTACK_FLAT)
            .chain(&RELEASE)
            .chain(&SQUEAK)
            .chain(&DEAD)
            .chain(&HANDMUTE);
        let mut total = 0;
        for c in all {
            assert!(c.len() > 1000 && c.len() <= 9600, "{}", c.len());
            assert!(c.at(0).abs() < 0.05, "starts with a step");
            assert!(c.at(c.len() - 1).abs() < 0.01, "ends with a step");
            let peak = (0..c.len()).fold(0.0f32, |m, i| m.max(c.at(i).abs()));
            assert!(peak > 0.9 && peak <= 1.0, "{peak}");
            total += c.0.len();
        }
        // Small derived data only.
        assert!(total < 160_000, "{total}");
    }
}
