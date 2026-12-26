//! 1.6.3 rec: offscreen pictures of the Record view for the polish pass
//! (`NIRUDAW_SHOTS=<dir> cargo test --release record_shots`): the track
//! headers with long plugin and preset names, the clip headers of short
//! clips with takes and loops, the toolbar, the clip menu with PROCESS
//! open and the SIZE menu, at 1366x768, 1920x1080 and 1920x1172 at scale
//! 1.5 (like a 14 inch laptop). Without NIRUDAW_SHOTS it does nothing.
use super::*;
use crate::ui::edit_tests::{demo, tmpdir, AUDIO, DRONE, MELODY};
use niruaudio::gui::canvas::Fonts;

/// Width, height, scale and the file name tag.
const SIZES: [(u32, u32, f32, &str); 3] = [
    (1366, 768, 1.0, "1366x768"),
    (1920, 1080, 1.0, "1920x1080"),
    (1920, 1172, 1.5, "1920x1172-s15"),
];

/// The demo with long plugin and preset names and short clips with takes
/// and loops on the VOICE track.
fn fixture(dir: &std::path::Path) -> crate::ui::edit_tests::Fx {
    let mut fx = demo(dir);
    fx.ui.view = ViewId::Record;
    fx.ui.edit_clip = None;
    for t in fx.p.tracks.iter_mut() {
        let t = Arc::make_mut(t);
        if let Some(i) = t.instrument.as_mut() {
            i.state = match t.clips.first().map(|c| c.id) {
                Some(MELODY) => "preset = \"Spirit Throat Chant\"\n".into(),
                Some(DRONE) => "preset = \"Lanternless Hymn Of The Deep\"\n".into(),
                _ => "preset = \"Kit Of Bones\"\nmodified = 1\n".into(),
            };
        }
        if t.kind == TrackKind::Audio {
            let base = t
                .clips
                .iter()
                .find(|c| c.id == AUDIO)
                .map(|c| (**c).clone())
                .expect("the voice");
            // Short clips: about 35, 63 and 115 pixels at the first zoom.
            for (k, (start, secs, name, looped)) in [
                (20.0, 1.2, "vocal double", false),
                (23.0, 2.2, "vocal double", true),
                (27.0, 4.0, "lead vocal take with a long name", true),
            ]
            .into_iter()
            .enumerate()
            {
                let mut c = base.clone();
                c.id = 9001 + k as u32;
                c.start = start;
                c.name = name.into();
                c.take = 1;
                if let ClipData::Audio {
                    frames,
                    looped: l,
                    fade_in,
                    fade_out,
                    ..
                } = &mut c.data
                {
                    *frames = (48_000.0 * secs) as u64;
                    *fade_in = 0;
                    *fade_out = 0;
                    if looped {
                        *l = Some((*frames / 2, 0));
                    }
                }
                t.clips.push(Arc::new(c));
            }
            t.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        }
    }
    fx.version += 1;
    fx
}

fn mv(ev: MouseEv, x: f32, y: f32) -> Mouse {
    Mouse {
        ev,
        x,
        y,
        mods: Mods::default(),
    }
}

/// Draw the view into a picture of `w` x `h` pixels at `scale`.
fn picture(
    v: &mut RecordView,
    fx: &crate::ui::edit_tests::Fx,
    (w, h, scale): (u32, u32, f32),
    path: &std::path::Path,
) {
    let (lw, lh) = (w as f32 / scale, h as f32 / scale);
    let mut pm = tiny_skia::Pixmap::new(w, h).expect("pixmap");
    let mut fonts = Fonts::new();
    let mut c = Canvas::new(&mut pm, scale, &mut fonts);
    c.rect(R::new(0.0, 0.0, lw, lh), fx.pal.chassis, 1.0);
    let ctx = fx.ctx();
    v.draw(&mut c, view_rect(lw, lh), &ctx);
    pm.save_png(path).expect("png");
}

/// Where the app puts the view: under the top bar, over the status line.
fn view_rect(lw: f32, lh: f32) -> R {
    R::new(0.0, 41.0, lw, lh - 65.0)
}

#[test]
fn record_shots() {
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("shots dir");
    let dir = tmpdir("rec163-shots");
    for (w, h, scale, tag) in SIZES {
        let (lw, lh) = (w as f32 / scale, h as f32 / scale);
        let r = view_rect(lw, lh);
        let size = (w, h, scale);
        // The view as it opens, the pointer on the instrument chip.
        let fx = fixture(&dir);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let mut o = Vec::new();
        v.mouse(&mv(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
        picture(&mut v, &fx, size, &out.join(format!("record-{tag}.png")));
        let g = v.geo(r, &fx.ctx());
        for (ti, what) in [(1usize, "inst"), (0, "preset")] {
            let t = &fx.p.tracks[ti];
            let row = *g
                .rows
                .iter()
                .find(|row| row.kind == RowKind::Track(ti))
                .expect("row");
            if let Some(ch) = v.chip_rects(&g, &row, t) {
                let at = if what == "inst" { ch.inst } else { ch.preset };
                if let Some(a) = at {
                    let mut o = Vec::new();
                    v.mouse(&mv(MouseEv::Move, a.cx(), a.cy()), r, &fx.ctx(), &mut o);
                    picture(
                        &mut v,
                        &fx,
                        size,
                        &out.join(format!("header-tip-{what}-{tag}.png")),
                    );
                }
            }
        }
        // The clip menu of the voice, PROCESS open.
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let mut o = Vec::new();
        v.mouse(&mv(MouseEv::Move, 1.0, 1.0), r, &fx.ctx(), &mut o);
        let ctx = fx.ctx();
        let g = v.geo(r, &ctx);
        let (ti, clip) = ctx
            .project
            .tracks
            .iter()
            .enumerate()
            .find_map(|(i, t)| t.clips.iter().find(|c| c.id == AUDIO).map(|c| (i, c)))
            .expect("voice");
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(ti))
            .expect("row");
        let cr = v.clip_rect(&g, &row, clip, ctx.tm);
        let (x, y) = (cr.x + cr.w * 0.6, cr.y + cr.h * 0.6);
        v.mouse(
            &mv(
                MouseEv::Down {
                    button: 3,
                    double: false,
                },
                x,
                y,
            ),
            r,
            &ctx,
            &mut o,
        );
        v.mouse(&mv(MouseEv::Up { button: 3 }, x, y), r, &ctx, &mut o);
        picture(&mut v, &fx, size, &out.join(format!("clipmenu-{tag}.png")));
        if let Some((_, m)) = v.clip_menu.as_mut() {
            let i = m.rows.iter().position(
                |row| matches!(row, crate::ui::menu::Row::Sub { label, .. } if label == "PROCESS"),
            );
            if let Some(i) = i {
                let pr = m.row_rect(i);
                m.hover_at(pr.cx(), pr.cy());
                // A grouped PROCESS (1.6.3): its first group open too.
                if let Some((_, s)) = m.sub.as_mut() {
                    if matches!(s.rows.first(), Some(crate::ui::menu::Row::Sub { .. })) {
                        let fr = s.row_rect(0);
                        s.hover_at(fr.cx(), fr.cy());
                    }
                }
            }
        }
        picture(
            &mut v,
            &fx,
            size,
            &out.join(format!("clipmenu-process-{tag}.png")),
        );
        // The SIZE menu.
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let mut o = Vec::new();
        v.mouse(&mv(MouseEv::Move, 1.0, 1.0), r, &ctx, &mut o);
        let g = v.geo(r, &ctx);
        if let Some((sr, _)) = v.size_chips(&g) {
            let down = MouseEv::Down {
                button: 1,
                double: false,
            };
            v.mouse(&mv(down, sr.cx(), sr.cy()), r, &ctx, &mut o);
            v.mouse(
                &mv(MouseEv::Up { button: 1 }, sr.cx(), sr.cy()),
                r,
                &ctx,
                &mut o,
            );
            picture(&mut v, &fx, size, &out.join(format!("sizemenu-{tag}.png")));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Mix view with a VCA of two tracks in every look, at the sizes
/// above (the VCA tag and the member count against the fader scale).
#[test]
fn mix_vca_shots() {
    use crate::ui::mix::{MixMode, MixView};
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("shots dir");
    let dir = tmpdir("rec163-vca");
    let mut fx = demo(&dir);
    let members: Vec<u32> =
        fx.p.tracks
            .iter()
            .filter(|t| t.kind != TrackKind::Bus)
            .take(2)
            .map(|t| t.id)
            .collect();
    crate::ops::apply(
        &mut fx.p,
        &Op::NewVca {
            name: String::new(),
            members,
        },
    )
    .expect("vca");
    fx.version += 1;
    for (w, h, scale, tag) in SIZES {
        for mode in MixMode::ALL {
            let mut mv = MixView::new(Default::default());
            mv.mode = mode;
            let (lw, lh) = (w as f32 / scale, h as f32 / scale);
            let mut pm = tiny_skia::Pixmap::new(w, h).expect("pixmap");
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, scale, &mut fonts);
            c.rect(R::new(0.0, 0.0, lw, lh), fx.pal.chassis, 1.0);
            let ctx = fx.ctx();
            View::draw(&mut mv, &mut c, view_rect(lw, lh), &ctx);
            pm.save_png(out.join(format!("mix-vca-{}-{tag}.png", mode.name().to_lowercase())))
                .expect("png");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 1.6.6 mix: inserts and sends in every look (a guitar chain with one
/// insert bypassed, sends to a reverb and a delay return), an insert's
/// menu and an empty send's menu in CONSOLE, and Record's empty room
/// menu, at the sizes above.
#[test]
fn mix_insert_shots() {
    use crate::ui::inserts::{chip_menu, new_return, send_menu, ReturnKind};
    use crate::ui::mix::{MixMode, MixView};
    let Some(out) = std::env::var_os("NIRUDAW_SHOTS") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("shots dir");
    let dir = tmpdir("mix166-shots");
    let mut fx = demo(&dir);
    // The demo numbers its slots by hand: new ids above them.
    fx.p.next_id = fx.p.next_id.max(10_000);
    let ids: Vec<u32> = fx.p.tracks.iter().map(|t| t.id).collect();
    let chains: [&[&str]; 3] = [
        &["nirurig", "nirueq", "nirucomp", "nirutape", "niruverb"],
        &["nirucomp", "nirudelay"],
        &["nirugate"],
    ];
    for (id, chain) in ids.iter().zip(chains) {
        for plugin in chain {
            crate::ops::apply(
                &mut fx.p,
                &Op::AddSlot {
                    track: *id,
                    plugin: plugin.to_string(),
                    instrument: false,
                    index: None,
                    state: String::new(),
                },
            )
            .expect("slot");
        }
    }
    // One bypassed insert.
    let eq = fx.p.tracks[0]
        .fx
        .iter()
        .find(|s| s.plugin == "nirueq")
        .map(|s| s.id)
        .expect("eq");
    crate::ops::apply(&mut fx.p, &Op::BypassSlot { id: eq, on: true }).expect("bypass");
    for kind in [ReturnKind::Reverb, ReturnKind::Delay] {
        let (op, _, _) = new_return(&fx.p, ids[0], kind);
        crate::ops::apply(&mut fx.p, &op).expect("return");
    }
    fx.version += 1;
    for (w, h, scale, tag) in SIZES {
        let (lw, lh) = (w as f32 / scale, h as f32 / scale);
        let r = view_rect(lw, lh);
        for mode in MixMode::ALL {
            for menu in [None, Some("insert"), Some("send")] {
                if menu.is_some() && mode != MixMode::Console {
                    continue;
                }
                let mut mv = MixView::new(Default::default());
                mv.mode = mode;
                let ctx = fx.ctx();
                match menu {
                    Some("insert") => {
                        let t = &ctx.project.tracks[0];
                        mv.show_menu(chip_menu(
                            ctx.project,
                            t.id,
                            &t.fx[0],
                            &[],
                            (180.0, 300.0),
                            r,
                        ));
                    }
                    Some("send") => {
                        let t = &ctx.project.tracks[1];
                        mv.show_menu(send_menu(ctx.project, t, (260.0, 320.0), r));
                    }
                    _ => {}
                }
                let mut pm = tiny_skia::Pixmap::new(w, h).expect("pixmap");
                let mut fonts = Fonts::new();
                let mut c = Canvas::new(&mut pm, scale, &mut fonts);
                c.rect(R::new(0.0, 0.0, lw, lh), fx.pal.chassis, 1.0);
                View::draw(&mut mv, &mut c, r, &ctx);
                let name = match menu {
                    Some(m) => format!("mix-ins-{}-{m}menu-{tag}.png", mode.name().to_lowercase()),
                    None => format!("mix-ins-{}-{tag}.png", mode.name().to_lowercase()),
                };
                pm.save_png(out.join(name)).expect("png");
            }
        }
        // Record: the empty room's menu under the last track.
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let mut o = Vec::new();
        let ctx = fx.ctx();
        v.mouse(&mv(MouseEv::Move, 1.0, 1.0), r, &ctx, &mut o);
        let g = v.geo(r, &ctx);
        let y = g
            .rows
            .last()
            .map(|row| row.y + row.h + 30.0)
            .unwrap_or(r.y + 100.0);
        let x = g.body.x + 60.0;
        let down = MouseEv::Down {
            button: 3,
            double: false,
        };
        v.mouse(&mv(down, x, y), r, &ctx, &mut o);
        v.mouse(&mv(MouseEv::Up { button: 3 }, x, y), r, &ctx, &mut o);
        picture(
            &mut v,
            &fx,
            size_of(w, h, scale),
            &out.join(format!("record-empty-menu-{tag}.png")),
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn size_of(w: u32, h: u32, scale: f32) -> (u32, u32, f32) {
    (w, h, scale)
}
