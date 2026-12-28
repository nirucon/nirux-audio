//! 1.11.0 tempo-from: TEMPO MAP FROM TRACK's dialog (`crate::tempofrom`
//! does the work; `nirudaw tempo-from` is the same from a shell).
//!
//! Opened from an audio clip's PROCESS > TIME AND PITCH. GUIDE is the
//! tracks the playing is heard on (summed: the clip's track with the
//! tracks of its edit group and of the clips selected with it, or one of
//! them), RANGE where the map changes (the clip or its selection, the
//! song it starts in, or every clip of the guide), SMOOTHING how many
//! bars the tempo follows the playing over, EDGES where the map takes up
//! the playing's offset, SENSITIVITY how soft a hit still counts.
//!
//! The preview shows the old bar lines (thin, above) and the new ones
//! (bright, below) with the guide's hits between them, and the new
//! tempo along the bottom. PREVIEW (Space) plays the guide with a click
//! on the new map, A/B (A) flips to the old one. APPLY sets the map in
//! one undo step (audio keeps its seconds; MIDI, markers, parts and songs
//! keep their bars) and says how far MIDI moved.
use super::*;
use crate::tempo::TempoMap;
use crate::tempofrom as tf;

pub(super) const GUIDE: &str = "GUIDE";
pub(super) const RANGE: &str = "RANGE";
pub(super) const SMOOTH: &str = "SMOOTHING";
pub(super) const EDGES: &str = "EDGES";
pub(super) const SENS: &str = "SENSITIVITY";

/// The longest stretch PREVIEW plays (seconds from the range's start).
const LISTEN_S: f64 = 120.0;

/// GUIDE, RANGE and SENSITIVITY: what a read of the guide is for.
type Key3 = (usize, usize, u32);

/// A read of the guide: the hits over the range (and the sound PREVIEW
/// plays with its start, project samples).
pub(super) struct Read {
    key: Key3,
    on: Vec<tf::Onset>,
    sound: Vec<f32>,
    s0: u64,
}

pub(super) struct State {
    /// GUIDE's choices: the tracks of each.
    pub sets: Vec<Vec<u32>>,
    /// RANGE's choices: beats.
    pub ranges: Vec<(f64, f64)>,
    pub read: Option<Read>,
    rx: Option<(Key3, mpsc::Receiver<Result<Read, String>>)>,
    pub found: Option<Result<tf::Found, String>>,
}

/// The rows (their choices are set when the dialog opens).
pub(super) fn params() -> Vec<Param> {
    vec![
        Param::named(GUIDE, vec!["THIS TRACK".into()]),
        Param::named(RANGE, vec!["THE CLIP".into()]),
        Param::new(SMOOTH, "bars", 1.0, 16.0, tf::SMOOTH_BARS as f32).steps(1.0, 1.0, 0),
        Param::choice(EDGES, &tf::EDGES, 0),
        Param::new(SENS, "%", 0.0, 100.0, 50.0),
    ]
}

fn short(names: &[String]) -> String {
    let all = names.join(", ");
    if all.chars().count() > 34 {
        format!("{} TRACKS", names.len())
    } else {
        all
    }
}

/// The dialog for the clip `r.clip` (None: not an audio clip).
pub(super) fn open(r: &Req, ctx: &Ctx, out: &mut Vec<Action>) -> Option<Dialog> {
    let p = ctx.project;
    let (t, c) = p.find_clip(r.clip)?;
    let ClipData::Audio { frames, .. } = &c.data else {
        out.push(Action::Say("Tempo map from track: an audio clip".into()));
        return None;
    };
    if ctx.tm.free {
        out.push(Action::Say(
            "Tempo map from track: the project is in minutes and seconds (BARS first)".into(),
        ));
        return None;
    }
    // GUIDE: the track, its edit group and the tracks selected with it.
    let across = ACROSS.with(|a| std::mem::take(&mut *a.borrow_mut()));
    let mut ids = vec![t.id];
    if !ctx.status.groups_off {
        ids.extend(crate::groups::mates(p, t.id));
    }
    for id in across {
        if let Some((x, _)) = p.find_clip(id) {
            ids.push(x.id);
        }
    }
    let mut seen = Vec::new();
    ids.retain(|i| {
        let new = !seen.contains(i);
        seen.push(*i);
        new
    });
    let name_of = |id: u32| {
        p.tracks
            .iter()
            .find(|x| x.id == id)
            .map(|x| x.name.clone())
            .unwrap_or_default()
    };
    let mut sets = Vec::new();
    let mut names = Vec::new();
    if ids.len() > 1 {
        sets.push(ids.clone());
        names.push(format!(
            "SUM OF {}",
            short(&ids.iter().map(|i| name_of(*i)).collect::<Vec<_>>())
        ));
    }
    for id in &ids {
        sets.push(vec![*id]);
        names.push(name_of(*id));
    }
    // RANGE: the clip (or its selection), its song, every guide clip.
    let s0 = ctx.tm.beat_to_sample(c.start);
    let (a, b) = r
        .range
        .map(|(a, b)| (a.min(*frames), b.min(*frames)))
        .filter(|(a, b)| b > a)
        .unwrap_or((0, *frames));
    let beat = |f: u64| ctx.tm.sample_to_beat(s0 + f as f64);
    let mut ranges = vec![(beat(a), beat(b))];
    let mut rnames = vec![if (a, b) == (0, *frames) {
        "THE CLIP".to_string()
    } else {
        "THE SELECTION".to_string()
    }];
    if let Some(song) = p
        .songs
        .iter()
        .find(|s| c.start >= s.start - 1e-9 && c.start < s.end)
    {
        ranges.push((song.start, song.end));
        rnames.push(format!("THE SONG {}", song.name.to_uppercase()));
    }
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for x in p.tracks.iter().filter(|x| ids.contains(&x.id)) {
        for k in x.clips.iter().filter(|k| !k.mute) {
            if let ClipData::Audio { frames, .. } = &k.data {
                let ks = ctx.tm.beat_to_sample(k.start);
                lo = lo.min(k.start);
                hi = hi.max(ctx.tm.sample_to_beat(ks + *frames as f64));
            }
        }
    }
    if hi > lo && (lo, hi) != ranges[0] {
        ranges.push((lo, hi));
        rnames.push("EVERY CLIP OF THE GUIDE".into());
    }
    let mut d = Dialog::midi_varispeed(r.clip, &c.name, &t.name, ctx);
    d.tool = Tool::TempoTrack;
    d.midi = false;
    d.params = params();
    d.params[0] = Param::named(GUIDE, names);
    d.params[1] = Param::named(RANGE, rnames);
    d.tt = Some(State {
        sets,
        ranges,
        read: None,
        rx: None,
        found: None,
    });
    d.tt_update(ctx);
    Some(d)
}

/// A click: a short sine burst (higher on the bar's first count).
fn add_click(x: &mut [f32], at: usize, rate: u32, accent: bool) {
    let f = if accent { 1760.0 } else { 1320.0 };
    let n = (0.012 * rate as f64) as usize;
    let amp = if accent { 0.5 } else { 0.32 };
    for k in 0..n {
        let Some(v) = x.get_mut(at + k) else { break };
        let t = k as f64 / rate as f64;
        let env = (1.0 - k as f64 / n as f64).powi(2);
        *v += (amp * env * (std::f64::consts::TAU * f * t).sin()) as f32;
    }
}

/// The guide with a click on the map `time` (project samples from `s0`).
pub(super) fn with_click(sound: &[f32], s0: u64, time: &crate::model::Time, rate: u32) -> Vec<f32> {
    let peak = sound.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let g = if peak > 0.5 { 0.5 / peak } else { 1.0 };
    let mut x: Vec<f32> = sound.iter().map(|v| v * g).collect();
    let tm = TempoMap::new(time, rate);
    let b0 = tm.sample_to_beat(s0 as f64);
    let b1 = tm.sample_to_beat((s0 + sound.len() as u64) as f64);
    let mut b = tm.bar_start(tm.bar_of(b0).0);
    let mut guard = 0;
    while b < b1 && guard < 100_000 {
        guard += 1;
        let q = tm.count_len(b);
        let down = (tm.bar_start(tm.bar_of(b + 1e-9).0) - b).abs() < 1e-6;
        let at = tm.beat_to_sample(b) - s0 as f64;
        if at >= 0.0 {
            add_click(&mut x, at.round() as usize, rate, down);
        }
        b += q.max(1e-3);
    }
    x
}

impl Dialog {
    fn tt_v(&self, label: &str) -> f32 {
        self.params
            .iter()
            .find(|p| p.label == label)
            .map(|p| p.value)
            .unwrap_or(0.0)
    }

    fn tt_key(&self) -> Key3 {
        (
            self.tt_v(GUIDE).round().max(0.0) as usize,
            self.tt_v(RANGE).round().max(0.0) as usize,
            self.tt_v(SENS).round().max(0.0) as u32,
        )
    }

    fn tt_settings(&self) -> tf::Settings {
        tf::Settings {
            smooth_bars: self.tt_v(SMOOTH) as f64,
            edges: tf::Edges::of(self.tt_v(EDGES).round().max(0.0) as usize),
            sens: self.tt_v(SENS) / 100.0,
        }
    }

    /// The range of the RANGE chosen, whole bars of the old map.
    fn tt_range(&self, ctx: &Ctx) -> Option<(f64, f64)> {
        let st = self.tt.as_ref()?;
        let (a, b) = *st.ranges.get(self.tt_key().1)?;
        Some(tf::bar_range(ctx.tm, a, b))
    }

    /// A GUIDE, RANGE or SENSITIVITY changed: read the guide again (on a
    /// worker); SMOOTHING or EDGES: the map again from the hits read.
    pub(super) fn tt_update(&mut self, ctx: &Ctx) {
        let key = self.tt_key();
        let range = self.tt_range(ctx);
        let s = self.tt_settings();
        let Some(st) = self.tt.as_mut() else { return };
        let read_ok = st.read.as_ref().is_some_and(|r| r.key == key);
        if !read_ok {
            if st.rx.as_ref().is_some_and(|r| r.0 == key) {
                return;
            }
            let (Some(tracks), Some((b0, b1))) = (st.sets.get(key.0).cloned(), range) else {
                return;
            };
            let tm = ctx.tm;
            let s0 = tm.beat_to_sample(b0) - 0.25 * tm.samples_per_beat(b0) * tm.count_len(b0);
            let s1 = tm.beat_to_sample(b1) + 0.25 * tm.samples_per_beat(b1) * tm.count_len(b1);
            let (s0, s1) = (s0.max(0.0) as u64, s1.max(0.0) as u64);
            let rate = ctx.project.sample_rate.max(1);
            let l1 = (s0 + (LISTEN_S * rate as f64) as u64).min(s1);
            let (dir, p) = (ctx.dir.to_path_buf(), ctx.project.clone());
            let sens = s.sens;
            let prog = self.prog.clone();
            prog.store(0, std::sync::atomic::Ordering::Relaxed);
            let (tx, rx) = mpsc::channel();
            st.found = None;
            if std::thread::Builder::new()
                .name("nirudaw-tempo-track".into())
                .spawn(move || {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let on = tf::onsets(&dir, &p, &tracks, s0, s1, sens, &mut |f| {
                            prog.store((f * 900.0) as u32, std::sync::atomic::Ordering::Relaxed)
                        })?;
                        let sound = tf::read_sum(&dir, &p, &tracks, s0, l1)?;
                        prog.store(1000, std::sync::atomic::Ordering::Relaxed);
                        Ok(Read { key, on, sound, s0 })
                    }))
                    .unwrap_or_else(|_| Err("the guide could not be read".into()));
                    let _ = tx.send(r);
                })
                .is_ok()
            {
                st.rx = Some((key, rx));
            }
            return;
        }
        let (Some(r), Some((b0, b1))) = (&st.read, range) else {
            return;
        };
        st.found = Some(tf::analyse(
            &ctx.project.time,
            ctx.project.sample_rate,
            &r.on,
            b0,
            b1,
            &s,
        ));
        if self.listen.is_some() {
            self.tt_play(ctx);
        }
    }

    pub(super) fn tt_busy(&self) -> bool {
        self.tt.as_ref().is_some_and(|s| s.rx.is_some())
    }

    pub(super) fn tt_poll(&mut self, ctx: &Ctx) -> bool {
        let Some(st) = self.tt.as_mut() else {
            return false;
        };
        let Some((_, rx)) = &st.rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(r) => {
                st.rx = None;
                match r {
                    Ok(r) => st.read = Some(r),
                    Err(e) => st.found = Some(Err(e)),
                }
                self.tt_update(ctx);
                true
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                st.rx = None;
                true
            }
        }
    }

    pub(super) fn tt_found(&self) -> bool {
        self.tt
            .as_ref()
            .is_some_and(|s| matches!(s.found, Some(Ok(_))))
    }

    pub(super) fn tt_summary(&self, ctx: &Ctx) -> String {
        let Some(st) = &self.tt else {
            return String::new();
        };
        match &st.found {
            _ if st.rx.is_some() => "Listening to the guide ...".into(),
            None => String::new(),
            Some(Err(e)) => e.clone(),
            Some(Ok(f)) => {
                let s = f.summary(ctx.tm);
                let mut c = s.chars();
                match c.next() {
                    Some(x) => x.to_uppercase().collect::<String>() + c.as_str(),
                    None => s,
                }
            }
        }
    }

    /// PREVIEW: the guide with the click on the new map (A/B: the old).
    pub(super) fn tt_play(&mut self, ctx: &Ctx) {
        let (Some(st), Some(new)) = (&self.tt, self.listen) else {
            return;
        };
        let (Some(r), Some(Ok(f))) = (&st.read, &st.found) else {
            return;
        };
        let rate = ctx.project.sample_rate.max(8000);
        let time = if new { &f.time } else { &ctx.project.time };
        let x = with_click(&r.sound, r.s0, time, rate);
        let path = self.tt_listen_path(new);
        if crate::engine::media::write_wav_f32(&path, rate, &[&x]).is_ok() {
            self.sends
                .push(Action::Send(ToEngine::Audition { path: Some(path) }));
        }
    }

    /// The file PREVIEW plays (the new map's click or the old one's).
    pub(super) fn tt_listen_path(&self, new: bool) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "nirudaw-listen-{}-{}-{}.wav",
            std::process::id(),
            self.clip,
            if new { "t" } else { "u" }
        ))
    }

    pub(super) fn tt_apply(&mut self, ctx: &Ctx) -> Option<Vec<Action>> {
        let st = self.tt.as_ref()?;
        let Some(Ok(f)) = &st.found else {
            return None;
        };
        let mut words = tf::midi_words(&tf::midi_moved(ctx.project, &f.time));
        let mut say = format!(
            "Tempo map from track: {} (Ctrl+Z undoes)",
            f.summary(ctx.tm)
        );
        if !words.is_empty() {
            words.truncate(3);
            say.push_str(&format!("; {}", words.join("; ")));
        }
        let mut out = Vec::new();
        if self.listen.is_some() {
            out.push(Action::Send(ToEngine::Audition { path: None }));
        }
        out.push(Action::Op(Op::Retime {
            time: f.time.clone(),
            step: false,
        }));
        out.push(Action::Say(say));
        Some(out)
    }

    pub(super) fn tt_draw_buttons(&self, c: &mut Canvas, l: &Layout, ctx: &Ctx) {
        if !self.tt_found() {
            return;
        }
        let pal = ctx.pal;
        w::button(
            c,
            l.listen,
            pal,
            if self.listen.is_some() {
                "STOP"
            } else {
                "PREVIEW"
            },
            self.hover == Some(Hit::Listen),
            self.listen.is_some(),
        );
        w::button(
            c,
            l.ab,
            pal,
            match self.listen {
                Some(false) => "A/B: OLD MAP",
                _ => "A/B: NEW MAP",
            },
            self.hover == Some(Hit::Ab),
            self.listen == Some(false),
        );
    }

    /// The old and the new bar lines, the guide's hits, the new tempo.
    pub(super) fn tt_draw(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(st) = &self.tt else { return };
        if st.rx.is_some() {
            let p = self.prog.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
            let bar = R::new(pr.x + pr.w * 0.25, pr.cy() - 3.0, pr.w * 0.5, 6.0);
            c.rrect(bar, 3.0, pal.chassis_lo, 1.0);
            c.rrect(
                R::new(bar.x, bar.y, bar.w * p.clamp(0.0, 1.0), 6.0),
                3.0,
                pal.accent,
                0.9,
            );
            return;
        }
        let Some((b0, b1)) = self.tt_range(ctx) else {
            return;
        };
        let rate = ctx.project.sample_rate.max(1);
        let old = ctx.tm;
        let (t0, t1) = (old.beat_to_secs(b0) - 0.2, old.beat_to_secs(b1) + 0.2);
        let x_of = |t: f64| pr.x + ((t - t0) / (t1 - t0).max(1e-6)) as f32 * pr.w;
        let mid = pr.y + pr.h * 0.42;
        let lane = pr.h * 0.72;
        // The hits, the height their level.
        if let Some(r) = &st.read {
            let top = r.on.iter().fold(1e-6f32, |m, o| m.max(o.s));
            for o in &r.on {
                let x = x_of(o.t);
                if x < pr.x || x > pr.right() {
                    continue;
                }
                let h = 4.0 + 14.0 * (o.s / top).sqrt();
                c.line(x, mid - h, x, mid + h, pal.text, 0.35, 1.0);
            }
        }
        let bars = |tm: &TempoMap| {
            let mut v = Vec::new();
            let mut b = b0;
            while b <= b1 + 1e-6 && v.len() < 4000 {
                v.push(tm.beat_to_secs(b));
                let n = tm.next_bar_line(b + 1e-6);
                if n <= b {
                    break;
                }
                b = n;
            }
            v
        };
        let few = |n: usize| (n as f32) < pr.w / 3.0;
        let ob = bars(old);
        if few(ob.len()) {
            for t in &ob {
                let x = x_of(*t).round() + 0.5;
                c.line(x, pr.y + 2.0, x, mid - 2.0, pal.label, 0.7, 1.0);
            }
        }
        if let Some(Ok(f)) = &st.found {
            let nt = TempoMap::new(&f.time, rate);
            let nb = bars(&nt);
            if few(nb.len()) {
                for (k, t) in nb.iter().enumerate() {
                    let x = x_of(*t).round() + 0.5;
                    c.line(x, mid + 2.0, x, pr.y + lane, pal.accent, 1.0, 1.5);
                    if let Some(o) = ob.get(k) {
                        let xo = x_of(*o).round() + 0.5;
                        c.line(xo, mid - 2.0, x, mid + 2.0, pal.accent, 0.5, 1.0);
                    }
                }
            }
            // The new tempo along the bottom.
            let (lo, hi) = (
                f.bpm.0.min(old.bpm_at(b0)) - 1.0,
                f.bpm.1.max(old.bpm_at(b0)) + 1.0,
            );
            let y_of = |bpm: f64| {
                pr.bottom()
                    - 4.0
                    - ((bpm - lo) / (hi - lo).max(1e-6)) as f32 * (pr.bottom() - pr.y - lane - 8.0)
            };
            w::text_in(
                c,
                R::new(pr.x + 6.0, pr.y + lane + 2.0, 300.0, 12.0),
                Face::Sans,
                8.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("NEW TEMPO {:.1} TO {:.1} BPM", f.bpm.0, f.bpm.1),
            );
            let steps = (pr.w / 3.0) as usize;
            let mut last: Option<(f32, f32)> = None;
            for i in 0..=steps {
                let t = t0 + (t1 - t0) * i as f64 / steps.max(1) as f64;
                let bpm = nt.bpm_at(nt.secs_to_beat(t));
                let p = (x_of(t), y_of(bpm));
                if let Some(q) = last {
                    c.line(q.0, q.1, p.0, p.1, pal.accent, 0.9, 1.2);
                }
                last = Some(p);
            }
        }
        w::text_in(
            c,
            R::new(pr.x + 6.0, pr.y + 3.0, 300.0, 12.0),
            Face::Sans,
            8.0,
            Align::Left,
            pal.label,
            1.0,
            "OLD BARS",
        );
        w::text_in(
            c,
            R::new(pr.x + 6.0, mid + 4.0, 300.0, 12.0),
            Face::Sans,
            8.0,
            Align::Left,
            pal.accent,
            1.0,
            "NEW BARS",
        );
    }
}
