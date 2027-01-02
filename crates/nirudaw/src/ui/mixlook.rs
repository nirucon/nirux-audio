//! 1.17 mix: what every Mix look (DEFAULT, COMPACT, CONSOLE) shares.
//!
//! - Folder strips look like folders: a tint and a FOLDER tag in the
//!   folder's colour, and their name without a trailing "FOLDER" (the
//!   tag says it), so "DRUM FOLDER" reads "DRUM", not "DRUM FOL...".
//! - Names shrink before they are cut; the whole name shows on hover.
//! - A thin peak and average (RMS) meter by every fader, with a peak
//!   hold and a clip mark that a click clears. The average is worked out
//!   here from the meter readings the engine sends anyway (no work on
//!   the audio thread): the mean power of the peaks over about 300 ms.
use super::widgets as w;
use crate::model::{Project, Track, TrackKind};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::theme::Rgb;

/// The average's time (seconds).
pub const RMS_SECS: f32 = 0.3;

/// The name a strip shows: a folder's without a trailing "FOLDER" (the
/// FOLDER tag says it); true when it is shorter than the full name.
pub fn strip_name(t: &Track) -> (String, bool) {
    let full = w::track_name(t);
    if !t.x.folder {
        return (full, false);
    }
    let trimmed = full.trim_end();
    let up = trimmed.to_uppercase();
    for tail in [" FOLDER", "_FOLDER", "-FOLDER"] {
        if up.ends_with(tail) && trimmed.len() > tail.len() {
            let keep = trimmed[..trimmed.len() - tail.len()].trim_end().to_string();
            if !keep.is_empty() {
                return (keep, true);
            }
        }
    }
    (full, false)
}

/// The largest size from `max` down to `min` (half points) at which
/// `text` fits `room`; at `min` it is cut with an ellipsis. (size, the
/// text drawn, whether it was cut).
pub fn fit_size(
    c: &mut Canvas,
    face: Face,
    max: f32,
    min: f32,
    room: f32,
    text: &str,
) -> (f32, String, bool) {
    let mut size = max;
    while size > min && c.text_width(face, size, text, 0.0) > room {
        size -= 0.5;
    }
    let size = size.max(min);
    let t = w::fit(c, face, size, room, text);
    let cut = t != text;
    (size, t, cut)
}

/// A strip's name in `r`, shrunk to fit (down to `min`), vertically
/// centred: true when the whole name is not what shows (a tooltip then).
#[allow(clippy::too_many_arguments)]
pub fn draw_name(
    c: &mut Canvas,
    r: R,
    t: &Track,
    max: f32,
    min: f32,
    align: Align,
    col: Rgb,
    a: f32,
) -> bool {
    let (name, short) = strip_name(t);
    let (size, shown, cut) = fit_size(c, Face::Sans, max, min, r.w, &name);
    let x = match align {
        Align::Left => r.x,
        Align::Center => r.cx(),
        Align::Right => r.right(),
    };
    c.text(
        Face::Sans,
        size,
        x,
        r.cy() - size * 0.62,
        align,
        col,
        a,
        &shown,
    );
    cut || short
}

/// A folder strip's tint over its panel `r` (radius `rad`).
pub fn folder_tint(c: &mut Canvas, r: R, rad: f32, col: Rgb) {
    c.rrect(r, rad, col, 0.13);
    c.rrect_stroke(r.shrink(0.5), rad, col, 0.55, 1.0);
}

/// The FOLDER tag at `x` (its middle at `cy`), in the folder's colour;
/// its width. `right`: `x` is its right end.
pub fn folder_tag(c: &mut Canvas, x: f32, cy: f32, col: Rgb, right: bool) -> f32 {
    tag(c, x, cy, "FOLDER", col, right)
}

/// A plate with `label` at `x` (its middle at `cy`) in `col`: its width.
fn tag(c: &mut Canvas, x: f32, cy: f32, label: &str, col: Rgb, right: bool) -> f32 {
    let tw = c.text_width(Face::Sans, 6.5, label, 0.6) + 7.0;
    let r = R::new(if right { x - tw } else { x }, (cy - 5.5).round(), tw, 11.0);
    c.rrect(r, 2.5, col, 0.85);
    let ink = if col.0 as u32 + col.1 as u32 + col.2 as u32 > 420 {
        Rgb(24, 24, 28)
    } else {
        Rgb(244, 242, 236)
    };
    c.text_spaced(
        Face::Sans,
        6.5,
        r.x + 3.5,
        r.y + 1.8,
        Align::Left,
        ink,
        0.95,
        label,
        0.6,
    );
    tw
}

// 1.19 mix
/// What a strip is for, shown as a plate (a tag on its scribble strip)
/// and a subtle tint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A folder (it holds tracks): its own colour, as in 1.17.
    Folder,
    /// A return: a bus that tracks send to (reverbs, delays).
    Return,
    /// A group: a bus tracks play into (their output).
    Group,
    /// A VCA fader.
    Vca,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Folder => "FOLDER",
            Role::Return => "RETURN",
            Role::Group => "GROUP",
            Role::Vca => "VCA",
        }
    }

    /// The plate's colour (a folder's is its own, `col`).
    pub fn color(self, col: Rgb) -> Rgb {
        match self {
            Role::Folder => col,
            Role::Return => Rgb(72, 170, 188),
            Role::Group => Rgb(150, 118, 206),
            Role::Vca => Rgb(214, 160, 64),
        }
    }
}

/// A bus's name says it is a return (REVERB, DELAY, FX, RETURN, ...),
/// before anything sends to it.
fn return_name(name: &str) -> bool {
    let n = name.to_uppercase();
    n.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
        ["FX", "RET", "REV", "DLY", "VRB"].contains(&w)
            || ["VERB", "DELAY", "ECHO", "RETURN", "HALL", "PLATE", "SPACE"]
                .iter()
                .any(|k| w.contains(k))
    })
}

/// Track `t`'s role (None: a plain track, or a bus with nothing in it
/// yet and no return's name).
pub fn role(p: &Project, t: &Track) -> Option<Role> {
    if t.kind == TrackKind::Vca {
        return Some(Role::Vca);
    }
    if t.x.folder {
        return Some(Role::Folder);
    }
    if t.kind != TrackKind::Bus {
        return None;
    }
    if senders(p, t.id) > 0 {
        return Some(Role::Return);
    }
    if p.tracks.iter().any(|o| o.output == Some(t.id)) {
        return Some(Role::Group);
    }
    return_name(&t.name).then_some(Role::Return)
}

/// How many tracks send to bus `id`.
pub fn senders(p: &Project, id: u32) -> usize {
    p.tracks
        .iter()
        .filter(|o| o.sends.iter().any(|s| s.to == id))
        .count()
}

/// The tracks a strip under the pointer lights (1.19 mix): a return's
/// senders, or a send's bus (`send` the send under the pointer).
pub fn lit_by(p: &Project, hover: Option<u32>, send: Option<usize>) -> Vec<u32> {
    let Some(t) = hover.and_then(|id| p.track(id)) else {
        return Vec::new();
    };
    if let Some(s) = send.and_then(|k| t.sends.get(k)) {
        return vec![s.to];
    }
    if role(p, t) == Some(Role::Return) {
        return p
            .tracks
            .iter()
            .filter(|o| o.sends.iter().any(|s| s.to == t.id))
            .map(|o| o.id)
            .collect();
    }
    Vec::new()
}

/// A role's tint over its panel `r` (radius `rad`): a folder's as in
/// 1.17, the others a little fainter.
pub fn role_tint(c: &mut Canvas, r: R, rad: f32, role: Role, col: Rgb) {
    match role {
        Role::Folder => folder_tint(c, r, rad, col),
        _ => {
            let k = role.color(col);
            c.rrect(r, rad, k, 0.09);
            c.rrect_stroke(r.shrink(0.5), rad, k, 0.45, 1.0);
        }
    }
}

/// A role's plate (tag) at `x`, its middle at `cy`: its width. `right`:
/// `x` is its right end.
pub fn role_tag(c: &mut Canvas, x: f32, cy: f32, role: Role, col: Rgb, right: bool) -> f32 {
    tag(c, x, cy, role.label(), role.color(col), right)
}

/// A send count badge (a return's senders) with its right end at `x`:
/// its width.
pub fn count_badge(c: &mut Canvas, x: f32, cy: f32, n: usize, col: Rgb) -> f32 {
    let label = n.to_string();
    let tw = (c.text_width(Face::Sans, 6.5, &label, 0.0) + 7.0).max(11.0);
    let r = R::new(x - tw, (cy - 5.5).round(), tw, 11.0);
    c.rrect(r, 5.5, col, 0.9);
    c.text(
        Face::Sans,
        6.5,
        r.cx(),
        r.y + 1.8,
        Align::Center,
        Rgb(24, 24, 28),
        0.95,
        &label,
    );
    tw
}

/// A strip lit by the pointer on a return or a send: an outline.
pub fn lit_outline(c: &mut Canvas, r: R, rad: f32) {
    c.rrect_stroke(r.shrink(1.0), rad, Rgb(120, 220, 236), 0.95, 2.0);
}

/// One track's meter state between frames.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ballistics {
    /// Mean square of the readings (the average's), per side.
    pub ms: [f32; 2],
    /// It reached 0 dBFS (cleared by a click).
    pub clip: bool,
    /// The long average while the song plays (MIX LEVEL's GAIN STAGE).
    pub avg: crate::mixlevel::Avg,
    /// The peak (falling 24 dB a second), its hold and the hold's age.
    pub peak: f32,
    pub hold: f32,
    pub hold_age: f32,
}

impl Ballistics {
    /// One frame's readings `l`, `r` (linear peaks) `dt` seconds after
    /// the last; `playing`: they count for the long average.
    pub fn step(&mut self, l: f32, r: f32, dt: f32, playing: bool) {
        let k = 1.0 - (-dt.max(0.0) / RMS_SECS).exp();
        for (m, v) in self.ms.iter_mut().zip([l, r]) {
            let v = if v.is_finite() { v.max(0.0) } else { 0.0 };
            *m += k * (v * v - *m);
            if *m < 1e-12 {
                *m = 0.0;
            }
        }
        let v = l.max(r);
        let v = if v.is_finite() { v.max(0.0) } else { 0.0 };
        self.peak = v.max(self.peak * crate::model::db_to_gain(-24.0 * dt));
        if v >= self.hold {
            self.hold = v;
            self.hold_age = 0.0;
        } else {
            self.hold_age += dt;
            if self.hold_age > 1.5 {
                self.hold *= crate::model::db_to_gain(-12.0 * dt);
            }
        }
        if self.peak < 1e-6 {
            self.peak = 0.0;
        }
        if self.hold < 1e-6 {
            self.hold = 0.0;
        }
        if l >= 1.0 || r >= 1.0 {
            self.clip = true;
        }
        if playing {
            self.avg.add(l.max(r));
        }
    }

    /// The average as linear levels per side.
    pub fn rms(&self) -> [f32; 2] {
        [self.ms[0].sqrt(), self.ms[1].sqrt()]
    }
}

thread_local! {
    /// Every track's meter state (id 0: the master), shared by the three
    /// looks and MIX LEVEL's GAIN STAGE; the time of the last step.
    static BALLS: std::cell::RefCell<(std::collections::HashMap<u32, Ballistics>, Option<std::time::Instant>)> =
        std::cell::RefCell::new((std::collections::HashMap::new(), None));
}

/// One step of every meter from the engine's status (called by each
/// look's overlay; a second call in the same frame does nothing).
pub fn step_all(st: &crate::ipc::Status) {
    let now = std::time::Instant::now();
    BALLS.with(|b| {
        let (map, last) = &mut *b.borrow_mut();
        let dt = last.map_or(1.0 / 30.0, |t| now.duration_since(t).as_secs_f32());
        if dt < 0.01 {
            return;
        }
        *last = Some(now);
        let dt = dt.min(0.5);
        for m in &st.meters {
            map.entry(m.id).or_default().step(m.l, m.r, dt, st.playing);
        }
        map.entry(0)
            .or_default()
            .step(st.master[0], st.master[1], dt, st.playing);
    });
}

/// Track `id`'s meter state (0: the master).
pub fn ball(id: u32) -> Ballistics {
    BALLS.with(|b| b.borrow().0.get(&id).copied().unwrap_or_default())
}

/// Forget track `id`'s clip mark (a click on it); every track's with
/// `None`.
pub fn clear_clip(id: Option<u32>) {
    BALLS.with(|b| {
        for (k, v) in b.borrow_mut().0.iter_mut() {
            if id.is_none_or(|id| id == *k) {
                v.clip = false;
            }
        }
    });
}

/// The long averages while playing (GAIN STAGE), per track.
pub fn long_avg(id: u32) -> Option<crate::mixlevel::Avg> {
    BALLS.with(|b| b.borrow().0.get(&id).map(|v| v.avg))
}

/// Start the long averages again (after GAIN STAGE trimmed).
pub fn reset_avg() {
    BALLS.with(|b| {
        for v in b.borrow_mut().0.values_mut() {
            v.avg = Default::default();
        }
    });
}

/// A number that changes when any average or clip mark does (the
/// overlays' looks).
pub fn look() -> u64 {
    BALLS.with(|b| {
        let mut h: u64 = 11;
        for (k, v) in b.borrow().0.iter() {
            let [l, r] = v.rms();
            h = h
                .wrapping_add(*k as u64 * 131)
                .wrapping_add((l * 300.0) as u64 * 7)
                .wrapping_add((r * 300.0) as u64 * 13)
                .wrapping_add((v.peak * 300.0) as u64 * 19)
                .wrapping_add((v.hold * 300.0) as u64 * 23)
                .wrapping_add(v.clip as u64 * 17);
        }
        h
    })
}

/// The clip mark's place over a meter `m`.
pub fn clip_rect(m: R) -> R {
    R::new(m.x, m.y - 6.0, m.w, 4.0)
}

/// The average drawn over a peak meter `m` (two sides, as `w::meter`
/// draws them): a lighter column up to it with a line on top.
pub fn rms_over(c: &mut Canvas, m: R, rms: [f32; 2]) {
    let gap = 1.0;
    let cw = ((m.w - gap) / 2.0).max(1.0);
    for (i, v) in rms.iter().enumerate() {
        let p = w::meter_pos(*v);
        if p <= 0.0 {
            continue;
        }
        let x = m.x + i as f32 * (cw + gap);
        let h = (p * m.h).round();
        let inner = R::new(x + cw * 0.25, m.bottom() - h, (cw * 0.5).max(1.0), h);
        c.rect(inner, Rgb::WHITE, 0.22);
        c.rect(R::new(x, m.bottom() - h, cw, 1.0), Rgb::WHITE, 0.75);
    }
}

/// The clip mark over meter `m`: red when it clipped, a dark slot else.
pub fn clip_mark(c: &mut Canvas, m: R, clipped: bool) {
    let r = clip_rect(m);
    if clipped {
        c.rrect(r, 1.0, Rgb(236, 48, 36), 1.0);
    } else {
        c.rrect(r, 1.0, Rgb::BLACK, 0.35);
    }
}

/// A thin single meter (CONSOLE, by its fader): the average as the bar,
/// the peak as a bright line, the hold as a tick, the clip mark on top.
pub fn thin_meter(
    c: &mut Canvas,
    m: R,
    peak: f32,
    rms: f32,
    hold: f32,
    clipped: bool,
    pal: &Palette,
) {
    c.rect(m, Rgb(10, 10, 10), 0.9);
    let y_of = |v: f32| m.bottom() - (w::meter_pos(v) * m.h).round();
    let rp = w::meter_pos(rms);
    if rp > 0.0 {
        let top = y_of(rms);
        let col = if rms >= 1.0 {
            pal.warn
        } else if rms >= crate::model::db_to_gain(-6.0) {
            Rgb(236, 176, 64)
        } else {
            pal.led
        };
        c.rect(R::new(m.x, top, m.w, m.bottom() - top), col, 0.9);
    }
    if w::meter_pos(peak) > 0.0 {
        c.rect(R::new(m.x, y_of(peak), m.w, 1.0), Rgb::WHITE, 0.85);
    }
    if w::meter_pos(hold) > 0.0 {
        let col = if hold >= 1.0 { pal.warn } else { pal.text };
        c.rect(R::new(m.x - 1.0, y_of(hold), m.w + 2.0, 1.0), col, 0.9);
    }
    clip_mark(c, m, clipped);
}

/// The tooltip's words for a strip name that does not show whole.
pub fn name_tip(t: &Track) -> String {
    if t.x.folder {
        format!("{} (folder)", w::track_name(t))
    } else {
        w::track_name(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> Track {
        let mut p = crate::model::Project::new("x");
        crate::ops::apply(
            &mut p,
            &crate::ops::Op::NewFolder {
                ids: Vec::new(),
                name: name.into(),
                index: None,
            },
        )
        .unwrap();
        (*p.tracks[0]).clone()
    }

    #[test]
    fn a_folder_strip_drops_its_folder_word_and_others_keep_their_name() {
        let f = folder("DRUM FOLDER");
        assert!(f.x.folder);
        assert_eq!(strip_name(&f), ("DRUM".into(), true));
        assert_eq!(strip_name(&folder("Keys folder")).0, "Keys");
        // "FOLDER" alone stays.
        assert_eq!(strip_name(&folder("FOLDER")), ("FOLDER".into(), false));
        assert_eq!(strip_name(&folder("GIT")), ("GIT".into(), false));
        let mut t = f.clone();
        t.x.folder = false;
        assert_eq!(strip_name(&t), ("DRUM FOLDER".into(), false));
    }

    #[test]
    fn the_average_settles_on_the_rms_of_the_readings_and_clips_latch() {
        let mut b = Ballistics::default();
        for _ in 0..120 {
            b.step(0.5, 0.25, 1.0 / 30.0, true);
        }
        let [l, r] = b.rms();
        assert!((l - 0.5).abs() < 0.01 && (r - 0.25).abs() < 0.01, "{l} {r}");
        assert!(!b.clip);
        b.step(1.0, 0.2, 1.0 / 30.0, true);
        assert!(b.clip, "a reading at 0 dBFS marks a clip");
        for _ in 0..200 {
            b.step(0.0, 0.0, 1.0 / 30.0, false);
        }
        assert!(b.clip, "it stays until clicked");
        assert!(b.rms()[0] < 1e-3);
        assert_eq!(b.avg.reads, 121, "only readings while playing count");
    }
}
