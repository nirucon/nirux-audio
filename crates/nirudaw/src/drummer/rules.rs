//! DRUMMER's rules, each can be turned off (`DrumView::rules_off`):
//! - CRASH CLOSES THE HI-HAT: the hand leaves an open hi-hat for the
//!   crash, so the foot closes it (a pedal hit at the crash), and the
//!   open hat stops ringing.
//! - ACCENT AFTER A FILL: the beat after a fill gets a crash and the kick,
//!   loud (`super::phrase::put_fill`).
use super::{Art, Drum, Hit, Slot};

/// The pedal's velocity when a rule closes the hi-hat.
pub const CLOSE_VEL: u8 = 70;

/// CRASH CLOSES THE HI-HAT on `hits`: a pedal hit at every crash (or
/// china or splash) played while the hi-hat was left open, unless the
/// foot plays the hat there already. Returns how many were added.
pub fn crash_closes_hat(hits: &mut Vec<Hit>) -> usize {
    hits.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    let mut add = Vec::new();
    let mut open = false;
    for h in hits.iter() {
        match (h.slot.drum, h.slot.art) {
            (Drum::Hihat, Art::Open | Art::HalfOpen | Art::FootSplash) => open = true,
            (Drum::Hihat, _) => open = false,
            (Drum::Cymbal, Art::Crash | Art::China | Art::Splash) | (Drum::Ride, Art::Crash)
                if open =>
            {
                let foot_there = hits.iter().any(|x| {
                    x.slot.drum == Drum::Hihat
                        && matches!(x.slot.art, Art::Pedal | Art::FootSplash)
                        && (x.at - h.at).abs() < 1e-6
                });
                if !foot_there {
                    add.push(Hit {
                        at: h.at,
                        len: h.len,
                        slot: Slot::new(Drum::Hihat, Art::Pedal, 0),
                        vel: CLOSE_VEL,
                    });
                }
                open = false;
            }
            _ => {}
        }
    }
    let n = add.len();
    hits.extend(add);
    hits.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    n
}
