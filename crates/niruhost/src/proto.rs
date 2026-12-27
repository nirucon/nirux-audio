//! The control channel: small framed messages on a Unix socket pair.
//!
//! A frame is a little-endian `u32` body length followed by the body; the
//! body starts with a one-byte tag. Strings and byte strings are a `u32`
//! length and the bytes. Every request from the app gets exactly one reply.
use crate::Format;
use std::io::{Read, Write};

/// The largest frame accepted (state blobs can be large, but not this).
pub const MAX_FRAME: usize = 256 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    // app -> helper
    Load {
        format: Format,
        path: String,
        id: String,
        rate: f64,
        max_block: u32,
    },
    GetState,
    SetState(Vec<u8>),
    ShowEditor,
    HideEditor,
    Bypass(bool),
    /// Rendering offline (true) or in real time (1.9.0): CLAP `render`,
    /// VST3 `kOffline`.
    Offline(bool),
    Ping,
    Shutdown,
    // helper -> app
    Loaded {
        name: String,
        latency: u32,
        tail: u32,
        has_gui: bool,
    },
    Done,
    State(Vec<u8>),
    Error(String),
}

const T_LOAD: u8 = 1;
const T_GET_STATE: u8 = 2;
const T_SET_STATE: u8 = 3;
const T_SHOW: u8 = 4;
const T_HIDE: u8 = 5;
const T_BYPASS: u8 = 6;
const T_PING: u8 = 7;
const T_SHUTDOWN: u8 = 8;
const T_OFFLINE: u8 = 9;
const T_LOADED: u8 = 64;
const T_DONE: u8 = 65;
const T_STATE: u8 = 66;
const T_ERROR: u8 = 67;

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err("truncated message".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f64(&mut self) -> Result<f64, String> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }
    fn bytes(&mut self) -> Result<Vec<u8>, String> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
    fn string(&mut self) -> Result<String, String> {
        String::from_utf8(self.bytes()?).map_err(|_| "a string is not UTF-8".to_string())
    }
}

impl Msg {
    /// The frame body (without the length prefix).
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            Msg::Load {
                format,
                path,
                id,
                rate,
                max_block,
            } => {
                o.push(T_LOAD);
                o.push(match format {
                    Format::Clap => 0,
                    Format::Vst3 => 1,
                });
                put_bytes(&mut o, path.as_bytes());
                put_bytes(&mut o, id.as_bytes());
                o.extend_from_slice(&rate.to_le_bytes());
                o.extend_from_slice(&max_block.to_le_bytes());
            }
            Msg::GetState => o.push(T_GET_STATE),
            Msg::SetState(b) => {
                o.push(T_SET_STATE);
                put_bytes(&mut o, b);
            }
            Msg::ShowEditor => o.push(T_SHOW),
            Msg::HideEditor => o.push(T_HIDE),
            Msg::Bypass(on) => {
                o.push(T_BYPASS);
                o.push(*on as u8);
            }
            Msg::Offline(on) => {
                o.push(T_OFFLINE);
                o.push(*on as u8);
            }
            Msg::Ping => o.push(T_PING),
            Msg::Shutdown => o.push(T_SHUTDOWN),
            Msg::Loaded {
                name,
                latency,
                tail,
                has_gui,
            } => {
                o.push(T_LOADED);
                put_bytes(&mut o, name.as_bytes());
                o.extend_from_slice(&latency.to_le_bytes());
                o.extend_from_slice(&tail.to_le_bytes());
                o.push(*has_gui as u8);
            }
            Msg::Done => o.push(T_DONE),
            Msg::State(b) => {
                o.push(T_STATE);
                put_bytes(&mut o, b);
            }
            Msg::Error(e) => {
                o.push(T_ERROR);
                put_bytes(&mut o, e.as_bytes());
            }
        }
        o
    }

    pub fn decode(body: &[u8]) -> Result<Msg, String> {
        let mut r = Reader(body);
        let m = match r.u8()? {
            T_LOAD => {
                let format = match r.u8()? {
                    0 => Format::Clap,
                    1 => Format::Vst3,
                    f => return Err(format!("unknown format {f}")),
                };
                Msg::Load {
                    format,
                    path: r.string()?,
                    id: r.string()?,
                    rate: r.f64()?,
                    max_block: r.u32()?,
                }
            }
            T_GET_STATE => Msg::GetState,
            T_SET_STATE => Msg::SetState(r.bytes()?),
            T_SHOW => Msg::ShowEditor,
            T_HIDE => Msg::HideEditor,
            T_BYPASS => Msg::Bypass(r.u8()? != 0),
            T_OFFLINE => Msg::Offline(r.u8()? != 0),
            T_PING => Msg::Ping,
            T_SHUTDOWN => Msg::Shutdown,
            T_LOADED => Msg::Loaded {
                name: r.string()?,
                latency: r.u32()?,
                tail: r.u32()?,
                has_gui: r.u8()? != 0,
            },
            T_DONE => Msg::Done,
            T_STATE => Msg::State(r.bytes()?),
            T_ERROR => Msg::Error(r.string()?),
            t => return Err(format!("unknown message tag {t}")),
        };
        if !r.0.is_empty() {
            return Err("trailing bytes in a message".into());
        }
        Ok(m)
    }
}

pub fn write_msg(w: &mut impl Write, m: &Msg) -> std::io::Result<()> {
    let body = m.encode();
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    w.write_all(&frame)?;
    w.flush()
}

pub fn read_msg(r: &mut impl Read) -> std::io::Result<Msg> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n == 0 || n > MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("bad frame length {n}"),
        ));
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body)?;
    Msg::decode(&body).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Msg> {
        vec![
            Msg::Load {
                format: Format::Vst3,
                path: "/x/É.vst3".into(),
                id: "ABCDEF".into(),
                rate: 44100.0,
                max_block: 4096,
            },
            Msg::Load {
                format: Format::Clap,
                path: String::new(),
                id: String::new(),
                rate: 96000.5,
                max_block: 1,
            },
            Msg::GetState,
            Msg::SetState(vec![0, 1, 2, 255]),
            Msg::SetState(Vec::new()),
            Msg::ShowEditor,
            Msg::HideEditor,
            Msg::Bypass(true),
            Msg::Bypass(false),
            Msg::Offline(true),
            Msg::Offline(false),
            Msg::Ping,
            Msg::Shutdown,
            Msg::Loaded {
                name: "NIRUEQ".into(),
                latency: 356,
                tail: 9,
                has_gui: true,
            },
            Msg::Done,
            Msg::State((0..=255).collect()),
            Msg::Error("it broke".into()),
        ]
    }

    #[test]
    fn every_message_round_trips_through_a_stream() {
        let mut buf = Vec::new();
        for m in all() {
            write_msg(&mut buf, &m).unwrap();
        }
        let mut cur = std::io::Cursor::new(buf);
        for m in all() {
            assert_eq!(read_msg(&mut cur).unwrap(), m);
        }
        assert!(read_msg(&mut cur).is_err(), "end of stream");
    }

    #[test]
    fn bad_frames_are_refused() {
        assert!(Msg::decode(&[]).is_err());
        assert!(Msg::decode(&[200]).is_err());
        assert!(Msg::decode(&[T_SET_STATE, 9, 0, 0, 0, 1]).is_err(), "short");
        assert!(Msg::decode(&[T_PING, 0]).is_err(), "trailing");
        let mut big = Vec::new();
        big.extend_from_slice(&(MAX_FRAME as u32 + 1).to_le_bytes());
        assert!(read_msg(&mut std::io::Cursor::new(big)).is_err());
        let zero = 0u32.to_le_bytes().to_vec();
        assert!(read_msg(&mut std::io::Cursor::new(zero)).is_err());
    }
}
