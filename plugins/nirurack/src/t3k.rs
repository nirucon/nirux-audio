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
        sync_user_pack(&h)?;
    }
    Ok(added)
}

/// Copy the depot's user pack into this machine's packs folder (as `t3k
/// sync` does: into a side folder, then swapped in).
pub fn sync_user_pack(h: &str) -> Result<(), String> {
    let packs = niruaudio::packs::packs_root().ok_or("no data folder")?;
    std::fs::create_dir_all(&packs).map_err(|e| e.to_string())?;
    let dest = packs.join(USER_PACK);
    let tmp = packs.join(format!("{USER_PACK}.sync"));
    if dest.is_dir() && !tmp.exists() {
        let _ = Command::new("cp")
            .arg("-al")
            .arg(&dest)
            .arg(&tmp)
            .stdin(Stdio::null())
            .status();
    }
    let st = Command::new("rsync")
        .args([
            "-a",
            "--delete",
            "-e",
            "ssh -o BatchMode=yes -o ConnectTimeout=15",
        ])
        .arg(format!("{h}:{DEPOT}/{USER_PACK}/"))
        .arg(format!("{}/", tmp.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "rsync is not installed".to_string())?;
    if !st.success() {
        return Err("copying the user pack failed (rsync)".into());
    }
    let old = packs.join(format!("{USER_PACK}.old"));
    if dest.is_dir() {
        let _ = std::fs::rename(&dest, &old);
    }
    std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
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
}
