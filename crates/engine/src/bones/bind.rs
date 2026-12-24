//! What a rig reaches and which of its bones bend what.
//!
//! A rig bends the layer carrying it (its host). A rig on a group (of layers or of rows) also
//! bends what the group holds, and one on a row the layers of the drawing it shows. A layer reached
//! by several rigs is bent by all of them, from the inside out: its own first, then those of the
//! groups round it, its row's and the row's groups', each carrying what the ones before it left. A
//! rig at rest, or none of whose bones pull the layer, changes nothing. Pixel layers bend through
//! their warp, vector and path layers point by point, text and symbol layers rigidly (their pivot
//! follows the bones and they turn with them, their size kept); groups and rows aren't bent
//! themselves, only what they hold.
//!
//! Bones bound to layers (their UUIDs, as the file names them) bend only those layers and what
//! they hold: a layer is pulled by the bones bound to it or to a layer round it (its groups, its
//! row, the row's groups), or when none is, by the bones bound to nothing; with no bone bound to
//! anything, every bone pulls everything.

use super::pose::Pose;
use super::skin::{pulling, skin};
use super::{Bones, ik, rig_of};
use crate::distort::{WARP_SIDE, Warp};
use crate::effects::Effect;
use crate::geom::{Affine, IRect, Vec2};
use crate::group_loop::RowTime;
use crate::groups;
use crate::project::{AnimationLayer, Clip, Drawing, Id};
use crate::projfile::{FileIds, Kind};
use crate::transform::{Transform, parents_at};

/// A point moving less than this (pixels) is taken as still.
const STILL: f32 = 1e-3;

/// What one rig does to a layer: the rig of the layer that carries it, posed at that layer's frame,
/// which of its bones pull this one, and the maps between the space the points are in and the rig's.
#[derive(Clone, Debug, PartialEq)]
pub struct Bend {
    pub rig: Bones,
    pub pose: Pose,
    pub pulls: Vec<bool>,
    /// The points' space to the rig's (the host layer's own), and back.
    pub to_rig: Affine,
    pub from_rig: Affine,
}

impl Bend {
    /// The bend of points in a space `to_rig` takes into the rig's; none when that doesn't invert.
    pub fn new(rig: Bones, pose: Pose, pulls: Vec<bool>, to_rig: Affine) -> Option<Bend> {
        let from_rig = to_rig.inverse().filter(|m| m.is_finite())?;
        Some(Bend { rig, pose, pulls, to_rig, from_rig })
    }

    /// The same rig and pull for points in a space `m` takes into this bend's (the map rounded,
    /// see [`steady`]).
    pub fn in_space(self, m: Affine) -> Option<Bend> {
        let to_rig = steady(m.then(self.to_rig));
        Bend::new(self.rig, self.pose, self.pulls, to_rig)
    }

    /// Where point `p` goes; none when no bone pulls it.
    pub fn point(&self, p: Vec2) -> Option<Vec2> {
        let pulls = |j: usize| self.pulls.get(j).copied().unwrap_or(false);
        let q = skin(&self.rig, &self.pose, &pulls, self.to_rig.apply(p))?;
        let out = self.from_rig.apply(q);
        out.is_finite().then_some(out)
    }

    /// A text or symbol layer's transform `t` (this bend's space being the one `t` places the layer
    /// in) carried rigidly: its pivot goes where the bones take it, it turns to where they take its
    /// x axis (a point one pixel along it), its scale kept. None when no bone pulls it.
    pub fn rigid(&self, t: Transform) -> Option<Transform> {
        let at = t.position;
        let (s, c) = t.rotation.sin_cos();
        let to = self.point(at)?;
        let along = self.point(at + Vec2::new(c, s))?;
        let d = along - to;
        let rotation = if d.length() > 0.0 { d.y.atan2(d.x) } else { t.rotation };
        Some(Transform { position: to, rotation, ..t })
    }
}

/// What bends one layer: every rig reaching it that moves anything, from the inside out (its own
/// first), each bending what the ones before it left. Never empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Bends(Vec<Bend>);

impl From<Bend> for Bends {
    fn from(bend: Bend) -> Bends {
        Bends(vec![bend])
    }
}

impl Bends {
    /// The bends of `rigs`, the innermost first; none for no rig.
    pub fn new(rigs: Vec<Bend>) -> Option<Bends> {
        (!rigs.is_empty()).then_some(Bends(rigs))
    }

    /// Each rig's bend, the innermost first.
    pub fn rigs(&self) -> &[Bend] {
        &self.0
    }

    /// The same rigs and pulls for points in a space `m` takes into this one's.
    pub fn in_space(self, m: Affine) -> Option<Bends> {
        Bends::new(self.0.into_iter().filter_map(|b| b.in_space(m)).collect())
    }

    /// The points' map into each rig's space.
    pub fn maps(&self) -> Vec<Affine> {
        self.0.iter().map(|b| b.to_rig).collect()
    }

    /// The same rigs and pulls with the points lying in the rigs' spaces by `maps` (as
    /// [`Bends::maps`] gave them); as they are when those are of another number of rigs.
    pub fn with_maps(self, maps: &[Affine]) -> Option<Bends> {
        if maps.len() != self.0.len() || self.0.iter().zip(maps).all(|(b, m)| b.to_rig == *m) {
            return Some(self);
        }
        Bends::new(self.0.into_iter().zip(maps).filter_map(|(b, m)| Bend::new(b.rig, b.pose, b.pulls, *m)).collect())
    }

    /// Where point `p` goes; none when no bone of any rig pulls it.
    pub fn point(&self, p: Vec2) -> Option<Vec2> {
        let (mut at, mut pulled) = (p, false);
        for bend in &self.0 {
            if let Some(to) = bend.point(at) {
                (at, pulled) = (to, true);
            }
        }
        pulled.then_some(at)
    }

    /// The 4 × 4 warp bending a picture whose painted part is `area`: its points at the part's
    /// thirds, each bent, kept as offsets in fractions of the part; none when nothing moves.
    pub fn warp(&self, area: IRect) -> Option<Warp> {
        warp_of(area, &Warp::default(), &|p| self.point(p))
    }

    /// The points of a Warp effect over `area` (its rest offsets `warp`) as the bones carry them.
    pub fn warp_points(&self, area: IRect, warp: &Warp) -> Warp {
        warp_of(area, warp, &|p| self.point(p)).unwrap_or(*warp)
    }

    /// The points of a Mesh effect as the bones carry them (one no bone pulls stays).
    pub fn mesh_points(&self, points: &[Vec2]) -> Vec<Vec2> {
        points.iter().map(|&p| self.point(p).unwrap_or(p)).collect()
    }

    /// A text or symbol layer's transform `t` carried rigidly by each rig (see [`Bend::rigid`]); none
    /// when no bone pulls it.
    pub fn rigid(&self, t: Transform) -> Option<Transform> {
        let (mut at, mut pulled) = (t, false);
        for bend in &self.0 {
            if let Some(to) = bend.rigid(at) {
                (at, pulled) = (to, true);
            }
        }
        pulled.then_some(at)
    }
}

/// The steps a layer's map into its rig's space is rounded to: its turn and scale to 1/16384, its
/// move to 1/16 of a pixel (each a power of two, so a value on a step stays exact).
const TURN_STEP: f32 = 1.0 / 16384.0;
const MOVE_STEP: f32 = 1.0 / 16.0;

/// Map `m` (a layer's space into its rig's) rounded to [`TURN_STEP`] and [`MOVE_STEP`]: a layer
/// moved, scaled or turned together with the rig bending it (the rig its own, or on a group moved
/// with it) keeps the same map, not one off by each placing's rounding, and so the same bend: its
/// picture isn't bent again at every move of a drag. (Rounded, a point lands at most 1/32 of a
/// pixel, plus under 1/16384 of its distance from the space's corner, from where the exact map
/// takes it.)
fn steady(m: Affine) -> Affine {
    let round = |v: f32, step: f32| {
        let r = (v / step).round() * step;
        if r.is_finite() { r } else { v }
    };
    let turn = |v: f32| round(v, TURN_STEP);
    let place = |v: f32| round(v, MOVE_STEP);
    Affine { a: turn(m.a), b: turn(m.b), c: turn(m.c), d: turn(m.d), e: place(m.e), f: place(m.f) }
}

/// The warp over `area` whose points (at the area's thirds, moved by `rest`'s offsets) go where
/// `bend` takes them, as offsets in fractions of the area; none when no point moves (or nothing is
/// painted).
fn warp_of(area: IRect, rest: &Warp, bend: &dyn Fn(Vec2) -> Option<Vec2>) -> Option<Warp> {
    if area.is_empty() {
        return None;
    }
    let (x0, y0) = (area.x0 as f32, area.y0 as f32);
    let (w, h) = (area.width() as f32, area.height() as f32);
    let mut warp = *rest;
    let mut moved = false;
    for (k, offset) in warp.offsets.iter_mut().enumerate() {
        let (c, r) = ((k % WARP_SIDE) as f32 / 3.0, (k / WARP_SIDE) as f32 / 3.0);
        let at = Vec2::new(x0 + (c + offset.x) * w, y0 + (r + offset.y) * h);
        if let Some(to) = bend(at) {
            // a rest pose's maps are only the identity to a rounding: under a thousandth of a pixel
            // is still
            moved |= (to.x - at.x).abs().max((to.y - at.y).abs()) >= STILL;
            *offset = Vec2::new((to.x - x0) / w - c, (to.y - y0) / h - r);
        }
    }
    moved.then_some(warp)
}

/// Which bones of `rig` pull a layer whose UUID and those of the layers round it are `chain`: those
/// bound to one of them, else those bound to nothing (all of them while none is bound).
pub fn pulls(rig: &Bones, chain: &[String]) -> Vec<bool> {
    pulling(rig, &|j| rig.bones.get(j).is_some_and(|b| b.bound_layers.iter().any(|u| chain.contains(u))))
}

/// Whether any bone of `rig` is bound to a layer.
pub fn binds(rig: &Bones) -> bool {
    rig.bones.iter().any(|b| !b.bound_layers.is_empty())
}

/// Where a rig sits that reaches a layer of a drawing: on the layer itself, on a group round it in
/// its drawing, on its row, or on a group of rows round that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    /// Layer `i` of the drawing (the layer itself or a group round it).
    Layer(usize),
    /// The row showing the drawing.
    Row,
    /// Row `g` of the scene, a group of rows round the row.
    RowGroup(usize),
}

/// A layer of a drawing as a scene shows it: the scene, its rows' times, the row (its index), the
/// drawing and the layer's index in it.
#[derive(Clone, Copy)]
pub struct InScene<'a> {
    pub clip: &'a Clip,
    pub times: &'a [Option<RowTime>],
    pub row: usize,
    pub drawing: &'a Drawing,
    pub layer: usize,
}

impl<'a> InScene<'a> {
    fn row(&self) -> Option<&'a AnimationLayer> {
        self.clip.layers.get(self.row)
    }

    fn time(&self) -> Option<&'a RowTime> {
        self.times.get(self.row)?.as_ref()
    }

    /// The frame of the drawing the layer is in, from its first.
    pub fn local(&self) -> i64 {
        self.time().map_or(0, |t| i64::from(t.frame) - i64::from(self.drawing.start))
    }

    /// The hosts that can reach the layer, nearest first.
    pub fn hosts(&self) -> Vec<Host> {
        let mut out = vec![Host::Layer(self.layer)];
        out.extend(groups::ancestors(&self.drawing.layers, self.layer).into_iter().rev().map(Host::Layer));
        out.push(Host::Row);
        out.extend(groups::ancestors(&self.clip.layers, self.row).into_iter().rev().map(Host::RowGroup));
        out
    }

    /// The effects host `h` carries.
    fn effects_of(&self, h: Host) -> Option<&'a [Effect]> {
        Some(match h {
            Host::Layer(i) => &self.drawing.layers.get(i)?.effects,
            Host::Row => &self.row()?.effects,
            Host::RowGroup(g) => &self.clip.layers.get(g)?.effects,
        })
    }

    /// Host `h`'s map from its own space to the canvas, and the frame its keys count in.
    fn host_space(&self, h: Host) -> Option<(Affine, i64)> {
        let (row, time) = (self.row()?, self.time()?);
        match h {
            Host::Layer(i) => {
                let l = self.drawing.layers.get(i)?;
                Some((row.world_at(l, time, self.local(), self.clip.fps, true), self.local()))
            }
            Host::Row => Some((row.space_at(time, true), i64::from(time.frame) - 1)),
            Host::RowGroup(g) => {
                let (group, at) = (self.clip.layers.get(g)?, self.times.get(g)?.as_ref()?);
                Some((group.group_matrix_in(at, true), i64::from(at.frame) - 1))
            }
        }
    }

    /// The UUIDs of the layer and of those round it (its groups and row, the row's groups), nearest
    /// first.
    pub fn chain(&self, ids: &FileIds) -> Vec<String> {
        let mut out: Vec<Id> = Vec::new();
        let ls = &self.drawing.layers;
        out.extend(
            std::iter::once(self.layer)
                .chain(groups::ancestors(ls, self.layer).into_iter().rev())
                .filter_map(|i| ls.get(i).map(|l| l.id)),
        );
        let rows = &self.clip.layers;
        out.extend(
            std::iter::once(self.row)
                .chain(groups::ancestors(rows, self.row).into_iter().rev())
                .filter_map(|r| rows.get(r).map(|r| r.id)),
        );
        out.into_iter().map(|id| ids.uuid(Kind::Object, id)).collect()
    }

    /// The layer's map from its parent's space (the innermost group round it, else its drawing's)
    /// to the canvas.
    pub fn parent_space(&self) -> Option<Affine> {
        let (row, time) = (self.row()?, self.time()?);
        let l = self.drawing.layers.get(self.layer)?;
        Some(parents_at(&l.groups, self.local()).then(row.space_at(time, true)))
    }

    /// The rigs reaching the layer that move anything at their hosts' frames, as bends of points in
    /// the canvas's space (`in_space` puts them in the layer's). Bones bound to layers are matched
    /// against the file's UUIDs `ids` gives.
    pub fn bend(&self, ids: &FileIds) -> Option<Bends> {
        self.bend_of(ids, None)
    }

    /// As [`InScene::bend`], for the points of the layer's Mesh or Warp effect `effect`: bones bound
    /// to the effect bend them too.
    pub fn effect_bend(&self, ids: &FileIds, effect: Id) -> Option<Bends> {
        self.bend_of(ids, Some(effect))
    }

    fn bend_of(&self, ids: &FileIds, effect: Option<Id>) -> Option<Bends> {
        let l = self.drawing.layers.get(self.layer)?;
        if l.is_group() {
            return None;
        }
        // IK reaches nearer on a small clip (a layer's picture is the clip's size)
        let size = (l.pixels.width(), l.pixels.height());
        let chain = || {
            let mine = self.chain(ids);
            effect.map_or_else(|| mine.clone(), |e| effect_chain(e, &mine, ids))
        };
        bends_of(&self.hosts(), |h| self.effects_of(h), |h| self.host_space(h), chain, size)
    }
}

/// The rigs of `hosts` (nearest first; a host's effects by `effects_of`, its space and frame by
/// `space`) that move anything there, as bends of points in the canvas's space, in the same order;
/// one at rest or pulling nothing is passed over. Bound bones are matched against `chain`'s UUIDs;
/// `size` is the clip's (IK reaches nearer on a small one).
fn bends_of<'e>(
    hosts: &[Host],
    effects_of: impl Fn(Host) -> Option<&'e [Effect]>,
    space: impl Fn(Host) -> Option<(Affine, i64)>,
    chain: impl Fn() -> Vec<String>,
    size: (u32, u32),
) -> Option<Bends> {
    // (asked for by the first rig with bound bones, once)
    let mut uuids: Option<Vec<String>> = None;
    let mut rigs = Vec::new();
    for &h in hosts {
        let Some((rig, keys)) = effects_of(h).and_then(rig_of) else { continue };
        let Some((world, frame)) = space(h) else { continue };
        #[cfg(test)]
        POSED.with(|n| n.set(n.get() + 1));
        let pose = Pose::at_within(rig, keys, frame, ik::tolerance(size));
        if pose.posed == pose.rest {
            continue;
        }
        let pulls = if binds(rig) { pulls(rig, uuids.get_or_insert_with(&chain)) } else { vec![true; rig.bones.len()] };
        if !pulls.contains(&true) {
            continue;
        }
        rigs.extend(world.inverse().and_then(|to_rig| Bend::new(rig.clone(), pose, pulls, to_rig)));
    }
    Bends::new(rigs)
}

#[cfg(test)]
thread_local! {
    /// How many rigs [`bends_of`] posed on this thread, for the tests that count its work.
    static POSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A row of a scene as it shows: the scene, its rows' times and the row's index.
#[derive(Clone, Copy)]
pub struct RowInScene<'a> {
    pub clip: &'a Clip,
    pub times: &'a [Option<RowTime>],
    pub row: usize,
}

impl<'a> RowInScene<'a> {
    /// The hosts that can reach the row's own effects, nearest first: the row, then the groups of
    /// rows round it, inside out.
    pub fn hosts(&self) -> Vec<Host> {
        let mut out = vec![Host::Row];
        out.extend(groups::ancestors(&self.clip.layers, self.row).into_iter().rev().map(Host::RowGroup));
        out
    }

    /// The UUIDs of the row and of the groups of rows round it, nearest first.
    pub fn chain(&self, ids: &FileIds) -> Vec<String> {
        let rows = &self.clip.layers;
        std::iter::once(self.row)
            .chain(groups::ancestors(rows, self.row).into_iter().rev())
            .filter_map(|r| rows.get(r).map(|r| ids.uuid(Kind::Object, r.id)))
            .collect()
    }

    /// The rigs reaching the points of the row's own Mesh or Warp effect `effect` (bones bound to
    /// the effect, the row or a group round it bend them), as bends of points in the canvas's
    /// space. `size` is the clip's.
    pub fn effect_bend(&self, ids: &FileIds, effect: Id, size: (u32, u32)) -> Option<Bends> {
        let rows = &self.clip.layers;
        let effects_of = |h: Host| -> Option<&'a [Effect]> {
            match h {
                Host::Row => Some(&rows.get(self.row)?.effects),
                Host::RowGroup(g) => Some(&rows.get(g)?.effects),
                Host::Layer(_) => None,
            }
        };
        let space = |h: Host| -> Option<(Affine, i64)> {
            match h {
                Host::Row => {
                    let (row, time) = (rows.get(self.row)?, self.times.get(self.row)?.as_ref()?);
                    Some((row.space_at(time, true), i64::from(time.frame) - 1))
                }
                Host::RowGroup(g) => {
                    let (group, at) = (rows.get(g)?, self.times.get(g)?.as_ref()?);
                    Some((group.group_matrix_in(at, true), i64::from(at.frame) - 1))
                }
                Host::Layer(_) => None,
            }
        };
        let chain = || effect_chain(effect, &self.chain(ids), ids);
        bends_of(&self.hosts(), effects_of, space, chain, size)
    }
}

/// Whether the layer `id` is within reach of a rig on layer `host` of `clip`: the host itself, or
/// a layer, group or row held by it (a group's members, a row's drawings' layers, a group of rows'
/// rows and their layers).
pub fn reaches(clip: &Clip, host: Id, id: Id) -> bool {
    if host == id {
        return true;
    }
    let rows = &clip.layers;
    for (r, row) in rows.iter().enumerate() {
        let under_host =
            |r: usize| groups::ancestors(rows, r).iter().any(|&g| rows.get(g).is_some_and(|g| g.id == host));
        if row.id == id {
            return under_host(r);
        }
        for d in &row.drawings {
            let Some(i) = d.layers.iter().position(|l| l.id == id) else { continue };
            let in_group =
                groups::ancestors(&d.layers, i).iter().any(|&g| d.layers.get(g).is_some_and(|g| g.id == host));
            return in_group || row.id == host || under_host(r);
        }
    }
    false
}

/// The chain a Mesh or Warp effect `effect` reached by a rig is matched with: its own UUID, then
/// those of its layer and the layers round it (`layer_chain`).
pub fn effect_chain(effect: Id, layer_chain: &[String], ids: &FileIds) -> Vec<String> {
    std::iter::once(ids.uuid(Kind::Object, effect)).chain(layer_chain.iter().cloned()).collect()
}

#[cfg(test)]
mod tests;
