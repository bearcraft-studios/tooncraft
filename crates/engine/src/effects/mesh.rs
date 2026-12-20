//! The Mesh effect: points over a layer joined into triangles, each point moved (by its keys, or
//! by bones) carrying the picture inside its triangles with it.
//!
//! A mesh keeps its points where they rest (in the layer's own space: they are also where each
//! takes the picture from), the triangles between them (three point numbers each, as the Delaunay
//! triangulation of the resting points lays them, less those cut away) and the triangles cut away
//! (each as its point numbers in rising order). Point `i` shows where its keys `cx,i` and `cy,i`
//! put it, else where it rests. Only the triangles are drawn: what lies outside them is left out.
//!
//! [`generate`] makes a mesh by itself over what a picture shows, and [`smudge`] pushes a mesh's
//! points under a brush.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::easing::Easing;
use crate::geom::{Affine, Vec2};
use crate::keyframes::{Channel, FLOAT, KeyValue, Keyframes};
use crate::projfile::json::{get, number};

pub mod generate;
pub mod smudge;

/// The most points a mesh is triangulated with (the rest are left out of it).
pub const MOST_POINTS: usize = 65_535;

/// A triangle as its point numbers in rising order (how a cut one is known).
pub type Triangle = [u32; 3];

/// A Mesh effect's points, triangles and the triangles cut away.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    /// Where each point rests (the layer's own space).
    pub points: Vec<Vec2>,
    /// Three point numbers a triangle, in the order they were laid.
    pub indices: Vec<u32>,
    /// The triangles cut away, as the file lists them.
    pub deleted: Vec<Triangle>,
    /// Where the points show at the frame drawn (their keys, then bones), when that has been
    /// worked out; empty: where they rest. Never saved.
    pub shown: Vec<Vec2>,
}

/// The channel keying point `i`'s x (`x`) or y.
pub fn channel(x: bool, i: usize) -> String {
    format!("{},{i}", if x { "cx" } else { "cy" })
}

/// Point `i` from channel id `id` (`cx,i` or `cy,i`), and whether it is the x.
pub fn channel_point(id: &str) -> Option<(bool, usize)> {
    let (name, i) = id.split_once(',')?;
    let x = match name {
        "cx" => true,
        "cy" => false,
        _ => return None,
    };
    (!i.contains(',')).then(|| i.parse().ok()).flatten().map(|i| (x, i))
}

/// `[a, b, c]` in rising order.
pub fn sorted(t: [u32; 3]) -> Triangle {
    let mut t = t;
    t.sort_unstable();
    t
}

/// A cut triangle as the file packs it: its first number, its second times 256 and its third times
/// 65536 (so only numbers below 256 come back whole).
pub fn pack(t: Triangle) -> u64 {
    let [a, b, c] = t.map(u64::from);
    a + (b << 8) + (c << 16)
}

/// The most points a mesh has whose cut triangles all pack whole.
const PACKED_POINTS: usize = 256;

/// Whether cut triangle `t` comes back whole from its packed number.
fn packs(t: &Triangle) -> bool {
    t.iter().all(|i| (*i as usize) < PACKED_POINTS)
}

/// A cut triangle from the file's number: its three lowest bytes, in rising order.
pub fn unpack(v: u64) -> Triangle {
    sorted([(v & 0xFF) as u32, ((v >> 8) & 0xFF) as u32, ((v >> 16) & 0xFF) as u32])
}

impl Mesh {
    /// The mesh a record holds (`cp`, `i`, `dT`), each missing list empty. With more points than
    /// `dT` can name, the triangles cut away are found from those it keeps instead.
    pub fn read(v: &Value) -> Mesh {
        let list = |key: &str| get(v, key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let points = list("cp")
            .iter()
            .filter_map(|p| {
                let p = p.as_array()?;
                let at = |i: usize| p.get(i).and_then(number).map(|x| x as f32);
                Some(Vec2::new(at(0)?, at(1)?))
            })
            .collect();
        let indices = list("i").iter().filter_map(Value::as_u64).filter_map(|i| u32::try_from(i).ok()).collect();
        let deleted = list("dT").iter().filter_map(Value::as_u64).map(unpack).collect();
        let mut mesh = Mesh { points, indices, deleted, shown: Vec::new() };
        if mesh.points.len() > PACKED_POINTS && mesh.draws() {
            mesh.deleted = mesh.left_out(&mesh.resting_triangles());
        }
        mesh
    }

    /// Its keys as the file writes them: each list only when it holds something (of the triangles
    /// cut away, those that pack whole: the others are found again from the triangles kept).
    pub fn keys(&self) -> Vec<(&'static str, Option<Value>)> {
        let points =
            self.points.iter().map(|p| json!([crate::projfile::json::num(p.x), crate::projfile::json::num(p.y)]));
        vec![
            ("cp", (!self.points.is_empty()).then(|| Value::Array(points.collect()))),
            ("i", (!self.indices.is_empty()).then(|| json!(self.indices))),
            (
                "dT",
                self.deleted
                    .iter()
                    .any(packs)
                    .then(|| json!(self.deleted.iter().filter(|t| packs(t)).map(|t| pack(*t)).collect::<Vec<_>>())),
            ),
        ]
    }

    /// Whether it draws anything: three points and a triangle at least.
    pub fn draws(&self) -> bool {
        self.points.len() >= 3 && self.indices.len() >= 3
    }

    /// Its triangles whose three points it has, each as its point numbers in the order laid.
    pub fn triangles(&self) -> impl Iterator<Item = [usize; 3]> + '_ {
        let n = self.points.len();
        self.indices.as_chunks::<3>().0.iter().filter_map(move |t| {
            let t = t.map(|i| i as usize);
            t.iter().all(|&i| i < n).then_some(t)
        })
    }

    /// Where its points show: as worked out for the frame, else where they rest.
    pub fn shown_points(&self) -> &[Vec2] {
        if self.shown.len() == self.points.len() { &self.shown } else { &self.points }
    }

    /// Where each point shows at `frame`: its keys' value where it has keys, else where it rests.
    pub fn shown(&self, keys: &Keyframes, frame: i64) -> Vec<Vec2> {
        let mut out = self.points.clone();
        // (one pass over the channels: a mesh may have hundreds of points keyed; the first channel
        // of an id with keys counts)
        let mut seen = HashSet::new();
        for c in keys.channels.iter().filter(|c| !c.keys.is_empty()) {
            let Some((x, i)) = channel_point(&c.id) else { continue };
            let Some(p) = out.get_mut(i).filter(|_| seen.insert((x, i))) else { continue };
            let Some(v) = c.float_at(frame).filter(|v| v.is_finite()) else { continue };
            if x {
                p.x = v;
            } else {
                p.y = v;
            }
        }
        out
    }

    /// Keys the points `to` names (their number and where each goes) at `frame`, each channel
    /// taking `easing`; with `first`, a channel's first key also goes on frame 0, holding where its
    /// point rests.
    pub fn key_points(&self, keys: &mut Keyframes, frame: i64, to: &[(usize, Vec2)], easing: &Easing, first: bool) {
        let mut at: HashMap<(bool, usize), usize> = HashMap::with_capacity(keys.channels.len());
        for (k, c) in keys.channels.iter().enumerate() {
            if let Some(id) = channel_point(&c.id) {
                at.entry(id).or_insert(k);
            }
        }
        for &(i, p) in to {
            let Some(rest) = self.points.get(i).copied() else { continue };
            for (x, v, base) in [(true, p.x, rest.x), (false, p.y, rest.y)] {
                let k = *at.entry((x, i)).or_insert_with(|| {
                    keys.channels.push(Channel::new(&channel(x, i), FLOAT));
                    keys.channels.len() - 1
                });
                let Some(c) = keys.channels.get_mut(k) else { continue };
                if c.keys.is_empty() && frame != 0 && first {
                    c.set(0, KeyValue::Float(base), easing);
                }
                c.set(frame, KeyValue::Float(v), easing);
            }
        }
    }

    /// Lays the triangles again: the Delaunay triangulation of the resting points (the first
    /// [`MOST_POINTS`]), in the order it makes them, less those cut away; none under three points.
    pub fn triangulate(&mut self) {
        let cut: HashSet<Triangle> = self.deleted.iter().copied().collect();
        self.indices.clear();
        self.indices.extend(delaunay(&self.points).into_iter().filter(|t| !cut.contains(&sorted(*t))).flatten());
    }

    /// Its triangles where its points rest.
    fn resting_triangles(&self) -> Vec<[Vec2; 3]> {
        let at = |i: usize| self.points.get(i).copied().unwrap_or(Vec2::ZERO);
        self.triangles().map(|t| t.map(at)).collect()
    }

    /// Of the Delaunay triangles of the resting points, those whose middle none of `kept` covers.
    fn left_out(&self, kept: &[[Vec2; 3]]) -> Vec<Triangle> {
        let cover = Cover::new(kept);
        delaunay(&self.points)
            .into_iter()
            .filter(|t| {
                let [a, b, c] = t.map(|i| self.points.get(i as usize).copied().unwrap_or(Vec2::ZERO));
                !cover.holds((a + b + c) * (1.0 / 3.0))
            })
            .map(sorted)
            .collect()
    }

    /// The mesh with its points where `m` takes them (where they rest and where they show), its
    /// triangles as they are.
    pub fn mapped(&self, m: Affine) -> Mesh {
        let to = |points: &[Vec2]| points.iter().map(|p| m.apply(*p)).collect();
        Mesh { points: to(&self.points), shown: to(&self.shown), ..self.clone() }
    }

    /// Lays the triangles again after its points were moved where they rest, its outline and its
    /// holes kept: the Delaunay triangles where its triangles lie now, the others cut away. (Laid
    /// by [`Mesh::triangulate`], points moved far enough to pair up anew would fill its hollows.)
    pub fn lay_within(&mut self) {
        self.deleted = self.left_out(&self.resting_triangles());
        self.triangulate();
    }

    /// Takes point `p` away (its keys in `keys` with it, the later points' keys renumbered): the
    /// cut triangles touching it forgotten, the others renumbered; the triangles laid again.
    pub fn delete_point(&mut self, keys: &mut Keyframes, p: usize) {
        if p >= self.points.len() {
            return;
        }
        self.points.remove(p);
        let p = p as u32;
        self.deleted = self
            .deleted
            .iter()
            .filter(|t| !t.contains(&p))
            .map(|t| sorted(t.map(|i| if i > p { i - 1 } else { i })))
            .collect();
        keys.channels.retain(|c| channel_point(&c.id).is_none_or(|(_, i)| i != p as usize));
        for c in &mut keys.channels {
            if let Some((x, i)) = channel_point(&c.id).filter(|(_, i)| *i > p as usize) {
                c.id = channel(x, i - 1);
            }
        }
        self.triangulate();
    }

    /// The nearest of `points` (where the mesh's points show) to `at` within `reach`.
    pub fn nearest(points: &[Vec2], at: Vec2, reach: f32) -> Option<usize> {
        points
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.distance(at)))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Cuts away every triangle the stroke from `a` to `b` touches (its points where `shown` puts
    /// them), lays the triangles again, then takes away the points no triangle uses any more,
    /// keeping the hole open (triangles laid anew across it are cut too). Whether it cut anything.
    pub fn cut(&mut self, keys: &mut Keyframes, shown: &[Vec2], a: Vec2, b: Vec2) -> bool {
        let hit: Vec<Triangle> = self
            .triangles()
            .filter(|t| {
                let [p, q, r] = t.map(|i| shown.get(i).copied().unwrap_or(Vec2::ZERO));
                segment_meets_triangle(a, b, [p, q, r])
            })
            .map(|t| sorted(t.map(|i| i as u32)))
            .collect();
        if hit.is_empty() {
            return false;
        }
        for t in hit {
            if !self.deleted.contains(&t) {
                self.deleted.push(t);
            }
        }
        self.triangulate();
        self.drop_loose_points(keys);
        true
    }

    /// Takes away the points no triangle uses (highest first), cutting the triangles laid anew
    /// where they were so the hole they leave stays open.
    fn drop_loose_points(&mut self, keys: &mut Keyframes) {
        let used: HashSet<usize> = self.indices.iter().map(|&k| k as usize).collect();
        let loose: Vec<usize> = (0..self.points.len().min(MOST_POINTS)).filter(|i| !used.contains(i)).collect();
        if loose.is_empty() || self.points.len() < 3 {
            return;
        }
        // the triangles before, by their points' places (a point's number changes as others go)
        let place = |m: &Mesh, i: u32| m.points.get(i as usize).map(|p| (p.x.to_bits(), p.y.to_bits()));
        let before: HashSet<[Option<(u32, u32)>; 3]> =
            self.triangles().map(|t| sorted_places(t.map(|i| place(self, i as u32)))).collect();
        for &p in loose.iter().rev() {
            self.delete_point(keys, p);
        }
        let new: Vec<Triangle> = self
            .triangles()
            .filter(|t| !before.contains(&sorted_places(t.map(|i| place(self, i as u32)))))
            .map(|t| sorted(t.map(|i| i as u32)))
            .collect();
        if !new.is_empty() {
            self.deleted.extend(new);
            self.triangulate();
        }
    }
}

/// The Delaunay triangles of `points` (the first [`MOST_POINTS`]), in the order they are made; none
/// under three points or with one that isn't finite.
fn delaunay(points: &[Vec2]) -> Vec<[u32; 3]> {
    let pts: Vec<delaunator::Point> =
        points.iter().take(MOST_POINTS).map(|p| delaunator::Point { x: f64::from(p.x), y: f64::from(p.y) }).collect();
    if pts.len() < 3 || !pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
        return Vec::new();
    }
    let whole = |i: usize| u32::try_from(i).ok();
    delaunator::triangulate(&pts)
        .triangles
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|&[a, b, c]| Some([whole(a)?, whole(b)?, whole(c)?]))
        .collect()
}

/// Triangles sorted into rows of cells, to ask quickly whether a point lies in one of them.
struct Cover<'a> {
    tris: &'a [[Vec2; 3]],
    /// The top of the first row, a row's height and the triangles reaching into each.
    top: f32,
    step: f32,
    rows: Vec<Vec<usize>>,
}

impl<'a> Cover<'a> {
    fn new(tris: &'a [[Vec2; 3]]) -> Cover<'a> {
        let ys = || tris.iter().flatten().map(|p| p.y).filter(|y| y.is_finite());
        let (top, bottom) = ys().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), y| (a.min(y), b.max(y)));
        let count = tris.len().clamp(1, 256);
        let step = if bottom > top { (bottom - top) / count as f32 } else { 1.0 };
        let mut out = Cover { tris, top, step, rows: vec![Vec::new(); count] };
        for (k, t) in tris.iter().enumerate() {
            let [a, b, c] = t.map(|p| out.row(p.y));
            for row in out.rows.iter_mut().take(a.max(b).max(c) + 1).skip(a.min(b).min(c)) {
                row.push(k);
            }
        }
        out
    }

    /// The row `y` is in (the nearest when it is past them).
    fn row(&self, y: f32) -> usize {
        (((y - self.top) / self.step).max(0.0) as usize).min(self.rows.len().saturating_sub(1))
    }

    fn holds(&self, p: Vec2) -> bool {
        let near = self.rows.get(self.row(p.y)).map_or(&[][..], Vec::as_slice);
        near.iter().filter_map(|&k| self.tris.get(k)).any(|t| inside(p, *t))
    }
}

/// Whether `p` lies in triangle `t` (its edges too).
fn inside(p: Vec2, t: [Vec2; 3]) -> bool {
    let [a, b, c] = t;
    let (d0, d1, d2) = ((b - a).cross(p - a), (c - b).cross(p - b), (a - c).cross(p - c));
    (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0)
}

/// Three points' places in a set order.
fn sorted_places(mut t: [Option<(u32, u32)>; 3]) -> [Option<(u32, u32)>; 3] {
    t.sort_unstable();
    t
}

/// Whether the stroke from `a` to `b` touches triangle `t` (crossing an edge, or lying inside).
pub fn segment_meets_triangle(a: Vec2, b: Vec2, t: [Vec2; 3]) -> bool {
    let [p, q, r] = t;
    let area = (q - p).cross(r - p);
    if !area.is_finite() || area.abs() < 1e-12 {
        return false;
    }
    let inside = |x: Vec2| {
        let s = area.signum();
        [(p, q), (q, r), (r, p)].iter().all(|&(u, v)| (v - u).cross(x - u) * s >= 0.0)
    };
    if inside(a) || inside(b) {
        return true;
    }
    [(p, q), (q, r), (r, p)].iter().any(|&(u, v)| segments_cross(a, b, u, v))
}

/// Whether segments `a`–`b` and `c`–`d` meet.
fn segments_cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let side = |p: Vec2, q: Vec2, x: Vec2| (q - p).cross(x - p);
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    (d1 * d2 <= 0.0) && (d3 * d4 <= 0.0) && !(d1 == 0.0 && d2 == 0.0 && d3 == 0.0 && d4 == 0.0)
}

#[cfg(test)]
mod tests;
