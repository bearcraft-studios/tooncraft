//! The Library sheet in egui: the header (Select, the view mode, add folder, "+"), the title (or
//! the open folder's name with its back chevron), the tabs, the search field, the folders and clips
//! as a grid or a list, cells dragged into folders, select mode with its bar, the view popover, the
//! "+" menu and the New Animation Clip sheet. What each does, and the sizes, are the core's
//! (`editor::clip_library`, `clips_api`, the projects screen's `projects`).

use std::collections::HashMap;

use crate::ui::{looks, theme};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::pictures::PictureKey;
use tooncraft_core::projects as pj;
use tooncraft_core::{
    ClipAction, ClipAddItem, ClipLibraryItem, ClipLibraryView, ImportFor, ImportPath, LibraryDropTarget,
    LibraryItemKind, Session, SortOrder, ViewMode,
};

use crate::icons::{self, Icon};
use crate::projects::{SheetOutcome, check_circle, popover_with_arrow, regular, text};
use crate::ui::{bold, c, medium};

/// Where the "+" menu's imports get their files (Import from Photos: true): the system's file
/// dialog, or what a test hands in. The files picked, where they are.
pub type Picker = fn(photos: bool) -> Vec<ImportPath>;

/// What the sheet itself keeps while it is open.
#[derive(Default)]
pub struct ClipLibraryUi {
    /// In place of the system's file dialog (for tests).
    pub picker: Option<Picker>,
    /// How far its header has been pulled down.
    pull: f32,
    popover: Option<Pop>,
    /// Input time that opened the current popover; protects its opening press from outside-click handling.
    popover_opened_at: Option<f64>,
    /// The New Animation Clip sheet over it.
    sheet: Option<crate::projects::Sheet>,
    /// The clip whose name is being edited, and the name so far.
    renaming: Option<(u64, String)>,
    search: String,
    scroll: f32,
    /// A press closed a popover: until it is let go, it reaches nothing under it.
    swallow: bool,
    /// The Library was drawn on this pass, and whether the current outside press began beside it.
    drawn_pass: Option<u64>,
    pressed_beside: bool,
    /// The clips' pictures as the core made them (away from this thread): each one's version and
    /// size, and the picture (none: nothing shows).
    thumbs: HashMap<u64, (u64, [u32; 2], Option<egui::TextureHandle>)>,
    /// Where the cells and the back button lay on the last frame, for a drag's target.
    cells: Vec<(Rect, u64)>,
    back: Option<Rect>,
    /// A drag of cells is under way (begun on this sheet).
    dragging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pop {
    View,
    Add,
}

impl ClipLibraryUi {
    /// The sheet opens afresh.
    pub fn open(&mut self, session: &Session) {
        session.open_clip_library();
        *self = ClipLibraryUi { picker: self.picker, ..ClipLibraryUi::default() };
    }

    /// Import from Photos (`photos`) or from Files: the files picked are taken in under the
    /// progress sheet (see `media::frame`, which tells what couldn't be).
    pub fn import(&mut self, session: &Session, photos: bool) {
        let files = (self.picker.unwrap_or(system_picker))(photos);
        if !files.is_empty() && session.start_import(ImportFor::Library, files) {
            self.scroll = 0.0;
        }
    }

    /// The "+" menu shows (for the snapshot scenes).
    pub fn show_add_menu(&mut self) {
        self.popover = Some(Pop::Add);
        self.popover_opened_at = None;
    }

    /// The New Animation Clip sheet shows, filled with the open clip's size and rate.
    pub fn open_form(&mut self, session: &Session) {
        let mut form = crate::projects::Sheet::starting(session.animation_clip_config(), Vec::new());
        form.raised = true;
        self.sheet = Some(form);
    }

    /// The newest folder's name is being edited (for the snapshot scenes): a new one made.
    pub fn rename_new_folder(&mut self, session: &Session) {
        if let Some(id) = session.add_library_folder() {
            self.renaming = Some((id, tooncraft_core::new_folder_name()));
        }
    }

    /// The view popover shows (for the snapshot scenes).
    pub fn show_view_popover(&mut self) {
        self.popover = Some(Pop::View);
        self.popover_opened_at = None;
    }
}

/// The system's file dialog: pictures and movies (opening in the pictures folder) for Import from
/// Photos; with sounds, brushes and palettes for Import from Files; several at once.
fn system_picker(photos: bool) -> Vec<ImportPath> {
    let endings = tooncraft_core::library_import_endings(photos);
    let mut dialog =
        rfd::FileDialog::new().set_title(if photos { "Import from Photos" } else { "Import from Files" }).add_filter(
            if photos { "Pictures and movies" } else { "Pictures, movies, sounds, brushes and palettes" },
            &endings,
        );
    if photos && let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let pictures = std::path::PathBuf::from(home).join("Pictures");
        if pictures.is_dir() {
            dialog = dialog.set_directory(pictures);
        }
    }
    let Some(paths) = dialog.pick_files() else { return Vec::new() };
    paths.iter().map(|p| crate::media::import_path(p)).collect()
}

/// Draws the sheet over `screen`; false once it is closed (a clip went in or opened, pulled down
/// by its header, or Escape).
pub fn sheet(ui: &mut Ui, session: &Session, st: &mut ClipLibraryUi, screen: Rect) -> bool {
    let z = tooncraft_core::library_sizes();
    let view = session.clip_library();
    // Match the Settings card's dimensions, scaled so the Library occupies about 1.5 times
    // its area. On smaller windows, keep the largest centred card that leaves a clear margin.
    let viewport = screen;
    let settings = tooncraft_core::settings_sheet_place(viewport.width(), viewport.height());
    let base_width = if settings.card { settings.width } else { 700.0 };
    let base_height = if settings.card { settings.height } else { 680.0 };
    let scale = (1.5_f32)
        .sqrt()
        .min((viewport.width() * 0.90 / base_width).max(0.1))
        .min((viewport.height() * 0.90 / base_height).max(0.1));
    let screen = Rect::from_center_size(viewport.center(), vec2(base_width * scale, base_height * scale));
    // a name being typed takes Escape for itself (it ends there, the sheet stays)
    let was_renaming = st.renaming.is_some();
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("clip library"));
    let p = ui.ctx().layer_painter(layer);
    p.rect_filled(viewport, 0, crate::ui::shade(theme().dim));
    let top = screen.top() + z.sheet_top + st.pull.max(0.0);
    let sheet = screen;
    let r = z.sheet_radius as u8;
    p.rect_filled(sheet, CornerRadius::same(r), c(looks().background));
    // everything under the centred Library card is out of reach
    crate::ui::sink(ui, ui.scope_id().with("library sink"), viewport);
    let modal = st.sheet.is_some();
    if st.swallow && ui.input(|i| !i.pointer.any_down()) {
        st.swallow = false;
    }
    let blocked = modal || st.popover.is_some() || st.swallow;
    let mut close = false;
    let pass = ui.ctx().cumulative_pass_nr();
    let showing = st.drawn_pass.is_some_and(|p| p.saturating_add(1) == pass);
    st.drawn_pass = Some(pass);
    if !showing {
        st.pressed_beside = false;
    }
    let (pressed, clicked, at) =
        ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_clicked(), i.pointer.interact_pos()));
    let beside = at.is_some_and(|at| !sheet.contains(at));
    if pressed && showing {
        st.pressed_beside = beside;
    }
    if !blocked && clicked && beside && st.pressed_beside {
        st.pressed_beside = false;
        return false;
    }

    // pulled down by the title's band far enough, it closes
    let head = Rect::from_min_size(pos2(screen.left(), top), vec2(screen.width() * 0.5, pj::HEADER));
    let pull = hit(ui, "library pull", head, Sense::drag());
    if pull.dragged() {
        st.pull += pull.drag_delta().y;
    } else if pull.drag_stopped() {
        if st.pull > 80.0 {
            return false;
        }
        st.pull = 0.0;
    }

    // the header, right-aligned: Select (in Import's place on the projects screen), the view mode,
    // add folder, "+"
    let select = Rect::from_min_size(
        pos2(screen.right() - z.select_right - z.select_width, top),
        vec2(z.select_width, pj::HEADER),
    );
    let label = if view.selecting { "Done" } else { "Select" };
    if area_text_button(ui, &p, select, label, pj::HEADER_TEXT_SIZE, c(looks().header_text), "library select")
        && !blocked
    {
        session.set_library_selecting(!view.selecting);
        st.renaming = None;
    }
    let mode_icon = if view.view == ViewMode::List { Icon::List } else { Icon::Grid };
    let icon_rect = |gap: f32| Rect::from_min_size(pos2(screen.right() - gap - pj::HEADER, top), vec2(50.0, 50.0));
    for (i, (gap, icon)) in pj::HEADER_ICONS.iter().zip([mode_icon, Icon::AddFolder, Icon::Add]).enumerate() {
        let r = icon_rect(*gap);
        icons::draw_on(&p, r, icon, c(looks().header_text), c(looks().background));
        if hit(ui, &format!("library icon {i}"), r, Sense::click()).clicked() && !blocked {
            match i {
                0 => {
                    st.popover = Some(Pop::View);
                    st.popover_opened_at = Some(ui.input(|i| i.time));
                }
                1 => {
                    if let Some(id) = session.add_library_folder() {
                        st.renaming = Some((id, tooncraft_core::new_folder_name()));
                    }
                }
                _ => {
                    st.popover = Some(Pop::Add);
                    st.popover_opened_at = Some(ui.input(|i| i.time));
                }
            }
        }
    }

    // the title (or the open folder's name with its back chevron, which leads out) and the tabs
    let title_mid = top + pj::TITLE_MID;
    let title_colour = if view.drop_back { c(looks().title).gamma_multiply(view.drop_alpha) } else { c(looks().title) };
    st.back = None;
    let title_right = if view.in_folder {
        let chevron =
            Rect::from_center_size(pos2(screen.left() + pj::BACK_X + 10.0, title_mid + 2.5), vec2(50.0, 50.0));
        icons::draw_on(&p, chevron, Icon::Back, title_colour, c(looks().background));
        let name = text(
            &p,
            pos2(screen.left() + pj::BACK_NAME_X, title_mid),
            Align2::LEFT_CENTER,
            &view.title,
            bold(pj::TITLE_SIZE),
            title_colour,
        );
        let back = Rect::from_min_max(pos2(screen.left() + pj::TITLE_X, name.top()), name.right_bottom());
        st.back = Some(back);
        if hit(ui, "library back", back, Sense::click()).clicked() && !blocked {
            session.library_back();
            st.scroll = 0.0;
            st.renaming = None;
        }
        name.right()
    } else {
        text(
            &p,
            pos2(screen.left() + pj::TITLE_X, title_mid),
            Align2::LEFT_CENTER,
            &view.title,
            bold(pj::TITLE_SIZE),
            title_colour,
        )
        .right()
    };
    // centred, or (a narrow window) kept clear of the title
    let tabs_at = tooncraft_core::sheet_tabs(screen.width(), title_right - screen.left());
    let seg = Rect::from_min_size(
        pos2(screen.left() + tabs_at.x, top + z.segments_top),
        vec2(tabs_at.width, z.segments_height),
    );
    p.rect_filled(seg, pj::SEGMENT_RADIUS, c(looks().segments));
    let tabs = tooncraft_core::library_tabs();
    let part_w = seg.width() / tabs.len().max(1) as f32;
    let chosen = tabs.iter().position(|t| *t == view.tab).unwrap_or(0);
    for (i, tab) in tabs.iter().enumerate() {
        let part = Rect::from_min_size(pos2(seg.left() + i as f32 * part_w, seg.top()), vec2(part_w, seg.height()));
        let response = hit(ui, &format!("library tab {i}"), part, Sense::click());
        let selected = ui.ctx().animate_bool(response.id.with("selected library tab"), i == chosen);
        let hover = ui.ctx().animate_bool(response.id.with("hover library tab"), response.hovered());
        if selected > 0.0 {
            p.rect_filled(
                part.shrink(pj::SEGMENT_INSET + (1.0 - selected) * 2.0),
                pj::SEGMENT_RADIUS - pj::SEGMENT_INSET,
                c(looks().segment_selected).gamma_multiply(selected),
            );
        } else if i > 0 && i - 1 != chosen {
            // a thin line between two parts neither chosen
            let x = part.left();
            p.line_segment(
                [pos2(x, seg.top() + 8.0), pos2(x, seg.bottom() - 8.0)],
                Stroke::new(1.5, c(theme().segment_divider)),
            );
        }
        let name = tooncraft_core::library_tab_label(*tab);
        text(&p, part.center(), Align2::CENTER_CENTER, &name, medium(pj::SEGMENT_TEXT_SIZE), c(theme().text));
        if hover > 0.0 && i != chosen {
            p.rect_filled(
                part.shrink(pj::SEGMENT_INSET),
                pj::SEGMENT_RADIUS - pj::SEGMENT_INSET,
                c(theme().highlight).gamma_multiply(hover * 0.18),
            );
        }
        if response.clicked() && !blocked {
            session.set_library_tab(*tab);
            st.scroll = 0.0;
        }
    }

    // the search field
    let search = Rect::from_min_size(
        pos2(screen.left() + pj::INSET, top + pj::SEARCH_TOP),
        vec2(screen.width() - 2.0 * pj::INSET, pj::SEARCH_HEIGHT),
    );
    p.rect_filled(search, pj::SEARCH_RADIUS, c(looks().search_fill));
    let glass =
        Rect::from_center_size(pos2(search.left() + pj::SEARCH_GLYPH_X + 8.25, search.center().y), vec2(50.0, 50.0));
    icons::draw_on(&p, glass, Icon::Search, c(looks().search_glyph), c(looks().search_fill));
    if st.search != view.search {
        st.search = view.search.clone();
    }
    let field = Rect::from_min_max(pos2(search.left() + 34.0, search.top()), search.max);
    let area = egui::Area::new(ui.scope_id().with("library search"))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(field.min);
    crate::ui::keep_over(ui.ctx(), layer, area.layer());
    let edit = area
        .show(ui.ctx(), |ui| {
            ui.put(
                Rect::from_min_size(field.min, field.size()),
                egui::TextEdit::singleline(&mut st.search)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::symmetric(0, 8))
                    .font(regular(16.5))
                    .text_color(c(looks().title))
                    .align(Align2::LEFT_CENTER),
            )
        })
        .inner;
    if edit.changed() {
        session.set_library_search(st.search.clone());
    }

    // the cells, under the search field, scrolled
    let bar_h = if view.selecting { pj::SELECT_BAR } else { 0.0 };
    let list =
        Rect::from_min_max(pos2(screen.left(), top + pj::LIST_TOP), pos2(screen.right(), screen.bottom() - bar_h));
    let grid = pj::grid_layout(screen.width());
    let content_h = match view.view {
        ViewMode::Grid => {
            let rows = view.items.len().div_ceil(grid.columns.max(1) as usize) as f32;
            pj::GRID_TOP - pj::LIST_TOP + rows * grid.pitch - pj::ROW_GAP + pj::BOTTOM_INSET
        }
        ViewMode::List => view.items.len() as f32 * pj::LIST_ROW,
    };
    let hovered = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| list.contains(at));
    if hovered && !blocked {
        st.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    st.scroll = st.scroll.clamp(0.0, (content_h - list.height()).max(0.0));
    let ppp = ui.ctx().pixels_per_point();
    let cells = p.with_clip_rect(list);
    st.cells.clear();
    for (i, item) in view.items.iter().enumerate() {
        let tapped = match view.view {
            ViewMode::Grid => {
                let cols = grid.columns.max(1) as usize;
                let cell = Rect::from_min_size(
                    pos2(
                        screen.left() + pj::INSET + (i % cols) as f32 * (grid.cell_width + grid.gap),
                        top + pj::GRID_TOP + (i / cols) as f32 * grid.pitch - st.scroll,
                    ),
                    vec2(grid.cell_width, pj::CELL_HEIGHT),
                );
                if !cell.intersects(list) {
                    continue;
                }
                st.cells.push((cell.intersect(list), item.id));
                grid_cell(ui, &cells, session, st, &view, item, cell, grid.thumb_height, ppp, list, blocked)
            }
            ViewMode::List => {
                let row = Rect::from_min_size(
                    pos2(screen.left(), list.top() + i as f32 * pj::LIST_ROW - st.scroll),
                    vec2(screen.width(), pj::LIST_ROW),
                );
                if !row.intersects(list) {
                    continue;
                }
                st.cells.push((row.intersect(list), item.id));
                list_row(ui, &cells, session, st, &view, item, row, ppp, list, blocked)
            }
        };
        close |= tapped;
    }

    if st.dragging {
        drag(ui, session, st, &view, list, ppp);
    }
    if view.selecting {
        close |= select_bar(ui, &p, session, st, &view, screen, blocked);
    }
    match st.popover {
        Some(Pop::View) => view_popover(ui, session, st, &view, icon_rect(pj::HEADER_ICONS[0]).center_bottom()),
        Some(Pop::Add) => add_menu(ui, session, st, icon_rect(pj::HEADER_ICONS[2]).center_bottom(), screen),
        None => {}
    }
    if let Some(form) = st.sheet.as_mut() {
        match crate::projects::config_sheet(ui, form, screen, "New Animation Clip") {
            SheetOutcome::Create(config) => {
                st.sheet = None;
                if session.create_animation_clip(config) {
                    close = true;
                }
            }
            SheetOutcome::Close => st.sheet = None,
            SheetOutcome::Stay => {}
        }
    }
    if let Some(notice) = view.notice.as_ref()
        && crate::projects::top_alert(ui, screen, "Not Everything Was Copied", notice, &[("OK", false)]).is_some()
    {
        session.dismiss_library_notice();
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if st.dragging {
            st.dragging = false;
            session.library_drag_cancel();
        } else if st.sheet.is_some() {
            st.sheet = None;
        } else if st.popover.is_some() {
            st.popover = None;
            st.popover_opened_at = None;
        } else if !was_renaming {
            return false;
        }
    }
    // what a tap changed shows on the next frame
    if ui.input(|i| !i.events.is_empty()) {
        ui.ctx().request_repaint();
    }
    !close
}

/// Takes presses on `rect` above the editor (the sheet lies over it).
fn hit(ui: &Ui, id: &str, rect: Rect, sense: Sense) -> egui::Response {
    let area = egui::Area::new(ui.scope_id().with(("library hit", id)))
        .constrain(false)
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min);
    area.show(ui.ctx(), |ui| ui.allocate_rect(Rect::from_min_size(rect.min, rect.size()), sense)).inner
}

/// A text button drawn on the sheet's painter; whether it was clicked.
fn area_text_button(ui: &Ui, p: &egui::Painter, rect: Rect, label: &str, size: f32, colour: Color32, id: &str) -> bool {
    text(p, rect.center(), Align2::CENTER_CENTER, label, regular(size), colour);
    hit(ui, id, rect, Sense::click()).clicked()
}

/// The clip's picture, cut to fill `rect`, as a texture made once per version and size.
fn thumbnail(
    ui: &Ui,
    session: &Session,
    st: &mut ClipLibraryUi,
    item: &ClipLibraryItem,
    rect: Rect,
    ppp: f32,
) -> Option<egui::TextureHandle> {
    let size = [(rect.width() * ppp).round().max(1.0) as u32, (rect.height() * ppp).round().max(1.0) as u32];
    // those made since (a big rig's picture takes long: made away from this thread)
    for m in session.take_clip_pictures() {
        if let PictureKey::Clip { clip, width, height } = m.key {
            let tex = m.picture.as_ref().map(|t| {
                let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
                ui.ctx().load_texture(format!("clip {clip}"), image, egui::TextureOptions::LINEAR)
            });
            st.thumbs.insert(clip, (m.version, [width, height], tex));
        }
    }
    if session.clip_pictures_pending() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    }
    let had = st.thumbs.get(&item.id);
    if had.is_none_or(|(version, made, _)| *version != item.version || *made != size) {
        session.want_picture(PictureKey::Clip { clip: item.id, width: size[0], height: size[1] }, item.version);
    }
    // (the one it had shows meanwhile)
    had.and_then(|(_, _, tex)| tex.clone())
}

/// Paints a clip's picture in `rect` (on white, its corners rounded).
fn picture(
    ui: &Ui,
    p: &egui::Painter,
    session: &Session,
    st: &mut ClipLibraryUi,
    item: &ClipLibraryItem,
    rect: Rect,
    ppp: f32,
) {
    if item.kind == LibraryItemKind::Folder {
        // the folder's picture, drawn in a box of 50 units round it as the projects screen's
        let folder_box = rect.width().min(pj::FOLDER_WIDTH);
        let side = folder_box * 50.0 / 40.0;
        let at =
            Rect::from_center_size(rect.center() - vec2(0.0, folder_box / pj::FOLDER_WIDTH * 1.75), vec2(side, side));
        icons::draw_on(p, at, Icon::FolderBack, c(looks().folder_back), c(looks().background));
        icons::draw_on(p, at, Icon::FolderFront, c(looks().folder_front), c(looks().background));
        return;
    }
    p.rect_filled(rect, pj::THUMB_RADIUS, Color32::WHITE);
    // a video or a sound: its icon on white
    let icon = match item.kind {
        LibraryItemKind::Video => Some(Icon::ExportVideo),
        LibraryItemKind::Sound => Some(Icon::Audio),
        _ => None,
    };
    if let Some(icon) = icon {
        let side = rect.width().min(rect.height()) * 0.5;
        let at = Rect::from_center_size(rect.center(), vec2(side, side));
        icons::draw_on(p, at, icon, Color32::from_gray(0x8E), Color32::WHITE);
        return;
    }
    if let Some(tex) = thumbnail(ui, session, st, item, rect, ppp) {
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let shape = egui::epaint::RectShape::filled(rect, pj::THUMB_RADIUS, Color32::WHITE).with_texture(tex.id(), uv);
        p.add(shape);
    }
}

/// The name under a cell, or its field while it is being renamed.
#[allow(clippy::too_many_arguments)]
fn name_line(
    ui: &mut Ui,
    p: &egui::Painter,
    session: &Session,
    st: &mut ClipLibraryUi,
    item: &ClipLibraryItem,
    rect: Rect,
    font: FontId,
    blocked: bool,
    selecting: bool,
) {
    let editing = st.renaming.as_ref().is_some_and(|(id, _)| *id == item.id);
    if editing {
        let mut done = crate::ui::Typed::Going;
        let area = egui::Area::new(ui.scope_id().with(("clip name", item.id)))
            .constrain(false)
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min);
        crate::ui::keep_over(ui.ctx(), p.layer_id(), area.layer());
        if let Some((_, name)) = st.renaming.as_mut() {
            let edit = area
                .show(ui.ctx(), |ui| {
                    ui.put(
                        Rect::from_min_size(rect.min, rect.size()),
                        egui::TextEdit::singleline(name)
                            .frame(egui::Frame::NONE)
                            .margin(egui::Margin::ZERO)
                            .font(font)
                            .text_color(c(looks().name))
                            .align(Align2::LEFT_CENTER),
                    )
                })
                .inner;
            done = crate::ui::typing(ui, &edit, name);
        }
        if done != crate::ui::Typed::Going
            && let Some((id, name)) = st.renaming.take()
            && done == crate::ui::Typed::Kept
        {
            session.rename_clip(id, name);
        }
        return;
    }
    text(p, pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, &item.name, font, c(looks().name));
    // tapping the name renames it in place
    if hit(ui, &format!("clip name {}", item.id), rect, Sense::click()).clicked() && !blocked && !selecting {
        st.renaming = Some((item.id, item.name.clone()));
    }
}

/// What a tap, long press or drag on a cell's picture does; true when the Library is to close.
fn press(response: &egui::Response, session: &Session, st: &mut ClipLibraryUi, item: &ClipLibraryItem) -> bool {
    if response.drag_started() && st.renaming.is_none() {
        session.library_drag_start(item.id);
        st.dragging = true;
        return false;
    }
    if response.long_touched() || response.secondary_clicked() {
        session.library_long_press(item.id);
        st.renaming = None;
        return false;
    }
    response.clicked() && session.library_tap(item.id)
}

#[allow(clippy::too_many_arguments)]
fn grid_cell(
    ui: &mut Ui,
    p: &egui::Painter,
    session: &Session,
    st: &mut ClipLibraryUi,
    view: &ClipLibraryView,
    item: &ClipLibraryItem,
    cell: Rect,
    thumb_h: f32,
    ppp: f32,
    list: Rect,
    blocked: bool,
) -> bool {
    let folder = item.kind == LibraryItemKind::Folder;
    let frame = if folder { vec![0.0, cell.width()] } else { pj::thumb_frame(cell.width(), item.width, item.height) };
    let (tx, tw) = (frame.first().copied().unwrap_or(0.0), frame.get(1).copied().unwrap_or(cell.width()));
    let thumb = Rect::from_min_size(pos2(cell.left() + tx, cell.top()), vec2(tw, thumb_h));
    picture(ui, p, session, st, item, thumb, ppp);
    drop_mark(p, view, item, thumb);
    if view.selecting {
        if item.selected && !folder {
            p.rect_stroke(
                thumb,
                pj::THUMB_RADIUS,
                Stroke::new(pj::CHECK_BORDER, c(looks().check_fill)),
                StrokeKind::Inside,
            );
        }
        check_circle(p, pos2(cell.center().x, cell.top() + pj::CHECK_Y), item.selected);
    }
    let desc = pj::description_frame(cell.width(), if folder { pj::FOLDER_WIDTH } else { tw });
    let (dx, dw) = (desc.first().copied().unwrap_or(0.0), desc.get(1).copied().unwrap_or(cell.width()));
    let name = Rect::from_min_size(pos2(cell.left() + dx, thumb.bottom() + pj::NAME_GAP), vec2(dw, pj::NAME_HEIGHT));
    let font = if folder { regular(pj::FOLDER_NAME_SIZE) } else { medium(pj::NAME_SIZE) };
    if name.intersects(list) {
        name_line(ui, p, session, st, item, name, font, blocked, view.selecting);
    }
    text(
        p,
        pos2(name.left(), thumb.bottom() + pj::DETAIL_MID),
        Align2::LEFT_CENTER,
        &item.detail,
        regular(pj::DETAIL_SIZE),
        c(looks().detail),
    );
    let response = hit(ui, &format!("clip cell {}", item.id), thumb.intersect(list), Sense::click_and_drag());
    !blocked && press(&response, session, st, item)
}

#[allow(clippy::too_many_arguments)]
fn list_row(
    ui: &mut Ui,
    p: &egui::Painter,
    session: &Session,
    st: &mut ClipLibraryUi,
    view: &ClipLibraryView,
    item: &ClipLibraryItem,
    row: Rect,
    ppp: f32,
    list: Rect,
    blocked: bool,
) -> bool {
    let thumb = Rect::from_min_size(
        pos2(row.left() + pj::LIST_THUMB_X, row.top() + pj::LIST_THUMB_Y),
        vec2(pj::LIST_THUMB, pj::LIST_THUMB),
    );
    picture(ui, p, session, st, item, thumb, ppp);
    drop_mark(p, view, item, thumb);
    if view.selecting {
        check_circle(p, thumb.center(), item.selected);
    }
    let name = Rect::from_min_size(
        pos2(row.left() + pj::LIST_TEXT_X, row.top() + pj::LIST_NAME_MID - pj::NAME_HEIGHT / 2.0),
        vec2(row.width() - pj::LIST_TEXT_X - pj::INSET, pj::NAME_HEIGHT),
    );
    let whole = Rect::from_min_max(row.min, pos2(name.left() - 4.0, row.bottom())).intersect(list);
    if name.intersects(list) {
        name_line(ui, p, session, st, item, name, medium(pj::NAME_SIZE), blocked, view.selecting);
    }
    text(
        p,
        pos2(name.left(), row.top() + pj::LIST_DETAIL_MID),
        Align2::LEFT_CENTER,
        &item.detail,
        regular(pj::DETAIL_SIZE),
        c(looks().detail),
    );
    let y = row.bottom() - 0.5;
    p.line_segment(
        [pos2(row.left() + pj::LIST_TEXT_X, y), pos2(row.right() - pj::INSET, y)],
        Stroke::new(1.0, c(looks().separator)),
    );
    let response = hit(ui, &format!("clip row {}", item.id), whole, Sense::click_and_drag());
    !blocked && press(&response, session, st, item)
}

/// The cell a drop would land on, ringed, shown at the opacity the core says (it flickers before
/// a folder opens).
fn drop_mark(p: &egui::Painter, view: &ClipLibraryView, item: &ClipLibraryItem, thumb: Rect) {
    if view.drop_target != Some(item.id) {
        return;
    }
    if view.drop_alpha < 1.0 {
        p.rect_filled(thumb, pj::THUMB_RADIUS, c(looks().background).gamma_multiply(1.0 - view.drop_alpha));
    }
    p.rect_stroke(thumb, pj::THUMB_RADIUS, Stroke::new(pj::CHECK_BORDER, c(looks().check_fill)), StrokeKind::Inside);
}

/// A drag of cells under way: what is under the pointer told to the core every frame (its hover
/// opens folders), the first cell's picture following the pointer with the count when there are
/// more, and the drop when it is let go.
fn drag(ui: &mut Ui, session: &Session, st: &mut ClipLibraryUi, view: &ClipLibraryView, list: Rect, ppp: f32) {
    let Some(at) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let target = if st.back.is_some_and(|b| b.contains(at)) {
        LibraryDropTarget::Back
    } else if let Some((_, id)) = st.cells.iter().find(|(r, _)| r.contains(at)) {
        LibraryDropTarget::Item { id: *id }
    } else if list.contains(at) {
        LibraryDropTarget::Grid
    } else {
        LibraryDropTarget::Outside
    };
    if ui.input(|i| !i.pointer.any_down()) {
        st.dragging = false;
        if let Some(id) = session.library_drop(target) {
            st.renaming = Some((id, tooncraft_core::new_folder_name()));
        }
        return;
    }
    session.library_drag_over(target, ui.input(|i| i.time));
    ui.ctx().request_repaint();
    // the lifted picture, under the pointer
    let Some(first) = view.dragging.first().and_then(|id| view.items.iter().find(|i| i.id == *id)) else { return };
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("library dragged"));
    let p = ui.ctx().layer_painter(layer);
    let side = pj::LIST_THUMB * 1.5;
    let size = if first.kind == LibraryItemKind::Folder || first.width == 0 || first.height == 0 {
        vec2(side, side)
    } else {
        let k = side / first.width.max(first.height) as f32;
        vec2(first.width as f32 * k, first.height as f32 * k)
    };
    let rect = Rect::from_center_size(at, size);
    let item = first.clone();
    picture(ui, &p, session, st, &item, rect, ppp);
    if view.dragging.len() > 1 {
        let badge = pos2(rect.right(), rect.top());
        p.circle_filled(badge, 11.0, c(looks().check_fill));
        text(&p, badge, Align2::CENTER_CENTER, &view.dragging.len().to_string(), medium(13.0), Color32::WHITE);
    }
}

/// Select mode's bar at the bottom; true when the Library is to close (Insert, Edit).
fn select_bar(
    ui: &mut Ui,
    p: &egui::Painter,
    session: &Session,
    st: &mut ClipLibraryUi,
    view: &ClipLibraryView,
    screen: Rect,
    blocked: bool,
) -> bool {
    let bar = Rect::from_min_max(pos2(screen.left(), screen.bottom() - pj::SELECT_BAR), screen.max);
    p.rect_filled(bar, 0, c(looks().bar));
    hit(ui, "library bar", bar, Sense::click());
    let shown: Vec<_> = view.actions.iter().filter(|a| a.shown).collect();
    let labels: Vec<String> = shown.iter().map(|a| tooncraft_core::clip_action_label(a.action)).collect();
    let widths: Vec<f32> = labels
        .iter()
        .map(|l| p.layout_no_wrap(l.clone(), regular(pj::SELECT_TEXT_SIZE), Color32::WHITE).size().x)
        .collect();
    let xs = pj::select_bar_layout(screen.width(), widths.clone());
    let mut close = false;
    for (i, (a, x)) in shown.iter().zip(xs).enumerate() {
        let w = widths.get(i).copied().unwrap_or(40.0);
        let r = Rect::from_min_size(
            pos2(screen.left() + x - pj::SELECT_PAD, bar.top()),
            vec2(w + 2.0 * pj::SELECT_PAD, pj::SELECT_BAR),
        );
        let colour = c(if a.enabled { looks().bar_text } else { looks().bar_text_disabled });
        let label = labels.get(i).cloned().unwrap_or_default();
        if !area_text_button(ui, p, r, &label, pj::SELECT_TEXT_SIZE, colour, &format!("library bar {i}"))
            || !a.enabled
            || blocked
        {
            continue;
        }
        let one = session.library_checked_one();
        let name = one.and_then(|id| view.items.iter().find(|item| item.id == id)).map(|item| item.name.clone());
        close |= session.library_action(a.action);
        if a.action == ClipAction::Rename
            && let (Some(id), Some(name)) = (one, name)
        {
            st.renaming = Some((id, name));
        }
    }
    close
}

/// The view popover under the view mode button (`anchor` its bottom middle): Grid or List, and
/// the order.
fn view_popover(ui: &mut Ui, session: &Session, st: &mut ClipLibraryUi, view: &ClipLibraryView, anchor: Pos2) {
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("library view popover"));
    let p = ui.ctx().layer_painter(layer);
    let tip = anchor + vec2(0.0, 1.5);
    let sorts = tooncraft_core::library_sorts();
    let height = 2.0 * pj::POPOVER_PAD
        + (2 + sorts.len()) as f32 * pj::POPOVER_ROW
        + 2.0 * pj::POPOVER_GAP
        + 1.0
        + pj::POPOVER_SECTION;
    let card = Rect::from_min_size(
        pos2(anchor.x - pj::POPOVER_WIDTH / 2.0, tip.y + pj::ARROW),
        vec2(pj::POPOVER_WIDTH, height),
    );
    popover_with_arrow(&p, card, tip, c(looks().background), c(looks().popover_border));
    hit(ui, "library view card", card, Sense::click());
    let mut y = card.top() + pj::POPOVER_PAD;
    let glyph_at =
        |r: Rect| Rect::from_center_size(pos2(card.left() + pj::POPOVER_ICON_X + 20.0, r.center().y), vec2(50.0, 50.0));
    let label_at = |p: &egui::Painter, r: Rect, label: &str| {
        text(
            p,
            pos2(card.left() + pj::POPOVER_LABEL_X, r.center().y),
            Align2::LEFT_CENTER,
            label,
            regular(pj::POPOVER_TEXT_SIZE),
            c(looks().title),
        );
    };
    for (label, icon, mode) in [("Grid", Icon::Grid, ViewMode::Grid), ("List", Icon::List, ViewMode::List)] {
        let r = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), pj::POPOVER_ROW));
        icons::draw_on(&p, glyph_at(r), icon, c(looks().title), c(looks().background));
        label_at(&p, r, label);
        if hit(ui, &format!("library view {label}"), r, Sense::click()).clicked() {
            session.set_library_view(mode);
            st.scroll = 0.0;
        }
        y += pj::POPOVER_ROW;
    }
    y += pj::POPOVER_GAP;
    p.line_segment(
        [pos2(card.left(), y + 0.5), pos2(card.right(), y + 0.5)],
        Stroke::new(1.0, c(looks().popover_separator)),
    );
    y += 1.0 + pj::POPOVER_GAP;
    text(
        &p,
        pos2(card.left() + 15.5, y + pj::POPOVER_SECTION / 2.0),
        Align2::LEFT_CENTER,
        "Sort by",
        regular(pj::POPOVER_SECTION_SIZE),
        c(looks().title),
    );
    y += pj::POPOVER_SECTION;
    for order in sorts {
        let r = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), pj::POPOVER_ROW));
        if view.sort == order {
            icons::draw_on(&p, glyph_at(r), Icon::Tick, c(looks().title), c(looks().background));
        }
        let label = match order {
            SortOrder::Name => "Name",
            SortOrder::LastModified => "Last Modified",
            SortOrder::LastCreated => "Last Created",
            SortOrder::Kind => "Kind",
        };
        label_at(&p, r, label);
        if hit(ui, &format!("library sort {label}"), r, Sense::click()).clicked() {
            session.set_library_sort(order);
        }
        y += pj::POPOVER_ROW;
    }
    close_on_click_outside(ui, st, card.expand2(vec2(0.0, pj::ARROW)));
}

/// The "+" menu under the "+" button (`anchor` its bottom middle), its right edge near the
/// screen's: Create Animation Clip | Import from Photos, Import from Files.
fn add_menu(ui: &mut Ui, session: &Session, st: &mut ClipLibraryUi, anchor: Pos2, screen: Rect) {
    let z = tooncraft_core::library_sizes();
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("library add menu"));
    let p = ui.ctx().layer_painter(layer);
    let groups = tooncraft_core::clip_add_menu();
    let rows: usize = groups.iter().map(Vec::len).sum();
    let height =
        2.0 * z.menu_pad + rows as f32 * z.menu_row + groups.len().saturating_sub(1) as f32 * (2.0 * z.menu_gap + 1.0);
    let tip = anchor + vec2(0.0, 1.5);
    let right = (screen.right() - 9.5).max(anchor.x + 20.0);
    let card = Rect::from_min_size(pos2(right - z.menu_width, tip.y + pj::ARROW), vec2(z.menu_width, height));
    popover_with_arrow(&p, card, tip, c(looks().background), c(looks().popover_border));
    hit(ui, "library add card", card, Sense::click());
    let mut y = card.top() + z.menu_pad;
    for (g, group) in groups.iter().enumerate() {
        if g > 0 {
            y += z.menu_gap;
            p.line_segment(
                [pos2(card.left(), y + 0.5), pos2(card.right(), y + 0.5)],
                Stroke::new(1.0, c(looks().popover_separator)),
            );
            y += 1.0 + z.menu_gap;
        }
        for item in group {
            let r = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), z.menu_row));
            let icon = match item {
                ClipAddItem::CreateClip => Icon::Add,
                ClipAddItem::ImportPhotos => Icon::ExportImage,
                ClipAddItem::ImportFiles => Icon::ExportProject,
            };
            let glyph = Rect::from_center_size(pos2(card.left() + z.menu_icon_x, r.center().y), vec2(44.0, 44.0));
            icons::draw_on(&p, glyph, icon, c(looks().title), c(looks().background));
            text(
                &p,
                pos2(card.left() + z.menu_label_x, r.center().y),
                Align2::LEFT_CENTER,
                &tooncraft_core::clip_add_label(*item),
                regular(z.menu_text_size),
                c(looks().title),
            );
            if hit(ui, &format!("library add {item:?}"), r, Sense::click()).clicked() {
                st.popover = None;
                st.popover_opened_at = None;
                st.swallow = true;
                match item {
                    ClipAddItem::CreateClip => {
                        session.set_library_tab(tooncraft_core::LibraryTab::AnimationClips);
                        st.open_form(session);
                    }
                    ClipAddItem::ImportPhotos => st.import(session, true),
                    ClipAddItem::ImportFiles => st.import(session, false),
                }
            }
            y += z.menu_row;
        }
    }
    close_on_click_outside(ui, st, card.expand2(vec2(0.0, pj::ARROW)));
}

fn close_on_click_outside(ui: &Ui, st: &mut ClipLibraryUi, keep: Rect) {
    let (now, outside) = ui
        .input(|i| (i.time, i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !keep.contains(at))));
    // The opening press is still present when the newly opened card is painted later in this
    // frame. Ignore only that press; a later press on the trigger itself closes the card.
    let opening_press = st.popover_opened_at == Some(now);
    if outside && !opening_press {
        st.popover = None;
        st.popover_opened_at = None;
        st.swallow = true;
    }
}
