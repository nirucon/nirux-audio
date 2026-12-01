//! The shared audio block: one memfd mapped by the app and by the helper.
//!
//! ```text
//! offset 0     Header (cache-line separated counters, see below)
//! HEADER       in_l   [f32; max_block]   (each buffer starts on 64 bytes)
//!              in_r   [f32; max_block]
//!              out_l  [f32; max_block]
//!              out_r  [f32; max_block]
//! ```
//!
//! The client writes `frames` and the input, then bumps `req` (release) and
//! wakes the helper with a futex on `req`. The helper processes, stores the
//! status, sets `reply = req` (release) and wakes the futex on `reply`.
//! Both futexes are shared (not private) since the words live in a shared
//! mapping used by two processes.
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

pub const MAGIC: u32 = 0x4e48_5331; // "NHS1"
pub const VERSION: u32 = 1;

/// Reply status: the plugin processed the block.
pub const ST_PROCESSED: u32 = 0;
/// Reply status: the helper copied the input (plugin held for a restart).
pub const ST_DRY: u32 = 1;

/// One counter on its own cache line, so the two sides do not share a line
/// they both write.
#[repr(C, align(64))]
pub struct Line(pub AtomicU32);

#[repr(C)]
pub struct Header {
    pub magic: u32,
    pub version: u32,
    pub max_block: u32,
    pub _pad: u32,
    /// Bumped by the client for every block.
    pub req: Line,
    /// Set to `req` by the helper when the block is done.
    pub reply: Line,
    pub frames: AtomicU32,
    pub status: AtomicU32,
    /// Written by the helper: the plugin's latency and tail in frames.
    pub latency: AtomicU32,
    pub tail: AtomicU32,
    /// Written by the client: 1 = bypass (delay-compensated dry signal).
    pub bypass: AtomicU32,
    /// Written by the helper: 1 while the editor window is open.
    pub editor_open: AtomicU32,
    /// The helper's thread CPU time for the last block (ns).
    pub helper_cpu_ns: AtomicU64,
}

/// Byte offsets of the four buffers and the mapping's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub max_block: usize,
    pub in_l: usize,
    pub in_r: usize,
    pub out_l: usize,
    pub out_r: usize,
    pub size: usize,
}

fn round_up(n: usize, to: usize) -> usize {
    n.div_ceil(to) * to
}

impl Layout {
    pub fn new(max_block: usize) -> Layout {
        let head = round_up(std::mem::size_of::<Header>(), 64);
        let buf = round_up(max_block * 4, 64);
        let size = round_up(head + 4 * buf, 4096);
        Layout {
            max_block,
            in_l: head,
            in_r: head + buf,
            out_l: head + 2 * buf,
            out_r: head + 3 * buf,
            size,
        }
    }
}

/// A mapping of the block. Unmapped on drop.
pub struct Shm {
    ptr: *mut u8,
    pub layout: Layout,
    fd: OwnedFd,
}

// The mapping is plain shared memory; access goes through atomics and the
// request/reply protocol.
unsafe impl Send for Shm {}
unsafe impl Sync for Shm {}

/// The largest block the helper accepts (frames).
pub const MAX_BLOCK_LIMIT: usize = 1 << 16;

impl Shm {
    /// A new block for `max_block` frames (client side).
    pub fn create(max_block: usize) -> Result<Shm, String> {
        if max_block == 0 || max_block > MAX_BLOCK_LIMIT {
            return Err(format!("max block {max_block} out of range"));
        }
        let layout = Layout::new(max_block);
        unsafe {
            let fd = libc::memfd_create(c"niruhost-audio".as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 {
                return Err(format!("memfd_create: {}", std::io::Error::last_os_error()));
            }
            let fd = OwnedFd::from_raw_fd(fd);
            if libc::ftruncate(fd.as_raw_fd(), layout.size as libc::off_t) != 0 {
                return Err(format!("ftruncate: {}", std::io::Error::last_os_error()));
            }
            let shm = Shm::map(fd, layout)?;
            let h = shm.ptr as *mut Header;
            (*h).magic = MAGIC;
            (*h).version = VERSION;
            (*h).max_block = max_block as u32;
            Ok(shm)
        }
    }

    /// Map a block received from the client (helper side).
    pub fn open(fd: OwnedFd) -> Result<Shm, String> {
        unsafe {
            let mut st: libc::stat = std::mem::zeroed();
            if libc::fstat(fd.as_raw_fd(), &mut st) != 0 {
                return Err("fstat on the audio block failed".into());
            }
            if (st.st_size as usize) < std::mem::size_of::<Header>() {
                return Err("the audio block is too small".into());
            }
            // Read the header through a temporary map of the first page.
            let probe = Shm::map(fd, Layout::new(1))?;
            let (magic, version, max_block) = {
                let h = probe.header();
                (h.magic, h.version, h.max_block as usize)
            };
            if magic != MAGIC || version != VERSION {
                return Err("the audio block has a wrong magic or version".into());
            }
            if max_block == 0 || max_block > MAX_BLOCK_LIMIT {
                return Err("the audio block has a bad size".into());
            }
            let layout = Layout::new(max_block);
            if (st.st_size as usize) < layout.size {
                return Err("the audio block is shorter than its layout".into());
            }
            let fd = probe.into_fd();
            Shm::map(fd, layout)
        }
    }

    unsafe fn map(fd: OwnedFd, layout: Layout) -> Result<Shm, String> {
        let ptr = libc::mmap(
            std::ptr::null_mut(),
            layout.size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd.as_raw_fd(),
            0,
        );
        if ptr == libc::MAP_FAILED {
            return Err(format!("mmap: {}", std::io::Error::last_os_error()));
        }
        // Keep the pages resident and touched, so the audio thread never
        // takes a page fault (mlock may be refused; that is fine).
        libc::mlock(ptr, layout.size);
        let p = ptr as *mut u8;
        for off in (0..layout.size).step_by(4096) {
            std::ptr::write_volatile(p.add(off), std::ptr::read_volatile(p.add(off)));
        }
        Ok(Shm { ptr: p, layout, fd })
    }

    fn into_fd(self) -> OwnedFd {
        let me = std::mem::ManuallyDrop::new(self);
        unsafe {
            libc::munmap(me.ptr as *mut libc::c_void, me.layout.size);
            std::ptr::read(&me.fd)
        }
    }

    pub fn fd(&self) -> &OwnedFd {
        &self.fd
    }

    pub fn header(&self) -> &Header {
        unsafe { &*(self.ptr as *const Header) }
    }

    pub fn max_block(&self) -> usize {
        self.layout.max_block
    }

    /// Raw pointers to (in_l, in_r, out_l, out_r).
    pub fn buffers(&self) -> [*mut f32; 4] {
        let l = self.layout;
        unsafe {
            [
                self.ptr.add(l.in_l) as *mut f32,
                self.ptr.add(l.in_r) as *mut f32,
                self.ptr.add(l.out_l) as *mut f32,
                self.ptr.add(l.out_r) as *mut f32,
            ]
        }
    }
}

impl Drop for Shm {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr as *mut libc::c_void, self.layout.size);
        }
    }
}

// ------------------------------------------------------------- futex, clocks

fn timespec(d: Duration) -> libc::timespec {
    libc::timespec {
        tv_sec: d.as_secs() as libc::time_t,
        tv_nsec: d.subsec_nanos() as libc::c_long,
    }
}

/// Sleep while `*a == expected`, at most `timeout` (shared futex).
pub fn futex_wait(a: &AtomicU32, expected: u32, timeout: Duration) {
    let ts = timespec(timeout);
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            a.as_ptr(),
            libc::FUTEX_WAIT,
            expected,
            &ts as *const libc::timespec,
            std::ptr::null::<u32>(),
            0u32,
        );
    }
}

/// Wake every waiter on `a` (shared futex).
pub fn futex_wake(a: &AtomicU32) {
    unsafe {
        libc::syscall(
            libc::SYS_futex,
            a.as_ptr(),
            libc::FUTEX_WAKE,
            i32::MAX,
            std::ptr::null::<libc::timespec>(),
            std::ptr::null::<u32>(),
            0u32,
        );
    }
}

fn clock_ns(clock: libc::clockid_t) -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        libc::clock_gettime(clock, &mut ts);
    }
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// Monotonic time (vDSO, no allocation).
pub fn mono_ns() -> u64 {
    clock_ns(libc::CLOCK_MONOTONIC)
}

/// CPU time used by the calling thread.
pub fn thread_cpu_ns() -> u64 {
    clock_ns(libc::CLOCK_THREAD_CPUTIME_ID)
}

/// Wait until `a` holds `want` or the deadline (monotonic ns) passes.
/// Returns true when it does. No allocation, no locks.
pub fn wait_for(a: &AtomicU32, want: u32, deadline_ns: u64) -> bool {
    loop {
        let v = a.load(Ordering::Acquire);
        if v == want {
            return true;
        }
        let now = mono_ns();
        if now >= deadline_ns {
            return false;
        }
        futex_wait(a, v, Duration::from_nanos(deadline_ns - now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_aligned_and_fits() {
        for n in [1usize, 64, 256, 1000, 4096, 8192] {
            let l = Layout::new(n);
            assert!(l.in_l >= std::mem::size_of::<Header>());
            for off in [l.in_l, l.in_r, l.out_l, l.out_r] {
                assert_eq!(off % 64, 0);
            }
            assert!(l.in_r >= l.in_l + n * 4);
            assert!(l.out_l >= l.in_r + n * 4);
            assert!(l.out_r >= l.out_l + n * 4);
            assert!(l.size >= l.out_r + n * 4);
            assert_eq!(l.size % 4096, 0);
        }
        // The counters the two sides write sit on different cache lines.
        assert_eq!(std::mem::align_of::<Line>(), 64);
        let h = std::mem::offset_of!(Header, req);
        let r = std::mem::offset_of!(Header, reply);
        assert!(r - h >= 64);
    }

    #[test]
    fn create_and_open_share_memory() {
        let a = Shm::create(512).unwrap();
        let fd = a.fd().try_clone().unwrap();
        let b = Shm::open(fd).unwrap();
        assert_eq!(b.max_block(), 512);
        unsafe {
            *a.buffers()[0].add(511) = 0.25;
        }
        a.header().req.0.store(7, Ordering::Release);
        assert_eq!(b.header().req.0.load(Ordering::Acquire), 7);
        assert_eq!(unsafe { *b.buffers()[0].add(511) }, 0.25);
        assert!(Shm::create(0).is_err());
        assert!(Shm::create(MAX_BLOCK_LIMIT + 1).is_err());
    }

    #[test]
    fn futex_handshake_between_threads() {
        let shm = std::sync::Arc::new(Shm::create(64).unwrap());
        let s2 = shm.clone();
        let t = std::thread::spawn(move || {
            let h = s2.header();
            assert!(wait_for(&h.req.0, 1, mono_ns() + 5_000_000_000));
            h.reply.0.store(1, Ordering::Release);
            futex_wake(&h.reply.0);
        });
        let h = shm.header();
        h.req.0.store(1, Ordering::Release);
        futex_wake(&h.req.0);
        assert!(wait_for(&h.reply.0, 1, mono_ns() + 5_000_000_000));
        t.join().unwrap();
        // A wait that cannot succeed times out.
        let t0 = mono_ns();
        assert!(!wait_for(&h.reply.0, 99, mono_ns() + 20_000_000));
        assert!(mono_ns() - t0 >= 19_000_000);
    }
}
