//! 1.6.6 tracks: new tracks made where the work is. A double-click on
//! the empty room below the last track in Record (and INSERT TRACK BELOW
//! in the track menu) makes one more track like the selected one: the
//! same kind, its instrument and effects with their sounds, its colour,
//! and the next free input after its own. A right click there offers
//! the plain kinds (`Fresh`). Every one is a single `Op::Batch`, one
//! undo step; the new track's id is the project's next id.
use crate::model::{Input, Project, Track, TrackKind};
use crate::ops::{Op, TrackField};

/// What the empty room's menu makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fresh {
    Audio,
    /// An instrument track (NIRUSYNTH until another is chosen).
    Midi,
    /// An audio track with NIRURIG on it.
    Rig,
    Bus,
    Folder,
}

/// A new track: the op (one undo step), the id it gets, and what the
/// status line says.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub op: Op,
    pub id: u32,
    pub say: String,
}

/// `name`, or `name 2`, `name 3` ... when a track has it already (any
/// case).
pub fn unique_name(p: &Project, name: &str) -> String {
    let free = |n: &str| !p.tracks.iter().any(|t| t.name.eq_ignore_ascii_case(n));
    if free(name) {
        return name.to_string();
    }
    (2..1000)
        .map(|k| format!("{name} {k}"))
        .find(|n| free(n))
        .unwrap_or_else(|| name.to_string())
}

/// A track's name without a number at its end ("GTR 2" -> "GTR").
fn base_name(name: &str) -> String {
    let t = name.trim();
    match t.rsplit_once(' ') {
        Some((head, tail))
            if !head.trim().is_empty() && tail.chars().all(|c| c.is_ascii_digit()) =>
        {
            head.trim().to_string()
        }
        _ => t.to_string(),
    }
}

/// The input after `after` (as many channels as it has) that no audio
/// track uses, of `count` device inputs; round the device once, then
/// simply the next one when every input is taken. With no channels
/// (`after` empty): the first free mono input.
pub fn next_input(p: &Project, after: &[u16], count: u16) -> Vec<u16> {
    let count = count.max(1);
    let width = after.len().clamp(1, 2) as u16;
    let width = width.min(count);
    let used = |c: &[u16]| {
        p.tracks
            .iter()
            .any(|t| t.kind == TrackKind::Audio && t.input.audio.iter().any(|a| c.contains(a)))
    };
    let start = match after.iter().max() {
        Some(m) => m + 1,
        None => 0,
    };
    // Candidates on a step of the width (pairs start on odd inputs,
    // IN 1/2, 3/4 ...), from just after the track's own.
    let step = width;
    let first = if width == 2 {
        start.div_ceil(2) * 2
    } else {
        start
    };
    let slots = (count / step).max(1);
    let at = |k: u16| -> Vec<u16> {
        let base = ((first / step + k) % slots) * step;
        (base..base + width).collect()
    };
    for k in 0..slots {
        let c = at(k);
        if (after.is_empty() || c.as_slice() != after) && !used(&c) {
            return c;
        }
    }
    let c = at(0);
    if c.as_slice() == after && slots > 1 {
        at(1)
    } else {
        c
    }
}

/// Where a track goes to sit right below track `id` (after a folder's
/// contents); None: not in the project.
pub fn below_index(p: &Project, id: u32) -> Option<usize> {
    p.track_index(id).map(|i| p.subtree_end(i))
}

/// The track a double-click copies: the selected one, when it is a
/// track with sound of its own (not a bus, folder or VCA).
fn model(p: &Project, sel: Option<u32>) -> Option<&Track> {
    sel.and_then(|id| p.track(id))
        .map(|t| &**t)
        .filter(|t| matches!(t.kind, TrackKind::Audio | TrackKind::Instrument) && !t.x.folder)
}

/// One more track like `sel` (see the module), placed at `index` (None:
/// after the last track, before the busses). Nothing selected (or a bus,
/// folder or VCA): a plain audio track on the first free input.
pub fn like(p: &Project, sel: Option<u32>, index: Option<usize>, inputs: u16) -> Made {
    let Some(t) = model(p, sel) else {
        return fresh(p, Fresh::Audio, index, inputs);
    };
    let id = p.next_id + 1;
    let name = unique_name(p, &base_name(&t.name));
    let mut ops = vec![Op::AddTrack {
        kind: t.kind,
        name: name.clone(),
        plugin: t.instrument.as_ref().map(|s| s.plugin.clone()),
        index,
    }];
    // The instrument (made with the track, its id right after) gets the
    // model's sound.
    if let Some(s) = t.instrument.as_ref().filter(|s| !s.state.is_empty()) {
        ops.push(Op::SetSlotState {
            id: id + 1,
            state: s.state.clone(),
        });
    }
    // The effects in the same order with their settings (the console's
    // own strip stays the new channel's own).
    for s in t.fx.iter().filter(|s| s.plugin != "nirustrip") {
        if crate::plugins::find(&s.plugin).is_none() {
            continue;
        }
        ops.push(Op::AddSlot {
            track: id,
            plugin: s.plugin.clone(),
            instrument: false,
            index: None,
            state: s.state.clone(),
        });
    }
    ops.push(Op::SetTrack {
        id,
        field: TrackField::Color(t.color),
    });
    if t.kind == TrackKind::Audio {
        ops.push(Op::SetTrack {
            id,
            field: TrackField::Input(Input::of(next_input(p, &t.input.audio, inputs))),
        });
    }
    let inp = match t.kind {
        TrackKind::Audio => {
            let chans = next_input(p, &t.input.audio, inputs);
            format!(" on {}", super::record::input_label(&chans))
        }
        _ => String::new(),
    };
    Made {
        op: Op::Batch { ops },
        id,
        say: format!(
            "{name} added like {}{inp} (Ctrl+Z takes it back)",
            super::widgets::track_name(t)
        ),
    }
}

/// A new track of kind `k` at `index` (None: at the end; a bus always
/// goes after the tracks, a folder where the index says).
pub fn fresh(p: &Project, k: Fresh, index: Option<usize>, inputs: u16) -> Made {
    let id = p.next_id + 1;
    let count = |kind: TrackKind| p.tracks.iter().filter(|t| t.kind == kind).count() + 1;
    let (op, name) = match k {
        Fresh::Audio | Fresh::Rig => {
            let name = if k == Fresh::Rig {
                unique_name(p, "GUITAR")
            } else {
                unique_name(p, &format!("AUDIO {}", count(TrackKind::Audio)))
            };
            let chans = next_input(p, &[], inputs);
            (
                Op::Batch {
                    ops: vec![
                        Op::AddTrack {
                            kind: TrackKind::Audio,
                            name: name.clone(),
                            plugin: (k == Fresh::Rig).then(|| "nirurig".to_string()),
                            index,
                        },
                        Op::SetTrack {
                            id,
                            field: TrackField::Input(Input::of(chans)),
                        },
                    ],
                },
                name,
            )
        }
        Fresh::Midi => {
            let name = unique_name(p, "SYNTH");
            (
                Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: name.clone(),
                    plugin: Some("nirusynth".into()),
                    index,
                },
                name,
            )
        }
        Fresh::Bus => {
            let name = unique_name(p, &format!("BUS {}", count(TrackKind::Bus)));
            (
                Op::AddTrack {
                    kind: TrackKind::Bus,
                    name: name.clone(),
                    plugin: None,
                    index: None,
                },
                name,
            )
        }
        Fresh::Folder => (
            Op::NewFolder {
                ids: Vec::new(),
                name: "FOLDER".into(),
                index,
            },
            "FOLDER".to_string(),
        ),
    };
    let say = match k {
        Fresh::Rig => format!("{name} added with NIRURIG (Ctrl+Z takes it back)"),
        Fresh::Folder => "A new empty folder: drag tracks onto it".to_string(),
        _ => format!("{name} added (Ctrl+Z takes it back)"),
    };
    Made { op, id, say }
}

/// PASTE STRIP in the empty room: a new audio track with the copied
/// channel strip (`values` as COPY STRIP keeps them) on the desk.
pub fn paste_strip(
    p: &Project,
    values: &[(String, f32)],
    index: Option<usize>,
    inputs: u16,
) -> Option<Made> {
    let e = crate::plugins::find("nirustrip")?;
    let mut m = fresh(p, Fresh::Audio, index, inputs);
    let state = e.with_values(&e.default_state(), |v| {
        let mut v = v.to_vec();
        for (k, x) in values {
            if crate::strip::keeps(k) {
                continue;
            }
            if let Some(i) = e.param(k) {
                if let Some(slot) = v.get_mut(i) {
                    *slot = *x;
                }
            }
        }
        v
    });
    if let Op::Batch { ops } = &mut m.op {
        ops.push(Op::AddSlot {
            track: m.id,
            plugin: "nirustrip".into(),
            instrument: false,
            index: None,
            state,
        });
    }
    m.say = m.say.replace(" added", " added with the copied strip");
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Slot;
    use crate::ops::apply;
    use std::sync::Arc;

    fn project() -> Project {
        let mut p = Project::new("N");
        for (n, k) in [
            ("GTR", TrackKind::Audio),
            ("VOX", TrackKind::Audio),
            ("DRONE", TrackKind::Instrument),
            ("ROOM", TrackKind::Bus),
        ] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: k,
                    name: n.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let gtr = p.tracks[0].id;
        apply(
            &mut p,
            &Op::AddSlot {
                track: gtr,
                plugin: "nirurig".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        )
        .unwrap();
        apply(
            &mut p,
            &Op::AddSlot {
                track: gtr,
                plugin: "nirucomp".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        )
        .unwrap();
        let t = Arc::make_mut(&mut p.tracks[0]);
        t.input = Input::of(vec![0]);
        t.color = 5;
        let t = Arc::make_mut(&mut p.tracks[1]);
        t.input = Input::of(vec![1]);
        p
    }

    fn run(p: &mut Project, m: &Made) -> Arc<Track> {
        let before = p.tracks.len();
        apply(p, &m.op).unwrap();
        assert!(p.tracks.len() > before || matches!(m.op, Op::NewFolder { .. }));
        p.track(m.id)
            .expect("the new track has the id said")
            .clone()
    }

    #[test]
    fn the_next_input_skips_the_ones_in_use_and_keeps_pairs() {
        let p = project();
        // GTR on IN 1, VOX on IN 2: after IN 1 the next free is IN 3.
        assert_eq!(next_input(&p, &[0], 8), vec![2]);
        // A pair after IN 1/2: IN 3/4.
        assert_eq!(next_input(&p, &[0, 1], 8), vec![2, 3]);
        // Round the device: after IN 8 the first free is IN 3.
        assert_eq!(next_input(&p, &[7], 8), vec![2]);
        // Everything taken: simply the next one.
        assert_eq!(next_input(&p, &[1], 2), vec![0]);
        // No channels: the first free mono input.
        assert_eq!(next_input(&p, &[], 8), vec![2]);
    }

    #[test]
    fn a_track_like_the_guitar_has_its_rig_colour_and_next_input_in_one_step() {
        let mut p = project();
        let gtr = p.tracks[0].id;
        let at = below_index(&p, gtr);
        assert_eq!(at, Some(1));
        let m = like(&p, Some(gtr), at, 8);
        assert!(m.op.undoable());
        assert!(matches!(m.op, Op::Batch { .. }));
        let t = run(&mut p, &m);
        assert_eq!(p.tracks[1].id, m.id, "right below the guitar");
        assert_eq!(t.kind, TrackKind::Audio);
        assert_eq!(t.name, "GTR 2");
        assert_eq!(t.color, 5);
        assert_eq!(t.input.audio, vec![2]);
        let fx: Vec<&str> = t.fx.iter().map(|s| s.plugin.as_str()).collect();
        assert_eq!(fx, vec!["nirurig", "nirucomp"]);
        // Again: GTR 3 on IN 4.
        let m = like(&p, Some(m.id), None, 8);
        let t = run(&mut p, &m);
        assert_eq!(t.name, "GTR 3");
        assert_eq!(t.input.audio, vec![3]);
    }

    #[test]
    fn a_track_like_an_instrument_has_its_instrument_and_sound() {
        let mut p = project();
        let drone = p.tracks[2].id;
        let t = p.tracks[2].clone();
        let slot = t.instrument.as_ref().unwrap().clone();
        Arc::make_mut(&mut p.tracks[2]).instrument = Some(Slot {
            state: "preset = \"Sunless Deep\"\n".into(),
            ..slot
        });
        let m = like(&p, Some(drone), None, 8);
        let t = run(&mut p, &m);
        assert_eq!(t.kind, TrackKind::Instrument);
        let i = t.instrument.as_ref().unwrap();
        assert_eq!(i.plugin, p.tracks[2].instrument.as_ref().unwrap().plugin);
        assert!(i.state.contains("Sunless Deep"), "{}", i.state);
        // Before the busses.
        assert!(p.track_index(m.id).unwrap() < p.track_index(p.tracks.last().unwrap().id).unwrap());
    }

    #[test]
    fn nothing_selected_or_a_bus_makes_a_plain_audio_track() {
        let mut p = project();
        for sel in [None, Some(p.tracks[3].id)] {
            let m = like(&p, sel, None, 8);
            let t = run(&mut p, &m);
            assert_eq!(t.kind, TrackKind::Audio);
            assert!(t.fx.is_empty());
        }
    }

    #[test]
    fn the_empty_rooms_menu_makes_each_kind() {
        let mut p = project();
        let m = fresh(&p, Fresh::Rig, None, 8);
        let t = run(&mut p, &m);
        assert_eq!(t.fx[0].plugin, "nirurig");
        assert_eq!(t.name, "GUITAR");
        let m = fresh(&p, Fresh::Midi, None, 8);
        assert_eq!(run(&mut p, &m).kind, TrackKind::Instrument);
        let m = fresh(&p, Fresh::Bus, None, 8);
        assert_eq!(run(&mut p, &m).kind, TrackKind::Bus);
        let m = fresh(&p, Fresh::Folder, None, 8);
        assert!(run(&mut p, &m).x.folder);
        let m = paste_strip(&p, &[("output".into(), -3.0)], None, 8).unwrap();
        let t = run(&mut p, &m);
        assert!(t.fx.iter().any(|s| s.plugin == "nirustrip"));
    }
}
