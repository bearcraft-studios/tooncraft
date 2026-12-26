use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::*;
use crate::editor::LibraryTab;
use crate::sound_api::SoundSamples;
use crate::video::{VideoFacts, VideoPicture};
use tooncraft_engine::audio::{to_i16, wav};

/// Movies (any name with "movie" in it) of 320 × 180 at 30 fps, two seconds with sound, 4100 wide
/// when "big" is in the name, their length and rate not named when "nolength" is (as a system
/// that can't read them says); every file's sound a second of 48 kHz mono. While `hold` is set,
/// reading what a file is waits.
#[derive(Default)]
struct Fake {
    hold: AtomicBool,
}

impl VideoDecoder for Fake {
    fn probe(&self, path: String) -> Option<VideoFacts> {
        while self.hold.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        if !path.contains("movie") {
            return None;
        }
        let width = if path.contains("big") { 4100 } else { 320 };
        let (fps, duration) = if path.contains("nolength") { (0.0, 0.0) } else { (30.0, 2.0) };
        Some(VideoFacts { width, height: 180, fps, duration, has_sound: true })
    }

    fn picture(&self, _path: String, _seconds: f64) -> Option<VideoPicture> {
        None
    }

    fn sound(&self, _path: String) -> Option<SoundSamples> {
        let level = to_i16(0.25).to_le_bytes();
        Some(SoundSamples { rate: 48_000, channels: 1, samples: level.repeat(48_000) })
    }

    fn close(&self, _path: String) {}
}

/// A folder of files for one test, made empty.
fn folder(test: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tooncraft-import-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn file(dir: &std::path::Path, name: &str, bytes: &[u8]) -> ImportPath {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    ImportPath { name: name.to_owned(), path: path.to_string_lossy().into_owned() }
}

fn png() -> Vec<u8> {
    tooncraft_engine::projfile::png::encode(2, 2, &[255, 0, 0, 255].repeat(4)).unwrap()
}

/// Half a second of 22.05 kHz mono as a WAV file.
fn wav_file() -> Vec<u8> {
    wav::encode(&Pcm::new(22_050, 1, vec![to_i16(0.5); 11_025]))
}

fn session(decoder: Arc<Fake>) -> Arc<Session> {
    let s = Session::new();
    let dir = std::env::temp_dir().join(format!("tooncraft-import-decoded-{}", std::process::id()));
    s.set_video_decoder(decoder, dir.to_string_lossy().into_owned());
    s
}

/// What the import did, waited for (five seconds at most).
fn done(s: &Session) -> ImportReport {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(r) = s.import_done() {
            return r;
        }
        assert!(Instant::now() < until, "the import didn't end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn row_names(s: &Session) -> Vec<String> {
    s.edit(|e| e.clip().unwrap().layers.iter().map(|r| r.name.clone()).collect())
}

#[test]
fn several_files_from_the_library_stay_in_its_open_folder() {
    let s = session(Arc::new(Fake::default()));
    s.open_clip_library();
    let shelf = s.add_library_folder().unwrap();
    assert!(!s.library_tap(shelf));
    let dir = folder("library");
    let files = vec![
        file(&dir, "beach movie.mov", b"movie bytes"),
        file(&dir, "Clap.wav", &wav_file()),
        file(&dir, "Song.mp3", b"ID3 not really"),
        file(&dir, "Rock.png", &png()),
        file(&dir, "notes.txt", b"words"),
        file(&dir, "big movie.mp4", b"movie"),
    ];
    assert!(s.start_import(ImportFor::Library, files));
    let report = done(&s);
    assert_eq!((report.clips, report.videos, report.sounds, report.others), (1, 1, 2, 0));
    // one alert: the first file that wasn't taken; the Library stays open
    assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
    assert!(report.failed[0].starts_with("notes.txt: "));
    assert!(!report.close_library);
    // nothing put into the open clip
    assert_eq!(row_names(&s), ["Layer 1"]);
    s.edit(|e| {
        // the movie as given, its facts, its clip
        let v = &e.project.videos[0];
        assert_eq!((v.name.as_str(), v.width, v.height, v.frames(), v.bytes.len()), ("beach movie", 320, 180, 60, 11));
        let clip = e.project.video_clip_of(v.id).unwrap();
        // the sounds kept at 44.1 kHz: half a second and a second
        let kept: Vec<(&str, usize)> =
            e.library_sounds().map(|x| (x.name.as_str(), x.pcm.as_ref().map_or(0, |p| p.frames()))).collect();
        assert_eq!(kept, [("Clap", 22_050), ("Song", 44_100)]);
        // in the open folder: the picture's clip, the video's clip and both sounds (the video
        // itself at the top of Videos); the tab as it was
        let held = e.project.folder_items(Some(shelf));
        assert_eq!(held.len(), 4, "{held:?}");
        assert!(held.contains(&tooncraft_engine::folders::FolderItem::Clip(clip)));
        assert_eq!(e.clip_library().tab, LibraryTab::AnimationClips);
        // the picture's clip as Add Layer › Image makes it: its row "Image", its paper hidden
        let rock = e.project.symbols.iter().find(|x| x.clip.name == "Rock").unwrap();
        assert_eq!((rock.clip.layers[0].name.as_str(), rock.clip.background_visible), ("Image", false));
        // one undo step takes it all away
        assert!(e.undo());
        assert!(e.project.videos.is_empty() && e.library_sounds().next().is_none() && e.project.symbols.is_empty());
    });
}

#[test]
fn one_file_from_the_library_goes_into_the_open_clip_too_and_the_library_closes() {
    let s = session(Arc::new(Fake::default()));
    let dir = folder("one");
    s.open_clip_library();
    // a movie: its clip as a symbol row named after it
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "walk movie.mov", b"movie")]));
    let report = done(&s);
    assert_eq!((report.videos, report.close_library), (1, true));
    assert_eq!(row_names(&s), ["walk movie", "Layer 1"]);
    // undone: the row goes, the video and its clip stay
    assert!(s.edit(|e| e.undo()));
    assert_eq!(row_names(&s), ["Layer 1"]);
    assert!(s.edit(|e| e.project.videos.len() == 1 && e.project.symbols.len() == 1));
    // a sound: a new sound row at the top, a second long (24 frames)
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Theme.m4a", b"....ftypM4A ")]));
    assert_eq!(done(&s).sounds, 1);
    let (name, length) = s.edit(|e| {
        let row = &e.clip().unwrap().layers[0];
        (row.name.clone(), row.drawings[0].length)
    });
    assert_eq!((name.as_str(), length), ("Theme", 24));
    // a picture: as Add Layer › Image puts it (a symbol row "Rock")
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Rock.png", &png())]));
    assert!(done(&s).close_library);
    assert_eq!(row_names(&s)[0], "Rock");
    // a see-through one goes in whole: one red pixel in a clear 4 × 4 corner keeps its place
    let mut dot = [0u8; 4 * 16];
    dot[..4].copy_from_slice(&[255, 0, 0, 255]);
    let dot = tooncraft_engine::projfile::png::encode(4, 4, &dot).unwrap();
    s.open_clip_library();
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Dot.png", &dot)]));
    assert!(done(&s).close_library);
    let pivot = s.edit(|e| e.clip().unwrap().layers[0].drawings[0].layers[0].transform.pivot);
    assert_eq!(pivot, Some(tooncraft_engine::geom::Vec2::new(2.0, 2.0)));
    // one that can't be taken: told, the Library stays
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "notes.txt", b"x")]));
    let report = done(&s);
    assert_eq!((report.failed.len(), report.close_library), (1, false));
}

#[test]
fn the_sheet_shows_at_once_with_each_files_title_and_cancel_keeps_what_was_read() {
    let fake = Arc::new(Fake::default());
    let s = session(fake.clone());
    let dir = folder("cancel");
    fake.hold.store(true, Ordering::SeqCst);
    let files = vec![file(&dir, "Rock.png", &png()), file(&dir, "walk movie.mov", b"movie")];
    assert!(s.start_import(ImportFor::Library, files));
    // a second import waits for the first
    assert!(!s.start_import(ImportFor::Library, Vec::new()));
    // at once, with Cancel; the picture read (half the bar), the movie being looked at: "Importing"
    assert!(s.progress_sheet().unwrap().cancellable);
    // the bar reaches half once the picture's bytes are in, still "Importing Image" while it is
    // decoded; "Importing" once the picture is done
    let until = Instant::now() + Duration::from_secs(5);
    let reading = |p: &ProgressSheet| p.fraction < 0.5 || p.title == IMPORTING_IMAGE;
    while s.progress_sheet().is_some_and(|p| reading(&p)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    let sheet = s.progress_sheet().unwrap();
    assert_eq!((sheet.title.as_str(), sheet.fraction), ("Importing", 0.5));
    s.cancel_import();
    fake.hold.store(false, Ordering::SeqCst);
    // the picture read before Cancel goes in; the movie doesn't; nothing is told
    let report = done(&s);
    assert_eq!((report.clips, report.videos, report.failed.len(), report.close_library), (1, 0, 0, false));
    assert!(!s.importing() && s.progress_sheet().is_none());
    assert!(s.edit(|e| e.project.videos.is_empty() && e.project.symbols.len() == 1));
    // Add Layer › Video: "Importing Video Clip" from the start
    fake.hold.store(true, Ordering::SeqCst);
    assert!(s.start_import(ImportFor::Video, vec![file(&dir, "run movie.mov", b"movie")]));
    assert_eq!(s.progress_sheet().unwrap().title, "Importing Video Clip");
    fake.hold.store(false, Ordering::SeqCst);
    assert_eq!(done(&s).videos, 1);
}

#[test]
fn the_bar_moves_over_the_files_and_through_a_long_one() {
    let job = Job::new(ImportFor::Library, 4);
    let dir = folder("bar");
    // three blocks and a half, read from a quarter of the bar over half of it
    let long = file(&dir, "long.bin", &vec![7u8; BLOCK * 7 / 2]);
    let bytes = read_file(&job, &long.path, 0.25, 0.5).unwrap();
    assert_eq!(bytes.len(), BLOCK * 7 / 2);
    assert_eq!(*job.progress.lock(), 0.75);
    // four pictures: the first's share a quarter, all of them the whole bar; a picture's title
    let files: Vec<ImportPath> = (0..4).map(|i| file(&dir, &format!("p{i}.png"), &png())).collect();
    assert!(take(&job, None, ImportFor::Library, &files[0], (0.0, 0.25)).is_ok());
    assert_eq!((*job.progress.lock(), *job.title.lock()), (0.25, IMPORTING_IMAGE));
    let g = gather(&job, None, ImportFor::Library, &files);
    assert_eq!((g.taken.len(), g.failed), (4, None));
    assert_eq!((*job.progress.lock(), *job.title.lock()), (1.0, IMPORTING));
    // called off: the file isn't read, nothing told
    job.cancelled.store(true, Ordering::SeqCst);
    assert_eq!(read_file(&job, &long.path, 0.0, 1.0), Err(String::new()));
    let g = gather(&job, None, ImportFor::Library, &files);
    assert!(g.taken.is_empty() && g.failed.is_none());
}

#[test]
fn add_layer_video_and_add_audio_go_through_the_sheet_too() {
    let s = session(Arc::new(Fake::default()));
    let dir = folder("layers");
    assert!(s.start_import(ImportFor::Video, vec![file(&dir, "walk movie.mov", b"movie")]));
    let report = done(&s);
    assert_eq!((report.videos, report.failed.len(), report.close_library), (1, 0, false));
    assert_eq!(row_names(&s)[0], "walk movie");
    assert!(s.start_import(ImportFor::Audio, vec![file(&dir, "Theme.m4a", b"....ftypM4A ")]));
    assert_eq!(done(&s).sounds, 1);
    assert_eq!(row_names(&s)[0], "Theme");
    // a file that isn't a movie: told
    assert!(s.start_import(ImportFor::Video, vec![file(&dir, "notes.mov", b"x")]));
    let report = done(&s);
    assert_eq!(report.failed, ["notes.mov: The file isn't a video that can be imported, or it is damaged."]);
}

/// A PSD 1920 x 1080 holding a red block (layer "Red") over its paper.
fn psd_file() -> Vec<u8> {
    use tooncraft_engine::export::psd::{PsdFile, PsdKind, PsdLayer, PsdTimeline, psd_file};
    let mut red = tooncraft_engine::raster::Raster::new(1920, 1080);
    red.paste(10, 10, 4, 4, &[255, 0, 0, 255].repeat(16));
    let layer = |name, kind| PsdLayer {
        name,
        kind,
        opacity: 1.0,
        visible: true,
        blend: Some(tooncraft_engine::brush::BlendMode::Normal),
        clipped: false,
        alpha_locked: false,
        timing: None,
    };
    let layers = [layer("Red", PsdKind::Pixels(&red)), layer("Background", PsdKind::Solid([255; 3]))];
    psd_file(&PsdFile {
        width: 1920,
        height: 1080,
        app: "Test",
        layers: &layers,
        composite: None,
        timeline: PsdTimeline::Still,
        linked: &[],
    })
}

#[test]
fn a_psd_from_the_library_goes_into_the_open_clip_as_one_undo_step() {
    let s = session(Arc::new(Fake::default()));
    s.open_clip_library();
    let dir = folder("psd");
    let before = row_names(&s);
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Poster.psd", &psd_file())]));
    let report = done(&s);
    assert_eq!((report.clips, report.failed.len(), report.notes.len()), (1, 0, 0));
    assert!(report.close_library);
    // the selected row has a drawing at frame 1: a new row at the top, one frame long, holding the
    // file's layers, selected
    let mut rows = vec!["Layer 2".to_owned()];
    rows.extend(before.iter().cloned());
    assert_eq!(row_names(&s), rows);
    let (span, layers, selected): ((u32, u32), Vec<String>, usize) = s.edit(|e| {
        let d = &e.clip().unwrap().layers[0].drawings[0];
        ((d.start, d.length), d.layers.iter().map(|l| l.name.clone()).collect(), e.selected_layer())
    });
    assert_eq!(
        (span, layers.as_slice(), selected),
        ((1, 1), ["Red".to_owned(), "Background".to_owned()].as_slice(), 0)
    );
    // one undo step takes it all away
    s.undo();
    assert_eq!(row_names(&s), before);
    // a file that isn't one the app reads: told why
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Bad.psd", b"8BPS\0\x01 not really")]));
    let report = done(&s);
    assert_eq!(report.failed, ["Bad.psd: the file is damaged, or isn't a PSD the app reads"]);
    assert!(crate::library_import::library_import_endings(false).contains(&"psd".to_owned()));
}

#[test]
fn a_psd_picked_for_add_layer_image_comes_in_with_its_layers() {
    // the system's picture pickers offer PSDs (they have a picture's media type): Add Layer › Image
    // takes one as the Library does, its layers kept, one undo step
    let s = session(Arc::new(Fake::default()));
    let before = row_names(&s);
    assert!(s.import_image("Poster.psd".into(), psd_file()));
    let layers: Vec<String> =
        s.edit(|e| e.clip().unwrap().layers[0].drawings[0].layers.iter().map(|l| l.name.clone()).collect());
    assert_eq!(layers, ["Red", "Background"]);
    assert_eq!(row_names(&s).len(), before.len() + 1);
    assert!(s.edit(|e| e.undo()));
    assert_eq!(row_names(&s), before);
    // a PSD without its ending, known by how it starts
    assert!(s.import_image("Poster".into(), psd_file()));
    assert_eq!(row_names(&s).len(), before.len() + 1);
    // one that can't be read: refused, nothing put in
    assert!(!s.import_image("Bad.psd".into(), b"8BPS\x00\x01 not really".to_vec()));
    assert_eq!(row_names(&s).len(), before.len() + 1);
    // the desktop's dialog for it offers PSDs; Image Sequence's doesn't
    let endings = crate::library_import::image_import_endings();
    assert!(
        endings.contains(&"psd".to_owned())
            && endings.contains(&"psb".to_owned())
            && endings.contains(&"png".to_owned())
    );
    assert!(!crate::library_import::picture_import_endings().contains(&"psd".to_owned()));
}

#[test]
fn a_project_file_comes_into_the_open_project_whole_and_the_library_stays_open() {
    let s = session(Arc::new(Fake::default()));
    let dir = folder("project");
    // a project of the open one's size and rate: a scene with a row, a clip in a folder
    let (w, h, fps) = s.edit(|e| (e.project.width, e.project.height, e.project.scenes[0].fps));
    let mut src = tooncraft_engine::project::Project::new("Other", w, h, fps);
    src.scenes[0].layers[0].name = "Theirs".to_owned();
    let clip = src.new_clip("Walk", (w, h), fps);
    let f = src.new_folder("Moves", None, 1);
    src.move_to_folder(&[tooncraft_engine::folders::FolderItem::Clip(clip)], Some(f), 1);
    let bytes = tooncraft_engine::projfile::write(&src, &Default::default(), 0).unwrap();
    s.open_clip_library();
    let scenes = s.edit(|e| e.project.scenes.len());
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Other.tsproj", &bytes)]));
    let report = done(&s);
    assert_eq!((report.clips, report.close_library), (2, false), "{:?}", report.failed);
    assert!(report.failed.is_empty());
    s.edit(|e| {
        // its scene after ours, its clip and folder; nothing in the open scene
        assert_eq!(e.project.scenes.len(), scenes + 1);
        assert_eq!(e.project.scenes.last().unwrap().layers[0].name, "Theirs");
        assert!(e.project.symbols.iter().any(|s| s.clip.name == "Walk"));
        assert!(e.project.folders.iter().any(|f| f.name == "Moves"));
        // and saved: read back the same
        let saved = tooncraft_engine::projfile::write(&e.project, &Default::default(), 0).unwrap();
        let back = tooncraft_engine::projfile::read(&saved).unwrap().project;
        assert_eq!(back.scenes.len(), scenes + 1);
        assert_eq!(back.scenes.last().unwrap().layers[0].name, "Theirs");
        let walk = back.symbols.iter().find(|s| s.clip.name == "Walk").unwrap().clip.id;
        let moves = back.folders.iter().find(|f| f.name == "Moves").unwrap();
        assert_eq!(moves.children, [tooncraft_engine::folders::FolderItem::Clip(walk)]);
    });
    assert_eq!(row_names(&s), ["Layer 1"]);
    // one undo takes it all out
    assert!(s.edit(|e| e.undo()));
    assert_eq!(s.edit(|e| e.project.scenes.len()), scenes);
    assert!(s.edit(|e| e.project.folders.is_empty()));
    // a damaged file: told, nothing taken
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Broken.tsproj", &bytes[..bytes.len() / 2])]));
    let report = done(&s);
    assert_eq!(report.clips, 0);
    assert!(report.failed[0].contains(crate::library_import::UNREADABLE_PROJECT), "{:?}", report.failed);
}

#[test]
fn a_file_that_wants_ffmpeg_says_so_and_is_not_blamed() {
    // a decoder that reads nothing, as the desktop's does on Linux where ffmpeg isn't installed
    struct Nothing;
    impl VideoDecoder for Nothing {
        fn probe(&self, _path: String) -> Option<VideoFacts> {
            None
        }
        fn picture(&self, _path: String, _seconds: f64) -> Option<VideoPicture> {
            None
        }
        fn sound(&self, _path: String) -> Option<SoundSamples> {
            None
        }
        fn close(&self, _path: String) {}
    }
    let s = Session::new();
    let dir = folder("ffmpeg");
    s.set_video_decoder(Arc::new(Nothing), dir.to_string_lossy().into_owned());
    let told = |target, name: &str| {
        assert!(s.start_import(target, vec![file(&dir, name, b"not read here")]));
        done(&s).failed.pop().unwrap()
    };
    assert!(told(ImportFor::Video, "Beach.mp4").contains("damaged"));
    assert!(told(ImportFor::Audio, "Song.mp3").contains("couldn't be read"));
    s.set_wants_ffmpeg(|p| !p.to_string_lossy().contains("Broken"));
    let files = [(ImportFor::Video, "Beach.mp4"), (ImportFor::Audio, "Song.mp3"), (ImportFor::Library, "Beach.mov")];
    for (target, name) in files {
        let why = told(target, name);
        assert!(why.contains(crate::video_api::NEEDS_FFMPEG) && !why.contains("damaged"), "{name}: {why}");
    }
    // one that is itself at fault is still told of
    assert!(told(ImportFor::Video, "Broken.mp4").contains("damaged"));
}

#[test]
fn a_project_file_renamed_on_its_way_comes_in_by_what_it_holds() {
    // a download or a share hands a project file over as "….zip" or with no ending at all: the
    // Library's Import takes it as a project all the same (GitHub #30)
    let s = session(Arc::new(Fake::default()));
    let dir = folder("renamed");
    let (w, h, fps) = s.edit(|e| (e.project.width, e.project.height, e.project.scenes[0].fps));
    let mut src = tooncraft_engine::project::Project::new("Theirs", w, h, fps);
    src.new_clip("Run Cycle", (w, h), fps);
    let bytes = tooncraft_engine::projfile::write(&src, &Default::default(), 0).unwrap();
    for name in ["Theirs.tsproj.zip", "Theirs.zip", "Theirs", "Theirs.data"] {
        let symbols = s.edit(|e| e.project.symbols.len());
        assert!(s.start_import(ImportFor::Library, vec![file(&dir, name, &bytes)]));
        let report = done(&s);
        assert!(report.failed.is_empty(), "{name}: {:?}", report.failed);
        assert_eq!(report.clips, 2, "{name}");
        s.edit(|e| {
            assert_eq!(e.project.symbols.len(), symbols + 1, "{name}");
            assert_eq!(e.project.symbols.last().unwrap().clip.name, "Run Cycle", "{name}");
        });
    }
    // a zip that holds no project is still told, as a file the Library doesn't read
    let mut other = tooncraft_engine::projfile::ZipWriter::new(0);
    other.file("notes.txt", b"hello");
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Notes.zip", &other.finish())]));
    let report = done(&s);
    assert_eq!((report.clips, report.failed.len()), (0, 1), "{:?}", report.failed);
    // the desktop's file dialog and drops offer such files
    assert!(crate::library_import::library_import_endings(false).contains(&"zip".to_owned()));
    assert!(!crate::library_import::library_import_endings(true).contains(&"zip".to_owned()));
}

#[test]
fn svg_files_from_the_library_and_add_layer_image_go_into_the_open_clips_drawing() {
    let s = session(Arc::new(Fake::default()));
    s.open_clip_library();
    let dir = folder("svg");
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><circle id="dot" cx="10" cy="10" r="5" fill="#ff0000"/></svg>"##;
    let before = row_names(&s);
    let layers = |s: &Session| s.edit(|e| e.drawing_layers().into_iter().map(|l| l.name).collect::<Vec<_>>());
    assert_eq!(layers(&s), ["Layer 1"]);
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Dot.svg", svg)]));
    let report = done(&s);
    assert_eq!((report.clips, report.failed.len()), (1, 0));
    assert!(report.close_library);
    // the selected row's drawing: the file's group on top (folded: the panel lists it alone)
    assert_eq!(row_names(&s), before);
    assert_eq!(layers(&s), ["Dot", "Layer 1"]);
    s.undo();
    assert_eq!(layers(&s), ["Layer 1"]);
    // one that can't be read: told why
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Bad.svg", b"<svg")]));
    let report = done(&s);
    assert_eq!(report.failed, [format!("Bad.svg: {}", crate::editor::svg_import::UNREADABLE_SVG)]);
    // Add Layer › Image takes one too, by its ending or what it starts with
    assert!(s.import_image("Dot.svg".to_owned(), svg.to_vec()));
    assert!(s.import_image("drawing".to_owned(), svg.to_vec()));
    assert_eq!(layers(&s), ["drawing", "Dot", "Layer 1"]);
    assert!(!s.import_image("Bad.svg".to_owned(), b"<svg".to_vec()));
    // the pickers offer them
    assert!(crate::library_import::library_import_endings(false).contains(&"svg".to_owned()));
    assert!(crate::library_import::picture_import_endings().contains(&"svg".to_owned()));
    // an image sequence of SVG files: a frame each
    assert!(s.start_import(ImportFor::ImageSequence, vec![file(&dir, "a1.svg", svg), file(&dir, "a2.svg", svg)]));
    let report = done(&s);
    assert_eq!(report.clips, 2);
    assert_eq!(row_names(&s)[0], "Image Sequence");
}

/// A pack of `clips` clips of the open project's size and rate, as a project file.
fn asset_pack(s: &Session, clips: usize) -> Vec<u8> {
    let (w, h, fps) = s.edit(|e| (e.project.width, e.project.height, e.project.scenes[0].fps));
    let mut src = tooncraft_engine::project::Project::new("Pack", w, h, fps);
    for i in 0..clips {
        src.new_clip(&format!("Pose {i}"), (w, h), fps);
    }
    tooncraft_engine::projfile::write(&src, &Default::default(), 0).unwrap()
}

#[test]
fn an_asset_pack_the_memory_free_cant_hold_is_refused_before_any_of_it_is_read() {
    let s = session(Arc::new(Fake::default()));
    let dir = folder("pack");
    let pack = asset_pack(&s, 12);
    let len = pack.len() as u64;
    // as large as the pack, but no project inside: read at all, it couldn't be taken in
    let junk = file(&dir, "Junk.tsproj", &vec![7u8; pack.len()]);
    let pack = file(&dir, "Pack.tsproj", &pack);
    let short = len * crate::OPEN_SHARE - 1;
    for f in [&junk, &pack] {
        let job = Job::new(ImportFor::Library, 1).within(Some(short));
        let got = gather(&job, None, ImportFor::Library, std::slice::from_ref(f));
        assert!(got.taken.is_empty());
        // told as memory, not as an unreadable file: the gate stopped it before a byte was read
        let why = got.failed.unwrap();
        assert!(why.contains("not enough memory") && !why.contains(crate::library_import::UNREADABLE_PROJECT), "{why}");
    }
    // with room for it, the pack comes in whole, and junk is told as such
    let job = Job::new(ImportFor::Library, 1).within(Some(len * crate::OPEN_SHARE));
    let got = gather(&job, None, ImportFor::Library, std::slice::from_ref(&pack));
    assert!(got.failed.is_none(), "{:?}", got.failed);
    match got.taken.as_slice() {
        [Taken::Project(p)] => assert_eq!(p.symbols.len(), 12),
        other => panic!("taken {}", other.len()),
    }
    let job = Job::new(ImportFor::Library, 1).within(Some(len * crate::OPEN_SHARE));
    let why = gather(&job, None, ImportFor::Library, &[junk]).failed.unwrap();
    assert!(why.contains(crate::library_import::UNREADABLE_PROJECT), "{why}");
}

#[test]
fn a_second_copy_of_a_pack_on_the_projects_screen_is_read_again_only_within_the_memory_free() {
    let s = session(Arc::new(Fake::default()));
    let dir = folder("pack-again");
    let library = crate::library::ProjectLibrary::new(dir.join("projects").to_string_lossy().into_owned());
    let pack = asset_pack(&s, 12);
    let len = pack.len() as u64;
    let short = crate::MemoryFacts { total: Some(8 << 30), available: Some(len * crate::OPEN_SHARE - 1), app: None };
    s.with(|st| st.memory = short);
    // the first copy is kept as it came, never read whole
    assert!(library.import_file(s.clone(), "Pack.tsproj".into(), pack.clone(), 1).is_ok());
    // a second takes an id of its own, read and written again: not within this little memory
    match library.import_file(s.clone(), "Pack.tsproj".into(), pack.clone(), 1) {
        Err(crate::FileError::NotEnoughMemory { .. }) => {}
        other => panic!("{other:?}"),
    }
    s.with(|st| st.memory.available = Some(len * crate::OPEN_SHARE));
    assert!(library.import_file(s.clone(), "Pack.tsproj".into(), pack, 1).is_ok());
}

#[test]
fn the_android_app_is_offered_every_file_the_projects_screen_takes_by_its_ending() {
    // a file opened with the app from a file manager that gives its path: each ending the
    // projects screen's Import takes is in the manifest's list (a renamed project comes as a zip,
    // by its media type)
    let manifest = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../android/app/src/main/AndroidManifest.xml"),
    )
    .unwrap();
    for ending in crate::library::projects_import_endings() {
        if ending == crate::library_import::PROJECT_RENAMED_ENDING {
            assert!(manifest.contains(r#"android:mimeType="application/zip""#));
            continue;
        }
        let pattern = format!(r#"android:pathPattern=".*\\.{ending}""#);
        assert!(manifest.contains(&pattern), "{ending} isn't offered");
    }
}

/// An MP4 movie of `frames` stand-in pictures at `fps`, as its own boxes time them, with a sound
/// track (stand-in units) when `sound`.
fn timed_movie(frames: u32, fps: u32, sound: bool) -> Vec<u8> {
    use tooncraft_engine::export::movie::{Container, MovieWriter};
    let annexb =
        |units: &[&[u8]]| -> Vec<u8> { units.iter().flat_map(|u| [&[0u8, 0, 0, 1][..], u].concat()).collect() };
    let mut w = MovieWriter::new(std::io::Cursor::new(Vec::new()), Container::Mp4, 320, 180, fps).unwrap();
    w.config(&annexb(&[&[0x67, 0x64, 0x00, 0x28, 0xAC, 0xD9], &[0x68, 0xEB, 0xE3, 0xCB]]));
    if sound {
        w.audio(48_000, 2, &[]);
        w.audio_config(&[0x11, 0x90]);
    }
    for f in 0..frames {
        let t = if f == 0 { 0x65 } else { 0x41 };
        w.sample(&annexb(&[&[t, f as u8, 0xAA]]), i64::from(f) * 1_000_000 / i64::from(fps), false).unwrap();
    }
    // (a second of sound units: 46.875 of 1024 frames)
    for n in 0..if sound { 47 } else { 0 } {
        w.audio_sample(&[0x21, n as u8, 0x5A]).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// The open clip's top row's first drawing (start, length), and the frames its symbol's clip's
/// rows run over.
fn top_row_and_its_clip(s: &Session) -> ((u32, u32), Vec<(u32, u32)>) {
    s.edit(|e| {
        let d = &e.clip().unwrap().layers[0].drawings[0];
        let clip = d.layers[0].symbol.as_ref().unwrap().clip;
        let rows =
            e.project.symbol(clip).unwrap().clip.layers.iter().map(|r| (r.drawings[0].start, r.drawings[0].length));
        ((d.start, d.length), rows.collect())
    })
}

#[test]
fn a_movie_the_system_names_no_length_for_goes_in_as_long_as_its_own_boxes_say() {
    let s = session(Arc::new(Fake::default()));
    let dir = folder("nolength");
    // 3 s at 24 fps, the system naming neither: Add Layer › Video
    let movie = timed_movie(72, 24, false);
    assert!(s.start_import(ImportFor::Video, vec![file(&dir, "walk nolength movie.mp4", &movie)]));
    let report = done(&s);
    assert_eq!((report.videos, report.failed.len()), (1, 0), "{:?}", report.failed);
    let facts = s.edit(|e| e.project.videos.iter().map(|v| (v.duration, v.fps, v.frames())).collect::<Vec<_>>());
    assert_eq!(facts, [(3.0, 24.0, 72)]);
    // its clip's picture and its own sound over all 72 frames, and the scene's row over them too
    assert_eq!(top_row_and_its_clip(&s), ((1, 72), vec![(1, 72), (1, 72)]));
    // the Library's import of one file: the same
    s.open_clip_library();
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "run nolength movie.mp4", &movie)]));
    assert_eq!(done(&s).videos, 1);
    assert_eq!(top_row_and_its_clip(&s), ((1, 72), vec![(1, 72), (1, 72)]));
    // no length named by the system or the movie: refused as a movie that can't be read, not an
    // empty clip of one frame
    let before = s.edit(|e| (e.project.videos.len(), e.project.symbols.len(), e.clip().unwrap().layers.len()));
    assert!(s.start_import(ImportFor::Video, vec![file(&dir, "odd nolength movie.mp4", b"movie bytes")]));
    let report = done(&s);
    assert_eq!(report.videos, 0);
    assert_eq!(
        report.failed,
        ["odd nolength movie.mp4: The file isn't a video that can be imported, or it is damaged."]
    );
    let after = s.edit(|e| (e.project.videos.len(), e.project.symbols.len(), e.clip().unwrap().layers.len()));
    assert_eq!(after, before);
}

#[test]
fn a_movie_taken_in_opens_again_whole_and_its_clip_deleted_leaves_its_rows_showing_nothing() {
    let s = session(Arc::new(Fake::default()));
    let dir = folder("reopen");
    // (the movie with a sound track, as the system says)
    let movie = timed_movie(60, 30, true);
    assert!(s.start_import(ImportFor::Video, vec![file(&dir, "walk movie.mp4", &movie)]));
    assert_eq!(done(&s).videos, 1);
    // inserted again from the Library: two rows showing its clip
    let video = s.edit(|e| e.project.videos[0].id);
    s.open_clip_library();
    s.set_library_tab(LibraryTab::Videos);
    assert!(s.library_tap(video));
    // saved and opened: the video, its clip (picture and own sound) and both rows, nothing left out
    let t = session(Arc::new(Fake::default()));
    let opened = t.open_project_file(s.project_file().unwrap()).unwrap();
    assert!(opened.skipped.is_empty(), "{:?}", opened.skipped);
    // (scenes, symbols, rows, drawings: what the log counts at each save and open)
    let counts = |s: &Session| {
        s.edit(|e| {
            let c = crate::save_guard::Counts::of(&e.project);
            (c.scenes, c.symbols, c.layers, c.drawings)
        })
    };
    assert_eq!(counts(&t), counts(&s));
    let (scenes, symbols, rows, drawings) = counts(&t);
    assert_eq!((scenes, symbols), (1, 1));
    let (row, clip_rows) = top_row_and_its_clip(&t);
    assert_eq!((row, clip_rows), ((1, 48), vec![(1, 60), (1, 60)]));
    t.edit(|e| {
        let clip = e.project.video_clip_of(e.project.videos[0].id).unwrap();
        let shown: Vec<_> = e
            .clip()
            .unwrap()
            .layers
            .iter()
            .filter_map(|r| r.drawings.first()?.layers.first()?.symbol.as_ref().map(|u| u.clip))
            .collect();
        assert_eq!(shown, [clip, clip]);
        assert!(e.project.video_sound(e.project.videos[0].id).is_some());
    });
    // its clip deleted in the Library: the rows stay, showing nothing; saved and opened, their
    // layers are kept as read and told as not shown (what a project whose clip was deleted says)
    t.open_clip_library();
    t.set_library_selecting(true);
    let clip = t.edit(|e| e.project.symbols[0].clip.id);
    assert!(!t.library_tap(clip));
    t.library_action(crate::editor::ClipAction::Delete);
    // (the counts a project whose video clip was deleted logs: no symbol, its two rows gone)
    assert_eq!(counts(&t), (1, 0, rows - 2, drawings - 2));
    let u = session(Arc::new(Fake::default()));
    let opened = u.open_project_file(t.project_file().unwrap()).unwrap();
    let skipped: Vec<(String, u32)> = opened.skipped.iter().map(|p| (p.what.clone(), p.count)).collect();
    assert_eq!(skipped, [("symbol layer of a clip not read".to_owned(), 2)]);
    // the video and its sound are still the project's: put in again from the Videos tab, a clip
    // of it is made again, its picture and its own sound
    let video = u.edit(|e| e.project.videos[0].id);
    u.open_clip_library();
    u.set_library_tab(LibraryTab::Videos);
    assert!(u.library_tap(video));
    assert_eq!(top_row_and_its_clip(&u), ((1, 48), vec![(1, 60), (1, 60)]));
}

#[test]
fn the_log_says_what_the_system_read_of_a_movie_and_what_it_is_taken_as() {
    // 3 s at 24 fps, as its boxes say
    let movie = timed_movie(72, 24, false);
    let facts = |fps, duration| MovieFacts { size: (320, 180), fps, duration, sound: true };
    let named = "a movie as the system read it: 320 × 180 pixels, 24.000 fps, 3.000 s, with sound";
    assert_eq!(facts(24.0, 3.0).told(&movie), (false, named.to_owned()));
    // a system naming no rate and its first fragment's length alone: what it is taken as, told
    let (lost, line) = facts(0.0, 0.0667).told(&movie);
    assert!(!lost);
    assert_eq!(
        line,
        "a movie as the system read it: 320 × 180 pixels, 0.000 fps, 0.067 s, with sound; taken as the movie itself \
         says: 24.000 fps, 3.000 s"
    );
    // no length from either: not taken in, told
    let (lost, line) = facts(30.0, 0.0).told(b"movie bytes");
    assert!(lost, "{line}");
    assert!(line.ends_with("; no length known, from the system or the movie: not taken in"), "{line}");
}

/// Add Layer › Image as an import of its own: read and decoded away from the interface's thread,
/// put in as `import_image` puts it, one undo step; a file that can't be read is told.
#[test]
fn add_layer_image_is_read_aside_and_one_that_cant_be_read_is_told() {
    let s = session(Arc::new(Fake::default()));
    let dir = folder("add-image");
    let before = row_names(&s);
    assert!(s.start_import(ImportFor::Image, vec![file(&dir, "Rock.png", &png())]));
    // nothing of it is in until the interface's next look, the sheet up meanwhile
    assert!(s.importing() && row_names(&s) == before);
    let report = done(&s);
    assert_eq!((report.clips, report.failed.len(), report.close_library), (1, 0, false));
    let put = row_names(&s);
    assert_eq!(put.len(), before.len() + 1);
    assert!(s.undo());
    assert_eq!(row_names(&s), before);
    // as `import_image` puts it
    assert!(s.import_image("Rock.png".into(), png()));
    assert_eq!(row_names(&s), put);
    assert!(s.undo());
    // an SVG and a PSD without their endings, as their kinds
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="4" height="4"/></svg>"#;
    assert!(s.start_import(ImportFor::Image, vec![file(&dir, "drawing", svg)]));
    assert_eq!((done(&s).clips, row_names(&s)), (1, before.clone()));
    assert!(s.start_import(ImportFor::Image, vec![file(&dir, "Poster", &psd_file())]));
    assert_eq!((done(&s).clips, row_names(&s).len()), (1, before.len() + 1));
    // not a picture, and not there at all: told, nothing put in
    let was = row_names(&s);
    let missing = ImportPath { name: "Gone.png".into(), path: dir.join("Gone.png").to_string_lossy().into_owned() };
    for f in [file(&dir, "Bad.png", b"words"), missing] {
        let name = f.name.clone();
        assert!(s.start_import(ImportFor::Image, vec![f]));
        let report = done(&s);
        assert_eq!((report.clips, report.failed.len()), (0, 1));
        assert!(report.failed[0].starts_with(&name), "{:?}", report.failed);
    }
    assert_eq!(row_names(&s), was);
}

/// An SVG file's layers are made on the import's thread: the interface's only puts them in.
#[test]
fn an_svgs_layers_are_made_away_from_the_interfaces_thread() {
    use crate::editor::svg_import::BUILT;
    let dir = folder("svg-aside");
    let svg =
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path fill="#f00" d="M1 1h5v5z"/></svg>"##;
    for target in [ImportFor::Library, ImportFor::Image, ImportFor::ImageSequence] {
        let s = Session::with_canvas(64, 64, 24);
        BUILT.with(|b| b.set(0));
        assert!(s.start_import(target, vec![file(&dir, "Shape.svg", svg)]));
        let report = done(&s);
        assert_eq!((report.clips, report.failed.len()), (1, 0), "{target:?}");
        assert_eq!(BUILT.with(std::cell::Cell::get), 0, "{target:?}: made on the interface's thread");
        s.edit(|e| assert!(e.project.drawing_layers().any(|l| l.path.is_some()), "{target:?}"));
    }
    // one that can't be read is told
    let s = Session::with_canvas(64, 64, 24);
    assert!(s.start_import(ImportFor::Library, vec![file(&dir, "Broken.svg", b"<html></html>")]));
    let report = done(&s);
    assert!(report.clips == 0 && report.failed.len() == 1, "{:?}", report.failed);
    let _ = std::fs::remove_dir_all(&dir);
}
