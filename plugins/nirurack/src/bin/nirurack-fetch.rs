//! nirurack-fetch: NIRURACK's ADD FROM TONE3000 from a terminal.
//!
//!   nirurack-fetch                     run the requests the editor left
//!   nirurack-fetch search QUERY...     search TONE3000's outboard captures
//!   nirurack-fetch add TONE_ID [CAT]   fetch one tone into the user pack
//!                                      (CAT: channel, comp-colour, tape,
//!                                      bus or master; default channel)
//!   nirurack-fetch sync                copy the user pack from the depot
//!
//! It talks to the depot host (nifelheim, or T3K_HOST) over ssh, where
//! `t3k` holds the TONE3000 login; it never sees or prints a token.
use nirurack::catalog::Cat;
use nirurack::t3k;

const USAGE: &str = "usage: nirurack-fetch [search QUERY... | add TONE_ID [CATEGORY] | sync]";

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.first().map(String::as_str) {
        None => t3k::run_requests(&mut |m| println!("{m}")).map(|n| {
            println!("{n} request{} done", if n == 1 { "" } else { "s" });
        }),
        Some("search") if a.len() > 1 => search(&a[1..].join(" ")),
        Some("add") if a.len() > 1 => add(&a[1], a.get(2).map(String::as_str)),
        Some("sync") => {
            let h = t3k::host();
            t3k::sync_user_pack(&h).map(|done| println!("{}", done.say(&h)))
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = r {
        eprintln!("nirurack-fetch: {e}");
        std::process::exit(1);
    }
}

fn search(q: &str) -> Result<(), String> {
    t3k::search(q);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let s = t3k::state();
        if let t3k::Reach::Off(why) = s.reach {
            return Err(why);
        }
        if !s.searching {
            for h in &s.hits {
                println!(
                    "{:>7}  {}  (by {}, {})",
                    h.id, h.title, h.creator, h.license
                );
            }
            println!("{}", s.note);
            return Ok(());
        }
    }
}

fn add(id: &str, cat: Option<&str>) -> Result<(), String> {
    let id: u64 = id.parse().map_err(|_| format!("not a tone id: {id}"))?;
    let cat = match cat {
        Some(c) => Cat::parse(c).ok_or(format!("not a category: {c}"))?,
        None => Cat::Channel,
    };
    let dir = t3k::requests_dir().ok_or("no data folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join(format!("{id}.toml")),
        format!("tone_id = {id}\ncategory = \"{}\"\n", cat.key()),
    )
    .map_err(|e| e.to_string())?;
    let n = t3k::run_requests(&mut |m| println!("{m}"))?;
    println!("{n} added");
    Ok(())
}
