//! ADD FROM TONE3000: search TONE3000's outboard captures and add one to
//! the rack, off the audio thread and off the editor's thread.
//!
//! Only the depot host (nifelheim, or `T3K_HOST`) holds the TONE3000
//! login: a search runs `t3k search QUERY --gear outboard --json` there
//! over ssh. Picking a result writes a request
//! (`~/.local/share/nirux-audio/rack/requests/<tone>.toml`); the request
//! runs `t3k rack-add TONE --category CAT` there, which fetches that one
//! tone's captures into the depot pack `nirurack-user` (only what was
//! asked for: no catalog mirroring, nothing redistributed), and the pack
//! is copied back into `~/.local/share/nirux-audio/packs/nirurack-user`.
//! The `nirurack-fetch` tool runs requests left behind (the editor was
//! closed meanwhile). Nothing here prints or logs a token: the token never
//! leaves the depot host and t3k never prints it.
//!
//! Off-line (ssh does not reach the host, or t3k is not there) the browser
//! shows why and the rest of the rack works as before.
use crate::catalog::{Cat, USER_PACK};
use niruaudio::engines::nam::json::{self, Json};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// The depot on the host.
pub const DEPOT: &str = "/srv/nirurig/packs";

/// The host that holds the TONE3000 login ("" or "off": the feature is
/// off, as in tests).
pub fn host() -> String {
    std::env::var("T3K_HOST").unwrap_or_else(|_| "nifelheim".into())
}

fn enabled() -> Result<String, String> {
    if std::env::var_os("NIRURACK_T3K_OFF").is_some() {
        return Err("ADD FROM TONE3000 is turned off here".into());
    }
    let h = host();
    if h.is_empty() || h == "off" {
        return Err("ADD FROM TONE3000 is turned off here (T3K_HOST)".into());
    }
    if !h
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_.@".contains(c))
    {
        return Err("T3K_HOST is not a host name".into());
    }
    Ok(h)
}

/// One search result.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub id: u64,
    pub title: String,
    pub creator: String,
    pub license: String,
    pub downloads: u64,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reach {
    Unknown,
    Checking,
    Ready,
    Off(String),
}

#[derive(Clone, Debug)]
pub struct State {
    pub reach: Reach,
    pub searching: bool,
    pub query: String,
    pub hits: Vec<Hit>,
    pub total: String,
    /// The last thing to tell (a search's end, a request's progress).
    pub note: String,
    /// Requests running now: tone ids.
    pub running: Vec<u64>,
    pub gen: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    reach: Reach::Unknown,
    searching: false,
    query: String::new(),
    hits: Vec::new(),
    total: String::new(),
    note: String::new(),
    running: Vec::new(),
    gen: 0,
});

pub fn state() -> State {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn with(f: impl FnOnce(&mut State)) {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut s);
    s.gen += 1;
}

fn ssh(host: &str) -> Command {
    let mut c = Command::new("ssh");
    c.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=6",
        "-o",
        "ServerAliveInterval=10",
        host,
    ]);
    c.stdin(Stdio::null());
    c
}

/// A text quoted for the remote shell; only plain characters kept.
pub fn quote(s: &str) -> String {
    let clean: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -.+&'".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("'{}'", clean.replace('\'', "'\\''"))
}

/// Look whether the host answers and has t3k (once per process, again
/// after a failure when asked).
pub fn check(again: bool) {
    let start = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let go = matches!(s.reach, Reach::Unknown) || (again && matches!(s.reach, Reach::Off(_)));
        if go {
            s.reach = Reach::Checking;
            s.gen += 1;
        }
        go
    };
    if !start {
        return;
    }
    let h = match enabled() {
        Ok(h) => h,
        Err(e) => {
            with(|s| s.reach = Reach::Off(e));
            return;
        }
    };
    let _ = std::thread::Builder::new()
        .name("nirurack-t3k".into())
        .spawn(move || {
            let r = ssh(&h)
                .arg("test -x ~/.local/bin/t3k && echo t3k-ok")
                .stderr(Stdio::null())
                .output();
            let reach = match r {
                Ok(o) if String::from_utf8_lossy(&o.stdout).contains("t3k-ok") => Reach::Ready,
                Ok(o)
                    if o.status.code() == Some(255)
                        || o.stdout.is_empty() && !o.status.success() =>
                {
                    Reach::Off(format!("{h} does not answer (off-line?)"))
                }
                Ok(_) => Reach::Off(format!("t3k is not installed on {h}")),
                Err(_) => Reach::Off("ssh is not installed".into()),
            };
            with(|s| s.reach = reach);
        });
}

/// Parse `t3k search --json` lines (and its last "(N hits)" line).
pub fn parse_hits(out: &str) -> (Vec<Hit>, String) {
    let mut hits = Vec::new();
    let mut total = String::new();
    for line in out.lines() {
        let l = line.trim();
        if l.starts_with('(') && l.ends_with("hits)") {
            total = l.trim_matches(['(', ')']).to_string();
            continue;
        }
        if !l.starts_with('{') {
            continue;
        }
        let Ok(j) = json::parse(l) else {
            continue;
        };
        let s = |k: &str| j.field(k).and_then(Json::as_str).unwrap_or("").to_string();
        let n = |k: &str| j.field(k).and_then(Json::as_f64).unwrap_or(0.0).max(0.0) as u64;
        let id = n("id");
        if id == 0 {
            continue;
        }
        hits.push(Hit {
            id,
            title: crate::catalog::plain(&s("title")),
            creator: s("creator"),
            license: s("license"),
            downloads: n("downloads"),
            url: s("url"),
        });
    }
    (hits, total)
}

/// Search TONE3000's outboard captures (in the background).
pub fn search(query: &str) {
    let q = query.trim().to_string();
    if q.is_empty() {
        return;
    }
    let h = match enabled() {
        Ok(h) => h,
        Err(e) => {
            with(|s| s.reach = Reach::Off(e));
            return;
        }
    };
    with(|s| {
        s.searching = true;
        s.query = q.clone();
        s.note = format!("Searching TONE3000 for \"{q}\"...");
    });
    let _ = std::thread::Builder::new()
        .name("nirurack-t3k".into())
        .spawn(move || {
            let cmd = format!(
                "~/.local/bin/t3k search {} --gear outboard --n 25 --json",
                quote(&q)
            );
            let r = ssh(&h).arg(cmd).stderr(Stdio::piped()).output();
            with(|s| {
                s.searching = false;
                match r {
                    Ok(o) if o.status.success() => {
                        let out = String::from_utf8_lossy(&o.stdout);
                        let (hits, total) = parse_hits(&out);
                        s.note = if hits.is_empty() && too_old(&out) {
                            format!("t3k on {h} is too old (no --json): update it")
                        } else if hits.is_empty() {
                            format!("Nothing found for \"{q}\"")
                        } else {
                            format!(
                                "{} for \"{q}\" (outboard only)",
                                if total.is_empty() {
                                    format!("{} hits", hits.len())
                                } else {
                                    total.clone()
                                }
                            )
                        };
                        s.hits = hits;
                        s.total = total;
                    }
                    Ok(o) if o.status.code() == Some(255) => {
                        s.reach = Reach::Off(format!("{h} does not answer (off-line?)"));
                        s.note.clear();
                    }
                    Ok(o) => {
                        let e = String::from_utf8_lossy(&o.stderr);
                        s.note = format!("The search failed: {}", short(&e));
                    }
                    Err(_) => s.reach = Reach::Off("ssh is not installed".into()),
                }
            });
        });
}

/// A table, not JSON lines: a t3k from before NIRURACK.
pub fn too_old(out: &str) -> bool {
    out.lines()
        .map(str::trim)
        .any(|l| !l.is_empty() && !l.starts_with('{') && !l.starts_with('('))
}

fn short(e: &str) -> String {
    let line = e
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("no answer");
    let t: String = line.chars().take(80).collect();
    t
}

/// A category guessed from a tone's title (the user moves nothing; the
/// browser's search finds a unit anyway).
pub fn guess_category(title: &str) -> Cat {
    let t = title.to_ascii_lowercase();
    let has = |ws: &[&str]| ws.iter().any(|w| t.contains(w));
    if has(&[
        "compress",
        "1176",
        "la-2a",
        "la2a",
        "limiter",
        "opto",
        "fet ",
        "vari-mu",
        "distressor",
    ]) {
        Cat::CompColour
    } else if has(&["tape", "cassette", "studer", "ampex", "reel", "portastudio"]) {
        Cat::Tape
    } else if has(&[
        "master",
        "mastering",
        "pultec",
        "eq",
        "exciter",
        "vitalizer",
    ]) {
        Cat::Master
    } else if has(&["bus", "summing", "glue", "console"]) {
        Cat::Bus
    } else {
        Cat::Channel
    }
}

pub fn requests_dir() -> Option<PathBuf> {
    niruaudio::packs::data_root().map(|d| d.join("rack").join("requests"))
}

/// Write a request for tone `hit` (category `cat`) and run the requests.
pub fn request(hit: &Hit, cat: Cat) -> Result<(), String> {
    enabled()?;
    let dir = requests_dir().ok_or("no data folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = format!(
        "# A NIRURACK request: fetch this TONE3000 tone into the pack {USER_PACK}.\ntone_id = {}\ncategory = \"{}\"\ntitle = \"{}\"\n",
        hit.id,
        cat.key(),
        hit.title.replace(['"', '\\'], "")
    );
    std::fs::write(dir.join(format!("{}.toml", hit.id)), text).map_err(|e| e.to_string())?;
    with(|s| {
        if !s.running.contains(&hit.id) {
            s.running.push(hit.id);
        }
        s.note = format!("Adding \"{}\"...", hit.title);
    });
    let _ = std::thread::Builder::new()
        .name("nirurack-t3k".into())
        .spawn(|| {
            let r = run_requests(&mut |m| with(|s| s.note = m.to_string()));
            with(|s| {
                s.running.clear();
                s.note = match r {
                    Ok(0) => s.note.clone(),
                    Ok(n) => format!(
                        "Added {n} unit{} to USER: {}",
                        if n == 1 { "" } else { "s" },
                        USER_PACK
                    ),
                    Err(e) => e,
                };
            });
            crate::catalog::refresh();
        });
    Ok(())
}

/// A request file: (tone id, category key).
pub fn read_request(text: &str) -> Option<(u64, String)> {
    let mut id = None;
    let mut cat = "channel".to_string();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim().trim_matches('"');
        match k.trim() {
            "tone_id" => id = v.parse::<u64>().ok(),
            "category" if Cat::parse(v).is_some() => cat = Cat::parse(v)?.key().to_string(),
            _ => {}
        }
    }
    Some((id?, cat))
}

/// Run every waiting request: each tone added to the depot's user pack
/// on the host, then the pack copied here. Returns how many were added.
pub fn run_requests(say: &mut dyn FnMut(&str)) -> Result<usize, String> {
    let h = enabled()?;
    let dir = requests_dir().ok_or("no data folder")?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "toml"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let mut added = 0;
    for f in files {
        let Some((id, cat)) = std::fs::read_to_string(&f)
            .ok()
            .and_then(|t| read_request(&t))
        else {
            let _ = std::fs::remove_file(&f);
            continue;
        };
        say(&format!("Fetching tone {id} on {h}..."));
        let o = ssh(&h)
            .arg(format!("~/.local/bin/t3k rack-add {id} --category {cat}"))
            .stderr(Stdio::piped())
            .output()
            .map_err(|_| "ssh is not installed".to_string())?;
        if o.status.code() == Some(255) {
            return Err(format!(
                "{h} does not answer (off-line?): the request waits"
            ));
        }
        if !o.status.success() {
            let e = String::from_utf8_lossy(&o.stderr);
            if e.contains("usage") || e.contains("t3k search QUERY") {
                return Err(format!("t3k on {h} is too old (no rack-add): update it"));
            }
            return Err(format!("Tone {id}: {}", short(&e)));
        }
        let _ = std::fs::remove_file(&f);
        added += 1;
    }
    if added > 0 {
        say("Copying the user pack here...");
        let done = sync_user_pack(&h)?;
        if done == Synced::NoUserUnits {
            say(&done.say(&h));
        }
    }
    Ok(added)
}

/// What became of `sync_user_pack`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synced {
    /// The depot's user pack copied here.
    Copied,
    /// The depot has no user pack yet (nothing was ever added from
    /// TONE3000): nothing to copy, nothing here changed.
    NoUserUnits,
}

impl Synced {
    /// What `nirurack-fetch sync` prints.
    pub fn say(self, host: &str) -> String {
        match self {
            Synced::Copied => "synced".into(),
            Synced::NoUserUnits => {
                format!("no user units on {host} yet: nothing to copy (ADD FROM TONE3000 adds one)")
            }
        }
    }
}

/// Whether a folder is on the depot host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    There,
    Missing,
    /// The host does not answer, or the check failed: why.
    Failed(String),
}

/// 1.0.1: the depot host, as `sync_user_pack` sees it (ssh and rsync;
/// a fake in tests).
pub trait Depot {
    /// Is folder `path` on host `h`?
    fn probe(&mut self, h: &str, path: &str) -> Probe;
    /// Copy `h:src/` into `dest/` (as `rsync -a --delete`).
    fn copy(&mut self, h: &str, src: &str, dest: &std::path::Path) -> Result<(), String>;
}

/// The real depot: ssh and rsync.
struct SshDepot;

impl Depot for SshDepot {
    fn probe(&mut self, h: &str, path: &str) -> Probe {
        let o = ssh(h)
            .arg(format!("test -d {}", quote_path(path)))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();
        match o {
            Err(_) => Probe::Failed("ssh is not installed".into()),
            Ok(o) => probe_answer(h, o.status.code(), &String::from_utf8_lossy(&o.stderr)),
        }
    }

    fn copy(&mut self, h: &str, src: &str, dest: &std::path::Path) -> Result<(), String> {
        let o = Command::new("rsync")
            .args([
                "-a",
                "--delete",
                "-e",
                "ssh -o BatchMode=yes -o ConnectTimeout=15",
            ])
            .arg(format!("{h}:{src}/"))
            .arg(format!("{}/", dest.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|_| "rsync is not installed".to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            Err(format!(
                "copying the user pack from {h} failed (rsync {}): {}",
                o.status.code().unwrap_or(-1),
                short(&String::from_utf8_lossy(&o.stderr))
            ))
        }
    }
}

/// A depot path quoted for the remote shell (it is ours: plain
/// characters only, so this never meets anything odd).
fn quote_path(p: &str) -> String {
    format!("'{}'", p.replace('\'', "'\\''"))
}

/// What `ssh HOST test -d PATH` answered: 0 there, 1 not there, 255 ssh
/// itself failed (the host does not answer, or refuses the key).
pub fn probe_answer(h: &str, code: Option<i32>, stderr: &str) -> Probe {
    match code {
        Some(0) => Probe::There,
        Some(1) => Probe::Missing,
        Some(255) => Probe::Failed(format!(
            "{h} does not answer (off-line?): {}",
            short(stderr)
        )),
        c => Probe::Failed(format!(
            "checking the depot on {h} failed (code {}): {}",
            c.unwrap_or(-1),
            short(stderr)
        )),
    }
}

/// Copy the depot's user pack into this machine's packs folder (as `t3k
/// sync` does: into a side folder, then swapped in). 1.0.1: a depot
/// without a user pack yet is no error (nothing to copy, the folder here
/// is left as it is); a host that does not answer is, with why. The side
/// folder never stays behind.
pub fn sync_user_pack(h: &str) -> Result<Synced, String> {
    let packs = niruaudio::packs::packs_root().ok_or("no data folder")?;
    sync_user_pack_with(h, &packs, &mut SshDepot)
}

/// `sync_user_pack` into `packs` through `depot`.
pub fn sync_user_pack_with(
    h: &str,
    packs: &std::path::Path,
    depot: &mut dyn Depot,
) -> Result<Synced, String> {
    let src = format!("{DEPOT}/{USER_PACK}");
    match depot.probe(h, &src) {
        Probe::There => {}
        Probe::Missing => return Ok(Synced::NoUserUnits),
        Probe::Failed(why) => return Err(why),
    }
    std::fs::create_dir_all(packs).map_err(|e| e.to_string())?;
    let dest = packs.join(USER_PACK);
    let tmp = packs.join(format!("{USER_PACK}.sync"));
    // A side folder an interrupted sync left: start again from here.
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp).map_err(|e| e.to_string())?;
    }
    if dest.is_dir() {
        // Hard links: rsync then sends only what changed.
        let _ = Command::new("cp")
            .arg("-al")
            .arg(&dest)
            .arg(&tmp)
            .stdin(Stdio::null())
            .status();
    }
    if let Err(e) = depot.copy(h, &src, &tmp) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let old = packs.join(format!("{USER_PACK}.old"));
    if dest.is_dir() {
        let _ = std::fs::remove_dir_all(&old);
        let _ = std::fs::rename(&dest, &old);
    }
    if let Err(e) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_dir_all(&tmp);
        if old.is_dir() && !dest.exists() {
            let _ = std::fs::rename(&old, &dest);
        }
        return Err(e.to_string());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(Synced::Copied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_hits_parse() {
        let out = r#"{"id": 78376, "title": "Neve 1073 + 1176 Rev F \u2013 Sweet", "gear": "outboard", "license": "t3k", "downloads": 12606, "creator": "chipbeatsmusic", "url": "https://www.tone3000.com/tones/x-78376"}
{"id": 71281, "title": "Urei 1176", "license": "cc-by", "downloads": 6964, "creator": "tsc", "url": ""}
not json
(21 hits)"#;
        let (h, total) = parse_hits(out);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].id, 78376);
        assert_eq!(h[0].creator, "chipbeatsmusic");
        assert_eq!(h[1].license, "cc-by");
        assert_eq!(total, "21 hits");
        assert!(!too_old(out.replace("not json\n", "").as_str()));
        assert!(too_old(
            "  78376  Neve 1073  outboard t3k dl 12606  by x\n(21 hits)"
        ));
    }

    #[test]
    fn quoting_keeps_the_shell_out() {
        assert_eq!(quote("la-2a"), "'la-2a'");
        assert_eq!(quote("x; rm -rf ~ $(id)"), "'x rm -rf id'");
        assert_eq!(quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn requests_read_back() {
        let t = "tone_id = 78376\ncategory = \"comp-colour\"\ntitle = \"x\"\n";
        assert_eq!(read_request(t), Some((78376, "comp-colour".into())));
        assert_eq!(read_request("category = \"tape\""), None);
        assert_eq!(
            read_request("tone_id = 5\ncategory = \"; rm\""),
            Some((5, "channel".into()))
        );
    }

    #[test]
    fn categories_are_guessed() {
        assert_eq!(guess_category("Teletronix LA-2A"), Cat::CompColour);
        assert_eq!(guess_category("Studer A80 tape"), Cat::Tape);
        assert_eq!(guess_category("Pultec EQP-1A"), Cat::Master);
        assert_eq!(guess_category("SSL Bus"), Cat::Bus);
        assert_eq!(guess_category("Neve 1073"), Cat::Channel);
    }

    /// 1.0.1: a fake depot host.
    struct Fake {
        probe: Probe,
        /// The files the depot's user pack holds (copied on `copy`), or
        /// the copy's error.
        copy: Result<Vec<(&'static str, &'static str)>, String>,
        copied: usize,
    }

    impl Depot for Fake {
        fn probe(&mut self, _h: &str, path: &str) -> Probe {
            assert_eq!(path, format!("{DEPOT}/{USER_PACK}"));
            self.probe.clone()
        }
        fn copy(&mut self, _h: &str, _src: &str, dest: &std::path::Path) -> Result<(), String> {
            self.copied += 1;
            let files = self.copy.clone()?;
            // As rsync --delete: the folder becomes the depot's.
            std::fs::create_dir_all(dest).unwrap();
            for e in std::fs::read_dir(dest).unwrap().flatten() {
                std::fs::remove_file(e.path()).unwrap();
            }
            for (n, t) in files {
                std::fs::write(dest.join(n), t).unwrap();
            }
            Ok(())
        }
    }

    fn packs_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nirurack-sync-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn names(d: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d)
            .map(|r| {
                r.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    #[test]
    fn a_depot_without_a_user_pack_syncs_quietly() {
        let d = packs_dir("none");
        let mut f = Fake {
            probe: Probe::Missing,
            copy: Err("never".into()),
            copied: 0,
        };
        assert_eq!(
            sync_user_pack_with("nifelheim", &d, &mut f),
            Ok(Synced::NoUserUnits)
        );
        assert_eq!(f.copied, 0, "no rsync of a folder that is not there");
        assert!(!d.join(format!("{USER_PACK}.sync")).exists());
        assert!(Synced::NoUserUnits
            .say("nifelheim")
            .contains("no user units"));
        // A user pack here already is left as it is.
        std::fs::create_dir_all(d.join(USER_PACK)).unwrap();
        std::fs::write(d.join(USER_PACK).join("a.nam"), "x").unwrap();
        assert_eq!(
            sync_user_pack_with("nifelheim", &d, &mut f),
            Ok(Synced::NoUserUnits)
        );
        assert_eq!(names(&d.join(USER_PACK)), vec!["a.nam"]);
        assert_eq!(names(&d), vec![USER_PACK.to_string()]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_unreachable_depot_fails_clearly_and_leaves_nothing() {
        let d = packs_dir("off");
        std::fs::create_dir_all(d.join(USER_PACK)).unwrap();
        std::fs::write(d.join(USER_PACK).join("a.nam"), "x").unwrap();
        let mut f = Fake {
            probe: probe_answer(
                "nifelheim",
                Some(255),
                "ssh: connect to host nifelheim port 22: No route to host",
            ),
            copy: Err("never".into()),
            copied: 0,
        };
        let e = sync_user_pack_with("nifelheim", &d, &mut f).unwrap_err();
        assert!(e.contains("nifelheim does not answer"), "{e}");
        assert!(e.contains("No route to host"), "{e}");
        assert_eq!(f.copied, 0);
        assert_eq!(names(&d), vec![USER_PACK.to_string()], "no side folder");
        assert_eq!(names(&d.join(USER_PACK)), vec!["a.nam"], "kept");
        // The other answers of `test -d`.
        assert_eq!(probe_answer("h", Some(0), ""), Probe::There);
        assert_eq!(probe_answer("h", Some(1), ""), Probe::Missing);
        assert!(
            matches!(probe_answer("h", Some(127), "t: not found"), Probe::Failed(w) if w.contains("code 127"))
        );
        assert!(matches!(probe_answer("h", None, ""), Probe::Failed(_)));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_failed_copy_leaves_no_side_folder_and_keeps_the_old_pack() {
        let d = packs_dir("fail");
        std::fs::create_dir_all(d.join(USER_PACK)).unwrap();
        std::fs::write(d.join(USER_PACK).join("a.nam"), "x").unwrap();
        // A side folder an interrupted sync left behind.
        std::fs::create_dir_all(d.join(format!("{USER_PACK}.sync"))).unwrap();
        let mut f = Fake {
            probe: Probe::There,
            copy: Err("copying the user pack from nifelheim failed (rsync 12)".into()),
            copied: 0,
        };
        let e = sync_user_pack_with("nifelheim", &d, &mut f).unwrap_err();
        assert!(e.contains("rsync 12"), "{e}");
        assert_eq!(names(&d), vec![USER_PACK.to_string()]);
        assert_eq!(names(&d.join(USER_PACK)), vec!["a.nam"]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_depot_user_pack_is_copied_in() {
        let d = packs_dir("copy");
        let mut f = Fake {
            probe: Probe::There,
            copy: Ok(vec![("unit.toml", "u"), ("b.nam", "y")]),
            copied: 0,
        };
        // The first time: no pack here yet.
        assert_eq!(
            sync_user_pack_with("nifelheim", &d, &mut f),
            Ok(Synced::Copied)
        );
        assert_eq!(names(&d.join(USER_PACK)), vec!["b.nam", "unit.toml"]);
        // Again over an old pack (a stale side folder too): swapped in.
        std::fs::write(d.join(USER_PACK).join("gone.nam"), "z").unwrap();
        std::fs::create_dir_all(d.join(format!("{USER_PACK}.sync"))).unwrap();
        assert_eq!(
            sync_user_pack_with("nifelheim", &d, &mut f),
            Ok(Synced::Copied)
        );
        assert_eq!(names(&d.join(USER_PACK)), vec!["b.nam", "unit.toml"]);
        assert_eq!(names(&d), vec![USER_PACK.to_string()]);
        let _ = std::fs::remove_dir_all(d);
    }
}
