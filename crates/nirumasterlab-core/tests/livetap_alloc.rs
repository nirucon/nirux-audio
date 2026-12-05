//! The live analysis tap never allocates on the audio thread. A test
//! binary of its own, so it can have its own counting allocator.
use niruaudio::shared::AtomicF32;
use nirumasterlab_core::solo::{self as listen, BandSolo};
use nirumasterlab_core::livetap::{self, TapWriter};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(ptr, layout, new) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocations() -> usize {
    ALLOCS.with(|c| c.get())
}

#[test]
fn the_tap_and_the_listen_filter_do_not_allocate() {
    let slots: Vec<AtomicF32> = (0..livetap::SLOTS).map(|_| AtomicF32::new(0.0)).collect();
    let mut w = TapWriter::new();
    let mut ls = BandSolo::new(48000.0);
    let s = nirumasterlab_core::chain::Settings::new(
        &nirumasterlab_core::params::defaults(),
        nirumasterlab_core::chain::Profile::Master,
        &nirumasterlab_core::chain::TrackTone::default(),
        0.0,
        0.0,
    );
    let mut l = vec![0.1f32; 512];
    let mut r = vec![-0.1f32; 512];
    let before = allocations();
    for i in 0..2000 {
        if i % 50 == 0 {
            livetap::request(&slots);
        }
        w.write(&slots, &l, &r, 48000.0);
        ls.process((i / 37) as u32 % listen::COUNT, &s, &mut l, &mut r);
    }
    assert_eq!(allocations(), before);
    assert!(livetap::count(&slots) > 0);
}
