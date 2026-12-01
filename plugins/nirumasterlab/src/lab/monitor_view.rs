//! The monitor strip at the bottom of every page: what the speakers get
//! (stereo, mono, mid, side, swap, polarity, dim, mute), the monitor
//! volume and the estimated listening level from the calibration.
use crate::lab::fields::{self, FieldId};
use crate::lab::monitor::{shared as mon, MODES};
use crate::lab::ui_slot;
use crate::lab::widgets::{btn, caption, clear_hits, find, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::monitor::ListenSim;
use std::sync::atomic::Ordering;

pub const ID_MONITOR: u32 = 19;

const MODE: u32 = 1;
const POL_L: u32 = 2;
const POL_R: u32 = 3;
const DIM: u32 = 4;
const MUTE: u32 = 5;
const NOISE: u32 = 6;
const SIM: u32 = 7;

pub fn look(shared: &Shared) -> u64 {
    let m = mon();
    crate::ui::LISTEN_MARK.store(m.target_lufs().to_bits(), Ordering::Relaxed);
    let mut k = m.mode.load(Ordering::Relaxed) as u64;
    k = k * 31 + m.pol_l.load(Ordering::Relaxed) as u64;
    k = k * 31 + m.pol_r.load(Ordering::Relaxed) as u64;
    k = k * 31 + m.dim.load(Ordering::Relaxed) as u64;
    k = k * 31 + m.mute.load(Ordering::Relaxed) as u64;
    k = k * 31 + m.noise.load(Ordering::Relaxed) as u64;
    k = k * 31 + m.sim.load(Ordering::Relaxed) as u64;
    k ^= (m.volume.get().to_bits() as u64) << 7;
    // The SPL readout follows the short-term loudness (in 0.5 dB steps).
    k ^= ((ui_slot(shared, crate::ui::scope::SHORT) * 2.0).round() as i64 as u64) << 30;
    k ^ crate::lab::views::look_base()
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_MONITOR);
    let m = mon();
    let y = rect.y + 4.0;
    let h = 22.0;
    caption(c, rect.x + 2.0, rect.y + 10.0, pal, "MONITOR");
    let mut x = rect.x + 60.0;
    let mode = m.mode.load(Ordering::Relaxed) as usize;
    for (k, (_, name)) in MODES.iter().enumerate() {
        let w = if k == 4 { 66.0 } else { 54.0 };
        btn(
            c,
            ID_MONITOR,
            R::new(x, y, w, h),
            pal,
            name,
            mode == k,
            Act::Pick(MODE, k),
            match k {
                0 => "Stereo",
                1 => "Mono fold-down, (L+R) x 0.71: power kept",
                2 => "The mid of M/S, (L+R)/2: what mono keeps",
                3 => "The side, (L-R)/2: width, reverb, phase trouble",
                _ => "Left and right exchanged",
            },
        );
        x += w + 4.0;
    }
    x += 8.0;
    for (cmd, label, on, help) in [
        (
            POL_L,
            "Ø L",
            m.pol_l.load(Ordering::Relaxed),
            "Invert the left polarity",
        ),
        (
            POL_R,
            "Ø R",
            m.pol_r.load(Ordering::Relaxed),
            "Invert the right polarity",
        ),
        (
            DIM,
            "DIM",
            m.dim.load(Ordering::Relaxed),
            "Dim the monitors",
        ),
        (
            MUTE,
            "MUTE",
            m.mute.load(Ordering::Relaxed),
            "Mute the monitors",
        ),
    ] {
        btn(
            c,
            ID_MONITOR,
            R::new(x, y, 50.0, h),
            pal,
            label,
            on,
            Act::Cmd(cmd),
            help,
        );
        x += 54.0;
    }
    x += 8.0;
    caption(c, x, rect.y + 10.0, pal, "VOLUME");
    fields::field(
        c,
        ID_MONITOR,
        R::new(x + 46.0, y + 1.0, 56.0, h - 2.0),
        pal,
        "",
        FieldId::MonVolume,
        &format!("{:+.1} dB", m.volume.get()),
        "Monitor volume (dB; 0 = calibrated; wheel)",
    );
    x += 112.0;
    let noise = m.noise.load(Ordering::Relaxed);
    btn(
        c,
        ID_MONITOR,
        R::new(x, y, 64.0, h),
        pal,
        match noise {
            1 => "NOISE LR",
            2 => "NOISE L",
            3 => "NOISE R",
            _ => "NOISE",
        },
        noise != 0,
        Act::Cmd(NOISE),
        "Calibration pink noise: both, left, right, off",
    );
    x += 72.0;
    // Listening simulations (monitor only, approximations).
    let sim = ListenSim::from_index(m.sim.load(Ordering::Relaxed));
    btn(
        c,
        ID_MONITOR,
        R::new(x, y, 104.0, h),
        pal,
        &format!("SIM: {}", sim.name()),
        sim != ListenSim::Off,
        Act::Cmd(SIM),
        "Phone, laptop, car, earbuds, speaker (right click back)",
    );
    // The estimated listening level.
    let st = ui_slot(shared, crate::ui::scope::SHORT);
    let target = m.target_spl.get();
    let line = if sim != ListenSim::Off {
        format!(
            "{} SIMULATION: AN APPROXIMATION, MONITOR ONLY, NEVER RENDERED",
            sim.name()
        )
    } else if st > -70.0 {
        format!(
            "~{:.0} dB SPL now (target {:.0}: {:.1} LUFS)",
            m.spl_of(st),
            target,
            m.target_lufs()
        )
    } else {
        format!("target {:.0} dB SPL at {:.1} LUFS", target, m.target_lufs())
    };
    c.text(
        Face::Sans,
        8.5,
        rect.right() - 4.0,
        rect.y + 9.0,
        Align::Right,
        crate::lab::widgets::ink(pal),
        0.75,
        &line,
    );
    let _ = x;
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, _shared: &Shared) -> bool {
    let m = mon();
    let found = find(ID_MONITOR, x, y);
    match ev {
        MouseEvent::Down { button: 1, .. } => {
            let Some((_, act, _)) = found else {
                return false;
            };
            let flip = |b: &std::sync::atomic::AtomicBool| {
                b.store(!b.load(Ordering::Relaxed), Ordering::Relaxed)
            };
            match act {
                Act::Pick(MODE, k) => m.mode.store(k as u32, Ordering::Relaxed),
                Act::Cmd(POL_L) => flip(&m.pol_l),
                Act::Cmd(POL_R) => flip(&m.pol_r),
                Act::Cmd(DIM) => flip(&m.dim),
                Act::Cmd(MUTE) => flip(&m.mute),
                Act::Cmd(NOISE) => {
                    let n = (m.noise.load(Ordering::Relaxed) + 1) % 4;
                    m.noise.store(n, Ordering::Relaxed);
                }
                Act::Cmd(SIM) => {
                    let n = (m.sim.load(Ordering::Relaxed) + 1) % 6;
                    m.sim.store(n, Ordering::Relaxed);
                }
                _ => return false,
            }
            if let Some(a) = crate::lab::app::app() {
                a.changed();
            }
            true
        }
        MouseEvent::Down { button: 3, .. } => {
            if let Some((_, Act::Cmd(SIM), _)) = found {
                let n = (m.sim.load(Ordering::Relaxed) + 5) % 6;
                m.sim.store(n, Ordering::Relaxed);
                if let Some(a) = crate::lab::app::app() {
                    a.changed();
                }
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, shift } => {
            if let Some((_, Act::Field(FieldId::MonVolume), _)) = found {
                let step = if shift { 0.1 } else { 1.0 };
                let v = (m.volume.get() + dy.signum() * step).clamp(-60.0, 12.0);
                m.volume.set((v * 10.0).round() / 10.0);
                m.save();
                if let Some(a) = crate::lab::app::app() {
                    a.changed();
                }
                return true;
            }
            false
        }
        _ => false,
    }
}
