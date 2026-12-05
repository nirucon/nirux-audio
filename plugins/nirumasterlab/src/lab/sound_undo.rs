//! Sound changes made outside the app's own actions become undo steps:
//! a knob or switch gesture on Master or Advanced (one step per gesture,
//! a wheel turned on the same knob within a moment is one step), a preset
//! stepped with the LCD arrows, the kit's A/B slots. The worker polls
//! (`App::poll_sound`): the kit's edit queue tells when a gesture is
//! open; once none is, the master's values are compared with the last
//! known ones (`base`) and what differs is one "Sound: ..." step whose
//! state before holds the old values, so Ctrl+Z puts them back.
//!
//! The app's own changes of the sound (styles, fixes, undo itself,
//! snapshots, opening a project) hold an `Applying` guard: the poll
//! waits, and the guard takes the new values as the base when it ends.
use crate::lab::app::{App, SOUND};
use niruaudio::param::ParamInfo;
use niruaudio::shared::Edit;
use nirumasterlab_core::params::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A wheel on the same control within this joins the step before.
pub const JOIN: Duration = Duration::from_millis(1500);

/// What the poll knows between calls.
#[derive(Default)]
struct Track {
    /// The values and preset last taken as the sound (None: not yet).
    base: Option<(Vec<f32>, String)>,
    /// Gestures begun and not ended (parameter ids).
    open: Vec<u32>,
    last_edit: Option<Instant>,
    /// The last step this made: (parameter, its value before, when, the
    /// history depth after it), for joining a wheel's notches.
    last: Option<(usize, f32, Instant, usize)>,
}

static TRACK: Mutex<Option<Track>> = Mutex::new(None);
static APPLYING: AtomicUsize = AtomicUsize::new(0);

fn with<T>(f: impl FnOnce(&mut Track) -> T) -> T {
    let mut g = TRACK.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Track::default))
}

/// Whether a parameter's change is a sound step: the sound's values and
/// Between songs (Level match), not the listening settings.
pub fn undoable(i: usize) -> bool {
    i < COUNT && (!PARAMS[i].keep || i == LEVEL_MATCH)
}

/// "Weight 40 -> 55 %": a value's change in words, the unit once.
pub fn change_words(p: &ParamInfo, from: f32, to: f32) -> String {
    let a = p.format(from);
    let b = p.format(to);
    let unit = |s: &str| s.rsplit_once(' ').map(|x| x.1.to_string());
    let a = match (unit(&a), unit(&b)) {
        (Some(ua), Some(ub)) if ua == ub && a.parse::<f32>().is_err() => {
            a.rsplit_once(' ').map(|x| x.0.to_string()).unwrap_or(a)
        }
        _ => a,
    };
    format!("{} {a} -> {b}", p.name)
}

/// The label of a step from `before` to `now` (values) and the presets.
pub fn label(before: &[f32], now: &[f32], preset_before: &str, preset_now: &str) -> String {
    let diff: Vec<usize> = (0..COUNT.min(before.len()).min(now.len()))
        .filter(|&i| undoable(i) && before[i] != now[i])
        .collect();
    if preset_now != preset_before && !preset_now.is_empty() {
        return format!("{SOUND}preset {preset_now}");
    }
    match diff.as_slice() {
        [i] => format!("{SOUND}{}", change_words(&PARAMS[*i], before[*i], now[*i])),
        [] => format!("{SOUND}no change"),
        v => {
            let names: Vec<&str> = v.iter().take(3).map(|&i| PARAMS[i].name).collect();
            let more = if v.len() > 3 {
                format!(" and {} more", v.len() - 3)
            } else {
                String::new()
            };
            format!("{SOUND}{}{more}", names.join(", "))
        }
    }
}

/// An app action that changes the sound itself (and records its own
/// step, or none): the poll waits until it ends, then takes the values
/// as they are as the base.
pub struct Applying<'a> {
    app: &'a App,
}

impl<'a> Applying<'a> {
    pub fn new(app: &'a App) -> Self {
        APPLYING.fetch_add(1, Ordering::AcqRel);
        Applying { app }
    }
}

impl Drop for Applying<'_> {
    fn drop(&mut self) {
        if APPLYING.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.app.sync_sound_base();
        }
    }
}

impl App {
    /// Take the values as they are as the sound's base (and forget the
    /// queued edits, which the app made itself).
    pub fn sync_sound_base(&self) {
        let mut edits = Vec::new();
        self.shared.take_edits(&mut edits, true);
        let now = self.shared.snapshot();
        let name = self.shared.preset_name();
        with(|t| {
            for e in edits {
                match e {
                    Edit::Begin(id) => t.open.push(id),
                    Edit::End(id) => t.open.retain(|x| *x != id),
                    Edit::Set(..) => {}
                }
            }
            t.base = Some((now, name));
            t.last = None;
        });
    }

    /// One look at the sound (the worker calls this often): a finished
    /// change becomes a step.
    pub fn poll_sound(&self) {
        if APPLYING.load(Ordering::Acquire) > 0 {
            return;
        }
        let mut edits = Vec::new();
        self.shared.take_edits(&mut edits, true);
        let busy = with(|t| {
            if !edits.is_empty() {
                t.last_edit = Some(Instant::now());
            }
            for e in &edits {
                match *e {
                    Edit::Begin(id) => t.open.push(id),
                    Edit::End(id) => {
                        if let Some(k) = t.open.iter().position(|x| *x == id) {
                            t.open.remove(k);
                        }
                    }
                    Edit::Set(..) => {}
                }
            }
            // A gesture whose end never came does not hold steps forever.
            if !t.open.is_empty()
                && t.last_edit
                    .is_some_and(|w| w.elapsed() > Duration::from_secs(20))
            {
                t.open.clear();
            }
            !t.open.is_empty()
        });
        if busy {
            return;
        }
        let now = self.shared.snapshot();
        let name = self.shared.preset_name();
        let Some((base, base_name)) = with(|t| t.base.clone()) else {
            self.sync_sound_base();
            return;
        };
        let diff: Vec<usize> = (0..COUNT)
            .filter(|&i| undoable(i) && base.get(i) != now.get(i))
            .collect();
        if diff.is_empty() {
            if name != base_name {
                with(|t| t.base = Some((now, name)));
            }
            return;
        }
        let mut st = self.state();
        if APPLYING.load(Ordering::Acquire) > 0 {
            return;
        }
        let joined = with(|t| match (t.last, diff.as_slice()) {
            (Some((p, from, when, depth)), [i])
                if p == *i
                    && when.elapsed() < JOIN
                    && depth == st.history.depth()
                    && name == base_name =>
            {
                Some(from)
            }
            _ => None,
        });
        let text = match (joined, diff.as_slice()) {
            (Some(from), [i]) => format!("{SOUND}{}", change_words(&PARAMS[*i], from, now[*i])),
            _ => label(&base, &now, &base_name, &name),
        };
        if joined.is_some() {
            st.history.relabel_last(&text);
        } else {
            let mut before = st.project.clone();
            before.master = base.clone();
            before.preset = base_name.clone();
            st.history.push(&text, &before);
        }
        st.project.master = now.clone();
        st.project.preset = name.clone();
        st.dirty = true;
        let depth = st.history.depth();
        drop(st);
        with(|t| {
            t.last = match diff.as_slice() {
                [i] => Some((*i, joined.unwrap_or(base[*i]), Instant::now(), depth)),
                _ => None,
            };
            t.base = Some((now, name));
        });
        self.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_labels_read_as_words() {
        let mut a = defaults();
        let mut b = a.clone();
        a[WEIGHT] = 40.0;
        b[WEIGHT] = 55.0;
        let l = label(&a, &b, "Doom Weight", "Doom Weight");
        assert!(l.starts_with(SOUND), "{l}");
        assert_eq!(l, format!("{SOUND}Weight +40 -> +55"));
        let g = change_words(&PARAMS[GLUE], 40.0, 55.0);
        assert_eq!(g, "Glue 40 -> 55 %");
        // Listening settings are not steps; Between songs is.
        let mut c = b.clone();
        c[COMPARE] = 1.0;
        assert_eq!(label(&b, &c, "x", "x"), format!("{SOUND}no change"));
        assert!(!undoable(COMPARE) && !undoable(PREVIEW) && !undoable(PLATFORM));
        assert!(undoable(LEVEL_MATCH) && undoable(WEIGHT) && undoable(CEILING));
        let mut d = b.clone();
        d[AIR] = 20.0;
        d[GLUE] = 30.0;
        assert!(label(&b, &d, "x", "x").contains("Air, Glue"));
        assert_eq!(
            label(&b, &d, "Doom Weight", "Epic Doom Hall"),
            format!("{SOUND}preset Epic Doom Hall")
        );
        let w = change_words(&PARAMS[CEILING], -1.0, -0.5);
        assert!(w.starts_with("Ceiling "), "{w}");
    }
}
