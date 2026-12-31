//! 1.16 drums2: KIT OUTPUTS. One click on a track whose instrument has
//! extra outputs (NIRUDRUMS: a stereo output per drum and the room mics)
//! makes an audio track per output the kit uses, named after it, in a
//! folder with the instrument track. Each plays its output
//! (`TrackX::aux_from`), the engine lines them up with the instrument's
//! latency (PDC) so close and room stay in phase, and the instrument no
//! longer plays those drums on its main output (their MAIN switch off):
//! nothing is heard twice. One undo step.
use crate::drumkit::string_slot;
use crate::model::*;
use crate::ops::{Op, TrackField};

/// The extra outputs of track `t`'s instrument (empty: none).
pub fn outputs_of(t: &Track) -> &'static [&'static str] {
    t.instrument
        .as_ref()
        .and_then(|s| crate::plugins::find(&s.plugin))
        .map(|e| e.aux_outputs)
        .unwrap_or(&[])
}

/// Whether KIT OUTPUTS can work on the track (the menu shows it then).
pub fn can(t: &Track) -> bool {
    t.kind == TrackKind::Instrument && t.frozen.is_none() && !outputs_of(t).is_empty()
}

/// The outputs the kit plays: the plugin's `outputs_used` text
/// (NIRUDRUMS 2.0 says which of its outputs the loaded kit feeds), else
/// every output.
pub fn used_outputs(t: &Track) -> Vec<usize> {
    let n = outputs_of(t).len();
    let used = t
        .instrument
        .as_ref()
        .and_then(|s| string_slot(&s.state, "outputs_used"))
        .map(|u| {
            u.split([',', ' '])
                .filter_map(|x| x.trim().parse::<usize>().ok())
                .filter(|&k| k < n)
                .collect::<Vec<_>>()
        });
    match used {
        Some(v) if !v.is_empty() => {
            let mut v = v;
            v.sort();
            v.dedup();
            v
        }
        _ => (0..n).collect(),
    }
}

/// The tracks that already play an output of `src`: (output, track id).
pub fn existing(p: &Project, src: u32) -> Vec<(usize, u32)> {
    p.tracks
        .iter()
        .filter_map(|t| {
            let a = t.x.aux_from?;
            (a.track == src).then_some((a.out as usize, t.id))
        })
        .collect()
}

/// The track name for output `name` ("Kick" is `KICK`, "Tom 1" `TOM 1`).
fn track_name(name: &str) -> String {
    name.to_uppercase().chars().take(32).collect()
}

/// The one undo step of KIT OUTPUTS for track `src`.
pub fn ops(p: &Project, src: u32) -> Result<Op, String> {
    let t = p.track(src).ok_or("the track is gone")?;
    if !can(t) {
        return Err("KIT OUTPUTS works on an instrument with outputs per drum (NIRUDRUMS)".into());
    }
    let slot = t.instrument.as_ref().ok_or("no instrument")?;
    let names = outputs_of(t);
    let have = existing(p, src);
    let want: Vec<usize> = used_outputs(t)
        .into_iter()
        .filter(|k| !have.iter().any(|h| h.0 == *k))
        .collect();
    if want.is_empty() {
        return Err("the kit's outputs already have their tracks".into());
    }
    let mut sim = p.clone();
    let mut ops: Vec<Op> = Vec::new();
    let push = |sim: &mut Project, ops: &mut Vec<Op>, op: Op| -> Result<(), String> {
        crate::ops::apply(sim, &op)?;
        ops.push(op);
        Ok(())
    };
    // After the instrument track and the outputs it has already.
    let mut at = p.track_index(src).ok_or("the track is gone")? + 1;
    for (_, id) in &have {
        if let Some(i) = p.track_index(*id) {
            at = at.max(i + 1);
        }
    }
    let mut ids = Vec::new();
    for (n, &k) in want.iter().enumerate() {
        let before = sim.clone();
        push(
            &mut sim,
            &mut ops,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: free_name(&before, &track_name(names[k])),
                plugin: None,
                index: Some(at + n),
            },
        )?;
        let id = sim
            .tracks
            .iter()
            .map(|x| x.id)
            .find(|id| before.track(*id).is_none())
            .ok_or("no new track")?;
        ids.push(id);
        push(
            &mut sim,
            &mut ops,
            Op::SetTrack {
                id,
                field: TrackField::AuxFrom(Some(AuxFrom {
                    track: src,
                    out: k as u8,
                })),
            },
        )?;
        // Not an input track: it plays its output, never the device.
        push(
            &mut sim,
            &mut ops,
            Op::SetTrack {
                id,
                field: TrackField::Monitor(Monitor::Off),
            },
        )?;
        // Stereo, as the output is (a mono track would sum and pan it).
        push(
            &mut sim,
            &mut ops,
            Op::SetTrack {
                id,
                field: TrackField::Input(Input::of(vec![0, 1])),
            },
        )?;
        if let Some(o) = t.output.filter(|o| Some(*o) != t.x.parent) {
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id,
                    field: TrackField::Output(Some(o)),
                },
            )?;
        }
    }
    // The drums with their own track leave the main output.
    if slot.plugin == "nirudrums" {
        if let Some(e) = crate::plugins::find("nirudrums") {
            use nirudrums::params as dp;
            let state = e.with_values(&slot.state, |v| {
                let mut v = v.to_vec();
                for &k in &want {
                    let i = dp::bus_param(k, dp::B_MAIN);
                    if i < v.len() {
                        v[i] = 0.0;
                    }
                }
                v
            });
            push(&mut sim, &mut ops, Op::SetSlotState { id: slot.id, state })?;
        }
    }
    // A folder with the instrument track first (when it is in none).
    if t.x.parent.is_none() {
        let mut members = vec![src];
        members.extend(have.iter().map(|h| h.1));
        members.extend(ids.iter().copied());
        let folder = Op::NewFolder {
            ids: members,
            name: free_name(
                &sim,
                &format!("{} OUTS", t.name)
                    .chars()
                    .take(32)
                    .collect::<String>(),
            ),
            index: None,
        };
        if crate::ops::apply(&mut sim, &folder).is_ok() {
            ops.push(folder);
        }
    } else if let Some(f) = t.x.parent {
        // In the instrument track's folder.
        for id in &ids {
            let op = Op::SetParent {
                id: *id,
                parent: Some(f),
                index: sim.track_index(*id),
            };
            if crate::ops::apply(&mut sim, &op).is_ok() {
                ops.push(op);
            }
        }
    }
    Ok(Op::Batch { ops })
}

/// A free track name like `base`.
fn free_name(p: &Project, base: &str) -> String {
    let taken = |n: &str| p.tracks.iter().any(|t| t.name == n);
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|k| format!("{base} {k}"))
        .find(|n| !taken(n))
        .unwrap_or_else(|| base.to_string())
}

#[cfg(test)]
pub(crate) mod tests;
