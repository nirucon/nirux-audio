//! A fixed delay line (NIRUNAM's, shared).

/// A fixed delay (allocated once, set to any length up to its size).
#[derive(Clone, Debug)]
pub struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    pub fn new(max: usize) -> Delay {
        Delay {
            buf: vec![0.0; max + 1],
            pos: 0,
        }
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
    }

    pub fn run(&mut self, d: usize, x: &mut [f32]) {
        if d == 0 {
            return;
        }
        let n = self.buf.len();
        let d = d.min(n - 1);
        for v in x.iter_mut() {
            self.buf[self.pos] = *v;
            *v = self.buf[(self.pos + n - d) % n];
            self.pos = (self.pos + 1) % n;
        }
    }
}
