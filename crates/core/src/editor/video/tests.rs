use super::*;
use crate::sound::pieces;
use tooncraft_engine::audio::{Pcm, to_i16};
use tooncraft_engine::geom::Vec2;
use tooncraft_engine::project::Project;

fn editor() -> Editor {
    Editor::new(Project::new("P", 64, 48, 24))
}

fn movie(size: (u32, u32), fps: f32, duration: f64, sound: bool) -> MovieFacts {
    MovieFacts { size, fps, duration, sound }
}

fn row_names(e: &Editor) -> Vec<String> {
    e.clip().unwrap().layers.iter().map(|r| r.name.clone()).collect()
}

/// A picture `w` × `h` of one colour.
fn picture(w: u32, h: u32, rgba: [u8; 4]) -> Picture {
    Picture { width: w, height: h, frames: vec![(rgba.repeat((w * h) as usize), 0)] }
}

#[test]
fn a_file_name_without_its_extension_names_what_it_gives() {
    assert_eq!(stem("beach.mov"), "beach");
    assert_eq!(stem("C:\\clips\\my.trip.mp4"), "my.trip");
    assert_eq!(stem("/a/noext"), "noext");
    assert_eq!(stem(".hidden"), ".hidden");
    let mut names = ["f10.png", "f2.png", "F1.png", "f02b.png"];
    names.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(names, ["F1.png", "f2.png", "f02b.png", "f10.png"]);
}

#[test]
fn a_movie_taken_in_goes_in_as_a_symbol_of_its_own_clip_in_one_undo_step() {
    let mut e = editor();
    e.go_to_frame(3);
    let id = e.import_video("beach.mov", b"movie".to_vec(), movie((320, 180), 30.0, 2.0, true)).unwrap();
    // the video and its clip: the video row over the movie's own sound
    let v = e.project.video(id).unwrap();
    assert_eq!((v.name.as_str(), v.frames()), ("beach", 60));
    let clip = e.project.video_clip_of(id).unwrap();
    let names: Vec<&str> = e.project.symbol(clip).unwrap().clip.layers.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Video", "Audio"]);
    // in the scene: a row named after it above the selected one, from frame 3 for 48 frames
    assert_eq!(row_names(&e), ["beach", "Layer 1"]);
    assert_eq!(e.selected_layer(), 0);
    let d = &e.clip().unwrap().layers[0].drawings[0];
    assert_eq!((d.start, d.length), (3, 48));
    assert_eq!(d.layers[0].symbol.as_ref().unwrap().clip, clip);
    // undone: the row goes, the video and its clip stay in the Library
    assert!(e.undo());
    assert_eq!(row_names(&e), ["Layer 1"]);
    assert!(e.project.video(id).is_some() && e.project.symbol(clip).is_some());
    // put in again from the Library: the same clip
    assert!(e.insert_video(id));
    assert_eq!(e.project.symbols.len(), 1);
    assert_eq!(e.clip().unwrap().layers[0].drawings[0].layers[0].symbol.as_ref().unwrap().clip, clip);
}

#[test]
fn a_movie_over_4096_pixels_is_refused() {
    let mut e = editor();
    let r = e.import_video("big.mov", Vec::new(), movie((4097, 2160), 30.0, 1.0, false));
    assert_eq!(r, Err(VideoRefusal::TooLarge));
    assert!(e.project.videos.is_empty() && e.project.symbols.is_empty());
    assert_eq!(row_names(&e), ["Layer 1"]);
    assert!(e.import_video("ok.mov", Vec::new(), movie((4096, 2160), 30.0, 1.0, false)).is_ok());
}

#[test]
fn a_video_row_takes_no_drawing_edits() {
    let mut e = editor();
    let id = e.import_video("v.mov", Vec::new(), movie((64, 48), 24.0, 1.0, false)).unwrap();
    let clip = e.project.video_clip_of(id).unwrap();
    assert!(e.edit_library_clip(clip));
    e.select_layer(0);
    assert!(e.video_selected());
    // no current drawing: nothing to paint on, no Layers list
    assert!(e.current_drawing().is_none());
    let info = e.timeline();
    let row = &info.rows[0];
    assert!(row.video && row.cells.is_empty());
    assert_eq!((row.span_start, row.span_end), (1, 0));
}

#[test]
fn a_video_sound_is_heard_through_the_symbol_at_its_own_rate() {
    let mut e = editor();
    e.go_to_frame(25);
    let id = e.import_video("v.mov", Vec::new(), movie((64, 48), 30.0, 2.0, true)).unwrap();
    // the movie's sound decoded: a ramp whose samples say their time
    let sound = e.project.video_sound(id).unwrap().id;
    let ramp = Pcm::new(44_100, 1, (0..88_200).map(|n| to_i16(n as f32 / 88_200.0)).collect());
    assert!(e.sound_decoded(sound, ramp));
    let heard = pieces(&e.project, e.clip().unwrap());
    // the symbol's drawing from frame 25 (1 s in at 24 fps) for 48 frames (2 s)
    assert_eq!(heard.len(), 1);
    let p = &heard[0];
    assert!((p.at - 1.0).abs() < 1e-9 && p.from.abs() < 1e-9, "{} {}", p.at, p.from);
    assert!((p.length - 2.0).abs() < 1e-6, "{}", p.length);
    // a muted symbol: nothing
    let l = &mut e.clip_mut().unwrap().layers[0].drawings[0].layers[0];
    l.symbol.as_mut().unwrap().muted = true;
    assert!(pieces(&e.project, e.clip().unwrap()).is_empty());
}

#[test]
fn a_sound_in_a_looping_symbol_plays_again_each_turn_cut_to_its_drawing() {
    let mut e = editor();
    let id = e.import_video("v.mov", Vec::new(), movie((64, 48), 24.0, 1.0, true)).unwrap();
    let sound = e.project.video_sound(id).unwrap().id;
    assert!(e.sound_decoded(sound, Pcm::new(44_100, 1, vec![to_i16(0.5); 44_100])));
    // the drawing made 2.5 s long: three turns, the last cut to half a second
    e.clip_mut().unwrap().layers[0].drawings[0].length = 60;
    let heard = pieces(&e.project, e.clip().unwrap());
    let spans: Vec<(f64, f64)> = heard.iter().map(|p| (p.at, p.length)).collect();
    assert_eq!(spans.len(), 3);
    for ((at, length), want) in spans.iter().zip([(0.0, 1.0), (1.0, 1.0), (2.0, 0.5)]) {
        assert!((at - want.0).abs() < 1e-9 && (length - want.1).abs() < 1e-9, "{spans:?}");
    }
}

#[test]
fn a_picture_goes_in_as_a_clip_or_as_a_pixel_layer() {
    let mut e = editor();
    e.go_to_frame(4);
    // as a symbol: a one-frame clip "Image", its paper hidden, put in for the drawing length
    assert!(e.import_image("photo.png", &picture(20, 10, [255, 0, 0, 255]), true));
    let clip = e.clip().unwrap().layers[0].drawings[0].layers[0].symbol.as_ref().unwrap().clip;
    let s = e.project.symbol(clip).unwrap();
    assert_eq!((s.width, s.height, s.clip.name.as_str()), (20, 10, "photo"));
    assert!(!s.clip.background_visible);
    assert_eq!(s.clip.layers[0].name, "Image");
    assert_eq!(row_names(&e), ["photo", "Layer 1"]);
    // as a pixel layer: a row named after it, the picture shrunk to fit and centred
    assert!(e.import_image("wide.png", &picture(128, 24, [0, 0, 255, 255]), false));
    assert_eq!(row_names(&e)[0], "wide");
    let d = &e.clip().unwrap().layers[0].drawings[0];
    assert_eq!(d.start, 4);
    let px = &d.layers[0].pixels;
    // 128 × 24 into 64 × 48: half size, 64 × 12, rows 18 to 29
    assert_eq!(px.pixel(32, 24), [0, 0, 255, 255]);
    assert_eq!(px.pixel(32, 17)[3], 0);
    assert_eq!(px.pixel(32, 30)[3], 0);
    // each one undo step
    assert!(e.undo());
    assert!(e.undo());
    assert_eq!(row_names(&e), ["Layer 1"]);
}

/// A clear picture `w` × `h` with one red block over `[x0, y0, x1, y1]`.
fn clear_with_block(w: u32, h: u32, [x0, y0, x1, y1]: [u32; 4]) -> Picture {
    let px = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| if (x0..x1).contains(&x) && (y0..y1).contains(&y) { [255, 0, 0, 255] } else { [0; 4] })
        .collect();
    Picture { width: w, height: h, frames: vec![(px, 0)] }
}

#[test]
fn a_see_through_picture_goes_in_whole_its_clear_parts_kept() {
    let mut e = editor();
    // the canvas's size, a block in its top left corner: placed by the whole picture, the block
    // stays in the corner (not moved to the middle as if the clear parts were cut away)
    assert!(e.import_image("corner.png", &clear_with_block(64, 48, [2, 4, 10, 12]), true));
    let t = e.clip().unwrap().layers[0].drawings[0].layers[0].transform;
    assert_eq!(
        (t.pivot, t.position, t.scale),
        (Some(Vec2::new(32.0, 24.0)), Vec2::new(32.0, 24.0), Vec2::new(1.0, 1.0))
    );
    // twice the canvas: the whole picture shrunk to fit (a half), though its block would fit
    assert!(e.import_image("big.png", &clear_with_block(128, 96, [0, 0, 8, 8]), true));
    let t = e.clip().unwrap().layers[0].drawings[0].layers[0].transform;
    assert_eq!(
        (t.pivot, t.position, t.scale),
        (Some(Vec2::new(64.0, 48.0)), Vec2::new(32.0, 24.0), Vec2::new(0.5, 0.5))
    );
    // into the current drawing (Settings' Insert Images Into Existing Drawing) the same way
    e.set_library_insert(true);
    assert!(e.import_image("corner.png", &clear_with_block(64, 48, [2, 4, 10, 12]), true));
    let t = e.current_drawing_mut().unwrap().layers[0].transform;
    assert_eq!((t.pivot, t.scale), (Some(Vec2::new(32.0, 24.0)), Vec2::new(1.0, 1.0)));
}

#[test]
fn an_image_sequence_is_one_row_a_picture_a_frame_in_name_order() {
    let mut e = editor();
    let files = vec![
        ("f10.png".to_owned(), SequenceFile::Picture(picture(8, 8, [10, 0, 0, 255]))),
        ("f2.png".to_owned(), SequenceFile::Picture(picture(8, 8, [2, 0, 0, 255]))),
        ("f1.png".to_owned(), SequenceFile::Picture(picture(8, 8, [1, 0, 0, 255]))),
    ];
    assert_eq!(e.import_image_sequence(files), 3);
    assert_eq!(row_names(&e), ["Image Sequence", "Layer 1"]);
    assert_eq!(e.selected_layer(), 0);
    let row = &e.clip().unwrap().layers[0];
    let firsts: Vec<(u32, u32, u8)> =
        row.drawings.iter().map(|d| (d.start, d.length, d.layers[0].pixels.pixel(32, 24)[0])).collect();
    assert_eq!(firsts, [(1, 1, 1), (2, 1, 2), (3, 1, 10)]);
    assert!(e.undo());
    assert_eq!(row_names(&e), ["Layer 1"]);
}

#[test]
fn the_library_puts_sounds_in_again_and_renames_and_deletes_media() {
    let mut e = editor();
    assert!(e.import_sound("Clap", &Pcm::new(44_100, 1, vec![0; 44_100]), false));
    let sound = e.project.sounds[0].id;
    e.go_to_frame(10);
    assert!(e.insert_sound(sound));
    let d = &e.clip().unwrap().layers[0].drawings[0];
    assert_eq!((d.start, d.length), (10, 24));
    assert!(e.rename_sound(sound, " Snap "));
    assert_eq!(e.project.sounds[0].name, "Snap");
    let id = e.import_video("v.mov", Vec::new(), movie((64, 48), 24.0, 1.0, false)).unwrap();
    assert!(e.rename_video(id, "Sea"));
    assert!(!e.rename_video(id, "  "));
    assert_eq!(e.project.video(id).unwrap().name, "Sea");
    assert!(e.delete_media(&[id, sound]));
    assert!(e.project.videos.is_empty() && e.project.sounds.is_empty());
    assert!(e.undo());
    assert_eq!((e.project.videos.len(), e.project.sounds.len()), (1, 1));
}

#[test]
fn the_library_lists_videos_and_sounds_on_their_tabs() {
    use super::super::clip_library::{ClipAction, LibraryItemKind, LibraryTab};
    let mut e = editor();
    let id = e.import_video("beach.mov", Vec::new(), movie((320, 180), 29.97, 1.0, true)).unwrap();
    assert!(e.import_sound("Clap", &Pcm::new(44_100, 1, vec![0; 4410]), false));
    e.open_clip_library();
    e.set_library_tab(LibraryTab::Videos);
    let items = e.clip_library().items;
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(
        (item.id, item.kind, item.name.as_str(), item.detail.as_str()),
        (id, LibraryItemKind::Video, "beach", "320 x 180px 29.97fps")
    );
    // the movie's own sound isn't among the sounds; the video's clip is among the clips
    e.set_library_tab(LibraryTab::AudioClips);
    let names: Vec<String> = e.clip_library().items.iter().map(|i| i.name.clone()).collect();
    assert_eq!(names, ["Clap"]);
    assert_eq!(e.clip_library().items[0].kind, LibraryItemKind::Sound);
    e.set_library_tab(LibraryTab::AnimationClips);
    assert_eq!(e.clip_library().items.len(), 1);
    // select mode on a video: Insert and Delete, Edit hidden, Duplicate off
    e.set_library_tab(LibraryTab::Videos);
    e.library_long_press(id);
    let actions = e.clip_library().actions;
    let state = |a| actions.iter().find(|s| s.action == a).map(|s| (s.shown, s.enabled)).unwrap();
    assert_eq!(state(ClipAction::Insert), (true, true));
    assert_eq!(state(ClipAction::Rename), (true, true));
    assert_eq!(state(ClipAction::Edit), (false, false));
    assert_eq!(state(ClipAction::Duplicate), (true, false));
    assert_eq!(state(ClipAction::Delete), (true, true));
    assert!(e.rename_clip(id, "Sea"));
    assert_eq!(e.project.video(id).unwrap().name, "Sea");
    // a tap out of select mode puts its clip in again
    e.set_library_selecting(false);
    let rows = e.clip().unwrap().layers.len();
    assert!(e.library_tap(id));
    assert_eq!(e.clip().unwrap().layers.len(), rows + 1);
    assert_eq!(e.project.symbols.len(), 1);
    // deleted from select mode: gone from the tab, its clip kept
    e.library_long_press(id);
    assert!(!e.library_action(ClipAction::Delete));
    assert!(e.project.videos.is_empty());
    assert!(e.clip_library().items.is_empty());
    assert_eq!(e.project.symbols.len(), 1);
}

/// A mono sound at 44.1 kHz `seconds` long whose every sample says its own time: t / 10.
fn clock(seconds: f64) -> Pcm {
    let n = (seconds * 44_100.0) as usize;
    Pcm::new(44_100, 1, (0..n).map(|i| to_i16(i as f32 / 441_000.0)).collect())
}

/// Where in its sound (seconds) what the open clip plays `t` seconds in is.
fn heard_at(e: &Editor, t: f64) -> f64 {
    let p = pieces(&e.project, e.clip().unwrap());
    f64::from(tooncraft_engine::audio::mix::mix(&p, 44_100, 1, t, 1)[0]) * 10.0
}

/// The pieces heard: where each starts in the scene and in its sound, and how long it is (in
/// 24ths of a second, rounded).
fn spans(e: &Editor) -> Vec<(i64, i64, i64)> {
    let r = |v: f64| (v * 24.0).round() as i64;
    pieces(&e.project, e.clip().unwrap()).iter().map(|p| (r(p.at), r(p.from), r(p.length))).collect()
}

/// A movie of `seconds` at `fps` whose sound is a [`clock`], put in at frame 1 of a 24 fps scene.
fn clocked_movie(e: &mut Editor, fps: f32, seconds: f64) -> Id {
    let id = e.import_video("v.mov", Vec::new(), movie((64, 48), fps, seconds, true)).unwrap();
    let sound = e.project.video_sound(id).unwrap().id;
    assert!(e.sound_decoded(sound, clock(seconds)));
    id
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.002
}

#[test]
fn a_video_sound_repeats_with_a_looping_group_round_its_row() {
    use tooncraft_engine::groups::Group;
    use tooncraft_engine::playback::LoopMode;
    let mut e = editor();
    clocked_movie(&mut e, 24.0, 1.0);
    assert!(e.has_sound());
    // its row (frames 1–24) put in a group going round and round up to frame 72
    let mut g = e.project.new_row_group("G");
    g.group = Some(Group { end: Some(72), looping: Some(LoopMode::Normal), ..Group::default() });
    let clip = e.clip_mut().unwrap();
    clip.layers[0].depth = 1;
    clip.layers.insert(0, g);
    // heard three times over, each a second from the sound's start
    assert_eq!(spans(&e), [(0, 0, 24), (24, 0, 24), (48, 0, 24)]);
    for (t, want) in [(0.5, 0.5), (1.25, 0.25), (2.9, 0.9)] {
        assert!(near(heard_at(&e, t), want), "{t}: {}", heard_at(&e, t));
    }
    // back and forth: on the way back each frame hears its own frame's sound, forwards
    let clip = e.clip_mut().unwrap();
    clip.layers[0].group.as_mut().unwrap().looping = Some(LoopMode::Boomerang);
    let heard = spans(&e);
    // frames 1–24 as one, then frame 25 shows frame 23 (22/24 s in), 26 frame 22 …
    assert_eq!(heard[0], (0, 0, 24));
    assert_eq!(&heard[1..4], [(24, 22, 1), (25, 21, 1), (26, 20, 1)]);
    assert!(near(heard_at(&e, 1.0 + 0.01), 22.0 / 24.0 + 0.01));
    // the group not looping: once
    e.clip_mut().unwrap().layers[0].group.as_mut().unwrap().looping = None;
    assert_eq!(spans(&e), [(0, 0, 24)]);
    // hidden: nothing
    e.clip_mut().unwrap().layers[0].visible = false;
    assert!(spans(&e).is_empty());
}

#[test]
fn a_symbol_off_its_own_rate_hears_one_frame_of_its_clip_a_frame() {
    let mut e = editor();
    // a 2 s movie at 12 fps: 24 frames of its clip, 48 of the scene at its own rate
    clocked_movie(&mut e, 12.0, 2.0);
    assert_eq!(spans(&e), [(0, 0, 48)]);
    assert!(near(heard_at(&e, 0.5), 0.5));
    // one clip frame a frame: each frame a twelfth of a second further in, heard for a 24th
    let l = &mut e.clip_mut().unwrap().layers[0].drawings[0].layers[0];
    l.symbol.as_mut().unwrap().own_rate = false;
    let heard = spans(&e);
    assert_eq!(heard.len(), 48);
    assert_eq!(&heard[..3], [(0, 0, 1), (1, 2, 1), (2, 4, 1)]);
    // frame 13 (0.5 s) hears 1 s in; frame 25 has gone round to the clip's first frame
    assert!(near(heard_at(&e, 0.5 + 0.02), 1.02));
    assert_eq!(heard[24], (24, 0, 1));
    assert!(near(heard_at(&e, 1.0 + 0.01), 0.01));
}

#[test]
fn time_keys_choose_where_in_its_clip_each_frame_is_heard() {
    use tooncraft_engine::easing::{EaseKind, Easing};
    use tooncraft_engine::keyframes::{INT, KeyValue};
    use tooncraft_engine::symbol::TIME;
    let mut e = editor();
    clocked_movie(&mut e, 24.0, 2.0);
    // keys: clip frame 1 at the drawing's first frame, 9 four frames on (straight between)
    let l = &mut e.clip_mut().unwrap().layers[0].drawings[0].layers[0];
    let c = l.keyframes.channel_mut(TIME, INT).unwrap();
    c.set(0, KeyValue::Int(1), &Easing::default());
    c.set(4, KeyValue::Int(9), &Easing::default());
    // frames 1–4 hear clip frames 1, 3, 5, 7 (a frame each); from frame 5 it plays on from 9
    // to the clip's end (frame 44 hears 48), then round from its first frame again
    assert_eq!(spans(&e), [(0, 0, 1), (1, 2, 1), (2, 4, 1), (3, 6, 1), (4, 8, 40), (44, 0, 4)]);
    assert!(near(heard_at(&e, 3.0 / 24.0 + 0.01), 6.0 / 24.0 + 0.01));
    // frame 25: clip frame 29
    assert!(near(heard_at(&e, 1.0), 28.0 / 24.0));
    // the last key held: frame 9's sound, a frame long, again and again
    let l = &mut e.clip_mut().unwrap().layers[0].drawings[0].layers[0];
    let c = l.keyframes.channel_mut(TIME, INT).unwrap();
    c.keys[1].easing = Easing::new(EaseKind::Hold);
    let heard = spans(&e);
    assert_eq!(heard.len(), 48);
    assert!(heard[4..].iter().all(|&(_, from, n)| (from, n) == (8, 1)));
    assert!(near(heard_at(&e, 30.0 / 24.0 + 0.02), 8.0 / 24.0 + 0.02));
    // muted: nothing
    let l = &mut e.clip_mut().unwrap().layers[0].drawings[0].layers[0];
    l.symbol.as_mut().unwrap().muted = true;
    assert!(spans(&e).is_empty());
}

#[test]
fn a_long_scene_is_heard_quickly_enough() {
    use tooncraft_engine::groups::Group;
    use tooncraft_engine::playback::LoopMode;
    let mut e = editor();
    clocked_movie(&mut e, 30.0, 4.0);
    // ten thousand frames (about seven minutes) of the movie going round, in a looping group,
    // beside forty picture rows
    let mut g = e.project.new_row_group("G");
    g.group = Some(Group { end: Some(10_000), looping: Some(LoopMode::Normal), ..Group::default() });
    for k in 0..40 {
        let mut row = e.project.new_animation_layer(&format!("R{k}"));
        row.drawings = (0..50).map(|i| e.project.new_drawing(1 + i * 200, 100)).collect();
        e.clip_mut().unwrap().layers.push(row);
    }
    let clip = e.clip_mut().unwrap();
    clip.layers[0].depth = 1;
    clip.layers.insert(0, g);
    let started = std::time::Instant::now();
    let heard = pieces(&e.project, e.clip().unwrap());
    let whole = started.elapsed();
    // the 4 s movie (96 frames here) round 104 times and a sixteenth
    assert_eq!(heard.len(), 105);
    let started = std::time::Instant::now();
    let step = crate::sound::pieces_in(&e.project, e.clip().unwrap(), 5000, 5000);
    let one = started.elapsed();
    assert_eq!(step.len(), 1);
    eprintln!("sound of 10 000 frames: {whole:?}; of one frame: {one:?}");
    assert!(whole.as_secs_f64() < 1.0, "{whole:?}");
    assert!(one.as_secs_f64() < 0.005, "{one:?}");
}

/// GitHub #91: a video put in the scene and split goes on in its second part from where the
/// first stopped (it played the movie from its start again), its sound with it; at the scene's own
/// rate and at another; one undo step.
#[test]
fn a_video_split_in_the_scene_plays_on_in_its_second_part_with_its_sound() {
    for (fps, at, want) in [(24.0, 11, 11), (30.0, 13, 16)] {
        let mut e = editor();
        let id = e.import_video("v.mov", Vec::new(), movie((64, 48), fps, 2.0, true)).unwrap();
        let sound = e.project.video_sound(id).unwrap().id;
        assert!(e.sound_decoded(sound, Pcm::new(44_100, 1, vec![to_i16(0.5); 88_200])));
        assert_eq!(e.clip().unwrap().layers[0].drawings[0].start, 1);
        e.go_to_frame(at);
        let steps = e.history.len();
        assert!(e.split_drawing());
        assert_eq!(e.history.len(), steps + 1);
        let row = &e.clip().unwrap().layers[0];
        let times: Vec<(u32, u32)> =
            row.drawings.iter().map(|d| (d.start, d.layers[0].symbol.as_ref().unwrap().time)).collect();
        // the second part starts at the movie's frame the first had come to: at 30 fps in a 24 fps
        // scene, 12 frames in is 15 frames of the movie on (frame 16)
        assert_eq!(times, [(1, 1), (at, want)], "{fps} fps");
        // the sound: the second piece from that time into the movie's sound
        let heard = pieces(&e.project, e.clip().unwrap());
        let second = heard.iter().find(|p| (p.at - f64::from(at - 1) / 24.0).abs() < 1e-9).unwrap();
        assert!((second.from - f64::from(want - 1) / f64::from(fps)).abs() < 1e-6, "{fps} fps: {}", second.from);
        // undone: one drawing from the start again
        assert!(e.undo());
        assert_eq!(e.clip().unwrap().layers[0].drawings.len(), 1);
    }
}

/// What the open clip shows and hears of the movie put in it on each of its first `frames` frames:
/// the frame of the movie's clip (one past its last for none), and where in its sound (seconds, a hundredth into
/// the frame).
fn movie_on(e: &Editor, frames: u32) -> Vec<(u32, f64)> {
    let clip = e.clip().unwrap();
    let heard = pieces(&e.project, clip);
    (1..=frames)
        .map(|f| {
            let d = clip.layers[0].drawings.iter().find(|d| d.covers(f)).unwrap();
            let l = &d.layers[0];
            let u = l.symbol.as_ref().unwrap();
            let own = &e.project.symbol(u.clip).unwrap().clip;
            let shown = u.frame_at(&l.keyframes, i64::from(f - d.start), clip.rate(), own.rate(), own.length());
            let t = f64::from(f - 1) / clip.rate() + 0.01;
            let sound = f64::from(tooncraft_engine::audio::mix::mix(&heard, 44_100, 1, t, 1)[0]) * 10.0;
            (shown.min(own.length() + 1), sound)
        })
        .collect()
}

/// GitHub #123: a video cut in the scene plays on from the cut, its picture and its sound, however
/// it is cut (Split Drawing, or Duplicate, which cuts the drawing the frame is in), at its own speed
/// or a frame a frame, starting at a frame of its own, looping round, back and forth or not at all,
/// cut twice, and opened again from its file. To the movie's frame exactly where the scene shows
/// each of them, else to within one.
#[test]
fn a_video_cut_anywhere_plays_on_however_it_runs() {
    use tooncraft_engine::playback::LoopMode;
    const FRAMES: u32 = 70;
    let mut checked = 0;
    for fps in [24.0, 30.0, 12.0] {
        for (looping, mode) in [(true, LoopMode::Normal), (true, LoopMode::Boomerang), (false, LoopMode::Normal)] {
            for (own_rate, time) in [(true, 1), (true, 6), (false, 1)] {
                for duplicate in [false, true] {
                    let mut e = editor();
                    let id = clocked_movie(&mut e, fps, 1.0);
                    let d = &mut e.clip_mut().unwrap().layers[0].drawings[0];
                    d.length = FRAMES;
                    let u = d.layers[0].symbol.as_mut().unwrap();
                    (u.looping, u.mode, u.own_rate, u.time) = (looping, mode, own_rate, time);
                    let whole = movie_on(&e, FRAMES);
                    let exact = fps == 24.0 || !own_rate;
                    let check = |e: &Editor, what: &str| {
                        let what = format!("{fps} fps, {looping} {mode:?} {own_rate} {time} {duplicate}: {what}");
                        for (f, (now, was)) in (1..).zip(movie_on(e, FRAMES).iter().zip(&whole)) {
                            let turns = |a: u32, b: u32| looping && a.min(b) <= 2 && a.max(b) + 2 > fps as u32;
                            let near = now.0.abs_diff(was.0) <= u32::from(!exact);
                            assert!(near || (!exact && turns(now.0, was.0)), "{what}, frame {f}: {now:?}, {was:?}");
                            if exact {
                                assert!((now.1 - was.1).abs() < 0.001, "{what}, frame {f}: {now:?}, {was:?}");
                            }
                        }
                    };
                    for (k, frame) in [38, 15, 53].into_iter().enumerate() {
                        e.go_to_frame(frame);
                        let steps = e.history.len();
                        assert!(if duplicate { e.duplicate_drawing() } else { e.split_drawing() });
                        assert_eq!(e.history.len(), steps + 1);
                        assert_eq!(e.clip().unwrap().layers[0].drawings.len(), k + 2);
                        check(&e, &format!("cut at {frame}"));
                        checked += 1;
                    }
                    let bytes = tooncraft_engine::projfile::write(&e.project, &e.edit_state(), 0).unwrap();
                    let read = tooncraft_engine::projfile::read(&bytes).unwrap();
                    let mut again = editor();
                    again.open(read.project, &read.state);
                    let sound = again.project.video_sound(id).or(again.project.sounds.first()).unwrap().id;
                    assert!(again.sound_decoded(sound, clock(1.0)));
                    check(&again, "opened again");
                    // undone: the one drawing, as it was
                    (0..3).for_each(|_| assert!(e.undo()));
                    assert_eq!(e.clip().unwrap().layers[0].drawings.len(), 1);
                    check(&e, "undone");
                }
            }
        }
    }
    assert_eq!(checked, 3 * 3 * 3 * 2 * 3);
}
