//! The Properties panel's effects in egui: the Effects card (a row per effect with its badge,
//! name and eye; tap to select, swipe right to select beside it, swipe left for Delete, hold and
//! drag to reorder, "+" for the Add Effect page), the selected
//! effect's settings card, and the Add Effect page. What each control does is the core's.

use crate::ui::theme;
use egui::{Align2, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use tooncraft_core::chrome;
use tooncraft_core::chrome::cards as k;
use tooncraft_core::editor::effect_menu::EffectAction;
use tooncraft_core::editor::{EffectControl, EffectInfo, EffectRowKind};
use tooncraft_core::{LayerList, Session};

use crate::icons::Icon;
use crate::ui::{Typed, UiState, bold, c, semibold};

/// The card list's row height, and the header above it.
const ROW: f32 = k::EFFECT_ROW;
/// An effect's row: inset from the card's sides, its corners rounded.
const ROW_INSET: f32 = 2.0;
const ROW_RADIUS: u8 = 8;
const HEADER: f32 = k::CARD_HEADER;

/// The effect's badge: a round disc with its kind's icon (our own drawings) in it.
fn badge(p: &egui::Painter, at: egui::Pos2, kind: i64) {
    let z = tooncraft_core::effect_page_sizes();
    p.circle_filled(at, z.badge / 2.0, c(theme().effect_disc));
    if let Some(icon) = tooncraft_core::icons::effect_icon(kind) {
        let r = Rect::from_center_size(at, vec2(z.badge_icon, z.badge_icon));
        crate::icons::draw_on(p, r, icon, c(theme().accent1), c(theme().effect_disc));
    }
}

/// An effect row's ground: the selected one in the accent, those selected beside it in the second
/// selection colour.
fn ground_of(e: &EffectInfo) -> u32 {
    if e.selected {
        theme().row_selected
    } else if e.secondary {
        theme().row_secondary
    } else {
        theme().effect_row
    }
}

/// Effect `e`'s row in `r`: a rounded strip inset from the card's sides, the badge, with `name` the
/// name (not while it is being typed) and, with `eye`, the eye's picture (where it takes no press: a
/// lifted, swiped or dragged row).
fn paint_row(p: &egui::Painter, r: Rect, e: &EffectInfo, name: bool, eye: bool) {
    let ground = ground_of(e);
    let ink = crate::ui::ink_on(ground);
    p.rect_filled(r.shrink2(vec2(ROW_INSET, 0.0)), ROW_RADIUS, c(ground));
    badge(p, pos2(r.left() + 26.0, r.center().y), e.kind);
    if name {
        let name_colour = if e.visible { c(ink) } else { c(ink).gamma_multiply(0.5) };
        let at = pos2(r.left() + k::EFFECT_NAME_X, r.center().y);
        p.text(at, Align2::LEFT_CENTER, &e.name, FontId::proportional(15.0), name_colour);
    }
    if eye {
        let icon = if e.visible { Icon::Eye } else { Icon::EyeClosed };
        let at = Rect::from_center_size(pos2(r.right() - 25.0, r.center().y), vec2(38.0, 38.0));
        crate::icons::draw_on(p, at, icon, c(ink), c(ground));
    }
}

/// The Effects card and, under it, the selected effect's settings card, from `top`; returns
/// the bottom of what it drew.
pub fn cards(ui: &mut Ui, session: &Session, state: &mut UiState, left: f32, top: f32, width: f32, row: bool) -> f32 {
    let p = ui.painter().clone();
    let list = session.effects(row);
    let height = k::effects_card_height(list.len() as u32);
    let card = Rect::from_min_size(pos2(left, top), vec2(width, height));
    crate::properties::card(&p, card, "Effects");
    let plus = Rect::from_center_size(
        pos2(card.right() - k::CARD_ADD_RIGHT, card.top() + HEADER / 2.0),
        vec2(k::CARD_ADD_BOX, k::CARD_ADD_BOX),
    );
    crate::icons::draw_on(&p, plus, Icon::Add, c(theme().card_glyph), c(theme().card));
    if ui.interact(plus, ui.scope_id().with(("effects add", row)), Sense::click()).clicked() {
        state.effects_page = true;
        state.effect_search.clear();
        state.effect_scroll = 0.0;
    } else {
        // a tap on the header (beside the "+"): its menu, pointing at the title
        let header = Rect::from_min_max(card.min, pos2(plus.left(), card.top() + HEADER));
        if ui.interact(header, ui.scope_id().with(("effects header", row)), Sense::click()).clicked() {
            let at = pos2(card.left() + k::EFFECT_MENU_HEADER_X, card.top() + HEADER / 2.0);
            state.effect_menu = Some(EffectMenuAt { row, header: true, anchor: at });
        }
    }
    // the rows, where a drag puts them: a tap selects one (the selected one: its menu), one swiped
    // to the right joins the selected ones (or leaves them), to the left uncovers Delete, and one
    // held lifts to be dragged elsewhere (the eyes and a name being typed take their own presses)
    let kind = if row { LayerList::RowEffects } else { LayerList::Effects };
    let area = crate::reorder::ListArea {
        list: kind,
        origin: pos2(left, top + HEADER),
        width,
        visible: ROW * list.len() as f32,
        scrolled: 0.0,
    };
    let view = area.view(ui, session);
    let swipes = crate::reorder::swipe_views(ui, session);
    let row_at =
        |i: usize| Rect::from_min_size(pos2(left, area.top(view.as_ref(), i, i as f32 * ROW)), vec2(width, ROW));
    let eye_of = |r: Rect| Rect::from_center_size(pos2(r.right() - 25.0, r.center().y), vec2(38.0, 38.0));
    let renaming_id = state.effect_rename.as_ref().filter(|(r2, _, _)| *r2 == row).map(|(_, id, _)| *id);
    let renaming_at = |e: &EffectInfo| renaming_id == Some(e.id);
    let rows: Vec<Option<Rect>> = (0..list.len()).map(|i| Some(row_at(i))).collect();
    // the eyes take their own presses, but where a row's Delete shows
    let out: Vec<usize> =
        swipes.iter().filter(|s| s.list == kind && s.offset < 0.0).map(|s| s.index as usize).collect();
    let mut blocked: Vec<Rect> =
        rows.iter().enumerate().filter(|(i, _)| !out.contains(i)).filter_map(|(_, r)| r.map(eye_of)).collect();
    blocked.extend(list.iter().zip(&rows).filter(|(e, _)| renaming_at(e)).filter_map(|(_, r)| *r));
    if let Some(i) = area.input(ui, session, state, &rows, &blocked)
        && let Some(e) = list.get(i)
    {
        // a tap on the selected effect opens its menu, pointing at the row's left edge
        if e.selected {
            state.effect_menu = Some(EffectMenuAt { row, header: false, anchor: pos2(left, row_at(i).center().y) });
        } else {
            session.select_effect(Some(e.id));
        }
    }
    // a row pressed swipes or drags: the cards don't scroll with it
    if state.list_press.is_some_and(|(l, _)| l == kind) {
        crate::properties::claim_panel_press(ui);
    }
    for (i, e) in list.iter().enumerate() {
        let r = row_at(i);
        let ground = ground_of(e);
        let ink = crate::ui::ink_on(ground);
        let renaming = renaming_at(e);
        match view.as_ref().filter(|v| v.index as usize == i) {
            // its place stays empty while its picture is dragged
            Some(v) if !v.in_place => continue,
            Some(v) if v.scale != 1.0 => {
                paint_row(&area.lifted(ui, r, v.scale), r, e, true, true);
                continue;
            }
            _ => {}
        }
        // swiped: the row moved right over the strip behind it, or left off its Delete
        let (shift, actions) = crate::reorder::shift_of(view.as_ref(), &swipes, kind, i);
        if shift != 0.0 {
            if shift > 0.0 {
                crate::reorder::swipe_strip(&p, r.shrink2(vec2(ROW_INSET, 0.0)), shift);
            }
            crate::reorder::action_strip(&p, r, shift, &actions);
            paint_row(&p, r.translate(vec2(shift, 0.0)), e, true, true);
            continue;
        }
        paint_row(&p, r, e, !renaming, false);
        let eye = eye_of(r);
        // Rename: the name typed in place, kept when typing ends
        if renaming {
            let field = Rect::from_min_max(
                pos2(r.left() + k::EFFECT_NAME_X, r.top() + 6.0),
                pos2(eye.left() - 4.0, r.bottom() - 6.0),
            );
            let name_colour = if e.visible { c(ink) } else { c(ink).gamma_multiply(0.5) };
            let mut done = Typed::Going;
            if let Some((_, _, typed)) = state.effect_rename.as_mut() {
                let edit = ui.put(
                    field,
                    egui::TextEdit::singleline(typed)
                        .font(FontId::proportional(15.0))
                        .text_color(name_colour)
                        .margin(egui::Margin::ZERO)
                        .frame(egui::Frame::NONE)
                        .align(egui::Align2::LEFT_CENTER),
                );
                done = crate::ui::typing(ui, &edit, typed);
            }
            if done != Typed::Going
                && let Some((r2, id, typed)) = state.effect_rename.take()
                && done == Typed::Kept
            {
                session.rename_effect(r2, id, typed);
            }
        }
        let icon = if e.visible { Icon::Eye } else { Icon::EyeClosed };
        let painter = ui.painter().clone();
        if crate::ui::row_icon_button(ui, &painter, eye, (icon, ink, ground), &format!("effect eye {}", e.id)).clicked()
        {
            session.set_effect_visible(row, e.id, !e.visible);
        }
    }
    if let Some(v) = &view
        && let Some((rect, painter)) = area.preview(ui, v)
        && let Some(e) = list.get(v.index as usize)
    {
        paint_row(&painter, rect, e, true, true);
        crate::reorder::count_badge(&painter, rect, v.count);
    }
    if state.effect_menu.is_some_and(|m| m.row == row) {
        effect_menu(ui, session, state);
    }
    let mut bottom = card.bottom();
    for settings in session.effect_cards(row) {
        bottom = settings_card(ui, session, state, (left, k::next_card_top(bottom), width), row, &settings);
    }
    bottom
}

/// Where the Effects card's menu is open: the row's (the selected effect's) or the header's, its
/// arrow's tip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectMenuAt {
    pub row: bool,
    pub header: bool,
    pub anchor: egui::Pos2,
}

/// The Effects card's menu left of the panel: Rename, Copy, Paste, Deselect | Delete | Rasterize
/// Effects from the selected effect's row, Paste | Rasterize Effects from the header (what applies,
/// the core's), each with its icon; closed by a pick or a press outside it.
fn effect_menu(ui: &mut Ui, session: &Session, state: &mut UiState) {
    use tooncraft_core::chrome::{EDITOR_MENU_ICON_X, MENU_GAP, MENU_LABEL_X, MENU_PAD};
    use tooncraft_core::editor::effect_menu as fx;
    let Some(at) = state.effect_menu else { return };
    let groups = session.effect_menu(at.row, at.header);
    let rows: usize = groups.iter().map(Vec::len).sum();
    if rows == 0 {
        state.effect_menu = None;
        return;
    }
    let viewport = ui.ctx().content_rect();
    // Effects is drawn in the Properties cards column. Constrain horizontal placement to that
    // column, while retaining the full editor height so menus near its top or bottom can flip
    // around the tapped row without being clipped by the scrolled cards viewport.
    let column = ui.max_rect();
    let screen = Rect::from_min_max(pos2(column.left(), viewport.top()), pos2(column.right(), viewport.bottom()));
    let (n, m) = (groups.len() as u32, rows as u32);
    let height = 2.0 * MENU_PAD + m as f32 * k::EFFECT_MENU_ROW
        + n.saturating_sub(1) as f32 * (2.0 * MENU_GAP + 1.0);
    // Properties is on the tool side: the Effects menu opens into the panel, not across the
    // canvas. Use the shared panel-menu placement so its arrow stays attached to the tapped row.
    let source = tooncraft_core::alert::Bounds {
        x: at.anchor.x - screen.left(),
        y: at.anchor.y - screen.top(),
        width: 0.0,
        height: 0.0,
    };
    let place = chrome::panel_menu(
        chrome::PanelMenuKind::Layer,
        source,
        height,
        screen.width(),
        screen.height(),
        !session.appearance().left_handed,
    );
    let card = Rect::from_min_size(
        screen.min + vec2(place.card.x, place.card.y),
        vec2(place.card.width, place.card.height),
    );
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("effect menu"));
    let p = ui.ctx().layer_painter(layer).with_clip_rect(viewport);
    crate::ui::popover_card(&p, card);
    let tip = screen.min + vec2(place.tip_x, place.tip_y);
    let points_right = place.arrow == chrome::ArrowPoints::Right;
    crate::ui::side_arrow(&p, card, tip, 13.0, points_right);
    let mut y = card.top() + MENU_PAD;
    let mut picked = None;
    for (g, group) in groups.iter().enumerate() {
        if g > 0 {
            y += MENU_GAP;
            p.line_segment([pos2(card.left(), y), pos2(card.right(), y)], Stroke::new(1.0, c(theme().separator)));
            y += MENU_GAP + 1.0;
        }
        for action in group {
            let line = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), k::EFFECT_MENU_ROW));
            let side = k::EFFECT_MENU_ICON;
            let icon_box =
                Rect::from_center_size(pos2(card.left() + EDITOR_MENU_ICON_X, line.center().y), vec2(side, side));
            let icon = fx::effect_action_icon(*action);
            crate::icons::draw_on(&p, icon_box, icon, c(theme().menu_label), c(theme().background3));
            let label_at = pos2(card.left() + MENU_LABEL_X, line.center().y);
            let label = fx::effect_action_label(*action);
            p.text(label_at, Align2::LEFT_CENTER, label, FontId::proportional(16.5), c(theme().menu_label));
            let area = egui::Area::new(ui.scope_id().with(("effect menu row", format!("{action:?}"))))
                .constrain(false)
                .order(egui::Order::Foreground)
                .fixed_pos(line.min);
            if area.show(ui.ctx(), |ui| ui.allocate_rect(line, Sense::click()).clicked()).inner {
                picked = Some(*action);
            }
            y += k::EFFECT_MENU_ROW;
        }
    }
    match picked {
        Some(EffectAction::Rename) => {
            state.effect_menu = None;
            let name = session.effects(at.row).into_iter().find(|e| e.selected).map(|e| (e.id, e.name));
            state.effect_rename = name.map(|(id, n)| (at.row, id, n));
        }
        Some(action) => {
            state.effect_menu = None;
            session.effect_action(at.row, action);
        }
        None => {
            if crate::menu_guard::beside(ui, card) {
                state.effect_menu = None;
            }
        }
    }
}

/// A card of settings rows at `left`, `top`, `width` (an effect's, or a path layer's): its title
/// and rows. Returns its bottom.
pub fn settings_card(
    ui: &mut Ui,
    session: &Session,
    state: &mut UiState,
    (left, top, width): (f32, f32, f32),
    row: bool,
    settings: &tooncraft_core::editor::EffectCard,
) -> f32 {
    let p = ui.painter().clone();
    let rows_height: f32 = settings.rows.iter().map(|r| r.height).sum();
    // an untitled card (a path layer's Corner Radius) has no header, a little room round its rows
    let (head, end) = if settings.title.is_empty() { (8.0, 4.0) } else { (k::CARD_HEADER, 0.0) };
    let r = Rect::from_min_size(pos2(left, top), vec2(width, head + rows_height + end));
    crate::properties::card(&p, r, &settings.title);
    let mut y = r.top() + head;
    for spec in &settings.rows {
        let line = Rect::from_min_size(pos2(left, y), vec2(width, spec.height));
        setting_row(ui, session, state, line, row, settings.id, spec);
        y += spec.height;
    }
    r.bottom()
}

/// One row of a settings card.
pub(crate) fn setting_row(
    ui: &mut Ui,
    session: &Session,
    state: &mut UiState,
    r: Rect,
    row: bool,
    id: u64,
    spec: &tooncraft_core::editor::EffectRow,
) {
    let p = ui.painter().clone();
    let middle = r.top() + k::ROW_MIDDLE;
    let key = ui.scope_id().with(("effect setting", id, format!("{:?}", spec.control)));
    match &spec.kind {
        EffectRowKind::Slider { value, min, max, text, bipolar, unit } => {
            let span = (max - min).max(1e-6);
            let t = ((value - min) / span).clamp(0.0, 1.0);
            let from = if *bipolar { ((0.0 - min) / span).clamp(0.0, 1.0) } else { 0.0 };
            let written = crate::properties::Written { text, unit: *unit, min: *min, max: *max };
            if let Some(t) = crate::properties::slider_row(ui, r, &spec.label, written, (t, from), key) {
                session.set_effect_number(row, id, spec.control, min + t * span);
            }
        }
        EffectRowKind::Toggle { on } => {
            crate::properties::row_label(&p, r, k::ROW_MIDDLE, &spec.label);
            let switch = crate::properties::switch_rect(r);
            if crate::properties::toggle(ui, switch, *on, key) {
                session.set_effect_flag(row, id, spec.control, !on);
            }
        }
        EffectRowKind::Colour { r: red, g, b, a, stops, .. } => {
            let well_at = pos2(r.right() - k::ROW_PAD - 15.0, middle);
            crate::properties::row_label(&p, r, k::ROW_MIDDLE, &spec.label);
            if stops.is_empty() {
                // a round well: a checker's two halves under the colour, so its alpha shows
                crate::gradient::checker_disc(&p, well_at, 15.0);
                let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                let fill = egui::Color32::from_rgba_unmultiplied(byte(*red), byte(*g), byte(*b), byte(*a));
                p.circle_filled(well_at, 15.0, fill);
            } else {
                // a gradient: its colours evenly spaced across the well at 45°, over the checker
                crate::gradient::well(&p, well_at, 15.0, stops, true);
            }
            p.circle_stroke(well_at, 15.0, Stroke::new(1.0, c(theme().field_border)));
            let well = Rect::from_center_size(well_at, vec2(36.0, 36.0));
            if ui.interact(well, key, Sense::click()).clicked() && session.edit_card_colour(row, id, spec.control) {
                state.popover = Some(crate::ui::Popover::Colour);
                state.popover_anchor = pos2(well_at.x, well_at.y - 15.0);
            }
        }
        EffectRowKind::Choice { options, chosen } => {
            let value = options.get(*chosen as usize).cloned().unwrap_or_default();
            crate::properties::choice_row(&p, r, &spec.label, &value);
            let response = ui.interact(r, key, Sense::click());
            // the row pushes its list's page over the panel (the Typeface row its own, its list
            // long, each name in its own font)
            if response.clicked() {
                if spec.control == EffectControl::TextTypeface {
                    state.typeface_page = true;
                } else {
                    state.choice_page = Some((row, id, spec.control));
                }
                state.blend_scroll = None;
            }
        }
        EffectRowKind::Number { value, text } => {
            crate::properties::row_label(&p, r, k::ROW_MIDDLE, &spec.label);
            let field = Rect::from_min_size(pos2(r.right() - k::ROW_PAD - 110.0, middle - 16.0), vec2(110.0, 32.0));
            p.rect_filled(field, 8, c(theme().field));
            p.rect_stroke(field, 8, Stroke::new(1.0, c(theme().field_border)), egui::StrokeKind::Inside);
            let editing = state.effect_number.as_ref().is_some_and(|(k, _)| *k == spec.control);
            if editing {
                let mut done = Typed::Going;
                if let Some((_, typed)) = state.effect_number.as_mut() {
                    let edit = ui.put(
                        field.shrink2(vec2(8.0, 4.0)),
                        egui::TextEdit::singleline(typed).font(FontId::proportional(15.0)).frame(egui::Frame::NONE),
                    );
                    done = crate::ui::typing(ui, &edit, typed);
                }
                if done != Typed::Going
                    && let Some((control, typed)) = state.effect_number.take()
                    && done == Typed::Kept
                    && let Ok(v) = typed.trim().replace(',', ".").parse::<f32>()
                {
                    session.set_effect_number(row, id, control, v);
                }
            } else {
                p.text(
                    pos2(field.right() - 10.0, field.center().y),
                    Align2::RIGHT_CENTER,
                    text,
                    FontId::proportional(15.0),
                    c(theme().foreground),
                );
                if ui.interact(field, key, Sense::click()).clicked() {
                    state.effect_number = Some((spec.control, format!("{value}")));
                }
            }
        }
        EffectRowKind::Text { text, editable } => {
            crate::properties::row_label(&p, r, k::ROW_MIDDLE, &spec.label);
            let value =
                Rect::from_min_max(pos2(r.center().x, middle - 15.5), pos2(r.right() - k::ROW_PAD, middle + 15.5));
            let editing = state.effect_text.as_ref().is_some_and(|(k, _)| *k == spec.control);
            if editing {
                let mut done = Typed::Going;
                if let Some((_, typed)) = state.effect_text.as_mut() {
                    let edit = ui.put(
                        value,
                        egui::TextEdit::singleline(typed)
                            .font(FontId::proportional(15.0))
                            .align(Align2::RIGHT_CENTER)
                            .frame(egui::Frame::NONE),
                    );
                    done = crate::ui::typing(ui, &edit, typed);
                }
                if done != Typed::Going
                    && let Some((control, typed)) = state.effect_text.take()
                    && done == Typed::Kept
                {
                    session.set_effect_text(row, id, control, typed);
                }
            } else {
                p.text(
                    pos2(value.right(), middle),
                    Align2::RIGHT_CENTER,
                    text,
                    FontId::proportional(15.0),
                    c(theme().foreground),
                );
                if *editable && ui.interact(value, key, Sense::click()).clicked() {
                    state.effect_text = Some((spec.control, text.clone()));
                }
            }
        }
        EffectRowKind::Link => {
            crate::properties::row_label(&p, r, k::ROW_MIDDLE, &spec.label);
            crate::properties::chevron(&p, r.right(), middle);
            // the pages links push: the rig's hierarchy and its bindings
            if ui.interact(r, key, Sense::click()).clicked() {
                match spec.control {
                    EffectControl::BoneHierarchy => {
                        state.bone_hierarchy_page = true;
                        state.bone_hierarchy_scroll = 0.0;
                    }
                    EffectControl::BoneBindings => {
                        state.bone_bindings_page = true;
                        state.bone_bindings_scroll = 0.0;
                        session.open_bone_bindings();
                    }
                    _ => {}
                }
            }
        }
        EffectRowKind::Button { fill, ink } => {
            let b = Rect::from_min_max(pos2(r.left() + 18.0, r.top() + 3.0), pos2(r.right() - 18.0, r.bottom() - 3.0));
            let response = ui.interact(b, key, Sense::click());
            let colour = if response.is_pointer_button_down_on() { c(*fill).gamma_multiply(0.8) } else { c(*fill) };
            p.rect_filled(b, 8, colour);
            p.text(b.center(), Align2::CENTER_CENTER, &spec.label, semibold(16.0), c(*ink));
            if response.clicked() {
                session.press_effect_button(row, id, spec.control);
            }
        }
        EffectRowKind::Fields { fields } => {
            // side by side as the Transform card's, each labelled inside on its left
            let n = fields.len().max(1) as u32;
            let w = k::field_width(r.width(), n);
            for (i, f) in fields.iter().enumerate() {
                let x = k::field_left(r.width(), n, i as u32);
                let field = Rect::from_min_size(pos2(r.left() + x, r.top() + k::FIELD_TOP), vec2(w, k::FIELD_HEIGHT));
                p.rect_filled(field, 8, c(theme().field));
                p.rect_stroke(field, 8, Stroke::new(1.0, c(theme().field_border)), egui::StrokeKind::Inside);
                p.text(
                    pos2(field.left() + k::FIELD_INSET, field.center().y),
                    Align2::LEFT_CENTER,
                    &f.label,
                    FontId::proportional(14.0),
                    c(theme().label),
                );
                let editing = state.effect_number.as_ref().is_some_and(|(e, _)| *e == f.control);
                if editing {
                    let mut done = Typed::Going;
                    if let Some((_, typed)) = state.effect_number.as_mut() {
                        let edit = ui.put(
                            field.shrink2(vec2(k::FIELD_INSET, 4.0)),
                            egui::TextEdit::singleline(typed)
                                .font(FontId::proportional(15.0))
                                .align(Align2::RIGHT_CENTER)
                                .frame(egui::Frame::NONE),
                        );
                        done = crate::ui::typing(ui, &edit, typed);
                    }
                    if done != Typed::Going
                        && let Some((control, typed)) = state.effect_number.take()
                        && done == Typed::Kept
                        && let Ok(v) = typed.trim().replace(',', ".").parse::<f32>()
                    {
                        session.set_effect_number(row, id, control, v);
                    }
                } else {
                    p.text(
                        pos2(field.right() - k::FIELD_INSET, field.center().y),
                        Align2::RIGHT_CENTER,
                        &f.text,
                        FontId::proportional(15.0),
                        c(theme().foreground),
                    );
                    if ui.interact(field, ui.scope_id().with(("effect field", id, i)), Sense::click()).clicked() {
                        state.effect_number = Some((f.control, f.text.clone()));
                    }
                }
            }
        }
    }
}

/// The Add Effect page, over the panel: back to Properties, the title, a search field and the
/// groups of effects.
pub fn add_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect, row: bool) {
    let p = ui.painter().clone();
    p.rect_filled(panel, 0, c(theme().background1));
    ui.interact(panel, ui.scope_id().with("effects page"), Sense::click());
    let back = Rect::from_min_size(pos2(panel.left() + 8.0, panel.top() + 8.0), vec2(120.0, 34.0));
    p.text(
        pos2(back.left() + 4.0, back.center().y),
        Align2::LEFT_CENTER,
        "‹ Properties",
        FontId::proportional(17.0),
        c(theme().secondary_label),
    );
    if ui.interact(back, ui.scope_id().with("effects back"), Sense::click()).clicked() {
        state.effects_page = false;
        return;
    }
    p.text(
        pos2(panel.left() + 15.0, panel.top() + 70.0),
        Align2::LEFT_CENTER,
        "Effects",
        bold(34.0),
        c(theme().foreground),
    );
    let search = Rect::from_min_size(pos2(panel.left() + 30.0, panel.top() + 98.0), vec2(panel.width() - 60.0, 36.0));
    p.rect_filled(search, 10, c(theme().search));
    crate::icons::draw_on(
        &p,
        Rect::from_center_size(pos2(search.left() + 18.0, search.center().y), vec2(24.0, 24.0)),
        Icon::Search,
        c(theme().secondary_label),
        c(theme().search),
    );
    ui.put(
        search.shrink2(vec2(34.0, 6.0)).translate(vec2(14.0, 0.0)),
        egui::TextEdit::singleline(&mut state.effect_search).font(FontId::proportional(16.0)).frame(egui::Frame::NONE),
    );
    // the list under the search field, scrolled by the wheel or a drag once it doesn't fit
    let page = session.effect_page(row, state.effect_search.clone());
    let list = Rect::from_min_max(pos2(panel.left(), panel.top() + tooncraft_core::effect_list_top()), panel.max);
    let dragged = ui.interact(list, ui.scope_id().with("effects list"), Sense::drag());
    let mut scroll = state.effect_scroll - dragged.drag_delta().y;
    if ui.rect_contains_pointer(list) && !crate::menu_guard::over_card(ui) {
        scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    state.effect_scroll = chrome::scroll_within(scroll, page.content, list.height());
    let p = p.with_clip_rect(list);
    let z = tooncraft_core::effect_page_sizes();
    for r in &page.rows {
        let line = Rect::from_min_size(
            pos2(panel.left(), list.top() + r.y - state.effect_scroll),
            vec2(panel.width(), r.height),
        );
        if line.bottom() <= list.top() || line.top() >= list.bottom() {
            continue;
        }
        let Some(kind) = r.kind else {
            p.rect_filled(line, 0, c(theme().row));
            crate::icons::draw_on(
                &p,
                Rect::from_center_size(pos2(line.left() + z.icon_x, line.center().y), vec2(z.folder, z.folder)),
                Icon::FolderBack,
                c(theme().accent1),
                c(theme().row),
            );
            p.text(
                pos2(line.left() + z.text_x, line.center().y),
                Align2::LEFT_CENTER,
                &r.title,
                semibold(15.0),
                c(theme().foreground),
            );
            continue;
        };
        let colour = if r.available { c(theme().foreground) } else { c(theme().foreground).gamma_multiply(0.35) };
        if let Some(icon) = tooncraft_core::icons::effect_icon(kind) {
            let at = Rect::from_center_size(pos2(line.left() + z.icon_x, line.center().y), vec2(z.icon, z.icon));
            crate::icons::draw_on(&p, at, icon, colour, c(theme().background1));
        }
        p.text(
            pos2(line.left() + z.text_x, line.center().y),
            Align2::LEFT_CENTER,
            &r.title,
            FontId::proportional(17.5),
            colour,
        );
        let hit = line.intersect(list);
        if r.available
            && ui.interact(hit, ui.scope_id().with(("add effect", kind)), Sense::click()).clicked()
            && session.add_effect(row, kind)
        {
            state.effects_page = false;
        }
    }
}
