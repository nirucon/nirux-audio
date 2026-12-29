//! 1.13.0 trigger: `nirudaw trigger` for scripts and tests.
//!
//! `nirudaw trigger PROJECT --tracks "TOM L,TOM R" [--guide TRACK|sum]
//! [--range BEAT:BEAT] [--preset NAME] [--slot NAME=SOURCE]...
//! [--auto-split N] [--mode layer|replace|fill] [--sensitivity PCT]
//! [--retrigger MS] [--flam MS] [--key TRACK] [--mix PCT]
//! [--to plugin|audio|audio-per-slot|midi|replace] [--list] [--apply]`
//!
//! The same hits and the same result as the dialog's APPLY (`find`,
//! `make`): without `--apply` it prints the hits per song and per slot;
//! `--apply` refuses a project that is open, keeps the project as it was
//! as a version, makes the result and saves.
use super::{api, Guide, Job, Mode, Settings, SlotSet, Split, To};
use crate::model::Project;
use crate::tempo::TempoMap;
use std::path::PathBuf;

const VALUED: [&str; 14] = [
    "--tracks",
    "--track",
    "--guide",
    "--range",
    "--preset",
    "--slot",
    "--auto-split",
    "--mode",
    "--sensitivity",
    "--retrigger",
    "--flam",
    "--key",
    "--mix",
    "--to",
];

struct Args {
    pos: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Args {
    fn parse(a: &[String]) -> Result<Args, String> {
        let mut pos = Vec::new();
        let mut flags = Vec::new();
        let mut i = 0;
        while i < a.len() {
            let x = &a[i];
            if let Some(f) = x.strip_prefix("--") {
                let (name, inline) = match f.split_once('=') {
                    Some((n, v)) => (format!("--{n}"), Some(v.to_string())),
                    None => (x.clone(), None),
                };
                if VALUED.contains(&name.as_str()) {
                    let v = match inline {
                        Some(v) => v,
                        None => {
                            i += 1;
                            a.get(i).cloned().ok_or(format!("{name} needs a value"))?
                        }
                    };
                    flags.push((name, Some(v)));
                } else {
                    flags.push((name, None));
                }
            } else {
                pos.push(x.clone());
            }
            i += 1;
        }
        Ok(Args { pos, flags })
    }

    fn get(&self, f: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|x| x.0 == f)
            .and_then(|x| x.1.as_deref())
    }

    fn all(&self, f: &str) -> Vec<&str> {
        self.flags
            .iter()
            .filter(|x| x.0 == f)
            .filter_map(|x| x.1.as_deref())
            .collect()
    }

    fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x.0 == f)
    }

    fn num(&self, f: &str) -> Result<Option<f32>, String> {
        self.get(f)
            .map(|v| {
                v.trim_end_matches('%')
                    .trim_end_matches("ms")
                    .trim()
                    .parse::<f32>()
                    .map_err(|_| format!("{f}: a number, not {v:?}"))
            })
            .transpose()
    }
}

/// A track by its name (case does not matter).
fn track_id(p: &Project, name: &str) -> Result<u32, String> {
    let n = name.trim();
    p.tracks
        .iter()
        .find(|t| t.name == n)
        .or_else(|| p.tracks.iter().find(|t| t.name.eq_ignore_ascii_case(n)))
        .map(|t| t.id)
        .ok_or_else(|| {
            let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
            format!("no track {n:?} (the tracks: {})", names.join(", "))
        })
}

/// The settings the flags make (a preset first, then the slots and the
/// rest on top).
fn settings(p: &Project, a: &Args) -> Result<Settings, String> {
    let mut s = Settings::default();
    if let Some(name) = a.get("--preset") {
        let pr = api::presets()
            .into_iter()
            .find(|x| x.name.eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| {
                let names: Vec<String> = api::presets().into_iter().map(|x| x.name).collect();
                format!("no preset {name:?} (the presets: {})", names.join(", "))
            })?;
        s.slots = super::preset_slots(&pr);
        s.detect = super::Detect::of_api(&pr.detect);
        if pr.split && s.slots.len() > 1 {
            s.split = Split::Auto(s.slots.len());
        }
    }
    let named = a.all("--slot");
    if !named.is_empty() {
        s.slots.clear();
        for (i, x) in named.iter().enumerate() {
            let (name, src) = x.split_once('=').ok_or(format!(
                "--slot {x:?}: NAME=SOURCE (synth:sub, a file or folder, kit:KIT#PIECE ...)"
            ))?;
            api::load(src.trim(), p.sample_rate as f32)
                .map_err(|e| format!("--slot {x:?}: {e}"))?;
            let mut set = SlotSet::new(i, src.trim());
            set.name = name.trim().to_uppercase();
            set.note = super::note_for(&set.name, i);
            s.slots.push(set);
        }
    }
    if s.slots.len() > super::MAX_SLOTS {
        return Err(format!("{} slots at most", super::MAX_SLOTS));
    }
    if let Some(m) = a.get("--mode") {
        let m = Mode::parse(m).ok_or(format!("--mode {m:?}: layer, replace or fill"))?;
        for x in s.slots.iter_mut() {
            x.mode = m;
        }
    }
    if let Some(n) = a.get("--auto-split") {
        let n: usize = n
            .trim()
            .parse()
            .map_err(|_| format!("--auto-split {n:?}: a number of groups"))?;
        if !(2..=super::MAX_SLOTS).contains(&n) {
            return Err(format!("--auto-split: 2 to {} groups", super::MAX_SLOTS));
        }
        // A slot per group: the ones not named play SYNTH layers.
        while s.slots.len() < n {
            let i = s.slots.len();
            s.slots.push(SlotSet::new(i, "synth:tom"));
        }
        s.split = Split::Auto(n);
    }
    if let Some(v) = a.num("--sensitivity")? {
        s.detect.sensitivity = (v / 100.0).clamp(0.0, 1.0);
    }
    if let Some(v) = a.num("--retrigger")? {
        s.detect.retrigger_ms = v.clamp(1.0, 500.0);
    }
    if let Some(v) = a.num("--flam")? {
        s.detect.flam_ms = v.clamp(0.0, 100.0);
    }
    if let Some(v) = a.num("--mix")? {
        s.mix = (v / 100.0).clamp(0.0, 1.0);
    }
    if let Some(k) = a.get("--key") {
        s.key = Some(track_id(p, k)?);
    }
    Ok(s)
}

/// The command (its output, or why not).
pub fn run_text(args: &[String], check_open: bool) -> Result<String, String> {
    let a = Args::parse(args)?;
    let dir = a
        .pos
        .first()
        .map(PathBuf::from)
        .ok_or("which project? (its folder)")?;
    let mut p = crate::project::load(&dir, false)?;
    let names = a
        .get("--tracks")
        .or(a.get("--track"))
        .ok_or("--tracks \"A,B\" (or --track NAME)")?;
    let picked: Vec<u32> = names
        .split(',')
        .filter(|x| !x.trim().is_empty())
        .map(|x| track_id(&p, x))
        .collect::<Result<_, _>>()?;
    let sel = match a.get("--range") {
        Some(r) => {
            let (x, y) = r
                .split_once(':')
                .ok_or(format!("--range {r:?}: BEAT:BEAT"))?;
            let x: f64 = x
                .trim()
                .parse()
                .map_err(|_| format!("--range {r:?}: BEAT:BEAT"))?;
            let y: f64 = y
                .trim()
                .parse()
                .map_err(|_| format!("--range {r:?}: BEAT:BEAT"))?;
            if y <= x {
                return Err(format!("--range {r:?}: the end after the start"));
            }
            Some((x, y))
        }
        None => None,
    };
    let mut take = super::take_of(&p, &picked, picked.first().copied(), &[], sel)?;
    if take.tracks.len() < picked.len() {
        return Err("--tracks: audio tracks with recorded audio".into());
    }
    take.guide = match a.get("--guide") {
        None => Guide::Sum,
        Some(g) if g.eq_ignore_ascii_case("sum") => Guide::Sum,
        Some(g) => {
            let id = track_id(&p, g)?;
            if !take.tracks.contains(&id) {
                return Err(format!("--guide {g:?}: one of --tracks (or sum)"));
            }
            take.home = id;
            Guide::Track(id)
        }
    };
    let s = settings(&p, &a)?;
    let to = match a.get("--to") {
        Some(t) => To::parse(t).ok_or(format!(
            "--to {t:?}: plugin, audio, audio-per-slot, midi or replace"
        ))?,
        None => To::Audio,
    };
    let apply = a.has("--apply");
    if apply && check_open {
        crate::timingcli::refuse_if_open(&dir)?;
    }
    let (r, hits, classifier) = super::hits(&dir, &p, &take, &s)?;
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let name = |id: u32| p.track(id).map(|t| t.name.clone()).unwrap_or_default();
    let tracks: Vec<String> = take.tracks.iter().map(|t| name(*t)).collect();
    let b0 = tm.sample_to_beat(take.span.0 as f64);
    let b1 = tm.sample_to_beat(take.span.1 as f64);
    let mut text = format!(
        "trigger: {} (guide: {}), {} to {}, {} {}\n",
        tracks.join(", "),
        match take.guide {
            Guide::Sum => "the sum".to_string(),
            Guide::Track(t) => name(t),
        },
        tm.format(b0),
        tm.format(b1),
        s.slots.len(),
        if s.slots.len() == 1 { "slot" } else { "slots" }
    );
    for (k, x) in s.slots.iter().enumerate() {
        text.push_str(&format!(
            "  slot {} {}: {} ({}, note {})\n",
            k + 1,
            x.name,
            x.source,
            x.mode.name(),
            x.note
        ));
    }
    // The hits per song (or part) and per slot.
    let slot_names: Vec<String> = s.slots.iter().map(|x| x.name.clone()).collect();
    text.push_str(&format!(
        "| song | hits | {} | none |\n",
        slot_names.join(" | ")
    ));
    text.push_str(&format!(
        "|---|---|{}---|\n",
        "---|".repeat(slot_names.len())
    ));
    for sec in crate::quantize::sections(&p, b0, b1) {
        let inside: Vec<api::Hit> = hits
            .iter()
            .filter(|h| {
                let b = tm.sample_to_beat(take.span.0 as f64 + h.pos);
                b >= sec.start && b < sec.end
            })
            .copied()
            .collect();
        let per = super::per_slot(&inside, s.slots.len());
        let cells: Vec<String> = per.iter().map(|n| n.to_string()).collect();
        text.push_str(&format!(
            "| {} | {} | {} |\n",
            sec.name,
            inside.len(),
            cells.join(" | ")
        ));
    }
    if a.has("--list") {
        for h in &hits {
            let at = take.span.0 as f64 + h.pos;
            text.push_str(&format!(
                "  {}  sample {:.2}  vel {:.2}  {}\n",
                tm.format(tm.sample_to_beat(at)),
                at,
                h.velocity,
                match h.class {
                    None => "every slot".to_string(),
                    Some(c) => slot_names
                        .get(c as usize)
                        .cloned()
                        .unwrap_or_else(|| "none".into()),
                }
            ));
        }
    }
    if !apply {
        text.push_str(&format!(
            "{} hits (a dry run: --apply makes {})\n",
            hits.len(),
            to.name()
        ));
        return Ok(text);
    }
    let job = Job {
        take,
        settings: s,
        to,
    };
    let f = super::Found {
        read: r,
        hits,
        classifier,
    };
    let (op, say, _) = super::make_found(&dir, &p, &job, &f, &mut |_| {})?;
    crate::ops::apply(&mut p, &op)?;
    crate::timingcli::save_with_version(&dir, &p)?;
    text.push_str(&format!(
        "{say}; the project as it was is kept as a version\n"
    ));
    Ok(text)
}

/// `nirudaw trigger ...`: prints the result, 1 on an error.
pub fn run(args: &[String]) -> i32 {
    match run_text(args, true) {
        Ok(t) => {
            print!("{t}");
            0
        }
        Err(e) => {
            eprintln!("nirudaw: {e}");
            1
        }
    }
}
