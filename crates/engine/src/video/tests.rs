use std::sync::Mutex;

use super::*;
use crate::clips::InsertAt;
use crate::projfile::Kind;

/// Pictures of one colour each (red = the picture's number), `size` pixels; those in `ready` at
/// once, the others only when waited for (a neighbour ready shows meanwhile).
struct Painted {
    size: (u32, u32),
    ready: Mutex<Vec<u32>>,
    asked: Mutex<Vec<u32>>,
}

impl Painted {
    fn new(size: (u32, u32), ready: &[u32]) -> Arc<Painted> {
        Arc::new(Painted { size, ready: Mutex::new(ready.to_vec()), asked: Mutex::new(Vec::new()) })
    }

    fn paint(&self, index: u32) -> Arc<Raster> {
        let (w, h) = self.size;
        let px: Vec<u8> = (0..w * h).flat_map(|_| [index.min(255) as u8, 10, 20, 255]).collect();
        let mut r = Raster::new(w, h);
        r.paste(0, 0, w, h, &px);
        Arc::new(r)
    }
}

impl FrameSource for Painted {
    fn picture(&self, index: u32, wait: bool) -> Option<(Arc<Raster>, bool)> {
        let mut ready = self.ready.lock().ok()?;
        if wait && !ready.contains(&index) {
            ready.push(index);
        }
        if ready.contains(&index) {
            return Some((self.paint(index), true));
        }
        self.asked.lock().ok()?.push(index);
        ready.iter().copied().filter(|&i| i < index).max().map(|i| (self.paint(i), false))
    }
}

fn project_with_video(fps: f32, seconds: f64, size: (u32, u32), sound: bool) -> (Project, Id, Id) {
    let mut p = Project::new("Test", 64, 48, 24);
    let v = p.add_video("beach.mov", Arc::new(vec![1, 2, 3]), size, fps, seconds).unwrap();
    let clip = p.new_video_clip(v, sound).unwrap();
    (p, v, clip)
}

#[test]
fn a_video_runs_its_whole_frames_each_from_its_time() {
    let v = Video::new(1, "beach", Arc::new(Vec::new()), (1080, 1920), 29.970_03, 12.512);
    // 12.512 s at 29.97 fps: 374.98 frames, 374 whole
    assert_eq!(v.frames(), 374);
    assert_eq!(v.index_at(1), Some(0));
    assert_eq!(v.index_at(374), Some(373));
    assert_eq!(v.index_at(375), None);
    assert_eq!(v.index_at(0), None);
    assert!((v.seconds_of(373) - 12.4458).abs() < 1e-3, "{}", v.seconds_of(373));
    assert_eq!(v.clip_fps(), 30);
    assert_eq!(v.info(), "1080 x 1920px 29.97fps");
    let whole = Video::new(2, "b", Arc::new(Vec::new()), (640, 360), 24.0, 1.0);
    assert_eq!(whole.info(), "640 x 360px 24fps");
    // no rate: 30
    assert_eq!(Video::new(3, "c", Arc::new(Vec::new()), (1, 1), f32::NAN, 1.0).fps, 30.0);
}

#[test]
fn a_video_wider_or_taller_than_4096_is_refused() {
    let mut p = Project::new("Test", 64, 48, 24);
    assert!(p.add_video("a", Arc::new(Vec::new()), (4096, 4096), 30.0, 1.0).is_some());
    assert!(p.add_video("b", Arc::new(Vec::new()), (4097, 100), 30.0, 1.0).is_none());
    assert!(p.add_video("c", Arc::new(Vec::new()), (100, 4097), 30.0, 1.0).is_none());
    assert_eq!(p.videos.len(), 1);
    // no name: the default one
    let id = p.add_video("  ", Arc::new(Vec::new()), (10, 10), 30.0, 1.0).unwrap();
    assert_eq!(p.video(id).unwrap().name, UNNAMED);
}

#[test]
fn a_video_gets_a_clip_of_its_own_named_after_it() {
    let (p, v, clip) = project_with_video(30.0, 2.0, (320, 180), true);
    let s = p.symbol(clip).unwrap();
    assert_eq!((s.width, s.height), (320, 180));
    assert_eq!(s.clip.fps, 30);
    assert_eq!(s.clip.name, "beach.mov");
    assert!(!s.clip.background_visible);
    // top first: the video row, then the movie's sound over the same 60 frames
    let names: Vec<&str> = s.clip.layers.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Video", "Audio"]);
    let video_row = &s.clip.layers[0];
    assert_eq!(video_row.video, Some(v));
    assert!(!video_row.holds_drawings());
    assert_eq!((video_row.drawings[0].start, video_row.drawings[0].length), (1, 60));
    let sound_row = &s.clip.layers[1];
    assert!(sound_row.sound);
    assert_eq!((sound_row.drawings[0].start, sound_row.drawings[0].length), (1, 60));
    let sound = p.video_sound(v).unwrap();
    assert_eq!(sound_row.drawings[0].layers[0].audio.as_ref().unwrap().sound, sound.id);
    assert_eq!(s.clip.length(), 60);
    // its file name: the video's, a slash, its own
    let name = p.file.uuid(Kind::Object, clip);
    let video_name = p.file.uuid(Kind::Object, v);
    assert!(name.starts_with(&format!("{video_name}/")), "{name}");
    assert!(crate::projfile::is_clip_name(&name));
    assert_eq!(p.video_clip_of(v), Some(clip));
    assert_eq!(p.video_of_clip(clip), Some(v));
    // a silent movie: the video row alone
    let (q, _, silent) = project_with_video(30.0, 2.0, (320, 180), false);
    assert_eq!(q.symbol(silent).unwrap().clip.layers.len(), 1);
    assert!(q.sounds.is_empty());
}

#[test]
fn in_a_scene_the_video_plays_at_its_own_rate_from_the_current_frame() {
    let (mut p, v, clip) = project_with_video(30.0, 2.0, (32, 24), false);
    p.videos[0].source = Some(Painted::new((32, 24), &[]));
    let mut scene = p.scenes[0].clone();
    let at = InsertAt { selected: Some(0), frame: 5, first_frame: false, drawing_length: 1, whole_canvas: false };
    let row = p.insert_symbol_row(&mut scene, (64, 48), clip, at).unwrap();
    // 60 frames at 30 fps last trunc(24 / 30 × 60) = 48 frames at 24
    let d = &scene.layers[row].drawings[0];
    assert_eq!((d.start, d.length), (5, 48));
    assert_eq!(scene.layers[row].name, "beach.mov");
    // the symbol's picture: the clip's frame, the video filling it, centred on the canvas
    let shown = p.with_symbols_at(&scene, 5, (64, 48));
    let l = &shown.layers[row].drawings[0].layers[0];
    assert_eq!(l.pixels.pixel(16, 12)[0], 0);
    // a second in (frame 29): the clip's frame 31, the movie's picture 30
    let shown = p.with_symbols_at(&scene, 29, (64, 48));
    assert_eq!(shown.layers[row].drawings[0].layers[0].pixels.pixel(16, 12)[0], 30);
    // inside its clip, past the video's 60 frames: nothing
    let inside = (*p.symbol(clip).unwrap().clip).clone();
    let shown = p.with_symbols_at(&inside, 61, (32, 24));
    assert!(shown.layers[0].drawings[0].layers[0].pixels.is_clear());
    assert_eq!(shown.layers[0].video, Some(v));
}

#[test]
fn a_picture_still_coming_shows_its_neighbour_and_is_drawn_again() {
    let (mut p, _, clip) = project_with_video(24.0, 1.0, (16, 16), false);
    let source = Painted::new((16, 16), &[3]);
    p.videos[0].source = Some(source.clone());
    let mut scene = p.scenes[0].clone();
    let at = InsertAt { selected: Some(0), frame: 1, first_frame: true, drawing_length: 1, whole_canvas: false };
    let row = p.insert_symbol_row(&mut scene, (64, 48), clip, at).unwrap();
    p.scenes[0] = scene;
    let mut pictures = crate::symbol::SymbolPictures::default();
    // frame 6 shows picture 5: not ready, so picture 3 for now, and it is asked for
    p.show_symbols(0, None, 6, &mut pictures);
    assert!(pictures.pending);
    let pixel = |p: &Project| p.scenes[0].layers[row].drawings[0].layers[0].pixels.pixel(8, 8)[0];
    assert_eq!(pixel(&p), 3);
    assert_eq!(*source.asked.lock().unwrap(), [5]);
    // once it is decoded, the next drawing shows it
    source.ready.lock().unwrap().push(5);
    pictures.pending = false;
    p.show_symbols(0, None, 6, &mut pictures);
    assert!(!pictures.pending);
    assert_eq!(pixel(&p), 5);
}

#[test]
fn a_picture_of_another_size_fills_the_clip() {
    let mut v = Video::new(1, "v", Arc::new(Vec::new()), (40, 20), 24.0, 1.0);
    v.source = Some(Painted::new((20, 10), &[0]));
    let (r, exact) = v.picture_at(1, (40, 20), false);
    assert!(exact);
    assert_eq!((r.width(), r.height()), (40, 20));
    assert_eq!(r.pixel(39, 19), [0, 10, 20, 255]);
    // past its frames, or without a source: clear
    assert!(v.picture_at(25, (40, 20), true).0.is_clear());
    v.source = None;
    assert!(v.picture_at(1, (40, 20), true).0.is_clear());
}

#[test]
fn deleting_a_video_leaves_its_clip_showing_nothing() {
    let (mut p, v, clip) = project_with_video(24.0, 1.0, (16, 16), false);
    p.videos[0].source = Some(Painted::new((16, 16), &[0]));
    assert!(p.delete_video(v));
    assert!(!p.delete_video(v));
    assert!(p.symbol(clip).is_some());
    let picture = p.symbol_picture(clip, 1).unwrap();
    assert!(picture.is_clear());
}

#[test]
fn a_movie_the_system_names_no_length_or_rate_runs_as_long_as_its_own_boxes_say() {
    // 2 s of pictures at 24 fps; the system named neither its length nor its rate
    let movie = Arc::new(crate::export::movie::plain_movie(48, 24));
    let mut p = Project::new("Test", 64, 48, 24);
    let v = p.add_video("beach", movie.clone(), (320, 240), 0.0, 0.0).unwrap();
    let video = p.video(v).unwrap();
    assert_eq!((video.duration, video.fps, video.frames()), (2.0, 24.0, 48));
    // its clip's video row and its own sound over its whole frames, not one
    let clip = p.new_video_clip(v, true).unwrap();
    let rows: Vec<(u32, u32)> =
        p.symbol(clip).unwrap().clip.layers.iter().map(|r| (r.drawings[0].start, r.drawings[0].length)).collect();
    assert_eq!(rows, [(1, 48), (1, 48)]);
    assert_eq!(p.video_sound(v).unwrap().duration, 2.0);
    // a rate named and a length not (or not a number): the length the movie's, the rate as named
    for no_length in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let v = p.add_video("sea", movie.clone(), (320, 240), 30.0, no_length).unwrap();
        let video = p.video(v).unwrap();
        assert_eq!((video.duration, video.fps, video.frames()), (2.0, 30.0, 60), "{no_length}");
    }
    // a length and rate named: as named, the movie not read
    let v = p.add_video("sky", movie, (320, 240), 25.0, 3.0).unwrap();
    assert_eq!(p.video(v).map(|v| (v.duration, v.fps)), Some((3.0, 25.0)));
    // no length named by the system or the movie: refused (its clip would show nothing)
    let before = p.videos.len();
    assert_eq!(p.add_video("x", Arc::new(b"movie bytes".to_vec()), (320, 240), 30.0, 0.0), None);
    assert_eq!(p.videos.len(), before);
}

#[test]
fn a_videos_own_sound_made_as_short_as_its_kept_length_is_made_as_long_as_the_video() {
    let movie = Arc::new(crate::export::movie::plain_movie(48, 24));
    let mut p = Project::new("Test", 64, 48, 24);
    // a video as one taken in with no length was kept: its clip's rows one frame long
    let id = p.new_id();
    p.videos.push(Video { duration: 0.0, ..Video::new(id, "beach", movie, (320, 240), 24.0, 1.0) });
    let clip = p.new_video_clip(id, true).unwrap();
    let sound_row = |p: &Project| {
        let d = &p.symbol(clip).unwrap().clip.layers[1].drawings[0];
        (d.start, d.length)
    };
    assert_eq!(sound_row(&p), (1, 1));
    // no length yet: nothing to do
    assert!(!p.lengthen_own_sound(id, 1));
    // its length found: its own sound over its 48 frames
    p.videos[0].duration = 2.0;
    assert!(p.lengthen_own_sound(id, 1));
    assert_eq!(sound_row(&p), (1, 48));
    // a sound row the person changed since is theirs: left
    p.symbol_mut(clip).unwrap().clip.layers[1].drawings[0].length = 12;
    assert!(!p.lengthen_own_sound(id, 1));
    assert_eq!(sound_row(&p), (1, 12));
    // made for a length kept too short (3 frames): as long as the video too
    p.symbol_mut(clip).unwrap().clip.layers[1].drawings[0].length = 3;
    assert!(p.lengthen_own_sound(id, 3));
    assert_eq!(sound_row(&p), (1, 48));
}

#[test]
fn a_length_a_system_names_far_shorter_than_the_movies_own_is_the_movies() {
    // 3 s at 30 fps, as its boxes say
    let movie = crate::export::movie::plain_movie(90, 30);
    // the system's length near the movie's (its edits, its sound's priming): the system's
    for named in [3.0, 2.9, 3.2, 2.1] {
        assert_eq!(timing_of(30.0, named, &movie), (30.0, named), "{named}");
    }
    // none, or far shorter (a system reading a movie in fragments gave its first one's 0.067 s):
    // the movie's
    for named in [0.0, -1.0, f64::NAN, 0.0667, 1.9] {
        assert_eq!(timing_of(30.0, named, &movie), (30.0, 3.0), "{named}");
    }
    // a rate not named: the movie's; named, as named
    assert_eq!(timing_of(0.0, 3.0, &movie), (30.0, 3.0));
    assert_eq!(timing_of(f32::NAN, 0.0, &movie), (30.0, 3.0));
    assert_eq!(timing_of(25.0, 0.0, &movie), (25.0, 3.0));
    // not a movie its boxes say anything of: as named, else 30 fps and no length
    assert_eq!(timing_of(24.0, 2.0, b"movie"), (24.0, 2.0));
    assert_eq!(timing_of(0.0, 0.0, b"movie"), (DEFAULT_FPS, 0.0));
}
