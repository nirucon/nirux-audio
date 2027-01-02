//! 1.6.6 mix: inserts and sends on every Mix look (DEFAULT, COMPACT,
//! CONSOLE). An insert is a chip: its on/off lamp (a click bypasses
//! it), its name, a small colour mark for what kind of effect it is
//! (amp or rig, EQ, dynamics, space and time, other), a click opens it,
//! a right click gives BYPASS, REPLACE..., REMOVE and COPY TO SELECTED
//! CHANNELS. A send shows the short name of its bus (VERB, DLY); an empty
//! send offers NEW REVERB RETURN and NEW DELAY RETURN (a bus with the
//! suite's own reverb or delay, wet, and the send to it, one undo step)
//! and the busses there are.
use super::menu::{Menu, Row};
use super::view::Action;
use crate::ipc::ToEngine;
use crate::model::{Project, Slot, Target, Track, TrackKind};
use crate::ops::Op;
use niruaudio::gui::canvas::R;
use niruaudio::gui::theme::Rgb;

/// What kind of effect an insert is (its chip's colour mark).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxKind {
    /// Amps, rigs, drive and saturation.
    Amp,
    /// Equalisers and filters.
    Eq,
    /// Compressors, gates, limiters.
    Dynamics,
    /// Reverb, delay, modulation: space and time.
    Space,
    Other,
}

impl FxKind {
    /// The mark's colour (the console's cap colours).
    pub fn color(self) -> Rgb {
        match self {
            FxKind::Amp => Rgb(214, 120, 46),
            FxKind::Eq => Rgb(86, 132, 206),
            FxKind::Dynamics => Rgb(220, 186, 70),
            FxKind::Space => Rgb(84, 178, 168),
            FxKind::Other => Rgb(150, 150, 146),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            FxKind::Amp => "amp and drive",
            FxKind::Eq => "EQ",
            FxKind::Dynamics => "dynamics",
            FxKind::Space => "space and time",
            FxKind::Other => "effect",
        }
    }
}

/// The kind of the plugin `slug` is (by what it does).
pub fn kind_of(slug: &str) -> FxKind {
    match slug {
        // 1.9.0 hw: outboard is mostly colour and dynamics.
        crate::hwinsert::SLUG => FxKind::Amp,
        "nirurig" | "nirunam" | "nirurack" | "nirudist" | "nirutape" => FxKind::Amp,
        "nirueq" | "nirusmarteq" | "nirustrip" => FxKind::Eq,
        "nirucomp" | "nirugate" | "nirumaster" | "nirumasterlab" => FxKind::Dynamics,
        "niruverb" | "niruspace" | "nirudelay" | "nirudecay" | "nirufx" | "nirushape" => {
            FxKind::Space
        }
        _ => FxKind::Other,
    }
}

/// The mark: a short bar in the kind's colour at the chip's left edge.
pub fn draw_mark(c: &mut niruaudio::gui::canvas::Canvas, r: R, slug: &str, on: bool) {
    let col = kind_of(slug).color();
    c.rrect(
        R::new(r.x + 1.0, r.y + 2.0, 2.5, (r.h - 4.0).max(2.0)),
        1.2,
        col,
        if on { 0.95 } else { 0.4 },
    );
}

// 1.9.0 hw
thread_local! {
    /// The hardware inserts as the engine runs them (`FromEngine::Hw`).
    static HW: std::cell::RefCell<crate::ipc::HwState> = Default::default();
}

/// The engine's hardware insert state (kept for the chips).
pub fn set_hw_state(s: &crate::ipc::HwState) {
    HW.with(|h| *h.borrow_mut() = s.clone());
}

/// Hardware insert `slot` as the engine runs it.
pub fn hw_info(slot: u32) -> Option<crate::ipc::HwInfo> {
    HW.with(|h| h.borrow().inserts.iter().find(|i| i.slot == slot).cloned())
}

/// What a hardware insert's chip says when it is not simply on: "OFF:
/// this device has no OUT 5", "MUTED: ...", "NOT PINGED", "PING AGAIN".
pub fn hw_note(s: &Slot) -> Option<String> {
    if s.plugin != crate::hwinsert::SLUG || s.bypass {
        return None;
    }
    let i = hw_info(s.id)?;
    if !i.muted.is_empty() {
        Some(format!("MUTED: {}", i.muted))
    } else if !i.why.is_empty() {
        Some(format!("OFF: {}", i.why))
    } else if i.stale {
        Some("PING AGAIN: the device, rate or buffer changed".into())
    } else if !i.pinged {
        Some("NOT PINGED: the device's round trip is used".into())
    } else {
        None
    }
}

/// The mark of slot `s`; a hardware insert's is red while it is off or
/// muted, amber while it is not pinged here.
pub fn draw_slot_mark(c: &mut niruaudio::gui::canvas::Canvas, r: R, s: &Slot) {
    if s.plugin != crate::hwinsert::SLUG || s.bypass {
        return draw_mark(c, r, &s.plugin, !s.bypass);
    }
    let col = match hw_info(s.id) {
        Some(i) if !i.muted.is_empty() || !i.why.is_empty() => Rgb(222, 64, 52),
        Some(i) if i.stale || !i.pinged => Rgb(226, 170, 60),
        Some(_) => Rgb(120, 200, 110),
        None => Rgb(150, 150, 146),
    };
    c.rrect(
        R::new(r.x + 1.0, r.y + 2.0, 2.5, (r.h - 4.0).max(2.0)),
        1.2,
        col,
        0.95,
    );
}

/// A bus name short enough for a send knob ("REVERB" -> "VERB",
/// "DELAY 2" -> "DLY 2", "BACKING VOCALS" -> "BACK").
pub fn short_bus(name: &str) -> String {
    let up = name.trim().to_uppercase();
    let (head, num) = match up.rsplit_once(' ') {
        Some((h, n)) if n.chars().all(|c| c.is_ascii_digit()) && !h.is_empty() => {
            (h.trim().to_string(), Some(n.to_string()))
        }
        _ => (up.clone(), None),
    };
    let short = match head.as_str() {
        "REVERB" | "REVERB RETURN" | "VERB RETURN" => "VERB".to_string(),
        "DELAY" | "DELAY RETURN" | "ECHO" => "DLY".to_string(),
        h if h.chars().count() <= 5 => h.to_string(),
        h => h
            .split_whitespace()
            .next()
            .unwrap_or(h)
            .chars()
            .take(4)
            .collect(),
    };
    match num {
        Some(n) => format!("{short} {n}"),
        None => short,
    }
}

/// A return the empty send makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReturnKind {
    Reverb,
    Delay,
}

/// What a Mix chip or send menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum MixAct {
    Open {
        slot: u32,
    },
    Bypass {
        slot: u32,
        on: bool,
    },
    /// The picker opens; what is picked takes the slot's place (`index`
    /// in the track's effects, track 0: the master).
    Replace {
        track: u32,
        index: usize,
        slot: u32,
    },
    Remove {
        slot: u32,
    },
    CopyTo {
        slot: u32,
        to: Vec<u32>,
    },
    Send {
        track: u32,
        to: u32,
    },
    Return {
        track: u32,
        kind: ReturnKind,
    },
    // 1.8.0 strips
    /// STRIP...: the strip presets for a track; MASTER PRESETS... for
    /// the master.
    Strips {
        track: u32,
    },
    MasterPresets,
    // 1.9.0 hw
    /// A hardware insert: PING, REARM, PRINT.
    Hw(crate::ipc::HwCmd),
    // 1.10.0 console
    /// A send's menu: pre or post fader, back to -12 dB, remove it.
    SendPre {
        track: u32,
        index: usize,
        pre: bool,
    },
    SendReset {
        track: u32,
        index: usize,
    },
    RemoveSend {
        track: u32,
        index: usize,
    },
    // 1.12.0 auto
    /// SHOW AUTOMATION LANE: the track's lane for the control (made when
    /// it has none), shown in Record.
    ShowLane {
        track: u32,
        target: Target,
    },
    // 1.17 mix
    /// A mix version's menu (the A, B, C buttons in the Mix header).
    Version(super::mixvers_ui::VerAct),
    // 1.19 mix
    /// The insert's MIX (wet share 0..1).
    SetMix {
        slot: u32,
        mix: f32,
    },
    // 1.20 listen
    /// The LISTEN chip's menu: a mode, the band solo's crossovers (Hz).
    /// (The Mix view does these itself: they need the monitor state.)
    Listen(crate::outs::Listen),
    Xover {
        lo: f32,
        hi: f32,
    },
    // 1.20 refs
    /// The REF chip's menu (`refs_ui`).
    Ref(super::refs_ui::RefAct),
}

/// The tracks COPY TO SELECTED CHANNELS copies an insert of `from` to:
/// the picked tracks with sound (not `from`, not VCA faders).
pub fn copy_targets(p: &Project, from: u32, picked: &[u32]) -> Vec<u32> {
    p.tracks
        .iter()
        .filter(|t| picked.contains(&t.id) && t.id != from && t.kind != TrackKind::Vca)
        .map(|t| t.id)
        .collect()
}

/// The right click menu of insert `s` of track `t` (track 0: the
/// master).
pub fn chip_menu(
    p: &Project,
    track: u32,
    s: &Slot,
    picked: &[u32],
    (x, y): (f32, f32),
    bounds: R,
) -> Menu<MixAct> {
    let name = crate::plugins::slot_name(s);
    let index = if track == 0 {
        p.master.fx.iter().position(|x| x.id == s.id)
    } else {
        p.track(track)
            .and_then(|t| t.fx.iter().position(|x| x.id == s.id))
    };
    let instrument = p
        .track(track)
        .and_then(|t| t.instrument.as_ref())
        .is_some_and(|i| i.id == s.id);
    let to = if track == 0 {
        Vec::new()
    } else {
        copy_targets(p, track, picked)
    };
    let mut rows = vec![
        Row::item("OPEN", MixAct::Open { slot: s.id }),
        Row::item(
            "BYPASS",
            MixAct::Bypass {
                slot: s.id,
                on: !s.bypass,
            },
        )
        .ticked(s.bypass),
    ];
    // 1.9.0 hw: the gear's own items.
    if s.plugin == crate::hwinsert::SLUG {
        use crate::ipc::HwCmd;
        let info = hw_info(s.id);
        let on = info.as_ref().is_some_and(|i| i.on) && !s.bypass;
        let muted = info.as_ref().is_some_and(|i| !i.muted.is_empty());
        rows.push(Row::when(
            "PING",
            on && !muted,
            MixAct::Hw(HwCmd::Ping { slot: s.id }),
        ));
        rows.push(Row::when(
            "REARM",
            muted,
            MixAct::Hw(HwCmd::Rearm { slot: s.id }),
        ));
        if track != 0 {
            rows.push(Row::when(
                "PRINT TO A NEW TRACK",
                on && !muted,
                MixAct::Hw(HwCmd::Print { slot: s.id }),
            ));
        }
    }
    match index {
        Some(index) if !instrument => rows.push(Row::item(
            "REPLACE...",
            MixAct::Replace {
                track,
                index,
                slot: s.id,
            },
        )),
        _ => rows.push(Row::off("REPLACE...")),
    }
    if instrument {
        rows.push(Row::off("REMOVE"));
    } else {
        rows.push(Row::item("REMOVE", MixAct::Remove { slot: s.id }).key("Delete"));
        // 1.19 mix: the insert's MIX (its dry path stays lined up).
        if s.plugin != crate::hwinsert::SLUG {
            let now = p.fx_mix_of(s.id);
            let on = super::fxcpu::MIX_STEPS
                .iter()
                .position(|m| (m - now).abs() < 0.005);
            rows.push(Row::chips(
                "MIX",
                super::fxcpu::MIX_STEPS
                    .iter()
                    .map(|m| {
                        (
                            format!("{:.0}", m * 100.0),
                            MixAct::SetMix {
                                slot: s.id,
                                mix: *m,
                            },
                        )
                    })
                    .collect(),
                on,
            ));
        }
    }
    // 1.8.0 strips
    rows.push(Row::Sep);
    if track == 0 {
        rows.push(Row::item("MASTER PRESETS...", MixAct::MasterPresets));
    } else {
        rows.push(Row::item("STRIP...", MixAct::Strips { track }));
    }
    if track != 0 && !instrument {
        let label = match to.len() {
            0 => "COPY TO SELECTED CHANNELS".to_string(),
            1 => "COPY TO THE SELECTED CHANNEL".to_string(),
            n => format!("COPY TO {n} SELECTED CHANNELS"),
        };
        rows.push(Row::when(
            label,
            !to.is_empty(),
            MixAct::CopyTo { slot: s.id, to },
        ));
    }
    Menu::titled(&name.to_uppercase(), rows, x, y, bounds)
}

/// The menu of an empty send of track `t`: a new reverb or delay
/// return, then the busses it does not feed yet.
pub fn send_menu(p: &Project, t: &Track, (x, y): (f32, f32), bounds: R) -> Menu<MixAct> {
    let mut rows = vec![
        Row::item(
            "NEW REVERB RETURN",
            MixAct::Return {
                track: t.id,
                kind: ReturnKind::Reverb,
            },
        ),
        Row::item(
            "NEW DELAY RETURN",
            MixAct::Return {
                track: t.id,
                kind: ReturnKind::Delay,
            },
        ),
    ];
    let busses: Vec<Row<MixAct>> = send_targets(p, t)
        .into_iter()
        .map(|b| {
            Row::item(
                super::widgets::track_name(b),
                MixAct::Send {
                    track: t.id,
                    to: b.id,
                },
            )
        })
        .collect();
    if !busses.is_empty() {
        rows.push(Row::Sep);
        rows.extend(busses);
    }
    Menu::titled("SEND TO", rows, x, y, bounds)
}

// 1.10.0 console
/// The menu of send `index` of track `t` (CONSOLE's right click on a send
/// knob): PRE FADER (ticked when it is), BACK TO -12 DB and REMOVE SEND.
pub fn send_edit_menu(
    p: &Project,
    t: &Track,
    index: usize,
    (x, y): (f32, f32),
    bounds: R,
) -> Menu<MixAct> {
    let s = &t.sends[index.min(t.sends.len().saturating_sub(1))];
    let to = p
        .track(s.to)
        .map(|b| super::widgets::track_name(b))
        .unwrap_or_else(|| "?".into());
    let rows = vec![
        Row::item(
            "PRE FADER",
            MixAct::SendPre {
                track: t.id,
                index,
                pre: !s.pre,
            },
        )
        .ticked(s.pre),
        Row::item("BACK TO -12 DB", MixAct::SendReset { track: t.id, index }),
        // 1.12.0 auto
        Row::item(
            lane_row(t, &Target::Send(index)),
            MixAct::ShowLane {
                track: t.id,
                target: Target::Send(index),
            },
        ),
        Row::Sep,
        Row::item("REMOVE SEND", MixAct::RemoveSend { track: t.id, index }),
    ];
    Menu::titled(
        &format!("SEND TO {}", to.to_uppercase()),
        rows,
        x,
        y,
        bounds,
    )
}

// 1.12.0 auto
/// SHOW AUTOMATION LANE, with what is in it now.
fn lane_row(t: &Track, target: &Target) -> String {
    match t.lane(target) {
        Some(l) if !l.points.is_empty() => format!(
            "SHOW AUTOMATION LANE ({} POINTS{})",
            l.points.len(),
            if l.on { "" } else { ", OFF" }
        ),
        _ => "SHOW AUTOMATION LANE (NEW)".into(),
    }
}

/// The right click menu of a fader or pan (every Mix look): SHOW
/// AUTOMATION LANE in Record.
pub fn lane_menu(t: &Track, target: Target, (x, y): (f32, f32), bounds: R) -> Menu<MixAct> {
    let title = match target {
        Target::Volume => "VOLUME",
        Target::Pan => "PAN",
        _ => "AUTOMATION",
    };
    let rows = vec![Row::item(
        lane_row(t, &target),
        MixAct::ShowLane {
            track: t.id,
            target,
        },
    )];
    Menu::titled(title, rows, x, y, bounds)
}

/// The busses track `t` can send to and does not yet.
pub fn send_targets<'a>(p: &'a Project, t: &Track) -> Vec<&'a Track> {
    p.tracks
        .iter()
        .filter(|b| {
            b.kind == TrackKind::Bus
                && b.id != t.id
                && !t.sends.iter().any(|s| s.to == b.id)
                && !p.ancestors(t.id).contains(&b.id)
        })
        .map(|b| &**b)
        .collect()
}

/// A new return bus with a wet reverb (NIRUVERB, Dark Hall) or delay
/// (NIRUDELAY, Quarter Note Tape) after the tracks, and `track`'s send
/// to it at -12 dB: one undo step. The bus's id is the project's next.
pub fn new_return(p: &Project, track: u32, kind: ReturnKind) -> (Op, u32, String) {
    let bus = p.next_id + 1;
    // 1.8.0 strips: the same returns a strip preset makes.
    let (base, plugin, state) = match kind {
        ReturnKind::Reverb => crate::strips::Return::Reverb.plugin(),
        ReturnKind::Delay => crate::strips::Return::Delay.plugin(),
    };
    let name = super::newtrack::unique_name(p, base);
    let op = Op::Batch {
        ops: vec![
            Op::AddTrack {
                kind: TrackKind::Bus,
                name: name.clone(),
                plugin: None,
                index: None,
            },
            Op::AddSlot {
                track: bus,
                plugin: plugin.into(),
                instrument: false,
                index: None,
                state,
            },
            Op::AddSend {
                track,
                to: bus,
                level_db: -12.0,
                pre: false,
            },
        ],
    };
    let from = p
        .track(track)
        .map(|t| super::widgets::track_name(t))
        .unwrap_or_default();
    let say = format!(
        "{name}: a new {} return, {from} sends to it at -12 dB (Ctrl+Z takes it back)",
        if kind == ReturnKind::Reverb {
            "reverb"
        } else {
            "delay"
        }
    );
    (op, bus, say)
}

/// Insert `slot` copied (plugin and settings) to the end of each of
/// `to`'s effects: one undo step.
pub fn copy_op(p: &Project, slot: u32, to: &[u32]) -> Option<Op> {
    let s = p.slot(slot)?;
    let ops: Vec<Op> = to
        .iter()
        .filter(|id| p.track(**id).is_some_and(|t| t.kind != TrackKind::Vca))
        .map(|id| Op::AddSlot {
            track: *id,
            plugin: s.plugin.clone(),
            instrument: false,
            index: None,
            state: s.state.clone(),
        })
        .collect();
    (!ops.is_empty()).then_some(Op::Batch { ops })
}

thread_local! {
    /// REPLACE... waits for the picker: (track, index, slot).
    static REPLACE: std::cell::Cell<Option<(u32, usize, u32)>> = const { std::cell::Cell::new(None) };
}

/// The picker that opens next replaces `slot` (at `index` of `track`'s
/// effects).
pub fn set_replace(track: u32, index: usize, slot: u32) {
    REPLACE.with(|c| c.set(Some((track, index, slot))));
}

/// The slot a picker for (`track`, `index`) replaces, taken (a picker
/// for anything else forgets it).
pub fn take_replace(track: u32, index: Option<usize>) -> Option<u32> {
    let r = REPLACE.with(|c| c.take())?;
    (Some(r.1) == index && r.0 == track).then_some(r.2)
}

/// Do a chip or send menu's pick: actions for the frame and requests
/// for panels.
pub fn act(a: &MixAct, p: &Project, reqs: &super::app::Reqs, out: &mut Vec<Action>) {
    use super::app::{PanelKind, Req};
    match a {
        MixAct::Open { slot } => out.push(Action::Send(ToEngine::OpenEditor {
            slot: *slot,
            toggle: false,
        })),
        MixAct::Bypass { slot, on } => out.push(Action::Op(Op::BypassSlot { id: *slot, on: *on })),
        MixAct::Replace { track, index, slot } => {
            set_replace(*track, *index, *slot);
            reqs.borrow_mut().push(Req::Open(PanelKind::Picker {
                track: *track,
                instrument: false,
                index: Some(*index),
            }));
        }
        MixAct::Remove { slot } => {
            let name = p
                .slot(*slot)
                .and_then(|s| crate::plugins::find(&s.plugin))
                .map(|e| e.name)
                .unwrap_or("The insert");
            out.push(Action::Op(Op::RemoveSlot { id: *slot }));
            out.push(Action::Say(format!(
                "{name} removed (Ctrl+Z brings it back)"
            )));
        }
        MixAct::CopyTo { slot, to } => {
            if let Some(op) = copy_op(p, *slot, to) {
                let name = p
                    .slot(*slot)
                    .and_then(|s| crate::plugins::find(&s.plugin))
                    .map(|e| e.name)
                    .unwrap_or("The insert");
                out.push(Action::Op(op));
                out.push(Action::Say(format!(
                    "{name} copied to {} channel{} (one undo step)",
                    to.len(),
                    if to.len() == 1 { "" } else { "s" }
                )));
            }
        }
        MixAct::Send { track, to } => out.push(Action::Op(Op::AddSend {
            track: *track,
            to: *to,
            level_db: -12.0,
            pre: false,
        })),
        MixAct::Return { track, kind } => {
            let (op, _, say) = new_return(p, *track, *kind);
            out.push(Action::Op(op));
            out.push(Action::Say(say));
        }
        MixAct::Strips { track } => reqs.borrow_mut().push(Req::Open(PanelKind::Strips {
            track: Some(*track),
            save: false,
        })),
        MixAct::MasterPresets => reqs.borrow_mut().push(Req::Open(PanelKind::MasterPresets)),
        // 1.20 listen, refs: done by the Mix view (`MixView::pick`).
        MixAct::Listen(_) | MixAct::Xover { .. } | MixAct::Ref(_) => {}
        MixAct::Hw(cmd) => out.push(Action::Send(ToEngine::Hw { cmd: cmd.clone() })),
        MixAct::SendPre { track, index, pre } => {
            if let Some(s) = p.track(*track).and_then(|t| t.sends.get(*index)) {
                out.push(Action::Op(Op::SetSend {
                    track: *track,
                    index: *index,
                    level_db: s.level_db,
                    pre: *pre,
                }));
            }
        }
        MixAct::SendReset { track, index } => {
            if let Some(s) = p.track(*track).and_then(|t| t.sends.get(*index)) {
                out.push(Action::Op(Op::SetSend {
                    track: *track,
                    index: *index,
                    level_db: -12.0,
                    pre: s.pre,
                }));
            }
        }
        MixAct::RemoveSend { track, index } => {
            out.push(Action::Op(Op::RemoveSend {
                track: *track,
                index: *index,
            }));
            out.push(Action::Say("Send removed (Ctrl+Z brings it back)".into()));
        }
        MixAct::ShowLane { track, target } => {
            super::autolanes::show_lane(p, *track, target, 0.0, out)
        }
        MixAct::Version(v) => super::mixvers_ui::act(*v, p, reqs, out),
        MixAct::SetMix { slot, mix } => {
            out.push(Action::Op(Op::SetFxMix {
                id: *slot,
                mix: *mix,
            }));
            let name = p
                .slot(*slot)
                .map(crate::plugins::slot_name)
                .unwrap_or_default();
            out.push(Action::Say(format!(
                "{name} MIX {:.0}% (Alt+wheel on the insert for finer steps)",
                mix * 100.0
            )));
        }
    }
    out.push(Action::Redraw);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::apply;

    fn project() -> Project {
        let mut p = Project::new("M");
        for (n, k) in [
            ("GTR", TrackKind::Audio),
            ("VOX", TrackKind::Audio),
            ("REVERB", TrackKind::Bus),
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
        for pl in ["nirurig", "nirucomp"] {
            apply(
                &mut p,
                &Op::AddSlot {
                    track: gtr,
                    plugin: pl.into(),
                    instrument: false,
                    index: None,
                    state: String::new(),
                },
            )
            .unwrap();
        }
        p
    }

    #[test]
    fn kinds_and_short_names() {
        assert_eq!(kind_of("nirurig"), FxKind::Amp);
        assert_eq!(kind_of("nirueq"), FxKind::Eq);
        assert_eq!(kind_of("nirusmarteq"), FxKind::Eq);
        assert_eq!(kind_of("nirucomp"), FxKind::Dynamics);
        assert_eq!(kind_of("nirudelay"), FxKind::Space);
        assert_eq!(kind_of("nirutuner"), FxKind::Other);
        assert_eq!(short_bus("Reverb"), "VERB");
        assert_eq!(short_bus("DELAY 2"), "DLY 2");
        assert_eq!(short_bus("VERB"), "VERB");
        assert_eq!(short_bus("BACKING VOCALS"), "BACK");
        assert_eq!(short_bus("ROOM"), "ROOM");
    }

    #[test]
    fn a_new_return_is_a_wet_bus_and_a_send_in_one_step() {
        let mut p = project();
        let gtr = p.tracks[0].id;
        for (kind, plugin, name) in [
            (ReturnKind::Reverb, "niruverb", "VERB"),
            (ReturnKind::Delay, "nirudelay", "DLY"),
        ] {
            let (op, bus, _) = new_return(&p, gtr, kind);
            assert!(op.undoable());
            apply(&mut p, &op).unwrap();
            let b = p.track(bus).unwrap();
            assert_eq!(b.kind, TrackKind::Bus);
            assert_eq!(b.name, name);
            assert_eq!(b.fx[0].plugin, plugin);
            assert!(!b.fx[0].state.is_empty());
            let t = p.track(gtr).unwrap();
            assert!(t.sends.iter().any(|s| s.to == bus && s.level_db == -12.0));
        }
        // A second reverb return is VERB 2.
        let (op, bus, _) = new_return(&p, p.tracks[1].id, ReturnKind::Reverb);
        apply(&mut p, &op).unwrap();
        assert_eq!(p.track(bus).unwrap().name, "VERB 2");
    }

    #[test]
    fn the_chip_menu_bypasses_replaces_removes_and_copies() {
        let p = project();
        let (gtr, vox) = (p.tracks[0].id, p.tracks[1].id);
        let s = p.tracks[0].fx[1].clone();
        let b = R::new(0.0, 0.0, 1366.0, 700.0);
        let m = chip_menu(&p, gtr, &s, &[gtr, vox], (100.0, 100.0), b);
        let acts: Vec<MixAct> = m
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Item { act: Some(a), .. } => Some(a.clone()),
                _ => None,
            })
            .collect();
        assert!(acts.contains(&MixAct::Bypass {
            slot: s.id,
            on: true
        }));
        assert!(acts.contains(&MixAct::Replace {
            track: gtr,
            index: 1,
            slot: s.id
        }));
        assert!(acts.contains(&MixAct::Remove { slot: s.id }));
        assert!(acts.contains(&MixAct::CopyTo {
            slot: s.id,
            to: vec![vox]
        }));
        // 1.8.0 strips
        assert!(acts.contains(&MixAct::Strips { track: gtr }));
        let m = chip_menu(&p, 0, &s, &[], (100.0, 100.0), b);
        assert!(m.rows.iter().any(|r| matches!(
            r,
            Row::Item {
                act: Some(MixAct::MasterPresets),
                ..
            }
        )));
        // Nothing else picked: COPY is greyed.
        let m = chip_menu(&p, gtr, &s, &[gtr], (100.0, 100.0), b);
        assert!(!m.rows.iter().any(|r| matches!(
            r,
            Row::Item {
                act: Some(MixAct::CopyTo { .. }),
                ..
            }
        )));
        // COPY: one step, the settings along.
        let mut p = p;
        let op = copy_op(&p, s.id, &[vox]).unwrap();
        assert!(op.undoable());
        apply(&mut p, &op).unwrap();
        assert_eq!(p.track(vox).unwrap().fx[0].plugin, "nirucomp");
        // REPLACE waits for the picker of that place only.
        set_replace(gtr, 1, s.id);
        assert_eq!(take_replace(gtr, Some(0)), None);
        set_replace(gtr, 1, s.id);
        assert_eq!(take_replace(gtr, Some(1)), Some(s.id));
        assert_eq!(take_replace(gtr, Some(1)), None);
    }

    #[test]
    fn the_send_menu_offers_returns_then_busses() {
        let p = project();
        let t = p.tracks[0].clone();
        let m = send_menu(&p, &t, (10.0, 10.0), R::new(0.0, 0.0, 800.0, 600.0));
        let labels: Vec<String> = m
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Item { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            vec!["NEW REVERB RETURN", "NEW DELAY RETURN", "REVERB"]
        );
    }

    // 1.10.0 console
    #[test]
    fn a_sends_menu_sets_pre_resets_and_removes() {
        let mut p = project();
        let gtr = p.tracks[0].id;
        let bus = p.tracks[2].id;
        apply(
            &mut p,
            &Op::AddSend {
                track: gtr,
                to: bus,
                level_db: -3.0,
                pre: false,
            },
        )
        .unwrap();
        let t = p.track(gtr).unwrap().clone();
        let m = send_edit_menu(&p, &t, 0, (10.0, 10.0), R::new(0.0, 0.0, 800.0, 600.0));
        assert_eq!(m.title, "SEND TO REVERB");
        let acts: Vec<MixAct> = m
            .rows
            .iter()
            .filter_map(|r| match r {
                super::super::menu::Row::Item { act, .. } => act.clone(),
                _ => None,
            })
            .collect();
        // 1.12.0 auto: PRE, -12 DB, SHOW AUTOMATION LANE, REMOVE.
        assert_eq!(acts.len(), 4);
        assert_eq!(
            acts[2],
            MixAct::ShowLane {
                track: gtr,
                target: Target::Send(0)
            }
        );
        let reqs: super::super::app::Reqs = Default::default();
        let run = |a: &MixAct| {
            let mut out = Vec::new();
            act(a, &p, &reqs, &mut out);
            out
        };
        let out = run(&acts[0]);
        assert!(
            out.iter().any(|a| matches!(a,
            Action::Op(Op::SetSend { track, index: 0, level_db, pre: true })
                if *track == gtr && (*level_db + 3.0).abs() < 1e-6)),
            "{out:?}"
        );
        let out = run(&acts[1]);
        assert!(
            out.iter().any(|a| matches!(a,
            Action::Op(Op::SetSend { index: 0, level_db, pre: false, .. })
                if (*level_db + 12.0).abs() < 1e-6)),
            "{out:?}"
        );
        let out = run(&acts[3]);
        assert!(
            out.iter().any(|a| matches!(a,
            Action::Op(Op::RemoveSend { track, index: 0 }) if *track == gtr)),
            "{out:?}"
        );
    }
}
