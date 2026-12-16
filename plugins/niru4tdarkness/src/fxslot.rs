//! A track's effect slot (`params::FX_TYPES`): tape, BBD chorus, lo-fi,
//! soft drive, spring reverb, freeze and granular.
//!
//! PLACEHOLDER: passes the sound through. The API is the contract the
//! track uses: `process` gets the kind and amount every slice and must
//! change kinds without a click (fade the old one out, the new one in).

/// What an effect may follow besides its amount.
pub struct FxCtx {
    pub bpm: f64,
    /// The track's Motion and Texture macros, 0..1.
    pub motion: f32,
    pub texture: f32,
}

pub struct FxSlot {
    _sr: f32,
    _seed: u32,
}

impl FxSlot {
    pub fn new(sr: f32, seed: u32) -> Self {
        FxSlot {
            _sr: sr,
            _seed: seed,
        }
    }
    pub fn reset(&mut self) {}
    /// Nothing rings inside.
    pub fn idle(&self) -> bool {
        true
    }
    /// The longest tail of an effect kind (seconds).
    pub fn tail_s(&self, _kind: usize) -> f32 {
        0.0
    }
    /// Process a slice in place (at most `engine::CHUNK` samples).
    pub fn process(
        &mut self,
        _kind: usize,
        _amount: f32,
        _ctx: &FxCtx,
        _l: &mut [f32],
        _r: &mut [f32],
    ) {
    }
}
