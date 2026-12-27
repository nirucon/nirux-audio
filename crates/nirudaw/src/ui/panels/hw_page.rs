//! 1.9.0 hw: the HARDWARE INSERT panel (OPEN on its chip): where it goes
//! out and comes back, SEND, RETURN, MIX, PHASE, its name, PING, PRINT
//! and CAPTURE, with what the engine says about it.
use super::*;
use crate::hwinsert::{HwInsert, RETURN_RANGE, SEND_RANGE};

/// A control of the panel.
#[derive(Clone, Debug, PartialEq)]
pub enum HHit {
    /// OUT or IN one channel (pair) down or up.
    Out(i32),
    In(i32),
    Stereo,
    /// SEND, RETURN (dB) and MIX (%) by a step.
    Send(f32),
    Ret(f32),
    Mix(f32),
    Flip,
    Ping,
    Rearm,
    Print,
    Capture,
    Cancel,
}

pub(super) fn frames_ms(f: u32, rate: u32) -> String {
    format!(
        "{f} frames ({:.2} ms)",
        f as f64 * 1000.0 / rate.max(1) as f64
    )
}

impl Panels {
    /// The insert as the project has it (None: it is gone).
    fn hw_insert(slot: u32, ctx: &Ctx) -> Option<HwInsert> {
        let s = ctx.project.slot(slot)?;
        (s.plugin == crate::hwinsert::SLUG).then(|| HwInsert::parse(&s.state))
    }

    pub(super) fn draw_hw(&mut self, c: &mut Canvas, b: R, slot: u32, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let mut y = b.y;
        let Some(h) = Self::hw_insert(slot, ctx) else {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "The insert is gone.",
            );
            return;
        };
        if std::mem::take(&mut self.hw_prefill) {
            self.hw_name.set_text(&h.name);
        }
        let info = st.hw.inserts.iter().find(|i| i.slot == slot).cloned();
        let bypass = ctx.project.slot(slot).is_some_and(|s| s.bypass);
        let (outs, ins) = super::loopback_page::channels(st);
        let where_ = match info.as_ref().map(|i| i.track) {
            Some(0) => "the master".to_string(),
            Some(t) => ctx
                .project
                .track(t)
                .map(|t| w::track_name(t))
                .unwrap_or_default(),
            None => String::new(),
        };
        Self::section(
            c,
            b.x,
            y,
            pal,
            &format!(
                "{}{}: out to your gear and back in",
                h.chip(),
                if where_.is_empty() {
                    String::new()
                } else {
                    format!(" on {where_}")
                }
            ),
        );
        y += 18.0;
        // Where it goes out and comes back.
        let label = |c: &mut Canvas, x: f32, y: f32, s: &str| {
            c.text(Face::Sans, 10.0, x, y + 6.0, Align::Left, pal.label, 1.0, s);
        };
        let pair = |n: u32| {
            if h.stereo {
                format!("{}/{}", n + 1, n + 2)
            } else {
                format!("{}", n + 1)
            }
        };
        let row =
            |p: &mut Self, c: &mut Canvas, y: f32, name: &str, val: &str, down: HHit, up: HHit| {
                label(c, b.x, y, name);
                p.btn(
                    c,
                    R::new(b.x + 70.0, y, 26.0, 24.0),
                    pal,
                    "-",
                    false,
                    Hit::HwI(down),
                );
                w::text_in(
                    c,
                    R::new(b.x + 98.0, y, 70.0, 24.0),
                    Face::Mono,
                    10.0,
                    Align::Center,
                    pal.text,
                    1.0,
                    val,
                );
                p.btn(
                    c,
                    R::new(b.x + 170.0, y, 26.0, 24.0),
                    pal,
                    "+",
                    false,
                    Hit::HwI(up),
                );
            };
        row(self, c, y, "OUT", &pair(h.out), HHit::Out(-1), HHit::Out(1));
        self.btn(
            c,
            R::new(b.x + 210.0, y, 86.0, 24.0),
            pal,
            if h.stereo { "STEREO" } else { "MONO" },
            h.stereo,
            Hit::HwI(HHit::Stereo),
        );
        label(
            c,
            b.x + 306.0,
            y,
            &format!("the device has {outs} outputs, {ins} inputs"),
        );
        y += 30.0;
        row(self, c, y, "IN", &pair(h.input), HHit::In(-1), HHit::In(1));
        self.btn(
            c,
            R::new(b.x + 210.0, y, 86.0, 24.0),
            pal,
            "PHASE",
            h.flip,
            Hit::HwI(HHit::Flip),
        );
        y += 30.0;
        row(
            self,
            c,
            y,
            "SEND",
            &format!("{:+.1} dB", h.send_db),
            HHit::Send(-1.0),
            HHit::Send(1.0),
        );
        y += 30.0;
        row(
            self,
            c,
            y,
            "RETURN",
            &format!("{:+.1} dB", h.return_db),
            HHit::Ret(-1.0),
            HHit::Ret(1.0),
        );
        y += 30.0;
        row(
            self,
            c,
            y,
            "MIX",
            &format!("{:.0} %", h.mix * 100.0),
            HHit::Mix(-0.05),
            HHit::Mix(0.05),
        );
        label(
            c,
            b.x + 210.0,
            y,
            "dry and wet, the dry lined up with the return",
        );
        y += 30.0;
        label(c, b.x, y, "NAME");
        self.field(c, R::new(b.x + 70.0, y, 226.0, 24.0), pal, Field::HwName);
        if self.hw_name.is_empty() && self.focus != Some(Field::HwName) {
            c.text(
                Face::Sans,
                9.5,
                b.x + 78.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "1176, Pultec, tape ... (Enter keeps it)",
            );
        }
        y += 34.0;
        // Meters: the send and the return lately.
        let meter = |c: &mut Canvas, y: f32, name: &str, db: f32| {
            label(c, b.x, y - 4.0, name);
            let r = R::new(b.x + 70.0, y, 226.0, 8.0);
            c.rrect(r, 2.0, pal.inset, 1.0);
            let f = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
            let col = if db > -1.0 {
                Rgb(222, 64, 52)
            } else if db > -12.0 {
                Rgb(226, 170, 60)
            } else {
                Rgb(120, 200, 110)
            };
            c.rrect(R::new(r.x, r.y, r.w * f, r.h), 2.0, col, 0.9);
            c.text(
                Face::Mono,
                8.5,
                r.right() + 8.0,
                y - 2.0,
                Align::Left,
                pal.label,
                1.0,
                &if db > -90.0 {
                    format!("{db:.1} dBFS")
                } else {
                    "-inf".into()
                },
            );
        };
        let (sd, rd) = info
            .as_ref()
            .map(|i| (i.send_db, i.ret_db))
            .unwrap_or((-120.0, -120.0));
        meter(c, y, "SENT", sd);
        y += 18.0;
        meter(c, y, "BACK", rd);
        y += 22.0;
        // What the engine says.
        let rate = st.hw.rate;
        let (line, col) = match info.as_ref() {
            _ if bypass => (
                "BYPASSED: the dry sound plays, nothing is sent".to_string(),
                pal.label,
            ),
            None => ("Waiting for the engine ...".to_string(), pal.label),
            Some(i) if !i.muted.is_empty() => (
                format!("MUTED: {}. Fix it, then REARM.", i.muted),
                Rgb(222, 84, 72),
            ),
            Some(i) if !i.why.is_empty() => (format!("OFF: {}", i.why), Rgb(222, 84, 72)),
            Some(i) if i.pinging => ("PING: listening for the clicks ...".to_string(), pal.accent),
            Some(i) if i.stale => (
                format!(
                    "PING AGAIN: the device, rate or buffer changed; the device's {} is used",
                    frames_ms(i.latency, rate)
                ),
                pal.accent,
            ),
            Some(i) if !i.pinged => (
                format!(
                    "NOT PINGED: the device's round trip ({}) is used; PING measures this gear",
                    frames_ms(i.latency, rate)
                ),
                pal.accent,
            ),
            Some(i) => (
                format!(
                    "ON: round trip {} (compensated)",
                    frames_ms(i.latency, rate)
                ),
                Rgb(96, 186, 112),
            ),
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w, 16.0),
            Face::Sans,
            10.0,
            Align::Left,
            col,
            1.0,
            &line,
        );
        y += 26.0;
        let muted = info.as_ref().is_some_and(|i| !i.muted.is_empty());
        let busy = st.hw.live.is_some() || st.hw.capture.is_some();
        self.btn(
            c,
            R::new(b.x, y, 96.0, 28.0),
            pal,
            "PING  (P)",
            !muted && !busy,
            Hit::HwI(HHit::Ping),
        );
        self.btn(
            c,
            R::new(b.x + 102.0, y, 80.0, 28.0),
            pal,
            "REARM",
            muted,
            Hit::HwI(HHit::Rearm),
        );
        if info.as_ref().is_some_and(|i| i.track != 0) {
            self.btn(
                c,
                R::new(b.x + 188.0, y, 96.0, 28.0),
                pal,
                "PRINT",
                false,
                Hit::HwI(HHit::Print),
            );
        }
        self.btn(
            c,
            R::new(b.x + 290.0, y, 96.0, 28.0),
            pal,
            "CAPTURE",
            false,
            Hit::HwI(HHit::Capture),
        );
        y += 36.0;
        let job = st
            .hw
            .live
            .as_ref()
            .map(|(w, f)| (w.clone(), *f))
            .or_else(|| {
                st.hw
                    .capture
                    .as_ref()
                    .map(|(n, f)| (format!("CAPTURE {n}"), *f))
            });
        if let Some((what, f)) = job {
            let r = R::new(b.x, y, 226.0, 10.0);
            c.rrect(r, 2.0, pal.inset, 1.0);
            c.rrect(R::new(r.x, r.y, r.w * f, r.h), 2.0, pal.accent, 0.9);
            c.text(
                Face::Sans,
                9.5,
                r.right() + 8.0,
                y - 1.0,
                Align::Left,
                pal.text,
                1.0,
                &format!("{what} {:.0} % (real time)", f * 100.0),
            );
            self.btn(
                c,
                R::new(b.x + 400.0, y - 8.0, 120.0, 24.0),
                pal,
                "CANCEL  (Esc)",
                false,
                Hit::HwI(HHit::Cancel),
            );
            y += 22.0;
        } else if !st.hw.capture_done.is_empty() {
            w::text_in(
                c,
                R::new(b.x, y, b.w, 16.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.label,
                1.0,
                &st.hw.capture_done,
            );
            y += 22.0;
        }
        let help = [
            "PING plays clicks out and finds the round trip to the sample; the tracks stay lined up.",
            "PRINT records the track through the gear in real time to a new audio track, then",
            "bypasses the insert. An export with a hardware insert on runs in real time too.",
            "CAPTURE plays the NAM training signal through the gear (48 kHz, PING it first) and",
            "writes input.wav and output.wav to Music/NIRUDAW/captures for tools/nam-train.sh.",
            "The safety mutes the insert when the return stays above +6 dBFS, keeps rising on",
            "its own (feedback) or clips the input.",
        ];
        for l in help {
            if y + 14.0 > b.bottom() {
                break;
            }
            c.text(Face::Sans, 9.0, b.x, y, Align::Left, pal.label, 1.0, l);
            y += 13.0;
        }
    }

    /// The panel's clicks.
    pub(super) fn hw_hit(
        &mut self,
        h: HHit,
        slot: u32,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) {
        let send =
            |out: &mut Vec<PanelOut>, cmd: HwCmd| out.push(PanelOut::Send(ToEngine::Hw { cmd }));
        let Some(mut ins) = Self::hw_insert(slot, ctx) else {
            return;
        };
        let (outs, inputs) = super::loopback_page::channels(st);
        let step = if ins.stereo { 2 } else { 1 };
        let wrap = |v: u32, d: i32, n: u32| -> u32 {
            let n = n.max(step);
            let last = n - step;
            let v = v as i64 + d as i64 * step as i64;
            if v < 0 {
                last
            } else if v as u32 > last {
                0
            } else {
                v as u32
            }
        };
        match h {
            HHit::Out(d) => ins.out = wrap(ins.out, d, outs),
            HHit::In(d) => ins.input = wrap(ins.input, d, inputs),
            HHit::Stereo => {
                ins.stereo = !ins.stereo;
                if ins.stereo {
                    ins.out -= ins.out % 2;
                    ins.input -= ins.input % 2;
                }
            }
            HHit::Send(d) => ins.send_db = (ins.send_db + d).clamp(SEND_RANGE.0, SEND_RANGE.1),
            HHit::Ret(d) => {
                ins.return_db = (ins.return_db + d).clamp(RETURN_RANGE.0, RETURN_RANGE.1)
            }
            HHit::Mix(d) => ins.mix = ((ins.mix + d) * 20.0).round().clamp(0.0, 20.0) / 20.0,
            HHit::Flip => ins.flip = !ins.flip,
            HHit::Ping => return send(out, HwCmd::Ping { slot }),
            HHit::Rearm => return send(out, HwCmd::Rearm { slot }),
            HHit::Print => return send(out, HwCmd::Print { slot }),
            HHit::Cancel => return send(out, HwCmd::Cancel),
            HHit::Capture => {
                let name = self.hw_name.text().trim().to_string();
                return send(out, HwCmd::Capture { slot, name });
            }
        }
        // A new route is a new round trip: the ping is for the old one.
        let old = Self::hw_insert(slot, ctx).unwrap_or_default();
        if (old.out, old.input, old.stereo) != (ins.out, ins.input, ins.stereo) {
            ins.ping = None;
        }
        out.push(PanelOut::Op(Op::SetSlotState {
            id: slot,
            state: ins.clamped().to_state(),
        }));
    }

    /// Enter keeps the name typed.
    pub(super) fn hw_commit_name(&mut self, slot: u32, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let Some(mut ins) = Self::hw_insert(slot, ctx) else {
            return;
        };
        let name = self.hw_name.text().trim().to_string();
        self.focus = None;
        if name != ins.name {
            ins.name = name;
            out.push(PanelOut::Op(Op::SetSlotState {
                id: slot,
                state: ins.clamped().to_state(),
            }));
        }
    }

    /// The panel's keys: P pings, Escape cancels a real-time job first.
    pub(super) fn hw_key(
        &mut self,
        k: &KeyEvent,
        slot: u32,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        if self.focus == Some(Field::HwName) {
            return match k.key {
                Some(Key::Enter) => {
                    self.hw_commit_name(slot, ctx, out);
                    true
                }
                Some(Key::Escape) => {
                    self.hw_prefill = true;
                    self.focus = None;
                    true
                }
                _ => false,
            };
        }
        let busy = st.hw.live.is_some() || st.hw.capture.is_some();
        match k.key {
            Some(Key::Escape) if busy => {
                self.hw_hit(HHit::Cancel, slot, st, ctx, out);
                true
            }
            _ if !k.ctrl
                && !k.alt
                && k.text
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("p")) =>
            {
                self.hw_hit(HHit::Ping, slot, st, ctx, out);
                true
            }
            _ => false,
        }
    }
}
