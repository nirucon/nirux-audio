//! The SOUNDCHECK panel (1.5.1): ten seconds of playing, then how to set
//! the preamp's gain, per checked track (`crate::soundcheck`).
use super::*;
use crate::soundcheck::{Verdict, GOOD_HI, GOOD_LO};

/// The meter's range (dBFS).
const FLOOR_DB: f32 = -60.0;

fn verdict_color(v: Verdict, pal: &Palette) -> Rgb {
    match v {
        Verdict::Good => Rgb(96, 186, 112),
        Verdict::Clipped | Verdict::NoSignal => Rgb(222, 84, 72),
        Verdict::TooHot | Verdict::TooQuiet => pal.accent,
        Verdict::Listening => pal.label,
    }
}

/// x of `db` on a meter from `x` to `x + w`.
fn at(db: f32, x: f32, w: f32) -> f32 {
    x + ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * w
}

/// What opening the panel asks: a check of `track` and the armed tracks.
pub(super) fn soundcheck_asks(track: Option<u32>) -> Vec<ToEngine> {
    vec![ToEngine::Soundcheck {
        tracks: Some(track.into_iter().collect()),
    }]
}

impl Panels {
    /// The SOUNDCHECK panel (opened for `track`, or for the armed tracks).
    pub(super) fn draw_soundcheck(
        &mut self,
        c: &mut Canvas,
        b: R,
        track: Option<u32>,
        st: &EngineState,
        ctx: &Ctx,
    ) {
        let pal = ctx.pal;
        let mut y = b.y;
        Self::section(c, b.x, y, pal, "Play as loud as you will in the song");
        y += 16.0;
        for line in [
            "Play the loudest part for about ten seconds. NIRUDAW listens to the input",
            "and says how to set the preamp's gain: peaks near -12 dBFS leave room for",
            "the loudest moment of a real take. Turn the gain on the interface, then AGAIN.",
        ] {
            c.text(Face::Sans, 10.0, b.x, y, Align::Left, pal.text, 1.0, line);
            y += 15.0;
        }
        y += 8.0;
        let state = st.soundcheck.clone().unwrap_or_default();
        // The time bar.
        let bar = R::new(b.x, y, b.w, 8.0);
        c.rect(bar, pal.inset, 1.0);
        if state.total > 0.0 {
            let f = (state.secs / state.total).clamp(0.0, 1.0);
            c.rect(R::new(bar.x, bar.y, bar.w * f, bar.h), pal.accent, 0.8);
        }
        y += 14.0;
        let status = if state.running {
            format!(
                "LISTENING {:.0} OF {:.0} SECONDS",
                state.secs.floor(),
                state.total
            )
        } else if state.rows.is_empty() {
            "Arm an audio track, or pick SOUNDCHECK in its menu".to_string()
        } else {
            "DONE".to_string()
        };
        c.text(
            Face::Sans,
            9.5,
            b.x,
            y + 4.0,
            Align::Left,
            pal.label,
            1.0,
            &status,
        );
        y += 20.0;
        for r in &state.rows {
            let name = ctx
                .project
                .track(r.track)
                .map(|t| w::track_name(t))
                .unwrap_or_else(|| "?".into());
            c.text(
                Face::Sans,
                11.0,
                b.x,
                y + 4.0,
                Align::Left,
                pal.text,
                1.0,
                &name,
            );
            let nums = if r.peak_db > -199.0 {
                format!(
                    "PEAK {:.1}  TRUE {:.1}  AVG {:.1} dBFS",
                    r.peak_db, r.true_peak_db, r.avg_db
                )
            } else {
                "NO SIGNAL YET".to_string()
            };
            c.text(
                Face::Sans,
                9.0,
                b.right(),
                y + 4.0,
                Align::Right,
                pal.label,
                1.0,
                &nums,
            );
            y += 14.0;
            // The meter: the good range, the average as a bar, the peak.
            let m = R::new(b.x, y, b.w, 12.0);
            c.rect(m, pal.inset, 1.0);
            let (g0, g1) = (at(GOOD_LO, m.x, m.w), at(GOOD_HI, m.x, m.w));
            c.rect(R::new(g0, m.y, g1 - g0, m.h), Rgb(96, 186, 112), 0.25);
            if r.avg_db > FLOOR_DB {
                c.rect(
                    R::new(m.x, m.y + 3.0, at(r.avg_db, m.x, m.w) - m.x, m.h - 6.0),
                    pal.text,
                    0.55,
                );
            }
            if r.true_peak_db > FLOOR_DB {
                let px = at(r.true_peak_db, m.x, m.w);
                let col = if r.clipped > 0 {
                    Rgb(222, 84, 72)
                } else {
                    pal.accent
                };
                c.rect(R::new(px - 1.0, m.y, 2.0, m.h), col, 1.0);
            }
            for db in [-48.0f32, -36.0, -24.0, -12.0, -6.0, 0.0] {
                let x = at(db, m.x, m.w);
                c.rect(R::new(x, m.bottom(), 1.0, 3.0), pal.label, 0.6);
            }
            y += 18.0;
            let (words, col) = if state.running && r.verdict == Verdict::Listening {
                ("Listening ...".to_string(), pal.label)
            } else {
                (r.words.clone(), verdict_color(r.verdict, pal))
            };
            w::text_in(
                c,
                R::new(b.x, y, b.w, 16.0),
                Face::Sans,
                10.5,
                Align::Left,
                col,
                1.0,
                &words,
            );
            y += 26.0;
        }
        y += 6.0;
        self.btn(
            c,
            R::new(b.x, y, 120.0, 28.0),
            pal,
            "AGAIN",
            !state.running,
            Hit::ScAgain(track),
        );
        if state.running {
            self.btn(
                c,
                R::new(b.x + 128.0, y, 100.0, 28.0),
                pal,
                "STOP",
                false,
                Hit::ScStop,
            );
        }
    }

    /// The panel's clicks; true when taken.
    pub(super) fn soundcheck_hit(&mut self, h: &Hit, out: &mut Vec<PanelOut>) -> bool {
        match h {
            Hit::ScAgain(track) => {
                for m in soundcheck_asks(*track) {
                    out.push(PanelOut::Send(m));
                }
            }
            Hit::ScStop => out.push(PanelOut::Send(ToEngine::Soundcheck { tracks: None })),
            _ => return false,
        }
        true
    }
}
