//! Plugin inserts in renders: each insert is hosted out of process by
//! `niruhost` (a crashing plugin fails the render with a message, never
//! the app), loaded with its saved state, and rendered with its latency
//! compensated, so the audio stays in time. Bypassed inserts are left out.
use crate::project::{Insert, Project};
use niruhost::{Format, PluginDesc, Remote};

/// The plugin an insert names.
pub fn desc(p: &Project, i: &Insert) -> Option<PluginDesc> {
    Some(PluginDesc {
        format: Format::parse(&i.format)?,
        path: p.resolve(&i.path),
        id: i.id.clone(),
        name: i.name.clone(),
        vendor: String::new(),
        version: String::new(),
        has_gui: false,
    })
}

/// An insert as saved in a project, from a scanned plugin.
pub fn insert_of(d: &PluginDesc, post: bool) -> Insert {
    Insert {
        format: match d.format {
            Format::Clap => "clap".into(),
            Format::Vst3 => "vst3".into(),
        },
        path: d.path.to_string_lossy().to_string(),
        id: d.id.clone(),
        name: d.name.clone(),
        state: String::new(),
        bypass: false,
        post,
    }
}

/// Load the active inserts of a list (with their states).
pub fn spawn(p: &Project, list: &[&Insert], rate: u32) -> Result<Vec<Remote>, String> {
    let mut v = Vec::new();
    for i in list.iter().filter(|i| !i.bypass) {
        let d = desc(p, i).ok_or_else(|| format!("{}: unknown plugin format", i.name))?;
        let mut r = Remote::spawn(&d, rate as f64, 1024).map_err(|e| format!("{}: {e}", i.name))?;
        if !i.state.is_empty() {
            if let Some(b) = niruhost::state_from_text(&i.state) {
                r.set_state(&b).map_err(|e| format!("{}: {e}", i.name))?;
            }
        }
        v.push(r);
    }
    Ok(v)
}

/// Render through the active inserts of `list` (none: the input as is).
pub fn process(
    p: &Project,
    list: &[&Insert],
    l: Vec<f32>,
    r: Vec<f32>,
    rate: u32,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    if list.iter().all(|i| i.bypass) {
        return Ok((l, r));
    }
    let mut chain = spawn(p, list, rate)?;
    niruhost::render_offline(&mut chain, &l, &r, 1024)
}
