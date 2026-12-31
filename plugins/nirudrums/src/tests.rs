//! Plugin tests: the built-in kit, every format from small fixtures made
//! here, streaming against full preload, routing, chokes, the hi-hat
//! pedal, the look-ahead, the drummer, allocation, cost and RAM.
use crate::engine::*;
use crate::kit::*;
use crate::loader::{self, Loaded, Mailbox, Mode};
use crate::params::*;
use crate::stream::{self, Streamer};
use crate::*;
use niruaudio::plugin::{Note, NoteKind, Transport};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering as O};
use std::time::Duration;

// ----------------------------------------------------- allocation counter

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static COUNT: Cell<bool> = const { Cell::new(false) };
}
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        if COUNT.with(|c| c.get()) {
            ALLOCS.fetch_add(1, O::Relaxed);
        }
        std::alloc::System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        if COUNT.with(|c| c.get()) {
            ALLOCS.fetch_add(1, O::Relaxed);
        }
        std::alloc::System.dealloc(p, l)
    }
}
#[global_allocator]
static GLOBAL: Counting = Counting;

// ---------------------------------------------------------------- rig

pub(crate) struct Rig {
    pub(crate) e: Engine,
    shared: Arc<Shared>,
    pub(crate) mail: Arc<Mailbox<Loaded>>,
    pub(crate) streamer: Arc<Streamer>,
    pub(crate) v: Vec<f32>,
    sr: f32,
    block: usize,
    pos: usize,
    /// Wait for the streamer after each block (like real time).
    sync: bool,
}

pub(crate) struct Out {
    pub(crate) l: Vec<f32>,
    pub(crate) r: Vec<f32>,
    pub(crate) aux: Vec<[Vec<f32>; 2]>,
}

impl Out {
    pub(crate) fn energy(&self, b: Option<usize>) -> f64 {
        let (a, c) = match b {
            None => (&self.l, &self.r),
            Some(b) => (&self.aux[b][0], &self.aux[b][1]),
        };
        a.iter().chain(c.iter()).map(|x| (*x as f64).powi(2)).sum()
    }
}

impl Rig {
    pub(crate) fn new(sr: f32, kit: Option<KitData>) -> Rig {
        let shared = niruaudio::plugin::new_shared::<NiruDrums>();
        let mail = Arc::new(Mailbox::default());
        let streamer = Streamer::spawn(stream::THREAD);
        let mut v = shared.snapshot();
        v[HUMANIZE] = 0.0;
        v[VARIATION] = 0.0;
        let e = Engine::new(sr, 512, mail.clone(), streamer.clone(), true);
        let mut rig = Rig {
            e,
            shared,
            mail,
            streamer,
            v,
            sr,
            block: 256,
            pos: 0,
            sync: false,
        };
        if let Some(k) = kit {
            rig.load(k);
        }
        rig
    }

    pub(crate) fn load(&mut self, k: KitData) {
        let k = Arc::new(k);
        let l = Loaded::new(k.clone());
        if k.streaming {
            self.streamer.register(k.clone(), l.pool.clone());
        }
        self.mail.post(Box::new(l));
        self.run(&[], 256);
        assert!(Arc::ptr_eq(&self.e.kit.as_ref().unwrap().data, &k));
    }

    /// Play `notes` (frame from now, kind) for `frames` frames.
    pub(crate) fn run(&mut self, notes: &[(usize, NoteKind)], frames: usize) -> Out {
        let mut out = Out {
            l: vec![0.0; frames],
            r: vec![0.0; frames],
            aux: (0..BUSES)
                .map(|_| [vec![0.0; frames], vec![0.0; frames]])
                .collect(),
        };
        let mut at = 0;
        let mut evs: Vec<Note> = Vec::with_capacity(64);
        let mut bufs: Vec<[Vec<f32>; 2]> = (0..BUSES)
            .map(|_| [vec![0.0; self.block], vec![0.0; self.block]])
            .collect();
        let (mut l, mut r) = (vec![0.0; self.block], vec![0.0; self.block]);
        while at < frames {
            let n = self.block.min(frames - at);
            evs.clear();
            for (t, k) in notes {
                if *t >= at && *t < at + n {
                    evs.push(Note {
                        offset: (*t - at) as u32,
                        kind: *k,
                        channel: 9,
                    });
                }
            }
            for b in bufs.iter_mut() {
                b[0][..n].fill(0.0);
                b[1][..n].fill(0.0);
            }
            let beats = self.pos as f64 / self.sr as f64 * 2.0;
            let ctx = Context {
                transport: Transport {
                    offline: false,
                    playing: true,
                    tempo: 120.0,
                    beats: Some(beats),
                    ..Default::default()
                },
                shared: &self.shared,
                sample_rate: self.sr,
                notes: &evs,
                block_offset: 0,
                sidechain: None,
            };
            let mut it = bufs.iter_mut();
            let mut buses: [niruaudio::plugin::AuxBus; niruaudio::plugin::MAX_AUX] =
                Default::default();
            for b in buses.iter_mut().take(BUSES) {
                if let Some([a, c]) = it.next() {
                    *b = (&mut a[..n], &mut c[..n]);
                }
            }
            self.e
                .process(&self.v, &ctx, &mut l[..n], &mut r[..n], &mut buses[..BUSES]);
            out.l[at..at + n].copy_from_slice(&l[..n]);
            out.r[at..at + n].copy_from_slice(&r[..n]);
            for (k, b) in bufs.iter().enumerate() {
                out.aux[k][0][at..at + n].copy_from_slice(&b[0][..n]);
                out.aux[k][1][at..at + n].copy_from_slice(&b[1][..n]);
            }
            if self.sync {
                if let Some(p) = self.e.pool() {
                    assert!(stream::wait_filled(&p, Duration::from_secs(5)));
                }
            }
            at += n;
            self.pos += n;
        }
        out
    }
}

pub(crate) fn on(key: u8, vel: f32) -> NoteKind {
    NoteKind::On { key, velocity: vel }
}

fn first_sound(x: &[f32]) -> Option<usize> {
    x.iter().position(|v| v.abs() > 1e-6)
}

// ------------------------------------------------------------ fixtures

pub(crate) fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nirudrums-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A decaying tone with a click: frequency, level, seconds.
pub(crate) fn hit(rate: u32, f: f32, amp: f32, secs: f32, seed: u32) -> Vec<f32> {
    let n = (secs * rate as f32) as usize;
    let mut s = seed.max(1);
    (0..n)
        .map(|i| {
            let t = i as f32 / rate as f32;
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let noise = (s as i32) as f32 / 2.1e9;
            amp * ((std::f32::consts::TAU * f * t).sin() + 0.3 * noise * (-t / 0.01).exp())
                * (-t / (secs * 0.4)).exp()
        })
        .collect()
}

pub(crate) fn put(path: &Path, rate: u32, bits: u16, float: bool, chans: &[Vec<f32>]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, wav::write(rate, bits, float, chans)).unwrap();
}

const DG_MICS: [&str; 6] = ["Kdrum_in", "Snare_top", "OHL", "OHR", "AmbL", "AmbR"];

/// A DrumGizmo kit: kick, snare, two hats in a group; six mics.
fn dg_fixture(dir: &Path, secs: f32) -> PathBuf {
    let rate = 44100;
    let mut kit = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<drumkit version="2.0" name="Fixture Kit" samplerate="44100">
  <channels>"#,
    );
    for m in DG_MICS {
        kit.push_str(&format!("<channel name=\"{m}\"/>"));
    }
    kit.push_str("</channels>\n<instruments>\n");
    // (name, own mic, frequency, group)
    let insts = [
        ("Kdrum", 0usize, 60.0f32, ""),
        ("Snare", 1, 200.0, ""),
        ("HihatClosed", 2, 3000.0, "hihat"),
        ("HihatOpen", 2, 3300.0, "hihat"),
    ];
    let mut map = String::from("<midimap>\n");
    for (k, (name, own, f, group)) in insts.iter().enumerate() {
        let g = if group.is_empty() {
            String::new()
        } else {
            format!(" group=\"{group}\"")
        };
        kit.push_str(&format!(
            "<instrument name=\"{name}\" file=\"Instruments/{name}.xml\"{g}>"
        ));
        for m in DG_MICS {
            kit.push_str(&format!("<channelmap in=\"{m}\" out=\"{m}\"/>"));
        }
        kit.push_str("</instrument>\n");
        let mut ix = format!(
            "<?xml version='1.0'?>\n<instrument version=\"2.0\" name=\"{name}\">\n<samples>\n"
        );
        for (s, level) in [0.25f32, 0.5, 0.75, 1.0, 1.0, 0.5].iter().enumerate() {
            let file = format!("samples/{name}-{s}.wav");
            let chans: Vec<Vec<f32>> = (0..6)
                .map(|c| {
                    let a = if c == *own {
                        0.8
                    } else if (2..4).contains(&c) {
                        0.3
                    } else if c >= 4 {
                        0.15
                    } else {
                        0.05
                    };
                    let secs = if name.contains("Closed") {
                        secs.min(0.3)
                    } else {
                        secs
                    };
                    hit(
                        rate,
                        f * (1.0 + 0.1 * c as f32),
                        a * level,
                        secs,
                        (k * 100 + s * 10 + c) as u32 + 1,
                    )
                })
                .collect();
            put(
                &dir.join("Instruments").join(&file),
                rate,
                24,
                false,
                &chans,
            );
            ix.push_str(&format!("<sample name=\"{name}-{s}\" power=\"{level}\">\n"));
            for (c, m) in DG_MICS.iter().enumerate() {
                ix.push_str(&format!(
                    "<audiofile channel=\"{m}\" file=\"{file}\" filechannel=\"{}\"/>\n",
                    c + 1
                ));
            }
            ix.push_str("</sample>\n");
        }
        ix.push_str("</samples>\n</instrument>\n");
        std::fs::write(dir.join("Instruments").join(format!("{name}.xml")), ix).unwrap();
        map.push_str(&format!(
            "<map note=\"{}\" instr=\"{name}\"/>\n",
            [36, 38, 42, 46][k]
        ));
    }
    kit.push_str("</instruments>\n</drumkit>\n");
    map.push_str("</midimap>\n");
    std::fs::write(dir.join("Fixture.xml"), kit).unwrap();
    std::fs::write(dir.join("midimap.xml"), map).unwrap();
    dir.join("Fixture.xml")
}

fn load(path: &Path, mode: Mode) -> KitData {
    loader::load_path(path, mode, 48000.0, &mut |_, _| true).unwrap()
}

// --------------------------------------------------------------- tests

#[test]
fn builtin_kit_plays_every_gm_key_and_is_small() {
    let t = std::time::Instant::now();
    let k = builtin::kit();
    eprintln!(
        "built-in kit: {} hits, {:.1} MB, built in {:.2} s",
        k.samples.len(),
        k.ram_bytes as f64 / 1048576.0,
        t.elapsed().as_secs_f64()
    );
    assert!(k.ram_bytes < 64 << 20, "{} bytes", k.ram_bytes);
    // At another host rate: converted once, then shared.
    let t = std::time::Instant::now();
    let k44 = builtin::kit_at(44100.0);
    eprintln!(
        "built-in kit at 44.1 kHz: converted in {:.2} s",
        t.elapsed().as_secs_f64()
    );
    assert!(Arc::ptr_eq(&k44, &builtin::kit_at(44100.0)));
    assert!(Arc::ptr_eq(&k, &builtin::kit_at(48000.0)));
    assert!(k44
        .samples
        .iter()
        .all(|s| s.rate == 44100.0 && s.head_len == s.frames));
    for a in 0..ART_COUNT as u8 {
        assert!(k.art_map[a as usize] != NONE, "{}", ART_NAMES[a as usize]);
    }
    let mut rig = Rig::new(48000.0, None);
    for (key, _) in mapping::GM
        .iter()
        .filter(|(_, t)| matches!(t, mapping::Target::Art(_)))
    {
        let o = rig.run(&[(10, on(*key, 0.9))], 24000);
        assert!(o.energy(None) > 1.0, "key {key}: {}", o.energy(None));
        let peak = o.l.iter().chain(&o.r).fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(peak < 1.5 && peak > 0.05, "key {key}: peak {peak}");
        rig.run(&[], 96000);
    }
}

/// A hit in the very first block sounds as loud as a later one: the
/// channel faders start at their levels, not at silence (they glided in
/// over 10 ms before, so an export that starts on a hit lost its attack).
#[test]
fn a_hit_in_the_first_block_is_not_faded_in() {
    // A folder kit: one sample each, the same sound wherever it falls.
    let dir = tmp("first-block");
    for (f, hz) in [
        ("Kick.wav", 60.0),
        ("Snare.wav", 190.0),
        ("HiHat Closed.wav", 3000.0),
    ] {
        put(
            &dir.join(f),
            48000,
            24,
            false,
            &[hit(48000, hz, 0.8, 0.2, 3)],
        );
    }
    let kit = Arc::new(load(&dir, Mode::Never));
    let fresh = || {
        let mut rig = Rig::new(48000.0, None);
        rig.e = Engine::new(48000.0, 512, rig.mail.clone(), rig.streamer.clone(), false);
        rig.e.kit = Some(Box::new(Loaded::new(kit.clone())));
        rig
    };
    for key in [36u8, 38, 42] {
        let first = fresh().run(&[(0, on(key, 1.0))], 4800);
        let later = fresh().run(&[(2400, on(key, 1.0))], 7200);
        let a = &first.l[..4800];
        let b = &later.l[2400..];
        let err: f64 = a.iter().zip(b).map(|(x, y)| ((x - y) as f64).powi(2)).sum();
        let all: f64 = b.iter().map(|y| (*y as f64).powi(2)).sum();
        assert!(all > 0.0, "{key} sounds");
        let db = 10.0 * (err / all).log10();
        assert!(db < -80.0, "{key}: {db} dB");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn velocity_layers_get_louder() {
    let mut rig = Rig::new(48000.0, None);
    let mut last = 0.0;
    for v in [0.15f32, 0.4, 0.7, 1.0] {
        let o = rig.run(&[(0, on(38, v))], 12000);
        let e = o.energy(None);
        assert!(e > last * 1.3, "{v}: {e} after {last}");
        last = e;
        rig.run(&[], 48000);
    }
}

#[test]
fn silence_when_idle_and_after_the_tail() {
    let mut rig = Rig::new(48000.0, None);
    let o = rig.run(&[], 48000);
    assert!(o.l.iter().chain(&o.r).all(|&x| x == 0.0));
    rig.run(&[(0, on(49, 1.0)), (0, on(36, 1.0))], 4800);
    assert!(rig.e.has_tail());
    let o = rig.run(&[], 48000 * 6);
    let tail = &o.l[o.l.len() - 4800..];
    assert!(tail.iter().all(|&x| x == 0.0), "still sounding");
    assert!(!rig.e.has_tail());
    assert_eq!(rig.e.active_voices(), 0);
}

#[test]
fn look_ahead_keeps_hits_on_the_grid_at_humanize_zero() {
    for sr in [44100.0f32, 48000.0, 96000.0] {
        let mut rig = Rig::new(sr, None);
        let lat = rig.e.latency as usize;
        assert_eq!(lat, (0.025 * sr).round() as usize);
        for at in [0usize, 100, 777] {
            let o = rig.run(&[(at, on(38, 0.8))], 8000);
            let s = first_sound(&o.l).unwrap();
            assert!(
                s >= at + lat && s <= at + lat + 2,
                "{sr}: {s} vs {}",
                at + lat
            );
            rig.run(&[], 2 * sr as usize);
        }
    }
    // Without look-ahead: no latency, hits as written.
    let shared = niruaudio::plugin::new_shared::<NiruDrums>();
    let e = Engine::new(
        48000.0,
        512,
        Arc::new(Mailbox::default()),
        Streamer::spawn(stream::THREAD),
        false,
    );
    assert_eq!(e.latency, 0);
    drop(shared);
}

#[test]
fn humanized_hits_stay_in_the_look_ahead_window() {
    let mut rig = Rig::new(48000.0, None);
    rig.v[HUMANIZE] = 100.0;
    rig.v[TIMING] = 200.0;
    rig.v[DRUMMER] = 4.0; // Sloppy Punk
    let lat = rig.e.latency as i64;
    let step = 6000; // 16ths at 120 bpm
    let mut offs = Vec::new();
    for k in 0..64 {
        let o = rig.run(&[(0, on(38, 0.7))], step);
        let _ = o;
        let ms = rig.shared.scope[SC_RING + ((k % RING) * 3) + 1].get();
        offs.push(ms);
    }
    let _ = lat;
    assert!(offs.iter().all(|m| (-24.5..=25.0).contains(m)), "{offs:?}");
    assert!(offs.iter().any(|m| *m < -2.0) && offs.iter().any(|m| *m > 2.0));
}

#[test]
fn round_robins_do_not_repeat_and_vary_without_them() {
    let dir = tmp("rr");
    let p = dg_fixture(&dir, 0.4);
    let mut rig = Rig::new(48000.0, Some(load(&p, Mode::Never)));
    rig.v[VARIATION] = 50.0;
    let mut last = usize::MAX;
    for _ in 0..40 {
        rig.run(&[(0, on(38, 1.0))], 3000);
        let (_, r, _) = rig.e.last;
        assert_ne!(r, last, "the same hit twice");
        last = r;
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn drumgizmo_kit_loads_routes_mics_and_chokes() {
    let dir = tmp("dg");
    let p = dg_fixture(&dir, 0.5);
    let k = load(&p, Mode::Never);
    assert_eq!(k.format, "DrumGizmo");
    assert_eq!(k.instruments.len(), 4);
    assert_eq!(k.channels.len(), 6);
    assert_eq!(k.rate, 44100.0);
    assert_eq!(k.key_map[36], 0);
    assert_eq!(k.key_map[46], 3);
    assert_eq!(k.art_map[KICK as usize], 0);
    assert_eq!(k.art_map[HAT_OPEN as usize], 3);
    assert!(k.instruments[2].group != 0 && k.instruments[2].group == k.instruments[3].group);
    let bus: Vec<usize> = k.channels.iter().map(|c| c.bus).collect();
    assert_eq!(bus, [B_KICK, B_SNARE, B_OH, B_OH, B_ROOM, B_ROOM]);
    assert_eq!(k.instruments[0].select, Select::Level);
    assert!(!k.streaming);
    let mut rig = Rig::new(48000.0, Some(k));
    // The kick: its close mic on Kick, bleed in the snare mic, the pair.
    let o = rig.run(&[(0, on(36, 1.0))], 12000);
    let kick = o.energy(Some(B_KICK));
    let bleed = o.energy(Some(B_SNARE));
    assert!(
        kick > 1.0 && bleed > 0.0 && bleed < kick * 0.05,
        "{kick} {bleed}"
    );
    assert!(o.energy(Some(B_OH)) > 0.0 && o.energy(Some(B_ROOM)) > 0.0);
    assert_eq!(o.energy(Some(B_TOM1)), 0.0);
    // The main mix is the sum of the channels.
    for i in (0..12000).step_by(37) {
        let s: f32 = (0..BUSES).map(|b| o.aux[b][0][i]).sum();
        assert!((s - o.l[i]).abs() < 1e-5, "{i}");
    }
    rig.run(&[], 48000);
    // No bleed: the snare mic stays silent for a kick.
    rig.v[piece_param(kit::P_KICK, P_BLEED)] = 0.0;
    let o = rig.run(&[(0, on(36, 1.0))], 12000);
    assert_eq!(o.energy(Some(B_SNARE)), 0.0);
    rig.v[piece_param(kit::P_KICK, P_OH)] = 0.0;
    rig.run(&[], 48000);
    let o = rig.run(&[(0, on(36, 1.0))], 12000);
    assert_eq!(o.energy(Some(B_OH)), 0.0);
    // To-main off: the channel only on its output.
    rig.v[bus_param(B_KICK, B_MAIN)] = 0.0;
    rig.run(&[], 48000);
    let o = rig.run(&[(0, on(36, 1.0))], 12000);
    assert!(o.energy(Some(B_KICK)) > 1.0);
    let s: f64 = (0..BUSES)
        .filter(|&b| b != B_KICK)
        .map(|b| o.energy(Some(b)))
        .sum();
    assert!(
        (o.energy(None) - s).abs() < 0.2 * s.max(1e-9) + 1e-6,
        "{} {s}",
        o.energy(None)
    );
    // Hi-hat group: closed chokes the ringing open hat.
    rig.run(&[(0, on(46, 1.0))], 2000);
    assert!(rig.e.voice_info().iter().any(|v| v.0 == 3 && !v.2));
    rig.run(&[(0, on(42, 1.0))], 2400);
    assert!(rig.e.voice_info().iter().filter(|v| v.0 == 3).all(|v| v.2));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Play a groove on a kit loaded whole and streamed: every output must be
/// the same. Returns the output.
fn stream_equals_ram(p: &Path) -> Out {
    let full = load(p, Mode::Never);
    let streamed = load(p, Mode::Always);
    assert!(!full.streaming && streamed.streaming);
    assert!(
        streamed.ram_bytes * 4 < full.ram_bytes,
        "{} {}",
        streamed.ram_bytes,
        full.ram_bytes
    );
    let notes: Vec<(usize, NoteKind)> = (0..24)
        .map(|k| {
            (
                k * 3000 + 7,
                on([36u8, 38, 46, 38][k % 4], 0.5 + 0.02 * k as f32),
            )
        })
        .collect();
    let mut outs = Vec::new();
    for k in [full, streamed] {
        let mut rig = Rig::new(48000.0, Some(k));
        rig.sync = true;
        outs.push(rig.run(&notes, 48000 * 3));
        if let Some(p) = rig.e.pool() {
            assert_eq!(p.underruns.load(O::Relaxed), 0);
            if !p.is_empty() {
                assert!(p.reads.load(O::Relaxed) > 10);
            }
        }
    }
    assert!(outs[0].energy(None) > 1.0);
    for b in 0..BUSES {
        assert_eq!(outs[0].aux[b][0], outs[1].aux[b][0], "channel {b}");
        assert_eq!(outs[0].aux[b][1], outs[1].aux[b][1], "channel {b}");
    }
    assert_eq!(outs[0].l, outs[1].l);
    outs.remove(0)
}

#[test]
fn streaming_sounds_exactly_like_preloading() {
    let dir = tmp("stream");
    let p = dg_fixture(&dir, 1.6);
    let k = load(&p, Mode::Never);
    // The fixture is at 44.1 kHz: converted to the host's 48 kHz.
    assert_eq!(k.rate, 44100.0);
    assert!(k
        .samples
        .iter()
        .all(|s| s.rate == 48000.0 && s.src_rate == 44100));
    stream_equals_ram(&p);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Turn every WAV of a kit folder into FLAC (same bits) and point the
/// kit's text files at them.
fn to_flac(dir: &Path) {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, &mut files);
    for p in files {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext == "wav" {
            let h = wav::header_of(&p).unwrap();
            let f = std::fs::File::open(&p).unwrap();
            let mut chans = vec![vec![0.0f32; h.frames]; h.channels];
            let all: Vec<usize> = (0..h.channels).collect();
            wav::read_frames(&f, &h, 0, h.frames, &all, &mut Vec::new(), |c, fr, v| {
                chans[c][fr] = v
            })
            .unwrap();
            let bits = (h.format.bytes() * 8) as u32;
            std::fs::write(
                p.with_extension("flac"),
                flac::encode(h.rate, bits, &chans, 1152, false),
            )
            .unwrap();
            std::fs::remove_file(&p).unwrap();
        } else if ext == "xml" || ext == "sfz" {
            let t = std::fs::read_to_string(&p).unwrap();
            std::fs::write(&p, t.replace(".wav", ".flac")).unwrap();
        }
    }
}

#[test]
fn flac_kits_sound_like_wav_whole_and_streamed() {
    let dir = tmp("flac-wav");
    let p = dg_fixture(&dir, 1.6);
    let wav_out = stream_equals_ram(&p);
    let dir2 = tmp("flac");
    let p2 = dg_fixture(&dir2, 1.6);
    to_flac(&dir2);
    let k = load(&p2, Mode::Always);
    assert!(k
        .files
        .iter()
        .all(|f| f.header.flac == Some(24) && f.index.is_some()));
    assert!(k.warnings.is_empty(), "{:?}", k.warnings);
    let flac_out = stream_equals_ram(&p2);
    // 24-bit FLAC decodes to the same floats as 24-bit WAV.
    assert_eq!(wav_out.l, flac_out.l);
    for b in 0..BUSES {
        assert_eq!(wav_out.aux[b][0], flac_out.aux[b][0], "channel {b}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&dir2).unwrap();
}

/// A Hann-windowed tone burst.
fn burst(rate: u32, f: f64, secs: f64) -> Vec<f32> {
    let n = (secs * rate as f64) as usize;
    (0..n)
        .map(|i| {
            let w = (std::f64::consts::PI * i as f64 / n as f64).sin().powi(2);
            ((std::f64::consts::TAU * f * i as f64 / rate as f64).sin() * w * 0.5) as f32
        })
        .collect()
}

#[test]
fn high_rate_kits_do_not_alias() {
    // A 96 kHz kit in a 48 kHz project: a 30 kHz tone must not come back
    // as 18 kHz. Also the reverse direction keeps the band.
    let dir = tmp("alias");
    put(
        &dir.join("kick.wav"),
        96000,
        24,
        false,
        &[burst(96000, 1000.0, 0.3)],
    );
    put(
        &dir.join("snare.wav"),
        96000,
        24,
        false,
        &[burst(96000, 30000.0, 0.3)],
    );
    put(
        &dir.join("ride.wav"),
        96000,
        24,
        false,
        &[burst(96000, 15000.0, 0.3)],
    );
    for mode in [Mode::Never, Mode::Always] {
        let k = load(&dir, mode);
        assert_eq!(k.rate, 96000.0);
        let mut e = Vec::new();
        for key in [36u8, 38, 51] {
            let mut rig = Rig::new(48000.0, Some(load(&dir, mode)));
            rig.sync = true;
            let o = rig.run(&[(0, on(key, 1.0))], 24000);
            e.push(o.energy(None));
        }
        let db = |x: f64| 10.0 * (x / e[0]).log10();
        eprintln!(
            "96 kHz kit at 48 kHz ({mode:?}): 30 kHz alias {:.1} dB, 15 kHz {:.2} dB re 1 kHz",
            db(e[1]),
            db(e[2])
        );
        assert!(db(e[1]) < -60.0, "alias {:.1} dB", db(e[1]));
        assert!(db(e[2]).abs() < 0.5, "15 kHz {:.2} dB", db(e[2]));
        let _ = k;
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn sfz_kit_loads_layers_round_robins_and_choke_groups() {
    let dir = tmp("sfz");
    let rate = 48000;
    for (name, f) in [
        ("kick", 60.0),
        ("snare", 200.0),
        ("hho", 3000.0),
        ("hhc", 3300.0),
    ] {
        for v in 0..2 {
            for rr in 0..2 {
                let a = 0.4 + 0.4 * v as f32;
                put(
                    &dir.join(format!("samples/{name}_v{v}_rr{rr}.wav")),
                    rate,
                    16,
                    false,
                    &[hit(rate, f, a, 0.4, (v * 2 + rr + 1) as u32)],
                );
            }
        }
    }
    let sfz = r#"// a test kit
<control> default_path=samples/
#define $KICK 36
<group> key=$KICK amp_veltrack=100
<region> sample=kick_v0_rr0.wav hivel=63 seq_length=2 seq_position=1
<region> sample=kick_v0_rr1.wav hivel=63 seq_length=2 seq_position=2
<region> sample=kick_v1_rr0.wav lovel=64 lorand=0 hirand=0.5
<region> sample=kick_v1_rr1.wav lovel=64 lorand=0.5 hirand=1
<group> key=38 volume=-3 pan=20
<region> sample=snare_v0_rr0.wav
<region> sample=snare_v1_rr0.wav trigger=release
<group> group=1 off_by=1
<region> sample=hho_v1_rr0.wav key=46 ampeg_release=0.05
<region> sample=hhc_v1_rr0.wav key=42
<region> sample=*sine key=60
"#;
    std::fs::write(dir.join("kit.sfz"), sfz).unwrap();
    let k = load(&dir.join("kit.sfz"), Mode::Never);
    assert_eq!(k.format, "SFZ");
    let kick = &k.instruments[k.key_map[36] as usize];
    assert_eq!(kick.art, Some(KICK));
    assert_eq!(kick.layers.len(), 2);
    assert!(kick.layers[0].sequential && kick.layers[0].rr.len() == 2);
    assert_eq!(kick.layers[1].rr.len(), 2);
    let snare = &k.instruments[k.key_map[38] as usize];
    assert_eq!(snare.regions.len(), 1, "the release region is skipped");
    assert!((snare.regions[0].gain - db_gain(-3.0)).abs() < 1e-4);
    assert!((snare.regions[0].pan - 0.2).abs() < 1e-6);
    let hho = &k.instruments[k.key_map[46] as usize];
    assert_eq!((hho.group, hho.off_by), (1, 1));
    assert_eq!(k.key_map[60], NONE);
    let mut rig = Rig::new(48000.0, Some(k));
    rig.v[MAPPING] = mapping::KIT_MAP as f32;
    // Sequential round robins alternate.
    let mut seen = Vec::new();
    for _ in 0..4 {
        rig.run(&[(0, on(36, 0.3))], 2000);
        seen.push(rig.e.last.1);
    }
    assert!(
        seen[0] != seen[1] && seen[0] == seen[2] && seen[1] == seen[3],
        "{seen:?}"
    );
    // off_by: the closed hat stops the open one.
    rig.run(&[(0, on(46, 1.0))], 2000);
    rig.run(&[(0, on(42, 1.0))], 2400);
    let hho_i = rig.e.kit.as_ref().unwrap().data.key_map[46];
    assert!(rig
        .e
        .voice_info()
        .iter()
        .filter(|v| v.0 == hho_i)
        .all(|v| v.2));
    std::fs::remove_dir_all(&dir).unwrap();
}

fn db_gain(db: f32) -> f32 {
    niruaudio::dsp::db_to_gain(db)
}

#[test]
fn hydrogen_kit_loads() {
    let dir = tmp("h2");
    let rate = 44100;
    for (f, fr) in [
        ("kick_soft.wav", 60.0),
        ("kick_hard.wav", 60.0),
        ("snare.wav", 200.0),
        ("hh.wav", 3000.0),
    ] {
        put(
            &dir.join(f),
            rate,
            16,
            false,
            &[hit(rate, fr, 0.6, 0.3, 3), hit(rate, fr, 0.5, 0.3, 4)],
        );
    }
    let x = r#"<?xml version="1.0" encoding="UTF-8"?>
<drumkit_info xmlns="http://www.hydrogen-music.org/drumkit">
 <name>H2 Fixture</name>
 <instrumentList>
  <instrument><id>0</id><name>Kick</name><volume>1</volume><pan_L>1</pan_L><pan_R>1</pan_R>
   <instrumentComponent><drumkitComponent>0</drumkitComponent>
    <layer><filename>kick_soft.wav</filename><min>0</min><max>0.5</max><gain>1</gain><pitch>0</pitch></layer>
    <layer><filename>kick_hard.wav</filename><min>0.5</min><max>1</max><gain>1</gain><pitch>0</pitch></layer>
   </instrumentComponent>
  </instrument>
  <instrument><id>1</id><name>Stick</name><filename>snare.wav</filename></instrument>
  <instrument><id>2</id><name>Snare Rock</name><muteGroup>-1</muteGroup>
   <layer><filename>snare.wav</filename><min>0</min><max>1</max></layer></instrument>
  <instrument><id>3</id><name>Closed HH</name><muteGroup>0</muteGroup>
   <layer><filename>hh.wav</filename><min>0</min><max>1</max></layer>
   <layer><filename>hh_soft.flac</filename><min>0</min><max>0.5</max></layer>
   <layer><filename>hh.ogg</filename><min>0.5</min><max>1</max></layer></instrument>
 </instrumentList>
</drumkit_info>"#;
    std::fs::write(dir.join("drumkit.xml"), x).unwrap();
    std::fs::write(
        dir.join("hh_soft.flac"),
        flac::encode(rate, 16, &[hit(rate, 3000.0, 0.2, 0.3, 5)], 4096, false),
    )
    .unwrap();
    let k = load(&dir, Mode::Never);
    assert_eq!((k.format, k.name.as_str()), ("Hydrogen", "H2 Fixture"));
    // The FLAC layer loads; the OGG one is skipped with a warning.
    let hh = &k.instruments[3];
    assert_eq!(hh.layers.len(), 2);
    assert!(k
        .files
        .iter()
        .any(|f| f.header.flac == Some(16) && f.header.frames > 0));
    assert_eq!(k.instruments.len(), 4);
    assert_eq!(k.instruments[0].layers.len(), 2);
    assert_eq!(k.instruments[1].art, Some(SNARE_STICK));
    assert_eq!(k.instruments[2].art, Some(SNARE));
    assert_eq!(k.instruments[3].art, Some(HAT_CLOSED));
    assert_eq!(k.key_map[36], 0);
    assert_eq!(k.key_map[39], 3);
    assert!(k.warnings.iter().any(|w| w.contains("only WAV and FLAC")));
    // Stereo samples land on the piece's own channel.
    let mut rig = Rig::new(48000.0, Some(k));
    let o = rig.run(&[(0, on(38, 1.0))], 8000);
    assert!(o.energy(Some(B_SNARE)) > 0.5);
    assert_eq!(o.energy(Some(B_KICK)), 0.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn wav_folder_kits_sort_layers_by_name_or_level() {
    let dir = tmp("folder");
    let rate = 48000;
    for v in 1..=3 {
        for rr in 1..=2 {
            put(
                &dir.join(format!("kick_v{v}_rr{rr}.wav")),
                rate,
                24,
                false,
                &[hit(rate, 60.0, 0.25 * v as f32, 0.3, rr)],
            );
        }
    }
    // A folder per piece without velocity names: sorted by level.
    for (k, a) in [0.2f32, 0.9, 0.5].iter().enumerate() {
        put(
            &dir.join(format!("Snare/take{k}.wav")),
            rate,
            32,
            true,
            &[hit(rate, 200.0, *a, 0.3, k as u32 + 1)],
        );
    }
    put(
        &dir.join("Ride/ride.wav"),
        rate,
        16,
        false,
        &[hit(rate, 400.0, 0.5, 0.5, 9)],
    );
    let k = load(&dir, Mode::Never);
    assert_eq!(k.format, "WAV folder");
    let kick = &k.instruments[k.art_map[KICK as usize] as usize];
    assert_eq!(kick.select, Select::Ranged);
    assert_eq!(kick.layers.len(), 3);
    assert!(kick.layers.iter().all(|l| l.rr.len() == 2));
    let snare = &k.instruments[k.art_map[SNARE as usize] as usize];
    assert_eq!(snare.select, Select::Level);
    let lv: Vec<f32> = snare.layers.iter().map(|l| l.level).collect();
    assert!(lv.windows(2).all(|w| w[0] <= w[1]), "{lv:?}");
    // The loudest layer is the 0.9 take.
    let top = snare.layers.last().unwrap().rr[0] as usize;
    assert!(k.samples[snare.regions[top].sample as usize]
        .name
        .contains("take1"));
    assert!(k.art_map[RIDE as usize] != NONE);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hi_hat_pedal_cc4_chooses_the_opening_and_closes() {
    let mut rig = Rig::new(48000.0, None);
    let kit = rig.e.kit.as_ref().unwrap().data.clone();
    let art_of = |i: u16| kit.instruments[i as usize].art.unwrap();
    // Key 24: the hi-hat as the pedal says.
    for (cc, want) in [
        (1.0f32, HAT_CLOSED),
        (0.8, HAT_TIGHT),
        (0.5, HAT_HALF),
        (0.0, HAT_OPEN),
    ] {
        rig.run(&[(0, NoteKind::Cc(4, cc)), (10, on(24, 0.8))], 2400);
        let (i, _, _) = rig.e.last;
        assert_eq!(art_of(i as u16), want, "cc {cc}");
        rig.run(&[(0, NoteKind::Cc(4, 1.0))], 48000);
    }
    // An open hat rings; closing the pedal chokes it.
    rig.run(&[(0, NoteKind::Cc(4, 0.0)), (0, on(46, 1.0))], 4800);
    assert!(rig
        .e
        .voice_info()
        .iter()
        .any(|v| art_of(v.0) == HAT_OPEN && !v.2));
    rig.run(&[(0, NoteKind::Cc(4, 1.0))], 2400);
    assert!(rig
        .e
        .voice_info()
        .iter()
        .filter(|v| art_of(v.0) == HAT_OPEN)
        .all(|v| v.2));
    // The pedal note chokes it too; a choke note stops a crash.
    rig.run(&[(0, on(46, 1.0)), (0, on(49, 1.0))], 4800);
    rig.run(&[(0, on(44, 0.7)), (0, on(26, 1.0))], 2400);
    assert!(rig
        .e
        .voice_info()
        .iter()
        .filter(|v| art_of(v.0) == HAT_OPEN || art_of(v.0) == CRASH1)
        .all(|v| v.2));
    let o = rig.run(&[], 9600);
    let _ = o;
}

#[test]
fn flam_plays_a_grace_note_first() {
    let mut rig = Rig::new(48000.0, None);
    let before = rig.e.hits;
    let o = rig.run(&[(0, on(25, 0.9))], 9600);
    assert_eq!(rig.e.hits - before, 2);
    let lat = rig.e.latency as usize;
    let s = first_sound(&o.l).unwrap();
    assert!(
        s + 800 < lat + 2000 && s < lat,
        "grace at {s}, latency {lat}"
    );
}

#[test]
fn every_map_plays_with_the_builtin_kit() {
    let mut rig = Rig::new(48000.0, None);
    for (m, map) in mapping::MAPS.iter().enumerate() {
        rig.v[MAPPING] = m as f32;
        for (key, t) in map.entries {
            if !matches!(t, mapping::Target::Art(_)) {
                continue;
            }
            let h = rig.e.hits;
            rig.run(&[(0, on(*key, 0.8))], 2400);
            assert_eq!(rig.e.hits, h + 1, "{} key {key}", map.name);
        }
        rig.run(&[(0, NoteKind::AllOff { sound: true })], 4800);
    }
}

#[test]
fn tuning_and_decay_change_the_hit() {
    let mut rig = Rig::new(48000.0, None);
    let a = rig.run(&[(0, on(45, 1.0))], 24000);
    rig.run(&[], 96000);
    rig.v[piece_param(3, P_DECAY)] = 20.0;
    let b = rig.run(&[(0, on(45, 1.0))], 24000);
    let late = |o: &Out| {
        o.l[12000..]
            .iter()
            .map(|x| (*x as f64).powi(2))
            .sum::<f64>()
    };
    assert!(late(&b) < late(&a) * 0.05, "{} {}", late(&b), late(&a));
    rig.v[piece_param(3, P_DECAY)] = 100.0;
    rig.run(&[], 96000);
    rig.v[piece_param(3, P_TUNE)] = 12.0;
    let c = rig.run(&[(0, on(45, 1.0))], 24000);
    // An octave up: about twice the zero crossings.
    let zc = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let (za, zc2) = (
        zc(&a.aux[B_TOM1 + 1][0][2000..12000]),
        zc(&c.aux[B_TOM1 + 1][0][2000..12000]),
    );
    assert!(zc2 as f32 > za as f32 * 1.6, "{za} {zc2}");
}

#[test]
fn mixer_mute_solo_pan_and_processing() {
    let mut rig = Rig::new(48000.0, None);
    rig.v[bus_param(B_SNARE, B_SOLO)] = 1.0;
    let o = rig.run(&[(0, on(36, 1.0)), (0, on(38, 1.0))], 12000);
    assert!(o.energy(Some(B_SNARE)) > 0.5);
    assert_eq!(o.energy(Some(B_KICK)), 0.0);
    rig.v[bus_param(B_SNARE, B_SOLO)] = 0.0;
    rig.v[bus_param(B_SNARE, B_MUTE)] = 1.0;
    rig.run(&[], 48000);
    let o = rig.run(&[(0, on(38, 1.0))], 12000);
    assert!(o.energy(Some(B_SNARE)) < 1e-6);
    rig.v[bus_param(B_SNARE, B_MUTE)] = 0.0;
    rig.v[bus_param(B_SNARE, B_PAN)] = -100.0;
    rig.run(&[], 48000);
    let o = rig.run(&[(0, on(38, 1.0))], 12000);
    let rgt: f64 = o.aux[B_SNARE][1].iter().map(|x| (*x as f64).powi(2)).sum();
    assert!(rgt < 1e-9 && o.energy(Some(B_SNARE)) > 0.5);
    // High-pass, punch and saturation stay finite and change the sound.
    rig.v[bus_param(B_KICK, B_HP)] = 300.0;
    rig.v[bus_param(B_KICK, B_PUNCH)] = 100.0;
    rig.v[bus_param(B_KICK, B_SAT)] = 100.0;
    rig.run(&[], 48000);
    let o = rig.run(&[(0, on(36, 1.0))], 12000);
    assert!(o.aux[B_KICK][0]
        .iter()
        .all(|x| x.is_finite() && x.abs() < 4.0));
}

#[test]
fn stable_at_every_rate_with_extreme_settings() {
    for sr in [44100.0f32, 48000.0, 88200.0, 96000.0, 192000.0] {
        let mut rig = Rig::new(sr, None);
        rig.v[HUMANIZE] = 100.0;
        rig.v[TIMING] = 200.0;
        rig.v[VELOCITY] = 200.0;
        rig.v[VARIATION] = 100.0;
        rig.v[DYNAMICS] = 100.0;
        for p in 0..PIECES {
            rig.v[piece_param(p, P_TUNE)] = if p % 2 == 0 { 12.0 } else { -12.0 };
            rig.v[piece_param(p, P_OH)] = 200.0;
            rig.v[piece_param(p, P_ROOM)] = 200.0;
            rig.v[piece_param(p, P_LEVEL)] = 12.0;
        }
        for b in 0..BUSES {
            rig.v[bus_param(b, B_LEVEL)] = 12.0;
            rig.v[bus_param(b, B_PUNCH)] = 100.0;
            rig.v[bus_param(b, B_SAT)] = 100.0;
        }
        let notes: Vec<_> = (0..200)
            .map(|k| (k * 700, on(35 + (k % 25) as u8, 1.0)))
            .collect();
        let o = rig.run(&notes, 160000);
        assert!(
            o.l.iter()
                .chain(&o.r)
                .all(|x| x.is_finite() && x.abs() < 40.0),
            "{sr}"
        );
        assert!(o.energy(None) > 1.0);
    }
}

#[test]
fn process_does_not_allocate() {
    let dir = tmp("alloc");
    let p = dg_fixture(&dir, 1.2);
    let mut rig = Rig::new(48000.0, Some(load(&p, Mode::Always)));
    rig.v[HUMANIZE] = 80.0;
    rig.v[VARIATION] = 80.0;
    // Warm up, then count.
    rig.run(&[(0, on(36, 1.0))], 4800);
    let notes: Vec<Note> = (0..16)
        .map(|k| Note {
            offset: (k * 30) as u32,
            kind: on([36u8, 38, 42, 46][k % 4], 0.8),
            channel: 9,
        })
        .collect();
    let mut bufs: Vec<[Vec<f32>; 2]> = (0..BUSES)
        .map(|_| [vec![0.0; 512], vec![0.0; 512]])
        .collect();
    let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
    let mut total = 0;
    for blk in 0..200 {
        let ctx = Context {
            transport: Transport {
                offline: false,
                playing: true,
                tempo: 120.0,
                beats: Some(blk as f64 * 0.02),
                ..Default::default()
            },
            shared: &rig.shared,
            sample_rate: 48000.0,
            notes: if blk % 10 == 0 { &notes } else { &[] },
            block_offset: 0,
            sidechain: None,
        };
        let mut it = bufs.iter_mut();
        let mut buses: [niruaudio::plugin::AuxBus; niruaudio::plugin::MAX_AUX] = Default::default();
        for b in buses.iter_mut().take(BUSES) {
            if let Some([a, c]) = it.next() {
                *b = (&mut a[..], &mut c[..]);
            }
        }
        ALLOCS.store(0, O::Relaxed);
        COUNT.with(|c| c.set(true));
        rig.e
            .process(&rig.v, &ctx, &mut l, &mut r, &mut buses[..BUSES]);
        COUNT.with(|c| c.set(false));
        total += ALLOCS.load(O::Relaxed);
        if let Some(p) = rig.e.pool() {
            stream::wait_filled(&p, Duration::from_secs(2));
        }
    }
    assert_eq!(total, 0, "allocations in process");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn thread_cpu() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
    let rest = &s[s.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks: u64 = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    Some(ticks as f64 / 100.0)
}

/// A busy groove: 16th hats, kick and snare, crashes every bar, toms
/// at the end of each 4 bars; 30 s at 48 kHz in 256-frame blocks.
fn groove(seconds: usize) -> Vec<(usize, NoteKind)> {
    let sixteenth = 6000;
    let mut n = Vec::new();
    for s in 0..seconds * 8 {
        let at = s * sixteenth;
        let pos = s % 16;
        n.push((at, on(42, if pos % 4 == 0 { 0.9 } else { 0.6 })));
        if pos == 0 || pos == 10 {
            n.push((at, on(36, 1.0)));
        }
        if pos == 4 || pos == 12 {
            n.push((at, on(38, 0.95)));
        }
        if pos == 0 && s % 64 == 0 {
            n.push((at, on(49, 1.0)));
        }
        if s % 64 >= 60 {
            n.push((at, on([48u8, 47, 43, 41][s % 4], 0.85)));
        }
    }
    n
}

fn cost(rig: &mut Rig, name: &str) -> f64 {
    let notes = groove(30);
    let (wall, cpu) = (std::time::Instant::now(), thread_cpu());
    rig.run(&notes, 48000 * 30);
    let secs = match (cpu, thread_cpu()) {
        (Some(a), Some(b)) if b > a => b - a,
        _ => wall.elapsed().as_secs_f64(),
    };
    let pct = secs / 30.0 * 100.0;
    eprintln!("NIRUDRUMS {name}: {pct:.2} % of a core (busy 16th groove, 48 kHz)");
    pct
}

#[test]
fn cost_of_a_busy_groove() {
    let mut rig = Rig::new(48000.0, None);
    rig.v[HUMANIZE] = 60.0;
    rig.v[VARIATION] = 50.0;
    let builtin = cost(&mut rig, "built-in kit (3 mics + room)");
    // A six-mic DrumGizmo kit at 44.1 kHz (resampled), streamed.
    let dir = tmp("cost");
    let p = dg_fixture(&dir, 2.0);
    let k = load(&p, Mode::Always);
    let mut rig = Rig::new(48000.0, Some(k));
    rig.v[HUMANIZE] = 60.0;
    rig.v[VARIATION] = 50.0;
    for b in 0..BUSES {
        rig.v[bus_param(b, B_PUNCH)] = 20.0;
    }
    let dg = cost(
        &mut rig,
        "6-mic DrumGizmo kit, streamed, resampled, punch on all",
    );
    if let Some(p) = rig.e.pool() {
        eprintln!(
            "streaming: {} chunks read, {} underruns (no waiting: faster than real time)",
            p.reads.load(O::Relaxed),
            p.underruns.load(O::Relaxed)
        );
    }
    if !cfg!(debug_assertions) {
        assert!(builtin < 8.0 && dg < 12.0, "{builtin} {dg}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn every_factory_preset_loads_with_known_keys() {
    let mut names = Vec::new();
    for t in FACTORY {
        assert!(t.starts_with("# "), "a one-line comment first");
        let p = niruaudio::preset::parse_preset(&PARAMS, t, true);
        assert!(!p.name.is_empty());
        assert!(t.contains("tags = \""), "{}", p.name);
        let mut in_params = false;
        for line in t.lines() {
            if line.trim() == "[params]" {
                in_params = true;
                continue;
            }
            if in_params {
                if let Some((k, _)) = line.split_once('=') {
                    assert!(
                        niruaudio::param::find(&PARAMS, k.trim()).is_some(),
                        "{}: {k}",
                        p.name
                    );
                }
            }
        }
        names.push(p.name);
    }
    assert_eq!(names[0], "Init");
    let init = niruaudio::preset::parse_preset(&PARAMS, FACTORY[0], true);
    let def: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    assert_eq!(init.values, def);
}

#[test]
fn plugin_instance_reports_latency_and_restarts_on_change() {
    let shared = niruaudio::plugin::new_shared::<NiruDrums>();
    let p = NiruDrums::new(48000.0, 512, shared.clone());
    assert_eq!(p.latency(), 1200);
    let mut v = shared.snapshot();
    assert!(!p.needs_restart(&v));
    v[LOOKAHEAD] = 0.0;
    assert!(p.needs_restart(&v));
    assert_eq!(NiruDrums::aux_outputs().len(), BUSES);
    assert!(NiruDrums::aux_outputs().len() <= niruaudio::plugin::MAX_AUX);
}

#[test]
fn the_loader_thread_loads_a_kit_from_the_path_slot() {
    let dir = tmp("thread");
    let p = dg_fixture(&dir, 0.4);
    let shared = niruaudio::plugin::new_shared::<NiruDrums>();
    let mut plug = NiruDrums::new(48000.0, 256, shared.clone());
    shared.set_string(0, &p.to_string_lossy());
    let t = std::time::Instant::now();
    let v = shared.snapshot();
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    loop {
        let ctx = Context {
            transport: Transport::default(),
            shared: &shared,
            sample_rate: 48000.0,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        plug.process_aux(&v, &ctx, &mut l, &mut r, &mut []);
        if plug.engine().kit.as_ref().unwrap().data.format == "DrumGizmo" {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "not loaded");
        std::thread::sleep(Duration::from_millis(5));
    }
    let info = loader::info(&shared).unwrap();
    let i = info.lock().unwrap().clone();
    assert_eq!(i.name, "Fixture Kit");
    assert_eq!(i.mics.len(), 6);
    assert!(i.ram > 0);
    // An empty path: the built-in kit again.
    shared.set_string(0, "");
    let t = std::time::Instant::now();
    loop {
        let ctx = Context {
            transport: Transport::default(),
            shared: &shared,
            sample_rate: 48000.0,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        plug.process_aux(&v, &ctx, &mut l, &mut r, &mut []);
        if plug.engine().kit.as_ref().unwrap().data.format == "Built-in" {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(plug);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn fast_rolls_tire_the_drummer() {
    let mut rig = Rig::new(48000.0, None);
    rig.v[HUMANIZE] = 100.0;
    rig.v[DRUMMER] = 4.0;
    let mut vels = Vec::new();
    for _ in 0..64 {
        rig.run(&[(0, on(38, 0.8))], 3000); // 32nd notes at 120 bpm
        vels.push(rig.e.last.2);
    }
    let first: f32 = vels[..8].iter().sum::<f32>() / 8.0;
    let last: f32 = vels[56..].iter().sum::<f32>() / 8.0;
    assert!(last < first * 0.95, "{first} {last}");
}

/// A real kit from disk: `NIRUDRUMS_REAL_KIT=/path/to/kit.xml cargo test
/// -p nirudrums --release real_kit -- --ignored --nocapture`.
#[test]
#[ignore]
#[allow(clippy::needless_range_loop)]
fn real_kit() {
    let Some(path) = std::env::var_os("NIRUDRUMS_REAL_KIT") else {
        return;
    };
    let p = PathBuf::from(path);
    let t = std::time::Instant::now();
    let full = load(&p, Mode::Never);
    let t_full = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let streamed = load(&p, Mode::Always);
    let t_stream = t.elapsed().as_secs_f64();
    eprintln!(
        "kit {} ({}), {} instruments, {} hits, {:.1} kHz",
        full.name,
        full.format,
        full.instruments.len(),
        full.samples.len(),
        full.rate / 1000.0
    );
    for c in &full.channels {
        eprintln!(
            "  mic {:<10} -> {:<12} {:?} gains {:.2}/{:.2}",
            c.name, BUS_NAMES[c.bus], c.kind, c.gl, c.gr
        );
    }
    for (k, i) in full.instruments.iter().enumerate() {
        let keys: Vec<usize> = (0..128)
            .filter(|&n| full.key_map[n] as usize == k)
            .collect();
        eprintln!(
            "  {:<14} {:<18} piece {:<8} {} hits {:?} keys {:?}",
            i.name,
            i.art.map(|a| ART_NAMES[a as usize]).unwrap_or("-"),
            PIECE_NAMES[i.piece],
            i.regions.len(),
            i.select,
            keys
        );
    }
    for w in &full.warnings {
        eprintln!("  warning: {w}");
    }
    eprintln!(
        "RAM: full {:.1} MB in {t_full:.2} s; streamed heads {:.1} MB + pool {:.1} MB in {t_stream:.2} s",
        full.ram_bytes as f64 / 1048576.0,
        streamed.ram_bytes as f64 / 1048576.0,
        Loaded::new(Arc::new(load(&p, Mode::Always))).pool.bytes() as f64 / 1048576.0
    );
    let notes = groove(8);
    let mut outs = Vec::new();
    for (name, k) in [("RAM", full), ("streamed", streamed)] {
        let mut rig = Rig::new(48000.0, Some(k));
        rig.v[HUMANIZE] = 50.0;
        rig.sync = true;
        let (wall, cpu) = (std::time::Instant::now(), thread_cpu());
        outs.push(rig.run(&notes, 48000 * 8));
        let secs = match (cpu, thread_cpu()) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => wall.elapsed().as_secs_f64(),
        };
        eprintln!(
            "{name}: {:.2} % of a core for the busy groove",
            secs / 8.0 * 100.0
        );
        for b in 0..BUSES {
            let e = outs.last().unwrap().energy(Some(b));
            if e > 0.0 {
                eprintln!("    {:<12} energy {e:.2}", BUS_NAMES[b]);
            }
        }
        if let Some(p) = rig.e.pool() {
            eprintln!(
                "    chunks read {}, underruns {}",
                p.reads.load(O::Relaxed),
                p.underruns.load(O::Relaxed)
            );
        }
    }
    assert!(outs[0].energy(None) > 1.0);
    assert_eq!(outs[0].l, outs[1].l, "streamed differs from RAM");
}

#[test]
fn every_parameter_is_in_the_editor_and_items_do_not_overlap() {
    let used = ui::used_params();
    for (i, u) in used.iter().enumerate() {
        assert!(*u, "{} is not in the editor", PARAMS[i].key);
    }
    for v in 0..4 {
        let it = ui::items(v);
        for (a, x) in it.iter().enumerate() {
            let r = x.rect();
            assert!(
                r.x >= ui::MAIN_R.x && r.right() <= ui::MAIN_R.right() + 0.5,
                "view {v} item {a} {r:?}"
            );
            assert!(
                r.y >= ui::MAIN_R.y && r.bottom() <= ui::MAIN_R.bottom() + 0.5,
                "view {v} item {a} {r:?}"
            );
            for (b, y) in it.iter().enumerate().skip(a + 1) {
                let s = y.rect();
                let o = r.x < s.right() && s.x < r.right() && r.y < s.bottom() && s.y < r.bottom();
                assert!(!o, "view {v}: items {a} and {b} overlap ({r:?} {s:?})");
            }
        }
    }
    for p in PARAMS.iter() {
        assert!(
            !p.help.is_empty() && p.help.len() <= 40,
            "{}: {}",
            p.key,
            p.help
        );
    }
}

#[test]
fn the_mouse_edits_values_and_shows_help() {
    use niruaudio::gui::editor::MouseEvent;
    let shared = niruaudio::plugin::new_shared::<NiruDrums>();
    let rel = |x: f32, y: f32| (x - ui::MAIN_R.x, y - ui::MAIN_R.y);
    // A tab.
    let t = ui::tab_rect(1);
    assert!(ui::mouse(
        ui::TABS,
        MouseEvent::Down {
            button: 1,
            shift: false,
            double: false
        },
        t.cx() - ui::TABS_R.x,
        t.cy() - ui::TABS_R.y,
        ui::TABS_R,
        &shared
    ));
    assert_eq!(ui::view(&shared), ui::MIXER_VIEW);
    // Drag the snare channel's punch cell up.
    let cell = ui::items(ui::MIXER_VIEW)
        .iter()
        .find(|i| i.param() == Some(bus_param(B_SNARE, B_PUNCH)))
        .unwrap()
        .rect();
    let (x, y) = rel(cell.cx(), cell.cy());
    let down = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    assert!(ui::mouse(ui::MAIN, down, x, y, ui::MAIN_R, &shared));
    assert!(ui::mouse(
        ui::MAIN,
        MouseEvent::Drag,
        x,
        y - 40.0,
        ui::MAIN_R,
        &shared
    ));
    assert!(ui::mouse(
        ui::MAIN,
        MouseEvent::Up,
        x,
        y - 40.0,
        ui::MAIN_R,
        &shared
    ));
    assert!(shared.get(bus_param(B_SNARE, B_PUNCH)) > 20.0);
    // Double click: back to the default.
    let dbl = MouseEvent::Down {
        button: 1,
        shift: false,
        double: true,
    };
    assert!(ui::mouse(ui::MAIN, dbl, x, y, ui::MAIN_R, &shared));
    assert_eq!(shared.get(bus_param(B_SNARE, B_PUNCH)), 0.0);
    let h = help::display_help(ui::MAIN, x, y, ui::MAIN_R, &shared).unwrap();
    assert_eq!(h, PARAMS[bus_param(B_SNARE, B_PUNCH)].help);
    // A drummer button.
    shared.scope[SC_VIEW].set(ui::HUMAN_VIEW as f32);
    let b = ui::items(ui::HUMAN_VIEW)
        .iter()
        .find(|i| matches!(i, ui::Item::Radio { p, v: 3, .. } if *p == DRUMMER))
        .unwrap()
        .rect();
    let (x, y) = rel(b.cx(), b.cy());
    assert!(ui::mouse(ui::MAIN, down, x, y, ui::MAIN_R, &shared));
    assert_eq!(shared.get(DRUMMER), 3.0);
    assert!(
        help::display_help(ui::MAIN, x, y, ui::MAIN_R, &shared)
            .unwrap()
            .len()
            < 40
    );
}

#[test]
fn the_browser_finds_kits_in_a_folder() {
    let dir = tmp("browse");
    dg_fixture(&dir.join("FixtureKit"), 0.2);
    std::fs::create_dir_all(dir.join("Empty")).unwrap();
    let found = ui::scan_kits(std::slice::from_ref(&dir));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(matches!(found[0].kind, ui::EntryKind::Kit("DRUMGIZMO")));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn builtin_kit_feeds_the_synthetic_room() {
    for sr in [48000.0f32, 44100.0] {
        let mut rig = Rig::new(sr, None);
        let o = rig.run(&[(0, on(38, 1.0)), (4000, on(36, 1.0))], 24000);
        let (snare, room) = (o.energy(Some(B_SNARE)), o.energy(Some(B_ROOM)));
        eprintln!("{sr}: snare {snare:.3} room {room:.5}");
        assert!(room > snare * 1e-3, "room {room} snare {snare}");
    }
}

#[test]
fn sfz_kits_from_nirux_audio_kits_load_and_are_listed() {
    // The format `nirux-audio kits` writes: one opcode a line, samples in
    // a folder elsewhere reached through a relative default_path, names
    // with spaces, General MIDI keys and the hi-hat choke.
    let dir = tmp("vintage");
    let rate = 44100;
    let machine = dir.join("Music/Drum-machines/Goth and Coldwave/Box 77");
    for (name, f) in [
        ("Kick 01", 60.0),
        ("Snare", 200.0),
        ("Hat C", 3000.0),
        ("Hat O", 3300.0),
    ] {
        put(
            &machine.join(format!("{name}.wav")),
            rate,
            16,
            false,
            &[hit(rate, f, 0.7, 0.3, 3)],
        );
    }
    let kits = dir.join("share/nirux-audio/drumkits/Vintage Goth and Coldwave");
    std::fs::create_dir_all(&kits).unwrap();
    let sfz = "// Box 77 for NIRUDRUMS (General MIDI drum keys)\n// generator: nirux-audio kits 1\n// hash: 0123456789abcdef\n<control>\ndefault_path=../../../../Music/Drum-machines/Goth and Coldwave/Box 77/\n\n<region>\nsample=Kick 01.wav\nkey=36\ngroup_label=Kick\nvolume=-6.0\n\n<region>\nsample=Snare.wav\nkey=38\ngroup_label=Snare\nvolume=-6.0\n\n<region>\nsample=Hat C.wav\nkey=42\ngroup_label=Hat closed\nvolume=-6.0\ngroup=2\n\n<region>\nsample=Hat O.wav\nkey=46\ngroup_label=Hat open\nvolume=-6.0\ngroup=1\noff_by=2\n";
    for k in 0..20 {
        std::fs::write(kits.join(format!("Box {k:02}.sfz")), sfz).unwrap();
    }
    let k = load(&kits.join("Box 00.sfz"), Mode::Never);
    assert_eq!(k.format, "SFZ");
    let kick = &k.instruments[k.key_map[36] as usize];
    assert_eq!(kick.art, Some(KICK));
    assert_eq!(kick.name, "Kick");
    assert!((kick.regions[0].gain - db_gain(-6.0)).abs() < 1e-4);
    assert!(k.key_map[38] != NONE && k.key_map[42] != NONE);
    let hho = &k.instruments[k.key_map[46] as usize];
    assert_eq!((hho.group, hho.off_by), (1, 2));
    // Every kit of the group folder is listed (not only the first 12).
    let found = ui::scan_kits(&[dir.join("share/nirux-audio/drumkits")]);
    assert_eq!(found.len(), 20, "{found:?}");
    assert_eq!(found[0].name, "Vintage Goth and Coldwave / Box 00");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 1.7.0 audit: an offline render from a fresh instance with its loader
/// and streamer (a project just opened, its kit named after the plugin
/// was made) is the same every time, streamed or preloaded, however the
/// loader's timing falls between the blocks.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    use niruaudio::plugin::{new_shared, Context, Plugin};
    let dir = tmp("offline");
    let kit = dg_fixture(&dir, 1.6).to_string_lossy().into_owned();
    let sr = 48000.0;
    let notes: Vec<(usize, NoteKind)> = (0..16)
        .map(|k| {
            (
                k * 2900 + 11,
                on([36u8, 38, 46, 38][k % 4], 0.5 + 0.03 * k as f32),
            )
        })
        .collect();
    for stream in [0.0, 1.0, 2.0] {
        let render = |pause_ms: u64| {
            let shared = new_shared::<NiruDrums>();
            shared.set(STREAM, stream);
            let mut p = <NiruDrums as Plugin>::new(sr, 512, shared.clone());
            // The project's kit arrives after the plugin was made.
            shared.set_string(0, &kit);
            let values = shared.snapshot();
            let mut out = Vec::new();
            let mut evs: Vec<Note> = Vec::with_capacity(16);
            let block = 256;
            for at in (0..48000 * 3).step_by(block) {
                evs.clear();
                for (t, k) in &notes {
                    if *t >= at && *t < at + block {
                        evs.push(Note {
                            offset: (*t - at) as u32,
                            kind: *k,
                            channel: 9,
                        });
                    }
                }
                let ctx = Context {
                    transport: Transport {
                        offline: true,
                        playing: true,
                        tempo: 120.0,
                        beats: Some(at as f64 / sr as f64 * 2.0),
                        ..Default::default()
                    },
                    shared: &shared,
                    sample_rate: sr,
                    notes: &evs,
                    block_offset: 0,
                    sidechain: None,
                };
                let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
                p.process(&values, &ctx, &mut l, &mut r);
                out.extend_from_slice(&l);
                out.extend_from_slice(&r);
                if pause_ms > 0 && at % (block * 16) == 0 {
                    std::thread::sleep(Duration::from_millis(pause_ms));
                }
            }
            out
        };
        let a = render(0);
        assert!(a.iter().any(|x| x.abs() > 1e-3), "stream {stream}: silent");
        for pause in [0, 3, 0, 15] {
            let b = render(pause);
            assert!(
                a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
                "stream {stream}: two offline renders differ (pause {pause} ms)"
            );
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
