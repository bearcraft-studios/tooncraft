//! Frame markers in egui: the ruler's strip of markers, what a tap on the ruler opens (the play
//! cursor's menu, a marker's info), the info's controls, and Select From Markers' picker page in the
//! Properties panel. Where each part goes and what it does are the core's.

use std::collections::HashMap;

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::chrome::markers::{self as mk, MarkerView, RulerTap};
use tooncraft_core::editor::markers::{CursorAction, MarkerEdit, MarkerInfo};
use tooncraft_core::pictures::PictureKey;
use tooncraft_core::projects as pj;
use tooncraft_core::{Session, TimelineInfo};

use crate::icons::{self, Icon};
use crate::ui::{Popover, UiState, bold, c, looks, medium, theme};

/// What the markers' popovers and page keep between frames.
#[derive(Default)]
pub struct MarkerUi {
    /// The marker whose info is open (its place in the scene's list).
    pub info: Option<u32>,
    /// The info's field being typed into (From: true, To: false) and what is typed.
    pub field: Option<(bool, String)>,
    /// The comment as typed, for marker `.0`, not yet kept.
    pub comment: Option<(u32, String)>,
    /// The info to open again once the colour picker opened from its swatch closes.
    pub back_to_info: Option<u32>,
    /// Where the open info points (it stays where it opened); none while it waits for its new
    /// marker to be laid out, with whether that marker is the scene's first (the ruler growing).
    pub anchor: Option<Pos2>,
    pub first: bool,
    /// Select From Markers' picker pushed over the Properties panel, how far it is scrolled, and
    /// its search.
    pub picker_page: bool,
    pub picker_scroll: f32,
    pub search: String,
    /// The picker's pictures: by marker and size, the picker's version made at (the symbol's
    /// clip's, not the scene's: playing or editing elsewhere makes none again), and the texture
    /// (none: nothing shows). The core makes them away from this thread.
    thumbs: HashMap<(u32, [u32; 2]), (u64, Option<egui::TextureHandle>)>,
}

impl MarkerUi {
    /// The textures of the picker's cell pictures, by marker (a picture made again is a new one).
    #[cfg(test)]
    pub fn picture_textures(&self) -> std::collections::BTreeMap<u32, egui::TextureId> {
        self.thumbs.iter().filter_map(|((m, _), (_, t))| Some((*m, t.as_ref()?.id()))).collect()
    }
}

/// The width of each marker's comment in the pill's font, in the timeline's order.
pub fn text_widths(ui: &Ui, markers: &[MarkerInfo]) -> Vec<f32> {
    let font = medium(mk::PILL_TEXT);
    let width = |m: &MarkerInfo| ui.painter().layout_no_wrap(m.comment.clone(), font.clone(), Color32::WHITE).size().x;
    markers.iter().map(width).collect()
}

/// Draws the strip of `views` over the ruler whose top is `ruler_top`, the cells in `cells` (a
/// marker's left half pin may reach 8 over the layer column's side).
pub fn strip(ui: &Ui, cells: Rect, ruler_top: f32, views: &[MarkerView]) {
    let area =
        Rect::from_min_max(pos2(cells.left() - mk::VIEW_SHIFT, ruler_top), pos2(cells.right(), ruler_top + 20.0));
    let p = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let looks = mk::marker_looks_of(theme());
    let at = |x: f32, y: f32| pos2(cells.left() + x, ruler_top + y);
    let pts = |v: &[f32]| -> Vec<Pos2> { v.as_chunks::<2>().0.iter().map(|&[x, y]| at(x, y)).collect() };
    for v in views {
        // the comment's pill, its text centred (one frame) or from its left, cut at its room's end
        let pill = Rect::from_min_size(at(v.pill.x, v.pill.y), vec2(v.pill.width, v.pill.height));
        let radius = mk::PILL_RADIUS as u8;
        p.rect_filled(pill, radius, c(looks.pill));
        p.rect_stroke(pill, radius, Stroke::new(mk::EDGE, c(looks.edge)), StrokeKind::Inside);
        let room = Rect::from_min_max(
            pos2(cells.left() + v.text_left, pill.top()),
            pos2(cells.left() + v.text_right, pill.bottom()),
        );
        if room.width() > 0.0 && !v.comment.is_empty() {
            let text = p.with_clip_rect(room.intersect(p.clip_rect()));
            let middle = ruler_top + mk::PILL_TEXT_MIDDLE;
            let (x, align) =
                if v.centred { (room.center().x, Align2::CENTER_CENTER) } else { (room.left(), Align2::LEFT_CENTER) };
            text.text(pos2(x, middle), align, &v.comment, medium(mk::PILL_TEXT), c(looks.text));
        }
        // the pin or bracket over it: filled piece by piece, edged along its outline
        for piece in &v.pieces {
            p.add(Shape::convex_polygon(pts(piece), c(v.colour), Stroke::NONE));
        }
        p.add(Shape::closed_line(pts(&v.outline), Stroke::new(mk::EDGE, c(looks.edge))));
    }
}

/// Takes taps on the ruler (`ruler`, the cells' part of it, `cells_left` where they start): the
/// core says what they reach; a tap on the play cursor opens its menu, on a marker its info.
#[allow(clippy::too_many_arguments)]
pub fn ruler_input(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    ruler: Rect,
    cells_left: f32,
    fw: f32,
    scroll: f32,
    widths: &[f32],
) {
    let reach = ruler.with_min_x(cells_left - mk::VIEW_SHIFT);
    let response = ui.interact(reach, ui.scope_id().with("ruler"), Sense::click_and_drag());
    // dragged, it scrubs: the playhead follows the pointer frame by frame (heard as scrubbing is)
    if response.dragged()
        && let Some(at) = response.interact_pointer_pos()
    {
        session.ruler_scrub(at.x - cells_left, fw, scroll);
        return;
    }
    let Some(at) = response.clicked().then(|| response.interact_pointer_pos()).flatten() else { return };
    let width = ruler.right() - cells_left;
    match session.ruler_tap(at.x - cells_left, at.y - ruler.top(), fw, scroll, width, widths.to_vec()) {
        RulerTap::Cursor => state.popover = Some(Popover::CursorMenu),
        RulerTap::Marker { index } => open_info(state, index, false),
        RulerTap::Frame { .. } => {}
    }
}

/// Opens marker `index`'s info, pointing at it once it is laid out (`first`: the scene's first
/// marker, just made).
pub fn open_info(state: &mut UiState, index: u32, first: bool) {
    state.markers.info = Some(index);
    state.markers.field = None;
    state.markers.anchor = None;
    state.markers.first = first;
    state.popover = Some(Popover::MarkerInfo);
}

/// Points the open marker popover where it belongs: the play cursor's menu at the cursor's tab
/// (its top middle), a marker's info where the core says when it opens (then it stays).
pub fn anchors(state: &mut UiState, cells: Rect, ruler_top: f32, numbers_top: f32, tab: Rect, views: &[MarkerView]) {
    match state.popover {
        Some(Popover::CursorMenu) => state.popover_anchor = pos2(tab.center().x, numbers_top),
        Some(Popover::MarkerInfo) => {
            if state.markers.anchor.is_none()
                && let Some(v) = state.markers.info.and_then(|i| views.iter().find(|v| v.index == i))
            {
                let a = mk::marker_info_anchor(v.hit, cells.width(), state.markers.first);
                let (x, y) = (a.first().copied().unwrap_or(0.0), a.get(1).copied().unwrap_or(0.0));
                state.markers.anchor = Some(pos2(cells.left() + x, ruler_top + y));
            }
            if let Some(a) = state.markers.anchor {
                state.popover_anchor = a;
            }
        }
        _ => {}
    }
}

/// The play cursor's menu above `anchor`: Start Loop / Reset Start, Set Marker / Delete Marker,
/// End Loop / Reset End. Returns its card, and whether a button was pressed.
pub fn cursor_menu(ui: &mut Ui, session: &Session, state: &mut UiState, anchor: Pos2) -> (Rect, bool) {
    let menu = session.cursor_menu();
    let l = mk::cursor_menu_layout();
    let mut pressed = None;
    let card = crate::popovers::card_above(ui, "cursor menu", anchor, vec2(l.width, l.height), |ui, r| {
        let p = ui.painter().clone();
        let colour = c(theme().foreground).gamma_multiply(l.title_alpha);
        for line in &l.lines {
            let b = Rect::from_min_size(r.min + vec2(line.x, line.y), vec2(line.width, line.height));
            p.rect_filled(b, l.line_radius as u8, c(theme().background4));
        }
        let buttons = [
            (CursorAction::Start, &menu.start, l.start),
            (CursorAction::Marker, &menu.marker, l.marker),
            (CursorAction::End, &menu.end, l.end),
        ];
        for (action, title, b) in buttons {
            let rect = Rect::from_min_size(r.min + vec2(b.x, b.y), vec2(b.width, b.height));
            p.text(rect.center(), Align2::CENTER_CENTER, title, FontId::proportional(l.title), colour);
            if ui.interact(rect, ui.scope_id().with(("cursor menu", title.as_str())), Sense::click()).clicked() {
                pressed = Some(action);
            }
        }
    });
    let Some(action) = pressed else { return (card, false) };
    let first = session.timeline().markers.is_empty();
    match session.cursor_action(action) {
        // Set Marker: the new marker's info opens in the menu's place
        Some(index) => open_info(state, index, first),
        None => state.popover = None,
    }
    (card, true)
}

/// What the open info did this frame.
pub enum InfoOutcome {
    Open(Rect),
    Closed,
}

/// Marker `state.markers.info`'s info above `anchor`: From and To, the colour swatch, the loop
/// button (a marker over more than one frame), the comment and the delete button.
pub fn info(ui: &mut Ui, session: &Session, state: &mut UiState, anchor: Pos2) -> InfoOutcome {
    let Some(index) = state.markers.info else { return InfoOutcome::Closed };
    let tl = session.timeline();
    let Some(m) = tl.markers.iter().find(|m| m.index == index).cloned() else {
        state.markers.info = None;
        return InfoOutcome::Closed;
    };
    let l = mk::marker_info_layout();
    let looks = mk::marker_looks_of(theme());
    let mut outcome = None;
    let mu = &mut state.markers;
    let card = crate::popovers::card_above(ui, "marker info", anchor, vec2(l.width, l.height), |ui, r| {
        let p = ui.painter().clone();
        let at =
            |b: &tooncraft_core::alert::Bounds| Rect::from_min_size(r.min + vec2(b.x, b.y), vec2(b.width, b.height));
        // From and To: a label at the left, the number at the right; a tap types a new one
        for (from, caption, value, b) in [(true, "From", m.start, l.from), (false, "To", m.end, l.to)] {
            let f = at(&b);
            let radius = l.field_radius as u8;
            p.rect_filled(f, radius, c(theme().field));
            p.rect_stroke(f, radius, Stroke::new(1.0, c(theme().field_border)), StrokeKind::Inside);
            let pad = vec2(l.field_pad, 0.0);
            let label_font = FontId::proportional(l.field_label);
            p.text(f.left_center() + pad, Align2::LEFT_CENTER, caption, label_font, c(theme().label));
            let editing = mu.field.as_ref().is_some_and(|(k, _)| *k == from);
            if editing {
                let mut done = crate::ui::Typed::Going;
                if let Some((_, typed)) = mu.field.as_mut() {
                    let edit = ui.put(
                        f.shrink2(vec2(l.field_pad, 4.0)),
                        egui::TextEdit::singleline(typed)
                            .font(FontId::proportional(l.field_value))
                            .text_color(c(looks.value))
                            .align(egui::Align2::RIGHT_CENTER)
                            .frame(egui::Frame::NONE),
                    );
                    done = crate::ui::typing(ui, &edit, typed);
                }
                if done != crate::ui::Typed::Going
                    && let Some((k, typed)) = mu.field.take()
                    && done == crate::ui::Typed::Kept
                    && let Ok(n) = typed.trim().parse::<u32>()
                {
                    let edit = if k { MarkerEdit::From { frame: n } } else { MarkerEdit::To { frame: n } };
                    // refused (it would overlap, or start before frame 1): the field shows the old value
                    session.edit_marker(index, edit);
                }
            } else {
                p.text(
                    f.right_center() - pad,
                    Align2::RIGHT_CENTER,
                    value.to_string(),
                    FontId::proportional(l.field_value),
                    c(looks.value),
                );
                if ui.interact(f, ui.scope_id().with(("marker field", from)), Sense::click()).clicked() {
                    mu.field = Some((from, value.to_string()));
                }
            }
        }
        // the colour swatch, a white rim inside it: the colour picker edits the marker's colour
        let swatch = at(&l.swatch);
        let radius = swatch.width() / 2.0;
        p.circle_filled(swatch.center(), radius, c(m.colour));
        let rim = Color32::WHITE.gamma_multiply(l.swatch_rim_alpha);
        p.circle_stroke(swatch.center(), radius - l.swatch_rim / 2.0, Stroke::new(l.swatch_rim, rim));
        if ui.interact(swatch, ui.scope_id().with("marker swatch"), Sense::click()).clicked() {
            outcome = Some(Some(swatch));
        }
        // the loop button, lit while it loops; none for a one-frame marker
        if m.end > m.start {
            let b = at(&l.loop_button);
            let alpha = if m.looped { 1.0 } else { l.loop_off_alpha };
            icons::draw_on(&p, b, Icon::Loop, c(theme().foreground).gamma_multiply(alpha), c(theme().background3));
            if ui.interact(b, ui.scope_id().with("marker loop"), Sense::click()).clicked() {
                session.edit_marker(index, MarkerEdit::Looped { on: !m.looped });
            }
        }
        // the comment, kept when typing ends
        let comment = at(&l.comment);
        p.rect_filled(comment, l.comment_radius as u8, c(theme().background1));
        let typed = match &mut mu.comment {
            Some((i, text)) if *i == index => text,
            slot => &mut slot.insert((index, m.comment.clone())).1,
        };
        let margin = egui::Margin {
            left: l.comment_inset_x as i8,
            right: l.comment_inset_x as i8,
            top: l.comment_inset_y as i8,
            bottom: l.comment_inset_y as i8,
        };
        let edit = ui.put(
            comment,
            egui::TextEdit::multiline(typed)
                .font(FontId::proportional(l.comment_text))
                .text_color(c(theme().foreground).gamma_multiply(l.comment_alpha))
                .margin(margin)
                .frame(egui::Frame::NONE),
        );
        if edit.lost_focus() {
            keep_comment(session, mu);
        }
        // delete
        let delete = at(&l.delete);
        let ink = c(theme().foreground).gamma_multiply(l.delete_alpha);
        icons::draw_on(&p, delete, Icon::Trash, ink, c(theme().background3));
        if ui.interact(delete, ui.scope_id().with("marker delete"), Sense::click()).clicked() {
            session.edit_marker(index, MarkerEdit::Delete);
            mu.comment = None;
            outcome = Some(None);
        }
    });
    match outcome {
        Some(Some(swatch)) => {
            keep_comment(session, &mut state.markers);
            if session.edit_marker_colour(index) {
                state.markers.back_to_info = Some(index);
                state.popover = Some(Popover::Colour);
                state.popover_anchor = pos2(swatch.center().x, swatch.top());
            }
            InfoOutcome::Open(card)
        }
        Some(None) => {
            state.markers.info = None;
            InfoOutcome::Closed
        }
        None => InfoOutcome::Open(card),
    }
}

/// Keeps the comment typed into an info, if any (one undo step when it changed).
pub fn keep_comment(session: &Session, mu: &mut MarkerUi) {
    if let Some((index, text)) = mu.comment.take() {
        session.edit_marker(index, MarkerEdit::Comment { text });
    }
}

/// The info closed (or another popover opened): what was typed is kept.
pub fn closed(session: &Session, state: &mut UiState) {
    if state.popover != Some(Popover::MarkerInfo) {
        keep_comment(session, &mut state.markers);
        state.markers.field = None;
    }
}

/// The ruler's part of the timeline: the strip, the cursor's and markers' popovers' places, and
/// the ruler's taps; `numbers_top` where the numbers start (under the strip).
#[allow(clippy::too_many_arguments)]
pub fn ruler(
    ui: &Ui,
    session: &Session,
    state: &mut UiState,
    tl: &TimelineInfo,
    cells: Rect,
    ruler: Rect,
    numbers_top: f32,
    fw: f32,
    scroll: f32,
) {
    let widths = text_widths(ui, &tl.markers);
    let views =
        tooncraft_core::chrome::markers::marker_strip(tl.markers.clone(), widths.clone(), fw, scroll, cells.width());
    strip(ui, cells, ruler.top(), &views);
    let col = tooncraft_core::chrome::current_frame_box(
        cells.left() + tooncraft_core::chrome::frame_x(tl.frame, fw, scroll),
        fw,
        numbers_top,
    );
    let tab = Rect::from_min_size(pos2(col.x, numbers_top), vec2(col.width, ruler.bottom() - numbers_top));
    anchors(state, cells, ruler.top(), numbers_top, tab, &views);
    let cells_ruler = Rect::from_min_max(pos2(cells.left(), ruler.top()), pos2(cells.right(), ruler.bottom()));
    ruler_input(ui, session, state, cells_ruler, cells.left(), fw, scroll, &widths);
}

/// Select From Markers' page pushed over the Properties panel, on the menus' ground: back to
/// Properties, the title, the search field, then the symbol's clip's markers as a grid of cells,
/// each the clip at the marker's first frame over its comment. A tap keys the symbol's Time to
/// play that marker; the page stays. False once back was tapped.
pub fn picker_page(ui: &mut Ui, session: &Session, state: &mut UiState, panel: Rect) -> bool {
    let p = ui.painter().clone();
    p.rect_filled(panel, 0, c(theme().background3));
    ui.interact(panel, ui.scope_id().with("marker page"), Sense::click());
    // back to Properties, as the other pages
    let s = tooncraft_core::brush_sizes();
    let back_mid = panel.top() + mk::PICKER_BACK_MIDDLE;
    let back_icon = Rect::from_center_size(pos2(panel.left() + 21.0, back_mid), vec2(40.0, 40.0));
    icons::draw_on(&p, back_icon, Icon::Back, c(theme().secondary_label), c(theme().background3));
    let back_font = FontId::proportional(s.picker_back_size);
    let back_at = pos2(panel.left() + 36.0, back_mid);
    p.text(back_at, Align2::LEFT_CENTER, "Properties", back_font, c(theme().secondary_label));
    let back = Rect::from_min_size(panel.min, vec2(150.0, 2.0 * mk::PICKER_BACK_MIDDLE));
    if ui.interact(back, ui.scope_id().with("marker page back"), Sense::click()).clicked() {
        state.markers.picker_page = false;
        return false;
    }
    // the title and the search field (the Library's, in from the panel's sides)
    let title_at = pos2(panel.left() + mk::PICKER_TITLE_X, panel.top() + pj::TITLE_MID);
    p.text(title_at, Align2::LEFT_CENTER, "Markers", bold(pj::TITLE_SIZE), c(looks().title));
    let search = Rect::from_min_size(
        pos2(panel.left() + mk::PICKER_SEARCH_INSET, panel.top() + pj::SEARCH_TOP),
        vec2(panel.width() - 2.0 * mk::PICKER_SEARCH_INSET, pj::SEARCH_HEIGHT),
    );
    p.rect_filled(search, pj::SEARCH_RADIUS, c(looks().search_fill));
    let glass_at = pos2(search.left() + pj::SEARCH_GLYPH_X + 8.25, search.center().y);
    let glass = Rect::from_center_size(glass_at, vec2(50.0, 50.0));
    icons::draw_on(&p, glass, Icon::Search, c(looks().search_glyph), c(looks().search_fill));
    let field = Rect::from_min_max(pos2(search.left() + 34.0, search.top()), search.max);
    let mu = &mut state.markers;
    ui.put(
        field,
        egui::TextEdit::singleline(&mut mu.search)
            .font(FontId::proportional(16.0))
            .text_color(c(looks().name))
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER),
    );
    // the cells, under the search field, scrolled
    let list = session.marker_picker_matching(mu.search.clone());
    let grid = Rect::from_min_max(pos2(panel.left(), panel.top() + pj::GRID_TOP - mk::PICKER_INSET_TOP), panel.max);
    let height = mk::marker_picker_height(list.len() as u32, grid.width());
    let over = ui.rect_contains_pointer(grid) && !crate::menu_guard::over_card(ui);
    let most = height - grid.height();
    mu.picker_scroll =
        crate::scroll::list(crate::scroll::ScrollList::MarkerPicker, grid, most, over).show(ui, mu.picker_scroll);
    let clip = p.with_clip_rect(grid.intersect(p.clip_rect()));
    let ppp = ui.ctx().pixels_per_point();
    let version = session.marker_picker_version();
    // the pictures made since (each draws the symbol's clip, dozens take seconds: made away from
    // this thread), and those to ask for
    for m in session.take_marker_pictures() {
        if let PictureKey::Marker { index, width, height } = m.key {
            let tex = m.picture.as_ref().map(|t| {
                let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
                ui.ctx().load_texture(format!("marker {index}"), image, egui::TextureOptions::LINEAR)
            });
            mu.thumbs.insert((index, [width, height]), (m.version, tex));
        }
    }
    if session.marker_pictures_pending() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    }
    let mut wanted = Vec::new();
    for (m, cell) in list.iter().zip(mk::marker_picker_cells(list.len() as u32, grid.width())) {
        let scroll = mu.picker_scroll;
        let at = |b: &tooncraft_core::alert::Bounds| {
            Rect::from_min_size(pos2(grid.left() + b.x, grid.top() + b.y - scroll), vec2(b.width, b.height))
        };
        let pic = at(&cell.picture);
        if !at(&cell.cell).intersects(grid) {
            continue;
        }
        // the clip at the marker's first frame, cut to fill the square, on white, its corners round
        clip.rect_filled(pic, pj::THUMB_RADIUS, Color32::WHITE);
        let size = [(pic.width() * ppp).round().max(1.0) as u32, (pic.height() * ppp).round().max(1.0) as u32];
        let had = mu.thumbs.get(&(m.index, size));
        if had.is_none_or(|(v, _)| *v != version) {
            wanted.push(PictureKey::Marker { index: m.index, width: size[0], height: size[1] });
        }
        // (the one it had shows meanwhile)
        if let Some(tex) = had.and_then(|(_, t)| t.clone()) {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            clip.add(egui::epaint::RectShape::filled(pic, pj::THUMB_RADIUS, Color32::WHITE).with_texture(tex.id(), uv));
        }
        // its comment under it, cut at the cell's width
        let name = at(&cell.name);
        let line = Rect::from_min_max(pos2(name.left(), pic.bottom()), pos2(name.right(), pic.bottom() + 40.0));
        let text = clip.with_clip_rect(line.intersect(clip.clip_rect()));
        let middle = pos2(name.left(), pic.bottom() + mk::PICKER_NAME_MIDDLE);
        text.text(middle, Align2::LEFT_CENTER, &m.comment, medium(pj::NAME_SIZE), c(looks().name));
        if ui.interact(pic.intersect(grid), ui.scope_id().with(("marker cell", m.index)), Sense::click()).clicked() {
            session.pick_marker(m.index);
        }
    }
    // asked bottom first: the latest asked is made first, so the top cells' come first
    for key in wanted.into_iter().rev() {
        session.want_picture(key, version);
    }
    true
}
