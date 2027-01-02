//! The top bar's CPU and xrun popover: hovering the CPU lamp shows where
//! the time goes (DSP load, the engine and UI processes, the heaviest
//! tracks) and the xruns with the last one's time and likely cause; a
//! click pins it with RESET XRUNS and AUDIO SETTINGS.
use super::widgets as w;
use crate::ipc::Status;
use crate::model::Project;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use std::time::{Duration, Instant};

const W: f32 = 340.0;
const PAD: f32 = 12.0;
const LINE: f32 = 17.0;
const BUTTON_H: f32 = 24.0;
/// The shown figures change at most this often (each change is a full
/// draw).
const REFRESH: Duration = Duration::from_millis(700);

/// What a click on the pinned popover hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopHit {
    Reset,
    Settings,
    Inside,
    /// 1.11.0 proj: RAISE BUFFER TO this many frames (kept for the
    /// device).
    Raise(u32),
}

#[derive(Default)]
pub struct PerfPop {
    /// Pinned open by a click on the CPU lamp.
    pub pin: bool,
    /// The lines shown, and when they were made.
    lines: Vec<(String, Line)>,
    made: Option<Instant>,
    /// The UI process's CPU time at the last sample, and its share.
    ui_at: Option<(Instant, u64)>,
    ui_cpu: f32,
    /// Detail asked for from the engine (sent once per change).
    pub asked: bool,
    /// 1.11.0 proj: the buffer RAISE BUFFER offers (0: none).
    raise: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Title,
    Plain,
    Warn,
    Small,
}

impl PerfPop {
    /// Make the lines again when they are due (true: they changed).
    pub fn tick(&mut self, st: &Status, p: &Project, connected: bool) -> bool {
        if self.made.is_some_and(|m| m.elapsed() < REFRESH) {
            return false;
        }
        self.made = Some(Instant::now());
        let now = Instant::now();
        let cpu = ui_cpu_ns();
        if let Some((t, c)) = self.ui_at {
            let el = now.duration_since(t).as_nanos().max(1) as f64;
            self.ui_cpu = (cpu.saturating_sub(c) as f64 / el * 100.0) as f32;
        }
        self.ui_at = Some((now, cpu));
        let lines = lines(st, p, connected, self.ui_cpu, self.pin);
        let changed = lines != self.lines || self.raise != st.raise_buffer;
        self.lines = lines;
        self.raise = st.raise_buffer;
        changed
    }

    /// Forget the lines (made again at once when shown next).
    pub fn hide(&mut self) {
        self.made = None;
        self.lines.clear();
    }

    /// A number for the frame's look.
    pub fn look(&self) -> u64 {
        let mut h: u64 = 7;
        for (s, _) in &self.lines {
            for b in s.bytes() {
                h = (h ^ b as u64).wrapping_mul(1099511628211);
            }
        }
        h ^ self.pin as u64 ^ ((self.raise as u64) << 8)
    }

    /// 1.11.0 proj: RAISE BUFFER shows (pinned, the advice is there).
    fn raising(&self) -> bool {
        self.pin && self.raise > 0
    }

    /// Where it shows: under the CPU lamp, inside the window.
    pub fn rect(&self, cpu: R, win_w: f32) -> R {
        let n = self.lines.len().max(6) as f32;
        let h = PAD * 2.0
            + n * LINE
            + if self.pin { BUTTON_H + 10.0 } else { 0.0 }
            + if self.raising() { BUTTON_H + 8.0 } else { 0.0 };
        let x = (cpu.right() - W).min(win_w - W - 6.0).max(6.0);
        R::new(x.round(), (cpu.bottom() + 8.0).round(), W, h.round())
    }

    fn buttons(&self, r: R) -> (R, R) {
        let y = r.bottom() - PAD - BUTTON_H;
        let bw = (r.w - PAD * 2.0 - 8.0) / 2.0;
        (
            R::new(r.x + PAD, y, bw, BUTTON_H),
            R::new(r.x + PAD + bw + 8.0, y, bw, BUTTON_H),
        )
    }

    /// 1.11.0 proj: the RAISE BUFFER button, over the other two.
    fn raise_button(&self, r: R) -> R {
        let (a, _) = self.buttons(r);
        R::new(a.x, a.y - BUTTON_H - 8.0, r.w - PAD * 2.0, BUTTON_H)
    }

    pub fn hit(&self, r: R, x: f32, y: f32) -> Option<PopHit> {
        if !r.contains(x, y) {
            return None;
        }
        if self.raising() && self.raise_button(r).contains(x, y) {
            return Some(PopHit::Raise(self.raise));
        }
        if self.pin {
            let (a, b) = self.buttons(r);
            if a.contains(x, y) {
                return Some(PopHit::Reset);
            }
            if b.contains(x, y) {
                return Some(PopHit::Settings);
            }
        }
        Some(PopHit::Inside)
    }

    pub fn draw(&self, c: &mut Canvas, r: R, pal: &Palette, hover: Option<PopHit>) {
        w::on_top(r.grow(4.0));
        c.rrect(r.grow(2.0), 7.0, Rgb::BLACK, 0.35);
        c.rrect(r, 6.0, pal.chassis_hi.mix(Rgb::BLACK, 0.25), 0.98);
        c.rrect_stroke(r, 6.0, pal.edge, 1.0, 1.0);
        let mut y = r.y + PAD - 2.0;
        for (s, kind) in &self.lines {
            let (face, size, col) = match kind {
                Line::Title => (Face::Sans, 9.0, pal.label),
                Line::Plain => (Face::Sans, 10.5, pal.text),
                Line::Warn => (Face::Sans, 10.5, pal.warn),
                Line::Small => (Face::Sans, 9.5, pal.label),
            };
            if *kind == Line::Title {
                c.text_spaced(
                    face,
                    size,
                    r.x + PAD,
                    y + 3.0,
                    Align::Left,
                    col,
                    1.0,
                    s,
                    1.0,
                );
            } else {
                w::text_in(
                    c,
                    R::new(r.x + PAD, y, r.w - PAD * 2.0, LINE),
                    face,
                    size,
                    Align::Left,
                    col,
                    1.0,
                    s,
                );
            }
            y += LINE;
        }
        if self.raising() {
            w::button(
                c,
                self.raise_button(r),
                pal,
                &format!("RAISE BUFFER TO {} FOR THIS DEVICE", self.raise),
                matches!(hover, Some(PopHit::Raise(_))),
                false,
            );
        }
        if self.pin {
            let (a, b) = self.buttons(r);
            w::button(
                c,
                a,
                pal,
                "RESET XRUNS",
                hover == Some(PopHit::Reset),
                false,
            );
            w::button(
                c,
                b,
                pal,
                "AUDIO SETTINGS",
                hover == Some(PopHit::Settings),
                false,
            );
        }
    }
}

/// The popover's text, top down.
fn lines(st: &Status, p: &Project, connected: bool, ui_cpu: f32, pin: bool) -> Vec<(String, Line)> {
    let mut v = Vec::new();
    v.push(("CPU".to_string(), Line::Title));
    if !connected {
        v.push(("The engine is not running.".into(), Line::Warn));
    }
    let dsp = (st.cpu * 100.0).round();
    let peak = (st.cpu_peak * 100.0).round();
    let block_ms = if st.rate > 0 {
        st.buffer as f32 / st.rate as f32 * 1000.0
    } else {
        0.0
    };
    v.push((
        format!("DSP load {dsp:.0}%, heaviest block {peak:.0}% of its {block_ms:.1} ms"),
        if dsp >= 80.0 || peak >= 90.0 {
            Line::Warn
        } else {
            Line::Plain
        },
    ));
    // 1.6.5 ui: one core or several, and why.
    for l in cores_lines(st) {
        v.push((l, Line::Small));
    }
    v.push((
        format!(
            "Engine {:.1}%  ·  UI {:.1}% of a core",
            st.engine_cpu, ui_cpu
        ),
        Line::Plain,
    ));
    if st.heavy.is_empty() {
        v.push(("Heaviest track: none busy".into(), Line::Small));
    } else {
        let names: Vec<String> = st
            .heavy
            .iter()
            .map(|&(id, pct)| {
                let n = p
                    .track(id)
                    .map(|t| w::track_name(t))
                    .unwrap_or_else(|| "?".into());
                format!("{n} {pct:.1}%")
            })
            .collect();
        v.push((format!("Heaviest: {}", names.join("  ·  ")), Line::Plain));
    }
    // 1.6.5 ui: the heaviest plugins, with their tracks. 1.19 cpu: the
    // five heaviest, one a line, with their latency and whether their
    // track renders ahead or live, and a FREEZE hint for one live plugin
    // that carries much of the block alone.
    if !st.heavy_fx.is_empty() {
        v.push(("PLUGINS (SHARE OF THE BLOCK)".to_string(), Line::Title));
        for l in plugin_lines(st, p) {
            v.push(l);
        }
    }
    // 1.16.1 buffer: what runs, the PLAY and RECORD sizes, who decides.
    if !st.buffer_line.is_empty() {
        v.push(("BUFFER".to_string(), Line::Title));
        for l in wrap(&st.buffer_line, 56) {
            v.push((l, Line::Plain));
        }
        for l in wrap(&st.buffer_note, 56) {
            v.push((l, Line::Warn));
        }
    }
    v.push(("XRUNS".to_string(), Line::Title));
    // 1.17 rate: the sound card at another rate than the project.
    if st.rate_off > 0 {
        let say = format!(
            "The sound card runs at {} kHz, not the project's rate: TOOLS > FIX RATE",
            st.rate_off as f32 / 1000.0
        );
        for l in wrap(&say, 56) {
            v.push((l, Line::Warn));
        }
    }
    if st.xruns == 0 {
        v.push((
            "None since the device opened or the last reset.".into(),
            Line::Small,
        ));
    } else {
        let when = if st.xrun_at > 0.0 {
            format!(", last at {}", clock(st.xrun_at))
        } else {
            String::new()
        };
        v.push((format!("{} xruns{when}", st.xruns), Line::Warn));
        if !st.xrun_cause.is_empty() {
            for l in wrap(&st.xrun_cause, 56) {
                v.push((l, Line::Plain));
            }
        }
        // 1.11.0 proj: the device was late: a bigger buffer, kept for it.
        if st.raise_buffer > 0 {
            let say = if pin {
                format!(
                    "A buffer of {} should keep this device in time (kept for it).",
                    st.raise_buffer
                )
            } else {
                format!(
                    "Click the lamp: raise the buffer to {} for this device",
                    st.raise_buffer
                )
            };
            for l in wrap(&say, 56) {
                v.push((l, Line::Small));
            }
        }
    }
    if !pin {
        v.push((
            "Click the lamp: reset xruns, audio settings".into(),
            Line::Small,
        ));
    }
    v
}

// 1.19 cpu
/// One live plugin taking this share of the block (%) alone gets the
/// FREEZE hint.
pub const FREEZE_HINT: f32 = 25.0;

/// 1.19 cpu: the five heaviest plugins, a line each: name, track, share
/// of the block, latency (PDC) and AHEAD or LIVE; then the FREEZE hint.
fn plugin_lines(st: &Status, p: &Project) -> Vec<(String, Line)> {
    let mut v = Vec::new();
    let mut hint: Option<(String, String, f32)> = None;
    for &(id, pct) in st.heavy_fx.iter().take(crate::ipc::HEAVY_FX) {
        let plugin = p
            .slot(id)
            .map(|s| {
                crate::plugins::find(&s.plugin)
                    .map(|e| e.name.to_uppercase())
                    .unwrap_or_else(|| s.plugin.to_uppercase())
            })
            .unwrap_or_else(|| "?".into());
        let short = super::record::short_plugin_name(&plugin).to_string();
        let track = p.slot_track(id);
        let tname = track
            .map(|t| w::track_name(t))
            .unwrap_or_else(|| "MASTER".into());
        let lat = st
            .fx_load
            .iter()
            .find(|x| x.0 == id)
            .map(|x| x.2)
            .unwrap_or(0);
        let ahead = track.is_some_and(|t| st.ahead_ids.contains(&t.id));
        let mode = match (st.ahead_on, ahead) {
            (true, true) => "  AHEAD",
            (true, false) => "  LIVE",
            _ => "",
        };
        let pdc = if lat > 0 {
            format!("  PDC {lat}")
        } else {
            String::new()
        };
        let mut name = format!("{short} ({tname})");
        if name.chars().count() > 34 {
            name = name.chars().take(33).collect::<String>() + ".";
        }
        v.push((
            format!("{name}  {pct:.1}%{pdc}{mode}"),
            if pct >= FREEZE_HINT {
                Line::Warn
            } else {
                Line::Plain
            },
        ));
        let frozen = track.is_some_and(|t| t.frozen.is_some());
        if hint.is_none() && pct >= FREEZE_HINT && !ahead && !frozen && track.is_some() {
            hint = Some((short, tname, pct));
        }
    }
    if let Some((plugin, track, pct)) = hint {
        let say = if st.ahead_on {
            format!(
                "{plugin} alone takes {pct:.0}% of the block live: FREEZE {track} (its track menu) to free it."
            )
        } else {
            format!(
                "{plugin} alone takes {pct:.0}% of the block: FREEZE {track} (its track menu), or turn on rendering ahead."
            )
        };
        for l in wrap(&say, 56) {
            v.push((l, Line::Small));
        }
    }
    v
}

/// 1.6.5 ui: how the tracks are processed: one thread, or worker
/// threads on more cores, and when they take part.
fn cores_lines(st: &Status) -> Vec<String> {
    let tracks = (st.tracks_load * 100.0).round();
    // 1.16.1 perf: small blocks bring the workers in earlier.
    let block = st.buffer as usize;
    let on = (crate::engine::rt::par_on(block) * 100.0).round();
    let off = (crate::engine::rt::par_off(block) * 100.0).round();
    let text = if st.dsp_workers > 0 {
        format!(
            "{} worker threads share the tracks on more cores. One thread would need {tracks:.0}% of the block; under {off:.0}% it goes back to one core.",
            st.dsp_workers
        )
    } else if st.dsp_ready > 0 {
        format!(
            "One core: the tracks take {tracks:.0}% of the block. {} worker threads join above {on:.0}%; below that one core is quicker.",
            st.dsp_ready
        )
    } else {
        format!("One core: the tracks take {tracks:.0}% of the block (no worker threads).")
    };
    let mut v = wrap(&text, 56);
    // 1.15 perf: the slowest blocks, and whether the threads run real
    // time (the system's limits decide; `nirux doctor` checks them).
    if st.cpu_p99 > 0.0 {
        v.extend(wrap(
            &format!(
                "Slowest 1% of blocks: {:.0}% of the block time.",
                st.cpu_p99 * 100.0
            ),
            56,
        ));
    }
    if st.cpu_wake > 0 {
        v.extend(wrap(
            &format!(
                "CPUs kept within {} us of waking while sound runs.",
                st.cpu_wake
            ),
            56,
        ));
    } else if st.cpu_wake < 0 {
        v.extend(wrap(
            "The system does not let NIRUDAW keep the CPUs awake: blocks may start late at small buffers. Run nirux audio check.",
            56,
        ));
    }
    let Some(ap) = st.audio_prio else {
        return v;
    };
    if ap == 0 {
        v.extend(wrap(
            "The audio thread is not real time: other programs can delay it. Run nirux doctor.",
            56,
        ));
    } else if st.dsp_ready > 0 && st.worker_prio == 0 {
        v.extend(wrap(
            "The worker threads are not real time, so they stay off. Run nirux doctor.",
            56,
        ));
    } else {
        let w = if st.dsp_ready > 0 {
            format!(", workers {}", st.worker_prio)
        } else {
            String::new()
        };
        v.extend(wrap(&format!("Real time: audio thread {ap}{w}."), 56));
    }
    v
}

/// Words into lines of at most `n` characters.
fn wrap(s: &str, n: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > n {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Unix seconds as local "HH:MM:SS", with how long ago.
fn clock(at: f64) -> String {
    let t = at as libc::time_t;
    // SAFETY: zeroed tm is a valid out value; localtime_r writes it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(at);
    let ago = (now - at).max(0.0) as u64;
    let rel = if ago < 60 {
        format!("{ago} s ago")
    } else if ago < 3600 {
        format!("{} min ago", ago / 60)
    } else {
        format!("{} h ago", ago / 3600)
    };
    format!(
        "{:02}:{:02}:{:02} ({rel})",
        tm.tm_hour, tm.tm_min, tm.tm_sec
    )
}

/// The CPU time this process has used (nanoseconds).
fn ui_cpu_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid out-pointer.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_popover_names_the_heaviest_track_and_the_xrun_cause() {
        let mut p = Project::new("T");
        let t = crate::model::Track::new(7, "DRONE", crate::model::TrackKind::Instrument);
        p.tracks.push(std::sync::Arc::new(t));
        let st = Status {
            cpu: 0.42,
            cpu_peak: 0.97,
            rate: 48000,
            buffer: 512,
            engine_cpu: 33.0,
            heavy: vec![(7, 21.5)],
            xruns: 2,
            xrun_at: 1.0,
            xrun_cause: "DSP overload: a block took 97% of its time. Heaviest track: DRONE (22%). Freeze it or raise the block size.".into(),
            ..Status::default()
        };
        let l = lines(&st, &p, true, 1.5, true);
        let all: Vec<&str> = l.iter().map(|x| x.0.as_str()).collect();
        assert!(all.iter().any(|s| s.contains("DRONE 21.5%")), "{all:?}");
        assert!(
            all.iter().any(|s| s.starts_with("2 xruns, last at")),
            "{all:?}"
        );
        assert!(all.iter().any(|s| s.contains("DSP overload")), "{all:?}");
        assert!(l.iter().all(|x| x.0.chars().count() <= 64), "{all:?}");
        // Pinned: the buttons sit inside, and a click finds them.
        let mut pop = PerfPop {
            pin: true,
            lines: l,
            ..PerfPop::default()
        };
        let r = pop.rect(R::new(1700.0, 9.0, 86.0, 32.0), 1920.0);
        assert!(r.right() <= 1920.0 && r.x >= 0.0);
        let (a, b) = pop.buttons(r);
        assert_eq!(pop.hit(r, a.cx(), a.cy()), Some(PopHit::Reset));
        assert_eq!(pop.hit(r, b.cx(), b.cy()), Some(PopHit::Settings));
        assert!(a.bottom() <= r.bottom() && a.y > r.y + 6.0 * LINE);
        pop.pin = false;
        assert_eq!(pop.hit(r, a.cx(), a.cy()), Some(PopHit::Inside));
    }

    // 1.11.0 proj
    #[test]
    fn device_xruns_offer_raise_buffer_when_pinned() {
        let p = Project::new("T");
        let mut st = Status {
            rate: 48000,
            buffer: 256,
            xruns: 3,
            xrun_at: 1.0,
            xrun_cause: "Not the DSP (block at 31%): the system or device was late (another program, power saving, USB).".into(),
            raise_buffer: 512,
            ..Status::default()
        };
        let mut pop = PerfPop::default();
        assert!(pop.tick(&st, &p, true));
        let all: Vec<String> = pop.lines.iter().map(|x| x.0.clone()).collect();
        assert!(
            all.iter().any(|s| s.contains("raise the buffer to 512")),
            "{all:?}"
        );
        let cpu = R::new(1700.0, 9.0, 86.0, 32.0);
        let r = pop.rect(cpu, 1920.0);
        assert_eq!(pop.hit(r, r.cx(), r.bottom() - 20.0), Some(PopHit::Inside));
        // Pinned: the button, above RESET XRUNS and AUDIO SETTINGS.
        pop.pin = true;
        pop.hide();
        pop.tick(&st, &p, true);
        let r = pop.rect(cpu, 1920.0);
        let b = pop.raise_button(r);
        assert_eq!(pop.hit(r, b.cx(), b.cy()), Some(PopHit::Raise(512)));
        let (a, _) = pop.buttons(r);
        assert!(b.bottom() < a.y && b.y > r.y + 6.0 * LINE, "{b:?} {a:?}");
        // A picture of it (`NIRUDAW_SHOTS=<dir>`).
        if let Some(o) = std::env::var_os("NIRUDAW_SHOTS") {
            use niruaudio::gui::theme::{builtin, Palette};
            for theme in ["niru-noir", "niru-carl-larsson"] {
                let pal = Palette::from_theme(&builtin(theme).unwrap().theme());
                let mut pm = tiny_skia::Pixmap::new(420, 360).unwrap();
                let mut fonts = niruaudio::gui::canvas::Fonts::new();
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                c.rect(R::new(0.0, 0.0, 420.0, 360.0), pal.chassis, 1.0);
                let rr = pop.rect(R::new(300.0, 0.0, 86.0, 1.0), 420.0);
                pop.draw(&mut c, rr, &pal, Some(PopHit::Raise(512)));
                let o = std::path::PathBuf::from(&o);
                std::fs::create_dir_all(&o).unwrap();
                pm.save_png(o.join(format!("cpu-raise-buffer-{theme}.png")))
                    .unwrap();
            }
        }
        // No advice (a DSP overload): no button.
        st.raise_buffer = 0;
        pop.hide();
        pop.tick(&st, &p, true);
        let r2 = pop.rect(cpu, 1920.0);
        assert!(r2.h < r.h);
        assert_ne!(pop.hit(r2, b.cx(), b.cy()), Some(PopHit::Raise(512)));
    }

    // 1.15 perf
    #[test]
    fn the_popover_says_when_threads_are_not_real_time() {
        let mut st = Status {
            rate: 48000,
            buffer: 128,
            dsp_ready: 5,
            tracks_load: 0.3,
            cpu_p99: 0.42,
            ..Status::default()
        };
        let text = |st: &Status| cores_lines(st).join(" ");
        assert!(!text(&st).contains("real time"), "{}", text(&st));
        assert!(text(&st).contains("Slowest 1% of blocks: 42%"));
        st.audio_prio = Some(0);
        assert!(text(&st).contains("audio thread is not real time"));
        st.audio_prio = Some(83);
        assert!(text(&st).contains("worker threads are not real time"));
        st.worker_prio = 82;
        assert!(
            text(&st).contains("Real time: audio thread 83, workers 82."),
            "{}",
            text(&st)
        );
        st.dsp_ready = 0;
        assert!(text(&st).contains("Real time: audio thread 83."));
        st.cpu_wake = 50;
        assert!(text(&st).contains("CPUs kept within 50 us of waking"));
        st.cpu_wake = -1;
        assert!(text(&st).contains("does not let NIRUDAW keep the CPUs awake"));
    }

    // 1.19 cpu
    #[test]
    fn the_popover_lists_five_plugins_with_pdc_ahead_and_a_freeze_hint() {
        let mut p = Project::new("T");
        let mut ids = Vec::new();
        for (k, name) in ["GTR", "PAD", "DRUMS"].iter().enumerate() {
            let mut t =
                crate::model::Track::new(10 + k as u32, name, crate::model::TrackKind::Audio);
            for j in 0..2 {
                let id = 100 + (k * 2 + j) as u32;
                t.fx.push(crate::model::Slot {
                    id,
                    plugin: "niruverb".into(),
                    state: String::new(),
                    bypass: false,
                });
                ids.push(id);
            }
            p.tracks.push(std::sync::Arc::new(t));
        }
        let st = Status {
            heavy_fx: vec![
                (100, 31.0),
                (102, 12.5),
                (104, 4.0),
                (101, 2.0),
                (103, 1.0),
                (105, 0.5),
            ],
            fx_load: ids
                .iter()
                .map(|&i| (i, 1.0, if i == 102 { 512 } else { 0 }))
                .collect(),
            ahead_on: true,
            ahead_ids: vec![11],
            ..Status::default()
        };
        let l = plugin_lines(&st, &p);
        let all: Vec<&str> = l.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(
            l.iter().filter(|x| x.1 != Line::Small).count(),
            5,
            "{all:?}"
        );
        assert!(
            all[0].contains("(GTR)") && all[0].contains("31.0%") && all[0].ends_with("LIVE"),
            "{all:?}"
        );
        assert!(
            all[1].contains("PDC 512") && all[1].ends_with("AHEAD"),
            "{all:?}"
        );
        let hint = all[5..].join(" ");
        assert!(hint.contains("FREEZE GTR"), "{all:?}");
        assert!(l.iter().all(|x| x.0.chars().count() <= 64), "{all:?}");
        // The heavy one renders ahead: no FREEZE hint (it is off the
        // audio thread's clock).
        let st2 = Status {
            ahead_ids: vec![10],
            ..st
        };
        assert!(!plugin_lines(&st2, &p)
            .iter()
            .any(|x| x.0.contains("FREEZE")));
    }

    #[test]
    fn long_causes_wrap() {
        let l = wrap("a b c dddddddddd eeeeeeeeeeee", 12);
        assert!(l.iter().all(|s| s.chars().count() <= 12), "{l:?}");
        assert_eq!(l.join(" "), "a b c dddddddddd eeeeeeeeeeee");
    }
}
