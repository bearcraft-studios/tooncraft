//! The transform tool on several selected layers and rows at once: one box round them all (each
//! one's box as it shows, upright on the canvas, joined) that then turns and scales with the
//! gesture about its middle (about the temporary pivot while that is on). Every move, turn, scale
//! and flip of the box moves, turns, scales and flips each of them by the same change, each keyed
//! on its own frames by the usual rules.
//!
//! What the box holds: the selected layer of the current drawing (or the selected row, when it is a
//! group of rows), the layers selected beside it, and for each row selected beside the selected one
//! its drawing's layers on the frame (or the row itself, a group of rows). Any of them hidden or
//! locked: no box at all.

use std::f32::consts::{PI, TAU};

use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::Id;
use tooncraft_engine::transform::Transform;

use super::{Framed, Rule, aabb, content_bounds, flipped, middle};
use crate::editor::Editor;
use crate::editor::Step;

/// One of the things the box moves: a layer of a row's drawing on the frame, or a group of rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) struct Part {
    pub row: Id,
    pub layer: Option<Id>,
}

/// The box round several things: what it frames, the box (canvas units), how the gesture has moved
/// it since, and each part's transform and box on the canvas as the box last left them (any other
/// change, a part drawn on, undone or showing another drawing among them, makes the box again,
/// upright round them).
#[derive(Clone, Debug, PartialEq)]
pub(in crate::editor) struct MultiBox {
    pub parts: Vec<Part>,
    pub bounds: [f32; 4],
    pub transform: Transform,
    pub left: Vec<Transform>,
    pub shown: Vec<Option<[f32; 4]>>,
}

/// A part as it is on the frame: its transform there (keys over plain values), the map from its
/// parent to the canvas, and the frame its keys count.
struct PartNow {
    now: Transform,
    parent: Affine,
    local: i64,
}

/// The turn and scale alone.
fn linear(m: Affine) -> Affine {
    Affine { e: 0.0, f: 0.0, ..m }
}

impl Editor {
    /// What the box frames: none while fewer than two things are selected (the tool works on the
    /// one as before); empty while any of them is hidden or locked.
    pub(in crate::editor) fn multi_parts(&self) -> Option<Vec<Part>> {
        if self.secondary_rows.is_empty() && self.secondary_layers.is_empty() {
            return None;
        }
        let clip = self.clip()?;
        let mut parts: Vec<Part> = Vec::new();
        let mut blocked = false;
        let mut add = |p: Part, shows: bool| {
            blocked |= !shows;
            if !parts.contains(&p) {
                parts.push(p);
            }
        };
        let free = |visible: bool, locked: bool| visible && !locked;
        let row = clip.layers.get(self.layer)?;
        if row.is_group() {
            add(Part { row: row.id, layer: None }, free(row.visible, row.locked));
        } else if let Some(d) = self.current_drawing() {
            let chosen = d.layers.get(self.selected_drawing_layer()).map(|l| l.id);
            for l in d.layers.iter().filter(|l| Some(l.id) == chosen || self.secondary_layers.contains(&l.id)) {
                add(
                    Part { row: row.id, layer: Some(l.id) },
                    free(row.visible, row.locked) && free(l.visible, l.locked),
                );
            }
        }
        for id in &self.secondary_rows {
            let Some(r) = clip.layers.iter().find(|r| r.id == *id) else { continue };
            if r.is_group() {
                add(Part { row: r.id, layer: None }, free(r.visible, r.locked));
                continue;
            }
            let Some(d) = r.drawing_at(self.frame).and_then(|i| r.drawings.get(i)) else { continue };
            for l in d.layers.iter().filter(|l| l.depth == 0) {
                add(Part { row: r.id, layer: Some(l.id) }, free(r.visible, r.locked) && free(l.visible, l.locked));
            }
        }
        if parts.len() < 2 {
            return None;
        }
        Some(if blocked { Vec::new() } else { parts })
    }

    /// Whether the tool works on several things at once now.
    pub fn transforms_several(&self) -> bool {
        self.multi_parts().is_some_and(|p| !p.is_empty())
    }

    fn part_now(&self, p: Part) -> Option<PartNow> {
        let clip = self.clip()?;
        let row = clip.layers.iter().find(|r| r.id == p.row)?;
        let at = i64::from(self.frame) - 1;
        let Some(id) = p.layer else {
            let now = row.transform.tweened(&row.keyframes, at);
            return Some(PartNow { now, parent: row.parents_at_frame(self.frame, false), local: at });
        };
        let d = row.drawings.get(row.drawing_at(self.frame)?)?;
        let l = d.layers.iter().find(|l| l.id == id)?;
        let local = i64::from(self.frame) - i64::from(d.start);
        let now = l.transform.tweened(&l.keyframes, local);
        // the parent's map: the layer's world with its own transform taken off
        let world = row.world_of(l, self.frame, local, clip.fps, false);
        let parent = now.matrix().inverse().map_or(world, |inv| inv.then(world));
        Some(PartNow { now, parent, local })
    }

    /// A part's box as it shows on the canvas, upright.
    fn part_box(&mut self, p: Part) -> Option<[f32; 4]> {
        let (frame, fx) = (self.frame, self.effects_shown());
        let clip = crate::editor::open_clip_of(&self.project, self.scene, self.entered.last().map(|e| e.clip))?;
        let cache = &mut self.xf.bounds;
        let k = clip.layers.iter().position(|r| r.id == p.row)?;
        let row = clip.layers.get(k)?;
        let (b, world) = match p.layer {
            None => {
                (clip.row_group_bounds(k, frame, fx, |_, l| content_bounds(cache, l))?, row.group_matrix_at(frame, fx))
            }
            Some(id) => {
                let d = row.drawings.get(row.drawing_at(frame)?)?;
                let j = d.layers.iter().position(|l| l.id == id)?;
                let l = d.layers.get(j)?;
                let local = i64::from(frame) - i64::from(d.start);
                if l.is_group() {
                    let b = d.group_bounds(j, local, clip.fps, fx, |l| content_bounds(cache, l))?;
                    (b, row.world_of(l, frame, local, clip.fps, false))
                } else {
                    let r = content_bounds(cache, l);
                    if r.is_empty() {
                        return None;
                    }
                    ([r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32], row.world_of(l, frame, local, clip.fps, fx))
                }
            }
        };
        let [x0, y0, x1, y1] = b;
        let corners: Vec<Vec2> =
            [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(|&(x, y)| world.apply(Vec2::new(x, y))).collect();
        Some(aabb(&corners))
    }

    /// The box round `parts`: kept while they are as it left them, else made again round them.
    pub(super) fn multi_framed(&mut self, parts: &[Part]) -> Option<Framed> {
        let nows: Vec<Transform> = parts.iter().map(|p| self.part_now(*p).map(|n| n.now)).collect::<Option<_>>()?;
        // (each part's box as it shows now: one drawn on or undone with no transform changed, or a
        // group of rows showing other drawings on another frame, makes the box again)
        let shown: Vec<Option<[f32; 4]>> = parts.iter().map(|p| self.part_box(*p)).collect();
        let kept = self
            .xf
            .multi
            .as_ref()
            .filter(|m| m.parts == parts && m.left == nows && m.shown == shown)
            .map(|m| (m.bounds, m.transform));
        let (bounds, mut transform) = match kept {
            Some(k) => k,
            None => {
                let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
                for [x0, y0, x1, y1] in shown.iter().flatten() {
                    b = [b[0].min(*x0), b[1].min(*y0), b[2].max(*x1), b[3].max(*y1)];
                }
                if !(b.iter().all(|v| v.is_finite()) && b[0] < b[2] && b[1] < b[3]) {
                    self.xf.multi = None;
                    return None;
                }
                let t = Transform { auto_pivot: false, ..Transform::still_at(middle(b)) };
                self.xf.multi = Some(MultiBox { parts: parts.to_vec(), bounds: b, transform: t, left: nows, shown });
                (b, t)
            }
        };
        // without the temporary pivot it turns and scales about its middle
        if !self.sel.temporary_pivot {
            transform = transform.with_pivot(middle(bounds));
        }
        let screen = self.view.to_screen();
        Some(Framed {
            bounds,
            pivot: transform.pivot_point(),
            parent: screen,
            full: transform.matrix().then(screen),
            was: transform,
            lift: false,
            target: None,
            multi: true,
            points: false,
            cut: false,
            peg: false,
        })
    }

    /// The layers the box holds, left out of what snapping pulls to.
    pub(super) fn multi_skip(&self) -> Vec<Id> {
        self.xf.multi.as_ref().map(|m| m.parts.iter().filter_map(|p| p.layer).collect()).unwrap_or_default()
    }

    /// Keeps the box as moved to `t`, its parts as they are now.
    pub(super) fn keep_multi(&mut self, t: Transform) {
        let Some(parts) = self.xf.multi.as_ref().map(|m| m.parts.clone()) else { return };
        let nows: Option<Vec<Transform>> = parts.iter().map(|p| self.part_now(*p).map(|n| n.now)).collect();
        let shown: Vec<Option<[f32; 4]>> = parts.iter().map(|p| self.part_box(*p)).collect();
        if let (Some(m), Some(nows)) = (self.xf.multi.as_mut(), nows) {
            m.transform = t;
            m.left = nows;
            m.shown = shown;
        }
    }

    /// The box moved from `was` to `new`: each part changed the same way (a moved pivot moves none).
    pub(super) fn apply_multi(&mut self, was: &Transform, new: &Transform, pivot_only: bool) {
        let Some(parts) = self.xf.multi.as_ref().map(|m| m.parts.clone()) else { return };
        if !pivot_only {
            let Some(inv) = was.matrix().inverse() else { return };
            let d = inv.then(new.matrix());
            let turn = new.rotation - was.rotation;
            for p in &parts {
                self.move_part(*p, d, turn, None);
            }
            self.settle_groups();
        }
        self.keep_multi(*new);
    }

    /// Part `p` changed by `d` (canvas to canvas; turned by `turn`), or mirrored by it (`flip`:
    /// across or not): its pivot carried, its turn and scale those that show the same, nearest
    /// to the turn it had.
    fn move_part(&mut self, p: Part, d: Affine, turn: f32, flip: Option<bool>) {
        let Some(PartNow { now, parent, local }) = self.part_now(p) else { return };
        let Some(back) = parent.inverse() else { return };
        let position = back.apply(d.apply(parent.apply(now.position)));
        let new = match flip {
            Some(across) => Transform { position, ..flipped(now, parent.then(self.view.to_screen()), across) },
            None => {
                let Some(lback) = linear(parent).inverse() else { return };
                let m = now.linear().then(linear(parent)).then(linear(d)).then(lback);
                let sx = m.a.hypot(m.b);
                if sx.is_nan() || sx <= 1e-9 {
                    return;
                }
                let sy = m.determinant() / sx;
                let expected = now.rotation + turn;
                let near = |r: f32| r + TAU * ((expected - r) / TAU).round();
                let (a, b) = (near(m.b.atan2(m.a)), near(m.b.atan2(m.a) + PI));
                let (rotation, scale) = if (a - expected).abs() <= (b - expected).abs() {
                    (a, Vec2::new(sx, sy))
                } else {
                    (b, Vec2::new(-sx, -sy))
                };
                Transform { position, rotation, scale, ..now }
            }
        };
        self.set_part_transform(p, local, &now, &new);
    }

    /// Writes `new` over part `p` (whose transform at the frame was `was`) through the keyframe
    /// rules.
    fn set_part_transform(&mut self, p: Part, local: i64, was: &Transform, new: &Transform) {
        let (auto, first, easing) =
            (self.auto_keys && self.keyframe_mode, self.first_frame_key, self.default_easing.clone());
        let rule = Rule { local, auto, first, easing: &easing };
        let frame = self.frame;
        // rows following this one in the transform hierarchy move with it as it is dragged
        let followed = self.clip().is_some_and(|c| !c.hierarchy.children_of(p.row).is_empty());
        let Some(row) = self.clip_mut().and_then(|c| c.layers.iter_mut().find(|r| r.id == p.row)) else { return };
        match p.layer {
            None => rule.apply(&mut row.transform, &mut row.keyframes, was, new),
            Some(id) => {
                let Some(d) = row.drawing_at(frame).and_then(|i| row.drawings.get_mut(i)) else { return };
                if let Some(l) = d.layers.iter_mut().find(|l| l.id == id) {
                    rule.apply(&mut l.transform, &mut l.keyframes, was, new);
                }
            }
        }
        if followed {
            self.settle_groups();
        }
    }

    /// The groups holding the box's layers of the current drawing follow their content.
    pub(super) fn recentre_multi(&mut self) {
        let row = self.clip().and_then(|c| c.layers.get(self.layer)).map(|r| r.id);
        let ids: Vec<Id> = self
            .xf
            .multi
            .as_ref()
            .map(|m| m.parts.iter().filter(|p| Some(p.row) == row).filter_map(|p| p.layer).collect())
            .unwrap_or_default();
        for id in ids {
            self.recentre_holders(id);
        }
    }

    /// Flips everything the box holds across (or up and down) the screen's line through the box's
    /// middle. One undo step.
    pub(super) fn flip_several(&mut self, across: bool) -> bool {
        let Some(f) = self.framed().filter(|f| f.multi) else { return false };
        let screen = self.view.to_screen();
        let Some(back) = screen.inverse() else { return false };
        let c = f.full.apply(middle(f.bounds));
        let mirror = if across {
            Affine { a: -1.0, e: 2.0 * c.x, ..Affine::IDENTITY }
        } else {
            Affine { d: -1.0, f: 2.0 * c.y, ..Affine::IDENTITY }
        };
        let d = screen.then(mirror).then(back);
        let boxed = Transform { position: d.apply(f.was.position), ..flipped(f.was, screen, across) };
        let parts = self.xf.multi.as_ref().map(|m| m.parts.clone()).unwrap_or_default();
        self.step(Step::Flip, |e| {
            for p in &parts {
                e.move_part(*p, d, 0.0, Some(across));
            }
            e.settle_groups();
            e.recentre_multi();
            e.keep_multi(boxed);
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{LayerList, Tool, Viewport};
    use tooncraft_engine::project::Project;

    /// A 200 × 100 canvas shown 1:1: the drawing's two layers each with a 20 × 20 square (the top
    /// one's at (40, 40), the other's at (100, 40)), and a second row whose drawing holds one at
    /// (40, 70); the transform tool picked, the top layer chosen.
    fn editor() -> Editor {
        let mut p = Project::new("t", 200, 100, 24);
        let mut row = p.new_animation_layer("Row 2");
        let mut d = p.new_drawing(1, 10);
        d.layers = vec![p.new_drawing_layer("Lower row")];
        row.drawings = vec![d];
        p.scenes[0].layers.push(row);
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
        assert!(e.add_drawing_layer());
        let black: Vec<u8> = [0, 0, 0, 255].repeat(20 * 20);
        let paint = |e: &mut Editor, row: usize, layer: usize, x: i32, y: i32| {
            let r = e.project.scenes[0].layers.get_mut(row).unwrap();
            let l = &mut r.drawings[0].layers[layer];
            l.pixels.paste(x, y, 20, 20, &black);
            l.settle_pivot();
        };
        paint(&mut e, 0, 0, 40, 40);
        paint(&mut e, 0, 1, 100, 40);
        paint(&mut e, 1, 0, 40, 70);
        for _ in 0..9 {
            e.extend_drawing();
        }
        e.tap_tool(Tool::Pointer);
        e
    }

    fn drag(e: &mut Editor, from: Vec2, to: Vec2) {
        assert!(e.stroke_begin(from, 1.0));
        e.stroke_to(from.lerp(to, 0.5), 1.0);
        e.stroke_to(to, 1.0);
        e.stroke_end();
    }

    fn position(e: &Editor, row: usize, layer: usize) -> Vec2 {
        let r = &e.project.scenes[0].layers[row];
        let l = &r.drawings[0].layers[layer];
        l.transform.tweened(&l.keyframes, 0).position
    }

    fn swipe_layer(e: &mut Editor, index: usize) {
        let id = e.current_drawing().unwrap().layers[index].id;
        e.swipe_entry(LayerList::DrawingLayers, id);
    }

    #[test]
    fn one_box_frames_every_selected_layer_and_moves_them_together() {
        let mut e = editor();
        // one layer: its own box
        assert_eq!(e.transform_gizmo().unwrap().corners[2], crate::editor::GizmoPoint { x: 60.0, y: 60.0 });
        swipe_layer(&mut e, 1);
        assert!(e.transforms_several());
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.corners[0].x, g.corners[0].y, g.corners[2].x, g.corners[2].y), (40.0, 40.0, 120.0, 60.0));
        // no pivot of its own shown; the top bar has no scaling mode
        assert_eq!(g.pivot, None);
        e.set_transform_snapping(false);
        let (a, b) = (position(&e, 0, 0), position(&e, 0, 1));
        drag(&mut e, Vec2::new(80.0, 50.0), Vec2::new(90.0, 55.0));
        assert_eq!(position(&e, 0, 0), a + Vec2::new(10.0, 5.0));
        assert_eq!(position(&e, 0, 1), b + Vec2::new(10.0, 5.0));
        // one undo step takes both back
        assert!(e.undo());
        assert_eq!((position(&e, 0, 0), position(&e, 0, 1)), (a, b));
    }

    #[test]
    fn a_turn_of_the_box_turns_each_about_the_box_s_middle_and_a_flip_mirrors_them() {
        let mut e = editor();
        swipe_layer(&mut e, 1);
        e.set_transform_snapping(false);
        // the box's middle is (80, 50); its rotation handle 50 below the bottom middle
        let g = e.transform_gizmo().unwrap();
        let handle = Vec2::new(g.rotation.x, g.rotation.y);
        let centre = Vec2::new(80.0, 50.0);
        // a quarter turn clockwise: from straight below the middle to its left
        let to = centre + Vec2::new(-(handle.y - centre.y), 0.0);
        drag(&mut e, handle, to);
        let turned = |e: &Editor, i: usize| e.project.scenes[0].layers[0].drawings[0].layers[i].transform.rotation;
        assert!((turned(&e, 0) - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{}", turned(&e, 0));
        assert!((turned(&e, 1) - std::f32::consts::FRAC_PI_2).abs() < 1e-3);
        // each square's middle went round the box's: (50, 50) to (80, 20); (110, 50) to (80, 80)
        let p = position(&e, 0, 0);
        assert!((p - Vec2::new(80.0, 20.0)).length() < 1e-2, "{p:?}");
        let q = position(&e, 0, 1);
        assert!((q - Vec2::new(80.0, 80.0)).length() < 1e-2, "{q:?}");
        // the box stays turned with them
        let g = e.transform_gizmo().unwrap();
        assert!((g.corners[0].x - 90.0).abs() < 1e-2 && (g.corners[0].y - 10.0).abs() < 1e-2, "{:?}", g.corners[0]);
        assert!(e.undo());
        // a flip across mirrors the two about the box's upright middle line
        assert!(e.flip_layer(true));
        assert_eq!(position(&e, 0, 0), Vec2::new(110.0, 50.0));
        assert_eq!(position(&e, 0, 1), Vec2::new(50.0, 50.0));
        let s = |e: &Editor, i: usize| e.project.scenes[0].layers[0].drawings[0].layers[i].transform.scale;
        assert_eq!((s(&e, 0), s(&e, 1)), (Vec2::new(-1.0, 1.0), Vec2::new(-1.0, 1.0)));
    }

    #[test]
    fn a_row_selected_beside_brings_its_layers_and_a_locked_one_stops_the_box() {
        let mut e = editor();
        let row = e.project.scenes[0].layers[1].id;
        e.swipe_entry(LayerList::Rows, row);
        // the chosen layer and the other row's layer (not the drawing's other layer)
        let g = e.transform_gizmo().unwrap();
        assert_eq!((g.corners[0].x, g.corners[0].y, g.corners[2].x, g.corners[2].y), (40.0, 40.0, 60.0, 90.0));
        e.set_transform_snapping(false);
        drag(&mut e, Vec2::new(50.0, 50.0), Vec2::new(50.0, 60.0));
        assert_eq!(position(&e, 1, 0), Vec2::new(50.0, 90.0));
        assert_eq!(position(&e, 0, 1), Vec2::new(110.0, 50.0));
        // a locked one: no box
        e.project.scenes[0].layers[1].locked = true;
        assert!(e.transform_gizmo().is_none());
    }

    #[test]
    fn the_box_round_several_takes_in_what_is_drawn_on_them_undone_and_redone() {
        let mut e = editor();
        // pivots that stay where they are as the layers are drawn on (put by hand), so no
        // transform changes with the drawing
        for l in &mut e.project.scenes[0].layers[0].drawings[0].layers {
            l.transform.auto_pivot = false;
        }
        swipe_layer(&mut e, 1);
        let box_of = |e: &mut Editor| {
            let g = e.transform_gizmo().unwrap();
            (g.corners[0].x, g.corners[0].y, g.corners[2].x, g.corners[2].y)
        };
        assert_eq!(box_of(&mut e), (40.0, 40.0, 120.0, 60.0));
        // more drawn on the chosen layer with the brush, right of and below the box, both layers
        // still selected, then the transform tool taken up again
        e.tap_tool(Tool::Brush);
        assert!(e.stroke_begin(Vec2::new(150.0, 80.0), 1.0));
        e.stroke_to(Vec2::new(160.0, 85.0), 1.0);
        e.stroke_to(Vec2::new(170.0, 90.0), 1.0);
        e.stroke_end();
        e.tap_tool(Tool::Pointer);
        assert!(e.transforms_several());
        let drawn = box_of(&mut e);
        assert!(drawn.0 == 40.0 && drawn.1 == 40.0 && drawn.2 > 165.0 && drawn.3 > 85.0, "{drawn:?}");
        // undone: round the squares alone again; redone: round the stroke too
        assert!(e.undo());
        assert_eq!(box_of(&mut e), (40.0, 40.0, 120.0, 60.0));
        assert!(e.redo());
        assert_eq!(box_of(&mut e), drawn);
    }
}
