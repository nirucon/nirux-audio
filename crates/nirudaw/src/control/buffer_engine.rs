//! 1.16.1 buffer: the buffer NIRUDAW chooses is the one that runs.
//!
//! Each device keeps a PLAY buffer (listening and mixing, Settings >
//! Audio, RAISE BUFFER) and a RECORD buffer (AUTO: studio mode's record
//! size, `[studio] pipewire_quantum`, else the play buffer). While a track
//! is armed or a take records, the record buffer runs; else the play one.
//! The switch happens only while the transport stands still: arming
//! during playback switches at the stop, and a take never changes size.
//!
//! How it is applied: under PipeWire's JACK the client's own quantum
//! changes at once (`MultiOutput::set_buffer_frames`, no reopen). While
//! NIRUWM's studio mode is on it forces PipeWire's quantum
//! (`clock.force-quantum`), which wins over any client: NIRUDAW then asks
//! studio mode (`niructl studio buffer N --by nirudaw [--recording]`) so the
//! two never fight; studio mode restores its own size when NIRUDAW lets go
//! (at quit) and PipeWire's own when it turns off. Another program
//! recording through studio mode holds the buffer ("whoever records
//! wins"); the popover says who. ALSA (no PipeWire) keeps the size the
//! device opened with: a play buffer change opens it again, the record
//! buffer applies only under JACK.
use super::*;
use std::sync::mpsc;

/// Which of the device's two sizes the engine wants now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BufWant {
    /// The play buffer, frames.
    Play(u32),
    /// The record buffer: frames, or 0 for AUTO (studio mode's record size).
    Record(u32),
}

impl BufWant {
    /// The frames NIRUDAW can set by itself (AUTO without studio mode is
    /// the play size `play`).
    fn frames(self, play: u32) -> u32 {
        match self {
            BufWant::Play(f) => f,
            BufWant::Record(0) => play,
            BufWant::Record(f) => f,
        }
    }

    /// 1.17 rate: the same words, for FIX RATE.
    pub(super) fn studio_args_pub(self) -> Vec<String> {
        self.studio_args()
    }

    /// `niructl studio buffer` words for it.
    fn studio_args(self) -> Vec<String> {
        let mut v = vec!["studio".to_string(), "buffer".to_string()];
        match self {
            BufWant::Play(f) => v.push(f.to_string()),
            BufWant::Record(0) => v.push("record".into()),
            BufWant::Record(f) => v.push(f.to_string()),
        }
        v.extend(["--by".into(), "nirudaw".into()]);
        if matches!(self, BufWant::Record(_)) {
            v.push("--recording".into());
        }
        v
    }
}

/// What asking studio mode gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum StudioAnswer {
    /// Studio mode forces this many frames now, for us.
    Set(u32),
    /// Studio mode is off (or niructl is not there): NIRUDAW's own request.
    Off,
    /// Another program holds it: (frames, its words).
    Held(u32, String),
}

/// Reads `niructl studio buffer` output (`buffer N` on the first line) and
/// its error text.
pub(super) fn studio_answer(ok: bool, out: &str, err: &str) -> StudioAnswer {
    let frames = |t: &str| {
        t.lines()
            .find_map(|l| l.trim().strip_prefix("buffer "))
            .and_then(|n| n.trim().parse::<u32>().ok())
    };
    if ok {
        return match frames(out) {
            Some(f) if f > 0 => StudioAnswer::Set(f),
            _ => StudioAnswer::Off,
        };
    }
    if let Some(pos) = err.find("held: ") {
        let words = err[pos + 6..]
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let n = words
            .split_whitespace()
            .find_map(|w| w.parse::<u32>().ok())
            .unwrap_or(0);
        return StudioAnswer::Held(n, words);
    }
    StudioAnswer::Off
}

/// Ask studio mode (blocking; run off the engine loop).
fn ask_studio(args: &[String]) -> StudioAnswer {
    if std::env::var_os("NIRUDAW_NO_STUDIO").is_some() || std::env::var_os("DISPLAY").is_none() {
        return StudioAnswer::Off;
    }
    let mut cmd = std::process::Command::new("niructl");
    // 1.16.2: this engine is the holder; NIRUWM 0.59.1 ends the hold
    // when it is gone (killed before it let go). Older NIRUWM ignores it.
    cmd.args(args)
        .env("NIRUX_BUFFER_PID", std::process::id().to_string())
        // 1.17 rate: the project's rate; NIRUWM 0.60 forces PipeWire's
        // rate to it while NIRUDAW holds the buffer (older ones ignore it).
        .env(
            super::rate_engine::RATE_ENV,
            super::rate_engine::want().to_string(),
        )
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let Ok(child) = cmd.spawn() else {
        return StudioAnswer::Off;
    };
    match child.wait_with_output() {
        Ok(o) => studio_answer(
            o.status.success(),
            &String::from_utf8_lossy(&o.stdout),
            &String::from_utf8_lossy(&o.stderr),
        ),
        Err(_) => StudioAnswer::Off,
    }
}

/// 1.17 rate: `ask_studio` for FIX RATE.
pub(super) fn ask_studio_pub(args: &[String]) -> StudioAnswer {
    ask_studio(args)
}

/// 1.16.2 quit fix: give studio mode its size back at once, waiting at
/// most a second (a quit watchdog's last act).
pub(crate) fn release_studio_now() {
    let args: Vec<String> = ["studio", "buffer", "release", "--by", "nirudaw"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (tx, rx) = mpsc::channel();
    if std::thread::Builder::new()
        .name("nirudaw-buffer".into())
        .spawn(move || {
            let _ = tx.send(ask_studio(&args));
        })
        .is_ok()
    {
        let _ = rx.recv_timeout(Duration::from_secs(1));
    }
}

/// The engine's buffer state.
#[derive(Default)]
pub(super) struct BufCtl {
    /// What was last applied (and studio mode's answer to it).
    pub applied: Option<(BufWant, StudioAnswer)>,
    /// The frames the device should run at after the last apply.
    pub expect: u32,
    /// A request out to studio mode.
    pending: Option<(BufWant, mpsc::Receiver<StudioAnswer>)>,
    /// Studio mode took one of our requests: let go at the end.
    pub via_studio: bool,
    /// When the running size last differed from `expect` (stopped).
    pub off_since: Option<Instant>,
    /// Applies again after a mismatch (studio mode turning on after us).
    pub retries: u32,
    pub last_try: Option<Instant>,
    /// What the popover says about the buffer ("" when all is as chosen).
    pub note: String,
}

impl Engine {
    /// The device's play buffer (as it opened, or chosen since).
    pub(super) fn play_buffer(&self) -> u32 {
        self.audio
            .profile
            .as_ref()
            .map(|p| p.buffer)
            .filter(|b| *b > 0)
            .unwrap_or(256)
    }

    /// The device's record buffer (0: AUTO).
    pub(super) fn rec_buffer(&self) -> u32 {
        let Some(d) = self.audio.device.as_ref() else {
            return 0;
        };
        self.profiles
            .chosen_rec_buffer(devices::backend_name(d.backend), &d.name)
            .unwrap_or(0)
    }

    /// The size the engine wants now: record while a track is armed or
    /// a take records.
    pub(super) fn buffer_want(&self) -> BufWant {
        let armed = self.rec.is_some() || self.project.tracks.iter().any(|t| t.arm);
        if armed {
            BufWant::Record(self.rec_buffer())
        } else {
            BufWant::Play(self.play_buffer())
        }
    }

    /// A device opened: its buffer is applied again from scratch.
    pub(super) fn buffer_reset(&mut self) {
        self.buf.applied = None;
        self.buf.expect = 0;
        self.buf.off_since = None;
        self.buf.retries = 0;
        self.buf.note.clear();
    }

    /// Called from the engine loop: apply the wanted size when it changed
    /// and the transport stands still; take studio mode's answer.
    pub(super) fn buffer_tick(&mut self) {
        if self.audio.out.is_none() {
            return;
        }
        // An answer from studio mode.
        if let Some((want, rx)) = self.buf.pending.take() {
            match rx.try_recv() {
                Ok(a) => self.buffer_answer(want, a),
                Err(mpsc::TryRecvError::Empty) => {
                    self.buf.pending = Some((want, rx));
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.buffer_answer(want, StudioAnswer::Off)
                }
            }
        }
        let want = self.buffer_want();
        let applied = self.buf.applied.as_ref().map(|a| a.0);
        let running = self
            .audio
            .out
            .as_ref()
            .map(|o| o.buffer_frames())
            .unwrap_or(0);
        if applied != Some(want) {
            if self.moving() {
                // Never during playback or a take: at the stop.
                let f = want.frames(self.play_buffer());
                if running != f && f > 0 {
                    self.buf.note = format!("The buffer changes to {f} when you stop");
                }
                return;
            }
            self.buffer_apply(want);
            return;
        }
        // Applied: does the device run at it? Studio mode may have come
        // on after us (it forces its own size), or someone else forced one.
        if self.moving() || self.buf.expect == 0 {
            self.buf.off_since = None;
            return;
        }
        if running == self.buf.expect || running == 0 {
            self.buf.off_since = None;
            self.buf.retries = 0;
            return;
        }
        let since = *self.buf.off_since.get_or_insert_with(Instant::now);
        let held = matches!(self.buf.applied, Some((_, StudioAnswer::Held(..))));
        if since.elapsed() > Duration::from_secs(2)
            && self.buf.retries < 3
            && !held
            && self
                .buf
                .last_try
                .is_none_or(|t| t.elapsed() > Duration::from_secs(5))
        {
            self.buf.retries += 1;
            self.buffer_apply(want);
        } else if self.buf.retries >= 3 && !held {
            self.buf.note = format!(
                "Runs at {running}, not {}: another program forces PipeWire's buffer (pw-metadata -n settings shows clock.force-quantum)",
                self.buf.expect
            );
        }
    }

    /// Ask for `want`: studio mode first (it decides while it is on),
    /// in a thread; the answer comes back to `buffer_tick`.
    fn buffer_apply(&mut self, want: BufWant) {
        self.buf.last_try = Some(Instant::now());
        // ALSA direct, the null device: studio mode's PipeWire buffer does
        // not reach them, and their buffer is the one they were opened
        // with (a PLAY change opens them again through OpenDevice).
        if !self.audio.out.as_ref().is_some_and(|o| o.live_buffer()) {
            self.buffer_answer(want, StudioAnswer::Off);
            return;
        }
        let args = want.studio_args();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("nirudaw-buffer".into())
            .spawn(move || {
                let _ = tx.send(ask_studio(&args));
            });
        match spawned {
            Ok(_) => self.buf.pending = Some((want, rx)),
            Err(_) => self.buffer_answer(want, StudioAnswer::Off),
        }
    }

    /// Before a take starts: a size change still on its way lands first
    /// (at most half a second), so the take keeps one size.
    pub(super) fn buffer_settle(&mut self) {
        let want = self.buffer_want();
        if self.buf.pending.is_none() && self.buf.applied.as_ref().map(|a| a.0) != Some(want) {
            self.buffer_apply(want);
        }
        if let Some((want, rx)) = self.buf.pending.take() {
            let a = rx
                .recv_timeout(Duration::from_millis(500))
                .unwrap_or(StudioAnswer::Off);
            self.buffer_answer(want, a);
            // The graph takes the new quantum within a cycle or two.
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn buffer_answer(&mut self, want: BufWant, a: StudioAnswer) {
        let play = self.play_buffer();
        let own = want.frames(play);
        let mut note = String::new();
        let expect = match &a {
            StudioAnswer::Set(f) => {
                self.buf.via_studio = true;
                // Our own node asks for the same, so it stays when studio
                // mode turns off.
                if let Some(o) = self.audio.out.as_ref() {
                    let _ = o.set_buffer_frames(*f);
                }
                *f
            }
            StudioAnswer::Held(f, words) => {
                note = format!("Held: {words}");
                *f
            }
            StudioAnswer::Off => {
                let live = self.audio.out.as_ref().is_some_and(|o| o.live_buffer());
                match self.audio.out.as_ref().map(|o| o.set_buffer_frames(own)) {
                    Some(Ok(true)) => own,
                    _ if live => own,
                    _ => {
                        // Not live (ALSA direct): it keeps the buffer it was
                        // opened with; never opened again from here, so a
                        // device change, a loopback test or a take is never
                        // interrupted.
                        if matches!(want, BufWant::Record(f) if f > 0 && f != play) {
                            note = "The RECORD buffer needs JACK (PipeWire); this device keeps its buffer".into();
                        }
                        self.audio
                            .out
                            .as_ref()
                            .map(|o| o.buffer_frames())
                            .unwrap_or(own)
                    }
                }
            }
        };
        self.buf.applied = Some((want, a));
        self.buf.expect = expect;
        self.buf.off_since = None;
        self.buf.note = note;
        self.last_status_at = Instant::now() - Duration::from_secs(1);
    }

    /// Quitting: studio mode gets its own size back (`release`), so the
    /// next program finds what it had before NIRUDAW.
    pub(super) fn buffer_release(&mut self) {
        if !self.buf.via_studio {
            return;
        }
        self.buf.via_studio = false;
        let args: Vec<String> = ["studio", "buffer", "release", "--by", "nirudaw"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("nirudaw-buffer".into())
            .spawn(move || {
                let _ = tx.send(ask_studio(&args));
            })
            .is_ok()
        {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }

    /// An OpenDevice that only changes the play buffer of the device in
    /// use, which can change while it runs.
    pub(super) fn live_buffer_choice(&self, c: &DeviceChoice) -> bool {
        c.buffer.is_some()
            && c.rate.is_none()
            && c.input.is_none()
            && self.audio.device.as_ref().is_some_and(|d| d.id == c.id)
            && self.audio.out.as_ref().is_some_and(|o| o.live_buffer())
    }

    /// The device's PLAY buffer is `buffer` from now on (kept for it).
    pub(super) fn set_play_buffer(&mut self, buffer: u32) {
        if let Some(p) = self.audio.profile.as_mut() {
            p.buffer = buffer;
        }
        self.remember_profile();
        self.keep_buffer(buffer);
        self.buf.applied = None;
        self.buf.retries = 0;
        let rec = self.rec_buffer();
        let when = if self.moving() { " when you stop" } else { "" };
        let rec_words = if rec == 0 {
            "RECORD AUTO".to_string()
        } else {
            format!("RECORD {rec}")
        };
        self.message(
            &format!(
                "PLAY buffer {buffer} for this device{when} ({rec_words} while a track is armed)"
            ),
            false,
        );
    }

    /// The device's RECORD buffer (0: AUTO), kept for it.
    pub(super) fn set_rec_buffer(&mut self, buffer: u32) {
        let Some(d) = self.audio.device.clone() else {
            self.message("no audio device open", true);
            return;
        };
        let buffer = if buffer == 0 || REC_BUFFERS.contains(&buffer) {
            buffer
        } else {
            0
        };
        self.profiles
            .choose_rec_buffer(devices::backend_name(d.backend), &d.name, buffer);
        if let Err(e) = self.profiles.save() {
            self.message(&format!("devices.json: {e}"), true);
        }
        self.buf.applied = None;
        self.buf.retries = 0;
        let words = if buffer == 0 {
            "AUTO (studio mode's record size, else the PLAY buffer)".to_string()
        } else {
            buffer.to_string()
        };
        self.message(
            &format!("RECORD buffer {words} for this device, while a track is armed"),
            false,
        );
        self.last_status_at = Instant::now() - Duration::from_secs(1);
    }

    /// The popover's BUFFER line: what runs, the two sizes, who decides.
    pub(super) fn buffer_line(&self, running: u32, rate: u32) -> String {
        if self.audio.out.is_none() || running == 0 {
            return String::new();
        }
        let ms = |f: u32| f as f32 * 1000.0 / rate.max(1) as f32;
        let play = self.play_buffer();
        let rec = self.rec_buffer();
        let rec_words = if rec == 0 {
            match &self.buf.applied {
                Some((BufWant::Record(0), StudioAnswer::Set(f))) => {
                    format!("AUTO ({f}, studio mode)")
                }
                _ => "AUTO".into(),
            }
        } else {
            rec.to_string()
        };
        let who = match &self.buf.applied {
            Some((BufWant::Record(_), _)) => "recording size",
            Some((BufWant::Play(_), _)) => "play size",
            None => "as opened",
        };
        let studio =
            if self.buf.via_studio && matches!(self.buf.applied, Some((_, StudioAnswer::Set(_)))) {
                ", set through studio mode"
            } else {
                ""
            };
        format!(
            "Buffer {running} ({:.1} ms), {who}{studio}  ·  PLAY {play}  ·  RECORD {rec_words}",
            ms(running)
        )
    }
}

/// The record buffer sizes Settings > Audio offers (0: AUTO).
pub const REC_BUFFERS: [u32; 5] = [0, 64, 128, 256, 512];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_answers_are_read() {
        assert_eq!(
            studio_answer(true, "buffer 128\nforced: 128 frames\n", ""),
            StudioAnswer::Set(128)
        );
        assert_eq!(
            studio_answer(
                false,
                "",
                "niructl: studio mode is off: the DAW's own buffer applies\n"
            ),
            StudioAnswer::Off
        );
        assert_eq!(
            studio_answer(
                false,
                "",
                "niructl: held: the buffer stays at 128 frames while REAPER records\n"
            ),
            StudioAnswer::Held(
                128,
                "the buffer stays at 128 frames while REAPER records".into()
            )
        );
        assert_eq!(studio_answer(true, "garbage", ""), StudioAnswer::Off);
    }

    #[test]
    fn wants_map_to_studio_words() {
        assert_eq!(
            BufWant::Record(0).studio_args(),
            [
                "studio",
                "buffer",
                "record",
                "--by",
                "nirudaw",
                "--recording"
            ]
        );
        assert_eq!(
            BufWant::Play(256).studio_args(),
            ["studio", "buffer", "256", "--by", "nirudaw"]
        );
        assert_eq!(
            BufWant::Record(0).frames(256),
            256,
            "AUTO alone: the play size"
        );
        assert_eq!(BufWant::Record(128).frames(256), 128);
    }
}
