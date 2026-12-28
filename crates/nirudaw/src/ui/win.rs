//! NIRUDAW's own small X11 layer: one connection, several top-level
//! windows (the main window and detached views), each with its picture in
//! a tiny-skia pixmap that is sent to the server in dirty rectangles
//! through MIT-SHM (plain PutImage when the server has no MIT-SHM).
//! Events come out as `WinEv` in logical pixels.
use super::view::{Mods, Mouse, MouseEv};
use niruaudio::gui::keys::{KeyDecoder, KeyEvent, Keymap};
use niruaudio::gui::xdnd;
use std::path::PathBuf;
use std::time::Instant;
use tiny_skia::Pixmap;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xinput::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask,
    ImageFormat, KeyButMask, PropMode, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// A monitor (RandR 1.5): its name and geometry in root pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// The key of a screen setup: the monitors' names and geometries.
pub fn setup_key(mons: &[Monitor]) -> String {
    let mut v: Vec<String> = mons
        .iter()
        .map(|m| format!("{}:{}x{}+{}+{}", m.name, m.w, m.h, m.x, m.y))
        .collect();
    v.sort();
    v.join(",")
}

/// What happened, per window (`win` is the X window id).
#[derive(Clone, Debug, PartialEq)]
pub enum WinEv {
    Key(u32, KeyEvent),
    Mouse(u32, Mouse),
    /// A new size (device pixels).
    Resize(u32, u32, u32),
    Close(u32),
    /// Part of the window must be sent again (device pixels).
    Expose(u32),
    /// Files dropped at a logical point.
    Drop(u32, Vec<PathBuf>, f32, f32),
    /// The monitors changed.
    Screens,
    /// The keyboard left the window.
    FocusOut(u32),
}

/// One top-level window.
pub struct Win {
    pub id: u32,
    gc: u32,
    shm: Option<Shm>,
    /// The picture as shown.
    pub pm: Pixmap,
    /// The picture after the last full draw (overlays are restored from it).
    pub base: Pixmap,
    pub scale: f32,
    /// Rectangles (device pixels) to send at the next flush.
    dirty: Vec<(i32, i32, i32, i32)>,
    last_click: Option<(Instant, u8, f32, f32)>,
    pub mapped: bool,
    dnd_source: u32,
    dnd_files: bool,
    dnd_pos: (f32, f32),
}

impl Win {
    /// Logical size.
    pub fn size(&self) -> (f32, f32) {
        (
            self.pm.width() as f32 / self.scale,
            self.pm.height() as f32 / self.scale,
        )
    }

    /// Mark the whole window to be sent.
    pub fn dirty_all(&mut self) {
        self.dirty
            .push((0, 0, self.pm.width() as i32, self.pm.height() as i32));
    }

    /// Mark a logical rectangle to be sent.
    pub fn dirty_rect(&mut self, r: niruaudio::gui::canvas::R) {
        let s = self.scale;
        let x0 = (r.x * s).floor() as i32 - 1;
        let y0 = (r.y * s).floor() as i32 - 1;
        let x1 = (r.right() * s).ceil() as i32 + 1;
        let y1 = (r.bottom() * s).ceil() as i32 + 1;
        self.dirty.push((x0, y0, x1 - x0, y1 - y0));
    }

    /// Keep the current picture as the base for overlays.
    pub fn keep_base(&mut self) {
        if self.base.width() != self.pm.width() || self.base.height() != self.pm.height() {
            self.base = self.pm.clone();
        } else {
            self.base.data_mut().copy_from_slice(self.pm.data());
        }
    }

    /// Put a logical rectangle of the base back into the picture.
    pub fn restore(&mut self, r: niruaudio::gui::canvas::R) {
        let s = self.scale;
        let x0 = ((r.x * s).floor() as i32 - 1).max(0);
        let y0 = ((r.y * s).floor() as i32 - 1).max(0);
        let x1 = ((r.right() * s).ceil() as i32 + 1).min(self.pm.width() as i32);
        let y1 = ((r.bottom() * s).ceil() as i32 + 1).min(self.pm.height() as i32);
        if x1 <= x0 || y1 <= y0 || self.base.width() != self.pm.width() {
            return;
        }
        let w = self.pm.width() as usize * 4;
        let src = self.base.data();
        let dst = self.pm.data_mut();
        for y in y0 as usize..y1 as usize {
            let a = y * w + x0 as usize * 4;
            let b = y * w + x1 as usize * 4;
            dst[a..b].copy_from_slice(&src[a..b]);
        }
        self.dirty.push((x0, y0, x1 - x0, y1 - y0));
    }
}

struct Shm {
    seg: u32,
    addr: *mut u8,
    w: usize,
    h: usize,
}

impl Shm {
    fn new(conn: &RustConnection, w: usize, h: usize) -> Option<Shm> {
        let size = (w * h * 4).max(4);
        // SAFETY: plain System V shared memory calls; the segment is
        // marked for removal at once and detached in `free`.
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
        // SAFETY: `addr` came from shmat and is detached once.
        unsafe {
            libc::shmdt(self.addr as *const libc::c_void);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Atoms {
    protocols: u32,
    delete: u32,
    utf8: u32,
    net_name: u32,
    net_icon: u32,
    net_pid: u32,
    net_active: u32,
}

/// The display: the connection and every window.
pub struct Display {
    pub conn: RustConnection,
    pub root: u32,
    depth: u8,
    atoms: Atoms,
    dnd: xdnd::Atoms,
    keys: KeyDecoder,
    shm_ok: bool,
    max_bytes: usize,
    pub wins: Vec<Win>,
    sent: bool,
    randr: Option<u8>,
    icon: Vec<u32>,
    // 1.11.0 nav: smooth scrolling (XInput 2.1, ui/smooth.rs).
    /// XInput 2.1 is there (and not switched off with NIRUDAW_NO_XI2).
    xi2: bool,
    scroller: super::smooth::Scroller,
    /// When smooth deltas came last: the server's wheel clicks for the
    /// same motion are dropped for a moment after.
    smooth_at: Option<Instant>,
    /// Where the last XInput motion was (window, x, y): a motion of the
    /// scroll valuators alone is no pointer move.
    xi_pos: Option<(u32, f32, f32)>,
}

/// 1.11.0 nav: the server's own wheel clicks this soon after a smooth
/// delta are the same scrolling (emulated), so they are dropped.
const SMOOTH_HOLD_MS: u128 = 150;

fn atom(conn: &RustConnection, name: &str) -> u32 {
    conn.intern_atom(false, name.as_bytes())
        .ok()
        .and_then(|c| c.reply().ok())
        .map_or(0, |r| r.atom)
}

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

const DOUBLE_MS: u128 = 400;

impl Display {
    pub fn open() -> Result<Display, String> {
        let (conn, screen) = RustConnection::connect(None).map_err(|e| format!("X11: {e}"))?;
        let scr = conn.setup().roots.get(screen).ok_or("no X11 screen")?;
        let root = scr.root;
        let depth = scr.root_depth;
        let keymap = load_keymap(&conn).ok_or("no keyboard mapping")?;
        let atoms = Atoms {
            protocols: atom(&conn, "WM_PROTOCOLS"),
            delete: atom(&conn, "WM_DELETE_WINDOW"),
            utf8: atom(&conn, "UTF8_STRING"),
            net_name: atom(&conn, "_NET_WM_NAME"),
            net_icon: atom(&conn, "_NET_WM_ICON"),
            net_pid: atom(&conn, "_NET_WM_PID"),
            net_active: atom(&conn, "_NET_ACTIVE_WINDOW"),
        };
        let dnd = xdnd::Atoms::new(&conn);
        let shm_ok = (depth == 24 || depth == 32)
            && std::env::var_os("NIRUX_AUDIO_NO_SHM").is_none()
            && conn
                .shm_query_version()
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some();
        let max_bytes = conn.maximum_request_bytes().saturating_sub(64).max(16384);
        let randr = conn
            .extension_information(x11rb::protocol::randr::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .map(|i| i.first_event);
        if randr.is_some() {
            use x11rb::protocol::randr::NotifyMask;
            let _ = conn.randr_select_input(
                root,
                NotifyMask::SCREEN_CHANGE | NotifyMask::OUTPUT_CHANGE | NotifyMask::CRTC_CHANGE,
            );
        }
        // Root size changes and monitor property changes also mean a new setup.
        let _ = conn.change_window_attributes(
            root,
            &x11rb::protocol::xproto::ChangeWindowAttributesAux::new()
                .event_mask(EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE),
        );
        // 1.11.0 nav: XInput 2.1 for smooth scrolling (touchpads).
        let xi2 = std::env::var_os("NIRUDAW_NO_XI2").is_none()
            && conn
                .extension_information(x11rb::protocol::xinput::X11_EXTENSION_NAME)
                .ok()
                .flatten()
                .is_some()
            && conn
                .xinput_xi_query_version(2, 1)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some_and(|v| (v.major_version, v.minor_version) >= (2, 1));
        let _ = conn.flush();
        Ok(Display {
            conn,
            root,
            depth,
            atoms,
            dnd,
            keys: KeyDecoder::new(keymap),
            shm_ok,
            max_bytes,
            wins: Vec::new(),
            sent: false,
            randr,
            icon: super::widgets::icon_argb(48),
            xi2,
            scroller: super::smooth::Scroller::new(),
            smooth_at: None,
            xi_pos: None,
        })
    }

    /// 1.11.0 nav: device `dev`'s scroll axes, asked once.
    fn learn_device(&mut self, dev: u16) {
        use x11rb::protocol::xinput::{DeviceClassData, ScrollType};
        if self.scroller.knows(dev) {
            return;
        }
        let mut axes = Vec::new();
        if let Some(r) = self
            .conn
            .xinput_xi_query_device(dev)
            .ok()
            .and_then(|c| c.reply().ok())
        {
            for info in r.infos.iter().filter(|i| i.deviceid == dev) {
                for class in &info.classes {
                    if let DeviceClassData::Scroll(sc) = &class.data {
                        axes.push(super::smooth::Axis {
                            number: sc.number,
                            vertical: sc.scroll_type == ScrollType::VERTICAL,
                            increment: super::smooth::fp3232(
                                sc.increment.integral,
                                sc.increment.frac,
                            ),
                        });
                    }
                }
            }
        }
        self.scroller.set_axes(dev, axes);
    }

    /// 1.11.0 nav: an XInput motion: the pointer's move (as the core
    /// motion it replaces) and the smooth scroll it carries.
    fn xi_motion(&mut self, e: x11rb::protocol::xinput::MotionEvent, out: &mut Vec<WinEv>) {
        let Some(w) = self.win(e.event) else { return };
        let s = w.scale;
        let fp = |v: i32| v as f32 / 65536.0;
        let (x, y) = (fp(e.event_x) / s, fp(e.event_y) / s);
        let m = e.mods.effective;
        let mods = Mods {
            shift: m & 1 != 0,
            ctrl: m & 4 != 0,
            alt: m & 8 != 0,
        };
        let numbers = super::smooth::mask_numbers(&e.valuator_mask);
        let values: Vec<(u16, f64)> = numbers
            .iter()
            .zip(e.axisvalues.iter())
            .map(|(n, v)| (*n, super::smooth::fp3232(v.integral, v.frac)))
            .collect();
        self.learn_device(e.sourceid);
        let scrolled = self.scroller.has_scroll_valuator(e.sourceid, &numbers);
        if scrolled {
            self.smooth_at = Some(Instant::now());
        }
        if let Some((dx, dy)) = self.scroller.motion(e.sourceid, &values) {
            // Shift turns the wheel's up and down into left and right, as
            // with whole clicks.
            let (dx, dy) = if mods.shift && dx == 0.0 {
                (-dy, 0.0)
            } else {
                (dx, dy)
            };
            out.push(WinEv::Mouse(
                e.event,
                Mouse {
                    ev: MouseEv::Smooth { dx, dy },
                    x,
                    y,
                    mods,
                },
            ));
        }
        let moved = self.xi_pos != Some((e.event, x, y));
        self.xi_pos = Some((e.event, x, y));
        if moved || !scrolled {
            let held = e.button_mask.first().is_some_and(|b| b & 0b1110 != 0);
            out.push(WinEv::Mouse(
                e.event,
                Mouse {
                    ev: if held { MouseEv::Drag } else { MouseEv::Move },
                    x,
                    y,
                    mods,
                },
            ));
        }
    }

    pub fn fd(&self) -> i32 {
        use std::os::fd::AsRawFd;
        self.conn.stream().as_raw_fd()
    }

    /// The monitors (RandR 1.5), or the whole root as one.
    pub fn monitors(&self) -> Vec<Monitor> {
        let mut v = Vec::new();
        if self.randr.is_some() {
            if let Some(r) = self
                .conn
                .randr_get_monitors(self.root, true)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                for m in r.monitors {
                    let name = self
                        .conn
                        .get_atom_name(m.name)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .map(|n| String::from_utf8_lossy(&n.name).to_string())
                        .unwrap_or_else(|| format!("m{}", m.name));
                    v.push(Monitor {
                        name,
                        x: m.x as i32,
                        y: m.y as i32,
                        w: m.width as u32,
                        h: m.height as u32,
                    });
                }
            }
        }
        if v.is_empty() {
            if let Some(g) = self
                .conn
                .get_geometry(self.root)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                v.push(Monitor {
                    name: "screen".into(),
                    x: 0,
                    y: 0,
                    w: g.width as u32,
                    h: g.height as u32,
                });
            }
        }
        v
    }

    pub fn win(&self, id: u32) -> Option<&Win> {
        self.wins.iter().find(|w| w.id == id)
    }

    pub fn win_mut(&mut self, id: u32) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }

    /// A new top-level window of `w` x `h` device pixels at (x, y).
    pub fn create(
        &mut self,
        title: &str,
        pos: Option<(i32, i32)>,
        w: u32,
        h: u32,
        scale: f32,
        bg: u32,
    ) -> Result<u32, String> {
        let c = &self.conn;
        let id = c.generate_id().map_err(|e| e.to_string())?;
        let mask = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS
            | EventMask::ENTER_WINDOW
            | EventMask::LEAVE_WINDOW
            | EventMask::FOCUS_CHANGE
            | EventMask::STRUCTURE_NOTIFY;
        let (x, y) = pos.unwrap_or((0, 0));
        c.create_window(
            x11rb::COPY_FROM_PARENT as u8,
            id,
            self.root,
            x as i16,
            y as i16,
            w.max(1) as u16,
            h.max(1) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().event_mask(mask).background_pixel(bg),
        )
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| format!("create window: {e}"))?;
        // 1.11.0 nav: the pointer's XInput motions (they carry a
        // touchpad's smooth scrolling and stand in for core motions).
        if self.xi2 {
            use x11rb::protocol::xinput::{EventMask as XiMask, XIEventMask};
            let _ = c.xinput_xi_select_events(
                id,
                &[XiMask {
                    deviceid: 1,
                    mask: vec![XIEventMask::MOTION],
                }],
            );
        }
        let gc = c.generate_id().map_err(|e| e.to_string())?;
        c.create_gc(gc, id, &CreateGCAux::new())
            .map_err(|e| e.to_string())?;
        let a = self.atoms;
        let _ = c.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        );
        if a.net_name != 0 && a.utf8 != 0 {
            let _ = c.change_property8(PropMode::REPLACE, id, a.net_name, a.utf8, title.as_bytes());
        }
        let _ = c.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"nirudaw\0nirudaw\0",
        );
        if a.protocols != 0 && a.delete != 0 {
            let _ = c.change_property32(
                PropMode::REPLACE,
                id,
                a.protocols,
                AtomEnum::ATOM,
                &[a.delete],
            );
        }
        if a.net_pid != 0 {
            let _ = c.change_property32(
                PropMode::REPLACE,
                id,
                a.net_pid,
                AtomEnum::CARDINAL,
                &[std::process::id()],
            );
        }
        if a.net_icon != 0 && !self.icon.is_empty() {
            let _ = c.change_property32(
                PropMode::REPLACE,
                id,
                a.net_icon,
                AtomEnum::CARDINAL,
                &self.icon,
            );
        }
        if self.dnd.aware != 0 {
            let _ = c.change_property32(
                PropMode::REPLACE,
                id,
                self.dnd.aware,
                AtomEnum::ATOM,
                &[xdnd::VERSION],
            );
        }
        // WM_NORMAL_HINTS: a position when one is asked for, the size, a
        // small minimum.
        let mut hints = [0u32; 18];
        hints[0] = 8 | 16 | if pos.is_some() { 1 } else { 0 };
        hints[1] = x as u32;
        hints[2] = y as u32;
        hints[3] = w;
        hints[4] = h;
        hints[5] = (640.0 * scale.min(1.0)) as u32;
        hints[6] = (400.0 * scale.min(1.0)) as u32;
        let _ = c.change_property32(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_NORMAL_HINTS,
            AtomEnum::WM_SIZE_HINTS,
            &hints,
        );
        let _ = c.map_window(id);
        let _ = c.flush();
        let pm = Pixmap::new(w.max(1), h.max(1)).ok_or("no memory for the window")?;
        self.wins.push(Win {
            id,
            gc,
            shm: None,
            base: pm.clone(),
            pm,
            scale,
            dirty: Vec::new(),
            last_click: None,
            mapped: true,
            dnd_source: 0,
            dnd_files: false,
            dnd_pos: (0.0, 0.0),
        });
        Ok(id)
    }

    /// Close a window.
    pub fn destroy(&mut self, id: u32) {
        if let Some(i) = self.wins.iter().position(|w| w.id == id) {
            let w = self.wins.remove(i);
            self.sync();
            if let Some(m) = w.shm {
                m.free(&self.conn);
            }
            let _ = self.conn.free_gc(w.gc);
            let _ = self.conn.destroy_window(w.id);
            let _ = self.conn.flush();
        }
    }

    pub fn set_title(&self, id: u32, title: &str) {
        let a = self.atoms;
        let _ = self.conn.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        );
        if a.net_name != 0 && a.utf8 != 0 {
            let _ = self.conn.change_property8(
                PropMode::REPLACE,
                id,
                a.net_name,
                a.utf8,
                title.as_bytes(),
            );
        }
    }

    /// Raise and activate a window.
    pub fn raise(&self, id: u32) {
        let _ = self.conn.configure_window(
            id,
            &ConfigureWindowAux::new().stack_mode(x11rb::protocol::xproto::StackMode::ABOVE),
        );
        if self.atoms.net_active != 0 {
            let ev = x11rb::protocol::xproto::ClientMessageEvent::new(
                32,
                id,
                self.atoms.net_active,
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

    /// A window's place on the root (x, y, w, h), device pixels.
    pub fn geometry(&self, id: u32) -> Option<(i32, i32, u32, u32)> {
        let g = self.conn.get_geometry(id).ok()?.reply().ok()?;
        let t = self
            .conn
            .translate_coordinates(id, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some((
            t.dst_x as i32,
            t.dst_y as i32,
            g.width as u32,
            g.height as u32,
        ))
    }

    /// Wait until the server took what was sent.
    fn sync(&mut self) {
        if std::mem::take(&mut self.sent) {
            if let Ok(c) = self.conn.get_input_focus() {
                let _ = c.reply();
            }
        }
    }

    /// Send every window's dirty rectangles.
    pub fn flush(&mut self) {
        let mut any = false;
        for i in 0..self.wins.len() {
            let rects = std::mem::take(&mut self.wins[i].dirty);
            if rects.is_empty() {
                continue;
            }
            // Merge into one bounding box when they overlap much.
            for (x, y, w, h) in merge(rects) {
                self.upload(i, x, y, w, h);
                any = true;
            }
        }
        if any {
            let _ = self.conn.flush();
            self.sync();
        }
    }

    fn upload(&mut self, i: usize, x: i32, y: i32, w: i32, h: i32) {
        let (pw, ph) = (
            self.wins[i].pm.width() as i32,
            self.wins[i].pm.height() as i32,
        );
        let x0 = x.clamp(0, pw);
        let y0 = y.clamp(0, ph);
        let x1 = (x + w).clamp(0, pw);
        let y1 = (y + h).clamp(0, ph);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.sent = true;
        if self.shm_ok {
            let ok = self.wins[i]
                .shm
                .as_ref()
                .is_some_and(|m| m.w == pw as usize && m.h == ph as usize);
            if !ok {
                if let Some(old) = self.wins[i].shm.take() {
                    self.sync();
                    old.free(&self.conn);
                }
                self.wins[i].shm = Shm::new(&self.conn, pw as usize, ph as usize);
            }
            let w = &self.wins[i];
            if let Some(m) = &w.shm {
                let src = w.pm.data();
                // SAFETY: the segment is m.w * m.h * 4 bytes, mapped while `m` lives.
                let dst = unsafe { std::slice::from_raw_parts_mut(m.addr, m.w * m.h * 4) };
                for yy in y0..y1 {
                    let row = yy as usize * pw as usize;
                    let a = (row + x0 as usize) * 4;
                    let b = (row + x1 as usize) * 4;
                    for (d, s) in dst[a..b].chunks_exact_mut(4).zip(src[a..b].chunks_exact(4)) {
                        d[0] = s[2];
                        d[1] = s[1];
                        d[2] = s[0];
                        d[3] = 255;
                    }
                }
                let _ = self.conn.shm_put_image(
                    w.id,
                    w.gc,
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
        let w = &self.wins[i];
        let rw = (x1 - x0) as usize;
        let rows_per = (self.max_bytes / (rw * 4)).max(1);
        let src = w.pm.data();
        let mut yy = y0;
        while yy < y1 {
            let rows = ((y1 - yy) as usize).min(rows_per);
            let mut buf = Vec::with_capacity(rw * rows * 4);
            for r in 0..rows {
                let row = (yy as usize + r) * pw as usize;
                for px in 0..rw {
                    let k = (row + x0 as usize + px) * 4;
                    buf.extend_from_slice(&[src[k + 2], src[k + 1], src[k], 255]);
                }
            }
            let _ = self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                w.id,
                w.gc,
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

    /// Every event that is waiting.
    pub fn events(&mut self) -> Result<Vec<WinEv>, String> {
        let mut out = Vec::new();
        loop {
            let ev = match self.conn.poll_for_event() {
                Ok(Some(ev)) => ev,
                Ok(None) => break,
                Err(e) => return Err(e.to_string()),
            };
            self.event(ev, &mut out);
        }
        // Coalesce: only the last resize per window, one Screens.
        let mut seen = std::collections::HashSet::new();
        let mut keep = vec![true; out.len()];
        for i in (0..out.len()).rev() {
            let k = match &out[i] {
                WinEv::Resize(w, _, _) => Some(*w as u64),
                WinEv::Screens => Some(u64::MAX),
                WinEv::Expose(w) => Some((1u64 << 40) | *w as u64),
                _ => None,
            };
            if let Some(k) = k {
                if !seen.insert(k) {
                    keep[i] = false;
                }
            }
        }
        let mut it = keep.iter();
        out.retain(|_| *it.next().unwrap_or(&true));
        Ok(out)
    }

    fn mods(state: KeyButMask) -> Mods {
        Mods {
            shift: state.contains(KeyButMask::SHIFT),
            ctrl: state.contains(KeyButMask::CONTROL),
            alt: state.contains(KeyButMask::MOD1),
        }
    }

    fn event(&mut self, ev: Event, out: &mut Vec<WinEv>) {
        if let Some(base) = self.randr {
            let t = ev.response_type() & 0x7f;
            if t == base || t == base + 1 {
                out.push(WinEv::Screens);
                return;
            }
        }
        match ev {
            Event::Expose(e) => out.push(WinEv::Expose(e.window)),
            Event::ConfigureNotify(e) => {
                if e.window == self.root {
                    out.push(WinEv::Screens);
                } else if self.win(e.window).is_some() && e.width > 0 && e.height > 0 {
                    out.push(WinEv::Resize(e.window, e.width as u32, e.height as u32));
                }
            }
            Event::PropertyNotify(e) if e.window == self.root => {
                // RandR 1.5 monitors set with xrandr --setmonitor change
                // no screen: their list lives in a root property.
                let name = self
                    .conn
                    .get_atom_name(e.atom)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .map(|n| n.name)
                    .unwrap_or_default();
                if name.starts_with(b"_NET_WORKAREA") || name.starts_with(b"RANDR") {
                    out.push(WinEv::Screens);
                }
            }
            Event::MotionNotify(e) => {
                let Some(w) = self.win(e.event) else { return };
                let s = w.scale;
                let held = e.state.contains(KeyButMask::BUTTON1)
                    || e.state.contains(KeyButMask::BUTTON2)
                    || e.state.contains(KeyButMask::BUTTON3);
                out.push(WinEv::Mouse(
                    e.event,
                    Mouse {
                        ev: if held { MouseEv::Drag } else { MouseEv::Move },
                        x: e.event_x as f32 / s,
                        y: e.event_y as f32 / s,
                        mods: Self::mods(e.state),
                    },
                ));
            }
            Event::ButtonPress(e) => {
                // 1.11.0 nav: the server's wheel clicks for a smooth
                // scroll already sent are dropped.
                if matches!(e.detail, 4..=7)
                    && self
                        .smooth_at
                        .is_some_and(|t| t.elapsed().as_millis() < SMOOTH_HOLD_MS)
                {
                    return;
                }
                let Some(w) = self.win_mut(e.event) else {
                    return;
                };
                let s = w.scale;
                let (x, y) = (e.event_x as f32 / s, e.event_y as f32 / s);
                let mods = Self::mods(e.state);
                let ev = match e.detail {
                    4 | 5 => {
                        let d = if e.detail == 4 { 1.0 } else { -1.0 };
                        if mods.shift {
                            MouseEv::Wheel { dx: -d, dy: 0.0 }
                        } else {
                            MouseEv::Wheel { dx: 0.0, dy: d }
                        }
                    }
                    6 => MouseEv::Wheel { dx: -1.0, dy: 0.0 },
                    7 => MouseEv::Wheel { dx: 1.0, dy: 0.0 },
                    b => {
                        let now = Instant::now();
                        let double = w.last_click.is_some_and(|(t, lb, lx, ly)| {
                            lb == b
                                && now.duration_since(t).as_millis() < DOUBLE_MS
                                && (lx - x).abs() < 5.0
                                && (ly - y).abs() < 5.0
                        });
                        w.last_click = if double { None } else { Some((now, b, x, y)) };
                        MouseEv::Down { button: b, double }
                    }
                };
                out.push(WinEv::Mouse(e.event, Mouse { ev, x, y, mods }));
            }
            Event::ButtonRelease(e) => {
                if matches!(e.detail, 4..=7) {
                    return;
                }
                let Some(w) = self.win(e.event) else { return };
                let s = w.scale;
                out.push(WinEv::Mouse(
                    e.event,
                    Mouse {
                        ev: MouseEv::Up { button: e.detail },
                        x: e.event_x as f32 / s,
                        y: e.event_y as f32 / s,
                        mods: Self::mods(e.state),
                    },
                ));
            }
            // 1.11.0 nav: in or out of a window, smooth scrolling starts
            // again from the next values.
            Event::EnterNotify(_) => {
                self.scroller.reset();
                self.xi_pos = None;
            }
            Event::XinputMotion(e) => self.xi_motion(e, out),
            Event::LeaveNotify(e) => {
                self.scroller.reset();
                self.xi_pos = None;
                if e.mode != x11rb::protocol::xproto::NotifyMode::NORMAL {
                    return;
                }
                let Some(w) = self.win(e.event) else { return };
                let s = w.scale;
                out.push(WinEv::Mouse(
                    e.event,
                    Mouse {
                        ev: MouseEv::Leave,
                        x: e.event_x as f32 / s,
                        y: e.event_y as f32 / s,
                        mods: Mods::default(),
                    },
                ));
            }
            Event::KeyPress(e) => {
                if let Some(k) = self.keys.press(e.detail, u16::from(e.state)) {
                    out.push(WinEv::Key(e.event, k));
                }
            }
            Event::FocusOut(e) => out.push(WinEv::FocusOut(e.event)),
            Event::MappingNotify(_) => {
                if let Some(map) = load_keymap(&self.conn) {
                    self.keys.set_map(map);
                }
            }
            Event::MapNotify(e) => {
                if let Some(w) = self.win_mut(e.window) {
                    w.mapped = true;
                    out.push(WinEv::Expose(e.window));
                }
            }
            Event::UnmapNotify(e) => {
                if let Some(w) = self.win_mut(e.window) {
                    w.mapped = false;
                }
            }
            Event::ClientMessage(e) if self.dnd.is_xdnd(e.type_) => self.xdnd_event(e),
            Event::ClientMessage(e) => {
                if self.atoms.delete != 0 && e.data.as_data32()[0] == self.atoms.delete {
                    out.push(WinEv::Close(e.window));
                }
            }
            Event::SelectionNotify(e) if e.selection == self.dnd.selection && e.selection != 0 => {
                self.xdnd_data(e, out);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------- drag and drop

    fn xdnd_send(&self, to: u32, type_: u32, data: [u32; 5]) {
        let ev = xdnd::message(to, type_, data);
        let _ = self.conn.send_event(false, to, EventMask::NO_EVENT, ev);
        let _ = self.conn.flush();
    }

    fn xdnd_event(&mut self, e: x11rb::protocol::xproto::ClientMessageEvent) {
        let d = e.data.as_data32();
        let a = self.dnd;
        let win = e.window;
        if e.type_ == a.enter {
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
            if let Some(w) = self.win_mut(win) {
                w.dnd_source = d[0];
                w.dnd_files = types.contains(&a.uri_list);
            }
        } else if e.type_ == a.position {
            let (rx, ry) = ((d[2] >> 16) as i16, (d[2] & 0xffff) as i16);
            let tr = self
                .conn
                .translate_coordinates(self.root, win, rx, ry)
                .ok()
                .and_then(|c| c.reply().ok());
            let Some(w) = self.win_mut(win) else { return };
            w.dnd_source = d[0];
            if let Some(r) = tr {
                w.dnd_pos = (r.dst_x as f32 / w.scale, r.dst_y as f32 / w.scale);
            }
            let files = w.dnd_files;
            self.xdnd_send(
                d[0],
                a.status,
                [
                    win,
                    u32::from(files) | 2,
                    0,
                    0,
                    if files { a.action_copy } else { 0 },
                ],
            );
        } else if e.type_ == a.leave {
            if let Some(w) = self.win_mut(win) {
                w.dnd_source = 0;
            }
        } else if e.type_ == a.drop {
            let files = self.win(win).is_some_and(|w| w.dnd_files);
            if let Some(w) = self.win_mut(win) {
                w.dnd_source = d[0];
            }
            if files {
                let _ = self.conn.delete_property(win, a.data);
                let _ = self
                    .conn
                    .convert_selection(win, a.selection, a.uri_list, a.data, d[2]);
                let _ = self.conn.flush();
            } else {
                self.xdnd_send(d[0], a.finished, [win, 0, 0, 0, 0]);
            }
        }
    }

    fn xdnd_data(
        &mut self,
        e: x11rb::protocol::xproto::SelectionNotifyEvent,
        out: &mut Vec<WinEv>,
    ) {
        let a = self.dnd;
        let win = e.requestor;
        let mut ok = false;
        if e.property != 0 {
            if let Some(r) = self
                .conn
                .get_property(true, win, e.property, AtomEnum::ANY, 0, 1 << 18)
                .ok()
                .and_then(|c| c.reply().ok())
            {
                let paths = xdnd::parse_uri_list(&String::from_utf8_lossy(&r.value));
                if !paths.is_empty() {
                    ok = true;
                    let pos = self.win(win).map(|w| w.dnd_pos).unwrap_or_default();
                    out.push(WinEv::Drop(win, paths, pos.0, pos.1));
                }
            }
        }
        let src = self.win(win).map_or(0, |w| w.dnd_source);
        if src != 0 {
            self.xdnd_send(
                src,
                a.finished,
                [win, u32::from(ok), if ok { a.action_copy } else { 0 }, 0, 0],
            );
        }
        if let Some(w) = self.win_mut(win) {
            w.dnd_source = 0;
        }
    }

    /// A window got a new size: a new pixmap (drawn by the caller).
    pub fn resize(&mut self, id: u32, w: u32, h: u32) -> bool {
        let Some(win) = self.win_mut(id) else {
            return false;
        };
        if win.pm.width() == w && win.pm.height() == h {
            return false;
        }
        if let Some(pm) = Pixmap::new(w.max(1), h.max(1)) {
            win.pm = pm;
            win.base = win.pm.clone();
        }
        true
    }
}

/// Dirty rectangles as a few: all of them in one box when they are close
/// enough, else as they are.
/// Fewer, larger rectangles to send: the same rectangle twice once,
/// rectangles that overlap or nearly touch as one (when their union is
/// not much larger), and everything as one box only when that costs
/// little more or the list stays long. (A single bounding box for every
/// change sent the whole Mix view for eight meters and the clock.)
fn merge(mut v: Vec<(i32, i32, i32, i32)>) -> Vec<(i32, i32, i32, i32)> {
    if v.len() <= 1 {
        return v;
    }
    v.sort();
    v.dedup();
    let area = |r: &(i32, i32, i32, i32)| r.2 as i64 * r.3 as i64;
    let union = |a: &(i32, i32, i32, i32), b: &(i32, i32, i32, i32)| {
        let x0 = a.0.min(b.0);
        let y0 = a.1.min(b.1);
        let x1 = (a.0 + a.2).max(b.0 + b.2);
        let y1 = (a.1 + a.3).max(b.1 + b.3);
        (x0, y0, x1 - x0, y1 - y0)
    };
    // Pairwise, while a pair's union costs at most a little more.
    loop {
        let mut joined = false;
        'outer: for i in 0..v.len() {
            for j in i + 1..v.len() {
                let u = union(&v[i], &v[j]);
                if area(&u) * 4 <= (area(&v[i]) + area(&v[j])) * 5 {
                    v[i] = u;
                    v.swap_remove(j);
                    joined = true;
                    break 'outer;
                }
            }
        }
        if !joined {
            break;
        }
    }
    let total: i64 = v.iter().map(area).sum();
    let all = v[1..].iter().fold(v[0], |a, b| union(&a, b));
    if area(&all) <= total * 2 || v.len() > 64 {
        return vec![all];
    }
    v
}

impl Drop for Display {
    fn drop(&mut self) {
        let ids: Vec<u32> = self.wins.iter().map(|w| w.id).collect();
        for id in ids {
            self.destroy(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_keys_do_not_depend_on_order() {
        let a = Monitor {
            name: "eDP-1".into(),
            x: 0,
            y: 0,
            w: 1366,
            h: 768,
        };
        let b = Monitor {
            name: "HDMI-1".into(),
            x: 1366,
            y: 0,
            w: 1920,
            h: 1080,
        };
        assert_eq!(setup_key(&[a.clone(), b.clone()]), setup_key(&[b, a]));
    }

    #[test]
    fn close_rectangles_merge() {
        let m = merge(vec![(0, 0, 10, 10), (5, 5, 10, 10)]);
        assert_eq!(m, vec![(0, 0, 15, 15)]);
        let far = merge(vec![(0, 0, 4, 4), (1000, 1000, 4, 4)]);
        assert_eq!(far.len(), 2);
        // Meters across a wide Mix view, each drawn and restored (twice
        // the same rectangle), and the clock: sent apart, not as one box.
        let mut v = Vec::new();
        for i in 0..14 {
            v.push((10 + i * 130, 390, 20, 610));
            v.push((10 + i * 130, 390, 20, 610));
        }
        v.push((700, 10, 160, 30));
        let m = merge(v);
        assert_eq!(m.len(), 15);
    }
}
