//! The arpeggiator: held keys in, notes out on their sample. Steps follow
//! the song position while the host plays (step k sits k steps from the
//! song start) and run free at the tempo otherwise, starting on the key.

pub const MAX_KEYS: usize = 16;

pub const UP: usize = 1;
pub const DOWN: usize = 2;
pub const UP_DOWN: usize = 3;
pub const RANDOM: usize = 4;
pub const ORDER: usize = 5;

/// What the arpeggiator wants the voices to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArpEvent {
    On(u8, f32),
    Off(u8),
}

#[derive(Clone, Debug)]
pub struct Arp {
    /// Keys in the order they came.
    keys: [u8; MAX_KEYS],
    count: usize,
    /// Physically held keys (latch keeps `keys` after they go up).
    down: [bool; 128],
    down_count: usize,
    pub velocity: f32,
    /// The note sounding and the sample (absolute) its gate ends.
    pub sounding: Option<u8>,
    gate_end: u64,
    /// The sample (absolute) of the next free-running step.
    next_free: u64,
    /// The step counter of the run.
    step: u64,
    last_idx: usize,
    rng: u32,
    /// A run is waiting for its first step.
    pub running: bool,
    /// The sample the run's first step played.
    first_at: u64,
    /// A key joined the first step late: play it again with the chord.
    pub replay: bool,
}

impl Default for Arp {
    fn default() -> Self {
        Self::new()
    }
}

impl Arp {
    pub fn new() -> Self {
        Arp {
            keys: [0; MAX_KEYS],
            count: 0,
            down: [false; 128],
            down_count: 0,
            velocity: 0.8,
            sounding: None,
            gate_end: 0,
            next_free: 0,
            step: 0,
            last_idx: usize::MAX,
            rng: 0x9E37_79B9,
            running: false,
            first_at: 0,
            replay: false,
        }
    }

    pub fn held(&self) -> &[u8] {
        &self.keys[..self.count]
    }

    pub fn reset(&mut self) {
        let v = self.velocity;
        *self = Arp::new();
        self.velocity = v;
    }

    /// A key goes down at absolute sample `now`. Returns true when this
    /// starts a new run (no keys were held). The keys of a chord seldom
    /// arrive on one sample: a key within `window` samples of the first
    /// step makes it play again with the whole chord.
    pub fn press(&mut self, key: u8, vel: f32, latch: bool, now: u64, window: u64) -> bool {
        let k = key as usize & 127;
        if !self.down[k] {
            self.down[k] = true;
            self.down_count += 1;
        }
        self.velocity = vel;
        // A latched chord is replaced by the first key after all went up.
        if latch && self.down_count == 1 {
            self.count = 0;
        }
        let fresh = self.count == 0;
        if !self.keys[..self.count].contains(&key) && self.count < MAX_KEYS {
            self.keys[self.count] = key;
            self.count += 1;
        }
        if fresh {
            self.step = 0;
            self.last_idx = usize::MAX;
            self.next_free = now;
            self.running = true;
        } else if self.step == 1 && now.saturating_sub(self.first_at) <= window {
            self.step = 0;
            self.last_idx = usize::MAX;
            self.replay = true;
        }
        fresh
    }

    pub fn release(&mut self, key: u8, latch: bool) {
        let k = key as usize & 127;
        if self.down[k] {
            self.down[k] = false;
            self.down_count = self.down_count.saturating_sub(1);
        }
        if !latch {
            self.remove(key);
        }
    }

    fn remove(&mut self, key: u8) {
        if let Some(i) = self.keys[..self.count].iter().position(|&x| x == key) {
            self.keys.copy_within(i + 1..self.count, i);
            self.count -= 1;
        }
        if self.count == 0 {
            self.running = false;
        }
    }

    /// Latch turned off: forget the keys no longer down.
    pub fn unlatch(&mut self) {
        let mut i = 0;
        while i < self.count {
            let k = self.keys[i];
            if !self.down[k as usize & 127] {
                self.remove(k);
            } else {
                i += 1;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The note of step `step` (mode, octaves).
    fn pick(&mut self, mode: usize, octaves: usize) -> u8 {
        let n = self.count.max(1);
        let mut sorted = [0u8; MAX_KEYS];
        sorted[..self.count].copy_from_slice(&self.keys[..self.count]);
        if mode != ORDER {
            sorted[..self.count].sort_unstable();
        }
        let m = n * octaves.max(1);
        let s = self.step as usize;
        let idx = match mode {
            DOWN => m - 1 - s % m,
            UP_DOWN => {
                if m <= 1 {
                    0
                } else {
                    let p = s % (2 * m - 2);
                    if p < m {
                        p
                    } else {
                        2 * m - 2 - p
                    }
                }
            }
            RANDOM => {
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 17;
                self.rng ^= self.rng << 5;
                let mut i = self.rng as usize % m;
                if m > 1 && i == self.last_idx {
                    i = (i + 1 + (self.rng as usize >> 8) % (m - 1)) % m;
                }
                i
            }
            _ => s % m,
        };
        self.last_idx = idx;
        let key = sorted[idx % n] as usize + 12 * (idx / n);
        key.min(127) as u8
    }

    /// Play the step due now: end the old note, start the new one. `step_len`
    /// in samples, `gate` 0.05..1.
    pub fn fire(
        &mut self,
        now: u64,
        mode: usize,
        octaves: usize,
        gate: f32,
        step_len: f64,
        out: &mut impl FnMut(ArpEvent),
    ) {
        if self.count == 0 {
            if let Some(k) = self.sounding.take() {
                out(ArpEvent::Off(k));
            }
            return;
        }
        let key = self.pick(mode, octaves);
        if self.step == 0 && !self.replay {
            self.first_at = now;
        }
        self.step += 1;
        let old = self.sounding.take();
        // On first, then off: at a gate of 100 % the notes join (legato).
        if old != Some(key) || gate < 0.999 {
            out(ArpEvent::On(key, self.velocity));
        }
        if let Some(k) = old {
            if k != key {
                out(ArpEvent::Off(k));
            }
        }
        self.sounding = Some(key);
        self.gate_end = if gate >= 0.999 {
            u64::MAX
        } else {
            now + ((step_len * gate as f64) as u64).max(1)
        };
        if !self.replay {
            self.next_free = now + step_len.max(1.0) as u64;
        }
        self.replay = false;
    }

    /// The absolute sample the gate of the sounding note ends.
    pub fn gate_end(&self) -> Option<u64> {
        self.sounding.map(|_| self.gate_end)
    }

    /// Keep the gate end of a replayed first step.
    pub fn set_gate_end(&mut self, end: Option<u64>) {
        if let (Some(e), Some(_)) = (end, self.sounding) {
            self.gate_end = e;
        }
    }

    pub fn end_gate(&mut self, out: &mut impl FnMut(ArpEvent)) {
        if let Some(k) = self.sounding.take() {
            out(ArpEvent::Off(k));
        }
    }

    pub fn next_free(&self) -> u64 {
        self.next_free
    }
}
