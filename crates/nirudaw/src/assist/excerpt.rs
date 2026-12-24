//! ASSIST audio excerpts (1.6.0): a short piece of the mix, rendered in
//! memory (nothing is written) and encoded as a small WAV, for models
//! that take audio. It is made only when the user approves it for one
//! request, and the "what will be sent" preview shows its size.
use crate::model::Project;
use crate::tempo::TempoMap;
use std::path::Path;

/// The longest excerpt (seconds).
pub const EXCERPT_MAX_S: f64 = 15.0;

/// The excerpt's sample rate: enough for a model to hear the balance,
/// small enough to send (about 88 KB a second, stereo 16-bit).
pub const EXCERPT_RATE: u32 = 22050;

/// A rendered excerpt: the WAV file's bytes and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Excerpt {
    pub wav: Vec<u8>,
    pub seconds: f32,
    pub from_beat: f64,
    pub to_beat: f64,
}

/// The range an excerpt covers: `from..to` when given, else the loop
/// when it is on, else the song from its start; at most
/// `EXCERPT_MAX_S` from its start, and never past the song's end.
pub fn range(p: &Project, from: Option<f64>, to: Option<f64>) -> (f64, f64) {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let end = p.end_beat(&tm).max(0.0);
    let (a, b) = match (from, to) {
        (Some(a), Some(b)) => (a.min(b), a.max(b)),
        (Some(a), None) => (a, end),
        (None, Some(b)) => (0.0, b),
        (None, None) if p.looping.on && p.looping.end > p.looping.start => {
            (p.looping.start, p.looping.end)
        }
        (None, None) => (0.0, end),
    };
    let a = a.clamp(0.0, end);
    let b = b.clamp(a, end.max(a));
    let max_b = tm.sample_to_beat(tm.beat_to_sample(a) + EXCERPT_MAX_S * p.sample_rate as f64);
    (a, b.min(max_b))
}

/// Render the mix over the excerpt's range (`range`) as a 16-bit stereo
/// WAV at `EXCERPT_RATE`, in memory.
pub fn render(
    project: &Project,
    dir: &Path,
    from_beat: Option<f64>,
    to_beat: Option<f64>,
) -> Result<Excerpt, String> {
    let (a, b) = range(project, from_beat, to_beat);
    if b <= a {
        return Err("the song is empty: nothing to excerpt".into());
    }
    let (l, r) = crate::export::render_range(project, dir, None, a, b);
    if l.is_empty() {
        return Err("the excerpt rendered no audio".into());
    }
    let rate = project.sample_rate.max(1);
    let l = resample(&l, rate, EXCERPT_RATE);
    let r = resample(&r, rate, EXCERPT_RATE);
    let seconds = l.len() as f32 / EXCERPT_RATE as f32;
    Ok(Excerpt {
        wav: wav16(&l, &r, EXCERPT_RATE),
        seconds,
        from_beat: a,
        to_beat: b,
    })
}

/// "audio excerpt: 12.0 s, stereo 22.05 kHz WAV, 529 KB".
pub fn describe(e: &Excerpt) -> String {
    format!(
        "audio excerpt: {:.1} s, stereo {:.2} kHz WAV, {} KB",
        e.seconds,
        EXCERPT_RATE as f64 / 1000.0,
        e.wav.len().div_ceil(1024)
    )
}

/// To `to` Hz: low-passed below the new Nyquist (four one-pole stages),
/// then read with linear interpolation.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let mut y = x.to_vec();
    if to < from {
        let fc = 0.42 * to as f64;
        let k = (1.0 - (-std::f64::consts::TAU * fc / from as f64).exp()) as f32;
        for _ in 0..4 {
            let mut s = y[0];
            for v in y.iter_mut() {
                s += k * (*v - s);
                *v = s;
            }
        }
    }
    let step = from as f64 / to as f64;
    let n = (x.len() as u64 * u64::from(to) / u64::from(from)) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 * step;
            let j = (t as usize).min(y.len() - 1);
            let f = (t - j as f64) as f32;
            let a = y[j];
            let b = *y.get(j + 1).unwrap_or(&a);
            a + (b - a) * f
        })
        .collect()
}

/// A 16-bit PCM stereo WAV file.
pub fn wav16(l: &[f32], r: &[f32], rate: u32) -> Vec<u8> {
    let n = l.len().min(r.len());
    let data = (n * 4) as u32;
    let mut w = Vec::with_capacity(44 + n * 4);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&2u16.to_le_bytes()); // stereo
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    let q = |v: f32| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes();
    for i in 0..n {
        w.extend_from_slice(&q(l[i]));
        w.extend_from_slice(&q(r[i]));
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::{send, send_with, AssistSettings, Level};
    use niruai::{
        Caps, Client, Error, ErrorKind, Exchange, Fixture, MockProvider, ModelEntry, Provider,
        Reply,
    };
    use std::sync::Arc;

    struct Shared(Arc<MockProvider>);
    impl Client for Shared {
        fn name(&self) -> &str {
            self.0.name()
        }
        fn caps(&self) -> Caps {
            self.0.caps()
        }
        fn send(&self, ex: &Exchange) -> Result<Reply, Error> {
            self.0.send(ex)
        }
    }

    fn entry(dir: &Path, audio: bool) -> ModelEntry {
        let f = dir.join("mock.json");
        std::fs::write(
            &f,
            r#"{"schema_version":1,"replies":[{"text":"I hear it"}]}"#,
        )
        .unwrap();
        ModelEntry {
            name: "Mock".into(),
            provider: Provider::Mock { fixture: f },
            model_id: String::new(),
            key_file: None,
            base_url: String::new(),
            caps: Caps {
                text: true,
                audio_in: audio,
                ..Caps::default()
            },
            max_tokens: 4000,
        }
    }

    #[test]
    fn an_excerpt_is_a_short_wav_in_memory() {
        let d = crate::export::tests::tmp("assist-excerpt");
        let p = crate::export::tests::small_project(&d);
        let before: String = std::fs::read_dir(&d).unwrap().flatten().count().to_string();
        let e = render(&p, &d, None, None).unwrap();
        assert_eq!(&e.wav[0..4], b"RIFF");
        assert_eq!(&e.wav[8..16], b"WAVEfmt ");
        assert_eq!(
            u32::from_le_bytes(e.wav[24..28].try_into().unwrap()),
            EXCERPT_RATE
        );
        assert!(e.seconds > 0.0 && e.seconds as f64 <= EXCERPT_MAX_S + 0.01);
        let data = u32::from_le_bytes(e.wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(data + 44, e.wav.len());
        assert!(e.wav[44..].iter().any(|b| *b != 0), "it holds sound");
        // Nothing written next to the project.
        let after: String = std::fs::read_dir(&d).unwrap().flatten().count().to_string();
        assert_eq!(before, after);
        assert!(describe(&e).starts_with("audio excerpt: "));
        assert!(describe(&e).contains("22.05 kHz"));
        // A range longer than the cap is cut to it.
        let (a, b) = range(&p, Some(0.0), Some(10_000.0));
        let tm = TempoMap::new(&p.time, p.sample_rate);
        let secs = (tm.beat_to_sample(b) - tm.beat_to_sample(a)) / p.sample_rate as f64;
        assert!(secs <= EXCERPT_MAX_S + 1e-6);
        // The loop is the default when it is on.
        let mut q = p.clone();
        q.looping.on = true;
        q.looping.start = 1.0;
        q.looping.end = 2.0;
        assert_eq!(range(&q, None, None), (1.0, 2.0));
    }

    #[test]
    fn resampling_keeps_length_and_level() {
        let x: Vec<f32> = (0..48000)
            .map(|i| 0.5 * (i as f32 * 440.0 * std::f32::consts::TAU / 48000.0).sin())
            .collect();
        let y = resample(&x, 48000, 22050);
        assert_eq!(y.len(), 22050);
        let peak = y[1000..].iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.03, "{peak}");
    }

    #[test]
    fn audio_goes_only_to_audio_models() {
        let d = crate::export::tests::tmp("assist-excerpt-send");
        let p = crate::export::tests::small_project(&d);
        let e = render(&p, &d, None, None).unwrap();
        let ex = Exchange::new("mix", "s")
            .user("listen")
            .with_audio("audio/wav", e.wav.clone());
        let step = AssistSettings {
            enabled: true,
            level: Level::Step,
            ..AssistSettings::default()
        };
        let calls = niruai::net::calls_here();
        // No audio_in: refused before any adapter is made.
        let err = send(&step, &entry(&d, false), &ex).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Unsupported);
        // Off: refused too.
        let off = AssistSettings::default();
        assert_eq!(
            send(&off, &entry(&d, true), &ex).unwrap_err().kind,
            ErrorKind::Off
        );
        // An audio model gets the excerpt, once.
        assert_eq!(
            send(&step, &entry(&d, true), &ex).unwrap().text,
            "I hear it"
        );
        let f = Fixture::parse(r#"{"schema_version":1,"replies":[{"text":"ok"}]}"#).unwrap();
        let m = Arc::new(MockProvider::new("Mock", entry(&d, true).caps, f));
        let ledger = niruai::Ledger::open(&d);
        let m2 = m.clone();
        send_with(&step, &entry(&d, true), &ex, &ledger, move || {
            Ok(Box::new(Shared(m2)) as Box<dyn Client>)
        })
        .unwrap();
        assert_eq!(m.attachments_seen(), (1, e.wav.len()));
        assert_eq!(niruai::net::calls_here(), calls);
    }
}
