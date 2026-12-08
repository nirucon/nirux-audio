//! NIRUREF: reference tracks on the master bus. Load up to four finished
//! songs you want to sound like, hear them in place of your mix at the
//! same loudness with one click, and compare tonal balance, loudness,
//! dynamics and stereo width side by side, with plain guidance. The mix
//! path has no latency and is passed bit for bit while you listen to it.
//! CLAP and VST3 (it loads files, so no LV2). See NOTES.md.
pub mod decode;
pub mod display;
pub mod engine;
pub mod guide;
pub mod meter;
pub mod params;
pub mod resample;

use engine::{scope, Link, Loader, RefAudio};
use meter::{stat, Analyzer, BANDS};
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::plugin::{Context, Plugin, PluginInfo};
use niruaudio::shared::Shared;
use params::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub static FACTORY: &[&str] = &[
    include_str!("../presets/01-init.toml"),
    include_str!("../presets/02-quick-ab.toml"),
    include_str!("../presets/03-blind-swap.toml"),
    include_str!("../presets/04-mono-check.toml"),
    include_str!("../presets/14-song-section.toml"),
    include_str!("../presets/05-doom-master.toml"),
    include_str!("../presets/06-death-industrial.toml"),
    include_str!("../presets/07-dark-ambient.toml"),
    include_str!("../presets/08-ritual-percussion.toml"),
    include_str!("../presets/09-death-metal-loud.toml"),
    include_str!("../presets/10-streaming-14.toml"),
    include_str!("../presets/11-apple-16.toml"),
    include_str!("../presets/12-loud-master-9.toml"),
    include_str!("../presets/13-broadcast-23.toml"),
];

pub const INFO: PluginInfo = PluginInfo {
    name: "NIRUREF",
    slug: "niruref",
    vendor: "NIRUX",
    url: "https://github.com/nirucon/nirux-audio",
    version: env!("CARGO_PKG_VERSION"),
    description: "Reference tracks: loudness-matched A/B, tonal balance, dynamics and width",
    clap_id: "io.github.nirucon.niruref",
    clap_features: &["audio-effect", "analyzer", "utility", "stereo"],
    vst3_cid: [
        0x6f, 0x2c, 0xa1, 0x93, 0x4e, 0x0b, 0x47, 0xd8, 0x9a, 0x51, 0x3c, 0xe2, 0x17, 0x84, 0xb5,
        0x0d,
    ],
    vst3_category: "Fx|Analyzer",
    lv2_uri: "https://github.com/nirucon/nirux-audio/niruref",
    lv2_class: "lv2:AnalyserPlugin",
};

/// Text slots saved with the project: the four reference files.
pub const STRINGS: &[&str] = &["ref1", "ref2", "ref3", "ref4"];
/// Formats the file fields offer (more play through ffmpeg).
pub const EXTS: &[&str] = &["wav", "flac", "mp3", "ogg", "aif", "aiff", "m4a", "opus"];
/// The library folder (`~/.local/share/nirux-audio/references`).
pub const LIBRARY: &str = "references";

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 560.0;

/// The longest slice processed at once.
const MAXB: usize = 512;

/// The editor layout (logical pixels): spectrum and meters on top, the
/// guidance and the analysis settings below them, then the references,
/// listening, matching and playback.
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, label| Widget::Knob {
        param,
        x,
        y,
        size: 40.0,
        label,
    };
    let group = |x, y, w, h, label| Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    };
    let switch = |param, x, y, w, label| Widget::Switch {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let file = |slot, x, y, label| Widget::File {
        slot,
        rect: R::new(x, y, 134.0, 22.0),
        label,
        exts: EXTS,
        library: LIBRARY,
        link: None,
    };
    let (gy, sy, ky) = (392.0, 430.0, 494.0);
    let w = vec![
        Widget::Display {
            rect: R::new(16.0, 62.0, 600.0, 206.0),
            id: display::SPECTRUM,
        },
        Widget::Display {
            rect: R::new(628.0, 62.0, 336.0, 206.0),
            id: display::METERS,
        },
        Widget::Display {
            rect: R::new(16.0, 276.0, 600.0, 108.0),
            id: display::GUIDE,
        },
        group(628.0, 276.0, 336.0, 108.0, "Analysis"),
        switch(RESOLUTION, 640.0, 314.0, 156.0, "Resolution"),
        switch(AVERAGE, 808.0, 314.0, 144.0, "Averaging"),
        switch(COMPARE, 640.0, 354.0, 156.0, "Compare with"),
        switch(GUIDANCE, 808.0, 354.0, 144.0, "Guidance"),
        group(16.0, gy, 300.0, 148.0, "References"),
        switch(SLOT, 28.0, sy, 276.0, "Active reference"),
        file(0, 28.0, 476.0, "Ref 1"),
        file(1, 170.0, 476.0, "Ref 2"),
        file(2, 28.0, 516.0, "Ref 3"),
        file(3, 170.0, 516.0, "Ref 4"),
        group(324.0, gy, 190.0, 148.0, "Listen"),
        switch(LISTEN, 336.0, sy, 166.0, "Listen"),
        knob(FADE, 372.0, ky, "Crossfade"),
        Widget::Toggle {
            param: MONO,
            rect: R::new(418.0, 484.0, 84.0, 22.0),
            label: "Mono",
        },
        group(522.0, gy, 226.0, 148.0, "Loudness match"),
        switch(MATCH, 534.0, sy, 202.0, "Match"),
        knob(TARGET, 580.0, ky, "Target"),
        knob(REF_TRIM, 690.0, ky, "Ref trim"),
        group(756.0, gy, 208.0, 148.0, "Playback"),
        switch(SYNC, 768.0, sy, 184.0, "Follow"),
        knob(OFFSET, 806.0, ky, "Start"),
        knob(LOOP, 914.0, ky, "Loop"),
    ];
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "REFERENCE TRACKS",
        widgets: w,
        ..Default::default()
    }
}

pub struct NiruRef {
    shared: Arc<Shared>,
    link: Arc<Link>,
    _loader: Loader,
    sr: f32,
    /// The playing reference, the one fading out after a change, and one
    /// waiting to go back to the loader.
    cur: Option<Box<RefAudio>>,
    old: Option<Box<RefAudio>>,
    retire: Option<Box<RefAudio>>,
    swap: f32,
    swap_step: f32,
    mix_an: Analyzer,
    ref_an: Analyzer,
    rbuf: [Vec<f32>; 2],
    /// Playback time in samples: since song zero (Song) or play start (Free).
    t: i64,
    was_playing: bool,
    play_env: f32,
    /// The reference sounded in the last slice.
    ref_sounding: bool,
    /// 0 = mix, 1 = reference.
    listen: f32,
    ref_db: f32,
    mix_db: f32,
    ref_g: f32,
    mix_g: f32,
    mono: f32,
    seen_reset: f32,
    seen_frames: (u32, u32),
    offline: bool,
}

/// The playback position in the reference for time `t` (samples):
/// the index and a gain that fades 5 ms at loop and file edges.
#[inline]
fn position(
    t: i64,
    len: usize,
    off: usize,
    loop_len: usize,
    free: bool,
    edge: f32,
) -> Option<(usize, f32)> {
    if t < 0 || off >= len {
        return None;
    }
    let t = t as usize;
    let span = if loop_len > 0 {
        loop_len.min(len - off)
    } else if free {
        len - off
    } else {
        0
    };
    let (u, room) = if span > 0 {
        let u = t % span;
        (u, (span - 1 - u).min(u))
    } else {
        let idx = off + t;
        if idx >= len {
            return None;
        }
        (t, len - 1 - idx)
    };
    // At t = 0 the play envelope fades in, so only the ends fade here.
    let g = if span > 0 {
        (room as f32 * edge).min(1.0)
    } else {
        ((len - 1 - (off + u)) as f32 * edge).min(1.0)
    };
    Some((off + u, g))
}

impl NiruRef {
    /// Whether a reference with audio is playing (tests, snap).
    pub fn has_reference(&self) -> bool {
        self.cur.as_ref().is_some_and(|c| !c.is_empty())
    }

    /// The current gains in dB on the reference and the mix (tests).
    pub fn gains_db(&self) -> (f32, f32) {
        (self.ref_db, self.mix_db)
    }

    pub fn mix_stats(&self) -> meter::Stats {
        self.mix_an.stats
    }

    pub fn ref_stats(&self) -> meter::Stats {
        self.ref_an.stats
    }

    /// Take a new reference from the loader; send old ones back.
    fn swap_refs(&mut self) {
        if self.retire.is_some() {
            self.link.spent.give(&mut self.retire);
        }
        if self.old.is_some() && self.swap <= 0.0 && self.retire.is_none() {
            self.retire = self.old.take();
            self.link.spent.give(&mut self.retire);
        }
        if self.old.is_some() || self.retire.is_some() || !self.link.fresh.is_full() {
            return;
        }
        if let Some(new) = self.link.fresh.take(false) {
            let was = self.has_reference();
            self.old = self.cur.replace(new);
            if was && self.has_reference() {
                // A new file while one plays: crossfade 30 ms.
                self.swap = 1.0;
                self.swap_step = 1.0 / (0.03 * self.sr);
            } else {
                self.swap = 0.0;
            }
            self.ref_an.restart();
        }
    }

    fn publish(&mut self) {
        let s = &self.shared.scope;
        let a = &self.mix_an;
        a.publish(
            &s[scope::MIX_STATS..scope::MIX_STATS + stat::LEN],
            &s[scope::MIX_SPEC..scope::MIX_SPEC + BANDS],
        );
        self.ref_an.publish(
            &s[scope::LIVE_STATS..scope::LIVE_STATS + stat::LEN],
            &s[scope::LIVE_SPEC..scope::LIVE_SPEC + BANDS],
        );
        s[scope::REF_GAIN].set(self.ref_db);
        s[scope::MIX_GAIN].set(self.mix_db);
        s[scope::LISTEN_POS].set(self.listen);
        let mut f = 0;
        if self.has_reference() {
            f |= engine::FLAG_LOADED;
        }
        if self.ref_sounding {
            f |= engine::FLAG_PLAYING;
        }
        if self.offline {
            f |= engine::FLAG_OFFLINE;
        }
        s[scope::FLAGS].set(f as f32);
        let g = &s[scope::GEN];
        g.set((g.get() + 1.0) % 1e6);
    }

    fn run(&mut self, v: &[f32], ctx: &Context, at: usize, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let sr = self.sr;
        let playing = ctx.transport.playing;
        let free = v[SYNC] as usize == SYNC_FREE;
        // Follow the song position (Song) when the host gives one.
        if playing && !free {
            if let Some(beats) = ctx.transport.beats {
                let bpm = ctx.transport.bpm();
                let host = (beats * 60.0 / bpm * sr as f64).round() as i64
                    + (ctx.block_offset + at) as i64;
                if (host - self.t).abs() > (sr as i64 / 20).max(2 * n as i64) {
                    self.t = host;
                    self.play_env = 0.0;
                }
            }
        }
        // The reference, read into rbuf.
        let off = (v[OFFSET].max(0.0) * 0.001 * sr) as usize;
        let lp = (v[LOOP].max(0.0) * 0.001 * sr) as usize;
        let edge = 1.0 / (0.005 * sr);
        let env_step = 1.0 / (0.005 * sr);
        let mut sounding = false;
        let has = self.has_reference();
        let [rl, rr] = &mut self.rbuf;
        let (rl, rr) = (&mut rl[..n], &mut rr[..n]);
        if has && playing {
            let cur = self.cur.as_ref().unwrap();
            let len = cur.len();
            for i in 0..n {
                let t = self.t + i as i64;
                let pos = position(t, len, off, lp, free, edge);
                let target = if pos.is_some() { 1.0 } else { 0.0 };
                self.play_env += (target - self.play_env).clamp(-env_step, env_step);
                let (a, b) = match pos {
                    Some((idx, g)) => {
                        let g = g * self.play_env;
                        sounding = true;
                        (cur.l[idx] * g, cur.r[idx] * g)
                    }
                    None => (0.0, 0.0),
                };
                // A replaced reference fades out under the new one.
                if let Some(o) = self.old.as_ref().filter(|_| self.swap > 0.0) {
                    let p = position(t, o.len(), off, lp, free, edge);
                    let k = self.swap;
                    let (oa, ob) = p
                        .map(|(idx, g)| (o.l[idx] * g, o.r[idx] * g))
                        .unwrap_or((0.0, 0.0));
                    rl[i] = a * (1.0 - k) + oa * k;
                    rr[i] = b * (1.0 - k) + ob * k;
                    self.swap = (self.swap - self.swap_step).max(0.0);
                } else {
                    rl[i] = a;
                    rr[i] = b;
                }
            }
        } else {
            rl.fill(0.0);
            rr.fill(0.0);
            self.play_env = 0.0;
            self.swap = 0.0;
        }
        if playing {
            self.t += n as i64;
        }
        self.ref_sounding = sounding;

        // Analysis (it never changes the audio).
        let avg = v[AVERAGE] as usize;
        self.mix_an.set_mode(avg);
        self.ref_an.set_mode(avg);
        self.mix_an.process(l, r);
        if sounding {
            self.ref_an.process(rl, rr);
        }

        // Loudness matching.
        let mode = v[MATCH] as usize;
        let file_i = self.cur.as_ref().and_then(|c| c.integrated);
        let mix_l = self.mix_an.stats.loudness();
        let lim = |x: f32| x.clamp(-30.0, 30.0);
        let hold = (self.ref_db - v[REF_TRIM], self.mix_db);
        let (ref_t, mix_t) = match mode {
            MATCH_SHORT => {
                let (m, r) = (self.mix_an.stats.short, self.ref_an.stats.short);
                if m > -70.0 && r > -70.0 && sounding {
                    (lim(m - r), 0.0)
                } else {
                    (hold.0, 0.0)
                }
            }
            MATCH_INTEGRATED => match (mix_l, file_i) {
                (Some(m), Some(r)) => (lim(m - r), 0.0),
                _ => (hold.0, 0.0),
            },
            MATCH_TARGET => (
                file_i.map(|r| lim(v[TARGET] - r)).unwrap_or(hold.0),
                mix_l.map(|m| lim(v[TARGET] - m)).unwrap_or(hold.1),
            ),
            _ => (0.0, 0.0),
        };
        let ref_t = ref_t + v[REF_TRIM];
        let tau = if mode == MATCH_SHORT { 1.5 } else { 0.4 };
        let k = 1.0 - (-(n as f32) / (tau * sr)).exp();
        self.ref_db += k * (ref_t - self.ref_db);
        let km = 1.0 - (-(n as f32) / (0.4 * sr)).exp();
        self.mix_db += km * (mix_t - self.mix_db);
        if (self.ref_db - ref_t).abs() < 0.002 {
            self.ref_db = ref_t;
        }
        if (self.mix_db - mix_t).abs() < 0.002 {
            self.mix_db = mix_t;
        }
        // Offline renders get the mix untouched.
        let offline = ctx.transport.offline || self.shared.offline.load(Ordering::Relaxed);
        self.offline = offline;
        let want_ref = v[LISTEN] >= 0.5 && has && !offline;
        let mono_t = if v[MONO] >= 0.5 && !offline { 1.0 } else { 0.0 };
        let (mix_g1, ref_g1) = if offline {
            self.listen = 0.0;
            self.mono = 0.0;
            self.mix_db = 0.0;
            (1.0, 1.0)
        } else {
            (
                niruaudio::dsp::db_to_gain(self.mix_db),
                niruaudio::dsp::db_to_gain(self.ref_db),
            )
        };
        let mix_g1 = if self.mix_db == 0.0 { 1.0 } else { mix_g1 };
        let lt = if want_ref { 1.0 } else { 0.0 };
        // The mix bit for bit: nothing to do.
        if self.listen == 0.0
            && lt == 0.0
            && self.mono == 0.0
            && mono_t == 0.0
            && mix_g1 == 1.0
            && self.mix_g == 1.0
        {
            self.ref_g = ref_g1;
            return;
        }
        let lstep = 1.0 / (v[FADE].max(5.0) * 0.001 * sr);
        let mstep = 1.0 / (0.01 * sr);
        let (mg0, rg0) = (self.mix_g, self.ref_g);
        let inv = 1.0 / n as f32;
        for i in 0..n {
            let x = (i + 1) as f32 * inv;
            let mg = mg0 + (mix_g1 - mg0) * x;
            let rg = rg0 + (ref_g1 - rg0) * x;
            self.listen = (self.listen + (lt - self.listen).clamp(-lstep, lstep)).clamp(0.0, 1.0);
            // Eased (smoothstep), then equal power: no corner at either end.
            let e = self.listen * self.listen * (3.0 - 2.0 * self.listen);
            let (b, a) = (e * std::f32::consts::FRAC_PI_2).sin_cos();
            let (a, b) = if self.listen == 0.0 {
                (1.0, 0.0)
            } else {
                (a, b)
            };
            let mut ol = a * mg * l[i] + b * rg * rl[i];
            let mut or = a * mg * r[i] + b * rg * rr[i];
            self.mono += (mono_t - self.mono).clamp(-mstep, mstep);
            if self.mono > 0.0 {
                let m = 0.5 * (ol + or);
                ol += self.mono * (m - ol);
                or += self.mono * (m - or);
            }
            l[i] = ol;
            r[i] = or;
        }
        self.mix_g = mix_g1;
        self.ref_g = ref_g1;
    }
}

impl Plugin for NiruRef {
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
        editor_spec()
    }

    fn strings() -> &'static [&'static str] {
        STRINGS
    }

    fn scope_len() -> usize {
        scope::LEN
    }

    fn lv2() -> bool {
        false
    }

    fn decode_preview(path: &std::path::Path) -> Option<(Vec<Vec<f32>>, u32)> {
        // Previews of the first 30 seconds in the file browser.
        let d = decode::decode_file(path, 0).ok()?;
        let max = d.rate as usize * 30;
        Some((
            d.channels
                .into_iter()
                .map(|mut c| {
                    c.truncate(max);
                    c
                })
                .collect(),
            d.rate,
        ))
    }

    fn new(sample_rate: f32, _max_block: usize, shared: Arc<Shared>) -> Self {
        let sr = sample_rate.max(8000.0);
        for i in 0..scope::LEN {
            shared.scope[i].set(0.0);
        }
        for i in scope::MIX_SPEC..scope::MIX_STATS {
            shared.scope[i].set(meter::FLOOR);
        }
        let empty = meter::Stats::default();
        for base in [scope::MIX_STATS, scope::LIVE_STATS, scope::FILE_STATS] {
            empty.write(&shared.scope[base..base + stat::LEN]);
        }
        shared.scope[scope::LOADED_SLOT].set(-1.0);
        let link = Arc::new(Link::default());
        let loader = engine::spawn(shared.clone(), sr, link.clone());
        NiruRef {
            seen_reset: shared.scope[scope::RESET].get(),
            shared,
            link,
            _loader: loader,
            sr,
            cur: None,
            old: None,
            retire: None,
            swap: 0.0,
            swap_step: 0.0,
            mix_an: Analyzer::new(sr),
            ref_an: Analyzer::new(sr),
            rbuf: [vec![0.0; MAXB], vec![0.0; MAXB]],
            t: 0,
            was_playing: false,
            play_env: 0.0,
            ref_sounding: false,
            listen: 0.0,
            ref_db: 0.0,
            mix_db: 0.0,
            ref_g: 1.0,
            mix_g: 1.0,
            mono: 0.0,
            seen_frames: (0, 0),
            offline: false,
        }
    }

    fn reset(&mut self) {
        self.mix_an.reset();
        self.ref_an.reset();
        self.t = 0;
        self.play_env = 0.0;
        self.was_playing = false;
    }

    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]) {
        self.swap_refs();
        let reset = self.shared.scope[scope::RESET].get();
        let playing = ctx.transport.playing;
        if reset != self.seen_reset || (playing && !self.was_playing) {
            self.seen_reset = reset;
            self.mix_an.restart();
            self.ref_an.restart();
            if playing && !self.was_playing {
                self.t = 0;
                self.play_env = 0.0;
            }
        }
        self.was_playing = playing;
        let n = l.len();
        let mut at = 0;
        while at < n {
            let e = (at + MAXB).min(n);
            self.run(values, ctx, at, &mut l[at..e], &mut r[at..e]);
            at = e;
        }
        let frames = (self.mix_an.frames, self.ref_an.frames);
        if self.mix_an.fresh || self.ref_an.fresh || frames != self.seen_frames {
            self.mix_an.fresh = false;
            self.ref_an.fresh = false;
            self.seen_frames = frames;
            self.publish();
        }
        let s = &self.shared.scope;
        let pos = self
            .cur
            .as_ref()
            .filter(|c| !c.is_empty())
            .map(|c| {
                let off = (values[OFFSET].max(0.0) * 0.001 * self.sr) as usize;
                let lp = (values[LOOP].max(0.0) * 0.001 * self.sr) as usize;
                let free = values[SYNC] as usize == SYNC_FREE;
                position(self.t, c.len(), off, lp, free, 1.0)
                    .map(|(i, _)| i as f32 / self.sr)
                    .unwrap_or(-1.0)
            })
            .unwrap_or(-1.0);
        s[scope::PLAY_POS].set(pos);
        s[scope::LISTEN_POS].set(self.listen);
    }

    fn busy(&self) -> bool {
        // While the reference is heard the host must keep calling process
        // even when the mix is silent.
        self.listen > 0.0 || (self.has_reference() && self.shared.get(LISTEN) >= 0.5)
    }

    fn lcd_note(shared: &Shared) -> String {
        let slot = (shared.get(SLOT).max(0.0) as usize).min(SLOTS.len() - 1);
        let t = engine::file_title(&shared.string(slot));
        if t.is_empty() {
            String::new()
        } else {
            let t: String = t.chars().take(22).collect();
            t.to_uppercase()
        }
    }

    fn draw_display(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
        display::draw(id, c, rect, shared, pal);
    }

    fn draw_display_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
        display::background(id, c, rect, pal);
    }

    fn display_look(id: u32, shared: &Shared) -> u64 {
        display::look(id, shared)
    }

    fn display_mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
        display::mouse(id, ev, x, y, rect, shared)
    }

    fn display_help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
        display::help(id, x, y, rect, shared)
    }

    fn latency(&self) -> u32 {
        0
    }
}

niruaudio::export_plugin!(NiruRef);

#[cfg(test)]
mod tests;
