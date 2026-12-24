//! 1.5.1 align: the dialogs of VOCAL ALIGN, TIGHTEN DOUBLES and ALIGN
//! PHASE (inside the PROCESS dialog of `cliptools`). The analysis runs
//! once on the dialog's worker thread for every candidate track; every
//! change of a setting re-plans at once; APPLY asks the engine to render
//! new takes (`ToEngine::AlignTakes`, one undo step). See `crate::align`
//! for the method.
use super::view::{Action, Ctx};
use super::widgets as w;
use crate::align::{self, Anchor, Lag, Matched, Plan};
use crate::audiotools as at;
use crate::ipc::ToEngine;
use crate::model::{Clip, ClipData, TrackKind};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Rgb;

/// Which align tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Vocal,
    Tighten,
    Phase,
}

/// A part of a track's audio under the clip: (file, first frame of the
/// file, where it lands in the clip's range, frames).
type Seg = (String, u64, u64, u64);

/// A track the clip can be aligned with (or against), as the UI thread
/// found it.
#[derive(Clone, Debug)]
pub struct Cand {
    pub track: u32,
    pub name: String,
    /// The candidate's clip that overlaps most (TIGHTEN moves it too;
    /// ALIGN PHASE moves every clip in `clips`).
    pub clip: Option<u32>,
    pub clips: Vec<u32>,
    /// A grouped track (ALIGN PHASE takes the group first).
    pub grouped: bool,
    segs: Vec<Seg>,
}

/// What the dialog was opened on.
#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: Kind,
    pub cands: Vec<Cand>,
    /// The clip's own audio over the range.
    me: Seg,
    /// The clip's first sample in the project.
    s0: i64,
}

/// The candidates for `kind` on clip `c` of track `track`, frames
/// `range` of it (Err: why the tool cannot run).
pub fn spec(
    kind: Kind,
    track: u32,
    c: &Clip,
    range: (u64, u64),
    ctx: &Ctx,
) -> Result<Spec, String> {
    let p = ctx.project;
    let ClipData::Audio { frames, looped, .. } = &c.data else {
        return Err("an audio clip".into());
    };
    if !c.comp.is_empty() {
        return Err("flatten the comp first (RENDER CLIP)".into());
    }
    if looped.is_some() {
        return Err("unloop it first".into());
    }
    let me_take = c.audio().ok_or("no audio")?;
    let s0 = ctx.tm.beat_to_sample(c.start).round() as i64;
    let (a, b) = (range.0.min(*frames), range.1.min(*frames));
    let span = (s0 + a as i64, s0 + b as i64);
    let mates = crate::groups::mates(p, track);
    let mut cands = Vec::new();
    for t in p.tracks.iter() {
        if t.id == track || t.kind == TrackKind::Bus {
            continue;
        }
        let grouped = mates.contains(&t.id);
        // VOCAL ALIGN and TIGHTEN look for another performance: not the
        // clip's own group (those are its other mics).
        if grouped && kind != Kind::Phase {
            continue;
        }
        let mut segs = Vec::new();
        let mut best: Option<(u32, i64)> = None;
        let mut clips = Vec::new();
        for x in t.clips.iter() {
            let ClipData::Audio { frames: xf, .. } = &x.data else {
                continue;
            };
            if x.mute {
                continue;
            }
            let Some(k) = x.audio() else { continue };
            let xs = ctx.tm.beat_to_sample(x.start).round() as i64;
            let (o0, o1) = (xs.max(span.0), (xs + *xf as i64).min(span.1));
            if o1 <= o0 {
                continue;
            }
            clips.push(x.id);
            if best.is_none_or(|b| o1 - o0 > b.1) {
                best = Some((x.id, o1 - o0));
            }
            segs.push((
                k.file.clone(),
                k.src + (o0 - xs) as u64,
                (o0 - span.0) as u64,
                (o1 - o0) as u64,
            ));
        }
        // At least a third of the range shared.
        let shared: i64 = segs.iter().map(|s| s.3 as i64).sum();
        if segs.is_empty() || shared * 3 < span.1 - span.0 {
            continue;
        }
        let name = if t.name.trim().is_empty() {
            format!("TRACK {}", t.id)
        } else {
            t.name.to_uppercase()
        };
        cands.push(Cand {
            track: t.id,
            name,
            clip: best.map(|b| b.0),
            clips,
            grouped,
            segs,
        });
    }
    if cands.is_empty() {
        return Err(match kind {
            Kind::Vocal => "needs a guide: another audio track playing at the same time".into(),
            Kind::Tighten => {
                "needs the other guitar: another audio track playing at the same time".into()
            }
            Kind::Phase => "needs a second track recorded at the same time (another mic)".into(),
        });
    }
    // The likeliest first: a lead vocal for VOCAL ALIGN, the group for
    // ALIGN PHASE, else the one sharing the most.
    let lead = |n: &str| n.contains("LEAD") || n.contains("LD") || n == "VOC" || n == "VOX";
    cands.sort_by_key(|c| {
        let shared: u64 = c.segs.iter().map(|s| s.3).sum();
        let first = match kind {
            Kind::Vocal => !lead(&c.name),
            Kind::Phase => !c.grouped,
            Kind::Tighten => false,
        };
        (first, std::cmp::Reverse(shared))
    });
    cands.truncate(8);
    Ok(Spec {
        kind,
        cands,
        me: (me_take.file.clone(), me_take.src + a, 0, b - a),
        s0,
    })
}

impl Spec {
    /// The names for the dialog's choice.
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.cands.iter().map(|c| c.name.clone()).collect();
        if self.kind == Kind::Phase && self.cands.len() > 1 {
            let g = self.cands.iter().filter(|c| c.grouped).count();
            v.insert(
                0,
                if g == self.cands.len() {
                    format!("THE GROUP ({} TRACKS)", g)
                } else {
                    format!("ALL {} TRACKS", self.cands.len())
                },
            );
        }
        v
    }
    /// The candidates choice `k` stands for.
    fn chosen(&self, k: usize) -> Vec<usize> {
        if self.kind == Kind::Phase && self.cands.len() > 1 {
            if k == 0 {
                return (0..self.cands.len()).collect();
            }
            return vec![k - 1];
        }
        vec![k.min(self.cands.len().saturating_sub(1))]
    }
}

/// ALIGN PHASE against one candidate: its lag, and the sum's (low end,
/// whole) energy before and after aligning.
pub type PhaseFound = (Lag, (f64, f64), (f64, f64));

/// What the worker measured for each candidate.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// Per candidate: its sound's analysis (the preview's lane).
    pub feats: Vec<at::Feat>,
    /// VOCAL ALIGN, TIGHTEN: the clip's anchors against each candidate.
    pub matched: Vec<Matched>,
    /// ALIGN PHASE: each candidate's lag against the clip, and the sum's
    /// low end and whole energy before and after aligning.
    pub lags: Vec<Option<PhaseFound>>,
    pub rate: u32,
}

fn read(dir: &std::path::Path, segs: &[Seg], len: u64) -> Result<(Vec<f32>, u32), String> {
    use crate::engine::media::Media;
    let mut out = vec![0.0f32; len as usize];
    let mut rate = 0;
    for (file, src, at, n) in segs {
        let m = Media::open(&dir.join(file))?;
        rate = m.rate;
        let k = m.channels.clamp(1, 2);
        for i in 0..*n {
            let f = src + i;
            if f >= m.frames {
                break;
            }
            let v: f32 = (0..k).map(|ch| m.sample(f, ch)).sum::<f32>() / k as f32;
            if let Some(o) = out.get_mut((at + i) as usize) {
                *o += if v.is_finite() { v } else { 0.0 };
            }
        }
    }
    Ok((out, rate))
}

/// The worker's part: read and measure everything (`me_feat` is the
/// clip's own analysis for the dialog's first lane).
pub fn load(
    dir: &std::path::Path,
    spec: &Spec,
    prog: &std::sync::atomic::AtomicU32,
) -> Result<(at::Feat, Vec<f32>, Found), String> {
    let len = spec.me.3;
    let (me, rate) = read(dir, std::slice::from_ref(&spec.me), len)?;
    let rate = rate.max(1);
    let n = spec.cands.len() as f32 + 1.0;
    let set = |f: f32| prog.store((f * 1000.0) as u32, std::sync::atomic::Ordering::Relaxed);
    let me_feat = at::analyze(std::slice::from_ref(&me), rate, &mut |f| set(f / n));
    let mut found = Found {
        rate,
        ..Default::default()
    };
    for (i, c) in spec.cands.iter().enumerate() {
        let (x, _) = read(dir, &c.segs, len)?;
        found
            .feats
            .push(at::analyze(std::slice::from_ref(&x), rate, &mut |_| {}));
        match spec.kind {
            Kind::Vocal | Kind::Tighten => {
                found
                    .matched
                    .push(align::match_sounds(&x, &me, rate, align::MAX_MS));
            }
            Kind::Phase => {
                let max = (0.025 * rate as f64) as usize;
                // The candidate against the clip (the reference).
                let l = align::find_lag(&me, &x, max).map(|l| {
                    let before = align::sum_energy(&me, &x, rate);
                    let s = if l.flip { -1.0 } else { 1.0 };
                    let y: Vec<f32> = align::frac_delay(&x, -l.lag)
                        .into_iter()
                        .map(|v| v * s)
                        .collect();
                    (l, before, align::sum_energy(&me, &y, rate))
                });
                found.lags.push(l);
            }
        }
        set((i as f32 + 2.0) / n);
    }
    Ok((me_feat, me, found))
}

/// The plan of the settings, shown and applied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// (clip, plan, what) for the clips that change.
    pub items: Vec<(u32, Plan, String)>,
    /// The clip's anchors in use (frames of the range) and where each
    /// goes (frames of the range).
    pub marks: Vec<(u64, f64, bool, bool)>,
    /// The candidate shown in the upper lane.
    pub lane: usize,
    /// ALIGN PHASE: per chosen candidate (index, words).
    pub words: Vec<(usize, String)>,
}

/// The settings: (choice, strength 0..1, max move ms, mode) where mode
/// is TIGHTEN's 0 THIS ONE / 1 BOTH TO THE MIDDLE, PHASE's 0 FIX
/// POLARITY / 1 KEEP IT.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    spec: &Spec,
    found: &Found,
    clip: u32,
    range: (u64, u64),
    choice: usize,
    strength: f64,
    max_ms: f64,
    mode: usize,
    ctx: &Ctx,
) -> Shown {
    let rate = found.rate.max(1);
    let p = ctx.project;
    let mut shown = Shown::default();
    let chosen = spec.chosen(choice);
    shown.lane = chosen.first().copied().unwrap_or(0);
    // The edit group's other mics of a clip get the same plan.
    let with_partners = |id: u32, plan: &Plan, what: &str, out: &mut Vec<(u32, Plan, String)>| {
        out.push((id, plan.clone(), what.to_string()));
        if ctx.status.groups_off {
            return;
        }
        let Some((t, c)) = p.find_clip(id) else {
            return;
        };
        for m in crate::groups::mates(p, t.id) {
            if let Some(x) = crate::groups::partner(p, c, m, false) {
                if x.id != id {
                    out.push((x.id, plan.clone(), what.to_string()));
                }
            }
        }
    };
    match spec.kind {
        Kind::Vocal | Kind::Tighten => {
            let Some(m) = found.matched.get(shown.lane) else {
                return shown;
            };
            let lim = max_ms * rate as f64 / 1000.0;
            let both = spec.kind == Kind::Tighten && mode == 1;
            let share = if both { 0.5 } else { 1.0 };
            let use_: Vec<Anchor> = m
                .anchors
                .iter()
                .filter(|a| a.d.abs() <= lim)
                .copied()
                .collect();
            let mine: Vec<Anchor> = use_
                .iter()
                .map(|a| Anchor {
                    at: a.at + range.0,
                    d: a.d * share,
                    ..*a
                })
                .collect();
            for a in &use_ {
                shown
                    .marks
                    .push((a.at, a.at as f64 + a.d * share * strength, a.sure, a.onset));
            }
            let what = if spec.kind == Kind::Vocal {
                "VOCAL ALIGN"
            } else {
                "TIGHTEN DOUBLES"
            };
            let pl = align::warp_plan(&mine, strength, range, rate);
            if !pl.is_none() {
                with_partners(clip, &pl, what, &mut shown.items);
            }
            if both {
                // The other guitar moves the other half, toward this one.
                let c = &spec.cands[shown.lane];
                if let Some((oc, o_s0, o_frames)) = c.clip.and_then(|id| {
                    p.find_clip(id).map(|(_, x)| {
                        (
                            id,
                            ctx.tm.beat_to_sample(x.start).round() as i64,
                            match &x.data {
                                ClipData::Audio { frames, .. } => *frames,
                                _ => 0,
                            },
                        )
                    })
                }) {
                    let off = spec.s0 + range.0 as i64 - o_s0;
                    let theirs: Vec<Anchor> = use_
                        .iter()
                        .filter_map(|a| {
                            let t = a.at as f64 + a.d + off as f64;
                            (t > 0.0 && t < o_frames as f64).then_some(Anchor {
                                at: t.round() as u64,
                                d: -a.d * 0.5,
                                ..*a
                            })
                        })
                        .collect();
                    let len = (range.1 - range.0) as i64;
                    let orange = (
                        off.clamp(0, o_frames as i64) as u64,
                        (off + len).clamp(0, o_frames as i64) as u64,
                    );
                    let op = align::warp_plan(&theirs, strength, orange, rate);
                    let busy = p.find_clip(oc).is_some_and(|(_, x)| !x.comp.is_empty());
                    if !op.is_none() && !busy {
                        with_partners(oc, &op, what, &mut shown.items);
                    }
                }
            }
        }
        Kind::Phase => {
            for k in chosen {
                let c = &spec.cands[k];
                let Some(Some((l, before, after))) = found.lags.get(k) else {
                    shown
                        .words
                        .push((k, format!("{}: no common sound found", c.name)));
                    continue;
                };
                let flip = l.flip && mode == 0;
                let delay = -l.lag;
                let msv = align::ms(l.lag.abs(), rate);
                let dir = if l.lag > 0.0 { "later" } else { "earlier" };
                let gain = |b: f64, a: f64| (a / b.max(1e-30) - 1.0) * 100.0;
                let (lo, all) = if flip == l.flip {
                    (gain(before.0, after.0), gain(before.1, after.1))
                } else {
                    (0.0, 0.0)
                };
                let pol = if l.flip {
                    if flip {
                        ", polarity flipped"
                    } else {
                        ", opposite polarity (kept)"
                    }
                } else {
                    ""
                };
                // Up to twice: in percent; more: how many times.
                let how = |g: f64| {
                    if g >= 100.0 {
                        format!("{:.1} times the", 1.0 + g / 100.0)
                    } else {
                        format!("{g:+.0} %")
                    }
                };
                let why = if lo.abs() >= 1.0 {
                    format!(": {} low end, {} energy in the sum", how(lo), how(all))
                } else {
                    String::new()
                };
                let moved = if msv < 0.0005 {
                    "already in time".to_string()
                } else {
                    format!("was {msv:.2} ms ({:.2} samples) {dir}, moved", l.lag.abs())
                };
                shown
                    .words
                    .push((k, format!("{}: {moved}{pol}{why}", c.name)));
                let pl = Plan::Shift { delay, flip };
                if !pl.is_none() {
                    for id in &c.clips {
                        shown.items.push((*id, pl.clone(), "ALIGN PHASE".into()));
                    }
                }
            }
        }
    }
    shown
}

/// The line under the preview.
pub fn summary(spec: &Spec, found: &Found, s: &Shown, strength: f64) -> String {
    let rate = found.rate.max(1);
    match spec.kind {
        Kind::Vocal | Kind::Tighten => {
            let n = s.marks.iter().filter(|m| m.3).count();
            if n == 0 {
                return format!(
                    "No syllables or hits found to line up with {}",
                    spec.cands
                        .get(s.lane)
                        .map(|c| c.name.as_str())
                        .unwrap_or("")
                );
            }
            let mv: Vec<f64> = s.marks.iter().map(|m| (m.1 - m.0 as f64).abs()).collect();
            let most = mv.iter().copied().fold(0.0, f64::max);
            let mean = mv.iter().sum::<f64>() / mv.len().max(1) as f64;
            let what = if spec.kind == Kind::Vocal {
                "syllables"
            } else {
                "hits"
            };
            let unsure = s.marks.iter().filter(|m| !m.2).count();
            format!(
                "{n} {what}: off by {:.1} ms on average, up to {:.1} ms; {:.0} % of it moved{}{}",
                align::ms(mean / strength.max(0.01), rate),
                align::ms(most / strength.max(0.01), rate),
                strength * 100.0,
                if unsure > 0 {
                    format!(" ({unsure} placed by the warp only, no attack in the guide)")
                } else {
                    String::new()
                },
                if s.items.len() > 1 {
                    format!(": {} new takes", s.items.len())
                } else {
                    ": a new take".into()
                }
            )
        }
        Kind::Phase => {
            let w: Vec<&str> = s.words.iter().map(|x| x.1.as_str()).collect();
            if w.is_empty() {
                "Nothing to align".into()
            } else {
                w.join("  ·  ")
            }
        }
    }
}

/// The preview: the candidate's lane above, the clip below, a line from
/// each anchor to where it goes (green: the guide has an attack there,
/// the warning colour: the warp's guess). ALIGN PHASE lists each track's move.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    c: &mut Canvas,
    pr: R,
    found: &Found,
    me: &at::Feat,
    s: &Shown,
    spec: &Spec,
    view: (u64, u64),
    ctx: &Ctx,
) {
    let pal = ctx.pal;
    let half = (pr.h / 2.0).floor();
    let top = R::new(pr.x, pr.y, pr.w, half);
    let bot = R::new(pr.x, pr.y + half, pr.w, pr.h - half);
    let span = (view.1.saturating_sub(view.0)).max(1) as f64;
    let xf = |f: f64| pr.x + ((f - view.0 as f64) / span * pr.w as f64) as f32;
    if let Some(f) = found.feats.get(s.lane) {
        super::cliptools::wave_lane(c, top.shrink(3.0), f, view, pal.label, 0.5);
    }
    super::cliptools::wave_lane(c, bot.shrink(3.0), me, view, pal.accent, 0.6);
    c.rect(R::new(pr.x, bot.y, pr.w, 1.0), pal.edge, 0.8);
    let names = spec.names();
    let lane_name = match spec.kind {
        Kind::Phase => spec
            .cands
            .get(s.lane)
            .map(|c| c.name.clone())
            .unwrap_or_default(),
        _ => names.get(s.lane).cloned().unwrap_or_default(),
    };
    c.text(
        Face::Sans,
        8.5,
        top.x + 6.0,
        top.y + 4.0,
        Align::Left,
        pal.label,
        1.0,
        &match spec.kind {
            Kind::Vocal => format!("GUIDE: {lane_name}"),
            Kind::Tighten => format!("WITH: {lane_name}"),
            Kind::Phase => format!("TO MOVE: {lane_name}"),
        },
    );
    if spec.kind == Kind::Phase {
        c.text(
            Face::Sans,
            8.5,
            bot.x + 6.0,
            bot.bottom() - 14.0,
            Align::Left,
            pal.label,
            1.0,
            "REFERENCE: THIS CLIP",
        );
    }
    if spec.kind == Kind::Phase {
        let mut y = bot.y + 6.0;
        for (_, wds) in &s.words {
            w::text_in(
                c,
                R::new(bot.x + 8.0, y, bot.w - 16.0, 14.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.text,
                1.0,
                wds,
            );
            y += 15.0;
        }
        return;
    }
    // The guide's attacks.
    if let Some(m) = found.matched.get(s.lane) {
        for g in &m.guide_onsets {
            let x = xf(*g as f64).round() + 0.5;
            if x >= pr.x && x <= pr.right() {
                c.line(x, top.bottom() - 10.0, x, top.bottom(), pal.label, 0.8, 1.0);
            }
        }
    }
    for (a, to, sure, onset) in &s.marks {
        let (x0, x1) = (xf(*a as f64), xf(*to));
        if x0.max(x1) < pr.x || x0.min(x1) > pr.right() {
            continue;
        }
        // Green that reads on dark and light themes.
        let good = if pal.chassis.luma() > 0.5 {
            Rgb(30, 130, 60)
        } else {
            Rgb(90, 215, 115)
        };
        let col = if *sure { good } else { pal.warn };
        let al = if *onset { 0.95 } else { 0.6 };
        c.line(x0, bot.bottom() - 2.0, x0, bot.y + 10.0, col, al * 0.5, 1.0);
        c.line(x0, bot.y + 10.0, x1, bot.y + 2.0, col, al, 1.5);
        c.circle(x1, bot.y + 2.0, 2.0, col, al);
        let dms = align::ms(to - *a as f64, found.rate);
        if dms.abs() >= 10.0 && (x1 - x0).abs() > 4.0 {
            c.text(
                Face::Sans,
                7.5,
                x0,
                bot.y + 12.0,
                Align::Left,
                col,
                0.9,
                &format!("{dms:+.0}"),
            );
        }
    }
}

/// APPLY: the engine renders the new takes (one undo step).
pub fn apply(s: &Shown, kind: Kind) -> Vec<Action> {
    let what = match kind {
        Kind::Vocal => "VOCAL ALIGN",
        Kind::Tighten => "TIGHTEN DOUBLES",
        Kind::Phase => "ALIGN PHASE",
    };
    if s.items.is_empty() {
        return vec![Action::Say(format!("{what}: nothing to move"))];
    }
    vec![Action::Send(ToEngine::AlignTakes {
        what: what.into(),
        items: s.items.iter().map(|(c, p, _)| (*c, p.clone())).collect(),
    })]
}
