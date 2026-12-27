//! ToonCraft on the desktop: a thin egui interface over `tooncraft-core`. The window, its GPU
//! surface and the interface's drawing are here; what the canvas is and where it shows come from
//! the core's [`Session`], as they do for the Android app.

// no console window behind the app on Windows (a debug build keeps it, for the log)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// (the store, handed to its threads, reaches the renderer's deeply nested types: as the core's limit)
#![recursion_limit = "256"]

mod audio_ui;
mod backup;
mod bones;
mod brushes;
mod camera;
mod clip_library;
mod colour;
mod copy_out;
mod crash;
mod crop;
#[cfg(feature = "drive")]
mod drive;
mod easing;
mod effects;
mod export;
mod fallback_fonts;
#[cfg(any(not(windows), test))]
mod ffmpeg;
mod gestures;
mod gpu_start;
mod gradient;
mod guides;
mod guides_card;
mod help_pages;
mod hierarchy;
mod icons;
mod interface;
mod label_fit;
mod layers;
mod leaving;
mod liquify;
mod logfile;
#[cfg(target_os = "macos")]
mod mac_media;
#[cfg(test)]
#[cfg(target_os = "macos")]
mod mac_told;
mod markers;
mod media;
mod menu_guard;
mod mesh;
#[cfg(test)]
mod movie_round_tests;
mod panel_thumbs;
mod paths;
mod pen;
#[cfg(test)]
mod playback_ui_tests;
mod plugin_drawn;
mod plugin_store;
mod plugins_ui;
mod popovers;
mod projects;
mod properties;
mod reorder;
mod screen;
mod scroll;
#[cfg(test)]
mod scroll_tests;
mod selection;
mod session_end;
mod settings;
mod shape_edit;
mod slider_preview;
mod snapshot;
mod sound;
mod store_net;
mod store_pictures;
mod system_clipboard;
mod text;
mod timeline;
#[cfg(test)]
mod touch_tests;
mod transform;
mod ui;
#[cfg(test)]
mod ui_tests;
mod video;
mod video_decode;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tooncraft_core::{ProjectLibrary, Session};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let snapshot = args.first().is_some_and(|a| a == "--snapshot");
    if snapshot {
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    } else {
        // the app's own runs keep their log beside the projects (a crash's last lines with it),
        // with how the run before ended and the GPU start record
        logfile::start(&app_folder().join(tooncraft_core::applog::LOG_FILE));
        tooncraft_core::applog::log_kept_in(&app_folder());
    }
    log::info!("ToonCraft {} (core {})", env!("TOONCRAFT_VERSION"), tooncraft_core::core_version());
    if snapshot {
        if let Err(e) = snapshot::run(args.get(1..).unwrap_or_default()) {
            log::error!("snapshot: {e}");
        }
        return;
    }
    #[cfg(feature = "drive")]
    drive::start();
    let event_loop = match EventLoop::new() {
        Ok(l) => l,
        Err(e) => {
            log::error!("the window's event loop couldn't be made: {e}");
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut app = App {
        wake: event_loop.create_proxy(),
        in_front: Arc::new(AtomicBool::new(true)),
        video_busy: false,
        session: None,
        library: None,
        showing_projects: false,
        projects: projects::ProjectsUi::default(),
        screen: None,
        ui: ui::UiState::default(),
        settled: false,
        leaving: leaving::Leaving::default(),
        closing_once_copied: false,
        guard: pen::guard::Guard::default(),
        tap_hold: pen::guard::TapHold::default(),
        tap_notes: pen::guard::TapNotes::default(),
        started: std::time::Instant::now(),
        cursor: (0.0, 0.0),
        touch_device: None,
        mouse_device: None,
        held_move: None,
    };
    let ran = event_loop.run_app(&mut app);
    // (the window goes first: nobody waits for the files of the projects left)
    app.screen = None;
    match ran {
        // (the next run's log can tell the app closed as it should: said before the files, which a
        // big project takes a while to write, are waited for)
        Ok(()) => tooncraft_core::applog::log_app_closed(),
        Err(e) => log::error!("the window's event loop stopped: {e}"),
    }
    tooncraft_core::finishing::app_ends();
}

/// The app's folder: the projects, the brushes, the settings and the log are in it.
fn app_folder() -> PathBuf {
    projects_folder().parent().map(std::path::Path::to_path_buf).unwrap_or_default()
}

/// The projects' folder: in the user's application data folder.
fn projects_folder() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ToonCraft").join("projects")
}

/// The brush library's folder, beside the projects.
fn brushes_folder() -> PathBuf {
    projects_folder().with_file_name("brushes")
}

/// The folder the undo history moves its oldest pictures into past its share of memory: beside
/// the projects, never among the system's temporary files. Those are cleared while the app stays
/// open for days (by the system, or a cleaner): an undone picture whose file had gone came back
/// clear, and was saved so. What a run that ended left there goes at the next start.
fn undo_folder() -> PathBuf {
    projects_folder().with_file_name("undo")
}

/// The settings' folder, beside the brushes.
fn settings_folder() -> PathBuf {
    projects_folder().with_file_name("settings")
}

/// The plugins' folder, beside the settings.
fn plugins_folder() -> PathBuf {
    projects_folder().with_file_name("plugins")
}

/// The plugin store's folder (the list as last read, where each plugin came from), beside the
/// plugins.
fn plugin_store_folder() -> PathBuf {
    projects_folder().with_file_name("plugin-store")
}

/// The palettes' folder (with the recent colours), beside the brushes.
fn palettes_folder() -> PathBuf {
    projects_folder().with_file_name("palettes")
}

/// The Fonts folder (the fonts the user imported), beside the brushes.
fn fonts_folder() -> PathBuf {
    projects_folder().with_file_name("Fonts")
}

/// The reader's languages as the system gives them (BCP 47 tags, the first preferred): Windows'
/// locale; elsewhere `LANGUAGE`'s list, else `LC_ALL`, `LC_MESSAGES` or `LANG`.
fn system_languages() -> Vec<String> {
    #[cfg(windows)]
    if let Some(tag) = windows_locale() {
        return vec![tag];
    }
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let tag = |v: &str| {
        let t = v.split(['.', '@']).next().unwrap_or_default().replace('_', "-");
        (!t.is_empty() && t != "C" && t != "POSIX").then_some(t)
    };
    if let Some(list) = var("LANGUAGE") {
        let tags: Vec<String> = list.split(':').filter_map(tag).collect();
        if !tags.is_empty() {
            return tags;
        }
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| var(k).and_then(|v| tag(&v))).into_iter().collect()
}

/// The user's locale on Windows ("ja-JP").
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_locale() -> Option<String> {
    let mut name = [0u16; 85];
    // SAFETY: the buffer is LOCALE_NAME_MAX_LENGTH long; the call writes at most that, and says
    // how many characters it wrote (with the ending zero), 0 on failure
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut name) };
    let n = usize::try_from(n).ok().filter(|&n| n > 1)?;
    let tag = String::from_utf16_lossy(name.get(..n - 1)?);
    (!tag.is_empty()).then_some(tag)
}

/// Where movies are written for the system's decoder to read.
fn video_cache_folder() -> PathBuf {
    std::env::temp_dir().join("tooncraft-videos")
}

/// Saves the open project when the core's clock says (soon after a change, every 30 seconds at
/// most), while the window is the one in front; on a thread of its own, so the window never waits
/// for a save.
fn start_autosave(session: Arc<Session>, in_front: Arc<AtomicBool>) {
    let started = std::thread::Builder::new().name("autosave".into()).spawn(move || {
        loop {
            match session.autosave_due() {
                Some(due) if due <= 0.0 && in_front.load(Ordering::Relaxed) => {
                    if let Err(e) = session.autosave() {
                        log::error!("saving the project: {e}");
                    }
                }
                // looked at every second at most: a save made due at once (a scene opened) goes soon
                Some(due) if due > 0.0 => std::thread::sleep(Duration::from_secs_f64(due.min(1.0))),
                _ => std::thread::sleep(Duration::from_secs(1)),
            }
        }
    });
    if let Err(e) = started {
        log::error!("no autosave thread: {e}");
    }
}

/// Saves the open project (if it changed) on a thread of its own.
fn save_aside(session: &Arc<Session>) {
    let session = Arc::clone(session);
    let started = std::thread::Builder::new().name("save".into()).spawn(move || {
        if let Err(e) = session.save() {
            log::error!("saving the project: {e}");
        }
    });
    if let Err(e) = started {
        log::error!("no thread to save on: {e}");
    }
}

struct App {
    /// Wakes the app for what a pen read by the app itself did (on Wayland).
    wake: EventLoopProxy<()>,
    /// The window is the one in front (the clock's saves wait while it isn't).
    in_front: Arc<AtomicBool>,
    /// Videos' pictures were being decoded at the last frame (one more frame shows the last).
    video_busy: bool,
    /// The project open in the editor.
    session: Option<Arc<Session>>,
    library: Option<Arc<ProjectLibrary>>,
    /// The projects screen shows (else the editor).
    showing_projects: bool,
    projects: projects::ProjectsUi,
    screen: Option<screen::Screen>,
    ui: ui::UiState,
    /// The open project's first frame has been drawn and the library told.
    settled: bool,
    /// The project being saved to be left, on a thread of its own.
    leaving: leaving::Leaving,
    /// The window was closed while a file was being copied out: it closes once that is over.
    closing_once_copied: bool,
    /// A tablet's touches and the mouse's presses kept whole (see `pen::guard`), on a clock from
    /// the app's start; where the mouse pointer is (points) and the devices last heard from.
    guard: pen::guard::Guard,
    tap_hold: pen::guard::TapHold,
    tap_notes: pen::guard::TapNotes,
    started: std::time::Instant,
    cursor: (f32, f32),
    touch_device: Option<winit::event::DeviceId>,
    mouse_device: Option<winit::event::DeviceId>,
    /// The mouse pointer's latest move while the guard holds a release back: handed on after it
    /// (the pen gone up off the tablet: not the stroke's), or once the press joins.
    held_move: Option<WindowEvent>,
}

impl App {
    /// Opens the project file at `path` in the editor; false (and why, on the projects screen) if
    /// it can't be read.
    fn open(&mut self, path: &str) -> bool {
        let Some(session) = &self.session else { return false };
        // (one just renamed: where it is once its file has followed)
        let path = self.library.as_ref().map_or_else(|| path.to_owned(), |l| l.renamed_path(path.to_owned()));
        match session.open_project(path.clone()) {
            Ok(opened) => {
                log::info!("opened {} ({} scenes)", opened.name, opened.scenes);
                self.showing_projects = false;
                self.settled = false;
                self.ui = ui::UiState::default();
                // the editor comes on: its quick guide the first time
                session.editor_shown();
                true
            }
            Err(e) => {
                log::error!("opening {path}: {e}");
                self.projects.message = Some(format!("The project couldn't be opened: {e}"));
                if let Some(library) = self.library.as_ref().filter(|_| self.showing_projects) {
                    library.finish_leftovers();
                }
                false
            }
        }
    }

    /// Help's Share Log (the projects screen's Help card, or the editor menu's): the log saved
    /// where the person picks and shown in its folder; what to say if it couldn't be.
    fn share_log(&self) -> Option<String> {
        logfile::share(&app_folder()).err()
    }

    /// The pen's barrel button pressed (it stands in for a double tap on the pen): what Settings'
    /// Pen Button says, the colour picker shown when it says so.
    fn pen_button(&mut self) {
        let Some(session) = &self.session else { return };
        if self.showing_projects || self.ui.leaving.is_some() {
            return;
        }
        if session.press_pen_button() == tooncraft_core::editor::PenButtonOutcome::ShowColourPicker {
            self.ui.popover = Some(ui::Popover::Colour);
            self.ui.popover_anchor = self.ui.colour_anchor;
        }
        if let Some(screen) = self.screen.as_ref() {
            screen.window.request_redraw();
        }
    }

    /// Leaves the project for the projects screen, or to close the app: it is saved and let go of
    /// first on a thread of its own, the window going on meanwhile (see [`App::left`]).
    fn leave(&mut self, to: leaving::To) {
        let Some(session) = self.session.clone() else { return };
        let wake = self.wake.clone();
        // (the app closed opens the project again next time; one ended as it left for the projects
        // screen shows that)
        let library = self.library.clone().filter(|_| to == leaving::To::Projects);
        self.leaving.start(
            to,
            move || {
                if let Some(library) = &library {
                    library.leaving();
                }
                let Err(e) = session.close_project() else { return true };
                log::error!("saving the project: {e}");
                if let Some(library) = &library {
                    library.stays();
                }
                false
            },
            move || {
                let _ = wake.send_event(());
            },
        );
        self.show_leaving();
    }

    /// Whether the window, asked to close, waits for a file being copied where the user said (its
    /// sheet, with Cancel, stays up meanwhile): this thread is woken once that is over.
    fn waits_for_copy(&mut self) -> bool {
        let Some(copy) = self.ui.export.copying().or(self.projects.copying()) else { return false };
        let wake = self.wake.clone();
        copy.when_over(move || {
            let _ = wake.send_event(());
        });
        self.projects.save_no_more();
        self.closing_once_copied = true;
        true
    }

    /// Once the copy the closed window waited for is over: closed, or shown again when something
    /// is asked or told about it.
    fn close_once_copied(&mut self) {
        if !self.closing_once_copied {
            return;
        }
        self.ui.export.look_at_copy();
        self.projects.look_at_copy();
        if self.waits_for_copy() {
            return;
        }
        self.closing_once_copied = false;
        if !self.ui.export.asks() && self.projects.message.is_none() {
            self.leave(leaving::To::Close);
        } else if let Some(screen) = self.screen.as_ref() {
            screen.window.set_minimized(false);
            screen.window.focus_window();
        }
    }

    /// The window as the project being left has it: no input taken but letting go, and drawn again.
    fn show_leaving(&mut self) {
        self.ui.leaving = self.leaving.since();
        if let Some(screen) = self.screen.as_mut() {
            screen.quiet = self.ui.leaving.is_some();
            screen.window.request_redraw();
        }
    }

    /// Once the project left is saved: the projects screen, or the app closed. Never left with
    /// changes that couldn't be saved: the editor stays, and its alert offers to leave without
    /// saving.
    fn left(&mut self, event_loop: &ActiveEventLoop) {
        let Some((to, saved)) = self.leaving.over() else { return };
        self.show_leaving();
        match (to, saved) {
            (leaving::To::Close, true) => event_loop.exit(),
            (leaving::To::Projects, true) => self.show_projects(),
            (_, false) => {
                if let Some(session) = &self.session {
                    leaving::failed(&mut self.ui, session, to);
                }
                // (closed from the taskbar while minimised: its alert is to be seen)
                if to == leaving::To::Close
                    && let Some(screen) = self.screen.as_ref()
                {
                    screen.window.set_minimized(false);
                    screen.window.focus_window();
                }
            }
        }
    }

    /// The projects screen, its project let go of.
    fn show_projects(&mut self) {
        if let Some(library) = &self.library {
            library.closed();
            library.finish_leftovers();
        }
        self.showing_projects = true;
        // plugins listening told the projects screen opened
        if let Some(plugins) = self.session.as_ref().and_then(|s| s.plugins()) {
            plugins.gallery_opened();
        }
    }
}

impl App {
    /// Seconds since the app started (the guard's clock).
    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// `event` through the guard (a touch, the mouse's left button): what it hands on is handled;
    /// anything else is handled as it came.
    fn window_event_guarded(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let scale = self.screen.as_ref().map_or(1.0, |s| s.window.scale_factor());
        let now = self.now();
        let due = self.guard.tick(now);
        self.hand_on(event_loop, id, due, scale);
        self.lift_by_tip(event_loop, id, scale);
        if let WindowEvent::CursorMoved { position, .. } = &event {
            self.cursor = ((position.x / scale) as f32, (position.y / scale) as f32);
            if self.guard.holds_mouse_release() {
                self.held_move = Some(event);
                return;
            }
        }
        match &event {
            WindowEvent::Touch(t) => self.touch_device = Some(t.device_id),
            WindowEvent::MouseInput { device_id, .. } => self.mouse_device = Some(*device_id),
            _ => {}
        }
        let Some(input) = guard_input(&event, scale, self.cursor) else {
            self.window_event_handled(event_loop, id, event);
            return;
        };
        let out = self.guard.event(input, now);
        // handed on as it came: the event itself (a pen's calibrated force kept)
        if out == [input] {
            self.window_event_handled(event_loop, id, event);
            self.held_move_on(event_loop, id);
        } else {
            self.hand_on(event_loop, id, out, scale);
        }
    }

    /// What the guard hands on, as winit's events; then the pointer's move held back meanwhile,
    /// once no release is.
    fn hand_on(&mut self, event_loop: &ActiveEventLoop, id: WindowId, inputs: Vec<pen::guard::Input>, scale: f64) {
        for input in inputs {
            let event = window_event_of(input, scale, self.touch_device, self.mouse_device);
            self.window_event_handled(event_loop, id, event);
        }
        self.held_move_on(event_loop, id);
    }

    /// The mouse pointer's move held back while a release was, handed on once none is.
    fn held_move_on(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        if !self.guard.holds_mouse_release()
            && let Some(event) = self.held_move.take()
        {
            self.window_event_handled(event_loop, id, event);
        }
    }

    /// When the tablet's pen moving the mouse last touched and went up, as its packets say, on the
    /// guard's clock.
    fn tip(&self) -> pen::guard::Tip {
        let (down, up) = pen::mouse_tip();
        let at = |i: std::time::Instant| i.saturating_duration_since(self.started).as_secs_f64();
        pen::guard::Tip { down: down.map(at), up: up.map(at) }
    }

    /// The mouse's press a tablet's pen made lets go once the pen's tip is up, should its driver's
    /// release never come (see `pen::guard::Guard::tip_lift`).
    fn lift_by_tip(&mut self, event_loop: &ActiveEventLoop, id: WindowId, scale: f64) {
        if !self.guard.mouse_held() {
            return;
        }
        let out = self.guard.tip_lift(self.tip(), self.cursor, self.now());
        self.hand_on(event_loop, id, out, scale);
    }

    /// Wakes the loop when a lift the guard holds back is due, or a press a pen's tip let go of.
    fn wait_for_guard(&self, event_loop: &ActiveEventLoop) {
        let tip = if self.guard.mouse_held() { self.guard.tip_due(self.tip()) } else { None };
        let Some(due) = [self.guard.due(), tip].into_iter().flatten().reduce(f64::min) else { return };
        let at = self.started + Duration::from_secs_f64(due.max(0.0));
        let sooner = match event_loop.control_flow() {
            ControlFlow::WaitUntil(t) => t > at,
            ControlFlow::Wait => true,
            ControlFlow::Poll => false,
        };
        if sooner {
            event_loop.set_control_flow(ControlFlow::WaitUntil(at));
        }
    }

    /// After egui took a pen's touch: the interface's pointer held where the pen landed while it is
    /// a tap's (see `pen::guard::TapHold`), in the events it just made of it (`from` on).
    fn hold_pen_taps(&mut self, event: &WindowEvent, from: usize) {
        let WindowEvent::Touch(t) = event else { return };
        if !pen::touch_is_pen(t.id, t.force.is_some()) {
            return;
        }
        let now = self.now();
        let Some(screen) = self.screen.as_mut() else { return };
        let events = &mut screen.egui.egui_input_mut().events;
        if let Some(made) = events.get_mut(from..) {
            pen::guard::hold_pointer(&mut self.tap_hold, &mut self.tap_notes, made, now);
        }
    }
}

/// A touch's phase as the guard has it.
fn guard_phase(phase: winit::event::TouchPhase) -> pen::guard::Phase {
    use pen::guard::Phase;
    use winit::event::TouchPhase as T;
    match phase {
        T::Started => Phase::Started,
        T::Moved => Phase::Moved,
        T::Ended => Phase::Ended,
        T::Cancelled => Phase::Cancelled,
    }
}

/// `event` as the guard takes it (in points, the window at `scale` pixels a point; the mouse
/// pointer at `cursor`): a touch, a pen's when the system says so or it has a pressure; the
/// mouse's left button.
fn guard_input(event: &WindowEvent, scale: f64, cursor: (f32, f32)) -> Option<pen::guard::Input> {
    use pen::guard::Input;
    match event {
        WindowEvent::Touch(t) => {
            let force = t.force.map(|f| f.normalized() as f32);
            let pen = pen::touch_is_pen(t.id, force.is_some());
            let (x, y) = ((t.location.x / scale) as f32, (t.location.y / scale) as f32);
            let contact = pen::contact(t.id);
            Some(Input::Touch { id: t.id, phase: guard_phase(t.phase), x, y, force, pen, contact })
        }
        WindowEvent::MouseInput { state, button: winit::event::MouseButton::Left, .. } => {
            Some(Input::Mouse { pressed: state.is_pressed(), x: cursor.0, y: cursor.1 })
        }
        _ => None,
    }
}

/// The winit event the guard's `input` stands for.
fn window_event_of(
    input: pen::guard::Input,
    scale: f64,
    touch_device: Option<winit::event::DeviceId>,
    mouse_device: Option<winit::event::DeviceId>,
) -> WindowEvent {
    use pen::guard::{Input, Phase};
    use winit::event::{DeviceId, ElementState, Force, MouseButton, Touch, TouchPhase};
    match input {
        Input::Touch { id, phase, x, y, force, .. } => WindowEvent::Touch(Touch {
            device_id: touch_device.unwrap_or_else(DeviceId::dummy),
            phase: match phase {
                Phase::Started => TouchPhase::Started,
                Phase::Moved => TouchPhase::Moved,
                Phase::Ended => TouchPhase::Ended,
                Phase::Cancelled => TouchPhase::Cancelled,
            },
            location: winit::dpi::PhysicalPosition::new(f64::from(x) * scale, f64::from(y) * scale),
            force: force.map(|f| Force::Normalized(f64::from(f))),
            id,
        }),
        Input::Mouse { pressed, .. } => WindowEvent::MouseInput {
            device_id: mouse_device.unwrap_or_else(DeviceId::dummy),
            state: if pressed { ElementState::Pressed } else { ElementState::Released },
            button: MouseButton::Left,
        },
    }
}

impl ApplicationHandler for App {
    /// A pen read by the app itself (on Wayland) did something: its touches and hovering handed on
    /// as winit's would come, its lean beside them; a barrel button as the pen's button.
    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        self.close_once_copied();
        // (a plugin woke the app: what it changed is drawn)
        if let Some(screen) = self.screen.as_ref() {
            screen.window.request_redraw();
        }
        let Some((id, scale)) = self.screen.as_ref().map(|s| (s.window.id(), s.window.scale_factor())) else { return };
        // pens the system lifted: a touch whose lift never came ends
        for (pen_id, when) in pen::take_lifted() {
            let now = self.now();
            let at = when.saturating_duration_since(self.started).as_secs_f64();
            let out = self.guard.lifted(pen_id, at, now);
            self.hand_on(event_loop, id, out, scale);
        }
        self.wait_for_guard(event_loop);
        for sample in pen::take_samples() {
            let Some(event) = pen::window_event(&sample, scale) else {
                self.pen_button();
                continue;
            };
            match sample.lean {
                Some(lean) => self.ui.pen_lean.insert(sample.id, lean),
                None => self.ui.pen_lean.remove(&sample.id),
            };
            self.window_event(event_loop, id, event);
        }
    }

    /// The loop ends: the pens stop being read before winit closes their connection.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        pen::stop();
        // (macOS ends the app from its menu, or as the user logs out, with no window closed first)
        if let Some(session) = &self.session
            && let Err(e) = session.save()
        {
            log::error!("saving the project as the app ends: {e}");
        }
        if let Some(session) = &self.session {
            session.app_ends();
        }
        // (nor is a rename left half done, or a copy half made)
        if let Some(library) = &self.library {
            library.finish_renames();
        }
        copy_out::end_all(copy_out::LONGEST);
        // the plugins stopped, as the app closes as it should (safe mode's note cleared)
        if let Some(plugins) = self.session.as_ref().and_then(|s| s.plugins()) {
            plugins.stop_all();
        }
    }

    /// A frame asked for later (the text caret's next blink) is due.
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        // lifts the guard held back, now due
        if let Some((id, scale)) = self.screen.as_ref().map(|s| (s.window.id(), s.window.scale_factor())) {
            let due = self.guard.tick(self.now());
            self.hand_on(event_loop, id, due, scale);
            self.lift_by_tip(event_loop, id, scale);
        }
        if let StartCause::ResumeTimeReached { .. } = cause {
            event_loop.set_control_flow(ControlFlow::Wait);
            if let Some(screen) = self.screen.as_ref() {
                screen.window.request_redraw();
            }
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.screen.is_some() {
            return;
        }
        // the graphics backend to start on: none left once each has crashed as it started
        let plan = gpu_start::plan();
        let Some(first_backend) = gpu_start::first(plan, &app_folder()) else {
            gpu_start::tell_none("each graphics backend crashed as it started", &app_folder());
            event_loop.exit();
            return;
        };
        // (a window larger than the screen opens off its edges)
        let room = event_loop.primary_monitor().map(|m| {
            let (size, scale) = (m.size(), m.scale_factor());
            ((f64::from(size.width) / scale) as f32, (f64::from(size.height) / scale) as f32)
        });
        let (width, height) = tooncraft_core::interface_size::first_window(room);
        let attributes = Window::default_attributes()
            .with_title("ToonCraft")
            .with_window_icon(window_icon())
            .with_inner_size(LogicalSize::new(f64::from(width), f64::from(height)))
            .with_min_inner_size(LogicalSize::new(
                tooncraft_core::interface_size::LEAST_ROOM_LONG,
                tooncraft_core::interface_size::LEAST_ROOM_SHORT,
            ));
        let window = match event_loop.create_window(attributes) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                // (the same message as when no backend starts: the log to send named)
                gpu_start::tell_none(&format!("the window couldn't be opened: {e}"), &app_folder());
                event_loop.exit();
                return;
            }
        };
        // the computer, at the top of the log (the screen the window is on)
        tooncraft_core::applog::log_device(logfile::device_facts(&window));
        // a pen winit doesn't read (on Wayland), read by the app itself; on Windows the system's
        // pointer messages and a tablet driver's WinTab (its record kept beside the projects), on a
        // Mac its tablet events
        pen::set_record_folder(app_folder());
        pen::watch(&window, self.wake.clone());
        let library = ProjectLibrary::new(projects_folder().to_string_lossy().into_owned());
        let session = Session::new();
        // the computer's memory, for the pictures a large project keeps ready to play (the core reads
        // it itself on Linux)
        if !cfg!(target_os = "linux")
            && let (Some(total), _) = logfile::memory()
        {
            session.set_memory(total, 0, 0);
        }
        // a tablet's pen may come as the mouse (macOS and X11 hand it over so, as does Windows
        // with its driver's WinTab unread): the mouse's hold follows the pen's pipette setting
        session.set_mouse_may_be_pen(true);
        session.set_brush_folder(brushes_folder().to_string_lossy().into_owned());
        session.set_palette_folder(palettes_folder().to_string_lossy().into_owned());
        // the undo history's oldest pictures, moved out of memory past its share
        session.set_undo_folder(undo_folder().to_string_lossy().into_owned());
        session.set_settings_folder(settings_folder().to_string_lossy().into_owned());
        // the plugins, kept beside the settings, woken through the event loop
        let plugins = tooncraft_core::plugins::Plugins::new(plugins_folder().to_string_lossy().into_owned());
        plugins.use_platform(Arc::new(plugins_ui::DesktopPlatform { wake: self.wake.clone() }));
        // the projects, as plugins reach them (a storage folder's say)
        plugins.use_project_library(Arc::clone(&library));
        plugins.set_foreground(true);
        session.use_plugins(plugins);
        // the fonts text layers can name: those imported, then the system's (only their names
        // are read now), before a project is opened
        session.set_font_folder(fonts_folder().to_string_lossy().into_owned());
        session.set_languages(system_languages());
        session.use_system_fonts();
        session.set_video_decoder(
            Arc::new(video_decode::Decoder::default()),
            video_cache_folder().to_string_lossy().into_owned(),
        );
        // (what is said of a movie or sound only ffmpeg reads here)
        #[cfg(not(windows))]
        session.set_wants_ffmpeg(video_decode::wants_ffmpeg);
        start_autosave(Arc::clone(&session), Arc::clone(&self.in_front));
        session_end::watch(&session);
        self.session = Some(Arc::clone(&session));
        // a project named on the command line (or a PSD, opened with the app: taken in as a new
        // project), else the one open when the app last closed, else the projects screen
        let named = std::env::args()
            .skip_while(|a| a != "--open")
            .nth(1)
            .or_else(|| std::env::args().skip(1).find(|a| !a.starts_with("--") && std::path::Path::new(a).is_file()));
        // (a PSD goes in under the projects screen's progress sheet, its project opened after)
        self.projects.session = Some(Arc::clone(&session));
        let mut importing = false;
        let named = named.and_then(|path| {
            let p = std::path::PathBuf::from(&path);
            let ending = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !tooncraft_core::psd_import::PSD_ENDINGS.contains(&ending.as_str()) {
                return Some(path);
            }
            importing = projects::start_import(&library, &mut self.projects, &[p]);
            None
        });
        let first = if importing { None } else { named.or_else(|| library.reopen()) };
        // the project open last time froze or crashed the app as it opened: said on the screen
        if let Some(told) = library.reopen_notice() {
            self.projects.message = Some(told);
        }
        self.library = Some(library);
        // the window's graphics first, and a first frame of the app's ground on it: the project to
        // open (read meanwhile, a while for a large one) never leaves the window empty (black)
        let mut screen = match screen::Screen::new(window, &event_loop.owned_display_handle(), plan, first_backend) {
            Ok(screen) => screen,
            Err(e) => {
                gpu_start::tell_none(&e, &app_folder());
                event_loop.exit();
                return;
            }
        };
        if first.is_some() {
            screen.frame(&session, false, |_| {});
        }
        self.screen = Some(screen);
        self.showing_projects = !first.is_some_and(|path| self.open(&path));
        if let Some(library) = self.library.as_ref().filter(|_| self.showing_projects) {
            library.finish_leftovers();
        }
        if let Some(screen) = self.screen.as_ref() {
            screen.window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.window_event_guarded(event_loop, id, event);
        self.wait_for_guard(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.left(event_loop);
        // a tablet pen's barrel button pressed (read through WinTab, or a Mac's events): the Pen
        // Button setting
        for _ in 0..pen::take_button_presses() {
            self.pen_button();
        }
        self.wait_for_guard(event_loop);
    }
}

impl App {
    /// A window event, after the guard (see [`App::window_event_guarded`]).
    fn window_event_handled(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(screen) = self.screen.as_mut() else { return };
        let before = screen.egui.egui_input().events.len();
        let response = screen.egui.on_window_event(&screen.window, &event);
        // a pen's taps that slide a little are taps
        self.hold_pen_taps(&event, before);
        let Some(screen) = self.screen.as_mut() else { return };
        // when each pointer event came (egui hands a frame's events over at the frame's time)
        let came = std::time::Instant::now();
        for e in screen.egui.egui_input().events.get(before..).unwrap_or_default() {
            self.ui.pointer_came(e, came);
        }
        // a release egui may leave out (the pointer gone from the window): the canvas's stroke ends
        if let WindowEvent::MouseInput {
            state: winit::event::ElementState::Released,
            button: winit::event::MouseButton::Left,
            ..
        } = &event
        {
            self.ui.mouse_releases += 1;
        }
        // egui hands on a pen's pressure but not its lean: kept here where the system gives it (a
        // pen the app reads itself has its lean set with its samples)
        if let WindowEvent::Touch(t) = &event
            && !pen::reads(t.id)
        {
            if let Some(winit::event::Force::Calibrated { altitude_angle: Some(a), .. }) = t.force {
                self.ui.pen_lean.insert(t.id, ((std::f64::consts::FRAC_PI_2 - a) as f32, 0.0));
            } else if let (_, Some(lean)) = pen::reading(t.id) {
                // the system's own reading of a pen's lean (Windows)
                self.ui.pen_lean.insert(t.id, lean);
            } else {
                self.ui.pen_lean.remove(&t.id);
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.waits_for_copy() {
                    return;
                }
                // the project open is saved, to open again next time; closed once it is
                if self.session.is_some() {
                    self.leave(leaving::To::Close);
                } else {
                    event_loop.exit();
                }
            }
            WindowEvent::Focused(front) => {
                self.in_front.store(front, Ordering::Relaxed);
                // back in front: a picture copied in another app meanwhile is what Paste takes
                if front && let Some(session) = &self.session {
                    system_clipboard::look(session);
                }
                // no longer in front: the project is saved, as when the app goes; the log says the
                // run's worst moments so far
                if !front && let Some(session) = &self.session {
                    save_aside(session);
                }
                if !front {
                    tooncraft_core::applog::log_app_in_background();
                }
            }
            WindowEvent::Resized(size) => {
                screen.resize(size.width, size.height);
                screen.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let Some(session) = self.session.clone() else { return };
                if self.showing_projects {
                    let Some(library) = self.library.clone() else { return };
                    let mut picked = None;
                    self.projects.session = Some(Arc::clone(&session));
                    screen.frame(&session, false, |ui| {
                        ui::projects_keys(ui, &session);
                        picked = projects::show(ui, &library, &mut self.projects);
                    });
                    self.ui.frame_ends();
                    // a frame asked for later (fonts being read for a project's name): woken then
                    if let Some(after) = screen.repaint_after {
                        event_loop.set_control_flow(ControlFlow::WaitUntil(std::time::Instant::now() + after));
                    }
                    #[cfg(feature = "drive")]
                    if drive::active() {
                        event_loop.set_control_flow(ControlFlow::WaitUntil(
                            std::time::Instant::now() + std::time::Duration::from_millis(16),
                        ));
                    }
                    if std::mem::take(&mut self.projects.share_log) {
                        self.projects.message = self.share_log();
                        if let Some(screen) = self.screen.as_ref() {
                            screen.window.request_redraw();
                        }
                    }
                    if let Some(path) = picked
                        && self.open(&path)
                        && let Some(screen) = self.screen.as_ref()
                    {
                        screen.window.request_redraw();
                    }
                    return;
                }
                // playback steps on every frame it shows, and so do a Liquify stroke (which goes on
                // while the pen rests) and the canvas gliding after a two-finger gesture
                let liquifying = session.wants_frames();
                if session.is_playing() || liquifying {
                    session.tick();
                }
                let before = session.revision();
                // the text tool's edit menu offers Paste while the clipboard holds text
                let menu_open = session.text_gizmo(true).is_some_and(|g| !g.menu.is_empty());
                self.ui.clipboard =
                    if menu_open { screen.egui.clipboard_text().filter(|t| !t.is_empty()) } else { None };
                self.ui.frame_begins(std::time::Instant::now());
                screen.frame(&session, true, |ui| ui::editor(ui, &session, &mut self.ui));
                self.ui.frame_ends();
                // a Paste that asked for the picture another app copied
                system_clipboard::paste_if_asked(&session);
                // the project's first frame drawn: its open is over (the next run may open it again)
                if !self.settled && session.project_shown() {
                    self.settled = true;
                    if let Some(library) = &self.library {
                        library.settled();
                    }
                }
                // releases are the canvas's to count in the frame they came before
                self.ui.mouse_releases = 0;
                // a frame asked for later: woken then
                #[cfg(feature = "drive")]
                if drive::active() {
                    screen.repaint_after = Some(std::time::Duration::from_millis(16));
                }
                if let Some(after) = screen.repaint_after {
                    event_loop.set_control_flow(ControlFlow::WaitUntil(std::time::Instant::now() + after));
                }
                // the selection's hatching keeps moving
                // videos' pictures being decoded: drawn again until the last one shows
                let busy = session.videos_busy();
                let videos = busy || std::mem::replace(&mut self.video_busy, busy);
                // (and vector layers' sharp pictures the frame began to draw: shown as they come)
                if session.is_playing()
                    || liquifying
                    || session.wants_frames()
                    || session.revision() != before
                    || session.has_selection()
                    || videos
                {
                    screen.window.request_redraw();
                }
                if std::mem::take(&mut self.ui.share_log) {
                    self.ui.log_trouble = self.share_log();
                    if let Some(screen) = self.screen.as_ref() {
                        screen.window.request_redraw();
                    }
                }
                if std::mem::take(&mut self.ui.to_projects) {
                    self.leave(leaving::To::Projects);
                }
                // Leave Without Saving, as the window was closed
                if std::mem::take(&mut self.ui.close_now) {
                    event_loop.exit();
                }
            }
            _ => {
                if response.repaint {
                    screen.window.request_redraw();
                }
            }
        }
    }
}

/// The window's icon: the app's.
fn window_icon() -> Option<winit::window::Icon> {
    let (pixels, width, height) = app_icon_rgba()?;
    winit::window::Icon::from_rgba(pixels, width, height).ok()
}

/// The app's icon at 256 × 256 (assets/app-icon, drawn by tools/app-icon/make_icon.py), as RGBA
/// (straight alpha, rows top first), its width and its height.
fn app_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let file: &[u8] = include_bytes!("../../assets/app-icon/tooncraft-256.png");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    if info.color_type != png::ColorType::Rgba {
        return None;
    }
    pixels.truncate(info.buffer_size());
    Some((pixels, info.width, info.height))
}

#[cfg(test)]
#[test]
fn the_undo_historys_pictures_are_kept_in_the_apps_folder_not_among_temporary_files() {
    // (beside the projects, wherever those are: the app's own folder, which nothing else clears)
    let folder = undo_folder();
    assert_eq!(folder.parent(), Some(app_folder().as_path()));
    assert_eq!(folder.file_name(), Some(std::ffi::OsStr::new("undo")));
    assert_ne!(folder, std::env::temp_dir().join("tooncraft-undo"));
}

#[cfg(test)]
#[test]
fn the_windows_icon_is_the_apps_icon_whole() {
    let (pixels, width, height) = app_icon_rgba().unwrap();
    assert_eq!((width, height), (256, 256));
    assert_eq!(pixels.len(), 256 * 256 * 4);
    // the tile's rounded corners clear, its middle opaque
    assert_eq!(pixels[3], 0);
    assert_eq!(pixels[(128 * 256 + 128) * 4 + 3], 255);
    assert!(window_icon().is_some());
}
