//! 1.19 editx: ACTION CHAINS (Settings > KEYS > NEW ACTION CHAIN): a row
//! of commands from COMMANDS run one after the other from one key or a
//! MIDI control, or (CYCLE) the next step at each press. Kept in
//! `<settings folder>/action-chains.json`, a list of chains with a
//! `name` each (the shape the NIRUDAW library syncs one entry each),
//! next to `keys.toml`. NEW VOCAL TAKE is built in.
use super::keymap::Chord;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chain {
    pub name: String,
    /// The commands (`cmds::run_id`: "key:record", "app:GainStage").
    #[serde(default)]
    pub steps: Vec<String>,
    /// CYCLE: each press runs the next step (round to the first).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cycle: bool,
    /// Its keys ("Ctrl+Alt+V").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
    /// Built in (cannot be deleted; its steps can change).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub builtin: bool,
}

impl Chain {
    pub fn chords(&self) -> Vec<Chord> {
        self.keys.iter().filter_map(|k| Chord::parse(k)).collect()
    }

    /// The MIDI learn name of the chain ("key:chain:NEW VOCAL TAKE"):
    /// a learned control presses it as a key.
    pub fn learn_name(&self) -> String {
        format!("key:chain:{}", self.name)
    }
}

/// NEW VOCAL TAKE: keep the take just sung, then record the next one.
pub fn builtin() -> Vec<Chain> {
    vec![Chain {
        name: "NEW VOCAL TAKE".into(),
        steps: vec!["key:stop_keep".into(), "key:record".into()],
        cycle: false,
        keys: Vec::new(),
        builtin: true,
    }]
}

pub fn path() -> PathBuf {
    crate::controllers::config_dir().join("action-chains.json")
}

/// The chains: the built-in ones (as changed in the file) first, then
/// the file's own.
pub fn load() -> Vec<Chain> {
    let file: Vec<Chain> = std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    merge(file)
}

/// The built-in chains with the file's changes, then the file's chains.
pub fn merge(file: Vec<Chain>) -> Vec<Chain> {
    let mut out = builtin();
    for c in file {
        match out.iter_mut().find(|b| b.builtin && b.name == c.name) {
            Some(b) => {
                b.steps = c.steps;
                b.cycle = c.cycle;
                b.keys = c.keys;
            }
            None if !c.name.trim().is_empty() => {
                let mut c = c;
                c.builtin = false;
                out.push(c);
            }
            None => {}
        }
    }
    out
}

/// What the file keeps: every chain, a built-in one only when changed.
pub fn file_chains(chains: &[Chain]) -> Vec<Chain> {
    let b = builtin();
    chains
        .iter()
        .filter(|c| !c.builtin || !b.contains(c))
        .cloned()
        .collect()
}

pub fn save(chains: &[Chain]) -> Result<(), String> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let text = serde_json::to_string_pretty(&file_chains(chains)).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))
}

/// A free name for a new chain: CHAIN 1, CHAIN 2...
pub fn new_name(chains: &[Chain]) -> String {
    (1..)
        .map(|n| format!("CHAIN {n}"))
        .find(|n| !chains.iter().any(|c| &c.name == n))
        .unwrap_or_default()
}

/// The chain bound to `c`.
pub fn bound(chains: &[Chain], c: &Chord) -> Option<usize> {
    chains.iter().position(|x| x.chords().contains(c))
}

/// The steps one press runs: all of them, or (CYCLE) the one at `pos`
/// and the position after it.
pub fn press(chain: &Chain, pos: usize) -> (Vec<String>, usize) {
    if chain.steps.is_empty() {
        return (Vec::new(), 0);
    }
    if chain.cycle {
        let i = pos % chain.steps.len();
        (vec![chain.steps[i].clone()], (i + 1) % chain.steps.len())
    } else {
        (chain.steps.clone(), 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_chains_merge_with_the_file_and_only_changes_are_kept() {
        let mut v = load_from(vec![]);
        assert_eq!(v[0].name, "NEW VOCAL TAKE");
        assert!(file_chains(&v).is_empty());
        v[0].keys = vec!["Ctrl+Alt+V".into()];
        v.push(Chain {
            name: new_name(&v),
            steps: vec!["key:zoom_in".into(), "key:fit".into()],
            cycle: true,
            keys: vec![],
            builtin: false,
        });
        let f = file_chains(&v);
        assert_eq!(f.len(), 2);
        let text = serde_json::to_string(&f).unwrap();
        let back = merge(serde_json::from_str(&text).unwrap());
        assert_eq!(back, v);
        assert_eq!(back[1].name, "CHAIN 1");
        let c = Chord::parse("Ctrl+Alt+V").unwrap();
        assert_eq!(bound(&back, &c), Some(0));
        assert_eq!(back[0].learn_name(), "key:chain:NEW VOCAL TAKE");
    }

    fn load_from(file: Vec<Chain>) -> Vec<Chain> {
        merge(file)
    }

    #[test]
    fn a_cycle_runs_one_step_per_press_and_goes_round() {
        let c = Chain {
            name: "X".into(),
            steps: vec!["a".into(), "b".into()],
            cycle: true,
            keys: vec![],
            builtin: false,
        };
        assert_eq!(press(&c, 0), (vec!["a".to_string()], 1));
        assert_eq!(press(&c, 1), (vec!["b".to_string()], 0));
        let all = Chain { cycle: false, ..c };
        assert_eq!(press(&all, 1).0.len(), 2);
    }
}
