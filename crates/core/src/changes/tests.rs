//! A big project's saves, what a kill leaves of them, leaving, and the project's file and its changes
//! kept together wherever the file goes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tooncraft_engine::project::Project;
use tooncraft_engine::projfile::EditState;
use tooncraft_engine::projfile::changes::standing;

use super::*;
use crate::{CUT_SHORT, FileError, NO_SPACE, ProjectLibrary, Session, finishing};

/// Long enough for any of these on a busy PC.
const LONG: Duration = Duration::from_secs(120);

/// A folder of a test's own, gone when it ends; its projects count as big ones.
pub(crate) struct Folder(pub(crate) PathBuf);

impl Folder {
    pub(crate) fn new(name: &str) -> Folder {
        LEAST_HERE.with(|l| l.set(Some(1)));
        let dir = std::env::temp_dir().join(format!("tooncraft-changes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    /// A project file `name`.tsproj of three scenes of six painted drawings each, written whole.
    pub(crate) fn project(&self, name: &str) -> PathBuf {
        let path = self.0.join(format!("{name}.tsproj"));
        let bytes = projfile::write(&project(name), &EditState::default(), 1_765_000_000).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A picture no packing makes small, of `seed`'s own.
pub(crate) fn noise(seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761) | 1;
    (0..160 * 160)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let [r, g, b, _] = x.to_le_bytes();
            [r, g, b, 255]
        })
        .collect()
}

fn project(name: &str) -> Project {
    let mut p = Project::new(name, 200, 200, 24);
    for scene in 1..3 {
        let clip = p.new_scene(&format!("Scene {scene}"), 24);
        p.scenes.push(clip);
    }
    for scene in 0..3u32 {
        let drawings: Vec<_> = (0..6).map(|k| p.new_drawing(1 + k, 1)).collect();
        let row = &mut p.scenes[scene as usize].layers[0];
        row.drawings = drawings;
        for (k, d) in row.drawings.iter_mut().enumerate() {
            d.layers[0].pixels.paste(20, 20, 160, 160, &noise(scene * 6 + k as u32 + 1));
        }
    }
    p
}

pub(crate) fn opened(path: &Path) -> Arc<Session> {
    let s = Session::new();
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.open_project(path.to_string_lossy().into_owned()).unwrap();
    s
}

/// The open scene's drawing `k` painted over with `seed`'s picture.
pub(crate) fn paint(s: &Session, k: usize, seed: u32) {
    s.with(|st| {
        let p = &mut st.editor.project;
        p.scenes[0].layers[0].drawings[k].layers[0].pixels.paste(20, 20, 160, 160, &noise(seed));
    });
}

/// The pixels of every drawing of the project `s` has open.
pub(crate) fn pixels(s: &Session) -> Vec<Vec<u8>> {
    s.with(|st| pixels_of(&st.editor.project))
}

fn pixels_of(p: &Project) -> Vec<Vec<u8>> {
    p.scenes
        .iter()
        .flat_map(|c| &c.layers)
        .flat_map(|r| &r.drawings)
        .flat_map(|d| &d.layers)
        .filter_map(|l| l.pixels.cropped().map(|c| c.1))
        .collect()
}

/// The project's file alone, whatever is beside it.
pub(crate) fn alone(path: &Path) -> Vec<Vec<u8>> {
    pixels_of(&projfile::read(&std::fs::read(path).unwrap()).unwrap().project)
}

fn len(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

/// The report: a project of hundreds of MB was written whole again (twice, on a phone) for another
/// frame looked at, and leaving waited for it.
#[test]
fn another_frame_looked_at_writes_no_picture_again_and_leaving_leaves_the_file_be() {
    let dir = Folder::new("place");
    let path = dir.project("Rigs");
    let before = std::fs::read(&path).unwrap();
    // nothing changed: nothing written, and nothing left to do
    let s = opened(&path);
    let was = pixels(&s);
    s.close_project().unwrap();
    assert_eq!(dir.names(), ["Rigs.tsproj"]);
    // another frame looked at: the project's record alone
    let s = opened(&path);
    s.go_to_frame(4);
    let saved = s.save_timed().unwrap().unwrap();
    assert!((saved.bytes as u64) < before.len() as u64 / 4, "{} of {} bytes", saved.bytes, before.len());
    s.go_to_frame(5);
    let asked = Instant::now();
    s.close_project().unwrap();
    assert!(asked.elapsed() < Duration::from_secs(20));
    assert!(finishing::finish(LONG));
    // (kept beside the file, with those of the save before: it need not be written whole for that)
    assert_eq!(dir.names(), ["Rigs.tsproj", "Rigs.tsproj.changes", "Rigs.tsproj.changes.before"]);
    assert!(std::fs::read(&path).unwrap() == before, "the file itself is as it was");
    let back = opened(&path);
    assert_eq!(back.with(|st| st.editor.frame()), 5);
    assert!(pixels(&back) == was);
}

/// Work is written a part at a time while the project is open, and into its file once it is left.
#[test]
fn a_drawing_painted_writes_its_own_parts_and_the_file_is_whole_again_after_the_project_is_left() {
    let dir = Folder::new("parts");
    let path = dir.project("Rigs");
    let whole = len(&path);
    let s = opened(&path);
    paint(&s, 2, 100);
    let saved = s.save_timed().unwrap().unwrap();
    assert_eq!(saved.packed, 1);
    assert!((saved.bytes as u64) < whole / 3, "{} of {whole} bytes", saved.bytes);
    assert_eq!(dir.names(), ["Rigs.tsproj", "Rigs.tsproj.changes", "Rigs.tsproj.open"]);
    // an app killed now finds all of it
    let work = pixels(&s);
    assert!(pixels(&opened(&path)) == work && alone(&path) != work);
    paint(&s, 3, 101);
    let work = pixels(&s);
    s.close_project().unwrap();
    assert!(s.project_path().is_none());
    assert!(finishing::finish(LONG));
    // whole again, the one before kept beside it, and the changes until the file has been read
    assert_eq!(dir.names(), ["Rigs.tsproj", "Rigs.tsproj.changes", "Rigs.tsproj.previous"]);
    assert!(alone(&path) == work);
    assert_eq!(standing(&path), Standing::Taken);
    // so many drawings painted that most of the file would be beside it: written whole at once
    let s = opened(&path);
    assert_eq!(dir.names(), ["Rigs.tsproj", "Rigs.tsproj.open", "Rigs.tsproj.previous"]);
    (0..6).for_each(|k| paint(&s, k, 200 + k as u32));
    s.with(|st| {
        for (k, d) in st.editor.project.scenes[1].layers[0].drawings.iter_mut().enumerate() {
            d.layers[0].pixels.paste(20, 20, 160, 160, &noise(300 + k as u32));
        }
    });
    let saved = s.save_timed().unwrap().unwrap();
    assert!(saved.bytes as u64 > whole / 2);
    assert!(!beside(&path).exists());
    let work = pixels(&s);
    assert!(alone(&path) == work);
    // and the next save goes on from that one
    paint(&s, 0, 400);
    assert!((s.save_timed().unwrap().unwrap().bytes as u64) < whole / 3);
    assert!(pixels(&opened(&path)) == pixels(&s));
}

/// Wherever a kill (or a full disk) falls, the project opens as it was last saved.
#[test]
fn a_kill_at_any_step_loses_nothing_saved() {
    let dir = Folder::new("kill");
    let path = dir.project("Rigs");
    let s = opened(&path);
    paint(&s, 0, 100);
    s.save_timed().unwrap().unwrap();
    let saved = pixels(&s);
    let (file, kept) = (std::fs::read(&path).unwrap(), std::fs::read(beside(&path)).unwrap());
    let same = || std::fs::read(&path).unwrap() == file && std::fs::read(beside(&path)).unwrap() == kept;
    // in the middle of writing the changes
    paint(&s, 1, 101);
    CUT_SHORT.with(|c| c.set(Some(1000)));
    assert!(s.save_timed().is_err());
    assert!(same());
    assert!(pixels(&opened(&path)) == saved);
    // no room for them
    NO_SPACE.with(|n| n.set(Some(1000)));
    let full = s.save_timed();
    NO_SPACE.with(|n| n.set(None));
    assert!(matches!(full, Err(FileError::Io { .. })) && same());
    // room again: all of it kept
    s.save_timed().unwrap().unwrap();
    let work = pixels(&s);
    assert!(pixels(&opened(&path)) == work);
    s.app_ends();
    drop(s);
    let kept = std::fs::read(beside(&path)).unwrap();
    // in the middle of putting them into the file, and called off there
    CUT_SHORT.with(|c| c.set(Some(file.len() / 2)));
    assert!(fold(&path, &|| true).is_err());
    assert!(pixels(&opened(&path)) == work);
    let left = std::cell::Cell::new(4);
    assert!(fold(&path, &|| left.replace(left.get() - 1) > 0).is_err());
    assert!(std::fs::read(&path).unwrap() == file && std::fs::read(beside(&path)).unwrap() == kept);
    // after they are in: taken away once the file has been read
    fold(&path, &|| true).unwrap();
    assert!(alone(&path) == work && std::fs::read(beside(&path)).unwrap() == kept);
    let back = opened(&path);
    assert!(pixels(&back) == work);
    assert!(!beside(&path).exists() && !aside_of(&path, 1).exists());
    assert!(!dir.names().iter().any(|n| n.ends_with(".saving")), "{:?}", dir.names());
}

/// Another file put in the project's place (from a backup, by hand): its changes aren't to that one.
/// They are never laid over it, nor thrown away.
#[test]
fn changes_to_another_file_are_put_by_and_the_work_goes_on() {
    let dir = Folder::new("another");
    let (path, other) = (dir.project("Rigs"), dir.project("Other"));
    let s = opened(&path);
    paint(&s, 0, 100);
    s.save_timed().unwrap().unwrap();
    s.app_ends();
    drop(s);
    let kept = std::fs::read(beside(&path)).unwrap();
    std::fs::rename(&other, &path).unwrap();
    let there = alone(&path);
    let s = opened(&path);
    assert!(pixels(&s) == there);
    assert!(!beside(&path).exists() && std::fs::read(aside_of(&path, 1)).unwrap() == kept);
    // told once, and where they are: the file they were to is gone
    let told = s.kept_aside().unwrap();
    assert!(told.message.contains("\u{201c}Rigs.tsproj.changes.aside\u{201d}"), "{told:?}");
    assert_eq!((told.recover, s.kept_aside()), (None, None));
    paint(&s, 1, 101);
    s.save_timed().unwrap().unwrap();
    assert!(pixels(&opened(&path)) == pixels(&s));
    assert!(std::fs::read(aside_of(&path, 1)).unwrap() == kept);
}

/// The project opened again at once, while what was left to do with its file still goes on: never
/// refused, nor any work missing.
#[test]
fn a_project_left_opens_again_at_once_with_everything_in_it() {
    let dir = Folder::new("again");
    let path = dir.project("Rigs");
    let library = ProjectLibrary::new(dir.0.to_string_lossy().into_owned());
    for round in 0..8 {
        let s = opened(&path);
        paint(&s, round % 6, 100 + round as u32);
        let work = pixels(&s);
        s.close_project().unwrap();
        if round % 2 == 1 {
            std::thread::sleep(Duration::from_millis(5 * round as u64));
        }
        let asked = Instant::now();
        assert!(matches!(library.tap("Rigs.tsproj".to_owned()), crate::library::TapOutcome::OpenProject { .. }));
        let s = opened(&path);
        assert!(asked.elapsed() < Duration::from_secs(30));
        assert!(pixels(&s) == work, "round {round}");
        s.close_project().unwrap();
    }
    assert!(finishing::finish(LONG));
    // (its changes stay beside the file they were put into until it is read)
    let ours = ["Rigs.tsproj", "Rigs.tsproj.changes", "Rigs.tsproj.previous"];
    assert!(
        dir.names().iter().filter(|n| n.starts_with("Rigs")).all(|n| ours.contains(&n.as_str())),
        "{:?}",
        dir.names()
    );
    assert_ne!(standing(&path), Standing::Goes);
}

/// Wherever the file goes, what is kept beside it goes too.
#[test]
fn the_changes_go_wherever_the_project_goes() {
    let dir = Folder::new("goes");
    let path = dir.project("Rigs");
    let s = opened(&path);
    paint(&s, 0, 100);
    s.save_timed().unwrap().unwrap();
    let work = pixels(&s);
    s.app_ends();
    assert!(alone(&path) != work);
    // handed out, backed up: one whole file
    let out = dir.0.join("out.tsproj");
    assert!(copy_project_while(&path, &out, |_| true).unwrap());
    assert!(alone(&out) == work);
    std::fs::remove_file(&out).unwrap();
    assert!(!copy_project_while(&path, &out, |f| f < 0.5).unwrap() && !out.exists());
    let backup = crate::backup::write(&path, &dir.0.join("backups"), 3, 1_765_000_000, None).unwrap();
    assert!(alone(&backup) == work);
    std::fs::remove_dir_all(dir.0.join("backups")).unwrap();
    // duplicated, renamed
    let library = ProjectLibrary::new(dir.0.to_string_lossy().into_owned());
    let copy = library.duplicate_project(&path, &dir.0).unwrap();
    assert!(alone(&copy) == work);
    std::fs::remove_file(&copy).unwrap();
    let id = library.rename("Rigs.tsproj".to_owned(), "Named".to_owned()).unwrap();
    let named = dir.0.join(&id);
    assert!(alone(&named) == work);
    assert!(!path.exists() && !beside(&path).exists());
    // given another name as a file (moved)
    let s = opened(&named);
    paint(&s, 1, 101);
    s.save_timed().unwrap().unwrap();
    let work = pixels(&s);
    // (Info's Name, the project open)
    s.rename_project("Again".to_owned()).unwrap();
    let again = PathBuf::from(s.project_path().unwrap());
    assert!(again != named && !beside(&named).exists() && beside(&again).exists());
    paint(&s, 2, 102);
    s.save_timed().unwrap().unwrap();
    let after = pixels(&s);
    assert!(after != work);
    s.app_ends();
    std::fs::create_dir(dir.0.join("Shelf")).unwrap();
    let there = dir.0.join("Shelf").join("Again.tsproj");
    rename(&again, &there).unwrap();
    assert!(!again.exists() && !beside(&again).exists());
    let s = opened(&there);
    assert!(pixels(&s) == after);
    s.app_ends();
    // deleted: nothing of it stays
    library.delete_items(vec!["Shelf/Again.tsproj".to_owned()]).unwrap();
    assert_eq!(std::fs::read_dir(dir.0.join("Shelf")).unwrap().count(), 0);
}

/// Where hard links are refused (every phone) the copy of the save before was made again at each
/// save, whatever had changed: the file is copied only when it is written whole.
#[test]
fn where_links_are_refused_a_small_save_copies_no_file() {
    let dir = Folder::new("links");
    let path = dir.project("Rigs");
    save_guard::NO_LINKS.with(|n| n.set(true));
    let s = opened(&path);
    paint(&s, 0, 100);
    let saved = s.save_timed();
    save_guard::NO_LINKS.with(|n| n.set(false));
    assert!((saved.unwrap().unwrap().bytes as u64) < len(&path) / 3);
    assert!(!save_guard::previous_of(&path).exists());
}

/// The report: an app ended while it left a project started in that project again, and again.
#[test]
fn an_app_ended_as_it_leaves_a_project_starts_on_the_projects_screen() {
    let dir = Folder::new("trap");
    let path = dir.project("Rigs");
    let library = || ProjectLibrary::new(dir.0.to_string_lossy().into_owned());
    let l = library();
    let open = |l: &ProjectLibrary| {
        l.tap("Rigs.tsproj".to_owned());
        l.settled();
    };
    open(&l);
    // ended in the editor: the project opens again
    let l = library();
    assert_eq!(l.reopen().map(PathBuf::from), Some(path.clone()));
    l.settled();
    // ended while leaving: the projects
    l.leaving();
    let next = library();
    assert_eq!(next.reopen(), None);
    assert_eq!(next.reopen_notice(), None);
    // the save failed and the editor stayed: the project again
    l.stays();
    assert_eq!(library().reopen().map(PathBuf::from), Some(path.clone()));
    // (left after all, and nothing to stay in)
    l.leaving();
    l.closed();
    l.stays();
    assert_eq!(library().reopen(), None);
    // it opens from there as ever
    open(&next);
    assert!(library().reopen().is_some());
}

/// A long save says how far it is, never going backwards, until all of it is written.
#[test]
fn a_whole_save_says_how_far_it_is() {
    let dir = Folder::new("far");
    let path = dir.project("Rigs");
    let project = projfile::read(&std::fs::read(&path).unwrap()).unwrap().project;
    let (file, packs) =
        projfile::prepare(&project, &EditState::default(), 1_765_000_000, &Packs::default(), &|_| true).unwrap();
    let mut last = LastSave { packs, ..LastSave::of(path.clone()) };
    let told = std::cell::RefCell::new(Vec::new());
    save_guard::NO_LINKS.with(|n| n.set(true));
    let put = last.put(&file, false, true, &|f| {
        told.borrow_mut().push(f);
        true
    });
    save_guard::NO_LINKS.with(|n| n.set(false));
    assert_eq!(put.unwrap(), file.bytes());
    let told = told.into_inner();
    assert!(told.len() > 10 && told.is_sorted(), "{told:?}");
    assert!((told[told.len() - 1] - 1.0).abs() < 1e-5);
    let s = Session::new();
    assert_eq!(s.leaving_text(), "Saving…");
    s.save_is_at(0.456);
    assert_eq!(s.leaving_text(), "Saving… 45%");
}

/// A project's file that for a moment can't be opened as the project opens (a scanner or a sync has
/// it): the changes just read with it stay beside it. (They were judged a second time, found not to
/// go with the file and put by: the project opened without them the next time.)
#[test]
fn changes_read_with_the_project_are_not_put_by_after() {
    let dir = Folder::new("judged");
    let path = dir.project("Rigs");
    let s = opened(&path);
    paint(&s, 0, 100);
    s.save_timed().unwrap().unwrap();
    let work = pixels(&s);
    s.app_ends();
    drop(s);
    STANDS_HERE.with(|h| h.set(Some(Standing::Strange)));
    let s = opened(&path);
    STANDS_HERE.with(|h| h.set(None));
    assert!(pixels(&s) == work);
    assert!(beside(&path).exists() && !aside_of(&path, 1).exists(), "{:?}", dir.names());
    // left with nothing changed, and opened again: all of it there
    s.app_ends();
    drop(s);
    assert!(pixels(&opened(&path)) == work);
}

/// The file put together as a project is left is written and never read back. Should it not read the
/// next time, the project opens all the same with all of its work: the copy kept of the file before,
/// and the changes, which stay beside it until then.
#[test]
fn a_file_put_together_that_cannot_be_read_loses_no_work() {
    let dir = Folder::new("unread");
    let path = dir.project("Rigs");
    let s = opened(&path);
    let before = pixels(&s);
    paint(&s, 0, 100);
    paint(&s, 4, 101);
    let work = pixels(&s);
    s.close_project().unwrap();
    assert!(finishing::finish(LONG));
    assert!(alone(&path) == work && work != before);
    // damaged where its list is: nothing of it reads
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, &whole[..whole.len() - 40]).unwrap();
    let s = opened(&path);
    assert!(pixels(&s) == work);
    assert_eq!(s.kept_aside(), None, "nothing of the work is missing");
    // left as it is, and opened again; then with more work
    s.close_project().unwrap();
    assert!(finishing::finish(LONG));
    let s = opened(&path);
    assert!(pixels(&s) == work);
    paint(&s, 1, 102);
    let more = pixels(&s);
    s.close_project().unwrap();
    assert!(finishing::finish(LONG));
    assert!(alone(&path) == more && pixels(&opened(&path)) == more);
}

/// As above from the projects screen, where the file shows as damaged: Restore from Backup brings back
/// the project as last saved, not the backup made earlier that day.
#[test]
fn a_file_put_together_that_cannot_be_read_is_restored_as_last_saved() {
    let dir = Folder::new("restored");
    let root = dir.0.join("projects");
    std::fs::create_dir(&root).unwrap();
    let path = root.join("Rigs.tsproj");
    std::fs::rename(dir.project("Rigs"), &path).unwrap();
    let id = projfile::peek_path(&path).unwrap().id;
    let s = opened(&path);
    paint(&s, 0, 100);
    s.save_timed().unwrap().unwrap();
    let backups = crate::backup::folder_for(&crate::backup::folder_beside(&root), "Rigs", &id);
    let backup = crate::backup::write(&path, &backups, 3, crate::unix_now(), None).unwrap();
    let backed = alone(&backup);
    paint(&s, 4, 101);
    let work = pixels(&s);
    assert!(work != backed);
    s.close_project().unwrap();
    assert!(finishing::finish(LONG));
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, &whole[..whole.len() - 40]).unwrap();
    let library = ProjectLibrary::new(root.to_string_lossy().into_owned());
    assert!(library.damaged_menu("Rigs.tsproj".to_owned()).is_some());
    let restored = library.restore_damaged("Rigs.tsproj".to_owned());
    assert!(matches!(restored, crate::library::RestoreOutcome::Opened { .. }), "{restored:?}");
    assert!(pixels(&opened(&path)) == work);
}

/// Writes changes beside the project at `path` that name the file at `file`, their record of the
/// project not one.
fn unreadable_changes_to(file: &Path, path: &Path) {
    use tooncraft_engine::projfile::zip::{ZipFile, ZipReader, ZipWriter};
    let (length, list, folder) = {
        let file = ZipFile::open(file).unwrap();
        let zip = ZipReader::in_file(&file).unwrap();
        let (length, list) = zip.known_by();
        (length, list, zip.names().next().unwrap().to_owned())
    };
    let facts =
        serde_json::json!({ "v": 1, "length": length, "list": format!("{list:016x}"), "gone": [], "place": false });
    let mut zip = ZipWriter::new(1_765_000_100);
    zip.file("changes.json", &serde_json::to_vec(&facts).unwrap());
    zip.file(&format!("{folder}data"), b"not a project's record");
    std::fs::write(beside(path), zip.finish()).unwrap();
}

/// Changes that go with the file by what they say, and that the project can't be read with (written
/// wrong, by a fault of the app's): the project is its file, as it was last written whole, on the
/// projects screen and opened; never a project that can't be opened, nor the older copy kept of its
/// file put in its place. The changes are put by.
#[test]
fn changes_the_project_cannot_be_read_with_leave_its_file_to_open() {
    let dir = Folder::new("unreadable");
    let path = dir.project("Rigs");
    let there = alone(&path);
    // an older copy kept of the file, as a save leaves one
    let mut older = project("Rigs");
    older.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(20, 20, 160, 160, &noise(900));
    let older = projfile::write(&older, &EditState::default(), 1_764_000_000).unwrap();
    std::fs::write(save_guard::previous_of(&path), older).unwrap();
    // changes that name the file, their record of the project not one
    unreadable_changes_to(&path, &path);
    assert_eq!(standing(&path), Standing::Goes);
    let library = ProjectLibrary::new(dir.0.to_string_lossy().into_owned());
    assert!(matches!(library.tap("Rigs.tsproj".to_owned()), crate::library::TapOutcome::OpenProject { .. }));
    let s = opened(&path);
    assert!(pixels(&s) == there);
    assert!(!beside(&path).exists() && aside_of(&path, 1).exists(), "{:?}", dir.names());
    assert!(!save_guard::damaged_of(&path).exists(), "{:?}", dir.names());
    let told = s.kept_aside().unwrap();
    assert!(told.message.contains("\u{201c}Rigs.tsproj.changes.aside\u{201d}"), "{told:?}");
    assert_eq!(told.recover, None);
    // and the work goes on from there
    paint(&s, 1, 101);
    s.save_timed().unwrap().unwrap();
    assert!(pixels(&opened(&path)) == pixels(&s));
}

/// A project moved into a folder, or given another name from Info, takes the copy kept of its file
/// along. (It stayed behind for good, where it would open in place of the next project given that
/// name, should that one's file not read.)
#[test]
fn the_copy_kept_of_the_file_goes_wherever_the_project_goes() {
    let dir = Folder::new("kept");
    let path = dir.project("Rigs");
    let kept = save_guard::previous_of(&path);
    std::fs::copy(&path, &kept).unwrap();
    // (as the projects screen moves it)
    std::fs::create_dir(dir.0.join("Shelf")).unwrap();
    let there = dir.0.join("Shelf").join("Rigs.tsproj");
    rename(&path, &there).unwrap();
    assert!(there.exists() && !path.exists());
    assert!(save_guard::previous_of(&there).exists() && !kept.exists(), "{:?}", dir.names());
    // from Info, the project open
    let s = opened(&there);
    s.rename_project("Again".to_owned()).unwrap();
    let again = PathBuf::from(s.project_path().unwrap());
    assert!(again != there && save_guard::previous_of(&again).exists() && !save_guard::previous_of(&there).exists());
}

/// The changes' file can't be opened for a moment as the project opens (another program has it): the
/// project is never opened without them, as it was when its file was last written whole, its next
/// save writing over them. It is read once more; and refused while they still can't be looked at.
#[test]
fn a_project_is_never_opened_without_changes_that_could_not_be_looked_at() {
    let dir = Folder::new("looked");
    let path = dir.project("Rigs");
    let s = opened(&path);
    paint(&s, 0, 100);
    s.save_timed().unwrap().unwrap();
    let work = pixels(&s);
    s.app_ends();
    drop(s);
    let kept = std::fs::read(beside(&path)).unwrap();
    // not there for the open's read, and back right after it
    let hidden = dir.0.join("hidden");
    std::fs::rename(beside(&path), &hidden).unwrap();
    let (from, to) = (hidden.clone(), beside(&path));
    AFTER_READ.with(|a| *a.borrow_mut() = Some(Box::new(move || std::fs::rename(from, to).unwrap())));
    let s = opened(&path);
    assert!(pixels(&s) == work);
    assert!(std::fs::read(beside(&path)).unwrap() == kept && !aside_of(&path, 1).exists());
    s.app_ends();
    drop(s);
    // still not to be looked at after the second read: refused, and nothing of them touched
    STANDS_HERE.with(|h| h.set(Some(Standing::None)));
    let refused = tidy(&mut LastSave::of(path.clone()));
    STANDS_HERE.with(|h| h.set(None));
    assert!(refused.is_err());
    assert!(std::fs::read(beside(&path)).unwrap() == kept && !aside_of(&path, 1).exists());
    assert!(pixels(&opened(&path)) == work);
}

/// The project at `path` painted on and saved, and the app ended before it is left; its pixels.
fn worked_on(path: &Path, k: usize, seed: u32) -> Vec<Vec<u8>> {
    let s = opened(path);
    paint(&s, k, seed);
    s.save_timed().unwrap().unwrap();
    s.app_ends();
    pixels(&s)
}

/// A version of the app that knows nothing of changes saves over the project's file: it reads the file
/// alone, and keeps the one before beside it.
fn saved_by_an_older_version(path: &Path, seed: u32) {
    let mut opened = projfile::read(&std::fs::read(path).unwrap()).unwrap();
    opened.project.scenes[0].layers[0].drawings[5].layers[0].pixels.paste(20, 20, 160, 160, &noise(seed));
    save_guard::keep_previous(path, true, &|_| true);
    crate::write_whole(path, &projfile::write(&opened.project, &opened.state, 1_765_000_500).unwrap()).unwrap();
}

/// Work saved beside a file that an older version of the app then saved over: the person is told once,
/// and makes it a project of its own. What is set aside later never takes the place of what was before
/// (it did: only the last was kept), and all of it follows the project, and goes with it.
#[test]
fn work_set_aside_is_told_once_and_made_a_project_of_its_own() {
    let dir = Folder::new("aside");
    let path = dir.project("Rigs");
    let mut kept = Vec::new();
    for (n, named) in ["Rigs recovered.tsproj", "Rigs recovered 2.tsproj"].into_iter().enumerate() {
        let work = worked_on(&path, n, 100 + n as u32);
        kept.push(std::fs::read(beside(&path)).unwrap());
        saved_by_an_older_version(&path, 500 + n as u32);
        let there = alone(&path);
        let s = opened(&path);
        assert!(pixels(&s) == there && there != work);
        let told = s.kept_aside().unwrap();
        assert!(told.message.contains("\u{201c}Rigs\u{201d}"), "{told:?}");
        assert_eq!((told.recover.as_deref(), s.kept_aside()), (Some(crate::put_aside::RECOVER), None));
        let after = s.recover_aside().unwrap();
        assert!(after.message.contains("Rigs recovered") && after.recover.is_none(), "{after:?}");
        let made = dir.0.join(named);
        assert!(alone(&made) == work, "{:?}", dir.names());
        let id = |p: &Path| projfile::peek_path(p).unwrap().id;
        assert!(id(&made) != id(&path), "a project of its own");
        // the project itself is as it was, and nothing is told of it again
        assert!(pixels(&s) == there && alone(&path) == there);
        s.app_ends();
        drop(s);
        let s = opened(&path);
        assert_eq!(s.kept_aside(), None);
        s.app_ends();
        for (n, kept) in kept.iter().enumerate() {
            assert!(std::fs::read(aside_of(&path, n as u32 + 1)).unwrap() == *kept, "{:?}", dir.names());
        }
    }
    let to = dir.0.join("Named.tsproj");
    rename(&path, &to).unwrap();
    assert!(asides(&path).is_empty() && asides(&to).len() == 2, "{:?}", dir.names());
    save_guard::forget_previous(&to);
    assert!(asides(&to).is_empty(), "{:?}", dir.names());
}

/// A project's file that can't be read, the copy from the save before opened in its place: told once,
/// and where the file (and the work that was beside it) is.
#[test]
fn an_older_copy_opened_in_place_of_the_file_is_told() {
    let dir = Folder::new("older");
    let path = dir.project("Rigs");
    let older = alone(&path);
    saved_by_an_older_version(&path, 500);
    worked_on(&path, 0, 100);
    let whole = std::fs::read(&path).unwrap();
    std::fs::write(&path, &whole[..whole.len() - 40]).unwrap();
    let s = opened(&path);
    assert!(pixels(&s) == older);
    let told = s.kept_aside().unwrap();
    for file in ["\u{201c}Rigs.tsproj.changes.aside\u{201d}", "\u{201c}Rigs.tsproj.damaged\u{201d}"] {
        assert!(told.message.contains(file), "{told:?}");
    }
    assert_eq!((told.recover, s.kept_aside()), (None, None));
    assert!(aside_of(&path, 1).exists() && save_guard::damaged_of(&path).exists(), "{:?}", dir.names());
}

/// As above, the changes beside the file such that the older copy can't be read with them: they are put
/// aside, never into its file as the project is left (which nothing could read after).
#[test]
fn changes_an_older_copy_cannot_be_read_with_are_never_put_into_it() {
    let dir = Folder::new("older-unread");
    let path = dir.project("Rigs");
    let older = alone(&path);
    let previous = save_guard::previous_of(&path);
    std::fs::copy(&path, &previous).unwrap();
    std::fs::write(&path, b"PK\x03\x04 not a whole project").unwrap();
    unreadable_changes_to(&previous, &path);
    let s = opened(&path);
    assert!(pixels(&s) == older);
    assert!(s.kept_aside().unwrap().message.contains("Rigs.tsproj.changes.aside"));
    s.close_project().unwrap();
    assert!(finishing::finish(LONG));
    assert!(alone(&path) == older && pixels(&opened(&path)) == older);
}

/// Two saves beside the project's file: the pixels as each left them. The app ended then.
fn saved_twice(path: &Path) -> [Vec<Vec<u8>>; 2] {
    let s = opened(path);
    let work = [0, 1].map(|n| {
        paint(&s, n, 100 + n as u32);
        s.save_timed().unwrap().unwrap();
        pixels(&s)
    });
    s.app_ends();
    work
}

/// The file of the last save damaged: the project is as the save before left it. (All since the file was
/// last written whole was lost: hours of work, on a big project.)
#[test]
fn a_damaged_save_costs_that_save_and_no_other() {
    let dir = Folder::new("one-save");
    let path = dir.project("Rigs");
    let [first, last] = saved_twice(&path);
    assert!(pixels(&opened(&path)) == last);
    let mut bad = std::fs::read(beside(&path)).unwrap();
    let at = bad.len() / 2;
    bad[at] ^= 0xFF;
    std::fs::write(beside(&path), &bad).unwrap();
    // put into no file, and handed out as the save before left it
    let file = std::fs::read(&path).unwrap();
    assert!(fold(&path, &|| true).is_err());
    assert!(std::fs::read(&path).unwrap() == file && std::fs::read(beside(&path)).unwrap() == bad);
    let out = dir.0.join("out.tsproj");
    assert!(copy_project_while(&path, &out, |_| true).unwrap() && alone(&out) == first);
    let s = opened(&path);
    assert!(pixels(&s) == first);
    let told = s.kept_aside().unwrap();
    assert!(told.message.contains("\u{201c}Rigs.tsproj.changes.aside\u{201d}") && told.recover.is_none(), "{told:?}");
    assert!(std::fs::read(aside_of(&path, 1)).unwrap() == bad);
    // and the work goes on from there
    paint(&s, 2, 102);
    s.save_timed().unwrap().unwrap();
    let work = pixels(&s);
    assert!(pixels(&opened(&path)) == work);
    paint(&s, 3, 103);
    let work = pixels(&s);
    s.close_project().unwrap();
    assert!(finishing::finish(LONG));
    assert!(alone(&path) == work && !before(&path).exists(), "{:?}", dir.names());
    let s = opened(&path);
    assert!(pixels(&s) == work);
    assert_eq!(s.kept_aside(), None);
}

/// The app ended between the two steps that put a save in place: the save before is all there, wherever
/// the project goes, and nothing is told (no save that was over is missing).
#[test]
fn an_app_ended_as_a_save_is_put_in_place_leaves_the_save_before() {
    let dir = Folder::new("between");
    let path = dir.project("Rigs");
    let [first, _] = saved_twice(&path);
    std::fs::rename(beside(&path), dir.0.join("Rigs.tsproj.changes.saving")).unwrap();
    let to = dir.0.join("Named.tsproj");
    rename(&path, &to).unwrap();
    assert!(!before(&path).exists() && !path.exists());
    let s = opened(&to);
    assert!(pixels(&s) == first);
    assert_eq!(s.kept_aside(), None);
    assert!(beside(&to).exists() && !before(&to).exists(), "{:?}", dir.names());
    // the save before stays there from the next on
    paint(&s, 1, 101);
    s.save_timed().unwrap().unwrap();
    assert!(beside(&to).exists() && before(&to).exists(), "{:?}", dir.names());
    // a write of the whole file is the end of both
    s.with(|st| {
        for row in st.editor.project.scenes.iter_mut().skip(1).map(|c| &mut c.layers[0]) {
            for (k, d) in row.drawings.iter_mut().enumerate() {
                d.layers[0].pixels.paste(20, 20, 160, 160, &noise(300 + k as u32));
            }
        }
    });
    s.save_timed().unwrap().unwrap();
    assert!(!beside(&to).exists() && !before(&to).exists(), "{:?}", dir.names());
    assert!(alone(&to) == pixels(&s));
}

/// A project renamed on the projects screen while its last save can't be read: the save before is what
/// goes on, and the damaged one follows it to be told of (it was taken away, and nobody told).
#[test]
fn a_damaged_save_follows_the_project_as_it_is_renamed() {
    let dir = Folder::new("rename-damaged");
    let path = dir.project("Rigs");
    let [first, _] = saved_twice(&path);
    let bad = std::fs::read(beside(&path)).unwrap();
    let bad = &bad[..bad.len() / 2];
    std::fs::write(beside(&path), bad).unwrap();
    let library = ProjectLibrary::new(dir.0.to_string_lossy().into_owned());
    library.rename("Rigs.tsproj".into(), "Named".into()).unwrap();
    let to = dir.0.join("Named.tsproj");
    assert!(!path.exists() && !beside(&path).exists() && !before(&path).exists(), "{:?}", dir.names());
    assert!(alone(&to) == first);
    let s = opened(&to);
    assert!(pixels(&s) == first);
    let told = s.kept_aside().unwrap();
    assert!(told.message.contains("\u{201c}Named.tsproj.changes.aside\u{201d}"), "{told:?}");
    assert!(std::fs::read(aside_of(&to, 1)).unwrap() == bad);
}
