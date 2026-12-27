//! Hosting a CLAP plugin inside the helper.
use super::runloop::{self, Callback};
use super::window::{EditorWindow, WinEvent};
use super::{cstr, HostFlags, Plugin, Processor};
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::audio_ports::*;
use clap_sys::ext::gui::*;
use clap_sys::ext::latency::*;
use clap_sys::ext::log::*;
use clap_sys::ext::params::*;
use clap_sys::ext::posix_fd_support::*;
use clap_sys::ext::render::*;
use clap_sys::ext::state::*;
use clap_sys::ext::tail::*;
use clap_sys::ext::thread_check::*;
use clap_sys::ext::timer_support::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::process::*;
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::{clap_version_is_compatible, CLAP_VERSION};
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// What the host callbacks reach through `host_data`.
struct HostData {
    flags: Arc<HostFlags>,
    plugin: std::cell::Cell<*const clap_plugin>,
}

unsafe fn data<'a>(h: *const clap_host) -> &'a HostData {
    &*((*h).host_data as *const HostData)
}

unsafe extern "C" fn h_get_extension(_: *const clap_host, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return std::ptr::null();
    }
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_LATENCY {
        &H_LATENCY as *const _ as *const c_void
    } else if id == CLAP_EXT_STATE {
        &H_STATE as *const _ as *const c_void
    } else if id == CLAP_EXT_GUI {
        &H_GUI as *const _ as *const c_void
    } else if id == CLAP_EXT_PARAMS {
        &H_PARAMS as *const _ as *const c_void
    } else if id == CLAP_EXT_THREAD_CHECK {
        &H_THREAD as *const _ as *const c_void
    } else if id == CLAP_EXT_LOG {
        &H_LOG as *const _ as *const c_void
    } else if id == CLAP_EXT_TIMER_SUPPORT {
        &H_TIMER as *const _ as *const c_void
    } else if id == CLAP_EXT_POSIX_FD_SUPPORT {
        &H_FD as *const _ as *const c_void
    } else if id == CLAP_EXT_TAIL {
        &H_TAIL as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

unsafe extern "C" fn h_request_restart(h: *const clap_host) {
    let d = data(h);
    d.flags.restart.store(true, Ordering::Release);
    d.flags.wake();
}
unsafe extern "C" fn h_request_process(_: *const clap_host) {}
unsafe extern "C" fn h_request_callback(h: *const clap_host) {
    let d = data(h);
    d.flags.callback.store(true, Ordering::Release);
    d.flags.wake();
}

unsafe extern "C" fn h_latency_changed(h: *const clap_host) {
    // Called during activate or from a restart; the value is read again
    // after every (re)activation.
    data(h).flags.latency_changed.store(true, Ordering::Release);
}
static H_LATENCY: clap_host_latency = clap_host_latency {
    changed: Some(h_latency_changed),
};

unsafe extern "C" fn h_mark_dirty(_: *const clap_host) {}
static H_STATE: clap_host_state = clap_host_state {
    mark_dirty: Some(h_mark_dirty),
};

unsafe extern "C" fn h_tail_changed(h: *const clap_host) {
    data(h).flags.latency_changed.store(true, Ordering::Release);
}
static H_TAIL: clap_host_tail = clap_host_tail {
    changed: Some(h_tail_changed),
};

unsafe extern "C" fn h_resize_hints_changed(_: *const clap_host) {}
unsafe extern "C" fn h_request_resize(h: *const clap_host, w: u32, hh: u32) -> bool {
    let d = data(h);
    d.flags.request_resize(w, hh);
    true
}
unsafe extern "C" fn h_request_show(_: *const clap_host) -> bool {
    true
}
unsafe extern "C" fn h_request_hide(_: *const clap_host) -> bool {
    true
}
unsafe extern "C" fn h_gui_closed(h: *const clap_host, _destroyed: bool) {
    let d = data(h);
    d.flags.gui_closed.store(true, Ordering::Release);
    d.flags.wake();
}
static H_GUI: clap_host_gui = clap_host_gui {
    resize_hints_changed: Some(h_resize_hints_changed),
    request_resize: Some(h_request_resize),
    request_show: Some(h_request_show),
    request_hide: Some(h_request_hide),
    closed: Some(h_gui_closed),
};

unsafe extern "C" fn h_params_rescan(_: *const clap_host, _: clap_param_rescan_flags) {}
unsafe extern "C" fn h_params_clear(_: *const clap_host, _: clap_id, _: clap_param_clear_flags) {}
unsafe extern "C" fn h_params_flush(_: *const clap_host) {
    // Parameter changes from the editor reach the audio side in the next
    // process call (the plugin queues them itself).
}
static H_PARAMS: clap_host_params = clap_host_params {
    rescan: Some(h_params_rescan),
    clear: Some(h_params_clear),
    request_flush: Some(h_params_flush),
};

unsafe extern "C" fn h_is_main(_: *const clap_host) -> bool {
    super::is_main_thread()
}
unsafe extern "C" fn h_is_audio(_: *const clap_host) -> bool {
    super::is_audio_thread()
}
static H_THREAD: clap_host_thread_check = clap_host_thread_check {
    is_main_thread: Some(h_is_main),
    is_audio_thread: Some(h_is_audio),
};

unsafe extern "C" fn h_log(_: *const clap_host, sev: clap_log_severity, msg: *const c_char) {
    if sev >= CLAP_LOG_WARNING && !msg.is_null() {
        eprintln!("plugin: {}", CStr::from_ptr(msg).to_string_lossy());
    }
}
static H_LOG: clap_host_log = clap_host_log { log: Some(h_log) };

unsafe extern "C" fn h_register_timer(h: *const clap_host, ms: u32, id: *mut clap_id) -> bool {
    if !super::is_main_thread() || id.is_null() {
        return false;
    }
    let p = data(h).plugin.get();
    *id = runloop::add_timer(ms as u64, |tid| Callback::ClapTimer(p, tid));
    true
}
unsafe extern "C" fn h_unregister_timer(_: *const clap_host, id: clap_id) -> bool {
    super::is_main_thread() && runloop::remove_timer_id(id)
}
static H_TIMER: clap_host_timer_support = clap_host_timer_support {
    register_timer: Some(h_register_timer),
    unregister_timer: Some(h_unregister_timer),
};

fn poll_events(flags: clap_posix_fd_flags) -> i16 {
    let mut e = 0;
    if flags & CLAP_POSIX_FD_READ != 0 {
        e |= libc::POLLIN;
    }
    if flags & CLAP_POSIX_FD_WRITE != 0 {
        e |= libc::POLLOUT;
    }
    e
}
unsafe extern "C" fn h_register_fd(h: *const clap_host, fd: i32, flags: u32) -> bool {
    if !super::is_main_thread() {
        return false;
    }
    let p = data(h).plugin.get();
    runloop::add_fd(fd, poll_events(flags), Callback::ClapFd(p));
    true
}
unsafe extern "C" fn h_modify_fd(h: *const clap_host, fd: i32, flags: u32) -> bool {
    super::is_main_thread()
        && runloop::modify_fd(fd, data(h).plugin.get() as usize, poll_events(flags))
}
unsafe extern "C" fn h_unregister_fd(h: *const clap_host, fd: i32) -> bool {
    super::is_main_thread() && runloop::remove_fd(fd, data(h).plugin.get() as usize)
}
static H_FD: clap_host_posix_fd_support = clap_host_posix_fd_support {
    register_fd: Some(h_register_fd),
    modify_fd: Some(h_modify_fd),
    unregister_fd: Some(h_unregister_fd),
};

// ------------------------------------------------------------------ streams

struct Out(Vec<u8>);
unsafe extern "C" fn os_write(s: *const clap_ostream, buf: *const c_void, n: u64) -> i64 {
    let out = &mut *((*s).ctx as *mut Out);
    if n > 0 {
        out.0
            .extend_from_slice(std::slice::from_raw_parts(buf as *const u8, n as usize));
    }
    n as i64
}

struct In<'a>(&'a [u8], usize);
unsafe extern "C" fn is_read(s: *const clap_istream, buf: *mut c_void, n: u64) -> i64 {
    let inp = &mut *((*s).ctx as *mut In);
    let k = (inp.0.len() - inp.1).min(n as usize);
    std::ptr::copy_nonoverlapping(inp.0.as_ptr().add(inp.1), buf as *mut u8, k);
    inp.1 += k;
    k as i64
}

// ------------------------------------------------------------------- events

unsafe extern "C" fn ev_size(_: *const clap_input_events) -> u32 {
    0
}
unsafe extern "C" fn ev_get(_: *const clap_input_events, _: u32) -> *const clap_event_header {
    std::ptr::null()
}
unsafe extern "C" fn ev_push(_: *const clap_output_events, _: *const clap_event_header) -> bool {
    true
}

// ------------------------------------------------------------------- plugin

pub struct ClapPlugin {
    _host: Box<clap_host>,
    _data: Box<HostData>,
    flags: Arc<HostFlags>,
    entry: *const clap_plugin_entry,
    plugin: *const clap_plugin,
    name: String,
    rate: f64,
    max_block: u32,
    active: bool,
    ins: Vec<u32>,
    outs: Vec<u32>,
    processor_taken: bool,
    editor: Option<EditorWindow>,
}

/// Plugin descriptors of a CLAP file: (id, name, vendor, version,
/// features).
pub type Described = (String, String, String, String, Vec<String>);

unsafe fn open(path: &str) -> Result<*const clap_plugin_entry, String> {
    let lib = super::dlopen(path)?;
    let entry = libc::dlsym(lib, c"clap_entry".as_ptr()) as *const clap_plugin_entry;
    if entry.is_null() {
        return Err("not a CLAP plugin (no clap_entry)".into());
    }
    if !clap_version_is_compatible((*entry).clap_version) {
        return Err("an incompatible CLAP version".into());
    }
    let cpath = CString::new(path).map_err(|_| "bad path")?;
    let Some(init) = (*entry).init else {
        return Err("clap_entry has no init".into());
    };
    if !init(cpath.as_ptr()) {
        return Err("the plugin's entry init failed".into());
    }
    Ok(entry)
}

unsafe fn factory(entry: *const clap_plugin_entry) -> Result<*const clap_plugin_factory, String> {
    let f = (*entry).get_factory.ok_or("no get_factory")?(CLAP_PLUGIN_FACTORY_ID.as_ptr())
        as *const clap_plugin_factory;
    if f.is_null() {
        return Err("no plugin factory".into());
    }
    Ok(f)
}

unsafe fn describe_one(d: *const clap_plugin_descriptor) -> Described {
    let mut features = Vec::new();
    if !(*d).features.is_null() {
        let mut k = 0;
        while !(*(*d).features.add(k)).is_null() && k < 64 {
            features.push(cstr(*(*d).features.add(k)));
            k += 1;
        }
    }
    (
        cstr((*d).id),
        cstr((*d).name),
        cstr((*d).vendor),
        cstr((*d).version),
        features,
    )
}

/// Every plugin in a CLAP file (scan helper only: loads the library).
pub unsafe fn describe(path: &str) -> Result<Vec<(Described, bool)>, String> {
    let entry = open(path)?;
    let f = factory(entry)?;
    let n = (*f).get_plugin_count.ok_or("no plugin count")?(f);
    let mut out = Vec::new();
    for i in 0..n {
        let d = (*f).get_plugin_descriptor.ok_or("no descriptor")?(f, i);
        if d.is_null() {
            continue;
        }
        let desc = describe_one(d);
        let effect = !desc
            .4
            .iter()
            .any(|x| x == "instrument" || x == "note-effect")
            || desc.4.iter().any(|x| x == "audio-effect");
        if !effect {
            continue;
        }
        // Instantiate to ask for audio inputs and an X11 editor.
        let flags = HostFlags::new();
        let gui = match ClapPlugin::create(entry, &desc.0, flags) {
            Ok(p) => {
                let has_in = p.ins.first().is_some_and(|c| *c > 0);
                let gui = p.gui_supported();
                if !has_in {
                    continue;
                }
                gui
            }
            Err(_) => false,
        };
        out.push((desc, gui));
    }
    Ok(out)
}

pub unsafe fn load(
    path: &str,
    id: &str,
    rate: f64,
    max_block: u32,
    flags: Arc<HostFlags>,
) -> Result<ClapPlugin, String> {
    let entry = open(path)?;
    let mut p = ClapPlugin::create(entry, id, flags)?;
    p.rate = rate;
    p.max_block = max_block;
    p.activate()?;
    Ok(p)
}

impl ClapPlugin {
    unsafe fn create(
        entry: *const clap_plugin_entry,
        id: &str,
        flags: Arc<HostFlags>,
    ) -> Result<ClapPlugin, String> {
        let f = factory(entry)?;
        let n = (*f).get_plugin_count.ok_or("no plugin count")?(f);
        let mut chosen = None;
        for i in 0..n {
            let d = (*f).get_plugin_descriptor.ok_or("no descriptor")?(f, i);
            if !d.is_null() && (id.is_empty() || cstr((*d).id) == id) {
                chosen = Some(d);
                break;
            }
        }
        let d = chosen.ok_or_else(|| format!("no plugin with the id {id}"))?;
        let data = Box::new(HostData {
            flags: flags.clone(),
            plugin: std::cell::Cell::new(std::ptr::null()),
        });
        let host = Box::new(clap_host {
            clap_version: CLAP_VERSION,
            host_data: &*data as *const HostData as *mut c_void,
            name: c"NIRUMASTERLAB".as_ptr(),
            vendor: c"NIRUX".as_ptr(),
            url: c"https://github.com/nirucon/nirux-audio".as_ptr(),
            version: c"1".as_ptr(),
            get_extension: Some(h_get_extension),
            request_restart: Some(h_request_restart),
            request_process: Some(h_request_process),
            request_callback: Some(h_request_callback),
        });
        let plugin = (*f).create_plugin.ok_or("no create_plugin")?(f, &*host, (*d).id);
        if plugin.is_null() {
            return Err("the factory did not create the plugin".into());
        }
        data.plugin.set(plugin);
        let mut me = ClapPlugin {
            _host: host,
            _data: data,
            flags,
            entry,
            plugin,
            name: cstr((*d).name),
            rate: 48000.0,
            max_block: 1024,
            active: false,
            ins: Vec::new(),
            outs: Vec::new(),
            processor_taken: false,
            editor: None,
        };
        if !(*plugin).init.ok_or("no init")?(plugin) {
            return Err("the plugin's init failed".into());
        }
        let ap = me.ext::<clap_plugin_audio_ports>(CLAP_EXT_AUDIO_PORTS);
        if let Some(ap) = ap.as_ref() {
            for input in [true, false] {
                let n = ap.count.map(|c| c(plugin, input)).unwrap_or(0).min(16);
                for i in 0..n {
                    let mut info: clap_audio_port_info = std::mem::zeroed();
                    let ch = match ap.get {
                        Some(g) if g(plugin, i, input, &mut info) => info.channel_count.min(32),
                        _ => 2,
                    };
                    if input {
                        me.ins.push(ch);
                    } else {
                        me.outs.push(ch);
                    }
                }
            }
        }
        Ok(me)
    }

    unsafe fn ext<T>(&self, id: &CStr) -> *const T {
        match (*self.plugin).get_extension {
            Some(g) => g(self.plugin, id.as_ptr()) as *const T,
            None => std::ptr::null(),
        }
    }

    unsafe fn activate(&mut self) -> Result<(), String> {
        let act = (*self.plugin).activate.ok_or("no activate")?;
        if !act(self.plugin, self.rate, 1, self.max_block) {
            return Err("the plugin refused to activate".into());
        }
        self.active = true;
        Ok(())
    }

    unsafe fn gui(&self) -> Option<&clap_plugin_gui> {
        self.ext::<clap_plugin_gui>(CLAP_EXT_GUI).as_ref()
    }

    fn gui_supported(&self) -> bool {
        unsafe {
            match self.gui().and_then(|g| g.is_api_supported) {
                Some(f) => f(self.plugin, CLAP_WINDOW_API_X11.as_ptr(), false),
                None => false,
            }
        }
    }
}

impl Plugin for ClapPlugin {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn latency(&mut self) -> u32 {
        unsafe {
            match self
                .ext::<clap_plugin_latency>(CLAP_EXT_LATENCY)
                .as_ref()
                .and_then(|l| l.get)
            {
                Some(g) => g(self.plugin),
                None => 0,
            }
        }
    }

    fn tail(&mut self) -> u32 {
        unsafe {
            match self
                .ext::<clap_plugin_tail>(CLAP_EXT_TAIL)
                .as_ref()
                .and_then(|l| l.get)
            {
                Some(g) => g(self.plugin).min(u32::MAX - 1),
                None => 0,
            }
        }
    }

    fn has_gui(&mut self) -> bool {
        self.gui_supported()
    }

    fn get_state(&mut self) -> Result<Vec<u8>, String> {
        unsafe {
            let st = self.ext::<clap_plugin_state>(CLAP_EXT_STATE);
            let save = st
                .as_ref()
                .and_then(|s| s.save)
                .ok_or("the plugin has no state")?;
            let mut out = Out(Vec::new());
            let os = clap_ostream {
                ctx: &mut out as *mut Out as *mut c_void,
                write: Some(os_write),
            };
            if !save(self.plugin, &os) {
                return Err("the plugin could not save its state".into());
            }
            let mut v = super::STATE_CLAP.to_vec();
            v.extend_from_slice(&out.0);
            Ok(v)
        }
    }

    fn set_state(&mut self, data: &[u8]) -> Result<(), String> {
        let body = data
            .strip_prefix(super::STATE_CLAP)
            .ok_or("this state is not a CLAP plugin's")?;
        unsafe {
            let st = self.ext::<clap_plugin_state>(CLAP_EXT_STATE);
            let load = st
                .as_ref()
                .and_then(|s| s.load)
                .ok_or("the plugin has no state")?;
            let mut inp = In(body, 0);
            let is = clap_istream {
                ctx: &mut inp as *mut In as *mut c_void,
                read: Some(is_read),
            };
            if !load(self.plugin, &is) {
                return Err("the plugin refused the state".into());
            }
        }
        Ok(())
    }

    fn needs_hold_for_state(&self) -> bool {
        false
    }

    fn take_processor(&mut self) -> Option<Box<dyn Processor>> {
        if self.processor_taken {
            return None;
        }
        self.processor_taken = true;
        Some(Box::new(ClapProc::new(
            self.plugin,
            &self.ins,
            &self.outs,
            self.max_block as usize,
        )))
    }

    fn show_editor(&mut self) -> Result<(), String> {
        if self.editor.is_some() {
            return Ok(());
        }
        unsafe {
            if !self.gui_supported() {
                return Err("the plugin has no X11 editor".into());
            }
            let g = *self.gui().ok_or("no gui")?;
            if !g.create.ok_or("no gui create")?(self.plugin, CLAP_WINDOW_API_X11.as_ptr(), false) {
                return Err("the plugin could not create its editor".into());
            }
            let (mut w, mut h) = (0u32, 0u32);
            if !g.get_size.is_some_and(|f| f(self.plugin, &mut w, &mut h)) || w == 0 || h == 0 {
                (w, h) = (640, 480);
            }
            let resizable = g.can_resize.is_some_and(|f| f(self.plugin));
            let win = match EditorWindow::open(&self.name, w, h, resizable) {
                Ok(win) => win,
                Err(e) => {
                    if let Some(d) = g.destroy {
                        d(self.plugin);
                    }
                    return Err(e);
                }
            };
            let cw = clap_window {
                api: CLAP_WINDOW_API_X11.as_ptr(),
                specific: clap_window_handle {
                    x11: win.win as std::ffi::c_ulong,
                },
            };
            if !g.set_parent.is_some_and(|f| f(self.plugin, &cw)) {
                if let Some(d) = g.destroy {
                    d(self.plugin);
                }
                return Err("the plugin's editor did not embed".into());
            }
            win.map();
            if let Some(s) = g.show {
                s(self.plugin);
            }
            self.flags.gui_closed.store(false, Ordering::Release);
            self.editor = Some(win);
        }
        Ok(())
    }

    fn hide_editor(&mut self) {
        if self.editor.is_none() {
            return;
        }
        unsafe {
            if let Some(g) = self.gui().copied() {
                if let Some(h) = g.hide {
                    h(self.plugin);
                }
                if let Some(d) = g.destroy {
                    d(self.plugin);
                }
            }
        }
        self.editor = None;
    }

    fn editor_open(&self) -> bool {
        self.editor.is_some()
    }

    fn editor_fd(&self) -> Option<i32> {
        self.editor.as_ref().map(|e| e.fd())
    }

    fn editor_window(&self) -> Option<&EditorWindow> {
        self.editor.as_ref()
    }

    fn idle(&mut self) -> bool {
        unsafe {
            if self.flags.callback.swap(false, Ordering::AcqRel) {
                if let Some(f) = (*self.plugin).on_main_thread {
                    f(self.plugin);
                }
            }
            if self.flags.gui_closed.swap(false, Ordering::AcqRel) {
                self.hide_editor();
            }
            if let Some((w, h)) = self.flags.take_resize() {
                if let Some(win) = self.editor.as_mut() {
                    win.resize(w, h);
                }
            }
            let events = self.editor.as_mut().map(|e| e.events()).unwrap_or_default();
            for ev in events {
                match ev {
                    WinEvent::Close => self.hide_editor(),
                    WinEvent::Resized(mut w, mut h) => {
                        let Some(g) = self.gui().copied() else {
                            continue;
                        };
                        if g.can_resize.is_some_and(|f| f(self.plugin)) {
                            if let Some(a) = g.adjust_size {
                                a(self.plugin, &mut w, &mut h);
                            }
                            if let Some(s) = g.set_size {
                                s(self.plugin, w, h);
                            }
                        }
                    }
                }
            }
        }
        self.flags.restart.swap(false, Ordering::AcqRel)
    }

    fn set_offline(&mut self, on: bool) -> bool {
        unsafe {
            let Some(get) = (*self.plugin).get_extension else {
                return false;
            };
            let ext = get(self.plugin, CLAP_EXT_RENDER.as_ptr()) as *const clap_plugin_render;
            if ext.is_null() {
                return false;
            }
            let mode = if on {
                CLAP_RENDER_OFFLINE
            } else {
                CLAP_RENDER_REALTIME
            };
            match (*ext).set {
                Some(set) => set(self.plugin, mode),
                None => false,
            }
        }
    }

    fn restart(&mut self) {
        unsafe {
            if self.active {
                if let Some(d) = (*self.plugin).deactivate {
                    d(self.plugin);
                }
                self.active = false;
            }
            if let Err(e) = self.activate() {
                eprintln!("{}: restart failed: {e}", self.name);
            }
        }
    }
}

impl Drop for ClapPlugin {
    fn drop(&mut self) {
        self.hide_editor();
        runloop::remove_timers_of(self.plugin as usize);
        runloop::remove_fd(-1, self.plugin as usize);
        unsafe {
            if self.active {
                if let Some(d) = (*self.plugin).deactivate {
                    d(self.plugin);
                }
            }
            if let Some(d) = (*self.plugin).destroy {
                d(self.plugin);
            }
            // The entry stays initialised: the library is never unloaded.
            let _ = self.entry;
        }
    }
}

// ---------------------------------------------------------------- processor

/// The audio-thread half: preallocated buffers and process structs.
pub struct ClapProc {
    plugin: *const clap_plugin,
    in_bufs: Vec<clap_audio_buffer>,
    out_bufs: Vec<clap_audio_buffer>,
    in_ptrs: Vec<Vec<*mut f32>>,
    out_ptrs: Vec<Vec<*mut f32>>,
    scratch_in: Vec<Vec<f32>>,
    scratch_out: Vec<Vec<f32>>,
    mono: Vec<f32>,
    ins: Vec<u32>,
    outs: Vec<u32>,
    in_events: Box<clap_input_events>,
    out_events: Box<clap_output_events>,
    steady: i64,
    started: bool,
}

unsafe impl Send for ClapProc {}

impl ClapProc {
    fn new(plugin: *const clap_plugin, ins: &[u32], outs: &[u32], max: usize) -> ClapProc {
        let total_in: usize = ins.iter().map(|c| *c as usize).sum();
        let total_out: usize = outs.iter().map(|c| *c as usize).sum();
        let mut me = ClapProc {
            plugin,
            in_bufs: Vec::new(),
            out_bufs: Vec::new(),
            in_ptrs: ins
                .iter()
                .map(|c| vec![std::ptr::null_mut(); *c as usize])
                .collect(),
            out_ptrs: outs
                .iter()
                .map(|c| vec![std::ptr::null_mut(); *c as usize])
                .collect(),
            scratch_in: (0..total_in).map(|_| vec![0.0; max]).collect(),
            scratch_out: (0..total_out).map(|_| vec![0.0; max]).collect(),
            mono: vec![0.0; max],
            ins: ins.to_vec(),
            outs: outs.to_vec(),
            in_events: Box::new(clap_input_events {
                ctx: std::ptr::null_mut(),
                size: Some(ev_size),
                get: Some(ev_get),
            }),
            out_events: Box::new(clap_output_events {
                ctx: std::ptr::null_mut(),
                try_push: Some(ev_push),
            }),
            steady: 0,
            started: false,
        };
        // Every channel starts on its own scratch buffer; the main ports are
        // pointed at the shared block per call.
        let mut k = 0;
        for p in me.in_ptrs.iter_mut() {
            for c in p.iter_mut() {
                *c = me.scratch_in[k].as_mut_ptr();
                k += 1;
            }
        }
        let mut k = 0;
        for p in me.out_ptrs.iter_mut() {
            for c in p.iter_mut() {
                *c = me.scratch_out[k].as_mut_ptr();
                k += 1;
            }
        }
        for (i, p) in me.in_ptrs.iter_mut().enumerate() {
            me.in_bufs.push(clap_audio_buffer {
                data32: p.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: me.ins[i],
                latency: 0,
                constant_mask: 0,
            });
        }
        for (i, p) in me.out_ptrs.iter_mut().enumerate() {
            me.out_bufs.push(clap_audio_buffer {
                data32: p.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: me.outs[i],
                latency: 0,
                constant_mask: 0,
            });
        }
        me
    }
}

impl Processor for ClapProc {
    fn resume(&mut self) {
        if !self.started {
            unsafe {
                if let Some(s) = (*self.plugin).start_processing {
                    s(self.plugin);
                }
            }
            self.started = true;
        }
    }

    fn suspend(&mut self) {
        if self.started {
            unsafe {
                if let Some(s) = (*self.plugin).stop_processing {
                    s(self.plugin);
                }
                if let Some(r) = (*self.plugin).reset {
                    r(self.plugin);
                }
            }
            self.started = false;
        }
    }

    unsafe fn process(
        &mut self,
        in_l: *mut f32,
        in_r: *mut f32,
        out_l: *mut f32,
        out_r: *mut f32,
        n: usize,
    ) {
        unsafe {
            // Main input: stereo from the block (mono: the sum's half).
            if let Some(p) = self.in_ptrs.first_mut() {
                match p.len() {
                    0 => {}
                    1 => {
                        for (i, m) in self.mono[..n].iter_mut().enumerate() {
                            *m = 0.5 * (*in_l.add(i) + *in_r.add(i));
                        }
                        p[0] = self.mono.as_mut_ptr();
                    }
                    _ => {
                        p[0] = in_l;
                        p[1] = in_r;
                    }
                }
            }
            // Other inputs (side chains) hear silence.
            let first = self.ins.first().copied().unwrap_or(0) as usize;
            for s in self.scratch_in.iter_mut().skip(first) {
                s[..n].fill(0.0);
            }
            let mono_out = self.outs.first() == Some(&1);
            if let Some(p) = self.out_ptrs.first_mut() {
                if !p.is_empty() {
                    p[0] = out_l;
                }
                if p.len() >= 2 {
                    p[1] = out_r;
                }
            }
            let pr = clap_process {
                steady_time: self.steady,
                frames_count: n as u32,
                transport: std::ptr::null(),
                audio_inputs: self.in_bufs.as_ptr(),
                audio_outputs: self.out_bufs.as_mut_ptr(),
                audio_inputs_count: self.in_bufs.len() as u32,
                audio_outputs_count: self.out_bufs.len() as u32,
                in_events: &*self.in_events,
                out_events: &*self.out_events,
            };
            if let Some(f) = (*self.plugin).process {
                f(self.plugin, &pr);
            }
            self.steady += n as i64;
            if mono_out {
                std::ptr::copy_nonoverlapping(out_l, out_r, n);
            } else if self.out_ptrs.first().is_none_or(|p| p.is_empty()) {
                std::ptr::write_bytes(out_l, 0, n);
                std::ptr::write_bytes(out_r, 0, n);
            }
        }
    }
}
