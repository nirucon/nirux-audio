//! niruaudio: the shared kit of the NIRUX audio plugins.
//!
//! A plugin implements [`plugin::Plugin`] once (parameters, DSP, presets
//! and an [`gui::EditorSpec`]); `export_plugin!` turns it into CLAP, VST3
//! and LV2 from the same shared library, with the NIRUX themed editor.
// Drawing calls take coordinates and colours; DSP types have `next`.
#![allow(clippy::too_many_arguments, clippy::should_implement_trait)]

#[cfg(feature = "decoders")]
pub mod audiofile;
pub mod audiotext;
pub mod browser;
pub mod cost;
#[cfg(feature = "snap")]
pub mod devtools;
pub mod drumpack;
pub mod dsp;
#[cfg(feature = "engines")]
pub mod engines;
pub mod filebrowse;
pub mod files;
/// 1.21: compressed audio for imports, gapless, with its title tag.
#[cfg(feature = "decoders")]
pub mod gapless;
pub mod gui;
pub mod hw;
pub mod idle;
pub mod music;
pub mod outboard;
pub mod packs;
pub mod param;
pub mod plugin;
pub mod preset;
pub mod preview;
#[cfg(feature = "snap")]
pub mod rack;
#[cfg(all(feature = "decoders", feature = "engines"))]
pub mod samplekit;
pub mod settle;
pub mod sfz;
pub mod shared;
pub mod simd;
#[cfg(feature = "stream")]
pub mod stream;
pub mod wav;
pub mod wrap;
