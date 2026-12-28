//! The Timeline page: the whole album as clips with waveforms, the CD
//! markers above them (track starts, pregaps, index marks), vinyl or
//! tape sides, and under them the master's short-term loudness and its
//! true peaks, and the error scan. Everything is edited with the mouse
//! (move, trim, fades, gain, markers, reorder) or the keys, every edit is
//! a step in the undo history, and nothing touches the files.
use crate::lab::app::{app, App, Num};
use crate::lab::fields::{self, FieldId};
use crate::lab::widgets::{
    btn, caption, clear_hits, find, fit, hit, ink, mmss, mono, msf, panel, txt, Act,
};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use nirumasterlab_core::params::{CEILING, LOUDNESS};
use nirumasterlab_core::project::Curve;
use nirumasterlab_core::timeline::{self, Edge, Layout, Snap};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub const ID_TIMELINE: u32 = 16;

const SIDEBAR: f32 = 286.0;
const RULER: f32 = 18.0;
const MARKS: f32 = 22.0;
const SIDES: f32 = 13.0;
const LOUD: f32 = 74.0;
const TPL: f32 = 12.0;
const SCAN: f32 = 12.0;
const BAR: f32 = 10.0;

// Commands.
const ZOOM_IN: u32 = 1;
const ZOOM_OUT: u32 = 2;
const FIT: u32 = 3;
const SNAP: u32 = 4;
const GRID: u32 = 5;
const SPLIT: u32 = 6;
const INDEX: u32 = 7;
const START: u32 = 8;
const UNDO: u32 = 9;
const REDO: u32 = 10;
const SCAN_ALL: u32 = 11;
const PLAY_RANGE: u32 = 12;
const REMOVE_CLIP: u32 = 13;
const REPLACE: u32 = 14;
const SCAN_ONE: u32 = 15;
const FOLLOW: u32 = 16;
const CLEAR_RANGE: u32 = 17;
// 0.60: track markers (songs inside a track), the join, NIRUDAW.
const SONG_START: u32 = 18;
const HEAR_JOIN: u32 = 19;
const OPEN_DAW: u32 = 20;
const SNAP_ATTACK: u32 = 21;
const SNAP_QUIET: u32 = 22;
const DELETE_MARKER: u32 = 23;
const USE_OFFER: u32 = 24;
// Picks.
const CURVE_IN: u32 = 30;
const CURVE_OUT: u32 = 31;
const CURVE_JOIN: u32 = 32;
const HUM: u32 = 33;
const HISTORY: u32 = 34;
const FINDING: u32 = 35;
/// 0.60: a problem spot on the SCAN lane.
const SPOT: u32 = 36;

const GRIDS: [f64; 5] = [0.0, 0.1, 0.5, 1.0, 5.0];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// Move a clip: the offset when grabbed and where.
    Move {
        t: usize,
        c: usize,
        x0: f32,
        off0: f64,
    },
    /// Reorder: the clip followed the mouse out of the lane.
    Reorder {
        t: usize,
        c: usize,
        x: f32,
    },
    Trim {
        t: usize,
        c: usize,
        edge: Edge,
        x0: f32,
        applied: f64,
    },
    FadeIn {
        t: usize,
    },
    FadeOut {
        t: usize,
    },
    Join {
        t: usize,
        c: usize,
    },
    Gain {
        t: usize,
        c: usize,
        y0: f32,
        g0: f32,
    },
    Marker {
        t: usize,
    },
    Index {
        t: usize,
        k: usize,
    },
    /// A track marker (0.60).
    Song {
        t: usize,
        k: usize,
    },
    Range {
        x0: f64,
    },
    Scroll {
        x0: f32,
        s0: f64,
    },
}

struct View {
    /// Pixels per second and the second at the left edge.
    zoom: f64,
    scroll: f64,
    snap: bool,
    grid: usize,
    follow: bool,
    drag: Option<Drag>,
    /// The zoom was set by the user (else it fits the album).
    zoomed: bool,
    hist_scroll: usize,
    /// Following the playhead: the glide of the view.
    glide: crate::lab::playhead::Follow,
}

static VIEW: Mutex<View> = Mutex::new(View {
    zoom: 4.0,
    scroll: 0.0,
    snap: true,
    grid: 0,
    follow: true,
    drag: None,
    zoomed: false,
    hist_scroll: 0,
    glide: crate::lab::playhead::Follow::NEW,
});

/// The drawn playhead (seconds), interpolated from the audio clock once
/// per frame (`playhead::Interp`); the look, the follow and the overlay
/// of one frame all use the same value.
static PLAY: Mutex<(
    crate::lab::playhead::Interp,
    Option<std::time::Instant>,
    f64,
)> = Mutex::new((crate::lab::playhead::Interp::new(), None, 0.0));

/// The frames a second the playhead needs: a quarter pixel a frame at
/// most (the line is drawn in quarter pixels), the display's rate while
/// the view glides; 0 (the kit's pace, about 30) when that is enough.
pub fn wanted_fps() -> u32 {
    let v = view();
    if v.glide.moving() {
        return 240;
    }
    let need = v.zoom * 4.0;
    if need <= 30.0 {
        0
    } else {
        need.ceil().min(240.0) as u32
    }
}

pub fn smooth_pos(a: &App) -> f64 {
    let now = std::time::Instant::now();
    let mut g = PLAY.lock().unwrap_or_else(|e| e.into_inner());
    if g.1
        .is_some_and(|t| now.duration_since(t).as_secs_f64() < 0.004)
    {
        return g.2;
    }
    let rate = a.state().out_rate.max(1) as f64;
    let raw = a.ctl.pos.load(Ordering::Relaxed);
    let playing = a.ctl.playing.load(Ordering::Relaxed);
    let v = g.0.update(raw, rate, playing, now);
    g.1 = Some(now);
    g.2 = v;
    v
}

fn view() -> std::sync::MutexGuard<'static, View> {
    VIEW.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the lanes are.
#[derive(Clone, Copy, Debug)]
struct Geo {
    area: R,
    ruler: R,
    marks: R,
    sides: R,
    clips: R,
    loud: R,
    tp: R,
    scan: R,
    bar: R,
    side: R,
}

fn geo(rect: R) -> Geo {
    let x = rect.x + 8.0;
    let w = rect.w - SIDEBAR - 24.0;
    let top = rect.y + 34.0;
    let bottom = rect.bottom() - 6.0;
    let fixed = RULER + MARKS + SIDES + LOUD + TPL + SCAN + BAR + 12.0;
    let clips_h = (bottom - top - fixed).max(80.0);
    let mut y = top;
    let mut lane = |h: f32, gap: f32| {
        y += gap;
        let r = R::new(x, y, w, h);
        y += h;
        r
    };
    let ruler = lane(RULER, 0.0);
    let marks = lane(MARKS, 0.0);
    let sides = lane(SIDES, 0.0);
    let clips = lane(clips_h, 0.0);
    let loud = lane(LOUD, 4.0);
    let tp = lane(TPL, 0.0);
    let scan = lane(SCAN, 0.0);
    let bar = lane(BAR, 4.0);
    Geo {
        area: R::new(x, top, w, bottom - top),
        ruler,
        marks,
        sides,
        clips,
        loud,
        tp,
        scan,
        bar,
        side: R::new(
            rect.right() - SIDEBAR - 8.0,
            rect.y + 4.0,
            SIDEBAR,
            rect.h - 8.0,
        ),
    }
}

fn tx(v: &View, g: &Geo, t: f64) -> f32 {
    g.area.x + ((t - v.scroll) * v.zoom) as f32
}

fn xt(v: &View, g: &Geo, x: f32) -> f64 {
    v.scroll + (x - g.area.x) as f64 / v.zoom
}

/// The content's look: everything but the playhead (the overlay), so
/// playing redraws only the playhead's strips.
pub fn look(shared: &Shared) -> u64 {
    let Some(a) = app() else { return 0 };
    let base = crate::lab::views::look_base();
    let playing = a.ctl.playing.load(Ordering::Relaxed);
    let mut v = view();
    // Follow the playhead while playing: the view glides a page when the
    // playhead passes 85 % of it (`playhead::Follow`).
    if playing && v.follow && v.drag.is_none() {
        let g = geo(crate::lab::page_rect());
        let playhead = smooth_pos(a);
        let width = g.area.w as f64 / v.zoom;
        let now = std::time::Instant::now();
        let s = v.scroll;
        v.scroll = v.glide.scroll(s, playhead, width, now);
    } else {
        v.glide.stop();
    }
    base ^ (v.zoom.to_bits() >> 8)
        ^ v.scroll.to_bits().rotate_left(3)
        ^ (v.snap as u64) << 5
        ^ (v.grid as u64) << 9
        ^ (v.follow as u64) << 13
        ^ shared.generation().rotate_left(40)
}

/// The playhead's look: its pixel column.
pub fn overlay_look(_shared: &Shared) -> u64 {
    let Some(a) = app() else { return 0 };
    let pos = smooth_pos(a);
    let v = view();
    let g = geo(crate::lab::page_rect());
    // A quarter pixel: the line is drawn anti-aliased between pixels.
    let px = (tx(&v, &g, pos) * 4.0).round() as i64;
    (px as u64).wrapping_mul(0x9e37_79b9) | 1
}

/// The playhead over the cached lanes.
pub fn draw_overlay(c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) -> Vec<R> {
    let Some(a) = app() else { return Vec::new() };
    let pos = smooth_pos(a);
    let v = view();
    let g = geo(rect);
    let px = (tx(&v, &g, pos) * 4.0).round() / 4.0;
    if px < g.area.x || px > g.area.right() {
        return Vec::new();
    }
    c.line(px, g.ruler.y, px, g.scan.bottom(), pal.led, 0.95, 1.5);
    vec![R::new(
        px - 2.5,
        g.ruler.y - 1.0,
        5.0,
        g.scan.bottom() - g.ruler.y + 2.0,
    )]
}

fn colour(pal: &Palette, k: usize) -> Rgb {
    // Alternate two tints of the theme so neighbours read apart.
    if k % 2 == 0 {
        pal.accent
    } else {
        pal.accent.mix(pal.lcd_on, 0.45)
    }
}

/// Fit the whole album into the view.
fn fit_all(v: &mut View, g: &Geo, total: f64) {
    let t = total.max(10.0) * 1.03;
    v.zoom = (g.area.w as f64 / t).clamp(0.02, 4000.0);
    v.scroll = 0.0;
}

fn snap_of(v: &View) -> Snap {
    Snap {
        grid: (GRIDS[v.grid] > 0.0).then_some(GRIDS[v.grid]),
        cd_frames: v.snap,
        edges: v.snap,
    }
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_TIMELINE);
    let Some(a) = app() else { return };
    let g = geo(rect);
    let st = a.state();
    let lay = st.layout();
    let rate = st.out_rate.max(1) as f64;
    let playhead = a.ctl.pos.load(Ordering::Relaxed) as f64 / rate;
    let playing = a.ctl.playing.load(Ordering::Relaxed);
    let mut v = view();
    if !v.zoomed {
        fit_all(&mut v, &g, lay.total);
    }
    let _ = playing;
    toolbar(c, rect, pal, &v, &st.history);
    let ink = ink(pal);
    let n = st.project.tracks.len();
    // Lane frames.
    c.rrect_stroke(g.clips, 2.0, ink, 0.15, 1.0);
    c.rrect_stroke(g.loud, 2.0, ink, 0.15, 1.0);
    let saved = c.clip;
    c.clip = Some(g.area);
    // Ruler: ticks every second, minute or so for the zoom.
    let step = [1.0f64, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0]
        .into_iter()
        .find(|s| s * v.zoom >= 60.0)
        .unwrap_or(600.0);
    let t0 = (v.scroll / step).floor() * step;
    let mut t = t0;
    while tx(&v, &g, t) < g.area.right() {
        let x = tx(&v, &g, t);
        c.line(x, g.ruler.y + 10.0, x, g.ruler.bottom(), ink, 0.4, 1.0);
        c.line(x, g.clips.y, x, g.clips.bottom(), ink, 0.05, 1.0);
        mono(c, x + 2.0, g.ruler.y, Align::Left, pal, 0.6, &mmss(t));
        t += step;
    }
    if let Some((r0, r1)) = st.range {
        let (x0, x1) = (tx(&v, &g, r0), tx(&v, &g, r1));
        c.rect(
            R::new(x0, g.ruler.y, x1 - x0, g.area.h - BAR - 4.0),
            pal.accent,
            0.10,
        );
    }
    hit(
        ID_TIMELINE,
        g.ruler,
        Act::Area(1),
        "Click: playhead; double click: play; drag: select a range",
    );
    // Sides.
    let d = &st.project.deliver;
    let side_max = if d.vinyl {
        Some((
            nirumasterlab_core::deliver::vinyl_side_limits(d.vinyl_size, d.vinyl_rpm),
            "VINYL",
        ))
    } else if d.tape {
        let t = nirumasterlab_core::deliver::tape_side_seconds(&d.tape_kind);
        Some(((t, t), "TAPE"))
    } else {
        None
    };
    if let Some(((comfort, most), kind)) = side_max {
        for (name, a0, a1, secs) in timeline::sides(&st.project, &lay, most) {
            let (x0, x1) = (
                tx(&v, &g, lay.tracks[a0].start),
                tx(&v, &g, lay.tracks[a1].end),
            );
            let col = if secs > most {
                pal.warn
            } else if secs > comfort {
                crate::lab::views::AMBER
            } else {
                ink
            };
            c.rect(
                R::new(x0, g.sides.y + 2.0, x1 - x0, g.sides.h - 4.0),
                col,
                0.18,
            );
            let label = format!("{kind} SIDE {name}  {}", mmss(secs));
            c.text(
                Face::Sans,
                7.5,
                x0 + 3.0,
                g.sides.y + 1.0,
                Align::Left,
                col,
                0.9,
                &label,
            );
        }
    }
    // Clips.
    let ceiling = shared.get(CEILING);
    let lane = g.clips.shrink(3.0);
    let sel_clip = st.clip;
    for p in lay.clips.iter() {
        let x0 = tx(&v, &g, p.start);
        let x1 = tx(&v, &g, p.end());
        if x1 < g.area.x || x0 > g.area.right() {
            continue;
        }
        let r = R::new(x0, lane.y, (x1 - x0).max(1.0), lane.h);
        let col = colour(pal, p.track);
        let selected = sel_clip == Some((p.track, p.clip));
        c.rect(r, col, if selected { 0.22 } else { 0.12 });
        c.rrect_stroke(
            r,
            1.5,
            col,
            if selected { 0.95 } else { 0.5 },
            if selected { 1.5 } else { 1.0 },
        );
        // The waveform from the composed track's peaks.
        if let Some(inf) = st.info(p.track) {
            let span = lay.tracks[p.track];
            let peaks = &inf.peaks;
            if !peaks.is_empty() && inf.rate > 0 {
                let per = inf.rate as f64 / crate::lab::app::PEAK_BLOCK as f64;
                let mid = r.cy();
                let hh = r.h * 0.42;
                let xa = x0.max(g.area.x) as i32;
                let xb = x1.min(g.area.right()) as i32;
                for px in xa..xb {
                    let ta = xt(&v, &g, px as f32) - span.start;
                    let tb = xt(&v, &g, px as f32 + 1.0) - span.start;
                    let ia = (ta * per).max(0.0) as usize;
                    let ib = ((tb * per) as usize).max(ia + 1).min(peaks.len());
                    if ia >= peaks.len() {
                        break;
                    }
                    let (mut lo, mut hi) = (0.0f32, 0.0f32);
                    for k in ia..ib {
                        lo = lo.min(peaks[k].0);
                        hi = hi.max(peaks[k].1);
                    }
                    c.line(
                        px as f32 + 0.5,
                        mid - hi * hh,
                        px as f32 + 0.5,
                        mid - lo * hh,
                        col,
                        0.8,
                        1.0,
                    );
                }
            }
        }
        let t = &st.project.tracks[p.track];
        let clips = t.all_clips();
        let cl = &clips[p.clip];
        // The gain line.
        let gy = gain_y(lane, cl.gain);
        c.line(
            x0 + 2.0,
            gy,
            x1 - 2.0,
            gy,
            ink,
            if cl.gain != 0.0 { 0.75 } else { 0.25 },
            1.0,
        );
        if cl.gain != 0.0 && x1 - x0 > 60.0 {
            mono(
                c,
                x0 + 4.0,
                gy - 11.0,
                Align::Left,
                pal,
                0.8,
                &format!("{:+.1} dB", cl.gain),
            );
        }
        if x1 - x0 > 50.0 {
            let name = if p.clip == 0 {
                format!("{} {}", st.project.song_number(p.track, 0), t.name())
            } else {
                format!("{}.{}", p.track + 1, p.clip + 1)
            };
            let name = fit(c, &name, 9.0, x1 - x0 - 8.0);
            c.text(
                Face::Sans,
                9.0,
                x0 + 4.0,
                lane.y + 2.0,
                Align::Left,
                ink,
                0.95,
                &name,
            );
        }
        if cl.repair.active() {
            c.text(
                Face::Mono,
                7.5,
                x1 - 4.0,
                lane.bottom() - 11.0,
                Align::Right,
                ink,
                0.8,
                "REPAIR",
            );
        }
        // Outer fades (first and last clip) and joins.
        let last = p.clip + 1 == clips.len();
        if p.clip == 0 {
            fade_shape(
                c,
                lane,
                x0,
                (t.fade_in * v.zoom) as f32,
                t.curve_in,
                false,
                ink,
            );
            c.rect(
                R::new(x0 + (t.fade_in * v.zoom) as f32 - 3.0, lane.y, 7.0, 7.0),
                ink,
                0.9,
            );
        }
        if last {
            let w = (t.fade_out * v.zoom) as f32;
            fade_shape(c, lane, x1 - w, w, t.curve_out, true, ink);
            c.rect(R::new(x1 - w - 4.0, lane.y, 7.0, 7.0), ink, 0.9);
        }
        if p.clip > 0 {
            let w = if cl.pre < 0.0 { -cl.pre } else { cl.fade };
            let jw = (w * v.zoom) as f32;
            c.rect(R::new(x0 + jw - 3.0, lane.y + 9.0, 6.0, 6.0), ink, 0.7);
        }
    }
    // Crossfades between tracks: an X over the overlap.
    for (i, s) in lay.tracks.iter().enumerate().skip(1) {
        let prev = lay.tracks[i - 1];
        if s.start < prev.end {
            let (x0, x1) = (tx(&v, &g, s.start), tx(&v, &g, prev.end));
            c.line(x0, lane.y, x1, lane.bottom(), ink, 0.5, 1.0);
            c.line(x0, lane.bottom(), x1, lane.y, ink, 0.5, 1.0);
        }
    }
    // Markers: index 1 flags, pregaps, index marks.
    for (i, s) in lay.tracks.iter().enumerate() {
        let x = tx(&v, &g, s.index1);
        let xp = tx(&v, &g, s.pregap);
        if i > 0 && x - xp > 1.0 {
            c.rect(R::new(xp, g.marks.y + 14.0, x - xp, 4.0), ink, 0.25);
        }
        c.line(x, g.marks.y, x, g.clips.bottom(), pal.led, 0.7, 1.0);
        c.polygon(
            &[
                (x, g.marks.y + 2.0),
                (x + 14.0, g.marks.y + 2.0),
                (x + 14.0, g.marks.y + 13.0),
                (x, g.marks.y + 13.0),
            ],
            pal.led,
            0.85,
        );
        c.text(
            Face::Mono,
            8.0,
            x + 2.0,
            g.marks.y + 2.0,
            Align::Left,
            pal.lcd_bg,
            1.0,
            &format!("{}", st.project.song_number(i, 0)),
        );
        let t = &st.project.tracks[i];
        for (k, ix) in t.indexes.iter().enumerate() {
            let xi = tx(&v, &g, s.index1 + ix);
            c.line(xi, g.marks.y + 6.0, xi, g.clips.bottom(), pal.led, 0.4, 1.0);
            c.text(
                Face::Mono,
                7.0,
                xi + 2.0,
                g.marks.y + 4.0,
                Align::Left,
                ink,
                0.8,
                &format!("{}", k + 2),
            );
        }
    }
    // Track markers (0.60): a new song inside a track, with its album
    // number and title on the waveform.
    for (i, s) in lay.tracks.iter().enumerate() {
        let t = &st.project.tracks[i];
        for (k, m) in t.markers.iter().enumerate() {
            let x = tx(&v, &g, s.start + m.at);
            if x < g.area.x - 300.0 || x > g.area.right() {
                continue;
            }
            let selected = st.marker == Some((i, k));
            let col = pal.accent;
            c.polygon(
                &[
                    (x, g.marks.y + 12.0),
                    (x + 8.0, g.marks.y + 16.5),
                    (x, g.marks.y + 21.0),
                ],
                col,
                1.0,
            );
            c.line(
                x,
                g.marks.y + 12.0,
                x,
                g.clips.bottom(),
                col,
                if selected { 1.0 } else { 0.85 },
                if selected { 2.5 } else { 1.5 },
            );
            let n = st.project.song_number(i, k + 1);
            let label = fit(c, &format!("{n} {}", t.song_title(k + 1)), 9.0, 220.0);
            let lw = c.text_width(Face::Sans, 9.0, &label, 0.0) + 8.0;
            let lr = R::new(x + 2.0, lane.y + 15.0, lw, 14.0);
            c.rrect(lr, 2.0, col, if selected { 0.95 } else { 0.75 });
            c.text(
                Face::Sans,
                9.0,
                lr.x + 4.0,
                lr.y + 1.5,
                Align::Left,
                pal.lcd_bg,
                1.0,
                &label,
            );
        }
    }
    // 0.60: the notes (the client's feedback read on Start's DELIVER
    // step, AI ASSIST's notes): an amber flag at the time, a bar over a
    // range, the words beside it.
    for n in st.project.notes.iter().filter(|n| !n.done) {
        let Some(t0) = crate::lab::flow_ops::note_time(n, &st.project, &lay) else {
            continue;
        };
        let x = tx(&v, &g, t0);
        if x < g.area.x - 2.0 || x > g.area.right() {
            continue;
        }
        let amber = crate::lab::views::AMBER;
        if let Some(e) = n.end {
            let x1 = tx(&v, &g, t0 + (e - n.start.unwrap_or(0.0)).max(0.0));
            c.rect(R::new(x, g.clips.y, (x1 - x).max(1.0), 3.0), amber, 0.8);
        }
        c.line(x, g.marks.y + 14.0, x, g.clips.bottom(), amber, 0.6, 1.0);
        c.polygon(
            &[
                (x, g.marks.y + 14.0),
                (x + 7.0, g.marks.y + 17.0),
                (x, g.marks.y + 20.0),
            ],
            amber,
            0.95,
        );
        let words = crate::lab::widgets::fit(c, &n.text, 7.5, 160.0);
        c.text(
            Face::Sans,
            7.5,
            x + 9.0,
            g.marks.y + 13.0,
            Align::Left,
            amber,
            0.95,
            &words,
        );
    }
    hit(
        ID_TIMELINE,
        g.marks,
        Act::Area(2),
        "Drag a flag: CD track start (index 1); a small mark: an index; a triangle: a song start (track marker)",
    );
    // Loudness lane: the master's short-term loudness, the mix dimmed.
    let target = shared.get(LOUDNESS);
    let (top, bot) = (0.0f32, -36.0f32);
    let ly = |l: f32| g.loud.bottom() - g.loud.h * ((l - bot) / (top - bot)).clamp(0.0, 1.0);
    c.line(
        g.loud.x,
        ly(target),
        g.loud.right(),
        ly(target),
        pal.accent,
        0.6,
        1.0,
    );
    // The calibrated listening level (dotted).
    let marker = crate::lab::monitor::shared().target_lufs();
    if marker > bot && marker < top {
        let my = ly(marker);
        let mut x0 = g.loud.x;
        while x0 < g.loud.right() {
            c.line(
                x0,
                my,
                (x0 + 4.0).min(g.loud.right()),
                my,
                pal.led,
                0.7,
                1.0,
            );
            x0 += 8.0;
        }
    }
    for (i, s) in lay.tracks.iter().enumerate() {
        let Some(inf) = st.info(i) else { continue };
        for (an, alpha) in [(&inf.mix, 0.3f32), (&inf.master, 0.95)] {
            if let Some(an) = an {
                let pts: Vec<(f32, f32)> = an
                    .short_term_curve
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| **l > -70.0)
                    .map(|(k, l)| (tx(&v, &g, s.start + k as f64 + 0.5), ly(*l)))
                    .filter(|(x, _)| *x > g.area.x - 50.0 && *x < g.area.right() + 50.0)
                    .collect();
                c.polyline(&pts, if alpha > 0.5 { ink } else { pal.accent }, alpha, 1.2);
            }
        }
        // True peaks near the ceiling.
        for (k, tp) in inf.tp.iter().enumerate() {
            let col = if *tp > ceiling + 0.05 {
                Some((pal.warn, 1.0))
            } else if *tp > ceiling + 0.005 {
                Some((crate::lab::views::AMBER, 0.9))
            } else {
                None
            };
            if let Some((col, a2)) = col {
                let x = tx(&v, &g, s.start + k as f64 * crate::lab::app::TP_STEP);
                let w = (crate::lab::app::TP_STEP * v.zoom).max(1.0) as f32;
                c.rect(R::new(x, g.tp.y + 2.0, w, g.tp.h - 4.0), col, a2);
            }
        }
        // 0.60: problem spots (the mix without its spot fixes), above
        // the findings; a fixed one dim.
        let t = &st.project.tracks[i];
        if let Some(spots) = st
            .store
            .get(&crate::lab::app::raw_key(&st.project, t))
            .and_then(|x| x.spots.as_ref())
        {
            for (k, sp) in spots.iter().enumerate() {
                let x = tx(&v, &g, s.start + sp.start);
                let w = (((sp.end - sp.start) * v.zoom) as f32).max(3.0);
                let fixed = t.spot_fixes.iter().any(|f| f.covers(sp));
                c.rect(
                    R::new(x, g.scan.y + 1.0, w, 4.0),
                    crate::lab::views::AMBER,
                    if fixed { 0.35 } else { 0.95 },
                );
                hit(
                    ID_TIMELINE,
                    R::new(x - 2.0, g.scan.y, w + 4.0, 6.0),
                    Act::Row(SPOT, i * 10_000 + k),
                    "A problem spot: click to loop it (B: before and after); FIX on Ready, PROBLEM SPOTS",
                );
            }
        }
        // Error scan findings.
        for (k, f) in inf.findings.iter().enumerate() {
            let x = tx(&v, &g, s.start + f.start);
            let w = (((f.end - f.start) * v.zoom) as f32).max(2.0);
            c.rect(R::new(x, g.scan.y + 2.0, w, g.scan.h - 4.0), pal.warn, 0.9);
            hit(
                ID_TIMELINE,
                R::new(x - 2.0, g.scan.y, w + 4.0, g.scan.h),
                Act::Row(FINDING, i * 10_000 + k),
                "An error scan finding: click to go there",
            );
        }
    }
    caption(
        c,
        g.loud.x + 4.0,
        g.loud.y + 2.0,
        pal,
        "SHORT-TERM LOUDNESS (MASTER; MIX DIM; TARGET LINE)",
    );
    mono(c, g.tp.x + 4.0, g.tp.y, Align::Left, pal, 0.4, "TP");
    mono(c, g.scan.x + 4.0, g.scan.y, Align::Left, pal, 0.4, "SCAN");
    // A reorder ghost.
    if let Some(Drag::Reorder { x, .. }) = v.drag {
        c.rect(
            R::new(x - 30.0, lane.y + lane.h * 0.3, 60.0, lane.h * 0.4),
            ink,
            0.25,
        );
        c.line(x, lane.y, x, lane.bottom(), pal.led, 1.0, 2.0);
    }
    c.clip = saved;
    // The scroll bar.
    let total = lay.total.max(1.0);
    let vis = g.area.w as f64 / v.zoom;
    c.rrect_stroke(g.bar, 2.0, ink, 0.3, 1.0);
    let bx = g.bar.x + (v.scroll / total) as f32 * g.bar.w;
    let bw = ((vis / total) as f32 * g.bar.w).clamp(12.0, g.bar.w);
    c.rrect(R::new(bx, g.bar.y + 1.0, bw, g.bar.h - 2.0), 2.0, ink, 0.35);
    hit(ID_TIMELINE, g.bar, Act::Area(3), "Drag to scroll");
    hit(
        ID_TIMELINE,
        g.clips,
        Act::Area(4),
        "Drag: move; edges: trim; corners: fades; line: gain; up or down out of the lane: reorder",
    );
    let empty = n == 0;
    let info = format!(
        "{} TRACKS, {}  PLAYHEAD {}",
        n,
        mmss(lay.total),
        msf(playhead)
    );
    drop(v);
    caption(c, g.area.x, rect.bottom() - 2.0 - 0.0, pal, "");
    let _ = info;
    if empty {
        txt(
            c,
            g.clips.x + 12.0,
            g.clips.y + 12.0,
            pal,
            0.7,
            "Add mixes on the ALBUM page; the album appears here as clips.",
        );
    }
    sidebar(c, g.side, shared, pal, a, &st, &lay);
}

fn gain_y(lane: R, gain: f32) -> f32 {
    // -24 dB at the bottom, +12 at the top: 0 dB a third down.
    let f = ((gain + 24.0) / 36.0).clamp(0.0, 1.0);
    lane.bottom() - 4.0 - f * (lane.h - 8.0)
}

fn fade_shape(c: &mut Canvas, lane: R, x: f32, w: f32, curve: Curve, out: bool, ink: Rgb) {
    if w < 2.0 {
        return;
    }
    let n = (w as usize).clamp(4, 64);
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|k| {
            let t = k as f32 / n as f32;
            let g = if out {
                curve.gain(1.0 - t)
            } else {
                curve.gain(t)
            };
            (x + t * w, lane.bottom() - g * lane.h)
        })
        .collect();
    c.polyline(&pts, ink, 0.8, 1.2);
}

fn toolbar(c: &mut Canvas, rect: R, pal: &Palette, v: &View, h: &timeline::History) {
    let y = rect.y + 6.0;
    let mut x = rect.x + 8.0;
    let mut b = |c: &mut Canvas, label: &str, w: f32, lit: bool, cmd: u32, help: &'static str| {
        btn(
            c,
            ID_TIMELINE,
            R::new(x, y, w, 22.0),
            pal,
            label,
            lit,
            Act::Cmd(cmd),
            help,
        );
        x += w + 4.0;
    };
    b(c, "-", 26.0, false, ZOOM_OUT, "Zoom out (-)");
    b(c, "+", 26.0, false, ZOOM_IN, "Zoom in (+)");
    b(c, "ALL", 40.0, !v.zoomed, FIT, "The whole album (0)");
    b(
        c,
        "SNAP",
        48.0,
        v.snap,
        SNAP,
        "Snap to CD frames and edges (G)",
    );
    let grid = if GRIDS[v.grid] > 0.0 {
        format!("GRID {}", GRIDS[v.grid])
    } else {
        "GRID".into()
    };
    b(c, &grid, 66.0, v.grid > 0, GRID, "A time grid to snap to");
    b(
        c,
        "FOLLOW",
        58.0,
        v.follow,
        FOLLOW,
        "Scroll with the playhead",
    );
    b(c, "SPLIT", 48.0, false, SPLIT, "Split at the playhead (S)");
    b(
        c,
        "INDEX",
        48.0,
        false,
        INDEX,
        "CD index mark at the playhead (M)",
    );
    b(
        c,
        "START",
        48.0,
        false,
        START,
        "Track start (index 1) at the playhead (T)",
    );
    b(
        c,
        "SONG START",
        78.0,
        false,
        SONG_START,
        "A new song starts at the playhead inside this mix: a track marker (Shift+M)",
    );
    b(
        c,
        "HEAR JOIN",
        70.0,
        false,
        HEAR_JOIN,
        "Play the last 5 s of the selected song and the first 5 s of the next (J)",
    );
    b(c, "UNDO", 46.0, false, UNDO, "Undo (Ctrl+Z)");
    b(c, "REDO", 46.0, false, REDO, "Redo (Ctrl+Y)");
    b(
        c,
        "PLAY RANGE",
        80.0,
        false,
        PLAY_RANGE,
        "Play the selected range (L)",
    );
    b(
        c,
        "SCAN ALL",
        66.0,
        false,
        SCAN_ALL,
        "Error scan of every track",
    );
    let _ = h;
}

#[allow(clippy::too_many_arguments)]
fn sidebar(
    c: &mut Canvas,
    r: R,
    _shared: &Shared,
    pal: &Palette,
    a: &App,
    st: &crate::lab::app::State,
    lay: &Layout,
) {
    let id = ID_TIMELINE;
    let x = r.x + 8.0;
    let w = r.w - 16.0;
    let half = (w - 8.0) / 2.0;
    let sel = st
        .clip
        .or_else(|| (!st.project.tracks.is_empty()).then_some((st.selected, 0)));
    let mut y = r.y;
    let marker = st.marker.filter(|(t, k)| {
        st.project
            .tracks
            .get(*t)
            .is_some_and(|x| *k < x.markers.len())
    });
    if let Some((ti, k)) = marker {
        song_panel(c, R::new(r.x, y, r.w, PANEL_H), pal, st, lay, ti, k);
    } else {
        panel(c, R::new(r.x, y, r.w, PANEL_H), pal, "CLIP");
    }
    if marker.is_some() {
        // The song panel took the place of the clip's.
    } else if let Some((ti, ci)) = sel {
        let t = &st.project.tracks[ti];
        let clips = t.all_clips();
        let cl = &clips[ci.min(clips.len() - 1)];
        let file = std::path::Path::new(&cl.file)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let head = fit(
            c,
            &format!(
                "Track {} {}  clip {} of {}",
                ti + 1,
                t.name(),
                ci + 1,
                clips.len()
            ),
            9.5,
            w,
        );
        txt(c, x, y + 18.0, pal, 1.0, &head);
        let src = fit(
            c,
            &format!(
                "{}  {} to {}",
                file,
                mmss(cl.start),
                if cl.end > 0.0 {
                    mmss(cl.end)
                } else {
                    "end".into()
                }
            ),
            9.0,
            w,
        );
        c.text(
            Face::Sans,
            9.0,
            x,
            y + 32.0,
            Align::Left,
            ink(pal),
            0.65,
            &src,
        );
        y += 48.0;
        let fnum = |v: f64, u: &str| format!("{v:.2} {u}");
        fields::field(
            c,
            id,
            R::new(x, y, half, 30.0),
            pal,
            "CLIP GAIN",
            FieldId::ClipGain,
            &fnum(cl.gain as f64, "dB"),
            "Gain into the chain (dB; wheel)",
        );
        if ci > 0 {
            fields::field(
                c,
                id,
                R::new(x + half + 8.0, y, half, 30.0),
                pal,
                "JOIN FADE",
                FieldId::ClipJoin,
                &fnum(cl.fade, "s"),
                "Fade at the join with the clip before (s)",
            );
        } else {
            let (f, label) = if ti > 0 && t.crossfade > 0.0 {
                (FieldId::Num(Num::Crossfade), "CROSSFADE")
            } else {
                (FieldId::Num(Num::Gap), "GAP BEFORE")
            };
            let v = if label == "CROSSFADE" {
                t.crossfade
            } else {
                t.gap
            };
            fields::field(
                c,
                id,
                R::new(x + half + 8.0, y, half, 30.0),
                pal,
                label,
                f,
                &fnum(v, "s"),
                "Silence before the track, or its crossfade",
            );
        }
        y += 40.0;
        fields::field(
            c,
            id,
            R::new(x, y, half, 30.0),
            pal,
            "FADE IN",
            FieldId::Num(Num::FadeIn),
            &fnum(t.fade_in, "s"),
            "The track's fade in (after the master)",
        );
        fields::field(
            c,
            id,
            R::new(x + half + 8.0, y, half, 30.0),
            pal,
            "FADE OUT",
            FieldId::Num(Num::FadeOut),
            &fnum(t.fade_out, "s"),
            "The track's fade out (after the master)",
        );
        y += 32.0;
        curve_row(c, x, y, half, pal, t.curve_in, CURVE_IN);
        curve_row(c, x + half + 8.0, y, half, pal, t.curve_out, CURVE_OUT);
        y += 22.0;
        if ci > 0 {
            caption(c, x, y + 4.0, pal, "JOIN");
            curve_row(c, x + 40.0, y, w - 40.0, pal, cl.curve, CURVE_JOIN);
            y += 22.0;
        }
        fields::field(
            c,
            id,
            R::new(x, y, half, 30.0),
            pal,
            "CD START (S)",
            FieldId::Num(Num::Marker),
            &format!("{:+.3}", t.marker),
            "Index 1 against the audio: <0 earlier, >0 later (hidden track on 1)",
        );
        let span = lay.tracks.get(ti).copied().unwrap_or_default();
        mono(
            c,
            x + half + 8.0,
            y + 16.0,
            Align::Left,
            pal,
            0.8,
            &format!("at {}", msf(span.index1)),
        );
        y += 40.0;
        // Repair.
        caption(c, x, y, pal, "REPAIR (NIRUSAMPLE, NON-DESTRUCTIVE)");
        y += 12.0;
        let q = (w - 16.0) / 3.0;
        // Four in the first row (0.15 added Restore).
        let q4 = (w - 24.0) / 4.0;
        fields::field(
            c,
            id,
            R::new(x, y, q4, 30.0),
            pal,
            "DENOISE DB",
            FieldId::Denoise,
            &format!("{:.0}", cl.repair.denoise),
            "Noise reduction (dB, 0: off)",
        );
        fields::field(
            c,
            id,
            R::new(x + q4 + 8.0, y, q4, 30.0),
            pal,
            "SENSITIVITY",
            FieldId::DenoiseSens,
            &format!("{:.0}", cl.repair.denoise_sens),
            "0 to 100",
        );
        fields::field(
            c,
            id,
            R::new(x + 2.0 * (q4 + 8.0), y, q4, 30.0),
            pal,
            "DECLICK",
            FieldId::Declick,
            &format!("{:.0}", cl.repair.declick),
            "De-click sensitivity (0: off, 1 to 100)",
        );
        fields::field(
            c,
            id,
            R::new(x + 3.0 * (q4 + 8.0), y, q4, 30.0),
            pal,
            "RESTORE",
            FieldId::Restore,
            &format!("{:.0}", cl.repair.restore),
            "Restore an over-limited mix: flat tops redrawn, attacks lifted (0: off, 1 to 100)",
        );
        y += 36.0;
        fields::field(
            c,
            id,
            R::new(x, y, q, 30.0),
            pal,
            "NOISE FROM",
            FieldId::NoiseFrom,
            &format!("{:.2}", cl.repair.noise_from),
            "Learn the noise here (s in the file; 0 and 0: the quietest part)",
        );
        fields::field(
            c,
            id,
            R::new(x + q + 8.0, y, q, 30.0),
            pal,
            "NOISE TO",
            FieldId::NoiseTo,
            &format!("{:.2}", cl.repair.noise_to),
            "... to here (s)",
        );
        fields::field(
            c,
            id,
            R::new(x + 2.0 * (q + 8.0), y, q, 30.0),
            pal,
            "HARMONICS",
            FieldId::HumHarmonics,
            &format!("{}", cl.repair.hum_harmonics.max(1)),
            "Hum harmonics to remove",
        );
        y += 34.0;
        caption(c, x, y + 4.0, pal, "HUM");
        let hum = cl.repair.dehum;
        let mut bx = x + 34.0;
        for (k, (label, val)) in [
            ("OFF", 0.0f32),
            ("50 HZ", 50.0),
            ("60 HZ", 60.0),
            ("AUTO", -1.0),
        ]
        .iter()
        .enumerate()
        {
            btn(
                c,
                id,
                R::new(bx, y, 52.0, 18.0),
                pal,
                label,
                hum == *val,
                Act::Pick(HUM, k),
                "Hum filter",
            );
            bx += 56.0;
        }
        y += 24.0;
        let bw = (w - 8.0) / 3.0;
        btn(
            c,
            id,
            R::new(x, y, bw, 20.0),
            pal,
            "REPLACE MIX",
            false,
            Act::Cmd(REPLACE),
            "A new render of this mix: every setting and edit kept",
        );
        btn(
            c,
            id,
            R::new(x + bw + 4.0, y, bw, 20.0),
            pal,
            "SCAN",
            false,
            Act::Cmd(SCAN_ONE),
            "Error scan of this track",
        );
        btn(
            c,
            id,
            R::new(x + 2.0 * (bw + 4.0), y, bw, 20.0),
            pal,
            "JOIN BACK",
            false,
            Act::Cmd(REMOVE_CLIP),
            "Take this clip out (Delete)",
        );
        // 0.60: songs, the join, NIRUDAW.
        y += 24.0;
        let offer = st.offers.iter().any(|o| o.0 == ti);
        btn(
            c,
            id,
            R::new(x, y, bw, 20.0),
            pal,
            "SONG START",
            false,
            Act::Cmd(SONG_START),
            "A new song starts at the playhead inside this mix: a track marker (Shift+M)",
        );
        btn(
            c,
            id,
            R::new(x + bw + 4.0, y, bw, 20.0),
            pal,
            "HEAR JOIN",
            false,
            Act::Cmd(HEAR_JOIN),
            "Play the last 5 s of this song and the first 5 s of the next (J)",
        );
        if offer {
            btn(
                c,
                id,
                R::new(x + 2.0 * (bw + 4.0), y, bw, 20.0),
                pal,
                "USE NEW MIX",
                true,
                Act::Cmd(USE_OFFER),
                "A new mix of this track came (NIRUDAW or the watch folder): use it, every setting kept",
            );
        } else {
            btn(
                c,
                id,
                R::new(x + 2.0 * (bw + 4.0), y, bw, 20.0),
                pal,
                "IN NIRUDAW",
                !t.nirudaw.is_empty(),
                Act::Cmd(OPEN_DAW),
                "Open this mix in NIRUDAW (to add to it); export the mix there and it is offered here",
            );
        }
    } else {
        txt(c, x, y + 20.0, pal, 0.6, "Click a clip to edit it here.");
    }
    // History.
    let hy = r.y + PANEL_H + 6.0;
    let list = st.history.list();
    let rows = ((r.bottom() - hy - 120.0) / 14.0).max(3.0) as usize;
    panel(
        c,
        R::new(r.x, hy, r.w, 22.0 + rows as f32 * 14.0),
        pal,
        &format!("HISTORY ({} STEPS)", list.len()),
    );
    let done = list.iter().filter(|x| x.1).count();
    let start = done
        .saturating_sub(rows.saturating_sub(2))
        .min(list.len().saturating_sub(rows));
    let start = start.max(view().hist_scroll.min(start));
    for (k, (label, d)) in list.iter().enumerate().skip(start).take(rows) {
        let yy = hy + 18.0 + (k - start) as f32 * 14.0;
        let rr = R::new(x - 4.0, yy - 1.0, w + 8.0, 14.0);
        if k + 1 == done {
            c.rrect(rr, 2.0, ink(pal), 0.12);
        }
        c.text(
            Face::Sans,
            8.5,
            x,
            yy,
            Align::Left,
            ink(pal),
            if *d { 0.95 } else { 0.4 },
            &format!("{}  {label}", k + 1),
        );
        hit(
            id,
            rr,
            Act::Row(HISTORY, k + 1),
            "Go back to after this step",
        );
    }
    // Findings.
    let fy = hy + 26.0 + rows as f32 * 14.0;
    let mut all: Vec<(usize, usize, String)> = Vec::new();
    let mut scanned = 0;
    for i in 0..st.project.tracks.len() {
        if let Some(inf) = st.info(i) {
            if inf.scanned {
                scanned += 1;
            }
            for (k, f) in inf.findings.iter().enumerate() {
                all.push((i, k, format!("{} {}  {}", i + 1, mmss(f.start), f.detail)));
            }
        }
    }
    let frows = ((r.bottom() - fy - 22.0) / 13.0).max(1.0) as usize;
    panel(
        c,
        R::new(r.x, fy, r.w, r.bottom() - fy),
        pal,
        &format!(
            "ERROR SCAN ({} OF {} TRACKS, {} FOUND)",
            scanned,
            st.project.tracks.len(),
            all.len()
        ),
    );
    for (k, (i, j, text)) in all.iter().enumerate().take(frows) {
        let yy = fy + 18.0 + k as f32 * 13.0;
        let t = fit(c, text, 8.5, w);
        c.text(Face::Sans, 8.5, x, yy, Align::Left, pal.warn, 0.95, &t);
        hit(
            id,
            R::new(x - 4.0, yy - 1.0, w + 8.0, 13.0),
            Act::Row(FINDING, i * 10_000 + j),
            "Go to this finding",
        );
    }
    let _ = a;
}

/// The height of the CLIP panel (and the song panel in its place).
const PANEL_H: f32 = 366.0;

/// The selected track marker (0.60): the song it starts, its title,
/// artist, ISRC and time, the snap helpers, the join and delete.
#[allow(clippy::too_many_arguments)]
fn song_panel(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    st: &crate::lab::app::State,
    lay: &Layout,
    ti: usize,
    k: usize,
) {
    let id = ID_TIMELINE;
    let x = r.x + 8.0;
    let w = r.w - 16.0;
    let half = (w - 8.0) / 2.0;
    let t = &st.project.tracks[ti];
    let m = &t.markers[k];
    let n = st.project.song_number(ti, k + 1);
    panel(c, r, pal, &format!("SONG {n} (TRACK MARKER)"));
    let mut y = r.y + 18.0;
    let head = fit(
        c,
        &format!("Starts inside track {} {}", ti + 1, t.name()),
        9.5,
        w,
    );
    txt(c, x, y, pal, 1.0, &head);
    y += 14.0;
    let start = lay.tracks.get(ti).map(|s| s.start).unwrap_or(0.0);
    let at = format!(
        "{}:{:06.3} into the mix, {} on the timeline",
        (m.at / 60.0) as u32,
        m.at % 60.0,
        msf(start + m.at)
    );
    c.text(Face::Sans, 9.0, x, y, Align::Left, ink(pal), 0.65, &at);
    y += 18.0;
    fields::field(
        c,
        id,
        R::new(x, y, w, 30.0),
        pal,
        "TITLE",
        FieldId::MarkerTitle,
        &m.title,
        "The song's title (tags, CD-Text, file names)",
    );
    y += 38.0;
    fields::field(
        c,
        id,
        R::new(x, y, half, 30.0),
        pal,
        "ARTIST",
        FieldId::MarkerArtist,
        &m.artist,
        "Empty: the track's (or the album's) artist",
    );
    fields::field(
        c,
        id,
        R::new(x + half + 8.0, y, half, 30.0),
        pal,
        "ISRC",
        FieldId::MarkerIsrc,
        &m.isrc,
        "The song's ISRC (CC-XXX-YY-NNNNN)",
    );
    y += 38.0;
    fields::field(
        c,
        id,
        R::new(x, y, half, 30.0),
        pal,
        "STARTS AT",
        FieldId::MarkerAt,
        &format!("{}:{:06.3}", (m.at / 60.0) as u32, m.at % 60.0),
        "Where the song starts in the mix (m:ss.mmm); or drag its triangle",
    );
    y += 40.0;
    caption(c, x, y, pal, "PUT IT EXACTLY");
    y += 12.0;
    btn(
        c,
        id,
        R::new(x, y, half, 20.0),
        pal,
        "BEFORE THE ATTACK",
        false,
        Act::Cmd(SNAP_ATTACK),
        "10 ms before the first clear hit within a second (a count-in, a drum hit)",
    );
    btn(
        c,
        id,
        R::new(x + half + 8.0, y, half, 20.0),
        pal,
        "QUIETEST POINT",
        false,
        Act::Cmd(SNAP_QUIET),
        "The quietest moment within a quarter second",
    );
    y += 24.0;
    btn(
        c,
        id,
        R::new(x, y, half, 20.0),
        pal,
        "HEAR JOIN",
        false,
        Act::Cmd(HEAR_JOIN),
        "Play the last 5 s before the marker and the first 5 s after it (J)",
    );
    btn(
        c,
        id,
        R::new(x + half + 8.0, y, half, 20.0),
        pal,
        "DELETE",
        false,
        Act::Cmd(DELETE_MARKER),
        "Remove this song start: the songs around it join (Delete)",
    );
    y += 30.0;
    for line in [
        "The mix is mastered as one piece; the songs are cut",
        "from it when the files are written: sample exact and",
        "gapless for digital, CD tracks on the nearest frame,",
        "vinyl and tape sides kept whole.",
    ] {
        c.text(Face::Sans, 8.5, x, y, Align::Left, ink(pal), 0.6, line);
        y += 12.0;
    }
}

fn curve_row(c: &mut Canvas, x: f32, y: f32, w: f32, pal: &Palette, cur: Curve, kind: u32) {
    let bw = (w - 9.0) / 4.0;
    for (k, cv) in Curve::ALL.iter().enumerate() {
        let label = match cv {
            Curve::Linear => "LIN",
            Curve::Smooth => "SMOOTH",
            Curve::S => "S",
            Curve::Log => "LOG",
        };
        btn(
            c,
            ID_TIMELINE,
            R::new(x + k as f32 * (bw + 3.0), y, bw, 18.0),
            pal,
            label,
            cur == *cv,
            Act::Pick(kind, k),
            "Fade shape",
        );
    }
}

/// What is under (x, y) in the clip lane: (track, clip, part).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Body,
    StartEdge,
    EndEdge,
    FadeIn,
    FadeOut,
    Join,
    Gain,
}

fn clip_part(
    v: &View,
    g: &Geo,
    lay: &Layout,
    p: &nirumasterlab_core::project::Project,
    x: f32,
    y: f32,
) -> Option<(usize, usize, Part)> {
    let lane = g.clips.shrink(3.0);
    if !lane.contains(x, y) {
        return None;
    }
    let k = lay.clips.iter().rposition(|c| {
        let x0 = tx(v, g, c.start);
        let x1 = tx(v, g, c.end());
        x >= x0 - 4.0 && x <= x1 + 4.0
    })?;
    let pl = lay.clips[k];
    let t = &p.tracks[pl.track];
    let clips = t.all_clips();
    let x0 = tx(v, g, pl.start);
    let x1 = tx(v, g, pl.end());
    let top = y < lane.y + 10.0;
    if pl.clip == 0 && top {
        let fx = x0 + (t.fade_in * v.zoom) as f32;
        if (x - fx).abs() < 7.0 {
            return Some((pl.track, 0, Part::FadeIn));
        }
    }
    if pl.clip + 1 == clips.len() && top {
        let fx = x1 - (t.fade_out * v.zoom) as f32;
        if (x - fx).abs() < 7.0 {
            return Some((pl.track, pl.clip, Part::FadeOut));
        }
    }
    if pl.clip > 0 && (y - (lane.y + 12.0)).abs() < 6.0 {
        let cl = &clips[pl.clip];
        let w = if cl.pre < 0.0 { -cl.pre } else { cl.fade };
        if (x - (x0 + (w * v.zoom) as f32)).abs() < 6.0 {
            return Some((pl.track, pl.clip, Part::Join));
        }
    }
    if (x - x0).abs() < 5.0 {
        return Some((pl.track, pl.clip, Part::StartEdge));
    }
    if (x - x1).abs() < 5.0 {
        return Some((pl.track, pl.clip, Part::EndEdge));
    }
    if (y - gain_y(lane, clips[pl.clip].gain)).abs() < 4.0 {
        return Some((pl.track, pl.clip, Part::Gain));
    }
    Some((pl.track, pl.clip, Part::Body))
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let g = geo(rect);
    let found = find(ID_TIMELINE, x, y);
    match ev {
        MouseEvent::Down {
            button: 1,
            shift,
            double,
        } => {
            let (lay, proj, edges) = {
                let st = a.state();
                let l = st.layout();
                let e = l.edges();
                (l, st.project.clone(), e)
            };
            let _ = edges;
            // Buttons and lists of the toolbar and the sidebar.
            if let Some((_, act, _)) = found {
                match act {
                    Act::Cmd(cmd) => {
                        command(a, cmd, shared, &g);
                        a.changed();
                        return true;
                    }
                    Act::Pick(kind, k) => {
                        pick(a, kind, k);
                        a.changed();
                        return true;
                    }
                    Act::Row(HISTORY, n) => {
                        a.history_jump(n);
                        return true;
                    }
                    Act::Row(SPOT, code) => {
                        let (i, k) = (code / 10_000, code % 10_000);
                        let span = {
                            let st = a.state();
                            st.project.tracks.get(i).and_then(|t| {
                                st.store
                                    .get(&crate::lab::app::raw_key(&st.project, t))
                                    .and_then(|x| x.spots.as_ref())
                                    .and_then(|v| v.get(k))
                                    .map(|sp| (sp.start, sp.end))
                            })
                        };
                        if let Some((s0, s1)) = span {
                            a.play_place(i, s0, s1);
                        }
                        a.changed();
                        return true;
                    }
                    Act::Row(FINDING, code) => {
                        let (i, k) = (code / 10_000, code % 10_000);
                        let t = {
                            let st = a.state();
                            let s = lay.tracks.get(i).copied().unwrap_or_default();
                            st.info(i)
                                .and_then(|inf| inf.findings.get(k))
                                .map(|f| s.start + f.start)
                        };
                        if let Some(t) = t {
                            a.seek_time((t - 1.0).max(0.0));
                            let mut v = view();
                            v.scroll = (t - 3.0).max(0.0);
                            if v.zoom < 20.0 {
                                v.zoom = 40.0;
                                v.zoomed = true;
                            }
                            a.state().selected = i;
                        }
                        a.changed();
                        return true;
                    }
                    _ => {}
                }
            }
            let mut v = view();
            let t = xt(&v, &g, x);
            if g.ruler.contains(x, y) {
                a.seek_time(t.max(0.0));
                if double {
                    a.ctl.playing.store(true, Ordering::Relaxed);
                }
                a.state().range = None;
                v.drag = Some(Drag::Range { x0: t.max(0.0) });
                return true;
            }
            if g.bar.contains(x, y) {
                v.drag = Some(Drag::Scroll {
                    x0: x,
                    s0: v.scroll,
                });
                return true;
            }
            if g.marks.contains(x, y) {
                // The nearest flag or index mark.
                let mut best: Option<(f32, Drag)> = None;
                // Song starts first: they sit low in the lane.
                for (i, s) in lay.tracks.iter().enumerate() {
                    for (k, m) in proj.tracks[i].markers.iter().enumerate() {
                        let d = (tx(&v, &g, s.start + m.at) + 3.0 - x).abs();
                        if d < 8.0 && y > g.marks.y + 10.0 && best.is_none_or(|b| d < b.0) {
                            best = Some((d, Drag::Song { t: i, k }));
                        }
                    }
                }
                let song_hit = best.is_some();
                for (i, s) in lay.tracks.iter().enumerate() {
                    if song_hit {
                        break;
                    }
                    let d = (tx(&v, &g, s.index1) + 7.0 - x).abs();
                    if d < 12.0 && best.is_none_or(|b| d < b.0) {
                        best = Some((d, Drag::Marker { t: i }));
                    }
                    for (k, ix) in proj.tracks[i].indexes.iter().enumerate() {
                        let d = (tx(&v, &g, s.index1 + ix) - x).abs();
                        if d < 6.0 && best.is_none_or(|b| d < b.0) {
                            best = Some((d, Drag::Index { t: i, k }));
                        }
                    }
                }
                if let Some((_, d)) = best {
                    if let Drag::Song { t, k } = d {
                        let mut st = a.state();
                        st.marker = Some((t, k));
                        st.selected = t;
                        st.clip = None;
                    }
                    a.begin_gesture(match d {
                        Drag::Marker { .. } => "Move CD start",
                        Drag::Song { .. } => "Move track marker",
                        _ => "Move index",
                    });
                    v.drag = Some(d);
                }
                a.changed();
                return true;
            }
            // A song's label on the waveform: select and drag its marker.
            let lane = g.clips.shrink(3.0);
            if y >= lane.y + 13.0 && y <= lane.y + 31.0 {
                for (i, s) in lay.tracks.iter().enumerate() {
                    for (k, m) in proj.tracks[i].markers.iter().enumerate() {
                        let xm = tx(&v, &g, s.start + m.at);
                        if x >= xm - 4.0 && x <= xm + 120.0 {
                            {
                                let mut st = a.state();
                                st.marker = Some((i, k));
                                st.selected = i;
                                st.clip = None;
                            }
                            a.begin_gesture("Move track marker");
                            v.drag = Some(Drag::Song { t: i, k });
                            a.changed();
                            return true;
                        }
                    }
                }
            }
            if let Some((ti, ci, part)) = clip_part(&v, &g, &lay, &proj, x, y) {
                {
                    let mut st = a.state();
                    st.clip = Some((ti, ci));
                    st.selected = ti;
                    st.marker = None;
                }
                if double {
                    a.seek_time(t.max(0.0));
                    a.ctl.playing.store(true, Ordering::Relaxed);
                    return true;
                }
                let clips = proj.tracks[ti].all_clips();
                v.drag = Some(match part {
                    Part::Body => {
                        a.begin_gesture("Move clip");
                        Drag::Move {
                            t: ti,
                            c: ci,
                            x0: x,
                            off0: timeline::offset(&proj, ti, ci),
                        }
                    }
                    Part::StartEdge | Part::EndEdge => {
                        a.begin_gesture("Trim");
                        Drag::Trim {
                            t: ti,
                            c: ci,
                            edge: if part == Part::StartEdge {
                                Edge::Start
                            } else {
                                Edge::End
                            },
                            x0: x,
                            applied: 0.0,
                        }
                    }
                    Part::FadeIn => {
                        a.begin_gesture("Fade in");
                        Drag::FadeIn { t: ti }
                    }
                    Part::FadeOut => {
                        a.begin_gesture("Fade out");
                        Drag::FadeOut { t: ti }
                    }
                    Part::Join => {
                        a.begin_gesture("Join fade");
                        Drag::Join { t: ti, c: ci }
                    }
                    Part::Gain => {
                        a.begin_gesture("Clip gain");
                        Drag::Gain {
                            t: ti,
                            c: ci,
                            y0: y,
                            g0: clips[ci].gain,
                        }
                    }
                });
                let _ = shift;
                a.changed();
                return true;
            }
            if g.clips.contains(x, y) {
                a.state().clip = None;
                a.state().marker = None;
                a.seek_time(t.max(0.0));
                return true;
            }
            false
        }
        MouseEvent::Drag => {
            let mut v = view();
            let Some(d) = v.drag else { return false };
            let t = xt(&v, &g, x);
            let (snapped, tol) = {
                let st = a.state();
                let edges = st.layout().edges();
                let tol = 6.0 / v.zoom;
                (timeline::snap(t, &snap_of(&v), &edges, tol), tol)
            };
            let _ = tol;
            match d {
                Drag::Range { x0 } => {
                    let (a0, b0) = if t < x0 { (t, x0) } else { (x0, t) };
                    a.state().range = Some((a0.max(0.0), b0.max(0.0)));
                }
                Drag::Scroll { x0, s0 } => {
                    let total = a.state().layout().total.max(1.0);
                    v.scroll = (s0 + (x - x0) as f64 / g.bar.w as f64 * total).max(0.0);
                }
                Drag::Move {
                    t: ti,
                    c: ci,
                    x0,
                    off0,
                } => {
                    let lane = g.clips.shrink(3.0);
                    if y < lane.y - 24.0 || y > lane.bottom() + 24.0 {
                        // Out of the lane: reorder by dropping.
                        a.edit_more(|p, lens| timeline::set_offset(p, lens, ti, ci, off0));
                        v.drag = Some(Drag::Reorder { t: ti, c: ci, x });
                    } else {
                        let mut delta = (x - x0) as f64 / v.zoom;
                        if v.snap {
                            // Snap the clip's start to CD frames.
                            delta = (delta * 75.0).round() / 75.0;
                        }
                        a.edit_more(|p, lens| timeline::set_offset(p, lens, ti, ci, off0 + delta));
                    }
                }
                Drag::Reorder { t: ti, c: ci, .. } => {
                    v.drag = Some(Drag::Reorder { t: ti, c: ci, x });
                }
                Drag::Trim {
                    t: ti,
                    c: ci,
                    edge,
                    x0,
                    applied,
                } => {
                    let mut want = (x - x0) as f64 / v.zoom;
                    if v.snap {
                        want = (want * 75.0).round() / 75.0;
                    }
                    let step = want - applied;
                    if step != 0.0 {
                        a.edit_more(|p, lens| timeline::trim(p, lens, ti, ci, edge, step));
                        v.drag = Some(Drag::Trim {
                            t: ti,
                            c: ci,
                            edge,
                            x0,
                            applied: want,
                        });
                    }
                }
                Drag::FadeIn { t: ti } | Drag::FadeOut { t: ti } => {
                    let out = matches!(d, Drag::FadeOut { .. });
                    let st = a.state();
                    let s = st.layout().tracks.get(ti).copied().unwrap_or_default();
                    let cur = st
                        .project
                        .tracks
                        .get(ti)
                        .map(|t| if out { t.curve_out } else { t.curve_in })
                        .unwrap_or_default();
                    drop(st);
                    let secs = if out {
                        s.end - snapped
                    } else {
                        snapped - s.start
                    };
                    a.edit_more(|p, lens| {
                        timeline::set_outer_fade(p, lens, ti, out, secs.max(0.0), cur)
                    });
                }
                Drag::Join { t: ti, c: ci } => {
                    let st = a.state();
                    let lay = st.layout();
                    let start = lay
                        .index_of(ti, ci)
                        .map(|k| lay.clips[k].start)
                        .unwrap_or(0.0);
                    let cl = st
                        .project
                        .tracks
                        .get(ti)
                        .and_then(|t| t.clips.get(ci - 1))
                        .cloned();
                    drop(st);
                    if let Some(cl) = cl {
                        let secs = (t - start).max(0.0);
                        if cl.pre < 0.0 {
                            // An overlap: the join's length is the overlap.
                            a.edit_more(|p, lens| {
                                let off = timeline::offset(p, ti, ci);
                                timeline::set_offset(
                                    p,
                                    lens,
                                    ti,
                                    ci,
                                    off.min(0.0) - (secs - (-cl.pre)),
                                );
                            });
                        } else {
                            a.edit_more(|p, _| timeline::set_join(p, ti, ci, secs, cl.curve));
                        }
                    }
                }
                Drag::Gain {
                    t: ti,
                    c: ci,
                    y0,
                    g0,
                } => {
                    let lane = g.clips.shrink(3.0);
                    let db_per_px = 36.0 / (lane.h - 8.0);
                    let mut gdb = g0 + (y0 - y) * db_per_px;
                    gdb = (gdb * 10.0).round() / 10.0;
                    a.edit_more(|p, _| timeline::set_gain(p, ti, ci, gdb));
                }
                Drag::Marker { t: ti } => {
                    a.edit_more(|p, lens| timeline::set_marker(p, lens, ti, snapped));
                }
                Drag::Song { t: ti, k } => {
                    // Sample exact (no snapping to CD frames: the digital
                    // files cut here; the CD rounds to its frames itself).
                    let at = if v.grid > 0 { snapped } else { t };
                    a.edit_more(|p, lens| timeline::move_track_marker(p, lens, ti, k, at));
                }
                Drag::Index { t: ti, k } => {
                    let st = a.state();
                    let s = st.layout().tracks.get(ti).copied().unwrap_or_default();
                    drop(st);
                    let v2 = (((snapped - s.index1) * 75.0).round() / 75.0).max(1.0 / 75.0);
                    a.edit_more(|p, _| {
                        if let Some(ix) = p.tracks.get_mut(ti).and_then(|t| t.indexes.get_mut(k)) {
                            *ix = v2;
                        }
                    });
                }
            }
            a.changed();
            true
        }
        MouseEvent::Up => {
            let mut v = view();
            let d = v.drag.take();
            if let Some(Drag::Reorder { t: ti, c: ci, x }) = d {
                let t = xt(&v, &g, x);
                let lay = a.state().layout();
                if ci == 0 {
                    // Before the first track whose middle is right of the drop.
                    let mut to = lay
                        .tracks
                        .iter()
                        .position(|s| (s.start + s.end) * 0.5 > t)
                        .unwrap_or(lay.tracks.len());
                    if to > ti {
                        to -= 1;
                    }
                    if to != ti {
                        a.edit("Reorder", |p, _| {
                            timeline::reorder_track(p, ti, to);
                        });
                        a.state().selected = to;
                        a.state().clip = Some((to, 0));
                    }
                } else {
                    // Inside a track: past a neighbour's middle swaps them.
                    let k = lay.index_of(ti, ci).unwrap_or(0);
                    let me = lay.clips[k];
                    if t > me.end() && ci + 1 < 1 + a.state().project.tracks[ti].clips.len() {
                        a.edit("Reorder clips", |p, _| {
                            timeline::swap_clips(p, ti, ci);
                        });
                    } else if t < me.start && ci > 0 {
                        a.edit("Reorder clips", |p, _| {
                            timeline::swap_clips(p, ti, ci - 1);
                        });
                    }
                }
            }
            if matches!(d, Some(Drag::Range { .. })) {
                let r = a.state().range;
                if r.is_some_and(|(x0, x1)| x1 - x0 < 0.05) {
                    a.state().range = None;
                }
            }
            a.changed();
            d.is_some()
        }
        MouseEvent::Wheel { dy, shift } => {
            // Numbers in the sidebar change with the wheel.
            if let Some((_, Act::Field(f), _)) = found {
                return crate::lab::views::wheel_field(a, f, dy, shift);
            }
            let mut v = view();
            if shift || g.ruler.contains(x, y) {
                let t = xt(&v, &g, x);
                let k = if dy > 0.0 { 1.25 } else { 0.8 };
                v.zoom = (v.zoom * k).clamp(0.02, 4000.0);
                v.scroll = (t - (x - g.area.x) as f64 / v.zoom).max(0.0);
                v.zoomed = true;
            } else {
                v.scroll = (v.scroll - dy as f64 * 60.0 / v.zoom).max(0.0);
            }
            a.changed();
            true
        }
        _ => false,
    }
}

fn pick(a: &App, kind: u32, k: usize) {
    let (sel, clip) = {
        let st = a.state();
        (st.selected, st.clip.unwrap_or((st.selected, 0)))
    };
    match kind {
        CURVE_IN | CURVE_OUT => {
            let cv = Curve::ALL[k.min(3)];
            a.edit("Fade shape", |p, _| {
                if let Some(t) = p.tracks.get_mut(sel) {
                    if kind == CURVE_IN {
                        t.curve_in = cv;
                    } else {
                        t.curve_out = cv;
                    }
                }
            });
        }
        CURVE_JOIN => {
            let cv = Curve::ALL[k.min(3)];
            let (ti, ci) = clip;
            a.edit("Join shape", |p, _| {
                if ci > 0 {
                    if let Some(c) = p.tracks.get_mut(ti).and_then(|t| t.clips.get_mut(ci - 1)) {
                        c.curve = cv;
                    }
                }
            });
        }
        HUM => {
            let v = [0.0f32, 50.0, 60.0, -1.0][k.min(3)];
            let (ti, ci) = clip;
            a.edit("Hum filter", |p, _| {
                if let Some(t) = p.tracks.get_mut(ti) {
                    let mut all = t.all_clips();
                    if let Some(c) = all.get_mut(ci) {
                        c.repair.dehum = v;
                        if c.repair.hum_harmonics == 0 {
                            c.repair.hum_harmonics = 4;
                        }
                    }
                    t.set_all_clips(all);
                }
            });
        }
        _ => {}
    }
}

fn command(a: &App, cmd: u32, _shared: &Shared, g: &Geo) {
    let ph = a.playhead();
    match cmd {
        ZOOM_IN | ZOOM_OUT => {
            let mut v = view();
            let k = if cmd == ZOOM_IN { 1.5 } else { 1.0 / 1.5 };
            let centre = xt(&v, g, g.area.cx());
            v.zoom = (v.zoom * k).clamp(0.02, 4000.0);
            v.scroll = (centre - g.area.w as f64 * 0.5 / v.zoom).max(0.0);
            v.zoomed = true;
        }
        FIT => {
            let mut v = view();
            v.zoomed = false;
        }
        SNAP => {
            let mut v = view();
            v.snap = !v.snap;
        }
        GRID => {
            let mut v = view();
            v.grid = (v.grid + 1) % GRIDS.len();
        }
        FOLLOW => {
            let mut v = view();
            v.follow = !v.follow;
        }
        SPLIT => {
            let mut made = None;
            a.edit("Split", |p, lens| made = timeline::split(p, lens, ph));
            match made {
                Some(c) => a.state().clip = Some(c),
                None => a.status("Put the playhead inside a clip to split it"),
            }
        }
        INDEX => {
            a.edit("Index mark", |p, lens| {
                timeline::add_index(p, lens, ph);
            });
        }
        START => {
            let ti = {
                let st = a.state();
                let lay = st.layout();
                lay.tracks.iter().rposition(|s| ph >= s.pregap)
            };
            if let Some(ti) = ti {
                a.edit("Move CD start", |p, lens| {
                    timeline::set_marker(p, lens, ti, ph)
                });
            }
        }
        UNDO => a.undo(),
        REDO => a.redo(),
        SCAN_ALL => {
            let n = a.state().project.tracks.len();
            for i in 0..n {
                a.job(crate::lab::app::Job::Scan(i));
            }
        }
        SCAN_ONE => {
            let i = a.state().selected;
            a.job(crate::lab::app::Job::Scan(i));
        }
        PLAY_RANGE => {
            let r = a.state().range;
            match r {
                Some((x0, x1)) => {
                    let rate = a.state().out_rate as f64;
                    a.seek_time(x0);
                    a.ctl.stop_at.store((x1 * rate) as u64, Ordering::Relaxed);
                    a.ctl.playing.store(true, Ordering::Relaxed);
                }
                None => a.status("Drag on the ruler to select a range"),
            }
        }
        CLEAR_RANGE => a.state().range = None,
        SONG_START => a.add_track_marker(),
        HEAR_JOIN => a.listen_join(),
        SNAP_ATTACK => a.snap_marker(true),
        SNAP_QUIET => a.snap_marker(false),
        DELETE_MARKER => {
            if !a.delete_track_marker() {
                a.status("Select a track marker first (click its triangle)");
            }
        }
        OPEN_DAW => {
            let t = a.state().selected;
            a.open_in_nirudaw(t);
        }
        USE_OFFER => {
            let t = a.state().selected;
            let path = a
                .state()
                .offers
                .iter()
                .find(|o| o.0 == t)
                .map(|o| o.1.clone());
            if let Some(p) = path {
                a.replace_mix(t, 0, &p);
            }
        }
        REMOVE_CLIP => {
            let c = a.state().clip;
            match c {
                Some((t, k)) if k > 0 => {
                    a.edit("Remove clip", |p, _| {
                        timeline::remove_clip(p, t, k);
                    });
                    a.state().clip = Some((t, k - 1));
                }
                _ => a.status("The first clip of a track stays (remove the track on ALBUM)"),
            }
        }
        REPLACE => {
            let (t, c) = a.state().clip.unwrap_or((a.state().selected, 0));
            let exts: Vec<&str> = nirumasterlab_core::decode::EXTS.to_vec();
            a.browse(
                crate::lab::app::Pending::ReplaceMix(t, c),
                "The new mix",
                &exts,
                false,
                "mixes",
            );
        }
        _ => {}
    }
}

/// Timeline keys (the Help page lists them).
pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let rect = crate::lab::page_rect();
    let g = geo(rect);
    let ch = ev.ch().map(|c| c.to_ascii_lowercase());
    match (ev.key, ch) {
        (Some(Key::Home), _) => a.seek_time(0.0),
        (Some(Key::End), _) => {
            let t = a.state().layout().total;
            a.seek_time(t);
        }
        (Some(Key::Left), _) | (Some(Key::Right), _) => {
            let d = if ev.shift { 1.0 } else { 1.0 / 75.0 }
                * if ev.key == Some(Key::Left) { -1.0 } else { 1.0 };
            let c = a.state().clip;
            match c {
                Some((t, k)) => a.edit("Nudge", |p, lens| timeline::move_clip(p, lens, t, k, d)),
                None => {
                    let ph = a.playhead();
                    a.seek_time((ph + d * 10.0).max(0.0));
                }
            }
        }
        (Some(Key::Up), _) | (Some(Key::Down), _) => {
            let st = a.state();
            let lay = st.layout();
            let cur = st.clip.and_then(|(t, c)| lay.index_of(t, c));
            drop(st);
            let n = lay.clips.len();
            if n > 0 {
                let k = match (cur, ev.key == Some(Key::Down)) {
                    (Some(k), true) => (k + 1).min(n - 1),
                    (Some(k), false) => k.saturating_sub(1),
                    (None, _) => 0,
                };
                let pl = lay.clips[k];
                let mut st = a.state();
                st.clip = Some((pl.track, pl.clip));
                st.selected = pl.track;
            }
        }
        (Some(Key::Delete), _) => {
            if !a.delete_track_marker() {
                command(a, REMOVE_CLIP, shared, &g)
            }
        }
        (_, Some('s')) => command(a, SPLIT, shared, &g),
        (_, Some('m')) if ev.shift => command(a, SONG_START, shared, &g),
        (_, Some('m')) => command(a, INDEX, shared, &g),
        (_, Some('j')) => command(a, HEAR_JOIN, shared, &g),
        (_, Some('t')) => command(a, START, shared, &g),
        (_, Some('+')) | (_, Some('=')) => command(a, ZOOM_IN, shared, &g),
        (_, Some('-')) => command(a, ZOOM_OUT, shared, &g),
        (_, Some('0')) => command(a, FIT, shared, &g),
        (_, Some('g')) => command(a, SNAP, shared, &g),
        (_, Some('l')) => command(a, PLAY_RANGE, shared, &g),
        _ => return false,
    }
    a.changed();
    true
}

/// A point on the body of track `t`'s first clip and the lane's middle
/// (logical window coordinates), for the GUI smoke test.
pub fn clip_point(t: usize) -> Option<(f32, f32)> {
    let a = app()?;
    let rect = crate::lab::page_rect();
    let g = geo(rect);
    let lay = a.state().layout();
    let v = view();
    let s = lay.tracks.get(t)?;
    let x0 = tx(&v, &g, s.start);
    let x1 = tx(&v, &g, s.end);
    Some((x0 + (x1 - x0) * 0.4, g.clips.cy()))
}
