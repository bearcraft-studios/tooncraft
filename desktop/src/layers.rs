//! The Layers panel in egui: the current drawing's layers, docked beside the right bar, with its
//! add menu, each layer's menu, and renaming in place. What each does is the core's.

use crate::ui::theme;
use egui::{Align2, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use tooncraft_core::chrome;
use tooncraft_core::{DrawingLayerInfo, LayerAction, LayerList, Session, layer_action_label};

use crate::icons::Icon;
use crate::reorder::ListArea;
use crate::scroll::ScrollList;
use crate::ui::{Typed, UiState, c, icon_button, label, popover_card};

/// The panel's place on a screen with the timeline `timeline_h` tall, below the top bar (and its
/// labels' tab when that is open, `tab` deep).
pub fn panel_rect(screen: Rect, timeline_h: f32, tab: f32) -> Rect {
    Rect::from_min_max(
        pos2(screen.right() - chrome::SIDE_BAR - chrome::PANEL_WIDTH, screen.top() + chrome::TOP_BAR + tab),
        pos2(screen.right() - chrome::SIDE_BAR, screen.bottom() - timeline_h),
    )
}

pub fn show(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    let p = ui.painter().clone();
    p.rect_filled(panel, 0, c(theme().background1));
    // swallow clicks on the panel's empty parts; on an empty list (an empty frame) with layers
    // copied, a tap offers Paste
    let empty = ui.interact(panel, ui.scope_id().with("layers panel"), Sense::click());
    if empty.clicked()
        && let Some(at) = empty.interact_pointer_pos()
        && at.y > panel.top() + chrome::PANEL_HEADER
        && session.layers_paste_offered()
    {
        state.paste_menu = Some(at);
        state.add_menu = None;
    }
    p.text(
        pos2(panel.left() + 15.5, panel.top() + chrome::PANEL_HEADER / 2.0),
        Align2::LEFT_CENTER,
        "Drawing Layers",
        crate::ui::semibold(20.5),
        c(theme().panel_title),
    );
    let add = Rect::from_min_size(
        pos2(panel.left() + chrome::PANEL_ADD_X, panel.top()),
        vec2(chrome::BUTTON, chrome::BUTTON),
    );
    if icon_button(ui, add, Icon::Add, false, true, "add drawing layer").clicked() {
        state.add_menu = Some(add.center().y);
        state.layer_menu = None;
    }
    let layers = session.drawing_layers();
    let deepest = layers.iter().map(|l| l.depth).max().unwrap_or(0);
    // the rows, where a drag puts them; a press held on one lifts it to drag it elsewhere. They
    // scroll up and down once they don't all fit: under the wheel, or a finger's press moved up or
    // down before the hold lifts its row (a mouse's drags its row at once)
    let list_top = panel.top() + chrome::PANEL_HEADER;
    let list = Rect::from_min_max(pos2(panel.left(), list_top), panel.max);
    let content = layers.len() as f32 * chrome::PANEL_ROW;
    let over = ui.rect_contains_pointer(list) && !crate::menu_guard::over_card(ui);
    let mut scroll = crate::scroll::list(ScrollList::Layers, list, content - list.height(), over)
        .held(crate::reorder::scrolling(session, state, LayerList::DrawingLayers))
        .show(ui, state.layers_scroll);
    // (a drag held near the list's top or bottom scrolls it: the list follows)
    if let Some(s) = crate::reorder::drag_scrolled(ui, session, LayerList::DrawingLayers) {
        scroll = s;
    }
    let scroll = chrome::scroll_within(scroll, content, list.height().max(0.0));
    state.layers_scroll = scroll;
    let area = ListArea {
        list: LayerList::DrawingLayers,
        origin: pos2(panel.left(), list_top - scroll),
        width: chrome::PANEL_WIDTH,
        visible: list.height().max(0.0),
        scrolled: scroll,
    };
    let view = area.view(ui, session);
    let row_at = |i: usize| {
        let top = area.top(view.as_ref(), i, i as f32 * chrome::PANEL_ROW);
        Rect::from_min_size(pos2(panel.left(), top), vec2(chrome::PANEL_WIDTH, chrome::PANEL_ROW))
    };
    // (only what shows of a row takes a press)
    let rows: Vec<Option<Rect>> =
        (0..layers.len()).map(|i| Some(row_at(i).intersect(list)).filter(|r| r.height() > 0.0)).collect();
    // the rows drawn inside the list
    let p = p.with_clip_rect(list.intersect(p.clip_rect()));
    // the eyes and the groups' triangles are buttons of their own (not on a row with its actions
    // out: a press there is on them), and a row being renamed is a text field
    let out = crate::reorder::rows_out(ui, session, LayerList::DrawingLayers);
    let mut blocked: Vec<Rect> = Vec::new();
    for (i, (layer, row)) in layers.iter().zip(&rows).enumerate() {
        if row.is_none() || out.contains(&i) {
            continue;
        }
        let r = row_at(i);
        blocked.push(eye_rect(r));
        if layer.group {
            blocked.push(disclosure_rect(r, indent_of(layer, deepest)));
        }
    }
    if let Some((r, _)) = &state.renaming
        && let Some(Some(rect)) = layers.iter().position(|l| l.index as usize == *r).and_then(|k| rows.get(k))
    {
        blocked.push(*rect);
    }
    if let Some(i) = area.input(ui, session, state, &rows, &blocked)
        && let Some(layer) = layers.get(i)
    {
        // a tap: the selected layer's menu, or another layer selected
        if layer.selected {
            state.layer_menu = Some((layer.index as usize, row_at(i).center().y));
            state.layer_menu_of = Some(layer.id);
            state.add_menu = None;
        } else {
            session.select_drawing_layer(layer.index);
        }
    }
    let riding = |i: usize| view.as_ref().is_some_and(|v| v.riding.contains(&(i as u32)));
    let swipe = crate::reorder::swipe_views(ui, session);
    for (i, layer) in layers.iter().enumerate() {
        let Some(row) = rows.get(i).copied().flatten().map(|_| row_at(i)) else { continue };
        if riding(i) {
            continue;
        }
        let indent = indent_of(layer, deepest);
        match view.as_ref().filter(|v| v.index as usize == i) {
            // its place stays empty while its picture is dragged
            Some(v) if !v.in_place => {}
            Some(v) if v.scale != 1.0 => {
                layer_row(ui, &area.lifted(ui, row, v.scale), session, state, layer, row, indent, false)
            }
            // swiped: the row moved right over the strip behind it
            Some(v) if v.swipe > 0.0 => {
                let clipped = p.clone();
                crate::reorder::swipe_strip(&clipped, row.with_min_x(row.left() + indent), v.swipe);
                layer_row(ui, &clipped, session, state, layer, row.translate(vec2(v.swipe, 0.0)), indent, false)
            }
            _ => {
                // swiped left (or with its actions out): moved left off the actions it uncovers
                let list = tooncraft_core::LayerList::DrawingLayers;
                let (shift, actions) = crate::reorder::shift_of(view.as_ref(), &swipe, list, i);
                if shift < 0.0 {
                    let clipped = p.clone();
                    crate::reorder::action_strip(&clipped, row, shift, &actions);
                    layer_row(ui, &clipped, session, state, layer, row.translate(vec2(shift, 0.0)), indent, false)
                } else {
                    layer_row(ui, &p, session, state, layer, row, indent, true)
                }
            }
        }
    }
    if let Some(v) = &view
        && let Some((rect, painter)) = area.preview(ui, v)
        && let Some(layer) = layers.get(v.index as usize)
    {
        layer_row(ui, &painter, session, state, layer, rect, indent_of(layer, deepest), false);
        crate::reorder::count_badge(&painter, rect, v.count);
    }
    if state.add_menu.is_some() {
        add_menu(ui, session, state, panel);
    }
    if let Some(at) = state.paste_menu {
        paste_menu(ui, session, state, at);
    }
    if let Some((index, y)) = state.layer_menu {
        // (the drawing of the layer it was opened on gone from the screen: closed)
        match layers.iter().find(|l| l.index as usize == index) {
            Some(l) if *state.layer_menu_of.get_or_insert(l.id) == l.id => {
                layer_menu(ui, session, state, panel, l, y);
            }
            _ => (state.layer_menu, state.layer_menu_of) = (None, None),
        }
    }
}

/// How far a layer's row moves right for the groups it is in.
fn indent_of(layer: &DrawingLayerInfo, deepest: u32) -> f32 {
    chrome::list_indent(layer.depth, deepest, chrome::PANEL_WIDTH)
}

/// The eye button's place on a layer's row.
fn eye_rect(row: Rect) -> Rect {
    Rect::from_center_size(pos2(row.left() + chrome::LAYER_EYE_X + 19.0, row.center().y), vec2(38.0, 38.0))
}

/// A group's folding triangle's place on its row, moved `indent` right.
pub fn disclosure_rect(row: Rect, indent: f32) -> Rect {
    Rect::from_min_size(
        pos2(row.left() + indent + chrome::DISCLOSURE_X, row.top()),
        vec2(chrome::DISCLOSURE_WIDTH, row.height()),
    )
}

/// A group's folding triangle in `rect`: pointing down while open.
pub fn disclosure(p: &egui::Painter, rect: Rect, collapsed: bool, under: u32) {
    let icon = if collapsed { Icon::DisclosureClosed } else { Icon::DisclosureOpen };
    let side = rect.width();
    let at = Rect::from_center_size(rect.center(), vec2(side, side));
    crate::icons::draw_on(p, at, icon, c(crate::ui::ink_on(under)), c(under));
}

/// Layer `layer`'s row in `row`, its content moved `indent` right for its groups, drawn with `p`;
/// `live`, its eye, triangle and name field work (else it is the lifted row or its picture).
#[allow(clippy::too_many_arguments)]
fn layer_row(
    ui: &mut Ui,
    p: &egui::Painter,
    session: &Session,
    state: &mut UiState,
    layer: &DrawingLayerInfo,
    row: Rect,
    indent: f32,
    live: bool,
) {
    let i = layer.index as usize;
    let under = match () {
        _ if layer.selected => theme().row_selected,
        _ if layer.secondary => theme().row_secondary,
        _ => theme().row,
    };
    // the row's rounded box, on the third background, starts past its groups' indent
    let boxed = row.with_min_x(row.left() + indent);
    p.rect_filled(boxed, 0, c(theme().background3));
    p.rect_filled(boxed, chrome::ROW_RADIUS, c(under));
    let row = row.translate(vec2(indent, 0.0));
    // a masked layer: the mask's arrow first; a group: its triangle; the rest moved along
    let mut shift = 0.0;
    if layer.clipped {
        clip_arrow(p, row);
        shift += chrome::CLIP_SHIFT;
    }
    if layer.group {
        let rect = disclosure_rect(row.translate(vec2(shift, 0.0)), 0.0);
        disclosure(p, rect, layer.collapsed, under);
        if live && ui.interact(rect, ui.scope_id().with(("fold layer", layer.id)), Sense::click()).clicked() {
            session.set_group_collapsed(LayerList::DrawingLayers, layer.index, !layer.collapsed);
        }
        shift += chrome::GROUP_SHIFT;
    }
    // the thumbnail over the checker
    let thumb = Rect::from_min_size(
        pos2(row.left() + chrome::LAYER_THUMB_X + shift, row.top() + chrome::LAYER_THUMB_Y),
        vec2(chrome::LAYER_THUMB, chrome::LAYER_THUMB),
    );
    crate::timeline::checker(ui, state, p, thumb, chrome::THUMB_RADIUS);
    let ppp = ui.ctx().pixels_per_point();
    let side = (chrome::LAYER_THUMB * ppp).round() as u32;
    if let Some(t) = layer_thumbnail(ui, session, state, i, layer, side) {
        crate::timeline::rounded_picture(p, thumb, &t, chrome::THUMB_RADIUS);
    }
    // the type badge: its kind's glyph (the core's) on a disc tinted over the row; none on a layer
    // of no kind yet, whose name comes closer
    if !layer.untyped {
        let badge = pos2(row.left() + chrome::LAYER_BADGE_X + shift + chrome::LAYER_BADGE / 2.0, row.center().y);
        let colours = chrome::badge_colours(crate::ui::light(), under);
        p.circle_filled(badge, chrome::LAYER_BADGE / 2.0, c(colours.disc));
        let r = Rect::from_center_size(badge, vec2(chrome::LAYER_BADGE, chrome::LAYER_BADGE));
        crate::icons::draw_on(p, r, layer.badge, c(colours.glyph), c(colours.disc));
    }
    // the name, or a field while it is renamed
    let name_x = if layer.untyped { chrome::LAYER_NAME_X_BARE } else { chrome::LAYER_NAME_X };
    let name_at = pos2(row.left() + name_x + shift, row.center().y);
    let renaming = live
        && state.renaming.as_ref().is_some_and(|(r, _)| *r == i)
        && *state.renaming_of.get_or_insert(layer.id) == layer.id;
    if renaming {
        let field = Rect::from_min_size(
            name_at - vec2(0.0, 12.0),
            vec2(146.0 + chrome::LAYER_NAME_X - name_x - shift - indent, 24.0),
        );
        let mut typed = Typed::Going;
        if let Some((_, text)) = state.renaming.as_mut() {
            let edit = ui.put(field, egui::TextEdit::singleline(text).font(FontId::proportional(15.0)));
            typed = crate::ui::typing(ui, &edit, text);
        }
        if typed != Typed::Going
            && let (Some((_, text)), Some(of)) = (state.renaming.take(), state.renaming_of.take())
            && typed == Typed::Kept
        {
            session.rename_layer_on(of, text);
        }
    } else {
        label(p, name_at, Align2::LEFT_CENTER, &layer.name, 15.0, c(crate::ui::ink_on(under)));
    }
    // the markers and the eye stay at the row's right
    let row = row.translate(vec2(-indent, 0.0));
    let flags = (layer.locked, layer.alpha_lock, layer.fill_reference, layer.guide);
    markers_on(p, row, flags, chrome::LAYER_EYE_X, layer.visible, under);
    let eye = eye_rect(row);
    let icon = if layer.visible { Icon::Eye } else { Icon::EyeClosed };
    // the eye is a quick button in the row's text colour
    if !live {
        crate::icons::draw_on(p, eye, icon, c(crate::ui::ink_on(under)), c(under));
    } else if crate::ui::row_icon_button(
        ui,
        p,
        eye,
        (icon, crate::ui::ink_on(under), under),
        &format!("drawing layer eye {i}"),
    )
    .clicked()
    {
        session.set_drawing_layer_visible(i as u32, !layer.visible);
    }
}

/// The arrow a row masked by the one under it shows at its left, in the foreground's colour faded.
pub fn clip_arrow(p: &egui::Painter, row: Rect) {
    let column = Rect::from_min_size(
        pos2(row.left() + chrome::CLIP_ARROW_X, row.center().y - chrome::CLIP_ARROW_HEIGHT / 2.0),
        vec2(chrome::CLIP_ARROW_WIDTH, chrome::CLIP_ARROW_HEIGHT),
    );
    let icon = Rect::from_center_size(column.center(), vec2(chrome::CLIP_ARROW_HEIGHT, chrome::CLIP_ARROW_HEIGHT));
    let colour = c(theme().foreground).gamma_multiply(chrome::CLIP_ARROW_ALPHA);
    crate::icons::draw_on(&p.with_clip_rect(column), icon, Icon::ClippingMask, colour, colour);
}

/// A layer's thumbnail as a texture, made again only when the layer changed.
fn layer_thumbnail(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    index: usize,
    layer: &DrawingLayerInfo,
    side: u32,
) -> Option<egui::TextureHandle> {
    if let Some((version, texture)) = state.layer_thumbs.get(&layer.id)
        && *version == layer.version
    {
        return Some(texture.clone());
    }
    let t = session.drawing_layer_thumbnail(index as u32, side, side)?;
    let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
    let texture = ui.ctx().load_texture(format!("layer {}", layer.id), image, egui::TextureOptions::LINEAR);
    state.layer_thumbs.insert(layer.id, (layer.version, texture.clone()));
    Some(texture)
}

/// A menu card of `kind`, `height` tall, from `source` (the "+" button, the layer's row, the point
/// tapped), where the core lays it on the screen, with its arrow at the source. Returns the card.
fn menu_card(
    ui: &Ui,
    session: &Session,
    kind: chrome::PanelMenuKind,
    source: Rect,
    height: f32,
) -> (egui::Painter, Rect) {
    let screen = ui.ctx().content_rect();
    let left_handed = session.appearance().left_handed;
    let at = |r: Rect| tooncraft_core::alert::Bounds {
        x: r.left() - screen.left(),
        y: r.top() - screen.top(),
        width: r.width(),
        height: r.height(),
    };
    let m = chrome::panel_menu(kind, at(source), height, screen.width(), screen.height(), left_handed);
    let card =
        Rect::from_min_size(pos2(screen.left() + m.card.x, screen.top() + m.card.y), vec2(m.card.width, m.card.height));
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("layer menu"));
    let p = ui.ctx().layer_painter(layer);
    popover_card(&p, card);
    // the arrow, its base on the card's side facing the source
    let tip = pos2(screen.left() + m.tip_x, screen.top() + m.tip_y);
    let half = chrome::POPOVER_ARROW - 1.0;
    use chrome::ArrowPoints as A;
    let base = match m.arrow {
        A::Right => Some([pos2(card.right() - 1.0, tip.y - half), pos2(card.right() - 1.0, tip.y + half)]),
        A::Left => Some([pos2(card.left() + 1.0, tip.y - half), pos2(card.left() + 1.0, tip.y + half)]),
        A::Up => Some([pos2(tip.x - half, card.top() + 1.0), pos2(tip.x + half, card.top() + 1.0)]),
        A::Down => Some([pos2(tip.x - half, card.bottom() - 1.0), pos2(tip.x + half, card.bottom() - 1.0)]),
        A::Nowhere => None,
    };
    if let Some([a, b]) = base {
        p.add(egui::Shape::convex_polygon(vec![a, tip, b], c(theme().background3), Stroke::NONE));
    }
    (p, card)
}

/// The menu's rows from `groups`, each its `icon` and label; returns the row clicked.
fn menu_rows<T: Copy>(
    ui: &mut Ui,
    p: &egui::Painter,
    card: Rect,
    groups: &[Vec<(T, String)>],
    id: &str,
    icon: impl Fn(T) -> tooncraft_core::icons::Icon,
) -> Option<T> {
    let mut y = card.top() + chrome::MENU_PAD;
    let mut picked = None;
    for (g, group) in groups.iter().enumerate() {
        if g > 0 {
            y += chrome::MENU_GAP;
            p.line_segment([pos2(card.left(), y), pos2(card.right(), y)], Stroke::new(1.0, c(theme().separator)));
            y += chrome::MENU_GAP + 1.0;
        }
        for (k, (item, text)) in group.iter().enumerate() {
            let row = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), chrome::MENU_ROW));
            let area = egui::Area::new(ui.scope_id().with((id, g, k)))
                .constrain(false)
                .order(egui::Order::Foreground)
                .fixed_pos(row.min);
            let clicked = area
                .show(ui.ctx(), |ui| {
                    ui.allocate_rect(Rect::from_min_size(row.min, row.size()), Sense::click()).clicked()
                })
                .inner;
            let side = vec2(chrome::EDITOR_MENU_ICON, chrome::EDITOR_MENU_ICON);
            let at = Rect::from_center_size(pos2(row.left() + chrome::EDITOR_MENU_ICON_X, row.center().y), side);
            crate::icons::draw_on(p, at, icon(*item), c(theme().menu_label), c(theme().background3));
            p.text(
                pos2(row.left() + chrome::MENU_LABEL_X, row.center().y),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(16.5),
                c(theme().menu_label),
            );
            if clicked {
                picked = Some(*item);
            }
            y += chrome::MENU_ROW;
        }
    }
    picked
}

fn menu_height(groups: usize, rows: usize) -> f32 {
    2.0 * chrome::MENU_PAD
        + rows as f32 * chrome::MENU_ROW
        + groups.saturating_sub(1) as f32 * (2.0 * chrome::MENU_GAP + 1.0)
}

fn layer_menu(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect, layer: &DrawingLayerInfo, y: f32) {
    // the plugins' rows after the app's own
    let (groups, extra) = crate::plugins_ui::with_plugin_rows(
        session,
        session.layer_menu(layer.index),
        layer_action_label,
        tooncraft_core::plugins::PluginPlace::Layer,
    );
    let rows = groups.iter().map(Vec::len).sum();
    let row = Rect::from_min_size(
        pos2(panel.left(), y - chrome::PANEL_ROW / 2.0),
        vec2(chrome::PANEL_WIDTH, chrome::PANEL_ROW),
    );
    let (p, card) = menu_card(ui, session, chrome::PanelMenuKind::Layer, row, menu_height(groups.len(), rows));
    let icon = crate::plugins_ui::pick_icon(tooncraft_core::layer_action_icon);
    let picked = menu_rows(ui, &p, card, &groups, "layer action", icon);
    if let Some(crate::plugins_ui::Pick::Plugin(at)) = picked {
        state.layer_menu = None;
        // run on the layer its menu is of
        session.select_drawing_layer(layer.index);
        crate::plugins_ui::run_pick(session, &extra, at);
    } else if let Some(crate::plugins_ui::Pick::App(action)) = picked {
        state.layer_menu = None;
        if action == LayerAction::Rename {
            state.renaming = Some((layer.index as usize, layer.name.clone()));
            state.renaming_of = Some(layer.id);
        } else {
            session.layer_action_on(layer.id, action);
        }
    } else if clicked_outside(ui, card) {
        state.layer_menu = None;
    }
}

fn add_menu(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) {
    let groups = vec![vec![(0u8, "Layer".to_owned()), (1u8, "Group".to_owned())]];
    let add = Rect::from_min_size(
        pos2(panel.left() + chrome::PANEL_ADD_X, panel.top()),
        vec2(chrome::BUTTON, chrome::BUTTON),
    );
    let (p, card) = menu_card(ui, session, chrome::PanelMenuKind::Add, add, menu_height(1, 2));
    match menu_rows(ui, &p, card, &groups, "add layer", |k| {
        if k == 0 { tooncraft_core::icons::Icon::Layers } else { tooncraft_core::icons::Icon::ActionGroup }
    }) {
        Some(0) => {
            session.add_drawing_layer();
            state.add_menu = None;
        }
        Some(_) => {
            session.add_layer_group();
            state.add_menu = None;
        }
        None if clicked_outside(ui, card) => state.add_menu = None,
        None => {}
    }
}

/// The empty list's one-item menu: Paste, the copied layers into a new drawing on the empty frame.
fn paste_menu(ui: &mut Ui, session: &Session, state: &mut UiState, at: egui::Pos2) {
    if !session.layers_paste_offered() {
        state.paste_menu = None;
        return;
    }
    let groups = vec![vec![((), "Paste".to_owned())]];
    let (p, card) = menu_card(
        ui,
        session,
        chrome::PanelMenuKind::Paste,
        Rect::from_min_size(at, vec2(0.0, 0.0)),
        menu_height(1, 1),
    );
    match menu_rows(ui, &p, card, &groups, "paste layers", |()| tooncraft_core::icons::Icon::ActionPaste) {
        Some(()) => {
            session.paste_layers();
            state.paste_menu = None;
        }
        None if clicked_outside(ui, card) => state.paste_menu = None,
        None => {}
    }
}

fn clicked_outside(ui: &Ui, card: Rect) -> bool {
    crate::menu_guard::beside(ui, card)
}

/// A timeline row's markers (a locked row's padlock, a locked transparency's, a fill reference's
/// bucket, a guide's lines) before its eye; `flags`: locked, transparency locked, fill reference,
/// guide.
pub fn markers(p: &egui::Painter, row: Rect, flags: Flags, eye_x: f32, visible: bool, selected: bool) {
    let under = if selected { theme().row_selected } else { theme().row };
    markers_on(p, row, flags, eye_x, visible, under);
}

/// The markers of a row whose eye is at `eye_x`, drawn on `under`; faded while it is hidden.
/// A row's marked states: locked, transparency locked, fill reference, guide.
pub type Flags = (bool, bool, bool, bool);

fn markers_on(p: &egui::Painter, row: Rect, flags: Flags, eye_x: f32, visible: bool, under: u32) {
    let ink = c(crate::ui::ink_on(under));
    let colour = if visible { ink } else { ink.gamma_multiply(0.4) };
    let (locked, alpha_lock, fill_reference, guide) = flags;
    for m in tooncraft_core::chrome::row_markers(locked, alpha_lock, fill_reference, guide, eye_x) {
        let at = Rect::from_min_size(
            pos2(row.left() + m.x, row.center().y - tooncraft_core::chrome::MARKER / 2.0),
            vec2(tooncraft_core::chrome::MARKER, tooncraft_core::chrome::MARKER),
        );
        crate::icons::draw_on(p, at, m.icon, colour, c(under));
    }
}
