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

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's own plugins as inserts (CI: `NIRUHOST_TEST_PLUGINS` is
    /// the bundle folder): a track insert and album inserts before and
    /// after the chain go through a full render, in time.
    #[test]
    fn renders_through_nirux_plugins() {
        let Some(dist) = std::env::var_os("NIRUHOST_TEST_PLUGINS").map(std::path::PathBuf::from)
        else {
            eprintln!("skipped: NIRUHOST_TEST_PLUGINS is not set");
            return;
        };
        let eq = dist.join("NIRUEQ.clap");
        let tape = dist.join("NIRUTAPE.vst3");
        if !eq.exists() || !tape.exists() {
            eprintln!(
                "skipped: no NIRUEQ.clap or NIRUTAPE.vst3 in {}",
                dist.display()
            );
            return;
        }
        let found = niruhost::scan_paths(
            std::slice::from_ref(&dist),
            &std::env::temp_dir().join(format!("nmlab-ins-cache-{}", std::process::id())),
            true,
            &|_, _, _| {},
        );
        let pick = |name: &str, fmt: Format| {
            found
                .plugins
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(name) && d.format == fmt)
                .cloned()
                .expect("plugin scanned")
        };
        let dir = std::env::temp_dir().join(format!("nmlab-ins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (l, r) = crate::presets::test_mix(48000.0, 4.0);
        let f = dir.join("mix.wav");
        crate::wav::write_file(
            &f,
            48000,
            &[&l, &r],
            crate::wav::SampleFormat::Float32,
            &Default::default(),
        )
        .unwrap();
        let mut p = Project::default();
        let mut t = crate::project::Track {
            file: f.to_string_lossy().to_string(),
            gap: 0.0,
            ..Default::default()
        };
        t.inserts
            .push(insert_of(&pick("NIRUEQ", Format::Clap), false));
        p.tracks.push(t);
        p.inserts
            .push(insert_of(&pick("NIRUTAPE", Format::Vst3), false));
        p.inserts
            .push(insert_of(&pick("NIRUEQ", Format::Clap), true));
        p.deliver.cd = false;
        p.deliver.mp3 = false;
        p.deliver.flac = false;
        p.path = Some(dir.join("p.nmlab"));
        // The track's insert keeps the length (latency compensated).
        let (a, _, _) = crate::timeline::compose_track(&p, 0).unwrap();
        assert_eq!(a.len(), l.len());
        let out = crate::render::render(&p, &crate::render::Progress::default()).unwrap();
        assert!(out.folder.join("Digital").read_dir().unwrap().count() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
