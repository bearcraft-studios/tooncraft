//! Generate Mesh and the mesh's smudge, through the tool as a person uses them.

use std::time::{Duration, Instant};

use tooncraft_engine::colour::Rgba;
use tooncraft_engine::groups::Group;
use tooncraft_engine::keyframes::{FLOAT, KeyValue};
use tooncraft_engine::project::DrawingLayer;
use tooncraft_engine::vector::path::{PathPoint, Subpath};
use tooncraft_engine::vector::path_layer::PathArt;
use tooncraft_engine::vector::{Paint, VectorArt, VectorShape};

use super::*;

/// The mesh the tool works on, with its keys.
fn made(e: &Editor) -> (Mesh, Keyframes) {
    let (m, keys, _) = e.mesh_of(e.mesh_host().unwrap()).unwrap();
    (m.clone(), keys.clone())
}

/// The box round the mesh's points where they rest, on the canvas: left, top, right, bottom.
fn box_on_canvas(e: &Editor) -> [f32; 4] {
    let to = e.mesh_to_canvas(e.mesh_host().unwrap()).unwrap();
    made(e)
        .0
        .points
        .iter()
        .map(|p| to.apply(*p))
        .fold([f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY], |b, p| {
            [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
        })
}

/// The editor of [`editor`] with a mesh made by itself over its block.
fn block_meshed() -> Editor {
    let mut e = editor();
    assert!(e.add_effect(false, effects::MESH));
    assert!(e.generate_mesh());
    e
}

/// `e` on the canvas 1:1, the canvas's corner at the screen's.
fn one_to_one(e: &mut Editor) {
    e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
}

/// Every point's way from `a` to `b`.
fn ways(a: &[Vec2], b: &[Vec2]) -> Vec<Vec2> {
    a.iter().zip(b).map(|(a, b)| *b - *a).collect()
}

#[test]
fn generate_mesh_lays_a_mesh_over_the_drawing_in_one_undo_step() {
    let mut e = editor();
    assert!(e.add_effect(false, effects::MESH));
    assert_eq!(e.mesh_mode(), MeshMode::Add);
    assert!(e.press_effect_button(false, MESH_CARD, EffectControl::MeshGenerate));
    let (m, keys) = made(&e);
    // the block 100 px a side, a margin of 2 px round it
    let b = box_on_canvas(&e);
    println!("{} points, {} triangles, from {b:?}", m.points.len(), m.triangles().count());
    assert!(b[0] < 99.0 && b[0] > 96.0 && b[1] < 99.0 && b[1] > 96.0, "{b:?}");
    assert!(b[2] > 201.0 && b[2] < 204.0 && b[3] > 201.0 && b[3] < 204.0, "{b:?}");
    assert!((100..250).contains(&m.points.len()), "{}", m.points.len());
    assert!(m.draws() && keys.is_empty());
    // still in add mode (the layer shown as it is), the gizmo showing all of it
    assert_eq!((e.tool, e.mesh_mode()), (Tool::Mesh, MeshMode::Add));
    let g = e.mesh_gizmo().unwrap();
    assert_eq!((g.points.len(), g.edges.len()), (m.points.len(), m.triangles().count() * 3));
    // in effect at rest it changes nothing in the picture
    e.pick_mesh_mode(MeshMode::Transform);
    let own = e.project.scenes[0].layers[0].drawings[0].layers[0].pixels.read_rect(PAGE);
    let shown = shown_at(&mut e, 1);
    let worst = own.iter().zip(&shown).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 1, "{worst} levels from the layer itself");
    // a wider spacing: another mesh in its place, no question asked (it has no keys)
    e.pick_mesh_mode(MeshMode::Add);
    assert!(e.set_effect_number(false, MESH_CARD, EffectControl::MeshSpacing, 2.0));
    assert!(e.generate_mesh());
    let wider = made(&e).0;
    assert!(wider.points.len() * 2 < m.points.len(), "{} after {}", wider.points.len(), m.points.len());
    // each one undo step
    e.undo();
    assert_eq!(made(&e).0, m);
    e.undo();
    assert_eq!(made(&e).0, Mesh::default());
    e.redo();
    assert_eq!(made(&e).0, m);
}

#[test]
fn generate_mesh_says_why_when_there_is_nothing_to_lay_it_over() {
    // an empty layer
    let mut p = Project::new("t", 400, 300, 12);
    p.scenes[0].layers[0].drawings[0].length = 4;
    let mut e = Editor::new(p);
    assert!(e.add_effect(false, effects::MESH));
    e.take_notice();
    assert!(!e.generate_mesh());
    assert_eq!(e.take_notice().as_deref(), Some(NOTHING_DRAWN));
    assert_eq!(made(&e).0, Mesh::default());
    // a locked one
    let mut e = editor();
    assert!(e.add_effect(false, effects::MESH));
    e.project.scenes[0].layers[0].drawings[0].layers[0].locked = true;
    e.take_notice();
    assert!(!e.generate_mesh());
    assert_eq!(e.take_notice().as_deref(), Some(NOT_EDITABLE));
    // and none without a mesh selected, nor while playing
    let mut e = editor();
    assert!(!e.generate_mesh());
    let mut e = block_meshed();
    let m = made(&e).0;
    e.mt.spacing = 3.0;
    e.play_pause(0.0);
    assert!(!e.generate_mesh());
    e.play_pause(0.1);
    assert_eq!(made(&e).0, m);
}

#[test]
fn a_mesh_with_keys_or_bones_bound_to_it_is_asked_about_before_it_is_replaced() {
    let mut e = block_meshed();
    e.pick_mesh_mode(MeshMode::Transform);
    drag(&mut e, (150.0, 150.0), (165.0, 150.0));
    let before = made(&e);
    assert!(!before.1.is_empty());
    e.mt.spacing = 3.0;
    assert!(!e.generate_mesh());
    let ask = e.mesh_prompt().unwrap();
    assert_eq!((ask.title.as_str(), ask.confirm.as_str()), ("Replace Mesh?", "Replace"));
    assert!(ask.message.contains("animated"), "{}", ask.message);
    assert_eq!(made(&e), before, "nothing changed while it asks");
    // no: all as it was
    assert!(!e.answer_mesh_prompt(false));
    assert!(e.mesh_prompt().is_none());
    assert_eq!(made(&e), before);
    // yes: the mesh anew, without the keys; one undo step brings both back
    e.generate_mesh();
    assert!(e.answer_mesh_prompt(true));
    let after = made(&e);
    assert!(after.1.is_empty() && after.0.points.len() < before.0.points.len());
    e.undo();
    assert_eq!(made(&e), before);
    // an answer nobody asked for does nothing
    assert!(!e.answer_mesh_prompt(true));
    assert_eq!(made(&e), before);
    // bones bound to the mesh: asked about too, and bound to it after
    let mut e = block_meshed();
    let id = mesh_id(&e);
    let uuid = e.project.file.uuid(Kind::Object, id);
    assert!(e.add_effect(false, effects::BONES));
    let at = |e: &Editor, x: f32| screen(e, x, 150.0);
    let (a, b) = (at(&e, 100.0), at(&e, 200.0));
    assert!(e.stroke_begin(a, 1.0));
    e.stroke_to(a.lerp(b, 0.5), 1.0);
    e.stroke_to(b, 1.0);
    e.stroke_end();
    let rig = &mut e.project.scenes[0].layers[0].drawings[0].layers[0].effects[1];
    let EffectKind::Bones(bones) = &mut rig.kind else { panic!("not a rig") };
    bones.bones[0].bound_layers.push(uuid.clone());
    e.select_effect(Some(id));
    e.mt.spacing = 3.0;
    assert!(!e.generate_mesh());
    assert!(e.mesh_prompt().unwrap().message.starts_with("Bones are bound"));
    // another effect picked takes the question away
    e.mesh_back();
    e.select_effect(Some(id));
    assert!(e.mesh_prompt().is_none());
    e.generate_mesh();
    assert!(e.answer_mesh_prompt(true));
    let rig = &e.project.scenes[0].layers[0].drawings[0].layers[0].effects[1];
    assert!(matches!(&rig.kind, EffectKind::Bones(b) if b.bones[0].bound_layers == [uuid]));
}

/// A square from (100, 100) to (200, 200), filled.
fn square() -> VectorShape {
    let corners = [(100.0, 100.0), (200.0, 100.0), (200.0, 200.0), (100.0, 200.0)];
    VectorShape {
        subpaths: vec![Subpath {
            points: corners.iter().map(|&(x, y)| PathPoint::corner(x, y)).collect(),
            closed: true,
        }],
        fill: Paint::Colour(Rgba::new(0.0, 0.0, 0.0, 1.0)),
        ..VectorShape::default()
    }
}

/// An editor whose drawing holds the layers `build` makes, the first selected, on a 400 × 300
/// canvas.
fn holding(build: impl FnOnce(&mut Project) -> Vec<DrawingLayer>) -> Editor {
    let mut p = Project::new("t", 400, 300, 12);
    let layers = build(&mut p);
    let d = &mut p.scenes[0].layers[0].drawings[0];
    d.layers = layers;
    d.settle_groups();
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
    e.select_drawing_layer(0);
    e.render_frame();
    e
}

/// A pixel layer with a block from (100, 100) to (200, 200), moved by (`dx`, `dy`).
fn block(p: &mut Project, (dx, dy): (f32, f32)) -> DrawingLayer {
    let mut l = p.new_drawing_layer("Block");
    l.pixels.paste(100, 100, 100, 100, &[255; 100 * 100 * 4]);
    l.transform.position = Vec2::new(dx, dy);
    (l.transform.pivot, l.transform.auto_pivot) = (Some(Vec2::ZERO), false);
    l
}

#[test]
fn every_kind_of_layer_group_and_row_that_takes_a_mesh_gets_one_over_what_it_shows() {
    let moved = (60.0, 30.0);
    let cases: Vec<(&str, Editor, bool, (f32, f32))> = vec![
        ("a pixel layer", holding(|p| vec![block(p, (0.0, 0.0))]), false, (0.0, 0.0)),
        ("a pixel layer moved", holding(|p| vec![block(p, moved)]), false, moved),
        (
            "a vector layer",
            holding(|p| {
                let mut l = p.new_vector_layer("V");
                l.vector = Some(VectorArt { shapes: vec![square()].into() });
                l.redraw();
                vec![l]
            }),
            false,
            (0.0, 0.0),
        ),
        (
            "a path layer",
            holding(|p| vec![p.new_path_layer("P", PathArt { shape: square(), ..PathArt::default() })]),
            false,
            (0.0, 0.0),
        ),
        (
            "a symbol layer",
            holding(|p| {
                let mut row = p.new_animation_layer("R");
                row.drawings[0].layers = vec![block(p, (0.0, 0.0))];
                let clip = p.new_symbol("S", (400, 300), 12, vec![row]);
                vec![p.new_symbol_layer("S", clip, Vec2::ZERO)]
            }),
            false,
            (0.0, 0.0),
        ),
        (
            "a group",
            holding(|p| {
                let mut l = block(p, (0.0, 0.0));
                l.depth = 1;
                vec![p.new_layer_group("G"), l]
            }),
            false,
            (0.0, 0.0),
        ),
        (
            "a group moved",
            holding(|p| {
                let mut g = p.new_layer_group("G");
                g.group = Some(Group { collapsed: false, ..Group::default() });
                g.transform.position = Vec2::new(moved.0, moved.1);
                g.transform.auto_pivot = false;
                let mut l = block(p, (0.0, 0.0));
                l.depth = 1;
                vec![g, l]
            }),
            false,
            moved,
        ),
        ("a row", holding(|p| vec![block(p, moved)]), true, moved),
    ];
    for (what, mut e, row, (dx, dy)) in cases {
        assert!(e.add_effect(row, effects::MESH), "{what}: takes a mesh");
        assert_eq!(e.mesh_host().map(|h| h.row), Some(row), "{what}");
        assert!(e.generate_mesh(), "{what}: {:?}", e.take_notice());
        let b = box_on_canvas(&e);
        println!("{what}: {} points, from {b:?}", made(&e).0.points.len());
        let want = [100.0 + dx - 2.5, 100.0 + dy - 2.5, 200.0 + dx + 2.5, 200.0 + dy + 2.5];
        for (got, want) in b.iter().zip(want) {
            assert!((got - want).abs() <= 2.0, "{what}: {b:?}, not {want:?}");
        }
        // and in effect at rest the canvas shows what it showed: the block where it was
        e.pick_mesh_mode(MeshMode::Transform);
        let frame = e.frame;
        e.render_frame();
        let clip = e.clip().unwrap();
        let stack = tooncraft_engine::layered::frame_stack(clip, frame, Some(&e.effects), true);
        let alpha = |x: f32, y: f32| tooncraft_engine::layered::colour_at(&stack, [0.0; 4], x, y)[3];
        for (x, y) in [(103.5, 103.5), (196.5, 103.5), (150.5, 150.5), (103.5, 196.5), (196.5, 196.5)] {
            assert!(alpha(x + dx, y + dy) > 0.99, "{what}: nothing at {x}, {y} of the block");
        }
        for (x, y) in [(90.5, 150.5), (210.5, 150.5), (150.5, 90.5), (150.5, 210.5)] {
            assert!(alpha(x + dx, y + dy) < 0.01, "{what}: something at {x}, {y}, off the block");
        }
    }
}

/// The block's mesh under the smudge, `size` px across at `strength`, the canvas shown 1:1.
fn smudging(size: f32, strength: f32) -> Editor {
    let mut e = block_meshed();
    one_to_one(&mut e);
    e.pick_mesh_mode(MeshMode::Smudge);
    e.set_brush_size_px(size);
    e.set_brush_strength(strength);
    assert_eq!((e.brush_size_px(), e.brush_strength()), (size, strength));
    e
}

/// A stroke at `pressure` from `a` to `b` in `steps` steps.
fn stroke(e: &mut Editor, a: (f32, f32), b: (f32, f32), steps: usize, pressure: f32) {
    let (a, b) = (Vec2::new(a.0, a.1), Vec2::new(b.0, b.1));
    assert!(e.stroke_begin(a, pressure));
    for k in 1..=steps {
        e.stroke_to(a.lerp(b, k as f32 / steps as f32), pressure);
    }
    e.stroke_end();
}

/// Where the mesh's points show at the frame.
fn shown(e: &Editor) -> Vec<Vec2> {
    e.mesh_points_shown(e.mesh_host().unwrap()).unwrap()
}

#[test]
fn a_smudge_pushes_the_points_under_it_by_how_near_they_are_and_keys_them_in_one_step() {
    let mut e = smudging(60.0, 1.0);
    assert!(!e.keyframe_mode);
    let rest = made(&e).0;
    stroke(&mut e, (150.0, 150.0), (170.0, 150.0), 8, 1.0);
    let (m, keys) = made(&e);
    assert_eq!(m, rest, "where they rest stays");
    let by = ways(&rest.points, &shown(&e));
    let near = |i: usize| rest.points[i].distance(Vec2::new(150.0, 150.0));
    let nearest = (0..by.len()).min_by(|a, b| near(*a).total_cmp(&near(*b))).unwrap();
    let (moved, far): (Vec<usize>, Vec<usize>) = (0..by.len()).partition(|&i| by[i].length() > 0.0);
    println!("{} points pushed, the nearest the middle by {:.1} px, {} left", moved.len(), by[nearest].x, far.len());
    // the middle's goes about four fifths of the way; those out of its way stay, and have no keys
    assert!((14.0..18.5).contains(&by[nearest].x) && by[nearest].y.abs() < 0.01, "{:?}", by[nearest]);
    assert!(moved.len() > 8 && far.len() > moved.len());
    assert_eq!(keys.channels.len(), moved.len() * 2);
    for &i in &far {
        assert!(keys.channel(&mesh::channel(true, i)).is_none(), "point {i}");
        // its way, from (150, 150) to (170, 150) (less its last step, which begins before its end)
        let way = Vec2::new(rest.points[i].x.clamp(150.0, 167.0), 150.0);
        assert!(rest.points[i].distance(way) > 29.5, "point {i} at {:?} was under the brush", rest.points[i]);
    }
    // less the farther to the side they are
    let mut beside: Vec<(f32, f32)> = moved
        .iter()
        .filter(|i| (rest.points[**i].x - 160.0).abs() < 4.5)
        .map(|&i| ((rest.points[i].y - 150.0).abs(), by[i].x))
        .collect();
    beside.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(beside.len() >= 3 && beside.first().unwrap().1 > 3.0 * beside.last().unwrap().1, "{beside:?}");
    // one undo step, and its redo
    let after = made(&e);
    e.undo();
    assert_eq!(made(&e), (rest.clone(), Keyframes::default()));
    e.redo();
    assert_eq!(made(&e), after);
    // a tap pushes nothing and is no step
    e.undo();
    stroke(&mut e, (150.0, 150.0), (150.0, 150.0), 1, 1.0);
    assert_eq!(made(&e).1, Keyframes::default());
    assert!(e.can_redo());
}

#[test]
fn the_pens_pressure_and_the_strength_slider_push_less() {
    let most = |strength: f32, pressure: f32| {
        let mut e = smudging(80.0, strength);
        let rest = made(&e).0.points;
        stroke(&mut e, (150.0, 150.0), (170.0, 150.0), 8, pressure);
        ways(&rest, &shown(&e)).iter().map(|w| w.length()).fold(0.0, f32::max)
    };
    let (whole, half, light) = (most(1.0, 1.0), most(1.0, 0.5), most(1.0, 0.15));
    println!("20 px of brush: {whole:.1} px at full pressure, {half:.1} at half, {light:.1} at 0.15");
    assert!(whole > 14.0 && (half / whole - 0.48).abs() < 0.08 && light < 0.2 * whole, "{whole} {half} {light}");
    assert!((most(0.5, 1.0) - half).abs() < 0.2);
}

#[test]
fn a_smudge_on_a_later_frame_keys_it_there_and_holds_the_first() {
    let mut e = smudging(60.0, 1.0);
    e.project.scenes[0].layers[0].drawings[0].length = 12;
    e.go_to_frame(7);
    let id = mesh_id(&e);
    e.select_effect(Some(id));
    e.pick_mesh_mode(MeshMode::Smudge);
    one_to_one(&mut e);
    let rest = made(&e).0.points;
    stroke(&mut e, (150.0, 150.0), (150.0, 165.0), 5, 1.0);
    let (m, keys) = made(&e);
    assert!(!keys.channels.is_empty());
    for c in &keys.channels {
        let frames: Vec<i64> = c.keys.iter().map(|k| k.frame).collect();
        assert_eq!(frames, [0, 6], "{}", c.id);
    }
    // at rest on the first frame, half way on the fourth
    assert_eq!(m.shown(&keys, 0), rest);
    let (half, whole) = (ways(&rest, &m.shown(&keys, 3)), ways(&rest, &m.shown(&keys, 6)));
    for (h, w) in half.iter().zip(&whole) {
        assert!((*w * 0.5 - *h).length() < 0.01, "{h:?} of {w:?}");
    }
    // a second stroke goes on from where they show
    stroke(&mut e, (150.0, 165.0), (150.0, 175.0), 5, 1.0);
    let further = ways(&rest, &shown(&e)).iter().map(|w| w.y).fold(0.0, f32::max);
    assert!(further > 16.0 && further <= 22.0, "{further}");
    assert!(made(&e).1.channels.iter().all(|c| c.keys.len() == 2));
}

#[test]
fn with_effects_hidden_a_smudge_moves_where_the_points_rest_and_keeps_the_hole() {
    // a ring: the hole in its mesh stays one however its points are pushed
    let mut p = Project::new("t", 400, 300, 12);
    let px: Vec<u8> = (0..400u32 * 300)
        .flat_map(|k| {
            let d = ((k % 400) as f32 - 199.5).hypot((k / 400) as f32 - 149.5);
            if (45.0..110.0).contains(&d) { [255; 4] } else { [0; 4] }
        })
        .collect();
    p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(0, 0, 400, 300, &px);
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 500.0, height: 400.0, density: 1.0, insets: [0.0; 4] });
    assert!(e.add_effect(false, effects::MESH));
    assert!(e.generate_mesh());
    one_to_one(&mut e);
    e.pick_mesh_mode(MeshMode::Smudge);
    e.set_effects_enabled(false);
    e.set_brush_size_px(90.0);
    let before = made(&e).0;
    stroke(&mut e, (200.0, 60.0), (170.0, 110.0), 10, 1.0);
    stroke(&mut e, (110.0, 150.0), (150.0, 160.0), 10, 1.0);
    let (after, keys) = made(&e);
    assert!(keys.is_empty() && after.points != before.points);
    assert_eq!(after.points.len(), before.points.len());
    // the triangles as they lay, moved with their points: none laid over the hole or lost
    let area = |m: &Mesh, t: [usize; 3]| {
        let [a, b, c] = t.map(|i| m.points[i]);
        ((b - a).cross(c - a) / 2.0).abs()
    };
    let moved = Mesh { points: after.points.clone(), ..before.clone() };
    let (want, got): (f32, f32) =
        (moved.triangles().map(|t| area(&moved, t)).sum(), after.triangles().map(|t| area(&after, t)).sum());
    let mut plain = after.clone();
    plain.deleted.clone_from(&before.deleted);
    plain.triangulate();
    let filled: f32 = plain.triangles().map(|t| area(&plain, t)).sum();
    println!("{want:.0} px² of mesh before it is laid again, {got:.0} after; laid plainly {filled:.0}");
    assert!((got - want).abs() < want * 0.02, "{got} of {want}");
    e.undo();
    e.undo();
    assert_eq!(made(&e).0, before);
}

/// A bone along the block turned by 1.2 radians: the smudge carries the points it is over the way it
/// goes on the canvas, not the way the bone turned them.
#[test]
fn points_a_bone_bends_go_the_way_the_brush_goes() {
    let mut e = block_meshed();
    let id = mesh_id(&e);
    assert!(e.add_effect(false, effects::BONES));
    let (a, b) = (screen(&e, 100.0, 150.0), screen(&e, 200.0, 150.0));
    assert!(e.stroke_begin(a, 1.0));
    e.stroke_to(a.lerp(b, 0.5), 1.0);
    e.stroke_to(b, 1.0);
    e.stroke_end();
    {
        let fx = &mut e.project.scenes[0].layers[0].drawings[0].layers[0].effects[1];
        let ch = fx.keyframes.channel_mut("brot,0", FLOAT).unwrap();
        ch.set(0, KeyValue::Float(1.2), &tooncraft_engine::easing::Easing::default());
    }
    e.select_effect(Some(id));
    e.pick_mesh_mode(MeshMode::Smudge);
    one_to_one(&mut e);
    e.set_brush_size_px(60.0);
    let before = shown(&e);
    let bent = ways(&made(&e).0.points, &before).iter().map(|w| w.length()).fold(0.0, f32::max);
    assert!(bent > 40.0, "the bone bends it: {bent}");
    // from the point nearest the mesh's middle as it shows
    let middle = before.iter().fold(Vec2::ZERO, |s, p| s + *p) * (1.0 / before.len() as f32);
    let at = *before.iter().min_by(|a, b| a.distance(middle).total_cmp(&b.distance(middle))).unwrap();
    stroke(&mut e, (at.x, at.y), (at.x + 24.0, at.y), 8, 1.0);
    let by = ways(&before, &shown(&e));
    let most = by.iter().copied().max_by(|a, b| a.length().total_cmp(&b.length())).unwrap();
    let stray = by.iter().map(|w| w.y.abs()).fold(0.0, f32::max);
    println!("24 px right over points a bone turned 1.2 rad: {:.2} px right, {stray:.3} px off the way", most.x);
    // (as a point no bone bends goes: 18.8 px from the brush's very middle)
    assert!((most.x - 18.8).abs() < 2.0 && stray < 0.1, "{most:?} {stray}");
    assert!(!made(&e).1.is_empty());
}

#[test]
fn a_second_finger_takes_the_smudge_back_and_a_still_one_takes_up_no_pipette() {
    use crate::touch::{Phase, PointerEvent, PointerKind, Touches};
    let mut e = smudging(60.0, 1.0);
    let before = made(&e);
    let mut t = Touches::default();
    let ev = |id, phase, x: f32, time| PointerEvent {
        id,
        phase,
        kind: PointerKind::Touch,
        x,
        y: 150.0,
        pressure: 1.0,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time,
    };
    // held still for two seconds: still the smudge
    t.handle(&mut e, ev(1, Phase::Down, 150.0, 0.0));
    assert!(e.mesh_smudging() && e.stroking());
    for k in 1..=20 {
        assert!(!t.tick(&mut e, 0.1 * f64::from(k)), "{k}");
    }
    assert_eq!(e.tool, Tool::Mesh);
    t.handle(&mut e, ev(1, Phase::Up, 150.0, 2.0));
    assert_eq!(made(&e), before);
    // a push, and a second finger down at once: a gesture's, the push taken back
    t.handle(&mut e, ev(1, Phase::Down, 150.0, 4.0));
    t.handle(&mut e, ev(1, Phase::Move, 165.0, 4.1));
    assert_ne!(made(&e), before);
    t.handle(&mut e, ev(2, Phase::Down, 250.0, 4.15));
    assert!(!e.mesh_smudging());
    assert_eq!(made(&e), before);
    t.handle(&mut e, ev(2, Phase::Up, 250.0, 4.2));
    t.handle(&mut e, ev(1, Phase::Up, 165.0, 4.2));
    assert_eq!(made(&e), before);
}

#[test]
fn the_smudge_has_sliders_of_its_own_kept_between_runs() {
    let mut e = editor();
    assert!(e.add_effect(false, effects::MESH));
    // (the sliders are the brush's until it smudges)
    let brush = (e.brush_size(), e.brush_strength());
    e.pick_mesh_mode(MeshMode::Smudge);
    assert_eq!((e.brush_size_px(), e.brush_strength()), (200.0, 1.0));
    e.set_brush_size_px(350.0);
    e.set_brush_strength(0.4);
    e.set_brush_size_px(350.4);
    assert_eq!(e.brush_size_px(), 350.0);
    e.set_effect_number(false, MESH_CARD, EffectControl::MeshSpacing, 1.5);
    let kept = e.editor_prefs();
    e.pick_mesh_mode(MeshMode::Transform);
    assert_eq!((e.brush_size(), e.brush_strength()), brush);
    // another run
    let mut again = editor();
    again.set_editor_prefs(&kept);
    assert!(again.add_effect(false, effects::MESH));
    again.pick_mesh_mode(MeshMode::Smudge);
    assert_eq!((again.brush_size_px(), again.brush_strength(), again.mt.spacing), (350.0, 0.4, 1.5));
    // past its ends the ends
    again.set_brush_size_px(1e9);
    assert_eq!(again.brush_size_px(), 1000.0);
    again.set_brush_size_px(0.0);
    assert_eq!(again.brush_size_px(), 10.0);
}

/// A mesh of about the most points one made by itself has, every point keyed on two frames: each
/// move of the smudge, the overlay and the timeline's rows take their time within bounds a phone
/// keeps up with.
#[test]
fn a_smudge_over_the_largest_mesh_keeps_up_with_the_pen() {
    let mut p = Project::new("t", 1920, 1080, 12);
    p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(300, 60, 960, 960, &vec![255u8; 960 * 960 * 4]);
    p.scenes[0].layers[0].drawings[0].length = 12;
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 1920.0, height: 1080.0, density: 1.0, insets: [0.0; 4] });
    assert!(e.add_effect(false, effects::MESH));
    e.mt.spacing = generate::LEAST_SHARE;
    assert!(e.generate_mesh());
    let points = made(&e).0.points.len();
    assert!((600..=generate::MOST_MADE).contains(&points), "{points}");
    e.set_keyframe_mode(true);
    e.pick_mesh_mode(MeshMode::Smudge);
    one_to_one(&mut e);
    e.set_brush_size_px(1000.0);
    e.go_to_frame(6);
    let id = mesh_id(&e);
    e.select_effect(Some(id));
    e.pick_mesh_mode(MeshMode::Smudge);
    one_to_one(&mut e);
    // all of it pushed, so every point has its keys
    stroke(&mut e, (500.0, 300.0), (900.0, 800.0), 30, 1.0);
    stroke(&mut e, (900.0, 300.0), (600.0, 800.0), 30, 1.0);
    let keyed = made(&e).1.channels.len() / 2;
    assert!(keyed * 10 >= points * 9, "{keyed} of {points} keyed");
    // the best of several of each, as the machine may be busy
    let best = |n: usize, f: &mut dyn FnMut(usize)| {
        (0..n).fold(Duration::MAX, |best, k| {
            let t = Instant::now();
            f(k);
            best.min(t.elapsed())
        })
    };
    assert!(e.stroke_begin(Vec2::new(700.0, 500.0), 1.0));
    let to = best(60, &mut |k| e.stroke_to(Vec2::new(700.0 + 4.0 * (k + 1) as f32, 500.0), 1.0));
    e.stroke_end();
    let gizmo = best(10, &mut |_| assert!(e.mesh_gizmo().is_some()));
    let rows = best(10, &mut |_| assert!(!e.key_rows().is_empty()));
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!(
        "{points} points ({keyed} keyed): a move {:.2} ms, the overlay {:.2} ms, the timeline's rows {:.2} ms",
        ms(to),
        ms(gizmo),
        ms(rows)
    );
    let slow = if cfg!(debug_assertions) { 4.0 } else { 1.0 };
    assert!(ms(to) < 2.0 * slow, "a move: {to:?}");
    assert!(ms(gizmo) < 1.5 * slow, "the overlay: {gizmo:?}");
    assert!(ms(rows) < 1.5 * slow, "the rows: {rows:?}");
}
