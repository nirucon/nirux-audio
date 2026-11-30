//! `nirux-audio kits`: make NIRUBEAT kits and NIRUDRUMS SFZ files from a
//! folder of drum machine samples (see `nirubeat::kitgen`).
use nirubeat::kitgen::{self, Options};
use std::path::PathBuf;

const HELP: &str =
    "nirux-audio kits: NIRUBEAT kits and NIRUDRUMS SFZ files from your drum machine samples

  nirux-audio kits [--root DIR] [--dry-run] [--force] [--no-sfz] [--voices] [--explain]

  --root DIR   the collection, ROOT/<Group>/<Machine>/... (default ~/Music/Drum-machines)
  --dry-run    show what would be written, write nothing
  --force      also replace kits you edited (they are kept otherwise)
  --no-sfz     NIRUBEAT kits only, no SFZ files for NIRUDRUMS
  --voices     list the sample each voice got
  --explain    list every file with the role it got and how it measures

Kits go to ~/.local/share/nirux-audio/presets/nirubeat/Vintage <Group>/ and
show up in NIRUBEAT's kit menu under \"Vintage: <Group>\" the next time it
opens. SFZ files go to ~/.local/share/nirux-audio/drumkits/Vintage <Group>/
(NIRUDRUMS: KIT view, KITS). Running it again updates only the kits it made
and nobody changed since.";

fn main() {
    let mut args = std::env::args().skip(1);
    let mut root: Option<PathBuf> = None;
    let (mut force, mut dry, mut sfz, mut voices) = (false, false, true, false);
    let mut explain = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => match args.next() {
                Some(r) => root = Some(PathBuf::from(niruaudio::preset::resolve_path(&r, None))),
                None => {
                    eprintln!("--root needs a folder");
                    std::process::exit(2);
                }
            },
            "--force" => force = true,
            "--dry-run" | "-n" => dry = true,
            "--no-sfz" => sfz = false,
            "--voices" | "-v" => voices = true,
            "--explain" => explain = true,
            "-h" | "--help" | "help" => {
                println!("{HELP}");
                return;
            }
            other => {
                eprintln!("unknown option: {other} (try --help)");
                std::process::exit(2);
            }
        }
    }
    let home = niruaudio::preset::home();
    let root = root
        .or_else(|| home.as_ref().map(|h| h.join("Music/Drum-machines")))
        .unwrap_or_else(|| PathBuf::from("Drum-machines"));
    if !root.is_dir() {
        eprintln!(
            "No folder {}: give the collection with --root DIR",
            root.display()
        );
        std::process::exit(1);
    }
    let (Some(presets), Some(drumkits)) = (
        niruaudio::preset::user_dir("nirubeat"),
        niruaudio::files::library_dir("drumkits"),
    ) else {
        eprintln!("No home folder");
        std::process::exit(1);
    };
    let o = Options {
        root: root.clone(),
        presets: presets.clone(),
        drumkits: drumkits.clone(),
        force,
        dry,
        sfz,
    };
    eprintln!(
        "Reading {} ...",
        niruaudio::preset::portable_path(&root.to_string_lossy())
    );
    let rows = kitgen::run(&o, &mut |name| eprintln!("  {name}"));
    print!("{}", kitgen::table(&rows));
    if voices || explain {
        for r in &rows {
            println!("\n{}", r.kit);
            for (v, f) in &r.voices {
                println!("  {:<11} {f}", nirubeat::params::VOICE_NAMES[*v]);
            }
            if explain {
                println!("  files (* = by sound):");
                for l in &r.explain {
                    println!("    {l}");
                }
            }
        }
    }
    let count = |f: &dyn Fn(&kitgen::Row) -> bool| rows.iter().filter(|r| f(r)).count();
    let kept = count(&|r| r.kit_file == kitgen::Outcome::Kept);
    println!(
        "\n{} kits from {} files{}.",
        rows.len(),
        rows.iter()
            .filter(|r| r.first)
            .map(|r| r.files)
            .sum::<usize>(),
        if dry {
            " (dry run: nothing written)"
        } else {
            ""
        }
    );
    println!(
        "NIRUBEAT kits: {}",
        niruaudio::preset::portable_path(&presets.to_string_lossy())
    );
    if sfz {
        println!(
            "NIRUDRUMS SFZ: {}",
            niruaudio::preset::portable_path(&drumkits.to_string_lossy())
        );
    }
    if kept > 0 {
        println!("{kept} kits you edited were kept; --force replaces them.");
    }
}
