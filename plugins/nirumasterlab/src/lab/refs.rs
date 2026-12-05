//! The reference list: add, pick, remove, reorder (kept in the project,
//! with the one chosen), quick keys to switch (Shift+R the next, Alt+R
//! the one before), each reference level matched and started at the
//! same place in the song as the master, and the difference from the
//! chosen one in tone, width and punch (`refdiff`, on the Tonal page).
//!
//! Decoded references are kept (a few) so switching is quick.
use crate::lab::app::{App, Job, Pending};
use crate::lab::player::Clip;
use nirumasterlab_core::analysis::Analysis;
use nirumasterlab_core::decode;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

/// A decoded reference.
pub struct Loaded {
    pub path: PathBuf,
    pub rate: u32,
    pub clip: Arc<Clip>,
    pub lufs: f32,
    pub spectrum: Vec<(f32, f32)>,
    pub analysis: Analysis,
}

/// The references decoded last (newest last).
static CACHE: Mutex<Vec<Arc<Loaded>>> = Mutex::new(Vec::new());
const KEEP: usize = 6;

fn cached(path: &PathBuf, rate: u32) -> Option<Arc<Loaded>> {
    CACHE
        .lock()
        .ok()?
        .iter()
        .find(|x| &x.path == path && x.rate == rate)
        .cloned()
}

/// What is known about the reference `path` (decoded already).
pub fn known(path: &PathBuf) -> Option<Arc<Loaded>> {
    CACHE
        .lock()
        .ok()?
        .iter()
        .rev()
        .find(|x| &x.path == path)
        .cloned()
}

/// Decode and measure a reference at the output's rate (or find it).
pub fn decode_ref(path: &PathBuf, out_rate: u32) -> Result<Arc<Loaded>, String> {
    if let Some(x) = cached(path, out_rate) {
        return Ok(x);
    }
    let d = decode::decode_file(path)?;
    let rate = d.rate;
    let mut ch = d.channels;
    if ch.len() == 1 {
        let c = ch[0].clone();
        ch.push(c);
    }
    let r = ch.pop().unwrap_or_default();
    let l = ch.pop().unwrap_or_default();
    let lufs = nirumasterlab_core::offline::integrated(&l, &r, rate);
    let spectrum = nirumasterlab_core::tonal::long_term_spectrum(&l, &r, rate);
    let analysis = nirumasterlab_core::analysis::analyze(&l, &r, rate);
    let (pl, pr) = if rate == out_rate {
        (l, r)
    } else {
        nirumasterlab_core::src::convert_stereo(&l, &r, rate, out_rate)
    };
    let x = Arc::new(Loaded {
        path: path.clone(),
        rate: out_rate,
        clip: Arc::new(Clip { l: pl, r: pr }),
        lufs,
        spectrum,
        analysis,
    });
    if let Ok(mut c) = CACHE.lock() {
        c.retain(|y| !(y.path == x.path && y.rate == x.rate));
        c.push(x.clone());
        while c.len() > KEEP {
            c.remove(0);
        }
    }
    Ok(x)
}

/// Load reference `i` for playing (the worker's `Job::LoadRef`): level
/// matched, at the master's place in the song when it is heard.
pub fn load_now(app: &App, i: usize) {
    let (path, out_rate) = {
        let st = app.state();
        let Some(p) = st.project.references.get(i) else {
            return;
        };
        (st.project.resolve(p), st.out_rate)
    };
    match decode_ref(&path, out_rate) {
        Ok(x) => {
            app.ctl.set_reference(Some(x.clip.clone()));
            let mut st = app.state();
            st.loaded_ref = Some(i);
            st.ref_loudness = Some(x.lufs);
            st.ref_spectrum = x.spectrum.clone();
            if st.project.reference_sel != i {
                st.project.reference_sel = i;
                st.dirty = true;
            }
            drop(st);
            app.update_ref_gain();
            sync_position(app, x.clip.l.len() as u64);
            app.changed();
        }
        Err(e) => app.status(&format!("{}: {e}", path.display())),
    }
}

/// The master's place in its song (0 to 1), for the reference to start
/// at the same place: the loop's start when there is a loop, else the
/// playhead.
pub fn master_fraction(app: &App) -> Option<f64> {
    let pos = app.playhead();
    let looping = app.looping();
    let st = app.state();
    let lay = st.layout();
    let at = crate::lab::codec_view::listen_loop(&st, &lay, looping)
        .map(|(a, _)| a)
        .unwrap_or(pos);
    let span = lay.tracks.iter().rev().find(|s| at >= s.start)?;
    let len = span.end - span.start;
    (len > 0.0).then(|| ((at - span.start) / len).clamp(0.0, 1.0))
}

/// Put the reference at the master's place in the song (`frames`: the
/// reference's length).
pub fn sync_position(app: &App, frames: u64) {
    if let Some(f) = master_fraction(app) {
        app.ctl
            .ref_seek
            .store((f * frames as f64) as u64, Ordering::Relaxed);
    }
}

/// Pick reference `i` (loads it, heard if the reference is playing).
pub fn pick(app: &App, i: usize) {
    if i < app.state().project.references.len() {
        app.job(Job::LoadRef(i));
    }
}

/// The next (+1) or previous (-1) reference, and hear it.
pub fn step(app: &App, dir: isize) {
    let (n, cur) = {
        let st = app.state();
        (
            st.project.references.len(),
            st.loaded_ref.unwrap_or(st.project.reference_sel),
        )
    };
    if n == 0 {
        app.status("No reference yet: ADD on the Tonal page's REFERENCES");
        return;
    }
    let k = (cur as isize + dir).rem_euclid(n as isize) as usize;
    pick(app, k);
    app.ctl.reference.store(true, Ordering::Relaxed);
    let name = name_of(&app.state().project.references[k]);
    app.status(&format!(
        "Reference {}: {name} (R: back to the master)",
        k + 1
    ));
}

pub fn name_of(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

pub fn add(app: &App) {
    let exts = decode::EXTS;
    app.browse(
        Pending::AddReference,
        "A reference track",
        exts,
        false,
        "references",
    );
}

/// The list's indexes after moving `from` to `to` (or removing `from`
/// when `to` is None): where index `k` goes.
pub fn moved(k: usize, from: usize, to: Option<usize>) -> Option<usize> {
    match to {
        None => {
            if k == from {
                None
            } else if k > from {
                Some(k - 1)
            } else {
                Some(k)
            }
        }
        Some(to) => {
            if k == from {
                Some(to)
            } else if from < to && k > from && k <= to {
                Some(k - 1)
            } else if to < from && k >= to && k < from {
                Some(k + 1)
            } else {
                Some(k)
            }
        }
    }
}

/// Remove reference `i` from the list (an undo step).
pub fn remove(app: &App, i: usize) {
    if i >= app.state().project.references.len() {
        return;
    }
    app.edit("Remove reference", |p, _| {
        p.references.remove(i);
        p.reference_sel = moved(p.reference_sel, i, None)
            .unwrap_or(0)
            .min(p.references.len().saturating_sub(1));
    });
    let (loaded, sel, n) = {
        let st = app.state();
        (
            st.loaded_ref,
            st.project.reference_sel,
            st.project.references.len(),
        )
    };
    if n == 0 {
        app.ctl.reference.store(false, Ordering::Relaxed);
        app.ctl.set_reference(None);
        let mut st = app.state();
        st.loaded_ref = None;
        st.ref_loudness = None;
        st.ref_spectrum.clear();
    } else {
        match loaded.map(|k| moved(k, i, None)) {
            // The one playing went: the chosen one instead.
            Some(None) => pick(app, sel),
            Some(Some(k)) => app.state().loaded_ref = Some(k),
            None => {}
        }
    }
    app.changed();
}

/// Move reference `i` up (-1) or down (+1) (an undo step).
pub fn move_ref(app: &App, i: usize, dir: isize) {
    let n = app.state().project.references.len();
    let j = i as isize + dir;
    if i >= n || j < 0 || j as usize >= n {
        return;
    }
    let j = j as usize;
    app.edit("Move reference", |p, _| {
        let r = p.references.remove(i);
        p.references.insert(j, r);
        p.reference_sel = moved(p.reference_sel, i, Some(j)).unwrap_or(0);
    });
    let mut st = app.state();
    st.loaded_ref = st.loaded_ref.and_then(|k| moved(k, i, Some(j)));
    drop(st);
    app.changed();
}

/// The master (the selected track, or the album) against the reference
/// chosen, when both are measured.
pub fn difference(
    app: &App,
    album: bool,
) -> Option<(String, nirumasterlab_core::refdiff::RefDiff)> {
    let st = app.state();
    let k = st.loaded_ref?;
    let file = st.project.references.get(k)?.clone();
    let path = st.project.resolve(&file);
    let (m, ms) = if album {
        // The loudest track stands for the album's punch and width; the
        // tone is the average spectrum (as the Tonal page shows it).
        let n = st.project.tracks.len();
        let infos: Vec<_> = (0..n).filter_map(|i| st.info(i)).collect();
        let m = infos
            .iter()
            .filter_map(|x| x.master.clone())
            .max_by(|a, b| a.integrated.total_cmp(&b.integrated))?;
        let specs: Vec<&Vec<(f32, f32)>> = infos
            .iter()
            .map(|x| &x.tonal)
            .filter(|v| !v.is_empty())
            .collect();
        (m, crate::lab::tonal_view::average(&specs))
    } else {
        let inf = st.info(st.selected)?;
        (inf.master.clone()?, inf.tonal.clone())
    };
    drop(st);
    let r = known(&path)?;
    Some((
        name_of(&file),
        nirumasterlab_core::refdiff::diff(&m, &ms, &r.analysis, &r.spectrum),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_follow_moves_and_removals() {
        // Remove 1 of [0 1 2 3].
        assert_eq!(moved(0, 1, None), Some(0));
        assert_eq!(moved(1, 1, None), None);
        assert_eq!(moved(3, 1, None), Some(2));
        // Move 0 to 2: [1 2 0 3].
        assert_eq!(moved(0, 0, Some(2)), Some(2));
        assert_eq!(moved(1, 0, Some(2)), Some(0));
        assert_eq!(moved(2, 0, Some(2)), Some(1));
        assert_eq!(moved(3, 0, Some(2)), Some(3));
        // Move 3 to 1: [0 3 1 2].
        assert_eq!(moved(3, 3, Some(1)), Some(1));
        assert_eq!(moved(1, 3, Some(1)), Some(2));
        assert_eq!(moved(0, 3, Some(1)), Some(0));
    }
}
