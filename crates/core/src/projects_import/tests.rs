use std::path::PathBuf;

use tooncraft_engine::export::psd::{PsdFile, PsdKind, PsdLayer, PsdTimeline, psd_file};
use tooncraft_engine::raster::Raster;

use super::*;

/// A folder of its own for a library and the files picked, gone when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("tooncraft-projects-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("library")).unwrap();
        std::fs::write(dir.join("library").join(".library"), br#"{"v": 1, "demoHidden": true}"#).unwrap();
        Scratch(dir)
    }

    fn library(&self) -> Arc<ProjectLibrary> {
        ProjectLibrary::new(self.0.join("library").to_string_lossy().into_owned())
    }

    /// `bytes` as a picked file named `name`.
    fn file(&self, name: &str, bytes: &[u8]) -> ImportPath {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        ImportPath { name: name.to_owned(), path: path.to_string_lossy().into_owned() }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A PSD `side` × `side` of `layers` pixel layers of noise (so it doesn't pack small).
fn psd(layers: usize, side: u32) -> Vec<u8> {
    let mut seed = 0x2545_F491_u32;
    let rasters: Vec<Raster> = (0..layers)
        .map(|_| {
            let mut r = Raster::new(side, side);
            let px: Vec<u8> = (0..side * side * 4)
                .map(|i| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    if i % 4 == 3 { 255 } else { seed as u8 }
                })
                .collect();
            r.paste(0, 0, side, side, &px);
            r
        })
        .collect();
    let names: Vec<String> = (1..=layers).map(|i| format!("Layer {i}")).collect();
    let records: Vec<PsdLayer<'_>> = rasters
        .iter()
        .zip(&names)
        .map(|(r, name)| PsdLayer {
            name,
            kind: PsdKind::Pixels(r),
            opacity: 1.0,
            visible: true,
            blend: Some(tooncraft_engine::brush::BlendMode::Normal),
            clipped: false,
            alpha_locked: false,
            timing: None,
        })
        .collect();
    psd_file(&PsdFile {
        width: side,
        height: side,
        app: "Test",
        layers: &records,
        composite: None,
        timeline: PsdTimeline::Still,
        linked: &[],
    })
}

/// A project file of a project called `name`.
fn project(name: &str) -> Vec<u8> {
    let p = tooncraft_engine::project::Project::create(name, 16, 16, 24);
    tooncraft_engine::projfile::write(&p, &tooncraft_engine::projfile::EditState::default(), 1_763_028_000).unwrap()
}

/// Waits for the Import to end, noting each sheet seen (its title and how far): what it did.
fn watch(l: &ProjectLibrary) -> (Vec<(String, f32)>, ProjectsImportReport) {
    let mut seen: Vec<(String, f32)> = Vec::new();
    let start = std::time::Instant::now();
    loop {
        if let Some(sheet) = l.progress_sheet() {
            assert!(sheet.cancellable);
            if seen.last() != Some(&(sheet.title.clone(), sheet.fraction)) {
                seen.push((sheet.title, sheet.fraction));
            }
        }
        if let Some(report) = l.import_done() {
            return (seen, report);
        }
        assert!(start.elapsed().as_secs() < 120, "the import ends");
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
}

#[test]
fn a_psd_picked_alone_imports_under_its_sheet_and_opens() {
    let dir = Scratch::new("one");
    let l = dir.library();
    let session = Session::new();
    // 16 layers of 384 × 384 noise: a file of several blocks
    let bytes = psd(16, 384);
    assert!(bytes.len() > 4 * BLOCK, "{} bytes", bytes.len());
    let file = dir.file("Poster.psd", &bytes);
    assert!(l.progress_sheet().is_none() && !l.importing());
    assert!(Arc::clone(&l).start_import(Arc::clone(&session), vec![file.clone()]));
    assert!(l.importing());
    assert!(!Arc::clone(&l).start_import(Arc::clone(&session), vec![file]), "one at a time");
    let (seen, report) = watch(&l);
    // "Importing PSD" throughout, the bar only going on, through the reading's half and on as
    // the layers are taken in
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|(t, _)| t == IMPORTING_PSD), "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0].1 <= w[1].1), "{seen:?}");
    let reading = seen.iter().filter(|(_, f)| *f <= PSD_READ_SHARE).count();
    let layers = seen.iter().filter(|(_, f)| *f > PSD_READ_SHARE).count();
    eprintln!("sheets seen: {} ({reading} reading, {layers} with the layers)", seen.len());
    assert!(layers >= 2, "the layers fill the bar's second half: {seen:?}");
    let path = dir.0.join("library").join("Poster.tsproj");
    assert_eq!(
        report,
        ProjectsImportReport { open: Some(path.to_string_lossy().into_owned()), show: None, message: None, taken: 1 }
    );
    assert!(!l.importing() && l.import_done().is_none(), "told once");
    assert_eq!(l.view().items[0].name, "Poster");
}

#[test]
fn several_files_are_taken_in_turn_and_the_first_failure_is_told() {
    let dir = Scratch::new("several");
    let l = dir.library();
    let session = Session::new();
    let files = vec![
        dir.file("Broken.tsproj", b"not a project"),
        dir.file("Small.psd", &psd(2, 16)),
        dir.file("Also Broken.tsproj", b"nor this"),
        // a PSD by how it starts, whatever its name
        dir.file("noname", &psd(1, 8)),
    ];
    assert!(Arc::clone(&l).start_import(session, files));
    let (seen, report) = watch(&l);
    // made, not opened (more than one picked); the first failure told
    assert_eq!(report.taken, 2);
    assert_eq!(report.open, None);
    let message = report.message.unwrap();
    assert!(message.starts_with("Broken.tsproj couldn't be imported"), "{message}");
    let mut names: Vec<String> = l.view().items.iter().map(|i| i.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["Small", "noname"]);
    // the titles by kind, the bar's quarters filled in turn
    assert!(seen.iter().any(|(t, _)| t == IMPORTING_PSD));
    assert!(seen.iter().all(|(t, _)| t == IMPORTING || t == IMPORTING_PSD));
    assert!(seen.windows(2).all(|w| w[0].1 <= w[1].1), "{seen:?}");
}

#[test]
fn a_project_file_picked_alone_is_the_one_the_cells_scroll_to() {
    let dir = Scratch::new("show");
    let l = dir.library();
    let session = Session::new();
    // eleven projects by name (the new one, "P05 New", lands in the middle), a folder open
    let folder = l.add_folder().unwrap();
    l.tap(folder.clone());
    for i in 0..10 {
        l.create(config(&format!("P{i:02}"))).unwrap();
    }
    l.set_sort(crate::SortOrder::Name);
    let file = dir.file("Walk.tsproj", &project("P05 New"));
    assert!(Arc::clone(&l).start_import(Arc::clone(&session), vec![file]));
    let (_, report) = watch(&l);
    let id = format!("{folder}/P05 New.tsproj");
    assert_eq!(report, ProjectsImportReport { open: None, show: Some(id.clone()), message: None, taken: 1 });
    // seventh by name (after "P05"): row 3 of the portrait grid (899 to 1152), its bottom brought
    // to the bottom of an area 900 or 500 tall scrolled to the top, its top to the top of one
    // scrolled past it
    let shown: Vec<String> = l.view().items.iter().map(|i| i.id.clone()).collect();
    assert_eq!(shown.iter().position(|i| *i == id), Some(6));
    assert_eq!(l.scroll_to_item(id.clone(), 744.0, 900.0, 0.0), Some(252.0));
    assert_eq!(l.scroll_to_item(id.clone(), 744.0, 500.0, 0.0), Some(652.0));
    assert_eq!(l.scroll_to_item(id.clone(), 744.0, 500.0, 1200.0), Some(899.0));
    assert_eq!(l.scroll_to_item(id, 744.0, 500.0, 700.0), Some(700.0));
    // several files, or one that fails, or one that makes no project: nothing to scroll to
    let two = vec![dir.file("A.tsproj", &project("A")), dir.file("B.tsproj", &project("B"))];
    assert!(Arc::clone(&l).start_import(Arc::clone(&session), two));
    let (_, report) = watch(&l);
    assert_eq!((report.taken, report.show), (2, None));
    assert!(Arc::clone(&l).start_import(Arc::clone(&session), vec![dir.file("Bad.tsproj", b"no")]));
    let (_, report) = watch(&l);
    assert_eq!((report.taken, report.show.is_none(), report.message.is_some()), (0, true, true));
}

/// A New Project form's values for a small project called `name`.
fn config(name: &str) -> crate::library::ProjectConfig {
    crate::library::ProjectConfig { name: name.to_owned(), width: 16, height: 16, fps: 24, keyframing: false }
}

#[test]
fn a_psd_s_note_is_told_when_nothing_failed() {
    let dir = Scratch::new("note");
    let l = dir.library();
    let session = Session::new();
    // Single Image of a file without its flattened picture: its layers, and the note
    session.with(|st| st.prefs.set(crate::settings::Pref::PsdMode, 1.0));
    assert!(Arc::clone(&l).start_import(Arc::clone(&session), vec![dir.file("Layers.psd", &psd(2, 8))]));
    let (_, report) = watch(&l);
    assert_eq!(report.message.as_deref(), Some(crate::psd_import::NO_FLATTENED_PICTURE));
    assert_eq!(report.taken, 1);
    assert!(report.open.is_some());
}

#[test]
fn cancel_stops_before_the_next_file_or_layer_and_tells_nothing() {
    let dir = Scratch::new("cancel");
    let l = dir.library();
    let session = Session::new();
    // called off before it starts: nothing
    let job = Job::new(&[]);
    job.cancelled.store(true, Ordering::SeqCst);
    let files = vec![dir.file("A.psd", &psd(2, 8)), dir.file("B.psd", &psd(2, 8))];
    assert_eq!(run(&job, &l, &session, &files), ProjectsImportReport::default());
    assert!(l.view().items.is_empty());
    // called off at a PSD's third layer: no project made, nothing told
    let calls = std::cell::Cell::new(0);
    let told = std::cell::RefCell::new(Vec::new());
    let hook = |f: f32| {
        told.borrow_mut().push(f);
        calls.set(calls.get() + 1);
        calls.get() < 3
    };
    let made = l.import_told(&session, "Twelve.psd", psd(12, 8), 1, Some(&hook));
    assert!(matches!(made, Err(FileError::NotAProject { ref reason }) if reason == "the import was called off"));
    assert_eq!(told.borrow().as_slice(), [0.0, 1.0 / 12.0, 2.0 / 12.0]);
    assert!(l.view().items.is_empty());
    assert!(!dir.0.join("library").join("Twelve.tsproj").exists());
    // heard to the end: each layer begun told, from 0 to 11/12
    told.borrow_mut().clear();
    let all = |f: f32| {
        told.borrow_mut().push(f);
        true
    };
    l.import_told(&session, "Twelve.psd", psd(12, 8), 1, Some(&all)).unwrap();
    let expected: Vec<f32> = (0..12).map(|i| i as f32 / 12.0).collect();
    assert_eq!(told.borrow().as_slice(), expected.as_slice());
    // the sheet's Cancel while a large PSD is read: the Import ends with nothing made or told
    let big = dir.file("Big.psd", &psd(24, 512));
    assert!(Arc::clone(&l).start_import(Arc::clone(&session), vec![big]));
    l.cancel_import();
    let (_, report) = watch(&l);
    assert_eq!(report, ProjectsImportReport::default());
    assert_eq!(l.view().items.len(), 1, "only the earlier Twelve");
}

#[test]
fn the_room_set_aside_for_a_file_is_its_size_up_to_a_gigabyte_on_any_build() {
    assert_eq!(set_aside(0), 0);
    assert_eq!(set_aside(1000), 1000);
    assert_eq!(set_aside(1 << 30), 1 << 30);
    // a 3 GB file: past what a 32-bit build can set aside at once (Vec::with_capacity panicked)
    assert_eq!(set_aside(3 << 30), 1 << 30);
    // a 7 GB file and a 4 GB one: cut to 32 bits they were 3 GB and nothing
    assert_eq!(set_aside(7 << 30), 1 << 30);
    assert_eq!(set_aside(4 << 30), 1 << 30);
    assert_eq!(set_aside(u64::MAX), 1 << 30);
    // the room fits in what any build can hold
    assert!(set_aside(u64::MAX) <= isize::MAX as usize);
}

#[test]
fn the_log_says_what_a_file_taken_in_became() {
    // a brush shared to the app was logged "taken in as a project" (seen on the Legion)
    assert_eq!(taken_as(&ProjectImport::Brushes { note: None }), "as brushes");
    assert_eq!(taken_as(&ProjectImport::Palette), "as a palette");
    assert_eq!(taken_as(&ProjectImport::Fonts), "as fonts");
    assert_eq!(taken_as(&ProjectImport::Project { id: "p".to_owned() }), "as a project");
    assert_eq!(taken_as(&ProjectImport::Psd { id: "p".to_owned(), path: None, note: None }), "as a project");
}
