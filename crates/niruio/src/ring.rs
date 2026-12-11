//! A lock-free single-producer, single-consumer ring of `Copy` items.
//!
//! The storage is allocated once in [`ring`]; pushing and popping never
//! allocate, lock or block, so either side may be a real-time thread (the
//! MIDI reader pushes and the audio thread pops; the audio thread pushes
//! recorded samples and the WAV writer pops). The capacity is rounded up
//! to a power of two. A full ring refuses new items (the caller counts the
//! loss); nothing already queued is overwritten.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Keeps the two indices on separate cache lines.
#[repr(align(64))]
struct Padded(AtomicUsize);

struct Inner<T> {
    buf: Box<[UnsafeCell<T>]>,
    mask: usize,
    /// Next slot to write (only the producer stores it).
    head: Padded,
    /// Next slot to read (only the consumer stores it).
    tail: Padded,
}

// SAFETY: a slot is written only by the producer while it is outside the
// readable range and read only by the consumer while it is inside; the
// Release/Acquire pairs on head and tail order those accesses.
unsafe impl<T: Send> Sync for Inner<T> {}
unsafe impl<T: Send> Send for Inner<T> {}

/// The writing end.
pub struct Producer<T> {
    inner: Arc<Inner<T>>,
}

/// The reading end.
pub struct Consumer<T> {
    inner: Arc<Inner<T>>,
}

/// A ring with room for at least `capacity` items (a power of two, at
/// least 2), filled with `T::default()`.
pub fn ring<T: Copy + Default + Send>(capacity: usize) -> (Producer<T>, Consumer<T>) {
    let cap = capacity.max(2).next_power_of_two();
    let buf: Box<[UnsafeCell<T>]> = (0..cap).map(|_| UnsafeCell::new(T::default())).collect();
    let inner = Arc::new(Inner {
        buf,
        mask: cap - 1,
        head: Padded(AtomicUsize::new(0)),
        tail: Padded(AtomicUsize::new(0)),
    });
    (
        Producer {
            inner: inner.clone(),
        },
        Consumer { inner },
    )
}

impl<T: Copy> Producer<T> {
    /// The number of slots.
    pub fn capacity(&self) -> usize {
        self.inner.mask + 1
    }

    /// Free slots now (may grow as the consumer reads).
    pub fn free(&self) -> usize {
        let head = self.inner.head.0.load(Ordering::Relaxed);
        let tail = self.inner.tail.0.load(Ordering::Acquire);
        self.capacity() - head.wrapping_sub(tail)
    }

    /// Adds one item; false when the ring is full.
    pub fn push(&mut self, v: T) -> bool {
        let head = self.inner.head.0.load(Ordering::Relaxed);
        let tail = self.inner.tail.0.load(Ordering::Acquire);
        if head.wrapping_sub(tail) > self.inner.mask {
            return false;
        }
        // SAFETY: the slot is outside the readable range (see Inner).
        unsafe { *self.inner.buf[head & self.inner.mask].get() = v };
        self.inner
            .head
            .0
            .store(head.wrapping_add(1), Ordering::Release);
        true
    }

    /// Adds every item of `items`, or none of them when they do not all
    /// fit (returns false).
    pub fn push_all(&mut self, items: &[T]) -> bool {
        self.push_with(items.len(), |k| items[k])
    }

    /// Adds `n` items made by `f(0..n)`, or none when they do not all fit.
    pub fn push_with(&mut self, n: usize, mut f: impl FnMut(usize) -> T) -> bool {
        let head = self.inner.head.0.load(Ordering::Relaxed);
        let tail = self.inner.tail.0.load(Ordering::Acquire);
        let used = head.wrapping_sub(tail);
        if n > self.capacity() - used {
            return false;
        }
        for k in 0..n {
            let i = head.wrapping_add(k) & self.inner.mask;
            // SAFETY: as in `push`, every slot written is free.
            unsafe { *self.inner.buf[i].get() = f(k) };
        }
        self.inner
            .head
            .0
            .store(head.wrapping_add(n), Ordering::Release);
        true
    }
}

impl<T: Copy> Consumer<T> {
    /// Items waiting.
    pub fn len(&self) -> usize {
        let head = self.inner.head.0.load(Ordering::Acquire);
        let tail = self.inner.tail.0.load(Ordering::Relaxed);
        head.wrapping_sub(tail)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Takes the oldest item.
    pub fn pop(&mut self) -> Option<T> {
        let tail = self.inner.tail.0.load(Ordering::Relaxed);
        let head = self.inner.head.0.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        // SAFETY: the slot is inside the readable range (see Inner).
        let v = unsafe { *self.inner.buf[tail & self.inner.mask].get() };
        self.inner
            .tail
            .0
            .store(tail.wrapping_add(1), Ordering::Release);
        Some(v)
    }

    /// Takes up to `out.len()` items into `out`; returns how many.
    pub fn pop_into(&mut self, out: &mut [T]) -> usize {
        let tail = self.inner.tail.0.load(Ordering::Relaxed);
        let head = self.inner.head.0.load(Ordering::Acquire);
        let n = head.wrapping_sub(tail).min(out.len());
        for (k, o) in out.iter_mut().take(n).enumerate() {
            // SAFETY: as in `pop`.
            *o = unsafe { *self.inner.buf[tail.wrapping_add(k) & self.inner.mask].get() };
        }
        self.inner
            .tail
            .0
            .store(tail.wrapping_add(n), Ordering::Release);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_and_refuses_when_full() {
        let (mut p, mut c) = ring::<u32>(5);
        assert_eq!(p.capacity(), 8);
        for round in 0..50u32 {
            for k in 0..6 {
                assert!(p.push(round * 10 + k));
            }
            assert_eq!(c.len(), 6);
            for k in 0..6 {
                assert_eq!(c.pop(), Some(round * 10 + k));
            }
            assert_eq!(c.pop(), None);
        }
        for k in 0..8 {
            assert!(p.push(k));
        }
        assert!(!p.push(99), "a full ring refuses");
        assert_eq!(p.free(), 0);
        assert!(!p.push_all(&[1]));
        assert_eq!(c.pop(), Some(0));
        assert!(p.push_all(&[100]));
        assert!(!p.push_all(&[1, 2]), "all or nothing");
        let mut out = [0u32; 16];
        assert_eq!(c.pop_into(&mut out), 8);
        assert_eq!(&out[..8], &[1, 2, 3, 4, 5, 6, 7, 100]);
        assert!(c.is_empty());
    }

    #[test]
    fn threads_see_every_item_in_order() {
        let (mut p, mut c) = ring::<u64>(64);
        let n = 200_000u64;
        let t = std::thread::spawn(move || {
            let mut k = 0;
            while k < n {
                if p.push(k) {
                    k += 1;
                } else {
                    std::hint::spin_loop();
                }
            }
        });
        let mut want = 0;
        while want < n {
            if let Some(v) = c.pop() {
                assert_eq!(v, want);
                want += 1;
            }
        }
        t.join().unwrap();
    }
}

#[cfg(test)]
mod alloc_tests {
    use super::*;

    #[test]
    fn push_and_pop_do_not_allocate() {
        let (mut p, mut c) = ring::<[f32; 4]>(1024);
        let before = crate::alloc_count::this_thread();
        for k in 0..5000 {
            p.push([k as f32; 4]);
            c.pop();
        }
        p.push_all(&[[1.0; 4]; 8]);
        let mut out = [[0.0f32; 4]; 8];
        c.pop_into(&mut out);
        assert_eq!(crate::alloc_count::this_thread(), before);
    }
}
