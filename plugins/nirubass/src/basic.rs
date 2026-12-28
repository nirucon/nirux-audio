//! A simple built-in performer: good enough to play MIDI on the strings.
//! Each note goes to the string that keeps the hand where it is (open
//! strings welcome), overlapping notes within a fourth on one string are
//! played legato (hammer-on up, pull-off down, a slide with the
//! portamento pedal, CC 65, a glide on the fretless), note offs release,
//! the sustain pedal holds, the mod wheel adds palm mute and pitch bend
//! bends the sounding strings. Notes outside the bass's range move by
//! octaves into it. Humanize varies the touch a little (seeded, so a
//! render repeats).
use crate::perform::*;
use niruaudio::plugin::{Note, NoteKind};

#[derive(Clone, Copy, Debug, Default)]
struct OnString {
    key: u8,
    held: bool,
    sustained: bool,
}

pub struct BasicPerformer {
    cfg: PlayConfig,
    strings: [Option<OnString>; MAX_STRINGS],
    hand: f32,
    sustain: bool,
    portamento: bool,
    mod_wheel: f32,
    bend: f32,
    rng: u32,
    alt: bool,
}

impl Default for BasicPerformer {
    fn default() -> Self {
        BasicPerformer {
            cfg: PlayConfig::default(),
            strings: [None; MAX_STRINGS],
            hand: 3.0,
            sustain: false,
            portamento: false,
            mod_wheel: 0.0,
            bend: 0.0,
            rng: 0x1234_5678,
            alt: false,
        }
    }
}

impl BasicPerformer {
    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as i32) as f32 / 2147483648.0
    }

    /// The string and fret for `key`.
    fn place(&self, key: u8) -> Option<(usize, u8)> {
        let l = self.cfg.layout;
        let (lo, hi) = l.range();
        let mut k = key as i32;
        while k < lo as i32 {
            k += 12;
        }
        while k > hi as i32 {
            k -= 12;
        }
        let mut best: Option<(f32, usize, u8)> = None;
        for s in 0..l.strings {
            let open = l.open_key(s) as i32;
            let fret = k - open;
            if !(0..=FRETS as i32).contains(&fret) {
                continue;
            }
            let mut cost = (fret as f32 - self.hand).abs();
            if fret == 0 {
                cost -= 1.5;
            }
            if fret > 12 {
                cost += 0.5 * (fret - 12) as f32;
            }
            if matches!(self.strings[s], Some(o) if o.held) {
                cost += 50.0;
            }
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, s, fret as u8));
            }
        }
        best.map(|b| (b.1, b.2))
    }

    fn note_on(&mut self, offset: u32, key: u8, velocity: f32, sink: &mut dyn EventSink) {
        let Some((s, fret)) = self.place(key) else {
            return;
        };
        let l = self.cfg.layout;
        // Legato: another note held on this string, close by.
        if let Some(o) = self.strings[s] {
            let from = o.key as i32 - l.open_key(s) as i32;
            let step = fret as i32 - from;
            if o.held && step != 0 && step.abs() <= 5 && from >= 0 {
                let kind = if self.cfg.fretless || self.portamento {
                    LegatoKind::Slide {
                        ms: 35.0 + 18.0 * step.abs() as f32,
                    }
                } else if step > 0 {
                    LegatoKind::Hammer
                } else {
                    LegatoKind::Pull
                };
                sink.event(
                    offset,
                    StringEvent::Legato {
                        string: s as u8,
                        to_semitone: fret,
                        kind,
                    },
                );
                self.strings[s] = Some(OnString {
                    key: l.open_key(s) + fret,
                    held: true,
                    sustained: false,
                });
                self.hand = fret as f32;
                return;
            }
        }
        let h = self.cfg.humanize;
        // Alternating fingers (or down and up strokes) land a little apart.
        self.alt = !self.alt;
        let side = if self.alt { 1.0 } else { -1.0 };
        let position =
            (self.cfg.position * (1.0 + h * (0.08 * side + 0.06 * self.rand()))).clamp(0.02, 0.48);
        let velocity = (velocity * (1.0 + h * 0.08 * self.rand())).clamp(0.0, 1.0);
        let palm_mute = (self.cfg.palm_mute + self.mod_wheel).min(1.0);
        sink.bend(offset, s as u8, self.bend);
        sink.event(
            offset,
            StringEvent::Pluck {
                string: s as u8,
                semitone: fret,
                velocity,
                position,
                style: self.cfg.style,
                palm_mute,
            },
        );
        self.strings[s] = Some(OnString {
            key: l.open_key(s) + fret,
            held: true,
            sustained: false,
        });
        if fret > 0 {
            self.hand += (fret as f32 - self.hand) * 0.7;
        }
    }

    fn note_off(&mut self, offset: u32, key: u8, sink: &mut dyn EventSink) {
        let l = self.cfg.layout;
        for s in 0..l.strings {
            let Some(mut o) = self.strings[s] else {
                continue;
            };
            // The key as placed (a note moved by octaves keeps its string).
            let placed = self.place_key(key);
            if o.key != key && Some(o.key) != placed {
                continue;
            }
            if self.sustain {
                o.held = false;
                o.sustained = true;
                self.strings[s] = Some(o);
            } else {
                sink.event(offset, StringEvent::Release { string: s as u8 });
                self.strings[s] = None;
            }
        }
    }

    fn place_key(&self, key: u8) -> Option<u8> {
        self.place(key)
            .map(|(s, f)| self.cfg.layout.open_key(s) + f)
    }
}

impl Performer for BasicPerformer {
    fn reset(&mut self) {
        let cfg = self.cfg;
        *self = BasicPerformer::default();
        self.cfg = cfg;
    }

    fn configure(&mut self, config: &PlayConfig) {
        if config.layout != self.cfg.layout {
            self.strings = [None; MAX_STRINGS];
        }
        self.cfg = *config;
    }

    fn midi(&mut self, note: &Note, sink: &mut dyn EventSink) {
        let at = note.offset;
        match note.kind {
            NoteKind::On { key, velocity } => self.note_on(at, key, velocity, sink),
            NoteKind::Off { key, .. } => self.note_off(at, key, sink),
            NoteKind::Choke { key } => {
                if let Some((s, _)) = self.place(key) {
                    sink.event(
                        at,
                        StringEvent::Mute {
                            string: s as u8,
                            ms: 5.0,
                        },
                    );
                    self.strings[s] = None;
                }
            }
            NoteKind::Bend(b) => {
                self.bend = b * self.cfg.bend_range;
                for s in 0..self.cfg.layout.strings {
                    if self.strings[s].is_some() {
                        sink.bend(at, s as u8, self.bend);
                    }
                }
            }
            NoteKind::Cc(64, v) => {
                self.sustain = v >= 0.5;
                if !self.sustain {
                    for s in 0..MAX_STRINGS {
                        if matches!(self.strings[s], Some(o) if o.sustained) {
                            sink.event(at, StringEvent::Release { string: s as u8 });
                            self.strings[s] = None;
                        }
                    }
                }
            }
            NoteKind::Cc(65, v) => self.portamento = v >= 0.5,
            NoteKind::Cc(1, v) => self.mod_wheel = v,
            NoteKind::AllOff { sound } => {
                sink.all_off(at, sound);
                self.strings = [None; MAX_STRINGS];
                self.sustain = false;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Rec(Vec<(u32, StringEvent)>);
    impl EventSink for Rec {
        fn event(&mut self, offset: u32, event: StringEvent) {
            self.0.push((offset, event));
        }
    }

    fn on(key: u8) -> Note {
        Note {
            offset: 0,
            kind: NoteKind::On { key, velocity: 0.8 },
            channel: 0,
        }
    }

    fn off(key: u8) -> Note {
        Note {
            offset: 0,
            kind: NoteKind::Off { key, velocity: 0.0 },
            channel: 0,
        }
    }

    #[test]
    fn open_f_sharp_on_the_low_string_and_legato_up() {
        let mut p = BasicPerformer::default();
        p.configure(&PlayConfig {
            layout: Layout::new(Tuning::FSharp, 4),
            ..Default::default()
        });
        let mut r = Rec::default();
        p.midi(&on(18), &mut r);
        assert!(matches!(
            r.0[0].1,
            StringEvent::Pluck {
                string: 0,
                semitone: 0,
                ..
            }
        ));
        // G0 while F#0 is held: a hammer-on.
        p.midi(&on(19), &mut r);
        assert!(matches!(
            r.0[1].1,
            StringEvent::Legato {
                string: 0,
                to_semitone: 1,
                kind: LegatoKind::Hammer
            }
        ));
        p.midi(&off(18), &mut r);
        assert_eq!(r.0.len(), 2, "the old key's off does nothing");
        p.midi(&off(19), &mut r);
        assert!(matches!(r.0[2].1, StringEvent::Release { string: 0 }));
        // Below the range: an octave up.
        p.midi(&on(10), &mut r);
        assert!(matches!(
            r.0[3].1,
            StringEvent::Pluck {
                string: 1,
                semitone: 3,
                ..
            } | StringEvent::Pluck {
                string: 0,
                semitone: 4,
                ..
            }
        ));
    }

    #[test]
    fn the_sustain_pedal_holds_the_release() {
        let mut p = BasicPerformer::default();
        p.configure(&PlayConfig::default());
        let mut r = Rec::default();
        p.midi(
            &Note {
                offset: 0,
                kind: NoteKind::Cc(64, 1.0),
                channel: 0,
            },
            &mut r,
        );
        p.midi(&on(40), &mut r);
        p.midi(&off(40), &mut r);
        assert_eq!(r.0.len(), 1);
        p.midi(
            &Note {
                offset: 7,
                kind: NoteKind::Cc(64, 0.0),
                channel: 0,
            },
            &mut r,
        );
        assert!(matches!(r.0[1], (7, StringEvent::Release { .. })));
    }
}
