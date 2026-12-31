//! 1.11.0 proj in the engine: SAVE PROJECT AS TEMPLATE, a new project
//! from one of the user's project templates, and the CPU popover's RAISE
//! BUFFER with the buffer kept per device.
//!
//! The buffer is only NIRUDAW's own request: the device opens again with
//! it (under PipeWire's JACK that is `PIPEWIRE_LATENCY` for NIRUDAW's
//! client, `niruio::audio`); no system-wide PipeWire setting is touched.
use super::*;

/// Why the last xrun likely happened (`xrun_words` says it in words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum XrunKind {
    /// A block took (nearly) all its time.
    Dsp,
    /// 128 frames or less, the DSP well in time.
    ShortBlocks,
    /// Not the DSP: the system or the device was late.
    System,
    Bluetooth,
}

/// The kind of an xrun from the heaviest block's load (0..1), the block
/// size and the output (as `xrun_words`).
pub(super) fn xrun_kind(peak: f32, buffer: u32, bluetooth: bool) -> XrunKind {
    if bluetooth {
        XrunKind::Bluetooth
    } else if peak >= 0.9 {
        XrunKind::Dsp
    } else if buffer > 0 && buffer <= 128 {
        XrunKind::ShortBlocks
    } else {
        XrunKind::System
    }
}

/// The buffer to offer after xruns of `kind` at `buffer` frames: the
/// next size up when the device or the system was late (or the blocks
/// were short with the DSP in time). None for a DSP overload (freeze or
/// lighten the tracks first), Bluetooth (it drops out by itself), or at
/// 1024 already.
pub(super) fn buffer_advice(kind: XrunKind, buffer: u32) -> Option<u32> {
    match kind {
        XrunKind::System | XrunKind::ShortBlocks if buffer > 0 => devices::next_buffer(buffer),
        _ => None,
    }
}

impl Engine {
    /// Keep this project as project template `name`.
    pub(super) fn save_project_template(&mut self, name: &str, parts: bool) {
        self.flush_states();
        let t = crate::projtemplates::ProjectTemplate::of(&self.project, name, parts);
        match crate::projtemplates::save(&t) {
            Ok(_) => self.message(
                &format!(
                    "Project template {} kept ({}): PROJECT > NEW PROJECT, YOUR TEMPLATES",
                    t.name,
                    t.desc()
                ),
                false,
            ),
            Err(e) => self.message(&format!("Project template: {e}"), true),
        }
    }

    /// A new project `name` from the user's project template `template`.
    pub(super) fn new_from_template(&mut self, name: &str, template: &str) {
        let Some(t) = crate::projtemplates::find(template) else {
            self.message(&format!("no project template {template}"), true);
            return;
        };
        match project::create_from_template(name, &t) {
            Ok((dir, p)) => {
                self.set_project(p, dir);
                self.message(
                    &format!("New project {name} from template {}", t.name),
                    false,
                );
            }
            Err(e) => self.message(&e, true),
        }
    }

    /// The device and the buffer it was asked for are kept: the device
    /// opens with it from now on (by its stable name).
    pub(super) fn keep_buffer(&mut self, buffer: u32) {
        let Some(d) = self.audio.device.as_ref() else {
            return;
        };
        let backend = devices::backend_name(d.backend);
        self.profiles.choose_buffer(backend, &d.name, buffer);
        if let Err(e) = self.profiles.save() {
            self.message(&format!("devices.json: {e}"), true);
        }
    }

    /// RAISE BUFFER: the device in use opens again with `buffer` frames,
    /// kept for it; the xruns count from zero.
    pub(super) fn raise_buffer(&mut self, buffer: u32) {
        let Some(d) = self.audio.device.clone() else {
            self.message("no audio device open", true);
            return;
        };
        let buffer = buffer.clamp(devices::BUFFERS[0], 8192);
        // 1.16.1 buffer: under PipeWire the play buffer changes at once,
        // through studio mode when it is on.
        if self.audio.out.as_ref().is_some_and(|o| o.live_buffer()) {
            self.set_play_buffer(buffer);
            let raw = self.audio.out.as_ref().map(|o| o.xruns()).unwrap_or(0);
            self.perf.reset(raw);
            return;
        }
        self.open_audio(Some(DeviceChoice {
            id: d.id.clone(),
            rate: None,
            buffer: Some(buffer),
            input: None,
        }));
        self.remember_profile();
        self.keep_buffer(buffer);
        let raw = self.audio.out.as_ref().map(|o| o.xruns()).unwrap_or(0);
        self.perf.reset(raw);
        let m = self.device_list_msg(self.audio.device.iter().cloned().collect());
        self.broadcast(&m);
        let got = self.audio.out.as_ref().map(|o| o.buffer_frames());
        let text = raise_words(&d.name, buffer, got);
        self.message(&text, got.is_none());
        self.last_status_at = Instant::now() - Duration::from_secs(1);
    }
}

/// What RAISE BUFFER says: the size kept for the device, and when the
/// device runs smaller still (PipeWire keeps the smallest size its
/// programs ask for, and its JACK reads NIRUDAW's request when NIRUDAW
/// starts), that it applies at the next start.
pub(super) fn raise_words(device: &str, asked: u32, got: Option<u32>) -> String {
    match got {
        None => format!("{device} did not open again: Settings > Audio"),
        Some(g) if g >= asked => {
            format!("Buffer {g} for {device}, kept for this device (Settings > Audio changes it)")
        }
        Some(g) => format!(
            "Buffer {asked} kept for {device}; it runs at {g} now: another program asks for less, or it applies when NIRUDAW starts again"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_xruns_get_the_next_buffer_up_and_dsp_ones_do_not() {
        // The owner's dock: late at 256 with the DSP idle -> 512.
        let k = xrun_kind(0.31, 256, false);
        assert_eq!(k, XrunKind::System);
        assert_eq!(buffer_advice(k, 256), Some(512));
        assert_eq!(buffer_advice(k, 512), Some(1024));
        assert_eq!(buffer_advice(k, 1024), None, "nothing above 1024");
        assert_eq!(buffer_advice(k, 0), None, "no device");
        // A size between the steps goes to the next one.
        assert_eq!(buffer_advice(k, 300), Some(512));
        // Short blocks with the DSP in time: the next size too.
        let k = xrun_kind(0.4, 64, false);
        assert_eq!(k, XrunKind::ShortBlocks);
        assert_eq!(buffer_advice(k, 64), Some(128));
        // A DSP overload is not the device: no buffer advice.
        let k = xrun_kind(0.97, 256, false);
        assert_eq!(k, XrunKind::Dsp);
        assert_eq!(buffer_advice(k, 256), None);
        // Bluetooth drops out by itself.
        let k = xrun_kind(0.2, 256, true);
        assert_eq!(k, XrunKind::Bluetooth);
        assert_eq!(buffer_advice(k, 256), None);
        // The kind and the words agree.
        for (peak, buf, bt) in [(0.31, 256, false), (0.4, 64, false), (0.97, 256, false)] {
            let w = xrun_words(peak, buf, bt, None);
            let k = xrun_kind(peak, buf, bt);
            match k {
                XrunKind::System => assert!(w.starts_with("Not the DSP"), "{w}"),
                XrunKind::ShortBlocks => assert!(w.starts_with("Short blocks"), "{w}"),
                XrunKind::Dsp => assert!(w.starts_with("DSP overload"), "{w}"),
                XrunKind::Bluetooth => unreachable!(),
            }
        }
    }

    #[test]
    fn raise_words_say_when_the_device_runs_smaller() {
        let w = raise_words("Generic USB Audio", 512, Some(512));
        assert!(
            w.starts_with("Buffer 512 for Generic USB Audio, kept"),
            "{w}"
        );
        let w = raise_words("Generic USB Audio", 512, Some(256));
        assert!(
            w.contains("it runs at 256 now") && w.contains("starts again"),
            "{w}"
        );
        assert!(raise_words("X", 512, None).contains("did not open"));
    }
}
