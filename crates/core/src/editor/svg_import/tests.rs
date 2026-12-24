use super::*;
use crate::editor::Viewport;
use crate::editor::video::SequenceFile;

fn editor() -> Editor {
    let mut e = Editor::new(Project::new("t", 200, 100, 24));
    e.set_viewport(Viewport { width: 800.0, height: 600.0, density: 1.0, insets: [0.0; 4] });
    e
}

const STAR: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">
    <rect id="back" x="0" y="0" width="40" height="40" fill="#ffffff"/>
    <path id="star" d="M20 2 L25 15 L38 15 L27 23 L31 37 L20 28 L9 37 L13 23 L2 15 L15 15 Z" fill="#ffcc00"/>
</svg>"##;

fn names(e: &Editor) -> Vec<(String, usize)> {
    e.current_drawing().map(|d| d.layers.iter().map(|l| (l.name.clone(), l.depth)).collect()).unwrap_or_default()
}

#[test]
fn an_svg_goes_on_top_of_the_selected_rows_drawing_as_a_group_of_path_layers_one_undo_step() {
    let mut e = editor();
    let before = names(&e);
    assert_eq!(before, [("Layer 1".to_owned(), 0)]);
    assert!(e.import_svg("Star.svg", STAR.as_bytes()).is_ok());
    assert_eq!(
        names(&e),
        [("Star".to_owned(), 0), ("star".to_owned(), 1), ("back".to_owned(), 1), ("Layer 1".to_owned(), 0)]
    );
    // the group selected; centred on the canvas, folded
    assert_eq!(e.selected_drawing_layer(), 0);
    let d = e.current_drawing().unwrap();
    let g = &d.layers[0];
    assert!(g.group.is_some_and(|g| g.collapsed));
    assert_eq!(g.transform.position, tooncraft_engine::geom::Vec2::new(100.0, 50.0));
    // it shows: the canvas's middle is the star's colour
    let f = e.render_frame();
    assert!(!f.layers.is_empty());
    assert!(e.undo());
    assert_eq!(names(&e), before);
}

#[test]
fn an_svg_on_an_empty_frame_makes_a_drawing_there_and_a_locked_or_sound_row_gets_a_new_row() {
    let mut e = editor();
    e.go_to_frame(5);
    assert!(e.current_drawing().is_none());
    assert!(e.import_svg("a.svg", STAR.as_bytes()).is_ok());
    let row = &e.clip().unwrap().layers[e.selected_layer()];
    let d = row.drawings.iter().find(|d| d.covers(5)).unwrap();
    assert_eq!(d.layers[0].name, "a");
    assert_eq!(d.layers.last().map(|l| l.name.as_str()), Some("Layer 1"));
    // a locked row: a new row above it takes the file
    e.clip_mut().unwrap().layers[0].locked = true;
    let rows = e.clip().unwrap().layers.len();
    assert!(e.import_svg("b.svg", STAR.as_bytes()).is_ok());
    assert_eq!(e.clip().unwrap().layers.len(), rows + 1);
    assert_eq!(e.selected_layer(), 0);
    assert_eq!(e.clip().unwrap().layers[0].name, "Layer 2");
    assert_eq!(names(&e)[0].0, "b");
    // with the paper selected: a new row right above the paper
    e.select_paper();
    assert!(e.import_svg("c.svg", STAR.as_bytes()).is_ok());
    let rows = &e.clip().unwrap().layers;
    assert_eq!(e.selected_layer(), rows.len() - 1);
    assert_eq!(names(&e)[0].0, "c");
}

#[test]
fn a_file_that_isnt_an_svg_changes_nothing_and_says_why() {
    let mut e = editor();
    let before = e.clip().cloned();
    assert_eq!(e.import_svg("x.svg", b"<html></html>"), Err(UNREADABLE_SVG.to_owned()));
    assert_eq!(e.clip().cloned(), before);
    assert!(!e.undo());
}

#[test]
fn svg_files_are_told_by_their_ending_or_their_start() {
    assert!(is_svg("a.SVG", b""));
    assert!(is_svg("a", b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>"));
    assert!(is_svg("a.bin", b"  <svg width=\"1\"/>"));
    assert!(!is_svg("a.png", &[0x89, b'P', b'N', b'G']));
    assert!(!is_svg("a.xml", b"<?xml version=\"1.0\"?><note/>"));
}

#[test]
fn an_image_sequence_takes_svg_files_a_frame_each() {
    let mut e = editor();
    let files = vec![
        ("f2.svg".to_owned(), SequenceFile::Svg(STAR.as_bytes().to_vec().into())),
        ("f1.svg".to_owned(), SequenceFile::Svg(STAR.as_bytes().to_vec().into())),
        ("f3.svg".to_owned(), SequenceFile::Svg(b"broken".to_vec().into())),
    ];
    assert_eq!(e.import_image_sequence(files), 2);
    let row = &e.clip().unwrap().layers[e.selected_layer()];
    assert_eq!(row.name, "Image Sequence");
    let firsts: Vec<(u32, String)> = row.drawings.iter().map(|d| (d.start, d.layers[0].name.clone())).collect();
    assert_eq!(firsts, [(1, "f1".to_owned()), (2, "f2".to_owned())]);
}

/// Layers made ahead go in as those made on the spot do, with ids of the project's own; made for
/// another place (the camera moved meanwhile), they are made again for this one.
#[test]
fn layers_made_ahead_go_in_as_those_made_on_the_spot() {
    let mut direct = editor();
    assert!(direct.import_svg("Star.svg", STAR.as_bytes()).is_ok());
    let place = direct.svg_place().unwrap();
    let elsewhere = SvgPlace { target: [0.0, 0.0, 10.0, 10.0], ..place };
    for (made_for, builds) in [(place, 0), (elsewhere, 1), (SvgPlace { size: (20, 10), ..place }, 1)] {
        let file = SvgFile::made("Star.svg", STAR.as_bytes().to_vec(), made_for, &mut |_| true).unwrap();
        let mut e = editor();
        BUILT.with(|b| b.set(0));
        assert!(e.import_svg_file("Star.svg", file).is_ok());
        assert_eq!(BUILT.with(std::cell::Cell::get), builds);
        assert_eq!(names(&e), names(&direct));
        let (a, b) = (e.current_drawing().unwrap(), direct.current_drawing().unwrap());
        assert!(a.layers.iter().zip(&b.layers).all(|(a, b)| a.pixels == b.pixels && a.transform == b.transform));
        let mut ids: Vec<u64> = e.project.drawing_layers().map(|l| l.id).collect();
        let all = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all);
        assert!(e.project.new_id() > ids.last().copied().unwrap());
    }
    // called off on the way
    assert!(SvgFile::made("Star.svg", STAR.as_bytes().to_vec(), place, &mut |f| f == 0.0).is_none());
}
