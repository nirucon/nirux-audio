//! The helper's own top-level X11 window that a plugin's editor is
//! embedded into.
use std::os::fd::AsRawFd;
use x11rb::connection::Connection;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub enum WinEvent {
    /// The window manager's close button.
    Close,
    /// The window got a new size (from the user or the window manager).
    Resized(u32, u32),
}

pub struct EditorWindow {
    conn: RustConnection,
    pub win: u32,
    wm_delete: u32,
    pub w: u32,
    pub h: u32,
    resizable: bool,
}

impl EditorWindow {
    pub fn open(title: &str, w: u32, h: u32, resizable: bool) -> Result<Self, String> {
        let (conn, screen) =
            x11rb::connect(None).map_err(|e| format!("no X display for the editor: {e}"))?;
        let root = conn.setup().roots[screen].root;
        let black = conn.setup().roots[screen].black_pixel;
        let win = conn.generate_id().map_err(|e| e.to_string())?;
        let (w, h) = (w.clamp(16, 16384), h.clamp(16, 16384));
        conn.create_window(
            0,
            win,
            root,
            0,
            0,
            w as u16,
            h as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .background_pixel(black)
                .event_mask(EventMask::STRUCTURE_NOTIFY),
        )
        .map_err(|e| e.to_string())?;
        let atom = |name: &str| -> Result<u32, String> {
            conn.intern_atom(false, name.as_bytes())
                .map_err(|e| e.to_string())?
                .reply()
                .map(|r| r.atom)
                .map_err(|e| e.to_string())
        };
        let wm_protocols = atom("WM_PROTOCOLS")?;
        let wm_delete = atom("WM_DELETE_WINDOW")?;
        let net_name = atom("_NET_WM_NAME")?;
        let utf8 = atom("UTF8_STRING")?;
        let _ = conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        );
        let _ = conn.change_property8(PropMode::REPLACE, win, net_name, utf8, title.as_bytes());
        let _ = conn.change_property8(
            PropMode::REPLACE,
            win,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"nirumasterlab-host\0NIRUMASTERLAB\0",
        );
        let _ = conn.change_property32(
            PropMode::REPLACE,
            win,
            wm_protocols,
            AtomEnum::ATOM,
            &[wm_delete],
        );
        let me = EditorWindow {
            conn,
            win,
            wm_delete,
            w,
            h,
            resizable,
        };
        me.size_hints();
        me.conn.flush().map_err(|e| e.to_string())?;
        Ok(me)
    }

    fn size_hints(&self) {
        let mut hints = WmSizeHints::new();
        if !self.resizable {
            hints.min_size = Some((self.w as i32, self.h as i32));
            hints.max_size = Some((self.w as i32, self.h as i32));
        }
        let _ = hints.set_normal_hints(&self.conn, self.win);
    }

    pub fn map(&self) {
        let _ = self.conn.map_window(self.win);
        let _ = self.conn.flush();
    }

    /// The connection's socket, to poll in the main loop.
    pub fn fd(&self) -> i32 {
        self.conn.stream().as_raw_fd()
    }

    /// Resize to the plugin's requested size.
    pub fn resize(&mut self, w: u32, h: u32) {
        let (w, h) = (w.clamp(16, 16384), h.clamp(16, 16384));
        self.w = w;
        self.h = h;
        self.size_hints();
        let _ = self
            .conn
            .configure_window(self.win, &ConfigureWindowAux::new().width(w).height(h));
        let _ = self.conn.flush();
    }

    /// The window's events since the last call.
    pub fn events(&mut self) -> Vec<WinEvent> {
        let mut out = Vec::new();
        while let Ok(Some(ev)) = self.conn.poll_for_event() {
            match ev {
                Event::ClientMessage(m) if m.data.as_data32()[0] == self.wm_delete => {
                    out.push(WinEvent::Close)
                }
                Event::ConfigureNotify(c) if c.window == self.win => {
                    let (w, h) = (c.width as u32, c.height as u32);
                    if (w, h) != (self.w, self.h) {
                        self.w = w;
                        self.h = h;
                        out.push(WinEvent::Resized(w, h));
                    }
                }
                Event::DestroyNotify(d) if d.window == self.win => out.push(WinEvent::Close),
                _ => {}
            }
        }
        out
    }

    /// The window's direct children (the embedded editor), for tests.
    pub fn children(&self) -> Vec<u32> {
        self.conn
            .query_tree(self.win)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|t| t.children)
            .unwrap_or_default()
    }
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.win);
        let _ = self.conn.flush();
    }
}
