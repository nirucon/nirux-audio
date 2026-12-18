//! The standalone app's SETUP page: the audio output and buffer, the audio
//! input (capture device, how its channels are taken, a level meter) and
//! the MIDI routing table: one row per MIDI device (with its activity
//! light), a box per NIRUDAMB channel and one for the global controls.
//! Every action is a plain left click on a big target (touchpads too).
use super::*;
use std::sync::atomic::AtomicUsize;

pub(crate) struct SetupLayout {
    pub(crate) devices: R,
    /// ADVANCED: list raw hw: and HDMI outputs too.
    pub(crate) advanced: R,
    pub(crate) buffers: R,
    pub(crate) inputs: R,
    pub(crate) modes: R,
    pub(crate) meter: R,
    /// The routing table: its header row and the first device row.
    pub(crate) table: R,
    pub(crate) chan: R,
    pub(crate) clock: R,
    /// 0.21: RECORD STEMS on or off, and the stems' format.
    pub(crate) stems: R,
    pub(crate) stem_format: R,
    /// 0.23: the app's default register, ceiling and floor (every patch
    /// without its own plays in it).
    pub(crate) register: R,
    /// 0.31: NIRU SYNC on or off, over the LAN, MIDI clock out.
    pub(crate) sync: R,
    pub(crate) sync_lan: R,
    pub(crate) clock_out: R,
}

/// Rows in each list and table.
const OUT_ROWS: usize = 6;
const IN_ROWS: usize = 3;
pub(crate) const ROUTE_ROWS: usize = 7;
const ROUTE_ROW_H: f32 = 30.0;
const HEAD_H: f32 = 24.0;
const NAME_W: f32 = 124.0;
const CELL_W: f32 = 30.0;
const PULSE_W: f32 = 44.0;
const GLOBAL_W: f32 = 50.0;

pub(crate) fn setup_layout(r: R) -> SetupLayout {
    let left = r.x + 24.0;
    let right = r.x + 480.0;
    SetupLayout {
        devices: R::new(left, r.y + 40.0, 430.0, ROW * OUT_ROWS as f32),
        advanced: R::new(left + 330.0, r.y + 12.0, 100.0, 22.0),
        buffers: R::new(left, r.y + 212.0, 430.0, 30.0),
        inputs: R::new(left, r.y + 312.0, 430.0, ROW * IN_ROWS as f32),
        modes: R::new(left, r.y + 394.0, 430.0, 30.0),
        meter: R::new(left + 150.0, r.y + 280.0, 280.0, 8.0),
        table: R::new(
            right,
            r.y + 40.0,
            r.right() - 24.0 - right,
            HEAD_H + ROUTE_ROW_H * ROUTE_ROWS as f32,
        ),
        chan: R::new(right, r.y + 282.0, 200.0, 28.0),
        clock: R::new(
            right + 220.0,
            r.y + 282.0,
            r.right() - 24.0 - right - 220.0,
            28.0,
        ),
        stems: R::new(right, r.y + 316.0, 200.0, 28.0),
        stem_format: R::new(
            right + 220.0,
            r.y + 316.0,
            r.right() - 24.0 - right - 220.0,
            28.0,
        ),
        register: R::new(right, r.y + 364.0, r.right() - 24.0 - right, 26.0),
        sync: R::new(right, r.y + 398.0, 140.0, 28.0),
        sync_lan: R::new(right + 148.0, r.y + 398.0, 64.0, 28.0),
        clock_out: R::new(
            right + 220.0,
            r.y + 398.0,
            r.right() - 24.0 - right - 220.0,
            28.0,
        ),
    }
}

/// The default register's three caps: register, ceiling, floor.
pub(crate) fn register_cap(l: &SetupLayout, k: usize) -> R {
    let w = (l.register.w - 8.0) / 3.0;
    R::new(
        l.register.x + k as f32 * (w + 4.0),
        l.register.y,
        w,
        l.register.h,
    )
}

/// Move the default register's cap `k` by `dir` steps: written to the
/// app's register.conf (the plugin reads the same file).
fn register_step(shared: &Shared, k: usize, dir: i32) {
    let mut d = crate::register::Defaults::from_scope(&shared.scope);
    match k {
        0 => d.amount += dir,
        1 => d.ceil = (d.ceil as i32 + dir).clamp(36, 108) as u8,
        _ => d.floor = (d.floor as i32 + dir).clamp(0, 60) as u8,
    }
    if !crate::register::save_defaults(shared, d) {
        shared.set_status("DEFAULT REGISTER NOT SAVED");
    }
}

/// Column `k` of the routing table (0..5 channels, 6 PULSE, 7 global,
/// 8 the device's on/off switch) in row `row`.
#[cfg(test)]
pub(crate) fn route_cell(l: &SetupLayout, row: usize, k: usize) -> R {
    table_cell(l.table, row, k)
}

/// The routing table's height (its header and `ROUTE_ROWS` rows).
pub(crate) const TABLE_H: f32 = HEAD_H + ROUTE_ROW_H * ROUTE_ROWS as f32;

/// Column `k` in row `row` of a routing table drawn in `table` (SETUP's,
/// and the app's MIDI page).
pub(crate) fn table_cell(table: R, row: usize, k: usize) -> R {
    let y = table.y + HEAD_H + row as f32 * ROUTE_ROW_H;
    let x0 = table.x + NAME_W;
    let (x, w) = match k {
        0..=5 => (x0 + k as f32 * CELL_W, CELL_W),
        6 => (x0 + 6.0 * CELL_W, PULSE_W),
        7 => (x0 + 6.0 * CELL_W + PULSE_W, GLOBAL_W),
        _ => (
            x0 + 6.0 * CELL_W + PULSE_W + GLOBAL_W,
            table.right() - (x0 + 6.0 * CELL_W + PULSE_W + GLOBAL_W),
        ),
    };
    R::new(x, y, w, ROUTE_ROW_H)
}

/// The first row shown of the output and input lists (they scroll when
/// there are more devices than rows).
static DEV_TOP: AtomicUsize = AtomicUsize::new(0);
static IN_TOP: AtomicUsize = AtomicUsize::new(0);

/// A list's first shown row, kept in range.
fn top_of(top: &AtomicUsize, len: usize, rows: usize) -> usize {
    top.load(Ordering::Relaxed).min(len.saturating_sub(rows))
}

fn list(c: &mut Canvas, r: R, rows: &[String], sel: usize, top: usize, pal: &Palette) {
    c.rrect(r, 4.0, SLOT, 1.0);
    let shown = (r.h / ROW) as usize;
    for (i, d) in rows.iter().enumerate().skip(top).take(shown) {
        let y = r.y + (i - top) as f32 * ROW;
        if i == sel {
            c.rect(
                R::new(r.x + 2.0, y + 2.0, r.w - 4.0, ROW - 4.0),
                pal.accent,
                0.25,
            );
        }
        txt(
            c,
            r.x + 10.0,
            y + 16.0,
            10.5,
            Align::Left,
            if i == sel { INK } else { INK_DIM },
            d,
        );
    }
    // More below or above: scroll.
    if rows.len() > shown {
        let more = rows.len() - shown;
        let hint = if top >= more {
            "SCROLL UP".to_string()
        } else {
            format!("SCROLL: {} MORE", rows.len() - top - shown)
        };
        mono(
            c,
            r.right() - 8.0,
            r.bottom() - 6.0,
            8.0,
            Align::Right,
            AMBER,
            &hint,
        );
    }
}

/// Shorten `s` to fit `w` pixels at `size`.
fn fit(c: &mut Canvas, s: &str, size: f32, w: f32) -> String {
    if c.text_width(Face::Sans, size, s, 0.0) <= w {
        return s.to_string();
    }
    let mut t: String = s.to_string();
    while !t.is_empty() && c.text_width(Face::Sans, size, &format!("{t}..."), 0.0) > w {
        t.pop();
    }
    format!("{}...", t.trim_end())
}

/// The routing table in `table`: its title above it, a row per MIDI
/// device with its activity light, a box per target and the on/off switch.
pub(crate) fn draw_route_table(c: &mut Canvas, table: R, st: &AppState, pal: &Palette) {
    txt(
        c,
        table.x,
        table.y - 12.0,
        12.0,
        Align::Left,
        INK,
        "MIDI DEVICES AND CHANNELS",
    );
    if st.midi_off {
        // Started with --midi none: no device is heard until one is
        // turned on here.
        mono(
            c,
            table.right(),
            table.y - 12.0,
            9.0,
            Align::Right,
            AMBER,
            "MIDI OFF: TURN A DEVICE ON",
        );
    }
    c.rrect(table, 4.0, SLOT, 1.0);
    let head_y = table.y + 16.0;
    txt(
        c,
        table.x + 28.0,
        head_y,
        9.5,
        Align::Left,
        INK_DIM,
        "DEVICE",
    );
    for k in 0..9 {
        let cell = table_cell(table, 0, k);
        let label = match k {
            0..=5 => format!("{}", k + 1),
            6 => "PULSE".into(),
            7 => "GLOBAL".into(),
            _ => "ON".into(),
        };
        txt(c, cell.cx(), head_y, 9.5, Align::Center, INK_DIM, &label);
    }
    {
        let mut g = MIDI_SEEN.lock().unwrap_or_else(|e| e.into_inner());
        g.resize(st.midi_routes.len(), (0, std::time::Instant::now()));
        for (i, row) in st.midi_routes.iter().enumerate().take(ROUTE_ROWS) {
            let y = table.y + HEAD_H + i as f32 * ROUTE_ROW_H;
            if i % 2 == 1 {
                c.rect(
                    R::new(table.x + 2.0, y, table.w - 4.0, ROUTE_ROW_H),
                    Rgb::WHITE,
                    0.03,
                );
            }
            let blink = g[i].0 != row.activity || g[i].1.elapsed().as_millis() < 150;
            if g[i].0 != row.activity {
                g[i] = (row.activity, std::time::Instant::now());
            }
            editor::lamp(
                c,
                table.x + 14.0,
                y + ROUTE_ROW_H * 0.5,
                4.0,
                pal,
                blink && row.connected,
            );
            let name = fit(c, &row.label, 10.0, NAME_W - 30.0);
            let col = if row.connected { INK } else { INK_DIM };
            txt(c, table.x + 26.0, y + 19.0, 10.0, Align::Left, col, &name);
            for k in 0..8 {
                let cell = table_cell(table, i, k);
                let on = row.mask & (1 << k) != 0;
                let b = R::new(cell.cx() - 9.0, cell.cy() - 9.0, 18.0, 18.0);
                c.rrect(b.grow(1.0), 3.0, Rgb::BLACK, 0.8);
                if on {
                    let lit = if k == 7 { AMBER } else { pal.accent };
                    c.gradient(
                        b,
                        3.0,
                        mix(lit, Rgb::WHITE, 0.15),
                        mix(lit, Rgb::BLACK, 0.25),
                    );
                } else {
                    c.gradient(b, 3.0, Rgb(52, 50, 48), Rgb(30, 29, 28));
                }
            }
            let sw = table_cell(table, i, 8).shrink(4.0);
            key_cap(
                c,
                sw,
                (row.mask != 0).then_some(pal.accent),
                if row.mask == 0 { "OFF" } else { "ON" },
                9.0,
            );
        }
    }
    if st.midi_routes.is_empty() {
        let msg = if st.midi_missing {
            "No MIDI: the ALSA sequencer is missing"
        } else {
            "No MIDI device yet: plug one in, it shows up here"
        };
        txt(
            c,
            table.x + 14.0,
            table.y + HEAD_H + 20.0,
            10.5,
            Align::Left,
            INK_DIM,
            msg,
        );
    }
}

pub(crate) fn draw(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let st = APP.get().map(|a| a.state()).unwrap_or_default();
    let l = setup_layout(r);
    // Audio output.
    txt(
        c,
        l.devices.x,
        l.devices.y - 12.0,
        12.0,
        Align::Left,
        INK,
        "AUDIO OUTPUT",
    );
    let dev_top = top_of(&DEV_TOP, st.devices.len(), OUT_ROWS);
    list(c, l.devices, &st.devices, st.device, dev_top, pal);
    let adv = if st.advanced || st.devices_hidden == 0 {
        "ADVANCED".to_string()
    } else {
        format!("ADVANCED +{}", st.devices_hidden)
    };
    key_cap(c, l.advanced, st.advanced.then_some(pal.accent), &adv, 9.0);
    txt(
        c,
        l.buffers.x,
        l.buffers.y - 10.0,
        12.0,
        Align::Left,
        INK,
        "BUFFER (FRAMES)",
    );
    let n = st.buffers.len().max(1);
    let bw = l.buffers.w / n as f32;
    for (i, b) in st.buffers.iter().enumerate() {
        let br = R::new(
            l.buffers.x + i as f32 * bw + 2.0,
            l.buffers.y,
            bw - 4.0,
            l.buffers.h,
        );
        key_cap(
            c,
            br,
            (i == st.buffer).then_some(pal.accent),
            &b.to_string(),
            11.0,
        );
    }
    mono(
        c,
        l.buffers.x,
        l.buffers.bottom() + 18.0,
        9.5,
        Align::Left,
        INK_DIM,
        &st.audio,
    );
    mono(
        c,
        l.buffers.x,
        l.buffers.bottom() + 32.0,
        9.5,
        Align::Left,
        if st.xruns > 0 { AMBER } else { INK_DIM },
        &format!("XRUNS: {}", st.xruns),
    );
    // Audio input.
    txt(
        c,
        l.inputs.x,
        l.inputs.y - 12.0,
        12.0,
        Align::Left,
        INK,
        "AUDIO INPUT",
    );
    c.rrect(l.meter, 2.0, SLOT, 1.0);
    let db = 20.0 * st.input_level.max(1e-6).log10();
    let f = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    if f > 0.0 {
        let col = if db > -3.0 {
            RED
        } else if db > -12.0 {
            AMBER
        } else {
            GREEN
        };
        c.rrect(
            R::new(l.meter.x, l.meter.y, l.meter.w * f, l.meter.h),
            2.0,
            col,
            0.9,
        );
    }
    let state = if st.input == 0 {
        "OFF".to_string()
    } else if st.input_alive {
        st.input_name.to_uppercase()
    } else {
        "WAITING FOR THE DEVICE".to_string()
    };
    // One line beside the label, under the meter.
    let state: String = if state.chars().count() > 48 {
        state.chars().take(47).chain(['.']).collect()
    } else {
        state
    };
    mono(
        c,
        l.meter.x,
        l.inputs.y - 12.0,
        9.0,
        Align::Left,
        if st.input == 0 || st.input_alive {
            INK_DIM
        } else {
            AMBER
        },
        &state,
    );
    let in_top = top_of(&IN_TOP, st.inputs.len(), IN_ROWS);
    list(c, l.inputs, &st.inputs, st.input, in_top, pal);
    let mw = l.modes.w / INPUT_MODES.len() as f32;
    for (i, m) in INPUT_MODES.iter().enumerate() {
        let br = R::new(
            l.modes.x + i as f32 * mw + 2.0,
            l.modes.y,
            mw - 4.0,
            l.modes.h,
        );
        key_cap(c, br, (i == st.input_mode).then_some(pal.accent), m, 10.5);
    }
    // MIDI routing.
    draw_route_table(c, l.table, &st, pal);
    key_cap(
        c,
        l.chan,
        None,
        &format!("MIDI CHANNEL: {}", st.midi_channel),
        10.0,
    );
    key_cap(
        c,
        l.clock,
        st.clock_in.then_some(pal.accent),
        "FOLLOW MIDI CLOCK",
        10.0,
    );
    key_cap(
        c,
        l.stems,
        st.stems.then_some(pal.accent),
        if st.stems {
            "RECORD STEMS: ON"
        } else {
            "RECORD STEMS: OFF"
        },
        10.0,
    );
    key_cap(
        c,
        l.stem_format,
        None,
        if st.stem_float {
            "STEMS: 32-BIT FLOAT"
        } else {
            "STEMS: 24-BIT"
        },
        10.0,
    );
    // NIRU SYNC (0.31).
    key_cap(
        c,
        l.sync,
        st.sync.then_some(pal.accent),
        if st.sync { "SYNC: AUTO" } else { "SYNC: OFF" },
        10.0,
    );
    key_cap(
        c,
        l.sync_lan,
        st.sync_lan.then_some(pal.accent),
        "LAN",
        10.0,
    );
    key_cap(
        c,
        l.clock_out,
        st.clock_sending.then_some(pal.accent),
        &format!("CLOCK OUT: {}", st.clock_out),
        10.0,
    );
    // The default register (0.23).
    let d = crate::register::Defaults::from_scope(&shared.scope);
    let names = &crate::names::NOTE_NAMES;
    for (k, label) in [
        format!(
            "REGISTER {}",
            crate::register::amount_text(d.amount, d.unit)
        ),
        format!("CEILING {}", names[d.ceil as usize]),
        format!("FLOOR {}", names[d.floor as usize]),
    ]
    .iter()
    .enumerate()
    {
        let cap = register_cap(&l, k);
        key_cap(c, cap, None, label, 10.0);
        mono(
            c,
            cap.x + 6.0,
            cap.bottom() - 7.0,
            9.0,
            Align::Left,
            INK_DIM,
            "-",
        );
        mono(
            c,
            cap.right() - 6.0,
            cap.bottom() - 7.0,
            9.0,
            Align::Right,
            INK_DIM,
            "+",
        );
    }
    mono(
        c,
        l.register.x,
        l.register.y - 6.0,
        9.0,
        Align::Left,
        INK_DIM,
        "DEFAULT REGISTER: EVERY PATCH WITHOUT ITS OWN",
    );
    if !st.status.is_empty() {
        mono(
            c,
            l.table.x,
            l.sync.bottom() + 14.0,
            9.5,
            Align::Left,
            AMBER,
            &st.status,
        );
    }
    mono(
        c,
        l.table.x,
        l.sync.bottom() + 28.0,
        9.0,
        Align::Left,
        INK_DIM,
        "Devices are remembered by name. GLOBAL: patches, scenes, panic, learn.",
    );
}

pub(crate) fn look(parts: &mut Vec<u64>, shared: &Shared) {
    let st = APP.get().map(|a| a.state()).unwrap_or_default();
    let d = crate::register::Defaults::from_scope(&shared.scope);
    parts.push(
        (d.amount + 100) as u64
            | (d.unit as u64) << 8
            | (d.ceil as u64) << 16
            | (d.floor as u64) << 24,
    );
    parts.extend([
        st.device as u64,
        st.buffer as u64,
        st.xruns,
        st.clock_in as u64,
        st.sync as u64,
        st.sync_lan as u64,
        st.clock_sending as u64,
        st.clock_out.len() as u64,
        st.stems as u64,
        st.stem_float as u64,
        st.devices.len() as u64,
        st.status.len() as u64,
        st.audio.len() as u64,
        st.midi_channel.len() as u64,
        st.inputs.len() as u64,
        st.input as u64,
        st.input_mode as u64,
        st.input_alive as u64,
        st.input_name.len() as u64,
        st.midi_missing as u64,
        st.midi_off as u64,
        st.advanced as u64,
        st.devices_hidden as u64,
        DEV_TOP.load(Ordering::Relaxed) as u64,
        IN_TOP.load(Ordering::Relaxed) as u64,
        (20.0 * st.input_level.max(1e-6).log10()).round().max(-61.0) as i64 as u64,
    ]);
    for row in st.midi_routes.iter() {
        parts.push(
            row.label.len() as u64
                ^ (row.activity as u64) << 8
                ^ (row.connected as u64) << 40
                ^ (row.mask as u64) << 48,
        );
    }
}

/// A click in a routing table: a device's box or switch.
pub(crate) fn route_table_click(table: R, st: &AppState, x: f32, y: f32) -> bool {
    if !table.contains(x, y) {
        return false;
    }
    for (i, _) in st.midi_routes.iter().enumerate().take(ROUTE_ROWS) {
        for k in 0..9 {
            if table_cell(table, i, k).contains(x, y) {
                app(AppAction::Route {
                    device: i,
                    bit: k as u8,
                });
                return true;
            }
        }
    }
    true
}

/// Hover help in a routing table.
pub(crate) fn route_table_help(table: R, x: f32) -> &'static str {
    if x >= table_cell(table, 0, 8).x {
        "Turn the device on or off"
    } else if x >= table_cell(table, 0, 7).x {
        "Global: patch, scene, keyswitch, panic, learn"
    } else if x >= table.x + NAME_W {
        "Click to let this device play this channel"
    } else {
        "MIDI devices; the light blinks with notes"
    }
}

/// The wheel scrolls the output and input lists.
pub(crate) fn wheel(dy: f32, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let st = APP.get().map(|a| a.state()).unwrap_or_default();
    let l = setup_layout(r);
    for k in 0..3 {
        if register_cap(&l, k).contains(x, y) {
            register_step(shared, k, if dy > 0.0 { 1 } else { -1 });
            return true;
        }
    }
    let (top, len, rows) = if l.devices.contains(x, y) {
        (&DEV_TOP, st.devices.len(), OUT_ROWS)
    } else if l.inputs.contains(x, y) {
        (&IN_TOP, st.inputs.len(), IN_ROWS)
    } else {
        return false;
    };
    let t = top_of(top, len, rows);
    let t = if dy > 0.0 {
        t.saturating_sub(1)
    } else {
        (t + 1).min(len.saturating_sub(rows))
    };
    top.store(t, Ordering::Relaxed);
    true
}

pub(crate) fn click(x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let st = APP.get().map(|a| a.state()).unwrap_or_default();
    let l = setup_layout(r);
    for k in 0..3 {
        let cap = register_cap(&l, k);
        if cap.contains(x, y) {
            // The left half lowers, the right half raises.
            register_step(shared, k, if x < cap.x + cap.w * 0.5 { -1 } else { 1 });
            return true;
        }
    }
    if l.devices.contains(x, y) {
        let i = top_of(&DEV_TOP, st.devices.len(), OUT_ROWS) + ((y - l.devices.y) / ROW) as usize;
        if i < st.devices.len() {
            app(AppAction::Device(i));
        }
        return true;
    }
    if l.buffers.contains(x, y) && !st.buffers.is_empty() {
        let i = ((x - l.buffers.x) / (l.buffers.w / st.buffers.len() as f32)) as usize;
        app(AppAction::Buffer(i.min(st.buffers.len() - 1)));
        return true;
    }
    if l.inputs.contains(x, y) {
        let i = top_of(&IN_TOP, st.inputs.len(), IN_ROWS) + ((y - l.inputs.y) / ROW) as usize;
        if i < st.inputs.len() {
            app(AppAction::Input(i));
        }
        return true;
    }
    if l.modes.contains(x, y) {
        let i = ((x - l.modes.x) / (l.modes.w / INPUT_MODES.len() as f32)) as usize;
        app(AppAction::InputMode(i.min(INPUT_MODES.len() - 1)));
        return true;
    }
    if l.advanced.contains(x, y) {
        app(AppAction::Advanced);
        return true;
    }
    if route_table_click(l.table, &st, x, y) {
        return true;
    }
    if l.chan.contains(x, y) {
        app(AppAction::MidiChannel);
        return true;
    }
    if l.clock.contains(x, y) {
        app(AppAction::ClockIn);
        return true;
    }
    if l.stems.contains(x, y) {
        app(AppAction::Stems);
        return true;
    }
    if l.stem_format.contains(x, y) {
        app(AppAction::StemFormat);
        return true;
    }
    for (rr, a) in [
        (l.sync, AppAction::Sync),
        (l.sync_lan, AppAction::SyncLan),
        (l.clock_out, AppAction::ClockOut),
    ] {
        if rr.contains(x, y) {
            app(a);
            return true;
        }
    }
    false
}

pub(crate) fn help(x: f32, y: f32, r: R) -> &'static str {
    let l = setup_layout(r);
    if l.devices.contains(x, y) {
        "Click the audio output to play through"
    } else if l.buffers.contains(x, y) {
        "Smaller plays sooner, larger is safer"
    } else if l.inputs.contains(x, y) || l.meter.grow(10.0).contains(x, y) {
        "The audio input for Input channels and Resample"
    } else if l.modes.contains(x, y) {
        "Stereo, both sides summed, or one side only"
    } else if l.advanced.contains(x, y) {
        "Also list raw hw: and HDMI outputs"
    } else if l.table.contains(x, y) {
        route_table_help(l.table, x)
    } else if l.chan.contains(x, y) {
        "The MIDI channel NIRUDAMB listens to"
    } else if l.clock.contains(x, y) {
        "Take the tempo from incoming MIDI clock"
    } else if l.stems.contains(x, y) {
        "RECORD also writes each channel, PULSE and the FX return"
    } else if l.stem_format.contains(x, y) {
        "The stems' sample format: 24-bit or 32-bit float"
    } else if l.sync.contains(x, y) {
        "NIRU SYNC: one tempo, beat and play with the other NIRUX audio apps"
    } else if l.sync_lan.contains(x, y) {
        "Also sync with the apps on other computers in the local network"
    } else if l.clock_out.contains(x, y) {
        "MIDI clock to hardware outputs: off, while this app leads, or always"
    } else if l.register.contains(x, y) {
        "Default register for patches without their own: left lower, right higher"
    } else {
        "Audio output, audio input and MIDI devices"
    }
}
