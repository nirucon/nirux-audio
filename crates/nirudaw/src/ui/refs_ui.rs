//! 1.20 refs in the UI: the REF chip in the Mix header (a click hears
//! the reference or the mix, a right click opens its menu: the four
//! slots, the library, the loop region, COMPARE), and the chip's text.
use super::inserts::MixAct;
use super::menu::{Menu, Row};
use crate::ipc::{RefCmd, RefStatus, ToEngine};
use niruaudio::gui::canvas::R;

/// What a row of the REF menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum RefAct {
    /// Hear slot n (or hear it next).
    Slot(u8),
    Listen(bool),
    Compare,
    Remove(u8),
    AddToLibrary(u8),
    /// A library song into slot n (n past the last: a new slot).
    FromLibrary(u8, String),
    WholeSong(u8),
}

/// The keys shown in the menu (Settings > KEYS can change them).
pub const KEY_AB: &str = "Ctrl+Alt+R";
pub const KEY_NEXT: &str = "Ctrl+Alt+Shift+R";
pub const KEY_COMPARE: &str = "Ctrl+Alt+Shift+C";

/// m:ss
pub fn clock(s: f64) -> String {
    let s = s.max(0.0);
    format!(
        "{}:{:02}",
        (s / 60.0).floor() as u64,
        (s % 60.0).floor() as u64
    )
}

/// The REF chip's text.
pub fn label(r: &Option<RefStatus>) -> (String, bool) {
    match r {
        None => ("REF: DROP A SONG HERE".to_string(), false),
        Some(r) => {
            let n = r.slots.len();
            let slot = if n > 1 {
                format!(" {}/{n}", r.slot + 1)
            } else {
                String::new()
            };
            let lp = r
                .slots
                .get(r.slot as usize)
                .is_some_and(|s| s.region.is_some());
            (
                format!(
                    "{}{slot}  {}{}  {:+.1} dB",
                    if r.on { "HEARING REF" } else { "REF" },
                    r.name.to_uppercase(),
                    if lp { " (LOOP)" } else { "" },
                    r.gain_db
                ),
                r.on,
            )
        }
    }
}

/// The REF chip's right-click menu (`songs`: the library's songs).
pub fn menu(r: &Option<RefStatus>, songs: &[String], at: R, bounds: R) -> Menu<MixAct> {
    let mut rows = Vec::new();
    let a = |x: RefAct| MixAct::Ref(x);
    let (slots, active, on) = match r {
        Some(r) => (r.slots.clone(), r.slot, r.on),
        None => (Vec::new(), 0, false),
    };
    for (k, s) in slots.iter().enumerate() {
        let state = if let Some(e) = &s.error {
            format!("  ({})", e.to_uppercase())
        } else if !s.ready {
            "  (READING ...)".to_string()
        } else if let Some([a0, b0]) = s.region {
            format!("  LOOP {} TO {}", clock(a0), clock(b0))
        } else {
            String::new()
        };
        let mut row = Row::item(
            format!("{}  {}{state}", k + 1, s.name.to_uppercase()),
            a(RefAct::Slot(k as u8)),
        )
        .ticked(k as u8 == active);
        if k == 0 && slots.len() > 1 {
            row = row.key(format!("{KEY_NEXT}: NEXT"));
        }
        rows.push(row);
    }
    if slots.is_empty() {
        rows.push(Row::off("NO REFERENCE: DROP A SONG FILE ON MIX"));
    }
    rows.push(Row::Sep);
    rows.push(
        Row::when(
            if on {
                "HEAR THE MIX"
            } else {
                "HEAR THE REFERENCE"
            },
            !slots.is_empty(),
            a(RefAct::Listen(!on)),
        )
        .key(KEY_AB),
    );
    rows.push(Row::when("COMPARE...", !slots.is_empty(), a(RefAct::Compare)).key(KEY_COMPARE));
    rows.push(Row::Sep);
    let cur = slots.get(active as usize);
    let add = slots.len() < crate::refs::SLOTS;
    let lib_rows: Vec<Row<MixAct>> = if songs.is_empty() {
        vec![Row::off("THE LIBRARY IS EMPTY: ADD A REFERENCE TO IT")]
    } else {
        songs
            .iter()
            .map(|s| {
                let to = if add { slots.len() as u8 } else { active };
                Row::item(s.to_uppercase(), a(RefAct::FromLibrary(to, s.clone())))
            })
            .collect()
    };
    rows.push(Row::sub(
        if add {
            "FROM THE LIBRARY"
        } else {
            "FROM THE LIBRARY (IN PLACE OF THE ONE HEARD)"
        },
        lib_rows,
    ));
    if let Some(s) = cur {
        rows.push(Row::when(
            format!("ADD {} TO THE LIBRARY", active + 1),
            !s.library && s.ready,
            a(RefAct::AddToLibrary(active)),
        ));
        rows.push(Row::when(
            "LOOP: THE WHOLE SONG",
            s.region.is_some(),
            a(RefAct::WholeSong(active)),
        ));
        rows.push(Row::item(
            format!("TAKE {} OUT", active + 1),
            a(RefAct::Remove(active)),
        ));
    }
    Menu::titled(
        "REFERENCES (SPEAKERS ONLY, NEVER THE EXPORT)",
        rows,
        at.x,
        at.bottom() + 2.0,
        bounds,
    )
}

/// What a REF menu row sends (COMPARE opens a panel: the Mix view does
/// that itself, so it is None here).
pub fn send(a: &RefAct) -> Option<ToEngine> {
    let cmd = match a {
        RefAct::Slot(k) => RefCmd::Slot { slot: *k },
        RefAct::Listen(on) => return Some(ToEngine::RefListen { on: *on }),
        RefAct::Compare => return None,
        RefAct::Remove(k) => RefCmd::Remove { slot: *k },
        RefAct::AddToLibrary(k) => RefCmd::AddToLibrary { slot: *k },
        RefAct::FromLibrary(k, name) => RefCmd::FromLibrary {
            slot: *k,
            name: name.clone(),
        },
        RefAct::WholeSong(k) => RefCmd::Region {
            slot: *k,
            region: None,
        },
    };
    Some(ToEngine::RefCmd { cmd })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::RefSlotStatus;

    fn status() -> Option<RefStatus> {
        Some(RefStatus {
            name: "Two.flac".into(),
            on: true,
            lufs: -9.0,
            gain_db: -3.2,
            matched: true,
            slot: 1,
            slots: vec![
                RefSlotStatus {
                    name: "One.wav".into(),
                    ready: true,
                    ..Default::default()
                },
                RefSlotStatus {
                    name: "Two.flac".into(),
                    ready: true,
                    region: Some([61.0, 92.5]),
                    ..Default::default()
                },
            ],
        })
    }

    fn acts(m: &Menu<MixAct>) -> Vec<MixAct> {
        fn walk(rows: &[Row<MixAct>], out: &mut Vec<MixAct>) {
            for r in rows {
                match r {
                    Row::Item { act: Some(a), .. } => out.push(a.clone()),
                    Row::Sub { rows, .. } => walk(rows, out),
                    _ => {}
                }
            }
        }
        let mut v = Vec::new();
        walk(&m.rows, &mut v);
        v
    }

    #[test]
    fn the_chip_says_which_slot_and_whether_it_loops() {
        let (t, lit) = label(&status());
        assert!(lit);
        assert_eq!(t, "HEARING REF 2/2  TWO.FLAC (LOOP)  -3.2 dB");
        assert_eq!(label(&None).0, "REF: DROP A SONG HERE");
    }

    #[test]
    fn the_menu_has_the_slots_the_library_and_compare() {
        let b = R::new(0.0, 0.0, 1366.0, 768.0);
        let m = menu(
            &status(),
            &["Lib song.flac".into()],
            R::new(300.0, 4.0, 200.0, 18.0),
            b,
        );
        let v = acts(&m);
        assert!(v.contains(&MixAct::Ref(RefAct::Slot(0))));
        assert!(v.contains(&MixAct::Ref(RefAct::Slot(1))));
        assert!(v.contains(&MixAct::Ref(RefAct::Listen(false))));
        assert!(v.contains(&MixAct::Ref(RefAct::Compare)));
        assert!(v.contains(&MixAct::Ref(RefAct::FromLibrary(2, "Lib song.flac".into()))));
        assert!(v.contains(&MixAct::Ref(RefAct::AddToLibrary(1))));
        assert!(v.contains(&MixAct::Ref(RefAct::WholeSong(1))));
        assert!(v.contains(&MixAct::Ref(RefAct::Remove(1))));
        assert_eq!(
            send(&RefAct::WholeSong(1)),
            Some(ToEngine::RefCmd {
                cmd: RefCmd::Region {
                    slot: 1,
                    region: None
                }
            })
        );
        assert_eq!(send(&RefAct::Compare), None);
        assert_eq!(clock(92.5), "1:32");
    }
}
