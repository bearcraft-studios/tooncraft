//! The Settings sheet as the interfaces draw it: its tabs (the reference's eight, then Plugins, which
//! the interfaces draw from the plugins' own cards), each a page of cards; a card's
//! parts (titled, or after a line) and rows, every row's height and control with its value as
//! shown; what each control changes; the keyboard shortcuts' recording; the pressure curve page;
//! and the project's Info. Heights are in interface units, as measured.

use std::path::{Path, PathBuf};

use tooncraft_engine::fill::FillSettings;

use crate::icons::Icon;
use crate::keys::{self, KeyCombo, Shortcut};
use crate::settings::{AppSettings, Curve, Format, Kind, Pref, Prefs};
use crate::tool_api::{self, FillControl};
use crate::touch::GestureSettings;
use crate::{Session, State};

/// A row's height by its control.
pub const ROW: f32 = 47.0;
pub const SLIDER_ROW: f32 = 63.0;
pub const SEGMENTS_ROW: f32 = 80.0;
pub const BUTTON_ROW: f32 = 50.0;
/// Above a card's first row when it has a title (its middle `TITLE_Y` down), and when not; above
/// a part after a line (the line at `LINE_Y`, 2 thick, the title's middle `PART_TITLE_Y` down).
pub const TITLED_TOP: f32 = 33.5;
pub const TITLE_Y: f32 = 18.25;
pub const UNTITLED_TOP: f32 = 3.5;
pub const PART_TOP: f32 = 44.25;
pub const PART_TITLE_Y: f32 = 25.75;
pub const LINE_Y: f32 = 0.5;
/// Below a card's last row, and between cards.
pub const CARD_BOTTOM: f32 = 3.5;
pub const CARD_GAP: f32 = 13.0;

/// Settings' tabs, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SettingsTab {
    General,
    Tools,
    Import,
    Appearance,
    Gestures,
    Keyboard,
    Backup,
    Info,
    /// The plugins (`docs/plugins.md`): beyond the reference's tabs, its page drawn from
    /// `Plugins::plugins`.
    Plugins,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 9] = [
        SettingsTab::General,
        SettingsTab::Tools,
        SettingsTab::Import,
        SettingsTab::Appearance,
        SettingsTab::Gestures,
        SettingsTab::Keyboard,
        SettingsTab::Backup,
        SettingsTab::Info,
        SettingsTab::Plugins,
    ];

    fn label(self) -> &'static str {
        match self {
            SettingsTab::General => "General",
            SettingsTab::Tools => "Tools",
            SettingsTab::Import => "Import",
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Gestures => "Gestures",
            SettingsTab::Keyboard => "Keyboard",
            SettingsTab::Backup => "Backup",
            SettingsTab::Info => "Info",
            SettingsTab::Plugins => "Plugins",
        }
    }

    fn icon(self) -> Icon {
        match self {
            SettingsTab::General => Icon::SettingsGeneral,
            SettingsTab::Tools => Icon::Fill,
            SettingsTab::Import => Icon::SettingsImport,
            SettingsTab::Appearance => Icon::SettingsAppearance,
            SettingsTab::Gestures => Icon::SettingsGestures,
            SettingsTab::Keyboard => Icon::SettingsKeyboard,
            SettingsTab::Backup => Icon::SettingsBackup,
            SettingsTab::Info => Icon::SettingsInfo,
            SettingsTab::Plugins => Icon::SettingsPlugins,
        }
    }

    fn index(self) -> u32 {
        SettingsTab::ALL.iter().position(|t| *t == self).unwrap_or(0) as u32
    }
}

/// A tab of the list on the left.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SettingsTabInfo {
    pub tab: SettingsTab,
    pub label: String,
    pub icon: Icon,
}

/// The tabs, in order.
#[uniffi::export]
pub fn settings_tabs() -> Vec<SettingsTabInfo> {
    SettingsTab::ALL.iter().map(|&tab| SettingsTabInfo { tab, label: tab.label().into(), icon: tab.icon() }).collect()
}

/// The sheet's buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SettingsButton {
    /// The tab's settings back to their defaults.
    Reset,
    BackupNow,
    Crop,
    CleanUpStorage,
    ClearCache,
    SetThumbnailFrame,
    RemoveVectorOverlaps,
    ConvertVectorGroups,
    ResetQuickGuides,
    /// Every shortcut's first keys back (Settings › Keyboard), once asked.
    ResetShortcuts,
}

impl SettingsButton {
    fn label(self) -> &'static str {
        match self {
            SettingsButton::Reset => "Reset",
            SettingsButton::BackupNow => "Backup Now",
            SettingsButton::Crop => "Crop",
            SettingsButton::CleanUpStorage => "Clean Up Project Storage",
            SettingsButton::ClearCache => "Clear Cache",
            SettingsButton::SetThumbnailFrame => "Set to Current Frame",
            SettingsButton::RemoveVectorOverlaps => "Remove Partial Vector Overlaps",
            SettingsButton::ConvertVectorGroups => "Convert Vector Groups to Vector Layers",
            SettingsButton::ResetQuickGuides => "Reset All Quick Guides",
            SettingsButton::ResetShortcuts => "Reset All Shortcuts",
        }
    }
}

/// What Info shows of the open project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum InfoValue {
    Name,
    Resolution,
    Fps,
    StorageUsage,
    CacheUsage,
    Scenes,
    AnimationClips,
    VideoClips,
    AudioClips,
    ThumbnailFrame,
}

impl InfoValue {
    fn label(self) -> &'static str {
        match self {
            InfoValue::Name => "Name",
            InfoValue::Resolution => "Resolution",
            InfoValue::Fps => "Frames Per Second",
            InfoValue::StorageUsage => "Storage Usage",
            InfoValue::CacheUsage => "Cache Usage",
            InfoValue::Scenes => "Number of Scenes",
            InfoValue::AnimationClips => "Number of Animation Clips",
            InfoValue::VideoClips => "Number of Video Clips",
            InfoValue::AudioClips => "Number of Audio Clips",
            InfoValue::ThumbnailFrame => "Frame",
        }
    }
}

/// What a row changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SettingsControl {
    Pref {
        pref: Pref,
    },
    Fill {
        control: FillControl,
    },
    /// Pushes the pressure curve page.
    PressureCurve,
    Shortcut {
        shortcut: Shortcut,
    },
    Button {
        button: SettingsButton,
    },
    Info {
        value: InfoValue,
    },
}

/// How a row looks, with its value as shown.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SettingsKind {
    Toggle {
        on: bool,
    },
    /// Side by side choices: the label above them, the chosen one lit.
    Segments {
        labels: Vec<String>,
        chosen: u32,
    },
    /// The label and value above a track; the thumb's place along it (0..1).
    Slider {
        position: f32,
        text: String,
    },
    /// A row that pushes its list, showing the chosen item and a chevron.
    Choice {
        value: String,
    },
    /// A row that pushes a page: a chevron only.
    Disclosure,
    /// A value typed into the row (white): a whole number, or text.
    Field {
        text: String,
        number: bool,
    },
    /// A value shown (grey).
    Value {
        text: String,
    },
    /// A colour well, `0xRRGGBB`.
    Colour {
        rgb: u32,
    },
    /// A full-width button with the row's label (and an icon before it).
    Button {
        icon: Option<Icon>,
    },
    /// A shortcut's keys as shown (none without keys) and, when `clear`, its clear button (see
    /// [`Session::settings_clear_keys`]); while recording, the row waits for keys.
    Keys {
        text: Option<String>,
        recording: bool,
        clear: bool,
    },
}

impl SettingsKind {
    fn height(&self) -> f32 {
        match self {
            SettingsKind::Slider { .. } => SLIDER_ROW,
            SettingsKind::Segments { .. } => SEGMENTS_ROW,
            SettingsKind::Button { .. } => BUTTON_ROW,
            _ => ROW,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SettingsItem {
    pub control: SettingsControl,
    pub label: String,
    pub kind: SettingsKind,
    pub height: f32,
}

/// A run of rows: a card's first (with its title or none), or a part after a line.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SettingsGroup {
    pub title: Option<String>,
    /// Above its first row, and the title's middle from its top.
    pub top: f32,
    pub title_y: f32,
    /// A line above it (at `LINE_Y` from its top).
    pub line: bool,
    pub rows: Vec<SettingsItem>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SettingsCard {
    pub groups: Vec<SettingsGroup>,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SettingsPage {
    pub tab: SettingsTab,
    pub cards: Vec<SettingsCard>,
    /// The cards and the gaps between them.
    pub height: f32,
    /// Where the Fill card starts (Tools), for the fill tool's More to show it.
    pub fill_top: Option<f32>,
}

/// A choice row's pushed list: the way back's label, the items and the chosen one.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SettingsChoices {
    pub back: String,
    pub items: Vec<String>,
    pub chosen: Option<u32>,
}

/// What a button did that the interface shows: an alert.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SettingsOutcome {
    Nothing,
    Alert {
        title: String,
        message: String,
    },
    /// A title (and a message, when not empty) with no buttons, gone by itself after `seconds`.
    Notice {
        title: String,
        message: String,
        seconds: f32,
    },
    /// Clean Up Project Storage: the interface shows the progress sheet with `title` and
    /// `message` (no bar, no Cancel) while it runs [`Session::clean_up_storage`] off its own
    /// thread, then shows what that returns, and builds the page again.
    CleanUp {
        title: String,
        message: String,
    },
    /// The sheet closes (the editor took over: Crop).
    Close,
    /// An alert asking before `button`'s work goes ahead: its title, message and the button that
    /// goes ahead (beside Cancel; red when `destructive`). Going ahead, the interface calls
    /// [`Session::settings_confirmed`] with `button` and shows what it returns.
    Confirm {
        title: String,
        message: String,
        confirm: String,
        destructive: bool,
        button: SettingsButton,
    },
    /// The progress sheet with `title` (no bar, no Cancel) while the interface runs
    /// [`Session::settings_work`] with `button` off its own thread, then shows what that returns
    /// and builds the page again.
    Working {
        title: String,
        button: SettingsButton,
    },
}

/// Clear Cache's progress sheet while the open project's cached movies are deleted.
pub const CLEARING_CACHE: &str = "Clearing Cache";

/// Info's Storage Usage and Cache Usage as measured on the disk (in bytes), and the project they
/// were measured for (which open, and its file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InfoSizes {
    opens: u64,
    file: Option<PathBuf>,
    storage: u64,
    cache: u64,
}

/// Clean Up Project Storage's progress sheet, and what it tells when done.
pub const CLEANING_UP: &str = "Cleaning Up";
pub const CLEANING_UP_MESSAGE: &str = "Just a moment";
pub const CLEANED_UP: &str = "Project Cleanup";
/// How long the cleanup's notice shows (seconds).
pub const CLEANED_UP_SECONDS: f32 = 2.0;

/// Remove Partial Vector Overlaps: the alert asking first, its progress sheet, and what it tells
/// when done (no buttons, gone after 1.2 seconds).
pub const REMOVE_OVERLAPS_TITLE: &str = "Remove Partial Vector Overlaps?";
pub const REMOVE_OVERLAPS_MESSAGE: &str = "Every scene and clip is gone through: where the outlines of filled \
    vector shapes meet, each outline gets a point. This can take a while, saves the project and clears its undo \
    history. Projects started in this version don't need it.";
pub const REMOVING_OVERLAPS: &str = "Removing Partial Vector Overlaps";
pub const REMOVED_OVERLAPS: &str = "Removed Partial Vector Overlaps";
pub const REMOVED_OVERLAPS_SECONDS: f32 = 1.2;

/// What the cleanup tells: how much room it made.
pub fn cleaned_up(freed: u64) -> String {
    format!("{} of room made", byte_text(freed))
}

/// The room a file takes on the disk: its length up to whole blocks of 4 KiB; a folder's, its
/// files' (all the way down). 0 for what isn't there.
pub fn on_disk(path: &Path) -> u64 {
    const BLOCK: u64 = 4096;
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if meta.is_file() {
        return meta.len().div_ceil(BLOCK) * BLOCK;
    }
    if !meta.is_dir() {
        return 0;
    }
    std::fs::read_dir(path).map_or(0, |entries| entries.flatten().map(|e| on_disk(&e.path())).sum())
}

/// The room the project file at `path` takes on the disk, with the changes kept beside it.
pub fn project_on_disk(path: &Path) -> u64 {
    use tooncraft_engine::projfile::changes::{before, beside};
    on_disk(path) + on_disk(&beside(path)) + on_disk(&before(path))
}

/// What Convert Vector Groups to Vector Layers tells when it is done.
fn converted_groups(made: usize) -> String {
    match made {
        0 => "No vector group could become a vector layer.".to_owned(),
        1 => "1 vector group became a vector layer.".to_owned(),
        n => format!("{n} vector groups became vector layers."),
    }
}

/// The sizes the interfaces lay the sheet out by.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct SettingsSizes {
    pub card_bottom: f32,
    pub card_gap: f32,
    pub line_y: f32,
}

#[uniffi::export]
pub fn settings_sizes() -> SettingsSizes {
    SettingsSizes { card_bottom: CARD_BOTTOM, card_gap: CARD_GAP, line_y: LINE_Y }
}

/// The Settings sheet: a sheet over the screen's width from `SHEET_TOP` down; on a screen at
/// least `SETTINGS_CARD_FROM` wide with room for it, a card `SETTINGS_CARD_W` × `SETTINGS_CARD_H`
/// centred on the screen, its corners rounded by `SETTINGS_CARD_RADIUS`, the editor dimmed round
/// it (measured on the 1133 × 744 landscape screen: x 216.5 to 916.5, y 32 to 712), which a tap
/// beside closes.
pub const SHEET_TOP: f32 = 54.0;
pub const SETTINGS_CARD_FROM: f32 = 1000.0;
pub const SETTINGS_CARD_W: f32 = 700.0;
pub const SETTINGS_CARD_H: f32 = 680.0;
pub const SETTINGS_CARD_RADIUS: f32 = 13.0;
pub const SHEET_RADIUS: f32 = 10.0;

/// Where the Settings sheet goes on a screen `width` × `height`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct SheetPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// A centred card (every corner rounded; a tap beside it closes it), else a sheet from below
    /// the top (its top corners rounded, pulled down to close).
    pub card: bool,
    /// Its corners' radius.
    pub radius: f32,
}

#[uniffi::export]
pub fn settings_sheet_place(width: f32, height: f32) -> SheetPlace {
    let (width, height) = (width.max(0.0), height.max(0.0));
    let margin = crate::chrome::POPOVER_MARGIN;
    if width >= SETTINGS_CARD_FROM && height >= SETTINGS_CARD_H + 2.0 * margin {
        return SheetPlace {
            x: (width - SETTINGS_CARD_W) / 2.0,
            y: (height - SETTINGS_CARD_H) / 2.0,
            width: SETTINGS_CARD_W,
            height: SETTINGS_CARD_H,
            card: true,
            radius: SETTINGS_CARD_RADIUS,
        };
    }
    SheetPlace { x: 0.0, y: SHEET_TOP, width, height: (height - SHEET_TOP).max(0.0), card: false, radius: SHEET_RADIUS }
}

/// The pressure curve page: its points and the line through them (both axes 0..1, the pressure
/// across, what the brush gets up), and which points can be deleted.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PressureCurveView {
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
    /// The line, sampled evenly across.
    pub line: Vec<f32>,
}

/// What a shortcut row shows while it waits for keys.
pub const WAITING_FOR_KEYS: &str = "Press Shortcut Keys\u{2026}";
/// The alert's title when the keys pressed for a shortcut belong to another.
pub const DUPLICATE_KEYS: &str = "Duplicate Shortcut";
/// The alert asking before Reset All Shortcuts.
pub const RESET_SHORTCUTS_TITLE: &str = "Reset All Shortcuts";
pub const RESET_SHORTCUTS_MESSAGE: &str = "Every shortcut gets its first keys back, and keys you gave them are gone.";

/// The alert after keys `combo` were refused because `other` has them.
pub(crate) fn keys_refused(combo: &KeyCombo, other: Shortcut) -> SettingsOutcome {
    SettingsOutcome::Alert {
        title: DUPLICATE_KEYS.into(),
        message: format!(
            "{} already runs \u{201C}{}\u{201D}. Press other keys, or give that shortcut other keys first.",
            combo.text(),
            keys::label(other)
        ),
    }
}

/// Points along the curve's line.
const CURVE_SAMPLES: usize = 101;

fn item(control: SettingsControl, label: &str, kind: SettingsKind) -> SettingsItem {
    let height = kind.height();
    SettingsItem { control, label: label.to_owned(), kind, height }
}

fn titled(title: &str, rows: Vec<SettingsItem>) -> SettingsGroup {
    SettingsGroup { title: Some(title.to_owned()), top: TITLED_TOP, title_y: TITLE_Y, line: false, rows }
}

fn untitled(rows: Vec<SettingsItem>) -> SettingsGroup {
    SettingsGroup { title: None, top: UNTITLED_TOP, title_y: 0.0, line: false, rows }
}

fn part(title: &str, rows: Vec<SettingsItem>) -> SettingsGroup {
    SettingsGroup { title: Some(title.to_owned()), top: PART_TOP, title_y: PART_TITLE_Y, line: true, rows }
}

fn card(groups: Vec<SettingsGroup>) -> SettingsCard {
    let height = groups.iter().map(|g| g.top + g.rows.iter().map(|r| r.height).sum::<f32>()).sum::<f32>() + CARD_BOTTOM;
    SettingsCard { groups, height }
}

fn button(b: SettingsButton) -> SettingsItem {
    let icon = (b == SettingsButton::Crop).then_some(Icon::Crop);
    item(SettingsControl::Button { button: b }, b.label(), SettingsKind::Button { icon })
}

fn reset_card() -> SettingsCard {
    card(vec![untitled(vec![button(SettingsButton::Reset)])])
}

/// A slider's value as shown.
fn slider_text(format: Format, v: f32) -> String {
    match format {
        Format::Percent => format!("{}%", (v * 100.0).round() as i64),
        Format::Whole => format!("{}", v.round() as i64),
        Format::Seconds => {
            let s = format!("{:.2}", (v * 100.0).round() / 100.0);
            let s = s.trim_end_matches('0').trim_end_matches('.');
            format!("{s}s")
        }
    }
}

/// A preference's row as the settings `prefs` show it.
fn pref_row(prefs: &Prefs, p: Pref) -> SettingsItem {
    let v = prefs.get(p);
    let kind = match p.kind() {
        Kind::Toggle(_) => SettingsKind::Toggle { on: v != 0.0 },
        Kind::Segments(labels, _) => {
            SettingsKind::Segments { labels: labels.iter().map(|s| (*s).to_owned()).collect(), chosen: prefs.index(p) }
        }
        Kind::Choice(labels, _) => {
            let (labels, chosen) = crate::settings::choice_items(p, labels, prefs.index(p));
            SettingsKind::Choice { value: labels.get(chosen as usize).copied().unwrap_or_default().to_owned() }
        }
        Kind::Slider { min, max, format, .. } => {
            let position = if max > min { ((v as f32 - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
            SettingsKind::Slider { position, text: slider_text(format, v as f32) }
        }
        Kind::Number { .. } => SettingsKind::Field { text: format!("{}", v as i64), number: true },
        Kind::Colour(_) => SettingsKind::Colour { rgb: v as u32 },
    };
    item(SettingsControl::Pref { pref: p }, p.label(), kind)
}

/// A size in bytes as Info shows it.
pub fn byte_text(bytes: u64) -> String {
    const K: u64 = 1024;
    let (value, unit) = match bytes {
        b if b < K => return format!("{b} bytes"),
        b if b < K * K => (b as f64 / K as f64, "KB"),
        b if b < K * K * K => (b as f64 / (K * K) as f64, "MB"),
        b => (b as f64 / (K * K * K) as f64, "GB"),
    };
    // at most two decimals, none written that are zero
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {unit}")
}

impl State {
    /// The settings as they are now, to keep.
    fn app_settings(&self) -> AppSettings {
        let mut prefs = self.prefs.clone();
        let (x, y) = self.editor.flipped();
        prefs.set(Pref::FlipCanvasX, f64::from(u8::from(x)));
        prefs.set(Pref::FlipCanvasY, f64::from(u8::from(y)));
        prefs.set(Pref::SplitDrawings, f64::from(u8::from(self.editor.split_drawings())));
        prefs.set(Pref::PivotEditing, f64::from(u8::from(self.editor.pivot_editing())));
        // the Drawings rows show the open clip's own
        prefs.set(Pref::DrawingLength, f64::from(self.editor.drawing_length()));
        prefs.set(Pref::NewDrawingStart, f64::from(u8::from(!self.editor.first_frame_start())));
        AppSettings {
            fill: self.editor.fill_settings(),
            prefs,
            keys: self.keymap.clone(),
            curve: self.touches.curve.clone(),
            tab: self.settings_tab,
            library_tab: self.editor.library_tab(),
            library_sort: self.editor.library_sort(),
            brush_tab: crate::brush_editor::EditorTab::ALL
                .iter()
                .position(|t| *t == self.editor.brush_editor_tab())
                .unwrap_or(0) as u32,
            export: self.export_prefs,
            selection: crate::settings::SelectionToolPrefs {
                subtract: self.editor.selection_subtracts(),
                mode: self.editor.selection_mode().raw(),
            },
            path: self.editor.path_style().prefs(self.editor.path_mode()),
            bones: self.editor.bone_prefs(),
            liquify: self.editor.liquify_prefs(),
            guides: self.guides.shown,
            default_easing: Some(self.editor.default_easing().clone())
                .filter(|e| *e != tooncraft_engine::easing::Easing::default()),
            editor: self.editor.editor_prefs(),
        }
    }

    /// Hands the preferences to the editor and the touches.
    fn apply_prefs(&mut self) {
        let p = &self.prefs;
        self.editor.set_split_drawings(p.on(Pref::SplitDrawings));
        self.editor.set_quick_delete_rows(p.index(Pref::QuickDelete) == 1);
        self.editor.set_double_tap_select(p.on(Pref::DoubleTapSelect));
        self.editor.set_min_smoothing(p.number(Pref::MinSmoothing));
        self.editor.set_smoothing_overrides(
            p.on(Pref::OverrideSmoothing)
                .then(|| (p.on(Pref::SmoothingShowGap), p.on(Pref::SmoothingCatchUp), p.on(Pref::SmoothingAdjust))),
        );
        self.editor.set_merge_vector_strokes(p.on(Pref::MergeVectorStrokes));
        self.editor.set_only_erase_paths(p.on(Pref::OnlyErasePaths));
        self.editor.set_only_smudge_paths(p.on(Pref::OnlySmudgePaths));
        self.editor.set_pixel_edit_switching(p.on(Pref::PixelEditSwitching));
        self.editor.set_key_row_settings(p.index(Pref::UmbrellaRow) == 1, p.on(Pref::OnlyKeyframed));
        self.editor.set_shape_assist(p.on(Pref::ShapeAssist), f64::from(p.number(Pref::ShapeAssistDelay)));
        self.editor.set_keyframe_hold(f64::from(p.number(Pref::KeyframeHold)));
        self.editor.set_vector_groups(p.index(Pref::VectorWorkflow) == 1);
        self.editor.set_create_vector_groups(p.on(Pref::CreateVectorGroups));
        self.editor.set_text_drag_selects(p.index(Pref::TextDrag) == 1);
        self.editor.set_add_subpaths(p.on(Pref::FreehandSubpaths));
        self.editor.set_merge_after_paste(p.on(Pref::MergeAfterPaste));
        self.editor.set_merge_behaviour(p.index(Pref::MergeBehaviour) as usize);
        self.editor.set_library_insert(p.on(Pref::ImagesIntoDrawing));
        self.editor.set_keyframe_settings(p.on(Pref::AutoKeyframes), p.on(Pref::FirstFrameKeyframe));
        self.editor.set_only_selected_effect(p.on(Pref::OnlySelectedEffect));
        self.editor.set_keyframes_for_all(p.index(Pref::KeyframesFor) == 1);
        self.editor.set_reset_on_pause(p.on(Pref::ResetFrameOnPause));
        self.editor.set_follow_camera(p.on(Pref::FollowCamera));
        self.editor.set_pivot_editing(p.on(Pref::PivotEditing));
        self.editor.set_motion_path(p.on(Pref::MotionPath));
        self.editor.set_pen_button(crate::editor::PenButtonAction::from_index(p.index(Pref::PenButton) as usize));
        self.editor.set_select_on_canvas(p.on(Pref::SelectOnCanvas));
        self.editor.set_quick_selection(p.on(Pref::QuickSelection));
        self.editor.set_manual_close(p.on(Pref::ManualClose));
        self.editor.set_temporary_pivot(p.on(Pref::TemporaryPivots));
        self.editor.set_selection_visibility(p.number(Pref::SelectionMask));
        if let Kind::Choice(items, _) = Pref::EffectQuality.kind() {
            let (_, quality) = crate::settings::choice_items(Pref::EffectQuality, items, p.index(Pref::EffectQuality));
            self.editor.set_effect_quality(quality as usize);
        }
        self.media.deck.set_memory(crate::video::decoding_memory(p.index(Pref::VideoMemory)));
        self.editor.set_symbol_context(p.on(Pref::SymbolContext), p.number(Pref::SymbolContextOpacity));
        self.editor.set_light_theme(p.index(Pref::Theme) == 1);
        self.editor.set_bone_settings(
            p.on(Pref::ClosestBone),
            p.get(Pref::BoneColour) as u32,
            p.get(Pref::SelectedBoneColour) as u32,
        );
        self.touches.settings = GestureSettings {
            finger_drawing: p.on(Pref::FingerDrawing),
            rotate_with_two_fingers: p.on(Pref::RotateWithFingers),
            pinch_to_refocus: p.on(Pref::PinchToRefocus),
            two_finger_tap_undo: p.on(Pref::TwoFingerUndo),
            three_finger_tap_redo: p.on(Pref::ThreeFingerRedo),
            pipette_finger: p.on(Pref::PipetteFinger),
            pipette_pen: p.on(Pref::PipettePencil),
            pipette_in_fill: p.on(Pref::PipetteInFill),
            touch_sensitivity: p.number(Pref::TouchSensitivity),
            page_flip: crate::page_flip::PageFlipSettings {
                on: p.on(Pref::PageFlip),
                frames: p.number(Pref::PageFlipFrames) as u32,
                sensitivity: p.number(Pref::PageFlipSensitivity),
                invert: p.on(Pref::PageFlipInvert),
                reset: p.on(Pref::PageFlipReset),
                drawings: p.on(Pref::PageFlipDrawings),
            },
        };
    }

    /// Sets preference `p` to `v`; the flips go to the canvas at once.
    pub(crate) fn set_pref(&mut self, p: Pref, v: f64) {
        match p {
            Pref::FlipCanvasX | Pref::FlipCanvasY => {
                let (mut x, mut y) = self.editor.flipped();
                if p == Pref::FlipCanvasX {
                    x = v != 0.0;
                } else {
                    y = v != 0.0;
                }
                self.editor.set_flip(x, y);
            }
            // the open clip's own, kept in its project
            Pref::DrawingLength => {
                let most = f64::from(tooncraft_engine::projfile::MOST_DRAWING_LENGTH);
                self.editor.set_drawing_length(if v.is_finite() { v.round().clamp(1.0, most) as u32 } else { 1 });
            }
            Pref::NewDrawingStart => self.editor.set_first_frame_start(v == 0.0),
            _ => {
                let overriding = self.prefs.on(Pref::OverrideSmoothing);
                if self.prefs.set(p, v) {
                    // switched on, the overrides start from their defaults each time
                    if p == Pref::OverrideSmoothing && !overriding {
                        for o in [Pref::SmoothingShowGap, Pref::SmoothingCatchUp, Pref::SmoothingAdjust] {
                            self.prefs.reset(o);
                        }
                    }
                    self.apply_prefs();
                }
            }
        }
        keep_settings(self);
    }

    fn change_fill(&mut self, f: impl FnOnce(&mut FillSettings)) {
        let mut s = self.editor.fill_settings();
        f(&mut s);
        self.editor.set_fill_settings(s);
        keep_settings(self);
    }

    fn pref_rows(&self, list: &[Pref]) -> Vec<SettingsItem> {
        let prefs = self.app_settings().prefs;
        list.iter().map(|&p| pref_row(&prefs, p)).collect()
    }

    fn page(&self, tab: SettingsTab) -> SettingsPage {
        use Pref as P;
        let rows = |list: &[Pref]| self.pref_rows(list);
        let mut fill_card = None;
        let cards = match tab {
            SettingsTab::General => vec![
                card(vec![titled(
                    "General",
                    rows(&[
                        P::FlipCanvasX,
                        P::FlipCanvasY,
                        P::ScrubbingAudio,
                        P::QuickDelete,
                        P::FollowCamera,
                        P::ResetFrameOnPause,
                        P::StepButtons,
                        P::VectorWorkflow,
                    ]),
                )]),
                card(vec![titled("Drawings", rows(&[P::DrawingLength, P::NewDrawingStart, P::SplitDrawings]))]),
                card(vec![titled(
                    "Keyframes",
                    rows(&[
                        P::KeyframesFor,
                        P::UmbrellaRow,
                        P::OnlyKeyframed,
                        P::OnlySelectedEffect,
                        P::AutoKeyframes,
                        P::FirstFrameKeyframe,
                    ]),
                )]),
                card(vec![titled("Animation Layer Merging", rows(&[P::MergeBehaviour]))]),
                card(vec![titled("Copy & Paste", rows(&[P::MergeAfterPaste]))]),
                card(vec![titled("Effects", rows(&[P::EffectQuality]))]),
                reset_card(),
            ],
            SettingsTab::Tools => {
                let mut brush = rows(&[
                    P::CursorBrush,
                    P::CursorEraser,
                    P::CursorSmudge,
                    P::HoverPreview,
                    P::OnlyErasePaths,
                    P::OnlySmudgePaths,
                    P::MergeVectorStrokes,
                ]);
                brush.push(item(SettingsControl::PressureCurve, "Pressure Curve", SettingsKind::Disclosure));
                brush.extend(rows(&[P::MinSmoothing, P::OverrideSmoothing]));
                // the overrides show under their switch while it is on
                if self.prefs.on(P::OverrideSmoothing) {
                    brush.extend(rows(&[P::SmoothingShowGap, P::SmoothingCatchUp, P::SmoothingAdjust]));
                }
                let fill = tool_api::fill_rows(&self.editor.fill_settings());
                let fill_groups = fill
                    .into_iter()
                    .enumerate()
                    .map(|(k, (title, list))| {
                        let r = list
                            .into_iter()
                            .map(|(control, label, kind)| item(SettingsControl::Fill { control }, label, kind))
                            .collect();
                        if k == 0 { titled(title, r) } else { part(title, r) }
                    })
                    .collect();
                fill_card = Some(3);
                vec![
                    card(vec![titled(
                        "Transform",
                        rows(&[
                            P::PivotEditing,
                            P::TemporaryPivots,
                            P::MotionPath,
                            P::QuickSelection,
                            P::PixelEditSwitching,
                        ]),
                    )]),
                    card(vec![titled("Selection", rows(&[P::ManualClose]))]),
                    card(vec![titled("Brush", brush)]),
                    card(fill_groups),
                    card(vec![titled("Path", rows(&[P::FreehandSubpaths, P::CreateVectorGroups]))]),
                    card(vec![titled("Bones", rows(&[P::ClosestBone, P::BoneColour, P::SelectedBoneColour]))]),
                    reset_card(),
                ]
            }
            SettingsTab::Import => vec![
                card(vec![titled("General", rows(&[P::ImagesAsSymbols, P::ImagesIntoDrawing]))]),
                card(vec![titled("PSD", rows(&[P::PsdMode, P::PsdLimit, P::PsdLocked, P::PsdTextAsPixels]))]),
                card(vec![titled("Resources", rows(&[P::VideoMemory]))]),
                reset_card(),
            ],
            SettingsTab::Appearance => vec![
                card(vec![titled(
                    "Appearance",
                    rows(&[
                        P::Theme,
                        P::LeftHanded,
                        P::BackgroundGrid,
                        P::SymbolContext,
                        P::SymbolContextOpacity,
                        P::CheckerThumbnails,
                        P::SelectionMask,
                    ]),
                )]),
                // the app's own: how big the interface is drawn on this screen
                card(vec![titled("Interface", rows(&[P::InterfaceSize]))]),
                card(vec![titled("Bones", rows(&[P::BoneColour, P::SelectedBoneColour]))]),
                reset_card(),
            ],
            SettingsTab::Gestures => vec![
                card(vec![titled(
                    "General",
                    rows(&[
                        P::FingerDrawing,
                        P::RotateWithFingers,
                        P::PinchToRefocus,
                        P::DoubleTapSelect,
                        P::SelectOnCanvas,
                        P::TouchSensitivity,
                    ]),
                )]),
                card(vec![titled("History", rows(&[P::TwoFingerUndo, P::ThreeFingerRedo]))]),
                card(vec![titled("Pipette", rows(&[P::PipetteFinger, P::PipettePencil, P::PipetteInFill]))]),
                card(vec![titled("Shape Assist", rows(&[P::ShapeAssist, P::ShapeAssistDelay]))]),
                card(vec![titled("Keyframes", rows(&[P::KeyframeHold]))]),
                card(vec![titled(
                    "Page Flip",
                    rows(&[
                        P::PageFlip,
                        P::PageFlipFrames,
                        P::PageFlipSensitivity,
                        P::PageFlipInvert,
                        P::PageFlipReset,
                        P::PageFlipDrawings,
                    ]),
                )]),
                card(vec![titled("Text", rows(&[P::TextDrag]))]),
                card(vec![titled("Pen", rows(&[P::PenButton]))]),
                reset_card(),
            ],
            SettingsTab::Keyboard => keys::cards()
                .into_iter()
                .map(|(title, list)| {
                    let r = list
                        .into_iter()
                        .map(|s| {
                            let recording = self.recording == Some(s);
                            let text = if recording {
                                Some(WAITING_FOR_KEYS.to_owned())
                            } else {
                                self.keymap.combo(s).map(KeyCombo::text)
                            };
                            let clear = self.keymap.combo(s).is_some() || self.keymap.custom(s);
                            let kind = SettingsKind::Keys { text, recording, clear };
                            item(SettingsControl::Shortcut { shortcut: s }, keys::label(s), kind)
                        })
                        .collect();
                    card(vec![match title {
                        Some(t) => titled(t, r),
                        None => untitled(r),
                    }])
                })
                .chain([card(vec![untitled(vec![button(SettingsButton::ResetShortcuts)])])])
                .collect(),
            // the interfaces draw the plugins' own cards there
            SettingsTab::Plugins => Vec::new(),
            SettingsTab::Backup => {
                let mut first = rows(&[P::BackupReminders, P::BackupInterval, P::BackupsKept]);
                first.push(button(SettingsButton::Reset));
                vec![card(vec![untitled(first)]), card(vec![untitled(vec![button(SettingsButton::BackupNow)])])]
            }
            SettingsTab::Info => {
                let info = |v: InfoValue| {
                    let kind = match v {
                        InfoValue::Name => {
                            SettingsKind::Field { text: self.editor.project.name.clone(), number: false }
                        }
                        _ => SettingsKind::Value { text: self.info_text(v) },
                    };
                    item(SettingsControl::Info { value: v }, v.label(), kind)
                };
                vec![
                    card(vec![untitled(vec![info(InfoValue::Name)])]),
                    card(vec![untitled(vec![
                        info(InfoValue::Resolution),
                        button(SettingsButton::Crop),
                        info(InfoValue::Fps),
                    ])]),
                    card(vec![titled(
                        "Memory",
                        vec![
                            info(InfoValue::StorageUsage),
                            info(InfoValue::CacheUsage),
                            button(SettingsButton::CleanUpStorage),
                            button(SettingsButton::ClearCache),
                        ],
                    )]),
                    card(vec![untitled(vec![
                        info(InfoValue::Scenes),
                        info(InfoValue::AnimationClips),
                        info(InfoValue::VideoClips),
                        info(InfoValue::AudioClips),
                    ])]),
                    card(vec![titled(
                        "Thumbnail",
                        vec![info(InfoValue::ThumbnailFrame), button(SettingsButton::SetThumbnailFrame)],
                    )]),
                    card(vec![titled(
                        "Project Actions",
                        vec![button(SettingsButton::RemoveVectorOverlaps), button(SettingsButton::ConvertVectorGroups)],
                    )]),
                    card(vec![titled("Quick Guides", vec![button(SettingsButton::ResetQuickGuides)])]),
                ]
            }
        };
        let mut height = 0.0;
        let mut fill_top = None;
        for (k, c) in cards.iter().enumerate() {
            if Some(k) == fill_card {
                fill_top = Some(height);
            }
            height += c.height + CARD_GAP;
        }
        SettingsPage { tab, cards, height: (height - CARD_GAP).max(0.0), fill_top }
    }

    fn info_text(&self, v: InfoValue) -> String {
        let p = &self.editor.project;
        match v {
            InfoValue::Name => p.name.clone(),
            InfoValue::Resolution => format!("{} x {}px", p.width, p.height),
            InfoValue::Fps => format!("{}", self.editor.fps()),
            // as last measured (the page is built with the session held, so never from the disk):
            // nothing until they are
            InfoValue::StorageUsage => self.measured().map_or_else(String::new, |m| byte_text(m.storage)),
            InfoValue::CacheUsage => self.measured().map_or_else(String::new, |m| byte_text(m.cache)),
            InfoValue::Scenes => format!("{}", p.scenes.len()),
            InfoValue::AnimationClips => format!("{}", p.symbols.len()),
            InfoValue::VideoClips => format!("{}", p.videos.len()),
            InfoValue::AudioClips => format!("{}", p.sounds.iter().filter(|s| s.video.is_none()).count()),
            InfoValue::ThumbnailFrame => format!("{}", self.editor.clip().map_or(1, |c| c.thumbnail_frame)),
        }
    }

    /// Info's sizes as last measured, if that was for the project open now.
    fn measured(&self) -> Option<&InfoSizes> {
        self.info_sizes.as_ref().filter(|m| m.opens == self.opens && m.file == self.file)
    }

    fn video_keys(&self) -> Vec<String> {
        let p = &self.editor.project;
        p.videos.iter().map(|v| p.file.uuid(tooncraft_engine::projfile::Kind::Object, v.id)).collect()
    }

    /// The tab's settings back to their defaults.
    fn reset_tab(&mut self, tab: SettingsTab) {
        let page = self.page(tab);
        let mut fill = false;
        for row in page.cards.iter().flat_map(|c| &c.groups).flat_map(|g| &g.rows) {
            match row.control {
                SettingsControl::Pref { pref: Pref::FlipCanvasX | Pref::FlipCanvasY } => {
                    self.editor.set_flip(false, false)
                }
                SettingsControl::Pref { pref: Pref::DrawingLength } => self.editor.set_drawing_length(1),
                SettingsControl::Pref { pref: Pref::NewDrawingStart } => self.editor.set_first_frame_start(false),
                SettingsControl::Pref { pref } => {
                    self.prefs.reset(pref);
                }
                SettingsControl::Fill { .. } => fill = true,
                _ => {}
            }
        }
        if fill {
            // the top bar's threshold isn't one of these
            let threshold = self.editor.fill_settings().threshold;
            self.editor.set_fill_settings(FillSettings { threshold, ..FillSettings::default() });
        }
        self.apply_prefs();
        keep_settings(self);
    }
}

/// Queues the latest settings snapshot. Disk work runs outside the session lock, with a short
/// debounce for slider changes. A failed write may be retried even when the values are unchanged.
pub(crate) fn keep_settings(st: &mut State) {
    let now = st.app_settings();
    if st.kept_settings.as_ref() == Some(&now) && !st.settings_writer.as_ref().is_some_and(|w| w.failed()) {
        return;
    }
    if let Some(dir) = st.settings_dir.clone() {
        if st.settings_writer.is_none() {
            let writer = crate::settings_writer::Writer::new(
                std::time::Duration::from_millis(250),
                move |settings: AppSettings| match settings.save(&dir) {
                    Ok(()) => true,
                    Err(e) => {
                        log::warn!("keeping the settings in {}: {e}", dir.display());
                        false
                    }
                },
            );
            match writer {
                Ok(writer) => st.settings_writer = Some(std::sync::Arc::new(writer)),
                Err(e) => {
                    log::warn!("starting the settings writer: {e}");
                    return;
                }
            }
        }
        if let Some(writer) = &st.settings_writer {
            writer.submit(now.clone());
        }
    }
    st.kept_settings = Some(now);
}

impl Session {
    /// Drains queued settings writes without holding the session lock. The interfaces' saves
    /// already run off their main threads; the writer also drains itself when the session drops.
    pub(crate) fn flush_settings(&self) {
        let writer = self.shared.state.lock().settings_writer.clone();
        if let Some(writer) = writer {
            writer.flush();
        }
    }
}

#[uniffi::export]
impl Session {
    /// Reads the settings kept in `path` (a folder, made when first kept) and keeps them there
    /// from now on.
    pub fn set_settings_folder(&self, path: String) {
        self.flush_settings();
        let dir = PathBuf::from(path);
        let kept = AppSettings::load(&dir);
        crate::applog::settings_told::tell(&kept);
        let previous_writer = self.with(|st| {
            let previous_writer = st.settings_writer.take();
            st.editor.set_fill_settings(kept.fill);
            let x = kept.prefs.on(Pref::FlipCanvasX);
            let y = kept.prefs.on(Pref::FlipCanvasY);
            st.editor.set_flip(x, y);
            st.prefs = kept.prefs.clone();
            st.keymap = kept.keys.clone();
            st.touches.curve = kept.curve.clone();
            st.settings_tab = kept.tab;
            st.editor.set_library_tab(kept.library_tab);
            st.editor.set_library_sort(kept.library_sort);
            let brush_tab = crate::brush_editor::EditorTab::ALL.get(kept.brush_tab as usize).copied();
            st.editor.set_brush_editor_tab(brush_tab.unwrap_or(crate::brush_editor::EditorTab::Stroke));
            st.export_prefs = kept.export;
            st.editor.set_selection_subtracts(kept.selection.subtract);
            st.editor.set_selection_mode(crate::editor::SelectionMode::from_raw(kept.selection.mode));
            st.editor.set_path_mode(crate::editor::PathMode::from_raw(kept.path.mode));
            st.editor.set_path_style(crate::editor::PathStyle::from_prefs(&kept.path));
            st.editor.set_bone_prefs(&kept.bones);
            st.editor.set_liquify_prefs(&kept.liquify);
            st.guides.shown = kept.guides;
            st.editor.set_default_easing(kept.default_easing.clone().unwrap_or_default());
            st.editor.set_editor_prefs(&kept.editor);
            st.apply_prefs();
            st.editor.take_settings_changed();
            st.settings_dir = Some(dir);
            st.kept_settings = Some(st.app_settings());
            previous_writer
        });
        drop(previous_writer);
    }

    /// Settings › General › Split Existing Drawings When Adding New Drawings (on by default).
    pub fn set_split_drawings(&self, on: bool) {
        self.with(|st| st.set_pref(Pref::SplitDrawings, f64::from(u8::from(on))));
    }

    /// Settings › Appearance › Theme is Light: the interfaces draw with [`crate::chrome::LIGHT`]
    /// (`theme_for(true)`), at once when it changes.
    pub fn light_theme(&self) -> bool {
        self.with(|st| st.editor.light_theme())
    }

    /// The colours of the theme Settings picks.
    pub fn theme(&self) -> crate::chrome::Theme {
        self.with(|st| {
            let mut theme = *crate::chrome::theme_of(st.editor.light_theme());
            // a plugin's accent (`ui.look`), shaded as the theme shades its own
            if let Some(accent) = st.plugins.as_ref().and_then(|p| p.look_now().accent) {
                crate::plugins::shade_accent(&mut theme, accent);
            }
            theme
        })
    }

    /// The tab Settings opens on (the one last shown).
    pub fn settings_tab(&self) -> SettingsTab {
        self.with(|st| SettingsTab::ALL.get(st.settings_tab as usize).copied().unwrap_or(SettingsTab::General))
    }

    pub fn set_settings_tab(&self, tab: SettingsTab) {
        self.with(|st| {
            st.settings_tab = tab.index();
            st.recording = None;
            keep_settings(st);
        });
    }

    pub fn settings_page(&self, tab: SettingsTab) -> SettingsPage {
        self.with(|st| st.page(tab))
    }

    /// A toggle row was tapped to `on`.
    pub fn settings_toggle(&self, control: SettingsControl, on: bool) {
        self.with(|st| match control {
            SettingsControl::Pref { pref } => st.set_pref(pref, f64::from(u8::from(on))),
            SettingsControl::Fill { control } => st.change_fill(|f| tool_api::fill_toggle(f, control, on)),
            _ => {}
        });
    }

    /// A slider row's thumb moved to `position` (0..1 along its track).
    pub fn settings_slider(&self, control: SettingsControl, position: f32) {
        if !position.is_finite() {
            return;
        }
        let t = position.clamp(0.0, 1.0);
        self.with(|st| match control {
            SettingsControl::Pref { pref } => {
                if let Kind::Slider { min, max, .. } = pref.kind() {
                    st.set_pref(pref, f64::from(min + (max - min) * t));
                }
            }
            SettingsControl::Fill { control } => st.change_fill(|f| tool_api::fill_slider(f, control, t)),
            _ => {}
        });
    }

    /// Choice `index` of a segments row was tapped.
    pub fn settings_segment(&self, control: SettingsControl, index: u32) {
        self.with(|st| match control {
            SettingsControl::Pref { pref } => st.set_pref(pref, f64::from(index)),
            SettingsControl::Fill { control } => st.change_fill(|f| tool_api::fill_segment(f, control, index)),
            _ => {}
        });
    }

    /// The list a choice row pushes.
    pub fn settings_choices(&self, control: SettingsControl) -> SettingsChoices {
        self.with(|st| {
            let back = SettingsTab::ALL.get(st.settings_tab as usize).copied().unwrap_or(SettingsTab::General);
            let (items, chosen) = match control {
                SettingsControl::Pref { pref } => match pref.kind() {
                    Kind::Choice(items, _) => {
                        let (items, chosen) = crate::settings::choice_items(pref, items, st.prefs.index(pref));
                        (items.iter().map(|s| (*s).to_owned()).collect(), Some(chosen))
                    }
                    _ => (Vec::new(), None),
                },
                SettingsControl::Fill { control } => tool_api::fill_choices(&st.editor.fill_settings(), control),
                _ => (Vec::new(), None),
            };
            SettingsChoices { back: back.label().to_owned(), items, chosen }
        })
    }

    /// Item `index` of a choice row's list was picked.
    pub fn settings_choose(&self, control: SettingsControl, index: u32) {
        self.with(|st| match control {
            SettingsControl::Pref { pref } => st.set_pref(pref, f64::from(index)),
            SettingsControl::Fill { control } => st.change_fill(|f| tool_api::fill_choose(f, control, index)),
            _ => {}
        });
    }

    /// The text typed into a field row, on Return or leaving it: a number within its range (the
    /// value stays when it holds none), or the project's name.
    pub fn settings_text(&self, control: SettingsControl, text: String) {
        match control {
            SettingsControl::Pref { pref } => self.with(|st| {
                if let Kind::Number { min, max, .. } = pref.kind() {
                    let now = st.prefs.number(pref) as u32;
                    let v = crate::library::number_from_text(text, min, max, now);
                    st.set_pref(pref, f64::from(v));
                }
            }),
            SettingsControl::Info { value: InfoValue::Name } => {
                if let Err(e) = self.rename_project(text) {
                    log::warn!("renaming the project: {e}");
                }
            }
            _ => {}
        }
    }

    /// A colour well's colour, `0xRRGGBB`.
    pub fn settings_colour(&self, control: SettingsControl, rgb: u32) {
        if let SettingsControl::Pref { pref } = control
            && matches!(pref.kind(), Kind::Colour(_))
        {
            self.with(|st| st.set_pref(pref, f64::from(rgb & 0xFF_FFFF)));
        }
    }

    /// A button row was tapped.
    pub fn settings_button(&self, control: SettingsControl) -> SettingsOutcome {
        let SettingsControl::Button { button } = control else { return SettingsOutcome::Nothing };
        match button {
            SettingsButton::Reset => {
                self.with(|st| {
                    let tab = SettingsTab::ALL.get(st.settings_tab as usize).copied().unwrap_or(SettingsTab::General);
                    st.reset_tab(tab);
                });
                SettingsOutcome::Nothing
            }
            // (a big project's save and copy take a while: off the interface's thread, under a sheet)
            SettingsButton::BackupNow => {
                SettingsOutcome::Working { title: crate::backup::BACKING_UP.into(), button: SettingsButton::BackupNow }
            }
            SettingsButton::Crop => {
                self.edit(crate::editor::Editor::start_crop);
                SettingsOutcome::Close
            }
            SettingsButton::CleanUpStorage => {
                SettingsOutcome::CleanUp { title: CLEANING_UP.into(), message: CLEANING_UP_MESSAGE.into() }
            }
            // (its movies are deleted off the interface's thread, under a sheet)
            SettingsButton::ClearCache => {
                SettingsOutcome::Working { title: CLEARING_CACHE.into(), button: SettingsButton::ClearCache }
            }
            SettingsButton::SetThumbnailFrame => {
                self.with(|st| st.editor.set_thumbnail_frame());
                SettingsOutcome::Nothing
            }
            SettingsButton::ConvertVectorGroups => {
                let made = self.with(|st| st.editor.convert_vector_groups());
                SettingsOutcome::Alert { title: "Convert Vector Groups".into(), message: converted_groups(made) }
            }
            SettingsButton::ResetQuickGuides => {
                self.with(|st| {
                    st.guides.shown = 0;
                    keep_settings(st);
                });
                SettingsOutcome::Notice { title: "Reset All Quick Guides".into(), message: String::new(), seconds: 1.0 }
            }
            SettingsButton::ResetShortcuts => SettingsOutcome::Confirm {
                title: RESET_SHORTCUTS_TITLE.into(),
                message: RESET_SHORTCUTS_MESSAGE.into(),
                confirm: "Reset".into(),
                destructive: true,
                button,
            },
            SettingsButton::RemoveVectorOverlaps => SettingsOutcome::Confirm {
                title: REMOVE_OVERLAPS_TITLE.into(),
                message: REMOVE_OVERLAPS_MESSAGE.into(),
                confirm: "Yes".into(),
                destructive: true,
                button,
            },
        }
    }

    /// The alert of a [`SettingsOutcome::Confirm`] was answered with its button: the work's
    /// progress sheet (Remove Partial Vector Overlaps), else nothing (Reset All Shortcuts done).
    pub fn settings_confirmed(&self, button: SettingsButton) -> SettingsOutcome {
        match button {
            SettingsButton::ResetShortcuts => {
                self.with(|st| {
                    st.keymap = Default::default();
                    st.recording = None;
                    keep_settings(st);
                });
                SettingsOutcome::Nothing
            }
            SettingsButton::RemoveVectorOverlaps => {
                SettingsOutcome::Working { title: REMOVING_OVERLAPS.into(), button }
            }
            _ => SettingsOutcome::Nothing,
        }
    }

    /// The work under a [`SettingsOutcome::Working`] sheet (off the interface's thread), and what
    /// it tells when done. Remove Partial Vector Overlaps cuts the open project's vector outlines
    /// where they meet, starts a fresh undo history and saves the project.
    pub fn settings_work(&self, button: SettingsButton) -> SettingsOutcome {
        match button {
            SettingsButton::RemoveVectorOverlaps => {
                let changed = self.with(|st| st.editor.remove_partial_overlaps());
                log::info!("removed partial vector overlaps: {changed} layers and groups changed");
                if let Err(e) = self.save() {
                    log::warn!("saving the project: {e}");
                }
                SettingsOutcome::Notice {
                    title: REMOVED_OVERLAPS.into(),
                    message: String::new(),
                    seconds: REMOVED_OVERLAPS_SECONDS,
                }
            }
            SettingsButton::CleanUpStorage => self.clean_up_storage(),
            SettingsButton::ClearCache => {
                self.clear_cache();
                self.settings_measure();
                SettingsOutcome::Nothing
            }
            SettingsButton::BackupNow => {
                let notice = self.backup_project();
                SettingsOutcome::Notice { title: notice.title, message: String::new(), seconds: notice.seconds }
            }
            _ => SettingsOutcome::Nothing,
        }
    }

    /// Clean Up Project Storage (after [`SettingsOutcome::CleanUp`], off the interface's thread):
    /// saves the project, then writes its file again without the pictures, movies, sounds and
    /// clips kept in it that nothing in the project names any more (nor will later saves). Tells
    /// how much room it made (the file's room on the disk before, less after).
    pub fn clean_up_storage(&self) -> SettingsOutcome {
        let cleaned = self.clean_up();
        // (Info shows the size it is now)
        self.settings_measure();
        let freed = match cleaned {
            Ok(freed) => freed,
            Err(e) => {
                log::warn!("cleaning up the project: {e}");
                return SettingsOutcome::Alert { title: CLEANED_UP.into(), message: e.to_string() };
            }
        };
        SettingsOutcome::Notice { title: CLEANED_UP.into(), message: cleaned_up(freed), seconds: CLEANED_UP_SECONDS }
    }

    /// Settings Info's Storage Usage and Cache Usage measured on the disk, with the session let go
    /// of meanwhile (the interfaces call it off their own thread when Info shows, then build the
    /// page again if they changed): whether they changed.
    pub fn settings_measure(&self) -> bool {
        self.measure_info_with(project_on_disk)
    }

    /// Clear Cache (under its [`SettingsOutcome::Working`] sheet, off the interface's thread):
    /// the open project's cache let go (the movies written out for its videos; the decoder writes
    /// them again when it next needs them).
    pub fn clear_cache(&self) {
        let (deck, keys) = self.with(|st| (st.media.deck.clone(), st.video_keys()));
        let freed = deck.clear_cached(&keys);
        log::info!("cleared the project's cache: {} KB", freed / 1024);
    }

    /// A shortcut row was tapped: it waits for keys (the next key press with its modifiers
    /// becomes its keys; Escape stops waiting). Tapping it again stops waiting.
    pub fn settings_record_keys(&self, shortcut: Shortcut) {
        self.with(|st| st.recording = if st.recording == Some(shortcut) { None } else { Some(shortcut) });
    }

    /// The shortcut waiting for its keys, if any.
    pub fn settings_recording(&self) -> Option<Shortcut> {
        self.with(|st| st.recording)
    }

    /// Stops waiting for keys.
    pub fn settings_stop_recording(&self) {
        self.with(|st| st.recording = None);
    }

    /// After a key press while a shortcut waited for its keys: the alert to show when they were
    /// refused (another shortcut has them), once; else nothing.
    pub fn settings_keys_refused(&self) -> SettingsOutcome {
        self.with(|st| st.keys_refused.take().unwrap_or(SettingsOutcome::Nothing))
    }

    /// A shortcut row's clear button: keys given to it give way to its first keys, and its first
    /// keys to none. When another shortcut has its first keys now, nothing changes and the
    /// duplicate alert names it.
    pub fn settings_clear_keys(&self, shortcut: Shortcut) -> SettingsOutcome {
        self.with(|st| {
            if st.recording == Some(shortcut) {
                st.recording = None;
            }
            match st.keymap.clear(shortcut) {
                Ok(_) => {
                    keep_settings(st);
                    SettingsOutcome::Nothing
                }
                Err((combo, other)) => keys_refused(&combo, other),
            }
        })
    }

    /// Names the open project `name` (Info's Name); its file follows the name. A blank name
    /// leaves it as it was.
    pub fn rename_project(&self, name: String) -> Result<(), crate::FileError> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Ok(());
        }
        let file = self.with(|st| {
            st.editor.set_project_name(name.clone());
            st.file.clone()
        });
        let Some(path) = file else { return Ok(()) };
        self.save()?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let stem = crate::library::safe_stem(&name);
        let ext = tooncraft_engine::projfile::EXTENSION;
        let Some(to) = crate::library::unused(&dir, &stem, Some(ext), Some(&path)) else { return Ok(()) };
        if to != path {
            // (no save under way meanwhile; the next goes on from the last under the new name)
            let mut saving = self.shared.saving.lock();
            crate::changes::rename(&path, &to)
                .map_err(|e| crate::FileError::Io { reason: format!("{}: {e}", path.display()) })?;
            if let Some(last) = saving.as_mut().filter(|last| last.path == path) {
                last.path.clone_from(&to);
            }
            self.with(|st| {
                if st.file.as_ref() == Some(&path) {
                    st.file = Some(to);
                }
            });
        }
        Ok(())
    }

    /// The pressure curve page's points and line.
    pub fn pressure_curve(&self) -> PressureCurveView {
        self.with(|st| {
            let c = st.touches.curve.clone().unwrap_or_default();
            PressureCurveView {
                xs: c.points().iter().map(|p| p.0).collect(),
                ys: c.points().iter().map(|p| p.1).collect(),
                line: (0..CURVE_SAMPLES).map(|i| c.apply(i as f32 / (CURVE_SAMPLES - 1) as f32)).collect(),
            }
        })
    }

    /// A press on the curve's square at (`x`, `y`) (0..1, `y` up): the point within `reach`, or a
    /// new one there. Returns the point's index, to drag.
    pub fn pressure_curve_press(&self, x: f32, y: f32, reach: f32) -> Option<u32> {
        self.change_curve(|c| c.point_at(x, y, reach).or_else(|| c.add(x, y)))
    }

    /// Whether a press at (`x`, `y`) lands on a point within `reach` (a tap there opens its
    /// menu); its index.
    pub fn pressure_curve_point_at(&self, x: f32, y: f32, reach: f32) -> Option<u32> {
        self.with(|st| st.touches.curve.clone().unwrap_or_default().point_at(x, y, reach).map(|i| i as u32))
    }

    pub fn pressure_curve_move(&self, index: u32, x: f32, y: f32) {
        self.change_curve(|c| {
            c.move_point(index as usize, x, y);
            None::<usize>
        });
    }

    /// Deletes point `index` (never an end point); true when it went.
    pub fn pressure_curve_delete(&self, index: u32) -> bool {
        self.change_curve(|c| c.remove(index as usize).then_some(0)).is_some()
    }

    /// Whether point `index` can be deleted (its menu offers Delete).
    pub fn pressure_curve_can_delete(&self, index: u32) -> bool {
        self.with(|st| {
            let n = st.touches.curve.as_ref().map_or(2, |c| c.points().len());
            index > 0 && (index as usize) + 1 < n
        })
    }

    /// The straight line again.
    pub fn pressure_curve_reset(&self) {
        self.with(|st| {
            st.touches.curve = None;
            keep_settings(st);
        });
    }
}

impl Session {
    /// [`Session::settings_measure`], each file's room on the disk read with `room_of`: what the
    /// project's file and cache are is read with the session held, the disk with it let go of.
    pub(crate) fn measure_info_with(&self, room_of: impl Fn(&Path) -> u64) -> bool {
        let (opens, file, deck, keys) =
            self.with(|st| (st.opens, st.file.clone(), st.media.deck.clone(), st.video_keys()));
        let storage = file.as_deref().map_or(0, &room_of);
        let cache = deck.cached(&keys).iter().map(|f| room_of(f)).sum();
        let sizes = InfoSizes { opens, file, storage, cache };
        self.with(|st| {
            // another project opened meanwhile: these were the one before's
            if st.opens != sizes.opens || st.file != sizes.file {
                return false;
            }
            let changed = st.info_sizes.as_ref() != Some(&sizes);
            st.info_sizes = Some(sizes);
            changed
        })
    }

    fn change_curve<T>(&self, f: impl FnOnce(&mut Curve) -> Option<T>) -> Option<u32>
    where
        T: TryInto<u32>,
    {
        self.with(|st| {
            let mut c = st.touches.curve.clone().unwrap_or_default();
            let out = f(&mut c);
            st.touches.curve = (!c.is_straight()).then_some(c);
            keep_settings(st);
            out.and_then(|v| v.try_into().ok())
        })
    }
}

#[cfg(test)]
mod sheet_place_tests {
    use super::*;

    /// Landscape (1133 × 744): the measured card, 216.5 to 916.5 across and 32 to 712 down; a
    /// portrait or short screen: the sheet from 54 down, the screen's width.
    #[test]
    fn settings_is_a_centred_card_on_a_wide_screen_and_a_sheet_else() {
        let p = settings_sheet_place(1133.0, 744.0);
        assert!(p.card);
        assert_eq!((p.x, p.x + p.width, p.y, p.y + p.height), (216.5, 916.5, 32.0, 712.0));
        let p = settings_sheet_place(744.0, 1133.0);
        assert!(!p.card);
        assert_eq!((p.x, p.y, p.width, p.height), (0.0, 54.0, 744.0, 1079.0));
        assert!(!settings_sheet_place(1280.0, 600.0).card);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tool;

    fn rows(page: &SettingsPage) -> Vec<&SettingsItem> {
        page.cards.iter().flat_map(|c| &c.groups).flat_map(|g| &g.rows).collect()
    }

    fn row(page: &SettingsPage, control: SettingsControl) -> &SettingsItem {
        rows(page).into_iter().find(|r| r.control == control).unwrap()
    }

    #[test]
    fn every_tab_lists_its_cards_with_the_measured_heights() {
        let s = Session::new();
        let tabs = settings_tabs();
        // the reference's eight, then Plugins, whose page the interfaces draw from the plugins' cards
        assert_eq!(tabs.len(), 9);
        assert_eq!(tabs.last().map(|t| (t.tab, t.icon)), Some((SettingsTab::Plugins, Icon::SettingsPlugins)));
        assert!(s.settings_page(SettingsTab::Plugins).cards.is_empty());
        assert_eq!(tabs[1].icon, Icon::Fill);
        let general = s.settings_page(SettingsTab::General);
        // General: 3 toggles, a segments row, 2 toggles, 2 segments rows, under a title
        assert_eq!(general.cards[0].height, TITLED_TOP + 5.0 * ROW + 3.0 * SEGMENTS_ROW + CARD_BOTTOM);
        assert_eq!(general.cards[0].height, 512.0);
        assert_eq!(general.cards[1].height, 211.0);
        // Tools: the Fill card with its two parts, as measured (676.5)
        let tools = s.settings_page(SettingsTab::Tools);
        let fill = &tools.cards[3];
        assert_eq!(fill.groups.len(), 3);
        assert!(fill.groups[1].line && !fill.groups[0].line);
        assert_eq!(fill.height, 676.5);
        assert_eq!(tools.cards[0].height, 272.0);
        assert_eq!(tools.cards[2].height, 523.0);
        assert_eq!(tools.fill_top, Some(272.0 + 84.0 + 523.0 + 3.0 * CARD_GAP));
        // Info and Backup: untitled cards of rows and buttons
        let info = s.settings_page(SettingsTab::Info);
        assert_eq!(info.cards[0].height, 54.0);
        assert_eq!(info.cards[1].height, 151.0);
        assert_eq!(info.cards[2].height, 231.0);
        let backup = s.settings_page(SettingsTab::Backup);
        assert_eq!((backup.cards[0].height, backup.cards[1].height), (198.0, 57.0));
        let keyboard = s.settings_page(SettingsTab::Keyboard);
        assert_eq!(keyboard.cards[0].height, 101.0);
        // the reference's ten, the interface size keys' card, then Reset All Shortcuts
        assert_eq!(keyboard.cards.len(), 12);
        // the values as shown
        let gestures = s.settings_page(SettingsTab::Gestures);
        let r = row(&gestures, SettingsControl::Pref { pref: Pref::ShapeAssistDelay });
        assert_eq!(r.kind, SettingsKind::Slider { position: 0.5 / 1.4, text: "0.6s".into() });
        let r = row(&gestures, SettingsControl::Pref { pref: Pref::PageFlipFrames });
        assert_eq!(r.kind, SettingsKind::Slider { position: 9.0 / 49.0, text: "10".into() });
        let r = row(&general, SettingsControl::Pref { pref: Pref::EffectQuality });
        assert_eq!(r.kind, SettingsKind::Choice { value: "High".into() });
        let r = row(&info, SettingsControl::Info { value: InfoValue::Resolution });
        assert_eq!(r.kind, SettingsKind::Value { text: "1920 x 1080px".into() });
        let r = row(&keyboard, SettingsControl::Shortcut { shortcut: Shortcut::Redo });
        assert_eq!(
            r.kind,
            SettingsKind::Keys { text: Some(shown("z", true, true, false)), recording: false, clear: true }
        );
    }

    #[test]
    fn override_smoothing_shows_its_three_switches_starting_from_their_defaults_each_time() {
        let s = Session::new();
        let labels = |s: &Session| {
            rows(&s.settings_page(SettingsTab::Tools)).iter().map(|r| r.label.clone()).collect::<Vec<_>>()
        };
        let kind = |s: &Session, pref: Pref| {
            row(&s.settings_page(SettingsTab::Tools), SettingsControl::Pref { pref }).kind.clone()
        };
        let height = |s: &Session| s.settings_page(SettingsTab::Tools).cards[2].height;
        let shut = height(&s);
        assert!(!labels(&s).iter().any(|l| l == "Show Smoothing Gap"));
        let over = SettingsControl::Pref { pref: Pref::OverrideSmoothing };
        s.settings_toggle(over, true);
        let l = labels(&s);
        let at = l.iter().position(|x| x == "Override Smoothing Settings").unwrap();
        assert_eq!(l[at + 1..at + 4], ["Show Smoothing Gap", "Catch Up When Stroke Ends", "Adjust With Speed"]);
        assert_eq!(height(&s), shut + 3.0 * ROW);
        let on = |on: bool| SettingsKind::Toggle { on };
        let all =
            |s: &Session| [Pref::SmoothingShowGap, Pref::SmoothingCatchUp, Pref::SmoothingAdjust].map(|p| kind(s, p));
        assert_eq!(all(&s), [on(false), on(true), on(true)]);
        // every stroke's brush takes them in place of its own
        s.settings_toggle(SettingsControl::Pref { pref: Pref::SmoothingShowGap }, true);
        s.settings_toggle(SettingsControl::Pref { pref: Pref::SmoothingCatchUp }, false);
        let b = s.edit(|e| e.stroke_brush());
        assert_eq!((b.show_gap, b.catch_up, b.adjust_with_speed), (true, false, true));
        // off: the brush's own again, the rows gone; on again: from the defaults
        s.settings_toggle(over, false);
        let own = s.edit(|e| e.brush().clone());
        let b = s.edit(|e| e.stroke_brush());
        assert_eq!((b.show_gap, b.catch_up), (own.show_gap, own.catch_up));
        assert_eq!(height(&s), shut);
        s.settings_toggle(over, true);
        assert_eq!(all(&s), [on(false), on(true), on(true)]);
        let b = s.edit(|e| e.stroke_brush());
        assert_eq!((b.show_gap, b.catch_up, b.adjust_with_speed), (false, true, true));
    }

    #[test]
    fn the_pen_buttons_row_is_on_the_gestures_page_and_sets_what_the_button_does() {
        use crate::editor::{PenButtonOutcome as O, Tool};
        let s = Session::new();
        let pen = SettingsControl::Pref { pref: Pref::PenButton };
        let g = s.settings_page(SettingsTab::Gestures);
        assert_eq!(row(&g, pen).label, "Pen Button");
        let choices = s.settings_choices(pen);
        assert_eq!(choices.items.len(), 4);
        assert_eq!(choices.chosen, Some(0));
        // the first: the eraser and back
        assert_eq!(s.press_pen_button(), O::ToolChanged);
        assert_eq!(s.edit(|e| e.tool()), Tool::Eraser);
        // the colour picker: the interface shows it
        s.settings_choose(pen, 2);
        assert_eq!(s.press_pen_button(), O::ShowColourPicker);
        // nothing; kept with the settings
        s.settings_choose(pen, 3);
        assert_eq!(s.press_pen_button(), O::Nothing);
        let kept = crate::settings::AppSettings::from_json(&s.with(|st| st.app_settings()).to_json());
        assert_eq!(kept.prefs.index(Pref::PenButton), 3);
    }

    #[test]
    fn rows_change_their_settings_and_reset_puts_them_back() {
        let s = Session::new();
        let pref = |pref| SettingsControl::Pref { pref };
        s.settings_toggle(pref(Pref::FingerDrawing), false);
        s.settings_slider(pref(Pref::TouchSensitivity), 0.25);
        s.settings_segment(pref(Pref::TextDrag), 1);
        s.settings_choose(pref(Pref::EffectQuality), 3);
        s.settings_text(pref(Pref::DrawingLength), "4 frames".into());
        s.settings_text(pref(Pref::BackupInterval), "x".into());
        s.settings_colour(pref(Pref::BoneColour), 0x10203040);
        s.settings_slider(SettingsControl::Fill { control: FillControl::GapSize }, 0.5);
        let g = s.settings_page(SettingsTab::Gestures);
        assert_eq!(row(&g, pref(Pref::FingerDrawing)).kind, SettingsKind::Toggle { on: false });
        assert_eq!(
            row(&g, pref(Pref::TouchSensitivity)).kind,
            SettingsKind::Slider { position: 0.25, text: "25%".into() }
        );
        let general = s.settings_page(SettingsTab::General);
        assert_eq!(
            row(&general, pref(Pref::DrawingLength)).kind,
            SettingsKind::Field { text: "4".into(), number: true }
        );
        assert_eq!(row(&general, pref(Pref::EffectQuality)).kind, SettingsKind::Choice { value: "Ultra".into() });
        let b = s.settings_page(SettingsTab::Backup);
        assert_eq!(row(&b, pref(Pref::BackupInterval)).kind, SettingsKind::Field { text: "20".into(), number: true });
        let a = s.settings_page(SettingsTab::Appearance);
        assert_eq!(row(&a, pref(Pref::BoneColour)).kind, SettingsKind::Colour { rgb: 0x203040 });
        assert_eq!(s.fill_options().gap_size, 25);
        // a choice row's list
        let c = s.settings_choices(pref(Pref::EffectQuality));
        assert_eq!((c.items.len(), c.chosen), (4, Some(3)));
        let c = s.settings_choices(SettingsControl::Fill { control: FillControl::BlendMode });
        assert_eq!((c.items.len(), c.chosen), (4, Some(0)));
        // Reset on a tab puts back only that tab's settings
        s.set_settings_tab(SettingsTab::Gestures);
        s.settings_button(SettingsControl::Button { button: SettingsButton::Reset });
        let g = s.settings_page(SettingsTab::Gestures);
        assert_eq!(row(&g, pref(Pref::FingerDrawing)).kind, SettingsKind::Toggle { on: true });
        let general = s.settings_page(SettingsTab::General);
        assert_eq!(row(&general, pref(Pref::EffectQuality)).kind, SettingsKind::Choice { value: "Ultra".into() });
        s.set_fill_threshold(0.2);
        s.set_settings_tab(SettingsTab::Tools);
        s.settings_button(SettingsControl::Button { button: SettingsButton::Reset });
        assert_eq!(s.fill_options().gap_size, 40);
        assert_eq!((s.fill_options().threshold * 255.0).round(), 51.0);
    }

    #[test]
    fn the_video_decoding_memory_row_sets_what_the_decoder_holds() {
        let s = Session::new();
        let pref = SettingsControl::Pref { pref: Pref::VideoMemory };
        // the Import tab's last card before Reset: Low | Medium | High, on Medium
        let page = s.settings_page(SettingsTab::Import);
        let r = row(&page, pref);
        assert_eq!(r.label, "Video Decoding Memory Usage");
        assert_eq!(
            r.kind,
            SettingsKind::Segments { labels: vec!["Low".into(), "Medium".into(), "High".into()], chosen: 1 }
        );
        assert_eq!(page.cards[page.cards.len() - 2].groups[0].title.as_deref(), Some("Resources"));
        // Low: two movies open at most, 256 MB of pictures kept
        s.settings_segment(pref, 0);
        let (movies, bytes) = s.with(|st| st.media.deck.memory());
        assert_eq!((movies, bytes >> 20), (2, 256));
        s.settings_segment(pref, 2);
        assert_eq!(s.with(|st| st.media.deck.memory()).0, 8);
        // Reset: Medium again
        s.set_settings_tab(SettingsTab::Import);
        s.settings_button(SettingsControl::Button { button: SettingsButton::Reset });
        assert_eq!(s.with(|st| st.media.deck.memory()), (5, 512 << 20));
    }

    #[test]
    fn the_preferences_reach_the_editor() {
        let s = Session::with_canvas(200, 100, 12);
        s.set_viewport(200.0, 100.0, 1.0, 0.0, 0.0, 0.0, 0.0);
        s.fit();
        let pref = |pref| SettingsControl::Pref { pref };
        // flipping by the row or the menu shows on the other
        s.settings_toggle(pref(Pref::FlipCanvasX), true);
        s.flip_canvas(false);
        let general = s.settings_page(SettingsTab::General);
        assert_eq!(row(&general, pref(Pref::FlipCanvasX)).kind, SettingsKind::Toggle { on: true });
        assert_eq!(row(&general, pref(Pref::FlipCanvasY)).kind, SettingsKind::Toggle { on: true });
        // a new drawing takes the default length
        s.settings_text(pref(Pref::DrawingLength), "3".into());
        s.add_drawing();
        let tl = s.timeline();
        assert_eq!(tl.rows[0].cells.last().map(|c| c.length), Some(3));
        // the buttons step by drawings
        s.settings_segment(pref(Pref::StepButtons), 1);
        s.go_to_frame(1);
        s.next_frame();
        assert_eq!(s.timeline().frame, 2);
        s.settings_segment(pref(Pref::StepButtons), 0);
        s.next_frame();
        assert_eq!(s.timeline().frame, 3);
        // pausing goes back to where playback started
        s.settings_toggle(pref(Pref::ResetFrameOnPause), true);
        s.go_to_frame(1);
        s.play_pause();
        s.with(|st| st.editor.go_to_frame(2));
        s.play_pause();
        assert_eq!(s.timeline().frame, 1);
        // finger drawing off: a finger doesn't draw
        s.settings_toggle(pref(Pref::FingerDrawing), false);
        s.with(|st| assert!(!st.touches.settings.finger_drawing));
        s.tap_tool(Tool::Brush);
    }

    /// `key` with the modifiers held as a row shows them on this system.
    fn shown(key: &str, command: bool, shift: bool, alt: bool) -> String {
        KeyCombo { key: key.into(), command, shift, alt }.text()
    }

    /// Ctrl pressed on the way to Ctrl+Y comes as a key of its own: the row goes on waiting, and
    /// takes the key pressed with it (Redo became "Ctrl and Ctrl", which nothing could press).
    #[test]
    fn a_modifier_pressed_by_itself_is_not_taken_for_the_key() {
        let s = Session::new();
        let keys = |s: &Session| match row(
            &s.settings_page(SettingsTab::Keyboard),
            SettingsControl::Shortcut { shortcut: Shortcut::Redo },
        )
        .kind
        .clone()
        {
            SettingsKind::Keys { text, recording, .. } => (text, recording),
            other => panic!("{other:?}"),
        };
        s.settings_record_keys(Shortcut::Redo);
        for (key, command, shift, alt) in [
            ("controlleft", true, false, false),
            ("controlright", true, false, false),
            ("shiftleft", true, true, false),
            ("altright", true, true, true),
            ("superleft", false, false, false),
        ] {
            assert_eq!(s.key(key.into(), command, shift, alt), None, "{key}");
            assert_eq!(keys(&s), (Some(WAITING_FOR_KEYS.into()), true), "{key}");
        }
        assert_eq!(s.key("y".into(), true, false, false), None);
        assert_eq!(keys(&s), (Some(shown("y", true, false, false)), false));
        assert!(matches!(s.settings_keys_refused(), SettingsOutcome::Nothing));
        assert_eq!(s.key("controlleft".into(), true, false, false), None);
        assert_eq!(s.key("y".into(), true, false, false), Some(Shortcut::Redo));
    }

    #[test]
    fn shortcuts_are_recorded_cleared_and_run_by_their_new_keys() {
        let s = Session::new();
        s.settings_record_keys(Shortcut::AddAnimationLayer);
        let page = s.settings_page(SettingsTab::Keyboard);
        let r = row(&page, SettingsControl::Shortcut { shortcut: Shortcut::AddAnimationLayer });
        assert_eq!(r.kind, SettingsKind::Keys { text: Some(WAITING_FOR_KEYS.into()), recording: true, clear: false });
        assert_eq!(s.settings_recording(), Some(Shortcut::AddAnimationLayer));
        // the next key press becomes its keys and runs nothing
        assert_eq!(s.key("n".into(), false, false, true), None);
        assert_eq!(s.timeline().rows.len(), 1);
        assert_eq!(s.key("n".into(), false, false, true), Some(Shortcut::AddAnimationLayer));
        assert_eq!(s.timeline().rows.len(), 2);
        let page = s.settings_page(SettingsTab::Keyboard);
        let r = row(&page, SettingsControl::Shortcut { shortcut: Shortcut::AddAnimationLayer });
        assert_eq!(
            r.kind,
            SettingsKind::Keys { text: Some(shown("n", false, false, true)), recording: false, clear: true }
        );
        s.settings_clear_keys(Shortcut::Undo);
        assert_eq!(s.key("z".into(), true, false, false), None);
        // keys another shortcut has are refused, with an alert naming it, once
        s.settings_record_keys(Shortcut::AddDrawingLayer);
        assert_eq!(s.key("n".into(), false, false, true), None);
        match s.settings_keys_refused() {
            SettingsOutcome::Alert { title, message } => {
                assert_eq!(title, DUPLICATE_KEYS);
                assert!(message.contains("Add Animation Layer"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(s.settings_keys_refused(), SettingsOutcome::Nothing));
        assert_eq!(s.key("n".into(), false, false, true), Some(Shortcut::AddAnimationLayer));
        // Escape stops waiting
        s.settings_record_keys(Shortcut::Redo);
        assert_eq!(s.key("escape".into(), false, false, false), None);
        assert_eq!(s.key("z".into(), true, true, false), Some(Shortcut::Redo));
    }

    #[test]
    fn while_cropping_the_tool_colour_picker_and_panel_keys_do_nothing() {
        let s = Session::with_canvas(32, 32, 12);
        let tool = s.with(|st| st.editor.tool());
        assert_eq!(s.settings_button(SettingsControl::Button { button: SettingsButton::Crop }), SettingsOutcome::Close);
        assert!(s.cropping());
        // the pipette (I), the colour picker (Alt+C), the brush (B), the Layers panel (Alt+D)
        for (key, alt) in [("i", false), ("c", true), ("b", false), ("d", true)] {
            assert_eq!(s.key(key.into(), false, false, alt), None, "{key}");
        }
        assert!(s.cropping());
        assert_eq!(s.with(|st| st.editor.tool()), tool);
        // the view's zoom and undo still work
        assert_eq!(s.key("=".into(), true, false, false), Some(Shortcut::ZoomIn));
        assert_eq!(s.key("z".into(), true, false, false), Some(Shortcut::Undo));
        // the crop put down (another tool taken up), the keys work again
        s.tap_tool(Tool::Eraser);
        assert!(!s.cropping());
        assert_eq!(s.key("c".into(), false, false, true), Some(Shortcut::ColourPicker));
        assert_eq!(s.key("i".into(), false, false, false), Some(Shortcut::Tool { tool: Tool::Pipette }));
    }

    #[test]
    fn a_shortcut_row_and_reset_all_bring_the_first_keys_back() {
        let s = Session::new();
        let keys = |s: &Session, shortcut| match row(
            &s.settings_page(SettingsTab::Keyboard),
            SettingsControl::Shortcut { shortcut },
        )
        .kind
        .clone()
        {
            SettingsKind::Keys { text, clear, .. } => (text, clear),
            other => panic!("{other:?}"),
        };
        // Copy given its own keys: the clear button brings Ctrl+C back, and the keys run it again
        s.settings_record_keys(Shortcut::Copy);
        assert_eq!(s.key("k".into(), false, false, false), None);
        assert_eq!(keys(&s, Shortcut::Copy), (Some("K".into()), true));
        assert_eq!(s.settings_clear_keys(Shortcut::Copy), SettingsOutcome::Nothing);
        assert_eq!(keys(&s, Shortcut::Copy), (Some(shown("c", true, false, false)), true));
        assert_eq!(s.key("c".into(), true, false, false), Some(Shortcut::Copy));
        // a row without keys whose first keys exist keeps its clear button (it brings them back)
        assert_eq!(s.settings_clear_keys(Shortcut::Copy), SettingsOutcome::Nothing);
        assert_eq!(keys(&s, Shortcut::Copy), (None, true));
        // one with neither shows none
        assert_eq!(keys(&s, Shortcut::AddAnimationLayer), (None, false));
        // first keys another shortcut holds now: refused, naming it
        s.settings_record_keys(Shortcut::Paste);
        assert_eq!(s.key("c".into(), true, false, false), None);
        match s.settings_clear_keys(Shortcut::Copy) {
            SettingsOutcome::Alert { title, message } => {
                assert_eq!(title, DUPLICATE_KEYS);
                assert!(message.contains("Paste"), "{message}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(keys(&s, Shortcut::Copy), (None, true));
        // Reset All Shortcuts, the last card, asks first, then gives every shortcut its first keys
        let page = s.settings_page(SettingsTab::Keyboard);
        let last = page.cards.last().and_then(|c| c.groups.first()).and_then(|g| g.rows.first()).expect("a row");
        let button = SettingsControl::Button { button: SettingsButton::ResetShortcuts };
        assert_eq!((last.control, last.label.as_str()), (button, "Reset All Shortcuts"));
        let SettingsOutcome::Confirm { button: asked, destructive: true, .. } = s.settings_button(button) else {
            panic!("no alert")
        };
        assert_eq!(keys(&s, Shortcut::Paste), (Some(shown("c", true, false, false)), true));
        assert_eq!(s.settings_confirmed(asked), SettingsOutcome::Nothing);
        assert_eq!(keys(&s, Shortcut::Copy), (Some(shown("c", true, false, false)), true));
        assert_eq!(keys(&s, Shortcut::Paste), (Some(shown("v", true, false, false)), true));
        assert_eq!(s.with(|st| st.keymap.clone()), crate::keys::Keymap::default());
    }

    #[test]
    fn the_pressure_curve_page_adds_moves_and_deletes_points_and_is_kept() {
        let dir = std::env::temp_dir().join(format!("tooncraft-curve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_settings_folder(dir.to_string_lossy().into_owned());
        let v = s.pressure_curve();
        assert_eq!((v.xs.clone(), v.ys.clone()), (vec![0.0, 1.0], vec![0.0, 1.0]));
        assert_eq!(v.line.len(), CURVE_SAMPLES);
        // a press away from the points adds one; on a point, takes it
        assert_eq!(s.pressure_curve_press(0.5, 0.2, 0.04), Some(1));
        assert_eq!(s.pressure_curve_press(0.51, 0.21, 0.04), Some(1));
        s.pressure_curve_move(1, 0.4, 0.3);
        assert!(s.pressure_curve_can_delete(1) && !s.pressure_curve_can_delete(0));
        s.save().unwrap();
        let again = Session::new();
        again.set_settings_folder(dir.to_string_lossy().into_owned());
        let v = again.pressure_curve();
        assert_eq!(v.xs.len(), 3);
        assert!((v.xs[1] - 0.4).abs() < 1e-6 && (v.ys[1] - 0.3).abs() < 1e-6);
        assert!(again.pressure_curve_delete(1));
        assert!(!again.pressure_curve_delete(0));
        again.pressure_curve_press(0.5, 0.9, 0.04);
        again.pressure_curve_reset();
        assert_eq!(again.pressure_curve().xs.len(), 2);
        drop(again);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_slow_settings_write_never_holds_the_session_and_keeps_the_latest_slider_value() {
        use std::sync::{Arc, mpsc};
        use std::time::Duration;

        let s = Session::new();
        let (began, writing) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let (saved, values) = mpsc::channel();
        let mut first = true;
        // Only the first write is held back: changes made meanwhile must stay usable in memory,
        // and the later write must carry the final value rather than an older queued snapshot.
        let writer = crate::settings_writer::Writer::new(Duration::ZERO, move |settings: AppSettings| {
            if first {
                began.send(()).unwrap();
                wait.recv().unwrap();
                first = false;
            }
            saved.send(settings.prefs.number(Pref::TouchSensitivity)).is_ok()
        })
        .unwrap();
        s.with(|st| {
            st.settings_dir = Some(std::env::temp_dir());
            st.settings_writer = Some(Arc::new(writer));
        });
        let slider = SettingsControl::Pref { pref: Pref::TouchSensitivity };
        s.settings_slider(slider, 0.1);
        writing.recv_timeout(Duration::from_secs(5)).unwrap();
        s.settings_slider(slider, 0.5);
        s.settings_slider(slider, 0.9);
        let current = s.with(|st| st.prefs.number(Pref::TouchSensitivity));
        release.send(()).unwrap();
        s.save().unwrap();
        assert_eq!(current, 0.9);
        assert_eq!(values.recv().unwrap(), 0.1);
        assert_eq!(values.recv().unwrap(), 0.9);
        assert!(values.try_recv().is_err());
    }

    #[test]
    fn an_unchanged_snapshot_is_retried_after_the_settings_folder_becomes_writable() {
        let dir = std::env::temp_dir().join(format!("tooncraft-settings-retry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A file in place of the folder makes the first background write fail on every platform.
        std::fs::write(&dir, b"not a directory").unwrap();
        let s = Session::new();
        s.set_settings_folder(dir.to_string_lossy().into_owned());
        s.settings_toggle(SettingsControl::Pref { pref: Pref::FingerDrawing }, false);
        s.flush_settings();
        assert!(s.shared.state.lock().settings_writer.as_ref().unwrap().failed());
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        s.save().unwrap();
        assert!(!AppSettings::load(&dir).prefs.on(Pref::FingerDrawing));
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tool_the_colours_and_each_brushs_own_size_are_kept_between_runs() {
        use crate::editor::Tool;
        let dir = std::env::temp_dir().join(format!("tooncraft-editor-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_settings_folder(dir.to_string_lossy().into_owned());
        // each brush keeps its own size and strength
        s.open_brush_library();
        let first = s.brush_library().selected.unwrap();
        let other = if first == 0 { 1 } else { 0 };
        let default =
            s.with(|st| st.editor.library().get(st.editor.shown_collection(), other as usize).unwrap().default_size);
        s.set_brush_size(0.3);
        s.set_brush_strength(0.4);
        s.pick_brush(other);
        let t = s.tool_state();
        assert_eq!((t.size, t.strength), (default, 1.0));
        s.set_brush_size(0.7);
        s.pick_brush(first);
        let t = s.tool_state();
        assert_eq!((t.size, t.strength), (0.3, 0.4));
        // the colours, the snapping, the Resizing Filter, the eraser's size and the eraser in hand
        s.set_colour(0x336699);
        s.swap_colours();
        s.set_colour(0xff0000);
        s.with(|st| {
            st.editor.set_transform_snapping(false);
            st.editor.set_resizing_filter(tooncraft_engine::lift::ResizingFilter::Nearest);
        });
        s.tap_tool(Tool::Eraser);
        s.set_brush_size(0.2);
        // the sliders are kept as the app leaves the front (its save)
        s.save().unwrap();
        let again = Session::new();
        again.set_settings_folder(dir.to_string_lossy().into_owned());
        let t = again.tool_state();
        assert_eq!((t.tool, t.size, t.colour), (Tool::Eraser, 0.2, 0xff0000));
        assert_eq!(again.colour_state().secondary, 0x336699);
        assert!(again.with(|st| !st.editor.transform_snapping() && st.editor.resizing_filter().nearest()));
        again.tap_tool(Tool::Brush);
        let t = again.tool_state();
        assert_eq!((t.size, t.strength), (0.3, 0.4));
        again.open_brush_library();
        again.pick_brush(other);
        assert_eq!(again.tool_state().size, 0.7);
        drop(again);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_librarys_tab_and_order_and_the_brush_editors_tab_are_kept_between_runs() {
        use crate::brush_editor::EditorTab;
        use crate::editor::LibraryTab;
        use crate::library::SortOrder;
        let dir = std::env::temp_dir().join(format!("tooncraft-remembered-tabs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::new();
        s.set_settings_folder(dir.to_string_lossy().into_owned());
        // the defaults: Animation Clips by last modified; the brush editor on Stroke
        s.open_clip_library();
        let v = s.clip_library();
        assert_eq!((v.tab, v.sort), (LibraryTab::AnimationClips, SortOrder::LastModified));
        s.set_library_tab(LibraryTab::AudioClips);
        s.set_library_sort(SortOrder::Name);
        assert!(s.open_brush_editor());
        assert_eq!(s.brush_editor().unwrap().tab, EditorTab::Stroke);
        s.select_editor_tab(EditorTab::Grain);
        s.close_brush_editor(false);
        // opened again in the same run: on Grain
        assert!(s.open_brush_editor());
        assert_eq!(s.brush_editor().unwrap().tab, EditorTab::Grain);
        s.close_brush_editor(false);
        // queued as each was picked; the lifecycle save drains the final snapshot
        s.save().unwrap();
        let again = Session::new();
        again.set_settings_folder(dir.to_string_lossy().into_owned());
        again.open_clip_library();
        let v = again.clip_library();
        assert_eq!((v.tab, v.sort), (LibraryTab::AudioClips, SortOrder::Name));
        assert!(again.open_brush_editor());
        assert_eq!(again.brush_editor().unwrap().tab, EditorTab::Grain);
        // a brush without that tab opens on Stroke, the tab kept for the next that has it
        again.with(|st| st.editor.edit_brush(|b| b.working.mode = tooncraft_engine::brush::BrushMode::VectorStroke));
        again.close_brush_editor(true);
        assert!(again.open_brush_editor());
        assert_eq!(again.brush_editor().unwrap().tab, EditorTab::Stroke);
        assert_eq!(again.with(|st| st.editor.brush_editor_tab()), EditorTab::Grain);
        // a file from before these were kept, or a tab out of range, reads as the defaults
        let old = crate::settings::AppSettings::from_json(&serde_json::json!({"v": 1, "brushEditorTab": 99}));
        assert_eq!(
            (old.library_tab, old.library_sort, old.brush_tab),
            (LibraryTab::AnimationClips, SortOrder::LastModified, 10)
        );
        drop(again);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_theme_row_switches_the_colours_at_once_and_is_kept() {
        let dir = std::env::temp_dir().join(format!("tooncraft-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Session::with_canvas(200, 100, 12);
        s.set_settings_folder(dir.to_string_lossy().into_owned());
        assert!(!s.light_theme());
        assert_eq!(s.theme(), crate::chrome::DARK);
        let r = s.revision();
        s.settings_segment(SettingsControl::Pref { pref: Pref::Theme }, 1);
        // at once: the colours, the canvas's surround (drawn again) and the page's row
        assert!(s.light_theme());
        assert_eq!(s.theme(), crate::chrome::LIGHT);
        assert_eq!(s.edit(|e| e.surround()), 0xB4B4B4);
        assert_ne!(s.revision(), r);
        let page = s.settings_page(SettingsTab::Appearance);
        let theme = row(&page, SettingsControl::Pref { pref: Pref::Theme });
        assert!(matches!(&theme.kind, SettingsKind::Segments { chosen: 1, .. }), "{:?}", theme.kind);
        // kept for the next run
        s.save().unwrap();
        let again = Session::new();
        again.set_settings_folder(dir.to_string_lossy().into_owned());
        assert!(again.light_theme());
        assert_eq!(again.edit(|e| e.surround()), 0xB4B4B4);
        again.settings_segment(SettingsControl::Pref { pref: Pref::Theme }, 0);
        assert_eq!((again.theme(), again.edit(|e| e.surround())), (crate::chrome::DARK, 0x141414));
        drop(again);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn info_shows_sizes_and_a_session_not_from_a_file_cannot_back_up() {
        // in the memory format: bytes under 1024, then KB, MB and GB of 1024 with two decimals at most
        assert_eq!(byte_text(0), "0 bytes");
        assert_eq!(byte_text(1), "1 bytes");
        assert_eq!(byte_text(1023), "1023 bytes");
        assert_eq!(byte_text(1024), "1 KB");
        assert_eq!(byte_text(114_688), "112 KB");
        assert_eq!(byte_text(1536), "1.5 KB");
        assert_eq!(byte_text(1_234_567), "1.18 MB");
        assert_eq!(byte_text(3 << 30), "3 GB");
        assert_eq!(byte_text(u64::MAX), "17179869184 GB");
        let s = Session::new();
        let button = SettingsControl::Button { button: SettingsButton::BackupNow };
        // pressed, it works off the interface's thread under a sheet, then tells how it ended
        let SettingsOutcome::Working { title, button: work } = s.settings_button(button) else { panic!("no sheet") };
        assert_eq!((title.as_str(), work), (crate::backup::BACKING_UP, SettingsButton::BackupNow));
        let SettingsOutcome::Notice { title, seconds, .. } = s.settings_work(work) else { panic!("no notice") };
        assert_eq!((title.as_str(), seconds), (crate::backup::NOT_BACKED_UP, 1.0));
    }

    #[test]
    fn backup_now_backs_a_project_up_off_the_interfaces_thread() {
        let root = std::env::temp_dir().join(format!("tooncraft-backup-now-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let settings = root.join("Settings");
        std::fs::create_dir_all(&settings).unwrap();
        let s = Session::new();
        s.set_settings_folder(settings.to_string_lossy().into_owned());
        let file = root.join("Big.tsproj");
        s.save_project(file.to_string_lossy().into_owned()).unwrap();
        s.open_project(file.to_string_lossy().into_owned()).unwrap();
        let button = SettingsControl::Button { button: SettingsButton::BackupNow };
        // the press itself writes nothing
        let SettingsOutcome::Working { button: work, .. } = s.settings_button(button) else { panic!("no sheet") };
        assert!(!root.join("Backup").exists());
        // the work (on another thread, as the interfaces run it) saves and copies it
        let done = std::thread::scope(|t| t.spawn(|| s.settings_work(work)).join().unwrap());
        let SettingsOutcome::Notice { title, .. } = done else { panic!("no notice") };
        assert_eq!(title, crate::backup::BACKED_UP);
        let folder = std::fs::read_dir(root.join("Backup")).unwrap().next().unwrap().unwrap().path();
        let copy = std::fs::read(folder.join("Backup 1.tsproj")).unwrap();
        assert_eq!(copy, std::fs::read(&file).unwrap());
        // nothing left beside it
        assert!(
            std::fs::read_dir(&folder).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".saving"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn clean_up_writes_the_project_again_without_what_nothing_names_and_tells_the_room_made() {
        let root = std::env::temp_dir().join(format!("tooncraft-cleanup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // a project file holding a picture and a movie nothing names any more (64 KB each)
        let s = Session::with_canvas(64, 48, 12);
        let mut bytes = s.project_file().unwrap();
        {
            let zip = tooncraft_engine::projfile::ZipReader::new(&bytes).unwrap();
            let names: Vec<String> = zip.names().map(str::to_owned).collect();
            let folder = names.iter().find_map(|n| n.split('/').next()).unwrap().to_owned();
            let mut out = tooncraft_engine::projfile::ZipWriter::new(0);
            for n in &names {
                match n.strip_suffix('/') {
                    Some(dir) => out.folder(dir),
                    None => out.file(n, &zip.read(n).unwrap()),
                }
            }
            let noise: Vec<u8> = (0..65_536u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
            out.file(&format!("{folder}/Textures/LEFT-OVER"), &noise);
            out.file(&format!("{folder}/Videos/GONE.mov"), &noise);
            bytes = out.finish();
        }
        let path = root.join("Clean.tsproj");
        std::fs::write(&path, &bytes).unwrap();
        let s = Session::new();
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        let storage = SettingsControl::Info { value: InfoValue::StorageUsage };
        let before = on_disk(&path);
        assert!(s.settings_measure());
        assert_eq!(
            row(&s.settings_page(SettingsTab::Info), storage).kind,
            SettingsKind::Value { text: byte_text(before) }
        );
        // the button asks for the sheet, the work tells the room made
        let button = SettingsControl::Button { button: SettingsButton::CleanUpStorage };
        assert_eq!(
            s.settings_button(button),
            SettingsOutcome::CleanUp { title: "Cleaning Up".into(), message: CLEANING_UP_MESSAGE.into() }
        );
        let SettingsOutcome::Notice { title, message, seconds } = s.clean_up_storage() else { panic!("no notice") };
        let after = on_disk(&path);
        assert!(before - after >= 120 * 1024, "{before} → {after}");
        assert_eq!((title.as_str(), seconds), ("Project Cleanup", 2.0));
        assert_eq!(message, cleaned_up(before - after));
        assert!(message.ends_with(" KB of room made"), "{message}");
        // the page shows the new size; the file opens; a later save doesn't bring them back
        assert_eq!(
            row(&s.settings_page(SettingsTab::Info), storage).kind,
            SettingsKind::Value { text: byte_text(after) }
        );
        s.add_drawing();
        assert!(s.save().unwrap());
        assert!(on_disk(&path) < before - 64 * 1024);
        let again = s.clean_up_storage();
        assert_eq!(again, SettingsOutcome::Notice { title, message: cleaned_up(0), seconds });
        // not kept in a file: nothing to clean
        let fresh = Session::with_canvas(8, 8, 12);
        assert_eq!(
            fresh.clean_up_storage(),
            SettingsOutcome::Notice { title: CLEANED_UP.into(), message: cleaned_up(0), seconds }
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Info's Frames Per Second reads the clip's rate (#65): it no longer builds the whole
    /// timeline (every row's cells and their thumbnails' versions) for one number.
    #[test]
    fn info_reads_the_frames_per_second_without_building_the_timeline() {
        use std::time::{Duration, Instant};
        let s = Session::with_canvas(64, 64, 12);
        s.with(|st| {
            let p = &mut st.editor.project;
            let mut rows = Vec::new();
            for r in 0..60 {
                let mut row = p.new_animation_layer(&format!("Row {r}"));
                row.drawings = (0..60).map(|k| p.new_drawing(1 + 2 * k, 2)).collect();
                rows.push(row);
            }
            p.scenes[0].layers = rows;
        });
        let page = s.settings_page(SettingsTab::Info);
        assert_eq!(
            row(&page, SettingsControl::Info { value: InfoValue::Fps }).kind,
            SettingsKind::Value { text: "12".into() }
        );
        let timed = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..20 {
                f();
            }
            t.elapsed()
        };
        let read = timed(&|| assert_eq!(s.with(|st| st.info_text(InfoValue::Fps)), "12"));
        let built = timed(&|| assert_eq!(s.edit(|e| e.timeline()).fps, 12));
        eprintln!(
            "Frames Per Second 20 times: {read:?}; the timeline built 20 times (as it was read before): {built:?}"
        );
        assert!(read < Duration::from_millis(5) && read * 10 < built, "{read:?} against {built:?}");
    }

    /// Info's Storage Usage and Cache Usage are read from the disk with the session let go of
    /// (#66): the page, built with it held, shows them as last measured and never reads the
    /// disk; measuring them (off the interface's thread) holds no one else up.
    #[test]
    fn info_reads_the_disk_with_the_session_let_go_of() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = std::env::temp_dir().join(format!("tooncraft-info-sizes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("Sizes.tsproj");
        let p = tooncraft_engine::project::Project::new("Sizes", 16, 16, 12);
        let bytes = tooncraft_engine::projfile::write(&p, &Default::default(), 0).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let s = Session::new();
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        let storage = SettingsControl::Info { value: InfoValue::StorageUsage };
        let shown = |s: &Session| row(&s.settings_page(SettingsTab::Info), storage).kind.clone();
        assert_eq!(shown(&s), SettingsKind::Value { text: String::new() });
        let read = AtomicUsize::new(0);
        assert!(s.measure_info_with(|f| {
            assert!(s.shared.state.try_lock().is_some(), "the session was held while {f:?} was read");
            read.fetch_add(1, Ordering::SeqCst);
            on_disk(f)
        }));
        assert_eq!(read.load(Ordering::SeqCst), 1);
        let first = on_disk(&path);
        assert_eq!(shown(&s), SettingsKind::Value { text: byte_text(first) });
        // the file grows: the page shows what was measured until it is measured again
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(&[7u8; 64 * 1024]).unwrap();
        }
        assert_eq!(shown(&s), SettingsKind::Value { text: byte_text(first) });
        assert!(s.settings_measure());
        assert!(on_disk(&path) >= first + 64 * 1024);
        assert_eq!(shown(&s), SettingsKind::Value { text: byte_text(on_disk(&path)) });
        assert!(!s.settings_measure(), "nothing changed since");
        // another project opened: what was measured was the one before's
        let other = root.join("Other.tsproj");
        std::fs::write(&other, &bytes).unwrap();
        s.open_project(other.to_string_lossy().into_owned()).unwrap();
        assert_eq!(shown(&s), SettingsKind::Value { text: String::new() });
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn info_counts_the_projects_clips_and_takes_up_the_crop_tool() {
        let s = Session::with_canvas(32, 32, 12);
        let page = s.settings_page(SettingsTab::Info);
        for v in [InfoValue::AnimationClips, InfoValue::VideoClips, InfoValue::AudioClips] {
            assert_eq!(row(&page, SettingsControl::Info { value: v }).kind, SettingsKind::Value { text: "0".into() });
        }
        // the sizes shown once measured (off the interface's thread)
        let cache = SettingsControl::Info { value: InfoValue::CacheUsage };
        assert_eq!(row(&page, cache).kind, SettingsKind::Value { text: String::new() });
        assert!(s.settings_measure());
        let page = s.settings_page(SettingsTab::Info);
        assert_eq!(row(&page, cache).kind, SettingsKind::Value { text: "0 bytes".into() });
        // Clear Cache deletes under a sheet, off the interface's thread (#66)
        assert_eq!(
            s.settings_button(SettingsControl::Button { button: SettingsButton::ClearCache }),
            SettingsOutcome::Working { title: "Clearing Cache".into(), button: SettingsButton::ClearCache }
        );
        assert_eq!(s.settings_work(SettingsButton::ClearCache), SettingsOutcome::Nothing);
        assert_eq!(s.settings_button(SettingsControl::Button { button: SettingsButton::Crop }), SettingsOutcome::Close);
        assert!(s.cropping());
        assert_eq!(s.crop_cards().len(), 2);
    }

    #[test]
    fn remove_partial_vector_overlaps_asks_then_cuts_every_outline_where_they_meet_and_clears_undo() {
        use tooncraft_engine::colour::Rgba;
        use tooncraft_engine::geom::Vec2;
        use tooncraft_engine::vector::path::Subpath;
        use tooncraft_engine::vector::{Paint, VectorArt, VectorShape};
        let s = Session::with_canvas(32, 32, 12);
        let square = |x: f32, y: f32| VectorShape {
            subpaths: vec![Subpath::polygon(&[
                Vec2::new(x, y),
                Vec2::new(x + 10.0, y),
                Vec2::new(x + 10.0, y + 10.0),
                Vec2::new(x, y + 10.0),
            ])],
            fill: Paint::Colour(Rgba::new(0.0, 0.5, 1.0, 1.0)),
            ..VectorShape::default()
        };
        s.add_drawing();
        s.edit(|e| {
            let mut v = e.project.new_vector_layer("V");
            v.vector = Some(VectorArt { shapes: vec![square(0.0, 0.0), square(5.0, 5.0)].into() });
            v.redraw();
            if let Some(d) = e.current_drawing_mut() {
                d.layers.insert(0, v);
            }
        });
        assert!(s.edit(|e| e.can_undo()));
        let points = |s: &Session| {
            s.edit(|e| {
                let scene = &e.project.scenes[0];
                let d = scene.layers.iter().flat_map(|r| &r.drawings).find(|d| d.layers.iter().any(|l| l.is_vector()));
                let l = d.unwrap().layers.iter().find(|l| l.is_vector()).unwrap();
                l.vector.as_ref().unwrap().shapes.iter().map(|sh| sh.subpaths[0].points.len()).collect::<Vec<_>>()
            })
        };
        let button = SettingsControl::Button { button: SettingsButton::RemoveVectorOverlaps };
        let SettingsOutcome::Confirm { title, confirm, destructive, button: asked, .. } = s.settings_button(button)
        else {
            panic!("no alert first")
        };
        assert_eq!((title.as_str(), confirm.as_str(), destructive), (REMOVE_OVERLAPS_TITLE, "Yes", true));
        assert_eq!(points(&s), vec![4, 4], "asking changes nothing");
        let SettingsOutcome::Working { title, button: work } = s.settings_confirmed(asked) else { panic!("no sheet") };
        assert_eq!(title, "Removing Partial Vector Overlaps");
        let SettingsOutcome::Notice { title, message, seconds } = s.settings_work(work) else { panic!("no notice") };
        assert_eq!((title.as_str(), message.as_str(), seconds), ("Removed Partial Vector Overlaps", "", 1.2));
        assert_eq!(points(&s), vec![6, 6]);
        assert!(!s.edit(|e| e.can_undo()), "a fresh undo history, as a project opened again");
        // other buttons have nothing to confirm
        assert_eq!(s.settings_confirmed(SettingsButton::Reset), SettingsOutcome::Nothing);
    }

    #[test]
    fn convert_vector_groups_tells_how_many_became_vector_layers() {
        let s = Session::with_canvas(32, 32, 12);
        let button = SettingsControl::Button { button: SettingsButton::ConvertVectorGroups };
        let SettingsOutcome::Alert { message, .. } = s.settings_button(button) else { panic!("no alert") };
        assert_eq!(message, "No vector group could become a vector layer.");
        assert_eq!(converted_groups(1), "1 vector group became a vector layer.");
        assert_eq!(converted_groups(3), "3 vector groups became vector layers.");
    }

    #[test]
    fn the_thumbnail_shows_the_frame_set_in_info_and_is_kept_in_the_file() {
        let s = Session::with_canvas(32, 32, 12);
        let frame = SettingsControl::Info { value: InfoValue::ThumbnailFrame };
        assert_eq!(row(&s.settings_page(SettingsTab::Info), frame).kind, SettingsKind::Value { text: "1".into() });
        s.add_drawing();
        s.add_drawing();
        s.settings_button(SettingsControl::Button { button: SettingsButton::SetThumbnailFrame });
        assert_eq!(row(&s.settings_page(SettingsTab::Info), frame).kind, SettingsKind::Value { text: "3".into() });
        // one undo step
        assert!(s.undo());
        assert_eq!(row(&s.settings_page(SettingsTab::Info), frame).kind, SettingsKind::Value { text: "1".into() });
        assert!(s.redo());
        let bytes = s.project_file().unwrap();
        let again = Session::new();
        again.open_project_file(bytes).unwrap();
        assert_eq!(row(&again.settings_page(SettingsTab::Info), frame).kind, SettingsKind::Value { text: "3".into() });
        // changed in a project read from a file, its record follows
        again.go_to_frame(2);
        again.settings_button(SettingsControl::Button { button: SettingsButton::SetThumbnailFrame });
        let third = Session::new();
        third.open_project_file(again.project_file().unwrap()).unwrap();
        assert_eq!(row(&third.settings_page(SettingsTab::Info), frame).kind, SettingsKind::Value { text: "2".into() });
    }

    #[test]
    fn renaming_the_project_in_info_moves_its_file() {
        let root = std::env::temp_dir().join(format!("tooncraft-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let s = Session::with_canvas(32, 32, 12);
        let path = root.join("Old.tsproj");
        s.save_project(path.to_string_lossy().into_owned()).unwrap();
        s.open_project(path.to_string_lossy().into_owned()).unwrap();
        s.settings_text(SettingsControl::Info { value: InfoValue::Name }, "Bouncing Ball".into());
        assert_eq!(s.project_name(), "Bouncing Ball");
        let moved = root.join("Bouncing Ball.tsproj");
        assert_eq!(s.project_path(), Some(moved.to_string_lossy().into_owned()));
        assert!(moved.is_file() && !path.exists());
        let info = s.settings_page(SettingsTab::Info);
        assert_eq!(
            row(&info, SettingsControl::Info { value: InfoValue::Name }).kind,
            SettingsKind::Field { text: "Bouncing Ball".into(), number: false }
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
