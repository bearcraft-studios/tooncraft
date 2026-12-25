//! The path tool. Its top bar has Snapping (shared with the transform tool) and the Path Mode:
//! Freehand, Ellipse, Rectangle or Rounded.
//!
//! In Freehand it works as a pen: a touch puts a corner point after the selected end point of the
//! selected path layer's open run (before it when that is the run's first point), else starts a
//! new run (with Settings' Add Subpaths in Freehand Mode, in the same layer) or a new path layer;
//! dragging on pulls the new point's handles out, mirrored (a second finger keeps the back one
//! where it is). A touch on the selected path's outline puts a point in there instead, the curve
//! keeping its shape; a tap on a run's first point while its last is selected closes it. The shape
//! modes make a new path layer each drag, corner to corner from where the touch went down (a
//! second finger makes it a square or circle); a tap leaves the shape at its own size.
//!
//! On the selected path layer its points show (the others dimmed while some are selected; the one
//! selected shows its handles' knobs): a tap selects a point, a second tap opens its menu (how its
//! handles go, Open or Close Path, Delete), a tap on a knob opens one taking that handle away;
//! points and knobs are dragged, snapped while Snapping is on. Edits to points key them at the
//! frame where they have keys or keyframe mode adds them; putting points in or taking them out
//! never keys, and moves the points' keys along. Each touch is one undo step.

use std::collections::HashSet;

use tooncraft_engine::brush::{LineCap, LineJoin};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::keyframes::{KeyValue, Keyframes};
use tooncraft_engine::project::{DrawingLayer, Id};
use tooncraft_engine::vector::path::{PathPoint, Subpath, cubic};
use tooncraft_engine::vector::path_edit::{renumber, segment, split};
use tooncraft_engine::vector::path_layer::{LEGACY_PATH, PathArt, point_channel};
use tooncraft_engine::vector::presets::{self, Preset};
use tooncraft_engine::vector::{Paint, StrokeAlign, VectorShape};

use super::keys::OpacityKeying;
use super::transform::path_keys::{Joint, joint, pulled, symmetric, turned};
use super::transform::{
    GizmoLine, GizmoPoint, SNAP_DISTANCE, Targets, TransformAction, TransformMenu, TransformMenuItem, guide_x, guide_y,
};
use super::{Editor, Snapshot, Tool};
use crate::editor::Step;
use crate::settings::PathToolPrefs;

/// How the path tool draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum PathMode {
    #[default]
    Freehand,
    Ellipse,
    Rectangle,
    Rounded,
}

impl PathMode {
    pub const ALL: [PathMode; 4] = [PathMode::Freehand, PathMode::Ellipse, PathMode::Rectangle, PathMode::Rounded];

    pub fn label(self) -> &'static str {
        match self {
            PathMode::Freehand => "Freehand",
            PathMode::Ellipse => "Ellipse",
            PathMode::Rectangle => "Rectangle",
            PathMode::Rounded => "Rounded",
        }
    }

    /// Its number in the settings file.
    pub fn raw(self) -> u32 {
        match self {
            PathMode::Freehand => 0,
            PathMode::Ellipse => 1,
            PathMode::Rectangle => 2,
            PathMode::Rounded => 3,
        }
    }

    pub fn from_raw(v: u32) -> PathMode {
        match v {
            1 => PathMode::Ellipse,
            2 => PathMode::Rectangle,
            3 => PathMode::Rounded,
            _ => PathMode::Freehand,
        }
    }

    /// The preset a shape mode draws.
    fn preset(self) -> Option<Preset> {
        match self {
            PathMode::Freehand => None,
            PathMode::Ellipse => Some(Preset::Ellipse),
            PathMode::Rectangle => Some(Preset::Rectangle),
            PathMode::Rounded => Some(Preset::RoundedRect),
        }
    }
}

/// The style new paths take: stroked and filled or not, the stroke's width, alignment, cap and
/// join. Edits of a path layer's style in the Properties panel set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathStyle {
    pub stroked: bool,
    pub filled: bool,
    pub width: f32,
    pub align: StrokeAlign,
    pub cap: LineCap,
    pub join: LineJoin,
}

impl Default for PathStyle {
    fn default() -> PathStyle {
        PathStyle::from_prefs(&PathToolPrefs::default())
    }
}

impl PathStyle {
    /// The style kept in the settings.
    pub fn from_prefs(p: &PathToolPrefs) -> PathStyle {
        PathStyle {
            stroked: p.stroked,
            filled: p.filled,
            width: if p.width.is_finite() { p.width.max(0.0) } else { 40.0 },
            align: [StrokeAlign::Inside, StrokeAlign::Center, StrokeAlign::Outside]
                .get(p.align as usize)
                .copied()
                .unwrap_or_default(),
            cap: [LineCap::Butt, LineCap::Round, LineCap::Square].get(p.cap as usize).copied().unwrap_or(LineCap::Butt),
            join: [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel]
                .get(p.join as usize)
                .copied()
                .unwrap_or(LineJoin::Miter),
        }
    }

    /// The style and the path tool's `mode` as the settings keep them.
    pub fn prefs(&self, mode: PathMode) -> PathToolPrefs {
        PathToolPrefs {
            mode: mode.raw(),
            stroked: self.stroked,
            filled: self.filled,
            width: self.width,
            align: match self.align {
                StrokeAlign::Inside => 0,
                StrokeAlign::Center => 1,
                StrokeAlign::Outside => 2,
            },
            cap: match self.cap {
                LineCap::Butt => 0,
                LineCap::Round => 1,
                LineCap::Square => 2,
            },
            join: match self.join {
                LineJoin::Miter => 0,
                LineJoin::Round => 1,
                LineJoin::Bevel => 2,
            },
        }
    }
}

/// A point or one of its handles' knobs on the gizmo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PointGrab {
    Point(usize, usize),
    /// The knob of point `(s, p)`'s outward handle (else its inward one), and how the two went
    /// together when it was taken.
    Knob {
        s: usize,
        p: usize,
        out: bool,
        joint: Joint,
    },
}

/// What a press of the path tool does.
#[derive(Clone, Debug)]
enum Press {
    /// On the gizmo: a point or knob, tapped or dragged.
    Grab(PointGrab),
    /// Freehand: the point it put at an end of its run, whose handles a drag pulls (it was put
    /// before the run's first point when `backwards`).
    Pen { s: usize, p: usize, backwards: bool },
    /// Nothing follows the press (a point put in on the outline, or none).
    Still,
    /// A shape mode's new layer (by id), the preset it draws and where the press went down in the
    /// space it is placed in, with the map from the screen to that space.
    Shape { id: Id, preset: Preset, start: Vec2, back: Affine },
}

/// A press of the path tool under way.
#[derive(Clone, Debug)]
struct PathPress {
    press: Press,
    /// Where it went down (screen pixels), and whether it has moved off since.
    at: Vec2,
    moved: bool,
    /// The editor before it, the points selected then, and whether it changed anything.
    before: Snapshot,
    selected_before: (Vec<(usize, usize)>, Option<Id>),
    changed: bool,
    /// The points snapping pulls to (screen pixels), taken when it first moves.
    targets: Option<Vec<Vec2>>,
}

/// The menu a second tap on a point (or a tap on a knob, its outward one when true) opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PointMenu {
    s: usize,
    p: usize,
    knob: Option<bool>,
}

/// The path tool's options, the points selected and its press.
#[derive(Clone, Debug, Default)]
pub(crate) struct PathToolState {
    pub mode: PathMode,
    pub style: PathStyle,
    /// Settings › Tools › Path › Add Subpaths in Freehand Mode.
    pub add_subpaths: bool,
    /// The points selected (run, point) on the layer `selected_on`.
    selected: Vec<(usize, usize)>,
    selected_on: Option<Id>,
    press: Option<PathPress>,
    menu: Option<PointMenu>,
    /// A second finger is down: a handle pulled leaves the other alone, a shape keeps square.
    pub alone: bool,
    /// Snapping's guides while a press snaps (screen pixels).
    guides: Vec<(Vec2, Vec2)>,
}

/// What the path tool shows over the selected path layer, in interface units (the selection tool
/// and the transform tool show its points too, none of them touchable there).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PointGizmo {
    /// Each point, whether it shows at full strength (else dimmed), and its size as a share of a
    /// point's full size.
    pub points: Vec<GizmoPoint>,
    pub full: Vec<bool>,
    pub sizes: Vec<f32>,
    /// The one point selected alone, and the knobs at its handles' ends (each joined to it).
    pub selected: Option<GizmoPoint>,
    pub knobs: Vec<GizmoPoint>,
    /// Snapping's guides.
    pub guides: Vec<GizmoLine>,
}

/// A point's or knob's square (touched this plus the padding round it), interface units.
const POINT_BOX: f32 = 16.0;
/// The selection tool's unselected points' size, and the transform tool's selected points' (shares
/// of a point's full size).
pub const SELECTION_POINT: f32 = 0.4;
pub const TRANSFORM_POINT: f32 = 0.6;
const POINT_PADDING: f32 = 12.0;
/// A touch this near the selected path's outline puts a point in (interface units), looking
/// along each piece this often.
const OUTLINE_REACH: f32 = 14.0;
/// A new point's handles come out once the drag is this far from it (interface units).
const PULL_FROM: f32 = 10.0;
/// A press moving this far (interface units) is a drag, not a tap.
const TAP_SLOP: f32 = 10.0;
/// Handles made for a point without any: this share of the way between its neighbours; a lone
/// point's reach.
const AUTO_REACH: f32 = 0.25;
const LONE_REACH: Vec2 = Vec2::new(100.0, 0.0);
/// Asymmetric leaves the outward handle this much longer than the inward one; Disconnected turns
/// it this far (radians).
const ASYMMETRIC_STRETCH: f32 = 1.03;
const DISCONNECTED_TURN: f32 = 10.0 * std::f32::consts::PI / 180.0;
/// The menus' widths.
const POINT_MENU_WIDTH: f32 = 220.0;
const KNOB_MENU_WIDTH: f32 = 180.0;

/// A point's handles as offsets from it (none: nothing).
fn offsets(p: &PathPoint) -> (Vec2, Vec2) {
    let rel = |h: Option<Vec2>| h.map_or(Vec2::ZERO, |h| h - p.at);
    (rel(p.inward), rel(p.outward))
}

/// A point at `at` with handles at offsets `inward` and `outward` (none where nothing).
fn point_with(at: Vec2, inward: Vec2, outward: Vec2) -> PathPoint {
    let handle = |d: Vec2| (d != Vec2::ZERO).then_some(at + d);
    PathPoint { at, inward: handle(inward), outward: handle(outward) }
}

/// Handles for point `p` of `sub` that has none: along the line from the point before it to the
/// one after (a closed run going round; an open one's ends from or to itself), a quarter of that
/// each way; a lone point's reach across.
fn auto_handles(sub: &Subpath, p: usize) -> (Vec2, Vec2) {
    let n = sub.points.len();
    let at = |i: usize| sub.points.get(i).map(|q| q.at);
    let here = at(p).unwrap_or(Vec2::ZERO);
    let prev = if p > 0 {
        at(p - 1)
    } else if sub.closed && n > 1 {
        at(n - 1)
    } else {
        None
    };
    let next = if p + 1 < n {
        at(p + 1)
    } else if sub.closed && n > 1 {
        at(0)
    } else {
        None
    };
    let d = match (prev, next) {
        (Some(a), Some(b)) => b - a,
        (None, Some(b)) => b - here,
        (Some(a), None) => here - a,
        (None, None) => LONE_REACH,
    };
    (d * -AUTO_REACH, d * AUTO_REACH)
}

/// Sets point `(s, p)` of path layer `l` to `point`: keyed at the frame where its channel has keys
/// or keyframe mode adds them (not on a layer holding an older file's whole-path keys), else its
/// own value. Whether it changed.
fn set_point(keying: &OpacityKeying, l: &mut DrawingLayer, s: usize, p: usize, point: PathPoint) -> bool {
    set_points(keying, l, &[(s, p, point)])
}

/// Sets several points of path layer `l` at once, each as [`set_point`] does, drawing the layer
/// again once. Whether any changed.
pub(in crate::editor) fn set_points(
    keying: &OpacityKeying,
    l: &mut DrawingLayer,
    points: &[(usize, usize, PathPoint)],
) -> bool {
    let Some(art) = l.path.as_mut() else { return false };
    let before = (art.clone(), l.keyframes.clone());
    let finite = |p: &PathPoint| {
        p.at.is_finite() && p.inward.is_none_or(Vec2::is_finite) && p.outward.is_none_or(Vec2::is_finite)
    };
    let points: Vec<&(usize, usize, PathPoint)> = points.iter().filter(|(.., p)| finite(p)).collect();
    // (all at once: a selection dragged may hold thousands of points)
    let channels: Vec<String> = points.iter().map(|(s, p, _)| point_channel(*s, *p)).collect();
    let legacy = l.keyframes.channel(LEGACY_PATH).is_some();
    let had: HashSet<&str> = l.keyframes.channels_of(&channels).into_iter().map(|c| c.id.as_str()).collect();
    let keyed: Vec<bool> = channels.iter().map(|c| !legacy && (keying.adds() || had.contains(c.as_str()))).collect();
    let mut new: Vec<(&str, KeyValue)> = Vec::new();
    for (((s, p, point), channel), keyed) in points.into_iter().zip(&channels).zip(keyed) {
        if keyed {
            let (inward, outward) = offsets(point);
            new.push((channel.as_str(), KeyValue::Point { at: point.at, inward, outward }));
        } else if let Some(q) = art.shape.subpaths.get_mut(*s).and_then(|sub| sub.points.get_mut(*p)) {
            *q = *point;
        }
    }
    let mut own = Vec::new();
    if keying.first_key() {
        let ids: Vec<&str> = new.iter().map(|(c, _)| *c).collect();
        own = art.values_at(&Keyframes::default(), &ids, 0);
    }
    let mut own = own.into_iter();
    keying.key_all_at(&mut l.keyframes, new.into_iter().map(|(c, v)| (c, v, own.next().flatten())));
    let changed = l.path.as_ref().is_some_and(|a| *a != before.0) || l.keyframes != before.1;
    if changed {
        l.redraw();
    }
    changed
}

impl Editor {
    // ---- options ----

    pub fn path_mode(&self) -> PathMode {
        self.pt.mode
    }

    pub fn set_path_mode(&mut self, mode: PathMode) {
        if self.pt.mode != mode {
            self.pt.mode = mode;
            self.settings_changed = true;
            self.changed();
        }
    }

    pub(crate) fn path_style(&self) -> PathStyle {
        self.pt.style
    }

    pub(crate) fn set_path_style(&mut self, style: PathStyle) {
        if self.pt.style != style {
            self.pt.style = style;
            self.settings_changed = true;
        }
    }

    /// Settings › Tools › Path › Add Subpaths in Freehand Mode.
    pub fn set_add_subpaths(&mut self, on: bool) {
        self.pt.add_subpaths = on;
    }

    /// The path tool picked again: a point selected alone is let go.
    pub(super) fn path_tool_picked(&mut self) {
        if self.pt.selected.len() == 1 {
            self.pt.selected.clear();
        }
        self.pt.menu = None;
    }

    // ---- the layer and its points ----

    /// The selected drawing layer's index when it is a path layer the path tool can edit (it and
    /// its row shown and unlocked).
    pub(in crate::editor) fn editable_path(&self) -> Option<usize> {
        let row = self.clip()?.layers.get(self.layer)?;
        let i = self.selected_drawing_layer();
        let l = self.current_drawing()?.layers.get(i)?;
        (l.is_path() && l.visible && !l.locked && row.visible && !row.locked).then_some(i)
    }

    /// The points selected on path layer `i` (none when they were selected on another layer).
    pub(super) fn selected_on(&self, i: usize) -> &[(usize, usize)] {
        let id = self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.id);
        if id.is_some() && self.pt.selected_on == id { &self.pt.selected } else { &[] }
    }

    /// The one point selected on layer `i`, when one alone is.
    fn single_on(&self, i: usize) -> Option<(usize, usize)> {
        match self.selected_on(i) {
            [one] => Some(*one),
            _ => None,
        }
    }

    pub(in crate::editor) fn select_points(&mut self, i: usize, points: Vec<(usize, usize)>) {
        self.pt.selected_on = self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.id);
        self.pt.selected = points;
    }

    /// Lets the selected points go (another layer selected, the selection let go).
    pub(in crate::editor) fn let_points_go(&mut self) {
        if !self.pt.selected.is_empty() {
            self.pt.selected.clear();
            self.changed();
        }
    }

    /// The selected layer's selected points, as the project file keeps them.
    pub(in crate::editor) fn kept_points(&self) -> Vec<(usize, usize)> {
        let mut points = self.selected_on(self.selected_drawing_layer()).to_vec();
        points.sort_unstable();
        points
    }

    /// The selected points the project file kept, on the selected layer when it is a path layer
    /// (those it hasn't left out).
    pub(in crate::editor) fn take_kept_points(&mut self, points: &[(usize, usize)]) {
        self.pt.selected.clear();
        self.pt.selected_on = None;
        let i = self.selected_drawing_layer();
        let Some(runs) = self
            .current_drawing()
            .and_then(|d| d.layers.get(i))
            .and_then(|l| l.path.as_ref())
            .map(|a| a.shape.subpaths.clone())
        else {
            return;
        };
        let there: Vec<(usize, usize)> =
            points.iter().copied().filter(|(s, p)| runs.get(*s).is_some_and(|r| *p < r.points.len())).collect();
        if !there.is_empty() {
            self.select_points(i, there);
        }
    }

    /// Path layer `i`'s runs as they show at the current frame (before rounding and trimming), and
    /// the maps from its space to the screen (pixels) and back.
    fn path_on_screen(&self, i: usize) -> Option<(Vec<Subpath>, Affine, Affine)> {
        let l = self.current_drawing()?.layers.get(i)?;
        let art = l.path.as_ref()?;
        let local = self.local_frame().unwrap_or(0);
        let (shape, ..) = art.keyed_at(&l.keyframes, local);
        let to = self.drawing_layer_world(i)?.then(self.view.to_screen());
        let back = to.inverse()?;
        Some((shape.subpaths, to, back))
    }

    /// The point `(s, p)` of path layer `i` as it shows now.
    fn shown_point(&self, i: usize, s: usize, p: usize) -> Option<PathPoint> {
        let (subs, ..) = self.path_on_screen(i)?;
        subs.get(s)?.points.get(p).copied()
    }

    /// What shows of the selected path layer's points: the path tool's (every point, the others
    /// dimmed once one is selected; the one selected alone with its handles; snapping's guides); the
    /// selection tool's (the selected points full size, the others smaller and dimmed); the
    /// transform tool's while it edits the selected points (those alone, smaller).
    pub fn path_gizmo(&self) -> Option<PointGizmo> {
        // (the gradient tool standing in shows only its own handles)
        if self.playing() || self.gradient_tool_on() {
            return None;
        }
        let editing = match self.tool {
            Tool::Path => true,
            Tool::Selection => false,
            Tool::Pointer if self.transforms_points() => false,
            _ => return None,
        };
        let transform = self.tool == Tool::Pointer;
        let i = self.editable_path()?;
        let (subs, to, _) = self.path_on_screen(i)?;
        let density = self.viewport.density.max(1e-3);
        let pt = |p: Vec2| GizmoPoint { x: p.x / density, y: p.y / density };
        let selected: HashSet<(usize, usize)> = self.selected_on(i).iter().copied().collect();
        let mut points = Vec::new();
        let mut full = Vec::new();
        let mut sizes = Vec::new();
        for (s, sub) in subs.iter().enumerate() {
            for (p, q) in sub.points.iter().enumerate() {
                let picked = selected.contains(&(s, p));
                let (shown, strong, size) = match (editing, transform) {
                    (true, _) => (true, selected.is_empty() || picked, 1.0),
                    (false, false) => (true, picked, if picked { 1.0 } else { SELECTION_POINT }),
                    (false, true) => (picked, true, TRANSFORM_POINT),
                };
                if shown {
                    points.push(pt(to.apply(q.at)));
                    full.push(strong);
                    sizes.push(size);
                }
            }
        }
        if !editing {
            return Some(PointGizmo { points, full, sizes, selected: None, knobs: Vec::new(), guides: Vec::new() });
        }
        let single = self.single_on(i).and_then(|(s, p)| subs.get(s)?.points.get(p).copied());
        let knobs = single
            .map(|q| [q.inward, q.outward].into_iter().flatten().map(|h| pt(to.apply(h))).collect())
            .unwrap_or_default();
        let guides = self
            .pt
            .guides
            .iter()
            .map(|(a, b)| GizmoLine { x0: a.x / density, y0: a.y / density, x1: b.x / density, y1: b.y / density })
            .collect();
        Some(PointGizmo { points, full, sizes, selected: single.map(|q| pt(to.apply(q.at))), knobs, guides })
    }

    /// The point or knob a press at screen point `at` takes on path layer `i`: the nearest whose
    /// touch square holds it.
    fn point_grab(&self, i: usize, at: Vec2) -> Option<PointGrab> {
        let (subs, to, _) = self.path_on_screen(i)?;
        let reach = (POINT_BOX / 2.0 + POINT_PADDING) * self.reach_density();
        let mut best: Option<(f32, PointGrab)> = None;
        let mut consider = |p: Vec2, g: PointGrab| {
            if (at.x - p.x).abs() <= reach && (at.y - p.y).abs() <= reach {
                let d = at.distance(p);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, g));
                }
            }
        };
        for (s, sub) in subs.iter().enumerate() {
            for (p, q) in sub.points.iter().enumerate() {
                consider(to.apply(q.at), PointGrab::Point(s, p));
            }
        }
        if let Some((s, p)) = self.single_on(i)
            && let Some(q) = subs.get(s).and_then(|sub| sub.points.get(p))
        {
            let (inward, outward) = offsets(q);
            let j = joint(inward, outward);
            for (out, h) in [(false, q.inward), (true, q.outward)] {
                if let Some(h) = h {
                    consider(to.apply(h), PointGrab::Knob { s, p, out, joint: j });
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Where on the selected path layer `i`'s outline a touch at screen point `at` lands: the run,
    /// the piece and where along it, the first place looked at within reach.
    fn outline_hit(&self, i: usize, at: Vec2) -> Option<(usize, usize, f32)> {
        let (subs, to, _) = self.path_on_screen(i)?;
        let l = self.current_drawing()?.layers.get(i)?;
        let corners = &l.path.as_ref()?.corners;
        let reach = OUTLINE_REACH * self.reach_density();
        let scale = to.scale_factor();
        for (s, sub) in subs.iter().enumerate() {
            let n = sub.points.len();
            let pieces = if sub.closed { n } else { n.saturating_sub(1) };
            for k in 0..pieces {
                let Some([a, b, c, d]) = segment(sub, k).map(|q| q.map(|p| to.apply(p))) else { continue };
                // the piece's length on the screen, about
                let chord = a.distance(d);
                let polygon = a.distance(b) + b.distance(c) + c.distance(d);
                let len = (2.0 * chord + polygon) / 3.0;
                if len <= 0.0 {
                    continue;
                }
                // not where a corner's rounding takes the piece's ends
                let r0 = corners.get(&(s, k)).copied().unwrap_or(0.0) * scale;
                let r1 = corners.get(&(s, (k + 1) % n.max(1))).copied().unwrap_or(0.0) * scale;
                let step = (reach / len).clamp(0.01, 1.0);
                let (from, until) = ((r0 / len).max(0.01), (1.0 - r1 / len).min(0.99));
                let mut t = from;
                while t <= until {
                    if cubic(a, b, c, d, t).distance(at) <= reach {
                        return Some((s, k, t));
                    }
                    t += step;
                }
            }
        }
        None
    }

    // ---- the press ----

    /// Whether a press of the path tool is under way, and whether it has moved off.
    pub(super) fn path_pressing(&self) -> bool {
        self.pt.press.is_some()
    }

    pub(crate) fn path_dragging(&self) -> bool {
        self.pt.press.as_ref().is_some_and(|p| p.moved)
    }

    /// The path tool goes down at screen point `at`.
    pub(super) fn path_begin(&mut self, at: Vec2) -> bool {
        self.pt.menu = None;
        self.pt.guides.clear();
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        if row.locked || !row.holds_drawings() || self.playing() {
            return false;
        }
        let i = self.selected_drawing_layer();
        if self.current_drawing().and_then(|d| d.layers.get(i)).is_some_and(|l| l.locked) {
            return false;
        }
        let before = self.snapshot();
        let selected_before = (self.pt.selected.clone(), self.pt.selected_on);
        let editable = self.editable_path();
        let grab = editable.and_then(|i| self.point_grab(i, at));
        let press = match (grab, self.pt.mode.preset()) {
            (Some(g), _) => Some((Press::Grab(g), false)),
            (None, None) => self.pen_down(at, editable),
            (None, Some(preset)) => self.shape_down(at, preset),
        };
        let Some((press, changed)) = press else {
            self.project = before.project;
            return false;
        };
        self.pt.press = Some(PathPress { press, at, moved: false, before, selected_before, changed, targets: None });
        self.changed();
        true
    }

    /// Freehand's touch: a point put in on the outline, or at an end of a run (see the module's
    /// note). The press it makes, and whether it changed anything.
    fn pen_down(&mut self, at: Vec2, editable: Option<usize>) -> Option<(Press, bool)> {
        // on the selected path's outline: a point put in there, the curve kept
        if let Some(i) = editable
            && let Some((s, k, t)) = self.outline_hit(i, at)
        {
            let changed = self.edit_layer(i, |l| {
                let Some(art) = l.path.as_mut() else { return false };
                let Some(sub) = art.shape.subpaths.get(s).and_then(|sub| split(sub, k, t)) else { return false };
                if let Some(slot) = art.shape.subpaths.get_mut(s) {
                    *slot = sub;
                }
                renumber(art, &mut l.keyframes, |rs, p| Some(if rs == s && p > k { (rs, p + 1) } else { (rs, p) }));
                l.redraw();
                true
            });
            if changed {
                self.select_points(i, vec![(s, k + 1)]);
            }
            return Some((Press::Still, changed));
        }
        // which layer takes the point: the selected path's open run with an end selected, a new
        // run there (with Add Subpaths), or a new path layer
        let single = editable.and_then(|i| self.single_on(i));
        let open_end = editable.zip(single).and_then(|(i, (s, _))| {
            let sub = self.current_drawing()?.layers.get(i)?.path.as_ref()?.shape.subpaths.get(s)?;
            (!sub.closed).then_some(i)
        });
        let i = match (open_end, editable) {
            (Some(i), _) => i,
            (None, Some(i)) if self.pt.add_subpaths => i,
            _ => {
                let art = self.new_path_art(false);
                let i = self.place_tool_path(art)?;
                self.select_points(i, Vec::new());
                i
            }
        };
        let (_, _, back) = self.path_on_screen(i)?;
        let q = back.apply(at);
        let single = self.single_on(i);
        let mut press = None;
        let mut picked = Vec::new();
        let changed = self.edit_layer(i, |l| {
            let Some(art) = l.path.as_mut() else { return false };
            let subs = &mut art.shape.subpaths;
            let target = single.filter(|(s, _)| subs.get(*s).is_some_and(|sub| !sub.closed && !sub.points.is_empty()));
            let (s, p) = match target {
                Some(sp) => sp,
                None => {
                    subs.push(Subpath { points: Vec::new(), closed: false });
                    (subs.len() - 1, 0)
                }
            };
            let Some(sub) = subs.get_mut(s) else { return false };
            let n = sub.points.len();
            if n == 0 || p + 1 == n {
                sub.points.push(PathPoint::corner(q.x, q.y));
                picked = vec![(s, n)];
                press = Some(Press::Pen { s, p: n, backwards: false });
            } else if p == 0 {
                sub.points.insert(0, PathPoint::corner(q.x, q.y));
                renumber(art, &mut l.keyframes, |rs, rp| Some(if rs == s { (rs, rp + 1) } else { (rs, rp) }));
                picked = vec![(s, 0)];
                press = Some(Press::Pen { s, p: 0, backwards: true });
            } else {
                // a middle point selected: it is let go, nothing put
                return false;
            }
            l.redraw();
            true
        });
        self.select_points(i, picked);
        Some((press.unwrap_or(Press::Still), changed))
    }

    /// A shape mode's touch: a new path layer holding the shape at its own size, its top left
    /// where the touch went down.
    fn shape_down(&mut self, at: Vec2, preset: Preset) -> Option<(Press, bool)> {
        let art = self.new_path_art(true);
        let i = self.place_tool_path(art)?;
        let back = self.drawing_layer_world(i)?.then(self.view.to_screen()).inverse()?;
        let start = back.apply(at);
        let (sub, corners) = preset.path();
        let id = self.edit_layer_id(i, |l| {
            l.transform.position = start;
            if let Some(art) = l.path.as_mut() {
                art.shape.subpaths = vec![sub];
                art.corners = corners;
            }
            l.redraw();
        })?;
        self.select_points(i, Vec::new());
        Some((Press::Shape { id, preset, start, back }, true))
    }

    /// A new path's own content as the tool's style and the colours make it: a freehand path
    /// stroked in the colour (filled in the second one too when both, or filled in the colour
    /// alone), a shape filled in the colour and unstroked.
    fn new_path_art(&self, shape: bool) -> PathArt {
        let s = self.pt.style;
        let paint = |c: Rgba| Paint::Colour(c);
        let (stroke, fill) = match (shape, s.stroked, s.filled) {
            (true, ..) => (Paint::None, paint(self.colour)),
            (false, true, true) => (paint(self.colour), paint(self.secondary)),
            (false, false, true) => (Paint::None, paint(self.colour)),
            (false, ..) => (paint(self.colour), Paint::None),
        };
        let align = if s.stroked && s.filled { s.align } else { StrokeAlign::Center };
        PathArt {
            shape: VectorShape {
                subpaths: Vec::new(),
                fill,
                stroke,
                stroke_width: s.width,
                join: s.join,
                cap: s.cap,
                align,
                ..VectorShape::default()
            },
            ..PathArt::default()
        }
    }

    /// Runs `f` on layer `i` of the current drawing; whether it changed it.
    pub(in crate::editor) fn edit_layer(&mut self, i: usize, f: impl FnOnce(&mut DrawingLayer) -> bool) -> bool {
        self.current_drawing_mut().and_then(|d| d.layers.get_mut(i)).is_some_and(f)
    }

    /// Runs `f` on layer `i` of the current drawing; its id.
    fn edit_layer_id(&mut self, i: usize, f: impl FnOnce(&mut DrawingLayer)) -> Option<Id> {
        let l = self.current_drawing_mut()?.layers.get_mut(i)?;
        f(l);
        Some(l.id)
    }

    /// Screen point `at` pulled by snapping (while it is on) to the press's points, the other
    /// layers and the canvas; the guides it lines up with kept for the gizmo.
    fn path_snapped(&mut self, at: Vec2) -> Vec2 {
        self.pt.guides.clear();
        if !self.xf.snapping {
            return at;
        }
        let density = self.viewport.density.max(1e-3);
        let reach = SNAP_DISTANCE * density;
        let mut t = self.snap_targets_beside();
        let points = self.pt.press.as_ref().and_then(|p| p.targets.clone()).unwrap_or_default();
        for p in &points {
            t.xs.push((p.x, p.y, p.y));
            t.ys.push((p.y, p.x, p.x));
        }
        let mut q = at;
        if let Some((d, target, _)) = Targets::nearest(&t.xs, &[q.x], reach) {
            q.x += d;
            self.pt.guides.push(guide_x(q.x, target, (q.y, q.y)));
        }
        if let Some((d, target, _)) = Targets::nearest(&t.ys, &[q.y], reach) {
            q.y += d;
            self.pt.guides.push(guide_y(q.y, target, (q.x, q.x)));
        }
        q
    }

    /// The press goes on to screen point `at`.
    pub(super) fn path_to(&mut self, at: Vec2) {
        let Some(press) = self.pt.press.as_mut() else { return };
        let density = self.viewport.density.max(1e-3);
        if !press.moved {
            if press.at.distance(at) <= TAP_SLOP * density {
                return;
            }
            press.moved = true;
        }
        let kind = press.press.clone();
        let Some(i) = self.editable_path().or_else(|| match kind {
            Press::Shape { .. } => Some(self.selected_drawing_layer()),
            _ => None,
        }) else {
            return;
        };
        // what snapping pulls to: the path's points on the screen as the press found them
        if self.pt.press.as_ref().is_some_and(|p| p.targets.is_none()) {
            let points = self
                .path_on_screen(i)
                .map(|(subs, to, _)| subs.iter().flat_map(|s| s.points.iter().map(|q| to.apply(q.at))).collect())
                .unwrap_or_default();
            if let Some(p) = self.pt.press.as_mut() {
                p.targets = Some(points);
            }
        }
        let keying = self.opacity_keying();
        let alone = self.pt.alone;
        let changed = match kind {
            Press::Grab(PointGrab::Point(s, p)) => {
                let q = self.path_snapped(at);
                let Some((_, _, back)) = self.path_on_screen(i) else { return };
                let Some(was) = self.shown_point(i, s, p) else { return };
                let (inward, outward) = offsets(&was);
                let to = back.apply(q);
                self.edit_layer(i, |l| set_point(&keying, l, s, p, point_with(to, inward, outward)))
            }
            Press::Grab(PointGrab::Knob { s, p, out, joint }) => {
                let q = self.path_snapped(at);
                let Some((_, _, back)) = self.path_on_screen(i) else { return };
                let Some(was) = self.shown_point(i, s, p) else { return };
                let (inward, outward) = offsets(&was);
                let joint = if alone { Joint::Apart } else { joint };
                let (inward, outward) = pulled(back.apply(q), was.at, inward, outward, out, joint);
                self.edit_layer(i, |l| set_point(&keying, l, s, p, point_with(was.at, inward, outward)))
            }
            Press::Pen { s, p, backwards } => {
                let q = self.path_snapped(at);
                let Some((_, to, back)) = self.path_on_screen(i) else { return };
                let Some(was) = self.shown_point(i, s, p) else { return };
                let (inward, outward) = offsets(&was);
                let ahead = if backwards { inward } else { outward };
                if ahead == Vec2::ZERO && to.apply(was.at).distance(at) <= PULL_FROM * density {
                    return;
                }
                let d = back.apply(q) - was.at;
                let (inward, outward) = match (backwards, alone) {
                    (false, false) => (d * -1.0, d),
                    (false, true) => (inward, d),
                    (true, false) => (d, d * -1.0),
                    (true, true) => (d, outward),
                };
                self.edit_layer(i, |l| set_point(&keying, l, s, p, point_with(was.at, inward, outward)))
            }
            Press::Shape { id, preset, start, back } => {
                let q = self.path_snapped(at);
                let d = back.apply(q) - start;
                if d.x == 0.0 || d.y == 0.0 {
                    return;
                }
                let k = if alone {
                    let u = d.length() / (2f32.sqrt() * presets::BOX);
                    Vec2::new(u.copysign(d.x), u.copysign(d.y))
                } else {
                    Vec2::new(d.x / presets::BOX, d.y / presets::BOX)
                };
                let (sub, corners) = preset.scaled(k);
                self.current_drawing_mut().and_then(|dr| dr.layers.iter_mut().find(|l| l.id == id)).is_some_and(|l| {
                    if let Some(art) = l.path.as_mut() {
                        art.shape.subpaths = vec![sub];
                        art.corners = corners;
                    }
                    l.redraw();
                    true
                })
            }
            Press::Still => false,
        };
        if let Some(p) = self.pt.press.as_mut() {
            p.changed |= changed;
        }
        self.changed();
    }

    /// The press ends: a tap on a point selects it (on the selected one, opens its menu; on a run's
    /// first point while its last is selected, closes the run), on a knob opens its menu; anything
    /// it changed becomes one undo step, the layer's pivot following its content.
    pub(super) fn path_end(&mut self) {
        self.pt.alone = false;
        self.pt.guides.clear();
        let Some(press) = self.pt.press.take() else { return };
        let mut changed = press.changed;
        if let (Press::Grab(grab), false) = (&press.press, press.moved)
            && let Some(i) = self.editable_path()
        {
            let single = match &press.selected_before {
                (sel, on) if *on == self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.id) => match sel[..]
                {
                    [one] => Some(one),
                    _ => None,
                },
                _ => None,
            };
            match *grab {
                PointGrab::Point(s, p) => {
                    let closes = p == 0
                        && single.is_some_and(|(ss, sp)| {
                            ss == s
                                && self
                                    .current_drawing()
                                    .and_then(|d| d.layers.get(i)?.path.as_ref()?.shape.subpaths.get(s))
                                    .is_some_and(|sub| {
                                        !sub.closed && sub.points.len() >= 2 && sp + 1 == sub.points.len()
                                    })
                        });
                    self.select_points(i, vec![(s, p)]);
                    if closes {
                        changed |= self.edit_layer(i, |l| close_run(l, s, true));
                    } else if single == Some((s, p)) {
                        self.pt.menu = Some(PointMenu { s, p, knob: None });
                    }
                }
                PointGrab::Knob { s, p, out, .. } => self.pt.menu = Some(PointMenu { s, p, knob: Some(out) }),
            }
        }
        if let Press::Shape { .. } = press.press {
            self.pt.selected.clear();
        }
        if changed {
            let i = self.selected_drawing_layer();
            self.edit_layer(i, |l| l.settle_pivot());
            self.settle_groups();
            self.tidy_secondary();
            self.record_step(Step::PathEdit, press.before);
            self.forget_symbol_pictures();
            self.merging = None;
        }
        self.changed();
    }

    /// The press is called off: everything goes back to how it was before it.
    pub(super) fn path_cancel(&mut self) {
        self.pt.alone = false;
        self.pt.guides.clear();
        if let Some(press) = self.pt.press.take() {
            if press.changed {
                self.restore(press.before);
            }
            (self.pt.selected, self.pt.selected_on) = press.selected_before;
            self.changed();
        }
    }

    // ---- the menus ----

    /// The menu a point or knob opened, pointing at it.
    pub(super) fn point_menu(&self) -> Option<TransformMenu> {
        let m = self.pt.menu?;
        if self.tool != Tool::Path {
            return None;
        }
        let i = self.editable_path()?;
        let (subs, to, _) = self.path_on_screen(i)?;
        let sub = subs.get(m.s)?;
        let q = sub.points.get(m.p)?;
        let density = self.viewport.density.max(1e-3);
        let item = |action, label: &str| TransformMenuItem { action, label: label.to_owned() };
        let (at, width, groups) = match m.knob {
            Some(out) => {
                let h = if out { q.outward } else { q.inward }?;
                (to.apply(h), KNOB_MENU_WIDTH, vec![vec![item(TransformAction::KnobDelete, "Delete")]])
            }
            None => {
                let mut groups = vec![vec![
                    item(TransformAction::PathCorner, "Corner"),
                    item(TransformAction::PathSymmetric, "Symmetric"),
                    item(TransformAction::PathAsymmetric, "Asymmetric"),
                    item(TransformAction::PathDisconnected, "Disconnected"),
                ]];
                if sub.closed {
                    groups.push(vec![item(TransformAction::PathOpen, "Open Path")]);
                } else if m.p == 0 || m.p + 1 == sub.points.len() {
                    groups.push(vec![item(TransformAction::PathClose, "Close Path")]);
                }
                groups.push(vec![item(TransformAction::PathDelete, "Delete")]);
                (to.apply(q.at), POINT_MENU_WIDTH, groups)
            }
        };
        Some(TransformMenu { x: at.x / density, y: at.y / density, width, groups })
    }

    /// Closes the point's menu; whether one was open.
    pub(super) fn close_point_menu(&mut self) -> bool {
        self.pt.menu.take().is_some()
    }

    /// Does what the point menu's `action` says: one undo step.
    pub(super) fn point_action(&mut self, action: TransformAction) -> bool {
        let Some(m) = self.pt.menu.take() else { return false };
        let Some(i) = self.editable_path() else { return false };
        let Some((subs, ..)) = self.path_on_screen(i) else { return false };
        let Some(sub) = subs.get(m.s) else { return false };
        let Some(q) = sub.points.get(m.p).copied() else { return false };
        let (inward, outward) = offsets(&q);
        let auto = || auto_handles(sub, m.p);
        let handles = match action {
            TransformAction::PathCorner => (Vec2::ZERO, Vec2::ZERO),
            TransformAction::PathSymmetric => symmetric(inward, outward, auto),
            TransformAction::PathAsymmetric => {
                let (si, _) = symmetric(inward, outward, auto);
                (si, si * -ASYMMETRIC_STRETCH)
            }
            TransformAction::PathDisconnected => {
                let (si, so) = symmetric(inward, outward, auto);
                (si, turned(so, DISCONNECTED_TURN))
            }
            TransformAction::KnobDelete => match m.knob {
                Some(true) => (inward, Vec2::ZERO),
                Some(false) => (Vec2::ZERO, outward),
                None => return false,
            },
            TransformAction::PathOpen => {
                return self.step(Step::PathEdit, |e| e.edit_layer(i, |l| open_run_at(l, m.s, m.p)))
                    && self.reselect(i, m.s, 0);
            }
            TransformAction::PathClose => {
                return self.step(Step::PathEdit, |e| e.edit_layer(i, |l| close_run(l, m.s, true)));
            }
            TransformAction::PathDelete => return self.delete_point(i, m.s, m.p),
            _ => return false,
        };
        let keying = self.opacity_keying();
        self.step(Step::PathEdit, |e| {
            e.edit_layer(i, |l| set_point(&keying, l, m.s, m.p, point_with(q.at, handles.0, handles.1)))
        })
    }

    /// Selects point `(s, p)` of layer `i` alone; true.
    fn reselect(&mut self, i: usize, s: usize, p: usize) -> bool {
        self.select_points(i, vec![(s, p)]);
        true
    }

    /// Takes point `(s, p)` of path layer `i` away (its keys too, the later points' moving down):
    /// a closed run left with fewer than two points opens, an empty run goes. One undo step.
    fn delete_point(&mut self, i: usize, s: usize, p: usize) -> bool {
        let done = self.step(Step::PointDeleted, |e| {
            e.edit_layer(i, |l| {
                let Some(art) = l.path.as_mut() else { return false };
                let Some(sub) = art.shape.subpaths.get_mut(s) else { return false };
                if p >= sub.points.len() {
                    return false;
                }
                sub.points.remove(p);
                if sub.points.len() < 2 {
                    sub.closed = false;
                }
                let emptied = sub.points.is_empty();
                if emptied {
                    art.shape.subpaths.remove(s);
                }
                renumber(art, &mut l.keyframes, |rs, rp| match (rs.cmp(&s), rp.cmp(&p)) {
                    (std::cmp::Ordering::Equal, std::cmp::Ordering::Equal) => None,
                    (std::cmp::Ordering::Equal, std::cmp::Ordering::Greater) => Some((rs, rp - 1)),
                    (std::cmp::Ordering::Greater, _) if emptied => Some((rs - 1, rp)),
                    _ => Some((rs, rp)),
                });
                l.redraw();
                true
            })
        });
        if done {
            let kept: Vec<(usize, usize)> = self
                .selected_on(i)
                .iter()
                .filter(|sp| **sp != (s, p))
                .map(|&(rs, rp)| if rs == s && rp > p { (rs, rp - 1) } else { (rs, rp) })
                .collect();
            self.select_points(i, kept);
        }
        done
    }
}

/// Closes (or opens) run `s` of path layer `l` as it is; whether it changed.
fn close_run(l: &mut DrawingLayer, s: usize, closed: bool) -> bool {
    let Some(sub) = l.path.as_mut().and_then(|a| a.shape.subpaths.get_mut(s)) else { return false };
    if sub.closed == closed {
        return false;
    }
    sub.closed = closed;
    l.redraw();
    true
}

/// Opens closed run `s` of path layer `l` at point `p`: the piece into `p` goes, `p` coming first
/// and the point before it last (their keys and radii moving along). Whether it changed.
fn open_run_at(l: &mut DrawingLayer, s: usize, p: usize) -> bool {
    let Some(art) = l.path.as_mut() else { return false };
    let Some(sub) = art.shape.subpaths.get_mut(s) else { return false };
    let n = sub.points.len();
    if !sub.closed || p >= n {
        return false;
    }
    sub.points.rotate_left(p);
    sub.closed = false;
    renumber(art, &mut l.keyframes, |rs, rp| Some(if rs == s { (rs, (rp + n - p) % n) } else { (rs, rp) }));
    l.redraw();
    true
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::colour::Rgba;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::keyframes::KeyValue;
    use tooncraft_engine::project::Project;
    use tooncraft_engine::vector::Paint;
    use tooncraft_engine::vector::path::{Subpath, cubic};
    use tooncraft_engine::vector::path_edit::segment;
    use tooncraft_engine::vector::path_layer::point_channel;

    use super::PathMode;
    use crate::editor::{Editor, Tool, TransformAction, Viewport};

    /// The path tool in hand over a 400 × 300 canvas shown at its own size, its top left at
    /// (50, 50) on the screen.
    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 400, 300, 24));
        e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
        e.pick_tool(Tool::Path);
        e
    }

    /// A press at canvas points `pts` (the first down, the last up).
    fn press(e: &mut Editor, pts: &[(f32, f32)]) {
        let screen = |&(x, y): &(f32, f32)| Vec2::new(x + 50.0, y + 50.0);
        let Some(first) = pts.first() else { return };
        assert!(e.stroke_begin(screen(first), 1.0));
        for p in pts.iter().skip(1) {
            e.stroke_to(screen(p), 1.0);
        }
        e.stroke_end();
    }

    fn tap(e: &mut Editor, x: f32, y: f32) {
        press(e, &[(x, y)]);
    }

    /// The selected layer's path runs as it holds them (its own, unkeyed).
    fn runs(e: &Editor) -> Vec<Subpath> {
        let d = e.current_drawing().unwrap();
        d.layers[e.selected_drawing_layer()].path.as_ref().unwrap().shape.subpaths.clone()
    }

    /// The selected layer's points mapped to the canvas.
    fn canvas_points(e: &Editor) -> Vec<Vec2> {
        let i = e.selected_drawing_layer();
        let d = e.current_drawing().unwrap();
        let m = d.layers[i].matrix_at(0, 24, false);
        runs(e).iter().flat_map(|s| s.points.iter().map(|p| m.apply(p.at)).collect::<Vec<_>>()).collect()
    }

    fn near(a: Vec2, x: f32, y: f32) -> bool {
        a.distance(Vec2::new(x, y)) < 0.01
    }

    #[test]
    fn the_mode_starts_freehand_and_changes() {
        let mut e = editor();
        assert_eq!(e.path_mode(), PathMode::Freehand);
        e.set_path_mode(PathMode::Rounded);
        assert_eq!(e.path_mode(), PathMode::Rounded);
        assert_eq!(PathMode::ALL.map(PathMode::label), ["Freehand", "Ellipse", "Rectangle", "Rounded"]);
        assert_eq!(PathMode::from_raw(PathMode::Ellipse.raw()), PathMode::Ellipse);
    }

    #[test]
    fn freehand_taps_put_corner_points_into_a_new_stroked_path_layer() {
        let mut e = editor();
        e.set_colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
        tap(&mut e, 100.0, 100.0);
        tap(&mut e, 200.0, 120.0);
        let layers = e.drawing_layers();
        assert_eq!((layers[0].name.as_str(), layers[0].path), ("Shape 1", true));
        assert_eq!(layers.len(), 2);
        let pts = canvas_points(&e);
        assert!(near(pts[0], 100.0, 100.0) && near(pts[1], 200.0, 120.0), "{pts:?}");
        let r = runs(&e);
        assert!(!r[0].closed && r[0].points.iter().all(|p| p.inward.is_none() && p.outward.is_none()));
        let d = e.current_drawing().unwrap();
        let shape = &d.layers[0].path.as_ref().unwrap().shape;
        assert_eq!(shape.stroke, Paint::Colour(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        assert!(shape.fill.is_none());
        assert_eq!(shape.stroke_width, 40.0);
        // the last point selected: the gizmo shows both, the other dimmed, no knobs
        let g = e.path_gizmo().unwrap();
        assert_eq!(g.points.len(), 2);
        assert_eq!(g.full, [false, true]);
        assert!(g.knobs.is_empty());
        // each tap one undo step
        assert!(e.undo());
        assert_eq!(runs(&e)[0].points.len(), 1);
    }

    #[test]
    fn dragging_on_pulls_mirrored_handles_once_far_enough() {
        let mut e = editor();
        tap(&mut e, 100.0, 100.0);
        press(&mut e, &[(200.0, 100.0), (209.0, 100.0)]);
        // within 10 units of the point: no handles
        assert_eq!(runs(&e)[0].points[1].outward, None);
        press(&mut e, &[(300.0, 100.0), (330.0, 140.0)]);
        let p = runs(&e)[0].points[2];
        assert!(near(p.outward.unwrap() - p.at, 30.0, 40.0) && near(p.inward.unwrap() - p.at, -30.0, -40.0), "{p:?}");
        // with a second finger down the back handle stays where it was (none)
        assert!(e.stroke_begin(Vec2::new(400.0, 250.0), 1.0));
        e.set_knob_alone(true);
        e.stroke_to(Vec2::new(430.0, 250.0), 1.0);
        e.stroke_end();
        let p = runs(&e)[0].points[3];
        assert!(p.inward.is_none() && near(p.outward.unwrap() - p.at, 30.0, 0.0), "{p:?}");
    }

    #[test]
    fn a_tap_on_the_first_point_closes_the_run_and_a_second_tap_opens_the_menu() {
        let mut e = editor();
        for (x, y) in [(100.0, 100.0), (200.0, 100.0), (150.0, 200.0)] {
            tap(&mut e, x, y);
        }
        tap(&mut e, 100.0, 100.0);
        assert!(runs(&e)[0].closed);
        assert!(e.transform_menu().is_none());
        // the first point is selected now: a second tap opens its menu
        tap(&mut e, 100.0, 100.0);
        let m = e.transform_menu().unwrap();
        let labels: Vec<Vec<&str>> = m.groups.iter().map(|g| g.iter().map(|i| i.label.as_str()).collect()).collect();
        assert_eq!(
            labels,
            [vec!["Corner", "Symmetric", "Asymmetric", "Disconnected"], vec!["Open Path"], vec!["Delete"]]
        );
        assert_eq!((m.x, m.y, m.width), (150.0, 150.0, 220.0));
        // Open Path: the piece into it goes, it comes first
        assert!(e.transform_action(TransformAction::PathOpen));
        let r = runs(&e);
        assert!(!r[0].closed);
        assert_eq!(r[0].points.len(), 3);
        assert!(near(canvas_points(&e)[0], 100.0, 100.0));
    }

    #[test]
    fn the_menu_sets_how_handles_go_and_deletes_points_with_their_keys() {
        let mut e = editor();
        for (x, y) in [(100.0, 100.0), (200.0, 100.0), (300.0, 100.0)] {
            tap(&mut e, x, y);
        }
        tap(&mut e, 200.0, 100.0);
        tap(&mut e, 200.0, 100.0);
        let m = e.transform_menu().unwrap();
        assert_eq!(m.groups.len(), 2, "a middle point of an open run: no Close Path");
        assert!(e.transform_action(TransformAction::PathSymmetric));
        let p = runs(&e)[0].points[1];
        assert!(near(p.outward.unwrap() - p.at, 50.0, 0.0) && near(p.inward.unwrap() - p.at, -50.0, 0.0), "{p:?}");
        tap(&mut e, 200.0, 100.0);
        assert!(e.transform_action(TransformAction::PathCorner));
        let p = runs(&e)[0].points[1];
        assert!(p.inward.is_none() && p.outward.is_none());
        // the last point keyed on its own: deleting the middle one moves its key down
        let i = e.selected_drawing_layer();
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) {
            let mut c = tooncraft_engine::keyframes::Channel::new(&point_channel(0, 2), 2);
            let v = KeyValue::Point { at: Vec2::new(250.0, 50.0), inward: Vec2::ZERO, outward: Vec2::ZERO };
            c.set(0, v, &Default::default());
            l.keyframes.channels.push(c);
        }
        tap(&mut e, 200.0, 100.0);
        tap(&mut e, 200.0, 100.0);
        assert!(e.transform_action(TransformAction::PathDelete));
        assert_eq!(runs(&e)[0].points.len(), 2);
        let d = e.current_drawing().unwrap();
        let ids: Vec<&str> = d.layers[i].keyframes.channels.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["cp,0,1"]);
    }

    #[test]
    fn a_touch_on_the_outline_puts_a_point_in_keeping_the_curve() {
        let mut e = editor();
        tap(&mut e, 100.0, 100.0);
        press(&mut e, &[(300.0, 100.0), (300.0, 160.0)]);
        let before = runs(&e)[0].clone();
        let [a, b, c, d] = segment(&before, 0).unwrap();
        let mid = cubic(a, b, c, d, 0.5);
        // (the layer sits where it was drawn: its points are canvas points)
        tap(&mut e, mid.x, mid.y);
        let after = runs(&e)[0].clone();
        assert_eq!(after.points.len(), 3);
        assert!(after.points[1].at.distance(mid) <= 14.0, "{:?}", after.points[1]);
        // both halves run along the old curve
        for k in 0..2 {
            let [p0, p1, p2, p3] = segment(&after, k).unwrap();
            let on = cubic(p0, p1, p2, p3, 0.5);
            let best = (0..=200).map(|j| cubic(a, b, c, d, j as f32 / 200.0).distance(on)).fold(f32::MAX, f32::min);
            assert!(best < 0.5, "half {k} strays {best}");
        }
        // the new point is selected
        assert_eq!(e.path_gizmo().unwrap().full, [false, true, false]);
    }

    #[test]
    fn a_shape_mode_drag_makes_a_new_layer_corner_to_corner() {
        let mut e = editor();
        e.set_path_mode(PathMode::Rectangle);
        press(&mut e, &[(100.0, 100.0), (160.0, 140.0), (180.0, 150.0)]);
        let pts = canvas_points(&e);
        assert!(near(pts[0], 100.0, 100.0) && near(pts[2], 180.0, 150.0), "{pts:?}");
        let d = e.current_drawing().unwrap();
        let shape = &d.layers[0].path.as_ref().unwrap().shape;
        assert!(shape.stroke.is_none() && !shape.fill.is_none());
        // up and to the left: mirrored from where it went down
        press(&mut e, &[(300.0, 200.0), (260.0, 180.0), (250.0, 150.0)]);
        let pts = canvas_points(&e);
        assert!(near(pts[0], 300.0, 200.0) && near(pts[2], 250.0, 150.0), "{pts:?}");
        assert_eq!(e.drawing_layers().iter().filter(|l| l.path).count(), 2);
        // a second finger keeps it round, its box's diagonal the drag's length
        e.set_path_mode(PathMode::Ellipse);
        assert!(e.stroke_begin(Vec2::new(100.0, 250.0), 1.0));
        e.stroke_to(Vec2::new(130.0, 260.0), 1.0);
        e.set_knob_alone(true);
        e.stroke_to(Vec2::new(160.0, 270.0), 1.0);
        e.stroke_end();
        let r = runs(&e);
        let (w, h) = (r[0].points[1].at.x - r[0].points[3].at.x, r[0].points[2].at.y - r[0].points[0].at.y);
        let diagonal = (60.0f32 * 60.0 + 20.0 * 20.0).sqrt();
        assert!((w - h).abs() < 0.01 && (w - diagonal / 2f32.sqrt()).abs() < 0.1, "{w} {h}");
        // a tap leaves the shape at its own size
        e.set_path_mode(PathMode::Rounded);
        tap(&mut e, 20.0, 20.0);
        let pts = canvas_points(&e);
        assert!(near(pts[0], 20.0, 20.0) && near(pts[2], 120.0, 120.0), "{pts:?}");
    }

    #[test]
    fn dragging_a_point_in_keyframe_mode_keys_it_at_the_frame() {
        let mut e = editor();
        tap(&mut e, 100.0, 100.0);
        tap(&mut e, 200.0, 100.0);
        e.set_keyframe_mode(true);
        e.set_keyframe_settings(true, false);
        press(&mut e, &[(200.0, 100.0), (220.0, 130.0)]);
        // the point keeps its own place; its key holds the new one
        assert!(near(canvas_points(&e)[1], 200.0, 100.0));
        let d = e.current_drawing().unwrap();
        let c = d.layers[0].keyframes.channel(&point_channel(0, 1)).unwrap();
        assert_eq!(c.keys.len(), 1);
        assert!(matches!(c.keys[0].value, KeyValue::Point { .. }));
        // the gizmo shows it where it is keyed
        let g = e.path_gizmo().unwrap();
        assert!((g.points[1].x - 270.0).abs() < 0.01 && (g.points[1].y - 180.0).abs() < 0.01, "{:?}", g.points[1]);
    }

    #[test]
    fn add_subpaths_starts_a_new_run_in_the_same_layer() {
        let mut e = editor();
        e.set_add_subpaths(true);
        for (x, y) in [(100.0, 100.0), (200.0, 100.0), (150.0, 200.0)] {
            tap(&mut e, x, y);
        }
        tap(&mut e, 100.0, 100.0);
        tap(&mut e, 300.0, 50.0);
        assert_eq!(runs(&e).len(), 2);
        assert_eq!(e.drawing_layers().iter().filter(|l| l.path).count(), 1);
        // without it, a closed run's selected point starts a new layer
        let mut e = editor();
        for (x, y) in [(100.0, 100.0), (200.0, 100.0), (150.0, 200.0)] {
            tap(&mut e, x, y);
        }
        tap(&mut e, 100.0, 100.0);
        tap(&mut e, 300.0, 50.0);
        assert_eq!(e.drawing_layers().iter().filter(|l| l.path).count(), 2);
    }

    #[test]
    fn a_knob_drag_mirrors_its_partner_and_a_tap_on_it_offers_delete() {
        let mut e = editor();
        tap(&mut e, 100.0, 100.0);
        press(&mut e, &[(200.0, 100.0), (240.0, 100.0)]);
        // the knob at (240, 100) dragged up over the point: the inward one mirrors it
        press(&mut e, &[(240.0, 100.0), (240.0, 70.0), (200.0, 60.0)]);
        let p = runs(&e)[0].points[1];
        assert!(near(p.outward.unwrap() - p.at, 0.0, -40.0) && near(p.inward.unwrap() - p.at, 0.0, 40.0), "{p:?}");
        tap(&mut e, 200.0, 60.0);
        let m = e.transform_menu().unwrap();
        assert_eq!((m.width, m.groups.len()), (180.0, 1));
        assert!(e.transform_action(TransformAction::KnobDelete));
        let p = runs(&e)[0].points[1];
        assert!(p.outward.is_none() && p.inward.is_some());
    }
}
