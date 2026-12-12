//! Gradient fills in egui: the colour popover's Solid / Linear / Radial buttons and gradient
//! slider, a stop's Delete menu, the canvas gizmo while the popover is open, and a well's look for
//! a gradient. What they show and what each touch does are the core's.

use egui::{Align2, Color32, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use tooncraft_core::Session;
use tooncraft_core::colours as k;
use tooncraft_core::editor::gradients::{
    ColourFill, ColourKind, GradientStopView, gradient_looks, gradient_slider_place, gradient_stop_x,
};

use crate::icons;
use crate::ui::{c, popover_card, theme};

/// What the gradient parts keep between frames: the slider's stop being dragged, the stop whose
/// Delete menu shows (and where), whether a press on the canvas gizmo is held.
#[derive(Default)]
pub struct GradientUi {
    drag: Option<u32>,
    pub menu: Option<(u32, Pos2)>,
    gizmo_held: bool,
}

/// `hex` at `alpha`.
fn tint(hex: u32, alpha: f32) -> Color32 {
    let rgb = c(hex);
    Color32::from_rgba_unmultiplied(rgb.r(), rgb.g(), rgb.b(), (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// A disc of `radius` round `centre` coloured point by point by `colour(u, v)` (u, v from −1 to 1
/// across it), as a fan fine enough that a straight change blends exactly.
fn disc_by(p: &egui::Painter, centre: Pos2, radius: f32, colour: impl Fn(f32, f32) -> Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(centre, colour(0.0, 0.0));
    let steps = 48u32;
    for i in 0..=steps {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        let (u, v) = (a.cos(), a.sin());
        mesh.colored_vertex(centre + vec2(u, v) * radius, colour(u, v));
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// `stops`' colours (with their alpha) evenly spaced at place `t` (0 … 1), blended straight.
fn even(stops: &[GradientStopView], t: f32) -> Color32 {
    let n = stops.len();
    let Some(first) = stops.first() else { return Color32::TRANSPARENT };
    if n == 1 {
        return tint(first.colour, first.alpha);
    }
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 } * (n - 1) as f32;
    let i = (t.floor() as usize).min(n - 2);
    let f = t - i as f32;
    let (Some(a), Some(b)) = (stops.get(i), stops.get(i + 1)) else { return Color32::TRANSPARENT };
    let part = |x: u32, y: u32, shift: u32| {
        let (x, y) = (((x >> shift) & 0xFF) as f32, ((y >> shift) & 0xFF) as f32);
        (x + (y - x) * f).round().clamp(0.0, 255.0) as u8
    };
    let alpha = a.alpha.clamp(0.0, 1.0) + (b.alpha.clamp(0.0, 1.0) - a.alpha.clamp(0.0, 1.0)) * f;
    Color32::from_rgba_unmultiplied(
        part(a.colour, b.colour, 16),
        part(a.colour, b.colour, 8),
        part(a.colour, b.colour, 0),
        (alpha * 255.0).round() as u8,
    )
}

/// A checker's two halves under a well, so a see-through colour shows.
pub fn checker_disc(p: &egui::Painter, centre: Pos2, radius: f32) {
    p.circle_filled(centre, radius, Color32::WHITE);
    p.add(Shape::convex_polygon(
        (0..=16)
            .map(|k| {
                let t = std::f32::consts::PI * (0.25 + k as f32 / 16.0);
                centre + vec2(t.cos(), t.sin()) * radius
            })
            .collect(),
        c(0xC8C8C8),
        Stroke::NONE,
    ));
}

/// A well's disc showing a gradient: its stops' colours evenly spaced along the 45° line across it
/// (top left to bottom right), over the checker when one is see-through (`checker`: always).
pub fn well(p: &egui::Painter, centre: Pos2, radius: f32, stops: &[GradientStopView], checker: bool) {
    if checker || stops.iter().any(|s| s.alpha < 1.0) {
        checker_disc(p, centre, radius);
    }
    // the line from 0.1465 to 0.8535 of the box: across the circle at 45°, top left to bottom right
    disc_by(p, centre, radius, |u, v| even(stops, ((u + v) / 2.0 * std::f32::consts::SQRT_2 + 1.0) / 2.0));
}

/// A palette's or the recent colours' cell showing a gradient: its stops' colours evenly spaced
/// from the cell's top left corner to its bottom right (nothing under see-through ones), its
/// corners rounded as `corners` says.
pub fn cell(p: &egui::Painter, r: Rect, corners: egui::CornerRadius, stops: &[GradientStopView]) {
    let steps = 12u32;
    let mut mesh = Mesh::default();
    // a rounded corner's vertex drawn in on the arc, half way round
    let inset = |radius: u8| f32::from(radius) * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
    for j in 0..=steps {
        for i in 0..=steps {
            let (u, v) = (i as f32 / steps as f32, j as f32 / steps as f32);
            let mut at = pos2(r.left() + r.width() * u, r.top() + r.height() * v);
            let corner = match (i, j) {
                (0, 0) => Some((corners.nw, 1.0, 1.0)),
                (i, 0) if i == steps => Some((corners.ne, -1.0, 1.0)),
                (0, j) if j == steps => Some((corners.sw, 1.0, -1.0)),
                (i, j) if i == steps && j == steps => Some((corners.se, -1.0, -1.0)),
                _ => None,
            };
            if let Some((radius, sx, sy)) = corner {
                at += vec2(sx, sy) * inset(radius);
            }
            mesh.colored_vertex(at, even(stops, (u + v) / 2.0));
        }
    }
    let w = steps + 1;
    for j in 0..steps {
        for i in 0..steps {
            let a = j * w + i;
            mesh.add_triangle(a, a + 1, a + w);
            mesh.add_triangle(a + 1, a + w + 1, a + w);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// The Solid, Linear and Radial buttons in their box (its top left `at`: the popover's top right,
/// the floating panel's top middle), the kind shown ringed.
pub fn kind_buttons(ui: &mut Ui, session: &Session, p: &egui::Painter, at: Pos2, kind: ColourKind) {
    let l = gradient_looks();
    let left = at.x;
    let fg = theme().foreground;
    let r = l.kind_button / 2.0;
    for (i, k) in [ColourKind::Solid, ColourKind::Linear, ColourKind::Radial].into_iter().enumerate() {
        let centre = pos2(left + i as f32 * l.kind_pitch + r, at.y + r);
        match k {
            ColourKind::Solid => {
                p.circle_filled(centre, r, tint(fg, 0.5));
            }
            // top to bottom, from half the foreground to a tenth
            ColourKind::Linear => disc_by(p, centre, r, |_, v| tint(fg, 0.5 - 0.4 * (v + 1.0) / 2.0)),
            // out from the middle toward a corner (the edge 0.707 of the way)
            ColourKind::Radial => {
                disc_by(p, centre, r, |u, v| tint(fg, 0.5 - 0.4 * (u.hypot(v) * 0.5 / 0.5f32.hypot(0.5)).min(1.0)))
            }
        }
        if k == kind {
            p.circle_stroke(centre, r - 0.5, Stroke::new(1.0, c(fg)));
        }
        let hit = Rect::from_center_size(centre, vec2(l.kind_button, l.kind_button));
        if ui.interact(hit, ui.scope_id().with(("colour kind", i)), Sense::click()).clicked() {
            session.set_colour_kind(k);
        }
    }
}

/// A checker under part of the slider (gradients with see-through stops).
fn checker(p: &egui::Painter, r: Rect) {
    let cell = r.height() / 2.0;
    let mut x = r.left();
    let mut col = 0;
    while x < r.right() {
        for row in 0..2 {
            if (col + row) % 2 == 0 {
                let sq = Rect::from_min_size(pos2(x, r.top() + row as f32 * cell), vec2(cell, cell)).intersect(r);
                p.rect_filled(sq, 0, Color32::from_white_alpha(51));
            }
        }
        x += cell;
        col += 1;
    }
}

/// The gradient slider at the content's top (`content`: its left, top and width): the stops'
/// colours along the track at their places, a handle a stop (the selected one ringed); a tap on the
/// track puts a stop in, a middle stop drags, the selected middle stop tapped again offers Delete.
pub fn slider(
    ui: &mut Ui,
    session: &Session,
    st: &mut GradientUi,
    p: &egui::Painter,
    content: Rect,
    fill: &ColourFill,
) {
    let l = gradient_looks();
    let slider = Rect::from_min_size(content.min, vec2(content.width(), l.slider_height));
    let track = Rect::from_center_size(slider.center(), vec2(slider.width(), l.track));
    let radius = l.track / 2.0;
    if fill.stops.iter().any(|s| s.alpha < 1.0) {
        checker(p, track);
    }
    // the track: each stop's colour at its place, held before the first and after the last
    let colour_at = |x: f32| {
        let t = (x - track.left()) / track.width();
        let stops = &fill.stops;
        let Some(last) = stops.last() else { return Color32::TRANSPARENT };
        for pair in stops.windows(2) {
            let [a, b] = pair else { continue };
            if t <= b.at {
                let kk = ((t - a.at) / (b.at - a.at).max(1e-6)).clamp(0.0, 1.0);
                let mix = |x: f32, y: f32| x + (y - x) * kk;
                let (ca, cb) = (c(a.colour), c(b.colour));
                let ch = |x: u8, y: u8| mix(f32::from(x), f32::from(y)).round() as u8;
                let alpha = (mix(a.alpha, b.alpha) * 255.0).round() as u8;
                return Color32::from_rgba_unmultiplied(
                    ch(ca.r(), cb.r()),
                    ch(ca.g(), cb.g()),
                    ch(ca.b(), cb.b()),
                    alpha,
                );
            }
        }
        tint(last.colour, last.alpha)
    };
    let mut mesh = Mesh::default();
    let steps = 96u32;
    let inner = track.shrink2(vec2(radius, 0.0));
    for i in 0..=steps {
        let x = inner.left() + inner.width() * i as f32 / steps as f32;
        mesh.colored_vertex(pos2(x, inner.top()), colour_at(x));
        mesh.colored_vertex(pos2(x, inner.bottom()), colour_at(x));
        if i > 0 {
            let j = i * 2;
            mesh.add_triangle(j - 2, j - 1, j);
            mesh.add_triangle(j - 1, j + 1, j);
        }
    }
    p.add(Shape::mesh(mesh));
    // the round ends: half discs in the end colours
    for (centre, from) in
        [(pos2(inner.left(), track.center().y), 0.5f32), (pos2(inner.right(), track.center().y), -0.5)]
    {
        let colour = colour_at(if from > 0.0 { track.left() } else { track.right() });
        let points: Vec<Pos2> = (0..=16)
            .map(|i| {
                let a = std::f32::consts::PI * (from + i as f32 / 16.0);
                centre + vec2(a.cos(), a.sin()) * radius
            })
            .collect();
        p.add(Shape::convex_polygon(points, colour, Stroke::NONE));
    }
    // the handles
    let handle_at = |i: usize| {
        let s = fill.stops.get(i).map_or(0.0, |s| s.at);
        pos2(slider.left() + gradient_stop_x(slider.width(), s), slider.center().y)
    };
    for (i, s) in fill.stops.iter().enumerate() {
        let at = handle_at(i);
        p.circle_filled(at, l.handle / 2.0, tint(s.colour, s.alpha));
        if i as u32 == fill.selected {
            p.circle_stroke(at, l.handle / 2.0 - 1.0, Stroke::new(2.0, Color32::WHITE));
        }
    }
    // touches
    let response =
        ui.interact(slider.expand2(vec2(4.0, 6.0)), ui.scope_id().with("gradient slider"), Sense::click_and_drag());
    let on_handle = |at: Pos2| {
        (0..fill.stops.len())
            .filter(|i| (handle_at(*i) - at).length() <= l.handle / 2.0 + 4.0)
            .min_by(|a, b| (handle_at(*a) - at).length().total_cmp(&(handle_at(*b) - at).length()))
    };
    let place = |x: f32| gradient_slider_place(slider.width(), x - slider.left());
    if response.drag_started()
        && let Some(o) = ui.input(|i| i.pointer.press_origin())
    {
        st.drag = on_handle(o).filter(|i| *i > 0 && *i + 1 < fill.stops.len()).map(|i| i as u32);
    }
    if response.dragged()
        && let (Some(i), Some(at)) = (st.drag, response.interact_pointer_pos())
    {
        st.drag = Some(session.move_gradient_stop(i, place(at.x)));
    }
    if response.drag_stopped() {
        st.drag = None;
    }
    if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        match on_handle(at) {
            Some(i) => {
                if session.tap_gradient_stop(i as u32) {
                    st.menu = Some((i as u32, handle_at(i) - vec2(0.0, l.handle / 2.0)));
                }
            }
            None => {
                session.add_gradient_stop(place(at.x));
            }
        }
    }
}

/// A stop's Delete menu above `at`: true when picked; a press outside closes it.
pub fn stop_menu(ui: &mut Ui, session: &Session, st: &mut GradientUi) {
    let Some((stop, at)) = st.menu else { return };
    let height = 2.0 * k::MENU_PAD + k::MENU_ROW;
    let screen = ui.ctx().content_rect();
    let left =
        crate::ui::within(at.x - k::MENU_WIDTH / 2.0, screen.left() + 10.0, screen.right() - k::MENU_WIDTH - 10.0);
    let menu = Rect::from_min_size(pos2(left, at.y - k::MENU_ARROW - height), vec2(k::MENU_WIDTH, height));
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("stop menu"));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, menu);
    let tip = [pos2(at.x - 13.0, menu.bottom() - 0.5), at, pos2(at.x + 13.0, menu.bottom() - 0.5)];
    p.add(Shape::convex_polygon(tip.to_vec(), c(theme().background3), Stroke::NONE));
    let row = Rect::from_min_size(pos2(menu.left(), menu.top() + k::MENU_PAD), vec2(k::MENU_WIDTH, k::MENU_ROW));
    let icon =
        Rect::from_center_size(pos2(row.left() + k::MENU_ICON_X, row.center().y), vec2(k::MENU_ICON, k::MENU_ICON));
    icons::draw_on(&p, icon, icons::Icon::Trash, c(theme().menu_label), c(theme().background3));
    let label = pos2(row.left() + k::MENU_LABEL_X, row.center().y);
    p.text(label, Align2::LEFT_CENTER, "Delete", FontId::proportional(k::MENU_LABEL_SIZE), c(theme().menu_label));
    let area = egui::Area::new(ui.scope_id().with("stop delete"))
        .constrain(false)
        .order(egui::Order::Tooltip)
        .fixed_pos(row.min);
    let clicked =
        area.show(ui.ctx(), |ui| ui.allocate_rect(Rect::from_min_size(row.min, row.size()), Sense::click()).clicked());
    if clicked.inner {
        session.delete_gradient_stop(stop);
        st.menu = None;
    } else if crate::menu_guard::beside(ui, menu) {
        st.menu = None;
    }
}

/// The canvas gizmo while the popover (`card`) is open: drawn under the popover, presses on it
/// outside the card followed for the core. True while it holds a press (the popover stays).
/// Floating, the canvas round the panel takes the presses and the core hands the gizmo's to it;
/// a tap there on the selected middle handle brings its Delete here.
pub fn gizmo(ui: &mut Ui, session: &Session, st: &mut GradientUi, card: Rect) -> bool {
    let (pressed, down, at) =
        ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos()));
    if session.colour_panel_floating() {
        st.gizmo_held = false;
        if let Some(i) = session.take_gradient_delete()
            && let Some(h) = session.gradient_gizmo().and_then(|g| g.handles.get(i as usize).copied())
        {
            st.menu = Some((i, pos2(h.x, h.y - gradient_looks().gizmo_handle / 2.0)));
        }
    } else if pressed
        && st.menu.is_none()
        && let Some(p) = at.filter(|p| !card.contains(*p))
        && session.gradient_press(p.x, p.y)
    {
        st.gizmo_held = true;
    } else if st.gizmo_held {
        if let Some(p) = at {
            session.gradient_move(p.x, p.y);
        }
        if !down {
            st.gizmo_held = false;
            if let Some(i) = session.gradient_release()
                && let Some(h) = session.gradient_gizmo().and_then(|g| g.handles.get(i as usize).copied())
            {
                st.menu = Some((i, pos2(h.x, h.y - gradient_looks().gizmo_handle / 2.0)));
            }
        }
    }
    let Some(g) = session.gradient_gizmo() else {
        st.gizmo_held = false;
        return false;
    };
    // the gizmo's handles and line are the popover's own: a press there reaches it in the next
    // frame, not taken as a press beside the card (which closed the popover instead)
    if !session.colour_panel_floating() && st.menu.is_none() {
        let zones = session.gradient_press_zones();
        crate::menu_guard::own(
            ui,
            zones.iter().map(|z| Rect::from_center_size(pos2(z.x, z.y), vec2(2.0 * z.half, 2.0 * z.half))),
        );
    }
    let l = gradient_looks();
    let layer = egui::LayerId::new(egui::Order::Middle, ui.scope_id().with("gradient gizmo"));
    let p = ui.ctx().layer_painter(layer);
    let grey = Color32::from_gray((l.gizmo_grey * 255.0).round() as u8);
    let (a, b) = (pos2(g.x0, g.y0), pos2(g.x1, g.y1));
    p.line_segment([a, b], Stroke::new(l.gizmo_line_under, grey));
    p.line_segment([a, b], Stroke::new(l.gizmo_line, Color32::WHITE));
    for h in &g.handles {
        let at = pos2(h.x, h.y);
        let (scale, ring) = if h.selected { (l.gizmo_scale_selected, Color32::WHITE) } else { (l.gizmo_scale, grey) };
        let outer = l.gizmo_handle / 2.0 * scale;
        p.circle_filled(at, outer, ring);
        p.circle_filled(at, outer * l.gizmo_inner, tint(h.colour, h.alpha));
    }
    st.gizmo_held || (pressed && st.gizmo_held)
}
