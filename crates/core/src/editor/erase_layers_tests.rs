//! The eraser and a drawing's layers: a tester's sketch of three figures (a 1920 × 1080 canvas, the
//! eraser at its size 0.3253) kept two of them however it was erased. A vector brush draws on a
//! vector layer of its own above the pixel layer it meets, and a pixel brush then on a new pixel
//! layer above that: the eraser takes what is on the layer chosen, and the rest stays until its
//! own layer is chosen. On its own layer the eraser takes it all, wherever the layer lies.

use tooncraft_engine::brush::BrushMode;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::Project;
use tooncraft_engine::transform::Transform;

use crate::editor::{Editor, Tool, Viewport};

const W: u32 = 1920;
const H: u32 = 1080;

fn editor() -> Editor {
    let mut e = Editor::new(Project::new("t", W, H, 24));
    e.set_viewport(Viewport { width: W as f32, height: H as f32, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
    e
}

/// The brush tool with its brush made of `mode`, 5 pixels, in the tester's blue.
fn brush(e: &mut Editor, mode: BrushMode) {
    e.tap_tool(Tool::Brush);
    let id = e.tool_brush().brush.clone();
    if let Some(b) = e.library.find(&id).and_then(|(c, b)| e.library.get_mut(c, b)) {
        b.mode = mode;
    }
    e.set_brush_size_px(5.0);
    e.set_colour(Rgba::from_rgb_hex(0x1377eb));
}

fn stroke(e: &mut Editor, pts: &[Vec2]) {
    let Some(&first) = pts.first() else { return };
    e.set_pen_time(0.0);
    e.stroke_begin(first, 1.0);
    for (k, p) in pts.iter().enumerate().skip(1) {
        e.set_pen_time(k as f64 / 120.0);
        e.stroke_to(*p, 1.0);
    }
    e.stroke_end();
}

/// A figure: five wavy lines down a 200 × 300 box round `c`.
fn figure(e: &mut Editor, c: Vec2) {
    for k in 0..5 {
        let x = c.x - 80.0 + k as f32 * 40.0;
        let pts: Vec<Vec2> =
            (0..=60).map(|i| Vec2::new(x + (i as f32 * 0.3).sin() * 12.0, c.y - 150.0 + i as f32 * 5.0)).collect();
        stroke(e, &pts);
    }
}

/// The eraser at the tester's size back and forth over the box round `c` (where it shows).
fn scrub(e: &mut Editor, c: Vec2) {
    e.tap_tool(Tool::Eraser);
    e.set_brush_size(0.3253);
    let mut y = c.y - 180.0;
    while y <= c.y + 180.0 {
        let pts: Vec<Vec2> = (0..=30).map(|i| Vec2::new(c.x - 150.0 + i as f32 * 10.0, y)).collect();
        stroke(e, &pts);
        y += 25.0;
    }
}

/// How many points of the box round `c` (on the canvas) layer `k` of the current drawing shows
/// ink at: in its picture, and in its shapes drawn afresh (a vector layer).
fn ink(e: &Editor, k: usize, c: Vec2) -> (usize, usize) {
    let (Some(l), Some(back)) =
        (e.current_drawing().and_then(|d| d.layers.get(k)), e.drawing_layer_world(k).and_then(Affine::inverse))
    else {
        return (0, 0);
    };
    let fresh = l.vector.as_ref().map(|a| a.render_reaching(l.pixels.width(), l.pixels.height()));
    let (mut shown, mut drawn) = (0, 0);
    for j in 0..=95 {
        for i in 0..=75 {
            let at = back.apply(Vec2::new(c.x - 150.0 + i as f32 * 4.0, c.y - 190.0 + j as f32 * 4.0));
            let (x, y) = (at.x.floor() as i32, at.y.floor() as i32);
            shown += usize::from(l.pixels.pixel_at(x, y)[3] > 20);
            drawn += usize::from(fresh.as_ref().is_some_and(|f| f.pixel_at(x, y)[3] > 20));
        }
    }
    (shown, drawn)
}

/// A pixel, vector shape or vector line sketch is erased whole by the eraser on its layer, the
/// layer as drawn or moved, halved or turned after, on a drawing not at the first frame: nothing
/// shows of it and (a vector layer) no shape is left under it.
#[test]
fn the_eraser_takes_all_of_a_sketch_on_its_layer_wherever_the_layer_lies() {
    let c = Vec2::new(1400.0, 540.0);
    let about =
        |t: Transform| Transform { pivot: Some(Vec2::new(960.0, 540.0)), position: Vec2::new(960.0, 540.0), ..t };
    let moves = [
        ("as drawn", None),
        ("moved", Some(Transform { position: Vec2::new(-700.0, 300.0), ..Transform::default() })),
        ("halved", Some(about(Transform { scale: Vec2::new(0.5, 0.5), ..Transform::default() }))),
        ("turned", Some(about(Transform { rotation: 0.5, ..Transform::default() }))),
    ];
    for mode in [BrushMode::Pixel, BrushMode::VectorShape, BrushMode::VectorStroke] {
        for (name, moved) in moves {
            let mut e = editor();
            e.go_to_frame(75);
            brush(&mut e, mode);
            figure(&mut e, c);
            let k = e.selected_drawing_layer();
            if let Some(t) = moved
                && let Some(l) = e.current_drawing_mut().and_then(|d| d.layers.get_mut(k))
            {
                l.transform = Transform { auto_pivot: false, ..t };
            }
            let shown = e.drawing_layer_world(k).map_or(c, |w| w.apply(c));
            let had = ink(&e, k, shown);
            assert!(had.0 > 60, "{mode:?} {name}: the sketch shows ({had:?})");
            scrub(&mut e, shown);
            assert_eq!(ink(&e, k, shown), (0, 0), "{mode:?} {name}: left after erasing it");
        }
    }
}

/// The tester's sketch: two figures with a vector shape brush (a vector layer made above the
/// drawing's pixel layer), the third with a pixel brush (a pixel layer made above the vector one,
/// and chosen). The eraser over all three takes the third alone ("Erasing", a pixel layer's
/// step); with the vector layer chosen it takes the other two ("Vector Erasing").
#[test]
fn the_eraser_takes_what_is_on_the_chosen_layer_and_the_rest_with_its_own_layer_chosen() {
    let figures = [Vec2::new(400.0, 540.0), Vec2::new(960.0, 540.0), Vec2::new(1520.0, 540.0)];
    let mut e = editor();
    brush(&mut e, BrushMode::VectorShape);
    figure(&mut e, figures[0]);
    figure(&mut e, figures[1]);
    brush(&mut e, BrushMode::Pixel);
    figure(&mut e, figures[2]);
    let kinds: Vec<(String, bool)> = e
        .current_drawing()
        .map(|d| d.layers.iter().map(|l| (l.name.clone(), l.is_vector())).collect())
        .unwrap_or_default();
    let names = |v: &[(&str, bool)]| v.iter().map(|(n, k)| ((*n).to_owned(), *k)).collect::<Vec<_>>();
    assert_eq!(kinds, names(&[("Layer 3", false), ("Layer 2", true), ("Layer 1", false)]));
    assert_eq!(e.selected_drawing_layer(), 0, "the pixel brush's new layer is chosen");
    for c in figures {
        scrub(&mut e, c);
    }
    // the third figure gone from the chosen layer; the first two still on the vector layer
    assert_eq!(ink(&e, 0, figures[2]), (0, 0));
    for c in &figures[..2] {
        let (shown, drawn) = ink(&e, 1, *c);
        assert!(shown > 200 && drawn > 200, "a vector figure the eraser on the pixel layer took ({shown}, {drawn})");
    }
    let named = |e: &mut Editor| e.take_timed_notice().map(|(t, _)| t.into_owned());
    assert!(e.undo());
    assert_eq!(named(&mut e).as_deref(), Some("Undone: Erasing"));
    assert!(e.redo());
    let _ = e.take_timed_notice();
    // the vector layer chosen: the eraser takes the first two as well
    e.select_drawing_layer(1);
    for c in &figures[..2] {
        scrub(&mut e, *c);
        assert_eq!(ink(&e, 1, *c), (0, 0), "a vector figure left with its layer chosen");
    }
    assert!(e.undo());
    assert_eq!(named(&mut e).as_deref(), Some("Undone: Vector Erasing"));
}
