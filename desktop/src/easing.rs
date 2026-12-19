//! The easing popover in egui: the picked key's curve kind (a tap on the chosen one opens its menu:
//! Set as Default, Copy, Paste), its graph with the custom curve's points, the mode segments and
//! the settings card (the custom curve's Allow Overshoot). What each control does is the core's.

use crate::ui::theme;
use egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use tooncraft_core::{EasingSetting, EasingView, Session};

use crate::scroll::ScrollList;
use crate::ui::{c, popover_card, semibold};

/// The popover's content: the list's part, the graph's and the card's widths, its height.
const LIST_W: f32 = 148.0;
const GRAPH_W: f32 = 335.0;
const CARD_W: f32 = 235.0;
const HEIGHT: f32 = 321.0;
/// The kinds' menu: its width.
const MENU_W: f32 = 200.0;
/// The custom curve's Allow Overshoot row.
const SWITCH_ROW: f32 = 40.0;

/// Shows the popover above `anchor` (the curves button's top middle); returns its card, or none
/// when no key is picked any more.
pub fn show(ui: &mut Ui, session: &Session, anchor: Pos2, screen: Rect) -> Option<Rect> {
    let view = session.easing()?;
    let width = LIST_W + if view.has_graph { GRAPH_W } else { 0.0 } + CARD_W;
    // kept on the screen, with a little room at each side when it fits
    let lo = screen.left() + 10.0;
    let hi = (screen.right() - 10.0 - width).max(lo);
    let left = (anchor.x - width / 2.0).clamp(lo, hi);
    let r = Rect::from_min_size(pos2(left, anchor.y - HEIGHT - 14.0), vec2(width, HEIGHT));
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("easing popover"));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, r);
    p.text(r.min + vec2(26.0, 14.0), Align2::LEFT_TOP, "Easing Curve", semibold(20.0), c(theme().foreground));
    // the kinds
    let kinds = tooncraft_core::easing_kinds();
    let list = Rect::from_min_size(r.min + vec2(14.0, 52.0), vec2(120.0, 256.0));
    let list_p = p.with_clip_rect(list);
    let id = ui.scope_id().with("easing kinds");
    let offset: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    let most = kinds.len() as f32 * 30.0 - list.height();
    let offset =
        crate::scroll::list(ScrollList::EasingKinds, list, most, ui.rect_contains_pointer(list)).show(ui, offset);
    ui.data_mut(|d| d.insert_temp(id, offset));
    // the menu a tap on the chosen kind opens, where it opened (none: shut)
    let menu_id = ui.scope_id().with("easing menu");
    let mut menu: Option<Pos2> = ui.data(|d| d.get_temp(menu_id)).flatten();
    for (i, name) in kinds.iter().enumerate() {
        let row =
            Rect::from_min_size(pos2(list.left(), list.top() + i as f32 * 30.0 - offset), vec2(list.width(), 30.0));
        if row.bottom() < list.top() || row.top() > list.bottom() {
            continue;
        }
        let chosen = i as u32 == view.kind;
        if chosen {
            list_p.rect_filled(row.shrink2(vec2(1.0, 2.0)), 5.6, c(theme().accent2));
        }
        list_p.text(
            pos2(row.left() + 14.0, row.center().y),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(18.0),
            if chosen { c(theme().selected_foreground) } else { c(theme().tab_text) },
        );
        let hit = row.intersect(list);
        if hit.height() > 0.0 && ui.interact(hit, ui.scope_id().with(("easing kind", i)), Sense::click()).clicked() {
            if chosen {
                menu = if menu.is_some() { None } else { Some(pos2(row.right(), row.center().y)) };
            } else {
                session.set_easing_kind(i as u32);
                menu = None;
            }
        }
    }
    let mut x = r.left() + LIST_W;
    let looks = tooncraft_core::easing_looks(&view);
    if view.has_graph {
        let sq = Rect::from_min_size(pos2(x + 63.0, r.top() + 34.0), vec2(212.0, 212.0));
        graph(ui, session, &p, sq, &view);
        // the preview: a dot rising through the curve's values, over and over
        let v = tooncraft_core::easing_preview_at(&view, (ui.input(|i| i.time) * 1000.0) as u64);
        p.circle_filled(
            pos2(sq.right() + looks.dot_x, sq.bottom() - v * sq.height()),
            looks.dot / 2.0,
            c(theme().accent2),
        );
        ui.ctx().request_repaint();
        if view.has_mode {
            let modes = tooncraft_core::easing_modes();
            let labels: Vec<&str> = modes.iter().map(String::as_str).collect();
            let seg = Rect::from_min_size(pos2(x + 14.0, r.top() + 274.0), vec2(307.0, 32.0));
            if let Some(i) = crate::popovers::segmented_on(ui, &p, seg, &labels, view.mode as usize, "easing mode") {
                session.set_easing_mode(i as u32);
            }
        }
        x += GRAPH_W;
    }
    let card = Rect::from_min_size(
        pos2(x + looks.card_x, r.top() + looks.card_top),
        vec2(looks.card_width, looks.card_height),
    );
    self::card(ui, session, &p, card, &view);
    if let Some(at) = menu {
        menu = kinds_menu(ui, session, at);
    }
    ui.data_mut(|d| d.insert_temp(menu_id, menu));
    Some(r)
}

/// The chosen kind's menu beside its row (`at`: the row's right edge and middle): Set as Default,
/// Copy, Paste as the core offers them, placed and laid as the core says. Stays open (its place)
/// until a row is picked or a press lands outside it.
fn kinds_menu(ui: &mut Ui, session: &Session, at: Pos2) -> Option<Pos2> {
    let items = session.easing_menu();
    let b = tooncraft_core::chrome::side_menu_card(at.x, at.y, MENU_W, items.len() as u32);
    let r = Rect::from_min_size(pos2(b.x, b.y), vec2(b.width, b.height));
    let s = tooncraft_core::chrome::chrome_sizes();
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("easing menu card"));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, r);
    for (k, a) in items.iter().enumerate() {
        let top = r.top() + s.action_menu_pad + k as f32 * s.menu_row;
        let row = Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), s.menu_row));
        p.text(
            pos2(row.left() + s.action_label_x, row.center().y),
            Align2::LEFT_CENTER,
            tooncraft_core::easing_action_label(*a),
            FontId::proportional(16.0),
            c(theme().foreground),
        );
        let hit = egui::Area::new(ui.scope_id().with(("easing menu row", k)))
            .order(egui::Order::Tooltip)
            .fixed_pos(row.min)
            .show(ui.ctx(), |ui| ui.allocate_rect(Rect::from_min_size(row.min, row.size()), Sense::click()))
            .inner;
        if hit.clicked() {
            session.easing_action(*a);
            return None;
        }
    }
    let pressed_outside =
        ui.input(|i| i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|q| !r.contains(q)));
    if pressed_outside { None } else { Some(at) }
}

/// The curve's square: its grid and edge, the curve, its end points, and the custom curve's two
/// points to drag.
fn graph(ui: &mut Ui, session: &Session, p: &egui::Painter, sq: Rect, view: &EasingView) {
    for k in 1..4 {
        let t = k as f32 / 4.0;
        let grid = Stroke::new(1.0, c(theme().graph_grid));
        p.line_segment(
            [pos2(sq.left() + sq.width() * t, sq.top()), pos2(sq.left() + sq.width() * t, sq.bottom())],
            grid,
        );
        p.line_segment(
            [pos2(sq.left(), sq.top() + sq.height() * t), pos2(sq.right(), sq.top() + sq.height() * t)],
            grid,
        );
    }
    p.rect_stroke(sq, 0, Stroke::new(1.0, c(theme().outline)), egui::StrokeKind::Inside);
    let at = |t: f32, v: f32| pos2(sq.left() + sq.width() * t, sq.bottom() - sq.height() * v);
    let n = view.curve.len().max(2) - 1;
    let pts: Vec<Pos2> = view.curve.iter().enumerate().map(|(i, v)| at(i as f32 / n as f32, *v)).collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.0, c(theme().curve))));
    for end in [at(0.0, 0.0), at(1.0, 1.0)] {
        let d = 4.0;
        p.add(egui::Shape::convex_polygon(
            vec![end + vec2(0.0, -d), end + vec2(d, 0.0), end + vec2(0.0, d), end + vec2(-d, 0.0)],
            c(theme().curve),
            Stroke::NONE,
        ));
    }
    if !view.is_custom {
        return;
    }
    let [x1, y1, x2, y2] = [0, 1, 2, 3].map(|i| view.controls.get(i).copied().unwrap_or(0.0));
    let handles = [(at(0.0, 0.0), at(x1, y1)), (at(1.0, 1.0), at(x2, y2))];
    for (i, (from, knob)) in handles.iter().enumerate() {
        p.line_segment([*from, *knob], Stroke::new(1.0, c(theme().secondary_label)));
        p.circle_stroke(*knob, 6.0, Stroke::new(2.0, c(theme().curve)));
        let response = ui.interact(
            Rect::from_center_size(*knob, vec2(24.0, 24.0)),
            ui.scope_id().with(("easing knob", i)),
            Sense::drag(),
        );
        if response.dragged()
            && let Some(m) = response.interact_pointer_pos()
        {
            let (tx, ty) = ((m.x - sq.left()) / sq.width(), (sq.bottom() - m.y) / sq.height());
            let overshoot = view.overshoot;
            if i == 0 {
                session.set_easing_controls(tx, ty, x2, y2, overshoot);
            } else {
                session.set_easing_controls(x1, y1, tx, ty, overshoot);
            }
        }
    }
}

/// The settings card: the kind's sliders (and the custom curve's presets).
fn card(ui: &mut Ui, session: &Session, p: &egui::Painter, r: Rect, view: &EasingView) {
    p.rect_filled(r, 10.0, c(theme().row));
    let mut y = r.top() + 14.0;
    // the custom curve's Allow Overshoot first
    if view.is_custom {
        let line = Rect::from_min_size(pos2(r.left(), y - 6.0), vec2(r.width(), SWITCH_ROW));
        p.text(
            pos2(line.left() + 14.0, line.center().y),
            Align2::LEFT_CENTER,
            "Allow Overshoot",
            FontId::proportional(16.0),
            c(theme().foreground),
        );
        let sw = Rect::from_min_size(pos2(line.right() - 14.0 - 51.0, line.center().y - 15.5), vec2(51.0, 31.0));
        let round = sw.height() / 2.0;
        p.rect_filled(sw, round, c(if view.overshoot { theme().accent1 } else { theme().toggle_off }));
        let kx = if view.overshoot { sw.right() - round } else { sw.left() + round };
        p.circle_filled(pos2(kx, sw.center().y), round - 2.0, egui::Color32::WHITE);
        if ui.interact(sw, ui.scope_id().with("easing overshoot"), Sense::click()).clicked() {
            session.set_easing_overshoot(!view.overshoot);
        }
        y += SWITCH_ROW;
    }
    let mut row = |label: &str, shown: String, t: f32, setting: EasingSetting, most: f32, whole: bool| {
        p.text(
            pos2(r.left() + 12.0, y + 8.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(16.0),
            c(theme().foreground),
        );
        // the value types (a tap on it), as on every inspector slider: what was typed is read in
        // its units
        let field = Rect::from_min_max(pos2(r.right() - 13.5 - 80.0, y), pos2(r.right() - 13.5, y + 16.0));
        let look = (FontId::proportional(16.0), c(theme().foreground));
        let id = ui.scope_id().with(("easing value", label.to_owned()));
        if let Some(typed) = crate::properties::typed_value(ui, p, field, &shown, look, id) {
            session.type_easing_setting(setting, typed);
        }
        let track = Rect::from_min_max(pos2(r.left() + 20.0, y + 24.0), pos2(r.right() - 20.0, y + 28.0));
        let response = ui.interact(
            track.expand2(vec2(8.0, 12.0)),
            ui.scope_id().with(("easing slider", label.to_owned())),
            Sense::click_and_drag(),
        );
        if (response.dragged() || response.clicked())
            && let Some(at) = response.interact_pointer_pos()
        {
            let v = ((at.x - track.left()) / track.width()).clamp(0.0, 1.0);
            let value = if whole { 1.0 + v * (most - 1.0) } else { v * most };
            session.set_easing_setting(setting, value);
        }
        let tx = track.left() + track.width() * t.clamp(0.0, 1.0);
        p.rect_filled(track, 2, c(theme().slider_track));
        p.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, c(theme().slider_fill));
        p.circle_filled(pos2(tx, track.center().y), 9.0, c(theme().slider_fill));
        y += 56.0;
    };
    let percent = |v: f32| format!("{}%", (v * 100.0).round() as i32);
    let count_t = |v: u32, most: u32| (v.saturating_sub(1)) as f32 / (most.max(2) - 1) as f32;
    if view.has_intensity {
        row(
            "Intensity",
            percent(view.intensity),
            view.intensity / view.most_intensity,
            EasingSetting::Intensity,
            view.most_intensity,
            false,
        );
    }
    if view.is_bounce {
        row("Bounciness", percent(view.bounciness), view.bounciness, EasingSetting::Bounciness, 1.0, false);
        row("First Bounce", percent(view.first_bounce), view.first_bounce, EasingSetting::FirstBounce, 1.0, false);
    }
    if view.is_loop {
        let t = count_t(view.looped, view.most_looped);
        row(
            "Previous Keyframes",
            view.looped.to_string(),
            t,
            EasingSetting::PreviousKeyframes,
            view.most_looped as f32,
            true,
        );
    }
    if !view.is_loop {
        let t = count_t(view.step, view.most_step);
        row("Step", view.step.to_string(), t, EasingSetting::Step, view.most_step as f32, true);
    }
    if view.is_custom {
        for (i, name) in tooncraft_core::easing_presets().iter().enumerate() {
            let line = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), 30.0));
            p.text(
                pos2(line.left() + 14.0, line.center().y),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(16.0),
                c(theme().foreground),
            );
            if ui.interact(line, ui.scope_id().with(("easing preset", i)), Sense::click()).clicked() {
                session.set_easing_preset(i as u32);
            }
            y += 30.0;
        }
    }
}
