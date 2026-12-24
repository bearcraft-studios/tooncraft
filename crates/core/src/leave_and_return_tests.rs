//! Leaving the app and coming back as a phone short of memory makes it: the app goes out of sight
//! (Home, the recent apps, or a picker another app shows), Android saves as the activity is paused
//! and stopped, the system trims the app's memory and then ends it, and the next run opens the
//! project again. Work done in an animation clip of the Library is where the project opens again,
//! whatever the system did meanwhile.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::library::ProjectConfig;
use crate::library_import::ImportReport;
use crate::media_import::{ImportFor, ImportPath};
use crate::{Phase, PointerEvent, PointerKind, ProjectLibrary, Session};

fn pen(s: &Session, phase: Phase, x: f32, y: f32) {
    s.pointer(PointerEvent {
        id: 1,
        phase,
        kind: PointerKind::Pen,
        x,
        y,
        pressure: 0.5,
        radius: 0.0,
        tilt: 0.0,
        orientation: 0.0,
        time: 0.0,
    });
}

fn stroke(s: &Session, y: f32) {
    pen(s, Phase::Down, 100.0, y);
    pen(s, Phase::Move, 150.0, y);
    pen(s, Phase::Up, 200.0, y);
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tooncraft-leave-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Drawn layers in the whole project (scenes and clips).
fn painted(s: &Session) -> usize {
    s.with(|st| crate::save_guard::Counts::of(&st.editor.project).painted)
}

/// Drawn cells the open clip's timeline shows.
fn shown(s: &Session) -> usize {
    s.timeline().rows.iter().flat_map(|r| &r.cells).filter(|c| !c.clear).count()
}

fn rows(s: &Session) -> Vec<String> {
    s.timeline().rows.iter().map(|r| r.name.clone()).collect()
}

/// The animation clip open, by the UUID its project file knows it by (ids are a session's own).
fn open_clip(s: &Session) -> Option<String> {
    s.with(|st| {
        let id = st.editor.open_symbol()?;
        Some(st.editor.project.file.uuid(tooncraft_engine::projfile::Kind::Object, id))
    })
}

fn config(name: &str) -> ProjectConfig {
    ProjectConfig { name: name.into(), width: 200, height: 100, fps: 12, keyframing: false }
}

/// The project at `path` opened as the app opens it (its screen set up first).
fn opened(path: &str) -> Arc<Session> {
    let s = Session::new();
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.open_project(path.to_owned()).unwrap();
    s
}

/// The app going out of sight as Android tells it: paused (a save), stopped (a save, waited for),
/// then the system's trim once it is out of sight (the project saved, all that can be made again
/// let go of).
fn out_of_sight(s: &Session) {
    s.save().unwrap();
    s.save().unwrap();
    s.save().unwrap();
    s.trim_memory(20);
}

/// A new project of `name` in a library at `dir`, opened and shown.
fn started(dir: &Path, name: &str) -> (Arc<ProjectLibrary>, String, Arc<Session>) {
    let library = ProjectLibrary::new(dir.join("projects").to_string_lossy().into_owned());
    let path = library.create(config(name)).unwrap();
    let s = opened(&path);
    library.settled();
    (library, path, s)
}

/// The system ends the app (no close, no save of its own); the next run's library finds the
/// project it left and opens it.
fn ended_and_opened_again(dir: &Path, s: Arc<Session>, library: Arc<ProjectLibrary>) -> (Option<String>, Arc<Session>) {
    std::mem::forget(s);
    std::mem::forget(library);
    let next = ProjectLibrary::new(dir.join("projects").to_string_lossy().into_owned());
    let found = next.reopen();
    let back = opened(found.as_deref().unwrap_or_default());
    next.settled();
    (found, back)
}

/// A small red picture `name` in `dir`, as a picker hands it over.
fn picture(dir: &Path, name: &str) -> ImportPath {
    let path = dir.join(name);
    std::fs::write(&path, tooncraft_engine::projfile::png::encode(8, 8, &[255, 0, 0, 255].repeat(64)).unwrap())
        .unwrap();
    ImportPath { name: name.into(), path: path.to_string_lossy().into_owned() }
}

/// What an import did, waited for (ten seconds at most).
fn imported(s: &Session) -> ImportReport {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(r) = s.import_done() {
            return r;
        }
        assert!(Instant::now() < until, "the import didn't end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Drawing in a new animation clip of the Library, then its "+" › Import from Photos: the picker
/// covers the app and a phone short of memory ends it behind the picker. The project opened in the
/// scene again, which doesn't show the clip: the work looked gone, and the photo picked went into
/// the scene. It opens in the clip again (as the project file's selected clip says), at its frame,
/// with every drawing, and the photo goes into it.
#[test]
fn work_in_an_animation_clip_is_where_the_project_opens_after_the_system_ends_the_app() {
    let dir = folder("clip");
    let (library, path, s) = started(&dir, "Walk");
    s.open_clip_library();
    assert!(s.create_animation_clip(s.animation_clip_config()));
    let clip = open_clip(&s);
    assert!(clip.is_some());
    let name = s.symbol_path().map(|p| p.current);
    for (frame, y) in [(1, 40.0), (2, 60.0), (3, 80.0)] {
        s.go_to_frame(frame);
        s.add_drawing();
        stroke(&s, y);
    }
    let drawn = painted(&s);
    assert_eq!((drawn, shown(&s)), (3, 3));
    // the picker up, the app ended behind it
    out_of_sight(&s);
    let (found, back) = ended_and_opened_again(&dir, s, library);
    let (back_painted, back_clip, back_shown, frame) =
        (painted(&back), open_clip(&back), shown(&back), back.with(|st| st.editor.frame()));
    println!(
        "opened again: {back_painted} of {drawn} drawings in the project, the clip open {back_clip:?} (left in \
         {clip:?}), {back_shown} shown, at frame {frame}"
    );
    // the photo picked comes in as the editor shows again
    assert!(back.start_import(ImportFor::Library, vec![picture(&dir, "Photo.png")]));
    let report = imported(&back);
    let (in_clip, after) = (open_clip(&back), rows(&back));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(found.as_deref(), Some(path.as_str()));
    // nothing drawn was lost, and it is where the user left it
    assert_eq!(back_painted, drawn);
    assert_eq!(back_clip, clip, "the project opened in the scene, not in the clip left");
    assert_eq!((back_shown, frame), (3, 3));
    assert_eq!(back.symbol_path().map(|p| p.current), name);
    // the photo went into the clip
    assert_eq!((report.clips, report.failed.len()), (1, 0));
    assert_eq!(in_clip, clip);
    assert_eq!(after.first().map(String::as_str), Some("Photo"), "{after:?}");
    // its breadcrumb leads to the first scene
    assert!(back.leave_symbol());
    assert_eq!(open_clip(&back), None);
}

/// The project as left by Projects (saved and let go of): opened again from the projects screen,
/// it is in the clip it was left in.
#[test]
fn a_project_left_in_an_animation_clip_opens_in_it_from_the_projects_screen() {
    let dir = folder("projects");
    let (library, path, s) = started(&dir, "Clip");
    s.add_drawing();
    stroke(&s, 50.0);
    s.open_clip_library();
    assert!(s.create_animation_clip(s.animation_clip_config()));
    let clip = open_clip(&s);
    s.add_drawing();
    stroke(&s, 70.0);
    s.close_project().unwrap();
    library.closed();
    let back = opened(&path);
    let (back_clip, back_shown) = (open_clip(&back), shown(&back));
    // a scene left open stays the scene
    assert!(back.leave_symbol());
    back.close_project().unwrap();
    let scene = opened(&path);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(clip.is_some());
    assert_eq!((back_clip, back_shown), (clip, 1));
    assert_eq!((open_clip(&scene), shown(&scene)), (None, 1));
}

/// A project left by Projects with its timeline expanded: the next one opened in the same session
/// (as the app keeps one) opens with its timeline collapsed, as does the same one opened again. It
/// opened expanded, the editor's first frames slowed by the timeline's rows and pictures, and the
/// canvas's window showed its first frame before the interface looked: the page that covers the
/// window until then stayed over the canvas, every layer hidden (#106).
#[test]
fn a_project_left_with_its_timeline_expanded_leaves_the_next_one_opened_collapsed() {
    let dir = folder("expanded");
    let (library, first, s) = started(&dir, "First");
    let second = library.create(config("Second")).unwrap();
    s.add_drawing();
    stroke(&s, 50.0);
    s.set_timeline_expanded(true);
    assert!(s.timeline().expanded);
    s.close_project().unwrap();
    library.closed();
    // the next project, in the same session
    s.open_project(second).unwrap();
    library.settled();
    let next = s.timeline().expanded;
    s.add_drawing();
    stroke(&s, 60.0);
    let drawn = s.with(|st| crate::gather(st, 0.0).pictures());
    s.set_timeline_expanded(true);
    s.close_project().unwrap();
    library.closed();
    // the first again: collapsed too, its drawing there
    s.open_project(first).unwrap();
    let again = s.timeline().expanded;
    let first_shown = shown(&s);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!next, "the next project opened with the timeline the last one left expanded");
    assert!(drawn > 0, "the next project's drawing is in its frame");
    assert!(!again, "a project opened again opens collapsed");
    assert_eq!(first_shown, 1);
}

/// The project is saved whenever another clip opens (an animation clip made or entered, left by
/// its breadcrumb) and after an import put something in: a save is due at once then, not five
/// seconds after the change is seen (or half a minute later).
#[test]
fn a_save_is_due_at_once_when_a_clip_opens_or_is_left_and_after_an_import() {
    let dir = folder("due");
    let (library, path, s) = started(&dir, "Due");
    std::mem::forget(library);
    s.add_drawing();
    stroke(&s, 50.0);
    assert!(s.save().unwrap());
    let quiet = s.autosave_due();
    // a new animation clip opened to edit
    s.open_clip_library();
    assert!(s.create_animation_clip(s.animation_clip_config()));
    let entered = s.autosave_due();
    let wrote_entered = s.autosave().unwrap();
    s.add_drawing();
    stroke(&s, 60.0);
    assert!(s.save().unwrap());
    // left by its breadcrumb
    assert!(s.leave_symbol());
    let left = s.autosave_due();
    let wrote_left = s.autosave().unwrap();
    // a photo taken in
    assert!(s.start_import(ImportFor::Library, vec![picture(&dir, "Photo.png")]));
    assert_eq!(imported(&s).clips, 1);
    let after_import = s.autosave_due();
    let wrote_import = s.autosave().unwrap();
    // nothing more: half a minute
    let then = s.autosave_due();
    let back = opened(&path);
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "due: quiet {quiet:?}, entered {entered:?}, left {left:?}, after an import {after_import:?}, then {then:?}"
    );
    assert!(quiet.is_some_and(|d| d > 4.0), "{quiet:?}");
    assert_eq!((entered, left, after_import), (Some(0.0), Some(0.0), Some(0.0)));
    assert!(wrote_entered && wrote_left && wrote_import);
    assert!(then.is_some_and(|d| d > 25.0), "{then:?}");
    // the file holds the photo
    assert_eq!(rows(&back).first().map(String::as_str), Some("Photo"));
}

/// An import still reading its files when its project is left (the system's Back while it runs, a
/// file shared to the app) is called off: it was taken into whatever project opened next.
#[test]
fn an_import_under_way_when_its_project_is_left_never_goes_into_the_next() {
    let dir = folder("left");
    let (library, _path, s) = started(&dir, "Left");
    let before = rows(&s);
    assert!(s.start_import(ImportFor::Library, vec![picture(&dir, "Photo.png")]));
    s.close_project().unwrap();
    library.closed();
    let importing_after_leaving = s.importing();
    let other = library.create(config("Other")).unwrap();
    s.open_project(other).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let taken = s.import_done();
    let next = rows(&s);
    // and a new import works there
    assert!(s.start_import(ImportFor::Library, vec![picture(&dir, "Second.png")]));
    let second = imported(&s);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!importing_after_leaving);
    assert!(taken.is_none(), "{taken:?}");
    assert_eq!(next, before);
    assert_eq!(second.clips, 1);
}

/// The system's decoder: a second of sound, 0 of the first `fails` times it is asked.
struct Sounds {
    fails: std::sync::Mutex<u32>,
}

impl crate::video::VideoDecoder for Sounds {
    fn probe(&self, _path: String) -> Option<crate::video::VideoFacts> {
        None
    }

    fn picture(&self, _path: String, _seconds: f64) -> Option<crate::video::VideoPicture> {
        None
    }

    fn sound(&self, _path: String) -> Option<crate::SoundSamples> {
        let mut fails = self.fails.lock().unwrap();
        if *fails > 0 {
            *fails -= 1;
            return None;
        }
        Some(crate::SoundSamples { rate: 44_100, channels: 1, samples: [1, 32].repeat(44_100) })
    }

    fn close(&self, _path: String) {}
}

/// A session with a decoder that fails the first `fails` times, and a project file in `dir` whose
/// sound is kept as an MP3 (read by the system's decoder alone).
fn with_an_mp3(dir: &Path, fails: u32) -> (Arc<Session>, String) {
    use tooncraft_engine::audio::{Pcm, SoundType};
    let made = Session::new();
    made.with(|st| {
        let pcm = Pcm { rate: 44_100, channels: 1, samples: vec![900; 44_100].into() };
        assert!(st.editor.import_sound("Song", &pcm, false));
        let sound = st.editor.project.sounds.first_mut().unwrap();
        sound.kind = SoundType::from_extension("mp3").unwrap();
        sound.bytes = Arc::new(b"an mp3".to_vec());
    });
    let path = dir.join("song.toonsong");
    std::fs::write(&path, made.project_file().unwrap()).unwrap();
    let s = Session::new();
    s.set_video_decoder(Arc::new(Sounds { fails: fails.into() }), dir.join("videos").to_string_lossy().into_owned());
    (s, path.to_string_lossy().into_owned())
}

/// Whether the open project's sound can be heard within ten seconds, the interface asking on.
fn heard(s: &Session) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if s.with(|st| st.editor.project.sounds.iter().all(|x| x.pcm.is_some())) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// A project left and opened again in the same run is heard as the first time: its sounds were
/// asked for once a run, so it was silent until the app was started again.
#[test]
fn a_project_opened_again_in_the_same_run_has_its_sound() {
    let dir = folder("sound-again");
    let (s, path) = with_an_mp3(&dir, 0);
    for open in 1..=3 {
        s.open_project(path.clone()).unwrap();
        assert_eq!(s.with(|st| st.editor.project.sounds.len()), 1);
        assert!(heard(&s), "silent at open {open}");
        s.close_project().unwrap();
    }
}

/// A sound the system's decoder couldn't read at first (taken by another app) is tried again, and
/// what the project keeps of it is untouched meanwhile.
#[test]
fn a_sound_that_couldnt_be_read_at_first_is_tried_again() {
    let dir = folder("sound-tried");
    let (s, path) = with_an_mp3(&dir, 1);
    s.open_project(path).unwrap();
    assert_eq!(s.with(|st| st.editor.project.sounds[0].bytes.to_vec()), b"an mp3");
    assert!(heard(&s), "silent after the first try failed");
    assert_eq!(s.with(|st| st.editor.project.sounds[0].bytes.to_vec()), b"an mp3");
}
