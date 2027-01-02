//! The sound: the compiled program, the audio thread, media, recording
//! and the engine's own DSP. See docs/NIRUDAW-DESIGN.md, 4.
pub mod ahead; // 1.18 antic
pub mod bench; // 1.15 perf
pub mod dsp;
pub mod heat;
pub mod host;
pub mod media;
pub mod modrt; // 1.6.1 mod
pub mod monitor; // 1.6.1 outs
pub mod perfgate; // 1.17 perf gate
pub mod pool;
pub mod prefetch; // 1.10.1
pub mod program;
pub mod queue;
pub mod rt;
pub mod topo; // 1.5.2 perf-dsp
pub mod tuner;
pub mod voice;

#[cfg(test)]
mod tests;
// 1.6.1 mod
#[cfg(test)]
mod mod_tests;
// 1.5.2 perf-dsp
#[cfg(test)]
mod simd_tests;

#[cfg(test)]
mod punch_tests;

#[cfg(test)]
mod tempo_tests;
// 1.5.0 groove
#[cfg(test)]
mod groove_tests;
// 1.5.2 perf-ahead
#[cfg(test)]
mod ahead_tests;
// 1.18 antic
#[cfg(test)]
mod antic_tests;
// 1.6.1 route
#[cfg(test)]
mod route_tests;
// 1.6.1 outs
#[cfg(test)]
mod outs_tests;
// 1.6.1 int: the STUDIO features together.
#[cfg(test)]
mod studio_tests;
// 1.6.2 snap: GLUE sounds like what it replaces.
#[cfg(test)]
mod glue_tests;
// 1.6.2 folders
#[cfg(test)]
mod folder_tests;
// 1.6.4 click
#[cfg(test)]
mod click_tests;
// 1.19 browse
#[cfg(test)]
mod preview_tests;
// 1.7.0 timing
#[cfg(test)]
mod timing_tests;
// 1.16 feel
#[cfg(test)]
mod feel_tests;
// 1.9.0 hw
#[cfg(test)]
mod hw_tests;
// 1.19 mix + cpu
#[cfg(test)]
mod fxmix_tests;
