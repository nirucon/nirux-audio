//! Keyboard input for the editor window: X11 keysyms to Unicode text, the
//! level of a key from the core keyboard mapping (Shift, Caps Lock, AltGr,
//! the XKB group), dead keys and Compose (Multi_key) sequences.
//!
//! The window turns every key press into a [`KeyEvent`] with
//! [`KeyDecoder::press`]; the editor and the plugin displays read the
//! text and the editing key from it, so no plugin needs to know keysyms.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// An editing or moving key (no text of its own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    Insert,
    Enter,
    Escape,
    /// Tab; Shift+Tab (ISO_Left_Tab) is Tab with `shift` set.
    Tab,
}

/// A key press as the editor and the plugin displays see it.
///
/// `text` is what the key types (after Shift, Caps Lock, AltGr, a dead
/// key or a Compose sequence): one character, or two when a dead key did
/// not combine ("´x"). It is also set when Ctrl or Alt are held (Ctrl+A
/// has `text: Some("a")`, `ctrl: true`), so check `ctrl`/`alt` for
/// shortcuts before inserting text. `key` is set for the editing keys.
/// A paste from the X clipboard or the primary selection arrives as an
/// event with `paste: Some(text)` and nothing else set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyEvent {
    /// The X11 keysym (0 for a paste).
    pub sym: u32,
    pub text: Option<String>,
    pub key: Option<Key>,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Text pasted from CLIPBOARD or PRIMARY (`Shared::request_paste`).
    pub paste: Option<String>,
    /// The key's keysym without modifiers (the same physical key with or
    /// without Shift: "1" for Shift+1 on any layout); 0 when unknown.
    pub base: u32,
}

impl KeyEvent {
    /// A key press without text (`key` and modifiers).
    pub fn key(key: Key) -> KeyEvent {
        KeyEvent {
            key: Some(key),
            ..Default::default()
        }
    }

    /// A key press that types `text`.
    pub fn text(text: &str) -> KeyEvent {
        KeyEvent {
            text: Some(text.to_string()),
            ..Default::default()
        }
    }

    /// A paste.
    pub fn paste(text: &str) -> KeyEvent {
        KeyEvent {
            paste: Some(text.to_string()),
            ..Default::default()
        }
    }

    /// The single character typed (None for function keys and for text of
    /// more than one character).
    pub fn ch(&self) -> Option<char> {
        let t = self.text.as_deref()?;
        let mut it = t.chars();
        let c = it.next()?;
        it.next().is_none().then_some(c)
    }

    /// Ctrl together with the letter `c` (case-insensitive).
    pub fn ctrl_letter(&self, c: char) -> bool {
        self.ctrl && self.ch().is_some_and(|x| x.eq_ignore_ascii_case(&c))
    }
}

pub const MULTI_KEY: u32 = 0xff20;
const NO_SYMBOL: u32 = 0;

/// The Unicode character of a keysym, None for function keys and unknown
/// keysyms.
pub fn keysym_to_char(sym: u32) -> Option<char> {
    match sym {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(sym),
        0x0100_0100..=0x0110_ffff => char::from_u32(sym - 0x0100_0000),
        // Keypad.
        0xff80 => Some(' '),
        0xffaa => Some('*'),
        0xffab => Some('+'),
        0xffac => Some(','),
        0xffad => Some('-'),
        0xffae => Some('.'),
        0xffaf => Some('/'),
        0xffb0..=0xffb9 => char::from_u32('0' as u32 + sym - 0xffb0),
        0xffbd => Some('='),
        0x1a1..=0x13be | 0x20ac => {
            let s = sym as u16;
            LEGACY
                .binary_search_by_key(&s, |e| e.0)
                .ok()
                .and_then(|i| char::from_u32(LEGACY[i].1 as u32))
        }
        _ => None,
    }
}

/// The editing key of a keysym.
pub fn keysym_to_key(sym: u32) -> Option<Key> {
    Some(match sym {
        0xff51 | 0xff96 => Key::Left,
        0xff52 | 0xff97 => Key::Up,
        0xff53 | 0xff98 => Key::Right,
        0xff54 | 0xff99 => Key::Down,
        0xff55 | 0xff9a => Key::PageUp,
        0xff56 | 0xff9b => Key::PageDown,
        0xff50 | 0xff95 => Key::Home,
        0xff57 | 0xff9c => Key::End,
        0xff08 => Key::Backspace,
        0xffff | 0xff9f => Key::Delete,
        0xff63 | 0xff9e => Key::Insert,
        0xff0d | 0xff8d => Key::Enter,
        0xff1b => Key::Escape,
        0xff09 | 0xfe20 | 0xff89 => Key::Tab,
        _ => return None,
    })
}

/// Modifier keys (Shift, Ctrl, Caps Lock, AltGr ...): they type nothing.
fn is_modifier(sym: u32) -> bool {
    matches!(sym, 0xffe1..=0xffee | 0xff7e | 0xff7f | 0xfe01..=0xfe0f)
}

fn is_dead(sym: u32) -> bool {
    (0xfe50..=0xfe6f).contains(&sym)
}

fn is_keypad(sym: u32) -> bool {
    (0xff80..=0xffbd).contains(&sym)
}

// ------------------------------------------------------------ levels

/// The modifier bits of a core key event.
pub const SHIFT: u16 = 1;
pub const LOCK: u16 = 2;
pub const CONTROL: u16 = 4;
pub const MOD1: u16 = 8;
pub const MOD2: u16 = 16;
pub const MOD5: u16 = 128;

/// The core keyboard mapping: keysyms per keycode in the XKB core order
/// (G1L1, G1L2, G2L1, G2L2, G1L3, G1L4, G2L3, G2L4) and the modifier bits
/// that select AltGr (ISO_Level3_Shift), Mode_switch and Num Lock.
#[derive(Clone, Debug, Default)]
pub struct Keymap {
    pub min_code: u8,
    pub per_code: usize,
    pub syms: Vec<u32>,
    pub level3: u16,
    pub mode_switch: u16,
    pub num_lock: u16,
}

impl Keymap {
    /// From the core mapping (`GetKeyboardMapping`) and the modifier
    /// mapping (`GetModifierMapping`: 8 rows of `per_mod` keycodes).
    pub fn new(
        min_code: u8,
        per_code: usize,
        syms: Vec<u32>,
        modmap: &[u8],
        per_mod: usize,
    ) -> Self {
        let mut k = Keymap {
            min_code,
            per_code: per_code.max(1),
            syms,
            level3: 0,
            mode_switch: 0,
            num_lock: 0,
        };
        for m in 0..8usize {
            for &code in modmap.iter().skip(m * per_mod).take(per_mod) {
                if code == 0 {
                    continue;
                }
                for l in 0..k.per_code {
                    match k.sym(code, l) {
                        0xfe03 => k.level3 |= 1 << m,
                        0xff7e => k.mode_switch |= 1 << m,
                        0xff7f => k.num_lock |= 1 << m,
                        _ => {}
                    }
                }
            }
        }
        if k.level3 == 0 {
            k.level3 = MOD5;
        }
        if k.num_lock == 0 {
            k.num_lock = MOD2;
        }
        k
    }

    fn sym(&self, code: u8, i: usize) -> u32 {
        if code < self.min_code || i >= self.per_code {
            return NO_SYMBOL;
        }
        let at = (code - self.min_code) as usize * self.per_code + i;
        self.syms.get(at).copied().unwrap_or(NO_SYMBOL)
    }

    /// The keysym and the text of key `code` with modifier `state` (the
    /// XKB group in bits 13 and 14).
    pub fn lookup(&self, code: u8, state: u16) -> (u32, Option<char>) {
        let mut group = ((state >> 13) & 3) as usize;
        if state & self.mode_switch != 0 {
            group = group.max(1);
        }
        let level3 = state & self.level3 != 0;
        let shift = state & SHIFT != 0;
        let lock = state & LOCK != 0;
        // Columns of a group's levels 1 and 2 (and 3 and 4).
        let cols = |g: usize| -> (usize, usize) {
            match (g, level3) {
                (0, false) => (0, 1),
                (0, true) => (4, 5),
                (_, false) => (2, 3),
                (_, true) => (6, 7),
            }
        };
        let (mut a, mut b) = cols(group.min(1));
        // A group without keysyms falls back to the first.
        if self.sym(code, a) == NO_SYMBOL && self.sym(code, b) == NO_SYMBOL {
            let (a1, b1) = cols(0);
            a = a1;
            b = b1;
        }
        let (mut s1, s2) = (self.sym(code, a), self.sym(code, b));
        if s1 == NO_SYMBOL && level3 {
            // No level 3 on this key: the plain levels.
            return self.lookup(code, state & !self.level3);
        }
        if s1 == NO_SYMBOL {
            s1 = s2;
        }
        // Num Lock turns the keypad digits on (Shift turns them off again).
        if is_keypad(s2) && state & self.num_lock != 0 {
            let sym = if shift { s1 } else { s2 };
            return (sym, keysym_to_char(sym));
        }
        let c1 = keysym_to_char(s1);
        let letter = c1.is_some_and(|c| c.is_alphabetic() && c.to_uppercase().next() != Some(c));
        if s2 == NO_SYMBOL || (letter && s2 == s1) {
            // One keysym: Shift and Caps Lock give its capital.
            let up = (shift ^ lock) && letter;
            let ch = if up {
                c1.map(|c| c.to_uppercase().next().unwrap_or(c))
            } else {
                c1
            };
            return (s1, ch);
        }
        let mut use2 = shift;
        if lock && letter {
            // Caps Lock: letters as with Shift; Shift with Caps Lock gives
            // small letters again.
            use2 = !shift;
        }
        let sym = if use2 { s2 } else { s1 };
        (sym, keysym_to_char(sym))
    }
}

// ------------------------------------------------------------ dead keys

fn dead_entry(dead: u32) -> Option<&'static (u32, char, &'static str)> {
    DEAD.iter().find(|e| e.0 == dead)
}

/// The spacing accent of a dead key ('´' for dead_acute).
pub fn dead_spacing(dead: u32) -> Option<char> {
    dead_entry(dead).map(|e| e.1)
}

/// A dead key followed by `c`: the combined letter, the spacing accent
/// for a space, else the accent and `c`.
pub fn dead_combine(dead: u32, c: char) -> String {
    let Some(&(_, spacing, pairs)) = dead_entry(dead) else {
        return c.to_string();
    };
    if c == ' ' {
        return spacing.to_string();
    }
    let mut it = pairs.chars();
    while let (Some(base), Some(out)) = (it.next(), it.next()) {
        if base == c {
            return out.to_string();
        }
    }
    format!("{spacing}{c}")
}

// ------------------------------------------------------------ compose

/// Compose (Multi_key) sequences: keysyms after Multi_key to the text.
#[derive(Clone, Debug, Default)]
pub struct ComposeTable {
    seqs: HashMap<Vec<u32>, String>,
    prefixes: HashSet<Vec<u32>>,
}

/// What a Compose sequence typed so far is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposeStep {
    Done(String),
    More,
    Fail,
}

/// The keysym of a name in a Compose file: ASCII and Latin-1 names, the
/// dead keys, Multi_key and `Uxxxx`.
pub fn keysym_from_name(name: &str) -> Option<u32> {
    if let Ok(i) = NAMES.binary_search_by(|e| e.0.cmp(name)) {
        return Some(NAMES[i].1 as u32);
    }
    let hex = name.strip_prefix('U')?;
    if hex.len() < 4 || hex.len() > 6 {
        return None;
    }
    let u = u32::from_str_radix(hex, 16).ok()?;
    match u {
        0x20..=0x7e | 0xa0..=0xff => Some(u),
        0x100..=0x10ffff => Some(0x0100_0000 + u),
        _ => None,
    }
}

/// A keysym as the Compose table stores it: the character's own keysym
/// for keys that type text (legacy keysyms become `0x0100_0000 + U`), so
/// `<U00E5>` and `<aring>` match the same key.
fn norm(sym: u32) -> u32 {
    if is_dead(sym) || sym == MULTI_KEY {
        return sym;
    }
    match keysym_to_char(sym) {
        Some(c) if (c as u32) < 0x100 => c as u32,
        Some(c) => 0x0100_0000 + c as u32,
        None => sym,
    }
}

/// The text of a Compose result: `"..."` with `\"`, `\\`, `\n`, and octal
/// and hex escapes (bytes of UTF-8 text, as in the UTF-8 locales).
fn parse_quoted(s: &str) -> Option<String> {
    let s = s.trim_start().strip_prefix('"')?;
    let mut out: Vec<u8> = Vec::new();
    let mut it = s.chars().peekable();
    let mut buf = [0u8; 4];
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(String::from_utf8_lossy(&out).into_owned()),
            '\\' => match it.next()? {
                'n' => out.push(b'\n'),
                'r' => out.push(b'\r'),
                't' => out.push(b'\t'),
                'x' | 'X' => {
                    let mut v = 0u32;
                    let mut n = 0;
                    while let Some(d) = it.peek().and_then(|d| d.to_digit(16)) {
                        if n == 2 {
                            break;
                        }
                        v = v * 16 + d;
                        n += 1;
                        it.next();
                    }
                    out.push(v as u8);
                }
                d @ '0'..='7' => {
                    let mut v = d.to_digit(8)?;
                    for _ in 0..2 {
                        match it.peek().and_then(|d| d.to_digit(8)) {
                            Some(x) => {
                                v = v * 8 + x;
                                it.next();
                            }
                            None => break,
                        }
                    }
                    out.push(v as u8);
                }
                other => out.extend_from_slice(other.encode_utf8(&mut buf).as_bytes()),
            },
            c => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
        }
    }
    None
}

impl ComposeTable {
    /// A few sequences for when the system has no Compose file: Nordic
    /// and Western letters, quotes, symbols.
    pub fn builtin() -> ComposeTable {
        const B: &[(&str, &str)] = &[
            ("o a", "å"),
            ("o A", "Å"),
            ("* a", "å"),
            ("* A", "Å"),
            ("\" a", "ä"),
            ("\" A", "Ä"),
            ("\" o", "ö"),
            ("\" O", "Ö"),
            ("\" u", "ü"),
            ("\" U", "Ü"),
            ("\" e", "ë"),
            ("' e", "é"),
            ("' E", "É"),
            ("` e", "è"),
            ("` E", "È"),
            ("^ e", "ê"),
            ("' a", "á"),
            ("` a", "à"),
            ("s s", "ß"),
            ("~ n", "ñ"),
            ("~ N", "Ñ"),
            (", c", "ç"),
            (", C", "Ç"),
            ("/ o", "ø"),
            ("/ O", "Ø"),
            ("a e", "æ"),
            ("A E", "Æ"),
            ("< <", "«"),
            ("> >", "»"),
            ("< \"", "“"),
            ("> \"", "”"),
            ("< '", "‘"),
            ("> '", "’"),
            (", \"", "„"),
            ("o c", "©"),
            ("O C", "©"),
            ("o r", "®"),
            ("O R", "®"),
            ("o p", "℗"),
            ("P P", "℗"),
            ("o o", "°"),
            ("+ -", "±"),
            ("= e", "€"),
            ("e =", "€"),
            ("C =", "€"),
            ("- - .", "–"),
            ("- - -", "—"),
            (". .", "…"),
        ];
        let mut t = ComposeTable::default();
        for (keys, text) in B {
            let seq: Vec<u32> = keys
                .split(' ')
                .filter(|k| !k.is_empty())
                .filter_map(|k| k.chars().next())
                .map(|c| c as u32)
                .collect();
            t.add(seq, text.to_string());
        }
        t
    }

    fn add(&mut self, seq: Vec<u32>, text: String) {
        if seq.is_empty() {
            return;
        }
        for n in 1..seq.len() {
            self.prefixes.insert(seq[..n].to_vec());
        }
        self.seqs.insert(seq, text);
    }

    /// The number of sequences.
    pub fn len(&self) -> usize {
        self.seqs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seqs.is_empty()
    }

    /// Parse a Compose file's text. Only sequences that start with
    /// Multi_key and whose keysyms are all known are kept (dead keys use
    /// the kit's own table). `include` lines are followed (`%L` the
    /// locale's file, `%H` the home folder, `%S` the system folder).
    pub fn parse(text: &str) -> ComposeTable {
        let mut t = ComposeTable::default();
        t.parse_into(text, 0);
        t
    }

    fn parse_into(&mut self, text: &str, depth: usize) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("include") {
                if depth < 3 {
                    if let Some(p) = parse_quoted(rest).and_then(|p| expand_include(&p)) {
                        if let Ok(inc) = std::fs::read_to_string(&p) {
                            self.parse_into(&inc, depth + 1);
                        }
                    }
                }
                continue;
            }
            let Some((lhs, rhs)) = line.split_once(':') else {
                continue;
            };
            let mut seq = Vec::new();
            let mut ok = true;
            let mut rest = lhs.trim();
            while let Some(s) = rest.strip_prefix('<') {
                let Some((name, after)) = s.split_once('>') else {
                    ok = false;
                    break;
                };
                match keysym_from_name(name) {
                    Some(k) => seq.push(norm(k)),
                    None => {
                        ok = false;
                        break;
                    }
                }
                rest = after.trim_start();
            }
            if !ok || !rest.is_empty() || seq.len() < 2 || seq[0] != MULTI_KEY {
                continue;
            }
            if let Some(out) = parse_quoted(rhs) {
                if !out.is_empty() {
                    self.add(seq[1..].to_vec(), out);
                }
            }
        }
    }

    /// The sequence typed after Multi_key so far (normalised keysyms).
    pub fn step(&self, seq: &[u32]) -> ComposeStep {
        if let Some(t) = self.seqs.get(seq) {
            return ComposeStep::Done(t.clone());
        }
        if self.prefixes.contains(seq) {
            ComposeStep::More
        } else {
            ComposeStep::Fail
        }
    }

    /// The system's table: `$XCOMPOSEFILE`, `~/.XCompose`, the locale's
    /// file, else the built-in sequences. Read once, on first use.
    pub fn system() -> &'static ComposeTable {
        static T: OnceLock<ComposeTable> = OnceLock::new();
        T.get_or_init(|| {
            for p in compose_files() {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    let t = ComposeTable::parse(&text);
                    if !t.is_empty() {
                        return t;
                    }
                }
            }
            ComposeTable::builtin()
        })
    }
}

fn locale() -> String {
    for k in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Ok(v) = std::env::var(k) {
            if !v.is_empty() {
                return v;
            }
        }
    }
    "C".into()
}

const X11_LOCALE: &str = "/usr/share/X11/locale";

/// The locale's Compose file from `compose.dir` (`file: locale` lines).
fn locale_compose(dir: &Path, loc: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dir.join("compose.dir")).ok()?;
    let base = loc.split('@').next().unwrap_or(loc);
    let wanted: Vec<String> = {
        let mut v = vec![base.to_string()];
        if let Some((lang, cs)) = base.split_once('.') {
            let cs = cs.to_ascii_lowercase().replace('-', "");
            if cs == "utf8" {
                v.push(format!("{lang}.UTF-8"));
            }
        }
        v
    };
    for w in &wanted {
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            let (Some(file), Some(name)) = (parts.next(), parts.next()) else {
                continue;
            };
            let file = file.trim_end_matches(':');
            if name == w {
                return Some(dir.join(file));
            }
        }
    }
    None
}

fn expand_include(p: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut out = String::new();
    let mut it = p.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match it.next()? {
            'L' => {
                let f = locale_compose(Path::new(X11_LOCALE), &locale())?;
                out.push_str(f.to_str()?);
            }
            'H' => out.push_str(home.as_ref()?.to_str()?),
            'S' => out.push_str(X11_LOCALE),
            '%' => out.push('%'),
            _ => return None,
        }
    }
    Some(PathBuf::from(out))
}

fn compose_files() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = std::env::var_os("XCOMPOSEFILE") {
        v.push(PathBuf::from(p));
    }
    if let Some(h) = std::env::var_os("HOME") {
        v.push(PathBuf::from(h).join(".XCompose"));
    }
    let dir = Path::new(X11_LOCALE);
    if let Some(p) = locale_compose(dir, &locale()) {
        v.push(p);
    }
    v.push(dir.join("en_US.UTF-8/Compose"));
    v
}

// ------------------------------------------------------------ decoder

/// Turns key presses into [`KeyEvent`]s: levels, dead keys and Compose.
#[derive(Default)]
pub struct KeyDecoder {
    pub map: Keymap,
    dead: Option<u32>,
    /// A Compose sequence being typed (the keysyms after Multi_key).
    compose: Option<Vec<u32>>,
    /// The table to use (tests); None: the system's.
    table: Option<ComposeTable>,
}

impl KeyDecoder {
    pub fn new(map: Keymap) -> Self {
        KeyDecoder {
            map,
            ..Default::default()
        }
    }

    /// Use `table` for Compose instead of the system's (tests).
    pub fn with_table(mut self, table: ComposeTable) -> Self {
        self.table = Some(table);
        self
    }

    /// A new keyboard mapping (MappingNotify).
    pub fn set_map(&mut self, map: Keymap) {
        self.map = map;
        self.dead = None;
        self.compose = None;
    }

    /// Whether a dead key or a Compose sequence waits for more keys.
    pub fn pending(&self) -> bool {
        self.dead.is_some() || self.compose.is_some()
    }

    /// Key `code` pressed with modifier `state`. None when the key only
    /// starts or continues a dead key or Compose sequence, or is a
    /// modifier.
    pub fn press(&mut self, code: u8, state: u16) -> Option<KeyEvent> {
        let (sym, ch) = self.map.lookup(code, state);
        let (base, _) = self.map.lookup(code, 0);
        let mut ev = self.press_sym(sym, ch, state)?;
        ev.base = base;
        Some(ev)
    }

    /// The same for a keysym already looked up (tests, synthetic keys).
    pub fn press_sym(&mut self, sym: u32, ch: Option<char>, state: u16) -> Option<KeyEvent> {
        if sym == NO_SYMBOL || is_modifier(sym) {
            return None;
        }
        let mut ev = KeyEvent {
            sym,
            text: None,
            key: keysym_to_key(sym),
            shift: state & SHIFT != 0 || sym == 0xfe20,
            ctrl: state & CONTROL != 0,
            alt: state & MOD1 != 0,
            paste: None,
            base: sym,
        };
        if ev.key == Some(Key::Enter) || ev.key == Some(Key::Tab) {
            // KP_Enter and KP_Tab type nothing.
        } else if ev.key.is_none() {
            ev.text = ch.map(String::from);
        }
        // Compose.
        if let Some(mut seq) = self.compose.take() {
            if ev.text.is_none() && !is_dead(sym) {
                // Escape or a function key ends the sequence.
                return if ev.key == Some(Key::Escape) {
                    None
                } else {
                    Some(ev)
                };
            }
            seq.push(norm(sym));
            let table = match &self.table {
                Some(t) => t,
                None => ComposeTable::system(),
            };
            return match table.step(&seq) {
                ComposeStep::Done(text) => {
                    ev.text = Some(text);
                    ev.key = None;
                    Some(ev)
                }
                ComposeStep::More => {
                    self.compose = Some(seq);
                    None
                }
                ComposeStep::Fail => None,
            };
        }
        if sym == MULTI_KEY {
            self.dead = None;
            self.compose = Some(Vec::new());
            return None;
        }
        if is_dead(sym) {
            match self.dead.take() {
                // The same dead key twice: its accent.
                Some(d) if d == sym => {
                    ev.text = dead_spacing(d).map(String::from);
                    return Some(ev);
                }
                Some(d) => {
                    self.dead = Some(sym);
                    ev.text = dead_spacing(d).map(String::from);
                    return Some(ev);
                }
                None => {
                    self.dead = Some(sym);
                    return None;
                }
            }
        }
        if let Some(d) = self.dead.take() {
            match ev.text.as_deref().and_then(|t| t.chars().next()) {
                Some(c) => ev.text = Some(dead_combine(d, c)),
                None if ev.key == Some(Key::Escape) => return None,
                None => {}
            }
        }
        Some(ev)
    }
}

/// Legacy keysyms (Latin-2/3/4, Latin-9, Cyrillic, Greek, EuroSign) to
/// Unicode, sorted by keysym (generated from keysymdef.h).
const LEGACY: &[(u16, u16)] = &[
    (0x1a1, 0x0104),
    (0x1a2, 0x02d8),
    (0x1a3, 0x0141),
    (0x1a5, 0x013d),
    (0x1a6, 0x015a),
    (0x1a9, 0x0160),
    (0x1aa, 0x015e),
    (0x1ab, 0x0164),
    (0x1ac, 0x0179),
    (0x1ae, 0x017d),
    (0x1af, 0x017b),
    (0x1b1, 0x0105),
    (0x1b2, 0x02db),
    (0x1b3, 0x0142),
    (0x1b5, 0x013e),
    (0x1b6, 0x015b),
    (0x1b7, 0x02c7),
    (0x1b9, 0x0161),
    (0x1ba, 0x015f),
    (0x1bb, 0x0165),
    (0x1bc, 0x017a),
    (0x1bd, 0x02dd),
    (0x1be, 0x017e),
    (0x1bf, 0x017c),
    (0x1c0, 0x0154),
    (0x1c3, 0x0102),
    (0x1c5, 0x0139),
    (0x1c6, 0x0106),
    (0x1c8, 0x010c),
    (0x1ca, 0x0118),
    (0x1cc, 0x011a),
    (0x1cf, 0x010e),
    (0x1d0, 0x0110),
    (0x1d1, 0x0143),
    (0x1d2, 0x0147),
    (0x1d5, 0x0150),
    (0x1d8, 0x0158),
    (0x1d9, 0x016e),
    (0x1db, 0x0170),
    (0x1de, 0x0162),
    (0x1e0, 0x0155),
    (0x1e3, 0x0103),
    (0x1e5, 0x013a),
    (0x1e6, 0x0107),
    (0x1e8, 0x010d),
    (0x1ea, 0x0119),
    (0x1ec, 0x011b),
    (0x1ef, 0x010f),
    (0x1f0, 0x0111),
    (0x1f1, 0x0144),
    (0x1f2, 0x0148),
    (0x1f5, 0x0151),
    (0x1f8, 0x0159),
    (0x1f9, 0x016f),
    (0x1fb, 0x0171),
    (0x1fe, 0x0163),
    (0x1ff, 0x02d9),
    (0x2a1, 0x0126),
    (0x2a6, 0x0124),
    (0x2a9, 0x0130),
    (0x2ab, 0x011e),
    (0x2ac, 0x0134),
    (0x2b1, 0x0127),
    (0x2b6, 0x0125),
    (0x2b9, 0x0131),
    (0x2bb, 0x011f),
    (0x2bc, 0x0135),
    (0x2c5, 0x010a),
    (0x2c6, 0x0108),
    (0x2d5, 0x0120),
    (0x2d8, 0x011c),
    (0x2dd, 0x016c),
    (0x2de, 0x015c),
    (0x2e5, 0x010b),
    (0x2e6, 0x0109),
    (0x2f5, 0x0121),
    (0x2f8, 0x011d),
    (0x2fd, 0x016d),
    (0x2fe, 0x015d),
    (0x3a2, 0x0138),
    (0x3a3, 0x0156),
    (0x3a5, 0x0128),
    (0x3a6, 0x013b),
    (0x3aa, 0x0112),
    (0x3ab, 0x0122),
    (0x3ac, 0x0166),
    (0x3b3, 0x0157),
    (0x3b5, 0x0129),
    (0x3b6, 0x013c),
    (0x3ba, 0x0113),
    (0x3bb, 0x0123),
    (0x3bc, 0x0167),
    (0x3bd, 0x014a),
    (0x3bf, 0x014b),
    (0x3c0, 0x0100),
    (0x3c7, 0x012e),
    (0x3cc, 0x0116),
    (0x3cf, 0x012a),
    (0x3d1, 0x0145),
    (0x3d2, 0x014c),
    (0x3d3, 0x0136),
    (0x3d9, 0x0172),
    (0x3dd, 0x0168),
    (0x3de, 0x016a),
    (0x3e0, 0x0101),
    (0x3e7, 0x012f),
    (0x3ec, 0x0117),
    (0x3ef, 0x012b),
    (0x3f1, 0x0146),
    (0x3f2, 0x014d),
    (0x3f3, 0x0137),
    (0x3f9, 0x0173),
    (0x3fd, 0x0169),
    (0x3fe, 0x016b),
    (0x6a1, 0x0452),
    (0x6a2, 0x0453),
    (0x6a3, 0x0451),
    (0x6a4, 0x0454),
    (0x6a5, 0x0455),
    (0x6a6, 0x0456),
    (0x6a7, 0x0457),
    (0x6a8, 0x0458),
    (0x6a9, 0x0459),
    (0x6aa, 0x045a),
    (0x6ab, 0x045b),
    (0x6ac, 0x045c),
    (0x6ad, 0x0491),
    (0x6ae, 0x045e),
    (0x6af, 0x045f),
    (0x6b0, 0x2116),
    (0x6b1, 0x0402),
    (0x6b2, 0x0403),
    (0x6b3, 0x0401),
    (0x6b4, 0x0404),
    (0x6b5, 0x0405),
    (0x6b6, 0x0406),
    (0x6b7, 0x0407),
    (0x6b8, 0x0408),
    (0x6b9, 0x0409),
    (0x6ba, 0x040a),
    (0x6bb, 0x040b),
    (0x6bc, 0x040c),
    (0x6bd, 0x0490),
    (0x6be, 0x040e),
    (0x6bf, 0x040f),
    (0x6c0, 0x044e),
    (0x6c1, 0x0430),
    (0x6c2, 0x0431),
    (0x6c3, 0x0446),
    (0x6c4, 0x0434),
    (0x6c5, 0x0435),
    (0x6c6, 0x0444),
    (0x6c7, 0x0433),
    (0x6c8, 0x0445),
    (0x6c9, 0x0438),
    (0x6ca, 0x0439),
    (0x6cb, 0x043a),
    (0x6cc, 0x043b),
    (0x6cd, 0x043c),
    (0x6ce, 0x043d),
    (0x6cf, 0x043e),
    (0x6d0, 0x043f),
    (0x6d1, 0x044f),
    (0x6d2, 0x0440),
    (0x6d3, 0x0441),
    (0x6d4, 0x0442),
    (0x6d5, 0x0443),
    (0x6d6, 0x0436),
    (0x6d7, 0x0432),
    (0x6d8, 0x044c),
    (0x6d9, 0x044b),
    (0x6da, 0x0437),
    (0x6db, 0x0448),
    (0x6dc, 0x044d),
    (0x6dd, 0x0449),
    (0x6de, 0x0447),
    (0x6df, 0x044a),
    (0x6e0, 0x042e),
    (0x6e1, 0x0410),
    (0x6e2, 0x0411),
    (0x6e3, 0x0426),
    (0x6e4, 0x0414),
    (0x6e5, 0x0415),
    (0x6e6, 0x0424),
    (0x6e7, 0x0413),
    (0x6e8, 0x0425),
    (0x6e9, 0x0418),
    (0x6ea, 0x0419),
    (0x6eb, 0x041a),
    (0x6ec, 0x041b),
    (0x6ed, 0x041c),
    (0x6ee, 0x041d),
    (0x6ef, 0x041e),
    (0x6f0, 0x041f),
    (0x6f1, 0x042f),
    (0x6f2, 0x0420),
    (0x6f3, 0x0421),
    (0x6f4, 0x0422),
    (0x6f5, 0x0423),
    (0x6f6, 0x0416),
    (0x6f7, 0x0412),
    (0x6f8, 0x042c),
    (0x6f9, 0x042b),
    (0x6fa, 0x0417),
    (0x6fb, 0x0428),
    (0x6fc, 0x042d),
    (0x6fd, 0x0429),
    (0x6fe, 0x0427),
    (0x6ff, 0x042a),
    (0x7a1, 0x0386),
    (0x7a2, 0x0388),
    (0x7a3, 0x0389),
    (0x7a4, 0x038a),
    (0x7a5, 0x03aa),
    (0x7a7, 0x038c),
    (0x7a8, 0x038e),
    (0x7a9, 0x03ab),
    (0x7ab, 0x038f),
    (0x7ae, 0x0385),
    (0x7af, 0x2015),
    (0x7b1, 0x03ac),
    (0x7b2, 0x03ad),
    (0x7b3, 0x03ae),
    (0x7b4, 0x03af),
    (0x7b5, 0x03ca),
    (0x7b6, 0x0390),
    (0x7b7, 0x03cc),
    (0x7b8, 0x03cd),
    (0x7b9, 0x03cb),
    (0x7ba, 0x03b0),
    (0x7bb, 0x03ce),
    (0x7c1, 0x0391),
    (0x7c2, 0x0392),
    (0x7c3, 0x0393),
    (0x7c4, 0x0394),
    (0x7c5, 0x0395),
    (0x7c6, 0x0396),
    (0x7c7, 0x0397),
    (0x7c8, 0x0398),
    (0x7c9, 0x0399),
    (0x7ca, 0x039a),
    (0x7cb, 0x039b),
    (0x7cc, 0x039c),
    (0x7cd, 0x039d),
    (0x7ce, 0x039e),
    (0x7cf, 0x039f),
    (0x7d0, 0x03a0),
    (0x7d1, 0x03a1),
    (0x7d2, 0x03a3),
    (0x7d4, 0x03a4),
    (0x7d5, 0x03a5),
    (0x7d6, 0x03a6),
    (0x7d7, 0x03a7),
    (0x7d8, 0x03a8),
    (0x7d9, 0x03a9),
    (0x7e1, 0x03b1),
    (0x7e2, 0x03b2),
    (0x7e3, 0x03b3),
    (0x7e4, 0x03b4),
    (0x7e5, 0x03b5),
    (0x7e6, 0x03b6),
    (0x7e7, 0x03b7),
    (0x7e8, 0x03b8),
    (0x7e9, 0x03b9),
    (0x7ea, 0x03ba),
    (0x7eb, 0x03bb),
    (0x7ec, 0x03bc),
    (0x7ed, 0x03bd),
    (0x7ee, 0x03be),
    (0x7ef, 0x03bf),
    (0x7f0, 0x03c0),
    (0x7f1, 0x03c1),
    (0x7f2, 0x03c3),
    (0x7f3, 0x03c2),
    (0x7f4, 0x03c4),
    (0x7f5, 0x03c5),
    (0x7f6, 0x03c6),
    (0x7f7, 0x03c7),
    (0x7f8, 0x03c8),
    (0x7f9, 0x03c9),
    (0x13bc, 0x0152),
    (0x13bd, 0x0153),
    (0x13be, 0x0178),
    (0x20ac, 0x20ac),
];

/// Keysym names a Compose file uses (ASCII, Latin-1, dead keys,
/// Multi_key), sorted by name.
const NAMES: &[(&str, u16)] = &[
    ("0", 0x30),
    ("1", 0x31),
    ("2", 0x32),
    ("3", 0x33),
    ("4", 0x34),
    ("5", 0x35),
    ("6", 0x36),
    ("7", 0x37),
    ("8", 0x38),
    ("9", 0x39),
    ("A", 0x41),
    ("AE", 0xc6),
    ("Aacute", 0xc1),
    ("Acircumflex", 0xc2),
    ("Adiaeresis", 0xc4),
    ("Agrave", 0xc0),
    ("Aring", 0xc5),
    ("Atilde", 0xc3),
    ("B", 0x42),
    ("C", 0x43),
    ("Ccedilla", 0xc7),
    ("D", 0x44),
    ("E", 0x45),
    ("ETH", 0xd0),
    ("Eacute", 0xc9),
    ("Ecircumflex", 0xca),
    ("Ediaeresis", 0xcb),
    ("Egrave", 0xc8),
    ("Eth", 0xd0),
    ("F", 0x46),
    ("G", 0x47),
    ("H", 0x48),
    ("I", 0x49),
    ("Iacute", 0xcd),
    ("Icircumflex", 0xce),
    ("Idiaeresis", 0xcf),
    ("Igrave", 0xcc),
    ("J", 0x4a),
    ("K", 0x4b),
    ("L", 0x4c),
    ("M", 0x4d),
    ("Multi_key", 0xff20),
    ("N", 0x4e),
    ("Ntilde", 0xd1),
    ("O", 0x4f),
    ("Oacute", 0xd3),
    ("Ocircumflex", 0xd4),
    ("Odiaeresis", 0xd6),
    ("Ograve", 0xd2),
    ("Ooblique", 0xd8),
    ("Oslash", 0xd8),
    ("Otilde", 0xd5),
    ("P", 0x50),
    ("Q", 0x51),
    ("R", 0x52),
    ("S", 0x53),
    ("T", 0x54),
    ("THORN", 0xde),
    ("Thorn", 0xde),
    ("U", 0x55),
    ("Uacute", 0xda),
    ("Ucircumflex", 0xdb),
    ("Udiaeresis", 0xdc),
    ("Ugrave", 0xd9),
    ("V", 0x56),
    ("W", 0x57),
    ("X", 0x58),
    ("Y", 0x59),
    ("Yacute", 0xdd),
    ("Z", 0x5a),
    ("a", 0x61),
    ("aacute", 0xe1),
    ("acircumflex", 0xe2),
    ("acute", 0xb4),
    ("adiaeresis", 0xe4),
    ("ae", 0xe6),
    ("agrave", 0xe0),
    ("ampersand", 0x26),
    ("apostrophe", 0x27),
    ("aring", 0xe5),
    ("asciicircum", 0x5e),
    ("asciitilde", 0x7e),
    ("asterisk", 0x2a),
    ("at", 0x40),
    ("atilde", 0xe3),
    ("b", 0x62),
    ("backslash", 0x5c),
    ("bar", 0x7c),
    ("braceleft", 0x7b),
    ("braceright", 0x7d),
    ("bracketleft", 0x5b),
    ("bracketright", 0x5d),
    ("brokenbar", 0xa6),
    ("c", 0x63),
    ("ccedilla", 0xe7),
    ("cedilla", 0xb8),
    ("cent", 0xa2),
    ("colon", 0x3a),
    ("comma", 0x2c),
    ("copyright", 0xa9),
    ("currency", 0xa4),
    ("d", 0x64),
    ("dead_abovecomma", 0xfe64),
    ("dead_abovedot", 0xfe56),
    ("dead_abovereversedcomma", 0xfe65),
    ("dead_abovering", 0xfe58),
    ("dead_acute", 0xfe51),
    ("dead_belowbreve", 0xfe6b),
    ("dead_belowcircumflex", 0xfe69),
    ("dead_belowcomma", 0xfe6e),
    ("dead_belowdiaeresis", 0xfe6c),
    ("dead_belowdot", 0xfe60),
    ("dead_belowmacron", 0xfe68),
    ("dead_belowring", 0xfe67),
    ("dead_belowtilde", 0xfe6a),
    ("dead_breve", 0xfe55),
    ("dead_caron", 0xfe5a),
    ("dead_cedilla", 0xfe5b),
    ("dead_circumflex", 0xfe52),
    ("dead_currency", 0xfe6f),
    ("dead_dasia", 0xfe65),
    ("dead_diaeresis", 0xfe57),
    ("dead_doubleacute", 0xfe59),
    ("dead_doublegrave", 0xfe66),
    ("dead_grave", 0xfe50),
    ("dead_hook", 0xfe61),
    ("dead_horn", 0xfe62),
    ("dead_invertedbreve", 0xfe6d),
    ("dead_iota", 0xfe5d),
    ("dead_macron", 0xfe54),
    ("dead_ogonek", 0xfe5c),
    ("dead_perispomeni", 0xfe53),
    ("dead_psili", 0xfe64),
    ("dead_semivoiced_sound", 0xfe5f),
    ("dead_stroke", 0xfe63),
    ("dead_tilde", 0xfe53),
    ("dead_voiced_sound", 0xfe5e),
    ("degree", 0xb0),
    ("diaeresis", 0xa8),
    ("division", 0xf7),
    ("dollar", 0x24),
    ("e", 0x65),
    ("eacute", 0xe9),
    ("ecircumflex", 0xea),
    ("ediaeresis", 0xeb),
    ("egrave", 0xe8),
    ("equal", 0x3d),
    ("eth", 0xf0),
    ("exclam", 0x21),
    ("exclamdown", 0xa1),
    ("f", 0x66),
    ("g", 0x67),
    ("grave", 0x60),
    ("greater", 0x3e),
    ("guillemetleft", 0xab),
    ("guillemetright", 0xbb),
    ("guillemotleft", 0xab),
    ("guillemotright", 0xbb),
    ("h", 0x68),
    ("hyphen", 0xad),
    ("i", 0x69),
    ("iacute", 0xed),
    ("icircumflex", 0xee),
    ("idiaeresis", 0xef),
    ("igrave", 0xec),
    ("j", 0x6a),
    ("k", 0x6b),
    ("l", 0x6c),
    ("less", 0x3c),
    ("m", 0x6d),
    ("macron", 0xaf),
    ("masculine", 0xba),
    ("minus", 0x2d),
    ("mu", 0xb5),
    ("multiply", 0xd7),
    ("n", 0x6e),
    ("nobreakspace", 0xa0),
    ("notsign", 0xac),
    ("ntilde", 0xf1),
    ("numbersign", 0x23),
    ("o", 0x6f),
    ("oacute", 0xf3),
    ("ocircumflex", 0xf4),
    ("odiaeresis", 0xf6),
    ("ograve", 0xf2),
    ("onehalf", 0xbd),
    ("onequarter", 0xbc),
    ("onesuperior", 0xb9),
    ("ooblique", 0xf8),
    ("ordfeminine", 0xaa),
    ("ordmasculine", 0xba),
    ("oslash", 0xf8),
    ("otilde", 0xf5),
    ("p", 0x70),
    ("paragraph", 0xb6),
    ("parenleft", 0x28),
    ("parenright", 0x29),
    ("percent", 0x25),
    ("period", 0x2e),
    ("periodcentered", 0xb7),
    ("plus", 0x2b),
    ("plusminus", 0xb1),
    ("q", 0x71),
    ("question", 0x3f),
    ("questiondown", 0xbf),
    ("quotedbl", 0x22),
    ("quoteleft", 0x60),
    ("quoteright", 0x27),
    ("r", 0x72),
    ("registered", 0xae),
    ("s", 0x73),
    ("section", 0xa7),
    ("semicolon", 0x3b),
    ("slash", 0x2f),
    ("space", 0x20),
    ("ssharp", 0xdf),
    ("sterling", 0xa3),
    ("t", 0x74),
    ("thorn", 0xfe),
    ("threequarters", 0xbe),
    ("threesuperior", 0xb3),
    ("twosuperior", 0xb2),
    ("u", 0x75),
    ("uacute", 0xfa),
    ("ucircumflex", 0xfb),
    ("udiaeresis", 0xfc),
    ("ugrave", 0xf9),
    ("underscore", 0x5f),
    ("v", 0x76),
    ("w", 0x77),
    ("x", 0x78),
    ("y", 0x79),
    ("yacute", 0xfd),
    ("ydiaeresis", 0xff),
    ("yen", 0xa5),
    ("z", 0x7a),
];

/// Dead keys: (keysym, spacing accent, pairs of base letter and result).
const DEAD: &[(u32, char, &str)] = &[
    (0xfe50, '`', "AÀEÈIÌNǸOÒUÙWẀYỲaàeèiìnǹoòuùwẁyỳÜǛüǜÂẦâầÊỀêềÔỒôồ"),
    (0xfe51, '´', "AÁCĆEÉGǴIÍKḰLĹMḾNŃOÓPṔRŔSŚUÚWẂYÝZŹaácćeégǵiíkḱlĺmḿnńoópṕrŕsśuúwẃyýzźÜǗüǘÅǺåǻÆǼæǽØǾøǿÂẤâấÊẾêếÔỐôốÕṌõṍ"),
    (0xfe52, '^', "AÂCĈEÊGĜHĤIÎJĴOÔSŜUÛWŴYŶZẐaâcĉeêgĝhĥiîjĵoôsŝuûwŵyŷzẑ"),
    (0xfe53, '~', "AÃEẼIĨNÑOÕUŨVṼYỸaãeẽiĩnñoõuũvṽyỹÂẪâẫÊỄêễÔỖôỗ"),
    (0xfe54, '¯', "AĀEĒGḠIĪOŌUŪYȲaāeēgḡiīoōuūyȳÄǞäǟÖȪöȫÜǕüǖÆǢæǣÕȬõȭ"),
    (0xfe55, '˘', "AĂEĔGĞIĬOŎUŬaăeĕgğiĭoŏuŭ"),
    (0xfe56, '˙', "AȦBḂCĊDḊEĖFḞGĠHḢIİMṀNṄOȮPṖRṘSṠTṪWẆXẊYẎZŻaȧbḃcċdḋeėfḟgġhḣmṁnṅoȯpṗrṙsṡtṫwẇxẋyẏzż"),
    (0xfe57, '¨', "AÄEËHḦIÏOÖUÜWẄXẌYŸaäeëhḧiïoötẗuüwẅxẍyÿÕṎõṏ"),
    (0xfe58, '˚', "AÅUŮaåuůwẘyẙ"),
    (0xfe59, '˝', "OŐUŰoőuű"),
    (0xfe5a, 'ˇ', "AǍCČDĎEĚGǦHȞIǏKǨLĽNŇOǑRŘSŠTŤUǓZŽaǎcčdďeěgǧhȟiǐjǰkǩlľnňoǒrřsštťuǔzžÜǙüǚ"),
    (0xfe5b, '¸', "CÇDḐEȨGĢHḨKĶLĻNŅRŖSŞTŢcçdḑeȩgģhḩkķlļnņrŗsştţ"),
    (0xfe5c, '˛', "AĄEĘIĮOǪUŲaąeęiįoǫuų"),
    (0xfe60, '.', "AẠBḄDḌEẸHḤIỊKḲLḶMṂNṆOỌRṚSṢTṬUỤVṾWẈYỴZẒaạbḅdḍeẹhḥiịkḳlḷmṃnṇoọrṛsṣtṭuụvṿwẉyỵzẓÂẬâậÊỆêệÔỘôộ"),
    (0xfe61, 'ˀ', "AẢEẺIỈOỎUỦYỶaảeẻiỉoỏuủyỷÂẨâẩÊỂêểÔỔôổ"),
    (0xfe62, '̛', "OƠUƯoơuưÕỠõỡ"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms_to_unicode() {
        assert_eq!(keysym_to_char(0x61), Some('a'));
        assert_eq!(keysym_to_char(0xe5), Some('å'));
        assert_eq!(keysym_to_char(0xd6), Some('Ö'));
        assert_eq!(keysym_to_char(0x0100_20ac), Some('€'));
        assert_eq!(keysym_to_char(0x0100_0416), Some('Ж'));
        assert_eq!(keysym_to_char(0x20ac), Some('€'));
        assert_eq!(keysym_to_char(0x1a1), Some('Ą'));
        assert_eq!(keysym_to_char(0x1b9), Some('š'));
        assert_eq!(keysym_to_char(0x2a6), Some('Ĥ'));
        assert_eq!(keysym_to_char(0x3bd), Some('Ŋ'));
        assert_eq!(keysym_to_char(0x13bd), Some('œ'));
        assert_eq!(keysym_to_char(0x6c1), Some('а'));
        assert_eq!(keysym_to_char(0x6e6), Some('Ф'));
        assert_eq!(keysym_to_char(0x7e1), Some('α'));
        assert_eq!(keysym_to_char(0x7c9), Some('Ι'));
        assert_eq!(keysym_to_char(0xffb5), Some('5'));
        assert_eq!(keysym_to_char(0xffab), Some('+'));
        assert_eq!(keysym_to_char(0xff51), None);
        assert_eq!(keysym_to_char(0x1a4), None);
        assert_eq!(keysym_to_char(0x9999), None);
        assert_eq!(keysym_to_key(0xfe20), Some(Key::Tab));
        assert_eq!(keysym_to_key(0xff96), Some(Key::Left));
    }

    /// Keycodes: 10 a/A, group 2 ef/EF, AltGr ae/AE; 11 1/!; 12 the
    /// keypad's End/1; 13 aring alone; 14 dead acute/grave; 15 Multi_key;
    /// 16 o; 17 space; 18 Escape; 20 ISO_Level3_Shift (Mod5); 21 Num_Lock
    /// (Mod2); 22 e; 23 q; 24 quotedbl; 25 A (a capital alone).
    fn map() -> Keymap {
        let per = 6;
        let mut syms = vec![0u32; 30 * per];
        let mut set = |code: usize, v: &[u32]| {
            for (i, s) in v.iter().enumerate() {
                syms[(code - 8) * per + i] = *s;
            }
        };
        set(10, &[0x61, 0x41, 0x6c6, 0x6e6, 0xe6, 0xc6]);
        set(11, &[0x31, 0x21]);
        set(12, &[0xff9c, 0xffb1]);
        set(13, &[0xe5]);
        set(14, &[0xfe51, 0xfe50]);
        set(15, &[MULTI_KEY]);
        set(16, &[0x6f, 0x4f]);
        set(17, &[0x20]);
        set(18, &[0xff1b]);
        set(20, &[0xfe03]);
        set(21, &[0xff7f]);
        set(22, &[0x65, 0x45]);
        set(23, &[0x71, 0x51]);
        set(24, &[0x22]);
        let mut modmap = vec![0u8; 8];
        modmap[7] = 20;
        modmap[4] = 21;
        Keymap::new(8, per, syms, &modmap, 1)
    }

    #[test]
    fn levels_from_the_core_mapping() {
        let k = map();
        assert_eq!(k.level3, MOD5);
        assert_eq!(k.num_lock, MOD2);
        let ch = |code: u8, state: u16| k.lookup(code, state).1;
        assert_eq!(ch(10, 0), Some('a'));
        assert_eq!(ch(10, SHIFT), Some('A'));
        assert_eq!(ch(10, LOCK), Some('A'));
        assert_eq!(ch(10, SHIFT | LOCK), Some('a'));
        assert_eq!(ch(10, MOD5), Some('æ'));
        assert_eq!(ch(10, MOD5 | SHIFT), Some('Æ'));
        assert_eq!(ch(10, 1 << 13), Some('ф'));
        assert_eq!(ch(10, (1 << 13) | SHIFT), Some('Ф'));
        // No group 2 on this key: group 1.
        assert_eq!(ch(11, 1 << 13), Some('1'));
        // Caps Lock leaves digits alone.
        assert_eq!(ch(11, LOCK), Some('1'));
        assert_eq!(ch(11, SHIFT | LOCK), Some('!'));
        // No AltGr level on this key: the plain level.
        assert_eq!(ch(11, MOD5 | SHIFT), Some('!'));
        // The keypad with and without Num Lock.
        assert_eq!(k.lookup(12, 0), (0xff9c, None));
        assert_eq!(ch(12, MOD2), Some('1'));
        assert_eq!(ch(12, MOD2 | SHIFT), None);
        // One keysym: Shift and Caps Lock give its capital.
        assert_eq!(ch(13, SHIFT), Some('Å'));
        assert_eq!(ch(13, LOCK), Some('Å'));
        assert_eq!(ch(13, 0), Some('å'));
        assert_eq!(ch(17, SHIFT), Some(' '));
    }

    fn decoder() -> KeyDecoder {
        KeyDecoder::new(map()).with_table(ComposeTable::builtin())
    }

    fn typed(d: &mut KeyDecoder, keys: &[(u8, u16)]) -> Vec<Option<String>> {
        keys.iter()
            .map(|&(c, s)| {
                d.press(c, s)
                    .and_then(|e| e.text.or(e.key.map(|k| format!("{k:?}"))))
            })
            .collect()
    }

    #[test]
    fn dead_keys_combine() {
        let mut d = decoder();
        assert_eq!(typed(&mut d, &[(14, 0), (22, 0)]), [None, Some("é".into())]);
        assert_eq!(
            typed(&mut d, &[(14, SHIFT), (10, SHIFT)]),
            [None, Some("À".into())]
        );
        assert_eq!(typed(&mut d, &[(14, 0), (17, 0)]), [None, Some("´".into())]);
        assert_eq!(
            typed(&mut d, &[(14, 0), (23, 0)]),
            [None, Some("´q".into())]
        );
        assert_eq!(typed(&mut d, &[(14, 0), (14, 0)]), [None, Some("´".into())]);
        // Escape drops a dead key; the next key is plain.
        assert_eq!(
            typed(&mut d, &[(14, 0), (18, 0), (22, 0)]),
            [None, None, Some("e".into())]
        );
        assert!(!d.pending());
        assert_eq!(dead_combine(0xfe57, 'o'), "ö");
        assert_eq!(dead_combine(0xfe58, 'A'), "Å");
        assert_eq!(dead_combine(0xfe5a, 's'), "š");
        assert_eq!(dead_combine(0xfe5b, 'c'), "ç");
        assert_eq!(dead_combine(0xfe53, 'n'), "ñ");
    }

    #[test]
    fn compose_with_the_builtin_table() {
        let mut d = decoder();
        assert_eq!(
            typed(&mut d, &[(15, 0), (16, 0), (10, 0)]),
            [None, None, Some("å".into())]
        );
        assert_eq!(
            typed(&mut d, &[(15, 0), (24, 0), (10, SHIFT)]),
            [None, None, Some("Ä".into())]
        );
        assert_eq!(
            typed(&mut d, &[(15, 0), (16, 0), (16, 0)]),
            [None, None, Some("°".into())]
        );
        // An unknown sequence types nothing; the next key is plain.
        assert_eq!(
            typed(&mut d, &[(15, 0), (23, 0), (22, 0)]),
            [None, None, Some("e".into())]
        );
        // Escape ends a sequence.
        assert_eq!(
            typed(&mut d, &[(15, 0), (18, 0), (22, 0)]),
            [None, None, Some("e".into())]
        );
        // Modifiers type nothing.
        assert_eq!(typed(&mut d, &[(20, 0)]), [None]);
        let t = ComposeTable::builtin();
        assert_eq!(
            t.step(&['e' as u32, '=' as u32]),
            ComposeStep::Done("€".into())
        );
        assert_eq!(t.step(&['-' as u32, '-' as u32]), ComposeStep::More);
        assert_eq!(
            t.step(&['-' as u32, '-' as u32, '-' as u32]),
            ComposeStep::Done("—".into())
        );
        assert!(!ComposeTable::system().is_empty());
    }

    #[test]
    fn compose_files_are_parsed() {
        let text = r#"
# a test file
include "/nonexistent/Compose"
<Multi_key> <o> <a>                 : "å"   aring # LATIN SMALL LETTER A WITH RING ABOVE
<Multi_key> <quotedbl> <A>          : "Ä"   Adiaeresis
<Multi_key> <U00E5> <e>             : "\"x\\"
<Multi_key> <Greek_alpha> <a>       : "dropped"
<dead_acute> <e>                    : "é"
<Multi_key> <minus> <minus> <period> : "–"  endash
<Multi_key> <c> <slash>             : "\302\242" cent
<Multi_key> <colon> <minus>         : "÷"
"#;
        let t = ComposeTable::parse(text);
        assert_eq!(t.len(), 6);
        assert_eq!(t.step(&[0x6f, 0x61]), ComposeStep::Done("å".into()));
        assert_eq!(t.step(&[0x22, 0x41]), ComposeStep::Done("Ä".into()));
        assert_eq!(t.step(&[0xe5, 0x65]), ComposeStep::Done("\"x\\".into()));
        assert_eq!(t.step(&[0x2d, 0x2d]), ComposeStep::More);
        assert_eq!(t.step(&[0x2d, 0x2d, 0x2e]), ComposeStep::Done("–".into()));
        assert_eq!(t.step(&[0x3a, 0x2d]), ComposeStep::Done("÷".into()));
        assert_eq!(t.step(&[0x61]), ComposeStep::Fail);
        // Octal escapes are the bytes of UTF-8 text.
        assert_eq!(t.step(&[0x63, 0x2f]), ComposeStep::Done("¢".into()));
        let mut d = KeyDecoder::new(map()).with_table(t);
        assert_eq!(
            typed(&mut d, &[(15, 0), (16, 0), (10, 0)]),
            [None, None, Some("å".into())]
        );
        assert_eq!(keysym_from_name("aring"), Some(0xe5));
        assert_eq!(keysym_from_name("dead_diaeresis"), Some(0xfe57));
        assert_eq!(keysym_from_name("Multi_key"), Some(MULTI_KEY));
        assert_eq!(keysym_from_name("U20AC"), Some(0x0100_20ac));
        assert_eq!(keysym_from_name("nothing"), None);
    }

    #[test]
    fn the_system_compose_file() {
        let p = Path::new(X11_LOCALE).join("en_US.UTF-8/Compose");
        let Ok(text) = std::fs::read_to_string(p) else {
            return;
        };
        let t = ComposeTable::parse(&text);
        assert!(t.len() > 1000, "{}", t.len());
        assert_eq!(t.step(&[0x6f, 0x61]), ComposeStep::Done("å".into()));
        assert_eq!(t.step(&[0x22, 0x4f]), ComposeStep::Done("Ö".into()));
        assert_eq!(t.step(&[0x3d, 0x65]), ComposeStep::Done("€".into()));
    }

    #[test]
    fn key_events() {
        let mut d = decoder();
        let e = d.press(10, CONTROL).expect("a key");
        assert!(e.ctrl_letter('A'));
        assert_eq!(e.ch(), Some('a'));
        let e = d.press_sym(0xfe20, None, SHIFT).expect("tab");
        assert_eq!((e.key, e.shift, e.text), (Some(Key::Tab), true, None));
        let e = d.press_sym(0xff8d, Some('\r'), 0).expect("enter");
        assert_eq!((e.key, e.text), (Some(Key::Enter), None));
        assert_eq!(KeyEvent::text("ab").ch(), None);
    }
}
