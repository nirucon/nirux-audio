//! Hardware controllers (since 0.30): the NIRUX "eight knobs" standard.
//!
//! A small controller such as the AKAI MPK mini 3 has eight knobs that send
//! CC 70 to 77. Every NIRUX instrument names its eight most important
//! controls (`Plugin::hw_knobs`, K1 to K8), and the kit turns those
//! controllers, on any MIDI channel, into changes of the parameters
//! themselves: the host sees them as the plugin's own parameter changes
//! (automation-safe, `Shared::set_from_audio`), the editor shows them, and
//! the plugin smooths them like any other move. A plugin with its own MIDI
//! learn keeps the controllers it learned (`Plugin::hw_knob_taken`).
//!
//! Knobs send absolute values, so a knob only takes over once it reaches
//! the parameter's value (soft takeover, "pickup"): turning a knob that
//! stands somewhere else never makes the sound jump. Until then the editor
//! shows which way to turn it.
//!
//! The pads of such controllers play on the General MIDI drum channel 10
//! (bank A notes 36 to 43, bank B 44 to 51); the plugins decide what they
//! mean (see each plugin's NOTES.md).
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};

/// The first knob's controller (K1 = CC 70 ... K8 = CC 77).
pub const KNOB_CC: u8 = 70;
/// How many knobs the standard has.
pub const KNOBS: usize = 8;
/// The pads' channel on most controllers (General MIDI drums), 0-based.
pub const PAD_CHANNEL: u8 = 9;
/// The pads' bank B (the MPK mini's second bank): notes 44 to 51.
pub const BANK_B: std::ops::RangeInclusive<u8> = 44..=51;

/// One knob of the standard: the parameter it moves and a short name for
/// the editor ("Darkness" shows as "K1 DARKNESS").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HwKnob {
    pub param: usize,
    pub label: &'static str,
}

pub const fn knob(param: usize, label: &'static str) -> HwKnob {
    HwKnob { param, label }
}

/// The knob (0..8) a controller number stands for.
pub fn knob_of_cc(cc: u8) -> Option<usize> {
    let k = cc.checked_sub(KNOB_CC)? as usize;
    (k < KNOBS).then_some(k)
}

/// The knob's state for the editor.
pub const STATE_IDLE: u8 = 0;
/// Turned, but below the parameter's value: turn it up to take over.
pub const STATE_UP: u8 = 1;
/// Turned, but above the parameter's value: turn it down.
pub const STATE_DOWN: u8 = 2;
/// Moving the parameter right now.
pub const STATE_ACTIVE: u8 = 3;

/// How close (normalised) a knob must come to take over a continuous
/// parameter: about one and a half steps of a 7-bit controller.
pub const PICKUP_TOLERANCE: f32 = 1.5 / 127.0;

/// What a knob's new position does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Take {
    /// Move the parameter to this normalised value.
    Move(f32),
    /// Not yet: waiting to reach the parameter (`STATE_UP` or
    /// `STATE_DOWN`).
    Wait(u8),
}

/// Soft takeover for one knob.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pickup {
    picked: bool,
    /// The knob's last position (normalised), once it sent one.
    last: Option<f32>,
    /// The normalised value this knob last gave the parameter.
    ours: f32,
}

impl Pickup {
    /// A new knob position `hw` against the parameter's normalised value
    /// `cur`. `tol` is how close counts as reached (half a step for a
    /// choice, `PICKUP_TOLERANCE` for a continuous value).
    pub fn feed(&mut self, hw: f32, cur: f32, tol: f32) -> Take {
        let hw = hw.clamp(0.0, 1.0);
        // Something else moved the parameter (the editor, automation, a
        // preset): the knob has to find it again.
        if self.picked && (cur - self.ours).abs() > tol.max(1e-4) {
            self.picked = false;
        }
        if !self.picked {
            let near = (hw - cur).abs() <= tol;
            let crossed = self
                .last
                .is_some_and(|l| (l - cur) * (hw - cur) <= 0.0 && l != hw);
            self.picked = near || crossed;
        }
        self.last = Some(hw);
        if self.picked {
            Take::Move(hw)
        } else if hw < cur {
            Take::Wait(STATE_UP)
        } else {
            Take::Wait(STATE_DOWN)
        }
    }

    /// The value the parameter got (normalised, after rounding a choice).
    pub fn moved(&mut self, n: f32) {
        self.ours = n;
    }

    pub fn picked(&self) -> bool {
        self.picked
    }

    /// Forget the knob's position (a new instance, a reset).
    pub fn clear(&mut self) {
        *self = Pickup::default();
    }
}

/// The knobs' states for the editor, shared lock-free.
#[derive(Default)]
pub struct HwStates {
    state: [AtomicU8; KNOBS],
    /// Bumped whenever a state changes.
    gen: AtomicU32,
}

impl HwStates {
    pub fn get(&self, k: usize) -> u8 {
        self.state
            .get(k)
            .map(|s| s.load(Ordering::Relaxed))
            .unwrap_or(STATE_IDLE)
    }

    pub fn set(&self, k: usize, s: u8) {
        if let Some(a) = self.state.get(k) {
            if a.swap(s, Ordering::Relaxed) != s {
                self.gen.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Changes whenever any knob's state changes (for an editor's look).
    pub fn look(&self) -> u32 {
        self.gen.load(Ordering::Relaxed)
    }
}

/// The tag a knob's control shows ("K1").
pub fn tag(k: usize) -> String {
    format!("K{}", k + 1)
}

/// Draw knob `k`'s tag with its left edge at `x` and its text's middle at
/// `y` (logical pixels): small and dim while idle, lit while the knob moves
/// the parameter, and with a small arrow (which way to turn) while it waits
/// to take over. Returns the width drawn.
pub fn draw_tag(
    c: &mut crate::gui::canvas::Canvas,
    x: f32,
    y: f32,
    k: usize,
    state: u8,
    pal: &crate::gui::theme::Palette,
) -> f32 {
    use crate::gui::canvas::{Align, Face};
    let size = 7.0;
    let lit = state != STATE_IDLE;
    let (col, a) = if lit {
        (pal.accent, 1.0)
    } else {
        (pal.label, 0.75)
    };
    let text = tag(k);
    let w = c.text_spaced(
        Face::Sans,
        size,
        x,
        y - size * 0.63,
        Align::Left,
        col,
        a,
        &text,
        0.4,
    );
    if state == STATE_UP || state == STATE_DOWN {
        let ax = x + w + 4.0;
        let h = 3.2;
        let pts = if state == STATE_UP {
            [
                (ax, y + h * 0.6),
                (ax + h * 1.2, y + h * 0.6),
                (ax + h * 0.6, y - h * 0.6),
            ]
        } else {
            [
                (ax, y - h * 0.6),
                (ax + h * 1.2, y - h * 0.6),
                (ax + h * 0.6, y + h * 0.6),
            ]
        };
        c.polygon(&pts, pal.accent, 1.0);
        return w + 4.0 + h * 1.2;
    }
    w
}

/// How long (seconds) a knob's state shows after its last move.
pub const STATE_HOLD_S: f32 = 1.5;

/// A hardware knob moved to `pos` (normalised): the parameter follows once
/// the knob has picked it up (`Pickup`), as the plugin's own
/// change the host is told about.
pub fn move_param(
    knob: &HwKnob,
    k: usize,
    pos: f32,
    pick: &mut Pickup,
    shared: &crate::shared::Shared,
    values: &mut [f32],
) {
    let i = knob.param;
    let (Some(p), true) = (shared.params.get(i), i < values.len()) else {
        return;
    };
    let cur = shared.normalized(i);
    let tol = if p.is_stepped() {
        (0.5 / p.steps() as f32).max(PICKUP_TOLERANCE)
    } else {
        PICKUP_TOLERANCE
    };
    match pick.feed(pos, cur, tol) {
        Take::Move(n) => {
            shared.set_from_audio(i, p.from_normalized(n));
            values[i] = shared.get(i);
            pick.moved(shared.normalized(i));
            shared.hw.set(k, STATE_ACTIVE);
        }
        Take::Wait(state) => shared.hw.set(k, state),
    }
}

/// Check a plugin's knobs against its editor: eight or fewer, distinct
/// parameters that exist, short names, and each shown (as a knob control
/// with its tag, or in the editor's strip). For the plugins' tests.
pub fn check(
    knobs: &[HwKnob],
    params: &[crate::param::ParamInfo],
    spec: &crate::gui::EditorSpec,
) -> Result<(), String> {
    use crate::gui::Widget;
    if knobs.len() > KNOBS {
        return Err(format!("{} knobs", knobs.len()));
    }
    for (k, kn) in knobs.iter().enumerate() {
        if kn.param >= params.len() {
            return Err(format!("K{} has no parameter", k + 1));
        }
        if knobs[..k].iter().any(|o| o.param == kn.param) {
            return Err(format!("K{} repeats a parameter", k + 1));
        }
        if kn.label.is_empty() || kn.label.len() > 10 {
            return Err(format!("K{} name {:?}", k + 1, kn.label));
        }
        let shown = spec
            .widgets
            .iter()
            .any(|w| matches!(w, Widget::Knob { param, .. } if *param == kn.param));
        if !shown && spec.hw_strip.w <= 0.0 {
            return Err(format!("K{} {} is not shown", k + 1, kn.label));
        }
    }
    Ok(())
}

/// The knobs for a host that hands a block's events over at once (a
/// standalone app, `niruapp`): the knobs' controllers in a block move their
/// parameters at the block's start and leave the event list.
pub struct BlockKnobs {
    pick: [Pickup; KNOBS],
    hold: [u32; KNOBS],
}

impl Default for BlockKnobs {
    fn default() -> Self {
        BlockKnobs {
            pick: [Pickup::default(); KNOBS],
            hold: [0; KNOBS],
        }
    }
}

impl BlockKnobs {
    /// Take the knobs of `P` out of `notes` (allocation-free) and move
    /// their parameters in `shared` and `values`; `n` samples at `sr`.
    pub fn apply<P: crate::plugin::Plugin>(
        &mut self,
        shared: &crate::shared::Shared,
        notes: &mut Vec<crate::plugin::Note>,
        values: &mut [f32],
        n: usize,
        sr: f32,
    ) {
        use crate::plugin::NoteKind;
        let knobs = P::hw_knobs();
        if !knobs.is_empty() {
            notes.retain(|nt| match nt.kind {
                NoteKind::Cc(c, v) => match knob_of_cc(c) {
                    Some(k) if k < knobs.len() && !P::hw_knob_taken(shared, c) => {
                        move_param(&knobs[k], k, v, &mut self.pick[k], shared, values);
                        self.hold[k] = (STATE_HOLD_S * sr) as u32;
                        false
                    }
                    _ => true,
                },
                _ => true,
            });
        }
        for (k, h) in self.hold.iter_mut().enumerate() {
            if *h > 0 {
                *h = h.saturating_sub(n as u32);
                if *h == 0 {
                    shared.hw.set(k, STATE_IDLE);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_knobs_are_cc_70_to_77() {
        assert_eq!(knob_of_cc(69), None);
        assert_eq!(knob_of_cc(70), Some(0));
        assert_eq!(knob_of_cc(77), Some(7));
        assert_eq!(knob_of_cc(78), None);
        assert_eq!(knob_of_cc(1), None);
    }

    #[test]
    fn a_knob_takes_over_only_once_it_reaches_the_value() {
        let mut p = Pickup::default();
        let cur = 0.5;
        // Far below: wait, turn up.
        assert_eq!(p.feed(0.1, cur, PICKUP_TOLERANCE), Take::Wait(STATE_UP));
        assert_eq!(p.feed(0.3, cur, PICKUP_TOLERANCE), Take::Wait(STATE_UP));
        // Passing the value takes over at once (even between two steps).
        assert_eq!(p.feed(0.6, cur, PICKUP_TOLERANCE), Take::Move(0.6));
        p.moved(0.6);
        assert!(p.picked());
        // From now on it follows, down too.
        assert_eq!(p.feed(0.2, 0.6, PICKUP_TOLERANCE), Take::Move(0.2));
    }

    #[test]
    fn the_first_move_near_the_value_takes_over() {
        let mut p = Pickup::default();
        assert_eq!(p.feed(0.505, 0.5, PICKUP_TOLERANCE), Take::Move(0.505));
        let mut q = Pickup::default();
        assert_eq!(q.feed(0.9, 0.5, PICKUP_TOLERANCE), Take::Wait(STATE_DOWN));
    }

    #[test]
    fn a_change_from_elsewhere_lets_go() {
        let mut p = Pickup::default();
        assert_eq!(p.feed(0.5, 0.5, PICKUP_TOLERANCE), Take::Move(0.5));
        p.moved(0.5);
        // A preset moved the parameter to 0.9: the knob at 0.52 waits.
        assert_eq!(p.feed(0.52, 0.9, PICKUP_TOLERANCE), Take::Wait(STATE_UP));
        // ... until it passes 0.9.
        assert_eq!(p.feed(0.95, 0.9, PICKUP_TOLERANCE), Take::Move(0.95));
    }

    #[test]
    fn a_choice_takes_over_within_half_a_step() {
        // Six choices: steps of 0.2 normalised.
        let tol = 0.5 / 5.0;
        let mut p = Pickup::default();
        assert_eq!(p.feed(0.35, 0.4, tol), Take::Move(0.35));
    }

    #[test]
    fn states_bump_the_look_only_on_change() {
        let s = HwStates::default();
        let g = s.look();
        s.set(2, STATE_UP);
        assert_ne!(s.look(), g);
        let g = s.look();
        s.set(2, STATE_UP);
        assert_eq!(s.look(), g);
        assert_eq!(s.get(2), STATE_UP);
        assert_eq!(tag(2), "K3");
        assert_eq!(tag(7), "K8");
    }
}

#[cfg(test)]
mod instance_tests {
    use super::*;
    use crate::param::{ParamInfo, Unit};
    use crate::plugin::{
        load_session, load_state, new_shared, Context, Instance, Note, NoteKind, Plugin,
        PluginInfo, PluginKind, Transport,
    };
    use crate::shared::Shared;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    static PARAMS: [ParamInfo; 3] = [
        ParamInfo::float("dark", "Dark", "Dark", 0.0, 100.0, 50.0, Unit::Percent),
        ParamInfo::choice("form", "Form", "Form", &["A", "B", "C", "D", "E"], 0),
        ParamInfo::float("glide", "Glide", "Glide", 0.0, 10.0, 4.0, Unit::None).legacy(0.0),
    ];
    static KNOBS: [HwKnob; 2] = [knob(0, "Dark"), knob(1, "Form")];
    static INFO: PluginInfo = PluginInfo {
        name: "Knobs",
        slug: "knobs",
        vendor: "test",
        url: "",
        version: "0.0.0",
        description: "",
        clap_id: "test.knobs",
        clap_features: &[],
        vst3_cid: [0; 16],
        vst3_category: "Instrument",
        lv2_uri: "",
        lv2_class: "",
    };
    /// The controllers the plugin saw, and whether its learn owns CC 71.
    static SEEN: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    static LEARNED: AtomicBool = AtomicBool::new(false);

    struct Knobs;
    impl Plugin for Knobs {
        fn info() -> &'static PluginInfo {
            &INFO
        }
        fn params() -> &'static [ParamInfo] {
            &PARAMS
        }
        fn factory_presets() -> &'static [&'static str] {
            &[]
        }
        fn editor() -> crate::gui::EditorSpec {
            Default::default()
        }
        fn new(_: f32, _: usize, _: Arc<Shared>) -> Self {
            Knobs
        }
        fn reset(&mut self) {}
        fn kind() -> PluginKind {
            PluginKind::Instrument
        }
        fn hw_knobs() -> &'static [HwKnob] {
            &KNOBS
        }
        fn hw_knob_taken(_: &Shared, cc: u8) -> bool {
            cc == 71 && LEARNED.load(std::sync::atomic::Ordering::Relaxed)
        }
        fn process(&mut self, _: &[f32], ctx: &Context, _: &mut [f32], _: &mut [f32]) {
            let mut s = SEEN.lock().unwrap();
            for n in ctx.notes {
                if let NoteKind::Cc(c, _) = n.kind {
                    s.push(c);
                }
            }
        }
    }

    fn cc(offset: u32, num: u8, v: u8, channel: u8) -> Note {
        Note {
            offset,
            kind: NoteKind::Cc(num, v as f32 / 127.0),
            channel,
        }
    }

    fn run(inst: &mut Instance<Knobs>, notes: &[Note]) {
        let mut l = vec![0.0f32; 256];
        let mut r = vec![0.0f32; 256];
        let outs = [l.as_mut_ptr(), r.as_mut_ptr()];
        unsafe {
            inst.process_full(
                &[],
                &outs,
                notes,
                &[],
                &[],
                256,
                Transport::default(),
                &mut std::iter::empty(),
            );
        }
    }

    fn performed(s: &Shared) -> Vec<usize> {
        let mut v = Vec::new();
        s.take_performed(|i, _| v.push(i));
        v
    }

    // One test: the statics above are shared.
    #[test]
    fn knobs_move_parameters_with_pickup_on_any_channel() {
        let shared = new_shared::<Knobs>();
        let mut inst = Instance::<Knobs>::new(shared.clone());
        inst.activate(48000.0, 256);
        // K1 far below Dark (50 %): nothing moves, the editor says "up".
        run(&mut inst, &[cc(0, 70, 10, 0)]);
        assert_eq!(shared.get(0), 50.0);
        assert_eq!(shared.hw.get(0), STATE_UP);
        assert!(performed(&shared).is_empty());
        // Passing 50 % takes over, on another channel too.
        run(&mut inst, &[cc(10, 70, 80, 9)]);
        assert!((shared.get(0) - 100.0 * 80.0 / 127.0).abs() < 1e-3);
        assert_eq!(shared.hw.get(0), STATE_ACTIVE);
        assert_eq!(performed(&shared), vec![0]);
        // The knob's controller never reaches the plugin.
        assert!(SEEN.lock().unwrap().is_empty());
        // A choice: K2 near choice 0 takes over and steps.
        run(&mut inst, &[cc(0, 71, 0, 0), cc(100, 71, 127, 0)]);
        assert_eq!(shared.get(1), 4.0);
        // Controllers past the plugin's knobs, and others, pass on.
        run(&mut inst, &[cc(0, 72, 64, 0), cc(0, 1, 64, 0)]);
        assert_eq!(*SEEN.lock().unwrap(), vec![72, 1]);
        SEEN.lock().unwrap().clear();
        // The plugin's own learn owns CC 71: it passes on, Form stays.
        LEARNED.store(true, std::sync::atomic::Ordering::Relaxed);
        run(&mut inst, &[cc(0, 71, 0, 0)]);
        assert_eq!(shared.get(1), 4.0);
        assert_eq!(*SEEN.lock().unwrap(), vec![71]);
        LEARNED.store(false, std::sync::atomic::Ordering::Relaxed);
        // A preset (the editor) moves Dark: K1 has to find it again.
        shared.set(0, 10.0);
        run(&mut inst, &[cc(0, 70, 90, 0)]);
        assert_eq!(shared.get(0), 10.0);
        assert_eq!(shared.hw.get(0), STATE_DOWN);
        // The state goes back to idle after a moment.
        for _ in 0..(48000.0 * STATE_HOLD_S / 256.0) as usize + 2 {
            run(&mut inst, &[]);
        }
        assert_eq!(shared.hw.get(0), STATE_IDLE);

        // Saved projects from before Glide existed keep the legacy value;
        // new instances, presets and an app's session get the default.
        let old = "plugin = test.knobs\n\n[params]\ndark = 20\nform = \"B\"\n";
        let s = new_shared::<Knobs>();
        assert_eq!(s.get(2), 4.0);
        assert!(load_state::<Knobs>(&s, old));
        assert_eq!((s.get(0), s.get(2)), (20.0, 0.0));
        assert!(load_session::<Knobs>(&s, old));
        assert_eq!(s.get(2), 4.0);
        let new = crate::plugin::save_state::<Knobs>(&s);
        s.set(2, 7.0);
        assert!(load_state::<Knobs>(&s, &new));
        assert_eq!(s.get(2), 4.0);
    }
}
