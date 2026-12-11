//! Drums: NIRUBEAT's building blocks and step clock, and PULSE (NIRUDAMB's
//! rhythm channel) built on them.
//!
//! - `inst`: one synthesised drum hit (body, click, noise, modal bank,
//!   squares, events, sample playback); recipes tune it.
//! - `clock`: sample-accurate steps from the song position, with swing,
//!   humanize, probability and ratchets.
//! - `pulse`: PULSE's eight dark voices (ritual, industrial, noir).
//! - `pulse_fx`: PULSE's lo-fi and vintage drum bus.
//! - `kitfile`: the user samples of a NIRUBEAT kit, for importing.
pub mod clock;
pub mod inst;
pub mod kitfile;
pub mod pulse;
pub mod pulse_fx;

#[cfg(test)]
mod tests {
    //! PULSE as NIRUDAMB plays it: eight voices on a busy pattern through
    //! the whole bus, checked for allocations and timed.
    use super::clock::{Clock, Groove, Hit, StepHit};
    use super::pulse::{PulseHit, PulseVoice, PULSE_VARIANTS, PULSE_VOICES};
    use super::pulse_fx::{PulseFx, PulseFxParams};
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<u64> = const { Cell::new(0) };
    }

    struct Counting;

    // SAFETY: forwards to the system allocator; the counter is a
    // const-initialised thread-local Cell.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.dealloc(p, l)
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
            System.realloc(p, l, n)
        }
    }

    #[global_allocator]
    static A: Counting = Counting;

    fn allocs() -> u64 {
        COUNT.with(|c| c.get())
    }

    const SR: f32 = 48000.0;

    struct Rig {
        voices: Vec<PulseVoice>,
        fx: PulseFx,
        clock: Clock,
        hits: Vec<Hit>,
        mono: Vec<f32>,
    }

    impl Rig {
        fn new() -> Rig {
            Rig {
                voices: (0..PULSE_VOICES)
                    .map(|v| PulseVoice::new(SR, 11 + v as u32))
                    .collect(),
                fx: PulseFx::new(SR, 5),
                clock: Clock::new(),
                hits: vec![Hit::default(); 128],
                mono: vec![0.0; 4096],
            }
        }

        /// One block at `p0` quarter notes, 120 BPM; every voice on a busy
        /// sixteenth pattern (a hit on most steps, some ratchets).
        fn block(
            &mut self,
            p0: f64,
            l: &mut [f32],
            r: &mut [f32],
            fx: &PulseFxParams,
            every: bool,
        ) {
            let n = l.len();
            let dp = 2.0 / SR as f64;
            let g = Groove {
                step_beats: 0.25,
                swing: 0.2,
                humanize: 0.3,
                bpm: 120.0,
                steps: None,
                salt: 0,
            };
            let mut count = 0;
            self.clock.advance(p0, n, dp);
            self.clock.hits_in(
                p0,
                n,
                dp,
                &g,
                PULSE_VOICES,
                |v, k| {
                    let on = every || (k + v as i64) % 3 != 0;
                    on.then_some(StepHit {
                        velocity: if k % 4 == 0 { 1.0 } else { 0.6 },
                        ratchet: if k % 7 == 3 { 2 } else { 0 },
                        index: k.rem_euclid(16) as usize,
                        ..Default::default()
                    })
                },
                &mut self.hits,
                &mut count,
            );
            l.fill(0.0);
            r.fill(0.0);
            // Hits in time order cut the block; voices render between them.
            let mut order: [usize; 128] = [0; 128];
            for (i, o) in order.iter_mut().enumerate().take(count) {
                *o = i;
            }
            order[..count].sort_unstable_by_key(|&i| self.hits[i].offset);
            let mut at = 0;
            let mut hi = 0;
            while at < n {
                let next = if hi < count {
                    self.hits[order[hi]].offset
                } else {
                    n
                };
                if next > at {
                    for (v, voice) in self.voices.iter_mut().enumerate() {
                        let m = &mut self.mono[..next - at];
                        m.fill(0.0);
                        voice.render(m, &[]);
                        let pan = (v as f32 / 7.0) * 0.6 + 0.2;
                        for (j, s) in m.iter().enumerate() {
                            l[at + j] += s * (1.0 - pan) * 0.5;
                            r[at + j] += s * pan * 0.5;
                        }
                    }
                    at = next;
                }
                while hi < count && self.hits[order[hi]].offset <= at {
                    let h = self.hits[order[hi]];
                    self.voices[h.voice].trigger(
                        &PulseHit {
                            voice: h.voice,
                            variant: h.step % PULSE_VARIANTS,
                            tune: 0.0,
                            decay: 50.0,
                            tone: 0.5,
                            velocity: h.velocity,
                            seed: h.step as u32,
                            sample: false,
                        },
                        1.0,
                    );
                    hi += 1;
                }
            }
            self.fx.process(fx, p0, dp, l, r);
        }
    }

    fn full_fx() -> PulseFxParams {
        PulseFxParams {
            sat_kind: 0,
            sat: 0.5,
            bits: 1,
            rate: 2,
            wear: 0.6,
            pump: 0.5,
            crush: 0.3,
            cutoff: 0.8,
            reso: 0.3,
            sweep: 0.5,
            sweep_beats: 8.0,
            room: 0.4,
            soften: 0.4,
        }
    }

    #[test]
    fn a_busy_pattern_allocates_nothing_and_stays_sane() {
        let mut rig = Rig::new();
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        let fx = full_fx();
        rig.block(0.0, &mut l, &mut r, &fx, true);
        let before = allocs();
        let mut peak = 0.0f32;
        for b in 1..(8 * 48000 / 256) {
            let p0 = (b * 256) as f64 * 2.0 / SR as f64;
            rig.block(p0, &mut l, &mut r, &fx, b % 2 == 0);
            assert!(l.iter().chain(&r).all(|s| s.is_finite()));
            peak = l.iter().chain(&r).fold(peak, |a, s| a.max(s.abs()));
        }
        assert_eq!(allocs() - before, 0, "the drums allocated");
        assert!(peak > 0.05 && peak < 2.0, "{peak}");
    }

    #[test]
    fn cost_of_pulse() {
        let release = !cfg!(debug_assertions);
        let secs = if release { 6.0 } else { 1.0 };
        let blocks = (secs * SR / 256.0) as usize;
        let run = |fx: PulseFxParams, alone: Option<usize>| -> f64 {
            let mut best = f64::MAX;
            for _ in 0..3 {
                let mut rig = Rig::new();
                let mut l = vec![0.0f32; 256];
                let mut r = vec![0.0f32; 256];
                let slow = crate::cost::slowdown();
                let t = crate::cost::thread_cpu();
                for b in 0..blocks {
                    let p0 = (b * 256) as f64 * 2.0 / SR as f64;
                    rig.block(p0, &mut l, &mut r, &fx, true);
                    if let Some(v) = alone {
                        // One voice alone: the others are silenced at once.
                        for (k, voice) in rig.voices.iter_mut().enumerate() {
                            if k != v {
                                voice.reset();
                            }
                        }
                    }
                }
                let used = crate::cost::thread_cpu() - t;
                best = best.min(used / secs as f64 * 100.0 / slow);
            }
            best
        };
        let off = PulseFxParams {
            cutoff: 1.0,
            ..Default::default()
        };
        let dry = run(off, None);
        let full = run(full_fx(), None);
        eprintln!("PULSE: eight voices on every sixteenth, bus off: {dry:.2} % of a core");
        eprintln!("PULSE: the same through the whole bus: {full:.2} % of a core");
        for v in 0..PULSE_VOICES {
            let c = run(off, Some(v));
            eprintln!("  {:12} alone: {c:.2} %", super::pulse::PULSE_NAMES[v]);
        }
        if release {
            assert!(full < 12.0, "{full}");
        }
    }
}
