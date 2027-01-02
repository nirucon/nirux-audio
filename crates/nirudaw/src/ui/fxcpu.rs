//! 1.19 cpu + mix: what every Mix look shows on an insert chip.
//!
//! - A thin load bar along the chip's lower edge: the plugin's share of
//!   the block time, green to red (full at `FULL` %). The engine times the
//!   plugins only while the Mix view or the CPU popover shows, four times
//!   a second (`Status::fx_load`).
//! - Hover: the exact share, the plugin's latency (PDC) and whether its
//!   track renders ahead or live.
//! - The insert's MIX below 100 % as a small percentage on the chip.
use crate::ipc::Status;
use crate::model::Project;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Rgb;

/// The share of the block (%) at which the bar is full and red.
pub const FULL: f32 = 25.0;

/// Slot `id`'s share of the block (%) and latency (frames), when timed.
pub fn load_of(st: &Status, id: u32) -> Option<(f32, u32)> {
    st.fx_load
        .binary_search_by_key(&id, |x| x.0)
        .ok()
        .map(|i| (st.fx_load[i].1, st.fx_load[i].2))
}

/// The bar's colour for `pct`: green, amber from a third, red at `FULL`.
pub fn bar_color(pct: f32) -> Rgb {
    let green = Rgb(96, 186, 110);
    let amber = Rgb(228, 170, 60);
    let red = Rgb(224, 82, 64);
    let t = (pct / FULL).clamp(0.0, 1.0);
    if t < 0.33 {
        green
    } else if t < 0.66 {
        green.mix(amber, (t - 0.33) / 0.33)
    } else {
        amber.mix(red, (t - 0.66) / 0.34)
    }
}

/// The bar's length in a chip `w` wide: at least a sliver for any load a
/// tenth of a percent or more, so a running plugin is seen.
pub fn bar_w(w: f32, pct: f32) -> f32 {
    if pct < 0.1 {
        return 0.0;
    }
    (w * (pct / FULL).clamp(0.0, 1.0)).max(2.0).round()
}

/// Draw slot `id`'s bar along the bottom of chip `r` (nothing while the
/// plugins are not timed).
pub fn draw_bar(c: &mut Canvas, r: R, st: &Status, id: u32) {
    let Some((pct, _)) = load_of(st, id) else {
        return;
    };
    let inner = r.shrink(1.5);
    let bw = bar_w(inner.w, pct);
    if bw <= 0.0 {
        return;
    }
    c.rect(
        R::new(inner.x, inner.bottom() - 1.5, bw, 1.5),
        bar_color(pct),
        0.95,
    );
}

/// 1.19 mix: MIX below 100 % as "57%" at the chip's right end (true when
/// drawn; `ink` its colour).
pub fn draw_mix_tag(c: &mut Canvas, r: R, p: &Project, id: u32, ink: Rgb) -> bool {
    let m = p.fx_mix_of(id);
    if m >= 1.0 || r.w < 46.0 {
        return false;
    }
    c.text(
        Face::Mono,
        7.0,
        r.right() - 3.0,
        r.y + (r.h - 8.0) / 2.0,
        Align::Right,
        ink,
        0.95,
        &format!("{:.0}%", m * 100.0),
    );
    true
}

/// 1.19 mix: the MIX steps the chip menu offers.
pub const MIX_STEPS: [f32; 6] = [1.0, 0.75, 0.5, 0.35, 0.2, 0.1];

/// 1.19 mix: Alt+wheel on insert `slot`: its MIX 5 % a step (1 % with
/// Ctrl); None for an instrument or a slot not there.
pub fn wheel_mix(p: &Project, slot: u32, dy: f32, fine: bool) -> Vec<super::view::Action> {
    use super::view::Action;
    let Some(s) = p.slot(slot) else {
        return Vec::new();
    };
    let instrument = p
        .slot_track(slot)
        .and_then(|t| t.instrument.as_ref())
        .is_some_and(|i| i.id == slot);
    if instrument || s.plugin == crate::hwinsert::SLUG || dy == 0.0 {
        return Vec::new();
    }
    let step = if fine { 0.01 } else { 0.05 };
    let now = p.fx_mix_of(slot);
    let m = ((now + dy.signum() * step) / step).round() * step;
    let m = m.clamp(0.0, 1.0);
    vec![
        Action::Op(crate::ops::Op::SetFxMix { id: slot, mix: m }),
        Action::Say(format!(
            "{} MIX {:.0}% (Alt+wheel; 100% is the plugin alone)",
            crate::plugins::slot_name(s),
            m * 100.0
        )),
        Action::Redraw,
    ]
}

/// The hover text: share, latency, ahead or live, MIX (None: nothing to
/// say, the plugins are not timed and the MIX is at 100 %).
pub fn tip(st: &Status, p: &Project, id: u32) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some((pct, lat)) = load_of(st, id) {
        parts.push(format!("{pct:.1}% of the block"));
        if lat > 0 {
            let ms = if st.rate > 0 {
                lat as f32 / st.rate as f32 * 1000.0
            } else {
                0.0
            };
            parts.push(format!("PDC {lat} frames ({ms:.1} ms)"));
        } else {
            parts.push("no latency".into());
        }
        if st.ahead_on {
            let ahead = p
                .slot_track(id)
                .is_some_and(|t| st.ahead_ids.contains(&t.id));
            parts.push(if ahead { "renders AHEAD" } else { "runs LIVE" }.into());
        }
    }
    let m = p.fx_mix_of(id);
    if m < 1.0 {
        parts.push(format!("MIX {:.0}%", m * 100.0));
    }
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}

/// A number for the chips' look: changes when a bar would look
/// different (to the pixel step of a 1 % change) or an insert's MIX.
pub fn look(st: &Status) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &(id, pct, lat) in &st.fx_load {
        let q = (pct.clamp(0.0, FULL * 2.0) * 2.0).round() as u64;
        h = (h ^ (id as u64) << 20 ^ q ^ (lat as u64) << 40).wrapping_mul(0x100_0000_01b3);
    }
    for id in &st.ahead_ids {
        h = (h ^ *id as u64).wrapping_mul(0x100_0000_01b3);
    }
    h ^ st.ahead_on as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_grow_green_to_red_and_the_tip_says_it_all() {
        assert_eq!(bar_w(100.0, 0.0), 0.0);
        assert_eq!(bar_w(100.0, 0.2), 2.0);
        assert_eq!(bar_w(100.0, FULL / 2.0), 50.0);
        assert_eq!(bar_w(100.0, 90.0), 100.0);
        let g = bar_color(1.0);
        let r = bar_color(40.0);
        assert!(g.1 > g.0 && r.0 > r.1, "{g:?} {r:?}");
        let mut p = Project::new("T");
        let mut t = crate::model::Track::new(3, "GTR", crate::model::TrackKind::Audio);
        t.fx.push(crate::model::Slot {
            id: 9,
            plugin: "nirucomp".into(),
            state: String::new(),
            bypass: false,
        });
        p.tracks.push(std::sync::Arc::new(t));
        let mut st = Status {
            rate: 48000,
            fx_load: vec![(9, 7.25, 480)],
            ahead_on: true,
            ..Status::default()
        };
        assert_eq!(load_of(&st, 9), Some((7.25, 480)));
        assert_eq!(load_of(&st, 8), None);
        let tip = tip(&st, &p, 9).unwrap();
        assert!(
            tip.contains("7.2% of the block") || tip.contains("7.3% of the block"),
            "{tip}"
        );
        assert!(tip.contains("PDC 480 frames (10.0 ms)"), "{tip}");
        assert!(tip.contains("runs LIVE"), "{tip}");
        st.ahead_ids = vec![3];
        assert!(super::tip(&st, &p, 9).unwrap().contains("AHEAD"));
        p.fx_mix.insert(9, 0.4);
        assert!(super::tip(&st, &p, 9).unwrap().ends_with("MIX 40%"));
        // Not timed and at 100 %: nothing to say.
        p.fx_mix.clear();
        st.fx_load.clear();
        assert!(super::tip(&st, &p, 9).is_none());
        let a = look(&st);
        st.fx_load = vec![(9, 3.0, 0)];
        assert_ne!(a, look(&st));
    }
}
