//! 1.8.0 master: a macro, one knob (AMOUNT, 0..1) that moves several
//! plugin parameters at once, each from its value at 0 to its value at 1
//! along a curve. The master's character presets (`masters`) keep one
//! each in the project; turning AMOUNT sets the plugins' states (one undo
//! step, a drag merges), so the sound is the plugins' own and renders,
//! freezes and other hosts hear exactly the same.
use crate::model::Project;
use serde::{Deserialize, Serialize};

/// One parameter a macro moves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroMap {
    /// The plugin slot.
    pub slot: u32,
    /// The parameter's key.
    pub param: String,
    /// Its plain value at AMOUNT 0 and at AMOUNT 1.
    pub at0: f32,
    pub at1: f32,
    /// The curve: AMOUNT is raised to this power first (1 straight,
    /// above 1 slow at first).
    #[serde(default = "one")]
    pub curve: f32,
}

fn one() -> f32 {
    1.0
}

impl MacroMap {
    /// The parameter's value at `amount`.
    pub fn value(&self, amount: f32) -> f32 {
        let a = amount.clamp(0.0, 1.0).powf(self.curve.clamp(0.1, 10.0));
        self.at0 + (self.at1 - self.at0) * a
    }
}

/// The new states of the slots `maps` move, with every parameter at its
/// value for `amount`: (slot id, state). Slots that are gone or unknown
/// plugins are left out.
pub fn states(p: &Project, maps: &[MacroMap], amount: f32) -> Vec<(u32, String)> {
    let mut slots: Vec<u32> = Vec::new();
    for m in maps {
        if !slots.contains(&m.slot) {
            slots.push(m.slot);
        }
    }
    slots
        .into_iter()
        .filter_map(|id| {
            let s = p.slot(id)?;
            let e = crate::plugins::find(&s.plugin)?;
            let state = e.with_values(&s.state, |v| {
                let mut v = v.to_vec();
                for m in maps.iter().filter(|m| m.slot == id) {
                    if let Some(i) = e.param(&m.param) {
                        v[i] = m.value(amount);
                    }
                }
                v
            });
            Some((id, state))
        })
        .collect()
}

/// The value parameter `key` of state `state` (plugin `slug`) has, plain.
pub fn param_value(slug: &str, state: &str, key: &str) -> Option<f32> {
    let e = crate::plugins::find(slug)?;
    let i = e.param(key)?;
    let (_, v) = niruaudio::preset::parse(e.params, state);
    v.get(i).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{apply, Op};

    #[test]
    fn a_macro_moves_each_parameter_between_its_ends() {
        let mut p = Project::new("M");
        apply(
            &mut p,
            &Op::AddSlot {
                track: 0,
                plugin: "nirutape".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        )
        .unwrap();
        let id = p.master.fx[0].id;
        let maps = vec![
            MacroMap {
                slot: id,
                param: "drive".into(),
                at0: 10.0,
                at1: 70.0,
                curve: 1.0,
            },
            MacroMap {
                slot: id,
                param: "wow".into(),
                at0: 0.0,
                at1: 40.0,
                curve: 2.0,
            },
        ];
        assert_eq!(maps[1].value(0.5), 10.0);
        let st = states(&p, &maps, 0.5);
        assert_eq!(st.len(), 1, "one state per slot");
        assert_eq!(param_value("nirutape", &st[0].1, "drive"), Some(40.0));
        assert_eq!(param_value("nirutape", &st[0].1, "wow"), Some(10.0));
        let st = states(&p, &maps, 1.0);
        assert_eq!(param_value("nirutape", &st[0].1, "drive"), Some(70.0));
        // A slot that is gone gives nothing.
        let gone: Vec<MacroMap> = maps
            .iter()
            .cloned()
            .map(|mut m| {
                m.slot = 999;
                m
            })
            .collect();
        assert!(states(&p, &gone, 1.0).is_empty());
    }
}
