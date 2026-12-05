//! Listening through a codec: a region of the master rendered offline,
//! encoded and decoded with the real encoder (lame, ffmpeg), aligned
//! sample for sample with the master, with its true peak after decoding
//! and how far the codec's difference lies below the master.
//!
//! Without an encoder the band an encoder keeps is imitated (the old
//! band-limit preview), and the result says it is an approximation and
//! what to install.
//!
//! Nothing here touches the audio thread: the app runs it on a thread of
//! its own and hands the result to the player.
use crate::chain::{Chain, PreviewSettings, Profile, TrackTone};
use crate::codec::{self, Codec, Tools};
use crate::offline::{self, Level};
use crate::params::PREVIEW_CODEC;

/// Seconds rendered before the region so the compressors and the limiter
/// have settled when it starts.
pub const PREROLL: f64 = 4.0;
/// Edge fades of a clip (seconds), so a loop of it does not click.
pub const EDGE: f64 = 0.01;

/// A region of the master and the same through a codec.
#[derive(Clone, Debug, Default)]
pub struct Audition {
    /// What was asked for, and what was heard (the real codec, or the
    /// band-limit approximation when `approx` is set).
    pub codec: Option<Codec>,
    pub approx: bool,
    /// Why it is an approximation (the tool to install), or the tool used.
    pub note: String,
    pub master_l: Vec<f32>,
    pub master_r: Vec<f32>,
    pub coded_l: Vec<f32>,
    pub coded_r: Vec<f32>,
    /// True peaks (dBTP) of the master region and after decoding.
    pub tp_master: f32,
    pub tp_coded: f32,
    /// The codec's difference (coded minus master) against the master,
    /// as an RMS ratio in dB (very negative: nothing audible lost).
    pub diff_db: f32,
}

/// The master of `[from, to)` frames of a track's mix (`l`, `r` at
/// `rate`), rendered with `PREROLL` seconds before it that are dropped.
pub fn render_region(
    values: &[f32],
    tone: &TrackTone,
    l: &[f32],
    r: &[f32],
    rate: u32,
    level: Level,
    from: usize,
    to: usize,
) -> (Vec<f32>, Vec<f32>) {
    let n = l.len().min(r.len());
    let to = to.min(n);
    let from = from.min(to);
    let pre = (PREROLL * rate as f64) as usize;
    let a = from.saturating_sub(pre);
    let (ml, mr, _) = offline::render_track(
        values,
        Profile::Master,
        tone,
        &l[a..to],
        &r[a..to],
        rate,
        level,
    );
    let skip = from - a;
    (ml[skip..].to_vec(), mr[skip..].to_vec())
}

/// Short fades at both ends, the same on every clip.
pub fn edge_fades(x: &mut [f32], rate: u32) {
    let n = x.len();
    let k = ((EDGE * rate as f64) as usize).min(n / 2);
    for i in 0..k {
        let g = (i as f32 + 0.5) / k as f32;
        x[i] *= g;
        x[n - 1 - i] *= g;
    }
}

/// The band-limit approximation of a codec (the chain's codec preview).
pub fn approximate(l: &[f32], r: &[f32], rate: u32) -> (Vec<f32>, Vec<f32>) {
    let mut chain = Chain::new(rate as f32);
    let p = PreviewSettings {
        mode: PREVIEW_CODEC,
        stream_gain_db: 0.0,
        shaped: false,
        curve: 0,
    };
    // Half a second of silence first: the preview's fade is in by then.
    let mut zl = vec![0.0f32; rate as usize / 2];
    let mut zr = zl.clone();
    chain.process_preview(&p, &mut zl, &mut zr);
    let (mut a, mut b) = (l.to_vec(), r.to_vec());
    chain.process_preview(&p, &mut a, &mut b);
    (a, b)
}

fn rms(x: &[f32], y: &[f32]) -> f64 {
    let n = (x.len() + y.len()).max(1) as f64;
    (x.iter()
        .chain(y)
        .map(|v| *v as f64 * *v as f64)
        .sum::<f64>()
        / n)
        .sqrt()
}

/// Encode and decode the master region (`l`, `r`, edge fades already
/// applied) through `codec` with `tools`; without an encoder for it, the
/// approximation, saying so.
pub fn audition(l: Vec<f32>, r: Vec<f32>, rate: u32, codec: Codec, tools: Tools) -> Audition {
    let (coded, approx, note) = match codec::roundtrip_with(&l, &r, rate, codec, tools) {
        Ok(x) => (x, false, String::new()),
        Err(why) => (
            approximate(&l, &r, rate),
            true,
            format!("an approximation (the band an encoder keeps): {why}"),
        ),
    };
    let (cl, cr) = coded;
    let dl: Vec<f32> = cl.iter().zip(&l).map(|(a, b)| a - b).collect();
    let dr: Vec<f32> = cr.iter().zip(&r).map(|(a, b)| a - b).collect();
    let m = rms(&l, &r);
    let d = rms(&dl, &dr);
    let diff_db = if m > 0.0 && d > 0.0 {
        (20.0 * (d / m).log10()) as f32
    } else {
        -150.0
    };
    Audition {
        codec: Some(codec),
        approx,
        note,
        tp_master: crate::truepeak::true_peak_db(&l, &r),
        tp_coded: crate::truepeak::true_peak_db(&cl, &cr),
        diff_db,
        master_l: l,
        master_r: r,
        coded_l: cl,
        coded_r: cr,
    }
}

/// A region to listen to: the loop or selection when there is one (at
/// most `max` seconds of it), else `len` seconds around the playhead
/// (starting a fifth of it before), kept inside the track `[0, track)`.
/// All in seconds from the track's start.
pub fn region(
    track: f64,
    playhead: f64,
    selection: Option<(f64, f64)>,
    len: f64,
    max: f64,
) -> (f64, f64) {
    let track = track.max(0.0);
    if let Some((a, b)) = selection {
        let a = a.clamp(0.0, track);
        let b = b.clamp(a, track).min(a + max);
        if b - a >= 1.0 {
            return (a, b);
        }
    }
    let len = len.min(track);
    let a = (playhead - len * 0.2).clamp(0.0, (track - len).max(0.0));
    (a, a + len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, rate: u32, hz: f32, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * amp)
            .collect()
    }

    #[test]
    fn regions_stay_in_the_track() {
        assert_eq!(region(200.0, 50.0, None, 25.0, 30.0), (45.0, 70.0));
        assert_eq!(region(200.0, 1.0, None, 25.0, 30.0), (0.0, 25.0));
        assert_eq!(region(200.0, 199.0, None, 25.0, 30.0), (175.0, 200.0));
        assert_eq!(region(10.0, 5.0, None, 25.0, 30.0), (0.0, 10.0));
        // A selection, cut to the longest region.
        assert_eq!(
            region(200.0, 0.0, Some((20.0, 35.0)), 25.0, 30.0),
            (20.0, 35.0)
        );
        assert_eq!(
            region(200.0, 0.0, Some((20.0, 90.0)), 25.0, 30.0),
            (20.0, 50.0)
        );
        // Too short a selection: around the playhead.
        assert_eq!(
            region(200.0, 50.0, Some((20.0, 20.5)), 25.0, 30.0),
            (45.0, 70.0)
        );
    }

    #[test]
    fn without_tools_it_is_an_approximation_that_says_so() {
        let rate = 48000;
        let n = rate as usize * 2;
        let l = tone(n, rate, 440.0, 0.3);
        let mut hi = tone(n, rate, 19_000.0, 0.3);
        for (h, a) in hi.iter_mut().zip(&l) {
            *h += a;
        }
        let a = audition(hi.clone(), hi.clone(), rate, Codec::Mp3Cbr128, Tools::NONE);
        assert!(a.approx);
        assert!(
            a.note.contains("approximation") && a.note.contains("install"),
            "{}",
            a.note
        );
        assert_eq!(a.coded_l.len(), n);
        // Something changed (the filter also shifts the phase, so the
        // difference is not small), the length is kept.
        assert!(a.diff_db > -40.0 && a.diff_db.is_finite(), "{}", a.diff_db);
        assert!(a.tp_coded.is_finite());
    }

    #[test]
    fn a_real_codec_is_aligned_with_the_master() {
        let rate = 48000;
        let tools = Tools::detect();
        // Music-like (not periodic, so the lag is unambiguous).
        let (l, r) = crate::presets::test_mix(rate as f32, 3.0);
        let n = l.len();
        for c in Codec::LISTEN {
            if tools.missing(c, rate).is_some() {
                eprintln!("note: no encoder for {}", c.name());
                continue;
            }
            let a = audition(l.clone(), r.clone(), rate, c, tools);
            assert!(!a.approx, "{}", a.note);
            assert_eq!(a.coded_l.len(), n);
            // Sample aligned: no lag left between them, and the
            // difference well below the signal.
            let mid: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
            let cmid: Vec<f32> = a
                .coded_l
                .iter()
                .zip(&a.coded_r)
                .map(|(a, b)| a + b)
                .collect();
            assert_eq!(codec::find_lag(&mid, &cmid), 0, "{}", c.name());
            // Opus and 128 kbit/s MP3 change the waveform more (band
            // replication, a lower cut-off) without being out of time.
            let max = match c {
                Codec::Mp3Cbr128 | Codec::Opus160 => -10.0,
                _ => -18.0,
            };
            assert!(a.diff_db < max, "{}: {}", c.name(), a.diff_db);
            assert!(
                (a.tp_coded - a.tp_master).abs() < 3.0,
                "{}: {} {}",
                c.name(),
                a.tp_coded,
                a.tp_master
            );
        }
    }

    #[test]
    fn regions_render_like_the_whole_track() {
        let rate = 48000;
        let (l, r) = crate::presets::test_mix(rate as f32, 12.0);
        let v = crate::params::defaults();
        let level = Level::Fixed {
            auto_in: 0.0,
            drive: 3.0,
        };
        let (wl, _, _) = offline::render_track(
            &v,
            Profile::Master,
            &TrackTone::default(),
            &l,
            &r,
            rate,
            level,
        );
        let (from, to) = (rate as usize * 6, rate as usize * 9);
        let (ml, mr) = render_region(&v, &TrackTone::default(), &l, &r, rate, level, from, to);
        assert_eq!((ml.len(), mr.len()), (to - from, to - from));
        // After the pre-roll the region matches the whole render closely.
        let d: Vec<f32> = ml.iter().zip(&wl[from..to]).map(|(a, b)| a - b).collect();
        let e = 20.0 * (rms(&d, &[]) / rms(&wl[from..to], &[])).log10();
        assert!(e < -30.0, "{e}");
        let mut x = vec![1.0f32; 4800];
        edge_fades(&mut x, rate);
        assert!(x[0] < 0.01 && x[4799] < 0.01 && x[2400] == 1.0);
    }
}
