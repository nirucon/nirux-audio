//! Settings > Device > OUTPUTS (1.6.1 outs): where the cue (headphone)
//! mixes and the speaker sets play on this device, the speakers' names
//! and calibration trims, and DIM's level.
use super::*;
use crate::outs::{next_name, OutputsChange};

impl Panels {
    /// A row of output pairs (OFF first) for one cue or speaker set.
    #[allow(clippy::too_many_arguments)]
    fn pair_row(
        &mut self,
        c: &mut Canvas,
        b: R,
        y: f32,
        pal: &Palette,
        outs: u32,
        cur: Option<(u32, u32)>,
        io: Option<&crate::iomap::IoView>,
        hit: impl Fn(Option<(u32, u32)>) -> Hit,
    ) {
        let mut x = b.x + 96.0;
        self.btn(
            c,
            R::new(x, y, 50.0, 22.0),
            pal,
            "OFF",
            cur.is_none(),
            hit(None),
        );
        x += 54.0;
        let mut ch = 0;
        while ch + 1 < outs.max(2) {
            let pair = (ch, ch + 1);
            // 1.6.5 io: with the pair's name ("3-4 PHONES").
            let text = io_page::out_pair_text(io, ch);
            let bw = (c.text_width(Face::Sans, 9.0, &text, 0.6) + 16.0).max(50.0);
            if x + bw > b.right() {
                break;
            }
            self.btn(
                c,
                R::new(x, y, bw, 22.0),
                pal,
                &text,
                cur == Some(pair),
                hit(Some(pair)),
            );
            x += bw + 4.0;
            ch += 2;
        }
    }

    pub(super) fn draw_outs(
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
        y += 34.0;
        let info = st.outputs.clone().unwrap_or_default();
        let outs = info.outputs.max(2);
        let label = |c: &mut Canvas, y: f32, t: &str| {
            c.text(
                Face::Sans,
                10.0,
                b.x,
                y + 5.0,
                Align::Left,
                pal.label,
                1.0,
                t,
            );
        };
        Self::section(c, b.x, y, pal, "Cue (headphone) mixes: where each plays");
        y += 18.0;
        label(c, y, "CUE 1");
        let io = st.io.as_ref();
        self.pair_row(c, b, y, pal, outs, info.cue, io, Hit::Cue);
        y += 28.0;
        for k in 0..3u8 {
            label(c, y, &format!("CUE {}", k + 2));
            let cur = info.outs.cues[k as usize];
            self.pair_row(c, b, y, pal, outs, cur, io, |p| {
                Hit::Outs(OutputsChange::Cue {
                    cue: k + 1,
                    pair: p,
                })
            });
            y += 28.0;
        }
        for line in [
            "Mix shows a cue with CUE 1 to 4 in its header: its faders then set what",
            "that player hears (before the main faders). Off, CUE 1 plays the main mix.",
        ] {
            c.text(Face::Sans, 9.5, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 14.0;
        }
        if !info.aux {
            c.text(
                Face::Sans,
                9.5,
                b.x,
                y,
                Align::Left,
                pal.warn,
                1.0,
                "This device plays main and CUE 1 only: CUE 2 to 4 and speakers B and C need JACK.",
            );
            y += 14.0;
        }
        y += 12.0;
        Self::section(
            c,
            b.x,
            y,
            pal,
            "Speakers: A plays on the main outputs, B and C where you put them",
        );
        y += 18.0;
        for i in 0..3u8 {
            let s = info.outs.speaker(i as usize);
            self.btn(
                c,
                R::new(b.x, y, 90.0, 22.0),
                pal,
                &format!("{} {}", ["A", "B", "C"][i as usize], s.name),
                false,
                Hit::Outs(OutputsChange::SpeakerName {
                    index: i,
                    name: next_name(&s.name).to_string(),
                }),
            );
            if i == 0 {
                c.text(
                    Face::Sans,
                    10.0,
                    b.x + 96.0,
                    y + 5.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    &format!("OUTPUTS {}", io_page::out_pair_text(io, 0)),
                );
            } else {
                self.pair_row(
                    c,
                    R::new(b.x, b.y, b.w - 170.0, b.h),
                    y,
                    pal,
                    outs,
                    s.pair,
                    io,
                    |p| Hit::Outs(OutputsChange::SpeakerPair { index: i, pair: p }),
                );
            }
            let tx = b.right() - 160.0;
            self.btn(
                c,
                R::new(tx, y, 26.0, 22.0),
                pal,
                "-",
                false,
                Hit::Outs(OutputsChange::SpeakerTrim {
                    index: i,
                    db: s.trim_db - 0.5,
                }),
            );
            c.text(
                Face::Sans,
                10.0,
                tx + 66.0,
                y + 5.0,
                Align::Center,
                pal.text,
                1.0,
                &format!("TRIM {:+.1} dB", s.trim_db),
            );
            self.btn(
                c,
                R::new(tx + 108.0, y, 26.0, 22.0),
                pal,
                "+",
                false,
                Hit::Outs(OutputsChange::SpeakerTrim {
                    index: i,
                    db: s.trim_db + 0.5,
                }),
            );
            y += 28.0;
        }
        c.text(
            Face::Sans,
            9.5,
            b.x,
            y,
            Align::Left,
            pal.label,
            1.0,
            "A click on a name gives the next one. Trim each set so the same mix plays equally loud.",
        );
        y += 24.0;
        label(c, y, "DIM");
        let d = info.outs.dim_db;
        self.btn(
            c,
            R::new(b.x + 96.0, y, 26.0, 22.0),
            pal,
            "-",
            false,
            Hit::Outs(OutputsChange::DimLevel(d - 1.0)),
        );
        c.text(
            Face::Sans,
            10.0,
            b.x + 160.0,
            y + 5.0,
            Align::Center,
            pal.text,
            1.0,
            &format!("{d:.0} dB"),
        );
        self.btn(
            c,
            R::new(b.x + 198.0, y, 26.0, 22.0),
            pal,
            "+",
            false,
            Hit::Outs(OutputsChange::DimLevel(d + 1.0)),
        );
        y += 30.0;
        for line in [
            "The monitor section (Mix header): MONO, DIM, MUTE, PHONE and A B C change only",
            "what you hear, never an export. Keys: Alt+M, Alt+Shift+M, Ctrl+Alt+0, Alt+Shift+P,",
            "Ctrl+Alt+1 to 3 (each can be learned on a controller in Settings > KEYS).",
        ] {
            c.text(Face::Sans, 9.5, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 14.0;
        }
    }
}
