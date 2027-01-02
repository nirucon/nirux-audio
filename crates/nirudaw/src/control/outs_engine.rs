//! 1.6.1 outs in the engine: the monitor controls go to the audio thread,
//! the cue and speaker places to the device and its profile.
use super::*;
use crate::engine::monitor::MonitorCmd;
use crate::outs::{MonitorState, OutputsChange, OutputsInfo};

impl Engine {
    /// The device's outs (the defaults without a profile).
    fn device_outs(&self) -> crate::outs::DeviceOuts {
        self.audio
            .profile
            .as_ref()
            .map(|p| p.outs.clone())
            .unwrap_or_default()
    }

    /// The monitor controls to the audio thread (after a device opens and
    /// after any change).
    pub(super) fn send_monitor(&mut self) {
        let outs = self.device_outs();
        let m = self.monitor;
        self.host.send(Cmd::Monitor(MonitorCmd {
            mono: m.mono,
            dim: m.dim,
            mute: m.mute,
            phone: m.phone,
            speaker: m.speaker.min(2),
            dim_gain: crate::model::db_to_gain(outs.dim_db),
            trims: outs.trims(),
            listen: m.listen,
            xover: outs.xover,
        }));
    }

    /// A device just opened: its speaker set, the rest of the session's
    /// controls as they were.
    pub(super) fn monitor_opened(&mut self) {
        self.monitor.speaker = self.device_outs().speaker.min(2);
        self.send_monitor();
        let info = self.outputs_info();
        self.broadcast(&FromEngine::Outputs { info });
    }

    pub(super) fn set_monitor(&mut self, s: MonitorState) {
        let mut s = s;
        s.speaker = s.speaker.min(2);
        let spk = s.speaker != self.monitor.speaker;
        self.monitor = s;
        if spk {
            if let Some(p) = self.audio.profile.as_mut() {
                p.outs.speaker = s.speaker;
            }
            self.remember_profile();
            let has = s.speaker == 0
                || self
                    .device_outs()
                    .speaker(s.speaker as usize)
                    .pair
                    .is_some();
            if !has {
                let n = self.device_outs().speaker(s.speaker as usize).name;
                self.message(
                    &format!("{n} has no outputs yet: choose them in Settings > Device > OUTPUTS"),
                    true,
                );
            }
        }
        self.send_monitor();
    }

    pub(super) fn outputs_info(&self) -> OutputsInfo {
        OutputsInfo {
            outputs: self
                .audio
                .out
                .as_ref()
                .map(|o| o.outputs().len() as u32)
                .unwrap_or(2),
            aux: self.audio.out.as_ref().is_some_and(|o| o.has_aux()),
            cue: self.audio.profile.as_ref().and_then(|p| p.cue),
            outs: self.device_outs(),
        }
    }

    pub(super) fn set_outputs(&mut self, c: OutputsChange) {
        let Some(p) = self.audio.profile.as_mut() else {
            self.message("No device is open", true);
            return;
        };
        let moved = p.outs.change(&c);
        let aux = p.outs.aux();
        if let Some(k) = moved {
            let ok = self
                .audio
                .out
                .as_ref()
                .is_some_and(|o| o.set_aux(k, aux[k]));
            if !ok && aux[k].is_some() {
                self.message(
                    "This device cannot play more than the main and cue outputs (JACK can)",
                    true,
                );
            }
        }
        self.remember_profile();
        self.send_monitor();
        let info = self.outputs_info();
        self.broadcast(&FromEngine::Outputs { info });
    }
}
