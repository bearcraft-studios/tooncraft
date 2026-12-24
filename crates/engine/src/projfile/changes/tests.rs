//! What changed in a project's file kept beside it: only what differs is written, the two together
//! are the project a whole save writes, and changes that don't go with the file are never laid over
//! it.

use std::cell::Cell;

use super::*;
use crate::project::Project;
use crate::projfile::tests::{NOW, pack, rich_project, unpack};
use crate::projfile::{EditState, Packs, peek_path, prepare, read_path};

/// A folder of a test's own, taken away once it is over.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("tc-changes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("P.tsproj")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A picture of `seed`'s own pasted on the first layer of drawing `drawing` of scene `scene`.
fn paint(p: &mut Project, scene: usize, drawing: usize, seed: u8) {
    let px: Vec<u8> = (0..40 * 30u32).flat_map(|i| [(i % 200) as u8, seed, 7, 255]).collect();
    p.scenes[scene].layers[0].drawings[drawing].layers[0].pixels.paste(5, 5, 40, 30, &px);
}

/// Three scenes of four painted drawings each.
fn project() -> Project {
    let mut p = Project::new("Rigs", 200, 100, 24);
    for scene in 1..3 {
        let name = format!("Scene {scene}");
        let clip = p.new_scene(&name, 24);
        p.scenes.push(clip);
    }
    for scene in 0..3 {
        let drawings: Vec<_> = (0..4).map(|k| p.new_drawing(1 + k, 1)).collect();
        p.scenes[scene].layers[0].drawings = drawings;
        for k in 0..4 {
            paint(&mut p, scene, k, (scene * 4 + k) as u8 * 20);
        }
    }
    p
}

fn whole(p: &Project, state: &EditState, before: &Packs) -> (Prepared, Packs) {
    prepare(p, state, NOW, before, &|_| true).unwrap()
}

/// `file` written whole at `path`, and what is known of it then.
fn put(file: &Prepared, path: &Path) -> Origin {
    let mut out = Vec::new();
    let told = Cell::new(0.0f32);
    file.write_whole(&mut out, &|f| {
        assert!(f >= told.replace(f), "never backwards");
        true
    })
    .unwrap();
    assert!((told.get() - 1.0).abs() < 1e-6);
    assert!(out == file.to_vec(), "written as it goes, the same file");
    std::fs::write(path, out).unwrap();
    Origin::written(path, file).unwrap()
}

/// The changes `file` has against `origin` put beside `path`; their names.
fn put_changes(file: &Prepared, origin: &Origin, path: &Path, place: bool) -> Vec<String> {
    let changed = file.changed(origin).unwrap();
    let mut out = Vec::new();
    changed.write(&mut out, place).unwrap();
    std::fs::write(beside(path), out).unwrap();
    changed.names().into_iter().map(str::to_owned).collect()
}

/// The project at `path`, its changes with it, as one file's parts.
fn together(path: &Path) -> (String, HashMap<String, Vec<u8>>) {
    let mut out = Vec::new();
    assert!(write_together(path, false, &mut out, NOW, &mut |_| true).unwrap());
    unpack(&out)
}

#[test]
fn a_save_writes_only_what_changed_and_both_files_together_are_the_whole_project() {
    let dir = Folder::new("only");
    let path = dir.file();
    let mut p = project();
    let state = EditState::default();
    let (file, packs) = whole(&p, &state, &Packs::default());
    let origin = put(&file, &path);
    assert!(origin.is_at(&path));
    assert_eq!(standing(&path), Standing::None);

    // nothing but the frame the editor is at: the project's record alone
    let at = EditState { frame: 3, ..EditState::default() };
    let (file, packs) = whole(&p, &at, &packs);
    assert_eq!(put_changes(&file, &origin, &path, true), ["data"]);
    assert_eq!(standing(&path), Standing::Goes);
    let back = read_known(&path).unwrap();
    assert!(back.changes && back.place);
    assert_eq!(back.opened.state.frame, 3);
    assert_eq!(together(&path), unpack(&file.to_vec()));

    // one drawing painted: its picture, and no more than its scene, that scene's thumbnail and the
    // record beside it
    paint(&mut p, 1, 2, 250);
    let (file, packs) = whole(&p, &at, &packs);
    let names = put_changes(&file, &origin, &path, false);
    let scene = p.file.uuid(Kind::Object, p.scenes[1].id);
    let picture = p.file.uuid(Kind::Texture, p.scenes[1].layers[0].drawings[2].layers[0].id);
    assert!(names.contains(&format!("Textures/{picture}")), "{names:?}");
    let may = [
        "data".to_owned(),
        format!("Animations/{scene}.tsanim"),
        format!("Thumbnails/{scene}.png"),
        format!("Textures/{picture}"),
    ];
    assert!(names.iter().all(|n| may.contains(n)), "{names:?}");
    let back = read_known(&path).unwrap();
    assert!(back.changes && !back.place);
    assert_eq!(together(&path), unpack(&file.to_vec()));
    assert_eq!(read_path(&path).unwrap().project.scenes[1].layers[0].drawings.len(), 4);

    // a scene deleted: its parts are gone, not left in from the file
    let gone = p.scenes.remove(2);
    let (file, _) = whole(&p, &at, &packs);
    let names = put_changes(&file, &origin, &path, false);
    assert!(names.contains(&format!("Animations/{}.tsanim", p.file.uuid(Kind::Object, gone.id))));
    assert_eq!(together(&path), unpack(&file.to_vec()));
    assert_eq!(read_path(&path).unwrap().project.scenes.len(), 2);
    assert_eq!(peek_path(&path).unwrap().name, "Rigs");

    // folded into one file, the changes left beside it say nothing more
    let mut out = Vec::new();
    let mut last = 0.0;
    assert!(
        write_together(&path, true, &mut out, NOW, &mut |f| {
            assert!(f >= last);
            last = f;
            true
        })
        .unwrap()
    );
    std::fs::write(&path, out).unwrap();
    assert_eq!(standing(&path), Standing::Taken);
    assert!(!read_known(&path).unwrap().changes);
    assert_eq!(read_path(&path).unwrap().project.scenes.len(), 2);
}

/// A file another app wrote (parts of kinds not shown among them), read: the next save knows every
/// part it leaves alone again, whatever wrote it, and a project read with changes beside its file
/// hands them all on to the next.
#[test]
fn a_project_read_knows_the_parts_it_was_read_from() {
    let dir = Folder::new("read");
    let path = dir.file();
    let files = rich_project();
    std::fs::write(&path, pack(&files)).unwrap();
    let read = read_known(&path).unwrap();
    assert!(!read.changes && read.place);
    let origin = read.origin.unwrap();
    let (first, packs) = whole(&read.opened.project, &read.opened.state, &Packs::default());
    let names = put_changes(&first, &origin, &path, false);
    // (its databases are laid out otherwise than ours; nothing else is written again)
    let other: Vec<&String> =
        names.iter().filter(|n| *n != "data" && !n.starts_with("Animations/") && !n.ends_with('/')).collect();
    println!("written again: {names:?}");
    assert!(other.iter().all(|n| !n.starts_with("Textures/") && !n.starts_with("Audio/")), "{other:?}");
    assert_eq!(together(&path), unpack(&first.to_vec()));

    // read again with those changes, then saved: they are all still told
    let read = read_known(&path).unwrap();
    assert!(read.changes);
    let origin = read.origin.unwrap();
    let state = EditState { frame: 2, ..read.opened.state.clone() };
    let (second, _) = whole(&read.opened.project, &state, &packs);
    let again = put_changes(&second, &origin, &path, false);
    assert!(names.iter().all(|n| again.contains(n)), "{names:?} then {again:?}");
    assert_eq!(together(&path), unpack(&second.to_vec()));
}

#[test]
fn changes_to_another_file_or_damaged_ones_are_never_laid_over_it() {
    let dir = Folder::new("strange");
    let path = dir.file();
    let mut p = project();
    let state = EditState::default();
    let (file, packs) = whole(&p, &state, &Packs::default());
    let origin = put(&file, &path);
    let was = std::fs::read(&path).unwrap();
    p.name = "Renamed".to_owned();
    let (file, packs) = whole(&p, &state, &packs);
    put_changes(&file, &origin, &path, false);
    let changes = std::fs::read(beside(&path)).unwrap();
    assert_eq!(peek_path(&path).unwrap().name, "Renamed");

    // damaged, cut short, or nothing: the file as it is
    let mut bad = changes.clone();
    let middle = bad.len() / 2;
    bad[middle] ^= 0xFF;
    for bytes in [&bad[..], &changes[..changes.len() / 2], b""] {
        std::fs::write(beside(&path), bytes).unwrap();
        assert_eq!(standing(&path), Standing::Damaged);
        let back = read_known(&path).unwrap();
        assert!(!back.changes);
        assert_eq!(back.opened.project.name, "Rigs");
    }
    // whole again: with it
    std::fs::write(beside(&path), &changes).unwrap();
    assert_eq!(read_path(&path).unwrap().project.name, "Renamed");

    // another file in its place: the changes aren't to that one, and the next save knows it isn't
    // the file it was
    paint(&mut p, 0, 0, 3);
    p.name = "Other".to_owned();
    let (file, _) = whole(&p, &state, &packs);
    std::fs::write(&path, file.to_vec()).unwrap();
    assert!(!origin.is_at(&path));
    assert_eq!(standing(&path), Standing::Strange);
    assert_eq!(read_path(&path).unwrap().project.name, "Other");
    assert_eq!(peek_path(&path).unwrap().name, "Other");
    // and the first back: theirs again
    std::fs::write(&path, was).unwrap();
    assert_eq!(peek_path(&path).unwrap().name, "Renamed");
    assert!(write_together(&path, true, &mut Vec::new(), NOW, &mut |f| f < 0.5).is_err());
}

/// The last changes damaged: the project is as the save before them left it, not as its file was last
/// written whole (which can be hours of work before).
#[test]
fn the_changes_of_the_save_before_stand_in_for_last_ones_that_cannot_be_read() {
    let dir = Folder::new("before");
    let path = dir.file();
    let mut p = project();
    let state = EditState::default();
    let (file, mut packs) = whole(&p, &state, &Packs::default());
    let origin = put(&file, &path);
    for (n, name) in ["First", "Second"].into_iter().enumerate() {
        paint(&mut p, 0, n, 7 + n as u8);
        p.name = name.to_owned();
        let (file, made) = whole(&p, &state, &packs);
        packs = made;
        if n == 1 {
            std::fs::rename(beside(&path), before(&path)).unwrap();
        }
        put_changes(&file, &origin, &path, false);
    }
    let last = std::fs::read(beside(&path)).unwrap();
    let read = || {
        let r = read_known(&path).unwrap();
        assert_eq!(peek_path(&path).unwrap().name, r.opened.project.name);
        (r.opened.project.name, r.changes, r.before, r.unread)
    };
    let to_one = |last_only| write_together(&path, last_only, &mut Vec::new(), NOW, &mut |_| true).unwrap();
    assert_eq!(read(), ("Second".to_owned(), true, false, false));
    // cut short, or nothing of it
    for bytes in [&last[..last.len() / 2], b""] {
        std::fs::write(beside(&path), bytes).unwrap();
        assert_eq!(read(), ("First".to_owned(), true, true, true));
        // (never put into the file in place of the last, unasked)
        assert!(in_two(&path) && !work_beside(&path) && !to_one(true) && to_one(false));
    }
    // one byte of a picture: found out as all of it is read
    let mut bad = last.clone();
    let at = bad.len() * 3 / 4;
    bad[at] ^= 0xFF;
    std::fs::write(beside(&path), bad).unwrap();
    let r = read_known(&path).unwrap();
    assert_eq!((r.opened.project.name.as_str(), r.before, r.unread), ("First", true, true));
    // gone (an app ended as a save put it in place): no save is missing that was over
    std::fs::remove_file(beside(&path)).unwrap();
    assert_eq!(read(), ("First".to_owned(), true, true, false));
    assert!(in_two(&path) && work_beside(&path) && to_one(true));
    // both damaged: the file as it is
    std::fs::write(beside(&path), b"").unwrap();
    std::fs::write(before(&path), b"").unwrap();
    assert_eq!(read(), ("Rigs".to_owned(), false, false, false));
}

/// Thumbnails called off are left out of the file, never written as they were (read back, an old one
/// would pass for the clip's own); the projects screen's picture is drawn all the same, and a later
/// save draws the rest.
#[test]
fn thumbnails_put_off_are_owed_and_drawn_by_a_later_save() {
    let mut p = project();
    let state = EditState::default();
    let first = p.file.uuid(Kind::Object, p.scenes[0].id);
    let png = |file: &Prepared| {
        let mut names: Vec<String> = unpack(&file.to_vec())
            .1
            .into_keys()
            .filter(|n| n.starts_with("Thumbnails/") && n.ends_with(".png"))
            .collect();
        names.sort();
        names
    };
    let (file, packs) = prepare(&p, &state, NOW, &Packs::default(), &|_| false).unwrap();
    assert_eq!(file.owed(), 2);
    assert_eq!(png(&file), [format!("Thumbnails/{first}.png")]);
    // one more, then no more again: what was drawn is kept
    let asked = Cell::new(0);
    let one = |_: f32| {
        asked.set(asked.get() + 1);
        asked.get() == 2
    };
    let (file, packs) = prepare(&p, &state, NOW, &packs, &one).unwrap();
    assert_eq!((file.owed(), png(&file).len()), (1, 2));
    let (file, packs) = whole(&p, &state, &packs);
    assert_eq!((file.owed(), png(&file).len()), (0, 3));
    assert!(file.to_vec() == crate::projfile::write(&p, &state, NOW).unwrap(), "as a save from scratch");
    // painted since, and put off: its old one isn't written
    paint(&mut p, 2, 0, 99);
    let (file, _) = prepare(&p, &state, NOW, &packs, &|_| false).unwrap();
    assert_eq!((file.owed(), png(&file).len()), (1, 2));
}
