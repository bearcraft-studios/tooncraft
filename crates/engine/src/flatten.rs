//! Pictures of what layers and rows show laid together, for turning them into pixels (Rasterize)
//! and merging them (Merge Down, Merge All Visible); and plain vector and path layers merged as
//! shapes (into a vector layer, one path layer, or a group of path layers).
//!
//! A run of layers (whole entries of one drawing, side by side in one group: a layer, or a group
//! with what is in it) is drawn as it shows over nothing, in the space of the group round it: each
//! layer's own transform and those of the groups inside the run drawn in, those of the groups round
//! it left out, so that a layer put in that group in the run's place shows the same. Opacities, blend
//! modes, masks among the run and (when asked) effects are drawn as the canvas draws them; a hidden
//! layer shows nothing but still masks.
//!
//! Rows are drawn in the canvas's space, as the scene shows them at a frame.

use crate::blending::{self, Blend};
use crate::colour::Rgba;
use crate::export::render::{Resampling, frame};
use crate::geom::Affine;
use crate::groups::block_end;
use crate::keyframes::{Keyframes, OPACITY};
use crate::mask::Masking;
use crate::project::{AnimationLayer, Clip, Drawing, DrawingLayer, Id};
use crate::projfile::FileIds;
use crate::raster::Raster;
use crate::transform::{Transform, parents_at};
use crate::vector::VectorArt;
use crate::vector::path_layer::PathArt;

/// Frame `at` of `clip` drawn over nothing on a picture `size` (the canvas's), effects worked on
/// within `cap` pixels a side.
fn drawn(clip: &Clip, ids: &FileIds, at: u32, size: (u32, u32), cap: u32) -> Raster {
    let (w, h) = (size.0.max(1), size.1.max(1));
    let bytes = frame(clip, ids, at, (w, h), w, h, Resampling::Standard, cap);
    let mut r = Raster::new(w, h);
    r.paste(0, 0, w, h, &bytes);
    r
}

/// A row laying `drawings` as their layers show (Pass Through at full opacity, nothing of its own).
fn bare_row(id: Id, drawings: Vec<Drawing>) -> AnimationLayer {
    AnimationLayer {
        id,
        name: String::new(),
        visible: true,
        locked: false,
        onion_skin: false,
        opacity: 1.0,
        fill_reference: false,
        alpha_lock: false,
        drawings,
        effects: Vec::new(),
        groups: Vec::new(),
        masking: Masking::default(),
        blend: Blend::PassThrough,
        group: None,
        depth: 0,
        transform: Transform::default(),
        keyframes: Keyframes::default(),
        camera: None,
        sound: false,
        muted: false,
        video: None,
        parallax: crate::parallax::ParallaxLink::default(),
        transform_layer: None,
        followed: None,
    }
}

/// A scene of `layers` with no paper showing.
fn bare_clip(fps: u32, layers: Vec<AnimationLayer>) -> Clip {
    Clip {
        id: 0,
        name: String::new(),
        fps,
        layers,
        background: Rgba::WHITE,
        background_visible: false,
        background_infinite: false,
        background_in_symbols: false,
        paper: Default::default(),
        thumbnail_frame: 1,
        hierarchy: Default::default(),
        markers: Vec::new(),
        exact_fps: None,
    }
}

/// The map from layer `l`'s content to the space of the run it is in, whose entries sit `base`
/// groups deep, at `local` frames into its drawing (`fps` the scene's rate): its own transform,
/// then those of its groups inside the run.
pub fn in_run(l: &DrawingLayer, base: usize, local: i64, fps: u32) -> Affine {
    let inner = l.groups.get(base..).unwrap_or_default();
    l.transform_at(local, fps, true).matrix().then(parents_at(inner, local))
}

/// What `run` (whole entries of one drawing side by side, top first) shows `local` frames into its
/// drawing (`fps` the scene's rate), laid together over nothing on a picture `size` (the canvas's),
/// in the space of the group round it. Effects are drawn worked on within `cap` pixels a side, or
/// left out with none (their Noise and Spin too).
pub fn layers_picture(
    run: &[DrawingLayer],
    ids: &FileIds,
    local: u32,
    fps: u32,
    size: (u32, u32),
    cap: Option<u32>,
) -> Raster {
    let base = run.iter().map(|l| l.depth).min().unwrap_or(0);
    let layers = run
        .iter()
        .map(|l| {
            let mut l = l.clone();
            // merged as the canvas shows it: guides too
            l.masking.guide = false;
            l.depth -= base;
            l.groups = l.groups.get(base..).unwrap_or_default().to_vec();
            if cap.is_none() {
                l.effects.clear();
            }
            l
        })
        .collect();
    let at = local.saturating_add(1);
    let d = Drawing { id: 0, start: 1, length: at, layers };
    drawn(&bare_clip(fps, vec![bare_row(0, vec![d])]), ids, at, size, cap.unwrap_or(1))
}

/// What `blocks` (rows of one scene, each block a row or a group of rows with what is in it, top
/// first) show at scene frame `at` (`fps` the scene's rate), laid together over nothing on a picture
/// `size` (the canvas's), where they show on the canvas. Effects as [`layers_picture`] draws them.
pub fn rows_picture(
    blocks: &[&[AnimationLayer]],
    ids: &FileIds,
    at: u32,
    fps: u32,
    size: (u32, u32),
    cap: Option<u32>,
) -> Raster {
    let mut rows = Vec::new();
    for block in blocks {
        let base = block.first().map_or(0, |r| r.depth);
        rows.extend(block.iter().map(|r| {
            let mut r = r.clone();
            // merged as the canvas shows it: guides too
            r.masking.guide = false;
            for l in r.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()) {
                l.masking.guide = false;
            }
            r.depth = r.depth.saturating_sub(base);
            if cap.is_none() {
                r.effects.clear();
                for l in r.drawings.iter_mut().flat_map(|d| d.layers.iter_mut()) {
                    l.effects.clear();
                }
            }
            r
        }));
    }
    drawn(&bare_clip(fps, rows), ids, at, size, cap.unwrap_or(1))
}

/// Whether a layer or group is laid as it is, nothing of its own over it: fully opaque without
/// opacity keys, Normal (or Pass Through), no effects, not masked by the one under it.
fn plain(l: &DrawingLayer) -> bool {
    l.opacity == 1.0
        && l.keyframes.channel(OPACITY).is_none()
        && (l.blend == blending::NORMAL || l.blend.is_pass_through())
        && l.effects.is_empty()
        && !l.masking.clipped
}

/// Whether vector layer `l` merges with others as shapes (see `plain`).
pub fn plain_vector(l: &DrawingLayer) -> bool {
    l.is_vector() && plain(l)
}

/// Whether path layer `l` merges with others as shapes: plain (see `plain`), no keys, no corner
/// rounded, not trimmed.
pub fn plain_path(l: &DrawingLayer) -> bool {
    plain(l)
        && l.keyframes.is_empty()
        && l.path
            .as_ref()
            .is_some_and(|p| p.corners.values().all(|r| *r <= 0.0) && p.start_trim <= 0.0 && p.end_trim >= 1.0)
}

/// Whether `l` merges with others as shapes: a plain vector layer or a plain path layer.
pub fn plain_shapes(l: &DrawingLayer) -> bool {
    plain_vector(l) || plain_path(l)
}

/// Whether entry `i` of `layers` is a vector group that merges with others: plain, without
/// opacity keys, holding right inside it only vector and path layers (one at least).
pub fn plain_vector_group(layers: &[DrawingLayer], i: usize) -> bool {
    let Some(g) = layers.get(i).filter(|l| l.is_group()) else { return false };
    let children = crate::groups::children(layers, i);
    plain(g)
        && g.keyframes.channel(OPACITY).is_none()
        && !children.is_empty()
        && children.iter().all(|&c| layers.get(c).is_some_and(|l| l.is_vector() || l.is_path()))
}

/// Whether two plain path layers merge into one path layer: the same fill, and when stroked the
/// same stroke, width, alignment, join and cap.
pub fn same_path_style(a: &DrawingLayer, b: &DrawingLayer) -> bool {
    let (Some(a), Some(b)) = (a.path.as_ref(), b.path.as_ref()) else { return false };
    let (a, b) = (&a.shape, &b.shape);
    let stroked = |s: &crate::vector::VectorShape| s.stroke != crate::vector::Paint::None;
    a.fill == b.fill
        && stroked(a) == stroked(b)
        && (!stroked(a)
            || (a.stroke == b.stroke
                && a.stroke_width == b.stroke_width
                && a.align == b.align
                && a.join == b.join
                && a.cap == b.cap))
}

/// Whether entry `i` of `layers` merges as shapes: a plain vector or path layer, or a plain group
/// without keys holding only plain vector and path layers.
pub fn plain_vector_entry(layers: &[DrawingLayer], i: usize) -> bool {
    let Some(l) = layers.get(i) else { return false };
    if !l.is_group() {
        return plain_shapes(l);
    }
    plain(l)
        && l.keyframes.channels.is_empty()
        && layers.get(i + 1..block_end(layers, i)).unwrap_or_default().iter().all(plain_shapes)
}

/// Whether layer `i` of `run` shows: it and the groups round it in the run visible.
fn shown_in_run(run: &[DrawingLayer], i: usize) -> bool {
    run.get(i).is_some_and(|l| l.visible)
        && crate::groups::ancestors(run, i).into_iter().all(|g| run.get(g).is_some_and(|g| g.visible))
}

/// The shapes `run` (whole entries side by side, top first, each one [`plain_vector_entry`] says
/// merges as shapes) shows `local` frames into its drawing, the bottom ones first, in the space of
/// the group round it: vector layers' shapes and path layers' paths at the frame; hidden layers
/// (and what is in a hidden group) left out.
pub fn merged_shapes(run: &[DrawingLayer], local: i64, fps: u32) -> VectorArt {
    let base = run.iter().map(|l| l.depth).min().unwrap_or(0);
    let mut out = VectorArt::default();
    for i in (0..run.len()).rev() {
        let Some(l) = run.get(i).filter(|_| shown_in_run(run, i)) else { continue };
        let m = in_run(l, base, local, fps);
        if let Some(art) = l.vector.as_ref() {
            out.shapes.extend(art.mapped(m).shapes);
        } else if let Some(p) = l.path.as_ref() {
            out.shapes.push(p.shape_at(&l.keyframes, local).mapped(m));
        }
    }
    out
}

/// Two plain path layers of the same style (`upper` over `lower`, side by side) as one path: the
/// lower's style, its subpaths then the upper's, in the space of the group round them.
pub fn merged_path(upper: &DrawingLayer, lower: &DrawingLayer, local: i64, fps: u32) -> Option<PathArt> {
    let base = upper.depth.min(lower.depth);
    let shape =
        |l: &DrawingLayer| Some(l.path.as_ref()?.shape_at(&l.keyframes, local).mapped(in_run(l, base, local, fps)));
    let (mut below, above) = (shape(lower)?, shape(upper)?);
    below.subpaths.extend(above.subpaths);
    Some(PathArt { shape: below, ..PathArt::default() })
}

/// Every path layer `run` shows (whole entries side by side, top first), top first, each standing
/// alone in the space of the group round the run: its name, and its path, corners and trims as
/// they are at the frame, placed where it shows (its keys left behind).
pub fn loose_paths(run: &[DrawingLayer], local: i64, fps: u32) -> Vec<(String, PathArt)> {
    let base = run.iter().map(|l| l.depth).min().unwrap_or(0);
    (0..run.len())
        .filter(|&i| shown_in_run(run, i))
        .filter_map(|i| {
            let l = run.get(i)?;
            let p = l.path.as_ref()?;
            let (shape, corners, start_trim, end_trim) = p.keyed_at(&l.keyframes, local);
            let shape = shape.mapped(in_run(l, base, local, fps));
            Some((l.name.clone(), PathArt { shape, corners, start_trim, end_trim, ..PathArt::default() }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::{BlendMode, LineCap, LineJoin};
    use crate::geom::Vec2;
    use crate::groups::Group;
    use crate::project::Project;
    use crate::vector::VectorShape;

    const RED: [u8; 4] = [255, 0, 0, 255];

    /// A pixel layer of a 40 × 20 canvas with a red square at (x0..x0 + 10, 5..15).
    fn square(p: &mut Project, x0: i32) -> DrawingLayer {
        let mut l = p.new_drawing_layer("Square");
        l.pixels.paste(x0, 5, 10, 10, &RED.repeat(100));
        l
    }

    fn vector(p: &mut Project, x0: f32) -> DrawingLayer {
        let mut l = p.new_vector_layer("Line");
        let points = [Vec2::new(x0, 10.0), Vec2::new(x0 + 10.0, 10.0)];
        let shape = VectorShape::stroked(&points, Rgba::BLACK, 2.0, LineCap::Butt, LineJoin::Miter);
        l.vector = Some(VectorArt { shapes: vec![shape].into() });
        l.redraw();
        l
    }

    #[test]
    fn a_run_is_drawn_with_its_opacity_and_transform_over_nothing() {
        let mut p = Project::new("t", 40, 20, 24);
        let mut l = square(&mut p, 0);
        l.opacity = 0.5;
        l.blend = Blend::Mode(BlendMode::Multiply);
        l.transform.position = Vec2::new(20.0, 0.0);
        l.transform.pivot = Some(Vec2::ZERO);
        let pic = layers_picture(&[l], &FileIds::default(), 0, 24, (40, 20), Some(1));
        // moved 20 to the right, at half strength; a mode over nothing lays as Normal
        assert_eq!(pic.pixel(5, 10), [0; 4]);
        let px = pic.pixel(25, 10);
        assert!((126..=129).contains(&px[3]) && px[0] == px[3] && px[1] == 0, "{px:?}");
    }

    #[test]
    fn a_group_is_drawn_in_the_space_round_it_and_its_masks_kept() {
        let mut p = Project::new("t", 40, 20, 24);
        let mut g = p.new_layer_group("G");
        g.transform = Transform { position: Vec2::new(10.0, 0.0), pivot: Some(Vec2::ZERO), ..Transform::default() };
        let mut over = square(&mut p, 5);
        over.masking.clipped = true;
        let base = square(&mut p, 0);
        let mut d = p.new_drawing(1, 1);
        d.layers = vec![g, over, base];
        d.layers[1].depth = 1;
        d.layers[2].depth = 1;
        d.settle_groups();
        let pic = layers_picture(&d.layers, &FileIds::default(), 0, 24, (40, 20), None);
        // the group's move drawn in; the masked square kept where the base covers
        assert_eq!(pic.pixel(12, 10), RED);
        assert_eq!(pic.pixel(18, 10), RED);
        assert_eq!(pic.pixel(22, 10), [0; 4]);
        assert_eq!(pic.pixel(5, 10), [0; 4]);
        // the run inside the group: drawn in the group's own space
        let inner = layers_picture(&d.layers[1..], &FileIds::default(), 0, 24, (40, 20), None);
        assert_eq!(inner.pixel(2, 10), RED);
        assert_eq!(inner.pixel(12, 10), [0; 4]);
    }

    #[test]
    fn rows_are_drawn_where_they_show_with_their_groups() {
        let mut p = Project::new("t", 40, 20, 24);
        let mut group = p.new_row_group("G");
        group.transform = Transform { position: Vec2::new(10.0, 0.0), pivot: Some(Vec2::ZERO), ..Transform::default() };
        group.group = Some(Group { start: Some(1), end: Some(2), ..Group::default() });
        let mut row = p.new_animation_layer("R");
        row.depth = 1;
        row.drawings[0].layers = vec![square(&mut p, 0)];
        row.drawings[0].length = 3;
        let mut clip = bare_clip(24, vec![group, row]);
        clip.settle_groups();
        let at1 = rows_picture(&[&clip.layers[..]], &p.file, 1, 24, (40, 20), None);
        assert_eq!(at1.pixel(12, 10), RED);
        assert_eq!(at1.pixel(2, 10), [0; 4]);
        // past the group's last frame nothing shows
        assert!(rows_picture(&[&clip.layers[..]], &p.file, 3, 24, (40, 20), None).is_clear());
        // the row alone still carries its group's move
        assert_eq!(rows_picture(&[&clip.layers[1..]], &p.file, 3, 24, (40, 20), None).pixel(12, 10), RED);
    }

    #[test]
    fn plain_vector_layers_and_groups_merge_as_shapes_bottom_first() {
        let mut p = Project::new("t", 40, 20, 24);
        let a = vector(&mut p, 0.0);
        let mut b = vector(&mut p, 20.0);
        b.transform = Transform { position: Vec2::new(0.0, 5.0), pivot: Some(Vec2::ZERO), ..Transform::default() };
        let g = p.new_layer_group("G");
        let mut d = p.new_drawing(1, 1);
        d.layers = vec![a, g, b];
        d.layers[2].depth = 1;
        d.settle_groups();
        assert!(plain_vector_entry(&d.layers, 0) && plain_vector_entry(&d.layers, 1));
        let art = merged_shapes(&d.layers, 0, 24);
        assert_eq!(art.shapes.len(), 2);
        // the group's layer first (it is at the bottom), moved down 5
        let was = d.layers[2].vector.as_ref().map(VectorArt::bounds).unwrap_or(crate::geom::IRect::EMPTY);
        let b0 = art.shapes[0].bounds();
        assert_eq!((b0.x0, b0.y0, b0.y1), (was.x0, was.y0 + 5, was.y1 + 5));
        // a hidden one is left out
        d.layers[1].visible = false;
        assert_eq!(merged_shapes(&d.layers, 0, 24).shapes.len(), 1);
        // at half opacity, with an effect, masked, or a pixel layer among them: not as shapes
        d.layers[0].opacity = 0.5;
        assert!(!plain_vector_entry(&d.layers, 0));
        d.layers[0].opacity = 1.0;
        d.layers[2].masking.clipped = true;
        assert!(!plain_vector_entry(&d.layers, 1));
        d.layers[2].masking.clipped = false;
        let px = square(&mut p, 0);
        d.layers.push(DrawingLayer { depth: 1, ..px });
        assert!(!plain_vector_entry(&d.layers, 1));
    }
}
