//! The text tool's editing: the box over the text layer being edited with its two width handles,
//! the caret and the selection, typing, and the edit menu (Copy, Cut, Paste, Deselect, Select
//! All). Taps put a new text layer in, place the caret, select a word (two) or everything
//! (three); a drag inside the box moves the layer or selects (Settings' Drag in Text Tool); a
//! handle dragged sets the width the lines wrap to.

use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::{DrawingLayer, Id};
use tooncraft_engine::text::layout::{TextLayout, characters};

use super::transform::GizmoPoint;
use super::{Editor, Snapshot, Tool};
use crate::editor::Step;
use crate::icons::Icon;

/// The width handles' discs (interface units) and how far round their middles a touch takes them.
pub const HANDLE: f32 = 16.0;
const HANDLE_REACH: f32 = 16.0;
/// The caret blinks: this long on, as long off.
pub const CARET_BLINK: f32 = 0.7;
/// The box's frame: its line's width and colour (0xAARRGGBB).
pub const FRAME_WIDTH: f32 = 1.0;
pub const FRAME_COLOUR: u32 = 0xFF00_0000;
/// The selection: its highlight (70 %), text being composed (40 %), the bars at its ends and their
/// knobs.
pub const HIGHLIGHT: u32 = 0xB38E_CDE8;
pub const MARKED: u32 = 0x668E_CDE8;
pub const BAR: u32 = 0xFF4D_9DBF;
pub const BAR_WIDTH: f32 = 2.5;
pub const KNOB_RADIUS: f32 = 6.0;
/// The caret's width, interface units.
pub const CARET_WIDTH: f32 = 1.0;
/// The edit menu: its width and its rows' height (interface units).
pub const MENU_WIDTH: f32 = 160.0;
pub const MENU_ROW: f32 = 33.0;
/// Two taps this near in time (seconds) and place (interface units) are one double tap.
const MULTI_TAP_TIME: f64 = 0.4;
const MULTI_TAP_REACH: f32 = 20.0;
/// A press moving this far (interface units) is a drag, not a tap.
const TAP_SLOP: f32 = 10.0;
/// What typing's changes in a row merge by into one undo step.
pub(super) const TYPING: &str = "text edit";

/// The notice when a trimmed text is typed into.
pub const TRIMMED: &str = "Text can be edited only where its End Trim is 100%";

/// The edit menu's items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TextMenuItem {
    Copy,
    Cut,
    Paste,
    Deselect,
    SelectAll,
}

impl TextMenuItem {
    /// The item's icon: two sheets, scissors, a clipboard, a crossed-out dashed square (Deselect),
    /// a dashed square (Select All).
    pub fn icon(self) -> Icon {
        match self {
            TextMenuItem::Copy => Icon::ActionCopy,
            TextMenuItem::Cut => Icon::ActionCut,
            TextMenuItem::Paste => Icon::ActionPaste,
            TextMenuItem::Deselect => Icon::ClearSelection,
            TextMenuItem::SelectAll => Icon::SelectRectangle,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TextMenuItem::Copy => "Copy",
            TextMenuItem::Cut => "Cut",
            TextMenuItem::Paste => "Paste",
            TextMenuItem::Deselect => "Deselect",
            TextMenuItem::SelectAll => "Select All",
        }
    }
}

/// Where the caret goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TextMove {
    Left,
    Right,
    Up,
    Down,
    LineStart,
    LineEnd,
    Start,
    End,
}

/// One rectangle on the screen (a selected line's highlight), its corners in turn.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TextQuad {
    pub corners: Vec<GizmoPoint>,
}

/// How far above the keyboard the box of the text typed into is kept (interface units; measured
/// 25 on the landscape screen).
pub const KEYBOARD_GAP: f32 = 25.0;

/// What the text tool shows over the layer being edited, interface units from the screen's top
/// left.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TextGizmo {
    /// The box's corners in turn (top left first), its frame drawn between them.
    pub frame: Vec<GizmoPoint>,
    /// The width handles: the middles of the left and right edges.
    pub handles: Vec<GizmoPoint>,
    /// The caret's top and bottom (none while characters are selected), and its colour (the
    /// text's; 0xAARRGGBB); whether it shows now (it blinks) and how many seconds until it next
    /// shows or hides.
    pub caret: Vec<GizmoPoint>,
    pub caret_colour: u32,
    pub caret_on: bool,
    pub caret_flip_in: f32,
    /// The selected characters' highlights, the composed ones', and the bars at the selection's
    /// ends (each a top and a bottom point).
    pub selection: Vec<TextQuad>,
    pub marked: Vec<TextQuad>,
    pub bars: Vec<GizmoPoint>,
    /// The edit menu when it is open, and where it points: the caret's middle, or where a tap on
    /// the selection was, on the top of the line it touched.
    pub menu: Vec<TextMenuItem>,
    pub menu_at: GizmoPoint,
}

/// The text being edited: its layer, the caret and the selection's other end (bytes of its
/// text), the part being composed by an input method, whether the edit menu is open and, when a
/// tap on the selection opened it, the box point it points at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TextEdit {
    pub layer: Id,
    pub caret: usize,
    pub anchor: usize,
    pub marked: Option<(usize, usize)>,
    pub menu: bool,
    pub menu_at: Option<Vec2>,
}

/// When the caret last moved (or the text changed), to blink from: what it was then and the time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CaretBlink {
    pub edit: TextEdit,
    pub length: usize,
    pub since: f64,
}

/// What the text tool's press does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PressKind {
    /// Not on the box: a tap puts a new text layer in.
    Outside,
    /// On the box of layer `layer`: a tap places the caret, a drag moves it or selects.
    Inside { layer: Id },
    /// A width handle (the left one or the right), from the box's width and the layer's place.
    Width { left: bool, width: f32, position: Vec2, back: Affine },
}

/// The text tool's press under way.
#[derive(Clone, Debug)]
pub(super) struct TextPress {
    pub from: Vec2,
    pub dragged: bool,
    pub kind: PressKind,
    pub before: Option<Snapshot>,
    pub changed: bool,
}

/// The last tap, to count taps in a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LastTap {
    pub at: Vec2,
    pub time: f64,
    pub count: u32,
}

/// The characters' starts in `s` and its end: where a caret can stand.
fn stops(s: &str) -> Vec<usize> {
    let mut v = characters(s);
    v.push(s.len());
    v
}

/// Byte `at` of `s` counted in UTF-16 units (as Android's text counts).
pub(crate) fn utf16_at(s: &str, at: usize) -> u32 {
    let at = at.min(s.len());
    s.char_indices().take_while(|(i, _)| *i < at).map(|(_, c)| c.len_utf16() as u32).sum()
}

/// The byte of `s` at `units` UTF-16 units from its start (inside a character: that character's
/// start; past the end: the end).
pub(crate) fn byte_at_utf16(s: &str, units: u32) -> usize {
    let mut counted = 0u32;
    for (i, c) in s.char_indices() {
        let next = counted + c.len_utf16() as u32;
        if next > units {
            return i;
        }
        counted = next;
    }
    s.len()
}

/// Where Up (`up`) or Down takes a caret at byte `at` of `s` (laid out as `laid`, caret places
/// `stops`): the same count of UTF-16 units from the start of the line above or below as from its
/// own line's start (logical places, so the same in lines of either direction), but at most to
/// before the last character that line holds (its hard break, the space it wrapped at, or for the
/// last line its last character), at a caret place at or before it. None from the first line up
/// or the last down.
fn line_above_or_below(s: &str, laid: &TextLayout, stops: &[usize], at: usize, up: bool) -> Option<usize> {
    let k = laid.caret_line(at);
    let j = if up { k.checked_sub(1)? } else { k + 1 };
    let (from, line) = (laid.lines.get(k)?, laid.lines.get(j)?);
    // a line holds its characters up to the next line's start: its break or the spaces it wrapped at
    let ends = laid.lines.get(j + 1).map_or(line.end, |l| l.start);
    let start = utf16_at(s, line.start);
    let column = utf16_at(s, at).saturating_sub(utf16_at(s, from.start));
    let room = utf16_at(s, ends).saturating_sub(start);
    let to = byte_at_utf16(s, start + column.min(room.saturating_sub(1)));
    Some(stops.iter().copied().rev().find(|&p| p <= to).unwrap_or(0).max(line.start))
}

/// What an input method sees of the text being edited, counted in UTF-16 units: the text, the
/// selection (its start may be after its end: the caret is the end) and the part being composed
/// (both -1 when none).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TextInputState {
    pub text: String,
    pub selection_start: u32,
    pub selection_end: u32,
    pub composing_start: i32,
    pub composing_end: i32,
}

/// The word round byte `at` of `s` (letters and digits), or the character there.
fn word_at(s: &str, at: usize) -> (usize, usize) {
    let is_word = |c: char| c.is_alphanumeric() || c == '\'' || c == '_';
    let at = at.min(s.len());
    let before = s.get(..at).unwrap_or_default();
    let after = s.get(at..).unwrap_or_default();
    let start = at - before.chars().rev().take_while(|c| is_word(*c)).map(char::len_utf8).sum::<usize>();
    let end = at + after.chars().take_while(|c| is_word(*c)).map(char::len_utf8).sum::<usize>();
    if start < end {
        return (start, end);
    }
    let next = stops(s).into_iter().find(|&p| p > at).unwrap_or(s.len());
    (at, next)
}

impl Editor {
    /// The text being edited and its layer's index, while the text tool is in hand and that layer
    /// is the selected one.
    pub(super) fn text_edit_index(&self) -> Option<(TextEdit, usize)> {
        let edit = self.text_edit?;
        if self.tool != Tool::Text {
            return None;
        }
        let i = self.selected_drawing_layer();
        let l = self.current_drawing()?.layers.get(i)?;
        (l.id == edit.layer && l.is_text() && l.visible).then_some((edit, i))
    }

    /// Whether a text is being edited (the keyboard shows; keys type into it).
    pub fn text_editing(&self) -> bool {
        self.text_edit_index().is_some()
    }

    /// The map from layer `i`'s box to the screen, and back.
    /// The keyboard now covers `cover` of the screen's height at its bottom (screen units; 0 when
    /// it is away): while a text is typed into, the canvas is panned up just far enough that the
    /// text's box ends `KEYBOARD_GAP` above the keyboard (never further than the box's top
    /// reaching the top bar), and stays panned when the keyboard goes (a pan like any other: the
    /// view is no longer the fitted one). Asked again as the text grows, it follows.
    pub fn set_keyboard_cover(&mut self, cover: f32) {
        self.keyboard = if cover.is_finite() { cover.max(0.0) } else { 0.0 };
        let lift = self.keyboard_lift_wanted();
        if lift > 1e-3 {
            self.glide = None;
            let m = Affine::translate(Vec2::new(0.0, -lift));
            self.view = tooncraft_engine::view::View::from_affine(self.view.to_screen().then(m));
            self.fitted = false;
            self.view_changed();
            self.changed();
        }
    }

    /// How far up the canvas has to pan for the keyboard: the text box's bottom past the
    /// keyboard's top less the gap, at most what keeps the box's top below the top bar; none while
    /// nothing is typed into or no keyboard shows.
    fn keyboard_lift_wanted(&self) -> f32 {
        if self.keyboard <= 0.0 {
            return 0.0;
        }
        let Some((_, i)) = self.text_edit_index() else { return 0.0 };
        let Some((to, _)) = self.box_to_screen(i) else { return 0.0 };
        let Some(laid) =
            self.current_drawing().and_then(|d| d.layers.get(i)).and_then(|l| l.text.as_ref()).map(|t| &t.laid)
        else {
            return 0.0;
        };
        let (w, h) = (laid.width.max(0.0), laid.height.max(0.0));
        let ys = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(x, y)| to.apply(Vec2::new(x, y)).y);
        let bottom = ys.iter().fold(f32::MIN, |a, &b| a.max(b));
        let top = ys.iter().fold(f32::MAX, |a, &b| a.min(b));
        let vp = self.viewport;
        let density = vp.density.max(1e-3);
        let over = bottom + KEYBOARD_GAP * density - (vp.height - self.keyboard);
        let room = (top - vp.insets[1]).max(0.0);
        over.clamp(0.0, room)
    }

    fn box_to_screen(&self, i: usize) -> Option<(Affine, Affine)> {
        let to = self.drawing_layer_world(i)?.then(self.view.to_screen());
        Some((to, to.inverse()?))
    }

    /// Starts editing layer `i` (selected) with the caret at byte `at` of its text.
    pub(super) fn begin_text_edit(&mut self, i: usize, at: usize) {
        let Some(l) = self.current_drawing().and_then(|d| d.layers.get(i)) else { return };
        let Some(t) = l.text.as_ref() else { return };
        let at = at.min(t.text.len());
        self.text_edit =
            Some(TextEdit { layer: l.id, caret: at, anchor: at, marked: None, menu: false, menu_at: None });
        self.select_drawing_layer(i);
        self.changed();
    }

    /// Stops editing (the keyboard goes).
    pub fn end_text_edit(&mut self) {
        if self.text_edit.take().is_some() {
            self.changed();
        }
    }

    /// The topmost visible text layer of the current drawing whose box holds screen point `at`.
    pub(super) fn text_layer_at(&self, at: Vec2) -> Option<usize> {
        let d = self.current_drawing()?;
        (0..d.layers.len()).find(|&i| {
            let Some(l) = d.layers.get(i).filter(|l| l.is_text() && l.visible && !l.locked) else { return false };
            let (Some(t), Some((_, back))) = (l.text.as_ref(), self.box_to_screen(i)) else { return false };
            let p = back.apply(at);
            let (w, h) = (t.laid.width.max(0.0), t.laid.height);
            let slack = 8.0 * self.viewport.density.max(1e-3) / self.view.to_screen().scale_factor().max(1e-6);
            p.x >= -slack && p.y >= -slack && p.x <= w + slack && p.y <= h + slack
        })
    }

    /// The text tool's press goes down at screen point `at`: on a width handle of the box being
    /// edited, on a text layer's box, or elsewhere.
    pub(super) fn text_begin(&mut self, at: Vec2) -> bool {
        let reach = HANDLE_REACH * self.reach_density();
        let mut kind = PressKind::Outside;
        if let Some((_, i)) = self.text_edit_index()
            && let Some((to, back)) = self.box_to_screen(i)
            && let Some(l) = self.current_drawing().and_then(|d| d.layers.get(i))
            && let Some(t) = l.text.as_ref()
        {
            let (w, h) = (t.laid.width, t.laid.height);
            for (left, x) in [(true, 0.0), (false, w)] {
                if to.apply(Vec2::new(x, h / 2.0)).distance(at) <= reach {
                    kind = PressKind::Width { left, width: w, position: l.transform.position, back };
                    break;
                }
            }
        }
        if kind == PressKind::Outside
            && let Some(i) = self.text_layer_at(at)
            && let Some(l) = self.current_drawing().and_then(|d| d.layers.get(i))
        {
            kind = PressKind::Inside { layer: l.id };
        }
        let before = matches!(kind, PressKind::Width { .. } | PressKind::Inside { .. }).then(|| self.snapshot());
        self.text_press = Some(TextPress { from: at, dragged: false, kind, before, changed: false });
        self.changed();
        true
    }

    /// The text tool's press moves to `at`: a handle sets the width; inside a box, a drag moves
    /// the layer or selects.
    pub(super) fn text_to(&mut self, at: Vec2) {
        let density = self.viewport.density.max(1e-3);
        let Some(press) = self.text_press.as_mut() else { return };
        if !press.dragged && press.from.distance(at) > TAP_SLOP * density {
            press.dragged = true;
            if let Some(e) = self.text_edit.as_mut() {
                e.menu = false;
            }
        }
        let Some(press) = self.text_press.as_mut() else { return };
        if !press.dragged {
            return;
        }
        let (from, kind) = (press.from, press.kind);
        match kind {
            PressKind::Width { left, width, position, back } => {
                let p = back.apply(at);
                let new_width = if left { width - p.x } else { p.x }.max(1.0);
                let i = self.selected_drawing_layer();
                let changed = self.edit_text_layer(i, |l| {
                    let Some(t) = l.text.as_mut() else { return false };
                    if t.wrap && t.width == new_width {
                        return false;
                    }
                    t.wrap = true;
                    t.width = new_width;
                    l.redraw();
                    if left {
                        // the right edge stays where it was
                        let m = l.transform.matrix();
                        l.transform.position =
                            position + (m.apply(Vec2::new(width - new_width, 0.0)) - m.apply(Vec2::ZERO));
                    }
                    true
                });
                if let Some(p) = self.text_press.as_mut() {
                    p.changed |= changed;
                }
            }
            PressKind::Inside { layer } => {
                let select = self.settings_text_drag_selects();
                let Some(i) = self.current_drawing().and_then(|d| d.layers.iter().position(|l| l.id == layer)) else {
                    return;
                };
                if select {
                    if self.text_edit_index().is_none_or(|(e, _)| e.layer != layer) {
                        let start = self.text_index_at(i, from);
                        self.begin_text_edit(i, start);
                    }
                    let start = self.text_index_at(i, from);
                    let end = self.text_index_at(i, at);
                    if let Some(e) = self.text_edit.as_mut() {
                        (e.anchor, e.caret, e.marked) = (start, end, None);
                    }
                    self.changed();
                } else {
                    // the layer follows the finger, in the space it sits in (its own transform
                    // undone from where it shows)
                    let Some((box_to_screen, _)) = self.box_to_screen(i) else { return };
                    let own = self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.transform.matrix());
                    let Some(screen_to_parent) =
                        own.and_then(|m| m.inverse()).and_then(|undo| undo.then(box_to_screen).inverse())
                    else {
                        return;
                    };
                    let shift = screen_to_parent.apply(at) - screen_to_parent.apply(from);
                    let changed = self.edit_text_layer(i, |l| {
                        if shift == Vec2::ZERO {
                            return false;
                        }
                        l.transform.position = l.transform.position + shift;
                        true
                    });
                    if let Some(p) = self.text_press.as_mut() {
                        p.changed |= changed;
                        p.from = at;
                    }
                }
            }
            PressKind::Outside => {}
        }
        self.changed();
    }

    /// The text tool's press comes up: a tap on a box places the caret (a second tap on the caret
    /// opens the edit menu; two taps in a row select a word, three everything); elsewhere it puts a
    /// new text layer in and edits it. A drag ends as one undo step.
    pub(super) fn text_end(&mut self) {
        let Some(press) = self.text_press.take() else { return };
        if press.dragged {
            if press.changed
                && let Some(before) = press.before
            {
                let i = self.selected_drawing_layer();
                self.edit_text_layer(i, |l| l.settle_pivot());
                self.settle_groups();
                self.record_step(Step::TextEdit, before);
                self.forget_symbol_pictures();
                self.merging = None;
            }
            self.changed();
            return;
        }
        let now = self.pen_time.unwrap_or(0.0);
        let density = self.viewport.density.max(1e-3);
        let count = match self.last_text_tap {
            Some(t) if now - t.time <= MULTI_TAP_TIME && t.at.distance(press.from) <= MULTI_TAP_REACH * density => {
                t.count + 1
            }
            _ => 1,
        };
        self.last_text_tap = Some(LastTap { at: press.from, time: now, count });
        match press.kind {
            PressKind::Inside { layer } => {
                let Some(i) = self.current_drawing().and_then(|d| d.layers.iter().position(|l| l.id == layer)) else {
                    return;
                };
                let at = self.text_index_at(i, press.from);
                let editing = self.text_edit_index().filter(|(e, _)| e.layer == layer).map(|(e, _)| e);
                match (editing, count) {
                    (Some(_), 3..) => self.text_select_all(),
                    (Some(_), 2) => {
                        let text = self.edited_text().unwrap_or_default();
                        let (a, b) = word_at(&text, at);
                        if let Some(e) = self.text_edit.as_mut() {
                            (e.anchor, e.caret, e.menu) = (a, b, false);
                        }
                    }
                    (Some(e), _) if e.caret == e.anchor && e.caret == at => {
                        if let Some(e) = self.text_edit.as_mut() {
                            (e.menu, e.menu_at) = (!e.menu, None);
                        }
                    }
                    // a tap on the selection opens the menu there, over the line it touched
                    (Some(e), _)
                        if e.caret != e.anchor && (e.caret.min(e.anchor)..e.caret.max(e.anchor)).contains(&at) =>
                    {
                        let place = self.text_tap_place(i, press.from, at);
                        if let Some(e) = self.text_edit.as_mut() {
                            (e.menu, e.menu_at) = (!e.menu, place);
                        }
                    }
                    (Some(_), _) => {
                        if let Some(e) = self.text_edit.as_mut() {
                            (e.anchor, e.caret, e.marked, e.menu) = (at, at, None, false);
                        }
                    }
                    (None, _) => self.begin_text_edit(i, at),
                }
            }
            PressKind::Outside => {
                self.end_text_edit();
                if self.add_text_layer(press.from) {
                    let i = self.selected_drawing_layer();
                    self.begin_text_edit(i, 0);
                }
            }
            PressKind::Width { .. } => {}
        }
        self.changed();
    }

    pub(super) fn text_cancel(&mut self) {
        if let Some(press) = self.text_press.take()
            && press.changed
            && let Some(before) = press.before
        {
            self.restore(before);
        }
    }

    pub(super) fn text_pressing(&self) -> bool {
        self.text_press.is_some()
    }

    /// Settings › Gestures › Drag in Text Tool is Create Selection.
    fn settings_text_drag_selects(&self) -> bool {
        self.text_drag_selects
    }

    /// Settings, Gestures, Drag in Text Tool: whether a drag in a text's box selects (else it
    /// moves the layer).
    pub fn set_text_drag_selects(&mut self, on: bool) {
        self.text_drag_selects = on;
    }

    /// Changes layer `i` of the current drawing by `f` (no undo step of its own); whether it did.
    fn edit_text_layer(&mut self, i: usize, f: impl FnOnce(&mut DrawingLayer) -> bool) -> bool {
        self.current_drawing_mut().and_then(|d| d.layers.get_mut(i)).is_some_and(f)
    }

    /// The caret place in layer `i`'s text nearest screen point `at`.
    fn text_index_at(&self, i: usize, at: Vec2) -> usize {
        let Some((_, back)) = self.box_to_screen(i) else { return 0 };
        let Some(t) = self.current_drawing().and_then(|d| d.layers.get(i)).and_then(|l| l.text.as_ref()) else {
            return 0;
        };
        t.laid.index_at(back.apply(at)).min(t.text.len())
    }

    /// Where a tap at screen point `at` (caret place `index`) on layer `i`'s box puts the menu:
    /// the tap's place across, the top of the line holding `index` (box units).
    fn text_tap_place(&self, i: usize, at: Vec2, index: usize) -> Option<Vec2> {
        let (_, back) = self.box_to_screen(i)?;
        let laid = &self.current_drawing()?.layers.get(i)?.text.as_ref()?.laid;
        let top = laid.caret(index).map_or(0.0, |(_, top, _)| top);
        Some(Vec2::new(back.apply(at).x, top))
    }

    /// The edited layer's text.
    fn edited_text(&self) -> Option<String> {
        let (_, i) = self.text_edit_index()?;
        Some(self.current_drawing()?.layers.get(i)?.text.as_ref()?.text.clone())
    }

    /// Puts `with` in place of bytes `from..to` of the edited text (a change of the text: one undo
    /// step with the typing round it), the caret after it (`mark`: what it put in marked as being
    /// composed). The box's middle stays the pivot, and a growing box keeps its left edge, middle
    /// or right edge where it was by its alignment. Refused with a notice where the text is
    /// trimmed.
    fn replace_text(&mut self, from: usize, to: usize, with: &str, mark: bool) -> bool {
        let Some((edit, i)) = self.text_edit_index() else { return false };
        let local = self.local_frame().unwrap_or(0);
        let Some(l) = self.current_drawing().and_then(|d| d.layers.get(i)) else { return false };
        let Some(t) = l.text.as_ref() else { return false };
        if t.style_at(&l.keyframes, local).end_trim < 1.0 {
            self.notice = Some(TRIMMED.into());
            self.changed();
            return false;
        }
        let s = &t.text;
        let (a, b) = (from.min(to).min(s.len()), from.max(to).min(s.len()));
        if !s.is_char_boundary(a) || !s.is_char_boundary(b) || (a == b && with.is_empty()) {
            return false;
        }
        let id = edit.layer;
        self.step_merging(Step::TextEdit, (TYPING, id), |e| {
            let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) else { return false };
            let Some(t) = l.text.as_mut() else { return false };
            let width = t.laid.width;
            t.text.replace_range(a..b, with);
            let (wrap, f) = (t.wrap, t.align.factor());
            l.redraw();
            l.settle_pivot();
            if !wrap && f > 0.0 {
                let grown = l.text.as_ref().map_or(0.0, |t| t.laid.width) - width;
                let m = l.transform.matrix();
                l.transform.position =
                    l.transform.position - (m.apply(Vec2::new(grown * f, 0.0)) - m.apply(Vec2::ZERO));
            }
            let caret = a + with.len();
            if let Some(e) = e.text_edit.as_mut() {
                (e.caret, e.anchor, e.menu) = (caret, caret, false);
                e.marked = (mark && !with.is_empty()).then_some((a, caret));
            }
            true
        })
    }

    /// The selection as bytes `(start, end)` of the edited text.
    fn text_selection(&self) -> Option<(usize, usize)> {
        let (e, _) = self.text_edit_index()?;
        Some((e.caret.min(e.anchor), e.caret.max(e.anchor)))
    }

    /// Types `s` at the caret, in place of what is selected (or being composed).
    pub fn text_insert(&mut self, s: &str) -> bool {
        let Some((e, _)) = self.text_edit_index() else { return false };
        let (a, b) = e.marked.unwrap_or((e.caret.min(e.anchor), e.caret.max(e.anchor)));
        self.replace_text(a, b, s, false)
    }

    /// An input method's text being composed: `s` in place of what was being composed (or of the
    /// selection), marked; empty takes it away.
    pub fn text_compose(&mut self, s: &str) -> bool {
        let Some((e, _)) = self.text_edit_index() else { return false };
        let (a, b) = e.marked.unwrap_or((e.caret.min(e.anchor), e.caret.max(e.anchor)));
        self.replace_text(a, b, s, true)
    }

    /// What is being composed becomes plain text.
    pub fn text_finish_compose(&mut self) {
        if let Some(e) = self.text_edit.as_mut()
            && e.marked.take().is_some()
        {
            self.changed();
        }
    }

    /// Backspace (`forward`: Delete): the selection goes, else the character before (after) the
    /// caret.
    pub fn text_delete(&mut self, forward: bool) -> bool {
        let Some((e, _)) = self.text_edit_index() else { return false };
        let Some(text) = self.edited_text() else { return false };
        let (a, b) = (e.caret.min(e.anchor), e.caret.max(e.anchor));
        if a != b {
            return self.replace_text(a, b, "", false);
        }
        let stops = stops(&text);
        let other =
            if forward { stops.iter().copied().find(|&p| p > a) } else { stops.iter().copied().rev().find(|&p| p < a) };
        let Some(other) = other else { return false };
        self.replace_text(a.min(other), a.max(other), "", false)
    }

    /// Moves the caret (`extend`: the selection's other end stays). Left and right go by the
    /// direction of the character after the caret: back and on in left-to-right text, on and back
    /// in right-to-left text (at a line's end, as left to right); a selection closed by them closes
    /// at its end on that side. Up and down keep the caret's count of characters from its line's
    /// start (see [`line_above_or_below`]), whatever the lines' directions; nothing above the first
    /// line or below the last.
    pub fn text_move(&mut self, to: TextMove, extend: bool) -> bool {
        let Some((e, i)) = self.text_edit_index() else { return false };
        let Some(t) = self.current_drawing().and_then(|d| d.layers.get(i)).and_then(|l| l.text.as_ref()) else {
            return false;
        };
        let stops = stops(&t.text);
        let laid = &t.laid;
        let (lo, hi) = (e.caret.min(e.anchor), e.caret.max(e.anchor));
        let line = |at: usize| laid.lines.get(laid.caret_line(at));
        // the selection's end seen further left: the one on an earlier line, else the one with
        // the smaller caret place
        let left_end = || match (laid.caret(lo), laid.caret(hi)) {
            (Some((xl, tl, _)), Some((xh, th, _))) if tl == th && xh < xl => hi,
            _ => lo,
        };
        let caret = match to {
            TextMove::Left if lo != hi && !extend => left_end(),
            TextMove::Right if lo != hi && !extend => lo + hi - left_end(),
            TextMove::Left | TextMove::Right => {
                let rtl = laid.rtl_at(e.caret) == Some(true);
                if (to == TextMove::Right) != rtl {
                    stops.iter().copied().find(|&p| p > e.caret).unwrap_or(t.text.len())
                } else {
                    stops.iter().copied().rev().find(|&p| p < e.caret).unwrap_or(0)
                }
            }
            TextMove::Up | TextMove::Down => {
                match line_above_or_below(&t.text, laid, &stops, e.caret, to == TextMove::Up) {
                    Some(at) => at,
                    None => return false,
                }
            }
            TextMove::LineStart => line(e.caret).map_or(0, |l| l.start),
            TextMove::LineEnd => {
                let k = laid.caret_line(e.caret);
                laid.lines.get(k).map_or(t.text.len(), |l| {
                    // a wrapped line ends before the next line's first character
                    if l.hard_break || k + 1 == laid.lines.len() {
                        l.end
                    } else {
                        stops.iter().copied().rev().find(|&p| p < l.end && p >= l.start).unwrap_or(l.start)
                    }
                })
            }
            TextMove::Start => 0,
            TextMove::End => t.text.len(),
        }
        .min(t.text.len());
        let Some(edit) = self.text_edit.as_mut() else { return false };
        let anchor = if extend { edit.anchor } else { caret };
        let changed = (edit.caret, edit.anchor) != (caret, anchor);
        (edit.caret, edit.anchor, edit.marked, edit.menu) = (caret, anchor, None, false);
        self.changed();
        changed
    }

    /// Selects all of the edited text.
    pub fn text_select_all(&mut self) {
        let Some(len) = self.edited_text().map(|t| t.len()) else { return };
        if let Some(e) = self.text_edit.as_mut() {
            (e.anchor, e.caret, e.marked, e.menu) = (0, len, None, false);
        }
        self.changed();
    }

    /// A key pressed while a text is edited, by its name (lower case; "arrowleft" or "left"):
    /// the arrows move the caret by characters and lines (⌘ ← → to the line's ends, ⌘ ↑ ↓ to the
    /// text's), Home and End to the line's ends (⌘: the text's), ⇧ extending the selection;
    /// Backspace and Delete delete back and forward, Return breaks the line, ⌘A selects
    /// everything. Whether the key was one of these.
    pub fn text_key(&mut self, key: &str, command: bool, shift: bool) -> bool {
        if self.text_edit_index().is_none() {
            return false;
        }
        let key = key.to_lowercase();
        let key = key.strip_prefix("arrow").unwrap_or(&key);
        let to = match (key, command) {
            ("left", false) => Some(TextMove::Left),
            ("right", false) => Some(TextMove::Right),
            ("up", false) => Some(TextMove::Up),
            ("down", false) => Some(TextMove::Down),
            ("left", true) | ("home", false) => Some(TextMove::LineStart),
            ("right", true) | ("end", false) => Some(TextMove::LineEnd),
            ("up" | "home", true) => Some(TextMove::Start),
            ("down" | "end", true) => Some(TextMove::End),
            _ => None,
        };
        if let Some(to) = to {
            self.text_move(to, shift);
            return true;
        }
        match (key, command) {
            ("backspace", _) => {
                self.text_delete(false);
            }
            ("delete" | "forwarddelete", _) => {
                self.text_delete(true);
            }
            ("enter" | "return", false) => {
                self.text_insert("\n");
            }
            ("a", true) => self.text_select_all(),
            _ => return false,
        }
        true
    }

    /// What an input method sees of the text being edited (UTF-16 units).
    pub fn text_input_state(&self) -> Option<TextInputState> {
        let (e, _) = self.text_edit_index()?;
        let text = self.edited_text()?;
        let (composing_start, composing_end) = match e.marked {
            Some((a, b)) => (utf16_at(&text, a) as i32, utf16_at(&text, b) as i32),
            None => (-1, -1),
        };
        Some(TextInputState {
            selection_start: utf16_at(&text, e.anchor),
            selection_end: utf16_at(&text, e.caret),
            composing_start,
            composing_end,
            text,
        })
    }

    /// An input method sets the selection, from `start` to `end` (the caret), UTF-16 units; what
    /// is being composed stays marked.
    pub fn text_select_range(&mut self, start: u32, end: u32) -> bool {
        let Some(text) = self.edited_text() else { return false };
        let (anchor, caret) = (byte_at_utf16(&text, start), byte_at_utf16(&text, end));
        let Some(e) = self.text_edit.as_mut() else { return false };
        (e.anchor, e.caret, e.menu) = (anchor, caret, false);
        self.changed();
        true
    }

    /// An input method marks characters `start..end` (UTF-16 units) as being composed (none when
    /// the range is empty).
    pub fn text_compose_region(&mut self, start: u32, end: u32) -> bool {
        let Some(text) = self.edited_text() else { return false };
        let (a, b) = (byte_at_utf16(&text, start.min(end)), byte_at_utf16(&text, start.max(end)));
        let Some(e) = self.text_edit.as_mut() else { return false };
        e.marked = (a < b).then_some((a, b));
        self.changed();
        true
    }

    /// An input method deletes `before` UTF-16 units before the selection and `after` after it,
    /// the selection kept (as one change of the text with the typing round it).
    pub fn text_delete_around(&mut self, before: u32, after: u32) -> bool {
        let (Some((e, _)), Some(text)) = (self.text_edit_index(), self.edited_text()) else { return false };
        let (lo, hi) = (e.caret.min(e.anchor), e.caret.max(e.anchor));
        let from = byte_at_utf16(&text, utf16_at(&text, lo).saturating_sub(before));
        let to = byte_at_utf16(&text, utf16_at(&text, hi).saturating_add(after));
        let mut done = false;
        if to > hi {
            done |= self.replace_text(hi, to, "", false);
        }
        if from < lo {
            done |= self.replace_text(from, lo, "", false);
        }
        if done && let Some(edit) = self.text_edit.as_mut() {
            let (anchor, caret) = if e.caret >= e.anchor { (from, from + hi - lo) } else { (from + hi - lo, from) };
            (edit.anchor, edit.caret) = (anchor, caret);
        }
        done
    }

    /// The selected part of the edited text, if any.
    pub fn text_selected(&self) -> Option<String> {
        let (a, b) = self.text_selection().filter(|(a, b)| a != b)?;
        self.edited_text()?.get(a..b).map(str::to_owned)
    }

    /// The edit menu's items (Copy and Cut with a selection, Paste when `can_paste`, Deselect
    /// with a selection, Select All with text not all selected), none while it is closed.
    pub fn text_menu(&self, can_paste: bool) -> Vec<TextMenuItem> {
        let Some((e, _)) = self.text_edit_index().filter(|(e, _)| e.menu) else { return Vec::new() };
        let len = self.edited_text().map_or(0, |t| t.len());
        let selected = e.caret != e.anchor;
        let mut items = Vec::new();
        if selected {
            items.extend([TextMenuItem::Copy, TextMenuItem::Cut]);
        }
        if can_paste {
            items.push(TextMenuItem::Paste);
        }
        if selected {
            items.push(TextMenuItem::Deselect);
        }
        if len > 0 && e.caret.max(e.anchor) - e.caret.min(e.anchor) < len {
            items.push(TextMenuItem::SelectAll);
        }
        items
    }

    /// An edit menu item picked (`paste`: the clipboard's text, for Paste); what to put on the
    /// clipboard for Copy and Cut.
    pub fn text_menu_pick(&mut self, item: TextMenuItem, paste: Option<String>) -> Option<String> {
        if let Some(e) = self.text_edit.as_mut() {
            e.menu = false;
        }
        self.changed();
        match item {
            TextMenuItem::Copy => self.text_selected(),
            TextMenuItem::Cut => {
                let s = self.text_selected();
                if s.is_some() {
                    self.text_delete(false);
                }
                s
            }
            TextMenuItem::Paste => {
                if let Some(p) = paste {
                    self.text_insert(&p);
                }
                None
            }
            TextMenuItem::Deselect => {
                if let Some(e) = self.text_edit.as_mut() {
                    e.anchor = e.caret;
                }
                None
            }
            TextMenuItem::SelectAll => {
                self.text_select_all();
                None
            }
        }
    }

    /// Whether the caret shows at time `now` (seconds) and how long until it next shows or hides:
    /// on for [`CARET_BLINK`], off as long, from when it last moved or the text last changed;
    /// held on while the text tool's press is down.
    pub fn text_caret_blink(&mut self, now: f64) -> (bool, f32) {
        let Some((edit, _)) = self.text_edit_index() else {
            self.caret_blink = None;
            return (true, CARET_BLINK);
        };
        let length = self.edited_text().map_or(0, |t| t.len());
        let since = match self.caret_blink {
            Some(b) if b.edit == edit && b.length == length && now >= b.since => b.since,
            _ => now,
        };
        self.caret_blink = Some(CaretBlink { edit, length, since });
        if self.text_pressing() {
            return (true, CARET_BLINK);
        }
        let period = f64::from(CARET_BLINK);
        let phase = (now - since) / period;
        let on = (phase.floor() as i64) % 2 == 0;
        let left = (phase.floor() + 1.0 - phase) * period;
        (on, left as f32)
    }

    /// The box over the layer being edited, its handles, caret and selection on the screen.
    pub fn text_gizmo(&self, can_paste: bool) -> Option<TextGizmo> {
        if self.playing() {
            return None;
        }
        let (e, i) = self.text_edit_index()?;
        let (to, _) = self.box_to_screen(i)?;
        let l = self.current_drawing()?.layers.get(i)?;
        let t = l.text.as_ref()?;
        let laid = &t.laid;
        let density = self.viewport.density.max(1e-3);
        let pt = |x: f32, y: f32| {
            let p = to.apply(Vec2::new(x, y));
            GizmoPoint { x: p.x / density, y: p.y / density }
        };
        let quad =
            |r: [f32; 4]| TextQuad { corners: vec![pt(r[0], r[1]), pt(r[2], r[1]), pt(r[2], r[3]), pt(r[0], r[3])] };
        let (w, h) = (laid.width.max(0.0), laid.height);
        let (lo, hi) = (e.caret.min(e.anchor), e.caret.max(e.anchor));
        let caret = if lo == hi {
            laid.caret(e.caret).map(|(x, top, lh)| vec![pt(x, top), pt(x, top + lh)]).unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut bars = Vec::new();
        if lo != hi {
            for at in [lo, hi] {
                if let Some((x, top, lh)) = laid.caret(at) {
                    bars.extend([pt(x, top), pt(x, top + lh)]);
                }
            }
        }
        let colour = t.style_at(&l.keyframes, self.local_frame().unwrap_or(0)).colour.clamped();
        let byte = |v: f32| u32::from((v * 255.0).round() as u8);
        let caret_colour = 0xFF00_0000 | (byte(colour.r) << 16) | (byte(colour.g) << 8) | byte(colour.b);
        let menu_at = match e.menu_at {
            Some(p) => pt(p.x, p.y),
            None => laid.caret(e.caret).map_or(pt(0.0, 0.0), |(x, top, lh)| pt(x, top + lh / 2.0)),
        };
        Some(TextGizmo {
            frame: vec![pt(0.0, 0.0), pt(w, 0.0), pt(w, h), pt(0.0, h)],
            handles: vec![pt(0.0, h / 2.0), pt(w, h / 2.0)],
            caret,
            caret_colour,
            caret_on: true,
            caret_flip_in: CARET_BLINK,
            selection: laid.selection(lo, hi).into_iter().map(quad).collect(),
            marked: e.marked.map(|(a, b)| laid.selection(a, b).into_iter().map(quad).collect()).unwrap_or_default(),
            bars,
            menu: self.text_menu(can_paste),
            menu_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{byte_at_utf16, utf16_at, word_at};

    #[test]
    fn utf16_units_and_bytes_count_each_other() {
        // "a", an e acute (2 bytes, 1 unit), a flag of two symbols (8 bytes, 4 units), "b"
        let s = "a\u{e9}\u{1f1eb}\u{1f1f7}b";
        assert_eq!(utf16_at(s, 0), 0);
        assert_eq!(utf16_at(s, 1), 1);
        assert_eq!(utf16_at(s, 3), 2);
        assert_eq!(utf16_at(s, 7), 4);
        assert_eq!(utf16_at(s, s.len()), 7);
        assert_eq!(byte_at_utf16(s, 2), 3);
        assert_eq!(byte_at_utf16(s, 4), 7);
        // inside a symbol's pair: its start; past the end: the end
        assert_eq!(byte_at_utf16(s, 3), 3);
        assert_eq!(byte_at_utf16(s, 99), s.len());
    }

    #[test]
    fn a_word_is_its_letters_or_else_the_character_there() {
        assert_eq!(word_at("Sunny side up", 7), (6, 10));
        assert_eq!(word_at("Sunny side up", 6), (6, 10));
        assert_eq!(word_at("Sunny side up", 5), (0, 5));
        assert_eq!(word_at("a  b", 2), (2, 3));
        assert_eq!(word_at("", 0), (0, 0));
    }
}

#[cfg(test)]
mod editing {
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::project::{DrawingLayer, Project};
    use tooncraft_engine::text::{TextAlign, TextArt};

    use super::{TRIMMED, TextMenuItem, TextMove};
    use crate::editor::{Editor, Tool, Viewport};

    /// An editor over a 400 × 200 canvas on a large screen (the canvas shown larger than its
    /// pixels, so the handles are small beside the text), the text tool in hand.
    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 400, 200, 24));
        e.set_viewport(Viewport { width: 1600.0, height: 800.0, density: 1.0, insets: [0.0; 4] });
        e.tap_tool(Tool::Text);
        e
    }

    fn screen(e: &Editor, x: f32, y: f32) -> Vec2 {
        e.view().to_screen().apply(Vec2::new(x, y))
    }

    /// A tap at canvas point (`x`, `y`) at time `t`.
    fn tap(e: &mut Editor, x: f32, y: f32, t: f64) {
        e.set_pen_time(t);
        let at = screen(e, x, y);
        assert!(e.stroke_begin(at, 1.0));
        e.stroke_end();
    }

    fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32)) {
        let (a, b) = (screen(e, from.0, from.1), screen(e, to.0, to.1));
        assert!(e.stroke_begin(a, 1.0));
        e.stroke_to(a.lerp(b, 0.5), 1.0);
        e.stroke_to(b, 1.0);
        e.stroke_end();
    }

    fn layer(e: &Editor) -> &DrawingLayer {
        &e.current_drawing().unwrap().layers[e.selected_drawing_layer()]
    }

    fn art(e: &Editor) -> &TextArt {
        layer(e).text.as_ref().unwrap()
    }

    /// Where box point `p` of the selected layer shows on the canvas.
    fn on_canvas(e: &Editor, p: Vec2) -> Vec2 {
        e.drawing_layer_world(e.selected_drawing_layer()).unwrap().apply(p)
    }

    #[test]
    fn a_tap_starts_a_new_text_and_typing_fills_it() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        assert!(e.text_editing());
        assert!(e.text_insert("Hi"));
        assert!(e.text_insert(" there"));
        assert_eq!(art(&e).text, "Hi there");
        let g = e.text_gizmo(false).unwrap();
        assert_eq!((g.frame.len(), g.handles.len(), g.caret.len()), (4, 2, 2));
        assert_eq!(g.caret_colour, 0xFF00_0000);
        // the caret after the last character, at the box's right edge
        assert!((g.caret[0].x - g.frame[1].x).abs() < 0.01, "{g:?}");
        // the typing is one undo step; the new layer another
        assert!(e.undo());
        assert_eq!(art(&e).text, "");
        assert!(e.undo());
        assert_eq!(e.current_drawing().unwrap().layers.len(), 1);
        // another tool ends the editing
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.tap_tool(Tool::Brush);
        assert!(!e.text_editing() && e.text_gizmo(false).is_none());
        assert!(!e.text_insert("x"));
    }

    #[test]
    fn a_centred_text_grows_both_ways_and_a_right_one_leftwards() {
        for (align, f) in [(TextAlign::Left, 0.0), (TextAlign::Center, 0.5), (TextAlign::Right, 1.0)] {
            let mut e = editor();
            tap(&mut e, 100.0, 50.0, 0.0);
            e.text_insert("Hello");
            let i = e.selected_drawing_layer();
            if let Some(t) = e.current_drawing_mut().and_then(|d| d.layers[i].text.as_mut()) {
                t.align = align;
            }
            e.current_drawing_mut().unwrap().layers[i].redraw();
            let w = art(&e).laid.width;
            let anchor = on_canvas(&e, Vec2::new(w * f, 0.0));
            e.text_insert(" world");
            let w2 = art(&e).laid.width;
            assert!(w2 > w);
            let after = on_canvas(&e, Vec2::new(w2 * f, 0.0));
            assert!(after.distance(anchor) < 0.01, "{align:?}: {anchor:?} → {after:?}");
            // the pivot on the box's middle
            assert_eq!(layer(&e).transform.pivot, Some(art(&e).centre()));
        }
    }

    /// The caret's x on the screen and its place (UTF-16 units).
    fn caret_at(e: &Editor) -> (f32, u32) {
        let g = e.text_gizmo(false).unwrap();
        (g.caret[0].x, e.text_input_state().unwrap().selection_end)
    }

    #[test]
    fn right_to_left_text_moves_taps_and_selects_as_it_is_seen() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        // "ab " then three Hebrew letters (seen right to left), then " cd"
        e.text_insert("ab \u{05D0}\u{05D1}\u{05D2} cd");
        let laid = art(&e).laid.clone();
        assert!(laid.lines[0].glyphs.iter().any(|g| g.rtl));
        // in the Hebrew word the arrows go the way they point: left is on through the word
        e.text_select_range(4, 4);
        let (x, _) = caret_at(&e);
        e.text_move(TextMove::Left, false);
        let (left, at) = caret_at(&e);
        assert_eq!(at, 5);
        assert!(left < x, "{left} < {x}");
        e.text_move(TextMove::Right, false);
        e.text_move(TextMove::Right, false);
        let (right, at) = caret_at(&e);
        assert_eq!(at, 3);
        assert!(right > x, "{right} > {x}");
        // shift extends the same way: from before the third letter, the first two, seen together
        e.text_select_range(5, 5);
        e.text_move(TextMove::Right, true);
        e.text_move(TextMove::Right, true);
        assert_eq!(e.text_selected().as_deref(), Some("\u{05D0}\u{05D1}"));
        let g = e.text_gizmo(false).unwrap();
        assert_eq!(g.selection.len(), 1);
        assert_eq!(g.bars.len(), 4);
        // the space and the first two letters: two stretches with the third letter between
        e.text_select_range(2, 5);
        assert_eq!(e.text_gizmo(false).unwrap().selection.len(), 2);
        // left with a selection closes it at its end seen on the left: after the second letter
        e.text_select_range(3, 5);
        e.text_move(TextMove::Left, false);
        assert_eq!(caret_at(&e).1, 5);
        // a tap on the right half of the first Hebrew letter is before it, on its left half after it
        let first = *laid.lines[0].glyphs.iter().find(|g| g.byte == 3).unwrap();
        let y = laid.line_height / 2.0;
        let p = on_canvas(&e, Vec2::new(first.x + first.advance - 1.0, y));
        tap(&mut e, p.x, p.y, 10.0);
        assert_eq!(caret_at(&e).1, 3);
        let p = on_canvas(&e, Vec2::new(first.x + 1.0, y));
        tap(&mut e, p.x, p.y, 20.0);
        assert_eq!(caret_at(&e).1, 4);
        // typing there goes in after the first letter
        e.text_insert("\u{05D3}");
        assert_eq!(art(&e).text, "ab \u{05D0}\u{05D3}\u{05D1}\u{05D2} cd");
    }

    #[test]
    fn deleting_moving_and_selecting_work_by_characters() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("ab\u{e9}d");
        assert!(e.text_delete(false));
        assert_eq!(art(&e).text, "ab\u{e9}");
        e.text_move(TextMove::Left, false);
        assert!(e.text_delete(false));
        assert_eq!(art(&e).text, "a\u{e9}");
        assert!(e.text_delete(true), "the two bytes of é together");
        assert_eq!(art(&e).text, "a");
        e.text_insert("bcd");
        e.text_move(TextMove::Start, false);
        e.text_move(TextMove::Right, true);
        e.text_move(TextMove::Right, true);
        assert_eq!(e.text_selected().as_deref(), Some("ab"));
        e.text_insert("X");
        assert_eq!(art(&e).text, "Xcd");
        e.text_select_all();
        assert_eq!(e.text_selected().as_deref(), Some("Xcd"));
        assert!(!e.text_gizmo(false).unwrap().selection.is_empty());
        assert_eq!(e.text_gizmo(false).unwrap().bars.len(), 4);
        e.text_move(TextMove::Right, false);
        assert!(e.text_selected().is_none());
        // lines: up, down, a line's start and end
        e.text_insert("\nefgh");
        e.text_move(TextMove::Up, false);
        e.text_move(TextMove::LineStart, false);
        e.text_insert(">");
        assert_eq!(art(&e).text, ">Xcd\nefgh");
        e.text_move(TextMove::Down, false);
        e.text_move(TextMove::LineEnd, false);
        e.text_insert("!");
        assert_eq!(art(&e).text, ">Xcd\nefgh!");
    }

    /// The caret's place (UTF-16 units) after Up (`up`) or Down from `from`, and whether it moved.
    fn up_down(e: &mut Editor, from: u32, up: bool) -> (u32, bool) {
        e.text_select_range(from, from);
        let moved = e.text_move(if up { TextMove::Up } else { TextMove::Down }, false);
        (caret_at(e).1, moved)
    }

    #[test]
    fn up_and_down_keep_the_count_of_characters_from_the_line_start() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        // narrow letters over wide ones: the same count, not the same x
        e.text_insert("iiiiiiiiiiii\nWWWWWW\nab");
        assert_eq!(art(&e).laid.lines.len(), 3);
        e.text_select_range(3, 3);
        let (x0, _) = caret_at(&e);
        e.text_move(TextMove::Down, false);
        let (x1, at) = caret_at(&e);
        assert_eq!(at, 13 + 3, "after the third W");
        assert!(x1 > x0 + 10.0, "three Ws reach further than three is: {x0} → {x1}");
        // at most to the line's end (before its break), and on the last line before its last
        // character; the column isn't remembered past a short line
        assert_eq!(up_down(&mut e, 10, false), (13 + 6, true));
        assert_eq!(up_down(&mut e, 13 + 5, false), (20 + 1, true));
        assert_eq!(up_down(&mut e, 22, true), (13 + 2, true));
        assert_eq!(up_down(&mut e, 13 + 6, true), (6, true));
        // nothing above the first line or below the last: the caret stays
        assert_eq!(up_down(&mut e, 4, true), (4, false));
        assert_eq!(up_down(&mut e, 21, false), (21, false));
        // shift extends the selection to the new place
        e.text_select_range(2, 2);
        e.text_move(TextMove::Down, true);
        assert_eq!(e.text_selected().as_deref(), Some("iiiiiiiiii\nWW"));
        // an empty last line (after a break): to its start, and up from it to the line's start
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("abc\n");
        assert_eq!(up_down(&mut e, 2, false), (4, true));
        assert_eq!(up_down(&mut e, 4, true), (0, true));
        // counted in UTF-16 units as the platform counts: the emoji is two; a place inside it is
        // before it
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("\u{1F600}ab\nxyz");
        assert_eq!(up_down(&mut e, 3, false), (5 + 2, true));
        assert_eq!(up_down(&mut e, 5 + 1, true), (0, true));
        assert_eq!(up_down(&mut e, 5 + 2, true), (2, true));
    }

    #[test]
    fn up_and_down_count_characters_in_right_to_left_lines_too() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        // a Hebrew line, a Latin one, a Hebrew one with a Latin word in it
        let he = "\u{05E9}\u{05DC}\u{05D5}\u{05DD} \u{05E2}\u{05D5}\u{05DC}\u{05DD}";
        e.text_insert(&format!("{he}\nabc def\n\u{05D0}\u{05D1} xy \u{05D2}\u{05D3}"));
        let laid = art(&e).laid.clone();
        assert_eq!(laid.lines.len(), 3);
        assert!(laid.lines[0].rtl && !laid.lines[1].rtl && laid.lines[2].rtl);
        // after the Hebrew line's third letter (seen right to left: far right) down to after "abc"
        // (seen at the left), the same three characters on
        e.text_select_range(3, 3);
        let (x0, _) = caret_at(&e);
        e.text_move(TextMove::Down, false);
        let (x1, at) = caret_at(&e);
        assert_eq!(at, 10 + 3);
        assert!(x1 < x0 - 20.0, "the count, not the x: {x0} → {x1}");
        // on to the mixed line: four characters on is in the Latin word (after "x")
        assert_eq!(up_down(&mut e, 10 + 4, false), (18 + 4, true));
        // and back up from it, and from the Latin line's end up and down the same count on
        assert_eq!(up_down(&mut e, 18 + 2, true), (10 + 2, true));
        assert_eq!(up_down(&mut e, 10 + 7, true), (7, true));
        assert_eq!(up_down(&mut e, 10 + 7, false), (18 + 7, true));
        // the arrows and the shown caret agree: Left still goes the way it points
        e.text_select_range(10 + 3, 10 + 3);
        e.text_move(TextMove::Up, false);
        let (x, at) = caret_at(&e);
        assert_eq!(at, 3);
        e.text_move(TextMove::Left, false);
        let (left, at) = caret_at(&e);
        assert_eq!(at, 4);
        assert!(left < x);
    }

    #[test]
    fn up_and_down_in_wrapped_lines_stop_before_the_space_they_wrap_at() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("word word wo");
        let i = e.selected_drawing_layer();
        // wrapped a little wider than "word ": "word " / "word " / "wo"
        let w = art(&e).laid.lines[0].glyphs.iter().filter(|g| g.byte < 5).map(|g| g.advance).sum::<f32>();
        if let Some(t) = e.current_drawing_mut().and_then(|d| d.layers[i].text.as_mut()) {
            (t.wrap, t.width) = (true, w + 2.0);
        }
        e.current_drawing_mut().unwrap().layers[i].redraw();
        let starts: Vec<usize> = art(&e).laid.lines.iter().map(|l| l.start).collect();
        assert_eq!(starts, [0, 5, 10]);
        // from after the first "word" down: the line holds "word " (5), at most before its space
        assert_eq!(up_down(&mut e, 4, false), (5 + 4, true));
        // from after "wo" down to the last line "wo": before its last character
        assert_eq!(up_down(&mut e, 5 + 2, false), (10 + 1, true));
        // up from the text's end to after "wo"
        assert_eq!(up_down(&mut e, 12, true), (5 + 2, true));
        // up from the wrapped line's last place (before its space) to before the first's space
        assert_eq!(up_down(&mut e, 5 + 4, true), (4, true));
    }

    #[test]
    fn taps_on_the_box_place_the_caret_select_and_open_the_menu() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("Sunny side");
        let laid = art(&e).laid.clone();
        let box_at = |e: &Editor, x: f32| {
            let p = on_canvas(e, Vec2::new(x, laid.line_height / 2.0));
            (p.x, p.y)
        };
        // a tap near the space puts the caret there
        let (x5, _, _) = laid.caret(5).unwrap();
        let (cx, cy) = box_at(&e, x5 + 1.0);
        tap(&mut e, cx, cy, 10.0);
        e.text_insert("_");
        assert_eq!(art(&e).text, "Sunny_ side");
        // a tap on the caret opens the menu (no selection: Paste and Select All); another closes it
        let (x6, _, _) = art(&e).laid.caret(6).unwrap();
        let (cx, cy) = box_at(&e, x6);
        tap(&mut e, cx, cy, 20.0);
        assert_eq!(e.text_menu(true), [TextMenuItem::Paste, TextMenuItem::SelectAll]);
        tap(&mut e, cx, cy, 21.0);
        assert!(e.text_menu(true).is_empty());
        tap(&mut e, cx, cy, 22.0);
        assert_eq!(e.text_menu(false), [TextMenuItem::SelectAll]);
        assert!(e.text_menu_pick(TextMenuItem::Paste, Some("ny".into())).is_none());
        assert_eq!(art(&e).text, "Sunny_ny side");
        // two taps in a row select the word; three, everything
        let (x2, _, _) = art(&e).laid.caret(2).unwrap();
        let (cx, cy) = box_at(&e, x2);
        tap(&mut e, cx, cy, 30.0);
        tap(&mut e, cx, cy, 30.2);
        assert_eq!(e.text_selected().as_deref(), Some("Sunny_ny"));
        tap(&mut e, cx, cy, 30.4);
        assert_eq!(e.text_selected().as_deref(), Some("Sunny_ny side"));
        // with a selection the menu offers Copy, Cut, Paste and Deselect
        if let Some(t) = e.text_edit.as_mut() {
            t.menu = true;
        }
        let items = e.text_menu(true);
        assert_eq!(items, [TextMenuItem::Copy, TextMenuItem::Cut, TextMenuItem::Paste, TextMenuItem::Deselect]);
        assert_eq!(e.text_menu_pick(TextMenuItem::Cut, None).as_deref(), Some("Sunny_ny side"));
        assert_eq!(art(&e).text, "");
    }

    #[test]
    fn the_width_handles_wrap_the_lines_and_a_drag_inside_moves_the_layer() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("Sunny side up");
        let (w, h) = (art(&e).laid.width, art(&e).laid.height);
        let right = on_canvas(&e, Vec2::new(w, h / 2.0));
        let right_edge_top = on_canvas(&e, Vec2::new(w, 0.0));
        // the right handle pulled in: the lines wrap to the new width
        drag(&mut e, (right.x, right.y), (right.x - w * 0.5, right.y));
        let t = art(&e);
        assert!(t.wrap && (t.width - w * 0.5).abs() < 0.5, "{} vs {}", t.width, w * 0.5);
        assert!(t.laid.lines.len() >= 2);
        assert!(e.undo());
        assert!(!art(&e).wrap);
        // the left handle: the right edge stays where it was
        let left = on_canvas(&e, Vec2::new(0.0, h / 2.0));
        drag(&mut e, (left.x, left.y), (left.x + w * 0.3, left.y));
        let t = art(&e);
        assert!(t.wrap && (t.width - w * 0.7).abs() < 0.5);
        let edge = on_canvas(&e, Vec2::new(t.width, 0.0));
        assert!(edge.distance(right_edge_top) < 0.5, "{edge:?} vs {right_edge_top:?}");
        // a drag inside the box moves the layer
        let before = layer(&e).transform.position;
        let inside = on_canvas(&e, Vec2::new(art(&e).laid.width / 2.0, 5.0));
        drag(&mut e, (inside.x, inside.y), (inside.x + 30.0, inside.y + 20.0));
        let moved = layer(&e).transform.position - before;
        assert!(moved.distance(Vec2::new(30.0, 20.0)) < 0.5, "{moved:?}");
        // with Drag in Text Tool on Create Selection it selects instead
        e.set_text_drag_selects(true);
        // (away from the handles)
        let at = |e: &Editor, i: usize| {
            on_canvas(e, art(e).laid.caret(i).map(|(x, top, h)| Vec2::new(x + 0.5, top + h / 2.0)).unwrap())
        };
        let (a, b) = (at(&e, 6), at(&e, 10));
        drag(&mut e, (a.x, a.y), (b.x, b.y));
        assert_eq!(e.text_selected().as_deref(), Some("side"));
    }

    #[test]
    fn a_trimmed_text_refuses_typing_and_composing_marks_its_part() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("ab");
        assert!(e.text_compose("c"));
        assert!(e.text_compose("cd"));
        assert_eq!(art(&e).text, "abcd");
        assert_eq!(e.text_gizmo(false).unwrap().marked.len(), 1);
        e.text_finish_compose();
        assert!(e.text_gizmo(false).unwrap().marked.is_empty());
        assert!(e.text_insert("e"));
        assert_eq!(art(&e).text, "abcde");
        let i = e.selected_drawing_layer();
        if let Some(t) = e.current_drawing_mut().and_then(|d| d.layers[i].text.as_mut()) {
            t.end_trim = 0.5;
        }
        assert!(!e.text_insert("f"));
        assert_eq!(e.take_notice().as_deref(), Some(TRIMMED));
        assert_eq!(art(&e).text, "abcde");
    }

    #[test]
    fn the_menu_points_at_the_caret_or_at_a_tap_on_the_selection() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("Sunny side");
        let laid = art(&e).laid.clone();
        let screen_of = |e: &Editor, p: Vec2| e.view().to_screen().apply(on_canvas(e, p));
        // a tap on the caret: the menu points at the caret's middle (the caret put after the
        // first word, away from the width handles)
        e.text_move(TextMove::Start, false);
        for _ in 0..5 {
            e.text_move(TextMove::Right, false);
        }
        let (x, top, h) = laid.caret(5).unwrap();
        let c = on_canvas(&e, Vec2::new(x, top + h / 2.0));
        tap(&mut e, c.x, c.y, 10.0);
        let g = e.text_gizmo(true).unwrap();
        assert_eq!(g.menu, [TextMenuItem::Paste, TextMenuItem::SelectAll]);
        let mid = screen_of(&e, Vec2::new(x, top + h / 2.0));
        assert!((g.menu_at.x - mid.x).abs() < 0.01 && (g.menu_at.y - mid.y).abs() < 0.01, "{g:?}");
        tap(&mut e, c.x, c.y, 11.0);
        assert!(e.text_gizmo(true).unwrap().menu.is_empty());
        // a word selected, then a later tap inside it: the menu with Copy and Cut, pointing at the
        // tap across and the line's top
        let (x7, _, _) = laid.caret(7).unwrap();
        let w = on_canvas(&e, Vec2::new(x7, h / 2.0));
        tap(&mut e, w.x, w.y, 20.0);
        tap(&mut e, w.x, w.y, 20.2);
        assert_eq!(e.text_selected().as_deref(), Some("side"));
        tap(&mut e, w.x, w.y, 21.0);
        let g = e.text_gizmo(false).unwrap();
        assert_eq!(g.menu, [TextMenuItem::Copy, TextMenuItem::Cut, TextMenuItem::Deselect, TextMenuItem::SelectAll]);
        let at = screen_of(&e, Vec2::new(x7, 0.0));
        assert!((g.menu_at.x - at.x).abs() < 0.01 && (g.menu_at.y - at.y).abs() < 0.01, "{g:?} vs {at:?}");
        // the selection stays; a tap outside it puts the caret there
        assert_eq!(e.text_selected().as_deref(), Some("side"));
        let (x2, _, _) = laid.caret(2).unwrap();
        let p = on_canvas(&e, Vec2::new(x2, h / 2.0));
        tap(&mut e, p.x, p.y, 30.0);
        assert!(e.text_selected().is_none());
        assert_eq!(super::TextMenuItem::SelectAll.icon(), crate::icons::Icon::SelectRectangle);
    }

    #[test]
    fn the_caret_blinks_from_its_last_move_and_holds_while_pressed() {
        let mut e = editor();
        tap(&mut e, 40.0, 30.0, 0.0);
        assert_eq!(e.text_caret_blink(100.0), (true, 0.7));
        let (on, left) = e.text_caret_blink(100.5);
        assert!(on && (left - 0.2).abs() < 1e-4);
        let (on, left) = e.text_caret_blink(100.8);
        assert!(!on && (left - 0.6).abs() < 1e-4);
        assert!(e.text_caret_blink(101.5).0);
        // typing starts it over, shown
        e.text_insert("a");
        assert_eq!(e.text_caret_blink(102.1), (true, 0.7));
        assert!(!e.text_caret_blink(102.9).0);
        // a press held on the box keeps it on
        let at = screen(&e, 41.0, 35.0);
        assert!(e.stroke_begin(at, 1.0));
        assert!(e.text_caret_blink(103.6).0);
        e.stroke_end();
        // nothing edited: on, and nothing kept
        e.end_text_edit();
        assert!(e.text_caret_blink(110.0).0);
        assert!(e.caret_blink.is_none());
    }

    #[test]
    fn keys_move_the_caret_delete_and_break_lines() {
        let mut e = editor();
        assert!(!e.text_key("left", false, false), "nothing edited: not the text's");
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("abc");
        assert!(e.text_key("ArrowLeft", false, false));
        assert!(e.text_key("left", false, true));
        assert_eq!(e.text_selected().as_deref(), Some("b"));
        assert!(e.text_key("backspace", false, false));
        assert_eq!(art(&e).text, "ac");
        assert!(e.text_key("delete", false, false));
        assert_eq!(art(&e).text, "a");
        assert!(e.text_key("Enter", false, false));
        e.text_insert("de");
        assert_eq!(
            art(&e).text,
            "a
de"
        );
        assert!(e.text_key("home", false, false));
        e.text_insert(">");
        assert!(e.text_key("up", true, false));
        e.text_insert("<");
        assert_eq!(
            art(&e).text,
            "<a
>de"
        );
        assert!(e.text_key("end", true, true));
        assert_eq!(
            e.text_selected().as_deref(),
            Some(
                "a
>de"
            )
        );
        assert!(e.text_key("a", true, false));
        assert_eq!(
            e.text_selected().as_deref(),
            Some(
                "<a
>de"
            )
        );
        assert!(e.text_key("right", false, false));
        assert!(e.text_key("left", true, false));
        e.text_insert("|");
        assert_eq!(
            art(&e).text,
            "<a
|>de"
        );
        assert!(!e.text_key("b", false, false), "letters come as text, not keys");
        assert!(!e.text_key("tab", false, false));
    }

    #[test]
    fn an_input_method_reads_selects_marks_and_deletes_in_utf16_units() {
        let mut e = editor();
        assert!(e.text_input_state().is_none());
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("ca\u{e9} \u{1f600}x");
        // "cae" with an acute e, a space, a face, "x": the e one unit, the face two
        let st = e.text_input_state().unwrap();
        assert_eq!((st.selection_start, st.selection_end, st.composing_start), (7, 7, -1));
        assert_eq!(st.text.encode_utf16().count(), 7);
        // composing "yz" in place of a selection of the face
        assert!(e.text_select_range(4, 6));
        assert_eq!(e.text_selected().as_deref(), Some("\u{1f600}"));
        assert!(e.text_compose("yz"));
        let st = e.text_input_state().unwrap();
        assert_eq!((st.selection_start, st.selection_end, st.composing_start, st.composing_end), (6, 6, 4, 6));
        assert_eq!(art(&e).text, "ca\u{e9} yzx");
        e.text_finish_compose();
        // an existing word marked as being composed, then replaced
        assert!(e.text_compose_region(0, 3));
        assert_eq!(e.text_input_state().unwrap().composing_end, 3);
        assert!(e.text_compose("cafe"));
        assert_eq!(art(&e).text, "cafe yzx");
        e.text_finish_compose();
        assert!(e.text_compose_region(2, 2));
        assert_eq!(e.text_input_state().unwrap().composing_start, -1);
        // deleting round the caret (after "cafe y"), the caret kept between what stays
        assert!(e.text_select_range(6, 6));
        assert!(e.text_delete_around(2, 1));
        assert_eq!(art(&e).text, "cafex");
        let st = e.text_input_state().unwrap();
        assert_eq!((st.selection_start, st.selection_end), (4, 4));
        // round a selection: it stays selected
        assert!(e.text_select_range(1, 3));
        assert!(e.text_delete_around(1, 1));
        assert_eq!(art(&e).text, "afx");
        assert_eq!(e.text_selected().as_deref(), Some("af"));
        // one undo step for all the typing
        assert!(e.undo());
        assert_eq!(art(&e).text, "");
    }

    #[test]
    fn the_colour_button_is_bound_to_the_text_while_the_text_tool_is_in_hand() {
        use tooncraft_engine::colour::Rgba;
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
        let mut e = editor();
        e.set_colour(blue);
        // no text layer selected: the brush's colour
        assert_eq!(e.colour().rgb_hex(), 0x0000FF);
        tap(&mut e, 40.0, 30.0, 0.0);
        e.text_insert("Hi");
        e.end_text_edit();
        // the new text is black, and so is the button now; the second colour its stroke's
        assert_eq!(e.colour().rgb_hex(), 0x000000);
        assert_eq!(e.secondary().rgb_hex(), 0x000000);
        e.set_colour(red);
        assert_eq!(art(&e).colour.rgb_hex(), 0xFF0000);
        e.set_colour_hsv(120.0, 1.0, 1.0);
        assert_eq!(art(&e).colour.rgb_hex(), 0x00FF00);
        // one undo step for the picking in a row
        let steps_before = e.history.len();
        e.set_colour(red);
        assert_eq!(e.history.len(), steps_before);
        // the swatches swapped: Color and Stroke Color
        e.swap_colours();
        assert_eq!((art(&e).colour.rgb_hex(), art(&e).stroke_colour.rgb_hex()), (0x000000, 0xFF0000));
        assert_eq!(e.secondary().rgb_hex(), 0xFF0000);
        // closing the picker keeps the text's colour among the recent ones
        e.colour_picker_closed();
        assert_eq!(e.recent().first().map(|c| c.rgb_hex()), Some(0x000000));
        // the transform tool binds it to the text too
        e.tap_tool(Tool::Pointer);
        assert_eq!((e.colour().rgb_hex(), e.secondary().rgb_hex()), (0x000000, 0xFF0000));
        e.set_colour(blue);
        assert_eq!(art(&e).colour.rgb_hex(), 0x0000FF);
        e.set_colour(Rgba::BLACK);
        // another tool: the brush's colour again, as it was
        e.tap_tool(Tool::Brush);
        assert_eq!(e.colour().rgb_hex(), 0x0000FF);
        e.set_colour(red);
        assert_eq!(art(&e).colour.rgb_hex(), 0x000000, "the text left alone");
        // a Properties well open has the picker first
        e.tap_tool(Tool::Text);
        assert!(e.edit_text_colour(true));
        e.set_colour(blue);
        assert_eq!(art(&e).stroke_colour.rgb_hex(), 0x0000FF);
        assert_eq!(art(&e).colour.rgb_hex(), 0x000000);
        e.end_effect_colour();
        assert_eq!(e.colour().rgb_hex(), 0x000000);
    }
}
