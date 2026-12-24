use tooncraft_engine::project::Project;

use super::*;
use crate::editor::Viewport;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// An editor on a 40 × 20 canvas: "Top" with drawings over frames 1–4 (red at x 0–9) and the row
/// under it, "Under", with one over frames 3–6 (blue at x 20–29), Top selected.
fn editor() -> Editor {
    let mut p = Project::new("m", 40, 20, 24);
    let mut top = p.new_animation_layer("Top");
    let mut d = p.new_drawing(1, 4);
    d.layers[0].pixels.paste(0, 0, 10, 20, &RED.repeat(200));
    top.drawings = vec![d];
    let mut under = p.new_animation_layer("Under");
    let mut d = p.new_drawing(3, 4);
    d.layers[0].pixels.paste(20, 0, 10, 20, &BLUE.repeat(200));
    under.drawings = vec![d];
    p.scenes[0].layers = vec![top, under];
    let mut e = Editor::new(p);
    e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
    e
}

fn spans(e: &Editor) -> Vec<(u32, u32, usize)> {
    e.clip().unwrap().layers[0].drawings.iter().map(|d| (d.start, d.end(), d.layers.len())).collect()
}

#[test]
fn merge_down_cuts_the_drawings_where_their_cover_changes_and_keeps_both_layers() {
    let mut e = editor();
    assert!(e.can_merge_rows_down(0) && !e.can_merge_rows_down(1));
    // Separate if Animated, nothing animated, not vector: 1–2 Top's copy, 3–4 one picture, 5–6 Under's copy
    assert!(e.merge_rows_down(0));
    let c = e.clip().unwrap();
    assert_eq!(c.layers.len(), 1);
    let row = &c.layers[0];
    assert_eq!((row.name.as_str(), row.opacity, row.blend.is_pass_through(), e.layer), ("Top", 1.0, true, 0));
    assert_eq!(spans(&e), [(1, 2, 1), (3, 4, 1), (5, 6, 1)]);
    let both = &row.drawings[1].layers[0];
    assert_eq!((both.name.as_str(), both.pixels.pixel(5, 5), both.pixels.pixel(25, 5)), ("Layer 1", RED, BLUE));
    assert_eq!(row.drawings[2].layers[0].pixels.pixel(25, 5), BLUE);
    assert_eq!(row.drawings[2].layers[0].pixels.pixel(5, 5)[3], 0);
    // one undo step
    assert!(e.undo());
    assert_eq!(e.clip().unwrap().layers.len(), 2);
    // Separate: both drawings' layers over 3–4, the upper's on top, new ids
    e.set_merge_behaviour(0);
    assert!(e.merge_rows_down(0));
    assert_eq!(spans(&e), [(1, 2, 1), (3, 4, 2), (5, 6, 1)]);
    let d = e.clip().unwrap().layers[0].drawings[1].clone();
    assert_eq!((d.layers[0].pixels.pixel(5, 5), d.layers[1].pixels.pixel(25, 5)), (RED, BLUE));
    assert!(e.undo());
    let old: Vec<u64> = e
        .clip()
        .unwrap()
        .layers
        .iter()
        .flat_map(|r| r.drawings.iter().flat_map(|d| d.layers.iter().map(|l| l.id)))
        .collect();
    assert!(d.layers.iter().all(|l| !old.contains(&l.id)));
    // an upper row at half opacity forces pictures whatever the setting
    e.set_merge_behaviour(0);
    e.clip_mut().unwrap().layers[0].opacity = 0.5;
    assert!(e.merge_rows_down(0));
    assert_eq!(spans(&e), [(1, 2, 1), (3, 4, 1), (5, 6, 1)]);
    let mid = &e.clip().unwrap().layers[0].drawings[1].layers[0];
    assert_eq!(mid.pixels.pixel(5, 5), [128, 0, 0, 128]);
}

#[test]
fn an_animated_drawing_cut_at_its_start_becomes_a_picture_a_frame() {
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::keyframes::{KeyValue, POINT, POSITION};
    let mut e = editor();
    // Top gets a second drawing over 7–8; Under's layer moves right 1 pixel a frame (frames 3–6)
    let late = e.project.new_drawing(7, 2);
    e.clip_mut().unwrap().layers[0].drawings.push(late);
    {
        let l = &mut e.clip_mut().unwrap().layers[1].drawings[0].layers[0];
        let c = l.keyframes.channel_mut(POSITION, POINT).unwrap();
        for (f, x) in [(0, 0.0), (3, 3.0)] {
            c.set(
                f,
                KeyValue::Point { at: Vec2::new(x, 0.0), inward: Vec2::ZERO, outward: Vec2::ZERO },
                &Easing::default(),
            );
        }
    }
    // 3–4 both, Under started at 3 there (not cut): animated, Separate if Animated: separate layers;
    // 5–6 Under alone, cut at its start, keyed later: one picture a frame; 7–8 Top's copy
    assert!(e.merge_rows_down(0));
    assert_eq!(spans(&e), [(1, 2, 1), (3, 4, 2), (5, 5, 1), (6, 6, 1), (7, 8, 1)]);
    let row = &e.clip().unwrap().layers[0];
    // frame 5's picture: Under moved 2 to the right (blue from x 22)
    assert_eq!(
        (row.drawings[2].layers[0].pixels.pixel(21, 5)[3], row.drawings[2].layers[0].pixels.pixel(22, 5)),
        (0, BLUE)
    );
    assert_eq!(row.drawings[3].layers[0].pixels.pixel(23, 5), BLUE);
}

#[test]
fn what_is_left_once_one_row_runs_out_is_copied_as_it_is() {
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::keyframes::{KeyValue, POINT, POSITION};
    let mut e = editor();
    {
        let l = &mut e.clip_mut().unwrap().layers[1].drawings[0].layers[0];
        let c = l.keyframes.channel_mut(POSITION, POINT).unwrap();
        for (f, x) in [(0, 0.0), (3, 3.0)] {
            c.set(
                f,
                KeyValue::Point { at: Vec2::new(x, 0.0), inward: Vec2::ZERO, outward: Vec2::ZERO },
                &Easing::default(),
            );
        }
    }
    // Top runs out after 4: Under's 5–6 is a plain copy, its keys with it (no picture a frame)
    assert!(e.merge_rows_down(0));
    assert_eq!(spans(&e), [(1, 2, 1), (3, 4, 2), (5, 6, 1)]);
    let copied = &e.clip().unwrap().layers[0].drawings[2].layers[0];
    assert!(copied.keyframes.channel(POSITION).is_some_and(|c| c.keys.len() == 2));
}

/// Merged pictures show a symbol at the frame of its clip that is seen there, as the canvas does:
/// not the one shown last, nor (in a group, whose rows keep a time of their own) another's.
#[test]
fn a_merged_picture_shows_the_symbols_frame_seen_at_its_first_frame() {
    use tooncraft_engine::geom::Vec2;
    for grouped in [false, true] {
        let mut p = Project::new("m", 40, 20, 24);
        // the clip: one pixel, a place further right on each of its six frames
        let mut inner = p.new_animation_layer("Inner");
        inner.drawings = (0..6u32)
            .map(|k| {
                let mut d = p.new_drawing(k + 1, 1);
                d.layers[0].pixels.paste(k.cast_signed(), 0, 1, 1, &RED);
                d
            })
            .collect();
        let clip = p.new_symbol("S", (40, 20), 24, vec![inner]);
        let mut top = p.new_animation_layer("Top");
        let mut d = p.new_drawing(1, 6);
        d.layers = vec![p.new_symbol_layer("Layer 1", clip, Vec2::ZERO)];
        top.drawings = vec![d];
        // seen from frame 1; the row under it starts at 3, where the merged picture does
        let mut under = p.new_animation_layer("Under");
        let mut d = p.new_drawing(3, 4);
        d.layers[0].pixels.paste(20, 0, 10, 20, &BLUE.repeat(200));
        under.drawings = vec![d];
        let mut rows = vec![top, under];
        if grouped {
            // the group gone from the scene after its frame 2: its rows show nothing then
            let mut group = p.new_row_group("Group");
            group.group = Some(tooncraft_engine::groups::Group { end: Some(2), looping: None, ..Default::default() });
            rows.iter_mut().for_each(|r| r.depth = 1);
            rows.insert(0, group);
        }
        p.scenes[0].layers = rows;
        p.scenes[0].settle_groups();
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        let at = usize::from(grouped);
        assert!(e.merge_rows_down(at));
        let row = &e.clip().unwrap().layers[at];
        let both = &row.drawings[1];
        assert_eq!((both.start, both.end(), both.layers.len()), (3, 6, 1));
        let red: Vec<u32> = (0..8).filter(|&x| both.layers[0].pixels.pixel(x, 0) == RED).collect();
        assert_eq!((red, both.layers[0].pixels.pixel(25, 5)), (vec![2], BLUE), "in a group: {grouped}");
    }
}

/// A symbol whose drawing the merge cuts at its start plays on from where it was, alone or beside
/// the other row's layers, its Time keyed or not: every frame shows what it did before.
#[test]
fn a_symbol_cut_by_the_merge_plays_on_from_where_it_was() {
    use tooncraft_engine::easing::Easing;
    use tooncraft_engine::geom::Vec2;
    use tooncraft_engine::keyframes::{INT, KeyValue};
    use tooncraft_engine::symbol::TIME;
    for keyed in [false, true] {
        let mut p = Project::new("m", 40, 20, 24);
        let mut inner = p.new_animation_layer("Inner");
        inner.drawings = (0..6u32)
            .map(|k| {
                let mut d = p.new_drawing(k + 1, 1);
                d.layers[0].pixels.paste(k.cast_signed(), 0, 1, 1, &RED);
                d
            })
            .collect();
        let clip = p.new_symbol("S", (40, 20), 24, vec![inner]);
        let mut top = p.new_animation_layer("Top");
        let mut d = p.new_drawing(1, 6);
        d.layers = vec![p.new_symbol_layer("Layer 1", clip, Vec2::ZERO)];
        if keyed {
            d.layers[0].keyframes.channel_mut(TIME, INT).unwrap().set(0, KeyValue::Int(1), &Easing::default());
        }
        top.drawings = vec![d];
        let mut under = p.new_animation_layer("Under");
        let mut d = p.new_drawing(3, 2);
        d.layers[0].pixels.paste(20, 0, 10, 20, &BLUE.repeat(200));
        under.drawings = vec![d];
        p.scenes[0].layers = vec![top, under];
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        e.set_merge_behaviour(0);
        let seen = |e: &Editor| -> Vec<Option<u32>> {
            (1..=6)
                .map(|f| {
                    let shown = e.project.with_symbols_at(e.clip().unwrap(), f, (40, 20));
                    let d = shown.layers[0].drawings.iter().find(|d| d.covers(f)).unwrap();
                    (0..8).find(|&x| d.layers[0].pixels.pixel(x, 0) == RED)
                })
                .collect()
        };
        let before = seen(&e);
        assert_eq!(before, (0..6).map(Some).collect::<Vec<_>>());
        assert!(e.merge_rows_down(0));
        // 1-2 alone, 3-4 over the other row's layer, 5-6 alone again
        assert_eq!(spans(&e), [(1, 2, 1), (3, 4, 2), (5, 6, 1)]);
        assert_eq!(seen(&e), before, "time keyed: {keyed}");
    }
}
