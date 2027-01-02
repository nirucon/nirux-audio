//! 1.20 refs: the COMPARE panel. The reference's own overview (drag on
//! it to loop a part of it: a chorus against your chorus), the spectrum
//! of the mix and of the reference over each other, and width and
//! dynamics side by side. The numbers come from the engine
//! (`FromEngine::Compare`) while the panel is open; the mix is measured
//! from a tap of the master, off the audio thread.
use super::*;
use crate::ipc::RefCmd;
use crate::refs::{self, Side};

/// What a click in the panel is.
#[derive(Clone, Debug, PartialEq)]
pub enum CHit {
    /// Hear slot n (the chips over the overview).
    Slot(u8),
    Listen(bool),
    /// The overview: a drag sets the loop region.
    Song,
    WholeSong,
    ResetMix,
}

/// A row of the table: its label, the value of a side, the unit.
type Row = (&'static str, fn(&Side) -> f32, &'static str);

/// The dB range the spectrum shows (from the loudest band down).
const SPAN_DB: f32 = 48.0;

/// The mix's and the reference's colours.
fn mix_col(pal: &Palette) -> Rgb {
    pal.accent
}

fn ref_col() -> Rgb {
    Rgb(120, 180, 230)
}

/// x of frequency `hz` in a graph from `x` to `x + w` (20 Hz to 20 kHz).
pub fn freq_x(hz: f32, x: f32, w: f32) -> f32 {
    x + w * ((hz.max(20.0) / 20.0).log10() / 3.0).clamp(0.0, 1.0)
}

/// The seconds of the song at `x` in the overview `r`.
pub fn song_at(r: R, secs: f64, x: f32) -> f64 {
    (((x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0) as f64) * secs
}

/// The loop region a drag from `x0` to `x1` in the overview sets (None:
/// too short, a click).
pub fn drag_region(r: R, secs: f64, x0: f32, x1: f32) -> Option<[f64; 2]> {
    refs::clean_region(Some([song_at(r, secs, x0), song_at(r, secs, x1)]))
}

/// What asking and closing the panel sends.
pub(super) fn compare_asks() -> Vec<ToEngine> {
    vec![ToEngine::RefCmd {
        cmd: RefCmd::Compare { on: true },
    }]
}

pub(super) fn compare_close() -> ToEngine {
    ToEngine::RefCmd {
        cmd: RefCmd::Compare { on: false },
    }
}

/// A few words about the difference (mix minus reference).
pub fn words(m: &Side, r: &Side) -> Vec<String> {
    let mut v = Vec::new();
    let (am, ar) = refs::aligned(&m.bands, &r.bands);
    let band = |lo: f32, hi: f32| -> f32 {
        let ks: Vec<usize> = (0..am.len().min(ar.len()))
            .filter(|&k| (lo..hi).contains(&refs::band_hz(k)))
            .collect();
        if ks.is_empty() {
            return 0.0;
        }
        ks.iter().map(|&k| am[k] - ar[k]).sum::<f32>() / ks.len() as f32
    };
    for (name, lo, hi) in [
        ("lows (under 150 Hz)", 20.0, 150.0),
        ("low middle (150 to 500 Hz)", 150.0, 500.0),
        ("presence (2 to 5 kHz)", 2000.0, 5000.0),
        ("air (over 8 kHz)", 8000.0, 20_000.0),
    ] {
        let d = band(lo, hi);
        if d.abs() >= 2.0 {
            v.push(format!(
                "The mix has {:.0} dB {} {name}",
                d.abs(),
                if d > 0.0 { "more" } else { "less" }
            ));
        }
    }
    if (m.width - r.width).abs() >= 8.0 {
        v.push(format!(
            "The mix is {} ({:.0} % against {:.0} %)",
            if m.width > r.width {
                "wider"
            } else {
                "narrower"
            },
            m.width,
            r.width
        ));
    }
    if (m.crest - r.crest).abs() >= 2.0 {
        v.push(format!(
            "The mix is {} ({:.1} dB crest against {:.1})",
            if m.crest > r.crest {
                "more open in its peaks"
            } else {
                "more squashed"
            },
            m.crest,
            r.crest
        ));
    }
    if v.is_empty() {
        v.push("Close: within 2 dB per region, width and crest alike".into());
    }
    v
}

impl Panels {
    pub(super) fn draw_compare(&mut self, c: &mut Canvas, b: R, st: &EngineState, ctx: &Ctx) {
        let pal = ctx.pal;
        let rs = ctx.status.reference.clone();
        let data = st.compare.clone().unwrap_or_default();
        let mut y = b.y;
        // The slots and A/B.
        let slots = rs.as_ref().map(|r| r.slots.clone()).unwrap_or_default();
        let on = rs.as_ref().is_some_and(|r| r.on);
        let active = rs.as_ref().map(|r| r.slot).unwrap_or(0);
        let mut x = b.x;
        for (k, s) in slots.iter().enumerate() {
            let r = R::new(x, y, 34.0, 24.0);
            w::button(c, r, pal, &format!("{}", k + 1), false, k as u8 == active);
            if s.error.is_some() {
                c.rect(
                    R::new(r.x, r.bottom() - 2.0, r.w, 2.0),
                    Rgb(222, 44, 36),
                    1.0,
                );
            }
            self.hit(r, Hit::Cmp(CHit::Slot(k as u8)));
            x += 38.0;
        }
        let lr = R::new(x + 6.0, y, 120.0, 24.0);
        self.btn(
            c,
            lr,
            pal,
            if on { "HEARING REF" } else { "HEAR REF" },
            on,
            Hit::Cmp(CHit::Listen(!on)),
        );
        self.btn(
            c,
            R::new(b.right() - 96.0, y, 96.0, 24.0),
            pal,
            "RESET MIX",
            false,
            Hit::Cmp(CHit::ResetMix),
        );
        y += 32.0;
        // The reference's overview and its loop region.
        let name = if data.name.is_empty() {
            rs.as_ref().map(|r| r.name.clone()).unwrap_or_default()
        } else {
            data.name.clone()
        };
        let head = match data.region {
            Some([a, z]) => format!(
                "{}: LOOP {} TO {}",
                name.to_uppercase(),
                super::super::refs_ui::clock(a),
                super::super::refs_ui::clock(z)
            ),
            None => format!(
                "{}: THE WHOLE SONG, AT THE SONG POSITION",
                name.to_uppercase()
            ),
        };
        Self::section(c, b.x, y, pal, &head);
        y += 16.0;
        let ov = R::new(b.x, y, b.w, 46.0);
        c.rect(ov, pal.inset, 1.0);
        let n = data.overview.len().max(1);
        let cw = ov.w / n as f32;
        for (i, v) in data.overview.iter().enumerate() {
            let h = (*v as f32 / 255.0) * (ov.h - 4.0);
            c.rect(
                R::new(
                    ov.x + i as f32 * cw,
                    ov.cy() - h * 0.5,
                    cw.max(1.0),
                    h.max(1.0),
                ),
                pal.label,
                0.8,
            );
        }
        let secs = data.secs.max(0.001);
        let sx = |s: f64| ov.x + ov.w * (s / secs).clamp(0.0, 1.0) as f32;
        let sel = match self.cmp_drag {
            Some((_, x0, x1)) => Some((x0.min(x1), x0.max(x1))),
            None => data.region.map(|[a, z]| (sx(a), sx(z))),
        };
        if let Some((a, z)) = sel {
            c.rect(R::new(a, ov.y, (z - a).max(1.0), ov.h), ref_col(), 0.28);
            c.rect(R::new(a, ov.y, 1.0, ov.h), ref_col(), 1.0);
            c.rect(R::new(z - 1.0, ov.y, 1.0, ov.h), ref_col(), 1.0);
        }
        if let Some(at) = data.at {
            c.rect(R::new(sx(at), ov.y, 1.5, ov.h), pal.text, 1.0);
        }
        self.hit(ov, Hit::Cmp(CHit::Song));
        y += ov.h + 4.0;
        c.text(
            Face::Sans,
            9.0,
            b.x,
            y + 2.0,
            Align::Left,
            pal.label,
            1.0,
            "Drag on the song to loop a part of it: it plays from the part's start where your song starts.",
        );
        self.btn(
            c,
            R::new(b.right() - 96.0, y, 96.0, 20.0),
            pal,
            "WHOLE SONG",
            false,
            Hit::Cmp(CHit::WholeSong),
        );
        y += 28.0;
        // The spectra over each other.
        Self::section(
            c,
            b.x,
            y,
            pal,
            "SPECTRUM (1/6 OCTAVE, SMOOTHED; THE REFERENCE AT THE MIX'S LEVEL)",
        );
        y += 16.0;
        let g = R::new(b.x, y, b.w, (b.h * 0.36).clamp(120.0, 240.0));
        c.rect(g, pal.inset, 1.0);
        for hz in [
            50.0f32, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0,
        ] {
            let x = freq_x(hz, g.x, g.w);
            c.rect(R::new(x, g.y, 1.0, g.h), pal.label, 0.18);
            let t = if hz >= 1000.0 {
                format!("{}k", hz / 1000.0)
            } else {
                format!("{hz}")
            };
            c.text(
                Face::Sans,
                8.0,
                x + 2.0,
                g.bottom() - 11.0,
                Align::Left,
                pal.label,
                0.8,
                &t,
            );
        }
        let (m, r) = match (&data.mix, &data.reference) {
            (Some(m), Some(r)) => {
                let (a, z) = refs::aligned(&m.bands, &r.bands);
                (Some(a), Some(z))
            }
            (Some(m), None) => (Some(refs::smooth(&m.bands)), None),
            (None, Some(r)) => (None, Some(refs::smooth(&r.bands))),
            _ => (None, None),
        };
        let top = m
            .iter()
            .chain(r.iter())
            .flat_map(|v| v.iter().copied())
            .filter(|v| *v > -119.0)
            .fold(f32::MIN, f32::max);
        let top = if top == f32::MIN { 0.0 } else { top + 3.0 };
        for (i, db) in [0.0f32, -12.0, -24.0, -36.0].iter().enumerate() {
            let yy = g.y + g.h * (-db / SPAN_DB);
            c.rect(
                R::new(g.x, yy, g.w, 1.0),
                pal.label,
                if i == 0 { 0.0 } else { 0.14 },
            );
        }
        let curve = |c: &mut Canvas, v: &[f32], col: Rgb| {
            let pts: Vec<(f32, f32)> = v
                .iter()
                .enumerate()
                .filter(|(_, d)| **d > -119.0)
                .map(|(k, d)| {
                    let x = freq_x(refs::band_hz(k), g.x, g.w);
                    let yy = g.y + g.h * ((top - d) / SPAN_DB).clamp(0.0, 1.0);
                    (x, yy)
                })
                .collect();
            if pts.len() > 1 {
                c.polyline(&pts, col, 0.95, 1.8);
            }
        };
        if let Some(r) = &r {
            curve(c, r, ref_col());
        }
        if let Some(m) = &m {
            curve(c, m, mix_col(pal));
        }
        // The legend.
        let ly = g.y + 4.0;
        c.rect(
            R::new(g.right() - 150.0, ly + 4.0, 14.0, 2.0),
            mix_col(pal),
            1.0,
        );
        c.text(
            Face::Sans,
            9.0,
            g.right() - 132.0,
            ly,
            Align::Left,
            pal.text,
            1.0,
            "MIX",
        );
        c.rect(
            R::new(g.right() - 90.0, ly + 4.0, 14.0, 2.0),
            ref_col(),
            1.0,
        );
        c.text(
            Face::Sans,
            9.0,
            g.right() - 72.0,
            ly,
            Align::Left,
            pal.text,
            1.0,
            "REFERENCE",
        );
        if m.is_none() {
            c.text(
                Face::Sans,
                10.0,
                g.cx(),
                g.cy() - 6.0,
                Align::Center,
                pal.label,
                1.0,
                "Play the song: the mix is measured from where play starts",
            );
        }
        y += g.h + 10.0;
        // Width and dynamics side by side.
        Self::section(c, b.x, y, pal, "WIDTH AND DYNAMICS");
        y += 18.0;
        let col_m = b.x + b.w * 0.5;
        let col_r = b.x + b.w * 0.78;
        c.text(
            Face::Sans,
            9.0,
            col_m,
            y,
            Align::Right,
            mix_col(pal),
            1.0,
            "MIX",
        );
        c.text(
            Face::Sans,
            9.0,
            col_r,
            y,
            Align::Right,
            ref_col(),
            1.0,
            "REFERENCE",
        );
        y += 15.0;
        let f = |s: &Option<Side>, g: fn(&Side) -> f32, unit: &str| match s {
            Some(s) if s.secs > 0.0 => format!("{:.1} {unit}", g(s)),
            _ => "-".to_string(),
        };
        let rows: [Row; 6] = [
            ("WIDTH (SIDE SHARE)", |s| s.width, "%"),
            ("WIDTH UNDER 150 HZ", |s| s.low_width, "%"),
            ("CORRELATION", |s| s.correlation, ""),
            ("CREST (PEAK TO RMS)", |s| s.crest, "dB"),
            ("LOUDNESS RANGE", |s| s.lra, "LU"),
            ("LOUDNESS (HEARD MATCHED)", |s| s.lufs, "LUFS"),
        ];
        for (label, g, unit) in rows {
            c.text(Face::Sans, 10.0, b.x, y, Align::Left, pal.text, 1.0, label);
            c.text(
                Face::Sans,
                10.0,
                col_m,
                y,
                Align::Right,
                pal.text,
                1.0,
                &f(&data.mix, g, unit),
            );
            c.text(
                Face::Sans,
                10.0,
                col_r,
                y,
                Align::Right,
                pal.text,
                1.0,
                &f(&data.reference, g, unit),
            );
            y += 15.0;
        }
        y += 6.0;
        let said = match (&data.mix, &data.reference) {
            (Some(m), Some(r)) if m.secs > 2.0 => words(m, r),
            _ if data.measuring => vec!["Measuring the reference ...".into()],
            _ => vec![],
        };
        for l in said {
            if y > b.bottom() - 12.0 {
                break;
            }
            c.text(Face::Sans, 10.0, b.x, y, Align::Left, pal.label, 1.0, &l);
            y += 14.0;
        }
    }

    /// COMPARE's clicks; true when taken.
    pub(super) fn compare_hit(
        &mut self,
        h: &Hit,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        let Hit::Cmp(h) = h else { return false };
        let slot = ctx.status.reference.as_ref().map(|r| r.slot).unwrap_or(0);
        let _ = st;
        let m = match h {
            CHit::Slot(k) => ToEngine::RefCmd {
                cmd: RefCmd::Slot { slot: *k },
            },
            CHit::Listen(on) => ToEngine::RefListen { on: *on },
            CHit::WholeSong => ToEngine::RefCmd {
                cmd: RefCmd::Region { slot, region: None },
            },
            CHit::ResetMix => ToEngine::RefCmd {
                cmd: RefCmd::CompareReset,
            },
            CHit::Song => return true,
        };
        out.push(PanelOut::Send(m));
        true
    }

    /// A press on the overview starts a loop region drag.
    pub(super) fn compare_press(&mut self, r: R, x: f32) {
        self.cmp_drag = Some((r, x, x));
    }

    pub(super) fn compare_drag(&mut self, x: f32) -> bool {
        match self.cmp_drag.as_mut() {
            Some((r, _, x1)) => {
                *x1 = x.clamp(r.x, r.right());
                true
            }
            None => false,
        }
    }

    /// The drag let go: the region it made (a click alone makes none).
    pub(super) fn compare_release(
        &mut self,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        let Some((r, x0, x1)) = self.cmp_drag.take() else {
            return false;
        };
        let secs = st.compare.as_ref().map(|d| d.secs).unwrap_or(0.0);
        let slot = ctx.status.reference.as_ref().map(|r| r.slot).unwrap_or(0);
        if let Some(region) = drag_region(r, secs, x0, x1).filter(|_| (x1 - x0).abs() >= 4.0) {
            out.push(PanelOut::Send(ToEngine::RefCmd {
                cmd: RefCmd::Region {
                    slot,
                    region: Some(region),
                },
            }));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_on_the_overview_is_a_region_in_seconds() {
        let r = R::new(100.0, 0.0, 400.0, 40.0);
        assert_eq!(drag_region(r, 200.0, 300.0, 200.0), Some([50.0, 100.0]));
        assert_eq!(drag_region(r, 200.0, 50.0, 700.0), Some([0.0, 200.0]));
        assert_eq!(drag_region(r, 200.0, 200.0, 200.5), None);
        assert!((freq_x(20.0, 0.0, 300.0) - 0.0).abs() < 1e-3);
        assert!((freq_x(20_000.0, 0.0, 300.0) - 300.0).abs() < 1e-3);
        assert!((freq_x(632.5, 0.0, 300.0) - 150.0).abs() < 0.5);
    }

    #[test]
    fn the_words_name_what_differs() {
        let bands = |f: &dyn Fn(f32) -> f32| -> Vec<f32> {
            (0..refs::BANDS).map(|k| f(refs::band_hz(k))).collect()
        };
        let flat = Side {
            bands: bands(&|_| -30.0),
            width: 30.0,
            crest: 10.0,
            secs: 10.0,
            ..Side::default()
        };
        let boomy = Side {
            bands: bands(&|hz| if hz < 150.0 { -24.0 } else { -30.0 }),
            width: 12.0,
            crest: 6.0,
            secs: 10.0,
            ..Side::default()
        };
        let w = words(&boomy, &flat).join(" / ");
        assert!(w.contains("more lows"), "{w}");
        assert!(w.contains("narrower"), "{w}");
        assert!(w.contains("more squashed"), "{w}");
        assert!(words(&flat, &flat)[0].starts_with("Close"));
    }

    /// COMPARE on screen (`NIRUDAW_SHOTS=<dir> cargo test compare_shots`
    /// keeps the pictures), Mix with LISTEN on under it, and a drag on
    /// the overview making the loop region.
    #[test]
    fn compare_shots() {
        use crate::ipc::{RefSlotStatus, RefStatus};
        use crate::ui::edit_tests::{demo, tmpdir};
        use crate::ui::mix::MixView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let (w, h) = (1366.0f32, 768.0f32);
        let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
        let dir = tmpdir("compare-shots");
        let to = |n: &str| match &out {
            Some(o) => {
                std::fs::create_dir_all(o).expect("shots dir");
                o.join(n)
            }
            None => dir.join(n),
        };
        let mut fx = demo(&dir);
        fx.st.reference = Some(RefStatus {
            name: "Reference two.flac".into(),
            on: true,
            lufs: -9.5,
            gain_db: -4.1,
            matched: true,
            slot: 1,
            slots: vec![
                RefSlotStatus {
                    name: "Reference one.flac".into(),
                    ready: true,
                    ..Default::default()
                },
                RefSlotStatus {
                    name: "Reference two.flac".into(),
                    ready: true,
                    library: true,
                    region: Some([61.0, 92.0]),
                    ..Default::default()
                },
            ],
        });
        fx.st.monitor.listen = crate::outs::Listen::Mid;
        let bands = |tilt: f32| -> Vec<f32> {
            (0..refs::BANDS)
                .map(|k| -20.0 - tilt * (refs::band_hz(k) / 100.0).log2().abs())
                .collect()
        };
        let side = |tilt: f32, width: f32| Side {
            bands: bands(tilt),
            lufs: -10.0,
            width,
            low_width: width / 4.0,
            correlation: 0.6,
            crest: 8.0 + tilt,
            lra: 5.5,
            secs: 30.0,
        };
        let st = EngineState {
            project: fx.p.clone(),
            compare: Some(CompareData {
                slot: 1,
                name: "Reference two.flac".into(),
                secs: 240.0,
                region: Some([61.0, 92.0]),
                overview: (0..refs::OVERVIEW)
                    .map(|i| (120.0 + 100.0 * ((i as f32) * 0.05).sin()) as u8)
                    .collect(),
                at: Some(70.0),
                mix: Some(side(2.0, 22.0)),
                reference: Some(side(1.2, 34.0)),
                measuring: false,
            }),
            ..Default::default()
        };
        let mut p = Panels::new();
        let asks = p.show(PanelKind::Compare, false);
        assert!(asks.contains(&ToEngine::RefCmd {
            cmd: RefCmd::Compare { on: true }
        }));
        let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        let r = R::new(0.0, 41.0, w, h - 65.0);
        let ctx = fx.ctx();
        let mut mv = MixView::new(Default::default());
        mv.draw(&mut c, r, &ctx);
        let pr = p.rect_at(r, 1.0);
        p.draw(&mut c, pr, &st, &ctx);
        pm.save_png(to("compare-panel.png")).expect("png");
        // A drag over the overview: the loop region in seconds.
        let ov = p
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::Cmp(CHit::Song))
            .map(|(r, _)| *r)
            .expect("the overview");
        let ev = |ev, x: f32| Mouse {
            x,
            y: ov.cy(),
            ev,
            mods: Default::default(),
        };
        let mut o = Vec::new();
        let (x0, x1) = (ov.x + ov.w * 0.25, ov.x + ov.w * 0.5);
        p.mouse(
            &ev(
                MouseEv::Down {
                    button: 1,
                    double: false,
                },
                x0,
            ),
            pr,
            &st,
            &ctx,
            &mut o,
        );
        p.mouse(&ev(MouseEv::Drag, x1), pr, &st, &ctx, &mut o);
        p.mouse(&ev(MouseEv::Up { button: 1 }, x1), pr, &st, &ctx, &mut o);
        let got = o.iter().find_map(|x| match x {
            PanelOut::Send(ToEngine::RefCmd {
                cmd: RefCmd::Region { slot, region },
            }) => Some((*slot, *region)),
            _ => None,
        });
        let (slot, region) = got.expect("a region");
        assert_eq!(slot, 1);
        let [a, z] = region.unwrap();
        assert!((a - 60.0).abs() < 1.0 && (z - 120.0).abs() < 1.0, "{a} {z}");
        // Closing it stops the tap.
        p.close();
        assert!(p.sends.contains(&compare_close()));
    }
}
