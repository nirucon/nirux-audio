//! Drive an editor the way a host window does, for click tests: give it
//! logical points (as the controls are laid out and drawn), and it sends
//! them on in device pixels at the editor's scale, through the same
//! `mouse_move` / `mouse_down` / `mouse_up` / `wheel` path a window uses.
//! A plugin's `display_mouse` then sees exactly what it sees in a host.
//!
//! ```ignore
//! let mut p = Probe::new::<MyPlugin>(1.5);
//! let r = p.display_rect(MY_LIST).unwrap();
//! p.click(1, r.x + 20.0, r.y + 10.0);
//! ```
use super::canvas::R;
use super::editor::{Editor, Widget};
use crate::plugin::{editor_spec, new_shared, Plugin};
use crate::shared::Shared;
use std::sync::Arc;

pub struct Probe {
    pub editor: Editor,
    pub shared: Arc<Shared>,
}

impl Probe {
    /// An editor for `P` at `scale`, over fresh shared state.
    pub fn new<P: Plugin>(scale: f32) -> Probe {
        Self::with_shared::<P>(new_shared::<P>(), scale)
    }

    /// An editor for `P` at `scale` over `shared`.
    pub fn with_shared<P: Plugin>(shared: Arc<Shared>, scale: f32) -> Probe {
        let mut editor = Editor::new(
            editor_spec::<P>(),
            P::info(),
            P::params(),
            P::factory_presets(),
            shared.clone(),
            scale,
        );
        editor.preview_theme("auto", scale);
        Probe { editor, shared }
    }

    pub fn scale(&self) -> f32 {
        self.editor.scale()
    }

    /// A logical point in the editor's device pixels.
    pub fn device(&self, x: f32, y: f32) -> (f32, f32) {
        let s = self.editor.scale();
        let (ox, oy) = self.editor.logical_point(0.0, 0.0);
        ((x - ox) * s, (y - oy) * s)
    }

    pub fn move_to(&mut self, x: f32, y: f32) {
        let (dx, dy) = self.device(x, y);
        self.editor.mouse_move(dx, dy);
    }

    pub fn down(&mut self, button: u8, x: f32, y: f32) {
        self.move_to(x, y);
        let (dx, dy) = self.device(x, y);
        self.editor.mouse_down(button, dx, dy, false);
    }

    pub fn up(&mut self, button: u8) {
        self.editor.mouse_up(button);
    }

    /// Press and release at a logical point. The next click is never
    /// taken for the second half of a double click.
    pub fn click(&mut self, button: u8, x: f32, y: f32) {
        self.down(button, x, y);
        self.up(button);
        self.editor.forget_click();
    }

    /// Two clicks on the spot, quickly (a double click).
    pub fn double_click(&mut self, x: f32, y: f32) {
        self.down(1, x, y);
        self.up(1);
        self.down(1, x, y);
        self.up(1);
        self.editor.forget_click();
    }

    /// Press at `from`, move to `to`, release.
    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.down(1, from.0, from.1);
        self.move_to(to.0, to.1);
        self.up(1);
        self.editor.forget_click();
    }

    /// Scroll at a logical point (> 0 is up).
    pub fn wheel_at(&mut self, x: f32, y: f32, dy: f32) {
        self.move_to(x, y);
        self.editor.wheel(dy, false);
    }

    /// Show page `k` of a paged editor.
    pub fn page(&mut self, k: usize) {
        self.editor.show_page(k);
    }

    /// The rect display `id` is laid out in now.
    pub fn display_rect(&self, id: u32) -> Option<R> {
        self.editor.spec().widgets.iter().find_map(|w| match w {
            Widget::Display { rect, id: i } if *i == id => Some(*rect),
            _ => None,
        })
    }

    /// Every display: its id, rect and page (`editor::ALL_PAGES` when on
    /// every page).
    pub fn displays(&self) -> Vec<(u32, R, u8)> {
        let spec = self.editor.spec();
        spec.widgets
            .iter()
            .enumerate()
            .filter_map(|(i, w)| match w {
                Widget::Display { rect, id } => Some((
                    *id,
                    *rect,
                    spec.widget_page
                        .get(i)
                        .copied()
                        .unwrap_or(super::editor::ALL_PAGES),
                )),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::editor::MouseEvent;
    use crate::gui::EditorSpec;
    use crate::param::{ParamInfo, Unit};
    use crate::plugin::{Context, PluginInfo};
    use std::sync::Mutex;

    static PARAMS: [ParamInfo; 1] = [ParamInfo::float(
        "gain",
        "Gain",
        "Gain",
        0.0,
        1.0,
        0.5,
        Unit::None,
    )];
    static INFO: PluginInfo = PluginInfo {
        name: "Probe",
        slug: "niruaudio-probe-test-no-such-plugin",
        vendor: "test",
        url: "",
        version: "0.0.0",
        description: "",
        clap_id: "test.probe",
        clap_features: &[],
        vst3_cid: [0; 16],
        vst3_category: "Fx",
        lv2_uri: "",
        lv2_class: "",
    };
    const DISPLAY: R = R::new(300.0, 200.0, 120.0, 80.0);
    /// What the display saw: the point and the rect.
    static SEEN: Mutex<Vec<(f32, f32, R)>> = Mutex::new(Vec::new());

    struct Dummy;
    impl Plugin for Dummy {
        fn info() -> &'static PluginInfo {
            &INFO
        }
        fn params() -> &'static [ParamInfo] {
            &PARAMS
        }
        fn factory_presets() -> &'static [&'static str] {
            &[]
        }
        fn editor() -> EditorSpec {
            EditorSpec {
                width: 640.0,
                height: 400.0,
                widgets: vec![Widget::Display {
                    rect: DISPLAY,
                    id: 7,
                }],
                ..Default::default()
            }
        }
        fn new(_: f32, _: usize, _: Arc<Shared>) -> Self {
            Dummy
        }
        fn reset(&mut self) {}
        fn process(&mut self, _: &[f32], _: &Context, _: &mut [f32], _: &mut [f32]) {}
        fn display_mouse(_id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, _: &Shared) -> bool {
            if let MouseEvent::Down { .. } = ev {
                SEEN.lock().unwrap().push((x, y, rect));
            }
            true
        }
    }

    /// The contract every plugin's `display_mouse` relies on: the point
    /// is relative to the display's rect, at any scale.
    #[test]
    fn displays_get_points_relative_to_their_rect() {
        for s in [1.0, 1.5, 2.0] {
            SEEN.lock().unwrap().clear();
            let mut p = Probe::new::<Dummy>(s);
            assert_eq!(p.display_rect(7), Some(DISPLAY));
            p.click(1, DISPLAY.x + 10.0, DISPLAY.y + 20.0);
            p.click(1, DISPLAY.right() - 1.0, DISPLAY.bottom() - 1.0);
            let seen = SEEN.lock().unwrap().clone();
            assert_eq!(seen.len(), 2, "scale {s}");
            let close = |a: f32, b: f32| (a - b).abs() < 0.01;
            assert!(
                close(seen[0].0, 10.0) && close(seen[0].1, 20.0),
                "{s}: {seen:?}"
            );
            assert!(close(seen[1].0, DISPLAY.w - 1.0), "{s}: {seen:?}");
            assert_eq!(seen[0].2, DISPLAY);
        }
    }
}
