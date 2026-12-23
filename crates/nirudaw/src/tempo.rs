//! The tempo and meter map: beats (quarter notes) to samples and back,
//! bars and beats for the ruler and the grid. Tempo is constant between
//! points, or a ramp: a point with `ramp` glides linearly (in beats) to
//! the next point's tempo. In free time the map is a fixed 60 BPM in 4/4, so a
//! beat is a second.
use crate::model::{MeterPoint, TempoPoint, Time, TimeMode};

#[derive(Clone, Debug, PartialEq)]
struct Seg {
    beat: f64,
    bpm: f64,
    /// Samples at `beat`.
    sample: f64,
    /// BPM change per beat (0: a steady tempo until the next point).
    k: f64,
}

impl Seg {
    /// The tempo `db` beats into the segment.
    fn bpm_after(&self, db: f64) -> f64 {
        (self.bpm + self.k * db).max(1.0)
    }

    /// Samples from the segment's start to `db` beats into it.
    fn samples_for(&self, db: f64, rate: f64) -> f64 {
        if self.k.abs() < 1e-12 {
            db * 60.0 / self.bpm * rate
        } else {
            // dt = 60 / (b0 + k x) dx  =>  t = 60 / k ln((b0 + k db) / b0)
            60.0 / self.k * (self.bpm_after(db) / self.bpm).ln() * rate
        }
    }

    /// Beats from the segment's start after `ds` samples.
    fn beats_for(&self, ds: f64, rate: f64) -> f64 {
        let t = ds / rate;
        if self.k.abs() < 1e-12 {
            t * self.bpm / 60.0
        } else {
            self.bpm * ((self.k * t / 60.0).exp() - 1.0) / self.k
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Bar {
    beat: f64,
    /// The bar number (0-based) at `beat`.
    bar: i64,
    num: u32,
    den: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TempoMap {
    pub rate: f64,
    segs: Vec<Seg>,
    bars: Vec<Bar>,
    pub free: bool,
}

impl TempoMap {
    pub fn new(time: &Time, rate: u32) -> TempoMap {
        let rate = rate.max(1) as f64;
        let free = time.mode == TimeMode::Free;
        let mut tempo: Vec<TempoPoint> = if free {
            vec![TempoPoint {
                beat: 0.0,
                bpm: 60.0,
                ramp: false,
            }]
        } else {
            time.tempo
                .iter()
                .filter(|p| p.bpm.is_finite() && p.beat.is_finite())
                .map(|p| TempoPoint {
                    beat: p.beat.max(0.0),
                    bpm: p.bpm.clamp(10.0, 400.0),
                    ramp: p.ramp,
                })
                .collect()
        };
        tempo.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        if tempo.first().is_none_or(|p| p.beat > 0.0) {
            let bpm = tempo.first().map(|p| p.bpm).unwrap_or(120.0);
            tempo.insert(
                0,
                TempoPoint {
                    beat: 0.0,
                    bpm,
                    ramp: false,
                },
            );
        }
        // One point per beat (the later wins).
        let mut pts: Vec<TempoPoint> = Vec::with_capacity(tempo.len());
        for p in tempo {
            match pts.last_mut() {
                Some(l) if (l.beat - p.beat).abs() < 1e-9 => *l = p,
                _ => pts.push(p),
            }
        }
        let mut segs: Vec<Seg> = Vec::with_capacity(pts.len());
        for (i, p) in pts.iter().enumerate() {
            let k = match pts.get(i + 1) {
                Some(n) if p.ramp && n.beat > p.beat + 1e-9 => (n.bpm - p.bpm) / (n.beat - p.beat),
                _ => 0.0,
            };
            let sample = match segs.last() {
                None => 0.0,
                Some(s) => s.sample + s.samples_for(p.beat - s.beat, rate),
            };
            segs.push(Seg {
                beat: p.beat,
                bpm: p.bpm,
                sample,
                k,
            });
        }
        let mut meter: Vec<MeterPoint> = if free {
            vec![MeterPoint {
                beat: 0.0,
                num: 4,
                den: 4,
            }]
        } else {
            time.meter
                .iter()
                .filter(|m| (1..=64).contains(&m.num) && matches!(m.den, 1 | 2 | 4 | 8 | 16 | 32))
                .copied()
                .collect()
        };
        meter.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        if meter.first().is_none_or(|m| m.beat > 0.0) {
            meter.insert(
                0,
                MeterPoint {
                    beat: 0.0,
                    num: 4,
                    den: 4,
                },
            );
        }
        let mut bars: Vec<Bar> = Vec::new();
        for m in meter {
            let (beat, bar) = match bars.last() {
                None => (0.0, 0),
                Some(b) => {
                    // A change lands on the next bar line at or after its beat.
                    let len = b.num as f64 * 4.0 / b.den as f64;
                    let n = ((m.beat - b.beat) / len - 1e-9).ceil().max(0.0);
                    (b.beat + n * len, b.bar + n as i64)
                }
            };
            if let Some(last) = bars.last_mut() {
                if (last.beat - beat).abs() < 1e-9 {
                    last.num = m.num;
                    last.den = m.den;
                    continue;
                }
            }
            bars.push(Bar {
                beat,
                bar,
                num: m.num,
                den: m.den,
            });
        }
        TempoMap {
            rate,
            segs,
            bars,
            free,
        }
    }

    fn seg_at_beat(&self, beat: f64) -> &Seg {
        let i = self.segs.partition_point(|s| s.beat <= beat);
        &self.segs[i.saturating_sub(1)]
    }

    fn seg_at_sample(&self, sample: f64) -> &Seg {
        let i = self.segs.partition_point(|s| s.sample <= sample);
        &self.segs[i.saturating_sub(1)]
    }

    pub fn beat_to_sample(&self, beat: f64) -> f64 {
        let s = self.seg_at_beat(beat);
        if beat < s.beat {
            // Before the start: the first tempo goes on.
            return s.sample + (beat - s.beat) * 60.0 / s.bpm * self.rate;
        }
        s.sample + s.samples_for(beat - s.beat, self.rate)
    }

    pub fn sample_to_beat(&self, sample: f64) -> f64 {
        let s = self.seg_at_sample(sample);
        if sample < s.sample {
            return s.beat + (sample - s.sample) / self.rate * s.bpm / 60.0;
        }
        s.beat + s.beats_for(sample - s.sample, self.rate)
    }

    pub fn beat_to_secs(&self, beat: f64) -> f64 {
        self.beat_to_sample(beat) / self.rate
    }

    pub fn secs_to_beat(&self, secs: f64) -> f64 {
        self.sample_to_beat(secs * self.rate)
    }

    pub fn bpm_at(&self, beat: f64) -> f64 {
        let s = self.seg_at_beat(beat);
        s.bpm_after((beat - s.beat).max(0.0))
    }

    /// Whether the tempo glides somewhere (a ramp).
    pub fn ramps(&self) -> bool {
        self.segs.iter().any(|s| s.k != 0.0)
    }

    /// Whether the tempo is gliding at `beat` (inside a ramp).
    pub fn ramping_at(&self, beat: f64) -> bool {
        self.seg_at_beat(beat).k != 0.0
    }

    /// Samples per beat at `beat`.
    pub fn samples_per_beat(&self, beat: f64) -> f64 {
        60.0 / self.bpm_at(beat) * self.rate
    }

    /// The next tempo change after `beat`, if any.
    pub fn next_tempo_change(&self, beat: f64) -> Option<f64> {
        self.segs.iter().map(|s| s.beat).find(|&b| b > beat + 1e-9)
    }

    fn bar_seg(&self, beat: f64) -> &Bar {
        let i = self.bars.partition_point(|b| b.beat <= beat);
        &self.bars[i.saturating_sub(1)]
    }

    /// The meter (numerator, denominator) at `beat`.
    pub fn meter_at(&self, beat: f64) -> (u32, u32) {
        let b = self.bar_seg(beat);
        (b.num, b.den)
    }

    /// A bar's length in beats at `beat`.
    pub fn bar_len(&self, beat: f64) -> f64 {
        let b = self.bar_seg(beat);
        b.num as f64 * 4.0 / b.den as f64
    }

    /// The bar's own beat length (one count of the meter, e.g. an eighth
    /// in 6/8) in quarter notes.
    pub fn count_len(&self, beat: f64) -> f64 {
        4.0 / self.bar_seg(beat).den as f64
    }

    /// (bar 0-based, count in the bar 0-based, fraction of the count).
    pub fn bar_of(&self, beat: f64) -> (i64, u32, f64) {
        let b = self.bar_seg(beat.max(0.0));
        let len = b.num as f64 * 4.0 / b.den as f64;
        let count = 4.0 / b.den as f64;
        let rel = beat.max(0.0) - b.beat;
        let n = (rel / len + 1e-9).floor();
        let in_bar = (rel - n * len).max(0.0);
        let c = (in_bar / count + 1e-9).floor();
        let frac = ((in_bar - c * count) / count).clamp(0.0, 1.0);
        (b.bar + n as i64, (c as u32).min(b.num - 1), frac)
    }

    /// The beat where bar `bar` (0-based) starts.
    pub fn bar_start(&self, bar: i64) -> f64 {
        let i = self.bars.partition_point(|b| b.bar <= bar);
        let b = &self.bars[i.saturating_sub(1)];
        let len = b.num as f64 * 4.0 / b.den as f64;
        b.beat + (bar - b.bar) as f64 * len
    }

    /// The first bar line at or after `beat`.
    pub fn next_bar_line(&self, beat: f64) -> f64 {
        let (bar, c, f) = self.bar_of(beat);
        let start = self.bar_start(bar);
        if c == 0 && f < 1e-9 && (start - beat).abs() < 1e-9 {
            beat
        } else {
            self.bar_start(bar + 1)
        }
    }

    /// The position as the LCD shows it: "12.3.240" (bars and counts from
    /// 1, ticks of 960 per count), or "1:02.345" in free time.
    pub fn format(&self, beat: f64) -> String {
        if self.free {
            return format_secs(self.beat_to_secs(beat));
        }
        let (bar, c, f) = self.bar_of(beat);
        format!("{}.{}.{:03}", bar + 1, c + 1, (f * 960.0).floor() as u32)
    }
}

pub fn format_secs(s: f64) -> String {
    let neg = s < 0.0;
    let ms = (s.abs() * 1000.0).round() as u64;
    format!(
        "{}{}:{:02}.{:03}",
        if neg { "-" } else { "" },
        ms / 60_000,
        (ms / 1000) % 60,
        ms % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(tempo: &[(f64, f64)], meter: &[(f64, u32, u32)]) -> Time {
        Time {
            mode: TimeMode::Bars,
            tempo: tempo
                .iter()
                .map(|&(beat, bpm)| TempoPoint {
                    beat,
                    bpm,
                    ramp: false,
                })
                .collect(),
            meter: meter
                .iter()
                .map(|&(beat, num, den)| MeterPoint { beat, num, den })
                .collect(),
        }
    }

    #[test]
    fn tempo_changes_add_up() {
        let tm = TempoMap::new(&time(&[(0.0, 120.0), (8.0, 60.0)], &[]), 48000);
        assert_eq!(tm.beat_to_sample(8.0), 8.0 * 24000.0);
        assert_eq!(tm.beat_to_sample(10.0), 8.0 * 24000.0 + 2.0 * 48000.0);
        for b in [0.0, 1.5, 7.99, 8.0, 9.3, 100.0] {
            let s = tm.beat_to_sample(b);
            assert!((tm.sample_to_beat(s) - b).abs() < 1e-9, "{b}");
        }
        assert_eq!(tm.next_tempo_change(2.0), Some(8.0));
        assert_eq!(tm.next_tempo_change(8.0), None);
    }

    #[test]
    fn meters_make_bars() {
        let tm = TempoMap::new(&time(&[(0.0, 120.0)], &[(0.0, 4, 4), (8.0, 6, 8)]), 48000);
        assert_eq!(tm.bar_of(0.0), (0, 0, 0.0));
        assert_eq!(tm.bar_of(4.0).0, 1);
        // 6/8 from bar 2 (beat 8): a bar is 3 quarter notes.
        assert_eq!(tm.bar_of(8.0), (2, 0, 0.0));
        assert_eq!(tm.bar_of(11.0), (3, 0, 0.0));
        assert_eq!(tm.bar_of(11.5), (3, 1, 0.0));
        assert_eq!(tm.bar_start(3), 11.0);
        assert_eq!(tm.next_bar_line(9.0), 11.0);
        assert_eq!(tm.next_bar_line(11.0), 11.0);
        assert_eq!(tm.format(11.75), "4.2.480");
        // A change off a bar line moves to the next one.
        let tm = TempoMap::new(&time(&[(0.0, 120.0)], &[(0.0, 4, 4), (5.0, 3, 4)]), 48000);
        assert_eq!(tm.bar_start(2), 8.0);
        assert_eq!(tm.bar_len(8.5), 3.0);
    }

    #[test]
    fn a_ramp_glides_and_maps_both_ways() {
        let mut t = time(&[(0.0, 60.0), (4.0, 120.0), (8.0, 120.0)], &[]);
        t.tempo[0].ramp = true;
        let tm = TempoMap::new(&t, 48000);
        assert!(tm.ramps());
        assert!((tm.bpm_at(2.0) - 90.0).abs() < 1e-9);
        assert!((tm.bpm_at(4.0) - 120.0).abs() < 1e-9);
        // 60 -> 120 over 4 beats: t = 60/15 * ln 2 seconds.
        let want = 4.0 * std::f64::consts::LN_2 * 48000.0;
        assert!((tm.beat_to_sample(4.0) - want).abs() < 1e-6);
        // Faster than 60 BPM all the way, slower than 120.
        assert!(tm.beat_to_sample(4.0) < 4.0 * 48000.0);
        assert!(tm.beat_to_sample(4.0) > 2.0 * 48000.0);
        // Then steady 120 (half a second per beat).
        assert!((tm.beat_to_sample(6.0) - want - 48000.0).abs() < 1e-6);
        for b in [0.0, 0.5, 1.7, 3.99, 4.0, 5.2, 9.0] {
            let s = tm.beat_to_sample(b);
            assert!((tm.sample_to_beat(s) - b).abs() < 1e-9, "{b}");
        }
        // A ramp on the last point has nothing to glide to.
        let mut t = time(&[(0.0, 100.0)], &[]);
        t.tempo[0].ramp = true;
        let tm = TempoMap::new(&t, 48000);
        assert!(!tm.ramps());
        assert_eq!(tm.bpm_at(50.0), 100.0);
    }

    /// Bar numbers across several meter changes (1.5.0): each change
    /// starts a bar, counts are the meter's own, the LCD reads them.
    #[test]
    fn bars_count_on_across_meter_changes() {
        // 4/4 bars 1-2, 3/4 bars 3-5 (from beat 8), 7/8 from bar 6 (beat
        // 17), 6/8 from beat 31 (bar 10), one written off a bar line.
        let tm = TempoMap::new(
            &time(
                &[(0.0, 120.0), (17.0, 90.0)],
                &[(0.0, 4, 4), (8.0, 3, 4), (17.0, 7, 8), (30.0, 6, 8)],
            ),
            48000,
        );
        let bars: Vec<f64> = (0..12).map(|b| tm.bar_start(b)).collect();
        assert_eq!(
            bars,
            vec![0.0, 4.0, 8.0, 11.0, 14.0, 17.0, 20.5, 24.0, 27.5, 31.0, 34.0, 37.0]
        );
        for (i, &b) in bars.iter().enumerate() {
            assert_eq!(tm.bar_of(b), (i as i64, 0, 0.0), "bar {}", i + 1);
            if i > 0 {
                assert_eq!(tm.next_bar_line(b - 0.25), b, "bar {}", i + 1);
            }
        }
        assert_eq!(tm.meter_at(16.9), (3, 4));
        assert_eq!(tm.meter_at(17.0), (7, 8));
        assert_eq!(tm.count_len(18.0), 0.5);
        // The 7th eighth of bar 6, and bar 10's second count.
        assert_eq!(tm.bar_of(20.0), (5, 6, 0.0));
        assert_eq!(tm.format(20.0), "6.7.000");
        assert_eq!(tm.format(32.5), "10.4.000");
        // The tempo change at bar 6 is a jump: 90 BPM from there.
        assert_eq!(tm.bpm_at(16.99), 120.0);
        assert_eq!(tm.bpm_at(17.0), 90.0);
        assert!(!tm.ramping_at(17.0));
        assert_eq!(tm.beat_to_sample(20.5), 17.0 * 24000.0 + 3.5 * 32000.0);
    }

    #[test]
    fn free_time_is_seconds() {
        let mut t = time(&[(0.0, 133.0)], &[]);
        t.mode = TimeMode::Free;
        let tm = TempoMap::new(&t, 44100);
        assert_eq!(tm.beat_to_secs(90.5), 90.5);
        assert_eq!(tm.format(62.25), "1:02.250");
    }
}
