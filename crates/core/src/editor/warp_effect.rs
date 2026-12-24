//! The Warp effect on the canvas: with a Warp effect selected in the Effects card the transform
//! tool is in Warp mode on it, showing its sixteen points (where its keys, and bones, put them at
//! the frame) over the layer, in a box round them.
//!
//! A point dragged goes where the finger is and comes to the front (unless its depth was set by
//! hand); a drag of the picture itself (not on a point) bends it, the points near where it started
//! following by their weights (see [`surface_weights`]). A tap on a point opens its depth menu
//! (Move to Front, Middle, Back). Every change turns effects on and shows the effect, and goes
//! through the keyframe rules for each point's two channels: a channel with keys gets a key at the
//! frame, every one does in keyframe mode with Automatically Add Keyframes on, else the plain
//! offsets change; depths are never keyed. A warp the bones are moving can't be edited (a notice
//! says so). Each press is one undo step.
//!
//! Picking Warp mode on a layer without a selection selects its Warp effect, or asks whether to add
//! one (or, on a pixel layer, to bend its pixels once instead).

use crate::editor::Step;
use tooncraft_engine::bones::bind::InScene;
use tooncraft_engine::distort::{WARP_SIDE, Warp, surface_weights};
use tooncraft_engine::effects::{self, EffectKind, warp};
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::groups;
use tooncraft_engine::keyframes::KeyValue;
use tooncraft_engine::project::Id;
use tooncraft_engine::transform::parents_at;

use super::transform::{
    GizmoPoint, HANDLE, ScalingMode, TransformAction, TransformGizmo, TransformMenu, TransformMenuItem,
};
use super::{Editor, Snapshot, Tool};

/// A press reaches a point this far round its handle (interface units).
const HIT_PADDING: f32 = 12.0;
/// A press moving less than this (interface units) is a tap.
const TAP_SLOP: f32 = 10.0;
/// The depth menu's width (150 with labels alone; our menus keep a column for icons before the
/// labels, so a little wider), and the depths its rows set.
pub const DEPTH_MENU_WIDTH: f32 = 180.0;
pub const FRONT: f32 = -0.2;
pub const MIDDLE: f32 = 0.0;
pub const BACK: f32 = 0.2;
/// Shown (for two seconds) when a warp the bones move is dragged.
pub const BONES_NOTICE: &str = "The bones move this warp: hide the bones to edit it";
/// Shown once a warp effect has been added from the alert.
pub const ADDED_NOTICE: &str = "Added a warp effect";

/// The alert asking what Warp mode should do on a layer without a selection or a Warp effect.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WarpPrompt {
    pub title: String,
    pub message: String,
    /// The layer is a pixel layer: its pixels can be bent once instead (Edit Layer Contents).
    pub edit_contents: bool,
}

/// The alert's answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WarpAnswer {
    AddEffect,
    EditLayerContents,
    Cancel,
}

/// Where the Warp (or Perspective) effect being edited is: on the selected drawing layer, or
/// (`row`) its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WarpHost {
    pub row: bool,
    pub effect: Id,
}

/// What a press took: point `k`, or the picture where the box's point (fractions, before the warp)
/// `at` shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum WarpGrab {
    Point(usize),
    Surface { at: Vec2 },
}

#[derive(Clone, Debug)]
struct WarpDrag {
    host: WarpHost,
    grab: WarpGrab,
    /// Where it went down (screen pixels), and whether it has moved off.
    from: Vec2,
    moved: bool,
    before: Snapshot,
    /// The warp as shown when it went down, and where the finger was on its box then.
    start: Warp,
    finger: Vec2,
}

/// The Warp effect's editing: the press under way, the depth menu (its point and where it was
/// tapped, screen pixels) and the mode whose alert is up (Warp or Perspective).
#[derive(Clone, Debug, Default)]
pub(crate) struct WarpEffectState {
    drag: Option<WarpDrag>,
    menu: Option<(usize, Vec2)>,
    pub asking: Option<ScalingMode>,
}

impl Editor {
    /// The Warp effect the Effects card has selected on the layer shown (the selected drawing
    /// layer's, else its row's).
    pub(crate) fn warp_host(&self) -> Option<WarpHost> {
        let id = self.effect_pick?;
        let holds = |row: bool| {
            self.effect_list(row).is_some_and(|l| l.iter().any(|e| e.id == id && matches!(e.kind, EffectKind::Warp(_))))
        };
        [false, true].into_iter().find(|&row| holds(row)).map(|row| WarpHost { row, effect: id })
    }

    /// Whether the transform tool works on the selected Warp effect now.
    pub(super) fn warp_effect_editing(&self) -> bool {
        self.tool == Tool::Pointer
            && self.xf.scaling == ScalingMode::Warp
            && self.warp_host().is_some()
            && !self.bends_paths()
            && self.selection_lift_target().is_none()
    }

    /// Warp or Perspective mode left on with nothing to bend (no such effect selected, nothing
    /// lifted) gives way to Uniform.
    pub(super) fn settle_warp_mode(&mut self) {
        let host = match self.xf.scaling {
            ScalingMode::Warp => self.warp_host(),
            ScalingMode::Perspective => self.perspective_host(),
            _ => return,
        };
        let lifted = self.selection_lift_target().is_some() || self.sel.lift.is_some();
        if host.is_none() && !lifted && !self.bends_paths() {
            self.xf.scaling = ScalingMode::Uniform;
        }
    }

    /// A Warp effect was selected: what the selection lifted drops and the selection goes, the
    /// transform tool is picked in Warp mode.
    pub(super) fn warp_picked(&mut self) {
        if self.warp_host().is_none() {
            return;
        }
        if self.has_selection() {
            self.clear_selection();
        }
        self.pick_tool(Tool::Pointer);
        self.xf.scaling = ScalingMode::Warp;
        self.changed();
    }

    /// The map from the warp's layer's own space to the screen.
    pub(super) fn warp_to_screen(&self, host: WarpHost) -> Option<Affine> {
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

    /// The box the warp spans (its layer's own space): what the layer shows, for a group what the
    /// layers in it show, or for a row what its drawing's layers show.
    pub(super) fn warp_box(&self, host: WarpHost) -> Option<[f32; 4]> {
        let d = self.current_drawing()?;
        let r = if host.row {
            let (local, fps) = (i64::from(self.frame) - i64::from(d.start), self.clip()?.fps);
            let mut b: Option<[f32; 4]> = None;
            for l in d.layers.iter().filter(|l| !l.is_group() && l.visible) {
                let m = l.transform_at(local, fps, true).matrix().then(parents_at(&l.groups, local));
                let c = l.content_bounds();
                if c.is_empty() {
                    continue;
                }
                for (x, y) in [(c.x0, c.y0), (c.x1, c.y0), (c.x0, c.y1), (c.x1, c.y1)] {
                    let p = m.apply(Vec2::new(x as f32, y as f32));
                    b = Some(match b {
                        None => [p.x, p.y, p.x, p.y],
                        Some([x0, y0, x1, y1]) => [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
                    });
                }
            }
            return b.filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0);
        } else {
            let i = self.selected_drawing_layer();
            let l = d.layers.get(i)?;
            if l.is_group() {
                return self.group_warp_box(i);
            }
            l.content_bounds()
        };
        (!r.is_empty()).then_some([r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32])
    }

    /// The box round what the shown layers in drawing group `i` show (a layer in a hidden group
    /// within it left out), in the group's own space, where its effects work on them laid together.
    fn group_warp_box(&self, i: usize) -> Option<[f32; 4]> {
        let d = self.current_drawing()?;
        let back = self.drawing_layer_world(i)?.inverse().filter(|m| m.is_finite())?;
        let hidden = |j: usize| {
            std::iter::once(j)
                .chain(groups::ancestors(&d.layers, j))
                .filter(|&k| k > i)
                .any(|k| d.layers.get(k).is_some_and(|l| !l.visible))
        };
        let mut b: Option<[f32; 4]> = None;
        for j in i + 1..groups::block_end(&d.layers, i) {
            let Some(l) = d.layers.get(j).filter(|l| !l.is_group() && !hidden(j)) else { continue };
            let c = l.content_bounds();
            if c.is_empty() {
                continue;
            }
            let Some(world) = self.drawing_layer_world(j) else { continue };
            let m = world.then(back);
            for (x, y) in [(c.x0, c.y0), (c.x1, c.y0), (c.x0, c.y1), (c.x1, c.y1)] {
                let p = m.apply(Vec2::new(x as f32, y as f32));
                b = Some(match b {
                    None => [p.x, p.y, p.x, p.y],
                    Some([x0, y0, x1, y1]) => [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
                });
            }
        }
        b.filter(|[x0, y0, x1, y1]| x1 > x0 && y1 > y0)
    }

    /// The warp as the canvas shows it at the frame (its keys in; nothing while it or effects are
    /// hidden) and whether bones move it.
    fn warp_shown(&self, host: WarpHost) -> Option<(Warp, bool)> {
        let e = self.effect_list(host.row)?.iter().find(|e| e.id == host.effect)?;
        if !e.visible || !self.effects_shown() {
            return Some((Warp::default(), false));
        }
        let EffectKind::Warp(w) = e.at(self.effect_frame(host.row)) else { return None };
        if host.row {
            return Some((w, false));
        }
        let clip = self.clip()?;
        let times = clip.row_times(self.frame);
        let drawing = self.current_drawing()?;
        let layer = self.selected_drawing_layer();
        let at = InScene { clip, times: &times, row: self.layer, drawing, layer };
        let bend =
            at.effect_bend(&self.project.file, host.effect).and_then(|b| b.in_space(self.drawing_layer_world(layer)?));
        match (bend, drawing.layers.get(layer)) {
            (Some(bend), Some(l)) => Some((bend.warp_points(l.content_bounds(), &w), true)),
            _ => Some((w, false)),
        }
    }

    /// Screen point `at` on the warp's box, in fractions of it.
    pub(super) fn on_warp_box(&self, host: WarpHost, at: Vec2) -> Option<Vec2> {
        let [x0, y0, x1, y1] = self.warp_box(host)?;
        let q = self.warp_to_screen(host)?.inverse()?.apply(at);
        let fr = Vec2::new((q.x - x0) / (x1 - x0), (q.y - y0) / (y1 - y0));
        fr.is_finite().then_some(fr)
    }

    /// The gizmo while the transform tool works on the selected Warp effect: its sixteen points as
    /// handles and the box round them (no grid lines).
    pub(super) fn warp_effect_gizmo(&self) -> Option<TransformGizmo> {
        let host = self.warp_host()?;
        let (w, _) = self.warp_shown(host)?;
        let b = self.warp_box(host)?;
        let to = self.warp_to_screen(host)?;
        let density = self.viewport.density.max(1e-3);
        let place = |q: Vec2| {
            let p = to.apply(Vec2::new(b[0] + q.x * (b[2] - b[0]), b[1] + q.y * (b[3] - b[1])));
            GizmoPoint { x: p.x / density, y: p.y / density }
        };
        let points: Vec<GizmoPoint> = (0..WARP_SIDE * WARP_SIDE).map(|k| place(w.point(k))).collect();
        // the box round the points (in the box's own fractions)
        let [x0, y0, x1, y1] = warp::reach(&w, [0.0, 0.0, 1.0, 1.0]);
        let corners: Vec<GizmoPoint> =
            [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(|&(x, y)| place(Vec2::new(x, y))).collect();
        let first = corners.first().copied().unwrap_or(GizmoPoint { x: 0.0, y: 0.0 });
        let dragging = self.wf.drag.as_ref().is_some_and(|d| d.moved);
        Some(TransformGizmo {
            corners,
            handles: Vec::new(),
            stem: first,
            rotation: first,
            pivot: None,
            dimmed: false,
            guides: Vec::new(),
            angle: None,
            path: Vec::new(),
            path_keys: Vec::new(),
            path_key_picked: None,
            path_knobs: Vec::new(),
            box_shown: !dragging,
            rotation_shown: false,
            warp_points: points,
            warp_lines: Vec::new(),
        })
    }

    // ---- presses ----

    pub(super) fn warp_effect_pressing(&self) -> bool {
        self.wf.drag.is_some()
    }

    /// The transform tool goes down at screen point `at` on the selected Warp effect: on a point
    /// it takes the point, elsewhere on the picture the picture. False when it is off the picture.
    pub(super) fn warp_effect_begin(&mut self, at: Vec2) -> bool {
        self.wf.menu = None;
        let Some(host) = self.warp_host() else { return false };
        let editable = self.clip().and_then(|c| c.layers.get(self.layer)).is_some_and(|r| !r.locked && r.visible)
            && (host.row
                || self
                    .current_drawing()
                    .and_then(|d| d.layers.get(self.selected_drawing_layer()))
                    .is_some_and(|l| !l.locked && l.visible));
        if self.playing() || !editable {
            return false;
        }
        let (Some((w, _)), Some(b), Some(to)) = (self.warp_shown(host), self.warp_box(host), self.warp_to_screen(host))
        else {
            return false;
        };
        let Some(finger) = self.on_warp_box(host, at) else { return false };
        let reach = (HANDLE / 2.0 + HIT_PADDING) * self.reach_density();
        let screen = |k: usize| {
            let q = w.point(k);
            to.apply(Vec2::new(b[0] + q.x * (b[2] - b[0]), b[1] + q.y * (b[3] - b[1])))
        };
        let point = (0..WARP_SIDE * WARP_SIDE)
            .map(|k| (k, screen(k)))
            .filter(|(_, p)| (at.x - p.x).abs() <= reach && (at.y - p.y).abs() <= reach)
            .min_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at)))
            .map(|(k, _)| k);
        let grab = match point {
            Some(k) => WarpGrab::Point(k),
            None => match w.hit(finger) {
                Some(p) => WarpGrab::Surface { at: p },
                None => return false,
            },
        };
        self.wf.drag = Some(WarpDrag { host, grab, from: at, moved: false, before: self.snapshot(), start: w, finger });
        self.changed();
        true
    }

    /// The press goes on to screen point `at`: the point taken goes under the finger, or the
    /// picture's points follow it by their weights; each move starts again from the warp as the
    /// press found it.
    pub(super) fn warp_effect_to(&mut self, at: Vec2) {
        let density = self.viewport.density.max(1e-3);
        let Some(drag) = self.wf.drag.as_mut() else { return };
        if !drag.moved && at.distance(drag.from) < TAP_SLOP * density {
            return;
        }
        drag.moved = true;
        let drag = drag.clone();
        let Some(now) = self.on_warp_box(drag.host, at) else { return };
        let mut w = drag.start;
        match drag.grab {
            WarpGrab::Point(k) => {
                let (i, j) = (k % WARP_SIDE, k / WARP_SIDE);
                if let Some(o) = w.offsets.get_mut(k) {
                    *o = now - Vec2::new(i as f32 / 3.0, j as f32 / 3.0);
                }
                w.bring_to_front(k);
            }
            WarpGrab::Surface { at: start } => {
                let weights = surface_weights(start);
                let delta = now - drag.finger;
                for (o, wt) in w.offsets.iter_mut().zip(weights) {
                    *o = *o + delta * wt;
                }
                // the points it moves come to the front, the most moved last (in front of all)
                let mut moved: Vec<(usize, f32)> =
                    weights.iter().copied().enumerate().filter(|(_, wt)| *wt > 0.0).collect();
                moved.sort_by(|a, b| a.1.total_cmp(&b.1));
                for (k, _) in moved {
                    w.bring_to_front(k);
                }
            }
        }
        self.project = drag.before.project.clone();
        if !self.write_warp(drag.host, &w) {
            // the bones move it: nothing changes, the press goes on doing nothing
            self.project = drag.before.project;
        }
        self.changed();
    }

    /// The press ends: a drag becomes one undo step, a tap on a point opens its depth menu.
    pub(super) fn warp_effect_end(&mut self) {
        let Some(drag) = self.wf.drag.take() else { return };
        if !drag.moved {
            if let WarpGrab::Point(k) = drag.grab {
                self.wf.menu = Some((k, drag.from));
            }
            self.changed();
            return;
        }
        if self.project != drag.before.project {
            self.record_step(Step::Warp, drag.before);
            self.merging = None;
        }
        self.changed();
    }

    /// The press is called off: the warp goes back.
    pub(super) fn warp_effect_cancel(&mut self) {
        if let Some(drag) = self.wf.drag.take() {
            if drag.moved {
                self.restore(drag.before);
            }
            self.changed();
        }
    }

    /// Writes warp `w` (offsets and depths) into the effect: the effect shown and effects turned
    /// on; each point's channels keyed by the keyframe rules, else its plain offset; its depths
    /// plainly. False (with a notice) when bones move the warp.
    fn write_warp(&mut self, host: WarpHost, w: &Warp) -> bool {
        if self.warp_shown(host).is_some_and(|(_, skinned)| skinned) {
            self.notice = Some(BONES_NOTICE.into());
            return false;
        }
        if !w.offsets.iter().all(|o| o.is_finite()) {
            return false;
        }
        let local = self.effect_frame(host.row);
        let adds = self.auto_keys && self.keyframe_mode;
        let first = self.first_frame_key;
        let easing = self.default_easing.clone();
        self.effects_enabled = true;
        let Some(e) = self.effect_list_mut(host.row).and_then(|l| l.iter_mut().find(|e| e.id == host.effect)) else {
            return false;
        };
        e.visible = true;
        let EffectKind::Warp(plain) = &mut e.kind else { return false };
        let rest = *plain;
        for (k, o) in w.offsets.iter().enumerate() {
            let (i, j) = (k % WARP_SIDE, k / WARP_SIDE);
            let was = rest.offsets.get(k).copied().unwrap_or(Vec2::ZERO);
            let mut plain_o = was;
            for (x, v, base) in [(true, o.x, was.x), (false, o.y, was.y)] {
                let id = warp::channel(x, i, j);
                let keyed = e.keyframes.channel(&id).is_some_and(|c| !c.keys.is_empty());
                if keyed || adds {
                    let base = first.then_some(KeyValue::Float(base));
                    super::keys::key(&mut e.keyframes, &id, local, KeyValue::Float(v), &easing, base);
                } else if x {
                    plain_o.x = v;
                } else {
                    plain_o.y = v;
                }
            }
            if let EffectKind::Warp(plain) = &mut e.kind
                && let Some(slot) = plain.offsets.get_mut(k)
            {
                *slot = plain_o;
            }
        }
        if let EffectKind::Warp(plain) = &mut e.kind {
            plain.depths = w.depths;
            plain.custom = w.custom;
        }
        true
    }

    // ---- the depth menu ----

    /// The depth menu a tap on a point opened, pointing at where it was tapped.
    pub(super) fn warp_depth_menu(&self) -> Option<TransformMenu> {
        let (_, at) = self.wf.menu?;
        self.warp_host()?;
        let density = self.viewport.density.max(1e-3);
        let item = |action, label: &str| TransformMenuItem { action, label: label.to_owned() };
        Some(TransformMenu {
            x: at.x / density,
            y: at.y / density,
            width: DEPTH_MENU_WIDTH,
            groups: vec![vec![
                item(TransformAction::WarpFront, "Move to Front"),
                item(TransformAction::WarpMiddle, "Move to Middle"),
                item(TransformAction::WarpBack, "Move to Back"),
            ]],
        })
    }

    pub(super) fn close_warp_menu(&mut self) -> bool {
        self.wf.menu.take().is_some()
    }

    /// A depth menu row: the point's depth set by hand, written as a drag's change is (one undo
    /// step).
    pub(super) fn warp_depth_action(&mut self, action: TransformAction) -> bool {
        let z = match action {
            TransformAction::WarpFront => FRONT,
            TransformAction::WarpMiddle => MIDDLE,
            TransformAction::WarpBack => BACK,
            _ => return false,
        };
        let Some((k, _)) = self.wf.menu.take() else { return false };
        let Some(host) = self.warp_host() else { return false };
        let Some((mut w, _)) = self.warp_shown(host) else { return false };
        w.set_depth(k, z);
        let before = self.snapshot();
        if !self.write_warp(host, &w) {
            self.changed();
            return false;
        }
        let changed = self.project != before.project;
        if changed {
            self.record_step(Step::Warp, before);
            self.merging = None;
        }
        self.changed();
        changed
    }

    // ---- Warp mode and its alert ----

    /// Warp mode picked with no selection: the layer's Warp effect (the selected one, else its
    /// first) is selected; without one the alert asks what to do. Whether Warp mode is on.
    pub(super) fn pick_warp_mode(&mut self) -> bool {
        let existing = self.effect_list(false).and_then(|l| {
            let warps = || l.iter().filter(|e| matches!(e.kind, EffectKind::Warp(_)));
            warps().find(|e| Some(e.id) == self.effect_pick).or_else(|| warps().next()).map(|e| e.id)
        });
        match existing {
            Some(id) => {
                self.set_effect_pick(Some(id));
                self.warp_picked();
                true
            }
            None => {
                self.wf.asking = Some(ScalingMode::Warp);
                self.changed();
                false
            }
        }
    }

    /// The alert asking what Warp (or Perspective) mode should do, while it is up.
    pub fn warp_prompt(&self) -> Option<WarpPrompt> {
        let mode = self.wf.asking?;
        let pixel = self
            .current_drawing()
            .and_then(|d| d.layers.get(self.selected_drawing_layer()))
            .is_some_and(|l| l.is_pixel());
        let (title, word) = if mode == ScalingMode::Perspective {
            ("Perspective Effect", "perspective")
        } else {
            ("Warp Effect", "warp")
        };
        let message = if pixel {
            format!(
                "Nothing is selected. Add a {word} effect to this layer, which can be animated, or bend its pixels once?"
            )
        } else {
            format!("Add a {word} effect to this layer? It can be animated.")
        };
        Some(WarpPrompt { title: title.to_owned(), message, edit_contents: pixel })
    }

    /// The alert's answer: a Warp (or Perspective) effect added (and selected, a notice saying so),
    /// the layer's pixels lifted to bend once, or nothing.
    pub fn answer_warp_prompt(&mut self, answer: WarpAnswer) -> bool {
        let Some(mode) = self.wf.asking.take() else { return false };
        self.changed();
        match answer {
            WarpAnswer::AddEffect => {
                let (kind, notice) = if mode == ScalingMode::Perspective {
                    (effects::PERSPECTIVE, super::perspective_effect::ADDED_NOTICE)
                } else {
                    (effects::WARP, ADDED_NOTICE)
                };
                if !self.add_effect(false, kind) {
                    return false;
                }
                self.notice = Some(notice.into());
                true
            }
            WarpAnswer::EditLayerContents => {
                self.sel.asking = Some(mode);
                self.answer_scaling_prompt(true)
            }
            WarpAnswer::Cancel => false,
        }
    }
}

#[cfg(test)]
mod tests;
