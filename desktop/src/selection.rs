//! The selection tool in egui: its top bar options (Add, Subtract, the mode, Deselect, More), the
//! mode list, the More menu, the Soft Edge popover, and the outline of the area being drawn with
//! the handle closing a lasso. Everything it shows and does is the core's.

use crate::ui::theme;
use egui::{Align2, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use tooncraft_core::chrome;
use tooncraft_core::icons::Icon;
use tooncraft_core::{SelectionAction, Session, transform_looks};

use crate::icons;
use crate::ui::{Popover, UiState, c, popover_card, semibold};

/// The options in the top bar: Add and Subtract (the one in use lit), the mode (its list opens
/// under it), Deselect and More (its menu opens under it).
pub fn options(ui: &mut Ui, session: &Session, state: &mut UiState, bar: Rect) {
    let o = session.selection_options();
    let l = transform_looks();
    // narrow or wide (each option's own width)
    let places = chrome::selection_option_places(bar.right());
    let rect = |i: usize| {
        let (x, w) = places.get(i).map_or((bar.left(), l.option_width), |p| (p.left, p.width));
        Rect::from_min_size(pos2(x, bar.center().y - l.option_height / 2.0), vec2(w, l.option_height))
    };
    let icon = |ui: &mut Ui, r: Rect, which: Icon, on: bool, id: &str| {
        let response = ui.interact(r, ui.scope_id().with(id), Sense::click());
        if on {
            ui.painter().rect_filled(r, l.option_radius, c(theme().accent2));
        }
        icons::draw(ui.painter(), Rect::from_center_size(r.center(), vec2(50.0, 50.0)), which, c(theme().foreground));
        response.clicked()
    };
    if icon(ui, rect(0), Icon::Add, !o.subtract, "select add") {
        session.set_selection_subtract(false);
    }
    if icon(ui, rect(1), Icon::Subtract, o.subtract, "select subtract") {
        session.set_selection_subtract(true);
    }
    let mode = rect(2);
    let open = state.popover == Some(Popover::SelectionMode);
    if icon(ui, mode, tooncraft_core::selection_mode_icon(o.mode), open, "select mode") {
        state.popover = if open { None } else { Some(Popover::SelectionMode) };
        state.popover_anchor = pos2(mode.center().x, mode.bottom());
    }
    if icon(ui, rect(3), Icon::ClearSelection, false, "deselect") {
        session.deselect();
    }
    let more = rect(4);
    let open = state.popover == Some(Popover::SelectionMore);
    if icon(ui, more, Icon::More, open, "select more") {
        state.popover = if open { None } else { Some(Popover::SelectionMore) };
        state.popover_anchor = pos2(more.center().x, more.bottom());
    }
}

/// The modes under their button, the current one ticked. Returns its card and whether one was
/// picked.
pub fn mode_list(ui: &mut Ui, session: &Session, anchor: Pos2) -> (Rect, bool) {
    let modes = tooncraft_core::selection_modes();
    let current = session.selection_options().mode;
    let items: Vec<_> = modes
        .iter()
        .map(|m| {
            (tooncraft_core::selection_mode_icon(*m), tooncraft_core::selection_mode_label(*m), true, *m == current)
        })
        .collect();
    let (r, picked) = crate::transform::option_list(ui, &tooncraft_core::selection_mode_title(), &items, anchor);
    if let Some(m) = picked.and_then(|i| modes.get(i)) {
        session.set_selection_mode(*m);
    }
    (r, picked.is_some())
}

/// What the More menu did.
pub enum MoreOutcome {
    Open(Rect),
    Done,
    SoftEdge,
}

/// The More menu under its button: a row per item (its icon and label). Picking one does it, or
/// for Soft Edge asks for its popover.
pub fn more_menu(ui: &mut Ui, session: &Session, anchor: Pos2) -> MoreOutcome {
    let actions = session.selection_actions();
    let step = chrome::SELECTION_MENU_ROW;
    let size = vec2(chrome::SELECTION_MENU_WIDTH, 16.0 + step * actions.len() as f32);
    let screen = ui.ctx().content_rect();
    let left = crate::ui::within(anchor.x - size.x / 2.0, screen.left() + 10.0, screen.right() - size.x - 10.0);
    let r = Rect::from_min_size(pos2(left, anchor.y + 8.0), size);
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("selection more"));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, r);
    let mut picked = None;
    for (i, a) in actions.iter().enumerate() {
        let row = Rect::from_min_size(pos2(r.left(), r.top() + 8.0 + step * i as f32), vec2(r.width(), step));
        icons::draw(
            &p,
            Rect::from_center_size(pos2(row.left() + 29.0, row.center().y), vec2(38.0, 38.0)),
            tooncraft_core::selection_action_icon(*a),
            c(theme().foreground),
        );
        p.text(
            pos2(row.left() + 53.0, row.center().y),
            Align2::LEFT_CENTER,
            tooncraft_core::selection_action_label(*a),
            FontId::proportional(17.0),
            c(theme().foreground),
        );
        let area = egui::Area::new(ui.scope_id().with(("selection more row", i)))
            .constrain(false)
            .order(egui::Order::Foreground)
            .fixed_pos(row.min);
        if area.show(ui.ctx(), |ui| ui.allocate_rect(row, Sense::click()).clicked()).inner {
            picked = Some(*a);
        }
    }
    match picked {
        Some(SelectionAction::SoftEdge) => MoreOutcome::SoftEdge,
        Some(a) => {
            session.selection_action(a);
            MoreOutcome::Done
        }
        None => MoreOutcome::Open(r),
    }
}

/// The Soft Edge popover hanging from the screen's middle 60 below its top: its title and value,
/// and a slider over 0..200 pixels (one undo step a drag). Returns its card.
pub fn soft_edge(ui: &mut Ui, session: &Session, bar: Rect) -> Option<Rect> {
    let v = session.soft_edge()?;
    let most = tooncraft_core::max_soft_edge();
    let size = vec2(chrome::SOFT_EDGE_WIDTH, chrome::SOFT_EDGE_HEIGHT);
    let r = Rect::from_min_size(pos2(bar.center().x - size.x / 2.0, bar.top() + chrome::SOFT_EDGE_Y + 8.0), size);
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("soft edge"));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, r);
    let inset = chrome::SOFT_EDGE_INSET;
    p.text(
        r.min + vec2(inset, inset),
        Align2::LEFT_TOP,
        "Soft Edge",
        semibold(chrome::SOFT_EDGE_TITLE),
        c(theme().foreground),
    );
    p.text(
        pos2(r.right() - inset, r.top() + inset),
        Align2::RIGHT_TOP,
        format!("{}px", trim(v)),
        FontId::proportional(chrome::SOFT_EDGE_VALUE),
        c(theme().foreground),
    );
    let slider = Rect::from_min_size(
        pos2(r.left() + inset, r.top() + chrome::SOFT_EDGE_SLIDER_TOP),
        vec2(r.width() - 2.0 * inset, chrome::SOFT_EDGE_SLIDER_HEIGHT),
    );
    let track = Rect::from_center_size(pos2(slider.center().x, slider.center().y + 6.0), vec2(slider.width(), 4.0));
    let area = egui::Area::new(ui.scope_id().with("soft edge slider"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(slider.min);
    let response = area.show(ui.ctx(), |ui| ui.allocate_rect(slider, Sense::click_and_drag())).inner;
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        let t = ((at.x - track.left()) / track.width()).clamp(0.0, 1.0);
        session.set_soft_edge((t * most * 10.0).round() / 10.0);
    }
    let t = (v / most).clamp(0.0, 1.0);
    let tx = track.left() + track.width() * t;
    p.rect_filled(track, 2, c(theme().slider_track));
    p.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, c(theme().slider_fill));
    let thumb = if response.dragged() { chrome::SLIDER_THUMB } else { 12.0 };
    p.circle_filled(pos2(tx, track.center().y), thumb / 2.0, c(theme().slider_fill));
    Some(r)
}

/// A value with at most one decimal, none when whole.
fn trim(v: f32) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r:.1}") }
}

/// The fill tool's flash round an area it found open: the lines round it, fading out.
pub fn fill_flash(ui: &Ui, session: &Session, canvas: Rect) {
    let Some(f) = session.fill_flash() else { return };
    ui.ctx().request_repaint();
    let p = ui.painter().with_clip_rect(canvas);
    let colour = c(f.colour).gamma_multiply(f.alpha);
    for line in &f.lines {
        let mut points: Vec<egui::Pos2> = line.as_chunks::<2>().0.iter().map(|&[x, y]| pos2(x, y)).collect();
        if let Some(first) = points.first().copied() {
            points.push(first);
        }
        p.add(Shape::line(points, Stroke::new(f.width, colour)));
    }
}

/// The way of the eraser's trim being drawn.
pub fn trim_line(ui: &Ui, session: &Session, canvas: Rect) {
    let Some(l) = session.trim_line() else { return };
    ui.ctx().request_repaint();
    let points: Vec<egui::Pos2> = l.points.as_chunks::<2>().0.iter().map(|&[x, y]| pos2(x, y)).collect();
    ui.painter().with_clip_rect(canvas).add(Shape::line(points, Stroke::new(l.width, c(l.colour))));
}

/// The outline of the area being drawn, and the handle closing a lasso (`canvas`: the part of the
/// screen the canvas shows in; `time`: seconds, the dashes move).
pub fn overlay(ui: &Ui, session: &Session, canvas: Rect, time: f64) {
    let Some(o) = session.selection_overlay(time) else { return };
    ui.ctx().request_repaint();
    let p = ui.painter().with_clip_rect(canvas);
    for d in &o.dashes {
        let colour = c(d.colour).gamma_multiply(o.alpha);
        p.add(Shape::line(d.points.iter().map(|q| pos2(q.x, q.y)).collect(), Stroke::new(o.width, colour)));
    }
    if let Some(h) = o.close {
        // the transform tool's handle, drawn larger
        let l = transform_looks();
        let k = o.close_size / l.handle;
        let m = pos2(h.x, h.y);
        p.circle_filled(m, o.close_size / 2.0, c(l.handle_outer));
        p.circle_filled(m, o.close_size / 2.0 - l.handle_ring_width * k, c(l.handle_ring));
        p.circle_filled(m, l.handle_middle_side / 2.0 * k, c(l.handle_middle));
    }
}
