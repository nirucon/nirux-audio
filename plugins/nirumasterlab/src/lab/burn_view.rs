//! The burn panel of the Disc page: a reference audio CD in disc-at-once
//! with CD-Text and ISRCs through cdrdao, from the DDP image (the last
//! render's, or the one opened in the reader), then read back with
//! cdparanoia and compared with the image sample by sample. Simulate
//! runs the whole write with the laser off. Also the plant documents
//! (PQ sheet, ISRC list, label copy).
use crate::lab::app::{app, App, Job};
use crate::lab::fields::{self, scratch, FieldId};
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, hit, ink, panel, txt, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::burn;
use std::sync::atomic::Ordering;
use std::time::Instant;

pub const ID_BURN: u32 = crate::lab::views::ID_DDP;

const DRIVES: u32 = 101;
const DRIVE: u32 = 102;
const SIM: u32 = 103;
const VERIFY_AFTER: u32 = 104;
const BURN: u32 = 105;
const CANCEL: u32 = 106;
const VERIFY: u32 = 107;
const DOCS: u32 = 108;

/// The burner's state in the app.
#[derive(Default)]
pub struct Burner {
    pub drives: Vec<burn::Drive>,
    pub drive: usize,
    pub media: String,
    pub simulate: bool,
    pub verify_after: bool,
    pub busy: bool,
    pub progress: std::sync::Arc<burn::BurnProgress>,
    pub lines: Vec<String>,
    pub armed: Option<Instant>,
}

pub fn burner() -> &'static std::sync::Mutex<Burner> {
    static B: std::sync::OnceLock<std::sync::Mutex<Burner>> = std::sync::OnceLock::new();
    B.get_or_init(|| {
        std::sync::Mutex::new(Burner {
            simulate: true,
            verify_after: true,
            ..Default::default()
        })
    })
}

fn lock() -> std::sync::MutexGuard<'static, Burner> {
    burner().lock().unwrap_or_else(|e| e.into_inner())
}

/// The DDP image to burn: the one open in the reader, else the last render's.
pub fn image(a: &App) -> Option<nirumasterlab_core::ddp::DdpImage> {
    let st = a.state();
    if let Some(d) = &st.ddp {
        return Some(d.clone());
    }
    let dir = st.outcome.as_ref().map(|o| o.folder.join("CD/DDP"))?;
    drop(st);
    nirumasterlab_core::ddp::read(&dir).ok()
}

pub fn look() -> u64 {
    let b = lock();
    let p = b.progress.get();
    (p.fraction * 1000.0) as u64
        ^ (p.stage.len() as u64) << 20
        ^ (b.lines.len() as u64) << 30
        ^ b.busy as u64
}

pub fn draw(c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) {
    clear_hits(ID_BURN);
    let id = ID_BURN;
    let Some(a) = app() else { return };
    let x = rect.x + 10.0;
    let w = rect.w - 20.0;
    panel(
        c,
        rect,
        pal,
        "BURN A REFERENCE CD (DAO, CD-TEXT, ISRC) AND VERIFY",
    );
    let tools = burn::status_line();
    let t = fit(c, &tools, 9.0, w);
    c.text(
        Face::Sans,
        9.0,
        x,
        rect.y + 20.0,
        Align::Left,
        ink(pal),
        0.75,
        &t,
    );
    let img = image(a);
    let src = match &img {
        Some(i) => format!(
            "Image: {} ({} tracks, {})",
            i.dir.display(),
            i.disc.tracks.len(),
            nirumasterlab_core::cd::format_msf(i.disc.total_sectors)
        ),
        None => "No image yet: render the CD deliverable, or OPEN DDP on the left".into(),
    };
    let src = fit(c, &src, 9.0, w);
    txt(
        c,
        x,
        rect.y + 36.0,
        pal,
        if img.is_some() { 0.95 } else { 0.6 },
        &src,
    );
    let b = lock();
    let mut y = rect.y + 58.0;
    btn(
        c,
        id,
        R::new(x, y, 110.0, 20.0),
        pal,
        "FIND DRIVES",
        false,
        Act::Cmd(DRIVES),
        "Look for CD writers and the disc in them",
    );
    y += 26.0;
    if b.drives.is_empty() {
        txt(c, x, y, pal, 0.6, "No drives listed yet.");
        y += 22.0;
    }
    for (k, d) in b.drives.iter().enumerate().take(4) {
        let r = R::new(x - 4.0, y - 2.0, w + 8.0, 17.0);
        if k == b.drive {
            c.rrect(r, 2.0, ink(pal), 0.14);
        }
        let can = if d.can_write_cd_r {
            "writes CD-R"
        } else {
            "reads only"
        };
        let l = fit(c, &format!("{}  {}  ({can})", d.device, d.label()), 9.5, w);
        txt(c, x, y, pal, 1.0, &l);
        hit(id, r, Act::Pick(DRIVE, k), "Use this drive");
        y += 18.0;
    }
    if !b.media.is_empty() {
        let m = fit(c, &b.media, 9.0, w);
        c.text(Face::Sans, 9.0, x, y, Align::Left, ink(pal), 0.8, &m);
        y += 18.0;
    }
    y += 10.0;
    let busy = b.busy;
    let sim = b.simulate;
    let ver = b.verify_after;
    let armed = b.armed.is_some_and(|t| t.elapsed().as_secs_f32() < 4.0);
    let p = b.progress.get();
    let lines = b.lines.clone();
    drop(b);
    fields::field(
        c,
        id,
        R::new(x, y, 70.0, 30.0),
        pal,
        "SPEED",
        FieldId::BurnSpeed,
        &scratch(FieldId::BurnSpeed),
        "Write speed (x); empty: the drive's choice. Slow (8 to 16x) burns read best",
    );
    btn(
        c,
        id,
        R::new(x + 80.0, y + 11.0, 90.0, 19.0),
        pal,
        "SIMULATE",
        sim,
        Act::Cmd(SIM),
        "A full run with the laser off (cdrdao simulate)",
    );
    btn(
        c,
        id,
        R::new(x + 174.0, y + 11.0, 110.0, 19.0),
        pal,
        "VERIFY AFTER",
        ver,
        Act::Cmd(VERIFY_AFTER),
        "Read the disc back and compare it with the image",
    );
    y += 40.0;
    let label = if busy {
        "WORKING..."
    } else if armed {
        "SURE? CLICK AGAIN"
    } else if sim {
        "SIMULATE"
    } else {
        "BURN"
    };
    btn(
        c,
        id,
        R::new(x, y, 150.0, 24.0),
        pal,
        label,
        busy || armed,
        Act::Cmd(BURN),
        "Write the disc (click twice); with SIMULATE on, nothing is written",
    );
    btn(
        c,
        id,
        R::new(x + 156.0, y, 80.0, 24.0),
        pal,
        "CANCEL",
        false,
        Act::Cmd(CANCEL),
        "Stop",
    );
    btn(
        c,
        id,
        R::new(x + 242.0, y, 100.0, 24.0),
        pal,
        "VERIFY ONLY",
        false,
        Act::Cmd(VERIFY),
        "Read the disc in the drive and compare it with the image",
    );
    btn(
        c,
        id,
        R::new(x + 348.0, y, (w - 348.0).max(80.0), 24.0),
        pal,
        "CD PLANT PAPERS",
        false,
        Act::Cmd(DOCS),
        "For the pressing plant: PQ sheet (track starts), ISRC list and label copy (text, HTML, PDF) next to the DDP",
    );
    y += 32.0;
    let pb = R::new(x, y, w, 10.0);
    c.rrect_stroke(pb, 2.0, ink(pal), 0.3, 1.0);
    if p.fraction > 0.0 {
        c.rect(
            R::new(
                pb.x + 1.0,
                pb.y + 1.0,
                (pb.w - 2.0) * p.fraction.clamp(0.0, 1.0),
                pb.h - 2.0,
            ),
            pal.accent,
            0.8,
        );
    }
    y += 16.0;
    caption(c, x, y, pal, &p.stage.to_uppercase());
    y += 16.0;
    for l in lines
        .iter()
        .rev()
        .take(((rect.bottom() - y - 6.0) / 14.0).max(0.0) as usize)
        .rev()
    {
        let l = fit(c, l, 9.0, w);
        let warn = l.contains("FAIL") || l.contains("mismatch") || l.contains("error");
        c.text(
            Face::Sans,
            9.0,
            x,
            y,
            Align::Left,
            if warn { pal.warn } else { ink(pal) },
            0.9,
            &l,
        );
        y += 14.0;
    }
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, _shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(ID_BURN, x, y) else {
        return false;
    };
    match act {
        Act::Cmd(DRIVES) => a.job(Job::Drives),
        Act::Pick(DRIVE, k) => {
            lock().drive = k;
            a.job(Job::Drives);
        }
        Act::Cmd(SIM) => {
            let mut b = lock();
            b.simulate = !b.simulate;
        }
        Act::Cmd(VERIFY_AFTER) => {
            let mut b = lock();
            b.verify_after = !b.verify_after;
        }
        Act::Cmd(BURN) => {
            let mut b = lock();
            if b.busy {
                return true;
            }
            let armed = b.armed.is_some_and(|t| t.elapsed().as_secs_f32() < 4.0);
            if armed {
                b.armed = None;
                b.busy = true;
                drop(b);
                a.job(Job::Burn);
            } else {
                b.armed = Some(Instant::now());
            }
        }
        Act::Cmd(CANCEL) => lock().progress.cancel(),
        Act::Cmd(VERIFY) => {
            let mut b = lock();
            if !b.busy {
                b.busy = true;
                drop(b);
                a.job(Job::Verify);
            }
        }
        Act::Cmd(DOCS) => a.job(Job::PlantDocs),
        _ => return false,
    }
    a.changed();
    true
}

/// The worker's half.
pub fn drives_job(a: &App) {
    let drives = burn::list_drives();
    let (dev, n) = {
        let mut b = lock();
        b.drives = drives;
        if b.drive >= b.drives.len() {
            b.drive = 0;
        }
        (
            b.drives.get(b.drive).map(|d| d.device.clone()),
            b.drives.len(),
        )
    };
    let media = match dev {
        Some(d) if burn::tools().cdrdao.is_some() => match burn::disk_info(burn::tools(), &d) {
            Ok(m) => m.describe(),
            Err(e) => format!("No disc information: {e}"),
        },
        Some(_) => "Install cdrdao to see the disc in the drive".into(),
        None => String::new(),
    };
    lock().media = media;
    if n == 0 {
        a.status("No CD drive found");
    }
}

fn log(line: String) {
    lock().lines.push(line);
}

pub fn burn_job(a: &App, verify_only: bool) {
    let progress = {
        let mut b = lock();
        b.progress = std::sync::Arc::new(burn::BurnProgress::new());
        b.lines.clear();
        b.progress.clone()
    };
    let res = (|| -> Result<(), String> {
        let img = image(a).ok_or("no DDP image: render the CD deliverable first")?;
        let (dev, sim, ver) = {
            let b = lock();
            let d = b.drives.get(b.drive).ok_or("find the drives first")?;
            (d.device.clone(), b.simulate, b.verify_after)
        };
        let work = img.dir.parent().unwrap_or(&img.dir).join("Burn");
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
        if !verify_only {
            let toc = work.join("disc.toc");
            burn::write_toc(&img.disc, &img.image_file, &toc)?;
            let mut job = burn::BurnJob::new(&dev, &toc);
            job.simulate = sim;
            job.speed = scratch(FieldId::BurnSpeed).trim().parse().ok();
            log(format!(
                "{} on {dev}",
                if sim { "Simulating" } else { "Burning" }
            ));
            let out = burn::burn(&job, &progress)?;
            log(out.summary);
            for w in out.warnings {
                log(w);
            }
            if sim || !ver {
                return Ok(());
            }
        }
        let job = burn::VerifyJob::new(&dev, &img.image_file, &img.disc, &work);
        let out = burn::verify(&job, &progress)?;
        log(out.summary);
        for d in out.details.into_iter().take(8) {
            log(d);
        }
        Ok(())
    })();
    if let Err(e) = res {
        log(format!("FAIL: {e}"));
        a.status(&e);
    }
    lock().busy = false;
    a.changed();
}

pub fn docs_job(a: &App) {
    let Some(img) = image(a) else {
        a.status("Render the CD deliverable first (the documents follow the DDP)");
        return;
    };
    let p = a.project_now();
    let md5 = nirumasterlab_core::md5::file_hex(&img.image_file).unwrap_or_default();
    let extra = nirumasterlab_core::plantdocs::PlantExtra {
        ddp_md5: md5,
        created: nirumasterlab_core::render::now_local().1,
        ..Default::default()
    };
    let dir = img.dir.parent().unwrap_or(&img.dir).join("Plant");
    match nirumasterlab_core::plantdocs::write_plant_docs(&dir, &img.disc, &p, &extra) {
        Ok(files) => {
            log(format!(
                "{} plant documents in {}",
                files.len(),
                dir.display()
            ));
            a.status("Plant documents written");
        }
        Err(e) => a.status(&e),
    }
    let _ = Ordering::Relaxed;
}
