//! 1.16 drums2: KIT OUTPUTS. One click on a track whose instrument has
//! extra outputs (NIRUDRUMS: a stereo output per drum and the room mics)
//! makes an audio track per output the kit uses, named after it, in a
//! folder with the instrument track. Each plays its output
//! (`TrackX::aux_from`), the engine lines them up with the instrument's
//! latency (PDC) so close and room stay in phase, and the instrument no
//! longer plays those drums on its main output (their MAIN switch off):
//! nothing is heard twice. One undo step.
//!
//! 1.17: a NIRUDRUMS 2.0 pack kit says which outputs it plays into
//! (`outputs_used`). A 1.x kit (the built-in kit, DrumGizmo, SFZ, WAV
//! folders) says nothing useful, so the notes decide: the close mics of
//! the drums the track's clips play (through its note map), with the
//! overheads and the room that hear every drum. SHOW ALL OUTPUTS makes
//! the rest.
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

// 1.17 drums
/// Whether track `t`'s kit is a NIRUDRUMS 2.0 pack kit (a kit map or a
/// kit spec of packs): its `outputs_used` is exact.
pub fn pack_kit(t: &Track, dir: Option<&std::path::Path>) -> bool {
    let Some(s) = t.instrument.as_ref().filter(|s| s.plugin == "nirudrums") else {
        return false;
    };
    let some = |k: &str| string_slot(&s.state, k).is_some_and(|v| !v.trim().is_empty());
    if some("kitspec") || some("kitmap") {
        return true;
    }
    dir.and_then(|d| crate::drumkit::totracks::kit_path(t, d))
        .is_some_and(|k| niruaudio::drumpack::is_kit_pack(&k))
}

/// The notes track `t` plays: its own MIDI clips and the clips of the
/// track it takes its notes from (ONE MIDI TRACK).
fn played_keys(p: &Project, t: &Track) -> Vec<u8> {
    let mut keys = [false; 128];
    let src = t.x.midi_from.and_then(|m| p.track(m));
    for c in t
        .clips
        .iter()
        .chain(src.iter().flat_map(|s| s.clips.iter()))
    {
        if c.mute {
            continue;
        }
        if let ClipData::Midi { takes, .. } = &c.data {
            for take in takes {
                for n in &take.notes {
                    keys[n.2 as usize & 127] = true;
                }
            }
        }
    }
    (0..128u8).filter(|k| keys[*k as usize]).collect()
}

/// The MIDI channels (0..15) the notes of track `t` play on.
fn played_channels(p: &Project, t: &Track) -> Vec<usize> {
    let mut ch = [false; 16];
    let src = t.x.midi_from.and_then(|m| p.track(m));
    for c in t
        .clips
        .iter()
        .chain(src.iter().flat_map(|s| s.clips.iter()))
    {
        if c.mute {
            continue;
        }
        if let ClipData::Midi { takes, .. } = &c.data {
            for take in takes {
                for n in &take.notes {
                    ch[n.ch() as usize & 15] = true;
                }
            }
        }
    }
    (0..16).filter(|c| ch[*c]).collect()
}

/// The outputs the notes of a 1.x NIRUDRUMS kit reach: each key's drum
/// (the track's note map; General MIDI for the kit's own map) to its
/// close mic, and the overheads and the room, which hear every drum.
/// Without notes: the usual kit (kick, snare, toms, hi-hat, ride,
/// cymbals) and those two.
pub fn note_outputs(p: &Project, t: &Track) -> Vec<usize> {
    use nirudrums::kit as k;
    use nirudrums::mapping as m;
    let n = outputs_of(t).len();
    let mut used = vec![false; n];
    let map = t
        .instrument
        .as_ref()
        .and_then(|s| {
            let e = crate::plugins::find(&s.plugin)?;
            let i = e.param("mapping")?;
            let mut v = 0.0;
            e.with_values(&s.state, |x| {
                v = x.get(i).copied().unwrap_or(0.0);
                x.to_vec()
            });
            Some(v.round().max(0.0) as usize)
        })
        .unwrap_or(0);
    let map = if map >= m::KIT_MAP {
        0
    } else {
        map.min(m::MAPS.len() - 1)
    };
    let keys = played_keys(p, t);
    let mark = |used: &mut Vec<bool>, b: usize| {
        if b < n {
            used[b] = true;
        }
    };
    if keys.is_empty() {
        for piece in [
            k::P_KICK,
            k::P_SNARE,
            k::P_TOM1,
            k::P_TOM1 + 1,
            k::P_TOM1 + 2,
            k::P_HIHAT,
            k::P_RIDE,
            k::P_CRASH1,
        ] {
            mark(&mut used, k::piece_bus(piece));
        }
    }
    for key in &keys {
        if let Some(a) = m::MAPS[map].target(*key).and_then(|x| x.art()) {
            mark(&mut used, k::piece_bus(k::art_piece(a)));
        }
    }
    if used.iter().any(|u| *u) {
        mark(&mut used, k::B_OH);
        mark(&mut used, k::B_ROOM);
    }
    (0..n).filter(|b| used[*b]).collect()
}

/// The outputs KIT OUTPUTS makes tracks for: a pack kit's own list; for
/// a 1.x kit the ones its notes reach (`note_outputs`), within what the
/// kit says it feeds when it says so.
pub fn wanted_outputs(p: &Project, t: &Track, dir: Option<&std::path::Path>) -> Vec<usize> {
    if pack_kit(t, dir) {
        return used_outputs(t);
    }
    // 1.21: NIRUDDS says which parts played (`outputs_used`); before it
    // has played, the MIDI channels of the track's notes (part N plays
    // channel N unless changed).
    if t.instrument.as_ref().is_some_and(|s| s.plugin == "nirudds") {
        let said = t
            .instrument
            .as_ref()
            .and_then(|s| string_slot(&s.state, "outputs_used"))
            .is_some_and(|u| !u.trim().is_empty());
        if said {
            return used_outputs(t);
        }
        let ch = played_channels(p, t);
        return if ch.is_empty() { used_outputs(t) } else { ch };
    }
    let notes = note_outputs(p, t);
    let said = t
        .instrument
        .as_ref()
        .and_then(|s| string_slot(&s.state, "outputs_used"))
        .is_some_and(|u| !u.trim().is_empty());
    if said {
        let kit = used_outputs(t);
        let both: Vec<usize> = notes.iter().copied().filter(|b| kit.contains(b)).collect();
        if !both.is_empty() {
            return both;
        }
    }
    if notes.is_empty() {
        used_outputs(t)
    } else {
        notes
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

/// 1.21: the names of NIRUDDS' part tracks: each part after what it
/// plays (`nirudds::voices::role_name`: ORGAN, CHOIR, WAR DRUMS ...), so
/// the DUNGEON strip kits know them; a part's own sample by its file name.
/// Other instruments: their output names.
fn output_track_names(slot: &Slot, names: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = names.iter().map(|n| track_name(n)).collect();
    if slot.plugin != "nirudds" {
        return out;
    }
    let Some(e) = crate::plugins::find("nirudds") else {
        return out;
    };
    let mut voices = vec![None; out.len()];
    e.with_values(&slot.state, |v| {
        for (k, x) in voices.iter_mut().enumerate() {
            *x = e
                .param(&format!("p{:02}_voice", k + 1))
                .and_then(|i| v.get(i))
                .map(|f| f.round().max(0.0) as usize);
        }
        v.to_vec()
    });
    for (k, name) in out.iter_mut().enumerate() {
        let Some(v) = voices[k] else { continue };
        if let Some(r) = nirudds::voices::role_name(v) {
            *name = r.to_string();
        } else if v == nirudds::voices::USER_SAMPLE {
            let file = string_slot(&slot.state, &format!("p{:02}_sample", k + 1))
                .and_then(|s| {
                    std::path::Path::new(s.trim())
                        .file_stem()
                        .map(|f| f.to_string_lossy().into_owned())
                })
                .filter(|s| !s.trim().is_empty());
            if let Some(f) = file {
                *name = track_name(&f);
            }
        }
    }
    out
}

/// The one undo step of KIT OUTPUTS for track `src`.
pub fn ops(p: &Project, src: u32) -> Result<Op, String> {
    ops_for(p, src, None, false)
}

/// KIT OUTPUTS with the project's folder (to know a pack kit) and, with
/// `all`, SHOW ALL OUTPUTS: a track for every output still without one.
pub fn ops_for(
    p: &Project,
    src: u32,
    dir: Option<&std::path::Path>,
    all: bool,
) -> Result<Op, String> {
    let t = p.track(src).ok_or("the track is gone")?;
    if !can(t) {
        return Err("KIT OUTPUTS works on an instrument with outputs per drum (NIRUDRUMS)".into());
    }
    let slot = t.instrument.as_ref().ok_or("no instrument")?;
    let names = outputs_of(t);
    let track_names = output_track_names(slot, names);
    let have = existing(p, src);
    let wanted = if all {
        (0..names.len()).collect()
    } else {
        wanted_outputs(p, t, dir)
    };
    let want: Vec<usize> = wanted
        .into_iter()
        .filter(|k| !have.iter().any(|h| h.0 == *k))
        .collect();
    if want.is_empty() {
        return Err(if all {
            "every output already has its track".into()
        } else {
            "the kit's outputs already have their tracks (SHOW ALL OUTPUTS makes the rest)".into()
        });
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
                name: free_name(&before, &track_names[k]),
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
    // 1.21: NIRUDDS parts with their own track leave the main output too.
    if slot.plugin == "nirudds" {
        if let Some(e) = crate::plugins::find("nirudds") {
            let mains: Vec<usize> = want
                .iter()
                .filter_map(|&k| e.param(&format!("p{:02}_main", k + 1)))
                .collect();
            let state = e.with_values(&slot.state, |v| {
                let mut v = v.to_vec();
                for &i in &mains {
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

/// Whether SHOW ALL OUTPUTS would make a track (outputs without one).
pub fn more(p: &Project, src: u32) -> bool {
    let Some(t) = p.track(src) else {
        return false;
    };
    can(t) && existing(p, src).len() < outputs_of(t).len()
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
