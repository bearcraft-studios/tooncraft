//! The timeline's frames grid: taps on its cells, drawings selected several at once by a rectangle,
//! drawings dragged along and across the rows, and the drawing menu.
//!
//! A tap on a cell selects its row and frame, dropping everything selected beside them; a tap on the
//! current drawing or on one selected beside it opens the drawing menu, keeping them; a tap on the
//! selected row's empty current frame opens the empty frame's menu. A tap on a keyframe-mode
//! property row selects the key there or the row (and may open the key menu); in keyframe mode the
//! rectangle selects keys too, and a key held still lifts and is dragged along its row (see
//! `keys::select`).
//!
//! Tapping once and then pressing again within [`DOUBLE_TAP_DISTANCE`] of the tap and dragging draws
//! a rectangle (Settings › Gestures, on by default); the drawing menu's Select Multiple arms one drag
//! that draws it without the tap. Every cell the rectangle meets is selected beside the current
//! drawing, those it leaves are let go; the current drawing is never touched. A drawing selected so
//! brings its row (unless it is the selected one) and its top-level layers along; let go, its layers
//! leave but its row stays. While the rectangle covers cells, the current frame stays inside its
//! frames (jumping to the nearer edge), and the selected row stays inside its rows (the row under
//! the pointer is selected when it leaves).
//!
//! A cell held still for [`HOLD_SECONDS`] lifts (growing to [`LIFT_SCALE`]); moved more than
//! [`START_DISTANCE`] it is dragged: a selected cell takes every selected one along, any other goes
//! alone. Over a spot where they can land the dragged cells show there half seen and the cells they
//! push show where they would go; over a spot they can't, they leave the grid and their picture
//! follows the pointer. Let go, they land there as one undo step (`tooncraft_engine::moves` says
//! where) and the current frame goes to the frame under the pointer; let go elsewhere, nothing moves.
//! Keyframe mode is off while a cell is lifted. Near the grid's sides the grid scrolls by itself.
//!
//! A press on a grip of a selected cell (the chosen drawings', a selected group of rows' cell's:
//! [`chrome::grip_hits`]) that moves past [`HOLD_SLOP`] before the hold lifts the cell retimes them:
//! from then until it is let go the start grip takes the frame under the pointer as the first, the
//! end grip the frame left of it as the last, near the sides the grid scrolling by itself, and the
//! whole drag is one undo step. Held still on the grip, the cell under it lifts as anywhere else; a
//! tap on it is a tap on what is under it.
//!
//! Places in the grid are in interface units: x from the cells' left with no scroll (frame `f`'s
//! cell starts at [`chrome::frame_x`] of `f` with no scroll), y from the first row's top.

use tooncraft_engine::geom::Vec2;
use tooncraft_engine::moves::{Dragged, MovePlan, group_span};
use tooncraft_engine::project::{Clip, Id};

use super::Editor;
use super::groups::{LockedGroup, Refused};
use super::keys::KeyDrag;
use super::lock_check::Action;
use super::reorder::{
    ANIMATION_SECONDS, CANCEL_DRIFT, HOLD_SECONDS, HOLD_SLOP, LIFT_SCALE, LayerList, START_DISTANCE, ease_in,
    ease_in_out, ease_out, jitter, progress, spring,
};
use crate::editor::Step;
use crate::{DrawingAction, chrome};

/// How near the tap the second press of a double tap and drag must land, and how soon after it.
pub const DOUBLE_TAP_DISTANCE: f32 = 30.0;
pub const DOUBLE_TAP_SECONDS: f64 = 0.35;
/// The rectangle: the accent at half strength, its corners rounded this much, no border.
pub const BOX_ALPHA: f32 = 0.5;
pub const BOX_RADIUS: f32 = 4.0;
/// Dragged cells shown where they would land.
pub const LANDING_ALPHA: f32 = 0.5;
/// Within this far of the grid's left or right side a drag (or the rectangle) scrolls it, the
/// deeper the faster: this many units a second for each unit of depth.
pub const AUTO_SCROLL_BAND: f32 = 80.0;
pub const AUTO_SCROLL_SPEED: f32 = 6.25;

/// A key held down in keyframe mode shrinks to this, over [`KEY_PRESS_SECONDS`] (easing out); let go,
/// it springs back over [`KEY_RELEASE_SECONDS`] (damped [`KEY_RELEASE_DAMPING`]).
pub const KEY_PRESS_SCALE: f32 = 0.8;
pub const KEY_PRESS_SECONDS: f64 = 0.15;
pub const KEY_RELEASE_SECONDS: f64 = 0.2;
pub const KEY_RELEASE_DAMPING: f32 = 0.9;

/// The key held down (or springing back after): property row `row`'s key shown on scene frame
/// `frame`, its diamond `scale` times its size about its middle.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct KeyPress {
    pub row: u32,
    pub frame: u32,
    pub scale: f32,
}

/// A key let go, springing back from `from` since `since`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KeyRelease {
    row: usize,
    frame: u32,
    from: f32,
    since: f64,
}

/// A rectangle in the grid (x, y its top left).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GridRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The grid's part on the screen, in grid units: from `left` (how far it is scrolled), `width` wide
/// and `height` tall.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GridWindow {
    pub left: f32,
    pub width: f32,
    pub height: f32,
}

/// A cell drawn somewhere other than its own place: a drawing of row `row` (its place among the
/// scene's rows, for its thumbnail) or a group of rows' cell (`group`, `id` the group row's), at the
/// row whose top is `top`, over `length` frames from `start`, at `alpha`; lifted, grown `scale` times
/// about its middle.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GridCell {
    pub row: u32,
    pub id: u64,
    pub group: bool,
    pub top: f32,
    pub start: u32,
    pub length: u32,
    pub alpha: f32,
    pub scale: f32,
}

/// The picture of the dragged cells following the pointer: the held cell's, its middle at `x`, `y`,
/// at `alpha`.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GridPicture {
    pub cell: GridCell,
    pub x: f32,
    pub y: f32,
}

/// What the grid shows while it is pressed.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GridView {
    /// The rectangle drawing a selection (in front of the cells).
    pub selecting: Option<GridRect>,
    /// The press is the interface's to scroll the grid with.
    pub scrolling: bool,
    /// The held cell grown in its place (drawn over it).
    pub lifted: Option<GridCell>,
    /// Cells (drawings, or group rows' cells, by id) not drawn in their own places.
    pub hidden: Vec<u64>,
    /// Cells drawn elsewhere: the dragged ones where they would land, those they push where they
    /// would go.
    pub moved: Vec<GridCell>,
    /// The picture following the pointer, and how many cells are dragged (the count shows on it when
    /// more than one).
    pub picture: Option<GridPicture>,
    pub count: u32,
    /// How fast the grid should scroll by itself (units a second, negative to the left).
    pub auto_scroll: f32,
    /// Something is still changing (or waiting for the lift): draw again next frame.
    pub animating: bool,
    /// The key held down, or springing back after it was let go.
    pub key_press: Option<KeyPress>,
}

/// Where to open the drawing menu after a tap: over frame `frame`'s column, at height `y` (grid
/// units): the tapped drawing's row's top, or the middle of a tapped empty frame. `cell_menu`: a
/// transform row's cell was tapped, so its own one-item menu opens instead (the row's place among
/// the scene's rows, for `Session::row_cell_menu`). `key_menu`: a property row was tapped, so the
/// key menu opens (`Session::key_menu`), `y` that row's top.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct DrawingMenuAt {
    pub frame: u32,
    pub y: f32,
    pub cell_menu: Option<u32>,
    pub key_menu: bool,
}

/// What lies under a point of the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Spot {
    /// Row `row` (its place among the scene's rows) at frame `frame`.
    Cell { row: usize, frame: u32 },
    /// Keyframe mode's property row `key` at frame `frame`.
    Key { key: usize, frame: u32 },
    /// The paper's row, or below the rows.
    Paper,
}

/// A row as the grid lays it: its place among the scene's rows and its top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GridRow {
    pub index: usize,
    pub top: f32,
}

/// A cell the rectangle can take: a drawing on a row, or a group of rows' cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    Drawing { row: Id, drawing: Id },
    Group(Id),
}

/// The cell a press landed on, which a hold may lift: its row (place among the scene's rows), what
/// it is, its frames, and how far across it the press is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    row: usize,
    item: Dragged,
    start: u32,
    length: u32,
    grab: f32,
}

/// A selected cell's grip a press landed on: the drawing's id (or the group of rows' row's), its end
/// grip (`end`) or its start grip, and the frame that edge was on (the cell's first, or its last).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Gripped {
    id: Id,
    end: bool,
    edge: u32,
}

/// Where a drag is: the row place and frame under the pointer, and what landing there would do
/// (none: it can't).
#[derive(Clone, Debug, Default, PartialEq)]
struct Hover {
    over: Option<(usize, i64)>,
    plan: Option<MovePlan>,
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    /// Down, not yet moved past [`HOLD_SLOP`]; `boxing` when moving will draw the rectangle.
    Pressed { boxing: bool },
    /// Drawing the rectangle.
    Selecting,
    /// A pan the interface scrolls with.
    Scrolling,
    /// Held long enough: the cell lifted, the pointer then at `from`.
    Lifted { from: Vec2 },
    /// Let go after the lift without moving: shrinking back.
    Settling { since: f64 },
    /// Dragging the cells.
    Dragging(Hover),
    /// Let go where nothing lands: the picture fading from `from`, drifting by `drift`.
    Cancelling { since: f64, from: Vec2, drift: Vec2 },
    /// A selected cell's grip dragged: its edge follows the pointer.
    Retiming(Gripped),
}

/// A press on the grid and what it has become.
#[derive(Clone, Debug)]
pub(crate) struct GridPress {
    start: Vec2,
    at: Vec2,
    frame_width: f32,
    window: GridWindow,
    pressed: f64,
    phase: Phase,
    held: Option<Held>,
    /// What a drag takes: the held cell first, then the others selected with it.
    items: Vec<Dragged>,
    /// The rows dragged from have been checked for being locked or hidden; one was.
    checked: bool,
    refused: bool,
    /// Keyframe mode as it was before the lift turned it off.
    keyframes: Option<bool>,
    /// A key the press landed on, which a hold may lift (instead of a cell).
    key: Option<KeyDrag>,
    /// A selected cell's grip the press landed on, which moving retimes.
    grip: Option<Gripped>,
}

/// The grid's own state beside the press: the last tap (for a double tap), whether Select Multiple
/// armed the next drag, and the drawing the menu was opened on (its row and id).
#[derive(Clone, Debug, Default)]
pub(crate) struct GridState {
    pub press: Option<GridPress>,
    last_tap: Option<(Vec2, f64)>,
    pub armed: bool,
    /// Settings › Gestures › double tap and drag selects drawings.
    pub double_tap: bool,
    pub menu: Option<(usize, Id)>,
    /// A pinch on the frames: the frame width it started from.
    pub pinch: Option<f32>,
    /// A key let go, springing back.
    pub key_release: Option<KeyRelease>,
}

/// The least share of its starting frame width a pinch on the frames scales it to.
pub const PINCH_LEAST_SCALE: f32 = 0.05;

/// The frames `[first, last]` the grid's x range `x0..=x1` covers.
fn frames_of(x0: f32, x1: f32, fw: f32) -> (u32, u32) {
    (chrome::frame_at(x0, fw, 0.0), chrome::frame_at(x1, fw, 0.0))
}

/// The rectangle between two corners, kept inside the grid (x and y at least 0).
fn box_of(a: Vec2, b: Vec2) -> (Vec2, Vec2) {
    let lo = Vec2::new(a.x.min(b.x).max(0.0), a.y.min(b.y).max(0.0));
    let hi = Vec2::new(a.x.max(b.x).max(0.0), a.y.max(b.y).max(0.0));
    (lo, hi)
}

/// How fast the grid scrolls with the pointer at `x` in `window` (units a second), the grid
/// scrolling `most` at the most: the deeper into the band the faster, at most the band's depth's
/// worth (past the grid's side as at its edge); none toward an end the grid is already at.
fn auto_scroll(x: f32, window: GridWindow, most: f32) -> f32 {
    if !(x.is_finite() && window.left.is_finite() && window.width.is_finite()) {
        return 0.0;
    }
    let from_left = x - window.left;
    let from_right = window.left + window.width - x;
    let depth = |from: f32| (AUTO_SCROLL_BAND - from).clamp(0.0, AUTO_SCROLL_BAND) * AUTO_SCROLL_SPEED;
    if from_left < AUTO_SCROLL_BAND && window.left > 0.0 {
        -depth(from_left)
    } else if from_right < AUTO_SCROLL_BAND && from_left >= AUTO_SCROLL_BAND && window.left < most {
        depth(from_right)
    } else {
        0.0
    }
}

impl Editor {
    /// Settings › Gestures: whether a double tap and drag draws the selecting rectangle.
    pub fn set_double_tap_select(&mut self, on: bool) {
        self.grid.double_tap = on;
    }

    /// Two fingers pinch the frames: the frame width they scale from is the open clip's now. False
    /// (no pinch) while a drawing's grip is dragged.
    pub fn timeline_pinch_begin(&mut self) -> bool {
        if self.retime.is_some() {
            self.grid.pinch = None;
            return false;
        }
        self.grid.pinch = Some(self.frame_width.max(chrome::MIN_FRAME_WIDTH));
        true
    }

    /// The pinch moved: `scale` is the fingers' distance against their first, `x` their middle from
    /// the cells' left with the cells scrolled by `scroll`. The open clip's frame width becomes the
    /// starting one × `scale` (at least [`PINCH_LEAST_SCALE`] of it, kept within the timeline's
    /// least and most) and a drag in the frames is called off. Gives the scroll that keeps what was
    /// under the fingers' middle there (never below 0); without a pinch begun, `scroll` as it was.
    pub fn timeline_pinch(&mut self, scale: f32, x: f32, scroll: f32, now: f64) -> f32 {
        let Some(start) = self.grid.pinch else { return scroll };
        if self.grid.press.is_some() {
            self.grid_cancel(now);
        }
        let was = self.frame_width.max(chrome::MIN_FRAME_WIDTH);
        let scale = if scale.is_finite() { scale.max(PINCH_LEAST_SCALE) } else { 1.0 };
        self.set_frame_width(start * scale);
        let ratio = self.frame_width / was;
        let under = scroll + x;
        let to = under * ratio - x;
        if to.is_finite() { to.max(0.0) } else { scroll.max(0.0) }
    }

    /// The pinch is over.
    pub fn timeline_pinch_end(&mut self) {
        self.grid.pinch = None;
    }

    /// How many lines keyframe mode's block under each timeline row (its place) takes, while
    /// keyframe mode is on.
    fn grid_key_lines(&self) -> Vec<(usize, u32)> {
        if self.keyframe_mode { self.key_block_lines() } else { Vec::new() }
    }

    /// The grid's rows laid out: each shown row's place and top (keyframe mode's property rows under
    /// the rows whose blocks show, the paper's under its row), where the paper's row starts, and how
    /// many lines the property rows take in all (their headers counted).
    pub(crate) fn grid_rows(&self) -> (Vec<GridRow>, f32, usize) {
        let lines = self.grid_key_lines();
        let under = |i: usize| lines.iter().find(|(r, _)| *r == i).map_or(0, |(_, n)| *n);
        let shown = self.clip().map(|c| tooncraft_engine::groups::shown(&c.layers)).unwrap_or_default();
        let mut y = 0.0;
        let mut rows = Vec::with_capacity(shown.len());
        for index in shown {
            rows.push(GridRow { index, top: y });
            y += chrome::TIMELINE_ROW + under(index) as f32 * chrome::KEY_ROW;
        }
        (rows, y, lines.iter().map(|(_, n)| *n as usize).sum())
    }

    /// What is under `at` in the grid, frames `fw` wide.
    pub(crate) fn grid_spot(&self, at: Vec2, fw: f32) -> Spot {
        let frame = chrome::frame_at(at.x, fw, 0.0);
        let (rows, paper_top, keys) = self.grid_rows();
        let lines = self.grid_key_lines();
        // the property row on a line of the block of timeline row `index` from `band` down (a
        // header's line: the row under it), if `at` is in the band
        let key_at = |index: usize, band: f32| {
            let n = lines.iter().find(|(r, _)| *r == index).map_or(0, |(_, n)| *n);
            if keys == 0 || n == 0 || at.y < band || at.y >= band + n as f32 * chrome::KEY_ROW {
                return None;
            }
            let line = ((at.y - band) / chrome::KEY_ROW) as u32;
            let rows = self.key_rows();
            let block: Vec<usize> =
                (0..rows.len()).filter(|k| rows.get(*k).is_some_and(|r| r.block as usize == index)).collect();
            let key = block.iter().copied().find(|k| rows.get(*k).is_some_and(|r| r.line >= line));
            Some(Spot::Key { key: key.or(block.last().copied())?, frame })
        };
        for r in &rows {
            if at.y >= r.top && at.y < r.top + chrome::TIMELINE_ROW {
                return Spot::Cell { row: r.index, frame };
            }
            if let Some(spot) = key_at(r.index, r.top + chrome::TIMELINE_ROW) {
                return spot;
            }
        }
        // the paper's property rows under its row
        if let Some(paper) = self.clip().map(|c| c.layers.len())
            && let Some(spot) = key_at(paper, paper_top + chrome::TIMELINE_ROW)
        {
            return spot;
        }
        Spot::Paper
    }

    /// The key a press at `at` on the property rows takes (frames `fw` wide): the one in the cell
    /// under it, else, on a screen where small targets grow ([`Editor::touch_growth`]), the nearest
    /// key whose cell grown that much about its middle holds `at` (a press beside a key, on an
    /// empty frame or line of the property rows; never one on a timeline row's cells).
    pub(crate) fn key_spot(&self, at: Vec2, fw: f32) -> Option<(usize, u32)> {
        let Spot::Key { key, frame } = self.grid_spot(at, fw) else { return None };
        if self.key_on(key, frame).is_some() {
            return Some((key, frame));
        }
        let g = self.touch_growth();
        if g <= 1.0 {
            return None;
        }
        let (half_w, half_h) = (fw * g / 2.0, chrome::KEY_ROW * g / 2.0);
        let mut best: Option<((usize, u32), f32)> = None;
        for dy in [-chrome::KEY_ROW, 0.0, chrome::KEY_ROW] {
            for dx in [-fw, 0.0, fw] {
                let Spot::Key { key, frame } = self.grid_spot(at + Vec2::new(dx, dy), fw) else { continue };
                if self.key_on(key, frame).is_none() {
                    continue;
                }
                let middle = Vec2::new(
                    chrome::frame_x(frame, fw, 0.0) + fw / 2.0,
                    self.key_row_top(key) + chrome::KEY_ROW / 2.0,
                );
                let off = at - middle;
                if off.x.abs() > half_w || off.y.abs() > half_h {
                    continue;
                }
                // nearest by how far into its grown cell the press is
                let d = (off.x / half_w).hypot(off.y / half_h);
                if best.is_none_or(|(_, b)| d < b) {
                    best = Some(((key, frame), d));
                }
            }
        }
        best.map(|(spot, _)| spot)
    }

    /// The drawing at `frame` on row `row`, if any.
    fn drawing_on(&self, row: usize, frame: u32) -> Option<Id> {
        // a video row's one drawing is its pictures': no drawing of its own to act on
        let r = self.clip()?.layers.get(row).filter(|r| !r.is_video())?;
        r.drawings.get(r.drawing_at(frame)?).map(|d| d.id)
    }

    /// Whether a cell shows on `frame` of row `row`: a drawing, or a group of rows' cell.
    fn cell_on(&self, row: usize, frame: u32) -> bool {
        let Some(clip) = self.clip() else { return false };
        let Some(r) = clip.layers.get(row) else { return false };
        if r.is_group() {
            let (start, end) = group_span(clip, r);
            return (start..=end).contains(&frame);
        }
        // the camera's, a transform row's and a video row's one cell spans the clip
        if r.is_camera() || r.is_transform_layer() || r.is_video() {
            return (1..=clip.length()).contains(&frame);
        }
        r.drawing_at(frame).is_some()
    }

    /// The group of rows' cell on `frame` of row `row`: the group's id and its frames.
    fn group_cell_on(&self, row: usize, frame: u32) -> Option<(Id, std::ops::RangeInclusive<u32>)> {
        let clip = self.clip()?;
        let r = clip.layers.get(row).filter(|r| r.is_group())?;
        let (start, end) = group_span(clip, r);
        (start..=end).contains(&frame).then_some((r.id, start..=end))
    }

    /// The current drawing (the selected row's on the current frame).
    pub(crate) fn current_drawing_id(&self) -> Option<Id> {
        self.drawing_on(self.layer, self.frame)
    }

    /// The selected drawings: the current one and those selected beside it.
    pub(crate) fn chosen_drawings(&self) -> Vec<Id> {
        self.current_drawing_id().into_iter().chain(self.secondary_drawings.iter().copied()).collect()
    }

    /// The row (place among the scene's rows) drawing `id` is on.
    pub(crate) fn row_of_drawing(&self, id: Id) -> Option<usize> {
        self.clip()?.layers.iter().position(|r| r.drawing_index(id).is_some())
    }

    /// A tap on the grid at `at`: picks the key or the cell there; on the current drawing or one
    /// selected beside it, says where its menu opens (the selection kept).
    pub(crate) fn grid_tap(&mut self, at: Vec2, fw: f32) -> Option<DrawingMenuAt> {
        match self.grid_spot(at, fw) {
            Spot::Key { key, .. } => {
                let due = match self.key_spot(at, fw) {
                    Some((key, frame)) => self.tap_key(key, frame),
                    None => self.tap_key_space(key),
                };
                due.map(|key| DrawingMenuAt {
                    frame: self.frame,
                    y: self.key_row_top(key),
                    cell_menu: None,
                    key_menu: true,
                })
            }
            Spot::Cell { row, frame } => {
                let (rows, _, _) = self.grid_rows();
                let top = rows.iter().find(|r| r.index == row).map_or(0.0, |r| r.top);
                // a group of rows' cell selected beside, or the selected one tapped on the current
                // frame: its menu, over the current frame's column
                if let Some((id, span)) = self.group_cell_on(row, frame)
                    && (self.secondary_rows.contains(&id) || (row == self.layer && frame == self.frame))
                {
                    self.grid.menu = Some((row, id));
                    let frame = if span.contains(&self.frame) { self.frame } else { frame };
                    return Some(DrawingMenuAt { frame, y: top, cell_menu: None, key_menu: false });
                }
                // a transform row's cell selected beside, or the selected one tapped on the current
                // frame: its own menu, over the current frame's column
                let placed =
                    self.clip().and_then(|c| c.layers.get(row)).filter(|r| r.is_transform_layer()).map(|r| r.id);
                if let Some(id) = placed
                    && (self.secondary_rows.contains(&id) || (row == self.layer && frame == self.frame))
                {
                    self.grid.menu = None;
                    return Some(DrawingMenuAt {
                        frame: self.frame,
                        y: top,
                        cell_menu: Some(row as u32),
                        key_menu: false,
                    });
                }
                // the current drawing tapped on the current frame (or anywhere on it while the frames
                // are too narrow to pick one): its menu; on another of its frames the tap moves the
                // current frame there, as on any other drawing
                let tapped = self.drawing_on(row, frame);
                let on_current = row == self.layer && tapped.is_some() && tapped == self.current_drawing_id();
                let current = on_current && (frame == self.frame || fw < chrome::DISCRETE_FRAME_WIDTH);
                let beside = tapped.is_some_and(|d| self.secondary_drawings.contains(&d));
                if let Some(id) = tapped.filter(|_| current || beside) {
                    self.grid.menu = Some((row, id));
                    // over the tapped drawing: the current frame's column on the current one, else
                    // the tapped frame's
                    let frame = if current { self.frame } else { frame };
                    return Some(DrawingMenuAt { frame, y: top, cell_menu: None, key_menu: false });
                }
                // a tap that changes nothing on an empty frame: its menu, at the cell's middle
                let unchanged = row == self.layer && frame == self.frame;
                // keyframe mode's selected property rows let go
                self.let_key_rows_go();
                self.select_layer(row);
                self.go_to_frame(frame);
                if unchanged && !self.cell_on(row, frame) {
                    self.grid.menu = None;
                    return Some(DrawingMenuAt {
                        frame,
                        y: top + chrome::TIMELINE_ROW / 2.0,
                        cell_menu: None,
                        key_menu: false,
                    });
                }
                None
            }
            // the paper's row: it is selected, and the frame tapped becomes the current one
            Spot::Paper => {
                let (_, top, _) = self.grid_rows();
                if at.y >= top && at.y < top + chrome::TIMELINE_ROW && self.clip().is_some() {
                    self.select_paper();
                    self.go_to_frame(chrome::frame_at(at.x, fw, 0.0));
                }
                None
            }
        }
    }

    // ---- the press ----

    /// A press on the grid at `at`, frames `fw` wide, the grid's part on the screen `window`, at
    /// time `now` (seconds).
    pub fn grid_press(&mut self, at: Vec2, fw: f32, window: GridWindow, now: f64) {
        // a press before the last one's ending finished takes over from it
        if self.grid.press.is_some() {
            self.restore_keyframes();
            self.grid.press = None;
            self.changed();
        }
        let fw = if fw.is_finite() && fw > 0.0 { fw } else { chrome::FRAME_WIDTH };
        let near_tap = self.grid.last_tap.is_some_and(|(p, t)| {
            now >= t && now - t <= DOUBLE_TAP_SECONDS && (p - at).length() <= DOUBLE_TAP_DISTANCE
        });
        let boxing = self.grid.armed || (self.grid.double_tap && near_tap);
        let held = if boxing { None } else { self.held_at(at, fw) };
        let key = match self.key_spot(at, fw) {
            Some((row, frame)) if !boxing => self.key_pick_at(row).map(|pick| KeyDrag::new(pick, frame)),
            _ => None,
        };
        let grip = if boxing { None } else { self.grip_at(at, fw) };
        self.grid.key_release = None;
        self.grid.press = Some(GridPress {
            start: at,
            at,
            frame_width: fw,
            window,
            pressed: now,
            phase: Phase::Pressed { boxing },
            held,
            items: Vec::new(),
            checked: false,
            refused: false,
            keyframes: None,
            key,
            grip,
        });
    }

    /// The grip of a selected cell under `at` (frames `fw` wide), if any: each end's handle of the
    /// chosen drawings' cells and of the selected group of rows' cell, with its reach round it
    /// ([`chrome::grip_hits`], grown for this screen as [`Editor::touch_growth`] says). Where two
    /// meet, the one drawn last takes it: the lower row's, the later cell's, a cell's end over its
    /// start.
    fn grip_at(&self, at: Vec2, fw: f32) -> Option<Gripped> {
        let clip = self.clip()?;
        let (rows, _, _) = self.grid_rows();
        // each cell with grips: its place among the grid's rows, id, first frame and length
        let mut cells: Vec<(usize, Id, u32, u32)> = Vec::new();
        for id in self.chosen_drawings() {
            let Some(k) = self.row_of_drawing(id) else { continue };
            let Some(d) = clip.layers.get(k).and_then(|r| r.drawings.get(r.drawing_index(id)?)) else { continue };
            if let Some(place) = rows.iter().position(|r| r.index == k) {
                cells.push((place, id, d.start, d.length));
            }
        }
        if let Some(id) = self.selected_group_cell()
            && let Some(k) = clip.layers.iter().position(|r| r.id == id)
            && let Some(r) = clip.layers.get(k)
            && let Some(place) = rows.iter().position(|g| g.index == k)
        {
            let (first, last) = group_span(clip, r);
            cells.push((place, id, first, last.max(first) - first + 1));
        }
        cells.sort_by_key(|&(place, _, start, _)| (place, start));
        let mut found = None;
        for (place, id, start, length) in cells {
            let Some(top) = rows.get(place).map(|r| r.top) else { continue };
            let (x, width) = (chrome::frame_x(start, fw, 0.0), chrome::cell_width(length, fw));
            let hits = chrome::grip_hits(x, width, top, self.touch_growth());
            for (end, hit) in [(false, hits.first()), (true, hits.get(1))] {
                let inside = hit.is_some_and(|b| at.x >= b.x && at.x < b.right() && at.y >= b.y && at.y < b.bottom());
                if inside {
                    let edge = if end { start.saturating_add(length.max(1) - 1) } else { start };
                    found = Some(Gripped { id, end, edge });
                }
            }
        }
        found
    }

    /// The grip held follows the pointer at `x` (kept inside `window`; frames `fw` wide): the start
    /// grip takes the frame under it as the cell's first, the end grip the frame left of it as its
    /// last (from frame 1).
    fn retime_follow(&mut self, grip: Gripped, x: f32, fw: f32, window: GridWindow) {
        let x = x.clamp(window.left, window.left + window.width.max(0.0));
        let column = chrome::frame_at(x, fw, 0.0);
        let to = if grip.end { column.saturating_sub(1).max(1) } else { column };
        let frames = (i64::from(to) - i64::from(grip.edge)).clamp(i64::from(i32::MIN), i64::from(i32::MAX));
        self.retime_to(frames as i32);
    }

    /// The cell under `at` a hold could lift: a drawing on a row, or a group of rows' cell; none
    /// while a grip retimes, or for a drawing whose row is inside a selected group (its group's cell
    /// carries it).
    fn held_at(&self, at: Vec2, fw: f32) -> Option<Held> {
        if self.retime.is_some() {
            return None;
        }
        let Spot::Cell { row, frame } = self.grid_spot(at, fw) else { return None };
        let clip = self.clip()?;
        let r = clip.layers.get(row)?;
        let (item, start, length) = if r.is_group() {
            let (s, e) = group_span(clip, r);
            if !(s..=e).contains(&frame) {
                return None;
            }
            (Dragged::Group(r.id), s, e - s + 1)
        } else {
            let d = r.drawings.get(r.drawing_at(frame)?)?;
            (Dragged::Drawing(d.id), d.start, d.length)
        };
        if !self.draggable(item) {
            return None;
        }
        Some(Held { row, item, start, length, grab: at.x - chrome::frame_x(start, fw, 0.0) })
    }

    /// Whether `item` can be dragged: on a row the grid shows, and a drawing not inside a selected
    /// group of rows.
    fn draggable(&self, item: Dragged) -> bool {
        let Some(clip) = self.clip() else { return false };
        let row = match item {
            Dragged::Group(id) => clip.layers.iter().position(|r| r.id == id && r.is_group()),
            Dragged::Drawing(id) => self.row_of_drawing(id),
        };
        let Some(row) = row else { return false };
        if !tooncraft_engine::groups::shown(&clip.layers).contains(&row) {
            return false;
        }
        if let Dragged::Drawing(_) = item {
            let selected =
                |k: usize| clip.layers.get(k).is_some_and(|g| k == self.layer || self.secondary_rows.contains(&g.id));
            if tooncraft_engine::groups::ancestors(&clip.layers, row).into_iter().any(selected) {
                return false;
            }
        }
        true
    }

    /// Whether `item` is selected: the current drawing or one beside it, or the selected row's or a
    /// row beside it's group cell.
    fn cell_selected(&self, item: Dragged) -> bool {
        match item {
            Dragged::Drawing(id) => self.chosen_drawings().contains(&id),
            Dragged::Group(id) => {
                self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| r.id == id)
                    || self.secondary_rows.contains(&id)
            }
        }
    }

    /// What dragging `held` takes: it alone, or, when it is selected, every selected cell.
    fn drag_items(&self, held: Dragged) -> Vec<Dragged> {
        let mut items = vec![held];
        if !self.cell_selected(held) {
            return items;
        }
        let Some(clip) = self.clip() else { return items };
        let primary_group = clip.layers.get(self.layer).filter(|r| r.is_group()).map(|r| Dragged::Group(r.id));
        let groups = self.secondary_rows.iter().filter(|id| clip.layers.iter().any(|r| r.id == **id && r.is_group()));
        let others = self
            .chosen_drawings()
            .into_iter()
            .map(Dragged::Drawing)
            .chain(primary_group)
            .chain(groups.map(|id| Dragged::Group(*id)));
        for item in others {
            if !items.contains(&item) && self.draggable(item) {
                items.push(item);
            }
        }
        items
    }

    /// Settings' Drag and Drop Hold Delay: how long a key is held before it lifts (0 to 0.5 s).
    pub fn set_keyframe_hold(&mut self, seconds: f64) {
        self.keyframe_hold = if seconds.is_finite() { seconds.clamp(0.0, 0.5) } else { KEY_HOLD_SECONDS };
    }

    /// Lifts the held cell (or key) once the press has been held long enough.
    fn grid_advance(&mut self, now: f64) {
        let hold = self.keyframe_hold;
        let key = self.grid.press.as_ref().and_then(|p| match (&p.phase, &p.key) {
            (Phase::Pressed { boxing: false }, Some(k)) if now >= p.pressed + hold => Some(k.clone()),
            _ => None,
        });
        if let Some(k) = key {
            let items = self.key_drag_items(&k.pick, k.frame);
            if let Some(p) = self.grid.press.as_mut() {
                if let Some(held) = p.key.as_mut() {
                    held.keys = items;
                }
                p.phase = Phase::Lifted { from: p.at };
            }
            self.changed();
            return;
        }
        self.let_go_of_keys_gone();
        let lift = self.grid.press.as_ref().and_then(|p| match (&p.phase, p.held) {
            (Phase::Pressed { boxing: false }, Some(h)) if now >= p.pressed + HOLD_SECONDS => Some(h),
            _ => None,
        });
        let Some(held) = lift else { return };
        let items = self.drag_items(held.item);
        let keyframes = self.keyframe_mode;
        self.keyframe_mode = false;
        if let Some(p) = self.grid.press.as_mut() {
            p.items = items;
            p.keyframes = Some(keyframes);
            p.phase = Phase::Lifted { from: p.at };
        }
        self.changed();
    }

    /// Keyframe mode back as it was before the lift.
    fn restore_keyframes(&mut self) {
        if let Some(on) = self.grid.press.as_mut().and_then(|p| p.keyframes.take()) {
            self.keyframe_mode = on;
            self.changed();
        }
    }

    /// The grid was scrolled to `left` (its part on the screen's left edge, grid units) while
    /// pressed: by itself near a side, or otherwise. What the press reaches and how fast the grid
    /// scrolls by itself follow the part shown.
    pub fn grid_scrolled(&mut self, left: f32) {
        if let Some(p) = self.grid.press.as_mut()
            && left.is_finite()
        {
            p.window.left = left.max(0.0);
        }
    }

    /// How far the frames grid scrolls at most, `width` wide with frames `frame_width` wide (see
    /// [`chrome::timeline_scroll_most`]).
    pub fn timeline_scroll_most(&self, frame_width: f32, width: f32) -> f32 {
        chrome::timeline_scroll_most(frame_width, self.clip().map_or(1, Clip::length), width)
    }

    /// The press has moved to `at`.
    pub fn grid_move(&mut self, at: Vec2, now: f64) {
        self.grid_advance(now);
        let Some(p) = self.grid.press.as_mut() else { return };
        p.at = at;
        match p.phase {
            // a selected cell's grip moved before the hold: it retimes them from here on
            Phase::Pressed { boxing: false } if (at - p.start).length() > HOLD_SLOP && p.grip.is_some() => {
                let (grip, fw, window) = (p.grip, p.frame_width, p.window);
                let Some(g) = grip else { return };
                let began = self.retime_drawing_begin(g.id, g.end);
                if let Some(p) = self.grid.press.as_mut() {
                    p.phase = if began { Phase::Retiming(g) } else { Phase::Scrolling };
                }
                if began {
                    self.retime_follow(g, at.x, fw, window);
                }
            }
            Phase::Retiming(g) => {
                let (fw, window) = (p.frame_width, p.window);
                self.retime_follow(g, at.x, fw, window);
            }
            Phase::Pressed { boxing } if (at - p.start).length() > HOLD_SLOP => {
                p.phase = if boxing { Phase::Selecting } else { Phase::Scrolling };
                if boxing {
                    self.select_in_box();
                }
            }
            Phase::Selecting => self.select_in_box(),
            Phase::Lifted { from } if (at - from).length() > START_DISTANCE => {
                p.phase = Phase::Dragging(Hover::default());
                if p.key.is_some() { self.key_hover() } else { self.hover() }
            }
            Phase::Dragging(_) => {
                if p.key.is_some() {
                    self.key_hover();
                } else {
                    self.hover();
                }
            }
            _ => {}
        }
    }

    /// Works out how far the dragged keys move with the pointer where it is now: the frame under it
    /// less the held key's (kept so that each stays within its bounds). The first time, a locked or
    /// hidden row says so and nothing moves.
    fn key_hover(&mut self) {
        self.let_go_of_keys_gone();
        let Some(p) = self.grid.press.as_ref() else { return };
        if !p.checked {
            // the row of the block the held key is in
            let row = p.key.as_ref().and_then(|k| self.key_block_of(&k.pick));
            let refusal = row.and_then(|r| self.key_drag_refusal(r));
            if let Some(k) = self.grid.press.as_mut().and_then(|p| {
                p.checked = true;
                p.key.as_mut()
            }) {
                k.refused = refusal.is_some();
            }
            if refusal.is_some() {
                self.locked_prompt = refusal;
            }
        }
        let Some(p) = self.grid.press.as_ref() else { return };
        let Some(k) = p.key.as_ref().filter(|k| !k.refused) else { return };
        let w = p.window;
        let x = p.at.x.clamp(w.left, w.left + w.width.max(0.0));
        let frame = chrome::frame_at(x, p.frame_width, 0.0);
        let Some(keys) = self.key_places(&k.keys) else { return };
        let shift = self.key_shift(&keys, i64::from(frame) - i64::from(k.frame));
        if let Some(k) = self.grid.press.as_mut().and_then(|p| p.key.as_mut())
            && k.shift != shift
        {
            k.shift = shift;
            self.changed();
        }
    }

    /// The keys held no longer show (another drawing reached while the frames play or by a shortcut,
    /// their row gone): the drag is over, and stays so should they show again.
    fn let_go_of_keys_gone(&mut self) {
        let gone = self.grid.press.as_ref().is_some_and(|p| {
            matches!(p.phase, Phase::Lifted { .. } | Phase::Dragging(_))
                && p.key.as_ref().is_some_and(|k| !k.refused && self.key_places(&k.keys).is_none())
        });
        if gone && let Some(k) = self.grid.press.as_mut().and_then(|p| p.key.as_mut()) {
            k.refused = true;
            k.shift = 0;
            self.changed();
        }
    }

    /// The keys a drag moves and how far, while it does.
    pub(super) fn key_drag_now(&self) -> Option<(Vec<(usize, i64)>, i64)> {
        let p = self.grid.press.as_ref()?;
        let k = p.key.as_ref()?;
        if !matches!(p.phase, Phase::Dragging(_)) || k.refused {
            return None;
        }
        Some((self.key_places(&k.keys)?, k.shift))
    }

    /// The row place and frame under the dragging pointer: none above or below the grid; the row
    /// past the last keeps what was planned (`Err`).
    fn hover_spot(&self) -> Result<Option<(usize, i64)>, ()> {
        let Some(p) = self.grid.press.as_ref() else { return Ok(None) };
        let Some(held) = p.held else { return Ok(None) };
        let w = p.window;
        if p.at.y < 0.0 || p.at.y >= w.height {
            return Ok(None);
        }
        let x = p.at.x.clamp(w.left, w.left + w.width.max(0.0));
        let frame = (((x - held.grab) / p.frame_width).trunc() as i64 + 1).max(1);
        let (rows, _, _) = self.grid_rows();
        let place = (p.at.y / chrome::TIMELINE_ROW).floor() as usize;
        match place.cmp(&rows.len()) {
            std::cmp::Ordering::Less => Ok(Some((place, frame))),
            std::cmp::Ordering::Equal => Err(()),
            std::cmp::Ordering::Greater => Ok(None),
        }
    }

    /// Works out where the dragged cells would land with the pointer where it is now.
    fn hover(&mut self) {
        let Ok(over) = self.hover_spot() else { return };
        let Some(p) = self.grid.press.as_ref() else { return };
        if let Phase::Dragging(h) = &p.phase
            && h.over == over
            && p.checked
        {
            return;
        }
        // the first time: dragged from a locked or hidden row, the alert, and nothing lands
        if !p.checked {
            let refusal = self.drag_refusal(&p.items);
            if let Some(p) = self.grid.press.as_mut() {
                p.checked = true;
                p.refused = refusal.is_some();
            }
            if refusal.is_some() {
                self.locked_prompt = refusal;
            }
        }
        let Some(p) = self.grid.press.as_ref() else { return };
        let plan = match (over, p.refused) {
            (Some((place, frame)), false) => {
                let (rows, _, _) = self.grid_rows();
                let rows: Vec<usize> = rows.iter().map(|r| r.index).collect();
                self.clip().and_then(|c| c.plan_move(&rows, &p.items, 0, place, frame, self.magnetic))
            }
            _ => None,
        };
        if let Some(p) = self.grid.press.as_mut() {
            p.phase = Phase::Dragging(Hover { over, plan });
        }
        self.changed();
    }

    /// The alert for a drag from a locked or hidden row, if it is one.
    fn drag_refusal(&self, items: &[Dragged]) -> Option<LockedGroup> {
        let clip = self.clip()?;
        items.iter().find_map(|item| {
            let row = match *item {
                Dragged::Group(id) => clip.layers.iter().find(|r| r.id == id),
                Dragged::Drawing(id) => clip.layers.iter().find(|r| r.drawing_index(id).is_some()),
            }?;
            let why = if row.locked {
                Refused::RowLocked
            } else if !row.visible {
                Refused::RowHidden
            } else {
                return None;
            };
            Some(LockedGroup { list: LayerList::Rows, id: row.id, why })
        })
    }

    /// The press is let go: a tap picks what it landed on (and may open the drawing menu); a
    /// rectangle keeps what it selected; dragged cells land (one undo step, the current frame going
    /// to the frame under the pointer) or go back.
    pub fn grid_release(&mut self, now: f64) -> Option<DrawingMenuAt> {
        self.grid_advance(now);
        self.release_key(now);
        let p = self.grid.press.as_ref()?;
        let (start, at, fw, pressed) = (p.start, p.at, p.frame_width, p.pressed);
        match p.phase.clone() {
            Phase::Pressed { .. } => {
                self.grid.press = None;
                self.grid.last_tap = Some((start, now));
                self.grid_tap(start, fw)
            }
            Phase::Selecting => {
                self.grid.press = None;
                self.grid.armed = false;
                self.grid.last_tap = None;
                self.changed();
                None
            }
            Phase::Scrolling => {
                self.grid.press = None;
                self.grid.last_tap = None;
                None
            }
            Phase::Retiming(_) => {
                self.grid.press = None;
                self.grid.last_tap = None;
                self.retime_end();
                None
            }
            Phase::Lifted { .. } if p.key.is_some() => {
                self.grid.press = None;
                self.grid.last_tap = None;
                self.changed();
                None
            }
            Phase::Lifted { .. } => {
                self.restore_keyframes();
                if let Some(p) = self.grid.press.as_mut() {
                    p.phase = Phase::Settling { since: now };
                }
                self.changed();
                None
            }
            Phase::Dragging(_) if p.key.is_some() => {
                let k = p.key.clone()?;
                self.grid.press = None;
                self.grid.last_tap = None;
                if let Some(keys) = self.key_places(&k.keys).filter(|_| !k.refused) {
                    self.move_keys(&keys, k.shift);
                }
                self.changed();
                None
            }
            Phase::Dragging(h) => {
                self.restore_keyframes();
                self.grid.last_tap = None;
                match (h.over, h.plan) {
                    (Some((_, frame)), Some(plan)) => {
                        self.grid.press = None;
                        if !plan.identity {
                            self.step(Step::DrawingsMoved, |e| e.clip_mut().is_some_and(|c| c.apply_move(&plan)));
                        }
                        self.go_to_frame(u32::try_from(frame).unwrap_or(1));
                    }
                    _ => {
                        let (dx, dy) = jitter(pressed + now);
                        if let Some(p) = self.grid.press.as_mut() {
                            p.phase =
                                Phase::Cancelling { since: now, from: at, drift: Vec2::new(dx, dy) * CANCEL_DRIFT };
                        }
                    }
                }
                self.changed();
                None
            }
            Phase::Settling { .. } | Phase::Cancelling { .. } => None,
        }
    }

    /// The system took the press away: a lifted cell settles back, dragged ones go back.
    pub fn grid_cancel(&mut self, now: f64) {
        // a key held springs back where it was (dragged ones go back)
        self.release_key(now);
        let back = self.grid.press.as_ref().and_then(|p| p.key.as_ref()).map(|k| k.frame);
        if let (Some(r), Some(frame)) = (self.grid.key_release.as_mut(), back) {
            r.frame = frame;
        }
        self.restore_keyframes();
        self.grid.last_tap = None;
        let Some(p) = self.grid.press.as_mut() else { return };
        // a grip dragged keeps where it went (one undo step)
        if matches!(p.phase, Phase::Retiming(_)) {
            self.grid.press = None;
            self.retime_end();
            self.changed();
            return;
        }
        // a key lifted or dragged goes back
        if p.key.is_some() && matches!(p.phase, Phase::Lifted { .. } | Phase::Dragging(_)) {
            self.grid.press = None;
            self.changed();
            return;
        }
        match p.phase {
            Phase::Selecting => {
                self.grid.armed = false;
                self.grid.press = None;
            }
            Phase::Lifted { .. } => p.phase = Phase::Settling { since: now },
            Phase::Dragging(_) => {
                let (dx, dy) = jitter(p.pressed + now);
                p.phase = Phase::Cancelling { since: now, from: p.at, drift: Vec2::new(dx, dy) * CANCEL_DRIFT };
            }
            Phase::Settling { .. } | Phase::Cancelling { .. } => {}
            _ => self.grid.press = None,
        }
        self.changed();
    }

    /// A cell as the grid would draw it in its own place (none when it isn't there).
    fn grid_cell(&self, item: Dragged) -> Option<GridCell> {
        let clip = self.clip()?;
        let (rows, _, _) = self.grid_rows();
        let (row, id, group, start, length) = match item {
            Dragged::Group(id) => {
                let k = clip.layers.iter().position(|r| r.id == id)?;
                let (s, e) = group_span(clip, clip.layers.get(k)?);
                (k, id, true, s, e - s + 1)
            }
            Dragged::Drawing(id) => {
                let k = self.row_of_drawing(id)?;
                let r = clip.layers.get(k)?;
                let d = r.drawings.get(r.drawing_index(id)?)?;
                (k, id, false, d.start, d.length)
            }
        };
        let top = rows.iter().find(|r| r.index == row)?.top;
        Some(GridCell { row: row as u32, id, group, top, start, length, alpha: 1.0, scale: 1.0 })
    }

    /// The key a press holds down at `now`: its row, where it shows and how far it has shrunk
    /// (none for a press on anything else, or one that became a scroll or a rectangle).
    fn key_held(&self, now: f64) -> Option<KeyPress> {
        let p = self.grid.press.as_ref()?;
        let k = p.key.as_ref()?;
        let frame = match &p.phase {
            Phase::Pressed { boxing: false } | Phase::Lifted { .. } => k.frame,
            Phase::Dragging(_) if !k.refused => {
                u32::try_from(i64::from(k.frame) + k.shift).ok().filter(|f| *f >= 1).unwrap_or(k.frame)
            }
            Phase::Dragging(_) => k.frame,
            _ => return None,
        };
        let t = ease_out(progress(now, p.pressed, KEY_PRESS_SECONDS));
        let row = self.key_place(&k.pick)? as u32;
        Some(KeyPress { row, frame, scale: 1.0 + (KEY_PRESS_SCALE - 1.0) * t })
    }

    /// The key held at `now` starts springing back (the press is over).
    fn release_key(&mut self, now: f64) {
        self.grid.key_release =
            self.key_held(now).map(|k| KeyRelease { row: k.row as usize, frame: k.frame, from: k.scale, since: now });
    }

    /// The key springing back at `now`, while it does.
    fn key_springing(&mut self, now: f64) -> Option<KeyPress> {
        let r = self.grid.key_release?;
        let t = progress(now, r.since, KEY_RELEASE_SECONDS);
        if t >= 1.0 {
            self.grid.key_release = None;
            return None;
        }
        let scale = r.from + (1.0 - r.from) * spring(t, KEY_RELEASE_DAMPING);
        Some(KeyPress { row: r.row as u32, frame: r.frame, scale })
    }

    /// What the grid shows while pressed at `now` (none once the press and its ending are over).
    pub fn grid_view(&mut self, now: f64) -> Option<GridView> {
        self.grid_advance(now);
        // endings that have finished
        let over = self.grid.press.as_ref().is_some_and(|p| match p.phase {
            Phase::Settling { since } | Phase::Cancelling { since, .. } => now >= since + ANIMATION_SECONDS,
            _ => false,
        });
        if over {
            self.grid.press = None;
            self.changed();
        }
        let springing = self.key_springing(now);
        let held = self.key_held(now);
        let Some(p) = self.grid.press.as_ref() else {
            return springing.map(|k| GridView {
                selecting: None,
                scrolling: false,
                lifted: None,
                hidden: Vec::new(),
                moved: Vec::new(),
                picture: None,
                count: 0,
                auto_scroll: 0.0,
                animating: true,
                key_press: Some(k),
            });
        };
        let mut view = GridView {
            selecting: None,
            scrolling: false,
            lifted: None,
            hidden: Vec::new(),
            moved: Vec::new(),
            picture: None,
            count: p.items.len() as u32,
            auto_scroll: 0.0,
            animating: false,
            key_press: held.or(springing),
        };
        let held = p.held.and_then(|h| self.grid_cell(h.item));
        let most = self.timeline_scroll_most(p.frame_width, p.window.width);
        match &p.phase {
            Phase::Pressed { boxing } => view.animating = !boxing && (p.held.is_some() || p.key.is_some()),
            Phase::Selecting => {
                let (lo, hi) = box_of(p.start, p.at);
                view.selecting = Some(GridRect { x: lo.x, y: lo.y, width: hi.x - lo.x, height: hi.y - lo.y });
                view.auto_scroll = auto_scroll(p.at.x, p.window, most);
            }
            Phase::Scrolling => view.scrolling = true,
            Phase::Retiming(_) => view.auto_scroll = auto_scroll(p.at.x, p.window, most),
            Phase::Lifted { .. } => {
                let t = progress(now, p.pressed + HOLD_SECONDS, ANIMATION_SECONDS);
                view.lifted = held.map(|c| GridCell { scale: 1.0 + (LIFT_SCALE - 1.0) * ease_in_out(t), ..c });
                view.animating = t < 1.0;
            }
            Phase::Settling { since } => {
                let t = progress(now, *since, ANIMATION_SECONDS);
                view.lifted = held.map(|c| GridCell { scale: LIFT_SCALE - (LIFT_SCALE - 1.0) * ease_in_out(t), ..c });
                view.animating = true;
            }
            Phase::Dragging(h) => {
                view.auto_scroll = auto_scroll(p.at.x, p.window, most);
                view.hidden = p
                    .items
                    .iter()
                    .map(|i| match i {
                        Dragged::Drawing(id) | Dragged::Group(id) => *id,
                    })
                    .collect();
                match &h.plan {
                    Some(plan) => self.landing_cells(plan, &p.items, &mut view),
                    None => {
                        view.picture = held.map(|cell| GridPicture { cell, x: p.at.x, y: p.at.y });
                    }
                }
            }
            Phase::Cancelling { since, from, drift } => {
                let t = progress(now, *since, ANIMATION_SECONDS);
                let e = ease_in(t);
                let at = *from + *drift * e;
                view.picture = held.map(|c| GridPicture { cell: GridCell { alpha: 1.0 - e, ..c }, x: at.x, y: at.y });
                view.animating = true;
            }
        }
        view.animating |= view.auto_scroll != 0.0 || springing.is_some();
        Some(view)
    }

    /// The cells of a drag over a spot where they land: the dragged ones there, half seen; those
    /// they push where they would go.
    fn landing_cells(&self, plan: &MovePlan, items: &[Dragged], view: &mut GridView) {
        let Some(clip) = self.clip() else { return };
        let (rows, _, _) = self.grid_rows();
        let top_of = |row: Id| {
            let k = clip.layers.iter().position(|r| r.id == row)?;
            rows.iter().find(|r| r.index == k).map(|r| r.top)
        };
        for item in items {
            let Some(cell) = self.grid_cell(*item) else { continue };
            let alpha = LANDING_ALPHA;
            let moved = match item {
                Dragged::Drawing(id) => match plan.drawings.iter().find(|m| m.drawing == *id) {
                    Some(m) => top_of(m.row).map(|top| GridCell { top, start: m.start, alpha, ..cell }),
                    None => Some(GridCell { alpha, ..cell }),
                },
                Dragged::Group(id) => {
                    let d = plan.groups.iter().find(|(g, _)| g == id).map_or(0, |(_, d)| *d);
                    let start = u32::try_from((i64::from(cell.start) + d).max(1)).unwrap_or(1);
                    Some(GridCell { start, alpha, ..cell })
                }
            };
            view.moved.extend(moved);
        }
        // the drawings a move pushes along
        for m in plan.drawings.iter().filter(|m| !items.contains(&Dragged::Drawing(m.drawing))) {
            let Some(cell) = self.grid_cell(Dragged::Drawing(m.drawing)) else { continue };
            let Some(top) = top_of(m.row) else { continue };
            view.hidden.push(m.drawing);
            view.moved.push(GridCell { top, start: m.start, ..cell });
        }
    }

    // ---- the rectangle ----

    /// The cells meeting the grid's rectangle `lo`..`hi` (frames `fw` wide).
    fn cells_in(&self, lo: Vec2, hi: Vec2, fw: f32) -> Vec<Taken> {
        let Some(clip) = self.clip() else { return Vec::new() };
        let (rows, _, _) = self.grid_rows();
        let mut out = Vec::new();
        for r in rows {
            if hi.y < r.top || lo.y > r.top + chrome::TIMELINE_ROW {
                continue;
            }
            let Some(row) = clip.layers.get(r.index) else { continue };
            let meets = |start: u32, length: u32| {
                let x0 = chrome::frame_x(start, fw, 0.0);
                let x1 = x0 + chrome::cell_width(length, fw);
                lo.x <= x1 && hi.x >= x0
            };
            if row.is_group() {
                let (start, end) = group_span(clip, row);
                if meets(start, end - start + 1) {
                    out.push(Taken::Group(row.id));
                }
                continue;
            }
            for d in row.drawings.iter().filter(|d| meets(d.start, d.length)) {
                out.push(Taken::Drawing { row: row.id, drawing: d.id });
            }
        }
        out
    }

    /// Selects what the rectangle meets beside the current drawing, lets go of what it left, and
    /// keeps the current frame and the selected row inside it.
    fn select_in_box(&mut self) {
        let Some(p) = self.grid.press.clone() else { return };
        let fw = p.frame_width;
        let (lo, hi) = box_of(p.start, p.at);
        // in keyframe mode: the property rows it spans and the keys it meets
        if self.keyframe_mode {
            self.select_keys_in(lo, hi, fw);
        }
        // the selected row stays inside the rectangle's rows (a row with its block of property rows
        // under it): the row under the pointer otherwise
        let (rows, _, _) = self.grid_rows();
        let lines = self.grid_key_lines();
        let under = |i: usize| lines.iter().find(|(r, _)| *r == i).map_or(0, |(_, n)| *n) as f32 * chrome::KEY_ROW;
        let covers = |r: &GridRow| hi.y >= r.top && lo.y <= r.top + chrome::TIMELINE_ROW + under(r.index);
        if rows.iter().find(|r| r.index == self.layer).is_some_and(|r| !covers(r))
            && let Some(under) = rows.iter().rfind(|r| r.top <= p.at.y.max(0.0))
        {
            self.select_layer(under.index);
        }
        let hits = self.cells_in(lo, hi, fw);
        // the current frame stays inside the rectangle's frames while it takes anything
        let current = self.current_drawing_id();
        let takes_any = hits.iter().any(|t| !matches!(t, Taken::Drawing { drawing, .. } if Some(*drawing) == current));
        let (first, last) = frames_of(lo.x, hi.x, fw);
        if takes_any && !(first..=last).contains(&self.frame) {
            let to = if self.frame < first { first } else { last };
            self.go_to_frame(to);
        }
        let current = self.current_drawing_id();
        let primary_row = self.clip().and_then(|c| c.layers.get(self.layer)).map(|r| r.id);
        let drawings: Vec<(Id, Id)> = hits
            .iter()
            .filter_map(|t| match t {
                Taken::Drawing { row, drawing } if Some(*drawing) != current => Some((*row, *drawing)),
                _ => None,
            })
            .collect();
        // those let go take their layers with them (their rows stay)
        let gone: Vec<Id> =
            self.secondary_drawings.iter().copied().filter(|d| !drawings.iter().any(|(_, k)| k == d)).collect();
        let layers_of = |e: &Editor, id: Id| -> Vec<Id> {
            e.clip()
                .into_iter()
                .flat_map(|c| &c.layers)
                .flat_map(|r| &r.drawings)
                .filter(|d| d.id == id)
                .flat_map(|d| d.layers.iter().filter(|l| l.depth == 0).map(|l| l.id))
                .collect()
        };
        for d in gone {
            let layers = layers_of(self, d);
            self.secondary_layers.retain(|l| !layers.contains(l));
        }
        self.secondary_drawings = drawings.iter().map(|(_, d)| *d).collect();
        let add_row = |rows: &mut Vec<Id>, id: Id| {
            if Some(id) != primary_row && !rows.contains(&id) {
                rows.push(id);
            }
        };
        for t in &hits {
            match t {
                Taken::Drawing { row, drawing } if Some(*drawing) != current => {
                    add_row(&mut self.secondary_rows, *row);
                    for l in layers_of(self, *drawing) {
                        if !self.secondary_layers.contains(&l) {
                            self.secondary_layers.push(l);
                        }
                    }
                }
                Taken::Group(row) => add_row(&mut self.secondary_rows, *row),
                Taken::Drawing { .. } => {}
            }
        }
        self.tidy_secondary();
        self.changed();
    }

    /// The drawing menu's Select Multiple: the next drag in the grid draws the rectangle.
    pub fn arm_select_multiple(&mut self) {
        self.grid.armed = true;
    }

    // ---- the drawing menu ----

    /// The drawing the menu was opened on: its row and id (the current drawing when the menu came
    /// from elsewhere).
    fn menu_drawing(&self) -> Option<(usize, Id)> {
        self.grid
            .menu
            .filter(|(row, id)| self.row_of_drawing(*id) == Some(*row))
            .or_else(|| Some((self.layer, self.current_drawing_id()?)))
    }

    /// The layers of drawing `id` that aren't groups, the bottom one first.
    fn plain_layers(&self, id: Id) -> Vec<Id> {
        let clip = self.clip();
        let d = clip.into_iter().flat_map(|c| &c.layers).flat_map(|r| &r.drawings).find(|d| d.id == id);
        d.map(|d| d.layers.iter().rev().filter(|l| !l.is_group()).map(|l| l.id).collect()).unwrap_or_default()
    }

    /// Whether Select All Layers has something to do on drawing `id`: two layers or more, a group
    /// counted as one, and a layer that isn't a group among them.
    fn can_select_all_layers(&self, id: Id) -> bool {
        let clip = self.clip();
        let d = clip.into_iter().flat_map(|c| &c.layers).flat_map(|r| &r.drawings).find(|d| d.id == id);
        d.is_some_and(|d| d.layers.len() > 1 && d.layers.iter().any(|l| !l.is_group()))
    }

    /// What the drawing menu offers, in its groups, for the drawing it was opened on and what is
    /// selected with it; on an empty frame, the empty frame's menu.
    pub fn drawing_menu(&self) -> Vec<Vec<DrawingAction>> {
        use DrawingAction as A;
        if let Some(g) = self.menu_group() {
            return self.group_cell_menu(g);
        }
        let Some(clip) = self.clip() else { return Vec::new() };
        let Some((row, id)) = self.menu_drawing() else {
            let mut first = Vec::new();
            if self.can_paste() {
                first.push(A::Paste);
            }
            first.push(A::SelectMultiple);
            let selected = clip.layers.get(self.layer);
            let mut second = Vec::new();
            if selected.is_some() {
                second.push(A::AddDrawing);
            }
            if selected.is_some_and(|r| r.holds_drawings() && !r.drawings.is_empty()) {
                second.push(A::Duplicate);
            }
            let mut groups = vec![first, second];
            groups.retain(|g| !g.is_empty());
            return groups;
        };
        let chosen = self.chosen_drawings();
        let rows_selected =
            clip.layers.get(self.layer).into_iter().map(|r| r.id).chain(self.secondary_rows.iter().copied());
        let group_selected = rows_selected.into_iter().any(|r| clip.layers.iter().any(|l| l.id == r && l.is_group()));
        let mut first = Vec::new();
        if !group_selected {
            first.push(A::Copy);
        }
        if self.can_paste() {
            first.push(A::Paste);
        }
        if self.can_select_all_layers(id) {
            first.push(A::SelectAllLayers);
        }
        first.push(A::SelectMultiple);
        let mut second = Vec::new();
        let start = clip.layers.get(row).and_then(|r| r.drawings.get(r.drawing_index(id)?)).map(|d| d.start);
        // not on a sound row (its pieces split by the frames bar's Split Audio Clip)
        let standard = clip.layers.get(self.layer).is_some_and(|r| r.holds_drawings() && !r.sound);
        if standard && start != Some(self.frame) {
            second.extend([A::AddDrawing, A::SplitDrawing]);
        }
        if self.can_loop_drawings() {
            second.push(A::LoopDrawings);
        }
        if chosen.len() >= 2 && chosen.iter().all(|d| self.row_of_drawing(*d) == Some(row)) {
            second.push(A::ReverseDrawings);
        }
        let mut third = if chosen.len() == 1 { vec![A::CreateSymbol] } else { Vec::new() };
        if self.can_separate_layers(row, id) {
            third.push(A::SeparateLayers);
        }
        let mut groups = vec![first, second, third, vec![A::Clear, A::Delete]];
        groups.retain(|g| !g.is_empty());
        groups
    }

    /// Runs a drawing menu's action on the drawing it was opened on and those selected with it.
    pub fn drawing_action(&mut self, action: DrawingAction) -> bool {
        let target = self.menu_drawing();
        let group = self.menu_group();
        self.grid.menu = None;
        match (action, group) {
            (DrawingAction::Copy, Some(g)) => return self.copy_group_cell(g),
            (DrawingAction::ExtendToEnd, Some(g)) => return self.extend_to_end(g),
            _ => {}
        }
        match action {
            DrawingAction::SelectMultiple => {
                self.arm_select_multiple();
                true
            }
            DrawingAction::SelectAllLayers => target.is_some_and(|(row, id)| self.select_all_layers_in(row, id)),
            DrawingAction::Copy => self.copy_drawings(),
            DrawingAction::Paste => self.paste_from_menu(),
            DrawingAction::AddDrawing => !self.refuse_action(Action::OnRow) && self.add_drawing_here(false),
            DrawingAction::Duplicate => !self.refuse_action(Action::OnRow) && self.add_drawing_here(true),
            DrawingAction::SplitDrawing => !self.refuse_action(Action::OnRow) && self.split_drawing(),
            DrawingAction::LoopDrawings => self.loop_drawings(),
            DrawingAction::ReverseDrawings => self.reverse_drawings(),
            DrawingAction::Clear => self.clear_chosen_drawings(),
            DrawingAction::Delete => !self.refuse_action(Action::DeleteDrawings) && self.delete_chosen_drawings(),
            DrawingAction::CreateSymbol => target.is_some_and(|(row, id)| self.create_symbol_from_drawing(row, id)),
            DrawingAction::SeparateLayers => self.separate_layers(),
            DrawingAction::ExtendToEnd => false,
        }
    }

    /// The keyboard's Select All Layers, on the current drawing.
    pub fn select_all_layers(&mut self) -> bool {
        match self.current_drawing_id() {
            Some(id) => self.select_all_layers_in(self.layer, id),
            None => false,
        }
    }

    /// Select All Layers on drawing `id` of row `row`: the current frame moves into it when outside,
    /// its row is selected alone, its bottom layer (groups left out) becomes the selected one and all
    /// its other layers are selected beside it (none beside when a group holds its only layer).
    pub fn select_all_layers_in(&mut self, row: usize, id: Id) -> bool {
        if !self.can_select_all_layers(id) {
            return false;
        }
        let layers = self.plain_layers(id);
        let Some(d) = self.clip().and_then(|c| c.layers.get(row)).and_then(|r| r.drawings.get(r.drawing_index(id)?))
        else {
            return false;
        };
        let start = (!d.covers(self.frame)).then_some(d.start);
        if let Some(f) = start {
            self.go_to_frame(f);
        }
        self.select_layer(row);
        self.clear_secondary();
        self.drop_lift();
        let Some(index) =
            self.current_drawing().and_then(|d| d.layers.iter().position(|l| Some(&l.id) == layers.first()))
        else {
            return false;
        };
        self.drawing_layer = index;
        self.secondary_layers = layers.into_iter().skip(1).collect();
        self.changed();
        true
    }

    /// Reverses the selected drawings in the frames they span (all of one row, two or more): one
    /// undo step; the drawing now on the current frame becomes the current one, the others stay
    /// selected.
    pub fn reverse_drawings(&mut self) -> bool {
        let chosen = self.chosen_drawings();
        self.step(Step::DrawingsReversed, |e| {
            let done = e.clip_mut().is_some_and(|c| c.reverse_drawings(&chosen));
            if done {
                e.secondary_drawings = chosen.clone();
            }
            done
        })
    }

    /// Clears every selected drawing's layers, and every drawing of the rows inside each selected
    /// group of rows (at every frame). One undo step.
    pub fn clear_chosen_drawings(&mut self) -> bool {
        let mut chosen = self.chosen_drawings();
        chosen.extend(self.drawings_in_chosen_groups());
        self.step(Step::DrawingCleared, |e| {
            let mut had = false;
            let Some(clip) = e.clip_mut() else { return false };
            for d in clip.layers.iter_mut().flat_map(|r| r.drawings.iter_mut()).filter(|d| chosen.contains(&d.id)) {
                for l in &mut d.layers {
                    had |= super::clear_drawn(l);
                }
            }
            had
        })
    }

    /// Deletes every selected drawing (with the magnet, each pulling the later drawings of its row
    /// back by its length) and every selected group of rows with all in it. One undo step; the
    /// selection beside drops.
    pub fn delete_chosen_drawings(&mut self) -> bool {
        let chosen = self.chosen_drawings();
        let done = self.step(Step::DrawingDeleted, |e| {
            let magnet = e.magnetic;
            let before: Vec<Id> = e.clip().map(|c| c.layers.iter().map(|r| r.id).collect()).unwrap_or_default();
            let primary = e.clip().and_then(|c| c.layers.get(e.layer)).map(|r| r.id);
            let groups: Vec<Id> = primary.into_iter().chain(e.secondary_rows.iter().copied()).collect();
            let Some(clip) = e.clip_mut() else { return false };
            let mut done = false;
            for id in &chosen {
                for row in &mut clip.layers {
                    if let Some(i) = row.drawing_index(*id) {
                        done |= row.delete_drawing(i, magnet).is_some();
                        break;
                    }
                }
            }
            for g in groups {
                let Some(k) = clip.layers.iter().position(|r| r.id == g && r.is_group()) else { continue };
                let end = tooncraft_engine::groups::block_end(&clip.layers, k);
                if end - k < clip.layers.len() {
                    let gone: Vec<Id> = clip.layers.drain(k..end).map(|r| r.id).collect();
                    clip.drop_from_hierarchy(&gone);
                    done = true;
                }
            }
            if done {
                e.follow_selected_row(&before);
            }
            done && e.clear_secondary_in_step()
        });
        if done {
            self.clamp_place();
        }
        done
    }
}

/// How long a key is held before it lifts, unless Settings say otherwise (seconds).
pub const KEY_HOLD_SECONDS: f64 = 0.3;

#[cfg(test)]
mod tests {
    use super::*;
    use tooncraft_engine::project::Project;

    const FW: f32 = 80.0;
    const WIN: GridWindow = GridWindow { left: 0.0, width: 800.0, height: 300.0 };

    /// Rows R1 (top) to R3, each with drawings on frame 1, frames 2-3 and frame 4, each drawing
    /// with two layers; R1 selected on frame 1.
    fn editor() -> Editor {
        let mut p = Project::new("t", 64, 64, 24);
        let mut rows = Vec::new();
        for name in ["R1", "R2", "R3"] {
            let mut row = p.new_animation_layer(name);
            row.drawings = [(1, 1), (2, 2), (4, 1)]
                .iter()
                .map(|&(s, n)| {
                    let mut d = p.new_drawing(s, n);
                    d.layers = ["A", "B"].iter().map(|l| p.new_drawing_layer(l)).collect();
                    d
                })
                .collect();
            rows.push(row);
        }
        if let Some(c) = p.scenes.first_mut() {
            c.layers = rows;
        }
        let mut e = Editor::new(p);
        e.set_double_tap_select(true);
        e
    }

    /// Where frame `f` of row `r` (from 0) is in the grid, a little inside its cell.
    fn at(r: usize, f: u32) -> Vec2 {
        Vec2::new(chrome::frame_x(f, FW, 0.0) + 10.0, r as f32 * chrome::TIMELINE_ROW + 10.0)
    }

    /// Each row's cells that are selected beside the current one, by start.
    fn beside(e: &Editor) -> Vec<Vec<u32>> {
        e.timeline().rows.iter().map(|r| r.cells.iter().filter(|c| c.secondary).map(|c| c.start).collect()).collect()
    }

    fn none() -> Vec<Vec<u32>> {
        vec![Vec::new(); 3]
    }

    fn row_names(e: &Editor, ids: &[Id]) -> Vec<String> {
        let rows = &e.clip().unwrap().layers;
        ids.iter().filter_map(|id| rows.iter().find(|r| r.id == *id)).map(|r| r.name.clone()).collect()
    }

    fn tap(e: &mut Editor, p: Vec2, now: f64) -> Option<DrawingMenuAt> {
        e.grid_press(p, FW, WIN, now);
        e.grid_release(now + 0.05)
    }

    #[test]
    fn a_double_tap_and_drag_selects_every_cell_the_rectangle_meets_beside_the_current_one() {
        let mut e = editor();
        assert_eq!(
            tap(&mut e, at(0, 1), 0.0),
            Some(DrawingMenuAt { frame: 1, y: 0.0, cell_menu: None, key_menu: false })
        );
        e.grid_press(at(0, 1) + Vec2::new(4.0, 4.0), FW, WIN, 0.2);
        e.grid_move(at(1, 4), 0.25);
        let view = e.grid_view(0.0).unwrap();
        let r = view.selecting.unwrap();
        assert!(!view.scrolling && r.x > 0.0 && r.width > 0.0 && r.height > 0.0);
        // R1 and R2, frames 1 to 4: all but the current drawing
        assert_eq!(beside(&e), vec![vec![2, 4], vec![1, 2, 4], vec![]]);
        assert_eq!(row_names(&e, &e.secondary_rows), vec!["R2"]);
        assert_eq!(e.secondary_layers.len(), 2 * 5);
        // drawn back over R1 alone: R2's drawings and their layers go, R2 itself stays
        e.grid_move(at(0, 4), 0.3);
        assert_eq!(beside(&e), vec![vec![2, 4], vec![], vec![]]);
        assert_eq!(row_names(&e, &e.secondary_rows), vec!["R2"]);
        assert_eq!(e.secondary_layers.len(), 2 * 2);
        assert_eq!(e.grid_release(0.4), None);
        assert!(e.grid_view(0.0).is_none());
        // a step into the history keeps them; the frame set drops them
        assert_eq!(beside(&e), vec![vec![2, 4], vec![], vec![]]);
        e.go_to_frame(1);
        assert_eq!(beside(&e), none());
    }

    #[test]
    fn a_tap_on_another_frame_of_the_current_drawing_moves_there_and_the_next_opens_its_menu_with_split() {
        let mut e = editor();
        let menu = |e: &Editor| e.drawing_menu().into_iter().flatten().collect::<Vec<_>>();
        // R1's drawing on frames 2-3 made current from its first frame
        assert_eq!(tap(&mut e, at(0, 2), 0.0), None);
        assert_eq!((e.layer, e.frame), (0, 2));
        // its second frame tapped: the current frame moves there, no menu
        assert_eq!(tap(&mut e, at(0, 3), 1.0), None);
        assert_eq!((e.layer, e.frame), (0, 3));
        // tapped there again: its menu over that frame, with Add Drawing and Split Drawing (the
        // current frame isn't its first)
        assert_eq!(
            tap(&mut e, at(0, 3), 2.0),
            Some(DrawingMenuAt { frame: 3, y: 0.0, cell_menu: None, key_menu: false })
        );
        let items = menu(&e);
        assert!(
            items.contains(&DrawingAction::AddDrawing) && items.contains(&DrawingAction::SplitDrawing),
            "{items:?}"
        );
        // back on its first frame: its menu there has neither
        assert_eq!(tap(&mut e, at(0, 2), 3.0), None);
        assert!(tap(&mut e, at(0, 2), 4.0).is_some());
        let items = menu(&e);
        assert!(
            !items.contains(&DrawingAction::AddDrawing) && !items.contains(&DrawingAction::SplitDrawing),
            "{items:?}"
        );
        // frames too narrow to pick one (under 20 wide): a tap anywhere on the current drawing opens
        // its menu, the current frame kept
        let narrow = |f: u32| Vec2::new(chrome::frame_x(f, 10.0, 0.0) + 2.0, 10.0);
        e.grid_press(narrow(3), 10.0, WIN, 5.0);
        assert!(e.grid_release(5.05).is_some());
        assert_eq!(e.frame, 2);
        // another row's drawing still moves there and picks the row
        assert_eq!(tap(&mut e, at(1, 3), 6.0), None);
        assert_eq!((e.layer, e.frame), (1, 3));
    }

    #[test]
    fn a_pinch_scales_the_frame_width_from_its_start_about_the_fingers_middle() {
        let mut e = editor();
        assert!(e.timeline_pinch_begin());
        // twice as wide about x 200 with nothing scrolled: what was under x 200 is at 400, so the
        // cells scroll by 200; frame 3's left (161) ends at 121 (1 + 2 × 160 − 200)
        let scroll = e.timeline_pinch(2.0, 200.0, 0.0, 0.0);
        assert_eq!(e.frame_width(), 160.0);
        assert_eq!(scroll, 200.0);
        let fx = |e: &Editor, s: f32| chrome::frame_x(3, e.frame_width(), s);
        assert_eq!(fx(&e, scroll), 121.0);
        // the scale counts from the start, not the last step: 1.5 gives 120, the middle moved to 300
        let scroll = e.timeline_pinch(1.5, 300.0, scroll, 0.1);
        assert_eq!(e.frame_width(), 120.0);
        assert!((scroll - ((200.0 + 300.0) * 0.75 - 300.0)).abs() < 1e-3, "{scroll}");
        e.timeline_pinch_end();
        // the most is 160; a pinch in to nothing stops at 0.05 of the start; never scrolled below 0
        assert!(e.timeline_pinch_begin());
        assert_eq!(e.timeline_pinch(5.0, 0.0, 0.0, 0.2), 0.0);
        assert_eq!(e.frame_width(), 160.0);
        assert_eq!(e.timeline_pinch(0.0, 100.0, 0.0, 0.3), 0.0);
        assert!((e.frame_width() - 6.0).abs() < 1e-4, "{}", e.frame_width());
        e.timeline_pinch_end();
        // the width kept is the open scene's own
        assert!((e.timeline().frame_width - 6.0).abs() < 1e-4);
        assert!((e.edit_state().scene_views[0].frame_width - 6.0).abs() < 1e-4);
        // without a pinch begun nothing changes; none while a grip is dragged
        assert_eq!(e.timeline_pinch(2.0, 10.0, 33.0, 0.4), 33.0);
        assert!((e.frame_width() - 6.0).abs() < 1e-4);
        assert!(e.retime_begin(true));
        assert!(!e.timeline_pinch_begin());
        e.retime_end();
        // a drag in the frames is called off by the pinch
        assert!(e.timeline_pinch_begin());
        e.grid_press(at(0, 1), FW, WIN, 1.0);
        e.timeline_pinch(1.1, 50.0, 0.0, 1.1);
        assert_eq!(e.grid_release(1.15), None);
        // the same press without a pinch is a tap on the current drawing: its menu
        e.timeline_pinch_end();
        e.grid_press(at(0, 1), FW, WIN, 3.0);
        assert!(e.grid_release(3.05).is_some());
    }

    #[test]
    fn a_second_press_far_from_the_tap_late_or_with_the_setting_off_scrolls() {
        let mut e = editor();
        tap(&mut e, at(0, 1), 0.0);
        e.grid_press(at(0, 1) + Vec2::new(40.0, 0.0), FW, WIN, 0.1);
        e.grid_move(at(1, 4), 0.15);
        assert!(e.grid_view(0.0).is_some_and(|v| v.scrolling && v.selecting.is_none()));
        e.grid_release(0.2);
        // (pressed in the drawing's middle: its grips, round its ends, would retime it)
        let middle = at(0, 1) + Vec2::new(30.0, 0.0);
        tap(&mut e, at(0, 1), 1.0);
        e.grid_press(middle, FW, WIN, 1.0 + DOUBLE_TAP_SECONDS + 0.1);
        e.grid_move(at(1, 4), 1.6);
        assert!(e.grid_view(0.0).is_some_and(|v| v.scrolling));
        e.grid_release(1.7);
        e.set_double_tap_select(false);
        tap(&mut e, at(0, 1), 2.0);
        e.grid_press(middle, FW, WIN, 2.1);
        e.grid_move(at(1, 4), 2.15);
        assert!(e.grid_view(0.0).is_some_and(|v| v.scrolling));
        e.grid_release(2.2);
        assert_eq!(beside(&e), none());
    }

    #[test]
    fn select_multiple_arms_one_drag_and_the_frame_and_row_stay_inside_the_rectangle() {
        let mut e = editor();
        e.set_double_tap_select(false);
        e.arm_select_multiple();
        // from frame 2 of R2 to frame 4 of R3: the frame (1) jumps to 2, the row (R1) to R3's
        e.grid_press(at(1, 2), FW, WIN, 0.0);
        e.grid_move(at(2, 4), 0.1);
        assert_eq!(e.frame(), 2);
        assert_eq!(e.selected_layer(), 2);
        // the current drawing is R3's on frame 2; the rest are beside it
        assert_eq!(beside(&e), vec![vec![], vec![2, 4], vec![4]]);
        assert_eq!(row_names(&e, &e.secondary_rows), vec!["R2"]);
        e.grid_release(0.2);
        // disarmed: the next drag scrolls
        e.grid_press(at(0, 1), FW, WIN, 1.0);
        e.grid_move(at(1, 3), 1.1);
        assert!(e.grid_view(0.0).is_some_and(|v| v.scrolling));
        e.grid_release(1.2);
        assert_eq!(beside(&e), vec![vec![], vec![2, 4], vec![4]]);
    }

    #[test]
    fn a_tap_on_a_drawing_selected_beside_opens_the_menu_and_elsewhere_drops_them_all() {
        let mut e = editor();
        e.arm_select_multiple();
        e.grid_press(at(0, 1), FW, WIN, 0.0);
        e.grid_move(at(1, 4), 0.1);
        e.grid_release(0.2);
        assert_eq!(beside(&e), vec![vec![2, 4], vec![1, 2, 4], vec![]]);
        assert_eq!(
            tap(&mut e, at(1, 3), 1.0),
            Some(DrawingMenuAt { frame: 3, y: chrome::TIMELINE_ROW, cell_menu: None, key_menu: false })
        );
        assert_eq!(e.frame(), 1);
        assert_eq!(beside(&e), vec![vec![2, 4], vec![1, 2, 4], vec![]]);
        assert_eq!(tap(&mut e, at(2, 2), 2.0), None);
        assert_eq!((e.selected_layer(), e.frame()), (2, 2));
        assert_eq!(beside(&e), none());
        assert!(e.secondary_rows.is_empty() && e.secondary_layers.is_empty());
    }

    #[test]
    fn undo_brings_back_the_drawings_selected_with_the_step() {
        let mut e = editor();
        e.arm_select_multiple();
        e.grid_press(at(0, 1), FW, WIN, 0.0);
        e.grid_move(at(0, 4), 0.1);
        e.grid_release(0.2);
        assert!(e.set_layer_locked(2, true));
        e.go_to_frame(1);
        assert_eq!(beside(&e), none());
        assert!(e.undo());
        assert_eq!(beside(&e), vec![vec![2, 4], vec![], vec![]]);
    }

    /// Each row's drawings as (start, length).
    fn spans(e: &Editor) -> Vec<Vec<(u32, u32)>> {
        e.clip().unwrap().layers.iter().map(|r| r.drawings.iter().map(|d| (d.start, d.length)).collect()).collect()
    }

    fn id_at(e: &Editor, row: usize, frame: u32) -> Id {
        let r = &e.clip().unwrap().layers[row];
        r.drawings[r.drawing_at(frame).unwrap()].id
    }

    /// Holds the cell at `from` from `t`, lifts it and drags it to `to`; what the grid shows there.
    fn drag_to(e: &mut Editor, from: Vec2, to: Vec2, t: f64) -> GridView {
        e.grid_press(from, FW, WIN, t);
        e.grid_move(from + Vec2::new(1.0, 0.0), t + HOLD_SECONDS + 0.1);
        assert!(e.grid_view(t + HOLD_SECONDS + 0.2).is_some_and(|v| v.lifted.is_some_and(|c| c.scale > 1.0)));
        e.grid_move(to, t + 1.0);
        e.grid_view(t + 1.0).unwrap()
    }

    #[test]
    fn a_held_drawing_is_dragged_to_another_frame_as_one_step_and_the_frame_follows() {
        let mut e = editor();
        let before = spans(&e);
        let d = id_at(&e, 0, 4);
        // two frames on: it shows there half seen, its own place empty
        let view = drag_to(&mut e, at(0, 4), at(0, 4) + Vec2::new(2.0 * FW, 0.0), 0.0);
        assert_eq!(view.hidden, vec![d]);
        assert_eq!(view.moved.len(), 1);
        assert_eq!((view.moved[0].start, view.moved[0].alpha, view.moved[0].top), (6, LANDING_ALPHA, 0.0));
        assert!(view.picture.is_none());
        assert_eq!(e.grid_release(1.1), None);
        assert_eq!(spans(&e)[0], vec![(1, 1), (2, 2), (6, 1)]);
        assert_eq!(e.frame(), 6);
        assert!(e.grid_view(1.2).is_none());
        assert!(e.undo());
        assert_eq!(spans(&e), before);
        // onto the first frame: the others make room, the magnet closing its old place
        let view = drag_to(&mut e, at(0, 2), at(0, 2) - Vec2::new(6.0, 0.0), 2.0);
        assert_eq!(view.moved.iter().find(|c| c.alpha < 1.0).map(|c| c.start), Some(1));
        e.grid_release(3.1);
        assert_eq!(spans(&e)[0], vec![(1, 2), (3, 1), (4, 1)]);
    }

    #[test]
    fn a_selected_drawing_takes_the_others_selected_along_across_rows() {
        let mut e = editor();
        e.arm_select_multiple();
        e.grid_press(at(0, 2), FW, WIN, 0.0);
        e.grid_move(at(1, 3), 0.1);
        e.grid_release(0.2);
        assert_eq!((e.frame(), beside(&e)), (2, vec![vec![], vec![2], vec![]]));
        // R1's drawing on frames 2-3 a row down: R2's goes down to R3 with it
        let view = drag_to(&mut e, at(0, 2), at(1, 2), 1.0);
        assert_eq!(view.count, 2);
        assert_eq!(view.moved.iter().filter(|c| c.alpha < 1.0).count(), 2);
        e.grid_release(2.1);
        assert_eq!(
            spans(&e),
            vec![vec![(1, 1), (4, 1)], vec![(1, 1), (2, 2), (4, 1)], vec![(1, 1), (2, 2), (4, 2), (6, 1)],]
        );
        // the frame set: nothing beside any more
        assert_eq!(beside(&e), none());
        assert!(e.undo());
        assert_eq!(beside(&e), vec![vec![], vec![2], vec![]]);
    }

    #[test]
    fn a_drag_over_no_place_shows_its_picture_and_let_go_changes_nothing() {
        let mut e = editor();
        let before = spans(&e);
        let view = drag_to(&mut e, at(0, 4), Vec2::new(300.0, WIN.height + 20.0), 0.0);
        assert!(view.moved.is_empty() && view.hidden.len() == 1);
        let picture = view.picture.unwrap();
        assert_eq!((picture.cell.alpha, picture.y), (1.0, WIN.height + 20.0));
        e.grid_release(1.1);
        let fading = e.grid_view(1.15).unwrap();
        assert!(fading.picture.is_some_and(|p| p.cell.alpha < 1.0) && fading.animating);
        assert!(e.grid_view(1.5).is_none());
        assert_eq!(spans(&e), before);
        assert_eq!(e.frame(), 1);
    }

    #[test]
    fn drawings_on_a_locked_or_hidden_row_ask_first_and_stay() {
        let mut e = editor();
        let before = spans(&e);
        assert!(e.set_layer_locked(0, true));
        drag_to(&mut e, at(0, 4), at(0, 4) + Vec2::new(2.0 * FW, 0.0), 0.0);
        assert_eq!(e.locked_prompt().map(|(n, _, why)| (n, why)), Some(("R1".to_owned(), Refused::RowLocked)));
        e.grid_release(1.1);
        assert_eq!(spans(&e), before);
        assert!(e.answer_locked_prompt(true));
        assert!(!e.clip().unwrap().layers[0].locked);
        assert!(e.set_layer_visible(1, false));
        drag_to(&mut e, at(1, 4), at(1, 4) + Vec2::new(2.0 * FW, 0.0), 2.0);
        assert_eq!(e.locked_prompt().map(|(_, _, why)| why), Some(Refused::RowHidden));
        e.grid_release(3.1);
        assert!(e.answer_locked_prompt(true));
        assert!(e.clip().unwrap().layers[1].visible);
        assert_eq!(spans(&e), before);
    }

    #[test]
    fn keyframe_mode_closes_while_a_cell_is_lifted_and_a_lift_let_go_settles_back() {
        let mut e = editor();
        e.set_keyframe_mode(true);
        e.grid_press(at(0, 4), FW, WIN, 0.0);
        assert!(e.grid_view(0.6).is_some_and(|v| v.lifted.is_some()));
        assert!(!e.timeline().keyframe_mode);
        assert_eq!(e.grid_release(0.7), None);
        assert!(e.timeline().keyframe_mode);
        assert!(e.grid_view(0.75).is_some_and(|v| v.lifted.is_some_and(|c| c.scale > 1.0)));
        assert!(e.grid_view(1.0).is_none());
        // moved before the hold, a press scrolls and never lifts
        e.grid_press(at(0, 4), FW, WIN, 2.0);
        e.grid_move(at(0, 4) + Vec2::new(30.0, 0.0), 2.1);
        assert!(e.grid_view(3.0).is_some_and(|v| v.scrolling && v.lifted.is_none()));
        e.grid_release(3.1);
    }

    #[test]
    fn near_the_grids_sides_a_drag_scrolls_it() {
        let mut e = editor();
        let view = drag_to(&mut e, at(0, 4), Vec2::new(WIN.width - 10.0, 10.0), 0.0);
        assert!((view.auto_scroll - 70.0 * AUTO_SCROLL_SPEED).abs() < 1e-3);
        e.grid_move(Vec2::new(400.0, 10.0), 1.2);
        assert_eq!(e.grid_view(1.2).map(|v| v.auto_scroll), Some(0.0));
        e.grid_release(1.3);
    }

    #[test]
    fn a_drawing_held_at_the_grids_right_side_scrolls_to_the_contents_end_and_stops_there() {
        // the tester's freeze: a drawing lifted, dragged to the far right and held there scrolled the
        // grid on and on (faster the further it went: the press measured itself against the part
        // shown when it went down) until the numbers ran out and the timeline went blank. The app's
        // loop played for 12 s at 60 a second: the scroll steps by the view's speed, kept within the
        // grid's reach, the core told, the pointer staying put on the screen
        let mut e = editor();
        let length = e.clip().unwrap().length();
        let most = e.timeline_scroll_most(FW, WIN.width);
        // the content: the frames in view (10 at 80 across 800) and 40 more: 4001 wide, 3201 to scroll
        assert_eq!(most, chrome::timeline_scroll_most(FW, length, WIN.width));
        assert!((most - (1.0 + 50.0 * FW - WIN.width)).abs() < 1e-3, "{most}");
        let pointer = Vec2::new(WIN.width - 10.0, 10.0);
        let mut view = drag_to(&mut e, at(0, 4), pointer, 0.0);
        let before = (e.undo_steps(), spans(&e), e.revision());
        let (mut scroll, mut t, mut fastest, mut slowest_call) = (0.0f32, 1.0f64, 0.0f32, 0.0f64);
        let mut reached = None;
        // what the view hands the app each tick stays the same size the whole hold (nothing in
        // it or the scene grows while it is held)
        let size = |v: &GridView| v.hidden.len() + v.moved.len();
        let first_size = size(&view);
        for tick in 0..720 {
            let dt = 1.0 / 60.0;
            t += dt;
            scroll = chrome::timeline_scroll_kept(scroll + view.auto_scroll * dt as f32, FW, length, WIN.width);
            e.grid_scrolled(scroll);
            let started = std::time::Instant::now();
            e.grid_move(pointer + Vec2::new(scroll, 0.0), t);
            view = e.grid_view(t).unwrap();
            slowest_call = slowest_call.max(started.elapsed().as_secs_f64());
            fastest = fastest.max(view.auto_scroll);
            assert!(view.auto_scroll.is_finite() && scroll.is_finite() && scroll <= most, "{tick}: {scroll}");
            assert_eq!(size(&view), first_size, "{tick}");
            assert_eq!(e.clip().unwrap().length(), length, "{tick}");
            if reached.is_none() && scroll >= most {
                reached = Some(tick);
            }
        }
        // at most the band's worth a second (500, 8 a tick), so the end is
        // reached in 3201 / 437.5 s (the pointer 10 in) and the scroll then stops there
        assert!((fastest - 70.0 * AUTO_SCROLL_SPEED).abs() < 1e-3, "{fastest}");
        let reached = reached.expect("the end reached");
        assert!((436..=442).contains(&reached), "{reached}");
        assert_eq!((scroll, view.auto_scroll), (most, 0.0));
        assert!(!view.animating, "nothing left to draw again while held still at the end");
        // nothing changed while held: no step, the drawings where they were, the frames the same
        assert_eq!((e.undo_steps(), spans(&e)), (before.0, before.1));
        // the landing spot is within the content: its last frame shown, no further
        let shown_last = chrome::frame_at(most + WIN.width - 1.0, FW, 0.0);
        assert!(shown_last <= length + 40 + 10, "{shown_last}");
        assert!(slowest_call < 0.05, "{slowest_call}");
        // let go there: the drawing lands on a frame inside the content, one step
        e.grid_release(t + 0.1);
        let landed = e.clip().unwrap().layers[0].drawings.iter().map(|d| d.start).max().unwrap();
        assert!(landed > length && landed <= shown_last, "{landed}");
        assert_eq!(e.undo_steps(), before.0 + 1);
        // a number that isn't one keeps the start; past the end, the end
        assert_eq!(chrome::timeline_scroll_kept(f32::NAN, FW, length, WIN.width), 0.0);
        assert_eq!(chrome::timeline_scroll_kept(1e30, FW, length, WIN.width), most);
        assert_eq!(chrome::timeline_scroll_kept(-5.0, FW, length, WIN.width), 0.0);
    }

    #[test]
    fn near_the_left_side_a_drag_scrolls_back_only_while_there_is_somewhere_to_go() {
        let mut e = editor();
        e.grid_press(at(0, 4), FW, GridWindow { left: 0.0, ..WIN }, 0.0);
        e.grid_move(at(0, 4) + Vec2::new(1.0, 0.0), HOLD_SECONDS + 0.1);
        e.grid_move(Vec2::new(5.0, 10.0), 1.0);
        // at the start: nothing to scroll back to
        assert_eq!(e.grid_view(1.0).map(|v| v.auto_scroll), Some(0.0));
        // scrolled 300 in: back at the band's speed, at most the band's depth's worth past the side
        e.grid_scrolled(300.0);
        e.grid_move(Vec2::new(300.0 - 40.0, 10.0), 1.1);
        assert_eq!(e.grid_view(1.1).map(|v| v.auto_scroll), Some(-AUTO_SCROLL_BAND * AUTO_SCROLL_SPEED));
        e.grid_release(1.2);
    }

    #[test]
    fn the_grips_of_one_selected_drawing_retime_them_all() {
        let mut e = editor();
        e.arm_select_multiple();
        e.grid_press(at(0, 2), FW, WIN, 0.0);
        e.grid_move(at(1, 3), 0.1);
        e.grid_release(0.2);
        let other = id_at(&e, 1, 2);
        assert!(e.retime_drawing_begin(other, true));
        e.retime_to(1);
        e.retime_end();
        assert_eq!(spans(&e)[0], vec![(1, 1), (2, 3), (5, 1)]);
        assert_eq!(spans(&e)[1], vec![(1, 1), (2, 3), (5, 1)]);
        assert!(e.undo());
        assert_eq!(spans(&e)[1], vec![(1, 1), (2, 2), (4, 1)]);
        // a drawing not selected has no grips to hold
        assert!(!e.retime_drawing_begin(id_at(&e, 2, 4), true));
    }

    #[test]
    fn the_drawing_menu_offers_what_the_selection_allows() {
        use DrawingAction as A;
        let mut e = editor();
        // one drawing (of several layers), on its first frame
        assert!(tap(&mut e, at(0, 1), 0.0).is_some());
        assert_eq!(
            e.drawing_menu(),
            vec![
                vec![A::Copy, A::SelectAllLayers, A::SelectMultiple],
                vec![A::CreateSymbol, A::SeparateLayers],
                vec![A::Clear, A::Delete],
            ]
        );
        // inside a long one: Add and Split
        e.go_to_frame(3);
        assert!(tap(&mut e, at(0, 3), 1.0).is_some());
        assert_eq!(e.drawing_menu()[1], vec![A::AddDrawing, A::SplitDrawing]);
        // several of one row: Reverse, no Create Symbol; across rows: neither
        e.arm_select_multiple();
        e.grid_press(at(0, 3), FW, WIN, 2.0);
        e.grid_move(at(0, 4), 2.1);
        e.grid_release(2.2);
        assert!(tap(&mut e, at(0, 4), 3.0).is_some());
        let menu = e.drawing_menu();
        assert!(menu.iter().flatten().any(|a| *a == A::ReverseDrawings));
        assert!(!menu.iter().flatten().any(|a| *a == A::CreateSymbol));
        e.arm_select_multiple();
        e.grid_press(at(0, 3), FW, WIN, 4.0);
        e.grid_move(at(1, 4), 4.1);
        e.grid_release(4.2);
        assert!(tap(&mut e, at(1, 4), 5.0).is_some());
        assert!(!e.drawing_menu().iter().flatten().any(|a| matches!(a, A::ReverseDrawings | A::CreateSymbol)));
    }

    #[test]
    fn reverse_and_delete_act_on_every_selected_drawing() {
        let mut e = editor();
        e.arm_select_multiple();
        e.grid_press(at(0, 1), FW, WIN, 0.0);
        e.grid_move(at(0, 4), 0.1);
        e.grid_release(0.2);
        let first = id_at(&e, 0, 1);
        assert!(tap(&mut e, at(0, 4), 1.0).is_some());
        assert!(e.drawing_action(DrawingAction::ReverseDrawings));
        // 1 | 2-3 | 4 mirrored in 1..4: the last first, the long one in the middle
        assert_eq!(spans(&e)[0], vec![(1, 1), (2, 2), (4, 1)]);
        assert_eq!(id_at(&e, 0, 4), first);
        assert_eq!(e.chosen_drawings().len(), 3);
        assert!(tap(&mut e, at(0, 2), 2.0).is_some());
        assert!(e.drawing_action(DrawingAction::Delete));
        assert!(spans(&e)[0].is_empty());
        assert_eq!(spans(&e)[1].len(), 3);
        assert!(e.undo());
        assert_eq!(spans(&e)[0].len(), 3);
    }

    #[test]
    fn select_all_layers_picks_the_bottom_one_and_the_rest_beside_it() {
        let mut e = editor();
        assert!(tap(&mut e, at(1, 2), 0.0).is_none());
        assert!(tap(&mut e, at(1, 2), 1.0).is_some());
        assert!(e.drawing_action(DrawingAction::SelectAllLayers));
        let layers = e.drawing_layers();
        assert_eq!(
            layers.iter().map(|l| (l.name.as_str(), l.selected, l.secondary)).collect::<Vec<_>>(),
            vec![("A", false, true), ("B", true, false)]
        );
    }

    #[test]
    fn select_all_layers_counts_a_group_and_picks_the_layer_it_holds() {
        let mut e = editor();
        // the drawing at frame 1 of R2: a group holding one layer
        let mut group = e.project.new_layer_group("G");
        group.depth = 0;
        let mut inner = e.project.new_drawing_layer("In");
        inner.depth = 1;
        let mut lone = e.project.new_layer_group("Empty");
        lone.depth = 0;
        if let Some(c) = e.project.scenes.first_mut() {
            c.layers[1].drawings[0].layers = vec![group, inner];
            c.layers[2].drawings[0].layers = vec![lone];
        }
        assert!(tap(&mut e, at(1, 1), 0.0).is_none());
        assert!(tap(&mut e, at(1, 1), 1.0).is_some());
        assert!(e.drawing_menu()[0].contains(&DrawingAction::SelectAllLayers), "a group and its layer");
        assert!(e.drawing_action(DrawingAction::SelectAllLayers));
        let layers = e.drawing_layers();
        assert_eq!(
            layers.iter().map(|l| (l.name.as_str(), l.selected, l.secondary)).collect::<Vec<_>>(),
            vec![("G", false, false), ("In", true, false)]
        );
        // an empty group alone: not offered
        assert!(tap(&mut e, at(2, 1), 2.0).is_none());
        assert!(tap(&mut e, at(2, 1), 3.0).is_some());
        assert!(!e.drawing_menu().iter().flatten().any(|a| *a == DrawingAction::SelectAllLayers));
    }

    #[test]
    fn add_drawing_and_extend_act_on_every_selected_row() {
        let mut e = editor();
        e.arm_select_multiple();
        e.grid_press(at(0, 4), FW, WIN, 0.0);
        e.grid_move(at(1, 4), 0.1);
        e.grid_release(0.2);
        assert_eq!(e.frame(), 4);
        assert!(e.extend_drawing());
        assert_eq!((spans(&e)[0][2], spans(&e)[1][2], spans(&e)[2][2]), ((4, 2), (4, 2), (4, 1)));
        assert!(e.add_drawing());
        assert_eq!((spans(&e)[0].len(), spans(&e)[1].len(), spans(&e)[2].len()), (4, 4, 3));
        // the selection beside dropped with the step
        assert_eq!(beside(&e), none());
    }

    /// A group of rows among the selected rows: Extend does nothing, on the drawing rows selected
    /// with it neither, as with a sound row (it extended the drawing row and left the group).
    #[test]
    fn extend_does_nothing_with_a_group_of_rows_among_the_selected_rows() {
        let mut e = editor();
        let group = e.project.new_row_group("G");
        let gid = group.id;
        e.clip_mut().unwrap().layers.insert(0, group);
        // (the frame first: moving to a frame lets the rows selected beside go)
        e.go_to_frame(2);
        let before = spans(&e);
        let steps = e.history.len();
        let r1 = e.clip().unwrap().layers[1].id;
        // the group selected, R1 beside it
        e.select_layer(0);
        e.swipe_entry(LayerList::Rows, r1);
        assert!(e.is_secondary(LayerList::Rows, r1));
        assert!(!e.extend_drawing());
        assert_eq!(spans(&e), before);
        // R1 selected, the group beside it
        e.select_layer(1);
        e.swipe_entry(LayerList::Rows, gid);
        assert!(e.is_secondary(LayerList::Rows, gid));
        assert!(!e.extend_drawing());
        assert_eq!(spans(&e), before);
        assert_eq!(e.history.len(), steps, "no step taken");
        // the group swiped off again: R1 extends
        e.swipe_entry(LayerList::Rows, gid);
        assert!(!e.is_secondary(LayerList::Rows, gid));
        assert!(e.extend_drawing());
        assert_eq!(spans(&e)[1], [(1, 1), (2, 3), (5, 1)]);
    }

    #[test]
    fn extend_on_a_drawing_moves_every_later_drawing_along_a_frame_with_the_gaps_kept() {
        let mut e = editor();
        // R1: A[1] B[2-3] gap C[5] gap D[8-9]
        let row = &mut e.clip_mut().unwrap().layers[0];
        row.drawings.truncate(2);
        for (s, n) in [(5, 1), (8, 2)] {
            let d = e.project.new_drawing(s, n);
            e.clip_mut().unwrap().layers[0].drawings.push(d);
        }
        assert_eq!(spans(&e)[0], [(1, 1), (2, 2), (5, 1), (8, 2)]);
        // on B's last frame: B grows to frame 4, C and D a frame along though the frame was free
        e.go_to_frame(3);
        assert!(e.extend_drawing());
        assert_eq!(spans(&e)[0], [(1, 1), (2, 3), (6, 1), (9, 2)]);
        // on A: B, C and D a frame along again
        e.go_to_frame(1);
        assert!(e.extend_drawing());
        assert_eq!(spans(&e)[0], [(1, 2), (3, 3), (7, 1), (10, 2)]);
        // on an empty frame after C: C stretches to it, D stays
        e.go_to_frame(8);
        assert!(e.extend_drawing());
        assert_eq!(spans(&e)[0], [(1, 2), (3, 3), (7, 2), (10, 2)]);
        // the other rows untouched
        assert_eq!(spans(&e)[1], [(1, 1), (2, 2), (4, 1)]);
    }

    /// One row with one drawing over frames 1 to `length`, chosen (the row selected on frame 1).
    fn one_drawing(length: u32) -> Editor {
        drawing_at(1, length)
    }

    /// One row with one drawing over `length` frames from `start`, the row selected on frame 1.
    fn drawing_at(start: u32, length: u32) -> Editor {
        let mut p = Project::new("t", 64, 64, 24);
        let mut row = p.new_animation_layer("Layer 1");
        let mut d = p.new_drawing(start, length);
        d.layers = vec![p.new_drawing_layer("A")];
        row.drawings = vec![d];
        if let Some(c) = p.scenes.first_mut() {
            c.layers = vec![row];
        }
        Editor::new(p)
    }

    /// The chosen drawing's first frame and length.
    fn span(e: &Editor) -> (u32, u32) {
        let row = e.clip().and_then(|c| c.layers.first());
        row.and_then(|r| r.drawings.first()).map_or((0, 0), |d| (d.start, d.length))
    }

    /// A phone's touches replayed on the grid: the recording is 1070 pixels across for the screen's
    /// 1604 (landscape), the interface drawn at 72 % (1.26 pixels a unit), the layer column 220
    /// units wide, nothing scrolled. `x` in the recording's pixels, 30 a second, played at 60 a
    /// second (each step halfway between); `y` the row's middle in the grid. Gives the drawing's
    /// span after each step.
    fn replay(e: &mut Editor, track: &[f32], start: f64) -> Vec<(u32, u32)> {
        const RECORDING: f32 = 1604.0 / 1070.0;
        const PIXELS_A_UNIT: f32 = 1.26;
        let grid_x = |v: f32| v * RECORDING / PIXELS_A_UNIT - chrome::LAYER_COLUMN;
        // the phone's grid on its screen: 1273 units across less the layer column
        let window = GridWindow { left: 0.0, width: 1273.0 - chrome::LAYER_COLUMN, height: 200.0 };
        let y = 37.0;
        let mut spans = Vec::new();
        let Some((&first, rest)) = track.split_first() else { return spans };
        e.grid_press(Vec2::new(grid_x(first), y), FW, window, start);
        let mut last = first;
        let mut t = start;
        for &v in rest {
            for x in [(last + v) / 2.0, v] {
                t += 1.0 / 60.0;
                e.grid_move(Vec2::new(grid_x(x), y), t);
                spans.push(span(e));
            }
            last = v;
        }
        e.grid_release(t + 1.0 / 60.0);
        spans
    }

    /// The lengths a run of spans goes through, each once in a row.
    fn lengths(spans: &[(u32, u32)]) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        for &(_, n) in spans {
            if out.last() != Some(&n) {
                out.push(n);
            }
        }
        out
    }

    #[test]
    fn a_grip_dragged_on_the_testers_phone_retimes_with_the_finger_until_it_lifts() {
        // the recording's first press (8d0c3cf, a phone at 1.26 pixels a unit): the end grip of a
        // drawing on frames 1-3, pressed 7 units inside its end, dragged out to frame 7, back to
        // frame 3 and out again, let go over frame 4. That build lengthened it once (3 to 4) and
        // then nothing for the rest of the press.
        let mut e = one_drawing(3);
        let steps = e.undo_steps();
        let track = [
            381.0, 381.0, 381.0, 380.0, 384.0, 414.0, 457.0, 468.0, 480.0, 484.0, 484.0, 476.0, 458.0, 430.0, 405.0,
            385.0, 381.0, 376.0, 368.0, 370.0, 400.0, 417.0, 467.0, 476.0, 500.0, 506.0, 517.0, 525.0, 529.0, 531.0,
            533.0, 540.0, 547.0, 559.0, 589.0, 607.0, 600.0, 588.0, 553.0, 523.0, 498.0, 472.0, 447.0, 429.0, 424.0,
            420.0, 420.0, 420.0, 420.0, 420.0, 420.0, 420.0,
        ];
        let spans = replay(&mut e, &track, 0.0);
        // the end follows the frame left of the finger the whole press: out to 4, back in to 2 (a
        // frame shorter than it was), out to 6, and back to 3 where it was let go
        assert_eq!(lengths(&spans), vec![3, 4, 3, 2, 3, 4, 5, 6, 5, 4, 3]);
        assert!(spans.iter().all(|&(start, _)| start == 1));
        // nothing scrolled the frames, nothing lifted; let go where it began, no undo step
        assert!(e.grid_view(10.0).is_none());
        assert_eq!(span(&e), (1, 3));
        assert_eq!(e.undo_steps(), steps);
        // let go further out (the same press ending over frame 6): one undo step, back to 3
        let out = [381.0, 414.0, 457.0, 500.0, 559.0, 589.0, 589.0];
        let spans = replay(&mut e, &out, 20.0);
        assert_eq!(lengths(&spans), vec![3, 4, 5]);
        assert_eq!(span(&e), (1, 5));
        assert_eq!(e.undo_steps(), steps + 1);
        assert!(e.undo());
        assert_eq!(span(&e), (1, 3));
    }

    #[test]
    fn a_grip_takes_a_press_round_its_handle_and_the_start_grip_takes_the_frame_under_the_finger() {
        let fx = |f: u32| chrome::frame_x(f, FW, 0.0);
        // a drawing on frames 2-4 chosen (the row selected on frame 2)
        let mut e = drawing_at(2, 3);
        e.go_to_frame(2);
        assert!(e.current_drawing_id().is_some());
        let y = 25.0;
        // its start grip: 6 left of the outline to 18 into it (the handle 12 and 6 round it)
        let outline = fx(2) - 1.0;
        for (x, hit) in [(outline - 7.0, false), (outline - 5.0, true), (outline + 17.0, true), (outline + 19.0, false)]
        {
            e.grid_press(Vec2::new(x, y), FW, WIN, 0.0);
            assert_eq!(e.grid.press.as_ref().and_then(|p| p.grip).is_some(), hit, "{x}");
            e.grid_cancel(0.0);
        }
        // pressed and dragged left past the slop: the first frame is the one under the finger
        // (frame 1 once the finger is in it), the end staying; right, it follows to the end
        e.grid_press(Vec2::new(outline + 4.0, y), FW, WIN, 1.0);
        e.grid_move(Vec2::new(outline - 8.0, y), 1.05);
        assert_eq!(span(&e), (1, 4));
        e.grid_move(Vec2::new(fx(3) + 40.0, y), 1.1);
        assert_eq!(span(&e), (3, 2));
        e.grid_move(Vec2::new(fx(9), y), 1.15);
        assert_eq!(span(&e), (4, 1));
        assert_eq!(e.grid_view(1.15).map(|v| v.scrolling), Some(false));
        e.grid_release(1.2);
        assert_eq!(span(&e), (4, 1));
        // the end grip moved up or down, not across: it takes the frame left of the finger
        // (the drawing's one frame kept); a tap on a grip is a tap on what is under it
        assert!(e.undo());
        assert_eq!(span(&e), (2, 3));
        let end = fx(5) - 4.0;
        assert_eq!(tap(&mut e, Vec2::new(end, y), 2.0), None);
        assert_eq!(e.frame, 4);
        e.grid_press(Vec2::new(end, y), FW, WIN, 3.0);
        e.grid_move(Vec2::new(end, y + 20.0), 3.05);
        assert_eq!(span(&e), (2, 2));
        e.grid_release(3.1);
    }

    #[test]
    fn on_the_testers_phone_a_grip_reaches_as_far_under_a_finger_as_on_the_measured_screen() {
        let fx = |f: u32| chrome::frame_x(f, FW, 0.0);
        let y = 25.0;
        // a drawing on frames 2-4 chosen; its start grip's handle 12 units from the outline's left,
        // its middle 6 in
        let outline = fx(2) - 1.0;
        let middle = outline + chrome::GRIP_HANDLE / 2.0;
        let taken = |e: &mut Editor, at: Vec2| {
            e.grid_press(at, FW, WIN, 0.0);
            let hit = e.grid.press.as_ref().and_then(|p| p.grip).is_some();
            e.grid_cancel(0.0);
            hit
        };
        // the phone at 72 % (720 × 1604 pixels, 280 to the inch, 1.26 pixels a unit): the reach
        // grown 1.363 times, 16.4 either side of the handle's middle (3.74 mm across, the measured
        // screen's 24 points); its row 50 units high grown to 68.2 about its middle
        let mut e = drawing_at(2, 3);
        e.go_to_frame(2);
        e.set_viewport(crate::editor::Viewport { width: 1604.0, height: 720.0, density: 1.26, insets: [0.0; 4] });
        e.set_screen_ppi(280.0);
        let g = e.touch_growth();
        assert!((g - 1.3633).abs() < 1e-3, "{g}");
        let half = 12.0 * g;
        let mm = 2.0 * half * 1.26 / 280.0 * 25.4;
        assert!(mm >= 24.0 / 163.0 * 25.4 - 1e-3, "{mm}");
        for (dx, hit) in [(-half + 0.3, true), (-half - 0.3, false), (half - 0.3, true), (half + 0.3, false)] {
            assert_eq!(taken(&mut e, Vec2::new(middle + dx, y)), hit, "{dx}");
        }
        // 2.7 mm before (the presses that missed it on the tester's phone landed 7 units further out
        // than the old reach): 4 units past the old reach's edge now takes it
        assert!(taken(&mut e, Vec2::new(outline - 10.0, y)));
        // up and down: 34.1 about the row's middle
        let mid_y = chrome::TIMELINE_ROW / 2.0;
        assert!(taken(&mut e, Vec2::new(middle, mid_y + 34.0)));
        assert!(!taken(&mut e, Vec2::new(middle, mid_y + 34.3)));
        // and it still retimes as it did: dragged left into frame 1, the first frame is 1
        e.grid_press(Vec2::new(outline - 10.0, y), FW, WIN, 1.0);
        e.grid_move(Vec2::new(fx(1) + 10.0, y), 1.05);
        e.grid_release(1.1);
        assert_eq!(span(&e), (1, 4));
        // on a tablet at 100 % (2.5 pixels a unit, 344 to the inch) the reach is the measured one:
        // 6 round the 12 handle
        let mut e = drawing_at(2, 3);
        e.go_to_frame(2);
        e.set_viewport(crate::editor::Viewport { width: 2560.0, height: 1600.0, density: 2.5, insets: [0.0; 4] });
        e.set_screen_ppi(344.4);
        assert_eq!(e.touch_growth(), 1.0);
        for (x, hit) in [(outline - 6.3, false), (outline - 5.7, true), (outline + 17.7, true), (outline + 18.3, false)]
        {
            assert_eq!(taken(&mut e, Vec2::new(x, y)), hit, "{x}");
        }
        // nothing told of the screen (the desktop): as measured
        let mut e = drawing_at(2, 3);
        e.go_to_frame(2);
        e.set_viewport(crate::editor::Viewport { width: 1604.0, height: 720.0, density: 1.26, insets: [0.0; 4] });
        assert!(!taken(&mut e, Vec2::new(outline - 10.0, y)));
    }

    #[test]
    fn a_grip_held_still_lifts_its_cell_as_anywhere_and_moved_first_retimes() {
        let fx = |f: u32| chrome::frame_x(f, FW, 0.0);
        let y = 25.0;
        // held on the end's handle inside the cell for the hold: the drawing lifts and moves whole
        let mut e = one_drawing(3);
        let inside = fx(4) - 5.0;
        e.grid_press(Vec2::new(inside, y), FW, WIN, 0.0);
        e.grid_move(Vec2::new(inside, y), HOLD_SECONDS + 0.05);
        assert!(e.grid_view(HOLD_SECONDS + 0.05).is_some_and(|v| v.lifted.is_some()));
        e.grid_move(Vec2::new(inside + FW * 2.0, y), HOLD_SECONDS + 0.3);
        e.grid_release(HOLD_SECONDS + 0.35);
        assert_eq!(span(&e), (3, 3));
        // held just past its end (nothing under the finger to lift), then dragged: it retimes
        let mut e = one_drawing(3);
        let past = fx(4) + 3.0;
        e.grid_press(Vec2::new(past, y), FW, WIN, 0.0);
        e.grid_move(Vec2::new(past, y), 1.0);
        assert!(e.grid_view(1.0).is_some_and(|v| v.lifted.is_none()));
        e.grid_move(Vec2::new(fx(6) + 10.0, y), 1.2);
        e.grid_release(1.25);
        assert_eq!(span(&e), (1, 5));
    }

    #[test]
    fn a_grip_dragged_near_the_grids_side_scrolls_it_and_a_cancel_keeps_the_retiming() {
        let mut e = one_drawing(3);
        let fx = |f: u32| chrome::frame_x(f, FW, 0.0);
        e.grid_press(Vec2::new(fx(4) - 4.0, 25.0), FW, WIN, 0.0);
        e.grid_move(Vec2::new(WIN.width - 10.0, 25.0), 0.1);
        let view = e.grid_view(0.1).unwrap();
        assert!(view.auto_scroll > 0.0 && !view.scrolling, "{view:?}");
        // the end follows to the frame left of the finger at the grid's right side
        let column = chrome::frame_at(WIN.width - 10.0, FW, 0.0);
        assert_eq!(span(&e), (1, column - 1));
        let steps = e.undo_steps();
        e.grid_cancel(0.2);
        assert_eq!(span(&e), (1, column - 1));
        assert_eq!(e.undo_steps(), steps + 1);
        assert!(e.grid_view(0.3).is_none());
    }
}
