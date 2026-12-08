//! Real-time safety probes. The gate binary exports its own `malloc`
//! family, `syscall` and `pthread_mutex_lock` (it is linked with
//! -rdynamic), so the plugin libraries it loads call these instead of
//! glibc's. While a thread is marked as the audio thread, every call is
//! counted. AUDIOGATE_ABORT_ON_RT=1 aborts at the first one, so a debugger
//! or a core dump shows where it came from.
use std::ffi::{c_int, c_long, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static AUDIO_THREAD: AtomicUsize = AtomicUsize::new(0);
pub static ALLOCS: AtomicUsize = AtomicUsize::new(0);
pub static FREES: AtomicUsize = AtomicUsize::new(0);
pub static FUTEX: AtomicUsize = AtomicUsize::new(0);
pub static MUTEX: AtomicUsize = AtomicUsize::new(0);
static ABORT: AtomicBool = AtomicBool::new(false);
static REAL_SYSCALL: AtomicUsize = AtomicUsize::new(0);
static REAL_MUTEX_LOCK: AtomicUsize = AtomicUsize::new(0);

extern "C" {
    fn __libc_malloc(n: usize) -> *mut c_void;
    fn __libc_calloc(n: usize, m: usize) -> *mut c_void;
    fn __libc_realloc(p: *mut c_void, n: usize) -> *mut c_void;
    fn __libc_free(p: *mut c_void);
    fn __libc_memalign(align: usize, n: usize) -> *mut c_void;
}

pub fn init() {
    ABORT.store(
        std::env::var_os("AUDIOGATE_ABORT_ON_RT").is_some(),
        Ordering::Relaxed,
    );
    unsafe {
        let s = libc::dlsym(libc::RTLD_NEXT, c"syscall".as_ptr());
        REAL_SYSCALL.store(s as usize, Ordering::Release);
        let m = libc::dlsym(libc::RTLD_NEXT, c"pthread_mutex_lock".as_ptr());
        REAL_MUTEX_LOCK.store(m as usize, Ordering::Release);
    }
}

/// Mark the calling thread as the audio thread until `leave`.
pub fn enter() {
    AUDIO_THREAD.store(unsafe { libc::pthread_self() } as usize, Ordering::Release);
}

pub fn leave() {
    AUDIO_THREAD.store(0, Ordering::Release);
}

/// (allocations, frees, futex calls, mutex locks) so far.
pub fn counts() -> [usize; 4] {
    [
        ALLOCS.load(Ordering::Relaxed),
        FREES.load(Ordering::Relaxed),
        FUTEX.load(Ordering::Relaxed),
        MUTEX.load(Ordering::Relaxed),
    ]
}

#[inline]
fn on_audio() -> bool {
    let a = AUDIO_THREAD.load(Ordering::Relaxed);
    a != 0 && a == unsafe { libc::pthread_self() } as usize
}

#[inline]
fn hit(c: &AtomicUsize) {
    if on_audio() {
        c.fetch_add(1, Ordering::Relaxed);
        if ABORT.load(Ordering::Relaxed) {
            unsafe { libc::abort() };
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn malloc(n: usize) -> *mut c_void {
    hit(&ALLOCS);
    __libc_malloc(n)
}

#[no_mangle]
pub unsafe extern "C" fn calloc(n: usize, m: usize) -> *mut c_void {
    hit(&ALLOCS);
    __libc_calloc(n, m)
}

#[no_mangle]
pub unsafe extern "C" fn realloc(p: *mut c_void, n: usize) -> *mut c_void {
    hit(&ALLOCS);
    __libc_realloc(p, n)
}

#[no_mangle]
pub unsafe extern "C" fn free(p: *mut c_void) {
    if !p.is_null() {
        hit(&FREES);
    }
    __libc_free(p)
}

#[no_mangle]
pub unsafe extern "C" fn posix_memalign(out: *mut *mut c_void, align: usize, n: usize) -> c_int {
    hit(&ALLOCS);
    let p = __libc_memalign(align, n);
    if p.is_null() {
        return libc::ENOMEM;
    }
    *out = p;
    0
}

#[no_mangle]
pub unsafe extern "C" fn aligned_alloc(align: usize, n: usize) -> *mut c_void {
    hit(&ALLOCS);
    __libc_memalign(align, n)
}

#[no_mangle]
pub unsafe extern "C" fn memalign(align: usize, n: usize) -> *mut c_void {
    hit(&ALLOCS);
    __libc_memalign(align, n)
}

type Syscall =
    unsafe extern "C" fn(c_long, c_long, c_long, c_long, c_long, c_long, c_long) -> c_long;

/// glibc's `syscall` is variadic; on x86-64 the integer arguments travel
/// in the same registers either way, so a fixed seven-argument version
/// forwards every call unchanged.
#[no_mangle]
pub unsafe extern "C" fn syscall(
    n: c_long,
    a: c_long,
    b: c_long,
    c: c_long,
    d: c_long,
    e: c_long,
    f: c_long,
) -> c_long {
    if n == libc::SYS_futex {
        hit(&FUTEX);
    }
    let mut real = REAL_SYSCALL.load(Ordering::Acquire);
    if real == 0 {
        real = libc::dlsym(libc::RTLD_NEXT, c"syscall".as_ptr()) as usize;
        REAL_SYSCALL.store(real, Ordering::Release);
    }
    let real: Syscall = std::mem::transmute(real);
    real(n, a, b, c, d, e, f)
}

type MutexLock = unsafe extern "C" fn(*mut libc::pthread_mutex_t) -> c_int;

#[no_mangle]
pub unsafe extern "C" fn pthread_mutex_lock(m: *mut libc::pthread_mutex_t) -> c_int {
    hit(&MUTEX);
    let mut real = REAL_MUTEX_LOCK.load(Ordering::Acquire);
    if real == 0 {
        real = libc::dlsym(libc::RTLD_NEXT, c"pthread_mutex_lock".as_ptr()) as usize;
        REAL_MUTEX_LOCK.store(real, Ordering::Release);
    }
    let real: MutexLock = std::mem::transmute(real);
    real(m)
}
