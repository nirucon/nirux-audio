//! VST3: one class that is both the processor and the edit controller (a
//! "single component" effect, which REAPER and other hosts support), an
//! X11 view, and a host run-loop timer that hands editor changes to the
//! host on its UI thread.
use crate::gui::window::{preferred_size, EditorWindow};
use crate::param::Kind;
use crate::plugin::{
    load_state, save_state, Instance, Note, NoteKind, Plugin, PluginKind, Status, Transport,
};
use crate::shared::{Edit, Shared};
use std::cell::{Cell, UnsafeCell};
use std::ffi::{c_char, c_void, CStr};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use vst3::Steinberg::Linux::*;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper};

fn copy_cstring(src: &str, dst: &mut [c_char]) {
    let n = src.len().min(dst.len().saturating_sub(1));
    for (d, b) in dst.iter_mut().zip(&src.as_bytes()[..n]) {
        *d = *b as c_char;
    }
    if !dst.is_empty() {
        dst[n] = 0;
    }
}

fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut n = 0;
    for (d, u) in dst.iter_mut().zip(src.encode_utf16()) {
        *d = u as TChar;
        n += 1;
    }
    let n = n.min(dst.len().saturating_sub(1));
    if !dst.is_empty() {
        dst[n] = 0;
    }
}

unsafe fn read_wstring(p: *const TChar) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0;
    while *p.add(len) != 0 && len < 1024 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}

fn cid<P: Plugin>() -> TUID {
    P::info().vst3_cid.map(|b| b as c_char)
}

/// A COM pointer kept across threads (the host owns its threading rules).
struct Shareable<T>(T);
unsafe impl<T> Send for Shareable<T> {}
unsafe impl<T> Sync for Shareable<T> {}

// ------------------------------------------------------------------ factory

struct Factory<P: Plugin>(PhantomData<P>);

impl<P: Plugin> Class for Factory<P> {
    type Interfaces = (IPluginFactory2,);
}

impl<P: Plugin> IPluginFactoryTrait for Factory<P> {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let i = &mut *info;
        copy_cstring(P::info().vendor, &mut i.vendor);
        copy_cstring(P::info().url, &mut i.url);
        copy_cstring("", &mut i.email);
        i.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> int32 {
        1
    }

    unsafe fn getClassInfo(&self, index: int32, info: *mut PClassInfo) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        let i = &mut *info;
        i.cid = cid::<P>();
        i.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring("Audio Module Class", &mut i.category);
        copy_cstring(P::info().name, &mut i.name);
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        cid_: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        *obj = std::ptr::null_mut();
        if *(cid_ as *const TUID) != cid::<P>() {
            return kInvalidArgument;
        }
        let plugin = ComWrapper::new(Vst3Plugin::<P>::new());
        let Some(unknown) = plugin.to_com_ptr::<FUnknown>() else {
            return kNoInterface;
        };
        let ptr = unknown.as_ptr();
        ((*(*ptr).vtbl).queryInterface)(ptr, iid as *mut TUID, obj)
    }
}

impl<P: Plugin> IPluginFactory2Trait for Factory<P> {
    unsafe fn getClassInfo2(&self, index: int32, info: *mut PClassInfo2) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        let i = &mut *info;
        i.cid = cid::<P>();
        i.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring("Audio Module Class", &mut i.category);
        copy_cstring(P::info().name, &mut i.name);
        i.classFlags = 0;
        copy_cstring(P::info().vst3_category, &mut i.subCategories);
        copy_cstring(P::info().vendor, &mut i.vendor);
        copy_cstring(P::info().version, &mut i.version);
        copy_cstring("VST 3.7.9", &mut i.sdkVersion);
        kResultOk
    }
}

pub fn factory<P: Plugin>() -> *mut c_void {
    ComWrapper::new(Factory::<P>(PhantomData))
        .to_com_ptr::<IPluginFactory>()
        .map(|p| p.into_raw() as *mut c_void)
        .unwrap_or(std::ptr::null_mut())
}

// --------------------------------------------------------- MIDI controllers

// VST3 has no MIDI controller events: a host turns controllers into
// parameters it asks for through IMidiMapping. Instruments list one hidden
// parameter per controller after their own (ids from MIDI_BASE, so a
// plugin's own ids never move), and `process` turns changes of those back
// into the notes CLAP delivers directly: NoteKind::Cc for CC 0 to 127
// (AllOff for 120, sound off, and 123, notes off) and NoteKind::Bend for pitch bend. Note
// effects (`Plugin::note_output`) list them too; other effects list none.

/// The id of the first hidden controller parameter.
const MIDI_BASE: ParamID = 0x0010_0000;
/// CC 0..127, then channel aftertouch (128), pitch bend (129) and program
/// change (130), as VST3's ControllerNumbers number them.
const MIDI_SLOTS: usize = 131;
const MIDI_AFTERTOUCH: usize = 128;
const MIDI_BEND: usize = 129;
const MIDI_PROGRAM: usize = 130;

fn midi_slots<P: Plugin>() -> usize {
    if P::kind() == PluginKind::Instrument || P::note_output() {
        MIDI_SLOTS
    } else {
        0
    }
}

/// The controller a hidden parameter stands for.
fn midi_slot<P: Plugin>(id: ParamID) -> Option<usize> {
    let i = id.checked_sub(MIDI_BASE)? as usize;
    (i < midi_slots::<P>()).then_some(i)
}

/// A controller parameter's value as a note event.
fn midi_note(slot: usize, value: f64, offset: u32) -> Option<Note> {
    let v = value.clamp(0.0, 1.0) as f32;
    let kind = match slot {
        120 | 123 if v > 0.0 => NoteKind::AllOff { sound: slot == 120 },
        120 | 123 => return None,
        0..=127 => NoteKind::Cc(slot as u8, v),
        MIDI_BEND => NoteKind::Bend((2.0 * v - 1.0).clamp(-1.0, 1.0)),
        MIDI_AFTERTOUCH => NoteKind::Pressure(v),
        MIDI_PROGRAM => NoteKind::Program((v * 127.0).round() as u8),
        _ => return None,
    };
    Some(Note {
        offset,
        kind,
        channel: 0,
    })
}

/// An outgoing note as a VST3 event: note on and off, and controllers
/// (all notes off) as legacy MIDI CC output events.
fn note_event(n: &Note) -> Option<Event> {
    // SAFETY: Event is plain data; every field the host reads is set.
    let mut e: Event = unsafe { std::mem::zeroed() };
    e.busIndex = 0;
    e.sampleOffset = n.offset as int32;
    e.flags = 0;
    let ch = (n.channel & 15) as int16;
    let cc = |e: &mut Event, number: u8, value: u8| {
        e.r#type = Event_::EventTypes_::kLegacyMIDICCOutEvent as uint16;
        e.__field0.midiCCOut = LegacyMIDICCOutEvent {
            controlNumber: number & 127,
            channel: ch as i8,
            value: (value & 127) as i8,
            value2: 0,
        };
    };
    match n.kind {
        NoteKind::On { key, velocity } => {
            e.r#type = Event_::EventTypes_::kNoteOnEvent as uint16;
            e.__field0.noteOn = NoteOnEvent {
                channel: ch,
                pitch: (key & 127) as int16,
                tuning: 0.0,
                velocity: velocity.clamp(0.0, 1.0),
                length: 0,
                noteId: -1,
            };
        }
        NoteKind::Off { key, velocity } => {
            e.r#type = Event_::EventTypes_::kNoteOffEvent as uint16;
            e.__field0.noteOff = NoteOffEvent {
                channel: ch,
                pitch: (key & 127) as int16,
                velocity: velocity.clamp(0.0, 1.0),
                noteId: -1,
                tuning: 0.0,
            };
        }
        NoteKind::Choke { key } => {
            e.r#type = Event_::EventTypes_::kNoteOffEvent as uint16;
            e.__field0.noteOff = NoteOffEvent {
                channel: ch,
                pitch: (key & 127) as int16,
                velocity: 0.0,
                noteId: -1,
                tuning: 0.0,
            };
        }
        NoteKind::AllOff { sound } => cc(&mut e, if sound { 120 } else { 123 }, 0),
        NoteKind::Cc(number, v) => cc(&mut e, number, (v.clamp(0.0, 1.0) * 127.0).round() as u8),
        _ => return None,
    }
    Some(e)
}

fn midi_default(slot: usize) -> f64 {
    if slot == MIDI_BEND {
        0.5
    } else {
        0.0
    }
}

// ------------------------------------------------------------------- plugin

struct Audio<P: Plugin> {
    instance: Instance<P>,
    events: Vec<(usize, usize, f32)>,
    notes: Vec<Note>,
    /// Controller changes of this block (see MIDI_BASE).
    midi: Vec<Note>,
}

pub struct Vst3Plugin<P: Plugin> {
    shared: Arc<Shared>,
    audio: UnsafeCell<Audio<P>>,
    offline: AtomicBool,
    sample_rate: Cell<f32>,
    max_block: Cell<usize>,
    handler: Mutex<Option<Shareable<ComPtr<IComponentHandler>>>>,
    /// Mono buses the host asked for (bit per bus): inputs, outputs. The
    /// host must read back what it set (the VST3 validator checks this).
    mono: [Cell<u64>; 2],
}

unsafe impl<P: Plugin> Send for Vst3Plugin<P> {}
unsafe impl<P: Plugin> Sync for Vst3Plugin<P> {}

impl<P: Plugin> Class for Vst3Plugin<P> {
    type Interfaces = (
        IComponent,
        IAudioProcessor,
        IEditController,
        IProcessContextRequirements,
        ChannelContext::IInfoListener,
        IMidiMapping,
    );
}

impl<P: Plugin> Vst3Plugin<P> {
    fn new() -> Self {
        let shared = crate::plugin::new_shared::<P>();
        Vst3Plugin {
            audio: UnsafeCell::new(Audio {
                instance: Instance::new(shared.clone()),
                events: Vec::with_capacity(1024),
                notes: Vec::with_capacity(1024),
                midi: Vec::with_capacity(256),
            }),
            shared,
            offline: AtomicBool::new(false),
            sample_rate: Cell::new(48000.0),
            max_block: Cell::new(1024),
            handler: Mutex::new(None),
            mono: [Cell::new(0), Cell::new(0)],
        }
    }

    /// Give the host the editor's changes (UI thread).
    unsafe fn flush_edits(
        shared: &Shared,
        handler: &Mutex<Option<Shareable<ComPtr<IComponentHandler>>>>,
    ) {
        let mut edits = Vec::new();
        shared.take_edits(&mut edits, true);
        if edits.is_empty() {
            return;
        }
        let h = handler.lock().unwrap_or_else(|e| e.into_inner());
        let Some(h) = h.as_ref() else {
            return;
        };
        for e in edits {
            match e {
                Edit::Begin(id) => {
                    h.0.beginEdit(id);
                }
                Edit::Set(id, v) => {
                    let n = P::params()[id as usize].to_normalized(v) as f64;
                    h.0.performEdit(id, n);
                }
                Edit::End(id) => {
                    h.0.endEdit(id);
                }
            }
        }
    }
}

/// The editor changed data words (`Shared::mark_dirty`): tell the host
/// the project changed (IComponentHandler2::setDirty, UI thread).
unsafe fn flush_dirty(
    shared: &Shared,
    handler: &Mutex<Option<Shareable<ComPtr<IComponentHandler>>>>,
) {
    if !shared.take_dirty() {
        return;
    }
    let h = handler.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h2) = h.as_ref().and_then(|h| h.0.cast::<IComponentHandler2>()) {
        h2.setDirty(1);
    }
}

impl<P: Plugin> IPluginBaseTrait for Vst3Plugin<P> {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        self.handler
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        kResultOk
    }
}

unsafe fn read_stream(stream: *mut IBStream) -> Option<String> {
    let s = ComRef::from_raw(stream)?;
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut n: int32 = 0;
        let r = s.read(buf.as_mut_ptr() as *mut c_void, buf.len() as int32, &mut n);
        if r != kResultOk || n <= 0 {
            break;
        }
        data.extend_from_slice(&buf[..n as usize]);
        if data.len() > 1 << 20 {
            return None;
        }
    }
    Some(String::from_utf8_lossy(&data).into_owned())
}

impl<P: Plugin> IComponentTrait for Vst3Plugin<P> {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
        // A single component: the host uses this object as the controller.
        kNotImplemented
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }

    unsafe fn getBusCount(&self, media_type: MediaType, dir: BusDirection) -> int32 {
        let input = dir == BusDirections_::kInput as BusDirection;
        let instrument = P::kind() == PluginKind::Instrument;
        if media_type == MediaTypes_::kAudio as MediaType {
            if input {
                crate::plugin::audio_inputs::<P>() as int32
            } else {
                1 + P::aux_outputs().len() as int32
            }
        } else if media_type == MediaTypes_::kEvent as MediaType {
            // Notes in for instruments and note generators, notes out for
            // note generators (`Plugin::note_output`).
            if input {
                (instrument || P::note_output()) as int32
            } else {
                P::note_output() as int32
            }
        } else {
            0
        }
    }

    unsafe fn getBusInfo(
        &self,
        media_type: MediaType,
        dir: BusDirection,
        index: int32,
        bus: *mut BusInfo,
    ) -> tresult {
        if index < 0 || index >= self.getBusCount(media_type, dir) {
            return kInvalidArgument;
        }
        let b = &mut *bus;
        b.mediaType = media_type;
        b.direction = dir;
        if media_type == MediaTypes_::kEvent as MediaType {
            b.channelCount = 16;
            copy_wstring(
                if dir == BusDirections_::kInput as BusDirection {
                    "Notes"
                } else {
                    "Notes out"
                },
                &mut b.name,
            );
            b.busType = BusTypes_::kMain as BusType;
            b.flags = BusInfo_::BusFlags_::kDefaultActive as uint32;
            return kResultOk;
        }
        let d = if dir == BusDirections_::kInput as BusDirection {
            0
        } else {
            1
        };
        b.channelCount = if index < 64 && self.mono[d].get() & (1 << index) != 0 {
            1
        } else {
            2
        };
        if index == 0 {
            copy_wstring(
                if dir == BusDirections_::kInput as BusDirection {
                    "Input"
                } else {
                    "Output"
                },
                &mut b.name,
            );
            b.busType = BusTypes_::kMain as BusType;
            b.flags = BusInfo_::BusFlags_::kDefaultActive as uint32;
        } else if dir == BusDirections_::kInput as BusDirection {
            copy_wstring("Sidechain", &mut b.name);
            b.busType = BusTypes_::kAux as BusType;
            b.flags = 0;
        } else {
            copy_wstring(P::aux_outputs()[index as usize - 1], &mut b.name);
            b.busType = BusTypes_::kAux as BusType;
            b.flags = 0;
        }
        kResultOk
    }

    unsafe fn getRoutingInfo(&self, _i: *mut RoutingInfo, _o: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(&self, _t: MediaType, _d: BusDirection, _i: int32, _s: TBool) -> tresult {
        kResultOk
    }

    unsafe fn setActive(&self, state: TBool) -> tresult {
        let audio = &mut *self.audio.get();
        if state != 0 {
            audio
                .instance
                .activate(self.sample_rate.get(), self.max_block.get());
        } else {
            audio.instance.deactivate();
        }
        kResultOk
    }

    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        match read_stream(state) {
            Some(text) if load_state::<P>(&self.shared, &text) => kResultOk,
            _ => kResultFalse,
        }
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        let Some(s) = ComRef::from_raw(state) else {
            return kInvalidArgument;
        };
        let text = save_state::<P>(&self.shared);
        let mut buf = text.as_bytes();
        while !buf.is_empty() {
            let mut n: int32 = 0;
            if s.write(buf.as_ptr() as *mut c_void, buf.len() as int32, &mut n) != kResultOk
                || n <= 0
            {
                return kResultFalse;
            }
            buf = &buf[n as usize..];
        }
        kResultOk
    }
}

impl<P: Plugin> IAudioProcessorTrait for Vst3Plugin<P> {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        num_ins: int32,
        outputs: *mut SpeakerArrangement,
        num_outs: int32,
    ) -> tresult {
        let want_in = crate::plugin::audio_inputs::<P>() as int32;
        let want_out = 1 + P::aux_outputs().len() as int32;
        if num_ins != want_in || num_outs != want_out {
            return kResultFalse;
        }
        let ok = |a: SpeakerArrangement| a == SpeakerArr::kStereo || a == SpeakerArr::kMono;
        let ins = std::slice::from_raw_parts(inputs, num_ins.max(0) as usize);
        let outs = std::slice::from_raw_parts(outputs, num_outs.max(0) as usize);
        // Extra outputs are stereo; the main ones may be mono.
        if ins.iter().all(|a| ok(*a))
            && ok(outs[0])
            && outs[1..].iter().all(|a| *a == SpeakerArr::kStereo)
        {
            let bits = |v: &[SpeakerArrangement]| {
                v.iter()
                    .take(64)
                    .enumerate()
                    .filter(|(_, a)| **a == SpeakerArr::kMono)
                    .fold(0u64, |m, (i, _)| m | 1 << i)
            };
            self.mono[0].set(bits(ins));
            self.mono[1].set(bits(outs));
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn getBusArrangement(
        &self,
        dir: BusDirection,
        index: int32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        if index < 0 || index >= self.getBusCount(MediaTypes_::kAudio as MediaType, dir) {
            return kInvalidArgument;
        }
        let d = if dir == BusDirections_::kInput as BusDirection {
            0
        } else {
            1
        };
        let mono = index < 64 && self.mono[d].get() & (1 << index) != 0;
        *arr = if mono {
            SpeakerArr::kMono
        } else {
            SpeakerArr::kStereo
        };
        kResultOk
    }

    unsafe fn canProcessSampleSize(&self, size: int32) -> tresult {
        if size == SymbolicSampleSizes_::kSample32 as int32 {
            kResultOk
        } else {
            kResultFalse
        }
    }

    unsafe fn getLatencySamples(&self) -> uint32 {
        (*self.audio.get())
            .instance
            .plugin
            .as_ref()
            .map(|p| p.latency())
            .unwrap_or(0)
    }

    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        let s = &*setup;
        self.sample_rate.set(s.sampleRate as f32);
        self.max_block.set(s.maxSamplesPerBlock.max(1) as usize);
        self.offline.store(
            s.processMode == ProcessModes_::kOffline as int32,
            Ordering::Relaxed,
        );
        kResultOk
    }

    unsafe fn setProcessing(&self, state: TBool) -> tresult {
        if state == 0 {
            (*self.audio.get()).instance.stop_processing();
        }
        kResultOk
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let d = &*data;
        let audio = &mut *self.audio.get();
        audio.events.clear();
        audio.midi.clear();
        if let Some(changes) = ComRef::from_raw(d.inputParameterChanges) {
            for qi in 0..changes.getParameterCount() {
                let Some(q) = ComRef::from_raw(changes.getParameterData(qi)) else {
                    continue;
                };
                if let Some(slot) = midi_slot::<P>(q.getParameterId()) {
                    for pi in 0..q.getPointCount() {
                        let mut offset = 0;
                        let mut value = 0.0;
                        if q.getPoint(pi, &mut offset, &mut value) == kResultOk
                            && audio.midi.len() < audio.midi.capacity()
                        {
                            if let Some(n) = midi_note(slot, value, offset.max(0) as u32) {
                                audio.midi.push(n);
                            }
                        }
                    }
                    continue;
                }
                let id = q.getParameterId() as usize;
                let Some(p) = P::params().get(id) else {
                    continue;
                };
                for pi in 0..q.getPointCount() {
                    let mut offset = 0;
                    let mut value = 0.0;
                    if q.getPoint(pi, &mut offset, &mut value) == kResultOk
                        && audio.events.len() < audio.events.capacity()
                    {
                        audio.events.push((
                            offset.max(0) as usize,
                            id,
                            p.from_normalized(value as f32),
                        ));
                    }
                }
            }
            crate::plugin::sort_events(&mut audio.events, |e| e.0);
        }
        let n = d.numSamples.max(0) as usize;
        let mut inputs: [*const f32; 2] = [std::ptr::null(); 2];
        let mut outputs: [*mut f32; 2] = [std::ptr::null_mut(); 2];
        let (mut n_in, mut n_out) = (0, 0);
        if d.numInputs > 0 && !d.inputs.is_null() {
            let b = &*d.inputs;
            let ch = b.__field0.channelBuffers32;
            if !ch.is_null() {
                n_in = (b.numChannels.max(0) as usize).min(2);
                for (c, slot) in inputs.iter_mut().enumerate().take(n_in) {
                    *slot = *ch.add(c);
                }
            }
        }
        if d.numOutputs > 0 && !d.outputs.is_null() {
            let b = &mut *d.outputs;
            let ch = b.__field0.channelBuffers32;
            if !ch.is_null() {
                n_out = (b.numChannels.max(0) as usize).min(2);
                for (c, slot) in outputs.iter_mut().enumerate().take(n_out) {
                    *slot = *ch.add(c);
                }
            }
        }
        if n == 0 || n_out == 0 {
            // A parameter flush without audio.
            for (_, idx, v) in audio.events.drain(..) {
                self.shared.set(idx, v);
            }
            return kResultOk;
        }
        let mut transport = Transport {
            offline: self.offline.load(Ordering::Relaxed)
                || d.processMode == ProcessModes_::kOffline as int32,
            playing: true,
            tempo: 0.0,
            beats: None,
            tsig: None,
            bar_start: None,
        };
        if !d.processContext.is_null() {
            let c = &*d.processContext;
            use ProcessContext_::StatesAndFlags_ as F;
            transport.playing = c.state & F::kPlaying as uint32 != 0;
            if c.state & F::kTempoValid as uint32 != 0 {
                transport.tempo = c.tempo;
            }
            if c.state & F::kProjectTimeMusicValid as uint32 != 0 {
                transport.beats = Some(c.projectTimeMusic);
            }
            if c.state & F::kBarPositionValid as uint32 != 0 {
                transport.bar_start = Some(c.barPositionMusic);
            }
            if c.state & F::kTimeSigValid as uint32 != 0
                && c.timeSigNumerator > 0
                && c.timeSigDenominator > 0
            {
                transport.tsig = Some((c.timeSigNumerator as u32, c.timeSigDenominator as u32));
            }
        }
        // Notes from the event bus.
        audio.notes.clear();
        if let Some(list) = ComRef::from_raw(d.inputEvents) {
            for i in 0..list.getEventCount() {
                let mut e: Event = std::mem::zeroed();
                if list.getEvent(i, &mut e) != kResultOk
                    || audio.notes.len() >= audio.notes.capacity()
                {
                    continue;
                }
                let offset = e.sampleOffset.max(0) as u32;
                let kind = match e.r#type as u32 {
                    t if t == Event_::EventTypes_::kNoteOnEvent => {
                        let n = e.__field0.noteOn;
                        if n.velocity <= 0.0 {
                            NoteKind::Off {
                                key: n.pitch.clamp(0, 127) as u8,
                                velocity: 0.0,
                            }
                        } else {
                            NoteKind::On {
                                key: n.pitch.clamp(0, 127) as u8,
                                velocity: n.velocity,
                            }
                        }
                    }
                    t if t == Event_::EventTypes_::kNoteOffEvent => {
                        let n = e.__field0.noteOff;
                        NoteKind::Off {
                            key: n.pitch.clamp(0, 127) as u8,
                            velocity: n.velocity,
                        }
                    }
                    _ => continue,
                };
                let channel = match kind {
                    NoteKind::On { .. } => e.__field0.noteOn.channel,
                    _ => e.__field0.noteOff.channel,
                };
                audio.notes.push(Note {
                    offset,
                    kind,
                    channel: channel.clamp(0, 15) as u8,
                });
            }
        }
        for n in audio.midi.drain(..) {
            if audio.notes.len() < audio.notes.capacity() {
                audio.notes.push(n);
            }
        }
        crate::plugin::sort_events(&mut audio.notes, |n| n.offset);
        // Extra outputs: the output buses after the main one.
        let mut aux: [[*mut f32; 2]; 16] = [[std::ptr::null_mut(); 2]; 16];
        let n_aux = P::aux_outputs().len().min(16);
        for (k, slot) in aux.iter_mut().enumerate().take(n_aux) {
            if ((k + 1) as int32) < d.numOutputs && !d.outputs.is_null() {
                let b = &*d.outputs.add(k + 1);
                let ch = b.__field0.channelBuffers32;
                if !ch.is_null() && b.numChannels >= 2 {
                    *slot = [*ch, *ch.add(1)];
                }
            }
        }
        // The sidechain: the second input bus.
        let mut sc: [*const f32; 2] = [std::ptr::null(); 2];
        if P::sidechain() && d.numInputs > 1 && !d.inputs.is_null() {
            let b = &*d.inputs.add(1);
            let ch = b.__field0.channelBuffers32;
            if !ch.is_null() && b.numChannels >= 1 {
                sc[0] = *ch;
                sc[1] = if b.numChannels >= 2 {
                    *ch.add(1)
                } else {
                    sc[0]
                };
            }
        }
        let mut evs = audio.events.iter().copied();
        let status = audio.instance.process_full(
            &inputs[..n_in],
            &outputs[..n_out],
            &audio.notes,
            &aux[..n_aux],
            &sc,
            n,
            transport,
            &mut evs,
        );
        // Notes the plugin made (a MIDI generator).
        if P::note_output() {
            if let Some(list) = ComRef::from_raw(d.outputEvents) {
                for n in audio.instance.out_notes.iter() {
                    if let Some(mut e) = note_event(n) {
                        list.addEvent(&mut e);
                    }
                }
            }
        }
        if !d.outputs.is_null() {
            (*d.outputs).silenceFlags = if status == Status::Silent {
                (1 << n_out) - 1
            } else {
                0
            };
        }
        kResultOk
    }

    unsafe fn getTailSamples(&self) -> uint32 {
        (*self.audio.get())
            .instance
            .plugin
            .as_ref()
            .map(|p| p.tail_samples())
            .unwrap_or(0)
    }
}

impl<P: Plugin> IProcessContextRequirementsTrait for Vst3Plugin<P> {
    unsafe fn getProcessContextRequirements(&self) -> uint32 {
        use IProcessContextRequirements_::Flags_ as F;
        (F::kNeedTransportState
            | F::kNeedTempo
            | F::kNeedProjectTimeMusic
            | F::kNeedBarPositionMusic
            | F::kNeedTimeSignature) as uint32
    }
}

impl<P: Plugin> ChannelContext::IInfoListenerTrait for Vst3Plugin<P> {
    /// The host tells the track (channel) name.
    unsafe fn setChannelContextInfos(&self, list: *mut IAttributeList) -> tresult {
        let Some(l) = ComRef::from_raw(list) else {
            return kInvalidArgument;
        };
        let mut buf = [0 as TChar; 256];
        if l.getString(
            ChannelContext::kChannelNameKey,
            buf.as_mut_ptr(),
            (buf.len() * 2) as uint32,
        ) == kResultOk
        {
            *self
                .shared
                .track_name
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = read_wstring(buf.as_ptr());
        }
        kResultOk
    }
}

impl<P: Plugin> IMidiMappingTrait for Vst3Plugin<P> {
    unsafe fn getMidiControllerAssignment(
        &self,
        bus: int32,
        _channel: int16,
        number: CtrlNumber,
        id: *mut ParamID,
    ) -> tresult {
        let n = number as usize;
        if bus != 0 || number < 0 || n >= midi_slots::<P>() || id.is_null() {
            return kResultFalse;
        }
        *id = MIDI_BASE + n as ParamID;
        kResultTrue
    }
}

impl<P: Plugin> IEditControllerTrait for Vst3Plugin<P> {
    unsafe fn setComponentState(&self, state: *mut IBStream) -> tresult {
        if let Some(text) = read_stream(state) {
            load_state::<P>(&self.shared, &text);
        }
        kResultOk
    }

    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getParameterCount(&self) -> int32 {
        (P::params().len() + midi_slots::<P>()) as int32
    }

    unsafe fn getParameterInfo(&self, index: int32, info: *mut ParameterInfo) -> tresult {
        let index = index.max(0) as usize;
        let own = P::params().len();
        if index >= own && index < own + midi_slots::<P>() {
            // A hidden MIDI controller parameter.
            let slot = index - own;
            let i = &mut *info;
            i.id = MIDI_BASE + slot as ParamID;
            let name = match slot {
                MIDI_AFTERTOUCH => "MIDI Aftertouch".to_string(),
                MIDI_BEND => "MIDI Pitch Bend".to_string(),
                MIDI_PROGRAM => "MIDI Program Change".to_string(),
                n => format!("MIDI CC {n}"),
            };
            copy_wstring(&name, &mut i.title);
            copy_wstring(&name, &mut i.shortTitle);
            copy_wstring("", &mut i.units);
            i.stepCount = 0;
            i.defaultNormalizedValue = midi_default(slot);
            i.unitId = 0;
            i.flags = ParameterInfo_::ParameterFlags_::kIsHidden;
            return kResultOk;
        }
        let Some(p) = P::params().get(index) else {
            return kInvalidArgument;
        };
        let i = &mut *info;
        i.id = index as ParamID;
        copy_wstring(p.name, &mut i.title);
        copy_wstring(p.short, &mut i.shortTitle);
        let unit = match p.unit {
            crate::param::Unit::Db => "dB",
            crate::param::Unit::Percent => "%",
            crate::param::Unit::Hz => "Hz",
            crate::param::Unit::Ms => "ms",
            crate::param::Unit::Lufs => "LUFS",
            _ => "",
        };
        copy_wstring(unit, &mut i.units);
        i.stepCount = p.steps() as int32;
        i.defaultNormalizedValue = p.to_normalized(p.default) as f64;
        i.unitId = 0;
        let mut flags = 0;
        if p.automatable {
            flags |= ParameterInfo_::ParameterFlags_::kCanAutomate;
        }
        if matches!(p.kind, Kind::Choice(_)) {
            flags |= ParameterInfo_::ParameterFlags_::kIsList;
        }
        i.flags = flags;
        kResultOk
    }

    unsafe fn getParamStringByValue(
        &self,
        id: ParamID,
        value: ParamValue,
        string: *mut String128,
    ) -> tresult {
        if midi_slot::<P>(id).is_some() {
            copy_wstring(&format!("{value:.3}"), &mut *string);
            return kResultOk;
        }
        let Some(p) = P::params().get(id as usize) else {
            return kInvalidArgument;
        };
        copy_wstring(&p.format(p.from_normalized(value as f32)), &mut *string);
        kResultOk
    }

    unsafe fn getParamValueByString(
        &self,
        id: ParamID,
        string: *mut TChar,
        value: *mut ParamValue,
    ) -> tresult {
        if midi_slot::<P>(id).is_some() {
            return match read_wstring(string).trim().parse::<f64>() {
                Ok(v) => {
                    *value = v.clamp(0.0, 1.0);
                    kResultOk
                }
                Err(_) => kResultFalse,
            };
        }
        let Some(p) = P::params().get(id as usize) else {
            return kInvalidArgument;
        };
        match p.parse(&read_wstring(string)) {
            Some(v) => {
                *value = p.to_normalized(v) as f64;
                kResultOk
            }
            None => kResultFalse,
        }
    }

    unsafe fn normalizedParamToPlain(&self, id: ParamID, value: ParamValue) -> ParamValue {
        if midi_slot::<P>(id).is_some() {
            return value;
        }
        P::params()
            .get(id as usize)
            .map(|p| p.from_normalized(value as f32) as f64)
            .unwrap_or(0.0)
    }

    unsafe fn plainParamToNormalized(&self, id: ParamID, value: ParamValue) -> ParamValue {
        if midi_slot::<P>(id).is_some() {
            return value;
        }
        P::params()
            .get(id as usize)
            .map(|p| p.to_normalized(value as f32) as f64)
            .unwrap_or(0.0)
    }

    unsafe fn getParamNormalized(&self, id: ParamID) -> ParamValue {
        // A main-thread call the host makes with the editor closed too: a
        // learn completed on the audio thread reaches the host here.
        flush_dirty(&self.shared, &self.handler);
        if (id as usize) < P::params().len() {
            self.shared.normalized(id as usize) as f64
        } else if let Some(slot) = midi_slot::<P>(id) {
            midi_default(slot)
        } else {
            0.0
        }
    }

    unsafe fn setParamNormalized(&self, id: ParamID, value: ParamValue) -> tresult {
        flush_dirty(&self.shared, &self.handler);
        if (id as usize) < P::params().len() {
            self.shared.set_normalized(id as usize, value as f32);
            kResultOk
        } else if midi_slot::<P>(id).is_some() {
            // Controllers reach the sound through `process` only.
            kResultOk
        } else {
            kInvalidArgument
        }
    }

    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        let h = ComRef::from_raw(handler).map(|r| Shareable(r.to_com_ptr()));
        *self.handler.lock().unwrap_or_else(|e| e.into_inner()) = h;
        flush_dirty(&self.shared, &self.handler);
        kResultOk
    }

    unsafe fn createView(&self, name: FIDString) -> *mut IPlugView {
        if name.is_null() || CStr::from_ptr(name) != CStr::from_ptr(ViewType::kEditor) {
            return std::ptr::null_mut();
        }
        // The view shares the parameters and the host's component handler.
        let handler = self
            .handler
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|h| Shareable(h.0.clone()));
        let view = ComWrapper::new(View::<P> {
            shared: self.shared.clone(),
            handler: Arc::new(Mutex::new(handler)),
            editor: Mutex::new(None),
            frame: Mutex::new(None),
            timer: Mutex::new(None),
            this: Cell::new(std::ptr::null_mut()),
            _p: PhantomData,
        });
        match view.to_com_ptr::<IPlugView>() {
            Some(p) => {
                view.this.set(p.as_ptr());
                p.into_raw()
            }
            None => std::ptr::null_mut(),
        }
    }
}

// --------------------------------------------------------------------- view

struct View<P: Plugin> {
    shared: Arc<Shared>,
    handler: Arc<Mutex<Option<Shareable<ComPtr<IComponentHandler>>>>>,
    editor: Mutex<Option<EditorWindow>>,
    frame: Mutex<Option<Shareable<ComPtr<IPlugFrame>>>>,
    timer: Mutex<Option<Shareable<ComPtr<ITimerHandler>>>>,
    /// This view as an IPlugView (not ref-counted), for resizeView.
    this: Cell<*mut IPlugView>,
    _p: PhantomData<P>,
}

unsafe impl<P: Plugin> Send for View<P> {}
unsafe impl<P: Plugin> Sync for View<P> {}

impl<P: Plugin> Class for View<P> {
    type Interfaces = (IPlugView,);
}

/// Runs on the host's UI thread from its run loop.
struct Timer<P: Plugin> {
    shared: Arc<Shared>,
    handler: Arc<Mutex<Option<Shareable<ComPtr<IComponentHandler>>>>>,
    resize: Arc<Mutex<Option<(u32, u32)>>>,
    frame: Shareable<ComPtr<IPlugFrame>>,
    view: Shareable<*mut IPlugView>,
    _p: PhantomData<P>,
}

impl<P: Plugin> Class for Timer<P> {
    type Interfaces = (ITimerHandler,);
}

impl<P: Plugin> ITimerHandlerTrait for Timer<P> {
    unsafe fn onTimer(&self) {
        Vst3Plugin::<P>::flush_edits(&self.shared, &self.handler);
        flush_dirty(&self.shared, &self.handler);
        // A latency change: the host re-reads it and restarts processing.
        if self
            .shared
            .restart
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            if let Some(h) = self
                .handler
                .lock()
                .ok()
                .and_then(|h| h.as_ref().map(|h| h.0.clone()))
            {
                h.restartComponent(RestartFlags_::kLatencyChanged as int32);
            }
        }
        let size = self.resize.lock().ok().and_then(|mut r| r.take());
        if let Some((w, h)) = size {
            let mut rect = ViewRect {
                left: 0,
                top: 0,
                right: w as int32,
                bottom: h as int32,
            };
            self.frame.0.resizeView(self.view.0, &mut rect);
        }
    }
}

impl<P: Plugin> View<P> {
    fn size(&self) -> (u32, u32) {
        match self
            .editor
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            Some(e) => e
                .requests
                .resize
                .lock()
                .ok()
                .and_then(|r| *r)
                .unwrap_or(e.size),
            None => preferred_size(&crate::plugin::editor_spec::<P>(), P::info().slug),
        }
    }

    unsafe fn run_loop(&self) -> Option<ComPtr<IRunLoop>> {
        let f = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        f.as_ref()?.0.cast::<IRunLoop>()
    }
}

impl<P: Plugin> IPlugViewTrait for View<P> {
    unsafe fn isPlatformTypeSupported(&self, t: FIDString) -> tresult {
        if !t.is_null() && CStr::from_ptr(t) == CStr::from_ptr(kPlatformTypeX11EmbedWindowID) {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn attached(&self, parent: *mut c_void, t: FIDString) -> tresult {
        if self.isPlatformTypeSupported(t) != kResultTrue {
            return kResultFalse;
        }
        // The timer's resize slot is filled from the editor thread.
        let resize = Arc::new(Mutex::new(None::<(u32, u32)>));
        let r2 = resize.clone();
        let on_resize: Box<dyn Fn(u32, u32) + Send> = Box::new(move |w, h| {
            if let Ok(mut r) = r2.lock() {
                *r = Some((w, h));
            }
        });
        let editor = match EditorWindow::open(
            parent as usize as u32,
            crate::plugin::editor_spec::<P>(),
            P::info(),
            P::params(),
            P::factory_presets(),
            self.shared.clone(),
            Some(on_resize),
        ) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("{}: the editor could not open: {e}", P::info().name);
                return kResultFalse;
            }
        };
        *self.editor.lock().unwrap_or_else(|e| e.into_inner()) = Some(editor);
        // Hand editor changes to the host 30 times a second on its UI thread.
        let frame = self
            .frame
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|f| f.0.clone());
        if let (Some(rl), Some(frame)) = (self.run_loop(), frame) {
            let timer = ComWrapper::new(Timer::<P> {
                shared: self.shared.clone(),
                handler: self.handler.clone(),
                resize,
                frame: Shareable(frame),
                view: Shareable(self.this.get()),
                _p: PhantomData,
            });
            if let Some(t) = timer.to_com_ptr::<ITimerHandler>() {
                if rl.registerTimer(t.as_ptr(), 33) == kResultOk {
                    *self.timer.lock().unwrap_or_else(|e| e.into_inner()) = Some(Shareable(t));
                }
            }
        }
        kResultOk
    }

    unsafe fn removed(&self) -> tresult {
        if let Some(t) = self.timer.lock().unwrap_or_else(|e| e.into_inner()).take() {
            if let Some(rl) = self.run_loop() {
                rl.unregisterTimer(t.0.as_ptr());
            }
        }
        self.editor.lock().unwrap_or_else(|e| e.into_inner()).take();
        // Last changes from the editor.
        Vst3Plugin::<P>::flush_edits(&self.shared, &self.handler);
        flush_dirty(&self.shared, &self.handler);
        kResultOk
    }

    unsafe fn onWheel(&self, _d: f32) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyDown(&self, _k: char16, _c: int16, _m: int16) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyUp(&self, _k: char16, _c: int16, _m: int16) -> tresult {
        kResultFalse
    }

    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        if size.is_null() {
            return kInvalidArgument;
        }
        let (w, h) = self.size();
        *size = ViewRect {
            left: 0,
            top: 0,
            right: w as int32,
            bottom: h as int32,
        };
        kResultOk
    }

    unsafe fn onSize(&self, _new: *mut ViewRect) -> tresult {
        kResultOk
    }

    unsafe fn onFocus(&self, _s: TBool) -> tresult {
        kResultOk
    }

    unsafe fn setFrame(&self, frame: *mut IPlugFrame) -> tresult {
        *self.frame.lock().unwrap_or_else(|e| e.into_inner()) =
            ComRef::from_raw(frame).map(|f| Shareable(f.to_com_ptr()));
        kResultOk
    }

    unsafe fn canResize(&self) -> tresult {
        kResultFalse
    }

    unsafe fn checkSizeConstraint(&self, rect: *mut ViewRect) -> tresult {
        if rect.is_null() {
            return kInvalidArgument;
        }
        let (w, h) = self.size();
        (*rect).right = (*rect).left + w as int32;
        (*rect).bottom = (*rect).top + h as int32;
        kResultTrue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    /// A host component handler that counts setDirty calls.
    struct MockHandler {
        dirty: Arc<AtomicU32>,
    }
    impl Class for MockHandler {
        type Interfaces = (IComponentHandler, IComponentHandler2);
    }
    impl IComponentHandlerTrait for MockHandler {
        unsafe fn beginEdit(&self, _: ParamID) -> tresult {
            kResultOk
        }
        unsafe fn performEdit(&self, _: ParamID, _: ParamValue) -> tresult {
            kResultOk
        }
        unsafe fn endEdit(&self, _: ParamID) -> tresult {
            kResultOk
        }
        unsafe fn restartComponent(&self, _: int32) -> tresult {
            kResultOk
        }
    }
    impl IComponentHandler2Trait for MockHandler {
        unsafe fn setDirty(&self, state: TBool) -> tresult {
            if state != 0 {
                self.dirty.fetch_add(1, Ordering::SeqCst);
            }
            kResultOk
        }
        unsafe fn requestOpenEditor(&self, _: FIDString) -> tresult {
            kResultOk
        }
        unsafe fn startGroupEdit(&self) -> tresult {
            kResultOk
        }
        unsafe fn finishGroupEdit(&self) -> tresult {
            kResultOk
        }
    }

    #[test]
    fn editor_data_edits_set_the_host_dirty() {
        let mut shared = Shared::new(&[]);
        shared.init_data(2);
        let dirty = Arc::new(AtomicU32::new(0));
        let h = ComWrapper::new(MockHandler {
            dirty: dirty.clone(),
        });
        let handler = Mutex::new(h.to_com_ptr::<IComponentHandler>().map(Shareable));
        unsafe {
            // A loaded state: nothing.
            shared.data_set(0, 4);
            flush_dirty(&shared, &handler);
            assert_eq!(dirty.load(Ordering::SeqCst), 0);
            // The editor: the next timer tick sets the host dirty, once.
            shared.data_edit(1, 4);
            flush_dirty(&shared, &handler);
            assert_eq!(dirty.load(Ordering::SeqCst), 1);
            flush_dirty(&shared, &handler);
            assert_eq!(dirty.load(Ordering::SeqCst), 1);
            // The audio thread (a MIDI learn): lock-free, passed on by the
            // next main-thread call, once.
            shared.mark_dirty_rt();
            assert_eq!(dirty.load(Ordering::SeqCst), 1);
            flush_dirty(&shared, &handler);
            assert_eq!(dirty.load(Ordering::SeqCst), 2);
            flush_dirty(&shared, &handler);
            assert_eq!(dirty.load(Ordering::SeqCst), 2);
        }
    }

    #[test]
    fn controller_numbers_120_and_123_differ() {
        let off = |slot| midi_note(slot, 1.0, 0).map(|n| n.kind);
        assert_eq!(off(120), Some(NoteKind::AllOff { sound: true }));
        assert_eq!(off(123), Some(NoteKind::AllOff { sound: false }));
        assert_eq!(midi_note(120, 0.0, 0), None);
        assert_eq!(off(7), Some(NoteKind::Cc(7, 1.0)));
    }
}
