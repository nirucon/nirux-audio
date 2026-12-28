//! 1.11.0 proj: the COMPS menu of a clip with takes (in the clip menu's
//! TAKES, and from the comp chip on the comp lanes' header): the comps
//! to switch between, NEW COMP FROM THIS (the take under the mouse, or
//! the one that plays), DUPLICATE COMP, RENAME COMP..., DELETE COMP.
//! Each is one `SetClip` (one undo step; an edit group follows it).
use super::clipmenu::{ClipAct, Local};
use super::menu::Row;
use super::view::{Action, Ctx};
use crate::comps;
use crate::model::Clip;
use crate::ops::Op;

/// What a COMPS row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompAct {
    /// Comp `i` plays.
    Switch(usize),
    /// A new comp that plays take `k` whole.
    NewFromTake(usize),
    Duplicate,
    /// Name comp `i` (a field on the clip).
    Rename(usize),
    /// Comp `i` goes.
    Delete(usize),
}

/// The COMPS rows of `clip`; `take`: the take NEW COMP FROM THIS starts
/// from (the lane under the mouse; None: the one that plays). `key`: the
/// key that cycles them.
pub fn rows(clip: &Clip, take: Option<usize>, key: &str) -> Vec<Row<ClipAct>> {
    let a = comps::active(clip);
    let n = comps::count(clip);
    let mut v: Vec<Row<ClipAct>> = (0..n)
        .map(|i| {
            let mut r =
                Row::item(comps::name(clip, i), ClipAct::Comp(CompAct::Switch(i))).ticked(i == a);
            if i == a {
                r = r.key(key.to_string());
            }
            r
        })
        .collect();
    v.push(Row::Sep);
    let from = take
        .unwrap_or(clip.take)
        .min(clip.takes().saturating_sub(1));
    let full = n >= comps::MAX;
    v.push(Row::when(
        format!("NEW COMP FROM TAKE {}", from + 1),
        !full,
        ClipAct::Comp(CompAct::NewFromTake(from)),
    ));
    v.push(Row::when(
        "DUPLICATE COMP",
        !full,
        ClipAct::Comp(CompAct::Duplicate),
    ));
    v.push(Row::item(
        "RENAME COMP...",
        ClipAct::Comp(CompAct::Rename(a)),
    ));
    v.push(Row::when(
        "DELETE COMP",
        n > 1,
        ClipAct::Comp(CompAct::Delete(a)),
    ));
    v
}

/// The submenu row: "COMPS: COMP 2 (2 of 3)".
pub fn sub_row(clip: &Clip, take: Option<usize>, key: &str) -> Row<ClipAct> {
    Row::sub(
        format!("COMPS: {}", comps::label(clip)),
        rows(clip, take, key),
    )
}

/// The clip after `a` and what the status line says (None: nothing
/// changed).
pub fn edit(clip: &Clip, a: CompAct) -> Option<(Clip, String)> {
    let mut n = clip.clone();
    let say = match a {
        CompAct::Switch(i) => {
            comps::switch(&mut n, i).then(|| format!("{} plays", comps::label(&n)))?
        }
        CompAct::NewFromTake(k) => {
            comps::new_from_take(&mut n, k)?;
            format!(
                "{}: take {} whole; swipe the lanes to comp it",
                comps::label(&n),
                k + 1
            )
        }
        CompAct::Duplicate => {
            let from = comps::name(clip, comps::active(clip));
            comps::duplicate(&mut n)?;
            format!("{} is a copy of {from}", comps::label(&n))
        }
        CompAct::Rename(_) => return None,
        CompAct::Delete(i) => {
            let gone = comps::name(clip, i);
            comps::delete(&mut n, i).then(|| {
                format!(
                    "{gone} deleted, {} plays (Ctrl+Z brings it back)",
                    comps::label(&n)
                )
            })?
        }
    };
    Some((n, say))
}

/// A COMPS row picked for clip `id`.
pub fn act(a: CompAct, id: u32, ctx: &Ctx, out: &mut Vec<Action>) -> Local {
    let Some((_, c)) = ctx.project.find_clip(id) else {
        return Local::None;
    };
    if let CompAct::Rename(i) = a {
        return Local::RenameComp(id, i);
    }
    if let Some((n, say)) = edit(c, a) {
        out.push(Action::Op(Op::SetClip { clip: n }));
        out.push(Action::Say(say));
    }
    Local::None
}

/// The comp-cycling key (Alt+Shift+T) on clip `c`: the next comp plays.
pub fn cycle(c: &Clip, out: &mut Vec<Action>) -> bool {
    let mut n = c.clone();
    if !comps::cycle(&mut n, false) {
        return false;
    }
    out.push(Action::Say(format!("{} plays", comps::label(&n))));
    out.push(Action::Op(Op::SetClip { clip: n }));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir, AUDIO};

    fn labels(rows: &[Row<ClipAct>]) -> Vec<String> {
        rows.iter()
            .filter_map(|r| match r {
                Row::Item { label, .. } | Row::Sub { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_comps_menu_makes_switches_and_deletes_in_undo_steps() {
        let d = tmpdir("comps-menu");
        let mut fx = demo(&d);
        let c = fx.clip(AUDIO);
        assert!(c.takes() > 1, "the demo clip has takes");
        let l = labels(&rows(&c, Some(1), "Alt+Shift+T"));
        assert_eq!(
            l,
            [
                "COMP 1",
                "NEW COMP FROM TAKE 2",
                "DUPLICATE COMP",
                "RENAME COMP...",
                "DELETE COMP"
            ]
        );
        // NEW COMP FROM TAKE 2: one undo step, COMP 2 plays take 2.
        let mut out = Vec::new();
        act(CompAct::NewFromTake(1), AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out);
        let c = fx.clip(AUDIO);
        assert_eq!(comps::count(&c), 2);
        assert_eq!(c.take, 1);
        assert_eq!(comps::label(&c), "COMP 2 (2 of 2)");
        // The key cycles back to COMP 1.
        let mut out = Vec::new();
        assert!(cycle(&c, &mut out));
        fx.apply(&out);
        assert_eq!(comps::active(&fx.clip(AUDIO)), 0);
        assert_eq!(fx.clip(AUDIO).take, 0);
        // Rename asks the view for a field; delete takes it away.
        let mut out = Vec::new();
        assert_eq!(
            act(CompAct::Rename(0), AUDIO, &fx.ctx(), &mut out),
            Local::RenameComp(AUDIO, 0)
        );
        assert!(out.is_empty());
        act(CompAct::Delete(1), AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out);
        assert_eq!(comps::count(&fx.clip(AUDIO)), 1);
        let l = labels(&rows(&fx.clip(AUDIO), None, ""));
        assert!(l.contains(&"DELETE COMP".to_string()));
        let _ = std::fs::remove_dir_all(d);
    }
}
