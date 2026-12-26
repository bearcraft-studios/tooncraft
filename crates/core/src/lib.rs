//! The session both ToonCraft apps drive. All app logic lives here (state, commands, touch and pen
//! handling), over `tooncraft-engine` and `tooncraft-gpu`. The two interfaces are thin native
//! shells over it: the Android app (Kotlin / Jetpack Compose) reaches it through UniFFI's Kotlin
//! bindings, and the desktop app (egui) calls it directly. They draw what it says and hand it
//! input; only interface and OS services (windows, files, the pen's events, sharing) stay native.
//!
//! On Android the session draws the canvas itself, on a render thread of its own, into the window
//! Kotlin hands over (`attach_window`); the desktop app draws it with its own device through
//! [`Session::render`].

// the session holds the GPU's types, deep for the check that what holds it (the plugins' list
// among them) may go between threads
#![recursion_limit = "256"]

uniffi::setup_scaffolding!();

pub mod alert;
mod app_values;
pub mod appearance;
pub mod applog;
pub mod autosave;
pub mod backup;
mod backup_api;
mod blend_api;
mod bone_api;
mod brush_api;
pub mod brush_editor;
pub mod brushes;
pub mod canvas_cover;
pub mod canvas_trouble;
mod changes;
mod choice_api;
pub mod chrome;
mod clips_api;
mod colour_api;
pub mod colours;
mod crop_api;
pub mod demo;
pub mod editor;
mod editor_parts;
mod effects_api;
pub mod effects_gpu;
pub mod export;
mod export_api;
mod export_frames;
mod export_preview;
pub mod finishing;
mod fonts_api;
mod gesture_api;
mod gpu_keep;
mod gradient_api;
mod grid_api;
mod guides_api;
mod held;
pub mod help;
mod hierarchy_api;
pub mod icons;
mod idle_frames;
pub mod input_budget;
pub mod interface_size;
mod keyframe_api;
pub mod keys;
pub mod label_fit;
pub mod library;
mod library_import;
mod liquify_api;
pub mod list_scroll;
mod markers_api;
mod media_import;
pub mod memory_held;
mod mesh_api;
mod movie_encoder;
pub mod page_flip;
pub mod palettes;
mod path_api;
pub mod pictures;
mod playback_steps;
pub mod plugins;
pub mod projects;
mod projects_import;
pub mod psd_import;
mod put_aside;
pub mod quick_guides;
mod rasterize_job;
mod reorder_api;
mod save_guard;
mod selection_api;
pub mod settings;
mod settings_api;
mod settings_writer;
mod shape_edit_api;
mod sharp;
mod slider_preview;
pub mod sound;
mod sound_api;
pub mod space_pan;
mod stock;
mod stock_brushes;
mod text_api;
mod timeline_api;
mod tool_api;
pub mod touch;
mod transform_api;
pub mod video;
mod video_api;
pub mod video_planes;

#[cfg(target_os = "android")]
mod render;
mod render_turns;
#[cfg(target_os = "android")]
mod window;

use std::sync::Arc;
use std::time::Instant;

use parking_lot::{Condvar, Mutex};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::onion::{self, OnionMode, OnionOrder, OnionSkin};
use tooncraft_engine::playback::{Loop, LoopMode};
use tooncraft_engine::project::{DEFAULT_FPS, DEFAULT_SIZE, Project};
use tooncraft_engine::projfile::{self, EditState};
use tooncraft_gpu::{Renderer, wgpu};

use crate::editor::MaskMenu;
use crate::editor::lock_check::Action;

pub use appearance::{AppearanceState, BrushCursor, EditorSides};
pub use backup::BackupCard;
pub use backup_api::BackupNotice;
pub use blend_api::BlendPicker;
pub use brush_api::{
    BrushAction, BrushEditorLayout, BrushEditorView, BrushImportError, BrushLibraryView, BrushSizes, BrushView,
    CollectionAction, CollectionView, Confirm, EDITOR_MEASURED_WIDTH, LibraryAdd, SharedFile, TextureGrid,
    TextureImport, TextureInfo, brush_action_icon, brush_action_label, brush_editor_layout, brush_editor_rail_height,
    brush_editor_rail_reveal, brush_list_reveal, brush_list_scroll, brush_sizes, collection_action_icon,
    collection_action_label, collection_list_reveal, collection_list_scroll, library_add_actions, library_add_icon,
    library_add_label, texture_add_menu, texture_grid, texture_import_endings,
};
pub use brush_editor::{
    ChoiceGroup, Control, EditorCard, EditorRow, EditorTab, RowKind, TextureKind, editor_tab_icon, editor_tab_label,
};
pub use changes::copy_project_while;
pub use clips_api::{
    ClipAddItem, LIBRARY_SIZES, LibrarySizes, SheetTabs, clip_action_label, clip_add_label, clip_add_menu,
    library_sizes, library_sorts, library_tab_label, library_tabs, new_folder_name, sheet_tabs,
};
pub use colour_api::{ColourPickerView, OpacitySlider, PaletteView};
pub use colours::{ColourSizes, ColourTab, ValueKind, ValueSlider, WheelLayout, WheelPart, WheelPoint};
pub use editor::camera::{CameraOverlay, FieldInfo, RowAddItem, row_add_label};
pub use editor::cell_strip::{GroupLoop, StripPicture};
pub use editor::guides::{
    GuideFill, GuideHandle, GuideMenu, GuideOverlay, GuidePageLooks, GuidePath, guide_page_looks,
};
pub use editor::hierarchy::{
    HierarchyDragView, HierarchyDrop, HierarchyHover, HierarchyList, HierarchyLists, HierarchyRow,
};
pub use editor::pipette::{PipetteLooks, PipetteLoupe};
pub use editor::sound::SoundCard;
pub use editor::timeline_drag::{HeaderLift, RESET_TIMELINE_HEIGHT};
pub use editor::tool_banner::ToolBanner;
pub use editor::video::VideoRefusal;
pub use editor::{BoneBar, BoneGizmo, BoneKite, BoneMode};
pub use editor::{
    CellInfo, ClipAction, ClipActionState, ClipLibraryItem, ClipLibraryView, DragPreview, DrawingLayerInfo,
    DrawingMenuAt, Editor, GizmoLine, GizmoPoint, GizmoPolyline, GridCell, GridPicture, GridRect, GridView, GridWindow,
    KeyMenuAction, KeyPress, KeyRowAction, KeyRowInfo, LOOP_MODES, LayerList, LibraryDropTarget, LibraryItemKind,
    LibraryTab, LiquifyModeRow, ListDragView, PathMode, PointGizmo, RowInfo, ScalingMode, SelectionAction,
    SelectionDash, SelectionMode, SelectionOverlay, ShapePreset, SymbolCard, SymbolPath, TextGizmo, TextInputState,
    TextMenuItem, TextMove, TextQuad, TimelineInfo, Tool, TransformAction, TransformField, TransformGizmo,
    TransformMenu, TransformMenuItem, TransformValues, Viewport, key_menu_action_label, key_row_action_label,
};
pub use editor::{CropGizmo, CropHandle, CropLabel};
pub use editor::{MeshBar, MeshGizmo, MeshMode, MeshPrompt, WarpAnswer, WarpPrompt};
pub use effects_api::{
    EFFECT_GROUP_ROW, EFFECT_LIST_TOP, EFFECT_ROW, EffectPage, EffectPageRow, EffectPageSizes, effect_list_top,
    effect_page_sizes,
};
pub use export::{ExportError, ExportJobInfo, ExportJobKind, ExportProgress, ExportResult, ExportTab};
pub use export_api::{
    ExportBox, ExportCard, ExportChoices, ExportControl, ExportItem, ExportLayout, ExportOverlay, ExportPage,
    ExportPreviewFrame, ExportPreviewShown, ExportRowKind, ExportSizes, ExportTabInfo, SaveChoice, SaveFileType,
    SaveTarget, export_fits_gallery, export_gallery_folder, export_layout, export_overlay, export_save_choices,
    export_save_path, export_save_type, export_sizes, export_tabs, zip_folder,
};
pub use fonts_api::{
    FontImport, InterfaceFace, TypefaceLooks, TypefacePage, font_import_endings, font_import_types, interface_fallback,
    sample_font, system_font_folders, typeface_label, typeface_looks,
};
pub use gesture_api::pipette_looks;
pub use grid_api::{GridLooks, drawing_cell_strip, fit_picture, grid_looks, group_cell_strip};
pub use hierarchy_api::{HierarchySizes, hierarchy_hint, hierarchy_pulls, hierarchy_sizes};
pub use keyframe_api::{
    EasingAction, EasingLooks, EasingSetting, EasingView, easing_action_label, easing_kinds, easing_looks,
    easing_modes, easing_presets, easing_preview_at, easing_value_at,
};
pub use keys::{KeyCombo, Shortcut};
pub use library::{
    DeletePrompt, DragView, DropOutcome, DropTarget, ExportFile, ItemKind, LibraryItem, LibraryView, ProjectConfig,
    ProjectImport, ProjectLibrary, SelectActions, SortOrder, TapOutcome, ViewMode,
};
pub use library_import::{
    ImportFile, ImportReport, brush_import_endings, image_import_endings, library_import_endings, library_import_types,
    picture_import_endings,
};
pub use liquify_api::{LiquifyButton, LiquifyLooks, liquify_looks, liquify_popover_height};
pub use media_import::{ImportFor, ImportPath, ProgressSheet, sound_import_endings};
pub use movie_encoder::{EncoderAsk, EncoderInfo, EncoderTry, encoder_failure, encoder_tries};
pub use page_flip::{PageFlipRow, PageFlipSettings, PageFlipWheel};
pub use palettes::{PaletteAction, PaletteError};
pub use path_api::{
    PathModeLooks, PathOptions, ShapePopoverLooks, path_mode_icon, path_mode_label, path_mode_looks, path_modes,
    shape_popover_looks, shape_preset_picture, shape_presets,
};
pub use projects_import::{
    LIBRARY_WORK_SHEET_DELAY, LibraryWork, OPENING, ProjectsImportReport, library_work_sheet_delay, library_work_title,
    opening_title,
};
pub use put_aside::KeptAside;
pub use quick_guides::{GuideShape, QuickGuide, QuickGuideView};
pub use reorder_api::{ListLooks, list_looks, scenes_card};
pub use selection_api::{
    SelectionLooks, SelectionOptions, max_soft_edge, selection_action_icon, selection_action_label, selection_looks,
    selection_mode_icon, selection_mode_label, selection_mode_title, selection_modes,
};
pub use settings::Pref;
pub use settings_api::{
    InfoValue, PressureCurveView, SettingsButton, SettingsCard, SettingsChoices, SettingsControl, SettingsGroup,
    SettingsItem, SettingsKind, SettingsOutcome, SettingsPage, SettingsSizes, SettingsTab, SettingsTabInfo, SheetPlace,
    settings_sheet_place, settings_sizes, settings_tabs,
};
pub use shape_edit_api::{EditShapeButton, ShapeHandle, ShapeHandleLooks, shape_handle_looks};
pub use slider_preview::{SliderPreview, SliderPreviewLook, slider_preview_look, slider_preview_place};
pub use sound::{RecordingStage, RecordingView, SoundOut, meter_colour};
pub use sound_api::{
    RecordingSizes, SoundAddItem, SoundSamples, SoundToDecode, recording_denied_text, recording_sheet_width,
    recording_sizes, recording_title, sound_add_label, sound_add_menu, sound_add_title, sound_silence_before,
};
pub use text_api::{TextLooks, text_looks, text_menu_icon, text_menu_label};
pub use tool_api::{FillBlendMode, FillControl, FillOptions};
pub use tooncraft_gpu as gpu;
pub use touch::{GestureSettings, Phase, PointerAt, PointerEvent, PointerKind, TouchOutcome};
pub use transform_api::{
    ResizeFilter, TransformLooks, TransformOptions, resize_filter_icon, resize_filter_label, resize_filters,
    scaling_mode_icon, scaling_mode_label, scaling_modes, transform_action_icon, transform_looks,
};
pub use video::{PictureLayout, VideoDecoder, VideoFacts, VideoPicture};
pub use video_api::{
    FirstPicture, first_picture, image_add_text, video_import_endings, video_import_types, video_refusal_text,
};
pub use video_planes::{ColoursFound, PicturePlanes, VideoColours, turned_upright, video_colours_shown};

/// The fill tool's flash round an open area (see [`Session::fill_flash`]).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FillFlash {
    pub lines: Vec<Vec<f32>>,
    pub colour: u32,
    pub width: f32,
    pub alpha: f32,
}

/// The way of the eraser's trim under way (see [`Session::trim_line`]).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TrimLine {
    pub points: Vec<f32>,
    pub colour: u32,
    pub width: f32,
}

/// One place a pointer moved through (see [`Session::pointer_moves`]): screen units, its pressure
/// (0..1), the touch's larger radius, a pen's tilt and orientation (as [`PointerEvent`] has them),
/// and how long before it was handed over the pointer was there (seconds; 0 when not known).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PointerSample {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub radius: f32,
    pub tilt: f32,
    pub orientation: f32,
    pub ago: f32,
}

/// The most a pointer event is taken to have waited before it was handed over (seconds): more is
/// taken as this (a clock gone wrong rather than a wait).
const MOST_AGO: f32 = 10.0;

/// When a pointer event handed over at `now` (the session's clock) happened, `ago` seconds before:
/// its samples keep their own spacing however late they come in together (a stall's samples
/// would otherwise all seem to come at once: a pinch's whole movement in one step, a stroke's
/// speed the time between calls).
fn happened(now: f64, ago: f32) -> f64 {
    if ago.is_finite() && ago > 0.0 { now - f64::from(ago.min(MOST_AGO)) } else { now }
}

/// A place the system expects a pointer to reach next, and its pressure then.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PredictedPoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

/// A notice over the canvas: its words, how long it shows whole, then how long it fades.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Notice {
    pub text: String,
    pub hold_seconds: f32,
    pub fade_seconds: f32,
}

/// A canvas's size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CanvasSize {
    pub width: u32,
    pub height: u32,
}

/// The size and strength sliders and the colour of the tool in hand.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ToolState {
    pub tool: Tool,
    /// No tool in hand (an effect was added or picked over a drawing tool), or the gradient tool
    /// standing in for it while the colour picker edits a gradient: the tool bar shows none
    /// chosen and the top bar no options.
    pub resting: bool,
    /// Whether the top bar shows the Size and Strength sliders: a brush tool's, or the mesh tool's
    /// while it smudges.
    pub sliders: bool,
    /// 0..1 along the slider, and the size it gives in pixels.
    pub size: f32,
    pub size_px: f32,
    pub strength: f32,
    /// The fill tool's Threshold slider, 0..1.
    pub threshold: f32,
    /// `0xRRGGBB`.
    pub colour: u32,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// A small picture: premultiplied RGBA, row by row.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The colour picker's state: both swatches, the picker's hue, saturation and brightness, and the
/// recent colours (newest first), colours as `0xRRGGBB`; beside them each recent one's gradient
/// stops (none for a colour; a gradient's colour is its first stop's).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ColourState {
    pub primary: u32,
    pub secondary: u32,
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub recent: Vec<u32>,
    pub recent_stops: Vec<Vec<editor::gradients::GradientStopView>>,
}

/// `0xRRGGBB` from hue (degrees), saturation and brightness (0..1).
#[uniffi::export]
pub fn hsv_rgb(hue: f32, saturation: f32, brightness: f32) -> u32 {
    Rgba::from_hsv(hue, saturation, brightness).rgb_hex()
}

/// The onion skin's settings, as its popover shows them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct OnionSettings {
    /// Counting by frames (else by drawings).
    pub by_frames: bool,
    /// In front of the drawing (else behind it).
    pub in_front: bool,
    /// Tinted with each side's colour (else the drawings' own colours).
    pub tinted: bool,
    pub before: u32,
    pub after: u32,
    pub looped: bool,
    /// Opacity by distance 1..=5, each side.
    pub before_opacity: Vec<f32>,
    pub after_opacity: Vec<f32>,
    pub linked: bool,
    /// `0xRRGGBB`.
    pub before_colour: u32,
    pub after_colour: u32,
    /// Out of pegs is on; which neighbours, by distance 1..=5 each side, have a transform (their
    /// buttons lit). Set by [`Session::toggle_onion_peg`] alone.
    pub pegs_on: bool,
    pub before_pegs: Vec<bool>,
    pub after_pegs: Vec<bool>,
}

impl From<OnionSkin> for OnionSettings {
    fn from(o: OnionSkin) -> OnionSettings {
        OnionSettings {
            by_frames: o.mode == OnionMode::Frames,
            in_front: o.order == OnionOrder::InFront,
            tinted: o.tinted,
            before: o.before,
            after: o.after,
            looped: o.looped,
            before_opacity: o.before_opacity.to_vec(),
            after_opacity: o.after_opacity.to_vec(),
            linked: o.linked,
            before_colour: o.before_colour.rgb_hex(),
            after_colour: o.after_colour.rgb_hex(),
            pegs_on: o.pegs,
            before_pegs: (1..=5).map(|d| o.peg(-d).is_some()).collect(),
            after_pegs: (1..=5).map(|d| o.peg(d).is_some()).collect(),
        }
    }
}

impl OnionSettings {
    /// These settings over `o` (counts kept within range, opacities within 0..1).
    fn apply(&self, o: &OnionSkin) -> OnionSkin {
        let ramp = |v: &[f32], old: [f32; 5]| -> [f32; 5] {
            let mut out = old;
            for (o, v) in out.iter_mut().zip(v) {
                if v.is_finite() {
                    *o = v.clamp(0.0, 1.0);
                }
            }
            out
        };
        OnionSkin {
            mode: if self.by_frames { OnionMode::Frames } else { OnionMode::Drawings },
            order: if self.in_front { OnionOrder::InFront } else { OnionOrder::Behind },
            tinted: self.tinted,
            before: self.before.min(onion::MAX_COUNT),
            after: self.after.min(onion::MAX_COUNT),
            looped: self.looped,
            before_opacity: ramp(&self.before_opacity, o.before_opacity),
            after_opacity: ramp(&self.after_opacity, o.after_opacity),
            linked: self.linked,
            ..*o
        }
    }
}

/// The loop's settings, as its popover shows them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LoopSettings {
    pub enabled: bool,
    /// Unset: from the first frame / to the last.
    pub start: Option<u32>,
    pub end: Option<u32>,
    /// Back and forth (else round and round).
    pub boomerang: bool,
}

/// What a timeline row's menu offers (tap the selected row), in its groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RowAction {
    Rename,
    Lock,
    Unlock,
    EnableOnionSkin,
    DisableOnionSkin,
    Copy,
    /// The copied rows pasted right above it.
    PasteAbove,
    Duplicate,
    Focus,
    LockTransparency,
    UnlockTransparency,
    SetAsFillReference,
    RemoveFillReference,
    /// Made a guide (shown while working, never rendered), or made an ordinary row again.
    SetAsGuide,
    RemoveGuide,
    CreateSymbol,
    Rasterize,
    /// The row and the one under it made one (see `editor::row_merge`).
    MergeDown,
    ToggleMask,
    HideMask,
    ShowMask,
    InvertMask,
    /// Every property row hidden under it in keyframe mode shown again.
    ShowAllProperties,
    Clear,
    Delete,
}

/// The row menu's groups for a row that is `locked` or not, with its own onion skin on or not,
/// its transparency locked or not, and the scene's fill reference or not, with `masks` its mask
/// items, Paste Above when rows are copied (`paste`); a group of rows has no onion skin, focus,
/// transparency lock or clearing.
#[allow(clippy::too_many_arguments)]
fn row_actions(
    locked: bool,
    onion_skin: bool,
    alpha_lock: bool,
    fill_reference: bool,
    masks: MaskMenu,
    group: bool,
    paste: bool,
    merge_down: bool,
) -> Vec<Vec<RowAction>> {
    use RowAction as A;
    let copy: &[RowAction] = if paste { &[A::Copy, A::PasteAbove] } else { &[A::Copy] };
    if group {
        let mut first = vec![A::Rename, if locked { A::Unlock } else { A::Lock }];
        first.extend_from_slice(copy);
        first.push(A::Duplicate);
        let mut groups = vec![
            first,
            vec![if fill_reference { A::RemoveFillReference } else { A::SetAsFillReference }],
            vec![A::CreateSymbol],
            vec![A::Rasterize],
            mask_items(masks, [A::ToggleMask, A::HideMask, A::ShowMask, A::InvertMask]),
            vec![A::Delete],
        ];
        groups.retain(|g| !g.is_empty());
        return groups;
    }
    let mut first = vec![
        A::Rename,
        if locked { A::Unlock } else { A::Lock },
        if onion_skin { A::DisableOnionSkin } else { A::EnableOnionSkin },
    ];
    first.extend_from_slice(copy);
    first.extend([A::Duplicate, A::Focus]);
    let mut groups = vec![
        first,
        vec![
            if alpha_lock { A::UnlockTransparency } else { A::LockTransparency },
            if fill_reference { A::RemoveFillReference } else { A::SetAsFillReference },
        ],
        vec![A::CreateSymbol],
        if merge_down { vec![A::Rasterize, A::MergeDown] } else { vec![A::Rasterize] },
        mask_items(masks, [A::ToggleMask, A::HideMask, A::ShowMask, A::InvertMask]),
        vec![A::Clear, A::Delete],
    ];
    groups.retain(|g| !g.is_empty());
    groups
}

/// Puts a guide's item (`set`, or `remove` when it is one already: `guide`) last in the group of
/// `groups` holding either of the fill reference's items (`fill`); none offered when `guide` is
/// none.
fn with_guide<T: Copy + PartialEq>(groups: &mut [Vec<T>], fill: [T; 2], guide: Option<bool>, [set, remove]: [T; 2]) {
    let Some(on) = guide else { return };
    if let Some(g) = groups.iter_mut().find(|g| g.iter().any(|a| fill.contains(a))) {
        g.push(if on { remove } else { set });
    }
}

/// A menu's mask items in order (`items`: Toggle, Hide, Show and Invert Mask), as `masks` offers
/// them.
fn mask_items<T: Copy>(masks: MaskMenu, [toggle, hide, show, invert]: [T; 4]) -> Vec<T> {
    let mut out = Vec::new();
    if masks.toggle {
        out.push(toggle);
    }
    match masks.hide {
        Some(true) => out.push(show),
        Some(false) => out.push(hide),
        None => {}
    }
    if masks.invert {
        out.push(invert);
    }
    out
}

#[uniffi::export]
pub fn row_action_label(action: RowAction) -> String {
    match action {
        RowAction::Rename => "Rename",
        RowAction::Lock => "Lock",
        RowAction::Unlock => "Unlock",
        RowAction::EnableOnionSkin => "Enable Onion Skin",
        RowAction::DisableOnionSkin => "Disable Onion Skin",
        RowAction::Copy => "Copy",
        RowAction::PasteAbove => "Paste Above",
        RowAction::Duplicate => "Duplicate",
        RowAction::Focus => "Focus",
        RowAction::LockTransparency => "Lock Transparency",
        RowAction::UnlockTransparency => "Unlock Transparency",
        RowAction::SetAsFillReference => "Set as Fill Reference",
        RowAction::RemoveFillReference => "Remove Fill Reference",
        RowAction::SetAsGuide => "Set as Guide",
        RowAction::RemoveGuide => "Remove Guide",
        RowAction::CreateSymbol => "Create Symbol",
        RowAction::Rasterize => "Rasterize",
        RowAction::MergeDown => "Merge Down",
        RowAction::ToggleMask => "Toggle Mask",
        RowAction::HideMask => "Hide Mask",
        RowAction::ShowMask => "Show Mask",
        RowAction::InvertMask => "Invert Mask",
        RowAction::ShowAllProperties => "Show All Properties",
        RowAction::Clear => "Clear",
        RowAction::Delete => "Delete",
    }
    .to_owned()
}

/// The icon a row action shows in its menu, before its label.
#[uniffi::export]
pub fn row_action_icon(action: RowAction) -> icons::Icon {
    use icons::Icon;
    match action {
        RowAction::Rename => Icon::ActionRename,
        RowAction::Lock => Icon::LockOpen,
        RowAction::Unlock => Icon::LockClosed,
        RowAction::EnableOnionSkin | RowAction::DisableOnionSkin => Icon::Onion,
        RowAction::Copy => Icon::ActionCopy,
        RowAction::PasteAbove => Icon::ActionPaste,
        RowAction::Duplicate => Icon::ActionDuplicate,
        RowAction::Focus => Icon::Focus,
        RowAction::LockTransparency | RowAction::UnlockTransparency => Icon::AlphaLock,
        RowAction::SetAsFillReference | RowAction::RemoveFillReference => Icon::Fill,
        RowAction::SetAsGuide | RowAction::RemoveGuide => Icon::Guides,
        RowAction::CreateSymbol => Icon::BadgeSymbol,
        RowAction::Rasterize => Icon::BadgePixel,
        RowAction::MergeDown => Icon::MergeDown,
        RowAction::ToggleMask => Icon::ClippingMask,
        RowAction::HideMask => Icon::EyeClosed,
        RowAction::ShowMask => Icon::Eye,
        RowAction::InvertMask => Icon::Invert,
        RowAction::ShowAllProperties => Icon::Keyframe,
        RowAction::Clear => Icon::ClearLayer,
        RowAction::Delete => Icon::Trash,
    }
}

/// What the drawing menu offers (tap the current drawing or one selected beside it, or the selected
/// row's empty current frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DrawingAction {
    Copy,
    Paste,
    SelectAllLayers,
    SelectMultiple,
    AddDrawing,
    /// The empty frame's: a copy of the drawing before it.
    Duplicate,
    SplitDrawing,
    /// A new group of rows repeating the selected drawings.
    LoopDrawings,
    /// A group of rows' cell's: its last frame let go (it runs to the scene's end).
    ExtendToEnd,
    ReverseDrawings,
    CreateSymbol,
    /// Each selected drawing's layers made rows of their own.
    SeparateLayers,
    Clear,
    Delete,
}

#[uniffi::export]
pub fn drawing_action_label(action: DrawingAction) -> String {
    match action {
        DrawingAction::Copy => "Copy",
        DrawingAction::Paste => "Paste",
        DrawingAction::SelectAllLayers => "Select All Layers",
        DrawingAction::SelectMultiple => "Select Multiple",
        DrawingAction::AddDrawing => "Add Drawing",
        DrawingAction::Duplicate => "Duplicate Drawing",
        DrawingAction::SplitDrawing => "Split Drawing",
        DrawingAction::LoopDrawings => "Loop Drawings",
        DrawingAction::ExtendToEnd => "Extend to End",
        DrawingAction::ReverseDrawings => "Reverse Drawings",
        DrawingAction::CreateSymbol => "Create Symbol",
        DrawingAction::SeparateLayers => "Separate Layers",
        DrawingAction::Clear => "Clear",
        DrawingAction::Delete => "Delete",
    }
    .to_owned()
}

/// The scenes, and which is open.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Scenes {
    pub names: Vec<String>,
    pub open: u32,
}

/// What the menu of a drawing layer offers, in its groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LayerAction {
    Rename,
    Lock,
    Unlock,
    Copy,
    /// The copied layers pasted right above it.
    PasteAbove,
    Duplicate,
    LockTransparency,
    UnlockTransparency,
    SetAsFillReference,
    RemoveFillReference,
    /// Made a guide (shown while working, never rendered), or made an ordinary layer again.
    SetAsGuide,
    RemoveGuide,
    Clear,
    Delete,
    ToggleMask,
    HideMask,
    ShowMask,
    InvertMask,
    Rasterize,
    MergeDown,
    MergeAllVisible,
    /// A symbol layer's clip opened to edit.
    EditClip,
    /// A group of vector and plain path layers made one vector layer; a vector layer made a group
    /// of path layers, one a shape.
    CreateVectorLayer,
    CreateVectorGroup,
}

/// What the layer menu's last group offers: Rasterize (every layer but a pixel layer), Merge Down
/// (a layer with one beside it under it), Merge All Visible (two rows listed or more, and other than
/// one layer at the drawing's top level, or a group).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Merges {
    rasterize: bool,
    down: bool,
    all: bool,
    /// Create Vector Layer (a group of vector and plain path layers), Create Vector Group (a vector
    /// layer).
    vector_layer: bool,
    vector_group: bool,
}

/// A layer menu's `action` on layer `i` of the current drawing (see [`Session::layer_action`]).
fn run_layer_action(e: &mut Editor, i: usize, action: LayerAction) -> bool {
    let list = LayerList::DrawingLayers;
    match action {
        LayerAction::Lock => e.lock_chosen(list, i, true),
        LayerAction::Unlock => e.lock_chosen(list, i, false),
        LayerAction::Copy => e.copy_layers(i),
        LayerAction::PasteAbove => e.paste_layers(),
        LayerAction::Duplicate => e.duplicate_chosen(list, i),
        LayerAction::Clear => !e.refuse_action(Action::ClearPixels(i)) && e.clear_drawing_layer(i),
        LayerAction::Delete => {
            !e.refuse_action(Action::Delete { list, index: i, alone: false }) && e.delete_panel_layer(i, true)
        }
        LayerAction::MergeDown => e.merge_down(i),
        LayerAction::Rasterize => e.rasterize_layer(i),
        LayerAction::MergeAllVisible => e.merge_all_visible(i),
        LayerAction::SetAsFillReference | LayerAction::RemoveFillReference => e.toggle_layer_fill_reference(i),
        LayerAction::SetAsGuide | LayerAction::RemoveGuide => e.toggle_layer_guide(i),
        LayerAction::LockTransparency | LayerAction::UnlockTransparency => e.toggle_layer_alpha_lock(i),
        LayerAction::ToggleMask => e.toggle_layer_mask(i),
        LayerAction::HideMask => e.set_layer_mask_hidden(i, true),
        LayerAction::ShowMask => e.set_layer_mask_hidden(i, false),
        LayerAction::InvertMask => e.invert_layer_mask(i),
        LayerAction::EditClip => e.edit_clip(i),
        LayerAction::CreateVectorLayer => e.create_vector_layer(i),
        LayerAction::CreateVectorGroup => e.create_vector_group(i),
        // renaming asks the interface for the name (rename_drawing_layer)
        LayerAction::Rename => false,
    }
}

/// The layer menu's groups for a layer that is `locked` or not, its transparency locked or not
/// (`alpha_lock`; none for a layer that isn't a pixel layer), and its drawing's fill reference or
/// not, with `masks` its mask items and `merges` its last group; Paste Above when layers are copied
/// (`paste`). A symbol layer (`symbol`) offers Edit Clip, and Delete without Clear.
fn layer_actions(
    locked: bool,
    alpha_lock: Option<bool>,
    fill_reference: bool,
    masks: MaskMenu,
    merges: Merges,
    paste: bool,
    symbol: bool,
) -> Vec<Vec<LayerAction>> {
    use LayerAction as A;
    let last = [
        (merges.rasterize, A::Rasterize),
        (merges.down, A::MergeDown),
        (merges.all, A::MergeAllVisible),
        (merges.vector_layer, A::CreateVectorLayer),
        (merges.vector_group, A::CreateVectorGroup),
    ]
    .into_iter()
    .filter_map(|(on, a)| on.then_some(a))
    .collect();
    let mut first = vec![A::Rename, if locked { A::Unlock } else { A::Lock }, A::Copy];
    if paste {
        first.push(A::PasteAbove);
    }
    first.push(A::Duplicate);
    if symbol {
        first.push(A::EditClip);
    }
    let mut groups = vec![
        first,
        alpha_lock
            .map(|on| if on { A::UnlockTransparency } else { A::LockTransparency })
            .into_iter()
            .chain([if fill_reference { A::RemoveFillReference } else { A::SetAsFillReference }])
            .collect(),
        if symbol { vec![A::Delete] } else { vec![A::Clear, A::Delete] },
        mask_items(masks, [A::ToggleMask, A::HideMask, A::ShowMask, A::InvertMask]),
        last,
    ];
    groups.retain(|g| !g.is_empty());
    groups
}

/// What a layer action reads as in the menu.
#[uniffi::export]
pub fn layer_action_label(action: LayerAction) -> String {
    match action {
        LayerAction::Rename => "Rename",
        LayerAction::Lock => "Lock",
        LayerAction::Unlock => "Unlock",
        LayerAction::Copy => "Copy",
        LayerAction::PasteAbove => "Paste Above",
        LayerAction::Duplicate => "Duplicate",
        LayerAction::LockTransparency => "Lock Transparency",
        LayerAction::UnlockTransparency => "Unlock Transparency",
        LayerAction::SetAsFillReference => "Set as Fill Reference",
        LayerAction::RemoveFillReference => "Remove Fill Reference",
        LayerAction::SetAsGuide => "Set as Guide",
        LayerAction::RemoveGuide => "Remove Guide",
        LayerAction::Clear => "Clear",
        LayerAction::Delete => "Delete",
        LayerAction::ToggleMask => "Toggle Mask",
        LayerAction::HideMask => "Hide Mask",
        LayerAction::ShowMask => "Show Mask",
        LayerAction::InvertMask => "Invert Mask",
        LayerAction::Rasterize => "Rasterize",
        LayerAction::MergeDown => "Merge Down",
        LayerAction::MergeAllVisible => "Merge All Visible",
        LayerAction::EditClip => "Edit Clip",
        LayerAction::CreateVectorLayer => "Create Vector Layer",
        LayerAction::CreateVectorGroup => "Create Vector Group",
    }
    .to_owned()
}

/// The icon a layer action shows in its menu, before its label (the row menu's for the actions
/// both menus offer).
#[uniffi::export]
pub fn layer_action_icon(action: LayerAction) -> icons::Icon {
    use icons::Icon;
    match action {
        LayerAction::Rename => Icon::ActionRename,
        LayerAction::Lock => Icon::LockOpen,
        LayerAction::Unlock => Icon::LockClosed,
        LayerAction::Copy => Icon::ActionCopy,
        LayerAction::PasteAbove => Icon::ActionPaste,
        LayerAction::Duplicate => Icon::ActionDuplicate,
        LayerAction::LockTransparency | LayerAction::UnlockTransparency => Icon::AlphaLock,
        LayerAction::SetAsFillReference | LayerAction::RemoveFillReference => Icon::Fill,
        LayerAction::SetAsGuide | LayerAction::RemoveGuide => Icon::Guides,
        LayerAction::Clear => Icon::ClearLayer,
        LayerAction::Delete => Icon::Trash,
        LayerAction::ToggleMask => Icon::ClippingMask,
        LayerAction::HideMask => Icon::EyeClosed,
        LayerAction::ShowMask => Icon::Eye,
        LayerAction::InvertMask => Icon::Invert,
        LayerAction::Rasterize => Icon::BadgePixel,
        LayerAction::MergeDown => Icon::MergeDown,
        LayerAction::MergeAllVisible => Icon::MergeAll,
        LayerAction::EditClip => Icon::EnterGroup,
        LayerAction::CreateVectorLayer => Icon::BadgeVector,
        LayerAction::CreateVectorGroup => Icon::BadgeVectorGroup,
    }
}

/// Why the session couldn't do something with a window.
#[derive(Debug, uniffi::Error)]
pub enum SessionError {
    Window { reason: String },
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionError::Window { reason } => write!(f, "window: {reason}"),
        }
    }
}

/// Why a project file couldn't be opened or saved.
#[derive(Debug, uniffi::Error)]
pub enum FileError {
    /// Neither a project file nor a project folder.
    NotAProject { reason: String },
    /// Made by a newer version of the app than this one reads.
    Unsupported { reason: String },
    /// A project file missing what every project has.
    Damaged { reason: String },
    /// The system couldn't read or write the file.
    Io { reason: String },
    /// The device hasn't the memory free that the project takes.
    NotEnoughMemory { reason: String },
    /// Another window of the app has the project open (`reason` the line to tell).
    OpenElsewhere { reason: String },
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::NotAProject { reason } => write!(f, "not a project: {reason}"),
            FileError::Unsupported { reason } => write!(f, "made by a newer version: {reason}"),
            FileError::Damaged { reason } => write!(f, "damaged: {reason}"),
            FileError::Io { reason } | FileError::OpenElsewhere { reason } => write!(f, "{reason}"),
            FileError::NotEnoughMemory { reason } => write!(f, "not enough memory: {reason}"),
        }
    }
}

impl From<projfile::Error> for FileError {
    fn from(e: projfile::Error) -> FileError {
        match e {
            projfile::Error::NotAProject(reason) => FileError::NotAProject { reason },
            projfile::Error::Unsupported(reason) => FileError::Unsupported { reason },
            projfile::Error::Damaged(reason) => FileError::Damaged { reason },
            projfile::Error::Io(reason) => FileError::Io { reason },
            projfile::Error::Memory(reason) => FileError::NotEnoughMemory { reason },
        }
    }
}

/// Something a project file holds that the app doesn't show (or shows otherwise than it is), and
/// how many. It is kept as it was all the same, and saving the project writes it back untouched.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SkippedPart {
    pub what: String,
    pub count: u32,
}

/// A project just opened: its name, its scenes, and what of it isn't shown (read-only, kept).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct OpenedProject {
    pub name: String,
    pub scenes: u32,
    pub skipped: Vec<SkippedPart>,
}

/// The file name for a project called `name` (`name.tsproj`, the characters a file name can't hold
/// made `_`).
#[uniffi::export]
pub fn project_file_name(name: String) -> String {
    projfile::file_name(&name)
}

/// Writes `bytes` to `path` whole: into a file beside it first, then over it, so that a failed save
/// leaves the old file as it was.
pub(crate) fn write_whole(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    write_whole_with(path, &mut |to| to.write_all(bytes))
}

/// Writes a file to `path` as [`write_whole`] does, `write` handing its bytes on as it makes them: a
/// big project's file is never held whole in memory for it.
pub(crate) fn write_whole_with(
    path: &std::path::Path,
    write: &mut dyn FnMut(&mut dyn std::io::Write) -> std::io::Result<()>,
) -> std::io::Result<()> {
    write_whole_keeping(path, None, write)
}

/// As [`write_whole_with`], the file that was at `path` kept as `kept`: moved there once the disk holds
/// the new one whole, just before that takes its place. (An app ended between the two leaves the one
/// kept.)
pub(crate) fn write_whole_keeping(
    path: &std::path::Path,
    kept: Option<&std::path::Path>,
    write: &mut dyn FnMut(&mut dyn std::io::Write) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".saving");
    write_through(&std::path::PathBuf::from(beside), path, kept, true, write)
}

/// Writes `bytes` to `path` through the file `beside` (a name of the caller's own), as
/// [`write_whole`] does but without waiting for the disk to hold it (for files written many at a
/// time, or a cache). A write that fails (the disk full) leaves nothing behind either.
pub(crate) fn write_beside(beside: &std::path::Path, path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    write_through(beside, path, None, false, &mut |to| to.write_all(bytes))
}

/// Has `write` write a file at `beside`, then moves it over `path` (`sync`: once the disk holds it), what
/// was there moved to `kept` first where one is named. A write that fails leaves nothing behind: never
/// part of a file taking room the disk hasn't got.
fn write_through(
    beside: &std::path::Path,
    path: &std::path::Path,
    kept: Option<&std::path::Path>,
    sync: bool,
    write: &mut dyn FnMut(&mut dyn std::io::Write) -> std::io::Result<()>,
) -> std::io::Result<()> {
    #[cfg(test)]
    let cut = CUT_SHORT.with(std::cell::Cell::get).is_some();
    let written = Beside::new(beside, sync).and_then(|mut to| {
        write(&mut to)?;
        to.done()?;
        // (one that can't be moved is written over, as ever)
        let kept = kept.filter(|kept| std::fs::rename(path, kept).is_ok());
        std::fs::rename(beside, path).inspect_err(|_| {
            if let Some(kept) = kept {
                let _ = std::fs::rename(kept, path);
            }
        })
    });
    // (as an app killed in mid-write leaves it: part of the file beside, the file as it was)
    #[cfg(test)]
    if cut {
        return written;
    }
    if written.is_err() {
        take_away(beside);
    }
    written
}

/// Takes away the part of a file at `beside` a failed write left. On Windows another program (one that
/// looks through new files) may hold it for a moment: tried again a few times then, and told in the log
/// where it stays.
fn take_away(beside: &std::path::Path) {
    let mut last = None;
    for _ in 0..6 {
        match std::fs::remove_file(beside) {
            Ok(()) => return,
            // (nothing was written: no folder to write in)
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => return,
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if let Some(e) = last {
        log::warn!("part of a file that couldn't be written stays at {}: {e}", beside.display());
    }
}

/// A file being written beside the one whose place it takes. The disk is waited for a little at a
/// time (see [`COPY_FLUSH`]) when it is to hold the file before it is moved.
pub(crate) struct Beside {
    file: std::io::BufWriter<std::fs::File>,
    sync: bool,
    written: u64,
    held: u64,
    #[cfg(test)]
    cut: Option<usize>,
}

impl Beside {
    pub(crate) fn new(at: &std::path::Path, sync: bool) -> std::io::Result<Beside> {
        Ok(Beside {
            file: std::io::BufWriter::with_capacity(256 << 10, std::fs::File::create(at)?),
            sync,
            written: 0,
            held: 0,
            #[cfg(test)]
            cut: CUT_SHORT.with(std::cell::Cell::take),
        })
    }

    /// All of it is written: the disk holds it (when it is to).
    pub(crate) fn done(mut self) -> std::io::Result<()> {
        std::io::Write::flush(&mut self.file)?;
        #[cfg(test)]
        if self.cut.is_some() {
            return Err(std::io::Error::other("cut short"));
        }
        if self.sync { self.file.get_ref().sync_all() } else { Ok(()) }
    }

    /// Fails as a test wants it to, what still goes in written: the app killed after so many bytes,
    /// or a disk with only so many left.
    #[cfg(test)]
    fn tried(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        let full = std::io::Error::new(std::io::ErrorKind::StorageFull, "No space left on device");
        let room = NO_SPACE.with(std::cell::Cell::get);
        let limits = [(self.cut, std::io::Error::other("cut short")), (room, full)];
        for (most, e) in limits {
            let left = most.map(|most| most.saturating_sub(self.written as usize));
            if let Some(left) = left.filter(|left| *left < bytes.len()) {
                self.file.write_all(bytes.get(..left).unwrap_or(bytes))?;
                self.file.flush()?;
                self.written += left as u64;
                return Err(e);
            }
        }
        Ok(())
    }
}

impl std::io::Write for Beside {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        #[cfg(test)]
        self.tried(bytes)?;
        let n = std::io::Write::write(&mut self.file, bytes)?;
        self.written += n as u64;
        if self.sync && self.written - self.held >= COPY_FLUSH {
            std::io::Write::flush(&mut self.file)?;
            self.file.get_ref().sync_data()?;
            self.held = self.written;
        }
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::Write::flush(&mut self.file)
    }
}

#[cfg(test)]
thread_local! {
    /// The next [`write_whole`] on this thread cut short after this many bytes (tests).
    pub(crate) static CUT_SHORT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// Every write through a file beside on this thread finds the disk full after this many bytes
    /// (tests).
    pub(crate) static NO_SPACE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Copies `from` (a file, or a folder and all it holds) to `to` whole: into a place beside `to`
/// first, then over it, so that a copy cut short (the disk full, the app gone) leaves no half-made
/// file where the user put it, and whatever was there as it was.
pub fn copy_whole(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    fn copy_all(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
        if from.is_dir() {
            std::fs::create_dir_all(to)?;
            for e in std::fs::read_dir(from)? {
                let e = e?;
                copy_all(&e.path(), &to.join(e.file_name()))?;
            }
            Ok(())
        } else {
            std::fs::copy(from, to)?;
            // (flushed through a handle that may write: Windows refuses it through a read-only one)
            std::fs::OpenOptions::new().write(true).open(to)?.sync_all()
        }
    }
    put_whole(to, |beside| copy_all(from, beside).map(|()| true)).map(|_| ())
}

/// How much of a file [`copy_whole_while`] copies between two looks.
const COPY_BLOCK: usize = 1 << 20;

/// How much it copies before it waits for the disk to hold it: a slow disk is waited for a little
/// at a time, not for all of the file once its last byte is handed over.
const COPY_FLUSH: u64 = 32 << 20;

/// Copies the file `from` to `to` whole, as [`copy_whole`] does, `go_on` asked before each block
/// how far it is (0 to 1), and once more before the copy takes its name. Whether it was copied:
/// once `go_on` says no, nothing is left of it, and whatever was at `to` stays as it was.
pub fn copy_whole_while(
    from: &std::path::Path,
    to: &std::path::Path,
    mut go_on: impl FnMut(f32) -> bool,
) -> std::io::Result<bool> {
    use std::io::{Read, Write};
    put_whole(to, |beside| {
        let mut read = std::fs::File::open(from)?;
        let size = read.metadata()?.len().max(1);
        let mut write = std::fs::File::create(beside)?;
        let mut block = vec![0u8; COPY_BLOCK];
        let (mut done, mut held) = (0u64, 0u64);
        loop {
            if !go_on((done as f32 / size as f32).min(1.0)) {
                return Ok(false);
            }
            let n = match read.read(&mut block) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            write.write_all(block.get(..n).unwrap_or(&block))?;
            done += n as u64;
            #[cfg(test)]
            if NO_SPACE.with(std::cell::Cell::get).is_some_and(|room| room as u64 <= done) {
                return Err(std::io::Error::new(std::io::ErrorKind::StorageFull, "No space left on device"));
            }
            if done - held >= COPY_FLUSH {
                write.sync_data()?;
                held = done;
            }
        }
        write.sync_all()?;
        Ok(go_on(1.0))
    })
}

/// Has `make` make a file (or folder) beside `to`, then puts it in `to`'s place. Whether it did:
/// when `make` fails or says no, nothing is left of it, and whatever was at `to` stays as it was.
fn put_whole(
    to: &std::path::Path,
    make: impl FnOnce(&std::path::Path) -> std::io::Result<bool>,
) -> std::io::Result<bool> {
    let mut beside = to.as_os_str().to_owned();
    beside.push(".saving");
    let beside = std::path::PathBuf::from(beside);
    let gone = |p: &std::path::Path| if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    let _ = gone(&beside);
    let put = make(&beside).and_then(|made| {
        if !made {
            return Ok(false);
        }
        // a folder can't be renamed over another: the old one goes first
        if beside.is_dir() && to.exists() {
            gone(to)?;
        }
        std::fs::rename(&beside, to).map(|()| true)
    });
    if !matches!(put, Ok(true)) {
        let _ = gone(&beside);
    }
    put
}

/// Milliseconds since 1970, UTC.
pub(crate) fn unix_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Seconds since 1970, UTC.
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// What the system said of the device's memory (bytes), as far as it said.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MemoryFacts {
    pub(crate) total: Option<u64>,
    pub(crate) available: Option<u64>,
    /// The most the system means the app to take.
    pub(crate) app: Option<u64>,
}

impl MemoryFacts {
    /// As the system says them itself, where it does (Android and Linux).
    pub(crate) fn read() -> MemoryFacts {
        MemoryFacts { total: editor::memory_total(), available: editor::memory_available(), app: None }
    }

    /// The budget of the pictures unpacked (see `editor::ahead::pictures_budget`), within what is
    /// free (see [`MemoryFacts::fitted`]).
    fn pictures_budget(&self) -> u64 {
        self.fitted(self.whole_pictures_budget())
    }

    fn whole_pictures_budget(&self) -> u64 {
        editor::ahead::pictures_budget(self.total, self.available, self.app)
    }

    /// The device's memory the GPU's budgets are made from: as told, else as the system says.
    pub(crate) fn gpu_total(&self) -> Option<u64> {
        self.total.or_else(editor::memory_total)
    }

    /// The most bytes the shown clip's symbol frames take on the GPU at once (see
    /// `tooncraft_gpu::frames_budget_for`): half on a device short of memory; within what is free.
    fn gpu_frames_budget(&self) -> u64 {
        self.fitted(self.whole_gpu_frames_budget())
    }

    fn whole_gpu_frames_budget(&self) -> u64 {
        let budget = tooncraft_gpu::frames_budget_for(self.gpu_total());
        if tooncraft_gpu::short_of_memory(self.gpu_total(), self.available) { budget / 2 } else { budget }
    }

    /// The render thread's budgets on the GPU (see `tooncraft_gpu::budgets_for`), within what is
    /// free.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn gpu_budgets(&self) -> tooncraft_gpu::Budgets {
        let whole = self.whole_gpu_budgets();
        let layers = self.fitted(whole.layers);
        tooncraft_gpu::Budgets {
            layers,
            unshown: self.fitted(whole.unshown).min(layers / 4),
            nested: self.fitted(whole.nested),
            composite: self.fitted(whole.composite),
        }
    }

    fn whole_gpu_budgets(&self) -> tooncraft_gpu::Budgets {
        tooncraft_gpu::budgets_for(self.gpu_total(), self.available)
    }

    /// The most bytes of symbol frames drawn on the processor kept at once (see
    /// `editor::symbols_ahead::processor_budget_for`), within what is free.
    fn processor_frames_budget(&self) -> u64 {
        self.fitted(self.whole_processor_frames_budget())
    }

    fn whole_processor_frames_budget(&self) -> u64 {
        editor::symbols_ahead::processor_budget_for(self.gpu_total())
    }

    /// The most bytes of pictures the undo history keeps in memory (see
    /// `editor::undo_budget_for`), within what is free: past it they go to files.
    pub(crate) fn undo_budget(&self) -> u64 {
        self.fitted(self.whole_undo_budget())
    }

    fn whole_undo_budget(&self) -> u64 {
        editor::undo_budget_for(editor::budget_memory(self.gpu_total(), usize::BITS))
    }

    /// The most bytes of effects' pictures kept for frames out of sight (see
    /// `editor::kept_effects_budget_for`), within what is free.
    pub(crate) fn effects_budget(&self) -> u64 {
        self.fitted(self.whole_effects_budget())
    }

    fn whole_effects_budget(&self) -> u64 {
        editor::kept_effects_budget_for(editor::budget_memory(self.gpu_total(), usize::BITS))
    }

    /// The most bytes of videos' decoded pictures kept, whatever Settings' Video Decoding Memory
    /// Usage allows: its usual level's ([`video::DEFAULT_BUDGET`]), within what is free; no limit
    /// where the system doesn't say what is free.
    pub(crate) fn video_fit(&self) -> usize {
        match self.budgets_room() {
            Some(_) => usize::try_from(self.fitted(video::DEFAULT_BUDGET as u64)).unwrap_or(usize::MAX),
            None => usize::MAX,
        }
    }

    /// All the budgets of what is kept to draw quicker, as made from the device's whole memory:
    /// the GPU's layers, composite and symbol frames (laid and kept), the symbol frames drawn on
    /// the processor, the pictures unpacked, the undo history's pictures, the effects' kept and
    /// the videos' decoded pictures.
    pub(crate) fn whole_budgets_sum(&self) -> u64 {
        let gpu = self.whole_gpu_budgets();
        [
            gpu.layers,
            gpu.composite,
            gpu.nested,
            self.whole_gpu_frames_budget(),
            self.whole_processor_frames_budget(),
            self.whole_pictures_budget(),
            self.whole_undo_budget(),
            self.whole_effects_budget(),
            video::DEFAULT_BUDGET as u64,
        ]
        .iter()
        .fold(0u64, |sum, b| sum.saturating_add(*b))
    }

    /// The most all those budgets take together: [`FREE_SHARE`] of the memory free when the
    /// system last said (none where it didn't say).
    pub(crate) fn budgets_room(&self) -> Option<u64> {
        self.available.map(|free| u64::try_from(u128::from(free) * FREE_SHARE.0 / FREE_SHARE.1).unwrap_or(free))
    }

    /// `budget` (one of [`MemoryFacts::whole_budgets_sum`]'s) cut, as all of them are alike, so
    /// that together they take no more than [`MemoryFacts::budgets_room`]: a device with little
    /// free memory (a phone or small tablet with other apps open) never has a big project's
    /// pictures and textures take more than it has, and the system end the app.
    fn fitted(&self, budget: u64) -> u64 {
        let sum = self.whole_budgets_sum();
        match self.budgets_room() {
            Some(room) if sum > room && sum > 0 => {
                u64::try_from(u128::from(budget) * u128::from(room) / u128::from(sum)).unwrap_or(budget)
            }
            _ => budget,
        }
    }
}

/// The share of the memory free that what is kept to draw quicker may take, all of it together
/// (see [`MemoryFacts::fitted`]): the rest is the project's own, the interface's, the GPU driver's
/// and the system's.
pub(crate) const FREE_SHARE: (u128, u128) = (1, 2);

/// An editor on `project`, its symbol frames on the GPU within the budget `memory` gives, those
/// past it drawn on the processor within its own, ahead of need on a thread of their own (see
/// `editor::symbols_ahead`): the canvas never waits for them.
fn editor_within(project: Project, memory: &MemoryFacts) -> Editor {
    let mut e = Editor::new(project);
    e.set_symbol_frames_budget(Some(memory.gpu_frames_budget()));
    e.set_symbol_processor_budget(memory.processor_frames_budget());
    e.set_undo_budget(memory.undo_budget());
    e.set_effects_budget(memory.effects_budget());
    e.set_symbols_drawn_ahead(true);
    e
}

/// How many frames ahead of the one shown their pictures are unpacked while playing (a cut to a scene
/// of other drawings takes longer to unpack than three frames last), while they take no more than
/// half of what the unpacked pictures may with the frame's own: what is kept past that limit.
pub const PLAY_AHEAD: u32 = 12;

/// A project file is opened only when the memory free is at least this many times its size (its
/// pictures stay packed in memory as the file has them, beside the rest it reads).
pub const OPEN_SHARE: u64 = 2;

/// While a project is read, the heap may grow by this share of the memory free (see
/// `tooncraft_engine::memory::over_limit`): past it the read stops with "not enough memory", and
/// the symbols' first pictures are left to be drawn when shown.
pub const OPEN_HEAP_SHARE: (u64, u64) = (3, 5);

/// Reads the project file at `at` a piece at a time, never whole, within the memory free (`free`,
/// bytes, where known): one it can't hold [`OPEN_SHARE`] times over isn't tried, and while it is
/// read the heap may grow by [`OPEN_HEAP_SHARE`] of it (where it is counted), past which the read
/// stops cleanly. Opening a project and taking one into the Library both read this way.
pub(crate) fn read_project_within(at: &std::path::Path, free: Option<u64>) -> Result<projfile::Opened, FileError> {
    read_known_within(at, free).map(|read| read.opened)
}

/// As [`read_project_within`], with what the next save of the file starts from.
fn read_known_within(at: &std::path::Path, free: Option<u64>) -> Result<projfile::changes::Read, FileError> {
    within_free(at, free, || projfile::changes::read_known(at))
}

/// `read` done with the project file at `at` within the memory free (see [`read_project_within`]).
pub(crate) fn within_free<T>(
    at: &std::path::Path,
    free: Option<u64>,
    read: impl FnOnce() -> Result<T, projfile::Error>,
) -> Result<T, FileError> {
    let len = std::fs::metadata(at).map_or(0, |m| m.len());
    if let Some(free) = free
        && len > free / OPEN_SHARE
    {
        return Err(FileError::NotEnoughMemory {
            reason: format!("the project takes {} MB and the device has {} MB free", len.div_ceil(1 << 20), free >> 20),
        });
    }
    let limit = tooncraft_engine::memory::heap().zip(free).map(|(h, f)| h + f / OPEN_HEAP_SHARE.1 * OPEN_HEAP_SHARE.0);
    tooncraft_engine::memory::set_heap_limit(limit);
    let read = read().map_err(FileError::from);
    tooncraft_engine::memory::set_heap_limit(None);
    read
}

/// The system's level of "short of memory" from which the app is out of sight (its interface
/// hidden, then in the background): see [`Session::trim_memory`].
pub const OUT_OF_SIGHT: u32 = 20;

/// How many undo steps' pictures are moved to files at a time, the session held meanwhile, when
/// the app goes out of sight.
const UNDO_STORED_AT_ONCE: usize = 4;

/// Has the allocator hand the memory freed back to the system, where it keeps it otherwise
/// (Android: what a burst of frees leaves stays counted as the app's until it is asked for).
fn give_back_freed_memory() {
    #[cfg(target_os = "android")]
    counted_heap::give_back();
}

/// On Android the heap is counted for [`OPEN_HEAP_SHARE`]: the system ends an app that takes
/// more than the device has, or its allocator gives up, without a word.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod counted_heap {
    use std::alloc::{GlobalAlloc, Layout, System};

    /// The system allocator's option that has it give back all it holds free (`M_PURGE`).
    const PURGE: std::ffi::c_int = -101;

    unsafe extern "C" {
        fn mallopt(option: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
    }

    /// Has the system's allocator give its free memory back to the system.
    pub(super) fn give_back() {
        // SAFETY: `mallopt` takes two numbers and touches nothing of ours; an option the system
        // doesn't know is refused with 0.
        let _ = unsafe { mallopt(PURGE, 0) };
    }

    struct Counted;

    // SAFETY: each call is the system allocator's own, with the caller's arguments; only a count
    // is kept beside it.
    unsafe impl GlobalAlloc for Counted {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            // SAFETY: as the caller promises for `layout`.
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                tooncraft_engine::memory::heap_took(layout.size());
            }
            p
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            // SAFETY: as the caller promises for `layout`.
            let p = unsafe { System.alloc_zeroed(layout) };
            if !p.is_null() {
                tooncraft_engine::memory::heap_took(layout.size());
            }
            p
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: `ptr` came from this allocator with `layout`, as the caller promises.
            unsafe { System.dealloc(ptr, layout) };
            tooncraft_engine::memory::heap_gave(layout.size());
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // SAFETY: as the caller promises for `ptr`, `layout` and `new_size`.
            let p = unsafe { System.realloc(ptr, layout, new_size) };
            if !p.is_null() {
                tooncraft_engine::memory::heap_gave(layout.size());
                tooncraft_engine::memory::heap_took(new_size);
            }
            p
        }
    }

    #[global_allocator]
    static COUNTED: Counted = Counted;
}

pub(crate) struct State {
    pub(crate) editor: Editor,
    /// Vector layers' pictures at the view's scale.
    pub(crate) sharp: sharp::SharpVectors,
    touches: touch::Touches,
    /// The window drawn into (Android), in pixels.
    pub(crate) window_size: (u32, u32),
    pub(crate) reconfigure: bool,
    /// The render thread's turn at the window: a window attached or let go of starts the next, and
    /// a render thread draws only while its own is the current one (see `render_turns`).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) render_turn: u64,
    /// The revision last drawn into the window.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) drawn: u64,
    /// How many pictures had been unpacked when the screen was last drawn (one unpacked since: it
    /// is drawn again, in place of the clear one shown meanwhile).
    pub(crate) unpacked_seen: u64,
    /// How many symbols' frames had been drawn ahead when the screen was last drawn for them.
    pub(crate) ahead_seen: u64,
    /// How many pictures behind an open symbol had been made on their thread when the screen was
    /// last drawn for one.
    pub(crate) context_seen: u64,
    /// What the system said of the device's memory (see [`Session::set_memory`]).
    pub(crate) memory: MemoryFacts,
    /// How often unpacking a picture had been refused for want of memory when the screen was last
    /// drawn (more since: a notice says so).
    pub(crate) refusals_seen: u64,
    /// How many pictures moved out of memory couldn't be read back when the screen was last drawn
    /// (more since: the log says so).
    pub(crate) lost_seen: u64,
    /// How many projects have been opened (each open's frames tell which open they show).
    pub(crate) opens: u64,
    /// The project file the open project was opened from, and the project as it was last read or
    /// saved there (to save only what changed).
    file: Option<std::path::PathBuf>,
    /// That file held against the app's other windows, for as long as it is saved to.
    hold: Option<held::Hold>,
    saved: Option<(Project, EditState)>,
    /// Settings Info's Storage Usage and Cache Usage as last measured on the disk (with the
    /// session let go of: see [`Session::settings_measure`]).
    pub(crate) info_sizes: Option<settings_api::InfoSizes>,
    /// The folder the brush library is kept in.
    pub(crate) brush_dir: Option<std::path::PathBuf>,
    /// The brush library as last read or kept there: what this window changed since is what it
    /// writes (another window may keep its brushes there too).
    pub(crate) brushes_kept: brushes::BrushLibrary,
    /// The folder imported fonts are kept in.
    pub(crate) font_dir: Option<std::path::PathBuf>,
    /// The colour picker's palettes and page, and where they are kept.
    pub(crate) picker: colour_api::Picker,
    /// The settings folder, the last queued snapshot and its serial background writer.
    pub(crate) settings_dir: Option<std::path::PathBuf>,
    pub(crate) kept_settings: Option<settings::AppSettings>,
    pub(crate) settings_writer: Option<Arc<settings_writer::Writer<settings::AppSettings>>>,
    /// Settings' preferences (those the editor uses are handed to it), the keyboard's shortcuts,
    /// the tab Settings shows, and the shortcut waiting for its keys.
    pub(crate) prefs: settings::Prefs,
    pub(crate) keymap: keys::Keymap,
    pub(crate) settings_tab: u32,
    pub(crate) recording: Option<Shortcut>,
    /// The alert after keys were refused while recording (another shortcut has them), for the
    /// interface to take.
    pub(crate) keys_refused: Option<settings_api::SettingsOutcome>,
    /// The easing popover's Copy: the curve kept to paste.
    pub(crate) copied_easing: Option<tooncraft_engine::easing::Easing>,
    /// The export settings the app keeps, and the open export.
    pub(crate) export_prefs: export::ExportPrefs,
    pub(crate) export: export_api::ExportState,
    /// What the speakers play, kept in step with playback.
    pub(crate) sound: sound::SoundSync,
    /// What the interface was last told of as playback stepped (see [`Session::tick`]).
    pub(crate) follow: playback_steps::Follow,
    /// The movie decoder and what it keeps coming.
    pub(crate) media: video_api::Media,
    /// The import under way (or over, until what it did is told).
    pub(crate) import: Option<std::sync::Arc<media_import::Job>>,
    /// The rows being rasterized or merged on a thread of their own (see `rasterize_job`).
    pub(crate) rasterize: Option<std::sync::Arc<rasterize_job::Job>>,
    /// The reminder to back the open project up, and its count of minutes.
    pub(crate) backup: backup::Reminder,
    /// When the open project's next save is due.
    pub(crate) autosave: autosave::Autosave,
    /// Where the pen is for the brush's outline (drawing or hovering).
    pub(crate) cursor: appearance::CursorState,
    /// The quick guides already shown, and the one showing.
    pub(crate) guides: quick_guides::Guides,
    /// The chosen pixel layer's place as a transform press began (to tell its first move).
    pub(crate) transform_probe: Option<(usize, usize, tooncraft_engine::transform::Transform)>,
    /// Saves failing, to tell the user once.
    pub(crate) save_watch: SaveWatch,
    /// What the open project's open found beside its file that isn't in it, and whether it was told.
    pub(crate) found: Option<(put_aside::Found, bool)>,
    /// No GPU device made for the canvas, to tell the user once (Android).
    pub(crate) canvas_watch: canvas_trouble::CanvasWatch,
    /// How often the system has said it is short of memory: the render thread lets go of what the
    /// GPU keeps only to draw quicker each time it changes (Android).
    pub(crate) gpu_trims: u64,
    /// The interface's factor as last worked out (Automatic's, for the size keys to step from).
    pub(crate) interface_factor: f32,
    /// The plugins, told what changes and offered keys the app's own don't use.
    pub(crate) plugins: Option<Arc<plugins::Plugins>>,
}

impl State {
    /// The chosen layer on the current frame, if it is a pixel layer and nothing is selected: its
    /// row, its place in the drawing and its transform.
    pub(crate) fn pixel_layer_place(&self) -> Option<(usize, usize, tooncraft_engine::transform::Transform)> {
        let e = &self.editor;
        if e.has_selection() {
            return None;
        }
        let (row, index) = (e.selected_layer(), e.selected_drawing_layer());
        let drawing = e.clip()?.layers.get(row)?.drawings.iter().find(|d| d.covers(e.frame()))?;
        let layer = drawing.layers.get(index).filter(|l| l.is_pixel())?;
        Some((row, index, layer.transform))
    }
}

pub(crate) struct Shared {
    pub(crate) state: Mutex<State>,
    pub(crate) wake: Condvar,
    started: Instant,
    /// Held through each save of the project, so that saves never overlap; it keeps what the last
    /// save (or the open) hands the next: the pictures packed and what is known of the file, so that
    /// the next packs again only what was painted since and writes only what changed.
    pub(crate) saving: Mutex<Option<changes::LastSave>>,
    /// How far the save under way is, in thousandths (see [`Session::leaving_text`]).
    pub(crate) save_done: std::sync::atomic::AtomicU32,
    /// The timeline's pictures asked for and made (see [`pictures`]), and the worker's wake-up.
    pub(crate) pictures: Mutex<pictures::Pictures>,
    pub(crate) pictures_wake: Condvar,
    /// The slow frames seen (for the log).
    pub(crate) slow: Mutex<SlowFrames>,
    /// The open of a project whose frame was last drawn (see [`State::opens`]).
    drawn_opens: std::sync::atomic::AtomicU64,
    /// The latest render turn whose window has shown a frame (see [`Session::canvas_cover`]).
    shown_turn: canvas_cover::ShownTurn,
    /// The canvas's GPU device kept from its last window for the next (see [`gpu_keep`]).
    gpu_keep: gpu_keep::GpuKeep,
    /// What the interface shows open, as last told (for the log).
    pub(crate) shown: Mutex<applog::interface::Shown>,
    /// What the GPU holds, as last told (for the log).
    pub(crate) gpu_memory: Mutex<applog::gpu_memory::GpuMemoryWatch>,
    /// The last frame's times: holding the session, making its pictures away from it, and
    /// sending and drawing it.
    last_frame: Mutex<FrameTimes>,
    /// Pointer moves that came while the session was held elsewhere (a frame being gathered),
    /// taken in by the next to hold it, in order (see [`take_moves`]): the interface's thread
    /// never waits on a frame for a move. Each with when it came (the session's clock), and how
    /// long before that its event came (ms; see [`applog::stroke_lag::event_age_ms`]).
    moves: Mutex<Vec<(PointerEvent, f64, f32)>>,
    /// The system's latest guesses of where a pointer goes next, waiting with the moves to be
    /// taken in after them.
    predicted: Mutex<Option<Guesses>>,
    /// The canvas's own thread draws its frames (see [`Session::attach_window`]): while a stroke
    /// is laid, the pen's moves and guesses wait for the next frame to take them in, all of them
    /// at once, so the interface's thread never falls behind a pen however fast it sends (see
    /// [`moves_wait_for_frames`]).
    pub(crate) frames_take_moves: std::sync::atomic::AtomicBool,
    /// A brush, eraser or smudge stroke is being laid, as last seen.
    pub(crate) painting: std::sync::atomic::AtomicBool,
    /// When (the session's clock) a held pointer or a resting pen is next due to do something, as
    /// last worked out: told while the session is held elsewhere (see [`Session::touch_due`]).
    pub(crate) touch_due_at: Mutex<Option<f64>>,
    /// The GPU the canvas last drew on: exports smooth their frames on it.
    pub(crate) export_gpu: Mutex<Option<export_frames::ExportGpu>>,
    /// What the frames make of the stroke under way, for its line in the log (told of its samples
    /// as they are taken in, of the frames as they are gathered and shown).
    pub(crate) stroke_lag: Arc<Mutex<applog::stroke_lag::StrokeLag>>,
}

/// The system's guesses of where a pointer goes next: its id, kind and places (with pressures).
type Guesses = (u64, PointerKind, Vec<(Vec2, f32)>);

/// A frame's times (see [`Session::last_frame_times`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTimes {
    pub held: std::time::Duration,
    pub worked: std::time::Duration,
    pub drawn: std::time::Duration,
}

impl Shared {
    /// A frame gathered as `g` (the session held for it) and then sent and drawn in `drawn`: a
    /// slow one goes in the log (see [`SlowFrames`]). When it shows on the screen isn't told here
    /// (see [`Shared::frame_shown`]).
    pub(crate) fn frame_took(&self, g: &Gathered, drawn: std::time::Duration) {
        self.frame_shown(g, drawn, None);
    }

    /// [`Shared::frame_took`], the frame showing on the screen as `on_screen` says, where that is
    /// known (for the stroke's line: see `applog::stroke_lag`).
    pub(crate) fn frame_shown(
        &self,
        g: &Gathered,
        drawn: std::time::Duration,
        on_screen: Option<applog::on_screen::OnScreen>,
    ) {
        self.drawn_opens.store(g.opens, std::sync::atomic::Ordering::Release);
        // (the stroke under way's samples it shows, and its time from gathering to shown; the end
        // of one whose pen has lifted, told where it took long)
        let late = self.stroke_lag.lock().shown(self.now(), g.began.elapsed(), on_screen);
        if let Some(ms) = late {
            applog::input::end_showed_late(ms);
        }
        *self.last_frame.lock() = FrameTimes { held: g.took, worked: g.worked, drawn };
        let line = self.slow.lock().look(g.took, drawn, g);
        if let Some(line) = line {
            applog::note_with(log::Level::Warn, "slow frame", SLOW_FRAMES, &line);
            // with the touches' last presses and lifts (see `applog::touch_ring`)
            applog::touch_ring::write("with a slow frame");
        }
        // (and what a stroke that lagged asked for, the session let go)
        applog::touch_ring::write_wanted();
        // what it showed, for the run's worst moments; a slow one among them?
        applog::worst::shown(g.about);
        let total = g.took + g.worked + drawn;
        if total >= SLOW_FRAME {
            let ms = u64::try_from(total.as_millis()).unwrap_or(u64::MAX);
            applog::worst::offer(ms, applog::worst::Moment::Canvas, || self.canvas_moment(g, drawn));
        }
    }

    /// What the app was doing in the slow frame `g` (drawn in `drawn`), for the run's worst
    /// moments: where its time went, the tool and brush in hand (if the session is free to say),
    /// what it showed, the effects it made and how hot the device ran.
    fn canvas_moment(&self, g: &Gathered, drawn: std::time::Duration) -> String {
        let brush = self.state.try_lock().and_then(|st| applog::interface::brush_in_hand(&st.editor));
        let mut doing = format!(
            "{} ms gathering, {} ms making its pictures, {} ms drawing; {}",
            g.took.as_millis(),
            g.worked.as_millis(),
            drawn.as_millis(),
            g.about.doing(brush.as_deref(), Some(g.pictures()))
        );
        if let Some(effects) = applog::frame_costs::effects_said(&g.effects) {
            doing.push_str("; ");
            doing.push_str(&effects);
        }
        applog::worst::with_heat(doing)
    }
}

impl Shared {
    /// A frame drawn with `renderer` on `device`: what the GPU holds goes in the log at first and
    /// as it changes (looked at once a second at most).
    pub(crate) fn gpu_memory_look(&self, renderer: &Renderer, device: &wgpu::Device) {
        let line = self.gpu_memory.lock().look(Instant::now(), || applog::gpu_memory::GpuMemory::of(renderer, device));
        if let Some(line) = line {
            applog::note_with(log::Level::Info, "gpu memory", applog::gpu_memory::GPU_MEMORY, &line);
        }
    }
}

impl Shared {
    pub(crate) fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }
}

/// One project open in an app.
#[derive(uniffi::Object)]
pub struct Session {
    shared: Arc<Shared>,
    /// Made for a plugin calling the app's own methods (`app.canvas.<method>`): its changes tell
    /// the plugins nothing, as no plugin's own change does.
    by_plugin: bool,
    #[cfg(target_os = "android")]
    thread: std::sync::Mutex<Option<render_turns::RenderThread>>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").finish_non_exhaustive()
    }
}

impl Session {
    /// The session over `shared`, for a plugin calling the app's own methods on it
    /// (`app.canvas.<method>`): no render thread of its own.
    pub(crate) fn over(shared: Arc<Shared>) -> Session {
        Session {
            shared,
            by_plugin: true,
            #[cfg(target_os = "android")]
            thread: std::sync::Mutex::new(None),
        }
    }

    /// The last frame drawn's times (to measure: the log tells slow ones).
    pub fn last_frame_times(&self) -> FrameTimes {
        *self.shared.last_frame.lock()
    }

    /// What the symbol clips' frames kept take (to measure; see `SymbolPictures::frames_memory`).
    pub fn symbol_frames_memory(&self) -> tooncraft_engine::symbol::FramesMemory {
        self.edit(|e| e.symbol_frames_memory())
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut st = self.shared.state.lock();
        self.held(&mut st, f)
    }

    /// `f` with the session held (`st`): the moves waiting taken in first, what follows every
    /// change after.
    fn held<T>(&self, st: &mut State, f: impl FnOnce(&mut State) -> T) -> T {
        // (a stroke's moves waiting for the canvas's frame are left to it: asked what to show, the
        // interface's thread never paints them; a pointer's own events and the clock take them
        // first, in order)
        if !moves_wait_for_frames(&self.shared) {
            take_moves(&self.shared, st);
        }
        let out = f(st);
        self.shared.painting.store(st.editor.painting(), std::sync::atomic::Ordering::Release);
        // the plugins told what changed (a plugin's own change tells nothing)
        if let Some(plugins) = st.plugins.clone() {
            if self.by_plugin {
                plugins.seen(st);
            } else {
                plugins.notice_changes(st);
            }
            // the area round the canvas as a plugin colours it
            let surround = plugins.look_now().surround;
            st.editor.set_surround_override(surround);
            // the app's own features' values plugins hold
            st.editor.set_held(plugins.held_now());
        }
        let scrub = st.prefs.on(settings::Pref::ScrubbingAudio);
        let State { sound, editor, .. } = &mut *st;
        sound.sync(editor, scrub, self.shared.now());
        video_api::Media::keep(st, &Arc::downgrade(&self.shared));
        self.shared.wake.notify_all();
        out
    }

    fn edit<T>(&self, f: impl FnOnce(&mut Editor) -> T) -> T {
        self.with(|st| f(&mut st.editor))
    }

    /// [`Session::pointer`], its event `age` ms before it came (see
    /// [`applog::stroke_lag::event_age_ms`]); what the log's ring of touches waits to write is
    /// written once the session is let go.
    fn pointer_aged(&self, event: PointerEvent, age: f32) -> Option<TouchOutcome> {
        let now = self.shared.now();
        if event.phase == Phase::Move {
            let Some(mut st) = self.shared.state.try_lock() else {
                self.shared.moves.lock().push((event, now, age));
                return None;
            };
            return self.held(&mut st, |st| {
                take_moves(&self.shared, st);
                pointer_held(&self.shared, st, now, (now, age), event)
            });
        }
        // (a lift: how much of its stroke is still to be laid, for the stroke's line)
        let moves = &self.shared.moves;
        let lift = event.phase == Phase::Up;
        let queued = if lift { moves.lock().iter().filter(|(e, ..)| e.id == event.id).count() } else { 0 };
        let outcome = self.with(|st| {
            let queued = queued + st.editor.samples_unlaid();
            // (after the moves before it, those waiting for the frame too)
            take_moves(&self.shared, st);
            if lift {
                self.shared.stroke_lag.lock().lifting(event.id, now, queued);
            }
            let outcome = pointer_held(&self.shared, st, now, (now, age), event);
            // (a lift that left nothing to show: no frame comes for it)
            if lift && st.drawn == st.editor.revision() {
                self.shared.stroke_lag.lock().nothing_to_show();
            }
            outcome
        });
        applog::touch_ring::write_wanted();
        outcome
    }

    /// `f` on the editor for shortcut `s` a person ran: the plugins stepping in on it told first,
    /// one replacing it doing it in its place (false then; the app's own runs later if the plugin
    /// lets it go ahead).
    fn by_person(&self, s: Shortcut, f: impl FnOnce(&mut Editor) -> bool) -> bool {
        let plugins = self.plugins();
        if plugins.as_ref().is_some_and(|p| !p.dispatch(s)) {
            return false;
        }
        let done = self.edit(f);
        if let Some(plugins) = plugins {
            plugins.command_done(s);
        }
        done
    }

    /// Draws the canvas into `target` (`size` pixels) with `renderer`, over the surround colour;
    /// the commands are returned to be submitted before the interface drawn over them. The session
    /// is held only to take what the frame's heavy pictures are made from and to gather it (see
    /// [`gather_away`]); a frame whose pictures came short is gathered again at once.
    pub fn render(
        &self,
        renderer: &mut Renderer,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        size: (u32, u32),
    ) -> wgpu::CommandBuffer {
        let time = self.shared.started.elapsed().as_secs_f32();
        self.shared.state.lock().sharp.set_target(size, renderer.sharp_sending());
        let mut gathered = gather_away(&self.shared, time, |_| true);
        if gathered.as_ref().is_some_and(|(_, current)| !current) {
            gathered = gather_away(&self.shared, time, |_| true);
        }
        let gathered = match gathered {
            Some((g, _)) => g,
            None => {
                let mut st = self.shared.state.lock();
                self.shared.stroke_lag.lock().gathered(st.editor.samples_unlaid(), false);
                gather(&mut st, time)
            }
        };
        let started = Instant::now();
        let commands = paint(&gathered, renderer, device, queue, target, size);
        self.shared.frame_took(&gathered, started.elapsed());
        self.shared.gpu_memory_look(renderer, device);
        self.set_export_gpu(device, queue);
        commands
    }

    /// Exports smooth their frames on `device` (the canvas's, as [`Session::render`] tells it
    /// itself): none told, on the processor.
    pub fn set_export_gpu(&self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let gpu = export_frames::ExportGpu { device: device.clone(), queue: queue.clone(), watch: None };
        *self.shared.export_gpu.lock() = Some(gpu);
    }
}

impl Session {
    /// Whether symbol layers' frames are composited on the GPU (the default) or drawn on the
    /// processor as an export draws them: for comparing the two.
    pub fn set_gpu_symbols(&self, on: bool) {
        self.edit(|e| e.set_gpu_symbols(on));
    }

    /// Whether symbol layers past the GPU's budget are drawn ahead on a thread of their own, a
    /// frame showing what is made meanwhile (as they are unless told otherwise; off: the canvas
    /// draws them itself): for measuring.
    pub fn set_symbols_drawn_ahead(&self, on: bool) {
        self.edit(|e| e.set_symbols_drawn_ahead(on));
    }

    /// The memory free now (bytes): the least of what the system says now and what it last told.
    fn memory_free(&self) -> Option<u64> {
        let told = self.with(|st| st.memory.available);
        match (editor::memory_available(), told) {
            (Some(now), Some(told)) => Some(now.min(told)),
            (now, told) => now.or(told),
        }
    }

    /// Opens what was read, from a file if it came from one (saving goes back there).
    fn open_read(&self, opened: projfile::Opened, file: Option<(changes::LastSave, held::Hold)>) -> OpenedProject {
        let (mut last, hold) = file.unzip();
        let file = last.as_ref().map(|l| l.path.clone());
        let found = last.as_mut().and_then(|l| l.found.take());
        // (a save under way ends first; none begins until the project is there)
        let mut saving = self.shared.saving.lock();
        *saving = last;
        let report = OpenedProject {
            name: opened.project.name.clone(),
            scenes: u32::try_from(opened.project.scenes.len()).unwrap_or(u32::MAX),
            skipped: opened
                .skipped
                .iter()
                .map(|(what, n)| SkippedPart { what: what.clone(), count: u32::try_from(*n).unwrap_or(u32::MAX) })
                .collect(),
        };
        applog::work::told(
            "open",
            false,
            &format!(
                "a project opened: {}\u{d7}{}, {} scenes{}",
                opened.project.width,
                opened.project.height,
                report.scenes,
                if opened.skipped.is_empty() { String::new() } else { format!(", not shown {:?}", opened.skipped) }
            ),
        );
        let now = self.shared.now();
        self.with(|st| {
            st.opens += 1;
            st.media.opened();
            // an import still under way was for the project left
            media_import::call_off(st);
            rasterize_job::call_off(st);
            st.editor.open(opened.project, &opened.state);
            st.saved = file.is_some().then(|| (st.editor.project.clone(), st.editor.edit_state()));
            // the pictures likeliest wanted unpacked ahead, on worker threads, within the budget
            // (what the project before held let go of by now)
            tooncraft_engine::unpack::unpack_soon(st.editor.pictures_ahead(tooncraft_engine::unpack::room()), false);
            st.autosave = autosave::Autosave::default();
            if file.is_some() {
                let revision = st.editor.heard_revision();
                st.autosave.open(now, revision);
            }
            st.file = file;
            st.hold = hold;
            st.found = found.map(|found| (found, false));
            let (clip, gate) = (st.editor.clip().map(|c| c.id), st.backup_gate(false));
            st.backup.open(opened.state.minutes_open, now, clip, gate);
        });
        drop(saving);
        report
    }
}

/// How long a save took: all of it, and the part the session was held (copying the project and
/// looking whether it changed), during which the screen can't be drawn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SaveTimes {
    pub(crate) whole: std::time::Duration,
    pub(crate) held: std::time::Duration,
    /// How many bytes it wrote.
    pub(crate) bytes: usize,
    /// How many pictures it packed anew (the rest as the save before packed them).
    pub(crate) packed: usize,
}

/// What the user is told when the open project can't be saved: once, at the first failure since it
/// last could be (each save after fails as quietly, the log aside, until one works again).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SaveTrouble {
    pub title: String,
    pub message: String,
    /// When leaving the project failed: the alert's other button, which leaves it without saving
    /// ([`Session::leave_unsaved`]), so a project whose saves keep failing never keeps the user in
    /// it. The alert's first button (OK) stays.
    pub leave: Option<String>,
}

/// The button of a failed leave's alert that leaves the project as it was last saved.
pub const LEAVE_UNSAVED: &str = "Leave Without Saving";

/// How long a save may draw thumbnails (the clip standing for the project aside, always drawn): what is
/// left waits for the next, or until the project is left (see [`finishing`]).
const THUMBNAILS_FOR: std::time::Duration = std::time::Duration::from_secs(2);
/// As [`THUMBNAILS_FOR`], for the save that leaving the project waits on.
const THUMBNAILS_FOR_LEAVING: std::time::Duration = std::time::Duration::from_secs(1);

/// The open project's file let go of as the editor is left: nothing saves over it any more, and
/// plugins listening are told it was left. What held it for this window.
fn let_go_of_file(st: &mut State) -> Option<held::Hold> {
    if st.file.is_some()
        && let Some(plugins) = &st.plugins
    {
        plugins.closed(&st.editor.project.file.project);
    }
    st.file = None;
    st.saved = None;
    st.backup.close();
    st.autosave.close();
    media_import::call_off(st);
    rasterize_job::call_off(st);
    st.hold.take()
}

/// Saves failing, and whether that has been told.
#[derive(Clone, Debug, Default)]
pub(crate) struct SaveWatch {
    /// Why the last save failed, while saves fail.
    failing: Option<String>,
    told: bool,
    /// The failure to tell came of leaving the project.
    leaving: bool,
}

impl SaveWatch {
    /// A save failed for `why` (`told` in the log: the file said by its kind alone).
    pub(crate) fn failed(&mut self, why: &str, told: &str) {
        if self.failing.is_none() {
            log::error!("the project couldn't be saved: {told} (told once; it is tried again with each save)");
        }
        self.failing = Some(why.to_owned());
    }

    /// A save worked: a failure after is told again.
    pub(crate) fn saved(&mut self) {
        if self.failing.take().is_some() {
            log::info!("the project saves again");
        }
        self.told = false;
        self.leaving = false;
    }

    /// Leaving the project was asked for and its save failed: why is told again, each time (a
    /// Projects button that seemed to do nothing, its reason told once already), with a way out.
    pub(crate) fn leave_failed(&mut self) {
        self.told = false;
        self.leaving = true;
    }

    /// What to tell, once a run of failures (and at each leave that fails).
    pub(crate) fn take(&mut self) -> Option<SaveTrouble> {
        let why = self.failing.as_ref().filter(|_| !self.told)?;
        self.told = true;
        let leaving = std::mem::take(&mut self.leaving);
        let message = if leaving {
            format!(
                "{why}\n\nYour changes stay open here and are saved again every 30 seconds. If the device is out \
                 of space, make room for them. {LEAVE_UNSAVED} closes the project as it was last saved: the \
                 changes since are lost."
            )
        } else {
            format!(
                "{why}\n\nYour changes stay open here and are saved again every 30 seconds. If the device is out \
                 of space, make room for them."
            )
        };
        Some(SaveTrouble {
            title: "The Project Couldn't Be Saved".to_owned(),
            message,
            leave: leaving.then(|| LEAVE_UNSAVED.to_owned()),
        })
    }
}

impl Session {
    /// [`Session::save`], saying how long it took when it wrote the file. A failure is kept for
    /// [`Session::save_trouble`].
    pub(crate) fn save_timed(&self) -> Result<Option<SaveTimes>, FileError> {
        self.save_drawing_for(THUMBNAILS_FOR)
    }

    /// As [`Session::save_timed`], thumbnails drawn for as long as `draw` at most.
    fn save_drawing_for(&self, draw: std::time::Duration) -> Result<Option<SaveTimes>, FileError> {
        let saved = self.save_timed_once(draw);
        self.save_is_at(0.0);
        match &saved {
            Ok(Some(_)) => self.shared.state.lock().save_watch.saved(),
            Ok(None) => {}
            Err(e) => {
                let mut st = self.shared.state.lock();
                let why = e.to_string();
                let told = match st.file.as_ref() {
                    Some(f) => applog::work::hidden(&why, &f.to_string_lossy()),
                    None => why.clone(),
                };
                st.save_watch.failed(&why, &told);
                let folder = st.file.as_ref().and_then(|f| f.parent()).map(std::path::Path::to_path_buf);
                drop(st);
                if let Some(folder) = folder {
                    applog::tell_free_space(&folder, "as a save failed");
                }
            }
        }
        saved
    }

    fn save_timed_once(&self, draw: std::time::Duration) -> Result<Option<SaveTimes>, FileError> {
        // one save at a time: a second waits for the first to end, then finds nothing changed
        let mut saving = self.shared.saving.lock();
        let started = Instant::now();
        let (path, project, state, minutes, given, counts, file_counts, place) = {
            let mut st = self.shared.state.lock();
            let Some(path) = st.file.clone() else { return Ok(None) };
            let now = (st.editor.project_to_keep(), st.editor.edit_state());
            // (only where the editor is changed: another frame looked at, another layer chosen)
            let place = st.saved.as_ref().is_some_and(|(p, _)| *p == now.0);
            if place && st.saved.as_ref().is_some_and(|(_, state)| *state == now.1) {
                return Ok(None);
            }
            // never a project with nothing drawn over a file with drawings, unless the user emptied it
            let counts = save_guard::Counts::of(&now.0);
            let file_counts = st.saved.as_ref().map(|(p, _)| save_guard::Counts::of(p));
            // (undoing every step empties it by their hand too: the steps wait to be redone)
            let worked = st.editor.can_undo() || st.editor.can_redo();
            if let Some(refused) = save_guard::refused(counts, file_counts, worked) {
                applog::work::told(
                    "save",
                    true,
                    &format!(
                        "the save was refused: {} now, the file {}",
                        counts.line(),
                        file_counts.map(|b| b.line()).unwrap_or_default()
                    ),
                );
                return Err(refused);
            }
            let given = std::mem::take(&mut st.editor.thumbnails_given);
            // the minutes since the last backup go with whatever else is saved (alone, they save nothing)
            (path, now.0, now.1, st.backup.minutes, given, counts, file_counts, place)
        };
        let held = started.elapsed();
        if saving.as_ref().is_none_or(|last| last.path != path) {
            *saving = Some(changes::LastSave::of(path.clone()));
        }
        let Some(last) = saving.as_mut() else { return Ok(None) };
        // thumbnails a project taken in came with: given to this save and those after (kept by
        // them while their clips show the same, whether or not this one writes the file)
        if !given.is_empty() {
            last.packs.give_thumbnails(given);
        }
        // the pictures the last save of this file packed taken as they are where unchanged, and the
        // thumbnails it wrote, where their clips show the same
        let edit = projfile::EditState { minutes_open: minutes, ..state.clone() };
        let at = unix_now();
        let may_draw = |done: f32| {
            self.save_is_at(done * 0.3);
            started.elapsed() < draw
        };
        let (file, packs) = projfile::prepare(&project, &edit, at, &last.packs, &may_draw)?;
        let (fresh, drawn) = (packs.fresh(), packs.thumbnails().drawn());
        // (kept whether or not the file is written: they are what those pictures pack to)
        last.packs = packs;
        // the folder the file lay in renamed or taken away from outside the editor (another
        // window, the system's file manager): made again, so that the work is kept where it was
        // rather than nowhere, every save failing until the project is left unsaved
        if let Some(folder) = path.parent()
            && !folder.as_os_str().is_empty()
            && !folder.exists()
        {
            let _ = std::fs::create_dir_all(folder);
        }
        // (its lock went with that folder)
        held::hold_again(&path);
        // the file written, or only what changed kept beside it (see `changes`)
        let all = file.bytes();
        let written = last
            .put(&file, place, file_counts.is_none_or(|b| b.painted > 0), &|done| {
                self.save_is_at(0.3 + done * 0.7);
                true
            })
            .map_err(|e| FileError::Io { reason: format!("{}: {e}", path.display()) })?;
        (last.owed, last.at) = (file.owed(), at);
        drop(file);
        let mut backed = 0;
        self.with(|st| {
            if st.file.as_ref() == Some(&path) {
                // the pictures drawn on, now packed in the file: backed by those bytes, so that they
                // can be let go of when memory is short (as the file's own pictures can) and read
                // back when next wanted; the state saved shares them
                let mut project = project;
                let mut made = std::collections::HashMap::new();
                backed = st.editor.back_pictures(&last.packs, &mut made);
                last.packs.back(&mut project, &mut made);
                // (the thumbnails' clips holding those pictures as backed too)
                last.packs.back_thumbnails(&project);
                st.saved = Some((project, state));
            }
            if let Some(plugins) = &st.plugins {
                let p = &st.editor.project;
                plugins.saved(&p.file.project, &p.name);
            }
        });
        let bytes = usize::try_from(written).unwrap_or(usize::MAX);
        let times = SaveTimes { whole: started.elapsed(), held, bytes, packed: fresh };
        applog::work::told(
            "save",
            false,
            &format!(
                "the project saved: {} KB{} in {} ms (the session held {} ms; {} pictures packed anew, {backed} backed by them; \
                 {drawn} thumbnails drawn, {} put off; {})",
                times.bytes / 1024,
                if last.changes { format!(" of {} KB", all / 1024) } else { String::new() },
                times.whole.as_millis(),
                times.held.as_millis(),
                times.packed,
                last.owed,
                counts.line()
            ),
        );
        Ok(Some(times))
    }

    /// The save under way is `done` (0..1) done.
    fn save_is_at(&self, done: f32) {
        let done = (done.clamp(0.0, 1.0) * 1000.0) as u32;
        self.shared.save_done.store(done, std::sync::atomic::Ordering::Relaxed);
    }

    /// Lets go of the open project's file, just saved: what is left to do with it (see
    /// [`finishing`]), and its hold.
    fn let_go_saved(&self) -> (Option<finishing::Left>, Option<held::Hold>) {
        // (no save can begin between: what is left starts from the last one)
        let mut saving = self.shared.saving.lock();
        let last = saving.take();
        self.with(|st| {
            let left = last.filter(|last| st.file.as_ref() == Some(&last.path)).map(|last| {
                let project = st.saved.as_ref().filter(|_| last.owed > 0).map(|(project, state)| {
                    let minutes_open = st.backup.minutes;
                    (project.clone(), projfile::EditState { minutes_open, ..state.clone() })
                });
                finishing::Left { last, project }
            });
            (left, let_go_of_file(st))
        })
    }
}

impl Session {
    /// Clean Up's work: the project saved, then its file written again without the files kept
    /// from it that nothing in the project names (later saves leave them out too). The room the
    /// file takes on the disk before, less after.
    pub(crate) fn clean_up(&self) -> Result<u64, FileError> {
        self.save()?;
        let mut saving = self.shared.saving.lock();
        let (path, project, state, minutes) = {
            let mut st = self.shared.state.lock();
            let Some(path) = st.file.clone() else { return Ok(0) };
            (path, st.editor.project_to_keep(), st.editor.edit_state(), st.backup.minutes)
        };
        let before = settings_api::project_on_disk(&path);
        let written_state = projfile::EditState { minutes_open: minutes, ..state.clone() };
        let (bytes, dropped) = projfile::write_cleaned(&project, &written_state, unix_now())?;
        if dropped.is_empty() {
            return Ok(0);
        }
        write_whole(&path, &bytes).map_err(|e| FileError::Io { reason: format!("{}: {e}", path.display()) })?;
        // (another file than the last save knew, and nothing beside it any more)
        changes::written_in(&path);
        if let Some(last) = saving.as_mut() {
            (last.origin, last.changes, last.place) = (None, false, true);
        }
        let files = project.file.without_files(&dropped);
        self.with(|st| {
            if st.file.as_ref() == Some(&path) {
                if st.editor.project.file == project.file {
                    st.editor.project.file = files.clone();
                }
                let mut written = project;
                written.file = files;
                st.saved = Some((written, state));
            }
        });
        let after = settings_api::project_on_disk(&path);
        applog::work::told("save", false, &format!("the project cleaned up: {} files left out", dropped.len()));
        Ok(before.saturating_sub(after))
    }
}

/// One picture of a gathered frame (see [`Gathered`]): a [`gpu::FrameLayer`] holding its pixels
/// itself, shared with the project (the tiles' pointers, never their bytes).
#[derive(Clone, Debug)]
struct GatheredLayer {
    id: u64,
    pixels: tooncraft_engine::raster::Raster,
    opacity: f32,
    tint: Option<[f32; 3]>,
    transform: [f32; 6],
    nearest: bool,
    blend: tooncraft_engine::brush::BlendMode,
    nested: Option<Arc<tooncraft_engine::nested::Nested>>,
}

/// The selection's mask in a gathered frame: its id, pixels, map, strength and the hatching's
/// time.
type GatheredSelection = (u64, tooncraft_engine::raster::Raster, [f32; 6], f32, f32);

/// The editor's frame as the renderer draws it, gathered under the session's lock and drawn
/// after it is let go: sending the frame's pictures to the GPU (a new drawing's whole layers, as
/// playback or a frame change brings them) and making its commands no longer hold up the app's
/// thread, its touches and its saves.
#[derive(Debug)]
pub(crate) struct Gathered {
    canvas: (u32, u32),
    paper: Option<[f32; 3]>,
    paper_infinite: bool,
    layers: Vec<tooncraft_engine::layered::Layered<GatheredLayer>>,
    selection: Option<GatheredSelection>,
    revision: u64,
    view: [f32; 6],
    surround: [f32; 4],
    grid: Option<gpu::BackgroundGrid>,
    /// How long gathering took, the session held; and how long its pictures took to be made with
    /// the session let go (see [`gather_away`]).
    pub(crate) took: std::time::Duration,
    pub(crate) worked: std::time::Duration,
    /// What each effect it made took (for a slow frame's line).
    effects: Vec<tooncraft_engine::effects::EffectTime>,
    /// Which open of a project it shows (see [`State::opens`]).
    opens: u64,
    /// What it shows, for a slow frame's line in the log.
    about: applog::interface::CanvasAbout,
    /// When gathering it began (its time to being shown is the stroke's frame time in the log).
    pub(crate) began: Instant,
    /// Vector layers' pictures at the view's scale, to show them sharp.
    pub(crate) sharp: Option<Arc<tooncraft_gpu::Sharp>>,
    /// Whether it is a frame played (see [`Renderer::set_playing`]).
    playing: bool,
}

impl Gathered {
    /// How many pictures the frame shows.
    pub(crate) fn pictures(&self) -> usize {
        self.layers.iter().map(|l| l.leaves().len()).sum()
    }
}

/// Gathers the frame `st` shows (its view, surround and grid; the selection's hatching moved on
/// to `time`), its heavy pictures made here too: the session is held for all of it (see
/// [`gather_away`]).
pub(crate) fn gather(st: &mut State, time: f32) -> Gathered {
    tooncraft_engine::unpack::next_frame();
    gather_frame(st, time, None).0
}

/// Pointer event `event` handled with the session held (`now`: the session's clock; it came at
/// `arrived`, earlier when it waited to be taken in, its event `age` ms before that: see
/// [`applog::stroke_lag::event_age_ms`]).
fn pointer_held(
    shared: &Shared,
    st: &mut State,
    now: f64,
    (arrived, age): (f64, f32),
    event: PointerEvent,
) -> Option<TouchOutcome> {
    st.editor.set_now(now);
    // rows being rasterized: nothing is pressed until they are in
    if event.phase == Phase::Down && st.editor.rasterizing() {
        return None;
    }
    // the interface's clock may not be the session's: a held pointer's time is kept in its
    st.touches.time_offset = event.time - now;
    let transforming = st.editor.tool() == Tool::Pointer;
    if transforming && event.phase == Phase::Down {
        st.transform_probe = st.pixel_layer_place();
    }
    // (a press or a lift for the log's ring of touches, read before the touches take it; its way
    // to the app, for the stroke's line)
    let seen = applog::touch_ring::Seen::of(&event, age, |id| st.touches.doing(&st.editor, id));
    shared.stroke_lag.lock().event_came(event.id, age);
    let begun = st.touches.strokes_begun();
    let outcome = st.touches.handle(&mut st.editor, event);
    let stroke = (st.touches.strokes_begun() != begun).then(|| touch::stroke_said(st.editor.tool()));
    applog::touch_ring::took(seen, applog::touch_ring::outcome_said(outcome).or(stroke));
    // (a sample of the stroke under way: its wait to be shown watched, for the stroke's line)
    shared.stroke_lag.lock().taken(event.id, arrived, age);
    let stroking = st.editor.stroking();
    st.cursor.follow(&event, stroking);
    // the first time the transform tool moves a pixel layer itself, its guide comes
    if transforming && matches!(event.phase, Phase::Up) {
        let before = st.transform_probe.take();
        let after = st.pixel_layer_place();
        if let (Some(b), Some(a)) = (before, after)
            && b.0 == a.0
            && b.1 == a.1
            && b.2 != a.2
        {
            st.offer_guide(quick_guides::QuickGuide::PixelLayer, now);
        }
    }
    // a pipette pick adds a recent colour; a held fill's threshold is kept
    colour_api::keep_recent(st);
    if matches!(event.phase, Phase::Up | Phase::Cancel) {
        settings_api::keep_settings(st);
    }
    note_touch_due(shared, st);
    shared.painting.store(st.editor.painting(), std::sync::atomic::Ordering::Release);
    outcome
}

/// When a held pointer is next due to do something, kept for asks while the session is held
/// elsewhere or a stroke's moves wait for the frame (see [`Session::touch_due`]).
pub(crate) fn note_touch_due(shared: &Shared, st: &State) {
    let due = [st.touches.due(), st.editor.shape_assist_due()].into_iter().flatten().reduce(f64::min);
    *shared.touch_due_at.lock() = due.map(|d| d - st.touches.time_offset);
}

/// The budget a run of a pointer's moves is taken within (see [`input_budget`]): the transform
/// tool goes only by where the pointer is, so a run is taken as its last move alone; a tool that
/// draws takes every place while within a frame's budget for moves.
fn moves_budget(st: &State) -> input_budget::FrameInput {
    let spend = if st.editor.tool() == Tool::Pointer { std::time::Duration::ZERO } else { input_budget::MOVE_BUDGET };
    input_budget::FrameInput::new(spend)
}

/// Whether a pointer's moves wait for the canvas's frame to take them in: while a stroke is laid
/// with the canvas's own thread drawing (Android). Then each pen event costs the interface's
/// thread only putting its samples by, and every frame takes all that came since it last drew
/// before it draws (within the budget for moves, [`input_budget::MOVE_BUDGET`]).
pub(crate) fn moves_wait_for_frames(shared: &Shared) -> bool {
    use std::sync::atomic::Ordering;
    shared.frames_take_moves.load(Ordering::Acquire) && shared.painting.load(Ordering::Acquire)
}

/// Whether pointer moves or guesses wait to be taken in (see [`take_moves`]).
pub(crate) fn moves_waiting(shared: &Shared) -> bool {
    !shared.moves.lock().is_empty() || shared.predicted.lock().is_some()
}

/// The pointer moves that came while the session was held elsewhere, or waited for the frame,
/// taken in, in order (a run of a pointer's moves within [`moves_budget`]), then the system's
/// latest guess of where it goes next.
pub(crate) fn take_moves(shared: &Shared, st: &mut State) {
    let moves = std::mem::take(&mut *shared.moves.lock());
    let predicted = shared.predicted.lock().take();
    if moves.is_empty() {
        if let Some((id, kind, points)) = predicted {
            st.editor.moves_taking();
            st.touches.predict(&mut st.editor, id, kind, &points);
            st.editor.moves_taken();
        }
        return;
    }
    let now = shared.now();
    shared.stroke_lag.lock().queued(moves.len());
    let keys: Vec<Option<(u64, bool)>> = moves.iter().map(|(e, ..)| Some((e.id, e.phase == Phase::Move))).collect();
    let budget = moves_budget(st);
    // the line's reach to the pen shown once, after the last of them and the guesses
    st.editor.moves_taking();
    for ((event, arrived, age), later) in moves.into_iter().zip(input_budget::later_moves(&keys)) {
        if !budget.skips(later) {
            pointer_held(shared, st, now, (arrived, age), event);
        }
    }
    // the guesses of where the pen goes next, after where it went
    if let Some((id, kind, points)) = predicted {
        st.touches.predict(&mut st.editor, id, kind, &points);
    }
    st.editor.moves_taken();
}

/// Gathers the frame the session shows with its heavy pictures (effects, symbols' frames, keyed
/// paths and text, the Liquify and lift previews) made away from it (see `editor::frame_work`):
/// the session is held only to take what they are made from, then to take them in and gather the
/// frame, each quick; the time between goes in [`Gathered::worked`]. `ok` says whether to go on,
/// looking at the session then (none gathered when it says not). The frame and whether it is up to
/// date; the session's `drawn` says which revision it showed (another frame is owed when the
/// session has moved on since or its pictures came short).
pub(crate) fn gather_away(shared: &Shared, time: f32, ok: impl Fn(&State) -> bool) -> Option<(Gathered, bool)> {
    let started = Instant::now();
    // the pictures read from here on are this frame's: kept unpacked until the next
    tooncraft_engine::unpack::next_frame();
    let mut work = {
        let mut st = shared.state.lock();
        if !ok(&st) {
            return None;
        }
        // (the moves that came meanwhile first: the frame shows where they went)
        take_moves(shared, &mut st);
        let work = st.editor.frame_work();
        // (what is made of it away from the session shows the stroke's samples laid so far)
        shared.stroke_lag.lock().gathering(st.editor.samples_unlaid());
        work
    };
    let taken = started.elapsed();
    let working = Instant::now();
    work.run();
    let worked = working.elapsed();
    let mut st = shared.state.lock();
    if !ok(&st) {
        return None;
    }
    let revision = work.revision();
    // (the stroke's samples laid so far are the frame's, or those laid as its pictures' making
    // began)
    shared.stroke_lag.lock().gathered(st.editor.samples_unlaid(), work.makes_any());
    let (mut g, current) = gather_frame(&mut st, time, Some(work));
    st.drawn = if current { revision } else { revision.wrapping_sub(1) };
    g.took += taken;
    g.worked = worked;
    g.began = started;
    // what the made pictures took the place of, let go of with the session let go
    let replaced = st.editor.take_let_go();
    drop(st);
    drop(replaced);
    Some((g, current))
}

/// [`gather`], or with `work` the pictures it made taken in and nothing heavy made (see
/// [`gather_away`]); whether the frame is up to date.
fn gather_frame(st: &mut State, time: f32, work: Option<editor::frame_work::FrameWork>) -> (Gathered, bool) {
    let started = Instant::now();
    // pictures there was no memory to unpack (they show clear): said once
    let refused = tooncraft_engine::unpack::short_of_memory();
    if refused != st.refusals_seen {
        st.refusals_seen = refused;
        st.editor.memory_short();
        log::warn!(
            "pictures couldn't be unpacked for want of memory ({refused} times so far; {} MB of {} MB unpacked)",
            tooncraft_engine::unpack::held_bytes() >> 20,
            tooncraft_engine::unpack::budget() >> 20
        );
    }
    // pictures the undo history moved into files that are gone (the system cleared the app's cache):
    // an undo brings them back clear
    let lost = tooncraft_engine::raster::stored_lost();
    if lost != st.lost_seen {
        st.lost_seen = lost;
        log::warn!(
            "pictures moved out of memory couldn't be read back, their files gone: they show clear ({lost} times)"
        );
    }
    // playing: the next frames' pictures unpacked ahead (the frame itself waits for its own)
    if st.editor.playing() {
        let room = tooncraft_engine::unpack::limit() / 2;
        tooncraft_engine::unpack::unpack_next(st.editor.pictures_next(PLAY_AHEAD, room));
    }
    let grid = appearance::background_grid(st);
    let editor = &mut st.editor;
    let m = editor.shown_view();
    let surround = Rgba::from_rgb_hex(editor.surround());
    let (frame, current) = match work {
        Some(work) => editor.frame_after(work),
        None => (editor.render_frame(), true),
    };
    let layers = frame
        .layers
        .iter()
        .map(|item| {
            item.map(&mut |l: &gpu::FrameLayer<'_>| GatheredLayer {
                id: l.id,
                pixels: l.pixels.clone(),
                opacity: l.opacity,
                tint: l.tint,
                transform: l.transform,
                nearest: l.nearest,
                blend: l.blend,
                nested: l.nested.cloned(),
            })
        })
        .collect();
    // the selection's hatching moves with the clock
    let selection = frame.selection.map(|s| (s.id, s.pixels.clone(), s.transform, s.strength, time % 100_000.0));
    let mut g = Gathered {
        canvas: frame.canvas,
        paper: frame.paper,
        paper_infinite: frame.paper_infinite,
        layers,
        selection,
        revision: frame.revision,
        view: [m.a, m.b, m.c, m.d, m.e, m.f],
        surround: [surround.r, surround.g, surround.b, 1.0],
        grid,
        took: started.elapsed(),
        worked: std::time::Duration::ZERO,
        effects: st.editor.take_effect_times(),
        opens: st.opens,
        about: applog::interface::CanvasAbout::of(&st.editor),
        began: started,
        sharp: None,
        playing: st.editor.playing(),
    };
    // the vector layers shown as drawn, sharp past 100 %
    let leaves: Vec<sharp::Shown> = g
        .layers
        .iter()
        .flat_map(tooncraft_engine::layered::Layered::leaves)
        .filter(|l| l.nested.is_none() && l.tint.is_none())
        .map(|l| (l.id, l.pixels.stamp(), l.transform))
        .collect();
    g.sharp = st.sharp.step(&st.editor, &leaves, g.view);
    (g, current)
}

/// Draws a gathered frame into `target` (`size` pixels) with `renderer`: the commands, to be
/// submitted before anything drawn over them.
pub(crate) fn paint(
    g: &Gathered,
    renderer: &mut Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &wgpu::TextureView,
    size: (u32, u32),
) -> wgpu::CommandBuffer {
    let layers = g
        .layers
        .iter()
        .map(|item| {
            item.map(&mut |l: &GatheredLayer| gpu::FrameLayer {
                nested: l.nested.as_ref(),
                id: l.id,
                pixels: &l.pixels,
                opacity: l.opacity,
                tint: l.tint,
                transform: l.transform,
                nearest: l.nearest,
                blend: l.blend,
            })
        })
        .collect();
    let selection = g.selection.as_ref().map(|(id, pixels, transform, strength, time)| gpu::FrameSelection {
        id: *id,
        pixels,
        transform: *transform,
        strength: *strength,
        time: *time,
    });
    let frame = gpu::Frame {
        canvas: g.canvas,
        paper: g.paper,
        paper_infinite: g.paper_infinite,
        layers,
        selection,
        revision: g.revision,
    };
    renderer.set_background_grid(g.grid);
    renderer.set_sharp(g.sharp.clone());
    renderer.set_playing(g.playing);
    renderer.render(device, queue, &frame, target, size, g.view, g.surround)
}

/// A frame slower than this (gathered and drawn) goes in the log, with what it held.
pub(crate) const SLOW_FRAME: std::time::Duration = std::time::Duration::from_millis(100);

/// The canvas's slow frames in the log: the first twenty, then one each half minute (three saved
/// up), each saying how many there were so far.
const SLOW_FRAMES: applog::Limit = applog::Limit { first: 20, every: std::time::Duration::from_secs(30), saved: 3 };

/// The slow frames seen, to tell the log of them without filling it.
#[derive(Debug, Default)]
pub(crate) struct SlowFrames {
    seen: u64,
}

impl SlowFrames {
    /// A frame that held the session `held` to be gathered, took `g.worked` making its pictures
    /// with the session let go and `drawn` more to be sent and drawn: the line for the log when it
    /// is slow (bounded as [`SLOW_FRAMES`] says), with what it showed.
    pub(crate) fn look(
        &mut self,
        held: std::time::Duration,
        drawn: std::time::Duration,
        g: &Gathered,
    ) -> Option<String> {
        let worked = g.worked;
        let total = held + worked + drawn;
        if total < SLOW_FRAME {
            return None;
        }
        self.seen += 1;
        let mut line = format!(
            "slow frame ({} so far): {} ms, {} ms of it holding the session to gather it, {} ms making its pictures \
             away from it, {} ms sending and drawing; {} pictures on a {}×{} canvas; {}",
            self.seen,
            total.as_millis(),
            held.as_millis(),
            worked.as_millis(),
            drawn.as_millis(),
            g.pictures(),
            g.canvas.0,
            g.canvas.1,
            g.about
        );
        // what its time went on: the effects it made, the plugins' calls while it was drawn
        if let Some(effects) = applog::frame_costs::effects_said(&g.effects) {
            line.push_str("; ");
            line.push_str(&effects);
        }
        let now = Instant::now();
        if let Some(calls) = applog::frame_costs::calls_during(now.checked_sub(total).unwrap_or(now), now) {
            line.push_str("; ");
            line.push_str(&calls);
        }
        // how hot the device runs (the system slows a hot one)
        if let Some(heat) = applog::device::heat_said() {
            line.push_str("; ");
            line.push_str(&heat);
        }
        Some(line)
    }
}

/// The least a line must be to reach the system's log (without one the logger lets nothing through).
#[cfg(any(target_os = "android", test))]
fn log_level() -> log::LevelFilter {
    log::LevelFilter::Info
}

/// The system's log for our lines and the app's log file (see [`applog`]), and a panic on one of
/// our own threads (the renderer's, an import's) written there before the thread goes.
#[cfg(target_os = "android")]
pub(crate) fn init_android_log() {
    let system = android_logger::AndroidLogger::new(
        android_logger::Config::default().with_tag("tooncraft").with_max_level(log_level()),
    );
    applog::install(Some(Box::new(system)));
}

#[uniffi::export]
impl Session {
    /// A session on a new project: "Unnamed", 1920 × 1080 at 24 fps.
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Session::with_canvas(DEFAULT_SIZE.0, DEFAULT_SIZE.1, DEFAULT_FPS)
    }

    /// A session on a new project of `width` × `height` pixels at `fps`.
    #[uniffi::constructor]
    pub fn with_canvas(width: u32, height: u32, fps: u32) -> Arc<Self> {
        #[cfg(target_os = "android")]
        init_android_log();
        let project = Project::new("Unnamed", width, height, fps);
        log::info!("session on a {}×{} project at {} fps", project.width, project.height, fps);
        // the pictures' budget as the system says the memory is (the interface tells more after)
        let memory = MemoryFacts::read();
        tooncraft_engine::unpack::set_budget(memory.pictures_budget());
        // the strokes' lines in the log end with what the frames made of them
        let stroke_lag = Arc::new(Mutex::new(applog::stroke_lag::StrokeLag::default()));
        let mut touches = touch::Touches::default();
        // the session's clock, the sound deck's too
        let started = Instant::now();
        touches.watch_lag(stroke_lag.clone(), started);
        let state = State {
            editor: editor_within(project, &memory),
            touches,
            sharp: Default::default(),
            window_size: (1, 1),
            reconfigure: true,
            render_turn: 0,
            drawn: 0,
            unpacked_seen: 0,
            ahead_seen: 0,
            context_seen: 0,
            memory,
            refusals_seen: tooncraft_engine::unpack::short_of_memory(),
            lost_seen: tooncraft_engine::raster::stored_lost(),
            opens: 0,
            file: None,
            hold: None,
            saved: None,
            info_sizes: None,
            brush_dir: None,
            brushes_kept: brushes::BrushLibrary { collections: Vec::new() },
            font_dir: None,
            picker: colour_api::Picker::default(),
            settings_dir: None,
            kept_settings: None,
            settings_writer: None,
            prefs: settings::Prefs::default(),
            keymap: keys::Keymap::default(),
            settings_tab: 0,
            recording: None,
            keys_refused: None,
            copied_easing: None,
            export_prefs: export::ExportPrefs::default(),
            export: export_api::ExportState::default(),
            sound: sound::SoundSync::on_clock(started),
            follow: playback_steps::Follow::default(),
            media: video_api::Media::default(),
            import: None,
            rasterize: None,
            backup: backup::Reminder::default(),
            autosave: autosave::Autosave::default(),
            cursor: appearance::CursorState::default(),
            guides: quick_guides::Guides::default(),
            transform_probe: None,
            save_watch: SaveWatch::default(),
            found: None,
            canvas_watch: canvas_trouble::CanvasWatch::default(),
            gpu_trims: 0,
            interface_factor: 1.0,
            plugins: None,
        };
        Arc::new(Session {
            by_plugin: false,
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                wake: Condvar::new(),
                started,
                saving: Mutex::new(None),
                save_done: std::sync::atomic::AtomicU32::new(0),
                pictures: Mutex::new(pictures::Pictures::default()),
                pictures_wake: Condvar::new(),
                slow: Mutex::new(SlowFrames::default()),
                drawn_opens: std::sync::atomic::AtomicU64::new(0),
                shown_turn: canvas_cover::ShownTurn::default(),
                gpu_keep: gpu_keep::GpuKeep::default(),
                shown: Mutex::new(applog::interface::Shown::default()),
                gpu_memory: Mutex::new(applog::gpu_memory::GpuMemoryWatch::default()),
                last_frame: Mutex::new(FrameTimes::default()),
                moves: Mutex::new(Vec::new()),
                predicted: Mutex::new(None),
                frames_take_moves: std::sync::atomic::AtomicBool::new(false),
                painting: std::sync::atomic::AtomicBool::new(false),
                touch_due_at: Mutex::new(None),
                export_gpu: Mutex::new(None),
                stroke_lag,
            }),
            #[cfg(target_os = "android")]
            thread: std::sync::Mutex::new(None),
        })
    }

    pub fn canvas_size(&self) -> CanvasSize {
        self.edit(|e| {
            let (width, height) = e.canvas_size();
            CanvasSize { width, height }
        })
    }

    /// Changes whenever anything shown changes.
    pub fn revision(&self) -> u64 {
        self.edit(|e| e.revision())
    }

    /// The system is short of memory (`level`, as it says it, for the log): what is kept only to
    /// draw quicker is let go of (the videos' decoded pictures, the effects' and symbols'
    /// pictures, the project's pictures not on the screen). Nothing shown changes; what was let
    /// go is made again when next wanted.
    ///
    /// From [`OUT_OF_SIGHT`] on the app isn't on the screen, where the system ends the apps that
    /// hold the most: all it can make again goes. Every unpacked picture is let go of (each stays
    /// packed, and is unpacked when next shown), the undo history's pictures move to their files
    /// (read back when undone to), and the allocator hands what was freed back to the system.
    ///
    /// The log says what the app held before and after. The bytes of video pictures and of the
    /// project's pictures let go of.
    pub fn trim_memory(&self, level: u32) -> u64 {
        let started = Instant::now();
        let before = self.memory_held();
        let away = level >= OUT_OF_SIGHT;
        let freed = self.with(|st| {
            st.editor.trim_caches();
            // (the render thread lets go of the GPU's own as it wakes)
            st.gpu_trims += 1;
            st.media.deck.let_go_of_pictures()
        });
        self.shared.wake.notify_all();
        // the canvas's GPU device kept for its next window, when the system is short of memory
        if gpu_keep::trim_lets_go(level) {
            self.shared.gpu_keep.let_go();
        }
        // the project's pictures (out of sight: those the frame shows too): unpacked again when
        // next wanted
        let pictures =
            if away { tooncraft_engine::unpack::let_go_all() } else { tooncraft_engine::unpack::let_go_unused() };
        if away {
            // the undo history's pictures to their files, a few steps at a time: between them the
            // session is free for whoever comes back to the app meanwhile
            let mut stored = 0;
            loop {
                let steps = self.with(|st| {
                    let steps = st.editor.undo_steps();
                    stored = (stored + UNDO_STORED_AT_ONCE).min(steps);
                    st.editor.store_undo_pictures(stored);
                    steps
                });
                if stored >= steps {
                    break;
                }
            }
            give_back_freed_memory();
        }
        log::warn!(
            "the system is short of memory (level {level}): {} MB of video pictures and {} MB of the project's pictures let go of",
            freed >> 20,
            pictures >> 20
        );
        let after = self.memory_held();
        log::warn!("memory held before (level {level}): {}", before.line());
        log::warn!("memory held after, {} ms on: {}", started.elapsed().as_millis(), after.line());
        u64::try_from(freed).unwrap_or(u64::MAX).saturating_add(pictures)
    }

    // ---- the screen ----

    /// The screen the canvas shows on, in screen units, `density` screen units per interface
    /// unit, the bars covering `left`, `top`, `right` and `bottom`.
    pub fn set_viewport(&self, width: f32, height: f32, density: f32, left: f32, top: f32, right: f32, bottom: f32) {
        self.edit(|e| e.set_viewport(Viewport { width, height, density, insets: [left, top, right, bottom] }));
    }

    /// The Layers or Properties panel's column docked over the canvas's area, `left` and `right`
    /// (screen units; 0 when none shows): the canvas moves to the middle of the room beside it
    /// while it fits there.
    pub fn set_panel_column(&self, left: f32, right: f32) {
        self.edit(|e| e.set_panel_column(left, right));
    }

    /// The canvas-to-screen map `[a, b, c, d, e, f]`: `(a·x + c·y + e, b·x + d·y + f)`.
    pub fn view_map(&self) -> Vec<f32> {
        self.edit(|e| {
            // while playing with the view following the camera, the camera's
            let m = e.shown_view();
            vec![m.a, m.b, m.c, m.d, m.e, m.f]
        })
    }

    /// Fits the whole canvas on the screen again.
    pub fn fit(&self) {
        self.edit(Editor::fit);
    }

    /// Moves, zooms and turns the canvas: by `scale` and `rotation` (radians) round `pivot`, then
    /// along by `pan` (screen units). For the mouse's wheel and drags on the desktop.
    pub fn move_view(&self, pivot_x: f32, pivot_y: f32, pan_x: f32, pan_y: f32, scale: f32, rotation: f32) {
        self.edit(|e| e.gesture(Vec2::new(pivot_x, pivot_y), Vec2::new(pan_x, pan_y), scale, rotation));
    }

    /// A pointer event on the canvas; returns what it did beyond drawing and moving the canvas. A
    /// move that comes while the session is held elsewhere (a frame being gathered) waits beside
    /// it and is taken in by the next to hold it (it does nothing else a caller hears of).
    pub fn pointer(&self, event: PointerEvent) -> Option<TouchOutcome> {
        // (its event's time is the interface's own: how long before it came isn't known)
        self.pointer_aged(event, f32::NAN)
    }

    /// The places pointer `id` (of `kind`) moved through since its last event, each at its own time
    /// on the session's clock (`ago` before now), in one go: the session held once for them all. A
    /// tool that goes only by where the pointer is (the transform tool) takes the last alone; one
    /// that draws, every one while within a frame's budget for moves
    /// ([`input_budget::MOVE_BUDGET`]), then the last. While the session is held elsewhere they
    /// wait beside it (see [`Session::pointer`]). Several pointers' places that came together
    /// (two fingers' pinch) are handed over in the order they happened, a place of each in turn.
    pub fn pointer_moves(&self, id: u64, kind: PointerKind, samples: Vec<PointerSample>) {
        let now = self.shared.now();
        let events = samples.into_iter().map(|p| {
            let event = PointerEvent {
                id,
                phase: Phase::Move,
                kind,
                x: p.x,
                y: p.y,
                pressure: p.pressure,
                radius: p.radius,
                tilt: p.tilt,
                orientation: p.orientation,
                time: happened(now, p.ago),
            };
            // (with how long before now it came, as the system timed it: for the stroke's line)
            (event, applog::stroke_lag::event_age_ms(p.ago))
        });
        // a stroke's: the canvas's thread takes them in with its next frame (or the pointer's next
        // event first), told now unless it is busy with one (it looks for them when it is done)
        if moves_wait_for_frames(&self.shared) {
            self.shared.moves.lock().extend(events.map(|(e, age)| (e, now, age)));
            if let Some(st) = self.shared.state.try_lock() {
                self.shared.wake.notify_all();
                drop(st);
            }
            return;
        }
        let Some(mut st) = self.shared.state.try_lock() else {
            self.shared.moves.lock().extend(events.map(|(e, age)| (e, now, age)));
            return;
        };
        self.held(&mut st, |st| {
            let events: Vec<(PointerEvent, f32)> = events.collect();
            let last = events.len().saturating_sub(1);
            let budget = moves_budget(st);
            for (k, (event, age)) in events.into_iter().enumerate() {
                if !budget.skips(k < last) {
                    pointer_held(&self.shared, st, now, (now, age), event);
                }
            }
        });
    }

    /// A pointer event on the session's clock, `ago` seconds before now when it is known (0: now;
    /// `tilt` and `orientation` as [`PointerEvent`] has them).
    pub fn pointer_now(
        &self,
        id: u64,
        phase: Phase,
        kind: PointerKind,
        x: f32,
        y: f32,
        pressure: f32,
        radius: f32,
        tilt: f32,
        orientation: f32,
        ago: f32,
    ) -> Option<TouchOutcome> {
        let time = happened(self.shared.now(), ago);
        let event = PointerEvent { id, phase, kind, x, y, pressure, radius, tilt, orientation, time };
        self.pointer_aged(event, applog::stroke_lag::event_age_ms(ago))
    }

    /// Pointer `landing` is landing, and the system says `pointers` are down (every pointer of its
    /// event, the new one among them, each where it is): a finger still held here that isn't
    /// among them lost its lift on the way and is called off before the new one comes (see
    /// [`touch::Touches::keep_live`]); a finger among them the canvas never heard land (it landed
    /// on a bar, or the system took its swipe in from an edge) counts as down as the new one
    /// lands, so that the new one is a second finger, not a first one drawing alone (see
    /// [`touch::Touches::expect_landing`]). How many were called off.
    pub fn pointers_down(&self, landing: u64, pointers: Vec<PointerAt>) -> u32 {
        let now = self.shared.now();
        let ids: Vec<u64> = pointers.iter().map(|p| p.id).collect();
        let lost = self.with(|st| {
            take_moves(&self.shared, st);
            // (the log's ring of touches lets go of those it holds whose lifts never came)
            applog::touch_ring::took(Some(applog::touch_ring::Seen::Pointers(ids.clone())), None);
            let time = now + st.touches.time_offset;
            let lost = st.touches.keep_live(&mut st.editor, &ids, time);
            st.touches.expect_landing(landing, pointers);
            if lost > 0 {
                // (as a finger called off by the system leaves things)
                settings_api::keep_settings(st);
                note_touch_due(&self.shared, st);
                self.shared.painting.store(st.editor.painting(), std::sync::atomic::Ordering::Release);
            }
            lost
        });
        applog::touch_ring::write_wanted();
        if lost > 0 {
            log::warn!("touch: {lost} finger(s) whose lift never came called off as another landed");
        }
        u32::try_from(lost).unwrap_or(u32::MAX)
    }

    /// The canvas hears no more of pointers `ids` though the system has them down still: they
    /// landed beside it (on a bar) and the last pointer that landed on it lifted, so their lifts
    /// never come here. Those it counts as fingers are called off (see
    /// [`Session::pointers_down`]). How many.
    pub fn pointers_left(&self, ids: Vec<u64>) -> u32 {
        let now = self.shared.now();
        let left = self.with(|st| {
            take_moves(&self.shared, st);
            // (the log's ring of touches lets go of them too)
            applog::touch_ring::took(Some(applog::touch_ring::Seen::Gone(ids.clone())), None);
            let time = now + st.touches.time_offset;
            let left = st.touches.left(&mut st.editor, &ids, time);
            if left > 0 {
                settings_api::keep_settings(st);
                note_touch_due(&self.shared, st);
                self.shared.painting.store(st.editor.painting(), std::sync::atomic::Ordering::Release);
            }
            left
        });
        applog::touch_ring::write_wanted();
        if left > 0 {
            log::info!("touch: {left} finger(s) beside the canvas let go of as the last on it lifted");
        }
        u32::try_from(left).unwrap_or(u32::MAX)
    }

    /// Where the system expects pointer `id` to be next (its motion prediction): the stroke it
    /// draws reaches on to them for showing only, replaced at the pointer's next event.
    /// (Left out while the session is held elsewhere: they are only shown, and the next event
    /// brings new ones.)
    pub fn pointer_predicted(&self, id: u64, kind: PointerKind, points: Vec<PredictedPoint>) {
        let points: Vec<(Vec2, f32)> = points.iter().map(|p| (Vec2::new(p.x, p.y), p.pressure)).collect();
        // a stroke's moves waiting for the frame: kept to follow them (the latest alone)
        if moves_wait_for_frames(&self.shared) {
            *self.shared.predicted.lock() = Some((id, kind, points));
            return;
        }
        let Some(mut st) = self.shared.state.try_lock() else { return };
        self.held(&mut st, |st| st.touches.predict(&mut st.editor, id, kind, &points));
    }

    pub fn set_gesture_settings(&self, settings: GestureSettings) {
        self.with(|st| st.touches.settings = settings);
    }

    // ---- tools ----

    pub fn tool_state(&self) -> ToolState {
        self.edit(|e| ToolState {
            tool: e.tool(),
            resting: e.tool_resting() || e.gradient_tool_on(),
            sliders: e.tool().has_brush() || e.mesh_smudge_active(),
            size: e.brush_size(),
            size_px: e.brush_size_px(),
            strength: e.brush_strength(),
            threshold: e.fill_threshold(),
            colour: e.colour().rgb_hex(),
            can_undo: e.can_undo(),
            can_redo: e.can_redo(),
        })
    }

    /// Picks `tool` from the bar; true when it was already in hand (a second tap opens its
    /// options). A tool newly taken up shows its name over the canvas for a moment
    /// ([`Session::tool_banner`]).
    pub fn tap_tool(&self, tool: Tool) -> bool {
        let now = self.shared.now();
        self.with(|st| {
            let again = st.editor.tap_tool_from_bar(tool, now);
            settings_api::keep_settings(st);
            again
        })
    }

    /// The name of the tool just picked from the bar, over the canvas, while it shows (ask again
    /// in its `redraw_in` seconds, every frame while it fades).
    pub fn tool_banner(&self) -> Option<ToolBanner> {
        let now = self.shared.now();
        self.edit(|e| e.tool_banner(now))
    }

    pub fn set_brush_size(&self, slider: f32) {
        self.edit(|e| e.set_brush_size(slider));
    }

    pub fn set_brush_strength(&self, slider: f32) {
        self.edit(|e| e.set_brush_strength(slider));
    }

    /// The colour, `0xRRGGBB`.
    pub fn set_colour(&self, rgb: u32) {
        self.edit(|e| e.set_colour(Rgba::from_rgb_hex(rgb)));
    }

    pub fn colour_state(&self) -> ColourState {
        self.edit(|e| {
            let (hue, saturation, brightness) = e.colour_hsv();
            ColourState {
                primary: e.colour().rgb_hex(),
                secondary: e.secondary().rgb_hex(),
                hue,
                saturation,
                brightness,
                recent: e.recent().iter().map(|c| c.rgb_hex()).collect(),
                recent_stops: e.recent().iter().map(|c| editor::gradients::stop_views(c.stops())).collect(),
            }
        })
    }

    /// The folder (the app's cache) the undo history moves its oldest steps' pictures to when they
    /// hold more than its share of memory, instead of letting those steps go: a folder of its own
    /// for this run is made in it, and those earlier runs left there long ago removed.
    pub fn set_undo_folder(&self, path: String) {
        self.edit(|e| e.set_undo_folder(std::path::Path::new(&path)));
    }

    /// A colour picker closed: the colour it ends on joins the recent colours.
    pub fn colour_picker_closed(&self) {
        self.with(|st| {
            st.editor.colour_picker_closed();
            colour_api::keep_recent(st);
            settings_api::keep_settings(st);
        });
    }

    /// The colour from the picker's hue (degrees), saturation and brightness (0..1).
    pub fn set_colour_hsv(&self, hue: f32, saturation: f32, brightness: f32) {
        self.edit(|e| e.set_colour_hsv(hue, saturation, brightness));
    }

    pub fn swap_colours(&self) {
        self.with(|st| {
            st.editor.swap_colours();
            settings_api::keep_settings(st);
        });
    }

    /// Flips the canvas's view across (`across`) or up and down.
    pub fn flip_canvas(&self, across: bool) {
        self.with(|st| {
            st.editor.flip_canvas(across);
            settings_api::keep_settings(st);
        });
    }

    /// A key press (see `keys`): runs its shortcut and returns it, or none for a key that has none.
    /// While a shortcut waits for its keys (Settings › Keyboard), the press becomes its keys
    /// instead (Escape stops waiting) and returns none; keys another shortcut has are refused with
    /// an alert ([`Session::settings_keys_refused`]). A modifier pressed by itself is nobody's key:
    /// a shortcut waiting goes on waiting for the key pressed with it.
    pub fn key(&self, key: String, command: bool, shift: bool, alt: bool) -> Option<Shortcut> {
        let combo = KeyCombo { key: keys::key_name(&key), command, shift, alt };
        if keys::is_modifier(&combo.key) {
            return None;
        }
        let now = self.shared.now();
        self.with(|st| {
            if let Some(waiting) = st.recording.take() {
                if combo.key != "escape" {
                    match st.keymap.record(waiting, combo.clone()) {
                        Ok(_) => settings_api::keep_settings(st),
                        Err(other) => st.keys_refused = Some(settings_api::keys_refused(&combo, other)),
                    }
                }
                return None;
            }
            // while a text is being edited, keys are its own
            if st.editor.text_editing() {
                return None;
            }
            // while the crop tool is in hand, only the view's zoom, undo and redo, fullscreen,
            // Close Menu and the interface size keys work (no tool, colour picker, panel or edit)
            let cropping = st.editor.cropping();
            let held_by_crop =
                |s: Shortcut| cropping && !keys::works_while_cropping(s) && interface_size::size_key(s).is_none();
            let Some(shortcut) = st.keymap.shortcut(&combo) else {
                if cropping {
                    return None;
                }
                // keys the app's own don't use, offered to the plugins' bindings
                let plugins = st.plugins.clone()?;
                let (_, shortcut) = plugins.key_press(st, &combo, now);
                return shortcut;
            };
            if held_by_crop(shortcut) {
                return None;
            }
            // the plugins stepping in on the app's commands told first: one may do it in its place
            let plugins = st.plugins.clone();
            if plugins.as_ref().is_some_and(|p| !p.dispatch(shortcut)) {
                return None;
            }
            match interface_size::size_key(shortcut) {
                Some(k) => st.interface_size_key(k),
                None => {
                    if matches!(shortcut, Shortcut::Undo | Shortcut::Redo) {
                        st.editor.undo_asked_by("a key");
                    }
                    keys::press(&mut st.editor, shortcut, now);
                }
            }
            settings_api::keep_settings(st);
            if let Some(plugins) = plugins {
                plugins.command_done(shortcut);
            }
            Some(shortcut)
        })
    }

    /// A key press on the projects screen: only the interface size keys work there, and with no
    /// canvas to zoom, the zoom keys size the interface too (Zoom In larger, Zoom Out smaller,
    /// Zoom To Fit Automatic). Returns the shortcut run, if any.
    pub fn projects_key(&self, key: String, command: bool, shift: bool, alt: bool) -> Option<Shortcut> {
        let combo = KeyCombo { key: keys::key_name(&key), command, shift, alt };
        self.with(|st| {
            let shortcut = st.keymap.shortcut(&combo)?;
            let k = interface_size::size_key(shortcut).or(match shortcut {
                Shortcut::ZoomIn => Some(interface_size::SizeKey::Larger),
                Shortcut::ZoomOut => Some(interface_size::SizeKey::Smaller),
                Shortcut::ZoomToFit => Some(interface_size::SizeKey::Automatic),
                _ => None,
            })?;
            st.interface_size_key(k);
            Some(shortcut)
        })
    }

    /// Undo, as a person asked for it (its button): through the plugins stepping in on the app's
    /// commands, as its key is.
    pub fn undo(&self) -> bool {
        self.by_person(Shortcut::Undo, |e| {
            e.undo_asked_by("its button");
            e.undo()
        })
    }

    /// A press goes down anywhere in the interface: a slider or a colour dragged from here on makes
    /// an undo step of its own, not one with the drag before it.
    pub fn press_begins(&self) {
        self.edit(Editor::press_begins);
    }

    /// The plugins this session works with (`docs/plugins.md`): they read and change its project,
    /// are told what changes in it and are offered the keys the app's own don't use.
    pub fn use_plugins(&self, plugins: Arc<plugins::Plugins>) {
        plugins.take_session(&self.shared);
        self.with(|st| st.plugins = Some(plugins));
    }

    /// The plugins this session works with, if it was given them.
    pub fn plugins(&self) -> Option<Arc<plugins::Plugins>> {
        self.shared.state.lock().plugins.clone()
    }

    /// What plugins set of the interface's colours (`ui.look`): the accent and the area round the
    /// canvas; none, the app's own.
    pub fn plugin_look(&self) -> plugins::PluginLook {
        self.with(|st| st.plugins.as_ref().map(|p| p.look()).unwrap_or_default())
    }

    /// Redo, as a person asked for it (its button): through the plugins stepping in on the app's
    /// commands, as its key is.
    pub fn redo(&self) -> bool {
        self.by_person(Shortcut::Redo, |e| {
            e.undo_asked_by("its button");
            e.redo()
        })
    }

    // ---- the timeline ----

    pub fn timeline(&self) -> TimelineInfo {
        self.edit(|e| e.timeline())
    }

    // ---- the current drawing's layers ----

    /// The current drawing's layers, the top one first.
    pub fn drawing_layers(&self) -> Vec<DrawingLayerInfo> {
        self.edit(|e| e.drawing_layers())
    }

    /// The Properties panel's segments (the drawing layer's kind, "Animation Layer"); none when a
    /// group of rows is selected: the panel then shows the group's cards and its Transform card.
    pub fn property_tabs(&self) -> Vec<String> {
        self.edit(|e| e.property_tabs())
    }

    /// Whether the Properties panel shows its header alone: the selected row has no drawing on
    /// the current frame.
    pub fn properties_blank(&self) -> bool {
        self.edit(|e| e.properties_blank())
    }

    /// Whether the Properties panel's layer tab shows no cards (the selected drawing layer is of
    /// no kind yet).
    pub fn properties_untyped(&self) -> bool {
        self.edit(|e| e.properties_untyped())
    }

    /// A notice to show over the canvas (each given once), such as a fill that found no closed
    /// area or the step an undo took back: shown whole for [`chrome::NOTICE_HOLD`], then faded
    /// out over its own time (see [`chrome::notice_alpha`]).
    pub fn take_notice(&self) -> Option<Notice> {
        self.edit(|e| e.take_timed_notice()).map(|(text, fade_seconds)| Notice {
            text: text.into_owned(),
            hold_seconds: chrome::NOTICE_HOLD,
            fade_seconds,
        })
    }

    /// The lines round an area the fill tool found open, flashed over the canvas: screen points
    /// (x, y after each other, each line closed back to its start), drawn
    /// [`editor::vector::FILL_FLASH_COLOUR`] at [`editor::vector::FILL_FLASH_WIDTH`] and `alpha`,
    /// fading out over [`editor::vector::FILL_FLASH_SECONDS`]; none once gone (draw again until it is).
    pub fn fill_flash(&self) -> Option<FillFlash> {
        let now = self.shared.now();
        self.with(|st| st.editor.fill_flash(now)).map(|(lines, alpha)| FillFlash {
            lines: lines.into_iter().map(|l| l.into_iter().flat_map(|p| [p.x, p.y]).collect()).collect(),
            colour: editor::vector::FILL_FLASH_COLOUR,
            width: editor::vector::FILL_FLASH_WIDTH,
            alpha,
        })
    }

    /// The way of the eraser's stroke over vectors with a Vector Stroke brush, while it is drawn:
    /// screen points (x, y after each other) of an open line, drawn
    /// [`editor::vector::TRIM_LINE_COLOUR`] at [`editor::vector::TRIM_LINE_WIDTH`] over the canvas.
    /// The lines it crosses are trimmed as it lifts. None for any other stroke.
    pub fn trim_line(&self) -> Option<TrimLine> {
        self.with(|st| st.editor.trim_line()).map(|points| TrimLine {
            points: points.into_iter().flat_map(|p| [p.x, p.y]).collect(),
            colour: editor::vector::TRIM_LINE_COLOUR,
            width: editor::vector::TRIM_LINE_WIDTH,
        })
    }

    /// Whether pictures the project's file left packed are being unpacked, or symbols' frames
    /// the frame shown owes are being drawn ahead, or the picture behind an open symbol is being
    /// made (the screen is drawn again as they come), or one came since this was last asked.
    pub fn pictures_unpacking(&self) -> bool {
        let count = tooncraft_engine::raster::unpacked_count();
        let ahead = editor::symbols_ahead::made_count();
        let contexts = editor::context_ahead::made_count();
        let (came, owed) = self.with(|st| {
            let coming = st.editor.context_coming();
            let owed = st.editor.symbols_owed();
            let unpacked = std::mem::replace(&mut st.unpacked_seen, count) != count;
            let drawn = owed && std::mem::replace(&mut st.ahead_seen, ahead) != ahead;
            let made = std::mem::replace(&mut st.context_seen, contexts) != contexts;
            let came = unpacked || drawn || made;
            (came, owed || coming)
        });
        came || owed || tooncraft_engine::unpack::unpacking()
    }

    /// Layer `index`'s thumbnail, `width` x `height` pixels.
    pub fn drawing_layer_thumbnail(&self, index: u32, width: u32, height: u32) -> Option<Thumbnail> {
        let (w, h) = (width.clamp(1, 1024), height.clamp(1, 1024));
        self.edit(|e| e.drawing_layer_thumbnail(index as usize, w, h)).map(|pixels| Thumbnail {
            width: w,
            height: h,
            pixels,
        })
    }

    pub fn select_drawing_layer(&self, index: u32) {
        self.edit(|e| e.select_drawing_layer(index as usize));
    }

    pub fn add_drawing_layer(&self) {
        self.edit(|e| !e.refuse_action(Action::OnRow) && e.add_drawing_layer());
    }

    /// The Layers panel's "+" › Group: a group inside the selected layer when it is an open group
    /// (at its top), else right above it; selected.
    pub fn add_layer_group(&self) {
        self.edit(|e| !e.refuse_action(Action::OnRow) && e.add_layer_group());
    }

    /// The timeline's Add Layer › Group: a group of rows placed as Layer is.
    pub fn add_row_group(&self) {
        self.edit(Editor::add_row_group);
    }

    /// Folds group `index` of `list` away (or opens it): its triangle. Not an undo step.
    pub fn set_group_collapsed(&self, list: LayerList, index: u32, collapsed: bool) {
        self.edit(|e| e.set_group_collapsed(list, index as usize, collapsed));
    }

    /// A drag refused for leaving or joining a locked group, or for dragging drawings from a locked
    /// or hidden row, or an edit or a press on the canvas refused for a locked or hidden layer or
    /// row: the alert asking to unlock it (or show it); or the background painted on (a layer to
    /// draw on offered), or a layer the smudge can't smear (made pixels).
    pub fn locked_group_prompt(&self) -> Option<crate::brush_api::Confirm> {
        use crate::editor::Refused;
        self.edit(|e| {
            e.locked_prompt().map(|(name, kind, why)| {
                let (state, message, confirm) = match why {
                    Refused::Paper => {
                        let (what, confirm) = match e.row_offered() {
                            Some(row) => (format!("Draw on \u{201c}{row}\u{201d} instead."), "Select Layer"),
                            None => ("Add a layer to draw on.".to_owned(), "Add Layer"),
                        };
                        return crate::brush_api::Confirm {
                            title: "Nothing to Draw On".to_owned(),
                            message: format!("\u{201c}{name}\u{201d} holds only a color. {what}"),
                            confirm: confirm.to_owned(),
                        };
                    }
                    Refused::NeedsPixels => {
                        return crate::brush_api::Confirm {
                            title: "Rasterize Layer".to_owned(),
                            message: format!("\u{201c}{name}\u{201d} can be smudged once it is made of pixels."),
                            confirm: "Rasterize".to_owned(),
                        };
                    }
                    Refused::GroupLocked => ("Locked", "is locked, so nothing can be moved in or out of it.", "Unlock"),
                    Refused::RowLocked => ("Locked", "is locked, so its drawings can't be moved.", "Unlock"),
                    Refused::RowHidden => ("Hidden", "is hidden, so its drawings can't be moved.", "Show"),
                    Refused::Locked => ("Locked", "is locked, so it can't be changed.", "Unlock"),
                    Refused::Hidden => ("Hidden", "is hidden, so it can't be changed.", "Show"),
                };
                crate::brush_api::Confirm {
                    title: format!("{kind} {state}"),
                    message: format!("\u{201c}{name}\u{201d} {message}"),
                    confirm: confirm.to_owned(),
                }
            })
        })
    }

    /// The alert's answer: unlock (or show) the group or row (the move isn't made again), or leave
    /// it.
    pub fn answer_locked_group_prompt(&self, unlock: bool) -> bool {
        self.edit(|e| e.answer_locked_prompt(unlock))
    }

    pub fn set_drawing_layer_visible(&self, index: u32, visible: bool) {
        self.edit(|e| e.set_drawing_layer_visible(index as usize, visible));
    }

    pub fn rename_drawing_layer(&self, index: u32, name: String) {
        self.edit(|e| e.rename_drawing_layer(index as usize, &name));
    }

    /// Runs a layer menu's action on layer `index` (Lock, Unlock, Duplicate and Delete on the
    /// selected one: on every layer selected beside it too); false when it did nothing (or isn't
    /// made yet).
    pub fn layer_action(&self, index: u32, action: LayerAction) -> bool {
        self.edit(|e| run_layer_action(e, index as usize, action))
    }

    /// As [`Session::layer_action`], on the layer whose id is `layer` (the one its menu was opened
    /// on): nothing when the drawing shown isn't that layer's any more (another came in as it
    /// plays).
    pub fn layer_action_on(&self, layer: u64, action: LayerAction) -> bool {
        self.edit(|e| e.place_of_layer(layer).is_some_and(|i| run_layer_action(e, i, action)))
    }

    /// As [`Session::rename_drawing_layer`], the layer whose id is `layer`, if the drawing shown
    /// still holds it.
    pub fn rename_layer_on(&self, layer: u64, name: String) -> bool {
        self.edit(|e| e.place_of_layer(layer).is_some_and(|i| e.rename_drawing_layer(i, &name)))
    }

    /// The menu of layer `index` of the current drawing (tap the selected layer), in its groups.
    pub fn layer_menu(&self, index: u32) -> Vec<Vec<LayerAction>> {
        self.edit(|e| {
            let i = index as usize;
            let layer = e.drawing_layers().into_iter().find(|l| l.index == index);
            let (locked, fill_reference) = layer.as_ref().map_or((false, false), |l| (l.locked, l.fill_reference));
            // only a pixel layer's transparency can be locked
            let symbol = layer.as_ref().is_some_and(|l| l.symbol);
            let untyped = layer.as_ref().is_some_and(|l| l.untyped);
            let guide = layer.as_ref().map(|l| l.guide);
            let alpha_lock =
                layer.filter(|l| !l.vector && !l.group && !l.symbol && !l.path && !l.untyped).map(|l| l.alpha_lock);
            let paste = e.can_paste_layers();
            let merges = Merges {
                rasterize: e.can_rasterize_layer(i),
                down: e.can_merge_down(i),
                all: e.can_merge_all_visible(),
                vector_layer: e.can_create_vector_layer(i),
                vector_group: e.can_create_vector_group(i),
            };
            let mut groups =
                layer_actions(locked, alpha_lock, fill_reference, e.layer_mask_menu(i), merges, paste, symbol);
            use LayerAction as LA;
            let fill = [LA::SetAsFillReference, LA::RemoveFillReference];
            with_guide(&mut groups, fill, guide, [LA::SetAsGuide, LA::RemoveGuide]);
            // a layer of no kind yet holds nothing to clear
            if untyped {
                for g in &mut groups {
                    g.retain(|a| *a != LayerAction::Clear);
                }
                groups.retain(|g| !g.is_empty());
            }
            groups
        })
    }

    /// The menu of row `index` (tap the selected row; the paper's at its place after the last
    /// row), in its groups.
    pub fn row_menu(&self, index: u32) -> Vec<Vec<RowAction>> {
        self.edit(|e| {
            let i = index as usize;
            if e.is_paper_row(i) {
                return e.paper_menu();
            }
            let row = e.timeline().rows.into_iter().find(|r| r.index == index);
            let (locked, onion, alpha, fill, group, placed) = row
                .map_or((false, false, false, false, false, false), |r| {
                    (r.locked, r.onion_skin, r.alpha_lock, r.fill_reference, r.group, r.transform_layer)
                });
            let mut groups = row_actions(
                locked,
                onion,
                alpha,
                fill,
                e.row_mask_menu(i),
                group || placed,
                e.can_paste_rows(),
                e.can_merge_rows_down(i),
            );
            let fill = [RowAction::SetAsFillReference, RowAction::RemoveFillReference];
            with_guide(&mut groups, fill, e.row_guide(i), [RowAction::SetAsGuide, RowAction::RemoveGuide]);
            // a transform layer draws nothing: no fill reference, symbol, rasterizing or masks
            if placed {
                use RowAction as A;
                let keep = [A::Rename, A::Lock, A::Unlock, A::Copy, A::PasteAbove, A::Duplicate, A::Delete];
                for g in &mut groups {
                    g.retain(|a| keep.contains(a));
                }
                groups.retain(|g| !g.is_empty());
            }
            // property rows hidden under it: Show All Properties, in a group of its own before the last
            if e.key_rows_hidden_under(i) {
                let at = groups.len().saturating_sub(1);
                groups.insert(at, vec![RowAction::ShowAllProperties]);
            }
            groups
        })
    }

    /// Runs a row menu's action on row `index` (Lock, Unlock, Duplicate, Clear and Delete on the
    /// selected one: on every row selected beside it too); false when it did nothing (or isn't
    /// made yet).
    pub fn row_action(&self, index: u32, action: RowAction) -> bool {
        let i = index as usize;
        let list = LayerList::Rows;
        // the paper's row: its own menu's few
        if self.edit(|e| e.is_paper_row(i)) {
            return self.edit(|e| match action {
                RowAction::Lock => e.set_paper_locked(true),
                RowAction::Unlock => e.set_paper_locked(false),
                RowAction::PasteAbove => e.paste_rows(false),
                RowAction::ShowAllProperties => e.show_all_key_rows_of(i),
                _ => false,
            });
        }
        // drawn away from this thread, a long row's frames under a progress sheet
        if action == RowAction::Rasterize {
            return self.rasterize_rows(i);
        }
        if action == RowAction::MergeDown {
            return self.merge_rows(i);
        }
        self.edit(|e| match action {
            RowAction::Lock => e.lock_chosen(list, i, true),
            RowAction::Unlock => e.lock_chosen(list, i, false),
            RowAction::EnableOnionSkin => e.set_layer_onion_skin(i, true),
            RowAction::DisableOnionSkin => e.set_layer_onion_skin(i, false),
            RowAction::Copy => e.copy_rows(i),
            RowAction::PasteAbove => e.paste_rows(false),
            RowAction::Duplicate => e.duplicate_chosen(list, i),
            RowAction::Clear => e.clear_chosen_rows(i),
            RowAction::Delete => {
                !e.refuse_action(Action::Delete { list, index: i, alone: false }) && e.delete_chosen(list, i)
            }
            RowAction::SetAsFillReference | RowAction::RemoveFillReference => e.toggle_row_fill_reference(i),
            RowAction::SetAsGuide | RowAction::RemoveGuide => e.toggle_row_guide(i),
            RowAction::LockTransparency | RowAction::UnlockTransparency => e.toggle_row_alpha_lock(i),
            RowAction::ToggleMask => e.toggle_row_mask(i),
            RowAction::HideMask => e.set_row_mask_hidden(i, true),
            RowAction::ShowMask => e.set_row_mask_hidden(i, false),
            RowAction::InvertMask => e.invert_row_mask(i),
            RowAction::CreateSymbol => e.create_symbol_from_rows(i),
            RowAction::ShowAllProperties => e.show_all_key_rows_of(i),
            // renaming asks the interface for the name (rename_layer); the rest come later
            _ => false,
        })
    }

    /// The Symbol and Time cards of the selected drawing layer, when it is a symbol layer.
    pub fn symbol_card(&self) -> Option<SymbolCard> {
        self.edit(|e| e.symbol_card())
    }

    /// The Symbol card's Use own Frame Rate switch; one undo step.
    pub fn set_symbol_own_rate(&self, on: bool) -> bool {
        self.edit(|e| e.set_symbol_own_rate(on))
    }

    /// The Symbol card's Muted switch; one undo step.
    pub fn set_symbol_muted(&self, on: bool) -> bool {
        self.edit(|e| e.set_symbol_muted(on))
    }

    /// The Time card's slider (whole frames from 1); one undo step while it is dragged.
    pub fn set_symbol_time(&self, time: u32) -> bool {
        self.edit(|e| e.set_symbol_time(time))
    }

    /// The Symbol card's Loop Mode row and its list (one group, "LOOP MODES"), for the selected
    /// symbol layer.
    pub fn symbol_loop_picker(&self) -> Option<BlendPicker> {
        let card = self.edit(|e| e.symbol_card())?;
        Some(BlendPicker {
            label: card.loop_label,
            groups: vec![ChoiceGroup {
                title: Some("LOOP MODES".to_owned()),
                items: LOOP_MODES.iter().map(|m| (*m).to_owned()).collect(),
                icons: Vec::new(),
            }],
            chosen: Some(card.loop_mode),
        })
    }

    /// The Loop Mode list's item `index` picked for the selected symbol layer; one undo step.
    pub fn choose_symbol_loop(&self, index: u32) -> bool {
        self.edit(|e| e.set_symbol_loop(index as usize))
    }

    /// The Clip row's list (the project's symbol clips the selected symbol layer can show, one
    /// group), the current one lit.
    pub fn symbol_clip_picker(&self) -> Option<BlendPicker> {
        let (list, now) = self.edit(|e| e.symbol_clips())?;
        let chosen = list.iter().position(|(id, _)| *id == now).map(|i| i as u32);
        let label = self.edit(|e| e.symbol_card()).map(|c| c.clip_name).unwrap_or_default();
        Some(BlendPicker {
            label,
            groups: vec![ChoiceGroup {
                title: Some("ANIMATION CLIPS".to_owned()),
                items: list.into_iter().map(|(_, name)| name).collect(),
                icons: Vec::new(),
            }],
            chosen,
        })
    }

    /// The Clip row's list's item `index` picked: the selected symbol layer shows that clip. One
    /// undo step.
    pub fn choose_symbol_clip(&self, index: u32) -> bool {
        self.edit(|e| {
            let Some((list, _)) = e.symbol_clips() else { return false };
            let Some(&(id, _)) = list.get(index as usize) else { return false };
            e.replace_symbol_clip(id)
        })
    }

    /// The breadcrumb while a symbol is open: the clip it was entered from, and its own.
    pub fn symbol_path(&self) -> Option<SymbolPath> {
        self.edit(|e| e.symbol_path())
    }

    /// The breadcrumb's left half: back to the clip the open symbol was entered from.
    pub fn leave_symbol(&self) -> bool {
        self.edit(|e| e.leave_symbol())
    }

    /// Whether a tap on the Layers panel's empty list (an empty frame) offers Paste: layers are
    /// copied and the selected row takes them.
    pub fn layers_paste_offered(&self) -> bool {
        self.edit(|e| e.layers_paste_offered())
    }

    /// Pastes the copied layers into the current drawing (a new one on an empty frame).
    pub fn paste_layers(&self) -> bool {
        let (done, waiting) = self.edit(|e| (e.paste_layers(), e.system_paste_waiting()));
        // (a picture another app copied is read in by the interface, then pasted)
        if !done && !waiting {
            applog::work::told("clipboard", true, "paste layers: nothing put in (none copied, or the row takes none)");
        }
        done
    }

    pub fn rename_layer(&self, index: u32, name: String) {
        self.edit(|e| e.rename_layer(index as usize, &name));
    }

    /// What the drawing menu offers, in its groups, for the drawing it was opened on (the one a
    /// tap on the grid last opened it for) and those selected with it; on the selected row's empty
    /// current frame, the empty frame's menu.
    pub fn drawing_menu(&self) -> Vec<Vec<DrawingAction>> {
        self.edit(|e| e.drawing_menu())
    }

    /// Runs a drawing menu's action on the drawing it was opened on and those selected with it.
    pub fn drawing_action(&self, action: DrawingAction) -> bool {
        self.edit(|e| e.drawing_action(action))
    }

    // ---- pictures copied in other apps ----

    /// The system's clipboard holds a picture another app copied, `stamp` telling one copy from the
    /// next (none: no picture there): the interfaces say so as the app comes to the front and as
    /// the clipboard changes. A copy not seen before is newer than what was copied here, and Paste
    /// takes it (the app never puts pictures on the system's clipboard itself).
    pub fn note_system_picture(&self, stamp: Option<u64>) {
        self.with(|st| st.editor.note_system_picture(stamp));
    }

    /// Whether a Paste asked for the picture on the system's clipboard since last asked: the
    /// interface reads it then and hands it to [`Session::paste_picture`].
    pub fn take_system_paste(&self) -> bool {
        self.with(|st| st.editor.take_system_paste())
    }

    /// A picture's file (PNG, JPEG, GIF, WebP …) from the system's clipboard as a new layer above
    /// the selected one, centred and shrunk to fit. False when it couldn't be read or put in.
    pub fn paste_picture(&self, bytes: Vec<u8>) -> bool {
        let Ok(picture) = library_import::decode_picture(&bytes) else { return false };
        self.edit(|e| e.paste_picture(&picture))
    }

    /// As [`Session::paste_picture`], for a picture the system hands over as straight RGBA,
    /// `width` × `height`, row by row.
    pub fn paste_picture_rgba(&self, width: u32, height: u32, rgba: Vec<u8>) -> bool {
        if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
            return false;
        }
        let picture = library_import::Picture { width, height, frames: vec![(rgba, 0)] };
        self.edit(|e| e.paste_picture(&picture))
    }

    pub fn scenes(&self) -> Scenes {
        self.edit(|e| {
            let (names, open) = e.scenes();
            Scenes { names, open: open as u32 }
        })
    }

    /// The scenes popover's "+": a new scene opened (see [`Editor::add_scene`]); the project is
    /// saved at once (off the interface's thread, by the clock's next look).
    pub fn add_scene(&self) {
        let now = self.shared.now();
        self.with(|st| {
            if st.editor.add_scene() {
                st.autosave.due_now(now);
            }
        });
    }

    /// Scene `index` picked in the scenes popover (see [`Editor::select_scene`]); the project is
    /// saved at once, as by [`Session::add_scene`].
    pub fn select_scene(&self, index: u32) {
        let now = self.shared.now();
        self.with(|st| {
            let openings = st.editor.scene_openings();
            st.editor.select_scene(index as usize);
            if st.editor.scene_openings() != openings {
                st.autosave.due_now(now);
            }
        });
    }

    /// Starts dragging the end grip (`end`) or the start grip of the selected drawing (the others
    /// selected with it following).
    pub fn retime_begin(&self, end: bool) -> bool {
        self.edit(|e| e.retime_begin(end))
    }

    /// Starts dragging the end grip (`end`) or the start grip of drawing `drawing`, the current one
    /// or one selected beside it (all of them following).
    pub fn retime_drawing_begin(&self, drawing: u64, end: bool) -> bool {
        self.edit(|e| e.retime_drawing_begin(drawing, end))
    }

    /// The grip has moved `frames` frames from where it started.
    pub fn retime_to(&self, frames: i32) {
        self.edit(|e| e.retime_to(frames));
    }

    pub fn retime_end(&self) {
        self.edit(Editor::retime_end);
    }

    /// The selected drawing layer's opacity (none on an empty frame).
    pub fn drawing_layer_opacity(&self) -> Option<f32> {
        self.edit(|e| e.drawing_layer_opacity())
    }

    pub fn set_drawing_layer_opacity(&self, opacity: f32) {
        self.edit(|e| e.set_drawing_layer_opacity(opacity));
    }

    /// The selected row's opacity.
    pub fn layer_opacity(&self) -> f32 {
        self.edit(|e| e.layer_opacity())
    }

    pub fn set_layer_opacity(&self, opacity: f32) {
        self.edit(|e| e.set_layer_opacity(opacity));
    }

    pub fn go_to_frame(&self, frame: u32) {
        applog::trail_replacing("frame", &format!("moved to frame {frame}"));
        self.edit(|e| e.go_to_frame(frame));
    }

    /// The timeline's previous button: a frame back, or a drawing back as Settings says.
    pub fn previous_frame(&self) {
        self.with(|st| {
            if st.prefs.index(Pref::StepButtons) == 1 {
                st.editor.previous_drawing();
            } else {
                st.editor.previous_frame();
            }
        });
    }

    /// The timeline's next button: a frame on, or a drawing on as Settings says.
    pub fn next_frame(&self) {
        self.with(|st| {
            if st.prefs.index(Pref::StepButtons) == 1 {
                st.editor.next_drawing();
            } else {
                st.editor.next_frame();
            }
        });
    }

    pub fn select_layer(&self, index: u32) {
        self.edit(|e| e.select_layer(index as usize));
    }

    pub fn set_layer_visible(&self, index: u32, visible: bool) {
        self.edit(|e| e.set_layer_visible(index as usize, visible));
    }

    pub fn set_background_visible(&self, visible: bool) {
        self.edit(|e| e.set_background_visible(visible));
    }

    /// A tap on the timeline's paper row (its header or its cells): the paper's row selected.
    pub fn select_paper(&self) {
        self.edit(Editor::select_paper);
    }

    /// Whether the paper's row is the selected one (the Properties panel shows its cards).
    pub fn paper_selected(&self) -> bool {
        self.edit(|e| e.paper_selected())
    }

    /// The Properties panel's cards while the paper's row is selected (no tabs, nothing above
    /// them): an untitled one with Color, an untitled one with Infinite Background and Include in
    /// Symbols. Their rows change through the effects' calls (`edit_card_colour`, `set_effect_flag`).
    pub fn paper_cards(&self) -> Vec<crate::editor::EffectCard> {
        self.edit(|e| e.paper_cards())
    }

    pub fn add_layer(&self) {
        self.edit(Editor::add_layer);
    }

    /// The timeline's "+" menu, in its groups: Camera while the scene has none, Group, Layer.
    pub fn row_add_menu(&self) -> Vec<Vec<RowAddItem>> {
        self.edit(|e| e.row_add_menu())
    }

    /// Runs the "+" menu's item.
    pub fn row_add(&self, item: RowAddItem) -> bool {
        self.edit(|e| match item {
            // the interface opens the Add Audio alert
            RowAddItem::Audio | RowAddItem::Video | RowAddItem::Image | RowAddItem::ImageSequence => false,
            RowAddItem::Camera => e.add_camera(),
            RowAddItem::TransformLayer => e.add_transform_layer(),
            RowAddItem::Group => e.add_row_group(),
            RowAddItem::Layer => e.add_layer(),
        })
    }

    /// Whether the selected row is the scene's camera (the Properties panel shows its cards).
    pub fn camera_selected(&self) -> bool {
        self.edit(|e| e.camera_selected())
    }

    /// The Properties panel's cards for the camera, after its Transform card: Resolution and
    /// Outside Darkening; none for another row. Their rows change through the effects' calls
    /// (`set_effect_number`, `set_effect_flag`).
    pub fn camera_cards(&self) -> Vec<crate::editor::EffectCard> {
        self.edit(|e| e.camera_cards())
    }

    /// What the canvas shows of the camera (its outline, and the outside darkened), in screen
    /// units; none without a visible camera.
    pub fn camera_overlay(&self) -> Option<CameraOverlay> {
        self.edit(|e| e.camera_overlay())
    }

    pub fn add_drawing(&self) {
        self.edit(|e| !e.refuse_action(Action::OnRows) && e.add_drawing());
    }

    pub fn duplicate_drawing(&self) {
        self.edit(|e| !e.refuse_action(Action::DuplicateDrawing) && e.duplicate_drawing());
    }

    pub fn extend_drawing(&self) {
        self.edit(|e| !e.refuse_action(Action::OnRows) && e.extend_drawing());
    }

    pub fn delete_drawing(&self) {
        self.edit(|e| !e.refuse_action(Action::OnRow) && e.delete_drawing());
    }

    pub fn set_fps(&self, fps: u32) {
        self.edit(|e| e.set_fps(fps));
    }

    pub fn set_onion_skin(&self, on: bool) {
        self.edit(|e| e.set_onion_skin(on));
    }

    pub fn onion_settings(&self) -> OnionSettings {
        self.edit(|e| e.onion.into())
    }

    pub fn set_onion_settings(&self, settings: OnionSettings) {
        self.edit(|e| {
            let o = settings.apply(&e.onion);
            e.set_onion_settings(o);
        });
    }

    /// The onion skin popover's out-of-peg button at `distance` (negative before, positive after,
    /// 0 the middle one), as the editor toggles it. Whether the neighbour was given a
    /// transform.
    pub fn toggle_onion_peg(&self, distance: i32) -> bool {
        self.edit(|e| e.toggle_onion_peg(distance))
    }

    /// Sets the onion skin's opacity at `distance` (negative before, positive after); linked, the
    /// other side's follows.
    pub fn set_onion_opacity(&self, distance: i32, opacity: f32) {
        self.edit(|e| {
            let mut o = e.onion;
            o.set_opacity(distance, opacity);
            e.set_onion_settings(o);
        });
    }

    pub fn loop_settings(&self) -> LoopSettings {
        self.edit(|e| {
            let l = e.looping;
            LoopSettings { enabled: l.enabled, start: l.start, end: l.end, boomerang: l.mode == LoopMode::Boomerang }
        })
    }

    pub fn set_loop_settings(&self, settings: LoopSettings) {
        self.edit(|e| {
            e.set_loop(Loop {
                enabled: settings.enabled,
                start: settings.start.map(|v| v.max(1)),
                end: settings.end.map(|v| v.max(1)),
                mode: if settings.boomerang { LoopMode::Boomerang } else { LoopMode::Normal },
            })
        });
    }

    pub fn set_looping(&self, on: bool) {
        self.edit(|e| e.set_looping(on));
    }

    /// The loop popover's Start (`start`) or End field as it shows (unset: 0 for the start, the
    /// clip's length for the end).
    pub fn loop_field(&self, start: bool) -> String {
        self.edit(|e| e.loop_field(start).to_string())
    }

    /// Text typed into the loop popover's Start (`start`) or End field: a whole number sets it
    /// (a frame from 1), anything else leaves it. Whether it was taken.
    pub fn type_loop_field(&self, start: bool, text: String) -> bool {
        self.edit(|e| e.type_loop_field(start, &text))
    }

    pub fn set_magnetic(&self, on: bool) {
        self.edit(|e| e.set_magnetic(on));
    }

    pub fn set_keyframe_mode(&self, on: bool) {
        self.edit(|e| e.set_keyframe_mode(on));
    }

    /// The open scene's timeline frame width set (interface units; kept within the timeline's
    /// least and most): each scene keeps its own, as the timeline's `frame_width` gives it.
    pub fn set_timeline_frame_width(&self, width: f32) {
        self.edit(|e| e.set_frame_width(width));
    }

    /// The open clip's timeline frame width (interface units), as the timeline's `frame_width`
    /// gives it (read alone while a pinch changes it).
    pub fn timeline_frame_width(&self) -> f32 {
        self.edit(|e| e.frame_width())
    }

    pub fn set_timeline_expanded(&self, on: bool) {
        self.edit(|e| e.set_timeline_expanded(on));
    }

    pub fn play_pause(&self) {
        // (the time read once the session is held: a wait for it is no part of the play, whose
        // sound starts after it)
        self.edit(|e| e.play_pause(self.shared.now()));
    }

    /// Steps playback to now; true when what is shown changed since the interface was last told so
    /// here (the canvas's own thread steps playback too, on Android: see `playback_steps`). Called
    /// every display frame while playing; an interface slow to draw a change is told of fewer. While
    /// sound plays, the frame is the one the sound heard now belongs to.
    pub fn tick(&self) -> bool {
        let now = self.shared.now();
        // (vector layers' sharp pictures being drawn or sent change nothing but the canvas, which
        // draws on for them: see [`Session::wants_frames`] and `idle_frames`)
        self.with(|st| {
            let stepped = playback_steps::step(&self.shared, st);
            let run = st.editor.playing().then(|| st.editor.playback_place().0);
            let told = st.follow.asks(now, st.editor.revision(), run, stepped);
            if told {
                st.sound.watch.told();
            }
            told
        })
    }

    pub fn is_playing(&self) -> bool {
        self.edit(|e| e.playing())
    }

    /// Whether [`Session::tick`] is wanted on every display frame besides playback: a Liquify
    /// stroke resting, or the canvas gliding after a two-finger gesture.
    pub fn wants_frames(&self) -> bool {
        self.edit(|e| e.liquify_wants_frames() || e.view_gliding()) || self.with(|st| st.sharp.busy())
    }

    pub fn fast_reverse(&self) {
        self.edit(Editor::fast_reverse);
    }

    pub fn fast_forward(&self) {
        self.edit(Editor::fast_forward);
    }

    // ---- the project file ----

    /// The open project as a project file's bytes (for the interface to write where it will).
    pub fn project_file(&self) -> Result<Vec<u8>, FileError> {
        // copied under the lock (its pictures are shared, not copied), packed outside it
        let (project, state) = self.with(|st| {
            let mut state = st.editor.edit_state();
            state.minutes_open = st.backup.minutes;
            (st.editor.project_to_keep(), state)
        });
        Ok(projfile::write(&project, &state, unix_now())?)
    }

    /// Saves the open project as a project file at `path`, replacing what is there only once the
    /// whole file is written.
    pub fn save_project(&self, path: String) -> Result<(), FileError> {
        let bytes = self.project_file()?;
        write_whole(std::path::Path::new(&path), &bytes).map_err(|e| FileError::Io { reason: format!("{path}: {e}") })
    }

    /// Opens the project file in `bytes` in place of the open project, with the editor where the
    /// file says it was. The open project is left as it was if the file can't be read.
    pub fn open_project_file(&self, bytes: Vec<u8>) -> Result<OpenedProject, FileError> {
        let opened = projfile::read(&bytes)?;
        Ok(self.open_read(opened, None))
    }

    /// Opens the project file (or unpacked project folder) at `path`, as [`Session::open_project_file`].
    /// [`Session::save`] then saves it back to that file. A file another window of the app has open is
    /// refused; from here on until the project is left this window has it.
    pub fn open_project(&self, path: String) -> Result<OpenedProject, FileError> {
        let started = Instant::now();
        let at = std::path::Path::new(&path);
        let folder = at.is_dir();
        let what =
            if folder { "a project folder".to_owned() } else { format!("a {} file", applog::work::kind_of(&path)) };
        applog::work::told("open", false, &format!("opening {what}"));
        let read = if folder {
            projfile::read_folder(at).map_err(FileError::from).map(|opened| (opened, None, 0))
        } else {
            let len = std::fs::metadata(at).map_or(0, |m| m.len());
            let free = self.memory_free();
            // (a project left a moment ago whose thumbnails are still drawn takes memory)
            finishing::project_opens();
            held::Hold::take(at).and_then(|hold| {
                // a file that can't be read: the copy kept from the save before opens in its place
                let read = || {
                    read_known_within(at, free)
                        .map(|read| changes::known(at, read))
                        .or_else(|e| save_guard::read_previous(at, &e, free).ok_or(e))
                };
                let mut opened = read()?;
                // changes beside the file that the read never saw (their file couldn't be opened for a
                // moment): read once more, and never opened without them
                if changes::tidy(&mut opened.1).is_err() {
                    let found = opened.1.found.take();
                    opened = read()?;
                    opened.1.found = opened.1.found.or(found);
                    changes::tidy(&mut opened.1)
                        .map_err(|e| FileError::Io { reason: format!("{}: {e}", at.display()) })?;
                }
                Ok((opened.0, Some((opened.1, hold)), usize::try_from(len).unwrap_or(usize::MAX)))
            })
        };
        let (opened, file, bytes) = read.inspect_err(|e| {
            // (which project another window has open is the person's own to know)
            let why = match e {
                FileError::OpenElsewhere { .. } => "it is open in another window".to_owned(),
                _ => applog::work::hidden(&e.to_string(), &path),
            };
            applog::work::told(
                "open",
                true,
                &format!("{what} couldn't be opened ({} ms): {why}", started.elapsed().as_millis()),
            );
        })?;
        let counts = save_guard::Counts::of(&opened.project);
        let report = self.open_read(opened, file);
        // the current frame's pictures unpacked before the open is over: it shows whole at once
        let now = self.with(|st| st.editor.pictures_now());
        let shown = now.len();
        tooncraft_engine::unpack::unpack_now(now);
        applog::work::told(
            "open",
            false,
            &format!(
                "{what} read in {} ms ({} KB, {}; {shown} pictures unpacked for the first frame; pictures packed {} MB, unpacked {} MB of {} MB)",
                started.elapsed().as_millis(),
                bytes / 1024,
                counts.line(),
                tooncraft_engine::unpack::packed_bytes() >> 20,
                tooncraft_engine::unpack::held_bytes() >> 20,
                tooncraft_engine::unpack::limit() >> 20
            ),
        );
        Ok(report)
    }

    /// What the system says of the device's memory (bytes; 0 where it doesn't say): all of it,
    /// what is free now, and the most it means the app to take. The pictures a project's file left
    /// packed are unpacked within a budget made from them (see `editor::ahead::pictures_budget`),
    /// and a project file too big for what is free isn't opened (the open says why).
    pub fn set_memory(&self, total: u64, available: u64, app: u64) {
        let known = |n: u64| (n > 0).then_some(n);
        let facts = MemoryFacts { total: known(total), available: known(available), app: known(app) };
        let budget = facts.pictures_budget();
        self.with(|st| {
            st.memory = facts;
            st.editor.set_symbol_frames_budget(Some(facts.gpu_frames_budget()));
            st.editor.set_symbol_processor_budget(facts.processor_frames_budget());
            st.editor.set_undo_budget(facts.undo_budget());
            st.editor.set_effects_budget(facts.effects_budget());
            st.media.deck.set_fit(facts.video_fit());
        });
        tooncraft_engine::unpack::set_budget(budget);
        let fit = facts.video_fit();
        log::info!(
            "memory: {} MB, {} MB free, the app's share {} MB: pictures unpacked within {} MB, undo kept in memory \
             within {} MB, effects within {} MB, video pictures within {} MB",
            facts.total.unwrap_or(0) >> 20,
            facts.available.unwrap_or(0) >> 20,
            facts.app.unwrap_or(0) >> 20,
            budget >> 20,
            facts.undo_budget() >> 20,
            facts.effects_budget() >> 20,
            if fit == usize::MAX { video::DEFAULT_BUDGET >> 20 } else { fit >> 20 }
        );
    }

    /// Whether every picture the current frame shows is unpacked (those that aren't are asked for
    /// first: a clear picture shows in their place meanwhile), and the symbols' frames it owed to
    /// the thread drawing ahead are drawn.
    pub fn frame_pictures_ready(&self) -> bool {
        let (now, symbols) = self.with(|st| (st.editor.pictures_now(), st.editor.symbols_ready_now()));
        let ready = now.is_empty();
        tooncraft_engine::unpack::unpack_soon(now, true);
        ready && symbols
    }

    /// Whether the last frame drawn showed everything the current frame holds (a symbol layer it
    /// owed the thread drawing ahead, or a picture not made yet, is drawn again as it comes).
    pub fn frame_drawn_whole(&self) -> bool {
        self.with(|st| st.editor.frame_drawn_whole())
    }

    /// Whether the last frame drawn left symbol layers showing what they showed, their frames
    /// owed to the thread drawing ahead (to measure: see `editor::symbols_ahead`).
    pub fn symbols_owed(&self) -> bool {
        self.with(|st| st.editor.symbols_owed())
    }

    /// Whether a frame of the project opened last has been drawn: until then an open isn't over
    /// (see `ProjectLibrary::settled`).
    pub fn project_shown(&self) -> bool {
        let opens = self.shared.state.lock().opens;
        opens > 0 && self.shared.drawn_opens.load(std::sync::atomic::Ordering::Acquire) == opens
    }

    /// What covers the canvas until the window attached last (see [`Session::attach_window`]) has
    /// shown a frame of its own: the surround and the page as its first frame lays them (an empty
    /// window shows black, and the first frame waits on the GPU's start); none once it has. The
    /// interface asks each frame while it covers the canvas.
    pub fn canvas_cover(&self) -> Option<canvas_cover::CanvasCover> {
        self.with(|st| {
            (!self.shared.shown_turn.is_shown(st.render_turn)).then(|| canvas_cover::CanvasCover::of(&st.editor))
        })
    }

    /// Saves the open project back to the file it was opened from, if anything in it changed
    /// since it was read or last saved; true when it wrote the file. Nothing to do for a project
    /// that came from no file. The settings (the editor's state among them: the sliders as left)
    /// are kept first.
    pub fn save(&self) -> Result<bool, FileError> {
        self.with(settings_api::keep_settings);
        self.flush_settings();
        Ok(self.save_timed()?.is_some())
    }

    /// Leaves the open project (back to the projects screen): saves it as [`Session::save`] does (at
    /// once when nothing changed), then lets go of its file, so that nothing saves over it any more.
    /// If it can't be saved, it stays tied to its file and the reason is returned. Only what keeps the
    /// work safe is waited for: the rest is done on a thread of its own (see [`finishing`]).
    pub fn close_project(&self) -> Result<(), FileError> {
        // what is in hand (moved pixels, a Liquify session) is kept before the project goes
        self.edit(Editor::finish_all);
        self.with(settings_api::keep_settings);
        self.flush_settings();
        if let Err(e) = self.save_drawing_for(THUMBNAILS_FOR_LEAVING) {
            self.shared.state.lock().save_watch.leave_failed();
            return Err(e);
        }
        if let (Some(left), hold) = self.let_go_saved() {
            finishing::start(left, hold);
        }
        Ok(())
    }

    /// Leave Without Saving, the alert's way out when leaving failed to save the project
    /// ([`SaveTrouble::leave`]): lets go of its file unsaved, so that it stays as it was last saved
    /// and nothing saves over it any more. The changes since are lost.
    pub fn leave_unsaved(&self) {
        // a Liquify session ended as leaving ends it (only in memory: nothing is written)
        self.edit(Editor::liquify_finish);
        let had = self.with(|st| {
            let had = st.file.is_some();
            drop(let_go_of_file(st));
            st.save_watch = SaveWatch::default();
            had
        });
        if had {
            log::warn!("the project was left without saving: it stays as it was last saved");
        }
    }

    /// The app ends, the open project saved: its file is let go of, for the app's other windows (the
    /// lock beside it taken away), and nothing here saves over it any more.
    pub fn app_ends(&self) {
        self.with(|st| {
            st.file = None;
            st.hold = None;
        });
    }

    /// What to tell the user when the open project couldn't be saved: once at the first failure
    /// since a save last worked (none after, until one works and another fails). Ask after a save.
    pub fn save_trouble(&self) -> Option<SaveTrouble> {
        self.shared.state.lock().save_watch.take()
    }

    /// What to tell the user when no GPU device can be made to draw the canvas, either way: once
    /// a few tries in a row made none (none after, until one is made and they fail again). Ask as
    /// the editor shows.
    pub fn canvas_trouble(&self) -> Option<canvas_trouble::CanvasTrouble> {
        self.shared.state.lock().canvas_watch.take()
    }

    /// The file the open project saves to, if it came from one.
    pub fn project_path(&self) -> Option<String> {
        self.with(|st| st.file.as_ref().map(|p| p.to_string_lossy().into_owned()))
    }

    /// The open project's name.
    pub fn project_name(&self) -> String {
        self.edit(|e| e.project.name.clone())
    }

    // ---- the window (Android) ----

    /// Starts drawing into the window `window` (an id from `NativeWindows.acquire`), `width` ×
    /// `height` pixels. The session owns the window from here on.
    pub fn attach_window(&self, window: u64, width: u32, height: u32) -> Result<(), SessionError> {
        self.detach_window();
        #[cfg(target_os = "android")]
        {
            let Some(native) = window::take(window) else {
                log::error!("the canvas's window {window} wasn't there to draw in");
                return Err(SessionError::Window { reason: format!("no window {window}") });
            };
            let turn = self.with(|st| {
                st.window_size = (width.max(1), height.max(1));
                st.render_turn += 1;
                st.reconfigure = true;
                st.drawn = 0;
                st.render_turn
            });
            let shared = Arc::clone(&self.shared);
            let (tell_ended, ended) = std::sync::mpsc::channel();
            let handle = std::thread::Builder::new()
                .name("tooncraft-render".to_owned())
                .spawn(move || {
                    // (let go of as the thread ends, however it ends)
                    let _ended = tell_ended;
                    // (a frame that fell over takes the canvas's thread with it, and the canvas
                    // stayed blank until the window went: it starts again)
                    let over = || render_turns::turn_over(&shared.state.lock(), turn);
                    render_turns::run_again_if_it_falls_over(over, || {
                        shared.state.lock().drawn = 0;
                        render::run(Arc::clone(&shared), native.clone(), turn);
                    });
                })
                .map_err(|e| {
                    log::error!("the canvas's render thread couldn't start: {e}");
                    SessionError::Window { reason: e.to_string() }
                })?;
            *self.thread.lock().unwrap_or_else(|e| e.into_inner()) = Some(render_turns::RenderThread { handle, ended });
            // the pen's moves wait for the canvas's frames to take them in from now on
            self.shared.frames_take_moves.store(true, std::sync::atomic::Ordering::Release);
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (width, height);
            Err(SessionError::Window { reason: format!("windows are the Android app's only (asked for {window})") })
        }
    }

    pub fn resize_window(&self, width: u32, height: u32) {
        self.with(|st| {
            let size = (width.max(1), height.max(1));
            if st.window_size != size {
                st.window_size = size;
                st.reconfigure = true;
            }
        });
    }

    /// Stops drawing and lets go of the window (call before the platform destroys it). Returns
    /// once the render thread has finished, or after [`render_turns::LET_GO_WAIT`] at most: a
    /// thread still on a slow frame then ends on its own as soon as it is done, drawing nothing
    /// more.
    pub fn detach_window(&self) {
        #[cfg(target_os = "android")]
        {
            let thread = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
            // (no frames to take the moves in: taken as they come again, those waiting now)
            self.shared.frames_take_moves.store(false, std::sync::atomic::Ordering::Release);
            if let Some(thread) = thread {
                // its turn over: it draws nothing more
                self.with(|st| st.render_turn += 1);
                let started = Instant::now();
                if !thread.join_within(render_turns::LET_GO_WAIT) {
                    log::warn!(
                        "the window let go of with its render thread still on a frame after {} ms: it ends on its own",
                        started.elapsed().as_millis()
                    );
                    // (a device the usual way that hasn't drawn yet is stuck in its driver: the
                    // next window's device is made with OpenGL ES)
                    applog::never_drew_let_go();
                }
            }
        }
    }
}

/// The app's version, as both apps show it: the one a release is tagged with (tooncraft.version in
/// android/gradle.properties, read by build.rs), the Android app's version name and the desktop's.
#[uniffi::export]
pub fn core_version() -> String {
    env!("TOONCRAFT_VERSION").to_owned()
}

#[cfg(test)]
mod bend_drag_tests;
#[cfg(test)]
mod bone_flow_tests;
#[cfg(test)]
mod drag_timing_tests;
#[cfg(test)]
mod every_build_tests;
#[cfg(test)]
mod fill_cut_tests;
#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod fx_paused_tests;
#[cfg(test)]
mod key_drag_tests;
#[cfg(test)]
mod layers_timing_tests;
#[cfg(test)]
mod leave_and_return_tests;
#[cfg(test)]
mod long_session_tests;
#[cfg(test)]
mod long_text_tests;
#[cfg(test)]
mod memory_fit_tests;
#[cfg(test)]
mod parent_drag_tests;
#[cfg(test)]
mod playback_frames_tests;
#[cfg(test)]
mod playback_tests;
#[cfg(test)]
mod pointer_tests;
#[cfg(test)]
mod rig_frames_tests;
#[cfg(test)]
mod sharp_tests;
#[cfg(test)]
mod symbol_context_tests;
#[cfg(test)]
mod timed_tries;
#[cfg(test)]
mod undo_frames_tests;
#[cfg(test)]
mod unreadable_tests;
#[cfg(test)]
mod vendored_tests;
#[cfg(test)]
mod video_playback_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// The Help card and the log say the version a release is tagged with, the Android app's version
    /// name and the desktop's, not the crates' own; and it is a version the release workflow takes.
    #[test]
    fn the_version_shown_is_the_one_a_release_is_tagged_with() {
        let properties =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../android/gradle.properties")).unwrap();
        let listed = properties.lines().find_map(|l| l.trim().strip_prefix("tooncraft.version=")).unwrap().trim();
        // or a nightly's, <version>-nightly.<date>.<n>, when the release workflow built it
        let shown = core_version();
        assert!(
            shown == listed || shown.strip_prefix(listed).is_some_and(|rest| rest.starts_with("-nightly.")),
            "{shown}"
        );
        // 1.2.3, or 1.2.3-beta, 1.2.3-beta.4 and the like
        let (numbers, suffix) = listed.split_once('-').unwrap_or((listed, "none"));
        let parts: Vec<&str> = numbers.split('.').collect();
        assert_eq!(parts.len(), 3, "{listed}");
        assert!(parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())), "{listed}");
        assert!(
            suffix.split('.').all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
            "{listed}"
        );
    }

    /// Every row and layer menu item shows an icon before its label, one drawn (as the menus'
    /// actions do): Lock an open padlock, Unlock a closed one; the actions both menus offer alike.
    #[test]
    fn every_row_and_layer_menu_item_has_its_icon() {
        use icons::Icon;
        let masks = MaskMenu { toggle: true, hide: Some(false), invert: true };
        let rows: Vec<RowAction> = [false, true]
            .into_iter()
            .flat_map(|on| row_actions(on, on, on, on, masks, false, true, true).into_iter().flatten())
            .chain([RowAction::ShowMask, RowAction::ShowAllProperties, RowAction::SetAsGuide, RowAction::RemoveGuide])
            .collect();
        for a in &rows {
            assert!(!icons::icon_shapes(row_action_icon(*a)).is_empty(), "{a:?}");
        }
        let merges = Merges { rasterize: true, down: true, all: true, vector_layer: true, vector_group: true };
        let layers: Vec<LayerAction> = [false, true]
            .into_iter()
            .flat_map(|on| layer_actions(on, Some(on), on, masks, merges, true, on).into_iter().flatten())
            .chain([LayerAction::ShowMask, LayerAction::Clear])
            .collect();
        for a in &layers {
            assert!(!icons::icon_shapes(layer_action_icon(*a)).is_empty(), "{a:?}");
        }
        assert_eq!(
            (row_action_icon(RowAction::Lock), row_action_icon(RowAction::Unlock)),
            (Icon::LockOpen, Icon::LockClosed)
        );
        for (r, l) in [
            (RowAction::Rename, LayerAction::Rename),
            (RowAction::Copy, LayerAction::Copy),
            (RowAction::Duplicate, LayerAction::Duplicate),
            (RowAction::SetAsFillReference, LayerAction::SetAsFillReference),
            (RowAction::Rasterize, LayerAction::Rasterize),
            (RowAction::ToggleMask, LayerAction::ToggleMask),
            (RowAction::SetAsGuide, LayerAction::SetAsGuide),
            (RowAction::RemoveGuide, LayerAction::RemoveGuide),
            (RowAction::Clear, LayerAction::Clear),
            (RowAction::Delete, LayerAction::Delete),
        ] {
            assert_eq!(row_action_icon(r), layer_action_icon(l), "{r:?}");
        }
    }

    /// The folder `dir` can't be saved in: a file stands in its place (one only gone is made again by
    /// the save).
    fn no_folder(dir: &std::path::Path) {
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::write(dir, b"").unwrap();
    }

    /// The folder `dir` is back.
    fn folder_back(dir: &std::path::Path) {
        std::fs::remove_file(dir).unwrap();
        std::fs::create_dir_all(dir).unwrap();
    }

    /// A full disk or no folder to save in: the user hears of it once, not at every 30-second save,
    /// and again only after a save has worked in between.
    #[test]
    fn a_save_that_fails_is_told_once_until_one_works_again() {
        let dir = std::env::temp_dir().join(format!("tooncraft-save-trouble-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Saved.tsproj");
        let bytes = projfile::write(&Project::new("Saved", 64, 64, 24), &EditState::default(), 0).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let s = Session::new();
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        let change = |s: &Session| s.with(|st| st.editor.project.name.push('!'));
        change(&s);
        assert!(s.save().unwrap());
        assert_eq!(s.save_trouble(), None);
        // no folder to save in: told once, with why
        no_folder(&dir);
        change(&s);
        assert!(s.save().is_err());
        let told = s.save_trouble().unwrap();
        assert_eq!(told.title, "The Project Couldn't Be Saved");
        assert!(told.message.contains("Saved.tsproj"), "{}", told.message);
        assert_eq!(s.save_trouble(), None);
        for _ in 0..3 {
            change(&s);
            assert!(s.save().is_err());
            assert_eq!(s.save_trouble(), None);
        }
        // the folder back: saved, nothing told; gone again: told again
        folder_back(&dir);
        assert!(s.save().unwrap());
        assert_eq!(s.save_trouble(), None);
        no_folder(&dir);
        change(&s);
        assert!(s.save().is_err());
        assert!(s.save_trouble().is_some());
        let _ = std::fs::remove_file(&dir);
    }

    /// Part of a file left by a write that failed is taken away though another program still looks
    /// through it for a moment (on Windows such a file can't be deleted while it does).
    #[cfg(windows)]
    #[test]
    fn part_of_a_file_another_program_holds_for_a_moment_is_still_taken_away() {
        use std::os::windows::fs::OpenOptionsExt;
        let at = std::env::temp_dir().join(format!("tooncraft-held-part-{}.saving", std::process::id()));
        std::fs::write(&at, b"part").unwrap();
        // (read by others, not deleted)
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&at).unwrap();
        assert!(std::fs::remove_file(&at).is_err(), "held");
        let lets_go = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(15));
            drop(held);
        });
        take_away(&at);
        lets_go.join().unwrap();
        let stays = at.exists();
        let _ = std::fs::remove_file(&at);
        assert!(!stays);
    }

    /// Projects tapped while the project can't be saved: the editor stays, and why is told at each
    /// tap, not only at the first failure (the button seemed to do nothing).
    #[test]
    fn leaving_a_project_that_cant_be_saved_tells_why_each_time() {
        let dir = std::env::temp_dir().join(format!("tooncraft-leave-trouble-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Left.tsproj");
        let bytes = projfile::write(&Project::new("Left", 64, 64, 24), &EditState::default(), 0).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let s = Session::new();
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        s.with(|st| st.editor.project.name.push('!'));
        no_folder(&dir);
        // a save on the clock tells once, with no way out offered (nothing was left)
        assert!(s.save().is_err());
        assert_eq!(s.save_trouble().unwrap().leave, None);
        assert!(s.save().is_err());
        assert_eq!(s.save_trouble(), None);
        // each leave tells again, offering to leave without saving, and the project stays open on
        // its file
        for _ in 0..3 {
            assert!(s.close_project().is_err());
            let told = s.save_trouble().expect("told at each leave that fails");
            assert!(told.message.contains("Left.tsproj"), "{}", told.message);
            assert!(told.message.contains(LEAVE_UNSAVED), "{}", told.message);
            assert_eq!(told.leave.as_deref(), Some(LEAVE_UNSAVED));
            assert!(s.project_path().is_some());
            // a clock save failing after it offers no leave
            assert!(s.save().is_err());
            assert_eq!(s.save_trouble(), None);
        }
        // saved again: it leaves
        folder_back(&dir);
        assert!(s.close_project().is_ok());
        assert_eq!(s.project_path(), None);
        assert_eq!(s.save_trouble(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project whose saves keep failing (the disk full for good) kept its user in the editor:
    /// the only way out was ending the app. Leave Without Saving lets go of it as last saved.
    #[test]
    fn leaving_is_never_blocked_for_good_by_saves_that_keep_failing() {
        let dir = std::env::temp_dir().join(format!("tooncraft-leave-unsaved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Stuck.tsproj");
        let bytes = projfile::write(&Project::new("Stuck", 64, 64, 24), &EditState::default(), 0).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let s = Session::new();
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        s.with(|st| st.editor.project.name = "Saved".into());
        assert!(s.save().unwrap());
        let last_saved = std::fs::read(&path).unwrap();
        // more work, then the disk fills for good
        s.with(|st| st.editor.project.name = "Lost".into());
        NO_SPACE.with(|n| n.set(Some(10)));
        for _ in 0..3 {
            assert!(s.close_project().is_err());
            assert_eq!(s.save_trouble().unwrap().leave.as_deref(), Some(LEAVE_UNSAVED));
        }
        // the way out: the project let go of, nothing more saved or told
        s.leave_unsaved();
        assert_eq!(s.project_path(), None);
        assert_eq!(s.autosave_due(), None);
        assert_eq!(s.save_trouble(), None);
        assert!(!s.save().unwrap());
        let kept = std::fs::read(&path).unwrap();
        let mut half: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        half.sort();
        NO_SPACE.with(|n| n.set(None));
        // the file as last saved; the next project opened saves and leaves as ever
        let next = Session::new();
        next.open_project(path.to_string_lossy().into_owned()).unwrap();
        let name = next.project_name();
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        s.with(|st| st.editor.project.name.push('!'));
        assert!(s.close_project().is_ok());
        assert_eq!(s.save_trouble(), None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(kept == last_saved);
        assert_eq!(name, "Saved");
        // the project and the save before kept beside it: nothing half written
        assert_eq!(half, [std::ffi::OsString::from("Stuck.tsproj"), std::ffi::OsString::from("Stuck.tsproj.previous")]);
    }

    #[test]
    fn the_system_log_gets_our_warnings_errors_and_notes() {
        // the logger's own default lets nothing through: the app's log was empty
        assert!(log_level() >= log::LevelFilter::Info);
    }

    #[test]
    fn the_layer_menus_last_group_ends_with_the_vector_conversions() {
        use LayerAction as A;
        let merges = Merges { rasterize: true, all: true, vector_group: true, ..Merges::default() };
        let groups = layer_actions(false, None, false, MaskMenu::default(), merges, false, false);
        assert_eq!(
            groups.last().map(Vec::as_slice),
            Some(&[A::Rasterize, A::MergeAllVisible, A::CreateVectorGroup][..])
        );
        let merges = Merges { vector_layer: true, ..Merges::default() };
        let groups = layer_actions(false, None, false, MaskMenu::default(), merges, false, false);
        assert_eq!(groups.last().map(Vec::as_slice), Some(&[A::CreateVectorLayer][..]));
        assert_eq!(layer_action_label(A::CreateVectorLayer), "Create Vector Layer");
        assert_eq!(layer_action_label(A::CreateVectorGroup), "Create Vector Group");
    }

    #[test]
    fn a_new_session_holds_the_default_project() {
        let s = Session::new();
        assert_eq!(s.canvas_size(), CanvasSize { width: 1920, height: 1080 });
        let t = s.timeline();
        assert_eq!((t.frame, t.length, t.fps, t.rows.len()), (1, 1, 24, 1));
        assert!(!t.expanded && t.magnetic && !t.onion_skin && !t.looping);
        let tools = s.tool_state();
        // the brush tool holds the tapered round, its size slider at 10 % as a new tool's
        let lib = crate::brushes::BrushLibrary::defaults();
        let (c, i) = lib.find(crate::brushes::DEFAULT_BRUSH).unwrap();
        let b = lib.get(c, i).unwrap();
        assert_eq!(b.name, "Tapered Round");
        let size = b.size_px(0.1);
        assert_eq!((tools.tool, tools.size_px, tools.strength, tools.colour), (Tool::Brush, size, 1.0, 0x000000));
        assert!((49.0..=53.0).contains(&size), "{size}");
    }

    #[test]
    fn the_session_draws_with_the_pen_and_undoes() {
        let s = Session::with_canvas(200, 100, 12);
        s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        let r0 = s.revision();
        for (phase, x) in [(Phase::Down, 100.0), (Phase::Move, 150.0), (Phase::Up, 200.0)] {
            s.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y: 100.0,
                pressure: 0.5,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
        assert!(s.revision() != r0);
        assert!(!s.timeline().rows[0].cells[0].clear);
        assert!(s.tool_state().can_undo);
        assert!(s.undo());
        assert!(s.timeline().rows[0].cells[0].clear);
    }

    #[test]
    fn onion_and_loop_settings_round_trip_and_stay_in_range() {
        let s = Session::new();
        let mut o = s.onion_settings();
        assert_eq!((o.before, o.after, o.by_frames, o.in_front, o.tinted), (5, 5, false, false, true));
        assert_eq!(o.before_colour, 0xE5432B);
        o.by_frames = true;
        o.before = 9;
        o.after_opacity = vec![2.0, f32::NAN];
        s.set_onion_settings(o);
        let back = s.onion_settings();
        assert!(back.by_frames && back.before == 5);
        assert_eq!(back.after_opacity[0], 1.0);
        assert!((back.after_opacity[1] - 0.7 * 4.0 / 6.0).abs() < 1e-6);
        s.set_onion_opacity(-3, 0.25);
        let linked = s.onion_settings();
        assert_eq!((linked.before_opacity[2], linked.after_opacity[2]), (0.25, 0.25));
        let l = LoopSettings { enabled: true, start: Some(0), end: Some(4), boomerang: true };
        s.set_loop_settings(l);
        assert_eq!(s.loop_settings(), LoopSettings { enabled: true, start: Some(1), end: Some(4), boomerang: true });
        assert!(s.timeline().looping);
    }

    #[test]
    fn the_loop_popovers_fields_show_their_frames_and_take_typed_numbers() {
        let s = Session::with_canvas(200, 100, 24);
        let length = s.timeline().length;
        // unset: the start shows 0, the end the clip's length
        assert_eq!((s.loop_field(true), s.loop_field(false)), ("0".to_owned(), length.to_string()));
        assert!(s.type_loop_field(true, " 3 ".into()));
        assert!(s.type_loop_field(false, "12".into()));
        assert_eq!((s.loop_field(true), s.loop_field(false)), ("3".to_owned(), "12".to_owned()));
        let l = s.loop_settings();
        assert_eq!((l.start, l.end), (Some(3), Some(12)));
        // anything else leaves it; a frame is 1 at least
        assert!(!s.type_loop_field(true, "".into()) && !s.type_loop_field(false, "ten".into()));
        assert_eq!((s.loop_field(true), s.loop_field(false)), ("3".to_owned(), "12".to_owned()));
        assert!(s.type_loop_field(true, "-4".into()));
        assert_eq!(s.loop_settings().start, Some(1));
    }

    /// Draws a stroke across the canvas of a session whose view is the canvas itself.
    fn stroke(s: &Session, y: f32) {
        for (phase, x) in [(Phase::Down, 100.0), (Phase::Move, 150.0), (Phase::Up, 200.0)] {
            s.pointer(PointerEvent {
                id: 1,
                phase,
                kind: PointerKind::Pen,
                x,
                y,
                pressure: 0.5,
                radius: 0.0,
                tilt: 0.0,
                orientation: 0.0,
                time: 0.0,
            });
        }
    }

    #[test]
    fn a_saved_project_opens_again_where_the_editor_was() {
        let s = Session::with_canvas(200, 100, 12);
        s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        stroke(&s, 100.0);
        s.add_drawing();
        s.add_layer();
        stroke(&s, 80.0);
        s.go_to_frame(2);
        s.set_onion_skin(true);
        s.set_loop_settings(LoopSettings { enabled: true, start: Some(1), end: Some(2), boomerang: true });
        s.set_magnetic(false);
        let before = s.timeline();
        let painted = |t: &TimelineInfo| t.rows.iter().flat_map(|r| &r.cells).filter(|c| !c.clear).count();
        assert_eq!(painted(&before), 2);
        let dir = std::env::temp_dir().join(format!("tooncraft-core-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(project_file_name("My Walk".into()));
        s.save_project(path.to_string_lossy().into_owned()).unwrap();
        // saved again over it: replaced whole, nothing left beside it
        s.save_project(path.to_string_lossy().into_owned()).unwrap();
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        let other = Session::new();
        let opened = other.open_project(path.to_string_lossy().into_owned());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(left, [std::ffi::OsString::from("My Walk.tsproj")]);
        let opened = opened.unwrap();
        assert_eq!(opened, OpenedProject { name: "Unnamed".into(), scenes: 1, skipped: Vec::new() });
        assert_eq!(other.canvas_size(), CanvasSize { width: 200, height: 100 });
        let after = other.timeline();
        // the same rows and drawings (their ids are new), frame, onion skin, loop and magnet
        let cells = |t: &TimelineInfo| -> Vec<Vec<(u32, u32, bool)>> {
            t.rows.iter().map(|r| r.cells.iter().map(|c| (c.start, c.length, c.clear)).collect()).collect()
        };
        assert_eq!(cells(&after), cells(&before));
        assert_eq!(
            (after.frame, after.fps, after.onion_skin, after.looping, after.magnetic),
            (2, 12, true, true, false)
        );
        assert_eq!(other.loop_settings(), LoopSettings { enabled: true, start: None, end: Some(2), boomerang: true });
        assert!(!other.tool_state().can_undo);
        // the bytes open the same
        let third = Session::new();
        third.open_project_file(s.project_file().unwrap()).unwrap();
        assert_eq!(cells(&third.timeline()), cells(&before));
    }

    #[test]
    fn a_file_that_isnt_a_project_leaves_the_open_one_as_it_was() {
        let s = Session::with_canvas(200, 100, 12);
        s.add_layer();
        let before = s.timeline();
        assert!(matches!(s.open_project_file(b"not a project".to_vec()), Err(FileError::NotAProject { .. })));
        assert!(matches!(s.open_project("no/such/file.tsproj".into()), Err(FileError::Io { .. })));
        assert_eq!(s.timeline(), before);
        assert!(s.save_project("no/such/folder/x.tsproj".into()).is_err());
    }

    #[test]
    fn a_project_saves_back_to_its_file_only_when_it_changed() {
        let dir = std::env::temp_dir().join(format!("tooncraft-core-back-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Back.tsproj");
        let first = Session::with_canvas(200, 100, 12);
        first.save_project(path.to_string_lossy().into_owned()).unwrap();
        let s = Session::new();
        // a project from no file has nowhere to go
        assert!(!s.save().unwrap());
        assert_eq!(s.project_path(), None);
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        assert_eq!(s.project_path(), Some(path.to_string_lossy().into_owned()));
        // nothing changed: nothing written; moving the view isn't a change of the project
        s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.move_view(10.0, 10.0, 5.0, 5.0, 1.5, 0.0);
        assert!(!s.save().unwrap());
        s.fit();
        stroke(&s, 100.0);
        assert!(s.save().unwrap());
        assert!(!s.save().unwrap());
        // the editor's place is kept too
        s.add_drawing();
        s.go_to_frame(1);
        assert!(s.save().unwrap());
        let back = Session::new();
        back.open_project(path.to_string_lossy().into_owned()).unwrap();
        assert_eq!(back.timeline().rows[0].cells.len(), 2);
        // closed: tied to no file any more
        s.add_layer();
        s.close_project().unwrap();
        assert_eq!(s.project_path(), None);
        s.add_layer();
        assert!(!s.save().unwrap());
        let again = Session::new();
        again.open_project(path.to_string_lossy().into_owned()).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(again.timeline().rows.len(), 2);
    }

    #[test]
    fn windows_belong_to_the_android_app() {
        let s = Session::new();
        if cfg!(not(target_os = "android")) {
            assert!(s.attach_window(1, 10, 10).is_err());
        }
        s.detach_window();
    }

    /// A copy looked in on: how far it is told block by block; called off (also at the very end)
    /// or with the disk full, nothing is left of it and the file saved before stays.
    #[test]
    fn a_copy_called_off_or_out_of_room_leaves_nothing_half_made() {
        let dir = std::env::temp_dir().join(format!("tooncraft-copy-while-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (made, to, beside) = (dir.join("made"), dir.join("Movie.mp4"), dir.join("Movie.mp4.saving"));
        let bytes: Vec<u8> = (0..COPY_BLOCK * 3).map(|i| (i % 251) as u8).collect();
        std::fs::write(&made, &bytes).unwrap();
        std::fs::write(&to, b"the one saved before").unwrap();
        let as_it_was = || std::fs::read(&to).unwrap() == b"the one saved before" && !beside.exists();
        // called off with a block written, then with all of them
        for last in [1.0 / 3.0, 1.0] {
            let mut half_made = false;
            let copied = copy_whole_while(&made, &to, |f| {
                half_made |= f > 0.0 && beside.exists();
                f < last
            });
            assert!(!copied.unwrap() && half_made && as_it_was(), "called off at {last}");
        }
        NO_SPACE.with(|n| n.set(Some(COPY_BLOCK * 2)));
        let full = copy_whole_while(&made, &to, |_| true);
        NO_SPACE.with(|n| n.set(None));
        assert!(full.is_err_and(|e| e.kind() == std::io::ErrorKind::StorageFull) && as_it_was());
        assert!(copy_whole_while(&dir.join("missing"), &to, |_| true).is_err() && as_it_was());
        let mut told = Vec::new();
        let copied = copy_whole_while(&made, &to, |f| {
            told.push((f * 3.0).round() as u32);
            true
        });
        assert!(copied.unwrap() && !beside.exists());
        assert_eq!(told, [0, 1, 2, 3, 3]);
        assert!(std::fs::read(&to).unwrap() == bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An export saved where the user picked: a copy that fails leaves what was there as it was and
    /// nothing half-made beside it; one that works replaces it whole, a folder with all it holds.
    #[test]
    fn an_export_is_copied_to_its_place_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("tooncraft-copy-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("made").join("frames")).unwrap();
        let (made, to) = (dir.join("made").join("Movie.mp4"), dir.join("Movie.mp4"));
        std::fs::write(&made, vec![7u8; 300_000]).unwrap();
        std::fs::write(&to, b"the one saved before").unwrap();
        // the source gone mid-way: the old file stays, nothing beside it
        assert!(copy_whole(&dir.join("made").join("missing.mp4"), &to).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"the one saved before");
        assert!(!dir.join("Movie.mp4.saving").exists());
        // into a folder that isn't there: nothing made
        assert!(copy_whole(&made, &dir.join("gone").join("Movie.mp4")).is_err());
        assert!(!dir.join("gone").exists());
        // copied: whole, over the old one
        copy_whole(&made, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap().len(), 300_000);
        assert!(!dir.join("Movie.mp4.saving").exists());
        // a sequence's folder, over the one saved before
        for n in 1..=3 {
            std::fs::write(dir.join("made").join("frames").join(format!("Frame {n}.png")), [n]).unwrap();
        }
        let seq = dir.join("Frames");
        std::fs::create_dir_all(&seq).unwrap();
        std::fs::write(seq.join("old.png"), b"x").unwrap();
        copy_whole(&dir.join("made").join("frames"), &seq).unwrap();
        let mut names: Vec<String> =
            std::fs::read_dir(&seq).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["Frame 1.png", "Frame 2.png", "Frame 3.png"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
