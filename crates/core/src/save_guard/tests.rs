use super::*;
use crate::{Phase, PointerEvent, PointerKind, Session};
use std::sync::Arc;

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
    let dir = std::env::temp_dir().join(format!("tooncraft-guard-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn opened(path: &Path) -> Arc<Session> {
    let s = Session::new();
    s.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    s.open_project(path.to_string_lossy().into_owned()).unwrap();
    s
}

fn painted(s: &Session) -> usize {
    s.with(|st| Counts::of(&st.editor.project).painted)
}

/// A project file at `path` with `strokes` drawings painted, saved one after another.
fn drawn_file(path: &Path, strokes: usize) -> Arc<Session> {
    Session::with_canvas(200, 100, 12).save_project(path.to_string_lossy().into_owned()).unwrap();
    let s = opened(path);
    for n in 0..strokes {
        if n > 0 {
            s.add_drawing();
        }
        stroke(&s, 20.0 + 10.0 * n as f32);
        assert!(s.save_timed().unwrap().is_some());
    }
    s
}

#[test]
fn counts_say_what_a_project_holds() {
    let dir = folder("counts");
    let path = dir.join("Counts.tsproj");
    let s = drawn_file(&path, 2);
    let c = s.with(|st| Counts::of(&st.editor.project));
    // a project read back from its file counts the same
    let back = opened(&path);
    let read = back.with(|st| Counts::of(&st.editor.project));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!((c.scenes, c.drawings, c.painted), (1, 2, 2), "{c:?}");
    assert_eq!(read, c);
    assert!(c.line().contains("2 drawings, 2 painted"), "{}", c.line());
}

#[test]
fn a_file_a_save_left_unreadable_opens_from_the_copy_kept_at_the_save_before() {
    let dir = folder("previous");
    let path = dir.join("Kept.tsproj");
    let previous = previous_of(&path);
    drop(drawn_file(&path, 2));
    // the copy is the save before the last: one drawing painted
    assert_eq!(painted(&opened(&previous)), 1);
    // a save that put a file that can't be read in the project's place (as a broken writer would)
    let broken = dir.join("broken");
    std::fs::write(&broken, b"PK\x03\x04 not a whole project").unwrap();
    std::fs::rename(&broken, &path).unwrap();
    // must-fail: the file alone doesn't open, so without the copy the work would be gone
    assert!(projfile::read_path(&path).is_err());
    let back = Session::new();
    back.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    let opened_back = back.open_project(path.to_string_lossy().into_owned());
    let reads_now = projfile::read_path(&path).is_ok();
    let damaged = dir.join("Kept.tsproj.damaged").is_file();
    let got = painted(&back);
    // the damaged file and the copy go when the project is deleted
    forget_previous(&path);
    let gone = !previous.exists() && !dir.join("Kept.tsproj.damaged").exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(opened_back.is_ok(), "{opened_back:?}");
    assert_eq!(got, 1);
    assert!(reads_now, "the copy is put back in the file's place");
    assert!(damaged, "the file that couldn't be read is kept aside");
    assert!(gone);
}

#[test]
fn a_save_cut_off_then_a_kill_reopens_the_last_whole_save_and_keeps_the_one_before() {
    let dir = folder("cut");
    let path = dir.join("Cut.tsproj");
    let s = drawn_file(&path, 2);
    let good = std::fs::read(&path).unwrap();
    s.add_drawing();
    stroke(&s, 70.0);
    crate::CUT_SHORT.with(|c| c.set(Some(good.len() / 2)));
    assert!(s.save_timed().is_err());
    drop(s);
    // the app killed now: the last whole save opens, and the copy beside it is whole too
    let back = opened(&path);
    let kept = opened(&previous_of(&path));
    let file = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(file, good);
    assert_eq!(painted(&back), 2);
    assert!(painted(&kept) >= 1);
}

#[test]
fn a_project_emptied_by_nothing_the_user_did_is_never_saved_over_its_drawings() {
    let dir = folder("empty");
    let path = dir.join("Empty.tsproj");
    drop(drawn_file(&path, 2));
    let before = std::fs::read(&path).unwrap();
    let s = opened(&path);
    // the project blanked behind the user's back (no undo step behind it)
    s.with(|st| {
        for clip in &mut st.editor.project.scenes {
            for row in &mut clip.layers {
                row.drawings.clear();
            }
        }
    });
    let refused_save = s.save_timed();
    let after = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(refused_save.is_err(), "{refused_save:?}");
    assert_eq!(after, before, "the file keeps the drawings");
    // must-fail: the same counts with the user's own undo step behind them save
    let none = Counts::default();
    let some = Counts { painted: 2, ..Counts::default() };
    assert!(refused(none, Some(some), false).is_some());
    assert!(refused(none, Some(some), true).is_none());
    assert!(refused(none, None, false).is_none());
    assert!(refused(some, Some(some), false).is_none());
}

#[test]
fn an_emptied_project_never_takes_the_place_of_the_copy_with_drawings() {
    let dir = folder("copy");
    let path = dir.join("Copy.tsproj");
    let previous = previous_of(&path);
    drop(drawn_file(&path, 1));
    std::fs::write(&previous, b"the copy with drawings").unwrap();
    // the file holds nothing drawn and a copy is kept: the copy stays
    keep_previous(&path, false, &|_| true);
    let stayed = std::fs::read(&previous).unwrap();
    // must-fail: a file with drawings does take its place
    keep_previous(&path, true, &|_| true);
    let replaced = std::fs::read(&previous).unwrap();
    let file = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(stayed, b"the copy with drawings");
    assert_eq!(replaced, file);
}

/// Android doesn't let an app make hard links (every save on a phone said "the project's last save
/// couldn't be kept beside it as a copy: Permission denied"): the copy of the save before was never
/// kept there, and a file a save left unreadable had nothing to open from. Where a link is refused
/// the file is copied: kept at each save, and the project opens from it.
#[test]
fn where_hard_links_are_refused_the_save_before_is_kept_as_a_copy_all_the_same() {
    NO_LINKS.with(|n| n.set(true));
    let dir = folder("no-links");
    let path = dir.join("Phone.tsproj");
    let previous = previous_of(&path);
    let s = drawn_file(&path, 2);
    let kept = previous.is_file();
    let kept_painted = if kept { painted(&opened(&previous)) } else { 0 };
    // a third drawing: the copy follows, one save behind
    s.add_drawing();
    stroke(&s, 70.0);
    assert!(s.save_timed().unwrap().is_some());
    let followed = if previous.is_file() { painted(&opened(&previous)) } else { 0 };
    // the file left unreadable: the project opens from the copy
    std::fs::write(dir.join("broken"), b"PK\x03\x04 not a whole project").unwrap();
    std::fs::rename(dir.join("broken"), &path).unwrap();
    let back = Session::new();
    back.set_viewport(300.0, 200.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    let opened_back = back.open_project(path.to_string_lossy().into_owned());
    let got = painted(&back);
    let left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".saving"))
        .collect();
    NO_LINKS.with(|n| n.set(false));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(kept, "no copy of the save before");
    assert_eq!((kept_painted, followed), (1, 2));
    assert!(opened_back.is_ok(), "{opened_back:?}");
    assert_eq!(got, 2);
    assert!(left.is_empty(), "{left:?}");
}
