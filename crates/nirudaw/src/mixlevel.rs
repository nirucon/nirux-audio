//! 1.17 mix: MIX LEVEL. A mix that is already loud before mastering
//! (the master LCD reads, say, I -8.7 LUFS and TP -1.0) leaves the
//! master no room. The Mix view then shows a calm hint with how much to
//! lower the channels, and GAIN STAGE sets each channel's trim so its
//! average sits near -18 dBFS, as one undo step.
//!
//! The averages are the Mix view's: the mean power of the engine's meter
//! readings (peaks per status, about 30 a second) while the song plays.
//! No new work on the audio thread.
use crate::model::*;
use crate::ops::{Op, TrackField};

/// Where the pre-master mix should sit: its integrated loudness, and
/// the true peak that leaves the master room.
pub const MIX_LUFS: f32 = -16.0;
pub const MIX_PEAK: f32 = -6.0;
/// The hint shows above these (an ordinary mix stays quiet).
pub const HOT_LUFS: f32 = -12.0;
pub const HOT_PEAK: f32 = -3.0;
/// GAIN STAGE's target for a channel's average (dBFS).
pub const STAGE_DB: f32 = -18.0;
/// Readings a channel needs before GAIN STAGE trusts its average (about
/// 5 s at 30 a second).
pub const STAGE_MIN_READS: u32 = 150;
/// Trim stays in its knob's range.
const TRIM_MAX: f32 = 24.0;

/// Whether the master has a mastering chain on (its effects not all
/// bypassed): then the readings are of the master, not of the mix.
pub fn mastering(p: &Project) -> bool {
    p.master.fx.iter().any(|s| !s.bypass)
}

/// How many dB the channels should come down (None: the mix is not hot,
/// not measured yet, or mastering is on). `lufs_i` and `tp_db` are the
/// master LCD's I and TP.
pub fn hot_by(p: &Project, lufs_i: f32, tp_db: f32) -> Option<f32> {
    if mastering(p) || !lufs_i.is_finite() || lufs_i <= -69.0 {
        return None;
    }
    let tp = if tp_db.is_finite() { tp_db } else { -120.0 };
    if lufs_i <= HOT_LUFS && tp <= HOT_PEAK {
        return None;
    }
    let by = (lufs_i - MIX_LUFS).max(tp - MIX_PEAK).round();
    (by >= 1.0).then_some(by)
}

/// The hint's words.
pub fn hint_text(by: f32) -> String {
    format!("The mix is hot: lower the channels by about {by:.0} dB; master later.")
}

/// A channel's running average (the Mix view keeps one per track while
/// the song plays).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Avg {
    /// Sum of the squared linear readings.
    pub sum: f64,
    pub reads: u32,
}

impl Avg {
    /// One meter reading (linear peak, the louder side).
    pub fn add(&mut self, lin: f32) {
        if lin.is_finite() && lin > 0.0 {
            self.sum += (lin as f64) * (lin as f64);
        }
        self.reads = self.reads.saturating_add(1);
    }

    /// The average in dBFS (None: nothing heard).
    pub fn db(&self) -> Option<f32> {
        if self.reads == 0 || self.sum <= 0.0 {
            return None;
        }
        let ms = self.sum / self.reads as f64;
        Some((10.0 * ms.log10()) as f32)
    }
}

/// Whether a track's trim is its own sound's (channels that play
/// something: not busses, folders or VCA faders).
pub fn stages(t: &Track) -> bool {
    matches!(t.kind, TrackKind::Audio | TrackKind::Instrument) && !t.x.folder
}

/// GAIN STAGE: each channel's trim moved so its average comes near
/// -18 dBFS (channels heard long enough only). One undo step; None when
/// nothing would move (less than half a dB everywhere).
pub fn stage_op(p: &Project, avg: &dyn Fn(u32) -> Option<Avg>) -> Option<(Op, usize)> {
    let mut ops = Vec::new();
    for t in p.tracks.iter().filter(|t| stages(t)) {
        let Some(a) = avg(t.id).filter(|a| a.reads >= STAGE_MIN_READS) else {
            continue;
        };
        let Some(db) = a.db() else {
            continue;
        };
        let to = (t.gain_db + STAGE_DB - db).clamp(-TRIM_MAX, TRIM_MAX);
        let to = (to * 10.0).round() / 10.0;
        if (to - t.gain_db).abs() >= 0.5 {
            ops.push(Op::SetTrack {
                id: t.id,
                field: TrackField::Gain(to),
            });
        }
    }
    let n = ops.len();
    (n > 0).then_some((Op::Batch { ops }, n))
}

/// Dismiss the hint for this project (one op).
pub fn dismiss_op(p: &Project) -> Op {
    let mut m = crate::mixversions::of(p);
    m.hint_off = true;
    crate::mixversions::set_op(m)
}

pub fn dismissed(p: &Project) -> bool {
    p.mixing.as_ref().is_some_and(|m| m.hint_off)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let mut p = Project::new("x");
        for name in ["KICK", "VOX"] {
            crate::ops::apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: name.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        p
    }

    #[test]
    fn the_owners_hot_demo_gets_the_hint_and_a_quiet_mix_does_not() {
        let p = project();
        // I -8.7 LUFS, TP -1.0: about 7 dB down.
        assert_eq!(hot_by(&p, -8.7, -1.0), Some(7.0));
        assert!(hint_text(7.0).contains("about 7 dB"));
        assert_eq!(hot_by(&p, -18.0, -8.0), None);
        // Not measured yet.
        assert_eq!(hot_by(&p, -70.0, -1.0), None);
        // A limiter on the master: the readings are the master's.
        let mut m = p.clone();
        m.master.fx.push(Slot {
            id: 99,
            plugin: "nirumaster".into(),
            state: String::new(),
            bypass: false,
        });
        assert_eq!(hot_by(&m, -8.7, -1.0), None);
        // Dismissed for the project.
        let mut d = p.clone();
        crate::ops::apply(&mut d, &dismiss_op(&p)).unwrap();
        assert!(dismissed(&d));
    }

    #[test]
    fn gain_stage_brings_each_heard_channel_near_minus_18_in_one_step() {
        let p = project();
        let (kick, vox) = (p.tracks[0].id, p.tracks[1].id);
        let hot = |lin: f32, n: u32| {
            let mut a = Avg::default();
            for _ in 0..n {
                a.add(lin);
            }
            a
        };
        // KICK averages -6 dBFS, VOX was heard too briefly.
        let avg = |id: u32| {
            if id == kick {
                Some(hot(0.501, 300))
            } else if id == vox {
                Some(hot(0.9, 10))
            } else {
                None
            }
        };
        let (op, n) = stage_op(&p, &avg).unwrap();
        assert_eq!(n, 1);
        let mut q = p.clone();
        crate::ops::apply(&mut q, &op).unwrap();
        let g = q.track(kick).unwrap().gain_db;
        assert!((g + 12.0).abs() < 0.2, "trim {g}");
        assert_eq!(q.track(vox).unwrap().gain_db, 0.0);
        // Already there: nothing to do.
        let avg2 = |id: u32| (id == kick).then(|| hot(0.1259, 300));
        assert!(stage_op(&p, &avg2).is_none());
    }
}
