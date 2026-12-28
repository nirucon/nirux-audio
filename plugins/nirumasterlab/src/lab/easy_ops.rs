//! The easy path's actions on the app: styles and target words, the
//! suggestion from the mixes, the reference match, the fixes of the
//! summary, the deliverable bundles, the quick start's MASTER ALBUM,
//! files dropped on the window and send lists from REAPER. Every change
//! of the sound is one undoable step (`App::edit_sound`), heard at once.
use crate::lab::app::{is_audio, App, MatchRef};
use nirumasterlab_core::analysis::Analysis;
use nirumasterlab_core::easy::{self, Bundle, Target, STYLES};
use nirumasterlab_core::params::*;
use nirumasterlab_core::project::{Match, Project};
use nirumasterlab_core::readiness::{self, Fix, Issue, Status};
use nirumasterlab_core::suggest::{self, Suggestion};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// What a project and its sound are, as a number (the summary uses it to
/// know whether the last render still describes them). Listening (the
/// preview, before/after) and the listening loops are not part of it:
/// they change nothing a render makes.
pub fn key_of(p: &Project) -> u64 {
    let mut q = p.clone();
    neutral_listening(&mut q.master);
    for t in q.tracks.iter_mut() {
        t.listen_loop = None;
    }
    q.snapshots.clear();
    // 0.60: the flow, the versions and the notes change no render.
    q.flow = Default::default();
    q.versions.clear();
    q.feedback.clear();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // The references are for listening: they never change a render.
    q.references.clear();
    q.reference_sel = 0;
    q.to_toml().hash(&mut h);
    h.finish()
}

/// Audio files in a folder (not below it), in natural order.
pub fn audio_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| is_audio(p))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| crate::lab::app::sort_key(&p.to_string_lossy()));
    v
}

/// Dropped paths as mixes: folders give their audio files.
pub fn dropped_mixes(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            out.extend(audio_in(p));
        } else if is_audio(p) {
            out.push(p.clone());
        }
    }
    out
}

impl App {
    /// The project as it sounds now (the master's values in it).
    pub fn project_sound(&self) -> Project {
        let mut p = self.state().project.clone();
        p.master = self.shared.snapshot();
        p.preset = self.shared.preset_name();
        p
    }

    /// The style mastered in: the project's, else its preset's, else
    /// Transparent.
    pub fn style_now(&self) -> usize {
        let p = self.project_sound();
        readiness::style_of(&p).unwrap_or_else(|| easy::style_index("Transparent").unwrap_or(0))
    }

    /// The target word the loudness is at, if any.
    pub fn target_now(&self) -> Option<Target> {
        STYLES[self.style_now()].word_of(self.shared.get(LOUDNESS))
    }

    /// Load a style's preset at a target word.
    pub fn apply_style(&self, style: usize, target: Target) {
        let s = &STYLES[style.min(STYLES.len() - 1)];
        self.edit_sound(
            &format!("{} ({})", s.name, target.name()),
            Some(s.preset),
            |p, m| {
                m[LOUDNESS] = s.lufs_of(target);
                // Between songs: the style's default (Advanced shows it).
                m[LEVEL_MATCH] = if s.album_dynamics { 1.0 } else { 0.0 };
                p.style = s.category.to_string();
            },
        );
        crate::lab::prefs::update(|x| x.style = s.name.to_string());
        self.status(&format!(
            "{}, {} {:.1}",
            s.name,
            target.name(),
            s.lufs_of(target)
        ));
    }

    /// The loudness at a word of the current style.
    pub fn apply_target(&self, t: Target) {
        let s = &STYLES[self.style_now()];
        self.apply_loudness(s.lufs_of(t), t.name());
    }

    /// An exact loudness target (LUFS).
    pub fn apply_loudness(&self, lufs: f32, label: &str) {
        let v = PARAMS[LOUDNESS].sanitize(lufs);
        self.edit_sound(&format!("Target {label}"), None, |_, m| m[LOUDNESS] = v);
        self.status(&format!("Target {v:.1} LUFS"));
    }

    /// The album's features from the mixes measured so far, and a key of
    /// what they were made from.
    fn mix_features(&self) -> (String, Option<suggest::Features>) {
        let st = self.state();
        let mut key = st.project.album.genre.clone();
        let mut v = Vec::new();
        for i in 0..st.project.tracks.len() {
            if let Some(a) = st.info(i).and_then(|x| x.mix.as_ref()) {
                v.push(suggest::features(a));
                key.push_str(&st.keys[i]);
            }
        }
        key.push_str(&format!("#{}", v.len()));
        (key, suggest::album_features(&v))
    }

    /// The suggestion from the mixes (cached until the mixes change).
    pub fn suggestion(&self) -> Option<Suggestion> {
        let (key, f) = self.mix_features();
        if let Some((k, s)) = &self.state().suggestion {
            if *k == key {
                return Some(s.clone());
            }
        }
        let f = f?;
        let genre = self.state().project.album.genre.clone();
        let s = suggest::suggest(&f, &genre);
        self.state().suggestion = Some((key, s.clone()));
        Some(s)
    }

    /// The suggestion for a chosen style (the quick start).
    pub fn suggestion_for(&self, style: usize, target: Target) -> Option<Suggestion> {
        let (_, f) = self.mix_features();
        let f = f?;
        let s = &STYLES[style];
        let values = nirumasterlab_core::presets::factory()
            .into_iter()
            .find(|p| p.name == s.preset)?
            .values;
        Some(suggest::suggest_for(&f, style, &values, target))
    }

    /// Apply a suggestion: its preset and moves, one undoable step.
    pub fn apply_suggestion(&self, s: &Suggestion) {
        let st = &STYLES[s.style];
        let values = s.values.clone();
        self.edit_sound(
            &format!("Suggestion ({})", st.name),
            Some(&s.preset),
            |p, m| {
                for (i, v) in values.iter().enumerate().take(COUNT) {
                    if !PARAMS[i].keep {
                        m[i] = *v;
                    }
                }
                m[LEVEL_MATCH] = if st.album_dynamics { 1.0 } else { 0.0 };
                p.style = st.category.to_string();
            },
        );
        self.status(&format!("Suggestion: {}", st.name));
    }

    /// A fix from the summary, one undoable step, heard at once.
    pub fn apply_fix(&self, fix: &Fix) {
        let mut line = String::new();
        self.edit_sound(&format!("Fix: {}", fix.label()), None, |p, m| {
            line = readiness::apply(fix, p, m);
        });
        self.status(&line);
    }

    /// One-click deliverables.
    pub fn apply_bundle(&self, b: Bundle) {
        self.edit(&format!("Deliverables: {}", b.name()), |p, _| {
            b.apply(&mut p.deliver);
            if easy::is_default_folder(&p.deliver.folder) && p.path.is_none() {
                p.deliver.folder = easy::MASTERS_FOLDER.into();
            }
        });
        crate::lab::prefs::update(|x| x.bundle = b.key().into());
        self.status(b.name());
    }

    /// Where this project's masters go (the render adds the formats).
    pub fn masters_dir(&self) -> PathBuf {
        let st = self.state();
        let album =
            nirumasterlab_core::render::file_name(if st.project.album.title.trim().is_empty() {
                "Album"
            } else {
                st.project.album.title.trim()
            });
        st.project.out_dir().join(album)
    }

    // ------------------------------------------------------------ matching

    /// The album master's long-term spectrum (the tracks' measured masters,
    /// by length) and its loudness.
    pub fn album_master(&self) -> Option<(Vec<(f32, f32)>, f32)> {
        let st = self.state();
        let mut parts = Vec::new();
        for i in 0..st.project.tracks.len() {
            let Some(inf) = st.info(i) else { continue };
            let Some(m) = inf.master.as_ref() else {
                continue;
            };
            if inf.tonal.is_empty() {
                continue;
            }
            parts.push((inf.tonal.clone(), m.seconds, m.integrated));
        }
        let (s, l) = nirumasterlab_core::refmatch::combine(&parts);
        (!s.is_empty()).then_some((s, l))
    }

    /// The reference to match: one made for matching, else the album's
    /// reference track.
    pub fn match_reference(&self) -> Option<MatchRef> {
        let st = self.state();
        if let Some(m) = &st.match_ref {
            return Some(m.clone());
        }
        let i = st.loaded_ref?;
        let lufs = st.ref_loudness?;
        if st.ref_spectrum.is_empty() {
            return None;
        }
        let src = st.project.references.get(i)?.clone();
        Some(MatchRef {
            label: Path::new(&src)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            source: st.project.resolve(&src).to_string_lossy().to_string(),
            spectrum: st.ref_spectrum.clone(),
            lufs,
        })
    }

    /// Match the tonal balance and the loudness of the reference at
    /// `amount` (0 to 1): one undoable step.
    pub fn match_now(&self, amount: f32) {
        let Some(r) = self.match_reference() else {
            self.status("Choose a reference first");
            return;
        };
        let Some((master, _)) = self.album_master() else {
            self.status("Still measuring the masters");
            return;
        };
        let current = self.state().project.matched.db();
        let gains = nirumasterlab_core::refmatch::match_gains(&master, &r.spectrum, &current);
        let a = amount.clamp(0.0, 1.0);
        self.edit_sound(&format!("Match {}", r.label), None, |p, m| {
            let base = if p.matched.gains.is_empty() {
                m[LOUDNESS]
            } else {
                p.matched.base_lufs
            };
            p.matched = Match {
                gains: gains.to_vec(),
                amount: a,
                source: r.source.clone(),
                lufs: r.lufs,
                base_lufs: base,
            };
            m[LOUDNESS] = nirumasterlab_core::refmatch::loudness_target(base, r.lufs, a);
        });
        self.status(&format!("Matched at {:.0} %", a * 100.0));
    }

    /// The match's amount (tone and loudness together).
    pub fn set_match_amount(&self, amount: f32) {
        let a = amount.clamp(0.0, 1.0);
        self.edit_sound("Match amount", None, |p, m| {
            if p.matched.gains.is_empty() {
                return;
            }
            p.matched.amount = a;
            m[LOUDNESS] = nirumasterlab_core::refmatch::loudness_target(
                p.matched.base_lufs,
                p.matched.lufs,
                a,
            );
        });
    }

    /// Take the match off (the loudness goes back to before it).
    pub fn clear_match(&self) {
        self.edit_sound("Clear match", None, |p, m| {
            if !p.matched.gains.is_empty() {
                m[LOUDNESS] = p.matched.base_lufs;
            }
            p.matched = Match::default();
        });
        self.state().match_ref = None;
    }

    // ------------------------------------------------------------ summary

    /// The summary of every deliverable.
    pub fn readiness(&self) -> Vec<Status> {
        let p = self.project_sound();
        let key = key_of(&p);
        let st = self.state();
        let lay = st.layout();
        let lengths: Vec<f64> = lay.tracks.iter().map(|s| s.end - s.start).collect();
        let masters: Vec<Option<&Analysis>> = (0..p.tracks.len())
            .map(|i| st.info(i).and_then(|x| x.master.as_ref()))
            .collect();
        let reports = st
            .outcome
            .as_ref()
            .filter(|_| st.rendered_key == key)
            .map(|o| o.reports.as_slice());
        readiness::summary(&readiness::Input {
            project: &p,
            master: &p.master,
            masters,
            lengths,
            reports,
        })
    }

    /// Whether every track's master is measured.
    pub fn measured(&self) -> bool {
        let st = self.state();
        let n = st.project.tracks.len();
        n > 0 && (0..n).all(|i| st.info(i).is_some_and(|x| x.master.is_some()))
    }

    /// The check of each mix coming in: (track, issues).
    pub fn input_issues(&self) -> Vec<(usize, Vec<Issue>)> {
        let st = self.state();
        let n = st.project.tracks.len();
        let mut rates: Vec<u32> = (0..n)
            .filter_map(|i| st.info(i).and_then(|x| x.probe.as_ref()).map(|p| p.rate))
            .collect();
        rates.sort_unstable();
        let album_rate = rates
            .chunk_by(|a, b| a == b)
            .max_by_key(|g| g.len())
            .map(|g| g[0])
            .unwrap_or(0);
        (0..n)
            .filter_map(|i| {
                let inf = st.info(i)?;
                let a = inf.mix.as_ref()?;
                let (bits, rate) = inf
                    .probe
                    .as_ref()
                    .map(|p| (p.bits, p.rate))
                    .unwrap_or((24, album_rate));
                let mut v = readiness::input_check(a, bits, rate, album_rate);
                // Squashed or clipped and not restored yet: offer Restore
                // (0.15), one undo step like every fix.
                let restored = st
                    .project
                    .tracks
                    .get(i)
                    .is_some_and(|t| t.all_clips().iter().any(|c| c.repair.restore > 0.0));
                for x in v.iter_mut() {
                    if matches!(x.code, "mix.clipped" | "mix.limited") && !restored {
                        x.fix = Some(readiness::Fix::Restore(i));
                    }
                    // 0.60: the places are in this track's own time.
                    if !x.at.is_empty() {
                        for s in x.at.iter_mut() {
                            s.track = Some((i, 0.0));
                        }
                        x.place_fix = readiness::place_fix(x.code, &x.at);
                    }
                }
                (!v.is_empty()).then_some((i, v))
            })
            .collect()
    }

    // ------------------------------------------------------------ quick start

    /// MASTER ALBUM: the style (with the suggestion's moves when the mixes
    /// are measured), the target, the deliverables; then play it.
    pub fn master_album(&self) {
        let (style, target, bundle) = {
            let st = self.state();
            (st.qs_style, st.qs_target, st.qs_bundle)
        };
        if self.state().project.tracks.is_empty() {
            self.status("Add the songs first");
            return;
        }
        let style = style
            .or_else(|| self.suggestion().map(|s| s.style))
            .unwrap_or_else(|| self.style_now());
        let target = target.unwrap_or(STYLES[style].default);
        match self.suggestion_for(style, target) {
            Some(s) => self.apply_suggestion(&s),
            None => self.apply_style(style, target),
        }
        // Between songs as chosen on the Start page (else the style's).
        let qb = self.state().qs_between;
        self.set_between(crate::lab::between::start_value(qb, style));
        let b = bundle.unwrap_or(Bundle::BandcampStreaming);
        self.apply_bundle(b);
        crate::lab::set_page(&self.shared, crate::lab::PAGE_MASTER);
        self.seek_time(0.0);
        self.ctl.playing.store(true, Ordering::Relaxed);
        let s = &STYLES[style];
        self.status(&format!("Mastered: {}, {}", s.name, target.name()));
    }

    /// A new project from the app: the masters folder, the last bundle.
    pub fn new_project(&self) {
        let mut p = Project::default();
        p.deliver.folder = easy::MASTERS_FOLDER.into();
        if let Some(b) = Bundle::parse(&crate::lab::prefs::get().bundle) {
            b.apply(&mut p.deliver);
        }
        self.set_project(p);
        let mut st = self.state();
        st.qs_style = None;
        st.qs_target = None;
        st.qs_bundle = Bundle::parse(&crate::lab::prefs::get().bundle);
        st.qs_between = None;
        st.match_ref = None;
    }

    /// Files dropped on the window: mixes to the album (folders give
    /// their audio files), a project opens.
    pub fn take_drops(&self) {
        for d in self.shared.take_drops() {
            if let Some(p) = d.paths.iter().find(|p| {
                p.extension()
                    .is_some_and(|e| e == nirumasterlab_core::project::EXT)
            }) {
                self.open_project(p);
                continue;
            }
            let files = dropped_mixes(&d.paths);
            if files.is_empty() {
                self.status("No audio files dropped");
                continue;
            }
            let n = files.len();
            self.add_tracks(files);
            self.status(&format!("{n} mixes added"));
        }
    }
}

/// The match's gains in a few words ("+1.2 dB lows, -0.8 dB top").
pub fn describe(g: &[f32]) -> String {
    if g.len() < 9 {
        return "flat".into();
    }
    let low = (g[0] + g[1]) / 2.0;
    let mid = (g[3] + g[4] + g[5]) / 3.0;
    let top = (g[7] + g[8]) / 2.0;
    let part = |v: f32, w: &str| {
        if v.abs() < 0.25 {
            None
        } else {
            Some(format!("{v:+.1} dB {w}"))
        }
    };
    let v: Vec<String> = [part(low, "lows"), part(mid, "mids"), part(top, "top")]
        .into_iter()
        .flatten()
        .collect();
    if v.is_empty() {
        "already close".into()
    } else {
        v.join(", ")
    }
}

/// Measure a reference for matching (worker): an audio file, a folder of
/// masters ("my previous album") or a project (its rendered digital
/// masters when there are any, else its mixes through its own chain).
pub fn match_source(app: &App, path: &Path) {
    app.state().busy = "Measuring the reference".into();
    app.changed();
    let res = measure_source(app, path);
    app.state().busy.clear();
    match res {
        Ok(m) => {
            let label = m.label.clone();
            app.state().match_ref = Some(m);
            let _ = label;
            app.match_now(1.0);
        }
        Err(e) => app.status(&e),
    }
    app.changed();
}

fn spectrum_of(path: &Path) -> Result<nirumasterlab_core::refmatch::Part, String> {
    let d = nirumasterlab_core::decode::decode_file(path)?;
    let rate = d.rate;
    let mut ch = d.channels;
    if ch.is_empty() {
        return Err(format!("{}: no audio", path.display()));
    }
    if ch.len() == 1 {
        let c = ch[0].clone();
        ch.push(c);
    }
    let r = ch.pop().unwrap_or_default();
    let l = ch.pop().unwrap_or_default();
    let secs = l.len() as f64 / rate.max(1) as f64;
    Ok((
        nirumasterlab_core::tonal::long_term_spectrum(&l, &r, rate),
        secs,
        nirumasterlab_core::offline::integrated(&l, &r, rate),
    ))
}

fn measure_source(app: &App, path: &Path) -> Result<MatchRef, String> {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let files: Vec<PathBuf> = if path.is_dir() {
        // A deliverables folder: its Digital masters when it has them.
        let digital = path.join("Digital");
        let v = if digital.is_dir() {
            audio_in(&digital)
        } else {
            audio_in(path)
        };
        v.into_iter().take(40).collect()
    } else if path
        .extension()
        .is_some_and(|e| e == nirumasterlab_core::project::EXT)
    {
        let p = Project::load(path)?;
        let album = nirumasterlab_core::render::file_name(if p.album.title.trim().is_empty() {
            "Album"
        } else {
            p.album.title.trim()
        });
        let digital = p.out_dir().join(album).join("Digital");
        let rendered = audio_in(&digital);
        if rendered.is_empty() {
            return project_masters(app, &p, &name);
        }
        rendered.into_iter().take(40).collect()
    } else {
        vec![path.to_path_buf()]
    };
    if files.is_empty() {
        return Err("No audio files there".into());
    }
    let mut parts = Vec::new();
    for (k, f) in files.iter().enumerate() {
        app.state().busy = format!("Measuring the reference {}/{}", k + 1, files.len());
        app.changed();
        parts.push(spectrum_of(f)?);
    }
    let (spectrum, lufs) = nirumasterlab_core::refmatch::combine(&parts);
    let label = if files.len() > 1 {
        format!("{name} ({} files)", files.len())
    } else {
        name
    };
    Ok(MatchRef {
        label,
        source: path.to_string_lossy().to_string(),
        spectrum,
        lufs,
    })
}

/// A project never rendered: its mixes through its own chain and levels.
fn project_masters(app: &App, p: &Project, name: &str) -> Result<MatchRef, String> {
    use nirumasterlab_core::chain::Profile;
    use nirumasterlab_core::offline::{self, Level};
    let mut parts = Vec::new();
    let n = p.tracks.len();
    for i in 0..n {
        app.state().busy = format!("Mastering the reference project {}/{}", i + 1, n);
        app.changed();
        let (l, r, rate) = nirumasterlab_core::timeline::compose_track(p, i)?;
        let mut v = p.master.clone();
        v[PREVIEW] = 0.0;
        let level = if v[LEVEL_MODE] >= 0.5 {
            Level::Manual
        } else {
            Level::Auto {
                target: v[LOUDNESS] + p.tracks[i].offset,
            }
        };
        let (a, b, _) =
            offline::render_track(&v, Profile::Master, &p.tone_of(i), &l, &r, rate, level);
        parts.push((
            nirumasterlab_core::tonal::long_term_spectrum(&a, &b, rate),
            a.len() as f64 / rate.max(1) as f64,
            offline::integrated(&a, &b, rate),
        ));
    }
    let (spectrum, lufs) = nirumasterlab_core::refmatch::combine(&parts);
    if spectrum.is_empty() {
        return Err("That project has no tracks to match".into());
    }
    Ok(MatchRef {
        label: format!("{name} (project)"),
        source: p
            .path
            .clone()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        spectrum,
        lufs,
    })
}

/// `nirumasterlab --send LIST`: make or update the project, save it, and
/// return it with a line for the status bar.
pub fn send_list(list: &Path) -> Result<(Project, String), String> {
    let text = std::fs::read_to_string(list).map_err(|e| format!("{}: {e}", list.display()))?;
    let s = nirumasterlab_core::sendlist::parse(&text)?;
    let existing = if s.project.exists() {
        Some(Project::load(&s.project)?)
    } else {
        None
    };
    let (mut p, mut what) = nirumasterlab_core::sendlist::apply(&s, existing, easy::MASTERS_FOLDER);
    if p.path.is_none() {
        if let Some(b) = Bundle::parse(&crate::lab::prefs::get().bundle) {
            b.apply(&mut p.deliver);
        }
    }
    p.save(&s.project)?;
    if !s.notes.is_empty() {
        what.push_str(". ");
        what.push_str(&s.notes.join(". "));
    }
    Ok((p, what))
}

/// A job for the worker: what the summary's render key is now.
pub fn mark_render(app: &App, p: &Project) {
    app.state().rendered_key = key_of(p);
}
