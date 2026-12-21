//! A lock-free single-producer single-consumer queue that moves values
//! (boxes, programs) between the control thread and the audio thread.
//! Its storage is allocated once in `queue`; `push` and `pop` never
//! allocate or block.
use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Inner<T> {
    buf: Box<[UnsafeCell<MaybeUninit<T>>]>,
    /// Next slot to read (owned by the consumer).
    head: AtomicUsize,
    /// Next slot to write (owned by the producer).
    tail: AtomicUsize,
}

// SAFETY: each slot is written by the producer before `tail` moves past
// it (Release) and read by the consumer after it sees that (Acquire);
// a slot is never touched by both sides at once.
unsafe impl<T: Send> Sync for Inner<T> {}
unsafe impl<T: Send> Send for Inner<T> {}

impl<T> Drop for Inner<T> {
    fn drop(&mut self) {
        let mut h = *self.head.get_mut();
        let t = *self.tail.get_mut();
        let n = self.buf.len();
        while h != t {
            // SAFETY: slots between head and tail hold values.
            unsafe { (*self.buf[h % n].get()).assume_init_drop() };
            h = h.wrapping_add(1);
        }
    }
}

pub struct Tx<T> {
    q: Arc<Inner<T>>,
}

pub struct Rx<T> {
    q: Arc<Inner<T>>,
}

/// A queue for `capacity` values.
pub fn queue<T: Send>(capacity: usize) -> (Tx<T>, Rx<T>) {
    let buf = (0..capacity.max(1))
        .map(|_| UnsafeCell::new(MaybeUninit::uninit()))
        .collect::<Vec<_>>()
        .into_boxed_slice();
    let q = Arc::new(Inner {
        buf,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
    });
    (Tx { q: q.clone() }, Rx { q })
}

impl<T: Send> Tx<T> {
    /// Add a value; when the queue is full the value comes back.
    pub fn push(&mut self, v: T) -> Result<(), T> {
        let n = self.q.buf.len();
        let t = self.q.tail.load(Ordering::Relaxed);
        let h = self.q.head.load(Ordering::Acquire);
        if t.wrapping_sub(h) >= n {
            return Err(v);
        }
        // SAFETY: the slot at `t` is free (the consumer is behind it).
        unsafe { (*self.q.buf[t % n].get()).write(v) };
        self.q.tail.store(t.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    pub fn free(&self) -> usize {
        let t = self.q.tail.load(Ordering::Relaxed);
        let h = self.q.head.load(Ordering::Acquire);
        self.q.buf.len() - t.wrapping_sub(h)
    }
}

impl<T: Send> Rx<T> {
    pub fn pop(&mut self) -> Option<T> {
        let n = self.q.buf.len();
        let h = self.q.head.load(Ordering::Relaxed);
        let t = self.q.tail.load(Ordering::Acquire);
        if h == t {
            return None;
        }
        // SAFETY: the producer finished this slot (tail is past it).
        let v = unsafe { (*self.q.buf[h % n].get()).assume_init_read() };
        self.q.head.store(h.wrapping_add(1), Ordering::Release);
        Some(v)
    }

    pub fn is_empty(&self) -> bool {
        self.q.head.load(Ordering::Relaxed) == self.q.tail.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_move_in_order_and_drop_once() {
        let (mut tx, mut rx) = queue::<Box<u32>>(4);
        for i in 0..4 {
            tx.push(Box::new(i)).unwrap();
        }
        assert!(tx.push(Box::new(9)).is_err());
        assert_eq!(*rx.pop().unwrap(), 0);
        tx.push(Box::new(4)).unwrap();
        let got: Vec<u32> = std::iter::from_fn(|| rx.pop()).map(|b| *b).collect();
        assert_eq!(got, vec![1, 2, 3, 4]);
        let counted = Arc::new(());
        let (mut tx, rx) = queue::<Arc<()>>(8);
        tx.push(counted.clone()).unwrap();
        tx.push(counted.clone()).unwrap();
        drop((tx, rx));
        assert_eq!(Arc::strong_count(&counted), 1);
    }

    #[test]
    fn threads_pass_everything() {
        let (mut tx, mut rx) = queue::<u64>(64);
        let h = std::thread::spawn(move || {
            let mut i = 0;
            while i < 100_000 {
                if tx.push(i).is_ok() {
                    i += 1;
                }
            }
        });
        let mut want = 0;
        while want < 100_000 {
            if let Some(v) = rx.pop() {
                assert_eq!(v, want);
                want += 1;
            }
        }
        h.join().unwrap();
    }
}
