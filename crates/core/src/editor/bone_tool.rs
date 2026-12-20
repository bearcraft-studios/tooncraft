//! The bone tool: laying and posing the bones of the rig the Effects card has selected (a Bones
//! effect on the selected drawing layer or its row). While such a rig is selected the left bar
//! holds back, the transform tool, add and transform.
//!
//! In add mode a drag lays a new bone from where it went down to where it is, under the selected
//! bone (its head on that bone's tail when it starts near it), named "B" and a number. In transform
//! mode a drag near the selected bone's head moves it, near its tail stretches it (each when
//! switched on in its menu), else turns the nearest bone about its head. A tap selects the bone
//! near it, a tap on the selected bone opens its menu, a tap away lets it go.
//!
//! While effects show (the FX switch) the tool works on the bones as posed at the frame and a drag
//! keys what it changes at the frame, in keyframe mode or out of it, keys kept or not; with effects
//! hidden it works on the rest pose. New bones always go in at rest. Each press is one undo step.

use tooncraft_engine::bones::pose::{Local, Placed, Pose, wrap};
use tooncraft_engine::bones::skin::segment_distance;
use tooncraft_engine::bones::{self, Bone, Bones, LENGTH, NONE, ROTATION, X, Y, ik};
use tooncraft_engine::effects::EffectKind;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::keyframes::{KeyValue, Keyframes};
use tooncraft_engine::project::Id;

use super::transform::{GizmoLine, GizmoPoint, GizmoPolyline, TransformAction, TransformMenu, TransformMenuItem};
use super::{Editor, Snapshot, Tool};
use crate::editor::Step;
use crate::settings::{BONE_COLOUR, BoneToolPrefs, SELECTED_BONE_COLOUR};

/// What a drag of the bone tool does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum BoneMode {
    /// It lays new bones.
    #[default]
    Add,
    /// It moves, stretches and turns bones.
    Transform,
}

impl BoneMode {
    /// Its number in the settings file.
    pub fn raw(self) -> u32 {
        match self {
            BoneMode::Add => 0,
            BoneMode::Transform => 1,
        }
    }

    pub fn from_raw(v: u32) -> BoneMode {
        if v == 1 { BoneMode::Transform } else { BoneMode::Add }
    }
}

/// The left bar while a rig is selected: back, then the transform tool, add and transform, and
/// which of the last three is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct BoneBar {
    pub pointer: bool,
    pub add: bool,
    pub transform: bool,
}

/// A bone as drawn: four straight lines from its head out to one side at its widest, to its tail,
/// to the other side and back (interface units).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BoneKite {
    /// The head, one side, the tail, the other side.
    pub points: Vec<GizmoPoint>,
    pub selected: bool,
}

/// What the bone tool shows over the canvas, in interface units: each bone (the selected one
/// last), the selected bone's rotation limits (two lines from its head), and in transform mode the
/// spots where it is taken to move and to stretch it; the colours (`0xRRGGBB`, Settings' Bones),
/// the lines' width and the spots' size.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BoneGizmo {
    pub bones: Vec<BoneKite>,
    pub limits: Vec<GizmoLine>,
    pub spots: Vec<GizmoPoint>,
    pub colour: u32,
    pub selected_colour: u32,
    pub line_width: f32,
    pub spot: f32,
    /// Outlines round layers while binding them to the selected bone: the layer picked on the
    /// canvas (#4D9DBF) and those the bone is bound to (#E3BA29); each closed outline is also
    /// filled in its colour at `outline_tint` (a share of full strength).
    pub outlines: Vec<GizmoPolyline>,
    pub outline_tint: f32,
}

/// A new bone's head goes on the selected bone's tail when the drag starts this near it.
pub const TAIL_SNAP: f32 = 12.0;
/// How near a spot a press must be to take it, and the most of a bone's length a spot sits in
/// from its end.
pub const SPOT_REACH: f32 = 20.0;
pub const SPOT_SHARE: f32 = 0.1;
/// A tap this near a bone selects it.
pub const TAP_REACH: f32 = 40.0;
/// A press moving this far is a drag, not a tap.
const TAP_SLOP: f32 = 10.0;
/// A bone's kite: half as wide as this share of its length, at most `KITE_MOST`, widest this share
/// of the way from its head (nearer when held in).
pub const KITE_WIDTH: f32 = 0.06;
pub const KITE_MOST: f32 = 40.0;
pub const KITE_WIDEST: f32 = 0.08;
/// The kites' lines, and the spots' discs.
pub const LINE_WIDTH: f32 = 1.5;
pub const SPOT: f32 = 15.0;
/// The bone menu's width.
const MENU_WIDTH: f32 = 250.0;
/// How strongly a binding outline's colour tints the layer inside it.
pub const OUTLINE_TINT: f32 = 0.1;
/// Shown once as a drag starts with effects hidden.
pub const REST_NOTICE: &str = "Editing the rest pose";

/// What a press in transform mode took of a bone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Position,
    Length,
    Rotation,
}

/// A press of the bone tool under way.
#[derive(Clone, Debug)]
struct BonePress {
    /// Where it went down (screen pixels, and the rig's space), and whether it has moved off.
    at: Vec2,
    from: Vec2,
    moved: bool,
    /// The editor before it, the bone selected then, and whether it changed anything.
    before: Snapshot,
    selected_before: Option<usize>,
    changed: bool,
    /// Transform mode: the bone it took and how, and whether it went down on it (within
    /// [`TAP_REACH`]).
    grab: Option<(usize, Part)>,
    on_bone: bool,
    /// Once it moves: the bone it works on (the one it laid in add mode), as it showed then, and
    /// its parent as it showed; the point of the bone it took (the rig's space).
    bone: Option<usize>,
    start: Option<Placed>,
    parent: Option<Placed>,
    took: Vec2,
    /// A turn under way: the local rotation it last wrote.
    turn: Option<f32>,
}

/// The bone tool's options, the bone selected and its press.
#[derive(Clone, Debug)]
pub(crate) struct BoneToolState {
    pub mode: BoneMode,
    /// A bone's head can be dragged to move it; its tail to stretch it.
    pub position_editing: bool,
    pub scale_editing: bool,
    /// Settings › Tools › Bones › Select the Closest Bone When Dragging, and the bones' colours.
    pub closest: bool,
    pub colour: u32,
    pub selected_colour: u32,
    /// The bone selected (its index) in the rig (the effect's id).
    selected: Option<(Id, usize)>,
    press: Option<BonePress>,
    /// The bone whose menu a tap opened, and where (the rig's space, so it stays on the spot as
    /// the view changes).
    menu: Option<(usize, Vec2)>,
}

impl Default for BoneToolState {
    fn default() -> BoneToolState {
        let kept = BoneToolPrefs::default();
        BoneToolState {
            mode: BoneMode::from_raw(kept.mode),
            position_editing: kept.position,
            scale_editing: kept.scale,
            closest: true,
            colour: BONE_COLOUR,
            selected_colour: SELECTED_BONE_COLOUR,
            selected: None,
            press: None,
            menu: None,
        }
    }
}

/// Property rows: each one's label and the channels it stands for.
pub(super) type PropertyRows = Vec<(String, Vec<String>)>;

/// Where the rig the bone tool works on is: on the selected drawing layer, or (`row`) its row; the
/// effect's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RigHost {
    pub row: bool,
    pub effect: Id,
}

/// A bone's kite from its head `h` to its tail `t` (interface units): the head, one side at its
/// widest, the tail, the other side. None for a bone with no length.
pub fn kite(h: Vec2, t: Vec2) -> Option<[Vec2; 4]> {
    let d = t - h;
    let len = d.length();
    if !(len > 0.0 && len.is_finite()) {
        return None;
    }
    let full = KITE_WIDTH * len;
    let half = full.min(KITE_MOST);
    let mid = h + d * (KITE_WIDEST * half / full);
    let u = d * (1.0 / len);
    let n = Vec2::new(-u.y, u.x) * half;
    Some([h, mid + n, t, mid - n])
}

/// Where a bone from `h` to `t` is taken to move it and to stretch it, for a reach of `r` (all in
/// one unit): `r` in from each end, at most a tenth of its length.
fn spots_of(h: Vec2, t: Vec2, r: f32) -> (Vec2, Vec2) {
    let len = h.distance(t);
    let f = if len > 0.0 { (r / len).min(SPOT_SHARE) } else { 0.0 };
    (h.lerp(t, f), h.lerp(t, 1.0 - f))
}

/// The point of the segment `a`–`b` nearest `p`.
fn nearest_on(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    if len2.is_nan() || len2 <= 0.0 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
}

fn angle(v: Vec2) -> f32 {
    v.y.atan2(v.x)
}

/// Bone `b`'s rest value for channel `name`.
fn rest_value(b: &Bone, name: &str) -> f32 {
    match name {
        X => b.position.x,
        Y => b.position.y,
        ROTATION => b.rotation,
        _ => b.length,
    }
}

fn set_rest_value(b: &mut Bone, name: &str, v: f32) {
    match name {
        X => b.position.x = v,
        Y => b.position.y = v,
        ROTATION => b.rotation = v,
        _ => b.length = v,
    }
}

/// The value of bone channel `id` of `rig` in `keys` at `local`: keyed, or the rest value.
pub(super) fn bone_value(rig: &Bones, keys: &Keyframes, id: &str, local: i64) -> Option<KeyValue> {
    let (name, i) = bones::channel_bone(id)?;
    let l = Local::at(rig.bones.get(i)?, i, keys, local);
    Some(KeyValue::Float(match name {
        X => l.position.x,
        Y => l.position.y,
        ROTATION => l.rotation,
        _ => l.length,
    }))
}

impl Editor {
    // ---- the rig ----

    /// The rig the Effects card has selected on the layer shown (the selected drawing layer's,
    /// else its row's), with bones or not yet.
    pub(crate) fn rig_host(&self) -> Option<RigHost> {
        let id = self.effect_pick?;
        let holds = |row: bool| {
            self.effect_list(row)
                .is_some_and(|l| l.iter().any(|e| e.id == id && matches!(e.kind, EffectKind::Bones(_))))
        };
        [false, true].into_iter().find(|&row| holds(row)).map(|row| RigHost { row, effect: id })
    }

    pub(super) fn rig_of_host(&self, host: RigHost) -> Option<(&Bones, &Keyframes)> {
        let e = self.effect_list(host.row)?.iter().find(|e| e.id == host.effect)?;
        match &e.kind {
            EffectKind::Bones(rig) => Some((rig, &e.keyframes)),
            _ => None,
        }
    }

    /// Changes the rig and its keys by `f`; whether `f` changed something.
    pub(super) fn edit_rig(&mut self, host: RigHost, f: impl FnOnce(&mut Bones, &mut Keyframes) -> bool) -> bool {
        let Some(e) = self.effect_list_mut(host.row).and_then(|l| l.iter_mut().find(|e| e.id == host.effect)) else {
            return false;
        };
        match &mut e.kind {
            EffectKind::Bones(rig) => f(rig, &mut e.keyframes),
            _ => false,
        }
    }

    /// The map from the rig's space (its host layer's own) to the screen.
    fn rig_to_screen(&self, host: RigHost) -> Option<Affine> {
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

    /// The rig's bones as the tool shows them: posed at the frame while effects show, else at rest.
    fn shown_pose(&self, host: RigHost) -> Option<Pose> {
        let (rig, keys) = self.rig_of_host(host)?;
        Some(if self.effects_shown() {
            Pose::at_within(rig, keys, self.effect_frame(host.row), ik::tolerance(self.canvas_size()))
        } else {
            Pose::rest(rig)
        })
    }

    /// Whether the rig's layer can be worked on: it and its row shown and unlocked.
    fn rig_editable(&self, host: RigHost) -> bool {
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

    /// The bone selected in the rig shown.
    pub(crate) fn selected_bone(&self) -> Option<usize> {
        let host = self.rig_host()?;
        let (id, i) = self.bt.selected?;
        let n = self.rig_of_host(host)?.0.bones.len();
        (id == host.effect && i < n).then_some(i)
    }

    pub(super) fn select_bone(&mut self, i: Option<usize>) {
        self.bt.selected = i.zip(self.effect_pick).map(|(i, id)| (id, i));
    }

    /// Each bone's head and tail on the screen (pixels) as the tool shows them.
    fn bones_on_screen(&self, host: RigHost) -> Option<Vec<(Vec2, Vec2)>> {
        let pose = self.shown_pose(host)?;
        let to = self.rig_to_screen(host)?;
        Some(pose.posed.iter().map(|p| (to.apply(p.head), to.apply(p.tail()))).collect())
    }

    // ---- the left bar ----

    /// The left bar's bone tools, while a rig is selected.
    pub fn bone_bar(&self) -> Option<BoneBar> {
        let bone = self.tool == Tool::Bone;
        // (playing past the rig's drawing leaves the bar as it is)
        if !(bone && self.playing() && self.picked_effect_is_for(Tool::Bone)) {
            self.rig_host()?;
        }
        Some(BoneBar {
            pointer: self.tool == Tool::Pointer,
            add: bone && self.bt.mode == BoneMode::Add,
            transform: bone && self.bt.mode == BoneMode::Transform,
        })
    }

    /// Picks the bone tool in `mode`.
    pub fn pick_bone_mode(&mut self, mode: BoneMode) {
        if self.rig_host().is_none() {
            return;
        }
        self.pick_tool(Tool::Bone);
        self.bt.mode = mode;
        self.bt.menu = None;
        self.changed();
    }

    /// The bone bar's back button: the rig let go, the transform tool picked.
    pub fn bone_back(&mut self) {
        self.set_effect_pick(None);
        self.pick_tool(Tool::Pointer);
        self.changed();
    }

    pub fn bone_mode(&self) -> BoneMode {
        self.bt.mode
    }

    /// A rig was selected: the bone tool picked, in add mode while the rig has no bones.
    pub(super) fn rig_picked(&mut self) {
        let Some(host) = self.rig_host() else { return };
        if self.rig_of_host(host).is_none_or(|(r, _)| r.bones.is_empty()) {
            self.bt.mode = BoneMode::Add;
        }
        self.pick_tool(Tool::Bone);
    }

    /// The transform tool's Edit Bones: the layer's rig (the drawing layer's, else its row's)
    /// selected, the bone tool picked.
    pub(crate) fn edit_bones(&mut self) -> bool {
        let Some(id) = self.bones_to_edit() else { return false };
        self.set_effect_pick(Some(id));
        // (as any effect picked: effects turn on, so a bone moved poses the art and is keyed; with
        // them hidden it would move its rest)
        self.show_effects_for_pick();
        self.rig_picked();
        self.changed();
        true
    }

    /// The rig with bones on the selected drawing layer, else its row, for Edit Bones.
    pub(super) fn bones_to_edit(&self) -> Option<Id> {
        [false, true].into_iter().find_map(|row| {
            self.effect_list(row)?.iter().find_map(|e| match &e.kind {
                EffectKind::Bones(rig) if !rig.bones.is_empty() => Some(e.id),
                _ => None,
            })
        })
    }

    // ---- settings ----

    /// Settings' Select the Closest Bone When Dragging and the bones' colours (`0xRRGGBB`).
    pub(crate) fn set_bone_settings(&mut self, closest: bool, colour: u32, selected: u32) {
        self.bt.closest = closest;
        self.bt.colour = colour & 0xFF_FF_FF;
        self.bt.selected_colour = selected & 0xFF_FF_FF;
    }

    /// The bone tool's options to keep.
    pub(crate) fn bone_prefs(&self) -> BoneToolPrefs {
        BoneToolPrefs { mode: self.bt.mode.raw(), position: self.bt.position_editing, scale: self.bt.scale_editing }
    }

    pub(crate) fn set_bone_prefs(&mut self, p: &BoneToolPrefs) {
        self.bt.mode = BoneMode::from_raw(p.mode);
        self.bt.position_editing = p.position;
        self.bt.scale_editing = p.scale;
    }

    // ---- what it shows ----

    /// What the bone tool shows over the canvas (none for another tool, or while playing).
    pub fn bone_gizmo(&self) -> Option<BoneGizmo> {
        if self.tool != Tool::Bone || self.playing() {
            return None;
        }
        let host = self.rig_host()?;
        let (rig, _) = self.rig_of_host(host)?;
        let pose = self.shown_pose(host)?;
        let to = self.rig_to_screen(host)?;
        let density = self.viewport.density.max(1e-3);
        let ui = |p: Vec2| to.apply(p) * (1.0 / density);
        let pt = |p: Vec2| GizmoPoint { x: p.x, y: p.y };
        let selected = self.selected_bone();
        let only = self.binding_bone_only();
        let mut kites: Vec<BoneKite> = pose
            .posed
            .iter()
            .enumerate()
            .filter(|(i, _)| only.is_none_or(|o| o == *i))
            .filter_map(|(i, p)| {
                let k = kite(ui(p.head), ui(p.tail()))?;
                Some(BoneKite { points: k.iter().map(|q| pt(*q)).collect(), selected: Some(i) == selected })
            })
            .collect();
        // the selected one over the others
        kites.sort_by_key(|k| k.selected);
        let mut limits = Vec::new();
        let mut spots = Vec::new();
        if let Some(i) = selected
            && let (Some(b), Some(p)) = (rig.bones.get(i), pose.posed.get(i))
        {
            if let Some((lo, hi)) = b.constraints.limits {
                let turned = b.parent_index(i).and_then(|q| pose.posed.get(q)).map_or(0.0, |q| q.rotation);
                let base = b.rotation + if b.constraints.independent_rotation { 0.0 } else { turned };
                for a in [lo, hi] {
                    let (s, c) = (base + a).sin_cos();
                    let (h, e) = (ui(p.head), ui(p.head + Vec2::new(c, s) * (p.length / 2.0)));
                    limits.push(GizmoLine { x0: h.x, y0: h.y, x1: e.x, y1: e.y });
                }
            }
            if self.bt.mode == BoneMode::Transform {
                let (position, length) = spots_of(ui(p.head), ui(p.tail()), SPOT_REACH);
                if self.bt.position_editing {
                    spots.push(pt(position));
                }
                if self.bt.scale_editing {
                    spots.push(pt(length));
                }
            }
        }
        Some(BoneGizmo {
            bones: kites,
            limits,
            spots,
            colour: self.bt.colour,
            selected_colour: self.bt.selected_colour,
            line_width: LINE_WIDTH,
            spot: SPOT,
            outlines: self.binding_outlines(),
            outline_tint: OUTLINE_TINT,
        })
    }

    // ---- picking ----

    /// What a press at screen point `at` takes in transform mode: the bone whose position spot
    /// (then length spot) is within reach, the nearest such; else the nearest bone, to turn. Only
    /// the selected bone unless Select the Closest Bone When Dragging is on.
    fn bone_grab(&self, host: RigHost, at: Vec2) -> Option<(usize, Part)> {
        let screen = self.bones_on_screen(host)?;
        let r = SPOT_REACH * self.reach_density();
        let only = (!self.bt.closest).then(|| self.selected_bone());
        let considered = |i: usize| only.is_none_or(|s| s == Some(i));
        let mut spot: Option<(f32, usize, Part)> = None;
        for (i, &(h, t)) in screen.iter().enumerate().filter(|(i, _)| considered(*i)) {
            let (position, length) = spots_of(h, t, r);
            let hit = if self.bt.position_editing && at.distance(position) <= r {
                Some((at.distance(position), Part::Position))
            } else if self.bt.scale_editing && at.distance(length) <= r {
                Some((at.distance(length), Part::Length))
            } else {
                None
            };
            if let Some((d, part)) = hit
                && spot.is_none_or(|s| d < s.0)
            {
                spot = Some((d, i, part));
            }
        }
        if let Some((_, i, part)) = spot {
            return Some((i, part));
        }
        screen
            .iter()
            .enumerate()
            .filter(|(i, _)| considered(*i))
            .map(|(i, &(h, t))| (segment_distance(at, h, t), i))
            .filter(|(d, _)| d.is_finite())
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i)| (i, Part::Rotation))
    }

    /// The bone nearest screen point `at` and how far it is (pixels).
    fn nearest_bone(&self, host: RigHost, at: Vec2) -> Option<(usize, f32)> {
        self.bones_on_screen(host)?
            .iter()
            .enumerate()
            .map(|(i, &(h, t))| (i, segment_distance(at, h, t)))
            .filter(|(_, d)| d.is_finite())
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    // ---- the press ----

    pub(super) fn bone_pressing(&self) -> bool {
        self.bt.press.is_some()
    }

    /// Whether the tool's press went down on a bone it moves, stretches or turns (Transform mode).
    pub(super) fn bone_held(&self) -> bool {
        self.bt.press.as_ref().is_some_and(|p| p.on_bone)
    }

    /// The bone tool goes down at screen point `at`.
    pub(super) fn bone_begin(&mut self, at: Vec2) -> bool {
        self.bt.menu = None;
        let Some(host) = self.rig_host() else { return false };
        if self.playing() || !self.rig_editable(host) {
            return false;
        }
        let Some(back) = self.rig_to_screen(host).and_then(Affine::inverse) else { return false };
        let grab = match self.bt.mode {
            _ if self.binding_on_canvas() => None,
            BoneMode::Transform => self.bone_grab(host, at),
            BoneMode::Add => None,
        };
        let reach = TAP_REACH * self.reach_density();
        let on_bone = grab
            .and_then(|(i, _)| self.bones_on_screen(host)?.get(i).copied())
            .is_some_and(|(h, t)| segment_distance(at, h, t) <= reach);
        self.bt.press = Some(BonePress {
            at,
            from: back.apply(at),
            moved: false,
            before: self.snapshot(),
            selected_before: self.selected_bone(),
            changed: false,
            grab,
            on_bone,
            bone: None,
            start: None,
            parent: None,
            took: back.apply(at),
            turn: None,
        });
        self.changed();
        true
    }

    /// The press first moves off: in add mode a new bone is laid where it went down (on the
    /// selected bone's tail when it went down near it), under the selected bone; in transform mode
    /// the bone it took is selected. Whether there is a bone to work on.
    fn bone_take(&mut self, host: RigHost, to: Affine) -> bool {
        let Some(pose) = self.shown_pose(host) else { return false };
        let Some((at, from, grab)) = self.bt.press.as_ref().map(|p| (p.at, p.from, p.grab)) else { return false };
        let density = self.viewport.density.max(1e-3);
        match self.bt.mode {
            BoneMode::Add => {
                let Some((n, name)) = self.rig_of_host(host).map(|(r, _)| (r.bones.len(), r.next_name())) else {
                    return false;
                };
                let parent = self.selected_bone().map(|s| s.min(n.saturating_sub(1)));
                let placed = parent.and_then(|p| Some((p, *pose.posed.get(p)?)));
                let head = match placed {
                    Some((_, p)) if to.apply(p.tail()).distance(at) <= TAIL_SNAP * density => p.tail(),
                    _ => from,
                };
                // a parent with no length has no frame to sit in: the bone goes in on its own
                let framed = placed.and_then(|(i, p)| Some((i, p, p.frame().inverse()?)));
                let (index, position, parent) = match framed {
                    Some((i, p, back)) => (i as i64, back.apply(head), Some(p)),
                    None => (NONE, head, None),
                };
                if !self.edit_rig(host, |rig, _| {
                    rig.bones.push(Bone::new(&name, index, position));
                    true
                }) {
                    return false;
                }
                self.select_bone(Some(n));
                if let Some(p) = self.bt.press.as_mut() {
                    p.bone = Some(n);
                    p.start = Some(Placed { head, rotation: 0.0, length: 0.0 });
                    p.parent = parent;
                    p.changed = true;
                }
                true
            }
            BoneMode::Transform => {
                let Some((i, _)) = grab else { return false };
                let Some(start) = pose.posed.get(i).copied() else { return false };
                let parent = self
                    .rig_of_host(host)
                    .and_then(|(r, _)| r.bones.get(i)?.parent_index(i))
                    .and_then(|q| pose.posed.get(q).copied());
                self.select_bone(Some(i));
                if !self.effects_shown() {
                    self.notice = Some(REST_NOTICE.into());
                }
                if let Some(p) = self.bt.press.as_mut() {
                    p.bone = Some(i);
                    p.start = Some(start);
                    p.parent = parent;
                    p.took = nearest_on(from, start.head, start.tail());
                }
                true
            }
        }
    }

    /// The press goes on to screen point `at`.
    pub(super) fn bone_to(&mut self, at: Vec2) {
        let density = self.viewport.density.max(1e-3);
        let Some(press) = self.bt.press.as_mut() else { return };
        if !press.moved {
            if press.at.distance(at) <= TAP_SLOP * density {
                return;
            }
            press.moved = true;
        }
        // binding on the canvas: only taps count
        if self.binding_on_canvas() {
            return;
        }
        let Some(host) = self.rig_host() else { return };
        let Some(to) = self.rig_to_screen(host) else { return };
        let Some(back) = to.inverse() else { return };
        if self.bt.press.as_ref().is_some_and(|p| p.bone.is_none()) && !self.bone_take(host, to) {
            return;
        }
        let Some((Some(i), Some(start), parent, from, took, grab, turn)) =
            self.bt.press.as_ref().map(|p| (p.bone, p.start, p.parent, p.from, p.took, p.grab, p.turn))
        else {
            return;
        };
        let independent = self
            .rig_of_host(host)
            .and_then(|(r, _)| r.bones.get(i))
            .is_some_and(|b| b.constraints.independent_rotation);
        let turned = parent.map_or(0.0, |p| p.rotation);
        let in_parent = |p: Vec2| parent.and_then(|q| q.frame().inverse()).map_or(p, |m| m.apply(p));
        let now = back.apply(at);
        let delta = now - from;
        let mut turned_to = None;
        let (values, rest) = match (self.bt.mode, grab.map(|g| g.1)) {
            (BoneMode::Add, _) => {
                let d = now - start.head;
                (vec![(ROTATION, angle(d) - turned), (LENGTH, d.length())], true)
            }
            (BoneMode::Transform, Some(Part::Rotation)) => {
                // the point taken follows the pointer; the bone turns about its head as it sweeps,
                // by the shorter way from the turn it had (as it showed, then as last written): a
                // small drag keys a value near the one before, never a whole turn round from it
                let sweep = angle(took + delta - start.head) - angle(took - start.head);
                let had = start.rotation - if independent { 0.0 } else { turned };
                let before = turn.unwrap_or(had);
                let local = before + wrap(had + sweep - before);
                turned_to = Some(local);
                (vec![(ROTATION, local)], !self.effects_shown())
            }
            (BoneMode::Transform, Some(Part::Position)) => {
                let p = in_parent(start.head + delta);
                (vec![(X, p.x), (Y, p.y)], !self.effects_shown())
            }
            (BoneMode::Transform, Some(Part::Length)) => {
                (vec![(LENGTH, (start.tail() + delta).distance(start.head))], !self.effects_shown())
            }
            (BoneMode::Transform, None) => return,
        };
        let changed = self.write_bone(host, i, &values, rest);
        if let Some(p) = self.bt.press.as_mut() {
            p.changed |= changed;
            if let Some(t) = turned_to.filter(|t| t.is_finite()) {
                p.turn = Some(t);
            }
        }
        self.changed();
    }

    /// Sets bone `i`'s values (channel names and values): its rest values when `rest`; else keyed
    /// at the frame whatever keyframe mode and Settings' Automatically Add Keyframes say (a first
    /// key also going on the host's first frame with the rest value, as Settings says). Whether
    /// anything changed.
    fn write_bone(&mut self, host: RigHost, i: usize, values: &[(&str, f32)], rest: bool) -> bool {
        if values.iter().any(|(_, v)| !v.is_finite()) {
            return false;
        }
        let local = self.effect_frame(host.row);
        let first = self.first_frame_key;
        let easing = self.default_easing.clone();
        self.edit_rig(host, |rig, keys| {
            let Some(b) = rig.bones.get_mut(i) else { return false };
            let before = (b.clone(), keys.clone());
            for &(name, v) in values {
                if rest {
                    set_rest_value(b, name, v);
                } else {
                    let base = first.then(|| KeyValue::Float(rest_value(b, name)));
                    super::keys::key(keys, &bones::channel(name, i), local, KeyValue::Float(v), &easing, base);
                }
            }
            *b != before.0 || *keys != before.1
        })
    }

    /// The press ends: a tap selects the bone near it (on the selected one, opens its menu; away
    /// from every bone, lets the selected one go); anything it changed becomes one undo step.
    pub(super) fn bone_end(&mut self) {
        let Some(press) = self.bt.press.take() else { return };
        if !press.moved && self.binding_on_canvas() {
            self.binding_tap(press.at);
        } else if !press.moved
            && let Some(host) = self.rig_host()
        {
            let reach = TAP_REACH * self.reach_density();
            match self.nearest_bone(host, press.at) {
                Some((i, d)) if d <= reach => {
                    if press.selected_before == Some(i) {
                        self.bt.menu = Some((i, press.from));
                    } else {
                        self.select_bone(Some(i));
                    }
                }
                _ => self.select_bone(None),
            }
        }
        if press.changed {
            self.record_step(Step::Bone, press.before);
            self.forget_symbol_pictures();
            self.merging = None;
        }
        self.changed();
    }

    /// The press is called off: everything goes back to how it was before it.
    pub(super) fn bone_cancel(&mut self) {
        if let Some(press) = self.bt.press.take() {
            if press.changed {
                self.restore(press.before);
            }
            self.select_bone(press.selected_before);
            self.changed();
        }
    }

    // ---- the menu ----

    /// The menu a tap on the selected bone opened, pointing where it was tapped.
    pub(super) fn bone_menu(&self) -> Option<TransformMenu> {
        if self.tool != Tool::Bone || self.playing() {
            return None;
        }
        if let Some(menu) = self.binding_menu() {
            return Some(menu);
        }
        let (i, at) = self.bt.menu?;
        let host = self.rig_host()?;
        let b = self.rig_of_host(host)?.0.bones.get(i)?;
        let item = |action, label: &str| TransformMenuItem { action, label: label.to_owned() };
        let mut items = vec![
            item(
                TransformAction::BonePositionEditing,
                if self.bt.position_editing { "Disable Position Editing" } else { "Enable Position Editing" },
            ),
            item(
                TransformAction::BoneScaleEditing,
                if self.bt.scale_editing { "Disable Scale Editing" } else { "Enable Scale Editing" },
            ),
        ];
        // a rig on a row or a group binds layers to its bones
        if self.rig_binds() {
            items.push(item(TransformAction::BoneEditBinding, "Edit Bone Binding"));
            if !b.bound_layers.is_empty() {
                items.push(item(TransformAction::BoneResetBinding, "Reset Bone Binding"));
            }
        }
        items.push(item(TransformAction::BoneDelete, "Delete"));
        let at = self.rig_to_screen(host)?.apply(at) * (1.0 / self.viewport.density.max(1e-3));
        Some(TransformMenu { x: at.x, y: at.y, width: MENU_WIDTH, groups: vec![items] })
    }

    /// Closes the bone menu; whether one was open.
    pub(super) fn close_bone_menu(&mut self) -> bool {
        self.bt.menu.take().is_some() | self.close_binding_menu()
    }

    /// Does what the bone menu's `action` says (deleting the bone or its bindings one undo step).
    pub(super) fn bone_action(&mut self, action: TransformAction) -> bool {
        if let Some(done) = self.binding_action(action) {
            return done;
        }
        let Some((i, _)) = self.bt.menu.take() else { return false };
        let Some(host) = self.rig_host() else { return false };
        match action {
            TransformAction::BonePositionEditing => {
                self.bt.position_editing = !self.bt.position_editing;
                self.changed();
                true
            }
            TransformAction::BoneScaleEditing => {
                self.bt.scale_editing = !self.bt.scale_editing;
                self.changed();
                true
            }
            TransformAction::BoneEditBinding => self.edit_bone_binding(i),
            TransformAction::BoneResetBinding => {
                self.select_bone(Some(i));
                self.reset_bone_bindings()
            }
            TransformAction::BoneDelete => {
                let done = self.step(Step::Bone, |e| {
                    e.edit_rig(host, |rig, keys| {
                        if i >= rig.bones.len() {
                            return false;
                        }
                        rig.delete(keys, i);
                        true
                    })
                });
                if done {
                    self.select_bone(None);
                }
                done
            }
            _ => false,
        }
    }

    // ---- keyframe mode ----

    /// The selected bone's property rows while the bone tool is in hand: its position (both
    /// channels), rotation and length, each named after it.
    pub(super) fn bone_key_specs(&self) -> Option<(RigHost, PropertyRows)> {
        if self.tool != Tool::Bone {
            return None;
        }
        let host = self.rig_host()?;
        let i = self.selected_bone()?;
        let name = &self.rig_of_host(host)?.0.bones.get(i)?.name;
        Some((
            host,
            vec![
                (format!("Bone Position {name}"), vec![bones::channel(X, i), bones::channel(Y, i)]),
                (format!("Bone Rotation {name}"), vec![bones::channel(ROTATION, i)]),
                (format!("Bone Length {name}"), vec![bones::channel(LENGTH, i)]),
            ],
        ))
    }
}

#[cfg(test)]
mod tests;
