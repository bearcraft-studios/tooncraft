//! Bending by bones: each point moves by every bone's map from rest to pose, mixed by how near it
//! rests to each bone (steeply nearer counts more), how long the bone is and how strong.
//!
//! A pixel layer is bent through a 4 × 4 warp over its painted part: the warp's points, at the
//! part's thirds, are each bent, and the picture follows the smooth patch they pull it into.

use super::Bones;
use super::pose::Pose;
use crate::distort::{Distortion, WARP_SIDE, Warp, place_mesh_reaching};
use crate::geom::{IRect, Vec2};
use crate::raster::Raster;

/// The most one bone weighs (what a point lying on it gets).
pub const MOST_WEIGHT: f32 = 1000.0;
/// The weight at one longest-bone length from a bone: it falls with the fourth power of the
/// distance.
pub const FALL: f32 = 0.1;
/// A warp point moving less than this (pixels) is taken as still.
const STILL: f32 = 1e-3;

/// How far `p` is from the segment `a`–`b` (from `a` when the two are one point).
pub fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    if len2.is_nan() || len2 <= 0.0 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// How much a bone of rest length `length` and strength `strength` pulls a point resting
/// `distance` from it, in a rig whose longest bone is `longest`: the strength squared, times the
/// bone's share of the longest length, times `FALL` over the distance (in longest lengths) to the
/// fourth, held to `MOST_WEIGHT`. Never below 0.
pub fn weight(strength: f32, length: f32, longest: f32, distance: f32) -> f32 {
    let d = if longest <= f32::EPSILON { distance } else { distance / longest };
    let share = length / longest;
    let share = if share.is_finite() { share } else { 1.0 };
    let w = strength * strength * share * (FALL / d.powi(4)).min(MOST_WEIGHT);
    if w > 0.0 { w } else { 0.0 }
}

/// Where point `p` (resting, in the host layer's space) goes as `rig` is posed (`pose`), bent
/// by the bones `pulls` lets pull it; none when none pulls it at all.
pub fn skin(rig: &Bones, pose: &Pose, pulls: &dyn Fn(usize) -> bool, p: Vec2) -> Option<Vec2> {
    #[cfg(test)]
    SKINNED.with(|n| n.set(n.get() + 1));
    let (mut sum, mut total) = (Vec2::ZERO, 0.0f32);
    for (j, b) in rig.bones.iter().enumerate() {
        let (Some(rest), Some(Some(map))) = (pose.rest.get(j), pose.skinning.get(j)) else { continue };
        if !pulls(j) {
            continue;
        }
        let w = weight(b.strength, rest.length, pose.longest, segment_distance(p, rest.head, rest.tail()));
        if w > 0.0 {
            sum = sum + map.apply(p) * w;
            total += w;
        }
    }
    let out = sum * (1.0 / total);
    (total > 0.0 && out.is_finite()).then_some(out)
}

#[cfg(test)]
thread_local! {
    /// How many points [`skin`] was asked for on this thread, for the tests that count its work.
    pub(super) static SKINNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Which bones bend a layer: with no bone bound to any layer, all of them; else those bound to
/// it (`bound(j)`: bone `j`'s bound layers hold the layer or one round it), or when none is,
/// those bound to no layer.
pub fn pulling(rig: &Bones, bound: &dyn Fn(usize) -> bool) -> Vec<bool> {
    let n = rig.bones.len();
    if rig.bones.iter().all(|b| b.bound_layers.is_empty()) {
        return vec![true; n];
    }
    let mine: Vec<bool> =
        (0..n).map(|j| rig.bones.get(j).is_some_and(|b| !b.bound_layers.is_empty()) && bound(j)).collect();
    if mine.iter().any(|m| *m) {
        return mine;
    }
    rig.bones.iter().map(|b| b.bound_layers.is_empty()).collect()
}

/// The warp bending a picture whose painted part is `area` (in the host layer's space) as `rig`
/// is posed: its points at the part's thirds, each bent, kept as offsets in fractions of the
/// part (a point no bone pulls stays put); none when nothing moves.
pub fn pixel_warp(rig: &Bones, pose: &Pose, pulls: &dyn Fn(usize) -> bool, area: IRect) -> Option<Warp> {
    if area.is_empty() {
        return None;
    }
    let (x0, y0) = (area.x0 as f32, area.y0 as f32);
    let (w, h) = (area.width() as f32, area.height() as f32);
    let mut warp = Warp::default();
    for (k, offset) in warp.offsets.iter_mut().enumerate() {
        let (c, r) = ((k % WARP_SIDE) as f32 / 3.0, (k / WARP_SIDE) as f32 / 3.0);
        let at = Vec2::new(x0 + c * w, y0 + r * h);
        if let Some(to) = skin(rig, pose, pulls, at) {
            *offset = Vec2::new((to.x - at.x) / w, (to.y - at.y) / h);
        }
    }
    // a rest pose's maps are only the identity to a rounding: under a thousandth of a pixel is still
    let moved = |o: &Vec2| (o.x * w).abs().max((o.y * h).abs()) >= STILL;
    warp.offsets.iter().any(moved).then_some(warp)
}

/// The cells of the mesh a bent picture is drawn through, across and down.
pub const MESH: u32 = 20;

/// Picture `src` (a pixel layer's, in the space `bend` works in) bent through the warp of all its rigs, drawn on a
/// picture of its size; none when nothing moves.
pub fn bent(src: &Raster, bend: &super::bind::Bends) -> Option<Raster> {
    let area = src.content_bounds();
    let warp = bend.warp(area)?;
    let bounds = [area.x0 as f32, area.y0 as f32, area.x1 as f32, area.y1 as f32];
    let d = Distortion { warp, ..Distortion::default() };
    let size = (src.width(), src.height());
    // (kept past the canvas as far as a picture reaches, as a vector layer's bent shapes are: the
    // layer's move may show it there)
    Some(place_mesh_reaching(src, bounds, |u, v| d.place(bounds, u, v), size, false, (MESH, MESH), None))
}
