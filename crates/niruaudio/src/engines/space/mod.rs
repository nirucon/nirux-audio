//! NIRUSPACE's convolution engine: the zero-latency partitioned convolver,
//! its FFT, and impulse responses (shaping, loudness, analysis and the
//! built-in spaces generated from seeds, plus the dark spaces NIRUDAMB's
//! master uses). NIRUSPACE runs them unchanged.
pub mod conv;
pub mod fft;
pub mod ir;

pub use conv::Convolver;
pub use ir::{dark_space, DarkSpace, Ir};
