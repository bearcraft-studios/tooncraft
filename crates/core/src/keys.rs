//! Keyboard shortcuts: which keys do what (Settings › Keyboard lists them, each one changeable or
//! cleared), and what each does. The command key of the reference's keyboard is Ctrl here (or
//! Cmd on a Mac). Interfaces pass each key press as a name (a letter or digit in lower case, or
//! `,` `.` `[` `]` `-` `=`, `delete`, `space`, `escape`, `left` `right` `up` `down`) with its
//! modifiers; the command runs in the core.

use serde_json::{Map, Value, json};

use crate::editor::lock_check::Action;
use crate::editor::{Editor, Tool};

/// What a shortcut does. The last three are the app's own: the interface's size (Settings ›
/// Appearance › Interface Size) one step up, one down, and back to Automatic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Shortcut {
    Undo,
    Redo,
    Copy,
    Paste,
    CopyAnimationLayer,
    SelectAllLayers,
    Delete,
    Duplicate,
    AddDrawing,
    DuplicateDrawing,
    ExtendDrawing,
    AddAnimationLayer,
    AddDrawingLayer,
    AnimationLayerVisibility,
    DrawingLayerVisibility,
    AnimationLayerLock,
    DrawingLayerLock,
    PreviousFrame,
    NextFrame,
    PreviousDrawing,
    NextDrawing,
    FirstFrame,
    LastFrame,
    PlayPause,
    Tool { tool: Tool },
    SmallerBrush,
    LargerBrush,
    WeakerBrush,
    StrongerBrush,
    Export,
    Settings,
    Library,
    DrawingGuides,
    Ruler,
    EditDrawingGuides,
    Fullscreen,
    ColourPicker,
    Timeline,
    DrawingLayerList,
    Properties,
    CloseMenu,
    ZoomIn,
    ZoomOut,
    ZoomToFit,
    RotateClockwise,
    RotateAnticlockwise,
    FlipCanvasX,
    FlipCanvasY,
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    MoveLeftFar,
    MoveRightFar,
    MoveUpFar,
    MoveDownFar,
    LargerInterface,
    SmallerInterface,
    AutomaticInterface,
}

/// A key with the modifiers held.
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct KeyCombo {
    pub key: String,
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
}

impl KeyCombo {
    fn new(key: &str, command: bool, shift: bool, alt: bool) -> KeyCombo {
        KeyCombo { key: key.to_owned(), command, shift, alt }
    }

    /// The combo as Settings › Keyboard shows it on this system: in words on Windows and Linux,
    /// whose keys are marked so, else in signs.
    pub fn text(&self) -> String {
        self.text_in(cfg!(any(target_os = "windows", target_os = "linux")))
    }

    /// The combo in words (`Ctrl+Shift+Z`) or in signs (option, shift, command, the key; shift
    /// with a bracket shows the brace it types).
    pub(crate) fn text_in(&self, words: bool) -> String {
        let key = match (self.key.as_str(), self.shift) {
            ("[", true) if !words => return format!("{}{}{{", opt(self.alt), cmd(self.command)),
            ("]", true) if !words => return format!("{}{}}}", opt(self.alt), cmd(self.command)),
            ("delete", _) if words => "Delete".to_owned(),
            ("delete", _) => "\u{232B}".to_owned(),
            ("space", _) => "Space".to_owned(),
            ("escape", _) => "Esc".to_owned(),
            ("left", _) => "\u{2190}".to_owned(),
            ("right", _) => "\u{2192}".to_owned(),
            ("up", _) => "\u{2191}".to_owned(),
            ("down", _) => "\u{2193}".to_owned(),
            (k, _) => k.to_uppercase(),
        };
        if words {
            let held = |on: bool, name: &'static str| if on { name } else { "" };
            let (ctrl, alt) = (held(self.command, "Ctrl+"), held(self.alt, "Alt+"));
            return format!("{ctrl}{alt}{}{key}", held(self.shift, "Shift+"));
        }
        format!("{}{}{}{key}", opt(self.alt), if self.shift { "\u{21E7}" } else { "" }, cmd(self.command))
    }
}

fn opt(on: bool) -> &'static str {
    if on { "\u{2325}" } else { "" }
}

fn cmd(on: bool) -> &'static str {
    if on { "\u{2318}" } else { "" }
}

/// The key name an interface passes, as kept (`backspace` is `delete`).
pub fn key_name(key: &str) -> String {
    match key.to_lowercase().as_str() {
        "backspace" | "del" => "delete".to_owned(),
        "esc" => "escape".to_owned(),
        "arrowleft" => "left".to_owned(),
        "arrowright" => "right".to_owned(),
        "arrowup" => "up".to_owned(),
        "arrowdown" => "down".to_owned(),
        "minus" => "-".to_owned(),
        // shift and `=` type a plus
        "equals" | "plus" | "+" => "=".to_owned(),
        "_" => "-".to_owned(),
        other => other.to_owned(),
    }
}

/// Whether `key` (a [`key_name`]) is a key held for another (Ctrl, Shift, Alt, Command, the
/// Windows key, Fn and the locks, whichever side): no shortcut's key by itself.
pub fn is_modifier(key: &str) -> bool {
    let name = key.strip_suffix("left").or_else(|| key.strip_suffix("right")).unwrap_or(key);
    matches!(
        name,
        "control"
            | "ctrl"
            | "shift"
            | "alt"
            | "option"
            | "altgraph"
            | "super"
            | "meta"
            | "command"
            | "os"
            | "fn"
            | "fnlock"
            | "capslock"
            | "numlock"
            | "scrolllock"
    )
}

/// The shortcuts as Settings › Keyboard lists them: its cards (a title or none), each a list of
/// shortcuts.
pub fn cards() -> Vec<(Option<&'static str>, Vec<Shortcut>)> {
    use Shortcut as S;
    let tool = |tool| S::Tool { tool };
    vec![
        (None, vec![S::Undo, S::Redo]),
        (None, vec![S::Copy, S::Paste, S::CopyAnimationLayer]),
        (
            None,
            vec![
                S::SelectAllLayers,
                S::Delete,
                S::Duplicate,
                S::AddDrawing,
                S::DuplicateDrawing,
                S::ExtendDrawing,
                S::AddAnimationLayer,
                S::AddDrawingLayer,
            ],
        ),
        (
            None,
            vec![S::AnimationLayerVisibility, S::DrawingLayerVisibility, S::AnimationLayerLock, S::DrawingLayerLock],
        ),
        (
            None,
            vec![
                S::PreviousFrame,
                S::NextFrame,
                S::PreviousDrawing,
                S::NextDrawing,
                S::FirstFrame,
                S::LastFrame,
                S::PlayPause,
            ],
        ),
        (
            Some("Tools"),
            vec![
                tool(Tool::Pointer),
                tool(Tool::Selection),
                tool(Tool::Brush),
                tool(Tool::Eraser),
                tool(Tool::Smudge),
                tool(Tool::Fill),
                tool(Tool::Pipette),
                tool(Tool::Text),
                tool(Tool::Path),
            ],
        ),
        (None, vec![S::SmallerBrush, S::LargerBrush, S::WeakerBrush, S::StrongerBrush]),
        (
            None,
            vec![
                S::Export,
                S::Settings,
                S::Library,
                S::DrawingGuides,
                S::Ruler,
                S::EditDrawingGuides,
                S::Fullscreen,
                S::ColourPicker,
                S::Timeline,
                S::DrawingLayerList,
                S::Properties,
                S::CloseMenu,
            ],
        ),
        (
            None,
            vec![
                S::ZoomIn,
                S::ZoomOut,
                S::ZoomToFit,
                S::RotateClockwise,
                S::RotateAnticlockwise,
                S::FlipCanvasX,
                S::FlipCanvasY,
            ],
        ),
        (
            None,
            vec![
                S::MoveLeft,
                S::MoveRight,
                S::MoveUp,
                S::MoveDown,
                S::MoveLeftFar,
                S::MoveRightFar,
                S::MoveUpFar,
                S::MoveDownFar,
            ],
        ),
        (Some("Interface Size"), vec![S::LargerInterface, S::SmallerInterface, S::AutomaticInterface]),
    ]
}

/// Every shortcut, in the order Settings lists them.
pub fn all() -> Vec<Shortcut> {
    cards().into_iter().flat_map(|(_, s)| s).collect()
}

/// A shortcut's row label.
pub fn label(s: Shortcut) -> &'static str {
    use Shortcut as S;
    match s {
        S::Undo => "Undo",
        S::Redo => "Redo",
        S::Copy => "Copy",
        S::Paste => "Paste",
        S::CopyAnimationLayer => "Copy Animation Layer",
        S::SelectAllLayers => "Select All Layers",
        S::Delete => "Delete",
        S::Duplicate => "Duplicate",
        S::AddDrawing => "Add Drawing",
        S::DuplicateDrawing => "Duplicate Drawing",
        S::ExtendDrawing => "Extend Drawing",
        S::AddAnimationLayer => "Add Animation Layer",
        S::AddDrawingLayer => "Add Drawing Layer",
        S::AnimationLayerVisibility => "Animation Layer Visibility",
        S::DrawingLayerVisibility => "Drawing Layer Visibility",
        S::AnimationLayerLock => "Animation Layer Lock",
        S::DrawingLayerLock => "Drawing Layer Lock",
        S::PreviousFrame => "Previous Frame",
        S::NextFrame => "Next Frame",
        S::PreviousDrawing => "Previous Drawing",
        S::NextDrawing => "Next Drawing",
        S::FirstFrame => "First Frame",
        S::LastFrame => "Last Frame",
        S::PlayPause => "Play / Pause",
        S::Tool { tool } => match tool {
            Tool::Pointer => "Transform",
            Tool::Selection => "Selection",
            Tool::Brush => "Brush",
            Tool::Eraser => "Eraser",
            Tool::Smudge => "Smudge",
            Tool::Fill => "Fill",
            Tool::Pipette => "Pipette",
            Tool::Text => "Text",
            Tool::Path => "Path",
            Tool::Bone => "Bones",
            Tool::Mesh => "Mesh",
        },
        S::SmallerBrush => "Decrease Brush Size",
        S::LargerBrush => "Increase Brush Size",
        S::WeakerBrush => "Decrease Brush Strength",
        S::StrongerBrush => "Increase Brush Strength",
        S::Export => "Export",
        S::Settings => "Settings",
        S::Library => "Library",
        S::DrawingGuides => "Drawing Guides",
        S::Ruler => "Ruler",
        S::EditDrawingGuides => "Edit Drawing Guides",
        S::Fullscreen => "Fullscreen Mode",
        S::ColourPicker => "Color Picker",
        S::Timeline => "Timeline",
        S::DrawingLayerList => "Drawing Layer List",
        S::Properties => "Properties",
        S::CloseMenu => "Close Menu",
        S::ZoomIn => "Zoom In",
        S::ZoomOut => "Zoom Out",
        S::ZoomToFit => "Zoom To Fit",
        S::RotateClockwise => "Rotate Canvas by 15°",
        S::RotateAnticlockwise => "Rotate Canvas by -15°",
        S::FlipCanvasX => "Flip Canvas Horizontally",
        S::FlipCanvasY => "Flip Canvas Vertically",
        S::MoveLeft => "Move Left by 1 px",
        S::MoveRight => "Move Right by 1 px",
        S::MoveUp => "Move Up by 1 px",
        S::MoveDown => "Move Down by 1 px",
        S::MoveLeftFar => "Move Left by 10 px",
        S::MoveRightFar => "Move Right by 10 px",
        S::MoveUpFar => "Move Up by 10 px",
        S::MoveDownFar => "Move Down by 10 px",
        S::LargerInterface => "Larger Interface",
        S::SmallerInterface => "Smaller Interface",
        S::AutomaticInterface => "Automatic Interface Size",
    }
}

/// Its key in the settings file.
fn file_key(s: Shortcut) -> String {
    match s {
        Shortcut::Tool { tool } => format!("Tool{tool:?}"),
        other => format!("{other:?}"),
    }
}

/// The keys each shortcut has at first.
fn default_combo(s: Shortcut) -> Option<KeyCombo> {
    use Shortcut as S;
    let k = KeyCombo::new;
    Some(match s {
        S::Undo => k("z", true, false, false),
        S::Redo => k("z", true, true, false),
        S::Copy => k("c", true, false, false),
        S::Paste => k("v", true, false, false),
        S::CopyAnimationLayer => k("c", true, true, false),
        S::SelectAllLayers => k("a", true, false, false),
        S::Delete => k("delete", false, false, false),
        S::Duplicate => k("d", true, false, false),
        S::AddDrawing => k("a", false, true, false),
        S::DuplicateDrawing => k("d", false, true, false),
        S::ExtendDrawing => k("e", false, true, false),
        S::PreviousFrame => k(",", false, false, false),
        S::NextFrame => k(".", false, false, false),
        S::PreviousDrawing => k(",", false, true, false),
        S::NextDrawing => k(".", false, true, false),
        S::PlayPause => k("space", false, false, false),
        S::Tool { tool } => k(
            match tool {
                Tool::Pointer => "v",
                Tool::Selection => "m",
                Tool::Brush => "b",
                Tool::Eraser => "e",
                Tool::Smudge => "s",
                Tool::Fill => "g",
                Tool::Pipette => "i",
                Tool::Text => "t",
                Tool::Path => "p",
                // the bone and mesh tools have no key: each is picked from its own bar
                Tool::Bone | Tool::Mesh => "",
            },
            false,
            false,
            false,
        ),
        S::SmallerBrush => k("[", false, false, false),
        S::LargerBrush => k("]", false, false, false),
        S::WeakerBrush => k("[", false, true, false),
        S::StrongerBrush => k("]", false, true, false),
        S::Export => k("e", true, false, false),
        S::Settings => k(",", true, false, false),
        S::Library => k("l", false, false, true),
        S::DrawingGuides => k("g", false, false, true),
        S::Ruler => k("r", false, false, true),
        S::EditDrawingGuides => k("g", false, true, true),
        S::Fullscreen => k("f", false, false, false),
        S::FirstFrame => k(",", true, false, true),
        S::LastFrame => k(".", true, false, true),
        S::ColourPicker => k("c", false, false, true),
        S::Timeline => k("t", false, false, true),
        S::DrawingLayerList => k("d", false, false, true),
        S::Properties => k("p", false, false, true),
        S::CloseMenu => k("escape", false, false, false),
        S::ZoomIn => k("=", true, false, false),
        S::ZoomOut => k("-", true, false, false),
        S::ZoomToFit => k("0", true, false, false),
        S::RotateClockwise => k("=", false, false, true),
        S::RotateAnticlockwise => k("-", false, false, true),
        S::FlipCanvasX => k("h", false, false, true),
        S::FlipCanvasY => k("v", false, false, true),
        S::MoveLeft => k("left", false, false, false),
        S::MoveRight => k("right", false, false, false),
        S::MoveUp => k("up", false, false, false),
        S::MoveDown => k("down", false, false, false),
        S::MoveLeftFar => k("left", false, true, false),
        S::MoveRightFar => k("right", false, true, false),
        S::MoveUpFar => k("up", false, true, false),
        S::MoveDownFar => k("down", false, true, false),
        // beside the zoom keys, with shift (they zoom the canvas)
        S::LargerInterface => k("=", true, true, false),
        S::SmallerInterface => k("-", true, true, false),
        S::AutomaticInterface => k("0", true, true, false),
        _ => return None,
    })
}

/// The shortcuts that had no keys at first before the keymap's second version: an older file's
/// empty entry for one of them means nothing was chosen, so it takes its keys now.
fn keyless_in_first_version(s: Shortcut) -> bool {
    use Shortcut as S;
    matches!(
        s,
        S::FirstFrame
            | S::LastFrame
            | S::ColourPicker
            | S::Timeline
            | S::DrawingLayerList
            | S::Properties
            | S::CloseMenu
            | S::ZoomIn
            | S::ZoomOut
            | S::ZoomToFit
            | S::RotateClockwise
            | S::RotateAnticlockwise
            | S::FlipCanvasX
            | S::FlipCanvasY
            | S::MoveLeft
            | S::MoveRight
            | S::MoveUp
            | S::MoveDown
            | S::MoveLeftFar
            | S::MoveRightFar
            | S::MoveUpFar
            | S::MoveDownFar
    )
}

/// The keymap's version in the settings file.
const KEYMAP_VERSION: i64 = 2;

/// Which keys each shortcut has.
#[derive(Clone, Debug, PartialEq)]
pub struct Keymap {
    keys: Vec<(Shortcut, Option<KeyCombo>)>,
}

impl Default for Keymap {
    fn default() -> Keymap {
        Keymap { keys: all().into_iter().map(|s| (s, default_combo(s))).collect() }
    }
}

impl Keymap {
    /// The keys of `s`, if any.
    pub fn combo(&self, s: Shortcut) -> Option<&KeyCombo> {
        self.keys.iter().find(|(x, _)| *x == s).and_then(|(_, c)| c.as_ref())
    }

    /// The shortcut `combo` runs.
    pub fn shortcut(&self, combo: &KeyCombo) -> Option<Shortcut> {
        self.keys.iter().find(|(_, c)| c.as_ref() == Some(combo)).map(|(s, _)| *s)
    }

    /// Gives `s` the keys `combo` as Settings › Keyboard records them: refused (naming the
    /// shortcut that holds them) when another shortcut has them already.
    pub fn record(&mut self, s: Shortcut, combo: KeyCombo) -> Result<bool, Shortcut> {
        match self.shortcut(&combo) {
            Some(other) if other != s => Err(other),
            _ => Ok(self.set(s, Some(combo))),
        }
    }

    /// Gives `s` the keys `combo` (none clears them); another shortcut holding the same keys
    /// loses them. True when anything changed.
    pub fn set(&mut self, s: Shortcut, combo: Option<KeyCombo>) -> bool {
        let mut changed = false;
        if let Some(c) = &combo {
            for (x, held) in &mut self.keys {
                if *x != s && held.as_ref() == Some(c) {
                    *held = None;
                    changed = true;
                }
            }
        }
        if let Some((_, held)) = self.keys.iter_mut().find(|(x, _)| *x == s)
            && *held != combo
        {
            *held = combo;
            changed = true;
        }
        changed
    }

    /// Whether `s` has keys other than its first ones (none among them).
    pub fn custom(&self, s: Shortcut) -> bool {
        self.combo(s) != default_combo(s).as_ref()
    }

    /// A shortcut row's clear button (Settings › Keyboard): keys of its own give way to its first
    /// keys, and its first keys to none. Refused (with the first keys and the shortcut holding
    /// them) when another shortcut has its first keys now. True when anything changed.
    pub fn clear(&mut self, s: Shortcut) -> Result<bool, (KeyCombo, Shortcut)> {
        match default_combo(s).filter(|_| self.custom(s)) {
            Some(first) => self.record(s, first.clone()).map_err(|other| (first, other)),
            None => Ok(self.set(s, None)),
        }
    }

    pub(crate) fn from_json(v: &Value) -> Keymap {
        let mut map = Keymap::default();
        let Some(obj) = v.as_object() else { return map };
        let first = obj.get("v").and_then(Value::as_i64).is_none_or(|v| v < KEYMAP_VERSION);
        let mut given = Vec::new();
        for (s, held) in &mut map.keys {
            match obj.get(&file_key(*s)) {
                // an older file wrote every shortcut, those without keys as empty entries
                Some(Value::Null) | None if first && keyless_in_first_version(*s) => given.push(*s),
                Some(Value::Null) => *held = None,
                Some(c) => {
                    let key = c.get("key").and_then(Value::as_str).filter(|k| !k.is_empty()).map(key_name);
                    // (a modifier taken for the key, as a version recorded Ctrl by itself: as if
                    // the shortcut had never been given keys)
                    if key.as_deref().is_some_and(is_modifier) {
                        given.push(*s);
                    } else if let Some(key) = key {
                        let flag = |name: &str| c.get(name).and_then(Value::as_bool).unwrap_or(false);
                        *held = Some(KeyCombo::new(&key, flag("command"), flag("shift"), flag("alt")));
                    }
                }
                // a shortcut newer than the file takes its keys, unless another holds them there
                None => given.push(*s),
            }
        }
        // keys given at first since an older file was written that another shortcut holds there
        // stay with it
        for s in given {
            let Some(c) = map.combo(s).cloned() else { continue };
            let clash = map.keys.iter().any(|(x, h)| *x != s && h.as_ref() == Some(&c));
            if clash && let Some((_, held)) = map.keys.iter_mut().find(|(x, _)| *x == s) {
                *held = None;
            }
        }
        map
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut obj = Map::new();
        for (s, held) in &self.keys {
            let v = held
                .as_ref()
                .map_or(Value::Null, |c| json!({"key": c.key, "command": c.command, "shift": c.shift, "alt": c.alt}));
            obj.insert(file_key(*s), v);
        }
        obj.insert("v".into(), json!(KEYMAP_VERSION));
        Value::Object(obj)
    }
}

/// Whether `s` works while the crop tool is in hand: the view's zoom, undo and redo (the crop's
/// own steps), fullscreen and Close Menu. Tools, the colour picker, panels, pages and edits wait
/// until the crop is put down.
pub fn works_while_cropping(s: Shortcut) -> bool {
    matches!(
        s,
        Shortcut::Undo
            | Shortcut::Redo
            | Shortcut::ZoomIn
            | Shortcut::ZoomOut
            | Shortcut::ZoomToFit
            | Shortcut::Fullscreen
            | Shortcut::CloseMenu
    )
}

/// The shortcut for `key` with the modifiers held, by the keys each has at first.
#[uniffi::export]
pub fn shortcut_for(key: String, command: bool, shift: bool, alt: bool) -> Option<Shortcut> {
    Keymap::default().shortcut(&KeyCombo { key: key_name(&key), command, shift, alt })
}

/// How far one press of the strength keys moves its slider.
pub const STRENGTH_STEP: f32 = 0.05;
/// The size keys' steps in pixels: below each size (the bigger key) or up to it (the smaller),
/// the step; past the last, [`LAST_SIZE_STEP`].
pub const SIZE_STEPS: [(f32, f32); 5] = [(10.0, 1.0), (50.0, 5.0), (100.0, 10.0), (200.0, 25.0), (300.0, 50.0)];
pub const LAST_SIZE_STEP: f32 = 100.0;
/// How much one press of the zoom keys zooms in and out, and of the rotate keys turns (radians).
pub const ZOOM_IN: f32 = 1.2;
pub const ZOOM_OUT: f32 = 0.8;
pub const ROTATE_STEP: f32 = std::f32::consts::PI / 12.0;
/// How far the arrow keys move what the transform tool holds (pixels), and with shift.
pub const MOVE_STEP: f32 = 1.0;
pub const MOVE_STEP_FAR: f32 = 10.0;

/// A brush `px` pixels across after one press of the bigger (`up`) or smaller size key.
pub fn size_step(px: f32, up: bool) -> f32 {
    let step = SIZE_STEPS
        .iter()
        .find(|(edge, _)| if up { px < *edge } else { px <= *edge })
        .map_or(LAST_SIZE_STEP, |(_, s)| *s);
    if up { px + step } else { px - step }
}

/// Which way an arrow key's shortcut moves: across and down, one each.
fn arrow(s: Shortcut) -> (f32, f32) {
    use Shortcut as S;
    match s {
        S::MoveLeft | S::MoveLeftFar => (-1.0, 0.0),
        S::MoveRight | S::MoveRightFar => (1.0, 0.0),
        S::MoveUp | S::MoveUpFar => (0.0, -1.0),
        S::MoveDown | S::MoveDownFar => (0.0, 1.0),
        _ => (0.0, 0.0),
    }
}

/// What `shortcut` does that a locked (or hidden) layer or row refuses.
fn locked_action(e: &Editor, shortcut: Shortcut) -> Option<Action> {
    match shortcut {
        Shortcut::AddDrawing | Shortcut::ExtendDrawing => Some(Action::OnRows),
        Shortcut::DuplicateDrawing => Some(Action::DuplicateDrawing),
        Shortcut::AddDrawingLayer => Some(Action::OnRow),
        Shortcut::Delete => Some(Action::Trash(e.trash_effect_anywhere())),
        _ => None,
    }
}

/// The person's `shortcut` at time `now`: as [`run`], but what a locked or hidden layer or row
/// refuses asks to unlock (or show) it instead.
pub fn press(e: &mut Editor, shortcut: Shortcut, now: f64) -> bool {
    if let Shortcut::Tool { tool } = shortcut {
        e.take_tool(tool, false);
        return true;
    }
    if locked_action(e, shortcut).is_some_and(|a| e.refuse_action(a)) {
        return false;
    }
    run(e, shortcut, now)
}

/// Runs `shortcut` at time `now`; false for what the interface does itself (menus, panels,
/// fullscreen, closing the top menu) or what can't be done yet.
pub fn run(e: &mut Editor, shortcut: Shortcut, now: f64) -> bool {
    use tooncraft_engine::geom::Vec2;
    let vp = e.viewport();
    let [l, t, r, b] = vp.insets;
    let centre = Vec2::new(l + (vp.width - l - r) / 2.0, t + (vp.height - t - b) / 2.0);
    match shortcut {
        Shortcut::Undo => e.undo(),
        Shortcut::Redo => e.redo(),
        Shortcut::Copy => e.keyboard_copy(),
        Shortcut::Paste => e.paste(),
        Shortcut::CopyAnimationLayer => e.copy_chosen_rows(),
        // copy, then paste: the selected layer (or what is selected on it, or the selected group of
        // rows) again
        Shortcut::Duplicate => e.keyboard_copy() && e.paste(),
        Shortcut::AddDrawing => e.add_drawing(),
        Shortcut::DuplicateDrawing => e.duplicate_drawing(),
        Shortcut::ExtendDrawing => e.extend_drawing(),
        Shortcut::AddAnimationLayer => e.add_layer(),
        Shortcut::AddDrawingLayer => e.add_drawing_layer(),
        Shortcut::PreviousFrame => {
            e.previous_frame();
            true
        }
        Shortcut::NextFrame => {
            e.next_frame();
            true
        }
        Shortcut::PreviousDrawing => e.previous_drawing(),
        Shortcut::NextDrawing => e.next_drawing(),
        Shortcut::FirstFrame => {
            e.go_to_frame(1);
            true
        }
        Shortcut::LastFrame => {
            e.go_to_last_frame();
            true
        }
        Shortcut::Tool { tool } => {
            e.pick_tool(tool);
            true
        }
        Shortcut::SmallerBrush | Shortcut::LargerBrush => {
            let px = size_step(e.brush_size_px().round(), shortcut == Shortcut::LargerBrush);
            e.set_brush_size_px(px);
            true
        }
        Shortcut::WeakerBrush | Shortcut::StrongerBrush => {
            let step = if shortcut == Shortcut::StrongerBrush { STRENGTH_STEP } else { -STRENGTH_STEP };
            e.set_brush_strength(e.brush_strength() + step);
            true
        }
        Shortcut::MoveLeft | Shortcut::MoveRight | Shortcut::MoveUp | Shortcut::MoveDown => {
            let (dx, dy) = arrow(shortcut);
            e.nudge(dx * MOVE_STEP, dy * MOVE_STEP)
        }
        Shortcut::MoveLeftFar | Shortcut::MoveRightFar | Shortcut::MoveUpFar | Shortcut::MoveDownFar => {
            let (dx, dy) = arrow(shortcut);
            e.nudge(dx * MOVE_STEP_FAR, dy * MOVE_STEP_FAR)
        }
        Shortcut::Timeline => {
            e.set_timeline_expanded(!e.timeline_expanded());
            true
        }
        Shortcut::PlayPause => {
            e.play_pause(now);
            true
        }
        Shortcut::ZoomIn | Shortcut::ZoomOut => {
            let scale = if shortcut == Shortcut::ZoomIn { ZOOM_IN } else { ZOOM_OUT };
            e.gesture(centre, Vec2::ZERO, scale, 0.0);
            true
        }
        Shortcut::ZoomToFit => {
            e.fit();
            true
        }
        Shortcut::RotateClockwise | Shortcut::RotateAnticlockwise => {
            let turn = if shortcut == Shortcut::RotateClockwise { ROTATE_STEP } else { -ROTATE_STEP };
            e.gesture(centre, Vec2::ZERO, 1.0, turn);
            true
        }
        Shortcut::FlipCanvasX | Shortcut::FlipCanvasY => {
            e.flip_canvas(shortcut == Shortcut::FlipCanvasX);
            true
        }
        Shortcut::DrawingGuides => e.toggle_guides(),
        Shortcut::Ruler => e.toggle_ruler(),
        // the interface shows the Properties column for the page
        Shortcut::EditDrawingGuides => {
            e.edit_guides();
            true
        }
        Shortcut::SelectAllLayers => e.select_all_layers(),
        Shortcut::Delete => e.quick_delete(),
        // the selected row's and the selected drawing layer's eye and lock, turned over
        Shortcut::AnimationLayerVisibility | Shortcut::AnimationLayerLock => {
            let row = e.selected_layer();
            let Some((visible, locked)) = e.clip().and_then(|c| c.layers.get(row)).map(|r| (r.visible, r.locked))
            else {
                return false;
            };
            if shortcut == Shortcut::AnimationLayerVisibility {
                e.set_layer_visible(row, !visible)
            } else {
                e.set_layer_locked(row, !locked)
            }
        }
        Shortcut::DrawingLayerVisibility | Shortcut::DrawingLayerLock => {
            let at = e.selected_drawing_layer();
            let Some((visible, locked)) =
                e.current_drawing().and_then(|d| d.layers.get(at)).map(|l| (l.visible, l.locked))
            else {
                return false;
            };
            if shortcut == Shortcut::DrawingLayerVisibility {
                e.set_drawing_layer_visible(at, !visible)
            } else {
                e.set_drawing_layer_locked(at, !locked)
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Viewport;
    use tooncraft_engine::project::Project;

    #[test]
    fn the_default_keys_map_to_their_commands() {
        let k = |key: &str, command, shift| shortcut_for(key.to_owned(), command, shift, false);
        assert_eq!(k("z", true, false), Some(Shortcut::Undo));
        assert_eq!(k("z", true, true), Some(Shortcut::Redo));
        assert_eq!(k("z", false, false), None);
        assert_eq!(k("a", false, true), Some(Shortcut::AddDrawing));
        assert_eq!(k("e", false, false), Some(Shortcut::Tool { tool: Tool::Eraser }));
        assert_eq!(k("e", false, true), Some(Shortcut::ExtendDrawing));
        assert_eq!(k(".", false, true), Some(Shortcut::NextDrawing));
        assert_eq!(k("Backspace", false, false), Some(Shortcut::Delete));
        assert_eq!(k(",", true, false), Some(Shortcut::Settings));
        assert_eq!(shortcut_for("b".to_owned(), false, false, true), None);
        assert_eq!(shortcut_for("g".to_owned(), false, true, true), Some(Shortcut::EditDrawingGuides));
    }

    #[test]
    fn the_clear_button_gives_custom_keys_back_their_first_and_takes_first_keys_off() {
        let mut map = Keymap::default();
        let copy = Some(KeyCombo::new("c", true, false, false));
        assert!(!map.custom(Shortcut::Copy));
        // keys of its own: the first keys come back
        assert_eq!(map.record(Shortcut::Copy, KeyCombo::new("k", false, false, false)), Ok(true));
        assert!(map.custom(Shortcut::Copy));
        assert_eq!(map.clear(Shortcut::Copy), Ok(true));
        assert_eq!(map.combo(Shortcut::Copy), copy.as_ref());
        assert!(!map.custom(Shortcut::Copy));
        // its first keys: none, and that is its own again (a second tap brings them back)
        assert_eq!(map.clear(Shortcut::Copy), Ok(true));
        assert_eq!(map.combo(Shortcut::Copy), None);
        assert!(map.custom(Shortcut::Copy));
        assert_eq!(map.clear(Shortcut::Copy), Ok(true));
        assert_eq!(map.combo(Shortcut::Copy), copy.as_ref());
        // a shortcut with no first keys loses its own
        let n = KeyCombo::new("n", false, false, true);
        assert_eq!(map.record(Shortcut::AddAnimationLayer, n), Ok(true));
        assert_eq!(map.clear(Shortcut::AddAnimationLayer), Ok(true));
        assert_eq!(map.combo(Shortcut::AddAnimationLayer), None);
        assert!(!map.custom(Shortcut::AddAnimationLayer));
        // first keys another shortcut holds now are refused, naming it; nothing changes
        map.set(Shortcut::Copy, None);
        let c = copy.clone().expect("keys");
        assert_eq!(map.record(Shortcut::Paste, c.clone()), Ok(true));
        assert_eq!(map.clear(Shortcut::Copy), Err((c.clone(), Shortcut::Paste)));
        assert_eq!((map.combo(Shortcut::Copy), map.combo(Shortcut::Paste)), (None, Some(&c)));
    }

    #[test]
    fn only_the_view_undo_and_close_keys_work_while_cropping() {
        assert!(works_while_cropping(Shortcut::Undo) && works_while_cropping(Shortcut::ZoomIn));
        assert!(!works_while_cropping(Shortcut::ColourPicker));
        assert!(!works_while_cropping(Shortcut::Tool { tool: Tool::Pipette }));
        assert!(!works_while_cropping(Shortcut::Tool { tool: Tool::Brush }));
        assert!(!works_while_cropping(Shortcut::RotateClockwise));
    }

    #[test]
    fn the_keys_show_as_settings_lists_them() {
        let map = Keymap::default();
        let text = |s| map.combo(s).map(|c| c.text_in(false));
        assert_eq!(text(Shortcut::Undo).as_deref(), Some("\u{2318}Z"));
        assert_eq!(text(Shortcut::Redo).as_deref(), Some("\u{21E7}\u{2318}Z"));
        assert_eq!(text(Shortcut::EditDrawingGuides).as_deref(), Some("\u{2325}\u{21E7}G"));
        assert_eq!(text(Shortcut::PreviousDrawing).as_deref(), Some("\u{21E7},"));
        assert_eq!(text(Shortcut::WeakerBrush).as_deref(), Some("{"));
        assert_eq!(text(Shortcut::Delete).as_deref(), Some("\u{232B}"));
        assert_eq!(text(Shortcut::AddAnimationLayer), None);
        // on Windows and Linux in the words their keyboards say
        let words = |s| map.combo(s).map(|c| c.text_in(true));
        assert_eq!(words(Shortcut::Undo).as_deref(), Some("Ctrl+Z"));
        assert_eq!(words(Shortcut::Redo).as_deref(), Some("Ctrl+Shift+Z"));
        assert_eq!(words(Shortcut::EditDrawingGuides).as_deref(), Some("Alt+Shift+G"));
        assert_eq!(words(Shortcut::WeakerBrush).as_deref(), Some("Shift+["));
        assert_eq!(words(Shortcut::Delete).as_deref(), Some("Delete"));
        assert_eq!(KeyCombo::new("k", true, true, true).text_in(true), "Ctrl+Alt+Shift+K");
        let here = cfg!(any(target_os = "windows", target_os = "linux"));
        for s in all() {
            let Some(c) = map.combo(s) else { continue };
            assert_eq!(c.text(), c.text_in(here), "{s:?}");
            assert!(!c.text_in(true).contains(['\u{2318}', '\u{21E7}', '\u{2325}', '\u{232B}']), "{s:?}");
        }
        assert_eq!(all().len(), 67);
        let unique: std::collections::HashSet<_> = all().into_iter().collect();
        assert_eq!(unique.len(), 67);
        let keys: std::collections::HashSet<_> = all().into_iter().map(file_key).collect();
        assert_eq!(keys.len(), 67);
    }

    #[test]
    fn the_first_keys_are_the_reference_tables() {
        let k = |key: &str, command, shift, alt| shortcut_for(key.to_owned(), command, shift, alt);
        assert_eq!(k("left", false, false, false), Some(Shortcut::MoveLeft));
        assert_eq!(k("ArrowDown", false, true, false), Some(Shortcut::MoveDownFar));
        assert_eq!(k("Escape", false, false, false), Some(Shortcut::CloseMenu));
        assert_eq!(k("equals", true, false, false), Some(Shortcut::ZoomIn));
        assert_eq!(k("minus", true, false, false), Some(Shortcut::ZoomOut));
        assert_eq!(k("0", true, false, false), Some(Shortcut::ZoomToFit));
        assert_eq!(k("=", false, false, true), Some(Shortcut::RotateClockwise));
        assert_eq!(k("-", false, false, true), Some(Shortcut::RotateAnticlockwise));
        assert_eq!(k("h", false, false, true), Some(Shortcut::FlipCanvasX));
        assert_eq!(k("v", false, false, true), Some(Shortcut::FlipCanvasY));
        assert_eq!(k(",", true, false, true), Some(Shortcut::FirstFrame));
        assert_eq!(k(".", true, false, true), Some(Shortcut::LastFrame));
        assert_eq!(k("c", false, false, true), Some(Shortcut::ColourPicker));
        assert_eq!(k("t", false, false, true), Some(Shortcut::Timeline));
        assert_eq!(k("d", false, false, true), Some(Shortcut::DrawingLayerList));
        assert_eq!(k("p", false, false, true), Some(Shortcut::Properties));
        // no two shortcuts start with the same keys
        let map = Keymap::default();
        let combos: Vec<KeyCombo> = all().into_iter().filter_map(|s| map.combo(s).cloned()).collect();
        let unique: std::collections::HashSet<_> = combos.iter().cloned().collect();
        assert_eq!(unique.len(), combos.len());
        // the steps
        let ups: Vec<f32> = [1.0, 9.0, 10.0, 49.0, 50.0, 99.0, 100.0, 199.0, 200.0, 299.0, 300.0, 400.0]
            .into_iter()
            .map(|px| size_step(px, true))
            .collect();
        assert_eq!(ups, vec![2.0, 10.0, 15.0, 54.0, 60.0, 109.0, 125.0, 224.0, 250.0, 349.0, 400.0, 500.0]);
        let downs: Vec<f32> = [2.0, 10.0, 11.0, 50.0, 51.0, 100.0, 101.0, 200.0, 201.0, 300.0, 301.0, 400.0]
            .into_iter()
            .map(|px| size_step(px, false))
            .collect();
        assert_eq!(downs, vec![1.0, 9.0, 6.0, 45.0, 41.0, 90.0, 76.0, 175.0, 151.0, 250.0, 201.0, 300.0]);
    }

    #[test]
    fn an_older_settings_files_empty_entries_take_the_keys_given_since() {
        // an older file wrote every shortcut, those without keys empty
        let old = json!({"ZoomIn": null, "Undo": null, "AddAnimationLayer": {"key": "c", "alt": true}});
        let m = Keymap::from_json(&old);
        assert_eq!(m.combo(Shortcut::ZoomIn), Keymap::default().combo(Shortcut::ZoomIn));
        assert_eq!(m.combo(Shortcut::Undo), None);
        // keys given since that the file gave another shortcut stay with it
        assert_eq!(m.combo(Shortcut::ColourPicker), None);
        assert_eq!(m.shortcut(&KeyCombo::new("c", false, false, true)), Some(Shortcut::AddAnimationLayer));
        // a file of this version keeps an empty entry empty
        let mut cleared = Keymap::default();
        cleared.set(Shortcut::ZoomIn, None);
        let back = Keymap::from_json(&cleared.to_json());
        assert_eq!(back.combo(Shortcut::ZoomIn), None);
        assert_eq!(back, cleared);
    }

    #[test]
    fn recorded_keys_another_shortcut_has_are_refused() {
        let mut map = Keymap::default();
        let z = KeyCombo::new("z", true, false, false);
        assert_eq!(map.record(Shortcut::AddAnimationLayer, z.clone()), Err(Shortcut::Undo));
        assert_eq!(map.shortcut(&z), Some(Shortcut::Undo));
        assert_eq!(map.record(Shortcut::Undo, z.clone()), Ok(false));
        assert_eq!(map.record(Shortcut::AddAnimationLayer, KeyCombo::new("n", false, false, true)), Ok(true));
    }

    #[test]
    fn the_arrows_move_what_the_transform_tool_holds_and_the_timeline_key_folds_it() {
        let mut p = Project::new("t", 100, 100, 24);
        p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(40, 40, 1, 1, &[0, 0, 0, 255]);
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 200.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        let at = |e: &Editor| e.transform_values().map(|v| (v.x, v.y));
        let start = at(&e).unwrap_or_default();
        // not with another tool in hand
        assert!(!run(&mut e, Shortcut::MoveRight, 0.0));
        run(&mut e, Shortcut::Tool { tool: Tool::Pointer }, 0.0);
        assert!(run(&mut e, Shortcut::MoveRight, 0.0));
        assert!(run(&mut e, Shortcut::MoveDownFar, 0.0));
        assert_eq!(at(&e), Some((start.0 + 1.0, start.1 + 10.0)));
        // each press one undo step (nothing on an empty frame: no box shows there)
        assert!(run(&mut e, Shortcut::AddDrawing, 0.0));
        assert!(!run(&mut e, Shortcut::MoveRight, 0.0));
        e.undo();
        e.undo();
        assert_eq!(at(&e), Some((start.0 + 1.0, start.1)));
        // a canvas flipped across: right on the screen is left on the page
        e.flip_canvas(true);
        assert!(run(&mut e, Shortcut::MoveRightFar, 0.0));
        assert_eq!(at(&e), Some((start.0 - 9.0, start.1)));
        // the timeline key folds and unfolds the timeline
        let open = e.timeline_expanded();
        assert!(run(&mut e, Shortcut::Timeline, 0.0));
        assert_eq!(e.timeline_expanded(), !open);
        // the strength keys step by a twentieth
        let s = e.brush_strength();
        run(&mut e, Shortcut::Tool { tool: Tool::Brush }, 0.0);
        let s2 = e.brush_strength();
        run(&mut e, Shortcut::WeakerBrush, 0.0);
        assert!((e.brush_strength() - (s2 - STRENGTH_STEP).max(0.0)).abs() < 1e-6, "{s} {s2}");
        // the panels' keys and Close Menu are the interface's
        assert!(!run(&mut e, Shortcut::CloseMenu, 0.0));
        assert!(!run(&mut e, Shortcut::Properties, 0.0));
    }

    #[test]
    fn the_visibility_and_lock_keys_turn_the_row_and_the_layer_over() {
        let mut e = Editor::new(Project::new("t", 100, 100, 24));
        assert!(run(&mut e, Shortcut::AddDrawing, 0.0));
        let row = |e: &Editor| e.clip().map(|c| (c.layers[0].visible, c.layers[0].locked)).unwrap();
        let layer = |e: &Editor| e.current_drawing().map(|d| (d.layers[0].visible, d.layers[0].locked)).unwrap();
        assert!(run(&mut e, Shortcut::AnimationLayerVisibility, 0.0));
        assert_eq!(row(&e), (false, false));
        assert!(run(&mut e, Shortcut::AnimationLayerLock, 0.0));
        assert_eq!(row(&e), (false, true));
        assert!(run(&mut e, Shortcut::AnimationLayerVisibility, 0.0));
        assert!(run(&mut e, Shortcut::AnimationLayerLock, 0.0));
        assert_eq!(row(&e), (true, false));
        assert!(run(&mut e, Shortcut::DrawingLayerVisibility, 0.0));
        assert!(run(&mut e, Shortcut::DrawingLayerLock, 0.0));
        assert_eq!(layer(&e), (false, true));
        // each one undo step
        assert!(e.undo());
        assert_eq!(layer(&e), (false, false));
    }

    #[test]
    fn keys_can_be_changed_cleared_and_kept() {
        let mut map = Keymap::default();
        let b = KeyCombo::new("b", false, false, false);
        // taking the brush's key from it
        assert!(map.set(Shortcut::AddAnimationLayer, Some(b.clone())));
        assert_eq!(map.shortcut(&b), Some(Shortcut::AddAnimationLayer));
        assert_eq!(map.combo(Shortcut::Tool { tool: Tool::Brush }), None);
        assert!(map.set(Shortcut::Undo, None));
        assert!(!map.set(Shortcut::Undo, None));
        let back = Keymap::from_json(&map.to_json());
        assert_eq!(back, map);
        // an unreadable entry keeps its default
        let odd = json!({"Redo": {"key": 4}, "Undo": null});
        let m = Keymap::from_json(&odd);
        assert_eq!(m.combo(Shortcut::Redo), Keymap::default().combo(Shortcut::Redo));
        assert_eq!(m.combo(Shortcut::Undo), None);
    }

    /// A version took Ctrl, pressed on the way to Ctrl+Y, for the key, and kept it so: such keys
    /// are read as never given (the first keys again, or none where another shortcut has those).
    #[test]
    fn keys_kept_as_a_modifier_alone_are_read_as_never_given() {
        for key in ["controlleft", "ControlRight", "shiftleft", "altleft", "superright", "ctrl", "capslock"] {
            let kept = json!({"v": 2, "Redo": {"key": key, "command": true, "shift": false, "alt": false}});
            assert_eq!(Keymap::from_json(&kept), Keymap::default(), "{key}");
        }
        // its first keys given to another shortcut meanwhile: they stay there
        let kept = json!({
            "v": 2,
            "Undo": {"key": "z", "command": true, "shift": true, "alt": false},
            "Redo": {"key": "controlleft", "command": true, "shift": false, "alt": false},
        });
        let map = Keymap::from_json(&kept);
        assert_eq!(map.combo(Shortcut::Redo), None);
        assert_eq!(map.combo(Shortcut::Undo), Some(&KeyCombo::new("z", true, true, false)));
        // the keys that can be a shortcut's are none of them
        for key in ["left", "right", "a", "delete", "space", "f1", "shift+", "home", "end", "insert"] {
            assert!(!is_modifier(key), "{key}");
        }
    }

    #[test]
    fn shortcuts_run_the_editor_commands() {
        let mut e = Editor::new(Project::new("t", 100, 100, 24));
        e.set_viewport(Viewport { width: 200.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        assert!(run(&mut e, Shortcut::AddDrawing, 0.0));
        assert!(run(&mut e, Shortcut::AddDrawing, 0.0));
        assert_eq!(e.frame(), 3);
        run(&mut e, Shortcut::PreviousDrawing, 0.0);
        assert_eq!(e.frame(), 2);
        run(&mut e, Shortcut::FirstFrame, 0.0);
        assert_eq!(e.frame(), 1);
        run(&mut e, Shortcut::LastFrame, 0.0);
        assert_eq!(e.frame(), 3);
        run(&mut e, Shortcut::Undo, 0.0);
        assert_eq!(e.timeline().rows[0].cells.len(), 2);
        let before = e.brush_size_px();
        run(&mut e, Shortcut::LargerBrush, 0.0);
        assert_eq!(e.brush_size_px(), size_step(before, true));
        run(&mut e, Shortcut::Tool { tool: Tool::Eraser }, 0.0);
        assert_eq!(e.tool(), Tool::Eraser);
        let zoom = e.view().zoom();
        run(&mut e, Shortcut::ZoomIn, 0.0);
        assert!((e.view().zoom() / zoom - ZOOM_IN).abs() < 1e-4);
        run(&mut e, Shortcut::ZoomToFit, 0.0);
        assert!((e.view().zoom() - zoom).abs() < 1e-4);
        run(&mut e, Shortcut::FlipCanvasX, 0.0);
        assert_eq!(e.flipped(), (true, false));
        assert!(!run(&mut e, Shortcut::Fullscreen, 0.0));
        // copy takes the layer (nothing selected) for paste, copy animation layer the row; duplicate
        // copies and pastes the layer
        assert!(run(&mut e, Shortcut::Copy, 0.0));
        assert!(run(&mut e, Shortcut::CopyAnimationLayer, 0.0));
        assert!(e.can_paste_rows() && !e.can_paste_layers());
        assert!(run(&mut e, Shortcut::Duplicate, 0.0));
        assert_eq!(e.drawing_layers().len(), 2);
    }
}
