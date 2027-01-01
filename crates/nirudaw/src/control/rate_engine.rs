//! 1.17 rate: the sound card runs at the project's sample rate, or
//! NIRUDAW does not play out of time.
//!
//! Audio clips are frames of their files at the project's rate; the
//! engine reads one file frame per device frame. A device at another
//! rate (PipeWire switched the graph to 44.1 kHz for a player with a
//! 44.1 kHz file, and NIRUDAW's JACK client then runs at it) plays every
//! audio clip slower or faster while MIDI, which is in beats, stays in
//! time: the guitar drifts against the drums. So:
//!
//! * under JACK the engine asks for the project's rate: PipeWire's JACK
//!   `node.rate` (`PIPEWIRE_RATE`, set by niruio) and, while NIRUWM's
//!   studio mode is on, studio mode itself (`NIRUX_BUFFER_RATE` on
//!   `niructl studio buffer`: NIRUWM 0.60 forces `clock.force-rate` while
//!   NIRUDAW holds the buffer and puts the old value back when it lets
//!   go, quits or dies);
//! * a device whose rate changes under the engine (studio mode forcing
//!   it after the engine opened) is opened again at once when the
//!   transport stands still, so the DSP runs at the device's rate;
//! * when the device still runs at another rate, PLAY refuses while the
//!   project has audio (clips or frozen tracks), RECORD while an audio
//!   track is armed, with the words of `gap_words` (a MIDI-only project
//!   plays: its notes are in beats);
//! * FIX RATE (`ToEngine::FixRate`, TOOLS and COMMANDS): studio mode's
//!   hold with the rate, else NIRUDAW forces `clock.force-rate` itself
//!   (put back at quit), ALSA and the null device open again at the
//!   project's rate; then the device opens again.
use super::*;
use std::sync::atomic::AtomicU32;
use std::sync::Mutex;

/// The project's rate, for studio mode's hold (`NIRUX_BUFFER_RATE`).
static WANT: AtomicU32 = AtomicU32::new(0);
/// `clock.force-rate` as it was before NIRUDAW forced it itself
/// (studio mode off), and what NIRUDAW set: put back at quit.
static OWN: Mutex<Option<(String, u32)>> = Mutex::new(None);

/// The environment variable `niructl studio buffer` reads the rate from.
pub(super) const RATE_ENV: &str = "NIRUX_BUFFER_RATE";

pub(super) fn want() -> u32 {
    WANT.load(Ordering::Relaxed)
}

fn set_want(rate: u32) {
    WANT.store(rate, Ordering::Relaxed);
}

/// "44.1", "48", "88.2".
pub(crate) fn khz(rate: u32) -> String {
    let k = f64::from(rate) / 1000.0;
    let s = format!("{k:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

/// The banner: what is wrong and what helps.
pub(crate) fn gap_words(device: u32, project: u32) -> String {
    format!(
        "The sound card runs at {} kHz, the project is {} kHz. Stop other players or press FIX RATE.",
        khz(device),
        khz(project)
    )
}

/// The project has something whose timing depends on the rate: an audio
/// clip that plays, or a frozen track (its audio file).
pub(crate) fn has_audio(p: &Project) -> bool {
    p.tracks
        .iter()
        .any(|t| t.frozen.is_some() || t.clips.iter().any(|c| !c.mute && c.audio().is_some()))
}

/// A take now would record audio (an armed audio track).
pub(crate) fn records_audio(p: &Project) -> bool {
    p.tracks
        .iter()
        .any(|t| t.arm && t.kind == crate::model::TrackKind::Audio)
}

/// Whether PLAY (or RECORD) must refuse: the device's rate differs from
/// the project's and what would play or record depends on it.
pub(crate) fn refuses(p: &Project, device: u32, recording: bool) -> bool {
    device != 0 && device != p.sample_rate && (has_audio(p) || (recording && records_audio(p)))
}

/// `pw-metadata -n settings` output: the value of `key` ("" when not set).
fn pw_value(text: &str, key: &str) -> String {
    let want = format!("key:'{key}'");
    text.lines()
        .filter(|l| l.contains(&want))
        .filter_map(|l| {
            let v = l.split("value:'").nth(1)?;
            Some(v.split('\'').next().unwrap_or("").to_string())
        })
        .next_back()
        .unwrap_or_default()
}

fn pw_settings() -> Option<String> {
    let o = std::process::Command::new("pw-metadata")
        .args(["-n", "settings"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

fn pw_set(key: &str, value: &str) -> bool {
    std::process::Command::new("pw-metadata")
        .args(["-n", "settings", "0", key, value])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// FIX RATE without studio mode: force PipeWire's rate to `rate`,
/// remembering the value before (the first time).
fn force_own(rate: u32) -> Result<(), String> {
    if std::env::var_os("NIRUDAW_NO_STUDIO").is_some() {
        return Err("PipeWire's rate is not changed in tests".into());
    }
    let text = pw_settings().ok_or("pw-metadata does not answer")?;
    let before = pw_value(&text, "clock.force-rate");
    if !pw_set("clock.force-rate", &rate.to_string()) {
        return Err("pw-metadata could not set clock.force-rate".into());
    }
    let mut own = OWN.lock().unwrap_or_else(|e| e.into_inner());
    let before = match own.take() {
        Some((b, _)) => b,
        None => before,
    };
    *own = Some((before, rate));
    Ok(())
}

/// Quitting: PipeWire's rate as it was before FIX RATE forced it, unless
/// someone changed it meanwhile.
pub(crate) fn let_go_now() {
    let Some((before, set)) = OWN.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    let now = pw_settings()
        .map(|t| pw_value(&t, "clock.force-rate"))
        .unwrap_or_default();
    if now == set.to_string() {
        let back = if before.is_empty() { "0" } else { &before };
        let _ = pw_set("clock.force-rate", back);
    }
}

/// The engine's rate state.
#[derive(Default)]
pub(super) struct RateCtl {
    /// The device's rate changed under the engine: open it again when
    /// the transport stands still.
    reopen: bool,
    /// The last time the device was opened again for its rate (at most
    /// once every few seconds).
    last: Option<Instant>,
    /// The gap was told (once per device open and project rate).
    told: Option<(u32, u32)>,
    /// The project rate the device was last opened for (a project with
    /// another rate opens it again once, under JACK, to ask for it).
    tried: Option<u32>,
}

impl Engine {
    /// The device's rate when it differs from the project's (0: same, or
    /// no device, or the null device opened as a fallback).
    pub(super) fn rate_gap(&self) -> u32 {
        let Some(o) = self.audio.out.as_ref() else {
            return 0;
        };
        let dev = o.rate();
        if dev == 0 || dev == self.project.sample_rate {
            0
        } else {
            dev
        }
    }

    /// PLAY and RECORD ask first: true (and the banner) when the device's
    /// rate would put the audio out of time.
    pub(super) fn rate_refuses(&mut self, recording: bool) -> bool {
        let dev = self.rate_gap();
        if dev == 0 || !refuses(&self.project, dev, recording) {
            return false;
        }
        let words = gap_words(dev, self.project.sample_rate);
        self.message(&words, true);
        true
    }

    /// The rate the device should open at: the project's under JACK
    /// (PipeWire's graph follows it when it can), else the chosen one.
    pub(super) fn rate_for_open(&self, backend: niruio::audio::Backend, chosen: u32) -> u32 {
        set_want(self.project.sample_rate);
        if backend == niruio::audio::Backend::Jack && self.project.sample_rate > 0 {
            self.project.sample_rate
        } else {
            chosen
        }
    }

    /// A device opened: the gap is told once (the status line and the
    /// log), nothing refuses yet.
    pub(super) fn rate_opened(&mut self) {
        self.rate.reopen = false;
        self.rate.tried = Some(self.project.sample_rate);
        set_want(self.project.sample_rate);
        let dev = self.rate_gap();
        if dev == 0 {
            self.rate.told = None;
            return;
        }
        let key = (dev, self.project.sample_rate);
        self.audio.line.push_str(&format!(
            " (project {} kHz: FIX RATE)",
            khz(self.project.sample_rate)
        ));
        if self.rate.told != Some(key) {
            self.rate.told = Some(key);
            eprintln!(
                "nirudaw engine: {}",
                gap_words(dev, self.project.sample_rate)
            );
        }
    }

    /// From the engine loop: the device's rate changed under the engine
    /// (its DSP runs at the old one): open it again once it stands still.
    pub(super) fn rate_tick(&mut self) {
        set_want(self.project.sample_rate);
        let Some(o) = self.audio.out.as_ref() else {
            return;
        };
        let dev = o.rate();
        if dev != 0 && dev != self.host.rate as u32 {
            if !self.rate.reopen {
                eprintln!(
                    "nirudaw engine: the device runs at {} kHz now, not {} kHz: it opens again",
                    khz(dev),
                    khz(self.host.rate as u32)
                );
            }
            self.rate.reopen = true;
        }
        // Another project (another rate) under JACK: ask for its rate once.
        let jack = o.backend() == niruio::audio::Backend::Jack;
        if jack && self.rate_gap() != 0 && self.rate.tried != Some(self.project.sample_rate) {
            self.rate.tried = Some(self.project.sample_rate);
            self.rate.reopen = true;
        }
        if !self.rate.reopen {
            return;
        }
        if self.rec.is_some() || self.playing() {
            // Out of time from here: stop, then open again.
            self.stop();
            return;
        }
        if self
            .rate
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
        {
            return;
        }
        self.rate.last = Some(Instant::now());
        self.rate_reopen();
    }

    fn rate_reopen(&mut self) {
        let Some(d) = self.audio.device.clone() else {
            return;
        };
        let rate = (d.backend != niruio::audio::Backend::Jack).then_some(self.project.sample_rate);
        self.open_audio(Some(DeviceChoice {
            id: d.id.clone(),
            rate,
            buffer: None,
            input: None,
        }));
        let m = self.device_list_msg(self.audio.device.iter().cloned().collect());
        self.broadcast(&m);
        self.last_status_at = Instant::now() - Duration::from_secs(1);
    }

    /// FIX RATE: the sound card to the project's rate, then the device
    /// opens again.
    pub(super) fn fix_rate(&mut self) {
        let want = self.project.sample_rate;
        let dev = self.rate_gap();
        if dev == 0 {
            let text = if self.audio.out.is_none() {
                "No audio device open".to_string()
            } else {
                format!(
                    "The sound card runs at the project's {} kHz already",
                    khz(want)
                )
            };
            return self.message(&text, false);
        }
        if self.moving() {
            self.stop();
        }
        set_want(want);
        let jack = self
            .audio
            .device
            .as_ref()
            .is_some_and(|d| d.backend == niruio::audio::Backend::Jack);
        let mut how = String::new();
        if jack {
            // Studio mode first: it forces the rate while NIRUDAW holds
            // the buffer, and gives it back when NIRUDAW lets go.
            let args = self.buffer_want().studio_args_pub();
            match ask_studio_now(&args) {
                Some(super::buffer_engine::StudioAnswer::Set(_)) => {
                    self.buf.via_studio = true;
                    how = "through studio mode".into();
                }
                Some(super::buffer_engine::StudioAnswer::Held(_, words)) => {
                    return self.message(
                        &format!(
                            "FIX RATE: studio mode is held ({words}); the sound card stays at {} kHz",
                            khz(dev)
                        ),
                        true,
                    );
                }
                _ => match force_own(want) {
                    Ok(()) => how = "PipeWire's rate forced until NIRUDAW quits".into(),
                    Err(e) => return self.message(&format!("FIX RATE: {e}"), true),
                },
            }
            // The graph takes the new rate within a cycle or two.
            std::thread::sleep(Duration::from_millis(150));
        }
        self.rate_reopen();
        if !jack {
            // ALSA and the null device keep the rate for the next start.
            self.remember_profile();
        }
        let now = self.rate_gap();
        if now == 0 {
            let mut text = format!("The sound card runs at the project's {} kHz", khz(want));
            if !how.is_empty() {
                text.push_str(&format!(" ({how})"));
            }
            self.message(&text, false);
        } else {
            self.message(
                &format!(
                    "FIX RATE: the sound card still runs at {} kHz (a player may hold it; Settings > Audio)",
                    khz(now)
                ),
                true,
            );
        }
    }
}

/// Ask studio mode and wait for the answer (at most a second).
fn ask_studio_now(args: &[String]) -> Option<super::buffer_engine::StudioAnswer> {
    let args = args.to_vec();
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("nirudaw-rate".into())
        .spawn(move || {
            let _ = tx.send(super::buffer_engine::ask_studio_pub(&args));
        })
        .ok()?;
    rx.recv_timeout(Duration::from_secs(1)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AudioTake, Clip, ClipData, TrackKind};

    fn audio_clip() -> Clip {
        Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 7,
            start: 0.0,
            name: "GTR".into(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: 48_000,
                takes: vec![AudioTake {
                    file: "media/gtr.wav".into(),
                    src: 0,
                }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        }
    }

    #[test]
    fn rates_read_as_khz() {
        assert_eq!(khz(44_100), "44.1");
        assert_eq!(khz(48_000), "48");
        assert_eq!(khz(88_200), "88.2");
        assert_eq!(khz(96_000), "96");
        assert_eq!(
            gap_words(44_100, 48_000),
            "The sound card runs at 44.1 kHz, the project is 48 kHz. Stop other players or press FIX RATE."
        );
    }

    #[test]
    fn a_rate_gap_refuses_only_what_would_drift() {
        use std::sync::Arc;
        let mut p = Project::new("RATE");
        p.sample_rate = 48_000;
        let mut t = crate::model::Track::new(1, "GTR", TrackKind::Audio);
        // No audio: it plays (MIDI is in beats).
        p.tracks = vec![Arc::new(t.clone())];
        assert!(!refuses(&p, 44_100, false));
        assert!(!refuses(&p, 48_000, true));
        // Armed audio: recording refuses, playing does not.
        t.arm = true;
        p.tracks = vec![Arc::new(t.clone())];
        assert!(refuses(&p, 44_100, true));
        assert!(!refuses(&p, 44_100, false));
        // An audio clip: playing refuses too, the right rate never does.
        t.arm = false;
        t.clips.push(Arc::new(audio_clip()));
        p.tracks = vec![Arc::new(t.clone())];
        assert!(refuses(&p, 44_100, false));
        assert!(!refuses(&p, 48_000, false));
        assert!(!refuses(&p, 0, false), "no device: nothing to refuse");
        // A muted clip plays nothing.
        let mut c = audio_clip();
        c.mute = true;
        t.clips = vec![Arc::new(c)];
        p.tracks = vec![Arc::new(t)];
        assert!(!refuses(&p, 44_100, false));
    }

    #[test]
    fn pw_metadata_values_are_read() {
        let text = "Found \"settings\" metadata 32\n\
            update: id:0 key:'clock.rate' value:'48000' type:''\n\
            update: id:0 key:'clock.force-rate' value:'44100' type:''\n";
        assert_eq!(pw_value(text, "clock.force-rate"), "44100");
        assert_eq!(pw_value(text, "clock.rate"), "48000");
        assert_eq!(pw_value(text, "clock.force-quantum"), "");
    }
}
