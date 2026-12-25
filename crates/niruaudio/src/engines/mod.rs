//! Sound engines shared by several plugins (the `engines` feature).
//!
//! Each engine was written for one plugin and is used there unchanged; it
//! lives here so other instruments can run it too (NIRUDAMB plays NIRUDRONE's
//! drone, NIRUSOUNDSCAPES' ensembles, NIRUDELAY's echo and NIRUFX's
//! modulation on its channels and master bus; NIRUBEAT and PULSE share
//! the drum building blocks and the step clock in `beat`).
//!
//! Since 0.26 also, for NIRU 4T DARKNESS: `verb` (NIRUVERB), `tape`
//! (NIRUTAPE), `keys` (NIRUKEYS), `synth` (NIRUSYNTH), and from NIRUDAMB
//! `ambience` (the Ambience places), `sampler` (sample data and the
//! sample player) and `stretch` (the granular stretcher). The owning
//! plugins re-export them under their old module names. An engine reads its plugin's
//! parameter table (`params`), so a host plugin builds a values array from
//! that table's defaults and sets what it needs.
pub mod ambience;
pub mod beat;
pub mod dark;
pub mod drone;
pub mod echo;
pub mod ensemble;
pub mod keys;
pub mod modfx;
pub mod nam;
pub mod sampler;
pub mod space;
pub mod stretch;
pub mod synth;
pub mod tape;
pub mod verb;
