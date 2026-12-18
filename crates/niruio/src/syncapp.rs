//! NIRU SYNC for an app host (`niruapp`, the NIRUDAMB app): the running
//! sync, its MIDI clock out, the app's tempo parameter kept together with
//! the group's tempo, a followed MIDI clock put on the timeline, and the
//! line the app shows ("LEAD 72 BPM", "FOLLOW 72 BPM · BAR 3.2").
//!
//! The audio thread reads [`AppSync::shared`] with a
//! [`crate::sync::Follower`]; everything here runs on the app's own
//! threads (the housekeeping loop calls [`AppSync::house`] every 50 ms or
//! so).
use crate::clockout::{ClockMode, ClockOut};
use crate::sync::{now_ns, Config, Shared, Sync, Timeline};
use std::sync::{Arc, Mutex};

/// What the app shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SyncView {
    /// "LEAD 72 BPM", "FOLLOW 72 BPM · BAR 3.2", "CLOCK 120 BPM", "SYNC OFF".
    pub line: String,
    /// The group's tempo (0: sync off).
    pub bpm: f32,
    pub lead: bool,
    /// Other apps in the group.
    pub peers: u32,
    /// Bar and beat (1-based, 4/4) while the group plays.
    pub bar: Option<(u32, u32)>,
    /// The group plays (None: sync off).
    pub playing: Option<bool>,
}

/// A MIDI clock the app follows (MIDI CLOCK IN): from its audio thread.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExtInfo {
    pub running: bool,
    /// A block's start (ns), its song position and the clock's tempo.
    pub t_ns: i64,
    pub beats: f64,
    pub bpm: f64,
}

/// The app's side of NIRU SYNC.
pub struct AppSync {
    shared: Arc<Shared>,
    sync: Mutex<Option<Sync>>,
    clock: Option<ClockOut>,
    name: String,
    house: Mutex<House>,
}

#[derive(Default)]
struct House {
    link: TempoLink,
    ext: ExtClock,
    line: String,
}

impl AppSync {
    /// `name` as other apps show it; with `midi` a MIDI clock out (its own
    /// sequencer client "<name> clock") in `clock_mode`.
    pub fn new(name: &str, midi: bool, clock_mode: ClockMode) -> AppSync {
        let shared = Shared::new();
        let clock = if midi {
            match ClockOut::open(&format!("{name} clock"), shared.clone(), clock_mode, true) {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("{name}: no MIDI clock out: {e}");
                    None
                }
            }
        } else {
            None
        };
        AppSync {
            shared,
            sync: Mutex::new(None),
            clock,
            name: name.to_string(),
            house: Mutex::new(House::default()),
        }
    }

    /// What the audio thread reads.
    pub fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    /// Start (on), stop (off) or restart (LAN switched) sync; the timeline
    /// carries on. `tempo` is the app's own, used when it is the first.
    pub fn apply(&self, on: bool, lan: bool, tempo: f64) -> Result<(), String> {
        let mut cur = self.sync.lock().unwrap_or_else(|e| e.into_inner());
        *cur = None;
        if !on || env_off() {
            return Ok(());
        }
        let mut cfg = Config::new(&self.name, tempo);
        cfg.lan = lan;
        *cur = Some(Sync::start(&cfg, self.shared.clone())?);
        Ok(())
    }

    /// Leave the group (the next oldest app leads); a clock out that was
    /// sending gets a moment to send Stop.
    pub fn stop(&self) {
        *self.sync.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if self.clock_sending() {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }

    fn with(&self, f: impl FnOnce(&Sync)) -> bool {
        match self.sync.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(x) => {
                f(x);
                true
            }
            None => false,
        }
    }

    /// Sync runs.
    pub fn on(&self) -> bool {
        self.shared.active()
    }

    /// PLAY or STOP for the group; false when sync is off.
    pub fn set_playing(&self, on: bool) -> bool {
        self.with(|x| x.set_playing(on))
    }

    /// The group plays (None: sync off).
    pub fn playing(&self) -> Option<bool> {
        self.shared
            .timeline()
            .filter(|_| self.shared.active())
            .map(|t| t.playing)
    }

    /// The MIDI clock out's mode; false without MIDI.
    pub fn set_clock_mode(&self, m: ClockMode) -> bool {
        match &self.clock {
            Some(c) => {
                c.set_mode(m);
                true
            }
            None => false,
        }
    }

    /// This app sends MIDI clock now.
    pub fn clock_sending(&self) -> bool {
        self.clock.as_ref().is_some_and(|c| c.sending())
    }

    /// Now and then (about every 50 ms) on the app's housekeeping thread:
    /// `tempo` is the app's tempo parameter now and how to set it (it
    /// returns the value the parameter took), `ext` a followed MIDI clock,
    /// `lead_ns` how early clock ticks go out (output latency plus a
    /// block), `pos` the song position of the last block and whether it
    /// played. True when the line shown changed (redraw).
    pub fn house(
        &self,
        tempo: Option<(f32, &dyn Fn(f64) -> f32)>,
        ext: ExtInfo,
        lead_ns: i64,
        pos: (f64, bool),
    ) -> bool {
        let mut h = self.house.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((param, set)) = tempo {
            match self.shared.timeline().filter(|_| self.shared.active()) {
                Some(tl) => match h.link.step(param, tl.tempo) {
                    Link::Publish(b) => {
                        self.with(|x| x.set_tempo(b));
                    }
                    Link::Adopt(b) => h.link.param = set(b),
                    Link::None => {}
                },
                None => h.link = TempoLink::default(),
            }
        }
        h.ext.step(ext, |e| {
            self.with(|x| match e {
                ExtEvent::Lead(on) => x.set_external(on),
                ExtEvent::Place(tl) => x.set_timeline(tl),
                ExtEvent::Stop => x.set_playing(false),
            });
        });
        if let Some(c) = &self.clock {
            c.set_lead_ns(lead_ns);
        }
        let line = self.view(pos, ext).line;
        if line != h.line {
            h.line = line;
            true
        } else {
            false
        }
    }

    /// The status for the app's pages.
    pub fn view(&self, pos: (f64, bool), ext: ExtInfo) -> SyncView {
        let sh = &self.shared;
        let Some(tl) = sh.timeline().filter(|_| sh.active()) else {
            return SyncView {
                line: "SYNC OFF".into(),
                ..Default::default()
            };
        };
        let lead = sh.leader();
        let bar = pos.1.then(|| {
            let b = pos.0.max(0.0);
            ((b / 4.0).floor() as u32 + 1, (b % 4.0).floor() as u32 + 1)
        });
        let bpm = if ext.running { ext.bpm } else { tl.tempo };
        let mut line = if ext.running {
            format!("CLOCK {}", fmt_bpm(bpm))
        } else if lead {
            format!("LEAD {}", fmt_bpm(bpm))
        } else {
            format!("FOLLOW {}", fmt_bpm(bpm))
        };
        if let Some((b, q)) = bar {
            line.push_str(&format!(" · BAR {b}.{q}"));
        }
        SyncView {
            line,
            bpm: bpm as f32,
            lead,
            peers: sh.peers(),
            bar,
            playing: Some(tl.playing),
        }
    }
}

impl Drop for AppSync {
    fn drop(&mut self) {
        *self.sync.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// `NIRUAPP_SYNC=off` turns NIRU SYNC off for a run.
pub fn env_off() -> bool {
    std::env::var("NIRUAPP_SYNC").is_ok_and(|v| v.trim().eq_ignore_ascii_case("off"))
}

/// "72 BPM", "72.5 BPM".
pub fn fmt_bpm(b: f64) -> String {
    if (b - b.round()).abs() < 0.05 {
        format!("{} BPM", b.round() as i64)
    } else {
        format!("{b:.1} BPM")
    }
}

/// What to do about the tempo parameter and the group's tempo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Link {
    None,
    /// The parameter was moved here: the group takes it.
    Publish(f64),
    /// The group's tempo changed: the parameter takes it.
    Adopt(f64),
}

/// Keeps the app's tempo parameter and the group's tempo together without
/// an echo: a change on one side goes to the other once.
#[derive(Clone, Copy, Debug, Default)]
struct TempoLink {
    /// The parameter and the group's tempo as last seen.
    param: f32,
    group: f64,
    started: bool,
}

impl TempoLink {
    fn step(&mut self, param: f32, group: f64) -> Link {
        if !self.started {
            // Joining: the group's tempo wins (when this app was the
            // first, they are the same).
            self.started = true;
            self.param = param;
            self.group = group;
            return if (param as f64 - group).abs() > 1e-3 {
                Link::Adopt(group)
            } else {
                Link::None
            };
        }
        if (param - self.param).abs() > 1e-4 {
            self.param = param;
            self.group = param as f64;
            return Link::Publish(param as f64);
        }
        if (group - self.group).abs() > 1e-6 {
            self.group = group;
            return Link::Adopt(group);
        }
        Link::None
    }
}

enum ExtEvent {
    Lead(bool),
    Place(Timeline),
    Stop,
}

/// Puts a followed MIDI clock on the sync timeline: its tempo, its start
/// and stop, and its beat now and then (every two seconds and on a tempo
/// change), so the other apps follow the clock through the group.
#[derive(Default)]
struct ExtClock {
    running: bool,
    last_bpm: f64,
    last_place: i64,
}

impl ExtClock {
    fn step(&mut self, e: ExtInfo, mut f: impl FnMut(ExtEvent)) {
        let now = now_ns();
        if e.running != self.running {
            self.running = e.running;
            f(ExtEvent::Lead(e.running));
            if !e.running {
                f(ExtEvent::Stop);
                return;
            }
            self.last_place = i64::MIN / 2;
        }
        if !e.running || e.bpm < 20.0 || e.t_ns == 0 {
            return;
        }
        if (e.bpm - self.last_bpm).abs() > 0.2 || now - self.last_place > 2_000_000_000 {
            self.last_bpm = e.bpm;
            self.last_place = now;
            f(ExtEvent::Place(Timeline {
                tempo: e.bpm,
                anchor_ns: e.t_ns,
                anchor_beat: e.beats,
                playing: true,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tempo_parameter_and_the_group_follow_each_other_once() {
        let mut l = TempoLink::default();
        // Joining a group at 72 with the parameter at 90: the app takes 72.
        assert_eq!(l.step(90.0, 72.0), Link::Adopt(72.0));
        l.param = 72.0;
        assert_eq!(l.step(72.0, 72.0), Link::None);
        // The knob moves: the group takes it, once.
        assert_eq!(l.step(80.0, 72.0), Link::Publish(80.0));
        assert_eq!(l.step(80.0, 80.0), Link::None);
        // Another app moves the group: the knob follows, once.
        assert_eq!(l.step(80.0, 95.0), Link::Adopt(95.0));
        l.param = 95.0;
        assert_eq!(l.step(95.0, 95.0), Link::None);
        // A tempo the parameter cannot reach (clamped): no echo.
        assert_eq!(l.step(95.0, 250.0), Link::Adopt(250.0));
        l.param = 200.0;
        assert_eq!(l.step(200.0, 250.0), Link::None);
        assert_eq!(fmt_bpm(72.0), "72 BPM");
        assert_eq!(fmt_bpm(72.5), "72.5 BPM");
    }

    #[test]
    fn a_followed_clock_leads_places_the_timeline_and_stops() {
        let mut x = ExtClock::default();
        let mut ev = Vec::new();
        let on = ExtInfo {
            running: true,
            t_ns: 5,
            beats: 3.0,
            bpm: 128.0,
        };
        x.step(on, |e| ev.push(e));
        assert!(matches!(ev[0], ExtEvent::Lead(true)));
        assert!(matches!(ev[1], ExtEvent::Place(t) if t.tempo == 128.0 && t.anchor_beat == 3.0));
        ev.clear();
        x.step(on, |e| ev.push(e));
        assert!(ev.is_empty(), "placed again too soon");
        x.step(ExtInfo { bpm: 130.0, ..on }, |e| ev.push(e));
        assert!(matches!(ev[0], ExtEvent::Place(t) if t.tempo == 130.0));
        ev.clear();
        x.step(ExtInfo::default(), |e| ev.push(e));
        assert!(matches!(ev[0], ExtEvent::Lead(false)));
        assert!(matches!(ev[1], ExtEvent::Stop));
    }

    #[test]
    fn the_line_says_off_lead_follow_and_the_bar() {
        let a = AppSync::new("T", false, ClockMode::Leader);
        assert_eq!(a.view((0.0, false), ExtInfo::default()).line, "SYNC OFF");
        a.shared.test_set(&Timeline::new(72.0, 0), true, true);
        assert_eq!(a.view((0.0, false), ExtInfo::default()).line, "LEAD 72 BPM");
        a.shared.test_set(&Timeline::new(72.0, 0), true, false);
        let v = a.view((9.5, true), ExtInfo::default());
        assert_eq!(v.line, "FOLLOW 72 BPM · BAR 3.2");
        assert_eq!(v.bar, Some((3, 2)));
        assert!(!a.set_clock_mode(ClockMode::Off), "no MIDI: no clock out");
    }
}
