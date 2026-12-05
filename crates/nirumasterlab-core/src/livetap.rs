//! The live analysis tap: the audio the engine plays, handed to the GUI
//! through a lock-free ring of atomic slots (the plugin's display slots,
//! the only memory the audio thread and the editor share).
//!
//! The audio thread only stores: two relaxed atomic stores per frame,
//! then the write position and a frame counter. It never allocates,
//! locks or waits. The GUI copies the newest frames out whenever it
//! draws; a frame being overwritten while it is read only shows as a
//! sample of the next block, which a display cannot tell apart.
//!
//! It costs nothing while no analysis is on screen: the GUI raises
//! `WANT` each time it draws one, the writer takes the request and keeps
//! writing for a second; with no request it does one atomic load per
//! block and nothing else.
use niruaudio::shared::AtomicF32;

/// Frames the ring holds (about 0.17 s at 48 kHz).
pub const FRAMES: usize = 8192;
/// Slot layout: the request, the write position, the frame counter,
/// then interleaved left and right samples.
pub const WANT: usize = 0;
pub const POS: usize = 1;
pub const COUNT: usize = 2;
pub const DATA: usize = 3;
pub const SLOTS: usize = DATA + 2 * FRAMES;
/// The counter wraps here (exact in an f32).
pub const COUNT_WRAP: u32 = 1 << 23;

/// The audio thread's side.
#[derive(Clone, Debug, Default)]
pub struct TapWriter {
    pos: usize,
    count: u32,
    /// Frames left to write since the last request.
    hold: usize,
}

impl TapWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether it is writing now.
    pub fn active(&self) -> bool {
        self.hold > 0
    }

    /// Offer a block. `slots` are the tap's `SLOTS` slots (fewer: nothing
    /// is written). Allocation and lock free.
    pub fn write(&mut self, slots: &[AtomicF32], l: &[f32], r: &[f32], sr: f32) {
        if slots.len() < SLOTS {
            return;
        }
        if slots[WANT].get() > 0.5 {
            slots[WANT].set(0.0);
            self.hold = sr.max(1.0) as usize;
        }
        if self.hold == 0 {
            return;
        }
        let n = l.len().min(r.len());
        for i in 0..n {
            let at = DATA + 2 * self.pos;
            slots[at].set(l[i]);
            slots[at + 1].set(r[i]);
            self.pos = (self.pos + 1) % FRAMES;
        }
        self.count = (self.count + n as u32) % COUNT_WRAP;
        slots[POS].set(self.pos as f32);
        slots[COUNT].set(self.count as f32);
        self.hold = self.hold.saturating_sub(n);
    }
}

/// The GUI's side: ask for audio (call each time an analysis is drawn).
pub fn request(slots: &[AtomicF32]) {
    if let Some(s) = slots.get(WANT) {
        s.set(1.0);
    }
}

/// The frame counter now (frames written, modulo `COUNT_WRAP`).
pub fn count(slots: &[AtomicF32]) -> u32 {
    slots.get(COUNT).map(|s| s.get() as u32).unwrap_or(0)
}

/// Frames written between two counter readings.
pub fn since(old: u32, new: u32) -> u32 {
    (new + COUNT_WRAP - old) % COUNT_WRAP
}

/// Copy the newest `l.len()` frames (at most `FRAMES`), oldest first.
pub fn read(slots: &[AtomicF32], l: &mut [f32], r: &mut [f32]) {
    if slots.len() < SLOTS {
        l.fill(0.0);
        r.fill(0.0);
        return;
    }
    let n = l.len().min(r.len()).min(FRAMES);
    let end = (slots[POS].get() as usize).min(FRAMES - 1);
    let start = (end + FRAMES - n) % FRAMES;
    for i in 0..n {
        let at = DATA + 2 * ((start + i) % FRAMES);
        l[i] = slots[at].get();
        r[i] = slots[at + 1].get();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots() -> Vec<AtomicF32> {
        (0..SLOTS).map(|_| AtomicF32::new(0.0)).collect()
    }

    #[test]
    fn it_writes_only_when_asked_and_reads_back_in_order() {
        let s = slots();
        let mut w = TapWriter::new();
        let l: Vec<f32> = (0..1000).map(|i| i as f32).collect();
        let r: Vec<f32> = (0..1000).map(|i| -(i as f32)).collect();
        w.write(&s, &l, &r, 48000.0);
        assert_eq!(count(&s), 0, "nothing without a request");
        request(&s);
        w.write(&s, &l, &r, 48000.0);
        assert_eq!(count(&s), 1000);
        let mut a = vec![0.0; 100];
        let mut b = vec![0.0; 100];
        read(&s, &mut a, &mut b);
        assert_eq!(a[0], 900.0);
        assert_eq!(a[99], 999.0);
        assert_eq!(b[99], -999.0);
        // It wraps around the ring.
        for _ in 0..20 {
            w.write(&s, &l, &r, 48000.0);
        }
        read(&s, &mut a, &mut b);
        assert_eq!(a[99], 999.0);
        assert_eq!(since(1000, count(&s)), 20 * 1000);
    }

    #[test]
    fn it_stops_a_second_after_the_last_request() {
        let s = slots();
        let mut w = TapWriter::new();
        let x = vec![0.5f32; 4800];
        request(&s);
        for _ in 0..10 {
            w.write(&s, &x, &x, 48000.0);
        }
        assert!(!w.active());
        let c = count(&s);
        w.write(&s, &x, &x, 48000.0);
        assert_eq!(count(&s), c);
    }
}
