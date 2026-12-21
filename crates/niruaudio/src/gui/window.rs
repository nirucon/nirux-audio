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
//!
//! A standalone app's window (`run_app`) fills whatever size the window
//! manager gives it (`Editor::fit`); embedded editors keep their size. The
//! window owns the X selections the displays copy to
//! (`Shared::set_clipboard`) and fetches pastes for them
//! (`Shared::request_paste`).
use super::editor::Editor;
use super::keys::{KeyDecoder, KeyEvent, Keymap};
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
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateGCAux, CreateWindowAux,
    EventMask, ImageFormat, InputFocus, KeyButMask, NotifyDetail, PropMode, SelectionNotifyEvent,
    WindowClass, SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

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

/// How long a key must stay up to count as let go (auto-repeat's release
/// and press come together).
const RELEASE_MS: u128 = 30;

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

/// The size the editor will open at (device pixels): the panel plus the
/// wood cheeks beside it (`super::cheeks`), for the plugin `slug`.
pub fn preferred_size(spec: &EditorSpec, slug: &str) -> (u32, u32) {
    let s = super::settings::Settings::load();
    let scale = if s.scale_set { s.scale } else { auto_scale() };
    let wood = super::cheeks::wood_for(slug, &s.cheeks);
    (
        (spec.width * scale).round() as u32 + super::cheeks::extra(wood, scale),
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
        let size = preferred_size(&spec, info.slug);
        let (tx, rx) = std::sync::mpsc::channel::<Result<u32, String>>();
        let st = stop.clone();
        let rq = requests.clone();
        let thread = std::thread::Builder::new()
            .name(format!("{}-editor", info.slug))
            .spawn(move || {
                let editor = Editor::new(spec, info, params, factory, shared, auto_scale());
                match Window::create(parent, editor, false) {
                    Ok(mut w) => {
                        if w.editor.spec().accept_drops {
                            w.enable_drops();
                        }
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
    run_app_placed(
        spec,
        info,
        params,
        factory,
        shared,
        title,
        icon,
        stop,
        Placement::default(),
    )
}

/// Where a window was when it closed (root pixels), shared with the
/// thread that opened it.
pub type LastPos = Arc<std::sync::Mutex<Option<(i32, i32)>>>;

/// Where a plugin window of a host opens (NIRUDAW): kept above the host's
/// window (`WM_TRANSIENT_FOR`), at a position (root pixels), and where it
/// was when it closed (written to `last`).
#[derive(Clone, Default)]
pub struct Placement {
    pub transient_for: Option<u32>,
    pub pos: Option<(i32, i32)>,
    pub last: Option<LastPos>,
}

/// `run_app` placed by a host.
#[allow(clippy::too_many_arguments)]
pub fn run_app_placed(
    spec: EditorSpec,
    info: &'static PluginInfo,
    params: &'static [ParamInfo],
    factory: &'static [&'static str],
    shared: Arc<Shared>,
    title: &str,
    icon: Option<&[u32]>,
    stop: &AtomicBool,
    place: Placement,
) -> Result<(), String> {
    let editor = Editor::new(spec, info, params, factory, shared, auto_scale());
    let mut w = Window::create_toplevel_placed(editor, title, info.slug, icon, &place)?;
    let requests = Requests::default();
    w.run(stop, &requests, None);
    if let Some(last) = &place.last {
        if let Some(p) = w.root_position() {
            if let Ok(mut l) = last.lock() {
                *l = Some(p);
            }
        }
    }
    w.close();
    Ok(())
}

/// The display's refresh rate (RandR), 60 when unknown; `NIRUAUDIO_FPS`
/// overrides it.
fn refresh_rate(conn: &RustConnection, root: u32) -> u32 {
    use x11rb::protocol::randr::ConnectionExt as _;
    if let Some(v) = std::env::var("NIRUAUDIO_FPS")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
    {
        return v.clamp(10, 240);
    }
    let r = conn
        .randr_get_screen_info(root)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.rate as u32)
        .unwrap_or(0);
    if (30..=240).contains(&r) {
        r
    } else {
        60
    }
}

/// The atoms the window uses for its selections.
#[derive(Clone, Copy, Default)]
struct Atoms {
    clipboard: u32,
    targets: u32,
    utf8: u32,
    text: u32,
    incr: u32,
    /// The property a paste is delivered to.
    paste: u32,
}

impl Atoms {
    fn new(conn: &RustConnection) -> Atoms {
        let names = [
            "CLIPBOARD",
            "TARGETS",
            "UTF8_STRING",
            "TEXT",
            "INCR",
            "NIRUX_AUDIO_PASTE",
        ];
        let cookies: Vec<_> = names
            .iter()
            .map(|n| conn.intern_atom(false, n.as_bytes()).ok())
            .collect();
        let mut v = [0u32; 6];
        for (slot, c) in v.iter_mut().zip(cookies) {
            *slot = c.and_then(|c| c.reply().ok()).map_or(0, |r| r.atom);
        }
        Atoms {
            clipboard: v[0],
            targets: v[1],
            utf8: v[2],
            text: v[3],
            incr: v[4],
            paste: v[5],
        }
    }
}

/// The keyboard mapping of the server (core protocol).
fn load_keymap(conn: &RustConnection) -> Option<Keymap> {
    let setup = conn.setup();
    let (min_code, max_code) = (setup.min_keycode, setup.max_keycode);
    let km = conn
        .get_keyboard_mapping(min_code, max_code - min_code + 1)
        .ok()?
        .reply()
        .ok()?;
    let mm = conn.get_modifier_mapping().ok()?.reply().ok();
    let (codes, per_mod) = mm
        .map(|m| {
            let per = m.keycodes_per_modifier() as usize;
            (m.keycodes, per)
        })
        .unwrap_or_default();
    Some(Keymap::new(
        min_code,
        km.keysyms_per_keycode as usize,
        km.keysyms,
        &codes,
        per_mod,
    ))
}

/// A colour as a pixel of a 24 or 32 bit TrueColor window.
fn pixel(c: super::theme::Rgb) -> u32 {
    ((c.0 as u32) << 16) | ((c.1 as u32) << 8) | c.2 as u32
}

/// Text in ISO 8859-1 (the STRING target); other characters become '?'.
fn latin1(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| {
            if (c as u32) < 256 {
                c as u32 as u8
            } else {
                b'?'
            }
        })
        .collect()
}

/// The largest paste taken (bytes).
const PASTE_MAX: u32 = 1 << 20;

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
    keys: KeyDecoder,
    /// A key let go: (keycode, unshifted keysym, when). Auto-repeat sends
    /// a release and a press at once, so a release counts only when no
    /// press of the same key follows within `RELEASE_MS`.
    released: Option<(u8, u32, std::time::Instant)>,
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
    /// A standalone app's window (fills its size, see `Editor::fit`).
    toplevel: bool,
    /// A new size from ConfigureNotify, applied after the events.
    pending_size: Option<(u32, u32)>,
    /// The background pixel set on the window.
    bg: u32,
    /// A top-level window's title, and whether it shows the unsaved
    /// mark now (`Editor::title_mark`).
    title: String,
    title_marked: bool,
    atoms: Atoms,
    /// The text this window offers as PRIMARY [0] and CLIPBOARD [1].
    selections: [Option<String>; 2],
    /// A paste on its way: (selection atom, asked for STRING already).
    pasting: Option<(u32, bool)>,
    /// The time of the last input event (for selection ownership).
    last_time: u32,
    /// `Shared::text_focus` when last seen.
    text_focus: bool,
    /// Drag and drop (top-level windows): the atoms, the source of the
    /// drag over the window, whether it offers files, the last position
    /// (window pixels) and the root window.
    dnd: super::xdnd::Atoms,
    dnd_source: u32,
    dnd_files: bool,
    dnd_pos: (f32, f32),
    root: u32,
    /// The display's refresh rate (Hz) and when the next paced frame is due.
    refresh: u32,
    next_frame: std::time::Instant,
    /// Wood cheeks beside the panel (embedded editors only): the wood,
    /// one cheek's width (device pixels; the panel starts there) and the
    /// cheeks as drawn, kept until the size or scale changes.
    wood: Option<super::cheeks::Wood>,
    cheek: u32,
    cheek_cache: Option<super::cheeks::Cache>,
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
    fn create(parent: u32, editor: Editor, toplevel: bool) -> Result<Window, String> {
        let (conn, _) = RustConnection::connect(None).map_err(|e| format!("X11: {e}"))?;
        let geo = conn
            .get_geometry(parent)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| format!("parent window: {e}"))?;
        let _ = geo;
        let (w, h) = editor.size();
        let wood = if toplevel {
            None
        } else {
            super::cheeks::wood_for(editor.slug(), &editor.settings.cheeks)
        };
        let cheek = if wood.is_some() {
            super::cheeks::width(editor.scale())
        } else {
            0
        };
        let w = w + 2 * cheek;
        let win = conn.generate_id().map_err(|e| e.to_string())?;
        let mask = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS
            | EventMask::KEY_RELEASE
            | EventMask::LEAVE_WINDOW
            | EventMask::FOCUS_CHANGE
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::VISIBILITY_CHANGE;
        let bg = pixel(editor.background());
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
            &CreateWindowAux::new()
                .event_mask(mask)
                .background_pixel(if toplevel { bg } else { 0 }),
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
        if !toplevel {
            conn.map_window(win).map_err(|e| e.to_string())?;
        }
        let keymap = load_keymap(&conn).ok_or("no keyboard mapping")?;
        let atoms = Atoms::new(&conn);
        let max_bytes = conn.maximum_request_bytes().saturating_sub(64).max(16384);
        conn.flush().map_err(|e| e.to_string())?;
        Ok(Window {
            conn,
            win,
            gc,
            depth,
            editor,
            keys: KeyDecoder::new(keymap),
            released: None,
            max_bytes,
            visible: true,
            shm: None,
            sent: false,
            delete_atom: None,
            closed: false,
            toplevel,
            pending_size: None,
            bg: if toplevel { bg } else { 0 },
            title: String::new(),
            title_marked: false,
            atoms,
            selections: [None, None],
            pasting: None,
            last_time: 0,
            text_focus: false,
            dnd: super::xdnd::Atoms::default(),
            dnd_source: 0,
            dnd_files: false,
            dnd_pos: (0.0, 0.0),
            root: 0,
            refresh: 60,
            next_frame: std::time::Instant::now(),
            wood,
            cheek,
            cheek_cache: None,
        })
    }

    /// A top-level window for a standalone app: titled, with the window
    /// manager's close button and an optional icon (`_NET_WM_ICON`: width,
    /// height, then ARGB pixels). It fills whatever size it gets; with
    /// `app_window = "float"` it asks to float at its own size (a dialog).
    /// Where the window is on the root (its top left corner, the frame
    /// left out).
    fn root_position(&self) -> Option<(i32, i32)> {
        let t = self
            .conn
            .translate_coordinates(self.win, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some((t.dst_x as i32, t.dst_y as i32))
    }

    fn create_toplevel_placed(
        mut editor: Editor,
        title: &str,
        class: &str,
        icon: Option<&[u32]>,
        place: &Placement,
    ) -> Result<Window, String> {
        let root = {
            let (conn, screen) = RustConnection::connect(None).map_err(|e| format!("X11: {e}"))?;
            let r = conn.setup().roots.get(screen).ok_or("no X11 screen")?.root;
            drop(conn);
            r
        };
        editor.set_toplevel();
        let floats = editor.settings.app_floats();
        let mut w = Window::create(root, editor, true)?;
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
        let wtype = atom("_NET_WM_WINDOW_TYPE");
        let wtype_value = atom(if floats {
            "_NET_WM_WINDOW_TYPE_DIALOG"
        } else {
            "_NET_WM_WINDOW_TYPE_NORMAL"
        });
        let win = w.win;
        w.title = title.to_string();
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
        if let (Some(t), Some(v)) = (wtype, wtype_value) {
            let _ = w
                .conn
                .change_property32(PropMode::REPLACE, win, t, AtomEnum::ATOM, &[v]);
        }
        // Files can be dropped on it (XDND).
        w.dnd = super::xdnd::Atoms::new(&w.conn);
        w.root = root;
        if w.dnd.aware != 0 {
            let _ = w.conn.change_property32(
                PropMode::REPLACE,
                win,
                w.dnd.aware,
                AtomEnum::ATOM,
                &[super::xdnd::VERSION],
            );
        }
        w.refresh = refresh_rate(&w.conn, root);
        w.size_hints();
        if let Some(parent) = place.transient_for {
            let _ = w.conn.change_property32(
                PropMode::REPLACE,
                win,
                AtomEnum::WM_TRANSIENT_FOR,
                AtomEnum::WINDOW,
                &[parent],
            );
        }
        if let Some((x, y)) = place.pos {
            w.place_at(x, y);
        }
        // The editor fills the window from the start; the window manager's
        // size arrives as ConfigureNotify.
        let (iw, ih) = w.editor.size();
        w.editor.fit(iw, ih);
        let _ = w.conn.map_window(win);
        let _ = w.conn.flush();
        Ok(w)
    }

    /// WM_NORMAL_HINTS of a top-level window: the smallest size (the
    /// minimum logical size at the smallest step) and the natural size at
    /// the preferred scale; no maximum, so a tiling window manager can
    /// give it any size.
    /// Ask to be at (x, y) on the root (a host remembered it): the
    /// position goes into the size hints as the user's choice, and the
    /// window is moved there before it is mapped.
    fn place_at(&self, x: i32, y: i32) {
        let reply = self
            .conn
            .get_property(
                false,
                self.win,
                AtomEnum::WM_NORMAL_HINTS,
                AtomEnum::WM_SIZE_HINTS,
                0,
                18,
            )
            .ok()
            .and_then(|c| c.reply().ok());
        let mut hints = [0u32; 18];
        if let Some(r) = reply {
            if let Some(v) = r.value32() {
                for (i, x) in v.take(18).enumerate() {
                    hints[i] = x;
                }
            }
        }
        // USPosition (1) | PPosition (4).
        hints[0] |= 1 | 4;
        hints[1] = x as u32;
        hints[2] = y as u32;
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            self.win,
            AtomEnum::WM_NORMAL_HINTS,
            AtomEnum::WM_SIZE_HINTS,
            &hints,
        );
        let _ = self.conn.configure_window(
            self.win,
            &x11rb::protocol::xproto::ConfigureWindowAux::new().x(x).y(y),
        );
    }

    fn size_hints(&self) {
        if !self.toplevel {
            return;
        }
        let (nw, nh) = self.editor.natural_size();
        let (mw, mh) = self.editor.min_size();
        let pref = self.editor.settings.scale;
        let min_s = super::editor::MIN_FIT_SCALE;
        let (w, h) = ((nw * pref).round() as u32, (nh * pref).round() as u32);
        // flags: PSize (8) | PMinSize (16) | PBaseSize (256); then x, y,
        // w, h, min w/h, max w/h, inc w/h, aspects, base w/h, gravity.
        let mut hints = [0u32; 18];
        hints[0] = 8 | 16 | 256;
        hints[3] = w;
        hints[4] = h;
        hints[5] = (mw * min_s).ceil() as u32;
        hints[6] = (mh * min_s).ceil() as u32;
        hints[15] = w;
        hints[16] = h;
        let _ = self.conn.change_property32(
            PropMode::REPLACE,
            self.win,
            AtomEnum::WM_NORMAL_HINTS,
            AtomEnum::WM_SIZE_HINTS,
            &hints,
        );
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
                    (x0 + self.cheek as i32) as i16,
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
                (x0 + self.cheek as i32) as i16,
                yy as i16,
                0,
                self.depth,
                &buf,
            );
            yy += rows as i32;
        }
    }

    /// Send the wood cheeks (drawn once per size and scale, then kept).
    fn upload_cheeks(&mut self) {
        let Some(wood) = self.wood else {
            self.cheek_cache = None;
            return;
        };
        let cw = self.cheek;
        let (pw, h) = {
            let pm = self.editor.pixmap();
            (pm.width(), pm.height())
        };
        let scale = self.editor.scale();
        let key = (wood, cw, h, scale.to_bits());
        if self.cheek_cache.as_ref().map(|c| c.key) != Some(key) {
            self.cheek_cache = super::cheeks::Cache::build(wood, self.editor.slug(), scale, cw, h);
        }
        let Some(cache) = &self.cheek_cache else {
            return;
        };
        let rows_per = (self.max_bytes / (cw as usize * 4)).max(1);
        for (data, x) in [(&cache.left, 0u32), (&cache.right, cw + pw)] {
            let mut y = 0usize;
            while y < h as usize {
                let rows = (h as usize - y).min(rows_per);
                let a = y * cw as usize * 4;
                let b = (y + rows) * cw as usize * 4;
                let _ = self.conn.put_image(
                    ImageFormat::Z_PIXMAP,
                    self.win,
                    self.gc,
                    cw as u16,
                    rows as u16,
                    x as i16,
                    y as i16,
                    0,
                    self.depth,
                    &data[a..b],
                );
                y += rows;
            }
        }
        self.sent = true;
    }

    /// An Expose of the window (window pixels): the panel's part and the
    /// cheeks when they are touched.
    fn expose(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let c = self.cheek as i32;
        if c > 0 {
            let pw = self.editor.pixmap().width() as i32;
            if x < c || x + w > c + pw {
                self.upload_cheeks();
            }
        }
        self.upload(x - c, y, w, h);
    }

    /// The editor or the cheeks changed size: resize the window to the
    /// panel plus the cheeks, tell the host, and send everything.
    fn resized(
        &mut self,
        size: (u32, u32),
        requests: &Requests,
        on_resize: Option<&(dyn Fn(u32, u32) + Send)>,
    ) {
        let outer = (size.0 + 2 * self.cheek, size.1);
        let _ = self.conn.configure_window(
            self.win,
            &x11rb::protocol::xproto::ConfigureWindowAux::new()
                .width(outer.0)
                .height(outer.1),
        );
        if !self.toplevel {
            if let Ok(mut r) = requests.resize.lock() {
                *r = Some(outer);
            }
            if let Some(f) = on_resize {
                f(outer.0, outer.1);
            }
            let (w, h) = size;
            self.upload(0, 0, w as i32, h as i32);
            self.upload_cheeks();
        }
        self.size_hints();
    }

    /// The cheeks setting changed (another plugin window or NIRUSETTINGS
    /// wrote the shared file): true when the window must change.
    fn cheeks_changed(&mut self) -> bool {
        if self.toplevel {
            return false;
        }
        let wood = super::cheeks::wood_for(self.editor.slug(), &self.editor.settings.cheeks);
        let cheek = if wood.is_some() {
            super::cheeks::width(self.editor.scale())
        } else {
            0
        };
        if wood == self.wood && cheek == self.cheek {
            return false;
        }
        self.wood = wood;
        self.cheek = cheek;
        true
    }

    fn run(
        &mut self,
        stop: &AtomicBool,
        requests: &Requests,
        on_resize: Option<&(dyn Fn(u32, u32) + Send)>,
    ) {
        // Draw the first frame.
        for (x, y, w, h) in self.editor.tick() {
            self.upload(x, y, w, h);
        }
        self.upload_cheeks();
        let _ = self.conn.flush();
        while !stop.load(Ordering::Acquire) && !self.closed {
            let busy = self.editor.busy();
            let hz = self.editor.frame_rate().min(self.refresh);
            let timeout = if !self.visible {
                250
            } else if hz > 0 {
                // Paced frames (a smooth playhead): wait until the next one.
                let period = std::time::Duration::from_secs_f64(1.0 / hz as f64);
                let now = std::time::Instant::now();
                if self.next_frame <= now {
                    self.next_frame = (self.next_frame + period).max(now);
                }
                self.next_frame.saturating_duration_since(now).as_millis() as i32
            } else if busy {
                33
            } else {
                120
            };
            // A key let go is confirmed after `RELEASE_MS`.
            let timeout = if self.released.is_some() {
                timeout.min(RELEASE_MS as i32 + 5)
            } else {
                timeout
            };
            if !self.step(timeout, requests, on_resize) {
                return;
            }
        }
    }

    /// One turn of the loop: wait up to `timeout` ms for events, handle
    /// them, draw and upload what changed. False when the connection is gone.
    /// A standalone app's full-screen request (`Shared::fullscreen_request`),
    /// sent to the window manager as _NET_WM_STATE.
    fn fullscreen(&mut self) {
        let want = self
            .editor
            .shared()
            .fullscreen_request
            .swap(0, Ordering::AcqRel);
        if want == 0 {
            return;
        }
        if want == 3 {
            self.raise();
            return;
        }
        let atom = |name: &str| -> Option<u32> {
            Some(
                self.conn
                    .intern_atom(false, name.as_bytes())
                    .ok()?
                    .reply()
                    .ok()?
                    .atom,
            )
        };
        let (Some(state), Some(full)) = (atom("_NET_WM_STATE"), atom("_NET_WM_STATE_FULLSCREEN"))
        else {
            return;
        };
        let ev = x11rb::protocol::xproto::ClientMessageEvent::new(
            32,
            self.win,
            state,
            [if want == 2 { 1 } else { 0 }, full, 0, 1, 0],
        );
        let _ = self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ev,
        );
        let _ = self.conn.flush();
    }

    /// Bring the window up (a second start of the app asked): mapped,
    /// on top and activated through the window manager.
    fn raise(&mut self) {
        let _ = self.conn.map_window(self.win);
        let _ = self.conn.configure_window(
            self.win,
            &x11rb::protocol::xproto::ConfigureWindowAux::new()
                .stack_mode(x11rb::protocol::xproto::StackMode::ABOVE),
        );
        if let Some(active) = self
            .conn
            .intern_atom(false, b"_NET_ACTIVE_WINDOW")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom)
        {
            // Source 1: an application asks.
            let ev = x11rb::protocol::xproto::ClientMessageEvent::new(
                32,
                self.win,
                active,
                [1, 0, 0, 0, 0],
            );
            let _ = self.conn.send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            );
        }
        let _ = self.conn.flush();
    }

    fn step(
        &mut self,
        timeout: i32,
        requests: &Requests,
        on_resize: Option<&(dyn Fn(u32, u32) + Send)>,
    ) -> bool {
        let fd = self.conn.stream().as_raw_fd();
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
                Err(_) => return false,
            };
            self.event(ev);
        }
        if let Some((_, sym, t)) = self.released {
            if t.elapsed().as_millis() >= RELEASE_MS {
                self.released = None;
                self.editor.key_up(sym);
            }
        }
        // A top-level window got a new size: fill it.
        if let Some((w, h)) = self.pending_size.take() {
            if self.editor.device_size() != Some((w, h)) {
                self.editor.fit(w, h);
            }
        }
        self.clipboard();
        if self.toplevel {
            self.fullscreen();
            self.title_mark();
        }
        if self.toplevel {
            let bg = pixel(self.editor.background());
            if bg != self.bg {
                self.bg = bg;
                let _ = self.conn.change_window_attributes(
                    self.win,
                    &ChangeWindowAttributesAux::new().background_pixel(bg),
                );
            }
        }
        if !self.visible {
            return true;
        }
        for (x, y, w, h) in self.editor.tick() {
            self.upload(x, y, w, h);
        }
        let _ = self.conn.flush();
        self.sync();
        let cheeks = self.cheeks_changed();
        if let Some(size) = self.editor.resize_to.take() {
            self.cheeks_changed();
            self.resized(size, requests, on_resize);
        } else if cheeks {
            let size = self.editor.size();
            self.resized(size, requests, on_resize);
        }
        let focus = self.editor.shared_text_focus();
        if std::mem::take(&mut self.editor.want_focus) || (focus && !self.text_focus) {
            let _ = self
                .conn
                .set_input_focus(InputFocus::PARENT, self.win, x11rb::CURRENT_TIME);
        }
        self.text_focus = focus;
        if let Some(dir) = self.editor.want_open.take() {
            let _ = std::process::Command::new("xdg-open")
                .arg(dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
        let _ = self.conn.flush();
        true
    }

    /// A top-level window whose spec asks for it: " *" after the title
    /// while the sound is not saved.
    fn title_mark(&mut self) {
        let Some(on) = self.editor.title_mark() else {
            return;
        };
        if on == self.title_marked {
            return;
        }
        self.title_marked = on;
        let text = if on {
            format!("{} *", self.title)
        } else {
            self.title.clone()
        };
        let _ = self.conn.change_property8(
            PropMode::REPLACE,
            self.win,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            text.as_bytes(),
        );
        let utf8 = self.conn.intern_atom(false, b"UTF8_STRING");
        let name = self.conn.intern_atom(false, b"_NET_WM_NAME");
        if let (Ok(Ok(u)), Ok(Ok(n))) = (utf8.map(|c| c.reply()), name.map(|c| c.reply())) {
            let _ = self.conn.change_property8(
                PropMode::REPLACE,
                self.win,
                n.atom,
                u.atom,
                text.as_bytes(),
            );
        }
    }

    // ------------------------------------------------------- selections

    fn sel_index(&self, selection: u32) -> Option<usize> {
        if selection == u32::from(AtomEnum::PRIMARY) {
            Some(0)
        } else if selection == self.atoms.clipboard && selection != 0 {
            Some(1)
        } else {
            None
        }
    }

    fn time(&self) -> u32 {
        if self.last_time != 0 {
            self.last_time
        } else {
            x11rb::CURRENT_TIME
        }
    }

    /// Take the selections the displays offer and the pastes they ask for.
    fn clipboard(&mut self) {
        for (primary, text) in self.editor.shared().take_clipboard() {
            let sel = if primary {
                u32::from(AtomEnum::PRIMARY)
            } else {
                self.atoms.clipboard
            };
            if sel == 0 {
                continue;
            }
            let _ = self.conn.set_selection_owner(self.win, sel, self.time());
            // ICCCM: check that the selection was taken (a later time of
            // another owner wins).
            let owner = self
                .conn
                .get_selection_owner(sel)
                .ok()
                .and_then(|c| c.reply().ok())
                .map_or(0, |r| r.owner);
            self.selections[if primary { 0 } else { 1 }] = (owner == self.win).then_some(text);
        }
        if let Some(primary) = self.editor.shared().take_paste_request() {
            let sel = if primary {
                u32::from(AtomEnum::PRIMARY)
            } else {
                self.atoms.clipboard
            };
            if sel != 0 {
                self.pasting = Some((sel, false));
                let _ = self.conn.delete_property(self.win, self.atoms.paste);
                let _ = self.conn.convert_selection(
                    self.win,
                    sel,
                    self.atoms.utf8,
                    self.atoms.paste,
                    self.time(),
                );
            }
        }
    }

    /// Another client asks for a selection this window owns.
    fn selection_request(&mut self, e: x11rb::protocol::xproto::SelectionRequestEvent) {
        let text = self
            .sel_index(e.selection)
            .and_then(|i| self.selections[i].clone());
        // Obsolete clients give no property: use the target.
        let prop = if e.property == 0 {
            e.target
        } else {
            e.property
        };
        let a = self.atoms;
        let ok = match text {
            None => false,
            Some(_) if e.target == a.targets => {
                let list = [a.targets, a.utf8, u32::from(AtomEnum::STRING), a.text];
                self.conn
                    .change_property32(PropMode::REPLACE, e.requestor, prop, AtomEnum::ATOM, &list)
                    .is_ok()
            }
            Some(t) if e.target == a.utf8 || e.target == a.text => self
                .conn
                .change_property8(PropMode::REPLACE, e.requestor, prop, a.utf8, t.as_bytes())
                .is_ok(),
            Some(t) if e.target == u32::from(AtomEnum::STRING) => self
                .conn
                .change_property8(
                    PropMode::REPLACE,
                    e.requestor,
                    prop,
                    AtomEnum::STRING,
                    &latin1(&t),
                )
                .is_ok(),
            Some(_) => false,
        };
        let reply = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: e.time,
            requestor: e.requestor,
            selection: e.selection,
            target: e.target,
            property: if ok { prop } else { 0 },
        };
        let _ = self
            .conn
            .send_event(false, e.requestor, EventMask::NO_EVENT, reply);
        let _ = self.conn.flush();
    }

    // ------------------------------------------------------- drag and drop

    /// Take dropped files in an embedded window too (`EditorSpec::accept_drops`):
    /// XdndAware on the editor's own window.
    fn enable_drops(&mut self) {
        let Some(root) = self.conn.setup().roots.first().map(|r| r.root) else {
            return;
        };
        self.dnd = super::xdnd::Atoms::new(&self.conn);
        self.root = root;
        if self.dnd.aware != 0 {
            let _ = self.conn.change_property32(
                PropMode::REPLACE,
                self.win,
                self.dnd.aware,
                AtomEnum::ATOM,
                &[super::xdnd::VERSION],
            );
            let _ = self.conn.flush();
        }
    }

    /// Whether this window takes XDND drops (top-level, or embedded with
    /// `accept_drops`).
    fn takes_drops(&self) -> bool {
        self.toplevel || self.dnd.aware != 0
    }

    fn xdnd_send(&self, to: u32, type_: u32, data: [u32; 5]) {
        let ev = super::xdnd::message(to, type_, data);
        let _ = self.conn.send_event(false, to, EventMask::NO_EVENT, ev);
        let _ = self.conn.flush();
    }

    fn xdnd_event(&mut self, e: x11rb::protocol::xproto::ClientMessageEvent) {
        let d = e.data.as_data32();
        let a = self.dnd;
        if e.type_ == a.enter {
            self.dnd_source = d[0];
            let more = d[1] & 1 == 1;
            let mut types: Vec<u32> = d[2..5].to_vec();
            if more {
                if let Some(r) = self
                    .conn
                    .get_property(false, d[0], a.type_list, AtomEnum::ATOM, 0, 64)
                    .ok()
                    .and_then(|c| c.reply().ok())
                {
                    types.extend(r.value32().into_iter().flatten());
                }
            }
            self.dnd_files = types.contains(&a.uri_list);
        } else if e.type_ == a.position {
            if self.dnd_source == 0 {
                self.dnd_source = d[0];
            }
            let (rx, ry) = ((d[2] >> 16) as i16, (d[2] & 0xffff) as i16);
            if let Some(r) = self
                .conn
                .translate_coordinates(self.root, self.win, rx, ry)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                self.dnd_pos = self.editor.logical_point(r.dst_x as f32, r.dst_y as f32);
            }
            self.editor
                .shared()
                .drag_over
                .store(self.dnd_files, Ordering::Relaxed);
            let accept = u32::from(self.dnd_files);
            self.xdnd_send(
                d[0],
                a.status,
                [
                    self.win,
                    accept | 2,
                    0,
                    0,
                    if self.dnd_files { a.action_copy } else { 0 },
                ],
            );
        } else if e.type_ == a.leave {
            self.dnd_source = 0;
            self.editor
                .shared()
                .drag_over
                .store(false, Ordering::Relaxed);
        } else if e.type_ == a.drop {
            self.dnd_source = d[0];
            if self.dnd_files {
                let _ = self.conn.delete_property(self.win, a.data);
                let _ =
                    self.conn
                        .convert_selection(self.win, a.selection, a.uri_list, a.data, d[2]);
                let _ = self.conn.flush();
            } else {
                self.xdnd_send(d[0], a.finished, [self.win, 0, 0, 0, 0]);
                self.dnd_source = 0;
            }
            self.editor
                .shared()
                .drag_over
                .store(false, Ordering::Relaxed);
        }
    }

    /// The dropped files arrived: hand them over and finish the drop.
    fn xdnd_data(&mut self, e: SelectionNotifyEvent) {
        let a = self.dnd;
        let mut ok = false;
        if e.property != 0 {
            if let Some(r) = self
                .conn
                .get_property(true, self.win, e.property, AtomEnum::ANY, 0, PASTE_MAX / 4)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                let paths = super::xdnd::parse_uri_list(&String::from_utf8_lossy(&r.value));
                if !paths.is_empty() {
                    ok = true;
                    self.editor.shared().push_drop(crate::shared::FileDrop {
                        paths,
                        x: self.dnd_pos.0,
                        y: self.dnd_pos.1,
                    });
                    self.editor.wake();
                }
            }
        }
        if self.dnd_source != 0 {
            self.xdnd_send(
                self.dnd_source,
                a.finished,
                [
                    self.win,
                    u32::from(ok),
                    if ok { a.action_copy } else { 0 },
                    0,
                    0,
                ],
            );
        }
        self.dnd_source = 0;
    }

    /// The answer to a paste: read the text and give it to the displays.
    fn selection_notify(&mut self, e: SelectionNotifyEvent) {
        if self.takes_drops() && e.selection == self.dnd.selection && e.selection != 0 {
            self.xdnd_data(e);
            return;
        }
        let Some((sel, tried_string)) = self.pasting else {
            return;
        };
        if e.selection != sel || e.requestor != self.win {
            return;
        }
        if e.property == 0 {
            // No UTF-8 offered: ask for Latin-1 once.
            if !tried_string {
                self.pasting = Some((sel, true));
                let _ = self.conn.convert_selection(
                    self.win,
                    sel,
                    u32::from(AtomEnum::STRING),
                    self.atoms.paste,
                    self.time(),
                );
            } else {
                self.pasting = None;
            }
            return;
        }
        self.pasting = None;
        let reply = self
            .conn
            .get_property(true, self.win, e.property, AtomEnum::ANY, 0, PASTE_MAX / 4)
            .ok()
            .and_then(|c| c.reply().ok());
        let Some(r) = reply else {
            return;
        };
        if r.type_ == self.atoms.incr || r.format != 8 {
            return;
        }
        let text = if r.type_ == u32::from(AtomEnum::STRING) {
            r.value.iter().map(|&b| b as char).collect()
        } else {
            String::from_utf8_lossy(&r.value).into_owned()
        };
        if !text.is_empty() {
            self.editor.key_event(&KeyEvent::paste(&text));
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Expose(e) => {
                self.expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
            }
            Event::ConfigureNotify(e) if self.toplevel && e.window == self.win => {
                if e.width > 0 && e.height > 0 {
                    self.pending_size = Some((e.width as u32, e.height as u32));
                }
            }
            Event::MotionNotify(e) => {
                self.last_time = e.time;
                let x = e.event_x as f32 - self.cheek as f32;
                self.editor.mouse_move(x, e.event_y as f32)
            }
            Event::ButtonPress(e) => {
                self.last_time = e.time;
                let shift = e.state.contains(KeyButMask::SHIFT);
                match e.detail {
                    4 => self.editor.wheel(1.0, shift),
                    5 => self.editor.wheel(-1.0, shift),
                    6 | 7 => {}
                    b => {
                        let x = e.event_x as f32 - self.cheek as f32;
                        self.editor.mouse_down(b, x, e.event_y as f32, shift)
                    }
                }
            }
            Event::ButtonRelease(e) => {
                self.last_time = e.time;
                self.editor.mouse_up(e.detail)
            }
            Event::LeaveNotify(_) => self.editor.leave(),
            // The keyboard went elsewhere (another window, a grab, or the
            // pointer left with the focus following it): keys held here
            // will be let go there, so they are let go now.
            Event::FocusOut(e) if e.detail != NotifyDetail::INFERIOR => {
                if let Some((_, s, _)) = self.released.take() {
                    self.editor.key_up(s);
                }
                self.editor.focus_lost();
            }
            Event::KeyRelease(e) => {
                self.last_time = e.time;
                let (sym, _) = self.keys.map.lookup(e.detail, 0);
                if let Some((code, s, _)) = self.released.take() {
                    if code != e.detail {
                        self.editor.key_up(s);
                    }
                }
                self.released = Some((e.detail, sym, std::time::Instant::now()));
            }
            Event::KeyPress(e) => {
                self.last_time = e.time;
                if self.released.is_some_and(|r| r.0 == e.detail) {
                    // Auto-repeat: the key is still held.
                    self.released = None;
                }
                if let Some(k) = self.keys.press(e.detail, u16::from(e.state)) {
                    self.editor.key_event(&k);
                }
            }
            Event::MappingNotify(_) => {
                if let Some(map) = load_keymap(&self.conn) {
                    self.keys.set_map(map);
                }
            }
            Event::SelectionRequest(e) => self.selection_request(e),
            Event::SelectionClear(e) => {
                if let Some(i) = self.sel_index(e.selection) {
                    self.selections[i] = None;
                }
            }
            Event::SelectionNotify(e) => self.selection_notify(e),
            Event::VisibilityNotify(e) => {
                self.visible = e.state != x11rb::protocol::xproto::Visibility::FULLY_OBSCURED;
            }
            Event::UnmapNotify(_) => self.visible = false,
            Event::ClientMessage(e) if self.takes_drops() && self.dnd.is_xdnd(e.type_) => {
                self.xdnd_event(e);
            }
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

#[cfg(test)]
mod tests {
    //! These need an X server (`DISPLAY`); without one they pass at once.
    use super::*;
    use crate::gui::canvas::R;
    use crate::gui::editor::{choose_scale, logical_size, Widget, HEADER};
    use crate::param::{ParamInfo, Unit};
    use x11rb::protocol::xproto::{ConfigureWindowAux, CreateWindowAux};

    static P: [ParamInfo; 1] = [ParamInfo::float(
        "drive",
        "Drive",
        "Drive",
        0.0,
        100.0,
        0.0,
        Unit::None,
    )];
    static INFO: PluginInfo = PluginInfo {
        name: "TEST",
        slug: "niruaudio-window-test-no-such-plugin",
        vendor: "",
        url: "",
        version: "0",
        description: "",
        clap_id: "",
        clap_features: &[],
        vst3_cid: [0; 16],
        vst3_category: "",
        lv2_uri: "",
        lv2_class: "",
    };

    /// Whether there is an X server. A connection is kept open for the
    /// whole test run: a plain Xvfb resets when its last client leaves,
    /// which would drop the connections of a test running meanwhile.
    fn have_display() -> bool {
        static KEEP: OnceLock<Option<RustConnection>> = OnceLock::new();
        if std::env::var_os("DISPLAY").is_none() {
            eprintln!("no DISPLAY: skipped");
            return false;
        }
        KEEP.get_or_init(|| RustConnection::connect(None).ok().map(|c| c.0))
            .is_some()
    }

    static LAYOUTS: Mutex<Vec<(f32, f32)>> = Mutex::new(Vec::new());
    static PASTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn layout(spec: &mut EditorSpec, w: f32, h: f32) {
        LAYOUTS.lock().unwrap().push((w, h));
        if let Some(Widget::Display { rect, .. }) = spec.widgets.get_mut(0) {
            *rect = R::new(10.0, HEADER + 10.0, w - 20.0, h - HEADER - 20.0);
        }
    }

    fn key(ev: &KeyEvent, _: &Shared) -> bool {
        if let Some(p) = &ev.paste {
            PASTES.lock().unwrap().push(p.clone());
            return true;
        }
        false
    }

    const NAT: (f32, f32) = (700.0, 420.0);
    const MIN: (f32, f32) = (560.0, 360.0);

    fn window() -> Window {
        let spec = EditorSpec {
            width: NAT.0,
            height: NAT.1,
            min_width: MIN.0,
            min_height: MIN.1,
            layout: Some(layout),
            key: Some(key),
            widgets: vec![Widget::Display {
                rect: R::new(10.0, HEADER + 10.0, NAT.0 - 20.0, NAT.1 - HEADER - 20.0),
                id: 0,
            }],
            ..Default::default()
        };
        let shared = Arc::new(Shared::new(&P));
        let editor = Editor::new(spec, &INFO, &P, &[], shared, auto_scale());
        Window::create_toplevel_placed(
            editor,
            "niruaudio test",
            "niruaudio-test",
            None,
            &Placement::default(),
        )
        .expect("a window")
    }

    fn pump(w: &mut Window) {
        assert!(w.step(10, &Requests::default(), None));
    }

    fn pixel_at(conn: &RustConnection, win: u32, x: u32, y: u32) -> [u8; 3] {
        let r = conn
            .get_image(ImageFormat::Z_PIXMAP, win, x as i16, y as i16, 1, 1, !0)
            .expect("get_image")
            .reply()
            .expect("image");
        [r.data[2], r.data[1], r.data[0]]
    }

    /// A plain window the test editors are embedded in (a host's), at
    /// `x` below the top-level test's window, so tests running at the
    /// same time never cover each other.
    fn host_parent(conn: &RustConnection, x: i16) -> u32 {
        let root = conn.setup().roots[0].root;
        let win = conn.generate_id().expect("id");
        conn.create_window(
            0,
            win,
            root,
            x,
            1100,
            1200,
            480,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new(),
        )
        .expect("parent");
        conn.map_window(win).expect("map");
        conn.flush().expect("flush");
        win
    }

    fn embedded(parent: u32, cheeks: &str) -> Window {
        let spec = EditorSpec {
            width: NAT.0,
            height: NAT.1,
            ..Default::default()
        };
        let shared = Arc::new(Shared::new(&P));
        let mut editor = Editor::new(spec, &INFO, &P, &[], shared, 1.0);
        editor.settings.cheeks = cheeks.into();
        Window::create(parent, editor, false).expect("an embedded window")
    }

    #[test]
    fn an_embedded_editor_sits_between_its_wood_cheeks() {
        if !have_display() {
            return;
        }
        let (c2, _) = RustConnection::connect(None).expect("second connection");
        let parent = host_parent(&c2, 0);
        let mut w = embedded(parent, "walnut");
        let rq = Requests::default();
        // Until the server has shown the first frame (an Expose may come
        // after it and is answered in a later turn).
        let start = std::time::Instant::now();
        loop {
            assert!(w.step(10, &rq, None));
            let want = w.editor.pixmap().pixel(0, 0).expect("pixel");
            let cheek = super::super::cheeks::width(w.editor.scale());
            if pixel_at(&c2, w.win, cheek, 0) == [want.red(), want.green(), want.blue()]
                || start.elapsed() > Duration::from_secs(3)
            {
                break;
            }
        }
        for _ in 0..5 {
            assert!(w.step(10, &rq, None));
        }
        let (cw, ch) = w.editor.size();
        let cheek = super::super::cheeks::width(w.editor.scale());
        assert_eq!(cheek, 13);
        let geo = c2.get_geometry(w.win).unwrap().reply().unwrap();
        assert_eq!(
            (geo.width as u32, geo.height as u32),
            (cw + 2 * cheek, ch),
            "the window is the panel plus two cheeks"
        );
        // The panel is drawn unchanged, one cheek in.
        for (x, y) in [
            (0, 0),
            (cw - 1, 0),
            (cw / 2, ch / 2),
            (0, ch - 1),
            (cw - 1, ch - 1),
        ] {
            let px = pixel_at(&c2, w.win, x + cheek, y);
            let want = w.editor.pixmap().pixel(x, y).expect("pixel");
            assert_eq!(px, [want.red(), want.green(), want.blue()], "{x},{y}");
        }
        // The cheeks are wood (the cached picture), on both sides.
        let cache = w.cheek_cache.as_ref().expect("cheeks drawn");
        let y = ch / 2;
        for (data, x0) in [(&cache.left, 0), (&cache.right, cw + cheek)] {
            let i = ((y * cheek + cheek / 2) * 4) as usize;
            let px = pixel_at(&c2, w.win, x0 + cheek / 2, y);
            assert_eq!(px, [data[i + 2], data[i + 1], data[i]]);
        }
        // Turning them off (the shared setting) shrinks the window to the
        // panel and tells the host.
        w.editor.settings.cheeks = "off".into();
        assert!(w.step(10, &rq, None));
        assert_eq!(*rq.resize.lock().unwrap(), Some((cw, ch)));
        assert!(w.step(10, &rq, None));
        let geo = c2.get_geometry(w.win).unwrap().reply().unwrap();
        assert_eq!((geo.width as u32, geo.height as u32), (cw, ch));
        let px = pixel_at(&c2, w.win, 0, 0);
        let want = w.editor.pixmap().pixel(0, 0).expect("pixel");
        assert_eq!(px, [want.red(), want.green(), want.blue()]);
        w.close();
        let _ = c2.destroy_window(parent);
        let _ = c2.flush();
    }

    #[test]
    fn without_cheeks_the_window_is_the_panel() {
        if !have_display() {
            return;
        }
        let (c2, _) = RustConnection::connect(None).expect("second connection");
        let parent = host_parent(&c2, 1300);
        let mut w = embedded(parent, "off");
        assert!(w.step(10, &Requests::default(), None));
        let (cw, ch) = w.editor.size();
        let geo = c2.get_geometry(w.win).unwrap().reply().unwrap();
        assert_eq!((geo.width as u32, geo.height as u32), (cw, ch));
        w.close();
        let _ = c2.destroy_window(parent);
        let _ = c2.flush();
    }

    #[test]
    fn a_toplevel_window_fills_any_size() {
        if !have_display() {
            return;
        }
        let mut w = window();
        for _ in 0..20 {
            pump(&mut w);
            if w.visible {
                break;
            }
        }
        let (c2, _) = RustConnection::connect(None).expect("second connection");
        let pref = w.editor.settings.scale;
        let cap = w.editor.settings.scale_set.then_some(pref);
        let natural = ((NAT.0 * pref).round() as u32, (NAT.1 * pref).round() as u32);
        // A tiling window manager's big tile, a small one, then floating
        // at the natural size.
        for (dw, dh) in [(1900u32, 1040u32), (640, 420), natural] {
            c2.configure_window(w.win, &ConfigureWindowAux::new().width(dw).height(dh))
                .expect("configure");
            c2.flush().expect("flush");
            for _ in 0..200 {
                pump(&mut w);
                if w.editor.device_size() == Some((dw, dh)) {
                    break;
                }
            }
            pump(&mut w);
            pump(&mut w);
            assert_eq!(w.editor.device_size(), Some((dw, dh)));
            let pm = w.editor.pixmap();
            assert_eq!((pm.width(), pm.height()), (dw, dh));
            let s = choose_scale(NAT, MIN, (dw, dh), cap);
            assert_eq!(w.editor.scale(), s, "scale for {dw}x{dh}");
            let l = logical_size((dw, dh), s, MIN);
            assert_eq!(w.editor.logical_size(), l);
            if l != NAT {
                assert_eq!(LAYOUTS.lock().unwrap().last().copied(), Some(l));
            }
            // Corners and edges show the editor or the theme's
            // background, never black.
            for (x, y) in [
                (0, 0),
                (dw - 1, 0),
                (0, dh - 1),
                (dw - 1, dh - 1),
                (dw / 2, 0),
                (dw / 2, dh - 1),
                (0, dh / 2),
                (dw - 1, dh / 2),
            ] {
                let px = pixel_at(&c2, w.win, x, y);
                assert_ne!(px, [0, 0, 0], "black at {x},{y} of {dw}x{dh}");
                // What the window shows is the editor's frame.
                let want = w.editor.pixmap().pixel(x, y).expect("pixel");
                assert_eq!(px, [want.red(), want.green(), want.blue()], "{x},{y}");
            }
        }
        w.close();
    }

    #[test]
    fn selections_go_both_ways() {
        if !have_display() {
            return;
        }
        let mut w = window();
        pump(&mut w);
        let (c2, screen) = RustConnection::connect(None).expect("second connection");
        let root = c2.setup().roots[screen].root;
        let win2 = c2.generate_id().expect("id");
        c2.create_window(
            x11rb::COPY_FROM_PARENT as u8,
            win2,
            root,
            0,
            0,
            10,
            10,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new(),
        )
        .expect("window");
        let a = Atoms::new(&c2);
        let prop = c2
            .intern_atom(false, b"NIRUX_TEST_PROP")
            .expect("atom")
            .reply()
            .expect("atom")
            .atom;
        // This window offers the clipboard; the other client reads it.
        w.editor.shared().set_clipboard("Åsa ÄÖ ö €", false);
        pump(&mut w);
        let ask = |target: u32, w: &mut Window| -> Option<(u32, Vec<u8>)> {
            c2.convert_selection(win2, a.clipboard, target, prop, x11rb::CURRENT_TIME)
                .ok()?;
            c2.flush().ok()?;
            for _ in 0..200 {
                pump(w);
                while let Some(ev) = c2.poll_for_event().ok()? {
                    if let Event::SelectionNotify(e) = ev {
                        if e.property == 0 {
                            return None;
                        }
                        let r = c2
                            .get_property(true, win2, prop, AtomEnum::ANY, 0, 1 << 16)
                            .ok()?
                            .reply()
                            .ok()?;
                        return Some((r.type_, r.value));
                    }
                }
            }
            None
        };
        let (t, v) = ask(a.utf8, &mut w).expect("UTF8_STRING");
        assert_eq!(t, a.utf8);
        assert_eq!(String::from_utf8(v).unwrap(), "Åsa ÄÖ ö €");
        let (t, v) = ask(u32::from(AtomEnum::STRING), &mut w).expect("STRING");
        assert_eq!(t, u32::from(AtomEnum::STRING));
        assert_eq!(v, latin1("Åsa ÄÖ ö €"));
        let (t, v) = ask(a.targets, &mut w).expect("TARGETS");
        assert_eq!(t, u32::from(AtomEnum::ATOM));
        let atoms: Vec<u32> = v
            .chunks_exact(4)
            .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert!(atoms.contains(&a.utf8) && atoms.contains(&a.targets));
        // The other client owns PRIMARY; a middle click pastes it.
        c2.set_selection_owner(win2, u32::from(AtomEnum::PRIMARY), x11rb::CURRENT_TIME)
            .expect("owner");
        c2.flush().expect("flush");
        PASTES.lock().unwrap().clear();
        w.editor.shared().request_paste(true);
        let mut answered = false;
        for _ in 0..300 {
            pump(&mut w);
            while let Ok(Some(ev)) = c2.poll_for_event() {
                if let Event::SelectionRequest(e) = ev {
                    let ok = e.target == a.utf8;
                    if ok {
                        c2.change_property8(
                            PropMode::REPLACE,
                            e.requestor,
                            e.property,
                            a.utf8,
                            "Lisa Öberg".as_bytes(),
                        )
                        .expect("property");
                    }
                    let reply = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time: e.time,
                        requestor: e.requestor,
                        selection: e.selection,
                        target: e.target,
                        property: if ok { e.property } else { 0 },
                    };
                    c2.send_event(false, e.requestor, EventMask::NO_EVENT, reply)
                        .expect("notify");
                    c2.flush().expect("flush");
                    answered = true;
                }
            }
            if !PASTES.lock().unwrap().is_empty() {
                break;
            }
        }
        assert!(answered, "the paste asked the owner");
        assert_eq!(
            PASTES.lock().unwrap().clone(),
            vec!["Lisa Öberg".to_string()]
        );
        let _ = c2.destroy_window(win2);
        let _ = c2.flush();
        w.close();
    }

    #[test]
    fn files_dropped_from_a_file_manager_arrive() {
        if !have_display() {
            return;
        }
        let mut w = window();
        // Out of the way of the other tests' windows (no window manager
        // places them: they all open at 0,0 and read their pixels).
        let _ = w.conn.configure_window(
            w.win,
            &x11rb::protocol::xproto::ConfigureWindowAux::new()
                .x(1100)
                .y(600),
        );
        for _ in 0..20 {
            pump(&mut w);
        }
        let win = w.win;
        let paths = vec![
            std::path::PathBuf::from("/tmp/Mixes/01 Ash Field.wav"),
            std::path::PathBuf::from("/tmp/Mixes/Åska.flac"),
        ];
        let p2 = paths.clone();
        let t =
            std::thread::spawn(move || super::super::xdnd::send_files(win, &p2, 100, 120, 5000));
        let mut got = Vec::new();
        for _ in 0..500 {
            pump(&mut w);
            got.extend(w.editor.shared().take_drops());
            if !got.is_empty() && t.is_finished() {
                break;
            }
        }
        assert_eq!(t.join().unwrap(), Ok(true), "the source saw XdndFinished");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].paths, paths);
        // Where it was dropped, in logical pixels.
        let s = w.editor.scale();
        assert!(
            (got[0].x - 100.0 / s).abs() < 2.0 && (got[0].y - 120.0 / s).abs() < 2.0,
            "{:?}",
            got[0]
        );
        assert!(!w.editor.shared().drag_over.load(Ordering::Relaxed));
        w.close();
    }
}
