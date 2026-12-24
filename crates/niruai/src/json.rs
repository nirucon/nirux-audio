//! A small JSON reader and string escaper: enough for the AI requests and
//! answers, tolerant where model output tends to be sloppy.
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(o) => o.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn at(&self, i: usize) -> Option<&Value> {
        match self {
            Value::Arr(a) => a.get(i),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    /// A number, also from a string such as "60 Hz" or "-2 dB".
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            Value::Str(s) => {
                let t = s.trim().to_ascii_lowercase();
                let (t, k) = match t.find("khz").or_else(|| t.find('k')) {
                    Some(p) => (t[..p].trim().to_string(), 1000.0),
                    None => (t, 1.0),
                };
                let num: String = t
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'))
                    .collect();
                num.parse::<f64>().ok().map(|v| v * k)
            }
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Value]> {
        match self {
            Value::Arr(a) => Some(a),
            _ => None,
        }
    }
}

/// Escape a string for JSON, with the quotes.
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

type Res<T> = Result<T, String>;

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn err<T>(&self, what: &str) -> Res<T> {
        Err(format!("{what} at {}", self.i))
    }
    fn value(&mut self) -> Res<Value> {
        self.ws();
        self.depth += 1;
        if self.depth > 64 {
            return self.err("too deep");
        }
        let v = match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(Value::Str),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            Some(c) if c == b'-' || c == b'+' || c.is_ascii_digit() => self.number(),
            Some(_) => self.err("unexpected character"),
            None => self.err("unexpected end"),
        };
        self.depth -= 1;
        v
    }
    fn word(&mut self, w: &str, v: Value) -> Res<Value> {
        if self.s[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            self.err("bad word")
        }
    }
    fn number(&mut self) -> Res<Value> {
        let start = self.i;
        while self.i < self.s.len()
            && matches!(
                self.s[self.i],
                b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
            )
        {
            self.i += 1;
        }
        let t = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
        match t.trim_start_matches('+').parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(Value::Num(v)),
            _ => self.err("bad number"),
        }
    }
    fn hex4(&mut self) -> Res<u32> {
        let h = self.s.get(self.i..self.i + 4).ok_or("short escape")?;
        let t = std::str::from_utf8(h).map_err(|_| "bad escape")?;
        let v = u32::from_str_radix(t, 16).map_err(|_| "bad escape")?;
        self.i += 4;
        Ok(v)
    }
    fn string(&mut self) -> Res<String> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return self.err("unterminated string");
            };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(e) = self.peek() else {
                        return self.err("unterminated escape");
                    };
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' | b'f' => {}
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xd800..0xdc00).contains(&cp)
                                && self.s.get(self.i..self.i + 2) == Some(b"\\u")
                            {
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000
                                    + ((cp - 0xd800) << 10)
                                    + (lo.wrapping_sub(0xdc00) & 0x3ff);
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{fffd}');
                            let mut b = [0; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
                        }
                        other => out.push(other),
                    }
                }
                c => out.push(c),
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
    fn array(&mut self) -> Res<Value> {
        self.i += 1;
        let mut a = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                Some(b']') => {
                    self.i += 1;
                    return Ok(Value::Arr(a));
                }
                Some(b',') => {
                    self.i += 1;
                    continue;
                }
                None => return self.err("unterminated array"),
                _ => a.push(self.value()?),
            }
        }
    }
    fn object(&mut self) -> Res<Value> {
        self.i += 1;
        let mut o = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Value::Obj(o));
                }
                Some(b',') => {
                    self.i += 1;
                    continue;
                }
                Some(b'"') => {
                    let k = self.string()?;
                    self.ws();
                    if self.peek() != Some(b':') {
                        return self.err("expected ':'");
                    }
                    self.i += 1;
                    let v = self.value()?;
                    o.push((k, v));
                }
                None => return self.err("unterminated object"),
                _ => return self.err("expected a key"),
            }
        }
    }
}

/// Parse one JSON value at the start of `text` (leading space allowed,
/// trailing text ignored). Returns the value and the bytes used.
pub fn parse_prefix(text: &str) -> Res<(Value, usize)> {
    let mut p = P {
        s: text.as_bytes(),
        i: 0,
        depth: 0,
    };
    let v = p.value()?;
    Ok((v, p.i))
}

pub fn parse(text: &str) -> Res<Value> {
    parse_prefix(text).map(|(v, _)| v)
}

/// Parse an array leniently: the elements that are complete, and whether
/// the array itself was complete (a cut-off answer keeps what it had).
pub fn parse_array_lenient(text: &str) -> (Vec<Value>, bool) {
    let mut p = P {
        s: text.as_bytes(),
        i: 0,
        depth: 0,
    };
    p.ws();
    if p.peek() != Some(b'[') {
        return (Vec::new(), false);
    }
    p.i += 1;
    let mut out = Vec::new();
    loop {
        p.ws();
        match p.peek() {
            Some(b']') => return (out, true),
            Some(b',') => p.i += 1,
            None => return (out, false),
            _ => match p.value() {
                Ok(v) => out.push(v),
                Err(_) => return (out, false),
            },
        }
    }
}

impl Value {
    /// The value as compact JSON text.
    pub fn to_json(&self) -> String {
        let mut o = String::new();
        self.write_json(&mut o);
        o
    }

    fn write_json(&self, o: &mut String) {
        match self {
            Value::Null => o.push_str("null"),
            Value::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
            Value::Num(n) if n.is_finite() => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    let _ = write!(o, "{}", *n as i64);
                } else {
                    let _ = write!(o, "{n}");
                }
            }
            Value::Num(_) => o.push_str("null"),
            Value::Str(s) => o.push_str(&quote(s)),
            Value::Arr(a) => {
                o.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    v.write_json(o);
                }
                o.push(']');
            }
            Value::Obj(m) => {
                o.push('{');
                for (i, (k, v)) in m.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    o.push_str(&quote(k));
                    o.push(':');
                    v.write_json(o);
                }
                o.push('}');
            }
        }
    }

    /// A boolean field.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
}
