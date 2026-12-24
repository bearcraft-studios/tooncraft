//! A project is open in one window of the app at a time: a second app started beside the first
//! would save over what the first keeps saving, each losing what the other drew. While a project
//! is open a file named for it ([`lock_of`]) stands locked beside it; the system lets the lock go
//! with the app, however it ends. The projects screen asks the same lock before it opens, renames,
//! moves or deletes a project. A window's own holds are counted by the app: its sessions share one.
//!
//! What two windows keep together (the brush library, the palettes' list) is held only while one
//! of them reads it, adds its own changes and writes it back ([`shared`]).

use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tooncraft_engine::projfile;

use crate::FileError;

/// How long a project (or a folder two windows keep) is waited for: a window that closes, or asks
/// whether it is held, has it a moment longer.
const ENDING: Duration = Duration::from_millis(500);
/// How long between two looks meanwhile.
const AGAIN: Duration = Duration::from_millis(10);
/// What the lock's file adds to the project's name.
const LOCK: &str = ".open";
/// How deep folders are followed for a project open in them.
const MOST_DEPTH: usize = 16;

/// A project this app has open: how many holds of it there are, and its lock (none where the
/// system couldn't make one: the project opens as ever).
#[derive(Debug)]
struct Open {
    holds: usize,
    lock: Option<(PathBuf, File)>,
}

/// The projects this app holds, by their files.
static OPEN: Mutex<BTreeMap<PathBuf, Open>> = Mutex::new(BTreeMap::new());

/// A project held for this app alone, until it is dropped.
#[derive(Debug)]
pub(crate) struct Hold(PathBuf);

/// What a project's file is known by, however its folder is spelled.
pub(crate) fn known_by(project: &Path) -> PathBuf {
    let folder = project.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    match (std::fs::canonicalize(folder), project.file_name()) {
        (Ok(folder), Some(name)) => folder.join(name),
        _ => project.to_path_buf(),
    }
}

/// The file locked while the project at `project` is open: beside it, under a name the projects
/// screen doesn't list.
pub(crate) fn lock_of(project: &Path) -> PathBuf {
    let mut name = project.as_os_str().to_owned();
    name.push(LOCK);
    PathBuf::from(name)
}

/// What is told of the project at `project`, open in another window: one line.
fn told(project: &Path) -> String {
    let name = project.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    format!("\u{201c}{name}\u{201d} is open in another window.")
}

/// The project at `project` is open in another window: the error that says so.
fn open_elsewhere(project: &Path) -> FileError {
    FileError::OpenElsewhere { reason: told(project) }
}

/// What came of asking for the lock file at `lock`.
enum Asked {
    Got(File),
    Taken,
    /// The system makes or keeps no lock there.
    None(std::io::Error),
}

/// Asks for the lock file at `lock` (made if it isn't there), without waiting.
fn ask(lock: &Path) -> Asked {
    loop {
        let file = match File::options().read(true).write(true).create(true).truncate(false).open(lock) {
            Ok(f) => f,
            Err(e) => return Asked::None(e),
        };
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Asked::Taken,
            Err(TryLockError::Error(e)) => return Asked::None(e),
        }
        // (the window that let go of it took the file away between: this one is no longer there
        // for others to find, so it is made again)
        let there = file
            .try_clone()
            .and_then(same_file::Handle::from_file)
            .is_ok_and(|mine| same_file::Handle::from_path(lock).is_ok_and(|now| now == mine));
        if there {
            return Asked::Got(file);
        }
    }
}

/// As [`ask`], a lock another window has waited for a moment ([`ENDING`]).
fn ask_waiting(lock: &Path) -> Asked {
    let until = Instant::now() + ENDING;
    loop {
        match ask(lock) {
            Asked::Taken if Instant::now() < until => std::thread::sleep(AGAIN),
            asked => return asked,
        }
    }
}

impl Hold {
    /// Holds the project at `project` for this app; refused while another window has it open. What
    /// this app still does with its file since it was left is called off first (see
    /// [`crate::finishing`]).
    pub(crate) fn take(project: &Path) -> Result<Hold, FileError> {
        crate::finishing::let_go(project);
        let key = known_by(project);
        let until = Instant::now() + ENDING;
        loop {
            {
                let mut open = OPEN.lock();
                if let Some(o) = open.get_mut(&key) {
                    o.holds += 1;
                    return Ok(Hold(key));
                }
                let lock = lock_of(&key);
                let got = match ask(&lock) {
                    Asked::Got(file) => Some(Some((lock, file))),
                    Asked::Taken => None,
                    Asked::None(e) => {
                        log::warn!("a project couldn't be held for this window alone: {:?}", e.kind());
                        Some(None)
                    }
                };
                if let Some(lock) = got {
                    open.insert(key.clone(), Open { holds: 1, lock });
                    return Ok(Hold(key));
                }
            }
            if Instant::now() >= until {
                return Err(open_elsewhere(project));
            }
            std::thread::sleep(AGAIN);
        }
    }
}

/// The project at `project`, open here, is about to be saved: where its lock's file is gone (its
/// folder renamed or taken away from outside, and made again since) it is locked again there, so
/// that no other window opens it beside this one.
pub(crate) fn hold_again(project: &Path) {
    let key = known_by(project);
    let lock = lock_of(&key);
    if let Some(held) = OPEN.lock().get_mut(&key).and_then(|o| o.lock.as_mut())
        && !lock.exists()
        && let Asked::Got(file) = ask(&lock)
    {
        *held = (lock, file);
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut open = OPEN.lock();
        let Some(o) = open.get_mut(&self.0) else { return };
        o.holds = o.holds.saturating_sub(1);
        if o.holds > 0 {
            return;
        }
        // the file goes while it is still locked, so that nobody locks one about to go
        if let Some(Open { lock: Some((path, file)), .. }) = open.remove(&self.0) {
            let _ = std::fs::remove_file(path);
            drop(file);
        }
    }
}

/// The project at `project` is free for this window: refused if another has it open.
pub(crate) fn free(project: &Path) -> Result<(), FileError> {
    let key = known_by(project);
    if OPEN.lock().contains_key(&key) {
        return Ok(());
    }
    let taken = File::options()
        .read(true)
        .write(true)
        .open(lock_of(&key))
        .is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)));
    if taken { Err(open_elsewhere(project)) } else { Ok(()) }
}

/// What is at `path` (a project, or a folder of them at any depth) is free for this window:
/// refused, by the first project of it open in another, if there is one. What this app still does
/// with projects there since they were left is called off (see [`crate::finishing`]).
pub(crate) fn all_free(path: &Path) -> Result<(), FileError> {
    crate::finishing::let_go(path);
    if !path.is_dir() {
        return free(path);
    }
    let mut folders = vec![(path.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let at = entry.path();
            if at.is_dir() {
                if depth < MOST_DEPTH {
                    folders.push((at, depth + 1));
                }
                continue;
            }
            // (only the projects with a lock beside them need asking)
            let name = entry.file_name().to_string_lossy().into_owned();
            let project = name.strip_suffix(LOCK).map(Path::new);
            if let Some(project) =
                project.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(projfile::EXTENSION)))
            {
                free(&folder.join(project))?;
            }
        }
    }
    Ok(())
}

/// Does `work` with the folder `dir`, that several windows keep the same things in, held for this
/// window: `work` reads what is there, adds its own changes and writes it back. A window that
/// holds it for longer than a moment is not waited for (the work is kept rather than lost).
pub(crate) fn shared<T>(dir: &Path, work: impl FnOnce() -> T) -> T {
    // (the app's own threads one after the other)
    static OURS: Mutex<()> = Mutex::new(());
    let _ours = OURS.lock();
    let lock = dir.join(format!(".library{LOCK}"));
    let _held = dir.is_dir().then(|| match ask_waiting(&lock) {
        Asked::Got(file) => Some(file),
        Asked::Taken => {
            log::warn!("another window keeps {} for long: written all the same", lock.display());
            None
        }
        Asked::None(_) => None,
    });
    work()
}

#[cfg(test)]
pub(crate) mod tests;
