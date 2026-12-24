//! Vector shapes and path layers bent by bones point by point: each point of a path is bent as a
//! point (see `skin`), and its handles follow as the rig's Vector Skinning Mode says.
//!
//! - **Localized:** each handle's tip is bent as a point of its own.
//! - **Smooth (Legacy):** both handles turn by how the chords to the neighbouring points turned
//!   (the mean of the two turns, or the one there is), keeping their lengths.
//! - **Smooth:** both handles turn the same way, the mean taken across the turn of the corner
//!   itself (so two chords turning by nearly half a turn each don't cancel), and each stretches
//!   as its own chord stretches; a corner bent shut (to under [`FOLD`]) shortens them further.

use std::f32::consts::PI;

use super::VectorSkinning;
use super::bind::{Bend, Bends};
use super::pose::wrap;
use super::skin::skin;
use crate::geom::{Affine, Vec2};
use crate::vector::path::{PathPoint, Subpath};
use crate::vector::{VectorArt, VectorShape};

/// A corner narrower than this (radians, 5°) is taken as bent shut.
pub const FOLD: f32 = 5.0 * PI / 180.0;
/// The least a bent-shut corner's handles are shortened to.
pub const FOLD_FLOOR: f32 = 0.1;
/// A chord shorter than this has no length to stretch by.
const SHORT: f32 = 1.192_092_9e-7;
/// A point moving less than this (pixels) is taken as still.
const STILL: f32 = 1e-3;

fn angle(v: Vec2) -> f32 {
    v.y.atan2(v.x)
}

/// `v` turned by `a`.
fn turned(v: Vec2, a: f32) -> Vec2 {
    let (s, c) = a.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// How a chord from a point to a neighbour turned as both were bent (`before` and `after` from
/// the point to the neighbour), the short way round.
fn chord_turn(before: Vec2, after: Vec2) -> f32 {
    wrap(angle(after) - angle(before))
}

/// The angle at a corner between its chords to `prev` and to `next`, -π..π.
fn corner(prev: Vec2, next: Vec2) -> f32 {
    wrap(angle(next) - angle(prev))
}

/// Subpath `s` bent: each point by `bend` (none: it stays), its handles by `mode`.
pub fn bent_subpath(s: &Subpath, mode: VectorSkinning, bend: &dyn Fn(Vec2) -> Option<Vec2>) -> Subpath {
    let n = s.points.len();
    let moved = |p: Vec2| bend(p).unwrap_or(p);
    let after: Vec<Vec2> = s.points.iter().map(|p| moved(p.at)).collect();
    let neighbour = |i: usize, back: bool| -> Option<usize> {
        let j = match (back, i) {
            (true, 0) => s.closed.then(|| n - 1)?,
            (true, _) => i - 1,
            (false, _) if i + 1 == n => s.closed.then_some(0)?,
            (false, _) => i + 1,
        };
        (j != i).then_some(j)
    };
    let points = s
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let at = after.get(i).copied().unwrap_or(p.at);
            let handle = |h: Option<Vec2>| h.filter(|h| *h != p.at);
            let (inward, outward) = (handle(p.inward), handle(p.outward));
            if inward.is_none() && outward.is_none() {
                return PathPoint { at, inward: p.inward.map(|_| at), outward: p.outward.map(|_| at) };
            }
            if mode == VectorSkinning::Localized {
                return PathPoint { at, inward: p.inward.map(moved), outward: p.outward.map(moved) };
            }
            // the chords to the neighbours, before and after bending
            let chord = |j: Option<usize>| {
                let j = j?;
                Some((s.points.get(j)?.at - p.at, *after.get(j)? - at))
            };
            let (prev, next) = (chord(neighbour(i, true)), chord(neighbour(i, false)));
            let turn = match (prev, next, mode) {
                (Some((b0, a0)), Some((b1, a1)), VectorSkinning::Smooth) => {
                    chord_turn(b0, a0) + 0.5 * wrap(corner(a0, a1) - corner(b0, b1))
                }
                (Some((b0, a0)), Some((b1, a1)), _) => 0.5 * (chord_turn(b0, a0) + chord_turn(b1, a1)),
                (Some((b, a)), None, _) | (None, Some((b, a)), _) => chord_turn(b, a),
                (None, None, _) => 0.0,
            };
            // how much each handle stretches (Smooth only): as its own chord did, less for a
            // corner bent shut
            let fold = match (prev, next) {
                (Some((b0, a0)), Some((b1, a1))) => {
                    let (was, now) = (corner(b0, b1).abs(), corner(a0, a1).abs());
                    if (now < FOLD) != (was < FOLD) { (now / FOLD).clamp(FOLD_FLOOR, 1.0) } else { 1.0 }
                }
                _ => 1.0,
            };
            let stretch = |c: Option<(Vec2, Vec2)>| match (mode, c) {
                (VectorSkinning::Smooth, Some((b, a))) if b.length() >= SHORT => a.length() / b.length() * fold,
                (VectorSkinning::Smooth, _) => fold,
                _ => 1.0,
            };
            let follow = |h: Option<Vec2>, k: f32| h.map(|h| at + turned(h - p.at, turn) * k);
            PathPoint {
                at,
                inward: follow(inward, stretch(prev)).or(p.inward.map(|_| at)),
                outward: follow(outward, stretch(next)).or(p.outward.map(|_| at)),
            }
        })
        .collect();
    Subpath { points, closed: s.closed }
}

/// Shape `shape` with every path bent (its style as it was).
pub fn bent_shape(shape: &VectorShape, mode: VectorSkinning, bend: &dyn Fn(Vec2) -> Option<Vec2>) -> VectorShape {
    VectorShape { subpaths: shape.subpaths.iter().map(|s| bent_subpath(s, mode, bend)).collect(), ..shape.clone() }
}

/// Shapes `art` (a vector or path layer's, in the space `bends` works in) bent by each of its rigs
/// in turn, the innermost first; none when no point moves.
pub fn bent_art(art: &VectorArt, bends: &Bends) -> Option<VectorArt> {
    let mut out: Option<VectorArt> = None;
    for bend in bends.rigs() {
        out = bent_by(out.as_ref().unwrap_or(art), bend).or(out);
    }
    out
}

/// Shapes `art` bent by one rig's `bent` point by point, their handles as its rig's Vector Skinning Mode says (worked out in the rig's space);
/// none when no point moves.
fn bent_by(art: &VectorArt, bent: &Bend) -> Option<VectorArt> {
    let moves = art
        .shapes
        .iter()
        .flat_map(|s| &s.subpaths)
        .flat_map(|s| &s.points)
        .any(|p| bent.point(p.at).is_some_and(|q| q.distance(p.at) >= STILL));
    if !moves {
        return None;
    }
    // the handles' turns are worked out in the rig's space: each path taken there, bent, brought back
    let pulls = |j: usize| bent.pulls.get(j).copied().unwrap_or(false);
    let in_rig = |p: Vec2| skin(&bent.rig, &bent.pose, &pulls, p);
    let mode = bent.rig.vector_skinning;
    let shape = |s: &VectorShape| VectorShape {
        subpaths: s
            .subpaths
            .iter()
            .map(|sub| mapped(&bent_subpath(&mapped(sub, bent.to_rig), mode, &in_rig), bent.from_rig))
            .collect(),
        ..s.clone()
    };
    Some(VectorArt { shapes: art.shapes.iter().map(shape).collect() })
}

/// Subpath `s` carried by `m` (its points and handles).
fn mapped(s: &Subpath, m: Affine) -> Subpath {
    let points = s
        .points
        .iter()
        .map(|p| PathPoint {
            at: m.apply(p.at),
            inward: p.inward.map(|h| m.apply(h)),
            outward: p.outward.map(|h| m.apply(h)),
        })
        .collect();
    Subpath { points, closed: s.closed }
}
