use super::*;
use crate::export::psd_frame::{PsdSettings, PsdSource, frame_psd, frames_psd, video_psd};
use crate::export::render::{self, Resampling};
use crate::psdfile::tests::{RawLayer, RawPsd};

const RED: [u8; 4] = [255, 0, 0, 255];

fn no_pictures(_: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    None
}

/// `clip`'s frame `frame` drawn as an export draws it (premultiplied RGBA, the canvas's size).
fn drawn(p: &Project, clip: &Clip, frame: u32) -> Vec<u8> {
    let canvas = (p.width, p.height);
    let c = p.with_symbols_at(clip, frame, canvas);
    render::frame(&c, &p.file, frame, canvas, canvas.0, canvas.1, Resampling::Standard, 2048)
}

/// The largest and mean difference between our picture (premultiplied) and a PSD's flattened one
/// (straight), channel by channel.
fn difference(ours: &[u8], psd: &[u8]) -> (u8, f64) {
    let mut theirs = psd.to_vec();
    crate::psdfile::canvas::premultiply(&mut theirs);
    let diffs: Vec<u8> = ours.iter().zip(&theirs).map(|(a, b)| a.abs_diff(*b)).collect();
    let max = diffs.iter().copied().max().unwrap_or(0);
    let mean = diffs.iter().map(|&d| f64::from(d)).sum::<f64>() / diffs.len().max(1) as f64;
    (max, mean)
}

fn src_of(p: &Project) -> PsdSource<'_> {
    PsdSource { ids: &p.file, symbols: &p.symbols, pictures: Box::leak(Box::new(p.waiting_pictures())) }
}

fn import(bytes: &[u8], options: PsdOptions) -> (Project, Imported) {
    new_project(bytes, "Scene.psd", options, &no_pictures, 0).unwrap()
}

/// The names of a drawing's layers, each with its depth.
fn names(d: &Drawing) -> Vec<(String, usize)> {
    d.layers.iter().map(|l| (l.name.clone(), l.depth)).collect()
}

/// A scene 40 x 30 of every kind of row a still PSD keeps: two layers on one row, a Multiply row at
/// half opacity, a hidden row, a group of rows, a text layer and a vector layer.
fn scene() -> (Project, Clip) {
    use crate::vector::VectorShape;
    let mut p = Project::new("t", 40, 30, 24);
    let mut clip = p.scenes[0].clone();
    let mut paint = p.new_animation_layer("Paint");
    paint.drawings[0].layers[0].pixels.paste(5, 5, 10, 8, &RED.repeat(80));
    let mut ink = p.new_drawing_layer("Ink");
    ink.pixels.paste(2, 20, 30, 2, &[0, 0, 255, 255].repeat(60));
    paint.drawings[0].layers.insert(0, ink);
    let mut mul = p.new_animation_layer("Mul");
    mul.blend = Blend::Mode(crate::brush::BlendMode::Multiply);
    mul.opacity = 0.5;
    mul.drawings[0].layers[0].pixels.paste(10, 2, 20, 20, &[0, 200, 0, 255].repeat(400));
    let mut hidden = p.new_animation_layer("Hidden");
    hidden.visible = false;
    hidden.drawings[0].layers[0].pixels.paste(0, 0, 40, 30, &[9, 9, 9, 255].repeat(1200));
    let group = p.new_row_group("G");
    let mut inside = p.new_animation_layer("Inside");
    inside.depth = 1;
    inside.drawings[0].layers[0].pixels.paste(30, 25, 5, 5, &[128, 0, 128, 128].repeat(25));
    let art = TextArt { text: "Hi".into(), size: 12.0, colour: Rgba::new(0.0, 0.0, 0.0, 1.0), ..TextArt::default() };
    let mut text = p.new_text_layer("Words", art);
    text.transform.position = Vec2::new(3.0, 1.0);
    let mut words = p.new_animation_layer("Words");
    words.drawings[0].layers = vec![text];
    let mut v = p.new_vector_layer("Ink");
    let square = vec![Vec2::new(20.0, 10.0), Vec2::new(30.0, 10.0), Vec2::new(30.0, 20.0), Vec2::new(20.0, 20.0)];
    v.vector.as_mut().unwrap().shapes = vec![VectorShape::filled(&[square], Rgba::new(1.0, 1.0, 0.0, 1.0))].into();
    v.redraw();
    let mut shapes = p.new_animation_layer("Shapes");
    shapes.drawings[0].layers = vec![v];
    clip.layers = vec![words, shapes, paint, mul, hidden, group, inside];
    clip.settle_groups();
    (p, clip)
}

#[test]
fn a_still_psd_of_ours_comes_back_as_one_row_of_its_layers_drawn_as_its_picture() {
    let (p, clip) = scene();
    let composite = drawn(&p, &clip, 1);
    let bytes = frame_psd(&clip, src_of(&p), 1, (40, 30), PsdSettings::default(), &composite, "Test", 2048).unwrap();
    let (q, imported) = import(&bytes, PsdOptions::default());
    assert_eq!((q.name.as_str(), q.width, q.height, q.scenes.len()), ("Scene", 40, 30, 1));
    let scene = &q.scenes[0];
    assert_eq!((scene.fps, scene.layers.len()), (24, 1));
    assert_eq!(imported.adjustment, Adjustment::None);
    assert!(!imported.missing_image && !imported.frames);
    let row = &scene.layers[0];
    assert_eq!((row.name.as_str(), row.drawings.len()), ("Layer 1", 1));
    let d = &row.drawings[0];
    assert_eq!((d.start, d.length), (1, 1));
    let n = |s: &str, depth| (s.to_owned(), depth);
    assert_eq!(
        names(d),
        [
            n("Words", 0),
            n("Shapes", 0),
            n("Shapes", 1),
            n("Ink", 0),
            n("Layer 1", 0),
            n("Mul", 0),
            n("Layer 1", 1),
            n("Hidden", 0),
            n("Layer 1", 1),
            n("G", 0),
            n("Inside", 1),
            n("Background", 0),
        ]
    );
    let l = |i: usize| &d.layers[i];
    // the text is text again, the shape a path layer, the folders groups (the shapes' closed)
    assert_eq!(l(0).text.as_ref().map(|t| (t.text.as_str(), t.size)), Some(("Hi", 12.0)));
    assert!(l(1).group.is_some_and(|g| g.collapsed) && l(2).path.is_some());
    assert!(l(5).group.is_some_and(|g| !g.collapsed));
    assert_eq!((l(5).blend, l(5).opacity), (Blend::Mode(crate::brush::BlendMode::Multiply), 127.0 / 255.0));
    assert!(!l(7).visible && l(8).visible);
    assert_eq!(l(9).blend, Blend::PassThrough);
    // drawn as the file's own picture: within a level (its picture kept straight, ours premultiplied)
    let ours = drawn(&q, scene, 1);
    let merged = Psd::read(&bytes).unwrap().merged_pixels().unwrap().unwrap();
    let (max, mean) = difference(&ours, &merged);
    assert!(max <= 1 && mean < 0.2, "max {max} mean {mean}");
}

#[test]
fn smart_objects_of_ours_come_back_as_symbol_layers_of_clips_in_the_psds_folder() {
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    clip.layers[0].drawings[0].layers[0].pixels.paste(2, 2, 3, 2, &RED.repeat(6));
    let at = p.symbol_from_rows(&mut clip, (20, 10), &[0], None, 1).unwrap();
    let mut moved = clip.layers[at].clone();
    moved.name = "Moved".into();
    (moved.id, moved.drawings[0].id, moved.drawings[0].layers[0].id) = (p.new_id(), p.new_id(), p.new_id());
    let t = &mut moved.drawings[0].layers[0].transform;
    t.position.x += 5.0;
    t.position.y += 3.0;
    t.rotation = 0.5;
    clip.layers.insert(0, moved);
    clip.background_visible = false;
    let composite = drawn(&p, &clip, 1);
    let bytes = frame_psd(&clip, src_of(&p), 1, (20, 10), PsdSettings::default(), &composite, "Test", 2048).unwrap();
    let (q, _) = import(&bytes, PsdOptions::default());
    // one clip for the one file both show, in a folder named after the PSD
    assert_eq!(q.symbols.len(), 1);
    let s = &q.symbols[0];
    assert_eq!((s.clip.name.as_str(), s.width, s.height), ("Symbol 1", 20, 10));
    assert_eq!(q.folders.len(), 1);
    assert_eq!(q.folders[0].name, "Scene");
    assert_eq!(q.folders[0].children, [crate::folders::FolderItem::Clip(s.clip.id)]);
    // inside: its own still, the paper hidden
    let inner = &s.clip.layers[0].drawings[0];
    assert!(inner.layers.iter().any(|l| l.name == "Background" && !l.visible));
    let d = &q.scenes[0].layers[0].drawings[0];
    let symbols: Vec<&DrawingLayer> = d.layers.iter().filter(|l| l.symbol.is_some()).collect();
    assert_eq!(symbols.len(), 2);
    let turned = symbols[0].transform;
    assert!((turned.rotation - 0.5).abs() < 1e-4, "{turned:?}");
    assert!((turned.scale.x - 1.0).abs() < 1e-4 && (turned.scale.y - 1.0).abs() < 1e-4);
    // the new scene's paper shows; the file's picture has none
    let mut scene = q.scenes[0].clone();
    scene.background_visible = false;
    let ours = drawn(&q, &scene, 1);
    let merged = Psd::read(&bytes).unwrap().merged_pixels().unwrap().unwrap();
    let (max, mean) = difference(&ours, &merged);
    assert!(max <= 3 && mean < 0.2, "max {max} mean {mean}");
}

#[test]
fn a_frame_animation_of_ours_comes_back_as_a_drawing_a_frame_at_fifty_frames_a_second() {
    let mut p = Project::new("t", 20, 10, 24);
    let mut clip = p.scenes[0].clone();
    clip.layers[0].drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &RED.repeat(4));
    let mut second = p.new_drawing(2, 2);
    second.layers[0].pixels.paste(12, 2, 2, 2, &RED.repeat(4));
    clip.layers[0].drawings.push(second);
    let frames: Vec<(Clip, u32)> = (1..=3).map(|f| (clip.clone(), f)).collect();
    let composite = drawn(&p, &clip, 3);
    let bytes =
        frames_psd(&frames, src_of(&p), 24, (20, 10), PsdSettings::default(), &composite, "Test", 2048).unwrap();
    let (q, imported) = import(&bytes, PsdOptions::default());
    assert!(imported.frames);
    let scene = &q.scenes[0];
    // delays of 4 hundredths: 50 frames a second, each frame two long
    assert_eq!((scene.fps, scene.layers.len()), (50, 1));
    let row = &scene.layers[0];
    let spans: Vec<(u32, u32)> = row.drawings.iter().map(|d| (d.start, d.length)).collect();
    assert_eq!(spans, [(1, 2), (3, 2), (5, 2)]);
    for (k, d) in row.drawings.iter().enumerate() {
        // the frame's folder (closed) holding that frame's layers, shown
        let n = |s: &str, depth| (s.to_owned(), depth);
        assert_eq!(names(d), [n(&format!("Frame {}", k + 1), 0), n("Layer 1", 1), n("Background", 1)]);
        assert!(d.layers.iter().all(|l| l.visible));
        assert!(d.layers[0].group.is_some_and(|g| g.collapsed));
    }
    // each drawing as its frame was
    let block = |d: &Drawing| d.layers[1].pixels.painted_bounds();
    assert_eq!(block(&row.drawings[0]), crate::geom::IRect::new(2, 2, 4, 4));
    assert_eq!(block(&row.drawings[2]), crate::geom::IRect::new(12, 2, 14, 4));
    // the last frame drawn as the file's picture
    let ours = drawn(&q, scene, 5);
    let merged = Psd::read(&bytes).unwrap().merged_pixels().unwrap().unwrap();
    assert_eq!(difference(&ours, &merged).0, 0);
}

#[test]
fn a_video_timeline_of_ours_comes_back_as_its_rows_and_drawings() {
    let mut p = Project::new("t", 20, 10, 12);
    let mut clip = p.scenes[0].clone();
    clip.layers[0].name = "Walk".into();
    clip.layers[0].drawings[0].length = 2;
    clip.layers[0].drawings[0].layers[0].pixels.paste(2, 2, 2, 2, &RED.repeat(4));
    let mut second = p.new_drawing(3, 3);
    second.layers[0].pixels.paste(12, 2, 2, 2, &RED.repeat(4));
    clip.layers[0].drawings.push(second);
    let mut other = p.new_animation_layer("Sky");
    other.drawings[0].start = 4;
    other.drawings[0].layers[0].pixels.paste(0, 0, 3, 3, &[0, 0, 255, 255].repeat(9));
    clip.layers.insert(0, other);
    let composite = drawn(&p, &clip, 1);
    let total = clip.length();
    let bytes = video_psd(
        &[(clip.clone(), 0)],
        src_of(&p),
        total,
        12,
        (20, 10),
        PsdSettings::default(),
        &composite,
        "Test",
        2048,
    )
    .unwrap();
    let (q, _) = import(&bytes, PsdOptions::default());
    let scene = &q.scenes[0];
    assert_eq!(scene.fps, 12);
    let rows: Vec<(&str, Vec<(u32, u32)>)> = scene
        .layers
        .iter()
        .map(|r| (r.name.as_str(), r.drawings.iter().map(|d| (d.start, d.length)).collect()))
        .collect();
    assert_eq!(rows, [("Sky", vec![(4, 1)]), ("Walk", vec![(1, 2), (3, 3)]), ("Background", vec![(1, 5)])]);
    // every frame drawn as the scene was
    for frame in 1..=5 {
        let a = drawn(&q, scene, frame);
        let b = drawn(&p, &clip, frame);
        assert_eq!(difference(&a, &unpremultiplied(&b)).0, 0, "frame {frame}");
    }
}

#[test]
fn single_image_takes_the_flattened_picture_or_the_layers_with_a_note() {
    let (p, clip) = scene();
    let composite = drawn(&p, &clip, 1);
    let bytes = frame_psd(&clip, src_of(&p), 1, (40, 30), PsdSettings::default(), &composite, "Test", 2048).unwrap();
    let single = PsdOptions { single_image: true, ..PsdOptions::default() };
    let (q, imported) = import(&bytes, single);
    assert!(!imported.missing_image);
    let d = &q.scenes[0].layers[0].drawings[0];
    assert_eq!(names(d), [("Scene".to_owned(), 0)]);
    assert_eq!(
        difference(&drawn(&q, &q.scenes[0], 1), &Psd::read(&bytes).unwrap().merged_pixels().unwrap().unwrap()).0,
        0
    );
    // a PSD saying it has no flattened picture: its layers, and the note
    let mut nested = RawPsd::new(4, 4);
    nested.has_merged = Some(false);
    nested.layers.push(RawLayer::filled("A", [0, 0, 4, 4], [1, 2, 3, 255]));
    let (q, imported) = import(&nested.bytes(), single);
    assert!(imported.missing_image);
    assert_eq!(names(&q.scenes[0].layers[0].drawings[0]), [("A".to_owned(), 0)]);
    // no layers at all: the flattened picture as "Background"
    let mut flat = RawPsd::new(3, 2);
    flat.merged = Some([9, 8, 7, 255].repeat(6));
    let (q, _) = import(&flat.bytes(), PsdOptions::default());
    let l = &q.scenes[0].layers[0].drawings[0].layers[0];
    assert_eq!((l.name.as_str(), l.pixels.pixel(2, 1)), ("Background", [9, 8, 7, 255]));
}

#[test]
fn each_layer_keeps_its_mode_opacity_fill_clipping_locks_and_mask() {
    let mut psd = RawPsd::new(8, 8);
    let mut base = RawLayer::filled("Base", [0, 0, 8, 8], [255, 255, 255, 255]);
    base.flags = 1; // transparency protected
    let mut clipped = RawLayer::filled("Clipped", [2, 2, 6, 6], [0, 0, 255, 255]);
    clipped.clipping = true;
    clipped.blend = *b"diss";
    clipped.opacity = 128;
    clipped.blocks.push((*b"iOpa", vec![51, 0, 0, 0]));
    clipped.blocks.push((*b"lspf", 4u32.to_be_bytes().to_vec()));
    // a mask showing only its left half, hidden outside its rectangle
    let mut masked = RawLayer::filled("Masked", [0, 0, 8, 8], [0, 255, 0, 255]);
    masked.mask = Some(([0, 0, 8, 4], 0, vec![255; 32]));
    let mut adjust = RawLayer::filled("Curves", [0, 0, 8, 8], [0, 0, 0, 255]);
    adjust.blocks.push((*b"curv", vec![0; 4]));
    psd.layers = vec![base, clipped, masked, adjust];
    let bytes = psd.bytes();
    let (q, _) = import(&bytes, PsdOptions::default());
    let d = &q.scenes[0].layers[0].drawings[0];
    // the adjustment layer left out; top first
    assert_eq!(names(d), [("Masked".to_owned(), 0), ("Clipped".to_owned(), 0), ("Base".to_owned(), 0)]);
    let (m, c, b) = (&d.layers[0], &d.layers[1], &d.layers[2]);
    assert!(b.alpha_lock && !b.locked);
    // Dissolve as Normal; half opacity times a fifth of fill; clipped; the position lock only asked
    assert_eq!((c.blend, c.masking.clipped, c.locked), (blending::NORMAL, true, false));
    assert!((c.opacity - (128.0 / 255.0) * (51.0 / 255.0)).abs() < 1e-6);
    assert_eq!((m.pixels.pixel(1, 1), m.pixels.pixel(6, 1)), ([0, 255, 0, 255], [0, 0, 0, 0]));
    let (q, _) = import(&bytes, PsdOptions { locked_states: true, ..PsdOptions::default() });
    assert!(q.scenes[0].layers[0].drawings[0].layers[1].locked);
}

#[test]
fn layers_past_the_canvas_are_shrunk_to_fit_or_clipped() {
    // a layer 12 x 4 from -2, 0 on a canvas 8 x 8
    let mut psd = RawPsd::new(8, 8);
    psd.layers.push(RawLayer::filled("Wide", [0, -2, 4, 10], [255, 0, 0, 255]));
    let bytes = psd.bytes();
    let (q, imported) = import(&bytes, PsdOptions::default());
    assert_eq!(imported.adjustment, Adjustment::Downscaled);
    let l = &q.scenes[0].layers[0].drawings[0].layers[0];
    // all of it kept, 8 x 2 (shrunk to fit), scaled back to 12 x 4 where it lay
    assert_eq!(l.pixels.painted_bounds(), crate::geom::IRect::new(0, 0, 8, 2));
    assert_eq!((l.transform.position, l.transform.scale), (Vec2::new(-2.0, 0.0), Vec2::new(1.5, 2.0)));
    let (q, imported) = import(&bytes, PsdOptions { clip: true, ..PsdOptions::default() });
    assert_eq!(imported.adjustment, Adjustment::Clipped);
    let l = &q.scenes[0].layers[0].drawings[0].layers[0];
    assert_eq!(l.pixels.painted_bounds(), crate::geom::IRect::new(0, 0, 8, 4));
    assert!(l.transform.is_identity());
    // a PSD larger than the largest canvas: the canvas shrunk, everything with it
    let mut big = RawPsd::new(8192, 2);
    big.layers.push(RawLayer::filled("Long", [0, 0, 2, 8192], [0, 0, 255, 255]));
    // (the layer reaches past 4096 x 1 of the PSD's own pixels: shrunk to fit and scaled back, so all
    // of it shows)
    let big = big.bytes();
    let (q, imported) = import(&big, PsdOptions::default());
    assert_eq!((q.width, q.height, imported.adjustment), (4096, 1, Adjustment::Downscaled));
    let l = &q.scenes[0].layers[0].drawings[0].layers[0];
    assert_eq!((l.pixels.pixel(4095, 0), l.transform.scale), ([0, 0, 255, 255], Vec2::new(1.0, 1.0)));
    // clipped: the part within 4096 x 1 of the PSD's pixels, shrunk with the canvas (the left half)
    let (q, imported) = import(&big, PsdOptions { clip: true, ..PsdOptions::default() });
    assert_eq!(imported.adjustment, Adjustment::Clipped);
    let l = &q.scenes[0].layers[0].drawings[0].layers[0];
    assert_eq!(l.pixels.painted_bounds(), crate::geom::IRect::new(0, 0, 2048, 1));
}

#[test]
fn only_rgb_files_of_three_or_four_channels_are_taken() {
    let mut psd = RawPsd::new(2, 2);
    psd.mode = 4;
    assert!(matches!(
        new_project(&psd.bytes(), "x.psd", PsdOptions::default(), &no_pictures, 0),
        Err(PsdError::ColourMode(4))
    ));
    let mut psd = RawPsd::new(2, 2);
    psd.channels = 5;
    assert!(matches!(
        new_project(&psd.bytes(), "x.psd", PsdOptions::default(), &no_pictures, 0),
        Err(PsdError::ChannelCount(5))
    ));
    let mut psd = RawPsd::new(2, 2);
    let mut spot = RawLayer::filled("Spot", [0, 0, 2, 2], RED);
    spot.extra_channel = true;
    psd.layers.push(spot);
    assert!(matches!(
        new_project(&psd.bytes(), "x.psd", PsdOptions::default(), &no_pictures, 0),
        Err(PsdError::Damaged(_))
    ));
    // 3 channels: opaque
    let mut psd = RawPsd::new(2, 2);
    psd.channels = 3;
    psd.merged = Some([10, 20, 30, 255].repeat(4));
    let (q, _) = import(&psd.bytes(), PsdOptions::default());
    assert_eq!(q.scenes[0].layers[0].drawings[0].layers[0].pixels.pixel(0, 0), [10, 20, 30, 255]);
}

#[test]
fn into_an_open_clip_a_still_picture_goes_on_the_selected_row_where_there_is_room() {
    let mut psd = RawPsd::new(4, 4);
    psd.layers.push(RawLayer::filled("A", [0, 0, 4, 4], RED));
    let bytes = psd.bytes();
    let mut p = Project::new("t", 4, 4, 24);
    let mut clip = p.scenes[0].clone();
    // the row has a drawing on 1 and one from 8
    clip.layers[0].drawings[0].length = 1;
    let later = p.new_drawing(8, 2);
    clip.layers[0].drawings.push(later);
    let place = Placement { frame: 5, row: Some(0), length: 6 };
    let imported =
        import_into(&mut p, &mut clip, (4, 4), &bytes, "In.psd", PsdOptions::default(), place, &no_pictures, 0)
            .unwrap();
    assert_eq!(imported.rows, 0);
    let spans: Vec<(u32, u32)> = clip.layers[0].drawings.iter().map(|d| (d.start, d.length)).collect();
    // from 5, cut before the drawing at 8
    assert_eq!(spans, [(1, 1), (5, 3), (8, 2)]);
    // no room at frame 1: a new row at the top, one frame long
    let place = Placement { frame: 1, row: Some(0), length: 6 };
    let imported =
        import_into(&mut p, &mut clip, (4, 4), &bytes, "In.psd", PsdOptions::default(), place, &no_pictures, 0)
            .unwrap();
    assert_eq!(imported.rows, 1);
    assert_eq!(clip.layers.len(), 2);
    assert_eq!(
        (clip.layers[0].name.as_str(), clip.layers[0].drawings[0].start, clip.layers[0].drawings[0].length),
        ("Layer 2", 1, 1)
    );
}

/// A path layer 8..32 x 6..22 on a 40 x 30 scene, filled by `fill` and stroked 2 wide by `stroke`.
fn path_scene(fill: &crate::vector::gradient::Gradient, stroke: &crate::vector::gradient::Gradient) -> (Project, Clip) {
    use crate::vector::path::Subpath;
    use crate::vector::path_layer::PathArt;
    let mut p = Project::new("t", 40, 30, 24);
    let mut clip = p.scenes[0].clone();
    let corners = [Vec2::new(8.0, 6.0), Vec2::new(32.0, 6.0), Vec2::new(32.0, 22.0), Vec2::new(8.0, 22.0)];
    let art = PathArt {
        shape: VectorShape {
            subpaths: vec![Subpath::polygon(&corners)],
            fill: Paint::of_gradient(fill),
            stroke: Paint::of_gradient(stroke),
            stroke_width: 2.0,
            ..VectorShape::default()
        },
        ..PathArt::default()
    };
    let l = p.new_path_layer("Shape", art);
    let mut row = p.new_animation_layer("Shapes");
    row.drawings[0].layers = vec![l];
    clip.layers = vec![row];
    (p, clip)
}

/// The fill and the stroke of the first path layer of `p`'s first scene's first drawing.
fn path_paints(p: &Project) -> (Paint, Paint) {
    let d = &p.scenes[0].layers[0].drawings[0];
    let shape = &d.layers.iter().find_map(|l| l.path.as_ref()).unwrap().shape;
    (shape.fill.clone(), shape.stroke.clone())
}

#[test]
fn path_layer_gradients_of_ours_come_back_the_same_across_their_paths() {
    // a linear fill corner to corner and a radial stroke from the middle to a corner (as new
    // gradients start), their stops at whole steps (8 bits a part, places over 4096)
    let c = |r: f32, g: f32, b: f32| Rgba::new(r / 255.0, g / 255.0, b / 255.0, 1.0);
    let fill = Gradient {
        kind: GradientKind::Linear,
        stops: vec![
            Stop { colour: c(255.0, 0.0, 51.0), at: 0.0 },
            Stop { colour: c(0.0, 153.0, 255.0), at: 0.25 },
            Stop { colour: c(255.0, 255.0, 255.0), at: 1.0 },
        ],
        start: Vec2::new(8.0, 6.0),
        end: Vec2::new(32.0, 22.0),
    };
    let stroke = Gradient {
        kind: GradientKind::Radial,
        stops: vec![Stop { colour: c(0.0, 0.0, 0.0), at: 0.0 }, Stop { colour: c(255.0, 102.0, 0.0), at: 1.0 }],
        start: Vec2::new(20.0, 14.0),
        end: Vec2::new(32.0, 22.0),
    };
    let (p, clip) = path_scene(&fill, &stroke);
    let composite = drawn(&p, &clip, 1);
    let bytes = frame_psd(&clip, src_of(&p), 1, (40, 30), PsdSettings::default(), &composite, "Test", 2048).unwrap();
    let (q, _) = import(&bytes, PsdOptions::default());
    let (f, s) = path_paints(&q);
    let same = |back: Option<Gradient>, want: &Gradient| {
        let back = back.unwrap();
        assert_eq!((back.kind, back.stops.len()), (want.kind, want.stops.len()));
        for (a, b) in back.stops.iter().zip(&want.stops) {
            let d =
                [a.colour.r - b.colour.r, a.colour.g - b.colour.g, a.colour.b - b.colour.b, a.colour.a - b.colour.a];
            assert!(d.iter().all(|v| v.abs() < 1e-6) && a.at == b.at, "{a:?} {b:?}");
        }
        assert!((back.start - want.start).length() < 1e-3, "{:?} {:?}", back.start, want.start);
        assert!((back.end - want.end).length() < 1e-3, "{:?} {:?}", back.end, want.end);
    };
    same(f.gradient(), &fill);
    same(s.gradient(), &stroke);
    // drawn as the file's own picture, within a level
    let ours = drawn(&q, &q.scenes[0], 1);
    let merged = Psd::read(&bytes).unwrap().merged_pixels().unwrap().unwrap();
    let (max, mean) = difference(&ours, &merged);
    assert!(max <= 1 && mean < 0.2, "max {max} mean {mean}");
}

#[test]
fn a_gradient_comes_back_through_the_middle_of_its_path_opaque_and_within_its_reach() {
    // a linear fill a quarter of the way along the top edge, half-clear at its end; a radial
    // stroke reaching past the path's corner
    let fill = Gradient {
        kind: GradientKind::Linear,
        stops: vec![
            Stop { colour: Rgba::new(1.0, 0.0, 0.0, 1.0), at: 0.0 },
            Stop { colour: Rgba::new(0.0, 0.0, 1.0, 0.5), at: 1.0 },
        ],
        start: Vec2::new(8.0, 6.0),
        end: Vec2::new(14.0, 6.0),
    };
    let stroke = Gradient {
        kind: GradientKind::Radial,
        start: Vec2::new(20.0, 14.0),
        end: Vec2::new(44.0, 14.0),
        ..fill.clone()
    };
    let (p, clip) = path_scene(&fill, &stroke);
    let bytes =
        frame_psd(&clip, src_of(&p), 1, (40, 30), PsdSettings::default(), &drawn(&p, &clip, 1), "Test", 2048).unwrap();
    let (q, _) = import(&bytes, PsdOptions::default());
    let (f, s) = path_paints(&q);
    // the line kept its length and turn but runs through the middle of the path (the file keeps no
    // offset); every stop opaque (the opacity stops aren't read back)
    let f = f.gradient().unwrap();
    assert!((f.start - Vec2::new(17.0, 14.0)).length() < 1e-3 && (f.end - Vec2::new(23.0, 14.0)).length() < 1e-3);
    assert_eq!(f.stops.iter().map(|s| s.colour.a).collect::<Vec<_>>(), [1.0, 1.0]);
    // 24 long from the middle, twice the path's reach along it (12): cut to the reach
    let s = s.gradient().unwrap();
    assert_eq!(s.kind, GradientKind::Radial);
    assert!((s.start - Vec2::new(20.0, 14.0)).length() < 1e-3 && (s.end - Vec2::new(32.0, 14.0)).length() < 1e-3);
}
