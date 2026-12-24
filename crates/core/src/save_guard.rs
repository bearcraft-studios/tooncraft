//! What keeps a project's work across saves and opens: how much a project holds (said in the log
//! at each save and open), the copy of its file kept from the save before (opened in its place
//! when the file can't be read), and the save refused that would put a project with nothing drawn
//! over a file with drawings.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use tooncraft_engine::project::Project;
use tooncraft_engine::projfile;

use crate::FileError;
use crate::put_aside::{Found, Why};

/// How much a project holds, for the log and for [`refused`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub scenes: usize,
    pub symbols: usize,
    pub layers: usize,
    pub drawings: usize,
    /// The drawings' layers ever painted on, or holding vector lines.
    pub painted: usize,
}

impl Counts {
    pub(crate) fn of(p: &Project) -> Self {
        let mut c = Counts { scenes: p.scenes.len(), symbols: p.symbols.len(), ..Counts::default() };
        for clip in p.scenes.iter().chain(p.symbols.iter().map(|s| &*s.clip)) {
            c.layers += clip.layers.len();
            for d in clip.layers.iter().flat_map(|r| &r.drawings) {
                c.drawings += 1;
                c.painted += d
                    .layers
                    .iter()
                    .filter(|l| l.pixels.stamp() != 0 || l.vector.as_ref().is_some_and(|v| !v.shapes.is_empty()))
                    .count();
            }
        }
        c
    }

    pub(crate) fn line(&self) -> String {
        format!(
            "{} scenes, {} symbols, {} layers, {} drawings, {} painted",
            self.scenes, self.symbols, self.layers, self.drawings, self.painted
        )
    }
}

/// Whether a save of a project holding `now` over the file last saved or opened holding `before`
/// is refused: nothing is painted any more where the file has paintings, and nothing done in
/// this session emptied it (no step to undo, nor, everything undone, one to redo). Such a project never came from the user's
/// hand, and the file keeps their work; leaving the project then closes it as last saved.
pub(crate) fn refused(now: Counts, before: Option<Counts>, worked: bool) -> Option<FileError> {
    let before = before.filter(|b| now.painted == 0 && b.painted > 0 && !worked)?;
    Some(FileError::Io {
        reason: format!(
            "the project shows nothing drawn, where its file holds {} drawn layers: it wasn't saved over them",
            before.painted
        ),
    })
}

/// Where the copy of the project file at `path` from the save before is kept (beside it, under a
/// name the projects screen doesn't list).
pub(crate) fn previous_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".previous");
    PathBuf::from(name)
}

/// Before a save writes over the project file at `path`: the file as it is kept as
/// [`previous_of`] it, by a second name for the same file (no copy made; the save then puts a new
/// file in its place). Not while the file holds nothing drawn and a copy is kept already
/// (`file_painted`), so that a project emptied never takes the place of the copy with drawings.
/// Where a copy has to be made `go_on` hears how far it is (0..1), and calls it off: the copy kept
/// before stays.
pub(crate) fn keep_previous(path: &Path, file_painted: bool, go_on: &dyn Fn(f32) -> bool) {
    static TOLD: AtomicBool = AtomicBool::new(false);
    let previous = previous_of(path);
    if !path.is_file() || (!file_painted && previous.is_file()) {
        return;
    }
    // a link costs nothing; where the system refuses one (Android doesn't let apps make them), a
    // copy of the file
    if let Err(e) = link(path, &previous).or_else(|_| crate::copy_whole_while(path, &previous, go_on).map(|_| ()))
        && !TOLD.swap(true, Ordering::Relaxed)
    {
        log::warn!("the project's last save couldn't be kept beside it as a copy: {e} (told once)");
    }
}

/// A hard link of the file at `path` made at `to`, in place of what was there.
fn link(path: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if NO_LINKS.with(std::cell::Cell::get) {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    }
    let mut beside = to.as_os_str().to_owned();
    beside.push(".saving");
    let beside = PathBuf::from(beside);
    let _ = std::fs::remove_file(&beside);
    std::fs::hard_link(path, &beside)?;
    let put = std::fs::rename(&beside, to);
    // (renamed over another link of the same file it stays: nothing to do)
    let _ = std::fs::remove_file(&beside);
    put
}

#[cfg(test)]
thread_local! {
    /// Hard links refused on this thread, as Android refuses an app's (a test's own).
    pub(crate) static NO_LINKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The project file at `path` couldn't be read (`why`): the copy kept from the save before, read
/// in its place when there is one and it reads (never for a file too big for the memory free).
/// The file that couldn't be read is moved aside (`name.tsproj.damaged`) and the copy put in its
/// place, so that the next save starts from it.
pub(crate) fn read_previous(
    path: &Path,
    why: &FileError,
    free: Option<u64>,
) -> Option<(projfile::Opened, crate::changes::LastSave)> {
    let previous = previous_of(path);
    if matches!(why, FileError::NotEnoughMemory { .. }) || !previous.is_file() {
        return None;
    }
    let mut opened = crate::read_project_within(&previous, free).ok()?;
    if path.exists() {
        let _ = std::fs::rename(path, damaged_of(path));
    }
    if std::fs::hard_link(&previous, path).is_err() {
        let _ = crate::copy_whole(&previous, path);
    }
    // (the next save writes the file whole)
    let mut last = crate::changes::LastSave::of(path.to_path_buf());
    // (the changes beside the file are to that copy when the file that couldn't be read had only just
    // taken its place: they hold the work since, and are put into the file once the project is left)
    if projfile::changes::in_two(path)
        && let Ok(with) = crate::read_known_within(path, free)
    {
        if with.changes {
            opened = with.opened;
            (last.changes, last.place) = (true, false);
        }
        // (changes it can't be read with are put by, never put into the file: see `changes::tidy`)
        (last.unread, last.before) = (with.unread, with.before);
    }
    // (with the last of them nothing is missing that was saved: nothing to tell)
    if !last.changes || last.unread {
        last.found = Some(Found { why: Why::Older, path: path.to_path_buf(), aside: None });
    }
    log::warn!(
        "the project file couldn't be read ({}); the copy kept at the save before opened in its place: {}",
        crate::applog::work::hidden(&why.to_string(), &path.to_string_lossy()),
        Counts::of(&opened.project).line()
    );
    Some((opened, last))
}

/// Where the project file at `path` is put by when it can't be read and another takes its place.
pub(crate) fn damaged_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".damaged");
    PathBuf::from(name)
}

/// The project file at `path` taken away: its kept copy (and a damaged file moved aside), and the
/// changes beside it, go with it.
pub(crate) fn forget_previous(path: &Path) {
    crate::changes::forget(path);
    let _ = std::fs::remove_file(previous_of(path));
    let _ = std::fs::remove_file(damaged_of(path));
}

/// The project file at `from` now at `to`: its kept copy follows it.
pub(crate) fn move_previous(from: &Path, to: &Path) {
    if from != to {
        let _ = std::fs::rename(previous_of(from), previous_of(to));
    }
}

#[cfg(test)]
mod tests;
