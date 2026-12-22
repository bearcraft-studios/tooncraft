//! The transform (pointer) tool: the box round the selected layer's content with its eight handles,
//! the rotation handle and the pivot; dragging moves the layer, a handle scales it about its pivot
//! (both ways in Uniform mode, each way in Freeform), the rotation handle turns it about its pivot
//! and, with pivot editing on, the pivot moves (the content stays). Snapping (the magnet) pulls the
//! box's edges and middles to the canvas's and the other layers', points to the same lines, and
//! turns to every eighth of a turn. A tap on the box opens its menu. The Properties panel's
//! Transform card shows and sets the same values.
//!
//! A group (of a drawing's layers, or of rows) moves the same way, its box round everything it
//! holds; its menu's Enter Group picks the bottom one inside it. A group's pivot follows the
//! middle of what it holds as that is painted, moved in or out, or transformed.
//!
//! With several layers or rows selected (see `multi`) one box frames them all and moves them
//! together (see `several`).
//!
//! With a selection on a pixel layer the tool works on the selected pixels instead (see
//! `selection`): the box frames them, a handle scales them about the opposite handle and the
//! rotation handle turns them about the box's middle (both about their temporary pivot while
//! that is on), and nothing is keyed: they are dropped back as one undo step. In Perspective
//! mode the box's four corners move one by one; in Warp mode the sixteen points of a grid over
//! it bend it (a pixel layer without a selection is asked whether to edit its whole content).
//!
//! Every change goes through the keyframe rules: a property with keys gets a key at the frame;
//! one without keys gets one in keyframe mode with Automatically Add Keyframes on (and one on the
//! drawing's first frame holding the value before, with that option on); otherwise the plain value
//! changes. The pivot is never keyed.
//!
//! With two position keys or more the motion path shows: a dot per frame and the keys on it,
//! which are picked, dragged and given handles (see `path_keys`).

use crate::editor::Step;
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_4, PI, TAU};

use tooncraft_engine::distort::{CORNERS, Distortion, square_to_quad};
use tooncraft_engine::geom::{Affine, IRect, Vec2};
use tooncraft_engine::groups;
use tooncraft_engine::keyframes::{self, KeyValue, Keyframes};
use tooncraft_engine::project::{AnimationLayer, DrawingLayer, Id};
use tooncraft_engine::transform::{CHANNELS, Transform, mapped_bounds};

use super::keys::{key, value_of};
use super::{Editor, Snapshot};

mod cut;
pub(crate) mod path_keys;
mod peg_box;
pub(super) mod points;
mod several;

pub(super) use cut::CutBox;
use cut::distorted;

// ---- the gizmo's looks (interface units, colours as 0xRRGGBB) ----

/// Each handle's disc: its side, its outer ring, dark ring and light middle.
pub const HANDLE: f32 = 16.0;
pub const HANDLE_OUTER: u32 = 0x979797;
pub const HANDLE_RING: u32 = 0x181818;
pub const HANDLE_MIDDLE: u32 = 0xF0F0F0;
/// The light middle's side within the disc, and each ring's width.
pub const HANDLE_MIDDLE_SIDE: f32 = 10.0;
pub const HANDLE_RING_WIDTH: f32 = 1.5;
/// The box's lines and the rotation handle's stem: black, one unit wide (a third as strong while
/// the pivot is dragged).
pub const BOX_LINE: u32 = 0x000000;
pub const BOX_LINE_WIDTH: f32 = 1.0;
pub const BOX_LINE_DIMMED: f32 = 0.3;
/// The pivot's mark: a light grey circle with a cross, this wide.
pub const PIVOT_MARK: f32 = 16.0;
pub const PIVOT_COLOUR: u32 = 0xCBCBCB;
/// Snapping's guides.
pub const GUIDE_COLOUR: u32 = 0xF55445;
pub const GUIDE_WIDTH: f32 = 1.5;
/// The turn's label while the rotation handle is dragged (filled in the theme's `background2`): its
/// size, corner, the text's size and strength (of the foreground), and how far below the canvas
/// area's top it sits.
pub const ANGLE_LABEL_WIDTH: f32 = 90.0;
pub const ANGLE_LABEL_HEIGHT: f32 = 40.0;
pub const ANGLE_LABEL_RADIUS: f32 = 10.0;
pub const ANGLE_LABEL_TEXT: f32 = 18.0;
pub const ANGLE_LABEL_ALPHA: f32 = 0.9;
pub const ANGLE_LABEL_Y: f32 = 20.0;
/// The warp's grid lines on the bent box: the edges', then the lines between them, widths
/// (interface units); black over light, white over dark.
pub const WARP_EDGE_WIDTH: f32 = 2.0;
pub const WARP_LINE_WIDTH: f32 = 1.0;
/// The motion path: a faint dot per frame (a mid grey disc with a dark rim, at 30 %; only with
/// three frames or more), a light diamond with a dark edge on each position key (tip to tip;
/// the others at 60 % while one is picked), and on the picked key a knob (a rounded light square
/// with a dark edge and a grey halo) at each handle's end, joined to the key by a grey line.
pub const PATH_DOT: f32 = 8.0;
pub const PATH_DOT_COLOUR: u32 = 0x7F7F7F;
pub const PATH_DOT_RIM: u32 = 0x181818;
pub const PATH_DOT_ALPHA: f32 = 0.3;
pub const PATH_KEY: f32 = 15.0;
pub const PATH_KEY_FILL: u32 = 0xF0F0F0;
pub const PATH_KEY_EDGE: u32 = 0x181818;
pub const PATH_KEY_DIMMED: f32 = 0.6;
pub const PATH_KNOB: f32 = 12.0;
pub const PATH_KNOB_RADIUS: f32 = 3.0;
pub const PATH_KNOB_HALO: u32 = 0x979797;
pub const PATH_KNOB_LINE: u32 = 0x787878;
pub const PATH_KNOB_LINE_WIDTH: f32 = 1.5;
/// A key's or knob's square on the screen (touched this plus the handles' padding round it).
const PATH_POINT_BOX: f32 = 16.0;
/// The menus a tap on the picked key and on a knob open: their widths.
pub const PATH_KEY_MENU_WIDTH: f32 = 220.0;
pub const PATH_KNOB_MENU_WIDTH: f32 = 180.0;
/// The box's menu's width.
pub const MENU_WIDTH: f32 = 220.0;

// ---- the gizmo's rules (interface units) ----

/// The rotation handle sits this far beyond the handle it leaves from.
pub const ROTATION_DISTANCE: f32 = 50.0;
/// The box's smaller side on the screen below which the edge handles hide, the handles' touch
/// areas shrink to the handles, and the pivot hides (when inside the box).
const EDGES_FROM: f32 = 40.0;
const BIG_HITS_FROM: f32 = 50.0;
const PIVOT_FROM: f32 = 60.0;
/// A handle's touch area reaches this far round it (when the box is large enough).
const HIT_PADDING: f32 = 12.0;
/// Snapping pulls within this distance on the screen; turns to every eighth of a turn within
/// this angle.
pub const SNAP_DISTANCE: f32 = 6.0;
const TURN_STEP: f32 = FRAC_PI_4;
const TURN_SNAP: f32 = 0.06;
/// A press moving less than this (interface units) in less than this long (seconds) is a tap.
const TAP_SLOP: f32 = 10.0;
const TAP_TIME: f64 = 0.35;

/// How the box's handles scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ScalingMode {
    /// Both ways by the same amount, never mirrored.
    Uniform,
    /// Each way on its own (an edge handle one way only), mirrored past the pivot.
    Freeform,
    /// The box's corners moved one by one, straight lines kept straight (a selection's pixels,
    /// or a pixel layer's whole content).
    Perspective,
    /// A grid of 4 × 4 points over the box bending it smoothly (the same).
    Warp,
}

impl ScalingMode {
    pub const ALL: [ScalingMode; 4] =
        [ScalingMode::Uniform, ScalingMode::Freeform, ScalingMode::Perspective, ScalingMode::Warp];

    pub fn label(self) -> &'static str {
        match self {
            ScalingMode::Uniform => "Uniform",
            ScalingMode::Freeform => "Freeform",
            ScalingMode::Perspective => "Perspective",
            ScalingMode::Warp => "Warp",
        }
    }

    /// Whether it bends the box rather than scaling it.
    pub fn bends(self) -> bool {
        matches!(self, ScalingMode::Perspective | ScalingMode::Warp)
    }
}

/// A point on the screen, interface units.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GizmoPoint {
    pub x: f32,
    pub y: f32,
}

/// A snapping guide on the screen, interface units.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct GizmoLine {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// A line through points on the screen, interface units: its width and colour (`0xRRGGBB`).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GizmoPolyline {
    pub points: Vec<GizmoPoint>,
    pub width: f32,
    pub colour: u32,
}

/// What the transform tool shows over the canvas, in interface units from the screen's top left.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TransformGizmo {
    /// The box's corners in turn (top left, top right, bottom right, bottom left of the content).
    pub corners: Vec<GizmoPoint>,
    /// The handles shown: the corners, then the edges' middles while the box is large enough.
    pub handles: Vec<GizmoPoint>,
    /// The rotation handle and where its stem leaves the box.
    pub stem: GizmoPoint,
    pub rotation: GizmoPoint,
    pub pivot: Option<GizmoPoint>,
    /// The lines are drawn faint (the pivot is being dragged).
    pub dimmed: bool,
    pub guides: Vec<GizmoLine>,
    /// The turn while the rotation handle is dragged ("12.5°").
    pub angle: Option<String>,
    /// The motion path: where the pivot is on each frame from its first position key to its last
    /// (none under three frames), and its position keys; the picked key (the others dimmed) and
    /// the ends of its handles (each joined to it by a line).
    pub path: Vec<GizmoPoint>,
    pub path_keys: Vec<GizmoPoint>,
    pub path_key_picked: Option<u32>,
    pub path_knobs: Vec<GizmoPoint>,
    /// The box's lines show (not while warping), and the rotation handle with its stem (not while
    /// bending the box).
    pub box_shown: bool,
    pub rotation_shown: bool,
    /// Warp mode: the grid's sixteen points (across, then down) and its lines on the bent box.
    pub warp_points: Vec<GizmoPoint>,
    pub warp_lines: Vec<GizmoPolyline>,
}

/// What the transform menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TransformAction {
    TogglePivotEditing,
    /// With a selection: the lifted pixels' temporary pivot shown and used, or not.
    ToggleTemporaryPivot,
    ResetTransform,
    Duplicate,
    /// The layer merged onto the one under it.
    MergeDown,
    /// With a group chosen: the bottom layer (or row) right inside it is chosen instead.
    EnterGroup,
    /// With a symbol layer chosen: its clip opened to edit.
    EditClip,
    /// The picked motion path key's handles: none (a sharp turn), each the other's mirror, the
    /// same line with their own lengths, or apart; the key deleted.
    PathCorner,
    PathSymmetric,
    PathAsymmetric,
    PathDisconnected,
    PathDelete,
    /// The tapped handle of the picked key taken away.
    KnobDelete,
    /// The path tool's point menu: the point's closed run opened there, or its open run closed.
    PathOpen,
    PathClose,
    /// With a layer whose rig has bones: the rig selected, the bone tool picked.
    EditBones,
    /// The selected Warp effect's depth menu on a point: the point in front, between, behind.
    WarpFront,
    WarpMiddle,
    WarpBack,
    /// The bone menu: dragging a bone's head moves it (or not), dragging its tail stretches it (or
    /// not); layers bound to the bone on the canvas; the bone's bound layers let go; the bone
    /// deleted.
    BonePositionEditing,
    BoneScaleEditing,
    BoneEditBinding,
    BoneResetBinding,
    BoneDelete,
    /// The binding menu (Edit Bone Binding): the picked layer's row, or the layer, bound to the
    /// bone or let go; called off.
    BoneBindRow,
    BoneBindLayer,
    BoneBindCancel,
}

/// The transform menu: where it points (interface units), how wide it is, and its groups of
/// actions with labels.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TransformMenu {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub groups: Vec<Vec<TransformMenuItem>>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TransformMenuItem {
    pub action: TransformAction,
    pub label: String,
}

/// A field of the Properties panel's Transform card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TransformField {
    X,
    Y,
    Rotation,
    ScaleX,
    ScaleY,
}

/// The Transform card's values at the current frame: the position, the turn in degrees, the
/// scale; and how each shows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TransformValues {
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub texts: Vec<String>,
}

/// Where the handles of a bent box (`b`, bent by `d`, shown through `full`) are on the screen: its
/// corners and its sides' middles (the middle of their two corners), in
/// `perspective_effect::HANDLES`' order.
fn bent_handles(full: Affine, d: &Distortion, b: [f32; 4]) -> Vec<Vec2> {
    super::perspective_effect::HANDLES
        .iter()
        .map(|&h| {
            let corners = super::perspective_effect::moved_by(h);
            let n = corners.len().max(1) as f32;
            let sum = corners.iter().fold(Vec2::ZERO, |s, &k| {
                let c = CORNERS.get(k).copied().unwrap_or(Vec2::ZERO);
                s + full.apply(d.place(b, c.x, c.y))
            });
            sum * (1.0 / n)
        })
        .collect()
}

/// A screen point as the gizmo has it (interface units).
fn pt_screen(density: f32) -> impl Fn(Vec2) -> GizmoPoint {
    move |s: Vec2| GizmoPoint { x: s.x / density, y: s.y / density }
}

/// A value as the card shows it: whole when whole, else up to `places` decimals.
pub fn number_text(v: f32, places: usize) -> String {
    let s = format!("{:.*}", places, v);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s };
    if s == "-0" { "0".to_owned() } else { s }
}

/// What the press took hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// The box (or the canvas round it): moves the layer.
    Move {
        on_box: bool,
    },
    /// Resize handle `i` (0–3 corners, 4–7 edges).
    Handle(usize),
    Rotate,
    Pivot,
    /// Perspective: handle `k` of the bent box (its corners and its sides' middles, in
    /// `perspective_effect::HANDLES`' order).
    Corner(usize),
    /// Warp: grid point `k` (across, then down).
    WarpPoint(usize),
    /// Position key `k` on the motion path.
    PathKey(usize),
    /// A handle of position key `k` (the one toward the next key when `out`), and how its other
    /// handle follows.
    PathKnob {
        key: usize,
        out: bool,
        joint: path_keys::Joint,
    },
}

/// A press of the transform tool under way.
#[derive(Clone, Debug)]
struct Drag {
    grab: Grab,
    /// Where it went down (screen units) and when.
    from: Vec2,
    time: Option<f64>,
    moved: bool,
    /// The editor as the press found it (shared: each move takes a copy of the drag).
    before: std::sync::Arc<Snapshot>,
    /// It holds lifted pixels, not the layer.
    lift: bool,
    /// It holds the box round several things.
    multi: bool,
    /// It holds the box round a path layer's selected points.
    points: bool,
    /// It holds the box round paths cut along the selection.
    cut: bool,
    /// It holds the box round an onion skin's neighbour out of its pegs.
    peg: bool,
    /// What it moves when not lifted pixels.
    target: Option<Target>,
    /// The layer's transform at the frame (keys over plain values) as the press began, and the
    /// same about the pivot the gizmo shows (its box's middle when it had none).
    was: Transform,
    start: Transform,
    /// The map from the layer's parent (its drawing's space) to the screen, and from the layer's
    /// content to the screen, as the press began.
    parent: Affine,
    full: Affine,
    /// The content's box (its own coordinates).
    bounds: [f32; 4],
    /// Lifted pixels' perspective and warp as the press began, and where the finger was then on
    /// the box (in fractions of it; a warp's points: before the perspective).
    distortion: Distortion,
    grabbed: Vec2,
    /// The motion path's keys on the screen as the press began (what a key or knob snaps to).
    path_targets: Vec<Vec2>,
}

/// The transform tool's state in the editor.
#[derive(Clone, Debug)]
pub(super) struct TransformState {
    pub snapping: bool,
    pub scaling: ScalingMode,
    pub pivot_editing: bool,
    pub motion_path: bool,
    drag: Option<Drag>,
    pub(super) menu: bool,
    /// The motion path's picked key (by its place among the position keys; kept whatever the
    /// target), the menu a tap on it or on a knob opened, and whether a
    /// second finger is down while a knob is dragged (the other handle then stays).
    path_key: Option<usize>,
    path_menu: Option<path_keys::PathMenu>,
    knob_alone: bool,
    pub(super) guides: Vec<(Vec2, Vec2)>,
    angle: Option<f32>,
    /// Each layer's content box, by its id and the version of its picture ([`content_version`]).
    bounds: HashMap<Id, (u64, IRect)>,
    /// The box round several selected things, as the gesture left it.
    multi: Option<several::MultiBox>,
    /// The box round a path layer's selected points, as the gesture left it, and when a tap on it
    /// last opened its menu (a second soon after takes up the path tool).
    pub(super) points: Option<points::PointsBox>,
    points_tap: Option<f64>,
    /// The paths cut along the selection, as the gesture left them.
    pub(super) cut: Option<cut::CutBox>,
    /// The box round an onion skin's neighbour out of its pegs, as the gesture left it.
    peg: Option<peg_box::PegBox>,
    /// A press with nothing in the box, kept to tell a tap (it picks the layer under it): where
    /// and when it began, and whether it has moved.
    pick: Option<(Vec2, Option<f64>, bool)>,
    /// Settings' Select Layers on the Canvas.
    pub(super) select_on_canvas: bool,
}

impl Default for TransformState {
    fn default() -> TransformState {
        TransformState {
            snapping: true,
            scaling: ScalingMode::Uniform,
            pivot_editing: false,
            motion_path: true,
            drag: None,
            menu: false,
            path_key: None,
            path_menu: None,
            knob_alone: false,
            guides: Vec::new(),
            angle: None,
            bounds: HashMap::new(),
            multi: None,
            points: None,
            points_tap: None,
            cut: None,
            peg: None,
            pick: None,
            select_on_canvas: true,
        }
    }
}

/// The most layers' content boxes kept (the snapping targets of a frame of many layers among them).
const BOUNDS_KEPT: usize = 4096;

/// What a layer's content box is worked out from: its picture (by its stamp, a symbol's by the
/// frame it shows), not where the layer is placed or how it shows. (Known by everything its
/// thumbnail shows, the transform tool's own drag changed it at every move: the layer's picture
/// read again for its box at each, unpacked again on a phone short of memory.)
fn content_version(l: &DrawingLayer) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let p = &l.pixels;
    (l.id, p.width(), p.height(), p.stamp(), p.is_undrawn()).hash(&mut h);
    tooncraft_engine::nested::of(l).map(|n| n.key).hash(&mut h);
    h.finish()
}

/// The content's box: its painted part (a vector layer's shapes').
fn content_bounds(cache: &mut HashMap<Id, (u64, IRect)>, l: &DrawingLayer) -> IRect {
    if let Some(art) = l.shapes() {
        return art.bounds();
    }
    // a symbol drawn through its clip's camera: the camera's rectangle
    if let Some((w, h)) = l.symbol.as_ref().and_then(|u| u.framed) {
        return IRect::from_size(w, h);
    }
    let version = content_version(l);
    if let Some((v, r)) = cache.get(&l.id)
        && *v == version
    {
        return *r;
    }
    // (a symbol's frame laid out for the GPU: told from the pictures it lays, each one's own box kept
    // under its number, never drawn on the processor for it)
    let page = IRect::from_size(l.pixels.width(), l.pixels.height());
    let laid = tooncraft_engine::nested::of(l).filter(|_| l.pixels.is_undrawn());
    let told = laid.and_then(|n| {
        n.painted_on(page, &mut |part| match cache.get(&part.id) {
            Some((_, r)) => *r,
            None => {
                let r = part.pixels.content_bounds();
                cache.insert(part.id, (0, r));
                r
            }
        })
    });
    let r = told.unwrap_or_else(|| l.pixels.painted_bounds());
    // (cleared past a frame's worth of layers and more: a frame of more layers than it kept had
    // every one read again at every move of a drag, snapping to their boxes)
    if cache.len() >= BOUNDS_KEPT {
        cache.clear();
    }
    cache.insert(l.id, (version, r));
    r
}

/// The angle `a` brought into (−π, π].
fn wrapped(a: f32) -> f32 {
    let r = a.rem_euclid(TAU);
    if r > PI { r - TAU } else { r }
}

/// The points of a box `[x0, y0, x1, y1]` handle `i` stands on: corners, then edge middles.
fn handle_point(b: [f32; 4], i: usize) -> Vec2 {
    let [x0, y0, x1, y1] = b;
    let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    match i {
        0 => Vec2::new(x0, y0),
        1 => Vec2::new(x1, y0),
        2 => Vec2::new(x1, y1),
        3 => Vec2::new(x0, y1),
        4 => Vec2::new(mx, y0),
        5 => Vec2::new(x1, my),
        6 => Vec2::new(mx, y1),
        _ => Vec2::new(x0, my),
    }
}

/// Point `q` (fractions of box `b`) in the box's own coordinates.
fn box_point(b: [f32; 4], q: Vec2) -> Vec2 {
    let [x0, y0, x1, y1] = b;
    Vec2::new(x0 + q.x * (x1 - x0), y0 + q.y * (y1 - y0))
}

/// The handle across the box from handle `i`.
fn opposite(i: usize) -> usize {
    match i {
        0 => 2,
        1 => 3,
        2 => 0,
        3 => 1,
        4 => 6,
        5 => 7,
        6 => 4,
        _ => 5,
    }
}

/// What the gizmo frames: the content's box and pivot (its own coordinates), the maps from its
/// parent and from it to the screen, its transform as it is, its layer, and whether it is lifted
/// pixels.
struct Framed {
    bounds: [f32; 4],
    pivot: Vec2,
    parent: Affine,
    full: Affine,
    was: Transform,
    lift: bool,
    /// What it frames when not lifted pixels nor several things.
    target: Option<Target>,
    multi: bool,
    /// It frames a path layer's selected points.
    points: bool,
    /// It frames paths cut along the selection.
    cut: bool,
    /// It frames an onion skin's neighbour out of its pegs.
    peg: bool,
}

impl Framed {
    /// Whether Perspective and Warp bend what it frames (lifted pixels, a cut's parts, points).
    fn bendable(&self) -> bool {
        self.lift || self.cut || self.points
    }
}

/// What the transform tool moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    /// Layer `index` of the current drawing (a group of layers among them).
    Layer(usize),
    /// Row `index` of the scene: a group of rows.
    Row(usize),
}

/// Whether a pivot follows its content: on, and no transform keys kept.
fn follows(t: &Transform, keys: &Keyframes) -> bool {
    t.auto_pivot && !tooncraft_engine::transform::has_keys(keys)
}

/// The middle of a box `[x0, y0, x1, y1]`.
fn middle(b: [f32; 4]) -> Vec2 {
    Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)
}

/// `t` (in a parent shown on the screen through `parent`) mirrored across the screen's upright line
/// through its pivot (`across`), or its level one: the scale that way turned round and the turn
/// mirrored, the pivot staying where it is.
fn flipped(t: Transform, parent: Affine, across: bool) -> Transform {
    let linear = |m: Affine| Affine { e: 0.0, f: 0.0, ..m };
    let one_way = if across { Affine { a: -1.0, ..Affine::IDENTITY } } else { Affine { d: -1.0, ..Affine::IDENTITY } };
    let Some(back) = parent.inverse() else { return t };
    // the screen's mirror as the parent sees it
    let mirror = linear(parent).then(one_way).then(linear(back));
    let turned = one_way.then(Affine::rotate(t.rotation)).then(mirror).rotation();
    // of the turns that give the same, the one the mirror of the old makes
    let mirrored = -t.rotation - 2.0 * parent.rotation();
    let rotation = turned + TAU * ((mirrored - turned) / TAU).round();
    let scale = if across { Vec2::new(-t.scale.x, t.scale.y) } else { Vec2::new(t.scale.x, -t.scale.y) };
    Transform { rotation, scale, ..t }
}

/// The screen-space box of points.
fn aabb(points: &[Vec2]) -> [f32; 4] {
    let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for p in points {
        b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    }
    b
}

/// The gizmo's places on the screen (screen units) for content box `b` shown through `full`
/// about pivot `pivot` (content coordinates), at `density` screen units an interface unit.
struct Places {
    handles: [Vec2; 8],
    edges: bool,
    padding: f32,
    stem: Vec2,
    rotation: Vec2,
    pivot: Vec2,
    pivot_shown: bool,
}

fn places(full: Affine, b: [f32; 4], pivot: Vec2, density: f32) -> Places {
    let handles: [Vec2; 8] = std::array::from_fn(|i| full.apply(handle_point(b, i)));
    let [h0, h1, _, h3, ..] = handles;
    let small = h0.distance(h1).min(h0.distance(h3)) / density;
    let pivot_screen = full.apply(pivot);
    // the stem leaves the bottom middle while the pivot is near the middle, else the handle
    // furthest from the pivot
    let [x0, y0, x1, y1] = b;
    let centre = Vec2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let from = if pivot.distance(centre) < 0.1 * (x1 - x0).abs() {
        6
    } else {
        let mut best = (0, -1.0f32);
        for i in 0..8 {
            let d = handle_point(b, i).distance(pivot);
            if d > best.1 {
                best = (i, d);
            }
        }
        best.0
    };
    let stem = handles.get(from).copied().unwrap_or(h0);
    let away = (stem - pivot_screen).normalized_or(Vec2::new(0.0, 1.0));
    let rotation = stem + away * (ROTATION_DISTANCE * density);
    // the pivot hides on a small box when it lies inside it
    let grown = 15.0 * density;
    let inside = {
        let q = full.inverse().map(|inv| inv.apply(pivot_screen));
        q.is_some_and(|_| {
            let bb = aabb(&handles[..4]);
            pivot_screen.x >= bb[0] - grown
                && pivot_screen.x <= bb[2] + grown
                && pivot_screen.y >= bb[1] - grown
                && pivot_screen.y <= bb[3] + grown
        })
    };
    Places {
        handles,
        edges: small >= EDGES_FROM,
        padding: if small >= BIG_HITS_FROM { HIT_PADDING } else { 0.0 },
        stem,
        rotation,
        pivot: pivot_screen,
        pivot_shown: !(small < PIVOT_FROM && inside),
    }
}

/// The lines things snap to: x positions and y positions, each with the extent across.
#[derive(Default)]
pub(crate) struct Targets {
    pub(crate) xs: Vec<(f32, f32, f32)>,
    pub(crate) ys: Vec<(f32, f32, f32)>,
}

impl Targets {
    fn add_box(&mut self, b: [f32; 4]) {
        let [x0, y0, x1, y1] = b;
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return;
        }
        for x in [x0, (x0 + x1) / 2.0, x1] {
            self.xs.push((x, y0, y1));
        }
        for y in [y0, (y0 + y1) / 2.0, y1] {
            self.ys.push((y, x0, x1));
        }
    }

    /// The nearest target to any of `values` within `reach`: (the shift, the target, which value).
    pub(crate) fn nearest(
        list: &[(f32, f32, f32)],
        values: &[f32],
        reach: f32,
    ) -> Option<(f32, (f32, f32, f32), usize)> {
        let mut best: Option<(f32, (f32, f32, f32), usize)> = None;
        for t in list {
            for (i, v) in values.iter().enumerate() {
                let d = t.0 - v;
                if d.abs() <= reach && best.is_none_or(|b| d.abs() < b.0.abs()) {
                    best = Some((d, *t, i));
                }
            }
        }
        best
    }
}

/// The guide a snap draws: along the target from the snapped box's or point's extent to the
/// target's.
pub(crate) fn guide_x(x: f32, (_, t0, t1): (f32, f32, f32), (a0, a1): (f32, f32)) -> (Vec2, Vec2) {
    (Vec2::new(x, t0.min(a0)), Vec2::new(x, t1.max(a1)))
}

pub(crate) fn guide_y(y: f32, (_, t0, t1): (f32, f32, f32), (a0, a1): (f32, f32)) -> (Vec2, Vec2) {
    (Vec2::new(t0.min(a0), y), Vec2::new(t1.max(a1), y))
}

impl Editor {
    // ---- options ----

    pub fn transform_snapping(&self) -> bool {
        self.xf.snapping
    }

    pub fn set_transform_snapping(&mut self, on: bool) {
        if self.xf.snapping != on {
            self.xf.snapping = on;
            self.changed();
        }
    }

    pub fn scaling_mode(&self) -> ScalingMode {
        self.xf.scaling
    }

    /// Picks how handles scale. Perspective and Warp bend a selection's pixels; without a selection
    /// they work on the layer's Perspective or Warp effect, or ask whether to add one (on a pixel
    /// layer, or to edit its whole content: [`Editor::warp_prompt`]).
    pub fn set_scaling_mode(&mut self, mode: ScalingMode) -> bool {
        if self.xf.scaling == mode || !self.scaling_mode_usable(mode) {
            return false;
        }
        // paths with a selection (cut along it, or their selected points) are bent by themselves
        if mode.bends() && self.bends_paths() {
            self.xf.scaling = mode;
            self.changed();
            return true;
        }
        // without a selection they work on the layer's effect (or ask to add one); pixels lifted
        // with no selection (Automatic Pixel Edit Mode Switching) land first
        if mode.bends() && self.selection_lift_target().is_none() && self.sel.lift.is_some() {
            self.drop_lift();
        }
        if mode == ScalingMode::Warp && self.selection_lift_target().is_none() {
            return self.pick_warp_mode();
        }
        if mode == ScalingMode::Perspective && self.selection_lift_target().is_none() {
            return self.pick_perspective_mode();
        }
        if mode.bends() && self.selection_lift_target().is_none() {
            self.sel.asking = Some(mode);
            self.changed();
            return false;
        }
        self.xf.scaling = mode;
        self.changed();
        true
    }

    /// Whether `mode` can be picked now: Perspective and Warp for any layer (its effect, or a
    /// pixel layer's pixels).
    pub fn scaling_mode_usable(&self, mode: ScalingMode) -> bool {
        // (a neighbour out of its pegs: Uniform and Freeform only)
        !mode.bends() || (self.peg_edited().is_none() && matches!(self.transform_target(), Some(Target::Layer(_))))
    }

    /// Whether Perspective and Warp bend paths now (a cut along the selection, or selected points),
    /// with no effect and no question.
    pub(super) fn bends_paths(&self) -> bool {
        self.transforms_cut() || self.transforms_points()
    }

    /// The mode waiting for the answer to whether to edit the layer's whole content.
    pub fn scaling_prompt(&self) -> Option<ScalingMode> {
        self.sel.asking
    }

    /// The answer: edit the layer's content (selecting round it, as the tool's second tap does,
    /// lifting it and picking the mode), or not.
    pub fn answer_scaling_prompt(&mut self, edit: bool) -> bool {
        let Some(mode) = self.sel.asking.take() else { return false };
        self.changed();
        if !edit || !self.select_layer_contents() {
            return false;
        }
        if self.ensure_lift().is_none() {
            return false;
        }
        self.xf.scaling = mode;
        true
    }

    pub fn pivot_editing(&self) -> bool {
        self.xf.pivot_editing
    }

    /// Settings › Tools › Layer Pivot Editing Enabled (the menu's Enable Pivot Editing too).
    pub fn set_pivot_editing(&mut self, on: bool) {
        if self.xf.pivot_editing != on {
            self.xf.pivot_editing = on;
            self.settings_changed = true;
            self.changed();
        }
    }

    /// Settings › Tools › Show Motion Path.
    pub fn set_motion_path(&mut self, on: bool) {
        if self.xf.motion_path != on {
            self.xf.motion_path = on;
            self.changed();
        }
    }

    // ---- what the tool works on ----

    /// What the tool moves: the selected row when it is a group of rows, else the selected layer
    /// of the current drawing (a group of layers too); none when the row, or the layer, is hidden
    /// or locked (the groups they are in, and what a group holds, aren't looked at).
    pub(super) fn transform_target(&self) -> Option<Target> {
        let row = self.clip()?.layers.get(self.layer)?;
        // a video row has no transform of its own
        // a transform layer is still worked on hidden (it shows nothing anyway)
        if (!row.visible && !row.is_transform_layer()) || row.locked || row.is_video() {
            return None;
        }
        if row.is_group() || row.is_camera() || row.is_transform_layer() {
            return Some(Target::Row(self.layer));
        }
        let i = self.selected_drawing_layer();
        let l = self.current_drawing()?.layers.get(i)?;
        (l.visible && !l.locked).then_some(Target::Layer(i))
    }

    /// The target's id, its plain transform and keys, and the current frame as its keys count
    /// frames (from its drawing's first; a group of rows': from the scene's, at 0).
    fn target_parts(&self, t: Target) -> Option<(Id, &Transform, &Keyframes, i64)> {
        match t {
            Target::Layer(i) => {
                let l = self.current_drawing()?.layers.get(i)?;
                Some((l.id, &l.transform, &l.keyframes, self.local_frame()?))
            }
            Target::Row(i) => {
                let r = self.clip()?.layers.get(i)?;
                Some((r.id, &r.transform, &r.keyframes, i64::from(self.frame) - 1))
            }
        }
    }

    /// The target's id and its transform at the frame (keys over plain values).
    fn target_now(&self, t: Target) -> Option<(Id, Transform)> {
        let (id, plain, keys, local) = self.target_parts(t)?;
        Some((id, plain.tweened(keys, local)))
    }

    /// Whether the target is a group (of layers or of rows).
    fn target_is_group(&self, t: Target) -> bool {
        match t {
            Target::Layer(i) => {
                self.current_drawing().and_then(|d| d.layers.get(i)).is_some_and(DrawingLayer::is_group)
            }
            Target::Row(i) => self.clip().and_then(|c| c.layers.get(i)).is_some_and(AnimationLayer::is_group),
        }
    }

    /// Whether what the target moves carries others: a group (what it holds), or a row that rows
    /// follow in the transform hierarchy (the place each follower keeps of it is made again as it
    /// moves, so they move with it as it is dragged, not only once it is let go).
    pub(super) fn target_carries_others(&self, t: Target) -> bool {
        let row = match t {
            Target::Layer(_) => self.layer,
            Target::Row(i) => i,
        };
        self.target_is_group(t) || self.row_is_followed(row)
    }

    /// Whether rows follow row `row` of the open clip in its transform hierarchy.
    pub(super) fn row_is_followed(&self, row: usize) -> bool {
        self.clip().is_some_and(|c| c.layers.get(row).is_some_and(|r| !c.hierarchy.children_of(r.id).is_empty()))
    }

    /// The maps from the target's parent and from its content to the screen.
    fn target_maps(&self, t: Target) -> Option<(Affine, Affine)> {
        let screen = self.view.to_screen();
        match t {
            Target::Layer(index) => {
                let l = self.current_drawing()?.layers.get(index)?;
                let local = self.local_frame()?;
                // a group's own transform is drawn without its effects' changes; then what its row
                // hangs from (its groups of rows, or what it follows in the transform hierarchy),
                // as the canvas draws what is in it
                let world = if l.is_group() {
                    let row = self.clip()?.layers.get(self.layer)?;
                    let fx = self.effects_shown();
                    let m = l.matrix_at(local, self.fps(), false).then(row.parents_at_frame(self.frame, fx));
                    m.then(row.parallax_at(self.frame, l.parallax_depth(), fx))
                } else {
                    self.drawing_layer_world(index)?
                };
                let modifiers = self.effects_shown() && !l.is_group();
                let own = l.transform_at(local, self.fps(), modifiers).matrix();
                // the parent's map: the world with the layer's own transform taken off
                let parent = own.inverse().map_or(Affine::IDENTITY, |inv| inv.then(world));
                Some((parent.then(screen), world.then(screen)))
            }
            Target::Row(i) => {
                let r = self.clip()?.layers.get(i)?;
                let fx = self.effects_shown();
                // what it hangs from (its groups, or what it follows in the hierarchy)
                let parent = r.parents_at_frame(self.frame, fx).then(r.parallax_at(self.frame, 0.0, fx));
                // the camera and a transform layer where they show, their modifiers applied while
                // effects show
                let own = if r.is_camera() {
                    r.camera_matrix_at(self.frame, self.fps(), fx)
                } else if r.is_transform_layer() {
                    r.transform_layer_matrix_at(self.frame, self.fps(), fx)
                } else {
                    r.group_matrix_at(self.frame, fx)
                };
                Some((parent.then(screen), own.then(screen)))
            }
        }
    }

    /// The target's content box and pivot (its own coordinates), its pivot set to its box's
    /// middle when it has none: a group's box takes in what is in it.
    fn target_box(&mut self, t: Target) -> Option<([f32; 4], Vec2)> {
        let (frame, fx) = (self.frame, self.effects_shown());
        let clip = crate::editor::open_clip_of(&self.project, self.scene, self.entered.last().map(|e| e.clip))?;
        let cache = &mut self.xf.bounds;
        let (b, transform) = match t {
            Target::Layer(index) => {
                let row = clip.layers.get(self.layer)?;
                let d = row.drawings.get(row.drawing_at(frame)?)?;
                let l = d.layers.get(index)?;
                let b = if l.is_group() {
                    let local = i64::from(frame) - i64::from(d.start);
                    d.group_bounds(index, local, clip.fps, fx, |l| content_bounds(cache, l))?
                } else {
                    let r = content_bounds(cache, l);
                    if r.is_empty() {
                        return None;
                    }
                    [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]
                };
                (b, l.transform)
            }
            // the camera's box: its rectangle
            Target::Row(i) if clip.layers.get(i).is_some_and(AnimationLayer::is_camera) => {
                let r = clip.layers.get(i)?;
                let s = r.camera?.size();
                ([0.0, 0.0, s.x, s.y], r.transform)
            }
            // a transform layer's box: the one it was made with
            Target::Row(i) if clip.layers.get(i).is_some_and(AnimationLayer::is_transform_layer) => {
                let r = clip.layers.get(i)?;
                (r.transform_layer?.corners(), r.transform)
            }
            Target::Row(i) => {
                let b = clip.row_group_bounds(i, frame, fx, |_, l| content_bounds(cache, l))?;
                (b, clip.layers.get(i)?.transform)
            }
        };
        let pivot = transform.pivot.unwrap_or(Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0));
        Some((b, pivot))
    }

    // ---- groups' pivots ----

    /// Keeps the pivots of groups `gs` of the current drawing on the middle of what each holds
    /// (those following their content and keeping no transform keys), each one's position moved
    /// so nothing shows moved. Whether any moved.
    pub(super) fn recentre_layer_groups(&mut self, gs: &[usize]) -> bool {
        // what each group passes on as the list has it now
        self.settle_groups();
        let (frame, fps) = (self.frame, self.fps());
        let cache = &mut self.xf.bounds;
        let Some(row) = crate::editor::open_clip_of(&self.project, self.scene, self.entered.last().map(|e| e.clip))
            .and_then(|c| c.layers.get(self.layer))
        else {
            return false;
        };
        let Some(k) = row.drawing_at(frame) else { return false };
        let Some(d) = row.drawings.get(k) else { return false };
        let local = i64::from(frame) - i64::from(d.start);
        let centres: Vec<(usize, Vec2)> = gs
            .iter()
            .filter(|&&g| d.layers.get(g).is_some_and(|l| l.is_group() && follows(&l.transform, &l.keyframes)))
            .filter_map(|&g| d.group_bounds(g, local, fps, false, |l| content_bounds(cache, l)).map(|b| (g, middle(b))))
            .collect();
        let (scene, layer) = (self.scene, self.layer);
        let Some(d) = super::open_clip(&mut self.project, scene, self.entered.last().map(|e| e.clip))
            .and_then(|c| c.layers.get_mut(layer))
            .and_then(|r| r.drawings.get_mut(k))
        else {
            return false;
        };
        let mut moved = false;
        for (g, c) in centres {
            if let Some(l) = d.layers.get_mut(g)
                && l.transform.pivot != Some(c)
            {
                l.transform = l.transform.with_pivot(c);
                moved = true;
            }
        }
        if moved {
            self.settle_groups();
        }
        moved
    }

    /// The same for groups of rows `gs`.
    pub(super) fn recentre_row_groups(&mut self, gs: &[usize]) -> bool {
        self.settle_groups();
        let frame = self.frame;
        let cache = &mut self.xf.bounds;
        let Some(clip) = crate::editor::open_clip_of(&self.project, self.scene, self.entered.last().map(|e| e.clip))
        else {
            return false;
        };
        let centres: Vec<(usize, Vec2)> = gs
            .iter()
            .filter(|&&g| clip.layers.get(g).is_some_and(|r| r.is_group() && follows(&r.transform, &r.keyframes)))
            .filter_map(|&g| {
                clip.row_group_bounds(g, frame, false, |_, l| content_bounds(cache, l)).map(|b| (g, middle(b)))
            })
            .collect();
        let Some(clip) = super::open_clip(&mut self.project, self.scene, self.entered.last().map(|x| x.clip)) else {
            return false;
        };
        let mut moved = false;
        for (g, c) in centres {
            if let Some(r) = clip.layers.get_mut(g)
                && r.transform.pivot != Some(c)
            {
                r.transform = r.transform.with_pivot(c);
                moved = true;
            }
        }
        if moved {
            self.settle_groups();
        }
        moved
    }

    /// Recentres the groups holding layer `layer` of the current drawing (after its content or
    /// transform changed).
    pub(super) fn recentre_holders(&mut self, layer: Id) -> bool {
        let Some(d) = self.current_drawing() else { return false };
        let Some(i) = d.layers.iter().position(|l| l.id == layer) else { return false };
        let gs = groups::ancestors(&d.layers, i);
        self.recentre_layer_groups(&gs)
    }

    /// What the gizmo frames: the selected pixels lifted out of the selected layer while there is
    /// a selection, else the target.
    fn framed(&mut self) -> Option<Framed> {
        // an onion skin's neighbour out of its pegs
        if self.peg_edited().is_some() {
            return self.peg_framed();
        }
        let screen = self.view.to_screen();
        if self.lift_target().is_some() {
            let lift = self.ensure_lift()?;
            let (bounds, middle, transform, matrix) =
                (lift.frame_bounds(), lift.middle(), lift.transform, lift.matrix());
            let parent = self.lift_world()?.then(screen);
            let pivot = if self.sel.temporary_pivot { self.sel.pivot.unwrap_or(middle) } else { middle };
            return Some(Framed {
                bounds,
                pivot,
                parent,
                full: matrix.then(parent),
                was: transform,
                lift: true,
                target: None,
                multi: false,
                points: false,
                cut: false,
                peg: false,
            });
        }
        // several things selected: one box round them all (none while one of them is hidden or locked)
        if let Some(parts) = self.multi_parts() {
            return if parts.is_empty() { None } else { self.multi_framed(&parts) };
        }
        // a path layer's selected points
        if let Some(f) = self.points_framed() {
            return Some(f);
        }
        // paths cut along the selection
        if let Some(f) = self.cut_framed() {
            return f;
        }
        let target = self.transform_target()?;
        let (bounds, pivot) = self.target_box(target)?;
        let (parent, full) = self.target_maps(target)?;
        let (_, was) = self.target_now(target)?;
        Some(Framed {
            bounds,
            pivot,
            parent,
            full,
            was,
            lift: false,
            target: Some(target),
            multi: false,
            points: false,
            cut: false,
            peg: false,
        })
    }

    /// What the transform tool shows over the canvas now (none when the tool isn't picked or the
    /// selected layer, or the selection on it, is empty).
    pub fn transform_gizmo(&mut self) -> Option<TransformGizmo> {
        // (the gradient tool standing in shows only its own handles; the tool put down, none)
        if self.tool != super::Tool::Pointer || self.tool_resting() || self.playing() || self.gradient_tool_on() {
            return None;
        }
        // (moving an onion skin's neighbour: its box, not the layer's or an effect's)
        let pegged = self.peg_edited().is_some();
        if !pegged {
            self.settle_warp_mode();
            if self.warp_effect_editing() {
                return self.warp_effect_gizmo();
            }
            if self.perspective_effect_editing() {
                return self.perspective_effect_gizmo();
            }
        }
        let f = self.framed()?;
        if f.bendable() && self.xf.scaling.bends() {
            return self.bent_gizmo(&f);
        }
        let (b, pivot, full) = (f.bounds, f.pivot, f.full);
        let density = self.viewport.density.max(1e-3);
        let pl = places(full, b, pivot, density);
        let pt = |p: Vec2| GizmoPoint { x: p.x / density, y: p.y / density };
        let mut handles: Vec<GizmoPoint> = pl.handles.iter().take(4).map(|p| pt(*p)).collect();
        if pl.edges {
            handles.extend(pl.handles.iter().skip(4).map(|p| pt(*p)));
        }
        let dragging_pivot = self.xf.drag.as_ref().is_some_and(|d| d.grab == Grab::Pivot && d.moved);
        let path = match f.target {
            Some(t) if self.xf.motion_path => self.motion_path(t, density),
            _ => Vec::new(),
        };
        let (path_keys, path_key_picked, path_knobs) = match f.target.and_then(|t| self.path_points(t)) {
            Some(pp) => {
                let picked = self.xf.path_key.filter(|k| *k < pp.keys.len());
                (
                    pp.screen.iter().map(|p| pt(*p)).collect(),
                    picked.and_then(|k| u32::try_from(k).ok()),
                    pp.knobs(picked).into_iter().map(|(_, p)| pt(p)).collect(),
                )
            }
            None => (Vec::new(), None, Vec::new()),
        };
        // lifted pixels, several things and points have no pivot of their own unless the temporary
        // one is on
        let pivot_shown =
            pl.pivot_shown && !f.peg && (!(f.lift || f.multi || f.points || f.cut) || self.sel.temporary_pivot);
        Some(TransformGizmo {
            corners: pl.handles.iter().take(4).map(|p| pt(*p)).collect(),
            handles,
            stem: pt(pl.stem),
            rotation: pt(pl.rotation),
            pivot: pivot_shown.then(|| pt(pl.pivot)),
            dimmed: dragging_pivot,
            guides: self
                .xf
                .guides
                .iter()
                .map(|(a, b)| GizmoLine { x0: a.x / density, y0: a.y / density, x1: b.x / density, y1: b.y / density })
                .collect(),
            angle: self.xf.angle.map(|deg| format!("{}°", number_text(deg, 1))),
            path,
            path_keys,
            path_key_picked,
            path_knobs,
            box_shown: true,
            rotation_shown: true,
            warp_points: Vec::new(),
            warp_lines: Vec::new(),
        })
    }

    /// The gizmo bending lifted pixels: the bent box's corners as handles (Perspective), or the
    /// warp grid's points and lines on the bent box (Warp).
    fn bent_gizmo(&self, f: &Framed) -> Option<TransformGizmo> {
        let (b, t, d) = self.bent_parts(f.lift, f.cut, f.points)?;
        let density = self.viewport.density.max(1e-3);
        let full = t.matrix().then(f.parent);
        let pt = |p: Vec2| {
            let s = full.apply(p);
            GizmoPoint { x: s.x / density, y: s.y / density }
        };
        let corners: Vec<GizmoPoint> =
            [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].iter().map(|&(u, v)| pt(d.place(b, u, v))).collect();
        let first = corners.first().copied().unwrap_or(GizmoPoint { x: 0.0, y: 0.0 });
        let warp = self.xf.scaling == ScalingMode::Warp;
        let guides = self
            .xf
            .guides
            .iter()
            .map(|(a, c)| GizmoLine { x0: a.x / density, y0: a.y / density, x1: c.x / density, y1: c.y / density })
            .collect();
        let (warp_points, warp_lines) = if warp {
            let points = (0..16).map(|k| pt(box_point(b, d.perspective.at(d.warp.point(k))))).collect();
            (points, self.warp_lines(full, &d, b, density))
        } else {
            (Vec::new(), Vec::new())
        };
        let handles =
            if warp { Vec::new() } else { bent_handles(full, &d, b).into_iter().map(pt_screen(density)).collect() };
        Some(TransformGizmo {
            handles,
            corners,
            stem: first,
            rotation: first,
            pivot: None,
            dimmed: false,
            guides,
            angle: None,
            path: Vec::new(),
            path_keys: Vec::new(),
            path_key_picked: None,
            path_knobs: Vec::new(),
            box_shown: !warp,
            rotation_shown: false,
            warp_points,
            warp_lines,
        })
    }

    /// The warp grid's lines on the bent box (at its edges and thirds, across and down), each
    /// black or white against what shows under its middle.
    fn warp_lines(&self, full: Affine, d: &Distortion, b: [f32; 4], density: f32) -> Vec<GizmoPolyline> {
        let mut out = Vec::new();
        for k in 0..4 {
            let t = k as f32 / 3.0;
            let width = if k == 0 || k == 3 { WARP_EDGE_WIDTH } else { WARP_LINE_WIDTH };
            for across in [true, false] {
                let at = |s: f32| {
                    let (u, v) = if across { (s, t) } else { (t, s) };
                    full.apply(d.place(b, u, v))
                };
                let points = (0..=24)
                    .map(|i| {
                        let p = at(i as f32 / 24.0);
                        GizmoPoint { x: p.x / density, y: p.y / density }
                    })
                    .collect();
                out.push(GizmoPolyline { points, width, colour: self.line_colour_at(at(0.5)) });
            }
        }
        out
    }

    /// Black over a light part of the canvas, white over a dark one (or the surround).
    fn line_colour_at(&self, at: Vec2) -> u32 {
        let (w, h) = self.canvas_size();
        let on_page = self
            .view
            .screen_to_canvas(at)
            .is_some_and(|p| p.x >= 0.0 && p.y >= 0.0 && p.x < w as f32 && p.y < h as f32);
        let light = on_page && self.sample(at).is_some_and(|c| 0.299 * c.r + 0.587 * c.g + 0.114 * c.b >= 0.5);
        if light { 0x000000 } else { 0xFFFFFF }
    }

    /// What Perspective and Warp bend: lifted pixels (`lift`), a cut's parts (`cut`) or selected
    /// points: their box (their own coordinates), how it is moved, and how it is bent.
    fn bent_parts(&self, lift: bool, cut: bool, points: bool) -> Option<([f32; 4], Transform, Distortion)> {
        if lift {
            let l = self.sel.lift.as_ref()?;
            return Some((l.bounds, l.transform, l.distortion));
        }
        if cut {
            let c = self.xf.cut.as_ref()?;
            return Some((c.bounds?, c.transform, c.distortion));
        }
        if points {
            let b = self.xf.points.as_ref()?;
            return Some((b.bounds, b.transform, b.distortion));
        }
        None
    }

    /// Where screen point `at` lies on the bent box (`drag`'s), in fractions of it (a warp's
    /// points: before the perspective).
    fn bent_at(&self, drag: &Drag, at: Vec2, warp: bool) -> Option<Vec2> {
        let (b, t, d) = self.bent_parts(drag.lift, drag.cut, drag.points)?;
        let q = t.matrix().then(drag.parent).inverse()?.apply(at);
        let [x0, y0, x1, y1] = b;
        let fr = Vec2::new((q.x - x0) / (x1 - x0), (q.y - y0) / (y1 - y0));
        if !fr.is_finite() {
            return None;
        }
        if warp { d.perspective.back(fr) } else { Some(fr) }
    }

    /// The bent box's distortion made `d`: lifted pixels', or a cut's or points' written again.
    fn set_bent(&mut self, drag: &Drag, d: Distortion) {
        if drag.lift {
            if let Some(lift) = self.sel.lift.as_mut() {
                lift.distortion = d;
            }
        } else if drag.cut {
            let t = self.xf.cut.as_ref().map(|c| c.transform).unwrap_or_default();
            self.apply_cut(t, d);
        } else if drag.points {
            self.bend_points(d);
        }
    }

    /// The motion path of the target (when its position has two keys or more): where its pivot
    /// shows on each frame from its first position key to its last (none under three frames).
    fn motion_path(&self, t: Target, density: f32) -> Vec<GizmoPoint> {
        let none = Vec::new();
        let Some(clip) = self.clip() else { return none };
        let Some((_, plain, keys, _)) = self.target_parts(t) else { return none };
        let Some(c) = keys.channel(keyframes::POSITION).filter(|c| c.keys.len() >= 2) else { return none };
        let mut frames: Vec<i64> = c.keys.iter().map(|k| k.frame).collect();
        frames.sort_unstable();
        frames.dedup();
        let (Some(&first), Some(&last)) = (frames.first(), frames.last()) else { return none };
        let screen = self.view.to_screen();
        let pivot = plain.pivot_point();
        let pt = move |p: Vec2| {
            let p = screen.apply(p);
            GizmoPoint { x: p.x / density, y: p.y / density }
        };
        // where the pivot shows at a frame counted as its keys are
        let at: Box<dyn Fn(i64) -> Option<GizmoPoint> + '_> = match t {
            Target::Layer(index) => {
                let (Some(row), Some(d)) = (clip.layers.get(self.layer), self.current_drawing()) else { return none };
                let Some(l) = d.layers.get(index) else { return none };
                let fx = self.effects_shown() && !l.is_group();
                // a group's own effects don't move it, but its parallax does
                let parallax = self.effects_shown() && l.is_group();
                Box::new(move |local: i64| {
                    let frame = u32::try_from(i64::from(d.start) + local).ok()?;
                    let m = row.world_of(l, frame, local, clip.fps, fx);
                    Some(pt(m.then(row.parallax_at(frame, l.parallax_depth(), parallax)).apply(pivot)))
                })
            }
            Target::Row(i) => {
                let Some(r) = clip.layers.get(i) else { return none };
                let fx = self.effects_shown();
                Box::new(move |local: i64| Some(pt(r.group_matrix_at(u32::try_from(local + 1).ok()?, fx).apply(pivot))))
            }
        };
        if last - first < 2 {
            return none;
        }
        (first..=last).filter_map(&at).collect()
    }

    // ---- presses ----

    /// The transform tool goes down at screen point `at`: takes hold of a handle, the pivot (with
    /// pivot editing on), the rotation handle, or the layer. False when there's nothing to move.
    /// The open clip put back as it is in `before` (the project as a press found it): only that
    /// clip, so that the rest of the project stays as it is. (Copying the whole project back at
    /// each move of a drag copied every symbol clip again at each move once a symbol clip was
    /// open: seconds a move with hundreds of clips in the Library.)
    fn restore_open_clip(&mut self, before: &tooncraft_engine::project::Project) {
        let open = self.entered.last().map(|e| e.clip);
        let was = crate::editor::open_clip_of(before, self.scene, open);
        match (was, super::open_clip(&mut self.project, self.scene, open)) {
            (Some(was), Some(slot)) => slot.clone_from(was),
            _ => self.project = before.clone(),
        }
    }

    /// Whether the open clip is other than it is in `before` (only it can change during a drag).
    fn open_clip_changed_since(&self, before: &tooncraft_engine::project::Project) -> bool {
        let open = self.entered.last().map(|e| e.clip);
        crate::editor::open_clip_of(&self.project, self.scene, open)
            != crate::editor::open_clip_of(before, self.scene, open)
    }

    pub(super) fn transform_begin(&mut self, at: Vec2) -> bool {
        // nothing of the tool's shows while the frames play: a drag would key whichever is reached
        if self.playing() {
            return false;
        }
        // a neighbour out of its pegs with nothing painted has no box: a drag anywhere moves it
        let pegged = self.peg_edited().is_some();
        if pegged && self.peg_framed().is_none() {
            return self.peg_begin(at);
        }
        if !pegged {
            self.settle_warp_mode();
        }
        if !pegged && self.warp_effect_editing() {
            self.close_transform_menu();
            return self.warp_effect_begin(at);
        }
        if !pegged && self.perspective_effect_editing() {
            self.close_transform_menu();
            return self.perspective_effect_begin(at);
        }
        self.xf.drag = None;
        let was_open = std::mem::replace(&mut self.xf.menu, false) | self.xf.path_menu.take().is_some();
        self.xf.knob_alone = false;
        if was_open {
            self.changed();
        }
        let Some(f) = self.framed() else {
            // a selection that lifts nothing: a press lets it go
            if self.has_selection() {
                self.clear_selection();
            }
            // a tap may still pick the layer under it
            if self.xf.select_on_canvas {
                self.xf.pick = Some((at, self.pen_time, false));
                return true;
            }
            return false;
        };
        let (b, pivot, parent, full) = (f.bounds, f.pivot, f.parent, f.full);
        let density = self.viewport.density.max(1e-3);
        let pl = places(full, b, pivot, density);
        let near = |p: Vec2, reach: f32| (at.x - p.x).abs() <= reach && (at.y - p.y).abs() <= reach;
        // how far a press reaches the handles (grown on a screen where small targets grow)
        let rd = self.reach_density();
        let half = HANDLE / 2.0 * rd;
        let handle = (0..8)
            .filter(|i| *i < 4 || pl.edges)
            .find(|i| pl.handles.get(*i).is_some_and(|p| near(*p, half + pl.padding * rd)));
        let on_box = full.inverse().map(|inv| inv.apply(at)).is_some_and(|q| {
            let [x0, y0, x1, y1] = b;
            q.x >= x0.min(x1) && q.x <= x0.max(x1) && q.y >= y0.min(y1) && q.y <= y0.max(y1)
        });
        // the pivot only moves with pivot editing on (lifted pixels': their temporary pivot on);
        // else a press there takes the layer
        let pivot_moves = if f.peg {
            false
        } else if f.lift || f.multi || f.points || f.cut {
            self.sel.temporary_pivot
        } else {
            self.xf.pivot_editing
        };
        let bending = f.bendable() && self.xf.scaling.bends();
        let bent = if bending { self.bent_grab(&f, at) } else { None };
        // the motion path's keys and knobs lie over the box
        let on_path = f.target.and_then(|t| self.path_grab(t, at));
        let grab = if let Some(g) = on_path.or(bent) {
            g
        } else if bending {
            Grab::Move { on_box }
        } else if let Some(i) = handle {
            Grab::Handle(i)
        } else if pivot_moves && pl.pivot_shown && near(pl.pivot, half + HIT_PADDING * rd) {
            Grab::Pivot
        } else if near(pl.rotation, half + HIT_PADDING * rd) {
            Grab::Rotate
        } else {
            Grab::Move { on_box }
        };
        let was = f.was;
        // lifted pixels and points scale about the opposite handle and turn about their box's
        // middle (both about the temporary pivot while it is on)
        // (a neighbour out of its pegs: about the opposite handle and its box's middle always)
        let anchor = match grab {
            Grab::Handle(i) if f.peg || ((f.lift || f.points || f.cut) && !self.sel.temporary_pivot) => {
                handle_point(b, opposite(i))
            }
            _ => pivot,
        };
        let start =
            if f.lift || f.points || f.cut || f.peg || was.pivot.is_none() { was.with_pivot(anchor) } else { was };
        // a warp point dragged comes to the front
        if let Grab::WarpPoint(k) = grab {
            if f.lift {
                if let Some(lift) = self.sel.lift.as_mut() {
                    lift.distortion.warp.bring_to_front(k);
                }
            } else if f.cut {
                if let Some(c) = self.xf.cut.as_mut() {
                    c.distortion.warp.bring_to_front(k);
                }
            } else if let Some(p) = self.xf.points.as_mut() {
                p.distortion.warp.bring_to_front(k);
            }
        }
        let distortion = self.bent_parts(f.lift, f.cut, f.points).map(|(_, _, d)| d).unwrap_or_default();
        let path_targets = match (on_path, f.target) {
            (Some(_), Some(t)) => self.path_points(t).map(|pp| pp.screen).unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut drag = Drag {
            grab,
            from: at,
            time: self.pen_time,
            moved: false,
            before: std::sync::Arc::new(self.snapshot()),
            lift: f.lift,
            multi: f.multi,
            points: f.points,
            cut: f.cut,
            peg: f.peg,
            target: f.target,
            was,
            start,
            parent,
            full,
            bounds: b,
            distortion,
            grabbed: Vec2::ZERO,
            path_targets,
        };
        if let Grab::Corner(_) | Grab::WarpPoint(_) = grab {
            drag.grabbed = self.bent_at(&drag, at, matches!(grab, Grab::WarpPoint(_))).unwrap_or(Vec2::ZERO);
        }
        self.xf.drag = Some(drag);
        self.changed();
        true
    }

    /// The corner (Perspective) or warp point (Warp) of lifted pixels' bent box under screen
    /// point `at`.
    fn bent_grab(&self, f: &Framed, at: Vec2) -> Option<Grab> {
        let (b, t, d) = self.bent_parts(f.lift, f.cut, f.points)?;
        let full = t.matrix().then(f.parent);
        let reach = (HANDLE / 2.0 + HIT_PADDING) * self.reach_density();
        // the nearest handle within reach
        let nearest = |points: Vec<(usize, Vec2)>| {
            points
                .into_iter()
                .filter(|(_, p)| (at.x - p.x).abs() <= reach && (at.y - p.y).abs() <= reach)
                .min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at)))
                .map(|(k, _)| k)
        };
        if self.xf.scaling == ScalingMode::Warp {
            let points = (0..16).map(|k| (k, full.apply(box_point(b, d.perspective.at(d.warp.point(k)))))).collect();
            return nearest(points).map(Grab::WarpPoint);
        }
        // the corners and the sides' middles
        nearest(bent_handles(full, &d, b).into_iter().enumerate().collect()).map(Grab::Corner)
    }

    /// The press goes on to screen point `at`.
    pub(super) fn transform_to(&mut self, at: Vec2) {
        if self.peg_pressing() {
            self.peg_to(at);
            return;
        }
        if self.warp_effect_pressing() {
            self.warp_effect_to(at);
            return;
        }
        if self.perspective_effect_pressing() {
            self.perspective_effect_to(at);
            return;
        }
        let density = self.viewport.density.max(1e-3);
        if let Some((from, _, moved)) = self.xf.pick.as_mut() {
            *moved |= at.distance(*from) >= TAP_SLOP * density;
            return;
        }
        let Some(drag) = self.xf.drag.as_mut() else { return };
        if !drag.moved && at.distance(drag.from) < TAP_SLOP * density {
            return;
        }
        drag.moved = true;
        let drag = drag.clone();
        self.xf.guides.clear();
        self.xf.angle = None;
        if let Grab::Corner(k) | Grab::WarpPoint(k) = drag.grab {
            self.bend(&drag, k, at);
            return;
        }
        // the motion path's keys and knobs change from where the last move left them
        if let Grab::PathKey(_) | Grab::PathKnob { .. } = drag.grab {
            self.path_drag_to(&drag, at);
            self.changed();
            return;
        }
        // each move starts again from the open clip as the press found it (what snapping pulls to
        // stays where it was then)
        // (a cut is written again whole from what it kept)
        if !drag.lift && !drag.cut && !drag.peg {
            self.restore_open_clip(&drag.before.project);
        }
        let new = self.dragged(&drag, at, density);
        if drag.peg {
            self.apply_peg(&new);
            return;
        }
        if drag.lift {
            if drag.grab == Grab::Pivot {
                self.sel.pivot = new.pivot;
            }
            if let Some(lift) = self.sel.lift.as_mut() {
                lift.transform = new;
            }
            self.changed();
            return;
        }
        if drag.multi {
            self.apply_multi(&drag.was, &new, drag.grab == Grab::Pivot);
            self.changed();
            return;
        }
        if drag.points {
            self.apply_points(&drag.was, &new, drag.grab == Grab::Pivot);
            self.changed();
            return;
        }
        if drag.cut {
            self.apply_cut_move(&new, drag.grab == Grab::Pivot);
            self.changed();
            return;
        }
        if let Some(t) = drag.target {
            self.set_target_transform(t, &drag.was, &new);
        }
        self.changed();
    }

    /// A corner or warp point of lifted pixels' box dragged to screen point `at`: its offset
    /// moves as far as the finger has on the box (a perspective folding the box flat is refused).
    fn bend(&mut self, drag: &Drag, k: usize, at: Vec2) {
        let warp = matches!(drag.grab, Grab::WarpPoint(_));
        // a perspective handle follows the finger snapped with the magnet on
        let mut at = at;
        if !warp && self.xf.snapping {
            let density = self.viewport.density.max(1e-3);
            let targets = self.snap_targets_beside();
            let reach = SNAP_DISTANCE * density;
            if let Some((dx, t, _)) = Targets::nearest(&targets.xs, &[at.x], reach) {
                at.x += dx;
                self.xf.guides.push(guide_x(at.x, t, (at.y, at.y)));
            }
            if let Some((dy, t, _)) = Targets::nearest(&targets.ys, &[at.y], reach) {
                at.y += dy;
                self.xf.guides.push(guide_y(at.y, t, (at.x, at.x)));
            }
        }
        let Some(now) = self.bent_at(drag, at, warp) else { return };
        let delta = now - drag.grabbed;
        let mut d = drag.distortion;
        if warp {
            if let Some(o) = d.warp.offsets.get_mut(k) {
                *o = *o + delta;
            }
        } else {
            // a corner's handle moves its corner, a side's both corners of that side
            let handle = super::perspective_effect::HANDLES.get(k).copied().unwrap_or((0.0, 0.0));
            for c in super::perspective_effect::moved_by(handle) {
                if let Some(o) = d.perspective.offsets.get_mut(c) {
                    *o = *o + delta;
                }
            }
        }
        // a quad folding over itself or going flat isn't taken
        let quad = [0, 1, 3, 2].map(|i| d.perspective.corner(i));
        if !warp && (square_to_quad(quad).is_none() || !d.perspective.is_valid()) {
            self.changed();
            return;
        }
        self.set_bent(drag, d);
        self.changed();
    }

    /// The press ends: a drag becomes one undo step; a tap on the box opens its menu.
    pub(super) fn transform_end(&mut self) {
        if self.peg_pressing() {
            self.peg_end();
            return;
        }
        if self.warp_effect_pressing() {
            self.warp_effect_end();
            return;
        }
        if self.perspective_effect_pressing() {
            self.perspective_effect_end();
            return;
        }
        self.xf.knob_alone = false;
        let quick_since = |t: Option<f64>, now: Option<f64>| match (t, now) {
            (Some(a), Some(b)) => b - a < TAP_TIME,
            _ => true,
        };
        if let Some((from, time, moved)) = self.xf.pick.take() {
            if !moved && quick_since(time, self.pen_time) {
                self.pick_layer_at(from);
            }
            self.changed();
            return;
        }
        let Some(drag) = self.xf.drag.take() else { return };
        self.xf.guides.clear();
        self.xf.angle = None;
        let quick = quick_since(drag.time, self.pen_time);
        // a neighbour out of its pegs: written as it went, no undo step, no menu
        if drag.peg {
            self.changed();
            return;
        }
        if !drag.moved {
            let on_gizmo = !matches!(drag.grab, Grab::Move { on_box: false });
            if let Grab::PathKey(_) | Grab::PathKnob { .. } = drag.grab {
                if quick {
                    self.path_tap(drag.grab);
                }
            } else if quick && on_gizmo && (drag.points || drag.cut) {
                // on the points' box: a second tap soon after the first takes up the path tool
                let now = self.pen_time;
                let double =
                    matches!((self.xf.points_tap, now), (Some(a), Some(b)) if b >= a && b - a <= points::DOUBLE_TAP);
                if double {
                    self.xf.points_tap = None;
                    self.tap_tool(super::Tool::Path);
                } else {
                    self.xf.points_tap = now;
                    self.xf.menu = true;
                }
            } else if quick && on_gizmo {
                self.xf.menu = true;
            } else if quick {
                // a tap round the box drops what the selection lifted, and lets the selection go
                if self.has_selection() {
                    self.clear_selection();
                }
                // and picks the layer under it
                if self.xf.select_on_canvas {
                    self.pick_layer_at(drag.from);
                }
            }
            self.changed();
            return;
        }
        // lifted pixels wait to be dropped: nothing to record yet
        if drag.lift {
            self.changed();
            return;
        }
        if self.open_clip_changed_since(&drag.before.project) {
            self.recentre_after(drag.target);
            if drag.points
                && let Some((t, id)) = self.xf.points.as_ref().map(|b| (b.transform, b.layer))
            {
                self.points_settled(id);
                self.keep_points(t);
            }
            if drag.multi {
                self.recentre_multi();
                if let Some(t) = self.xf.multi.as_ref().map(|m| m.transform) {
                    self.keep_multi(t);
                }
            }
            self.record_step(Step::Transform, std::sync::Arc::unwrap_or_clone(drag.before));
            self.merging = None;
        }
        self.changed();
    }

    /// After target `t` was moved, turned or scaled: the groups holding it follow their content.
    fn recentre_after(&mut self, t: Option<Target>) {
        match t {
            Some(Target::Layer(i)) => {
                if let Some(id) = self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.id) {
                    self.recentre_holders(id);
                }
            }
            Some(Target::Row(i)) => {
                let gs = self.clip().map(|c| groups::ancestors(&c.layers, i)).unwrap_or_default();
                self.recentre_row_groups(&gs);
            }
            None => {}
        }
    }

    /// The press is called off: the layer goes back.
    pub(super) fn transform_cancel(&mut self) {
        self.peg_end();
        self.warp_effect_cancel();
        self.perspective_effect_cancel();
        self.xf.knob_alone = false;
        if let Some(drag) = self.xf.drag.take() {
            if drag.peg {
                self.apply_peg(&drag.was);
                self.xf.guides.clear();
                self.xf.angle = None;
                return;
            }
            if drag.lift {
                if let Some(lift) = self.sel.lift.as_mut() {
                    lift.transform = drag.was;
                    lift.distortion = drag.distortion;
                }
                self.xf.guides.clear();
                self.xf.angle = None;
                self.changed();
                return;
            }
            let chosen = self.current_drawing().and_then(|d| d.layers.get(self.selected_drawing_layer())).map(|l| l.id);
            let before = std::sync::Arc::unwrap_or_clone(drag.before);
            if drag.cut {
                // the cut, the selection and the copies made as they were
                self.xf.cut = before.boxes.0.clone();
                self.set_selection(before.selection.clone());
            }
            self.project = before.project;
            if let Some(k) = chosen.and_then(|id| self.current_drawing()?.layers.iter().position(|l| l.id == id)) {
                self.drawing_layer = k;
            }
            if drag.multi {
                self.keep_multi(drag.was);
            }
            if drag.points {
                self.keep_points(drag.was);
            }
            self.xf.guides.clear();
            self.xf.angle = None;
            self.changed();
        }
    }

    /// Bends by bones held while the transform tool is pressed (see
    /// `EffectCache::hold_bends`): whether that changed (let go, the held layers are bent again
    /// where they lie).
    pub(super) fn hold_bends(&mut self) -> bool {
        let hold = self.transform_pressing();
        let changed = self.effects.holds_bends() != hold;
        self.effects.hold_bends(hold);
        changed
    }

    pub(super) fn transform_pressing(&self) -> bool {
        self.xf.drag.is_some()
            || self.xf.pick.is_some()
            || self.peg_pressing()
            || self.warp_effect_pressing()
            || self.perspective_effect_pressing()
    }

    /// Settings' Select Layers on the Canvas: a tap of the transform tool off its box picks the
    /// layer drawn under it.
    pub fn set_select_on_canvas(&mut self, on: bool) {
        self.xf.select_on_canvas = on;
    }

    /// A tap of the transform tool at screen point `at`, off its box: the top shown layer whose
    /// box takes in the point, or a group it is in (see `canvas_pick`), is selected with its row
    /// (nothing changes outside every box).
    fn pick_layer_at(&mut self, at: Vec2) {
        let Some((row, drawing, index)) = self.layer_boxed_at(at) else { return };
        match self.tap_picks(row, drawing, index) {
            // a group of rows
            Some(super::canvas_pick::Entry::Row(r)) => self.select_layer(r),
            Some(super::canvas_pick::Entry::Layer(r, _, i)) => {
                if r == self.layer && i == self.selected_drawing_layer() {
                    return;
                }
                self.select_layer(r);
                self.select_drawing_layer(i);
            }
            None => {}
        }
    }

    /// The shown layer whose box (its content's bounds, where its transforms put them) holds
    /// screen point `at`, the top one first, with its row, drawing and place: a tap between a
    /// layer's strokes, inside its box, picks it too.
    fn layer_boxed_at(&self, at: Vec2) -> Option<(usize, Id, usize)> {
        let clip = self.clip()?;
        let p = self.view.to_screen().inverse()?.apply(at);
        let times = clip.row_times(self.frame);
        let mut cache = HashMap::new();
        for (r, (row, time)) in clip.layers.iter().zip(&times).enumerate() {
            let Some(time) = time.as_ref() else { continue };
            if groups::hidden_by(&clip.layers, r, |x| !x.visible) {
                continue;
            }
            let Some(d) = row.drawings.iter().find(|d| d.covers(time.frame)) else { continue };
            let local = i64::from(time.frame) - i64::from(d.start);
            for (i, l) in d.layers.iter().enumerate() {
                if l.is_group() || groups::hidden_by(&d.layers, i, |x: &DrawingLayer| !x.visible) {
                    continue;
                }
                let b = content_bounds(&mut cache, l);
                if b.is_empty() {
                    continue;
                }
                let world = self.effects.world(row, l, time, local, clip.fps, self.effects_shown());
                let Some(back) = world.inverse() else { continue };
                let q = back.apply(p);
                if q.x >= b.x0 as f32 && q.x <= b.x1 as f32 && q.y >= b.y0 as f32 && q.y <= b.y1 as f32 {
                    return Some((r, d.id, i));
                }
            }
        }
        None
    }

    /// The transform the press makes of the layer at screen point `at`.
    fn dragged(&mut self, drag: &Drag, at: Vec2, density: f32) -> Transform {
        let start = drag.start;
        let from_parent = drag.parent.inverse().unwrap_or(Affine::IDENTITY);
        let reach = SNAP_DISTANCE * density;
        let targets = match drag.target {
            _ if self.xf.snapping && drag.multi => {
                let skip = self.multi_skip();
                self.snap_targets(None, &skip)
            }
            _ if self.xf.snapping && drag.points => {
                let skip = self.points_skip();
                self.snap_targets(None, &skip)
            }
            _ if self.xf.snapping && drag.cut => {
                let skip = self.cut_skip();
                self.snap_targets(None, &skip)
            }
            Some(t) if self.xf.snapping => self.snap_targets(Some(t), &[]),
            _ if self.xf.snapping => self.snap_targets(None, &[]),
            _ => Targets::default(),
        };
        let pivot = start.pivot_point();
        let pivot_screen = drag.full.apply(pivot);
        match drag.grab {
            Grab::Move { .. } => {
                let mut shift = at - drag.from;
                if self.xf.snapping {
                    let corners: Vec<Vec2> =
                        (0..4).map(|i| drag.full.apply(handle_point(drag.bounds, i)) + shift).collect();
                    let [x0, y0, x1, y1] = aabb(&corners);
                    let xs = [x0, (x0 + x1) / 2.0, x1];
                    let ys = [y0, (y0 + y1) / 2.0, y1];
                    let across = Targets::nearest(&targets.xs, &xs, reach);
                    let down = Targets::nearest(&targets.ys, &ys, reach);
                    let (dx, dy) = (across.map_or(0.0, |s| s.0), down.map_or(0.0, |s| s.0));
                    shift = shift + Vec2::new(dx, dy);
                    if let Some((d, t, i)) = across {
                        let x = xs.get(i).copied().unwrap_or(0.0) + d;
                        self.xf.guides.push(guide_x(x, t, (y0 + dy, y1 + dy)));
                    }
                    if let Some((d, t, i)) = down {
                        let y = ys.get(i).copied().unwrap_or(0.0) + d;
                        self.xf.guides.push(guide_y(y, t, (x0 + dx, x1 + dx)));
                    }
                }
                // the shift in the parent's space
                let p = from_parent.apply(pivot_screen + shift);
                Transform { position: p, ..start }
            }
            Grab::Rotate => {
                let a0 = (drag.from - pivot_screen).y.atan2((drag.from - pivot_screen).x);
                let a1 = (at - pivot_screen).y.atan2((at - pivot_screen).x);
                // a mirrored view turns the other way
                let sign = if drag.parent.determinant() < 0.0 { -1.0 } else { 1.0 };
                let mut r = start.rotation + sign * wrapped(a1 - a0);
                if self.xf.snapping {
                    let snapped = (r / TURN_STEP).round() * TURN_STEP;
                    if (r - snapped).abs() <= TURN_SNAP {
                        r = snapped;
                    }
                }
                self.xf.angle = Some(r.to_degrees());
                Transform { rotation: r, ..start }
            }
            Grab::Pivot => {
                let mut q = at;
                if self.xf.snapping {
                    let mut targets = targets;
                    let corners: Vec<Vec2> = (0..4).map(|i| drag.full.apply(handle_point(drag.bounds, i))).collect();
                    targets.add_box(aabb(&corners));
                    if let Some((d, t, _)) = Targets::nearest(&targets.xs, &[q.x], reach) {
                        q.x += d;
                        self.xf.guides.push(guide_x(q.x, t, (q.y, q.y)));
                    }
                    if let Some((d, t, _)) = Targets::nearest(&targets.ys, &[q.y], reach) {
                        q.y += d;
                        self.xf.guides.push(guide_y(q.y, t, (q.x, q.x)));
                    }
                }
                let Some(inv) = drag.full.inverse() else { return start };
                Transform { auto_pivot: false, ..start.with_pivot(inv.apply(q)) }
            }
            Grab::Handle(i) => self.scaled(drag, i, at, &targets, reach),
            Grab::Corner(_) | Grab::WarpPoint(_) | Grab::PathKey(_) | Grab::PathKnob { .. } => start,
        }
    }

    /// The transform a drag of handle `i` to `at` makes: scaled about the pivot.
    fn scaled(&mut self, drag: &Drag, i: usize, at: Vec2, targets: &Targets, reach: f32) -> Transform {
        let start = drag.start;
        let anchor = drag.full.apply(start.pivot_point());
        let handle = drag.full.apply(handle_point(drag.bounds, i));
        let mut finger = handle + (at - drag.from);
        if self.xf.snapping {
            if let Some((d, t, _)) = Targets::nearest(&targets.xs, &[finger.x], reach) {
                finger.x += d;
                self.xf.guides.push(guide_x(finger.x, t, (finger.y, finger.y)));
            }
            if let Some((d, t, _)) = Targets::nearest(&targets.ys, &[finger.y], reach) {
                finger.y += d;
                self.xf.guides.push(guide_y(finger.y, t, (finger.x, finger.x)));
            }
        }
        let edge = i >= 4;
        match self.xf.scaling {
            ScalingMode::Uniform | ScalingMode::Perspective | ScalingMode::Warp => {
                let along = handle - anchor;
                let len2 = along.dot(along);
                if len2 <= 1e-6 {
                    return start;
                }
                let k = ((finger - anchor).dot(along) / len2).max(1e-3);
                Transform { scale: Vec2::new(start.scale.x * k, start.scale.y * k), ..start }
            }
            ScalingMode::Freeform => {
                // the layer's own axes on the screen
                let l = drag.full;
                let (ax, ay) = (
                    Vec2::new(l.a, l.b).normalized_or(Vec2::new(1.0, 0.0)),
                    Vec2::new(l.c, l.d).normalized_or(Vec2::new(0.0, 1.0)),
                );
                let (h, f) = (handle - anchor, finger - anchor);
                let factor = |axis: Vec2, other: Vec2| {
                    let den = h.dot(axis);
                    if den.abs() < h.dot(other).abs() / 200.0 || den.abs() < 1e-6 { 1.0 } else { f.dot(axis) / den }
                };
                let (mut kx, mut ky) = (factor(ax, ay), factor(ay, ax));
                if edge {
                    if i == 4 || i == 6 {
                        kx = 1.0;
                    } else {
                        ky = 1.0;
                    }
                }
                let keep = |s: f32, k: f32| {
                    let v = s * k;
                    if v.abs() < tooncraft_engine::transform::MIN_SCALE {
                        tooncraft_engine::transform::MIN_SCALE.copysign(v)
                    } else {
                        v
                    }
                };
                Transform { scale: Vec2::new(keep(start.scale.x, kx), keep(start.scale.y, ky)), ..start }
            }
        }
    }

    /// The boxes snapping pulls to beside the selected drawing layer: the canvas's and every other
    /// layer's showing on the frame.
    pub(crate) fn snap_targets_beside(&mut self) -> Targets {
        self.snap_targets(None, &[])
    }

    /// The boxes snapping pulls to (screen units): the canvas's, and those of every layer and group
    /// of layers showing on the frame but the target itself (what a group target holds stays; for
    /// lifted pixels, their layer is left out) and the layers `skip` names.
    fn snap_targets(&mut self, except: Option<Target>, skip: &[Id]) -> Targets {
        let mut t = Targets::default();
        let screen = self.view.to_screen();
        let (w, h) = self.canvas_size();
        let page: Vec<Vec2> = [(0.0, 0.0), (w as f32, 0.0), (w as f32, h as f32), (0.0, h as f32)]
            .iter()
            .map(|&(x, y)| screen.apply(Vec2::new(x, y)))
            .collect();
        t.add_box(aabb(&page));
        let (frame, fx, selected_row) = (self.frame, self.effects_shown(), self.layer);
        // the current drawing's layer left out
        let left_out = match except {
            Some(Target::Layer(i)) => Some(i),
            Some(Target::Row(_)) => None,
            None => Some(self.selected_drawing_layer()),
        };
        let cache = &mut self.xf.bounds;
        let Some(clip) = crate::editor::open_clip_of(&self.project, self.scene, self.entered.last().map(|e| e.clip))
        else {
            return t;
        };
        let shows = |k: usize| {
            !groups::hidden_by(&clip.layers, k, |r| !r.visible)
                && groups::ancestors(&clip.layers, k)
                    .into_iter()
                    .all(|g| clip.layers.get(g).is_some_and(|g| g.shows_on(frame)))
        };
        for (k, row) in clip.layers.iter().enumerate() {
            if row.is_group() || !shows(k) {
                continue;
            }
            let Some(d) = row.drawing_at(frame).and_then(|i| row.drawings.get(i)) else { continue };
            let local = i64::from(frame) - i64::from(d.start);
            for (j, l) in d.layers.iter().enumerate() {
                if groups::hidden_by(&d.layers, j, |l| !l.visible)
                    || (k == selected_row && left_out == Some(j))
                    || skip.contains(&l.id)
                {
                    continue;
                }
                let corners: Vec<Vec2> = if l.is_group() {
                    let Some([x0, y0, x1, y1]) = d.group_bounds(j, local, clip.fps, fx, |l| content_bounds(cache, l))
                    else {
                        continue;
                    };
                    let m = row.world_of(l, frame, local, clip.fps, false).then(screen);
                    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(|&(x, y)| m.apply(Vec2::new(x, y))).collect()
                } else {
                    let r = content_bounds(cache, l);
                    if r.is_empty() {
                        continue;
                    }
                    let b = mapped_bounds(row.world_of(l, frame, local, clip.fps, fx).then(screen), r);
                    vec![Vec2::new(b.x0 as f32, b.y0 as f32), Vec2::new(b.x1 as f32, b.y1 as f32)]
                };
                t.add_box(aabb(&corners));
            }
        }
        t
    }

    // ---- changing the transform ----

    /// Writes `new` over the target `t` (whose transform at the frame was `was`) through the
    /// keyframe rules, part by part: only the parts that changed. What a group holds follows it.
    fn set_target_transform(&mut self, t: Target, was: &Transform, new: &Transform) {
        let Some((id, _, _, local)) = self.target_parts(t) else { return };
        let (auto, first, easing) =
            (self.auto_keys && self.keyframe_mode, self.first_frame_key, self.default_easing.clone());
        let rule = Rule { local, auto, first, easing: &easing };
        match t {
            Target::Layer(_) => {
                if let Some(l) = self.current_drawing_mut().and_then(|d| d.layers.iter_mut().find(|l| l.id == id)) {
                    rule.apply(&mut l.transform, &mut l.keyframes, was, new);
                }
            }
            Target::Row(_) => {
                if let Some(r) = self.clip_mut().and_then(|c| c.layers.iter_mut().find(|r| r.id == id)) {
                    rule.apply(&mut r.transform, &mut r.keyframes, was, new);
                }
            }
        }
        if self.target_carries_others(t) {
            self.settle_groups();
        }
    }

    /// What the Properties panel's Transform card shows: the selected row when it is a group of
    /// rows, else the selected layer of the current drawing (none on an empty frame).
    fn card_target(&self) -> Option<Target> {
        let row = self.clip()?.layers.get(self.layer)?;
        if row.is_group() || row.is_camera() || row.is_transform_layer() {
            return Some(Target::Row(self.layer));
        }
        self.current_drawing()?;
        Some(Target::Layer(self.selected_drawing_layer()))
    }

    /// The Transform card's values for the selected layer (or group of rows) at the current frame
    /// (none on an empty frame).
    pub fn transform_values(&self) -> Option<TransformValues> {
        let (_, t) = self.target_now(self.card_target()?)?;
        let deg = t.rotation.to_degrees();
        let texts = vec![
            number_text(t.position.x, 1),
            number_text(t.position.y, 1),
            format!("{}°", number_text(deg, 1)),
            number_text(t.scale.x, 1),
            number_text(t.scale.y, 1),
        ];
        Some(TransformValues {
            x: t.position.x,
            y: t.position.y,
            rotation: deg,
            scale_x: t.scale.x,
            scale_y: t.scale.y,
            texts,
        })
    }

    /// Sets one of the Transform card's fields (degrees for the turn). One undo step.
    pub fn set_transform_field(&mut self, field: TransformField, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let Some(target) = self.card_target() else { return false };
        let Some((_, was)) = self.target_now(target) else { return false };
        let mut new = was;
        match field {
            TransformField::X => new.position.x = value,
            TransformField::Y => new.position.y = value,
            TransformField::Rotation => new.rotation = value.to_radians(),
            TransformField::ScaleX => new.scale.x = value,
            TransformField::ScaleY => new.scale.y = value,
        }
        if new == was {
            return false;
        }
        self.step(Step::Transform, |e| {
            let before = e.project.clone();
            e.set_target_transform(target, &was, &new);
            e.recentre_after(Some(target));
            e.project != before
        })
    }

    /// The arrow keys with the transform tool in hand: what its box holds, as a drag of it (the
    /// pixels lifted, everything selected, a path's points, what a selection cuts, a neighbour out
    /// of its pegs, else the selected layer, group or row; nothing hidden or locked, nothing while
    /// the frames play), moves `dx` across and `dy` down in pixels of the box's parent, the way the
    /// arrow points on a flipped canvas. One undo step (keyed as a drag keys); lifted pixels wait to
    /// be dropped, and a neighbour's pegs are no step.
    pub fn nudge(&mut self, dx: f32, dy: f32) -> bool {
        if self.tool != super::Tool::Pointer || !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let (across, upright) = self.flip;
        let d = Vec2::new(if across { -dx } else { dx }, if upright { -dy } else { dy });
        // (a drag under way starts each move again from its press: a key's move would be lost)
        // (nor with the tool put down or the gradient tool standing in: no box shows)
        if self.playing() || self.transform_pressing() || self.tool_resting() || self.gradient_tool_on() {
            return false;
        }
        let Some(f) = self.framed() else { return false };
        let was = f.was;
        let new = Transform { position: was.position + d, ..was };
        if new == was {
            return false;
        }
        if f.peg {
            self.apply_peg(&new);
            return true;
        }
        if f.lift {
            let Some(lift) = self.sel.lift.as_mut() else { return false };
            lift.transform = Transform { position: lift.transform.position + d, ..lift.transform };
            self.changed();
            return true;
        }
        if f.multi {
            return self.step(Step::Transform, |e| {
                e.apply_multi(&was, &new, false);
                e.recentre_multi();
                e.keep_multi(new);
                true
            });
        }
        if f.points {
            let Some(id) = self.xf.points.as_ref().map(|b| b.layer) else { return false };
            return self.step(Step::Transform, |e| {
                e.apply_points(&was, &new, false);
                e.points_settled(id);
                e.keep_points(new);
                true
            });
        }
        if f.cut {
            let dist = self.xf.cut.as_ref().map(|c| c.distortion).unwrap_or_default();
            return self.step(Step::Transform, |e| e.apply_cut(new, dist));
        }
        let Some(target) = f.target else { return false };
        self.step(Step::Transform, |e| {
            let before = e.project.clone();
            e.set_target_transform(target, &was, &new);
            e.recentre_after(Some(target));
            e.project != before
        })
    }

    /// Flips the target across (or up and down) on the screen, about its pivot: mirrored across the
    /// screen's upright (or level) line through the pivot, which stays put: one of its scales turned
    /// round and its turn mirrored with it. One undo step.
    pub fn flip_layer(&mut self, horizontally: bool) -> bool {
        if self.peg_edited().is_some() {
            return self.flip_peg(horizontally);
        }
        if self.lift_target().is_some() {
            // lifted pixels flip about their box's middle (their temporary pivot while it is on)
            let temporary = self.sel.temporary_pivot.then_some(self.sel.pivot).flatten();
            let Some(lift) = self.ensure_lift() else { return false };
            let about = temporary.unwrap_or(lift.middle());
            let mut t = lift.transform.with_pivot(about);
            if horizontally {
                t.scale.x = -t.scale.x;
            } else {
                t.scale.y = -t.scale.y;
            }
            if let Some(lift) = self.sel.lift.as_mut() {
                lift.transform = t;
            }
            self.changed();
            return true;
        }
        if self.multi_parts().is_some() {
            return self.flip_several(horizontally);
        }
        if self.transforms_points() {
            return self.flip_points(horizontally);
        }
        if self.transforms_cut() {
            return self.flip_cut(horizontally);
        }
        let Some(target) = self.transform_target() else { return false };
        let Some((_, pivot)) = self.target_box(target) else { return false };
        let Some((parent, _)) = self.target_maps(target) else { return false };
        let Some((id, plain, _, _)) = self.target_parts(target) else { return false };
        let had_pivot = plain.pivot.is_some();
        let Some((_, now)) = self.target_now(target) else { return false };
        let was = Transform { pivot: Some(pivot), ..now };
        let new = flipped(was, parent, horizontally);
        self.step(Step::Flip, |e| {
            if !had_pivot {
                // the pivot the flip turns about stays
                match target {
                    Target::Layer(_) => {
                        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.iter_mut().find(|l| l.id == id))
                        {
                            l.transform = l.transform.with_pivot(pivot);
                        }
                    }
                    Target::Row(_) => {
                        if let Some(r) = e.clip_mut().and_then(|c| c.layers.iter_mut().find(|r| r.id == id)) {
                            r.transform = r.transform.with_pivot(pivot);
                        }
                    }
                }
            }
            e.set_target_transform(target, &was, &new);
            e.recentre_after(Some(target));
            true
        })
    }

    // ---- the menu ----

    /// The transform menu while it is open: it points at the pivot (or the canvas area's middle
    /// when the pivot is off the screen).
    pub fn transform_menu(&mut self) -> Option<TransformMenu> {
        // the path tool's point menus come the same way
        if self.tool == super::Tool::Path {
            return self.point_menu();
        }
        // and so does the bone tool's
        if self.tool == super::Tool::Bone {
            return self.bone_menu();
        }
        if self.tool != super::Tool::Pointer || self.playing() {
            return None;
        }
        // a Warp effect's point's depth menu
        if let Some(menu) = self.warp_depth_menu() {
            return Some(menu);
        }
        // the motion path's menus: on the picked key, or on one of its knobs
        if self.xf.path_menu.is_some() {
            let f = self.framed()?;
            return self.path_menu(f.target?);
        }
        if !self.xf.menu {
            return None;
        }
        let gizmo = self.transform_gizmo()?;
        let density = self.viewport.density.max(1e-3);
        let f = self.framed()?;
        let vp = self.viewport;
        let [left, top, right, bottom] = vp.insets;
        let centre = GizmoPoint {
            x: (left + (vp.width - left - right) / 2.0) / density,
            y: (top + (vp.height - top - bottom) / 2.0) / density,
        };
        let pivot_point = {
            let p = f.full.apply(f.pivot);
            GizmoPoint { x: p.x / density, y: p.y / density }
        };
        let on_screen = pivot_point.x >= left / density
            && pivot_point.x <= (vp.width - right) / density
            && pivot_point.y >= top / density
            && pivot_point.y <= (vp.height - bottom) / density;
        let anchor = if on_screen { gizmo.pivot.unwrap_or(pivot_point) } else { centre };
        if f.lift {
            let pivot = TransformMenuItem {
                action: TransformAction::ToggleTemporaryPivot,
                label: if self.sel.temporary_pivot { "Disable Pivot" } else { "Enable Pivot" }.to_owned(),
            };
            let duplicate = TransformMenuItem { action: TransformAction::Duplicate, label: "Duplicate".to_owned() };
            let groups = vec![vec![pivot], vec![duplicate]];
            return Some(TransformMenu { x: anchor.x, y: anchor.y, width: MENU_WIDTH, groups });
        }
        // a path layer's selected points, or paths cut along the selection: their temporary pivot,
        // and Edit Bones on a rigged layer
        if f.points || f.cut {
            let pivot = TransformMenuItem {
                action: TransformAction::ToggleTemporaryPivot,
                label: if self.sel.temporary_pivot { "Disable Pivot" } else { "Enable Pivot" }.to_owned(),
            };
            let mut groups = vec![vec![pivot]];
            if self.bones_to_edit().is_some() {
                let bones = TransformMenuItem { action: TransformAction::EditBones, label: "Edit Bones".to_owned() };
                groups.push(vec![bones]);
            }
            return Some(TransformMenu { x: anchor.x, y: anchor.y, width: MENU_WIDTH, groups });
        }
        // several things: their temporary pivot (while the handles scale), and Duplicate
        if f.multi {
            let pivot = TransformMenuItem {
                action: TransformAction::ToggleTemporaryPivot,
                label: if self.sel.temporary_pivot { "Disable Pivot" } else { "Enable Pivot" }.to_owned(),
            };
            let duplicate = TransformMenuItem { action: TransformAction::Duplicate, label: "Duplicate".to_owned() };
            let mut groups = vec![vec![duplicate]];
            if !self.xf.scaling.bends() {
                groups.insert(0, vec![pivot]);
            }
            return Some(TransformMenu { x: anchor.x, y: anchor.y, width: MENU_WIDTH, groups });
        }
        let target = f.target?;
        let item = |action, label: &str| TransformMenuItem { action, label: label.to_owned() };
        let mut first = vec![item(
            TransformAction::TogglePivotEditing,
            if self.xf.pivot_editing { "Disable Pivot Editing" } else { "Enable Pivot Editing" },
        )];
        if self.resettable(target) {
            first.push(item(TransformAction::ResetTransform, "Reset Transform"));
        }
        let mut second = vec![item(TransformAction::Duplicate, "Duplicate")];
        if self.merge_offered(target) {
            second.push(item(TransformAction::MergeDown, "Merge Down"));
        }
        let mut groups = vec![first, second];
        if self.group_entry(target).is_some() {
            groups.push(vec![item(TransformAction::EnterGroup, "Enter Group")]);
        }
        if matches!(target, Target::Layer(i) if self.is_symbol_layer(i)) {
            groups.push(vec![item(TransformAction::EditClip, "Edit Clip")]);
        }
        if matches!(target, Target::Layer(_) | Target::Row(_)) && self.bones_to_edit().is_some() {
            groups.push(vec![item(TransformAction::EditBones, "Edit Bones")]);
        }
        Some(TransformMenu { x: anchor.x, y: anchor.y, width: MENU_WIDTH, groups })
    }

    pub fn close_transform_menu(&mut self) {
        if std::mem::replace(&mut self.xf.menu, false)
            | self.xf.path_menu.take().is_some()
            | self.close_point_menu()
            | self.close_bone_menu()
            | self.close_warp_menu()
        {
            self.changed();
        }
    }

    /// Does what the transform menu's `action` says, and closes the menu.
    pub fn transform_action(&mut self, action: TransformAction) -> bool {
        if self.tool == super::Tool::Path {
            let done = self.point_action(action);
            self.close_transform_menu();
            return done;
        }
        if self.tool == super::Tool::Bone {
            let done = self.bone_action(action);
            self.close_transform_menu();
            return done;
        }
        if matches!(action, TransformAction::WarpFront | TransformAction::WarpMiddle | TransformAction::WarpBack) {
            let done = self.warp_depth_action(action);
            self.close_transform_menu();
            return done;
        }
        let path_menu = self.xf.path_menu;
        self.close_transform_menu();
        match action {
            TransformAction::PathCorner
            | TransformAction::PathSymmetric
            | TransformAction::PathAsymmetric
            | TransformAction::PathDisconnected
            | TransformAction::PathDelete
            | TransformAction::KnobDelete => {
                let target = self.framed().and_then(|f| f.target);
                match (target, path_menu) {
                    (Some(t), Some(m)) => self.path_action(t, m, action),
                    _ => false,
                }
            }
            TransformAction::TogglePivotEditing => {
                self.set_pivot_editing(!self.xf.pivot_editing);
                true
            }
            TransformAction::ToggleTemporaryPivot => {
                self.set_temporary_pivot(!self.sel.temporary_pivot);
                true
            }
            TransformAction::ResetTransform => self.reset_transform(),
            TransformAction::Duplicate => match self.transform_target() {
                // several things: the selected layer and those selected beside it
                _ if self.transforms_several() => {
                    let i = self.selected_drawing_layer();
                    self.duplicate_chosen(super::LayerList::DrawingLayers, i)
                }
                Some(Target::Row(i)) => self.duplicate_layer(i),
                _ => {
                    let i = self.selected_drawing_layer();
                    self.duplicate_drawing_layer(i)
                }
            },
            TransformAction::MergeDown => {
                let i = self.selected_drawing_layer();
                self.merge_down(i)
            }
            TransformAction::EnterGroup => self.enter_group(),
            TransformAction::EditClip => {
                let i = self.selected_drawing_layer();
                self.edit_clip(i)
            }
            TransformAction::EditBones => self.edit_bones(),
            // the Warp effect's depth menu was answered above
            TransformAction::WarpFront | TransformAction::WarpMiddle | TransformAction::WarpBack => false,
            TransformAction::PathOpen
            | TransformAction::PathClose
            | TransformAction::BonePositionEditing
            | TransformAction::BoneScaleEditing
            | TransformAction::BoneEditBinding
            | TransformAction::BoneResetBinding
            | TransformAction::BoneDelete
            | TransformAction::BoneBindRow
            | TransformAction::BoneBindLayer
            | TransformAction::BoneBindCancel => false,
        }
    }

    /// Whether the menu offers Merge Down for `t`: a layer of the current drawing other than its
    /// bottom one at the top level, that merges with the one under it.
    fn merge_offered(&self, t: Target) -> bool {
        let Target::Layer(i) = t else { return false };
        let Some(d) = self.current_drawing() else { return false };
        let bottom = d.layers.iter().rposition(|l| l.depth == 0);
        bottom != Some(i) && super::merges_down(&d.layers, i)
    }

    /// Whether Reset Transform is offered for `t`: a pixel layer moved, turned, scaled or keyed.
    fn resettable(&self, t: Target) -> bool {
        let Target::Layer(i) = t else { return false };
        let Some(l) = self.current_drawing().and_then(|d| d.layers.get(i)) else { return false };
        let keyed = CHANNELS.iter().any(|c| l.keyframes.channel(c).is_some());
        l.is_pixel() && (keyed || !l.transform.is_identity())
    }

    /// The entry Enter Group picks in group `t`: the bottom one right inside it (none for an empty
    /// group or a layer).
    fn group_entry(&self, t: Target) -> Option<Target> {
        match t {
            Target::Layer(g) => {
                let d = self.current_drawing()?;
                d.layers.get(g).filter(|l| l.is_group())?;
                groups::children(&d.layers, g).last().map(|&i| Target::Layer(i))
            }
            Target::Row(g) => {
                let c = self.clip()?;
                c.layers.get(g).filter(|r| r.is_group())?;
                groups::children(&c.layers, g).last().map(|&i| Target::Row(i))
            }
        }
    }

    /// Enter Group (the transform menu, with a group chosen): the bottom layer or row right inside
    /// it becomes the chosen one (a folded group stays folded). No undo step.
    pub fn enter_group(&mut self) -> bool {
        let Some(target) = self.transform_target() else { return false };
        match self.group_entry(target) {
            Some(Target::Layer(i)) => {
                // the layers selected beside it stay
                let kept = std::mem::take(&mut self.secondary_layers);
                self.select_drawing_layer(i);
                self.secondary_layers = kept;
                self.tidy_secondary();
            }
            Some(Target::Row(i)) => self.select_layer(i),
            None => return false,
        }
        true
    }

    /// Reset Transform: the selected layer back where its content was drawn, its transform's keys
    /// gone, its pivot following its content again. One undo step.
    pub fn reset_transform(&mut self) -> bool {
        let i = self.selected_drawing_layer();
        self.edit_drawing_layer(Step::TransformReset, i, |l| {
            let before = (l.transform, l.keyframes.clone());
            l.transform = Transform::default();
            l.keyframes.channels.retain(|c| !CHANNELS.contains(&c.id.as_str()));
            l.settle_pivot();
            (l.transform, l.keyframes.clone()) != before
        })
    }
}

/// How an edit of the transform lands: a key at `local` where the property has keys or keyframe
/// mode adds them (`auto`), with the first-frame key `first` asks for; else the plain value.
pub(super) struct Rule<'a> {
    pub(super) local: i64,
    pub(super) auto: bool,
    pub(super) first: bool,
    pub(super) easing: &'a tooncraft_engine::easing::Easing,
}

impl Rule<'_> {
    fn keyed(&self, k: &Keyframes, channel: &str) -> bool {
        k.channel(channel).is_some() || self.auto
    }

    /// Sets `channel` of the transform `t` with keys `k` (an entry's) to `v`.
    fn float(
        &self,
        t: &mut Transform,
        k: &mut Keyframes,
        channel: &str,
        v: f32,
        set: impl FnOnce(&mut Transform, f32),
    ) {
        if self.keyed(k, channel) {
            let base = self.first.then(|| value_of(t, 1.0, k, channel, 0)).flatten();
            key(k, channel, self.local, KeyValue::Float(v), self.easing, base);
        } else {
            set(t, v);
        }
    }

    /// A move: the position channel (keeping a key's motion path handles), or across and down
    /// where only those are keyed, or the plain position.
    fn position(&self, t: &mut Transform, k: &mut Keyframes, p: Vec2) {
        // Position X and Position Y kept apart (Expand X and Y), even while they have no keys
        if super::keys::position_split(k) {
            self.float(t, k, keyframes::POSITION_X, p.x, |t, v| t.position.x = v);
            self.float(t, k, keyframes::POSITION_Y, p.y, |t, v| t.position.y = v);
            return;
        }
        if self.keyed(k, keyframes::POSITION) {
            let (inward, outward) = match value_of(t, 1.0, k, keyframes::POSITION, self.local) {
                Some(KeyValue::Point { inward, outward, .. }) => (inward, outward),
                _ => (Vec2::ZERO, Vec2::ZERO),
            };
            let base = self.first.then(|| value_of(t, 1.0, k, keyframes::POSITION, 0)).flatten();
            let value = KeyValue::Point { at: p, inward, outward };
            key(k, keyframes::POSITION, self.local, value, self.easing, base);
        } else {
            t.position = p;
        }
    }

    /// Writes `new` over the transform `t` with keys `k` (which showed `was` at the frame), part
    /// by part: only the parts that changed.
    pub(super) fn apply(&self, t: &mut Transform, k: &mut Keyframes, was: &Transform, new: &Transform) {
        if new.pivot != was.pivot || new.auto_pivot != was.auto_pivot {
            // the pivot is never keyed
            t.pivot = new.pivot;
            t.auto_pivot = new.auto_pivot;
        }
        if new.position != was.position {
            self.position(t, k, new.position);
        }
        if new.rotation != was.rotation {
            self.float(t, k, keyframes::ROTATION, new.rotation, |t, v| t.rotation = v);
        }
        if new.scale.x != was.scale.x {
            self.float(t, k, keyframes::SCALE_X, new.scale.x, |t, v| t.scale.x = v);
        }
        if new.scale.y != was.scale.y {
            self.float(t, k, keyframes::SCALE_Y, new.scale.y, |t, v| t.scale.y = v);
        }
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::keyframes::{POSITION, ROTATION, SCALE_X};
    use tooncraft_engine::project::Project;

    use super::*;
    use crate::editor::{Editor, Tool, Viewport};

    /// An editor on a 200 × 100 canvas shown 1:1 at the screen's top left, with a square painted
    /// at (40..60, 40..60) on frame 1 of a drawing ten frames long.
    fn editor() -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
        let black: Vec<u8> = [0, 0, 0, 255].repeat(20 * 20);
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(40, 40, 20, 20, &black);
            l.settle_pivot();
        }
        for _ in 0..9 {
            e.extend_drawing();
        }
        e.tap_tool(Tool::Pointer);
        e
    }

    fn layer(e: &Editor) -> &DrawingLayer {
        &e.current_drawing().unwrap().layers[0]
    }

    fn drag(e: &mut Editor, from: Vec2, to: Vec2) {
        assert!(e.stroke_begin(from, 1.0));
        e.stroke_to(from.lerp(to, 0.5), 1.0);
        e.stroke_to(to, 1.0);
        e.stroke_end();
    }

    /// A drag inside a symbol clip of a project holding hundreds of clips (a Library imported),
    /// on a 2312 × 1479 canvas showing 38 pictures, the symbol list held elsewhere too (as a
    /// frame's pictures hold it): each move puts back and changes the open clip alone, every other
    /// clip still the one the held list has, so a move costs little (here a median under 1 ms and
    /// none over 20 ms, a debug build on a loaded machine); the drag is one undo step.
    #[test]
    fn a_drag_inside_a_symbol_among_hundreds_of_clips_copies_no_other_clip() {
        let mut e = Editor::new(Project::new("t", 2312, 1479, 24));
        e.set_viewport(Viewport { width: 2400.0, height: 1600.0, density: 1.0, insets: [0.0; 4] });
        let square: Vec<u8> = [0, 0, 0, 255].repeat(200 * 200);
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(100, 100, 200, 200, &square);
            l.settle_pivot();
        }
        e.tap_tool(Tool::Pointer);
        e.set_transform_snapping(false);
        e.set_pixel_edit_switching(false);
        let id = e.current_drawing_id().unwrap();
        assert!(e.create_symbol_from_drawing(0, id));
        // 37 more pictures in the clip, 38 in all
        for k in 0..37u32 {
            let mut row = e.project.new_animation_layer(&format!("P{k}"));
            let mut d = e.project.new_drawing(1, 1);
            d.layers[0].pixels.paste(400 + 50 * k as i32, 300 + 25 * k as i32, 200, 200, &square);
            row.drawings = vec![d];
            e.project.symbols[0].clip.layers.push(row);
        }
        // 400 more clips, each three rows of four drawings (what copying them whole cost)
        for i in 0..400 {
            let rows = (0..3)
                .map(|r| {
                    let mut row = e.project.new_animation_layer(&format!("R{r}"));
                    row.drawings = (0..4).map(|k| e.project.new_drawing(1 + k * 2, 2)).collect();
                    row
                })
                .collect();
            e.project.new_symbol(&format!("C{i}"), (200, 100), 24, rows);
        }
        assert!(e.edit_clip(0));
        e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
        let held = e.project.symbols.clone();
        let open = e.open_symbol().unwrap();
        let place = |e: &Editor| layer(e).transform.matrix().apply(Vec2::new(200.0, 200.0));
        let start = place(&e);
        let (from, to) = (Vec2::new(200.0, 200.0), Vec2::new(260.0, 230.0));
        assert!(e.stroke_begin(from, 1.0));
        let mut times = Vec::new();
        for k in 1..=60 {
            let t = std::time::Instant::now();
            e.stroke_to(from.lerp(to, k as f32 / 60.0), 1.0);
            times.push(t.elapsed());
            // every other clip is still the held list's: none copied
            assert!(
                e.project.symbols.iter().zip(held.iter()).all(|(a, b)| a.clip.id == open || a.clip.shares(&b.clip)),
                "a clip copied at move {k}"
            );
        }
        e.stroke_end();
        times.sort();
        println!(
            "moves inside a symbol of 38 pictures among 401 clips, 2312 × 1479: median {:?}, slowest {:?}",
            times[30], times[59]
        );
        assert!(times[30] < std::time::Duration::from_millis(1), "{:?}", times[30]);
        assert!(times[59] < std::time::Duration::from_millis(20), "{:?}", times[59]);
        assert_eq!(place(&e), start + (to - from));
        assert!(e.project.symbols.iter().zip(held.iter()).all(|(a, b)| a.clip.id == open || a.clip.shares(&b.clip)));
        e.undo();
        assert_eq!(place(&e), start);
    }

    #[test]
    fn the_transform_tool_frames_and_moves_the_camera() {
        let mut e = editor();
        assert!(e.add_camera());
        e.tap_tool(Tool::Pointer);
        // the box is the camera's rectangle (the canvas, shown 1:1)
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.corners[0], g.corners[2]), (GizmoPoint { x: 0.0, y: 0.0 }, GizmoPoint { x: 200.0, y: 100.0 }));
        // a drag inside moves it; the drawing stays
        let before = layer_at(&e, 1).transform;
        drag(&mut e, Vec2::new(100.0, 50.0), Vec2::new(130.0, 60.0));
        let row = &e.clip().unwrap().layers[0];
        assert_eq!(row.transform.position, Vec2::new(130.0, 60.0));
        assert_eq!(layer_at(&e, 1).transform, before);
        // the Transform card shows it
        assert_eq!(e.transform_values().map(|v| (v.x, v.y)), Some((130.0, 60.0)));
    }

    fn layer_at(e: &Editor, row: usize) -> &DrawingLayer {
        &e.clip().unwrap().layers[row].drawings[0].layers[0]
    }

    #[test]
    fn the_gizmo_frames_the_content_with_its_handles_and_pivot() {
        let mut e = editor();
        let g = e.transform_gizmo().unwrap();
        assert_eq!(g.corners[0], GizmoPoint { x: 40.0, y: 40.0 });
        assert_eq!(g.corners[2], GizmoPoint { x: 60.0, y: 60.0 });
        // a 20-unit box: no edge handles, no pivot shown (it sits inside)
        assert_eq!(g.handles.len(), 4);
        assert_eq!(g.pivot, None);
        // the stem leaves the bottom middle (the pivot is the middle), the handle 50 below
        assert_eq!(g.stem, GizmoPoint { x: 50.0, y: 60.0 });
        assert_eq!(g.rotation, GizmoPoint { x: 50.0, y: 110.0 });
        // zoomed in four times: edges and pivot show
        e.view = tooncraft_engine::view::View::from_affine(Affine::scale(4.0));
        let g = e.transform_gizmo().unwrap();
        assert_eq!(g.handles.len(), 8);
        assert_eq!(g.pivot, Some(GizmoPoint { x: 200.0, y: 200.0 }));
        // no gizmo for another tool
        e.tap_tool(Tool::Brush);
        assert!(e.transform_gizmo().is_none());
    }

    #[test]
    fn dragging_the_box_moves_the_layer_in_one_undo_step_and_snaps_to_the_canvas() {
        let mut e = editor();
        e.set_transform_snapping(false);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(80.0, 45.0));
        let t = layer(&e).transform;
        assert_eq!(t.position, Vec2::new(80.0, 45.0));
        assert_eq!(t.pivot, Some(Vec2::new(50.0, 50.0)));
        assert!(layer(&e).keyframes.channels.is_empty());
        e.undo();
        assert_eq!(layer(&e).transform.position, Vec2::new(50.0, 50.0));
        // snapping: the box's left edge (40 + 57 = 97) pulls to the canvas's middle (100)
        e.set_transform_snapping(true);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(107.0, 50.0));
        assert_eq!(layer(&e).transform.position, Vec2::new(110.0, 50.0));
    }

    #[test]
    fn handles_scale_and_the_rotation_handle_turns_about_the_pivot() {
        let mut e = editor();
        e.set_transform_snapping(false);
        // the bottom right corner (60, 60) dragged to (70, 70): twice as large, both ways
        drag(&mut e, Vec2::new(60.0, 60.0), Vec2::new(70.0, 70.0));
        let t = layer(&e).transform;
        assert!((t.scale.x - 2.0).abs() < 1e-4 && (t.scale.y - 2.0).abs() < 1e-4, "{t:?}");
        assert_eq!(t.position, Vec2::new(50.0, 50.0));
        e.undo();
        // freeform: the corner to (70, 55) doubles across and halves down
        assert!(e.set_scaling_mode(ScalingMode::Freeform));
        drag(&mut e, Vec2::new(60.0, 60.0), Vec2::new(70.0, 55.0));
        let t = layer(&e).transform;
        assert!((t.scale.x - 2.0).abs() < 1e-4 && (t.scale.y - 0.5).abs() < 1e-4, "{t:?}");
        e.undo();
        // the rotation handle (50, 110) round to (-10, 50): a quarter turn clockwise
        drag(&mut e, Vec2::new(50.0, 110.0), Vec2::new(-10.0, 50.0));
        let r = layer(&e).transform.rotation;
        assert!((r - std::f32::consts::FRAC_PI_2).abs() < 1e-4, "{r}");
        // with snapping, nearly an eighth of a turn becomes one
        e.undo();
        e.set_transform_snapping(true);
        let a = std::f32::consts::FRAC_PI_4 + 0.05;
        drag(&mut e, Vec2::new(50.0, 110.0), Vec2::new(50.0 - 60.0 * a.sin(), 50.0 + 60.0 * a.cos()));
        assert!((layer(&e).transform.rotation - std::f32::consts::FRAC_PI_4).abs() < 1e-5);
    }

    #[test]
    fn a_tap_opens_the_menu_and_reset_puts_the_layer_back() {
        let mut e = editor();
        assert!(e.stroke_begin(Vec2::new(50.0, 50.0), 1.0));
        e.stroke_end();
        let menu = e.transform_menu().unwrap();
        let labels: Vec<&str> = menu.groups.iter().flatten().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Enable Pivot Editing", "Duplicate"]);
        assert!(e.transform_action(TransformAction::TogglePivotEditing));
        assert!(e.pivot_editing() && e.transform_menu().is_none());
        // turned by the card, then reset
        assert!(e.set_transform_field(TransformField::Rotation, 30.0));
        assert!((layer(&e).transform.rotation - 30f32.to_radians()).abs() < 1e-6);
        assert_eq!(e.transform_values().unwrap().texts[2], "30°");
        assert!(e.reset_transform());
        assert!(layer(&e).transform.is_identity());
        assert_eq!(layer(&e).transform.pivot, Some(Vec2::new(50.0, 50.0)));
    }

    #[test]
    fn a_tap_off_the_box_picks_the_layer_drawn_under_it() {
        let tap = |e: &mut Editor, at: Vec2| {
            assert!(e.stroke_begin(at, 1.0));
            e.stroke_end();
        };
        let mut e = editor();
        // a layer above with a red square at 120..140, selected
        assert!(e.add_drawing_layer());
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(120, 40, 20, 20, &[255, 0, 0, 255].repeat(400));
            l.settle_pivot();
        }
        e.tap_tool(Tool::Pointer);
        assert_eq!(e.selected_drawing_layer(), 0);
        // a tap on the black square, off the red one's box: the layer under it
        tap(&mut e, Vec2::new(50.0, 50.0));
        assert_eq!(e.selected_drawing_layer(), 1);
        assert!(e.transform_menu().is_none());
        // a tap where nothing is drawn changes nothing
        tap(&mut e, Vec2::new(10.0, 95.0));
        assert_eq!(e.selected_drawing_layer(), 1);
        // back to the red one; a tap on its box then opens the menu
        tap(&mut e, Vec2::new(130.0, 50.0));
        assert_eq!(e.selected_drawing_layer(), 0);
        tap(&mut e, Vec2::new(130.0, 50.0));
        assert!(e.transform_menu().is_some());
        e.close_transform_menu();
        // with an empty layer selected (no box), a tap still picks
        assert!(e.add_drawing_layer());
        e.tap_tool(Tool::Pointer);
        assert_eq!(e.selected_drawing_layer(), 0);
        tap(&mut e, Vec2::new(50.0, 50.0));
        assert_eq!(e.selected_drawing_layer(), 2);
        // a press that moves is no tap
        drag(&mut e, Vec2::new(130.0, 50.0), Vec2::new(170.0, 50.0));
        assert_eq!(e.selected_drawing_layer(), 2);
        // Settings' switch off: nothing is picked
        e.set_select_on_canvas(false);
        tap(&mut e, Vec2::new(130.0, 50.0));
        assert_eq!(e.selected_drawing_layer(), 2);
    }

    #[test]
    fn a_tap_inside_another_layers_box_picks_it_where_it_has_no_ink() {
        let tap = |e: &mut Editor, at: Vec2| {
            assert!(e.stroke_begin(at, 1.0));
            e.stroke_end();
        };
        let mut e = editor();
        // the bottom layer: its square at 40..60 and a dot at 90..92, so its box is 40..92
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(90, 90, 2, 2, &[0, 0, 0, 255].repeat(4));
        }
        // a layer above with a red square at 120..140, selected
        assert!(e.add_drawing_layer());
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
            l.pixels.paste(120, 40, 20, 20, &[255, 0, 0, 255].repeat(400));
            l.settle_pivot();
        }
        e.tap_tool(Tool::Pointer);
        assert_eq!(e.selected_drawing_layer(), 0);
        // between the square and the dot, nothing drawn there: inside the bottom layer's box
        tap(&mut e, Vec2::new(75.0, 75.0));
        assert_eq!(e.selected_drawing_layer(), 1);
        // back on the red one; then just outside the bottom layer's box: nothing changes
        tap(&mut e, Vec2::new(130.0, 50.0));
        assert_eq!(e.selected_drawing_layer(), 0);
        tap(&mut e, Vec2::new(95.0, 95.0));
        assert_eq!(e.selected_drawing_layer(), 0);
    }

    #[test]
    fn in_keyframe_mode_changes_key_with_a_first_frame_key() {
        let mut e = editor();
        e.set_transform_snapping(false);
        e.set_keyframe_mode(true);
        e.go_to_frame(5);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(90.0, 50.0));
        let l = layer(&e);
        assert_eq!(l.transform.position, Vec2::new(50.0, 50.0));
        let pos = l.keyframes.channel(POSITION).unwrap();
        assert_eq!(pos.keys.iter().map(|k| k.frame).collect::<Vec<_>>(), [0, 4]);
        assert_eq!(pos.point_at(2), Some(Vec2::new(70.0, 50.0)));
        // the card's rotation keys too; its value at frame 5
        assert!(e.set_transform_field(TransformField::Rotation, 90.0));
        assert!(layer(&e).keyframes.channel(ROTATION).is_some());
        // out of keyframe mode, a keyed property still keys; an unkeyed one changes plainly
        e.set_keyframe_mode(false);
        e.go_to_frame(8);
        assert!(e.set_transform_field(TransformField::X, 10.0));
        assert_eq!(layer(&e).keyframes.channel(POSITION).unwrap().keys.len(), 3);
        assert!(e.set_transform_field(TransformField::ScaleX, 2.0));
        assert!(layer(&e).keyframes.channel(SCALE_X).is_none());
        assert_eq!(layer(&e).transform.scale.x, 2.0);
    }

    /// Position, turn and scale as the keys have them `local` frames into the drawing.
    fn keyed_at(e: &Editor, local: i64) -> Vec<Option<KeyValue>> {
        let k = &layer(e).keyframes;
        [POSITION, ROTATION, SCALE_X]
            .iter()
            .map(|c| k.channel(c)?.keys.iter().find(|k| k.frame == local).map(|k| k.value.clone()))
            .collect()
    }

    #[test]
    fn a_drag_held_while_the_frame_jumps_keys_the_frame_it_was_made_on() {
        type Jump = fn(&mut Editor);
        let jumps: [(Jump, &str); 2] =
            [(Editor::fast_reverse, "fast reverse"), (|e| e.go_to_frame(1), "a frame picked")];
        for (jump, name) in jumps {
            for part in 0..3 {
                let mut e = editor();
                e.set_transform_snapping(false);
                e.set_keyframe_mode(true);
                // position, turn and scale keyed on the first and the last frame
                e.go_to_frame(10);
                assert!(e.set_transform_field(TransformField::X, 130.0));
                assert!(e.set_transform_field(TransformField::Rotation, 1.0));
                assert!(e.set_transform_field(TransformField::ScaleX, 3.0));
                let (first, last) = (keyed_at(&e, 0), keyed_at(&e, 9));
                assert!(first.iter().chain(&last).all(Option::is_some));
                let g = e.transform_gizmo().unwrap();
                let from = match part {
                    0 => Vec2::new(143.0, 51.0),
                    1 => Vec2::new(g.rotation.x, g.rotation.y),
                    _ => Vec2::new(g.handles[0].x, g.handles[0].y),
                };
                assert!(e.stroke_begin(from, 1.0));
                e.stroke_to(from + Vec2::new(-10.0, 20.0), 1.0);
                e.stroke_to(from + Vec2::new(-20.0, 30.0), 1.0);
                let there = keyed_at(&e, 9);
                assert_ne!(there, last, "part {part} dragged");
                // the frame jumps with the finger still down and moving
                jump(&mut e);
                assert_eq!(e.frame(), 1);
                e.stroke_to(from + Vec2::new(-21.0, 31.0), 1.0);
                e.stroke_end();
                assert_eq!(keyed_at(&e, 0), first, "part {part}, {name}: the first frame's keys");
                assert_eq!(keyed_at(&e, 9), there, "part {part}, {name}: the last frame's keys");
                assert!(e.undo());
                assert_eq!((keyed_at(&e, 0), keyed_at(&e, 9)), (first, last), "part {part}, {name}: one step");
            }
        }
    }

    #[test]
    fn a_press_while_the_frames_play_moves_and_keys_nothing() {
        let mut e = editor();
        e.set_keyframe_mode(true);
        e.go_to_frame(10);
        assert!(e.set_transform_field(TransformField::X, 90.0));
        let before = layer(&e).keyframes.clone();
        e.play_pause(0.0);
        assert!(e.playing() && e.transform_gizmo().is_none());
        assert!(!e.stroke_begin(Vec2::new(50.0, 50.0), 1.0));
        e.stroke_to(Vec2::new(70.0, 80.0), 1.0);
        e.tick(3.0 / 24.0);
        e.stroke_to(Vec2::new(90.0, 80.0), 1.0);
        e.stroke_end();
        assert_eq!(layer(&e).keyframes, before);
    }

    #[test]
    fn strokes_on_a_moved_layer_land_in_its_own_pixels() {
        let mut e = editor();
        e.set_transform_snapping(false);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(150.0, 50.0));
        e.tap_tool(Tool::Brush);
        // a dot at the canvas's (150, 80) lands at the layer's (50, 80)
        assert!(e.stroke_begin(Vec2::new(150.0, 80.0), 1.0));
        e.stroke_end();
        let l = layer(&e);
        assert!(l.pixels.pixel(50, 80)[3] > 0);
        assert_eq!(l.pixels.pixel(150, 80)[3], 0);
        // the pipette finds the square where it shows, and the paper where it was
        assert_eq!(e.sample(Vec2::new(150.0, 50.0)), Some(tooncraft_engine::colour::Rgba::BLACK));
        assert_eq!(e.sample(Vec2::new(50.0, 50.0)), Some(tooncraft_engine::colour::Rgba::WHITE));
        let frame = e.frame_layers();
        assert_eq!(frame.leaves().last().unwrap().transform, [1.0, 0.0, 0.0, 1.0, 100.0, 0.0]);
    }

    #[test]
    fn flips_turn_the_scale_round_about_the_pivot() {
        let mut e = editor();
        assert!(e.flip_layer(true));
        let t = layer(&e).transform;
        assert_eq!(t.scale, Vec2::new(-1.0, 1.0));
        assert_eq!(t.matrix().apply(Vec2::new(40.0, 45.0)), Vec2::new(60.0, 45.0));
        assert!(e.flip_layer(false));
        assert_eq!(layer(&e).transform.scale, Vec2::new(-1.0, -1.0));
    }

    #[test]
    fn numbers_show_as_the_card_shows_them() {
        assert_eq!(number_text(656.0, 1), "656");
        assert_eq!(number_text(626.5, 1), "626.5");
        assert_eq!(number_text(1.0, 2), "1");
        assert_eq!(number_text(-0.0001, 1), "0");
        assert_eq!(number_text(0.126, 2), "0.13");
        // as typed on the iPad (2026-11-25): X -1858.25 showed "-1858.2", Scale X 0.25 "0.2"
        // (one decimal, ties to even, no thousands' mark), Y 499 "499"
        assert_eq!(number_text(-1858.25, 1), "-1858.2");
        assert_eq!(number_text(0.25, 1), "0.2");
        assert_eq!(number_text(858.12, 1), "858.1");
        assert_eq!(number_text(1234.56, 1), "1234.6");
    }

    #[test]
    fn every_transform_field_shows_one_decimal() {
        let mut e = editor();
        assert!(e.set_transform_field(TransformField::ScaleX, 0.25));
        assert!(e.set_transform_field(TransformField::X, 858.125));
        let texts = e.transform_values().unwrap().texts;
        assert_eq!((texts[0].as_str(), texts[3].as_str(), texts[4].as_str()), ("858.1", "0.2", "1"));
    }

    // ---- groups ----

    use crate::editor::multi::DropOn;
    use crate::editor::reorder::LayerList;

    /// [`editor`] with the square's layer moved into a new group of layers, the group chosen.
    fn grouped() -> Editor {
        let mut e = editor();
        assert!(e.add_layer_group());
        let (id, group) = (e.current_drawing().unwrap().layers[1].id, e.current_drawing().unwrap().layers[0].id);
        assert_eq!(e.move_entries(LayerList::DrawingLayers, &[id], DropOn::Into(group)), Ok(true));
        e.select_drawing_layer(0);
        e
    }

    fn group(e: &Editor) -> &DrawingLayer {
        &e.current_drawing().unwrap().layers[0]
    }

    /// The menu a tap at `at` opens: its sections' labels.
    fn labels(e: &mut Editor, at: Vec2) -> Vec<Vec<String>> {
        assert!(e.stroke_begin(at, 1.0));
        e.stroke_end();
        let m = e.transform_menu().unwrap();
        m.groups.iter().map(|g| g.iter().map(|i| i.label.clone()).collect()).collect()
    }

    #[test]
    fn a_group_of_layers_moves_as_one_round_what_it_holds() {
        let mut e = grouped();
        // a new group's pivot sits on the canvas's corner until what it holds sets it
        let fresh = e.project.new_layer_group("Group");
        assert_eq!(fresh.transform.pivot, Some(Vec2::ZERO));
        // moving the square in brought the pivot to its middle, nothing moved
        let t = group(&e).transform;
        assert_eq!((t.pivot, t.position), (Some(Vec2::new(50.0, 50.0)), Vec2::new(50.0, 50.0)));
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.corners[0], g.corners[2]), (GizmoPoint { x: 40.0, y: 40.0 }, GizmoPoint { x: 60.0, y: 60.0 }));
        // dragged: the group moves, what it holds keeps its own transform and follows
        e.set_transform_snapping(false);
        let steps = e.history.len();
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(80.0, 45.0));
        assert_eq!(e.history.len(), steps + 1);
        assert_eq!(group(&e).transform.position, Vec2::new(80.0, 45.0));
        assert!(e.current_drawing().unwrap().layers[1].transform.is_identity());
        assert_eq!(e.drawing_layer_world(1).unwrap().apply(Vec2::new(40.0, 40.0)), Vec2::new(70.0, 35.0));
        // turned by the card: about its pivot, the box turning with it
        assert!(e.set_transform_field(TransformField::Rotation, 90.0));
        let g = e.transform_gizmo().unwrap();
        assert!((g.corners[0].x - 90.0).abs() < 1e-3 && (g.corners[0].y - 35.0).abs() < 1e-3, "{:?}", g.corners[0]);
        assert!(e.undo() && e.undo());
        assert_eq!(group(&e).transform.position, Vec2::new(50.0, 50.0));
    }

    #[test]
    fn a_group_s_menu_enters_it_at_its_bottom_layer_and_offers_no_reset() {
        let mut e = grouped();
        // a second layer in the group, above the square
        assert!(e.add_drawing_layer());
        assert_eq!(e.selected_drawing_layer(), 1);
        e.select_drawing_layer(0);
        e.set_transform_snapping(false);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(60.0, 50.0));
        // moved, but no Reset Transform for a group; Enter Group in a section of its own
        let menu = labels(&mut e, Vec2::new(60.0, 50.0));
        assert_eq!(menu, [vec!["Enable Pivot Editing"], vec!["Duplicate"], vec!["Enter Group"]]);
        // folded, it stays folded; the bottom layer inside is chosen; no undo step
        assert!(e.set_group_collapsed(LayerList::DrawingLayers, 0, true));
        let steps = e.history.len();
        assert!(e.transform_action(TransformAction::EnterGroup));
        assert_eq!(e.selected_drawing_layer(), 2);
        assert!(group(&e).group.unwrap().collapsed);
        assert_eq!(e.history.len(), steps);
        let menu = labels(&mut e, Vec2::new(60.0, 50.0)).concat();
        assert!(!menu.contains(&"Enter Group".to_owned()));
    }

    #[test]
    fn merge_down_is_offered_above_a_layer_beside_it() {
        let mut e = editor();
        assert!(e.add_drawing_layer());
        e.tap_tool(Tool::Brush);
        assert!(e.stroke_begin(Vec2::new(120.0, 50.0), 1.0));
        e.stroke_to(Vec2::new(130.0, 50.0), 1.0);
        e.stroke_end();
        e.tap_tool(Tool::Pointer);
        assert_eq!(labels(&mut e, Vec2::new(125.0, 50.0))[1], ["Duplicate", "Merge Down"]);
        assert!(e.transform_action(TransformAction::MergeDown));
        assert_eq!(e.current_drawing().unwrap().layers.len(), 1);
        // the bottom layer: none
        assert_eq!(labels(&mut e, Vec2::new(50.0, 50.0))[1], ["Duplicate"]);
    }

    #[test]
    fn an_empty_group_has_no_box_and_hidden_members_still_count() {
        let mut e = editor();
        assert!(e.add_layer_group());
        assert!(e.transform_gizmo().is_none());
        let mut e = grouped();
        assert!(e.set_drawing_layer_visible(1, false));
        let g = e.transform_gizmo().unwrap();
        assert_eq!(g.corners[2], GizmoPoint { x: 60.0, y: 60.0 });
        // a locked member doesn't stop the group; a locked group has no box
        assert!(e.set_drawing_layer_locked(1, true));
        assert!(e.transform_gizmo().is_some());
        assert!(e.set_drawing_layer_locked(0, true));
        assert!(e.transform_gizmo().is_none());
    }

    #[test]
    fn snapping_pulls_a_group_back_to_where_its_layers_were() {
        let mut e = grouped();
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(53.0, 51.0));
        assert_eq!(group(&e).transform.position, Vec2::new(50.0, 50.0));
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(70.0, 50.0));
        assert_eq!(group(&e).transform.position, Vec2::new(70.0, 50.0));
    }

    #[test]
    fn painting_in_a_group_brings_its_pivot_to_the_middle_of_what_it_holds() {
        let mut e = grouped();
        e.select_drawing_layer(1);
        e.tap_tool(Tool::Brush);
        assert!(e.stroke_begin(Vec2::new(150.0, 80.0), 1.0));
        e.stroke_to(Vec2::new(160.0, 85.0), 1.0);
        e.stroke_end();
        let d = e.current_drawing().unwrap();
        let b = d.group_bounds(0, 0, 24, false, |l| l.pixels.painted_bounds()).unwrap();
        let t = group(&e).transform;
        assert_eq!(t.pivot, Some(Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)));
        assert_eq!(t.position, t.pivot.unwrap());
        // keyed, it stays where it is
        e.tap_tool(Tool::Pointer);
        e.select_drawing_layer(0);
        e.set_keyframe_mode(true);
        e.set_transform_snapping(false);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(70.0, 50.0));
        e.set_keyframe_mode(false);
        let pivot = group(&e).transform.pivot;
        e.select_drawing_layer(1);
        e.tap_tool(Tool::Brush);
        assert!(e.stroke_begin(Vec2::new(10.0, 10.0), 1.0));
        e.stroke_end();
        assert_eq!(group(&e).transform.pivot, pivot);
    }

    #[test]
    fn a_group_of_rows_moves_its_rows_and_keys_on_scene_frames() {
        let mut e = editor();
        assert!(e.add_row_group());
        assert!(e.property_tabs().is_empty());
        // a new group of rows turns about the canvas's middle
        let row = |e: &Editor, i: usize| e.clip().unwrap().layers[i].clone();
        assert_eq!(row(&e, 0).transform.pivot, Some(Vec2::new(100.0, 50.0)));
        let (id, group) = (row(&e, 1).id, row(&e, 0).id);
        assert_eq!(e.move_entries(LayerList::Rows, &[id], DropOn::Into(group)), Ok(true));
        assert_eq!(row(&e, 0).transform.pivot, Some(Vec2::new(50.0, 50.0)));
        e.select_layer(0);
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.corners[0], g.corners[2]), (GizmoPoint { x: 40.0, y: 40.0 }, GizmoPoint { x: 60.0, y: 60.0 }));
        // keyed at frame 5: the key on scene frame 5 (4 from 0), and on the first
        e.set_keyframe_mode(true);
        e.set_transform_snapping(false);
        e.go_to_frame(5);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(70.0, 50.0));
        let keys = row(&e, 0).keyframes.channel(POSITION).map(|c| c.keys.iter().map(|k| k.frame).collect::<Vec<_>>());
        assert_eq!(keys, Some(vec![0, 4]));
        assert_eq!(e.transform_values().unwrap().x, 70.0);
        e.select_layer(1);
        assert_eq!(e.drawing_layer_world(0).unwrap().apply(Vec2::new(40.0, 40.0)), Vec2::new(60.0, 40.0));
        // its menu (the motion path's keys, which cover the small box, hidden): no Merge Down; Enter
        // Group picks the row inside
        e.select_layer(0);
        e.set_motion_path(false);
        let menu = labels(&mut e, Vec2::new(70.0, 50.0));
        assert_eq!(menu, [vec!["Enable Pivot Editing"], vec!["Duplicate"], vec!["Enter Group"]]);
        assert!(e.transform_action(TransformAction::EnterGroup));
        assert_eq!(e.selected_layer(), 1);
        assert_eq!(e.property_tabs(), ["Pixel Layer", "Animation Layer"]);
    }

    #[test]
    fn the_motion_path_runs_from_the_first_position_key_to_the_last() {
        let mut e = editor();
        e.set_keyframe_mode(true);
        e.set_transform_snapping(false);
        e.go_to_frame(3);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(60.0, 50.0));
        // keys on frames 1 and 3
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.path.len(), g.path_keys.len()), (3, 2));
        // moved by a press beside the keys (on a key it would move that key)
        e.go_to_frame(6);
        drag(&mut e, Vec2::new(60.0, 75.0), Vec2::new(60.0, 95.0));
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.path.len(), g.path_keys.len()), (6, 3));
        assert_eq!(g.path[5], GizmoPoint { x: 60.0, y: 70.0 });
        // one key alone draws none
        let mut e = editor();
        e.set_keyframe_mode(true);
        e.set_keyframe_settings(true, false);
        e.set_transform_snapping(false);
        e.go_to_frame(3);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(60.0, 50.0));
        assert!(e.transform_gizmo().unwrap().path.is_empty());
    }

    #[test]
    fn a_flip_mirrors_a_turned_layer_on_the_screen_about_its_pivot() {
        let mut e = editor();
        assert!(e.set_transform_field(TransformField::Rotation, 30.0));
        let old = layer(&e).transform.matrix();
        assert!(e.flip_layer(true));
        let t = layer(&e).transform;
        assert!((t.rotation + 30f32.to_radians()).abs() < 1e-5);
        assert_eq!(t.scale, Vec2::new(-1.0, 1.0));
        for q in [Vec2::new(40.0, 40.0), Vec2::new(60.0, 45.0)] {
            let (a, b) = (old.apply(q), t.matrix().apply(q));
            assert!((b.x - (100.0 - a.x)).abs() < 1e-3 && (b.y - a.y).abs() < 1e-3, "{a:?} {b:?}");
        }
    }
}
