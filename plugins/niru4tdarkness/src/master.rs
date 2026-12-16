//! The master bus. PLACEHOLDER until the reverb and tape engines are
//! shared: the sends are summed in plainly and the output is clamped.
use crate::params::*;
use niruaudio::dsp::db_to_gain;

pub struct Master {
    _sr: f32,
}

impl Master {
    pub fn new(sr: f32) -> Self {
        Master { _sr: sr }
    }
    pub fn reset(&mut self) {}
    pub fn idle(&self) -> bool {
        true
    }
    pub fn kill_tails(&mut self) {}
    pub fn tail_s(v: &[f32]) -> f32 {
        v[REV_DECAY] * 0.001
    }
    pub fn glue_gr(&self) -> f32 {
        0.0
    }
    pub fn limit_gr(&self) -> f32 {
        0.0
    }
    pub fn freeze_level(&self) -> f32 {
        0.0
    }
    pub fn process(
        &mut self,
        v: &[f32],
        _bpm: f64,
        l: &mut [f32],
        r: &mut [f32],
        a: (&[f32], &[f32]),
        b: (&[f32], &[f32]),
    ) {
        let g = db_to_gain(v[MASTER]);
        let c = db_to_gain(v[CEILING]);
        for i in 0..l.len() {
            l[i] = ((l[i] + 0.3 * (a.0[i] + b.0[i])) * g).clamp(-c, c);
            r[i] = ((r[i] + 0.3 * (a.1[i] + b.1[i])) * g).clamp(-c, c);
        }
    }
}
