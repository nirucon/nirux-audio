//! Drag and drop of files from a file manager into a top-level window:
//! the XDND protocol (version 5, freedesktop.org) as a drop target, with
//! `text/uri-list` as the one type taken.
//!
//! The source sends XdndEnter (its types), XdndPosition while the pointer
//! moves (answered with XdndStatus: accepted or not, the copy action),
//! XdndLeave or XdndDrop. On a drop the window converts the
//! XdndSelection to `text/uri-list`, parses the URIs (`parse_uri_list`)
//! and hands the files to the plugin (`Shared::push_drop`), then tells
//! the source XdndFinished.
//!
//! `send_files` is a small drag source on its own connection, for tests
//! (the kit's and the apps' smoke tests drop files without a file
//! manager).
use std::path::PathBuf;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    SelectionNotifyEvent, WindowClass, SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// The protocol version spoken.
pub const VERSION: u32 = 5;

/// The atoms of the protocol.
#[derive(Clone, Copy, Debug, Default)]
pub struct Atoms {
    pub aware: u32,
    pub enter: u32,
    pub position: u32,
    pub status: u32,
    pub leave: u32,
    pub drop: u32,
    pub finished: u32,
    pub selection: u32,
    pub action_copy: u32,
    pub type_list: u32,
    pub uri_list: u32,
    /// Where the dropped data is delivered on the target.
    pub data: u32,
}

impl Atoms {
    pub fn new(conn: &RustConnection) -> Atoms {
        let names = [
            "XdndAware",
            "XdndEnter",
            "XdndPosition",
            "XdndStatus",
            "XdndLeave",
            "XdndDrop",
            "XdndFinished",
            "XdndSelection",
            "XdndActionCopy",
            "XdndTypeList",
            "text/uri-list",
            "NIRUX_XDND_DATA",
        ];
        let cookies: Vec<_> = names
            .iter()
            .map(|n| conn.intern_atom(false, n.as_bytes()).ok())
            .collect();
        let mut v = [0u32; 12];
        for (slot, c) in v.iter_mut().zip(cookies) {
            *slot = c.and_then(|c| c.reply().ok()).map_or(0, |r| r.atom);
        }
        Atoms {
            aware: v[0],
            enter: v[1],
            position: v[2],
            status: v[3],
            leave: v[4],
            drop: v[5],
            finished: v[6],
            selection: v[7],
            action_copy: v[8],
            type_list: v[9],
            uri_list: v[10],
            data: v[11],
        }
    }

    pub fn is_xdnd(&self, t: u32) -> bool {
        t != 0 && [self.enter, self.position, self.leave, self.drop].contains(&t)
    }
}

/// `%XX` escapes decoded (as UTF-8; invalid bytes are replaced).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The local files of a `text/uri-list` (RFC 2483): one URI per line
/// (CRLF or LF), `#` comments; `file:///path`, `file://localhost/path`
/// and `file://<this host>/path` are taken, other hosts and schemes are
/// not. A bare absolute path (some sources send them) is taken too.
pub fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    let host = std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|h| h.trim().to_string())
        .unwrap_or_default();
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim_matches(|c| c == '\r' || c == '\0').trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(rest) = l.strip_prefix("file://") {
            let (h, path) = match rest.find('/') {
                Some(k) => (&rest[..k], &rest[k..]),
                None => continue,
            };
            if !(h.is_empty() || h == "localhost" || (!host.is_empty() && h == host)) {
                continue;
            }
            out.push(PathBuf::from(percent_decode(path)));
        } else if l.starts_with('/') {
            out.push(PathBuf::from(l));
        }
    }
    out
}

/// The text of a `text/uri-list` for paths (spaces and other bytes
/// outside the unreserved set escaped).
pub fn uri_list(paths: &[PathBuf]) -> String {
    let mut s = String::new();
    for p in paths {
        s.push_str("file://");
        for b in p.to_string_lossy().as_bytes() {
            let c = *b;
            if c.is_ascii_alphanumeric() || b"/-_.~".contains(&c) {
                s.push(c as char);
            } else {
                s.push_str(&format!("%{c:02X}"));
            }
        }
        s.push_str("\r\n");
    }
    s
}

/// A client message of the protocol.
pub fn message(window: u32, type_: u32, data: [u32; 5]) -> ClientMessageEvent {
    ClientMessageEvent::new(32, window, type_, data)
}

/// Drop `paths` on `target` (a top-level window of this display) at
/// `(x, y)` in the target's pixels, as a file manager would: a source
/// window on a new connection, Enter, Position, Drop, the selection
/// answered with the URI list, until XdndFinished or `timeout_ms`.
/// Returns whether the target accepted and finished.
pub fn send_files(
    target: u32,
    paths: &[PathBuf],
    x: i16,
    y: i16,
    timeout_ms: u64,
) -> Result<bool, String> {
    let (c, screen) = RustConnection::connect(None).map_err(|e| e.to_string())?;
    let root = c.setup().roots[screen].root;
    let a = Atoms::new(&c);
    let src = c.generate_id().map_err(|e| e.to_string())?;
    c.create_window(
        x11rb::COPY_FROM_PARENT as u8,
        src,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .map_err(|e| e.to_string())?;
    c.set_selection_owner(src, a.selection, x11rb::CURRENT_TIME)
        .map_err(|e| e.to_string())?;
    let (rx, ry) = c
        .translate_coordinates(target, root, x, y)
        .map_err(|e| e.to_string())?
        .reply()
        .map(|r| (r.dst_x, r.dst_y))
        .map_err(|e| e.to_string())?;
    let send = |t: u32, data: [u32; 5]| {
        let _ = c.send_event(false, target, EventMask::NO_EVENT, message(target, t, data));
        let _ = c.flush();
    };
    send(a.enter, [src, VERSION << 24, a.uri_list, 0, 0]);
    send(
        a.position,
        [
            src,
            0,
            ((rx as u16 as u32) << 16) | ry as u16 as u32,
            x11rb::CURRENT_TIME,
            a.action_copy,
        ],
    );
    let text = uri_list(paths);
    let t0 = std::time::Instant::now();
    let mut accepted = false;
    let mut dropped = false;
    while t0.elapsed().as_millis() < timeout_ms as u128 {
        while let Some(ev) = c.poll_for_event().map_err(|e| e.to_string())? {
            match ev {
                Event::ClientMessage(e) if e.type_ == a.status => {
                    accepted = e.data.as_data32()[1] & 1 == 1;
                    if !dropped {
                        dropped = true;
                        send(a.drop, [src, 0, x11rb::CURRENT_TIME, 0, 0]);
                    }
                }
                Event::ClientMessage(e) if e.type_ == a.finished => {
                    let _ = c.destroy_window(src);
                    let _ = c.flush();
                    return Ok(accepted && e.data.as_data32()[1] & 1 == 1);
                }
                Event::SelectionRequest(e) => {
                    let ok = e.target == a.uri_list;
                    if ok {
                        let _ = c.change_property8(
                            PropMode::REPLACE,
                            e.requestor,
                            e.property,
                            a.uri_list,
                            text.as_bytes(),
                        );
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
                    let _ = c.send_event(false, e.requestor, EventMask::NO_EVENT, reply);
                    let _ = c.flush();
                }
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = c.destroy_window(src);
    let _ = c.flush();
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_lists_become_paths() {
        let t = "# from a file manager\r\nfile:///home/n/Music/01%20Ash%20Field.wav\r\nfile://localhost/tmp/x.flac\r\nfile://otherhost/remote.wav\r\nhttp://example.com/a.wav\r\n/abs/plain.wav\r\nfile:///home/n/%C3%85ska.wav\r\n\r\n";
        let p = parse_uri_list(t);
        assert_eq!(
            p,
            vec![
                PathBuf::from("/home/n/Music/01 Ash Field.wav"),
                PathBuf::from("/tmp/x.flac"),
                PathBuf::from("/abs/plain.wav"),
                PathBuf::from("/home/n/Åska.wav"),
            ]
        );
        // LF only, a trailing NUL, a bad escape kept as it is.
        let p = parse_uri_list("file:///a/b%2.wav\nfile:///c%25d\0");
        assert_eq!(p, vec![PathBuf::from("/a/b%2.wav"), PathBuf::from("/c%d")]);
        assert!(parse_uri_list("").is_empty());
        // And back.
        let paths = vec![
            PathBuf::from("/home/n/Mixes/Grave Earth (final).wav"),
            PathBuf::from("/tmp/Åsa/ö.flac"),
        ];
        assert_eq!(parse_uri_list(&uri_list(&paths)), paths);
    }
}
