//! The Properties panel in egui: which layer it shows (the drawing layer or its animation layer),
//! the Effects card with the selected effect's settings (see `effects`), the Blending card (opacity, blend mode) and, for the animation
//! layer, the Playback card. Values are the core's.

use crate::ui::theme;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use tooncraft_core::chrome;
use tooncraft_core::chrome::cards as k;
use tooncraft_core::{RowAction, Session};

use crate::ui::{UiState, c, semibold};

/// A card: the panel's lighter fill, round corners, its title in its header (none for an untitled
/// card).
pub(crate) fn card(p: &egui::Painter, r: Rect, title: &str) {
    p.rect_filled(r, k::CARD_RADIUS, c(theme().card));
    if !title.is_empty() {
        p.text(
            pos2(r.left() + k::CARD_TITLE_X, r.top() + k::CARD_TITLE_MIDDLE),
            Align2::LEFT_CENTER,
            title,
            semibold(k::CARD_TITLE),
            c(theme().card_title),
        );
    }
}

/// A row's label on the left of row `r`, its middle `middle` down.
pub(crate) fn row_label(p: &egui::Painter, r: Rect, middle: f32, label: &str) {
    p.text(
        pos2(r.left() + k::ROW_PAD, r.top() + middle),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(k::ROW_LABEL),
        c(theme().card_title),
    );
}

/// The chevron after a list's value, on a card whose right edge is `right`, at `middle`.
pub(crate) fn chevron(p: &egui::Painter, right: f32, middle: f32) {
    let q = k::chevron_points(right, middle);
    let pts: Vec<egui::Pos2> = q.as_chunks::<2>().0.iter().map(|&[x, y]| pos2(x, y)).collect();
    let ink = c(theme().card_glyph);
    for w in pts.windows(2) {
        if let [a, b] = w {
            p.line_segment([*a, *b], Stroke::new(k::CHEVRON_LINE, ink));
        }
    }
    // round ends and tip
    for at in pts {
        p.circle_filled(at, k::CHEVRON_LINE / 2.0, ink);
    }
}

/// A slider held by a press (kept between frames): the core's grip, when the press went down and
/// where the pointer was last.
#[derive(Clone)]
struct Held {
    grip: tooncraft_core::chrome::slider::SliderGrip,
    since: f64,
    last: egui::Pos2,
}

/// A press in the Properties panel's cards, kept between frames (in egui's memory, so the sliders
/// drawn inside read it): where it went down and was last, the way it goes (the core's
/// `slider_drag`: up or down scrolls the cards while they don't all show, across is a slider's)
/// and whether a control took it at once (a slider's knob, an effect's row: never a scroll then).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PanelPress {
    start: egui::Pos2,
    last: egui::Pos2,
    way: k::SliderDrag,
    taken: bool,
}

fn panel_press_id() -> egui::Id {
    egui::Id::unique("properties panel press")
}

/// The press under way in the cards, if one began there.
fn panel_press(ui: &Ui) -> Option<PanelPress> {
    ui.ctx().data(|d| d.get_temp(panel_press_id()))
}

/// A control in the cards took the press under way at once: the cards don't scroll with it.
pub(crate) fn claim_panel_press(ui: &Ui) {
    ui.ctx().data_mut(|d| {
        if let Some(mut p) = d.get_temp::<PanelPress>(panel_press_id()) {
            p.taken = true;
            d.insert_temp(panel_press_id(), p);
        }
    });
}

/// Scrolls the cards (`scroll` of them, `content` tall in a `window` showing `visible` of it) by a
/// press that goes up or down past the core's distance from anywhere no control took at once;
/// `free`, nothing (a menu, a popover) lies over them. Returns the scroll.
fn drag_cards(ui: &Ui, window: Rect, scroll: f32, (content, visible): (f32, f32), free: bool) -> f32 {
    let (pressed, down, released, at) = ui.input(|i| {
        (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released(), i.pointer.interact_pos())
    });
    let mut press = panel_press(ui);
    if pressed {
        press = at.filter(|p| free && window.contains(*p) && ui.rect_contains_pointer(window)).map(|p| PanelPress {
            start: p,
            last: p,
            way: k::SliderDrag::Undecided,
            taken: false,
        });
    }
    let mut scroll = scroll;
    if let Some(p) = press.as_mut()
        && let Some(q) = at
        && !p.taken
    {
        if p.way == k::SliderDrag::Undecided {
            p.way = k::slider_drag(q.x - p.start.x, q.y - p.start.y, content > visible + 0.5);
        }
        if p.way == k::SliderDrag::Scroll {
            scroll = chrome::scroll_within(scroll - (q.y - p.last.y), content, visible);
        }
        p.last = q;
    }
    // kept through the frame it is let go in (a tap's slider reads it), then gone
    if !down && !released {
        press = None;
    }
    ui.ctx().data_mut(|d| match press {
        Some(p) => {
            d.insert_temp(panel_press_id(), p);
        }
        None => d.remove::<PanelPress>(panel_press_id()),
    });
    scroll
}

/// The way a press from `from`, now at `at`, goes: the panel's when it began in the cards, else
/// told the same way with nothing to scroll.
fn press_way(ui: &Ui, from: egui::Pos2, at: egui::Pos2) -> k::SliderDrag {
    match panel_press(ui) {
        Some(p) => p.way,
        None => k::slider_drag(at.x - from.x, at.y - from.y, false),
    }
}

/// A slider row: its label and value over the track and knob (filled from `from`, 0..1 of the
/// range, to the value `t`). Returns where a touch set it (0..1). A press on the knob holds it where
/// it was taken (the core's rule); one elsewhere goes the way it moves: across, the knob jumps to the
/// pointer and follows it; up or down, the cards scroll and the value stays (while they don't all
/// show); let go before either, it was a tap and the knob jumps there. Held, the knob grows, moves
/// finer the further the pointer goes up or down, and the value of the lift's last moment is
/// dropped (the core's).
pub(crate) fn slider_row(
    ui: &mut Ui,
    r: Rect,
    label: &str,
    written: Written,
    (t, from): (f32, f32),
    id: egui::Id,
) -> Option<f32> {
    use tooncraft_core::chrome::slider::{
        SLIDER_KNOB_SECONDS, slider_follow, slider_grip, slider_knob_size, slider_lift,
    };
    let p = ui.painter().clone();
    row_label(&p, r, k::SLIDER_LABEL_MIDDLE, label);
    let typed = value_field(ui, r, &written, id);
    let middle = r.top() + k::SLIDER_TRACK_MIDDLE;
    let half = k::SLIDER_TRACK / 2.0;
    let track =
        Rect::from_min_max(pos2(r.left() + k::ROW_PAD, middle - half), pos2(r.right() - k::ROW_PAD, middle + half));
    let response = ui.interact(track.expand2(vec2(6.0, 12.0)), id, Sense::click_and_drag());
    let now = ui.input(|i| i.time);
    let at = ui.input(|i| i.pointer.interact_pos()).or(response.interact_pointer_pos());
    let down = response.is_pointer_button_down_on();
    let held_key = id.with("held");
    let let_go_key = id.with("let go");
    let origin_key = id.with("pressed at");
    let mut held: Option<Held> = ui.ctx().memory_mut(|m| m.data.get_temp(held_key));
    let mut out = None;
    // where the press on it went down (kept through the frame it is let go in)
    let origin = match ui.input(|i| i.pointer.press_origin()).filter(|_| down) {
        Some(o) => {
            ui.ctx().memory_mut(|m| m.data.insert_temp(origin_key, o));
            Some(o)
        }
        None => ui.ctx().memory_mut(|m| m.data.remove_temp::<egui::Pos2>(origin_key)),
    };
    if down
        && held.is_none()
        && let Some(o) = origin.or(at)
    {
        // (a desktop's point, 96 to the inch or more at its scale, is larger than the measured
        // screen's: no touch target grows here)
        match k::slider_press(r.width(), t, o.x - r.left(), o.y - middle, 1.0) {
            // on the knob: taken at once, held where it was taken (or jumped to, close by)
            Some(taken) => {
                let start = k::slider_value_held(r.width(), o.x - r.left(), taken);
                held = Some(Held { grip: slider_grip(start, taken, now), since: now, last: o });
                out = Some(start);
                claim_panel_press(ui);
            }
            // away from it: once it goes across, the knob jumps to the pointer and follows it
            None => {
                if let Some(q) = at
                    && press_way(ui, o, q) == k::SliderDrag::Slider
                {
                    let start = k::slider_value_at(r.width(), q.x - r.left());
                    held = Some(Held { grip: slider_grip(start, 0.0, now), since: now, last: q });
                    out = Some(start);
                    claim_panel_press(ui);
                }
            }
        }
    }
    // let go away from the knob before its way was told: a tap, the knob jumps there
    if held.is_none()
        && !down
        && let (Some(o), Some(q)) = (origin, at)
        && press_way(ui, o, q) == k::SliderDrag::Undecided
    {
        out = Some(k::slider_value_at(r.width(), q.x - r.left()));
    }
    if let Some(h) = held.as_mut() {
        if down {
            if let Some(q) = at.filter(|q| *q != h.last) {
                h.grip = slider_follow(h.grip.clone(), r.width(), q.x - r.left(), q.y - middle, now);
                h.last = q;
                out = Some(h.grip.t);
            }
        } else {
            // let go: the value the lift's last moment set dropped (a mouse or a pen: a pen's
            // moment)
            let kept = slider_lift(h.grip.clone(), now, true);
            if kept != h.grip.t {
                out = Some(kept);
            }
        }
    }
    let out = out.or(typed);
    let shown_t = out.unwrap_or(t);
    let knob = match held.as_ref().filter(|_| down) {
        Some(h) => slider_knob_size(true, h.since, now),
        None => {
            let since = if held.is_some() {
                ui.ctx().memory_mut(|m| m.data.insert_temp(let_go_key, now));
                now
            } else {
                ui.ctx().memory_mut(|m| m.data.get_temp::<f64>(let_go_key)).unwrap_or(f64::NEG_INFINITY)
            };
            slider_knob_size(false, since, now)
        }
    };
    // frames while the knob grows or shrinks
    let growing = held.as_ref().is_some_and(|h| down && now - h.since < SLIDER_KNOB_SECONDS)
        || (!down && (knob - k::SLIDER_KNOB).abs() > 1e-3);
    if growing {
        ui.ctx().request_repaint();
    }
    ui.ctx().memory_mut(|m| match held.filter(|_| down) {
        Some(h) => {
            m.data.insert_temp(held_key, h);
        }
        None => m.data.remove::<Held>(held_key),
    });
    let x = r.left() + k::slider_knob_x(r.width(), shown_t);
    let from = if from <= 0.0 { track.left() } else { r.left() + k::slider_knob_x(r.width(), from) };
    p.rect_filled(track, half, c(theme().card_track));
    p.rect_filled(
        Rect::from_min_max(pos2(from.min(x), track.top()), pos2(from.max(x), track.bottom())),
        half,
        c(theme().slider_fill),
    );
    p.circle_filled(pos2(x, middle), knob / 2.0, c(theme().slider_fill));
    out
}

/// A slider row's value as written (`text`), and what a number typed into it counts in over the
/// slider's range (`min` … `max`).
pub(crate) struct Written<'a> {
    pub text: &'a str,
    pub unit: tooncraft_core::chrome::slider::ValueUnit,
    pub min: f32,
    pub max: f32,
}

/// The value field's width: it reaches this far in from the row's right padding.
const VALUE_FIELD_WIDTH: f32 = 132.0;

/// A slider row's value, written at its right over the track; a tap on it types into it in place,
/// opening with all of it chosen so what is typed replaces it (Enter or a press elsewhere keeps the
/// number, Escape leaves it). Returns where a kept number puts the slider (0..1; the core reads it
/// in the row's units).
fn value_field(ui: &mut Ui, r: Rect, written: &Written, id: egui::Id) -> Option<f32> {
    let middle = r.top() + k::SLIDER_VALUE_MIDDLE;
    let right = r.right() - k::ROW_PAD;
    let field = Rect::from_min_max(pos2(right - VALUE_FIELD_WIDTH, middle - 10.0), pos2(right, middle + 10.0));
    let key = id.with("typing");
    let edit_id = id.with("field");
    let choose_key = id.with("choose all");
    let Some(mut typing) = ui.ctx().memory_mut(|m| m.data.get_temp::<String>(key)) else {
        ui.painter().text(
            pos2(right, middle),
            Align2::RIGHT_CENTER,
            written.text,
            FontId::proportional(k::SLIDER_VALUE),
            c(theme().card_title),
        );
        // (a click only: a drag from it scrolls the cards)
        if ui.interact(field, id.with("value"), Sense::click()).clicked() {
            ui.ctx().memory_mut(|m| {
                m.data.insert_temp(key, written.text.to_owned());
                m.data.insert_temp(choose_key, true);
            });
        }
        return None;
    };
    let edit = ui.put(
        field,
        egui::TextEdit::singleline(&mut typing)
            .id(edit_id)
            .font(FontId::proportional(k::SLIDER_VALUE))
            .text_color(c(theme().card_title))
            .align(egui::Align2::RIGHT_CENTER)
            .frame(egui::Frame::NONE),
    );
    choose_all_once(ui, &edit, &typing, choose_key);
    match crate::ui::typing(ui, &edit) {
        crate::ui::Typed::Going => {
            ui.ctx().memory_mut(|m| m.data.insert_temp(key, typing));
            None
        }
        done => {
            ui.ctx().memory_mut(|m| {
                m.data.remove::<String>(key);
                m.data.remove::<bool>(choose_key);
            });
            let kept = done == crate::ui::Typed::Kept;
            kept.then(|| tooncraft_core::chrome::slider::slider_typed(written.unit, written.min, written.max, typing))
                .flatten()
        }
    }
}

/// A slider's value `text` written at the right of `field` with `p` (in its layer and clip), that a
/// tap types into in place, as [`value_field`]'s, opening with all of it chosen so what is typed
/// replaces it: Enter or a press elsewhere keeps what was typed (returned, for the core to read in
/// the units it shows), Escape leaves it. A press on the value is its own, never the slider's under
/// it.
pub(crate) fn typed_value(
    ui: &mut Ui,
    p: &egui::Painter,
    field: Rect,
    text: &str,
    (font, colour): (FontId, Color32),
    id: egui::Id,
) -> Option<String> {
    let key = id.with("typing");
    let edit_id = id.with("field");
    // all of it to be chosen once the field has the keyboard (a field without it keeps only its
    // caret)
    let choose_key = id.with("choose all");
    let builder = egui::UiBuilder::new().layer_id(p.layer_id()).max_rect(field);
    ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(p.clip_rect());
        let Some(mut typing) = ui.ctx().memory_mut(|m| m.data.get_temp::<String>(key)) else {
            p.text(field.right_center(), Align2::RIGHT_CENTER, text, font.clone(), colour);
            if ui.interact(field, id.with("value"), Sense::click_and_drag()).clicked() {
                ui.ctx().memory_mut(|m| {
                    m.data.insert_temp(key, text.to_owned());
                    m.data.insert_temp(choose_key, true);
                });
            }
            return None;
        };
        let edit = ui.put(
            field,
            egui::TextEdit::singleline(&mut typing)
                .id(edit_id)
                .font(font.clone())
                .text_color(colour)
                .align(Align2::RIGHT_CENTER)
                .frame(egui::Frame::NONE),
        );
        choose_all_once(ui, &edit, &typing, choose_key);
        match crate::ui::typing(ui, &edit) {
            crate::ui::Typed::Going => {
                ui.ctx().memory_mut(|m| m.data.insert_temp(key, typing));
                None
            }
            done => {
                ui.ctx().memory_mut(|m| {
                    m.data.remove::<String>(key);
                    m.data.remove::<bool>(choose_key);
                });
                (done == crate::ui::Typed::Kept).then_some(typing)
            }
        }
    })
    .inner
}

/// All of `text` chosen in the field `edit` the first frame it has the keyboard after a tap opened
/// it (`choose_key` set then): a field without the keyboard keeps only its caret, so choosing it as
/// it opens comes to nothing.
fn choose_all_once(ui: &Ui, edit: &egui::Response, text: &str, choose_key: egui::Id) {
    if edit.has_focus() && ui.ctx().memory_mut(|m| m.data.remove_temp::<bool>(choose_key)).is_some() {
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), edit.id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text_selection::CCursorRange::select_all_str(text)));
        state.store(ui.ctx(), edit.id);
        ui.ctx().request_repaint();
    }
}

/// The opacity row: its label and percentage, and a slider under them. Returns a new value.
fn opacity_row(ui: &mut Ui, r: Rect, value: f32, id: &str) -> Option<f32> {
    let text = format!("{}%", (value * 100.0).round());
    let written = Written { text: &text, unit: tooncraft_core::chrome::slider::ValueUnit::Percent, min: 0.0, max: 1.0 };
    slider_row(ui, r, "Opacity", written, (value.clamp(0.0, 1.0), 0.0), ui.scope_id().with(id))
}

/// A row with a label and a value with a chevron (a list it would open).
pub(crate) fn choice_row(p: &egui::Painter, r: Rect, label: &str, value: &str) {
    row_label(p, r, k::ROW_MIDDLE, label);
    p.text(
        pos2(r.right() - k::CHOICE_VALUE_RIGHT, r.top() + k::ROW_MIDDLE),
        Align2::RIGHT_CENTER,
        value,
        FontId::proportional(k::CHOICE_VALUE),
        c(theme().foreground),
    );
    chevron(p, r.right(), r.top() + k::ROW_MIDDLE);
}

/// A row that opens a page: its label and the list's chevron, its ground lit while pressed.
/// Returns whether it was tapped.
pub(crate) fn picker_row(ui: &mut Ui, r: Rect, label: &str, id: &str) -> bool {
    let p = ui.painter().clone();
    let response = ui.interact(r, ui.scope_id().with(id), Sense::click());
    if response.is_pointer_button_down_on() {
        p.rect_filled(r, 0, c(theme().foreground).gamma_multiply(k::PICKER_PRESSED_ALPHA));
    }
    row_label(&p, r, k::PICKER_ROW_MIDDLE, label);
    chevron(&p, r.right(), r.top() + k::PICKER_ROW_MIDDLE);
    response.clicked()
}

/// The app's switch: 51 by 31, off grey, on the accent, a white knob. Returns whether it was
/// tapped.
pub(crate) fn toggle(ui: &mut Ui, r: Rect, on: bool, id: impl std::hash::Hash + std::fmt::Debug) -> bool {
    let p = ui.painter().clone();
    let round = r.height() / 2.0;
    p.rect_filled(r, round, c(if on { theme().accent1 } else { theme().toggle_off }));
    let x = if on { r.right() - round } else { r.left() + round };
    p.circle_filled(pos2(x, r.center().y), round - 2.0, Color32::WHITE);
    ui.interact(r, ui.scope_id().with(id), Sense::click()).clicked()
}

/// The switch's place in row `r`: its right edge at the row's padding, its middle the row's.
pub(crate) fn switch_rect(r: Rect) -> Rect {
    Rect::from_min_size(
        pos2(r.right() - k::ROW_PAD - k::SWITCH_WIDTH, r.top() + k::ROW_MIDDLE - k::SWITCH_HEIGHT / 2.0),
        vec2(k::SWITCH_WIDTH, k::SWITCH_HEIGHT),
    )
}

/// A row with its label on the left and the app's switch on the right. Returns whether the switch
/// was tapped.
fn toggle_row(ui: &mut Ui, r: Rect, label: &str, on: bool, id: &str) -> bool {
    row_label(ui.painter(), r, k::ROW_MIDDLE, label);
    toggle(ui, switch_rect(r), on, id)
}

/// A slider of whole numbers from `min` to `max` with its label and value above it, as the
/// opacity row. Returns a new value.
fn number_row(ui: &mut Ui, r: Rect, label: &str, (value, min, max): (u32, u32, u32), id: &str) -> Option<u32> {
    let span = max.saturating_sub(min).max(1) as f32;
    let t = (value.max(min).min(max.max(min)) - min) as f32 / span;
    let text = value.to_string();
    let unit = tooncraft_core::chrome::slider::ValueUnit::Plain;
    let written = Written { text: &text, unit, min: min as f32, max: max.max(min) as f32 };
    let out = slider_row(ui, r, label, written, (t, 0.0), ui.scope_id().with(id))?;
    Some(min + (out * span).round() as u32).filter(|n| *n != value)
}

/// The Symbol card's Loop Mode list pushed over the panel (see `picker_page`).
fn symbol_loop_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    let Some(picker) = session.symbol_loop_picker() else {
        state.symbol_loop_page = false;
        return;
    };
    if let Some(index) = picker_page(ui, state, panel, &picker, ("symbol loop", false)) {
        session.choose_symbol_loop(index);
    }
}

/// The Symbol card's Clip list pushed over the panel: the clips the symbol can show.
fn clip_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    let Some(picker) = session.symbol_clip_picker() else {
        state.clip_page = false;
        return;
    };
    if let Some(index) = picker_page(ui, state, panel, &picker, ("symbol clip", false)) {
        session.choose_symbol_clip(index);
    }
}

/// The Blend Mode picker pushed over the panel (see `picker_page`).
fn blend_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect, row: bool) {
    let Some(picker) = session.blend_picker(row) else {
        state.blend_page = false;
        return;
    };
    if let Some(index) = picker_page(ui, state, panel, &picker, ("blend", row)) {
        session.choose_blend(row, index);
    }
}

/// The page a settings card's list row pushed over the panel (see `picker_page`): the core's
/// list for that row, a pick taken at once. It goes back when the row no longer shows.
fn choice_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    let Some((row, id, control)) = state.choice_page else { return };
    let Some(picker) = session.choice_picker(row, id, control) else {
        state.choice_page = None;
        return;
    };
    if let Some(index) = picker_page(ui, state, panel, &picker, ("choice", row)) {
        session.choose_effect_option(row, id, control, index);
    }
}

/// The Group card's Loop Mode list pushed over the panel (see `picker_page`).
fn loop_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    let Some(picker) = session.loop_picker() else {
        state.loop_page = false;
        return;
    };
    if let Some(index) = picker_page(ui, state, panel, &picker, ("loop", true)) {
        session.choose_loop(index);
    }
}

/// A page pushed over the panel: its ground, and the header back to Properties (which closes every
/// pushed page). The header's rectangle; none once it was tapped.
fn page_head(ui: &mut Ui, state: &mut UiState, panel: Rect) -> Option<Rect> {
    let s = tooncraft_core::brush_sizes();
    let p = ui.painter().clone();
    p.rect_filled(panel, 0, c(theme().background2));
    ui.interact(panel, ui.scope_id().with("blend page"), Sense::click());
    let head = Rect::from_min_size(panel.min, vec2(panel.width(), s.editor_header));
    p.rect_filled(head, 0, c(theme().background3));
    crate::icons::draw_on(
        &p,
        Rect::from_center_size(pos2(panel.left() + 21.0, head.center().y), vec2(40.0, 40.0)),
        crate::icons::Icon::Back,
        c(theme().secondary_label),
        c(theme().background3),
    );
    p.text(
        pos2(panel.left() + 36.0, head.center().y),
        Align2::LEFT_CENTER,
        "Properties",
        FontId::proportional(s.picker_back_size),
        c(theme().secondary_label),
    );
    let back = Rect::from_min_size(head.min, vec2(150.0, head.height()));
    if ui.interact(back, ui.scope_id().with("blend back"), Sense::click()).clicked() {
        state.blend_page = false;
        state.loop_page = false;
        state.symbol_loop_page = false;
        state.clip_page = false;
        state.markers.picker_page = false;
        state.typeface_page = false;
        state.bone_hierarchy_page = false;
        state.bone_bindings_page = false;
        state.choice_page = None;
        state.blend_scroll = None;
        return None;
    }
    Some(head)
}

/// The rig's Bone Hierarchy page pushed over the panel by its Edit Bone Hierarchy row: back to
/// Properties, then the bones as they nest (each moved right for the bones it sits under, a hook
/// arrow and its name, the selected one lit). A tap selects a bone; one held and dragged goes under
/// another bone or beside one, with the bones under it (where is the core's).
fn bone_hierarchy_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    // the rig let go: the page goes with it
    if session.bone_bar().is_none() {
        state.bone_hierarchy_page = false;
        return;
    }
    let Some(head) = page_head(ui, state, panel) else { return };
    let rows = session.bone_hierarchy();
    let deepest = rows.iter().map(|r| r.depth).max().unwrap_or(0);
    let indent =
        |r: &tooncraft_core::editor::bone_cards::BoneHierarchyRow| chrome::list_indent(r.depth, deepest, panel.width());
    // the bones scroll up and down once they don't all fit: under the wheel, or a finger's press
    // moved up or down before the hold lifts its row
    let list = Rect::from_min_max(pos2(panel.left(), head.bottom()), panel.max);
    let content = rows.len() as f32 * chrome::PANEL_ROW;
    let bones = tooncraft_core::LayerList::Bones;
    let mut scroll = state.bone_hierarchy_scroll - crate::reorder::scrolled_by(ui, session, state, bones);
    if ui.rect_contains_pointer(list) && !crate::menu_guard::over_card(ui) {
        scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    let scroll = chrome::scroll_within(scroll, content, list.height().max(0.0));
    state.bone_hierarchy_scroll = scroll;
    let area = crate::reorder::ListArea {
        list: bones,
        origin: pos2(panel.left(), list.top() - scroll),
        width: panel.width(),
        visible: list.height().max(0.0),
        scrolled: scroll,
    };
    let view = area.view(ui, session);
    let row_at = |i: usize| {
        let top = area.top(view.as_ref(), i, i as f32 * chrome::PANEL_ROW);
        Rect::from_min_size(pos2(panel.left(), top), vec2(panel.width(), chrome::PANEL_ROW))
    };
    // (only what shows of a row takes a press)
    let rects: Vec<Option<Rect>> =
        (0..rows.len()).map(|i| Some(row_at(i).intersect(list)).filter(|r| r.height() > 0.0)).collect();
    if let Some(i) = area.input(ui, session, state, &rects, &[])
        && let Some(r) = rows.get(i)
    {
        session.select_hierarchy_bone(r.bone);
    }
    let p = ui.painter().with_clip_rect(list);
    for (i, r) in rows.iter().enumerate() {
        let Some(rect) = rects.get(i).copied().flatten().map(|_| row_at(i)) else { continue };
        if view.as_ref().is_some_and(|v| v.riding.contains(&(i as u32))) {
            continue;
        }
        match view.as_ref().filter(|v| v.index as usize == i) {
            Some(v) if !v.in_place => {}
            Some(v) if v.scale != 1.0 => bone_row(&area.lifted(ui, rect, v.scale), r, rect, indent(r)),
            _ => bone_row(&p, r, rect, indent(r)),
        }
    }
    if let Some(v) = &view
        && let Some((rect, painter)) = area.preview(ui, v)
        && let Some(r) = rows.get(v.index as usize)
    {
        bone_row(&painter, r, rect, indent(r));
    }
}

/// The rig's Bone Bindings page pushed over the panel by its Edit Bone Bindings row: back to
/// Properties, the title and Reset on one line, the selected bone's name (or the words asking for
/// one), then the rig's layer and what it holds, each lit by how the bone stands with it (bound: the
/// selected colour; bent through a layer round it: the colour of rows selected beside); a tap binds
/// or lets go, a triangle folds on the page alone. While it is open the canvas outlines the bone's
/// bound layers (the core's).
fn bone_bindings_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    // the rig let go (or the tool put down): the page goes with it
    let Some(page) = session.bone_bindings_page() else {
        state.bone_bindings_page = false;
        session.close_bone_bindings();
        return;
    };
    let Some(head) = page_head(ui, state, panel) else {
        session.close_bone_bindings();
        return;
    };
    let p = ui.painter().with_clip_rect(Rect::from_min_max(pos2(panel.left(), head.bottom()), panel.max));
    let fg = c(theme().foreground);
    let top = head.bottom();
    p.text(pos2(panel.left() + 16.0, top + 16.0 + 10.0), Align2::LEFT_CENTER, "Bone Bindings", semibold(20.0), fg);
    // Reset: 120 × 50, its label at its right, centred on the title's line
    let reset = Rect::from_center_size(pos2(panel.right() - 16.0 - 60.0, top + 26.0), vec2(120.0, 50.0));
    let ink = if page.reset { fg } else { fg.gamma_multiply(0.35) };
    p.text(pos2(reset.right(), reset.center().y), Align2::RIGHT_CENTER, "Reset", FontId::proportional(17.0), ink);
    if page.reset && ui.interact(reset, ui.scope_id().with("bindings reset"), Sense::click()).clicked() {
        session.reset_bone_bindings();
    }
    let title_bottom = top + 16.0 + 20.0;
    let Some(bone) = page.bone else {
        // no bone: the words asking for one, wrapped across the page
        let galley = ui.painter().layout(page.prompt.clone(), FontId::proportional(16.0), fg, panel.width() - 32.0);
        p.galley(pos2(panel.left() + 16.0, title_bottom + 14.0), galley, fg);
        return;
    };
    p.text(pos2(panel.left() + 16.0, title_bottom + 12.0 + 12.0), Align2::LEFT_CENTER, &bone, semibold(20.0), fg);
    // the layers scroll up and down once they don't all fit: under the wheel, or a drag
    let list = Rect::from_min_max(pos2(panel.left(), title_bottom + 12.0 + 24.0 + 16.0), panel.max);
    let dragged = ui.interact(list, ui.scope_id().with("bindings list"), Sense::drag());
    let mut scroll = state.bone_bindings_scroll - dragged.drag_delta().y;
    if ui.rect_contains_pointer(list) && !crate::menu_guard::over_card(ui) {
        scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    let content = page.rows.len() as f32 * chrome::PANEL_ROW;
    state.bone_bindings_scroll = chrome::scroll_within(scroll, content, list.height().max(0.0));
    let p = p.with_clip_rect(list.intersect(p.clip_rect()));
    let mut y = list.top() - state.bone_bindings_scroll;
    let deepest = page.rows.iter().map(|r| r.depth).max().unwrap_or(0);
    for r in &page.rows {
        let row = Rect::from_min_size(pos2(panel.left(), y), vec2(panel.width(), chrome::PANEL_ROW));
        y += chrome::PANEL_ROW;
        if row.bottom() <= list.top() {
            continue;
        }
        if row.top() >= list.bottom() {
            break;
        }
        let indent = chrome::list_indent(r.depth, deepest, panel.width());
        let under = match r.state {
            tooncraft_core::editor::BindingState::Bound => theme().row_selected,
            tooncraft_core::editor::BindingState::Pulled => theme().row_secondary,
            tooncraft_core::editor::BindingState::Free => theme().row,
        };
        p.rect_filled(row.with_min_x(row.left() + indent), 2, c(under));
        let inner = row.translate(vec2(indent, 0.0));
        let triangle = r.holds.then(|| crate::layers::disclosure_rect(inner, 0.0));
        if let Some(rect) = triangle {
            crate::layers::disclosure(&p, rect, r.folded, under);
        }
        let shift = if r.holds { chrome::GROUP_SHIFT } else { 0.0 };
        // a drawing's layer as the Layers panel shows it: its thumbnail over the checker, then its
        // name; a row only its name
        let name_x = match r.thumbnail {
            Some(version) => {
                let thumb = Rect::from_min_size(
                    pos2(inner.left() + chrome::LAYER_THUMB_X + shift, row.top() + chrome::LAYER_THUMB_Y),
                    vec2(chrome::LAYER_THUMB, chrome::LAYER_THUMB),
                );
                crate::timeline::checker(ui, state, &p, thumb, chrome::THUMB_RADIUS);
                if let Some(t) = binding_thumbnail(ui, session, state, r.id, version) {
                    crate::timeline::rounded_picture(&p, thumb, &t, chrome::THUMB_RADIUS);
                }
                inner.left() + chrome::LAYER_NAME_X + shift
            }
            None => inner.left() + chrome::DISCLOSURE_X + shift + 8.0,
        };
        p.text(
            pos2(name_x, row.center().y),
            Align2::LEFT_CENTER,
            &r.name,
            FontId::proportional(15.0),
            c(crate::ui::ink_on(under)),
        );
        // a tap on the triangle folds, anywhere else on the row binds or lets go
        let response = ui.interact(row.intersect(list), ui.scope_id().with(("binding row", r.id)), Sense::click());
        if response.clicked() {
            let at = response.interact_pointer_pos();
            match triangle {
                Some(t) if at.is_some_and(|q| t.contains(q)) => session.fold_bone_binding_row(r.id, !r.folded),
                _ => {
                    session.toggle_bone_binding(r.id);
                }
            }
        }
    }
}

/// A Bone Bindings page layer's thumbnail as a texture, made again only when the layer changed.
fn binding_thumbnail(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    id: u64,
    version: u64,
) -> Option<egui::TextureHandle> {
    if let Some((v, texture)) = state.layer_thumbs.get(&id)
        && *v == version
    {
        return Some(texture.clone());
    }
    let side = (chrome::LAYER_THUMB * ui.ctx().pixels_per_point()).round() as u32;
    let t = session.bone_binding_thumbnail(id, side, side)?;
    let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
    let texture = ui.ctx().load_texture(format!("layer {id}"), image, egui::TextureOptions::LINEAR);
    state.layer_thumbs.insert(id, (version, texture.clone()));
    Some(texture)
}

/// A row of the Bone Hierarchy page in `row`, its ground starting `indent` in.
fn bone_row(p: &egui::Painter, r: &tooncraft_core::editor::bone_cards::BoneHierarchyRow, row: Rect, indent: f32) {
    let under = if r.selected { theme().row_selected } else { theme().row };
    p.rect_filled(row.with_min_x(row.left() + indent), 2, c(under));
    let ink = crate::ui::ink_on(under);
    let arrow = Rect::from_center_size(pos2(row.left() + indent + 31.5, row.center().y - 3.5), vec2(38.0, 38.0));
    crate::icons::draw_on(p, arrow, crate::icons::Icon::HierarchyArrow, c(ink), c(under));
    p.text(
        pos2(row.left() + indent + 68.5, row.center().y),
        Align2::LEFT_CENTER,
        &r.name,
        FontId::proportional(15.0),
        c(ink),
    );
}

/// The Typeface list pushed over the panel by the Font card's Typeface row: back to Properties,
/// the Import Font button, then every typeface, each name drawn in its own font, the selected
/// text's lit and scrolled to; a pick takes at once and the page stays.
fn typeface_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    let Some(page) = session.typeface_page() else {
        state.typeface_page = false;
        return;
    };
    let k = tooncraft_core::typeface_looks();
    let p = ui.painter().clone();
    if page_head(ui, state, panel).is_none() {
        return;
    }
    // Import Font: the system's file dialog, the files copied into the Fonts folder
    let button = Rect::from_min_size(
        pos2(panel.left() + k.button_inset, panel.top() + k.button_top),
        vec2(panel.width() - 2.0 * k.button_inset, k.button_height),
    );
    let fg = theme().foreground;
    p.rect_filled(button, k.button_radius, c(fg).gamma_multiply(k.button_fill_alpha));
    p.text(
        button.center(),
        Align2::CENTER_CENTER,
        "Import Font",
        FontId::proportional(k.button_label_size),
        c(fg).gamma_multiply(k.button_label_alpha),
    );
    if ui.interact(button, ui.scope_id().with("import font"), Sense::click()).clicked() {
        import_fonts(session, state);
    }
    if let Some(message) = state.font_message.clone() {
        let screen = ui.ctx().content_rect();
        if crate::projects::top_alert(ui, screen, "Not Everything Was Imported", &message, &[("OK", false)]).is_some() {
            state.font_message = None;
        }
    }
    // the list, scrolled to the chosen row as it opens
    let step = k.row + 1.0;
    let top = panel.top() + k.list_top;
    let room = (panel.bottom() - top).max(0.0);
    let length = step * page.names.len() as f32;
    let most = (length - room).max(0.0);
    let chosen_end = page.chosen.map_or(0.0, |i| step * (i as f32 + 1.0));
    let scroll = state.blend_scroll.unwrap_or((chosen_end - room).clamp(0.0, most));
    let wheel = if ui.rect_contains_pointer(panel) && !crate::menu_guard::over_card(ui) {
        ui.input(|i| i.smooth_scroll_delta.y)
    } else {
        0.0
    };
    let scroll = (scroll - wheel).clamp(0.0, most);
    state.blend_scroll = Some(scroll);
    let list = Rect::from_min_max(pos2(panel.left(), top), panel.max);
    let p = p.with_clip_rect(list);
    let sep = c(theme().background4);
    let (x0, x1) = (panel.left(), panel.right());
    let scale = ui.ctx().pixels_per_point();
    let first = (scroll / step).floor().max(0.0) as usize;
    let shown = (room / step).ceil() as usize + 1;
    for (index, name) in page.names.iter().enumerate().skip(first).take(shown) {
        let y = top - scroll + step * index as f32;
        let line = Rect::from_min_max(pos2(x0, y), pos2(x1, y + k.row));
        let on = page.chosen == Some(index as u32);
        p.rect_filled(line, 0, c(if on { theme().accent3 } else { theme().background3 }));
        if let Some(texture) = typeface_label(ui.ctx(), state, name, scale) {
            let size = texture.size_vec2() / scale;
            let at = Rect::from_min_size(pos2(x0 + 16.0, line.center().y - size.y / 2.0), size);
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(texture.id(), at, uv, c(theme().text));
        }
        p.line_segment([pos2(x0, line.bottom() + 0.5), pos2(x1, line.bottom() + 0.5)], Stroke::new(1.0, sep));
        if ui.interact(line, ui.scope_id().with(("typeface", index)), Sense::click()).clicked() {
            session.choose_typeface(index as u32);
        }
    }
}

/// Typeface `name`'s row label: its name drawn in its own font by the core, made a texture once
/// for the screen's scale.
fn typeface_label(ctx: &egui::Context, state: &mut UiState, name: &str, scale: f32) -> Option<egui::TextureHandle> {
    if let Some((at, texture)) = state.typeface_labels.get(name)
        && *at == scale
    {
        return texture.clone();
    }
    let texture = tooncraft_core::typeface_label(name.to_owned(), scale).map(|t| {
        let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
        ctx.load_texture(format!("typeface {name}"), image, egui::TextureOptions::LINEAR)
    });
    state.typeface_labels.insert(name.to_owned(), (scale, texture.clone()));
    texture
}

/// Import Font: font files from the system's file dialog, copied into the Fonts folder; the
/// labels drawn again (a family may now draw in its own font); what wasn't taken told.
fn import_fonts(session: &Session, state: &mut UiState) {
    let endings = tooncraft_core::font_import_endings();
    let Some(paths) = rfd::FileDialog::new().set_title("Import Font").add_filter("Fonts", &endings).pick_files() else {
        return;
    };
    let mut failed = Vec::new();
    let mut files = Vec::new();
    for path in paths {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match std::fs::read(&path) {
            Ok(bytes) => files.push(tooncraft_core::ImportFile { name, bytes }),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    let report = session.import_fonts(files);
    failed.extend(report.failed);
    state.typeface_labels.clear();
    if !failed.is_empty() {
        state.font_message = Some(failed.join("\n"));
    }
}

/// A list pushed over the panel: back to Properties, then the list (see `picker_list`). Back
/// closes every pushed page.
fn picker_page(
    ui: &mut Ui,
    state: &mut UiState,
    panel: Rect,
    picker: &tooncraft_core::BlendPicker,
    key: (&str, bool),
) -> Option<u32> {
    let head = page_head(ui, state, panel)?;
    picker_list(ui, state, Rect::from_min_max(pos2(panel.left(), head.bottom()), panel.max), picker, key)
}

/// A pushed page's list in `list`: the items in their groups (headings in capitals), each with its
/// picture first when the group has them, the current one lit and scrolled to as it opens; a pick
/// (its place, counted through the groups) takes at once and the page stays.
pub(crate) fn picker_list(
    ui: &mut Ui,
    state: &mut UiState,
    list: Rect,
    picker: &tooncraft_core::BlendPicker,
    key: (&str, bool),
) -> Option<u32> {
    let s = tooncraft_core::brush_sizes();
    let p = ui.painter().clone();
    // the list's height, and where the current mode's row ends in it
    let heading = 40.5;
    let step = s.picker_row + 1.0;
    let (mut length, mut chosen_end) = (0.0f32, 0.0f32);
    let mut n = 0u32;
    for group in &picker.groups {
        length += if group.title.is_some() { heading } else { 0.0 };
        for _ in &group.items {
            length += step;
            if picker.chosen == Some(n) {
                chosen_end = length;
            }
            n += 1;
        }
    }
    let room = list.height().max(0.0);
    let most = (length - room).max(0.0);
    let scroll = state.blend_scroll.unwrap_or((chosen_end - room).clamp(0.0, most));
    let wheel = if ui.rect_contains_pointer(list) && !crate::menu_guard::over_card(ui) {
        ui.input(|i| i.smooth_scroll_delta.y)
    } else {
        0.0
    };
    let scroll = (scroll - wheel).clamp(0.0, most);
    state.blend_scroll = Some(scroll);
    let p = p.with_clip_rect(list);
    let sep = c(theme().background4);
    let (x0, x1) = (list.left(), list.right());
    let mut y = list.top() - scroll;
    let mut index = 0u32;
    let mut picked = None;
    for group in &picker.groups {
        if let Some(title) = &group.title {
            p.text(
                pos2(x0 + 17.0, y + 23.0),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(13.5),
                c(theme().sheet_label),
            );
            y += 39.5;
            p.line_segment([pos2(x0, y + 0.5), pos2(x1, y + 0.5)], Stroke::new(1.0, sep));
            y += 1.0;
        }
        for (k, item) in group.items.iter().enumerate() {
            let line = Rect::from_min_max(pos2(x0, y), pos2(x1, y + s.picker_row));
            if line.top() < list.bottom() && line.bottom() > list.top() {
                let on = picker.chosen == Some(index);
                let under = if on { theme().accent3 } else { theme().background3 };
                p.rect_filled(line, 0, c(under));
                // a picture first, in a square as tall as the row, then the name after it
                let mut name_x = x0 + s.picker_inset;
                if let Some(icon) = group.icons.get(k).copied() {
                    let middle = pos2(name_x + s.picker_icon_box / 2.0, line.center().y);
                    let square = Rect::from_center_size(middle, vec2(s.picker_icon, s.picker_icon));
                    crate::icons::draw_on(&p, square, icon, c(theme().text), c(under));
                    name_x += s.picker_icon_box + s.picker_icon_gap;
                }
                p.text(
                    pos2(name_x, line.center().y),
                    Align2::LEFT_CENTER,
                    item,
                    FontId::proportional(s.picker_label_size),
                    c(theme().text),
                );
                p.line_segment([pos2(x0, line.bottom() + 0.5), pos2(x1, line.bottom() + 0.5)], Stroke::new(1.0, sep));
                if ui.interact(line, ui.scope_id().with(("pick", key, index)), Sense::click()).clicked() {
                    picked = Some(index);
                }
            }
            y += s.picker_row + 1.0;
            index += 1;
        }
    }
    picked
}

pub fn show(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    let p = ui.painter().clone();
    p.rect_filled(panel, 0, c(theme().background1));
    ui.interact(panel, ui.scope_id().with("properties panel"), Sense::click());
    p.text(
        pos2(panel.left() + 15.5, panel.top() + 25.0),
        Align2::LEFT_CENTER,
        "Properties",
        semibold(20.6),
        c(theme().panel_title),
    );
    // a settings card's list row's page (the Liquify popover's goes in the popover)
    if state.choice_page.is_some_and(|(_, _, control)| control != tooncraft_core::editor::EffectControl::LiquifyFilter)
    {
        choice_page(ui, session, state, panel);
        return;
    }
    // the Edit Guides page takes the column while it is open
    if crate::guides::page(ui, session, state, panel) {
        return;
    }
    // so does the crop tool's while it is in hand
    if crate::crop::page(ui, session, state, panel) {
        return;
    }
    // a row with no drawing on the frame: the header alone
    if session.properties_blank() {
        return;
    }
    let tabs =
        Rect::from_min_size(pos2(panel.left() + 7.0, panel.top() + 50.0), vec2(chrome::PANEL_WIDTH - 14.0, 32.0));
    // the drawing layer's tab is named by its kind; a group of rows shows alone, with no tabs
    let labels = session.property_tabs();
    let alone = labels.is_empty();
    if !alone {
        let names: Vec<&str> = labels.iter().map(String::as_str).collect();
        if let Some(i) = crate::popovers::segmented(ui, tabs, &names, state.properties_tab, "properties tab") {
            state.properties_tab = i;
        }
    }
    let w = chrome::PANEL_WIDTH - 14.0;
    let animation = alone || state.properties_tab == 1;
    if state.effects_page {
        crate::effects::add_page(ui, session, state, panel, animation);
        return;
    }
    if state.blend_page {
        blend_page(ui, session, state, panel, animation);
        return;
    }
    if state.loop_page {
        loop_page(ui, session, state, panel);
        return;
    }
    if state.symbol_loop_page {
        symbol_loop_page(ui, session, state, panel);
        return;
    }
    if state.clip_page {
        clip_page(ui, session, state, panel);
        return;
    }
    if state.markers.picker_page {
        // the symbol let go: the page goes with it
        if !session.symbol_card().is_some_and(|s| s.markers) {
            state.markers.picker_page = false;
        } else {
            crate::markers::picker_page(ui, session, state, panel);
            return;
        }
    }
    if state.typeface_page {
        typeface_page(ui, session, state, panel);
        return;
    }
    if state.bone_hierarchy_page {
        bone_hierarchy_page(ui, session, state, panel);
        return;
    }
    if state.bone_bindings_page {
        bone_bindings_page(ui, session, state, panel);
        return;
    }
    // a layer of no kind yet: its tab shows no cards
    if !animation && session.properties_untyped() {
        return;
    }
    let top = if alone { k::first_card_top_untabbed(tabs.top()) } else { k::first_card_top(tabs.bottom()) };
    // the cards below the tabs scroll up and down in the column (the wheel or a trackpad over it),
    // every card laid out and the column showing its part
    let window = Rect::from_min_max(pos2(panel.left(), top), panel.max);
    let visible = window.height().max(0.0);
    let mut scroll = chrome::scroll_within(state.properties_scroll, state.properties_content, visible);
    if state.popover.is_none() && ui.rect_contains_pointer(window) && !crate::menu_guard::over_card(ui) {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        scroll = chrome::scroll_within(scroll - wheel, state.properties_content, visible);
    }
    // or dragged up or down (a finger's way on a touch screen)
    let free = state.popover.is_none()
        && state.effect_menu.is_none()
        && state.layer_menu.is_none()
        && state.add_menu.is_none()
        && state.paste_menu.is_none();
    scroll = drag_cards(ui, window, scroll, (state.properties_content, visible), free);
    state.properties_scroll = scroll;
    let mut column = ui.new_child(egui::UiBuilder::new().id_salt("properties cards").max_rect(window));
    column.set_clip_rect(window.intersect(ui.clip_rect()));
    let first = top - scroll;
    let bottom = cards_column(&mut column, session, state, (panel.left() + 7.0, first, w), (alone, animation));
    // how far the cards reach, a card's gap below the last
    state.properties_content = bottom - first + k::CARD_INSET;
}

/// The Properties panel's cards from `top` down (from `left`, `w` wide), for the animation layer's
/// tab (`animation`) or the drawing layer's, a group of rows shown `alone`; the last one's bottom.
fn cards_column(
    ui: &mut Ui,
    session: &Session,
    state: &mut UiState,
    (left, top, w): (f32, f32, f32),
    (alone, animation): (bool, bool),
) -> f32 {
    let p = ui.painter().clone();
    // the paper: its Effects card, then its two untitled cards (Color; Infinite Background and
    // Include in Symbols)
    if session.paper_selected() {
        let mut y = crate::effects::cards(ui, session, state, left, top, w, true);
        // a picked effect: its own cards close the panel
        if session.effect_picked(true) {
            return y;
        }
        for settings in session.paper_cards() {
            y = crate::effects::settings_card(ui, session, state, (left, k::next_card_top(y), w), true, &settings);
        }
        return y;
    }
    // the camera: its Effects card, its Transform card, then Resolution, Outside Darkening and
    // (with a parallax in the scene) Parallax
    if session.camera_selected() {
        let effects = crate::effects::cards(ui, session, state, left, top, w, true);
        // a picked effect: its own cards close the panel
        if session.effect_picked(true) {
            return effects;
        }
        let mut y = crate::transform::card(ui, session, state, left, k::next_card_top(effects), w);
        for settings in session.camera_cards() {
            y = crate::effects::settings_card(ui, session, state, (left, k::next_card_top(y), w), true, &settings);
        }
        return y;
    }
    // a sound row's piece: its Audio card alone
    if let Some(bottom) = crate::audio_ui::card(ui, session, left, top, w) {
        return bottom;
    }
    let effects = crate::effects::cards(ui, session, state, left, top, w, animation);
    // a picked effect: its own cards close the panel (Blending and Transform come back without)
    if session.effect_picked(animation) {
        return effects;
    }
    let blending = Rect::from_min_size(
        pos2(left, k::next_card_top(effects)),
        vec2(w, k::card_height(k::SLIDER_ROW + k::CARD_ROW)),
    );
    card(&p, blending, "Blending");
    let slider = Rect::from_min_size(pos2(blending.left(), blending.top() + k::CARD_HEADER), vec2(w, k::SLIDER_ROW));
    if animation {
        if let Some(v) = opacity_row(ui, slider, session.layer_opacity(), "row opacity") {
            session.set_layer_opacity(v);
        }
    } else if let Some(o) = session.drawing_layer_opacity()
        && let Some(v) = opacity_row(ui, slider, o, "layer opacity")
    {
        session.set_drawing_layer_opacity(v);
    }
    let mode = Rect::from_min_size(pos2(blending.left(), slider.bottom()), vec2(w, k::CARD_ROW));
    if let Some(picker) = session.blend_picker(animation) {
        choice_row(&p, mode, "Blend Mode", &picker.label);
        if ui.interact(mode, ui.scope_id().with(("blend mode", animation)), Sense::click()).clicked() {
            state.blend_page = true;
            state.blend_scroll = None;
        }
    }
    let mut far = blending.bottom();
    if !animation || alone {
        let bottom = crate::transform::card(ui, session, state, left, k::next_card_top(blending.bottom()), w);
        far = bottom;
        // a group of rows: the Group card, its Loop Mode
        if let Some(picker) = session.loop_picker().filter(|_| alone) {
            let group = Rect::from_min_size(pos2(left, k::next_card_top(bottom)), vec2(w, k::card_height(k::CARD_ROW)));
            card(&p, group, "Group");
            let mode = Rect::from_min_size(pos2(group.left(), group.top() + k::CARD_HEADER), vec2(w, k::CARD_ROW));
            choice_row(&p, mode, "Loop Mode", &picker.label);
            if ui.interact(mode, ui.scope_id().with("loop mode"), Sense::click()).clicked() {
                state.loop_page = true;
                state.blend_scroll = None;
            }
            far = group.bottom();
        }
        // a path layer: its Corner Radius, Path Style and Trim cards; a text layer: its Font,
        // Style, Layout and Trim cards
        if !alone {
            let mut y = bottom;
            for settings in session.path_cards().into_iter().chain(session.text_cards()) {
                y = crate::effects::settings_card(ui, session, state, (left, k::next_card_top(y), w), false, &settings);
                far = far.max(y);
            }
        }
        // a symbol layer: the Symbol card (its clip, loop and rate) and the Time card
        if let Some(symbol) = session.symbol_card().filter(|_| !alone) {
            let card_rect =
                Rect::from_min_size(pos2(left, k::next_card_top(bottom)), vec2(w, k::card_height(k::CARD_ROW * 4.0)));
            card(&p, card_rect, "Symbol");
            let row = |n: usize| {
                let y = card_rect.top() + k::CARD_HEADER + n as f32 * k::CARD_ROW;
                Rect::from_min_size(pos2(card_rect.left(), y), vec2(w, k::CARD_ROW))
            };
            choice_row(&p, row(0), "Clip", &symbol.clip_name);
            if ui.interact(row(0), ui.scope_id().with("symbol clip"), Sense::click()).clicked() {
                state.clip_page = true;
                state.blend_scroll = None;
            }
            choice_row(&p, row(1), "Loop Mode", &symbol.loop_label);
            if ui.interact(row(1), ui.scope_id().with("symbol loop"), Sense::click()).clicked() {
                state.symbol_loop_page = true;
                state.blend_scroll = None;
            }
            if toggle_row(ui, row(2), "Use own Frame Rate", symbol.own_rate, "symbol own rate") {
                session.set_symbol_own_rate(!symbol.own_rate);
            }
            if toggle_row(ui, row(3), "Muted", symbol.muted, "symbol muted") {
                session.set_symbol_muted(!symbol.muted);
            }
            let time = Rect::from_min_size(
                pos2(left, k::next_card_top(card_rect.bottom())),
                vec2(w, k::time_card_height(symbol.markers)),
            );
            card(&p, time, "Time");
            // while the clip has frame markers: Select From Markers first, opening its picker
            let mut y = time.top() + k::CARD_HEADER;
            if symbol.markers {
                let row = Rect::from_min_size(pos2(time.left(), y), vec2(w, k::PICKER_ROW));
                if picker_row(ui, row, "Select From Markers", "select from markers") {
                    state.markers.picker_page = true;
                    state.markers.picker_scroll = 0.0;
                }
                y += k::PICKER_ROW;
            }
            let slider = Rect::from_min_size(pos2(time.left(), y), vec2(w, k::SLIDER_ROW));
            let range = (symbol.time, symbol.time_min, symbol.time_max);
            if let Some(v) = number_row(ui, slider, "Time", range, "symbol time") {
                session.set_symbol_time(v);
            }
            far = far.max(time.bottom());
        }
    }
    if animation && !alone {
        let playback = Rect::from_min_size(
            pos2(left, k::next_card_top(blending.bottom())),
            vec2(w, k::card_height(k::CARD_ROW * 2.0)),
        );
        card(&p, playback, "Playback");
        let tl = session.timeline();
        let sel = tl.rows.iter().find(|r| r.selected).map_or(0, |r| r.index);
        let onion = tl.rows.iter().any(|r| r.selected && r.onion_skin);
        for (n, (label, on)) in [("Onion Skin Enabled", onion), ("Muted", false)].into_iter().enumerate() {
            let y = playback.top() + k::CARD_HEADER + n as f32 * k::CARD_ROW;
            let row = Rect::from_min_size(pos2(playback.left(), y), vec2(w, k::CARD_ROW));
            if toggle_row(ui, row, label, on, label) && n == 0 {
                let action = if onion { RowAction::DisableOnionSkin } else { RowAction::EnableOnionSkin };
                session.row_action(sel, action);
            }
        }
        far = playback.bottom();
    }
    far
}
