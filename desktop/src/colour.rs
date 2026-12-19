//! The colour popover in egui: the two swatches, the tab bar and its pages (Classic: the
//! saturation and brightness square and the hue bar; Wheel: the hue ring round the turning
//! triangle; Values: the six sliders and the hexadecimal field; Palettes: every palette, its menu
//! and the add button), with the recent colours and the current palette's slots under the first
//! pages. Sizes are the core's `colours` module's; the colour, the palettes and what each touch
//! does are the core's.

use crate::ui::theme;
use egui::{Align2, Color32, CornerRadius, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::colours::{self as k, ColourSizes, ColourTab, PanelFrame};
use tooncraft_core::editor::gradients::ColourKind;
use tooncraft_core::{ColourPickerView, ColourState, PaletteAction, PaletteView, Phase, Session, ValueSlider, hsv_rgb};

use crate::icons;
use crate::scroll::ScrollList;
use crate::ui::{c, popover_card};

/// The popover's size.
pub const SIZE: egui::Vec2 = egui::vec2(k::POPOVER_WIDTH, k::POPOVER_HEIGHT);

/// Where the picker shows: as a popover beside the colour button (its middle), or floating as a
/// panel where it was dragged.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    Popover(Pos2),
    Floating(PanelFrame),
}

/// What showing the picker came to: still open (its card), or closed (Pick took up the pipette, or
/// the floating panel's close button).
pub enum Shown {
    Open(Rect),
    Closed,
}

/// A palette's grid: columns and rows.
const COLUMNS: usize = 10;
const ROWS: usize = 3;

/// What the popover keeps between frames: the hexadecimal field's text while typed in, the
/// palettes list's scroll, the palette whose menu is open (and its "more" button's middle), a held
/// slot's menu (palette, slot, the slot's top middle), a slot being dragged (palette, slot,
/// colour), the palette being renamed with its name so far, the palette whose delete alert shows,
/// a message to show, and whether a press on the wheel is held.
#[derive(Default)]
pub struct ColourUi {
    pub hex_edit: Option<String>,
    pub scroll: f32,
    pub menu: Option<(u32, Pos2)>,
    pub slot_menu: Option<(u32, u32, Pos2)>,
    pub drag: Option<(u32, u32, u32)>,
    /// A colour of the palettes' list a finger holds, not moved yet.
    held: Option<HeldSlot>,
    pub renaming: Option<(u32, String)>,
    pub confirm_delete: Option<u32>,
    pub message: Option<String>,
    wheel_down: bool,
    /// A press held on the card's top (a drag off the colour button, or of the floating panel).
    panel_press: bool,
    /// A menu or alert was over the popover when this frame began.
    overlay: bool,
    /// The gradient slider's and gizmo's own state.
    pub gradient: crate::gradient::GradientUi,
}

/// A palette's colour held by a finger: where it was pressed, and its slot's top middle.
#[derive(Clone, Copy, Debug)]
struct HeldSlot {
    palette: u32,
    slot: u32,
    colour: u32,
    from: Pos2,
    top: Pos2,
}

impl ColourUi {
    /// Whether a menu or alert was over the popover as this frame began (a press outside the
    /// popover then closes only that).
    pub fn overlay_was_open(&self) -> bool {
        self.overlay
    }

    /// The popover closed: its menus, fields and drags go.
    pub fn closed(&mut self) {
        let scroll = self.scroll;
        *self = ColourUi { scroll, ..ColourUi::default() };
    }

    fn overlay_open(&self) -> bool {
        self.menu.is_some()
            || self.slot_menu.is_some()
            || self.confirm_delete.is_some()
            || self.message.is_some()
            || self.gradient.menu.is_some()
    }
}

/// The colour picker: as a popover left of the right bar, its arrow pointing at the colour button
/// whose middle is the place's; or floating as a panel where it was dragged (its own size, no
/// arrow, a close button). Its top dragged floats it, or moves it once it floats. Returns its card,
/// or that it closed (Pick took up the pipette, or the panel's close button).
pub fn show(ui: &mut Ui, session: &Session, st: &mut ColourUi, place: Place) -> Shown {
    st.overlay = st.overlay_open();
    let picked = std::cell::Cell::new(false);
    let closed = std::cell::Cell::new(false);
    let screen = ui.ctx().content_rect();
    let floating = matches!(place, Place::Floating(_));
    let z = k::colour_sizes_for(floating);
    let size = vec2(z.popover_width, z.popover_height);
    let (card, arrow) = match place {
        Place::Popover(anchor) => {
            let top = crate::ui::within(anchor.y - 15.5, screen.top() + 10.0, screen.bottom() - size.y - 10.0);
            // left of the button, or right of it when there's no room (left-handed)
            let side = tooncraft_core::colours::colour_popover_side(anchor.x - screen.left(), screen.width());
            (Rect::from_min_size(pos2(screen.left() + side.left, top), size), Some((anchor, side.arrow_right)))
        }
        Place::Floating(f) => (Rect::from_min_size(screen.min + vec2(f.left, f.top), size), None),
    };
    egui::Area::new(ui.scope_id().with("colour popover"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(card.min)
        .show(ui.ctx(), |ui| {
            ui.allocate_rect(card, Sense::click());
            let p = ui.painter().clone();
            popover_card(&p, card);
            // the arrow, pointing at the button
            if let Some((anchor, arrow_right)) = arrow {
                let (edge, tip) = if arrow_right {
                    (card.right() - 1.0, card.right() + 12.0)
                } else {
                    (card.left() + 1.0, card.left() - 12.0)
                };
                p.add(Shape::convex_polygon(
                    vec![pos2(edge, anchor.y - 13.0), pos2(tip, anchor.y), pos2(edge, anchor.y + 13.0)],
                    c(theme().background3),
                    Stroke::NONE,
                ));
            }
            // the grabber; a press on the card's top drags it
            let grabber = Rect::from_min_size(
                card.min + vec2(z.grabber_left, z.grabber_top),
                vec2(z.grabber_width, z.grabber_height),
            );
            p.rect_filled(grabber, z.grabber_radius, c(theme().outline));
            panel_drag(ui, session, st, card, screen);
            // floating: the close button
            if z.floating {
                let close =
                    Rect::from_min_size(card.min + vec2(z.close_left, z.close_top), vec2(z.close_size, z.close_size));
                icons::draw_on(&p, close.expand(4.0), icons::Icon::Cross, c(theme().outline), c(theme().background3));
                if ui.interact(close.expand(6.0), ui.scope_id().with("close colour panel"), Sense::click()).clicked() {
                    session.close_colour_panel();
                    closed.set(true);
                }
            }
            let state = session.colour_state();
            let view = session.colour_picker();
            swatches(ui, session, &p, card, &state);
            // a path layer's stroke or fill: the Solid / Linear / Radial buttons; a gradient's
            // slider over the page, which gives up room for it
            let fill = session.colour_fill();
            if let Some(f) = fill.as_ref() {
                crate::gradient::kind_buttons(ui, session, &p, card.min + vec2(z.kind_left, z.kind_top), f.kind);
            }
            let gradient = fill.filter(|f| f.kind != ColourKind::Solid && view.tab != ColourTab::Palettes);
            let shift = if gradient.is_some() { k::GRADIENT_SHIFT } else { 0.0 };
            if let Some(f) = gradient.as_ref() {
                let at = Rect::from_min_size(card.min + vec2(z.left, z.top), vec2(z.width, 0.0));
                crate::gradient::slider(ui, session, &mut st.gradient, &p, at, f);
            }
            // a colour that takes an alpha: the opacity slider under the page, which gives up its foot
            let opacity = session.colour_opacity();
            let cut = if opacity.is_some() { z.opacity_room } else { 0.0 };
            if let Some(o) = opacity.as_ref() {
                let top = k::colour_opacity_top(z.floating, view.tab);
                let bar = Rect::from_min_size(card.min + vec2(z.left, top), vec2(z.width, z.track));
                opacity_slider(ui, session, &p, bar, &z, o);
            }
            match view.tab {
                ColourTab::Wheel => {
                    wheel(ui, session, st, &p, card, &z, (shift, cut));
                    if z.lists {
                        recent(ui, session, &p, card, &state);
                        current_palette(ui, session, st, &p, card, &view);
                    }
                }
                ColourTab::Values => {
                    values(ui, session, st, &p, card, &z, &view, (shift, cut));
                    if z.lists {
                        current_palette(ui, session, st, &p, card, &view);
                    }
                }
                ColourTab::Palettes => palettes(ui, session, st, &p, card, &z),
                ColourTab::Classic | ColourTab::Pick => {
                    classic(ui, session, &p, card, &z, &state, (shift, cut));
                    if z.lists {
                        recent(ui, session, &p, card, &state);
                        current_palette(ui, session, st, &p, card, &view);
                    }
                }
            }
            if tab_bar(ui, session, &p, card, &z, view.tab) {
                picked.set(true);
            }
        });
    if let Some((palette, more)) = st.menu {
        palette_menu(ui, session, st, palette, more);
    }
    if let Some((palette, slot, at)) = st.slot_menu {
        slot_menu(ui, session, st, palette, slot, at);
    }
    crate::gradient::stop_menu(ui, session, &mut st.gradient);
    // the gradient's canvas gizmo: a press it takes keeps the popover open
    let gizmo = crate::gradient::gizmo(ui, session, &mut st.gradient, card);
    let (released, at) = ui.input(|i| (i.pointer.any_released(), i.pointer.interact_pos()));
    if released {
        st.drag = None;
    }
    if let Some(h) = st.held {
        if released {
            st.held = None;
            st.slot_menu = Some((h.palette, h.slot, h.top));
        } else if at.is_some_and(|p| (p - h.from).length() > tooncraft_core::editor::reorder::START_DISTANCE) {
            st.held = None;
            st.drag = Some((h.palette, h.slot, h.colour));
        }
    }
    // the dragged colour under the pointer
    if let Some((_, _, colour)) = st.drag
        && let Some(at) = ui.input(|i| i.pointer.latest_pos())
    {
        let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("dragged slot"));
        let p = ui.ctx().layer_painter(layer);
        p.rect_filled(Rect::from_center_size(at, vec2(z.cell, z.cell)), k::GRID_RADIUS, c(colour));
    }
    let screen = ui.ctx().content_rect();
    if let Some(palette) = st.confirm_delete {
        let message = session.delete_palette_message(palette);
        match crate::projects::top_alert(ui, screen, "Delete", &message, &[("Cancel", false), ("Delete", true)]) {
            Some(1) => {
                session.delete_palette(palette);
                st.confirm_delete = None;
            }
            Some(_) => st.confirm_delete = None,
            None => {}
        }
    }
    if let Some(message) = st.message.clone()
        && crate::projects::top_alert(ui, screen, "Import", &message, &[("OK", false)]).is_some()
    {
        st.message = None;
    }
    // picking closes the popover, so the canvas can be tapped
    if picked.get() || closed.get() {
        return Shown::Closed;
    }
    Shown::Open(if gizmo && !floating { screen } else { card })
}

/// A press on the card's top near its middle (the core says where): dragged, the card floats off
/// its button as a panel, or moves once it floats.
fn panel_drag(ui: &mut Ui, session: &Session, st: &mut ColourUi, card: Rect, screen: Rect) {
    let (pressed, down, released, at) = ui.input(|i| {
        (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released(), i.pointer.interact_pos())
    });
    let Some(at) = at else { return };
    let (x, y) = (at.x - screen.left(), at.y - screen.top());
    let (left, top) = (card.left() - screen.left(), card.top() - screen.top());
    let press = |phase| session.colour_panel_press(phase, x, y, left, top, screen.width(), screen.height());
    if pressed && card.contains(at) {
        st.panel_press = press(Phase::Down);
    } else if st.panel_press && released {
        press(Phase::Up);
        st.panel_press = false;
    } else if st.panel_press && down {
        press(Phase::Move);
    } else if st.panel_press {
        press(Phase::Cancel);
        st.panel_press = false;
    }
}

/// The secondary swatch behind (a tap swaps them), the primary in front with a white ring.
fn swatches(ui: &mut Ui, session: &Session, p: &egui::Painter, card: Rect, state: &ColourState) {
    let primary = card.min + vec2(k::SWATCH_X, k::SWATCH_Y);
    let secondary = primary + vec2(k::SWATCH_GAP, 0.0);
    // a gradient's colours evenly spaced across the disc
    let back = session.well_gradient(false);
    if back.is_empty() {
        p.circle_filled(secondary, k::SWATCH_RADIUS, c(state.secondary));
    } else {
        crate::gradient::well(p, secondary, k::SWATCH_RADIUS, &back, false);
    }
    p.circle_stroke(secondary, k::SWATCH_RADIUS, Stroke::new(1.0, c(theme().swatch_ring)));
    let front = session.well_gradient(true);
    if front.is_empty() {
        p.circle_filled(primary, k::SWATCH_RADIUS, c(state.primary));
    } else {
        crate::gradient::well(p, primary, k::SWATCH_RADIUS, &front, false);
    }
    p.circle_stroke(primary, k::SWATCH_RADIUS - 1.0, Stroke::new(2.0, Color32::WHITE));
    let swap = Rect::from_center_size(secondary + vec2(10.0, 0.0), vec2(20.0, 40.0));
    if ui.interact(swap, ui.scope_id().with("swap"), Sense::click()).clicked() {
        session.swap_colours();
    }
}

/// A knob: a disc of `fill` with a white ring, `radius` to its outer edge.
fn knob(p: &egui::Painter, at: Pos2, radius: f32, fill: u32) {
    p.circle_filled(at, radius, c(fill));
    p.circle_stroke(at, radius - k::KNOB_RING / 2.0, Stroke::new(k::KNOB_RING, Color32::WHITE));
}

/// A smooth gradient over `r`: `colour(u, v)` (u across, v down, 0..1) at the corners of
/// `cols` × `rows` small quads, blended between them.
fn gradient_grid(p: &egui::Painter, r: Rect, cols: usize, rows: usize, colour: impl Fn(f32, f32) -> u32) {
    let mut mesh = Mesh::default();
    for j in 0..=rows {
        for i in 0..=cols {
            let (u, v) = (i as f32 / cols as f32, j as f32 / rows as f32);
            mesh.colored_vertex(pos2(r.left() + r.width() * u, r.top() + r.height() * v), c(colour(u, v)));
        }
    }
    let w = (cols + 1) as u32;
    for j in 0..rows as u32 {
        for i in 0..cols as u32 {
            let a = j * w + i;
            mesh.add_triangle(a, a + 1, a + w);
            mesh.add_triangle(a + 1, a + w + 1, a + w);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// Classic: the saturation and brightness square (white at the top left, the hue at the top
/// right, black along the bottom) and the hue bar.
fn classic(
    ui: &mut Ui,
    session: &Session,
    p: &egui::Painter,
    card: Rect,
    z: &ColourSizes,
    state: &ColourState,
    (shift, cut): (f32, f32),
) {
    let square =
        Rect::from_min_size(card.min + vec2(z.left, z.top + shift), vec2(z.width, z.square_height - shift - cut));
    let hue = state.hue;
    // the corners rounded: the gradient drawn inset by them over a backing of its corner colours
    let r = k::SQUARE_RADIUS;
    p.rect_filled(square, r, Color32::BLACK);
    p.circle_filled(square.min + vec2(r, r), r, Color32::WHITE);
    p.circle_filled(pos2(square.right() - r, square.top() + r), r, c(hsv_rgb(hue, 1.0, 1.0)));
    let body = Rect::from_min_max(square.min + vec2(0.0, r), pos2(square.right(), square.bottom() - r));
    let at = |u: f32, y: f32| hsv_rgb(hue, u, 1.0 - (y - square.top()) / square.height());
    gradient_grid(p, body, 24, 16, |u, v| at(u, body.top() + v * body.height()));
    let lid = Rect::from_min_max(square.min + vec2(r, 0.0), pos2(square.right() - r, body.top()));
    gradient_grid(p, lid, 24, 1, |u, v| at((r + u * lid.width()) / square.width(), lid.top() + v * lid.height()));
    let response = ui.interact(square, ui.scope_id().with("sv square"), Sense::click_and_drag());
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        let s = ((at.x - square.left()) / square.width()).clamp(0.0, 1.0);
        let v = 1.0 - ((at.y - square.top()) / square.height()).clamp(0.0, 1.0);
        session.set_colour_hsv(hue, s, v);
    }
    let knob_at = pos2(
        square.left() + square.width() * state.saturation,
        square.top() + square.height() * (1.0 - state.brightness),
    );
    knob(p, knob_at, k::KNOB_RADIUS, state.primary);
    // the hue bar
    let bar = Rect::from_min_size(card.min + vec2(z.left, z.hue_bar_top - cut), vec2(z.width, z.track));
    let stops: Vec<u32> = (0..=6).map(|i| hsv_rgb(i as f32 * 60.0, 1.0, 1.0)).collect();
    track(p, bar, &stops);
    let response = ui.interact(bar.expand2(vec2(0.0, 6.0)), ui.scope_id().with("hue bar"), Sense::click_and_drag());
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        let h = k::track_position(at.x - bar.left(), bar.width()) * 360.0;
        session.set_colour_hsv(h, state.saturation, state.brightness);
    }
    let x = bar.left() + k::track_knob_x(hue / 360.0, bar.width());
    knob(p, pos2(x, bar.center().y), k::KNOB_RADIUS, hsv_rgb(hue, 1.0, 1.0));
}

/// `stops` (`0xAARRGGBB`, evenly spaced) blended straight at `t` (0..1).
fn argb_at(stops: &[u32], t: f32) -> Color32 {
    let n = stops.len().saturating_sub(1);
    let at = t.clamp(0.0, 1.0) * n as f32;
    let i = (at.floor() as usize).min(n.saturating_sub(1));
    let f = at - i as f32;
    let a = stops.get(i).copied().unwrap_or(0);
    let b = stops.get(i + 1).copied().unwrap_or(a);
    let ch = |v: u32, s: u32| ((v >> s) & 0xFF) as f32;
    let mix = |s: u32| (ch(a, s) + (ch(b, s) - ch(a, s)) * f).round() as u8;
    Color32::from_rgba_unmultiplied(mix(16), mix(8), mix(0), mix(24))
}

/// The opacity slider in `bar`: the track from clear to the colour at full strength over a checker
/// (round ends), the knob at the colour's alpha showing the colour at that alpha over white; a
/// press along it sets the alpha.
fn opacity_slider(
    ui: &mut Ui,
    session: &Session,
    p: &egui::Painter,
    bar: Rect,
    z: &ColourSizes,
    o: &tooncraft_core::OpacitySlider,
) {
    let radius = bar.height() / 2.0;
    // the checker: white squares at a fifth between clear ones, those inside the round ends
    let white = Color32::from_white_alpha((z.checker_alpha * 255.0).round() as u8);
    let (cols, rows) = ((bar.width() / z.checker).ceil() as usize, (bar.height() / z.checker).ceil() as usize);
    let inside = |q: Pos2| {
        let x = q.x.clamp(bar.left() + radius, bar.right() - radius);
        (q - pos2(x, bar.center().y)).length() <= radius
    };
    for row in 0..rows {
        for col in (row % 2..cols).step_by(2) {
            let sq =
                Rect::from_min_size(bar.min + vec2(col as f32, row as f32) * z.checker, vec2(z.checker, z.checker));
            if inside(sq.center()) {
                p.rect_filled(sq.intersect(bar), 0, white);
            }
        }
    }
    // the track: the colours blended straight, many slices, the ends round
    let inner = bar.shrink2(vec2(radius, 0.0));
    p.circle_filled(pos2(bar.left() + radius, bar.center().y), radius, argb_at(&o.stops, 0.0));
    p.circle_filled(pos2(bar.right() - radius, bar.center().y), radius, argb_at(&o.stops, 1.0));
    let mut mesh = Mesh::default();
    let slices = 48;
    for i in 0..=slices {
        let u = i as f32 / slices as f32;
        let x = inner.left() + inner.width() * u;
        let colour = argb_at(&o.stops, (x - bar.left()) / bar.width());
        mesh.colored_vertex(pos2(x, inner.top()), colour);
        mesh.colored_vertex(pos2(x, inner.bottom()), colour);
        if i > 0 {
            let k = (2 * i) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    p.add(Shape::mesh(mesh));
    let response = ui.interact(bar.expand2(vec2(0.0, 6.0)), ui.scope_id().with("opacity bar"), Sense::click_and_drag());
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        session.set_colour_opacity(k::track_position(at.x - bar.left(), bar.width()));
    }
    let at = pos2(bar.left() + k::track_knob_x(o.position, bar.width()), bar.center().y);
    p.circle_filled(at, k::KNOB_RADIUS, Color32::WHITE);
    let [r, g, b] = [(o.colour >> 16) as u8, (o.colour >> 8) as u8, o.colour as u8];
    let alpha = (o.position.clamp(0.0, 1.0) * 255.0).round() as u8;
    p.circle_filled(at, k::KNOB_RADIUS, Color32::from_rgba_unmultiplied(r, g, b, alpha));
    p.circle_stroke(at, k::KNOB_RADIUS - k::KNOB_RING / 2.0, Stroke::new(k::KNOB_RING, Color32::WHITE));
}

/// A track with round ends showing `stops` (evenly spaced, blended straight) along its length.
fn track(p: &egui::Painter, r: Rect, stops: &[u32]) {
    let radius = r.height() / 2.0;
    let at = |x: f32| k::blend_stops(stops, (x - r.left()) / r.width());
    p.circle_filled(pos2(r.left() + radius, r.center().y), radius, c(at(r.left() + radius / 2.0)));
    p.circle_filled(pos2(r.right() - radius, r.center().y), radius, c(at(r.right() - radius / 2.0)));
    let inner = r.shrink2(vec2(radius, 0.0));
    let steps = (stops.len().saturating_sub(1) * 12).max(12);
    gradient_grid(p, inner, steps, 1, |u, _| at(inner.left() + inner.width() * u));
}

/// The corners of cell `i` of a grid `cols` × `rows` that round with the grid's.
fn cell_corners(i: usize, cols: usize, rows: usize) -> CornerRadius {
    let r = k::GRID_RADIUS as u8;
    let last_row = cols * (rows - 1);
    CornerRadius {
        nw: if i == 0 { r } else { 0 },
        ne: if i + 1 == cols { r } else { 0 },
        sw: if i == last_row { r } else { 0 },
        se: if i + 1 == cols * rows { r } else { 0 },
    }
}

/// The recent colours: the title, the strip, the first ten (newest first; a gradient's colours
/// corner to corner); a tap takes one.
fn recent(ui: &mut Ui, session: &Session, p: &egui::Painter, card: Rect, state: &ColourState) {
    let grey = c(theme().secondary_label);
    p.text(
        card.min + vec2(k::LEFT, k::RECENT_MID),
        Align2::LEFT_CENTER,
        "Recent",
        FontId::proportional(k::TITLE_SIZE),
        grey,
    );
    let strip = Rect::from_min_size(card.min + vec2(k::LEFT, k::RECENT_TOP), vec2(k::WIDTH, k::RECENT_HEIGHT));
    p.rect_filled(strip, k::GRID_RADIUS, c(k::EMPTY_SLOT));
    for (i, colour) in state.recent.iter().take(COLUMNS).enumerate() {
        let cell =
            Rect::from_min_size(pos2(strip.left() + i as f32 * k::CELL, strip.top()), vec2(k::CELL, k::RECENT_HEIGHT));
        match state.recent_stops.get(i).filter(|s| !s.is_empty()) {
            Some(stops) => crate::gradient::cell(p, cell, cell_corners(i, COLUMNS, 1), stops),
            None => {
                p.rect_filled(cell, cell_corners(i, COLUMNS, 1), c(*colour));
            }
        }
        if ui.interact(cell, ui.scope_id().with(("recent", i)), Sense::click()).clicked() {
            session.tap_recent_colour(i as u32);
        }
    }
}

/// A palette's 10 × 3 grid at `top_left`: its colours (a gradient's corner to corner), empty slots
/// grey, the grid's corners rounded. A tap picks a colour (or puts the colour in an empty slot), a
/// held or right-clicked colour opens its menu, and a colour dragged onto another slot moves there.
fn palette_grid(
    ui: &mut Ui,
    session: &Session,
    st: &mut ColourUi,
    p: &egui::Painter,
    top_left: Pos2,
    (palette, view): (u32, &PaletteView),
    id: &str,
    clip: Rect,
    cell_side: f32,
) {
    let slots = &view.slots;
    let released = ui.input(|i| i.pointer.any_released());
    let pointer = ui.input(|i| i.pointer.interact_pos());
    for i in 0..COLUMNS * ROWS {
        let (col, row) = (i % COLUMNS, i / COLUMNS);
        let cell = Rect::from_min_size(
            top_left + vec2(col as f32 * cell_side, row as f32 * cell_side),
            vec2(cell_side, cell_side),
        );
        let colour = slots.get(i).copied().flatten();
        match view.stops.get(i).filter(|s| !s.is_empty()) {
            Some(stops) => crate::gradient::cell(p, cell, cell_corners(i, COLUMNS, ROWS), stops),
            None => {
                p.rect_filled(cell, cell_corners(i, COLUMNS, ROWS), c(colour.unwrap_or(k::EMPTY_SLOT)));
            }
        }
        let visible = cell.intersect(clip);
        if !visible.is_positive() {
            continue;
        }
        let sense = if colour.is_some() { Sense::click_and_drag() } else { Sense::click() };
        let response = ui.interact(visible, ui.scope_id().with((id, palette, i)), sense);
        let slot = i as u32;
        if response.clicked() && st.held.is_none() {
            session.tap_palette_slot(palette, slot);
        }
        if let Some(colour) = colour {
            if response.secondary_clicked() || response.long_touched() {
                st.slot_menu = Some((palette, slot, cell.center_top()));
            }
            if crate::scroll::cell_dragged(&response) {
                // a colour a finger holds waits for its move: let go where it is, its menu opens
                if response.drag_started() {
                    st.drag = Some((palette, slot, colour));
                } else if let Some(from) = pointer {
                    st.held = Some(HeldSlot { palette, slot, colour, from, top: cell.center_top() });
                }
            }
        }
        if released
            && let Some((from_palette, from, _)) = st.drag
            && from_palette == palette
            && pointer.is_some_and(|at| visible.contains(at))
        {
            session.move_palette_slot(palette, from, slot);
            st.drag = None;
        }
    }
}

/// The current palette under the Classic, Wheel and Values pages: its name and slots.
fn current_palette(
    ui: &mut Ui,
    session: &Session,
    st: &mut ColourUi,
    p: &egui::Painter,
    card: Rect,
    view: &ColourPickerView,
) {
    p.text(
        card.min + vec2(k::LEFT, k::PALETTE_MID),
        Align2::LEFT_CENTER,
        &view.palette.name,
        FontId::proportional(k::TITLE_SIZE),
        c(theme().secondary_label),
    );
    let top_left = card.min + vec2(k::LEFT, k::PALETTE_TOP);
    palette_grid(ui, session, st, p, top_left, (view.current_palette, &view.palette), "slot", card, k::CELL);
}

/// Wheel: the ring of hues round the triangle that turns with the hue.
fn wheel(
    ui: &mut Ui,
    session: &Session,
    st: &mut ColourUi,
    p: &egui::Painter,
    card: Rect,
    z: &ColourSizes,
    (shift, cut): (f32, f32),
) {
    let side = z.wheel_side - shift - cut;
    let origin = card.min + vec2(z.wheel_left + (shift + cut) / 2.0, z.top + shift);
    let l = session.wheel_layout(side);
    let pt = |w: tooncraft_core::WheelPoint| origin + vec2(w.x, w.y);
    // the triangle: the hue, white and black at its corners, blended between them
    let mut tri = Mesh::default();
    tri.colored_vertex(pt(l.hue_corner), c(l.hue_colour));
    tri.colored_vertex(pt(l.white_corner), Color32::WHITE);
    tri.colored_vertex(pt(l.black_corner), Color32::BLACK);
    tri.add_triangle(0, 1, 2);
    p.add(Shape::mesh(tri));
    // the triangle's knob, under the ring
    knob(p, pt(l.triangle_knob), l.triangle_knob_radius, l.colour);
    // the ring
    let centre = pt(l.centre);
    let mut ring = Mesh::default();
    let steps = 180u32;
    for i in 0..=steps {
        let deg = i as f32 * 360.0 / steps as f32;
        let a = deg.to_radians();
        let dir = vec2(a.cos(), a.sin());
        let colour = c(hsv_rgb(deg, 1.0, 1.0));
        ring.colored_vertex(centre + dir * l.outer, colour);
        ring.colored_vertex(centre + dir * l.inner, colour);
        if i > 0 {
            let j = i * 2;
            ring.add_triangle(j - 2, j - 1, j);
            ring.add_triangle(j - 1, j + 1, j);
        }
    }
    p.add(Shape::mesh(ring));
    knob(p, pt(l.ring_knob), l.ring_knob_radius, l.hue_colour);
    // touches: the part a press went down on moves until it lifts
    let area = Rect::from_min_size(origin, vec2(side, side));
    let response = ui.interact(area, ui.scope_id().with("wheel"), Sense::click_and_drag());
    let held = response.is_pointer_button_down_on();
    if let Some(at) = response.interact_pointer_pos() {
        let d = at - origin;
        if held && !st.wheel_down {
            session.wheel_touch(Phase::Down, d.x, d.y, side);
            st.wheel_down = true;
        } else if held {
            session.wheel_touch(Phase::Move, d.x, d.y, side);
        }
    }
    if st.wheel_down && !held {
        let d = response.interact_pointer_pos().map_or(vec2(-1.0, -1.0), |at| at - origin);
        session.wheel_touch(if d.x < 0.0 { Phase::Cancel } else { Phase::Up }, d.x, d.y, side);
        st.wheel_down = false;
    }
}

/// Values: Red, Green and Blue, the hexadecimal field, then Hue, Saturation and Brightness; on the
/// floating panel the switch, the group of sliders it picks, then the hexadecimal field.
fn values(
    ui: &mut Ui,
    session: &Session,
    st: &mut ColourUi,
    p: &egui::Painter,
    card: Rect,
    z: &ColourSizes,
    view: &ColourPickerView,
    (shift, cut): (f32, f32),
) {
    let font = FontId::proportional(k::VALUE_TEXT_SIZE);
    // with the gradient slider, each part lower by its share of the room given up
    let down = |y: f32| k::colour_values_at(z.floating, shift > 0.0, cut > 0.0, y);
    if z.floating {
        let switch =
            Rect::from_min_size(card.min + vec2(z.left, down(z.selector_top)), vec2(z.width, z.selector_height));
        let chosen = usize::from(view.values_rgb);
        if let Some(i) = crate::popovers::segmented_on(ui, p, switch, &k::SELECTOR_LABELS, chosen, "values group") {
            session.set_colour_values_rgb(i == 1);
        }
    }
    for (i, slider) in session.colour_values_shown().iter().enumerate() {
        let (Some(&mid), Some(&top)) = (z.value_label_mid.get(i), z.value_track_top.get(i)) else { continue };
        value_slider(ui, session, p, card, z, slider, down(mid), down(top), &font);
    }
    // the hexadecimal field: a tap types in it; Return sets the colour, leaving it doesn't
    let field = Rect::from_min_size(card.min + vec2(z.left, down(z.hex_top)), vec2(z.width, k::HEX_HEIGHT));
    p.rect_filled(field, k::HEX_RADIUS, c(theme().row));
    p.rect_stroke(field, k::HEX_RADIUS, Stroke::new(1.0, c(theme().field_border)), StrokeKind::Inside);
    let caption = pos2(field.left() + k::HEX_INSET, field.center().y);
    p.text(caption, Align2::LEFT_CENTER, "Hexadecimal", font.clone(), c(theme().menu_label));
    let value_right = field.right() - k::HEX_VALUE_INSET;
    match st.hex_edit.as_mut() {
        Some(text) => {
            let edit_rect =
                Rect::from_min_max(pos2(field.center().x, field.top() + 4.0), pos2(value_right, field.bottom() - 4.0));
            let edit = ui.put(
                edit_rect,
                egui::TextEdit::singleline(text)
                    .font(font.clone())
                    .align(Align2::RIGHT_CENTER)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .text_color(c(theme().text)),
            );
            // kept only by Enter (left any other way, the colour stays)
            let typed = crate::ui::typing(ui, &edit, text);
            if typed != crate::ui::Typed::Going {
                if typed == crate::ui::Typed::Kept && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    session.set_colour_hex(text.clone());
                }
                st.hex_edit = None;
            }
        }
        None => {
            p.text(pos2(value_right, field.center().y), Align2::RIGHT_CENTER, &view.hex, font, c(theme().text));
            if ui.interact(field, ui.scope_id().with("hex field"), Sense::click()).clicked() {
                st.hex_edit = Some(view.hex.clone());
            }
        }
    }
}

fn value_slider(
    ui: &mut Ui,
    session: &Session,
    p: &egui::Painter,
    card: Rect,
    z: &ColourSizes,
    slider: &ValueSlider,
    mid: f32,
    top: f32,
    font: &FontId,
) {
    p.text(card.min + vec2(z.left, mid), Align2::LEFT_CENTER, &slider.label, font.clone(), c(theme().tab_text));
    let right = card.min + vec2(z.left + z.width, mid);
    p.text(right, Align2::RIGHT_CENTER, &slider.text, font.clone(), c(theme().text));
    let bar = Rect::from_min_size(card.min + vec2(z.left, top), vec2(z.width, z.track));
    track(p, bar, &slider.stops);
    let id = ui.scope_id().with(("value", slider.label.as_str()));
    let response = ui.interact(bar.expand2(vec2(0.0, 6.0)), id, Sense::click_and_drag());
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        session.set_colour_value(slider.kind, k::track_position(at.x - bar.left(), bar.width()));
    }
    let x = bar.left() + k::track_knob_x(slider.position, bar.width());
    knob(p, pos2(x, bar.center().y), k::KNOB_RADIUS, slider.knob);
}

/// Palettes: the add button and every palette (name, "more" button, grid; the current one
/// ringed), scrolling between the swatches and the tab bar.
fn palettes(ui: &mut Ui, session: &Session, st: &mut ColourUi, p: &egui::Painter, card: Rect, z: &ColourSizes) {
    let add = Rect::from_min_size(
        pos2(card.right() - z.add_right - k::ADD_SIZE, card.top() + k::ADD_TOP),
        vec2(k::ADD_SIZE, k::ADD_SIZE),
    );
    let (mid, half) = (add.center(), k::ADD_CROSS / 2.0);
    let ink = Stroke::new(1.6, c(theme().panel_title));
    p.line_segment([mid - vec2(half, 0.0), mid + vec2(half, 0.0)], ink);
    p.line_segment([mid - vec2(0.0, half), mid + vec2(0.0, half)], ink);
    let list = session.palettes();
    let clip = Rect::from_min_max(
        card.min + vec2(0.0, k::LIST_CLIP_TOP),
        pos2(card.right(), card.bottom() - k::LIST_CLIP_BOTTOM),
    );
    let content = |n: usize| z.top + z.palette_pitch * n.saturating_sub(1) as f32 + z.palette_cell_height;
    let max_scroll = |n: usize| (content(n) - (clip.bottom() - card.top())).max(0.0);
    if ui.interact(add, ui.scope_id().with("add palette"), Sense::click()).clicked() {
        session.add_palette();
        // the new palette comes into sight
        st.scroll = max_scroll(list.len() + 1);
        return;
    }
    let over = ui.rect_contains_pointer(clip) && st.menu.is_none() && st.slot_menu.is_none();
    st.scroll = crate::scroll::list(ScrollList::Palettes, clip, max_scroll(list.len()), over).show(ui, st.scroll);
    let p = p.with_clip_rect(clip);
    for (i, palette) in list.iter().enumerate() {
        let top = card.top() + z.top + z.palette_pitch * i as f32 - st.scroll;
        if top > clip.bottom() || top + z.palette_cell_height < clip.top() {
            continue;
        }
        palette_cell(ui, session, st, &p, (card, clip, z), (i as u32, palette), top);
    }
}

fn palette_cell(
    ui: &mut Ui,
    session: &Session,
    st: &mut ColourUi,
    p: &egui::Painter,
    (card, clip, z): (Rect, Rect, &ColourSizes),
    (i, palette): (u32, &PaletteView),
    top: f32,
) {
    let grey = c(theme().secondary_label);
    let title_at = pos2(card.left() + k::LEFT, top + k::PALETTE_TITLE_MID);
    let font = FontId::proportional(k::TITLE_SIZE);
    match st.renaming.as_mut() {
        Some((r, text)) if *r == i => {
            let field = Rect::from_min_size(title_at - vec2(0.0, 11.0), vec2(300.0, 22.0));
            let edit = ui.put(field, egui::TextEdit::singleline(text).font(font));
            let typed = crate::ui::typing(ui, &edit, text);
            if typed != crate::ui::Typed::Going
                && let Some((r, name)) = st.renaming.take()
                && typed == crate::ui::Typed::Kept
            {
                session.rename_palette(r, name);
            }
        }
        _ => {
            p.text(title_at, Align2::LEFT_CENTER, &palette.name, font, grey);
            // a tap on the card off its slots makes it current
            let head = Rect::from_min_size(pos2(card.left(), top), vec2(z.width - k::MORE_WIDTH, k::PALETTE_GRID_TOP));
            let head = head.intersect(clip);
            if head.is_positive()
                && ui.interact(head, ui.scope_id().with(("palette head", i)), Sense::click()).clicked()
            {
                session.select_palette(i);
            }
        }
    }
    // the "more" button: three small rings
    let more =
        Rect::from_min_size(pos2(card.right() - k::LEFT - k::MORE_WIDTH, top), vec2(k::MORE_WIDTH, k::MORE_HEIGHT));
    for n in 0..3 {
        let x = more.center().x + (n as f32 - 1.0) * k::MORE_RING_GAP;
        p.circle_stroke(pos2(x, more.center().y), k::MORE_RING, Stroke::new(k::MORE_RING_WIDTH, grey));
    }
    let visible = more.intersect(clip);
    if visible.is_positive() && ui.interact(visible, ui.scope_id().with(("more", i)), Sense::click()).clicked() {
        st.menu = Some((i, more.center()));
    }
    let grid = Rect::from_min_size(
        pos2(card.left() + z.left, top + k::PALETTE_GRID_TOP),
        vec2(COLUMNS as f32 * z.cell, ROWS as f32 * z.cell),
    );
    if palette.current {
        let ring = Stroke::new(k::CURRENT_RING, c(theme().accent1));
        p.rect_stroke(grid.expand(k::CURRENT_GAP), k::CURRENT_RADIUS, ring, StrokeKind::Middle);
    }
    palette_grid(ui, session, st, p, grid.min, (i, palette), "palette slot", clip, z.cell);
}

/// A palette's menu, left of its "more" button (`more` its middle), the arrow pointing right at
/// it.
fn palette_menu(ui: &mut Ui, session: &Session, st: &mut ColourUi, palette: u32, more: Pos2) {
    let actions = session.palette_actions(palette);
    let height = 2.0 * k::MENU_PAD + actions.len() as f32 * k::MENU_ROW;
    let screen = ui.ctx().content_rect();
    let tip = pos2(more.x - k::MORE_WIDTH / 2.0 - 1.5, more.y);
    let top =
        (more.y - height / 2.0).clamp(screen.top() + 10.0, (screen.bottom() - height - 10.0).max(screen.top() + 10.0));
    let menu = Rect::from_min_size(pos2(tip.x - k::MENU_ARROW - k::MENU_WIDTH, top), vec2(k::MENU_WIDTH, height));
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("palette menu"));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, menu);
    arrow(&p, [pos2(menu.right() - 0.5, tip.y - 13.0), tip, pos2(menu.right() - 0.5, tip.y + 13.0)]);
    let mut picked = None;
    for (n, action) in actions.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(menu.left(), menu.top() + k::MENU_PAD + n as f32 * k::MENU_ROW),
            vec2(k::MENU_WIDTH, k::MENU_ROW),
        );
        let icon =
            Rect::from_center_size(pos2(row.left() + k::MENU_ICON_X, row.center().y), vec2(k::MENU_ICON, k::MENU_ICON));
        icons::draw_on(&p, icon, action.icon(), c(theme().menu_label), c(theme().background3));
        p.text(
            pos2(row.left() + k::MENU_LABEL_X, row.center().y),
            Align2::LEFT_CENTER,
            action.label(),
            FontId::proportional(k::MENU_LABEL_SIZE),
            c(theme().menu_label),
        );
        let area = egui::Area::new(ui.scope_id().with(("palette action", n)))
            .constrain(false)
            .order(egui::Order::Tooltip)
            .fixed_pos(row.min);
        let clicked = area
            .show(ui.ctx(), |ui| ui.allocate_rect(Rect::from_min_size(row.min, row.size()), Sense::click()).clicked());
        if clicked.inner {
            picked = Some(*action);
        }
    }
    if let Some(action) = picked {
        st.menu = None;
        match action {
            PaletteAction::SetAsCurrent => session.select_palette(palette),
            PaletteAction::Rename => {
                let name = session.palettes().get(palette as usize).map(|p| p.name.clone()).unwrap_or_default();
                st.renaming = Some((palette, name));
            }
            PaletteAction::Share => share(session, st, palette),
            PaletteAction::Import => import(session, st),
            PaletteAction::Delete => st.confirm_delete = Some(palette),
        }
    } else if ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !menu.contains(at))) {
        st.menu = None;
    }
}

/// A menu's arrow from its card's edge (`[base, tip, base]`), filled and edged as the card.
fn arrow(p: &egui::Painter, [a, tip, b]: [Pos2; 3]) {
    p.add(Shape::convex_polygon(vec![a, tip, b], c(theme().background3), Stroke::NONE));
    let edge = Stroke::new(1.0, c(theme().popover_border));
    p.line_segment([a, tip], edge);
    p.line_segment([tip, b], edge);
}

/// Share: the palette's file, saved where the user says.
fn share(session: &Session, st: &mut ColourUi, palette: u32) {
    let Some(bytes) = session.palette_file(palette) else { return };
    let Some(path) = rfd::FileDialog::new()
        .set_file_name(session.palette_file_name(palette))
        .add_filter("Palette", &["palette"])
        .save_file()
    else {
        return;
    };
    if let Err(e) = std::fs::write(&path, bytes) {
        st.message = Some(format!("{} couldn't be saved: {e}", path.display()));
    }
}

/// Import: palette files from the system's picker, each a new palette at the top.
fn import(session: &Session, st: &mut ColourUi) {
    let Some(files) = rfd::FileDialog::new().add_filter("Palette", &["palette", "json"]).pick_files() else {
        return;
    };
    for file in files {
        let result = std::fs::read(&file)
            .map_err(|e| e.to_string())
            .and_then(|bytes| session.import_palette(bytes).map_err(|e| e.to_string()));
        if let Err(e) = result {
            st.message = Some(format!("{} couldn't be imported: {e}", file.display()));
        }
    }
    st.scroll = 0.0;
}

/// A held slot's menu above it (`at` its top middle), the arrow pointing down at it: Delete.
fn slot_menu(ui: &mut Ui, session: &Session, st: &mut ColourUi, palette: u32, slot: u32, at: Pos2) {
    let height = 2.0 * k::MENU_PAD + k::MENU_ROW;
    let screen = ui.ctx().content_rect();
    let left =
        crate::ui::within(at.x - k::MENU_WIDTH / 2.0, screen.left() + 10.0, screen.right() - k::MENU_WIDTH - 10.0);
    let menu = Rect::from_min_size(pos2(left, at.y - k::MENU_ARROW - height), vec2(k::MENU_WIDTH, height));
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("slot menu"));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, menu);
    arrow(&p, [pos2(at.x - 13.0, menu.bottom() - 0.5), at, pos2(at.x + 13.0, menu.bottom() - 0.5)]);
    let row = Rect::from_min_size(pos2(menu.left(), menu.top() + k::MENU_PAD), vec2(k::MENU_WIDTH, k::MENU_ROW));
    let icon =
        Rect::from_center_size(pos2(row.left() + k::MENU_ICON_X, row.center().y), vec2(k::MENU_ICON, k::MENU_ICON));
    icons::draw_on(&p, icon, icons::Icon::Trash, c(theme().menu_label), c(theme().background3));
    let label = pos2(row.left() + k::MENU_LABEL_X, row.center().y);
    p.text(label, Align2::LEFT_CENTER, "Delete", FontId::proportional(k::MENU_LABEL_SIZE), c(theme().menu_label));
    let area = egui::Area::new(ui.scope_id().with("slot delete"))
        .constrain(false)
        .order(egui::Order::Tooltip)
        .fixed_pos(row.min);
    let clicked =
        area.show(ui.ctx(), |ui| ui.allocate_rect(Rect::from_min_size(row.min, row.size()), Sense::click()).clicked());
    if clicked.inner {
        session.clear_palette_slot(palette, slot);
        st.slot_menu = None;
    } else if ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !menu.contains(at))) {
        st.slot_menu = None;
    }
}

/// The tab bar: each tab's icon and label, the page shown lit. Returns whether Pick took up the
/// pipette.
fn tab_bar(ui: &mut Ui, session: &Session, p: &egui::Painter, card: Rect, z: &ColourSizes, shown: ColourTab) -> bool {
    let mut picked = false;
    for (i, tab) in k::colour_tabs().into_iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(card.left() + i as f32 * z.tab_width, card.bottom() - k::TAB_BAR),
            vec2(z.tab_width, k::TAB_BAR),
        );
        let colour = c(if tab == shown { theme().panel_title } else { theme().tab_text });
        let icon =
            Rect::from_center_size(pos2(r.center().x, r.top() + k::TAB_ICON_MID), vec2(k::TAB_ICON, k::TAB_ICON));
        icons::draw_on(p, icon, tab.icon(), colour, c(theme().background3));
        p.text(
            pos2(r.center().x, r.top() + k::TAB_LABEL_MID),
            Align2::CENTER_CENTER,
            tab.label(),
            FontId::proportional(k::TAB_LABEL_SIZE),
            colour,
        );
        if ui.interact(r, ui.scope_id().with(("colour tab", i)), Sense::click()).clicked()
            && session.select_colour_tab(tab)
        {
            picked = true;
        }
    }
    picked
}
