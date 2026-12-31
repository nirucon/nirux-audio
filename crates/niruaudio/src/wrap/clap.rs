//! CLAP: the plugin factory, the instance and the extensions NIRUX plugins
//! use (audio ports, params, state, gui on X11, latency, render).
//!
//! One library exports one plugin type, so the descriptor and the factory
//! are built once per process.
use crate::gui::window::{preferred_size, EditorWindow};
use crate::param::Kind;
use crate::plugin::{
    load_state, save_state, Instance, Note, NoteKind, Plugin, PluginKind, Status, Transport,
};
use crate::shared::{Edit, Shared};
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::audio_ports::*;
use clap_sys::ext::gui::*;
use clap_sys::ext::latency::*;
use clap_sys::ext::params::*;
use clap_sys::ext::render::*;
use clap_sys::ext::state::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::host::clap_host;
use clap_sys::id::{clap_id, CLAP_INVALID_ID};
use clap_sys::plugin::*;
use clap_sys::process::*;
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;
use std::cell::UnsafeCell;
use std::ffi::{c_char, c_void, CStr, CString};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub type Entry = clap_plugin_entry;

pub const fn entry<P: Plugin>() -> Entry {
    clap_plugin_entry {
        clap_version: CLAP_VERSION,
        init: Some(init),
        deinit: Some(deinit),
        get_factory: Some(get_factory::<P>),
    }
}

unsafe extern "C" fn init(_path: *const c_char) -> bool {
    true
}

unsafe extern "C" fn deinit() {}

/// Raw pointers made shareable: they are only written once at start-up.
struct Statics {
    desc: clap_plugin_descriptor,
    factory: clap_plugin_factory,
    _strings: Vec<CString>,
    _features: Vec<*const c_char>,
}
unsafe impl Send for Statics {}
unsafe impl Sync for Statics {}

static STATICS: OnceLock<usize> = OnceLock::new();

fn statics<P: Plugin>() -> &'static Statics {
    let p = *STATICS.get_or_init(|| {
        let info = P::info();
        let mut strings = Vec::new();
        let mut c = |s: &str| {
            let cs = CString::new(s).unwrap_or_default();
            let p = cs.as_ptr();
            strings.push(cs);
            p
        };
        let id = c(info.clap_id);
        let name = c(info.name);
        let vendor = c(info.vendor);
        let url = c(info.url);
        let version = c(info.version);
        let description = c(info.description);
        let mut features: Vec<*const c_char> = info.clap_features.iter().map(|f| c(f)).collect();
        features.push(std::ptr::null());
        let empty = c("");
        let s = Box::new(Statics {
            desc: clap_plugin_descriptor {
                clap_version: CLAP_VERSION,
                id,
                name,
                vendor,
                url,
                manual_url: url,
                support_url: url,
                version,
                description,
                features: features.as_ptr(),
            },
            factory: clap_plugin_factory {
                get_plugin_count: Some(factory_count),
                get_plugin_descriptor: Some(factory_descriptor::<P>),
                create_plugin: Some(factory_create::<P>),
            },
            _strings: strings,
            _features: features,
        });
        let _ = empty;
        Box::into_raw(s) as usize
    });
    unsafe { &*(p as *const Statics) }
}

unsafe extern "C" fn get_factory<P: Plugin>(id: *const c_char) -> *const c_void {
    if !id.is_null() && CStr::from_ptr(id) == CLAP_PLUGIN_FACTORY_ID {
        &statics::<P>().factory as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

unsafe extern "C" fn factory_count(_: *const clap_plugin_factory) -> u32 {
    1
}

unsafe extern "C" fn factory_descriptor<P: Plugin>(
    _: *const clap_plugin_factory,
    index: u32,
) -> *const clap_plugin_descriptor {
    if index == 0 {
        &statics::<P>().desc
    } else {
        std::ptr::null()
    }
}

unsafe extern "C" fn factory_create<P: Plugin>(
    _: *const clap_plugin_factory,
    host: *const clap_host,
    id: *const c_char,
) -> *const clap_plugin {
    if id.is_null() || CStr::from_ptr(id).to_bytes() != P::info().clap_id.as_bytes() {
        return std::ptr::null();
    }
    let shared = crate::plugin::new_shared::<P>();
    let inst = Box::new(Wrapper::<P> {
        clap: clap_plugin {
            desc: &statics::<P>().desc,
            plugin_data: std::ptr::null_mut(),
            init: Some(plugin_init::<P>),
            destroy: Some(plugin_destroy::<P>),
            activate: Some(plugin_activate::<P>),
            deactivate: Some(plugin_deactivate::<P>),
            start_processing: Some(plugin_start),
            stop_processing: Some(plugin_stop::<P>),
            reset: Some(plugin_reset::<P>),
            process: Some(plugin_process::<P>),
            get_extension: Some(plugin_extension::<P>),
            on_main_thread: Some(plugin_main_thread::<P>),
        },
        host,
        audio: UnsafeCell::new(Audio {
            instance: Instance::new(shared.clone()),
            events: Vec::with_capacity(P::params().len() * 4 + 512),
            notes: Vec::with_capacity(1024),
            edits: Vec::with_capacity(256),
        }),
        shared,
        editor: Mutex::new(None),
        offline: AtomicBool::new(false),
        _p: PhantomData,
    });
    let raw = Box::into_raw(inst);
    (*raw).clap.plugin_data = raw as *mut c_void;
    &(*raw).clap
}

struct Audio<P: Plugin> {
    instance: Instance<P>,
    events: Vec<(usize, usize, f32)>,
    notes: Vec<Note>,
    edits: Vec<Edit>,
}

struct Wrapper<P: Plugin> {
    clap: clap_plugin,
    host: *const clap_host,
    /// Touched by activate/deactivate (main thread, never during
    /// processing) and by the audio thread.
    audio: UnsafeCell<Audio<P>>,
    shared: Arc<Shared>,
    editor: Mutex<Option<EditorWindow>>,
    offline: AtomicBool,
    _p: PhantomData<P>,
}

unsafe fn wrapper<'a, P: Plugin>(p: *const clap_plugin) -> &'a Wrapper<P> {
    &*((*p).plugin_data as *const Wrapper<P>)
}

#[derive(Clone, Copy)]
struct HostPtr(*const clap_host);
unsafe impl Send for HostPtr {}
unsafe impl Sync for HostPtr {}

impl HostPtr {
    /// A method (not `.0`), so closures capture the whole Send wrapper.
    fn get(self) -> *const clap_host {
        self.0
    }
}

unsafe fn host_ext<T>(host: *const clap_host, id: &CStr) -> *const T {
    match (*host).get_extension {
        Some(f) => f(host, id.as_ptr()) as *const T,
        None => std::ptr::null(),
    }
}

/// Ask the host for the track name (CLAP track-info).
unsafe fn read_track_name<P: Plugin>(w: &Wrapper<P>) {
    use clap_sys::ext::track_info::*;
    let mut ext = host_ext::<clap_host_track_info>(w.host, CLAP_EXT_TRACK_INFO);
    if ext.is_null() {
        ext = host_ext::<clap_host_track_info>(w.host, CLAP_EXT_TRACK_INFO_COMPAT);
    }
    if ext.is_null() {
        return;
    }
    let Some(get) = (*ext).get else { return };
    let mut info: clap_track_info = std::mem::zeroed();
    if get(w.host, &mut info) && info.flags & CLAP_TRACK_INFO_HAS_TRACK_NAME != 0 {
        let name = CStr::from_ptr(info.name.as_ptr())
            .to_string_lossy()
            .into_owned();
        *w.shared
            .track_name
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = name;
    }
}

unsafe extern "C" fn plugin_init<P: Plugin>(p: *const clap_plugin) -> bool {
    let w = wrapper::<P>(p);
    read_track_name(w);
    // Editor changes reach the host through params.flush or the next process.
    let host = HostPtr(w.host);
    let hp = host_ext::<clap_host_params>(w.host, CLAP_EXT_PARAMS);
    if !hp.is_null() {
        let hp = hp as usize;
        *w.shared.on_edit.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
            let hp = hp as *const clap_host_params;
            if let Some(f) = (*hp).request_flush {
                f(host.get());
            }
        }));
    }
    // Editor changes to data words mark the project changed: the editor
    // asks for a main-thread callback, which calls the host's mark_dirty.
    let host = HostPtr(w.host);
    *w.shared.on_dirty.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
        let h = host.get();
        if let Some(f) = (*h).request_callback {
            f(h);
        }
    }));
    let host = HostPtr(w.host);
    *w.shared.on_wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
        let h = host.get();
        if let Some(f) = (*h).request_process {
            f(h);
        }
    }));
    true
}

unsafe extern "C" fn plugin_destroy<P: Plugin>(p: *const clap_plugin) {
    let raw = (*p).plugin_data as *mut Wrapper<P>;
    {
        let w = &*raw;
        w.editor.lock().unwrap_or_else(|e| e.into_inner()).take();
        w.shared
            .on_edit
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        w.shared
            .on_wake
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        w.shared
            .on_dirty
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
    }
    drop(Box::from_raw(raw));
}

unsafe extern "C" fn plugin_activate<P: Plugin>(
    p: *const clap_plugin,
    sr: f64,
    _min: u32,
    max: u32,
) -> bool {
    let w = wrapper::<P>(p);
    (*w.audio.get())
        .instance
        .activate(sr as f32, max.max(1) as usize);
    true
}

unsafe extern "C" fn plugin_deactivate<P: Plugin>(p: *const clap_plugin) {
    let w = wrapper::<P>(p);
    (*w.audio.get()).instance.deactivate();
}

unsafe extern "C" fn plugin_start(_: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn plugin_stop<P: Plugin>(p: *const clap_plugin) {
    let w = wrapper::<P>(p);
    (*w.audio.get()).instance.stop_processing();
}

unsafe extern "C" fn plugin_reset<P: Plugin>(p: *const clap_plugin) {
    let w = wrapper::<P>(p);
    (*w.audio.get()).instance.reset();
}

unsafe extern "C" fn plugin_main_thread<P: Plugin>(p: *const clap_plugin) {
    let w = wrapper::<P>(p);
    if w.shared.take_dirty() {
        let st = host_ext::<clap_host_state>(w.host, CLAP_EXT_STATE);
        if !st.is_null() {
            if let Some(f) = (*st).mark_dirty {
                f(w.host);
            }
        }
    }
}

/// Read parameter events from the host into `out` (sample offset, index, plain value).
unsafe fn read_events<P: Plugin>(
    list: *const clap_input_events,
    out: &mut Vec<(usize, usize, f32)>,
) {
    out.clear();
    if list.is_null() {
        return;
    }
    let (Some(size), Some(get)) = ((*list).size, (*list).get) else {
        return;
    };
    for i in 0..size(list) {
        let h = get(list, i);
        if h.is_null()
            || (*h).space_id != CLAP_CORE_EVENT_SPACE_ID
            || (*h).type_ != CLAP_EVENT_PARAM_VALUE
        {
            continue;
        }
        let e = &*(h as *const clap_event_param_value);
        let idx = e.param_id as usize;
        if idx < P::params().len() && out.len() < out.capacity() {
            out.push(((*h).time as usize, idx, e.value as f32));
        }
    }
    crate::plugin::sort_events(out, |e| e.0);
}

/// Read note and MIDI events into `out`, sorted by time.
unsafe fn read_notes(list: *const clap_input_events, out: &mut Vec<Note>) {
    out.clear();
    if list.is_null() {
        return;
    }
    let (Some(size), Some(get)) = ((*list).size, (*list).get) else {
        return;
    };
    for i in 0..size(list) {
        let h = get(list, i);
        if h.is_null() || (*h).space_id != CLAP_CORE_EVENT_SPACE_ID || out.len() >= out.capacity() {
            continue;
        }
        let time = (*h).time;
        let note = match (*h).type_ {
            CLAP_EVENT_NOTE_ON | CLAP_EVENT_NOTE_OFF | CLAP_EVENT_NOTE_CHOKE => {
                let e = &*(h as *const clap_event_note);
                if e.key < 0 || e.key > 127 {
                    continue;
                }
                let key = e.key as u8;
                let velocity = e.velocity as f32;
                let kind = match (*h).type_ {
                    CLAP_EVENT_NOTE_ON => NoteKind::On { key, velocity },
                    CLAP_EVENT_NOTE_OFF => NoteKind::Off { key, velocity },
                    _ => NoteKind::Choke { key },
                };
                Some(Note {
                    offset: time,
                    kind,
                    channel: e.channel.clamp(0, 15) as u8,
                })
            }
            CLAP_EVENT_MIDI => {
                let e = &*(h as *const clap_event_midi);
                Note::from_midi(time, e.data)
            }
            _ => None,
        };
        if let Some(n) = note {
            out.push(n);
        }
    }
    crate::plugin::sort_events(out, |n| n.offset);
}

/// Tell the host about editor changes.
unsafe fn write_edits(
    shared: &Shared,
    edits: &mut Vec<Edit>,
    list: *const clap_output_events,
    blocking: bool,
) {
    edits.clear();
    shared.take_edits(edits, blocking);
    if list.is_null() {
        return;
    }
    let Some(push) = (*list).try_push else {
        return;
    };
    for e in edits.iter() {
        match *e {
            Edit::Begin(id) | Edit::End(id) => {
                let ev = clap_event_param_gesture {
                    header: clap_event_header {
                        size: std::mem::size_of::<clap_event_param_gesture>() as u32,
                        time: 0,
                        space_id: CLAP_CORE_EVENT_SPACE_ID,
                        type_: if matches!(e, Edit::Begin(_)) {
                            CLAP_EVENT_PARAM_GESTURE_BEGIN
                        } else {
                            CLAP_EVENT_PARAM_GESTURE_END
                        },
                        flags: 0,
                    },
                    param_id: id as clap_id,
                };
                push(list, &ev.header);
            }
            Edit::Set(id, v) => {
                let ev = clap_event_param_value {
                    header: clap_event_header {
                        size: std::mem::size_of::<clap_event_param_value>() as u32,
                        time: 0,
                        space_id: CLAP_CORE_EVENT_SPACE_ID,
                        type_: CLAP_EVENT_PARAM_VALUE,
                        flags: 0,
                    },
                    param_id: id as clap_id,
                    cookie: std::ptr::null_mut(),
                    note_id: -1,
                    port_index: -1,
                    channel: -1,
                    key: -1,
                    value: v as f64,
                };
                push(list, &ev.header);
            }
        }
    }
}

/// One outgoing note as a CLAP note event (or a MIDI event for
/// controllers and all notes off).
unsafe fn push_note(
    list: *const clap_output_events,
    push: unsafe extern "C" fn(*const clap_output_events, *const clap_event_header) -> bool,
    n: &Note,
) {
    let header = |size: usize, type_: u16| clap_event_header {
        size: size as u32,
        time: n.offset,
        space_id: CLAP_CORE_EVENT_SPACE_ID,
        type_,
        flags: 0,
    };
    let note = |type_: u16, key: u8, velocity: f32| clap_event_note {
        header: header(std::mem::size_of::<clap_event_note>(), type_),
        note_id: -1,
        port_index: 0,
        channel: (n.channel & 15) as i16,
        key: (key & 127) as i16,
        velocity: velocity.clamp(0.0, 1.0) as f64,
    };
    let midi = |data: [u8; 3]| clap_event_midi {
        header: header(std::mem::size_of::<clap_event_midi>(), CLAP_EVENT_MIDI),
        port_index: 0,
        data,
    };
    let ch = n.channel & 15;
    match n.kind {
        NoteKind::On { key, velocity } => {
            let e = note(CLAP_EVENT_NOTE_ON, key, velocity);
            push(list, &e.header);
        }
        NoteKind::Off { key, velocity } => {
            let e = note(CLAP_EVENT_NOTE_OFF, key, velocity);
            push(list, &e.header);
        }
        NoteKind::Choke { key } => {
            let e = note(CLAP_EVENT_NOTE_OFF, key, 0.0);
            push(list, &e.header);
        }
        NoteKind::AllOff { sound } => {
            let e = midi([0xb0 | ch, if sound { 120 } else { 123 }, 0]);
            push(list, &e.header);
        }
        NoteKind::Cc(cc, v) => {
            let e = midi([
                0xb0 | ch,
                cc & 127,
                (v.clamp(0.0, 1.0) * 127.0).round() as u8,
            ]);
            push(list, &e.header);
        }
        _ => {}
    }
}

unsafe extern "C" fn plugin_process<P: Plugin>(
    p: *const clap_plugin,
    process: *const clap_process,
) -> clap_process_status {
    let w = wrapper::<P>(p);
    let audio = &mut *w.audio.get();
    let pr = &*process;
    let n = pr.frames_count as usize;
    read_events::<P>(pr.in_events, &mut audio.events);
    write_edits(&w.shared, &mut audio.edits, pr.out_events, false);
    let mut inputs: [*const f32; 2] = [std::ptr::null(); 2];
    let mut outputs: [*mut f32; 2] = [std::ptr::null_mut(); 2];
    let mut n_in = 0;
    let mut n_out = 0;
    if pr.audio_inputs_count > 0 && !pr.audio_inputs.is_null() {
        let b = &*pr.audio_inputs;
        if !b.data32.is_null() {
            n_in = (b.channel_count as usize).min(2);
            for (c, slot) in inputs.iter_mut().enumerate().take(n_in) {
                *slot = *b.data32.add(c);
            }
        }
    }
    if pr.audio_outputs_count > 0 && !pr.audio_outputs.is_null() {
        let b = &*pr.audio_outputs;
        if !b.data32.is_null() {
            n_out = (b.channel_count as usize).min(2);
            for (c, slot) in outputs.iter_mut().enumerate().take(n_out) {
                *slot = *b.data32.add(c);
            }
        }
    }
    let mut transport = Transport {
        offline: w.offline.load(Ordering::Relaxed),
        playing: true,
        tempo: 0.0,
        beats: None,
        tsig: None,
        bar_start: None,
    };
    if !pr.transport.is_null() {
        let t = &*pr.transport;
        transport.playing = t.flags & CLAP_TRANSPORT_IS_PLAYING != 0;
        if t.flags & CLAP_TRANSPORT_HAS_TEMPO != 0 {
            transport.tempo = t.tempo;
        }
        if t.flags & CLAP_TRANSPORT_HAS_BEATS_TIMELINE != 0 {
            transport.beats =
                Some(t.song_pos_beats as f64 / clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR as f64);
            transport.bar_start =
                Some(t.bar_start as f64 / clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR as f64);
        }
        if t.flags & CLAP_TRANSPORT_HAS_TIME_SIGNATURE != 0 && t.tsig_num > 0 && t.tsig_denom > 0 {
            transport.tsig = Some((t.tsig_num as u32, t.tsig_denom as u32));
        }
    }
    read_notes(pr.in_events, &mut audio.notes);
    // Extra outputs: the host's buses after the main one.
    let mut aux: [[*mut f32; 2]; crate::plugin::MAX_AUX] =
        [[std::ptr::null_mut(); 2]; crate::plugin::MAX_AUX];
    let n_aux = P::aux_outputs().len().min(crate::plugin::MAX_AUX);
    for (k, slot) in aux.iter_mut().enumerate().take(n_aux) {
        if (k + 1) < pr.audio_outputs_count as usize && !pr.audio_outputs.is_null() {
            let b = &*pr.audio_outputs.add(k + 1);
            if !b.data32.is_null() && b.channel_count >= 2 {
                *slot = [*b.data32, *b.data32.add(1)];
            }
        }
    }
    // The sidechain: the host's second input port.
    let mut sc: [*const f32; 2] = [std::ptr::null(); 2];
    if P::sidechain() && pr.audio_inputs_count > 1 && !pr.audio_inputs.is_null() {
        let b = &*pr.audio_inputs.add(1);
        if !b.data32.is_null() && b.channel_count >= 1 {
            sc[0] = *b.data32;
            sc[1] = if b.channel_count >= 2 {
                *b.data32.add(1)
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
    if n_out > 0 && !pr.audio_outputs.is_null() {
        (*pr.audio_outputs).constant_mask = 0;
    }
    // Values the plugin changed itself (scene morphs, patch changes).
    if !pr.out_events.is_null() {
        if let Some(push) = (*pr.out_events).try_push {
            let list = pr.out_events;
            w.shared.take_performed(|id, v| {
                let ev = clap_event_param_value {
                    header: clap_event_header {
                        size: std::mem::size_of::<clap_event_param_value>() as u32,
                        time: 0,
                        space_id: CLAP_CORE_EVENT_SPACE_ID,
                        type_: CLAP_EVENT_PARAM_VALUE,
                        flags: 0,
                    },
                    param_id: id as clap_id,
                    cookie: std::ptr::null_mut(),
                    note_id: -1,
                    port_index: -1,
                    channel: -1,
                    key: -1,
                    value: v as f64,
                };
                push(list, &ev.header);
            });
        }
    }
    // Notes the plugin made (a MIDI generator), after the values above:
    // the host wants its output events in time order.
    if P::note_output() && !pr.out_events.is_null() {
        if let Some(push) = (*pr.out_events).try_push {
            for n in audio.instance.out_notes.iter() {
                push_note(pr.out_events, push, n);
            }
        }
    }
    // The plugin changed saved data itself (a MIDI learn): ask for a
    // main-thread call (thread-safe), which marks the project dirty.
    if w.shared.take_rt_request() {
        if let Some(f) = (*w.host).request_callback {
            f(w.host);
        }
    }
    // A latency change: the host restarts the plugin (thread-safe call).
    if w.shared.restart.swap(false, Ordering::AcqRel) {
        if let Some(f) = (*w.host).request_restart {
            f(w.host);
        }
    }
    match status {
        Status::Sound => CLAP_PROCESS_CONTINUE,
        Status::Silent => CLAP_PROCESS_SLEEP,
    }
}

// ---------------------------------------------------------------- extensions

unsafe extern "C" fn plugin_extension<P: Plugin>(
    _: *const clap_plugin,
    id: *const c_char,
) -> *const c_void {
    if id.is_null() {
        return std::ptr::null();
    }
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_AUDIO_PORTS {
        &AudioPortsExt::<P>::EXT as *const _ as *const c_void
    } else if id == CLAP_EXT_PARAMS {
        &ParamsExt::<P>::EXT as *const _ as *const c_void
    } else if id == CLAP_EXT_STATE {
        &StateExt::<P>::EXT as *const _ as *const c_void
    } else if id == CLAP_EXT_GUI {
        &GuiExt::<P>::EXT as *const _ as *const c_void
    } else if id == CLAP_EXT_LATENCY {
        &LatencyExt::<P>::EXT as *const _ as *const c_void
    } else if id == clap_sys::ext::track_info::CLAP_EXT_TRACK_INFO
        || id == clap_sys::ext::track_info::CLAP_EXT_TRACK_INFO_COMPAT
    {
        &TrackInfoExt::<P>::EXT as *const _ as *const c_void
    } else if id == clap_sys::ext::note_name::CLAP_EXT_NOTE_NAME && !P::note_names().is_empty() {
        &NoteNameExt::<P>::EXT as *const _ as *const c_void
    } else if id == clap_sys::ext::note_ports::CLAP_EXT_NOTE_PORTS {
        &NotePortsExt::<P>::EXT as *const _ as *const c_void
    } else if id == clap_sys::ext::tail::CLAP_EXT_TAIL {
        &TailExt::<P>::EXT as *const _ as *const c_void
    } else if id == CLAP_EXT_RENDER {
        &RenderExt::<P>::EXT as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

fn copy_str(dst: &mut [c_char], s: &str) {
    let bytes = s.as_bytes();
    let n = bytes.len().min(dst.len().saturating_sub(1));
    for (d, b) in dst.iter_mut().zip(&bytes[..n]) {
        *d = *b as c_char;
    }
    if !dst.is_empty() {
        dst[n] = 0;
    }
}

struct AudioPortsExt<P>(PhantomData<P>);
impl<P: Plugin> AudioPortsExt<P> {
    const EXT: clap_plugin_audio_ports = clap_plugin_audio_ports {
        count: Some(Self::count),
        get: Some(Self::get),
    };
    unsafe extern "C" fn count(_: *const clap_plugin, is_input: bool) -> u32 {
        if is_input {
            crate::plugin::audio_inputs::<P>()
        } else {
            1 + P::aux_outputs().len() as u32
        }
    }
    unsafe extern "C" fn get(
        p: *const clap_plugin,
        index: u32,
        is_input: bool,
        info: *mut clap_audio_port_info,
    ) -> bool {
        if index >= Self::count(p, is_input) || info.is_null() {
            return false;
        }
        let i = &mut *info;
        i.id = index;
        if index == 0 {
            copy_str(&mut i.name, if is_input { "Input" } else { "Output" });
            i.flags = CLAP_AUDIO_PORT_IS_MAIN;
            i.in_place_pair = if P::kind() == PluginKind::Instrument {
                CLAP_INVALID_ID
            } else {
                0
            };
        } else if is_input {
            copy_str(&mut i.name, "Sidechain");
            i.flags = 0;
            i.in_place_pair = CLAP_INVALID_ID;
        } else {
            copy_str(&mut i.name, P::aux_outputs()[index as usize - 1]);
            i.flags = 0;
            i.in_place_pair = CLAP_INVALID_ID;
        }
        i.channel_count = 2;
        i.port_type = CLAP_PORT_STEREO.as_ptr();
        true
    }
}

struct TrackInfoExt<P>(PhantomData<P>);
impl<P: Plugin> TrackInfoExt<P> {
    const EXT: clap_sys::ext::track_info::clap_plugin_track_info =
        clap_sys::ext::track_info::clap_plugin_track_info {
            changed: Some(Self::changed),
        };
    unsafe extern "C" fn changed(p: *const clap_plugin) {
        read_track_name(wrapper::<P>(p));
    }
}

struct NoteNameExt<P>(PhantomData<P>);
impl<P: Plugin> NoteNameExt<P> {
    const EXT: clap_sys::ext::note_name::clap_plugin_note_name =
        clap_sys::ext::note_name::clap_plugin_note_name {
            count: Some(Self::count),
            get: Some(Self::get),
        };
    unsafe extern "C" fn count(_: *const clap_plugin) -> u32 {
        P::note_names().len() as u32
    }
    unsafe extern "C" fn get(
        _: *const clap_plugin,
        index: u32,
        out: *mut clap_sys::ext::note_name::clap_note_name,
    ) -> bool {
        let Some((key, name)) = P::note_names().get(index as usize) else {
            return false;
        };
        if out.is_null() {
            return false;
        }
        let o = &mut *out;
        copy_str(&mut o.name, name);
        o.port = -1;
        o.key = *key as i16;
        o.channel = -1;
        true
    }
}

struct NotePortsExt<P>(PhantomData<P>);
impl<P: Plugin> NotePortsExt<P> {
    const EXT: clap_sys::ext::note_ports::clap_plugin_note_ports =
        clap_sys::ext::note_ports::clap_plugin_note_ports {
            count: Some(Self::count),
            get: Some(Self::get),
        };
    unsafe extern "C" fn count(_: *const clap_plugin, is_input: bool) -> u32 {
        if is_input {
            crate::plugin::note_input::<P>() as u32
        } else {
            P::note_output() as u32
        }
    }
    unsafe extern "C" fn get(
        p: *const clap_plugin,
        index: u32,
        is_input: bool,
        info: *mut clap_sys::ext::note_ports::clap_note_port_info,
    ) -> bool {
        use clap_sys::ext::note_ports::*;
        if index >= Self::count(p, is_input) || info.is_null() {
            return false;
        }
        let i = &mut *info;
        i.id = 0;
        i.supported_dialects = CLAP_NOTE_DIALECT_CLAP | CLAP_NOTE_DIALECT_MIDI;
        i.preferred_dialect = CLAP_NOTE_DIALECT_CLAP;
        copy_str(&mut i.name, if is_input { "Notes" } else { "Notes out" });
        true
    }
}

struct ParamsExt<P>(PhantomData<P>);
impl<P: Plugin> ParamsExt<P> {
    const EXT: clap_plugin_params = clap_plugin_params {
        count: Some(Self::count),
        get_info: Some(Self::get_info),
        get_value: Some(Self::get_value),
        value_to_text: Some(Self::value_to_text),
        text_to_value: Some(Self::text_to_value),
        flush: Some(Self::flush),
    };
    unsafe extern "C" fn count(_: *const clap_plugin) -> u32 {
        P::params().len() as u32
    }
    unsafe extern "C" fn get_info(
        _: *const clap_plugin,
        index: u32,
        info: *mut clap_param_info,
    ) -> bool {
        let Some(p) = P::params().get(index as usize) else {
            return false;
        };
        let i = &mut *info;
        i.id = index;
        let mut flags = 0;
        if p.automatable {
            flags |= CLAP_PARAM_IS_AUTOMATABLE;
        }
        match p.kind {
            Kind::Choice(_) => flags |= CLAP_PARAM_IS_STEPPED | CLAP_PARAM_IS_ENUM,
            Kind::Toggle => flags |= CLAP_PARAM_IS_STEPPED,
            Kind::Float { .. } => {}
        }
        i.flags = flags;
        i.cookie = std::ptr::null_mut();
        copy_str(&mut i.name, p.name);
        copy_str(&mut i.module, "");
        i.min_value = p.min as f64;
        i.max_value = p.max as f64;
        i.default_value = p.default as f64;
        true
    }
    unsafe extern "C" fn get_value(pl: *const clap_plugin, id: clap_id, value: *mut f64) -> bool {
        let w = wrapper::<P>(pl);
        if (id as usize) < P::params().len() {
            *value = w.shared.get(id as usize) as f64;
            true
        } else {
            false
        }
    }
    unsafe extern "C" fn value_to_text(
        _: *const clap_plugin,
        id: clap_id,
        value: f64,
        out: *mut c_char,
        size: u32,
    ) -> bool {
        let Some(p) = P::params().get(id as usize) else {
            return false;
        };
        if out.is_null() || size == 0 {
            return false;
        }
        let dst = std::slice::from_raw_parts_mut(out, size as usize);
        copy_str(dst, &p.format(value as f32));
        true
    }
    unsafe extern "C" fn text_to_value(
        _: *const clap_plugin,
        id: clap_id,
        text: *const c_char,
        value: *mut f64,
    ) -> bool {
        let Some(p) = P::params().get(id as usize) else {
            return false;
        };
        if text.is_null() {
            return false;
        }
        match p.parse(&CStr::from_ptr(text).to_string_lossy()) {
            Some(v) => {
                *value = v as f64;
                true
            }
            None => false,
        }
    }
    unsafe extern "C" fn flush(
        pl: *const clap_plugin,
        input: *const clap_input_events,
        output: *const clap_output_events,
    ) {
        let w = wrapper::<P>(pl);
        // Not processing: apply host changes directly, report editor changes.
        // The host may call this on the audio thread while the plugin is
        // active (CLAP allows it, REAPER does it while the plugin sleeps),
        // never at the same time as process: use the audio buffers, which
        // never allocate, and never wait for the editor's lock.
        let audio = &mut *w.audio.get();
        read_events::<P>(input, &mut audio.events);
        for &(_, idx, v) in audio.events.iter() {
            w.shared.set(idx, v);
        }
        audio.events.clear();
        write_edits(&w.shared, &mut audio.edits, output, false);
    }
}

struct StateExt<P>(PhantomData<P>);
impl<P: Plugin> StateExt<P> {
    const EXT: clap_plugin_state = clap_plugin_state {
        save: Some(Self::save),
        load: Some(Self::load),
    };
    unsafe extern "C" fn save(pl: *const clap_plugin, stream: *const clap_ostream) -> bool {
        let w = wrapper::<P>(pl);
        let text = save_state::<P>(&w.shared);
        let mut buf = text.as_bytes();
        let Some(write) = (*stream).write else {
            return false;
        };
        while !buf.is_empty() {
            let n = write(stream, buf.as_ptr() as *const c_void, buf.len() as u64);
            if n <= 0 {
                return false;
            }
            buf = &buf[n as usize..];
        }
        true
    }
    unsafe extern "C" fn load(pl: *const clap_plugin, stream: *const clap_istream) -> bool {
        let w = wrapper::<P>(pl);
        let Some(read) = (*stream).read else {
            return false;
        };
        let mut data = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = read(
                stream,
                chunk.as_mut_ptr() as *mut c_void,
                chunk.len() as u64,
            );
            if n < 0 {
                return false;
            }
            if n == 0 {
                break;
            }
            data.extend_from_slice(&chunk[..n as usize]);
            if data.len() > 1 << 20 {
                return false;
            }
        }
        if !load_state::<P>(&w.shared, &String::from_utf8_lossy(&data)) {
            return false;
        }
        // Tell the host the values changed.
        let hp = host_ext::<clap_host_params>(w.host, CLAP_EXT_PARAMS);
        if !hp.is_null() {
            if let Some(rescan) = (*hp).rescan {
                rescan(w.host, CLAP_PARAM_RESCAN_VALUES);
            }
        }
        true
    }
}

struct LatencyExt<P>(PhantomData<P>);
impl<P: Plugin> LatencyExt<P> {
    const EXT: clap_plugin_latency = clap_plugin_latency {
        get: Some(Self::get),
    };
    unsafe extern "C" fn get(pl: *const clap_plugin) -> u32 {
        let w = wrapper::<P>(pl);
        (*w.audio.get())
            .instance
            .plugin
            .as_ref()
            .map(|p| p.latency())
            .unwrap_or(0)
    }
}

struct TailExt<P>(PhantomData<P>);
impl<P: Plugin> TailExt<P> {
    const EXT: clap_sys::ext::tail::clap_plugin_tail = clap_sys::ext::tail::clap_plugin_tail {
        get: Some(Self::get),
    };
    unsafe extern "C" fn get(pl: *const clap_plugin) -> u32 {
        let w = wrapper::<P>(pl);
        (*w.audio.get())
            .instance
            .plugin
            .as_ref()
            .map(|p| p.tail_samples())
            .unwrap_or(0)
    }
}

struct RenderExt<P>(PhantomData<P>);
impl<P: Plugin> RenderExt<P> {
    const EXT: clap_plugin_render = clap_plugin_render {
        has_hard_realtime_requirement: Some(Self::hard),
        set: Some(Self::set),
    };
    unsafe extern "C" fn hard(_: *const clap_plugin) -> bool {
        false
    }
    unsafe extern "C" fn set(pl: *const clap_plugin, mode: clap_plugin_render_mode) -> bool {
        let w = wrapper::<P>(pl);
        w.offline
            .store(mode == CLAP_RENDER_OFFLINE, Ordering::Relaxed);
        true
    }
}

struct GuiExt<P>(PhantomData<P>);
impl<P: Plugin> GuiExt<P> {
    const EXT: clap_plugin_gui = clap_plugin_gui {
        is_api_supported: Some(Self::is_api_supported),
        get_preferred_api: Some(Self::get_preferred_api),
        create: Some(Self::create),
        destroy: Some(Self::destroy),
        set_scale: Some(Self::set_scale),
        get_size: Some(Self::get_size),
        can_resize: Some(Self::can_resize),
        get_resize_hints: Some(Self::get_resize_hints),
        adjust_size: Some(Self::adjust_size),
        set_size: Some(Self::set_size),
        set_parent: Some(Self::set_parent),
        set_transient: Some(Self::set_transient),
        suggest_title: Some(Self::suggest_title),
        show: Some(Self::show),
        hide: Some(Self::hide),
    };
    unsafe extern "C" fn is_api_supported(
        _: *const clap_plugin,
        api: *const c_char,
        floating: bool,
    ) -> bool {
        !floating && !api.is_null() && CStr::from_ptr(api) == CLAP_WINDOW_API_X11
    }
    unsafe extern "C" fn get_preferred_api(
        _: *const clap_plugin,
        api: *mut *const c_char,
        floating: *mut bool,
    ) -> bool {
        *api = CLAP_WINDOW_API_X11.as_ptr();
        *floating = false;
        true
    }
    unsafe extern "C" fn create(_: *const clap_plugin, api: *const c_char, floating: bool) -> bool {
        Self::is_api_supported(std::ptr::null(), api, floating)
    }
    unsafe extern "C" fn destroy(pl: *const clap_plugin) {
        let w = wrapper::<P>(pl);
        w.editor.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    unsafe extern "C" fn set_scale(_: *const clap_plugin, _scale: f64) -> bool {
        false
    }
    unsafe extern "C" fn get_size(
        pl: *const clap_plugin,
        width: *mut u32,
        height: *mut u32,
    ) -> bool {
        let w = wrapper::<P>(pl);
        let size = match w.editor.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(e) => e
                .requests
                .resize
                .lock()
                .ok()
                .and_then(|r| *r)
                .unwrap_or(e.size),
            None => preferred_size(&crate::plugin::editor_spec::<P>(), P::info().slug),
        };
        *width = size.0;
        *height = size.1;
        true
    }
    unsafe extern "C" fn can_resize(_: *const clap_plugin) -> bool {
        false
    }
    unsafe extern "C" fn get_resize_hints(
        _: *const clap_plugin,
        _h: *mut clap_gui_resize_hints,
    ) -> bool {
        false
    }
    unsafe extern "C" fn adjust_size(
        pl: *const clap_plugin,
        width: *mut u32,
        height: *mut u32,
    ) -> bool {
        Self::get_size(pl, width, height)
    }
    unsafe extern "C" fn set_size(pl: *const clap_plugin, width: u32, height: u32) -> bool {
        let (mut w, mut h) = (0, 0);
        Self::get_size(pl, &mut w, &mut h);
        w == width && h == height
    }
    unsafe extern "C" fn set_parent(pl: *const clap_plugin, window: *const clap_window) -> bool {
        let w = wrapper::<P>(pl);
        if window.is_null() || CStr::from_ptr((*window).api) != CLAP_WINDOW_API_X11 {
            return false;
        }
        let parent = (*window).specific.x11 as u32;
        let host = HostPtr(w.host);
        let hg = host_ext::<clap_host_gui>(w.host, CLAP_EXT_GUI) as usize;
        let on_resize: Option<Box<dyn Fn(u32, u32) + Send>> = if hg != 0 {
            Some(Box::new(move |width, height| {
                let hg = hg as *const clap_host_gui;
                if let Some(f) = (*hg).request_resize {
                    f(host.get(), width, height);
                }
            }))
        } else {
            None
        };
        match EditorWindow::open(
            parent,
            crate::plugin::editor_spec::<P>(),
            P::info(),
            P::params(),
            P::factory_presets(),
            w.shared.clone(),
            on_resize,
        ) {
            Ok(e) => {
                *w.editor.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                true
            }
            Err(e) => {
                eprintln!("{}: the editor could not open: {e}", P::info().name);
                false
            }
        }
    }
    unsafe extern "C" fn set_transient(_: *const clap_plugin, _w: *const clap_window) -> bool {
        false
    }
    unsafe extern "C" fn suggest_title(_: *const clap_plugin, _t: *const c_char) {}
    unsafe extern "C" fn show(_: *const clap_plugin) -> bool {
        true
    }
    unsafe extern "C" fn hide(_: *const clap_plugin) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::{ParamInfo, Unit};
    use crate::plugin::{Context, PluginInfo};
    use std::sync::atomic::AtomicU32;

    struct Words;
    static PARAMS: [ParamInfo; 1] = [ParamInfo::float(
        "gain",
        "Gain",
        "Gain",
        0.0,
        1.0,
        0.5,
        Unit::None,
    )];
    static INFO: PluginInfo = PluginInfo {
        name: "Words",
        slug: "words",
        vendor: "test",
        url: "",
        version: "0.0.0",
        description: "",
        clap_id: "test.words",
        clap_features: &[],
        vst3_cid: [0; 16],
        vst3_category: "Fx",
        lv2_uri: "",
        lv2_class: "",
    };
    impl Plugin for Words {
        fn info() -> &'static PluginInfo {
            &INFO
        }
        fn params() -> &'static [ParamInfo] {
            &PARAMS
        }
        fn factory_presets() -> &'static [&'static str] {
            &[]
        }
        fn editor() -> crate::gui::EditorSpec {
            Default::default()
        }
        fn new(_: f32, _: usize, _: Arc<Shared>) -> Self {
            Words
        }
        fn reset(&mut self) {}
        fn process(&mut self, _: &[f32], _: &Context, _: &mut [f32], _: &mut [f32]) {}
        fn data_len() -> usize {
            4
        }
    }

    /// A host that counts callback requests and mark_dirty calls.
    static CALLBACKS: AtomicU32 = AtomicU32::new(0);
    static DIRTY: AtomicU32 = AtomicU32::new(0);
    unsafe extern "C" fn request_callback(_: *const clap_host) {
        CALLBACKS.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn mark_dirty(_: *const clap_host) {
        DIRTY.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn no_op(_: *const clap_host) {}
    static HOST_STATE: clap_host_state = clap_host_state {
        mark_dirty: Some(mark_dirty),
    };
    unsafe extern "C" fn get_ext(_: *const clap_host, id: *const c_char) -> *const c_void {
        if CStr::from_ptr(id) == CLAP_EXT_STATE {
            &HOST_STATE as *const _ as *const c_void
        } else {
            std::ptr::null()
        }
    }

    #[test]
    fn editor_data_edits_mark_the_project_dirty_on_the_main_thread() {
        let host = clap_host {
            clap_version: CLAP_VERSION,
            host_data: std::ptr::null_mut(),
            name: c"mock".as_ptr(),
            vendor: c"".as_ptr(),
            url: c"".as_ptr(),
            version: c"".as_ptr(),
            get_extension: Some(get_ext),
            request_restart: Some(no_op),
            request_process: Some(no_op),
            request_callback: Some(request_callback),
        };
        unsafe {
            let id = CString::new(INFO.clap_id).unwrap();
            let p = factory_create::<Words>(std::ptr::null(), &host, id.as_ptr());
            assert!(!p.is_null());
            assert!(((*p).init.unwrap())(p));
            let w = wrapper::<Words>(p);
            let main = (*p).on_main_thread.unwrap();
            // A loaded state or the plugin itself: nothing.
            w.shared.data_set(0, 3);
            w.shared.set_data_hex("00000001");
            main(p);
            assert_eq!(CALLBACKS.load(Ordering::SeqCst), 0);
            assert_eq!(DIRTY.load(Ordering::SeqCst), 0);
            // The editor: a callback is asked for, and mark_dirty is
            // called from on_main_thread, once.
            w.shared.data_edit(2, 7);
            assert_eq!(CALLBACKS.load(Ordering::SeqCst), 1);
            assert_eq!(
                DIRTY.load(Ordering::SeqCst),
                0,
                "not from the editor thread"
            );
            main(p);
            assert_eq!(DIRTY.load(Ordering::SeqCst), 1);
            main(p);
            assert_eq!(DIRTY.load(Ordering::SeqCst), 1);
            // The audio thread (a MIDI learn): process asks for one
            // callback (take_rt_request), the main thread marks it dirty.
            w.shared.mark_dirty_rt();
            assert!(w.shared.take_rt_request());
            assert!(!w.shared.take_rt_request(), "asked once");
            main(p);
            assert_eq!(DIRTY.load(Ordering::SeqCst), 2);
            assert!(!w.shared.take_rt_request(), "taken");
            ((*p).destroy.unwrap())(p);
        }
    }
}
