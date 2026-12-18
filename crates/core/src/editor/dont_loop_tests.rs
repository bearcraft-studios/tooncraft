//! Don't Loop (GitHub #99): a group of rows' and a symbol layer's Loop Mode set to Don't Loop
//! shows what is in it once, everywhere its frames are drawn: the canvas, playback, the export,
//! the group cell's strip, a project saved and opened again, undo and redo, copies.

use tooncraft_engine::export::frames::{self, At, Range};
use tooncraft_engine::export::render::{Antialiasing, Resampling};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::groups::Group;
use tooncraft_engine::layered::{colour_at, frame_stack};
use tooncraft_engine::playback::LoopMode;
use tooncraft_engine::project::{Drawing, Id, Project};
use tooncraft_engine::projfile;

use super::Editor;

const W: u32 = 40;
const H: u32 = 10;

/// A one-frame drawing on frame `start` marking place `k` (0 to 3): a red block of its own.
fn marked(p: &mut Project, start: u32, k: u32) -> Drawing {
    let mut d = p.new_drawing(start, 1);
    d.layers[0].pixels.paste((8 * k + 2) as i32, 4, 2, 2, &[255, 0, 0, 255].repeat(4));
    d
}

/// Which place (1 to 4) shows, by `red` at each place's middle: none when none does.
fn which(red: impl Fn(f32, f32) -> bool) -> Option<u32> {
    let on: Vec<u32> = (0..4).filter(|&k| red((8 * k + 2) as f32 + 1.0, 5.0)).map(|k| k + 1).collect();
    match on.as_slice() {
        [] => None,
        [k] => Some(*k),
        _ => Some(99),
    }
}

/// What the canvas shows at each frame from 1 to `to`: the place marked there.
fn canvas(e: &mut Editor, to: u32) -> Vec<Option<u32>> {
    (1..=to)
        .map(|f| {
            e.go_to_frame(f);
            shown_now(e)
        })
        .collect()
}

/// The place the canvas marks at the current frame.
fn shown_now(e: &mut Editor) -> Option<u32> {
    let _ = e.render_frame();
    let f = e.frame();
    let clip = e.clip().unwrap();
    let stack = frame_stack(clip, f, None, false);
    which(|x, y| {
        let c = colour_at(&stack, [0.0; 4], x, y);
        c[0] > 0.8 && c[1] < 0.2 && c[3] > 0.8
    })
}

/// What an export of the open scene shows, frame by frame (as many as it takes).
fn exported(p: &Project) -> Vec<Option<u32>> {
    let spans = frames::spans(p, Range::CurrentClip, 0);
    (1..=frames::total(&spans))
        .map(|n| {
            let At { scene, frame } = frames::locate(&spans, n).unwrap();
            let px = crate::export::draw(p, At { scene, frame }, W, H, Resampling::Standard, Antialiasing::NONE);
            which(|x, y| {
                let i = ((y as u32 * W + x as u32) * 4) as usize;
                px[i] > 200 && px[i + 1] < 50
            })
        })
        .collect()
}

/// The project written as a file and read back.
fn reopened(e: &Editor) -> Editor {
    let bytes = projfile::write(&e.project, &e.edit_state(), 0).unwrap();
    let read = projfile::read(&bytes).unwrap();
    let mut f = Editor::new(Project::new("blank", W, H, 24));
    f.open(read.project, &read.state);
    f
}

fn s(v: &[u32]) -> Vec<Option<u32>> {
    v.iter().map(|&k| if k == 0 { None } else { Some(k) }).collect()
}

/// Round and round: places 1 to 4 four times over twelve frames.
const LOOPED: [u32; 12] = [1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4];
/// Once, then nothing.
const ONCE: [u32; 12] = [1, 2, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0];

// ---- a group of rows ----

/// A scene of a group of rows (frames 1 to 12, looping as `looping`) holding a row whose four
/// one-frame drawings mark places 1 to 4 on frames 1 to 4; the group selected.
fn group_editor(looping: Option<LoopMode>) -> Editor {
    let mut p = Project::new("t", W, H, 24);
    let mut g = p.new_row_group("G");
    g.group = Some(Group { end: Some(12), looping, ..Group::default() });
    let mut row = p.new_animation_layer("R");
    row.depth = 1;
    row.drawings = (0..4).map(|k| marked(&mut p, k + 1, k)).collect();
    p.scenes[0].layers = vec![g, row];
    p.scenes[0].settle_groups();
    let mut e = Editor::new(p);
    e.select_layer(0);
    e
}

#[test]
fn a_group_set_to_dont_loop_shows_its_rows_once_on_the_canvas_and_in_the_export() {
    let mut e = group_editor(Some(LoopMode::Normal));
    assert_eq!(canvas(&mut e, 12), s(&LOOPED));
    assert!(e.set_group_loop_mode(None));
    assert_eq!(e.group_loop_mode(), Some(None));
    assert_eq!(canvas(&mut e, 12), s(&ONCE));
    assert_eq!(exported(&e.project), s(&ONCE));
    // the cell's strip: no repeats
    let strip: Vec<u32> = e.group_strip(0, 80.0).iter().map(|p| p.frame).collect();
    assert_eq!(strip, (1..=12).collect::<Vec<_>>());
    assert!(e.group_picture(0, 6).is_none());
}

#[test]
fn a_group_set_to_dont_loop_plays_its_rows_once() {
    let mut e = group_editor(Some(LoopMode::Normal));
    assert!(e.set_group_loop_mode(None));
    e.set_looping(false);
    e.go_to_frame(1);
    e.play_pause(0.0);
    let mut played = vec![(e.frame(), shown_now(&mut e))];
    for k in 1..20 {
        e.tick(f64::from(k) / 24.0 + 1e-6);
        if played.last().is_some_and(|(f, _)| *f == e.frame()) {
            continue;
        }
        played.push((e.frame(), shown_now(&mut e)));
    }
    let frames: Vec<u32> = played.iter().map(|p| p.0).collect();
    assert_eq!(frames, (1..=12).collect::<Vec<_>>());
    assert_eq!(played.iter().map(|p| p.1).collect::<Vec<_>>(), s(&ONCE));
}

#[test]
fn a_group_set_to_dont_loop_stays_so_through_a_file_undo_redo_and_copies() {
    let mut e = group_editor(Some(LoopMode::Normal));
    assert!(e.set_group_loop_mode(None));
    // saved and opened again
    let mut f = reopened(&e);
    assert_eq!(f.clip().unwrap().layers[0].group.unwrap().looping, None);
    assert_eq!(canvas(&mut f, 12), s(&ONCE));
    // opened, looped and not again, saved again over what was read
    f.select_layer(0);
    assert!(f.set_group_loop_mode(Some(LoopMode::Boomerang)));
    assert!(f.set_group_loop_mode(None));
    let mut g = reopened(&f);
    assert_eq!(canvas(&mut g, 12), s(&ONCE));
    // undo brings the loop back, redo takes it away again
    assert!(e.undo());
    assert_eq!(canvas(&mut e, 12), s(&LOOPED));
    assert!(e.redo());
    assert_eq!(canvas(&mut e, 12), s(&ONCE));
    // the row duplicated: the copy doesn't loop either
    assert!(e.duplicate_layer(0));
    let looping: Vec<Option<LoopMode>> =
        e.clip().unwrap().layers.iter().filter_map(|r| r.group).map(|g| g.looping).collect();
    assert_eq!(looping, [None, None]);
    // copied and pasted
    let mut e = group_editor(Some(LoopMode::Normal));
    assert!(e.set_group_loop_mode(None));
    assert!(e.copy_rows(0));
    assert!(e.paste_rows(false));
    let looping: Vec<Option<LoopMode>> =
        e.clip().unwrap().layers.iter().filter_map(|r| r.group).map(|g| g.looping).collect();
    assert_eq!(looping, [None, None]);
}

#[test]
fn the_loop_mode_list_picks_dont_loop_for_a_group_made_by_loop_drawings() {
    // R1 with places 1 to 4 on frames 1 to 4, all four looped into a new group (to frame 8)
    let mut p = Project::new("t", W, H, 24);
    let mut row = p.new_animation_layer("R1");
    row.drawings = (0..4).map(|k| marked(&mut p, k + 1, k)).collect();
    p.scenes[0].layers = vec![row];
    let s_ = crate::Session::new();
    s_.with(|st| {
        st.editor.open(p, &projfile::EditState::default());
        let ids: Vec<Id> = st.editor.clip().unwrap().layers[0].drawings.iter().map(|d| d.id).collect();
        st.editor.go_to_frame(1);
        st.editor.secondary_drawings = ids[1..].to_vec();
        assert!(st.editor.loop_drawings());
    });
    assert_eq!(s_.loop_picker().unwrap().label, "Normal");
    assert!(s_.choose_loop(0));
    assert_eq!(s_.loop_picker().unwrap().label, "Don't Loop");
    s_.with(|st| {
        assert_eq!(canvas(&mut st.editor, 8), s(&[1, 2, 3, 4, 0, 0, 0, 0]));
    });
}

// ---- a symbol layer ----

/// Four one-frame drawings marking places 1 to 4 on frames 1 to 4, a row of a clip.
fn four_marks(p: &mut Project) -> tooncraft_engine::project::AnimationLayer {
    let mut row = p.new_animation_layer("Inner");
    row.drawings = (0..4).map(|k| marked(p, k + 1, k)).collect();
    row
}

/// A scene whose one row holds a drawing over frames 1 to `length` showing a four-frame symbol
/// clip (places 1 to 4) from its first frame, at its own place (round and round, as new ones
/// do); the symbol layer selected.
fn symbol_editor(length: u32) -> (Editor, Id) {
    let mut p = Project::new("t", W, H, 24);
    let inner = four_marks(&mut p);
    let clip = p.new_symbol("S", (W, H), 24, vec![inner]);
    let mut row = p.new_animation_layer("R");
    let mut d = p.new_drawing(1, length);
    d.layers = vec![p.new_symbol_layer("Layer 1", clip, Vec2::ZERO)];
    row.drawings = vec![d];
    p.scenes[0].layers = vec![row];
    let mut e = Editor::new(p);
    e.select_layer(0);
    e.go_to_frame(1);
    e.select_drawing_layer(0);
    (e, clip)
}

#[test]
fn a_symbol_set_to_dont_loop_shows_its_clip_once_on_the_canvas_and_in_the_export() {
    let (mut e, _) = symbol_editor(12);
    assert_eq!(canvas(&mut e, 12), s(&LOOPED));
    e.go_to_frame(1);
    assert!(e.set_symbol_loop(0));
    assert_eq!(e.symbol_card().unwrap().loop_label, "Don't Loop");
    assert_eq!(canvas(&mut e, 12), s(&ONCE));
    assert_eq!(exported(&e.project), s(&ONCE));
    // Normal again, and Boomerang
    e.go_to_frame(1);
    assert!(e.set_symbol_loop(1));
    assert_eq!(canvas(&mut e, 12), s(&LOOPED));
    e.go_to_frame(1);
    assert!(e.set_symbol_loop(2));
    assert_eq!(canvas(&mut e, 12), s(&[1, 2, 3, 4, 3, 2, 1, 2, 3, 4, 3, 2]));
    e.go_to_frame(1);
    assert!(e.set_symbol_loop(0));
    assert_eq!(canvas(&mut e, 12), s(&ONCE));
}

/// A session (as the apps make one) on `p`, row `row` selected at frame 1, its first layer.
fn session_on(p: Project, row: usize) -> std::sync::Arc<crate::Session> {
    let session = crate::Session::new();
    session.with(|st| {
        st.editor.open(p, &projfile::EditState::default());
        st.editor.select_layer(row);
        st.editor.go_to_frame(1);
        st.editor.select_drawing_layer(0);
    });
    session
}

/// What the session's canvas shows at each frame from 1 to `to`, each frame gathered as the apps
/// gather it (its pictures made away from the session).
fn session_frames(session: &crate::Session, to: u32) -> Vec<Option<u32>> {
    (1..=to)
        .map(|f| {
            session.with(|st| st.editor.go_to_frame(f));
            let _ = crate::gather_away(&session.shared, 0.0, |_| true).expect("gathered");
            session.with(|st| {
                let clip = st.editor.clip().unwrap();
                let stack = frame_stack(clip, f, None, false);
                which(|x, y| {
                    let c = colour_at(&stack, [0.0; 4], x, y);
                    c[0] > 0.8 && c[1] < 0.2 && c[3] > 0.8
                })
            })
        })
        .collect()
}

#[test]
fn a_symbol_set_to_dont_loop_is_drawn_once_by_the_session_frame_after_frame() {
    let (e, _) = symbol_editor(12);
    let session = session_on(e.project.clone(), 0);
    assert_eq!(session_frames(&session, 12), s(&LOOPED));
    session.with(|st| st.editor.go_to_frame(1));
    assert!(session.choose_symbol_loop(0));
    assert_eq!(session.symbol_loop_picker().unwrap().label, "Don't Loop");
    assert_eq!(session_frames(&session, 12), s(&ONCE));
}

#[test]
fn a_group_set_to_dont_loop_is_drawn_once_by_the_session_frame_after_frame() {
    let e = group_editor(Some(LoopMode::Normal));
    let session = session_on(e.project.clone(), 0);
    assert_eq!(session_frames(&session, 12), s(&LOOPED));
    assert_eq!(session.loop_picker().unwrap().label, "Normal");
    assert!(session.choose_loop(0));
    assert_eq!(session.loop_picker().unwrap().label, "Don't Loop");
    assert_eq!(session_frames(&session, 12), s(&ONCE));
}

#[test]
fn a_symbol_set_to_dont_loop_plays_its_clip_once() {
    let (mut e, _) = symbol_editor(12);
    assert!(e.set_symbol_loop(0));
    e.set_looping(false);
    e.go_to_frame(1);
    e.play_pause(0.0);
    let mut played = vec![(e.frame(), shown_now(&mut e))];
    for k in 1..20 {
        e.tick(f64::from(k) / 24.0 + 1e-6);
        if played.last().is_some_and(|(f, _)| *f == e.frame()) {
            continue;
        }
        played.push((e.frame(), shown_now(&mut e)));
    }
    assert_eq!(played.iter().map(|p| p.0).collect::<Vec<_>>(), (1..=12).collect::<Vec<_>>());
    assert_eq!(played.iter().map(|p| p.1).collect::<Vec<_>>(), s(&ONCE));
}

#[test]
fn a_symbol_set_to_dont_loop_stays_so_through_a_file_undo_redo_and_copies() {
    let (mut e, _) = symbol_editor(12);
    assert!(e.set_symbol_loop(0));
    // saved and opened again, then saved again over what was read
    let mut f = reopened(&e);
    assert_eq!(canvas(&mut f, 12), s(&ONCE));
    f.select_layer(0);
    f.go_to_frame(1);
    f.select_drawing_layer(0);
    assert_eq!(f.symbol_card().unwrap().loop_label, "Don't Loop");
    assert!(f.set_symbol_loop(1));
    let mut g = reopened(&f);
    assert_eq!(canvas(&mut g, 12), s(&LOOPED));
    g.select_layer(0);
    g.go_to_frame(1);
    g.select_drawing_layer(0);
    assert!(g.set_symbol_loop(0));
    let mut h = reopened(&g);
    assert_eq!(canvas(&mut h, 12), s(&ONCE));
    // undo and redo
    assert!(e.undo());
    assert_eq!(canvas(&mut e, 12), s(&LOOPED));
    assert!(e.redo());
    assert_eq!(canvas(&mut e, 12), s(&ONCE));
    // the layer duplicated: both don't loop
    e.go_to_frame(1);
    assert!(e.duplicate_drawing_layer(0));
    let looping: Vec<bool> =
        e.current_drawing().unwrap().layers.iter().filter_map(|l| l.symbol.as_ref()).map(|u| u.looping).collect();
    assert_eq!(looping, [false, false]);
    // the drawing duplicated, and copied and pasted: theirs don't loop
    let (mut e, _) = symbol_editor(12);
    assert!(e.set_symbol_loop(0));
    assert!(e.duplicate_drawing());
    assert!(e.copy_drawings());
    assert!(e.paste());
    let looping: Vec<bool> = e.clip().unwrap().layers[0]
        .drawings
        .iter()
        .flat_map(|d| &d.layers)
        .filter_map(|l| l.symbol.as_ref())
        .map(|u| u.looping)
        .collect();
    assert!(looping.len() >= 3 && looping.iter().all(|l| !l), "{looping:?}");
}

#[test]
fn a_symbol_placed_twice_loops_or_not_each_as_its_own_layer_says() {
    // the same clip shown twice in one drawing: the first (places as they are) not looping,
    // the second (moved a place's width down) round and round
    let (mut e, clip) = symbol_editor(12);
    let mut second = e.project.new_symbol_layer("Layer 2", clip, Vec2::ZERO);
    second.transform.position = Vec2::new(0.0, -3.0);
    e.clip_mut().unwrap().layers[0].drawings[0].layers.push(second);
    e.select_drawing_layer(0);
    assert!(e.set_symbol_loop(0));
    let looping: Vec<bool> =
        e.current_drawing().unwrap().layers.iter().filter_map(|l| l.symbol.as_ref()).map(|u| u.looping).collect();
    assert_eq!(looping.iter().filter(|l| !**l).count(), 1);
    // the not looping one's place (y 5) shows once; the other's (y 2) round and round
    let both = |e: &mut Editor| -> Vec<(Option<u32>, Option<u32>)> {
        (1..=12)
            .map(|f| {
                e.go_to_frame(f);
                let _ = e.render_frame();
                let clip = e.clip().unwrap();
                let stack = frame_stack(clip, f, None, false);
                let red = |dy: f32| {
                    which(|x, y| {
                        let c = colour_at(&stack, [0.0; 4], x, y - dy);
                        c[0] > 0.8 && c[1] < 0.2 && c[3] > 0.8
                    })
                };
                (red(0.0), red(3.0))
            })
            .collect()
    };
    let seen = both(&mut e);
    let (a, b): (Vec<_>, Vec<_>) = seen.into_iter().unzip();
    let once = s(&ONCE);
    let round = s(&LOOPED);
    assert!((a == once && b == round) || (a == round && b == once), "{a:?} {b:?}");
}

#[test]
fn a_symbol_inside_a_symbol_set_to_dont_loop_shows_once_in_its_own_frames() {
    // Inner: places 1 to 4 on its frames 1 to 4. Outer: Inner over its frames 1 to 8 (not
    // looping), so 1 2 3 4 and nothing. The scene: Outer over 1 to 12, round and round.
    let mut p = Project::new("t", W, H, 24);
    let marks = four_marks(&mut p);
    let inner = p.new_symbol("Inner", (W, H), 24, vec![marks]);
    let mut outer_row = p.new_animation_layer("Outer row");
    let mut d = p.new_drawing(1, 8);
    let mut l = p.new_symbol_layer("Inner", inner, Vec2::ZERO);
    if let Some(u) = l.symbol.as_mut() {
        u.looping = false;
    }
    d.layers = vec![l];
    outer_row.drawings = vec![d];
    let outer = p.new_symbol("Outer", (W, H), 24, vec![outer_row]);
    let mut row = p.new_animation_layer("R");
    let mut d = p.new_drawing(1, 12);
    d.layers = vec![p.new_symbol_layer("Outer", outer, Vec2::ZERO)];
    row.drawings = vec![d];
    p.scenes[0].layers = vec![row];
    let mut e = Editor::new(p);
    assert_eq!(canvas(&mut e, 12), s(&[1, 2, 3, 4, 0, 0, 0, 0, 1, 2, 3, 4]));
    // the outer not looping either: once, then nothing
    e.select_layer(0);
    e.go_to_frame(1);
    e.select_drawing_layer(0);
    assert!(e.set_symbol_loop(0));
    assert_eq!(canvas(&mut e, 12), s(&ONCE));
    assert_eq!(exported(&e.project), s(&ONCE));
}

#[test]
fn a_symbol_set_to_dont_loop_while_playing_shows_nothing_past_its_clip_from_then_on() {
    let (e, _) = symbol_editor(12);
    let session = session_on(e.project.clone(), 0);
    session.with(|st| {
        st.editor.set_looping(false);
        st.editor.go_to_frame(1);
        st.editor.play_pause(0.0);
    });
    let mut seen: Vec<(u32, Option<u32>)> = Vec::new();
    for k in 0..40u32 {
        let t = f64::from(k) / 24.0 + 1e-6;
        let f = session.with(|st| {
            st.editor.tick(t);
            st.editor.frame()
        });
        // switched while playing, three frames in (the frames ahead drawn as it looped)
        if f == 3 && !seen.iter().any(|s| s.0 == 3) {
            assert!(session.choose_symbol_loop(0));
        }
        let _ = crate::gather_away(&session.shared, 0.0, |_| true).expect("gathered");
        let shown = session.with(|st| {
            let clip = st.editor.clip().unwrap();
            let stack = frame_stack(clip, f, None, false);
            which(|x, y| {
                let c = colour_at(&stack, [0.0; 4], x, y);
                c[0] > 0.8 && c[1] < 0.2 && c[3] > 0.8
            })
        });
        if seen.last().is_none_or(|s| s.0 != f) {
            seen.push((f, shown));
        }
    }
    assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), (1..=12).collect::<Vec<_>>());
    assert_eq!(seen.iter().map(|s| s.1).collect::<Vec<_>>(), s(&ONCE));
}

#[test]
fn a_group_inside_a_symbol_set_to_dont_loop_there_shows_once_where_the_symbol_is_placed() {
    // Blink: a group (to its frame 8, round and round) over a row marking places 1 and 2 on its
    // frames 1 and 2; the scene shows Blink over frames 1 to 8
    let mut p = Project::new("t", W, H, 24);
    let mut g = p.new_row_group("G");
    g.group = Some(Group { end: Some(8), looping: Some(LoopMode::Normal), ..Group::default() });
    let mut row = p.new_animation_layer("R");
    row.depth = 1;
    row.drawings = (0..2).map(|k| marked(&mut p, k + 1, k)).collect();
    let mut inner = Project::new("x", W, H, 24).scenes.remove(0);
    inner.layers = vec![g, row];
    inner.settle_groups();
    let blink = p.new_symbol("Blink", (W, H), 24, inner.layers);
    let mut scene_row = p.new_animation_layer("S");
    let mut d = p.new_drawing(1, 8);
    d.layers = vec![p.new_symbol_layer("Layer 1", blink, Vec2::ZERO)];
    scene_row.drawings = vec![d];
    p.scenes[0].layers = vec![scene_row];
    let session = session_on(p, 0);
    assert_eq!(session_frames(&session, 8), s(&[1, 2, 1, 2, 1, 2, 1, 2]));
    // into Blink, its group not looping, back out
    session.with(|st| {
        st.editor.go_to_frame(1);
        st.editor.select_drawing_layer(0);
        assert!(st.editor.edit_clip(0));
        st.editor.select_layer(0);
        assert!(st.editor.set_group_loop_mode(None));
        assert!(st.editor.leave_symbol());
    });
    assert_eq!(session_frames(&session, 8), s(&[1, 2, 0, 0, 0, 0, 0, 0]));
    // and on the processor, as an export draws it
    let p = session.with(|st| st.editor.project.clone());
    assert_eq!(exported(&p), s(&[1, 2, 0, 0, 0, 0, 0, 0]));
}
