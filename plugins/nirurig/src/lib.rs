//! NIRURIG: a guitar rig for the NIRUX desktop. Four pedals, a modelled
//! amp (oversampled triode stages, a real tone stack per family, a power
//! amp with sag), an effects loop, a cabinet with two mics on our own
//! generated impulse responses, then modulation, delay, reverb and a room.
//! Plays NAM captures and user impulse responses too; amps and cabs are
//! data (TOML), and preset packs can add more. CLAP and VST3.
pub mod align;
pub mod amp;
pub mod cabgen;
pub mod conf;
pub mod delays;
pub mod engine;
pub mod fx;
pub mod irverb;
pub mod live;
pub mod midi;
pub mod nampedal;
pub mod packs;
pub mod params;
pub mod pedals;
pub mod synth;
pub mod timefx;
pub mod tuner;
pub mod ui;
pub mod ui_live;
pub mod voicing;

use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::EditorSpec;
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Note, Plugin, PluginInfo, Transport};
use niruaudio::shared::Shared;
use params::*;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-metal-mara.toml"),
    include_str!("../presets/03-metal-mess.toml"),
    include_str!("../presets/04-metal-z.toml"),
    include_str!("../presets/05-metal-black.toml"),
    include_str!("../presets/06-mercy.toml"),
    include_str!("../presets/07-fields-dist.toml"),
    include_str!("../presets/08-fields-clean.toml"),
    include_str!("../presets/09-fields-ambient.toml"),
    include_str!("../presets/10-saw-sweden.toml"),
    include_str!("../presets/11-doom-ember.toml"),
    include_str!("../presets/12-cold-wave.toml"),
    include_str!("../presets/13-velvet-crypt.toml"),
    include_str!("../presets/14-frozen-lake.toml"),
    include_str!("../presets/15-fog-bank.toml"),
    include_str!("../presets/16-runestone.toml"),
    include_str!("../presets/17-glass-drone.toml"),
    include_str!("../presets/18-drone-wall.toml"),
    include_str!("../presets/19-void.toml"),
    include_str!("../presets/20-distant-bells.toml"),
    include_str!("../presets/21-bass-goth.toml"),
    include_str!("../presets/22-bass-grind.toml"),
    include_str!("../presets/23-bass-clean-di.toml"),
    include_str!("../presets/24-bass-fuzz.toml"),
    include_str!("../presets/25-radio-voice.toml"),
    include_str!("../presets/26-industrial-vox.toml"),
    include_str!("../presets/27-megaphone.toml"),
    include_str!("../presets/28-synth-through-stack.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRURIG",
    slug: "nirurig",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Guitar rig: pedals, modelled amps, two-mic cabs and effects, with preset packs",
    clap_id: "io.github.nirucon.nirurig",
    clap_features: &["audio-effect", "distortion", "mono", "stereo"],
    vst3_cid: [
        0x4e, 0x52, 0x49, 0x47, 0x7d, 0x31, 0x4c, 0x0a, 0x9e, 0x23, 0x5b, 0xc4, 0x61, 0x8f, 0x2d,
        0x77,
    ],
    vst3_category: "Fx|Distortion",
    lv2_uri: "https://github.com/nirucon/nirux-audio/nirurig",
    lv2_class: "lv2:AmplifierPlugin",
};

pub struct NiruRig {
    shared: Arc<Shared>,
    /// The rig playing.
    engine: Box<engine::Engine>,
    /// The live layer (1.4): MIDI, banks, the switch to a second rig.
    ctl: Arc<live::Ctl>,
    deck: Deck,
    tail: u32,
    latency: u32,
    sr: f32,
}

/// The audio thread's side of the live layer (nothing here allocates
/// after `Deck::new`).
struct Deck {
    /// The old rig ringing out after a switch, and the values it plays.
    spill: Option<Box<engine::Engine>>,
    spill_vals: Vec<f32>,
    /// The values the playing rig played in the last block, and this
    /// block's (the host's with MIDI moves over them).
    prev: Vec<f32>,
    cur: Vec<f32>,
    /// The crossfade: samples left, its length, whether the old rig's
    /// tails spill over.
    xf: usize,
    xf_len: usize,
    spilling: bool,
    /// Quiet samples of the old rig, its age, and a fade-out when cut.
    quiet: usize,
    age: usize,
    cut: usize,
    /// The input of the block (the old rig hears it too).
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    handler: midi::Handler,
    rt: Box<midi::Rt>,
    rt_gen: u64,
    vol: f32,
    vol_t: f32,
    tapper: midi::Tapper,
    tap_bpm: f64,
    clock: u64,
    /// Without a live thread (offline): the second rig between switches.
    spare: Option<Box<engine::Engine>>,
    primed: bool,
}

/// The cut of a spill (ms) when a new switch needs the old rig.
const CUT_MS: f32 = 30.0;
/// The old rig stops once it has been this quiet this long (-100 dBFS,
/// 0.3 s), or after 30 s at the most.
const SPILL_QUIET: f32 = 1e-5;
const SPILL_QUIET_SECS: f32 = 0.3;
const SPILL_MAX_SECS: f32 = 30.0;

impl Deck {
    fn new(max_block: usize) -> Deck {
        let cap = max_block.max(8192);
        Deck {
            spill: None,
            spill_vals: vec![0.0; COUNT],
            prev: vec![0.0; COUNT],
            cur: vec![0.0; COUNT],
            xf: 0,
            xf_len: 1,
            spilling: true,
            quiet: 0,
            age: 0,
            cut: 0,
            in_l: vec![0.0; cap],
            in_r: vec![0.0; cap],
            handler: midi::Handler::default(),
            rt: Box::default(),
            rt_gen: 0,
            vol: 1.0,
            vol_t: 1.0,
            tapper: midi::Tapper::default(),
            tap_bpm: 0.0,
            clock: 0,
            spare: None,
            primed: false,
        }
    }
}

/// The scope slots a switch copies from the stage to the host (what the
/// loader found for the new rig: capture and IR statuses).
fn status_slots() -> impl Iterator<Item = usize> {
    use engine::*;
    [
        SC_NAM,
        SC_IR,
        SC_PACK_AMP,
        SC_PACK_CAB,
        SC_NAM_FALLBACK,
        SC_STAND_IN,
        SC_STAND_IN_DB,
        SC_REV_IR,
        SC_REV_IR_SECS,
    ]
    .into_iter()
    .chain(SC_SLOT_NAM0..SC_SLOT_NAM0 + SLOTS)
    .chain(SC_SLOT_IR0..SC_SLOT_IR0 + SLOTS)
    .chain(SC_SLOT_IR_SECS0..SC_SLOT_IR_SECS0 + SLOTS)
}

impl NiruRig {
    /// An instance without the loader thread: everything is built when a
    /// block needs it (offline rendering and tests).
    pub fn new_offline(sample_rate: f32, shared: Arc<Shared>) -> NiruRig {
        let sr = sample_rate.max(8000.0);
        let engine = Box::new(engine::Engine::new(sr, shared.clone(), false));
        let latency = engine.latency(&shared.snapshot());
        let ctl = live::Ctl::new(shared.clone(), sr, false);
        NiruRig {
            engine,
            shared,
            ctl,
            deck: Deck::new(8192),
            tail: 0,
            latency,
            sr,
        }
    }

    /// The live control (tests and pictures).
    pub fn live(&self) -> &Arc<live::Ctl> {
        &self.ctl
    }

    /// Without a live thread: make the second rig play `p` now and switch
    /// to it at the next block, as a footswitch would (tests and offline
    /// renders of a switch).
    pub fn switch_now(&mut self, p: &niruaudio::preset::Preset) {
        let sr = self.sr;
        if self.deck.spill.is_some() {
            // Offline the old rig may simply go (there is no deadline).
            self.deck.spare = self.deck.spill.take();
        }
        let ctl = self.ctl.clone();
        let mut e = self
            .deck
            .spare
            .take()
            .unwrap_or_else(|| Box::new(engine::Engine::new(sr, ctl.stage.clone(), false)));
        e.reset();
        e.set_shared(ctl.stage.clone());
        live::apply_preset(&ctl.stage, p, false);
        let values = ctl.stage.snapshot();
        let ctx = Context {
            transport: Transport {
                offline: true,
                ..Transport::default()
            },
            shared: &ctl.stage,
            sample_rate: sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let mut l = [0.0f32; 256];
        let mut r = [0.0f32; 256];
        for _ in 0..((0.15 * sr) as usize / 256 + 2) {
            l.fill(0.0);
            r.fill(0.0);
            e.process(&values, &ctx, &mut l, &mut r);
        }
        live::apply_preset(&self.shared, p, false);
        *ctl.incoming.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
        ctl.incoming_ready
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Take a rig the live layer made ready (the start of a switch).
    /// True when it did: this block plays the preset's values as the
    /// stage holds them (the host's may be half put in place).
    fn take_incoming(&mut self) -> bool {
        use std::sync::atomic::Ordering;
        let ctl = &self.ctl;
        if !ctl.incoming_ready.load(Ordering::Acquire) || self.deck.spill.is_some() {
            return false;
        }
        let Ok(mut slot) = ctl.incoming.try_lock() else {
            return false;
        };
        let Some(new) = slot.take() else {
            return false;
        };
        drop(slot);
        ctl.incoming_ready.store(false, Ordering::Release);
        let d = &mut self.deck;
        d.spill_vals.copy_from_slice(&d.prev);
        let mut old = std::mem::replace(&mut self.engine, new);
        self.engine.set_shared(self.shared.clone());
        old.set_shared(ctl.stage.clone());
        d.spill = Some(old);
        d.xf_len = (ctl.xfade.load(Ordering::Acquire) as usize).max(1);
        d.xf = d.xf_len;
        d.spilling = ctl.spill.load(Ordering::Acquire);
        d.quiet = 0;
        d.age = 0;
        d.cut = 0;
        for i in status_slots() {
            self.shared.scope[i].set(ctl.stage.scope[i].get());
        }
        for (i, v) in d.cur.iter_mut().enumerate() {
            *v = ctl.stage.get(i);
        }
        ctl.hold.store(false, Ordering::Release);
        ctl.swaps.fetch_add(1, Ordering::AcqRel);
        self.shared.scope[live::sc(live::L_XF)].set(1.0);
        self.shared.scope[live::sc(live::L_SPILL)].set(1.0);
        true
    }

    /// The old rig is done: back to the live layer as the next spare.
    fn give_back_spill(&mut self) {
        use std::sync::atomic::Ordering;
        if !self.ctl.threaded {
            self.deck.spare = self.deck.spill.take();
        } else if let Ok(mut slot) = self.ctl.returned.try_lock() {
            if slot.is_none() {
                *slot = self.deck.spill.take();
                self.ctl.returned_ready.store(true, Ordering::Release);
            }
        }
        if self.deck.spill.is_none() {
            self.shared.scope[live::sc(live::L_SPILL)].set(0.0);
            self.shared.scope[live::sc(live::L_XF)].set(0.0);
        }
    }

    /// MIDI: mappings, program changes, learn (see `midi.rs`).
    fn midi(&mut self, notes: &[Note], values_now: bool) {
        use std::sync::atomic::Ordering;
        let ctl = self.ctl.clone();
        let d = &mut self.deck;
        let g = ctl.rt_gen.load(Ordering::Acquire);
        if g != d.rt_gen {
            if let Ok(rt) = ctl.rt.try_lock() {
                *d.rt = *rt;
                d.rt_gen = g;
            }
        }
        if notes.is_empty() {
            return;
        }
        let _ = values_now;
        let wah = (0..SLOTS)
            .find(|&s| slot_kind(&d.cur, s) == Kind::Wah)
            .map(|s| slot_base(s) + S_A);
        let sc = |i: usize| &self.shared.scope[live::sc(i)];
        for n in notes {
            let mut acts = [None; 8];
            let mut k = 0;
            let learning = ctl.learning.load(Ordering::Acquire);
            {
                let cur = &d.cur;
                d.handler
                    .handle(&d.rt, n, &|i| cur[i], wah, learning, &mut |a| {
                        if k < acts.len() {
                            acts[k] = Some(a);
                            k += 1;
                        }
                    });
            }
            let m = sc(live::L_MIDI);
            m.set(m.get() + 1.0);
            if let niruaudio::plugin::NoteKind::Cc(c, v) = n.kind {
                sc(live::L_LAST_CC).set(c as f32 + 1.0);
                sc(live::L_LAST_VAL).set(v);
            }
            for a in acts.into_iter().flatten() {
                match a {
                    midi::Act::Param(i, v) => {
                        self.shared.set_from_audio(i, v);
                        d.cur[i] = PARAMS[i].sanitize(v);
                    }
                    midi::Act::Cmd(c) => {
                        ctl.ring.push(c.encode());
                    }
                    midi::Act::Volume(v) => {
                        d.vol_t = v;
                        sc(live::L_VOL).set(v);
                    }
                    midi::Act::Tap => {
                        let t = (d.clock + n.offset as u64) as f64 / self.sr as f64;
                        if let Some(b) = d.tapper.tap(t) {
                            d.tap_bpm = b;
                            sc(live::L_TAP).set(b as f32);
                        }
                        let taps = sc(live::L_TAPS);
                        taps.set(taps.get() + 1.0);
                    }
                    midi::Act::Stage => {
                        let s = sc(live::L_STAGE);
                        s.set(if s.get() > 0.5 { 0.0 } else { 1.0 });
                        ctl.armed.store(true, Ordering::Release);
                    }
                    midi::Act::Learned(src, ch) => {
                        ctl.learned
                            .store(live::learned_word(src, ch), Ordering::Release);
                        ctl.learning.store(false, Ordering::Release);
                    }
                }
            }
            live::bump(&self.shared);
        }
    }

    /// One block through the rig, a switch's crossfade and the old rig's
    /// tails, MIDI and the live volume.
    fn run(&mut self, values: &[f32], ctx: &Context, notes: &[Note], l: &mut [f32], r: &mut [f32]) {
        use std::sync::atomic::Ordering;
        let n = l.len().min(r.len());
        if !self.deck.primed {
            self.deck.primed = true;
            if values.len() >= COUNT {
                self.deck.prev.copy_from_slice(&values[..COUNT]);
            }
        }
        let swapped = self.take_incoming();
        let hold = self.ctl.hold.load(Ordering::Acquire);
        let moved = swapped || hold || !notes.is_empty();
        if values.len() >= COUNT && !swapped {
            if hold {
                let d = &mut self.deck;
                d.cur.copy_from_slice(&d.prev);
            } else if moved {
                self.deck.cur.copy_from_slice(&values[..COUNT]);
            }
        }
        self.midi(notes, moved);
        // The tapped tempo, when there is one, over the host's (a tap in
        // the editor too).
        let et = &self.shared.scope[live::sc(live::L_EDITOR_TAP)];
        if et.get() > 0.0 {
            self.deck.tap_bpm = et.get() as f64;
            et.set(0.0);
        }
        let tap = self.deck.tap_bpm;
        let mut transport = ctx.transport;
        if tap > 0.0 {
            transport.tempo = tap;
        }
        self.shared.scope[live::sc(live::L_BPM)].set(transport.bpm() as f32);
        let ctx2 = Context {
            transport,
            shared: ctx.shared,
            sample_rate: ctx.sample_rate,
            notes: &[],
            block_offset: ctx.block_offset,
            sidechain: ctx.sidechain,
        };
        let spill = self.deck.spill.is_some();
        let cap = self.deck.in_l.len();
        if spill && n <= cap {
            self.deck.in_l[..n].copy_from_slice(&l[..n]);
            self.deck.in_r[..n].copy_from_slice(&r[..n]);
        } else if spill {
            // A block longer than ever expected: no crossfade.
            self.deck.cut = 1;
        }
        let t0 = spill.then(std::time::Instant::now);
        {
            let v: &[f32] = if moved && values.len() >= COUNT {
                &self.deck.cur
            } else {
                values
            };
            self.engine.process(v, &ctx2, l, r);
            if values.len() >= COUNT {
                self.deck.prev.copy_from_slice(&v[..COUNT]);
            }
        }
        if spill && n <= cap {
            self.spill_block(&ctx2, l, r, n);
            if let Some(t0) = t0 {
                let block = n as f32 / self.sr;
                self.shared.scope[live::sc(live::L_CPU2)]
                    .set(100.0 * t0.elapsed().as_secs_f32() / block.max(1e-6));
            }
        } else if spill {
            self.give_back_spill();
        }
        // The live volume pedal.
        let d = &mut self.deck;
        if d.vol != 1.0 || d.vol_t != 1.0 {
            let k = 1.0 - (-1.0 / (0.01 * self.sr)).exp();
            for i in 0..n {
                d.vol += k * (d.vol_t - d.vol);
                l[i] *= d.vol;
                r[i] *= d.vol;
            }
            if (d.vol - d.vol_t).abs() < 1e-6 {
                d.vol = d.vol_t;
            }
        }
        d.clock += n as u64;
    }

    /// The old rig's share of a block: its input fading out (spillover)
    /// or its output fading out, under the new rig fading in.
    fn spill_block(&mut self, ctx: &Context, l: &mut [f32], r: &mut [f32], n: usize) {
        use std::sync::atomic::Ordering;
        if self.ctl.cut_spill.load(Ordering::Acquire) && self.deck.cut == 0 {
            self.deck.cut = ((CUT_MS * 0.001 * self.sr) as usize).max(1);
        }
        let cut_len = ((CUT_MS * 0.001 * self.sr) as usize).max(1);
        let d = &mut self.deck;
        let Some(old) = d.spill.as_mut() else {
            return;
        };
        let mut i = 0;
        let mut peak = 0.0f32;
        while i < n {
            let m = (n - i).min(256);
            let mut a = [0.0f32; 256];
            let mut b = [0.0f32; 256];
            let mut gnew = [1.0f32; 256];
            for k in 0..m {
                let pos = d.xf_len - d.xf.saturating_sub(k);
                let w = if d.xf > k {
                    let t = pos as f32 / d.xf_len as f32;
                    0.5 - 0.5 * (std::f32::consts::PI * t).cos()
                } else {
                    1.0
                };
                gnew[k] = w;
                let gin = if d.spilling { 1.0 - w } else { 1.0 };
                a[k] = d.in_l[i + k] * gin;
                b[k] = d.in_r[i + k] * gin;
            }
            old.process(&d.spill_vals, ctx, &mut a[..m], &mut b[..m]);
            for k in 0..m {
                let mut gold = if d.spilling { 1.0 } else { 1.0 - gnew[k] };
                if d.cut > 0 {
                    gold *= d.cut as f32 / cut_len as f32;
                    d.cut = d.cut.saturating_sub(1).max(if d.cut == 1 { 0 } else { 1 });
                }
                let (x, y) = (a[k] * gold, b[k] * gold);
                peak = peak.max(x.abs()).max(y.abs());
                l[i + k] = l[i + k] * gnew[k] + x;
                r[i + k] = r[i + k] * gnew[k] + y;
            }
            d.xf = d.xf.saturating_sub(m);
            i += m;
        }
        d.age += n;
        if d.xf == 0 {
            self.shared.scope[live::sc(live::L_XF)].set(0.0);
        }
        d.quiet = if peak < SPILL_QUIET { d.quiet + n } else { 0 };
        let done = d.xf == 0
            && (!d.spilling
                || d.quiet as f32 >= SPILL_QUIET_SECS * self.sr
                || d.age as f32 >= SPILL_MAX_SECS * self.sr
                || d.cut == 1);
        if d.age as f32 >= SPILL_MAX_SECS * self.sr && d.cut == 0 && d.spilling {
            // Held too long (a frozen reverb): faded out.
            d.cut = cut_len;
        }
        if done {
            d.cut = 0;
            self.give_back_spill();
        }
    }
}

impl Plugin for NiruRig {
    fn info() -> &'static PluginInfo {
        static I: PluginInfo = INFO;
        &I
    }

    fn params() -> &'static [ParamInfo] {
        &PARAMS
    }

    fn factory_presets() -> &'static [&'static str] {
        FACTORY
    }

    fn editor() -> EditorSpec {
        ui::editor_spec()
    }

    fn strings() -> &'static [&'static str] {
        STRINGS
    }

    fn preset_strings() -> &'static [usize] {
        // A preset names its pack amp, cab and captures; the user's own
        // NAM and IR files (`nam`, `ir`) stay the project's.
        PRESET_STRINGS
    }

    fn scope_len() -> usize {
        engine::SCOPE_LEN
    }

    fn lv2() -> bool {
        false
    }

    fn new(sample_rate: f32, max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sample_rate.max(8000.0);
        let engine = Box::new(engine::Engine::new(sr, shared.clone(), true));
        // 1.7.0 timing: the latency is known before the first block (the
        // nominal one while a capture loads), so the host compensates it
        // from the start.
        let latency = engine.latency(&shared.snapshot());
        let ctl = live::Ctl::new(shared.clone(), sr, true);
        live::spawn(ctl.clone(), engine.mailboxes());
        NiruRig {
            engine,
            shared,
            ctl,
            deck: Deck::new(max_block),
            tail: 0,
            latency,
            sr,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.run(values, ctx, ctx.notes, l, r);
        self.tail = self.engine.tail(values);
        // 1.7.0 timing: a change (a capture loaded at another rate than
        // the nominal one) is seen by the host after this block and
        // compensated from then on.
        self.latency = self.engine.latency(values);
        self.shared.scope[engine::SC_LATENCY].set(self.latency as f32);
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        ui::draw(id, c, rect, shared, pal);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        ui::background(id, c, rect, pal);
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        ui::look(id, shared)
    }

    fn display_mouse(
        id: u32,
        ev: niruaudio::gui::editor::MouseEvent,
        x: f32,
        y: f32,
        rect: R,
        shared: &Shared,
    ) -> bool {
        ui::mouse(id, ev, x, y, rect, shared)
    }

    fn display_key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
        ui::key(ev, shared)
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        ui::help(id, x, y, rect, shared)
    }

    fn frame_rate(_shared: &Shared) -> u32 {
        30
    }

    fn hw_knobs() -> &'static [niruaudio::hw::HwKnob] {
        // The NIRUX eight knobs (CC 70 to 77); naming them also gives the
        // rig a MIDI input in every host (1.4: foot controllers).
        use niruaudio::hw::knob;
        static K: [niruaudio::hw::HwKnob; 8] = [
            knob(GAIN, "Gain"),
            knob(BASS, "Bass"),
            knob(MID, "Middle"),
            knob(TREBLE, "Treble"),
            knob(MASTER, "Master"),
            knob(ROOM, "Room"),
            knob(FX_MIX, "FX mix"),
            knob(OUTPUT, "Output"),
        ];
        &K
    }

    fn hw_knob_taken(shared: &Shared, cc: u8) -> bool {
        live::hw_taken(shared, cc)
    }

    fn live_midi() -> bool {
        true
    }

    fn tail_samples(&self) -> u32 {
        self.tail
    }

    fn latency(&self) -> u32 {
        self.latency
    }
}

niruaudio::export_plugin!(NiruRig);

#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod nam_tests;
#[cfg(test)]
mod perf_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod time_tests;
#[cfg(test)]
mod v13_tests;

/// The standalone app (`niruapp`): the guitar on the audio input played
/// through the rig.
impl niruapp::AppPlugin for NiruRig {
    fn app_render(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        // No input (the output opened without one): the rig hears silence.
        l.fill(0.0);
        r.fill(0.0);
        self.app_render_input(values, transport, notes, (&[], &[]), l, r);
    }

    fn app_render_input(
        &mut self,
        values: &[f32],
        transport: &Transport,
        notes: &[Note],
        input: (&[f32], &[f32]),
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len().min(r.len());
        if input.0.len() >= n && input.1.len() >= n {
            l[..n].copy_from_slice(&input.0[..n]);
            r[..n].copy_from_slice(&input.1[..n]);
        }
        let shared = self.shared.clone();
        let ctx = Context {
            transport: *transport,
            shared: &shared,
            sample_rate: self.sr,
            notes,
            block_offset: 0,
            sidechain: None,
        };
        // The app is the live rig (a laptop on stage): the second rig and
        // the preload are made from the start.
        self.ctl
            .armed
            .store(true, std::sync::atomic::Ordering::Release);
        self.process(values, &ctx, l, r);
    }

    fn app_tempo(_values: &[f32]) -> f64 {
        120.0
    }

    fn app_input() -> Option<niruapp::AppCaptureMode> {
        // A guitar on input 1 of the interface, on both sides.
        Some(niruapp::AppCaptureMode::Left)
    }

    fn restore_session(shared: &Shared, text: Option<&str>) -> bool {
        if let Some(t) = text {
            if niruaudio::plugin::load_session::<NiruRig>(shared, t) {
                return true;
            }
        }
        // A first start: the factory Init.
        if let Some(p) = FACTORY
            .first()
            .map(|t| niruaudio::preset::parse_preset(&PARAMS, t, true))
        {
            shared.apply(&p.values, &p.name, false);
        }
        false
    }
}
