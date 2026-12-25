//! KEEP DI (1.5.1): the dry input of a track that plays through an amp.
//!
//! A NIRUDAW recording always writes what came in, before the track's
//! effects: the amp (NIRUNAM or any other effect) plays live on the take,
//! so it can be swapped at any time and REAMP sends the take out as the
//! DI. The one recording that is not dry is Live recording, which writes
//! every track's output after its effects and fader (the mix as it was
//! played). There a track whose effects change its sound also gets its
//! dry input in a second file, `NN-NAME-DI.wav`, started and stopped on
//! the same block as the output so the two stay sample for sample in
//! line. KEEP DI in the track menu turns that off for a track.

use crate::model::{Slot, Track, TrackKind};

/// Plugins that leave the sound as it is (a tuner, a utility for gain and
/// pan, the reference A/B): they alone do not make a track "through an
/// amp".
const LEAVES_THE_SOUND: [&str; 3] = ["nirutuner", "niruutil", "niruref"];

/// Amp simulations: the effect the DI exists for (named in messages and
/// chosen by SWAP AMP first).
const AMPS: [&str; 2] = ["nirunam", "nirurig"];

/// Whether slot `s` changes the sound (on, and not a tuner or utility).
pub fn colours(s: &Slot) -> bool {
    !s.bypass && !LEAVES_THE_SOUND.contains(&s.plugin.as_str())
}

/// Whether an audio track plays its input through effects that change it.
/// A reamp track (1.5.0) records an amp's return, never a DI: it has none
/// to keep (1.5.1 integ).
pub fn through_effects(t: &Track) -> bool {
    t.kind == TrackKind::Audio && t.x.reamp.is_none() && t.fx.iter().any(colours)
}

/// Whether a Live recording writes `t`'s dry input next to its output: an
/// audio track (no input chosen is input 1, as the engine plays it) with
/// effects that change the sound, KEEP DI on (the default), not frozen.
pub fn keeps_di(t: &Track) -> bool {
    through_effects(t) && !t.x.no_di && t.frozen.is_none()
}

/// The device inputs an audio track records (none chosen: input 1).
pub fn inputs(t: &Track) -> Vec<u16> {
    if t.input.audio.is_empty() {
        vec![0]
    } else {
        t.input.audio.clone()
    }
}

/// The slot SWAP AMP opens: the first amp simulation that is on, else
/// the first effect that changes the sound.
pub fn amp_slot(t: &Track) -> Option<&Slot> {
    t.fx.iter()
        .find(|s| !s.bypass && AMPS.contains(&s.plugin.as_str()))
        .or_else(|| t.fx.iter().find(|s| colours(s)))
}

/// The DI file's name in a Live take folder, next to the output's
/// `NN-NAME.wav` (`index` counts from 0).
pub fn di_name(index: usize, folder: &str) -> String {
    format!("{:02}-{folder}-DI.wav", index + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(fx: &[(&str, bool)]) -> Track {
        let mut t = Track::new(1, "GTR", TrackKind::Audio);
        t.input.audio = vec![0];
        t.fx = fx
            .iter()
            .enumerate()
            .map(|(i, (plugin, bypass))| Slot {
                id: 100 + i as u32,
                plugin: plugin.to_string(),
                state: String::new(),
                bypass: *bypass,
            })
            .collect();
        t
    }

    #[test]
    fn an_amp_or_any_colouring_effect_keeps_the_di() {
        assert!(keeps_di(&track(&[("nirunam", false)])));
        assert!(keeps_di(&track(&[("nirucomp", false)])));
        assert!(keeps_di(&track(&[
            ("nirutuner", false),
            ("nirudist", false)
        ])));
    }

    #[test]
    fn a_tuner_a_utility_or_a_bypassed_amp_do_not() {
        assert!(!keeps_di(&track(&[])));
        assert!(!keeps_di(&track(&[
            ("nirutuner", false),
            ("niruutil", false)
        ])));
        assert!(!keeps_di(&track(&[("nirunam", true)])));
    }

    #[test]
    fn keep_di_off_frozen_or_an_instrument_do_not() {
        let mut t = track(&[("nirunam", false)]);
        t.x.no_di = true;
        assert!(!keeps_di(&t));
        let mut t = track(&[("nirunam", false)]);
        t.input.audio.clear();
        assert!(keeps_di(&t), "no input chosen is input 1");
        assert_eq!(inputs(&t), vec![0]);
        t.frozen = Some(crate::model::Frozen {
            audio: 9,
            mute: false,
            bypass: Vec::new(),
        });
        assert!(!keeps_di(&t));
        let mut i = Track::new(2, "SYN", TrackKind::Instrument);
        i.fx = track(&[("nirunam", false)]).fx;
        i.input.audio = vec![0];
        assert!(!keeps_di(&i));
    }

    // 1.5.1 integ
    #[test]
    fn a_reamp_track_has_no_di_to_keep() {
        let mut t = track(&[("nirunam", false)]);
        t.x.reamp = Some(crate::model::Reamp { source: 1, out: 2 });
        assert!(!through_effects(&t) && !keeps_di(&t));
    }

    #[test]
    fn swap_amp_finds_the_amp_first() {
        let t = track(&[("nirucomp", false), ("nirunam", false)]);
        assert_eq!(amp_slot(&t).unwrap().plugin, "nirunam");
        let t = track(&[("nirunam", true), ("nirueq", false)]);
        assert_eq!(amp_slot(&t).unwrap().plugin, "nirueq");
        assert!(amp_slot(&track(&[("nirutuner", false)])).is_none());
        assert_eq!(di_name(2, "GTR"), "03-GTR-DI.wav");
    }

    #[test]
    fn keep_di_off_round_trips_and_old_tracks_stay_plain() {
        let t = track(&[("nirunam", false)]);
        assert!(
            t.x.is_plain(),
            "the default keeps the DI and writes nothing"
        );
        let mut t2 = t.clone();
        t2.x.no_di = true;
        let j = serde_json::to_string(&t2).unwrap();
        assert!(j.contains("\"no_di\":true"), "{j}");
        let back: Track = serde_json::from_str(&j).unwrap();
        assert!(back.x.no_di);
        let j = serde_json::to_string(&t).unwrap();
        assert!(!j.contains("no_di"), "{j}");
    }
}
