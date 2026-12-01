//! Render a demo album made of generated audio to every deliverable and
//! print the render speed:
//!   cargo run --release -p nirumasterlab-core --example demo -- OUT_DIR [TRACKS] [SECONDS]
use nirumasterlab_core::{params, presets, project, render, wav};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(a.first().map(String::as_str).unwrap_or("nmlab-demo"));
    let tracks: usize = a.get(1).and_then(|v| v.parse().ok()).unwrap_or(4);
    let secs: f32 = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(60.0);
    std::fs::create_dir_all(dir.join("Mixes")).expect("folder");
    let mut p = project::Project::default();
    p.album.title = "Demo Album".into();
    p.album.artist = "Generated".into();
    p.album.year = "2026".into();
    p.album.upc = "0123456789012".into();
    let names = [
        "Procession",
        "Ash Field",
        "Iron Choir",
        "Last Light",
        "Grave Earth",
        "Moor",
    ];
    for i in 0..tracks {
        let rate = 48000;
        let (l, r) = presets::test_mix(rate as f32, secs);
        let f = dir.join(format!("Mixes/{:02} {}.wav", i + 1, names[i % names.len()]));
        wav::write_file(
            &f,
            rate,
            &[&l, &r],
            wav::SampleFormat::Int24,
            &Default::default(),
        )
        .expect("mix");
        p.tracks.push(project::Track {
            file: f.to_string_lossy().to_string(),
            title: names[i % names.len()].into(),
            isrc: format!("SEABC26{:05}", i + 1),
            ..Default::default()
        });
    }
    let v = presets::factory()
        .into_iter()
        .find(|p| p.name == "Doom Weight")
        .expect("preset");
    p.master = v.values;
    p.preset = v.name;
    p.master[params::EQ_PHASE] = 1.0;
    p.deliver.vinyl = true;
    p.deliver.tape = true;
    p.save(&dir.join("Demo.nmlab")).expect("save");
    let prog = render::Progress::default();
    let out = render::render(&p, &prog).expect("render");
    println!(
        "{} s of audio rendered to {} deliverables in {:.1} s: {:.1}x realtime",
        out.audio_seconds,
        out.reports.len(),
        out.wall_seconds,
        out.audio_seconds / out.wall_seconds
    );
    for r in &out.reports {
        println!("{:<8} {}", r.kind, r.verdict().word());
    }
    println!("{}", out.folder.display());
}
