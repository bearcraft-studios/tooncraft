//! The mesh tool in egui: the mesh over the canvas (every triangle's edges, a white line under a
//! thin coloured one, and its points as handles, the one dragged larger), the left bar it brings
//! while a Mesh effect is selected, and the add button's popover. Everything it shows and does is
//! the core's.

use egui::{Align2, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::icons::Icon;
use tooncraft_core::{MeshMode, Session, chrome};

use crate::ui::{Popover, UiState, c, icon_button, semibold, theme};

/// A point's handle `size` across: the transform handle's rings, scaled.
fn handle(p: &egui::Painter, centre: Pos2, size: f32) {
    let l = tooncraft_core::transform_looks();
    let k = size / l.handle;
    p.circle_filled(centre, size / 2.0, c(l.handle_outer));
    p.circle_filled(centre, size / 2.0 - l.handle_ring_width * k, c(l.handle_ring));
    p.circle_filled(centre, l.handle_middle_side * k / 2.0, c(l.handle_middle));
}

/// The mesh over the canvas (`canvas`: the part of the screen the canvas shows in).
pub fn gizmo(ui: &Ui, session: &Session, canvas: Rect) {
    let Some(g) = session.mesh_gizmo() else { return };
    let p = ui.painter().with_clip_rect(canvas);
    let edge = |e: &tooncraft_core::GizmoLine| [pos2(e.x0, e.y0), pos2(e.x1, e.y1)];
    for e in &g.edges {
        p.line_segment(edge(e), Stroke::new(g.halo_width, c(g.halo)));
    }
    for e in &g.edges {
        p.line_segment(edge(e), Stroke::new(g.line_width, c(g.line)));
    }
    for (i, pt) in g.points.iter().enumerate() {
        let dragged = g.dragged.is_some_and(|d| d as usize == i);
        handle(&p, pos2(pt.x, pt.y), if dragged { g.dragged_point } else { g.point });
    }
}

/// The left bar while a mesh is selected: back, add (which opens its popover, and closes it), cut,
/// transform and smudge. Whether it showed (else the usual tools go there).
pub fn bar(ui: &mut Ui, session: &Session, state: &mut UiState, bar: Rect) -> bool {
    let Some(b) = session.mesh_bar() else {
        // (the mesh let go of by other means takes its popover with it)
        if state.popover == Some(Popover::AddMesh) {
            state.popover = None;
        }
        return false;
    };
    let slot = |i: f32| {
        Rect::from_min_size(pos2(bar.left(), bar.top() + i * chrome::BUTTON), vec2(chrome::BUTTON, chrome::BUTTON))
    };
    // back, dimmer than the tools
    let back = slot(0.0);
    let response = ui.interact(back, ui.scope_id().with("mesh back"), egui::Sense::click());
    crate::icons::draw_on(ui.painter(), back, Icon::ToolBack, c(theme().tool_back), c(theme().background2));
    if response.clicked() {
        session.mesh_back();
        state.popover = None;
    }
    let modes = [
        (Icon::MeshAdd, b.add, MeshMode::Add),
        (Icon::MeshCut, b.cut, MeshMode::Cut),
        (Icon::MeshTransform, b.transform, MeshMode::Transform),
        (Icon::MeshSmudge, b.smudge, MeshMode::Smudge),
    ];
    for (i, (icon, on, mode)) in modes.into_iter().enumerate() {
        let r = slot(1.0 + i as f32);
        if icon_button(ui, r, icon, on, true, &format!("mesh mode {i}")).clicked() {
            session.pick_mesh_mode(mode);
            let opens = mode == MeshMode::Add && state.popover != Some(Popover::AddMesh);
            state.popover = opens.then_some(Popover::AddMesh);
            state.popover_anchor = r.center();
        }
    }
    true
}

/// The add button's popover beside the tool bar, its arrow toward the button at `anchor`: its
/// title, then Point Spacing and Generate Mesh (the core's rows). It stays open after a mesh is
/// made, for another spacing to be tried. Returns its rect.
pub fn popover(ui: &mut Ui, session: &Session, state: &mut UiState, anchor: Pos2, screen: Rect) -> Rect {
    let l = session.mesh_popover_looks();
    let s = tooncraft_core::brush_sizes();
    let side =
        chrome::tool_popover_place(chrome::ToolPopover::AddMesh, screen.width(), session.appearance().left_handed);
    let (tip_x, left) = (screen.left() + side.tip_x, screen.left() + side.left);
    let lowest = screen.top() + chrome::TOP_BAR + s.library_top_gap;
    let highest = (screen.bottom() - s.library_bottom_gap - l.height).max(lowest);
    let top = (anchor.y - l.height / 2.0).clamp(lowest, highest);
    let card = Rect::from_min_size(pos2(left, top), vec2(l.width, l.height));
    let ay = crate::ui::within(anchor.y, top + 26.0, card.bottom() - 26.0);
    let rows = session.mesh_card();
    egui::Area::new(ui.scope_id().with("add mesh popover"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(tip_x.min(left), top))
        .show(ui.ctx(), |ui| {
            // the card is this area's, so a press on it finds the popover
            ui.allocate_rect(card, Sense::hover());
            let p = ui.painter().clone();
            let corners = CornerRadius::same(l.radius as u8);
            p.rect_filled(card, corners, c(theme().background3));
            p.rect_stroke(card, corners, Stroke::new(1.0, c(theme().popover_border)), StrokeKind::Inside);
            crate::ui::side_arrow(&p, card, pos2(tip_x, ay), s.library_arrow_half, side.arrow_right);
            let title = pos2(left + l.title_x, top + l.bar / 2.0);
            p.text(title, Align2::LEFT_CENTER, &l.title, semibold(l.title_size), c(theme().foreground));
            let mut y = top + l.bar;
            for spec in &rows.rows {
                let row = Rect::from_min_size(pos2(left, y), vec2(l.width, spec.height));
                crate::effects::setting_row(ui, session, state, row, false, rows.id, spec);
                y += spec.height;
            }
        });
    let arrow = crate::ui::side_arrow_points(card, pos2(tip_x, ay), s.library_arrow_half, side.arrow_right);
    card.union(Rect::from_points(&arrow))
}
