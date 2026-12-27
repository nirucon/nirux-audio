//! Hosting a VST3 plugin inside the helper.
use super::runloop::{self, Callback};
use super::window::{EditorWindow, WinEvent};
use super::{cstr, HostFlags, Plugin, Processor};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use vst3::Steinberg::Linux::*;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper, Interface};

fn tuid_hex(t: &TUID) -> String {
    t.iter().map(|b| format!("{:02X}", *b as u8)).collect()
}

fn parse_tuid(s: &str) -> Option<TUID> {
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    let mut t: TUID = [0; 16];
    for (i, slot) in t.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()? as c_char;
    }
    Some(t)
}

fn arr_str(a: &[c_char]) -> String {
    let bytes: Vec<u8> = a
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

// ------------------------------------------------------------------- stream

pub struct MemStream {
    data: RefCell<Vec<u8>>,
    pos: Cell<usize>,
}

impl MemStream {
    pub fn new(data: Vec<u8>) -> ComWrapper<MemStream> {
        ComWrapper::new(MemStream {
            data: RefCell::new(data),
            pos: Cell::new(0),
        })
    }
}

impl Class for MemStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemStream {
    unsafe fn read(&self, buf: *mut c_void, n: int32, read: *mut int32) -> tresult {
        let d = self.data.borrow();
        let pos = self.pos.get().min(d.len());
        let k = (d.len() - pos).min(n.max(0) as usize);
        if k > 0 {
            std::ptr::copy_nonoverlapping(d.as_ptr().add(pos), buf as *mut u8, k);
        }
        self.pos.set(pos + k);
        if !read.is_null() {
            *read = k as int32;
        }
        kResultOk
    }
    unsafe fn write(&self, buf: *mut c_void, n: int32, written: *mut int32) -> tresult {
        let n = n.max(0) as usize;
        let mut d = self.data.borrow_mut();
        let pos = self.pos.get();
        if d.len() < pos + n {
            d.resize(pos + n, 0);
        }
        if n > 0 {
            std::ptr::copy_nonoverlapping(buf as *const u8, d.as_mut_ptr().add(pos), n);
        }
        self.pos.set(pos + n);
        if !written.is_null() {
            *written = n as int32;
        }
        kResultOk
    }
    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        use IBStream_::IStreamSeekMode_::*;
        let len = self.data.borrow().len() as i64;
        let base = match mode {
            m if m == kIBSeekSet as int32 => 0,
            m if m == kIBSeekCur as int32 => self.pos.get() as i64,
            m if m == kIBSeekEnd as int32 => len,
            _ => return kInvalidArgument,
        };
        let p = (base + pos).max(0);
        self.pos.set(p as usize);
        if !result.is_null() {
            *result = p;
        }
        kResultOk
    }
    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if !pos.is_null() {
            *pos = self.pos.get() as int64;
        }
        kResultOk
    }
}

fn stream_ptr(s: &ComWrapper<MemStream>) -> *mut IBStream {
    s.as_com_ref::<IBStream>().expect("IBStream").as_ptr()
}

// --------------------------------------------------- host context, messages

enum Attr {
    Int(i64),
    Float(f64),
    Str(Vec<TChar>),
    Bin(Vec<u8>),
}

struct AttrList(RefCell<HashMap<String, Attr>>);

impl Class for AttrList {
    type Interfaces = (IAttributeList,);
}

unsafe fn key(id: IAttributeList_::AttrID) -> Option<String> {
    if id.is_null() {
        None
    } else {
        Some(cstr(id))
    }
}

impl IAttributeListTrait for AttrList {
    unsafe fn setInt(&self, id: IAttributeList_::AttrID, v: int64) -> tresult {
        let Some(k) = key(id) else {
            return kInvalidArgument;
        };
        self.0.borrow_mut().insert(k, Attr::Int(v));
        kResultOk
    }
    unsafe fn getInt(&self, id: IAttributeList_::AttrID, v: *mut int64) -> tresult {
        match key(id).and_then(|k| match self.0.borrow().get(&k) {
            Some(Attr::Int(x)) => Some(*x),
            _ => None,
        }) {
            Some(x) if !v.is_null() => {
                *v = x;
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn setFloat(&self, id: IAttributeList_::AttrID, v: f64) -> tresult {
        let Some(k) = key(id) else {
            return kInvalidArgument;
        };
        self.0.borrow_mut().insert(k, Attr::Float(v));
        kResultOk
    }
    unsafe fn getFloat(&self, id: IAttributeList_::AttrID, v: *mut f64) -> tresult {
        match key(id).and_then(|k| match self.0.borrow().get(&k) {
            Some(Attr::Float(x)) => Some(*x),
            _ => None,
        }) {
            Some(x) if !v.is_null() => {
                *v = x;
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn setString(&self, id: IAttributeList_::AttrID, s: *const TChar) -> tresult {
        let Some(k) = key(id) else {
            return kInvalidArgument;
        };
        let mut v = Vec::new();
        if !s.is_null() {
            let mut i = 0;
            while *s.add(i) != 0 && i < 1 << 20 {
                v.push(*s.add(i));
                i += 1;
            }
        }
        self.0.borrow_mut().insert(k, Attr::Str(v));
        kResultOk
    }
    unsafe fn getString(
        &self,
        id: IAttributeList_::AttrID,
        s: *mut TChar,
        bytes: uint32,
    ) -> tresult {
        let Some(k) = key(id) else {
            return kInvalidArgument;
        };
        let map = self.0.borrow();
        let Some(Attr::Str(v)) = map.get(&k) else {
            return kResultFalse;
        };
        let cap = bytes as usize / std::mem::size_of::<TChar>();
        if cap == 0 || s.is_null() {
            return kResultFalse;
        }
        let n = v.len().min(cap - 1);
        std::ptr::copy_nonoverlapping(v.as_ptr(), s, n);
        *s.add(n) = 0;
        kResultOk
    }
    unsafe fn setBinary(
        &self,
        id: IAttributeList_::AttrID,
        data: *const c_void,
        n: uint32,
    ) -> tresult {
        let Some(k) = key(id) else {
            return kInvalidArgument;
        };
        let v = if data.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(data as *const u8, n as usize).to_vec()
        };
        self.0.borrow_mut().insert(k, Attr::Bin(v));
        kResultOk
    }
    unsafe fn getBinary(
        &self,
        id: IAttributeList_::AttrID,
        data: *mut *const c_void,
        n: *mut uint32,
    ) -> tresult {
        let Some(k) = key(id) else {
            return kInvalidArgument;
        };
        let map = self.0.borrow();
        let Some(Attr::Bin(v)) = map.get(&k) else {
            return kResultFalse;
        };
        if data.is_null() || n.is_null() {
            return kInvalidArgument;
        }
        // The bytes live as long as the list (the plugin's contract).
        *data = v.as_ptr() as *const c_void;
        *n = v.len() as uint32;
        kResultOk
    }
}

struct Message {
    id: RefCell<Vec<u8>>,
    attrs: ComWrapper<AttrList>,
}

impl Class for Message {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for Message {
    unsafe fn getMessageID(&self) -> FIDString {
        self.id.borrow().as_ptr() as FIDString
    }
    unsafe fn setMessageID(&self, id: FIDString) {
        let mut v = if id.is_null() {
            Vec::new()
        } else {
            CStr::from_ptr(id).to_bytes().to_vec()
        };
        v.push(0);
        *self.id.borrow_mut() = v;
    }
    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        self.attrs
            .as_com_ref::<IAttributeList>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut())
    }
}

pub struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return kInvalidArgument;
        }
        let n = &mut *name;
        for (d, u) in n.iter_mut().zip("NIRUMASTERLAB".encode_utf16().chain([0])) {
            *d = u as TChar;
        }
        kResultOk
    }
    unsafe fn createInstance(
        &self,
        cid: *mut TUID,
        iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        if obj.is_null() || cid.is_null() || iid.is_null() {
            return kInvalidArgument;
        }
        *obj = std::ptr::null_mut();
        let want =
            |a: *mut TUID, b: &[u8; 16]| (*a).iter().zip(b.iter()).all(|(x, y)| *x as u8 == *y);
        if want(cid, &IMessage::IID) && want(iid, &IMessage::IID) {
            let m = ComWrapper::new(Message {
                id: RefCell::new(vec![0]),
                attrs: ComWrapper::new(AttrList(RefCell::new(HashMap::new()))),
            });
            if let Some(p) = m.to_com_ptr::<IMessage>() {
                *obj = p.into_raw() as *mut c_void;
                return kResultOk;
            }
        }
        if want(cid, &IAttributeList::IID) && want(iid, &IAttributeList::IID) {
            let a = ComWrapper::new(AttrList(RefCell::new(HashMap::new())));
            if let Some(p) = a.to_com_ptr::<IAttributeList>() {
                *obj = p.into_raw() as *mut c_void;
                return kResultOk;
            }
        }
        kResultFalse
    }
}

// ------------------------------------------------- edits to the audio thread

/// Parameter edits from the editor (any non-realtime thread) to the audio
/// thread: a bounded ring; the producer side takes a lock, the audio side
/// never does.
pub struct EditQueue {
    ids: Box<[AtomicU32]>,
    values: Box<[AtomicU64]>,
    head: AtomicUsize,
    tail: AtomicUsize,
    producer: Mutex<()>,
}

impl EditQueue {
    pub fn new(cap: usize) -> EditQueue {
        EditQueue {
            ids: (0..cap).map(|_| AtomicU32::new(0)).collect(),
            values: (0..cap).map(|_| AtomicU64::new(0)).collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            producer: Mutex::new(()),
        }
    }
    pub fn push(&self, id: u32, v: f64) -> bool {
        let _g = self.producer.lock().unwrap_or_else(|e| e.into_inner());
        let cap = self.ids.len();
        let h = self.head.load(Ordering::Relaxed);
        if h.wrapping_sub(self.tail.load(Ordering::Acquire)) >= cap {
            return false;
        }
        self.ids[h % cap].store(id, Ordering::Relaxed);
        self.values[h % cap].store(v.to_bits(), Ordering::Relaxed);
        self.head.store(h.wrapping_add(1), Ordering::Release);
        true
    }
    /// Audio thread only.
    pub fn pop(&self) -> Option<(u32, f64)> {
        let cap = self.ids.len();
        let t = self.tail.load(Ordering::Relaxed);
        if t == self.head.load(Ordering::Acquire) {
            return None;
        }
        let id = self.ids[t % cap].load(Ordering::Relaxed);
        let v = f64::from_bits(self.values[t % cap].load(Ordering::Relaxed));
        self.tail.store(t.wrapping_add(1), Ordering::Release);
        Some((id, v))
    }
}

struct Handler {
    flags: Arc<HostFlags>,
    edits: Arc<EditQueue>,
}

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn performEdit(&self, id: ParamID, v: ParamValue) -> tresult {
        self.edits.push(id, v);
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        use RestartFlags_::*;
        let f = flags as u32;
        if f & (kLatencyChanged | kIoChanged | kReloadComponent) as u32 != 0 {
            self.flags.restart.store(true, Ordering::Release);
            self.flags.wake();
        }
        kResultOk
    }
}

// ----------------------------------------------------- frame and run loop

struct Frame {
    editor: Rc<RefCell<Option<EditorWindow>>>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame, IRunLoop);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        if size.is_null() {
            return kInvalidArgument;
        }
        let r = *size;
        let (w, h) = (
            (r.right - r.left).max(1) as u32,
            (r.bottom - r.top).max(1) as u32,
        );
        if let Ok(mut e) = self.editor.try_borrow_mut() {
            if let Some(win) = e.as_mut() {
                win.resize(w, h);
            }
        }
        if let Some(v) = ComRef::from_raw(view) {
            let mut rect = r;
            v.onSize(&mut rect);
        }
        kResultTrue
    }
}

impl IRunLoopTrait for Frame {
    unsafe fn registerEventHandler(&self, h: *mut IEventHandler, fd: FileDescriptor) -> tresult {
        match ComRef::from_raw(h) {
            Some(r) => {
                runloop::add_fd(fd, libc::POLLIN, Callback::Vst3Fd(r.to_com_ptr()));
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
    unsafe fn unregisterEventHandler(&self, h: *mut IEventHandler) -> tresult {
        if runloop::remove_fd(-1, h as usize) {
            kResultOk
        } else {
            kResultFalse
        }
    }
    unsafe fn registerTimer(&self, h: *mut ITimerHandler, ms: TimerInterval) -> tresult {
        match ComRef::from_raw(h) {
            Some(r) => {
                let p = r.to_com_ptr();
                runloop::add_timer(ms, move |_| Callback::Vst3Timer(p));
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
    unsafe fn unregisterTimer(&self, h: *mut ITimerHandler) -> tresult {
        if runloop::remove_timers_of(h as usize) {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

// ------------------------------------------------------------------- plugin

/// The library's factory (the library is never unloaded).
unsafe fn open(path: &std::path::Path) -> Result<ComPtr<IPluginFactory>, String> {
    let bin = crate::scan::vst3_binary(path);
    let lib = super::dlopen(&bin.to_string_lossy())?;
    let entry = libc::dlsym(lib, c"ModuleEntry".as_ptr());
    if !entry.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> bool = std::mem::transmute(entry);
        if !f(lib) {
            return Err("the plugin's ModuleEntry failed".into());
        }
    }
    let get = libc::dlsym(lib, c"GetPluginFactory".as_ptr());
    if get.is_null() {
        return Err("not a VST3 plugin (no GetPluginFactory)".into());
    }
    let get: unsafe extern "system" fn() -> *mut IPluginFactory = std::mem::transmute(get);
    ComPtr::from_raw(get()).ok_or_else(|| "no plugin factory".to_string())
}

const AUDIO_CLASS: &str = "Audio Module Class";

/// (class id, name, vendor, version, sub categories) of every audio class.
unsafe fn classes(f: &ComPtr<IPluginFactory>) -> Vec<(TUID, String, String, String, String)> {
    let mut fi: PFactoryInfo = std::mem::zeroed();
    let fvendor = if f.getFactoryInfo(&mut fi) == kResultOk {
        arr_str(&fi.vendor)
    } else {
        String::new()
    };
    let f2 = f.cast::<IPluginFactory2>();
    let mut out = Vec::new();
    for i in 0..f.countClasses() {
        let mut info: PClassInfo = std::mem::zeroed();
        if f.getClassInfo(i, &mut info) != kResultOk || arr_str(&info.category) != AUDIO_CLASS {
            continue;
        }
        let mut vendor = fvendor.clone();
        let mut version = String::new();
        let mut subs = String::new();
        let mut name = arr_str(&info.name);
        if let Some(f2) = &f2 {
            let mut i2: PClassInfo2 = std::mem::zeroed();
            if f2.getClassInfo2(i, &mut i2) == kResultOk {
                if !arr_str(&i2.vendor).is_empty() {
                    vendor = arr_str(&i2.vendor);
                }
                version = arr_str(&i2.version);
                subs = arr_str(&i2.subCategories);
                if !arr_str(&i2.name).is_empty() {
                    name = arr_str(&i2.name);
                }
            }
        }
        out.push((info.cid, name, vendor, version, subs));
    }
    out
}

fn host_unknown(h: &ComWrapper<HostApp>) -> *mut FUnknown {
    h.as_com_ref::<IHostApplication>()
        .map(|r| r.as_ptr() as *mut FUnknown)
        .unwrap_or(std::ptr::null_mut())
}

pub struct Vst3Plugin {
    host: ComWrapper<HostApp>,
    comp: ComPtr<IComponent>,
    proc_: ComPtr<IAudioProcessor>,
    ctrl: Option<ComPtr<IEditController>>,
    separate: bool,
    points: Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>,
    _handler: ComWrapper<Handler>,
    flags: Arc<HostFlags>,
    edits: Arc<EditQueue>,
    name: String,
    ins: Vec<u32>,
    outs: Vec<u32>,
    rate: f64,
    max_block: u32,
    active: bool,
    taken: bool,
    /// Set up for offline processing (`kOffline`), shared with the
    /// processor for its `ProcessData`.
    offline: Arc<AtomicBool>,
    view: Option<ComPtr<IPlugView>>,
    frame: Option<ComWrapper<Frame>>,
    editor: Rc<RefCell<Option<EditorWindow>>>,
}

/// (class id, name, vendor, version, sub categories) and whether it has an
/// X11 editor.
pub type Described = ((String, String, String, String, String), bool);

/// Every effect class in a VST3 bundle: ((id, name, vendor, version,
/// sub categories), has an X11 editor). Scan helper only.
pub unsafe fn describe(path: &std::path::Path) -> Result<Vec<Described>, String> {
    let f = open(path)?;
    let host = ComWrapper::new(HostApp);
    if let Some(f3) = f.cast::<IPluginFactory3>() {
        f3.setHostContext(host_unknown(&host));
    }
    let mut out = Vec::new();
    for (cid, name, vendor, version, subs) in classes(&f) {
        if subs.split('|').any(|s| s == "Instrument") && !subs.split('|').any(|s| s == "Fx") {
            continue;
        }
        let id = tuid_hex(&cid);
        let flags = HostFlags::new();
        let gui = match Vst3Plugin::create(&f, &cid, flags, host.clone()) {
            Ok(p) => {
                if p.ins.first().is_none_or(|c| *c == 0) {
                    continue;
                }
                p.probe_gui()
            }
            Err(_) => false,
        };
        out.push(((id, name, vendor, version, subs), gui));
    }
    Ok(out)
}

pub unsafe fn load(
    path: &std::path::Path,
    id: &str,
    rate: f64,
    max_block: u32,
    flags: Arc<HostFlags>,
) -> Result<Vst3Plugin, String> {
    let f = open(path)?;
    let host = ComWrapper::new(HostApp);
    if let Some(f3) = f.cast::<IPluginFactory3>() {
        f3.setHostContext(host_unknown(&host));
    }
    let list = classes(&f);
    let cid = if id.is_empty() {
        list.first().map(|c| c.0)
    } else {
        let want = parse_tuid(id).ok_or("a bad VST3 class id")?;
        list.iter().map(|c| c.0).find(|c| *c == want)
    }
    .ok_or_else(|| format!("no audio class {id} in the bundle"))?;
    let name = list
        .iter()
        .find(|c| c.0 == cid)
        .map(|c| c.1.clone())
        .unwrap_or_default();
    let mut p = Vst3Plugin::create(&f, &cid, flags, host)?;
    p.name = name;
    p.rate = rate;
    p.max_block = max_block;
    p.setup_buses();
    p.activate()?;
    Ok(p)
}

fn count_channels(arr: SpeakerArrangement) -> u32 {
    arr.count_ones()
}

impl Vst3Plugin {
    unsafe fn create(
        f: &ComPtr<IPluginFactory>,
        cid: &TUID,
        flags: Arc<HostFlags>,
        host: ComWrapper<HostApp>,
    ) -> Result<Vst3Plugin, String> {
        let mut obj: *mut c_void = std::ptr::null_mut();
        if f.createInstance(
            cid.as_ptr(),
            IComponent::IID.as_ptr() as FIDString,
            &mut obj,
        ) != kResultOk
        {
            return Err("the factory did not create the component".into());
        }
        let comp = ComPtr::from_raw(obj as *mut IComponent).ok_or("no component")?;
        if comp.initialize(host_unknown(&host)) != kResultOk {
            return Err("the component's initialize failed".into());
        }
        let proc_ = comp
            .cast::<IAudioProcessor>()
            .ok_or("the component is not an audio processor")?;
        let (ctrl, separate) = match comp.cast::<IEditController>() {
            Some(c) => (Some(c), false),
            None => {
                let mut ccid: TUID = [0; 16];
                let mut ctrl = None;
                if comp.getControllerClassId(&mut ccid) == kResultOk && ccid != [0; 16] {
                    let mut o: *mut c_void = std::ptr::null_mut();
                    if f.createInstance(
                        ccid.as_ptr(),
                        IEditController::IID.as_ptr() as FIDString,
                        &mut o,
                    ) == kResultOk
                    {
                        if let Some(c) = ComPtr::from_raw(o as *mut IEditController) {
                            if c.initialize(host_unknown(&host)) == kResultOk {
                                ctrl = Some(c);
                            }
                        }
                    }
                }
                (ctrl, true)
            }
        };
        let edits = Arc::new(EditQueue::new(1024));
        let handler = ComWrapper::new(Handler {
            flags: flags.clone(),
            edits: edits.clone(),
        });
        let mut points = None;
        if let Some(c) = &ctrl {
            if let Some(hp) = handler.as_com_ref::<IComponentHandler>() {
                c.setComponentHandler(hp.as_ptr());
            }
            if separate {
                if let (Some(a), Some(b)) = (
                    comp.cast::<IConnectionPoint>(),
                    c.cast::<IConnectionPoint>(),
                ) {
                    a.connect(b.as_ptr());
                    b.connect(a.as_ptr());
                    points = Some((a, b));
                }
                // The controller starts from the component's state.
                let s = MemStream::new(Vec::new());
                if comp.getState(stream_ptr(&s)) == kResultOk {
                    s.pos.set(0);
                    c.setComponentState(stream_ptr(&s));
                }
            }
        }
        let mut me = Vst3Plugin {
            host,
            comp,
            proc_,
            ctrl,
            separate,
            points,
            _handler: handler,
            flags,
            edits,
            name: String::new(),
            ins: Vec::new(),
            outs: Vec::new(),
            rate: 48000.0,
            max_block: 1024,
            active: false,
            taken: false,
            offline: Arc::new(AtomicBool::new(false)),
            view: None,
            frame: None,
            editor: Rc::new(RefCell::new(None)),
        };
        me.read_buses();
        Ok(me)
    }

    unsafe fn read_buses(&mut self) {
        let audio = MediaTypes_::kAudio as MediaType;
        for (dir, list) in [
            (BusDirections_::kInput as BusDirection, &mut self.ins),
            (BusDirections_::kOutput as BusDirection, &mut self.outs),
        ] {
            list.clear();
            let n = self.comp.getBusCount(audio, dir).clamp(0, 16);
            for i in 0..n {
                let mut arr: SpeakerArrangement = 0;
                let ch = if self.proc_.getBusArrangement(dir, i, &mut arr) == kResultOk {
                    count_channels(arr)
                } else {
                    let mut info: BusInfo = std::mem::zeroed();
                    if self.comp.getBusInfo(audio, dir, i, &mut info) == kResultOk {
                        info.channelCount.max(0) as u32
                    } else {
                        2
                    }
                };
                list.push(ch.min(32));
            }
        }
    }

    unsafe fn setup_buses(&mut self) {
        // Ask for stereo main buses; keep the others as they are.
        let mut ins: Vec<SpeakerArrangement> = Vec::new();
        let mut outs: Vec<SpeakerArrangement> = Vec::new();
        for (dir, list, n) in [
            (
                BusDirections_::kInput as BusDirection,
                &mut ins,
                self.ins.len(),
            ),
            (
                BusDirections_::kOutput as BusDirection,
                &mut outs,
                self.outs.len(),
            ),
        ] {
            for i in 0..n {
                let mut arr: SpeakerArrangement = SpeakerArr::kStereo;
                if i > 0 {
                    self.proc_.getBusArrangement(dir, i as i32, &mut arr);
                }
                list.push(if i == 0 { SpeakerArr::kStereo } else { arr });
            }
        }
        self.proc_.setBusArrangements(
            ins.as_mut_ptr(),
            ins.len() as i32,
            outs.as_mut_ptr(),
            outs.len() as i32,
        );
        self.read_buses();
        let audio = MediaTypes_::kAudio as MediaType;
        for (dir, n) in [
            (BusDirections_::kInput as BusDirection, self.ins.len()),
            (BusDirections_::kOutput as BusDirection, self.outs.len()),
        ] {
            for i in 0..n {
                self.comp
                    .activateBus(audio, dir, i as i32, (i == 0) as TBool);
            }
        }
    }

    unsafe fn activate(&mut self) -> Result<(), String> {
        let mut setup = ProcessSetup {
            processMode: mode(self.offline.load(Ordering::Relaxed)),
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            maxSamplesPerBlock: self.max_block as int32,
            sampleRate: self.rate,
        };
        if self
            .proc_
            .canProcessSampleSize(SymbolicSampleSizes_::kSample32 as int32)
            != kResultTrue
        {
            return Err("the plugin cannot process 32-bit float".into());
        }
        if self.proc_.setupProcessing(&mut setup) != kResultOk {
            return Err("the plugin refused the sample rate or block size".into());
        }
        if self.comp.setActive(1) != kResultOk {
            return Err("the plugin refused to activate".into());
        }
        self.active = true;
        Ok(())
    }

    unsafe fn probe_gui(&self) -> bool {
        let Some(c) = &self.ctrl else { return false };
        let v = c.createView(ViewType::kEditor);
        match ComPtr::from_raw(v) {
            Some(v) => v.isPlatformTypeSupported(kPlatformTypeX11EmbedWindowID) == kResultTrue,
            None => false,
        }
    }

    fn close_view(&mut self) {
        if let Some(v) = self.view.take() {
            unsafe {
                v.removed();
                v.setFrame(std::ptr::null_mut());
            }
        }
        self.frame = None;
        self.editor.borrow_mut().take();
    }
}

impl Plugin for Vst3Plugin {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn latency(&mut self) -> u32 {
        unsafe { self.proc_.getLatencySamples() }
    }

    fn tail(&mut self) -> u32 {
        let t = unsafe { self.proc_.getTailSamples() };
        if t == kInfiniteTail {
            u32::MAX - 1
        } else {
            t
        }
    }

    fn has_gui(&mut self) -> bool {
        unsafe { self.probe_gui() }
    }

    fn get_state(&mut self) -> Result<Vec<u8>, String> {
        unsafe {
            let s1 = MemStream::new(Vec::new());
            if self.comp.getState(stream_ptr(&s1)) != kResultOk {
                return Err("the plugin could not save its state".into());
            }
            let s2 = MemStream::new(Vec::new());
            if self.separate {
                if let Some(c) = &self.ctrl {
                    if c.getState(stream_ptr(&s2)) != kResultOk {
                        s2.data.borrow_mut().clear();
                    }
                }
            }
            let a = s1.data.borrow();
            let b = s2.data.borrow();
            let mut v = super::STATE_VST3.to_vec();
            v.extend_from_slice(&(a.len() as u32).to_le_bytes());
            v.extend_from_slice(&a);
            v.extend_from_slice(&(b.len() as u32).to_le_bytes());
            v.extend_from_slice(&b);
            Ok(v)
        }
    }

    fn set_state(&mut self, data: &[u8]) -> Result<(), String> {
        let body = data
            .strip_prefix(super::STATE_VST3)
            .ok_or("this state is not a VST3 plugin's")?;
        let take = |b: &[u8]| -> Option<(Vec<u8>, usize)> {
            let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
            Some((b.get(4..4 + n)?.to_vec(), 4 + n))
        };
        let (comp_state, used) = take(body).ok_or("a damaged VST3 state")?;
        let (ctrl_state, _) = take(&body[used..]).ok_or("a damaged VST3 state")?;
        unsafe {
            let s1 = MemStream::new(comp_state);
            if self.comp.setState(stream_ptr(&s1)) != kResultOk {
                return Err("the plugin refused the state".into());
            }
            if self.separate {
                if let Some(c) = &self.ctrl {
                    s1.pos.set(0);
                    c.setComponentState(stream_ptr(&s1));
                    if !ctrl_state.is_empty() {
                        let s2 = MemStream::new(ctrl_state);
                        c.setState(stream_ptr(&s2));
                    }
                }
            }
        }
        Ok(())
    }

    fn needs_hold_for_state(&self) -> bool {
        true
    }

    fn take_processor(&mut self) -> Option<Box<dyn Processor>> {
        if self.taken {
            return None;
        }
        self.taken = true;
        Some(Box::new(Vst3Proc::new(
            self.proc_.clone(),
            &self.ins,
            &self.outs,
            self.max_block as usize,
            self.rate,
            self.edits.clone(),
            self.offline.clone(),
        )))
    }

    fn show_editor(&mut self) -> Result<(), String> {
        if self.view.is_some() {
            return Ok(());
        }
        unsafe {
            let c = self.ctrl.as_ref().ok_or("the plugin has no controller")?;
            let view = ComPtr::from_raw(c.createView(ViewType::kEditor))
                .ok_or("the plugin has no editor")?;
            if view.isPlatformTypeSupported(kPlatformTypeX11EmbedWindowID) != kResultTrue {
                return Err("the plugin's editor does not support X11".into());
            }
            let frame = ComWrapper::new(Frame {
                editor: self.editor.clone(),
            });
            if let Some(fp) = frame.as_com_ref::<IPlugFrame>() {
                view.setFrame(fp.as_ptr());
            }
            let mut rect: ViewRect = std::mem::zeroed();
            view.getSize(&mut rect);
            let (mut w, mut h) = (rect.right - rect.left, rect.bottom - rect.top);
            if w <= 0 || h <= 0 {
                (w, h) = (640, 480);
            }
            let resizable = view.canResize() == kResultTrue;
            let win = EditorWindow::open(&self.name, w as u32, h as u32, resizable)?;
            win.map();
            let id = win.win;
            *self.editor.borrow_mut() = Some(win);
            if view.attached(id as usize as *mut c_void, kPlatformTypeX11EmbedWindowID) != kResultOk
            {
                view.setFrame(std::ptr::null_mut());
                self.editor.borrow_mut().take();
                return Err("the plugin's editor did not embed".into());
            }
            self.view = Some(view);
            self.frame = Some(frame);
        }
        Ok(())
    }

    fn hide_editor(&mut self) {
        self.close_view();
    }

    fn editor_open(&self) -> bool {
        self.view.is_some()
    }

    fn editor_fd(&self) -> Option<i32> {
        self.editor.borrow().as_ref().map(|e| e.fd())
    }

    fn editor_window(&self) -> Option<&EditorWindow> {
        None
    }

    fn editor_children(&self) -> Vec<u32> {
        self.editor
            .borrow()
            .as_ref()
            .map(|e| e.children())
            .unwrap_or_default()
    }

    fn idle(&mut self) -> bool {
        let events = self
            .editor
            .borrow_mut()
            .as_mut()
            .map(|e| e.events())
            .unwrap_or_default();
        for ev in events {
            match ev {
                WinEvent::Close => self.close_view(),
                WinEvent::Resized(w, h) => unsafe {
                    if let Some(v) = &self.view {
                        if v.canResize() == kResultTrue {
                            let mut r = ViewRect {
                                left: 0,
                                top: 0,
                                right: w as i32,
                                bottom: h as i32,
                            };
                            v.checkSizeConstraint(&mut r);
                            v.onSize(&mut r);
                        }
                    }
                },
            }
        }
        self.flags.restart.swap(false, Ordering::AcqRel)
    }

    fn set_offline(&mut self, on: bool) -> bool {
        if self.offline.swap(on, Ordering::Relaxed) == on {
            return true;
        }
        // The mode is part of the setup: set up again.
        self.restart();
        self.active
    }

    fn restart(&mut self) {
        unsafe {
            if self.active {
                self.comp.setActive(0);
                self.active = false;
            }
            if let Err(e) = self.activate() {
                eprintln!("{}: restart failed: {e}", self.name);
            }
        }
    }
}

impl Drop for Vst3Plugin {
    fn drop(&mut self) {
        self.close_view();
        unsafe {
            if self.active {
                self.comp.setActive(0);
            }
            if let Some((a, b)) = self.points.take() {
                a.disconnect(b.as_ptr());
                b.disconnect(a.as_ptr());
            }
            if let Some(c) = self.ctrl.take() {
                c.setComponentHandler(std::ptr::null_mut());
                if self.separate {
                    c.terminate();
                }
            }
            self.comp.terminate();
        }
        let _ = &self.host;
    }
}

// ---------------------------------------------------------------- processor

struct OneQueue {
    id: Cell<u32>,
    value: Cell<f64>,
}

impl Class for OneQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for OneQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }
    unsafe fn getPointCount(&self) -> int32 {
        1
    }
    unsafe fn getPoint(&self, i: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        if i != 0 || offset.is_null() || value.is_null() {
            return kInvalidArgument;
        }
        *offset = 0;
        *value = self.value.get();
        kResultOk
    }
    unsafe fn addPoint(&self, _o: int32, _v: ParamValue, _i: *mut int32) -> tresult {
        kResultFalse
    }
}

const MAX_CHANGES: usize = 64;

/// Parameter changes for one block, preallocated (no allocation on the
/// audio thread).
struct InChanges {
    queues: Vec<ComWrapper<OneQueue>>,
    ptrs: Vec<*mut IParamValueQueue>,
    count: Cell<usize>,
}

impl Class for InChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for InChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        self.count.get() as int32
    }
    unsafe fn getParameterData(&self, i: int32) -> *mut IParamValueQueue {
        if i < 0 || i as usize >= self.count.get() {
            return std::ptr::null_mut();
        }
        self.ptrs[i as usize]
    }
    unsafe fn addParameterData(&self, _id: *const ParamID, i: *mut int32) -> *mut IParamValueQueue {
        if !i.is_null() {
            *i = -1;
        }
        std::ptr::null_mut()
    }
}

/// Output parameter changes are not collected.
struct OutChanges;

impl Class for OutChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for OutChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        0
    }
    unsafe fn getParameterData(&self, _i: int32) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
    unsafe fn addParameterData(&self, _id: *const ParamID, i: *mut int32) -> *mut IParamValueQueue {
        if !i.is_null() {
            *i = -1;
        }
        std::ptr::null_mut()
    }
}

pub struct Vst3Proc {
    proc_: ComPtr<IAudioProcessor>,
    in_bufs: Vec<AudioBusBuffers>,
    out_bufs: Vec<AudioBusBuffers>,
    in_ptrs: Vec<Vec<*mut f32>>,
    out_ptrs: Vec<Vec<*mut f32>>,
    _scratch: Vec<Vec<f32>>,
    aux_in: Vec<*mut f32>,
    mono: Vec<f32>,
    changes: ComWrapper<InChanges>,
    changes_ptr: *mut IParameterChanges,
    _out_changes: ComWrapper<OutChanges>,
    out_changes_ptr: *mut IParameterChanges,
    edits: Arc<EditQueue>,
    ctx: Box<ProcessContext>,
    started: bool,
    offline: Arc<AtomicBool>,
}

/// The VST3 process mode for a render.
fn mode(offline: bool) -> int32 {
    if offline {
        ProcessModes_::kOffline as int32
    } else {
        ProcessModes_::kRealtime as int32
    }
}

unsafe impl Send for Vst3Proc {}

impl Vst3Proc {
    fn new(
        proc_: ComPtr<IAudioProcessor>,
        ins: &[u32],
        outs: &[u32],
        max: usize,
        rate: f64,
        edits: Arc<EditQueue>,
        offline: Arc<AtomicBool>,
    ) -> Vst3Proc {
        let mut scratch: Vec<Vec<f32>> = Vec::new();
        let mut aux_in = Vec::new();
        let mut in_ptrs: Vec<Vec<*mut f32>> = Vec::new();
        for (b, c) in ins.iter().enumerate() {
            let mut v = Vec::new();
            for _ in 0..*c {
                scratch.push(vec![0.0; max]);
                let p = scratch.last_mut().unwrap().as_mut_ptr();
                if b > 0 {
                    aux_in.push(p);
                }
                v.push(p);
            }
            in_ptrs.push(v);
        }
        let mut out_ptrs: Vec<Vec<*mut f32>> = Vec::new();
        for c in outs {
            let mut v = Vec::new();
            for _ in 0..*c {
                scratch.push(vec![0.0; max]);
                v.push(scratch.last_mut().unwrap().as_mut_ptr());
            }
            out_ptrs.push(v);
        }
        let mk = |ptrs: &mut Vec<Vec<*mut f32>>| -> Vec<AudioBusBuffers> {
            ptrs.iter_mut()
                .map(|p| {
                    let mut b: AudioBusBuffers = unsafe { std::mem::zeroed() };
                    b.numChannels = p.len() as int32;
                    b.__field0.channelBuffers32 = p.as_mut_ptr();
                    b
                })
                .collect()
        };
        let in_bufs = mk(&mut in_ptrs);
        let out_bufs = mk(&mut out_ptrs);
        let queues: Vec<ComWrapper<OneQueue>> = (0..MAX_CHANGES)
            .map(|_| {
                ComWrapper::new(OneQueue {
                    id: Cell::new(0),
                    value: Cell::new(0.0),
                })
            })
            .collect();
        let ptrs = queues
            .iter()
            .map(|q| q.as_com_ref::<IParamValueQueue>().unwrap().as_ptr())
            .collect();
        let changes = ComWrapper::new(InChanges {
            queues,
            ptrs,
            count: Cell::new(0),
        });
        let changes_ptr = changes.as_com_ref::<IParameterChanges>().unwrap().as_ptr();
        let out_changes = ComWrapper::new(OutChanges);
        let out_changes_ptr = out_changes
            .as_com_ref::<IParameterChanges>()
            .unwrap()
            .as_ptr();
        let mut ctx: Box<ProcessContext> = Box::new(unsafe { std::mem::zeroed() });
        ctx.sampleRate = rate;
        ctx.tempo = 120.0;
        ctx.timeSigNumerator = 4;
        ctx.timeSigDenominator = 4;
        ctx.state = ProcessContext_::StatesAndFlags_::kTempoValid
            | ProcessContext_::StatesAndFlags_::kTimeSigValid;
        Vst3Proc {
            proc_,
            in_bufs,
            out_bufs,
            in_ptrs,
            out_ptrs,
            _scratch: scratch,
            aux_in,
            mono: vec![0.0; max],
            changes,
            changes_ptr,
            _out_changes: out_changes,
            out_changes_ptr,
            edits,
            ctx,
            started: false,
            offline,
        }
    }

    /// Move queued editor edits into this block's changes (last value per
    /// parameter wins).
    fn gather_edits(&mut self) {
        let ch = &self.changes;
        let mut n = 0usize;
        while let Some((id, v)) = self.edits.pop() {
            let mut slot = None;
            for (k, q) in ch.queues.iter().enumerate().take(n) {
                if q.id.get() == id {
                    slot = Some(k);
                    break;
                }
            }
            match slot {
                Some(k) => ch.queues[k].value.set(v),
                None if n < MAX_CHANGES => {
                    ch.queues[n].id.set(id);
                    ch.queues[n].value.set(v);
                    n += 1;
                }
                None => break,
            }
        }
        ch.count.set(n);
    }
}

impl Processor for Vst3Proc {
    fn resume(&mut self) {
        if !self.started {
            unsafe {
                self.proc_.setProcessing(1);
            }
            self.started = true;
        }
    }

    fn suspend(&mut self) {
        if self.started {
            unsafe {
                self.proc_.setProcessing(0);
            }
            self.started = false;
        }
    }

    unsafe fn process(
        &mut self,
        in_l: *mut f32,
        in_r: *mut f32,
        out_l: *mut f32,
        out_r: *mut f32,
        n: usize,
    ) {
        unsafe {
            if let Some(p) = self.in_ptrs.first_mut() {
                match p.len() {
                    0 => {}
                    1 => {
                        for (i, m) in self.mono[..n].iter_mut().enumerate() {
                            *m = 0.5 * (*in_l.add(i) + *in_r.add(i));
                        }
                        p[0] = self.mono.as_mut_ptr();
                    }
                    _ => {
                        p[0] = in_l;
                        p[1] = in_r;
                    }
                }
            }
            for p in &self.aux_in {
                std::ptr::write_bytes(*p, 0, n);
            }
            let mono_out = self.out_ptrs.first().map(|p| p.len()) == Some(1);
            if let Some(p) = self.out_ptrs.first_mut() {
                if !p.is_empty() {
                    p[0] = out_l;
                }
                if p.len() >= 2 {
                    p[1] = out_r;
                }
            }
            self.gather_edits();
            let mut data = ProcessData {
                processMode: mode(self.offline.load(Ordering::Relaxed)),
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
                numSamples: n as int32,
                numInputs: self.in_bufs.len() as int32,
                numOutputs: self.out_bufs.len() as int32,
                inputs: self.in_bufs.as_mut_ptr(),
                outputs: self.out_bufs.as_mut_ptr(),
                inputParameterChanges: self.changes_ptr,
                outputParameterChanges: self.out_changes_ptr,
                inputEvents: std::ptr::null_mut(),
                outputEvents: std::ptr::null_mut(),
                processContext: &mut *self.ctx,
            };
            self.proc_.process(&mut data);
            self.ctx.projectTimeSamples += n as i64;
            self.ctx.continousTimeSamples += n as i64;
            if mono_out {
                std::ptr::copy_nonoverlapping(out_l, out_r, n);
            } else if self.out_ptrs.first().is_none_or(|p| p.is_empty()) {
                std::ptr::write_bytes(out_l, 0, n);
                std::ptr::write_bytes(out_r, 0, n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_ids_round_trip() {
        let t: TUID = [
            0x12, 0x34, 0x56, 0x78, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0x7f,
        ];
        let s = tuid_hex(&t);
        assert_eq!(s.len(), 32);
        assert_eq!(parse_tuid(&s), Some(t));
        assert!(parse_tuid("xyz").is_none());
    }

    #[test]
    fn mem_stream_reads_writes_and_seeks() {
        let s = MemStream::new(Vec::new());
        let p = s.as_com_ref::<IBStream>().unwrap();
        unsafe {
            let mut n = 0;
            p.write(b"hello".as_ptr() as *mut c_void, 5, &mut n);
            assert_eq!(n, 5);
            let mut pos = 0;
            p.seek(1, IBStream_::IStreamSeekMode_::kIBSeekSet as i32, &mut pos);
            let mut buf = [0u8; 8];
            p.read(buf.as_mut_ptr() as *mut c_void, 8, &mut n);
            assert_eq!(&buf[..n as usize], b"ello");
            p.seek(-2, IBStream_::IStreamSeekMode_::kIBSeekEnd as i32, &mut pos);
            assert_eq!(pos, 3);
        }
    }

    #[test]
    fn edit_queue_is_bounded_and_ordered() {
        let q = EditQueue::new(4);
        for i in 0..4 {
            assert!(q.push(i, i as f64 / 10.0));
        }
        assert!(!q.push(9, 0.0), "full");
        assert_eq!(q.pop(), Some((0, 0.0)));
        assert!(q.push(5, 0.5));
        let got: Vec<u32> = std::iter::from_fn(|| q.pop()).map(|e| e.0).collect();
        assert_eq!(got, vec![1, 2, 3, 5]);
    }
}
