//! The eraser with a Vector Stroke brush trims (testers asked for it for weeks, with a video): a
//! swipe over the tails lines leave past where they cross takes them up to the crossing, on vector
//! layers and path layers, one undo step a swipe. The eraser's other brushes cut by their width as
//! before.

use tooncraft_engine::brush::BrushMode;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::{DrawingLayer, Project};
use tooncraft_engine::raster::Raster;
use tooncraft_engine::transform::Transform;
use tooncraft_engine::vector::VectorArt;
use tooncraft_engine::vector::path::Subpath;

use crate::editor::{Editor, Tool, Viewport};

fn v(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

/// The tool in hand takes the library's brush `name`, as a tap on it there does.
fn pick(e: &mut Editor, name: &str) {
    let place = e.library().collections.iter().enumerate().find_map(|(c, set)| {
        let b = set.brushes.iter().position(|b| b.name == name)?;
        Some((c, b))
    });
    let (c, b) = place.expect("a stock brush");
    e.show_collection(c);
    e.pick_brush(b);
}

/// A `w` × `h` canvas with a vector layer, shown 1:1, the brush tool holding the stock line brush
/// `px` wide and the eraser the same one.
fn editor(w: u32, h: u32, px: f32) -> Editor {
    let mut p = Project::new("t", w, h, 24);
    let layer = p.new_vector_layer("Vector");
    p.scenes[0].layers[0].drawings[0].layers = vec![layer];
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: w as f32, height: h as f32, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
    e.tap_tool(Tool::Eraser);
    pick(&mut e, "Round Line");
    e.tap_tool(Tool::Brush);
    pick(&mut e, "Round Line");
    e.set_brush_size_px(px);
    e.set_colour(Rgba::from_rgb_hex(0x202020));
    e
}

/// A pen stroke through `pts` (samples 1/120 s apart), whether it was laid.
fn stroke(e: &mut Editor, pts: &[Vec2]) -> bool {
    e.set_pen_time(0.0);
    if !e.stroke_begin(pts[0], 1.0) {
        return false;
    }
    for (k, p) in pts.iter().enumerate().skip(1) {
        e.set_pen_time(k as f64 / 120.0);
        e.stroke_to(*p, 1.0);
    }
    e.stroke_end();
    true
}

/// Points a few pixels apart from `a` to `b`, bent towards `c`.
fn bend(a: Vec2, c: Vec2, b: Vec2) -> Vec<Vec2> {
    let n = ((a.distance(c) + c.distance(b)) / 5.0).ceil() as usize;
    (0..=n).map(|i| i as f32 / n as f32).map(|t| a.lerp(c, t).lerp(c.lerp(b, t), t)).collect()
}

fn swipe(a: Vec2, b: Vec2) -> Vec<Vec2> {
    bend(a, a.lerp(b, 0.5), b)
}

fn art(e: &Editor) -> VectorArt {
    e.current_drawing().and_then(|d| d.layers.iter().find_map(|l| l.vector.clone())).unwrap_or_default()
}

fn ends(s: &Subpath) -> (Vec2, Vec2) {
    (s.points[0].at, s.points[s.points.len() - 1].at)
}

/// Where two runs cross, from their pieces made straight very finely.
fn crossing(a: &Subpath, b: &Subpath) -> Vec2 {
    for p in a.flatten(0.002).windows(2) {
        for q in b.flatten(0.002).windows(2) {
            let (d, e, w) = (p[1] - p[0], q[1] - q[0], q[0] - p[0]);
            let det = d.cross(e);
            let (s, t) = (w.cross(e) / det, w.cross(d) / det);
            if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
                return p[0].lerp(p[1], s);
            }
        }
    }
    panic!("they don't cross");
}

/// The pixels of two pictures that differ by more than a step of 255 allows for rounding.
fn differ(a: &Raster, b: &Raster) -> usize {
    let area = a.reach().union(b.reach());
    let (pa, pb) = (a.read_rect_any(area), b.read_rect_any(area));
    pa.iter().zip(&pb).filter(|(p, q)| p.abs_diff(**q) > 1).count()
}

/// The vector layer's picture is its shapes drawn afresh.
fn shows_what_it_holds(e: &Editor) {
    let l = e.current_drawing().and_then(|d| d.layers.iter().find(|l| l.vector.is_some())).expect("a vector layer");
    let mut fresh = l.clone();
    fresh.redraw();
    assert_eq!(differ(&l.pixels, &fresh.pixels), 0);
}

/// The two lines of a heart's bottom, a tail each past where they cross.
fn heart(e: &mut Editor) {
    assert!(stroke(e, &bend(v(300.0, 350.0), v(330.0, 620.0), v(560.0, 800.0))));
    assert!(stroke(e, &bend(v(700.0, 350.0), v(670.0, 620.0), v(440.0, 800.0))));
}

#[test]
fn the_eraser_with_a_line_brush_trims_tails_one_undo_step_a_swipe() {
    let mut e = editor(1000, 900, 6.0);
    heart(&mut e);
    let drawn = art(&e);
    assert_eq!(drawn.shapes.len(), 2);
    let at = crossing(&drawn.shapes[0].subpaths[0], &drawn.shapes[1].subpaths[0]);
    e.tap_tool(Tool::Eraser);
    assert_eq!(e.brush().mode, BrushMode::VectorStroke);
    // while the pen is down the layer stays as it is, and the swipe's way shows over it
    let before = e.current_drawing().unwrap().layers[0].pixels.clone();
    let way = swipe(v(460.0, 750.0), v(462.0, 830.0));
    assert!(e.stroke_begin(way[0], 1.0));
    for p in &way[1..] {
        e.stroke_to(*p, 1.0);
        assert_eq!(differ(&e.current_drawing().unwrap().layers[0].pixels, &before), 0);
    }
    let line = e.trim_line().expect("its way");
    assert!(line.len() > 10 && line[0].distance(way[0]) < 1.0);
    assert!(line.iter().all(|p| (459.0..463.0).contains(&p.x) && (749.0..831.0).contains(&p.y)));
    assert_eq!((super::TRIM_LINE_COLOUR, super::TRIM_LINE_WIDTH), (0x00BAFF, 1.5));
    e.stroke_end();
    assert!(e.trim_line().is_none());
    // the second line's tail is gone, the first is as it was
    let once = art(&e);
    assert_eq!(once.shapes[0], drawn.shapes[0]);
    let (start, end) = ends(&once.shapes[1].subpaths[0]);
    assert_eq!(start, ends(&drawn.shapes[1].subpaths[0]).0);
    assert!(end.distance(at) < 0.01, "{end:?} for {at:?}");
    shows_what_it_holds(&e);
    // the other's: a clean corner
    assert!(stroke(&mut e, &swipe(v(540.0, 750.0), v(538.0, 830.0))));
    let twice = art(&e);
    let corner = ends(&twice.shapes[0].subpaths[0]).1;
    assert!(corner.distance(at) < 0.01 && corner.distance(end) < 0.01, "{corner:?}, {end:?} for {at:?}");
    shows_what_it_holds(&e);
    let shown = |e: &Editor, x: u32, y: u32| e.current_drawing().unwrap().layers[0].pixels.pixel(x, y)[3];
    assert_eq!(shown(&e, 530, 778) + shown(&e, 470, 778), 0);
    assert!(shown(&e, at.x as u32, at.y as u32 - 2) > 200);
    // a swipe that crosses nothing makes no step: the next undo takes the last trim back
    assert!(stroke(&mut e, &swipe(v(440.0, 775.0), v(560.0, 775.0))));
    assert_eq!(art(&e), twice);
    e.take_notice();
    assert!(e.undo());
    assert_eq!(e.take_notice().as_deref(), Some("Undone: Vector Erasing"));
    assert_eq!(art(&e), once);
    assert!(e.undo());
    assert_eq!(art(&e), drawn);
    assert!(e.redo() && e.redo());
    assert_eq!(art(&e), twice);
    shows_what_it_holds(&e);
}

#[test]
fn a_swipe_called_off_takes_nothing() {
    let mut e = editor(1000, 900, 6.0);
    heart(&mut e);
    let drawn = art(&e);
    e.tap_tool(Tool::Eraser);
    let way = swipe(v(430.0, 775.0), v(570.0, 775.0));
    assert!(e.stroke_begin(way[0], 1.0));
    for p in &way[1..] {
        e.stroke_to(*p, 1.0);
    }
    assert!(e.trim_line().is_some());
    e.cancel_stroke();
    assert!(e.trim_line().is_none());
    assert_eq!(art(&e), drawn);
}

#[test]
fn the_erasers_other_brushes_cut_by_their_width_as_before() {
    for name in ["Round Shape", "Steady Ink"] {
        let mut e = editor(1000, 900, 6.0);
        heart(&mut e);
        let drawn = art(&e);
        e.tap_tool(Tool::Eraser);
        pick(&mut e, name);
        assert_ne!(e.brush().mode, BrushMode::VectorStroke);
        e.set_brush_size_px(20.0);
        let way = swipe(v(460.0, 750.0), v(462.0, 830.0));
        assert!(e.stroke_begin(way[0], 1.0));
        for p in &way[1..] {
            e.stroke_to(*p, 1.0);
        }
        assert!(e.trim_line().is_none());
        e.stroke_end();
        // a gap the brush's width, the tail's end left past it
        let cut = art(&e);
        assert_eq!(cut.shapes[0], drawn.shapes[0], "{name}");
        assert_eq!(cut.shapes[1].subpaths.len(), 2, "{name}");
        let tip = ends(&drawn.shapes[1].subpaths[0]).1;
        let runs = cut.shapes[1].subpaths.iter().map(ends);
        let nearest = runs.map(|(a, b)| a.distance(tip).min(b.distance(tip))).fold(f32::MAX, f32::min);
        assert!(nearest < 0.1, "{name}: the tail's end is {nearest} off");
    }
}

#[test]
fn on_a_pixel_layer_the_line_brush_erases_pixels() {
    let mut e = Editor::new(Project::new("t", 400, 300, 24));
    e.set_viewport(Viewport { width: 400.0, height: 300.0, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
    e.tap_tool(Tool::Brush);
    e.set_brush_size_px(40.0);
    e.set_colour(Rgba::BLACK);
    assert!(stroke(&mut e, &swipe(v(50.0, 150.0), v(350.0, 150.0))));
    e.tap_tool(Tool::Eraser);
    pick(&mut e, "Round Line");
    e.set_brush_size_px(20.0);
    let way = swipe(v(200.0, 100.0), v(200.0, 200.0));
    assert!(e.stroke_begin(way[0], 1.0));
    for p in &way[1..] {
        e.stroke_to(*p, 1.0);
    }
    assert!(e.trim_line().is_none());
    e.stroke_end();
    let px = &e.current_drawing().unwrap().layers[0].pixels;
    assert_eq!(px.pixel(200, 150)[3], 0);
    assert!(px.pixel(150, 150)[3] > 0 && px.pixel(250, 150)[3] > 0);
}

/// On a layer moved, turned and scaled, what is swiped on the screen is what goes, and the screen's
/// view (here half size, on a dense screen) changes nothing of it.
#[test]
fn a_layer_moved_turned_and_scaled_is_trimmed_where_it_shows() {
    let mut e = editor(1000, 900, 6.0);
    heart(&mut e);
    let drawn = art(&e);
    let at = crossing(&drawn.shapes[0].subpaths[0], &drawn.shapes[1].subpaths[0]);
    let moved = Transform {
        position: v(420.0, 500.0),
        pivot: Some(v(500.0, 575.0)),
        rotation: 0.7,
        scale: v(0.6, 0.6),
        auto_pivot: false,
    };
    e.current_drawing_mut().unwrap().layers[0].transform = moved;
    let view = Affine::scale(0.5).then(Affine::translate(v(40.0, 25.0)));
    e.set_viewport(Viewport { width: 1000.0, height: 900.0, density: 2.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(view);
    let world = e.drawing_layer_world(0).unwrap();
    let on_screen = |p: Vec2| view.apply(world.apply(p));
    e.tap_tool(Tool::Eraser);
    let way = swipe(on_screen(v(430.0, 775.0)), on_screen(v(570.0, 775.0)));
    assert!(e.stroke_begin(way[0], 1.0));
    for p in &way[1..] {
        e.stroke_to(*p, 1.0);
    }
    // (its way in interface units, two pixels each)
    let line = e.trim_line().unwrap();
    assert!(line[0].distance(way[0] * 0.5) < 0.5, "{:?} for {:?}", line[0], way[0] * 0.5);
    e.stroke_end();
    for (s, was) in art(&e).shapes.iter().zip(&drawn.shapes) {
        assert_eq!(ends(&s.subpaths[0]).0, ends(&was.subpaths[0]).0);
        let end = ends(&s.subpaths[0]).1;
        assert!(end.distance(at) < 0.01, "{end:?} for {at:?}");
    }
}

/// An editor in the Vector Group workflow, each line drawn a path layer: the wall down the middle,
/// then three level lines across it (Shape 1 to Shape 4).
fn group() -> Editor {
    let mut e = editor(1000, 600, 6.0);
    let mut p = Project::new("t", 1000, 600, 24);
    std::mem::swap(&mut p, &mut e.project);
    e.set_vector_groups(true);
    e.tap_tool(Tool::Brush);
    assert!(stroke(&mut e, &swipe(v(500.0, 50.0), v(500.0, 550.0))));
    for y in [150.0, 300.0, 450.0] {
        assert!(stroke(&mut e, &swipe(v(200.0, y), v(800.0, y))));
    }
    e.tap_tool(Tool::Eraser);
    e
}

fn named(e: &Editor, name: &str) -> Option<DrawingLayer> {
    e.current_drawing().unwrap().layers.iter().find(|l| l.name == name).cloned()
}

fn number(e: &Editor, name: &str) -> usize {
    e.current_drawing().unwrap().layers.iter().position(|l| l.name == name).unwrap()
}

/// The ends of path layer `name`'s one run (its left one first), in its own space.
fn path_ends(e: &Editor, name: &str) -> (Vec2, Vec2) {
    let l = named(e, name).expect("a layer");
    let runs = &l.path.as_ref().unwrap().shape.subpaths;
    assert_eq!(runs.len(), 1, "{name}");
    let (a, b) = ends(&runs[0]);
    if a.x <= b.x { (a, b) } else { (b, a) }
}

#[test]
fn a_vector_groups_paths_are_trimmed_back_to_each_other() {
    let names = |e: &Editor| -> Vec<String> {
        e.current_drawing().unwrap().layers.iter().filter(|l| l.is_path()).map(|l| l.name.clone()).collect()
    };
    // with the group chosen, all its lines at once; each stays a layer
    let mut e = group();
    let all = names(&e);
    assert_eq!(all.len(), 4, "{all:?}");
    let g = e.current_drawing().unwrap().layers.iter().position(|l| l.is_group()).unwrap();
    e.select_drawing_layer(g);
    assert!(stroke(&mut e, &swipe(v(700.0, 100.0), v(700.0, 500.0))));
    assert_eq!(names(&e), all);
    for name in ["Shape 2", "Shape 3", "Shape 4"] {
        let (l, r) = path_ends(&e, name);
        assert!((r.x - 500.0).abs() < 0.2 && (l.x - 200.0).abs() < 1.0, "{name}: {l:?} {r:?}");
        let layer = named(&e, name).unwrap();
        assert!(layer.pixels.pixel(350, r.y as u32)[3] > 0);
        assert_eq!(layer.pixels.pixel(650, r.y as u32)[3], 0);
    }
    assert_eq!(path_ends(&e, "Shape 1").0.x.round(), 500.0);
    assert!(e.undo());
    assert!((path_ends(&e, "Shape 3").1.x - 800.0).abs() < 1.0);
    // a line of it chosen trims across the group all the same; a hidden or locked layer neither
    // goes nor closes anything off
    let mut e = group();
    e.select_drawing_layer(number(&e, "Shape 2"));
    let (hidden, locked) = (number(&e, "Shape 3"), number(&e, "Shape 4"));
    assert!(e.set_drawing_layer_visible(hidden, false) && e.set_drawing_layer_locked(locked, true));
    assert!(stroke(&mut e, &swipe(v(700.0, 100.0), v(700.0, 500.0))));
    assert!((path_ends(&e, "Shape 2").1.x - 500.0).abs() < 0.2);
    for name in ["Shape 3", "Shape 4"] {
        assert!((path_ends(&e, name).1.x - 800.0).abs() < 1.0, "{name}");
    }
    // the wall between the lines left: from the first to its own end, the others not there
    assert!(stroke(&mut e, &swipe(v(450.0, 375.0), v(550.0, 375.0))));
    let wall = named(&e, "Shape 1").unwrap().path.unwrap().shape.subpaths;
    let low = wall.iter().flat_map(|s| s.points.iter().map(|p| p.at.y)).fold(f32::MIN, f32::max);
    assert!((low - 150.0).abs() < 0.2, "{low}");
    // with the wall hidden a line meets nothing: it goes, and its layer with it
    let mut e = group();
    let wall = number(&e, "Shape 1");
    e.select_drawing_layer(number(&e, "Shape 2"));
    assert!(e.set_drawing_layer_visible(wall, false));
    assert!(stroke(&mut e, &swipe(v(700.0, 250.0), v(700.0, 350.0))));
    assert!(named(&e, "Shape 3").is_none() && named(&e, "Shape 2").is_some());
}

#[test]
fn only_the_selected_paths_are_trimmed_where_settings_say_so_and_a_moved_one_where_it_shows() {
    let mut e = group();
    e.set_only_erase_paths(true);
    let (wall, line) = (number(&e, "Shape 1"), number(&e, "Shape 3"));
    e.select_drawing_layer(line);
    e.secondary_layers = vec![e.current_drawing().unwrap().layers[wall].id];
    assert!(stroke(&mut e, &swipe(v(700.0, 100.0), v(700.0, 500.0))));
    assert!((path_ends(&e, "Shape 3").1.x - 500.0).abs() < 0.2);
    for name in ["Shape 2", "Shape 4"] {
        assert!((path_ends(&e, name).1.x - 800.0).abs() < 1.0, "{name}");
    }
    // the wall moved a hundred to the right: the lines end there, the wall itself is cut where the
    // swipe goes over it
    let mut e = group();
    let wall = number(&e, "Shape 1");
    if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(wall)) {
        l.transform = Transform { position: l.transform.position + v(100.0, 0.0), ..l.transform };
    }
    e.select_drawing_layer(number(&e, "Shape 2"));
    assert!(stroke(&mut e, &swipe(v(700.0, 100.0), v(700.0, 200.0))));
    assert!((path_ends(&e, "Shape 2").1.x - 600.0).abs() < 0.2, "{:?}", path_ends(&e, "Shape 2"));
    assert!(stroke(&mut e, &swipe(v(560.0, 80.0), v(640.0, 80.0))));
    let shape = named(&e, "Shape 1").unwrap().path.unwrap().shape;
    let high = shape.subpaths.iter().flat_map(|s| s.points.iter().map(|p| p.at.y)).fold(f32::MAX, f32::min);
    assert!((high - 150.0).abs() < 0.2, "{high}");
}

/// The end of a swipe on a layer of 500 strokes: the trim and the layer's picture drawn again
/// where it changed. Over a few tails it is quick, across all of them it takes no more than half as
/// long again as the eraser's cut there.
#[test]
fn a_swipe_on_a_layer_of_five_hundred_strokes_ends_as_quickly_as_a_cut() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = move || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 40) as f32) / (1u64 << 24) as f32
    };
    let mut e = editor(1920, 1080, 5.0);
    let mut shapes = Vec::new();
    for _ in 0..500 {
        let a = v(rnd() * 1920.0, rnd() * 1080.0);
        let to = |r: f32, s: f32| a + v(r - 0.5, s - 0.5) * 500.0;
        let (c, b) = (to(rnd(), rnd()), to(rnd(), rnd()));
        let mut s = tooncraft_engine::vector::VectorShape::stroked(
            &[],
            Rgba::BLACK,
            5.0,
            tooncraft_engine::brush::LineCap::Round,
            tooncraft_engine::brush::LineJoin::Round,
        );
        let points = tooncraft_engine::vector::tools::fit_line(&bend(a, c, b), 1.02);
        s.subpaths = vec![Subpath { points, closed: false }];
        shapes.push(s);
    }
    if let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(0)) {
        l.vector = Some(VectorArt { shapes: shapes.into() });
        l.redraw();
    }
    let drawn = art(&e);
    let ended = |e: &mut Editor, way: &[Vec2]| -> (f64, usize) {
        let mut best = f64::MAX;
        let mut changed = 0;
        for _ in 0..4 {
            assert!(e.stroke_begin(way[0], 1.0));
            for p in &way[1..] {
                e.stroke_to(*p, 1.0);
            }
            let started = std::time::Instant::now();
            e.stroke_end();
            best = best.min(started.elapsed().as_secs_f64() * 1e3);
            let now = art(e);
            changed = drawn.shapes.iter().filter(|s| !now.shapes.contains(s)).count();
            assert!(changed > 0 && e.undo());
        }
        (best, changed)
    };
    let few = swipe(v(900.0, 500.0), v(980.0, 560.0));
    let all = swipe(v(20.0, 500.0), v(1900.0, 600.0));
    e.tap_tool(Tool::Eraser);
    let (short, n) = ended(&mut e, &few);
    let (wide, m) = ended(&mut e, &all);
    pick(&mut e, "Round Shape");
    e.set_brush_size_px(20.0);
    let (cut, k) = ended(&mut e, &all);
    eprintln!("ends: {short:.1} ms over {n} lines, {wide:.1} ms over {m}; the eraser's cut {cut:.1} ms over {k}");
    let most = 150.0;
    assert!(short < most, "{short:.1} ms");
    assert!(wide < cut.max(most) * 1.5, "{wide:.1} ms, a cut {cut:.1} ms");
}
