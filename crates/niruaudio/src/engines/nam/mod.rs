//! NIRUNAM's amp engine (Neural Amp Modeler captures, impulse responses,
//! the loader and the lock-free mailbox), shared since 0.49 so NIRURIG can
//! play a NAM capture in its amp slot. NIRUNAM re-exports these modules
//! under their old names (`nirunam::nam` is `model`).
pub mod cab;
pub mod delay;
pub mod engine;
pub mod json;
pub mod model;
pub mod resample;
pub mod wav;
