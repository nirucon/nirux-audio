//! The editor window: an X11 child window inside the host's plugin window,
//! with its own connection and thread. Nothing here touches the host's
//! event loop, so it works the same in CLAP, VST3 and LV2 hosts.
//!
//! The thread wakes 30 times a second while something moves (meters, the
//! reels, a drag) and about eight times a second when idle, to notice
//! automation and sound starting. It draws only what changed and uploads
//! only the pixels that changed (`Editor::tick`), through MIT-SHM when the
//! X server offers it (a local display), else with plain PutImage, and
//! waits for the server to take each frame before drawing the next, so a
//! busy editor never floods the X server the host draws with.
use super::editor::Editor;
use super::EditorSpec;
use crate::param::ParamInfo;
use crate::plugin::PluginInfo;
use crate::shared::Shared;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::{
    ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, InputFocus,
    KeyButMask, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// What the editor asks the host for, picked up on the host's thread.
#[derive(Default)]
pub struct Requests {
    pub resize: Mutex<Option<(u32, u32)>>,
}

pub struct EditorWindow {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub requests: Arc<Requests>,
    pub size: (u32, u32),
    /// The editor's own X11 window (LV2 hands it to the host).
    pub window_id: u32,
}

/// The screen's scale from `Xft.dpi` (1, 1.25, 1.5 or 2), read once.
pub fn auto_scale() -> f32 {
    static SCALE: OnceLock<f32> = OnceLock::new();
    *SCALE.get_or_init(|| {
        let dpi = (|| -> Option<f32> {
            let (conn, screen) = RustConnection::connect(None).ok()?;
            let root = conn.setup().roots.get(screen)?.root;
            let reply = conn
                .get_property(
                    false,
                    root,
                    x11rb::protocol::xproto::AtomEnum::RESOURCE_MANAGER,
                    x11rb::protocol::xproto::AtomEnum::STRING,
                    0,
                    1 << 20,
                )
                .ok()?
                .reply()
                .ok()?;
            let text = String::from_utf8_lossy(&reply.value).to_string();
            text.lines()
                .find_map(|l| l.strip_prefix("Xft.dpi:"))
                .and_then(|v| v.trim().parse::<f32>().ok())
        })()
        .unwrap_or(96.0);
        let s = dpi / 96.0;
        [1.0, 1.25, 1.5, 2.0]
            .into_iter()
            .min_by(|a, b| (a - s).abs().total_cmp(&(b - s).abs()))
            .unwrap_or(1.0)
    })
}

/// The size the editor will open at (device pixels).
pub fn preferred_size(spec: &EditorSpec) -> (u32, u32) {
    let s = super::settings::Settings::load();
    let scale = if s.scale_set { s.scale } else { auto_scale() };
    (
        (spec.width * scale).round() as u32,
        (spec.height * scale).round() as u32,
    )
}

impl EditorWindow {
    /// Open the editor inside `parent` (an X11 window id).
    pub fn open(
        parent: u32,
        spec: EditorSpec,
        info: &'static PluginInfo,
        params: &'static [ParamInfo],
        factory: &'static [&'static str],
        shared: Arc<Shared>,
        on_resize: Option<Box<dyn Fn(u32, u32) + Send>>,
    ) -> Result<EditorWindow, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Requests::default());
        let size = preferred_size(&spec);
        let (tx, rx) = std::sync::mpsc::channel::<Result<u32, String>>();
        let st = stop.clone();
        let rq = requests.clone();
        let thread = std::thread::Builder::new()
            .name(format!("{}-editor", info.slug))
            .spawn(move || {
                let editor = Editor::new(spec, info, params, factory, shared, auto_scale());
                match Window::create(parent, editor) {
                    Ok(mut w) => {
                        let _ = tx.send(Ok(w.win));
                        w.run(&st, &rq, on_resize.as_deref());
                        w.close();
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(window_id)) => Ok(EditorWindow {
                stop,
                thread: Some(thread),
                requests,
                size,
                window_id,
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("the editor did not start".into()),
        }
    }

    pub fn take_resize(&self) -> Option<(u32, u32)> {
        self.requests.resize.lock().ok()?.take()
    }
}

/// Run an editor as a standalone app's main window on the calling thread
/// until the window is closed or `stop` is set. `icon` is `_NET_WM_ICON`
/// data (width, height, ARGB pixels).
pub fn run_app(
    spec: EditorSpec,
    info: &'static PluginInfo,
    params: &'static [ParamInfo],
    factory: &'static [&'static str],
    shared: Arc<Shared>,
    title: &str,
    icon: Option<&[u32]>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let editor = Editor::new(spec, info, params, factory, shared, auto_scale());
    let mut w = Window::create_toplevel(editor, title, info.slug, icon)?;
    let requests = Requests::default();
    w.run(stop, &requests, None);
    w.close();
    Ok(())
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Window {
    conn: RustConnection,
    win: u32,
    gc: u32,
    depth: u8,
    editor: Editor,
    keymap: Vec<u32>,
    per_code: usize,
    min_code: u8,
    max_bytes: usize,
    visible: bool,
    /// The shared memory image (MIT-SHM), when the server has it.
    shm: Option<Shm>,
    /// Uploads were sent since the last sync with the server.
    sent: bool,
    /// A top-level window (the standalone app): the WM_DELETE_WINDOW atom.
    delete_atom: Option<u32>,
    /// The window manager asked a top-level window to close.
    closed: bool,
}

/// A shared memory segment the size of the window, attached to the server.
struct Shm {
    seg: u32,
    addr: *mut u8,
    w: usize,
    h: usize,
}

impl Shm {
    fn new(conn: &RustConnection, w: usize, h: usize) -> Option<Shm> {
        conn.shm_query_version().ok()?.reply().ok()?;
        let size = (w * h * 4).max(4);
        unsafe {
            let id = libc::shmget(libc::IPC_PRIVATE, size, libc::IPC_CREAT | 0o600);
            if id < 0 {
                return None;
            }
            let addr = libc::shmat(id, std::ptr::null(), 0);
            if addr as isize == -1 {
                libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
                return None;
            }
            let seg = conn.generate_id().ok();
            let ok = seg.is_some_and(|seg| {
                conn.shm_attach(seg, id as u32, true)
                    .ok()
                    .and_then(|c| c.check().ok())
                    .is_some()
            });
            // Freed once both sides have detached.
            libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
            if !ok {
                libc::shmdt(addr);
                return None;
            }
            Some(Shm {
                seg: seg?,
                addr: addr as *mut u8,
                w,
                h,
            })
        }
    }

    fn free(self, conn: &RustConnection) {
        let _ = conn.shm_detach(self.seg);
        let _ = conn.flush();
        unsafe {
            libc::shmdt(self.addr as *const libc::c_void);
        }
    }
}

impl Window {
    fn create(parent: u32, editor: Editor) -> Result<Window, String> {
        let (conn, _) = RustConnection::connect(None).map_err(|e| format!("X11: {e}"))?;
        let geo = conn
            .get_geometry(parent)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| format!("parent window: {e}"))?;
        let _ = geo;
        let (w, h) = editor.size();
        let win = conn.generate_id().map_err(|e| e.to_string())?;
        let mask = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS
            | EventMask::LEAVE_WINDOW
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::VISIBILITY_CHANGE;
        conn.create_window(
            x11rb::COPY_FROM_PARENT as u8,
            win,
            parent,
            0,
            0,
            w as u16,
            h as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(mask).background_pixel(0),
        )
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| format!("create window: {e}"))?;
        let depth = conn
            .get_geometry(win)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?
            .depth;
        let gc = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_gc(gc, win, &CreateGCAux::new())
            .map_err(|e| e.to_string())?;
        conn.map_window(win).map_err(|e| e.to_string())?;
        let setup = conn.setup();
        let (min_code, max_code) = (setup.min_keycode, setup.max_keycode);
        let km = conn
            .get_keyboard_mapping(min_code, max_code - min_code + 1)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        let max_bytes = conn.maximum_request_bytes().saturating_sub(64).max(16384);
        conn.flush().map_err(|e| e.to_string())?;
        Ok(Window {
            conn,
            win,
            gc,
            depth,
            editor,
            per_code: km.keysyms_per_keycode as usize,
            keymap: km.keysyms,
            min_code,
            max_bytes,
            visible: true,
            shm: None,
            sent: false,
            delete_atom: None,
            closed: false,
        })
    }

    /// A top-level window for a standalone app: titled, with the window
    /// manager's close button, a fixed size and an optional icon
    /// (`_NET_WM_ICON`: width, height, then ARGB pixels).
    fn create_toplevel(
        editor: Editor,
        title: &str,
        class: &str,
        icon: Option<&[u32]>,
    ) -> Result<Window, String> {
        use x11rb::protocol::xproto::{AtomEnum, PropMode};
        use x11rb::wrapper::ConnectionExt as _;
        let root = {
            let (conn, screen) = RustConnection::connect(None).map_err(|e| format!("X11: {e}"))?;
            let r = conn.setup().roots.get(screen).ok_or("no X11 screen")?.root;
            drop(conn);
            r
        };
        let mut w = Window::create(root, editor)?;
        let atom = |name: &str| -> Option<u32> {
            Some(
                w.conn
                    .intern_atom(false, name.as_bytes())
                    .ok()?
                    .reply()
                    .ok()?
                    .atom,
            )
        };
        let protocols = atom("WM_PROTOCOLS");
        let delete = atom("WM_DELETE_WINDOW");
        let utf8 = atom("UTF8_STRING");
        let net_name = atom("_NET_WM_NAME");
        let net_icon = atom("_NET_WM_ICON");
        let pid_atom = atom("_NET_WM_PID");
        let win = w.win;
        let _ = w.conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        );
        if let (Some(n), Some(u)) = (net_name, utf8) {
            let _ = w
                .conn
                .change_property8(PropMode::REPLACE, win, n, u, title.as_bytes());
        }
        let mut cls = Vec::new();
        cls.extend_from_slice(class.as_bytes());
        cls.push(0);
        cls.extend_from_slice(title.as_bytes());
        cls.push(0);
        let _ = w.conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            &cls,
        );
        if let (Some(p), Some(d)) = (protocols, delete) {
            let _ = w
                .conn
                .change_property32(PropMode::REPLACE, win, p, AtomEnum::ATOM, &[d]);
            w.delete_atom = Some(d);
        }
        if let (Some(a), Some(px)) = (net_icon, icon) {
            let _ = w
                .conn
                .change_property32(PropMode::REPLACE, win, a, AtomEnum::CARDINAL, px);
        }
        if let Some(a) = pid_atom {
            let _ = w.conn.change_property32(
                PropMode::REPLACE,
                win,
                a,
                AtomEnum::CARDINAL,
                &[std::process::id()],
            );
        }
        w.size_hints();
        let _ = w.conn.flush();
        Ok(w)
    }

    /// A top-level window keeps the editor's size (WM_NORMAL_HINTS with
    /// equal minimum and maximum).
    fn size_hints(&self) {
        use x11rb::protocol::xproto::{AtomEnum, PropMode};
        use x11rb::wrapper::ConnectionExt as _;
        if self.delete_atom.is_none() {
            return;
        }
        let (w, h) = self.editor.size();
        // flags: PMinSize (16) | PMaxSize (32); then x, y, w, h, min w/h, max w/h, ...
        let mut hints = [0u32; 18];
        hints[0] = 16 | 32;
        hints[5] = w;
        hints[6] = h;
        hints[7] = w;
        hints[8] = h;
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            self.win,
            AtomEnum::WM_NORMAL_HINTS,
            AtomEnum::WM_SIZE_HINTS,
            &hints,
        );
    }

    fn keysym(&self, code: u8, shift: bool) -> u32 {
        let i = (code.saturating_sub(self.min_code)) as usize * self.per_code;
        let base = self.keymap.get(i).copied().unwrap_or(0);
        let shifted = self.keymap.get(i + 1).copied().unwrap_or(0);
        if shift && shifted != 0 {
            shifted
        } else {
            base
        }
    }

    /// Wait until the server has taken what was sent (the shared image
    /// may then be written again, and the next frame never piles up).
    fn sync(&mut self) {
        if std::mem::take(&mut self.sent) {
            if let Ok(c) = self.conn.get_input_focus() {
                let _ = c.reply();
            }
        }
    }

    fn upload(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let (pw, ph) = {
            let pm = self.editor.pixmap();
            (pm.width() as i32, pm.height() as i32)
        };
        let x0 = x.clamp(0, pw);
        let y0 = y.clamp(0, ph);
        let x1 = (x + w).clamp(0, pw);
        let y1 = (y + h).clamp(0, ph);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.sent = true;
        if (self.depth == 24 || self.depth == 32)
            && std::env::var_os("NIRUX_AUDIO_NO_SHM").is_none()
        {
            let size_ok = self
                .shm
                .as_ref()
                .is_some_and(|m| m.w == pw as usize && m.h == ph as usize);
            if !size_ok {
                if let Some(old) = self.shm.take() {
                    self.sync();
                    old.free(&self.conn);
                }
                self.shm = Shm::new(&self.conn, pw as usize, ph as usize);
            }
            if let Some(m) = &self.shm {
                let src = self.editor.pixmap().data();
                let dst = unsafe { std::slice::from_raw_parts_mut(m.addr, m.w * m.h * 4) };
                for yy in y0..y1 {
                    let row = yy as usize * pw as usize;
                    for px in x0 as usize..x1 as usize {
                        let i = (row + px) * 4;
                        dst[i] = src[i + 2];
                        dst[i + 1] = src[i + 1];
                        dst[i + 2] = src[i];
                        dst[i + 3] = 255;
                    }
                }
                let _ = self.conn.shm_put_image(
                    self.win,
                    self.gc,
                    pw as u16,
                    ph as u16,
                    x0 as u16,
                    y0 as u16,
                    (x1 - x0) as u16,
                    (y1 - y0) as u16,
                    x0 as i16,
                    y0 as i16,
                    self.depth,
                    ImageFormat::Z_PIXMAP.into(),
                    false,
                    m.seg,
                    0,
                );
                return;
            }
        }
        let pm = self.editor.pixmap();
        let rw = (x1 - x0) as usize;
        let rows_per = (self.max_bytes / (rw * 4)).max(1);
        let src = pm.data();
        let mut yy = y0;
        while yy < y1 {
            let rows = ((y1 - yy) as usize).min(rows_per);
            let mut buf = Vec::with_capacity(rw * rows * 4);
            for r in 0..rows {
                let row = (yy as usize + r) * pw as usize;
                for px in 0..rw {
                    let i = (row + x0 as usize + px) * 4;
                    buf.extend_from_slice(&[src[i + 2], src[i + 1], src[i], 255]);
                }
            }
            let _ = self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.win,
                self.gc,
                rw as u16,
                rows as u16,
                x0 as i16,
                yy as i16,
                0,
                self.depth,
                &buf,
            );
            yy += rows as i32;
        }
    }

    fn run(
        &mut self,
        stop: &AtomicBool,
        requests: &Requests,
        on_resize: Option<&(dyn Fn(u32, u32) + Send)>,
    ) {
        let fd = self.conn.stream().as_raw_fd();
        // Draw the first frame.
        for (x, y, w, h) in self.editor.tick() {
            self.upload(x, y, w, h);
        }
        let _ = self.conn.flush();
        while !stop.load(Ordering::Acquire) && !self.closed {
            let busy = self.editor.busy();
            let timeout = if !self.visible {
                250
            } else if busy {
                33
            } else {
                120
            };
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            unsafe {
                libc::poll(&mut pfd, 1, timeout);
            }
            loop {
                let ev = match self.conn.poll_for_event() {
                    Ok(Some(ev)) => ev,
                    Ok(None) => break,
                    Err(_) => return,
                };
                self.event(ev);
            }
            if !self.visible {
                continue;
            }
            for (x, y, w, h) in self.editor.tick() {
                self.upload(x, y, w, h);
            }
            let _ = self.conn.flush();
            self.sync();
            if let Some(size) = self.editor.resize_to.take() {
                let _ = self.conn.configure_window(
                    self.win,
                    &x11rb::protocol::xproto::ConfigureWindowAux::new()
                        .width(size.0)
                        .height(size.1),
                );
                if let Ok(mut r) = requests.resize.lock() {
                    *r = Some(size);
                }
                if let Some(f) = on_resize {
                    f(size.0, size.1);
                }
                self.size_hints();
                let (w, h) = size;
                self.upload(0, 0, w as i32, h as i32);
            }
            if std::mem::take(&mut self.editor.want_focus) {
                let _ =
                    self.conn
                        .set_input_focus(InputFocus::PARENT, self.win, x11rb::CURRENT_TIME);
            }
            if let Some(dir) = self.editor.want_open.take() {
                let _ = std::process::Command::new("xdg-open")
                    .arg(dir)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
            let _ = self.conn.flush();
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Expose(e) => {
                self.upload(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
            }
            Event::MotionNotify(e) => self.editor.mouse_move(e.event_x as f32, e.event_y as f32),
            Event::ButtonPress(e) => {
                let shift = e.state.contains(KeyButMask::SHIFT);
                match e.detail {
                    4 => self.editor.wheel(1.0, shift),
                    5 => self.editor.wheel(-1.0, shift),
                    6 | 7 => {}
                    b => self
                        .editor
                        .mouse_down(b, e.event_x as f32, e.event_y as f32, shift),
                }
            }
            Event::ButtonRelease(e) => self.editor.mouse_up(e.detail),
            Event::LeaveNotify(_) => self.editor.leave(),
            Event::KeyPress(e) => {
                let shift = e.state.contains(KeyButMask::SHIFT);
                self.editor.set_mods(
                    e.state.contains(KeyButMask::CONTROL),
                    e.state.contains(KeyButMask::MOD1),
                );
                let sym = self.keysym(e.detail, shift);
                let ch = match sym {
                    0x20..=0x7e => Some(sym as u8 as char),
                    0xa0..=0xff => char::from_u32(sym),
                    0xffb0..=0xffb9 => Some((b'0' + (sym - 0xffb0) as u8) as char),
                    0xffae => Some('.'),
                    0xffad => Some('-'),
                    0xffab => Some('+'),
                    _ => None,
                };
                let enter = sym == 0xff0d || sym == 0xff8d;
                let escape = sym == 0xff1b;
                let backspace = sym == 0xff08;
                use super::editor::Nav;
                let nav = match sym {
                    0xff51 | 0xff96 => Some(Nav::Left),
                    0xff52 | 0xff97 => Some(Nav::Up),
                    0xff53 | 0xff98 => Some(Nav::Right),
                    0xff54 | 0xff99 => Some(Nav::Down),
                    0xff55 | 0xff9a => Some(Nav::PageUp),
                    0xff56 | 0xff9b => Some(Nav::PageDown),
                    0xff50 | 0xff95 => Some(Nav::Home),
                    0xff57 | 0xff9c => Some(Nav::End),
                    _ => None,
                };
                match nav {
                    Some(k) => {
                        self.editor.nav(k);
                    }
                    None => {
                        self.editor.key(ch, enter, escape, backspace);
                    }
                }
            }
            Event::VisibilityNotify(e) => {
                self.visible = e.state != x11rb::protocol::xproto::Visibility::FULLY_OBSCURED;
            }
            Event::UnmapNotify(_) => self.visible = false,
            Event::ClientMessage(e) => {
                if self.delete_atom.is_some()
                    && e.data.as_data32()[0] == self.delete_atom.unwrap_or(0)
                {
                    self.closed = true;
                }
            }
            Event::MapNotify(_) => self.visible = true,
            _ => {}
        }
    }

    fn close(&mut self) {
        self.sync();
        if let Some(m) = self.shm.take() {
            m.free(&self.conn);
        }
        let _ = self.conn.destroy_window(self.win);
        let _ = self.conn.free_gc(self.gc);
        let _ = self.conn.flush();
    }
}
