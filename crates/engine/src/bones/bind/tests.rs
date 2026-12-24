//! What rigs reach and which bones bend what: groups, rows and groups of rows as hosts, bindings
//! by UUID (and through a project file), text and symbol layers carried rigidly, a Warp's and a
//! Mesh's points.

use std::f32::consts::FRAC_PI_2;

use super::*;
use crate::bones::skin::SKINNED;
use crate::bones::{Bone, LENGTH, NONE, ROTATION, VectorSkinning, X, Y, channel};
use crate::easing::Easing;
use crate::effects::{BONES, Effect, EffectCache, EffectKind};
use crate::keyframes::{FLOAT, KeyValue, Keyframes};
use crate::project::{DrawingLayer, Project};
use crate::text::TextArt;
use crate::vector::path::{PathPoint, Subpath};
use crate::vector::{Paint, VectorArt, VectorShape};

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

/// What a rig sits on, round the bar A.
#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    Group,
    Row,
    RowGroup,
}

/// How the bar A is drawn, and so bent.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Art {
    Pixels,
    Mesh,
    Warp,
    Shapes,
}

const ART: [Art; 4] = [Art::Pixels, Art::Mesh, Art::Warp, Art::Shapes];

/// The bar along y 100 from x 20 to 140 as `art`, inside group G, with a rig of its own (one bone
/// along it, keyed by `own`), and a rig keyed by `outer` on what `on` says: B1 along the bar, bound
/// to it when `bound`, and then B2, bound to nothing, far to the right and moved 500 down.
fn hair(art: Art, own: Keyframes, on: On, mut outer: Keyframes, bound: bool) -> Project {
    let mut p = Project::new("t", 200, 200, 24);
    let mut a = if art == Art::Shapes {
        let mut l = p.new_vector_layer("A");
        let points = vec![PathPoint::corner(20.0, 100.0), PathPoint::corner(140.0, 100.0)];
        let shape = VectorShape {
            subpaths: vec![Subpath { points, closed: false }],
            stroke: Paint::Colour(crate::colour::Rgba::new(0.0, 0.0, 0.0, 1.0)),
            stroke_width: 10.0,
            ..VectorShape::default()
        };
        l.vector = Some(VectorArt { shapes: vec![shape].into() });
        l.redraw();
        l
    } else {
        bar(&mut p, "A", 100)
    };
    if art == Art::Mesh {
        let mut fx = Effect::new(p.new_id(), crate::effects::MESH);
        if let EffectKind::Mesh(m) = &mut fx.kind {
            m.points = [(0.0, 80.0), (200.0, 80.0), (200.0, 120.0), (0.0, 120.0)].map(|(x, y)| Vec2::new(x, y)).into();
            m.triangulate();
        }
        a.effects.push(fx);
    } else if art == Art::Warp {
        a.effects.push(Effect::new(p.new_id(), crate::effects::WARP));
    }
    a.effects.push(rig_effect(&mut p, vec![stick("H1", (20.0, 100.0), (140.0, 100.0))], own));
    a.depth = 1;
    let mut bones = vec![stick("B1", (20.0, 100.0), (140.0, 100.0))];
    if bound {
        bones[0].bound_layers = vec![p.file.uuid(Kind::Object, a.id)];
        bones.push(stick("B2", (180.0, 90.0), (180.0, 110.0)));
        key(&mut outer, Y, 1, 590.0);
    }
    let rig = rig_effect(&mut p, bones, outer);
    let mut g = p.new_layer_group("G");
    let mut rows = p.new_row_group("Rows");
    let clip = &mut p.scenes[0];
    match on {
        On::Group => g.effects.push(rig),
        On::Row => clip.layers[0].effects.push(rig),
        On::RowGroup => rows.effects.push(rig),
    }
    clip.layers[0].drawings[0].layers = vec![g, a];
    clip.layers[0].drawings[0].settle_groups();
    if on == On::RowGroup {
        clip.layers[0].depth = 1;
        clip.layers.insert(0, rows);
        clip.settle_groups();
    }
    p
}

/// The row showing the hair's drawing.
fn hairs_row(p: &Project) -> &AnimationLayer {
    p.scenes[0].layers.last().unwrap()
}

/// Whether the hair as the canvas shows it covers `(x, y)`.
fn hair_at(p: &Project, cache: &EffectCache, (x, y): (u32, u32)) -> bool {
    let l = &hairs_row(p).drawings[0].layers[1];
    cache.get(l.id).unwrap_or(&l.pixels).pixel(x, y)[3] > 0
}

fn moved_by(name: &str, v: f32) -> Keyframes {
    let mut k = Keyframes::default();
    key(&mut k, name, 0, v);
    k
}

/// The hair of a character (Discord): with a rig of its own, at rest, it stood still while the
/// skeleton round it moved everything else. It goes with that skeleton, bound to its bone or not,
/// however it is drawn, and wherever the skeleton sits.
#[test]
fn a_layer_whose_own_rig_rests_goes_with_the_skeleton_round_it() {
    for on in [On::Group, On::Row, On::RowGroup] {
        for art in ART {
            for bound in [false, true] {
                let what = format!("{on:?} {art:?} bound {bound}");
                let p = hair(art, Keyframes::default(), on, moved_by(X, 60.0), bound);
                let cache = updated(&p);
                // 40 right: x 60 to 180
                assert!(hair_at(&p, &cache, (170, 100)) && hair_at(&p, &cache, (66, 100)), "{what}");
                assert!(!hair_at(&p, &cache, (45, 100)), "{what}");
                // neither moving: as drawn
                let p = hair(art, Keyframes::default(), on, Keyframes::default(), false);
                let cache = updated(&p);
                assert!(hair_at(&p, &cache, (30, 100)) && !hair_at(&p, &cache, (170, 100)), "{what}");
            }
        }
    }
}

/// Both moving: its own rig bends it first (40 right), then the skeleton round it turns the result a
/// quarter about (20, 100), so it hangs from (20, 140) down. The other way round it would hang from
/// (60, 100).
#[test]
fn a_layers_own_rig_bends_it_first_and_the_skeleton_round_it_carries_that() {
    for on in [On::Group, On::Row, On::RowGroup] {
        for art in ART {
            for bound in [false, true] {
                let what = format!("{on:?} {art:?} bound {bound}");
                let p = hair(art, moved_by(X, 60.0), on, moved_by(ROTATION, FRAC_PI_2), bound);
                let cache = updated(&p);
                assert!(hair_at(&p, &cache, (20, 150)) && hair_at(&p, &cache, (20, 195)), "{what}");
                assert!(!hair_at(&p, &cache, (20, 125)), "{what}");
                assert!(!hair_at(&p, &cache, (60, 150)) && !hair_at(&p, &cache, (100, 100)), "{what}");
            }
        }
    }
}

/// Three rigs, one inside the other: each carries what the ones inside it left.
#[test]
fn rigs_on_the_layer_its_group_and_its_row_add_up() {
    let mut p = hair(Art::Mesh, moved_by(X, 30.0), On::Group, moved_by(X, 30.0), false);
    let fx = rig_effect(&mut p, vec![stick("R1", (20.0, 100.0), (140.0, 100.0))], moved_by(Y, 150.0));
    p.scenes[0].layers[0].effects.push(fx);
    let cache = updated(&p);
    // 10 right, 10 right, 50 down: x 40 to 160, y 150
    assert!(hair_at(&p, &cache, (155, 150)) && hair_at(&p, &cache, (45, 150)));
    assert!(!hair_at(&p, &cache, (30, 150)) && !hair_at(&p, &cache, (100, 100)));
}

/// An exported frame shows the hair where the canvas does, to the pixel.
#[test]
fn an_export_bends_by_every_rig_as_the_canvas_does() {
    use crate::export::render::{Resampling, frame};
    for on in [On::Group, On::Row, On::RowGroup] {
        for own in [Keyframes::default(), moved_by(X, 60.0)] {
            // (black shapes, for the white paper under them)
            let p = hair(Art::Shapes, own, on, moved_by(ROTATION, FRAC_PI_2), true);
            let cache = updated(&p);
            let out = frame(&p.scenes[0], &p.file, 1, (200, 200), 200, 200, Resampling::Standard, 2048);
            let canvas = |x: u32, y: u32| {
                let l = &hairs_row(&p).drawings[0].layers[1];
                cache.get(l.id).unwrap_or(&l.pixels).pixel(x, y)[3]
            };
            let mut inked = 0;
            for (x, y) in (0..200).flat_map(|y| (0..200).map(move |x| (x, y))) {
                let (ink, paper) = (canvas(x, y), out[((y * 200 + x) * 4) as usize]);
                assert!(ink.abs_diff(255 - paper) <= 1, "{on:?} ({x}, {y}): {ink} on the canvas, {paper} exported");
                inked += u32::from(ink > 0);
            }
            assert!(inked > 500, "{on:?}: {inked}");
        }
    }
}

/// A text layer's pivot and turn are carried by each rig in turn too.
#[test]
fn text_goes_with_every_rig_round_it() {
    let mut p = hair(Art::Pixels, Keyframes::default(), On::Group, moved_by(X, 60.0), false);
    let mut text = p.new_text_layer("T", TextArt::default());
    text.transform.position = Vec2::new(80.0, 100.0);
    text.depth = 1;
    let fx = rig_effect(&mut p, vec![stick("R1", (20.0, 100.0), (140.0, 100.0))], moved_by(ROTATION, FRAC_PI_2));
    let clip = &mut p.scenes[0];
    clip.layers[0].effects.push(fx);
    clip.layers[0].drawings[0].layers[1] = text;
    let cache = updated(&p);
    let (row, time) = (&p.scenes[0].layers[0], crate::group_loop::RowTime::plain(1));
    let t = cache.world(row, &row.drawings[0].layers[1], &time, 0, 24, true);
    // 40 right by the group's, then a quarter about (20, 100) by the row's
    assert!(t.apply(Vec2::ZERO).distance(Vec2::new(20.0, 200.0)) < 1e-2, "{:?}", t.apply(Vec2::ZERO));
    assert!((t.rotation() - FRAC_PI_2).abs() < 1e-3);
}

/// A picture kept is made again when any of the rigs moves, and only then.
#[test]
fn a_bent_picture_is_made_again_when_any_of_its_rigs_moves() {
    let mut p = hair(Art::Pixels, moved_by(X, 30.0), On::Group, moved_by(X, 60.0), false);
    let mut cache = updated(&p);
    let made = cache.made();
    cache.update(&p.scenes[0], 1, 2048, &p.file);
    assert_eq!(cache.made(), made, "nothing moved");
    p.scenes[0].layers[0].drawings[0].layers[0].effects[0].keyframes = moved_by(X, 40.0);
    cache.update(&p.scenes[0], 1, 2048, &p.file);
    assert_eq!(cache.made(), made + 1, "the group's moved");
    assert!(hair_at(&p, &cache, (165, 100)) && !hair_at(&p, &cache, (175, 100)));
    p.scenes[0].layers[0].drawings[0].layers[1].effects[0].keyframes = moved_by(X, 20.0);
    cache.update(&p.scenes[0], 1, 2048, &p.file);
    assert_eq!(cache.made(), made + 2, "its own moved");
    assert!(hair_at(&p, &cache, (155, 100)) && !hair_at(&p, &cache, (165, 100)));
}

/// A layer slow to bend, dragged within the skeleton's reach, keeps its picture until let go, with
/// two rigs as with one.
#[test]
fn a_layer_with_two_rigs_is_held_bent_while_it_is_dragged() {
    let mut p = hair(Art::Pixels, moved_by(X, 30.0), On::Group, moved_by(ROTATION, 0.5), false);
    let mut cache = updated(&p);
    let made = cache.made();
    cache.slow_bends();
    cache.hold_bends(true);
    for x in [5.0, 9.0] {
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.layers[1].transform.position.x += x;
        d.settle_groups();
        cache.update(&p.scenes[0], 1, 2048, &p.file);
        assert_eq!(cache.made(), made, "held");
    }
    cache.hold_bends(false);
    cache.update(&p.scenes[0], 1, 2048, &p.file);
    assert_eq!(cache.made(), made + 1, "bent where it lies");
}

/// What a frame of playback costs, counted: a layer with one rig has that rig posed once and the
/// sixteen points of its picture's warp bent once each, as before several rigs added up; a rig at
/// rest beside it adds its pose alone; a second moving one its pose and sixteen points. A frame the
/// same as the last bends nothing.
#[test]
fn a_layer_with_one_rig_costs_one_pose_and_sixteen_points_a_frame() {
    let count = |p: &Project| {
        let mut cache = EffectCache::default();
        let mut frame = || {
            POSED.with(|n| n.set(0));
            SKINNED.with(|n| n.set(0));
            cache.update(&p.scenes[0], 1, 2048, &p.file);
            (POSED.with(|n| n.get()), SKINNED.with(|n| n.get()))
        };
        [frame(), frame()]
    };
    let (still, moves) = (Keyframes::default, || moved_by(X, 60.0));
    let mut one = hair(Art::Pixels, still(), On::Group, moves(), false);
    one.scenes[0].layers[0].drawings[0].layers[1].effects.clear();
    assert_eq!(count(&one), [(1, 16), (1, 0)], "one rig");
    let resting = hair(Art::Pixels, still(), On::Group, moves(), false);
    assert_eq!(count(&resting), [(2, 16), (2, 0)], "one at rest");
    let both = hair(Art::Pixels, moves(), On::Group, moves(), false);
    assert_eq!(count(&both), [(2, 32), (2, 0)], "both moving");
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
    let bend = at.bend(&p.file).unwrap();
    assert_eq!(bend.rigs().len(), 1);
    let world = clip.layers[0].world_at(&clip.layers[0].drawings[0].layers[1], &times[0].clone().unwrap(), 0, 24, true);
    let own = bend.in_space(world).unwrap();
    assert!(own.maps()[0].apply(Vec2::ZERO).distance(Vec2::new(0.0, 5.0)) < 1e-4);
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
    let bend = Bends::from(Bend::new(rig.clone(), pose.clone(), vec![true], Affine::IDENTITY).unwrap());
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
    let bend = Bends::from(Bend::new(rig.clone(), Pose::at(&rig, &k, 0), vec![true, true], Affine::IDENTITY).unwrap());
    let m = bend.mesh_points(&[Vec2::new(80.0, 100.0), Vec2::new(80.0, 300.0)]);
    assert!(m[0].distance(Vec2::new(80.0, 100.0)) < 0.05, "{:?}", m[0]);
    assert!(m[1].distance(Vec2::new(120.0, 300.0)) < 0.05, "{:?}", m[1]);
    // pulled by neither (both bound elsewhere): the points stay
    let none =
        Bends::from(Bend::new(rig.clone(), Pose::at(&rig, &k, 0), vec![false, false], Affine::IDENTITY).unwrap());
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
