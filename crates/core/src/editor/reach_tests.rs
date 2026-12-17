//! A layer moved, turned or scaled so that the page lies past where its picture used to reach (a
//! tester's hatching cut along one line across the page, the pen going on below it): every part
//! of the page takes strokes, vector lines, vector shapes and pixels alike, kept through a save,
//! an open, a redraw and an undo; past the most a picture may reach, the stroke is laid as far as
//! it may and a notice says so.

use tooncraft_engine::brush::BrushMode;
use tooncraft_engine::colour::Rgba;
use tooncraft_engine::geom::{Affine, Vec2};
use tooncraft_engine::project::Project;
use tooncraft_engine::projfile;
use tooncraft_engine::raster::Raster;
use tooncraft_engine::transform::Transform;

use crate::editor::{Editor, Tool, Viewport};

const W: u32 = 1920;
const H: u32 = 1080;

const KINDS: [BrushMode; 3] = [BrushMode::VectorStroke, BrushMode::VectorShape, BrushMode::Pixel];

fn editor_of(w: u32, h: u32) -> Editor {
    let mut e = Editor::new(Project::new("t", w, h, 24));
    e.set_viewport(Viewport { width: w as f32, height: h as f32, density: 1.0, insets: [0.0; 4] });
    e.view = tooncraft_engine::view::View::from_affine(Affine::IDENTITY);
    e
}

/// The brush tool with its brush made of `mode`, 5 pixels, in blue.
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

/// Every layer of the current drawing placed by `t` (its pivot kept where it is put).
fn place(e: &mut Editor, t: Transform) {
    if let Some(d) = e.current_drawing_mut() {
        for l in &mut d.layers {
            l.transform = Transform { auto_pivot: false, ..t };
        }
    }
}

/// A wavy line down the whole page and past its top and bottom, round page column `x`.
fn down_the_page(x: f32, h: u32) -> Vec<Vec2> {
    let n = (h + 400) / 10;
    (0..=n).map(|i| Vec2::new(x + (i as f32 * 0.2).sin() * 30.0, -200.0 + i as f32 * 10.0)).collect()
}

/// The rows of the page (every fourth) where `picture`, shown by `world` (its map onto the page),
/// has no ink within 60 pixels of page column `x`.
fn rows_missing(picture: &Raster, world: Affine, x: f32, h: u32) -> Vec<i32> {
    let back = world.inverse().unwrap();
    let x = x as i32;
    (0..h as i32)
        .step_by(4)
        .filter(|&y| {
            !(x - 60..x + 60).any(|px| {
                let at = back.apply(Vec2::new(px as f32 + 0.5, y as f32 + 0.5));
                picture.pixel_at(at.x.floor() as i32, at.y.floor() as i32)[3] > 20
            })
        })
        .collect()
}

/// The current drawing's chosen layer: its picture, its map onto the page, and its shapes drawn
/// afresh (a vector layer's).
fn chosen(e: &Editor) -> (Raster, Affine, Option<Raster>) {
    let k = e.selected_drawing_layer();
    let world = e.drawing_layer_world(k).unwrap();
    let l = &e.current_drawing().unwrap().layers[k];
    let fresh = l.vector.as_ref().map(|a| a.render_reaching(l.pixels.width(), l.pixels.height()));
    (l.pixels.clone(), world, fresh)
}

/// `rows` as its first and last and how many.
fn span(rows: &[i32]) -> (Option<i32>, Option<i32>, usize) {
    (rows.first().copied(), rows.last().copied(), rows.len())
}

/// An editor on a `w` × `h` page with a layer of `mode`'s kind made by a short stroke, then placed
/// by `t`; and a line drawn down the page at column `x` on it.
fn drawn_down(w: u32, h: u32, mode: BrushMode, t: Transform, x: f32) -> Editor {
    let mut e = editor_of(w, h);
    brush(&mut e, mode);
    // the first stroke makes the layer of the brush's kind; it is placed after
    stroke(&mut e, &[Vec2::new(100.0, 100.0), Vec2::new(140.0, 100.0)]);
    place(&mut e, t);
    stroke(&mut e, &down_the_page(x, h));
    e
}

fn about_centre(w: u32, h: u32, scale: f32, rotation: f32, shift: Vec2) -> Transform {
    let c = Vec2::new(w as f32 / 2.0, h as f32 / 2.0);
    Transform { scale: Vec2::new(scale, scale), rotation, pivot: Some(c), position: c + shift, ..Transform::default() }
}

/// The page's sizes and placings where today's pictures cut the line: moved up 1600, scaled to a
/// quarter, turned and moved, and on the largest page moved 1000 left.
fn cases() -> Vec<(&'static str, (u32, u32), Transform, f32)> {
    vec![
        ("moved up 1600", (W, H), Transform { position: Vec2::new(0.0, -1600.0), ..Transform::default() }, 960.0),
        ("scaled to a quarter", (W, H), about_centre(W, H, 0.25, 0.0, Vec2::ZERO), 960.0),
        ("turned and moved", (W, H), about_centre(W, H, 1.0, 0.4, Vec2::new(0.0, -1700.0)), 960.0),
        (
            "largest page moved 1000 left",
            (4096, 4096),
            Transform { position: Vec2::new(-1000.0, 0.0), ..Transform::default() },
            3600.0,
        ),
    ]
}

#[test]
fn a_line_down_the_page_shows_whole_on_a_layer_moved_scaled_or_turned_away() {
    let mut cut = Vec::new();
    for (name, (w, h), t, x) in cases() {
        for mode in KINDS {
            let e = drawn_down(w, h, mode, t, x);
            let (pixels, world, fresh) = chosen(&e);
            let missing = rows_missing(&pixels, world, x, h);
            let fresh_missing = fresh.as_ref().map(|f| rows_missing(f, world, x, h));
            eprintln!(
                "{mode:?} {name}: rows missing {:?}, its shapes drawn afresh {:?}",
                span(&missing),
                fresh_missing.as_deref().map(span)
            );
            if !missing.is_empty() || fresh_missing.is_some_and(|m| !m.is_empty()) {
                cut.push(format!("{mode:?} {name}"));
            }
        }
    }
    assert!(cut.is_empty(), "cut: {cut:?}");
}

#[test]
fn such_a_line_comes_back_whole_from_a_save_and_a_redraw() {
    let mut cut = Vec::new();
    for (name, (w, h), t, x) in cases() {
        for mode in KINDS {
            let e = drawn_down(w, h, mode, t, x);
            let (pixels, world, _) = chosen(&e);
            let bytes = projfile::write(&e.project, &e.edit_state(), 0).unwrap();
            let mut back = Editor::new(projfile::read(&bytes).unwrap().project);
            back.set_viewport(Viewport { width: w as f32, height: h as f32, density: 1.0, insets: [0.0; 4] });
            let (read, read_world, _) = chosen(&back);
            assert_eq!(read_world, world, "{mode:?} {name}");
            let missing = rows_missing(&read, read_world, x, h);
            // the same pixels as before the save, past the canvas too
            let same = read.content_bounds() == pixels.content_bounds()
                && read.read_rect_any(read.content_bounds()) == pixels.read_rect_any(pixels.content_bounds());
            // a vector layer drawn again from its shapes, as an undo or a change of its shapes does
            let k = back.selected_drawing_layer();
            let mut redrawn = back.current_drawing().unwrap().layers[k].clone();
            redrawn.redraw();
            let redraw_missing = rows_missing(&redrawn.pixels, read_world, x, h);
            eprintln!(
                "{mode:?} {name}: read back missing {:?}, same pixels {same}, redrawn missing {:?}",
                span(&missing),
                span(&redraw_missing)
            );
            if !missing.is_empty() || !same || !redraw_missing.is_empty() {
                cut.push(format!("{mode:?} {name}"));
            }
        }
    }
    assert!(cut.is_empty(), "not whole: {cut:?}");
}

#[test]
fn a_stroke_past_the_old_reach_is_undone_and_redone_whole() {
    for mode in KINDS {
        let mut e = editor_of(W, H);
        brush(&mut e, mode);
        stroke(&mut e, &[Vec2::new(100.0, 100.0), Vec2::new(140.0, 100.0)]);
        place(&mut e, Transform { position: Vec2::new(0.0, -1600.0), ..Transform::default() });
        let (before, world, _) = chosen(&e);
        stroke(&mut e, &down_the_page(960.0, H));
        let (after, _, _) = chosen(&e);
        // rows 788 to 1076 lay past the old reach
        let low = |p: &Raster| rows_missing(p, world, 960.0, H).into_iter().filter(|y| *y >= 788).count();
        assert_eq!(low(&after), 0, "{mode:?}: drawn");
        assert!(e.undo(), "{mode:?}");
        let (undone, _, _) = chosen(&e);
        assert!(undone == before, "{mode:?}: undone to the picture before the stroke");
        assert_eq!(undone.content_bounds(), before.content_bounds(), "{mode:?}");
        assert_eq!(low(&undone), (1076 - 788) / 4 + 1, "{mode:?}: nothing of it left");
        assert!(e.redo(), "{mode:?}");
        let (redone, _, _) = chosen(&e);
        assert_eq!(low(&redone), 0, "{mode:?}: redone");
        assert!(redone == after, "{mode:?}: redone to the picture the stroke made");
    }
}

/// On the largest page with its layer scaled to a quarter (the page 16 384 pixels across in the
/// layer's own), a line across the whole page is laid as far as the layer's picture may reach (8192
/// a side, 6144² in all: the middle half of the page), the rest left out, and the notice says so,
/// once; nothing says the stroke was off the layer.
#[test]
fn past_the_most_a_picture_may_reach_a_stroke_is_laid_as_far_as_it_may_and_says_so() {
    use tooncraft_engine::raster::{MOST_REACH_PIXELS, MOST_REACH_SIDE};
    let (w, h) = (4096, 4096);
    for mode in KINDS {
        let mut e = editor_of(w, h);
        brush(&mut e, mode);
        stroke(&mut e, &[Vec2::new(100.0, 100.0), Vec2::new(140.0, 100.0)]);
        while e.take_notice().is_some() {}
        place(&mut e, about_centre(w, h, 0.25, 0.0, Vec2::ZERO));
        let pts: Vec<Vec2> =
            (0..=408).map(|i| Vec2::new(10.0 + i as f32 * 10.0, 2048.0 + (i as f32 * 0.2).sin() * 30.0)).collect();
        let mut told = Vec::new();
        e.set_pen_time(0.0);
        e.stroke_begin(pts[0], 1.0);
        for (k, p) in pts.iter().enumerate().skip(1) {
            e.set_pen_time(k as f64 / 120.0);
            e.stroke_to(*p, 1.0);
            told.extend(e.take_notice().map(|n| n.into_owned()));
        }
        e.stroke_end();
        told.extend(e.take_notice().map(|n| n.into_owned()));
        assert_eq!(told, [crate::editor::PAST_REACH], "{mode:?}");
        let (pixels, world, _) = chosen(&e);
        let reach = pixels.reach();
        let content = pixels.content_bounds();
        assert!(reach.width() <= MOST_REACH_SIDE && reach.height() <= MOST_REACH_SIDE, "{mode:?}: {reach:?}");
        assert!(u64::from(reach.width()) * u64::from(reach.height()) <= MOST_REACH_PIXELS, "{mode:?}: {reach:?}");
        assert!(pixels.painted_bytes() <= MOST_REACH_PIXELS * 4, "{mode:?}");
        // the page's columns (every 16th) where it shows near the line: one run, about half the page
        let back = world.inverse().unwrap();
        let shows = |x: i32| {
            (2000..2100).any(|y| {
                let at = back.apply(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
                pixels.pixel_at(at.x.floor() as i32, at.y.floor() as i32)[3] > 20
            })
        };
        let cols: Vec<i32> = (0..w as i32).step_by(16).filter(|&x| shows(x)).collect();
        let (first, last) = (cols.first().copied().unwrap_or(0), cols.last().copied().unwrap_or(0));
        eprintln!(
            "{mode:?}: told {told:?}; shown on page columns {first} to {last} ({} of 256); content {content:?}",
            cols.len()
        );
        assert_eq!(cols.len() as i32, (last - first) / 16 + 1, "{mode:?}: one run");
        assert!(cols.len() >= 100 && cols.len() < 256, "{mode:?}: {}", cols.len());
    }
}
