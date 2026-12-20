//! The transform tool on paths with a selection: a path layer with fewer than two of its points
//! selected, a vector group (every layer right inside it a path layer) or a vector layer. Each
//! path is cut where it crosses the selection's outline (its curves kept): one that isn't filled
//! along its line, a filled one as an area (the selection's edge closing both parts). Nothing is
//! written yet; the box frames what lies inside (its curves' box, in the layer's own space, or
//! the group's). The first move, turn, scale, flip, perspective or warp writes it, and each one
//! after writes again from the parts the cut kept:
//!
//! - all of a path inside: the path moves in its own layer;
//! - a path that isn't filled: its layer keeps what was outside and gets the moved part beside it;
//! - a filled path: what was outside stays in its layer, and the moved part goes into a copy of
//!   the layer made right above it (made once);
//! - a vector layer's shapes: those outside stay and the moved parts are laid over them.
//!
//! Every layer written loses its points' keys (the path at the frame is kept as it is). The
//! selection follows the parts. One undo step a drag, which also brings back the tool's box as it
//! was. The tool put down (or another layer selected) after anything moved lets the selection go;
//! with nothing moved, nothing changes. Another selection, or the layers changed elsewhere, cut
//! them again.

use std::collections::BTreeMap;

use tooncraft_engine::distort::Distortion;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::groups;
use tooncraft_engine::keyframes::Keyframes;
use tooncraft_engine::project::{DrawingLayer, Id};
use tooncraft_engine::selection::{Area, Selection, Shape};
use tooncraft_engine::transform::Transform;
use tooncraft_engine::vector::cut::{self, Region, Split};
use tooncraft_engine::vector::path::Subpath;
use tooncraft_engine::vector::path_layer::{self, PathArt, rounded};
use tooncraft_engine::vector::{Paint, VectorArt, VectorShape};

use super::{Framed, Target, middle};
use crate::editor::Editor;
use crate::editor::Step;

/// What a cut keeps of one layer: the parts inside and outside, in the layer's own space.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::editor) enum Parts {
    /// A path layer's path (none: nothing on that side), whether it is filled, and the corners
    /// its whole path keeps when none of it was cut off.
    Path {
        inside: Option<Vec<Subpath>>,
        outside: Option<Vec<Subpath>>,
        filled: bool,
        corners: BTreeMap<(usize, usize), f32>,
    },
    /// A vector layer's shapes, each cut by its own fill.
    Shapes { inside: Vec<VectorShape>, outside: Vec<VectorShape> },
}

impl Parts {
    fn inside_runs(&self) -> Vec<Subpath> {
        match self {
            Parts::Path { inside, .. } => inside.clone().unwrap_or_default(),
            Parts::Shapes { inside, .. } => inside.iter().flat_map(|s| s.subpaths.iter().cloned()).collect(),
        }
    }
}

/// One layer the cut holds: its id, the map from its space to the box's (the target's own; none
/// for the target itself), its parts, whether it is locked (left alone, but counted in the box),
/// and the copy made to hold a filled path's moved part.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::editor) struct CutLayer {
    pub layer: Id,
    pub to_target: Affine,
    pub parts: Parts,
    pub locked: bool,
    pub made: Option<Id>,
}

/// What a layer was as the cut last left it: its path, shapes, keys and transform.
type LayerState = (Option<PathArt>, Option<VectorArt>, Keyframes, Transform);

/// The cut of the selected layer: the layers it holds, the box round what lies inside (the
/// target's own space; none when nothing does), how the gesture has moved and bent it since, the
/// selection as it found it and as it shows now, the map from the target to the canvas then, and
/// the layers as it last left them.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::editor) struct CutBox {
    pub target: Id,
    pub layers: Vec<CutLayer>,
    pub bounds: Option<[f32; 4]>,
    pub transform: Transform,
    pub distortion: Distortion,
    pub found: Selection,
    pub selection: Selection,
    pub target_world: Affine,
    pub left: Vec<(Id, LayerState)>,
}

impl CutBox {
    /// Whether it has moved or bent anything.
    pub fn moved(&self) -> bool {
        !self.transform.is_identity() || !self.distortion.is_flat()
    }
}

/// Whether paint `p` shows as a fill: a colour not wholly clear, or a gradient with a stop that
/// isn't.
pub(in crate::editor) fn fill_shows(p: &Paint) -> bool {
    match p {
        Paint::None => false,
        Paint::Colour(c) => c.a > 0.0,
        Paint::Gradient(_) => p.gradient().is_some_and(|g| g.stops.iter().any(|s| s.colour.a > 0.0)),
    }
}

/// Point `x` of box `b` (its own coordinates) where distortion `d` puts it; a box without width
/// or height isn't bent.
pub(super) fn distorted(b: [f32; 4], d: &Distortion, x: Vec2) -> Vec2 {
    let [x0, y0, x1, y1] = b;
    let (w, h) = (x1 - x0, y1 - y0);
    if d.is_flat() || w.abs() < 1e-6 || h.abs() < 1e-6 {
        return x;
    }
    d.place(b, (x.x - x0) / w, (x.y - y0) / h)
}

/// Selection `sel` carried by `f` (canvas to canvas): each area's outline point by point.
fn carried(sel: &Selection, f: impl Fn(Vec2) -> Vec2) -> Selection {
    let areas = sel
        .areas
        .iter()
        .map(|a| Area { shape: Shape::Freehand(a.shape.outline().into_iter().map(&f).collect()), additive: a.additive })
        .collect();
    Selection { areas, ..sel.clone() }
}

/// Corner radii under `m`: each the length of `m`'s linear part on (r/√2, r/√2).
fn scaled_corners(corners: &BTreeMap<(usize, usize), f32>, m: Affine) -> BTreeMap<(usize, usize), f32> {
    let k = std::f32::consts::FRAC_1_SQRT_2;
    corners
        .iter()
        .map(|(at, r)| (*at, Vec2::new(m.a * r * k + m.c * r * k, m.b * r * k + m.d * r * k).length()))
        .collect()
}

/// Path layer `l`'s path made `runs` (its corners `corners`), its points' keys dropped (the path
/// at the frame kept as it is), drawn again.
fn write_path(l: &mut DrawingLayer, runs: Vec<Subpath>, corners: BTreeMap<(usize, usize), f32>) {
    let Some(art) = l.path.as_mut() else { return };
    art.shape.subpaths = runs;
    art.corners = corners;
    l.keyframes.channels.retain(|c| !path_layer::shapes_path(&c.id));
    l.redraw();
    l.settle_pivot();
}

impl Editor {
    /// The layer the transform tool cuts along the selection now: a path layer with fewer than two
    /// of its points selected, a vector layer, or a vector group (layers right inside it, all
    /// path layers); its index and id.
    pub(super) fn cut_target(&self) -> Option<(usize, Id)> {
        if self.tool != crate::editor::Tool::Pointer {
            return None;
        }
        self.sel.area.as_ref()?;
        let Some(Target::Layer(i)) = self.transform_target() else { return None };
        let d = self.current_drawing()?;
        let l = d.layers.get(i)?;
        let takes = if l.is_path() {
            self.selected_on(i).len() < super::points::FEWEST_POINTS
        } else if l.is_vector() {
            true
        } else {
            d.is_vector_group(i)
        };
        takes.then_some((i, l.id))
    }

    /// Whether the transform tool cuts paths along the selection now.
    pub fn transforms_cut(&self) -> bool {
        self.cut_target().is_some()
    }

    /// The map from layer `i`'s own space (a group's too) to the canvas.
    fn own_world(&self, i: usize) -> Option<Affine> {
        let (_, on_screen) = self.target_maps(Target::Layer(i))?;
        Some(on_screen.then(self.view.to_screen().inverse()?))
    }

    /// Layer `id`'s state now (none: not in the current drawing).
    fn layer_state(&self, id: Id) -> Option<LayerState> {
        let l = self.current_drawing()?.layers.iter().find(|l| l.id == id)?;
        Some((l.path.clone(), l.vector.clone(), l.keyframes.clone(), l.transform))
    }

    /// The layers' states as `c` holds them, its copies too.
    fn states_of(&self, c: &CutBox) -> Vec<(Id, LayerState)> {
        let ids = c.layers.iter().flat_map(|l| std::iter::once(l.layer).chain(l.made));
        ids.filter_map(|id| Some((id, self.layer_state(id)?))).collect()
    }

    /// Whether the layers are still as cut `c` left them.
    fn cut_untouched(&self, c: &CutBox) -> bool {
        c.left.iter().all(|(id, state)| self.layer_state(*id).as_ref() == Some(state))
    }

    /// Layer `i` (id `id`) cut along selection `sel`.
    fn make_cut(&self, i: usize, id: Id, sel: &Selection) -> Option<CutBox> {
        let d = self.current_drawing()?;
        let target = d.layers.get(i)?;
        let local = self.local_frame().unwrap_or(0);
        let target_world = self.own_world(i)?;
        let back = target_world.inverse()?;
        let members: Vec<usize> = if target.is_group() { groups::children(&d.layers, i) } else { vec![i] };
        let mut layers = Vec::new();
        let mut bounds: Option<[f32; 4]> = None;
        for m in members {
            let Some(l) = d.layers.get(m) else { continue };
            // a hidden layer of a group is left as it is
            if !l.visible {
                continue;
            }
            let Some(world) = self.drawing_layer_world(m) else { continue };
            let Some(into) = world.inverse() else { continue };
            let region = Region::of(sel, into);
            let parts = if let Some(art) = &l.path {
                let (shape, corners, ..) = art.keyed_at(&l.keyframes, local);
                let baked: Vec<Subpath> = shape
                    .subpaths
                    .iter()
                    .enumerate()
                    .map(|(s, sub)| rounded(sub, |p| corners.get(&(s, p)).copied().unwrap_or(0.0)))
                    .collect();
                let filled = fill_shows(&shape.fill);
                let some = |runs: Vec<Subpath>| (!runs.is_empty()).then_some(runs);
                match cut::cut(&baked, filled, &region, sel.inverted) {
                    Split::Inside => Parts::Path { inside: Some(shape.subpaths), outside: None, filled, corners },
                    Split::Outside => Parts::Path { inside: None, outside: Some(shape.subpaths), filled, corners },
                    Split::Both { inside, outside } => {
                        Parts::Path { inside: some(inside), outside: some(outside), filled, corners: BTreeMap::new() }
                    }
                }
            } else if let Some(art) = &l.vector {
                let (mut inside, mut outside) = (Vec::new(), Vec::new());
                for shape in &art.shapes {
                    match cut::cut(&shape.subpaths, fill_shows(&shape.fill), &region, sel.inverted) {
                        Split::Inside => inside.push(shape.clone()),
                        Split::Outside => outside.push(shape.clone()),
                        Split::Both { inside: a, outside: b } => {
                            if !a.is_empty() {
                                inside.push(VectorShape { subpaths: a, ..shape.clone() });
                            }
                            if !b.is_empty() {
                                outside.push(VectorShape { subpaths: b, ..shape.clone() });
                            }
                        }
                    }
                }
                Parts::Shapes { inside, outside }
            } else {
                continue;
            };
            let to_target = world.then(back);
            let shown: Vec<Subpath> = parts.inside_runs().iter().map(|s| s.mapped(to_target)).collect();
            if let Some(b) = cut::curve_bounds(&shown) {
                bounds = Some(match bounds {
                    Some(a) => [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])],
                    None => b,
                });
            }
            layers.push(CutLayer { layer: l.id, to_target, parts, locked: l.locked, made: None });
        }
        let at = bounds.map_or(Vec2::ZERO, middle);
        let mut c = CutBox {
            target: id,
            layers,
            bounds,
            transform: Transform { auto_pivot: false, ..Transform::still_at(at) },
            distortion: Distortion::default(),
            found: sel.clone(),
            selection: sel.clone(),
            target_world,
            left: Vec::new(),
        };
        c.left = self.states_of(&c);
        Some(c)
    }

    /// Whether the transform tool is pressed on the cut's box.
    fn cut_pressing(&self) -> bool {
        self.xf.drag.as_ref().is_some_and(|d| d.cut)
    }

    /// What the gizmo frames for the cut: none when the transform tool doesn't cut now; nothing to
    /// frame (`Some(None)`) when it cuts but nothing lies inside, or the selection has a soft edge
    /// (which cuts nothing).
    pub(super) fn cut_framed(&mut self) -> Option<Option<Framed>> {
        let Some((i, id)) = self.cut_target() else {
            self.xf.cut = None;
            return None;
        };
        let sel = self.sel.area.clone()?;
        if sel.soft_edge > 0.0 {
            self.xf.cut = None;
            return Some(None);
        }
        let kept = self.xf.cut.as_ref().is_some_and(|c| c.target == id && c.selection == sel && self.cut_untouched(c));
        if !kept && !self.cut_pressing() {
            self.xf.cut = self.make_cut(i, id, &sel);
        }
        let Some(c) = self.xf.cut.as_ref() else { return Some(None) };
        let Some(bounds) = c.bounds else { return Some(None) };
        let bounds = if c.distortion.is_flat() { bounds } else { c.distortion.reach(bounds) };
        let mut transform = c.transform;
        // without the temporary pivot it turns and scales about its middle
        if !self.sel.temporary_pivot {
            transform = transform.with_pivot(middle(bounds));
        }
        let (_, parent) = self.target_maps(Target::Layer(i))?;
        Some(Some(Framed {
            bounds,
            pivot: transform.pivot_point(),
            parent,
            full: transform.matrix().then(parent),
            was: transform,
            lift: false,
            target: None,
            multi: false,
            points: false,
            cut: true,
            peg: false,
        }))
    }

    /// The layers the cut holds (its copies too), left out of what snapping pulls to.
    pub(super) fn cut_skip(&self) -> Vec<Id> {
        let Some(c) = self.xf.cut.as_ref() else { return Vec::new() };
        let mut ids = vec![c.target];
        ids.extend(c.layers.iter().flat_map(|l| std::iter::once(l.layer).chain(l.made)));
        ids
    }

    /// The cut written as moved to `t` and bent by `dist`, from the parts it kept: each layer as
    /// the rules say (see the module), the selection following. Whether anything changed.
    pub(super) fn apply_cut(&mut self, t: Transform, dist: Distortion) -> bool {
        let Some(mut c) = self.xf.cut.clone() else { return false };
        let Some(bounds) = c.bounds else { return false };
        let chosen = self.current_drawing().and_then(|d| d.layers.get(self.selected_drawing_layer())).map(|l| l.id);
        let m = t.matrix();
        let place = |x: Vec2| m.apply(distorted(bounds, &dist, x));
        let bend_lines = !dist.warp.is_flat();
        let mut changed = false;
        for k in 0..c.layers.len() {
            let Some(cl) = c.layers.get(k).cloned() else { continue };
            if cl.locked {
                continue;
            }
            let Some(back) = cl.to_target.inverse() else { continue };
            let f = |x: Vec2| back.apply(place(cl.to_target.apply(x)));
            match &cl.parts {
                Parts::Path { inside: Some(s), outside, filled, corners } => {
                    let moved = cut::bent(s, f, bend_lines);
                    match outside {
                        // all of it inside: it moves in its own layer, its corners with it
                        None => {
                            let corners = scaled_corners(corners, cl.to_target.then(m).then(back));
                            changed |= self.write_layer(cl.layer, |l| write_path(l, moved, corners));
                        }
                        // a line: what is left, then the moved part
                        Some(o) if !*filled => {
                            let mut runs = o.clone();
                            runs.extend(moved);
                            changed |= self.write_layer(cl.layer, |l| write_path(l, runs, BTreeMap::new()));
                        }
                        // an area: what is left stays, the moved part goes into a copy above it
                        Some(o) => {
                            let made = self.cut_copy(cl.layer, cl.made);
                            if let Some(slot) = c.layers.get_mut(k) {
                                slot.made = made;
                            }
                            changed |= self.write_layer(cl.layer, |l| write_path(l, o.clone(), BTreeMap::new()));
                            if let Some(id) = made {
                                changed |= self.write_layer(id, |l| write_path(l, moved, BTreeMap::new()));
                            }
                        }
                    }
                }
                Parts::Shapes { inside, outside } if !inside.is_empty() => {
                    let mut shapes = outside.clone();
                    shapes.extend(
                        inside
                            .iter()
                            .map(|s| VectorShape { subpaths: cut::bent(&s.subpaths, f, bend_lines), ..s.clone() }),
                    );
                    changed |= self.write_layer(cl.layer, |l| {
                        if let Some(art) = l.vector.as_mut() {
                            art.shapes = shapes.into();
                        }
                        l.redraw();
                        l.settle_pivot();
                    });
                }
                _ => {}
            }
        }
        // the selection follows what moved
        let world = c.target_world;
        let into = world.inverse().unwrap_or(Affine::IDENTITY);
        let follows = carried(&c.found, |p| world.apply(place(into.apply(p))));
        c.selection = follows.clone();
        self.set_selection(Some(follows));
        c.transform = t;
        c.distortion = dist;
        // the chosen layer stays chosen wherever the copies put it
        if let Some(k) = chosen.and_then(|id| self.current_drawing()?.layers.iter().position(|l| l.id == id)) {
            self.drawing_layer = k;
        }
        for id in c.layers.iter().map(|l| l.layer) {
            self.recentre_holders(id);
        }
        c.left = self.states_of(&c);
        self.xf.cut = Some(c);
        self.forget_symbol_pictures();
        changed
    }

    /// Runs `f` on layer `id` of the current drawing; whether it changed it.
    fn write_layer(&mut self, id: Id, f: impl FnOnce(&mut DrawingLayer)) -> bool {
        let Some(l) = self.current_drawing_mut().and_then(|d| d.layers.iter_mut().find(|l| l.id == id)) else {
            return false;
        };
        let before = (l.path.clone(), l.vector.clone(), l.keyframes.clone());
        f(l);
        (l.path.clone(), l.vector.clone(), l.keyframes.clone()) != before
    }

    /// The copy of layer `id` holding its filled path's moved part: `made` when it is still there,
    /// else a new copy right above it (its name, style, effects and keys).
    fn cut_copy(&mut self, id: Id, made: Option<Id>) -> Option<Id> {
        let d = self.current_drawing()?;
        if let Some(m) = made.filter(|m| d.layers.iter().any(|l| l.id == *m)) {
            return Some(m);
        }
        let at = d.layers.iter().position(|l| l.id == id)?;
        let original = d.layers.get(at)?.clone();
        let copy = crate::editor::groups::copy_layers(&mut self.project, std::slice::from_ref(&original)).pop()?;
        let made = copy.id;
        self.current_drawing_mut()?.layers.insert(at, copy);
        Some(made)
    }

    /// The cut's box moved from `was` to `new` (a moved pivot moves nothing).
    pub(super) fn apply_cut_move(&mut self, new: &Transform, pivot_only: bool) {
        let dist = self.xf.cut.as_ref().map(|c| c.distortion).unwrap_or_default();
        if pivot_only {
            if let Some(c) = self.xf.cut.as_mut() {
                c.transform = *new;
            }
            return;
        }
        self.apply_cut(*new, dist);
    }

    /// Flips the cut's parts across (or up and down) the screen's line through the box's middle
    /// (its temporary pivot while that is on). One undo step.
    pub(super) fn flip_cut(&mut self, across: bool) -> bool {
        let Some(Some(f)) = self.cut_framed() else { return false };
        let boxed = super::flipped(f.was, f.parent, across);
        let dist = self.xf.cut.as_ref().map(|c| c.distortion).unwrap_or_default();
        self.step(Step::Flip, |e| e.apply_cut(boxed, dist))
    }

    /// The transform tool put down, or another layer selected: when the cut moved anything, the
    /// selection goes; the cut is let go either way.
    pub(in crate::editor) fn commit_cut(&mut self) {
        if self.xf.cut.take().is_some_and(|c| c.moved()) {
            self.clear_selection();
        }
    }

    /// The part of layer `i` that selection `sel` holds, for Copy and Cut, where the layer is a
    /// vector layer, a path layer or a vector group (none for any other): the layers that copy it
    /// (the layer, or the group with its shown members, each holding only what lies inside, its
    /// lines and fills cut along the selection's outline as the transform tool cuts them; none
    /// when nothing does) and the cut's layers, for [`Editor::leave_outside`].
    pub(in crate::editor) fn selected_vector_part(
        &self,
        i: usize,
        sel: &Selection,
    ) -> Option<(Vec<DrawingLayer>, Vec<CutLayer>)> {
        let d = self.current_drawing()?;
        let l = d.layers.get(i)?;
        if !(l.is_vector() || l.is_path() || d.is_vector_group(i)) {
            return None;
        }
        let c = self.make_cut(i, l.id, sel)?;
        if c.bounds.is_none() {
            return Some((Vec::new(), c.layers));
        }
        let mut copy = crate::editor::clipboard::blocks_of(&d.layers, &[i]);
        copy.retain_mut(|m| {
            let Some(part) = c.layers.iter().find(|p| p.layer == m.id) else { return m.is_group() };
            match &part.parts {
                Parts::Path { inside: Some(runs), outside, corners, .. } => {
                    // a path cut in two keeps no corner of its own (its runs are rounded)
                    let corners = if outside.is_none() { corners.clone() } else { BTreeMap::new() };
                    write_path(m, runs.clone(), corners);
                    true
                }
                Parts::Path { inside: None, .. } => false,
                Parts::Shapes { inside, .. } => {
                    if let Some(art) = m.vector.as_mut() {
                        art.shapes = inside.clone().into();
                    }
                    m.redraw();
                    !inside.is_empty()
                }
            }
        });
        Some((copy, c.layers))
    }

    /// Cut: the layers of `parts` (unlocked) left with what lay outside the selection; a path
    /// layer left with nothing goes (a drawing's only layer keeps an empty path). Whether anything
    /// changed.
    pub(in crate::editor) fn leave_outside(&mut self, parts: &[CutLayer]) -> bool {
        let Some(d) = self.current_drawing_mut() else { return false };
        let mut changed = false;
        let mut emptied = Vec::new();
        for p in parts.iter().filter(|p| !p.locked) {
            let Some(t) = d.layers.iter().position(|l| l.id == p.layer) else { continue };
            let Some(l) = d.layers.get_mut(t) else { continue };
            match &p.parts {
                // wholly outside: as it was
                Parts::Path { inside: None, .. } => {}
                Parts::Path { outside: Some(runs), .. } => {
                    write_path(l, runs.clone(), BTreeMap::new());
                    changed = true;
                }
                Parts::Path { outside: None, .. } => {
                    emptied.push(t);
                    changed = true;
                }
                Parts::Shapes { inside, outside } => {
                    if inside.is_empty() {
                        continue;
                    }
                    if let Some(art) = l.vector.as_mut() {
                        art.shapes = outside.clone().into();
                    }
                    l.redraw();
                    l.settle_pivot();
                    changed = true;
                }
            }
        }
        emptied.sort_unstable();
        for t in emptied.into_iter().rev() {
            if d.layers.len() > 1 {
                d.layers.remove(t);
            } else if let Some(l) = d.layers.get_mut(t) {
                write_path(l, Vec::new(), BTreeMap::new());
            }
        }
        if changed {
            d.settle_groups();
            for p in parts {
                self.recentre_holders(p.layer);
            }
            self.changed();
        }
        changed
    }
}

#[cfg(test)]
#[path = "cut_tests.rs"]
mod tests;
