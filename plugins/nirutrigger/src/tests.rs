//! NIRUTRIGGER's tests: detection, alignment, separation, clicks, the
//! real-time engine and the API.
use crate::api::*;

#[test]
fn defaults_build() {
    let s = Setup::new();
    assert_eq!(s.slots.len(), SLOTS);
}
