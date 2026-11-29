//! A small XML reader for kit files (DrumGizmo, Hydrogen): elements,
//! attributes, text, comments, processing instructions, CDATA and the
//! usual entities. Namespaces are kept as part of the name.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}

impl Element {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    /// The first child called `name` (case does not matter).
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children
            .iter()
            .filter(move |c| c.name.eq_ignore_ascii_case(name))
    }

    /// The text of child `name`, trimmed.
    pub fn child_text(&self, name: &str) -> Option<&str> {
        self.child(name).map(|c| c.text.trim())
    }

    /// Every element below (depth first) called `name`.
    pub fn descendants<'a>(&'a self, name: &str, out: &mut Vec<&'a Element>) {
        for c in &self.children {
            if c.name.eq_ignore_ascii_case(name) {
                out.push(c);
            }
            c.descendants(name, out);
        }
    }
}

pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|&e| e < 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse a document; returns its root element.
pub fn parse(text: &str) -> Result<Element, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let b = text.as_bytes();
    let mut i = 0;
    let mut stack: Vec<Element> = vec![Element::default()];
    while i < b.len() {
        if b[i] != b'<' {
            let end = text[i..].find('<').map(|e| i + e).unwrap_or(b.len());
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&unescape(&text[i..end]));
            }
            i = end;
            continue;
        }
        let rest = &text[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->").map(|e| e + 3).ok_or("unclosed comment")?;
        } else if rest.starts_with("<![CDATA[") {
            let e = rest.find("]]>").ok_or("unclosed CDATA")?;
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&rest[9..e]);
            }
            i += e + 3;
        } else if rest.starts_with("<?") {
            i += rest
                .find("?>")
                .map(|e| e + 2)
                .ok_or("unclosed declaration")?;
        } else if rest.starts_with("<!") {
            i += rest
                .find('>')
                .map(|e| e + 1)
                .ok_or("unclosed declaration")?;
        } else if rest.starts_with("</") {
            let e = rest.find('>').ok_or("unclosed tag")?;
            let name = rest[2..e].trim();
            let el = stack.pop().ok_or("unbalanced tags")?;
            if !el.name.eq_ignore_ascii_case(name) {
                return Err(format!("</{name}> closes <{}>", el.name));
            }
            stack.last_mut().ok_or("unbalanced tags")?.children.push(el);
            i += e + 1;
        } else {
            // A start tag: name, attributes, maybe self-closing.
            let mut j = i + 1;
            while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' && b[j] != b'/' {
                j += 1;
            }
            let mut el = Element {
                name: text[i + 1..j].to_string(),
                ..Default::default()
            };
            let mut closed = false;
            loop {
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j >= b.len() {
                    return Err("unclosed tag".into());
                }
                if b[j] == b'>' {
                    j += 1;
                    break;
                }
                if b[j] == b'/' {
                    closed = true;
                    j += 1;
                    continue;
                }
                let k0 = j;
                while j < b.len() && b[j] != b'=' && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                    j += 1;
                }
                let key = text[k0..j].to_string();
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                let mut val = String::new();
                if j < b.len() && b[j] == b'=' {
                    j += 1;
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                        let q = b[j];
                        let v0 = j + 1;
                        j = v0;
                        while j < b.len() && b[j] != q {
                            j += 1;
                        }
                        val = unescape(&text[v0..j.min(b.len())]);
                        j += 1;
                    } else {
                        let v0 = j;
                        while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                            j += 1;
                        }
                        val = unescape(&text[v0..j]);
                    }
                }
                if !key.is_empty() {
                    el.attrs.push((key, val));
                }
            }
            i = j;
            if closed {
                stack.last_mut().ok_or("unbalanced tags")?.children.push(el);
            } else {
                stack.push(el);
            }
        }
    }
    // Forgive unclosed elements at the end (hand-edited files).
    while stack.len() > 1 {
        let el = stack.pop().unwrap_or_default();
        if let Some(top) = stack.last_mut() {
            top.children.push(el);
        }
    }
    let doc = stack.pop().unwrap_or_default();
    doc.children
        .into_iter()
        .next()
        .ok_or_else(|| "no XML element".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_kit_like_document() {
        let t = r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- a comment -->
<drumkit name="Test &amp; Kit" samplerate='48000'>
  <channels><channel name="AmbL"/><channel name = "AmbR" /></channels>
  <instruments>
    <instrument name="Snare" file="Instruments/Snare.xml">
      <channelmap in="AmbL" out="AmbL"/>
    </instrument>
  </instruments>
  <name><![CDATA[Odd <name>]]></name>
</drumkit>"#;
        let d = parse(t).unwrap();
        assert_eq!(d.name, "drumkit");
        assert_eq!(d.attr("name"), Some("Test & Kit"));
        assert_eq!(d.attr("samplerate"), Some("48000"));
        let ch: Vec<_> = d
            .child("channels")
            .unwrap()
            .children_named("channel")
            .map(|c| c.attr("name").unwrap())
            .collect();
        assert_eq!(ch, ["AmbL", "AmbR"]);
        let mut maps = Vec::new();
        d.descendants("channelmap", &mut maps);
        assert_eq!(maps.len(), 1);
        assert_eq!(d.child_text("name"), Some("Odd <name>"));
        assert!(parse("<a><b></a>").is_err());
        assert_eq!(unescape("&#65;&#x42;&lt;"), "AB<");
    }
}
