//! NIRUDARK's effect modules (grain cloud, smear, abyss pitch, metal,
//! catacomb, rust, ritual voice, reverse swell, static, tremor, spectral
//! freeze), the small DSP pieces they share and what their four controls
//! mean. NIRUDARK runs them in its slots; NIRUDAMB runs them on its
//! channels and master bus.
pub mod modules;
pub mod params;
pub mod util;
