//! What rigs reach and which bones bend what: groups, rows and groups of rows as hosts, bindings
//! by UUID (and through a project file), text and symbol layers carried rigidly, a Warp's and a
//! Mesh's points.

use std::f32::consts::FRAC_PI_2;

use super::*;
use crate::bones::{Bone, LENGTH, NONE, ROTATION, VectorSkinning, X, channel};
use crate::easing::Easing;
use crate::effects::{BONES, Effect, EffectCache, EffectKind};
use crate::keyframes::{FLOAT, KeyValue, Keyframes};
use crate::project::{DrawingLayer, Project};
use crate::text::TextArt;

/// A bone with no parent from `(hx, hy)` to `(tx, ty)`.
fn stick(name: &str, (hx, hy): (f32, f32), (tx, ty): (f32, f32)) -> Bone {
    let mut b = Bone::new(name, NONE, Vec2::new(hx, hy));
    (b.rotation, b.length) = ((ty - hy).atan2(tx - hx), (tx - hx).hypot(ty - hy));
    b
}

fn rig_effect(p: &mut Project, bones: Vec<Bone>, keys: Keyframes) -> Effect {
    let mut fx = Effect::new(p.new_id(), BONES);
    fx.kind = EffectKind::Bones(Bones { bones, vector_skinning: VectorSkinning::Smooth });
    fx.keyframes = keys;
    fx
}

fn key(k: &mut Keyframes, name: &str, bone: usize, v: f32) {
    k.channel_mut(&channel(name, bone), FLOAT).unwrap().set(0, KeyValue::Float(v), &Easing::default());
}

/// A pixel layer holding a white bar 120 × 10 with its middle line at `y` (x 20 to 140).
fn bar(p: &mut Project, name: &str, y: i32) -> DrawingLayer {
    let mut l = p.new_drawing_layer(name);
    l.pixels.paste(20, y - 5, 120, 10, &[255; 120 * 10 * 4]);
    l
}

/// A 200 × 200 project whose drawing holds group G (A, the bar at 100, and C, the bar at 160,
/// inside it) and O (a bar at 40) outside it.
fn grouped() -> Project {
    let mut p = Project::new("t", 200, 200, 24);
    let g = p.new_layer_group("G");
    let (mut a, mut c) = (bar(&mut p, "A", 100), bar(&mut p, "C", 160));
    (a.depth, c.depth) = (1, 1);
    let o = bar(&mut p, "O", 40);
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers = vec![g, a, c, o];
    d.settle_groups();
    p
}

/// The two bones along A's and C's bars.
fn two_sticks() -> Vec<Bone> {
    vec![stick("B1", (20.0, 100.0), (140.0, 100.0)), stick("B2", (20.0, 160.0), (140.0, 160.0))]
}

fn updated(p: &Project) -> EffectCache {
    let mut cache = EffectCache::default();
    cache.update(&p.scenes[0], 1, 2048, &p.file);
    cache
}

fn layer(p: &Project, i: usize) -> &DrawingLayer {
    &p.scenes[0].layers[0].drawings[0].layers[i]
}

/// Whether layer `i`'s picture as the cache shows it covers `(x, y)` (its own when the cache has
/// none).
fn covers(p: &Project, cache: &EffectCache, i: usize, x: u32, y: u32) -> bool {
    let l = layer(p, i);
    cache.get(l.id).unwrap_or(&l.pixels).pixel(x, y)[3] > 0
}

#[test]
fn a_groups_rig_bends_what_it_holds_and_nothing_outside() {
    let mut p = grouped();
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 60.0);
    let fx = rig_effect(&mut p, vec![stick("B1", (20.0, 100.0), (140.0, 100.0))], k);
    p.scenes[0].layers[0].drawings[0].layers[0].effects.push(fx);
    let cache = updated(&p);
    // A and C (one bone: every point goes with it) moved 40 right; O, outside the group, as painted
    for (i, y) in [(1, 100), (2, 160)] {
        assert!(covers(&p, &cache, i, 175, y), "{i}");
        assert!(!covers(&p, &cache, i, 45, y), "{i}");
    }
    assert!(cache.get(layer(&p, 3).id).is_none());
    // the group itself isn't bent (it has no picture of its own)
    assert!(cache.get(layer(&p, 0).id).is_none());
}

#[test]
fn a_rows_rig_bends_its_drawings_layers_and_a_group_of_rows_the_rows_in_it() {
    // on the row: its keys count from the scene's first frame
    let mut p = grouped();
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 60.0);
    let fx = rig_effect(&mut p, vec![stick("B1", (20.0, 100.0), (140.0, 100.0))], k.clone());
    p.scenes[0].layers[0].effects.push(fx);
    let cache = updated(&p);
    for (i, y) in [(1, 100), (2, 160), (3, 40)] {
        assert!(covers(&p, &cache, i, 175, y), "{i}");
        assert!(!covers(&p, &cache, i, 45, y), "{i}");
    }
    // on a group of rows round the row: the same
    let mut p = grouped();
    let mut g = p.new_row_group("Rows");
    g.effects.push(rig_effect(&mut p, vec![stick("B1", (20.0, 100.0), (140.0, 100.0))], k));
    let clip = &mut p.scenes[0];
    clip.layers[0].depth = 1;
    clip.layers.insert(0, g);
    clip.settle_groups();
    let mut cache = EffectCache::default();
    cache.update(&p.scenes[0], 1, 2048, &p.file);
    let a = &p.scenes[0].layers[1].drawings[0].layers[1];
    assert_eq!(cache.get(a.id).unwrap().pixel(175, 100)[3], 255);
    assert_eq!(cache.get(a.id).unwrap().pixel(45, 100)[3], 0);
}

#[test]
fn the_nearest_rig_bends_a_layer() {
    // the group's rig moves things 40 right, A's own (at rest) holds it where it is
    let mut p = grouped();
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 60.0);
    let group_rig = rig_effect(&mut p, vec![stick("B1", (20.0, 100.0), (140.0, 100.0))], k);
    let own = rig_effect(&mut p, vec![stick("B1", (20.0, 100.0), (140.0, 100.0))], Keyframes::default());
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers[0].effects.push(group_rig);
    d.layers[1].effects.push(own);
    let cache = updated(&p);
    assert!(cache.get(layer(&p, 1).id).is_none());
    assert!(covers(&p, &cache, 2, 175, 160));
}

#[test]
fn bound_bones_bend_only_their_layers_matched_by_uuid() {
    let mut p = grouped();
    let a = p.file.uuid(Kind::Object, layer(&p, 1).id);
    let mut bones = two_sticks();
    bones[0].bound_layers = vec![a.clone()];
    // B2 moved: A (bound to B1 alone) stays, C (bound to nothing: the unbound B2 pulls it) moves
    let mut k = Keyframes::default();
    key(&mut k, X, 1, 60.0);
    let fx = rig_effect(&mut p, bones.clone(), k);
    p.scenes[0].layers[0].drawings[0].layers[0].effects.push(fx);
    let cache = updated(&p);
    assert!(covers(&p, &cache, 1, 30, 100) && !covers(&p, &cache, 1, 175, 100));
    assert!(covers(&p, &cache, 2, 175, 160) && !covers(&p, &cache, 2, 45, 160));
    // B1 moved instead: A goes with it, C (B1 never pulls what isn't bound to it) stays
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 60.0);
    p.scenes[0].layers[0].drawings[0].layers[0].effects[0].keyframes = k;
    let cache = updated(&p);
    assert!(covers(&p, &cache, 1, 175, 100) && !covers(&p, &cache, 1, 45, 100));
    assert!(covers(&p, &cache, 2, 30, 160) && !covers(&p, &cache, 2, 175, 160));
    // bound to the group, B1 pulls everything in it (and B2, bound to nothing, nothing)
    let g = p.file.uuid(Kind::Object, layer(&p, 0).id);
    if let EffectKind::Bones(rig) = &mut p.scenes[0].layers[0].drawings[0].layers[0].effects[0].kind {
        rig.bones[0].bound_layers = vec![g];
    }
    let cache = updated(&p);
    assert!(covers(&p, &cache, 1, 175, 100));
    assert!(covers(&p, &cache, 2, 175, 160) && !covers(&p, &cache, 2, 45, 160));
    // a UUID no layer has: as if nothing were bound to B1, its pull goes nowhere
    if let EffectKind::Bones(rig) = &mut p.scenes[0].layers[0].drawings[0].layers[0].effects[0].kind {
        rig.bones[0].bound_layers = vec!["NOT-A-LAYER".into()];
    }
    let cache = updated(&p);
    assert!(cache.get(layer(&p, 1).id).is_none() && cache.get(layer(&p, 2).id).is_none());
}

#[test]
fn the_chain_runs_from_the_layer_out_through_its_groups_row_and_the_rows_groups() {
    let mut p = grouped();
    let mut rows = p.new_row_group("Rows");
    rows.depth = 0;
    let clip = &mut p.scenes[0];
    clip.layers[0].depth = 1;
    clip.layers.insert(0, rows);
    clip.settle_groups();
    let clip = &p.scenes[0];
    let times = clip.row_times(1);
    let d = &clip.layers[1].drawings[0];
    let at = InScene { clip, times: &times, row: 1, drawing: d, layer: 2 };
    let uuid = |id| p.file.uuid(Kind::Object, id);
    assert_eq!(
        at.chain(&p.file),
        vec![uuid(d.layers[2].id), uuid(d.layers[0].id), uuid(clip.layers[1].id), uuid(clip.layers[0].id)]
    );
    assert_eq!(at.hosts(), vec![Host::Layer(2), Host::Layer(0), Host::Row, Host::RowGroup(0)]);
    // what a rig reaches: what its host holds
    let (g, c, o, row, group) = (d.layers[0].id, d.layers[2].id, d.layers[3].id, clip.layers[1].id, clip.layers[0].id);
    assert!(reaches(clip, g, c) && reaches(clip, g, g) && !reaches(clip, g, o));
    assert!(reaches(clip, row, o) && !reaches(clip, row, group));
    assert!(reaches(clip, group, row) && reaches(clip, group, c));
    assert!(!reaches(clip, c, g));
}

#[test]
fn bindings_are_saved_and_read_back_by_the_files_uuids() {
    let mut p = grouped();
    let a = p.file.uuid(Kind::Object, layer(&p, 1).id);
    let mut bones = two_sticks();
    bones[0].bound_layers = vec![a.clone()];
    let mut k = Keyframes::default();
    key(&mut k, X, 1, 60.0);
    let fx = rig_effect(&mut p, bones, k);
    p.scenes[0].layers[0].drawings[0].layers[0].effects.push(fx);
    let bytes = crate::projfile::write(&p, &crate::projfile::EditState::default(), 0).unwrap();
    let back = crate::projfile::read(&bytes).unwrap().project;
    let d = &back.scenes[0].layers[0].drawings[0];
    let names: Vec<&str> = d.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["G", "A", "C", "O"]);
    let EffectKind::Bones(rig) = &d.layers[0].effects[0].kind else { panic!("no rig") };
    // the same UUID string, and it is the one the read layer has
    assert_eq!(rig.bones[0].bound_layers, vec![a.clone()]);
    assert_eq!(back.file.uuid(Kind::Object, d.layers[1].id), a);
    assert!(rig.bones[1].bound_layers.is_empty());
    // and it still binds: B2 moved, A stays, C moves
    let cache = updated(&back);
    assert!(cache.get(d.layers[1].id).is_none());
    assert_eq!(cache.get(d.layers[2].id).unwrap().pixel(175, 160)[3], 255);
    // written a second time, byte for byte the same record
    let again = crate::projfile::write(&back, &crate::projfile::EditState::default(), 0).unwrap();
    let twice = crate::projfile::read(&again).unwrap().project;
    assert_eq!(twice.scenes[0].layers[0].drawings[0].layers[0].effects, d.layers[0].effects);
}

#[test]
fn text_and_symbol_layers_follow_their_bone_rigidly() {
    // the row's rig: B1 from (50, 100) to (150, 100), turned a quarter about its head
    let mut p = Project::new("t", 200, 200, 24);
    let mut text = p.new_text_layer("T", TextArt::default());
    text.transform.position = Vec2::new(100.0, 100.0);
    let mut symbol = p.new_symbol_layer("S", 999, Vec2::new(10.0, 10.0));
    symbol.transform.position = Vec2::new(150.0, 100.0);
    symbol.transform.scale = Vec2::new(2.0, 2.0);
    let mut k = Keyframes::default();
    key(&mut k, ROTATION, 0, FRAC_PI_2);
    let fx = rig_effect(&mut p, vec![stick("B1", (50.0, 100.0), (150.0, 100.0))], k);
    let clip = &mut p.scenes[0];
    clip.layers[0].effects.push(fx);
    clip.layers[0].drawings[0].layers = vec![text, symbol];
    let cache = updated(&p);
    let clip = &p.scenes[0];
    let (row, time) = (&clip.layers[0], crate::group_loop::RowTime::plain(1));
    let world = |i: usize| cache.world(row, &row.drawings[0].layers[i], &time, 0, 24, true);
    let close = |a: Vec2, b: Vec2| a.distance(b) < 1e-2;
    // the text's pivot (its origin), on the bone half way, goes down to (50, 150); its x axis
    // turns a quarter: a point 10 along it lands 10 below
    let t = world(0);
    assert!(close(t.apply(Vec2::ZERO), Vec2::new(50.0, 150.0)), "{:?}", t.apply(Vec2::ZERO));
    assert!(close(t.apply(Vec2::new(10.0, 0.0)), Vec2::new(50.0, 160.0)), "{:?}", t.apply(Vec2::new(10.0, 0.0)));
    assert!((t.rotation() - FRAC_PI_2).abs() < 1e-3);
    // the symbol's pivot (10, 10) on the bone's tail goes to (50, 200); its scale kept
    let s = world(1);
    assert!(close(s.apply(Vec2::new(10.0, 10.0)), Vec2::new(50.0, 200.0)), "{:?}", s.apply(Vec2::new(10.0, 10.0)));
    assert!((s.scale_factor() - 2.0).abs() < 1e-3);
    // not bent as pictures: nothing made for them
    assert!(cache.get(row.drawings[0].layers[0].id).is_none());
    // at rest (the key taken away): placed by their transforms
    p.scenes[0].layers[0].effects[0].keyframes = Keyframes::default();
    let cache = updated(&p);
    let row = &p.scenes[0].layers[0];
    let t = cache.world(row, &row.drawings[0].layers[0], &time, 0, 24, true);
    assert!(close(t.apply(Vec2::ZERO), Vec2::new(100.0, 100.0)));
}

#[test]
fn a_bend_works_in_the_layers_own_space() {
    // A moved 5 down inside G, G moved 10 right: A's points are in G's space 5 lower
    let mut p = grouped();
    let mut k = Keyframes::default();
    key(&mut k, LENGTH, 0, 240.0);
    let fx = rig_effect(&mut p, vec![stick("B1", (20.0, 100.0), (140.0, 100.0))], k);
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers[0].effects.push(fx);
    d.layers[0].transform.position = Vec2::new(10.0, 0.0);
    d.layers[1].transform.position = Vec2::new(0.0, 5.0);
    d.settle_groups();
    let clip = &p.scenes[0];
    let times = clip.row_times(1);
    let at = InScene { clip, times: &times, row: 0, drawing: &clip.layers[0].drawings[0], layer: 1 };
    let (host, bend) = at.bend(&p.file).unwrap();
    assert_eq!(host, Host::Layer(0));
    let world = clip.layers[0].world_at(&clip.layers[0].drawings[0].layers[1], &times[0].clone().unwrap(), 0, 24, true);
    let own = bend.in_space(world).unwrap();
    assert!(own.to_rig.apply(Vec2::ZERO).distance(Vec2::new(0.0, 5.0)) < 1e-4);
    // the bone doubled in length from its head: a point on its tail goes twice as far
    let p1 = own.point(Vec2::new(140.0, 95.0)).unwrap();
    assert!(p1.distance(Vec2::new(260.0, 95.0)) < 1e-2, "{p1:?}");
}

#[test]
fn a_warps_and_a_meshs_points_follow_the_bones() {
    // one bone moved 40 right: every point goes with it
    let rig = Bones { bones: vec![stick("B1", (20.0, 100.0), (140.0, 100.0))], ..Bones::default() };
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 60.0);
    let pose = Pose::at(&rig, &k, 0);
    let bend = Bend::new(rig.clone(), pose.clone(), vec![true], Affine::IDENTITY).unwrap();
    let area = IRect::new(20, 95, 140, 105);
    let mut rest = Warp::default();
    rest.offsets[5] = Vec2::new(0.1, 0.0);
    let w = bend.warp_points(area, &rest);
    // 40 of 120 across is a third more for every point, the one already off by a tenth kept off
    for (k, o) in w.offsets.iter().enumerate() {
        let was = if k == 5 { 0.1 } else { 0.0 };
        assert!((o.x - (was + 1.0 / 3.0)).abs() < 1e-4 && o.y.abs() < 1e-4, "{k}: {o:?}");
    }
    let m = bend.mesh_points(&[Vec2::new(30.0, 100.0), Vec2::new(80.0, 300.0)]);
    assert!(m[0].distance(Vec2::new(70.0, 100.0)) < 1e-3 && m[1].distance(Vec2::new(120.0, 300.0)) < 1e-3);
    // two bones, only the far one moving: a point on the still one stays, one on the other goes
    let rig = Bones {
        bones: vec![stick("B1", (20.0, 100.0), (140.0, 100.0)), stick("B2", (20.0, 300.0), (140.0, 300.0))],
        ..Bones::default()
    };
    let mut k = Keyframes::default();
    key(&mut k, X, 1, 60.0);
    let bend = Bend::new(rig.clone(), Pose::at(&rig, &k, 0), vec![true, true], Affine::IDENTITY).unwrap();
    let m = bend.mesh_points(&[Vec2::new(80.0, 100.0), Vec2::new(80.0, 300.0)]);
    assert!(m[0].distance(Vec2::new(80.0, 100.0)) < 0.05, "{:?}", m[0]);
    assert!(m[1].distance(Vec2::new(120.0, 300.0)) < 0.05, "{:?}", m[1]);
    // pulled by neither (both bound elsewhere): the points stay
    let none = Bend::new(rig.clone(), Pose::at(&rig, &k, 0), vec![false, false], Affine::IDENTITY).unwrap();
    assert_eq!(none.mesh_points(&[Vec2::new(80.0, 300.0)]), vec![Vec2::new(80.0, 300.0)]);
    assert_eq!(none.warp_points(area, &rest), rest);
}

/// A Mesh effect with no triangle yet (just added, its first points being laid) beside the rig: the
/// bones bend the layer itself, as without it, and the layer shows; with a triangle to draw through
/// the mesh's points take the bones, the layer drawn through them.
#[test]
fn a_mesh_without_a_triangle_leaves_the_layer_to_the_bones() {
    let shown = |points: Option<&[Vec2]>| {
        let mut p = Project::new("t", 200, 200, 24);
        let mut a = bar(&mut p, "A", 100);
        if let Some(points) = points {
            let mut fx = Effect::new(p.new_id(), crate::effects::MESH);
            if let EffectKind::Mesh(m) = &mut fx.kind {
                m.points = points.to_vec();
                m.triangulate();
            }
            a.effects.push(fx);
        }
        let mut k = Keyframes::default();
        key(&mut k, ROTATION, 0, FRAC_PI_2);
        let rig = rig_effect(&mut p, vec![stick("B1", (20.0, 100.0), (140.0, 100.0))], k);
        a.effects.push(rig);
        p.scenes[0].layers[0].drawings[0].layers = vec![a];
        let cache = updated(&p);
        (covers(&p, &cache, 0, 20, 160), covers(&p, &cache, 0, 120, 100), cache.get(layer(&p, 0).id).cloned())
    };
    // turned a quarter about its left end: the bar runs down from (20, 100)
    let alone = shown(None);
    assert_eq!((alone.0, alone.1), (true, false));
    let corners = [Vec2::new(0.0, 80.0), Vec2::new(200.0, 80.0), Vec2::new(200.0, 120.0), Vec2::new(0.0, 120.0)];
    for n in 0..3 {
        let with = shown(corners.get(..n));
        assert!(with.2 == alone.2, "a mesh of {n} points: the layer bent as without it");
    }
    let through = shown(corners.get(..));
    assert!(through.2.is_some() && through.0, "drawn through the mesh its points bent");
}

/// A one-drawing project (the bar A at 100 on the row's drawing) whose row carries a Mesh over the
/// band y 80 to 120 across the canvas; the mesh's id.
fn row_with_mesh() -> (Project, Id) {
    let mut p = Project::new("t", 200, 200, 24);
    let a = bar(&mut p, "A", 100);
    p.scenes[0].layers[0].drawings[0].layers = vec![a];
    let mut fx = Effect::new(p.new_id(), crate::effects::MESH);
    if let EffectKind::Mesh(m) = &mut fx.kind {
        m.points = vec![Vec2::new(0.0, 80.0), Vec2::new(200.0, 80.0), Vec2::new(200.0, 120.0), Vec2::new(0.0, 120.0)];
        m.triangulate();
    }
    let id = fx.id;
    p.scenes[0].layers[0].effects.push(fx);
    (p, id)
}

#[test]
fn bones_on_a_row_move_its_own_meshs_points() {
    // at rest: the row's picture is its bar where it was
    let (mut p, mesh) = row_with_mesh();
    let row = p.scenes[0].layers[0].id;
    let shown = |_: &Project, c: &EffectCache, x: u32| c.get(row).is_some_and(|r| r.pixel(x, 100)[3] > 0);
    let cache = updated(&p);
    assert!(shown(&p, &cache, 30) && !shown(&p, &cache, 175));
    // a rig on the row, its one bone bound to the mesh alone, moved 40 right: the mesh's points go
    // with it (the bar now 60 to 180), the bar's own layer left as it is
    let mut bones = vec![stick("B1", (20.0, 100.0), (140.0, 100.0))];
    bones[0].bound_layers = vec![p.file.uuid(Kind::Object, mesh)];
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 60.0);
    let fx = rig_effect(&mut p, bones, k);
    p.scenes[0].layers[0].effects.push(fx);
    let cache = updated(&p);
    assert!(shown(&p, &cache, 175) && shown(&p, &cache, 62), "the bar carried 40 right");
    assert!(!shown(&p, &cache, 45), "nothing left where its start was");
    assert!(cache.get(layer(&p, 0).id).is_none(), "the layer itself isn't bent (its bone is bound elsewhere)");
    let EffectKind::Mesh(m) = &p.scenes[0].layers[0].effects[0].kind else { panic!("not a mesh") };
    assert_eq!(m.points[0], Vec2::new(0.0, 80.0), "the record's points stay");
    // the same rig on a group of rows round the row: the same
    let (mut p, mesh) = row_with_mesh();
    let mut bones = vec![stick("B1", (20.0, 100.0), (140.0, 100.0))];
    bones[0].bound_layers = vec![p.file.uuid(Kind::Object, mesh)];
    let mut g = p.new_row_group("Rows");
    let mut k = Keyframes::default();
    key(&mut k, X, 0, 60.0);
    g.effects.push(rig_effect(&mut p, bones, k));
    let clip = &mut p.scenes[0];
    clip.layers[0].depth = 1;
    clip.layers.insert(0, g);
    clip.settle_groups();
    let row = p.scenes[0].layers[1].id;
    let cache = updated(&p);
    assert!(cache.get(row).is_some_and(|r| r.pixel(175, 100)[3] > 0 && r.pixel(45, 100)[3] == 0));
}
