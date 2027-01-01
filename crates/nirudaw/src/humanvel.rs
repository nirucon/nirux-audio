//! 1.17 human velocities: how hard a drummer plays a hit written now.
//!
//! New hits (drawn in the drum grid, or written by DRUMMER) get the
//! velocity a player would give them instead of one flat value: the
//! downbeat and the backbeat speak, hats and rides are softer off the
//! beat, ghost notes stay low, accents stand out, with a small variation
//! that is the same every time for the same clip, place and drum (so a
//! test, an undo and a redo write the same notes). Existing notes are
//! never touched, and VEL 100 (a fixed velocity) stays one click away.
//!
//! FEEL is playback: it shapes velocities and timing as the band plays,
//! without writing. So a track that plays with FEEL gets the plain
//! written values (no accents by place, no variation): the accents come
//! from FEEL once, not twice.
use crate::feel::Role;
use crate::model::{Project, Track};

/// What the written hit is meant to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Normal,
    Accent,
    Ghost,
}

/// A drum's role for human velocities: the track's (FEEL's guess, by
/// plugin, name, sample or piece), or the key's on a whole kit. An open
/// hi-hat is `(Role::Hihat, true)`.
pub fn role_for(t: &Track, key: u8) -> (Role, bool) {
    let role = match crate::feel::suggest_role(t) {
        Some(Role::Kit) | None => crate::feel::kit_key_role(t, key),
        Some(r) => r,
    };
    (role, role == Role::Hihat && key == 46)
}

/// Whether the track plays with FEEL now (plain written values then).
pub fn with_feel(p: &Project, t: &Track) -> bool {
    p.feel.as_ref().is_some_and(|f| f.on) && crate::feel::track_role(t).is_some()
}

/// The place in the bar: 3 the downbeat, 2 a beat, 1 an eighth between,
/// 0 a sixteenth or finer. `pos` is beats from the bar's start.
fn place(pos: f64) -> usize {
    let near = |x: f64| (x - x.round()).abs() < 1e-3;
    if pos.abs() < 1e-3 {
        3
    } else if near(pos) {
        2
    } else if near(pos * 2.0) {
        1
    } else {
        0
    }
}

/// A small, steady variation (-4..=4) for one hit.
fn wobble(seed: u64, pos: f64, key: u8) -> i32 {
    let mut z = seed
        ^ ((pos * 960.0).round() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (key as u64) << 56;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z % 9) as i32 - 4
}

/// The velocity of a new hit of `role` (`open`: an open hi-hat) at `pos`
/// beats from the start of its bar, with `beat` the beat it is in
/// (0-based, the backbeat is 1 and 3 in 4/4). `plain`: the track plays
/// with FEEL (no accents by place, no variation). `seed`: the same hit
/// in the same clip gets the same velocity.
pub fn velocity(
    role: Role,
    open: bool,
    pos: f64,
    beat: u32,
    class: Class,
    plain: bool,
    seed: u64,
) -> u8 {
    if plain {
        return match class {
            Class::Normal => 100,
            Class::Accent => 124,
            Class::Ghost => 38,
        };
    }
    let p = place(pos);
    let backbeat = p >= 2 && beat % 2 == 1;
    let base: i32 = match role {
        Role::Kick => [92, 98, 104, 112][p],
        Role::Snare if backbeat => 112,
        Role::Snare => [82, 90, 100, 104][p],
        Role::Hihat if open => [84, 88, 96, 104][p],
        Role::Hihat => [62, 74, 88, 96][p],
        Role::Ride => [68, 78, 90, 98][p],
        Role::Toms => [88, 94, 100, 106][p],
        Role::Cymbal => [104, 108, 112, 118][p],
        _ => [88, 94, 100, 106][p],
    };
    let v = match class {
        Class::Normal => base + wobble(seed, pos, role as u8),
        Class::Accent => (base + 14).max(118) + wobble(seed, pos, role as u8) / 2,
        Class::Ghost => 38 + wobble(seed, pos, role as u8),
    };
    v.clamp(1, 127) as u8
}

/// `velocity` for a hit of track `t` with key `key` at absolute beat
/// `at` (the bar and beat from the tempo map).
pub fn for_hit(
    p: &Project,
    tm: &crate::tempo::TempoMap,
    t: &Track,
    key: u8,
    at: f64,
    class: Class,
    seed: u64,
) -> u8 {
    let (role, open) = role_for(t, key);
    let (bar, beat, _) = tm.bar_of(at.max(0.0));
    let pos = at.max(0.0) - tm.bar_start(bar);
    velocity(role, open, pos, beat, class, with_feel(p, t), seed)
}

/// The class a DRUMMER pattern's velocity stands for (None: a velocity
/// shaped already, as fills and rules write them: kept).
pub fn class_of(vel: u8) -> Option<Class> {
    use crate::drummer::grooves::{VEL_ACCENT, VEL_GHOST, VEL_HIT};
    match vel {
        VEL_HIT => Some(Class::Normal),
        VEL_ACCENT => Some(Class::Accent),
        VEL_GHOST => Some(Class::Ghost),
        _ => None,
    }
}

/// A DRUMMER hit's role.
pub fn drummer_role(d: crate::drummer::Drum, a: crate::drummer::Art) -> (Role, bool) {
    use crate::drummer::{Art, Drum};
    match d {
        Drum::Kick => (Role::Kick, false),
        Drum::Snare => (Role::Snare, false),
        Drum::Hihat => (
            Role::Hihat,
            matches!(a, Art::Open | Art::HalfOpen | Art::FootSplash),
        ),
        Drum::Ride => (Role::Ride, false),
        Drum::Tom => (Role::Toms, false),
        Drum::Cymbal => (Role::Cymbal, false),
        Drum::Perc => (Role::Toms, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(role: Role, pos: f64, class: Class) -> u8 {
        let beat = pos.floor() as u32;
        velocity(role, false, pos, beat, class, false, 7)
    }

    /// A rock bar: the downbeat kick and the backbeat snare speak, hats
    /// are softer off the beat, ghosts stay low, every value in 1..=127,
    /// and the same hit always gets the same velocity.
    #[test]
    fn hits_get_a_players_velocities() {
        assert!(v(Role::Kick, 0.0, Class::Normal) > v(Role::Kick, 2.5, Class::Normal));
        assert!(v(Role::Snare, 1.0, Class::Normal) >= 108);
        assert!(v(Role::Snare, 1.0, Class::Normal) > v(Role::Snare, 1.75, Class::Normal));
        let on = v(Role::Hihat, 2.0, Class::Normal);
        let off8 = v(Role::Hihat, 2.5, Class::Normal);
        let off16 = v(Role::Hihat, 2.25, Class::Normal);
        assert!(on > off8 && off8 > off16, "{on} {off8} {off16}");
        let ghost = v(Role::Snare, 1.75, Class::Ghost);
        assert!((30..=46).contains(&ghost), "{ghost}");
        assert!(v(Role::Snare, 3.0, Class::Accent) >= 114);
        for role in [
            Role::Kick,
            Role::Snare,
            Role::Hihat,
            Role::Ride,
            Role::Toms,
            Role::Cymbal,
        ] {
            for i in 0..64 {
                let pos = i as f64 / 16.0;
                for c in [Class::Normal, Class::Accent, Class::Ghost] {
                    let a = v(role, pos, c);
                    assert!((1..=127).contains(&a));
                    assert_eq!(a, v(role, pos, c), "steady");
                }
            }
        }
        // The variation is small and not the same everywhere.
        let hats: Vec<u8> = (0..16)
            .map(|b| v(Role::Hihat, b as f64 * 4.0 + 2.0, Class::Normal))
            .collect();
        assert!(hats.iter().any(|h| *h != hats[0]), "{hats:?}");
        assert!(hats.iter().all(|h| h.abs_diff(88) <= 4), "{hats:?}");
        // With FEEL the written values are plain.
        assert_eq!(
            velocity(Role::Hihat, false, 2.25, 2, Class::Normal, true, 7),
            100
        );
        assert_eq!(
            velocity(Role::Snare, false, 1.0, 1, Class::Ghost, true, 7),
            38
        );
    }
}
