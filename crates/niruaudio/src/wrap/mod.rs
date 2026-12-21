//! The format wrappers. `export_plugin!(Type)` exports CLAP, VST3 and LV2
//! entry points for one plugin from the same shared library.
pub mod clap;
pub mod lv2;
pub mod vst3;

use crate::plugin::Plugin;
use std::ffi::{c_char, CStr, CString};
use std::sync::OnceLock;

pub fn describe<P: Plugin>() -> *const c_char {
    static D: OnceLock<CString> = OnceLock::new();
    D.get_or_init(|| {
        let i = P::info();
        CString::new(format!(
            "{}\t{}\t{}",
            i.name,
            i.slug,
            if P::lv2() { 1 } else { 0 }
        ))
        .unwrap_or_default()
    })
    .as_ptr()
}

/// The note names as a REAPER note-name file.
pub fn note_names<P: Plugin>() -> *const c_char {
    static D: OnceLock<CString> = OnceLock::new();
    D.get_or_init(|| {
        let names = P::note_names();
        let mut t = String::new();
        if !names.is_empty() {
            t.push_str(&format!(
                "# MIDI note/CC name map\n# {} by NIRUX AUDIO\n",
                P::info().name
            ));
            for (k, n) in names {
                t.push_str(&format!("{k} {n}\n"));
            }
        }
        CString::new(t).unwrap_or_default()
    })
    .as_ptr()
}

/// # Safety
/// `dir` must be a valid C string.
pub unsafe fn write_lv2<P: Plugin>(dir: *const c_char) -> bool {
    if dir.is_null() {
        return false;
    }
    let dir = std::path::PathBuf::from(CStr::from_ptr(dir).to_string_lossy().into_owned());
    let so = format!("{}.so", P::info().slug);
    lv2::lv2_ttl::<P>(&so)
        .into_iter()
        .all(|(file, text)| std::fs::write(dir.join(file), text).is_ok())
}

/// Factory preset `index` as saved state text, for the test tools (the
/// quality gate loads every preset through the format's state interface).
/// Null past the last preset.
pub fn preset_state<P: Plugin>(index: u32) -> *const c_char {
    static D: OnceLock<Vec<CString>> = OnceLock::new();
    let all = D.get_or_init(|| {
        P::factory_presets()
            .iter()
            .map(|text| {
                let p = crate::preset::parse_preset(P::params(), text, true);
                let shared = crate::plugin::new_shared::<P>();
                shared.apply(&p.values, &p.name, false);
                for &slot in P::preset_strings() {
                    if let Some(key) = P::strings().get(slot) {
                        shared.set_string(slot, &p.string_path(key));
                    }
                }
                if let Some(d) = p.data.as_ref().filter(|_| P::presets_load_data()) {
                    shared.set_data_hex(d);
                }
                CString::new(crate::plugin::save_state::<P>(&shared)).unwrap_or_default()
            })
            .collect()
    });
    all.get(index as usize)
        .map(|c| c.as_ptr())
        .unwrap_or(std::ptr::null())
}

/// Exports the plugin's CLAP, VST3 and LV2 entry points. With the
/// feature `embed` (NIRUDAW, which links every plugin into one program) it
/// exports nothing: the entry points of 37 plugins would collide.
#[cfg(feature = "embed")]
#[macro_export]
macro_rules! export_plugin {
    ($t:ty) => {};
}

#[cfg(not(feature = "embed"))]
#[macro_export]
macro_rules! export_plugin {
    ($t:ty) => {
        #[doc(hidden)]
        pub mod __niruaudio_export {
            #[allow(unused_imports)]
            use super::*;
            #[no_mangle]
            #[used]
            #[allow(non_upper_case_globals)]
            pub static clap_entry: $crate::wrap::clap::Entry = $crate::wrap::clap::entry::<$t>();

            #[no_mangle]
            pub extern "system" fn GetPluginFactory() -> *mut ::std::ffi::c_void {
                $crate::wrap::vst3::factory::<$t>()
            }

            #[no_mangle]
            pub extern "system" fn ModuleEntry(_: *mut ::std::ffi::c_void) -> bool {
                true
            }

            #[no_mangle]
            pub extern "system" fn ModuleExit() -> bool {
                true
            }

            #[no_mangle]
            pub extern "C" fn lv2_descriptor(index: u32) -> *const ::std::ffi::c_void {
                $crate::wrap::lv2::descriptor::<$t>(index)
            }

            /// For the build tools: "NAME\tslug\tLV2 (1 or 0)".
            #[no_mangle]
            pub extern "C" fn niruaudio_describe() -> *const ::std::ffi::c_char {
                $crate::wrap::describe::<$t>()
            }

            /// For the build tools: a REAPER MIDI note-name file ("" if none).
            #[no_mangle]
            pub extern "C" fn niruaudio_note_names() -> *const ::std::ffi::c_char {
                $crate::wrap::note_names::<$t>()
            }

            /// For the build tools: write the LV2 Turtle files into `dir`.
            #[no_mangle]
            pub unsafe extern "C" fn niruaudio_write_lv2(dir: *const ::std::ffi::c_char) -> bool {
                $crate::wrap::write_lv2::<$t>(dir)
            }

            /// For the test tools: factory preset `index` as state text (null past the end).
            #[no_mangle]
            pub extern "C" fn niruaudio_preset_state(index: u32) -> *const ::std::ffi::c_char {
                $crate::wrap::preset_state::<$t>(index)
            }

            #[no_mangle]
            pub extern "C" fn lv2ui_descriptor(index: u32) -> *const ::std::ffi::c_void {
                $crate::wrap::lv2::ui_descriptor::<$t>(index)
            }
        }
    };
}
