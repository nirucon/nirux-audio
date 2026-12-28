//! NIRUMASTERLAB's core, shared by the app and the plugin: the mastering
//! chain, analysis, offline render, sample rate conversion, dither,
//! deliverable rules and checks, DDP write and read, reports and project
//! files.
// DSP loops index several arrays in step; ranges read clearer there.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

pub mod ai;
pub mod analysis;
/// NIRUSAMPLE's audio buffer and repair tools (noise, hum, clicks),
/// shared from its source so both apps repair the same way.
#[path = "../../../plugins/nirusample/src/audio.rs"]
pub mod audio;
pub mod audition;
#[cfg(test)]
mod bitident;
pub mod blocks;
pub mod burn;
pub mod cd;
pub mod cdtext;
pub mod chain;
pub mod checks;
pub mod client;
pub mod codec;
pub mod codec_audition;
pub mod command;
pub mod ddp;
pub mod decode;
pub mod deliver;
#[cfg(test)]
mod detail_tests;
pub mod dither;
pub mod easy;
pub mod errorscan;
pub mod export;
pub mod filters;
pub mod flac;
pub mod flow;
pub mod inserts;
pub mod limiter;
pub mod livetap;
pub mod loudhist;
pub mod loudness;
pub mod mcp;
pub mod md5;
pub mod monitor;
pub mod mp4tag;
pub mod offline;
pub mod opustag;
pub mod os;
/// Audio output, now in the shared `niruio` crate (NIRUDAMB uses it too).
pub use niruio::audio as output;
pub mod package;
pub mod params;
pub mod pdf;
pub mod plantdocs;
pub mod presets;
pub mod project;
pub mod readiness;
pub mod refdiff;
pub mod refmatch;
pub mod render;
#[path = "../../../plugins/nirusample/src/repair.rs"]
pub mod repair;
pub mod report;
pub mod restore;
pub mod sendlist;
pub mod solo;
pub mod spots;
pub mod src;
pub mod suggest;
pub mod timeline;
pub mod toml;
pub mod tonal;
pub mod truepeak;
pub mod versions;
pub mod watch;
pub mod wav;
