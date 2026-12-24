//! The projects screen in egui: the header (Help, Select, Import, the view mode, add folder, add),
//! the title or the open folder's back button, the search field, the projects and folders as a
//! grid or a list, select mode with its bar, the view popover, the Help card, the New Project
//! sheet, and Import's progress sheet (files picked or dropped on the window). What each does,
//! and every size and colour, is the core's (`library`, `projects`).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SendError, Sender, channel};

use crate::ui::looks;
use crate::ui::theme;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::alert;
use tooncraft_core::chrome::cards::{SliderDrag, slider_drag};
use tooncraft_core::library::{self, LibraryItem, LibraryView, ProjectConfig, ProjectLibrary};
use tooncraft_core::projects as pj;
use tooncraft_core::{DropOutcome, DropTarget, ItemKind, SortOrder, TapOutcome, ViewMode};

use crate::copy_out::Copying;
use crate::icons::{self, Icon};
use crate::scroll::ScrollList;
use crate::ui::{bold, c, medium, semibold};

/// What the screen itself keeps: its popovers and sheet, the name being edited, the search text,
/// the scroll, the pictures made.
#[derive(Default)]
pub struct ProjectsUi {
    pub popover: Option<Pop>,
    pub sheet: Option<Sheet>,
    /// The item whose name is being edited, and the name so far.
    pub renaming: Option<(String, String)>,
    /// Delete was asked for: the alert shows what the core asks, about the items it names.
    pub confirm_delete: Option<tooncraft_core::DeletePrompt>,
    /// The session, for imports that go to the app's brushes and fonts.
    pub session: Option<std::sync::Arc<tooncraft_core::Session>>,
    /// Something went wrong: the alert says what.
    pub message: Option<String>,
    /// The Help card's Share Log was tapped: the app saves the log to send (`main`).
    pub share_log: bool,
    /// A Help page (or Leave a Review's question) over the screen.
    pub help: crate::help_pages::HelpPages,
    search: String,
    scroll: f32,
    /// A project an Import made, to scroll into sight on the next frame.
    show_item: Option<String>,
    /// The cells scrolling into sight: from, to, and when it began.
    scroll_to: Option<(f32, f32, f64)>,
    /// The screen's safe insets at the top and bottom (the bars of a system that has them).
    pub insets: (f32, f32),
    /// A press closed a popover: until it is let go, it reaches nothing under it.
    swallow: bool,
    /// Project files to hand out, each asked where to once the one before is copied; and the copy
    /// under way, with where it goes.
    to_save: std::collections::VecDeque<tooncraft_core::ExportFile>,
    saving: Option<(std::path::PathBuf, Copying)>,
    /// The damaged project whose popover shows (with the picture it points at), the one whose
    /// Export asks first, and a restore's title-only alert since when.
    damaged: Option<(String, Rect)>,
    export_damaged: Option<String>,
    notice: Option<(String, f64)>,
    /// Each cell's picture as last drawn, for the popover Edit opens.
    pictures: HashMap<String, Rect>,
    /// A cell is being dragged: where the pointer was last, what it was over, and the held cell
    /// (its picture follows the pointer, also out of the folder it was in).
    drag: Option<(Pos2, DropTarget, Option<LibraryItem>)>,
    thumbs: HashMap<String, (u64, [u32; 2], egui::TextureHandle)>,
    renames: Option<Renames>,
}

/// The renames asked for, done in turn on a thread of their own: a big project's file takes a while
/// to write again, and the screen shows the new name meanwhile.
struct Renames {
    asked: Sender<(String, String)>,
    /// Each one over: why it failed, if it did.
    over: Receiver<Option<String>>,
    under_way: usize,
}

impl Renames {
    fn on(library: &Arc<ProjectLibrary>) -> Renames {
        let (asked, jobs) = channel::<(String, String)>();
        let (tell, over) = channel();
        let library = Arc::clone(library);
        let spawned = std::thread::Builder::new().name("rename".into()).spawn(move || {
            for (id, name) in jobs {
                let failed = library.rename(id, name).err().map(|e| e.to_string());
                // (no screen left to tell: the rest are still done)
                let _ = tell.send(failed);
            }
        });
        if let Err(e) = spawned {
            log::warn!("no thread to rename on: {e}");
        }
        Renames { asked, over, under_way: 0 }
    }
}

impl ProjectsUi {
    /// Names item `id` `name`: shown at once, its file following away from the window's thread.
    fn rename(&mut self, library: &Arc<ProjectLibrary>, id: String, name: String) {
        library.show_renamed(id.clone(), name.clone());
        let renames = self.renames.get_or_insert_with(|| Renames::on(library));
        match renames.asked.send((id, name)) {
            Ok(()) => renames.under_way += 1,
            // (no thread could be made: here, then)
            Err(SendError((id, name))) => {
                if let Err(e) = library.rename(id, name) {
                    self.rename_failed(&e.to_string());
                }
            }
        }
    }

    /// Takes in the renames that are over, telling one that failed; whether any is still under way.
    fn renames_over(&mut self) -> bool {
        let Some(renames) = &mut self.renames else { return false };
        let over: Vec<Option<String>> = renames.over.try_iter().collect();
        renames.under_way = renames.under_way.saturating_sub(over.len());
        let going = renames.under_way > 0;
        for e in over.into_iter().flatten() {
            self.rename_failed(&e);
        }
        going
    }

    fn rename_failed(&mut self, why: &str) {
        self.message = Some(format!("It couldn't be renamed: {why}"));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pop {
    View,
    Help,
    /// The damaged project's (see [`ProjectsUi`]'s `damaged`).
    Damaged,
}

/// The New Project sheet's values as typed.
pub struct Sheet {
    pub name: String,
    pub width: String,
    pub height: String,
    pub fps: u32,
    pub fps_text: String,
    pub keyframing: bool,
    pub recent: Vec<ProjectConfig>,
    dragging: bool,
    /// The name field selects all when it gets the keyboard.
    name_focused: bool,
    /// It lies over a sheet that is itself over the editor (the Library), so its layers go higher.
    pub raised: bool,
    /// How far its rows are scrolled (a short window), and a press on its slider.
    pub scroll: f32,
    press: Option<SheetPress>,
}

/// A press on the sheet's FPS slider, kept between frames: where it went down and was last, and the
/// way it goes (the core's `slider_drag`: up or down scrolls the rows while they don't all show;
/// across is the slider's).
#[derive(Clone, Copy, Debug, PartialEq)]
struct SheetPress {
    start: Pos2,
    last: Pos2,
    way: SliderDrag,
}

impl Sheet {
    pub fn new(recent: Vec<ProjectConfig>) -> Sheet {
        Sheet::starting(library::default_project_config(), recent)
    }

    /// The form filled with `d` to start with, `recent` beside the presets.
    pub fn starting(d: ProjectConfig, recent: Vec<ProjectConfig>) -> Sheet {
        Sheet {
            name: d.name,
            width: d.width.to_string(),
            height: d.height.to_string(),
            fps: d.fps,
            fps_text: d.fps.to_string(),
            keyframing: d.keyframing,
            recent,
            dragging: false,
            name_focused: false,
            raised: false,
            scroll: 0.0,
            press: None,
        }
    }

    fn take(&mut self, c: &ProjectConfig) {
        self.width = c.width.to_string();
        self.height = c.height.to_string();
        self.fps = c.fps;
        self.fps_text = c.fps.to_string();
        self.keyframing = c.keyframing;
    }

    fn config(&self) -> ProjectConfig {
        let d = library::default_project_config();
        library::checked_project_config(ProjectConfig {
            name: self.name.clone(),
            width: library::number_from_text(self.width.clone(), 1, 4096, d.width),
            height: library::number_from_text(self.height.clone(), 1, 4096, d.height),
            fps: self.fps,
            keyframing: self.keyframing,
        })
    }
}

/// Places text by the middle of its capitals.
pub(crate) fn text(p: &egui::Painter, at: Pos2, align: Align2, s: &str, font: FontId, colour: Color32) -> Rect {
    p.text(at, align, s, font, colour)
}

pub(crate) fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// A text button: its frame, the text centred in it; returns whether it was clicked.
fn text_button(ui: &mut Ui, rect: Rect, label: &str, size: f32, colour: Color32, id: &str) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    text(ui.painter(), rect.center(), Align2::CENTER_CENTER, label, regular(size), colour);
    response.clicked()
}

/// The projects screen; returns the project file to open in the editor, when one is picked.
pub fn show(ui: &mut Ui, library: &Arc<ProjectLibrary>, st: &mut ProjectsUi) -> Option<String> {
    let screen = ui.max_rect();
    let (top_inset, bottom_inset) = st.insets;
    if st.renames_over() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    }
    let view = library.view();
    let p = ui.painter().clone();
    p.rect_filled(screen, 0, c(looks().background));
    let top = screen.top() + top_inset;
    let importing = library.importing();
    let modal = st.sheet.is_some()
        || st.confirm_delete.is_some()
        || st.message.is_some()
        || st.export_damaged.is_some()
        || st.saving.is_some()
        || importing;
    if st.swallow && ui.input(|i| !i.pointer.any_down()) {
        st.swallow = false;
    }
    // the cells take no taps while something lies over them
    let blocked = modal || st.popover.is_some() || st.swallow;
    let mut open = None;

    // the header, right-aligned
    let xs = tooncraft_core::projects::header_positions(screen.width());
    let widths = tooncraft_core::projects::header_text_widths();
    let x_at = |i: usize| screen.left() + xs.get(i).copied().unwrap_or(0.0);
    let header_rect = |i: usize, w: f32| Rect::from_min_size(pos2(x_at(i), top), vec2(w, pj::HEADER));
    let labels = ["Help", if view.selecting { "Done" } else { "Select" }, "Import"];
    for (i, label) in labels.iter().enumerate() {
        let r = header_rect(i, widths.get(i).copied().unwrap_or(50.0));
        if text_button(ui, r, label, pj::HEADER_TEXT_SIZE, c(looks().header_text), label) && !modal {
            match i {
                0 => st.popover = Some(Pop::Help),
                1 => library.set_selecting(!view.selecting),
                _ => import(library, st),
            }
        }
    }
    let mode_icon = if view.view == ViewMode::List { Icon::List } else { Icon::Grid };
    for (i, icon) in [(3, mode_icon), (4, Icon::AddFolder), (5, Icon::Add)] {
        let r = header_rect(i, pj::HEADER);
        let response = ui.interact(r, ui.scope_id().with(("header icon", i)), Sense::click());
        icons::draw_on(&p, r, icon, c(looks().header_text), c(looks().background));
        if response.clicked() && !modal {
            match i {
                3 => st.popover = if st.popover == Some(Pop::View) { None } else { Some(Pop::View) },
                4 => match library.add_folder() {
                    Ok(id) => {
                        st.renaming = Some((id, library::UNNAMED.to_owned()));
                    }
                    Err(e) => st.message = Some(format!("The folder couldn't be made: {e}")),
                },
                _ => st.sheet = Some(Sheet::new(library.recent_configs())),
            }
        }
    }

    // the title, or the open folder's name with its back chevron
    let title_mid = top + pj::TITLE_MID;
    if view.in_folder {
        let chevron =
            Rect::from_center_size(pos2(screen.left() + pj::BACK_X + 10.0, title_mid + 2.5), vec2(50.0, 50.0));
        icons::draw_on(&p, chevron, Icon::Back, c(looks().title), c(looks().background));
        let name = text(
            &p,
            pos2(screen.left() + pj::BACK_NAME_X, title_mid),
            Align2::LEFT_CENTER,
            &view.title,
            bold(pj::TITLE_SIZE),
            c(looks().title),
        );
        let hit = Rect::from_min_max(pos2(screen.left() + pj::TITLE_X, name.top()), name.right_bottom());
        if ui.interact(hit, ui.scope_id().with("back"), Sense::click()).clicked() && !modal {
            library.back();
            st.search.clear();
            st.scroll = 0.0;
            st.scroll_to = None;
        }
    } else {
        text(
            &p,
            pos2(screen.left() + pj::TITLE_X, title_mid),
            Align2::LEFT_CENTER,
            &view.title,
            bold(pj::TITLE_SIZE),
            c(looks().title),
        );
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
    let field = Rect::from_min_max(pos2(search.left() + 34.0, search.top()), search.max);
    if st.search != view.search {
        st.search = view.search.clone();
    }
    let edit = ui.put(
        field,
        egui::TextEdit::singleline(&mut st.search)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::symmetric(0, 8))
            .font(regular(16.5))
            .text_color(c(looks().title))
            .align(Align2::LEFT_CENTER),
    );
    if edit.changed() {
        library.set_search(st.search.clone());
    }

    // the cells, under the search field, scrolled
    let bar_h = if view.selecting { pj::SELECT_BAR + bottom_inset } else { 0.0 };
    let area =
        Rect::from_min_max(pos2(screen.left(), top + pj::LIST_TOP), pos2(screen.right(), screen.bottom() - bar_h));
    let grid = tooncraft_core::projects::grid_layout(screen.width());
    let list = view.view == ViewMode::List;
    let content_h = tooncraft_core::projects::content_height(screen.width(), list, view.items.len() as u32);
    // a project an Import made scrolls into sight
    let now = ui.input(|i| i.time);
    if let Some(id) = st.show_item.take()
        && let Some(to) = library.scroll_to_item(id, screen.width(), area.height(), st.scroll)
        && to != st.scroll
    {
        st.scroll_to = Some((st.scroll, to, now));
    }
    if let Some((from, to, began)) = st.scroll_to {
        st.scroll = tooncraft_core::projects::scroll_between(from, to, (now - began) as f32);
        if st.scroll == to {
            st.scroll_to = None;
        }
        ui.ctx().request_repaint();
    }
    let hovered = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| area.contains(at));
    let over = hovered && !modal && st.popover.is_none();
    let scrolled = crate::scroll::list(ScrollList::Projects, area, content_h - area.height(), over).show(ui, st.scroll);
    if scrolled != st.scroll {
        st.scroll = scrolled;
        st.scroll_to = None;
    }
    let mut cells = ui.new_child(egui::UiBuilder::new().max_rect(area));
    cells.set_clip_rect(area);
    let ppp = ui.ctx().pixels_per_point();
    for (i, item) in view.items.iter().enumerate() {
        let picked = match view.view {
            ViewMode::Grid => {
                let (col, row) = (i % grid.columns.max(1) as usize, i / grid.columns.max(1) as usize);
                let cell = Rect::from_min_size(
                    pos2(
                        screen.left() + pj::INSET + col as f32 * (grid.cell_width + grid.gap),
                        top + pj::GRID_TOP + row as f32 * grid.pitch - st.scroll,
                    ),
                    vec2(grid.cell_width, pj::CELL_HEIGHT),
                );
                if !cell.intersects(area) {
                    continue;
                }
                grid_cell(&mut cells, library, st, &view, item, cell, grid.thumb_height, ppp, blocked)
            }
            ViewMode::List => {
                let row = Rect::from_min_size(
                    pos2(screen.left(), area.top() + i as f32 * pj::LIST_ROW - st.scroll),
                    vec2(screen.width(), pj::LIST_ROW),
                );
                if !row.intersects(area) {
                    continue;
                }
                list_row(&mut cells, library, st, &view, item, row, ppp, blocked)
            }
        };
        if picked.is_some() {
            open = picked;
        }
    }

    drag(ui, library, st, &view, screen, area, top, ppp);

    if view.selecting
        && let Some(path) = select_bar(ui, library, st, &view, screen, bottom_inset, modal)
    {
        open = Some(path);
    }
    match st.popover {
        Some(Pop::View) => view_popover(ui, library, st, &view, pos2(x_at(3) + 25.0, top + pj::HEADER)),
        Some(Pop::Help) => projects_help(ui, st, screen),
        Some(Pop::Damaged) => {
            if let Some(path) = damaged_popover(ui, library, st, screen) {
                open = Some(path);
            }
        }
        None => {}
    }
    crate::help_pages::show(ui, screen, &mut st.help);
    if st.popover != Some(Pop::Damaged) {
        st.damaged = None;
    }
    if let Some(id) = st.export_damaged.clone() {
        let message = library.damaged_menu(id.clone()).map(|m| m.export_message).unwrap_or_default();
        match alert(ui, screen, "", &message, &[("Cancel", false), ("OK", false)]) {
            Some(1) => {
                st.export_damaged = None;
                if let Some(file) = library.export_damaged(id) {
                    st.to_save.push_back(file);
                }
            }
            Some(_) => st.export_damaged = None,
            None => {}
        }
    }
    if let Some((title, since)) = st.notice.clone()
        && !crate::backup::notice(
            ui,
            screen,
            (&title, ""),
            since,
            tooncraft_core::library::damaged_notice_seconds(),
            ui.input(|i| i.time),
        )
    {
        st.notice = None;
    }
    if let Some(ask) = st.confirm_delete.clone() {
        delete_alert(ui, library, st, screen, ask);
    }
    if let Some(sheet) = st.sheet.as_mut() {
        match config_sheet(ui, sheet, screen, "New Project") {
            SheetOutcome::Create(config) => {
                st.sheet = None;
                match library.create(config) {
                    Ok(path) => open = Some(path),
                    Err(e) => st.message = Some(format!("The project couldn't be made: {e}")),
                }
            }
            SheetOutcome::Close => st.sheet = None,
            SheetOutcome::Stay => {}
        }
    }
    if let Some(m) = st.message.clone()
        && alert(ui, screen, "Something went wrong", &m, &[("OK", false)]).is_some()
    {
        st.message = None;
    }
    // safe mode's question, after a start that followed a crash with plugins on
    if let Some(plugins) = st.session.as_ref().and_then(|s| s.plugins()) {
        crate::plugins_ui::safe_mode(ui, &plugins, screen);
    }
    // files dropped on the window: taken in as Import takes the files picked
    if !modal {
        let dropped: Vec<std::path::PathBuf> =
            ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        start_import(library, st, &dropped);
    }
    if let Some(path) = import_sheet(ui, library, st, screen) {
        open = Some(path);
    }
    saving_sheet(ui, st, screen);
    save_next(st);
    // what a tap changed shows on the next frame
    if ui.input(|i| !i.events.is_empty()) {
        ui.ctx().request_repaint();
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if st.sheet.is_some() {
            st.sheet = None;
        } else {
            st.popover = None;
        }
    }
    open
}

/// The item's picture, cut to fill `rect`, as a texture made once per version and size.
fn thumbnail(
    ui: &Ui,
    library: &ProjectLibrary,
    st: &mut ProjectsUi,
    item: &LibraryItem,
    rect: Rect,
    ppp: f32,
) -> Option<egui::TextureHandle> {
    let size = [(rect.width() * ppp).round().max(1.0) as u32, (rect.height() * ppp).round().max(1.0) as u32];
    if let Some((version, made, tex)) = st.thumbs.get(&item.id)
        && *version == item.version
        && *made == size
    {
        return Some(tex.clone());
    }
    let t = library.thumbnail(item.id.clone(), size[0], size[1])?;
    let image = egui::ColorImage::from_rgba_premultiplied([t.width as usize, t.height as usize], &t.pixels);
    let tex = ui.ctx().load_texture(format!("project {}", item.id), image, egui::TextureOptions::LINEAR);
    st.thumbs.insert(item.id.clone(), (item.version, size, tex.clone()));
    Some(tex)
}

/// Paints a project's or folder's picture in `rect` (the thumbnail's frame).
fn picture(
    ui: &Ui,
    library: &ProjectLibrary,
    st: &mut ProjectsUi,
    item: &LibraryItem,
    rect: Rect,
    radius: f32,
    ppp: f32,
    folder_box: f32,
) {
    let p = ui.painter();
    match item.kind {
        ItemKind::Project => {
            p.rect_filled(rect, radius, Color32::WHITE);
            if let Some(tex) = thumbnail(ui, library, st, item, rect, ppp) {
                egui::Image::new(egui::load::SizedTexture::new(tex.id(), rect.size()))
                    .corner_radius(radius)
                    .paint_at(ui, rect);
            }
        }
        ItemKind::Folder => {
            // the folder's picture, 191 wide in the grid's box, drawn in a box of 50 units round it
            let side = folder_box * 50.0 / 40.0;
            let at = Rect::from_center_size(
                rect.center() - vec2(0.0, folder_box / pj::FOLDER_WIDTH * 1.75),
                vec2(side, side),
            );
            icons::draw_on(p, at, Icon::FolderBack, c(looks().folder_back), c(looks().background));
            icons::draw_on(p, at, Icon::FolderFront, c(looks().folder_front), c(looks().background));
        }
        ItemKind::Damaged => {
            p.rect_filled(rect, radius, c(theme().background0));
            let side = rect.height().min(rect.width()) * 0.6;
            icons::draw_on(
                p,
                Rect::from_center_size(rect.center(), vec2(side, side)),
                Icon::Damaged,
                c(looks().detail),
                c(theme().background0),
            );
        }
    }
}

/// Select mode's check circle centred at `at`.
pub(crate) fn check_circle(p: &egui::Painter, at: Pos2, checked: bool) {
    let r = pj::CHECK / 2.0;
    if checked {
        p.circle_filled(at, r, c(looks().check_fill));
        p.circle_stroke(at, r - 0.75, Stroke::new(1.5, Color32::WHITE));
        icons::draw_on(
            p,
            Rect::from_center_size(at, vec2(46.0, 46.0)),
            Icon::Tick,
            Color32::WHITE,
            c(looks().check_fill),
        );
    } else {
        p.circle_stroke(at, r - 0.75, Stroke::new(1.5, c(looks().check_ring)));
    }
}

/// The name under a cell, or its field while it is being renamed.
fn name_line(
    ui: &mut Ui,
    library: &Arc<ProjectLibrary>,
    st: &mut ProjectsUi,
    item: &LibraryItem,
    rect: Rect,
    font: FontId,
    modal: bool,
    selecting: bool,
) {
    let editing = st.renaming.as_ref().is_some_and(|(id, _)| *id == item.id);
    if editing {
        let mut done = crate::ui::Typed::Going;
        if let Some((_, name)) = st.renaming.as_mut() {
            let edit = ui.put(
                rect,
                egui::TextEdit::singleline(name)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .font(font)
                    .text_color(c(looks().name))
                    .align(Align2::LEFT_CENTER),
            );
            done = crate::ui::typing(ui, &edit, name);
        }
        if done != crate::ui::Typed::Going
            && let Some((id, name)) = st.renaming.take()
            && done == crate::ui::Typed::Kept
        {
            st.rename(library, id, name);
            library.set_selecting(false);
        }
        return;
    }
    text(ui.painter(), pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, &item.name, font, c(looks().name));
    // tapping the name renames it in place
    let hit = ui.interact(rect, ui.scope_id().with(("name", &item.id)), Sense::click());
    if hit.clicked() && !modal && item.kind != ItemKind::Damaged && !selecting {
        st.renaming = Some((item.id.clone(), item.name.clone()));
    }
}

/// What a tap, long press or drag on a cell's picture (`picture`) does: a project to open; a
/// damaged project's popover pointing at the picture.
fn press(
    response: &egui::Response,
    library: &ProjectLibrary,
    st: &mut ProjectsUi,
    item: &LibraryItem,
    picture: Rect,
    modal: bool,
) -> Option<String> {
    st.pictures.insert(item.id.clone(), picture);
    if modal {
        return None;
    }
    // held and moved: the cell (and every checked one) is dragged
    if crate::scroll::cell_dragged(response) {
        let now = response.ctx.input(|i| i.time);
        library.drag_start(item.id.clone(), now);
        return None;
    }
    // (let go where it was lifted, it is dropped, not tapped)
    let pressed = response.long_touched() || response.secondary_clicked() || response.clicked();
    if !pressed || !library.dragging().is_empty() {
        return None;
    }
    if response.long_touched() || response.secondary_clicked() {
        library.long_press(item.id.clone());
        return None;
    }
    if response.clicked() {
        return tapped(library.tap(item.id.clone()), st, &item.id, picture);
    }
    None
}

/// What a tap (or Edit) on item `id` came to: the project to open, or its popover opened.
fn tapped(outcome: TapOutcome, st: &mut ProjectsUi, id: &str, picture: Rect) -> Option<String> {
    match outcome {
        TapOutcome::OpenProject { path } => Some(path),
        TapOutcome::OpenElsewhere { told } => {
            st.message = Some(told);
            None
        }
        TapOutcome::DamagedMenu => {
            st.damaged = Some((id.to_owned(), picture));
            st.popover = Some(Pop::Damaged);
            None
        }
        _ => None,
    }
}

fn grid_cell(
    ui: &mut Ui,
    library: &Arc<ProjectLibrary>,
    st: &mut ProjectsUi,
    view: &LibraryView,
    item: &LibraryItem,
    cell: Rect,
    thumb_h: f32,
    ppp: f32,
    modal: bool,
) -> Option<String> {
    let folder = item.kind == ItemKind::Folder;
    let thumb_w = if item.kind == ItemKind::Project {
        tooncraft_core::projects::thumb_frame(cell.width(), item.width, item.height)
    } else {
        vec![0.0, cell.width()]
    };
    let (tx, tw) = (thumb_w.first().copied().unwrap_or(0.0), thumb_w.get(1).copied().unwrap_or(cell.width()));
    let thumb = Rect::from_min_size(pos2(cell.left() + tx, cell.top()), vec2(tw, thumb_h));
    let response = ui.interact(thumb, ui.scope_id().with(("cell", &item.id)), Sense::click_and_drag());
    picture(ui, library, st, item, thumb, pj::THUMB_RADIUS, ppp, pj::FOLDER_WIDTH);
    if view.selecting {
        if item.selected && !folder {
            ui.painter().rect_stroke(
                thumb,
                pj::THUMB_RADIUS,
                Stroke::new(pj::CHECK_BORDER, c(looks().check_fill)),
                StrokeKind::Inside,
            );
        }
        check_circle(ui.painter(), pos2(cell.center().x, cell.top() + pj::CHECK_Y), item.selected);
    }
    let desc = tooncraft_core::projects::description_frame(cell.width(), if folder { pj::FOLDER_WIDTH } else { tw });
    let (dx, dw) = (desc.first().copied().unwrap_or(0.0), desc.get(1).copied().unwrap_or(cell.width()));
    let name = Rect::from_min_size(pos2(cell.left() + dx, thumb.bottom() + pj::NAME_GAP), vec2(dw, pj::NAME_HEIGHT));
    let font = if folder { regular(pj::FOLDER_NAME_SIZE) } else { medium(pj::NAME_SIZE) };
    name_line(ui, library, st, item, name, font, modal, view.selecting);
    text(
        ui.painter(),
        pos2(name.left(), thumb.bottom() + pj::DETAIL_MID),
        Align2::LEFT_CENTER,
        &item.detail,
        regular(pj::DETAIL_SIZE),
        c(looks().detail),
    );
    press(&response, library, st, item, thumb, modal)
}

fn list_row(
    ui: &mut Ui,
    library: &Arc<ProjectLibrary>,
    st: &mut ProjectsUi,
    view: &LibraryView,
    item: &LibraryItem,
    row: Rect,
    ppp: f32,
    modal: bool,
) -> Option<String> {
    let thumb = Rect::from_min_size(
        pos2(row.left() + pj::LIST_THUMB_X, row.top() + pj::LIST_THUMB_Y),
        vec2(pj::LIST_THUMB, pj::LIST_THUMB),
    );
    let whole = Rect::from_min_max(row.min, pos2(row.right() - pj::INSET, row.bottom()));
    let response = ui.interact(whole, ui.scope_id().with(("row", &item.id)), Sense::click_and_drag());
    picture(ui, library, st, item, thumb, pj::THUMB_RADIUS, ppp, pj::LIST_THUMB);
    if view.selecting {
        check_circle(ui.painter(), thumb.center(), item.selected);
    }
    let name = Rect::from_min_size(
        pos2(row.left() + pj::LIST_TEXT_X, row.top() + pj::LIST_NAME_MID - pj::NAME_HEIGHT / 2.0),
        vec2(row.width() - pj::LIST_TEXT_X - pj::INSET, pj::NAME_HEIGHT),
    );
    name_line(ui, library, st, item, name, medium(pj::NAME_SIZE), modal, view.selecting);
    text(
        ui.painter(),
        pos2(name.left(), row.top() + pj::LIST_DETAIL_MID),
        Align2::LEFT_CENTER,
        &item.detail,
        regular(pj::DETAIL_SIZE),
        c(looks().detail),
    );
    let y = row.bottom() - 0.5;
    ui.painter().line_segment(
        [pos2(row.left() + pj::LIST_TEXT_X, y), pos2(row.right() - pj::INSET, y)],
        Stroke::new(1.0, c(looks().separator)),
    );
    press(&response, library, st, item, thumb, modal)
}

/// A cell's box on the screen, by its place in the list.
fn cell_rect(view: &LibraryView, screen: Rect, area: Rect, top: f32, scroll: f32, index: usize) -> Rect {
    match view.view {
        ViewMode::Grid => {
            let grid = tooncraft_core::projects::grid_layout(screen.width());
            let n = grid.columns.max(1) as usize;
            let (col, row) = (index % n, index / n);
            Rect::from_min_size(
                pos2(
                    screen.left() + pj::INSET + col as f32 * (grid.cell_width + grid.gap),
                    top + pj::GRID_TOP + row as f32 * grid.pitch - scroll,
                ),
                vec2(grid.cell_width, grid.thumb_height),
            )
        }
        ViewMode::List => Rect::from_min_size(
            pos2(
                screen.left() + pj::LIST_THUMB_X,
                area.top() + index as f32 * pj::LIST_ROW + pj::LIST_THUMB_Y - scroll,
            ),
            vec2(pj::LIST_THUMB, pj::LIST_THUMB),
        ),
    }
}

/// A drag under way: what the pointer is over goes to the core (resting on a folder opens it, on
/// the title leaves the open folder), the folder under it flickers as the core says, the dragged
/// cell's picture follows the pointer (with how many go along), and letting go drops them.
#[allow(clippy::too_many_arguments)]
fn drag(
    ui: &mut Ui,
    library: &ProjectLibrary,
    st: &mut ProjectsUi,
    view: &LibraryView,
    screen: Rect,
    area: Rect,
    top: f32,
    ppp: f32,
) {
    let ids = library.dragging();
    let Some(first) = ids.first() else {
        st.drag = None;
        return;
    };
    let (pointer, down, now) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.any_down(), i.time));
    let at = pointer.or(st.drag.as_ref().map(|d| d.0)).unwrap_or(screen.center());
    let target = library.drop_target(screen.width(), area.height(), at.x - screen.left(), at.y - area.top(), st.scroll);
    if !down {
        st.drag = None;
        match library.drag_drop(target) {
            Ok(DropOutcome::NewFolder { id }) => {
                st.renaming = Some((id, library::UNNAMED.to_owned()));
            }
            Ok(_) => {}
            Err(e) => st.message = Some(format!("It couldn't be moved: {e}")),
        }
        ui.ctx().request_repaint();
        return;
    }
    let held =
        st.drag.as_ref().and_then(|d| d.2.clone()).or_else(|| view.items.iter().find(|c| c.id == *first).cloned());
    st.drag = Some((at, target.clone(), held.clone()));
    let Some(shown) = library.drag_over(target, now) else { return };
    match shown.due {
        Some(d) => ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(d.max(0.01))),
        None => ui.ctx().request_repaint(),
    }
    // the folder rested on fades as it flickers
    if let Some(t) = &shown.target
        && let Some(i) = view.items.iter().position(|c| c.id == *t)
        && shown.target_alpha < 1.0
    {
        let r = cell_rect(view, screen, area, top, st.scroll, i);
        ui.painter().with_clip_rect(area).rect_filled(
            r,
            pj::THUMB_RADIUS,
            c(looks().background).gamma_multiply(1.0 - shown.target_alpha),
        );
    }
    // the dragged picture, over everything, under the pointer
    let Some(item) = held else { return };
    let size = match view.view {
        ViewMode::Grid => {
            let grid = tooncraft_core::projects::grid_layout(screen.width());
            let w = tooncraft_core::projects::thumb_frame(grid.cell_width, item.width, item.height)
                .get(1)
                .copied()
                .unwrap_or(grid.cell_width);
            vec2(if item.kind == ItemKind::Project { w } else { grid.cell_width }, grid.thumb_height)
        }
        ViewMode::List => vec2(pj::LIST_THUMB, pj::LIST_THUMB),
    };
    let rect = Rect::from_center_size(at, size * pj::DRAG_LIFT);
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("project drag"));
    let lifted = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(screen));
    picture(&lifted, library, st, &item, rect, pj::THUMB_RADIUS, ppp, (size.x * pj::DRAG_LIFT).min(pj::FOLDER_WIDTH));
    crate::reorder::count_badge(lifted.painter(), rect, ids.len() as u32);
}

/// Select mode's bar at the bottom; returns a project to open (Edit).
fn select_bar(
    ui: &mut Ui,
    library: &ProjectLibrary,
    st: &mut ProjectsUi,
    view: &LibraryView,
    screen: Rect,
    bottom_inset: f32,
    modal: bool,
) -> Option<String> {
    let bar = Rect::from_min_max(pos2(screen.left(), screen.bottom() - bottom_inset - pj::SELECT_BAR), screen.max);
    let p = ui.painter().clone();
    p.rect_filled(bar, 0, c(looks().bar));
    ui.interact(bar, ui.scope_id().with("select bar"), Sense::click());
    let a = view.actions;
    let buttons = [
        ("Edit", a.edit),
        ("Rename", a.rename),
        ("Export", a.export),
        ("Duplicate", a.duplicate),
        ("Delete", a.delete),
    ];
    let widths: Vec<f32> = buttons
        .iter()
        .map(|(label, _)| p.layout_no_wrap((*label).to_owned(), regular(pj::SELECT_TEXT_SIZE), Color32::WHITE).size().x)
        .collect();
    let xs = tooncraft_core::projects::select_bar_layout(screen.width(), widths.clone());
    let mut open = None;
    for (i, ((label, enabled), x)) in buttons.iter().zip(xs).enumerate() {
        let w = widths.get(i).copied().unwrap_or(40.0);
        let r = Rect::from_min_size(
            pos2(screen.left() + x - pj::SELECT_PAD, bar.top()),
            vec2(w + 2.0 * pj::SELECT_PAD, pj::SELECT_BAR),
        );
        let colour = c(if *enabled { looks().bar_text } else { looks().bar_text_disabled });
        let clicked = text_button(ui, r, label, pj::SELECT_TEXT_SIZE, colour, label);
        if !clicked || !enabled || modal {
            continue;
        }
        match i {
            0 => {
                let id = library.selected_one().map(|i| i.id).unwrap_or_default();
                let middle = Rect::from_center_size(screen.center(), vec2(1.0, 1.0));
                let picture = st.pictures.get(&id).copied().unwrap_or(middle);
                open = tapped(library.edit_selected(), st, &id, picture);
            }
            1 => {
                if let Some(item) = library.selected_one() {
                    st.renaming = Some((item.id, item.name));
                }
            }
            2 => export(library, st),
            3 => {
                if let Err(e) = library.duplicate_selected() {
                    st.message = Some(format!("Not everything could be duplicated: {e}"));
                }
            }
            _ => st.confirm_delete = library.delete_prompt(),
        }
    }
    open
}

/// Import: the system's file picker (projects, brushes, brush collections, other apps' brush files,
/// fonts, PSDs), then the files picked taken in under the progress sheet.
fn import(library: &Arc<ProjectLibrary>, st: &mut ProjectsUi) {
    let endings = library::projects_import_endings();
    let Some(files) = rfd::FileDialog::new().add_filter("Projects, brushes, fonts and PSDs", &endings).pick_files()
    else {
        return;
    };
    start_import(library, st, &files);
}

/// Files `files` (picked, dropped on the window, or opened with the app) taken in as the projects
/// screen's Import takes them, under the progress sheet: those of the kinds it takes (a file of
/// another kind dropped is left alone). Whether an import started.
pub(crate) fn start_import(library: &Arc<ProjectLibrary>, st: &mut ProjectsUi, files: &[std::path::PathBuf]) -> bool {
    let Some(session) = st.session.clone() else { return false };
    let endings = library::projects_import_endings();
    let files: Vec<tooncraft_core::ImportPath> = files
        .iter()
        .filter(|f| {
            let ending = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            endings.contains(&ending)
        })
        .map(|f| crate::media::import_path(f))
        .collect();
    !files.is_empty() && Arc::clone(library).start_import(session, files)
}

/// Each frame: the progress sheet while an Import runs (Cancel stopping it), and what it did once
/// it is over: the first file it couldn't take (or a note) told, the project to open (a PSD picked
/// alone), and the one to scroll into sight (a project file picked alone).
fn import_sheet(ui: &mut Ui, library: &ProjectLibrary, st: &mut ProjectsUi, screen: Rect) -> Option<String> {
    if let Some(sheet) = library.progress_sheet() {
        if crate::export::progress_sheet(ui, screen, &sheet.title, Some(sheet.fraction), sheet.cancellable) {
            library.cancel_import();
        }
        ui.ctx().request_repaint();
        return None;
    }
    let Some(report) = library.import_done() else {
        if library.importing() {
            ui.ctx().request_repaint();
        }
        return None;
    };
    if st.message.is_none() {
        st.message = report.message;
    }
    st.show_item = report.show;
    ui.ctx().request_repaint();
    report.open
}

/// Export: each checked project's file, saved where the user says.
fn export(library: &ProjectLibrary, st: &mut ProjectsUi) {
    st.to_save.extend(library.export_selected());
}

/// The next project file to hand out, once the one before is in its place (its name taken there,
/// for the system's dialog to ask about) and what went wrong with it read.
fn save_next(st: &mut ProjectsUi) {
    if st.saving.is_some() || st.message.is_some() {
        return;
    }
    let Some(file) = st.to_save.pop_front() else { return };
    let Some(to) = rfd::FileDialog::new().set_file_name(&file.file_name).add_filter("Project", &["tsproj"]).save_file()
    else {
        return;
    };
    save_out(st, &file, to);
}

/// A project file handed out: copied to `to` on a thread of its own.
fn save_out(st: &mut ProjectsUi, file: &tooncraft_core::ExportFile, to: std::path::PathBuf) {
    st.saving = Some((to.clone(), Copying::start((&file.path).into(), to)));
}

/// While a project file is copied out: the progress sheet once it has gone on for a while, its
/// Cancel leaving nothing of the copy and the files after it alone.
fn saving_sheet(ui: &mut Ui, st: &mut ProjectsUi, screen: Rect) {
    st.look_at_copy();
    let Some((_, copy)) = &st.saving else {
        if !st.to_save.is_empty() {
            ui.ctx().request_repaint();
        }
        return;
    };
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    if copy.gone().as_secs_f32() < tooncraft_core::library_work_sheet_delay() {
        return;
    }
    let title = tooncraft_core::library_work_title(tooncraft_core::LibraryWork::Export);
    if crate::export::progress_sheet(ui, screen, &title, Some(copy.fraction()), true) {
        st.saving = None;
        st.to_save.clear();
    }
}

impl ProjectsUi {
    /// The copy of a project file handed out, while it is under way.
    pub fn copying(&self) -> Option<&Copying> {
        self.saving.as_ref().map(|(_, copy)| copy)
    }

    /// Looks whether the copy is over, and tells when it failed.
    pub fn look_at_copy(&mut self) {
        let Some(outcome) = self.copying().and_then(Copying::over) else { return };
        if let (Some((to, _)), Err(e)) = (self.saving.take(), outcome) {
            self.message = Some(format!("{} couldn't be saved: {e}", to.display()));
        }
    }

    /// The window closes: the files not begun aren't asked about any more.
    pub fn save_no_more(&mut self) {
        self.to_save.clear();
    }
}

/// A popover card with its arrow pointing up at `tip`.
pub(crate) fn popover_with_arrow(p: &egui::Painter, card: Rect, tip: Pos2, fill: Color32, edge: Color32) {
    popover_toward(p, card, tip, true, fill, edge);
}

/// A popover card with its arrow pointing up (`up`) or down at `tip`.
fn popover_toward(p: &egui::Painter, card: Rect, tip: Pos2, up: bool, fill: Color32, edge: Color32) {
    let half = pj::ARROW_BASE / 2.0;
    p.rect_filled(card, pj::POPOVER_RADIUS, fill);
    p.rect_stroke(card, pj::POPOVER_RADIUS, Stroke::new(1.0, edge), StrokeKind::Inside);
    let base = if up { card.top() + 0.5 } else { card.bottom() - 0.5 };
    p.add(egui::Shape::convex_polygon(
        vec![pos2(tip.x - half, base), tip, pos2(tip.x + half, base)],
        fill,
        Stroke::NONE,
    ));
    p.line_segment([pos2(tip.x - half, base), tip], Stroke::new(1.0, edge));
    p.line_segment([tip, pos2(tip.x + half, base)], Stroke::new(1.0, edge));
}

/// The damaged project's card in the screen's middle: its title and file name, then Restore from
/// Backup, Export and Delete; a tap outside closes it. Returns a restored project to open.
fn damaged_popover(ui: &mut Ui, library: &ProjectLibrary, st: &mut ProjectsUi, screen: Rect) -> Option<String> {
    let (id, _) = st.damaged.clone()?;
    let Some(menu) = library.damaged_menu(id.clone()) else {
        st.popover = None;
        return None;
    };
    let place = tooncraft_core::library::damaged_popover_place(screen.width(), screen.height());
    let card =
        Rect::from_min_size(screen.min + vec2(place.card.x, place.card.y), vec2(place.card.width, place.card.height));
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("damaged"));
    let p = ui.ctx().layer_painter(layer);
    p.rect_filled(card, pj::HELP_RADIUS, c(looks().help_fill));
    p.rect_stroke(card, pj::HELP_RADIUS, Stroke::new(1.0, c(looks().help_border)), StrokeKind::Inside);
    sink(ui, card, "damaged");
    let title_at = pos2(card.center().x, card.top() + 25.5);
    text(&p, title_at, Align2::CENTER_CENTER, &menu.title, semibold(14.5), c(looks().help_title));
    let name_at = pos2(card.center().x, card.top() + 47.5);
    text(&p, name_at, Align2::CENTER_CENTER, &menu.description, regular(14.5), c(looks().help_version));
    let mut y = card.top() + pj::HELP_HEADER;
    p.line_segment([pos2(card.left(), y + 0.5), pos2(card.right(), y + 0.5)], Stroke::new(1.0, c(looks().help_border)));
    y += 1.0;
    let mut picked = None;
    for (i, label) in menu.rows.iter().enumerate() {
        let r = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), pj::HELP_ROW));
        text(&p, r.center(), Align2::CENTER_CENTER, label, regular(18.5), c(looks().help_row));
        let area = egui::Area::new(ui.scope_id().with(("damaged row", i)))
            .constrain(false)
            .order(egui::Order::Foreground)
            .fixed_pos(r.min);
        if area.show(ui.ctx(), |ui| ui.allocate_rect(r, Sense::click()).clicked()).inner {
            picked = Some(i);
        }
        y += pj::HELP_ROW;
        if i + 1 < menu.rows.len() {
            p.line_segment(
                [pos2(card.left(), y + 0.5), pos2(card.right(), y + 0.5)],
                Stroke::new(1.0, c(looks().help_separator)),
            );
            y += 1.0;
        }
    }
    close_on_click_outside(ui, st, card);
    let picked = picked?;
    st.popover = None;
    match picked {
        0 => match library.restore_damaged(id) {
            tooncraft_core::library::RestoreOutcome::Opened { path } => return Some(path),
            tooncraft_core::library::RestoreOutcome::Refused { title } => {
                st.notice = Some((title, ui.input(|i| i.time)));
            }
        },
        1 => st.export_damaged = Some(id),
        _ => st.confirm_delete = library.damaged_delete_prompt(id),
    }
    None
}

/// The view popover under the view mode button (`anchor` its bottom middle): Grid or List, and
/// the order. A choice applies at once; the popover stays.
fn view_popover(ui: &mut Ui, library: &ProjectLibrary, st: &mut ProjectsUi, view: &LibraryView, anchor: Pos2) {
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("view popover"));
    let p = ui.ctx().layer_painter(layer);
    let tip = anchor + vec2(0.0, 1.5);
    let card = Rect::from_min_size(
        pos2(anchor.x - pj::POPOVER_WIDTH / 2.0, tip.y + pj::ARROW),
        vec2(pj::POPOVER_WIDTH, tooncraft_core::projects::view_popover_height()),
    );
    popover_with_arrow(&p, card, tip, c(looks().background), c(looks().popover_border));
    sink(ui, card, "view popover");
    let mut y = card.top() + pj::POPOVER_PAD;
    let row = |ui: &mut Ui, y: f32, id: &str| -> (Rect, bool) {
        let r = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), pj::POPOVER_ROW));
        let area = egui::Area::new(ui.scope_id().with(("view row", id)))
            .constrain(false)
            .order(egui::Order::Foreground)
            .fixed_pos(r.min);
        let clicked = area
            .show(ui.ctx(), |ui| ui.allocate_rect(Rect::from_min_size(r.min, r.size()), Sense::click()).clicked())
            .inner;
        (r, clicked)
    };
    for (label, icon, mode) in [("Grid", Icon::Grid, ViewMode::Grid), ("List", Icon::List, ViewMode::List)] {
        let (r, clicked) = row(ui, y, label);
        let glyph =
            Rect::from_center_size(pos2(card.left() + pj::POPOVER_ICON_X + 20.0, r.center().y), vec2(50.0, 50.0));
        icons::draw_on(&p, glyph, icon, c(looks().title), c(looks().background));
        text(
            &p,
            pos2(card.left() + pj::POPOVER_LABEL_X, r.center().y),
            Align2::LEFT_CENTER,
            label,
            regular(pj::POPOVER_TEXT_SIZE),
            c(looks().title),
        );
        if clicked {
            library.set_view_mode(mode);
            st.scroll = 0.0;
            st.scroll_to = None;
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
    for (label, order) in [
        ("Name", SortOrder::Name),
        ("Last Modified", SortOrder::LastModified),
        ("Last Created", SortOrder::LastCreated),
        ("Kind", SortOrder::Kind),
    ] {
        let (r, clicked) = row(ui, y, label);
        if view.sort == order {
            let glyph =
                Rect::from_center_size(pos2(card.left() + pj::POPOVER_ICON_X + 20.0, r.center().y), vec2(50.0, 50.0));
            icons::draw_on(&p, glyph, Icon::Tick, c(looks().title), c(looks().background));
        }
        text(
            &p,
            pos2(card.left() + pj::POPOVER_LABEL_X, r.center().y),
            Align2::LEFT_CENTER,
            label,
            regular(pj::POPOVER_TEXT_SIZE),
            c(looks().title),
        );
        if clicked {
            library.set_sort(order);
        }
        y += pj::POPOVER_ROW;
    }
    close_on_click_outside(ui, st, card.expand2(vec2(0.0, pj::ARROW)));
}

fn close_on_click_outside(ui: &Ui, st: &mut ProjectsUi, keep: Rect) {
    let outside =
        ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !keep.contains(at)));
    if outside {
        st.popover = None;
        st.swallow = true;
    }
}

/// Takes the presses on `rect` (a card over the screen), so that they reach nothing under it: an
/// order under the card's rows, so a press between them never lifts it over them.
fn sink(ui: &Ui, rect: Rect, id: &str) {
    let area = egui::Area::new(ui.scope_id().with(("sink", id)))
        .constrain(false)
        .order(egui::Order::Middle)
        .fixed_pos(rect.min);
    area.show(ui.ctx(), |ui| ui.allocate_rect(rect, Sense::click()));
}

/// What a frame of the Help card came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpPick {
    /// It stays open.
    Stays,
    /// A tap outside closed it.
    Closed,
    /// Share Log was tapped: the card closes and the log is saved to send.
    ShareLog,
    /// A page's row was tapped (its place): the card closes and its page shows, or (`ask`) its
    /// question first.
    Page { row: u32, ask: bool },
}

/// The projects screen's Help card: Share Log asks for the log to be saved (see `main`'s
/// `share_log`); a tap outside closes it.
fn projects_help(ui: &mut Ui, st: &mut ProjectsUi, screen: Rect) {
    match help_card(ui, screen) {
        HelpPick::Stays => {}
        HelpPick::Closed => {
            st.popover = None;
            st.swallow = true;
        }
        HelpPick::ShareLog => {
            st.popover = None;
            st.share_log = true;
        }
        HelpPick::Page { row, ask } => {
            st.popover = None;
            st.help.open(row, ask);
        }
    }
}

/// The Help card in the middle of `screen` (the projects screen's Help, and the editor menu's):
/// the core's rows, each taking a tap (its page, Leave a Review's question, Share Log); a tap
/// outside closes it. In a window too short for it, it keeps inside, its rows scrolling under the
/// header (the wheel or a drag).
pub fn help_card(ui: &mut Ui, screen: Rect) -> HelpPick {
    let rows = pj::help_rows();
    let frame = pj::help_card_frame(screen.height());
    let card = Rect::from_min_size(
        pos2(screen.center().x - pj::HELP_WIDTH / 2.0, screen.top() + frame.top),
        vec2(pj::HELP_WIDTH, frame.height),
    );
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("help"));
    let p = ui.ctx().layer_painter(layer);
    p.rect_filled(card, pj::HELP_RADIUS, c(looks().help_fill));
    p.rect_stroke(card, pj::HELP_RADIUS, Stroke::new(1.0, c(looks().help_border)), StrokeKind::Inside);
    sink(ui, card, "help");
    text(
        &p,
        pos2(card.center().x, card.top() + 25.5),
        Align2::CENTER_CENTER,
        "Help",
        semibold(14.5),
        c(looks().help_title),
    );
    let version = format!("ToonCraft {}", env!("TOONCRAFT_VERSION"));
    text(
        &p,
        pos2(card.center().x, card.top() + 47.5),
        Align2::CENTER_CENTER,
        &version,
        regular(14.5),
        c(looks().help_version),
    );
    let header = card.top() + pj::HELP_HEADER;
    p.line_segment(
        [pos2(card.left(), header + 0.5), pos2(card.right(), header + 0.5)],
        Stroke::new(1.0, c(looks().help_border)),
    );
    // the rows under the header, scrolled when the card is shorter than they are
    let list = Rect::from_min_max(pos2(card.left(), header + 1.0), card.max);
    let scroll_id = ui.scope_id().with("help scroll");
    let scroll: f32 = ui.data(|d| d.get_temp(scroll_id)).unwrap_or(0.0);
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| list.contains(at));
    let scroll = crate::scroll::list(ScrollList::HelpCard, list, frame.scroll_most, over).show(ui, scroll);
    ui.data_mut(|d| d.insert_temp(scroll_id, scroll));
    let p = p.with_clip_rect(list);
    let mut y = list.top() - scroll;
    let mut pick = HelpPick::Stays;
    for (i, row) in rows.iter().enumerate() {
        text(
            &p,
            pos2(card.center().x, y + pj::HELP_ROW / 2.0),
            Align2::CENTER_CENTER,
            &row.label,
            regular(18.5),
            c(looks().help_row),
        );
        // (a row scrolled out of the list takes no tap; one partly in, only where it shows)
        let line = Rect::from_min_size(pos2(card.left(), y), vec2(card.width(), pj::HELP_ROW)).intersect(list);
        let area = egui::Area::new(ui.scope_id().with(("help row", i)))
            .constrain(false)
            .order(egui::Order::Foreground)
            .fixed_pos(line.min);
        if line.height() > 0.0 && area.show(ui.ctx(), |ui| ui.allocate_rect(line, Sense::click()).clicked()).inner {
            pick = match row.action {
                pj::HelpAction::ShareLog => HelpPick::ShareLog,
                pj::HelpAction::AskFirst => HelpPick::Page { row: i as u32, ask: true },
                pj::HelpAction::Page => HelpPick::Page { row: i as u32, ask: false },
            };
        }
        y += pj::HELP_ROW;
        if i + 1 < rows.len() {
            p.line_segment(
                [pos2(card.left(), y + 0.5), pos2(card.right(), y + 0.5)],
                Stroke::new(1.0, c(looks().help_separator)),
            );
            y += 1.0;
        }
    }
    let outside =
        ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !card.contains(at)));
    if pick == HelpPick::Stays && outside { HelpPick::Closed } else { pick }
}

/// A centred alert with a title, a message and buttons (`true` for a destructive one); returns
/// the button tapped.
pub(crate) fn alert(ui: &mut Ui, screen: Rect, title: &str, message: &str, buttons: &[(&str, bool)]) -> Option<usize> {
    alert_in(ui, screen, title, message, buttons, egui::Order::Foreground)
}

/// The same alert over everything (popovers and their menus too).
pub fn top_alert(ui: &mut Ui, screen: Rect, title: &str, message: &str, buttons: &[(&str, bool)]) -> Option<usize> {
    alert_in(ui, screen, title, message, buttons, egui::Order::Tooltip)
}

fn alert_in(
    ui: &mut Ui,
    screen: Rect,
    title: &str,
    message: &str,
    buttons: &[(&str, bool)],
    order: egui::Order,
) -> Option<usize> {
    let layer = egui::LayerId::new(order, ui.scope_id().with(("alert", title)));
    let p = ui.ctx().layer_painter(layer);
    p.rect_filled(screen, 0, Color32::from_black_alpha((looks().dim * 255.0) as u8));
    // the title and the message wrapped at the core's width, line by line; the core lays the card,
    // the lines and the buttons out from how many lines each took
    let a = alert::alert_sizes();
    let k = looks();
    let lines = |text: &str, font: FontId| -> Vec<String> {
        if text.is_empty() {
            return Vec::new();
        }
        let galley = p.layout(text.to_owned(), font, Color32::WHITE, a.text_width);
        galley.rows.iter().map(|r| r.row.text()).collect()
    };
    let title_lines = lines(title, semibold(a.title_size));
    let message_lines = lines(message, regular(a.message_size));
    let label = |l: &str| p.layout_no_wrap(l.to_owned(), regular(a.button_text_size), Color32::WHITE).size().x;
    let widths = buttons.iter().map(|(l, _)| label(l)).collect();
    let l = alert::alert_layout(
        screen.width(),
        screen.height(),
        title_lines.len() as u32,
        message_lines.len() as u32,
        widths,
    );
    let place = |b: &alert::Bounds| Rect::from_min_size(screen.min + vec2(b.x, b.y), vec2(b.width, b.height));
    let card = place(&l.card);
    p.rect_filled(card, a.radius as u8, c(k.alert_fill));
    p.rect_stroke(card, a.radius as u8, Stroke::new(a.edge, c(k.alert_edge)), StrokeKind::Inside);
    let left = screen.left() + l.text_x;
    for (line, mid) in title_lines.iter().zip(&l.title_mids) {
        text(&p, pos2(left, screen.top() + mid), Align2::LEFT_CENTER, line, semibold(a.title_size), c(k.alert_title));
    }
    for (line, mid) in message_lines.iter().zip(&l.message_mids) {
        text(
            &p,
            pos2(left, screen.top() + mid),
            Align2::LEFT_CENTER,
            line,
            regular(a.message_size),
            c(k.alert_message),
        );
    }
    let mut picked = None;
    for ((label, destructive), b) in buttons.iter().zip(&l.buttons) {
        let r = place(b);
        p.rect_filled(r, (r.height() / 2.0) as u8, c(k.alert_button));
        let ink = if *destructive { k.alert_destructive } else { k.alert_label };
        text(&p, r.center(), Align2::CENTER_CENTER, label, regular(a.button_text_size), c(ink));
    }
    // the screen taken and the buttons over it in one area: a press beside a button can't put
    // anything over them
    let area = egui::Area::new(ui.scope_id().with(("sink", title))).constrain(false).order(order).fixed_pos(screen.min);
    area.show(ui.ctx(), |ui| {
        ui.allocate_rect(screen, Sense::click());
        for (i, b) in l.buttons.iter().enumerate().take(buttons.len()) {
            if ui.interact(place(b), ui.scope_id().with(("alert button", i)), Sense::click()).clicked() {
                picked = Some(i);
            }
        }
    });
    picked
}

fn delete_alert(
    ui: &mut Ui,
    library: &ProjectLibrary,
    st: &mut ProjectsUi,
    screen: Rect,
    ask: tooncraft_core::DeletePrompt,
) {
    match alert(ui, screen, &ask.title, &ask.message, &[("Cancel", false), ("Delete", true)]) {
        Some(1) => {
            st.confirm_delete = None;
            if let Err(e) = library.delete_items(ask.ids) {
                st.message = Some(format!("Not everything could be deleted: {e}"));
            }
        }
        Some(_) => st.confirm_delete = None,
        None => {}
    }
}

/// What the New Project sheet (or the New Animation Clip sheet, the same form) was left with.
pub enum SheetOutcome {
    Stay,
    Close,
    /// Create was tapped with these values.
    Create(ProjectConfig),
}

/// Scrolls the sheet's `rows` (shown in `card` as `frame` lays it out) by the wheel over the card and
/// a press on them, kept within; one on the FPS slider's `track` going across (the core's
/// `slider_drag`) is the slider's. A press on the slider let go before it went either way while the
/// rows scroll: the tap's place across, for the slider to take.
fn scroll_sheet(ui: &Ui, sheet: &mut Sheet, card: Rect, rows: Rect, track: Rect, frame: pj::SheetFrame) -> Option<f32> {
    let can_scroll = frame.scroll_most > 0.0;
    let (pressed, down, at, hover, wheel) = ui.input(|i| {
        let p = &i.pointer;
        (p.primary_pressed(), p.primary_down(), p.interact_pos(), p.hover_pos(), i.smooth_scroll_delta.y)
    });
    let by = if hover.is_some_and(|q| card.contains(q)) { -wheel } else { 0.0 };
    sheet.scroll = crate::scroll::list(ScrollList::ConfigSheet, rows, frame.scroll_most, true)
        .wheel(by)
        .show(ui, pj::sheet_scroll_within(frame, sheet.scroll));
    if pressed {
        let on = at.filter(|q| rows.contains(*q) && track.contains(*q));
        sheet.press = on.map(|q| SheetPress { start: q, last: q, way: SliderDrag::Undecided });
    }
    if let (Some(press), Some(q)) = (sheet.press.as_mut(), at) {
        if press.way == SliderDrag::Undecided {
            press.way = slider_drag(q.x - press.start.x, q.y - press.start.y, can_scroll);
        }
        press.last = q;
    }
    if down {
        return None;
    }
    sheet.press.take().filter(|p| p.way == SliderDrag::Undecided).map(|p| p.start.x)
}

/// A field of the sheet: its outline, caption, and the value's text field.
fn field(
    ui: &mut Ui,
    layer: &egui::Painter,
    rect: Rect,
    caption: &str,
    value: &mut String,
    id: &str,
    over: egui::Order,
    clip: Rect,
) -> egui::Response {
    layer.rect_stroke(rect, pj::FIELD_RADIUS, Stroke::new(1.0, c(looks().field_border)), StrokeKind::Inside);
    text(
        layer,
        pos2(rect.left() + pj::FIELD_TEXT_X, rect.top() + pj::CAPTION_MID),
        Align2::LEFT_CENTER,
        caption,
        regular(pj::CAPTION_SIZE),
        c(looks().caption),
    );
    let at = Rect::from_min_size(
        pos2(rect.left() + pj::FIELD_TEXT_X, rect.top() + pj::VALUE_MID - 14.0),
        vec2(rect.width() - 2.0 * pj::FIELD_TEXT_X, 28.0),
    );
    let area = egui::Area::new(ui.scope_id().with(("sheet field", id))).constrain(false).order(over).fixed_pos(at.min);
    let edit = area
        .show(ui.ctx(), |ui| {
            // (scrolled under the buttons or past the sheet's top: hidden, and not reached)
            ui.set_clip_rect(clip);
            ui.put(
                Rect::from_min_size(at.min, at.size()),
                egui::TextEdit::singleline(&mut *value)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .font(regular(pj::VALUE_SIZE))
                    .text_color(c(looks().value))
                    .align(Align2::LEFT_CENTER),
            )
        })
        .inner;
    crate::ui::open_all_chosen(ui, &edit, value);
    edit
}

/// The New Project sheet's form over `screen`, titled `title`.
pub fn config_sheet(ui: &mut Ui, sheet: &mut Sheet, screen: Rect, title: &str) -> SheetOutcome {
    // the card in a layer under its fields (which sit in areas above it)
    let (under, over) = if sheet.raised {
        (egui::Order::Tooltip, egui::Order::Debug)
    } else {
        (egui::Order::Middle, egui::Order::Foreground)
    };
    let layer = egui::LayerId::new(under, ui.scope_id().with("sheet"));
    let p = ui.ctx().layer_painter(layer);
    // the screen dims; taps on it go nowhere
    p.rect_filled(screen, 0, Color32::from_black_alpha((looks().dim * 255.0).round() as u8));
    // where it lies (on a short window shorter, its rows scrolling under its buttons; on a narrow
    // one filling it): the core's
    let frame = pj::sheet_frame(screen.width(), screen.height(), 0.0);
    let card = Rect::from_min_size(
        pos2(screen.left() + frame.left, screen.top() + frame.top),
        vec2(frame.width, frame.height),
    );
    for k in 1..=6 {
        let spread = k as f32 * 6.0;
        p.rect_filled(card.expand(spread), frame.radius + spread, Color32::from_black_alpha(10));
    }
    p.rect_filled(card, frame.radius, c(looks().sheet));
    let blocker =
        egui::Area::new(ui.scope_id().with("sheet blocker")).constrain(false).order(under).fixed_pos(screen.min);
    blocker.show(ui.ctx(), |ui| ui.allocate_rect(screen, Sense::click()));
    let x0 = card.left() + pj::SHEET_PAD;
    let inner_w = frame.inner;
    // the rows show down to the buttons' backing, scrolled by the wheel over the sheet or a press
    // on them going up or down
    let rows = Rect::from_min_max(card.min, pos2(card.right(), card.top() + frame.rows_bottom));
    let track_at = |top: f32| {
        Rect::from_min_max(
            pos2(x0 + 0.5, top + pj::FPS_TRACK_Y - 2.0),
            pos2(card.right() - pj::SHEET_PAD, top + pj::FPS_TRACK_Y + 2.0),
        )
    };
    let can_scroll = frame.scroll_most > 0.0;
    let tap = scroll_sheet(ui, sheet, card, rows, track_at(card.top() - sheet.scroll).expand2(vec2(10.0, 14.0)), frame);
    let top = card.top() - sheet.scroll;
    let pr = p.with_clip_rect(rows);
    let p_rows = &pr;
    text(
        p_rows,
        pos2(x0 + 1.5, top + pj::SHEET_TITLE_MID),
        Align2::LEFT_CENTER,
        title,
        semibold(pj::SHEET_TITLE_SIZE),
        c(looks().title),
    );

    let name_rect = Rect::from_min_size(pos2(x0, top + pj::NAME_TOP), vec2(inner_w, pj::FIELD_HEIGHT));
    let name = field(ui, p_rows, name_rect, "Name", &mut sheet.name, "name", over, rows);
    // the name is chosen whole when the field gets the keyboard
    if name.gained_focus() || (name.has_focus() && !sheet.name_focused) {
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), name.id) {
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(sheet.name.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), name.id);
        }
        sheet.name_focused = true;
    }
    if !name.has_focus() {
        sheet.name_focused = false;
    }
    let half = (inner_w - pj::FIELD_GAP) / 2.0;
    let wr = Rect::from_min_size(pos2(x0, top + pj::SIZE_TOP), vec2(half, pj::FIELD_HEIGHT));
    let hr = Rect::from_min_size(pos2(x0 + half + pj::FIELD_GAP, top + pj::SIZE_TOP), vec2(half, pj::FIELD_HEIGHT));
    if field(ui, p_rows, wr, "Width", &mut sheet.width, "width", over, rows).lost_focus() {
        sheet.width = library::number_from_text(sheet.width.clone(), 1, 4096, 1920).to_string();
    }
    if field(ui, p_rows, hr, "Height", &mut sheet.height, "height", over, rows).lost_focus() {
        sheet.height = library::number_from_text(sheet.height.clone(), 1, 4096, 1080).to_string();
    }

    // FPS: its label, its number (typed or dragged), the slider
    text(
        p_rows,
        pos2(x0 + 1.0, top + pj::FPS_MID),
        Align2::LEFT_CENTER,
        "FPS",
        regular(pj::CAPTION_SIZE),
        c(looks().caption),
    );
    let fps_at =
        Rect::from_min_size(pos2(card.right() - pj::SHEET_PAD - 60.0, top + pj::FPS_VALUE_MID - 9.0), vec2(60.0, 18.0));
    let fps_area = egui::Area::new(ui.scope_id().with("sheet fps")).constrain(false).order(over).fixed_pos(fps_at.min);
    let fps_edit = fps_area
        .show(ui.ctx(), |ui| {
            ui.set_clip_rect(rows);
            ui.put(
                Rect::from_min_size(fps_at.min, fps_at.size()),
                egui::TextEdit::singleline(&mut sheet.fps_text)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .font(regular(pj::CAPTION_SIZE))
                    .text_color(c(looks().value))
                    .align(Align2::RIGHT_CENTER),
            )
        })
        .inner;
    crate::ui::open_all_chosen(ui, &fps_edit, &sheet.fps_text);
    if fps_edit.lost_focus() {
        sheet.fps = library::number_from_text(sheet.fps_text.clone(), 1, 60, sheet.fps);
        sheet.fps_text = sheet.fps.to_string();
    }
    let track = track_at(top);
    let slider_area = egui::Area::new(ui.scope_id().with("sheet slider"))
        .constrain(false)
        .order(over)
        .fixed_pos(track.min - vec2(10.0, 14.0));
    let drag = slider_area
        .show(ui.ctx(), |ui| {
            ui.set_clip_rect(rows);
            ui.allocate_rect(track.expand2(vec2(10.0, 14.0)), Sense::click_and_drag())
        })
        .inner;
    let set_fps = |sheet: &mut Sheet, x: f32| {
        sheet.fps = library::fps_at((x - track.left()) / track.width());
        sheet.fps_text = sheet.fps.to_string();
    };
    if can_scroll {
        // the rows scroll: a press on the slider waits for the way it goes (`scroll_sheet`)
        let across = sheet.press.filter(|p| p.way == SliderDrag::Slider);
        if let Some(press) = across {
            set_fps(sheet, press.last.x);
        }
        if let Some(x) = tap {
            set_fps(sheet, x);
        }
        sheet.dragging = across.is_some();
    } else {
        if (drag.dragged() || drag.clicked())
            && let Some(at) = drag.interact_pointer_pos()
        {
            set_fps(sheet, at.x);
        }
        sheet.dragging = drag.dragged();
    }
    let t = library::fps_slider(sheet.fps);
    let tx = track.left() + track.width() * t;
    p_rows.rect_filled(track, 2, c(looks().slider_track));
    p_rows.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, c(looks().slider_fill));
    let thumb = if sheet.dragging { pj::FPS_THUMB_DRAGGED } else { pj::FPS_THUMB };
    p_rows.circle_filled(pos2(tx, track.center().y), thumb / 2.0, c(theme().thumb));

    // the workflow
    text(
        p_rows,
        pos2(x0 + 1.0, top + pj::WORKFLOW_MID),
        Align2::LEFT_CENTER,
        "Default Workflow",
        regular(pj::CAPTION_SIZE),
        c(looks().caption),
    );
    let seg = Rect::from_min_size(pos2(x0, top + pj::SEGMENTS_TOP), vec2(inner_w, pj::SEGMENTS_HEIGHT));
    p_rows.rect_filled(seg, pj::SEGMENT_RADIUS, c(looks().segments));
    for (i, label) in ["Traditional", "Keyframing"].iter().enumerate() {
        let part = Rect::from_min_size(
            pos2(seg.left() + i as f32 * seg.width() / 2.0, seg.top()),
            vec2(seg.width() / 2.0, seg.height()),
        );
        if sheet.keyframing == (i == 1) {
            p_rows.rect_filled(
                part.shrink(pj::SEGMENT_INSET),
                pj::SEGMENT_RADIUS - pj::SEGMENT_INSET,
                c(looks().segment_selected),
            );
        }
        text(p_rows, part.center(), Align2::CENTER_CENTER, label, medium(pj::SEGMENT_TEXT_SIZE), c(theme().text));
        let area = egui::Area::new(ui.scope_id().with(("segment", i))).constrain(false).order(over).fixed_pos(part.min);
        let hit = area.show(ui.ctx(), |ui| {
            ui.set_clip_rect(rows);
            ui.allocate_rect(part, Sense::click()).clicked()
        });
        if hit.inner {
            sheet.keyframing = i == 1;
        }
    }

    // the presets and the recent sizes
    let columns =
        [("Presets", x0, library::project_presets()), ("Recent", x0 + half + pj::FIELD_GAP, sheet.recent.clone())];
    let mut take = None;
    for (title, left, configs) in columns {
        text(
            p_rows,
            pos2(left + 1.5, top + pj::PRESETS_MID),
            Align2::LEFT_CENTER,
            title,
            semibold(pj::PRESETS_SIZE),
            c(looks().presets_title),
        );
        for (i, config) in configs.iter().enumerate() {
            let chip = Rect::from_min_size(
                pos2(left, top + pj::CHIPS_TOP + i as f32 * pj::CHIP_PITCH),
                vec2(half, pj::CHIP_HEIGHT),
            );
            p_rows.rect_filled(chip, pj::CHIP_RADIUS, c(looks().chip));
            let labels = library::config_labels(config.clone());
            if let [size, fps] = labels.as_slice() {
                text(
                    p_rows,
                    pos2(chip.left() + pj::CHIP_TEXT_X, chip.center().y),
                    Align2::LEFT_CENTER,
                    size,
                    regular(pj::CHIP_TEXT_SIZE),
                    c(looks().chip_text),
                );
                text(
                    p_rows,
                    pos2(chip.right() - pj::CHIP_FPS_RIGHT, chip.center().y),
                    Align2::RIGHT_CENTER,
                    fps,
                    regular(pj::CHIP_TEXT_SIZE),
                    c(looks().chip_text),
                );
            }
            let divider = Rect::from_center_size(
                pos2(chip.right() - pj::CHIP_DIVIDER, chip.center().y),
                vec2(2.0, pj::CHIP_HEIGHT - 12.0),
            );
            p_rows.rect_filled(divider, 1, c(looks().chip_divider));
            let area = egui::Area::new(ui.scope_id().with(("chip", title, i)))
                .constrain(false)
                .order(over)
                .fixed_pos(chip.min);
            let hit = area.show(ui.ctx(), |ui| {
                ui.set_clip_rect(rows);
                ui.allocate_rect(chip, Sense::click()).clicked()
            });
            if hit.inner {
                take = Some(config.clone());
            }
        }
    }
    if let Some(config) = take {
        sheet.take(&config);
    }

    // Cancel and Create
    let by = card.top() + frame.buttons_top;
    let cancel = Rect::from_min_size(pos2(x0, by), vec2(pj::CANCEL_WIDTH, pj::BUTTON_HEIGHT));
    let create = Rect::from_min_max(
        pos2(cancel.right() + pj::BUTTON_GAP, by),
        pos2(card.right() - pj::SHEET_PAD, by + pj::BUTTON_HEIGHT),
    );
    p.rect_filled(cancel, pj::CANCEL_RADIUS, c(looks().cancel));
    text(&p, cancel.center(), Align2::CENTER_CENTER, "Cancel", regular(pj::CANCEL_TEXT_SIZE), c(looks().value));
    p.rect_filled(create, pj::CREATE_RADIUS, c(looks().create));
    text(&p, create.center(), Align2::CENTER_CENTER, "Create", regular(pj::CREATE_TEXT_SIZE), c(looks().create_text));
    let hit = |ui: &mut Ui, r: Rect, id: &str| {
        let area =
            egui::Area::new(ui.scope_id().with(("sheet button", id))).constrain(false).order(over).fixed_pos(r.min);
        area.show(ui.ctx(), |ui| ui.allocate_rect(r, Sense::click()).clicked()).inner
    };
    if hit(ui, cancel, "cancel") {
        return SheetOutcome::Close;
    }
    if hit(ui, create, "create") {
        sheet.fps = library::number_from_text(sheet.fps_text.clone(), 1, 60, sheet.fps);
        return SheetOutcome::Create(sheet.config());
    }
    SheetOutcome::Stay
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::copy_out::tests::{alone, beside, hold_next, made, until};

    /// A project handed out is copied while the window goes on, nothing under its name until it is
    /// whole; one that can't be saved is told, the project before it untouched.
    #[test]
    fn a_project_handed_out_is_copied_off_the_windows_thread_whole_or_not_at_all() {
        let _alone = alone();
        let (dir, from) = made("project");
        let to = dir.join("out.bin");
        std::fs::write(&to, b"the one saved before").unwrap();
        let file =
            tooncraft_core::ExportFile { path: from.to_string_lossy().into_owned(), file_name: "made.bin".to_owned() };
        let ctx = egui::Context::default();
        let frame = |st: &mut ProjectsUi| {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let screen = ui.max_rect();
                saving_sheet(ui, st, screen);
            })
            .textures_delta
            .clear();
        };
        let mut st = ProjectsUi::default();
        let gate = hold_next();
        save_out(&mut st, &file, to.clone());
        until("a block written", || {
            frame(&mut st);
            st.copying().unwrap().fraction() > 0.0
        });
        assert!(beside(&to).exists());
        assert_eq!(std::fs::read(&to).unwrap(), b"the one saved before");
        gate.open();
        until("copied", || {
            frame(&mut st);
            st.copying().is_none()
        });
        assert!(st.message.is_none() && !beside(&to).exists());
        assert_eq!(std::fs::read(&to).unwrap().len(), 3 << 20);
        // no such folder
        save_out(&mut st, &file, dir.join("gone").join("out.bin"));
        until("the failure told", || {
            frame(&mut st);
            st.message.is_some()
        });
        assert!(st.message.unwrap().contains("out.bin couldn't be saved: "));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project renamed shows its new name on the next frame, its file following on a thread of its
    /// own; one that can't be renamed has its old name back, and that is told.
    #[test]
    fn a_rename_shows_at_once_and_one_that_fails_is_taken_back_and_told() {
        let dir = std::env::temp_dir().join(format!("tooncraft-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let library = ProjectLibrary::new(dir.to_string_lossy().into_owned());
        let config = tooncraft_core::library::project_presets().remove(2);
        library.create(tooncraft_core::ProjectConfig { name: "Walk".into(), ..config }).unwrap();
        let named = || library.view().items.into_iter().map(|i| i.name).collect::<Vec<_>>();
        let before = named();
        assert!(before.contains(&"Walk".to_owned()));
        let mut st = ProjectsUi::default();
        st.rename(&library, "Walk.tsproj".into(), "Stroll".into());
        assert_eq!(st.renames.as_ref().map(|r| r.under_way), Some(1), "asked of a thread of its own");
        assert!(named().contains(&"Stroll".to_owned()));
        until("renamed", || !st.renames_over());
        assert!(st.message.is_none() && dir.join("Stroll.tsproj").exists() && !dir.join("Walk.tsproj").exists());
        // its file can't be read any more
        let whole = std::fs::read(dir.join("Stroll.tsproj")).unwrap();
        std::fs::write(dir.join("Stroll.tsproj"), &whole[..whole.len() / 2]).unwrap();
        st.rename(&library, "Stroll.tsproj".into(), "Run".into());
        until("told", || !st.renames_over());
        assert!(st.message.unwrap().starts_with("It couldn't be renamed: "));
        std::fs::write(dir.join("Stroll.tsproj"), &whole).unwrap();
        assert!(named().contains(&"Stroll".to_owned()) && !named().contains(&"Run".to_owned()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
