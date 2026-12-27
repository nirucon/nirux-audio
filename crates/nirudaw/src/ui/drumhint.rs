//! 1.7.0 timing: a one-sample NIRUSAMPLE on the Keys trigger in the drum
//! grid (HITS). A key other than its root plays the hit pitched, and a
//! hit pitched down is slower, so it sounds late (17 semitones down: the
//! kick's peak 17 ms after the grid). The grid offers the root only (its
//! own pitch), and the Drum trigger, which plays the sample at its own
//! pitch on every key:
//!
//! - a short sample (under 2 s) on the trigger as it was by default
//!   (Keys, never chosen in the plugin) switches to Drum when HITS is
//!   chosen, or at the first click in its grid;
//! - otherwise a chip at the top of the grid switches it with one click.
//!
//! The notes stay as they are.
use super::edit::EditView;
use super::view::{Action, Ctx, Mouse};
use crate::model::{state_param, Track};
use crate::ops::Op;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use std::cell::RefCell;
use std::collections::HashMap;

/// A sample shorter than this (seconds) is a hit.
pub const SHORT_SECS: f32 = 2.0;
/// Files larger than this are never that short (2 s of 192 kHz, 32-bit
/// stereo is 3 MB): not read to find out.
const SHORT_MAX_BYTES: u64 = 4 << 20;

pub const CHIP_TEXT: &str = "PITCHED ON KEYS: CLICK FOR DRUM (OWN PITCH)";

thread_local! {
    /// Sample lengths (seconds; 0: unknown) by path.
    static SECS: RefCell<HashMap<String, f32>> = RefCell::new(HashMap::new());
    /// The tracks switched or seen at their first click already.
    static ASKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// A text slot of a plugin state (`string.<key> = "..."`).
fn state_string<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    state
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == format!("string.{key}")).then(|| v.trim().trim_matches('"'))
        })
}

/// How long a sample file is (seconds), read once per path.
fn seconds(path: &str) -> f32 {
    if let Some(s) = SECS.with(|m| m.borrow().get(path).copied()) {
        return s;
    }
    let p = std::path::Path::new(path);
    let s = match std::fs::metadata(p) {
        Ok(m) if m.len() <= SHORT_MAX_BYTES => niruaudio::audiofile::decode(p)
            .ok()
            .and_then(|(c, r)| c.first().map(|x| x.len() as f32 / r.max(1) as f32))
            .unwrap_or(0.0),
        Ok(_) => f32::MAX,
        Err(_) => 0.0,
    };
    SECS.with(|m| m.borrow_mut().insert(path.to_string(), s));
    s
}

/// The track plays one sample, pitched by the keys (Classic, Keys).
pub fn pitched(t: &Track) -> bool {
    let Some(s) = t.instrument.as_ref() else {
        return false;
    };
    super::drum::sample_root(t).is_some()
        && matches!(state_param(&s.state, "mode"), None | Some("Classic"))
        && matches!(state_param(&s.state, "trigger"), None | Some("Keys"))
}

/// A short sample on the default trigger, never chosen by hand: it may
/// become a drum without asking.
pub fn may_switch(t: &Track) -> bool {
    let Some(s) = t.instrument.as_ref() else {
        return false;
    };
    pitched(t)
        && state_string(&s.state, "trigger_set") != Some("1")
        && state_string(&s.state, "sample")
            .map(seconds)
            .is_some_and(|x| x > 0.0 && x < SHORT_SECS)
}

/// The op that puts the track's NIRUSAMPLE on the Drum trigger.
pub fn drum_op(t: &Track) -> Option<Op> {
    let s = t.instrument.as_ref()?;
    let e = crate::plugins::find(&s.plugin)?;
    let i = e.param("trigger")?;
    let state = e.with_values(&s.state, |v| {
        let mut v = v.to_vec();
        if let Some(x) = v.get_mut(i) {
            *x = 2.0; // Drum
        }
        v
    });
    Some(Op::SetSlotState { id: s.id, state })
}

fn switch(t: &Track, out: &mut Vec<Action>) -> bool {
    let Some(op) = drum_op(t) else {
        return false;
    };
    ASKED.with(|a| a.borrow_mut().push(t.id));
    out.push(Action::Op(op));
    out.push(Action::Say(format!(
        "{}: DRUM trigger, every row plays the sample at its own pitch",
        super::widgets::track_name(t)
    )));
    out.push(Action::Redraw);
    true
}

/// HITS was chosen for `t`: a short hit on the default trigger becomes a
/// drum (true: done, and said).
pub(super) fn to_drum(t: &Track, out: &mut Vec<Action>) -> bool {
    may_switch(t) && switch(t, out)
}

/// The chip's place (None: not shown).
fn chip(v: &EditView, ctx: &Ctx) -> Option<R> {
    if v.kit || !v.geo.hits {
        return None;
    }
    let t = v.track(ctx)?;
    if !pitched(t) {
        return None;
    }
    let roll = v.geo.roll;
    let w = 300.0f32.min(roll.w - 16.0);
    (w > 120.0).then(|| R::new(roll.right() - w - 8.0, roll.y + 6.0, w, 18.0))
}

pub(super) fn draw(v: &EditView, c: &mut Canvas, ctx: &Ctx) {
    let Some(r) = chip(v, ctx) else {
        return;
    };
    let pal = ctx.pal;
    c.rrect(r, 4.0, pal.accent, 0.92);
    super::widgets::text_in(
        c,
        R::new(r.x + 8.0, r.y + 2.0, r.w - 16.0, r.h - 4.0),
        Face::Sans,
        9.0,
        Align::Center,
        pal.chassis_lo,
        1.0,
        CHIP_TEXT,
    );
}

/// A press in the drum grid: on the chip it switches (Some: taken); the
/// first press in the grid of a short hit on the default trigger switches
/// it too, then does what it does.
pub(super) fn down(v: &EditView, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) -> Option<bool> {
    let r = chip(v, ctx)?;
    let t = v.track(ctx)?;
    if r.contains(m.x, m.y) {
        return Some(switch(t, out));
    }
    let first = !ASKED.with(|a| a.borrow().contains(&t.id));
    if first && v.geo.roll.contains(m.x, m.y) {
        ASKED.with(|a| a.borrow_mut().push(t.id));
        if may_switch(t) {
            switch(t, out);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Slot, TrackKind};

    fn wav(dir: &std::path::Path, name: &str, secs: f32) -> String {
        let p = dir.join(name);
        let x = vec![0.1f32; (secs * 48000.0) as usize];
        crate::engine::media::write_wav_f32(&p, 48000, &[&x]).unwrap();
        p.to_string_lossy().to_string()
    }

    /// A NIRUSAMPLE track with `path` and these params.
    fn sample_track(path: &str, params: &[(&str, &str)], strings: &str) -> Track {
        let e = crate::plugins::find("nirusample").unwrap();
        let mut st = e.default_state();
        let rest: Vec<&str> = st
            .lines()
            .filter(|l| !l.starts_with("string.sample ") && !l.starts_with("string.trigger_set "))
            .collect();
        let at = rest
            .iter()
            .position(|l| l.starts_with('['))
            .unwrap_or(rest.len());
        let mut lines: Vec<String> = rest.iter().map(|l| l.to_string()).collect();
        lines.insert(at, format!("string.sample = \"{path}\"\n{strings}"));
        st = lines.join("\n") + "\n";
        for (k, v) in params {
            st = st
                .lines()
                .map(|l| {
                    if l.split_once('=').is_some_and(|(a, _)| a.trim() == *k) {
                        format!("{k} = \"{v}\"")
                    } else {
                        l.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
        }
        let mut t = Track::new(7, "KIK", TrackKind::Instrument);
        t.instrument = Some(Slot {
            id: 70,
            plugin: "nirusample".into(),
            state: st,
            bypass: false,
        });
        t
    }

    #[test]
    fn a_short_hit_on_the_default_trigger_may_become_a_drum() {
        let d = std::env::temp_dir().join(format!("nirudaw-drumhint-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let kick = wav(&d, "Kik.wav", 0.26);
        let pad = wav(&d, "Pad.wav", 3.0);
        let t = sample_track(&kick, &[], "");
        assert!(pitched(&t) && may_switch(&t));
        let Some(Op::SetSlotState { id, state }) = drum_op(&t) else {
            panic!("no op")
        };
        assert_eq!(id, 70);
        assert_eq!(state_param(&state, "trigger"), Some("Drum"));
        // The sample and everything else stay.
        assert_eq!(state_string(&state, "sample"), Some(kick.as_str()));
        let mut out = Vec::new();
        assert!(to_drum(&t, &mut out));
        assert!(matches!(out[0], Action::Op(Op::SetSlotState { .. })));
        // Long, chosen by hand, already a drum, sliced: not switched.
        assert!(!may_switch(&sample_track(&pad, &[], "")));
        assert!(pitched(&sample_track(&pad, &[], "")));
        let chosen = sample_track(&kick, &[], "string.trigger_set = \"1\"\n");
        assert!(pitched(&chosen) && !may_switch(&chosen));
        assert!(!to_drum(&chosen, &mut Vec::new()));
        assert!(!pitched(&sample_track(&kick, &[("trigger", "Drum")], "")));
        assert!(!pitched(&sample_track(&kick, &[("mode", "Slice")], "")));
        let _ = std::fs::remove_dir_all(d);
    }
}
