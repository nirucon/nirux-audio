//! LV2: the plugin (ports for audio, every parameter and the meters) and an
//! X11 UI that talks to it only through ports, as LV2 intends. The Turtle
//! files that describe both are written by `lv2_ttl` at build time.
//!
//! Ports: 0..1 audio in, 2..3 audio out, then one control input per
//! parameter in table order, then the meter outputs (`METERS`).
use crate::gui::window::EditorWindow;
use crate::param::Kind;
use crate::plugin::{Instance, Plugin, Status, Transport};
use crate::preset;
use crate::shared::{Edit, Meters, Shared};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

pub const AUDIO_PORTS: usize = 4;
/// Meter output ports after the parameters: (symbol, name).
pub const METERS: [(&str, &str); 4] = [
    ("meter_in", "Input level"),
    ("meter_out", "Output level"),
    ("meter_gr", "Gain reduction"),
    ("meter_activity", "Activity"),
];

#[repr(C)]
pub struct LV2Feature {
    pub uri: *const c_char,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct LV2Descriptor {
    pub uri: *const c_char,
    pub instantiate: unsafe extern "C" fn(
        *const LV2Descriptor,
        f64,
        *const c_char,
        *const *const LV2Feature,
    ) -> *mut c_void,
    pub connect_port: unsafe extern "C" fn(*mut c_void, u32, *mut c_void),
    pub activate: Option<unsafe extern "C" fn(*mut c_void)>,
    pub run: unsafe extern "C" fn(*mut c_void, u32),
    pub deactivate: Option<unsafe extern "C" fn(*mut c_void)>,
    pub cleanup: unsafe extern "C" fn(*mut c_void),
    pub extension_data: Option<unsafe extern "C" fn(*const c_char) -> *const c_void>,
}

type WriteFn = unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const c_void);

#[repr(C)]
pub struct LV2UIDescriptor {
    pub uri: *const c_char,
    pub instantiate: unsafe extern "C" fn(
        *const LV2UIDescriptor,
        *const c_char,
        *const c_char,
        WriteFn,
        *mut c_void,
        *mut *mut c_void,
        *const *const LV2Feature,
    ) -> *mut c_void,
    pub cleanup: unsafe extern "C" fn(*mut c_void),
    pub port_event: Option<unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const c_void)>,
    pub extension_data: Option<unsafe extern "C" fn(*const c_char) -> *const c_void>,
}

#[repr(C)]
struct IdleInterface {
    idle: unsafe extern "C" fn(*mut c_void) -> c_int,
}

#[repr(C)]
struct ResizeFeature {
    handle: *mut c_void,
    ui_resize: unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int,
}

const UI_PARENT: &CStr = c"http://lv2plug.in/ns/extensions/ui#parent";
const UI_RESIZE: &CStr = c"http://lv2plug.in/ns/extensions/ui#resize";
const UI_IDLE: &CStr = c"http://lv2plug.in/ns/extensions/ui#idleInterface";
const INSTANCE_ACCESS: &CStr = c"http://lv2plug.in/ns/ext/instance-access";

struct Strings {
    uri: CString,
    ui_uri: CString,
}

static STRINGS: OnceLock<Strings> = OnceLock::new();

fn strings<P: Plugin>() -> &'static Strings {
    STRINGS.get_or_init(|| Strings {
        uri: CString::new(P::info().lv2_uri).unwrap_or_default(),
        ui_uri: CString::new(format!("{}#ui", P::info().lv2_uri)).unwrap_or_default(),
    })
}

struct Descs {
    plugin: LV2Descriptor,
    ui: LV2UIDescriptor,
}
unsafe impl Send for Descs {}
unsafe impl Sync for Descs {}
static DESCS: OnceLock<usize> = OnceLock::new();

fn descs<P: Plugin>() -> &'static Descs {
    let p = *DESCS.get_or_init(|| {
        let s = strings::<P>();
        Box::into_raw(Box::new(Descs {
            plugin: LV2Descriptor {
                uri: s.uri.as_ptr(),
                instantiate: instantiate::<P>,
                connect_port: connect_port::<P>,
                activate: Some(activate::<P>),
                run: run::<P>,
                deactivate: Some(deactivate::<P>),
                cleanup: cleanup::<P>,
                extension_data: None,
            },
            ui: LV2UIDescriptor {
                uri: s.ui_uri.as_ptr(),
                instantiate: ui_instantiate::<P>,
                cleanup: ui_cleanup::<P>,
                port_event: Some(ui_port_event::<P>),
                extension_data: Some(ui_extension_data::<P>),
            },
        })) as usize
    });
    unsafe { &*(p as *const Descs) }
}

pub fn descriptor<P: Plugin>(index: u32) -> *const c_void {
    if index == 0 && P::lv2() {
        &descs::<P>().plugin as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

pub fn ui_descriptor<P: Plugin>(index: u32) -> *const c_void {
    if index == 0 && P::lv2() {
        &descs::<P>().ui as *const _ as *const c_void
    } else {
        std::ptr::null()
    }
}

// ------------------------------------------------------------------ plugin

struct Lv2Plugin<P: Plugin> {
    instance: Instance<P>,
    shared: Arc<Shared>,
    ports: Vec<*mut f32>,
    sample_rate: f32,
    events: Vec<(usize, usize, f32)>,
}

unsafe extern "C" fn instantiate<P: Plugin>(
    _: *const LV2Descriptor,
    sr: f64,
    _bundle: *const c_char,
    _f: *const *const LV2Feature,
) -> *mut c_void {
    let shared = crate::plugin::new_shared::<P>();
    let n = AUDIO_PORTS + P::params().len() + METERS.len();
    Box::into_raw(Box::new(Lv2Plugin::<P> {
        instance: Instance::new(shared.clone()),
        shared,
        ports: vec![std::ptr::null_mut(); n],
        sample_rate: sr as f32,
        events: Vec::with_capacity(P::params().len()),
    })) as *mut c_void
}

unsafe extern "C" fn connect_port<P: Plugin>(h: *mut c_void, port: u32, data: *mut c_void) {
    let p = &mut *(h as *mut Lv2Plugin<P>);
    if let Some(slot) = p.ports.get_mut(port as usize) {
        *slot = data as *mut f32;
    }
}

unsafe extern "C" fn activate<P: Plugin>(h: *mut c_void) {
    let p = &mut *(h as *mut Lv2Plugin<P>);
    // LV2 has no maximum block size without the options extension: process
    // in slices of 4096.
    p.instance.activate(p.sample_rate, 4096);
}

unsafe extern "C" fn deactivate<P: Plugin>(h: *mut c_void) {
    let p = &mut *(h as *mut Lv2Plugin<P>);
    p.instance.deactivate();
}

unsafe extern "C" fn run<P: Plugin>(h: *mut c_void, n: u32) {
    let p = &mut *(h as *mut Lv2Plugin<P>);
    let n = n as usize;
    // Control ports are read once per block.
    p.events.clear();
    for i in 0..P::params().len() {
        let port = p.ports[AUDIO_PORTS + i];
        if !port.is_null() {
            let v = P::params()[i].sanitize(*port);
            if v != p.shared.get(i) {
                p.events.push((0, i, v));
            }
        }
    }
    let inputs = [p.ports[0] as *const f32, p.ports[1] as *const f32];
    let outputs = [p.ports[2], p.ports[3]];
    if outputs.iter().any(|o| o.is_null()) {
        return;
    }
    let mut evs = p.events.iter().copied();
    let mut done = 0;
    while done < n {
        let len = (n - done).min(4096);
        let at = |x: *const f32| if x.is_null() { x } else { x.add(done) };
        let ins = [at(inputs[0]), at(inputs[1])];
        let outs = [outputs[0].add(done), outputs[1].add(done)];
        let _: Status = p.instance.process(
            &ins,
            &outs,
            len,
            Transport {
                offline: false,
                playing: true,
                tempo: 0.0,
                beats: None,
                ..Default::default()
            },
            &mut evs,
        );
        done += len;
    }
    // Meter outputs.
    let base = AUDIO_PORTS + P::params().len();
    let m = &p.shared.meters;
    let vals = [
        0.5 * (m.in_rms[0].get() + m.in_rms[1].get()),
        0.5 * (m.out_rms[0].get() + m.out_rms[1].get()),
        m.reduction.get(),
        (m.activity.load(Ordering::Relaxed) % 1_000_000) as f32,
    ];
    for (k, v) in vals.iter().enumerate() {
        let port = p.ports[base + k];
        if !port.is_null() {
            *port = *v;
        }
    }
    // Peaks are not ports; drop them so they do not pile up.
    for c in 0..2 {
        Meters::take_peak(&m.in_peak[c]);
        Meters::take_peak(&m.out_peak[c]);
    }
}

unsafe extern "C" fn cleanup<P: Plugin>(h: *mut c_void) {
    drop(Box::from_raw(h as *mut Lv2Plugin<P>));
}

// ---------------------------------------------------------------------- ui

struct Lv2Ui<P: Plugin> {
    shared: Arc<Shared>,
    editor: Option<EditorWindow>,
    write: WriteFn,
    controller: *mut c_void,
    resize: Option<*const ResizeFeature>,
    named: bool,
    got_values: bool,
    _p: std::marker::PhantomData<P>,
}

unsafe fn feature(features: *const *const LV2Feature, uri: &CStr) -> Option<*mut c_void> {
    if features.is_null() {
        return None;
    }
    let mut i = 0;
    loop {
        let f = *features.add(i);
        if f.is_null() {
            return None;
        }
        if !(*f).uri.is_null() && CStr::from_ptr((*f).uri) == uri {
            return Some((*f).data);
        }
        i += 1;
    }
}

unsafe extern "C" fn ui_instantiate<P: Plugin>(
    _: *const LV2UIDescriptor,
    _plugin_uri: *const c_char,
    _bundle: *const c_char,
    write: WriteFn,
    controller: *mut c_void,
    widget: *mut *mut c_void,
    features: *const *const LV2Feature,
) -> *mut c_void {
    let Some(parent) = feature(features, UI_PARENT) else {
        eprintln!("{}: the LV2 host gave no parent window", P::info().name);
        return std::ptr::null_mut();
    };
    // With instance access (the UI and the plugin in one process) the
    // editor shares the plugin's state: live meters, analysers, displays.
    let shared = match feature(features, INSTANCE_ACCESS) {
        Some(h) if !h.is_null() => (*(h as *const Lv2Plugin<P>)).shared.clone(),
        _ => crate::plugin::new_shared::<P>(),
    };
    let editor = match EditorWindow::open(
        parent as usize as u32,
        crate::plugin::editor_spec::<P>(),
        P::info(),
        P::params(),
        P::factory_presets(),
        shared.clone(),
        None,
    ) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{}: the editor could not open: {e}", P::info().name);
            return std::ptr::null_mut();
        }
    };
    *widget = editor.window_id as usize as *mut c_void;
    let resize = feature(features, UI_RESIZE).map(|d| d as *const ResizeFeature);
    if let Some(r) = resize {
        let (w, h) = editor.size;
        ((*r).ui_resize)((*r).handle, w as c_int, h as c_int);
    }
    Box::into_raw(Box::new(Lv2Ui::<P> {
        shared,
        editor: Some(editor),
        write,
        controller,
        resize,
        named: false,
        got_values: false,
        _p: std::marker::PhantomData,
    })) as *mut c_void
}

unsafe extern "C" fn ui_cleanup<P: Plugin>(h: *mut c_void) {
    let mut ui = Box::from_raw(h as *mut Lv2Ui<P>);
    ui.editor.take();
}

unsafe extern "C" fn ui_port_event<P: Plugin>(
    h: *mut c_void,
    port: u32,
    size: u32,
    format: u32,
    buffer: *const c_void,
) {
    let ui = &mut *(h as *mut Lv2Ui<P>);
    if format != 0 || size != 4 || buffer.is_null() {
        return;
    }
    let v = *(buffer as *const f32);
    let port = port as usize;
    let np = P::params().len();
    if (AUDIO_PORTS..AUDIO_PORTS + np).contains(&port) {
        ui.shared.set(port - AUDIO_PORTS, v);
        ui.got_values = true;
    } else if port >= AUDIO_PORTS + np {
        let m = &ui.shared.meters;
        match port - AUDIO_PORTS - np {
            0 => {
                m.in_rms[0].set(v);
                m.in_rms[1].set(v);
                Meters::raise_peak(&m.in_peak[0], v * std::f32::consts::SQRT_2);
            }
            1 => {
                m.out_rms[0].set(v);
                m.out_rms[1].set(v);
                Meters::raise_peak(&m.out_peak[0], v * std::f32::consts::SQRT_2);
            }
            2 => m.reduction.set(v),
            3 => m.activity.store(v as u32, Ordering::Relaxed),
            _ => {}
        }
    }
}

unsafe extern "C" fn ui_idle<P: Plugin>(h: *mut c_void) -> c_int {
    let ui = &mut *(h as *mut Lv2Ui<P>);
    // Name the state after a matching preset once the values have arrived.
    if ui.got_values && !ui.named {
        ui.named = true;
        let values = ui.shared.snapshot();
        let mut all: Vec<preset::Preset> = P::factory_presets()
            .iter()
            .map(|t| preset::parse_preset(P::params(), t, true))
            .collect();
        if let Some(d) = preset::user_dir(P::info().slug) {
            all.extend(preset::list_user(P::params(), &d));
        }
        let name = all
            .iter()
            .find(|p| {
                p.values
                    .iter()
                    .zip(&values)
                    .all(|(a, b)| (a - b).abs() < 1e-3)
            })
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Custom".into());
        ui.shared.apply(&values, &name, false);
    }
    let mut edits = Vec::new();
    ui.shared.take_edits(&mut edits, true);
    for e in edits {
        if let Edit::Set(id, v) = e {
            (ui.write)(
                ui.controller,
                (AUDIO_PORTS + id as usize) as u32,
                4,
                0,
                &v as *const f32 as *const c_void,
            );
        }
    }
    if let (Some(r), Some(e)) = (ui.resize, ui.editor.as_ref()) {
        if let Some((w, h)) = e.take_resize() {
            ((*r).ui_resize)((*r).handle, w as c_int, h as c_int);
        }
    }
    0
}

#[allow(dead_code)]
struct Idle(IdleInterface);
unsafe impl Sync for Idle {}

unsafe extern "C" fn ui_extension_data<P: Plugin>(uri: *const c_char) -> *const c_void {
    static IDLE: OnceLock<usize> = OnceLock::new();
    if !uri.is_null() && CStr::from_ptr(uri) == UI_IDLE {
        let p = *IDLE.get_or_init(|| {
            Box::into_raw(Box::new(Idle(IdleInterface { idle: ui_idle::<P> }))) as usize
        });
        p as *const c_void
    } else {
        std::ptr::null()
    }
}

// --------------------------------------------------------------- turtle

/// A Turtle decimal (always with a point, so it reads as a float).
fn num(v: f32) -> String {
    format!("{v:?}")
}

fn ttl_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The LV2 bundle's `manifest.ttl`, `<slug>.ttl` and `presets.ttl`.
pub fn lv2_ttl<P: Plugin>(binary: &str) -> Vec<(String, String)> {
    let info = P::info();
    let uri = info.lv2_uri;
    let slug = info.slug;
    let prefixes = "@prefix doap:  <http://usefulinc.com/ns/doap#> .\n\
@prefix foaf:  <http://xmlns.com/foaf/0.1/> .\n\
@prefix lv2:   <http://lv2plug.in/ns/lv2core#> .\n\
@prefix pprop: <http://lv2plug.in/ns/ext/port-props#> .\n\
@prefix pset:  <http://lv2plug.in/ns/ext/presets#> .\n\
@prefix rdfs:  <http://www.w3.org/2000/01/rdf-schema#> .\n\
@prefix ui:    <http://lv2plug.in/ns/extensions/ui#> .\n\
@prefix units: <http://lv2plug.in/ns/extensions/units#> .\n\n";
    let mut manifest = String::from(prefixes);
    manifest.push_str(&format!(
        "<{uri}>\n    a lv2:Plugin, {} ;\n    lv2:binary <{binary}> ;\n    rdfs:seeAlso <{slug}.ttl> .\n\n",
        info.lv2_class
    ));
    manifest.push_str(&format!(
        "<{uri}#ui>\n    a ui:X11UI ;\n    ui:binary <{binary}> ;\n    rdfs:seeAlso <{slug}.ttl> .\n\n"
    ));
    let presets: Vec<preset::Preset> = P::factory_presets()
        .iter()
        .map(|t| preset::parse_preset(P::params(), t, true))
        .collect();
    for (i, _) in presets.iter().enumerate() {
        manifest.push_str(&format!(
            "<{uri}#preset{i:02}>\n    a pset:Preset ;\n    lv2:appliesTo <{uri}> ;\n    rdfs:seeAlso <presets.ttl> .\n\n"
        ));
    }

    let (major, minor, micro) = {
        let v: Vec<u32> = info
            .version
            .split('.')
            .filter_map(|x| x.parse().ok())
            .collect();
        (
            v.first().copied().unwrap_or(0),
            v.get(1).copied().unwrap_or(0),
            v.get(2).copied().unwrap_or(0),
        )
    };
    // LV2 minor versions must be even for releases.
    let minor_v = minor * 2 + if major > 0 { 0 } else { 2 };
    let mut t = String::from(prefixes);
    t.push_str(&format!(
        "<{uri}>\n    a lv2:Plugin, doap:Project, {} ;\n    doap:name {} ;\n    doap:license <https://opensource.org/licenses/MIT> ;\n    doap:maintainer [ foaf:name {} ; foaf:homepage <{}> ] ;\n    rdfs:comment {} ;\n    lv2:minorVersion {minor_v} ;\n    lv2:microVersion {micro} ;\n    lv2:optionalFeature lv2:hardRTCapable ;\n    ui:ui <{uri}#ui> ;\n    lv2:port ",
        info.lv2_class,
        ttl_string(info.name),
        ttl_string(info.vendor),
        info.url,
        ttl_string(info.description),
    ));
    let _ = major;
    let mut ports = Vec::new();
    for (i, (sym, name, out)) in [
        ("in_l", "Input left", false),
        ("in_r", "Input right", false),
        ("out_l", "Output left", true),
        ("out_r", "Output right", true),
    ]
    .iter()
    .enumerate()
    {
        ports.push(format!(
            "[\n        a lv2:AudioPort, {} ;\n        lv2:index {i} ;\n        lv2:symbol \"{sym}\" ;\n        lv2:name \"{name}\"\n    ]",
            if *out { "lv2:OutputPort" } else { "lv2:InputPort" }
        ));
    }
    for (k, p) in P::params().iter().enumerate() {
        let i = AUDIO_PORTS + k;
        let mut extra = String::new();
        match p.kind {
            Kind::Choice(opts) => {
                extra.push_str(" ;\n        lv2:portProperty lv2:integer, lv2:enumeration");
                for (v, o) in opts.iter().enumerate() {
                    extra.push_str(&format!(
                        " ;\n        lv2:scalePoint [ rdfs:label {} ; rdf:value {v} ]",
                        ttl_string(o)
                    ));
                }
            }
            Kind::Toggle => extra.push_str(" ;\n        lv2:portProperty lv2:toggled, lv2:integer"),
            Kind::Float { skew } => {
                if skew != 1.0 {
                    extra.push_str(" ;\n        lv2:portProperty pprop:logarithmic");
                }
                match p.unit {
                    crate::param::Unit::Db => extra.push_str(" ;\n        units:unit units:db"),
                    crate::param::Unit::Percent => {
                        extra.push_str(" ;\n        units:unit units:pc")
                    }
                    crate::param::Unit::Hz => extra.push_str(" ;\n        units:unit units:hz"),
                    crate::param::Unit::Ms => extra.push_str(" ;\n        units:unit units:ms"),
                    _ => {}
                }
            }
        }
        ports.push(format!(
            "[\n        a lv2:InputPort, lv2:ControlPort ;\n        lv2:index {i} ;\n        lv2:symbol \"{}\" ;\n        lv2:name {} ;\n        lv2:default {} ;\n        lv2:minimum {} ;\n        lv2:maximum {}{extra}\n    ]",
            p.key,
            ttl_string(p.name),
            num(p.default),
            num(p.min),
            num(p.max)
        ));
    }
    let base = AUDIO_PORTS + P::params().len();
    for (k, (sym, name)) in METERS.iter().enumerate() {
        ports.push(format!(
            "[\n        a lv2:OutputPort, lv2:ControlPort ;\n        lv2:index {} ;\n        lv2:symbol \"{sym}\" ;\n        lv2:name \"{name}\" ;\n        lv2:default 0.0 ;\n        lv2:minimum 0.0 ;\n        lv2:maximum {} ;\n        lv2:portProperty pprop:notOnGUI\n    ]",
            base + k,
            if k == 3 { "1000000.0" } else if k == 2 { "60.0" } else { "4.0" }
        ));
    }
    t.push_str(&ports.join(" , "));
    t.push_str(" .\n\n");
    t = t.replace(
        "@prefix doap:",
        "@prefix rdf:   <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n@prefix doap:",
    );
    t.push_str(&format!(
        "<{uri}#ui>\n    a ui:X11UI ;\n    lv2:requiredFeature ui:idleInterface ;\n    lv2:optionalFeature ui:parent, ui:resize, <http://lv2plug.in/ns/ext/instance-access> ;\n    lv2:extensionData ui:idleInterface"
    ));
    for (k, (sym, _)) in METERS.iter().enumerate() {
        let _ = k;
        t.push_str(&format!(
            " ;\n    ui:portNotification [ ui:plugin <{uri}> ; lv2:symbol \"{sym}\" ; ui:protocol ui:floatProtocol ]"
        ));
    }
    t.push_str(" .\n");

    let mut ps = String::from(prefixes);
    for (i, p) in presets.iter().enumerate() {
        ps.push_str(&format!(
            "<{uri}#preset{i:02}>\n    a pset:Preset ;\n    lv2:appliesTo <{uri}> ;\n    rdfs:label {} ;\n    lv2:port ",
            ttl_string(&format!("{}: {}", p.category, p.name))
        ));
        let vals: Vec<String> = P::params()
            .iter()
            .zip(&p.values)
            .map(|(pi, v)| format!("[ lv2:symbol \"{}\" ; pset:value {} ]", pi.key, num(*v)))
            .collect();
        ps.push_str(&vals.join(" , "));
        ps.push_str(" .\n\n");
    }
    vec![
        ("manifest.ttl".into(), manifest),
        (format!("{slug}.ttl"), t),
        ("presets.ttl".into(), ps),
    ]
}
