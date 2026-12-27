//! Settings > DEVICE > LOOPBACK TEST and the REAMP panel (1.5.0): the
//! guided cable test (`crate::loopback`) and a reamp track for a DI.
use super::*;
use crate::loopback::Verdict;

fn verdict_color(v: Verdict, pal: &Palette) -> Rgb {
    match v {
        Verdict::Pass => Rgb(96, 186, 112),
        Verdict::Fail => Rgb(222, 84, 72),
        Verdict::Warn => pal.accent,
        Verdict::Skip => pal.label,
    }
}

fn frames_ms(f: u32, rate: u32) -> String {
    format!(
        "{f} frames ({:.2} ms)",
        f as f64 * 1000.0 / rate.max(1) as f64
    )
}

/// The device's (outputs, inputs) as the panel knows them.
pub(super) fn channels(st: &EngineState) -> (u32, u32) {
    let d = st.devices.as_ref().and_then(|d| d.1.as_ref());
    (
        d.map(|d| d.outputs).unwrap_or(2).max(1),
        d.map(|d| d.inputs).unwrap_or(2).max(1),
    )
}

impl Panels {
    /// The loopback test page (was the latency page before 1.5.0).
    pub(super) fn draw_loopback(
        &mut self,
        c: &mut Canvas,
        b: R,
        mut y: f32,
        st: &EngineState,
        pal: &Palette,
    ) {
        self.btn(
            c,
            R::new(b.x, y, 80.0, 22.0),
            pal,
            "< BACK",
            false,
            Hit::Back,
        );
        y += 32.0;
        let lb = st.loopback.clone().unwrap_or_default();
        let (outs, ins) = channels(st);
        self.lat_out %= outs;
        self.lat_in %= ins;
        let second = self
            .lb_second
            .filter(|_| self.lat_out + 1 < outs && self.lat_in + 1 < ins);
        Self::section(
            c,
            b.x,
            y,
            pal,
            "Loopback test: a cable from an output to an input",
        );
        y += 16.0;
        let o = self.lat_out + 1;
        let i = self.lat_in + 1;
        let lines = [
            format!(
                "1. Connect OUTPUT {o} to INPUT {i} with a cable. A second cable from OUTPUT {}",
                o + 1
            ),
            format!(
                "   to INPUT {} also checks grouped tracks (SECOND OFF with one cable).",
                i + 1
            ),
            "2. Turn the monitors down: the test plays clicks and noise on that output."
                .to_string(),
            format!("3. TONE plays a tone on OUTPUT {o}: set the input gain so INPUT {i} shows"),
            "   about -12 dB on its meter, then stop the tone.".to_string(),
            "4. RUN THE TEST: about half a minute; the device is the test's meanwhile.".to_string(),
        ];
        for line in &lines {
            c.text(Face::Sans, 10.0, b.x, y, Align::Left, pal.text, 1.0, line);
            y += 15.0;
        }
        y += 8.0;
        let label = |c: &mut Canvas, x: f32, y: f32, t: &str| {
            c.text(Face::Sans, 10.0, x, y + 5.0, Align::Left, pal.label, 1.0, t);
        };
        label(c, b.x, y, "OUTPUT");
        self.btn(
            c,
            R::new(b.x + 62.0, y, 50.0, 24.0),
            pal,
            &format!("{o}"),
            false,
            Hit::LatOut,
        );
        label(c, b.x + 124.0, y, "INPUT");
        self.btn(
            c,
            R::new(b.x + 176.0, y, 50.0, 24.0),
            pal,
            &format!("{i}"),
            false,
            Hit::LatIn,
        );
        label(c, b.x + 238.0, y, "SECOND");
        let sl = match second {
            Some(_) => format!("{} > {}", o + 1, i + 1),
            None => "OFF".into(),
        };
        self.btn(
            c,
            R::new(b.x + 300.0, y, 70.0, 24.0),
            pal,
            &sl,
            false,
            Hit::LbSecond,
        );
        let tone_on = st.test.as_ref().and_then(|t| t.tone) == Some(self.lat_out);
        self.btn(
            c,
            R::new(b.x + 382.0, y, 64.0, 24.0),
            pal,
            "TONE",
            tone_on,
            Hit::Tone(if tone_on { None } else { Some(self.lat_out) }),
        );
        // The chosen input's meter.
        let v = st
            .test
            .as_ref()
            .and_then(|t| t.inputs.get(self.lat_in as usize).copied())
            .unwrap_or(0.0);
        if b.x + 470.0 < b.right() {
            w::meter(c, R::new(b.x + 458.0, y - 4.0, 10.0, 32.0), &[v], &[], pal);
        }
        y += 36.0;
        if lb.running {
            let step = if lb.step.is_empty() {
                "starting"
            } else {
                lb.step.as_str()
            };
            c.text(
                Face::Sans,
                11.0,
                b.x,
                y + 6.0,
                Align::Left,
                pal.accent,
                1.0,
                &format!("RUNNING: {step} ..."),
            );
            y += 30.0;
        } else {
            self.btn(
                c,
                R::new(b.x, y, 150.0, 28.0),
                pal,
                "RUN THE TEST",
                true,
                Hit::LbRun,
            );
            self.btn(
                c,
                R::new(b.x + 158.0, y, 190.0, 28.0),
                pal,
                "MEASURE THE ROUND TRIP ONLY",
                false,
                Hit::Measure,
            );
            y += 38.0;
        }
        let stored = match lb.stored {
            Some(f) => format!("Stored round trip: {}", frames_ms(f, lb.rate)),
            None => "No round trip stored for this device yet: recordings are not moved.".into(),
        };
        c.text(
            Face::Sans,
            10.0,
            b.x,
            y,
            Align::Left,
            pal.label,
            1.0,
            &stored,
        );
        y += 22.0;
        let Some(r) = lb.report.as_ref() else {
            return;
        };
        Self::section(
            c,
            b.x,
            y,
            pal,
            &format!(
                "Last test {} on {}: {}",
                r.when,
                r.device,
                if r.pass { "PASS" } else { "FAIL" }
            ),
        );
        y += 16.0;
        if !r.error.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                verdict_color(Verdict::Fail, pal),
                1.0,
                &r.error,
            );
            y += 16.0;
        }
        for k in &r.checks {
            if y + 30.0 > b.bottom() {
                break;
            }
            let col = verdict_color(k.verdict, pal);
            let chip = R::new(b.x, y - 2.0, 40.0, 15.0);
            c.rect(chip, col, 0.85);
            c.text(
                Face::Sans,
                8.5,
                chip.x + chip.w / 2.0,
                y,
                Align::Center,
                Rgb::BLACK,
                1.0,
                k.verdict.word(),
            );
            c.text(
                Face::Sans,
                9.5,
                b.x + 48.0,
                y,
                Align::Left,
                pal.text,
                1.0,
                &k.name,
            );
            c.text(
                Face::Sans,
                9.5,
                b.x + 180.0,
                y,
                Align::Left,
                pal.text,
                1.0,
                &k.value,
            );
            y += 14.0;
            if !k.note.is_empty() {
                c.text(
                    Face::Sans,
                    8.5,
                    b.x + 48.0,
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    &k.note,
                );
                y += 13.0;
            }
            y += 3.0;
        }
        if let Some(f) = r.files.first() {
            if y + 14.0 < b.bottom() {
                c.text(
                    Face::Sans,
                    8.5,
                    b.x,
                    y,
                    Align::Left,
                    pal.label,
                    1.0,
                    &format!("Saved: {f}"),
                );
                y += 18.0;
            }
        }
        if let Some(l) = r
            .latency
            .filter(|l| Some(*l) != lb.stored && r.error.is_empty())
        {
            if y + 26.0 < b.bottom() {
                self.btn(
                    c,
                    R::new(b.x, y, 300.0, 24.0),
                    pal,
                    &format!("USE THIS ROUND TRIP ({l} FRAMES)"),
                    true,
                    Hit::LbUse(l),
                );
            }
        }
    }

    /// The REAMP panel for DI track `track`.
    pub(super) fn draw_reamp(
        &mut self,
        c: &mut Canvas,
        b: R,
        track: u32,
        st: &EngineState,
        ctx: &Ctx,
    ) {
        let pal = ctx.pal;
        let mut y = b.y;
        let Some(t) = ctx.project.track(track) else {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "The track is gone.",
            );
            return;
        };
        let name = w::track_name(t);
        let (outs, ins) = channels(st);
        self.reamp_out %= outs;
        self.reamp_in %= ins;
        let (o, i) = (self.reamp_out + 1, self.reamp_in + 1);
        Self::section(
            c,
            b.x,
            y,
            pal,
            &format!("Reamp {name}: the DI out, the amp back in"),
        );
        y += 16.0;
        let lines = [
            format!("1. Connect OUTPUT {o} to the reamp box (or the amp's input) and the amp's"),
            format!("   microphone (or the reamp box's return) to INPUT {i}."),
            format!("2. MAKE THE REAMP TRACK: a new track below {name}, in an edit group with"),
            "   it, recording that input, armed.".into(),
            format!("3. Press REC: {name} plays out on OUTPUT {o} (only the DI, before its"),
            format!("   effects and fader) and INPUT {i} records, lined up by the round trip."),
            "   Record again for another take; a punch range works as on any track.".into(),
            format!("Mute {name} to hear only the amp while it records."),
        ];
        for line in &lines {
            c.text(Face::Sans, 10.0, b.x, y, Align::Left, pal.text, 1.0, line);
            y += 15.0;
        }
        y += 8.0;
        let label = |c: &mut Canvas, x: f32, y: f32, s: &str| {
            c.text(Face::Sans, 10.0, x, y + 5.0, Align::Left, pal.label, 1.0, s);
        };
        label(c, b.x, y, "OUTPUT");
        self.btn(
            c,
            R::new(b.x + 62.0, y, 50.0, 24.0),
            pal,
            &format!("{o}"),
            false,
            Hit::ReampOut,
        );
        label(c, b.x + 124.0, y, "INPUT");
        self.btn(
            c,
            R::new(b.x + 176.0, y, 50.0, 24.0),
            pal,
            &format!("{i}"),
            false,
            Hit::ReampIn,
        );
        y += 34.0;
        let lb = st.loopback.clone().unwrap_or_default();
        let (line, col) = match lb.stored {
            Some(f) => (
                format!("Round trip measured: {} (the return moves by it)", frames_ms(f, lb.rate)),
                pal.label,
            ),
            None => (
                "No round trip measured yet: run the LOOPBACK TEST first, or the return lands late."
                    .to_string(),
                pal.accent,
            ),
        };
        c.text(Face::Sans, 10.0, b.x, y, Align::Left, col, 1.0, &line);
        y += 20.0;
        if t.kind == TrackKind::Audio {
            self.btn(
                c,
                R::new(b.x, y, 200.0, 28.0),
                pal,
                "MAKE THE REAMP TRACK",
                true,
                Hit::ReampMake(track),
            );
        }
        self.btn(
            c,
            R::new(b.x + 208.0, y, 160.0, 28.0),
            pal,
            "LOOPBACK TEST >",
            false,
            Hit::ReampTest,
        );
    }

    /// The page's clicks (`activate`); true when taken.
    pub(super) fn loopback_hit(
        &mut self,
        h: Hit,
        st: &EngineState,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        let send = |out: &mut Vec<PanelOut>, m: ToEngine| out.push(PanelOut::Send(m));
        let (outs, ins) = channels(st);
        match h {
            Hit::LbSecond => {
                self.lb_second = if self.lb_second.is_some() {
                    None
                } else {
                    Some(())
                };
            }
            Hit::LbRun => {
                let second = self
                    .lb_second
                    .filter(|_| self.lat_out + 1 < outs && self.lat_in + 1 < ins)
                    .map(|_| (self.lat_out + 1, self.lat_in + 1));
                send(
                    out,
                    ToEngine::TestTone {
                        out: None,
                        level_db: self.tone_db,
                    },
                );
                send(
                    out,
                    ToEngine::Loopback {
                        cmd: LoopbackCmd::Run {
                            out: self.lat_out,
                            input: self.lat_in,
                            second,
                        },
                    },
                );
            }
            Hit::LbUse(frames) => send(
                out,
                ToEngine::Loopback {
                    cmd: LoopbackCmd::UseLatency { frames },
                },
            ),
            Hit::ReampOut => self.reamp_out = (self.reamp_out + 1) % outs,
            Hit::ReampIn => self.reamp_in = (self.reamp_in + 1) % ins,
            Hit::ReampMake(di) => {
                send(
                    out,
                    ToEngine::Reamp {
                        di,
                        out: self.reamp_out as u16,
                        input: self.reamp_in as u16,
                    },
                );
                self.close();
            }
            Hit::ReampTest => {
                self.lat_out = self.reamp_out;
                self.lat_in = self.reamp_in;
                for m in self.show(PanelKind::Settings, false) {
                    send(out, m);
                }
                self.open_loopback(out);
            }
            _ => return false,
        }
        true
    }

    /// Settings > DEVICE > LOOPBACK TEST, with the input meters on.
    pub(super) fn open_loopback(&mut self, out: &mut Vec<PanelOut>) {
        self.tab = 0;
        self.latency_page = true;
        out.push(PanelOut::Send(ToEngine::Test { on: true }));
        out.push(PanelOut::Send(ToEngine::Loopback {
            cmd: LoopbackCmd::Info,
        }));
    }

    /// The loopback page is left: its tone and meters stop (unless the
    /// TEST page that opened it still wants them).
    pub(super) fn close_loopback(&mut self) {
        self.latency_page = false;
        if !self.test_page {
            self.sends.push(ToEngine::TestTone {
                out: None,
                level_db: self.tone_db,
            });
            self.sends.push(ToEngine::Test { on: false });
        }
    }

    /// The device's state for the reamp panel.
    pub(super) fn reamp_asks() -> Vec<ToEngine> {
        vec![
            ToEngine::Devices,
            ToEngine::Loopback {
                cmd: LoopbackCmd::Info,
            },
        ]
    }
}
