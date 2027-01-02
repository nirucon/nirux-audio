//! For hosts and other code (NIRUDAW's STRIP KITS): the stable role and
//! style ids, the plugin values for a role and style, and LEARN offline
//! on a clip (the same analysis and proposal as the plugin's).
use crate::analysis;
use crate::params::*;
use crate::propose::{propose, Proposal};
pub use crate::targets::{role_index, style_index, ROLE_IDS, STYLE_IDS};

/// The default values with `role` and `style` set (ids as in `ROLE_IDS`
/// and `STYLE_IDS`, or their option names); None for an unknown id.
pub fn values_for(role: &str, style: &str) -> Option<Vec<f32>> {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    v[ROLE] = role_index(role)? as f32;
    v[STYLE] = style_index(style)? as f32;
    Some(v)
}

/// The parameter pairs a host sets over a default state for `role` and
/// `style` (indexes, as NIRUDAW's strip entries take them).
pub fn role_style_params(role: &str, style: &str) -> Option<[(&'static str, f32); 2]> {
    Some([
        ("role", role_index(role)? as f32),
        ("style", style_index(style)? as f32),
    ])
}

/// LEARN on a stereo clip offline: the proposal for `role` and `style`
/// (`own` names an own style when `style` is "own"). None when an id is
/// unknown or the clip has under `learn::MIN_S` seconds of signal.
pub fn learn(
    l: &[f32],
    r: &[f32],
    sr: f32,
    role: &str,
    style: &str,
    own: &str,
) -> Option<Proposal> {
    let (ri, si) = (role_index(role)?, style_index(style)?);
    let mono: Vec<f32> = l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect();
    let (spec, secs) = analysis::analyse(&mono, sr);
    if secs < crate::learn::MIN_S {
        return None;
    }
    let t = crate::styles::target(ri, si, own).0;
    Some(propose(&spec, &t, sr))
}
