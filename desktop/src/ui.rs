//! The editor's interface in egui: the top bar, the tool bar on the left, the bar on the right,
//! the timeline at the bottom, and the canvas between them, which hands its pointers to the core.
//! Sizes and colours come from the core's `chrome` module; what each control does is the core's.

use std::{collections::VecDeque, sync::Arc};

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use tooncraft_core::chrome::{self, Theme};
use tooncraft_core::plugins::PluginPlace;
use tooncraft_core::projects::ProjectsColours;
use tooncraft_core::{Phase, PointerEvent, PointerKind, Session, Tool};

use crate::icons::{self, Icon};
use crate::timeline;

/// What the editor shows open, told to the log.
#[path = "ui_log.rs"]
pub mod ui_log;

pub fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Settings' Theme is Light, as the session last said.
static LIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Takes Settings' Theme from the session: every colour drawn from now on is that theme's, so a
/// change shows on the next frame.
pub fn follow_theme(session: &Session) {
    LIGHT.store(session.light_theme(), std::sync::atomic::Ordering::Relaxed);
    let accent = session.plugin_look().accent.unwrap_or(NO_ACCENT);
    ACCENT.store(accent, std::sync::atomic::Ordering::Relaxed);
}

/// A plugin's accent (`ui.look`) as the session last said; [`NO_ACCENT`] for the theme's own.
static ACCENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(NO_ACCENT);
const NO_ACCENT: u32 = u32::MAX;

/// The colours of the theme Settings picks, with a plugin's accent if one sets it (each theme and
/// accent made once and kept: a handful at most).
pub fn theme() -> &'static Theme {
    let accent = ACCENT.load(std::sync::atomic::Ordering::Relaxed);
    if accent == NO_ACCENT {
        return chrome::theme_of(light());
    }
    static MADE: std::sync::Mutex<Vec<((bool, u32), &'static Theme)>> = std::sync::Mutex::new(Vec::new());
    let key = (light(), accent);
    let mut made = MADE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, t)) = made.iter().find(|(k, _)| *k == key) {
        return t;
    }
    let t: &'static Theme = Box::leak(Box::new(tooncraft_core::plugins::plugin_theme(key.0, Some(accent))));
    made.push((key, t));
    t
}

/// Whether Settings' Theme is Light.
pub fn light() -> bool {
    LIGHT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The projects screen's and the Library's colours in that theme.
pub fn looks() -> &'static ProjectsColours {
    if LIGHT.load(std::sync::atomic::Ordering::Relaxed) {
        &tooncraft_core::projects::COLOURS_LIGHT
    } else {
        &tooncraft_core::projects::COLOURS
    }
}

/// Text and marks on a row whose ground is `under`: the selected row's in the selected
/// foreground (white on the light theme's accent), others in the foreground.
pub fn ink_on(under: u32) -> u32 {
    if under == theme().row_selected { theme().selected_foreground } else { theme().foreground }
}

/// A row's icon button (its eye): the icon in `colour` over the row's ground `under`, drawn with
/// `p` and taking presses only inside what it shows (a scrolled list's row half out of it keeps
/// its eye inside the list).
pub fn row_icon_button(
    ui: &mut Ui,
    p: &egui::Painter,
    rect: Rect,
    (icon, colour, under): (Icon, u32, u32),
    id: &str,
) -> egui::Response {
    let response = ui.interact(rect.intersect(p.clip_rect()), ui.scope_id().with(id), Sense::click());
    let hover = ui.ctx().animate_bool(response.id.with("hover transition"), response.hovered());
    let pressed = response.is_pointer_button_down_on();
    let strength = hover.max(if pressed { 0.7 } else { 0.0 });
    if strength > 0.0 {
        p.rect_filled(rect, 8, c(theme().highlight).gamma_multiply(strength * 0.22));
    }
    let glyph = if pressed { rect.shrink(1.0) } else { rect.expand(hover * 1.5) };
    icons::draw_on(p, glyph.intersect(p.clip_rect()), icon, c(colour), c(under));
    response
}

/// Black at a theme's alpha (0 … 255).
pub fn shade(alpha: u32) -> Color32 {
    Color32::from_black_alpha(alpha.min(255) as u8)
}

/// What the interface itself keeps: which panels and popovers are open, the timeline's scroll,
/// and the pointers held on the canvas.
#[derive(Default)]
pub struct UiState {
    /// The crop tool was in hand last frame (taking it up opens the Properties panel).
    pub cropping: bool,
    /// A field had the keyboard when the keys were last looked at.
    pub typing: bool,
    /// The top bar's second row (the disclosure arrow).
    pub labels: bool,
    pub fullscreen: bool,
    pub layers_open: bool,
    /// The companion animation-track panel (its eye hides timeline rows only).
    pub animation_tracks_open: bool,
    /// Animation tracks hidden from the main timeline only; never stage visibility or project data.
    pub timeline_hidden_tracks: std::collections::HashSet<u64>,
    /// Scroll position of the Animation Layers companion panel.
    pub animation_tracks_scroll: f32,
    /// A row drag currently owned by the companion panel rather than the main timeline.
    pub animation_tracks_dragging: bool,
    /// User-arranged order of the two right-bar panel launcher icons (Layers, Animation).
    pub panel_launcher_order: Vec<u8>,
    /// The panel launcher currently being dragged, by its stable kind id.
    pub panel_launcher_drag: Option<u8>,
    /// The scenes opened from the scenes popover so far (each one closes the panels).
    pub scene_openings: u64,
    /// The Properties panel shows the drawing layer (0) or its animation layer (1).
    pub properties_tab: usize,
    /// How far the Properties panel's cards are scrolled, and how tall they were last laid out.
    pub properties_scroll: f32,
    pub properties_content: f32,
    pub properties_open: bool,
    pub popover: Option<Popover>,
    /// Source rectangle for menus opened by the Animation Layers companion panel.
    pub panel_popover_source: Option<Rect>,
    /// The open popover's card as last laid out (which popover, where).
    pub popover_card: Option<(Popover, Rect)>,
    /// The colour picker's card while it floats as a panel.
    pub colour_panel: Option<Rect>,
    /// The timeline row a row menu is for, and the row being renamed with its name so far.
    pub menu_row: usize,
    pub renaming_row: Option<(usize, String)>,
    /// The scene being renamed in the scenes popover (its Rename), with its name so far.
    pub renaming_scene: Option<(usize, String)>,
    /// The loop popover's field being typed into (0 Start, 1 End) and its text.
    pub loop_field: Option<(usize, String)>,
    /// The menu row just picked.
    pub menu_pick: Option<String>,
    /// Where the menu's arrow points: the burger's (or, wide, Actions') middle at the bar's bottom.
    pub menu_anchor: Pos2,
    /// Where the open popover points (the top middle of the button that opened it).
    pub popover_anchor: Pos2,
    /// The colour button's middle, where the colour picker points when its key opens it.
    pub colour_anchor: Pos2,
    pub timeline_scroll: f32,
    /// The current frame the frames were last kept in view for (none before the timeline first
    /// shows): see `chrome::timeline_follow`.
    pub timeline_followed: Option<u32>,
    /// The timeline's rows scrolled up and down (once they don't fit).
    pub timeline_vscroll: f32,
    /// A pinch on the timeline's frames (the trackpad's, or ctrl and the wheel): its scale so far.
    pub timeline_pinch: Option<f32>,
    /// The timeline's header and bottom bar scrolled sideways (when too narrow for their buttons).
    pub header_scroll: f32,
    /// A press on the timeline's header under way (held, it drags the timeline's height), whether
    /// it drags far enough that its buttons are left alone, and what the one let go this frame did.
    pub header_pressed: bool,
    pub header_dragging: bool,
    pub header_lift: Option<tooncraft_core::HeaderLift>,
    pub bar_scroll: f32,
    /// The Layers panel's add menu (at the button's middle height), a layer's menu (the layer
    /// and its row's middle height), the empty list's Paste (at the tap), the layer being renamed
    /// and its name so far.
    pub add_menu: Option<f32>,
    pub layer_menu: Option<(usize, f32)>,
    pub paste_menu: Option<Pos2>,
    pub renaming: Option<(usize, String)>,
    /// How far the Layers panel's rows are scrolled (once they don't all fit).
    pub layers_scroll: f32,
    /// The layers' thumbnails: by layer, the version made, and the texture.
    pub layer_thumbs: std::collections::HashMap<u64, (u64, egui::TextureHandle)>,
    /// The pictures along drawings' and groups of rows' cells, made away from this thread (see
    /// [`crate::timeline::Pictures`]).
    pub thumbs: crate::timeline::Pictures,
    /// The paper under a drawing's first picture: two by two squares, repeated.
    pub checker_tile: Option<egui::TextureHandle>,
    /// Settings' Checker Pattern in Thumbnails, as the session last said.
    pub checker_thumbnails: bool,
    /// The pixels per point the pictures above were made at (another interface size makes them
    /// again, sharp at its pixels).
    pub pictures_ppp: f32,
    /// The mouse's button is held on the canvas, and where it was last (screen pixels).
    mouse_down: bool,
    mouse_at: (f32, f32),
    /// How often the system let the mouse's left button go since the last frame (egui leaves a
    /// release out once the pointer has left the window).
    pub mouse_releases: u32,
    /// Touches held on the canvas.
    touches: Vec<u64>,
    /// The Space key held: a press on the canvas meanwhile pans it, a tap plays or pauses.
    pub space: tooncraft_core::space_pan::SpacePan,
    /// A pen hovering over the canvas: when it last moved there (egui's clock). The system says
    /// nothing when it leaves the hover range, so a hover not heard of for [`HOVER_LOST`] ends.
    hovered: Option<f64>,
    /// A pen's lean by touch, where the system gives it: its tilt from upright and the way its top
    /// leans, clockwise from up (radians; 0 where only the tilt is known).
    pub pen_lean: std::collections::HashMap<u64, (f32, f32)>,
    /// When the session started, for the selection's moving dashes.
    started: Option<std::time::Instant>,
    /// The pointer events the system handed over since the last frame, each with when it came:
    /// egui hands a frame's events over together at the frame's time, and the canvas gives the
    /// core each one's own.
    pointer_stamps: VecDeque<(egui::Event, std::time::Instant)>,
    /// When the frame now drawn took its events.
    frame_began: Option<std::time::Instant>,
    /// The projects screen was asked for (the menu's Projects, or the wide bar's).
    pub to_projects: bool,
    /// The brush library and editor's own state.
    pub brushes: crate::brushes::BrushUi,
    /// Add Shape's pictures of its presets.
    pub shape_pictures: crate::paths::ShapePictures,
    /// Whether the colour picker was open the frame before (its closing adds a recent colour).
    colour_was_open: bool,
    /// The colour popover's own state.
    pub colour: crate::colour::ColourUi,
    /// The settings sheet's own state.
    pub settings: crate::settings::SettingsUi,
    /// The Library sheet's own state.
    pub clip_library: crate::clip_library::ClipLibraryUi,
    /// Sound: the speakers, the microphone, the Add Audio alert.
    pub sound: SoundUi,
    pub media: crate::media::MediaUi,
    /// The Export page's own state.
    pub export: crate::export::ExportUi,
    /// A notice over the canvas, and when it came (the interface's clock, seconds).
    pub notice: Option<(tooncraft_core::Notice, f64)>,
    /// The title-only alert a backup ended in, when it came and how long it stays.
    pub backup_notice: Option<(String, f64, f32)>,
    /// The open project couldn't be saved: the alert the core gave, once a run of failures.
    pub save_trouble: Option<tooncraft_core::SaveTrouble>,
    /// The Help card's Share Log was tapped: the app saves the log to send (`main`); and what to
    /// say when it couldn't.
    pub share_log: bool,
    pub log_trouble: Option<String>,
    /// A Help page (or Leave a Review's question) over the editor.
    pub help: crate::help_pages::HelpPages,
    /// The Add Effect page shows over the Properties panel, with its search so far; the page a
    /// settings card's list row pushed (the card's row flag and id, the row), and the number being
    /// typed.
    pub effects_page: bool,
    /// The Blend Mode picker pushed in the Properties panel.
    pub blend_page: bool,
    /// The Group card's Loop Mode list is pushed over the Properties panel.
    pub loop_page: bool,
    /// The Typeface list is pushed over the Properties panel; its rows' names drawn in their own
    /// fonts (by name, with the scale they were drawn at); what the last Import Font couldn't take.
    pub typeface_page: bool,
    pub typeface_labels: std::collections::HashMap<String, (f32, Option<egui::TextureHandle>)>,
    pub font_message: Option<String>,
    /// How far its list is scrolled (none: not yet, so it opens on the current mode).
    pub blend_scroll: Option<f32>,
    pub effect_search: String,
    /// How far the Add Effect page's list is scrolled.
    pub effect_scroll: f32,
    pub choice_page: Option<(bool, u64, tooncraft_core::editor::EffectControl)>,
    pub effect_number: Option<(tooncraft_core::editor::EffectControl, String)>,
    /// The text row being typed into (a bone's name), with what is typed.
    pub effect_text: Option<(tooncraft_core::editor::EffectControl, String)>,
    /// The rig's Bone Hierarchy page is pushed over the Properties panel.
    pub bone_hierarchy_page: bool,
    /// How far the Bone Hierarchy page's bones are scrolled.
    pub bone_hierarchy_scroll: f32,
    /// The rig's Bone Bindings page pushed over the Properties panel.
    pub bone_bindings_page: bool,
    /// How far the Bone Bindings page's layers are scrolled.
    pub bone_bindings_scroll: f32,
    /// The Transform card's field being typed into, with what is typed; the transform menu's card
    /// as last shown (the canvas leaves its presses to it).
    pub transform_edit: Option<(tooncraft_core::TransformField, String)>,
    pub transform_menu: Option<Rect>,
    /// The row of the Layers panel or the timeline a press is held on.
    pub list_press: Option<(tooncraft_core::LayerList, usize)>,
    /// A press is held on the timeline's frames grid.
    pub grid_press: bool,
    /// The keyframe mode property row whose label (or, true, header) a press is held on (a tap or a
    /// swipe).
    pub key_label: Option<(usize, bool)>,
    /// The Symbol card's Loop Mode list, or its Clip list, is pushed over the Properties panel.
    pub symbol_loop_page: bool,
    pub clip_page: bool,
    /// The clipboard's text, read while the text tool's edit menu is open (for its Paste); the
    /// menu's card as last shown (the canvas leaves its presses to it).
    pub clipboard: Option<String>,
    pub text_menu: Option<Rect>,
    /// How far the Liquify popover's rows are scrolled.
    pub liquify_scroll: f32,
    /// The Transform Hierarchy popover's own state.
    pub hierarchy: crate::hierarchy::HierarchyUi,
    /// The frame markers' popovers and Select From Markers' page.
    pub markers: crate::markers::MarkerUi,
    /// The Effects card's menu while open, and the effect being renamed in place (the row's or the
    /// drawing layer's, its id, its name so far).
    pub effect_menu: Option<crate::effects::EffectMenuAt>,
    pub effect_rename: Option<(bool, u64, String)>,
    /// The top bar's Size or Strength slider's preview while open.
    pub slider_preview: Option<crate::slider_preview::PreviewUi>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    Menu,
    Fps,
    Onion,
    Loop,
    Colour,
    RowMenu,
    /// Row and add menus opened from the Animation Layers companion panel.
    AnimationRowMenu,
    AddAnimationRowMenu,
    /// A keyframe mode property row's menu (the row tapped last).
    KeyRowMenu,
    /// The key menu (a selected key tapped again, or a selected row's empty frame).
    KeyMenu,
    /// The timeline's "+": a group of rows or a row.
    AddRowMenu,
    DrawingMenu,
    Scenes,
    /// The brush library, for the brush tool in hand.
    Brushes,
    /// The Settings sheet (the menu's Settings, or the fill tool's More).
    Settings,
    /// The Library sheet (the menu's Library, the wide bar's, ⌥L).
    Library,
    /// The picked key's easing curve.
    Easing,
    /// The transform tool's scaling modes.
    ScalingMode,
    ResizingFilter,
    /// The selection tool's modes, its More menu, and the Soft Edge slider.
    SelectionMode,
    SelectionMore,
    SoftEdge,
    /// The path tool's Add Shape (its second tap), and its modes.
    AddShape,
    PathMode,
    /// The smudge tool's second tap while it liquifies: Liquify's modes and settings.
    Liquify,
    /// The Transform Hierarchy popover (the timeline's hierarchy button), and a transform row's
    /// cell menu (`menu_row`'s), whose one item opens it.
    Hierarchy,
    CellMenu,
    /// The play cursor's menu (a tap on it in the ruler), and a frame marker's info (a tap on the
    /// marker, or Set Marker).
    CursorMenu,
    MarkerInfo,
    /// The timeline header's menu (a tap beside its buttons while it has a dragged height).
    TimelineHeight,
    /// The top bar's Size or Strength slider's preview (`slider_preview` says which).
    SliderPreview,
    /// The Help card (the menu's Help), as the projects screen shows it.
    Help,
}

/// Sound's part of the interface's state lives in `audio_ui`.
pub use crate::audio_ui::SoundUi;

/// The most pointer events kept between two frames (a window left without frames keeps the newest).
const POINTER_STAMPS: usize = 4096;

impl UiState {
    fn now(&mut self) -> f64 {
        self.started.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64()
    }

    /// The system handed `event` (a pointer's) over to egui at `at`.
    pub fn pointer_came(&mut self, event: &egui::Event, at: std::time::Instant) {
        if matches!(event, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::Touch { .. })
        {
            if self.pointer_stamps.len() >= POINTER_STAMPS {
                self.pointer_stamps.pop_front();
            }
            self.pointer_stamps.push_back((event.clone(), at));
        }
    }

    /// The next frame takes the events handed over until `at`.
    pub fn frame_begins(&mut self, at: std::time::Instant) {
        self.frame_began = Some(at);
    }

    /// The frame is drawn: its events' times are spent.
    pub fn frame_ends(&mut self) {
        self.pointer_stamps.clear();
        self.frame_began = None;
    }

    /// When `event` came, on egui's clock (`frame_time` the frame's): its own time when the system
    /// handed it over this frame, else the frame's.
    fn pointer_time(&mut self, event: &egui::Event, frame_time: f64) -> f64 {
        // Events normally arrive in the same order egui gives them to the canvas. Consume the
        // front in O(1); if egui omitted an earlier event, discard only the stale prefix, without
        // the repeated element-shifting cost of Vec::remove/drain.
        let Some(k) = self.pointer_stamps.iter().position(|(e, _)| e == event) else { return frame_time };
        for _ in 0..k {
            self.pointer_stamps.pop_front();
        }
        let came = self.pointer_stamps.pop_front().map(|(_, at)| at);
        match (came, self.frame_began) {
            (Some(came), Some(began)) => frame_time - began.saturating_duration_since(came).as_secs_f64(),
            _ => frame_time,
        }
    }
}

/// The ground of a page or sheet over the editor: takes the presses nothing on it takes, so the
/// editor under it is out of reach. It sits an order under the page's controls (areas of their
/// own in the foreground): a press on the ground would otherwise lift it over them, and they would
/// take no more taps.
pub fn sink(ui: &Ui, id: egui::Id, rect: Rect) {
    egui::Area::new(id).constrain(false).order(egui::Order::Middle).fixed_pos(rect.min).show(ui.ctx(), |ui| {
        ui.allocate_rect(rect, Sense::click_and_drag());
    });
}

/// Keeps `area` (an [`egui::Area`]'s layer) drawn just over `sheet`, a layer painted through
/// `layer_painter` with no area of its own. egui draws such a layer after every area of its order,
/// so an area's cards or text field on the sheet would sit under it, out of sight. Called each
/// frame the area shows; the sheet stays over the areas under it.
pub fn keep_over(ctx: &egui::Context, sheet: egui::LayerId, area: egui::LayerId) {
    ctx.move_to_top(sheet);
    ctx.set_sublayer(sheet, area);
}

/// `v` kept between `lo` and `hi`, `lo` winning when the room is too small for both (as a card
/// kept on a screen shorter than it): unlike `f32::clamp`, never a panic.
pub fn within(v: f32, lo: f32, hi: f32) -> f32 {
    v.min(hi).max(lo)
}

/// Where a one-line field typed into in place stands this frame (see [`typing`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Still being typed into.
    Going,
    /// Ended by Enter, a press elsewhere or another field taking the keyboard: what was typed is
    /// kept.
    Kept,
    /// Ended by Escape: the value stays as it was.
    Escaped,
}

/// A one-line field typed into in place (`edit`, its response this frame, holding `text`): it takes
/// the keyboard as it opens (once the press that opened it is let go, so its let-go doesn't count
/// as a click elsewhere) and not again once it has had it, so Enter, a press elsewhere or Escape
/// end it. It opens all chosen ([`open_all_chosen`]).
pub fn typing(ui: &Ui, edit: &egui::Response, text: &str) -> Typed {
    if edit.lost_focus() {
        return if ui.input(|i| i.key_pressed(egui::Key::Escape)) { Typed::Escaped } else { Typed::Kept };
    }
    if !ui.ctx().memory(|m| m.has_focus(edit.id)) && !ui.input(|i| i.pointer.any_down()) {
        edit.request_focus();
    }
    open_all_chosen(ui, edit, text);
    Typed::Going
}

/// A one-line field (`edit`, its response this frame, holding `text`) opens with all of it chosen,
/// tapped or opened by code, wherever the tap landed, so what is typed replaces it: chosen the
/// first frame it has the keyboard and no button is held (until the press that opened it is let
/// go, egui moves the caret with it, and a field without the keyboard keeps only its caret). Once
/// open, a press puts the caret where it lands. (A search field keeps the caret it is given.)
pub fn open_all_chosen(ui: &Ui, edit: &egui::Response, text: &str) {
    let key = edit.id.with("open all chosen");
    let pass = ui.ctx().cumulative_pass_nr();
    let focused = edit.has_focus();
    // (the pass it was last seen in, whether it had the keyboard then, and whether its choosing
    // waits for a press to be let go; a field not seen the pass before comes anew)
    let (seen, had, waited) = ui.ctx().memory_mut(|m| m.data.get_temp::<(u64, bool, bool)>(key)).unwrap_or_default();
    let fresh = seen.saturating_add(1) < pass;
    let mut waiting = focused && (fresh || !had || waited);
    if waiting && !ui.input(|i| i.pointer.any_down()) {
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), edit.id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text_selection::CCursorRange::select_all_str(text)));
        state.store(ui.ctx(), edit.id);
        waiting = false;
        ui.ctx().request_repaint();
    } else if waiting {
        ui.ctx().request_repaint();
    }
    ui.ctx().memory_mut(|m| m.data.insert_temp(key, (pass, focused, waiting)));
}

/// A button's highlight: the chosen tool or open panel.
pub fn highlight(p: &egui::Painter, rect: Rect) {
    highlight_in(p, rect, theme().highlight);
}

/// A button's highlight in `colour`.
fn highlight_in(p: &egui::Painter, rect: Rect, colour: u32) {
    let inset = (chrome::BUTTON - chrome::HIGHLIGHT) / 2.0;
    p.rect_filled(rect.shrink(inset), chrome::HIGHLIGHT_RADIUS, c(colour));
}

/// A square button with an icon: returns its response.
pub fn icon_button(ui: &mut Ui, rect: Rect, icon: Icon, on: bool, enabled: bool, id: &str) -> egui::Response {
    icon_button_lit(ui, rect, icon, on, enabled, theme().highlight, id)
}

/// The loop button: lit in the loop's own highlight while the scene loops.
pub fn loop_button(ui: &mut Ui, rect: Rect, on: bool, id: &str) -> egui::Response {
    icon_button_lit(ui, rect, Icon::Loop, on, true, theme().loop_highlight, id)
}

/// An icon button lit in `lit` while `on`.
pub fn icon_button_lit(
    ui: &mut Ui,
    rect: Rect,
    icon: Icon,
    on: bool,
    enabled: bool,
    lit: u32,
    id: &str,
) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(id), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let hover = ui.ctx().animate_bool(response.id.with("hover transition"), response.hovered() && enabled);
    let selected = ui.ctx().animate_bool(response.id.with("selected transition"), on);
    let pressed = response.is_pointer_button_down_on();
    let inset = (chrome::BUTTON - chrome::HIGHLIGHT) / 2.0;
    if selected > 0.0 {
        p.rect_filled(rect.shrink(inset), chrome::HIGHLIGHT_RADIUS, c(lit).gamma_multiply(selected));
    }
    if hover > 0.0 || pressed {
        let strength = hover.max(if pressed { 0.85 } else { 0.0 });
        p.rect_filled(rect.expand(hover * 2.0), CornerRadius::same(8), c(lit).gamma_multiply(strength * 0.38));
    }
    let colour = if !enabled {
        c(theme().disabled)
    } else if on {
        c(theme().selected_foreground)
    } else {
        c(theme().icon)
    };
    let under = c(if on { lit } else { theme().background2 });
    let glyph = if pressed { rect.shrink(1.0) } else { rect.expand(hover * 1.8) };
    icons::draw_on(p, glyph, icon, colour, under);
    response
}

/// Draws three offset layer sheets. The strongest sheet is at the bottom for Animation
/// Layers (vertical stack), and at the right for Drawing Layers (horizontal stack).
fn draw_panel_layers_icon(p: &egui::Painter, rect: Rect, on: bool, vertical: bool) {
    let base = c(if on { theme().selected_foreground } else { theme().icon });
    let centre = rect.center();
    for index in 0..3 {
        let strength = match index {
            0 => 0.30,
            1 => 0.62,
            _ => 1.0,
        };
        let offset = (index as f32 - 1.0) * 7.0;
        let shift = if vertical { vec2(0.0, offset) } else { vec2(offset, 0.0) };
        let sheet = centre + shift;
        let colour = base.gamma_multiply(strength);
        let sheet_rect = Rect::from_center_size(sheet, vec2(15.0, 12.0));
        p.rect_stroke(sheet_rect, 2, Stroke::new(1.8, colour), StrokeKind::Inside);
    }
}

/// Launcher for the Animation Layers panel: sheets stacked top-to-bottom, strongest at the bottom.
pub fn animation_tracks_button(ui: &mut Ui, rect: Rect, on: bool, id: &str) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let p = ui.painter();
    let hover = ui.ctx().animate_bool(response.id.with("hover transition"), response.hovered());
    if on {
        highlight_in(p, rect, theme().highlight);
    }
    if hover > 0.0 || response.is_pointer_button_down_on() {
        let strength = hover.max(if response.is_pointer_button_down_on() { 0.7 } else { 0.0 });
        p.rect_filled(rect.expand(hover), 8, c(theme().highlight).gamma_multiply(strength * 0.22));
    }
    draw_panel_layers_icon(p, rect.expand(hover * 1.5), on, true);
    response
}

/// Launcher for Drawing Layers: sheets sliding left-to-right, strongest at the right.
fn drawing_layers_button(ui: &mut Ui, rect: Rect, on: bool, id: &str) -> egui::Response {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let p = ui.painter();
    let hover = ui.ctx().animate_bool(response.id.with("hover transition"), response.hovered());
    if on {
        highlight_in(p, rect, theme().highlight);
    }
    if hover > 0.0 || response.is_pointer_button_down_on() {
        let strength = hover.max(if response.is_pointer_button_down_on() { 0.7 } else { 0.0 });
        p.rect_filled(rect.expand(hover), 8, c(theme().highlight).gamma_multiply(strength * 0.22));
    }
    draw_panel_layers_icon(p, rect.expand(hover * 1.5), on, false);
    response
}

const TOOL_ICONS: [(Tool, Icon); 9] = [
    (Tool::Pointer, Icon::Pointer),
    (Tool::Selection, Icon::Selection),
    (Tool::Brush, Icon::Brush),
    (Tool::Eraser, Icon::Eraser),
    (Tool::Smudge, Icon::Smudge),
    (Tool::Fill, Icon::Fill),
    (Tool::Pipette, Icon::Pipette),
    (Tool::Text, Icon::Text),
    (Tool::Path, Icon::Path),
];

/// The whole editor, over the canvas the renderer has drawn.
pub fn editor(ui: &mut Ui, session: &Arc<Session>, state: &mut UiState) {
    follow_theme(session);
    state.checker_thumbnails = session.appearance().checker_thumbnails;
    // pictures being unpacked: drawn again as they come
    if session.pictures_unpacking() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    }
    let ppp = ui.ctx().pixels_per_point();
    if state.pictures_ppp != ppp {
        state.pictures_ppp = ppp;
        state.layer_thumbs.clear();
        state.thumbs.clear();
        state.brushes.forget_previews();
    }
    // what shows open, told to the log
    let brush_editor = session.brush_editor();
    ui_log::tell(ui, session, state, brush_editor.is_some());
    // the brush editor takes the whole screen while it is open
    if let Some(view) = brush_editor {
        state.popover = None;
        crate::brushes::editor(ui, session, &mut state.brushes, &view);
        return;
    }
    // so does the Export page
    if state.export.open {
        state.popover = None;
        crate::export::page(ui, session, &mut state.export);
        return;
    }
    let screen = ui.max_rect();
    let tools = session.tool_state();
    let tl = session.timeline();
    // a scene opened from the scenes popover: the editor comes up afresh, the panels closed (the
    // core collapses the timeline)
    if tl.scene_openings != state.scene_openings {
        state.scene_openings = tl.scene_openings;
        state.layers_open = false;
        state.properties_open = false;
        state.animation_tracks_open = false;
        state.timeline_hidden_tracks.clear();
        state.animation_tracks_scroll = 0.0;
        state.animation_tracks_dragging = false;
    }
    let key_rows = if tl.keyframe_mode { session.key_lines() } else { 0 };
    let timeline_h = if state.fullscreen {
        0.0
    } else {
        // Animate the canvas edge with the timeline, retaining the user's dragged height.
        let collapsed = chrome::timeline_height_dragged(
            tl.rows.len() as u32 + 1, key_rows, !tl.markers.is_empty(), false, tl.dragged_height, screen.height(),
        );
        let expanded = chrome::timeline_height_dragged(
            tl.rows.len() as u32 + 1, key_rows, !tl.markers.is_empty(), true, tl.dragged_height, screen.height(),
        );
        let progress = ui.ctx().animate_bool(ui.scope_id().with("timeline expand collapse"), tl.expanded);
        collapsed + (expanded - collapsed) * progress
    };
    let bars = if state.fullscreen { 0.0 } else { chrome::TOP_BAR };
    let side = if state.fullscreen { 0.0 } else { chrome::SIDE_BAR };
    let mut canvas = Rect::from_min_max(
        pos2(screen.left() + side, screen.top() + bars),
        pos2(screen.right() - side, screen.bottom() - timeline_h),
    );
    // the canvas first, so the bars drawn after take their own clicks; the labels' tab covers it
    let top = Rect::from_min_size(screen.min, vec2(screen.width(), chrome::TOP_BAR));
    let mut covered: Vec<Rect> = Vec::new();
    let fullscreen_out = state.fullscreen.then(|| {
        Rect::from_min_size(
            pos2(screen.right() - chrome::FULLSCREEN - chrome::FULLSCREEN_INSET,
                screen.top() + chrome::FULLSCREEN_INSET),
            vec2(chrome::FULLSCREEN, chrome::FULLSCREEN),
        )
    });
    if let Some(r) = fullscreen_out {
        covered.push(r);
    }
    let tab_open = state.labels && has_options(tools.tool) && !tools.resting && !state.fullscreen;
    if tab_open {
        let first = option_rects(top, tools.tool).0.left();
        let liquify = if tools.tool == Tool::Smudge { crate::liquify::button_rect(session, top) } else { None };
        covered.push(labels_tab(top, liquify.map_or(first, |r| r.left())));
    }
    // Drawing Layers and Animation Layers dock opposite the tool bar. Properties docks on
    // the tool side, so moving its launcher above Transform also moves the panel itself.
    let sides = tooncraft_core::appearance::editor_sides(screen.width(), session.appearance().left_handed);
    let panel = {
        let r = crate::layers::panel_rect(
            screen,
            timeline_h,
            if tab_open && !sides.left_handed { chrome::LABELS_TAB } else { 0.0 },
        );
        Rect::from_min_size(pos2(screen.left() + sides.panel_x, r.top()), r.size())
    };
    let properties_panel = {
        let r = crate::layers::panel_rect(screen, timeline_h, 0.0);
        let x = if sides.left_handed {
            screen.right() - chrome::SIDE_BAR - chrome::PANEL_WIDTH
        } else {
            screen.left() + chrome::SIDE_BAR
        };
        Rect::from_min_size(pos2(x, r.top()), r.size())
    };
    let other_panel_open = state.layers_open || state.animation_tracks_open;
    let properties_docked = state.properties_open && !state.fullscreen;
    let other_docked = other_panel_open && !state.fullscreen;
    // Animate docked panel columns at the UI boundary. The canvas follows the same eased
    // geometry; no drawing, playback, or frame-rendering work is added to the renderer.
    let properties_progress = ui.ctx().animate_bool(ui.scope_id().with("properties panel reveal"), properties_docked);
    let other_progress = ui.ctx().animate_bool(ui.scope_id().with("layers panel reveal"), other_docked);
    if other_docked || other_progress > 0.001 {
        covered.push(panel);
    }
    if properties_docked || properties_progress > 0.001 {
        covered.push(properties_panel);
    }
    // Each side gets its own docked column. Properties occupies the tool side; the layer panels
    // occupy the opposite side, and both can remain open together.
    let left_progress = if sides.left_handed { other_progress } else { properties_progress };
    let right_progress = if sides.left_handed { properties_progress } else { other_progress };
    let left_width = chrome::PANEL_WIDTH * left_progress;
    let right_width = chrome::PANEL_WIDTH * right_progress;
    canvas.min.x += left_width;
    canvas.max.x -= right_width;
    session.set_panel_column(left_width * ppp, right_width * ppp);
    session.set_viewport(
        screen.width() * ppp,
        screen.height() * ppp,
        ppp,
        side * ppp,
        bars * ppp,
        side * ppp,
        timeline_h * ppp,
    );
    let reveal_panel = |rect: Rect, progress: f32, from_left: bool| {
        if from_left {
            Rect::from_min_max(rect.min, pos2(rect.left() + rect.width() * progress, rect.bottom()))
        } else {
            Rect::from_min_max(pos2(rect.right() - rect.width() * progress, rect.top()), rect.max)
        }
    };
    let other_reveal = reveal_panel(panel, other_progress, sides.left_handed);
    let properties_reveal = reveal_panel(properties_panel, properties_progress, !sides.left_handed);
    covered.extend(state.transform_menu);
    covered.extend(state.text_menu);
    // the colour picker floating as a panel
    covered.extend(state.colour_panel);
    // the breadcrumb while a symbol is open
    let crumb = if state.fullscreen { None } else { session.symbol_path().map(|path| crumb_rect(ui, screen, path)) };
    covered.extend(crumb.as_ref().map(|c| c.0));
    // the backup reminder's card, under the top bar (or the breadcrumb)
    let alert_up = session.scaling_prompt().is_some() || state.backup_notice.is_some();
    let backup = crate::backup::tick(ui, session, alert_up, 0.0).filter(|_| !state.fullscreen);
    covered.extend(backup.as_ref().map(|b| crate::backup::card_rect(screen.min, b)));
    // Animate the split from the panel edge so Animation Layers never paints outside its
    // allocated region during the first frames (or while closing).
    let animation_progress =
        ui.ctx().animate_bool(ui.scope_id().with("animation layers panel reveal"), state.animation_tracks_open);
    let layers_progress = ui.ctx().animate_bool(ui.scope_id().with("drawing layers panel reveal"), state.layers_open);
    let empty = Rect::from_min_max(panel.min, panel.min);
    let split = panel.bottom() - panel.height() * 0.5 * animation_progress;
    let layers_part =
        if layers_progress > 0.001 { Rect::from_min_max(panel.min, pos2(panel.right(), split)) } else { empty };
    let layers_reveal =
        Rect::from_min_max(panel.min, pos2(panel.right(), panel.top() + layers_part.height() * layers_progress));
    let animation_tracks_part = if animation_progress > 0.001 {
        let top = if state.layers_open { split } else { panel.bottom() - panel.height() * animation_progress };
        Rect::from_min_max(pos2(panel.left(), top), panel.max)
    } else {
        empty
    };
    let properties_part = properties_panel;
    // the crop tool taken up (Settings › Info's Crop): its cards in the Properties panel
    let cropping = session.cropping();
    if cropping && !state.cropping {
        state.animation_tracks_open = false;
        state.properties_open = true;
    }
    state.cropping = cropping;
    canvas_input(ui, session, state, canvas, ppp, &covered);
    // a pointer held still takes the pipette up when its time comes
    crate::gestures::hold(ui, session);
    crate::camera::overlay(ui, session, canvas);
    crate::guides::overlay(ui, session, canvas);
    crate::transform::gizmo(ui, session, canvas);
    crate::paths::gizmo(ui, session, canvas);
    crate::bones::gizmo(ui, session, canvas);
    crate::mesh::gizmo(ui, session, canvas);
    crate::shape_edit::handles(ui, session, canvas);
    crate::crop::gizmo(ui, session, canvas);
    crate::text::keyboard(ui, session, state, canvas);
    crate::text::gizmo(ui, session, canvas, state.clipboard.is_some());
    crate::gestures::loupe(ui, session, canvas);
    crate::gestures::flip_wheel(ui, session, canvas);
    crate::gestures::tool_banner(ui, session);
    let t = state.now();
    crate::selection::overlay(ui, session, canvas, t);
    crate::selection::fill_flash(ui, session, canvas);
    keyboard(ui, session, state);
    let now = ui.input(|i| i.time);
    if let Some(n) = session.take_notice() {
        state.notice = Some((n, now));
    }

    if !state.fullscreen {
        let p = ui.painter().clone();
        let top = Rect::from_min_size(screen.min, vec2(screen.width(), chrome::TOP_BAR));
        p.rect_filled(top, 0, c(theme().background2));
        // the tool bar (left, or right when left-handed) and the other bar
        let bar_at = |x: f32| {
            Rect::from_min_max(
                pos2(screen.left() + x, top.bottom()),
                pos2(screen.left() + x + side, screen.bottom() - timeline_h),
            )
        };
        let left = bar_at(sides.tools_x);
        p.rect_filled(left, 0, c(theme().background2));
        let right = bar_at(sides.other_x);
        p.rect_filled(right, 0, c(theme().background2));
        top_bar(ui, session, state, top, &tools);
        // while a rig is selected the bone tools take the bar
        if !crate::bones::bar(ui, session, state, left) && !crate::mesh::bar(ui, session, state, left) {
            // none chosen while the tool is put down for an effect
            tool_bar(ui, session, state, left, (!tools.resting).then_some(tools.tool));
        }
        right_bar(ui, session, state, right, &tools);
        if layers_progress > 0.001 && layers_part.is_positive() {
            ui.scope_builder(egui::UiBuilder::new().max_rect(layers_part), |child| {
                child.set_clip_rect(
                    layers_part.intersect(layers_reveal).intersect(other_reveal).intersect(child.clip_rect()),
                );
                crate::layers::show(child, session, state, layers_part);
            });
        }
        if animation_progress > 0.001 && animation_tracks_part.is_positive() {
            ui.scope_builder(egui::UiBuilder::new().max_rect(animation_tracks_part), |child| {
                child.set_clip_rect(animation_tracks_part.intersect(other_reveal).intersect(child.clip_rect()));
                crate::animation_tracks::show(child, session, state, animation_tracks_part, &tl);
            });
        }
        if properties_progress > 0.001 && properties_part.is_positive() {
            ui.scope_builder(egui::UiBuilder::new().max_rect(properties_part), |child| {
                child.set_clip_rect(properties_reveal.intersect(child.clip_rect()));
                crate::properties::show(child, session, state, properties_part);
            });
        }
        let tl_rect = Rect::from_min_max(pos2(screen.left(), screen.bottom() - timeline_h), screen.max);
        timeline::show(ui, session, state, tl_rect, &tl);
    } else {
        let r = fullscreen_out.unwrap_or_else(|| {
            Rect::from_min_size(
                pos2(screen.right() - chrome::FULLSCREEN - chrome::FULLSCREEN_INSET,
                    screen.top() + chrome::FULLSCREEN_INSET),
                vec2(chrome::FULLSCREEN, chrome::FULLSCREEN),
            )
        });
        let response = ui.interact(r, ui.scope_id().with("fullscreen out"), Sense::click());
        ui.painter().rect_filled(r, 8, c(theme().background4).gamma_multiply(0.5));
        icons::draw(ui.painter(), r, Icon::Fullscreen, c(theme().foreground).gamma_multiply(0.5));
        if response.clicked() {
            state.fullscreen = false;
        }
    }
    // (not while Space shows the hand that pans)
    if !state.space.held() && !state.space.panning() {
        brush_cursor(ui, session);
    }
    if let Some(crumb) = crumb {
        crumb_show(ui, session, crumb);
    }
    if let Some(card) = &backup
        && let Some(n) = crate::backup::show(ui, session, card, screen.min)
    {
        state.backup_notice = Some((n.title, now, n.seconds));
    }
    notice(ui, state, canvas, now);
    popovers(ui, session, state, screen, &tl);
    if let Some((title, since, seconds)) = state.backup_notice.clone()
        && !crate::backup::notice(ui, screen, (&title, ""), since, seconds, now)
    {
        state.backup_notice = None;
    }
    // a save that failed (the autosave's thread, or one aside), told once; a leave's offers to
    // leave without saving
    if state.save_trouble.is_none() {
        state.save_trouble = session.save_trouble();
    }
    if let Some(t) = state.save_trouble.clone() {
        let mut buttons = vec![("OK", false)];
        if let Some(leave) = &t.leave {
            buttons.push((leave.as_str(), true));
        }
        if let Some(picked) = crate::projects::top_alert(ui, screen, &t.title, &t.message, &buttons) {
            state.save_trouble = None;
            if picked == 1 {
                session.leave_unsaved();
                state.to_projects = true;
            }
        }
    }
    if let Some(m) = state.log_trouble.clone()
        && crate::projects::top_alert(ui, screen, tooncraft_core::projects::SHARE_LOG, &m, &[("OK", false)]).is_some()
    {
        state.log_trouble = None;
    }
    // the plugins: a panel of theirs, safe mode's question, and what they handed the interface
    for shortcut in crate::plugins_ui::frame(ui, session, screen) {
        interface_shortcut(session, state, shortcut);
    }
    crate::guides_card::show(ui, session, screen);
    crate::help_pages::show(ui, screen, &mut state.help);
    state.transform_menu = crate::transform::menu(ui, session);
    state.text_menu = crate::text::menu(ui, session, state.clipboard.as_deref());
    // Perspective or Warp picked on a layer without a selection: edit its whole content?
    if let Some(ask) = session.scaling_prompt() {
        let buttons = [("Cancel", false), (ask.confirm.as_str(), true)];
        if let Some(i) = crate::projects::top_alert(ui, screen, &ask.title, &ask.message, &buttons) {
            session.answer_scaling_prompt(i == 1);
        }
    }
    // sound: the speakers, the Add Audio alert, the recording sheet
    crate::audio_ui::frame(ui, session, state, screen);
    crate::media::frame(ui, session, state, screen);
    // Warp mode picked on a layer without a selection or a Warp effect: add one?
    if let Some(ask) = session.warp_prompt() {
        use tooncraft_core::WarpAnswer;
        let mut buttons = vec![("Cancel", false), ("Add Effect", true)];
        if ask.edit_contents {
            buttons.push(("Edit Layer Contents", true));
        }
        if let Some(i) = crate::projects::top_alert(ui, screen, &ask.title, &ask.message, &buttons) {
            let answer = match i {
                1 => WarpAnswer::AddEffect,
                2 => WarpAnswer::EditLayerContents,
                _ => WarpAnswer::Cancel,
            };
            session.answer_warp_prompt(answer);
        }
    }
    // a property row's Migrate Legacy Keyframes: go ahead?
    if let Some(ask) = session.migrate_prompt() {
        let buttons = [("Cancel", false), (ask.confirm.as_str(), false)];
        if let Some(i) = crate::projects::top_alert(ui, screen, &ask.title, &ask.message, &buttons) {
            session.answer_migrate_prompt(i == 1);
        }
    }
    // the curves button with no keyframe to show
    if let Some(title) = session.curves_alert()
        && crate::projects::top_alert(ui, screen, &title, "", &[("OK", false)]).is_some()
    {
        session.dismiss_curves_alert();
    }
    // a drag refused by a locked group: unlock it?
    if let Some(ask) = session.locked_group_prompt() {
        let buttons = [("Cancel", false), (ask.confirm.as_str(), true)];
        if let Some(i) = crate::projects::top_alert(ui, screen, &ask.title, &ask.message, &buttons) {
            session.answer_locked_group_prompt(i == 1);
        }
    }
    let colour_open = state.popover == Some(Popover::Colour) || session.colour_panel_floating();
    if state.colour_was_open && !colour_open {
        session.colour_picker_closed();
        state.colour.closed();
        // opened from a marker's info: back to it
        if let Some(index) = state.markers.back_to_info.take()
            && state.popover.is_none()
        {
            state.markers.info = Some(index);
            state.popover = Some(Popover::MarkerInfo);
        }
    }
    state.colour_was_open = colour_open;
    crate::markers::closed(session, state);
}

/// The breadcrumb's place on the screen, its parts' layout and its names.
type Crumb = (Rect, tooncraft_core::chrome::CrumbLayout, tooncraft_core::SymbolPath);

fn crumb_rect(ui: &Ui, screen: Rect, path: tooncraft_core::SymbolPath) -> Crumb {
    let font = FontId::proportional(chrome::CRUMB_LABEL);
    let wide = |t: &str| ui.painter().layout_no_wrap(t.to_owned(), font.clone(), Color32::WHITE).size().x;
    let layout = chrome::crumb_layout(wide(&path.parent), wide(&path.current));
    let r = Rect::from_min_size(
        pos2(screen.left() + chrome::CRUMB_X, screen.top() + chrome::CRUMB_Y),
        vec2(layout.width, chrome::CRUMB_HEIGHT),
    );
    (r, layout, path)
}

/// The breadcrumb: the clip the open symbol was entered from, an arrow, the symbol's name; a
/// press on its left half goes back (dimming the name while held).
fn crumb_show(ui: &mut Ui, session: &Session, (r, layout, path): Crumb) {
    let p = ui.painter().clone();
    p.rect_filled(r, chrome::CRUMB_RADIUS, c(theme().background4).gamma_multiply(0.92));
    let back = Rect::from_min_max(r.min, pos2(r.left() + layout.arrow_x + chrome::CRUMB_ARROW / 2.0, r.bottom()));
    let response = ui.interact(back, ui.scope_id().with("symbol crumb"), Sense::click());
    let label = c(theme().foreground).gamma_multiply(0.7);
    let held = if response.is_pointer_button_down_on() { 0.5 } else { 1.0 };
    let font = FontId::proportional(chrome::CRUMB_LABEL);
    let name = |text: &str, x: f32, w: f32, colour: Color32| {
        let clip = Rect::from_min_size(pos2(r.left() + x, r.top()), vec2(w, r.height()));
        p.with_clip_rect(clip).text(pos2(clip.left(), r.center().y), Align2::LEFT_CENTER, text, font.clone(), colour);
    };
    name(&path.parent, chrome::CRUMB_SPACING, layout.parent_width, label.gamma_multiply(held));
    // the triangle fills about a third of its icon's box
    let arrow = Rect::from_center_size(
        pos2(r.left() + layout.arrow_x + chrome::CRUMB_ARROW / 2.0, r.center().y),
        vec2(3.0 * chrome::CRUMB_ARROW, 3.0 * chrome::CRUMB_ARROW),
    );
    icons::draw_on(&p, arrow, Icon::DisclosureClosed, label, c(theme().background4));
    name(&path.current, layout.current_x, layout.current_width, label);
    if response.clicked() {
        session.leave_symbol();
    }
}

/// The notice over the top of the canvas, fading out over its time.
/// The brush's outline over the canvas (Cursor Enabled while drawing, Cursor Hover Preview while
/// a pen hovers): the stamp's outline in black, as the core places it.
fn brush_cursor(ui: &Ui, session: &Session) {
    let Some(b) = session.brush_cursor() else { return };
    let colour = Color32::from_black_alpha((b.opacity.clamp(0.0, 1.0) * 255.0) as u8);
    let stroke = egui::Stroke::new(b.line, colour);
    if b.outline.is_empty() {
        // a round tip: its ellipse
        let (c0, s0) = (b.angle.cos(), b.angle.sin());
        let points: Vec<Pos2> = (0..48)
            .map(|i| {
                let a = i as f32 / 48.0 * std::f32::consts::TAU;
                let (x, y) = (a.cos() * b.width / 2.0, a.sin() * b.height / 2.0);
                pos2(b.x + x * c0 - y * s0, b.y + x * s0 + y * c0)
            })
            .collect();
        ui.painter().add(egui::Shape::closed_line(points, stroke));
    } else {
        // any other tip: the loops round its picture, as the core lays them
        for lp in &b.outline {
            let points: Vec<Pos2> = lp.iter().map(|p| pos2(p.x, p.y)).collect();
            ui.painter().add(egui::Shape::closed_line(points, stroke));
        }
    }
    ui.ctx().request_repaint();
}

fn notice(ui: &Ui, state: &mut UiState, canvas: Rect, now: f64) {
    let Some((n, since)) = &state.notice else { return };
    let elapsed = (now - since) as f32;
    if elapsed >= n.hold_seconds + n.fade_seconds {
        state.notice = None;
        return;
    }
    ui.ctx().request_repaint();
    let fade = chrome::notice_alpha(elapsed, n.fade_seconds);
    let p = ui.painter();
    let font = FontId::proportional(chrome::NOTICE_TEXT);
    let width = p.layout_no_wrap(n.text.clone(), font.clone(), Color32::WHITE).size().x + 2.0 * chrome::NOTICE_PADDING;
    let r = Rect::from_center_size(
        pos2(canvas.center().x, canvas.top() + chrome::NOTICE_Y),
        vec2(width, chrome::NOTICE_HEIGHT),
    );
    p.rect_filled(r, chrome::NOTICE_RADIUS, c(theme().background0).gamma_multiply(fade));
    p.text(r.center(), Align2::CENTER_CENTER, &n.text, font, c(theme().foreground).gamma_multiply(fade));
}

fn top_bar(ui: &mut Ui, session: &Session, state: &mut UiState, bar: Rect, tools: &tooncraft_core::ToolState) {
    let wide = bar.width() > chrome::WIDE_SCREEN;
    if wide {
        // the core's words, each centred in its measured frame
        for word in chrome::wide_bar_words() {
            let id = word.label.to_lowercase();
            let id = id.as_str();
            let r = Rect::from_min_size(pos2(bar.left() + word.x, bar.top()), vec2(word.width, chrome::TOP_BAR));
            let response = ui.interact(r, ui.scope_id().with(id), Sense::click());
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                &word.label,
                FontId::proportional(16.0),
                c(theme().icon),
            );
            if id == "actions" {
                state.menu_anchor = pos2(r.center().x, bar.bottom());
            }
            if response.clicked() && id == "actions" {
                state.popover = toggle(state.popover, Popover::Menu);
            }
            if response.clicked() && id == "projects" {
                state.popover = None;
                state.to_projects = true;
            }
            if response.clicked() && id == "library" {
                toggle_library(session, state);
            }
        }
    } else {
        let r = Rect::from_min_size(bar.min, vec2(chrome::BUTTON, chrome::BUTTON));
        state.menu_anchor = pos2(r.center().x, bar.bottom());
        if icon_button(ui, r, Icon::Burger, false, true, "burger").clicked() {
            state.popover = toggle(state.popover, Popover::Menu);
        }
    }
    // fullscreen at the right
    let full = Rect::from_min_size(
        pos2(bar.right() - chrome::FULLSCREEN - chrome::FULLSCREEN_INSET, bar.top() + chrome::FULLSCREEN_INSET),
        vec2(chrome::FULLSCREEN, chrome::FULLSCREEN),
    );
    let response = ui.interact(full, ui.scope_id().with("fullscreen"), Sense::click());
    icons::draw(ui.painter(), full, Icon::Fullscreen, c(theme().foreground).gamma_multiply(0.2));
    if response.clicked() {
        state.fullscreen = true;
        state.popover = None;
    }
    // no tool in hand (put down for an effect): no options
    if tools.resting {
        return;
    }
    if tools.tool == Tool::Pointer {
        crate::transform::options(ui, session, state, bar);
        return;
    }
    if tools.tool == Tool::Selection {
        crate::selection::options(ui, session, state, bar);
        return;
    }
    if tools.tool == Tool::Path {
        crate::paths::options(ui, session, state, bar);
        return;
    }
    if !has_options(tools.tool) {
        return;
    }
    let fill = tools.tool == Tool::Fill;
    let (size, strength) = option_rects(bar, tools.tool);
    let names = if fill { ["Threshold", "More"] } else { ["Size", "Strength"] };
    // the smudge tool's Liquify button before them, on a pixel layer
    let liquify = if tools.tool == Tool::Smudge { crate::liquify::button_rect(session, bar) } else { None };
    // the brush's or eraser's Edit Shape button there, after a stroke Shape Assist made a shape of
    let edit_shape = if matches!(tools.tool, Tool::Brush | Tool::Eraser) {
        crate::shape_edit::button_rect(session, bar)
    } else {
        None
    };
    let first_left = liquify.or(edit_shape).map_or(size.left(), |r| r.left());
    // with their labels, the options drop into a tab under the bar
    let (size, strength) = if state.labels {
        let tab = labels_tab(bar, first_left);
        ui.painter().rect_filled(tab, CornerRadius { nw: 0, ne: 0, sw: 18, se: 0 }, c(theme().background2));
        fillet(ui.painter(), pos2(tab.left(), bar.bottom()), 10.0, c(theme().background2));
        let drop = vec2(0.0, chrome::LABELS_SLIDER_DROP);
        let looks = chrome::bar_looks(bar.width());
        let font = if looks.label_semibold { semibold(looks.label_size) } else { medium(looks.label_size) };
        for (r, text) in [(size, names[0]), (strength, names[1])] {
            let at = pos2(r.center().x, bar.top() + chrome::LABELS_TEXT_Y);
            ui.painter().text(at, Align2::CENTER_CENTER, text, font.clone(), c(theme().foreground));
        }
        (size.translate(drop), strength.translate(drop))
    } else {
        (size, strength)
    };
    if fill {
        if let Some(v) = slider(ui, size, tools.threshold, "threshold").value {
            session.set_fill_threshold(v);
        }
        // More: the fill settings
        let response = ui.interact(strength, ui.scope_id().with("fill more"), Sense::click());
        icons::draw(
            ui.painter(),
            Rect::from_center_size(strength.center(), vec2(50.0, 50.0)),
            Icon::More,
            c(theme().foreground),
        );
        if response.clicked() {
            state.popover = toggle(state.popover, Popover::Settings);
            state.settings.open(tooncraft_core::SettingsTab::Tools, true);
        }
    } else {
        // each opens its preview while held (kept after a tap on the knob)
        let s = slider(ui, size, tools.size, "size");
        if let Some(v) = s.value {
            session.set_brush_size(v);
        }
        crate::slider_preview::follow(session, state, s.pressed, s.lifted, false, size);
        let s = slider(ui, strength, tools.strength, "strength");
        if let Some(v) = s.value {
            session.set_brush_strength(v);
        }
        crate::slider_preview::follow(session, state, s.pressed, s.lifted, true, strength);
        if let Some(r) = liquify {
            let (r, label) = if state.labels {
                (r.translate(vec2(0.0, chrome::LABELS_SLIDER_DROP)), Some(bar.top() + chrome::LABELS_TEXT_Y))
            } else {
                (r, None)
            };
            crate::liquify::button(ui, session, state, r, label);
        }
        if let Some(r) = edit_shape {
            let r = if state.labels { r.translate(vec2(0.0, chrome::LABELS_SLIDER_DROP)) } else { r };
            crate::shape_edit::button(ui, session, r);
        }
    }
    let arrow = Rect::from_center_size(
        pos2(first_left - chrome::bar_looks(bar.width()).arrow_before, bar.center().y),
        vec2(25.0, 38.0),
    );
    let response = ui.interact(arrow, ui.scope_id().with("labels"), Sense::click());
    let p = ui.painter();
    if state.labels {
        // pointing down
        let m = arrow.center();
        p.add(egui::Shape::convex_polygon(
            vec![m + vec2(-5.5, -2.5), m + vec2(5.5, -2.5), m + vec2(0.0, 5.0)],
            c(theme().icon),
            Stroke::NONE,
        ));
    } else {
        icons::draw(p, Rect::from_center_size(arrow.center(), vec2(50.0, 50.0)), Icon::Disclosure, c(theme().icon));
    }
    if response.clicked() {
        state.labels = !state.labels;
    }
}

/// Whether `tool` shows options in the top bar.
fn has_options(tool: Tool) -> bool {
    tool.has_brush() || tool == Tool::Fill
}

/// The places of the tool's two options on the top bar, right-aligned before the fullscreen
/// button: the size and strength sliders, or the fill tool's Threshold slider and More.
pub(crate) fn option_rects(bar: Rect, tool: Tool) -> (Rect, Rect) {
    let looks = chrome::bar_looks(bar.width());
    let w = looks.slider_width;
    let right = bar.right() - chrome::FULLSCREEN - chrome::FULLSCREEN_INSET - 23.0;
    if tool == Tool::Fill {
        let more = Rect::from_min_max(pos2(right - looks.more_width, bar.top()), pos2(right, bar.bottom()));
        let threshold_right = more.left() - looks.more_gap;
        let threshold = Rect::from_min_max(pos2(threshold_right - w, bar.top()), pos2(threshold_right, bar.bottom()));
        return (threshold, more);
    }
    let strength = Rect::from_min_max(pos2(right - w, bar.top()), pos2(right, bar.bottom()));
    (strength.translate(vec2(-(w + looks.slider_gap), 0.0)), strength)
}

/// The tab the options (the first at `first_left`) and their labels drop into: from before the
/// arrow to the right bar, a bar deeper.
fn labels_tab(bar: Rect, first_left: f32) -> Rect {
    Rect::from_min_max(
        pos2(first_left - chrome::bar_looks(bar.width()).tab_before, bar.top()),
        pos2(bar.right() - chrome::SIDE_BAR, bar.bottom() + chrome::LABELS_TAB),
    )
}

/// A concave corner of `radius` joining the bar's underside to a tab hanging from it at `corner`.
fn fillet(p: &egui::Painter, corner: Pos2, radius: f32, colour: Color32) {
    let centre = corner + vec2(-radius, radius);
    let arc: Vec<Pos2> = (0..=8)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_2 * i as f32 / 8.0;
            centre + vec2(a.cos(), a.sin()) * radius
        })
        .collect();
    for pair in arc.windows(2) {
        if let [a, b] = pair {
            p.add(egui::Shape::convex_polygon(vec![corner, *a, *b], colour, Stroke::NONE));
        }
    }
}

/// What a top bar slider did this frame: the value to set (while held, or as let go), whether a
/// press took it, and how it was let go.
#[derive(Default)]
struct BarSlide {
    value: Option<f32>,
    pressed: bool,
    lifted: Option<tooncraft_core::chrome::slider::BarSliderLift>,
}

/// The top bar's slider: a 4-unit track, filled left of a 30-unit thumb. A press on the knob holds
/// it where taken, elsewhere it jumps there; up or down from the track it moves finer, and let go
/// the lift's last moment is dropped (the core's grip).
fn slider(ui: &mut Ui, rect: Rect, value: f32, id: &str) -> BarSlide {
    use tooncraft_core::chrome::slider::{
        SliderGrip, bar_slider_follow, bar_slider_grip, bar_slider_knob_x, bar_slider_lift,
    };
    let id = ui.scope_id().with(id);
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let y = rect.center().y;
    let now = ui.input(|i| i.time);
    let at = ui.input(|i| i.pointer.interact_pos()).or(response.interact_pointer_pos());
    let down = response.is_pointer_button_down_on();
    let key = id.with("grip");
    let mut grip: Option<(SliderGrip, Pos2)> = ui.ctx().memory_mut(|m| m.data.get_temp(key));
    let mut out = BarSlide::default();
    if down && grip.is_none() {
        let origin = ui.input(|i| i.pointer.press_origin()).or(at);
        if let Some(o) = origin {
            // (a desktop's point is larger than the measured screen's: the knob's reach as measured)
            let g = bar_slider_grip(rect.width(), value, o.x - rect.left(), o.y - y, now, 1.0);
            out.value = Some(g.t);
            out.pressed = true;
            grip = Some((g, o));
        }
    }
    if let Some((g, last)) = grip.as_mut() {
        if down {
            if let Some(q) = at.filter(|q| q != last) {
                *g = bar_slider_follow(g.clone(), rect.width(), q.x - rect.left(), q.y - y, now);
                *last = q;
                out.value = Some(g.t);
            }
        } else {
            // let go (a mouse or a pen: a pen's moment dropped)
            let lift = bar_slider_lift(g.clone(), now, true);
            out.value = Some(lift.value);
            out.lifted = Some(lift);
        }
    }
    ui.ctx().memory_mut(|m| match grip.filter(|_| down) {
        Some(g) => {
            m.data.insert_temp(key, g);
        }
        None => m.data.remove::<(SliderGrip, Pos2)>(key),
    });
    let v = out.value.unwrap_or(value).clamp(0.0, 1.0);
    let half = chrome::SLIDER_THUMB / 2.0;
    let p = ui.painter();
    let track = Rect::from_min_max(pos2(rect.left(), y - 2.0), pos2(rect.right(), y + 2.0));
    p.rect_filled(track, 2, c(theme().slider_track));
    let tx = rect.left() + bar_slider_knob_x(rect.width(), v);
    p.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, c(theme().slider_fill));
    p.circle_filled(pos2(tx, y + 1.0), half, Color32::from_black_alpha(40));
    p.circle_filled(pos2(tx, y), half, c(theme().slider_fill));
    out
}

fn tool_bar(ui: &mut Ui, session: &Session, state: &mut UiState, bar: Rect, current: Option<Tool>) {
    // Properties lives on the tool side, directly above the first (Transform/Pointer) tool.
    let properties = Rect::from_min_size(bar.min, vec2(chrome::BUTTON, chrome::BUTTON));
    if icon_button(ui, properties, Icon::Properties, state.properties_open, true, "properties launcher").clicked() {
        state.properties_open = !state.properties_open;
    }
    for (i, (tool, icon)) in TOOL_ICONS.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(bar.left(), bar.top() + (i as f32 + 1.0) * chrome::BUTTON),
            vec2(chrome::BUTTON, chrome::BUTTON),
        );
        if icon_button(ui, r, *icon, current == Some(*tool), true, &format!("tool {i}")).clicked() {
            // a second tap on a brush tool opens the brush library, on the path tool Add Shape
            let again = session.tap_tool(*tool);
            if again && *tool == Tool::Smudge && session.liquify_active() {
                state.popover = toggle(state.popover, Popover::Liquify);
                state.popover_anchor = r.center();
                state.liquify_scroll = 0.0;
            } else if again && tool.has_brush() {
                if state.popover == Some(Popover::Brushes) {
                    state.popover = None;
                } else {
                    session.open_brush_library();
                    state.popover = Some(Popover::Brushes);
                    state.popover_anchor = r.center();
                }
            } else if again && *tool == Tool::Path {
                state.popover = toggle(state.popover, Popover::AddShape);
                state.popover_anchor = r.center();
            } else if matches!(state.popover, Some(Popover::Brushes | Popover::AddShape | Popover::Liquify)) {
                state.popover = None;
            }
        }
    }
}

fn right_bar(ui: &mut Ui, session: &Session, state: &mut UiState, bar: Rect, tools: &tooncraft_core::ToolState) {
    let button = |i: f32| {
        Rect::from_min_size(pos2(bar.left(), bar.top() + i * chrome::BUTTON), vec2(chrome::BUTTON, chrome::BUTTON))
    };
    let colour = button(0.0);
    let response = ui.interact(colour, ui.scope_id().with("colour"), Sense::click());
    // a path layer's gradient: its colours evenly spaced across the disc
    let stops = session.well_gradient(true);
    if stops.is_empty() {
        icons::colour_disc(ui.painter(), colour.center(), c(tools.colour));
    } else {
        crate::gradient::well(ui.painter(), colour.center(), 15.0, &stops, false);
        ui.painter().circle_stroke(colour.center(), 15.0, Stroke::new(1.0, Color32::from_rgb(0x70, 0x70, 0x70)));
    }
    state.colour_anchor = colour.center();
    if response.clicked() {
        // a second tap closes the picker, floating or not
        if session.colour_panel_floating() {
            session.close_colour_panel();
        } else {
            state.popover = if state.popover == Some(Popover::Colour) { None } else { Some(Popover::Colour) };
        }
        state.popover_anchor = colour.center();
    }
    let mut order = state.panel_launcher_order.clone();
    if order.len() != 2 || !order.contains(&0) || !order.contains(&2) {
        order = vec![0, 2];
        state.panel_launcher_order = order.clone();
    }
    for slot in 0..2 {
        let kind = order.get(slot).copied().unwrap_or(0);
        let rect = button(slot as f32 + 1.0);
        let response = if kind == 0 {
            drawing_layers_button(ui, rect, state.layers_open, "layers launcher")
        } else {
            animation_tracks_button(ui, rect, state.animation_tracks_open, "animation tracks launcher")
        };
        if response.clicked() && !response.dragged() {
            if kind == 0 {
                state.layers_open = !state.layers_open;
            } else {
                state.animation_tracks_open = !state.animation_tracks_open;
            }
        }
        if response.drag_started() {
            state.panel_launcher_drag = Some(kind);
        }
        if state.panel_launcher_drag == Some(kind) {
            if response.dragged()
                && let Some(pointer) = response.interact_pointer_pos()
                && pointer.y >= bar.top() + chrome::BUTTON
                && pointer.y < bar.top() + 3.0 * chrome::BUTTON
            {
                let target = (((pointer.y - bar.top()) / chrome::BUTTON).floor() as isize - 1).clamp(0, 1) as usize;
                if let Some(from) = order.iter().position(|&item| item == kind)
                    && from != target
                {
                    let moved = order.remove(from);
                    order.insert(target, moved);
                    state.panel_launcher_order = order.clone();
                }
            }
            if !ui.input(|input| input.pointer.primary_down()) {
                state.panel_launcher_drag = None;
            }
        }
    }
    // the trash: the effect selected in the open Properties panel, else the drawing
    let shown = state.properties_open.then_some(state.properties_tab == 1);
    let trash = session.trash_shown(shown);
    if trash && icon_button(ui, button(3.0), Icon::Trash, false, true, "delete").clicked() {
        session.trash(shown);
    }
    // with a selection, the button letting it go, below the trash
    let slot = if trash { 4.0 } else { 3.0 };
    if session.has_selection()
        && icon_button(ui, button(slot), Icon::ClearSelection, false, true, "clear selection").clicked()
    {
        session.clear_selection();
    }
    let undo = Rect::from_min_size(pos2(bar.left(), bar.top() + chrome::UNDO_Y), vec2(chrome::BUTTON, chrome::BUTTON));
    let redo = Rect::from_min_size(pos2(bar.left(), bar.top() + chrome::REDO_Y), vec2(chrome::BUTTON, chrome::BUTTON));
    if icon_button(ui, undo, Icon::Undo, false, tools.can_undo, "undo").clicked() {
        session.undo();
    }
    if icon_button(ui, redo, Icon::Redo, false, tools.can_redo, "redo").clicked() {
        session.redo();
    }
}

fn toggle(open: Option<Popover>, which: Popover) -> Option<Popover> {
    if open == Some(which) { None } else { Some(which) }
}

/// Draws a popover's card: fill, a thin edge, corners 14.
pub fn popover_card(p: &egui::Painter, rect: Rect) {
    p.rect_filled(rect.expand(0.0), CornerRadius::same(14), c(theme().background3));
    p.rect_stroke(rect, CornerRadius::same(14), Stroke::new(1.0, c(theme().popover_border)), StrokeKind::Inside);
}

/// A popover's arrow on its card's side toward its source: its tip at `tip`, its base `half` each
/// way of it on the card's left side, or its right side when it points right (the card left of the
/// source). Its three corners.
pub fn side_arrow_points(card: Rect, tip: Pos2, half: f32, points_right: bool) -> [Pos2; 3] {
    let x = if points_right { card.right() - 1.0 } else { card.left() + 1.0 };
    [pos2(x, tip.y - half), tip, pos2(x, tip.y + half)]
}

/// Paints the arrow of [`side_arrow_points`]; returns its three corners.
pub fn side_arrow(p: &egui::Painter, card: Rect, tip: Pos2, half: f32, points_right: bool) -> [Pos2; 3] {
    let out = if points_right { 0.5 } else { -0.5 };
    let [a0, tip, a1] = side_arrow_points(card, tip, half, points_right);
    p.add(egui::Shape::convex_polygon(vec![a0, tip, a1], c(theme().background3), Stroke::NONE));
    let edge = Stroke::new(1.0, c(theme().popover_border));
    p.line_segment([a0 + egui::vec2(out, 0.0), tip], edge);
    p.line_segment([tip, a1 + egui::vec2(out, 0.0)], edge);
    [a0, tip, a1]
}

fn popovers(ui: &mut Ui, session: &Session, state: &mut UiState, screen: Rect, tl: &tooncraft_core::TimelineInfo) {
    // the gradient's canvas gizmo shows while the colour popover is open (or floats)
    let floating = session.colour_panel_floating();
    session.set_colour_picker_open(state.popover == Some(Popover::Colour) || floating);
    // the colour picker floating as a panel: drawn whatever else is open, the canvas round it free
    if floating {
        if state.popover == Some(Popover::Colour) {
            state.popover = None;
        }
        if let Some(f) = session.colour_panel_frame(screen.width(), screen.height()) {
            let shown = crate::colour::show(ui, session, &mut state.colour, crate::colour::Place::Floating(f));
            state.colour_panel = match shown {
                crate::colour::Shown::Open(r) => Some(r),
                crate::colour::Shown::Closed => {
                    session.close_colour_panel();
                    None
                }
            };
        }
    } else {
        state.colour_panel = None;
    }
    // the Liquify popover's pushed Filter list goes with the popover (it opens on its rows again)
    if state.popover != Some(Popover::Liquify)
        && state.choice_page.is_some_and(|(_, _, c)| c == tooncraft_core::editor::EffectControl::LiquifyFilter)
    {
        state.choice_page = None;
    }
    let Some(which) = state.popover else {
        state.popover_card = None;
        return;
    };
    // its card takes the presses and drags none of its own controls do: they reach nothing drawn
    // before it (the timeline's buttons and bars, the canvas, the panels). Its controls come after
    // and stay over it. (A preview shown only while its slider is held takes none.)
    let held_preview = which == Popover::SliderPreview && !state.slider_preview.as_ref().is_some_and(|p| p.kept);
    if !held_preview
        && let Some((shown, card)) = state.popover_card
        && shown == which
    {
        ui.interact(card, ui.scope_id().with("popover ground"), Sense::click_and_drag());
    }
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("popover"));
    let p = ui.ctx().layer_painter(layer);
    let rect = match which {
        Popover::Menu => {
            // the core's rows and card: hung by its arrow under the burger (or, wide, Actions)
            let mut picked = None;
            let wide = screen.width() > chrome::WIDE_SCREEN;
            // the plugins' rows after the app's own, a group of their own
            let own = tooncraft_core::chrome::editor_menu(wide).len();
            let extra = crate::plugins_ui::menu_rows(session);
            let rows = tooncraft_core::chrome::editor_menu_with(wide, extra.clone());
            let tip = state.menu_anchor;
            let b = tooncraft_core::chrome::editor_menu_card_with(
                tip.x - screen.left(),
                tip.y - screen.top(),
                screen.width(),
                wide,
                extra.len() as u32,
            );
            let r = Rect::from_min_size(screen.min + vec2(b.x, b.y), vec2(b.width, b.height));
            popover_card(&p, r);
            let half = chrome::EDITOR_MENU_ARROW_HALF;
            let arrow = [pos2(tip.x - half, r.top() + 0.5), tip, pos2(tip.x + half, r.top() + 0.5)];
            p.add(egui::Shape::convex_polygon(arrow.to_vec(), c(theme().background3), Stroke::NONE));
            let edge = Stroke::new(1.0, c(theme().popover_border));
            p.line_segment([arrow[0], arrow[1]], edge);
            p.line_segment([arrow[1], arrow[2]], edge);
            let mut y = r.top() + chrome::MENU_PAD;
            // the guides' and the ruler's rows say what a tap does now (the core's words)
            let words = session.guide_menu();
            for (i, row) in rows.iter().enumerate() {
                let shown = match row.label.as_str() {
                    "Enable Guides" => words.guides.as_str(),
                    "Enable Ruler" => words.ruler.as_str(),
                    other => other,
                };
                if i > 0 && rows.get(i - 1).is_some_and(|before| before.group != row.group) {
                    p.line_segment(
                        [pos2(r.left(), y + chrome::MENU_GAP), pos2(r.right(), y + chrome::MENU_GAP)],
                        Stroke::new(1.0, c(theme().separator)),
                    );
                    y += 2.0 * chrome::MENU_GAP + 1.0;
                }
                let line = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), chrome::MENU_ROW));
                let icon = Rect::from_center_size(
                    pos2(r.left() + chrome::EDITOR_MENU_ICON_X, line.center().y),
                    vec2(row.icon_box, row.icon_box),
                );
                crate::icons::draw_on(&p, icon, row.icon, c(theme().menu_label), c(theme().background3));
                p.text(
                    pos2(r.left() + chrome::EDITOR_MENU_LABEL_X, line.center().y),
                    Align2::LEFT_CENTER,
                    shown,
                    FontId::proportional(chrome::EDITOR_MENU_LABEL),
                    c(theme().menu_label),
                );
                let area = egui::Area::new(ui.scope_id().with(("menu row", i)))
                    .constrain(false)
                    .order(egui::Order::Foreground)
                    .fixed_pos(line.min);
                if area.show(ui.ctx(), |ui| ui.allocate_rect(line, Sense::click()).clicked()).inner {
                    match i.checked_sub(own) {
                        Some(at) => {
                            crate::plugins_ui::menu_pick(session, at);
                            state.popover = None;
                        }
                        None => picked = Some(row.label.clone()),
                    }
                }
                y += chrome::MENU_ROW;
            }
            state.menu_pick = picked;
            r.union(Rect::from_points(&arrow))
        }
        Popover::Library => {
            if !crate::clip_library::sheet(ui, session, &mut state.clip_library, screen) {
                state.popover = None;
                // the Library's Export: the page on what it asked for
                if session.open_library_export() {
                    state.export.opened();
                }
                return;
            }
            screen
        }
        Popover::Onion => crate::popovers::onion(ui, session, state.popover_anchor),
        Popover::Settings => match crate::settings::sheet(ui, session, &mut state.settings, screen) {
            Some(r) => r,
            None => {
                state.popover = None;
                return;
            }
        },
        Popover::Liquify => {
            let anchor = state.popover_anchor;
            crate::liquify::popover(ui, session, state, anchor, screen)
        }
        Popover::Brushes => {
            let (r, edit) = crate::brushes::library(ui, session, &mut state.brushes, state.popover_anchor, screen);
            if edit {
                state.popover = None;
                return;
            }
            r
        }
        Popover::PathMode => match crate::paths::mode_list(ui, session, state.popover_anchor) {
            (_, true) => {
                state.popover = None;
                return;
            }
            (r, false) => r,
        },
        Popover::AddShape => {
            let (r, picked) =
                crate::paths::add_shape(ui, session, &mut state.shape_pictures, state.popover_anchor, screen);
            if picked {
                state.popover = None;
                return;
            }
            r
        }
        Popover::AddRowMenu => {
            let groups: Vec<Vec<_>> = session
                .row_add_menu()
                .into_iter()
                .map(|g| g.into_iter().map(|item| (item, tooncraft_core::row_add_label(item))).collect())
                .collect();
            let (picked, r) = crate::popovers::menu_above(ui, "add row menu", state.popover_anchor, 230.0, &groups);
            if let Some(item) = picked {
                state.popover = None;
                // Audio asks how: the Add Audio alert; Video, Image and Image Sequence pick files
                if item == tooncraft_core::RowAddItem::Audio {
                    state.sound.add_alert = true;
                } else if !crate::media::add(session, state, item) {
                    session.row_add(item);
                }
                return;
            }
            r
        }
        Popover::AddAnimationRowMenu => {
            let groups: Vec<Vec<_>> = session
                .row_add_menu()
                .into_iter()
                .map(|g| g.into_iter().map(|item| (item, tooncraft_core::row_add_label(item))).collect())
                .collect();
            let source = state
                .panel_popover_source
                .unwrap_or_else(|| Rect::from_min_size(state.popover_anchor, vec2(chrome::BUTTON, chrome::BUTTON)));
            let (picked, r) = crate::popovers::panel_menu(
                ui,
                "animation add row menu",
                chrome::PanelMenuKind::Add,
                source,
                &groups,
                session.appearance().left_handed,
                |_| None,
            );
            if let Some(item) = picked {
                state.popover = None;
                state.panel_popover_source = None;
                if item == tooncraft_core::RowAddItem::Audio {
                    state.sound.add_alert = true;
                } else if !crate::media::add(session, state, item) {
                    session.row_add(item);
                }
                return;
            }
            r
        }
        Popover::AnimationRowMenu => {
            let row = tl.rows.iter().find(|r| r.index as usize == state.menu_row);
            let app = session.row_menu(state.menu_row as u32);
            let (groups, extra) =
                crate::plugins_ui::with_plugin_rows(session, app, tooncraft_core::row_action_label, PluginPlace::Row);
            let source = state.panel_popover_source.unwrap_or_else(|| {
                Rect::from_min_size(state.popover_anchor, vec2(chrome::PANEL_WIDTH, chrome::TIMELINE_ROW))
            });
            let pick_icon = crate::plugins_ui::pick_icon(tooncraft_core::row_action_icon);
            let icon = |pick| Some(pick_icon(pick));
            let (picked, r) = crate::popovers::panel_menu(
                ui,
                "animation row menu",
                chrome::PanelMenuKind::Layer,
                source,
                &groups,
                session.appearance().left_handed,
                icon,
            );
            if let Some(crate::plugins_ui::Pick::Plugin(at)) = picked {
                state.popover = None;
                state.panel_popover_source = None;
                crate::plugins_ui::run_pick(session, &extra, at);
                return;
            }
            if let Some(crate::plugins_ui::Pick::App(action)) = picked {
                state.popover = None;
                state.panel_popover_source = None;
                if action == tooncraft_core::RowAction::Rename {
                    let paper = (state.menu_row == tl.paper_index as usize).then(|| tl.paper_name.clone());
                    state.renaming_row = row.map(|r| r.name.clone()).or(paper).map(|name| (state.menu_row, name));
                } else {
                    session.row_action(state.menu_row as u32, action);
                }
                return;
            }
            r
        }
        Popover::RowMenu => {
            let row = tl.rows.iter().find(|r| r.index as usize == state.menu_row);
            let app = session.row_menu(state.menu_row as u32);
            let (groups, extra) =
                crate::plugins_ui::with_plugin_rows(session, app, tooncraft_core::row_action_label, PluginPlace::Row);
            // right of the row's header (the anchor is its top middle)
            let header = Rect::from_min_size(
                state.popover_anchor - vec2(tooncraft_core::chrome::LAYER_COLUMN / 2.0, 0.0),
                vec2(tooncraft_core::chrome::LAYER_COLUMN, tooncraft_core::chrome::TIMELINE_ROW),
            );
            let kind = tooncraft_core::chrome::TimelineMenuKind::Row;
            let pick_icon = crate::plugins_ui::pick_icon(tooncraft_core::row_action_icon);
            let icon = |pick| Some(pick_icon(pick));
            let (picked, r) = crate::popovers::timeline_menu(ui, "row menu", kind, header, 230.0, &groups, icon);
            if let Some(crate::plugins_ui::Pick::Plugin(at)) = picked {
                state.popover = None;
                crate::plugins_ui::run_pick(session, &extra, at);
                return;
            }
            if let Some(crate::plugins_ui::Pick::App(action)) = picked {
                state.popover = None;
                if action == tooncraft_core::RowAction::Rename {
                    // a row's name, or the paper's at its place after the last row
                    let paper = (state.menu_row == tl.paper_index as usize).then(|| tl.paper_name.clone());
                    state.renaming_row = row.map(|r| r.name.clone()).or(paper).map(|name| (state.menu_row, name));
                } else {
                    session.row_action(state.menu_row as u32, action);
                }
                return;
            }
            r
        }
        Popover::KeyRowMenu => {
            let groups: Vec<Vec<_>> = session
                .key_row_menu()
                .into_iter()
                .map(|g| g.into_iter().map(|a| (a, tooncraft_core::key_row_action_label(a))).collect())
                .collect();
            if groups.is_empty() {
                state.popover = None;
                return;
            }
            let (picked, r) = crate::popovers::menu_above(ui, "key row menu", state.popover_anchor, 250.0, &groups);
            if let Some(action) = picked {
                state.popover = None;
                session.key_row_action(action);
                return;
            }
            r
        }
        Popover::KeyMenu => {
            let groups: Vec<Vec<_>> = session
                .key_menu()
                .into_iter()
                .map(|g| g.into_iter().map(|a| (a, tooncraft_core::key_menu_action_label(a))).collect())
                .collect();
            if groups.is_empty() {
                state.popover = None;
                return;
            }
            let (picked, r) = crate::popovers::menu_above(ui, "key menu", state.popover_anchor, 230.0, &groups);
            if let Some(action) = picked {
                state.popover = None;
                session.key_menu_action(action);
                return;
            }
            r
        }
        Popover::DrawingMenu => {
            let app = session.drawing_menu();
            let (groups, extra) = crate::plugins_ui::with_plugin_rows(
                session,
                app,
                tooncraft_core::drawing_action_label,
                PluginPlace::Drawing,
            );
            let (picked, r) = crate::popovers::menu_above(ui, "drawing menu", state.popover_anchor, 230.0, &groups);
            match picked {
                Some(crate::plugins_ui::Pick::App(action)) => {
                    state.popover = None;
                    session.drawing_action(action);
                    return;
                }
                Some(crate::plugins_ui::Pick::Plugin(at)) => {
                    state.popover = None;
                    crate::plugins_ui::run_pick(session, &extra, at);
                    return;
                }
                None => {}
            }
            r
        }
        Popover::ScalingMode => match crate::transform::scaling_list(ui, session, state.popover_anchor) {
            (_, true) => {
                state.popover = None;
                return;
            }
            (r, false) => r,
        },
        Popover::SelectionMode => match crate::selection::mode_list(ui, session, state.popover_anchor) {
            (_, true) => {
                state.popover = None;
                return;
            }
            (r, false) => r,
        },
        Popover::SelectionMore => match crate::selection::more_menu(ui, session, state.popover_anchor) {
            crate::selection::MoreOutcome::Open(r) => r,
            crate::selection::MoreOutcome::Done => {
                state.popover = None;
                return;
            }
            crate::selection::MoreOutcome::SoftEdge => {
                state.popover = Some(Popover::SoftEdge);
                return;
            }
        },
        Popover::SliderPreview => match crate::slider_preview::popover(ui, session, state, screen) {
            Some(r) => r,
            None => {
                state.popover = None;
                return;
            }
        },
        Popover::SoftEdge => {
            let bar = Rect::from_min_size(screen.min, vec2(screen.width(), chrome::TOP_BAR));
            match crate::selection::soft_edge(ui, session, bar) {
                Some(r) => r,
                None => {
                    state.popover = None;
                    return;
                }
            }
        }
        Popover::ResizingFilter => match crate::transform::filter_list(ui, session, state.popover_anchor) {
            (_, true) => {
                state.popover = None;
                return;
            }
            (r, false) => r,
        },
        Popover::Easing => match crate::easing::show(ui, session, state.popover_anchor, screen) {
            Some(r) => r,
            None => {
                state.popover = None;
                return;
            }
        },
        Popover::Scenes => match crate::popovers::scenes(ui, session, state) {
            (true, _) => {
                state.popover = None;
                state.renaming_scene = None;
                session.close_swipe(ui.input(|i| i.time));
                return;
            }
            (false, r) => r,
        },
        Popover::Colour => {
            let place = crate::colour::Place::Popover(state.popover_anchor);
            match crate::colour::show(ui, session, &mut state.colour, place) {
                // dragged off its button: it floats from the next frame on
                _ if session.colour_panel_floating() => {
                    state.popover = None;
                    return;
                }
                // a menu or alert over it takes the presses outside it first
                crate::colour::Shown::Open(_) if state.colour.overlay_was_open() => screen,
                crate::colour::Shown::Open(r) => r,
                crate::colour::Shown::Closed => {
                    state.popover = None;
                    return;
                }
            }
        }
        Popover::Loop => {
            let anchor = state.popover_anchor;
            crate::popovers::looping(ui, session, state, anchor)
        }
        Popover::Hierarchy => {
            let anchor = state.hierarchy.button;
            crate::hierarchy::popover(ui, session, &mut state.hierarchy, anchor)
        }
        Popover::Help => {
            // (it closes on a tap outside itself)
            match crate::projects::help_card(ui, screen) {
                crate::projects::HelpPick::Stays => {}
                crate::projects::HelpPick::Closed => state.popover = None,
                crate::projects::HelpPick::ShareLog => {
                    state.popover = None;
                    state.share_log = true;
                }
                crate::projects::HelpPick::Page { row, ask } => {
                    state.popover = None;
                    state.help.open(row, ask);
                }
            }
            return;
        }
        Popover::TimelineHeight => {
            let item = vec![vec![((), tooncraft_core::RESET_TIMELINE_HEIGHT.to_owned())]];
            let (picked, r) =
                crate::popovers::words_menu_above(ui, "timeline height", state.popover_anchor, 300.0, &item);
            if picked.is_some() {
                session.reset_timeline_height();
                state.popover = None;
                return;
            }
            r
        }
        Popover::CursorMenu => {
            let anchor = state.popover_anchor;
            match crate::markers::cursor_menu(ui, session, state, anchor) {
                (_, true) => return,
                (r, false) => r,
            }
        }
        Popover::MarkerInfo => {
            let anchor = state.popover_anchor;
            match crate::markers::info(ui, session, state, anchor) {
                crate::markers::InfoOutcome::Open(r) => {
                    // the colour picker opened from its swatch
                    if state.popover != Some(Popover::MarkerInfo) {
                        return;
                    }
                    r
                }
                crate::markers::InfoOutcome::Closed => {
                    state.popover = None;
                    return;
                }
            }
        }
        Popover::CellMenu => {
            let Some(words) = session.row_cell_menu(state.menu_row as u32) else {
                state.popover = None;
                return;
            };
            let width = tooncraft_core::hierarchy_sizes().cell_menu_width;
            let (picked, r) =
                crate::popovers::menu_above(ui, "cell menu", state.popover_anchor, width, &[vec![((), words)]]);
            if picked.is_some() {
                state.popover = Some(Popover::Hierarchy);
                return;
            }
            r
        }
        Popover::Fps => {
            let r = Rect::from_min_size(
                pos2(screen.right() - 310.0, screen.bottom() - 50.0 - 80.0 - 14.0),
                vec2(300.0, 80.0),
            );
            popover_card(&p, r);
            p.text(r.min + vec2(14.0, 14.0), Align2::LEFT_TOP, "FPS", semibold(20.0), c(theme().foreground));
            p.text(
                pos2(r.right() - 14.0, r.top() + 14.0),
                Align2::RIGHT_TOP,
                tl.fps.to_string(),
                FontId::proportional(18.0),
                c(theme().foreground),
            );
            let track =
                Rect::from_min_max(pos2(r.left() + 14.0, r.top() + 52.0), pos2(r.right() - 14.0, r.top() + 56.0));
            let response =
                ui.interact(track.expand2(vec2(6.0, 12.0)), ui.scope_id().with("fps slider"), Sense::click_and_drag());
            let t = (tl.fps as f32 - 1.0) / 59.0;
            if (response.dragged() || response.clicked())
                && let Some(at) = response.interact_pointer_pos()
            {
                let v = ((at.x - track.left()) / track.width()).clamp(0.0, 1.0);
                session.set_fps((1.0 + v * 59.0).round() as u32);
            }
            let tx = track.left() + track.width() * t;
            p.rect_filled(track, 2, c(theme().card_track));
            p.rect_filled(Rect::from_min_max(track.min, pos2(tx, track.bottom())), 2, c(theme().slider_fill));
            p.circle_filled(pos2(tx, track.center().y), 6.0, c(theme().slider_fill));
            r
        }
    };
    state.popover_card = Some((which, rect));
    if let Some(label) = state.menu_pick.take() {
        match label.as_str() {
            "Settings" => {
                state.settings.open(session.settings_tab(), false);
                state.popover = Some(Popover::Settings);
                return;
            }
            "Flip Canvas X" => session.flip_canvas(true),
            "Flip Canvas Y" => session.flip_canvas(false),
            "Enable Guides" => {
                session.toggle_guides();
            }
            "Enable Ruler" => {
                session.toggle_ruler();
            }
            "Edit Guides" => {
                session.edit_guides();
                state.properties_open = true;
            }
            "Projects" => state.to_projects = true,
            "Library" => {
                toggle_library(session, state);
                return;
            }
            "Export" => state.export.open(session),
            "Help" => {
                state.popover = Some(Popover::Help);
                return;
            }
            _ => {}
        }
        state.popover = None;
        return;
    }
    // a press beside it closes it and goes no further (a size or strength preview shown only while
    // its slider is held takes none)
    let pressed_beside = if held_preview {
        ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !rect.contains(at)))
    } else {
        crate::menu_guard::beside(ui, rect)
    };
    if pressed_beside {
        state.popover = None;
    }
}

/// Hands key presses to the core's shortcuts (not while a text field has the keyboard).
fn keyboard(ui: &mut Ui, session: &Session, state: &mut UiState) {
    // (nor in the frame a field let the keyboard go: its Escape or Enter is the field's)
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    let typed = std::mem::replace(&mut state.typing, typing) || typing;
    // over Settings, keys only go to a shortcut waiting for them; over the Library, keys are its
    // own (Escape closes it)
    let recording = session.settings_recording().is_some();
    let sheet = (state.popover == Some(Popover::Settings) && !recording) || state.popover == Some(Popover::Library);
    let hold_space = !typed && !sheet && !recording && !session.text_editing();
    space_key(ui, session, state, hold_space);
    if typed || sheet {
        return;
    }
    let presses = presses(ui);
    for (key, m) in presses {
        // plain Space is held back: it runs when let go, unless a press panned meanwhile
        if hold_space && key == egui::Key::Space && plain(m) {
            continue;
        }
        // Escape is the sheet's (it stops the waiting, or goes back)
        if key == egui::Key::Escape && state.popover == Some(Popover::Settings) {
            continue;
        }
        let name = key_name(key);
        let recording = session.settings_recording().is_some();
        let shortcut = session.key(name, m.command, m.shift, m.alt);
        // keys another shortcut has are refused with an alert
        if recording && state.popover == Some(Popover::Settings) {
            let refused = session.settings_keys_refused();
            state.settings.outcome(ui, refused);
        }
        if let Some(shortcut) = shortcut {
            interface_shortcut(session, state, shortcut);
        }
    }
}

/// The Space key, without modifiers, as most drawing apps on a computer take it: held, a press
/// on the canvas pans it ([`canvas_input`]); let go with none, it runs its shortcut (Play / Pause
/// at first). `hold`: the keys are the app's (no field, sheet, text or shortcut being recorded
/// has them), else Space goes as any key and a hold under way is let go.
fn space_key(ui: &Ui, session: &Session, state: &mut UiState, hold: bool) {
    let events: Vec<egui::Event> = ui.input(|i| {
        i.events
            .iter()
            .filter(|e| matches!(e, egui::Event::Key { key: egui::Key::Space, .. } | egui::Event::WindowFocused(false)))
            .cloned()
            .collect()
    });
    if !hold {
        state.space.forget_key();
    }
    if !events.is_empty() {
        // (the hand shows at once)
        ui.ctx().request_repaint();
    }
    for e in events {
        match e {
            egui::Event::Key { pressed: true, repeat, modifiers, .. } if hold && plain(modifiers) => {
                state.space.key_down(repeat);
            }
            egui::Event::Key { pressed: false, .. } => {
                if state.space.key_up()
                    && hold
                    && let Some(shortcut) = session.key(key_name(egui::Key::Space), false, false, false)
                {
                    interface_shortcut(session, state, shortcut);
                }
            }
            // (the release goes elsewhere)
            egui::Event::WindowFocused(false) => state.space.forget_key(),
            _ => {}
        }
    }
}

/// No modifier the keymap tells apart is held.
fn plain(m: egui::Modifiers) -> bool {
    !m.command && !m.shift && !m.alt
}

/// Open or close the Library from any of its activation controls.
fn toggle_library(session: &Session, state: &mut UiState) {
    if state.popover == Some(Popover::Library) {
        state.popover = None;
    } else {
        state.clip_library.open(session);
        state.popover = Some(Popover::Library);
    }
}

/// What the interface does itself for `shortcut` (a key, or a plugin's command): its pages,
/// panels, menus and fullscreen.
pub(crate) fn interface_shortcut(session: &Session, state: &mut UiState, shortcut: tooncraft_core::Shortcut) {
    match shortcut {
        tooncraft_core::Shortcut::Fullscreen => state.fullscreen = !state.fullscreen,
        tooncraft_core::Shortcut::Settings => {
            state.settings.open(session.settings_tab(), false);
            state.popover = Some(Popover::Settings);
        }
        tooncraft_core::Shortcut::Export => state.export.open(session),
        tooncraft_core::Shortcut::Library => toggle_library(session, state),
        tooncraft_core::Shortcut::EditDrawingGuides => {
            state.animation_tracks_open = false;
            state.properties_open = true;
        }
        tooncraft_core::Shortcut::ColourPicker => {
            state.popover = Some(Popover::Colour);
            state.popover_anchor = state.colour_anchor;
        }
        tooncraft_core::Shortcut::DrawingLayerList => {
            state.layers_open = !state.layers_open;
        }
        tooncraft_core::Shortcut::Properties => {
            state.animation_tracks_open = false;
            state.properties_open = !state.properties_open;
        }
        tooncraft_core::Shortcut::CloseMenu => close_top_menu(state),
        _ => {}
    }
}

/// The close-menu key (Escape): the menu open on top goes, else the popover.
fn close_top_menu(state: &mut UiState) {
    if state.layer_menu.take().is_some()
        || state.add_menu.take().is_some()
        || state.paste_menu.take().is_some()
        || state.effect_menu.take().is_some()
    {
        return;
    }
    state.popover = None;
}

/// The mouse's number among the pointers (touches carry the system's own).
const MOUSE_POINTER: u64 = u64::MAX;

/// How long a hovering pen may go unheard of before its hover ends (seconds; our choice: the
/// system doesn't say when a pen leaves its hover range).
const HOVER_LOST: f64 = 1.0;

/// Hands the canvas's pointers to the core, in screen pixels.
fn canvas_input(ui: &mut Ui, session: &Session, state: &mut UiState, canvas: Rect, ppp: f32, covered: &[Rect]) {
    // on the canvas, clear of the bars and panels on it, and under no card of its own (a quick
    // guide, an alert, a sheet: each an area over the editor's layer)
    let layer = ui.layer_id();
    // (nor under an open menu's or popover's card: its wheel and presses are its own)
    let over_card = crate::menu_guard::over_card(ui);
    let free = |p: Pos2| {
        canvas.contains(p)
            && !covered.iter().any(|r| r.contains(p))
            && ui.ctx().layer_id_at(p).is_none_or(|l| l == layer)
            && !over_card
    };
    let response = ui.interact(canvas, ui.scope_id().with("canvas"), Sense::click_and_drag());
    let events = ui.input(|i| i.events.clone());
    let seen_releases = events
        .iter()
        .filter(|e| {
            matches!(e, egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: false, .. })
        })
        .count() as u32;
    let popover_open = state.popover.is_some()
        || state.add_menu.is_some()
        || state.layer_menu.is_some()
        || state.effect_menu.is_some();
    // the frame's time on egui's clock (the frames' own in tests); each event's own where the
    // system said when it came
    let frame_time = ui.input(|i| i.time);
    let px = |p: Pos2| (p.x * ppp, p.y * ppp);
    // the mouse's stroke ends where it was last: the button let go where egui didn't see it, or
    // the window losing the keyboard (the system then sends the release elsewhere)
    let lift = |state: &mut UiState| {
        state.space.lift(MOUSE_POINTER);
        if std::mem::take(&mut state.mouse_down) {
            let (x, y) = state.mouse_at;
            session.pointer(mouse_event(Phase::Up, (x, y), frame_time));
        }
    };
    // a frame's moves within its budget: past it, a pointer's moves queued behind are taken as
    // one (the drawing never falls seconds behind a mouse scrubbing a big brush)
    let mut down = state.mouse_down;
    let mut touching = state.touches.clone();
    let keys: Vec<Option<(u64, bool)>> = events
        .iter()
        .map(|e| match e {
            egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed, .. } => {
                down = *pressed;
                Some((MOUSE_POINTER, false))
            }
            egui::Event::PointerMoved(_) if down && touching.is_empty() => Some((MOUSE_POINTER, true)),
            egui::Event::Touch { id, phase, force, .. } => match phase {
                egui::TouchPhase::Start => {
                    touching.push(id.0);
                    Some((id.0, false))
                }
                egui::TouchPhase::Move if force.is_some() || touching.contains(&id.0) => Some((id.0, true)),
                _ => {
                    touching.retain(|t| *t != id.0);
                    Some((id.0, false))
                }
            },
            _ => None,
        })
        .collect();
    let later = tooncraft_core::input_budget::later_moves(&keys);
    let budget = tooncraft_core::input_budget::FrameInput::new(tooncraft_core::input_budget::MOVE_BUDGET);
    for (event, later) in events.into_iter().zip(later) {
        let now = state.pointer_time(&event, frame_time);
        let skip = budget.skips(later);
        match event {
            egui::Event::WindowFocused(false) => lift(state),
            // a pen moving over the canvas before it touches (the system reports a hovering pen
            // as a touch that moves without starting, its pressure none)
            egui::Event::Touch { id, phase: egui::TouchPhase::Move, pos, force: None, .. }
                if !state.touches.contains(&id.0) =>
            {
                if free(pos) && !popover_open {
                    let (x, y) = px(pos);
                    let (tilt, towards) = state.pen_lean.get(&id.0).copied().unwrap_or_default();
                    session.pen_hover(x, y, 0.0, tilt, towards);
                    state.hovered = Some(frame_time);
                } else if state.hovered.take().is_some() {
                    session.pen_hover_end();
                }
            }
            egui::Event::PointerGone if state.hovered.take().is_some() => session.pen_hover_end(),
            egui::Event::Touch { id, phase, pos, force, .. } => {
                let key = id.0;
                if phase == egui::TouchPhase::Start && state.hovered.take().is_some() {
                    session.pen_hover_end();
                }
                let phase = match phase {
                    egui::TouchPhase::Start => {
                        if !free(pos) || popover_open {
                            continue;
                        }
                        state.touches.push(key);
                        Phase::Down
                    }
                    egui::TouchPhase::Move if state.touches.contains(&key) => {
                        if skip {
                            continue;
                        }
                        Phase::Move
                    }
                    egui::TouchPhase::End if state.touches.contains(&key) => {
                        state.touches.retain(|t| *t != key);
                        Phase::Up
                    }
                    egui::TouchPhase::Cancel if state.touches.contains(&key) => {
                        state.touches.retain(|t| *t != key);
                        Phase::Cancel
                    }
                    _ => continue,
                };
                let (x, y) = px(pos);
                // with Space held, a press pans the canvas until it lifts
                match phase {
                    Phase::Down if state.space.press(key, x, y) => continue,
                    Phase::Move if state.space.pans(key) => {
                        if let Some((dx, dy)) = state.space.moved(key, x, y) {
                            session.move_view(0.0, 0.0, dx, dy, 1.0, 0.0);
                        }
                        continue;
                    }
                    Phase::Up | Phase::Cancel if state.space.lift(key) => continue,
                    _ => {}
                }
                // a pen reports its pressure, a finger doesn't; but a pen the system says is one is a
                // pen when it gives none (landing, it may press 0: the least is taken then); and a
                // finger the system says is one is a finger, pressing all it can, with a pressure
                let pen = crate::pen::touch_is_pen(key, force.is_some());
                let kind = if pen { PointerKind::Pen } else { PointerKind::Touch };
                let pressure = match (force, pen) {
                    (Some(f), true) => f,
                    (None, true) => crate::pen::reading(key).0.unwrap_or(0.0).max(1.0 / 1024.0),
                    (_, false) => 1.0,
                };
                let (tilt, orientation) = state.pen_lean.get(&key).copied().unwrap_or_default();
                session.pointer(PointerEvent {
                    id: key,
                    phase,
                    kind,
                    x,
                    y,
                    pressure,
                    radius: 0.0,
                    tilt,
                    orientation,
                    time: now,
                });
            }
            // the mouse (touches also come as a simulated mouse: those are left out)
            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. }
                if state.touches.is_empty() =>
            {
                if pressed && free(pos) && !popover_open {
                    let (x, y) = px(pos);
                    // with Space held, a press pans the canvas until it lifts
                    if state.space.press(MOUSE_POINTER, x, y) {
                        continue;
                    }
                    state.mouse_down = true;
                    state.mouse_at = (x, y);
                    session.pointer(mouse_event(Phase::Down, (x, y), now));
                } else if !pressed && !state.space.lift(MOUSE_POINTER) && std::mem::take(&mut state.mouse_down) {
                    let (x, y) = px(pos);
                    session.pointer(mouse_event(Phase::Up, (x, y), now));
                }
            }
            egui::Event::PointerMoved(pos) if state.space.pans(MOUSE_POINTER) => {
                let (x, y) = px(pos);
                if let Some((dx, dy)) = state.space.moved(MOUSE_POINTER, x, y) {
                    session.move_view(0.0, 0.0, dx, dy, 1.0, 0.0);
                }
            }
            egui::Event::PointerMoved(pos) if state.mouse_down && state.touches.is_empty() => {
                let (x, y) = px(pos);
                state.mouse_at = (x, y);
                if !skip {
                    session.pointer(mouse_event(Phase::Move, (x, y), now));
                }
            }
            // the wheel over the canvas itself: not over a panel or menu on it (whose lists it scrolls)
            egui::Event::MouseWheel { delta, modifiers, unit, .. }
                if response.hovered() && ui.input(|i| i.pointer.hover_pos()).is_none_or(free) =>
            {
                let step = match unit {
                    egui::MouseWheelUnit::Point => delta.y / 120.0,
                    egui::MouseWheelUnit::Line => delta.y / 3.0,
                    egui::MouseWheelUnit::Page => delta.y,
                };
                let at = ui.input(|i| i.pointer.hover_pos()).unwrap_or(canvas.center());
                let (x, y) = px(at);
                if modifiers.ctrl || modifiers.command {
                    session.move_view(x, y, 0.0, 0.0, 1.0, step * 0.1);
                } else {
                    session.move_view(x, y, 0.0, 0.0, 1.25f32.powf(step), 0.0);
                }
            }
            _ => {}
        }
    }
    if std::mem::take(&mut state.mouse_releases) > seen_releases {
        lift(state);
    }
    if state.hovered.is_some_and(|t| frame_time - t > HOVER_LOST) {
        state.hovered = None;
        session.pen_hover_end();
    }
    // the middle button pans
    if response.dragged_by(egui::PointerButton::Middle) || response.dragged_by(egui::PointerButton::Secondary) {
        let d = response.drag_delta();
        session.move_view(0.0, 0.0, d.x * ppp, d.y * ppp, 1.0, 0.0);
    }
    // Space held over the canvas: the hand that pans it, closed while it does
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(free) && !popover_open;
    if state.space.panning() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if state.space.held() && over {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
}

/// The mouse's sample at window pixel `at` (`phase`, at `time`): a tablet's pen moving the mouse
/// (read through WinTab, its driver's Windows Ink off) as a pen, with its pressure (the least while
/// it presses none), lean and finer place; else the mouse.
fn mouse_event(phase: Phase, at: (f32, f32), time: f64) -> PointerEvent {
    match crate::pen::mouse_pen_at(at) {
        Some(pen) => {
            let (x, y) = crate::pen::mouse_pen_fine_at(at).unwrap_or(at);
            let (tilt, orientation) = crate::pen::mouse_lean().unwrap_or_default();
            let pressure = pen.pressure.max(1.0 / 1024.0);
            PointerEvent { id: 0, phase, kind: PointerKind::Pen, x, y, pressure, radius: 0.0, tilt, orientation, time }
        }
        None => PointerEvent {
            id: 0,
            phase,
            kind: PointerKind::Mouse,
            x: at.0,
            y: at.1,
            pressure: 1.0,
            radius: 0.0,
            tilt: 0.0,
            orientation: 0.0,
            time,
        },
    }
}

/// Text in the bars' font.
pub fn label(p: &egui::Painter, at: Pos2, align: Align2, text: &str, size: f32, colour: Color32) {
    p.text(at, align, text, FontId::proportional(size), colour);
}

/// The interface font's heavier weights, by name.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("semibold".into()))
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("medium".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("bold".into()))
}

/// Gives egui the interface font (Inter, regular, medium, semibold and bold) ahead of its own.
pub fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(font_definitions(&[]));
}

/// Readies egui for the interface: its fonts, and none of egui's own zoom keys (the interface's
/// size is the core's: Settings › Appearance › Interface Size, and its keys).
pub fn prepare(ctx: &egui::Context) {
    install_fonts(ctx);
    // a press beside an open menu only closes it
    ctx.add_plugin(crate::menu_guard::MenuGuard::default());
    ctx.options_mut(|o| {
        o.zoom_with_keyboard = false;
        // a press held a while is still a click (a desktop's buttons take one; a tablet's pen's tap
        // often is slow): a touch held this long is a long press
        o.input_options.max_click_duration = crate::pen::guard::SLOW_TAP;
    });
}

/// Draws the interface at the size the core works out for a window `width` × `height` pixels on
/// a monitor `screen` pixels (Automatic goes by it) of `scale` pixels per point: egui's zoom is
/// the factor on the monitor's scale, so every interface unit (each panel, popover, menu, card and
/// the timeline) is drawn at the core's density, text and icons made at it. The canvas keeps its
/// pixels.
pub fn follow_interface_size(
    ctx: &egui::Context,
    session: &Session,
    (width, height): (f32, f32),
    screen: (f32, f32),
    scale: f32,
) -> tooncraft_core::interface_size::InterfaceScale {
    let desktop = tooncraft_core::interface_size::DeviceKind::Desktop;
    let s = session.interface_scale_on_screen(width, height, screen.0, screen.1, scale, desktop);
    // (set at once, not at the next frame: the input taken next is in the new points)
    if ctx.zoom_factor() != s.factor {
        ctx.options_mut(|o| o.zoom_factor = s.factor);
    }
    s
}

/// The key presses this frame (not held repeats), with their modifiers.
fn presses(ui: &Ui) -> Vec<(egui::Key, egui::Modifiers)> {
    ui.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } if !macs_control(*modifiers) => {
                    Some((*key, *modifiers))
                }
                _ => None,
            })
            .collect()
    })
}

/// Whether a Mac's Control key is held (Ctrl elsewhere is the command key): no shortcut has it,
/// nor can one be given it, so the press is no shortcut's (not the same key's without it).
fn macs_control(m: egui::Modifiers) -> bool {
    m.ctrl && (m.mac_cmd || !m.command)
}

/// The window's events with the clipboard's events for text fields after each clipboard key
/// press (the window gives those keys as key presses, so shortcuts can have them and Settings ›
/// Keyboard can record them): Cut, Copy, and Paste with the text `paste` reads (none when the
/// clipboard holds no text). The clipboard keys are the systems' own: the command key (Ctrl, or
/// Cmd on a Mac) with X, C or V alone, the Cut, Copy and Paste keys, and on Windows
/// Shift+Delete, Ctrl+Insert and Shift+Insert.
pub fn clipboard_events(events: &mut Vec<egui::Event>, mut paste: impl FnMut() -> Option<String>) {
    use egui::{Event, Key};
    let windows = cfg!(target_os = "windows");
    let given = std::mem::take(events);
    for e in given {
        let added = match &e {
            Event::Key { key, pressed: true, modifiers: m, .. } => {
                let only = m.command_only();
                if *key == Key::Cut || (only && *key == Key::X) || (windows && m.shift && *key == Key::Delete) {
                    Some(Event::Cut)
                } else if *key == Key::Copy || (only && *key == Key::C) || (windows && m.ctrl && *key == Key::Insert) {
                    Some(Event::Copy)
                } else if *key == Key::Paste || (only && *key == Key::V) || (windows && m.shift && *key == Key::Insert)
                {
                    paste().map(|t| t.replace("\r\n", "\n")).filter(|t| !t.is_empty()).map(Event::Paste)
                } else {
                    None
                }
            }
            _ => None,
        };
        events.push(e);
        events.extend(added);
    }
}

/// A key's name as the core takes it.
fn key_name(key: egui::Key) -> String {
    match key {
        egui::Key::Comma => ",".to_owned(),
        egui::Key::Period => ".".to_owned(),
        egui::Key::OpenBracket => "[".to_owned(),
        egui::Key::CloseBracket => "]".to_owned(),
        egui::Key::Space => "space".to_owned(),
        other => other.name().to_lowercase(),
    }
}

/// The projects screen's keys: the interface size keys, and the zoom keys sizing the interface
/// too (there is no canvas to zoom).
pub fn projects_keys(ui: &Ui, session: &Session) {
    if ui.ctx().memory(|m| m.focused().is_some()) {
        return;
    }
    for (key, m) in presses(ui) {
        session.projects_key(key_name(key), m.command, m.shift, m.alt);
    }
}

/// The interface's fonts: Inter at each weight (regular, medium, semibold and bold), then the
/// faces taken in for characters it lacks (`fallbacks`, each at its weight, in the fallback order),
/// then egui's own.
pub fn font_definitions(fallbacks: &[crate::fallback_fonts::Taken]) -> egui::FontDefinitions {
    use std::sync::Arc;
    let mut fonts = egui::FontDefinitions::default();
    let faces: [(&str, &'static [u8]); 4] = [
        ("inter", include_bytes!("../../assets/fonts/Inter-Regular.ttf")),
        ("inter-medium", include_bytes!("../../assets/fonts/Inter-Medium.ttf")),
        ("inter-semibold", include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")),
        ("inter-bold", include_bytes!("../../assets/fonts/Inter-Bold.ttf")),
    ];
    for (name, bytes) in faces {
        fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes)));
    }
    let mut ranked: Vec<(usize, String, u16)> = Vec::new();
    for t in fallbacks {
        let key = t.face.key();
        let data = egui::FontData::from_blob(Arc::new(t.bytes), t.face.index());
        fonts.font_data.entry(key.clone()).or_insert_with(|| Arc::new(data));
        ranked.push((t.face.rank(), key, t.weight));
    }
    ranked.sort();
    let at = |weight: u16| ranked.iter().filter(move |r| r.2 == weight).map(|r| r.1.clone());
    let own = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    for (family, face, weight) in [
        (egui::FontFamily::Proportional, "inter", 400),
        (egui::FontFamily::Name("medium".into()), "inter-medium", 500),
        (egui::FontFamily::Name("semibold".into()), "inter-semibold", 600),
        (egui::FontFamily::Name("bold".into()), "inter-bold", 700),
    ] {
        let mut chain = vec![face.to_owned()];
        chain.extend(at(weight));
        chain.extend(own.iter().cloned());
        fonts.families.insert(family, chain);
    }
    if let Some(mono) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        mono.extend(at(400));
    }
    fonts
}

#[cfg(test)]
mod pointer_stamp_tests {
    use super::UiState;
    use std::time::{Duration, Instant};

    #[test]
    fn pointer_timestamps_are_consumed_in_event_order() {
        let mut state = UiState::default();
        let began = Instant::now();
        let first = egui::Event::PointerMoved(egui::pos2(1.0, 1.0));
        let second = egui::Event::PointerMoved(egui::pos2(2.0, 2.0));
        let third = egui::Event::PointerMoved(egui::pos2(3.0, 3.0));
        state.pointer_stamps.push_back((first.clone(), began));
        state.pointer_stamps.push_back((second.clone(), began + Duration::from_millis(1)));
        state.pointer_stamps.push_back((third.clone(), began + Duration::from_millis(2)));
        state.frame_began = Some(began + Duration::from_millis(10));

        let second_time = state.pointer_time(&second, 10.0);
        assert!((second_time - 9.991).abs() < 0.0001);
        assert_eq!(state.pointer_stamps.len(), 1);
        assert_eq!(state.pointer_stamps.front().map(|(event, _)| event), Some(&third));

        let third_time = state.pointer_time(&third, 10.0);
        assert!((third_time - 9.992).abs() < 0.0001);
        assert!(state.pointer_stamps.is_empty());
    }
}
