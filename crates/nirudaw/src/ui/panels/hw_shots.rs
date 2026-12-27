//! 1.9.0 hw: the HARDWARE INSERT on screen, with offscreen pictures
//! (`NIRUDAW_SHOTS=<dir> cargo test hw_shots`): its chips in every Mix
//! look (on, not pinged, off), its panel, and the export panel saying it
//! runs in real time; and the panel's clicks and keys turning into ops.
use super::*;
use crate::hwinsert::{self, HwInsert};
use crate::ipc::{HwInfo, HwState};
use crate::ui::edit_tests::{demo, tmpdir, Fx};
use crate::ui::mix::{MixMode, MixView};
use crate::ui::view::View;
use niruaudio::gui::canvas::Fonts;

const W: f32 = 1366.0;
const H: f32 = 768.0;

fn apply(fx: &mut Fx, op: &Op) {
    crate::ops::apply(&mut fx.p, op).expect("op");
    fx.version += 1;
}

fn state(fx: &Fx, slots: &[(u32, u32)]) -> EngineState {
    let mut st = EngineState {
        project: fx.p.clone(),
        ..Default::default()
    };
    st.devices = Some((
        Vec::new(),
        Some(DeviceInfo {
            id: "UMC1820".into(),
            name: "UMC1820".into(),
            backend: "jack".into(),
            inputs: 18,
            outputs: 10,
            bluetooth: false,
            input_device: None,
        }),
        false,
    ));
    let mut inserts = Vec::new();
    for (k, &(slot, track)) in slots.iter().enumerate() {
        inserts.push(match k {
            0 => HwInfo {
                slot,
                track,
                on: true,
                why: String::new(),
                latency: 393,
                pinged: true,
                stale: false,
                pinging: false,
                muted: String::new(),
                send_db: -14.2,
                ret_db: -11.8,
            },
            1 => HwInfo {
                slot,
                track,
                on: true,
                why: String::new(),
                latency: 512,
                pinged: false,
                stale: false,
                pinging: false,
                muted: String::new(),
                send_db: -20.0,
                ret_db: -24.0,
            },
            _ => HwInfo {
                slot,
                track,
                on: false,
                why: "this device has no OUT 9".into(),
                latency: 0,
                pinged: false,
                stale: false,
                pinging: false,
                muted: String::new(),
                send_db: -120.0,
                ret_db: -120.0,
            },
        });
    }
    st.hw = HwState {
        inserts,
        rate: 48_000,
        live: None,
        capture: None,
        capture_done: String::new(),
    };
    super::super::inserts::set_hw_state(&st.hw);
    st
}

/// Mix (in `mode`) and, when given, a panel over it, as a PNG.
fn picture(
    fx: &Fx,
    st: &EngineState,
    mode: MixMode,
    panels: Option<&mut Panels>,
    path: &std::path::Path,
) {
    let mut pm = tiny_skia::Pixmap::new(W as u32, H as u32).unwrap();
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
    let pal = &fx.pal;
    c.rect(R::new(0.0, 0.0, W, H), pal.chassis, 1.0);
    let r = R::new(0.0, 41.0, W, H - 65.0);
    let ctx = fx.ctx();
    let mut mv = MixView::new(Default::default());
    mv.mode = mode;
    mv.draw(&mut c, r, &ctx);
    if let Some(p) = panels {
        let pr = p.rect_at(r, 1.0);
        p.draw(&mut c, pr, st, &ctx);
    }
    pm.save_png(path).expect("png");
}

fn add(fx: &mut Fx, track: u32, h: &HwInsert) -> u32 {
    apply(
        fx,
        &Op::AddSlot {
            track,
            plugin: hwinsert::SLUG.into(),
            instrument: false,
            index: None,
            state: h.to_state(),
        },
    );
    fx.p.track(track).unwrap().fx.last().unwrap().id
}

fn ops(out: &[PanelOut]) -> Vec<Op> {
    out.iter()
        .filter_map(|o| match o {
            PanelOut::Op(op) => Some(op.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn hw_shots() {
    let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).expect("shots dir");
    }
    let dir = tmpdir("hw-shots");
    let to = |n: &str| match &out {
        Some(o) => o.join(n),
        None => dir.join(n),
    };
    let mut fx = demo(&dir);
    // The demo's own ids are set by hand: new ones after them.
    fx.p.next_id = fx.p.next_id.max(10_000);
    let ids: Vec<u32> = fx.p.tracks.iter().map(|t| t.id).take(3).collect();
    let pinged = HwInsert {
        out: 2,
        input: 2,
        stereo: true,
        name: "1176".into(),
        mix: 0.8,
        ping: Some(hwinsert::Ping {
            frames: 393,
            device: "UMC1820".into(),
            rate: 48_000,
            buffer: 256,
        }),
        ..HwInsert::default()
    };
    let a = add(&mut fx, ids[0], &pinged);
    let b = add(
        &mut fx,
        ids[1],
        &HwInsert {
            out: 4,
            input: 4,
            ..HwInsert::default()
        },
    );
    let c = add(
        &mut fx,
        ids[2],
        &HwInsert {
            out: 8,
            input: 8,
            name: "TAPE".into(),
            ..HwInsert::default()
        },
    );
    let st = state(&fx, &[(a, ids[0]), (b, ids[1]), (c, ids[2])]);
    // The chips say what each is.
    let note = |id| super::super::inserts::hw_note(fx.p.slot(id).unwrap());
    assert_eq!(note(a), None);
    assert!(note(b).unwrap().starts_with("NOT PINGED"));
    assert_eq!(note(c).unwrap(), "OFF: this device has no OUT 9");
    assert_eq!(crate::plugins::slot_name(fx.p.slot(a).unwrap()), "1176");
    assert_eq!(crate::plugins::slot_name(fx.p.slot(b).unwrap()), "HW 5");
    for (mode, n) in [
        (MixMode::Default, "hw-mix-default.png"),
        (MixMode::Compact, "hw-mix-compact.png"),
        (MixMode::Console, "hw-mix-console.png"),
    ] {
        picture(&fx, &st, mode, None, &to(n));
    }
    // The picker lists it last.
    let mut pk = Panels::new();
    pk.show(
        PanelKind::Picker {
            track: ids[0],
            instrument: false,
            index: None,
        },
        false,
    );
    let items = pk.picker_items(false);
    assert_eq!(items.last().unwrap().slug, hwinsert::SLUG);
    pk.filter.set_text("outboard");
    assert!(pk
        .picker_items(false)
        .iter()
        .any(|e| e.slug == hwinsert::SLUG));
    // The chip menu: PING and PRINT, REARM only when muted.
    let m = super::super::inserts::chip_menu(
        &fx.p,
        ids[0],
        fx.p.slot(a).unwrap(),
        &[],
        (10.0, 10.0),
        R::new(0.0, 0.0, W, H),
    );
    let labels: Vec<String> = m
        .rows
        .iter()
        .filter_map(|r| match r {
            crate::ui::menu::Row::Item { label, .. } => Some(label.clone()),
            _ => None,
        })
        .collect();
    assert!(
        labels.iter().any(|l| l == "PING") && labels.iter().any(|l| l == "PRINT TO A NEW TRACK"),
        "{labels:?}"
    );
    // Its panel.
    let mut p = Panels::new();
    p.show(PanelKind::Hw { slot: a }, false);
    picture(
        &fx,
        &st,
        MixMode::Default,
        Some(&mut p),
        &to("hw-panel.png"),
    );
    assert_eq!(p.hw_name.text(), "1176");
    // OUT + moves the pair and drops the ping (a new round trip).
    let ctx = fx.ctx();
    let mut o = Vec::new();
    p.hw_hit(hw_page::HHit::Out(1), a, &st, &ctx, &mut o);
    let op = ops(&o).pop().expect("an op");
    let Op::SetSlotState { id, state: s1 } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(*id, a);
    let h = HwInsert::parse(s1);
    assert_eq!((h.out, h.input, h.stereo), (4, 2, true));
    assert!(h.ping.is_none());
    // MIX - keeps the ping; it is one undo step per control.
    let mut o = Vec::new();
    p.hw_hit(hw_page::HHit::Mix(-0.05), a, &st, &ctx, &mut o);
    let h = match ops(&o).pop() {
        Some(Op::SetSlotState { state, .. }) => HwInsert::parse(&state),
        x => panic!("{x:?}"),
    };
    assert!((h.mix - 0.75).abs() < 1e-6);
    assert!(h.ping.is_some());
    // P pings; the name field takes letters, Enter keeps the name.
    let mut o = Vec::new();
    assert!(p.key(&KeyEvent::text("p"), &st, &ctx, &mut o));
    assert!(o.iter().any(|x| matches!(
        x,
        PanelOut::Send(ToEngine::Hw {
            cmd: HwCmd::Ping { slot }
        }) if *slot == a
    )));
    p.focus = Some(Field::HwName);
    p.hw_name.set_text("1176 LN");
    let mut o = Vec::new();
    assert!(p.key(&KeyEvent::key(Key::Enter), &st, &ctx, &mut o));
    match ops(&o).pop() {
        Some(Op::SetSlotState { state, .. }) => assert_eq!(HwInsert::parse(&state).name, "1176 LN"),
        x => panic!("{x:?}"),
    }
    // A print running: its bar, CANCEL and Escape cancels it.
    let mut busy = state(&fx, &[(a, ids[0]), (b, ids[1]), (c, ids[2])]);
    busy.hw.live = Some(("Print".into(), 0.42));
    picture(
        &fx,
        &busy,
        MixMode::Default,
        Some(&mut p),
        &to("hw-panel-print.png"),
    );
    let mut o = Vec::new();
    assert!(p.key(&KeyEvent::key(Key::Escape), &busy, &ctx, &mut o));
    assert!(o
        .iter()
        .any(|x| matches!(x, PanelOut::Send(ToEngine::Hw { cmd: HwCmd::Cancel }))));
    assert!(p.is_open(), "Escape cancels the job before it closes");
    // The off insert's panel says why.
    let mut q = Panels::new();
    q.show(PanelKind::Hw { slot: c }, false);
    picture(
        &fx,
        &st,
        MixMode::Default,
        Some(&mut q),
        &to("hw-panel-off.png"),
    );
    // Export says it runs in real time.
    let mut e = Panels::new();
    e.show(PanelKind::Export, false);
    picture(
        &fx,
        &st,
        MixMode::Default,
        Some(&mut e),
        &to("hw-export.png"),
    );
}
