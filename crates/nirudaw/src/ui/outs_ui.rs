//! 1.6.1 outs in the UI: the monitor section and the cue mix chooser in
//! the Mix header (all three looks), the cue toolbar under it while a
//! cue is shown, and the cue view itself: the strips' faders and pans
//! show and set the chosen cue mix instead of the main mix.
use super::view::*;
use super::widgets as w;
use crate::cues::{CueField, CUE_OFF_DB, MAX_CUES};
use crate::ipc::ToEngine;
use crate::model::{Project, Target};
use crate::ops::{MasterField, Op, TrackField};
use crate::outs::{Listen, MonitorState};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use std::sync::Arc;

/// The cue toolbar's height (under the header while a cue is shown).
pub const CUE_ROW_H: f32 = 28.0;

/// What a click in the header is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HdrHit {
    /// None: the main mix.
    Cue(Option<u8>),
    Mono,
    Dim,
    Mute,
    Phone,
    Speaker(u8),
    /// 1.20 listen: the LISTEN chip (a click opens its menu, the key
    /// goes to the next mode), and a mode picked.
    Listen,
    ListenSet(Listen),
}

/// The header's places right of the look buttons.
#[derive(Clone, Copy, Debug, Default)]
pub struct HdrG {
    pub ref_r: R,
    pub cues: [R; MAX_CUES + 1],
    pub mono: R,
    pub dim: R,
    pub mute: R,
    pub phone: R,
    /// 1.20 listen: the LISTEN chip.
    pub listen: R,
    pub spk: [R; 3],
    /// The correlation meter (None when the header is too narrow).
    pub corr: Option<R>,
    /// Where the info text may go (from, to).
    pub info: (f32, f32),
}

/// Lay out the header from `x0` (right of the look buttons).
pub fn layout(hdr: R, x0: f32) -> HdrG {
    let h = hdr.h - 8.0;
    let y = hdr.y + 4.0;
    let mut g = HdrG::default();
    let mut x = hdr.right() - 8.0;
    if hdr.w >= 1150.0 {
        let r = R::new(x - 92.0, y, 92.0, h);
        g.corr = Some(r);
        x = r.x - 10.0;
    }
    for i in (0..3).rev() {
        g.spk[i] = R::new(x - 30.0, y, 30.0, h);
        x -= 33.0;
    }
    x -= 7.0;
    for (r, wd) in [
        (&mut g.listen, 58.0),
        (&mut g.phone, 52.0),
        (&mut g.mute, 44.0),
        (&mut g.dim, 38.0),
        (&mut g.mono, 46.0),
    ] {
        *r = R::new(x - wd, y, wd, h);
        x -= wd + 3.0;
    }
    let mon_x = x - 13.0;
    // The cue chooser and REF share what is left.
    let cue_w = 40.0 + MAX_CUES as f32 * 48.0;
    let room = mon_x - (x0 + 16.0) - cue_w - 16.0;
    let ref_w = room.clamp(110.0, 250.0);
    g.ref_r = R::new(x0 + 16.0, y, ref_w, h);
    let mut cx = g.ref_r.right() + 14.0;
    for (k, r) in g.cues.iter_mut().enumerate() {
        let wd = if k == 0 { 38.0 } else { 46.0 };
        *r = R::new(cx, y, wd, h);
        cx += wd + 2.0;
    }
    g.info = (cx + 12.0, mon_x);
    g
}

/// The speaker sets' names (A, B, C when the device did not say).
pub fn speaker_names(st: &crate::ui::conn::EngineState) -> [String; 3] {
    let outs = st
        .outputs
        .as_ref()
        .map(|o| o.outs.clone())
        .unwrap_or_default();
    std::array::from_fn(|i| outs.speaker(i).name)
}

/// Draw the header's cue chooser and monitor buttons (`cue`: the cue
/// shown, None for the main mix).
pub fn draw(c: &mut Canvas, g: &HdrG, ctx: &Ctx, cue: Option<u8>) {
    let pal = ctx.pal;
    for (k, r) in g.cues.iter().enumerate() {
        let (label, lit) = if k == 0 {
            ("MIX".to_string(), cue.is_none())
        } else {
            (format!("CUE {k}"), cue == Some(k as u8 - 1))
        };
        w::button(c, *r, pal, &label, false, lit);
        if k > 0 && ctx.project.cues.get(k - 1).is_some_and(|q| q.on) {
            w::lamp(c, r.right() - 5.0, r.y + 5.0, 2.0, pal, true);
        }
    }
    let m = ctx.status.monitor;
    w::button(c, g.mono, pal, "MONO", false, m.mono);
    w::button(c, g.dim, pal, "DIM", false, m.dim);
    w::button(c, g.mute, pal, "MUTE", false, m.mute);
    w::button(c, g.phone, pal, "PHONE", false, m.phone);
    w::button(
        c,
        g.listen,
        pal,
        m.listen.label(),
        false,
        m.listen != Listen::Off,
    );
    for (i, r) in g.spk.iter().enumerate() {
        w::button(
            c,
            *r,
            pal,
            ["A", "B", "C"][i],
            false,
            m.speaker as usize == i,
        );
    }
    if m.mute || m.dim {
        // The speakers are quieter than the mix: say it in red.
        let r = if m.mute { g.mute } else { g.dim };
        c.rect(
            R::new(r.x, r.bottom() - 2.0, r.w, 2.0),
            Rgb(222, 44, 36),
            1.0,
        );
    }
}

/// The correlation meter (overlay: it moves while playing).
pub fn draw_corr(c: &mut Canvas, r: R, corr: Option<f32>, pal: &Palette) {
    c.rect(r, pal.chassis_lo, 1.0);
    w::well(c, r, pal);
    let inner = r.shrink(3.0);
    let mid = inner.x + inner.w * 0.5;
    c.rect(R::new(mid, inner.y, 1.0, inner.h), pal.label, 0.6);
    if let Some(v) = corr {
        {
            let x = inner.x + inner.w * (v.clamp(-1.0, 1.0) + 1.0) * 0.5;
            let col = if v < 0.0 {
                Rgb(222, 44, 36)
            } else if v < 0.3 {
                pal.warn
            } else {
                pal.accent
            };
            let (a, b) = if x < mid { (x, mid) } else { (mid, x) };
            c.rect(
                R::new(a, inner.y + 3.0, (b - a).max(2.0), inner.h - 6.0),
                col,
                0.85,
            );
        }
    }
    c.text(
        Face::Sans,
        7.5,
        inner.x + 2.0,
        inner.y + 1.0,
        Align::Left,
        pal.label,
        0.9,
        "-",
    );
    c.text(
        Face::Sans,
        7.5,
        inner.right() - 2.0,
        inner.y + 1.0,
        Align::Right,
        pal.label,
        0.9,
        "+",
    );
}

/// The correlation as the meter shows it (for the overlay's look).
pub fn corr_look(ctx: &Ctx) -> u64 {
    match ctx.status.correlation {
        Some(v) => 1 + ((v + 1.0) * 50.0).round() as u64,
        None => 0,
    }
}

/// What the header shows (a full draw when it changes).
pub fn look(ctx: &Ctx, cue: Option<u8>) -> u64 {
    let m = ctx.status.monitor;
    let mut h = m.mono as u64
        | (m.dim as u64) << 1
        | (m.mute as u64) << 2
        | (m.phone as u64) << 3
        | (m.speaker as u64) << 4;
    // 1.20 listen
    h |= (Listen::ALL.iter().position(|l| *l == m.listen).unwrap_or(0) as u64) << 40;
    h |= (cue.map(|c| c as u64 + 1).unwrap_or(0)) << 8;
    for (k, q) in ctx.project.cues.iter().enumerate() {
        h ^= ((q.on as u64) << (12 + k)) ^ (q.click as u64) << (20 + k);
        h = h.wrapping_add(
            ((q.db * 10.0).round() as i64 as u64).wrapping_mul(0x9E37_79B9 + k as u64),
        );
    }
    h
}

pub fn hit(g: &HdrG, x: f32, y: f32) -> Option<HdrHit> {
    for (k, r) in g.cues.iter().enumerate() {
        if r.contains(x, y) {
            return Some(HdrHit::Cue((k > 0).then(|| k as u8 - 1)));
        }
    }
    for (r, h) in [
        (g.mono, HdrHit::Mono),
        (g.dim, HdrHit::Dim),
        (g.mute, HdrHit::Mute),
        (g.phone, HdrHit::Phone),
        (g.listen, HdrHit::Listen),
    ] {
        if r.contains(x, y) {
            return Some(h);
        }
    }
    (0..3)
        .find(|&i| g.spk[i].contains(x, y))
        .map(|i| HdrHit::Speaker(i as u8))
}

/// The monitor state after a click or a key.
pub fn toggled(m: MonitorState, h: HdrHit) -> MonitorState {
    let mut m = m;
    match h {
        HdrHit::Mono => m.mono = !m.mono,
        HdrHit::Dim => m.dim = !m.dim,
        HdrHit::Mute => m.mute = !m.mute,
        HdrHit::Phone => m.phone = !m.phone,
        HdrHit::Speaker(i) => m.speaker = i.min(2),
        HdrHit::Listen => m.listen = m.listen.next(),
        HdrHit::ListenSet(l) => m.listen = l,
        HdrHit::Cue(_) => {}
    }
    m
}

/// A few words for the status line after a monitor change.
pub fn say(m: &MonitorState, names: &[String; 3]) -> String {
    let mut v: Vec<String> = Vec::new();
    v.push(format!(
        "Speakers {} {}",
        ["A", "B", "C"][m.speaker.min(2) as usize],
        names[m.speaker.min(2) as usize]
    ));
    if m.mute {
        v.push("MUTED".into());
    } else if m.dim {
        v.push("DIM".into());
    }
    if m.phone {
        v.push("PHONE check".into());
    } else if m.mono {
        v.push("MONO".into());
    }
    if m.listen != Listen::Off {
        v.push(format!("LISTEN {}", m.listen.describe()));
    }
    format!(
        "Monitor: {} (what you hear only, never the export)",
        v.join(", ")
    )
}

/// 1.20 listen: the LISTEN chip's menu (every mode, ticked when on, and
/// the band solo's crossovers as chips).
pub fn listen_menu(
    m: &MonitorState,
    xover: [f32; 2],
    at: R,
    bounds: R,
) -> super::menu::Menu<super::inserts::MixAct> {
    use super::inserts::MixAct;
    use super::menu::Row;
    let mut rows = Vec::new();
    for (k, l) in Listen::ALL.iter().enumerate() {
        if matches!(k, 1 | 5 | 8 | 11) {
            rows.push(Row::Sep);
        }
        let mut r = Row::item(l.describe(), MixAct::Listen(*l)).ticked(m.listen == *l);
        if *l == Listen::Off {
            r = r.key("Alt+Shift+L");
        }
        rows.push(r);
    }
    rows.push(Row::Sep);
    let hz = |f: f32| {
        if f >= 1000.0 {
            format!("{}K", f / 1000.0)
        } else {
            format!("{f}")
        }
    };
    rows.push(Row::Chips {
        label: "LOW / MID AT (HZ)".into(),
        chips: crate::outs::XOVER_LO
            .iter()
            .map(|&f| {
                (
                    hz(f),
                    MixAct::Xover {
                        lo: f,
                        hi: xover[1],
                    },
                )
            })
            .collect(),
        on: crate::outs::XOVER_LO.iter().position(|&f| f == xover[0]),
    });
    rows.push(Row::Chips {
        label: "MID / HIGH AT (HZ)".into(),
        chips: crate::outs::XOVER_HI
            .iter()
            .map(|&f| {
                (
                    hz(f),
                    MixAct::Xover {
                        lo: xover[0],
                        hi: f,
                    },
                )
            })
            .collect(),
        on: crate::outs::XOVER_HI.iter().position(|&f| f == xover[1]),
    });
    super::menu::Menu::titled(
        "LISTEN (SPEAKERS ONLY, NEVER THE EXPORT) · ALT+L NEXT",
        rows,
        at.x,
        at.bottom() + 2.0,
        bounds,
    )
}

thread_local! {
    static XOVER: std::cell::Cell<[f32; 2]> = const { std::cell::Cell::new(crate::outs::XOVER) };
}

/// 1.20 listen: the device's crossover points, kept from the last
/// `FromEngine::Outputs` for the LISTEN menu.
pub fn set_xover(x: [f32; 2]) {
    XOVER.with(|c| c.set(x));
}

pub fn xover() -> [f32; 2] {
    XOVER.with(|c| c.get())
}

// ------------------------------------------------------------ cue toolbar

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowHit {
    On,
    Copy,
    Click,
    MoreMe,
    Down,
    Up,
    Clear,
}

/// The cue toolbar's buttons.
pub fn row_layout(r: R) -> Vec<(RowHit, R, &'static str)> {
    let h = r.h - 8.0;
    let y = r.y + 4.0;
    let mut x = r.x + 8.0;
    let mut v = Vec::new();
    for (hit, wd, label) in [
        (RowHit::On, 64.0, "ON"),
        (RowHit::Copy, 118.0, "COPY MAIN MIX"),
        (RowHit::Click, 58.0, "CLICK"),
        (RowHit::MoreMe, 96.0, "MORE ME +3"),
        (RowHit::Down, 26.0, "-"),
        (RowHit::Up, 26.0, "+"),
        (RowHit::Clear, 58.0, "CLEAR"),
    ] {
        v.push((hit, R::new(x, y, wd, h), label));
        x += wd + if hit == RowHit::Down { 74.0 } else { 4.0 };
    }
    v
}

/// Draw the cue toolbar of cue `k`.
pub fn draw_row(c: &mut Canvas, r: R, ctx: &Ctx, k: u8) {
    let pal = ctx.pal;
    c.gradient(r, 0.0, pal.chassis_lo, pal.chassis_hi);
    c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.5);
    let q = ctx
        .project
        .cues
        .get(k as usize)
        .cloned()
        .unwrap_or_default();
    let items = row_layout(r);
    for (hit, br, label) in &items {
        let lit = match hit {
            RowHit::On => q.on,
            RowHit::Click => q.click,
            _ => false,
        };
        let label = if *hit == RowHit::On {
            if q.on {
                format!("CUE {} ON", k + 1)
            } else {
                format!("CUE {} OFF", k + 1)
            }
        } else {
            label.to_string()
        };
        w::button(c, *br, pal, &label, false, lit);
    }
    if let Some((_, down, _)) = items.iter().find(|i| i.0 == RowHit::Down) {
        c.text(
            Face::Sans,
            10.0,
            down.right() + 37.0,
            down.y + 3.0,
            Align::Center,
            pal.text,
            1.0,
            &format!("{} dB", w::db_text(q.db)),
        );
    }
    let last = items.last().map(|i| i.1.right()).unwrap_or(r.x);
    let to = cue_place(ctx, k);
    let n = q.levels.iter().filter(|l| l.db > CUE_OFF_DB).count();
    c.text(
        Face::Sans,
        9.0,
        last + 14.0,
        r.y + 9.0,
        Align::Left,
        pal.label,
        1.0,
        &format!(
            "Faders and pans set CUE {} ({n} in it, before the main faders) · {to}",
            k + 1
        ),
    );
}

/// Where cue `k` plays, in words.
fn cue_place(ctx: &Ctx, k: u8) -> String {
    let _ = ctx;
    if k == 0 {
        "plays on the device's CUE outputs (Settings > Device)".into()
    } else {
        format!("plays where Settings > Device > OUTPUTS puts CUE {}", k + 1)
    }
}

pub fn row_hit(r: R, x: f32, y: f32) -> Option<RowHit> {
    row_layout(r)
        .into_iter()
        .find(|(_, br, _)| br.contains(x, y))
        .map(|(h, _, _)| h)
}

/// The op a toolbar click makes on cue `k`.
pub fn row_op(h: RowHit, p: &Project, k: u8) -> Op {
    let q = p.cues.get(k as usize).cloned().unwrap_or_default();
    let field = match h {
        RowHit::On => CueField::On(!q.on),
        RowHit::Copy => CueField::CopyMain,
        RowHit::Click => CueField::Click(!q.click),
        RowHit::MoreMe => CueField::MoreMe(3.0),
        RowHit::Down => CueField::Level((q.db - 1.0).max(-60.0)),
        RowHit::Up => CueField::Level((q.db + 1.0).min(12.0)),
        RowHit::Clear => CueField::Clear,
    };
    Op::SetCueMix { cue: k, field }
}

// ------------------------------------------------------------ the cue view

/// `p` as cue `k` sees it: each track's fader and pan are its level and
/// pan in the cue (out of it: the fader at the bottom), the master's
/// fader is the cue's own level; no volume or pan automation.
pub fn cue_project(p: &Project, k: u8) -> Project {
    let mut q = p.clone();
    let cue = p.cues.get(k as usize).cloned().unwrap_or_default();
    for t in q.tracks.iter_mut() {
        let (db, pan) = if t.kind == crate::model::TrackKind::Vca {
            (0.0, t.pan)
        } else {
            cue.level(t.id).unwrap_or((CUE_OFF_DB, t.pan))
        };
        let m = Arc::make_mut(t);
        m.volume_db = db;
        m.pan = pan;
        m.automation
            .retain(|l| !matches!(l.target, Target::Volume | Target::Pan));
    }
    q.master.volume_db = cue.db;
    q.master.automation.retain(|l| l.target != Target::Volume);
    q
}

fn remap_op(op: &Op, k: u8) -> Option<Op> {
    let f = match op {
        Op::SetTrack {
            id,
            field: TrackField::Volume(v),
        } => CueField::Track { id: *id, db: *v },
        Op::SetTrack {
            id,
            field: TrackField::Pan(v),
        } => CueField::Pan { id: *id, pan: *v },
        Op::SetMaster {
            field: MasterField::Volume(v),
        } => CueField::Level(*v),
        Op::Batch { ops } => {
            let mapped: Vec<Op> = ops
                .iter()
                .map(|o| remap_op(o, k).unwrap_or(o.clone()))
                .collect();
            return (mapped != *ops).then_some(Op::Batch { ops: mapped });
        }
        _ => return None,
    };
    Some(Op::SetCueMix { cue: k, field: f })
}

/// In the cue view the faders and pans set cue `k`: turn the main mix's
/// fader and pan ops (and their automation touches) into cue ops.
pub fn remap(out: &mut [Action], k: u8) {
    for a in out.iter_mut() {
        match a {
            Action::Op(op) => {
                if let Some(n) = remap_op(op, k) {
                    *op = n;
                }
            }
            Action::Send(ToEngine::Touch { slot: 0, param, .. })
                if param.starts_with("volume:") || param.starts_with("pan:") =>
            {
                *a = Action::Redraw;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Track, TrackKind};

    fn project() -> Project {
        let mut p = Project::new("cv");
        let mut t = Track::new(1, "GTR", TrackKind::Audio);
        t.volume_db = -10.0;
        p.tracks.push(Arc::new(t));
        p.tracks
            .push(Arc::new(Track::new(2, "VOX", TrackKind::Audio)));
        p.next_id = 2;
        crate::cues::apply(&mut p, 1, &CueField::Track { id: 1, db: -3.0 }).unwrap();
        crate::cues::apply(&mut p, 1, &CueField::Level(2.0)).unwrap();
        p
    }

    #[test]
    fn the_cue_view_shows_the_cue_levels() {
        let p = project();
        let q = cue_project(&p, 1);
        assert_eq!(q.tracks[0].volume_db, -3.0);
        assert_eq!(q.tracks[1].volume_db, CUE_OFF_DB);
        assert_eq!(q.master.volume_db, 2.0);
        // The project itself is untouched.
        assert_eq!(p.tracks[0].volume_db, -10.0);
    }

    #[test]
    fn faders_in_the_cue_view_set_the_cue() {
        let mut out = vec![
            Action::Op(Op::SetTrack {
                id: 2,
                field: TrackField::Volume(-6.0),
            }),
            Action::Op(Op::SetMaster {
                field: MasterField::Volume(1.0),
            }),
            Action::Send(ToEngine::Touch {
                slot: 0,
                param: "volume:2".into(),
                on: true,
            }),
            Action::Op(Op::SetTrack {
                id: 2,
                field: TrackField::Mute(true),
            }),
        ];
        remap(&mut out, 3);
        assert!(matches!(
            &out[0],
            Action::Op(Op::SetCueMix {
                cue: 3,
                field: CueField::Track { id: 2, .. }
            })
        ));
        assert!(matches!(
            &out[1],
            Action::Op(Op::SetCueMix {
                cue: 3,
                field: CueField::Level(_)
            })
        ));
        assert!(matches!(out[2], Action::Redraw));
        assert!(matches!(
            &out[3],
            Action::Op(Op::SetTrack {
                field: TrackField::Mute(true),
                ..
            })
        ));
    }

    #[test]
    fn the_header_fits_a_small_laptop() {
        let hdr = R::new(0.0, 0.0, 1366.0, 26.0);
        let g = layout(hdr, 8.0 + 3.0 * 88.0);
        assert!(g.ref_r.x >= 272.0);
        assert!(g.cues[MAX_CUES].right() < g.mono.x, "{:?}", g);
        assert!(g.corr.is_some_and(|c| c.right() <= hdr.right()));
        let g = layout(R::new(0.0, 0.0, 1024.0, 26.0), 272.0);
        assert!(g.corr.is_none());
        assert!(g.cues[MAX_CUES].right() <= g.mono.x + 1.0, "{:?}", g);
    }

    #[test]
    fn monitor_clicks_toggle() {
        let m = toggled(MonitorState::default(), HdrHit::Mono);
        assert!(m.mono);
        let m = toggled(m, HdrHit::Speaker(7));
        assert_eq!(m.speaker, 2);
        assert!(!toggled(m, HdrHit::Mono).mono);
        // 1.20 listen: the key goes to the next mode, a pick sets it.
        let m = toggled(m, HdrHit::Listen);
        assert_eq!(m.listen, Listen::Side);
        let m = toggled(m, HdrHit::ListenSet(Listen::Crossfeed));
        assert_eq!(m.listen, Listen::Crossfeed);
        assert_eq!(toggled(m, HdrHit::Listen).listen, Listen::Off);
        assert!(say(&m, &["A".into(), "B".into(), "C".into()]).contains("CROSSFEED"));
    }

    #[test]
    fn the_listen_menu_has_every_mode_and_the_crossovers() {
        let m = MonitorState {
            listen: Listen::Mid,
            ..MonitorState::default()
        };
        let b = R::new(0.0, 0.0, 1366.0, 768.0);
        let menu = listen_menu(&m, [150.0, 2500.0], R::new(900.0, 4.0, 66.0, 18.0), b);
        use super::super::menu::Row;
        let mut acts = Vec::new();
        for r in &menu.rows {
            match r {
                Row::Item { act: Some(a), .. } => acts.push(a.clone()),
                Row::Chips { chips, .. } => acts.extend(chips.iter().map(|c| c.1.clone())),
                _ => {}
            }
        }
        for l in Listen::ALL {
            assert!(
                acts.contains(&super::super::inserts::MixAct::Listen(l)),
                "{l:?}"
            );
        }
        assert!(acts.contains(&super::super::inserts::MixAct::Xover {
            lo: 80.0,
            hi: 2500.0
        }));
    }
}
