//! NIRUDAW: the lean DAW of the NIRUX audio suite. See docs/NIRUDAW-DESIGN.md.
// 1.5.1 align
pub mod align;
pub mod arrange;
pub mod assist; // 1.6.0 assist
pub mod audioedit;
pub mod audiotools;
pub mod autowrite;
pub mod bass; // 1.12.0 bass
pub mod bass_sounds; // 1.12.0 bass sounds
pub mod bassfollow; // 1.12.0 bass-follow
pub mod capture; // 1.9.0 hw
pub mod ccshape;
pub mod clipfx;
pub mod cpuwake; // 1.15 perf
pub mod texture; // 1.10.0 texture
                 // 1.5.2 toms
pub mod cleanmic;
pub mod comp;
pub mod comps; // 1.11.0 proj
pub mod control;
pub mod controllers;
pub mod cues; // 1.6.1 outs
              // 1.10.0 denoise
pub mod dehum;
pub mod denoise;
pub mod devices;
pub mod dropimport; // 1.11.0 proj
pub mod drumkit; // 1.7.0 kit
pub mod drummer; // 1.16 drummer
pub mod drumsmidi; // 1.5.2 drums
pub mod editx; // 1.19 editx
#[cfg(test)]
mod editx_tests; // 1.19 editx
pub mod engine;
pub mod export;
pub mod feel; // 1.16 feel
#[cfg(test)]
mod feel_tests; // 1.16 feel
pub mod flac;
pub mod folders; // 1.6.2 folders
pub mod generate;
pub mod glue; // 1.6.2 snap
pub mod groove;
pub mod groups;
pub mod humanvel; // 1.17 human velocities
pub mod hwinsert; // 1.9.0 hw
pub mod iomap; // 1.6.5 io
pub mod ipc;
pub mod keepdi;
pub mod links;
pub mod loading;
// 1.8.0 master
pub mod macros;
pub mod masters;
// 1.5.2 perf-ui
pub mod loopback;
pub mod machine;
pub mod mediatools;
pub mod midiedit;
pub mod mirror;
pub mod mixlevel; // 1.17 mix
pub mod mixversions; // 1.17 mix
pub mod model;
// 1.6.1 mod
pub mod modulate;
pub mod mp3;
pub mod notetools;
pub mod ops;
pub mod outs; // 1.6.1 outs
pub mod overdub;
pub mod plugins;
#[cfg(test)]
pub(crate) mod presetcheck; // 1.8.0 strips
pub mod project;
pub mod projtemplates; // 1.11.0 proj
pub mod punch;
pub mod pwgraph; // 1.17 graph check
pub mod quantize; // 1.11.0 quant2
pub mod quitsig; // 1.12.1 quit
pub mod recjournal; // 1.20 recover
pub mod recmode;
pub mod recsafety;
pub mod refs; // 1.20 refs
pub mod release; // 1.19 export
pub mod retime;
pub mod rpp;
pub mod scales;
pub mod session; // 1.17 session
                 // 1.5.2 lyrics
pub mod kits; // 1.20 kits
pub mod lyricsync;
pub mod setlist;
pub mod smf;
pub mod songs;
pub mod soundcheck;
pub mod stems; // 1.21 stems
pub mod strip;
pub mod strips; // 1.8.0 strips
pub mod taketools;
pub mod templates;
pub mod tempo;
pub mod tempofrom; // 1.11.0 tempo-from
pub mod timingcli; // 1.11.0 quant2
pub mod trigger; // 1.13.0 trigger
                 // 1.5.1 tune
pub mod tuning;
pub mod ui;
pub mod userlib; // 1.17 library sync
pub mod variation;
pub mod vault;
pub mod views; // 1.6.2 sizes
pub mod vocal;
pub mod warp; // 1.10.0 quant

/// Counts heap allocations per thread in tests, to prove the audio
/// thread allocates nothing.
#[cfg(test)]
pub(crate) mod alloc_count {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<u64> = const { Cell::new(0) };
    }

    struct Counting;

    // SAFETY: forwards to the system allocator; the counter is a
    // const-initialised thread-local Cell (it never allocates).
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.dealloc(p, l)
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.realloc(p, l, n)
        }
        unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.alloc_zeroed(l)
        }
    }

    #[global_allocator]
    static A: Counting = Counting;

    /// Allocations, frees and reallocations on this thread so far.
    pub fn this_thread() -> u64 {
        COUNT.with(|c| c.get())
    }
}
