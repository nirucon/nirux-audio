//! Take tools (1.4.1): star ratings and colours per take, TAKES TO
//! TRACKS, DELETE UNUSED TAKES with their media files, and the comp that
//! BEST TAKE suggests (each phrase from its best take).
//!
//! Take info lives in `Clip::x.info`, by take index; a missing entry is
//! the default (no stars, the clip's colour). Everything that removes or
//! reorders takes goes through `keep_takes` so the info stays with its
//! take.
use crate::audiotools as at;
use crate::model::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The info of take `k` (the default when it has none).
pub fn info(c: &Clip, k: usize) -> TakeInfo {
    c.x.info.get(k).cloned().unwrap_or_default()
}

/// Change take `k`'s info. Trailing default entries are dropped, so a
/// clip whose takes have no info is plain again.
pub fn set_info(c: &mut Clip, k: usize, f: impl FnOnce(&mut TakeInfo)) {
    if k >= c.takes() {
        return;
    }
    if c.x.info.len() <= k {
        c.x.info.resize(k + 1, TakeInfo::default());
    }
    f(&mut c.x.info[k]);
    c.x.info[k].stars = c.x.info[k].stars.min(5);
    while c.x.info.last().is_some_and(|i| *i == TakeInfo::default()) {
        c.x.info.pop();
    }
}

/// "TAKE 2" with its stars ("TAKE 2  ***").
pub fn label(c: &Clip, k: usize) -> String {
    let s = info(c, k).stars as usize;
    if s == 0 {
        format!("TAKE {}", k + 1)
    } else {
        format!("TAKE {}  {}", k + 1, "*".repeat(s))
    }
}

/// The takes a clip uses (its comp, or the one that plays), sorted.
pub fn used_takes(c: &Clip) -> Vec<usize> {
    let mut u: Vec<usize> = if c.comp.is_empty() {
        vec![c.take.min(c.takes().saturating_sub(1))]
    } else {
        c.comp.iter().map(|x| x.1).collect()
    };
    // 1.11.0 proj: the takes the other comps use stay too.
    u.extend(crate::comps::other_takes(c));
    u.retain(|k| *k < c.takes().max(1));
    u.sort_unstable();
    u.dedup();
    u
}

/// The clip with only takes `keep` (in that order): the take that plays,
/// the comp and the take info follow their takes.
pub fn keep_takes(c: &Clip, keep: &[usize]) -> Clip {
    let mut n = c.clone();
    let map = |k: usize| keep.iter().position(|x| *x == k).unwrap_or(0);
    match &mut n.data {
        ClipData::Midi { takes, .. } => {
            *takes = keep.iter().filter_map(|k| takes.get(*k).cloned()).collect();
        }
        ClipData::Audio { takes, .. } => {
            *takes = keep.iter().filter_map(|k| takes.get(*k).cloned()).collect();
        }
    }
    n.take = map(c.take);
    for x in n.comp.iter_mut() {
        x.1 = map(x.1);
    }
    crate::comps::map_takes(&mut n, map);
    n.x.info = keep.iter().map(|k| info(c, *k)).collect();
    while n.x.info.last().is_some_and(|i| *i == TakeInfo::default()) {
        n.x.info.pop();
    }
    n
}

/// The clip with only the takes it uses, and the media files of the
/// takes it dropped (audio; files the kept takes also use are not in
/// the list).
pub fn drop_unused(c: &Clip) -> (Clip, Vec<String>) {
    let n = keep_takes(c, &used_takes(c));
    (n.clone(), dropped_files(c, &n))
}

/// The files of `old`'s takes that `new` no longer has.
pub fn dropped_files(old: &Clip, new: &Clip) -> Vec<String> {
    let (ClipData::Audio { takes: a, .. }, ClipData::Audio { takes: b, .. }) =
        (&old.data, &new.data)
    else {
        return Vec::new();
    };
    let mut v: Vec<String> = a
        .iter()
        .map(|t| t.file.clone())
        .filter(|f| !b.iter().any(|t| t.file == *f))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Take `k` of `c` as a clip of its own (a plain clip: no comp, no
/// other takes; id `id`). None without that take.
pub fn take_clip(c: &Clip, k: usize, id: u32) -> Option<Clip> {
    if k >= c.takes() {
        return None;
    }
    let mut n = keep_takes(c, &[k]);
    n.id = id;
    n.take = 0;
    n.comp.clear();
    if n.name.trim().is_empty() {
        n.name = format!("T{}", k + 1);
    } else {
        n.name = format!("{} T{}", n.name.trim(), k + 1);
    }
    if let Some(col) = info(c, k).color {
        n.color = Some(col);
    }
    Some(n)
}

// ------------------------------------------------------------ media files

/// Whether clip `c` plays (or could play, any take) `file`.
fn clip_uses(c: &Clip, file: &str) -> bool {
    matches!(&c.data, ClipData::Audio { takes, .. } if takes.iter().any(|t| t.file == file))
}

/// Whether project `p` uses `file`: a take of any clip of any track (so
/// any song), or a plugin state that names it.
pub fn project_uses(p: &Project, file: &str) -> bool {
    // 1.7.0 kit: a file of a kit folder (`media/kits/NAME/...`) is used
    // while a plugin names the folder or a file in it.
    let kit = kit_folder(file);
    let named = |state: &str| {
        state.contains(file)
            || kit.as_ref().is_some_and(|k| {
                state.contains(&format!("{k}/")) || state.contains(&format!("{k}\""))
            })
    };
    p.tracks
        .iter()
        .any(|t| t.clips.iter().any(|c| clip_uses(c, file)) || t.slots().any(|s| named(&s.state)))
        || p.master.fx.iter().any(|s| named(&s.state))
}

// 1.7.0 kit
/// The kit folder (`media/kits/NAME`) a project file is in, if any.
pub fn kit_folder(file: &str) -> Option<String> {
    let rest = file.strip_prefix(crate::drumkit::KITS)?.strip_prefix('/')?;
    let name = rest.split('/').next().filter(|n| !n.is_empty())?;
    (rest.len() > name.len()).then(|| format!("{}/{name}", crate::drumkit::KITS))
}

/// The answer to "may these files go" (`FromEngine::MediaUnused`): files
/// (path relative to the project, bytes) by what still keeps them.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MediaReport {
    /// Nothing uses them: they can go.
    pub free: Vec<(String, u64)>,
    /// Only undo steps (or the saved project file, until it is saved
    /// again) still have them.
    pub undo: Vec<(String, u64)>,
    /// How many undo steps have them.
    pub undo_steps: u32,
    /// Autosave versions of the project (versions/auto-*, Ctrl+Alt+O)
    /// still have them (and maybe undo steps too).
    pub versions: Vec<(String, u64)>,
    /// How many autosave version files have them.
    pub version_files: u32,
    /// Versions you saved (versions/project-*, written by Ctrl+S) have
    /// them: these files are never offered (1.5.0: a saved version is
    /// never deleted to free space).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved: Vec<(String, u64)>,
    /// How many saved version files have them.
    #[serde(default)]
    pub saved_files: u32,
}

impl MediaReport {
    /// Nothing can go (files only saved versions keep are no choice).
    pub fn is_empty(&self) -> bool {
        self.free.is_empty() && self.undo.is_empty() && self.versions.is_empty()
    }
}

/// The bytes of these files.
pub fn bytes(v: &[(String, u64)]) -> u64 {
    v.iter().map(|x| x.1).sum()
}

/// "12.4 MB", "820 KB".
pub fn size_text(b: u64) -> String {
    if b >= 1_000_000_000 {
        format!("{:.2} GB", b as f64 / 1e9)
    } else if b >= 1_000_000 {
        format!("{:.1} MB", b as f64 / 1e6)
    } else {
        format!("{} KB", b.div_ceil(1000))
    }
}

/// The file `rel` if it is a file inside the project's media folder (no
/// way out of it), else None.
pub fn media_path(dir: &Path, rel: &str) -> Option<PathBuf> {
    let r = Path::new(rel);
    if r.is_absolute()
        || !rel.starts_with("media/")
        || r.components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let media = dir.join("media").canonicalize().ok()?;
    let p = dir.join(r).canonicalize().ok()?;
    (p.starts_with(&media) && p != media && p.is_file()).then_some(p)
}

/// The JSON files of the project folder that are not versions but name
/// media: the saved project and the autosave.
fn project_files(dir: &Path) -> Vec<PathBuf> {
    ["project.json", "autosave.json"]
        .iter()
        .map(|n| dir.join(n))
        .filter(|p| p.is_file())
        .collect()
}

/// The version files (Ctrl+Alt+O) of the project: the autosave versions
/// (`auto-*`) when `saved` is false, the ones Ctrl+S wrote (`project-*`)
/// when true.
fn version_files(dir: &Path, saved: bool) -> Vec<PathBuf> {
    let prefix = if saved { "project-" } else { "auto-" };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir.join("versions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|x| x == "json")
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(prefix))
        })
        .collect();
    v.sort();
    v
}

/// What keeps each of `files`: the open project `p` (those are left out),
/// the undo history (`history`: every project it holds, undo and redo),
/// the project files on disk and the versions. Files outside the media
/// folder or missing are left out.
pub fn classify(
    dir: &Path,
    p: &Project,
    history: impl Fn(&dyn Fn(&Project) -> bool) -> u32,
    files: &[String],
) -> MediaReport {
    let now_text = serde_json::to_string(p).unwrap_or_default();
    let texts = |paths: &[PathBuf]| -> Vec<String> {
        paths
            .iter()
            .filter_map(|f| std::fs::read_to_string(f).ok())
            .collect()
    };
    let disk = texts(&project_files(dir));
    let versions = texts(&version_files(dir, false));
    let saved = texts(&version_files(dir, true));
    let mut seen: HashSet<&str> = HashSet::new();
    let mut r = MediaReport::default();
    let mut undo_steps = 0;
    let mut vfiles: HashSet<usize> = HashSet::new();
    let mut sfiles: HashSet<usize> = HashSet::new();
    for f in files {
        if !seen.insert(f.as_str()) {
            continue;
        }
        let Some(path) = media_path(dir, f) else {
            continue;
        };
        if project_uses(p, f) || now_text.contains(f.as_str()) {
            continue;
        }
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let in_versions: Vec<usize> = versions
            .iter()
            .enumerate()
            .filter(|(_, t)| t.contains(f.as_str()))
            .map(|(i, _)| i)
            .collect();
        let in_saved: Vec<usize> = saved
            .iter()
            .enumerate()
            .filter(|(_, t)| t.contains(f.as_str()))
            .map(|(i, _)| i)
            .collect();
        if !in_saved.is_empty() {
            // A saved version keeps it: it stays, whatever else holds it.
            sfiles.extend(in_saved);
            r.saved.push((f.clone(), size));
            continue;
        }
        let steps = history(&|q: &Project| project_uses(q, f));
        if !in_versions.is_empty() {
            vfiles.extend(in_versions);
            undo_steps = undo_steps.max(steps);
            r.versions.push((f.clone(), size));
        } else if steps > 0 || disk.iter().any(|t| t.contains(f.as_str())) {
            undo_steps = undo_steps.max(steps);
            r.undo.push((f.clone(), size));
        } else {
            r.free.push((f.clone(), size));
        }
    }
    r.undo_steps = undo_steps;
    r.version_files = vfiles.len() as u32;
    r.saved_files = sfiles.len() as u32;
    r
}

/// Remove the autosave version files (`auto-*`) that name any of
/// `files`; how many went. Saved versions (`project-*`) are never
/// touched.
pub fn forget_versions(dir: &Path, files: &[String]) -> u32 {
    let mut n = 0;
    for v in version_files(dir, false) {
        let Ok(t) = std::fs::read_to_string(&v) else {
            continue;
        };
        if files.iter().any(|f| t.contains(f.as_str())) && std::fs::remove_file(&v).is_ok() {
            n += 1;
        }
    }
    n
}

/// Delete these media files (and their waveform overviews); only files
/// inside the media folder. Returns (files deleted, bytes freed).
pub fn delete_files(dir: &Path, files: &[String]) -> (u32, u64) {
    let (mut n, mut b) = (0, 0);
    for f in files {
        let Some(p) = media_path(dir, f) else {
            continue;
        };
        let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        if std::fs::remove_file(&p).is_ok() {
            n += 1;
            b += size;
            // 1.5.2 perf-ui: the cache, and where 1.5.1 kept it.
            for pk in [
                crate::engine::media::Peaks::path_for(&p),
                crate::engine::media::Peaks::legacy_path_for(&p),
            ] {
                if let Ok(m) = std::fs::metadata(&pk) {
                    if std::fs::remove_file(&pk).is_ok() {
                        b += m.len();
                    }
                }
            }
        }
    }
    (n, b)
}

// ---------------------------------------------------------- the best comp

/// Points per star: a 5-star take wins a phrase over an unrated one
/// unless it is clearly worse (a missing phrase costs up to 10).
pub const STAR_POINTS: f32 = 0.8;
/// Points per input clip mark inside a phrase (at most 3 counted).
pub const CLIP_POINTS: f32 = 3.0;
// 1.5.1 tune
/// Points per second a TUNING CHECK flagged inside a phrase (at most
/// `TUNE_MAX` taken): a second out of tune weighs about as much as two
/// stars, and on top of the mean cents `audiotools::best_takes` already
/// weighs, so a take with a held sour note loses that phrase to a take
/// sung in tune.
pub const TUNE_POINTS: f32 = 1.5;
pub const TUNE_MAX: f32 = 4.5;

/// Take `k`'s info with its clip marks moved from frames of its file
/// (as the recorder stores them) to frames of the clip.
pub fn clip_info(c: &Clip, k: usize) -> TakeInfo {
    let mut i = info(c, k);
    if let ClipData::Audio { takes, .. } = &c.data {
        let src = takes.get(k).map(|t| t.src as f64).unwrap_or(0.0);
        i.clips = i
            .clips
            .iter()
            .map(|f| f - src)
            .filter(|f| *f >= 0.0)
            .collect();
        // 1.5.1 tune: the tuning marks too.
        i.tune = i
            .tune
            .iter()
            .map(|m| TuneMark {
                a: m.a - src,
                b: m.b - src,
                ..*m
            })
            .filter(|m| m.b > 0.0)
            .collect();
    }
    i
}

/// BEST TAKE's suggestion over the frames `range` of a clip: the phrases
/// of the takes (`feats`, measured from the range start) each with its
/// best take. On top of `audiotools::best_takes` (filled, in tune, no
/// clipping, even level) the stars count, a take's noise floor above the
/// quietest take's costs, and the input clip marks recorded with it
/// (`TakeInfo::clips`, clip frames) cost. The recorder fork's marks and
/// a range from BEST TAKE ON A RANGE use the same call.
pub fn suggest(feats: &[at::Feat], info: &[TakeInfo], range: (u64, u64)) -> Vec<at::Phrase> {
    let mut ph = at::best_takes(feats);
    if ph.is_empty() {
        return ph;
    }
    let floors: Vec<f32> = feats.iter().map(|f| noise_floor(f, &ph)).collect();
    let best_floor = floors.iter().copied().fold(f32::MAX, f32::min);
    for p in ph.iter_mut() {
        for (k, s) in p.scores.iter_mut().enumerate() {
            let ti = info.get(k).cloned().unwrap_or_default();
            *s += ti.stars.min(5) as f32 * STAR_POINTS;
            *s -= ((floors[k] - best_floor) - 3.0).max(0.0) * 0.25;
            let (a, b) = (range.0 + p.start, range.0 + p.end);
            let marks = ti
                .clips
                .iter()
                .filter(|m| **m >= a as f64 && **m < b as f64)
                .count()
                .min(3);
            *s -= marks as f32 * CLIP_POINTS;
            // 1.5.1 tune: the time a TUNING CHECK flagged.
            if !ti.tune.is_empty() {
                let rate = feats.get(k).map(|f| f.rate).unwrap_or(48000).max(1) as f64;
                let off = crate::tuning::frames_in(&ti.tune, a as f64, b as f64) / rate;
                *s -= (off as f32 * TUNE_POINTS).min(TUNE_MAX);
            }
        }
        p.pick = p
            .scores
            .iter()
            .enumerate()
            .max_by(|x, y| x.1.total_cmp(y.1))
            .map(|x| x.0)
            .unwrap_or(0);
    }
    ph
}

/// A take's noise floor: the median level (dB) between the phrases (the
/// quietest tenth of the take when there is no gap).
fn noise_floor(f: &at::Feat, ph: &[at::Phrase]) -> f32 {
    let n = f.len();
    let mut gap: Vec<f32> = (0..n)
        .filter(|k| {
            let s = f.sample(*k);
            !ph.iter().any(|p| s >= p.start && s < p.end)
        })
        .map(|k| f.rms[k])
        .filter(|r| *r > -150.0)
        .collect();
    if gap.len() < 4 {
        gap = f.rms.iter().copied().filter(|r| *r > -150.0).collect();
        gap.sort_by(|a, b| a.total_cmp(b));
        gap.truncate((gap.len() / 10).max(1));
    }
    if gap.is_empty() {
        return -150.0;
    }
    gap.sort_by(|a, b| a.total_cmp(b));
    gap[gap.len() / 2]
}

/// `c` with the suggested comp over frames `range` (phrase offsets from
/// the range start): each phrase plays its pick, switching halfway
/// between phrases; outside the range the comp stays as it was. The take
/// shown is the one most of the comp comes from.
pub fn apply_comp(c: &Clip, ph: &[at::Phrase], range: (u64, u64)) -> Clip {
    let mut n = c.clone();
    // New boundaries get 1.4.1 crossfades; old ones keep their sound.
    crate::comp::upgrade(&mut n);
    let offs = at::comp_of(ph);
    if offs.is_empty() {
        return n;
    }
    let len = crate::comp::units(c);
    let (ra, rb) = (range.0 as f64, (range.1 as f64).min(len));
    let whole = ra <= 0.0 && rb >= len;
    if whole {
        n.comp = offs;
        crate::comp::tidy(&mut n);
    } else {
        for (i, &(x, k)) in offs.iter().enumerate() {
            let a = ra + x;
            let b = offs.get(i + 1).map(|o| ra + o.0).unwrap_or(rb);
            crate::comp::swipe(&mut n, a, b, k);
        }
    }
    // The take most of it comes from.
    let mut most = vec![0.0f64; n.takes().max(1)];
    for (a, b, k) in crate::comp::sections(&n) {
        if let Some(m) = most.get_mut(k) {
            *m += b - a;
        }
    }
    if !n.comp.is_empty() {
        if let Some((k, _)) = most.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1)) {
            n.take = k;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(files: &[&str], frames: u64) -> Clip {
        Clip {
            id: 7,
            start: 0.0,
            name: "VOC".into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames,
                takes: files
                    .iter()
                    .map(|f| AudioTake {
                        file: f.to_string(),
                        src: 0,
                    })
                    .collect(),
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        }
    }

    #[test]
    fn take_info_stays_with_its_take_when_takes_go() {
        let mut c = audio(&["media/a.wav", "media/b.wav", "media/c.wav"], 1000);
        set_info(&mut c, 0, |i| i.stars = 1);
        set_info(&mut c, 2, |i| {
            i.stars = 5;
            i.color = Some(3);
            i.clips = vec![120.0];
        });
        c.comp = vec![(0.0, 2), (500.0, 0)];
        let (n, gone) = drop_unused(&c);
        assert_eq!(n.takes(), 2);
        assert_eq!(gone, vec!["media/b.wav".to_string()]);
        assert_eq!(info(&n, 0).stars, 1, "take 1 kept its stars");
        assert_eq!(info(&n, 1).stars, 5, "take 3 is now take 2, with its info");
        assert_eq!(info(&n, 1).color, Some(3));
        assert_eq!(info(&n, 1).clips, vec![120.0]);
        assert_eq!(n.comp, vec![(0.0, 1), (500.0, 0)]);
        // Setting a take back to nothing makes the clip plain.
        let mut p = audio(&["media/a.wav", "media/b.wav"], 10);
        set_info(&mut p, 1, |i| i.stars = 4);
        set_info(&mut p, 1, |i| i.stars = 0);
        assert!(p.x.is_plain());
        // Stars stop at 5; a take that does not exist is not touched.
        set_info(&mut p, 0, |i| i.stars = 9);
        assert_eq!(info(&p, 0).stars, 5);
        set_info(&mut p, 5, |i| i.stars = 2);
        assert_eq!(p.x.info.len(), 1);
    }

    #[test]
    fn a_take_becomes_a_plain_clip_of_its_own() {
        let mut c = audio(&["media/a.wav", "media/b.wav"], 1000);
        set_info(&mut c, 1, |i| i.color = Some(5));
        c.comp = vec![(0.0, 0), (300.0, 1)];
        let t = take_clip(&c, 1, 99).unwrap();
        assert_eq!(t.id, 99);
        assert_eq!(t.takes(), 1);
        assert!(t.comp.is_empty());
        assert_eq!(t.audio().unwrap().file, "media/b.wav");
        assert_eq!(t.color, Some(5));
        assert_eq!(t.name, "VOC T2");
        assert!(take_clip(&c, 2, 1).is_none());
    }

    fn proj_with(c: Clip) -> Project {
        let mut p = Project::new("t");
        let mut t = Track::new(1, "VOC", TrackKind::Audio);
        t.clips.push(std::sync::Arc::new(c));
        p.tracks.push(std::sync::Arc::new(t));
        p
    }

    #[test]
    fn a_file_something_still_uses_is_never_offered() {
        let d = std::env::temp_dir().join(format!("nirudaw-tt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("media")).unwrap();
        std::fs::create_dir_all(d.join("versions")).unwrap();
        for f in ["a", "b", "c", "d", "e", "f", "g"] {
            std::fs::write(d.join(format!("media/{f}.wav")), vec![0u8; 1000]).unwrap();
        }
        std::fs::write(d.join("outside.wav"), b"x").unwrap();
        // The open project: a.wav in a clip, e.wav named by a plugin.
        let mut p = proj_with(audio(&["media/a.wav"], 10));
        let mut t = (*p.tracks[0]).clone();
        t.fx.push(Slot {
            id: 3,
            plugin: "nirusample".into(),
            state: "sample=media/e.wav".into(),
            bypass: false,
        });
        p.tracks[0] = std::sync::Arc::new(t);
        // An undo step has b.wav; a version has c.wav; the saved project
        // file has f.wav; d.wav is free.
        let old = proj_with(audio(&["media/b.wav"], 10));
        std::fs::write(
            d.join("versions/auto-1.json"),
            serde_json::to_string(&proj_with(audio(&["media/c.wav"], 10))).unwrap(),
        )
        .unwrap();
        std::fs::write(
            d.join("project.json"),
            serde_json::to_string(&proj_with(audio(&["media/f.wav"], 10))).unwrap(),
        )
        .unwrap();
        // A version saved with Ctrl+S has g.wav (and c.wav is only in an
        // autosave): g.wav is never offered, its version never goes.
        std::fs::write(
            d.join("versions/project-1.json"),
            serde_json::to_string(&proj_with(audio(&["media/g.wav"], 10))).unwrap(),
        )
        .unwrap();
        let hist = |f: &dyn Fn(&Project) -> bool| u32::from(f(&old));
        let all: Vec<String> = ["a", "b", "c", "d", "e", "f", "g", "../outside"]
            .iter()
            .map(|f| format!("media/{f}.wav"))
            .chain(["/etc/passwd".to_string(), "media/missing.wav".to_string()])
            .collect();
        let r = classify(&d, &p, hist, &all);
        let names = |v: &[(String, u64)]| v.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
        assert_eq!(names(&r.free), vec!["media/d.wav"]);
        assert_eq!(names(&r.undo), vec!["media/b.wav", "media/f.wav"]);
        assert_eq!(r.undo_steps, 1);
        assert_eq!(names(&r.versions), vec!["media/c.wav"]);
        assert_eq!(r.version_files, 1);
        assert_eq!(names(&r.saved), vec!["media/g.wav"]);
        assert_eq!(r.saved_files, 1);
        assert_eq!(bytes(&r.free), 1000);
        // Forgetting versions never deletes a saved one, even one that
        // names the files.
        let both = ["media/c.wav".to_string(), "media/g.wav".to_string()];
        assert_eq!(forget_versions(&d, &both), 1);
        assert!(d.join("versions/project-1.json").exists());
        assert!(!d.join("versions/auto-1.json").exists());
        // Deleting only touches the media folder.
        let (n, b) = delete_files(&d, &all);
        assert_eq!(
            n, 7,
            "every media file it was told (the caller checks them first)"
        );
        assert!(b >= 7000);
        assert!(d.join("outside.wav").exists(), "nothing outside media/");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn feat_of(x: &[f32]) -> at::Feat {
        at::analyze(&[x.to_vec()], 48000, &mut |_| {})
    }

    /// Two phrases of a sung tone with a gap; `bad` (0 or 1) breaks
    /// phrase `bad` of the take: clipped hard.
    fn take(clip_phrase: Option<usize>, seed: u32) -> Vec<f32> {
        let rate = 48000.0;
        let mut v = Vec::new();
        let mut s = seed;
        for ph in 0..2 {
            for i in 0..(0.8 * rate) as usize {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let n = (s >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
                let tone = 0.3 * (std::f32::consts::TAU * 220.0 * i as f32 / rate).sin();
                let x = if clip_phrase == Some(ph) {
                    (tone * 6.0).clamp(-1.0, 1.0)
                } else {
                    tone
                };
                v.push(x + n * 0.002);
            }
            v.extend(std::iter::repeat_n(0.0, (0.5 * rate) as usize));
        }
        v
    }

    #[test]
    fn the_best_comp_takes_each_phrase_from_the_clean_take() {
        // Take 1 clips in phrase 2, take 2 clips in phrase 1.
        let t0 = take(Some(1), 3);
        let t1 = take(Some(0), 5);
        let feats = vec![feat_of(&t0), feat_of(&t1)];
        let ph = suggest(&feats, &[], (0, t0.len() as u64));
        assert_eq!(ph.len(), 2, "{ph:?}");
        assert_eq!((ph[0].pick, ph[1].pick), (0, 1));
        let c = audio(&["media/a.wav", "media/b.wav"], t0.len() as u64);
        let n = apply_comp(&c, &ph, (0, t0.len() as u64));
        let secs = crate::comp::sections(&n);
        assert_eq!(secs.len(), 2);
        assert_eq!((secs[0].2, secs[1].2), (0, 1));
        // The switch is in the gap between the phrases.
        let at = secs[1].0 / 48000.0;
        assert!(at > 0.8 && at < 1.3, "{at}");
        // Five stars on take 2 do not beat a clipped phrase...
        let mut stars = vec![TakeInfo::default(), TakeInfo::default()];
        stars[1].stars = 5;
        let ph2 = suggest(&feats, &stars, (0, t0.len() as u64));
        assert_eq!(ph2[0].pick, 0);
        // ...but decide between two clean takes.
        let c0 = take(None, 3);
        let c1 = take(None, 5);
        let f2 = vec![feat_of(&c0), feat_of(&c1)];
        let ph3 = suggest(&f2, &stars, (0, c0.len() as u64));
        assert!(ph3.iter().all(|p| p.pick == 1), "{ph3:?}");
        // A clip mark recorded in take 1's first phrase moves it to take 2.
        let mut marks = vec![TakeInfo::default(), TakeInfo::default()];
        marks[0].clips = vec![10_000.0, 12_000.0];
        let ph4 = suggest(&f2, &marks, (0, c0.len() as u64));
        assert_eq!(ph4[0].pick, 1);
    }

    /// 1.5.1 tune: a stretch TUNING CHECK flagged costs its phrase.
    #[test]
    fn best_take_prefers_the_take_in_tune() {
        let c0 = take(None, 3);
        let c1 = take(None, 5);
        let f2 = vec![feat_of(&c0), feat_of(&c1)];
        let len = (0, c0.len() as u64);
        let plain = suggest(&f2, &[], len);
        let w = plain[0].pick;
        // Half a second out of tune in the winner's first phrase.
        let mut info = vec![TakeInfo::default(), TakeInfo::default()];
        info[w].tune = vec![TuneMark {
            a: 9_600.0,
            b: 33_600.0,
            note: 57,
            cents: 35.0,
        }];
        let ph = suggest(&f2, &info, len);
        assert_eq!(ph[0].pick, 1 - w, "{ph:?}");
        // The second phrase is untouched.
        assert_eq!(ph[1].pick, plain[1].pick);
        // A mark outside every phrase costs nothing.
        info[w].tune[0].a = 50_000.0;
        info[w].tune[0].b = 51_000.0;
        assert_eq!(suggest(&f2, &info, len)[0].pick, w);
    }

    #[test]
    fn clip_info_moves_tuning_marks_to_clip_frames() {
        let mut c = audio(&["media/a.wav"], 10_000);
        if let ClipData::Audio { takes, .. } = &mut c.data {
            takes[0].src = 1000;
        }
        set_info(&mut c, 0, |i| {
            i.tune = vec![
                TuneMark {
                    a: 1500.0,
                    b: 2500.0,
                    note: 60,
                    cents: -30.0,
                },
                TuneMark {
                    a: 0.0,
                    b: 500.0,
                    note: 60,
                    cents: -30.0,
                },
            ]
        });
        let i = clip_info(&c, 0);
        assert_eq!(i.tune.len(), 1);
        assert_eq!((i.tune[0].a, i.tune[0].b), (500.0, 1500.0));
    }

    #[test]
    fn a_suggestion_on_a_range_keeps_the_comp_outside_it() {
        let mut c = audio(&["media/a.wav", "media/b.wav", "media/c.wav"], 10_000);
        c.comp = vec![(0.0, 2)];
        c.take = 2;
        let ph = vec![
            at::Phrase {
                start: 0,
                end: 1000,
                scores: vec![1.0, 0.0, 0.0],
                pick: 0,
            },
            at::Phrase {
                start: 2000,
                end: 3000,
                scores: vec![0.0, 1.0, 0.0],
                pick: 1,
            },
        ];
        let n = apply_comp(&c, &ph, (4000, 8000));
        let secs = crate::comp::sections(&n);
        assert_eq!(secs[0], (0.0, 4000.0, 2), "{secs:?}");
        assert_eq!(secs.last().unwrap().2, 2, "after the range: as before");
        assert!(secs.iter().any(|s| s.2 == 0 && s.0 == 4000.0));
        assert!(secs.iter().any(|s| s.2 == 1));
    }
}
