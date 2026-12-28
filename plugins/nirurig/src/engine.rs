#![allow(clippy::needless_range_loop)]
//! The rig's signal path, and the loader thread that builds what the
//! audio thread must not (cab impulse responses, the NAM capture, pack
//! amps).
//!
//! Mono in, stereo out:
//!
//! INPUT (level, tuner tap, gate) -> PEDALS 1..4 -> AMP (or NAM capture)
//! -> LOOP 1..2 -> CAB with two mics -> MOD -> DELAY -> REVERB -> ROOM ->
//! TONE, WIDTH, OUTPUT.
//!
//! The pedals before the amp and the amp itself run oversampled (2x or
//! 4x, minimum-phase half-band filters: no latency). In DUAL the pedals
//! run once and feed two amps and two cabs, panned left and right.
use crate::amp::{AmpDsp, Knobs};
use crate::cabgen::{self, MicPlace};
use crate::delays::{Delay, Settings, Voice};
use crate::irverb::{length_key, length_share, IrBox, IrData, IrVerb};
use crate::nampedal::NamSlot;
use crate::packs::{capture_path, CaptureError, CaptureKind};
use crate::params::*;
use crate::pedals::Pedal;
use crate::timefx::{is_time, TimeSlot};
use crate::voicing::{builtin_amps, builtin_cabs, AmpVoicing, Tubes};
use niruaudio::dsp::oversample::{Oversampler, Oversampler2};
use niruaudio::dsp::{db_to_gain, Biquad, DenormalGuard, Shape};
use niruaudio::engines::nam::cab::{Convolver, Ir};
use niruaudio::engines::nam::engine::{AmpEngine, Mailbox};
use niruaudio::engines::{echo, modfx, verb};
use niruaudio::plugin::{Context, Transport};
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The DC blocker on every NAM capture's output (the NAM Capture amp and
/// RELIC), a one pole high pass, Hz.
pub const NAM_DC_HZ: f32 = 4.0;

/// Samples per inner block.
pub const CH: usize = 256;

// ---- Scope slots (what the editor shows) -------------------------------------
pub const SC_TUNE_W: usize = 0;
pub const SC_GATE: usize = 1;
pub const SC_NAM: usize = 2; // 0 none, 1 loaded, 2 failed
pub const SC_IR: usize = 3; // 0 none, 1 loaded, 2 failed
pub const SC_PACK_AMP: usize = 4;
pub const SC_PACK_CAB: usize = 5;
pub const SC_IN: usize = 6; // input peak, linear
pub const SC_AMP: usize = 7; // after the amp, linear
pub const SC_GEN: usize = 8; // bumped when a display must redraw
pub const SC_TUNE_RATE: usize = 9; // rate of the tuner ring
pub const SC_LATENCY: usize = 10;
pub const SC_PACKS_BAD: usize = 11; // packs that need a newer NIRURIG
pub const TUNE0: usize = 16;
pub const TUNE_LEN: usize = 2048;
/// Appended in 1.2, after the tuner ring: each slot's NAM pedal (0 none,
/// 1 loaded, 2 failed, 3 the pack capture is missing)
pub const SC_SLOT_NAM0: usize = TUNE0 + TUNE_LEN;
/// 1 while the NAM Capture amp plays the stand-in amp (its capture is
/// missing or failed).
pub const SC_NAM_FALLBACK: usize = SC_SLOT_NAM0 + SLOTS;
/// Appended in 1.3: each slot's GROTTO IR (0 none, 1 loaded, 2 failed, 3
/// the pack IR is missing) and the whole IR's length in seconds.
pub const SC_SLOT_IR0: usize = SC_NAM_FALLBACK + 1;
pub const SC_SLOT_IR_SECS0: usize = SC_SLOT_IR0 + SLOTS;
/// The post reverb's IR (space IR): its status and length.
pub const SC_REV_IR: usize = SC_SLOT_IR_SECS0 + SLOTS;
pub const SC_REV_IR_SECS: usize = SC_REV_IR + 1;
/// Appended in 1.4: the DUAL alignment in use (side B's lag in samples,
/// positive when B is later; B's polarity, 1 or -1).
pub const SC_ALIGN_LAG: usize = SC_REV_IR_SECS + 1;
pub const SC_ALIGN_SIGN: usize = SC_ALIGN_LAG + 1;
/// The live layer's slots (`crate::live`), after the engine's.
pub const SC_LIVE0: usize = SC_ALIGN_SIGN + 1;
/// Appended in nirux-audio 0.62.0: the built-in amp that stands in for a
/// missing capture (the `stand_in` text, as `params::stand_in_amp` reads
/// it), set by the loader.
pub const SC_STAND_IN: usize = SC_LIVE0 + crate::live::SC_LIVE_LEN;
/// Its level (dB, on Amp Level) while it stands in.
pub const SC_STAND_IN_DB: usize = SC_STAND_IN + 1;
pub const SCOPE_LEN: usize = SC_STAND_IN_DB + 1;
/// The built-in amp the NAM Capture amp plays while its capture is
/// missing or does not load, unless the `stand_in` text names another
/// (THAMES, on the preset's channel and knobs).
pub const NAM_STAND_IN: usize = 0;

/// Put what a `stand_in` text says in the scope slots (the loader, or
/// offline the block that needs it).
fn set_stand_in(shared: &Shared, text: &str) {
    let (a, db) = crate::params::stand_in_amp(text);
    shared.scope[SC_STAND_IN].set(a as f32);
    shared.scope[SC_STAND_IN_DB].set(db);
}

/// The stand-in amp `shared` says (THAMES unless `stand_in` names one).
pub fn stand_in_of(shared: &Shared) -> usize {
    (shared.scope[SC_STAND_IN].get().max(0.0) as usize).min(BUILTIN_AMPS - 1)
}

/// The status a capture's error shows (2 failed, 3 missing).
fn status_of(e: &CaptureError) -> f32 {
    match e {
        CaptureError::Empty => 0.0,
        CaptureError::Missing(_) => 3.0,
        CaptureError::Bad(_) => 2.0,
    }
}

/// The NAM Capture amp's capture: the pack capture when one is set, else
/// the user's file.
pub fn amp_capture_ref(strings: &dyn Fn(usize) -> String) -> String {
    let p = strings(STR_PACK_NAM);
    if p.trim().is_empty() {
        strings(STR_NAM)
    } else {
        p
    }
}

/// The User IR cab's impulse response: the pack IR when one is set, else
/// the user's file.
pub fn cab_ir_ref(strings: &dyn Fn(usize) -> String) -> String {
    let p = strings(STR_PACK_IR);
    if p.trim().is_empty() {
        strings(STR_IR)
    } else {
        p
    }
}

/// The file a NAM reference plays (a pack capture, or a file).
pub fn nam_file(r: &str) -> Result<String, CaptureError> {
    capture_path(r, CaptureKind::Nam).map(|p| p.to_string_lossy().into_owned())
}

/// Load the model a reference names, at `sr`.
pub fn load_nam(r: &str, sr: f32) -> Result<Box<NamBox>, CaptureError> {
    let f = nam_file(r)?;
    // Parsed once, through the preload cache (1.4).
    crate::live::nam_file(&f)
        .and_then(|file| niruaudio::engines::nam::engine::AmpEngine::new(&file, sr))
        .map(|eng| {
            Box::new(NamBox {
                eng,
                path: r.to_string(),
            })
        })
        .map_err(|e| CaptureError::Bad(format!("NAM: {e}")))
}

/// The IR a reference names, read through `cache` (the last one read):
/// a pack IR ("pack/stem") or a `.wav` file.
pub fn load_ir<'a>(
    cache: &'a mut Option<(String, Arc<IrData>)>,
    r: &str,
    sr: f32,
) -> Result<&'a IrData, CaptureError> {
    if cache.as_ref().is_some_and(|(c, _)| c == r) {
        return Ok(&cache.as_ref().unwrap().1);
    }
    *cache = None;
    let f = capture_path(r, CaptureKind::Ir)?;
    let data = crate::live::ir_data(&f.to_string_lossy(), sr)
        .map_err(|e| CaptureError::Bad(format!("IR: {e}")))?;
    *cache = Some((r.to_string(), data));
    Ok(&cache.as_ref().unwrap().1)
}

/// The post reverb's IR key: Decay in 10 ms steps.
pub fn rev_ir_key(values: &[f32]) -> i32 {
    (values[REV_DECAY] / 10.0).round() as i32
}

/// The share of an IR of `full` seconds the post reverb plays: Decay
/// trims it (all of it when Decay is as long or longer).
pub fn rev_ir_share(key: i32, full: f32) -> f32 {
    let ms = key as f32 * 10.0;
    if full <= 0.0 || ms >= full * 1000.0 {
        1.0
    } else {
        ms / (full * 1000.0)
    }
}

/// The sides a slot's pedals play (two in the loop, for DUAL).
pub fn slot_sides(s: usize) -> usize {
    if s < PRE_SLOTS {
        1
    } else {
        2
    }
}

/// What the cab's text slots hold, as a number the cab key compares (a
/// change of any other text slot leaves the cab alone).
pub fn cab_strings(strings: &dyn Fn(usize) -> String) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for i in [STR_IR, STR_PACK_CAB, STR_PACK_IR] {
        strings(i).hash(&mut h);
    }
    h.finish()
}

/// Everything that decides the cab impulse response.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CabKey {
    pub cab: [usize; 2],
    pub dual: bool,
    pub mics: [[i32; 4]; 2],
    pub blend: i32,
    /// The cab's text slots (the user IR, a pack cab, a pack IR), hashed
    /// (`cab_strings`).
    pub sgen: u64,
}

fn q(v: f32, step: f32) -> i32 {
    (v / step).round() as i32
}

impl CabKey {
    pub fn from(v: &dyn Fn(usize) -> f32, sgen: u64) -> CabKey {
        let ci = |x: f32| (x.max(0.0) as usize).min(CABS.len() - 1);
        let dual = v(DUAL) > 0.5;
        CabKey {
            cab: [ci(v(CAB)), if dual { ci(v(CAB_B)) } else { ci(v(CAB)) }],
            dual,
            mics: [
                [
                    v(MIC_A) as i32,
                    q(v(MIC_A_POS), 0.5),
                    q(v(MIC_A_DIST), 0.1),
                    q(v(MIC_A_AXIS), 0.5),
                ],
                [
                    v(MIC_B) as i32,
                    q(v(MIC_B_POS), 0.5),
                    q(v(MIC_B_DIST), 0.1),
                    q(v(MIC_B_AXIS), 0.5),
                ],
            ],
            blend: q(v(MIC_BLEND), 0.5),
            sgen,
        }
    }

    fn uses_strings(&self) -> bool {
        self.cab.iter().any(|&c| c == CAB_USER || c == CAB_PACK)
    }

    /// Equal for the audio thread's purposes (the strings generation only
    /// counts when a cab reads a string).
    pub fn same(&self, o: &CabKey) -> bool {
        self.cab == o.cab
            && self.dual == o.dual
            && self.mics == o.mics
            && self.blend == o.blend
            && (!self.uses_strings() || self.sgen == o.sgen)
    }
}

/// A finished cab: the convolver and its level correction per side.
pub struct CabIr {
    pub conv: Convolver,
    pub gain: [f32; 2],
    pub stereo: bool,
    pub key: CabKey,
    /// Per side: 0 a model, 1 a user IR, 2 a failed user IR.
    pub status: [u8; 2],
}

fn mic_place(m: [i32; 4]) -> MicPlace {
    MicPlace {
        mic: cabgen::Mic::from_index(m[0].max(0) as usize),
        pos: m[1] as f32 * 0.5 / 100.0,
        dist_cm: m[2] as f32 * 0.1,
        axis: m[3] as f32 * 0.5 / 100.0,
    }
}

fn read_ir(path: &str, sr: f32) -> Result<Vec<f32>, String> {
    // Read once, through the preload cache (1.4).
    crate::live::wav_mono(path, sr).map(|d| d.to_vec())
}

/// Build one side's impulse response. `strings` reads a text slot.
fn side_ir(
    key: &CabKey,
    side: usize,
    sr: f32,
    strings: &dyn Fn(usize) -> String,
) -> (Option<Vec<f32>>, u8) {
    let a = mic_place(key.mics[0]);
    let b = mic_place(key.mics[1]);
    let blend = key.blend as f32 * 0.5 / 100.0;
    let c = key.cab[side];
    if c < BUILTIN_CABS {
        return (
            Some(cabgen::generate(&builtin_cabs()[c], &a, &b, blend, sr)),
            0,
        );
    }
    match c {
        CAB_USER => {
            let r = cab_ir_ref(strings);
            if r.is_empty() {
                return (None, 0);
            }
            if crate::packs::is_file_ref(&r, CaptureKind::Ir) || strings(STR_PACK_IR).is_empty() {
                return match read_ir(&r, sr) {
                    Ok(h) => (Some(h), 1),
                    Err(_) => (None, 2),
                };
            }
            // A pack IR: when it is missing (not fetched yet) or does not
            // read, the generated British 4x12 plays in its place.
            let stand_in = || Some(cabgen::generate(&builtin_cabs()[0], &a, &b, blend, sr));
            match capture_path(&r, CaptureKind::Ir) {
                Ok(f) => match read_ir(&f.to_string_lossy(), sr) {
                    Ok(h) => (Some(h), 1),
                    Err(_) => (stand_in(), 2),
                },
                Err(e) => (stand_in(), status_of(&e).max(2.0) as u8),
            }
        }
        CAB_PACK => match crate::packs::find_cab(&strings(STR_PACK_CAB)) {
            Ok((cab, Some(ir))) => match read_ir(&ir.to_string_lossy(), sr) {
                Ok(h) => (Some(h), 1),
                Err(_) => (Some(cabgen::generate(&cab, &a, &b, blend, sr)), 2),
            },
            Ok((cab, None)) => (Some(cabgen::generate(&cab, &a, &b, blend, sr)), 0),
            Err(_) => (None, 2),
        },
        _ => (None, 0), // Off
    }
}

/// Build the whole cab (both sides) for `key`. None: no cab (Off).
pub fn build_cab(key: &CabKey, sr: f32, strings: &dyn Fn(usize) -> String) -> Option<CabIr> {
    let (a, sa) = side_ir(key, 0, sr, strings);
    let (b, sb) = if key.dual && key.cab[1] != key.cab[0] {
        side_ir(key, 1, sr, strings)
    } else {
        (a.clone(), sa)
    };
    if a.is_none() && b.is_none() {
        return None;
    }
    // A side without a cab passes the amp through (a short unit impulse).
    let unit = || {
        let mut v = vec![0.0f32; 1];
        v[0] = 1.0;
        v
    };
    let stereo = key.dual;
    let ha = a.unwrap_or_else(unit);
    let hb = b.unwrap_or_else(unit);
    let chans = if stereo { vec![ha, hb] } else { vec![ha] };
    let ir = Ir::new(chans, sr);
    let ga = 1.0 / cabgen::pink_gain(&ir.left, sr);
    let gb = 1.0 / cabgen::pink_gain(&ir.right, sr);
    Some(CabIr {
        conv: Convolver::new(&ir),
        gain: [ga, gb],
        stereo,
        key: *key,
        status: [sa, sb],
    })
}

/// A loaded NAM capture.
pub struct NamBox {
    pub eng: AmpEngine,
    pub path: String,
}

/// A loaded pack amp.
pub struct PackAmp {
    pub v: AmpVoicing,
    pub r: String,
}

/// What the loader delivers.
#[derive(Default)]
pub struct Mail {
    pub cab: Mailbox<CabIr>,
    pub nam: Mailbox<NamBox>,
    pub pack_amp: Mailbox<PackAmp>,
    /// Each slot's NAM pedal (1.2).
    pub slot_nam: [Mailbox<NamBox>; SLOTS],
    /// Each slot's GROTTO IR and the post reverb's IR (1.3).
    pub slot_ir: [Mailbox<IrBox>; SLOTS],
    pub post_ir: Mailbox<IrBox>,
    /// Where the loader reads the values and text slots (1.4: the live
    /// layer moves a rig between the host's state and its own stage);
    /// None: the state it was started with.
    src: std::sync::Mutex<Option<Arc<Shared>>>,
    /// The loader does nothing while set (a rig ringing out its tails on
    /// the values it had, or waiting as the spare).
    pub frozen: AtomicBool,
    /// Bumped at the end of every pass of the loader.
    pub passes: std::sync::atomic::AtomicU64,
}

impl Mail {
    /// Read from `s` from the next pass on (not on the audio thread).
    pub fn set_source(&self, s: Arc<Shared>) {
        *self.src.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
    }

    fn source(&self) -> Option<Arc<Shared>> {
        self.src.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether a delivery waits for the audio thread.
    pub fn pending(&self) -> bool {
        self.cab.pending()
            || self.nam.pending()
            || self.pack_amp.pending()
            || self.slot_nam.iter().any(|m| m.pending())
            || self.slot_ir.iter().any(|m| m.pending())
            || self.post_ir.pending()
    }
}

pub struct Loader {
    quit: Arc<AtomicBool>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

/// Start the loader for an instance at `sr`.
pub fn spawn(base: Arc<Shared>, sr: f32, mail: Arc<Mail>, first: CabKey) -> Loader {
    let quit = Arc::new(AtomicBool::new(false));
    let q = quit.clone();
    let run = move || {
        let shared = base.clone();
        let problems = crate::packs::link_presets();
        shared.scope[SC_PACKS_BAD].set(problems.len() as f32);
        if let Some(p) = problems.first() {
            shared.set_status(p);
        }
        let mut cab_key = first;
        let mut seen_gen = u64::MAX;
        let mut nam_path = String::new();
        let mut pack_amp = String::new();
        let mut slot_refs: [String; SLOTS] = Default::default();
        let mut ir_refs: [(String, i32); SLOTS] = Default::default();
        let mut ir_cache: [Option<(String, Arc<IrData>)>; SLOTS] = Default::default();
        let mut rev_ref: (String, i32) = Default::default();
        let mut rev_cache: Option<(String, Arc<IrData>)> = None;
        // A missing capture is looked for again now and then (it may be
        // fetched while the rig plays).
        let mut recheck = 0u32;
        while !q.load(Ordering::Acquire) {
            if mail.frozen.load(Ordering::Acquire) {
                mail.passes.fetch_add(1, Ordering::AcqRel);
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            let src = mail.source();
            let shared: &Shared = src.as_deref().unwrap_or(&shared);
            let g = shared.strings_gen.load(Ordering::Acquire);
            let get = |i: usize| shared.get(i);
            let strings = |i: usize| shared.string(i);
            recheck += 1;
            let again = recheck % 130 == 0; // about every two seconds
            let key = CabKey::from(&get, cab_strings(&strings));
            let cab_missing = shared.scope[SC_IR].get() >= 3.0;
            if !key.same(&cab_key) || (again && cab_missing) {
                cab_key = key;
                let built = build_cab(&key, sr, &strings);
                shared.scope[SC_IR].set(match built.as_ref().map(|c| c.status) {
                    Some(s) if s.contains(&3) => 3.0,
                    Some(s) if s.contains(&2) => 2.0,
                    Some(s) if s.contains(&1) => 1.0,
                    _ => 0.0,
                });
                mail.cab.post(built.map(Box::new));
                bump(shared);
            }
            // The NAM pedals: a slot's capture is loaded while the slot
            // holds a NAM pedal.
            let vals = shared.snapshot();
            for s in 0..SLOTS {
                let is_nam = vals.len() == COUNT && slot_kind(&vals, s) == Kind::NamPedal;
                let r = if is_nam {
                    shared.string(slot_nam(s))
                } else {
                    String::new()
                };
                let st = &shared.scope[SC_SLOT_NAM0 + s];
                if r == slot_refs[s] && !(again && st.get() >= 3.0) {
                    continue;
                }
                slot_refs[s] = r.clone();
                if r.trim().is_empty() {
                    st.set(0.0);
                    mail.slot_nam[s].post(None);
                } else {
                    match load_nam(&r, sr) {
                        Ok(m) => {
                            st.set(1.0);
                            mail.slot_nam[s].post(Some(m));
                        }
                        Err(e) => {
                            if st.get() != status_of(&e) {
                                shared.set_status(&e.text());
                            }
                            st.set(status_of(&e));
                            mail.slot_nam[s].post(None);
                        }
                    }
                }
                bump(shared);
            }
            // The GROTTO pedals and the post reverb's IR space: an IR is
            // built for its LENGTH (or Decay) while the slot holds one.
            for s in 0..=SLOTS {
                let post = s == SLOTS;
                let (r, key, share_of): (String, i32, Box<dyn Fn(f32) -> f32>) =
                    if vals.len() != COUNT {
                        (String::new(), 0, Box::new(|_| 1.0))
                    } else if post {
                        if vals[REV_SPACE].max(0.0) as usize == REV_IR {
                            let key = rev_ir_key(&vals);
                            (
                                shared.string(STR_REV_IR),
                                key,
                                Box::new(move |full| rev_ir_share(key, full)),
                            )
                        } else {
                            (String::new(), 0, Box::new(|_| 1.0))
                        }
                    } else if slot_kind(&vals, s) == Kind::IrVerb {
                        let k = vals[slot_base(s) + S_A];
                        (
                            shared.string(slot_ir(s)),
                            length_key(k),
                            Box::new(move |_| length_share(k)),
                        )
                    } else {
                        (String::new(), 0, Box::new(|_| 1.0))
                    };
                let (st, secs, have, cache, mbox, sides) = if post {
                    (
                        &shared.scope[SC_REV_IR],
                        &shared.scope[SC_REV_IR_SECS],
                        &mut rev_ref,
                        &mut rev_cache,
                        &mail.post_ir,
                        2,
                    )
                } else {
                    (
                        &shared.scope[SC_SLOT_IR0 + s],
                        &shared.scope[SC_SLOT_IR_SECS0 + s],
                        &mut ir_refs[s],
                        &mut ir_cache[s],
                        &mail.slot_ir[s],
                        slot_sides(s),
                    )
                };
                if have.0 == r && have.1 == key && !(again && st.get() >= 3.0) {
                    continue;
                }
                *have = (r.clone(), key);
                if r.trim().is_empty() {
                    st.set(0.0);
                    secs.set(0.0);
                    *cache = None;
                    mbox.post(None);
                } else {
                    match load_ir(cache, &r, sr) {
                        Ok(data) => {
                            let b = IrBox::build(data, share_of(data.secs()), sides, &r, key);
                            st.set(1.0);
                            secs.set(data.secs());
                            mbox.post(Some(b));
                        }
                        Err(e) => {
                            if st.get() != status_of(&e) {
                                shared.set_status(&e.text());
                            }
                            st.set(status_of(&e));
                            secs.set(0.0);
                            mbox.post(None);
                        }
                    }
                }
                bump(shared);
            }
            let nam_missing = shared.scope[SC_NAM].get() >= 3.0;
            if g != seen_gen || (again && nam_missing) {
                seen_gen = g;
                set_stand_in(shared, &shared.string(STR_STAND_IN));
                let path = amp_capture_ref(&strings);
                if path != nam_path || (again && nam_missing) {
                    nam_path = path.clone();
                    if path.is_empty() {
                        shared.scope[SC_NAM].set(0.0);
                        mail.nam.post(None);
                    } else {
                        match load_nam(&path, sr) {
                            Ok(m) => {
                                shared.scope[SC_NAM].set(1.0);
                                mail.nam.post(Some(m));
                            }
                            Err(e) => {
                                if shared.scope[SC_NAM].get() != status_of(&e) {
                                    shared.set_status(&e.text());
                                }
                                shared.scope[SC_NAM].set(status_of(&e));
                                mail.nam.post(None);
                            }
                        }
                    }
                    bump(shared);
                }
                let r = shared.string(STR_PACK_AMP);
                if r != pack_amp {
                    pack_amp = r.clone();
                    match crate::packs::find_amp(&r) {
                        Ok(v) => {
                            shared.scope[SC_PACK_AMP].set(1.0);
                            mail.pack_amp.post(Some(Box::new(PackAmp { v, r })));
                        }
                        Err(e) => {
                            shared.scope[SC_PACK_AMP].set(if r.is_empty() { 0.0 } else { 2.0 });
                            if !r.is_empty() {
                                shared.set_status(&e);
                            }
                            mail.pack_amp.post(None);
                        }
                    }
                    bump(shared);
                }
            }
            mail.cab.collect();
            mail.nam.collect();
            mail.pack_amp.collect();
            for m in &mail.slot_nam {
                m.collect();
            }
            for m in &mail.slot_ir {
                m.collect();
            }
            mail.post_ir.collect();
            mail.passes.fetch_add(1, Ordering::AcqRel);
            // Quicker while a rig is made ready for a switch (1.4).
            std::thread::sleep(Duration::from_millis(if src.is_some() { 4 } else { 15 }));
        }
    };
    if std::thread::Builder::new()
        .name("nirurig-loader".into())
        .spawn(run)
        .is_err()
    {
        quit.store(true, Ordering::Release);
    }
    Loader { quit }
}

fn bump(shared: &Shared) {
    let g = &shared.scope[SC_GEN];
    g.set(g.get() + 1.0);
}

/// A gain that follows its target per sample.
#[derive(Clone, Copy, Debug)]
struct Sm {
    v: f32,
    k: f32,
}

impl Sm {
    fn new(sr: f32, ms: f32, v: f32) -> Sm {
        Sm {
            v,
            k: 1.0 - (-1.0 / (ms * 0.001 * sr)).exp(),
        }
    }
    #[inline]
    fn next(&mut self, t: f32) -> f32 {
        self.v += self.k * (t - self.v);
        self.v
    }
}

fn values_of(p: &[niruaudio::param::ParamInfo]) -> Vec<f32> {
    p.iter().map(|i| i.default).collect()
}

/// A loop slot's modulation pedal on the shared modulation engine.
/// A slot's tempo sync as the pedals use it: the note value's length in
/// quarter notes, the tempo, and the song position when the host plays.
#[derive(Clone, Copy, Debug)]
pub struct SlotSync {
    pub beats: f64,
    pub bpm: f64,
    pub song: Option<f64>,
}

impl SlotSync {
    /// Slot `s`'s sync for a pedal of `kind` (None: off, or not a pedal
    /// that syncs).
    pub fn of(values: &[f32], s: usize, kind: Kind, t: &Transport) -> Option<SlotSync> {
        let i = slot_sync_index(values, s);
        (i > 0 && syncs(kind)).then(|| SlotSync {
            beats: sync_beats(i),
            bpm: t.bpm(),
            song: if t.playing { t.beats } else { None },
        })
    }

    /// The note value in ms (a delay's time).
    pub fn ms(&self) -> f32 {
        (self.beats * 60000.0 / self.bpm.max(1.0)) as f32
    }

    /// One cycle per note value, in Hz (a modulation's rate).
    pub fn hz(&self) -> f32 {
        (self.bpm.max(1.0) / 60.0 / self.beats) as f32
    }

    /// Where in the note's cycle the song is (0..1), when the host plays.
    pub fn phase(&self) -> Option<f32> {
        self.song.map(|b| (b / self.beats).rem_euclid(1.0) as f32)
    }
}

/// The modulation engine's own note value for `beats` (it locks its LFO
/// to the song), when it has one.
fn modfx_sync(beats: f64) -> Option<usize> {
    modfx::params::SYNC_BEATS
        .iter()
        .position(|b| *b > 0.0 && (b - beats).abs() < 1e-9)
}

fn loop_mod_values(v: &mut [f32], kind: Kind, k: [f32; 4], sync: Option<SlotSync>) {
    use modfx::params as m;
    let [a, b, c, d] = k.map(|x| (x / 100.0).clamp(0.0, 1.0));
    v[m::MODE] = match kind {
        Kind::Chorus => m::CHORUS,
        Kind::Flanger => m::FLANGER,
        Kind::Phaser => m::PHASER,
        _ => m::TREMOLO,
    } as f32;
    v[m::RATE] = 0.05 * 160f32.powf(a);
    v[m::DEPTH] = 100.0 * b;
    v[m::MIX] = 100.0 * c;
    v[m::OUTPUT] = 0.0;
    match kind {
        Kind::Chorus => v[m::TONE] = -100.0 + 200.0 * d,
        Kind::Flanger | Kind::Phaser => v[m::FEEDBACK] = 90.0 * d,
        _ => v[m::SHAPE] = (d * 5.0).round(),
    }
    // Tempo sync (1.3): the engine's note value (locked to the song) or,
    // for 1/2 D and 1/16 D which it lacks, the rate of the note value.
    v[m::SYNC] = 0.0;
    if let Some(sy) = sync {
        match modfx_sync(sy.beats) {
            Some(i) => v[m::SYNC] = i as f32,
            None => v[m::RATE] = sy.hz(),
        }
    }
}

/// The rig.
pub struct Engine {
    sr: f32,
    shared: Arc<Shared>,
    mail: Arc<Mail>,
    _loader: Option<Loader>,
    factor: usize,
    os1: Oversampler,
    os2: Oversampler2,
    pre: [Pedal; PRE_SLOTS],
    /// The time pedals (delays, reverbs) of the slots before the amp
    /// (mono) and in the loop (two channels for DUAL).
    tpre: [TimeSlot; PRE_SLOTS],
    tloop: [TimeSlot; LOOP_SLOTS],
    /// The NAM pedals (1.2) of the slots before the amp and in the loop.
    npre: [NamSlot; PRE_SLOTS],
    nloop: [NamSlot; LOOP_SLOTS],
    /// Offline: the reference each slot last loaded (or tried).
    slot_tried: [String; SLOTS],
    loops: [[Pedal; 2]; LOOP_SLOTS],
    loop_fx: [modfx::fx::Fx; LOOP_SLOTS],
    loop_vals: [Vec<f32>; LOOP_SLOTS],
    loop_mix: [Sm; LOOP_SLOTS],
    amps: [AmpDsp; 2],
    pack_amp: Option<Box<PackAmp>>,
    pack_gen: u64,
    nam: Option<Box<NamBox>>,
    nam_old: Option<Box<NamBox>>,
    /// The GAIN knob's input drive into a NAM capture, per side.
    nam_drive: [f32; 2],
    /// A DC blocker on the capture's output, per side (1.3).
    nam_dc: [crate::amp::Hp1; 2],
    /// The NAM Capture amp plays the stand-in amp (its capture is missing
    /// or failed), and whether it should (applied under the switch fade).
    nam_fallback: bool,
    fallback_want: bool,
    // 1.7.0 timing
    /// A capture was named when the instance was made and none has been
    /// delivered (or tried) yet: the latency reported meanwhile is the
    /// nominal one (a 48 kHz model at this rate, as NIRUNAM reports), so
    /// the host compensates from the start.
    nam_coming: bool,
    /// Offline: the amp capture last loaded or tried.
    nam_tried: String,
    cab: Option<Box<CabIr>>,
    cab_old: Option<Box<CabIr>>,
    fade: usize,
    cab_filt: [[Biquad; 2]; 2],
    cab_lohi: (f32, f32),
    gate: crate::fx::Gate,
    room: crate::fx::Room,
    tilt: crate::fx::Tilt,
    modfx: modfx::fx::Fx,
    mod_vals: Vec<f32>,
    mod_wet: Sm,
    echo: echo::echo::Echo,
    echo_vals: Vec<f32>,
    dly_send: Sm,
    dly_quiet: usize,
    /// The post delay's Ambient and Modern modes (the rig's delay engine).
    post_dly: Delay,
    post_set: Settings,
    post_send: Sm,
    post_quiet: usize,
    /// The echo engine's mode while Ambient or Modern plays (its tail
    /// rings out in the mode it had).
    echo_mode: f32,
    verb: verb::reverb::Reverb,
    verb_vals: Vec<f32>,
    rev_send: Sm,
    rev_quiet: usize,
    /// The reverb engine's space while the IR space plays (its tail rings
    /// out in the space it had).
    verb_space: f32,
    /// The tempo of the last block (for the host's tail of synced pedals).
    bpm: f64,
    /// The post reverb's IR space (1.3).
    post_ir: IrVerb,
    ir_send: Sm,
    ir_quiet: usize,
    /// Offline: what each GROTTO (and, last, the post IR) last built or
    /// tried, and the IR it read.
    ir_tried: [(String, i32); SLOTS + 1],
    ir_cache: [Option<(String, Arc<IrData>)>; SLOTS + 1],
    input: Sm,
    out: Sm,
    width: Sm,
    mute: Sm,
    /// The switches that rebuild a circuit (amp, amp B, channel,
    /// quality, dual) as the audio path uses them: a change fades the
    /// amp path out, is applied in silence and fades back in.
    applied: [f32; SWITCHES.len()],
    /// The values the path runs on (the host's, with `applied` over them).
    run: Vec<f32>,
    /// Where the switch fade is: 1 open, 0 closed.
    sw_pos: f32,
    sw_dir: i8,
    sw_out: f32,
    sw_in: f32,
    /// A capture or pack amp from the loader, waiting for the fade.
    nam_next: Option<Box<NamBox>>,
    pack_next: Option<Box<PackAmp>>,
    /// The cab filters' frequencies as they glide, and how much of each runs.
    cab_lo_s: f32,
    cab_hi_s: f32,
    cab_lo_w: Sm,
    cab_hi_w: Sm,
    cab_designed: bool,
    primed: bool,
    /// Lines the two sides of DUAL up (1.4).
    align: crate::align::Aligner,
    align_used: bool,
    // Tuner tap.
    tune_lp: f32,
    tune_lpk: f32,
    tune_dec: usize,
    tune_cnt: usize,
    tune_w: usize,
    // Scratch.
}

const FADE_LEN: usize = 1024;

/// The stepped parameters that rebuild a circuit.
const SWITCHES: [usize; 5] = [AMP, AMP_B, CHANNEL, QUALITY, DUAL];
/// The switch fade: out, then in (ms).
const SW_OUT_MS: f32 = 8.0;
const SW_IN_MS: f32 = 18.0;

/// The voicing of amp `a` (a built-in one or the pack amp, or the stand-in
/// for a NAM capture that is missing), with the generation
/// `AmpDsp::configure` keys on.
fn voicing_of(
    pack: &Option<Box<PackAmp>>,
    pack_gen: u64,
    a: usize,
    fallback: Option<usize>,
) -> Option<(&AmpVoicing, u64)> {
    if a < BUILTIN_AMPS {
        Some((&builtin_amps()[a], a as u64))
    } else if let (AMP_NAM, Some(s)) = (a, fallback) {
        Some((&builtin_amps()[s], s as u64))
    } else if a == AMP_PACK {
        pack.as_ref().map(|p| (&p.v, pack_gen))
    } else {
        None
    }
}

impl Engine {
    /// `loader`: start the loader thread (false in tests that render
    /// offline only).
    pub fn new(sr: f32, shared: Arc<Shared>, loader: bool) -> Engine {
        let _ = builtin_amps();
        let _ = builtin_cabs();
        let values = shared.snapshot();
        let get = |i: usize| values.get(i).copied().unwrap_or(PARAMS[i].default);
        let strings = |i: usize| shared.string(i);
        let key = CabKey::from(&get, cab_strings(&strings));
        let cab = build_cab(&key, sr, &strings).map(Box::new);
        let nam_coming = !amp_capture_ref(&strings).trim().is_empty();
        let mail = Arc::new(Mail::default());
        let _loader = loader.then(|| spawn(shared.clone(), sr, mail.clone(), key));
        let max = sr * 4.0;
        let factor = 4;
        let os_sr = sr * factor as f32;
        let mut os1 = Oversampler::new();
        os1.set_factor(factor);
        let mut os2 = Oversampler2::new();
        os2.set_factor(factor);
        let dec = ((sr / 12000.0).round() as usize).max(1);
        shared.scope[SC_TUNE_RATE].set(sr / dec as f32);
        let mut e = Engine {
            sr,
            shared,
            mail,
            _loader,
            factor,
            os1,
            os2,
            pre: std::array::from_fn(|_| Pedal::new(os_sr, max)),
            tpre: std::array::from_fn(|_| TimeSlot::new(sr, 1)),
            tloop: std::array::from_fn(|_| TimeSlot::new(sr, 2)),
            npre: std::array::from_fn(|_| NamSlot::new(sr, 1)),
            nloop: std::array::from_fn(|_| NamSlot::new(sr, 2)),
            slot_tried: Default::default(),
            loops: std::array::from_fn(|_| [Pedal::new(sr, sr), Pedal::new(sr, sr)]),
            loop_fx: std::array::from_fn(|_| modfx::fx::Fx::new(sr)),
            loop_vals: std::array::from_fn(|_| values_of(&modfx::params::PARAMS)),
            loop_mix: [Sm::new(sr, 10.0, 0.0); LOOP_SLOTS],
            amps: [AmpDsp::new(os_sr, sr), AmpDsp::new(os_sr, sr)],
            pack_amp: None,
            pack_gen: 1000,
            nam: None,
            nam_old: None,
            nam_drive: [1.0; 2],
            nam_dc: {
                let mut h = crate::amp::Hp1::default();
                h.set(sr, NAM_DC_HZ);
                [h; 2]
            },
            nam_fallback: false,
            fallback_want: false,
            nam_coming,
            nam_tried: String::new(),
            cab,
            cab_old: None,
            fade: 0,
            cab_filt: [[Biquad::default(); 2]; 2],
            cab_lohi: (-1.0, -1.0),
            gate: crate::fx::Gate::new(sr),
            room: crate::fx::Room::new(sr),
            tilt: crate::fx::Tilt::new(sr),
            modfx: modfx::fx::Fx::new(sr),
            mod_vals: values_of(&modfx::params::PARAMS),
            mod_wet: Sm::new(sr, 15.0, 0.0),
            echo: echo::echo::Echo::with_max(sr, crate::delays::MAX_MS),
            echo_vals: values_of(&echo::params::PARAMS),
            dly_send: Sm::new(sr, 10.0, 0.0),
            dly_quiet: usize::MAX,
            post_dly: Delay::new(sr, 2),
            post_set: Settings::default(),
            post_send: Sm::new(sr, 10.0, 0.0),
            post_quiet: usize::MAX,
            echo_mode: 0.0,
            verb: verb::reverb::Reverb::new(sr),
            verb_vals: values_of(&verb::params::PARAMS),
            rev_send: Sm::new(sr, 10.0, 0.0),
            rev_quiet: usize::MAX,
            verb_space: PARAMS[REV_SPACE].default,
            bpm: 120.0,
            post_ir: IrVerb::new(sr, 2),
            ir_send: Sm::new(sr, 10.0, 0.0),
            ir_quiet: usize::MAX,
            ir_tried: Default::default(),
            ir_cache: Default::default(),
            input: Sm::new(sr, 15.0, 1.0),
            out: Sm::new(sr, 15.0, 1.0),
            width: Sm::new(sr, 20.0, 1.0),
            mute: Sm::new(sr, 10.0, 1.0),
            applied: [0.0; SWITCHES.len()],
            run: vec![0.0; COUNT],
            sw_pos: 1.0,
            sw_dir: 0,
            sw_out: 1.0 / (SW_OUT_MS * 0.001 * sr),
            sw_in: 1.0 / (SW_IN_MS * 0.001 * sr),
            nam_next: None,
            pack_next: None,
            cab_lo_s: 20.0,
            cab_hi_s: 20000.0,
            cab_lo_w: Sm::new(sr, 10.0, 0.0),
            cab_hi_w: Sm::new(sr, 10.0, 0.0),
            cab_designed: false,
            primed: false,
            align: crate::align::Aligner::new(sr),
            align_used: false,
            tune_lp: 0.0,
            tune_lpk: 1.0 - (-2.0 * std::f32::consts::PI * 1500.0 / sr).exp(),
            tune_dec: dec,
            tune_cnt: 0,
            tune_w: 0,
        };
        // The first block starts from the saved values, not from a glide.
        let v = e.shared.snapshot();
        if v.len() == COUNT {
            e.input.v = db_to_gain(v[INPUT]);
            e.out.v = db_to_gain(v[OUTPUT]);
            e.width.v = v[WIDTH] / 100.0;
            for (a, i) in e.applied.iter_mut().zip(SWITCHES) {
                *a = v[i];
            }
            e.cab_lo_s = v[CAB_LOW].max(20.0);
            e.cab_hi_s = v[CAB_HIGH].min(sr * 0.45);
        } else {
            for (a, i) in e.applied.iter_mut().zip(SWITCHES) {
                *a = PARAMS[i].default;
            }
        }
        e
    }

    pub fn reset(&mut self) {
        self.os1.reset();
        self.os2.reset();
        for p in &mut self.pre {
            p.reset();
        }
        for t in self.tpre.iter_mut().chain(self.tloop.iter_mut()) {
            t.reset();
        }
        for n in self.npre.iter_mut().chain(self.nloop.iter_mut()) {
            n.reset();
        }
        self.post_dly.reset();
        for l in &mut self.loops {
            for p in l {
                p.reset();
            }
        }
        for f in &mut self.loop_fx {
            f.reset();
        }
        for a in &mut self.amps {
            a.reset();
        }
        for d in &mut self.nam_dc {
            d.reset();
        }
        if let Some(c) = &mut self.cab {
            c.conv.reset();
        }
        for side in &mut self.cab_filt {
            for b in side {
                b.reset();
            }
        }
        self.gate.reset();
        self.room.reset();
        self.tilt.reset();
        self.modfx.reset();
        self.echo.reset();
        self.verb.reset();
        self.post_ir.reset();
        self.align.reset();
    }

    /// The latency the host must compensate (a NAM capture at a rate
    /// other than the host's).
    pub fn latency(&self, values: &[f32]) -> u32 {
        let uses_nam = values.get(AMP).is_some_and(|a| *a as usize == AMP_NAM)
            || (values.get(DUAL).is_some_and(|d| *d > 0.5)
                && values.get(AMP_B).is_some_and(|a| *a as usize == AMP_NAM));
        let amp = match (&self.nam, uses_nam) {
            (Some(n), true) => n.eng.latency as u32,
            // 1.7.0 timing: a capture on its way reports the nominal
            // latency (what most captures, at 48 kHz, will have).
            (None, true) if self.nam_coming && self.nam_next.is_none() => {
                niruaudio::engines::nam::resample::pair_latency(
                    self.sr.round() as u32,
                    niruaudio::engines::nam::engine::NOMINAL_RATE,
                ) as u32
            }
            (None, true) => self
                .nam_next
                .as_ref()
                .map(|n| n.eng.latency as u32)
                .unwrap_or(0),
            _ => 0,
        };
        // A NAM pedal's model in the chain adds its own.
        let pedals: u32 = self
            .npre
            .iter()
            .chain(self.nloop.iter())
            .map(|n| n.latency())
            .sum();
        amp + pedals
    }

    fn voicing(&self, a: usize) -> Option<(&AmpVoicing, u64)> {
        voicing_of(&self.pack_amp, self.pack_gen, a, self.stand_in())
    }

    /// The amp standing in for the capture, while it does.
    fn stand_in(&self) -> Option<usize> {
        self.nam_fallback.then(|| stand_in_of(&self.shared))
    }

    /// Tests: put a model in slot `s`'s NAM pedal now.
    #[cfg(test)]
    pub fn put_slot_model(&mut self, s: usize, m: Option<Box<NamBox>>) {
        self.nam_slot(s).set_now(m);
    }

    /// Write the editor's state and read the loader's statuses in `s`
    /// from now on (1.4, the live layer's switch). Audio thread: the old
    /// state is only let go (the live layer holds it), never freed here.
    pub fn set_shared(&mut self, s: Arc<Shared>) {
        let old = std::mem::replace(&mut self.shared, s);
        if Arc::strong_count(&old) > 1 {
            drop(old);
        } else {
            std::mem::forget(old);
        }
    }

    /// Nothing waits (no delivery, capture or IR for a fade, no fade
    /// running): the rig plays what its values say.
    pub fn settled(&self) -> bool {
        !self.mail.pending()
            && self.nam_next.is_none()
            && self.pack_next.is_none()
            && self.fallback_want == self.nam_fallback
            && self.sw_dir == 0
            && self.sw_pos >= 1.0
            && self.fade == 0
            && self
                .npre
                .iter()
                .chain(self.nloop.iter())
                .all(|n| !n.pending && n.next.is_none())
            && self
                .tpre
                .iter()
                .chain(self.tloop.iter())
                .map(|t| &t.ir)
                .chain([&self.post_ir])
                .all(|p| !p.pending)
    }

    /// The loader's mailboxes (tests, and the live layer's switch).
    pub fn mailboxes(&self) -> Arc<Mail> {
        self.mail.clone()
    }

    /// The time pedals by slot.
    fn time_slot(&mut self, s: usize) -> &mut TimeSlot {
        if s < PRE_SLOTS {
            &mut self.tpre[s]
        } else {
            &mut self.tloop[s - PRE_SLOTS]
        }
    }

    /// A GROTTO's IR player by slot, or (`SLOTS`) the post reverb's.
    fn ir_player(&mut self, s: usize) -> &mut IrVerb {
        if s == SLOTS {
            &mut self.post_ir
        } else {
            &mut self.time_slot(s).ir
        }
    }

    /// The mailbox of `ir_player(s)`.
    fn ir_mail(mail: &Mail, s: usize) -> &Mailbox<IrBox> {
        if s == SLOTS {
            &mail.post_ir
        } else {
            &mail.slot_ir[s]
        }
    }

    /// The NAM pedals by slot.
    fn nam_slot(&mut self, s: usize) -> &mut NamSlot {
        if s < PRE_SLOTS {
            &mut self.npre[s]
        } else {
            &mut self.nloop[s - PRE_SLOTS]
        }
    }

    /// Deliveries from the loader (and, offline, what is still missing,
    /// built right here so renders are exact).
    fn mail(&mut self, values: &[f32], offline: bool) {
        // Hand back what has faded out.
        if self.fade == 0 && self.cab_old.is_some() {
            self.mail.cab.give_back(&mut self.cab_old);
        }
        if self.nam_old.is_some() {
            self.mail.nam.give_back(&mut self.nam_old);
        }
        for s in 0..SLOTS {
            let mail = self.mail.clone();
            let n = self.nam_slot(s);
            if n.old.is_some() {
                mail.slot_nam[s].give_back(&mut n.old);
            }
        }
        for s in 0..=SLOTS {
            let mail = self.mail.clone();
            let p = self.ir_player(s);
            if p.spent.is_some() {
                if offline {
                    p.drop_spent();
                } else {
                    Engine::ir_mail(&mail, s).give_back(&mut p.spent);
                }
            }
        }
        if offline {
            // Offline `sync` builds everything at the block that needs
            // it; a delivery would land wherever the loader's timing put
            // it (two renders differed before 1.6.3), so they go back.
            self.discard_mail();
            self.sync(values);
            return;
        }
        if self.fade == 0 && self.cab_old.is_none() {
            let mut tmp: Option<Box<CabIr>> = None;
            if self.mail.cab.take(&mut tmp) {
                // The same key and status: nothing new (a missing pack IR
                // that turned up has the same key and a new status).
                let same = match (&tmp, &self.cab) {
                    (Some(a), Some(b)) => a.key.same(&b.key) && a.status == b.status,
                    _ => false,
                };
                if same {
                    self.mail.cab.give_back(&mut tmp);
                } else {
                    self.cab_old = std::mem::replace(&mut self.cab, tmp);
                    self.fade = FADE_LEN;
                }
            }
        }
        if self.nam_old.is_none() && self.nam_next.is_none() {
            let mut tmp: Option<Box<NamBox>> = None;
            if self.mail.nam.take(&mut tmp) {
                self.nam_next = tmp;
                self.nam_coming = false;
            }
        }
        if self.pack_next.is_none() {
            let mut tmp: Option<Box<PackAmp>> = None;
            if self.mail.pack_amp.take(&mut tmp) {
                self.pack_next = tmp;
            }
        }
        for s in 0..SLOTS {
            let mail = self.mail.clone();
            let n = self.nam_slot(s);
            if !n.pending && n.old.is_none() {
                let mut tmp: Option<Box<NamBox>> = None;
                if mail.slot_nam[s].take(&mut tmp) {
                    n.offer(tmp);
                }
            }
        }
        for s in 0..=SLOTS {
            let mail = self.mail.clone();
            let p = self.ir_player(s);
            if !p.pending {
                let mut tmp: Option<Box<IrBox>> = None;
                if Engine::ir_mail(&mail, s).take(&mut tmp) {
                    p.offer(tmp);
                }
            }
        }
        // A new capture or pack amp the path does not play goes in at
        // once; one it plays waits for the switch fade to close.
        let plays = |a: usize| {
            self.applied[0] as usize == a
                || (self.applied[4] > 0.5 && self.applied[1] as usize == a)
        };
        if self.nam_next.is_some() && (!plays(AMP_NAM) || self.sw_pos <= 0.0) {
            self.nam_old = std::mem::replace(&mut self.nam, self.nam_next.take());
        }
        // The stand-in amp while the capture is missing or failed; in and
        // out under the switch fade like an amp change.
        self.fallback_want =
            self.nam.is_none() && self.nam_next.is_none() && self.shared.scope[SC_NAM].get() >= 2.0;
        if self.fallback_want != self.nam_fallback && (!plays(AMP_NAM) || self.sw_pos <= 0.0) {
            self.nam_fallback = self.fallback_want;
        }
        self.shared.scope[SC_NAM_FALLBACK].set(if self.nam_fallback { 1.0 } else { 0.0 });
        if self.pack_next.is_some() && (!plays(AMP_PACK) || self.sw_pos <= 0.0) {
            let mut old = std::mem::replace(&mut self.pack_amp, self.pack_next.take());
            self.pack_gen += 1;
            // Usually free: the slot was just emptied by `take`.
            if !self.mail.pack_amp.give_back(&mut old) {
                std::mem::forget(old); // never free on the audio thread
            }
        }
    }

    /// Offline only: hand back what the loader delivered, unused (and
    /// drop what waited for a switch fade: `sync` builds it again).
    fn discard_mail(&mut self) {
        let mut cab: Option<Box<CabIr>> = None;
        if self.mail.cab.take_wait(&mut cab) {
            self.mail.cab.give_back_wait(&mut cab);
        }
        let mut nam: Option<Box<NamBox>> = None;
        if self.mail.nam.take_wait(&mut nam) {
            self.mail.nam.give_back_wait(&mut nam);
        }
        let mut pack: Option<Box<PackAmp>> = None;
        if self.mail.pack_amp.take_wait(&mut pack) {
            self.mail.pack_amp.give_back_wait(&mut pack);
        }
        for m in &self.mail.slot_nam {
            let mut n: Option<Box<NamBox>> = None;
            if m.take_wait(&mut n) {
                m.give_back_wait(&mut n);
            }
        }
        for m in self.mail.slot_ir.iter().chain([&self.mail.post_ir]) {
            let mut n: Option<Box<IrBox>> = None;
            if m.take_wait(&mut n) {
                m.give_back_wait(&mut n);
            }
        }
        // Offline the audio thread may free (there is no deadline).
        self.nam_next = None;
        self.pack_next = None;
    }

    /// Offline only: build anything the values need right now.
    fn sync(&mut self, values: &[f32]) {
        let shared = self.shared.clone();
        let get = |i: usize| values[i];
        let key = {
            let strings = |i: usize| shared.string(i);
            CabKey::from(&get, cab_strings(&strings))
        };
        let have = self.cab.as_ref().map(|c| c.key);
        let off = key.cab[0] == CAB_OFF && (!key.dual || key.cab[1] == CAB_OFF);
        let stale = match have {
            Some(h) => !h.same(&key),
            None => !off,
        };
        if stale {
            // Offline, built right here; crossfaded like a delivery.
            let strings = |i: usize| shared.string(i);
            let new = build_cab(&key, self.sr, &strings).map(Box::new);
            self.cab_old = std::mem::replace(&mut self.cab, new);
            self.fade = if self.cab_old.is_some() { FADE_LEN } else { 0 };
        }
        let uses = |a: f32| a as usize;
        let wants_nam =
            uses(values[AMP]) == AMP_NAM || (values[DUAL] > 0.5 && uses(values[AMP_B]) == AMP_NAM);
        if wants_nam {
            let strings = |i: usize| shared.string(i);
            set_stand_in(&self.shared, &strings(STR_STAND_IN));
            let path = amp_capture_ref(&strings);
            if path.is_empty() {
                self.nam_fallback = false;
            } else if path != self.nam_tried {
                self.nam_tried = path.clone();
                self.nam_coming = false;
                match load_nam(&path, self.sr) {
                    Ok(m) => {
                        self.nam = Some(m);
                        self.nam_fallback = false;
                    }
                    Err(_) => {
                        // Missing or broken: the stand-in amp plays.
                        self.nam = None;
                        self.nam_fallback = true;
                    }
                }
            }
            self.fallback_want = self.nam_fallback;
            self.shared.scope[SC_NAM_FALLBACK].set(if self.nam_fallback { 1.0 } else { 0.0 });
        }
        for s in 0..SLOTS {
            if slot_kind(values, s) != Kind::NamPedal {
                continue;
            }
            let r = shared.string(slot_nam(s));
            if r == self.slot_tried[s] {
                continue;
            }
            self.slot_tried[s] = r.clone();
            let m = if r.trim().is_empty() {
                None
            } else {
                load_nam(&r, self.sr).ok()
            };
            self.nam_slot(s).set_now(m);
        }
        // The GROTTO pedals and the post IR space: built here, at the block
        // that needs them (an IR that turns up crossfades in, as live).
        for s in 0..=SLOTS {
            let want = if s == SLOTS {
                (values[REV_SPACE].max(0.0) as usize == REV_IR)
                    .then(|| (shared.string(STR_REV_IR), rev_ir_key(values)))
            } else {
                (slot_kind(values, s) == Kind::IrVerb).then(|| {
                    (
                        shared.string(slot_ir(s)),
                        length_key(values[slot_base(s) + S_A]),
                    )
                })
            };
            let Some((r, key)) = want else {
                continue;
            };
            if self.ir_tried[s].0 == r && self.ir_tried[s].1 == key {
                continue;
            }
            self.ir_tried[s] = (r.clone(), key);
            let sr = self.sr;
            let built = if r.trim().is_empty() {
                None
            } else {
                load_ir(&mut self.ir_cache[s], &r, sr).ok().map(|d| {
                    let share = if s == SLOTS {
                        rev_ir_share(key, d.secs())
                    } else {
                        length_share(values[slot_base(s) + S_A])
                    };
                    let sides = if s == SLOTS { 2 } else { slot_sides(s) };
                    IrBox::build(d, share, sides, &r, key)
                })
            };
            self.ir_player(s).offer(built);
        }
        let wants_pack = uses(values[AMP]) == AMP_PACK
            || (values[DUAL] > 0.5 && uses(values[AMP_B]) == AMP_PACK);
        if wants_pack {
            let r = shared.string(STR_PACK_AMP);
            let have = self.pack_amp.as_ref().map(|p| p.r.as_str()).unwrap_or("");
            if r != have {
                if let Ok(v) = crate::packs::find_amp(&r) {
                    self.pack_amp = Some(Box::new(PackAmp { v, r }));
                    self.pack_gen += 1;
                }
            }
        }
    }

    fn knobs(values: &[f32], gain_off: f32) -> Knobs {
        Knobs {
            gain: (values[GAIN] + gain_off).clamp(0.0, 10.0),
            bass: values[BASS],
            mid: values[MID],
            treble: values[TREBLE],
            presence: values[PRESENCE],
            depth: values[DEPTH],
            master: values[MASTER],
            sag: values[SAG],
            bright: values[BRIGHT] > 0.5,
            tubes: Tubes::T6L6,
            channel: values[CHANNEL].max(0.0) as usize,
        }
    }

    pub fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let _g = DenormalGuard::new();
        let n = l.len().min(r.len());
        if values.len() < COUNT {
            return;
        }
        if !self.primed {
            // The first block plays the switches as they are: no fade.
            self.primed = true;
            for (a, k) in self.applied.iter_mut().zip(SWITCHES) {
                *a = values[k];
            }
        }
        self.mail(values, ctx.transport.offline);
        let mut run = std::mem::take(&mut self.run);
        self.overlay(values, &mut run);
        self.setup(&run, &ctx.transport);
        let mut i = 0;
        while i < n {
            let m = (n - i).min(CH);
            self.chunk(&run, ctx, &mut l[i..i + m], &mut r[i..i + m]);
            i += m;
            if self.sw_pos <= 0.0 && self.sw_dir < 0 {
                // Closed: take the new switches (and a waiting capture or
                // pack amp), then open again.
                for (a, k) in self.applied.iter_mut().zip(SWITCHES) {
                    *a = values[k];
                }
                self.mail(values, ctx.transport.offline);
                self.overlay(values, &mut run);
                self.setup(&run, &ctx.transport);
                self.sw_dir = 1;
            }
        }
        self.run = run;
    }

    /// The host's values with the switches the path plays over them,
    /// and the switch fade started when they differ (or a capture or
    /// pack amp waits).
    fn overlay(&mut self, values: &[f32], run: &mut [f32]) {
        run[..COUNT].copy_from_slice(&values[..COUNT]);
        let mut differ = self.nam_next.is_some()
            || self.pack_next.is_some()
            || self.fallback_want != self.nam_fallback;
        for (a, k) in self.applied.iter().zip(SWITCHES) {
            // DUAL off: amp B is not played, so its value does not matter.
            let live = values[k];
            let same = if k == DUAL {
                (live > 0.5) == (*a > 0.5)
            } else if k == AMP_B && values[DUAL] <= 0.5 && self.applied[4] <= 0.5 {
                true
            } else {
                live as i64 == *a as i64
            };
            if !same {
                differ = true;
            }
            run[k] = *a;
        }
        if differ && self.sw_dir >= 0 {
            self.sw_dir = -1;
        }
    }

    /// Per block: the quality, the amps and the pedals' settings.
    fn setup(&mut self, values: &[f32], t: &Transport) {
        self.bpm = t.bpm();
        let factor = if values[QUALITY] as usize == 0 { 2 } else { 4 };
        if factor != self.factor {
            self.factor = factor;
            self.os1.set_factor(factor);
            self.os2.set_factor(factor);
            let os_sr = self.sr * factor as f32;
            for a in &mut self.amps {
                a.set_rate(os_sr);
            }
            for p in &mut self.pre {
                p.set_rate(os_sr);
            }
        }
        // A NAM capture before a slot (a RELIC in an earlier slot, the NAM
        // Capture amp before the loop): HALO there blocks its DC (1.3).
        let mut nam_before = false;
        for s in 0..PRE_SLOTS {
            let b = slot_base(s);
            let k = [
                values[b + S_A],
                values[b + S_B],
                values[b + S_C],
                values[b + S_D],
            ];
            let kind = slot_kind(values, s);
            let on = values[b + S_ON] > 0.5;
            let timed = is_time(kind);
            let own = timed || kind == Kind::NamPedal;
            self.pre[s].set_dc_block(nam_before);
            nam_before |= kind == Kind::NamPedal;
            self.pre[s].prepare(if own { Kind::Empty } else { kind }, on, k);
            self.tpre[s].prepare(kind, on, k);
            self.npre[s].prepare(kind, on, k);
            let sync = SlotSync::of(values, s, kind, t);
            self.tpre[s].set_sync_ms(sync.map(|y| y.ms()));
            self.pre[s].set_sync(sync.map(|y| y.hz()), sync.and_then(|y| y.phase()));
        }
        for s in 0..LOOP_SLOTS {
            let b = slot_base(PRE_SLOTS + s);
            let k = [
                values[b + S_A],
                values[b + S_B],
                values[b + S_C],
                values[b + S_D],
            ];
            let kind = slot_kind(values, PRE_SLOTS + s);
            let on = values[b + S_ON] > 0.5;
            let is_mod = matches!(
                kind,
                Kind::Chorus | Kind::Flanger | Kind::Phaser | Kind::Tremolo
            );
            let timed = is_time(kind) || kind == Kind::NamPedal;
            if s == 0 {
                let nam_amp = |i: usize| values[i].max(0.0) as usize == AMP_NAM;
                nam_before |= nam_amp(AMP) || (values[DUAL] > 0.5 && nam_amp(AMP_B));
            }
            for p in &mut self.loops[s] {
                p.set_dc_block(nam_before);
                p.prepare(if is_mod || timed { Kind::Empty } else { kind }, on, k);
            }
            nam_before |= kind == Kind::NamPedal;
            self.tloop[s].prepare(kind, on, k);
            self.nloop[s].prepare(kind, on, k);
            let sync = SlotSync::of(values, PRE_SLOTS + s, kind, t);
            self.tloop[s].set_sync_ms(sync.map(|y| y.ms()));
            for p in &mut self.loops[s] {
                p.set_sync(sync.map(|y| y.hz()), sync.and_then(|y| y.phase()));
            }
            if is_mod {
                loop_mod_values(&mut self.loop_vals[s], kind, k, sync);
            }
        }
        let dual = values[DUAL] > 0.5;
        let amps = [
            values[AMP].max(0.0) as usize,
            if dual {
                values[AMP_B].max(0.0) as usize
            } else {
                usize::MAX
            },
        ];
        let tubes = match values[TUBES] as usize {
            1 => Some(Tubes::T6L6),
            2 => Some(Tubes::El34),
            3 => Some(Tubes::Both),
            _ => None,
        };
        for side in 0..2 {
            let a = amps[side];
            if a == usize::MAX {
                continue;
            }
            let off = if side == 1 { values[GAIN_B] } else { 0.0 };
            let mut k = Engine::knobs(values, off);
            let mut level = values[AMP_LEVEL];
            if a == AMP_NAM && self.nam_fallback {
                level += self.shared.scope[SC_STAND_IN_DB].get();
            }
            let Some((v, gen)) = voicing_of(&self.pack_amp, self.pack_gen, a, self.stand_in())
            else {
                continue;
            };
            k.tubes = tubes.unwrap_or(v.tubes);
            self.amps[side].configure(v, gen, &k, level);
        }
        // Cab filters.
        self.cab_lohi = (values[CAB_LOW], values[CAB_HIGH]);
        // Post effects.
        let fx = values[FX_MIX] / 100.0;
        {
            use modfx::params as m;
            let v = &mut self.mod_vals;
            v[m::MODE] = values[MOD_MODE];
            v[m::RATE] = values[MOD_RATE];
            v[m::DEPTH] = values[MOD_DEPTH];
            v[m::MIX] = (values[MOD_MIX] * fx).clamp(0.0, 100.0);
            v[m::OUTPUT] = 0.0;
        }
        {
            use echo::params as e;
            let mode = values[DLY_MODE].max(0.0) as usize;
            if mode < DLY_ECHO_MODES {
                self.echo_mode = values[DLY_MODE];
            }
            let (max, sync_max) = post_delay_limits(values);
            self.echo.set_limits(max, sync_max);
            let v = &mut self.echo_vals;
            v[e::MODE] = self.echo_mode;
            v[e::TIME] = post_delay_ms(values);
            v[e::SYNC] = values[DLY_SYNC];
            v[e::FEEDBACK] = values[DLY_FB];
            v[e::AGE] = values[DLY_CHAR];
            v[e::STEREO] = values[DLY_STEREO];
            v[e::MIX] = 100.0;
            v[e::OUTPUT] = 0.0;
            if mode >= DLY_ECHO_MODES {
                self.post_set = Settings {
                    voice: if mode == DLY_MODERN {
                        Voice::Modern
                    } else {
                        Voice::Ambient
                    },
                    ms: post_delay_ms(values),
                    feedback: (values[DLY_FB] / 100.0).clamp(0.0, 1.0),
                    character: (values[DLY_CHAR] / 100.0).clamp(0.0, 1.0),
                    stereo: values[DLY_STEREO].max(0.0) as usize,
                };
            }
        }
        {
            use verb::params as p;
            if (values[REV_SPACE].max(0.0) as usize) < REV_IR {
                self.verb_space = values[REV_SPACE];
            }
            let v = &mut self.verb_vals;
            v[p::SPACE] = self.verb_space;
            v[p::DECAY] = values[REV_DECAY];
            v[p::PITCH] = values[REV_SHIMMER];
            // Freeze holds the reverb engine only (the IR space has none).
            let engine_space = (values[REV_SPACE].max(0.0) as usize) < REV_IR;
            v[p::FREEZE] = if values[REV_ON] > 0.5 && engine_space {
                values[REV_FREEZE]
            } else {
                0.0
            };
            v[p::MIX] = 100.0;
            v[p::OUTPUT] = 0.0;
        }
        self.tilt.set(values[TONE] / 100.0);
    }

    fn chunk(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let dual = values[DUAL] > 0.5;
        let shared = self.shared.clone();
        let mut a = [0.0f32; CH];
        let mut b = [0.0f32; CH];
        // ---- Input, tuner tap, gate -------------------------------------
        let in_t = db_to_gain(values[INPUT]);
        let mut peak = 0.0f32;
        for k in 0..n {
            let x = 0.5 * (l[k] + r[k]) * self.input.next(in_t);
            a[k] = x;
            peak = peak.max(x.abs());
            self.tune_lp += self.tune_lpk * (x - self.tune_lp);
            self.tune_cnt += 1;
            if self.tune_cnt >= self.tune_dec {
                self.tune_cnt = 0;
                shared.scope[TUNE0 + self.tune_w].set(self.tune_lp);
                self.tune_w = (self.tune_w + 1) % TUNE_LEN;
            }
        }
        shared.scope[SC_TUNE_W].set(self.tune_w as f32);
        niruaudio::shared::Meters::raise_peak(&shared.scope[SC_IN], peak);
        self.gate.run(&mut a[..n], values[GATE]);
        shared.scope[SC_GATE].set(if self.gate.is_open() { 1.0 } else { 0.0 });
        // ---- Pedals and amps, oversampled -----------------------------------
        let amp_ids = [
            values[AMP].max(0.0) as usize,
            values[AMP_B].max(0.0) as usize,
        ];
        let modelled = [
            self.voicing(amp_ids[0]).is_some(),
            dual && self.voicing(amp_ids[1]).is_some(),
        ];
        let any_pedal = self.pre.iter().any(|p| p.active())
            || self.tpre.iter().any(|t| t.active())
            || self.npre.iter().any(|n| n.active());
        // A block at a time at the oversampled rate (the same samples as
        // one sample at a time through the whole chain; see
        // `AmpDsp::process_block`).
        let f = self.factor;
        let mut ua = [0.0f32; CH * 4];
        let mut ub = [0.0f32; CH * 4];
        let m = n * f;
        if dual {
            let (xa, xb) = (a, a);
            self.os2
                .up_block(&xa[..n], &xb[..n], &mut ua[..m], &mut ub[..m]);
            if any_pedal {
                for ((s, t), nm) in self
                    .pre
                    .iter_mut()
                    .zip(self.tpre.iter_mut())
                    .zip(self.npre.iter_mut())
                {
                    let mut own = false;
                    if t.active() {
                        t.process_os(&mut ua[..m], f);
                        own = true;
                    }
                    if nm.active() {
                        nm.process_os(&mut ua[..m], f);
                        own = true;
                    }
                    if own || s.idle() {
                        continue;
                    }
                    for v in ua[..m].iter_mut() {
                        *v = s.tick(*v);
                    }
                }
            }
            // The pedals run once: amp B hears what amp A hears.
            ub[..m].copy_from_slice(&ua[..m]);
            if modelled[0] {
                self.amps[0].process_block(&mut ua[..m]);
            }
            if modelled[1] {
                self.amps[1].process_block(&mut ub[..m]);
            }
            self.os2
                .down_block(&ua[..m], &ub[..m], &mut a[..n], &mut b[..n]);
        } else if any_pedal || modelled[0] {
            self.os1.up_block(&a[..n], &mut ua[..m]);
            if any_pedal {
                for ((s, t), nm) in self
                    .pre
                    .iter_mut()
                    .zip(self.tpre.iter_mut())
                    .zip(self.npre.iter_mut())
                {
                    let mut own = false;
                    if t.active() {
                        t.process_os(&mut ua[..m], f);
                        own = true;
                    }
                    if nm.active() {
                        nm.process_os(&mut ua[..m], f);
                        own = true;
                    }
                    if own || s.idle() {
                        continue;
                    }
                    for v in ua[..m].iter_mut() {
                        *v = s.tick(*v);
                    }
                }
            }
            if modelled[0] {
                self.amps[0].process_block(&mut ua[..m]);
            }
            self.os1.down_block(&ua[..m], &mut a[..n]);
        }
        // ---- After the amp: transformer, level, or the NAM capture -------
        let level = db_to_gain(values[AMP_LEVEL]);
        for side in 0..if dual { 2 } else { 1 } {
            let buf = if side == 0 { &mut a } else { &mut b };
            if modelled[side] {
                for v in buf.iter_mut().take(n) {
                    *v = self.amps[side].post(*v);
                }
            } else if amp_ids[side] == AMP_NAM {
                if let Some(nam) = &mut self.nam {
                    // GAIN drives the capture: +-12 dB around noon, ramped
                    // over the block so a turn never clicks.
                    let off = if side == 1 { values[GAIN_B] } else { 0.0 };
                    let gain = (values[GAIN] + off).clamp(0.0, 10.0);
                    let to = db_to_gain((gain - 5.0) * 2.4);
                    let from = self.nam_drive[side];
                    let step = (to - from) / n.max(1) as f32;
                    for (k, v) in buf.iter_mut().take(n).enumerate() {
                        *v *= from + step * (k + 1) as f32;
                    }
                    self.nam_drive[side] = to;
                    nam.eng.process(side, &mut buf[..n]);
                    // Captures can have a steady DC offset: blocked here,
                    // well under the lowest note (1.3).
                    let dc = &mut self.nam_dc[side];
                    for v in buf.iter_mut().take(n) {
                        *v = dc.tick(*v);
                    }
                    let g = level * db_to_gain(nam.eng.norm_db);
                    for v in buf.iter_mut().take(n) {
                        *v *= g;
                    }
                }
            }
        }
        // ---- The switch fade (a raised cosine over the amp path) -------------
        if self.sw_dir != 0 || self.sw_pos < 1.0 {
            for k in 0..n {
                if self.sw_dir < 0 {
                    self.sw_pos = (self.sw_pos - self.sw_out).max(0.0);
                } else {
                    self.sw_pos = (self.sw_pos + self.sw_in).min(1.0);
                }
                let g = 0.5 - 0.5 * (std::f32::consts::PI * self.sw_pos).cos();
                a[k] *= g;
                b[k] *= g;
            }
            if self.sw_dir > 0 && self.sw_pos >= 1.0 {
                self.sw_dir = 0;
            }
        }
        let amp_peak = a[..n].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        niruaudio::shared::Meters::raise_peak(&shared.scope[SC_AMP], amp_peak);
        // ---- The loop ------------------------------------------------------------
        for s in 0..LOOP_SLOTS {
            let base = slot_base(PRE_SLOTS + s);
            let kind = slot_kind(values, PRE_SLOTS + s);
            let on = values[base + S_ON] > 0.5;
            let is_mod = matches!(
                kind,
                Kind::Chorus | Kind::Flanger | Kind::Phaser | Kind::Tremolo
            );
            let t = if is_mod && on { 1.0 } else { 0.0 };
            if is_mod || self.loop_mix[s].v > 1e-4 {
                let mut wa = a;
                let mut wb = if dual { b } else { a };
                self.loop_fx[s].process(
                    &self.loop_vals[s],
                    &ctx.transport,
                    &mut wa[..n],
                    &mut wb[..n],
                );
                for k in 0..n {
                    let w = self.loop_mix[s].next(t);
                    if dual {
                        a[k] += w * (wa[k] - a[k]);
                        b[k] += w * (wb[k] - b[k]);
                    } else {
                        // The loop is mono, as on the amp.
                        a[k] += w * (0.5 * (wa[k] + wb[k]) - a[k]);
                    }
                }
            }
            if self.tloop[s].active() {
                if dual {
                    self.tloop[s].process(&mut a[..n], Some(&mut b[..n]));
                } else {
                    self.tloop[s].process(&mut a[..n], None);
                }
            } else if !is_mod {
                if self.loops[s][0].active() {
                    for v in a.iter_mut().take(n) {
                        *v = self.loops[s][0].tick(*v);
                    }
                }
                if dual && self.loops[s][1].active() {
                    for v in b.iter_mut().take(n) {
                        *v = self.loops[s][1].tick(*v);
                    }
                }
            }
            if self.nloop[s].active() {
                if dual {
                    self.nloop[s].process(&mut a[..n], Some(&mut b[..n]));
                } else {
                    self.nloop[s].process(&mut a[..n], None);
                }
            }
        }
        // ---- The cab ------------------------------------------------------------
        if !dual {
            b[..n].copy_from_slice(&a[..n]);
        }
        let cab_on = self.cab.is_some() || self.cab_old.is_some();
        if cab_on {
            let (da, db) = (a, b);
            let run = |c: &mut Option<Box<CabIr>>, x: &mut [f32; CH], y: &mut [f32; CH]| {
                if let Some(c) = c {
                    c.conv.process(&mut x[..n], &mut y[..n], !c.stereo);
                    if !c.stereo {
                        y[..n].copy_from_slice(&x[..n]);
                    }
                    for k in 0..n {
                        x[k] *= c.gain[0];
                        y[k] *= c.gain[1];
                    }
                }
            };
            let had_new = self.cab.is_some();
            run(&mut self.cab, &mut a, &mut b);
            if !had_new {
                // Fading out to no cab: the new side is the dry amp.
                a = da;
                b = db;
            }
            if self.fade > 0 {
                let mut oa = da;
                let mut ob = db;
                if self.cab_old.is_some() {
                    run(&mut self.cab_old, &mut oa, &mut ob);
                }
                for k in 0..n {
                    // t runs 1 -> 0 over the fade; w, the new cab's share, 0 -> 1.
                    let t = if self.fade > 0 {
                        self.fade -= 1;
                        self.fade as f32 / FADE_LEN as f32
                    } else {
                        0.0
                    };
                    let w = 0.5 + 0.5 * (std::f32::consts::PI * t).cos();
                    a[k] = oa[k] * (1.0 - w) + a[k] * w;
                    b[k] = ob[k] * (1.0 - w) + b[k] * w;
                }
            }
            self.cab_filters(&mut a, &mut b, n);
        }
        // ---- DUAL: the sides lined up (1.4) ---------------------------------------
        if dual {
            self.align.run(&mut a[..n], &mut b[..n], true);
            self.align_used = true;
            let al = self.align.current();
            shared.scope[SC_ALIGN_LAG].set(al.lag as f32);
            shared.scope[SC_ALIGN_SIGN].set(al.sign);
        } else if self.align_used {
            // DUAL went off: the sides fade back to as they are (no jump
            // while the cabs ring), then the aligner stops.
            self.align.release();
            self.align.run(&mut a[..n], &mut b[..n], false);
            if self.align.idle() {
                self.align.reset();
                self.align_used = false;
            }
            shared.scope[SC_ALIGN_LAG].set(0.0);
            shared.scope[SC_ALIGN_SIGN].set(1.0);
        }
        l[..n].copy_from_slice(&a[..n]);
        r[..n].copy_from_slice(&b[..n]);
        // ---- Post: modulation, delay, reverb -------------------------------------
        let fx = values[FX_MIX] / 100.0;
        let mod_t = if values[MOD_ON] > 0.5 { 1.0 } else { 0.0 };
        if mod_t > 0.0 || self.mod_wet.v > 1e-4 {
            let mut wa = a;
            let mut wb = b;
            wa[..n].copy_from_slice(&l[..n]);
            wb[..n].copy_from_slice(&r[..n]);
            self.modfx
                .process(&self.mod_vals, &ctx.transport, &mut wa[..n], &mut wb[..n]);
            for k in 0..n {
                let w = self.mod_wet.next(mod_t);
                l[k] += w * (wa[k] - l[k]);
                r[k] += w * (wb[k] - r[k]);
            }
        }
        let bpm = if ctx.transport.tempo > 1.0 {
            ctx.transport.tempo
        } else {
            120.0
        };
        let post_mode = values[DLY_MODE].max(0.0) as usize >= DLY_ECHO_MODES;
        let dly_any = values[DLY_ON] > 0.5;
        // The echo engine plays the first five types, the rig's own delay
        // Ambient and Modern; a change lets the other's tail ring out.
        let dly_on = dly_any && !post_mode;
        if dly_on || self.dly_quiet < (self.sr as usize) * 4 || self.dly_send.v > 1e-4 {
            let send_t = if dly_on { 1.0 } else { 0.0 };
            let mut wa = [0.0f32; CH];
            let mut wb = [0.0f32; CH];
            for k in 0..n {
                let s = self.dly_send.next(send_t);
                wa[k] = l[k] * s;
                wb[k] = r[k] * s;
            }
            self.echo
                .process(&self.echo_vals, bpm, &mut wa[..n], &mut wb[..n]);
            let g = values[DLY_MIX] / 100.0 * fx;
            let mut e = 0.0f32;
            for k in 0..n {
                l[k] += g * wa[k];
                r[k] += g * wb[k];
                e = e.max(wa[k].abs() + wb[k].abs());
            }
            self.dly_quiet = if dly_on || e > 1e-5 {
                0
            } else {
                self.dly_quiet.saturating_add(n)
            };
        }
        let post_on = dly_any && post_mode;
        if post_on || self.post_quiet < (self.sr as usize) * 4 || self.post_send.v > 1e-4 {
            let send_t = if post_on { 1.0 } else { 0.0 };
            let mut wa = [0.0f32; CH];
            let mut wb = [0.0f32; CH];
            for k in 0..n {
                let s = self.post_send.next(send_t);
                wa[k] = l[k] * s;
                wb[k] = r[k] * s;
            }
            let mut set = self.post_set;
            let sync = values[DLY_SYNC].max(0.0) as usize;
            if sync > 0 {
                let beats = echo::params::SYNC_BEATS[sync.min(echo::params::SYNC_BEATS.len() - 1)];
                let cap = post_delay_limits(values).1;
                set.ms = ((beats * 60000.0 / bpm.max(1.0)) as f32).min(cap);
            }
            self.post_dly
                .process(&set, 1.0, &mut wa[..n], Some(&mut wb[..n]));
            let g = values[DLY_MIX] / 100.0 * fx;
            let mut e = 0.0f32;
            for k in 0..n {
                l[k] += g * wa[k];
                r[k] += g * wb[k];
                e = e.max(wa[k].abs() + wb[k].abs());
            }
            self.post_quiet = if post_on || e > 1e-5 {
                0
            } else {
                self.post_quiet.saturating_add(n)
            };
        }
        // The IR space plays the post IR; the reverb engine the others (a
        // change lets the other's tail ring out).
        let ir_space = values[REV_SPACE].max(0.0) as usize == REV_IR;
        let ir_on = values[REV_ON] > 0.5 && ir_space;
        if ir_on || self.ir_quiet < (self.sr as usize) * 4 || self.ir_send.v > 1e-4 {
            let send_t = if ir_on { 1.0 } else { 0.0 };
            let mut wa = [0.0f32; CH];
            let mut wb = [0.0f32; CH];
            for k in 0..n {
                let s = self.ir_send.next(send_t);
                wa[k] = l[k] * s;
                wb[k] = r[k] * s;
            }
            self.post_ir.wet(&mut wa[..n], Some(&mut wb[..n]));
            let g = values[REV_MIX] / 100.0 * fx;
            let mut e = 0.0f32;
            for k in 0..n {
                l[k] += g * wa[k];
                r[k] += g * wb[k];
                e = e.max(wa[k].abs() + wb[k].abs());
            }
            self.ir_quiet = if ir_on || e > 1e-5 {
                0
            } else {
                self.ir_quiet.saturating_add(n)
            };
        }
        let rev_on = values[REV_ON] > 0.5 && !ir_space;
        if rev_on || self.rev_quiet < (self.sr as usize) * 4 || self.rev_send.v > 1e-4 {
            let send_t = if rev_on { 1.0 } else { 0.0 };
            let mut wa = [0.0f32; CH];
            let mut wb = [0.0f32; CH];
            for k in 0..n {
                let s = self.rev_send.next(send_t);
                wa[k] = l[k] * s;
                wb[k] = r[k] * s;
            }
            self.verb
                .process(&self.verb_vals, None, &mut wa[..n], &mut wb[..n]);
            let g = values[REV_MIX] / 100.0 * fx;
            let mut e = 0.0f32;
            for k in 0..n {
                l[k] += g * wa[k];
                r[k] += g * wb[k];
                e = e.max(wa[k].abs() + wb[k].abs());
            }
            self.rev_quiet = if rev_on || e > 1e-5 {
                0
            } else {
                self.rev_quiet.saturating_add(n)
            };
        }
        // ---- Room, tone, width, output ----------------------------------------------
        let room = (values[ROOM] / 100.0 * fx).clamp(0.0, 2.0);
        self.room.run(&mut l[..n], &mut r[..n], 0.45 * room * room);
        self.tilt.run(&mut l[..n], &mut r[..n]);
        let out_t = db_to_gain(values[OUTPUT]);
        let width_t = values[WIDTH] / 100.0;
        let mute_t = if values[TUNER] > 0.5 { 0.0 } else { 1.0 };
        for k in 0..n {
            let wd = self.width.next(width_t);
            let g = self.out.next(out_t) * self.mute.next(mute_t);
            let mid = 0.5 * (l[k] + r[k]);
            let side = 0.5 * (l[k] - r[k]) * wd;
            l[k] = (mid + side) * g;
            r[k] = (mid - side) * g;
        }
    }

    /// The cab's low and high cut: the frequencies glide (redesigned
    /// every 32 samples while they move) and each filter fades in and
    /// out instead of switching, so a sweep never clicks.
    fn cab_filters(&mut self, a: &mut [f32; CH], b: &mut [f32; CH], n: usize) {
        let (lo, hi) = self.cab_lohi;
        let lo_t = lo.max(20.0);
        let hi_t = hi.min(self.sr * 0.45);
        let lo_want = if lo > 20.5 { 1.0 } else { 0.0 };
        let hi_want = if hi < 19900.0 { 1.0 } else { 0.0 };
        if lo_want == 0.0 && hi_want == 0.0 && self.cab_lo_w.v < 1e-4 && self.cab_hi_w.v < 1e-4 {
            self.cab_lo_w.v = 0.0;
            self.cab_hi_w.v = 0.0;
            self.cab_lo_s = lo_t;
            self.cab_hi_s = hi_t;
            if self.cab_designed {
                self.cab_design(true);
            }
            return;
        }
        const SUB: usize = 32;
        let glide = 1.0 - (-(SUB as f32) / (0.012 * self.sr)).exp();
        // A mono rig (one amp, a mono cab) has the same samples on both
        // sides and both sides' filters in the same state: the left is
        // worked out and copied, the same samples to the bit.
        let twin = a[..n]
            .iter()
            .zip(&b[..n])
            .all(|(x, y)| x.to_bits() == y.to_bits())
            && self.cab_filt[0][0].same(&self.cab_filt[1][0])
            && self.cab_filt[0][1].same(&self.cab_filt[1][1]);
        let sides = if twin { 1 } else { 2 };
        let mut k0 = 0;
        while k0 < n {
            let k1 = (k0 + SUB).min(n);
            let (pl, ph) = (self.cab_lo_s, self.cab_hi_s);
            self.cab_lo_s *= (lo_t / self.cab_lo_s).powf(glide);
            self.cab_hi_s *= (hi_t / self.cab_hi_s).powf(glide);
            if (self.cab_lo_s / lo_t - 1.0).abs() < 1e-4 {
                self.cab_lo_s = lo_t;
            }
            if (self.cab_hi_s / hi_t - 1.0).abs() < 1e-4 {
                self.cab_hi_s = hi_t;
            }
            if pl != self.cab_lo_s || ph != self.cab_hi_s || !self.cab_designed {
                self.cab_design(false);
            }
            for k in k0..k1 {
                let wl = self.cab_lo_w.next(lo_want);
                let wh = self.cab_hi_w.next(hi_want);
                for (side, buf) in [&mut *a, &mut *b].into_iter().enumerate().take(sides) {
                    let x = buf[k];
                    let f = self.cab_filt[side][0].tick(x);
                    let y = x + wl * (f - x);
                    let g = self.cab_filt[side][1].tick(y);
                    buf[k] = y + wh * (g - y);
                }
            }
            k0 = k1;
        }
        if twin {
            b[..n].copy_from_slice(&a[..n]);
            self.cab_filt[1] = self.cab_filt[0];
        }
    }

    fn cab_design(&mut self, reset: bool) {
        for side in &mut self.cab_filt {
            side[0].design(Shape::HighPass, self.sr, self.cab_lo_s, 0.7, 0.0);
            side[1].design(Shape::LowPass, self.sr, self.cab_hi_s, 0.7, 0.0);
            if reset {
                side[0].reset();
                side[1].reset();
            }
        }
        self.cab_designed = !reset;
    }

    /// The reverb's or the delay's tail, in samples.
    pub fn tail(&self, values: &[f32]) -> u32 {
        let mut t = 0.5f32;
        if values[REV_ON] > 0.5 {
            if values[REV_SPACE].max(0.0) as usize == REV_IR {
                t = t.max(self.post_ir.secs() + 0.5);
            } else {
                t = t.max(values[REV_DECAY] / 1000.0 * 1.5 + 0.5);
            }
        }
        if values[DLY_ON] > 0.5 {
            let fb = (values[DLY_FB] / 100.0).clamp(0.0, 0.99);
            let repeats = if fb > 0.01 {
                (-60.0 / (20.0 * fb.log10())).min(40.0)
            } else {
                1.0
            };
            t = t.max(post_delay_ms(values) / 1000.0 * repeats + 0.2);
        }
        for s in 0..SLOTS {
            let b = slot_base(s);
            let kind = slot_kind(values, s);
            if values[b + S_ON] > 0.5 && is_time(kind) {
                let k = [
                    values[b + S_A],
                    values[b + S_B],
                    values[b + S_C],
                    values[b + S_D],
                ];
                let i = slot_sync_index(values, s);
                let synced = (i > 0 && syncs(kind))
                    .then(|| (sync_beats(i) * 60000.0 / self.bpm.max(1.0)) as f32);
                t = t.max(crate::timefx::tail_secs_at(kind, k, synced));
                if kind == Kind::IrVerb {
                    let ts = if s < PRE_SLOTS {
                        &self.tpre[s]
                    } else {
                        &self.tloop[s - PRE_SLOTS]
                    };
                    t = t.max(ts.ir.secs() + crate::irverb::pre_ms(k[3]) / 1000.0 + 0.5);
                }
            }
        }
        (t * self.sr) as u32
    }
}
