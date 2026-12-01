//! The monitor section and the calibration noise never allocate on the
//! audio thread. A test binary of its own, so it can have its own
//! counting allocator (the library's tests already install one).
use nirumasterlab_core::monitor::{Monitor, MonitorMode, MonitorSettings, NoiseRoute, PinkNoise};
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
fn monitor_process_does_not_allocate() {
    let mut m = Monitor::new(48000.0);
    let mut p = PinkNoise::new(1, -20.0);
    let mut l = vec![0.0f32; 256];
    let mut r = vec![0.0f32; 256];
    let modes = [
        MonitorMode::Stereo,
        MonitorMode::Mono,
        MonitorMode::Mid,
        MonitorMode::Side,
        MonitorMode::Swap,
    ];
    let mut s = MonitorSettings::default();
    let before = allocations();
    for i in 0..400 {
        s.mode = modes[(i / 7) % modes.len()];
        s.polarity_l = i % 11 < 5;
        s.dim = i % 13 < 6;
        s.mute = i % 29 == 0;
        s.volume_db = (i % 9) as f32 - 6.0;
        p.route = if i % 17 < 8 {
            NoiseRoute::Both
        } else {
            NoiseRoute::Right
        };
        p.process(&mut l, &mut r);
        m.process(&s, &mut l, &mut r);
    }
    assert_eq!(allocations() - before, 0);
}
