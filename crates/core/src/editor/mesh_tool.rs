//! The mesh tool: laying, cutting and moving the points of the Mesh effect the Effects card has
//! selected (on the selected drawing layer or its row). While such a mesh is selected the left bar
//! holds back, add, cut and transform.
//!
//! In add mode a tap puts a point where it lands and the triangles are laid again (the canvas then
//! shows the layer without its effects, and drags do nothing). In cut mode a tap takes away the
//! point nearest it (within reach), and a drag cuts away every triangle it passes over (the points
//! no triangle uses any more going too). In transform mode a drag takes the point nearest where it
//! went down (within reach) to the finger: while effects show it keys the point at the frame
//! (always, keyframe mode or not); with effects hidden it moves where the point rests, and the
//! triangles are laid again when it ends. Each press is one undo step.

use crate::editor::Step;
use tooncraft_engine::effects::EffectKind;
use tooncraft_engine::effects::mesh::{self, Mesh};
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::keyframes::{KeyValue, Keyframes};
use tooncraft_engine::project::Id;

use super::transform::{GizmoLine, GizmoPoint};
use super::{Editor, Snapshot, Tool};

/// What a press of the mesh tool does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum MeshMode {
    /// A tap adds a point.
    #[default]
    Add,
    /// A tap takes a point away, a drag cuts triangles away.
    Cut,
    /// A drag moves a point.
    Transform,
}

impl MeshMode {
    /// Its number as the app keeps it.
    pub fn raw(self) -> u32 {
        match self {
            MeshMode::Add => 0,
            MeshMode::Cut => 1,
            MeshMode::Transform => 2,
        }
    }

    pub fn from_raw(v: u32) -> MeshMode {
        match v {
            1 => MeshMode::Cut,
            2 => MeshMode::Transform,
            _ => MeshMode::Add,
        }
    }
}

/// The left bar while a mesh is selected: back, then add, cut and transform, and which is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MeshBar {
    pub add: bool,
    pub cut: bool,
    pub transform: bool,
}

/// What the mesh tool shows over the canvas, in interface units: every triangle's edges (an edge
/// two triangles share twice), drawn first in `halo` at `halo_width` then in `line` at
/// `line_width` over that, and the points (as the transform tool's handles, `point` across, the one
/// being dragged `dragged_point` across).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MeshGizmo {
    pub edges: Vec<GizmoLine>,
    pub points: Vec<GizmoPoint>,
    pub dragged: Option<u32>,
    pub halo: u32,
    pub halo_width: f32,
    pub line: u32,
    pub line_width: f32,
    pub point: f32,
    pub dragged_point: f32,
}

/// A press reaches a point this near it (interface units).
pub const REACH: f32 = 30.0;
/// The edges: white two units wide under the mesh colour half a unit wide.
pub const HALO: u32 = 0xFFFFFF;
pub const HALO_WIDTH: f32 = 2.0;
pub const LINE: u32 = 0x4D9DBF;
pub const LINE_WIDTH: f32 = 0.5;
/// The points' handles, and the one being dragged.
pub const POINT: f32 = 10.0;
pub const DRAGGED_POINT: f32 = 20.0;
/// A press moving this far (interface units) is a drag.
const TAP_SLOP: f32 = 10.0;

/// Where the mesh the tool works on is: on the selected drawing layer, or (`row`) its row; the
/// effect's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MeshHost {
    pub row: bool,
    pub effect: Id,
}

/// A press of the mesh tool under way.
#[derive(Clone, Debug)]
struct MeshPress {
    /// Where it went down (screen pixels) and whether it has moved off.
    at: Vec2,
    moved: bool,
    before: Snapshot,
    changed: bool,
    /// Transform mode: the point it took.
    point: Option<usize>,
    /// Cut mode: where the finger was last (the layer's space).
    last: Vec2,
}

/// The mesh tool's mode and its press.
#[derive(Clone, Debug, Default)]
pub(crate) struct MeshToolState {
    pub mode: MeshMode,
    press: Option<MeshPress>,
}

/// The place bend `bend` takes to `p` (both the layer's space), found by Newton's steps from
/// `from` (where the point is keyed now: the finger starts on it): the bend is smooth, and near
/// a bone's turn and move, so a few steps land within a thousandth of a pixel. `p` itself if the
/// bend can't be followed back.
fn unbent(bend: &tooncraft_engine::bones::bind::Bend, p: Vec2, from: Vec2) -> Vec2 {
    let at = |q: Vec2| bend.point(q).unwrap_or(q);
    let mut q = from;
    for _ in 0..16 {
        let off = at(q) - p;
        if off.length() < 1e-3 {
            return q;
        }
        // the bend's slope round `q`, across and down
        let h = 0.5;
        let dx = (at(q + Vec2::new(h, 0.0)) - at(q - Vec2::new(h, 0.0))) * (0.5 / h);
        let dy = (at(q + Vec2::new(0.0, h)) - at(q - Vec2::new(0.0, h))) * (0.5 / h);
        let det = dx.x * dy.y - dy.x * dx.y;
        let step = if det.abs() > 1e-6 {
            Vec2::new((dy.y * off.x - dy.x * off.y) / det, (dx.x * off.y - dx.y * off.x) / det)
        } else {
            off
        };
        q = q - step;
        if !q.is_finite() {
            return p;
        }
    }
    if (at(q) - p).length() < 0.5 { q } else { p }
}

impl Editor {
    // ---- the mesh ----

    /// The mesh the Effects card has selected on the layer shown (the selected drawing layer's,
    /// else its row's).
    pub(crate) fn mesh_host(&self) -> Option<MeshHost> {
        let id = self.effect_pick?;
        let holds = |row: bool| {
            self.effect_list(row).is_some_and(|l| l.iter().any(|e| e.id == id && matches!(e.kind, EffectKind::Mesh(_))))
        };
        [false, true].into_iter().find(|&row| holds(row)).map(|row| MeshHost { row, effect: id })
    }

    fn mesh_of(&self, host: MeshHost) -> Option<(&Mesh, &Keyframes, bool)> {
        let e = self.effect_list(host.row)?.iter().find(|e| e.id == host.effect)?;
        match &e.kind {
            EffectKind::Mesh(m) => Some((m, &e.keyframes, e.visible)),
            _ => None,
        }
    }

    /// Changes the mesh and its keys by `f`; whether `f` changed something.
    fn edit_mesh(&mut self, host: MeshHost, f: impl FnOnce(&mut Mesh, &mut Keyframes) -> bool) -> bool {
        let Some(e) = self.effect_list_mut(host.row).and_then(|l| l.iter_mut().find(|e| e.id == host.effect)) else {
            return false;
        };
        match &mut e.kind {
            EffectKind::Mesh(m) => f(m, &mut e.keyframes),
            _ => false,
        }
    }

    /// Whether effects show on the canvas (and the tools work on what they make: posed bones,
    /// moved mesh points, Noise and Spin on transforms): always while playing (playback draws them
    /// whatever the FX switch says, as exports do); else the FX switch on and the tool in hand one
    /// that works with them (see [`Editor::tool_shows_effects`]).
    pub(crate) fn effects_shown(&self) -> bool {
        self.playing() || (self.effects_enabled && (self.tool_resting() || self.tool_shows_effects()))
    }

    /// Whether the tool in hand works with effects shown: the transform tool (but not on a
    /// selection's pixels), the pipette, the bone tool moving bones and the mesh tool cutting or
    /// moving points; the brushes, the eraser, the smudge, the fill, the selection, text and path
    /// tools and the bone and mesh tools' add modes show the layers as they are.
    pub(crate) fn tool_shows_effects(&self) -> bool {
        match self.tool {
            Tool::Pointer => self.lift_target().is_none(),
            Tool::Pipette => true,
            Tool::Bone => self.bt.mode == super::bone_tool::BoneMode::Transform,
            Tool::Mesh => self.mt.mode != MeshMode::Add,
            Tool::Selection | Tool::Brush | Tool::Eraser | Tool::Smudge | Tool::Fill | Tool::Text | Tool::Path => false,
        }
    }

    /// The map from the mesh's space (its layer's own) to the screen.
    fn mesh_to_screen(&self, host: MeshHost) -> Option<Affine> {
        let world = if host.row {
            let row = self.clip()?.layers.get(self.layer)?;
            if row.is_group() {
                row.group_matrix_at(self.frame, self.effects_shown())
            } else {
                row.parents_at_frame(self.frame, self.effects_shown())
            }
        } else {
            self.drawing_layer_world(self.selected_drawing_layer())?
        };
        Some(world.then(self.view.to_screen()))
    }

    /// Where the mesh's points show as the tool shows them (the layer's space): at the frame while
    /// effects show (their keys, then the bones moving them), else where they rest.
    fn mesh_points_shown(&self, host: MeshHost) -> Option<Vec<Vec2>> {
        let (m, keys, _) = self.mesh_of(host)?;
        if !self.effects_shown() {
            return Some(m.points.clone());
        }
        let shown = m.shown(keys, self.effect_frame(host.row));
        Some(self.mesh_bent_by_bones(host).map_or(shown.clone(), |bend| bend.mesh_points(&shown)))
    }

    /// The bend the bones reaching the mesh's layer put on its points (a drawing layer's mesh only).
    fn mesh_bent_by_bones(&self, host: MeshHost) -> Option<tooncraft_engine::bones::bind::Bend> {
        use tooncraft_engine::bones::bind::InScene;
        if host.row {
            return None;
        }
        let clip = self.clip()?;
        let times = clip.row_times(self.frame);
        let drawing = self.current_drawing()?;
        let layer = self.selected_drawing_layer();
        let at = InScene { clip, times: &times, row: self.layer, drawing, layer };
        let (_, bend) = at.effect_bend(&self.project.file, host.effect)?;
        bend.in_space(self.drawing_layer_world(layer)?)
    }

    /// Whether the mesh's layer can be worked on: it and its row shown and unlocked.
    fn mesh_editable(&self, host: MeshHost) -> bool {
        let Some(row) = self.clip().and_then(|c| c.layers.get(self.layer)) else { return false };
        if row.locked || !row.visible {
            return false;
        }
        host.row
            || self
                .current_drawing()
                .and_then(|d| d.layers.get(self.selected_drawing_layer()))
                .is_some_and(|l| !l.locked && l.visible)
    }

    // ---- the left bar ----

    /// The left bar's mesh tools, while a mesh is selected.
    pub fn mesh_bar(&self) -> Option<MeshBar> {
        // (playing past the mesh's drawing leaves the bar as it is)
        if !(self.tool == Tool::Mesh && self.playing() && self.picked_effect_is_for(Tool::Mesh)) {
            self.mesh_host()?;
        }
        let on = |m: MeshMode| self.tool == Tool::Mesh && self.mt.mode == m;
        Some(MeshBar { add: on(MeshMode::Add), cut: on(MeshMode::Cut), transform: on(MeshMode::Transform) })
    }

    /// Picks the mesh tool in `mode`.
    pub fn pick_mesh_mode(&mut self, mode: MeshMode) {
        if self.mesh_host().is_none() {
            return;
        }
        self.pick_tool(Tool::Mesh);
        self.mt.mode = mode;
        self.changed();
    }

    /// The mesh bar's back button: the mesh let go, the transform tool picked.
    pub fn mesh_back(&mut self) {
        self.set_effect_pick(None);
        self.pick_tool(Tool::Pointer);
        self.changed();
    }

    pub fn mesh_mode(&self) -> MeshMode {
        self.mt.mode
    }

    /// An effect was selected (or added): a rig picks the bone tool, a mesh the mesh tool, a warp
    /// the transform tool in Warp mode, a perspective in Perspective mode.
    pub(super) fn effect_tool_picked(&mut self) {
        self.rig_picked();
        self.mesh_picked();
        self.warp_picked();
        self.perspective_picked();
    }

    /// A mesh was selected: the mesh tool picked, in add mode while it has under three points, else
    /// in transform mode.
    pub(super) fn mesh_picked(&mut self) {
        let Some(host) = self.mesh_host() else { return };
        let few = self.mesh_of(host).is_none_or(|(m, _, _)| m.points.len() < 3);
        self.mt.mode = if few { MeshMode::Add } else { MeshMode::Transform };
        self.pick_tool(Tool::Mesh);
    }

    // ---- the gizmo ----

    /// What the mesh tool shows over the canvas (none unless it is in hand on a shown mesh).
    pub fn mesh_gizmo(&self) -> Option<MeshGizmo> {
        if self.tool != Tool::Mesh || self.playing() {
            return None;
        }
        let host = self.mesh_host()?;
        let (m, _, visible) = self.mesh_of(host)?;
        if !visible {
            return None;
        }
        let density = self.viewport.density.max(1e-3);
        let to = self.mesh_to_screen(host)?;
        let shown = self.mesh_points_shown(host)?;
        let pt = |p: Vec2| {
            let s = to.apply(p);
            GizmoPoint { x: s.x / density, y: s.y / density }
        };
        let screen: Vec<GizmoPoint> = shown.iter().map(|p| pt(*p)).collect();
        let mut edges = Vec::new();
        for t in m.triangles() {
            let [a, b, c] = t.map(|i| screen.get(i).copied());
            let (Some(a), Some(b), Some(c)) = (a, b, c) else { continue };
            for (p, q) in [(a, b), (b, c), (c, a)] {
                edges.push(GizmoLine { x0: p.x, y0: p.y, x1: q.x, y1: q.y });
            }
        }
        let dragged =
            self.mt.press.as_ref().filter(|p| p.moved).and_then(|p| p.point).and_then(|i| u32::try_from(i).ok());
        Some(MeshGizmo {
            edges,
            points: screen,
            dragged,
            halo: HALO,
            halo_width: HALO_WIDTH,
            line: LINE,
            line_width: LINE_WIDTH,
            point: POINT,
            dragged_point: DRAGGED_POINT,
        })
    }

    // ---- presses ----

    pub(super) fn mesh_pressing(&self) -> bool {
        self.mt.press.is_some()
    }

    /// Whether the tool's press holds one of the mesh's points (Transform mode).
    pub(super) fn mesh_point_held(&self) -> bool {
        self.mt.press.as_ref().is_some_and(|p| p.point.is_some())
    }

    /// The point nearest screen point `at` within reach (where the tool shows the points).
    fn mesh_point_at(&self, host: MeshHost, at: Vec2) -> Option<usize> {
        let to = self.mesh_to_screen(host)?;
        let shown = self.mesh_points_shown(host)?;
        let screen: Vec<Vec2> = shown.iter().map(|p| to.apply(*p)).collect();
        Mesh::nearest(&screen, at, REACH * self.reach_density())
    }

    /// The mesh tool goes down at screen point `at`. False when there's nothing to work on.
    pub(super) fn mesh_begin(&mut self, at: Vec2) -> bool {
        let Some(host) = self.mesh_host() else { return false };
        if self.playing() || !self.mesh_editable(host) {
            return false;
        }
        let Some(back) = self.mesh_to_screen(host).and_then(Affine::inverse) else { return false };
        let point = match self.mt.mode {
            MeshMode::Transform => self.mesh_point_at(host, at),
            _ => None,
        };
        self.mt.press =
            Some(MeshPress { at, moved: false, before: self.snapshot(), changed: false, point, last: back.apply(at) });
        self.changed();
        true
    }

    /// The press goes on to screen point `at`: a cut stroke cuts what it passes over, a point
    /// taken in transform mode follows the finger.
    pub(super) fn mesh_to(&mut self, at: Vec2) {
        let density = self.viewport.density.max(1e-3);
        let Some(host) = self.mesh_host() else { return };
        let Some(back) = self.mesh_to_screen(host).and_then(Affine::inverse) else { return };
        let Some(press) = self.mt.press.as_mut() else { return };
        if !press.moved && at.distance(press.at) < TAP_SLOP * density {
            return;
        }
        press.moved = true;
        // drags do nothing in add mode (nor are they taps)
        if self.mt.mode == MeshMode::Add {
            return;
        }
        let (from, point) = (press.last, press.point);
        let now = back.apply(at);
        if !now.is_finite() {
            return;
        }
        let changed = match self.mt.mode {
            MeshMode::Cut => {
                let shown = self.mesh_points_shown(host).unwrap_or_default();
                self.edit_mesh(host, |m, keys| m.cut(keys, &shown, from, now))
            }
            MeshMode::Transform => match point {
                Some(i) => self.move_mesh_point(host, i, now),
                None => false,
            },
            MeshMode::Add => false,
        };
        if let Some(press) = self.mt.press.as_mut() {
            press.last = now;
            press.changed |= changed;
        }
        self.changed();
    }

    /// Point `i` taken to `p` (the layer's space): keyed at the frame while effects show (a first
    /// key on the first frame holding where it rests, as Settings says), else where it rests. While
    /// bones bend the mesh it is keyed where their bend takes it to `p`, so it shows under the finger.
    fn move_mesh_point(&mut self, host: MeshHost, i: usize, p: Vec2) -> bool {
        let local = self.effect_frame(host.row);
        let shown = self.effects_shown();
        let first = self.first_frame_key;
        let easing = self.default_easing.clone();
        let p = match (shown, self.mesh_bent_by_bones(host)) {
            (true, Some(bend)) => {
                let keyed = self.mesh_of(host).and_then(|(m, keys, _)| m.shown(keys, local).get(i).copied());
                unbent(&bend, p, keyed.unwrap_or(p))
            }
            _ => p,
        };
        self.edit_mesh(host, |m, keys| {
            let Some(rest) = m.points.get(i).copied() else { return false };
            if !shown {
                let moved = rest != p;
                if let Some(slot) = m.points.get_mut(i) {
                    *slot = p;
                }
                return moved;
            }
            let before = keys.clone();
            for (x, v, base) in [(true, p.x, rest.x), (false, p.y, rest.y)] {
                let base = first.then_some(KeyValue::Float(base));
                super::keys::key(keys, &mesh::channel(x, i), local, KeyValue::Float(v), &easing, base);
            }
            *keys != before
        })
    }

    /// The press ends: a tap adds a point (add mode) or takes the nearest away (cut mode); a drag
    /// of a resting point lays the triangles again. Anything it changed becomes one undo step.
    pub(super) fn mesh_end(&mut self) {
        let Some(press) = self.mt.press.take() else { return };
        let mut changed = press.changed;
        if let Some(host) = self.mesh_host() {
            if !press.moved {
                changed |= self.mesh_tap(host, press.at);
            } else if self.mt.mode == MeshMode::Transform && !self.effects_shown() && press.changed {
                self.edit_mesh(host, |m, _| {
                    m.triangulate();
                    true
                });
            }
        }
        if changed {
            self.record_step(Step::Mesh, press.before);
            self.merging = None;
        }
        self.changed();
    }

    /// A tap at screen point `at`: add mode puts a point there, cut mode takes the nearest away.
    fn mesh_tap(&mut self, host: MeshHost, at: Vec2) -> bool {
        match self.mt.mode {
            MeshMode::Add => {
                let Some(p) = self.mesh_to_screen(host).and_then(Affine::inverse).map(|b| b.apply(at)) else {
                    return false;
                };
                p.is_finite()
                    && self.edit_mesh(host, |m, _| {
                        m.points.push(p);
                        m.triangulate();
                        true
                    })
            }
            MeshMode::Cut => {
                let Some(i) = self.mesh_point_at(host, at) else { return false };
                self.edit_mesh(host, |m, keys| {
                    m.delete_point(keys, i);
                    true
                })
            }
            MeshMode::Transform => false,
        }
    }

    /// The press is called off: everything goes back to how it was before it.
    pub(super) fn mesh_cancel(&mut self) {
        if let Some(press) = self.mt.press.take() {
            if press.changed {
                self.restore(press.before);
            }
            self.changed();
        }
    }
}

#[cfg(test)]
mod tests;
