//! The five-step flow's actions on the app (0.60): moving between the
//! steps, the release kind and destinations, "what bothers you" with its
//! level matched A/B, the versions (kept at every render, restored,
//! compared), the client package and the client's feedback read back as
//! notes. The rules are `nirumasterlab_core::flow`, `versions` and
//! `client`; the page is `lab/start.rs`. Every change of the project is
//! an undo step; every change of the sound goes through `App::audition`
//! (heard at once, logged, level matched) or `App::edit_sound`.
use crate::lab::app::App;
use nirumasterlab_core::client::{self, ClientInfo, ClientTrack};
use nirumasterlab_core::codec::{self, Mp3Mode};
use nirumasterlab_core::easy::STYLES;
use nirumasterlab_core::flow::{self, Bother, Dest, Facts, Kind, Step};
use nirumasterlab_core::params::*;
use nirumasterlab_core::versions;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;

/// SOUND has not played the suggestion yet (a project with no style:
/// it plays when SOUND shows and the mixes are measured).
static SOUND_WAITS: AtomicBool = AtomicBool::new(true);
/// The step on screen (`usize::MAX`: where the flow opens, decided when
/// it is first shown).
static STEP: AtomicUsize = AtomicUsize::new(usize::MAX);
/// A render started from DELIVER opens its folder when it is done.
static OPEN_AFTER: AtomicBool = AtomicBool::new(false);
/// The complaints' A/B: 0 with the fixes (B), 1 without (A).
static WITHOUT: AtomicU8 = AtomicU8::new(0);
/// The two versions compared (0: none) and the one heard last.
static CMP_A: AtomicU32 = AtomicU32::new(0);
static CMP_B: AtomicU32 = AtomicU32::new(0);
static CMP_ON: AtomicU32 = AtomicU32::new(0);

/// A new project: the flow opens where it should, the A/B is off.
pub fn reset() {
    STEP.store(usize::MAX, Ordering::Relaxed);
    WITHOUT.store(0, Ordering::Relaxed);
    CMP_A.store(0, Ordering::Relaxed);
    CMP_B.store(0, Ordering::Relaxed);
    CMP_ON.store(0, Ordering::Relaxed);
    SOUND_WAITS.store(true, Ordering::Relaxed);
}

/// Whether A (without the fixes) plays.
pub fn without() -> bool {
    WITHOUT.load(Ordering::Relaxed) == 1
}

/// The versions compared (numbers; 0: none) and the one heard last.
pub fn compared() -> (u32, u32, u32) {
    (
        CMP_A.load(Ordering::Relaxed),
        CMP_B.load(Ordering::Relaxed),
        CMP_ON.load(Ordering::Relaxed),
    )
}

/// Open a folder or file in the desktop's program (never in tests or
/// the pictures: `NIRUMASTERLAB_NO_OPEN`).
pub fn open_path(p: &Path) {
    if std::env::var_os("NIRUMASTERLAB_NO_OPEN").is_some() || cfg!(test) {
        return;
    }
    let _ = std::process::Command::new("xdg-open")
        .arg(p)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// The parameters a set of complaints moves.
fn touched(list: &[Bother]) -> Vec<usize> {
    let mut v: Vec<usize> = list
        .iter()
        .flat_map(|b| b.moves().iter().map(|m| m.0))
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

impl App {
    /// What the flow needs to know that the project does not say.
    pub fn flow_facts(&self) -> Facts {
        let p = self.project_sound();
        let key = crate::lab::easy_ops::key_of(&p);
        let measured = self.measured();
        let st = self.state();
        let n = st.project.tracks.len();
        let files_ok = (0..n).all(|i| st.info(i).is_none_or(|x| x.error.is_empty()));
        Facts {
            files_ok,
            measured,
            rendered: st.outcome.is_some() && st.rendered_key == key,
        }
    }

    /// The songs' lengths (seconds, their clips joined), in album order:
    /// a track with track markers counts one song per marker more.
    pub fn flow_lengths(&self) -> Vec<f64> {
        let st = self.state();
        let lay = st.layout();
        nirumasterlab_core::timeline::song_spans(&st.project, &lay)
            .iter()
            .map(|s| (s.end - s.start).max(0.0))
            .collect()
    }

    /// The tracks' lengths (seconds; a track holding several songs is
    /// one), in the order of `project.tracks`.
    fn track_lengths(&self) -> Vec<f64> {
        let st = self.state();
        st.layout()
            .tracks
            .iter()
            .map(|s| (s.end - s.start).max(0.0))
            .collect()
    }

    /// The step on screen.
    pub fn flow_step(&self) -> Step {
        let k = STEP.load(Ordering::Relaxed);
        if k != usize::MAX {
            return Step::from_index(k);
        }
        let f = self.flow_facts();
        let s = flow::first_open(&self.state().project, &f);
        STEP.store(s.index(), Ordering::Relaxed);
        s
    }

    /// Show a step (when it can be entered: everything after FILES needs
    /// songs). Entering SOUND with no style yet takes the one the mixes
    /// suggest, heard at once.
    pub fn flow_go(&self, s: Step) {
        if !flow::can_enter(s, &self.state().project) {
            self.status("Add the mixes first (step 1)");
            return;
        }
        let was = self.flow_step();
        STEP.store(s.index(), Ordering::Relaxed);
        if was != s {
            crate::lab::start::reset_focus();
        }
        if s == Step::Sound {
            self.flow_enter_sound();
        }
        self.changed();
    }

    /// NEXT: the step counts as seen (kept in the project, not an undo
    /// step), then the next one.
    pub fn flow_next(&self) {
        let cur = self.flow_step();
        let next = {
            let mut st = self.state();
            let seen = st.project.flow.seen[cur.index()];
            let n = flow::go_next(&mut st.project, cur);
            if !seen && cur != Step::Files && cur != Step::Deliver {
                st.dirty = true;
            }
            n
        };
        if next == cur && cur == Step::Files {
            self.status("Add the mixes first: drop them on the window or press ADD FILES");
        }
        self.flow_go(next);
    }

    pub fn flow_back(&self) {
        let cur = self.flow_step();
        self.flow_go(flow::go_back(cur));
    }

    /// SOUND opened: the suggestion when nothing is chosen yet.
    fn flow_enter_sound(&self) {
        if !self.state().project.style.trim().is_empty() {
            SOUND_WAITS.store(false, Ordering::Relaxed);
            return;
        }
        match self.suggestion() {
            Some(s) => {
                SOUND_WAITS.store(false, Ordering::Relaxed);
                let t = self.state().qs_target.unwrap_or(s.target);
                self.audition_style(s.style, t);
                self.status(&format!(
                    "The mixes suggest {}, {}: playing it. Try the others with [ and ]",
                    STYLES[s.style].name,
                    t.name()
                ));
            }
            None => self.status("The mixes are being measured: the suggestion comes in a moment"),
        }
    }

    /// SOUND on screen before the suggestion was ready (or opened by
    /// itself where the project stands): it plays as soon as it is (the
    /// page asks while it is drawn).
    pub fn flow_sound_ready(&self) {
        if SOUND_WAITS.load(Ordering::Relaxed)
            && self.flow_step() == Step::Sound
            && self.suggestion().is_some()
        {
            self.flow_enter_sound();
        }
    }

    /// A style chosen in SOUND (heard at once): the complaints start over.
    pub fn flow_style(&self, style: usize) {
        let t = self
            .state()
            .qs_target
            .unwrap_or(STYLES[style.min(STYLES.len() - 1)].default);
        self.audition_style(style, t);
        let mut st = self.state();
        st.project.flow.bothers.clear();
        st.project.flow.base.clear();
        WITHOUT.store(0, Ordering::Relaxed);
    }

    /// Single, EP or album (None: from the lengths), one undo step.
    pub fn flow_kind(&self, k: Option<Kind>) {
        let key = k.map(|k| k.key().to_string()).unwrap_or_default();
        self.edit("Release kind", |p, _| p.album.kind = key);
    }

    /// Tick or untick where it goes, one undo step: the deliverables
    /// follow (`flow::set_destination`).
    pub fn flow_dest(&self, d: Dest) {
        let on = !flow::destinations(&self.state().project).contains(&d);
        self.edit(
            &format!("Release on: {} {}", d.name(), if on { "on" } else { "off" }),
            |p, _| {
                flow::set_destination(p, d, on);
                if nirumasterlab_core::easy::is_default_folder(&p.deliver.folder)
                    && p.path.is_none()
                {
                    p.deliver.folder = nirumasterlab_core::easy::MASTERS_FOLDER.into();
                }
            },
        );
    }

    /// Tick or untick a complaint: the master moves from the sound before
    /// the first tick (kept as A), heard at once and level matched.
    pub fn flow_bother(&self, b: Bother) {
        let now = {
            let mut v = self.shared.snapshot();
            neutral_listening(&mut v);
            v
        };
        let (old, base0) = {
            let st = self.state();
            (
                st.project.flow.bothers.clone(),
                st.project.flow.base.clone(),
            )
        };
        let base = if old.is_empty() || base0.len() != COUNT {
            now
        } else {
            base0
        };
        let mut list = old.clone();
        flow::toggle_bother(&mut list, b);
        let target = flow::with_bothers(&base, &list);
        let mut idx = touched(&old);
        idx.extend(touched(&list));
        let label = if list.is_empty() {
            "What bothers you: nothing".to_string()
        } else {
            let names: Vec<String> = list.iter().map(|b| b.name().to_lowercase()).collect();
            format!("Fixed: {}", names.join(", "))
        };
        let keep_base = if list.is_empty() {
            Vec::new()
        } else {
            base.clone()
        };
        self.audition(&label, None, |p, m| {
            for &i in &idx {
                if !PARAMS[i].keep {
                    m[i] = target[i];
                }
            }
            p.flow.bothers = list;
            p.flow.base = keep_base;
        });
        WITHOUT.store(0, Ordering::Relaxed);
    }

    /// The complaints' A/B: A the sound before them, B with them, each
    /// heard level matched (the listening log measures both).
    pub fn flow_ab(&self, without: bool) {
        let (list, base) = {
            let st = self.state();
            (
                st.project.flow.bothers.clone(),
                st.project.flow.base.clone(),
            )
        };
        if list.is_empty() || base.len() != COUNT {
            self.status("Tick what bothers you first: A/B then compares without and with");
            return;
        }
        let values = if without {
            base.clone()
        } else {
            flow::with_bothers(&base, &list)
        };
        let idx = touched(&list);
        let label = if without {
            "A: without the fixes"
        } else {
            "B: with the fixes"
        };
        self.audition(label, None, |_, m| {
            for &i in &idx {
                if !PARAMS[i].keep {
                    m[i] = values[i];
                }
            }
        });
        WITHOUT.store(without as u8, Ordering::Relaxed);
    }

    /// The + MARKER button: a new song starts at the playhead inside the
    /// file it plays (a track marker, as SONG START and Shift+M on the
    /// Timeline), one undo step. The new song is selected so its title
    /// can be typed at once.
    pub fn flow_marker(&self) {
        self.add_track_marker();
    }

    /// Select song `n` (0 based, album order) in the TRACKS AND JOINS
    /// table: its track, and its marker when it starts inside one.
    pub fn select_song(&self, n: usize) {
        let Some((i, k)) = self.state().project.songs().get(n).copied() else {
            return;
        };
        self.select(i);
        self.state().marker = k.checked_sub(1).map(|m| (i, m));
        self.changed();
    }

    // ------------------------------------------------------------ versions

    /// The album's loudness from the measured masters (LUFS).
    fn album_lufs(&self) -> Option<f32> {
        let lens = self.track_lengths();
        let st = self.state();
        let v: Vec<(f32, f64)> = (0..st.project.tracks.len())
            .filter_map(|i| {
                st.info(i)
                    .and_then(|x| x.master.as_ref())
                    .map(|m| (m.integrated, lens.get(i).copied().unwrap_or(0.0)))
            })
            .collect();
        let l = nirumasterlab_core::deliver::album_loudness(&v);
        l.is_finite().then_some(l)
    }

    /// Keep the settings now as a version (the newest one when nothing
    /// changed since), one undo step. Gives its number.
    pub fn keep_version(&self, note: &str) -> u32 {
        let now = self.project_now();
        let created = nirumasterlab_core::render::now_local().0;
        let lufs = self.album_lufs();
        let folder = {
            let st = self.state();
            let key = crate::lab::easy_ops::key_of(&now);
            st.outcome
                .as_ref()
                .filter(|_| st.rendered_key == key)
                .map(|o| o.folder.to_string_lossy().to_string())
                .unwrap_or_default()
        };
        let mut n = 0;
        let before = self.state().project.versions.clone();
        self.edit("Keep version", |p, _| {
            p.master = now.master.clone();
            p.preset = now.preset.clone();
            n = versions::keep(p, note, &created, lufs, &folder);
        });
        if n == 0 {
            // Nothing changed at all (the same settings, note and folder).
            n = before.last().map(|v| v.number).unwrap_or(0);
        }
        n
    }

    /// The note of version `n` (one undo step).
    pub fn set_version_note(&self, n: u32, note: &str) {
        let note = note.trim().to_string();
        self.edit("Version note", |p, _| {
            if let Some(v) = p.versions.iter_mut().find(|v| v.number == n) {
                v.note = note;
            }
        });
    }

    /// Go back to version `n`: every setting as it was (one undo step).
    pub fn restore_version(&self, n: u32) {
        let cur = self.project_now();
        let Some(v) = versions::find(&cur, n).cloned() else {
            return;
        };
        match versions::restore(&cur, &v) {
            Ok(q) => {
                let preset = q.preset.clone();
                self.edit_sound(&format!("Back to {}", v.label()), Some(&preset), |p, m| {
                    *m = q.master.clone();
                    *p = q;
                });
                self.status(&format!(
                    "Back to {}: every setting as it was ({})",
                    v.label(),
                    if v.note.is_empty() {
                        "no note"
                    } else {
                        &v.note
                    }
                ));
            }
            Err(e) => self.status(&format!("{}: {e}", v.label())),
        }
    }

    /// Hear version `n`'s sound (its master and track chains) on the
    /// tracks now, level matched with the others heard.
    pub fn hear_version(&self, n: u32) {
        let (v, path) = {
            let st = self.state();
            (
                versions::find(&st.project, n).cloned(),
                st.project.path.clone(),
            )
        };
        let Some(s) = v.and_then(|v| versions::sound(&v, path.as_deref())) else {
            return;
        };
        let factory = nirumasterlab_core::presets::factory()
            .iter()
            .any(|p| p.name == s.preset);
        let style = nirumasterlab_core::easy::style_of_preset(&s.preset);
        self.audition(&s.name, factory.then_some(s.preset.as_str()), |p, m| {
            for (i, v) in s.master.iter().enumerate().take(COUNT) {
                if !PARAMS[i].keep && !LISTENING.contains(&i) {
                    m[i] = *v;
                }
            }
            if let Some(k) = style {
                p.style = STYLES[k].category.to_string();
            }
            for (t, c) in p.tracks.iter_mut().zip(&s.tracks) {
                t.set_chain(*c);
            }
        });
        CMP_ON.store(n, Ordering::Relaxed);
    }

    /// Pick a version for the comparison (two at most: the newest pick
    /// replaces the older).
    pub fn pick_compare(&self, n: u32) {
        let (a, b, _) = compared();
        if a == n || b == n {
            return;
        }
        CMP_A.store(if b != 0 { b } else { a }, Ordering::Relaxed);
        CMP_B.store(n, Ordering::Relaxed);
        if a == 0 && b == 0 {
            CMP_A.store(n, Ordering::Relaxed);
            CMP_B.store(0, Ordering::Relaxed);
        }
        self.changed();
    }

    /// A/B between the two versions picked (the newest two when none are):
    /// the other one each time.
    pub fn compare_versions(&self) {
        let (mut a, mut b, on) = compared();
        if a == 0 || b == 0 {
            let v: Vec<u32> = self
                .state()
                .project
                .versions
                .iter()
                .map(|v| v.number)
                .collect();
            if v.len() < 2 {
                self.status("Keep two versions first (every render keeps one)");
                return;
            }
            a = v[v.len() - 2];
            b = v[v.len() - 1];
            CMP_A.store(a, Ordering::Relaxed);
            CMP_B.store(b, Ordering::Relaxed);
        }
        self.hear_version(if on == a { b } else { a });
    }

    // ------------------------------------------------------------ render

    /// RENDER from DELIVER: the deliverables, then the folder opens.
    pub fn flow_render(&self, shared: &niruaudio::shared::Shared) {
        if self.rendering.load(Ordering::Relaxed) {
            return;
        }
        OPEN_AFTER.store(true, Ordering::Relaxed);
        crate::lab::views::command(self, crate::lab::views::Cmd::Render, shared);
    }

    // ------------------------------------------------------------ feedback

    /// A filled-in feedback sheet (or any text with times): its comments
    /// become notes at their times, one undo step.
    pub fn import_feedback(&self, path: &Path) {
        let text = match std::fs::read(path) {
            Ok(b) => String::from_utf8_lossy(&b).to_string(),
            Err(e) => {
                self.status(&format!("Cannot read {}: {e}", path.display()));
                return;
            }
        };
        // One title per song, in album order (the feedback sheet's
        // headings count the songs a track marker starts).
        let (titles, last) = {
            let st = self.state();
            let p = &st.project;
            (
                p.songs()
                    .iter()
                    .map(|&(i, k)| p.tracks[i].song_title(k))
                    .collect::<Vec<_>>(),
                p.versions.last().map(|v| v.label()),
            )
        };
        let lens = self.flow_lengths();
        let source = match last {
            Some(l) => format!("client, {l}"),
            None => "client".into(),
        };
        let notes = client::parse_feedback(&text, &titles, &lens, &source);
        if notes.is_empty() {
            self.status("No comments found: one per line, with a time (1:42 too loud)");
            return;
        }
        let n = notes.len();
        let timed = notes.iter().filter(|x| x.start.is_some()).count();
        self.edit("Feedback from the client", |p, _| p.notes.extend(notes));
        self.status(&format!(
            "{n} comments read, {timed} at a time: they are on the timeline and in DELIVER"
        ));
    }

    /// A note dealt with (or not), one undo step.
    pub fn toggle_note_done(&self, k: usize) {
        self.edit("Note done", |p, _| {
            if let Some(n) = p.notes.get_mut(k) {
                n.done = !n.done;
            }
        });
    }

    /// Play from a note's time.
    pub fn play_note(&self, k: usize) {
        let at = {
            let st = self.state();
            let lay = st.layout();
            st.project
                .notes
                .get(k)
                .map(|n| note_time(n, &st.project, &lay).unwrap_or(0.0))
        };
        if let Some(t) = at {
            self.seek_time(t);
            self.ctl.playing.store(true, Ordering::Relaxed);
        }
    }
}

/// Where a note sits on the album's timeline (seconds): the song's
/// start plus the time, or the album time. `n.track` is the album's song
/// number (a track marker starts a song): a track's first song counts
/// from its index 1 (where its file starts), a song from a marker from
/// the marker.
pub fn note_time(
    n: &nirumasterlab_core::client::Note,
    p: &nirumasterlab_core::project::Project,
    lay: &nirumasterlab_core::timeline::Layout,
) -> Option<f64> {
    let t = n.start?;
    if n.track == 0 {
        return Some(t);
    }
    let s = *nirumasterlab_core::timeline::song_spans(p, lay).get(n.track - 1)?;
    if s.song == 0 {
        lay.tracks.get(s.track).map(|x| x.index1 + t)
    } else {
        Some(s.start + t)
    }
}

/// After a render: keep it as a version and open the folder when it was
/// started from DELIVER.
pub fn after_render(a: &App) {
    let n = a.keep_version("");
    if n > 0 {
        a.status(&format!(
            "Rendered and kept as v{n}: add a note of what changed (DELIVER)"
        ));
    }
    if OPEN_AFTER.swap(false, Ordering::Relaxed) {
        let folder = a.state().outcome.as_ref().map(|o| o.folder.clone());
        if let Some(f) = folder {
            open_path(&f);
        }
    }
}

// ---------------------------------------------------------------- client package

/// MP3 320 or V0.
pub fn start_package(a: &Arc<App>, mode: Mp3Mode) {
    let a2 = a.clone();
    a.status("Making the client package...");
    let _ = std::thread::Builder::new()
        .name("nirumasterlab-client".into())
        .spawn(move || {
            match make_package(&a2, mode) {
                Ok(m) => {
                    a2.status(&format!(
                        "Client package: {} (and the .zip beside it)",
                        m.folder.display()
                    ));
                    if let Some(parent) = m.folder.parent() {
                        open_path(parent);
                    }
                }
                Err(e) => a2.status(&e),
            }
            a2.changed();
        });
}

/// The masters to make previews from: the digital WAV (or FLAC) files of
/// the last render, in track order.
fn masters(dir: &Path) -> Vec<PathBuf> {
    let list = |ext: &str| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|d| {
                d.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        p.extension()
                            .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(ext))
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    };
    let wav = list("wav");
    if !wav.is_empty() {
        return wav;
    }
    list("flac")
}

/// The package's description from the project, its version and the
/// render's report.
pub fn package_info(
    p: &nirumasterlab_core::project::Project,
    report: &nirumasterlab_core::report::Report,
    lengths: &[f64],
    mode: Mp3Mode,
    version: u32,
) -> ClientInfo {
    let created = nirumasterlab_core::render::now_local().0;
    let kind = flow::kind_of(p, lengths).name().to_string();
    let v = versions::find(p, version);
    let mut listen_for = Vec::new();
    if !p.flow.bothers.is_empty() {
        let names: Vec<String> = p
            .flow
            .bothers
            .iter()
            .map(|b| b.name().to_lowercase())
            .collect();
        listen_for.push(format!("What was fixed: {}.", names.join(", ")));
    }
    for n in p.notes.iter().filter(|n| !n.done) {
        listen_for.push(format!(
            "Your note{}{}: {}",
            if n.track > 0 {
                format!(" on song {}", n.track)
            } else {
                String::new()
            },
            if n.start.is_some() {
                format!(" at {}", n.when())
            } else {
                String::new()
            },
            n.text
        ));
    }
    // The album tracks: one per song (a track marker starts a song, cut
    // on its sample when the files are written).
    let songs = p.by_song();
    let tracks = songs
        .tracks
        .iter()
        .enumerate()
        .map(|(k, t)| {
            let row = report.rows.get(k);
            let a = row.map(|r| r.a.clone()).unwrap_or_default();
            let join = if k == 0 {
                String::new()
            } else if t.crossfade > 0.0 {
                format!("{:.1} s crossfade", t.crossfade)
            } else if t.gap > 0.0 {
                format!("{:.1} s gap", t.gap)
            } else {
                "no gap".into()
            };
            ClientTrack {
                number: k + 1,
                title: t.name(),
                seconds: row
                    .map(|r| r.seconds)
                    .unwrap_or_else(|| lengths.get(k).copied().unwrap_or(0.0)),
                lufs: a.integrated,
                true_peak: a.true_peak,
                plr: a.plr,
                file: client::track_file(k + 1, &t.name()),
                join,
            }
        })
        .collect();
    ClientInfo {
        artist: p.album.artist.clone(),
        title: if p.album.title.trim().is_empty() {
            "Untitled".into()
        } else {
            p.album.title.clone()
        },
        kind,
        year: p.album.year.clone(),
        version: v.map(|v| v.label()).unwrap_or_default(),
        version_note: v.map(|v| v.note.clone()).unwrap_or_default(),
        history: p
            .versions
            .iter()
            .map(|v| (v.label(), v.created.clone(), v.note.clone()))
            .collect(),
        created,
        format: match mode {
            Mp3Mode::V0 => "MP3 V0".into(),
            _ => "MP3 320 kbit/s".into(),
        },
        destinations: flow::destinations(p)
            .iter()
            .map(|d| d.name().to_string())
            .collect(),
        listen_for,
        tracks,
    }
}

/// Make the client package now: from the last render's digital masters
/// (render first), into the render's folder.
pub fn make_package(a: &App, mode: Mp3Mode) -> Result<client::Made, String> {
    if !a.flow_facts().rendered {
        return Err(
            "Render first: the previews are made from the masters of these settings".into(),
        );
    }
    let n = a.keep_version("");
    let (folder, report, p) = {
        let st = a.state();
        let o = st.outcome.as_ref().ok_or("Render first")?;
        (
            o.folder.clone(),
            o.reports.iter().find(|r| r.kind == "Digital").cloned(),
            st.project.clone(),
        )
    };
    let report = report.ok_or(
        "The render made no digital masters: tick Bandcamp or Streaming (step 2) and render",
    )?;
    let files = masters(&folder.join("Digital"));
    if files.len() < p.songs().len() {
        return Err("The Digital folder misses masters: render again".into());
    }
    if !codec::have_lame() && !codec::ffmpeg_has_mp3() {
        return Err("MP3 previews need lame (or ffmpeg with libmp3lame): install it".into());
    }
    let lens = a.flow_lengths();
    let info = package_info(&p, &report, &lens, mode, n);
    let total = info.tracks.len() as u32;
    let encode = |t: &ClientTrack, out: &Path| -> Result<(), String> {
        let src = &files[t.number - 1];
        let tmp;
        let wav = if src
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
        {
            src.clone()
        } else {
            let d = nirumasterlab_core::decode::decode_file(src)?;
            tmp = std::env::temp_dir().join(format!(
                "nirumasterlab-client-{}-{}.wav",
                std::process::id(),
                t.number
            ));
            let refs: Vec<&[f32]> = d.channels.iter().map(|c| c.as_slice()).collect();
            nirumasterlab_core::wav::write_file(
                &tmp,
                d.rate,
                &refs,
                nirumasterlab_core::wav::SampleFormat::Int24,
                &Default::default(),
            )
            .map_err(|e| e.to_string())?;
            tmp.clone()
        };
        let tags = codec::Id3 {
            title: t.title.clone(),
            artist: p.album.artist.clone(),
            album: info.title.clone(),
            album_artist: p.album.artist.clone(),
            year: p.album.year.clone(),
            track: t.number as u32,
            track_total: total,
            genre: p.album.genre.clone(),
            comment: format!("Master {} for listening", info.version),
            ..Default::default()
        };
        let r = codec::encode_mp3(&wav, out, mode, &tags).map(|_| ());
        if wav != *src {
            let _ = std::fs::remove_file(&wav);
        }
        r
    };
    client::write(&folder, &info, &encode)
}
