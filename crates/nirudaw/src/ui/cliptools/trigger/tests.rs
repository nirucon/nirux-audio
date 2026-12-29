use super::*;
use crate::trigger::tests::{id, tmp, toms};
use crate::ui::edit_tests::{demo, Fx};

/// The tom recording as the frame would show it, TOM L and TOM R picked.
fn toms_fx(dir: &std::path::Path) -> Fx {
    let mut fx = demo(dir);
    let (p, _) = toms(dir);
    fx.tm = crate::tempo::TempoMap::new(&p.time, p.sample_rate);
    let (l, r) = (id(&p, "TOM L"), id(&p, "TOM R"));
    fx.ui.track = Some(l);
    fx.ui.tracks = vec![l, r];
    fx.ui.clips.clear();
    fx.p = p;
    fx
}

fn wait(d: &mut Dialog, ctx: &Ctx) {
    let t = std::time::Instant::now();
    while d.busy() {
        d.poll(ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(t.elapsed().as_secs() < 120, "the dialog hangs");
    }
    d.poll(ctx);
}

fn open_for(fx: &Fx) -> Dialog {
    request(Vec::new(), None);
    let r = take_request().expect("a request");
    assert_eq!(r.tool, Tool::Trigger);
    let mut out = Vec::new();
    let d = Dialog::new(r, &fx.ctx(), &mut out).expect("the dialog");
    assert!(out.is_empty(), "{out:?}");
    d
}

fn audition(out: &[Action]) -> Option<std::path::PathBuf> {
    out.iter().find_map(|x| match x {
        Action::Send(ToEngine::Audition { path: Some(p) }) => Some(p.clone()),
        _ => None,
    })
}

fn enter() -> KeyEvent {
    KeyEvent {
        key: Some(Key::Enter),
        ..Default::default()
    }
}

const AREA: R = R {
    x: 0.0,
    y: 41.0,
    w: 1366.0,
    h: 703.0,
};

fn click(d: &mut Dialog, ctx: &Ctx, x: f32, y: f32, button: u8) {
    let m = Mouse {
        ev: MouseEv::Down {
            button,
            double: false,
        },
        x,
        y,
        mods: Default::default(),
    };
    assert!(d.mouse(&m, AREA, ctx).is_none(), "the dialog stays open");
    let up = Mouse {
        ev: MouseEv::Up { button },
        x,
        y,
        mods: Default::default(),
    };
    d.mouse(&up, AREA, ctx);
}

/// The hits found on the sum, LEARN by clicks, AUTO SPLIT, PREVIEW and
/// A/B, then NEW MIDI TRACK in one undo step and an audio result sent
/// to the engine as a job that finds the same hits.
#[test]
fn trigger_dialog_learns_splits_previews_and_applies_one_step() {
    let t = tmp("dialog");
    let mut fx = toms_fx(&t.0);
    let ctx = fx.ctx();
    let mut d = open_for(&fx);
    assert_eq!(d.params[0].names, ["THE SUM", "TOM L", "TOM R"]);
    assert!(d.params[1].names.contains(&"SNARE".to_string()), "a KEY");
    wait(&mut d, &ctx);
    assert!(d.tg_ready(), "{}", d.tg_summary(&ctx));
    let n = d.tg.as_ref().unwrap().hits.len();
    assert!(n > 10, "{}", d.tg_summary(&ctx));
    assert!(d.tg_summary(&ctx).starts_with(&format!("{n} hits")));
    // A second slot from its pad (+), then LEARN: a click on a hit is an
    // example of the picked slot.
    let l = d.layout(AREA);
    let (wave, pads) = Dialog::tg_areas(l.preview);
    let plus = d.tg_pad_rects(pads)[1];
    click(&mut d, &ctx, plus.cx(), plus.cy(), 1);
    assert_eq!(d.tg.as_ref().unwrap().settings.slots.len(), 2);
    assert_eq!(d.tg.as_ref().unwrap().slot, 1, "the new slot is picked");
    assert!(d.key(&KeyEvent::text("l"), &ctx).is_none());
    assert!(d.tg.as_ref().unwrap().learn);
    // The truth: every third hit is the low tom (slot 2).
    let hits = d.tg.as_ref().unwrap().hits.clone();
    let x_of = |d: &Dialog, i: usize| d.x_of(wave, hits[i].pos as u64);
    for i in [2usize, 5] {
        let x = x_of(&d, i);
        click(&mut d, &ctx, x, wave.cy() + 10.0, 1);
    }
    assert!(d.key(&KeyEvent::text("1"), &ctx).is_none());
    assert_eq!(d.tg.as_ref().unwrap().slot, 0);
    let _ = d.take_sends();
    for i in [0usize, 1] {
        let x = x_of(&d, i);
        click(&mut d, &ctx, x, wave.cy() + 10.0, 1);
    }
    let st = d.tg.as_ref().unwrap();
    let Split::Learn(ex) = &st.settings.split else {
        panic!("{:?}", st.settings.split)
    };
    assert_eq!(ex.len(), 4);
    let per = tg::per_slot(&st.hits, 2);
    assert!(per[0] > 0 && per[1] > 0, "{per:?}");
    assert!(d.tg_summary(&ctx).contains("LEARN"));
    // AUTO SPLIT (N): two groups.
    assert!(d.key(&KeyEvent::text("n"), &ctx).is_none());
    assert!(matches!(
        d.tg.as_ref().unwrap().settings.split,
        Split::Auto(2)
    ));
    // A right click leaves a hit out.
    let x = x_of(&d, 3);
    click(&mut d, &ctx, x, wave.cy() + 10.0, 3);
    let per = tg::per_slot(&d.tg.as_ref().unwrap().hits, 2);
    assert_eq!(per[2], 1, "{per:?}");
    // PREVIEW (Space) renders then plays; A/B (A) the original.
    assert!(d.key(&KeyEvent::text(" "), &ctx).is_none());
    wait(&mut d, &ctx);
    let with = audition(&d.take_sends()).expect("the preview plays");
    assert!(d.key(&KeyEvent::text("a"), &ctx).is_none());
    let without = audition(&d.take_sends()).expect("A/B plays");
    assert_ne!(with, without);
    assert_ne!(
        std::fs::read(&with).unwrap(),
        std::fs::read(&without).unwrap()
    );
    // NEW MIDI TRACK WITH NIRUDRUMS: one Op, one undo step.
    let at = d.tg_row(RESULT);
    d.params[at].set(To::Midi.index() as f32);
    d.update(&ctx);
    let before = fx.p.clone();
    let out = d.key(&enter(), &ctx).expect("applied");
    let ops: Vec<&Op> = out
        .iter()
        .filter_map(|a| match a {
            Action::Op(o) => Some(o),
            _ => None,
        })
        .collect();
    assert_eq!(ops.len(), 1);
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Say(s) if s.contains("NIRUDRUMS"))));
    let _ = d.stop();
    assert!(!with.exists() && !without.exists());
    let mut h = crate::ops::History::default();
    h.apply(&mut fx.p, ops[0]).unwrap();
    assert_eq!(fx.p.tracks[2].name, "TOM L TRIG MIDI");
    let notes = fx.p.tracks[2].clips[0].midi().unwrap().notes.len();
    assert_eq!(notes, n - 1, "a note per hit, the one left out none");
    h.undo(&mut fx.p).unwrap();
    assert_eq!(fx.p, before);
    // NEW AUDIO TRACK goes to the engine as a job: it finds the same hits.
    let ctx = fx.ctx();
    let mut d = open_for(&fx);
    wait(&mut d, &ctx);
    let shown = d.tg.as_ref().unwrap().hits.clone();
    let out = d.key(&enter(), &ctx).expect("applied");
    let job = out
        .iter()
        .find_map(|a| match a {
            Action::Send(ToEngine::Trigger { job }) => Some(job.clone()),
            _ => None,
        })
        .expect("a job for the engine");
    assert_eq!(job.to, To::Audio);
    let f = tg::Found::of(&t.0, &fx.p, &job).unwrap();
    assert_eq!(f.hits, shown);
}

/// No audio track: a message, no dialog; Esc closes without a change.
#[test]
fn trigger_needs_an_audio_track_and_cancels() {
    let t = tmp("cancel");
    let mut fx = toms_fx(&t.0);
    let ctx = fx.ctx();
    let mut d = open_for(&fx);
    wait(&mut d, &ctx);
    let esc = KeyEvent {
        key: Some(Key::Escape),
        ..Default::default()
    };
    let out = d.key(&esc, &ctx).expect("closed");
    assert!(out.iter().all(|a| !matches!(a, Action::Op(_))));
    fx.ui.track = None;
    fx.ui.tracks.clear();
    request(Vec::new(), None);
    let r = take_request().unwrap();
    let mut out = Vec::new();
    assert!(Dialog::new(r, &fx.ctx(), &mut out).is_none());
    assert!(out
        .iter()
        .any(|a| matches!(a, Action::Say(s) if s.contains("audio track"))));
}

/// TRIGGER's pictures (`NIRUDAW_SHOTS=<dir>`): one slot on the sum,
/// LEARN with two slots, AUTO SPLIT with three, at 1366x768 and 1920x1080
/// in the default theme and a light one.
#[test]
fn trigger_pictures() {
    use crate::ui::peaks::PeakCache;
    use crate::ui::record::RecordView;
    use crate::ui::view::View;
    use niruaudio::gui::canvas::Fonts;
    let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let outd = std::path::PathBuf::from(dir_out);
    std::fs::create_dir_all(&outd).unwrap();
    let t = tmp("shots");
    for theme in ["niru-noir", "niru-carl-larsson"] {
        for (w, h) in [(1366.0f32, 768.0f32), (1920.0, 1080.0)] {
            let mut fx = toms_fx(&t.0);
            fx.theme(theme);
            let short = if theme == "niru-noir" {
                "noir"
            } else {
                "light"
            };
            let area = R::new(0.0, 41.0, w, h - 65.0);
            let shot = |d: &Dialog, fx: &Fx, name: &str| {
                let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
                let mut fonts = Fonts::new();
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
                let mut rv = RecordView::new(
                    Default::default(),
                    std::rc::Rc::new(RefCell::new(PeakCache::new())),
                );
                let ctx = fx.ctx();
                rv.draw(&mut c, area, &ctx);
                d.draw(&mut c, area, &ctx);
                pm.save_png(outd.join(format!("{name}-{short}-{}x{}.png", w as u32, h as u32)))
                    .unwrap();
            };
            let ctx = fx.ctx();
            let mut d = open_for(&fx);
            wait(&mut d, &ctx);
            shot(&d, &fx, "trigger-one-slot");
            // LEARN with two slots: a few examples each.
            d.tg_set(SLOTS, 2.0);
            d.update(&ctx);
            let src = d.tg_row(SOURCE);
            d.tg_set(SLOT, 1.0);
            d.update(&ctx);
            let boom = d.params[src]
                .names
                .iter()
                .position(|x| x == "SYNTH BOOM")
                .unwrap();
            d.params[src].set(boom as f32);
            d.update(&ctx);
            d.tg_learn(&ctx);
            let hits = d.tg.as_ref().unwrap().hits.clone();
            if let Some(st) = d.tg.as_mut() {
                st.settings.split = Split::Learn(vec![
                    (hits[0].pos, 0),
                    (hits[1].pos, 0),
                    (hits[2].pos, 1),
                    (hits[5].pos, 1),
                ]);
            }
            d.update(&ctx);
            shot(&d, &fx, "trigger-learn");
            // AUTO SPLIT with three slots, NEW AUDIO TRACK per slot.
            d.tg_set(SLOTS, 3.0);
            d.update(&ctx);
            d.tg_auto(&ctx);
            let at = d.tg_row(RESULT);
            d.params[at].set(To::AudioPerSlot.index() as f32);
            d.update(&ctx);
            shot(&d, &fx, "trigger-auto-split");
        }
    }
}
