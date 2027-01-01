//! 1.17 session: SESSION STATUS, a short quiet line of what is left in
//! the session: ARM, RECORD, COMP, TUNE, EDIT, MIX, MASTER. Each step is
//! read from the project as it is (no takes yet, comps not chosen, no
//! master chain, ...); a step that is done leaves the line, and a step
//! can be marked done by hand for the project (a right click on it) when
//! the project cannot tell. The line goes when nothing is left.
use crate::model::*;

/// A step of a session, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Arm,
    Record,
    Comp,
    Tune,
    Edit,
    Mix,
    Master,
}

impl Step {
    pub const ALL: [Step; 7] = [
        Step::Arm,
        Step::Record,
        Step::Comp,
        Step::Tune,
        Step::Edit,
        Step::Mix,
        Step::Master,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Step::Arm => "ARM",
            Step::Record => "RECORD",
            Step::Comp => "COMP",
            Step::Tune => "TUNE",
            Step::Edit => "EDIT",
            Step::Mix => "MIX",
            Step::Master => "MASTER",
        }
    }

    /// The key the project keeps a hand-marked step under.
    pub fn key(self) -> &'static str {
        match self {
            Step::Arm => "arm",
            Step::Record => "record",
            Step::Comp => "comp",
            Step::Tune => "tune",
            Step::Edit => "edit",
            Step::Mix => "mix",
            Step::Master => "master",
        }
    }

    pub fn from_key(k: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|s| s.key() == k)
    }

    /// Where a click on it goes: the Mix view (true) or Record.
    pub fn in_mix(self) -> bool {
        matches!(self, Step::Mix | Step::Master)
    }

    /// The status line's words when it is clicked.
    pub fn say(self, n: usize) -> String {
        match self {
            Step::Arm => "ARM: arm a track (R on its header) to record on it".into(),
            Step::Record => "RECORD: nothing recorded yet (Shift+R records)".into(),
            Step::Comp => format!(
                "COMP: {n} clip{} with several takes and no comp yet (open a clip's take lanes)",
                if n == 1 { "" } else { "s" }
            ),
            Step::Tune => format!(
                "TUNE: {n} vocal track{} not checked (TUNING CHECK in the clip's tools, or a tuner)",
                if n == 1 { "" } else { "s" }
            ),
            Step::Edit => "EDIT: clean up timing, fades and noise before the mix".into(),
            Step::Mix => "MIX: faders, pan and effects; store versions with A, B, C in the Mix header".into(),
            Step::Master => "MASTER: no master chain yet (MASTER... on the master strip)".into(),
        }
    }
}

/// What is left: each step with a count (comps, vocal tracks; 0 where
/// there is nothing to count).
pub fn left(p: &Project) -> Vec<(Step, usize)> {
    let done = |s: Step| {
        p.mixing
            .as_ref()
            .is_some_and(|m| m.done.iter().any(|d| d == s.key()))
    };
    let clips = p.tracks.iter().any(|t| !t.clips.is_empty());
    let armed = p.tracks.iter().any(|t| t.arm);
    let mastered = crate::mixlevel::mastering(p);
    let mixing = mix_started(p);
    let mut out = Vec::new();
    if !clips && !armed {
        out.push((Step::Arm, 0));
    }
    if !clips {
        out.push((Step::Record, 0));
    }
    let comps = pending_comps(p);
    if comps > 0 {
        out.push((Step::Comp, comps));
    }
    let tune = untuned_vocals(p);
    if tune > 0 && !mastered {
        out.push((Step::Tune, tune));
    }
    if clips && !mixing && !mastered {
        out.push((Step::Edit, 0));
    }
    if clips && !mastered {
        out.push((Step::Mix, 0));
    }
    if !mastered {
        out.push((Step::Master, 0));
    }
    out.retain(|(s, _)| !done(*s));
    out
}

/// Clips with several takes that have no comp, no named comp and no
/// rated take yet.
pub fn pending_comps(p: &Project) -> usize {
    p.tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .filter(|c| {
            c.takes() > 1
                && c.comp.is_empty()
                && c.x.comps.is_empty()
                && !c.x.info.iter().any(|i| i.stars > 0)
        })
        .count()
}

/// Whether a track's name says it is a voice.
pub fn vocal_name(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ["VOX", "VOC", "VOICE", "SING", "LEAD V", "BV", "CHOIR"]
        .iter()
        .any(|w| n.contains(w))
}

/// Vocal audio tracks with takes that no TUNING CHECK marked and no
/// tuner plugin corrects.
pub fn untuned_vocals(p: &Project) -> usize {
    p.tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && vocal_name(&t.name))
        .filter(|t| t.clips.iter().any(|c| !c.is_midi()))
        .filter(|t| !t.fx.iter().any(|s| s.plugin == "nirutune" && !s.bypass))
        .filter(|t| {
            !t.clips
                .iter()
                .any(|c| c.x.info.iter().any(|i| !i.tune.is_empty()))
        })
        .count()
}

/// Whether mixing has begun: a fader, pan or the master moved, or a mix
/// version stored.
pub fn mix_started(p: &Project) -> bool {
    p.master.volume_db.abs() > 0.05
        || p.mixing.as_ref().is_some_and(|m| !m.versions.is_empty())
        || p.tracks
            .iter()
            .any(|t| t.kind != TrackKind::Vca && (t.volume_db.abs() > 0.05 || t.pan.abs() > 0.005))
}

/// Step `s` marked done (or not) by hand for the project.
pub fn mark_op(p: &Project, s: Step, done: bool) -> crate::ops::Op {
    let mut m = crate::mixversions::of(p);
    m.done.retain(|d| d != s.key());
    if done {
        m.done.push(s.key().to_string());
    }
    crate::mixversions::set_op(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Op;
    use std::sync::Arc;

    fn add(p: &mut Project, kind: TrackKind, name: &str) -> u32 {
        crate::ops::apply(
            p,
            &Op::AddTrack {
                kind,
                name: name.into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        p.tracks.last().unwrap().id
    }

    fn audio_clip(id: u32, takes: usize) -> Clip {
        Clip {
            id,
            start: 0.0,
            name: "take".into(),
            mute: false,
            take: 0,
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            data: ClipData::Audio {
                frames: 48000,
                takes: (0..takes)
                    .map(|k| AudioTake {
                        file: format!("media/t{k}.wav"),
                        src: 0,
                    })
                    .collect(),
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        }
    }

    fn words(p: &Project) -> Vec<&'static str> {
        left(p).iter().map(|(s, _)| s.word()).collect()
    }

    #[test]
    fn the_line_follows_the_session_from_empty_to_mastered() {
        let mut p = Project::new("x");
        let vox = add(&mut p, TrackKind::Audio, "LEAD VOX");
        assert_eq!(words(&p), ["ARM", "RECORD", "MASTER"]);
        Arc::make_mut(&mut p.tracks[0]).arm = true;
        assert_eq!(words(&p), ["RECORD", "MASTER"]);
        // Three takes recorded: comp, tune, edit, mix, master.
        Arc::make_mut(&mut p.tracks[0])
            .clips
            .push(Arc::new(audio_clip(50, 3)));
        assert_eq!(words(&p), ["COMP", "TUNE", "EDIT", "MIX", "MASTER"]);
        assert_eq!(left(&p)[0].1, 1);
        // A comp chosen, a fader moved: mixing.
        {
            let t = Arc::make_mut(&mut p.tracks[0]);
            Arc::make_mut(&mut t.clips[0]).comp = vec![(0.0, 1)];
            t.volume_db = -3.0;
        }
        assert_eq!(words(&p), ["TUNE", "MIX", "MASTER"]);
        // TUNE cannot be known: marked done by hand.
        let op = mark_op(&p, Step::Tune, true);
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(words(&p), ["MIX", "MASTER"]);
        // A master chain: nothing left.
        p.master.fx.push(Slot {
            id: 900,
            plugin: "nirumaster".into(),
            state: String::new(),
            bypass: false,
        });
        assert!(left(&p).is_empty());
        let _ = vox;
    }

    #[test]
    fn only_voices_ask_for_tune() {
        assert!(vocal_name("Lead Vox"));
        assert!(vocal_name("VOCALS 2"));
        assert!(!vocal_name("GTR L"));
        let mut p = Project::new("x");
        add(&mut p, TrackKind::Audio, "GTR");
        Arc::make_mut(&mut p.tracks[0])
            .clips
            .push(Arc::new(audio_clip(7, 1)));
        assert_eq!(untuned_vocals(&p), 0);
        assert_eq!(pending_comps(&p), 0);
    }
}
