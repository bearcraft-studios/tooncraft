use tooncraft_engine::colour::Rgba;
use tooncraft_engine::easing::EaseKind;
use tooncraft_engine::keyframes::KeyValue;
use tooncraft_engine::project::Project;
use tooncraft_engine::symbol::TIME;

use super::*;
use crate::editor::Viewport;

fn editor() -> Editor {
    let mut p = Project::new("m", 40, 20, 24);
    p.scenes[0].layers[0].drawings[0].length = 30;
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e
}

#[test]
fn the_play_cursors_menu_sets_and_deletes_markers_and_the_loops_bounds() {
    let mut e = editor();
    e.go_to_frame(4);
    let menu = e.cursor_menu();
    assert_eq!(
        (menu.start.as_str(), menu.marker.as_str(), menu.end.as_str()),
        ("Start Loop", "Set Marker", "End Loop")
    );
    // Set Marker: a one-frame marker on frame 4, the accent's colour at full strength (#7EC1D2 as
    // the screen shows it; the light theme's #016EFA), its info to open
    assert_eq!(e.cursor_action(CursorAction::Marker), Some(0));
    let m = &e.markers()[0];
    assert_eq!((m.start, m.end, m.own_colour, m.colour), (4, 4, false, 0x7EC1D2));
    assert_eq!(e.timeline().markers.len(), 1);
    assert_eq!(e.cursor_menu().marker, "Delete Marker");
    // Delete Marker: gone; each one undo step
    assert_eq!(e.cursor_action(CursorAction::Marker), None);
    assert!(e.markers().is_empty());
    assert!(e.undo());
    assert_eq!(e.markers().len(), 1);
    // the loop: starting at 4, then Reset Start; an end before the start lets the start go
    e.cursor_action(CursorAction::Start);
    assert!(e.looping.enabled && e.looping.start == Some(4));
    assert_eq!(e.cursor_menu().start, "Reset Start");
    e.cursor_action(CursorAction::Start);
    assert_eq!(e.looping.start, None);
    e.cursor_action(CursorAction::Start);
    e.go_to_frame(2);
    e.cursor_action(CursorAction::End);
    assert_eq!((e.looping.start, e.looping.end), (None, Some(2)));
}

#[test]
fn a_markers_info_moves_stretches_colours_and_names_it_without_overlaps() {
    let mut e = editor();
    e.go_to_frame(3);
    e.cursor_action(CursorAction::Marker);
    e.go_to_frame(10);
    e.cursor_action(CursorAction::Marker);
    // the first stretched to 3–7, then moved to 5 keeping its length (5–9)
    assert!(e.edit_marker(0, MarkerEdit::To { frame: 7 }));
    assert!(e.edit_marker(0, MarkerEdit::From { frame: 5 }));
    assert_eq!((e.markers()[0].start, e.markers()[0].end), (5, 9));
    // onto the other marker's frame: refused; a To before From stays at From
    assert!(!e.edit_marker(0, MarkerEdit::To { frame: 10 }));
    assert!(e.edit_marker(0, MarkerEdit::To { frame: 2 }));
    assert_eq!((e.markers()[0].start, e.markers()[0].end), (5, 5));
    assert!(!e.edit_marker(0, MarkerEdit::From { frame: 10 }));
    // colour, loop, comment; sorted by first frame whatever the order made
    assert!(e.edit_marker(1, MarkerEdit::From { frame: 1 }));
    assert!(e.edit_marker(0, MarkerEdit::Colour { colour: Some(0xFF8000) }));
    assert!(e.edit_marker(0, MarkerEdit::Looped { on: true }));
    assert!(e.edit_marker(0, MarkerEdit::Comment { text: "jump".into() }));
    let shown: Vec<(u32, u32, &str)> = e.markers().iter().map(|m| (m.index, m.start, "")).collect();
    assert_eq!(shown, [(1, 1, ""), (0, 5, "")]);
    let m = e.markers()[1].clone();
    assert_eq!((m.colour, m.own_colour, m.looped, m.comment.as_str()), (0xFF8000, true, true, "jump"));
    // nothing changed: no step
    assert!(!e.edit_marker(0, MarkerEdit::Looped { on: true }));
    assert!(e.edit_marker(0, MarkerEdit::Delete));
    assert_eq!(e.markers().len(), 1);
}

#[test]
fn select_from_markers_keys_the_symbols_time_to_play_the_marker() {
    let mut e = editor();
    assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
    // no markers in the clip: no row; one 3–7 marker there: the row and the picker
    assert!(!e.symbol_card().unwrap().markers);
    let clip = e.project.symbols[0].clip.id;
    let marker =
        tooncraft_engine::markers::FrameMarker { start: 3, end: 7, comment: "walk".into(), ..FrameMarker::at(3) };
    e.project.symbols.iter_mut().find(|s| s.clip.id == clip).unwrap().clip.markers.push(marker);
    assert!(e.symbol_card().unwrap().markers);
    let picker = e.marker_picker();
    assert_eq!((picker.len(), picker[0].comment.as_str(), picker[0].start), (1, "walk", 3));
    // the search field keeps those whose comment holds it, any case
    assert_eq!(e.marker_picker_matching("WAL").len(), 1);
    assert!(e.marker_picker_matching("run").is_empty());
    assert_eq!(e.marker_picker_matching("  ").len(), 1);
    // its cell: the clip at frame 3, cut to the 80 × 100 cell
    let cell = e.marker_thumbnail(0, 80, 100).unwrap();
    assert_eq!((cell.width, cell.height, cell.pixels.len()), (80, 100, 80 * 100 * 4));
    assert!(e.marker_thumbnail(5, 80, 100).is_none());
    // picked at frame 2 (frame 1 of the symbol's drawing, which starts at 1): 3 there, 7 at frame 6
    e.go_to_frame(2);
    assert!(e.pick_marker(0));
    let l = &e.current_drawing().unwrap().layers[0];
    let keys: Vec<(i64, i64, EaseKind)> = l
        .keyframes
        .channel(TIME)
        .unwrap()
        .keys
        .iter()
        .map(|k| (k.frame, if let KeyValue::Int(v) = k.value { v } else { -1 }, k.easing.kind))
        .collect();
    assert_eq!(keys, [(1, 3, EaseKind::Linear), (5, 7, EaseKind::Hold)]);
    // the Time card reads it: 5 at frame 4 (half way), 7 from frame 6
    e.go_to_frame(4);
    assert_eq!(e.symbol_card().unwrap().time, 5);
    e.go_to_frame(8);
    assert_eq!(e.symbol_card().unwrap().time, 7);
    assert!(e.undo());
    assert!(e.current_drawing().unwrap().layers[0].keyframes.channel(TIME).is_none_or(|c| c.keys.is_empty()));
}

#[test]
fn a_looped_marker_picked_for_a_symbol_plays_round_and_round_in_every_loop_mode() {
    let mut e = editor();
    assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
    let clip = e.project.symbols[0].clip.id;
    let marker = tooncraft_engine::markers::FrameMarker { end: 7, looped: true, ..FrameMarker::at(3) };
    e.project.symbols.iter_mut().find(|s| s.clip.id == clip).unwrap().clip.markers.push(marker);
    // picked at frame 2: 3 there, 7 at frame 6, looping back over the stretch
    e.go_to_frame(2);
    assert!(e.pick_marker(0));
    // Don't Loop, Normal, Boomerang: the marker's frames come round again to the drawing's end in
    // each (the symbol's clip is 30 frames long), on the canvas as on the Time card
    for (mode, name) in crate::editor::symbols::LOOP_MODES.iter().enumerate() {
        e.set_symbol_loop(mode);
        assert_eq!(e.symbol_card().unwrap().loop_label, *name);
        let (mut shown, mut card) = (Vec::new(), Vec::new());
        for frame in 1..=30u32 {
            e.go_to_frame(frame);
            card.push(e.symbol_card().unwrap().time);
            let l = &e.current_drawing().unwrap().layers[0];
            let (u, s) = (l.symbol.as_ref().unwrap(), e.project.symbol(clip).unwrap());
            let rate = e.project.scenes[0].rate();
            shown.push(u.frame_at(&l.keyframes, i64::from(frame) - 1, rate, s.clip.rate(), s.clip.length()));
        }
        let want: Vec<u32> = std::iter::once(3).chain((0..29).map(|j| 3 + j % 5)).collect();
        assert_eq!(shown, want, "{name}");
        assert_eq!(card, want, "{name}");
    }
}

#[test]
fn a_markers_colour_well_edits_it_through_the_picker_in_one_undo_step() {
    let mut e = editor();
    e.go_to_frame(3);
    e.cursor_action(CursorAction::Marker);
    // the well opens on the accent; the picker's colours go to the marker (alpha dropped)
    assert!(e.edit_marker_colour(0));
    assert!(!e.edit_marker_colour(4));
    assert_eq!(e.colour().rgb_hex(), 0x7EC1D2);
    e.set_colour(Rgba::from_rgb_hex(0xFF0000).with_alpha(0.5));
    e.set_colour(Rgba::from_rgb_hex(0x00FF00));
    e.set_colour_hsv(240.0, 1.0, 1.0);
    let m = e.markers()[0].clone();
    assert_eq!((m.colour, m.own_colour), (0x0000FF, true));
    // closing the picker gives the brush its colour back; the drag was one undo step
    e.colour_picker_closed();
    assert_ne!(e.colour().rgb_hex(), 0x0000FF);
    assert!(e.undo());
    assert!(!e.markers()[0].own_colour);
    assert_eq!(e.markers()[0].colour, 0x7EC1D2);
}

#[test]
fn the_ruler_strip_follows_the_scenes_markers() {
    let mut e = editor();
    e.go_to_frame(3);
    e.cursor_action(CursorAction::Marker);
    e.go_to_frame(6);
    e.cursor_action(CursorAction::Marker);
    assert!(e.edit_marker(1, MarkerEdit::To { frame: 8 }));
    let strip = e.marker_strip(80.0, 0.0, 900.0, vec![20.0, 20.0]);
    assert_eq!(strip.len(), 2);
    // the pin on frame 3's left edge (161), the bracket of 6–8 from 401 to 641
    assert_eq!(strip[0].outline[6], 161.0);
    assert_eq!((strip[1].pill.x, strip[1].pill.right()), (401.0, 641.0));
    assert_eq!(strip[1].index, 1);
}

/// A `w` × `h` project whose one row holds a symbol of `n` one-frame drawings (the mouths a face's
/// symbol swaps between: a block of its own on each), a marker on each, the symbol layer selected
/// for 48 frames.
fn mouths(w: u32, h: u32, n: u32) -> Editor {
    let mut p = Project::new("m", w, h, 24);
    p.scenes[0].layers[0].drawings[0].length = 48;
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 1200.0, height: 800.0, density: 1.0, insets: [0.0; 4] });
    assert!(e.create_symbol_from_drawing(0, e.current_drawing_id().unwrap()));
    let drawings: Vec<_> = (0..n)
        .map(|k| {
            let mut d = e.project.new_drawing(k + 1, 1);
            paint(&mut d, k);
            d
        })
        .collect();
    let s = &mut e.project.symbols[0];
    s.clip.layers[0].drawings = drawings;
    s.clip.markers = (1..=n).map(|f| FrameMarker { comment: format!("mouth {f}"), ..FrameMarker::at(f) }).collect();
    e
}

/// Paints mouth `k` on drawing `d`: a black block, lower and wider for each next one.
fn paint(d: &mut tooncraft_engine::project::Drawing, k: u32) {
    let px = &mut d.layers[0].pixels;
    let (w, h) = (px.width(), px.height());
    let (bw, bh) = (w / 4 + k * w / 40, h / 10 + k * h / 60);
    let (x, y) = ((w - bw) / 2, h / 2 + k * h / 50);
    px.paste(x as i32, y as i32, bw, bh, &[0, 0, 0, 255].repeat((bw * bh) as usize));
}

/// The picker as the interfaces keep it: each cell's picture by marker, with the version it was
/// made at, and how many were made.
#[derive(Default)]
struct Cells {
    made: usize,
    pictures: std::collections::HashMap<u32, (u64, crate::Thumbnail)>,
}

impl Cells {
    /// One frame of the picker showing: a cell's picture made again where the version moved on.
    fn show(&mut self, e: &Editor) {
        let v = e.marker_picker_version();
        for m in e.marker_picker() {
            if self.pictures.get(&m.index).is_none_or(|(at, _)| *at != v) {
                self.pictures.insert(m.index, (v, e.marker_thumbnail(m.index, 151, 151).unwrap()));
                self.made += 1;
            }
        }
    }

    fn pixels(&self, index: u32) -> Vec<u8> {
        self.pictures[&index].1.pixels.clone()
    }
}

#[test]
fn the_pickers_pictures_are_made_again_only_when_the_symbols_clip_changes() {
    let mut e = mouths(400, 300, 6);
    assert_eq!(e.marker_picker().len(), 6);
    let mut cells = Cells::default();
    cells.show(&e);
    assert_eq!(cells.made, 6);
    // each frame played, as the interfaces draw while it plays: the scene's revision moves on each
    // frame (what the pictures were keyed on), the symbol's clip doesn't
    let revision = e.revision();
    e.play_pause(0.0);
    for f in 1..=48 {
        e.tick(f64::from(f) / 24.0);
        cells.show(&e);
    }
    e.play_pause(2.0);
    assert_ne!(e.revision(), revision);
    for f in [1, 30, 48, 12] {
        e.go_to_frame(f);
        cells.show(&e);
    }
    assert_eq!(cells.made, 6, "playback and frames gone to make no picture again");
    // a pick keys the symbol layer's Time in the scene, and its undo takes it back: no picture
    e.go_to_frame(1);
    assert!(e.pick_marker(2));
    cells.show(&e);
    assert!(e.undo());
    cells.show(&e);
    assert_eq!(cells.made, 6, "picks and undos outside the clip make none");
    // a mouth painted again inside the symbol: all made again, its own showing the change
    let before = cells.pixels(3);
    let d = &mut e.project.symbols[0].clip.layers[0].drawings[3];
    d.layers[0].pixels.paste(0, 0, 400, 150, &[255, 0, 0, 255].repeat(400 * 150));
    cells.show(&e);
    assert_eq!(cells.made, 12);
    assert_ne!(cells.pixels(3), before);
    // a marker moved to another frame, the clip's row hidden, the symbol's size: each again
    e.project.symbols[0].clip.markers[0].start = 2;
    cells.show(&e);
    assert_eq!(cells.made, 18);
    assert_eq!(cells.pixels(0), cells.pixels(1), "marker 1 now shows mouth 2, as marker 2 does");
    e.project.symbols[0].clip.layers[0].visible = false;
    cells.show(&e);
    assert_eq!(cells.made, 24);
    e.project.symbols[0].width = 200;
    cells.show(&e);
    assert_eq!(cells.made, 30);
    // no symbol layer selected: none, and no version
    e.project.scenes[0].layers[0].drawings[0].layers[0].symbol = None;
    assert!(e.marker_picker().is_empty());
    assert_eq!(e.marker_picker_version(), 0);
}

#[test]
fn a_cells_picture_drawn_at_its_size_matches_the_one_cut_from_the_large_picture() {
    let e = mouths(400, 300, 3);
    let clip = e.project.symbols[0].clip.id;
    for (m, (w, h)) in [(0u32, (151u32, 151u32)), (2, (80, 100)), (1, (300, 60))] {
        let new = e.marker_thumbnail(m, w, h).unwrap();
        let (sw, sh, rgba) = tooncraft_engine::projfile::symbol_thumbnail_at(&e.project, clip, m + 1).unwrap();
        let old = crate::library::cover(sw, sh, &rgba, w, h);
        assert_eq!((new.width, new.height, new.pixels.len()), (w, h, old.len()));
        let off: u64 = new.pixels.iter().zip(&old).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        let mean = off as f64 / old.len() as f64;
        // the blocks' edges fall a little differently; nothing else
        assert!(mean < 3.0, "marker {m} at {w} × {h}: {mean:.2} a channel apart");
        assert!(new.pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255), "the mouth shows");
    }
}

/// Times the picker on a 1920 × 1080 face with eight mouths (as a tester's): what each frame cost
/// while it played before (every cell's picture made again, at the file thumbnail's 600 pixels,
/// then cut down), and what it costs now (the version alone), and a picture made at the cell's
/// size against one cut from the large picture.
#[test]
fn while_the_picker_shows_a_played_frame_costs_its_version_not_its_pictures() {
    let e = mouths(1920, 1080, 8);
    let clip = e.project.symbols[0].clip.id;
    let started = std::time::Instant::now();
    for m in 0..8 {
        let (sw, sh, rgba) = tooncraft_engine::projfile::symbol_thumbnail_at(&e.project, clip, m + 1).unwrap();
        std::hint::black_box(crate::library::cover(sw, sh, &rgba, 151, 151));
    }
    let large = started.elapsed().as_secs_f64() * 1000.0 / 8.0;
    let started = std::time::Instant::now();
    for m in 0..8 {
        std::hint::black_box(e.marker_thumbnail(m, 151, 151).unwrap());
    }
    let own = started.elapsed().as_secs_f64() * 1000.0 / 8.0;
    let runs = 200;
    let started = std::time::Instant::now();
    for _ in 0..runs {
        std::hint::black_box(e.marker_picker_version());
    }
    let version = started.elapsed().as_secs_f64() * 1000.0 / f64::from(runs);
    let (before, now) = (8.0 * large, version);
    eprintln!(
        "marker picker, 8 mouths of 1920 × 1080: a picture {large:.2} ms cut from 600 px, {own:.2} ms at 151 px; \
         a played frame {before:.1} ms before, {now:.4} ms now (the version)"
    );
    // a played frame: the version only, at least a hundred times cheaper than remaking the cells
    assert!(now * 100.0 < before, "{now:.4} ms against {before:.1} ms");
    assert!(now < 2.0, "the version alone {now:.3} ms");
    // a picture at its own size: well under the large one's cost (it draws about a fifth of the
    // pixels; those a mouth covers alone in either, so what the two share weighs more)
    assert!(own < large * 0.85, "{own:.2} ms at 151 px against {large:.2} ms");
}
