//! The app's text fields: typing happens in the field itself (mixed
//! case, caret, selection, the X clipboard: the kit's `TextEdit`), with
//! validation while typing (ISRC, UPC/EAN check digit, ISWC, dates,
//! times and numbers, CD-Text's Latin-1). Enter or Tab commits, Escape
//! cancels, Tab and Shift+Tab move between the fields of the page, a
//! click elsewhere commits.
use crate::lab::app::{app, parse_number, Num};
use crate::lab::widgets::{caption, field_order, hit, Act};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::{caret_on, draw_text_field, EditResult, FieldState, TextEdit};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::cd;
use nirumasterlab_core::timeline;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldId {
    AlbumTitle,
    AlbumArtist,
    AlbumGenre,
    AlbumYear,
    AlbumUpc,
    AlbumCopyright,
    AlbumPLine,
    AlbumLabel,
    AlbumCatalog,
    AlbumRelease,
    AlbumPublisher,
    AlbumComment,
    TrackTitle,
    TrackArtist,
    TrackComposer,
    TrackLyricist,
    TrackIsrc,
    TrackIswc,
    TrackPublisher,
    TrackSide,
    TrackIndexes,
    /// 0.60: the selected track marker's song: title, artist, ISRC and
    /// where it starts (seconds in the track).
    MarkerTitle,
    MarkerArtist,
    MarkerIsrc,
    MarkerAt,
    Num(Num),
    /// The selected clip's gain (dB) and join fade (s).
    ClipGain,
    ClipJoin,
    /// The selected clip's repair.
    Denoise,
    DenoiseSens,
    NoiseFrom,
    NoiseTo,
    Dehum,
    HumHarmonics,
    Declick,
    /// Restore an over-limited mix (0.15).
    Restore,
    NameTemplate,
    AacKbps,
    OpusKbps,
    /// Names typed for an action (Enter runs it).
    SnapshotName,
    TemplateName,
    PresetName,
    PresetStyle,
    MonVolume,
    MonRefDbfs,
    MonRefSpl,
    MonTargetSpl,
    MonDim,
    BurnSpeed,
    /// 0.14: the loudness target (LUFS) and the reference match's amount (%).
    TargetLufs,
    MatchAmount,
    /// 0.60: the newest version's note (Start, DELIVER).
    VersionNote,
    /// 0.60: what is typed for AI ASSIST (feedback, a question, a note
    /// for the reply); Enter asks.
    AiAsk,
}

/// The field being edited.
struct Editing {
    field: FieldId,
    edit: TextEdit,
}

static EDIT: Mutex<Option<Editing>> = Mutex::new(None);
/// Values of the action fields (names typed before pressing a button).
static SCRATCH: Mutex<Vec<(FieldId, String)>> = Mutex::new(Vec::new());

fn edit_lock() -> std::sync::MutexGuard<'static, Option<Editing>> {
    EDIT.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn scratch(f: FieldId) -> String {
    SCRATCH
        .lock()
        .map(|s| {
            s.iter()
                .find(|x| x.0 == f)
                .map(|x| x.1.clone())
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

pub fn set_scratch(f: FieldId, v: &str) {
    if let Ok(mut s) = SCRATCH.lock() {
        s.retain(|x| x.0 != f);
        s.push((f, v.to_string()));
    }
}

pub fn editing() -> Option<FieldId> {
    edit_lock().as_ref().map(|e| e.field)
}

/// A number for the look (caret phase, text, selection).
pub fn look() -> u64 {
    match edit_lock().as_ref() {
        Some(e) => e.edit.look() ^ (caret_on() as u64) << 40 ^ 0x5a5a,
        None => 0,
    }
}

fn is_cd_text(f: FieldId) -> bool {
    matches!(
        f,
        FieldId::AlbumTitle
            | FieldId::AlbumArtist
            | FieldId::AlbumGenre
            | FieldId::AlbumComment
            | FieldId::TrackTitle
            | FieldId::TrackArtist
            | FieldId::TrackComposer
            | FieldId::MarkerTitle
            | FieldId::MarkerArtist
    )
}

/// Upper-case as typed (ISRC, side).
fn upper(f: FieldId) -> bool {
    matches!(
        f,
        FieldId::TrackIsrc | FieldId::TrackSide | FieldId::TrackIswc | FieldId::MarkerIsrc
    )
}

fn is_number(f: FieldId) -> bool {
    matches!(
        f,
        FieldId::Num(_)
            | FieldId::ClipGain
            | FieldId::ClipJoin
            | FieldId::Denoise
            | FieldId::DenoiseSens
            | FieldId::NoiseFrom
            | FieldId::NoiseTo
            | FieldId::HumHarmonics
            | FieldId::Declick
            | FieldId::Restore
            | FieldId::AacKbps
            | FieldId::OpusKbps
            | FieldId::MonVolume
            | FieldId::MonRefDbfs
            | FieldId::MonRefSpl
            | FieldId::MonTargetSpl
            | FieldId::MonDim
            | FieldId::BurnSpeed
            | FieldId::TargetLufs
            | FieldId::MatchAmount
            | FieldId::MarkerAt
    )
}

/// ISWC: T-DDD.DDD.DDD-C with the check digit.
pub fn valid_iswc(s: &str) -> bool {
    let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let t = s.trim().to_ascii_uppercase();
    if !t.starts_with('T') || d.len() != 10 {
        return false;
    }
    let b = d.as_bytes();
    let mut sum = 1u32;
    for (i, c) in b.iter().take(9).enumerate() {
        sum += (i as u32 + 1) * (c - b'0') as u32;
    }
    let check = (10 - sum % 10) % 10;
    check == (b[9] - b'0') as u32
}

fn valid_date(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    if p.len() != 3 || p[0].len() != 4 || p[1].len() != 2 || p[2].len() != 2 {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        p[0].parse::<u32>(),
        p[1].parse::<u32>(),
        p[2].parse::<u32>(),
    ) else {
        return false;
    };
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        _ => return false,
    };
    (1000..=9999).contains(&y) && d >= 1 && d <= days
}

/// Whether text is fine for a field: (an error that blocks the commit, or
/// a warning that does not).
pub fn validate(f: FieldId, text: &str) -> (Option<String>, Option<String>) {
    let t = text.trim();
    let mut warn = None;
    if is_cd_text(f) {
        if let Some(c) = cd::first_non_latin1(t) {
            warn = Some(format!(
                "CD-Text is Latin-1: '{c}' will be replaced on the disc (å, ä, ö are fine)"
            ));
        }
    }
    let err = match f {
        _ if t.is_empty() => None,
        FieldId::TrackIsrc | FieldId::MarkerIsrc => {
            let n = cd::normalize_isrc(t);
            if cd::valid_isrc(&n) {
                None
            } else if n.len() < 12 {
                Some(format!(
                    "ISRC: 12 characters, CC-XXX-YY-NNNNN ({} of 12)",
                    n.len()
                ))
            } else {
                Some("ISRC: country (2 letters), registrant (3), year (2), number (5)".into())
            }
        }
        FieldId::AlbumUpc => {
            let n = cd::normalize_upc(t);
            if !n.chars().all(|c| c.is_ascii_digit()) {
                Some("UPC/EAN: digits only".into())
            } else if n.len() != 13 {
                Some(format!(
                    "UPC/EAN: 12 or 13 digits ({} now)",
                    t.chars().filter(|c| c.is_ascii_digit()).count()
                ))
            } else if !cd::valid_ean13(&n) {
                let b = n.as_bytes();
                let mut sum = 0u32;
                for (i, c) in b.iter().take(12).enumerate() {
                    sum += (c - b'0') as u32 * if i % 2 == 0 { 1 } else { 3 };
                }
                Some(format!(
                    "Check digit wrong: should be {}",
                    (10 - sum % 10) % 10
                ))
            } else {
                None
            }
        }
        FieldId::TrackIswc if !valid_iswc(t) => {
            Some("ISWC: T-DDD.DDD.DDD-C with a valid check digit".into())
        }
        FieldId::AlbumRelease if !valid_date(t) => Some("Release date: YYYY-MM-DD".into()),
        FieldId::AlbumYear if !(t.len() == 4 && t.chars().all(|c| c.is_ascii_digit())) => {
            Some("Year: four digits".into())
        }
        FieldId::TrackIndexes => {
            let bad = t
                .split([',', ' ', ';'])
                .filter(|x| !x.trim().is_empty())
                .find(|x| parse_number(x).is_none_or(|v| v <= 0.0));
            bad.map(|b| format!("Not a time: {b:?} (seconds or m:ss)"))
        }
        FieldId::TrackSide
            if !t.chars().all(|c| c.is_ascii_alphanumeric()) || t.chars().count() > 2 =>
        {
            Some("Side: A, B, C ...".into())
        }
        FieldId::NameTemplate if !t.contains("{title}") && !t.contains("{n}") => {
            Some("Use {n} or {title} so files get different names".into())
        }
        _ if is_number(f) => match parse_number(t) {
            Some(_) => None,
            None => Some(if matches!(f, FieldId::Num(_)) {
                "Not a number or a time (2.5, -3 dB, 1:30)".into()
            } else {
                "Not a number".into()
            }),
        },
        _ => None,
    };
    (err, warn)
}

/// The text a field shows now.
pub fn current(f: FieldId) -> String {
    let Some(a) = app() else {
        return String::new();
    };
    let mon = crate::lab::monitor::shared();
    let st = a.state();
    let al = &st.project.album;
    let t = st.project.tracks.get(st.selected);
    let tf =
        |g: &dyn Fn(&nirumasterlab_core::project::Track) -> String| t.map(g).unwrap_or_default();
    let clip = st.clip.and_then(|(ti, ci)| {
        st.project
            .tracks
            .get(ti)
            .and_then(|t| t.all_clips().get(ci).cloned())
    });
    let num = |v: f64| {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    match f {
        FieldId::AlbumTitle => al.title.clone(),
        FieldId::AlbumArtist => al.artist.clone(),
        FieldId::AlbumGenre => al.genre.clone(),
        FieldId::AlbumYear => al.year.clone(),
        FieldId::AlbumUpc => al.upc.clone(),
        FieldId::AlbumCopyright => al.copyright.clone(),
        FieldId::AlbumPLine => al.p_line.clone(),
        FieldId::AlbumLabel => al.label.clone(),
        FieldId::AlbumCatalog => al.catalog.clone(),
        FieldId::AlbumRelease => al.release_date.clone(),
        FieldId::AlbumPublisher => al.publisher.clone(),
        FieldId::AlbumComment => al.comment.clone(),
        FieldId::TrackTitle => tf(&|t| t.title.clone()),
        FieldId::TrackArtist => tf(&|t| t.artist.clone()),
        FieldId::TrackComposer => tf(&|t| t.composer.clone()),
        FieldId::TrackLyricist => tf(&|t| t.lyricist.clone()),
        FieldId::TrackIsrc => tf(&|t| t.isrc.clone()),
        FieldId::TrackIswc => tf(&|t| t.iswc.clone()),
        FieldId::TrackPublisher => tf(&|t| t.publisher.clone()),
        FieldId::TrackSide => tf(&|t| t.side.clone()),
        FieldId::TrackIndexes => tf(&|t| {
            t.indexes
                .iter()
                .map(|v| num(*v))
                .collect::<Vec<_>>()
                .join(", ")
        }),
        FieldId::Num(n) => tf(&|t| num(n.get(t))),
        FieldId::MarkerTitle | FieldId::MarkerArtist | FieldId::MarkerIsrc | FieldId::MarkerAt => {
            st.marker
                .and_then(|(ti, k)| st.project.tracks.get(ti).and_then(|t| t.markers.get(k)))
                .map(|m| match f {
                    FieldId::MarkerTitle => m.title.clone(),
                    FieldId::MarkerArtist => m.artist.clone(),
                    FieldId::MarkerIsrc => m.isrc.clone(),
                    _ => format!("{}:{:06.3}", (m.at / 60.0) as u32, m.at % 60.0),
                })
                .unwrap_or_default()
        }
        FieldId::ClipGain => clip.map(|c| num(c.gain as f64)).unwrap_or_default(),
        FieldId::ClipJoin => clip.map(|c| num(c.fade)).unwrap_or_default(),
        FieldId::Denoise => clip
            .map(|c| num(c.repair.denoise as f64))
            .unwrap_or_default(),
        FieldId::DenoiseSens => clip
            .map(|c| num(c.repair.denoise_sens as f64))
            .unwrap_or_default(),
        FieldId::NoiseFrom => clip.map(|c| num(c.repair.noise_from)).unwrap_or_default(),
        FieldId::NoiseTo => clip.map(|c| num(c.repair.noise_to)).unwrap_or_default(),
        FieldId::Dehum => clip.map(|c| num(c.repair.dehum as f64)).unwrap_or_default(),
        FieldId::HumHarmonics => clip
            .map(|c| format!("{}", c.repair.hum_harmonics))
            .unwrap_or_default(),
        FieldId::Declick => clip
            .map(|c| num(c.repair.declick as f64))
            .unwrap_or_default(),
        FieldId::Restore => clip
            .map(|c| num(c.repair.restore as f64))
            .unwrap_or_default(),
        FieldId::NameTemplate => st.project.deliver.name_template.clone(),
        FieldId::AacKbps => format!("{}", st.project.deliver.aac_kbps),
        FieldId::OpusKbps => format!("{}", st.project.deliver.opus_kbps),
        FieldId::MonVolume => num(mon.volume.get() as f64),
        FieldId::MonRefDbfs => num(mon.ref_dbfs.get() as f64),
        FieldId::MonRefSpl => num(mon.ref_spl.get() as f64),
        FieldId::MonTargetSpl => num(mon.target_spl.get() as f64),
        FieldId::MonDim => num(mon.dim_db.get() as f64),
        FieldId::TargetLufs => format!("{:.1}", a.shared.get(nirumasterlab_core::params::LOUDNESS)),
        FieldId::MatchAmount => format!("{:.0}", st.project.matched.amount * 100.0),
        FieldId::VersionNote => st
            .project
            .versions
            .last()
            .map(|v| v.note.clone())
            .unwrap_or_default(),
        FieldId::SnapshotName
        | FieldId::TemplateName
        | FieldId::PresetName
        | FieldId::PresetStyle
        | FieldId::BurnSpeed
        | FieldId::AiAsk => {
            drop(st);
            scratch(f)
        }
    }
}

/// Store a committed value.
fn apply(f: FieldId, text: &str) {
    let Some(a) = app() else { return };
    let v = text.trim().to_string();
    let n = parse_number(&v);
    let mon = crate::lab::monitor::shared();
    let set_mon = |x: &niruaudio::shared::AtomicF32, lo: f64, hi: f64| {
        if let Some(n) = n {
            x.set(n.clamp(lo, hi) as f32);
            mon.save();
        }
    };
    match f {
        FieldId::MonVolume => return set_mon(&mon.volume, -60.0, 12.0),
        FieldId::MonRefDbfs => return set_mon(&mon.ref_dbfs, -40.0, -6.0),
        FieldId::MonRefSpl => return set_mon(&mon.ref_spl, 60.0, 100.0),
        FieldId::MonTargetSpl => return set_mon(&mon.target_spl, 60.0, 95.0),
        FieldId::MonDim => return set_mon(&mon.dim_db, -40.0, -3.0),
        FieldId::TargetLufs => {
            if let Some(n) = n {
                a.apply_loudness(n as f32, "typed");
            }
            return;
        }
        FieldId::MatchAmount => {
            if let Some(n) = n {
                a.set_match_amount((n / 100.0) as f32);
            }
            return;
        }
        FieldId::VersionNote => {
            let last = a.state().project.versions.last().map(|v| v.number);
            if let Some(n) = last {
                a.set_version_note(n, &v);
            }
            return;
        }
        FieldId::SnapshotName
        | FieldId::TemplateName
        | FieldId::PresetName
        | FieldId::PresetStyle
        | FieldId::BurnSpeed
        | FieldId::AiAsk => {
            set_scratch(f, &v);
            return;
        }
        _ => {}
    }
    let sel = a.state().selected;
    let clip = a.state().clip;
    let marker = a.state().marker;
    let label = match f {
        FieldId::Num(n) => n.name().to_string(),
        _ => format!("{f:?}"),
    };
    a.edit(&label, |p, lens| {
        let al = &mut p.album;
        match f {
            FieldId::AlbumTitle => al.title = v.clone(),
            FieldId::AlbumArtist => al.artist = v.clone(),
            FieldId::AlbumGenre => al.genre = v.clone(),
            FieldId::AlbumYear => al.year = v.clone(),
            FieldId::AlbumUpc => al.upc = cd::normalize_upc(&v),
            FieldId::AlbumCopyright => al.copyright = v.clone(),
            FieldId::AlbumPLine => al.p_line = v.clone(),
            FieldId::AlbumLabel => al.label = v.clone(),
            FieldId::AlbumCatalog => al.catalog = v.clone(),
            FieldId::AlbumRelease => al.release_date = v.clone(),
            FieldId::AlbumPublisher => al.publisher = v.clone(),
            FieldId::AlbumComment => al.comment = v.clone(),
            FieldId::MarkerTitle
            | FieldId::MarkerArtist
            | FieldId::MarkerIsrc
            | FieldId::MarkerAt => {
                let Some((ti, k)) = marker else { return };
                if f == FieldId::MarkerAt {
                    if let (Some(x), Some(s)) =
                        (n, timeline::layout(p, lens).tracks.get(ti).copied())
                    {
                        timeline::move_track_marker(p, lens, ti, k, s.start + x);
                    }
                    return;
                }
                let Some(m) = p.tracks.get_mut(ti).and_then(|t| t.markers.get_mut(k)) else {
                    return;
                };
                match f {
                    FieldId::MarkerTitle => m.title = v.clone(),
                    FieldId::MarkerArtist => m.artist = v.clone(),
                    _ => m.isrc = cd::normalize_isrc(&v),
                }
            }
            FieldId::NameTemplate => {
                p.deliver.name_template = if v.is_empty() {
                    nirumasterlab_core::project::DEFAULT_NAME_TEMPLATE.into()
                } else {
                    v.clone()
                }
            }
            FieldId::AacKbps => {
                if let Some(n) = n {
                    p.deliver.aac_kbps = (n as u32).clamp(64, 512);
                }
            }
            FieldId::OpusKbps => {
                if let Some(n) = n {
                    p.deliver.opus_kbps = (n as u32).clamp(32, 512);
                }
            }
            FieldId::ClipGain
            | FieldId::ClipJoin
            | FieldId::Denoise
            | FieldId::DenoiseSens
            | FieldId::NoiseFrom
            | FieldId::NoiseTo
            | FieldId::Dehum
            | FieldId::HumHarmonics
            | FieldId::Declick
            | FieldId::Restore => {
                let (Some((ti, ci)), Some(n)) = (clip, n) else {
                    return;
                };
                let Some(t) = p.tracks.get_mut(ti) else {
                    return;
                };
                let mut all = t.all_clips();
                let Some(c) = all.get_mut(ci) else { return };
                match f {
                    FieldId::ClipGain => c.gain = (n as f32).clamp(-48.0, 24.0),
                    FieldId::ClipJoin => c.fade = n.clamp(0.0, 60.0),
                    FieldId::Denoise => c.repair.denoise = (n as f32).clamp(0.0, 40.0),
                    FieldId::DenoiseSens => c.repair.denoise_sens = (n as f32).clamp(0.0, 100.0),
                    FieldId::NoiseFrom => c.repair.noise_from = n.max(0.0),
                    FieldId::NoiseTo => c.repair.noise_to = n.max(0.0),
                    FieldId::Dehum => c.repair.dehum = n as f32,
                    FieldId::HumHarmonics => c.repair.hum_harmonics = (n as u32).clamp(1, 16),
                    FieldId::Declick => c.repair.declick = (n as f32).clamp(0.0, 100.0),
                    FieldId::Restore => c.repair.restore = (n as f32).clamp(0.0, 100.0),
                    _ => {}
                }
                t.set_all_clips(all);
            }
            _ => {
                let Some(t) = p.tracks.get_mut(sel) else {
                    return;
                };
                match f {
                    FieldId::TrackTitle => t.title = v.clone(),
                    FieldId::TrackArtist => t.artist = v.clone(),
                    FieldId::TrackComposer => t.composer = v.clone(),
                    FieldId::TrackLyricist => t.lyricist = v.clone(),
                    FieldId::TrackIsrc => t.isrc = cd::normalize_isrc(&v),
                    FieldId::TrackIswc => t.iswc = v.to_uppercase(),
                    FieldId::TrackPublisher => t.publisher = v.clone(),
                    FieldId::TrackSide => t.side = v.to_uppercase(),
                    FieldId::TrackIndexes => {
                        t.indexes = v
                            .split([',', ' ', ';'])
                            .filter_map(|x| parse_number(x.trim()))
                            .filter(|x| *x > 0.0)
                            .map(|x| (x * 75.0).round() / 75.0)
                            .collect();
                        t.indexes.sort_by(|a, b| a.total_cmp(b));
                    }
                    FieldId::Num(nm) => {
                        if let Some(x) = n {
                            nm.set(t, x);
                            let _ = lens;
                        }
                    }
                    _ => {}
                }
            }
        }
    });
}

/// Start editing `f` with the caret placed from a click at `x` (None:
/// everything selected, as Tab does).
pub fn begin(f: FieldId, x: Option<f32>, shared: &Shared) {
    commit(shared);
    let mut e = TextEdit::new(&current(f));
    e.max_len = 200;
    match x {
        Some(_) => {}
        None => e.select_all(),
    }
    *edit_lock() = Some(Editing { field: f, edit: e });
    shared.set_text_focus(true);
    if let Some(x) = x {
        if let Some(ed) = edit_lock().as_mut() {
            ed.edit.press(x, false, false);
        }
    }
    if let Some(a) = app() {
        a.changed();
    }
}

/// Store the field being edited (if its text is valid) and stop.
pub fn commit(shared: &Shared) -> bool {
    let taken = edit_lock().take();
    shared.set_text_focus(false);
    let Some(ed) = taken else { return true };
    let text = ed.edit.text().to_string();
    let (err, _) = validate(ed.field, &text);
    // An invalid value is not stored, except identifiers the user may
    // finish later (stored as typed, shown red).
    let store_anyway = matches!(
        ed.field,
        FieldId::TrackIsrc
            | FieldId::AlbumUpc
            | FieldId::TrackIswc
            | FieldId::AlbumRelease
            | FieldId::MarkerIsrc
    );
    if err.is_none() || store_anyway {
        if text != current(ed.field) {
            apply(ed.field, &text);
        }
        true
    } else {
        if let Some(a) = app() {
            a.status(&err.unwrap_or_default());
        }
        false
    }
}

pub fn cancel(shared: &Shared) {
    *edit_lock() = None;
    shared.set_text_focus(false);
    if let Some(a) = app() {
        a.changed();
    }
}

/// Keys for the field being edited; false when no field takes them.
pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    let field = match edit_lock().as_ref() {
        Some(e) => e.field,
        None => return false,
    };
    if ev.key == Some(Key::Tab) {
        let order = field_order();
        let k = order.iter().position(|f| *f == field);
        commit(shared);
        if let Some(k) = k {
            let n = order.len();
            let next = if ev.shift {
                (k + n - 1) % n
            } else {
                (k + 1) % n
            };
            begin(order[next], None, shared);
        }
        return true;
    }
    let res = {
        let mut g = edit_lock();
        let Some(e) = g.as_mut() else { return false };
        let r = e.edit.handle_key(ev, shared);
        if r == EditResult::Changed && upper(e.field) {
            let up = e.edit.text().to_uppercase();
            if up != e.edit.text() {
                let (c, a) = (e.edit.caret(), e.edit.anchor());
                e.edit.set_text(&up);
                e.edit.select(a, c);
            }
        }
        r
    };
    match res {
        EditResult::Submit => {
            commit(shared);
            run_action(field);
        }
        EditResult::Cancel => cancel(shared),
        _ => {}
    }
    if let Some(a) = app() {
        a.changed();
    }
    // Up and Down leave a field alone (no preset stepping while typing).
    res.consumed() || matches!(ev.key, Some(Key::Up) | Some(Key::Down))
}

/// Enter in an action field runs its action.
fn run_action(f: FieldId) {
    let Some(a) = app() else { return };
    match f {
        FieldId::SnapshotName => {
            let name = scratch(f);
            if !name.trim().is_empty() {
                a.take_snapshot(&name);
                set_scratch(f, "");
            }
        }
        FieldId::TemplateName => crate::lab::sound::save_template(),
        FieldId::PresetName => crate::lab::sound::save_preset_as(),
        FieldId::AiAsk => crate::lab::ai_view::ask(),
        _ => {}
    }
}

/// A mouse press in field `f` at `x` (display coordinates).
pub fn press(f: FieldId, x: f32, shift: bool, double: bool, shared: &Shared) {
    let same = editing() == Some(f);
    if !same {
        begin(f, Some(x), shared);
        return;
    }
    if let Some(e) = edit_lock().as_mut() {
        e.edit.press(x, shift, double);
    }
}

pub fn drag(x: f32) {
    if let Some(e) = edit_lock().as_mut() {
        e.edit.drag(x);
    }
}

pub fn release(shared: &Shared) {
    if let Some(e) = edit_lock().as_ref() {
        e.edit.release(shared);
    }
}

/// Draw field `f` with a caption above (`r` includes the caption; leave
/// 11 px below for a reason line) and register it.
#[allow(clippy::too_many_arguments)]
pub fn field(
    c: &mut Canvas,
    id: u32,
    r: R,
    pal: &Palette,
    label: &str,
    f: FieldId,
    shown: &str,
    help: &'static str,
) {
    if !label.is_empty() {
        caption(c, r.x, r.y, pal, label);
    }
    let b = if label.is_empty() {
        r
    } else {
        R::new(r.x, r.y + 11.0, r.w, r.h - 11.0)
    };
    let g = edit_lock();
    let (text, edit) = match g.as_ref() {
        Some(e) if e.field == f => (e.edit.text().to_string(), Some(&e.edit)),
        _ => (shown.to_string(), None),
    };
    let (err, warn) = validate(f, &text);
    let state = match (&err, &warn) {
        (Some(e), _) => FieldState::Error(e),
        (None, Some(w)) if edit.is_some() || is_cd_text(f) => FieldState::Warn(w),
        _ => FieldState::Normal,
    };
    draw_text_field(c, b, edit, &text, edit.is_some(), caret_on(), state, pal);
    drop(g);
    hit(id, b, Act::Field(f), help);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_reasons() {
        assert!(validate(FieldId::TrackIsrc, "SE-ABC-26-00001").0.is_none());
        assert!(validate(FieldId::TrackIsrc, "SEABC26")
            .0
            .unwrap()
            .contains("7 of 12"));
        assert!(validate(FieldId::TrackIsrc, "S1ABC2600001").0.is_some());
        assert!(validate(FieldId::AlbumUpc, "0123456789012").0.is_none());
        let e = validate(FieldId::AlbumUpc, "0123456789013").0.unwrap();
        assert!(e.contains("should be 2"), "{e}");
        assert!(
            validate(FieldId::AlbumUpc, "123456789012").0.is_some()
                || cd::valid_ean13(&cd::normalize_upc("123456789012"))
        );
        assert!(validate(FieldId::Num(Num::Gap), "1:30").0.is_none());
        assert!(validate(FieldId::Num(Num::Gap), "1:3x").0.is_some());
        assert!(validate(FieldId::TrackIndexes, "12.5, 1:02").0.is_none());
        assert!(validate(FieldId::TrackIndexes, "12.5, x").0.is_some());
        assert!(validate(FieldId::AlbumRelease, "2026-02-29").0.is_some());
        assert!(validate(FieldId::AlbumRelease, "2028-02-29").0.is_none());
        assert!(valid_iswc("T-345.246.800-3"));
        assert!(!valid_iswc("T-345.246.800-1"));
        // CD-Text: Swedish letters are Latin-1, others warn.
        assert!(validate(FieldId::TrackTitle, "Åska över ängen").1.is_none());
        let w = validate(FieldId::TrackTitle, "Črna gora").1.unwrap();
        assert!(w.contains("Latin-1") && w.contains('Č'));
        assert!(validate(FieldId::TrackLyricist, "Črna").1.is_none());
    }
}
