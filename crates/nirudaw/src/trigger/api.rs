//! NIRUTRIGGER's shared API (`nirutrigger::api`) as TRIGGER uses it: the
//! types re-exported, and the few things NIRUDAW adds on top (source texts
//! with the CLI's spellings, a hit the user clicks in, hits that play no
//! slot, presets as slot lists, the sample libraries for SOURCE).
pub use nirutrigger::api::{
    detect, lin_db, Classifier, DetectSettings, Features, Hit, KeySettings, MidiNote, Mix, Mode,
    Rendered, Setup, Slot, Source, SynthKind, SLOTS,
};
use nirutrigger::api::{features_of, kit_pieces, kits, library_roots, velocity_of, PEAK_MS};

/// The class of a hit the user left out: it plays no slot.
pub const NONE: u8 = 255;

/// A source text as NIRUTRIGGER reads it (`Source::from_text`): the CLI's
/// `file:PATH` and `folder:PATH` are the path, `synth:tom` is
/// `synth:tomtone`; anything else is kept.
pub fn canon(spec: &str) -> String {
    let t = spec.trim();
    if let Some(k) = t.strip_prefix("synth:").and_then(SynthKind::parse) {
        return Source::Synth(k).to_text();
    }
    for p in ["file:", "folder:"] {
        if let Some(rest) = t.strip_prefix(p) {
            return rest.to_string();
        }
    }
    t.to_string()
}

/// A short upper-case name for a source text, without loading it: SUB,
/// TOM TONE, a kit's piece, a file's or folder's name.
pub fn label_of(spec: &str) -> String {
    let t = canon(spec);
    if let Some(k) = t.strip_prefix("synth:").and_then(SynthKind::parse) {
        return k.name().to_string();
    }
    if let Some((_, piece)) = t.split_once('#') {
        return piece.to_uppercase();
    }
    let base = t
        .strip_prefix("kit:")
        .or(t.strip_prefix("lib:"))
        .unwrap_or(&t);
    std::path::Path::new(base)
        .file_stem()
        .map(|s| s.to_string_lossy().to_uppercase())
        .unwrap_or_else(|| base.to_uppercase())
}

/// Load a source text at `sr`; an error says why it cannot play.
pub fn load(spec: &str, sr: f32) -> Result<Source, String> {
    match Source::from_text(&canon(spec), sr) {
        Source::Off => Err("no source".into()),
        Source::Missing { why, .. } => Err(why),
        s => Ok(s),
    }
}

fn mono_at(audio: &[&[f32]], i: usize) -> f32 {
    if audio.is_empty() {
        return 0.0;
    }
    audio
        .iter()
        .map(|c| c.get(i).copied().unwrap_or(0.0))
        .sum::<f32>()
        / audio.len() as f32
}

/// What the audio sounds like at `pos` (samples).
pub fn features_at(audio: &[&[f32]], sr: f32, pos: f64) -> Features {
    let a = pos.max(0.0).floor() as usize;
    let n = (0.05 * sr) as usize + 2;
    let x: Vec<f32> = (a..a + n).map(|i| mono_at(audio, i)).collect();
    features_of(&x, pos - a as f64, sr)
}

/// A hit the user adds at `pos`: its peak and velocity measured as the
/// detector measures them, its features for the classifier.
pub fn hit_at(audio: &[&[f32]], sr: f32, pos: f64) -> Hit {
    let a = pos.max(0.0) as usize;
    let n = ((PEAK_MS * 0.001 * sr) as usize).max(1);
    let peak = (a..a + n)
        .map(|i| mono_at(audio, i).abs())
        .fold(0.0f32, f32::max);
    Hit {
        pos,
        peak,
        velocity: velocity_of(peak),
        class: None,
        confidence: 1.0,
        features: features_at(audio, sr, pos),
    }
}

/// Whether hit `h` plays slot `k`: an unsorted hit plays every slot, a
/// sorted one its own, a left-out one (`NONE`) none.
pub fn plays(h: &Hit, k: usize) -> bool {
    match h.class {
        None => true,
        Some(c) => c as usize == k,
    }
}

/// The hits as NIRUTRIGGER's slots take them (slot `k` plays class `k`):
/// an unsorted hit once per slot, a left-out one not at all.
pub fn per_slot_hits(hits: &[Hit], slots: usize) -> Vec<Hit> {
    let mut v = Vec::with_capacity(hits.len());
    for h in hits {
        match h.class {
            Some(NONE) => {}
            Some(_) => v.push(*h),
            None => {
                for k in 0..slots {
                    let mut x = *h;
                    x.class = Some(k as u8);
                    v.push(x);
                }
            }
        }
    }
    v
}

/// NIRUTRIGGER's render of `hits` with NIRUDAW's slot rules (`plays`).
pub fn render(
    hits: &[Hit],
    slots: &[Slot],
    original: &[&[f32]],
    sr: f32,
    len: usize,
    mix: Mix,
) -> Rendered {
    let mut slots = slots.to_vec();
    for (k, s) in slots.iter_mut().enumerate() {
        s.class = Some(k as u8);
    }
    let h = per_slot_hits(hits, slots.len());
    nirutrigger::api::render(&h, &slots, original, sr, len, mix)
}

/// A note per hit and slot (`plays`), the loudest hit 127.
pub fn to_midi(hits: &[Hit], notes_per_slot: &[u8], sr: f32) -> Vec<MidiNote> {
    let h = per_slot_hits(hits, notes_per_slot.len());
    nirutrigger::api::to_midi(&h, notes_per_slot, sr)
}

/// A factory preset: its name, its slots that play and whether it splits.
#[derive(Clone, Debug)]
pub struct Preset {
    pub name: String,
    pub slots: Vec<Slot>,
    pub split: bool,
    pub detect: DetectSettings,
}

/// NIRUTRIGGER's factory presets, in menu order.
pub fn presets() -> Vec<Preset> {
    Setup::factory_names()
        .into_iter()
        .filter_map(|n| {
            let s = Setup::factory(&n, 48000.0)?;
            Some(Preset {
                name: n.to_uppercase(),
                slots: s.slots.into_iter().filter(|x| x.source.is_on()).collect(),
                split: s.split,
                detect: s.detect,
            })
        })
        .collect()
}

/// The samples of the libraries for SOURCE (text, name): each piece of
/// the installed NIRUDRUMS kits, and the sample folders in the libraries
/// (`~/Music/Drum-machines`, `~/Music/Samples`) one level down, each a
/// round robin of its samples. Names only: nothing is loaded.
pub fn library() -> Vec<(String, String)> {
    const MOST: usize = 400;
    let mut v: Vec<(String, String)> = Vec::new();
    for (kit, path) in kits() {
        for piece in kit_pieces(&path) {
            v.push((
                format!("kit:{kit}#{piece}"),
                format!("{} {}", kit.to_uppercase(), piece.to_uppercase()),
            ));
        }
    }
    let kits_dir = nirutrigger::api::kits_dir();
    for root in library_roots() {
        if Some(&root) == kits_dir.as_ref() {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut dirs: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs {
            let name = d
                .file_name()
                .map(|s| s.to_string_lossy().to_uppercase())
                .unwrap_or_default();
            v.push((d.to_string_lossy().to_string(), name));
        }
    }
    v.truncate(MOST);
    v
}
