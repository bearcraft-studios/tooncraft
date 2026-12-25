//! Every list of [`ScrollList`] shown with more than fits and dragged by a finger: it follows, glides
//! on once let go and comes to rest; a press stops it and reaches nothing under it, the next one
//! does. And a drag on what moves in a list (a project, a colour, an effect, a slider) keeps its
//! meaning.

use std::sync::Arc;

use egui::{Event, MouseWheelUnit, Pos2, Rect, TouchPhase, Ui, pos2, vec2};
use tooncraft_core::{ProjectLibrary, Session, SettingsTab, Tool};

use crate::scroll::{self, ScrollList};
use crate::touch_tests::touches;
use crate::ui::{self, Popover, UiState};

const FRAME: f64 = 1.0 / 60.0;
/// The finger's id.
const FINGER: u64 = 4748;

/// A part of the interface drawn at 60 frames a second, with no window.
struct Stage {
    ctx: egui::Context,
    screen: (f32, f32),
    now: f64,
    draw: Box<dyn FnMut(&mut Ui)>,
    /// Frames in which something egui drew took a click.
    clicks: usize,
}

impl Stage {
    fn new(screen: (f32, f32), draw: impl FnMut(&mut Ui) + 'static) -> Stage {
        let ctx = egui::Context::default();
        ui::prepare(&ctx);
        let mut s = Stage { ctx, screen, now: 0.0, draw: Box::new(draw), clicks: 0 };
        s.rest(4);
        s
    }

    /// The editor with `state` over `session`, the quick guides it brings put away.
    fn editor(screen: (f32, f32), session: Arc<Session>, mut state: UiState) -> Stage {
        Stage::new(screen, move |ui| {
            if session.quick_guide(screen.0, screen.1).is_some() {
                session.quick_guide_skip();
            }
            ui::editor(ui, &session, &mut state)
        })
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.now += FRAME;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.screen.0, self.screen.1))),
            time: Some(self.now),
            events,
            ..Default::default()
        };
        self.ctx.run_ui(raw, |ui| (self.draw)(ui)).textures_delta.clear();
        self.clicks += usize::from(self.ctx.interaction_snapshot(|s| s.clicked.is_some()));
    }

    fn rest(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(Vec::new());
        }
    }

    fn finger(&mut self, phase: TouchPhase, at: Pos2) {
        self.frame(touches(FINGER, &[(at.x, at.y)], phase, None));
    }

    /// A finger down at `from`, moved to `to` in six frames, lifted there.
    fn flick(&mut self, from: Pos2, to: Pos2) {
        self.finger(TouchPhase::Start, from);
        for k in 1..=6 {
            self.finger(TouchPhase::Move, from + (to - from) * (k as f32 / 6.0));
        }
        self.finger(TouchPhase::End, to);
    }

    fn pressed(&self) -> bool {
        self.ctx.input(|i| i.pointer.primary_pressed())
    }

    fn list(&self, list: ScrollList) -> scroll::Look {
        scroll::look(&self.ctx, list).unwrap_or_else(|| panic!("{list:?} isn't shown"))
    }

    /// Frames until `list` is still; how many.
    fn settle(&mut self, list: ScrollList) -> usize {
        for n in 0..300 {
            if !self.list(list).gliding {
                return n;
            }
            self.rest(1);
        }
        panic!("{list:?} still gliding after 5 s");
    }
}

/// An empty folder of its own at each call: tests side by side show the same lists.
fn folder(name: &str) -> std::path::PathBuf {
    static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nth = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tooncraft-scroll-{name}-{}-{nth}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn library(name: &str, projects: usize) -> Arc<ProjectLibrary> {
    let library = ProjectLibrary::new(folder(name).to_string_lossy().into_owned());
    let config = tooncraft_core::library::project_presets().remove(2);
    for k in 0..projects {
        library.create(tooncraft_core::ProjectConfig { name: format!("Scene {k}"), ..config.clone() }).unwrap();
    }
    library
}

/// The projects screen with `st`.
fn projects_screen(
    screen: (f32, f32),
    library: Arc<ProjectLibrary>,
    change: impl FnOnce(&mut crate::projects::ProjectsUi),
) -> Stage {
    let mut st = crate::projects::ProjectsUi::default();
    change(&mut st);
    Stage::new(screen, move |ui| {
        crate::projects::show(ui, &library, &mut st);
    })
}

/// A stroke on frames 1 to 31 with two opacity keys, the second picked.
fn keyed() -> Arc<Session> {
    let session = Session::new();
    session.set_timeline_expanded(true);
    for _ in 0..30 {
        session.extend_drawing();
    }
    session.set_keyframe_mode(true);
    session.pick_key_row(Some(3));
    session.go_to_frame(2);
    session.add_keyframe();
    session.go_to_frame(5);
    session.add_keyframe();
    assert!(session.pick_key(3, 5), "the key picked");
    session.set_easing_kind(1);
    session
}

/// A rig on the row (`row`) or the drawing's layer, with the bones `lines`.
fn rigged(row: bool, lines: &[crate::ui_tests::PenLine]) -> Arc<Session> {
    let session = Session::new();
    session.add_drawing();
    session.set_timeline_expanded(false);
    // (drawn once, so the view is laid out for the pen)
    let mut state = UiState::default();
    let ctx = egui::Context::default();
    ui::prepare(&ctx);
    for k in 0..3 {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 424.0))),
            time: Some(f64::from(k) * FRAME),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| ui::editor(ui, &session, &mut state)).textures_delta.clear();
    }
    if row {
        for _ in 0..11 {
            session.add_drawing_layer();
        }
    }
    session.add_effect(row, 122);
    crate::ui_tests::pen_lines(&session, lines);
    session
}

/// The studio of a brush read from a QR code picture, opened in `session` (its plugins and brushes
/// kept in `dir`) as Edit Brush opens it: the plugins.
pub fn qr_brush_studio(session: &Session, dir: &std::path::Path) -> Arc<tooncraft_core::plugins::Plugins> {
    let plugins = tooncraft_core::plugins::Plugins::new(dir.join("plugins").to_string_lossy().into_owned());
    session.use_plugins(plugins.clone());
    assert_eq!(plugins.set_on("io.github.artcraftandroid.ibis-brushes".into(), true), None);
    waited("its brush engine on", || plugins.brush_endings().iter().any(|e| e == "png"));
    session.set_brush_folder(dir.join("brushes").to_string_lossy().into_owned());
    let png = include_bytes!("../../crates/core/src/plugins/engines/ibis-older.png");
    session.import_brushes(png.to_vec(), "older.png".into()).unwrap();
    let collections = session.brush_library().collections.len() as u32;
    let at = (0..collections).find_map(|c| {
        session.show_brush_collection(c);
        session.brush_library().brushes.iter().position(|b| b.name == "Older pen")
    });
    session.pick_brush(at.expect("the brush read") as u32);
    assert!(session.open_brush_editor());
    waited("its studio", || plugins.panel().is_some());
    plugins
}

/// Waits (a minute at most) until `done`.
pub fn waited(what: &str, done: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed().as_secs() < 60, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// `list` shown with more than fits. (A list added must be told here how to show.)
fn stage(list: ScrollList) -> Stage {
    let short = (1024.0, 424.0);
    let least = (640.0, 480.0);
    let full = (1440.0, 900.0);
    let session = Session::new();
    let mut state = UiState::default();
    match list {
        ScrollList::AddEffects => {
            (state.properties_open, state.effects_page) = (true, true);
            Stage::editor(short, session, state)
        }
        ScrollList::BoneBindings => {
            let session = rigged(true, &[((200.0, 150.0), (320.0, 150.0))]);
            session.open_bone_bindings();
            (state.properties_open, state.bone_bindings_page) = (true, true);
            Stage::editor(short, session, state)
        }
        ScrollList::Bones => {
            let bone = |i: usize| {
                let (x, y) = (150.0 + (i % 4) as f32 * 90.0, 110.0 + (i / 4) as f32 * 50.0);
                ((x, y), (x + 50.0, y))
            };
            let session = rigged(false, &(0..16).map(bone).collect::<Vec<_>>());
            (state.properties_open, state.bone_hierarchy_page) = (true, true);
            Stage::editor(short, session, state)
        }
        ScrollList::BrushCollections | ScrollList::Brushes => {
            if list == ScrollList::BrushCollections {
                for _ in 0..30 {
                    session.new_collection();
                }
            }
            session.open_brush_library();
            let longest = session.brush_library().collections.len() as u32 - 1;
            session.show_brush_collection(if list == ScrollList::Brushes { longest } else { 0 });
            state.popover = Some(Popover::Brushes);
            state.popover_anchor = pos2(25.0, 200.0);
            Stage::editor((1024.0, 600.0), session, state)
        }
        ScrollList::BrushEditor | ScrollList::BrushEditorTabs | ScrollList::BrushPicker | ScrollList::Textures => {
            assert!(session.open_brush_editor());
            match list {
                ScrollList::BrushPicker => session.open_editor_picker(Some(tooncraft_core::Control::BlendMode)),
                ScrollList::Textures => session.open_textures(Some(tooncraft_core::TextureKind::Grain)),
                _ => session.select_editor_tab(tooncraft_core::EditorTab::Stroke),
            }
            let short = matches!(list, ScrollList::BrushEditor | ScrollList::BrushEditorTabs);
            Stage::editor(if short { (1024.0, 300.0) } else { least }, session, state)
        }
        ScrollList::ClipLibrary => {
            for _ in 0..24 {
                session.add_library_folder();
            }
            state.clip_library.open(&session);
            state.popover = Some(Popover::Library);
            Stage::editor(least, session, state)
        }
        ScrollList::ConfigSheet => projects_screen((640.0, 400.0), library("sheet", 0), |st| {
            st.sheet = Some(crate::projects::Sheet::new(Vec::new()));
        }),
        ScrollList::EasingKinds => {
            use tooncraft_core::chrome;
            state.popover = Some(Popover::Easing);
            state.popover_anchor = pos2(chrome::CURVES_X + 22.0, full.1 - chrome::TIMELINE_BOTTOM);
            Stage::editor(full, keyed(), state)
        }
        ScrollList::ExportCards => {
            state.export.open(&session);
            Stage::editor(least, session, state)
        }
        ScrollList::HelpCard => {
            projects_screen(least, library("help", 0), |st| st.popover = Some(crate::projects::Pop::Help))
        }
        ScrollList::HelpPage => projects_screen((640.0, 360.0), library("page", 0), |st| st.help.open(0, false)),
        ScrollList::HierarchyAll | ScrollList::HierarchyTree => {
            session.set_timeline_expanded(true);
            for _ in 0..24 {
                session.add_layer();
            }
            if list == ScrollList::HierarchyTree {
                for row in session.hierarchy_lists().all {
                    session.hierarchy_drop(row.id, tooncraft_core::HierarchyDrop::Root);
                }
            }
            state.popover = Some(Popover::Hierarchy);
            Stage::editor(full, session, state)
        }
        ScrollList::Layers => {
            for _ in 0..30 {
                session.add_drawing_layer();
            }
            state.layers_open = true;
            Stage::editor(full, session, state)
        }
        ScrollList::Liquify => {
            session.tap_tool(Tool::Smudge);
            session.toggle_liquify();
            state.popover = Some(Popover::Liquify);
            state.popover_anchor = pos2(25.0, 150.0);
            Stage::editor((640.0, 300.0), session, state)
        }
        ScrollList::MarkerPicker => {
            let path = crate::ui_tests::face_file("Scrolled.tsproj", None);
            session.open_project(path.to_string_lossy().into_owned()).unwrap();
            state.properties_open = true;
            state.markers.picker_page = true;
            Stage::editor(short, session, state)
        }
        ScrollList::Menu => {
            state.popover = Some(Popover::RowMenu);
            state.popover_anchor = pos2(110.0, 200.0);
            session.set_timeline_expanded(true);
            Stage::editor((900.0, 400.0), session, state)
        }
        ScrollList::Palettes => {
            for _ in 0..8 {
                session.add_palette();
            }
            session.select_colour_tab(tooncraft_core::colours::ColourTab::Palettes);
            state.popover = Some(Popover::Colour);
            state.popover_anchor = pos2(full.0 - 25.0, 75.0);
            Stage::editor(full, session, state)
        }
        ScrollList::Picker => {
            (state.properties_open, state.blend_page) = (true, true);
            Stage::editor((1024.0, 600.0), session, state)
        }
        ScrollList::PluginPanel => {
            // its first page is longer than the window
            qr_brush_studio(&session, &folder("panel"));
            Stage::editor((1024.0, 300.0), session, state)
        }
        ScrollList::Plugins => {
            let dir = folder("plugins").to_string_lossy().into_owned();
            session.use_plugins(tooncraft_core::plugins::Plugins::new(dir));
            state.settings.open(SettingsTab::Plugins, false);
            state.popover = Some(Popover::Settings);
            Stage::editor((640.0, 260.0), session, state)
        }
        ScrollList::Projects => projects_screen(least, library("projects", 16), |_| {}),
        ScrollList::Properties => {
            for kind in [100, 101, 128] {
                session.add_effect(false, kind);
            }
            session.select_effect(None);
            state.properties_open = true;
            Stage::editor((1440.0, 500.0), session, state)
        }
        ScrollList::SettingsCards | ScrollList::SettingsTabs | ScrollList::SettingsPicker => {
            state.settings.open(SettingsTab::Tools, false);
            if list == ScrollList::SettingsPicker {
                let pref = tooncraft_core::Pref::InterfaceSize;
                state.settings.open(SettingsTab::Appearance, false);
                state.settings.show_choices(tooncraft_core::SettingsControl::Pref { pref });
            }
            state.popover = Some(Popover::Settings);
            Stage::editor((640.0, 360.0), session, state)
        }
        ScrollList::TimelineBar | ScrollList::TimelineHeader => {
            session.set_timeline_expanded(true);
            Stage::editor((420.0, 600.0), session, state)
        }
        ScrollList::TimelineFrames | ScrollList::TimelineRows => {
            session.set_timeline_expanded(true);
            for _ in 0..24 {
                session.add_layer();
            }
            Stage::editor(full, session, state)
        }
        ScrollList::Typefaces => {
            session.tap_tool(Tool::Text);
            let font = |k: usize| tooncraft_core::ImportFile {
                name: format!("Sample{k}.ttf"),
                bytes: tooncraft_core::sample_font(k % 4, &format!("Sample {k}"), &format!("Sample{k}")).unwrap(),
            };
            session.set_font_folder(folder("fonts").to_string_lossy().into_owned());
            session.import_fonts((0..16).map(font).collect());
            let mut first = true;
            state.properties_open = true;
            Stage::new(full, move |ui| {
                // a tap on the canvas, once it is laid out, makes the text; then its typeface list
                ui::editor(ui, &session, &mut state);
                if std::mem::take(&mut first) {
                    crate::ui_tests::pen_lines(&session, &[((500.0, 400.0), (500.0, 400.0))]);
                    state.typeface_page = true;
                }
            })
        }
    }
}

/// Where in `view` a finger goes down: its middle, but for the columns of cards with sliders that
/// take a press at once, beside the cards.
fn touch_at(list: ScrollList, view: Rect) -> Pos2 {
    match list {
        ScrollList::BrushEditor | ScrollList::PluginPanel | ScrollList::Properties | ScrollList::Plugins => {
            pos2(view.left() + 3.0, view.center().y)
        }
        _ => view.center(),
    }
}

/// `check` on every list, all that fail it told together.
fn on_every_list(check: fn(ScrollList)) {
    let failed: Vec<_> = ScrollList::ALL.iter().filter(|l| std::panic::catch_unwind(|| check(**l)).is_err()).collect();
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn every_list_follows_a_finger_glides_on_and_comes_to_rest_and_a_press_only_stops_it() {
    on_every_list(follows_a_finger);
}

fn follows_a_finger(list: ScrollList) {
    let mut s = stage(list);
    let l = s.list(list);
    assert!(l.most > 100.0, "{list:?}: only {} more than fits", l.most);
    let mid = touch_at(list, l.view);
    // the finger's way to scroll the list on (below 0: back), where there is more room
    let length = if l.sideways { l.view.width() } else { l.view.height() };
    let reach = 72.0f32.min(0.8 * length);
    assert!(reach >= 30.0, "{list:?}: shown only {length} long");
    let path = |on: f32| {
        let half = if l.sideways { vec2(on * reach / 2.0, 0.0) } else { vec2(0.0, on * reach / 2.0) };
        (mid + half, mid - half)
    };
    let on = if l.at < l.most / 2.0 { 1.0 } else { -1.0 };
    let (from, to) = path(on);
    s.clicks = 0;
    s.finger(TouchPhase::Start, from);
    assert!(s.pressed(), "{list:?}");
    assert_eq!(s.list(list).at, l.at, "{list:?}: pressed");
    for k in 1..=6 {
        s.finger(TouchPhase::Move, from + (to - from) * (k as f32 / 6.0));
    }
    let dragged = s.list(list).at;
    // it follows the finger once the way is told (within a step or two of the start)
    let went = (dragged - l.at) * on;
    assert!(went >= reach * 0.6 && went <= reach + 0.01, "{list:?}: {went} after a drag of {reach}");
    // let go while moving, it goes on and comes to rest
    s.finger(TouchPhase::End, to);
    assert!(s.list(list).gliding, "{list:?} stops dead");
    s.rest(3);
    assert!((s.list(list).at - dragged) * on > 5.0, "{list:?}: {} from {dragged}", s.list(list).at);
    let frames = s.settle(list);
    let rested = s.list(list).at;
    s.rest(20);
    assert_eq!(s.list(list).at, rested, "{list:?}");
    assert_eq!(s.clicks, 0, "{list:?}: a drag chose something");
    eprintln!("{list:?}: {went:.0} with the finger, {:.0} after in {frames}", (rested - dragged) * on);
    // flicked back, a press stops it where it is, and reaches nothing under it
    let (from, to) = path(-on);
    s.flick(from, to);
    s.rest(2);
    assert!(s.list(list).gliding, "{list:?}: {:?}", s.list(list));
    let at = s.list(list).at;
    s.finger(TouchPhase::Start, mid);
    assert!(!s.pressed(), "{list:?}: the press that stops it reaches what is under it");
    s.rest(5);
    s.finger(TouchPhase::Move, mid + vec2(2.0, 3.0));
    s.finger(TouchPhase::End, mid + vec2(2.0, 3.0));
    assert_eq!(s.list(list).at, at, "{list:?}: stopped");
    assert_eq!(s.clicks, 0, "{list:?}: the press that stopped it chose something");
    s.rest(20);
    assert_eq!(s.list(list).at, at, "{list:?}");
    // stopped by a press that moves on, it follows that one too
    let (from, to) = path(on);
    s.flick(from, to);
    s.rest(1);
    assert!(s.list(list).gliding, "{list:?}");
    let at = s.list(list).at;
    s.flick(from, to);
    assert!((s.list(list).at - at) * on > 20.0 || s.list(list).at >= l.most - 0.01, "{list:?}");
    s.settle(list);
    // at rest, a press reaches what is under it again
    s.finger(TouchPhase::Start, mid);
    assert!(s.pressed(), "{list:?}: a press on the list at rest");
    s.finger(TouchPhase::End, mid);
}

/// Settings › Plugins scrolls over the whole height of its sheet, in a small window and one made larger
/// while it shows (it stopped 400 units down, the rest of the sheet empty).
#[test]
fn the_plugins_page_fills_its_sheet_in_a_window_of_any_size() {
    let session = Session::new();
    session.use_plugins(tooncraft_core::plugins::Plugins::new(folder("fill").to_string_lossy().into_owned()));
    let mut state = UiState::default();
    state.settings.open(SettingsTab::Plugins, false);
    state.popover = Some(Popover::Settings);
    let mut s = Stage::editor((900.0, 480.0), session, state);
    for screen in [(900.0, 480.0), (1920.0, 1032.0), (900.0, 480.0)] {
        s.screen = screen;
        s.rest(4);
        let place = tooncraft_core::settings_sheet_place(screen.0, screen.1);
        let view = s.list(ScrollList::Plugins).view;
        let bottom = place.y + place.height;
        assert!((view.bottom() - bottom).abs() < 14.0, "{screen:?}: down to {} of {bottom}", view.bottom());
    }
}

#[test]
fn every_list_still_turns_under_the_wheel_and_goes_no_further() {
    on_every_list(turns_under_the_wheel);
}

fn turns_under_the_wheel(list: ScrollList) {
    let mut s = stage(list);
    let l = s.list(list);
    let on = if l.at < l.most / 2.0 { 1.0 } else { -1.0 };
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -40.0 * on),
        phase: TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    s.frame(vec![Event::PointerMoved(l.view.center())]);
    // (over the timeline's cells the wheel turns the rows; over its ruler the frames)
    if list == ScrollList::TimelineFrames {
        s.frame(vec![Event::PointerMoved(pos2(l.view.center().x, l.view.top() - 10.0))]);
    }
    s.frame(vec![wheel]);
    s.rest(60);
    let went = (s.list(list).at - l.at) * on;
    assert!((went - 40.0).abs() < 0.5, "{list:?}: turned by 40, went {went}");
    assert!(!s.list(list).gliding, "{list:?}");
}

/// A list that scrolls by code of its own would be left out of the two above.
#[test]
fn nothing_scrolls_by_code_of_its_own() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut seen = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name.ends_with("_tests.rs") || name == "scroll.rs" {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        let count = |what: &str| code.matches(what).count();
        // the wheel read only to be handed on; egui's own scrolling only to lay out
        assert!(count("smooth_scroll_delta") <= count(".wheel("), "{name} reads the wheel for itself");
        assert_eq!(count("ScrollArea::"), count("scroll::area("), "{name} scrolls by egui's own");
        seen += count("scroll::list(") + count("scroll::area(");
    }
    assert!(seen >= 25, "only {seen} lists found");
}

#[test]
fn a_project_is_lifted_by_the_mouse_at_once_and_by_a_finger_only_once_held() {
    let library = library("lift", 16);
    let mut s = projects_screen((640.0, 480.0), library.clone(), |_| {});
    let list = ScrollList::Projects;
    // the first cell's picture
    let cell = s.list(list).view.left_top() + vec2(tooncraft_core::projects::INSET + 40.0, 60.0);
    // a finger's drag scrolls, the project stays
    s.finger(TouchPhase::Start, cell + vec2(0.0, 120.0));
    for k in 1..=6 {
        s.finger(TouchPhase::Move, cell + vec2(0.0, 120.0 - 15.0 * k as f32));
        assert!(library.dragging().is_empty(), "dragged after {k}");
    }
    s.finger(TouchPhase::End, cell + vec2(0.0, 30.0));
    assert!(s.list(list).at > 50.0);
    s.settle(list);
    // (back to the top)
    s.flick(cell, cell + vec2(0.0, 200.0));
    s.settle(list);
    assert_eq!(s.list(list).at, 0.0);
    // held half a second it lifts, and the list no longer scrolls with it; let go, it is dropped,
    // not opened
    s.finger(TouchPhase::Start, cell);
    s.rest(20);
    assert!(library.dragging().is_empty());
    s.rest(15);
    assert_eq!(library.dragging().len(), 1, "lifted");
    for k in 1..=6 {
        s.finger(TouchPhase::Move, cell + vec2(0.0, 10.0 * k as f32));
    }
    assert_eq!((s.list(list).at, library.dragging().len()), (0.0, 1));
    s.finger(TouchPhase::End, cell + vec2(0.0, 60.0));
    s.rest(2);
    assert!(library.dragging().is_empty(), "dropped");
    library.set_selecting(false);
    // the mouse's drag lifts it at once
    let button = |pressed, pos| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    s.frame(vec![Event::PointerMoved(cell)]);
    s.frame(vec![button(true, cell)]);
    for k in 1..=4 {
        s.frame(vec![Event::PointerMoved(cell + vec2(0.0, 12.0 * k as f32))]);
    }
    assert_eq!((s.list(list).at, library.dragging().len()), (0.0, 1));
    s.frame(vec![button(false, cell + vec2(0.0, 48.0))]);
}

/// A folder of the animation clips' library, as a project: and let go by a finger it is dropped (a
/// finger's place was lost as it lifted, the drag never ending).
#[test]
fn a_library_cell_is_lifted_by_a_finger_only_once_held_and_dropped_as_it_lifts() {
    let session = Session::new();
    for _ in 0..24 {
        session.add_library_folder();
    }
    let mut state = UiState::default();
    state.clip_library.open(&session);
    state.popover = Some(Popover::Library);
    let mut s = Stage::editor((640.0, 480.0), session.clone(), state);
    let list = ScrollList::ClipLibrary;
    let cell = s.list(list).view.left_top() + vec2(tooncraft_core::projects::INSET + 40.0, 60.0);
    let dragging = |session: &Session| session.clip_library().dragging.len();
    s.finger(TouchPhase::Start, cell + vec2(0.0, 120.0));
    for k in 1..=6 {
        s.finger(TouchPhase::Move, cell + vec2(0.0, 120.0 - 15.0 * k as f32));
        assert_eq!(dragging(&session), 0, "after {k}");
    }
    s.finger(TouchPhase::End, cell + vec2(0.0, 30.0));
    assert!(s.list(list).at > 50.0);
    s.settle(list);
    s.flick(cell, cell + vec2(0.0, 200.0));
    s.settle(list);
    assert_eq!(s.list(list).at, 0.0);
    s.finger(TouchPhase::Start, cell);
    s.rest(35);
    assert_eq!(dragging(&session), 1, "lifted");
    for k in 1..=3 {
        s.finger(TouchPhase::Move, cell + vec2(0.0, 10.0 * k as f32));
    }
    assert_eq!((s.list(list).at, dragging(&session)), (0.0, 1));
    s.finger(TouchPhase::End, cell + vec2(0.0, 30.0));
    s.rest(2);
    assert_eq!(dragging(&session), 0, "dropped");
}

/// A palette's colour: a finger's drag from it scrolls the palettes; held first, it goes along to
/// another slot, and let go where it was held it is not picked.
#[test]
fn a_palettes_colour_is_dragged_by_a_finger_only_once_held() {
    use tooncraft_core::colours as k;
    let session = Session::new();
    for _ in 0..8 {
        session.add_palette();
    }
    session.select_colour_tab(k::ColourTab::Palettes);
    for slot in 0..30 {
        session.clear_palette_slot(0, slot);
    }
    session.set_colour(0x2E_86_C1);
    session.set_palette_slot(0, 0);
    session.set_colour(0xE7_4C_3C);
    let mut state = UiState::default();
    state.popover = Some(Popover::Colour);
    state.popover_anchor = pos2(1415.0, 75.0);
    let mut s = Stage::editor((1440.0, 900.0), session.clone(), state);
    let list = ScrollList::Palettes;
    let z = k::colour_sizes_for(false);
    let card = s.list(list).view.left_top() - vec2(0.0, k::LIST_CLIP_TOP);
    let slot = |i: usize| {
        let (x, y) = (i as f32 % 10.0 + 0.5, (i / 10) as f32 + 0.5);
        card + vec2(z.left + x * z.cell, z.top + k::PALETTE_GRID_TOP + y * z.cell)
    };
    let filled = |session: &Session| {
        let slots = session.palettes()[0].slots.clone();
        slots.iter().enumerate().filter(|(_, c)| c.is_some()).map(|(i, _)| i).collect::<Vec<_>>()
    };
    assert_eq!(filled(&session), [0]);
    // the finger down on the colour and up: the palettes follow it
    s.flick(slot(0), slot(0) - vec2(0.0, 72.0));
    assert!(s.list(list).at > 50.0);
    s.settle(list);
    assert_eq!(filled(&session), [0]);
    s.flick(slot(20), slot(20) + vec2(0.0, 300.0));
    s.settle(list);
    assert_eq!(s.list(list).at, 0.0);
    // held, then moved onto the sixth slot
    let colour = session.colour_state().primary;
    s.finger(TouchPhase::Start, slot(0));
    s.rest(35);
    for n in 1..=5 {
        s.finger(TouchPhase::Move, slot(n));
    }
    s.finger(TouchPhase::End, slot(5));
    s.rest(2);
    assert_eq!((filled(&session), s.list(list).at), (vec![5], 0.0));
    // held and let go there: not picked (its menu opens)
    s.finger(TouchPhase::Start, slot(5));
    s.rest(35);
    s.finger(TouchPhase::End, slot(5));
    s.rest(2);
    assert_eq!(session.colour_state().primary, colour);
    assert_eq!(filled(&session), [5]);
}

#[test]
fn a_fingers_drag_over_an_effect_scrolls_the_cards_and_a_held_one_drags_the_effect() {
    let session = Session::new();
    for kind in [100, 101, 128] {
        session.add_effect(false, kind);
    }
    session.select_effect(None);
    let mut state = UiState::default();
    state.properties_open = true;
    let mut s = Stage::editor((1440.0, 600.0), session.clone(), state);
    let list = ScrollList::Properties;
    let names = |session: &Session| session.effects(false).into_iter().map(|e| e.name).collect::<Vec<_>>();
    let before = names(&session);
    use tooncraft_core::chrome::cards as k;
    let first = s.list(list).view.left_top() + vec2(120.0, k::CARD_HEADER + k::EFFECT_ROW * 2.5);
    s.flick(first, first - vec2(0.0, 90.0));
    assert!(s.list(list).at > 50.0, "{}", s.list(list).at);
    s.settle(list);
    assert_eq!(names(&session), before);
    s.flick(first, first + vec2(0.0, 300.0));
    s.settle(list);
    assert_eq!(s.list(list).at, 0.0);
    // the third, held and dragged over the first
    s.finger(TouchPhase::Start, first);
    s.rest(40);
    for n in 1..=8 {
        s.finger(TouchPhase::Move, first - vec2(0.0, k::EFFECT_ROW * 2.4 * n as f32 / 8.0));
    }
    s.rest(10);
    s.finger(TouchPhase::End, first - vec2(0.0, k::EFFECT_ROW * 2.4));
    s.rest(40);
    assert_eq!(names(&session), [before[2].clone(), before[0].clone(), before[1].clone()]);
    assert_eq!(s.list(list).at, 0.0);
}

#[test]
fn a_press_on_an_export_slider_scrolls_the_cards_up_or_down_and_moves_it_across() {
    use tooncraft_core::{ExportRowKind, export_layout, export_sizes};
    let session = Session::new();
    let mut state = UiState::default();
    state.export.open(&session);
    let screen = (640.0, 480.0);
    let mut s = Stage::editor(screen, session.clone(), state);
    let list = ScrollList::ExportCards;
    let compact = export_layout(screen.0, screen.1, session.export_aspect(), false).compact;
    // the first slider that can be moved: where its middle lies in the cards, and its value
    let slider = |session: &Session| {
        let (mut y, page) = (0.0, session.export_page(compact));
        for card in &page.cards {
            let mut at = y + card.top;
            for row in &card.rows {
                if let (ExportRowKind::Slider { position, .. }, true) = (&row.kind, row.enabled) {
                    return (at + 43.5, *position);
                }
                at += row.height;
            }
            y += card.height + export_sizes().card_gap;
        }
        panic!("no slider on the page");
    };
    let (y, value) = slider(&session);
    let view = s.list(list).view;
    // brought into the middle by the wheel
    let turn = (y - view.height() / 2.0).clamp(0.0, s.list(list).most);
    s.frame(vec![Event::PointerMoved(view.center())]);
    s.frame(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -turn),
        phase: TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    }]);
    s.rest(60);
    let at = s.list(list).at;
    let on = pos2(view.center().x, view.top() + y - at);
    assert!(view.contains(on), "{on:?} in {view:?}");
    let away = if at > 60.0 { vec2(0.0, 50.0) } else { vec2(0.0, -50.0) };
    s.flick(on, on + away);
    s.settle(list);
    assert!((s.list(list).at - at).abs() > 30.0);
    assert_eq!(slider(&session).1, value, "the slider stays");
    let on = pos2(view.center().x, view.top() + y - s.list(list).at);
    if view.contains(on) {
        let at = s.list(list).at;
        s.flick(on, on + vec2(40.0, 0.0));
        assert_ne!(slider(&session).1, value, "across, it moves");
        assert_eq!(s.list(list).at, at);
    }
}
