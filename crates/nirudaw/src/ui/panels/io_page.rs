//! Settings > I/O (1.6.5 io): where the sound comes in and goes out, and
//! every channel of both: its number, a name ("GUITAR DI", "MONITORS"),
//! MONO or a STEREO pair, shown in the menus or hidden. The names are
//! kept per device (`crate::iomap`), so each interface keeps its own;
//! tracks show them on their IN button and menu.
use super::*;
use crate::iomap::{IoChange, IoView};

/// The tab's id (drawn second, after DEVICE).
pub(super) const IO_TAB: u8 = 6;
/// One channel row.
const ROW: f32 = 26.0;

/// What the I/O page remembers between frames.
#[derive(Clone, Debug, Default)]
pub(super) struct IoUi {
    /// The outputs are shown (else the inputs).
    pub outputs: bool,
    /// The first channel row shown.
    pub scroll: usize,
    /// The channel whose name is typed: (inputs, channel).
    pub editing: Option<(bool, u16)>,
    /// The channel rows the last draw had room for.
    pub room: usize,
}

/// The rows of one side: (first channel, width) for each mono channel
/// and each stereo pair.
pub(super) fn io_rows(v: &IoView, input: bool) -> Vec<(u16, u16)> {
    let n = v.count(input);
    let mut rows = Vec::new();
    let mut ch = 0;
    while ch < n {
        let w = if v.stereo(input, ch) { 2 } else { 1 };
        rows.push((ch as u16, w as u16));
        ch += w;
    }
    rows
}

/// The output pair starting at `ch` for a button: "3-4", with the
/// pair's name when it has one ("3-4 PHONES").
pub(super) fn out_pair_text(v: Option<&IoView>, ch: u32) -> String {
    let num = format!("{}-{}", ch + 1, ch + 2);
    let name = v
        .filter(|v| v.stereo(false, ch as usize))
        .map(|v| v.name(false, ch as usize))
        .unwrap_or_default();
    if name.is_empty() {
        num
    } else {
        format!("{num} {name}")
    }
}

/// The short name of a device for a button ("Scarlett 18i20").
fn short(name: &str) -> String {
    crate::devices::short_name(name)
}

impl Panels {
    /// A row of device buttons after `label` at `y`, wrapping to at most
    /// two rows; returns the y below.
    #[allow(clippy::too_many_arguments)]
    fn io_device_row(
        &mut self,
        c: &mut Canvas,
        b: R,
        y: f32,
        pal: &Palette,
        label: &str,
        items: Vec<(String, bool, Hit)>,
        note: &str,
    ) -> f32 {
        c.text(
            Face::Sans,
            10.0,
            b.x,
            y + 5.0,
            Align::Left,
            pal.label,
            1.0,
            label,
        );
        let x0 = b.x + 46.0;
        let (mut x, mut y) = (x0, y);
        let y0 = y;
        for (text, lit, h) in items {
            let bw = (c.text_width(Face::Sans, 9.0, &text.to_uppercase(), 0.6) + 22.0)
                .clamp(70.0, 230.0);
            if x + bw > b.right() && x > x0 {
                if y - y0 >= 26.0 {
                    break;
                }
                x = x0;
                y += 26.0;
            }
            self.btn(c, R::new(x, y, bw, 22.0), pal, &text, lit, h);
            x += bw + 5.0;
        }
        if !note.is_empty() {
            c.text(
                Face::Sans,
                9.0,
                x + 4.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                note,
            );
        }
        y + 28.0
    }

    pub(super) fn draw_io(
        &mut self,
        c: &mut Canvas,
        b: R,
        mut y: f32,
        st: &EngineState,
        pal: &Palette,
    ) {
        let Some(v) = st.io.clone() else {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "No sound device is open: choose one under DEVICE.",
            );
            return;
        };
        let (list, cur) = match &st.devices {
            Some((l, Some(cur), _)) => (l.clone(), cur.clone()),
            _ => (
                Vec::new(),
                DeviceInfo {
                    id: String::new(),
                    name: v.out_device.clone(),
                    backend: String::new(),
                    inputs: v.in_ports.len() as u32,
                    outputs: v.out_ports.len() as u32,
                    bluetooth: false,
                    input_device: None,
                },
            ),
        };
        // Where the sound comes in and goes out, said plainly.
        let input = (!v.in_device.is_empty()).then_some(v.in_device.as_str());
        let line = crate::devices::io_line(input, &v.out_device);
        w::text_in(
            c,
            R::new(b.x, y, b.w, 18.0),
            Face::Sans,
            13.0,
            Align::Left,
            pal.text,
            1.0,
            &line,
        );
        y += 20.0;
        w::text_in(
            c,
            R::new(b.x, y, b.w, 14.0),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            1.0,
            &format!(
                "{} inputs from {}  ·  {} outputs to {}",
                v.in_ports.len(),
                if v.in_device.is_empty() {
                    "nowhere"
                } else {
                    &v.in_device
                },
                v.out_ports.len(),
                v.out_device
            ),
        );
        y += 22.0;
        // IN: the device's own inputs or another device's (JACK).
        let mut ins = vec![(
            "SAME AS OUTPUT".to_string(),
            cur.input_device.is_none(),
            Hit::InputDevice(None),
        )];
        for d in crate::devices::input_choices(&list, &cur) {
            ins.push((
                format!("{} ({} IN)", short(&d.name), d.inputs),
                cur.input_device.as_deref() == Some(d.id.as_str()),
                Hit::InputDevice(Some(d.id.clone())),
            ));
        }
        let note = if cur.backend == "alsa" {
            "ALSA: the device's own inputs only"
        } else if ins.len() == 1 {
            "no other device has inputs"
        } else {
            ""
        };
        y = self.io_device_row(c, b, y, pal, "IN", ins, note);
        // OUT: the devices that play (choosing one opens it).
        let outs: Vec<(String, bool, Hit)> = list
            .iter()
            .enumerate()
            .filter(|(_, d)| d.outputs > 0 && d.backend != "null")
            .map(|(k, d)| {
                let tag = if crate::devices::is_screen(&d.name) {
                    " (SCREEN)".to_string()
                } else {
                    format!(" ({} OUT)", d.outputs)
                };
                (
                    format!("{}{tag}", short(&d.name)),
                    d.id == cur.id,
                    Hit::Device(k),
                )
            })
            .collect();
        y = self.io_device_row(c, b, y, pal, "OUT", outs, "");
        if v.in_ports.is_empty() {
            let wr = R::new(b.x, y, b.w, 26.0);
            c.rrect(wr, 4.0, Rgb(236, 176, 64), 0.15);
            c.rrect_stroke(wr, 4.0, Rgb(236, 176, 64), 0.7, 1.0);
            w::text_in(
                c,
                wr.shrink(6.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.text,
                1.0,
                crate::devices::NO_INPUTS_HINT,
            );
            y += 32.0;
        }
        y += 4.0;
        // The channels: INPUTS or OUTPUTS.
        let outputs = self.io.outputs && !v.out_ports.is_empty() || v.in_ports.is_empty();
        let input = !outputs;
        self.btn(
            c,
            R::new(b.x, y, 120.0, 24.0),
            pal,
            &format!("INPUTS ({})", v.in_ports.len()),
            input,
            Hit::IoSide(false),
        );
        self.btn(
            c,
            R::new(b.x + 124.0, y, 120.0, 24.0),
            pal,
            &format!("OUTPUTS ({})", v.out_ports.len()),
            outputs,
            Hit::IoSide(true),
        );
        let rows = io_rows(&v, input);
        let room = ((b.bottom() - y - 30.0 - 22.0 - 34.0) / ROW)
            .floor()
            .max(3.0) as usize;
        self.io.room = room;
        let max_scroll = rows.len().saturating_sub(room);
        self.io.scroll = self.io.scroll.min(max_scroll);
        if max_scroll > 0 {
            self.btn(
                c,
                R::new(b.right() - 108.0, y, 52.0, 24.0),
                pal,
                "UP",
                false,
                Hit::IoScroll(-1),
            );
            self.btn(
                c,
                R::new(b.right() - 52.0, y, 52.0, 24.0),
                pal,
                "DOWN",
                false,
                Hit::IoScroll(1),
            );
        }
        y += 30.0;
        // Column heads.
        let num_w = 44.0;
        let pair_w = 66.0;
        let show_w = 66.0;
        let port_w = 84.0;
        let name_x = b.x + num_w;
        let name_w = (b.w - num_w - port_w - pair_w - show_w - 18.0).max(80.0);
        let port_x = name_x + name_w + 6.0;
        let pair_x = port_x + port_w + 6.0;
        let show_x = pair_x + pair_w + 6.0;
        for (x, t) in [
            (b.x, "CH"),
            (name_x, "NAME"),
            (port_x, "PORT"),
            (pair_x, "MONO/STEREO"),
            (show_x, "MENUS"),
        ] {
            c.text(Face::Sans, 8.0, x, y, Align::Left, pal.label, 1.0, t);
        }
        y += 14.0;
        let first = self.io.scroll;
        for &(ch, wd) in rows.iter().skip(first).take(room) {
            let rr = R::new(b.x, y, b.w, ROW - 2.0);
            let hidden = v.hidden(input, ch as usize);
            let a = if hidden { 0.45 } else { 1.0 };
            let num = if wd == 2 {
                format!("{}/{}", ch + 1, ch + 2)
            } else {
                format!("{}", ch + 1)
            };
            c.text(
                Face::Mono,
                11.0,
                b.x + 4.0,
                rr.cy() - 7.0,
                Align::Left,
                pal.text,
                a,
                &num,
            );
            // The name: click to type.
            let nr = R::new(name_x, rr.y, name_w, rr.h);
            if self.io.editing == Some((input, ch)) && self.focus == Some(Field::IoName) {
                self.field(c, nr, pal, Field::IoName);
            } else {
                w::well(c, nr, pal);
                let name = v.name(input, ch as usize);
                let (t, col) = if name.is_empty() {
                    ("click to name".to_string(), pal.label)
                } else {
                    (name, pal.text)
                };
                w::text_in(c, nr.shrink(6.0), Face::Sans, 10.5, Align::Left, col, a, &t);
                self.hit(nr, Hit::IoName(input, ch));
            }
            // The port (what the system calls it).
            let (ports, _) = v.side(input);
            let port: Vec<&str> = (ch..ch + wd)
                .filter_map(|k| ports.get(k as usize))
                .map(|p| p.rsplit('_').next().unwrap_or(p))
                .collect();
            w::text_in(
                c,
                R::new(port_x, rr.y, port_w, rr.h),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                a,
                &port.join(" + "),
            );
            // MONO or STEREO: a pair is 1+2, 3+4 ... (the last channel
            // of an odd count is always mono).
            let can_pair = (ch as usize & !1) + 1 < v.count(input);
            if wd == 2 {
                self.btn(
                    c,
                    R::new(pair_x, rr.y, pair_w, rr.h),
                    pal,
                    "STEREO",
                    true,
                    Hit::IoStereo(input, ch, false),
                );
            } else if can_pair {
                self.btn(
                    c,
                    R::new(pair_x, rr.y, pair_w, rr.h),
                    pal,
                    "MONO",
                    false,
                    Hit::IoStereo(input, ch, true),
                );
            } else {
                w::text_in(
                    c,
                    R::new(pair_x, rr.y, pair_w, rr.h),
                    Face::Sans,
                    8.5,
                    Align::Center,
                    pal.label,
                    a,
                    "MONO",
                );
            }
            self.btn(
                c,
                R::new(show_x, rr.y, show_w, rr.h),
                pal,
                if hidden { "HIDDEN" } else { "SHOWN" },
                !hidden,
                Hit::IoHide(input, ch, !hidden),
            );
            y += ROW;
        }
        if rows.len() > room {
            c.text(
                Face::Sans,
                8.5,
                b.x,
                y + 2.0,
                Align::Left,
                pal.label,
                1.0,
                &format!(
                    "{} to {} of {} (the wheel scrolls)",
                    first + 1,
                    (first + room).min(rows.len()),
                    rows.len()
                ),
            );
        }
        y += 18.0;
        for line in [
            "Click a name and type: Enter keeps it, Tab goes on to the next channel.",
            "Tracks show the names on IN. Kept for this device; another interface keeps its own,",
            "and a track set to GUITAR DI finds the input with that name there.",
        ] {
            c.text(Face::Sans, 9.0, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 13.0;
        }
        let _ = y;
    }

    /// Start typing channel `ch`'s name.
    pub(super) fn io_edit(&mut self, input: bool, ch: u16, st: &EngineState) {
        let name = st
            .io
            .as_ref()
            .map(|v| {
                v.side(input)
                    .1
                    .get(ch as usize)
                    .map(|c| c.name.clone())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        self.io_name = TextEdit::new(&name).with_max_len(crate::iomap::NAME_MAX);
        self.io_name.select_all();
        self.io.editing = Some((input, ch));
        self.focus = Some(Field::IoName);
    }

    /// Keep the name being typed (when it changed); returns the change.
    pub(super) fn io_commit(&mut self, st: &EngineState) -> Option<ToEngine> {
        let (input, ch) = self.io.editing.take()?;
        if self.focus == Some(Field::IoName) {
            self.focus = None;
        }
        let name = crate::iomap::clean_name(self.io_name.text());
        let old = st
            .io
            .as_ref()
            .and_then(|v| v.side(input).1.get(ch as usize).map(|c| c.name.clone()))
            .unwrap_or_default();
        (name != old).then_some(ToEngine::SetIo {
            change: IoChange::Name { input, ch, name },
        })
    }

    /// The row after (or before) the one being named, to go on typing
    /// there (Tab, Shift+Tab).
    pub(super) fn io_next(&self, st: &EngineState, back: bool) -> Option<(bool, u16)> {
        let (input, ch) = self.io.editing?;
        let v = st.io.as_ref()?;
        let rows = io_rows(v, input);
        let i = rows.iter().position(|r| r.0 == ch)?;
        let j = if back { i.checked_sub(1)? } else { i + 1 };
        rows.get(j).map(|r| (input, r.0))
    }

    /// A click on the I/O page.
    pub(super) fn io_hit(&mut self, h: Hit, st: &EngineState, out: &mut Vec<PanelOut>) -> bool {
        // Whatever was being typed is kept first.
        if !matches!(h, Hit::Field(Field::IoName)) {
            if let Some(m) = self.io_commit(st) {
                out.push(PanelOut::Send(m));
            }
        }
        match h {
            Hit::IoSide(outputs) => {
                self.io.outputs = outputs;
                self.io.scroll = 0;
            }
            Hit::IoScroll(d) => self.io_scroll(d * 4),
            Hit::IoName(input, ch) => self.io_edit(input, ch, st),
            Hit::IoStereo(input, ch, on) => out.push(PanelOut::Send(ToEngine::SetIo {
                change: IoChange::Stereo { input, ch, on },
            })),
            Hit::IoHide(input, ch, hidden) => out.push(PanelOut::Send(ToEngine::SetIo {
                change: IoChange::Hidden { input, ch, hidden },
            })),
            _ => return false,
        }
        true
    }

    /// Scroll so the row being named shows.
    pub(super) fn io_show(&mut self, st: &EngineState) {
        let (Some((input, ch)), Some(v)) = (self.io.editing, st.io.as_ref()) else {
            return;
        };
        let rows = io_rows(v, input);
        let Some(i) = rows.iter().position(|r| r.0 == ch) else {
            return;
        };
        let room = self.io.room.max(1);
        if i < self.io.scroll {
            self.io.scroll = i;
        } else if i >= self.io.scroll + room {
            self.io.scroll = i + 1 - room;
        }
    }

    pub(super) fn io_scroll(&mut self, d: i32) {
        self.io.scroll = if d < 0 {
            self.io.scroll.saturating_sub((-d) as usize)
        } else {
            self.io.scroll + d as usize
        };
    }
}
