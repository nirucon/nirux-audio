//! NIRUIO: audio and MIDI I/O for the NIRUX audio standalone apps.
//!
//! * [`audio`]: playback through JACK (PipeWire's JACK first), ALSA or a
//!   null device, with device and buffer size choice ([`audio::Output`],
//!   [`audio::list_devices`]), and optionally audio input in the same
//!   stream ([`audio::Capture`], [`audio::list_capture_devices`],
//!   `Source::render_duplex`). NIRUMASTERLAB uses it as
//!   `nirumasterlab_core::output`.
//! * [`midi`]: MIDI input through the ALSA sequencer with real port names,
//!   "all inputs", hot-plug and automatic reconnection, per-port activity
//!   counters and a lock-free event ring for the audio thread.
//! * [`recorder`]: recording the output to a 32-bit float WAV file from the
//!   audio thread without blocking it.
//! * [`app`]: one running app per user, messages; [`clockin`]: following
//!   MIDI clock (both from NIRUDAMB, shared since 0.26).
//! * [`sync`]: NIRU SYNC, one tempo, beat and PLAY shared by the apps on
//!   this computer (and the local network); [`clockout`]: MIDI clock out
//!   on that timeline (since 0.31).
//! * [`multi`]: a multi-channel duplex stream (N inputs, main and cue
//!   outputs) for NIRUDAW, through JACK or the stereo `audio::Output`.
//! * [`ring`]: the lock-free single-producer, single-consumer ring under
//!   both.
//!
//! Nothing links against a sound library at build time: libjack and
//! libasound are opened with `dlopen` when they are first needed, so the
//! build needs no `-dev` package and an app starts on a machine that has
//! neither (it then plays to the null device and has no MIDI).
//!
//! # Tests
//!
//! `cargo test -p niruio --release` runs everywhere. The MIDI test makes
//! its own virtual keyboard (an ALSA sequencer client named
//! "niruio-test") and skips itself without `/dev/snd/seq`. The JACK tests
//! talk to whatever server `XDG_RUNTIME_DIR` leads to, so run them against
//! a private PipeWire with a dummy driver and no sound card
//! (`test-pipewire.conf` in this crate):
//!
//! ```text
//! export XDG_RUNTIME_DIR=$HOME/build/pw-test/run   # an empty 0700 folder
//! pipewire -c "$PWD/crates/niruio/test-pipewire.conf" &
//! NIRUIO_TEST_JACK=1 cargo test -p niruio --release
//! ```
//!
//! Every test that opens JACK runs only with `NIRUIO_TEST_JACK=1` (the
//! buffer and device test asks for 256 frames and connects to a stand-in
//! playback client; the duplex test captures a feeder client's ports, loses
//! them and reconnects), so a plain `cargo test` never joins a live
//! desktop's audio graph. The capture tests without JACK use alsa-lib's
//! `null` PCM and the null backend's test tone, never a sound card.

pub mod app;
pub mod audio;
pub mod clockin;
pub mod clockout;
pub mod midi;
pub use audio::multi;
pub mod recorder;
pub mod ring;
pub mod sync;
pub mod syncapp;

/// Counts heap allocations per thread in this crate's tests, to check
/// that the real-time paths allocate nothing.
#[cfg(test)]
pub(crate) mod alloc_count {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<u64> = const { Cell::new(0) };
    }

    struct Counting;

    // SAFETY: forwards to the system allocator; the counter is a plain
    // thread-local Cell (const-initialised, so it never allocates).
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
    }

    #[global_allocator]
    static A: Counting = Counting;

    /// Allocations, frees and reallocations on this thread so far.
    pub fn this_thread() -> u64 {
        COUNT.with(|c| c.get())
    }
}
