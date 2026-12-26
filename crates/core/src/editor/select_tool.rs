//! The selection tool: the pen (or a finger, with finger drawing on) draws areas freehand, as
//! rectangles or as ellipses (corner to corner), each added to the selection or taken from it
//! (the top bar's Add and Subtract), one undo step each. A freehand lasso is closed when the pen
//! lifts, or, with Settings' Manually Close Selections on (the default), waits: the next stroke
//! carries it on from its last point, and a tap on its start (a handle there) closes it, as do a
//! rectangle or ellipse started and a tool change. The area being drawn shows as a marching dashed
//! line, light over dark and dark over light. The More menu copies or cuts what is selected (or
//! the whole layer, without a selection) for Paste, which adds it as a new layer and picks the
//! transform tool; it also inverts the selection and softens its edge.

use crate::editor::Step;
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::lift::Lift;
use tooncraft_engine::project::Project;
use tooncraft_engine::selection::{Area, Shape};

use super::Editor;
use super::clipboard::{Copied, blocks_of};
use super::lock_check::Action;
use super::transform::GizmoPoint;

/// How the selection tool draws areas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum SelectionMode {
    #[default]
    Freehand,
    Rectangle,
    Ellipse,
}

impl SelectionMode {
    pub const ALL: [SelectionMode; 3] = [SelectionMode::Freehand, SelectionMode::Rectangle, SelectionMode::Ellipse];

    pub fn label(self) -> &'static str {
        match self {
            SelectionMode::Freehand => "Freehand",
            SelectionMode::Rectangle => "Rectangle",
            SelectionMode::Ellipse => "Ellipse",
        }
    }

    /// Its number in the settings file.
    pub fn raw(self) -> u32 {
        match self {
            SelectionMode::Freehand => 0,
            SelectionMode::Rectangle => 1,
            SelectionMode::Ellipse => 2,
        }
    }

    pub fn from_raw(v: u32) -> SelectionMode {
        match v {
            1 => SelectionMode::Rectangle,
            2 => SelectionMode::Ellipse,
            _ => SelectionMode::Freehand,
        }
    }
}

/// What the More menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SelectionAction {
    Copy,
    Cut,
    Paste,
    Invert,
    SoftEdge,
    CreateMask,
}

impl SelectionAction {
    pub fn label(self) -> &'static str {
        match self {
            SelectionAction::Copy => "Copy",
            SelectionAction::Cut => "Cut",
            SelectionAction::Paste => "Paste",
            SelectionAction::Invert => "Invert",
            SelectionAction::SoftEdge => "Soft Edge",
            SelectionAction::CreateMask => "Create Mask",
        }
    }
}

/// An area being drawn.
#[derive(Clone, Debug)]
pub(crate) struct OpenArea {
    pub shape: Shape,
    pub additive: bool,
    /// Where it started (canvas pixels).
    pub start: Vec2,
    /// A stroke is drawing it now (else it is a lasso waiting to be closed).
    pub drawing: bool,
    /// How many points it had when this stroke began (a called-off stroke goes back to them).
    pub from: usize,
    /// A stroke that touched down by a waiting lasso's start: where (screen pixels), until it
    /// moves away.
    pub held: Option<Vec2>,
    /// When the last point was taken (seconds).
    pub last: Option<f64>,
}

/// Points come no closer in time than this (seconds).
pub const INPUT_STEP: f64 = 1.0 / 60.0;
/// A stroke touching down this near a waiting lasso's start (interface units) closes it with a
/// tap, or carries the lasso on once it has moved this far.
pub const CLOSE_REACH: f32 = 20.0;
pub const CLOSE_MOVE: f32 = 10.0;
/// The handle on a waiting lasso's start, interface units.
pub const CLOSE_HANDLE: f32 = 20.0;
/// The outline of the area being drawn: dashes this long and this far apart, this wide, moving
/// this fast along it (screen pixels, and pixels a second).
pub const DASH: f32 = 8.0;
pub const DASH_WIDTH: f32 = 2.0;
pub const DASH_SPEED: f32 = 40.0;

/// The notice when Copy or Cut finds nothing painted in the selection.
pub const NOTHING_SELECTED: &str = "Nothing is painted in the selection";

/// One dash of the outline: its points (interface units) and colour (`0xRRGGBB`).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SelectionDash {
    pub points: Vec<GizmoPoint>,
    pub colour: u32,
}

/// What the selection tool shows over the canvas while an area is drawn.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SelectionOverlay {
    pub dashes: Vec<SelectionDash>,
    /// The dashes' width (interface units) and opacity.
    pub width: f32,
    pub alpha: f32,
    /// The handle closing a waiting lasso, and its size (interface units).
    pub close: Option<GizmoPoint>,
    pub close_size: f32,
}

impl Editor {
    pub fn selection_mode(&self) -> SelectionMode {
        self.sel.mode
    }

    pub fn set_selection_mode(&mut self, mode: SelectionMode) {
        if self.sel.mode != mode {
            self.sel.mode = mode;
            self.settings_changed = true;
            self.changed();
        }
    }

    /// Whether new areas take from the selection (Subtract), else add to it (Add).
    pub fn selection_subtracts(&self) -> bool {
        self.sel.subtract
    }

    pub fn set_selection_subtracts(&mut self, on: bool) {
        if self.sel.subtract != on {
            self.sel.subtract = on;
            self.settings_changed = true;
            self.changed();
        }
    }

    /// Settings › Tools › Manually Close Selections.
    pub fn set_manual_close(&mut self, on: bool) {
        self.sel.manual_close = on;
    }

    /// Whether a selection tool stroke is under way.
    pub(super) fn selection_drawing(&self) -> bool {
        self.sel.open.as_ref().is_some_and(|o| o.drawing)
    }

    /// The selection tool goes down at screen point `at`.
    pub(super) fn selection_begin(&mut self, at: Vec2) -> bool {
        let Some(p) = self.view.screen_to_canvas(at) else { return false };
        let reach_density = self.reach_density();
        let lasso = self.sel.mode == SelectionMode::Freehand && self.sel.manual_close;
        if let Some(open) = self.sel.open.as_mut() {
            if let (true, Shape::Freehand(points)) = (lasso, &mut open.shape) {
                // a waiting lasso carries on from its last point (or, by its start, may be closed)
                open.drawing = true;
                open.from = points.len();
                open.last = None;
                let start = self.view.to_screen().apply(open.start);
                if start.distance(at) <= CLOSE_REACH * reach_density {
                    open.held = Some(at);
                } else {
                    points.push(p);
                    open.last = self.pen_time;
                }
                self.changed();
                return true;
            }
            // anything else closes it first
            self.commit_open_area();
        }
        let shape = match self.sel.mode {
            SelectionMode::Freehand => Shape::Freehand(vec![p]),
            SelectionMode::Rectangle => Shape::Rect([p.x, p.y, p.x, p.y]),
            SelectionMode::Ellipse => Shape::Ellipse([p.x, p.y, p.x, p.y]),
        };
        self.sel.open = Some(OpenArea {
            shape,
            additive: !self.sel.subtract,
            start: p,
            drawing: true,
            from: 0,
            held: None,
            last: self.pen_time,
        });
        self.changed();
        true
    }

    /// The selection tool's stroke goes on to screen point `at`.
    pub(super) fn selection_to(&mut self, at: Vec2) {
        let density = self.viewport.density.max(1e-3);
        let now = self.pen_time;
        let view = self.view;
        let Some(open) = self.sel.open.as_mut().filter(|o| o.drawing) else { return };
        if let Some(down) = open.held {
            if down.distance(at) < CLOSE_MOVE * density {
                return;
            }
            // moved away from the start: the lasso carries on from where the pen went down
            open.held = None;
            if let (Shape::Freehand(points), Some(d)) = (&mut open.shape, view.screen_to_canvas(down)) {
                points.push(d);
            }
        } else if let (Some(t), Some(last)) = (now, open.last)
            && t - last < INPUT_STEP
        {
            return;
        }
        let Some(p) = view.screen_to_canvas(at) else { return };
        open.last = now.or(open.last);
        match &mut open.shape {
            Shape::Freehand(points) => points.push(p),
            Shape::Rect(r) | Shape::Ellipse(r) => {
                r[2] = p.x;
                r[3] = p.y;
            }
        }
        self.changed();
    }

    /// The selection tool's stroke ends: a rectangle or ellipse is added, a lasso closed (or left
    /// waiting, closed by hand); a tap on a waiting lasso's start closes it.
    pub(super) fn selection_end(&mut self) {
        // a path layer's points inside the selection (the area drawn counted) are marked
        if self.selection_drawing() {
            self.mark_selected_points();
        }
        let manual = self.sel.manual_close;
        let Some(open) = self.sel.open.as_mut().filter(|o| o.drawing) else { return };
        open.drawing = false;
        let tapped_start = open.held.take().is_some();
        let lasso = matches!(open.shape, Shape::Freehand(_));
        if lasso && manual && !tapped_start {
            self.changed();
            return;
        }
        self.commit_open_area();
    }

    /// The selection tool's stroke is called off: what it drew goes.
    pub(super) fn selection_cancel(&mut self) {
        // the points are marked as at any stroke's end
        if self.selection_drawing() {
            self.mark_selected_points();
        }
        let Some(open) = self.sel.open.as_mut().filter(|o| o.drawing) else { return };
        open.drawing = false;
        open.held = None;
        let from = open.from;
        // a lasso drawn before this stroke stays, waiting; anything else goes
        let kept = match &mut open.shape {
            Shape::Freehand(points) if from > 0 => {
                points.truncate(from);
                true
            }
            _ => false,
        };
        if !kept {
            self.sel.open = None;
        }
        self.changed();
    }

    /// Adds the area being drawn to the selection (making one if there was none): one undo step.
    pub(super) fn commit_open_area(&mut self) -> bool {
        let Some(open) = self.sel.open.take() else { return false };
        let before = self.snapshot();
        let mut area = self.sel.area.clone().unwrap_or_default();
        area.areas.push(Area { shape: open.shape, additive: open.additive });
        self.set_selection(Some(area));
        self.record_step(Step::Selection, before);
        self.merging = None;
        true
    }

    /// What shows over the canvas while an area is drawn, at `time` (seconds; the dashes move).
    pub fn selection_overlay(&self, time: f64) -> Option<SelectionOverlay> {
        let open = self.sel.open.as_ref()?;
        let density = self.viewport.density.max(1e-3);
        let m = self.view.to_screen();
        let mut points: Vec<Vec2> = open.shape.outline().into_iter().map(|p| m.apply(p)).collect();
        let lasso = matches!(open.shape, Shape::Freehand(_));
        // a lasso shows open until it is closed; the other shapes closed
        if !lasso && let Some(&first) = points.first() {
            points.push(first);
        }
        let phase = ((time * f64::from(DASH_SPEED)) % f64::from(2.0 * DASH)) as f32;
        let dashes = dashes(&points, phase)
            .into_iter()
            .map(|d| {
                let middle = d.get(d.len() / 2).copied().unwrap_or(Vec2::ZERO);
                SelectionDash {
                    points: d.iter().map(|p| GizmoPoint { x: p.x / density, y: p.y / density }).collect(),
                    colour: self.contrast_under(middle),
                }
            })
            .collect();
        let close = (lasso && self.sel.manual_close).then(|| {
            let s = m.apply(open.start);
            GizmoPoint { x: s.x / density, y: s.y / density }
        });
        Some(SelectionOverlay {
            dashes,
            width: DASH_WIDTH / density,
            alpha: self.sel.visibility,
            close,
            close_size: CLOSE_HANDLE,
        })
    }

    /// White over what is dark at screen point `at`, black over what is light.
    fn contrast_under(&self, at: Vec2) -> u32 {
        let (w, h) = self.canvas_size();
        let on_page = self
            .view
            .screen_to_canvas(at)
            .is_some_and(|p| p.x >= 0.0 && p.y >= 0.0 && p.x < w as f32 && p.y < h as f32);
        let under = if on_page {
            self.sample(at).unwrap_or(tooncraft_engine::colour::Rgba::WHITE)
        } else {
            tooncraft_engine::colour::Rgba::from_rgb_hex(self.surround())
        };
        let luma = 0.299 * under.r + 0.587 * under.g + 0.114 * under.b;
        if luma.clamp(0.0, 1.0).round() >= 1.0 { 0x000000 } else { 0xFFFFFF }
    }

    // ---- the More menu ----

    /// What the More menu offers now: Copy; Cut with a layer to cut from (not a text or a symbol
    /// layer with a selection: its picture is its text's or its clip's); Paste with something
    /// copied (layers here, or a picture another app copied since); Invert and Soft Edge with a
    /// selection of at least one area.
    pub fn selection_actions(&self) -> Vec<SelectionAction> {
        let mut out = vec![SelectionAction::Copy];
        let layer = self.current_drawing().and_then(|d| d.layers.get(self.selected_drawing_layer()));
        if layer.is_some_and(|l| self.sel.area.is_none() || !(l.is_text() || l.is_symbol())) {
            out.push(SelectionAction::Cut);
        }
        if self.can_paste_layers() || self.system_picture_first() {
            out.push(SelectionAction::Paste);
        }
        if self.sel.area.as_ref().is_some_and(|a| !a.areas.is_empty()) {
            out.extend([SelectionAction::Invert, SelectionAction::SoftEdge, SelectionAction::CreateMask]);
        }
        out
    }

    /// Does a More menu item (Soft Edge opens its slider: the interface's part).
    pub fn selection_action(&mut self, action: SelectionAction) -> bool {
        match action {
            SelectionAction::Copy => self.copy_selection(false),
            SelectionAction::Cut => self.copy_selection(true),
            SelectionAction::Paste => self.paste_layers(),
            SelectionAction::Invert => self.invert_selection(),
            SelectionAction::SoftEdge => false,
            SelectionAction::CreateMask => self.create_mask(),
        }
    }

    /// Copies what is selected on the selected layer (all of it without a selection) for Paste;
    /// `cut` takes it off the layer too (without a selection, the layer goes). A selection is let
    /// go of: with Cut or a selection, one undo step. Nothing painted in the selection: a notice.
    pub fn copy_selection(&mut self, cut: bool) -> bool {
        self.commit_open_area();
        self.drop_lift();
        let i = self.selected_drawing_layer();
        let Some(l) = self.current_drawing().and_then(|d| d.layers.get(i)).cloned() else { return false };
        if cut && self.refuse_action(Action::Cut(i)) {
            return false;
        }
        if self.sel.area.is_none() {
            // the layer as it is (a group with what is in it), its transparency unlocked
            let mut layers = self.current_drawing().map(|d| blocks_of(&d.layers, &[i])).unwrap_or_default();
            for l in &mut layers {
                l.alpha_lock = false;
            }
            self.put_on_clipboard(Copied::Layers(layers));
            if !cut {
                self.changed();
                return true;
            }
            // a drawing keeps one layer: the last one is cleared instead
            return self.delete_drawing_layer(i) || self.clear_drawing_layer(i);
        }
        // a vector layer's, a path layer's or a vector group's part: cut along the selection's
        // outline (as the transform tool cuts it), a layer of the same kind holding what lies inside
        if let Some(sel) = self.sel.area.clone()
            && let Some((copy, parts)) = self.selected_vector_part(i, &sel)
        {
            if copy.is_empty() {
                self.notice = Some(NOTHING_SELECTED.into());
                self.changed();
                return false;
            }
            self.put_on_clipboard(Copied::Layers(copy));
            return self.step(if cut { Step::SelectionCut } else { Step::SelectionCopied }, |e| {
                if cut {
                    e.leave_outside(&parts);
                }
                e.set_selection(None);
                true
            });
        }
        // a symbol's picture is its clip's, a text's its text's
        if l.is_vector() || l.is_symbol() || l.is_path() || l.is_text() {
            return false;
        }
        let Some(mask) = self.layer_mask(i) else { return false };
        let Some(part) = Lift::take(l.id, &l.pixels, Some(&mask)) else {
            self.notice = Some(NOTHING_SELECTED.into());
            self.changed();
            return false;
        };
        // a new layer of its own, named as a new layer of the drawing would be
        let name = self.current_drawing().map_or_else(
            || "Layer 1".to_owned(),
            |d| Project::free_name("Layer", d.layers.iter().map(|l| l.name.as_str())),
        );
        let mut copy = self.project.new_drawing_layer(&name);
        copy.pixels = part.pixels;
        copy.transform = l.transform;
        self.put_on_clipboard(Copied::Layers(vec![copy]));
        let rest = part.rest;
        self.step(if cut { Step::SelectionCut } else { Step::SelectionCopied }, |e| {
            if cut && let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) {
                l.pixels = rest;
                l.settle_pivot();
                let id = l.id;
                e.recentre_holders(id);
            }
            e.set_selection(None);
            true
        })
    }
}

/// The dashes along the polyline `points` (screen pixels): [`DASH`] on, [`DASH`] off, the pattern
/// moved `phase` along.
fn dashes(points: &[Vec2], phase: f32) -> Vec<Vec<Vec2>> {
    let period = 2.0 * DASH;
    let mut out = Vec::new();
    let mut current: Vec<Vec2> = Vec::new();
    let mut s = if phase.is_finite() { phase.rem_euclid(period) } else { 0.0 };
    for pair in points.windows(2) {
        let (a, b) = match pair {
            [a, b] => (*a, *b),
            _ => continue,
        };
        let len = a.distance(b);
        if !(len.is_finite() && len > 0.0) {
            continue;
        }
        let mut t = 0.0;
        // each turn ends at a dash's end, a gap's end or the segment's end
        for _ in 0..100_000 {
            if t >= len {
                break;
            }
            let into = s % period;
            let on = into < DASH;
            let left = if on { DASH - into } else { period - into };
            let step = left.min(len - t).max(1e-4);
            if on {
                if current.is_empty() {
                    current.push(a.lerp(b, t / len));
                }
                current.push(a.lerp(b, ((t + step) / len).min(1.0)));
            }
            t += step;
            s += step;
            if on && step >= left - 1e-4 && !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
        }
    }
    if current.len() > 1 {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::geom::{Affine, Vec2};
    use tooncraft_engine::project::Project;
    use tooncraft_engine::selection::Shape;

    use super::*;
    use crate::editor::{Tool, Viewport};

    const BLACK: [u8; 4] = [0, 0, 0, 255];

    /// An editor on a 200 × 100 canvas shown 1:1 at the screen's top left, a black square at
    /// (40..60, 40..60), the selection tool picked.
    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(40, 40, 20, 20, &BLACK.repeat(20 * 20));
            l.settle_pivot();
        }
        e.pick_tool(Tool::Selection);
        e
    }

    fn stroke(e: &mut Editor, points: &[(f32, f32)]) {
        let mut it = points.iter().map(|&(x, y)| Vec2::new(x, y));
        let Some(first) = it.next() else { return };
        assert!(e.stroke_begin(first, 1.0));
        for p in it {
            e.stroke_to(p, 1.0);
        }
        e.stroke_end();
    }

    fn selected(e: &Editor, x: u32, y: u32) -> u8 {
        e.sel.mask.as_ref().map_or(0, |m| m.pixel(x, y)[3])
    }

    #[test]
    fn rectangles_and_ellipses_go_corner_to_corner_and_each_is_an_undo_step() {
        let mut e = editor();
        e.set_selection_mode(SelectionMode::Rectangle);
        // drawn up and left
        stroke(&mut e, &[(80.0, 70.0), (50.0, 40.0), (20.0, 10.0)]);
        assert_eq!(e.selection().unwrap().areas.len(), 1);
        assert_eq!((selected(&e, 20, 10), selected(&e, 79, 69), selected(&e, 80, 50)), (255, 255, 0));
        // an ellipse taken away inside it
        e.set_selection_mode(SelectionMode::Ellipse);
        e.set_selection_subtracts(true);
        stroke(&mut e, &[(30.0, 20.0), (70.0, 60.0)]);
        assert_eq!((selected(&e, 50, 40), selected(&e, 21, 11)), (0, 255));
        assert!(e.undo());
        assert_eq!(selected(&e, 50, 40), 255);
        assert!(e.undo());
        assert!(!e.has_selection());
    }

    #[test]
    fn a_lasso_waits_to_be_closed_by_a_tap_on_its_start_and_carries_on_in_between() {
        let mut e = editor();
        stroke(&mut e, &[(20.0, 20.0), (100.0, 20.0)]);
        // still open: nothing selected yet, no hatching, the close handle on its start
        assert!(e.has_selection() && e.selection().is_none() && e.selection_shown().is_none());
        let o = e.selection_overlay(0.0).unwrap();
        assert_eq!(o.close, Some(GizmoPoint { x: 20.0, y: 20.0 }));
        assert!(!o.dashes.is_empty());
        // another stroke carries on from the last point (a straight join)
        stroke(&mut e, &[(100.0, 80.0), (20.0, 80.0)]);
        assert!(e.selection().is_none());
        // a stroke that starts by the start but moves away carries on too
        stroke(&mut e, &[(25.0, 25.0), (40.0, 50.0)]);
        assert!(e.selection().is_none());
        // a tap there closes it
        stroke(&mut e, &[(22.0, 18.0)]);
        let s = e.selection().unwrap();
        assert_eq!(s.areas.len(), 1);
        assert_eq!((selected(&e, 60, 50), selected(&e, 150, 50)), (255, 0));
        assert!(e.selection_overlay(0.0).is_none());
        // one undo step for the whole lasso
        assert!(e.undo());
        assert!(!e.has_selection());
    }

    #[test]
    fn without_closing_by_hand_a_lasso_closes_as_the_pen_lifts() {
        let mut e = editor();
        e.set_manual_close(false);
        stroke(&mut e, &[(20.0, 20.0), (100.0, 20.0), (100.0, 80.0), (20.0, 80.0)]);
        assert_eq!(e.selection().unwrap().areas.len(), 1);
        assert_eq!(selected(&e, 60, 50), 255);
        assert!(e.selection_overlay(0.0).is_none_or(|o| o.close.is_none()));
    }

    #[test]
    fn a_tap_selects_nothing_and_a_rectangle_or_tool_change_closes_a_waiting_lasso() {
        let mut e = editor();
        e.set_selection_mode(SelectionMode::Rectangle);
        stroke(&mut e, &[(50.0, 50.0)]);
        // a selection with nothing in it: all hatched
        assert!(e.selection().is_some() && e.sel.mask.as_ref().unwrap().is_clear());
        e.clear_selection();
        e.set_selection_mode(SelectionMode::Freehand);
        stroke(&mut e, &[(20.0, 20.0), (100.0, 20.0), (100.0, 80.0)]);
        e.set_selection_mode(SelectionMode::Rectangle);
        stroke(&mut e, &[(150.0, 10.0), (190.0, 30.0)]);
        assert_eq!(e.selection().unwrap().areas.len(), 2);
        e.set_selection_mode(SelectionMode::Freehand);
        stroke(&mut e, &[(10.0, 90.0), (60.0, 90.0), (60.0, 99.0)]);
        e.pick_tool(Tool::Brush);
        assert_eq!(e.selection().unwrap().areas.len(), 3);
    }

    #[test]
    fn a_called_off_stroke_takes_back_only_its_own_points() {
        let mut e = editor();
        stroke(&mut e, &[(20.0, 20.0), (100.0, 20.0)]);
        // a second finger calls the next stroke off: the lasso waits as it was
        assert!(e.stroke_begin(Vec2::new(100.0, 80.0), 1.0));
        e.stroke_to(Vec2::new(60.0, 90.0), 1.0);
        e.cancel_stroke();
        let points = match &e.sel.open.as_ref().unwrap().shape {
            Shape::Freehand(p) => p.len(),
            _ => 0,
        };
        assert_eq!(points, 2);
        assert!(!e.selection_drawing());
        // a rectangle called off goes
        e.clear_selection();
        e.set_selection_mode(SelectionMode::Rectangle);
        assert!(e.stroke_begin(Vec2::new(10.0, 10.0), 1.0));
        e.stroke_to(Vec2::new(60.0, 60.0), 1.0);
        e.cancel_stroke();
        assert!(!e.has_selection());
        // undo drops a waiting lasso first
        e.set_selection_mode(SelectionMode::Freehand);
        stroke(&mut e, &[(20.0, 20.0), (100.0, 20.0)]);
        assert!(e.can_undo() && e.undo());
        assert!(!e.has_selection());
    }

    #[test]
    fn deselect_lets_go_of_the_selection_and_a_lasso_being_drawn() {
        let mut e = editor();
        stroke(&mut e, &[(20.0, 20.0), (100.0, 20.0)]);
        assert!(e.clear_selection());
        assert!(!e.has_selection());
        e.set_selection_mode(SelectionMode::Rectangle);
        stroke(&mut e, &[(20.0, 20.0), (100.0, 80.0)]);
        assert!(e.clear_selection());
        assert!(!e.has_selection());
        assert!(e.undo());
        assert!(e.has_selection());
    }

    #[test]
    fn the_more_menu_offers_paste_for_a_picture_another_app_copied() {
        // on the Legion as a phone: a picture copied in a browser, nothing copied here: the menu
        // offered only Copy and Cut, though its Paste takes such a picture
        let mut e = editor();
        e.pick_tool(Tool::Selection);
        assert!(!e.selection_actions().contains(&SelectionAction::Paste));
        e.note_system_picture(Some(41));
        assert!(e.selection_actions().contains(&SelectionAction::Paste));
        // its Paste asks the interface for the picture (nothing put in yet, the ask waiting)
        assert!(!e.selection_action(SelectionAction::Paste));
        assert!(e.system_paste_waiting() && e.take_system_paste() && !e.system_paste_waiting());
        // the picture gone from the system's clipboard: no Paste again
        e.note_system_picture(None);
        assert!(!e.selection_actions().contains(&SelectionAction::Paste));
    }

    #[test]
    fn brushes_the_eraser_and_the_fill_stay_inside_the_selection() {
        let mut e = editor();
        e.set_selection_mode(SelectionMode::Rectangle);
        stroke(&mut e, &[(0.0, 0.0), (100.0, 100.0)]);
        e.pick_tool(Tool::Brush);
        e.set_brush_size(0.3);
        stroke(&mut e, &[(80.0, 20.0), (120.0, 20.0), (160.0, 20.0)]);
        let px = |e: &Editor, x, y| e.current_drawing().unwrap().layers[0].pixels.pixel(x, y)[3];
        assert!(px(&e, 90, 20) > 0);
        assert_eq!(px(&e, 130, 20), 0);
        // the eraser leaves the part outside
        e.pick_tool(Tool::Eraser);
        e.set_brush_size(1.0);
        e.set_selection(Some(tooncraft_engine::selection::Selection::of(Shape::Rect([0.0, 0.0, 50.0, 100.0]))));
        stroke(&mut e, &[(30.0, 50.0), (70.0, 50.0)]);
        assert_eq!(px(&e, 45, 50), 0);
        assert_eq!(px(&e, 55, 50), 255);
        // a fill of the empty canvas fills only the selection
        e.pick_tool(Tool::Fill);
        e.current_drawing_mut().unwrap().layers[0].pixels.clear();
        assert!(e.stroke_begin(Vec2::new(10.0, 10.0), 1.0));
        e.stroke_end();
        assert_eq!((px(&e, 10, 10), px(&e, 49, 90), px(&e, 50, 90)), (255, 255, 0));
    }

    #[test]
    fn copy_and_cut_take_what_is_selected_and_paste_adds_it_above_with_the_transform_tool() {
        let mut e = editor();
        e.set_selection_mode(SelectionMode::Rectangle);
        stroke(&mut e, &[(30.0, 30.0), (50.0, 70.0)]);
        assert_eq!(
            e.selection_actions(),
            vec![
                SelectionAction::Copy,
                SelectionAction::Cut,
                SelectionAction::Invert,
                SelectionAction::SoftEdge,
                SelectionAction::CreateMask
            ]
        );
        // cut: the left half goes, the selection with it
        assert!(e.selection_action(SelectionAction::Cut));
        assert!(!e.has_selection());
        let layers = |e: &Editor| e.current_drawing().unwrap().layers.clone();
        assert_eq!(layers(&e)[0].pixels.pixel(45, 50)[3], 0);
        assert_eq!(layers(&e)[0].pixels.pixel(55, 50), BLACK);
        assert!(e.selection_actions().contains(&SelectionAction::Paste));
        // paste: a new layer above with the cut part where it was, the transform tool in hand
        assert!(e.selection_action(SelectionAction::Paste));
        let l = layers(&e);
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].name.as_str(), e.selected_drawing_layer(), e.tool()), ("Layer 2", 0, Tool::Pointer));
        assert_eq!(l[0].pixels.pixel(45, 50), BLACK);
        assert_eq!(l[0].pixels.pixel(55, 50)[3], 0);
        // undo: the paste, then the cut (the selection back)
        assert!(e.undo());
        assert_eq!(layers(&e).len(), 1);
        assert!(e.undo());
        assert_eq!(layers(&e)[0].pixels.pixel(45, 50), BLACK);
        assert!(e.has_selection());
    }

    /// A level line from (20, y) to (180, y), its points 10 apart, stroked.
    fn line(y: f32) -> tooncraft_engine::vector::VectorShape {
        use tooncraft_engine::vector::path::{PathPoint, Subpath};
        tooncraft_engine::vector::VectorShape {
            subpaths: vec![Subpath {
                points: (0..=16).map(|i| PathPoint::corner(20.0 + i as f32 * 10.0, y)).collect(),
                closed: false,
            }],
            stroke: tooncraft_engine::vector::Paint::Colour(tooncraft_engine::colour::Rgba::new(0.0, 0.0, 0.0, 1.0)),
            stroke_width: 2.0,
            ..Default::default()
        }
    }

    /// An editor (200 × 100 shown 1:1) holding, from the top, an open vector group of two path
    /// layers (lines at y 30 and 70), a vector layer (a line at y 50) and a text layer; the
    /// selection tool in hand and the left half of the canvas selected.
    fn vector_editor() -> Editor {
        use tooncraft_engine::groups::Group;
        use tooncraft_engine::vector::VectorArt;
        use tooncraft_engine::vector::path_layer::PathArt;
        let mut p = Project::new("t", 200, 100, 24);
        let mut group = p.new_layer_group("Group");
        group.group = Some(Group { collapsed: false, ..Group::default() });
        let mut a = p.new_path_layer("Upper", PathArt { shape: line(30.0), ..PathArt::default() });
        let mut b = p.new_path_layer("Lower", PathArt { shape: line(70.0), ..PathArt::default() });
        (a.depth, b.depth) = (1, 1);
        let mut v = p.new_vector_layer("Vector");
        v.vector = Some(VectorArt { shapes: vec![line(50.0)].into() });
        v.redraw();
        let t = p.new_text_layer("Text", tooncraft_engine::text::TextArt::default());
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.layers = vec![group, a, b, v, t];
        d.settle_groups();
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
        e.pick_tool(Tool::Selection);
        e.set_selection_mode(SelectionMode::Rectangle);
        stroke(&mut e, &[(0.0, 0.0), (100.0, 100.0)]);
        assert!(e.has_selection());
        e
    }

    /// The least and most x of layer `l`'s lines' points (its shapes' or its path's).
    fn xs(l: &tooncraft_engine::project::DrawingLayer) -> (f32, f32) {
        let shapes = match (&l.vector, &l.path) {
            (Some(v), _) => v.shapes.to_vec(),
            (_, Some(p)) => vec![p.shape.clone()],
            _ => Vec::new(),
        };
        let all: Vec<f32> =
            shapes.iter().flat_map(|s| s.subpaths.iter().flat_map(|r| r.points.iter().map(|q| q.at.x))).collect();
        (all.iter().copied().fold(f32::MAX, f32::min), all.iter().copied().fold(f32::MIN, f32::max))
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0
    }

    /// A tester's "there's no copy and paste": a selection's Copy and Cut did nothing on a vector
    /// layer (they only took pixels). They take the selected part of a vector layer's lines, cut
    /// along the selection's outline, into a vector layer of their own; Cut leaves the rest; Paste
    /// brings the part back above; one undo step each.
    #[test]
    fn copy_and_cut_take_the_selected_part_of_a_vector_layer() {
        let mut e = vector_editor();
        e.select_drawing_layer(3);
        let layers = |e: &Editor| e.current_drawing().unwrap().layers.clone();
        assert!(e.selection_actions().contains(&SelectionAction::Cut));
        // copy: the clipboard holds the left half, the layer is as it was, the selection gone
        assert!(e.selection_action(SelectionAction::Copy));
        assert!(!e.has_selection());
        assert!(near(xs(&layers(&e)[3]), (20.0, 180.0)));
        assert!(e.selection_action(SelectionAction::Paste));
        let l = layers(&e);
        assert_eq!(l.len(), 6);
        let pasted = &l[e.selected_drawing_layer()];
        assert!(pasted.vector.is_some(), "a vector layer of its own");
        assert!(near(xs(pasted), (20.0, 100.0)), "{:?}", xs(pasted));
        assert!(e.undo() && e.undo());
        // cut: the layer keeps the right half; undone, the whole line and the selection back
        assert!(e.has_selection());
        e.select_drawing_layer(3);
        assert!(e.selection_action(SelectionAction::Cut));
        assert!(near(xs(&layers(&e)[3]), (100.0, 180.0)), "{:?}", xs(&layers(&e)[3]));
        assert!(e.undo());
        assert!(near(xs(&layers(&e)[3]), (20.0, 180.0)));
        assert!(e.has_selection());
    }

    /// The same on a vector group: the copy is the group with each path's selected part, Cut
    /// leaves each path the rest; a path layer wholly inside goes with the cut.
    #[test]
    fn copy_and_cut_take_the_selected_part_of_a_vector_group_s_paths() {
        let mut e = vector_editor();
        e.select_drawing_layer(0);
        let group = e.current_drawing().unwrap().layers[0].id;
        assert!(e.selection_action(SelectionAction::Cut));
        let l = e.current_drawing().unwrap().layers.clone();
        assert_eq!(l.len(), 5);
        assert!(near(xs(&l[1]), (100.0, 180.0)) && near(xs(&l[2]), (100.0, 180.0)), "{:?} {:?}", xs(&l[1]), xs(&l[2]));
        assert!(e.paste());
        let l = e.current_drawing().unwrap().layers.clone();
        assert_eq!(l.len(), 8, "the group and its two paths pasted");
        let g = l.iter().position(|x| x.is_group() && x.id != group).unwrap();
        let parts: Vec<_> = l.iter().skip(g + 1).take(2).collect();
        assert!(
            parts.iter().all(|p| p.is_path() && near(xs(p), (20.0, 100.0))),
            "{:?}",
            parts.iter().copied().map(xs).collect::<Vec<_>>()
        );
        // a path wholly inside: cut, its layer goes
        let mut e = vector_editor();
        e.set_selection(Some(tooncraft_engine::selection::Selection::of(Shape::Rect([0.0, 0.0, 200.0, 40.0]))));
        e.select_drawing_layer(0);
        assert!(e.selection_action(SelectionAction::Cut));
        let names: Vec<String> = e.current_drawing().unwrap().layers.iter().map(|l| l.name.clone()).collect();
        assert_eq!(names, ["Group", "Lower", "Vector", "Text"]);
    }

    /// Nothing of a vector layer in the selection: the notice, as for pixels; a text layer with a
    /// selection offers no Cut (its picture is its text's), without one it does.
    #[test]
    fn an_empty_vector_part_tells_so_and_a_text_layer_with_a_selection_offers_no_cut() {
        let mut e = vector_editor();
        e.set_selection(Some(tooncraft_engine::selection::Selection::of(Shape::Rect([0.0, 0.0, 200.0, 20.0]))));
        e.select_drawing_layer(3);
        assert!(!e.selection_action(SelectionAction::Copy));
        assert_eq!(e.take_notice().as_deref(), Some(NOTHING_SELECTED));
        e.select_drawing_layer(4);
        assert!(!e.selection_actions().contains(&SelectionAction::Cut));
        e.clear_selection();
        assert!(e.selection_actions().contains(&SelectionAction::Cut));
    }

    #[test]
    fn copying_an_empty_area_tells_so_and_without_a_selection_copies_the_whole_layer() {
        let mut e = editor();
        e.set_selection_mode(SelectionMode::Rectangle);
        stroke(&mut e, &[(100.0, 10.0), (150.0, 50.0)]);
        assert!(!e.copy_selection(false));
        assert_eq!(e.take_notice().as_deref(), Some(NOTHING_SELECTED));
        assert!(e.has_selection() && !e.can_paste());
        e.clear_selection();
        assert!(e.copy_selection(false));
        assert!(e.paste());
        let l = &e.current_drawing().unwrap().layers;
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].pixels.pixel(41, 41), BLACK);
        assert_ne!(l[0].id, l[1].id);
    }

    #[test]
    fn invert_flips_what_is_selected_and_the_soft_edge_fades_it_in_one_step_a_drag() {
        let mut e = editor();
        e.set_selection_mode(SelectionMode::Rectangle);
        stroke(&mut e, &[(0.0, 0.0), (100.0, 100.0)]);
        assert!(e.invert_selection());
        assert_eq!((selected(&e, 50, 50), selected(&e, 150, 50)), (0, 255));
        assert!(e.invert_selection());
        assert!(e.set_soft_edge(20.0));
        assert!(e.set_soft_edge(40.0));
        assert_eq!(e.soft_edge(), Some(40.0));
        let edge = selected(&e, 99, 50);
        assert!(edge > 100 && edge < 160, "{edge}");
        assert!(e.set_soft_edge(500.0));
        assert_eq!(e.soft_edge(), Some(200.0));
        assert!(e.undo());
        assert_eq!(e.soft_edge(), Some(0.0));
    }

    #[test]
    fn the_outline_s_dashes_march_and_stand_out_against_what_is_under_them() {
        let d = dashes(&[Vec2::new(0.0, 0.0), Vec2::new(40.0, 0.0)], 0.0);
        assert_eq!(d.len(), 3);
        assert_eq!((d[0][0].x, d[0][1].x, d[1][0].x), (0.0, 8.0, 16.0));
        let moved = dashes(&[Vec2::new(0.0, 0.0), Vec2::new(40.0, 0.0)], 4.0);
        assert_eq!((moved[0][0].x, moved[0][1].x, moved[1][0].x), (0.0, 4.0, 12.0));
        // a dash running round a corner keeps its points
        let corner = dashes(&[Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(4.0, 10.0)], 0.0);
        assert_eq!(corner[0].len(), 3);
        // over the dark surround: white; over a black square: white; over clear paper: black
        let mut e = editor();
        e.set_selection_mode(SelectionMode::Rectangle);
        assert!(e.stroke_begin(Vec2::new(250.0, 150.0), 1.0));
        e.stroke_to(Vec2::new(290.0, 190.0), 1.0);
        let o = e.selection_overlay(0.0).unwrap();
        assert!(o.dashes.iter().all(|d| d.colour == 0xFFFFFF));
        assert_eq!((o.width, o.alpha, o.close), (2.0, 1.0, None));
        assert_eq!(e.contrast_under(Vec2::new(50.0, 50.0)), 0xFFFFFF);
        assert_eq!(e.contrast_under(Vec2::new(150.0, 50.0)), 0x000000);
        // the light theme's surround is light: black dashes there
        assert_eq!(e.contrast_under(Vec2::new(250.0, 150.0)), 0xFFFFFF);
        e.set_light_theme(true);
        assert_eq!(e.contrast_under(Vec2::new(250.0, 150.0)), 0x000000);
        assert_eq!(e.contrast_under(Vec2::new(50.0, 50.0)), 0xFFFFFF);
    }
}
