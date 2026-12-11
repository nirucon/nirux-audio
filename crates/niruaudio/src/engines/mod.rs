//! Sound engines shared by several plugins (the `engines` feature).
//!
//! Each engine was written for one plugin and is used there unchanged; it
//! lives here so other instruments can run it too (NIRUDAMB plays NIRUDRONE's
//! drone, NIRUSOUNDSCAPES' ensembles, NIRUDELAY's echo and NIRUFX's
//! modulation on its channels and master bus; NIRUBEAT and PULSE share
//! the drum building blocks and the step clock in `beat`). An engine reads its plugin's
//! parameter table (`params`), so a host plugin builds a values array from
//! that table's defaults and sets what it needs.
pub mod beat;
pub mod dark;
pub mod drone;
pub mod echo;
pub mod ensemble;
pub mod modfx;
pub mod space;
