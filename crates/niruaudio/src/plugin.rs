//! The interface a NIRUX audio plugin implements once; the wrappers turn
//! it into CLAP, VST3 and LV2.
use crate::param::ParamInfo;
use crate::shared::{Meters, Shared};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub struct PluginInfo {
    pub name: &'static str,
    /// Lower case, used for files and directories ("nirutape").
    pub slug: &'static str,
    pub vendor: &'static str,
    pub url: &'static str,
    pub version: &'static str,
    pub description: &'static str,
    /// Reverse-DNS CLAP id.
    pub clap_id: &'static str,
    pub clap_features: &'static [&'static str],
    /// The VST3 class id (16 bytes).
    pub vst3_cid: [u8; 16],
    /// VST3 sub-categories, e.g. "Fx|Distortion".
    pub vst3_category: &'static str,
    pub lv2_uri: &'static str,
    /// The LV2 plugin class, e.g. "lv2:DistortionPlugin".
    pub lv2_class: &'static str,
}

/// What the host tells the plugin about the current block.
#[derive(Clone, Copy, Debug, Default)]
pub struct Transport {
    /// Rendering offline (faster than real time).
    pub offline: bool,
    /// The transport is playing (unknown hosts: true).
    pub playing: bool,
    /// Tempo in beats per minute, 0 when the host does not say.
    pub tempo: f64,
    /// Song position in quarter notes, when the host says (for synced LFOs).
    pub beats: Option<f64>,
    /// The time signature (numerator, denominator), when the host says.
    pub tsig: Option<(u32, u32)>,
    /// Where the current bar started (quarter notes, on the `beats`
    /// scale), when the host says.
    pub bar_start: Option<f64>,
}

impl Transport {
    /// The tempo, or 120 when the host gives none.
    pub fn bpm(&self) -> f64 {
        if self.tempo > 1.0 {
            self.tempo
        } else {
            120.0
        }
    }

    /// A bar's length in quarter notes: the host's time signature, else
    /// 4/4.
    pub fn bar_beats(&self) -> f64 {
        match self.tsig {
            Some(t) => meter_beats(t),
            None => 4.0,
        }
    }
}

/// A time signature's bar length in quarter notes (4.0 for 4/4; nonsense
/// gives 4/4).
pub fn meter_beats((num, den): (u32, u32)) -> f64 {
    if (1..=64).contains(&num) && matches!(den, 1 | 2 | 4 | 8 | 16 | 32) {
        num as f64 * 4.0 / den as f64
    } else {
        4.0
    }
}

/// A note or controller event for instruments, `offset` samples into
/// the block `process` gets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub offset: u32,
    pub kind: NoteKind,
    /// MIDI channel 0..15.
    pub channel: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteKind {
    /// Key 0..127, velocity 0..1.
    On {
        key: u8,
        velocity: f32,
    },
    Off {
        key: u8,
        velocity: f32,
    },
    /// Stop a voice at once (CLAP choke).
    Choke {
        key: u8,
    },
    /// Pitch bend, -1..1.
    Bend(f32),
    /// Controller number and value 0..1 (1 = mod wheel, 64 = sustain).
    Cc(u8, f32),
    /// All notes off (CC 123, `sound: false`: notes release and tails
    /// ring out) or all sound off (CC 120, `sound: true`: everything stops
    /// at once, tails too, as fast as the plugin can without a click).
    /// A plugin with no hard stop treats both alike (`AllOff { .. }`).
    AllOff {
        sound: bool,
    },
    /// Channel aftertouch (pressure), 0..1.
    Pressure(f32),
    /// Polyphonic aftertouch on one key, 0..1.
    PolyPressure {
        key: u8,
        value: f32,
    },
    /// Program change 0..127.
    Program(u8),
}

impl Note {
    /// Decode a 3-byte MIDI message.
    pub fn from_midi(offset: u32, data: [u8; 3]) -> Option<Note> {
        let status = data[0] & 0xf0;
        let channel = data[0] & 0x0f;
        let kind = match status {
            0x90 if data[2] > 0 => NoteKind::On {
                key: data[1] & 0x7f,
                velocity: data[2] as f32 / 127.0,
            },
            0x80 | 0x90 => NoteKind::Off {
                key: data[1] & 0x7f,
                velocity: data[2] as f32 / 127.0,
            },
            0xe0 => {
                let v = ((data[2] as i32) << 7 | data[1] as i32) - 8192;
                NoteKind::Bend(v as f32 / 8192.0)
            }
            0xb0 if data[1] == 120 => NoteKind::AllOff { sound: true },
            0xb0 if data[1] == 123 => NoteKind::AllOff { sound: false },
            0xb0 => NoteKind::Cc(data[1] & 0x7f, data[2] as f32 / 127.0),
            0xd0 => NoteKind::Pressure((data[1] & 0x7f) as f32 / 127.0),
            0xa0 => NoteKind::PolyPressure {
                key: data[1] & 0x7f,
                value: (data[2] & 0x7f) as f32 / 127.0,
            },
            0xc0 => NoteKind::Program(data[1] & 0x7f),
            _ => return None,
        };
        Some(Note {
            offset,
            kind,
            channel,
        })
    }
}

/// Sort events by time in place without allocating (the standard stable
/// sort may take scratch memory). Hosts deliver events in order, so this
/// is usually one pass over a sorted list.
pub fn sort_events<T, K: Ord>(v: &mut [T], key: impl Fn(&T) -> K) {
    for i in 1..v.len() {
        let mut j = i;
        while j > 0 && key(&v[j - 1]) > key(&v[j]) {
            v.swap(j - 1, j);
            j -= 1;
        }
    }
}

/// A parameter event with this bit in its index is a modulation (NIRUDAW
/// 1.6.1): its value is an offset in the normalised range (-1..1) put on
/// top of the parameter's stored value for this process call only. The
/// stored value (the knob, the saved state) is not changed. Hosts that
/// do not set it see no difference.
pub const MOD_EVENT: usize = 1 << 30;

/// Parameter events closer than this to the start of a slice are applied
/// at its start instead of splitting the block: dense automation (a value
/// every sample) would otherwise cost a `process` call per sample.
pub const MIN_SLICE: usize = 16;

/// Effect or instrument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginKind {
    /// Audio in, audio out.
    Effect,
    /// Notes in, audio out (no audio input).
    Instrument,
}

/// Everything a plugin's `process` can read besides the parameter values.
pub struct Context<'a> {
    pub transport: Transport,
    pub shared: &'a Shared,
    pub sample_rate: f32,
    /// Notes in this block, sorted by offset (instruments).
    pub notes: &'a [Note],
    /// Sample position of this block within the host block.
    pub block_offset: usize,
    /// The sidechain input (`Plugin::sidechain`), when the host feeds it.
    pub sidechain: Option<(&'a [f32], &'a [f32])>,
}

/// One extra stereo output (`Plugin::aux_outputs`).
pub type AuxBus<'a> = (&'a mut [f32], &'a mut [f32]);

/// The most extra stereo outputs a plugin may have (NIRUDRUMS 2.0 has 19).
pub const MAX_AUX: usize = 32;

pub trait Plugin: Send + 'static {
    fn info() -> &'static PluginInfo;
    fn params() -> &'static [ParamInfo];
    /// Factory presets in the preset text format.
    fn factory_presets() -> &'static [&'static str];
    /// The editor: its size in logical pixels and how it is laid out.
    fn editor() -> crate::gui::EditorSpec;

    /// `shared` stays valid for the instance's life; a plugin that loads
    /// files (models, impulse responses) watches `shared.strings` from its
    /// own thread, never from `process`.
    fn new(sample_rate: f32, max_block: usize, shared: Arc<Shared>) -> Self;
    fn reset(&mut self);
    /// Process a stereo block in place with the current plain values.
    /// Instruments get silence in `l` and `r` and write their sound there.
    fn process(&mut self, values: &[f32], ctx: &Context, l: &mut [f32], r: &mut [f32]);
    /// Effect (default) or instrument.
    fn kind() -> PluginKind {
        PluginKind::Effect
    }
    /// Names of extra stereo outputs besides the main one (a drum
    /// machine's separate outputs). The host enables them on request.
    fn aux_outputs() -> &'static [&'static str] {
        &[]
    }
    /// Like `process`, with the extra outputs (zeroed before the call).
    /// Plugins with `aux_outputs` implement this instead of `process`.
    fn process_aux(
        &mut self,
        values: &[f32],
        ctx: &Context,
        l: &mut [f32],
        r: &mut [f32],
        _aux: &mut [AuxBus],
    ) {
        self.process(values, ctx, l, r);
    }
    /// Names for MIDI keys (a drum machine's voices): shown in the host's
    /// MIDI editor (CLAP note names) and written as a REAPER note-name file.
    fn note_names() -> &'static [(u8, &'static str)] {
        &[]
    }
    /// Whether the plugin has a stereo sidechain input (ducking, gating
    /// or keying from another track). CLAP and VST3 only.
    fn sidechain() -> bool {
        false
    }
    /// Instruments only: whether the instrument also has the track's audio
    /// as an input (a sampler that records). Its `process` then gets the
    /// input in `l` and `r` instead of silence and writes its sound there.
    fn instrument_input() -> bool {
        false
    }
    /// 32-bit words saved with the project besides the parameters (a drum
    /// machine's patterns). Read and written lock-free via `Shared::data`.
    fn data_len() -> usize {
        0
    }
    /// The mouse in display `id` (`Widget::Display`): `x`, `y` are logical
    /// pixels inside `rect`. Return true when handled (the editor redraws).
    fn display_mouse(
        _id: u32,
        _ev: crate::gui::editor::MouseEvent,
        _x: f32,
        _y: f32,
        _rect: crate::gui::canvas::R,
        _shared: &Shared,
    ) -> bool {
        false
    }
    /// A key for the plugin's displays (a text field being edited, a
    /// shortcut). Offered first whenever no LCD entry, menu or file
    /// browser is open; return true when taken (the displays are drawn
    /// again), false to leave the key to the editor (arrows step presets,
    /// '/' searches). Pastes (`Shared::request_paste`) arrive here too.
    fn display_key(_ev: &crate::gui::keys::KeyEvent, _shared: &Shared) -> bool {
        false
    }
    /// False when choosing a preset must not replace the data words (a drum
    /// machine whose kits are sounds and whose patterns load separately).
    fn presets_load_data() -> bool {
        true
    }
    /// Hover help for the spot `x`, `y` in display `id` (a control the
    /// plugin draws itself): one short line, or None.
    fn display_help(
        _id: u32,
        _x: f32,
        _y: f32,
        _rect: crate::gui::canvas::R,
        _shared: &Shared,
    ) -> Option<String> {
        None
    }
    /// Text slots saved with the project besides the parameters (a model
    /// file, an impulse response). Their keys, in order.
    fn strings() -> &'static [&'static str] {
        &[]
    }
    /// The text slots (indices into `strings`) a preset carries, such as
    /// a drum machine's sample per voice. Choosing a preset sets each of
    /// them (to "" when the preset has none) and saving a user preset
    /// writes them in its `[strings]` section; the others belong to the
    /// project only.
    fn preset_strings() -> &'static [usize] {
        &[]
    }
    /// A short note the LCD shows under the preset name, after the
    /// category ("10 SAMPLES"); empty for none. Editor thread, cheap.
    fn lcd_note(_shared: &Shared) -> String {
        String::new()
    }
    /// Whether the instance plays file previews (`crate::preview`): by
    /// default the plugins that load files.
    fn preview() -> bool {
        !Self::strings().is_empty()
    }
    /// Decode a file for a preview: channels and rate. WAV by default; a
    /// plugin with its own decoders (more formats) gives them here.
    /// Runs on the preview worker thread.
    fn decode_preview(path: &std::path::Path) -> Option<(Vec<Vec<f32>>, u32)> {
        crate::preview::decode_wav(path)
    }
    /// Slots in `Shared::scope` for data the editor draws (a spectrum, a
    /// gain curve). The plugin decides what they mean.
    fn scope_len() -> usize {
        0
    }
    /// Draw display `id` of the editor (`Widget::Display`). Runs on the
    /// editor thread; `c` is clipped to `rect`.
    fn draw_display(
        _id: u32,
        _c: &mut crate::gui::canvas::Canvas,
        _rect: crate::gui::canvas::R,
        _shared: &Shared,
        _pal: &crate::gui::theme::Palette,
    ) {
    }
    /// The parts of display `id` that never move (screen, grid, labels).
    /// Drawn once into the faceplate when the theme or size changes;
    /// `draw_display` then draws only what moves, on top of it.
    fn draw_display_background(
        _id: u32,
        _c: &mut crate::gui::canvas::Canvas,
        _rect: crate::gui::canvas::R,
        _pal: &crate::gui::theme::Palette,
    ) {
    }
    /// A value that changes whenever display `id` must be drawn again.
    fn display_look(_id: u32, _shared: &Shared) -> u64 {
        0
    }
    /// A display's overlay (a playhead) drawn over its cached content:
    /// when only `display_overlay_look` changes (and it is not 0), the
    /// kit restores the rectangles the overlay returned last time and
    /// calls this again, so a moving playhead costs two thin strips.
    /// Returns the rectangles it drew in.
    fn draw_display_overlay(
        _id: u32,
        _c: &mut crate::gui::canvas::Canvas,
        _rect: crate::gui::canvas::R,
        _shared: &Shared,
        _pal: &crate::gui::theme::Palette,
    ) -> Vec<crate::gui::canvas::R> {
        Vec::new()
    }
    /// The overlay's look (0: the display has no overlay).
    fn display_overlay_look(_id: u32, _shared: &Shared) -> u64 {
        0
    }
    /// Frames a second the editor wants right now (0: the kit's own pace,
    /// about 30 while something moves). A smooth playhead asks for the
    /// display's refresh rate while it plays.
    fn frame_rate(_shared: &Shared) -> u32 {
        0
    }
    /// Whether the plugin sends notes (a MIDI generator, since 0.27): it
    /// gets a note input and a note output (a CLAP note port, a VST3 event
    /// bus) and hands its notes over in `take_notes`. Its audio still
    /// passes through `process`. The kit keeps track of the notes it sent
    /// and ends every one still sounding when the host resets, stops or
    /// deactivates the plugin, so a generator never leaves a note hanging.
    fn note_output() -> bool {
        false
    }
    /// The notes the last `process` call made, in time order, with
    /// offsets into that call's slice. Called right after every `process`
    /// (plugins with `note_output` only). Never allocate here.
    fn take_notes(&mut self, _out: &mut dyn FnMut(Note)) {}
    /// The eight hardware knobs (`crate::hw`, since 0.30): the plugin's
    /// most important controls, K1 to K8, moved by CC 70 to 77 on any
    /// channel with soft takeover. Empty: the plugin leaves those
    /// controllers alone. An effect that names knobs gets a note input
    /// (CLAP and VST3) to receive them.
    fn hw_knobs() -> &'static [crate::hw::HwKnob] {
        &[]
    }
    /// Whether the plugin's own MIDI learn owns controller `cc` right now
    /// (it learned it, or it is waiting to learn one): the kit then passes
    /// the controller on in `Context::notes` instead of moving the
    /// standard's knob. Audio thread: lock-free, no allocation.
    fn hw_knob_taken(_shared: &Shared, _cc: u8) -> bool {
        false
    }
    /// An effect played live with a MIDI controller (NIRURIG and a foot
    /// controller): a host that plays a track's input live passes that
    /// track's live MIDI to it (NIRUDAW: on an armed or monitored audio
    /// track). Plugin hosts pass MIDI to every plugin with a note input.
    fn live_midi() -> bool {
        false
    }
    /// Whether this plugin is also built as LV2 (plugins that load files
    /// are CLAP and VST3 only: LV2 keeps the editor and the sound apart).
    fn lv2() -> bool {
        // Instruments, note generators and plugins with extra outputs are
        // CLAP and VST3.
        Self::kind() == PluginKind::Effect
            && Self::hw_knobs().is_empty()
            && Self::aux_outputs().is_empty()
            && !Self::sidechain()
            && !Self::note_output()
    }
    /// How long the plugin sounds after its input stops, in samples
    /// (u32::MAX: forever, e.g. a frozen reverb).
    fn tail_samples(&self) -> u32 {
        0
    }
    /// Whether the plugin makes sound from silence (noise, tails), which
    /// keeps the host from putting it to sleep.
    fn self_noise(_values: &[f32]) -> bool {
        false
    }
    /// Whether the instance makes sound on its own right now (a preview
    /// playing, a recording armed): the host is not told it may sleep.
    fn busy(&self) -> bool {
        false
    }
    /// Gain reduction to show (dB, positive), read after `process`.
    fn reduction_db(&self) -> f32 {
        0.0
    }
    /// Reported latency in samples.
    fn latency(&self) -> u32 {
        0
    }
    /// True when the current values need another latency than the
    /// running one: the host is asked to restart the plugin, which then
    /// reports the new latency (e.g. a "low latency" switch).
    fn needs_restart(&self, _values: &[f32]) -> bool {
        false
    }
}

/// Whether `P` takes notes (and controllers): instruments, note generators
/// and effects with hardware knobs.
pub fn note_input<P: Plugin>() -> bool {
    P::kind() == PluginKind::Instrument || P::note_output() || !P::hw_knobs().is_empty()
}

/// The editor layout of `P` with its display callbacks filled in.
pub fn editor_spec<P: Plugin>() -> crate::gui::EditorSpec {
    let mut spec = P::editor();
    spec.draw = Some(P::draw_display);
    spec.look = Some(P::display_look);
    spec.draw_background = Some(P::draw_display_background);
    spec.mouse = Some(P::display_mouse);
    spec.key = Some(P::display_key);
    spec.overlay = Some(P::draw_display_overlay);
    spec.overlay_look = Some(P::display_overlay_look);
    spec.frame_rate = Some(P::frame_rate);
    spec.help = Some(P::display_help);
    spec.presets_keep_data = !P::presets_load_data();
    spec.preset_strings = P::preset_strings()
        .iter()
        .filter_map(|&i| P::strings().get(i).map(|k| (i, *k)))
        .collect();
    spec.note = Some(P::lcd_note);
    spec.hw_knobs = P::hw_knobs();
    spec
}

/// Audio input ports of `P`: effects have the main input (and the
/// sidechain), instruments none unless `Plugin::instrument_input`.
pub fn audio_inputs<P: Plugin>() -> u32 {
    if P::kind() == PluginKind::Instrument {
        P::instrument_input() as u32
    } else {
        1 + P::sidechain() as u32
    }
}

/// The shared state for a new instance of `P`.
pub fn new_shared<P: Plugin>() -> Arc<Shared> {
    let mut s = Shared::with_extras(P::params(), P::strings().len(), P::scope_len());
    s.init_data(P::data_len());
    s.preview.set_decoder(P::decode_preview);
    Arc::new(s)
}

/// The format-independent half of a plugin instance, owned by a wrapper.
pub struct Instance<P: Plugin> {
    pub shared: Arc<Shared>,
    pub plugin: Option<P>,
    pub values: Vec<f32>,
    pub sample_rate: f32,
    pub max_block: usize,
    scratch: [Vec<f32>; 2],
    /// Extra outputs, two buffers per bus.
    aux: Vec<Vec<f32>>,
    /// The sidechain slice.
    sc: [Vec<f32>; 2],
    /// Notes of the current slice, offsets moved into it.
    slice_notes: Vec<Note>,
    /// Samples of silence seen in a row (input and output).
    silent_for: usize,
    vu: [[f32; 2]; 2],
    /// The preview that plays and where (`crate::preview`).
    pv: Option<Box<crate::preview::Clip>>,
    pv_pos: usize,
    pv_quit: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// The notes of the last `process_full` (`Plugin::note_output`), with
    /// offsets into the host's block, for the wrapper to send.
    pub out_notes: Vec<Note>,
    /// Keys sent on and not yet off, one bit per key and channel.
    sounding: [u128; 16],
    /// End every sounding note at the start of the next block (the host
    /// reset, stopped or deactivated the plugin).
    flush: bool,
    /// The hardware knobs (`crate::hw`): soft takeover per knob, samples
    /// left before a knob's state shows idle again, this block's knob
    /// moves (offset, knob, position) and its notes without them.
    hw_pick: [crate::hw::Pickup; crate::hw::KNOBS],
    hw_hold: [u32; crate::hw::KNOBS],
    hw_moves: Vec<(usize, u8, f32)>,
    hw_notes: Vec<Note>,
}

/// The capacity of `Instance::out_notes`: more notes in one block are
/// dropped (never note-offs for sounding keys: see `push_out`).
pub const OUT_NOTES_MAX: usize = 4096;

/// Add a note to the outgoing list, keeping `sounding` right: a key that
/// sounds is ended before it starts again, an off for a key that does not
/// sound is dropped, all notes off ends each sounding key of its channel
/// first. Allocation-free (the list keeps its capacity).
fn push_out(out: &mut Vec<Note>, sounding: &mut [u128; 16], n: Note) {
    let ch = (n.channel & 15) as usize;
    let room = |out: &Vec<Note>| out.len() < out.capacity();
    match n.kind {
        NoteKind::On { key, .. } => {
            let bit = 1u128 << (key & 127);
            if sounding[ch] & bit != 0 {
                if !room(out) {
                    return;
                }
                out.push(Note {
                    offset: n.offset,
                    kind: NoteKind::Off { key, velocity: 0.0 },
                    channel: n.channel,
                });
                sounding[ch] &= !bit;
            }
            // Keep room for this note's off.
            if out.len() + 2 <= out.capacity() {
                out.push(n);
                sounding[ch] |= bit;
            }
        }
        NoteKind::Off { key, .. } | NoteKind::Choke { key } => {
            let bit = 1u128 << (key & 127);
            if sounding[ch] & bit != 0 && room(out) {
                out.push(n);
                sounding[ch] &= !bit;
            }
        }
        NoteKind::AllOff { .. } => {
            end_channel(out, sounding, ch, n.offset);
            if room(out) {
                out.push(n);
            }
        }
        _ => {
            if room(out) {
                out.push(n);
            }
        }
    }
}

/// Note-offs for every key of channel `ch` that sounds.
fn end_channel(out: &mut Vec<Note>, sounding: &mut [u128; 16], ch: usize, offset: u32) {
    let mut bits = sounding[ch];
    while bits != 0 {
        let key = bits.trailing_zeros() as u8;
        bits &= bits - 1;
        if out.len() >= out.capacity() {
            // Keep the rest marked: they end in the next block.
            sounding[ch] = bits | (1u128 << key);
            return;
        }
        out.push(Note {
            offset,
            kind: NoteKind::Off { key, velocity: 0.0 },
            channel: ch as u8,
        });
    }
    sounding[ch] = 0;
}

impl<P: Plugin> Drop for Instance<P> {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

/// The result of a block, for formats that let the plugin sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Sound,
    /// Input and output silent long enough: the host may stop calling.
    Silent,
}

impl<P: Plugin> Instance<P> {
    pub fn new(shared: Arc<Shared>) -> Self {
        let values = shared.snapshot();
        Instance {
            shared,
            plugin: None,
            values,
            sample_rate: 48000.0,
            max_block: 4096,
            scratch: [Vec::new(), Vec::new()],
            aux: Vec::new(),
            sc: [Vec::new(), Vec::new()],
            slice_notes: Vec::with_capacity(1024),
            silent_for: 0,
            vu: [[0.0; 2]; 2],
            pv: None,
            pv_pos: 0,
            pv_quit: None,
            out_notes: Vec::with_capacity(if P::note_output() { OUT_NOTES_MAX } else { 0 }),
            sounding: [0; 16],
            flush: false,
            hw_pick: [crate::hw::Pickup::default(); crate::hw::KNOBS],
            hw_hold: [0; crate::hw::KNOBS],
            hw_moves: Vec::with_capacity(if P::hw_knobs().is_empty() { 0 } else { 256 }),
            hw_notes: Vec::with_capacity(if P::hw_knobs().is_empty() { 0 } else { 1024 }),
        }
    }

    /// Whether notes sent by the plugin still sound.
    pub fn notes_sounding(&self) -> bool {
        self.sounding.iter().any(|b| *b != 0)
    }

    /// The host stopped processing (CLAP `stop_processing`, VST3
    /// `setProcessing(false)`): sounding notes end in the next block.
    pub fn stop_processing(&mut self) {
        if self.notes_sounding() {
            self.flush = true;
        }
    }

    fn stop_worker(&mut self) {
        if let Some(q) = self.pv_quit.take() {
            q.store(true, Ordering::Release);
        }
    }

    pub fn activate(&mut self, sample_rate: f32, max_block: usize) {
        self.sample_rate = sample_rate;
        self.max_block = max_block.max(1);
        self.shared.sample_rate.set(sample_rate);
        self.plugin = Some(P::new(sample_rate, self.max_block, self.shared.clone()));
        self.scratch = [vec![0.0; self.max_block], vec![0.0; self.max_block]];
        self.aux = (0..P::aux_outputs().len() * 2)
            .map(|_| vec![0.0; self.max_block])
            .collect();
        if P::sidechain() {
            self.sc = [vec![0.0; self.max_block], vec![0.0; self.max_block]];
        }
        self.silent_for = 0;
        if P::preview() && self.pv_quit.is_none() {
            let q = Arc::new(std::sync::atomic::AtomicBool::new(false));
            crate::preview::spawn(&self.shared, q.clone());
            self.pv_quit = Some(q);
        }
    }

    pub fn deactivate(&mut self) {
        self.plugin = None;
        self.stop_worker();
        self.stop_processing();
    }

    pub fn reset(&mut self) {
        if let Some(p) = self.plugin.as_mut() {
            p.reset();
        }
        self.silent_for = 0;
        self.stop_processing();
    }

    /// Process `n` samples from `inputs` to `outputs` (1 or 2 channels each;
    /// they may alias). `events` yields (sample offset, parameter, plain
    /// value) sorted by offset; the block is split at each change.
    ///
    /// # Safety
    /// The pointers must be valid for `n` samples.
    pub unsafe fn process(
        &mut self,
        inputs: &[*const f32],
        outputs: &[*mut f32],
        n: usize,
        transport: Transport,
        events: &mut dyn Iterator<Item = (usize, usize, f32)>,
    ) -> Status {
        self.process_full(inputs, outputs, &[], &[], &[], n, transport, events)
    }

    /// `process` with notes (sorted by offset) and extra outputs (pairs of
    /// channel pointers; null when the host did not connect a bus).
    ///
    /// # Safety
    /// The pointers must be valid for `n` samples.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn process_full(
        &mut self,
        inputs: &[*const f32],
        outputs: &[*mut f32],
        notes: &[Note],
        aux_out: &[[*mut f32; 2]],
        sidechain: &[*const f32],
        n: usize,
        transport: Transport,
        events: &mut dyn Iterator<Item = (usize, usize, f32)>,
    ) -> Status {
        let _guard = crate::dsp::DenormalGuard::new();
        let shared = self.shared.clone();
        shared.offline.store(transport.offline, Ordering::Relaxed);
        // Current values (editor changes land in the atomics).
        for (i, v) in self.values.iter_mut().enumerate() {
            *v = shared.get(i);
        }
        self.out_notes.clear();
        if self.flush {
            self.flush = false;
            for ch in 0..16 {
                end_channel(&mut self.out_notes, &mut self.sounding, ch, 0);
            }
        }
        let Some(plugin) = self.plugin.as_mut() else {
            for o in outputs {
                std::ptr::write_bytes(*o, 0, n);
            }
            return Status::Silent;
        };
        if outputs.is_empty() {
            return Status::Silent;
        }
        // Hardware knobs: CC 70 to 77 become parameter moves (`crate::hw`)
        // unless the plugin's own learn owns the controller.
        let knobs = P::hw_knobs();
        let mut hw_moves = std::mem::take(&mut self.hw_moves);
        let mut hw_notes = std::mem::take(&mut self.hw_notes);
        hw_moves.clear();
        hw_notes.clear();
        let is_knob = |nt: &Note| match nt.kind {
            NoteKind::Cc(c, _) => crate::hw::knob_of_cc(c).is_some_and(|k| k < knobs.len()),
            _ => false,
        };
        let notes: &[Note] = if !knobs.is_empty() && notes.iter().any(is_knob) {
            for nt in notes {
                if let NoteKind::Cc(c, v) = nt.kind {
                    if is_knob(nt) && !P::hw_knob_taken(&shared, c) {
                        if hw_moves.len() < hw_moves.capacity() {
                            let at = (nt.offset as usize).min(n.saturating_sub(1));
                            hw_moves.push((at, c - crate::hw::KNOB_CC, v));
                        }
                        continue;
                    }
                }
                if hw_notes.len() < hw_notes.capacity() {
                    hw_notes.push(*nt);
                }
            }
            &hw_notes
        } else {
            notes
        };
        let mut hi = 0;
        let mut pending = events.peekable();
        let mut start = 0;
        let mut in_peak = [0.0f32; 2];
        let mut out_peak = [0.0f32; 2];
        // The loudest extra output (multi-out plugins).
        let mut aux_peak = 0.0f32;
        let mut in_sq = [0.0f32; 2];
        let mut out_sq = [0.0f32; 2];
        while start < n {
            while let Some(&(at, idx, v)) = pending.peek() {
                if at > start && (at >= start + MIN_SLICE || at >= n) {
                    break;
                }
                if idx & MOD_EVENT != 0 {
                    let i = idx & !MOD_EVENT;
                    if let Some(p) = P::params().get(i).filter(|_| i < self.values.len()) {
                        let n = (p.to_normalized(shared.get(i)) + v).clamp(0.0, 1.0);
                        self.values[i] = p.sanitize(p.from_normalized(n));
                    }
                } else if idx < self.values.len() {
                    shared.set(idx, v);
                    self.values[idx] = shared.get(idx);
                }
                pending.next();
            }
            while let Some(&(at, k, pos)) = hw_moves.get(hi) {
                if at > start && (at >= start + MIN_SLICE || at >= n) {
                    break;
                }
                let k = k as usize;
                crate::hw::move_param(
                    &knobs[k],
                    k,
                    pos,
                    &mut self.hw_pick[k],
                    &shared,
                    &mut self.values,
                );
                self.hw_hold[k] = (crate::hw::STATE_HOLD_S * self.sample_rate) as u32;
                hi += 1;
            }
            let mut end = pending.peek().map(|e| e.0.min(n)).unwrap_or(n);
            if let Some(&(at, _, _)) = hw_moves.get(hi) {
                end = end.min(at);
            }
            end = end.min(start + self.max_block);
            if end <= start {
                end = (start + 1).min(n);
            }
            let len = end - start;
            self.slice_notes.clear();
            for nt in notes {
                let at = (nt.offset as usize).min(n - 1);
                if at >= start && at < end && self.slice_notes.len() < self.slice_notes.capacity() {
                    let mut c = *nt;
                    c.offset = (at - start) as u32;
                    self.slice_notes.push(c);
                }
            }
            for b in self.aux.iter_mut() {
                b[..len].fill(0.0);
            }
            let [sl, sr] = &mut self.scratch;
            let (l, r) = (&mut sl[..len], &mut sr[..len]);
            let in_l = inputs.first().copied().filter(|p| !p.is_null());
            let in_r = inputs.get(1).copied().filter(|p| !p.is_null()).or(in_l);
            match in_l {
                Some(p) => l.copy_from_slice(std::slice::from_raw_parts(p.add(start), len)),
                None => l.fill(0.0),
            }
            match in_r {
                Some(p) => r.copy_from_slice(std::slice::from_raw_parts(p.add(start), len)),
                None => r.fill(0.0),
            }
            for (c, buf) in [&*l, &*r].into_iter().enumerate() {
                for &s in buf.iter() {
                    in_peak[c] = in_peak[c].max(s.abs());
                    in_sq[c] += s * s;
                }
            }
            if P::kind() == PluginKind::Instrument && !P::instrument_input() {
                l.fill(0.0);
                r.fill(0.0);
            }
            let sc_l = sidechain.first().copied().filter(|p| !p.is_null());
            let sc_r = sidechain.get(1).copied().filter(|p| !p.is_null()).or(sc_l);
            let has_sc = sc_l.is_some() && !self.sc[0].is_empty();
            if let (true, Some(pl), Some(pr)) = (has_sc, sc_l, sc_r) {
                let [a, b] = &mut self.sc;
                a[..len].copy_from_slice(std::slice::from_raw_parts(pl.add(start), len));
                b[..len].copy_from_slice(std::slice::from_raw_parts(pr.add(start), len));
            }
            let ctx = Context {
                transport,
                shared: &shared,
                sample_rate: self.sample_rate,
                notes: &self.slice_notes,
                block_offset: start,
                sidechain: if has_sc {
                    Some((&self.sc[0][..len], &self.sc[1][..len]))
                } else {
                    None
                },
            };
            if self.aux.is_empty() {
                plugin.process(&self.values, &ctx, l, r);
                if P::note_output() {
                    let (out, sounding) = (&mut self.out_notes, &mut self.sounding);
                    plugin.take_notes(&mut |mut nt: Note| {
                        nt.offset = (nt.offset as usize).min(len - 1) as u32 + start as u32;
                        push_out(out, sounding, nt);
                    });
                }
            } else {
                // A fixed array: no allocation on the audio thread.
                let count = (self.aux.len() / 2).min(MAX_AUX);
                let mut buses: [AuxBus; MAX_AUX] =
                    std::array::from_fn(|_| (&mut [][..], &mut [][..]));
                let mut it = self.aux.iter_mut();
                for bus in buses.iter_mut().take(count) {
                    if let (Some(a), Some(b)) = (it.next(), it.next()) {
                        *bus = (&mut a[..len], &mut b[..len]);
                    }
                }
                plugin.process_aux(&self.values, &ctx, l, r, &mut buses[..count]);
                // A multi-out plugin may sound only on its extra outputs
                // (stems with the main mix off): that is sound too.
                for b in buses[..count].iter() {
                    for x in b.0.iter().chain(b.1.iter()) {
                        aux_peak = aux_peak.max(x.abs());
                    }
                }
                for (k, ptrs) in aux_out.iter().enumerate().take(count) {
                    for (c, p) in ptrs.iter().enumerate() {
                        if !p.is_null() {
                            std::slice::from_raw_parts_mut(p.add(start), len)
                                .copy_from_slice(&self.aux[k * 2 + c][..len]);
                        }
                    }
                }
            }
            // A file preview, mixed into the main output.
            if shared.preview.take(&mut self.pv) {
                self.pv_pos = 0;
            }
            if let Some(c) = self.pv.as_ref() {
                let left = c.l.len().saturating_sub(self.pv_pos).min(len);
                for k in 0..left {
                    l[k] += c.l[self.pv_pos + k];
                    r[k] += c.r[self.pv_pos + k];
                }
                self.pv_pos += left;
                if left < len && self.pv_pos >= c.l.len() {
                    shared.preview.playing.store(false, Ordering::Release);
                }
            }
            // A plugin that produced NaN or infinity (a filter blown up by
            // extreme settings or bad input) is reset and this slice muted:
            // never pass it to the host, where it would poison the mix bus.
            let mut bad = false;
            for (c, buf) in [&*l, &*r].into_iter().enumerate() {
                for &s in buf.iter() {
                    bad |= !s.is_finite();
                    out_peak[c] = out_peak[c].max(s.abs());
                    out_sq[c] += s * s;
                }
            }
            for b in self.aux.iter() {
                bad |= b[..len].iter().any(|s| !s.is_finite());
            }
            if bad {
                l.fill(0.0);
                r.fill(0.0);
                for b in self.aux.iter_mut() {
                    b[..len].fill(0.0);
                }
                if !aux_out.is_empty() {
                    for ptrs in aux_out.iter() {
                        for p in ptrs.iter().filter(|p| !p.is_null()) {
                            std::ptr::write_bytes(p.add(start), 0, len);
                        }
                    }
                }
                out_peak = [0.0; 2];
                out_sq = [0.0; 2];
                plugin.reset();
                shared.meters.activity.fetch_add(1, Ordering::Relaxed);
            }
            if outputs.len() == 1 {
                let o = std::slice::from_raw_parts_mut(outputs[0].add(start), len);
                for k in 0..len {
                    o[k] = 0.5 * (l[k] + r[k]);
                }
            } else {
                std::slice::from_raw_parts_mut(outputs[0].add(start), len).copy_from_slice(l);
                std::slice::from_raw_parts_mut(outputs[1].add(start), len).copy_from_slice(r);
                for o in &outputs[2..] {
                    std::ptr::write_bytes(o.add(start), 0, len);
                }
            }
            start = end;
        }
        for (_, idx, v) in pending {
            if idx < self.values.len() {
                shared.set(idx, v);
            }
        }
        // A knob's state (moving, or which way to turn) shows a moment
        // after its last move.
        for (k, h) in self.hw_hold.iter_mut().enumerate() {
            if *h > 0 {
                *h = h.saturating_sub(n as u32);
                if *h == 0 {
                    shared.hw.set(k, crate::hw::STATE_IDLE);
                }
            }
        }
        // Meters: peaks are held until the editor reads them, the VU level
        // is a 300 ms average like a real needle.
        let m: &Meters = &shared.meters;
        let k = 1.0 - (-(n as f32) / (0.3 * self.sample_rate)).exp();
        for c in 0..2 {
            Meters::raise_peak(&m.in_peak[c], in_peak[c]);
            Meters::raise_peak(&m.out_peak[c], out_peak[c]);
            let ims = in_sq[c] / n.max(1) as f32;
            let oms = out_sq[c] / n.max(1) as f32;
            self.vu[0][c] += k * (ims - self.vu[0][c]);
            self.vu[1][c] += k * (oms - self.vu[1][c]);
            m.in_rms[c].set(self.vu[0][c].sqrt());
            m.out_rms[c].set(self.vu[1][c].sqrt());
        }
        m.reduction.set(plugin.reduction_db());
        if plugin.needs_restart(&self.values) {
            shared.restart.store(true, Ordering::Release);
        }
        let loud = in_peak[0]
            .max(in_peak[1])
            .max(out_peak[0])
            .max(out_peak[1])
            .max(if aux_peak.is_finite() { aux_peak } else { 1.0 });
        if loud > 1e-6 || !notes.is_empty() || !self.out_notes.is_empty() {
            m.activity.fetch_add(1, Ordering::Relaxed);
            self.silent_for = 0;
        } else {
            self.silent_for += n;
        }
        // Silent for two seconds and nothing of its own: sleep.
        let status = if self.silent_for > (self.sample_rate * 2.0) as usize
            && !P::self_noise(&self.values)
            && !plugin.busy()
            && !self.sounding.iter().any(|b| *b != 0)
            && !shared.preview.playing.load(Ordering::Acquire)
        {
            Status::Silent
        } else {
            Status::Sound
        };
        self.hw_moves = hw_moves;
        self.hw_notes = hw_notes;
        status
    }
}

/// Saved state: every value by key plus the preset name.
pub fn save_state<P: Plugin>(shared: &Shared) -> String {
    let name = shared.preset_name();
    let modified = if shared.modified() { "1" } else { "0" };
    let strings = shared.strings();
    let mut header: Vec<(String, String)> = vec![
        ("format".into(), "nirux-audio-state 1".into()),
        ("plugin".into(), P::info().clap_id.into()),
        ("version".into(), P::info().version.into()),
        ("preset".into(), name),
        ("modified".into(), modified.into()),
    ];
    for (k, v) in P::strings().iter().zip(strings.iter()) {
        header.push((format!("string.{k}"), v.clone()));
    }
    if P::data_len() > 0 {
        header.push(("data".into(), shared.data_hex()));
    }
    let refs: Vec<(&str, &str)> = header
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    crate::preset::write(P::params(), &refs, &shared.snapshot())
}

/// Load saved state; returns false when the text is not ours.
pub fn load_state<P: Plugin>(shared: &Shared, text: &str) -> bool {
    load_state_with::<P>(shared, text, true)
}

/// Load a standalone app's last session: like `load_state`, but
/// parameters newer than the session get their new defaults (an app is
/// not a project that must replay as it was).
pub fn load_session<P: Plugin>(shared: &Shared, text: &str) -> bool {
    load_state_with::<P>(shared, text, false)
}

fn load_state_with<P: Plugin>(shared: &Shared, text: &str, legacy: bool) -> bool {
    let (h, mut values) = crate::preset::parse(P::params(), text);
    if h.get("plugin") != Some(P::info().clap_id) {
        return false;
    }
    // Parameters newer than the project: their legacy value, so the
    // project keeps behaving as it did (`ParamInfo::legacy`).
    if legacy && P::params().iter().any(|p| p.legacy.is_some()) {
        let present = crate::preset::param_keys(text);
        for (i, p) in P::params().iter().enumerate() {
            if let Some(v) = p.legacy {
                if !present.iter().any(|k| k == p.key) {
                    values[i] = p.sanitize(v);
                }
            }
        }
    }
    let name = h.get("preset").unwrap_or("Init").to_string();
    shared.apply(&values, &name, false);
    for (i, k) in P::strings().iter().enumerate() {
        shared.set_string(i, h.get(&format!("string.{k}")).unwrap_or(""));
    }
    if let Some(d) = h.get("data") {
        shared.set_data_hex(d);
    }
    if h.get("modified") == Some("1") {
        // Keep "modified" visible: the preset's own values are unknown here,
        // so look them up among the factory presets.
        if let Some(p) = P::factory_presets()
            .iter()
            .map(|t| crate::preset::parse_preset(P::params(), t, true))
            .find(|p| p.name == name)
        {
            shared
                .preset
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values = p.values;
        }
    }
    true
}

#[cfg(test)]
mod note_tests {
    use super::*;

    #[test]
    fn all_sound_off_and_all_notes_off_differ() {
        let k = |d: [u8; 3]| Note::from_midi(0, d).map(|n| (n.kind, n.channel));
        assert_eq!(
            k([0xb3, 120, 0]),
            Some((NoteKind::AllOff { sound: true }, 3))
        );
        assert_eq!(
            k([0xb0, 123, 0]),
            Some((NoteKind::AllOff { sound: false }, 0))
        );
        assert_eq!(k([0xb0, 121, 0]), Some((NoteKind::Cc(121, 0.0), 0)));
    }
}
