//! The format wrappers. `export_plugin!(Type)` exports CLAP, VST3 and LV2
//! entry points for one plugin from the same shared library.
pub mod clap;
pub mod lv2;
pub mod vst3;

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

            #[no_mangle]
            pub extern "C" fn lv2ui_descriptor(index: u32) -> *const ::std::ffi::c_void {
                $crate::wrap::lv2::ui_descriptor::<$t>(index)
            }
        }
    };
}
