//! The helper process (`nirumasterlab-host`): loads one plugin and serves
//! the app's control channel and audio block. Also the scan helper
//! (`--scan FORMAT PATH`) and the CI self test (`--selftest DIR`).
//!
//! Public for the helper binary and for tests (in-process loading as a
//! reference); not part of the app's API.
pub mod clap;
pub mod runloop;
mod selftest;
mod serve;
pub mod vst3;
pub mod window;

use crate::Format;
use std::ffi::{c_char, c_void, CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

pub use selftest::{selftest, test_signal as selftest_signal};
pub use serve::serve;

/// State blob prefixes (so a state is never fed to the wrong format).
pub const STATE_CLAP: &[u8] = b"NHC1";
pub const STATE_VST3: &[u8] = b"NHV1";

pub(crate) unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

pub(crate) unsafe fn dlopen(path: &str) -> Result<*mut c_void, String> {
    let c = CString::new(path).map_err(|_| "bad path".to_string())?;
    let h = libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
    if h.is_null() {
        let e = libc::dlerror();
        return Err(if e.is_null() {
            "cannot load the library".into()
        } else {
            format!("cannot load: {}", cstr(e))
        });
    }
    Ok(h)
}

// ------------------------------------------------------------ thread roles

static MAIN_THREAD: OnceLock<libc::pthread_t> = OnceLock::new();

thread_local! {
    static AUDIO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Mark the calling thread as the plugin's main thread (the first caller).
pub fn set_main_thread() {
    let _ = MAIN_THREAD.set(unsafe { libc::pthread_self() });
}

pub fn is_main_thread() -> bool {
    match MAIN_THREAD.get() {
        Some(t) => unsafe { libc::pthread_equal(*t, libc::pthread_self()) != 0 },
        None => false,
    }
}

pub fn set_audio_thread() {
    AUDIO.with(|a| a.set(true));
}

pub fn is_audio_thread() -> bool {
    AUDIO.with(|a| a.get())
}

// ---------------------------------------------------------------- host flags

/// Requests from plugin callbacks (any thread) to the main loop.
pub struct HostFlags {
    pub restart: AtomicBool,
    pub callback: AtomicBool,
    pub latency_changed: AtomicBool,
    pub gui_closed: AtomicBool,
    /// A pending editor resize: 1 << 63 | w << 32 | h.
    resize: AtomicU64,
    wake: OwnedFd,
}

impl HostFlags {
    pub fn new() -> Arc<HostFlags> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        assert!(fd >= 0, "eventfd");
        Arc::new(HostFlags {
            restart: AtomicBool::new(false),
            callback: AtomicBool::new(false),
            latency_changed: AtomicBool::new(false),
            gui_closed: AtomicBool::new(false),
            resize: AtomicU64::new(0),
            wake: unsafe { OwnedFd::from_raw_fd(fd) },
        })
    }

    /// Wake the main loop (async-signal and realtime safe: one write).
    pub fn wake(&self) {
        let one: u64 = 1;
        unsafe {
            libc::write(
                self.wake.as_raw_fd(),
                &one as *const u64 as *const c_void,
                8,
            );
        }
    }

    pub fn wake_fd(&self) -> i32 {
        self.wake.as_raw_fd()
    }

    pub fn drain(&self) {
        let mut v: u64 = 0;
        unsafe {
            libc::read(self.wake.as_raw_fd(), &mut v as *mut u64 as *mut c_void, 8);
        }
    }

    pub fn request_resize(&self, w: u32, h: u32) {
        let v = 1u64 << 63 | (w as u64 & 0x7fff_ffff) << 32 | h as u64;
        self.resize.store(v, Ordering::Release);
        self.wake();
    }

    pub fn take_resize(&self) -> Option<(u32, u32)> {
        let v = self.resize.swap(0, Ordering::AcqRel);
        if v == 0 {
            None
        } else {
            Some(((v >> 32 & 0x7fff_ffff) as u32, v as u32))
        }
    }
}

// ------------------------------------------------------------------ traits

/// The audio-thread half of a loaded plugin.
pub trait Processor: Send {
    /// Start processing (CLAP `start_processing`, VST3 `setProcessing(1)`).
    fn resume(&mut self);
    /// Stop processing (before a restart or the end).
    fn suspend(&mut self);
    /// Stereo in, stereo out, `n` frames (at most the max block).
    ///
    /// # Safety
    /// The four pointers must be valid for `n` frames; the output may be
    /// written, the input may be read (and overwritten by an in-place
    /// plugin).
    unsafe fn process(
        &mut self,
        in_l: *mut f32,
        in_r: *mut f32,
        out_l: *mut f32,
        out_r: *mut f32,
        n: usize,
    );
}

/// The main-thread half of a loaded plugin.
pub trait Plugin {
    fn name(&self) -> String;
    fn latency(&mut self) -> u32;
    fn tail(&mut self) -> u32;
    fn has_gui(&mut self) -> bool;
    fn get_state(&mut self) -> Result<Vec<u8>, String>;
    fn set_state(&mut self, data: &[u8]) -> Result<(), String>;
    /// Must the audio be paused while the state is set?
    fn needs_hold_for_state(&self) -> bool;
    fn take_processor(&mut self) -> Option<Box<dyn Processor>>;
    fn show_editor(&mut self) -> Result<(), String>;
    fn hide_editor(&mut self);
    fn editor_open(&self) -> bool;
    fn editor_fd(&self) -> Option<i32>;
    fn editor_window(&self) -> Option<&window::EditorWindow>;
    /// The editor window's children (the embedded GUI), for tests.
    fn editor_children(&self) -> Vec<u32> {
        self.editor_window()
            .map(|w| w.children())
            .unwrap_or_default()
    }
    /// Main-thread housekeeping: plugin callbacks, editor events. True when
    /// the plugin asked to be restarted.
    fn idle(&mut self) -> bool;
    /// Deactivate and activate again (the audio is held and suspended).
    fn restart(&mut self);
    /// Tell the plugin it renders offline or in real time (CLAP `render`,
    /// VST3 `kOffline` set up again; the audio is held and suspended).
    /// False when the plugin cannot be told.
    fn set_offline(&mut self, on: bool) -> bool;
}

/// Load a plugin on the calling (main) thread, activated.
pub fn load(
    format: Format,
    path: &str,
    id: &str,
    rate: f64,
    max_block: u32,
    flags: Arc<HostFlags>,
) -> Result<Box<dyn Plugin>, String> {
    set_main_thread();
    if !(1..=crate::shm::MAX_BLOCK_LIMIT as u32).contains(&max_block) {
        return Err(format!("max block {max_block} out of range"));
    }
    unsafe {
        Ok(match format {
            Format::Clap => Box::new(clap::load(path, id, rate, max_block, flags)?),
            Format::Vst3 => Box::new(vst3::load(
                std::path::Path::new(path),
                id,
                rate,
                max_block,
                flags,
            )?),
        })
    }
}

/// A plugin loaded in this process (a reference for tests): the same code
/// the helper runs, on one thread.
pub struct InProcess {
    pub plugin: Box<dyn Plugin>,
    proc_: Box<dyn Processor>,
    max_block: usize,
    bufs: [Vec<f32>; 4],
}

impl InProcess {
    pub fn load(desc: &crate::PluginDesc, rate: f64, max_block: usize) -> Result<Self, String> {
        let mut plugin = load(
            desc.format,
            &desc.path.to_string_lossy(),
            &desc.id,
            rate,
            max_block as u32,
            HostFlags::new(),
        )?;
        let mut proc_ = plugin.take_processor().ok_or("no processor")?;
        proc_.resume();
        Ok(InProcess {
            plugin,
            proc_,
            max_block,
            bufs: std::array::from_fn(|_| vec![0.0; max_block]),
        })
    }

    /// Main-thread housekeeping, as the helper's loop does it: a plugin
    /// that asked for a restart is restarted. True when it was.
    pub fn service(&mut self) -> bool {
        if self.plugin.idle() {
            self.proc_.suspend();
            self.plugin.restart();
            self.proc_.resume();
            return true;
        }
        false
    }

    pub fn latency(&mut self) -> u32 {
        self.plugin.latency()
    }

    /// Render offline or in real time, as the helper does it.
    pub fn set_offline(&mut self, on: bool) -> bool {
        self.proc_.suspend();
        let ok = self.plugin.set_offline(on);
        self.proc_.resume();
        ok
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let mut at = 0;
        while at < n {
            let k = (n - at).min(self.max_block);
            self.bufs[0][..k].copy_from_slice(&l[at..at + k]);
            self.bufs[1][..k].copy_from_slice(&r[at..at + k]);
            let [a, b, c, d] = &mut self.bufs;
            // Four buffers of max_block frames, k <= max_block.
            unsafe {
                self.proc_.process(
                    a.as_mut_ptr(),
                    b.as_mut_ptr(),
                    c.as_mut_ptr(),
                    d.as_mut_ptr(),
                    k,
                );
            }
            l[at..at + k].copy_from_slice(&self.bufs[2][..k]);
            r[at..at + k].copy_from_slice(&self.bufs[3][..k]);
            at += k;
        }
    }
}

impl Drop for InProcess {
    fn drop(&mut self) {
        self.proc_.suspend();
    }
}

// --------------------------------------------------------------- scan mode

fn scan_main(format: &str, path: &str) -> i32 {
    // Test hooks: make the scan crash or hang for one file.
    if std::env::var_os("NIRUHOST_TEST_CRASH").is_some_and(|p| p == path) {
        std::process::abort();
    }
    if std::env::var_os("NIRUHOST_TEST_HANG").is_some_and(|p| p == path) {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
    set_main_thread();
    let esc = crate::scan::escape;
    let res: Result<Vec<String>, String> = match Format::parse(format) {
        Some(Format::Clap) => unsafe { clap::describe(path) }.map(|list| {
            list.into_iter()
                .map(|((id, name, vendor, version, _), gui)| {
                    format!(
                        "P\t{}\t{}\t{}\t{}\t{}",
                        esc(&id),
                        esc(&name),
                        esc(&vendor),
                        esc(&version),
                        gui as u8
                    )
                })
                .collect()
        }),
        Some(Format::Vst3) => unsafe { vst3::describe(std::path::Path::new(path)) }.map(|list| {
            list.into_iter()
                .map(|((id, name, vendor, version, _), gui)| {
                    format!(
                        "P\t{}\t{}\t{}\t{}\t{}",
                        esc(&id),
                        esc(&name),
                        esc(&vendor),
                        esc(&version),
                        gui as u8
                    )
                })
                .collect()
        }),
        None => Err(format!("unknown format {format}")),
    };
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    match res {
        Ok(lines) => {
            for l in lines {
                let _ = writeln!(out, "{l}");
            }
            let _ = out.flush();
            // Skip plugin destructors and atexit handlers: the scan is done.
            unsafe { libc::_exit(0) }
        }
        Err(e) => {
            let _ = writeln!(out, "E\t{}", esc(&e));
            let _ = out.flush();
            unsafe { libc::_exit(3) }
        }
    }
}

/// The helper's command line. Returns the exit code.
pub fn main_with_args(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("--serve") if args.len() == 3 => {
            let (Ok(c), Ok(m)) = (args[1].parse::<i32>(), args[2].parse::<i32>()) else {
                eprintln!("{}: bad descriptors", crate::HELPER_NAME);
                return 2;
            };
            serve(c, m)
        }
        Some("--scan") if args.len() == 3 => scan_main(&args[1], &args[2]),
        Some("--selftest") if args.len() == 2 => selftest(std::path::Path::new(&args[1])),
        Some("--version") => {
            println!("{} {}", crate::HELPER_NAME, env!("CARGO_PKG_VERSION"));
            0
        }
        _ => {
            eprintln!(
                "{} {}: the NIRUMASTERLAB plugin host (started by the app)\n\
                 usage: {0} --selftest DIR   load every .clap and .vst3 in DIR out of process\n\
                 \x20      {0} --scan clap|vst3 PATH\n\
                 \x20      {0} --serve CONTROL_FD AUDIO_FD",
                crate::HELPER_NAME,
                env!("CARGO_PKG_VERSION")
            );
            2
        }
    }
}
