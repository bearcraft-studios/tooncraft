//! Path layers and vector groups in the editor: how the Layers panel shows them, what the tools
//! and menus do with them, and the Properties panel's cards for a path layer (Corner Radius, Path
//! Style, Trim), keyed in keyframe mode.

use std::collections::HashSet;

use crate::editor::Step;
use tooncraft_engine::brush::{LineCap, LineJoin};
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::{Affine, IRect};
use tooncraft_engine::keyframes::{KeyValue, Keyframes};
use tooncraft_engine::project::DrawingLayer;
use tooncraft_engine::vector::path_layer::{self, PathArt};
use tooncraft_engine::vector::{Paint, StrokeAlign};

use tooncraft_engine::groups::{self, Group};
use tooncraft_engine::project::{Drawing, Id, Project};
use tooncraft_engine::vector::trim::{self, Item, Trimmed};
use tooncraft_engine::vector::{Shapes, VectorArt, VectorShape};

use super::effects::{EffectCard, EffectControl, EffectRowKind, Format, colour, row, slider};
use super::keys::OpacityKeying;
use super::vector::{VectorKind, VectorStroke};
use super::{Editor, PathStyle};

/// The Path Style card's lists, in their order.
const ALIGNMENTS: [&str; 3] = ["Inside", "Center", "Outside"];
const CAPS: [&str; 3] = ["Butt", "Round", "Square"];
const JOINS: [&str; 3] = ["Miter", "Round", "Bevel"];

/// The most a stroke width or corner radius goes to.
const MOST_SIZE: f32 = 500.0;

/// Whether `control` is one of a path layer's cards'.
pub fn is_path_control(control: EffectControl) -> bool {
    use EffectControl as C;
    matches!(
        control,
        C::PathFill
            | C::PathStroke
            | C::PathStrokeWidth
            | C::PathAlignment
            | C::PathCap
            | C::PathJoin
            | C::PathStartTrim
            | C::PathEndTrim
            | C::PathCornerRadius
    )
}

/// The channel a path card's slider or well keys, and the name its undo step merges by.
fn channel_of(control: EffectControl) -> Option<(&'static str, &'static str)> {
    use EffectControl as C;
    Some(match control {
        C::PathFill => (path_layer::FILL, "path fill"),
        C::PathStroke => (path_layer::STROKE, "path stroke"),
        C::PathStrokeWidth => (path_layer::STROKE_WIDTH, "path stroke width"),
        C::PathStartTrim => (path_layer::START_TRIM, "path start trim"),
        C::PathEndTrim => (path_layer::END_TRIM, "path end trim"),
        _ => return None,
    })
}

/// Sets `art`'s own value of `channel` (its plain value, where it has no keys).
fn set_plain(art: &mut PathArt, channel: &str, value: &KeyValue) {
    let float = || if let KeyValue::Float(v) = value { Some(*v) } else { None };
    match channel {
        path_layer::FILL | path_layer::STROKE => {
            let KeyValue::Other(v) = value else { return };
            // a colour (clear: none) or a gradient
            let paint = Paint::read(Some(v));
            if channel == path_layer::FILL {
                art.shape.fill = paint;
            } else {
                art.shape.stroke = paint;
            }
        }
        path_layer::STROKE_WIDTH => art.shape.stroke_width = float().unwrap_or(0.0),
        path_layer::START_TRIM => art.start_trim = float().unwrap_or(0.0),
        path_layer::END_TRIM => art.end_trim = float().unwrap_or(1.0),
        _ => {
            let Some((s, p)) = channel.strip_prefix("cr,").and_then(|r| r.split_once(',')) else { return };
            let (Ok(s), Ok(p)) = (s.parse::<usize>(), p.parse::<usize>()) else { return };
            match float().filter(|r| *r > 0.0) {
                Some(r) => art.corners.insert((s, p), r),
                None => art.corners.remove(&(s, p)),
            };
        }
    }
}

/// Keys `channel` of path layer `l` at the current frame with `value` where it has keys or
/// keyframe mode adds them (the first key also on frame 0 when asked, holding its own value), else
/// sets its own value; its picture drawn again. Whether it changed.
fn set_value(keying: &OpacityKeying, l: &mut DrawingLayer, channel: &str, value: KeyValue) -> bool {
    set_values(keying, l, &[channel], &value)
}

/// Sets each of `channels` of path layer `l` to `value` as [`set_value`] does, its picture drawn
/// again once. Whether any changed.
fn set_values(keying: &OpacityKeying, l: &mut DrawingLayer, channels: &[&str], value: &KeyValue) -> bool {
    let Some(art) = l.path.as_mut() else { return false };
    let before = (art.clone(), l.keyframes.clone());
    let had: HashSet<&str> = l.keyframes.channels_of(channels).into_iter().map(|c| c.id.as_str()).collect();
    let (keyed, plain): (Vec<&str>, Vec<&str>) =
        channels.iter().copied().partition(|c| keying.adds() || had.contains(c));
    let own = if keying.first_key() { art.values_at(&Keyframes::default(), &keyed, 0) } else { Vec::new() };
    let mut own = own.into_iter();
    keying.key_all_at(&mut l.keyframes, keyed.into_iter().map(|c| (c, value.clone(), own.next().flatten())));
    for channel in plain {
        set_plain(art, channel, value);
    }
    let changed = l.path.as_ref().is_some_and(|a| *a != before.0) || l.keyframes != before.1;
    if changed {
        l.redraw();
    }
    changed
}

/// Whether a path layer's points are keyed (an eraser leaves such a path alone: its keys would no
/// longer meet the points they key).
pub(super) fn points_keyed(l: &DrawingLayer) -> bool {
    l.keyframes.channels.iter().any(|c| !c.keys.is_empty() && path_layer::shapes_path(&c.id))
}

/// What the eraser cuts in group `g` of `layers`: every visible, unlocked path layer and vector
/// layer in it at any depth (what is inside a hidden group left out); with Only Erase Selected
/// Path Layers (`only`: the layers selected, the selected one with those beside it), unless the
/// group itself is selected, only the selected path layers (vector layers all the same).
fn erased_in_group(layers: &[DrawingLayer], g: usize, only: Option<&[Id]>) -> Vec<usize> {
    let chosen = |k: usize| layers.get(k).is_some_and(|l| only.is_some_and(|ids| ids.contains(&l.id)));
    let whole = only.is_none() || chosen(g);
    let mut out = Vec::new();
    let mut k = g + 1;
    let end = groups::block_end(layers, g);
    while k < end {
        let Some(l) = layers.get(k) else { break };
        if l.is_group() {
            // a hidden group's content isn't erased
            k = if l.visible { k + 1 } else { groups::block_end(layers, k) };
            continue;
        }
        let usable = l.visible && !l.locked;
        if usable && (l.vector.is_some() || (l.is_path() && (whole || chosen(k)))) {
            out.push(k);
        }
        k += 1;
    }
    out
}

/// Where a drawing's layers lie for a stroke on one of them: each one's map into the stroked one's
/// space, at `local` frames into the drawing.
#[derive(Default)]
pub(super) struct Placed {
    pub maps: Vec<(Id, Affine)>,
    pub local: i64,
}

/// The eraser's trim `v` over layers `targets` of drawing `d` (path layers and vector layers, in
/// their order): all their lines looked at together, each where it shows, so a line of one layer is
/// trimmed back to where it meets another's. A path left with nothing goes; one whose points are
/// keyed stays as it is (its keys would no longer meet them), but closes the others off all the
/// same; what shows nothing does neither. Whether anything changed.
fn trim_layers(v: &VectorStroke, d: &mut Drawing, targets: &[usize], placed: &Placed) -> bool {
    struct Part {
        layer: usize,
        shape: usize,
        look: VectorShape,
        map: Affine,
        trims: bool,
    }
    let mut parts: Vec<Part> = Vec::new();
    // (the layers are listed from the top: the bottom one first)
    for &layer in targets.iter().rev() {
        let Some(l) = d.layers.get(layer).filter(|l| l.opacity_at(placed.local) > 0.0) else { continue };
        let map = placed.maps.iter().find(|(id, _)| *id == l.id).map_or(Affine::IDENTITY, |(_, m)| *m);
        if let Some(art) = &l.vector {
            let shapes = art.shapes.iter().cloned().enumerate();
            parts.extend(shapes.map(|(shape, look)| Part { layer, shape, look, map, trims: true }));
        } else if let Some(path) = &l.path {
            let (mut look, corners, _, _) = path.keyed_at(&l.keyframes, placed.local);
            let round = |s: usize, p: usize| corners.get(&(s, p)).copied().unwrap_or(0.0);
            look.subpaths =
                look.subpaths.iter().enumerate().map(|(s, sub)| path_layer::rounded(sub, |p| round(s, p))).collect();
            parts.push(Part { layer, shape: 0, look, map, trims: !points_keyed(l) });
        }
    }
    let (kept, items): (Vec<usize>, Vec<Item>) = parts
        .iter()
        .enumerate()
        .filter_map(|(k, p)| Some((k, Item::of(&p.look, &p.look.subpaths, p.map, p.trims)?)))
        .unzip();
    let trimmed = trim::trim(&items, &v.swipe());
    let changed = !trimmed.is_empty();
    let (mut emptied, mut cut) = (Vec::new(), Vec::new());
    // (the last first, so that those before it keep their numbers when one goes)
    for Trimmed { item, runs, .. } in trimmed.into_iter().rev() {
        let Some(part) = kept.get(item).and_then(|k| parts.get(*k)) else { continue };
        let Some(l) = d.layers.get_mut(part.layer) else { continue };
        if let Some(art) = l.vector.as_mut() {
            if runs.is_empty() && part.shape < art.shapes.len() {
                art.shapes.remove(part.shape);
            } else if let Some(s) = art.shapes.get_mut(part.shape) {
                s.subpaths = runs;
            }
        } else if let Some(path) = l.path.as_mut() {
            if runs.is_empty() {
                emptied.push(part.layer);
                continue;
            }
            path.shape.subpaths = runs;
            // the points are new, its rounded corners among them
            path.corners.clear();
        }
        cut.push(part.layer);
    }
    cut.sort_unstable();
    cut.dedup();
    for t in cut {
        if let Some(l) = d.layers.get_mut(t) {
            l.redraw();
            l.settle_pivot();
        }
    }
    emptied.sort_unstable();
    for t in emptied.into_iter().rev() {
        d.layers.remove(t);
    }
    if changed {
        d.settle_groups();
    }
    changed
}

/// The vector stroke `v` done on layer `i` of drawing `d`: into a vector layer's shapes; a line
/// or shape made into a path layer's empty path; erasing, cut out of what the eraser reaches (a
/// path left with nothing goes): a vector group's paths and vector layers (see
/// [`erased_in_group`]), a path layer's group's in the same way (a path layer in no group alone),
/// a vector layer's shapes; a trim takes pieces of the lines there (see [`trim_layers`], which
/// `placed` is for). Whether anything changed.
pub(super) fn finish_vector_stroke(
    v: &VectorStroke,
    d: &mut Drawing,
    i: usize,
    merge: bool,
    only: Option<&[Id]>,
    placed: &Placed,
) -> bool {
    let erasing = v.kind.erases();
    let Some(l) = d.layers.get_mut(i) else { return false };
    if l.vector.is_some() {
        // drawn again only where the stroke's preview showed and what it changed lies (the whole
        // layer drawn again held each stroke's end up longer the more lines it had: #82)
        let shown = v.shown_area(&l.pixels);
        let Some(art) = l.vector.as_mut() else { return false };
        let changed = v.finish_where(art, merge);
        l.redraw_within(changed.unwrap_or(IRect::EMPTY).union(shown));
        return changed.is_some();
    }
    let is_path = l.is_path();
    let targets: Vec<usize> = if erasing && is_path {
        // a selected path layer erases across the group it is in
        match groups::parent(&d.layers, i).filter(|g| d.layers.get(*g).is_some_and(DrawingLayer::is_group)) {
            Some(g) => erased_in_group(&d.layers, g, only),
            None => vec![i],
        }
    } else if is_path {
        vec![i]
    } else if erasing && d.is_vector_group(i) {
        erased_in_group(&d.layers, i, only)
    } else {
        return false;
    };
    if v.kind == VectorKind::Trim {
        return trim_layers(v, d, &targets, placed);
    }
    let mut changed = false;
    let mut emptied = Vec::new();
    for t in targets {
        let Some(l) = d.layers.get_mut(t) else { continue };
        if let Some(art) = l.vector.as_mut() {
            if v.finish(art, false) {
                l.redraw();
                changed = true;
            }
            continue;
        }
        if erasing && points_keyed(l) {
            continue;
        }
        let Some(path) = l.path.as_mut() else { continue };
        let mut art = VectorArt { shapes: if erasing { vec![path.shape.clone()].into() } else { Shapes::default() } };
        if !v.finish(&mut art, false) {
            continue;
        }
        changed = true;
        match art.shapes.pop() {
            Some(mut shape) => {
                shape.other.clear();
                shape.path_other = std::mem::take(&mut path.shape.path_other);
                path.shape = shape;
                if erasing {
                    // the points are new: no corner keeps its place
                    path.corners.clear();
                }
                l.redraw();
            }
            None => emptied.push(t),
        }
    }
    for t in emptied.into_iter().rev() {
        d.layers.remove(t);
    }
    if changed {
        d.settle_groups();
    }
    changed
}

/// Whether group `index` of `layers` can become one vector layer: at full opacity (no opacity
/// keys), Normal or Pass Through, without effects, not masked, holding right inside it only vector
/// layers and plain path layers (one at least): full opacity, no keys, Normal or Pass Through, no
/// effects, not masked, no rounded corner, not trimmed.
pub(crate) fn becomes_vector_layer(layers: &[DrawingLayer], index: usize) -> bool {
    let Some(g) = layers.get(index).filter(|l| l.is_group()) else { return false };
    let plain_blend =
        |l: &DrawingLayer| matches!(l.blend, b if b == tooncraft_engine::blending::NORMAL || b.is_pass_through());
    let plain = |l: &DrawingLayer| l.opacity == 1.0 && plain_blend(l) && l.effects.is_empty() && !l.masking.clipped;
    if !plain(g) || g.keyframes.channel(tooncraft_engine::keyframes::OPACITY).is_some() {
        return false;
    }
    let children = groups::children(layers, index);
    !children.is_empty()
        && children.iter().filter_map(|&c| layers.get(c)).all(|l| {
            l.is_vector()
                || l.path.as_ref().is_some_and(|p| {
                    plain(l)
                        && l.keyframes.is_empty()
                        && p.corners.values().all(|r| *r <= 0.0)
                        && p.start_trim == 0.0
                        && p.end_trim == 1.0
                })
        })
}

/// Group `index` of `layers` (as [`becomes_vector_layer`] allows) as one vector layer standing
/// for it, `local` frames into its drawing: its name, switches, opacity, blend mode, transform
/// and keys, and every shape of what it held (bottom first), each where it showed in the group.
fn vector_layer_of(
    p: &mut Project,
    layers: &[DrawingLayer],
    index: usize,
    local: i64,
    fps: u32,
) -> Option<DrawingLayer> {
    let g = layers.get(index)?;
    let mut shapes = Vec::new();
    for &c in groups::children(layers, index).iter().rev() {
        let Some(l) = layers.get(c) else { continue };
        let m = l.transform_at(local, fps, false).matrix();
        if let Some(art) = &l.vector {
            shapes.extend(art.shapes.iter().map(|s| s.mapped(m)));
        } else if let Some(path) = &l.path {
            shapes.push(path.shape_at(&l.keyframes, local).mapped(m));
        }
    }
    let mut v = p.new_vector_layer(&g.name);
    v.vector = Some(VectorArt { shapes: shapes.into() });
    v.visible = g.visible;
    v.locked = g.locked;
    v.fill_reference = g.fill_reference;
    v.masking = g.masking;
    v.opacity = g.opacity;
    v.blend = g.blend;
    v.transform = g.transform;
    v.keyframes = g.keyframes.clone();
    v.depth = g.depth;
    v.redraw();
    Some(v)
}

/// Every vector group of `layers` that can become a vector layer made one (inner ones first, so a
/// group that then holds only vector layers follows), at the drawing's first frame. How many.
fn convert_groups(p: &mut Project, layers: &mut Vec<DrawingLayer>, fps: u32) -> usize {
    let mut made = 0;
    for index in (0..layers.len()).rev() {
        if !becomes_vector_layer(layers, index) {
            continue;
        }
        let end = groups::block_end(layers, index);
        if let Some(v) = vector_layer_of(p, layers, index, 0, fps) {
            layers.splice(index..end, [v]);
            made += 1;
        }
    }
    made
}

impl Editor {
    /// Settings › Tools › Brush › Vector Workflow Preference: Vector Group (`true`: a vector brush
    /// draws each stroke as a path layer in a group) or Vector Layer.
    pub fn set_vector_groups(&mut self, on: bool) {
        self.vector_groups = on;
    }

    /// Puts a new empty path layer where a vector brush's stroke goes in the Vector Group workflow,
    /// layer `k` of the current drawing being selected: into a selected group (at its top; at its
    /// bottom with a brush that draws behind), beside a layer inside a group (right above it; at
    /// the group's bottom drawing behind), else into a new folded group ("Layer N", Pass Through)
    /// put above the layer. Selects it and returns its index.
    pub(super) fn place_path_stroke(&mut self, k: usize, behind: bool) -> Option<usize> {
        let names: Vec<String> = self.current_drawing()?.layers.iter().map(|l| l.name.clone()).collect();
        let shape_name = Project::free_name("Shape", names.iter().map(String::as_str));
        let group_name = Project::free_name("Layer", names.iter().map(String::as_str));
        let mut path = self.project.new_path_layer(&shape_name, PathArt::default());
        let mut group = self.project.new_layer_group(&group_name);
        group.group = Some(Group { collapsed: true, ..Group::default() });
        let d = self.current_drawing_mut()?;
        let target = d.layers.get(k)?;
        let at = if target.is_group() {
            path.depth = target.depth + 1;
            if behind { groups::block_end(&d.layers, k) } else { k + 1 }
        } else if let Some(parent) = groups::parent(&d.layers, k) {
            path.depth = target.depth;
            if behind { groups::block_end(&d.layers, parent) } else { k }
        } else {
            (group.depth, path.depth) = (0, 1);
            d.layers.insert(k, group);
            k + 1
        };
        d.layers.insert(at.min(d.layers.len()), path);
        d.settle_groups();
        self.drawing_layer = at;
        Some(at)
    }

    /// Whether layer `index`'s menu offers Create Vector Group: a vector layer.
    pub fn can_create_vector_group(&self, index: usize) -> bool {
        self.current_drawing().and_then(|d| d.layers.get(index)).is_some_and(DrawingLayer::is_vector)
    }

    /// Whether layer `index`'s menu offers Create Vector Layer: a group at full opacity (no opacity
    /// keys), Normal or Pass Through, without effects, not masked, holding right inside it only
    /// vector layers and plain path layers (one at least): full opacity, no keys, Normal or Pass
    /// Through, no effects, not masked, no rounded corner, not trimmed.
    pub fn can_create_vector_layer(&self, index: usize) -> bool {
        self.current_drawing().is_some_and(|d| becomes_vector_layer(&d.layers, index))
    }

    /// Create Vector Group on vector layer `index`: a folded group in its place, taking its name,
    /// switches, opacity, transform, keys, effects and blend mode (Normal made Pass Through),
    /// holding one path layer a shape in the shapes' order ("Shape N", each placed where it shows,
    /// its pivot on its path's middle). One undo step; the group is selected.
    pub fn create_vector_group(&mut self, index: usize) -> bool {
        if !self.can_create_vector_group(index) || self.refuse_layer_edit(index) || self.refuse_row_edit() {
            return false;
        }
        self.step(Step::NewVectorGroup, |e| {
            let Some(d) = e.current_drawing() else { return false };
            let Some(v) = d.layers.get(index).cloned() else { return false };
            let mut names: Vec<String> = d.layers.iter().map(|l| l.name.clone()).collect();
            let shapes = v.vector.clone().unwrap_or_default().shapes;
            let mut group = e.project.new_layer_group(&v.name);
            group.visible = v.visible;
            group.locked = v.locked;
            group.fill_reference = v.fill_reference;
            group.masking = v.masking;
            group.opacity = v.opacity;
            group.transform = v.transform;
            group.keyframes = v.keyframes.clone();
            group.effects = v.effects.clone();
            group.blend = if v.blend == tooncraft_engine::blending::NORMAL { group.blend } else { v.blend };
            group.group = Some(Group { collapsed: true, ..Group::default() });
            group.depth = v.depth;
            // the bottom shape first, as the file numbers the group's children
            let mut made = Vec::with_capacity(shapes.len());
            for shape in shapes {
                let name = Project::free_name("Shape", names.iter().map(String::as_str));
                names.push(name.clone());
                let art = PathArt { shape: VectorShape { other: Default::default(), ..shape }, ..PathArt::default() };
                let mut l = e.project.new_path_layer(&name, art);
                l.depth = v.depth + 1;
                if let Some(c) = l.content_centre() {
                    l.transform = tooncraft_engine::transform::Transform::still_at(c);
                }
                made.push(l);
            }
            made.reverse();
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.splice(index..=index, std::iter::once(group).chain(made));
            d.settle_groups();
            e.drawing_layer = index;
            e.clear_secondary_in_step()
        })
    }

    /// Create Vector Layer on group `index`: one vector layer in its place, taking its name,
    /// switches, opacity, blend mode, transform and keys, holding every shape of what the group
    /// held (bottom first), each where it showed in the group. One undo step; it is selected.
    pub fn create_vector_layer(&mut self, index: usize) -> bool {
        if !self.can_create_vector_layer(index) || self.refuse_layer_edit(index) || self.refuse_row_edit() {
            return false;
        }
        let (local, fps) = (self.local_frame().unwrap_or(0), self.fps());
        self.step(Step::NewVectorLayer, |e| {
            let Some(d) = e.current_drawing() else { return false };
            let end = groups::block_end(&d.layers, index);
            let layers = d.layers.clone();
            let Some(v) = vector_layer_of(&mut e.project, &layers, index, local, fps) else { return false };
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.splice(index..end, [v]);
            d.settle_groups();
            e.drawing_layer = index;
            e.clear_secondary_in_step()
        })
    }

    /// Settings › Info › Remove Partial Vector Overlaps: in every scene and clip, the outlines of
    /// each vector layer's filled shapes (and each group of filled path layers) cut where they meet
    /// (see [`tooncraft_engine::vector::overlaps`]). The undo history starts afresh after it (it
    /// can't be undone). How many layers and groups changed.
    pub fn remove_partial_overlaps(&mut self) -> usize {
        self.end_stroke();
        self.drop_lift();
        let changed = tooncraft_engine::vector::overlaps::remove_partial_overlaps(&mut self.project);
        self.history = tooncraft_engine::history::History::new(super::UNDO_STEPS);
        self.forget_symbol_pictures();
        self.changed();
        changed
    }

    /// Settings › Info › Convert Vector Groups to Vector Layers: in every scene and clip, every
    /// vector group that can become a vector layer (as Create Vector Layer allows) made one, at
    /// each drawing's first frame, inner ones first. One undo step. How many were.
    pub fn convert_vector_groups(&mut self) -> usize {
        let mut made = 0;
        self.step(Step::VectorGroupsConverted, |e| {
            let p = &mut e.project;
            let mut clips: Vec<tooncraft_engine::project::Clip> = std::mem::take(&mut p.scenes);
            let symbols: Vec<tooncraft_engine::project::Clip> = p.symbols.iter().map(|s| (*s.clip).clone()).collect();
            let scenes = clips.len();
            clips.extend(symbols);
            for clip in &mut clips {
                let fps = clip.fps;
                for d in clip.layers.iter_mut().flat_map(|r| r.drawings.iter_mut()) {
                    let n = convert_groups(p, &mut d.layers, fps);
                    if n > 0 {
                        d.settle_groups();
                        made += n;
                    }
                }
            }
            let symbols = clips.split_off(scenes);
            p.scenes = clips;
            for (s, clip) in p.symbols.iter_mut().zip(symbols) {
                s.clip = clip.into();
            }
            made > 0
        });
        let last = self.current_drawing().map_or(0, |d| d.layers.len().saturating_sub(1));
        self.drawing_layer = self.drawing_layer.min(last);
        made
    }

    /// The selected drawing layer's index when it is a path layer.
    fn path_index(&self) -> Option<usize> {
        let i = self.selected_drawing_layer();
        self.current_drawing()?.layers.get(i)?.is_path().then_some(i)
    }

    /// The most a path layer's stroke width and corner radius go to: 500, or the canvas's longer
    /// side where that is shorter.
    pub fn path_size_most(&self) -> f32 {
        let (w, h) = self.canvas_size();
        (w.max(h) as f32).min(MOST_SIZE)
    }

    /// The Properties panel's cards for a selected path layer, after its Transform card: an
    /// untitled one with Corner Radius, Path Style (Fill, Stroke, Stroke Width, Stroke Alignment,
    /// Cap Style, Join Style) and Trim, their values at the current frame. None for another layer.
    pub fn path_cards(&self) -> Vec<EffectCard> {
        let Some(l) = self.path_index().and_then(|i| self.current_drawing()?.layers.get(i)) else { return Vec::new() };
        let Some(art) = l.path.as_ref() else { return Vec::new() };
        // the first point selected shows its radius (with none selected, every point takes a
        // change: the first one's shows)
        let picked = self.path_index().map(|i| self.selected_on(i).to_vec()).unwrap_or_default();
        let first = picked.first().copied().or_else(|| art.points().first().copied());
        let corner = first.map(|(s, p)| path_layer::corner_channel(s, p));
        // (all that show worked out at once, not the path again for each)
        let ids = [
            corner.as_deref().unwrap_or_default(),
            path_layer::FILL,
            path_layer::STROKE,
            path_layer::STROKE_WIDTH,
            path_layer::START_TRIM,
            path_layer::END_TRIM,
        ];
        let values = art.values_at(&l.keyframes, &ids, self.local_frame().unwrap_or(0));
        let value = |id: &str| ids.iter().zip(&values).find(|(x, _)| **x == id).and_then(|(_, v)| v.clone());
        let float = |id: &str| if let Some(KeyValue::Float(v)) = value(id) { v } else { 0.0 };
        let clear = Rgba::new(0.0, 0.0, 0.0, 0.0);
        let paint = |id: &str| match value(id) {
            Some(KeyValue::Other(v)) => path_layer::fill_value_colour(&v).unwrap_or(clear),
            _ => clear,
        };
        // a well: the colour, or a gradient's stops (the colour then its first stop's)
        let well = |control, label: &str, id: &str| {
            let mut row = colour(control, label, paint(id), true);
            let gradient = match value(id) {
                Some(KeyValue::Other(v)) => Paint::read(Some(&v)).gradient(),
                _ => None,
            };
            if let Some(g) = gradient
                && let Some(first) = g.stops.first()
                && let EffectRowKind::Colour { r, g: green, b, a, stops, .. } = &mut row.kind
            {
                let c = first.colour;
                (*r, *green, *b, *a) = (c.r, c.g, c.b, c.a);
                *stops = super::gradients::stop_views(&g.stops);
            }
            row
        };
        let most = self.path_size_most();
        let radius = corner.as_deref().map_or(0.0, float);
        let s = &art.shape;
        let choice = |control, label: &str, options: &[&str], chosen: u32| {
            let options = options.iter().map(|o| (*o).to_owned()).collect();
            row(control, label, EffectRowKind::Choice { options, chosen })
        };
        let align = match s.align {
            StrokeAlign::Inside => 0,
            StrokeAlign::Center => 1,
            StrokeAlign::Outside => 2,
        };
        let cap = match s.cap {
            LineCap::Butt => 0,
            LineCap::Round => 1,
            LineCap::Square => 2,
        };
        let join = match s.join {
            LineJoin::Miter => 0,
            LineJoin::Round => 1,
            LineJoin::Bevel => 2,
        };
        use EffectControl as C;
        let width = float(path_layer::STROKE_WIDTH);
        vec![
            EffectCard {
                id: l.id,
                title: String::new(),
                rows: vec![slider(C::PathCornerRadius, "Corner Radius", radius, (0.0, most), Format::Px(1))],
            },
            EffectCard {
                id: l.id,
                title: "Path Style".to_owned(),
                rows: vec![
                    well(C::PathFill, "Fill", path_layer::FILL),
                    well(C::PathStroke, "Stroke", path_layer::STROKE),
                    slider(C::PathStrokeWidth, "Stroke Width", width, (0.0, most), Format::Px(1)),
                    choice(C::PathAlignment, "Stroke Alignment", &ALIGNMENTS, align),
                    choice(C::PathCap, "Cap Style", &CAPS, cap),
                    choice(C::PathJoin, "Join Style", &JOINS, join),
                ],
            },
            EffectCard {
                id: l.id,
                title: "Trim".to_owned(),
                rows: vec![
                    slider(
                        C::PathStartTrim,
                        "Start Trim",
                        float(path_layer::START_TRIM),
                        (0.0, 1.0),
                        Format::Percent(0),
                    ),
                    slider(C::PathEndTrim, "End Trim", float(path_layer::END_TRIM), (0.0, 1.0), Format::Percent(0)),
                ],
            },
        ]
    }

    /// A path card's slider moved to `value` (one undo step while it moves): the stroke width
    /// and the corner radius within 0 and [`Editor::path_size_most`], the trims within 0 and 1.
    pub(super) fn set_path_number(&mut self, control: EffectControl, value: f32) -> bool {
        let Some(i) = self.path_index() else { return false };
        let Some(id) = self.current_drawing().and_then(|d| d.layers.get(i)).map(|l| l.id) else { return false };
        if !value.is_finite() {
            return false;
        }
        let (most, keying) = (self.path_size_most(), self.opacity_keying());
        if control == EffectControl::PathCornerRadius {
            let r = value.clamp(0.0, most);
            let picked = self.selected_on(i).to_vec();
            return self.step_merging(Step::PathStyle, ("path corner radius", id), |e| {
                let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) else { return false };
                let all = l.path.as_ref().map(PathArt::points).unwrap_or_default();
                let points = if picked.is_empty() { all } else { picked };
                let corners: Vec<String> = points.iter().map(|(s, p)| path_layer::corner_channel(*s, *p)).collect();
                let corners: Vec<&str> = corners.iter().map(String::as_str).collect();
                set_values(&keying, l, &corners, &KeyValue::Float(r))
            });
        }
        let Some((channel, merge)) =
            channel_of(control).filter(|(c, _)| *c != path_layer::FILL && *c != path_layer::STROKE)
        else {
            return false;
        };
        let v = if control == EffectControl::PathStrokeWidth { value.clamp(0.0, most) } else { value.clamp(0.0, 1.0) };
        // the path tool's new paths take the width last set
        if control == EffectControl::PathStrokeWidth {
            self.set_path_style(PathStyle { width: v, ..self.path_style() });
        }
        self.step_merging(Step::PathStyle, (merge, id), |e| {
            let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) else { return false };
            set_value(&keying, l, channel, KeyValue::Float(v))
        })
    }

    /// A path card's list picked: Stroke Alignment, Cap Style or Join Style (not keyed). One undo
    /// step.
    pub(super) fn choose_path_option(&mut self, control: EffectControl, index: usize) -> bool {
        let Some(i) = self.path_index() else { return false };
        let done = self.edit_drawing_layer(Step::PathStyle, i, |l| {
            let Some(art) = l.path.as_mut() else { return false };
            let before = art.shape.clone();
            let s = &mut art.shape;
            match (control, index) {
                (EffectControl::PathAlignment, 0) => s.align = StrokeAlign::Inside,
                (EffectControl::PathAlignment, 1) => s.align = StrokeAlign::Center,
                (EffectControl::PathAlignment, 2) => s.align = StrokeAlign::Outside,
                (EffectControl::PathCap, 0) => s.cap = LineCap::Butt,
                (EffectControl::PathCap, 1) => s.cap = LineCap::Round,
                (EffectControl::PathCap, 2) => s.cap = LineCap::Square,
                (EffectControl::PathJoin, 0) => s.join = LineJoin::Miter,
                (EffectControl::PathJoin, 1) => s.join = LineJoin::Round,
                (EffectControl::PathJoin, 2) => s.join = LineJoin::Bevel,
                _ => return false,
            }
            let changed = art.shape != before;
            if changed {
                l.redraw();
            }
            changed
        });
        // the path tool's new paths take the alignment, cap and join last picked
        if let Some(s) = self.current_drawing().and_then(|d| d.layers.get(i)).and_then(|l| l.path.as_ref()) {
            let (align, cap, join) = (s.shape.align, s.shape.cap, s.shape.join);
            self.set_path_style(PathStyle { align, cap, join, ..self.path_style() });
        }
        done
    }

    /// Opens the selected path layer's Fill (or `stroke`: Stroke) well: the colour picker shows and
    /// changes it until [`Editor::end_effect_colour`]. False when no path layer is selected.
    pub fn edit_path_colour(&mut self, stroke: bool) -> bool {
        let Some(id) = self.path_index().and_then(|i| self.current_drawing()?.layers.get(i)).map(|l| l.id) else {
            return false;
        };
        let brush_hue = self.colour_target.map_or(self.hue, |(_, h)| h);
        self.colour_target = Some((super::effects::Well::Path { id, stroke }, brush_hue));
        if let Some(c) = self.path_colour(id, stroke) {
            let (h, s, _) = c.to_hsv();
            if s > 0.0 {
                self.hue = h;
            }
        }
        self.changed();
        true
    }

    /// The colour a path layer's well shows at the current frame (`stroke`: its stroke's), clear
    /// for none.
    pub(super) fn path_colour(&self, id: tooncraft_engine::project::Id, stroke: bool) -> Option<Rgba> {
        // a gradient: its selected stop's
        if let Some(g) = self.path_gradient(id, stroke) {
            return g.stops.get(self.gradient_stop_of(g.stops.len())).map(|s| s.colour);
        }
        let l = self.current_drawing()?.layers.iter().find(|l| l.id == id)?;
        let channel = if stroke { path_layer::STROKE } else { path_layer::FILL };
        match l.path.as_ref()?.value_at(&l.keyframes, channel, self.local_frame().unwrap_or(0))? {
            KeyValue::Other(v) => path_layer::fill_value_colour(&v),
            _ => None,
        }
    }

    /// Sets a path layer's fill or stroke colour (straight alpha; a clear one made opaque, so
    /// what is picked shows; `exact`: `c` as it is, alpha and all), keyed as its sliders are.
    /// Changes in a row make one undo step.
    pub(super) fn set_path_colour(
        &mut self,
        id: tooncraft_engine::project::Id,
        stroke: bool,
        c: Rgba,
        exact: bool,
    ) -> bool {
        // a gradient: the colour goes to its selected stop (its alpha kept unless `exact`)
        if let Some(mut g) = self.path_gradient(id, stroke) {
            let i = self.gradient_stop_of(g.stops.len());
            let Some(s) = g.stops.get_mut(i) else { return false };
            s.colour = if exact { c.clamped() } else { c.clamped().with_alpha(s.colour.a) };
            return self.set_path_paint(id, stroke, Paint::of_gradient(&g));
        }
        let was = self.path_colour(id, stroke).map_or(0.0, |w| w.a);
        let c = if exact { c.clamped() } else { c.clamped().with_alpha(if was > 0.0 { was } else { 1.0 }) };
        self.set_path_paint(id, stroke, Paint::Colour(c))
    }

    /// Sets a path layer's fill or stroke to `paint`, keyed as its sliders are; changes in a row
    /// make one undo step.
    pub(super) fn set_path_paint(&mut self, id: tooncraft_engine::project::Id, stroke: bool, paint: Paint) -> bool {
        let Some(i) = self.current_drawing().and_then(|d| d.layers.iter().position(|l| l.id == id)) else {
            return false;
        };
        let keying = self.opacity_keying();
        let channel = if stroke { path_layer::STROKE } else { path_layer::FILL };
        let value = KeyValue::Other(path_layer::fill_value(&paint));
        // the path tool's new paths are stroked (or filled) once a colour is set here
        let style = self.path_style();
        let shown = !paint.is_none();
        self.set_path_style(if stroke {
            PathStyle { stroked: shown, ..style }
        } else {
            PathStyle { filled: shown, ..style }
        });
        self.step_merging(Step::PathColour, (if stroke { "path stroke" } else { "path fill" }, id), |e| {
            let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(i)) else { return false };
            set_value(&keying, l, channel, value)
        })
    }
}

#[cfg(test)]
mod tests {
    use tooncraft_engine::colour::Rgba;
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::groups::Group;
    use tooncraft_engine::keyframes::{self, KeyValue};
    use tooncraft_engine::project::Project;
    use tooncraft_engine::vector::path::Subpath;
    use tooncraft_engine::vector::path_layer::{self, PathArt};
    use tooncraft_engine::vector::{Paint, VectorShape};

    use crate::editor::effects::{EffectControl, EffectRowKind};
    use crate::editor::{Editor, Tool, Viewport};
    use tooncraft_engine::brush::LineCap;

    fn square(x0: f32, y0: f32, x1: f32, y1: f32) -> PathArt {
        let corners = [Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        PathArt {
            shape: VectorShape {
                subpaths: vec![Subpath::polygon(&corners)],
                fill: Paint::Colour(Rgba::new(0.0, 0.0, 1.0, 1.0)),
                ..VectorShape::default()
            },
            ..PathArt::default()
        }
    }

    /// An editor whose drawing holds a folded vector group of two path layers over its pixel
    /// layer, the drawing 10 frames long.
    fn editor() -> Editor {
        let mut p = Project::new("t", 200, 100, 24);
        let mut group = p.new_layer_group("Layer 2");
        group.group = Some(Group { collapsed: false, ..Group::default() });
        let mut a = p.new_path_layer("Shape 1", square(20.0, 20.0, 60.0, 60.0));
        let mut b = p.new_path_layer("Shape 2", square(100.0, 20.0, 140.0, 60.0));
        (a.depth, b.depth) = (1, 1);
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.length = 10;
        for (i, l) in [group, a, b].into_iter().enumerate() {
            d.layers.insert(i, l);
        }
        d.settle_groups();
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e
    }

    #[test]
    fn the_transform_tool_binds_the_colour_button_to_a_path_layer() {
        let green = Rgba::new(0.0, 1.0, 0.0, 1.0);
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        let mut e = editor();
        e.set_colour(green);
        e.select_drawing_layer(1);
        let id = e.current_drawing().unwrap().layers[1].id;
        let stroke = |e: &Editor| e.path_colour(id, true).unwrap();
        let fill = |e: &Editor| e.path_colour(id, false).unwrap();
        // another tool: the brush's colours
        e.tap_tool(Tool::Brush);
        assert_eq!(e.colour().rgb_hex(), 0x00FF00);
        // the transform tool: the stroke is clear and the fill blue, so the fill is in front
        e.tap_tool(Tool::Pointer);
        assert_eq!((e.colour().rgb_hex(), e.colour().a), (0x0000FF, 1.0));
        assert_eq!(e.secondary().a, 0.0, "the clear stroke behind");
        // picked: the fill, one undo step for the picking in a row
        let steps = e.history.len();
        e.set_colour(red);
        e.set_colour_hsv(60.0, 1.0, 1.0);
        assert_eq!((fill(&e).rgb_hex(), stroke(&e).a), (0xFFFF00, 0.0));
        assert_eq!(e.history.len(), steps + 1);
        // swapped, alpha and all: the stroke yellow, the fill clear; the stroke in front now
        e.swap_colours();
        assert_eq!((stroke(&e).rgb_hex(), stroke(&e).a, fill(&e).a), (0xFFFF00, 1.0, 0.0));
        assert_eq!(e.colour().rgb_hex(), 0xFFFF00);
        e.set_colour(red);
        assert_eq!(stroke(&e).rgb_hex(), 0xFF0000);
        // both shown: the stroke in front, the fill behind
        e.swap_colours();
        e.set_colour(green);
        assert_eq!((stroke(&e).a, fill(&e).rgb_hex()), (0.0, 0x00FF00));
        e.swap_colours();
        assert!(e.edit_path_colour(false));
        e.set_colour(Rgba::new(0.0, 0.0, 1.0, 1.0));
        e.end_effect_colour();
        assert_eq!((e.colour().rgb_hex(), e.secondary().rgb_hex()), (0x00FF00, 0x0000FF));
        // a Properties well open has the picker first
        assert!(e.edit_path_colour(false));
        e.set_colour(red);
        assert_eq!((fill(&e).rgb_hex(), stroke(&e).rgb_hex()), (0xFF0000, 0x00FF00));
        e.end_effect_colour();
        // a group or a pixel layer selected: the brush's colour
        e.select_drawing_layer(0);
        assert_eq!(e.colour().rgb_hex(), 0x00FF00);
        e.select_drawing_layer(3);
        e.set_colour(Rgba::BLACK);
        e.select_drawing_layer(1);
        assert_eq!(stroke(&e).rgb_hex(), 0x00FF00, "the path left alone");
    }

    #[test]
    fn the_path_tool_binds_the_colour_button_to_a_path_it_can_edit_and_a_group_to_its_lone_path() {
        let green = Rgba::new(0.0, 1.0, 0.0, 1.0);
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        let mut e = editor();
        e.set_colour(green);
        e.select_drawing_layer(1);
        let id = e.current_drawing().unwrap().layers[1].id;
        let fill = |e: &Editor| e.path_colour(id, false).unwrap();
        // the path tool on a path layer: its fill in front (the stroke is clear), and a pick
        // goes to it rather than to the brush
        e.tap_tool(Tool::Path);
        assert_eq!((e.colour().rgb_hex(), e.secondary().a), (0x0000FF, 0.0));
        e.set_colour(red);
        assert_eq!(fill(&e).rgb_hex(), 0xFF0000);
        // the layer or its row locked or hidden: the tool can't edit it, so the brush's colours
        let set = |e: &mut Editor, f: &dyn Fn(&mut tooncraft_engine::project::DrawingLayer)| {
            if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(1)) {
                f(l);
            }
        };
        set(&mut e, &|l| l.locked = true);
        assert_eq!(e.colour().rgb_hex(), 0x00FF00);
        set(&mut e, &|l| (l.locked, l.visible) = (false, false));
        assert_eq!(e.colour().rgb_hex(), 0x00FF00);
        set(&mut e, &|l| l.visible = true);
        e.project.scenes[0].layers[0].locked = true;
        assert_eq!(e.colour().rgb_hex(), 0x00FF00);
        e.project.scenes[0].layers[0].locked = false;
        assert_eq!(e.colour().rgb_hex(), 0xFF0000);
        // a group of two paths: the brush's colours, with either tool
        e.select_drawing_layer(0);
        assert_eq!(e.colour().rgb_hex(), 0x00FF00);
        e.tap_tool(Tool::Pointer);
        assert_eq!(e.colour().rgb_hex(), 0x00FF00);
        // a group holding one layer, a path layer: that path, with either tool
        if let Some(d) = e.current_drawing_mut() {
            d.layers.remove(2);
            d.settle_groups();
        }
        assert_eq!(e.colour().rgb_hex(), 0xFF0000);
        e.tap_tool(Tool::Path);
        assert_eq!(e.colour().rgb_hex(), 0xFF0000);
        e.set_colour(Rgba::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(fill(&e).rgb_hex(), 0x0000FF);
        assert_eq!(e.colour_fill().map(|f| f.kind), Some(crate::editor::gradients::ColourKind::Solid));
        // another tool: the brush's colours again, and the brush's colour as it was
        e.tap_tool(Tool::Brush);
        assert_eq!(e.colour().rgb_hex(), 0x00FF00);
        assert_eq!(e.colour_fill(), None);
    }

    fn names(e: &Editor) -> Vec<(String, bool)> {
        e.current_drawing()
            .map(|d| d.layers.iter().map(|l| (l.name.clone(), l.is_path())).collect())
            .unwrap_or_default()
    }

    #[test]
    fn the_layers_panel_badges_path_layers_and_vector_groups() {
        let mut e = editor();
        let rows = e.drawing_layers();
        let shape: Vec<(&str, bool, bool, &str)> =
            rows.iter().map(|r| (r.name.as_str(), r.path, r.vector_group, r.kind_label.as_str())).collect();
        assert_eq!(
            shape,
            [
                ("Layer 2", false, true, "Group Layer"),
                ("Shape 1", true, false, "Path Layer"),
                ("Shape 2", true, false, "Path Layer"),
                ("Layer 1", false, false, "Pixel Layer"),
            ]
        );
        e.select_drawing_layer(1);
        assert_eq!(e.property_tabs(), ["Path Layer", "Animation Layer"]);
        // the path layer's thumbnail shows its fill
        let thumb = e.drawing_layer_thumbnail(1, 40, 20).unwrap();
        assert!(thumb.chunks(4).any(|px| px == [0, 0, 255, 255]));
    }

    #[test]
    fn tools_meant_for_pixels_leave_a_path_layer_alone_and_the_fill_recolours_it() {
        let mut e = editor();
        e.select_drawing_layer(1);
        // Lock Transparency is a pixel layer's
        assert!(!e.toggle_layer_alpha_lock(1));
        // the fill tool recolours its path (the vector fill of path layers), no pixels
        e.tap_tool(Tool::Fill);
        let at = e.view().to_screen().apply(Vec2::new(40.0, 40.0));
        assert!(e.stroke_begin(at, 1.0));
        e.stroke_end();
        let l = &e.current_drawing().unwrap().layers[1];
        assert_eq!(l.path.as_ref().unwrap().shape.fill, Paint::Colour(e.colour));
        // a brush draws on a new layer above it, inside the group
        e.tap_tool(Tool::Brush);
        let v = e.view().to_screen();
        assert!(e.stroke_begin(v.apply(Vec2::new(10.0, 80.0)), 1.0));
        e.stroke_to(v.apply(Vec2::new(90.0, 80.0)), 1.0);
        e.stroke_end();
        let after = names(&e);
        assert_eq!(after.len(), 5);
        assert_eq!(after[1], ("Layer 3".to_owned(), false));
        assert_eq!(after[2], ("Shape 1".to_owned(), true));
        assert_eq!(e.current_drawing().unwrap().layers[1].depth, 1);
        // now the group holds a pixel layer: a plain group
        assert!(!e.drawing_layers()[0].vector_group);
    }

    #[test]
    fn clear_empties_a_path_and_rasterize_makes_its_picture_a_pixel_layer() {
        let mut e = editor();
        let shown = e.current_drawing().unwrap().layers[2].pixels.clone();
        assert!(e.can_rasterize_layer(2));
        assert!(e.rasterize_layer(2));
        let l = &e.current_drawing().unwrap().layers[2];
        assert!(l.is_pixel() && l.name == "Shape 2");
        assert_eq!(l.pixels.pixel(120, 40), shown.pixel(120, 40));
        assert!(e.undo());
        assert!(e.current_drawing().unwrap().layers[2].is_path());
        // Clear takes its path and its points' keys away, one undo step
        let id = path_layer::point_channel(0, 1);
        let e2 = Easing::default();
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(1)) {
            let c = l.keyframes.channel_mut(&id, keyframes::POINT).unwrap();
            c.set(0, KeyValue::Point { at: Vec2::new(60.0, 20.0), inward: Vec2::ZERO, outward: Vec2::ZERO }, &e2);
            c.set(9, KeyValue::Point { at: Vec2::new(80.0, 20.0), inward: Vec2::ZERO, outward: Vec2::ZERO }, &e2);
        }
        assert!(e.clear_drawing_layer(1));
        let l = &e.current_drawing().unwrap().layers[1];
        assert!(l.is_path() && l.is_clear() && l.pixels.is_clear());
        assert!(l.keyframes.channel(&id).is_none());
        assert!(!e.clear_drawing_layer(1), "nothing left to clear");
        assert!(e.undo());
        assert!(!e.current_drawing().unwrap().layers[1].is_clear());
    }

    fn cards(e: &Editor) -> Vec<(String, Vec<(String, EffectRowKind)>)> {
        e.path_cards().into_iter().map(|c| (c.title, c.rows.into_iter().map(|r| (r.label, r.kind)).collect())).collect()
    }

    fn slider_value(e: &Editor, card: usize, row: usize) -> f32 {
        match &cards(e)[card].1[row].1 {
            EffectRowKind::Slider { value, .. } => *value,
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn the_path_cards_show_its_style_and_change_it() {
        let mut e = editor();
        assert!(e.path_cards().is_empty(), "the group is selected");
        e.select_drawing_layer(1);
        let c = cards(&e);
        let titles: Vec<&str> = c.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(titles, ["", "Path Style", "Trim"]);
        let labels: Vec<&str> = c[1].1.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, ["Fill", "Stroke", "Stroke Width", "Stroke Alignment", "Cap Style", "Join Style"]);
        assert_eq!(
            c[1].1[0].1,
            EffectRowKind::Colour { r: 0.0, g: 0.0, b: 1.0, a: 1.0, alpha: true, stops: Vec::new() }
        );
        assert!(matches!(c[1].1[1].1, EffectRowKind::Colour { a, .. } if a == 0.0));
        assert!(matches!(&c[1].1[3].1, EffectRowKind::Choice { chosen: 1, options } if options[0] == "Inside"));
        assert!(matches!(&c[2].1[1].1, EffectRowKind::Slider { value, text, .. } if *value == 1.0 && text == "100%"));
        // the stroke width: up to the canvas's longer side here (200, under 500)
        let id = c.len() as u64; // any id: the path cards act on the selected path layer
        assert!(e.set_effect_number(false, id, EffectControl::PathStrokeWidth, 8.0));
        assert_eq!(slider_value(&e, 1, 2), 8.0);
        assert!(e.set_effect_number(false, id, EffectControl::PathStrokeWidth, 9999.0));
        assert_eq!(slider_value(&e, 1, 2), 200.0);
        assert!(e.choose_effect_option(false, id, EffectControl::PathCap, 1));
        assert_eq!(e.current_drawing().unwrap().layers[1].path.as_ref().unwrap().shape.cap, LineCap::Round);
        // the stroke well: picked red, made opaque (it was clear), drawn round the square
        assert!(e.edit_path_colour(true));
        e.set_colour(Rgba::new(1.0, 0.0, 0.0, 1.0));
        e.colour_picker_closed();
        let l = &e.current_drawing().unwrap().layers[1];
        assert_eq!(l.path.as_ref().unwrap().shape.stroke.colour(), Some(Rgba::new(1.0, 0.0, 0.0, 1.0)));
        assert_eq!(l.pixels.pixel(20, 40), [255, 0, 0, 255]);
        // the corner radius rounds every point; the trims cut the stroke's run
        assert!(e.set_effect_number(false, id, EffectControl::PathCornerRadius, 6.0));
        assert_eq!(e.current_drawing().unwrap().layers[1].path.as_ref().unwrap().corners.len(), 4);
        assert_eq!(slider_value(&e, 0, 0), 6.0);
        assert!(e.set_effect_number(false, id, EffectControl::PathEndTrim, 0.25));
        assert_eq!(slider_value(&e, 2, 1), 0.25);
        // each a step of its own: undone one by one
        assert!(e.undo());
        assert_eq!(slider_value(&e, 2, 1), 1.0);
        assert!(e.undo());
        assert!(e.current_drawing().unwrap().layers[1].path.as_ref().unwrap().corners.is_empty());
    }

    #[test]
    fn in_keyframe_mode_the_cards_and_rows_key_a_path_layers_channels() {
        let mut e = editor();
        e.select_drawing_layer(1);
        let labels: Vec<String> = e.key_rows().into_iter().map(|r| r.label).collect();
        assert_eq!(
            labels,
            [
                "Position",
                "Rotation",
                "Scale",
                "Opacity",
                "Control Points",
                "Corner Radius",
                "Fill Color",
                "Stroke Color",
                "Stroke Width",
                "Start Trim",
                "End Trim"
            ]
        );
        e.set_keyframe_mode(true);
        e.go_to_frame(5);
        let _ = e.render_frame();
        // the slider keys Stroke Width at frame 5
        assert!(e.set_effect_number(false, 0, EffectControl::PathStrokeWidth, 4.0));
        let l = &e.current_drawing().unwrap().layers[1];
        let c = l.keyframes.channel(path_layer::STROKE_WIDTH).unwrap();
        assert!(c.key_at(4).is_some());
        assert_eq!(l.path.as_ref().unwrap().shape.stroke_width, 0.0, "its own value stays");
        assert!(e.key_rows()[8].keys.contains(&5));
        // Control Points' Add Keyframe keys every point where it is
        e.pick_key_row(Some(4));
        assert!(e.add_keyframe());
        let l = &e.current_drawing().unwrap().layers[1];
        for p in 0..4 {
            assert!(l.keyframes.channel(&path_layer::point_channel(0, p)).and_then(|c| c.key_at(4)).is_some(), "{p}");
        }
        // (a first key also on the drawing's first frame, as Settings has it by default)
        assert_eq!(e.key_rows()[4].keys, [1, 5]);
        // a key moved: the picture follows (the square's corner dragged by its key)
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(1)) {
            let c = l.keyframes.channel_mut(&path_layer::point_channel(0, 2), keyframes::POINT).unwrap();
            c.set(
                4,
                KeyValue::Point { at: Vec2::new(90.0, 90.0), inward: Vec2::ZERO, outward: Vec2::ZERO },
                &Easing::default(),
            );
            l.redraw();
        }
        assert_eq!(e.current_drawing().unwrap().layers[1].pixels.pixel(70, 70), [0, 0, 255, 255]);
        assert!(e.delete_keyframe());
        assert_eq!(e.current_drawing().unwrap().layers[1].pixels.pixel(70, 70), [0, 0, 0, 0]);
    }

    /// A fresh editor (one pixel layer) in the Vector Group workflow, a vector line brush chosen
    /// (drawing behind with `behind`).
    fn path_brush_editor(behind: bool) -> Editor {
        let mut e = Editor::new(Project::new("t", 200, 100, 24));
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.set_vector_groups(true);
        let id = e.tool_brush().brush.clone();
        if let Some((c, b)) = e.library.find(&id)
            && let Some(brush) = e.library.get_mut(c, b)
        {
            brush.mode = tooncraft_engine::brush::BrushMode::VectorStroke;
            brush.draw_behind = behind;
        }
        e
    }

    fn drag(e: &mut Editor, pts: &[(f32, f32)]) -> bool {
        let v = e.view().to_screen();
        let mut it = pts.iter().map(|&(x, y)| v.apply(Vec2::new(x, y)));
        let Some(first) = it.next() else { return false };
        if !e.stroke_begin(first, 1.0) {
            return false;
        }
        for p in it {
            e.stroke_to(p, 1.0);
        }
        e.stroke_end();
        true
    }

    fn tree(e: &Editor) -> Vec<(String, usize, bool)> {
        let d = e.current_drawing().unwrap();
        d.layers.iter().map(|l| (l.name.clone(), l.depth, l.is_path())).collect()
    }

    #[test]
    fn in_the_vector_group_workflow_each_stroke_is_a_path_layer_in_a_folded_group() {
        let mut e = path_brush_editor(false);
        assert!(drag(&mut e, &[(20.0, 30.0), (60.0, 25.0), (100.0, 35.0)]));
        assert_eq!(
            tree(&e),
            [("Layer 2".to_owned(), 0, false), ("Shape 1".to_owned(), 1, true), ("Layer 1".to_owned(), 0, false)]
        );
        let d = e.current_drawing().unwrap();
        assert!(d.is_vector_group(0) && d.layers[0].group.is_some_and(|g| g.collapsed));
        let art = d.layers[1].path.as_ref().unwrap();
        assert!(art.shape.has_stroke() && !art.shape.has_fill() && !art.shape.subpaths[0].closed);
        assert_eq!(art.shape.stroke_width, e.brush_size_px());
        assert!(d.layers[1].pixels.pixel(60, 26)[3] > 0);
        assert_eq!(e.selected_drawing_layer(), 1);
        // the next stroke: a path layer of its own, right above the selected one in the group
        assert!(drag(&mut e, &[(20.0, 70.0), (100.0, 70.0)]));
        let names: Vec<String> = tree(&e).into_iter().map(|t| t.0).collect();
        assert_eq!(names, ["Layer 2", "Shape 2", "Shape 1", "Layer 1"]);
        // one undo takes back one stroke and its layer; the first takes its group too
        assert!(e.undo());
        assert_eq!(tree(&e).len(), 3);
        assert!(e.undo());
        assert_eq!(tree(&e), [("Layer 1".to_owned(), 0, false)]);
    }

    #[test]
    fn drawing_behind_puts_the_path_at_the_bottom_of_the_group_and_a_chosen_group_takes_it() {
        let mut e = path_brush_editor(true);
        assert!(drag(&mut e, &[(20.0, 30.0), (100.0, 30.0)]));
        assert!(drag(&mut e, &[(20.0, 60.0), (100.0, 60.0)]));
        let names: Vec<String> = tree(&e).into_iter().map(|t| t.0).collect();
        assert_eq!(names, ["Layer 2", "Shape 1", "Shape 2", "Layer 1"]);
        // with the group chosen, a stroke goes in at its top (not behind: this brush draws in front)
        let mut e = path_brush_editor(false);
        assert!(drag(&mut e, &[(20.0, 30.0), (100.0, 30.0)]));
        e.select_drawing_layer(0);
        assert!(drag(&mut e, &[(20.0, 60.0), (100.0, 60.0)]));
        let names: Vec<String> = tree(&e).into_iter().map(|t| t.0).collect();
        assert_eq!(names, ["Layer 2", "Shape 2", "Shape 1", "Layer 1"]);
        // a vector layer chosen takes the stroke as a shape, as before
        let mut e = path_brush_editor(false);
        e.set_vector_groups(false);
        assert!(drag(&mut e, &[(20.0, 30.0), (100.0, 30.0)]));
        e.set_vector_groups(true);
        assert!(drag(&mut e, &[(20.0, 60.0), (100.0, 60.0)]));
        let d = e.current_drawing().unwrap();
        assert_eq!(d.layers.len(), 2);
        assert_eq!(d.layers[0].vector.as_ref().map(|a| a.shapes.len()), Some(2));
    }

    #[test]
    fn the_eraser_cuts_paths_and_a_path_left_with_nothing_goes() {
        let mut e = path_brush_editor(false);
        e.set_brush_size(0.01);
        assert!(drag(&mut e, &[(20.0, 30.0), (180.0, 30.0)]));
        assert!(drag(&mut e, &[(20.0, 70.0), (40.0, 70.0)]));
        // across the middle of the long line: one path layer of two runs
        e.tap_tool(Tool::Eraser);
        e.select_drawing_layer(2);
        assert!(drag(&mut e, &[(100.0, 10.0), (100.0, 50.0)]));
        let d = e.current_drawing().unwrap();
        let long = d.layers.iter().find(|l| l.name == "Shape 1").unwrap();
        assert_eq!(long.path.as_ref().unwrap().shape.subpaths.len(), 2);
        assert_eq!(long.pixels.pixel(100, 30)[3], 0);
        assert!(long.pixels.pixel(60, 30)[3] > 0);
        // with the vector group chosen, the eraser cuts every path in it: the short line goes
        e.select_drawing_layer(0);
        let mut over: Vec<(f32, f32)> = (0..=8).map(|i| (16.0 + i as f32 * 3.0, 70.0)).collect();
        over.push((44.0, 70.0));
        assert!(drag(&mut e, &over));
        let names: Vec<String> = tree(&e).into_iter().map(|t| t.0).collect();
        assert_eq!(names, ["Layer 2", "Shape 1", "Layer 1"]);
        // the smudge pushes the paths' points (down across the line here)
        e.tap_tool(Tool::Smudge);
        e.select_drawing_layer(1);
        let before = e.current_drawing().unwrap().layers[1].path.clone();
        let down: Vec<(f32, f32)> = (0..=20).map(|i| (21.0, 20.0 + i as f32 * 2.0)).collect();
        assert!(drag(&mut e, &down));
        assert_ne!(e.current_drawing().unwrap().layers[1].path, before);
    }

    #[test]
    fn a_selected_path_layer_erases_across_its_group_unless_only_selected_ones_may_be() {
        let editor = || {
            let mut e = path_brush_editor(false);
            e.set_brush_size(0.01);
            assert!(drag(&mut e, &[(20.0, 30.0), (180.0, 30.0)]));
            assert!(drag(&mut e, &[(20.0, 70.0), (40.0, 70.0)]));
            e.tap_tool(Tool::Eraser);
            // the long line selected alone
            e.select_drawing_layer(2);
            e
        };
        let names = |e: &Editor| -> Vec<String> { tree(e).into_iter().map(|t| t.0).collect() };
        let over: Vec<(f32, f32)> = (0..=10).map(|i| (14.0 + i as f32 * 3.2, 70.0)).collect();
        // the eraser reaches the short line beside it in the group: it goes
        let mut e = editor();
        assert!(drag(&mut e, &over));
        assert_eq!(names(&e), ["Layer 2", "Shape 1", "Layer 1"]);
        // Only Erase Selected Path Layers: the short line isn't selected, so nothing is cut
        let mut e = editor();
        e.set_only_erase_paths(true);
        assert!(drag(&mut e, &over));
        assert_eq!(names(&e), ["Layer 2", "Shape 2", "Shape 1", "Layer 1"]);
        // selected beside it, it is cut; a hidden one never is
        let short = e.current_drawing().unwrap().layers[1].id;
        e.secondary_layers = vec![short];
        assert!(drag(&mut e, &over));
        assert_eq!(names(&e), ["Layer 2", "Shape 1", "Layer 1"]);
        let mut e = editor();
        assert!(e.set_drawing_layer_visible(1, false));
        e.select_drawing_layer(2);
        assert!(drag(&mut e, &over));
        assert_eq!(names(&e), ["Layer 2", "Shape 2", "Shape 1", "Layer 1"]);
    }

    #[test]
    fn settings_converts_every_vector_group_that_can_be_one_vector_layer() {
        let mut e = editor();
        // a second group, whose path is trimmed, can't become one
        let mut kept = e.project.new_layer_group("Kept");
        kept.group = Some(Group::default());
        let mut inside = e.project.new_path_layer("Trimmed", PathArt { end_trim: 0.5, ..square(5.0, 5.0, 15.0, 15.0) });
        inside.depth = 1;
        if let Some(d) = e.current_drawing_mut() {
            d.layers.push(kept);
            d.layers.push(inside);
            d.settle_groups();
        }
        // a clip of its own holding a vector group
        let clip = e.project.new_clip("C", (200, 100), 24);
        let mut g = e.project.new_layer_group("G");
        g.group = Some(Group::default());
        let mut a = e.project.new_path_layer("S", square(1.0, 1.0, 9.0, 9.0));
        a.depth = 1;
        let mut d = e.project.new_drawing(1, 1);
        d.layers = vec![g, a];
        d.settle_groups();
        e.project.symbol_mut(clip).unwrap().clip.layers[0].drawings.push(d);
        assert_eq!(e.convert_vector_groups(), 2);
        let kinds: Vec<(String, bool, bool)> =
            e.current_drawing().unwrap().layers.iter().map(|l| (l.name.clone(), l.is_vector(), l.is_group())).collect();
        let want =
            [("Layer 2", true, false), ("Layer 1", false, false), ("Kept", false, true), ("Trimmed", false, false)];
        assert_eq!(kinds, want.map(|(n, v, g)| (n.to_owned(), v, g)));
        let v = &e.current_drawing().unwrap().layers[0];
        assert_eq!(v.vector.as_ref().map(|a| a.shapes.len()), Some(2));
        assert!(e.project.symbol(clip).unwrap().clip.layers[0].drawings[0].layers[0].is_vector());
        // one undo step
        assert!(e.undo());
        assert_eq!(names(&e).len(), 6);
        assert!(e.redo());
        assert_eq!(e.convert_vector_groups(), 0);
    }

    #[test]
    fn create_vector_group_and_create_vector_layer_turn_shapes_into_paths_and_back() {
        // a vector layer of two lines (the Vector Layer workflow)
        let mut e = path_brush_editor(false);
        e.set_vector_groups(false);
        assert!(drag(&mut e, &[(20.0, 30.0), (100.0, 30.0)]));
        assert!(drag(&mut e, &[(20.0, 60.0), (100.0, 60.0)]));
        assert!(e.can_create_vector_group(0) && !e.can_create_vector_layer(0) && !e.can_create_vector_group(1));
        assert!(e.create_vector_group(0));
        let t = tree(&e);
        let names: Vec<(&str, usize)> = t.iter().map(|(n, d, _)| (n.as_str(), *d)).collect();
        assert_eq!(names, [("Layer 2", 0), ("Shape 2", 1), ("Shape 1", 1), ("Layer 1", 0)]);
        let d = e.current_drawing().unwrap();
        assert!(d.is_vector_group(0) && d.layers[0].blend.is_pass_through());
        assert!(d.layers[0].group.is_some_and(|g| g.collapsed));
        // each path layer shows its line where it was, its pivot on its middle
        assert!(d.layers[2].pixels.pixel(60, 30)[3] > 0 && d.layers[2].pixels.pixel(60, 60)[3] == 0);
        assert!(d.layers[1].pixels.pixel(60, 60)[3] > 0);
        let pivot = d.layers[1].transform.pivot.unwrap();
        assert!((pivot.y - 60.0).abs() < 2.0, "{pivot:?}");
        // and back: one vector layer of both lines, where they were
        assert!(e.can_create_vector_layer(0));
        assert!(e.create_vector_layer(0));
        let d = e.current_drawing().unwrap();
        assert_eq!(d.layers.len(), 2);
        let v = &d.layers[0];
        assert_eq!((v.name.as_str(), v.vector.as_ref().map(|a| a.shapes.len())), ("Layer 2", Some(2)));
        assert!(v.pixels.pixel(60, 30)[3] > 0 && v.pixels.pixel(60, 60)[3] > 0);
        // a path with a rounded corner keeps the group from becoming a vector layer
        assert!(e.undo());
        e.select_drawing_layer(2);
        assert!(e.set_effect_number(false, 0, EffectControl::PathCornerRadius, 5.0));
        assert!(!e.can_create_vector_layer(0));
        assert!(!e.create_vector_layer(0));
        // one undo step each
        assert!(e.undo() && e.undo());
        assert!(e.current_drawing().unwrap().layers[0].is_vector());
    }

    #[test]
    fn the_canvas_shows_a_keyed_path_at_the_frame_shown() {
        let mut e = editor();
        let e2 = Easing::default();
        if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(1)) {
            let c = l.keyframes.channel_mut(path_layer::FILL, keyframes::FILL).unwrap();
            c.set(0, KeyValue::Other(serde_json::json!({"c": {"r": 0, "g": 0, "b": 1, "a": 1}})), &e2);
            c.set(9, KeyValue::Other(serde_json::json!({"c": {"r": 1, "g": 0, "b": 0, "a": 1}})), &e2);
        }
        let colour_at = |e: &Editor| e.current_drawing().unwrap().layers[1].pixels.pixel(40, 40);
        e.go_to_frame(10);
        let _ = e.render_frame();
        assert_eq!(colour_at(&e), [255, 0, 0, 255]);
        e.go_to_frame(1);
        let _ = e.render_frame();
        assert_eq!(colour_at(&e), [0, 0, 255, 255]);
    }
}
