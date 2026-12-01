//! NIRUMASTERLAB's core, shared by the app and the plugin: the mastering
//! chain, analysis, offline render, sample rate conversion, dither,
//! deliverable rules and checks, DDP write and read, reports and project
//! files.
// DSP loops index several arrays in step; ranges read clearer there.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

pub mod analysis;
/// NIRUSAMPLE's audio buffer and repair tools (noise, hum, clicks),
/// shared from its source so both apps repair the same way.
#[path = "../../../plugins/nirusample/src/audio.rs"]
pub mod audio;
#[path = "../../../plugins/nirusample/src/repair.rs"]
pub mod repair;
pub mod blocks;
pub mod burn;
pub mod cd;
pub mod cdtext;
pub mod chain;
pub mod checks;
pub mod codec;
pub mod ddp;
pub mod decode;
pub mod deliver;
pub mod dither;
pub mod errorscan;
pub mod filters;
pub mod flac;
pub mod limiter;
pub mod loudness;
pub mod md5;
pub mod monitor;
pub mod offline;
pub mod os;
pub mod output;
pub mod params;
pub mod pdf;
pub mod plantdocs;
pub mod presets;
pub mod project;
pub mod render;
pub mod report;
pub mod src;
pub mod timeline;
pub mod tonal;
pub mod watch;
pub mod toml;
pub mod truepeak;
pub mod wav;
