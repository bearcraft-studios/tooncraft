//! The transform tool in egui: the gizmo over the canvas (the box, its handles, the rotation
//! handle and pivot, snapping's guides, the turn's label, the motion path), the menu a tap on the
//! box opens, the top bar's options with the scaling mode list, and the Properties panel's
//! Transform card. Everything it shows and does is the core's.

use crate::ui::theme;
use egui::{Align2, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::chrome;
use tooncraft_core::icons::Icon;
use tooncraft_core::{Session, TransformField, transform_looks};

use crate::icons;
use crate::ui::{Popover, Typed, UiState, c, medium, popover_card, semibold};

fn at(p: tooncraft_core::GizmoPoint) -> Pos2 {
    pos2(p.x, p.y)
}

/// One of the gizmo's handles: a grey ring round a dark one round a light middle.
pub(crate) fn handle(p: &egui::Painter, centre: Pos2) {
    let l = transform_looks();
    let r = l.handle / 2.0;
    p.circle_filled(centre, r, c(l.handle_outer));
    p.circle_filled(centre, r - l.handle_ring_width, c(l.handle_ring));
    p.circle_filled(centre, l.handle_middle_side / 2.0, c(l.handle_middle));
}

/// The motion path's keys over the gizmo: the picked key's handles (lines to their knobs), then
/// the keys, the others faded while one is picked.
fn path_keys(p: &egui::Painter, g: &tooncraft_core::TransformGizmo) {
    let l = transform_looks();
    let picked = g.path_key_picked.and_then(|k| g.path_keys.get(k as usize)).map(|k| at(*k));
    if let Some(key) = picked {
        for knob in &g.path_knobs {
            p.line_segment([key, at(*knob)], Stroke::new(l.path_knob_line_width, c(l.path_knob_line)));
        }
    }
    for knob in &g.path_knobs {
        let r = Rect::from_center_size(at(*knob), vec2(l.path_knob, l.path_knob));
        p.rect_filled(r.expand(1.5), l.path_knob_radius + 1.5, c(l.path_knob_halo));
        p.rect(r, l.path_knob_radius, c(l.path_key_fill), Stroke::new(1.0, c(l.path_key_edge)), StrokeKind::Inside);
    }
    for (i, k) in g.path_keys.iter().enumerate() {
        let faded = g.path_key_picked.is_some_and(|picked| picked as usize != i);
        let alpha = if faded { l.path_key_dimmed } else { 1.0 };
        let m = at(*k);
        let r = l.path_key / 2.0;
        let diamond = vec![m + vec2(0.0, -r), m + vec2(r, 0.0), m + vec2(0.0, r), m + vec2(-r, 0.0)];
        let edge = Stroke::new(1.0, c(l.path_key_edge).gamma_multiply(alpha));
        p.add(Shape::convex_polygon(diamond, c(l.path_key_fill).gamma_multiply(alpha), edge));
    }
}

/// The gizmo over the canvas (`canvas`: the part of the screen the canvas shows in).
pub fn gizmo(ui: &Ui, session: &Session, canvas: Rect) {
    let Some(g) = session.transform_gizmo() else { return };
    let l = transform_looks();
    let p = ui.painter().with_clip_rect(canvas);
    // the motion path's dots under everything
    for d in &g.path {
        let r = l.path_dot / 2.0 - 0.5;
        p.circle_filled(at(*d), r, c(l.path_dot_colour).gamma_multiply(l.path_dot_alpha));
        p.circle_stroke(at(*d), r, Stroke::new(1.0, c(l.path_dot_rim).gamma_multiply(l.path_dot_alpha)));
    }
    let alpha = if g.dimmed { l.box_line_dimmed } else { 1.0 };
    let line = Stroke::new(l.box_line_width, c(l.box_line).gamma_multiply(alpha));
    // the warp's grid lines on the bent box
    for w in &g.warp_lines {
        p.add(Shape::line(w.points.iter().map(|q| at(*q)).collect(), Stroke::new(w.width, c(w.colour))));
    }
    if g.box_shown {
        let mut ring: Vec<Pos2> = g.corners.iter().map(|q| at(*q)).collect();
        if let Some(first) = ring.first().copied() {
            ring.push(first);
        }
        p.add(Shape::line(ring, line));
    }
    if g.rotation_shown {
        p.line_segment([at(g.stem), at(g.rotation)], line);
    }
    for h in g.handles.iter().chain(&g.warp_points) {
        handle(&p, at(*h));
    }
    if g.rotation_shown {
        handle(&p, at(g.rotation));
    }
    if let Some(pv) = g.pivot {
        let m = at(pv);
        let colour = Stroke::new(1.5, c(l.pivot_colour));
        let r = l.pivot_mark / 2.0;
        p.circle_stroke(m, r * 0.55, colour);
        for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
            p.line_segment([m + d * (r * 0.55), m + d * r], colour);
        }
    }
    for gl in &g.guides {
        p.line_segment([pos2(gl.x0, gl.y0), pos2(gl.x1, gl.y1)], Stroke::new(l.guide_width, c(l.guide_colour)));
    }
    path_keys(&p, &g);
    if let Some(text) = &g.angle {
        let r = Rect::from_center_size(
            pos2(canvas.center().x, canvas.top() + l.angle_label_y + l.angle_label_height / 2.0),
            vec2(l.angle_label_width, l.angle_label_height),
        );
        p.rect_filled(r, l.angle_label_radius, c(theme().background2));
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            text,
            medium(l.angle_label_text),
            c(theme().foreground).gamma_multiply(l.angle_label_alpha),
        );
    }
}

/// The menu a tap on the box opens, pointing at the pivot; its card (none while it is shut).
pub fn menu(ui: &mut Ui, session: &Session) -> Option<Rect> {
    let m = session.transform_menu()?;
    let groups: Vec<Vec<_>> =
        m.groups.iter().map(|g| g.iter().map(|i| (i.action, i.label.clone())).collect()).collect();
    let (picked, card) = crate::popovers::menu_above(ui, "transform menu", pos2(m.x, m.y - 10.0), m.width, &groups);
    if let Some(action) = picked {
        session.transform_action(action);
        return None;
    }
    if crate::menu_guard::beside(ui, card) {
        session.close_transform_menu();
    }
    Some(card)
}

/// The transform tool's options in the top bar: snapping, the scaling mode (its list opens
/// under it), the resizing filter while it works on a selection (its list too) and the two flips.
pub fn options(ui: &mut Ui, session: &Session, state: &mut UiState, bar: Rect) {
    let o = session.transform_options();
    let l = transform_looks();
    // narrow or wide (each option's own width)
    let places = chrome::transform_option_places(bar.right(), o.scaling_shown, o.filter.is_some());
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
    if icon(ui, rect(0), Icon::Magnet, o.snapping, "snapping") {
        session.set_transform_snapping(!o.snapping);
    }
    // several things selected: no scaling mode
    let mode = rect(1);
    let open = state.popover == Some(Popover::ScalingMode);
    if o.scaling_shown && icon(ui, mode, tooncraft_core::scaling_mode_icon(o.scaling), open, "scaling mode") {
        state.popover = if open { None } else { Some(Popover::ScalingMode) };
        state.popover_anchor = pos2(mode.center().x, mode.bottom());
    }
    let flips = places.len().saturating_sub(2);
    if let Some(f) = o.filter {
        let r = rect(1 + usize::from(o.scaling_shown));
        let open = state.popover == Some(Popover::ResizingFilter);
        if icon(ui, r, tooncraft_core::resize_filter_icon(f), open, "resizing filter") {
            state.popover = if open { None } else { Some(Popover::ResizingFilter) };
            state.popover_anchor = pos2(r.center().x, r.bottom());
        }
    }
    if icon(ui, rect(flips), Icon::FlipAcross, false, "flip across") {
        session.flip_layer(true);
    }
    if icon(ui, rect(flips + 1), Icon::FlipDown, false, "flip down") {
        session.flip_layer(false);
    }
}

/// A drop-down list under `anchor`: the title, then each item (its icon and label; those not
/// usable greyed, the current one ticked). Returns its card and the item picked.
pub(crate) fn option_list(
    ui: &mut Ui,
    title: &str,
    items: &[(Icon, String, bool, bool)],
    anchor: Pos2,
) -> (Rect, Option<usize>) {
    option_list_sized(ui, title, items, anchor, 220.0, 44.0)
}

/// As [`option_list`], `width` wide with rows `row` tall.
pub(crate) fn option_list_sized(
    ui: &mut Ui,
    title: &str,
    items: &[(Icon, String, bool, bool)],
    anchor: Pos2,
    width: f32,
    row_height: f32,
) -> (Rect, Option<usize>) {
    let size = vec2(width, 50.0 + row_height * items.len() as f32 + 8.0);
    let screen = ui.ctx().content_rect();
    let left = crate::ui::within(anchor.x - size.x / 2.0, screen.left() + 10.0, screen.right() - size.x - 10.0);
    let r = Rect::from_min_size(pos2(left, anchor.y + 8.0), size);
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with(("option list", title)));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, r);
    p.text(r.min + vec2(16.0, 25.0), Align2::LEFT_CENTER, title, semibold(19.0), c(theme().foreground));
    let mut picked = None;
    // a narrow list draws its icons smaller and closer
    let narrow = width < 200.0;
    let (icon_x, icon, label_x, tick_x) = if narrow { (22.0, 30.0, 40.0, 14.0) } else { (29.0, 38.0, 53.0, 24.0) };
    for (i, (which, label, usable, current)) in items.iter().enumerate() {
        let row =
            Rect::from_min_size(pos2(r.left(), r.top() + 50.0 + row_height * i as f32), vec2(r.width(), row_height));
        let colour = if *usable { c(theme().menu_label) } else { c(theme().menu_label).gamma_multiply(0.3) };
        icons::draw(
            &p,
            Rect::from_center_size(pos2(row.left() + icon_x, row.center().y), vec2(icon, icon)),
            *which,
            colour,
        );
        p.text(
            pos2(row.left() + label_x, row.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(17.0),
            colour,
        );
        if *current {
            let t = pos2(row.right() - tick_x, row.center().y);
            p.add(Shape::line(
                vec![t + vec2(-6.0, 0.0), t + vec2(-2.0, 4.0), t + vec2(6.0, -5.0)],
                Stroke::new(2.0, c(theme().accent1)),
            ));
        }
        let area = egui::Area::new(ui.scope_id().with(("option row", title, i)))
            .constrain(false)
            .order(egui::Order::Foreground)
            .fixed_pos(row.min);
        if area.show(ui.ctx(), |ui| ui.allocate_rect(row, Sense::click()).clicked()).inner && *usable {
            picked = Some(i);
        }
    }
    (r, picked)
}

/// The resizing filters under their button, the current one ticked. Returns its card and
/// whether one was picked.
pub fn filter_list(ui: &mut Ui, session: &Session, anchor: Pos2) -> (Rect, bool) {
    let filters = tooncraft_core::resize_filters();
    let current = session.transform_options().filter;
    let items: Vec<_> = filters
        .iter()
        .map(|f| {
            (tooncraft_core::resize_filter_icon(*f), tooncraft_core::resize_filter_label(*f), true, Some(*f) == current)
        })
        .collect();
    let (r, picked) = option_list(ui, "Resizing Filter", &items, anchor);
    if let Some(f) = picked.and_then(|i| filters.get(i)) {
        session.set_resize_filter(*f);
    }
    (r, picked.is_some())
}

/// The scaling mode list under its button: the title, then each mode (those not made yet
/// greyed), the current one ticked. Returns its card and whether a mode was picked.
pub fn scaling_list(ui: &mut Ui, session: &Session, anchor: Pos2) -> (Rect, bool) {
    let modes = tooncraft_core::scaling_modes();
    let current = session.transform_options().scaling;
    let items: Vec<_> = modes
        .iter()
        .map(|m| {
            let usable = session.scaling_mode_usable(*m);
            (tooncraft_core::scaling_mode_icon(*m), tooncraft_core::scaling_mode_label(*m), usable, *m == current)
        })
        .collect();
    let (r, picked) = option_list(ui, "Scaling Mode", &items, anchor);
    if let Some(m) = picked.and_then(|i| modes.get(i)) {
        session.set_scaling_mode(*m);
    }
    (r, picked.is_some())
}

/// The Transform card: X, Y and the turn across its first row, Scale X and Scale Y across its
/// second; a tap on a field types into it, the value set when it lets go. Returns its bottom.
/// The Transform card's one row (its five fields).
const TRANSFORM_ROW: f32 = tooncraft_core::chrome::cards::TRANSFORM_ROW;

pub fn card(ui: &mut Ui, session: &Session, state: &mut UiState, left: f32, top: f32, width: f32) -> f32 {
    let Some(v) = session.transform_values() else { return top - tooncraft_core::chrome::cards::CARD_GAP };
    let r =
        Rect::from_min_size(pos2(left, top), vec2(width, tooncraft_core::chrome::cards::card_height(TRANSFORM_ROW)));
    let p = ui.painter().clone();
    crate::properties::card(&p, r, "Transform");
    use tooncraft_core::chrome::cards;
    // three fields on the first line, two on the second
    let first = cards::CARD_HEADER + cards::FIELD_TOP;
    let second = first + cards::FIELD_LINE;
    let fields = [
        (TransformField::X, "X", (3, 0), first),
        (TransformField::Y, "Y", (3, 1), first),
        (TransformField::Rotation, "°", (3, 2), first),
        (TransformField::ScaleX, "Scale X", (2, 0), second),
        (TransformField::ScaleY, "Scale Y", (2, 1), second),
    ];
    for (k, (field, caption, (n, i), y)) in fields.into_iter().enumerate() {
        let (x, w) = (cards::field_left(width, n, i), cards::field_width(width, n));
        let f = Rect::from_min_size(pos2(r.left() + x, r.top() + y), vec2(w, cards::FIELD_HEIGHT));
        p.rect_filled(f, 8, c(theme().field));
        p.rect_stroke(f, 8, Stroke::new(1.0, c(theme().field_border)), StrokeKind::Inside);
        // the caption from the left, the number right-aligned over the whole field (a long one runs
        // under the caption rather than being cut), each the core's inset from its side
        p.text(
            pos2(f.left() + cards::FIELD_INSET, f.center().y),
            Align2::LEFT_CENTER,
            caption,
            FontId::proportional(14.0),
            c(theme().label),
        );
        let text = v.texts.get(k).cloned().unwrap_or_default();
        let shown = if field == TransformField::Rotation { text.trim_end_matches('°').to_owned() } else { text };
        let editing = state.transform_edit.as_ref().is_some_and(|(e, _)| *e == field);
        let key = ui.scope_id().with(("transform field", k));
        if editing {
            let mut done = Typed::Going;
            if let Some((_, typed)) = state.transform_edit.as_mut() {
                let edit = ui.put(
                    f.shrink2(vec2(cards::FIELD_INSET, 4.0)),
                    egui::TextEdit::singleline(typed)
                        .font(FontId::proportional(15.0))
                        .align(egui::Align2::RIGHT_CENTER)
                        .frame(egui::Frame::NONE),
                );
                done = crate::ui::typing(ui, &edit, typed);
            }
            if done != Typed::Going
                && let Some((field, typed)) = state.transform_edit.take()
                && done == Typed::Kept
                && let Ok(n) = typed.trim().trim_end_matches('°').replace(',', ".").parse::<f32>()
            {
                session.set_transform_field(field, n);
            }
        } else {
            p.text(
                pos2(f.right() - cards::FIELD_INSET, f.center().y),
                Align2::RIGHT_CENTER,
                shown.clone(),
                FontId::proportional(15.0),
                c(theme().foreground),
            );
            if ui.interact(f, key, Sense::click()).clicked() {
                state.transform_edit = Some((field, shown));
            }
        }
    }
    r.bottom()
}
