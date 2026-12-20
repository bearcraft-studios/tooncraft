//! The app's settings, as the Settings sheet lists them, with their defaults and ranges, kept
//! between runs in a settings file: the preferences of every tab, the fill tool's settings, the
//! keyboard shortcuts and the pen's pressure curve.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::effects::mesh;
use tooncraft_engine::fill::{FillBlend, FillSettings, VectorFillMode};

use crate::keys::Keymap;

/// The settings file's name in its folder.
pub const FILE: &str = "settings.json";

/// The version written.
const VERSION: i64 = 1;

/// How a slider's value shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// 0..1 as a whole percentage.
    Percent,
    /// A whole number.
    Whole,
    /// Seconds, up to two decimals.
    Seconds,
}

/// A preference's control, with its default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Toggle(bool),
    /// Side by side choices (their labels) and the one chosen.
    Segments(&'static [&'static str], u32),
    /// A row that pushes its list.
    Choice(&'static [&'static str], u32),
    Slider {
        min: f32,
        max: f32,
        default: f32,
        format: Format,
    },
    /// A whole number typed into the row.
    Number {
        min: u32,
        max: u32,
        default: u32,
    },
    /// A colour well, `0xRRGGBB`.
    Colour(u32),
}

macro_rules! prefs {
    ($($(#[$doc:meta])* $name:ident = $key:literal, $label:literal, $kind:expr;)*) => {
        /// A preference of the Settings sheet.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
        pub enum Pref {
            $($(#[$doc])* $name),*
        }

        impl Pref {
            pub const ALL: &'static [Pref] = &[$(Pref::$name),*];

            /// Its key in the settings file.
            pub fn key(self) -> &'static str {
                match self {
                    $(Pref::$name => $key),*
                }
            }

            /// Its row's label.
            pub fn label(self) -> &'static str {
                match self {
                    $(Pref::$name => $label),*
                }
            }

            pub fn kind(self) -> Kind {
                match self {
                    $(Pref::$name => $kind),*
                }
            }
        }
    };
}

const QUICK_DELETE: &[&str] = &["Delete Drawing Layer", "Delete Animation Layer"];
const STEP_BY: &[&str] = &["Frames", "Drawings"];
const VECTOR_WORKFLOW: &[&str] = &["Vector Layer", "Vector Group"];
const NEW_DRAWING_START: &[&str] = &["First Frame", "Current Frame"];
const KEYFRAMES_FOR: &[&str] = &["The Selected Layer", "All Layers"];
const UMBRELLA: &[&str] = &["Automatic", "Always Visible"];
const MERGE: &[&str] = &["Separate", "Separate if Animated", "Always Rasterize"];
const QUALITY: &[&str] = &["Low", "Medium", "High", "Ultra"];

/// Ultra effect quality is offered only on a device with more memory than this (bytes).
pub const ULTRA_MEMORY: u64 = 3_500_000_000;

/// The effect qualities a device of `total` bytes of memory offers (none known: all of them):
/// Low, Medium and High always, Ultra only past [`ULTRA_MEMORY`].
pub fn effect_qualities(total: Option<u64>) -> &'static [&'static str] {
    if total.is_none_or(|t| t > ULTRA_MEMORY) { QUALITY } else { QUALITY.get(..3).unwrap_or(QUALITY) }
}

/// The items choice `p` offers here (Effect Render Quality's as [`effect_qualities`] says for this
/// device's memory), and the one chosen among them (one past the end held to the last).
pub fn choice_items(p: Pref, items: &'static [&'static str], chosen: u32) -> (&'static [&'static str], u32) {
    let items = if p == Pref::EffectQuality { effect_qualities(crate::editor::memory_total()) } else { items };
    (items, chosen.min(items.len().saturating_sub(1) as u32))
}
const PSD_MODE: &[&str] = &["Separate Layers", "Single Image"];
const PSD_LIMIT: &[&str] = &["Downscale", "Clip"];
const THEME: &[&str] = &["Dark", "Light"];
const TEXT_DRAG: &[&str] = &["Move Text Layer", "Create Selection"];
const DECODING_MEMORY: &[&str] = &["Low", "Medium", "High"];
/// The interface's size: Automatic, then [`crate::interface_size::SIZES`].
const INTERFACE_SIZE: &[&str] = &["Automatic", "75%", "90%", "100%", "110%", "125%", "150%", "175%", "200%"];
/// What the pen's side button does (in [`crate::editor::PenButtonAction`]'s order).
const PEN_BUTTON: &[&str] =
    &["Switch to the Eraser and Back", "Switch to the Tool Used Before", "Show the Color Picker", "Do Nothing"];

/// The bones' colours (Tools and Appearance).
pub const BONE_COLOUR: u32 = 0xE3BA29;
pub const SELECTED_BONE_COLOUR: u32 = 0x4D9DBF;

const fn percent(default: f32) -> Kind {
    Kind::Slider { min: 0.0, max: 1.0, default, format: Format::Percent }
}

const fn seconds(min: f32, max: f32, default: f32) -> Kind {
    Kind::Slider { min, max, default, format: Format::Seconds }
}

prefs! {
    // General
    FlipCanvasX = "flipCanvasX", "Flip Canvas Horizontally", Kind::Toggle(false);
    FlipCanvasY = "flipCanvasY", "Flip Canvas Vertically", Kind::Toggle(false);
    ScrubbingAudio = "scrubbingAudio", "Play Audio While Scrubbing the Timeline", Kind::Toggle(true);
    QuickDelete = "quickDelete", "Quick Layer Delete Button", Kind::Segments(QUICK_DELETE, 0);
    FollowCamera = "followCamera", "Follow the Camera Layer During Playback", Kind::Toggle(true);
    ResetFrameOnPause = "resetFrameOnPause", "Reset the Frame After Pausing Playback", Kind::Toggle(false);
    /// The timeline's previous and next buttons step by frames or by drawings.
    StepButtons = "stepButtons", "Forward / Backward Buttons Should Move Between", Kind::Segments(STEP_BY, 0);
    VectorWorkflow = "vectorWorkflow", "Vector Workflow Preference", Kind::Segments(VECTOR_WORKFLOW, 0);
    DrawingLength = "drawingLength", "Default Drawing Length (in Frames)", Kind::Number { min: 1, max: 999, default: 1 };
    NewDrawingStart = "newDrawingStart", "Start Frame of New Drawings", Kind::Segments(NEW_DRAWING_START, 1);
    SplitDrawings = "splitDrawings", "Split Existing Drawings When Adding New Drawings", Kind::Toggle(true);
    KeyframesFor = "keyframesFor", "Show Keyframes for", Kind::Segments(KEYFRAMES_FOR, 0);
    UmbrellaRow = "umbrellaRow", "Umbrella Row Visibility", Kind::Segments(UMBRELLA, 0);
    OnlyKeyframed = "onlyKeyframedProperties", "Only Show Properties with Keyframes", Kind::Toggle(false);
    OnlySelectedEffect = "onlySelectedEffect", "Only Show Properties of the Selected Effect", Kind::Toggle(false);
    AutoKeyframes = "autoKeyframes", "Automatically Add Keyframes", Kind::Toggle(true);
    FirstFrameKeyframe = "firstFrameKeyframe", "Always Add a Keyframe on the First Frame", Kind::Toggle(true);
    MergeBehaviour = "mergeBehaviour", "Drawing Layer Merge Behaviour", Kind::Segments(MERGE, 1);
    MergeAfterPaste = "mergeAfterPaste", "Merge Down Pixel and Vector Layers After Pasting", Kind::Toggle(false);
    /// The easing popover's custom curve's Allow Overshoot (on no page of the sheet).
    EasingOvershoot = "easingOvershoot", "Allow Overshoot", Kind::Toggle(false);
    EffectQuality = "effectQuality", "Effect Render Quality", Kind::Choice(QUALITY, 2);
    // Tools
    PivotEditing = "pivotEditing", "Layer Pivot Editing Enabled", Kind::Toggle(false);
    TemporaryPivots = "temporaryPivots", "Temporary Pivots Enabled", Kind::Toggle(false);
    MotionPath = "motionPath", "Show Motion Path", Kind::Toggle(true);
    QuickSelection = "quickSelection", "Quick Selection with Second Button Tap", Kind::Toggle(true);
    PixelEditSwitching = "pixelEditSwitching", "Automatic Pixel Edit Mode Switching", Kind::Toggle(true);
    ManualClose = "manualCloseSelections", "Manually Close Selections", Kind::Toggle(true);
    CursorBrush = "cursorBrush", "Cursor Enabled (Brush Tool)", Kind::Toggle(false);
    CursorEraser = "cursorEraser", "Cursor Enabled (Eraser Tool)", Kind::Toggle(false);
    CursorSmudge = "cursorSmudge", "Cursor Enabled (Smudge Tool)", Kind::Toggle(false);
    HoverPreview = "hoverPreview", "Cursor Hover Preview", Kind::Toggle(false);
    OnlyErasePaths = "onlyEraseSelectedPaths", "Only Erase Selected Path Layers", Kind::Toggle(false);
    OnlySmudgePaths = "onlySmudgeSelectedPaths", "Only Smudge Selected Path Layers", Kind::Toggle(false);
    MergeVectorStrokes = "mergeVectorStrokes", "Merge Vector Brush Strokes If Possible", Kind::Toggle(true);
    MinSmoothing = "minSmoothing", "Minimum Smoothing", percent(0.0);
    OverrideSmoothing = "overrideSmoothing", "Override Smoothing Settings", Kind::Toggle(false);
    /// While Override Smoothing Settings is on, these stand for every brush's own three.
    SmoothingShowGap = "smoothingShowGap", "Show Smoothing Gap", Kind::Toggle(false);
    SmoothingCatchUp = "smoothingCatchUp", "Catch Up When Stroke Ends", Kind::Toggle(true);
    SmoothingAdjust = "smoothingAdjustWithSpeed", "Adjust With Speed", Kind::Toggle(true);
    FreehandSubpaths = "freehandSubpaths", "Add Subpaths in Freehand Mode", Kind::Toggle(false);
    CreateVectorGroups = "createVectorGroups", "Create Vector Groups", Kind::Toggle(false);
    ClosestBone = "closestBone", "Select the Closest Bone When Dragging", Kind::Toggle(true);
    BoneColour = "boneColour", "Color", Kind::Colour(BONE_COLOUR);
    SelectedBoneColour = "selectedBoneColour", "Selected Color", Kind::Colour(SELECTED_BONE_COLOUR);
    // Import
    ImagesAsSymbols = "imagesAsSymbols", "Import Images as Symbols", Kind::Toggle(true);
    ImagesIntoDrawing = "imagesIntoDrawing", "Insert Images Into Existing Drawing", Kind::Toggle(false);
    PsdMode = "psdMode", "Import Mode", Kind::Segments(PSD_MODE, 0);
    PsdLimit = "psdLimit", "Resolution Limit Handling", Kind::Segments(PSD_LIMIT, 0);
    PsdLocked = "psdLocked", "Import Layer Locked States", Kind::Toggle(false);
    PsdTextAsPixels = "psdTextAsPixels", "Import Text as Pixel Layer", Kind::Toggle(false);
    /// How many movies are decoded at once and how many of their pictures are kept (see
    /// [`crate::video::decoding_memory`]).
    VideoMemory = "videoDecodingMemory", "Video Decoding Memory Usage", Kind::Segments(DECODING_MEMORY, 1);
    // Appearance
    Theme = "theme", "Theme", Kind::Segments(THEME, 0);
    LeftHanded = "leftHanded", "Left Handed", Kind::Toggle(false);
    BackgroundGrid = "backgroundGrid", "Show a Background Grid", Kind::Toggle(false);
    SymbolContext = "symbolContext", "Show Symbol Context in Editor Background", Kind::Toggle(true);
    SymbolContextOpacity = "symbolContextOpacity", "Symbol Context Opacity", percent(0.5);
    CheckerThumbnails = "checkerThumbnails", "Checker Pattern in Thumbnails", Kind::Toggle(true);
    SelectionMask = "selectionMaskVisibility", "Selection Mask Visibility", percent(1.0);
    /// How big the interface is drawn (the app's own setting, for screens of every size; see
    /// [`crate::interface_size`]).
    InterfaceSize = "interfaceSize", "Interface Size", Kind::Choice(INTERFACE_SIZE, 0);
    // Gestures
    FingerDrawing = "fingerDrawing", "Finger Drawing", Kind::Toggle(true);
    RotateWithFingers = "rotateWithFingers", "Rotate the Canvas With Two Fingers", Kind::Toggle(true);
    PinchToRefocus = "pinchToRefocus", "Pinch Quickly to Refocus the Canvas", Kind::Toggle(true);
    DoubleTapSelect = "doubleTapSelect", "Double Tap and Drag to Select Multiple Drawings", Kind::Toggle(true);
    SelectOnCanvas = "selectLayersOnCanvas", "Select Layers on the Canvas", Kind::Toggle(true);
    TouchSensitivity = "touchSensitivity", "Touch Detection Sensitivity", percent(1.0);
    TwoFingerUndo = "twoFingerUndo", "Two Finger Tap to Undo", Kind::Toggle(true);
    ThreeFingerRedo = "threeFingerRedo", "Three Finger Tap to Redo", Kind::Toggle(true);
    PipetteFinger = "pipetteFinger", "Long Press for Pipette (With Finger)", Kind::Toggle(true);
    PipettePencil = "pipettePencil", "Long Press for Pipette (With Pencil)", Kind::Toggle(false);
    PipetteInFill = "pipetteInFill", "Long Press for Pipette Enabled in the Fill Tool", Kind::Toggle(false);
    ShapeAssist = "shapeAssist", "Hold After Drawing a Stroke to Turn It Into a Shape", Kind::Toggle(true);
    ShapeAssistDelay = "shapeAssistDelay", "Delay", seconds(0.1, 1.5, 0.6);
    KeyframeHold = "keyframeHoldDelay", "Drag and Drop Hold Delay", seconds(0.0, 0.5, 0.3);
    PageFlip = "pageFlip", "Three Finger Swipe (Up / Down) to Flick Through Frames", Kind::Toggle(true);
    PageFlipFrames = "pageFlipFrames", "Number of Frames Before and After to Flip Through",
        Kind::Slider { min: 1.0, max: 50.0, default: 10.0, format: Format::Whole };
    PageFlipSensitivity = "pageFlipSensitivity", "Swipe Sensitivity", percent(0.5);
    PageFlipInvert = "pageFlipInvert", "Invert Swipe Direction", Kind::Toggle(false);
    PageFlipReset = "pageFlipReset", "Reset to Original Frame After Swipe", Kind::Toggle(true);
    PageFlipDrawings = "pageFlipDrawings", "Flip Through Drawings Instead Of Frames", Kind::Toggle(false);
    TextDrag = "textDrag", "Drag in Text Tool", Kind::Segments(TEXT_DRAG, 0);
    /// The pen's side button, standing in for a double tap on the pen (the app's own setting: the
    /// system has none for it).
    PenButton = "penButton", "Pen Button", Kind::Choice(PEN_BUTTON, 0);
    // Backup
    BackupReminders = "backupReminders", "Backup Reminders Enabled", Kind::Toggle(true);
    BackupInterval = "backupInterval", "Reminder Interval in Minutes", Kind::Number { min: 1, max: 1440, default: 20 };
    BackupsKept = "backupsKept", "Number of Backups to Keep", Kind::Number { min: 1, max: 100, default: 2 };
}

impl Kind {
    fn default_value(self) -> f64 {
        match self {
            Kind::Toggle(on) => f64::from(u8::from(on)),
            Kind::Segments(_, i) | Kind::Choice(_, i) => f64::from(i),
            Kind::Slider { default, format, .. } => match format {
                Format::Whole => f64::from(default).round(),
                Format::Percent | Format::Seconds => (f64::from(default) * 100.0).round() / 100.0,
            },
            Kind::Number { default, .. } => f64::from(default),
            Kind::Colour(c) => f64::from(c),
        }
    }

    /// `v` made a value this control can hold, or None if it can't be read.
    fn checked(self, v: f64) -> Option<f64> {
        if !v.is_finite() {
            return None;
        }
        Some(match self {
            Kind::Toggle(_) => f64::from(u8::from(v != 0.0)),
            Kind::Segments(items, _) | Kind::Choice(items, _) => {
                let i = v.round();
                if i < 0.0 || i >= items.len() as f64 {
                    return None;
                }
                i
            }
            Kind::Slider { min, max, format, .. } => {
                let v = v.clamp(f64::from(min), f64::from(max));
                match format {
                    Format::Whole => v.round(),
                    Format::Percent | Format::Seconds => (v * 100.0).round() / 100.0,
                }
            }
            Kind::Number { min, max, .. } => v.round().clamp(f64::from(min), f64::from(max)),
            Kind::Colour(_) => v.round().clamp(0.0, f64::from(0xFF_FFFFu32)),
        })
    }
}

/// Every preference's value: a toggle 0 or 1, a choice its index, a slider or number its value, a
/// colour `0xRRGGBB`.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    values: Vec<f64>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { values: Pref::ALL.iter().map(|p| p.kind().default_value()).collect() }
    }
}

impl Prefs {
    pub fn get(&self, p: Pref) -> f64 {
        self.values.get(p as usize).copied().unwrap_or_else(|| p.kind().default_value())
    }

    pub fn on(&self, p: Pref) -> bool {
        self.get(p) != 0.0
    }

    pub fn index(&self, p: Pref) -> u32 {
        self.get(p).max(0.0) as u32
    }

    pub fn number(&self, p: Pref) -> f32 {
        self.get(p) as f32
    }

    /// Sets `p` to `v` as its control holds it; true when it changed.
    pub fn set(&mut self, p: Pref, v: f64) -> bool {
        let Some(v) = p.kind().checked(v) else { return false };
        match self.values.get_mut(p as usize) {
            Some(slot) if *slot != v => {
                *slot = v;
                true
            }
            _ => false,
        }
    }

    /// Back to its default; true when it changed.
    pub fn reset(&mut self, p: Pref) -> bool {
        self.set(p, p.kind().default_value())
    }

    fn from_json(v: &Value) -> Prefs {
        let mut prefs = Prefs::default();
        let Some(map) = v.as_object() else { return prefs };
        for &p in Pref::ALL {
            let Some(x) = map.get(p.key()) else { continue };
            let value = match (p.kind(), x) {
                (_, Value::Bool(b)) => Some(f64::from(u8::from(*b))),
                (Kind::Colour(_), Value::String(s)) => {
                    let hex = s.trim_start_matches('#');
                    (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok()).flatten().map(f64::from)
                }
                (_, x) => x.as_f64(),
            };
            if let Some(value) = value {
                prefs.set(p, value);
            }
        }
        prefs
    }

    fn to_json(&self) -> Value {
        let mut map = Map::new();
        for &p in Pref::ALL {
            let v = self.get(p);
            let x = match p.kind() {
                Kind::Toggle(_) => json!(v != 0.0),
                Kind::Segments(..) | Kind::Choice(..) | Kind::Number { .. } => json!(v as i64),
                Kind::Slider { .. } => json!(v),
                Kind::Colour(_) => json!(format!("#{:06X}", v as u32)),
            };
            map.insert(p.key().to_owned(), x);
        }
        Value::Object(map)
    }
}

/// The pen's pressure curve (Settings › Tools › Pressure Curve): points from pressure 0 to 1 by
/// the pressure the brush gets, through which a smooth line runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    /// Ordered by pressure, the first at 0 and the last at 1; at least those two.
    points: Vec<(f32, f32)>,
}

/// Inner points stay this far apart along the pressure.
const CURVE_GAP: f32 = 0.01;

impl Default for Curve {
    /// The straight line: the pressure as it comes.
    fn default() -> Curve {
        Curve { points: vec![(0.0, 0.0), (1.0, 1.0)] }
    }
}

impl Curve {
    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }

    pub fn is_straight(&self) -> bool {
        *self == Curve::default()
    }

    /// A curve through `points` (ordered, from 0 to 1 along the pressure), or None if they can't
    /// make one.
    pub fn from_points(points: Vec<(f32, f32)>) -> Option<Curve> {
        if points.len() < 2 || points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return None;
        }
        let mut c = Curve { points: points.into_iter().map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))).collect() };
        c.points.sort_by(|a, b| a.0.total_cmp(&b.0));
        c.points.dedup_by(|a, b| (a.0 - b.0).abs() < CURVE_GAP * 0.5);
        if c.points.len() < 2 {
            return None;
        }
        if let Some(first) = c.points.first_mut() {
            first.0 = 0.0;
        }
        if let Some(last) = c.points.last_mut() {
            last.0 = 1.0;
        }
        Some(c)
    }

    /// The pressure the brush gets for the pen's `p` (0..1): a smooth line through the points
    /// that never overshoots between two of them.
    pub fn apply(&self, p: f32) -> f32 {
        let p = if p.is_finite() { p.clamp(0.0, 1.0) } else { 1.0 };
        let pts = &self.points;
        let n = pts.len();
        let Some(k) = (0..n.saturating_sub(1)).find(|&i| pts.get(i + 1).is_some_and(|q| p <= q.0)) else {
            return pts.last().map_or(p, |q| q.1);
        };
        let (Some(&(x0, y0)), Some(&(x1, y1))) = (pts.get(k), pts.get(k + 1)) else { return p };
        let h = x1 - x0;
        if h <= f32::EPSILON {
            return y1;
        }
        let (m0, m1) = (self.slope(k), self.slope(k + 1));
        let t = (p - x0) / h;
        let (t2, t3) = (t * t, t * t * t);
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * y0
            + (t3 - 2.0 * t2 + t) * h * m0
            + (-2.0 * t3 + 3.0 * t2) * y1
            + (t3 - t2) * h * m1;
        y.clamp(0.0, 1.0)
    }

    /// The line's slope at point `i`, kept from overshooting (each side's slope where it rises
    /// or falls the same way, nothing where it turns).
    fn slope(&self, i: usize) -> f32 {
        let pts = &self.points;
        let secant = |a: usize| -> Option<f32> {
            let (p, q) = (pts.get(a)?, pts.get(a + 1)?);
            let h = q.0 - p.0;
            (h > f32::EPSILON).then(|| (q.1 - p.1) / h)
        };
        let left = i.checked_sub(1).and_then(secant);
        let right = secant(i);
        match (left, right) {
            (Some(l), Some(r)) => {
                if l * r <= 0.0 {
                    0.0
                } else {
                    // a harmonic mean keeps the line within its points
                    2.0 * l * r / (l + r)
                }
            }
            (Some(s), None) | (None, Some(s)) => s,
            (None, None) => 0.0,
        }
    }

    /// The point near (`x`, `y`) within `reach` (both axes 0..1), the nearest first.
    pub fn point_at(&self, x: f32, y: f32, reach: f32) -> Option<usize> {
        self.points
            .iter()
            .enumerate()
            .map(|(i, &(px, py))| (i, (px - x).hypot(py - y)))
            .filter(|&(_, d)| d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Adds a point at (`x`, `y`) between the end points; returns its index, or the index of a
    /// point already that close along the pressure.
    pub fn add(&mut self, x: f32, y: f32) -> Option<usize> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let (x, y) = (x.clamp(CURVE_GAP, 1.0 - CURVE_GAP), y.clamp(0.0, 1.0));
        if let Some(i) = self.points.iter().position(|p| (p.0 - x).abs() < CURVE_GAP) {
            return Some(i);
        }
        let at = self.points.iter().position(|p| p.0 > x).unwrap_or(self.points.len());
        self.points.insert(at, (x, y));
        Some(at)
    }

    /// Moves point `i` to (`x`, `y`): the end points only up and down, the others between their
    /// neighbours.
    pub fn move_point(&mut self, i: usize, x: f32, y: f32) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let last = self.points.len().saturating_sub(1);
        let lo = if i == 0 { 0.0 } else { self.points.get(i - 1).map_or(0.0, |p| p.0) + CURVE_GAP };
        let hi = if i == last { 1.0 } else { self.points.get(i + 1).map_or(1.0, |p| p.0) - CURVE_GAP };
        let Some(p) = self.points.get_mut(i) else { return };
        p.1 = y.clamp(0.0, 1.0);
        if i != 0 && i != last && lo <= hi {
            p.0 = x.clamp(lo, hi);
        }
    }

    /// Removes point `i` (never an end point); true when it went.
    pub fn remove(&mut self, i: usize) -> bool {
        if i == 0 || i + 1 >= self.points.len() {
            return false;
        }
        self.points.remove(i);
        true
    }

    fn to_json(&self) -> Value {
        Value::Array(self.points.iter().map(|&(x, y)| json!([x, y])).collect())
    }

    fn from_json(v: &Value) -> Option<Curve> {
        let points = v
            .as_array()?
            .iter()
            .map(|p| {
                let a = p.as_array()?;
                Some((a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32))
            })
            .collect::<Option<Vec<_>>>()?;
        Curve::from_points(points)
    }
}

/// The settings kept between runs.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AppSettings {
    pub fill: FillSettings,
    pub prefs: Prefs,
    pub keys: Keymap,
    /// None for the straight line.
    pub curve: Option<Curve>,
    /// The Settings sheet's tab last shown.
    pub tab: u32,
    /// The editor's Library: the tab it was left on and its order (one of
    /// [`crate::editor::LIBRARY_SORTS`]).
    pub library_tab: crate::editor::LibraryTab,
    pub library_sort: crate::library::SortOrder,
    /// The brush editor's tab last picked (its place in [`crate::brush_editor::EditorTab::ALL`]).
    pub brush_tab: u32,
    /// The export settings the app keeps.
    pub export: crate::export::ExportPrefs,
    /// The selection tool's options.
    pub selection: SelectionToolPrefs,
    /// The path tool's options.
    pub path: PathToolPrefs,
    /// The bone tool's options.
    pub bones: BoneToolPrefs,
    /// The smudge tool's Liquify.
    pub liquify: LiquifyPrefs,
    /// The quick guides already shown, one bit each (see [`crate::quick_guides::QuickGuide::bit`]).
    pub guides: u64,
    /// The curve new keys take (the easing popover's Set as Default); none for linear.
    pub default_easing: Option<tooncraft_engine::easing::Easing>,
    /// The editor's state: the tool, the colours, the tools' own.
    pub editor: EditorPrefs,
}

/// The editor's state kept between runs: the tool in hand, both colours, the transform tool's
/// snapping and Resizing Filter (Nearest Neighbor, else Bilinear), the mesh tool's mode (0 add, 1
/// cut, 2 transform, 3 smudge), its smudge's size and strength sliders and its Point Spacing (1:
/// 100 %), and each brush tool's (brush, eraser, smudge) brushes' own size and strength sliders, by
/// brush id.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorPrefs {
    pub tool: crate::editor::Tool,
    pub colour: Rgba,
    pub secondary: Rgba,
    pub snapping: bool,
    pub nearest: bool,
    pub mesh_mode: u32,
    pub mesh_size: f32,
    pub mesh_strength: f32,
    pub mesh_spacing: f32,
    pub brushes: [BTreeMap<String, (f32, f32)>; 3],
    /// The collection each brush tool's library shows (ids; brush, eraser, smudge).
    pub collections: [Option<String>; 3],
}

impl Default for EditorPrefs {
    fn default() -> EditorPrefs {
        EditorPrefs {
            tool: crate::editor::Tool::Brush,
            colour: Rgba::BLACK,
            secondary: Rgba::BLACK,
            snapping: true,
            nearest: false,
            mesh_mode: 0,
            mesh_size: crate::editor::mesh_tool::DEFAULT_SMUDGE_SLIDER,
            mesh_strength: mesh::smudge::DEFAULT_STRENGTH,
            mesh_spacing: mesh::generate::DEFAULT_SHARE,
            brushes: Default::default(),
            collections: Default::default(),
        }
    }
}

/// The tools as the settings file names them.
const TOOL_NAMES: [(crate::editor::Tool, &str); 9] = {
    use crate::editor::Tool as T;
    [
        (T::Pointer, "transform"),
        (T::Selection, "selection"),
        (T::Brush, "brush"),
        (T::Eraser, "eraser"),
        (T::Smudge, "smudge"),
        (T::Fill, "fill"),
        (T::Pipette, "pipette"),
        (T::Text, "text"),
        (T::Path, "path"),
    ]
};

fn colour_json(c: Rgba) -> Value {
    json!([c.r, c.g, c.b, c.a])
}

fn colour_from(v: Option<&Value>) -> Option<Rgba> {
    let parts: Vec<f32> = v?.as_array()?.iter().filter_map(Value::as_f64).map(|x| x as f32).collect();
    match parts.as_slice() {
        [r, g, b, a] if parts.iter().all(|x| x.is_finite()) => {
            Some(Rgba { r: r.clamp(0.0, 1.0), g: g.clamp(0.0, 1.0), b: b.clamp(0.0, 1.0), a: a.clamp(0.0, 1.0) })
        }
        _ => None,
    }
}

impl EditorPrefs {
    fn from_json(v: &Value) -> EditorPrefs {
        let mut e = EditorPrefs::default();
        if let Some(t) = v.get("tool").and_then(Value::as_str)
            && let Some((tool, _)) = TOOL_NAMES.iter().find(|(_, n)| *n == t)
        {
            e.tool = *tool;
        }
        e.colour = colour_from(v.get("primaryColor")).unwrap_or(e.colour);
        e.secondary = colour_from(v.get("secondaryColor")).unwrap_or(e.secondary);
        e.snapping = v.get("snapping").and_then(Value::as_bool).unwrap_or(e.snapping);
        e.nearest = v.get("resizingFilter").and_then(Value::as_i64).is_some_and(|f| f == 0);
        e.mesh_mode = v.get("meshMode").and_then(Value::as_u64).filter(|m| *m <= 3).map_or(0, |m| m as u32);
        let number = |k: &str, lo: f32, hi: f32, plain: f32| {
            let x = v.get(k).and_then(Value::as_f64).map(|x| x as f32).filter(|x| x.is_finite());
            x.map_or(plain, |x| x.clamp(lo, hi))
        };
        e.mesh_size = number("meshSmudgeSize", 0.0, 1.0, e.mesh_size);
        e.mesh_strength = number("meshSmudgeStrength", 0.0, 1.0, e.mesh_strength);
        let (least, most) = (mesh::generate::LEAST_SHARE, mesh::generate::MOST_SHARE);
        e.mesh_spacing = number("meshPointSpacing", least, most, e.mesh_spacing);
        let keys = ["brush", "eraser", "smudge"];
        for (slot, key) in e.brushes.iter_mut().zip(keys) {
            let Some(list) = v.get("brushInfo").and_then(|b| b.get(key)).and_then(Value::as_object) else { continue };
            for (id, info) in list {
                let part = |k: &str| info.get(k).and_then(Value::as_f64).filter(|x| x.is_finite());
                if let (Some(size), Some(strength)) = (part("size"), part("strength")) {
                    slot.insert(id.clone(), (size.clamp(0.0, 1.0) as f32, strength.clamp(0.0, 1.0) as f32));
                }
            }
        }
        for (slot, key) in e.collections.iter_mut().zip(keys) {
            let id = v.get("brushCollection").and_then(|b| b.get(key)).and_then(Value::as_str);
            *slot = id.filter(|id| !id.is_empty()).map(str::to_owned);
        }
        e
    }

    fn to_json(&self) -> Value {
        let tool = TOOL_NAMES.iter().find(|(t, _)| *t == self.tool).map_or("brush", |(_, n)| n);
        let infos = |m: &BTreeMap<String, (f32, f32)>| -> Value {
            m.iter().map(|(id, (size, strength))| (id.clone(), json!({"size": size, "strength": strength}))).collect()
        };
        let [brush, eraser, smudge] = &self.brushes;
        let collection = |c: &Option<String>| c.as_deref().map_or(Value::Null, |id| json!(id));
        let [c_brush, c_eraser, c_smudge] = &self.collections;
        json!({
            "tool": tool,
            "primaryColor": colour_json(self.colour),
            "secondaryColor": colour_json(self.secondary),
            "snapping": self.snapping,
            "resizingFilter": if self.nearest { 0 } else { 1 },
            "meshMode": self.mesh_mode,
            "meshSmudgeSize": self.mesh_size,
            "meshSmudgeStrength": self.mesh_strength,
            "meshPointSpacing": self.mesh_spacing,
            "brushInfo": {"brush": infos(brush), "eraser": infos(eraser), "smudge": infos(smudge)},
            "brushCollection": {
                "brush": collection(c_brush),
                "eraser": collection(c_eraser),
                "smudge": collection(c_smudge),
            },
        })
    }
}

/// The smudge tool's Liquify kept between runs: whether it is on, its mode (0 Push … 5
/// Reconstruct), its filter (0 nearest, 1 bilinear) and its own size and strength sliders (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquifyPrefs {
    pub on: bool,
    pub mode: u32,
    pub filter: u32,
    pub size: f32,
    pub strength: f32,
}

impl Default for LiquifyPrefs {
    fn default() -> LiquifyPrefs {
        LiquifyPrefs { on: false, mode: 0, filter: 1, size: crate::editor::liquify::DEFAULT_SIZE_SLIDER, strength: 1.0 }
    }
}

/// The bone tool's options kept between runs: its mode (0 add, 1 transform), and whether dragging
/// a bone's head moves it and dragging its tail stretches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoneToolPrefs {
    pub mode: u32,
    pub position: bool,
    pub scale: bool,
}

impl Default for BoneToolPrefs {
    fn default() -> BoneToolPrefs {
        BoneToolPrefs { mode: 0, position: true, scale: false }
    }
}

/// The path tool's options kept between runs: how it draws (0 freehand, 1 ellipse, 2 rectangle,
/// 3 rounded) and the style new paths take: stroked, filled, the stroke's width, alignment (0
/// inside, 1 center, 2 outside), cap (0 butt, 1 round, 2 square) and join (0 miter, 1 round, 2
/// bevel).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathToolPrefs {
    pub mode: u32,
    pub stroked: bool,
    pub filled: bool,
    pub width: f32,
    pub align: u32,
    pub cap: u32,
    pub join: u32,
}

impl Default for PathToolPrefs {
    fn default() -> PathToolPrefs {
        PathToolPrefs { mode: 0, stroked: true, filled: false, width: 40.0, align: 1, cap: 0, join: 0 }
    }
}

/// The selection tool's options kept between runs: new areas take away (else add); how areas are
/// drawn (0 freehand, 1 rectangle, 2 ellipse).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionToolPrefs {
    pub subtract: bool,
    pub mode: u32,
}

impl AppSettings {
    /// The settings from their file's JSON, read leniently: anything missing or unreadable keeps
    /// its default.
    pub fn from_json(v: &Value) -> AppSettings {
        let mut s = AppSettings::default();
        let int = |v: Option<&Value>| v.and_then(|x| x.as_f64()).filter(|x| x.is_finite());
        if let Some(f) = v.get("fill") {
            let d = &mut s.fill;
            if let Some(t) = int(f.get("threshold")) {
                d.threshold = t.round().clamp(0.0, 255.0) as u8;
            }
            if let Some(src) = int(f.get("source")) {
                d.all_layers = src.round() as i64 == 1;
            }
            if let Some(x) = int(f.get("expand")) {
                d.expand = x.round().max(0.0) as u32;
            }
            if let Some(x) = int(f.get("blendMode")) {
                d.blend = FillBlend::from_raw(x.round() as i64);
            }
            if let Some(on) = f.get("antiAliasing").and_then(Value::as_bool) {
                d.anti_aliasing = on;
            }
            if let Some(x) = int(f.get("blur")) {
                d.blur = x.round().max(0.0) as u32;
            }
            if let Some(on) = f.get("smartRecolor").and_then(Value::as_bool) {
                d.smart_recolor = on;
            }
            if let Some(on) = f.get("closeGaps").and_then(Value::as_bool) {
                d.close_gaps = on;
            }
            if let Some(x) = int(f.get("gapSize")) {
                d.gap_size = x.round().max(0.0) as u32;
            }
            if let Some(x) = int(f.get("vectorFillMode")) {
                d.vector_mode = VectorFillMode::from_raw(x.round() as i64);
            }
            if let Some(on) = f.get("mergeVectorShapes").and_then(Value::as_bool) {
                d.merge_vector_shapes = on;
            }
            *d = d.clamped();
        }
        if let Some(p) = v.get("prefs") {
            s.prefs = Prefs::from_json(p);
        }
        // the first files kept the split option on its own
        if let Some(on) = v.get("splitDrawings").and_then(Value::as_bool) {
            s.prefs.set(Pref::SplitDrawings, f64::from(u8::from(on)));
        }
        if let Some(k) = v.get("keys") {
            s.keys = Keymap::from_json(k);
        }
        s.curve = v.get("pressureCurve").and_then(Curve::from_json).filter(|c| !c.is_straight());
        if let Some(t) = int(v.get("tab")) {
            s.tab = t.round().clamp(0.0, 7.0) as u32;
        }
        let tabs = crate::editor::LibraryTab::ALL;
        if let Some(t) = int(v.get("libraryTab")).and_then(|t| tabs.get(t.round().clamp(0.0, 9.0) as usize)) {
            s.library_tab = *t;
        }
        s.library_sort = match v.get("librarySortOption").and_then(Value::as_str) {
            Some("name") => crate::library::SortOrder::Name,
            Some("kind") => crate::library::SortOrder::Kind,
            _ => crate::library::SortOrder::LastModified,
        };
        if let Some(t) = int(v.get("brushEditorTab")) {
            let last = crate::brush_editor::EditorTab::ALL.len().saturating_sub(1) as f64;
            s.brush_tab = t.round().clamp(0.0, last) as u32;
        }
        if let Some(e) = v.get("export") {
            s.export = crate::export::ExportPrefs::from_json(e);
        }
        if let Some(sel) = v.get("selection") {
            if let Some(on) = sel.get("subtractNewAreas").and_then(Value::as_bool) {
                s.selection.subtract = on;
            }
            if let Some(m) = int(sel.get("selectionMode")) {
                s.selection.mode = m.round().clamp(0.0, 2.0) as u32;
            }
        }
        if let Some(p) = v.get("path") {
            let code = |key: &str, most: f64| int(p.get(key)).map(|m| m.round().clamp(0.0, most) as u32);
            let d = &mut s.path;
            d.mode = code("drawMode", 3.0).unwrap_or(d.mode);
            d.stroked = p.get("stroked").and_then(Value::as_bool).unwrap_or(d.stroked);
            d.filled = p.get("filled").and_then(Value::as_bool).unwrap_or(d.filled);
            d.width = int(p.get("strokeWidth")).map_or(d.width, |w| w.clamp(0.0, 1.0e5) as f32);
            d.align = code("strokeAlignment", 2.0).unwrap_or(d.align);
            d.cap = code("capStyle", 2.0).unwrap_or(d.cap);
            d.join = code("joinStyle", 2.0).unwrap_or(d.join);
        }
        if let Some(b) = v.get("bones") {
            let d = &mut s.bones;
            d.mode = int(b.get("editMode")).map_or(d.mode, |m| m.round().clamp(0.0, 1.0) as u32);
            d.position = b.get("positionEditing").and_then(Value::as_bool).unwrap_or(d.position);
            d.scale = b.get("scaleEditing").and_then(Value::as_bool).unwrap_or(d.scale);
        }
        if let Some(l) = v.get("liquify") {
            let d = &mut s.liquify;
            d.on = l.get("liquify").and_then(Value::as_bool).unwrap_or(d.on);
            d.mode = int(l.get("liquifyMode"))
                .map_or(d.mode, |m| if (0.0..=5.0).contains(&m) { m.round() as u32 } else { 0 });
            d.filter = int(l.get("liquifyFilter")).map_or(d.filter, |f| u32::from(f.round() as i64 != 0));
            d.size = int(l.get("size")).map_or(d.size, |x| x.clamp(0.0, 1.0) as f32);
            d.strength = int(l.get("strength")).map_or(d.strength, |x| x.clamp(0.0, 1.0) as f32);
        }
        s.guides = v.get("shownGuides").and_then(Value::as_u64).unwrap_or(0);
        s.default_easing = v
            .get("defaultEasing")
            .filter(|e| e.is_object())
            .map(tooncraft_engine::easing::Easing::from_json)
            .filter(|e| *e != tooncraft_engine::easing::Easing::default());
        if let Some(e) = v.get("editor") {
            s.editor = EditorPrefs::from_json(e);
        }
        s
    }

    /// The settings file's JSON.
    pub fn to_json(&self) -> Value {
        let f = &self.fill;
        json!({
            "v": VERSION,
            "fill": {
                "threshold": f.threshold,
                "source": i64::from(f.all_layers),
                "expand": f.expand,
                "blendMode": f.blend.raw(),
                "antiAliasing": f.anti_aliasing,
                "blur": f.blur,
                "smartRecolor": f.smart_recolor,
                "closeGaps": f.close_gaps,
                "gapSize": f.gap_size,
                "vectorFillMode": f.vector_mode.raw(),
                "mergeVectorShapes": f.merge_vector_shapes,
            },
            "prefs": self.prefs.to_json(),
            "keys": self.keys.to_json(),
            "pressureCurve": self.curve.as_ref().map_or(Value::Null, Curve::to_json),
            "tab": self.tab,
            "libraryTab": crate::editor::LibraryTab::ALL.iter().position(|t| *t == self.library_tab).unwrap_or(0),
            "librarySortOption": match self.library_sort {
                crate::library::SortOrder::Name => "name",
                crate::library::SortOrder::Kind => "kind",
                _ => "modified",
            },
            "brushEditorTab": self.brush_tab,
            "export": self.export.to_json(),
            "selection": {
                "subtractNewAreas": self.selection.subtract,
                "selectionMode": self.selection.mode,
            },
            "path": {
                "drawMode": self.path.mode,
                "stroked": self.path.stroked,
                "filled": self.path.filled,
                "strokeWidth": self.path.width,
                "strokeAlignment": self.path.align,
                "capStyle": self.path.cap,
                "joinStyle": self.path.join,
            },
            "bones": {
                "editMode": self.bones.mode,
                "positionEditing": self.bones.position,
                "scaleEditing": self.bones.scale,
            },
            "liquify": {
                "liquify": self.liquify.on,
                "liquifyMode": self.liquify.mode,
                "liquifyFilter": self.liquify.filter,
                "size": self.liquify.size,
                "strength": self.liquify.strength,
            },
            "shownGuides": self.guides,
            "defaultEasing": self.default_easing.as_ref().map_or(Value::Null, tooncraft_engine::easing::Easing::to_json),
            "editor": self.editor.to_json(),
        })
    }

    /// The settings kept in `dir`, or the defaults.
    pub fn load(dir: &Path) -> AppSettings {
        std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map_or_else(AppSettings::default, |v| AppSettings::from_json(&v))
    }

    /// Keeps the settings in `dir` (made if missing), written whole.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let bytes = serde_json::to_vec_pretty(&self.to_json()).map_err(std::io::Error::other)?;
        crate::write_whole(&dir.join(FILE), &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_start_at_their_defaults_and_round_trip() {
        let s = AppSettings::default();
        assert_eq!(s.fill.threshold, 90);
        assert_eq!((s.fill.expand, s.fill.blur, s.fill.gap_size), (0, 0, 40));
        assert!(s.fill.anti_aliasing && s.fill.smart_recolor && !s.fill.close_gaps && !s.fill.all_layers);
        assert_eq!(s.fill.blend, FillBlend::Automatic);
        assert!(s.prefs.on(Pref::SplitDrawings) && s.prefs.on(Pref::FingerDrawing));
        assert!(!s.prefs.on(Pref::FlipCanvasX) && !s.prefs.on(Pref::LeftHanded));
        assert_eq!(s.prefs.index(Pref::EffectQuality), 2);
        assert_eq!(s.prefs.index(Pref::MergeBehaviour), 1);
        assert_eq!(s.prefs.index(Pref::NewDrawingStart), 1);
        assert_eq!(s.prefs.number(Pref::ShapeAssistDelay), 0.6);
        assert_eq!(s.prefs.number(Pref::PageFlipFrames), 10.0);
        assert_eq!(s.prefs.get(Pref::BoneColour) as u32, BONE_COLOUR);
        assert_eq!(s.prefs.number(Pref::BackupInterval), 20.0);
        let mut changed = s.clone();
        changed.fill = FillSettings { threshold: 12, all_layers: true, close_gaps: true, gap_size: 7, ..s.fill };
        changed.prefs.set(Pref::SplitDrawings, 0.0);
        changed.prefs.set(Pref::Theme, 1.0);
        changed.prefs.set(Pref::MinSmoothing, 0.374);
        changed.prefs.set(Pref::SelectedBoneColour, f64::from(0x123456u32));
        changed.curve = Curve::from_points(vec![(0.0, 0.1), (0.5, 0.8), (1.0, 1.0)]);
        changed.tab = 4;
        changed.editor.tool = crate::editor::Tool::Fill;
        changed.editor.colour = Rgba::new(0.25, 0.5, 1.0, 1.0);
        changed.editor.snapping = false;
        changed.editor.nearest = true;
        changed.editor.mesh_mode = 3;
        (changed.editor.mesh_size, changed.editor.mesh_strength) = (0.625, 0.25);
        changed.editor.mesh_spacing = 2.5;
        changed.editor.brushes[1].insert("eraser-id".into(), (0.25, 0.75));
        let back = AppSettings::from_json(&changed.to_json());
        assert_eq!(back, changed);
        assert_eq!(back.prefs.number(Pref::MinSmoothing), 0.37);
    }

    #[test]
    fn a_damaged_or_odd_file_keeps_the_defaults_it_cant_read() {
        let v = json!({
            "fill": {"threshold": "x", "expand": 99, "gapSize": -3, "blendMode": 2},
            "prefs": {"theme": 7, "fingerDrawing": false, "pageFlipFrames": 500, "boneColour": "#zz", "drawingLength": 0},
            "splitDrawings": false,
            "pressureCurve": [[0.5]],
            "tab": 40,
        });
        let s = AppSettings::from_json(&v);
        assert_eq!(s.fill.threshold, 90);
        assert_eq!((s.fill.expand, s.fill.gap_size, s.fill.blend), (20, 0, FillBlend::Behind));
        assert_eq!(s.prefs.index(Pref::Theme), 0);
        assert!(!s.prefs.on(Pref::FingerDrawing) && !s.prefs.on(Pref::SplitDrawings));
        assert_eq!(s.prefs.number(Pref::PageFlipFrames), 50.0);
        assert_eq!(s.prefs.get(Pref::BoneColour) as u32, BONE_COLOUR);
        assert_eq!(s.prefs.number(Pref::DrawingLength), 1.0);
        assert_eq!((s.curve.clone(), s.tab), (None, 7));
        let dir = std::env::temp_dir().join(format!("tooncraft-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(AppSettings::load(&dir), AppSettings::default());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), b"{oops").unwrap();
        assert_eq!(AppSettings::load(&dir), AppSettings::default());
        s.save(&dir).unwrap();
        assert_eq!(AppSettings::load(&dir), s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pressure_curve_runs_through_its_points_without_overshooting() {
        let straight = Curve::default();
        for p in [0.0, 0.25, 0.5, 1.0] {
            assert!((straight.apply(p) - p).abs() < 1e-6);
        }
        let mut c = Curve::default();
        let i = c.add(0.5, 0.9).unwrap();
        assert_eq!(i, 1);
        assert!((c.apply(0.5) - 0.9).abs() < 1e-6);
        // rising all the way, it never comes down between the points
        let mut last = 0.0;
        for k in 0..=100 {
            let y = c.apply(k as f32 / 100.0);
            assert!(y >= last - 1e-6 && (0.0..=1.0).contains(&y));
            last = y;
        }
        // the ends move only up and down; inner points stay between their neighbours
        c.move_point(0, 0.4, 0.2);
        assert_eq!(c.points()[0], (0.0, 0.2));
        c.move_point(1, 2.0, -1.0);
        assert_eq!(c.points()[1], (0.99, 0.0));
        assert!(!c.remove(0) && !c.remove(2) && c.remove(1));
        assert_eq!(c.points().len(), 2);
        assert_eq!(c.point_at(0.98, 0.97, 0.05), Some(1));
        assert_eq!(c.point_at(0.5, 0.5, 0.05), None);
        assert!(Curve::from_points(vec![(0.3, f32::NAN), (1.0, 1.0)]).is_none());
    }

    #[test]
    fn ultra_effect_quality_is_offered_only_past_three_and_a_half_gigabytes() {
        let names = |t: Option<u64>| effect_qualities(t).to_vec();
        assert_eq!(names(Some(3_000_000_000)), ["Low", "Medium", "High"]);
        assert_eq!(names(Some(ULTRA_MEMORY)), ["Low", "Medium", "High"]);
        assert_eq!(names(Some(ULTRA_MEMORY + 1)), ["Low", "Medium", "High", "Ultra"]);
        assert_eq!(names(Some(8 << 30)), ["Low", "Medium", "High", "Ultra"]);
        // the memory not known (a desktop): every quality
        assert_eq!(names(None).len(), 4);
        // other choices are left as they are
        assert_eq!(choice_items(Pref::Theme, THEME, 1), (THEME, 1));
        assert_eq!(choice_items(Pref::Theme, THEME, 9), (THEME, 1));
    }
}
