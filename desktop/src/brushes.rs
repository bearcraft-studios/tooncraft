//! The brush library popover and the brush editor in egui: the popover's collections and brush
//! cells (previews drawn by the core), the editor's header, tab rail, cards of controls, pushed
//! pickers, textures sheet and scratch pad. Sizes come from the core's `brush_sizes`; what each
//! control shows and does is the core's.

use std::collections::HashMap;

use crate::ui::theme;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, pos2, vec2,
};
use tooncraft_core::pictures::{PanelPictures, PictureKey};
use tooncraft_core::{
    BrushAction, BrushEditorView, CollectionAction, Control, EditorCard, EditorRow, EditorTab, LibraryAdd, Phase,
    RowKind, Session, TextureKind, Thumbnail,
};

use crate::icons::{self, Icon};
use crate::scroll::ScrollList;
use crate::ui::{bold, c, medium, semibold};

/// What the brush interface keeps between frames: pictures made from the core's, scrolling, and
/// pointers held.
#[derive(Default)]
pub struct BrushUi {
    pub(crate) previews: crate::panel_thumbs::PanelThumbs,
    pictures: HashMap<(String, u32), TextureHandle>,
    scratch: Option<(u64, TextureHandle)>,
    scratch_down: bool,
    /// The scratch pad's stroke's pressure as its pen last gave it (none: a mouse's or a finger's).
    scratch_pressure: Option<f32>,
    /// The library's brush column's scroll, and the collection and brush it was opened on (a new
    /// one scrolls to show the brush the tool holds).
    list_scroll: f32,
    list_for: Option<(u32, Option<u32>)>,
    /// The collections column's scroll, and the collection shown and how many there were as it was
    /// last brought in sight.
    collection_scroll: f32,
    collections_for: Option<(u32, u32)>,
    /// The options column's and the textures sheet's scroll, and the tab they belong to.
    scroll: f32,
    scroll_tab: Option<EditorTab>,
    /// The tabs' column's scroll, and the tab, the dual brush's state and the room it was last
    /// brought in sight for.
    rail_scroll: f32,
    rail_for: Option<(EditorTab, bool, f32)>,
    sheet_scroll: f32,
    /// A pushed picker's list's scroll (none: not yet, so it opens on what is chosen).
    picker_scroll: Option<f32>,
    /// The brush's name while it is being typed.
    renaming: Option<String>,
    /// The slider a press holds: the core's grip on it and when the press went down (its thumb
    /// grows); the slider let go last and when (its thumb shrinking back).
    dragging: Option<(Control, tooncraft_core::chrome::slider::SliderGrip, f64)>,
    let_go: Option<(Control, f64)>,
    /// The library's menus: "+" open; a brush's (collection, brush) and a collection's, each with
    /// the point its arrow points at.
    add_menu: bool,
    /// A brush's menu: its collection, its number and its cell.
    brush_menu: Option<(u32, u32, Rect)>,
    /// A collection's menu: its number and its row.
    collection_menu: Option<(u32, Rect)>,
    /// A brush's or collection's name being typed in place.
    renaming_brush: Option<(u32, u32, String)>,
    renaming_collection: Option<(u32, String)>,
    /// What waits for its alert's answer, and a message to show.
    confirm: Option<Pending>,
    message: Option<String>,
    /// The textures sheet's pictures waiting for the alert before they are deleted.
    texture_delete: Option<Vec<String>>,
    /// The textures sheet's "+" menu open; its search as typed; the pictures it couldn't take in.
    sheet_add_menu: bool,
    sheet_search: String,
    sheet_message: Option<String>,
}

impl BrushUi {
    /// The brushes' previews are made again (at a new interface size, sharp at its pixels).
    pub fn forget_previews(&mut self) {
        self.previews.clear();
    }

    /// Whether the pointer is over the library's column shown in `clip`, no menu or alert over it.
    /// (Its rows and cells are layers of their own over the library's, so the library isn't what
    /// `rect_contains_pointer` finds there.)
    fn over_column(&self, ui: &Ui, clip: Rect) -> bool {
        let covered = self.add_menu
            || self.brush_menu.is_some()
            || self.collection_menu.is_some()
            || self.confirm.is_some()
            || self.message.is_some();
        !covered && ui.input(|i| i.pointer.interact_pos().is_some_and(|p| clip.contains(p)))
    }
}

/// A step the library's alert asks about first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    DeleteBrush(u32, u32),
    ResetBrush(u32, u32),
    DeleteCollection(u32),
}

/// Where a menu sits: under a point (its arrow up at it) or beside a row or cell, its arrow's tip 4
/// in from the row's end on the side it shows on (right of it, its arrow pointing left; else left
/// of it).
#[derive(Clone, Copy, Debug)]
enum MenuAt {
    Below(Pos2),
    Beside(Rect),
}

/// Draws a menu of `items` (label and icon) at `at`; returns the item picked and the card with
/// its arrow.
fn action_menu<T: Copy>(ui: &mut Ui, id: &str, at: MenuAt, items: &[(T, String, Icon)]) -> (Option<T>, Rect) {
    let s = tooncraft_core::brush_sizes();
    let h = 2.0 * s.menu_pad + items.len() as f32 * s.menu_row;
    let screen = ui.ctx().content_rect();
    let (card, arrow) = match at {
        MenuAt::Below(tip) => {
            let left = crate::ui::within(
                tip.x - s.menu_width / 2.0,
                screen.left() + 10.0,
                screen.right() - s.menu_width - 10.0,
            );
            let card = Rect::from_min_size(pos2(left, tip.y + s.menu_arrow), vec2(s.menu_width, h));
            (card, [pos2(tip.x - 13.0, card.top() + 0.5), tip, pos2(tip.x + 13.0, card.top() + 0.5)])
        }
        MenuAt::Beside(row) => {
            let y = row.center().y;
            let top = (y - h / 2.0).clamp(screen.top() + 10.0, (screen.bottom() - h - 10.0).max(screen.top() + 10.0));
            let side = tooncraft_core::chrome::beside_source(
                row.left() + 4.0 - screen.left(),
                row.right() - 4.0 - screen.left(),
                0.0,
                s.menu_arrow,
                s.menu_width,
                screen.width(),
                tooncraft_core::chrome::POPOVER_MARGIN,
            );
            let card = Rect::from_min_size(pos2(screen.left() + side.left, top), vec2(s.menu_width, h));
            let tip = pos2(screen.left() + side.tip_x, y);
            let base = if side.arrow_right { card.right() - 0.5 } else { card.left() + 0.5 };
            (card, [pos2(base, y - 13.0), tip, pos2(base, y + 13.0)])
        }
    };
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with((id, "menu")));
    let p = ui.ctx().layer_painter(layer);
    crate::ui::popover_card(&p, card);
    p.add(egui::Shape::convex_polygon(arrow.to_vec(), c(theme().background3), Stroke::NONE));
    let edge = Stroke::new(1.0, c(theme().popover_border));
    p.line_segment([arrow[0], arrow[1]], edge);
    p.line_segment([arrow[1], arrow[2]], edge);
    let mut picked = None;
    for (n, (item, label, icon)) in items.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(card.left(), card.top() + s.menu_pad + n as f32 * s.menu_row),
            vec2(card.width(), s.menu_row),
        );
        let icon_box =
            Rect::from_center_size(pos2(row.left() + s.menu_icon_x, row.center().y), vec2(s.menu_icon, s.menu_icon));
        icons::draw_on(&p, icon_box, *icon, c(theme().menu_label), c(theme().background3));
        text(
            &p,
            pos2(row.left() + s.menu_label_x, row.center().y),
            Align2::LEFT_CENTER,
            label,
            regular(s.menu_label_size),
            theme().menu_label,
        );
        let clicked = egui::Area::new(ui.scope_id().with((id, n)))
            .constrain(false)
            .order(egui::Order::Tooltip)
            .fixed_pos(row.min)
            .show(ui.ctx(), |ui| ui.allocate_rect(Rect::from_min_size(row.min, row.size()), Sense::click()).clicked())
            .inner;
        if clicked {
            picked = Some(*item);
        }
    }
    let bounds = card.union(Rect::from_points(&arrow));
    (picked, bounds)
}

/// Share: a brush's or collection's file, saved where the user says.
fn save_shared(file: Option<tooncraft_core::SharedFile>, ext: &str, st: &mut BrushUi) {
    let Some(file) = file else { return };
    let Some(path) = rfd::FileDialog::new().set_file_name(&file.name).add_filter("Brushes", &[ext]).save_file() else {
        return;
    };
    if let Err(e) = std::fs::write(&path, &file.bytes) {
        st.message = Some(format!("{} couldn't be saved: {e}", path.display()));
    }
}

/// Import: one brush or collection file from the system's picker.
fn import_brushes(session: &Session, st: &mut BrushUi) {
    let mut endings = tooncraft_core::brush_import_endings();
    // and those the plugins' brush engines read
    endings.extend(session.plugins().map(|p| p.brush_endings()).unwrap_or_default());
    let Some(path) = rfd::FileDialog::new().add_filter("Brushes", &endings).pick_file() else {
        return;
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let result = std::fs::read(&path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| session.import_brushes(bytes, name).map_err(|e| e.to_string()));
    match result {
        // what there is to tell of it (a picture a brush names that the file doesn't hold)
        Ok(said) => st.message = said,
        Err(e) => st.message = Some(format!("{} couldn't be imported: {e}", path.display())),
    }
}

fn texture(ui: &Ui, name: &str, t: &Thumbnail) -> TextureHandle {
    let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
    ui.ctx().load_texture(name, image, egui::TextureOptions::LINEAR)
}

fn text(p: &egui::Painter, at: Pos2, align: Align2, s: &str, font: FontId, colour: u32) -> Rect {
    p.text(at, align, s, font, c(colour))
}

fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// A slider row's value field: it reaches this far in from the card's inset (as the inspector's).
const VALUE_FIELD: f32 = 132.0;

// ---- the library popover ----

/// Where the library goes on a screen `width` wide (see [`tooncraft_core::chrome::tool_popover_place`]).
fn library_side(width: f32, left_handed: bool) -> tooncraft_core::chrome::BesidePlace {
    tooncraft_core::chrome::tool_popover_place(tooncraft_core::chrome::ToolPopover::BrushLibrary, width, left_handed)
}

/// The library popover beside the tool bar, its arrow toward the tool at `anchor` (the button's
/// middle). Returns the card's rect and whether the editor was asked for.
pub fn library(ui: &mut Ui, session: &Session, st: &mut BrushUi, anchor: Pos2, screen: Rect) -> (Rect, bool) {
    let s = tooncraft_core::brush_sizes();
    let left_handed = session.appearance().left_handed;
    let side = library_side(screen.width(), left_handed);
    let (tip_x, left) = (screen.left() + side.tip_x, screen.left() + side.left);
    let top = screen.top() + tooncraft_core::chrome::TOP_BAR + s.library_top_gap;
    let bottom = (screen.bottom() - s.library_bottom_gap).max(top + 200.0);
    let card = Rect::from_min_max(pos2(left, top), pos2(left + s.library_width, bottom));
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("brush library"));
    let p = ui.ctx().layer_painter(layer);
    let fill = c(theme().background3);
    let edge = Stroke::new(1.0, c(theme().popover_border));
    p.rect_filled(card, CornerRadius::same(14), fill);
    p.rect_stroke(card, CornerRadius::same(14), edge, StrokeKind::Inside);
    // the arrow toward the tool
    let ay = anchor.y.clamp(top + 26.0, bottom - 26.0);
    let arrow = crate::ui::side_arrow(&p, card, pos2(tip_x, ay), s.library_arrow_half, side.arrow_right);
    let view = session.brush_library();
    text(
        &p,
        pos2(left + s.library_title_x, top + 25.0),
        Align2::LEFT_CENTER,
        "Brushes",
        semibold(s.library_title_size),
        theme().secondary_label,
    );
    let add = Rect::from_min_size(pos2(left + s.library_add_x, top), vec2(50.0, 50.0));
    icons::draw_on(&p, add, Icon::Add, c(theme().menu_label), fill);
    let list_top = top + s.library_header + 1.0;
    let area = |r: Rect, id: &str| -> egui::Response {
        egui::Area::new(ui.scope_id().with(id))
            .constrain(false)
            .order(egui::Order::Foreground)
            .fixed_pos(r.min)
            .show(ui.ctx(), |ui| ui.allocate_rect(Rect::from_min_size(r.min, r.size()), Sense::click()))
            .inner
    };
    let edit = Rect::from_min_max(
        pos2(left + s.edit_button_inset, bottom - s.edit_button_inset - s.edit_button_height),
        pos2(card.right() - s.edit_button_inset, bottom - s.edit_button_inset),
    );
    // the collections column scrolls when they are more than fit above Edit Brush; the one shown,
    // when another is or their number changes, comes in sight
    let rows_clip = Rect::from_min_max(
        pos2(left + 1.0, list_top),
        pos2(left + 1.0 + s.collection_width, (edit.top() - 7.0).max(list_top)),
    );
    let collections = view.collections.len() as u32;
    if st.collections_for != Some((view.shown, collections)) {
        st.collection_scroll =
            tooncraft_core::collection_list_reveal(collections, rows_clip.height(), st.collection_scroll, view.shown);
        st.collections_for = Some((view.shown, collections));
    }
    let most = tooncraft_core::collection_list_scroll(collections, rows_clip.height(), f32::MAX);
    let scroll = crate::scroll::list(ScrollList::BrushCollections, rows_clip, most, st.over_column(ui, rows_clip))
        .show(ui, st.collection_scroll);
    st.collection_scroll = scroll;
    let pr = p.with_clip_rect(rows_clip);
    for (i, col) in view.collections.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(left + 1.0, list_top + i as f32 * s.collection_row - scroll),
            vec2(s.collection_width, s.collection_row),
        );
        let in_sight = row.intersect(rows_clip);
        // (a name being typed keeps its field though its row is scrolled away)
        let typed_in = st.renaming_collection.as_ref().is_some_and(|(c, _)| *c == i as u32);
        if !in_sight.is_positive() && !typed_in {
            continue;
        }
        let on = i as u32 == view.shown;
        let colour = if on { theme().secondary_label } else { theme().quiet_label };
        let icon_box = Rect::from_min_size(pos2(left + s.collection_icon_x, row.top()), vec2(40.0, 40.0));
        icons::draw_on(&pr, icon_box, col.icon, c(colour), fill);
        let font = if on { semibold(s.collection_name_size) } else { regular(s.collection_name_size) };
        let name_at = pos2(left + s.collection_name_x, row.center().y);
        match st.renaming_collection.as_mut().filter(|(c, _)| *c == i as u32) {
            Some((_, name)) => {
                let field = Rect::from_min_max(
                    pos2(name_at.x - 2.0, row.top() + 8.0),
                    pos2(row.right() - 6.0, row.bottom() - 8.0),
                );
                let edit = egui::Area::new(ui.scope_id().with(("rename collection", i)))
                    .constrain(false)
                    .order(egui::Order::Tooltip)
                    .fixed_pos(field.min)
                    .show(ui.ctx(), |ui| {
                        ui.shrink_clip_rect(rows_clip);
                        ui.add_sized(
                            field.size(),
                            egui::TextEdit::singleline(name).font(font.clone()).frame(egui::Frame::NONE),
                        )
                    })
                    .inner;
                let typed = crate::ui::typing(ui, &edit, name);
                if typed != crate::ui::Typed::Going {
                    let name = std::mem::take(name);
                    st.renaming_collection = None;
                    if typed == crate::ui::Typed::Kept {
                        session.rename_collection(i as u32, name);
                    }
                }
            }
            None => {
                text(&pr, name_at, Align2::LEFT_CENTER, &col.name, font, colour);
            }
        }
        if !in_sight.is_positive() {
            continue;
        }
        let response = area(in_sight, &format!("collection {i}"));
        if response.secondary_clicked() || response.long_touched() {
            st.collection_menu = Some((i as u32, row));
        } else if response.clicked() && session.show_brush_collection(i as u32) {
            // a second tap on the collection shown opens its menu
            st.collection_menu = Some((i as u32, row));
        }
    }
    let cells_clip = Rect::from_min_max(pos2(left + s.brush_cell_x, list_top), pos2(card.right(), edit.top() - 7.0));
    let pc = p.with_clip_rect(cells_clip);
    // the column scrolls when the collection is longer than it; a collection shown anew opens on the
    // brush the tool holds
    let count = view.brushes.len() as u32;
    let visible = cells_clip.height();
    if st.list_for != Some((view.shown, view.selected)) {
        if st.list_for.map(|(c, _)| c) != Some(view.shown) {
            st.list_scroll = 0.0;
        }
        st.list_scroll = match view.selected {
            Some(i) => tooncraft_core::brush_list_reveal(count, visible, st.list_scroll, i),
            None => st.list_scroll,
        };
        st.list_for = Some((view.shown, view.selected));
    }
    let most = tooncraft_core::brush_list_scroll(count, visible, f32::MAX);
    st.list_scroll = crate::scroll::list(ScrollList::Brushes, cells_clip, most, st.over_column(ui, cells_clip))
        .show(ui, st.list_scroll);
    st.previews.take(ui, session, PanelPictures::Brushes);
    for (i, b) in view.brushes.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(left + s.brush_cell_x, list_top + i as f32 * s.brush_cell_height - st.list_scroll),
            vec2(s.brush_cell_width, s.brush_cell_height),
        );
        if !cell.intersects(cells_clip) {
            continue;
        }
        let on = view.selected == Some(i as u32);
        if on {
            pc.rect_filled(cell.shrink2(vec2(0.0, 0.25)), 8, c(theme().chosen));
        }
        let ppp = ui.ctx().pixels_per_point();
        let (width, height) = ((s.brush_cell_width * ppp).round() as u32, (s.brush_cell_height * ppp).round() as u32);
        let key = PictureKey::Brush { collection: view.shown, index: i as u32, width, height };
        if let Some(t) = st.previews.picture(b.version, key, b.version) {
            pc.image(t.id(), cell, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), c(theme().ink));
        }
        let name_font = medium(s.brush_name_size);
        let name_at = pos2(cell.left() + s.brush_name_x, cell.top() + s.brush_name_y);
        match st.renaming_brush.as_mut().filter(|(c, k, _)| *c == view.shown && *k == i as u32) {
            Some((_, _, name)) => {
                let field = Rect::from_min_max(
                    pos2(name_at.x - 2.0, name_at.y - 9.0),
                    pos2(cell.right() - 9.0, name_at.y + 9.0),
                );
                let edit = egui::Area::new(ui.scope_id().with(("rename brush", i)))
                    .constrain(false)
                    .order(egui::Order::Tooltip)
                    .fixed_pos(field.min)
                    .show(ui.ctx(), |ui| {
                        ui.add_sized(
                            field.size(),
                            egui::TextEdit::singleline(name).font(name_font.clone()).frame(egui::Frame::NONE),
                        )
                    })
                    .inner;
                let typed = crate::ui::typing(ui, &edit, name);
                if typed != crate::ui::Typed::Going {
                    let name = std::mem::take(name);
                    st.renaming_brush = None;
                    if typed == crate::ui::Typed::Kept {
                        session.rename_brush(view.shown, i as u32, name);
                    }
                }
            }
            None => {
                text(
                    &pc,
                    name_at,
                    Align2::LEFT_CENTER,
                    &b.name,
                    name_font,
                    if on { theme().chosen_name } else { theme().secondary_label },
                );
            }
        }
        if b.vector_shape || b.vector_stroke {
            let badge = Rect::from_min_size(pos2(cell.right() - 28.0, cell.top() + 4.0), vec2(24.0, 24.0));
            icons::draw_on(&pc, badge, Icon::CollectionVector, c(theme().foreground), fill);
        }
        {
            let response = area(cell.intersect(cells_clip), &format!("brush cell {i}"));
            if response.secondary_clicked() || response.long_touched() {
                st.brush_menu = Some((view.shown, i as u32, cell));
            } else if response.clicked() && session.pick_brush(i as u32) {
                // a second tap on the chosen brush opens its menu
                st.brush_menu = Some((view.shown, i as u32, cell));
            }
        }
    }
    st.previews.ask(ui, session, PanelPictures::Brushes);
    p.rect_filled(edit, 8, c(theme().row_selected));
    text(&p, edit.center(), Align2::CENTER_CENTER, "Edit Brush", regular(s.edit_button_size), theme().chosen_text);
    let mut open = area(edit, "edit brush").clicked() && session.open_brush_editor();
    let mut bounds = card.union(Rect::from_points(&arrow));
    // "+" and its menu
    if area(add, "library add").clicked() {
        st.add_menu = !st.add_menu;
        st.brush_menu = None;
        st.collection_menu = None;
    }
    if st.add_menu {
        let items: Vec<_> = tooncraft_core::library_add_actions()
            .into_iter()
            .map(|a| (a, tooncraft_core::library_add_label(a), tooncraft_core::library_add_icon(a)))
            .collect();
        let (picked, r) =
            action_menu(ui, "library add", MenuAt::Below(pos2(add.center().x, add.bottom() - 6.0)), &items);
        bounds = bounds.union(r);
        if let Some(action) = picked {
            st.add_menu = false;
            match action {
                LibraryAdd::NewBrush => session.new_brush(),
                LibraryAdd::NewCollection => {
                    let c = session.new_collection();
                    st.renaming_collection = Some((c, tooncraft_core::brushes::UNNAMED.to_owned()));
                }
                LibraryAdd::Import => import_brushes(session, st),
            }
        } else if clicked_off(ui, r.union(add)) {
            st.add_menu = false;
        }
    }
    if let Some((col, i, at)) = st.brush_menu {
        let items: Vec<_> = session
            .brush_actions(col, i)
            .into_iter()
            .map(|a| (a, tooncraft_core::brush_action_label(a), tooncraft_core::brush_action_icon(a)))
            .collect();
        let (picked, r) = action_menu(ui, "brush menu", MenuAt::Beside(at), &items);
        bounds = bounds.union(r);
        if let Some(action) = picked {
            st.brush_menu = None;
            match action {
                BrushAction::Rename => {
                    let name = view.brushes.get(i as usize).map(|b| b.name.clone()).unwrap_or_default();
                    st.renaming_brush = Some((col, i, name));
                }
                BrushAction::Share => save_shared(session.brush_file(col, i), "tsbrush", st),
                BrushAction::Reset => st.confirm = Some(Pending::ResetBrush(col, i)),
                BrushAction::Delete => st.confirm = Some(Pending::DeleteBrush(col, i)),
                BrushAction::Edit => {
                    if session.brush_action(col, i, action) {
                        open = true;
                    }
                }
                BrushAction::Duplicate => {
                    session.brush_action(col, i, action);
                }
            }
        } else if clicked_off(ui, r) {
            st.brush_menu = None;
        }
    }
    if let Some((col, at)) = st.collection_menu {
        let items: Vec<_> = session
            .collection_actions(col)
            .into_iter()
            .map(|a| (a, tooncraft_core::collection_action_label(a), tooncraft_core::collection_action_icon(a)))
            .collect();
        let (picked, r) = action_menu(ui, "collection menu", MenuAt::Beside(at), &items);
        bounds = bounds.union(r);
        if let Some(action) = picked {
            st.collection_menu = None;
            match action {
                CollectionAction::Rename => {
                    let name = view.collections.get(col as usize).map(|c| c.name.clone()).unwrap_or_default();
                    st.renaming_collection = Some((col, name));
                }
                CollectionAction::Share => save_shared(session.collection_file(col), "tsbrushes", st),
                CollectionAction::Delete => st.confirm = Some(Pending::DeleteCollection(col)),
                CollectionAction::Duplicate => {
                    session.collection_action(col, action);
                }
            }
        } else if clicked_off(ui, r) {
            st.collection_menu = None;
        }
    }
    if let Some(pending) = st.confirm {
        let (col, index, reset) = match pending {
            Pending::DeleteBrush(c, i) => (c, Some(i), false),
            Pending::ResetBrush(c, i) => (c, Some(i), true),
            Pending::DeleteCollection(c) => (c, None, false),
        };
        match session.library_confirm(col, index, reset) {
            Some(ask) => {
                let buttons = [("Cancel", false), (ask.confirm.as_str(), true)];
                match crate::projects::top_alert(ui, screen, &ask.title, &ask.message, &buttons) {
                    Some(1) => {
                        st.confirm = None;
                        match pending {
                            Pending::DeleteBrush(c, i) => session.brush_action(c, i, BrushAction::Delete),
                            Pending::ResetBrush(c, i) => session.brush_action(c, i, BrushAction::Reset),
                            Pending::DeleteCollection(c) => session.collection_action(c, CollectionAction::Delete),
                        };
                    }
                    Some(_) => st.confirm = None,
                    None => {}
                }
            }
            None => st.confirm = None,
        }
        bounds = screen;
    }
    if let Some(message) = st.message.clone() {
        if crate::projects::top_alert(ui, screen, "Brushes", &message, &[("OK", false)]).is_some() {
            st.message = None;
        }
        bounds = screen;
    }
    if open {
        st.scroll = 0.0;
        st.scroll_tab = None;
        st.add_menu = false;
        st.brush_menu = None;
        st.collection_menu = None;
    }
    (bounds, open)
}

/// Opens one of the library's menus for a snapshot: `add` ("+"), `brush` (the shown collection's
/// second brush) or `collection` (the shown collection), for a screen whose top left is `origin`
/// (the library right of the tool bar, as the snapshots lay it).
pub fn open_menu(session: &Session, st: &mut BrushUi, which: &str, origin: Pos2) {
    let s = tooncraft_core::brush_sizes();
    let left = origin.x + library_side(f32::INFINITY, false).left;
    let list_top = origin.y + tooncraft_core::chrome::TOP_BAR + s.library_top_gap + s.library_header + 1.0;
    let shown = session.brush_library().shown;
    match which {
        "add" => st.add_menu = true,
        "brush" => {
            let cell = Rect::from_min_size(
                pos2(left + s.brush_cell_x, list_top + s.brush_cell_height),
                vec2(s.brush_cell_width, s.brush_cell_height),
            );
            st.brush_menu = Some((shown, 1, cell));
        }
        "collection" => {
            let row = Rect::from_min_size(
                pos2(left + 1.0, list_top + shown as f32 * s.collection_row),
                vec2(s.collection_width, s.collection_row),
            );
            st.collection_menu = Some((shown, row));
        }
        _ => {}
    }
}

/// Whether a press landed outside `r` this frame.
fn clicked_off(ui: &Ui, r: Rect) -> bool {
    ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !r.contains(at)))
}

// ---- the editor ----

/// The brush editor over the whole screen.
pub fn editor(ui: &mut Ui, session: &Session, st: &mut BrushUi, view: &BrushEditorView) {
    let screen = ui.max_rect();
    let ppp = ui.ctx().pixels_per_point();
    let p = ui.painter().clone();
    p.rect_filled(screen, 0, c(theme().background2));
    // the scratch pad
    // a rail of icons, or on a wide screen a sidebar of icons and labels with the page moved past
    // it; on a narrow one the pad over the settings
    let l = tooncraft_core::brush_editor_layout(screen.width(), screen.height());
    let pad = Rect::from_min_size(screen.min + vec2(l.pad_x, l.pad_y), vec2(l.pad_width, l.pad_height));
    p.rect_filled(pad, 0, c(theme().pad));
    scratch_pad(ui, session, st, view, pad, ppp);
    header(ui, session, &p, screen);
    tab_rail(ui, session, st, &p, view, screen);
    if let Some(control) = view.picker {
        picker(ui, session, st, &p, view, control, screen);
    } else {
        st.picker_scroll = None;
        options(ui, session, st, view, screen);
    }
    if let Some(kind) = view.textures {
        textures_sheet(ui, session, st, kind, screen);
    }
}

fn button(ui: &mut Ui, p: &egui::Painter, r: Rect, label: &str, fill: u32, id: &str) -> bool {
    p.rect_filled(r, 8, c(fill));
    // Done's label on the accent in the selected foreground
    let ink = if fill == theme().accent2 { theme().selected_foreground } else { theme().foreground };
    text(p, r.center(), Align2::CENTER_CENTER, label, regular(tooncraft_core::brush_sizes().editor_button_size), ink);
    ui.interact(r, ui.scope_id().with(id), Sense::click()).clicked()
}

fn header(ui: &mut Ui, session: &Session, p: &egui::Painter, screen: Rect) {
    let s = tooncraft_core::brush_sizes();
    let l = tooncraft_core::brush_editor_layout(screen.width(), screen.height());
    let (x, top) = (screen.left(), screen.top());
    if l.title_one_line {
        let at = pos2(x + s.editor_title_x, top + l.title_y);
        text(p, at, Align2::LEFT_CENTER, "Brush Editor", bold(l.title_size), theme().panel_title);
    } else {
        let at = pos2(x + s.editor_title_x, top + 22.5);
        text(p, at, Align2::LEFT_CENTER, "Brush", bold(l.title_size), theme().panel_title);
        let at = pos2(x + s.editor_title_x, top + 43.5);
        text(p, at, Align2::LEFT_CENTER, "Editor", bold(l.title_size), theme().panel_title);
    }
    let b = |bx: f32| {
        Rect::from_min_size(pos2(x + bx, top + s.editor_button_y), vec2(l.button_width, s.editor_button_height))
    };
    if button(ui, p, b(l.done_x), "Done", theme().accent2, "done") {
        session.close_brush_editor(true);
    }
    if button(ui, p, b(l.cancel_x), "Cancel", theme().quiet_button, "cancel") {
        session.close_brush_editor(false);
    }
    if button(ui, p, b(l.clear_x), "Clear", theme().quiet_button, "clear") {
        session.clear_scratch();
    }
    // the pad's own size and strength sliders, and its colour
    let tools = session.tool_state();
    let mid = top + l.sliders_y;
    for (sx, value, id) in [(l.pad_size_x, tools.size, "pad size"), (l.pad_strength_x, tools.strength, "pad strength")]
    {
        let r = Rect::from_min_size(pos2(x + sx, mid - 15.0), vec2(l.pad_slider_width, 30.0));
        if let Some(v) = bar_slider(ui, p, r, value, id) {
            if id == "pad size" {
                session.set_brush_size(v);
            } else {
                session.set_brush_strength(v);
            }
        }
    }
    p.circle_filled(pos2(x + l.pad_colour_x + 15.0, mid), 15.0, Color32::WHITE);
}

/// A slider with a 30-unit thumb (the bars' kind). Returns a new value while dragged.
fn bar_slider(ui: &mut Ui, p: &egui::Painter, rect: Rect, value: f32, id: &str) -> Option<f32> {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let half = 15.0;
    let (x0, x1) = (rect.left() + half, rect.right() - half);
    let mut v = value.clamp(0.0, 1.0);
    let mut out = None;
    if (response.dragged() || response.clicked())
        && let Some(at) = response.interact_pointer_pos()
    {
        v = ((at.x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
        out = Some(v);
    }
    let y = rect.center().y;
    let track = Rect::from_min_max(pos2(rect.left(), y - 2.0), pos2(rect.right(), y + 2.0));
    p.rect_filled(track, 2, c(theme().slider_track));
    let tx = x0 + (x1 - x0) * v;
    p.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, c(theme().slider_fill));
    p.circle_filled(pos2(tx, y), half, c(theme().slider_fill));
    out
}

/// A tab's label on one line, or on two smaller ones when it is too wide for the rail.
fn tab_label_lines(p: &egui::Painter, tab: EditorTab, size: f32, room: f32) -> Vec<String> {
    let label = tooncraft_core::editor_tab_label(tab);
    let wide = p.layout_no_wrap(label.clone(), regular(size), Color32::WHITE).size().x > room;
    if wide && label.contains(' ') { label.split(' ').map(str::to_owned).collect() } else { vec![label] }
}

fn tab_rail(ui: &mut Ui, session: &Session, st: &mut BrushUi, p: &egui::Painter, view: &BrushEditorView, screen: Rect) {
    let s = tooncraft_core::brush_sizes();
    let l = tooncraft_core::brush_editor_layout(screen.width(), screen.height());
    let column = Rect::from_min_max(
        pos2(screen.left(), screen.top() + l.settings_top),
        pos2(screen.left() + l.tab_rail, screen.bottom()),
    );
    // it scrolls where it is taller than its room, opening on the chosen tab
    let visible = column.height() - s.content_top;
    let (tabs, dual) = (view.tabs.len() as u32, view.dual.is_some());
    let most = (tooncraft_core::brush_editor_rail_height(tabs, dual) - visible).max(0.0);
    let shown = (view.tab, dual, visible);
    if st.rail_for != Some(shown) {
        st.rail_for = Some(shown);
        st.rail_scroll =
            tooncraft_core::brush_editor_rail_reveal(view.tabs.clone(), view.tab, dual, visible, st.rail_scroll);
    }
    let over = ui.rect_contains_pointer(column);
    st.rail_scroll = crate::scroll::list(ScrollList::BrushEditorTabs, column, most, over).show(ui, st.rail_scroll);
    let p = &(if most > 0.0 { p.with_clip_rect(column) } else { p.clone() });
    let mut y = column.top() + s.content_top - st.rail_scroll;
    let chip = |y: f32| {
        Rect::from_min_size(pos2(screen.left() + l.tab_chip_x, y + 1.0), vec2(l.tab_chip_width, s.tab_row - 2.0))
    };
    for tab in &view.tabs {
        let on = *tab == view.tab;
        let row = Rect::from_min_size(pos2(screen.left(), y), vec2(l.tab_rail, s.tab_row));
        if on {
            p.rect_filled(chip(y), 9, c(theme().accent2));
        }
        let colour = if on { theme().selected_foreground } else { theme().rail_label };
        let under = if on { theme().accent2 } else { theme().background2 };
        let icon_x = screen.left() + l.tab_icon_x;
        // the sidebar: the icon and its label side by side on the row's middle; the rail: the
        // icon over its label
        let icon_y = if l.wide { y + s.tab_row / 2.0 } else { y + 20.5 };
        icons::draw_on(
            p,
            Rect::from_center_size(pos2(icon_x, icon_y), vec2(50.0, 50.0)),
            tooncraft_core::editor_tab_icon(*tab),
            c(colour),
            c(under),
        );
        let lines = tab_label_lines(p, *tab, s.tab_label_size, s.tab_chip_width - 4.0);
        let mid_x = icon_x;
        if l.wide {
            let at = pos2(screen.left() + l.tab_label_x, y + s.tab_row / 2.0);
            let label = tooncraft_core::editor_tab_label(*tab);
            text(p, at, Align2::LEFT_CENTER, &label, regular(l.tab_label_size), colour);
        } else if lines.len() == 1 {
            text(p, pos2(mid_x, y + 39.75), Align2::CENTER_CENTER, &lines.join(""), regular(s.tab_label_size), colour);
        } else {
            for (k, line) in lines.iter().enumerate() {
                text(p, pos2(mid_x, y + 36.0 + k as f32 * 8.0), Align2::CENTER_CENTER, line, regular(8.5), colour);
            }
        }
        let hit = row.intersect(column);
        if hit.is_positive() && ui.interact(hit, ui.scope_id().with(("tab", *tab as u8)), Sense::click()).clicked() {
            session.select_editor_tab(*tab);
        }
        y += s.tab_row;
        // with the dual brush on, its two brushes follow its tab
        if *tab == EditorTab::DualBrush
            && let Some(secondary) = view.dual
        {
            for second in [false, true] {
                let row = Rect::from_min_size(pos2(screen.left(), y), vec2(l.tab_rail, s.tab_row));
                if second == secondary {
                    p.rect_filled(chip(y), 9, c(theme().accent2));
                }
                p.circle_filled(pos2(screen.left() + l.tab_icon_x, row.center().y), 14.0, Color32::WHITE);
                let hit = row.intersect(column);
                if hit.is_positive() && ui.interact(hit, ui.scope_id().with(("dual", second)), Sense::click()).clicked()
                {
                    session.select_dual_brush(second);
                }
                y += s.tab_row;
            }
        }
    }
}

fn options(ui: &mut Ui, session: &Session, st: &mut BrushUi, view: &BrushEditorView, screen: Rect) {
    let s = tooncraft_core::brush_sizes();
    let l = tooncraft_core::brush_editor_layout(screen.width(), screen.height());
    if st.scroll_tab != Some(view.tab) {
        st.scroll = 0.0;
        st.scroll_tab = Some(view.tab);
    }
    let column = Rect::from_min_max(
        pos2(screen.left() + l.options_x, screen.top() + l.settings_top),
        pos2(screen.left() + l.options_x + l.options_width, screen.bottom()),
    );
    let cards = session.brush_editor_cards();
    let total: f32 = s.content_top + cards.iter().map(|c| c.height + s.card_gap).sum::<f32>();
    // the column scrolls when it is longer than the screen
    let over = ui.rect_contains_pointer(column);
    st.scroll = crate::scroll::list(ScrollList::BrushEditor, column, total - column.height(), over).show(ui, st.scroll);
    let p = ui.painter().with_clip_rect(column);
    let mut y = column.top() + s.content_top - st.scroll;
    for (k, card) in cards.iter().enumerate() {
        let r = Rect::from_min_size(pos2(screen.left() + l.card_x, y), vec2(l.card_width, card.height));
        if r.bottom() > column.top() && r.top() < column.bottom() {
            draw_card(ui, session, st, &p, card, r, column, k);
        }
        y += card.height + s.card_gap;
    }
}

fn draw_card(
    ui: &mut Ui,
    session: &Session,
    st: &mut BrushUi,
    p: &egui::Painter,
    card: &EditorCard,
    r: Rect,
    column: Rect,
    k: usize,
) {
    let s = tooncraft_core::brush_sizes();
    p.rect_filled(r, s.card_radius.round() as u8, c(theme().background4));
    let mut y = r.top() + s.card_pad;
    if let Some(title) = &card.title {
        text(
            p,
            pos2(r.left() + s.card_inset, y + s.card_title / 2.0),
            Align2::LEFT_CENTER,
            title,
            semibold(s.title_size),
            theme().editor_label,
        );
        y += s.card_title;
    }
    for (j, row) in card.rows.iter().enumerate() {
        let rr = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), row.height));
        if rr.intersects(column) {
            draw_row(ui, session, st, p, row, rr, (k, j));
        }
        y += row.height;
    }
}

fn draw_row(
    ui: &mut Ui,
    session: &Session,
    st: &mut BrushUi,
    p: &egui::Painter,
    row: &EditorRow,
    r: Rect,
    key: (usize, usize),
) {
    let s = tooncraft_core::brush_sizes();
    let (x0, x1) = (r.left() + s.card_inset, r.right() - s.card_inset);
    let id = ui.scope_id().with(("row", key));
    match &row.kind {
        RowKind::Slider { position, text: value } => {
            text(
                p,
                pos2(x0, r.top() + 22.0),
                Align2::LEFT_CENTER,
                &row.label,
                regular(s.label_size),
                theme().editor_label,
            );
            use tooncraft_core::chrome::slider::{slider_follow_along, slider_grip, slider_knob_size, slider_lift};
            let ty = r.top() + 43.5;
            let track = Rect::from_min_max(pos2(x0, ty - 2.0), pos2(x1, ty + 2.0));
            let response = ui.interact(r, id, Sense::click_and_drag());
            // the value types (a tap on it), as on every inspector slider: what was typed is read
            // in the units it shows; its presses are its own, over the row's
            let field = Rect::from_min_max(pos2(x1 - VALUE_FIELD, r.top() + 10.0), pos2(x1, r.top() + 34.0));
            let look = (regular(s.value_size), c(theme().editor_label));
            if let Some(typed) = crate::properties::typed_value(ui, p, field, value, look, id.with("typed")) {
                session.type_editor_slider(row.control, typed);
            }
            let mut pos = position.clamp(0.0, 1.0);
            let now = ui.input(|i| i.time);
            let at = ui.input(|i| i.pointer.interact_pos()).or(response.interact_pointer_pos());
            let length = (x1 - x0).max(1.0);
            let down = response.is_pointer_button_down_on();
            let mine = st.dragging.as_ref().is_some_and(|(c, _, _)| *c == row.control);
            // a press jumps the thumb to the pointer and holds it: finer up or down from the track
            // (the core's grip); let go, the value of the lift's last moment dropped
            if down
                && !mine
                && let Some(q) = at
            {
                pos = ((q.x - x0) / length).clamp(0.0, 1.0);
                session.set_editor_slider(row.control, pos);
                st.dragging = Some((row.control, slider_grip(pos, 0.0, now), now));
                crate::scroll::take(ui.ctx());
            } else if down
                && let Some((_, grip, _)) = st.dragging.as_mut().filter(|(c, _, _)| *c == row.control)
                && let Some(q) = at
            {
                *grip = slider_follow_along(grip.clone(), x0, length, q.x, q.y - ty, now);
                pos = grip.t;
                session.set_editor_slider(row.control, pos);
            } else if !down && mine {
                if let Some((_, grip, _)) = st.dragging.take() {
                    let kept = slider_lift(grip.clone(), now, true);
                    if kept != grip.t {
                        pos = kept;
                        session.set_editor_slider(row.control, pos);
                    }
                }
                st.let_go = Some((row.control, now));
            }
            let tx = x0 + length * pos;
            p.rect_filled(track, 2, c(theme().editor_track));
            p.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, c(theme().slider_fill));
            let size = match (&st.dragging, st.let_go) {
                (Some((c, _, since)), _) if *c == row.control => slider_knob_size(true, *since, now),
                (_, Some((c, since))) if c == row.control => slider_knob_size(false, since, now),
                _ => slider_knob_size(false, f64::NEG_INFINITY, now),
            };
            // frames while the thumb grows or shrinks
            let held = st.dragging.as_ref().is_some_and(|(c, _, _)| *c == row.control);
            let end = if held {
                tooncraft_core::chrome::slider::SLIDER_KNOB_HELD
            } else {
                tooncraft_core::chrome::cards::SLIDER_KNOB
            };
            if (size - end).abs() > 1e-3 {
                ui.ctx().request_repaint();
            }
            p.circle_filled(pos2(tx, ty), size / 2.0, c(theme().thumb));
        }
        RowKind::Toggle { on } => {
            text(
                p,
                pos2(x0, r.center().y),
                Align2::LEFT_CENTER,
                &row.label,
                regular(s.label_size),
                theme().editor_label,
            );
            let sw = Rect::from_min_size(pos2(x1 - 51.0, r.center().y - 15.5), vec2(51.0, 31.0));
            p.rect_filled(sw, 15.5, c(if *on { theme().accent1 } else { theme().toggle_off }));
            let kx = if *on { sw.right() - 15.5 } else { sw.left() + 15.5 };
            p.circle_filled(pos2(kx, sw.center().y), 13.5, Color32::WHITE);
            if ui.interact(r, id, Sense::click()).clicked() {
                session.set_editor_toggle(row.control, !on);
            }
        }
        RowKind::Choice { value } => {
            text(
                p,
                pos2(x0, r.center().y),
                Align2::LEFT_CENTER,
                &row.label,
                regular(s.label_size),
                theme().editor_label,
            );
            text(
                p,
                pos2(x1 - 22.0, r.center().y),
                Align2::RIGHT_CENTER,
                value,
                regular(s.choice_size),
                theme().foreground,
            );
            icons::draw_on(
                p,
                Rect::from_center_size(pos2(x1 - 7.5, r.center().y), vec2(25.0, 25.0)),
                Icon::Chevron,
                c(theme().panel_title),
                c(theme().background4),
            );
            if ui.interact(r, id, Sense::click()).clicked() {
                session.open_editor_picker(Some(row.control));
            }
        }
        RowKind::Segments { labels, chosen } => {
            let seg = Rect::from_min_max(pos2(x0, r.center().y - 16.0), pos2(x1, r.center().y + 16.0));
            if let Some(i) = segments(ui, p, seg, labels, *chosen as usize, id) {
                session.set_editor_segment(row.control, i as u32);
            }
        }
        RowKind::Texture { id: tex } => {
            let side = s.texture_preview;
            let pr = Rect::from_center_size(r.center(), vec2(side, side));
            let ppp = ui.ctx().pixels_per_point();
            let px = (side * ppp).round() as u32;
            if let Some(t) = picture(ui, session, st, tex, px) {
                p.image(t.id(), pr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), c(theme().foreground));
            }
            if ui.interact(r, id, Sense::click()).clicked() {
                let kind = if matches!(row.control, Control::Texture { kind: TextureKind::Grain }) {
                    TextureKind::Grain
                } else {
                    TextureKind::Shape
                };
                st.sheet_scroll = 0.0;
                session.open_textures(Some(kind));
            }
        }
        RowKind::Text { value } => {
            text(
                p,
                pos2(x0, r.center().y),
                Align2::LEFT_CENTER,
                &row.label,
                regular(s.label_size),
                theme().editor_label,
            );
            if let Some(name) = st.renaming.as_mut() {
                let field = Rect::from_min_max(pos2(r.center().x - 30.0, r.top() + 8.0), pos2(x1, r.bottom() - 8.0));
                let edit = ui.put(
                    field,
                    egui::TextEdit::singleline(name)
                        .font(regular(s.label_size))
                        .align(egui::Align2::RIGHT_CENTER)
                        .frame(egui::Frame::NONE),
                );
                let typed = crate::ui::typing(ui, &edit, name);
                if typed != crate::ui::Typed::Going {
                    let name = std::mem::take(name);
                    st.renaming = None;
                    if typed == crate::ui::Typed::Kept {
                        session.rename_edited_brush(name);
                    }
                }
            } else {
                text(p, pos2(x1, r.center().y), Align2::RIGHT_CENTER, value, regular(15.0), theme().foreground);
                if ui.interact(r, id, Sense::click()).clicked() {
                    st.renaming = Some(value.clone());
                }
            }
        }
        RowKind::Button => {
            let b = Rect::from_min_max(pos2(x0, r.top() + 3.0), pos2(x1, r.bottom() - 3.0));
            p.rect_filled(b, 8, c(theme().editor_button));
            text(p, b.center(), Align2::CENTER_CENTER, &row.label, regular(16.0), theme().button_text);
            if ui.interact(b, id, Sense::click()).clicked() {
                match row.control {
                    Control::Reset => session.reset_edited_brush(),
                    Control::Share => share(session),
                    _ => {}
                }
            }
        }
    }
}

/// The app's segmented control: a track with the chosen segment raised, 13-unit labels. Returns
/// a newly chosen segment.
fn segments(
    ui: &mut Ui,
    p: &egui::Painter,
    rect: Rect,
    labels: &[String],
    chosen: usize,
    id: egui::Id,
) -> Option<usize> {
    p.rect_filled(rect, 8, c(theme().segment_track));
    let w = rect.width() / labels.len().max(1) as f32;
    let mut picked = None;
    for (i, label) in labels.iter().enumerate() {
        let part = Rect::from_min_size(pos2(rect.left() + i as f32 * w, rect.top()), vec2(w, rect.height()));
        if i == chosen {
            p.rect_filled(part.shrink(2.0), 6, c(theme().segment_selected));
        }
        let font = if i == chosen { semibold(13.0) } else { regular(13.0) };
        text(p, part.center(), Align2::CENTER_CENTER, label, font, theme().text);
        if ui.interact(part, id.with(i), Sense::click()).clicked() && i != chosen {
            picked = Some(i);
        }
    }
    picked
}

/// Share: the brush's file, saved where the user chooses.
fn share(session: &Session) {
    let Some(bytes) = session.edited_brush_file() else { return };
    let name = session.brush_editor().map_or_else(|| "Brush".to_owned(), |v| v.name);
    let Some(path) =
        rfd::FileDialog::new().set_file_name(format!("{name}.tsbrush")).add_filter("Brush", &["tsbrush"]).save_file()
    else {
        return;
    };
    if let Err(e) = std::fs::write(&path, bytes) {
        log::error!("sharing the brush to {}: {e}", path.display());
    }
}

/// A texture's picture at `px` pixels, made once.
fn picture(ui: &Ui, session: &Session, st: &mut BrushUi, id: &str, px: u32) -> Option<TextureHandle> {
    let key = (id.to_owned(), px);
    if let Some(t) = st.pictures.get(&key) {
        return Some(t.clone());
    }
    let pic = session.texture_picture(id.to_owned(), px)?;
    let t = texture(ui, &format!("texture {id} {px}"), &pic);
    st.pictures.insert(key, t.clone());
    Some(t)
}

/// A pushed picker's list in place of the options column, with its back button.
fn picker(
    ui: &mut Ui,
    session: &Session,
    st: &mut BrushUi,
    p: &egui::Painter,
    view: &BrushEditorView,
    control: Control,
    screen: Rect,
) {
    let s = tooncraft_core::brush_sizes();
    let l = tooncraft_core::brush_editor_layout(screen.width(), screen.height());
    let (x0, x1) = (screen.left() + l.options_x, screen.left() + l.options_x + l.options_width);
    let column = Rect::from_min_max(pos2(x0, screen.top() + l.picker_top), pos2(x1, screen.bottom()));
    p.rect_filled(column, 0, c(theme().background2));
    let head = Rect::from_min_max(column.min, pos2(x1, column.top() + s.editor_header));
    p.rect_filled(head, 0, c(theme().background3));
    icons::draw_on(
        p,
        Rect::from_center_size(pos2(x0 + 21.0, head.center().y), vec2(40.0, 40.0)),
        Icon::Back,
        c(theme().secondary_label),
        c(theme().background3),
    );
    text(
        p,
        pos2(x0 + 36.0, head.center().y),
        Align2::LEFT_CENTER,
        "Properties",
        regular(s.picker_back_size),
        theme().secondary_label,
    );
    if ui
        .interact(
            Rect::from_min_size(head.min, vec2(150.0, head.height())),
            ui.scope_id().with("picker back"),
            Sense::click(),
        )
        .clicked()
    {
        session.open_editor_picker(None);
        return;
    }
    let list = Rect::from_min_max(head.left_bottom(), column.max);
    let choices = (view.picker_groups.as_slice(), view.picker_chosen);
    let scrolled = (ScrollList::BrushPicker, ui.rect_contains_pointer(list));
    let key = control_key(control);
    let pick = crate::properties::picker_list(ui, scrolled, &mut st.picker_scroll, list, choices, key);
    if let Some(index) = pick {
        session.choose_in_editor_picker(index);
    }
}

fn control_key(c: Control) -> u32 {
    match c {
        Control::BrushMode => 1,
        Control::BlendMode => 2,
        Control::GrainBlendMode => 3,
        Control::DualBlendMode => 4,
        Control::LineCap => 5,
        Control::LineJoin => 6,
        _ => 0,
    }
}

/// The scratch pad: strokes with the brush as edited, in white.
fn scratch_pad(ui: &mut Ui, session: &Session, st: &mut BrushUi, view: &BrushEditorView, pad: Rect, ppp: f32) {
    // the pad's picture stays within the largest texture side
    let screen_ppp = ppp;
    let ppp = ppp.min(2048.0 / pad.width().max(pad.height()).max(1.0));
    let (w, h) = ((pad.width() * ppp).round().max(1.0) as u32, (pad.height() * ppp).round().max(1.0) as u32);
    session.scratch_resize(w, h);
    let response = ui.interact(pad, ui.scope_id().with("scratch pad"), Sense::click_and_drag());
    let local = |at: Pos2| ((at.x - pad.left()) * ppp, (at.y - pad.top()) * ppp);
    if view.textures.is_none() {
        let pressed = pen_pressure(ui, screen_ppp);
        if pressed.is_some() || !st.scratch_down {
            st.scratch_pressure = pressed;
        }
        let pressure = st.scratch_pressure.unwrap_or(1.0);
        if (response.drag_started() || (response.clicked() && !st.scratch_down))
            && let Some(at) = response.interact_pointer_pos()
        {
            let (x, y) = local(at);
            session.scratch_pointer(Phase::Down, x, y, pressure);
            st.scratch_down = true;
        }
        if st.scratch_down
            && response.dragged()
            && let Some(at) = response.interact_pointer_pos()
        {
            let (x, y) = local(at);
            session.scratch_pointer(Phase::Move, x, y, pressure);
        }
        if st.scratch_down && !ui.input(|i| i.pointer.primary_down()) {
            let at = ui.input(|i| i.pointer.latest_pos()).unwrap_or(pad.center());
            let (x, y) = local(at);
            session.scratch_pointer(Phase::Up, x, y, pressure);
            st.scratch_down = false;
        }
    }
    let version = session.brush_editor().map_or(0, |v| v.scratch_version);
    if st.scratch.as_ref().is_none_or(|(v, _)| *v != version)
        && let Some(pic) = session.scratch_picture()
    {
        st.scratch = Some((version, texture(ui, "scratch pad", &pic)));
    }
    if let Some((_, t)) = &st.scratch {
        ui.painter().image(t.id(), pad, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
}

/// How hard a pen presses now (the least while it presses none): the one moving the mouse pointer,
/// else the last touch of a pen's this frame; none for a mouse or a finger.
fn pen_pressure(ui: &Ui, ppp: f32) -> Option<f32> {
    let least = |p: f32| p.max(1.0 / 1024.0);
    let mouse = ui.input(|i| i.pointer.latest_pos()).and_then(|at| crate::pen::mouse_pen_at((at.x * ppp, at.y * ppp)));
    mouse.map(|m| least(m.pressure)).or_else(|| {
        ui.input(|i| {
            i.events.iter().rev().find_map(|e| match e {
                egui::Event::Touch { id, force: Some(f), .. } if crate::pen::touch_is_pen(id.0, true) => {
                    Some(least(*f))
                }
                _ => None,
            })
        })
    })
}

/// The textures sheet from the bottom: Shape | Grain, search, and a grid of pictures.
fn textures_sheet(ui: &mut Ui, session: &Session, st: &mut BrushUi, kind: TextureKind, screen: Rect) {
    let s = tooncraft_core::brush_sizes();
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("textures sheet"));
    let p = ui.ctx().layer_painter(layer);
    p.rect_filled(screen, 0, crate::ui::shade(theme().dim));
    // the editor under the sheet is out of reach (a press between two pictures moved its sliders)
    crate::ui::sink(ui, ui.scope_id().with("textures sink"), screen);
    let top = screen.top() + s.sheet_top;
    let sheet = Rect::from_min_max(pos2(screen.left(), top), screen.max);
    let radius = s.sheet_radius.round() as u8;
    p.rect_filled(sheet, CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 }, c(theme().background3));
    let area = |r: Rect, id: &str| -> egui::Response {
        egui::Area::new(ui.scope_id().with(id))
            .constrain(false)
            .order(egui::Order::Foreground)
            .fixed_pos(r.min)
            .show(ui.ctx(), |ui| ui.allocate_rect(r, Sense::click()))
            .inner
    };
    // a tap above the sheet closes it
    if area(Rect::from_min_max(screen.min, pos2(screen.right(), top)), "sheet scrim").clicked() {
        session.open_textures(None);
        return;
    }
    let x = screen.left();
    // its parts from the right at their measured places, or on a narrower sheet as far from its side
    let across = screen.width().min(tooncraft_core::EDITOR_MEASURED_WIDTH);
    // Select (Done while selecting): taps then select pictures, and a bar with Delete shows
    let selecting = session.textures_selecting();
    let selected = session.selected_textures();
    let select_label = if selecting { "Done" } else { "Select" };
    text(
        &p,
        pos2(x + across - 60.0, top + 25.0),
        Align2::RIGHT_CENTER,
        select_label,
        regular(16.0),
        theme().sheet_label,
    );
    if area(Rect::from_min_max(pos2(x + across - 140.0, top), pos2(x + across - 50.0, top + 50.0)), "sheet select")
        .clicked()
    {
        session.set_textures_selecting(!selecting);
    }
    let add = Rect::from_center_size(pos2(x + across - 24.75, top + 25.0), vec2(50.0, 50.0));
    icons::draw_on(&p, add, Icon::Add, c(theme().sheet_label), c(theme().background3));
    if area(add, "sheet add").clicked() {
        st.sheet_add_menu = !st.sheet_add_menu;
    }
    let title_at = pos2(x + 30.0, top + 68.5);
    let title = text(&p, title_at, Align2::LEFT_CENTER, "Textures", bold(s.sheet_title_size), theme().foreground);
    let tabs = if across < tooncraft_core::EDITOR_MEASURED_WIDTH {
        tooncraft_core::sheet_tabs(across, title.right() - x)
    } else {
        tooncraft_core::SheetTabs { x: s.sheet_segments_x, width: s.sheet_segments_width }
    };
    let seg = Rect::from_min_size(pos2(x + tabs.x, top + 57.5), vec2(tabs.width, 32.0));
    let chosen = usize::from(kind == TextureKind::Grain);
    p.rect_filled(seg, 8, c(theme().segment_track));
    let half = seg.width() / 2.0;
    for (i, label) in ["Shape", "Grain"].iter().enumerate() {
        let part = Rect::from_min_size(pos2(seg.left() + i as f32 * half, seg.top()), vec2(half, seg.height()));
        if i == chosen {
            p.rect_filled(part.shrink(2.0), 6, c(theme().segment_selected));
        }
        let font = if i == chosen { semibold(13.0) } else { regular(13.0) };
        text(&p, part.center(), Align2::CENTER_CENTER, label, font, theme().text);
        if area(part, &format!("sheet seg {i}")).clicked() && i != chosen {
            st.sheet_scroll = 0.0;
            session.open_textures(Some(if i == 1 { TextureKind::Grain } else { TextureKind::Shape }));
        }
    }
    let search = Rect::from_min_max(
        pos2(x + 30.0, top + s.sheet_search_y),
        pos2(x + across - 30.0, top + s.sheet_search_y + 36.0),
    );
    p.rect_filled(search, 10, c(theme().search));
    icons::draw_on(
        &p,
        Rect::from_center_size(pos2(search.left() + 18.0, search.center().y), vec2(44.0, 44.0)),
        Icon::Search,
        c(theme().secondary_label),
        c(theme().search),
    );
    // the search field: the pictures whose names hold what is typed
    let typed = session.texture_search();
    if st.sheet_search != typed {
        st.sheet_search = typed;
    }
    let field = Rect::from_min_max(pos2(search.left() + 36.0, search.top()), search.max);
    let edit = egui::Area::new(ui.scope_id().with("sheet search"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(field.min);
    crate::ui::keep_over(ui.ctx(), layer, edit.layer());
    let edit = edit
        .show(ui.ctx(), |ui| {
            ui.put(
                field,
                egui::TextEdit::singleline(&mut st.sheet_search)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::symmetric(0, 8))
                    .font(regular(16.5))
                    .text_color(c(theme().foreground))
                    .align(Align2::LEFT_CENTER),
            )
        })
        .inner;
    if edit.changed() {
        st.sheet_scroll = 0.0;
        session.set_texture_search(st.sheet_search.clone());
    }
    let grid = Rect::from_min_max(pos2(x, top + s.sheet_grid_y - 10.0), screen.max);
    let list = session.textures(kind);
    let per_row = tooncraft_core::texture_grid(screen.width());
    let columns = per_row.columns.max(1) as usize;
    let rows = list.len().div_ceil(columns);
    let total = rows as f32 * s.sheet_row_pitch;
    let most = total - grid.height() + 20.0;
    // (its cells are areas over the sheet's layer, so the pointer is checked against the grid itself)
    let over = ui.input(|i| i.pointer.interact_pos()).is_some_and(|at| grid.contains(at));
    let free = !st.sheet_add_menu && st.sheet_message.is_none() && st.texture_delete.is_none();
    st.sheet_scroll = crate::scroll::list(ScrollList::Textures, grid, most, over && free).show(ui, st.sheet_scroll);
    let pg = p.with_clip_rect(grid);
    let ppp = ui.ctx().pixels_per_point();
    let px = (s.sheet_preview * ppp).round() as u32;
    for (i, t) in list.iter().enumerate() {
        let (col, row) = ((i % columns) as f32, (i / columns) as f32);
        let cell = Rect::from_min_size(
            pos2(
                x + s.sheet_cell_x + col * per_row.pitch,
                top + s.sheet_grid_y + row * s.sheet_row_pitch - st.sheet_scroll,
            ),
            vec2(s.sheet_preview, s.sheet_preview),
        );
        if cell.bottom() + 50.0 < grid.top() || cell.top() > grid.bottom() {
            continue;
        }
        if let Some(tex) = picture(ui, session, st, &t.id, px) {
            pg.image(tex.id(), cell, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let on = selecting && selected.contains(&t.id);
        if on {
            pg.rect_stroke(cell, 0, Stroke::new(s.sheet_selected_border, c(theme().accent1)), egui::StrokeKind::Inside);
        }
        if selecting {
            crate::projects::check_circle(&pg, pos2(cell.center().x, cell.bottom() - s.sheet_check_above), on);
        }
        text(
            &pg,
            pos2(cell.left(), cell.bottom() + 29.25),
            Align2::LEFT_CENTER,
            &t.name,
            regular(s.sheet_name_size),
            theme().foreground,
        );
        let hit =
            cell.expand2(vec2(10.0, 0.0)).union(Rect::from_min_size(cell.left_bottom(), vec2(s.sheet_preview, 45.0)));
        if hit.top() >= grid.top() && area(hit, &format!("texture {i}")).clicked() {
            if selecting {
                session.toggle_texture(t.id.clone());
            } else {
                session.pick_texture(kind, t.id.clone());
            }
        }
    }
    if selecting {
        // the bar along the sheet's bottom: Delete at its right end, greyed with nothing deletable
        let looks = crate::ui::looks();
        let bar = Rect::from_min_max(pos2(screen.left(), screen.bottom() - s.sheet_bar), screen.max);
        p.rect_filled(bar, 0, c(looks.bar));
        let enabled = session.can_delete_textures();
        let delete = Rect::from_min_max(pos2(bar.right() - 90.0, bar.top()), bar.max);
        let colour = if enabled { looks.bar_text } else { looks.bar_text_disabled };
        text(
            &p,
            delete.center(),
            Align2::CENTER_CENTER,
            "Delete",
            regular(tooncraft_core::projects::SELECT_TEXT_SIZE),
            colour,
        );
        let tapped = area(bar, "sheet bar").clicked()
            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|at| delete.contains(at));
        if tapped && enabled {
            st.texture_delete = Some(session.take_texture_selection());
        }
    }
    if st.sheet_add_menu {
        sheet_add_menu(ui, session, st, kind, add, screen);
    }
    if let Some(message) = st.sheet_message.clone()
        && crate::projects::top_alert(ui, screen, "Textures", &message, &[("OK", false)]).is_some()
    {
        st.sheet_message = None;
    }
    if let Some(ids) = st.texture_delete.clone() {
        let ask = session.delete_textures_confirm();
        let buttons = [("Cancel", false), (ask.confirm.as_str(), true)];
        match crate::projects::top_alert(ui, screen, &ask.title, &ask.message, &buttons) {
            Some(1) => {
                st.texture_delete = None;
                session.delete_textures(ids);
            }
            Some(_) => st.texture_delete = None,
            None => {}
        }
    }
}

/// The textures sheet's "+" menu under its button: Import from Photos, Import from Files, each
/// picking pictures that come in as the tab's kind.
fn sheet_add_menu(ui: &mut Ui, session: &Session, st: &mut BrushUi, kind: TextureKind, button: Rect, screen: Rect) {
    use tooncraft_core::projects as pj;
    let z = tooncraft_core::library_sizes();
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("sheet add menu"));
    let p = ui.ctx().layer_painter(layer);
    let rows = tooncraft_core::texture_add_menu();
    let height = 2.0 * z.menu_pad + rows.len() as f32 * z.menu_row;
    let tip = pos2(button.center().x, button.bottom() - 6.0);
    let right = (screen.right() - 9.5).max(tip.x + 20.0);
    let card = Rect::from_min_size(pos2(right - z.menu_width, tip.y + pj::ARROW), vec2(z.menu_width, height));
    let looks = crate::ui::looks();
    crate::projects::popover_with_arrow(&p, card, tip, c(looks.background), c(looks.popover_border));
    let area = |r: Rect, id: String| -> egui::Response {
        egui::Area::new(ui.scope_id().with(id))
            .constrain(false)
            .order(egui::Order::Tooltip)
            .fixed_pos(r.min)
            .show(ui.ctx(), |ui| ui.allocate_rect(r, Sense::click()))
            .inner
    };
    let _ = area(card, "sheet add card".into());
    let mut y = card.top() + z.menu_pad;
    for item in rows {
        let r = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), z.menu_row));
        let photos = item == tooncraft_core::ClipAddItem::ImportPhotos;
        let icon = if photos { Icon::ExportImage } else { Icon::ExportProject };
        let glyph = Rect::from_center_size(pos2(card.left() + z.menu_icon_x, r.center().y), vec2(44.0, 44.0));
        icons::draw_on(&p, glyph, icon, c(looks.title), c(looks.background));
        text(
            &p,
            pos2(card.left() + z.menu_label_x, r.center().y),
            Align2::LEFT_CENTER,
            &tooncraft_core::clip_add_label(item),
            regular(z.menu_text_size),
            looks.title,
        );
        if area(r, format!("sheet add {item:?}")).clicked() {
            st.sheet_add_menu = false;
            let files = pick_pictures(photos);
            if !files.is_empty() {
                let report = session.import_textures(kind, files);
                if !report.failed.is_empty() {
                    st.sheet_message = Some(report.failed.join("\n"));
                }
            }
        }
        y += z.menu_row;
    }
    let outside = ui.input(|i| {
        i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !card.contains(at) && !button.contains(at))
    });
    if outside {
        st.sheet_add_menu = false;
    }
}

/// The system's dialog picking pictures (from the Pictures folder for Photos).
fn pick_pictures(photos: bool) -> Vec<tooncraft_core::ImportFile> {
    let endings = tooncraft_core::texture_import_endings();
    let mut dialog = rfd::FileDialog::new()
        .set_title(if photos { "Import from Photos" } else { "Import from Files" })
        .add_filter("Pictures", &endings);
    if photos && let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let pictures = std::path::PathBuf::from(home).join("Pictures");
        if pictures.is_dir() {
            dialog = dialog.set_directory(pictures);
        }
    }
    let Some(paths) = dialog.pick_files() else { return Vec::new() };
    paths
        .iter()
        .filter_map(|p| {
            let bytes = std::fs::read(p).ok()?;
            let name = p.file_name()?.to_string_lossy().into_owned();
            Some(tooncraft_core::ImportFile { name, bytes })
        })
        .collect()
}
