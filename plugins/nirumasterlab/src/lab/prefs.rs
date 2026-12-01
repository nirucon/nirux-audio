//! The app's own choices that belong to the user, not a project: skip
//! the quick start, Pro mode (every tab), the last deliverable bundle and
//! style. Kept in `$XDG_CONFIG_HOME/nirux-audio/nirumasterlab.conf` (or
//! `~/.config/...`) as `key = value` lines.
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prefs {
    /// Open on the Album page instead of the quick start.
    pub skip_quickstart: bool,
    /// Every page has its own tab (else the less used ones are under More).
    pub pro: bool,
    /// The bundle chosen last (`easy::Bundle::key`).
    pub bundle: String,
    /// The style chosen last (`easy::Style::name`).
    pub style: String,
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nirux-audio/nirumasterlab.conf"))
}

impl Prefs {
    pub fn parse(text: &str) -> Prefs {
        let mut p = Prefs::default();
        for l in text.lines() {
            let Some((k, v)) = l.split_once('=') else {
                continue;
            };
            let v = v.trim().trim_matches('"').to_string();
            match k.trim() {
                "skip_quickstart" => p.skip_quickstart = v == "true",
                "pro" => p.pro = v == "true",
                "bundle" => p.bundle = v,
                "style" => p.style = v,
                _ => {}
            }
        }
        p
    }

    pub fn text(&self) -> String {
        format!(
            "# NIRUMASTERLAB: your choices (not a project's)\nskip_quickstart = {}\npro = {}\nbundle = \"{}\"\nstyle = \"{}\"\n",
            self.skip_quickstart, self.pro, self.bundle, self.style
        )
    }
}

static PREFS: Mutex<Option<Prefs>> = Mutex::new(None);

/// The preferences (read once).
pub fn get() -> Prefs {
    let mut g = PREFS.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(|| {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Prefs::parse(&t))
            .unwrap_or_default()
    })
    .clone()
}

/// Change and save them.
pub fn update(f: impl FnOnce(&mut Prefs)) {
    let mut p = get();
    f(&mut p);
    if let Some(file) = path() {
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(std::path::Path::new(".")));
        let tmp = file.with_extension("conf.part");
        if std::fs::write(&tmp, p.text()).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    }
    *PREFS.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip() {
        let p = Prefs {
            skip_quickstart: true,
            pro: false,
            bundle: "lp12".into(),
            style: "Funeral doom".into(),
        };
        assert_eq!(Prefs::parse(&p.text()), p);
        assert_eq!(
            Prefs::parse("junk\npro = true"),
            Prefs {
                pro: true,
                ..Default::default()
            }
        );
    }
}
