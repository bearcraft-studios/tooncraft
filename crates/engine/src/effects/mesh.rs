//! The Mesh effect: points over a layer joined into triangles, each point moved (by its keys, or
//! by bones) carrying the picture inside its triangles with it.
//!
//! A mesh keeps its points where they rest (in the layer's own space: they are also where each
//! takes the picture from), the triangles between them (three point numbers each, as the Delaunay
//! triangulation of the resting points lays them, less those cut away) and the triangles cut away
//! (each as its point numbers in rising order). Point `i` shows where its keys `cx,i` and `cy,i`
//! put it, else where it rests. Only the triangles are drawn: what lies outside them is left out.

use serde_json::{Value, json};

use crate::geom::{Affine, Vec2};
use crate::keyframes::Keyframes;
use crate::projfile::json::{get, number};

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

/// A cut triangle from the file's number: its three lowest bytes, in rising order.
pub fn unpack(v: u64) -> Triangle {
    sorted([(v & 0xFF) as u32, ((v >> 8) & 0xFF) as u32, ((v >> 16) & 0xFF) as u32])
}

impl Mesh {
    /// The mesh a record holds (`cp`, `i`, `dT`), each missing list empty.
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
        Mesh { points, indices, deleted, shown: Vec::new() }
    }

    /// Its keys as the file writes them: each list only when it holds something.
    pub fn keys(&self) -> Vec<(&'static str, Option<Value>)> {
        let points =
            self.points.iter().map(|p| json!([crate::projfile::json::num(p.x), crate::projfile::json::num(p.y)]));
        vec![
            ("cp", (!self.points.is_empty()).then(|| Value::Array(points.collect()))),
            ("i", (!self.indices.is_empty()).then(|| json!(self.indices))),
            (
                "dT",
                (!self.deleted.is_empty()).then(|| json!(self.deleted.iter().map(|t| pack(*t)).collect::<Vec<_>>())),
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
        self.points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let at = |x: bool, plain: f32| {
                    keys.float_at(&channel(x, i), frame).filter(|v| v.is_finite()).unwrap_or(plain)
                };
                Vec2::new(at(true, p.x), at(false, p.y))
            })
            .collect()
    }

    /// Lays the triangles again: the Delaunay triangulation of the resting points (the first
    /// [`MOST_POINTS`]), in the order it makes them, less those cut away; none under three points.
    pub fn triangulate(&mut self) {
        self.indices.clear();
        let pts: Vec<delaunator::Point> = self
            .points
            .iter()
            .take(MOST_POINTS)
            .map(|p| delaunator::Point { x: f64::from(p.x), y: f64::from(p.y) })
            .collect();
        if pts.len() < 3 || !pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
            return;
        }
        let t = delaunator::triangulate(&pts);
        for &[a, b, c] in t.triangles.as_chunks::<3>().0 {
            let (Ok(a), Ok(b), Ok(c)) = (u32::try_from(a), u32::try_from(b), u32::try_from(c)) else { continue };
            if !self.deleted.contains(&sorted([a, b, c])) {
                self.indices.extend([a, b, c]);
            }
        }
    }

    /// The mesh with its points where `m` takes them (where they rest and where they show), its
    /// triangles as they are.
    pub fn mapped(&self, m: Affine) -> Mesh {
        let to = |points: &[Vec2]| points.iter().map(|p| m.apply(*p)).collect();
        Mesh { points: to(&self.points), shown: to(&self.shown), ..self.clone() }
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
        let used = |m: &Mesh, i: usize| m.indices.iter().any(|&k| k as usize == i);
        let loose: Vec<usize> = (0..self.points.len().min(MOST_POINTS)).filter(|&i| !used(self, i)).collect();
        if loose.is_empty() || self.points.len() < 3 {
            return;
        }
        // the triangles before, by their points' places (a point's number changes as others go)
        let place = |m: &Mesh, i: u32| m.points.get(i as usize).map(|p| (p.x.to_bits(), p.y.to_bits()));
        let before: Vec<[Option<(u32, u32)>; 3]> =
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
