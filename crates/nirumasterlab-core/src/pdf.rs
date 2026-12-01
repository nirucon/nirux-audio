//! A small PDF writer of our own (no dependency), enough for plant
//! documents: PDF 1.4, A4 portrait pages, the standard fonts Helvetica,
//! Helvetica-Bold and Courier, text with alignment and width measurement,
//! rules, filled rectangles, and a [`Layout`] on top with headings,
//! wrapped paragraphs, key/value lists and tables that break across pages
//! (repeating their header), and "Page n of N" footers.
//!
//! # Text and fonts
//!
//! The three fonts are the standard Type 1 fonts every PDF reader carries,
//! so nothing is embedded. They use WinAnsiEncoding (Windows-1252), which
//! covers Latin-1 (å, ä, ö, é, ü, ©, ®, ...) plus the typographic quotes,
//! dashes, the euro sign and the ellipsis. Text is measured with Adobe's
//! Helvetica and Helvetica-Bold AFM widths (the tables below, per
//! WinAnsi code 32 to 255; Courier is 600 units for every glyph), so
//! alignment and wrapping are exact in any reader. A character outside
//! WinAnsi is written as "?", except the sound recording copyright sign ℗
//! (U+2117), which no standard font has: it becomes "(P)", the way plants
//! and label copy commonly write it in plain text. Embedding a font for one
//! sign is not worth it.
//!
//! Strings in content streams are written with octal escapes for every
//! byte outside printable ASCII and for "(", ")" and "\", so the PDF file
//! is plain ASCII apart from compressed streams.
//!
//! # Structure
//!
//! Objects: 1 the catalog, 2 the page tree, 3 to 5 the fonts, 6 the
//! document information, then a page object and its content stream per
//! page. The cross-reference table has one 20 byte entry per object with
//! the exact byte offset of its "n 0 obj" line; the trailer names the size,
//! the root and the info dictionary, and `startxref` gives the offset of the
//! "xref" keyword. Content streams are Flate compressed (zlib, our own
//! deflate encoder with fixed Huffman codes and LZ77 matching) unless
//! [`Pdf::compress`] turns it off.

/// A4 in points (1/72 inch).
pub const A4_WIDTH: f32 = 595.276;
pub const A4_HEIGHT: f32 = 841.89;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Helvetica,
    HelveticaBold,
    Courier,
}

impl Font {
    fn resource(self) -> &'static str {
        match self {
            Font::Helvetica => "F1",
            Font::HelveticaBold => "F2",
            Font::Courier => "F3",
        }
    }
    fn base(self) -> &'static str {
        match self {
            Font::Helvetica => "Helvetica",
            Font::HelveticaBold => "Helvetica-Bold",
            Font::Courier => "Courier",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Helvetica advance widths (1/1000 em) for WinAnsi codes 32 to 255, from
/// Adobe's Helvetica.afm (Core 14 AFM, Adobe Systems 1985-1997); 0 for the
/// codes WinAnsi leaves undefined.
#[rustfmt::skip]
const HELVETICA: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0,
    556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667,
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333,
    400, 584, 333, 333, 333, 556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611,
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];

/// Helvetica-Bold advance widths, from Adobe's Helvetica-Bold.afm.
#[rustfmt::skip]
const HELVETICA_BOLD: [u16; 224] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611,
    975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556,
    333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611,
    611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584, 0,
    556, 0, 278, 556, 500, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 278, 278, 500, 500, 350, 556, 1000, 333, 1000, 556, 333, 944, 0, 500, 667,
    278, 333, 556, 556, 556, 556, 280, 556, 333, 737, 370, 556, 584, 333, 737, 333,
    400, 584, 333, 333, 333, 611, 556, 278, 333, 333, 365, 556, 834, 834, 834, 611,
    722, 722, 722, 722, 722, 722, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 556, 556, 556, 556, 556, 278, 278, 278, 278,
    611, 611, 611, 611, 611, 611, 611, 584, 611, 611, 611, 611, 611, 556, 611, 556,
];

/// The WinAnsi (Windows-1252) code of a character, if it has one.
pub fn winansi(c: char) -> Option<u8> {
    let u = c as u32;
    match u {
        0x20..=0x7E | 0xA0..=0xFF => Some(u as u8),
        _ => {
            let b = match c {
                '\u{20AC}' => 0x80,
                '\u{201A}' => 0x82,
                '\u{0192}' => 0x83,
                '\u{201E}' => 0x84,
                '\u{2026}' => 0x85,
                '\u{2020}' => 0x86,
                '\u{2021}' => 0x87,
                '\u{02C6}' => 0x88,
                '\u{2030}' => 0x89,
                '\u{0160}' => 0x8A,
                '\u{2039}' => 0x8B,
                '\u{0152}' => 0x8C,
                '\u{017D}' => 0x8E,
                '\u{2018}' => 0x91,
                '\u{2019}' => 0x92,
                '\u{201C}' => 0x93,
                '\u{201D}' => 0x94,
                '\u{2022}' => 0x95,
                '\u{2013}' => 0x96,
                '\u{2014}' => 0x97,
                '\u{02DC}' => 0x98,
                '\u{2122}' => 0x99,
                '\u{0161}' => 0x9A,
                '\u{203A}' => 0x9B,
                '\u{0153}' => 0x9C,
                '\u{017E}' => 0x9E,
                '\u{0178}' => 0x9F,
                _ => return None,
            };
            Some(b)
        }
    }
}

/// `s` in WinAnsi bytes: ℗ becomes "(P)", tabs and line breaks a space,
/// anything else without a code "?".
pub fn winansi_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{2117}' => out.extend_from_slice(b"(P)"),
            '\t' | '\n' | '\r' => out.push(b' '),
            _ => out.push(winansi(c).unwrap_or(b'?')),
        }
    }
    out
}

fn byte_width(font: Font, b: u8) -> u32 {
    if b < 32 {
        return 0;
    }
    match font {
        Font::Courier => 600,
        Font::Helvetica => HELVETICA[(b - 32) as usize] as u32,
        Font::HelveticaBold => HELVETICA_BOLD[(b - 32) as usize] as u32,
    }
}

/// The width of `s` in points at `size`.
pub fn text_width(font: Font, size: f32, s: &str) -> f32 {
    let units: u32 = winansi_bytes(s).iter().map(|&b| byte_width(font, b)).sum();
    units as f32 * size / 1000.0
}

/// `s` cut to fit `width` points, ending in an ellipsis when cut.
pub fn fit(font: Font, size: f32, s: &str, width: f32) -> String {
    if text_width(font, size, s) <= width {
        return s.to_string();
    }
    let ell = text_width(font, size, "\u{2026}");
    let mut out = String::new();
    let mut w = 0.0;
    for c in s.chars() {
        let cw = text_width(font, size, &c.to_string());
        if w + cw + ell > width {
            break;
        }
        w += cw;
        out.push(c);
    }
    out.push('\u{2026}');
    out
}

/// Words of `s` wrapped into lines no wider than `width` (a word longer than
/// a line is cut with [`fit`]).
pub fn wrap(font: Font, size: f32, s: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let cand = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if text_width(font, size, &cand) <= width {
                line = cand;
            } else {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                line = fit(font, size, word, width);
            }
        }
        lines.push(line);
    }
    lines
}

/// A PDF string literal for WinAnsi bytes.
fn pdf_string(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() + 2);
    s.push('(');
    for &b in bytes {
        match b {
            b'(' | b')' | b'\\' => {
                s.push('\\');
                s.push(b as char);
            }
            0x20..=0x7E => s.push(b as char),
            _ => s.push_str(&format!("\\{b:03o}")),
        }
    }
    s.push(')');
    s
}

/// A number for a content stream: at most two decimals, no exponent.
fn num(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    let s = format!("{r:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// Text in a PDF info dictionary: PDFDocEncoding agrees with WinAnsi for
/// Latin-1, which is all we put there.
fn info_string(s: &str) -> String {
    let b: Vec<u8> = s
        .chars()
        .map(|c| {
            let u = c as u32;
            if (0x20..=0x7E).contains(&u) || (0xA0..=0xFF).contains(&u) {
                u as u8
            } else {
                b'?'
            }
        })
        .collect();
    pdf_string(&b)
}

/// A PDF document being drawn, page by page.
#[derive(Clone, Debug)]
pub struct Pdf {
    pages: Vec<String>,
    compress: bool,
    title: String,
    author: String,
    subject: String,
    /// Fixed for reproducible files; "D:20261201120000Z" style or empty.
    created: String,
}

impl Default for Pdf {
    fn default() -> Self {
        Pdf::new()
    }
}

impl Pdf {
    /// An empty document (call [`Pdf::new_page`] before drawing).
    pub fn new() -> Pdf {
        Pdf {
            pages: Vec::new(),
            compress: true,
            title: String::new(),
            author: String::new(),
            subject: String::new(),
            created: String::new(),
        }
    }

    /// Flate compress the content streams (on by default).
    pub fn compress(&mut self, on: bool) {
        self.compress = on;
    }

    /// The document information (shown by readers in Properties).
    /// `created` is a date "YYYY-MM-DD" or empty.
    pub fn set_info(&mut self, title: &str, author: &str, subject: &str, created: &str) {
        self.title = title.to_string();
        self.author = author.to_string();
        self.subject = subject.to_string();
        let digits: String = created.chars().filter(|c| c.is_ascii_digit()).collect();
        self.created = if digits.len() >= 8 {
            format!("D:{}", &digits[..8])
        } else {
            String::new()
        };
    }

    pub fn new_page(&mut self) {
        self.pages.push(String::new());
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn ops(&mut self, page: usize) -> &mut String {
        if self.pages.is_empty() {
            self.pages.push(String::new());
        }
        let i = page.min(self.pages.len() - 1);
        &mut self.pages[i]
    }

    fn cur(&self) -> usize {
        self.pages.len().saturating_sub(1)
    }

    /// Text with its baseline at `y`; `x` is the left edge, the centre or
    /// the right edge for the alignment. Coordinates from the bottom left.
    pub fn text(&mut self, x: f32, y: f32, font: Font, size: f32, s: &str, align: Align) {
        let p = self.cur();
        self.text_on(p, x, y, font, size, s, align);
    }

    /// [`Pdf::text`] on page `page` (0-based), for footers drawn at the end.
    pub fn text_on(
        &mut self,
        page: usize,
        x: f32,
        y: f32,
        font: Font,
        size: f32,
        s: &str,
        align: Align,
    ) {
        if s.is_empty() {
            return;
        }
        let w = text_width(font, size, s);
        let x = match align {
            Align::Left => x,
            Align::Center => x - w / 2.0,
            Align::Right => x - w,
        };
        let op = format!(
            "BT /{} {} Tf {} {} Td {} Tj ET\n",
            font.resource(),
            num(size),
            num(x),
            num(y),
            pdf_string(&winansi_bytes(s))
        );
        self.ops(page).push_str(&op);
    }

    /// A line from (x1, y1) to (x2, y2), `gray` 0 black to 1 white.
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, gray: f32) {
        let op = format!(
            "{} G {} w {} {} m {} {} l S\n",
            num(gray),
            num(width),
            num(x1),
            num(y1),
            num(x2),
            num(y2)
        );
        let p = self.cur();
        self.ops(p).push_str(&op);
    }

    /// A filled rectangle, then the fill colour goes back to black.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, gray: f32) {
        let op = format!(
            "{} g {} {} {} {} re f 0 g\n",
            num(gray),
            num(x),
            num(y),
            num(w),
            num(h)
        );
        let p = self.cur();
        self.ops(p).push_str(&op);
    }

    /// The finished file.
    pub fn finish(&self) -> Vec<u8> {
        let mut pages = self.pages.clone();
        if pages.is_empty() {
            pages.push(String::new());
        }
        let n = pages.len();
        // Objects: 1 catalog, 2 pages, 3-5 fonts, 6 info, then per page
        // 7 + 2i the page and 8 + 2i its content.
        let total = 6 + 2 * n;
        let mut out: Vec<u8> = Vec::new();
        let mut offsets = vec![0usize; total + 1];
        out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        let mut obj = |out: &mut Vec<u8>, id: usize, body: &[u8]| {
            offsets[id] = out.len();
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        obj(&mut out, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 7 + 2 * i)).collect();
        obj(
            &mut out,
            2,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 {} {}] >>",
                kids.join(" "),
                num(A4_WIDTH),
                num(A4_HEIGHT)
            )
            .as_bytes(),
        );
        for (id, f) in [
            (3, Font::Helvetica),
            (4, Font::HelveticaBold),
            (5, Font::Courier),
        ] {
            obj(
                &mut out,
                id,
                format!(
                    "<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding >>",
                    f.base()
                )
                .as_bytes(),
            );
        }
        let mut info = String::from("<< /Producer (NIRUMASTERLAB)");
        if !self.title.is_empty() {
            info.push_str(&format!(" /Title {}", info_string(&self.title)));
        }
        if !self.author.is_empty() {
            info.push_str(&format!(" /Author {}", info_string(&self.author)));
        }
        if !self.subject.is_empty() {
            info.push_str(&format!(" /Subject {}", info_string(&self.subject)));
        }
        if !self.created.is_empty() {
            info.push_str(&format!(" /CreationDate ({})", self.created));
        }
        info.push_str(" >>");
        obj(&mut out, 6, info.as_bytes());
        for (i, content) in pages.iter().enumerate() {
            let pid = 7 + 2 * i;
            obj(
                &mut out,
                pid,
                format!(
                    "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> /ProcSet [/PDF /Text] >> /Contents {} 0 R >>",
                    pid + 1
                )
                .as_bytes(),
            );
            let (data, filter) = if self.compress {
                (zlib(content.as_bytes()), " /Filter /FlateDecode")
            } else {
                (content.as_bytes().to_vec(), "")
            };
            let mut body = format!("<< /Length {}{filter} >>\nstream\n", data.len()).into_bytes();
            body.extend_from_slice(&data);
            body.extend_from_slice(b"\nendstream");
            obj(&mut out, pid + 1, &body);
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", total + 1).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets[1..] {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                total + 1
            )
            .as_bytes(),
        );
        out
    }
}

// ------------------------------------------------------------------ layout

/// A table column.
#[derive(Clone, Debug)]
pub struct Column {
    pub title: String,
    /// Width in points (scaled down together when the table is too wide).
    pub width: f32,
    pub align: Align,
    pub font: Font,
}

impl Column {
    pub fn new(title: &str, width: f32, align: Align) -> Column {
        Column {
            title: title.to_string(),
            width,
            align,
            font: Font::Helvetica,
        }
    }
    pub fn mono(mut self) -> Column {
        self.font = Font::Courier;
        self
    }
}

/// Flowing layout on A4 pages: a cursor that moves down, new pages when
/// the space runs out, a footer with the document name and page numbers.
#[derive(Clone, Debug)]
pub struct Layout {
    pub pdf: Pdf,
    /// The baseline of the next line.
    y: f32,
    pub margin: f32,
    pub top: f32,
    pub bottom: f32,
    footer: String,
}

impl Layout {
    /// A document whose footer says `footer` on the left.
    pub fn new(footer: &str) -> Layout {
        let mut l = Layout {
            pdf: Pdf::new(),
            y: 0.0,
            margin: 50.0,
            top: 56.0,
            bottom: 56.0,
            footer: footer.to_string(),
        };
        l.page();
        l
    }

    /// The usable width between the margins.
    pub fn width(&self) -> f32 {
        A4_WIDTH - 2.0 * self.margin
    }

    pub fn page(&mut self) {
        self.pdf.new_page();
        self.y = A4_HEIGHT - self.top;
    }

    /// Start a new page unless `h` points still fit.
    pub fn need(&mut self, h: f32) {
        if self.y - h < self.bottom {
            self.page();
        }
    }

    pub fn space(&mut self, h: f32) {
        self.y -= h;
    }

    /// The cursor's height from the bottom of the page.
    pub fn y(&self) -> f32 {
        self.y
    }

    pub fn title(&mut self, s: &str) {
        self.need(30.0);
        self.y -= 16.0;
        let m = self.margin;
        self.pdf
            .text(m, self.y, Font::HelveticaBold, 18.0, s, Align::Left);
        self.y -= 10.0;
        let w = self.width();
        self.pdf.line(m, self.y, m + w, self.y, 1.2, 0.0);
        self.y -= 8.0;
    }

    pub fn heading(&mut self, s: &str) {
        self.need(40.0);
        self.y -= 18.0;
        let m = self.margin;
        self.pdf
            .text(m, self.y, Font::HelveticaBold, 11.5, s, Align::Left);
        self.y -= 6.0;
    }

    /// Wrapped text.
    pub fn paragraph(&mut self, s: &str, font: Font, size: f32) {
        let lead = size * 1.35;
        for line in wrap(font, size, s, self.width()) {
            self.need(lead);
            self.y -= lead;
            let m = self.margin;
            self.pdf.text(m, self.y, font, size, &line, Align::Left);
        }
    }

    /// "Key   value" rows (the value wrapped beside the key column).
    pub fn key_values(&mut self, rows: &[(String, String)], key_width: f32) {
        let size = 9.5;
        let lead = 13.0;
        for (k, v) in rows {
            let lines = wrap(Font::Helvetica, size, v, self.width() - key_width);
            self.need(lead * lines.len().max(1) as f32);
            self.y -= lead;
            let m = self.margin;
            self.pdf
                .text(m, self.y, Font::HelveticaBold, size, k, Align::Left);
            for (i, l) in lines.iter().enumerate() {
                if i > 0 {
                    self.y -= lead;
                }
                self.pdf
                    .text(m + key_width, self.y, Font::Helvetica, size, l, Align::Left);
            }
        }
    }

    pub fn rule(&mut self) {
        self.need(8.0);
        self.y -= 5.0;
        let m = self.margin;
        let w = self.width();
        self.pdf.line(m, self.y, m + w, self.y, 0.5, 0.6);
        self.y -= 3.0;
    }

    fn table_header(&mut self, cols: &[Column], widths: &[f32], size: f32, row_h: f32) {
        self.y -= row_h;
        let m = self.margin;
        let total: f32 = widths.iter().sum();
        self.pdf.rect(m, self.y - 3.5, total, row_h, 0.86);
        let mut x = m;
        for (c, &w) in cols.iter().zip(widths) {
            let t = fit(Font::HelveticaBold, size, &c.title, w - 6.0);
            let tx = match c.align {
                Align::Left => x + 3.0,
                Align::Center => x + w / 2.0,
                Align::Right => x + w - 3.0,
            };
            self.pdf
                .text(tx, self.y, Font::HelveticaBold, size, &t, c.align);
            x += w;
        }
    }

    /// A table; it breaks across pages and repeats its header. Cells that
    /// do not fit their column are cut with an ellipsis.
    pub fn table(&mut self, cols: &[Column], rows: &[Vec<String>]) {
        let size = 8.5;
        let row_h = 12.5;
        let sum: f32 = cols.iter().map(|c| c.width).sum();
        let scale = if sum > self.width() {
            self.width() / sum
        } else {
            1.0
        };
        let widths: Vec<f32> = cols.iter().map(|c| c.width * scale).collect();
        self.need(row_h * 3.0);
        self.table_header(cols, &widths, size, row_h);
        for (ri, row) in rows.iter().enumerate() {
            if self.y - row_h < self.bottom {
                self.page();
                self.table_header(cols, &widths, size, row_h);
            }
            self.y -= row_h;
            let m = self.margin;
            if ri % 2 == 1 {
                let total: f32 = widths.iter().sum();
                self.pdf.rect(m, self.y - 3.5, total, row_h, 0.95);
            }
            let mut x = m;
            for (ci, (c, &w)) in cols.iter().zip(&widths).enumerate() {
                let cell = row.get(ci).map(String::as_str).unwrap_or("");
                let t = fit(c.font, size, cell, w - 6.0);
                let tx = match c.align {
                    Align::Left => x + 3.0,
                    Align::Center => x + w / 2.0,
                    Align::Right => x + w - 3.0,
                };
                self.pdf.text(tx, self.y, c.font, size, &t, c.align);
                x += w;
            }
        }
        self.y -= 4.0;
    }

    /// Footers on every page, then the file.
    pub fn finish(mut self) -> Vec<u8> {
        let n = self.pdf.page_count();
        let m = self.margin;
        for i in 0..n {
            let y = self.bottom - 26.0;
            self.pdf.text_on(
                i,
                m,
                y,
                Font::Helvetica,
                8.0,
                &self.footer.clone(),
                Align::Left,
            );
            self.pdf.text_on(
                i,
                A4_WIDTH - m,
                y,
                Font::Helvetica,
                8.0,
                &format!("Page {} of {n}", i + 1),
                Align::Right,
            );
        }
        self.pdf.finish()
    }
}

// ------------------------------------------------------------------ deflate

/// Adler-32 of `data` (the zlib trailer).
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    /// `count` bits of `v`, least significant first.
    fn put(&mut self, v: u32, count: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    /// A Huffman code of `len` bits, most significant first.
    fn code(&mut self, code: u32, len: u32) {
        let mut r = 0;
        for i in 0..len {
            r |= ((code >> i) & 1) << (len - 1 - i);
        }
        self.put(r, len);
    }
    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// The fixed literal/length code (RFC 1951 3.2.6).
fn put_litlen(b: &mut Bits, v: u32) {
    match v {
        0..=143 => b.code(0x30 + v, 8),
        144..=255 => b.code(0x190 + (v - 144), 9),
        256..=279 => b.code(v - 256, 7),
        _ => b.code(0xC0 + (v - 280), 8),
    }
}

/// Raw deflate (one block, fixed Huffman codes, LZ77 with hash chains).
pub fn deflate(data: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 32768;
    const HASH: usize = 1 << 15;
    const CHAIN: usize = 64;
    let mut b = Bits {
        out: Vec::with_capacity(data.len() / 2 + 16),
        acc: 0,
        n: 0,
    };
    b.put(1, 1); // final block
    b.put(1, 2); // fixed Huffman
    let mut head = vec![usize::MAX; HASH];
    let mut prev = vec![usize::MAX; data.len()];
    let hash = |i: usize| -> usize {
        let v = (data[i] as u32) << 16 | (data[i + 1] as u32) << 8 | data[i + 2] as u32;
        (v.wrapping_mul(2_654_435_761) >> 17) as usize & (HASH - 1)
    };
    let insert = |i: usize, head: &mut Vec<usize>, prev: &mut Vec<usize>| {
        if i + 2 < data.len() {
            let h = hash(i);
            prev[i] = head[h];
            head[h] = i;
        }
    };
    let mut i = 0;
    while i < data.len() {
        let mut best_len = 0;
        let mut best_dist = 0;
        if i + 2 < data.len() {
            let mut cand = head[hash(i)];
            let mut steps = 0;
            while cand != usize::MAX && i - cand <= WINDOW && steps < CHAIN {
                let max = (data.len() - i).min(258);
                let mut l = 0;
                while l < max && data[cand + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = i - cand;
                    if l == max {
                        break;
                    }
                }
                cand = prev[cand];
                steps += 1;
            }
        }
        if best_len >= 3 {
            let li = LEN_BASE
                .iter()
                .rposition(|&x| x as usize <= best_len)
                .unwrap_or(0);
            put_litlen(&mut b, 257 + li as u32);
            b.put(
                (best_len - LEN_BASE[li] as usize) as u32,
                LEN_EXTRA[li] as u32,
            );
            let di = DIST_BASE
                .iter()
                .rposition(|&x| x as usize <= best_dist)
                .unwrap_or(0);
            b.code(di as u32, 5);
            b.put(
                (best_dist - DIST_BASE[di] as usize) as u32,
                DIST_EXTRA[di] as u32,
            );
            for k in i..i + best_len {
                insert(k, &mut head, &mut prev);
            }
            i += best_len;
        } else {
            put_litlen(&mut b, data[i] as u32);
            insert(i, &mut head, &mut prev);
            i += 1;
        }
    }
    put_litlen(&mut b, 256);
    b.finish()
}

/// zlib (RFC 1950): header, raw deflate, Adler-32.
pub fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x9C];
    out.extend(deflate(data));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal inflater for fixed Huffman and stored blocks (all
    /// [`deflate`] writes), to check the encoder without a dependency.
    pub(crate) fn inflate_fixed(d: &[u8]) -> Vec<u8> {
        struct R<'a> {
            d: &'a [u8],
            pos: usize,
        }
        impl R<'_> {
            fn bit(&mut self) -> u32 {
                let b = (self.d[self.pos / 8] >> (self.pos % 8)) & 1;
                self.pos += 1;
                b as u32
            }
            fn bits(&mut self, n: u32) -> u32 {
                (0..n).map(|i| self.bit() << i).sum()
            }
            fn huff(&mut self, n: u32) -> u32 {
                let mut c = 0;
                for _ in 0..n {
                    c = (c << 1) | self.bit();
                }
                c
            }
        }
        let mut r = R { d, pos: 0 };
        let mut out: Vec<u8> = Vec::new();
        loop {
            let last = r.bit();
            let kind = r.bits(2);
            assert_eq!(kind, 1, "only fixed Huffman blocks");
            loop {
                // Decode a fixed literal/length symbol.
                let mut c = r.huff(7);
                let sym = if c <= 0x17 {
                    256 + c
                } else {
                    c = (c << 1) | r.bit();
                    if (0x30..=0xBF).contains(&c) {
                        c - 0x30
                    } else if (0xC0..=0xC7).contains(&c) {
                        280 + c - 0xC0
                    } else {
                        c = (c << 1) | r.bit();
                        144 + c - 0x190
                    }
                };
                if sym < 256 {
                    out.push(sym as u8);
                } else if sym == 256 {
                    break;
                } else {
                    let li = (sym - 257) as usize;
                    let len = LEN_BASE[li] as usize + r.bits(LEN_EXTRA[li] as u32) as usize;
                    let di = r.huff(5) as usize;
                    let dist = DIST_BASE[di] as usize + r.bits(DIST_EXTRA[di] as u32) as usize;
                    let start = out.len() - dist;
                    for k in 0..len {
                        let b = out[start + k];
                        out.push(b);
                    }
                }
            }
            if last == 1 {
                break;
            }
        }
        out
    }

    fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
        hay[from..]
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|p| p + from)
    }

    fn number_at(b: &[u8], at: usize) -> usize {
        let end = b[at..]
            .iter()
            .position(|c| !c.is_ascii_digit())
            .map(|p| p + at)
            .unwrap_or(b.len());
        std::str::from_utf8(&b[at..end]).unwrap().parse().unwrap()
    }

    /// The decompressed content streams, after checking the header, the
    /// xref table (every offset points at its "n 0 obj"), the trailer and
    /// startxref.
    pub(crate) fn check_structure(pdf: &[u8]) -> Vec<String> {
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let sx = pdf.windows(10).rposition(|w| w == b"startxref\n").unwrap();
        let xref_at = number_at(pdf, sx + 10);
        assert_eq!(&pdf[xref_at..xref_at + 7], b"xref\n0 ");
        let count = number_at(pdf, xref_at + 7);
        let first = find(pdf, b"\n", xref_at + 7).unwrap() + 1;
        assert_eq!(&pdf[first..first + 20], b"0000000000 65535 f \n");
        for id in 1..count {
            let e = &pdf[first + 20 * id..first + 20 * id + 20];
            assert_eq!(&e[10..], b" 00000 n \n", "entry {id}");
            let off = number_at(e, 0);
            let head = format!("{id} 0 obj\n");
            assert_eq!(&pdf[off..off + head.len()], head.as_bytes(), "object {id}");
        }
        let trailer = first + 20 * count;
        assert_eq!(&pdf[trailer..trailer + 8], b"trailer\n");
        assert!(find(pdf, format!("/Size {count} ").as_bytes(), trailer).is_some());
        // Content streams.
        let mut streams = Vec::new();
        let mut at = 0;
        while let Some(p) = find(pdf, b"/Length ", at) {
            let s = p + 8;
            let len = number_at(pdf, s);
            let body = find(pdf, b"stream\n", s).unwrap() + 7;
            let data = &pdf[body..body + len];
            assert_eq!(&pdf[body + len..body + len + 10], b"\nendstream");
            let flate = find(&pdf[s..body], b"FlateDecode", 0).is_some();
            let raw = if flate {
                assert_eq!(&data[..2], &[0x78, 0x9C]);
                let inner = inflate_fixed(&data[2..data.len() - 4]);
                assert_eq!(
                    u32::from_be_bytes(data[data.len() - 4..].try_into().unwrap()),
                    adler32(&inner)
                );
                inner
            } else {
                data.to_vec()
            };
            // Content streams are ASCII (strings use octal escapes).
            assert!(raw.is_ascii());
            streams.push(String::from_utf8(raw).unwrap());
            at = body + len;
        }
        streams
    }

    /// The strings shown with Tj in a content stream, decoded from WinAnsi
    /// (Latin-1 range) and octal escapes.
    pub(crate) fn shown_text(stream: &str) -> Vec<String> {
        let mut out = Vec::new();
        let b = stream.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'(' {
                let mut s = String::new();
                i += 1;
                while b[i] != b')' {
                    if b[i] == b'\\' {
                        if b[i + 1].is_ascii_digit() {
                            let v = u8::from_str_radix(
                                std::str::from_utf8(&b[i + 1..i + 4]).unwrap(),
                                8,
                            )
                            .unwrap();
                            s.push(v as char);
                            i += 4;
                        } else {
                            s.push(b[i + 1] as char);
                            i += 2;
                        }
                    } else {
                        s.push(b[i] as char);
                        i += 1;
                    }
                }
                out.push(s);
            }
            i += 1;
        }
        out
    }

    /// `pdftotext` output when the tool is installed.
    pub(crate) fn pdftotext(pdf: &[u8]) -> Option<String> {
        let dir = std::env::temp_dir().join(format!(
            "nirumasterlab-pdf-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).ok()?;
        let p = dir.join("t.pdf");
        std::fs::write(&p, pdf).ok()?;
        let out = std::process::Command::new("pdftotext")
            .arg("-layout")
            .arg(&p)
            .arg("-")
            .output();
        let _ = std::fs::remove_dir_all(&dir);
        let out = out.ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    #[test]
    fn widths_from_the_afm() {
        // "Hello" in Helvetica: H 722, e 556, l 222, l 222, o 556.
        assert!((text_width(Font::Helvetica, 10.0, "Hello") - 22.78).abs() < 0.001);
        assert!(
            (text_width(Font::HelveticaBold, 1000.0, "\u{e5}\u{e4}\u{f6}") - 1723.0).abs() < 0.01
        );
        assert_eq!(text_width(Font::Courier, 10.0, "abc"), 18.0);
        assert_eq!(text_width(Font::Helvetica, 1000.0, "\u{c5}"), 667.0);
        assert_eq!(text_width(Font::Helvetica, 1000.0, "\u{a9}"), 737.0);
    }

    #[test]
    fn winansi_mapping() {
        assert_eq!(winansi('\u{e5}'), Some(0xE5));
        assert_eq!(winansi('\u{20ac}'), Some(0x80));
        assert_eq!(winansi('\u{2014}'), Some(0x97));
        assert_eq!(winansi('\u{2117}'), None);
        assert_eq!(winansi_bytes("\u{2117} 2026 \u{4e00}"), b"(P) 2026 ?");
        assert_eq!(pdf_string(b"a(b)c\\\xe5"), "(a\\(b\\)c\\\\\\345)");
    }

    #[test]
    fn wrap_and_fit() {
        let lines = wrap(Font::Helvetica, 10.0, "one two three four five six", 60.0);
        assert!(lines.len() > 1);
        for l in &lines {
            assert!(text_width(Font::Helvetica, 10.0, l) <= 60.0);
        }
        assert_eq!(lines.join(" "), "one two three four five six");
        let f = fit(Font::Helvetica, 10.0, "A very long title indeed", 50.0);
        assert!(f.ends_with('\u{2026}'));
        assert!(text_width(Font::Helvetica, 10.0, &f) <= 50.0);
        assert_eq!(fit(Font::Helvetica, 10.0, "Short", 50.0), "Short");
    }

    #[test]
    fn deflate_round_trip() {
        let mut cases: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"a".to_vec(),
            b"abcabcabcabcabcabcabcabc".to_vec(),
            vec![0u8; 100_000],
        ];
        let mut x = 7u32;
        let mut noise = Vec::new();
        for _ in 0..70_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            noise.push((x % 7) as u8 + b'a');
        }
        cases.push(noise);
        let text = "BT /F1 9 Tf 53 700 Td (Track 01  \\345\\344\\366) Tj ET\n".repeat(400);
        cases.push(text.into_bytes());
        for c in &cases {
            let z = deflate(c);
            assert_eq!(&inflate_fixed(&z), c);
        }
        // Repetitive content streams shrink a lot.
        let z = zlib(cases.last().unwrap());
        assert!(z.len() * 10 < cases.last().unwrap().len());
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn zlib_matches_python_when_installed() {
        // Cross-check the zlib stream with Python's zlib when present.
        let data = "Ljud \u{e5}\u{e4}\u{f6} ".repeat(300).into_bytes();
        let z = zlib(&data);
        let dir = std::env::temp_dir().join(format!("nirumasterlab-zlib-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("z.bin");
        std::fs::write(&p, &z).unwrap();
        let out = std::process::Command::new("python3")
            .args([
                "-I",
                "-c",
                "import sys,zlib; sys.stdout.buffer.write(zlib.decompress(open(sys.argv[1],'rb').read()))",
            ])
            .arg(&p)
            .output();
        let _ = std::fs::remove_dir_all(&dir);
        if let Ok(o) = out {
            if o.status.success() {
                assert_eq!(o.stdout, data);
            }
        }
    }

    fn sample(compress: bool) -> Vec<u8> {
        let mut l = Layout::new("Test document \u{e5}\u{e4}\u{f6}");
        l.pdf.compress(compress);
        l.pdf
            .set_info("Test \u{e5}", "NIRUMASTERLAB", "PQ", "2026-12-01");
        l.title("R\u{e4}ksm\u{f6}rg\u{e5}s \u{a9} 2026 \u{2117} 2026");
        l.paragraph(
            &"Words that wrap across the line more than once. ".repeat(8),
            Font::Helvetica,
            10.0,
        );
        let cols = [
            Column::new("No", 30.0, Align::Right),
            Column::new("Title", 250.0, Align::Left),
            Column::new("ISRC", 120.0, Align::Left).mono(),
        ];
        let rows: Vec<Vec<String>> = (1..=150)
            .map(|i| {
                vec![
                    i.to_string(),
                    format!("\u{c5}ngest \u{f6}ver \u{e4}lven {i}"),
                    format!("SEXYZ26{i:05}"),
                ]
            })
            .collect();
        l.table(&cols, &rows);
        l.finish()
    }

    #[test]
    fn structure_text_and_page_breaks() {
        for compress in [false, true] {
            let pdf = sample(compress);
            let streams = check_structure(&pdf);
            assert!(streams.len() >= 3, "a 150 row table spans pages");
            let pages = streams.len();
            let texts: Vec<Vec<String>> = streams.iter().map(|s| shown_text(s)).collect();
            let all: Vec<&String> = texts.iter().flatten().collect();
            assert!(all
                .iter()
                .any(|s| s.as_str() == "R\u{e4}ksm\u{f6}rg\u{e5}s \u{a9} 2026 (P) 2026"));
            // Every row once, in order, and the header on every page.
            let rows: Vec<&String> = all
                .iter()
                .filter(|s| s.starts_with("SEXYZ26"))
                .copied()
                .collect();
            assert_eq!(rows.len(), 150);
            assert_eq!(rows[0], "SEXYZ2600001");
            assert_eq!(rows[149], "SEXYZ2600150");
            for (i, t) in texts.iter().enumerate() {
                assert!(t.iter().any(|s| s == &format!("Page {} of {pages}", i + 1)));
                if i > 0 {
                    assert!(t.iter().any(|s| s == "ISRC"), "header on page {}", i + 1);
                }
                assert!(t.iter().any(|s| s == "Test document \u{e5}\u{e4}\u{f6}"));
            }
            // Nothing drawn below the bottom margin except the footer.
            for s in &streams {
                for line in s.lines().filter(|l| l.contains(" Td ")) {
                    let w: Vec<&str> = line.split_whitespace().collect();
                    let y: f32 = w[5].parse().unwrap();
                    assert!(y >= 56.0 - 26.0 - 0.01, "{line}");
                }
            }
            if let Some(t) = pdftotext(&pdf) {
                assert!(t.contains("R\u{e4}ksm\u{f6}rg\u{e5}s"), "{t}");
                assert!(t.contains("\u{c5}ngest \u{f6}ver \u{e4}lven 150"));
                assert!(t.contains(&format!("Page {pages} of {pages}")));
            }
        }
    }

    #[test]
    fn empty_document_is_valid() {
        let pdf = Pdf::new().finish();
        let s = check_structure(&pdf);
        assert_eq!(s.len(), 1);
    }
}
