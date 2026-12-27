//! A minimal CLAP host for offline tests: one library, many instances,
//! rendering whole signals with parameter and note events at exact frames.
use crate::rt;
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::audio_ports::*;
use clap_sys::ext::latency::*;
use clap_sys::ext::note_ports::*;
use clap_sys::ext::params::*;
use clap_sys::ext::render::*;
use clap_sys::ext::state::*;
use clap_sys::ext::tail::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR;
use clap_sys::host::clap_host;
use clap_sys::plugin::*;
use clap_sys::process::*;
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;
use std::ffi::{c_char, c_void, CStr, CString};

pub struct Lib {
    /// Parameters held at a value in every instance (by name), for plugins
    /// that are random by design (a console strip's unit per instance).
    pub fixes: Vec<(String, f64)>,
    pub handle: *mut c_void,
    factory: *const clap_plugin_factory,
    desc: *const clap_plugin_descriptor,
    host: Box<clap_host>,
}

unsafe extern "C" fn host_ext(_: *const clap_host, _: *const c_char) -> *const c_void {
    std::ptr::null()
}
unsafe extern "C" fn host_noop(_: *const clap_host) {}

impl Lib {
    pub fn open(path: &str) -> Lib {
        unsafe {
            let c = CString::new(path).unwrap();
            let h = libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if h.is_null() {
                panic!(
                    "dlopen {path}: {}",
                    CStr::from_ptr(libc::dlerror()).to_string_lossy()
                );
            }
            let entry = libc::dlsym(h, c"clap_entry".as_ptr()) as *const clap_plugin_entry;
            assert!(!entry.is_null(), "no clap_entry");
            assert!(((*entry).init.unwrap())(c.as_ptr()));
            let factory = ((*entry).get_factory.unwrap())(CLAP_PLUGIN_FACTORY_ID.as_ptr())
                as *const clap_plugin_factory;
            let desc = ((*factory).get_plugin_descriptor.unwrap())(factory, 0);
            let host = Box::new(clap_host {
                clap_version: CLAP_VERSION,
                host_data: std::ptr::null_mut(),
                name: c"audiogate".as_ptr(),
                vendor: c"NIRUX".as_ptr(),
                url: c"".as_ptr(),
                version: c"1".as_ptr(),
                get_extension: Some(host_ext),
                request_restart: Some(host_noop),
                request_process: Some(host_noop),
                request_callback: Some(host_noop),
            });
            Lib {
                fixes: Vec::new(),
                handle: h,
                factory,
                desc,
                host,
            }
        }
    }

    pub fn version(&self) -> String {
        unsafe {
            CStr::from_ptr((*self.desc).version)
                .to_string_lossy()
                .into_owned()
        }
    }

    /// Factory preset `i` as state text, from the test export.
    pub fn preset_state(&self, i: u32) -> Option<String> {
        unsafe {
            let f = libc::dlsym(self.handle, c"niruaudio_preset_state".as_ptr());
            if f.is_null() {
                return None;
            }
            let f: extern "C" fn(u32) -> *const c_char = std::mem::transmute(f);
            let p = f(i);
            (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
        }
    }

    pub fn instance(&self) -> Inst {
        unsafe {
            let p = ((*self.factory).create_plugin.unwrap())(
                self.factory,
                &*self.host,
                (*self.desc).id,
            );
            assert!(!p.is_null(), "create_plugin");
            assert!(((*p).init.unwrap())(p), "init");
            let ext = |id: &CStr| ((*p).get_extension.unwrap())(p, id.as_ptr());
            let params = ext(CLAP_EXT_PARAMS) as *const clap_plugin_params;
            let state = ext(CLAP_EXT_STATE) as *const clap_plugin_state;
            let latency = ext(CLAP_EXT_LATENCY) as *const clap_plugin_latency;
            let tail = ext(CLAP_EXT_TAIL) as *const clap_plugin_tail;
            let render = ext(CLAP_EXT_RENDER) as *const clap_plugin_render;
            let ap = ext(CLAP_EXT_AUDIO_PORTS) as *const clap_plugin_audio_ports;
            let np = ext(CLAP_EXT_NOTE_PORTS) as *const clap_plugin_note_ports;
            let n_ins = ((*ap).count.unwrap())(p, true) as usize;
            let n_outs = ((*ap).count.unwrap())(p, false) as usize;
            let instrument = !np.is_null() && ((*np).count.unwrap())(p, true) > 0;
            let mut infos = Vec::new();
            for k in 0..((*params).count.unwrap())(p) {
                let mut i: clap_param_info = std::mem::zeroed();
                ((*params).get_info.unwrap())(p, k, &mut i);
                infos.push(Param {
                    id: i.id,
                    name: CStr::from_ptr(i.name.as_ptr())
                        .to_string_lossy()
                        .into_owned(),
                    min: i.min_value,
                    max: i.max_value,
                    default: i.default_value,
                    stepped: i.flags & CLAP_PARAM_IS_STEPPED != 0,
                    automatable: i.flags & CLAP_PARAM_IS_AUTOMATABLE != 0,
                });
            }
            let fixes = self
                .fixes
                .iter()
                .filter_map(|(n, v)| infos.iter().find(|p| &p.name == n).map(|p| (p.id, *v)))
                .collect();
            let inst = Inst {
                fixes,
                p,
                params,
                state,
                latency,
                tail,
                render,
                offline: std::cell::Cell::new(false),
                n_ins,
                n_outs,
                instrument,
                infos,
                active: false,
                sr: 48000.0,
            };
            inst.set(&inst.fixes.clone());
            inst
        }
    }
}

#[derive(Clone, Debug)]
pub struct Param {
    pub id: u32,
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub stepped: bool,
    pub automatable: bool,
}

impl Param {
    pub fn at(&self, norm: f64) -> f64 {
        let v = self.min + (self.max - self.min) * norm.clamp(0.0, 1.0);
        if self.stepped {
            v.round()
        } else {
            v
        }
    }
    pub fn steps(&self) -> usize {
        if self.stepped {
            (self.max - self.min).round().max(0.0) as usize
        } else {
            0
        }
    }
}

pub struct Inst {
    fixes: Vec<(u32, f64)>,
    p: *const clap_plugin,
    params: *const clap_plugin_params,
    state: *const clap_plugin_state,
    latency: *const clap_plugin_latency,
    tail: *const clap_plugin_tail,
    /// CLAP `render` (null when the plugin has none).
    render: *const clap_plugin_render,
    /// Told to render offline (and it agreed): its renders are not part
    /// of the real-time check (offline a plugin may wait or build on the
    /// audio thread; a bounce has no deadline).
    offline: std::cell::Cell<bool>,
    pub n_ins: usize,
    pub n_outs: usize,
    pub instrument: bool,
    pub infos: Vec<Param>,
    active: bool,
    pub sr: f64,
}

/// One event at an absolute frame.
#[derive(Clone, Copy, Debug)]
pub enum Ev {
    Param(u32, f64),
    NoteOn(i16, f64),
    NoteOff(i16),
    Midi([u8; 3]),
}

pub struct Job<'a> {
    pub in_l: &'a [f32],
    pub in_r: &'a [f32],
    /// Sorted by frame.
    pub events: &'a [(usize, Ev)],
    /// Block sizes, cycled.
    pub blocks: &'a [usize],
    /// The host's transport is stopped (else it plays at 120 BPM).
    pub stopped: bool,
}

#[derive(Default)]
pub struct Out {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// Peak of the extra outputs, and whether they stayed finite.
    pub aux_peak: f32,
    pub aux_finite: bool,
    /// Thread CPU seconds spent in process.
    pub cpu: f64,
    /// CPU seconds per block, for the slow-block check.
    pub block_cpu: Vec<(usize, f64)>,
}

#[repr(C)]
union EvStore {
    header: clap_event_header,
    param: clap_event_param_value,
    note: clap_event_note,
    midi: clap_event_midi,
}

struct List(Vec<EvStore>);

unsafe extern "C" fn in_size(l: *const clap_input_events) -> u32 {
    (*((*l).ctx as *const List)).0.len() as u32
}
unsafe extern "C" fn in_get(l: *const clap_input_events, i: u32) -> *const clap_event_header {
    let list = &*((*l).ctx as *const List);
    &list.0[i as usize].header
}
unsafe extern "C" fn out_push(_: *const clap_output_events, _: *const clap_event_header) -> bool {
    true
}

fn header<T>(time: u32, type_: u16) -> clap_event_header {
    clap_event_header {
        size: std::mem::size_of::<T>() as u32,
        time,
        space_id: CLAP_CORE_EVENT_SPACE_ID,
        type_,
        flags: 0,
    }
}

fn store(time: u32, ev: Ev) -> EvStore {
    match ev {
        Ev::Param(id, value) => EvStore {
            param: clap_event_param_value {
                header: header::<clap_event_param_value>(time, CLAP_EVENT_PARAM_VALUE),
                param_id: id,
                cookie: std::ptr::null_mut(),
                note_id: -1,
                port_index: -1,
                channel: -1,
                key: -1,
                value,
            },
        },
        Ev::NoteOn(key, velocity) => EvStore {
            note: clap_event_note {
                header: header::<clap_event_note>(time, CLAP_EVENT_NOTE_ON),
                note_id: -1,
                port_index: 0,
                channel: 0,
                key,
                velocity,
            },
        },
        Ev::NoteOff(key) => EvStore {
            note: clap_event_note {
                header: header::<clap_event_note>(time, CLAP_EVENT_NOTE_OFF),
                note_id: -1,
                port_index: 0,
                channel: 0,
                key,
                velocity: 0.0,
            },
        },
        Ev::Midi(data) => EvStore {
            midi: clap_event_midi {
                header: header::<clap_event_midi>(time, CLAP_EVENT_MIDI),
                port_index: 0,
                data,
            },
        },
    }
}

fn thread_cpu() -> f64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
}

pub struct ByteStream {
    pub data: Vec<u8>,
    pub pos: usize,
}

unsafe extern "C" fn os_write(s: *const clap_ostream, buf: *const c_void, n: u64) -> i64 {
    let st = &mut *((*s).ctx as *mut ByteStream);
    st.data
        .extend_from_slice(std::slice::from_raw_parts(buf as *const u8, n as usize));
    n as i64
}
unsafe extern "C" fn is_read(s: *const clap_istream, buf: *mut c_void, n: u64) -> i64 {
    let st = &mut *((*s).ctx as *mut ByteStream);
    // A stingy host: at most 1000 bytes per call.
    let k = (st.data.len() - st.pos).min(n as usize).min(1000);
    std::ptr::copy_nonoverlapping(st.data.as_ptr().add(st.pos), buf as *mut u8, k);
    st.pos += k;
    k as i64
}

impl Inst {
    pub fn activate(&mut self, sr: f64, max: usize) {
        self.deactivate();
        unsafe {
            assert!(
                ((*self.p).activate.unwrap())(self.p, sr, 1, max as u32),
                "activate"
            );
            assert!(
                ((*self.p).start_processing.unwrap())(self.p),
                "start_processing"
            );
        }
        self.active = true;
        self.sr = sr;
    }

    /// Tell the plugin it renders offline (CLAP `render`, as a host
    /// bouncing a project does) or in real time again. Plugins that build
    /// what they play on a thread of their own (impulse responses,
    /// samples, models) wait for it offline, so two renders are the same
    /// bit for bit whatever the load on the machine. False when the
    /// plugin has no `render` extension or refuses the mode. Offline
    /// renders are left out of the real-time check.
    pub fn set_offline(&self, on: bool) -> bool {
        if self.render.is_null() {
            return false;
        }
        let mode = if on {
            CLAP_RENDER_OFFLINE
        } else {
            CLAP_RENDER_REALTIME
        };
        let ok = unsafe {
            match (*self.render).set {
                Some(f) => f(self.p, mode),
                None => false,
            }
        };
        self.offline.set(on && ok);
        ok
    }

    pub fn deactivate(&mut self) {
        if self.active {
            unsafe {
                ((*self.p).stop_processing.unwrap())(self.p);
                ((*self.p).deactivate.unwrap())(self.p);
            }
            self.active = false;
        }
    }

    pub fn latency(&self) -> u32 {
        if self.latency.is_null() {
            0
        } else {
            unsafe { ((*self.latency).get.unwrap())(self.p) }
        }
    }

    /// The tail the plugin declares now, in samples (0 without the
    /// extension; `u32::MAX` means an infinite tail).
    pub fn tail(&self) -> u32 {
        if self.tail.is_null() {
            0
        } else {
            unsafe { ((*self.tail).get.unwrap())(self.p) }
        }
    }

    pub fn value(&self, id: u32) -> f64 {
        let mut v = 0.0;
        unsafe { ((*self.params).get_value.unwrap())(self.p, id, &mut v) };
        v
    }

    /// Set values outside processing (params.flush).
    pub fn set(&self, values: &[(u32, f64)]) {
        let list = List(
            values
                .iter()
                .map(|&(id, v)| store(0, Ev::Param(id, v)))
                .collect(),
        );
        let input = clap_input_events {
            ctx: &list as *const List as *mut c_void,
            size: Some(in_size),
            get: Some(in_get),
        };
        let output = clap_output_events {
            ctx: std::ptr::null_mut(),
            try_push: Some(out_push),
        };
        unsafe { ((*self.params).flush.unwrap())(self.p, &input, &output) };
    }

    pub fn defaults(&self) {
        let v: Vec<(u32, f64)> = self.infos.iter().map(|p| (p.id, p.default)).collect();
        self.set(&v);
    }

    pub fn save(&self) -> Vec<u8> {
        let mut st = ByteStream {
            data: Vec::new(),
            pos: 0,
        };
        let os = clap_ostream {
            ctx: &mut st as *mut ByteStream as *mut c_void,
            write: Some(os_write),
        };
        unsafe { assert!(((*self.state).save.unwrap())(self.p, &os), "state save") };
        st.data
    }

    pub fn load(&self, data: &[u8]) -> bool {
        let mut st = ByteStream {
            data: data.to_vec(),
            pos: 0,
        };
        let is = clap_istream {
            ctx: &mut st as *mut ByteStream as *mut c_void,
            read: Some(is_read),
        };
        unsafe { ((*self.state).load.unwrap())(self.p, &is) }
    }

    /// Load a factory preset, then hold the fixed parameters again.
    pub fn load_preset(&self, data: &[u8]) -> bool {
        let ok = self.load(data);
        if ok && !self.fixes.is_empty() {
            self.set(&self.fixes.clone());
        }
        ok
    }

    /// Render a job; the plugin must be active with a max block at least
    /// the largest block of the job.
    pub fn render(&self, job: &Job) -> Out {
        let n = job.in_l.len();
        let mut out = Out {
            l: vec![0.0; n],
            r: vec![0.0; n],
            aux_finite: true,
            ..Default::default()
        };
        let maxb = job.blocks.iter().copied().max().unwrap_or(1).max(1);
        let mut bin_l = vec![0.0f32; maxb];
        let mut bin_r = vec![0.0f32; maxb];
        let mut bout_l = vec![0.0f32; maxb];
        let mut bout_r = vec![0.0f32; maxb];
        let mut aux: Vec<Vec<f32>> = (0..self.n_outs.saturating_sub(1) * 2)
            .map(|_| vec![0.0f32; maxb])
            .collect();
        let mut list = List(Vec::with_capacity(4096));
        let mut ev = 0;
        let mut pos = 0;
        let mut bi = 0;
        let tempo = 120.0;
        while pos < n {
            let len = job.blocks[bi % job.blocks.len()].min(n - pos).max(1);
            bi += 1;
            bin_l[..len].copy_from_slice(&job.in_l[pos..pos + len]);
            bin_r[..len].copy_from_slice(&job.in_r[pos..pos + len]);
            list.0.clear();
            while ev < job.events.len() && job.events[ev].0 < pos + len {
                let (at, e) = job.events[ev];
                list.0.push(store(at.saturating_sub(pos) as u32, e));
                ev += 1;
            }
            let mut ip = [bin_l.as_mut_ptr(), bin_r.as_mut_ptr()];
            let mut op = [bout_l.as_mut_ptr(), bout_r.as_mut_ptr()];
            let mut aux_ptrs: Vec<*mut f32> = aux.iter_mut().map(|v| v.as_mut_ptr()).collect();
            let inbs: Vec<clap_audio_buffer> = (0..self.n_ins)
                .map(|_| clap_audio_buffer {
                    data32: ip.as_mut_ptr(),
                    data64: std::ptr::null_mut(),
                    channel_count: 2,
                    latency: 0,
                    constant_mask: 0,
                })
                .collect();
            let mut outbs = vec![clap_audio_buffer {
                data32: op.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: 2,
                latency: 0,
                constant_mask: 0,
            }];
            for k in 0..self.n_outs.saturating_sub(1) {
                outbs.push(clap_audio_buffer {
                    data32: unsafe { aux_ptrs.as_mut_ptr().add(k * 2) },
                    data64: std::ptr::null_mut(),
                    channel_count: 2,
                    latency: 0,
                    constant_mask: 0,
                });
            }
            let mut tr: clap_event_transport = unsafe { std::mem::zeroed() };
            tr.header = header::<clap_event_transport>(0, CLAP_EVENT_TRANSPORT);
            tr.flags = CLAP_TRANSPORT_HAS_TEMPO
                | CLAP_TRANSPORT_HAS_BEATS_TIMELINE
                | CLAP_TRANSPORT_HAS_SECONDS_TIMELINE
                | CLAP_TRANSPORT_HAS_TIME_SIGNATURE;
            if !job.stopped {
                tr.flags |= CLAP_TRANSPORT_IS_PLAYING;
            }
            let beats = pos as f64 / self.sr * tempo / 60.0;
            tr.song_pos_beats = (beats * CLAP_BEATTIME_FACTOR as f64) as i64;
            tr.tempo = tempo;
            tr.tsig_num = 4;
            tr.tsig_denom = 4;
            let input = clap_input_events {
                ctx: &list as *const List as *mut c_void,
                size: Some(in_size),
                get: Some(in_get),
            };
            let output = clap_output_events {
                ctx: std::ptr::null_mut(),
                try_push: Some(out_push),
            };
            let pr = clap_process {
                steady_time: pos as i64,
                frames_count: len as u32,
                transport: &tr,
                audio_inputs: if self.n_ins > 0 {
                    inbs.as_ptr()
                } else {
                    std::ptr::null()
                },
                audio_outputs: outbs.as_mut_ptr(),
                audio_inputs_count: self.n_ins as u32,
                audio_outputs_count: self.n_outs as u32,
                in_events: &input,
                out_events: &output,
            };
            let t0 = thread_cpu();
            let watched = !self.offline.get();
            if watched {
                rt::enter();
            }
            unsafe { ((*self.p).process.unwrap())(self.p, &pr) };
            if watched {
                rt::leave();
            }
            let dt = thread_cpu() - t0;
            out.cpu += dt;
            out.block_cpu.push((len, dt));
            out.l[pos..pos + len].copy_from_slice(&bout_l[..len]);
            out.r[pos..pos + len].copy_from_slice(&bout_r[..len]);
            for a in &aux {
                for &v in &a[..len] {
                    if !v.is_finite() {
                        out.aux_finite = false;
                    } else {
                        out.aux_peak = out.aux_peak.max(v.abs());
                    }
                }
            }
            pos += len;
        }
        out
    }
}

impl Drop for Inst {
    fn drop(&mut self) {
        self.deactivate();
        unsafe { ((*self.p).destroy.unwrap())(self.p) }
    }
}
