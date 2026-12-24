//! Rows' names and segments' labels drawn whole where their room is short: by the first of the
//! core's ways ([`LabelFit`]) that holds them.

use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Align2, Color32, FontId, Painter, Pos2, Rect, TextFormat, pos2};
use tooncraft_core::label_fit::{LabelFit, RowRoom, row_label_fits, row_room, segment_label_fits, unbroken_parts};

/// How wide `text` is on one line.
pub fn width(p: &Painter, text: &str, font: &FontId) -> f32 {
    #[cfg(test)]
    let text = &*drawn::said(text);
    measured(p, text, font)
}

fn measured(p: &Painter, text: &str, font: &FontId) -> f32 {
    p.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x
}

/// Draws `text` at `at` as [`Painter::text`] does, in at most `room`, by the first of `ways` that
/// holds it (the last, ended with an ellipsis, when none does). The first way is one line at the
/// font's own size: what fits is drawn as ever.
#[allow(clippy::too_many_arguments)]
pub fn text(
    p: &Painter,
    at: Pos2,
    align: Align2,
    text: &str,
    font: &FontId,
    colour: Color32,
    room: f32,
    ways: &[LabelFit],
) {
    #[cfg(test)]
    let text = &*drawn::said(text);
    let wide = measured(p, text, font);
    if wide <= room || ways.len() < 2 {
        let _drawn = p.text(at, align, text, font.clone(), colour);
        #[cfg(test)]
        drawn::note(text, _drawn, room, wide <= room);
        return;
    }
    let mut laid = None;
    for way in ways.iter().skip(1) {
        let room = (room - way.gap).max(1.0);
        let font = FontId::new(way.size, font.family.clone());
        // no word is broken in two
        let words = unbroken_parts(text).iter().all(|w| measured(p, w, &font) <= room);
        let mut format = TextFormat::simple(font, colour);
        if way.lines > 1 {
            format.line_height = Some(way.line_height);
        }
        let mut job = LayoutJob::single_section(text.to_owned(), format);
        job.wrap = TextWrapping { max_width: room, max_rows: way.lines as usize, ..TextWrapping::default() };
        job.halign = align.x();
        let galley = p.layout_job(job);
        let whole = words && !galley.elided;
        laid = Some((galley, whole));
        if whole {
            break;
        }
    }
    let Some((galley, _whole)) = laid else { return };
    let y = match align.y() {
        Align::Min => at.y,
        Align::Center => at.y - galley.size().y / 2.0,
        Align::Max => at.y - galley.size().y,
    };
    let pos = pos2(at.x, y);
    #[cfg(test)]
    drawn::note(text, galley.rect.translate(pos.to_vec2()), room, _whole);
    p.galley(pos, galley, colour);
}

/// A row's name in `font` from `at` (its left, its middle), whole in the `room` it has in a row
/// that gives it `height`.
pub fn name(p: &Painter, at: Pos2, label: &str, font: &FontId, colour: Color32, room: f32, height: f32) {
    text(p, at, Align2::LEFT_CENTER, label, font, colour, room, &row_label_fits(font.size, height));
}

/// A row's value in `font` ending at `at` (its right, its middle), whole in the `room` it has.
pub fn value(p: &Painter, at: Pos2, value: &str, font: &FontId, colour: Color32, room: f32, height: f32) {
    text(p, at, Align2::RIGHT_CENTER, value, font, colour, room, &row_label_fits(font.size, height));
}

/// A segment's label in the middle of `at`, a segment `at.width()` wide of a control `at.height()` tall.
pub fn segment(p: &Painter, at: Rect, label: &str, font: &FontId, colour: Color32) {
    let ways = segment_label_fits(font.size, at.height() - 4.0);
    text(p, at.center(), Align2::CENTER_CENTER, label, font, colour, at.width(), &ways);
}

/// A button's words round `at`, whole in the `room` they have.
pub fn centred(p: &Painter, at: Pos2, label: &str, font: &FontId, colour: Color32, room: f32, height: f32) {
    text(p, at, Align2::CENTER_CENTER, label, font, colour, room, &row_label_fits(font.size, height));
}

/// The room a row `inner` wide gives a name and a value, each in its font.
pub fn share(p: &Painter, inner: f32, (label, font): (&str, &FontId), (value, value_font): (&str, &FontId)) -> RowRoom {
    row_room(inner, width(p, label, font), width(p, value, value_font))
}

/// What was drawn, for the tests: each text, where, the room it had and whether it is whole.
#[cfg(test)]
pub mod drawn {
    use std::borrow::Cow;
    use std::cell::{Cell, RefCell};

    #[derive(Clone, Debug)]
    pub struct Drawn {
        pub text: String,
        pub rect: egui::Rect,
        pub room: f32,
        pub whole: bool,
    }

    thread_local! {
        static DRAWN: RefCell<Vec<Drawn>> = const { RefCell::new(Vec::new()) };
        static LONGER: Cell<bool> = const { Cell::new(false) };
    }

    /// Draws texts as a language with longer words would have them (the app has English alone), each
    /// word two fifths longer.
    pub fn longer(on: bool) {
        LONGER.with(|l| l.set(on));
    }

    pub fn said(text: &str) -> Cow<'_, str> {
        if !LONGER.with(Cell::get) {
            return Cow::Borrowed(text);
        }
        let more = |w: &str| {
            let n = w.chars().count();
            w.chars().chain(w.chars().filter(|c| c.is_lowercase()).take(n * 2 / 5)).collect::<String>()
        };
        Cow::Owned(text.split(' ').map(more).collect::<Vec<_>>().join(" "))
    }

    pub fn note(text: &str, rect: egui::Rect, room: f32, whole: bool) {
        DRAWN.with(|d| d.borrow_mut().push(Drawn { text: text.to_owned(), rect, room, whole }));
    }

    /// What was drawn since the last call.
    pub fn take() -> Vec<Drawn> {
        DRAWN.with(|d| std::mem::take(&mut *d.borrow_mut()))
    }
}
