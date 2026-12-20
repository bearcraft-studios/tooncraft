//! The rig's hierarchy as its page lists it: each bone followed by the bones under it (in the
//! rig's order), and moving a bone, with the bones under it, to another parent or another place
//! among its siblings. The rig is then kept in the list's order, so parents still come before
//! their children.

use super::pose::{self, Local, Placed};
use super::{Bone, Bones, NONE, ROTATION, X, Y, channel, channel_bone};
use crate::geom::Vec2;
use crate::groups::{self, Drop, Nested};
use crate::keyframes::{KeyValue, Keyframes};

/// A bone in the hierarchy's order: its index in the rig and how many parents it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub bone: usize,
    pub depth: usize,
}

impl Nested for Node {
    fn depth(&self) -> usize {
        self.depth
    }
    fn set_depth(&mut self, depth: usize) {
        self.depth = depth;
    }
    // any bone can take others under it, and none is folded away
    fn is_group(&self) -> bool {
        true
    }
    fn is_collapsed(&self) -> bool {
        false
    }
}

/// Where a moved bone goes, by another bone (its index): right above it, beside it; right below
/// it, which is at the top of the bones under it; at the top of the bones under it; or last at the
/// top level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Above(usize),
    Below(usize),
    Into(usize),
    End,
}

/// The rig's bones in the hierarchy's order: each bone with no parent in the rig's order, each
/// followed by the bones under it, they too in the rig's order.
pub fn tree(rig: &Bones) -> Vec<Node> {
    let n = rig.bones.len();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for (i, b) in rig.bones.iter().enumerate() {
        match b.parent_index(i).and_then(|p| children.get_mut(p)) {
            Some(list) => list.push(i),
            None => roots.push(i),
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut stack: Vec<Node> = roots.iter().rev().map(|&bone| Node { bone, depth: 0 }).collect();
    while let Some(node) = stack.pop() {
        out.push(node);
        if let Some(list) = children.get(node.bone) {
            stack.extend(list.iter().rev().map(|&bone| Node { bone, depth: node.depth + 1 }));
        }
    }
    out
}

/// The point `world` in the frame of a parent placed at `p`: x in its lengths, y in pixels square
/// to it (on a parent with no length, x 0 and y how far the point lies to its side).
fn in_frame(p: &Placed, world: Vec2) -> Vec2 {
    match p.frame().inverse() {
        Some(back) => back.apply(world),
        None => {
            let (s, c) = p.rotation.sin_cos();
            Vec2::new(0.0, (world - p.head).dot(Vec2::new(-s, c)))
        }
    }
}

impl Bones {
    /// Moves bone `i` and the bones under it to `to`, and keeps the rig in the hierarchy's order.
    /// A bone given another parent stays where it rests, and each of its position and rotation
    /// keys keeps where it put the bone at its frame (the parents posed by their keys there,
    /// before IK). The bones' parents, IK targets and keys (`keys`: the rig's) follow their new
    /// places. Each bone's new index by its old one; none (and nothing changed) when it can't go
    /// there (onto itself or a bone under it) or would stay where it is.
    pub fn move_bone(&mut self, keys: &mut Keyframes, i: usize, to: Place) -> Option<Vec<usize>> {
        let n = self.bones.len();
        let mut list = tree(self);
        let at = |list: &[Node], b: usize| list.iter().position(|x| x.bone == b);
        let from = at(&list, i)?;
        let drop = match to {
            Place::Above(b) => Drop::Above(at(&list, b)?),
            Place::Below(b) => Drop::Below(at(&list, b)?),
            Place::Into(b) => Drop::Into(at(&list, b)?),
            Place::End => Drop::End,
        };
        // no deeper than the rig has bones
        groups::move_block_within(&mut list, from, drop, n)?;
        // each place's bone and its parent (old indices), and each bone's new index
        let order: Vec<usize> = list.iter().map(|x| x.bone).collect();
        let parents: Vec<Option<usize>> =
            (0..list.len()).map(|k| groups::parent(&list, k).and_then(|p| list.get(p)).map(|x| x.bone)).collect();
        let mut map: Vec<usize> = (0..n).collect();
        for (new, &old) in order.iter().enumerate() {
            if let Some(slot) = map.get_mut(old) {
                *slot = new;
            }
        }
        let was = self.bones.get(i)?.parent_index(i);
        let now = map.get(i).and_then(|&k| parents.get(k)).copied().flatten();
        if was != now {
            self.reparent(keys, i, now);
        }
        // the bones in their new order, each naming its parent and target by their new places
        let old = std::mem::take(&mut self.bones);
        let new_index = |j: usize| map.get(j).copied();
        self.bones = order
            .iter()
            .zip(&parents)
            .filter_map(|(&o, parent)| {
                let mut b: Bone = old.get(o)?.clone();
                b.parent = parent.and_then(new_index).map_or(NONE, |p| p as i64);
                if let Some(t) = usize::try_from(b.constraints.ik_target).ok().filter(|t| *t < n).and_then(new_index) {
                    b.constraints.ik_target = t as i64;
                }
                Some(b)
            })
            .collect();
        for c in &mut keys.channels {
            let renamed =
                channel_bone(&c.id).filter(|(_, j)| *j < n).and_then(|(name, j)| Some(channel(name, new_index(j)?)));
            if let Some(id) = renamed {
                c.id = id;
            }
        }
        Some(map)
    }

    /// Bone `i` put under `parent` (or none), indices as they are: its rest values, and its
    /// position and rotation keys, made over against the new parent so it stays where it was.
    pub(super) fn reparent(&mut self, keys: &mut Keyframes, i: usize, parent: Option<usize>) {
        let Some(b) = self.bones.get(i) else { return };
        let was = b.parent_index(i);
        let independent = b.constraints.independent_rotation;
        // a rotation turns with its parent's unless it is independent
        let turn = |p: Option<&Placed>| if independent { 0.0 } else { p.map_or(0.0, |p| p.rotation) };
        // the keys, each at its frame with the parents posed there (before anything changes)
        let mut keyed: Vec<(String, usize, f32)> = Vec::new();
        for name in [X, Y, ROTATION] {
            let id = channel(name, i);
            let Some(c) = keys.channel(&id) else { continue };
            for (k, key) in c.keys.iter().enumerate() {
                let placed = pose::keyed(self, keys, key.frame);
                let local = Local::at(b, i, keys, key.frame);
                let (old, new) = (was.and_then(|p| placed.get(p)), parent.and_then(|p| placed.get(p)));
                let v = if name == ROTATION {
                    local.rotation + turn(old) - turn(new)
                } else {
                    let world = old.map_or(local.position, |p| p.frame().apply(local.position));
                    let there = new.map_or(world, |p| in_frame(p, world));
                    if name == X { there.x } else { there.y }
                };
                keyed.push((id.clone(), k, v));
            }
        }
        for (id, k, v) in keyed {
            if let Some(key) = keys.channels.iter_mut().find(|c| c.id == id).and_then(|c| c.keys.get_mut(k)) {
                key.value = KeyValue::Float(v);
            }
        }
        // the rest pose
        let rest = pose::Pose::rest(self).rest;
        let Some(world) = rest.get(i).copied() else { return };
        let new = parent.and_then(|p| rest.get(p));
        let position = new.map_or(world.head, |p| in_frame(p, world.head));
        let rotation = world.rotation - turn(new);
        if let Some(b) = self.bones.get_mut(i) {
            b.position = position;
            b.rotation = rotation;
            b.parent = parent.map_or(NONE, |p| p as i64);
        }
    }
}
