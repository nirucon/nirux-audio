//! The rows above Record's tracks (the ruler stack): the song overview,
//! the ruler, tempo and meter, the songs, the parts, lyrics and chords. Each row is one [`TopRow`] with
//! its height; [`Stack::new`] lays them out top to bottom over the
//! timeline's width, and the tool column at the left shows each row's
//! label. A new row is a variant here, its height in [`TopRow::height`],
//! its place in [`ORDER`], then its draw and hit arms in record.rs
//! (`draw_stack`, `stack_down`).
use niruaudio::gui::canvas::R;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopRow {
    /// The whole song in one thin strip: the parts, the window shown.
    Mini,
    /// The song's form: its parts in order as tiles to drag (songform.rs;
    /// shown when the song has parts and the row is not hidden).
    Form,
    /// Bars (or time), loop and punch, markers.
    Ruler,
    /// 1.5.1 clock: minutes and seconds under the bars (ui/clock.rs),
    /// following the tempo map; hidden in free time (the ruler is in
    /// time there) and when switched off.
    Time,
    /// Tempo points (and ramps) and meter changes.
    Tempo,
    /// The songs of a set (songs_lane.rs).
    Songs,
    /// The song's parts (INTRO, VERSE, CHORUS ...).
    Parts,
    /// Lyrics and chords (lyrics_lane.rs; its height varies).
    Lyrics,
}

/// Top to bottom.
pub const ORDER: [TopRow; 8] = [
    TopRow::Mini,
    TopRow::Form,
    TopRow::Ruler,
    TopRow::Time,
    TopRow::Tempo,
    TopRow::Songs,
    TopRow::Parts,
    TopRow::Lyrics,
];

impl TopRow {
    /// The row's height (0: not shown). In free time there is no tempo;
    /// the lyrics lane is as high as `lyrics` (lyrics_lane::height).
    pub fn height(self, free: bool, lyrics: f32) -> f32 {
        match self {
            TopRow::Mini => 14.0,
            TopRow::Form => 24.0,
            TopRow::Ruler => 26.0,
            TopRow::Time if free => 0.0,
            TopRow::Time => 14.0,
            TopRow::Tempo if free => 0.0,
            TopRow::Tempo => 22.0,
            TopRow::Songs => super::songs_lane::H,
            TopRow::Parts => 24.0,
            TopRow::Lyrics => lyrics,
        }
    }

    /// The label in the tool column ("" for none: the row draws its own).
    pub fn label(self) -> &'static str {
        match self {
            TopRow::Mini => "SONG",
            TopRow::Form => "FORM",
            TopRow::Ruler => "",
            TopRow::Time => "TIME",
            TopRow::Tempo => "TEMPO",
            TopRow::Parts => "PARTS",
            TopRow::Songs | TopRow::Lyrics => "",
        }
    }
}

/// 1.6.5 tracks: the height of an empty SONGS, PARTS or LYRICS row (it
/// grows once it holds something; its hint is the row's tooltip).
pub const THIN: f32 = 9.0;

/// The rows as laid out: each row's rectangle over the timeline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stack {
    pub rows: Vec<(TopRow, R)>,
    /// Their height together.
    pub h: f32,
}

impl Stack {
    /// The rows from `y` down, `x..x + w` wide (the timeline's columns).
    /// (Without the FORM row.)
    pub fn new(x: f32, y: f32, w: f32, free: bool, lyrics: f32) -> Stack {
        Stack::with_form(x, y, w, free, lyrics, false)
    }

    /// The rows, the FORM row among them when `form`.
    pub fn with_form(x: f32, y: f32, w: f32, free: bool, lyrics: f32, form: bool) -> Stack {
        Stack::with_rows(x, y, w, free, lyrics, form, false)
    }

    /// The rows, the FORM row among them when `form` and the TIME row
    /// when `time` (1.5.1 clock).
    pub fn with_rows(
        x: f32,
        y: f32,
        w: f32,
        free: bool,
        lyrics: f32,
        form: bool,
        time: bool,
    ) -> Stack {
        Stack::with_thin(x, y, w, free, lyrics, form, time, false, false)
    }

    /// The rows, with SONGS (`thin_songs`) and PARTS (`thin_parts`) thin
    /// while empty (1.6.5 tracks; LYRICS is as high as `lyrics`).
    #[allow(clippy::too_many_arguments)]
    pub fn with_thin(
        x: f32,
        y: f32,
        w: f32,
        free: bool,
        lyrics: f32,
        form: bool,
        time: bool,
        thin_songs: bool,
        thin_parts: bool,
    ) -> Stack {
        let mut rows = Vec::with_capacity(ORDER.len());
        let mut h = 0.0;
        for row in ORDER {
            if (row == TopRow::Form && !form) || (row == TopRow::Time && !time) {
                continue;
            }
            let rh = match row {
                TopRow::Songs if thin_songs => THIN,
                TopRow::Parts if thin_parts => THIN,
                _ => row.height(free, lyrics),
            };
            if rh <= 0.0 {
                continue;
            }
            rows.push((row, R::new(x, y + h, w, rh)));
            h += rh;
        }
        Stack { rows, h }
    }

    /// A row's rectangle (empty when it is not shown).
    pub fn get(&self, row: TopRow) -> R {
        self.rows
            .iter()
            .find(|(r, _)| *r == row)
            .map(|(_, r)| *r)
            .unwrap_or_default()
    }

    /// The row at `y` (any x).
    pub fn row_at_y(&self, y: f32) -> Option<TopRow> {
        self.rows
            .iter()
            .find(|(_, r)| y >= r.y && y < r.bottom())
            .map(|(row, _)| *row)
    }
}

/// Beats to x and back for the timeline columns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tl {
    /// The x of `scroll`.
    pub x0: f32,
    /// The beat at the left edge.
    pub scroll: f64,
    /// Pixels per beat.
    pub ppb: f32,
}

impl Tl {
    pub fn x(&self, beat: f64) -> f32 {
        self.x0 + ((beat - self.scroll) * self.ppb as f64) as f32
    }

    pub fn beat(&self, x: f32) -> f64 {
        self.scroll + ((x - self.x0) / self.ppb) as f64
    }
}

/// What a menu row of the stack does (record.rs runs it with
/// `stack_act`).
#[derive(Clone, Debug, PartialEq)]
pub enum StackAct {
    /// Name the part (a quick name).
    PartName(u32, &'static str),
    /// The quick names as a menu.
    PartNames(u32),
    /// The morph-in lengths as a menu.
    PartMorphs(u32),
    PartRename(u32),
    PartColor(u32),
    /// Loop exactly this part (again: the loop off).
    PartLoop(u32),
    PartHold(u32),
    /// A new part of four bars at this beat with this name.
    NewPart(f64, &'static str),
    /// A tempo point at this beat (the tempo there).
    TempoAdd(f64),
    TempoDelete(usize),
    /// The ramp to the next point on or off.
    TempoRamp(usize),
    /// Type the tempo of this point.
    TempoType(usize),
    /// A meter from the bar line at this beat.
    MeterSet(f64, u32, u32),
    MeterDelete(usize),
    /// Copy a part (Ctrl+C on it): its music goes in again with Ctrl+V.
    PartCopy(u32),
    /// The FORM row shown or hidden.
    FormRow,
    // 1.5.0 tempo
    /// A new tempo change at this bar: the field to type it opens (true:
    /// the tempo before it ramps there).
    TempoNew(f64, bool),
    /// A new meter (signature) change at this bar: the field opens.
    MeterNew(f64),
    // 1.5.0 parts
    /// The parts this part can be linked with, as a menu.
    PartLinks(u32),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stack_lays_rows_out_in_order_and_drops_tempo_in_free_time() {
        let s = Stack::new(100.0, 10.0, 500.0, false, 18.0);
        let order: Vec<TopRow> = s.rows.iter().map(|r| r.0).collect();
        let no_form: Vec<TopRow> = ORDER
            .into_iter()
            .filter(|r| *r != TopRow::Form && *r != TopRow::Time)
            .collect();
        assert_eq!(order, no_form);
        let sf = Stack::with_form(100.0, 10.0, 500.0, false, 18.0, true);
        assert_eq!(
            sf.rows.iter().map(|r| r.0).collect::<Vec<_>>(),
            ORDER
                .into_iter()
                .filter(|r| *r != TopRow::Time)
                .collect::<Vec<_>>()
        );
        // 1.5.1 clock: the TIME row sits right under the ruler, and not
        // in free time.
        let st = Stack::with_rows(100.0, 10.0, 500.0, false, 18.0, false, true);
        assert_eq!(st.get(TopRow::Time).y, s.get(TopRow::Ruler).bottom());
        assert_eq!(st.get(TopRow::Time).h, 14.0);
        assert_eq!(st.h, s.h + 14.0);
        assert_eq!(st.get(TopRow::Tempo).y, s.get(TopRow::Tempo).y + 14.0);
        let ft = Stack::with_rows(100.0, 10.0, 500.0, true, 18.0, false, true);
        assert_eq!(ft.get(TopRow::Time).h, 0.0);
        assert_eq!(st.row_at_y(st.get(TopRow::Time).cy()), Some(TopRow::Time));
        assert_eq!(sf.get(TopRow::Form).y, 24.0);
        assert_eq!(sf.get(TopRow::Ruler).y, 48.0);
        assert_eq!(sf.h, s.h + 24.0);
        assert_eq!(s.get(TopRow::Mini).y, 10.0);
        assert_eq!(s.get(TopRow::Ruler).y, 24.0);
        assert_eq!(s.get(TopRow::Lyrics).bottom(), 10.0 + s.h);
        assert_eq!(s.get(TopRow::Songs).bottom(), s.get(TopRow::Parts).y);
        assert_eq!(s.get(TopRow::Lyrics).h, 18.0);
        assert_eq!(s.row_at_y(40.0), Some(TopRow::Ruler));
        let f = Stack::new(100.0, 10.0, 500.0, true, 18.0);
        // 1.6.5 tracks: empty SONGS and PARTS rows are thin.
        let thin = Stack::with_thin(100.0, 10.0, 500.0, false, THIN, false, true, true, true);
        let full = Stack::with_rows(100.0, 10.0, 500.0, false, 18.0, false, true);
        assert_eq!(thin.get(TopRow::Songs).h, THIN);
        assert_eq!(thin.get(TopRow::Parts).h, THIN);
        assert_eq!(thin.get(TopRow::Lyrics).h, THIN);
        assert_eq!(
            full.h - thin.h,
            (16.0 - THIN) + (24.0 - THIN) + (18.0 - THIN)
        );
        assert_eq!(f.get(TopRow::Tempo).h, 0.0);
        assert_eq!(f.h, s.h - TopRow::Tempo.height(false, 18.0));
        let tl = Tl {
            x0: 100.0,
            scroll: 4.0,
            ppb: 10.0,
        };
        assert_eq!(tl.x(6.0), 120.0);
        assert_eq!(tl.beat(120.0), 6.0);
    }
}
