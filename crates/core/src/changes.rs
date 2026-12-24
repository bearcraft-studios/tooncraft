//! How a save reaches the disk: a big project's saves write what changed beside its file (see
//! `projfile::changes`), a small one's, and one that changed much, the file whole. And what the app
//! does with the two as files: a project copied out, backed up, moved or renamed takes its changes
//! along, and changes that a kill left behind are seen to as the project is opened.

use std::path::{Path, PathBuf};

use tooncraft_engine::projfile::changes::{Origin, Prepared, Standing, beside, standing, write_together};
use tooncraft_engine::projfile::{self, Packs};

use crate::{copy_whole_while, put_whole, save_guard, write_whole_with};

/// A project smaller than this is always written whole: that takes no time.
const LEAST: u64 = 16 << 20;
/// The most changes kept beside a file (never more than half of the project): past it the file is
/// written whole, and the changes start again from nothing.
const MOST: u64 = 64 << 20;

#[cfg(test)]
thread_local! {
    /// [`LEAST`] on this thread (a test's own).
    pub(crate) static LEAST_HERE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn least() -> u64 {
    #[cfg(test)]
    if let Some(least) = LEAST_HERE.with(std::cell::Cell::get) {
        return least;
    }
    LEAST
}

/// What one save of a project's file (or its open) hands the next.
#[derive(Debug)]
pub(crate) struct LastSave {
    pub(crate) path: PathBuf,
    /// The pictures it packed and the thumbnails it drew.
    pub(crate) packs: Packs,
    /// The file as it is on the disk, so far as it is known (none: the next save writes it whole).
    pub(crate) origin: Option<Origin>,
    /// Changes are kept beside the file; and those are only to where the editor was.
    pub(crate) changes: bool,
    pub(crate) place: bool,
    /// How many clips the file has no thumbnail of that a save put off.
    pub(crate) owed: usize,
    /// When it was saved, seconds since 1970.
    pub(crate) at: i64,
    /// A file smaller than this is always written whole.
    least: u64,
}

impl LastSave {
    /// The file at `path`, nothing known of it.
    pub(crate) fn of(path: PathBuf) -> LastSave {
        let packs = Packs::default();
        LastSave { path, packs, origin: None, changes: false, place: true, owed: 0, at: 0, least: least() }
    }

    /// Puts `file` on the disk, whole or as what changed (`place`: only where the editor was did,
    /// since the last save); `painted`: the file there has drawings (see
    /// [`save_guard::keep_previous`]). `go_on` hears how far a whole write is (0..1), and calls it
    /// off. How many bytes were written.
    pub(crate) fn put(
        &mut self,
        file: &Prepared,
        place: bool,
        painted: bool,
        go_on: &dyn Fn(f32) -> bool,
    ) -> std::io::Result<u64> {
        let path = &self.path;
        let all = file.bytes();
        let small = self
            .origin
            .as_ref()
            .filter(|o| all >= self.least && o.is_at(path))
            .and_then(|o| file.changed(o))
            .filter(|c| c.bytes() <= (all / 2).min(MOST));
        if let Some(changed) = small {
            let place = place && self.place;
            write_whole_with(&beside(path), &mut |to| changed.write(to, place))?;
            let bytes = changed.bytes();
            self.changes = true;
            self.place = place;
            return Ok(bytes);
        }
        // the file as the save before left it kept beside it: what an open falls back on
        save_guard::keep_previous(path, painted, &|f| go_on(f * 0.4));
        write_whole_with(path, &mut |to| file.write_whole(to, &|f| go_on(0.4 + f * 0.6)))?;
        written_in(path);
        self.origin = (all >= self.least).then(|| Origin::written(path, file)).flatten();
        self.changes = false;
        self.place = true;
        Ok(all)
    }
}

/// Where changes that don't go with the project file at `path` are put by.
fn aside_of(path: &Path) -> PathBuf {
    let mut name = beside(path).into_os_string();
    name.push(".aside");
    PathBuf::from(name)
}

#[cfg(test)]
thread_local! {
    /// How [`tidy`] finds the changes beside a file to stand on this thread, whatever they are (a
    /// test's: a file that for a moment can't be opened).
    pub(crate) static STANDS_HERE: std::cell::Cell<Option<Standing>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// Done once on this thread between an open's read of a project and [`tidy`] (a test's: what
    /// another program does with the files meanwhile).
    pub(crate) static AFTER_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

/// What a kill left beside the project file at `path`, just opened by this window, seen to: files
/// half written, and changes that were written into the file already, go; changes that go with
/// another file than this are put by, never thrown away. `laid`: the open read the project with
/// the changes beside it, which so go with it: they are not judged a second time (a file that for a
/// moment couldn't be opened then had them put by, and the project opened without them the next
/// time).
///
/// Refused when changes lie beside the file that go with it, or that can't be looked at, and the
/// open read none (their file couldn't be opened for a moment): the project is never opened without
/// them, its next save would write over them. The open reads it again.
pub(crate) fn tidy(path: &Path, laid: bool) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(then) = AFTER_READ.with(std::cell::RefCell::take) {
        then();
    }
    for whole in [path.to_path_buf(), beside(path), save_guard::previous_of(path)] {
        let mut half = whole.into_os_string();
        half.push(".saving");
        let _ = std::fs::remove_file(half);
    }
    if laid {
        return Ok(());
    }
    #[cfg(test)]
    let stands = STANDS_HERE.with(std::cell::Cell::get).unwrap_or_else(|| standing(path));
    #[cfg(not(test))]
    let stands = standing(path);
    match stands {
        Standing::None if !beside(path).exists() => {}
        Standing::None | Standing::Goes => {
            return Err(std::io::Error::other("the changes kept beside the project's file couldn't be read"));
        }
        Standing::Taken => written_in(path),
        Standing::Strange => {
            log::warn!("the changes beside the project's file aren't to that file: put by");
            put_by(path);
        }
    }
    Ok(())
}

/// The changes beside the project file at `path` put by: they aren't part of the project, and are
/// never thrown away.
fn put_by(path: &Path) {
    let _ = std::fs::rename(beside(path), aside_of(path));
}

/// The changes beside the project file at `path` go: the file was written whole with them in it.
pub(crate) fn written_in(path: &Path) {
    let _ = std::fs::remove_file(beside(path));
}

/// The changes beside the project file at `path` go, and any put by: another project was put in its
/// place, or it was taken away.
pub(crate) fn forget(path: &Path) {
    written_in(path);
    let _ = std::fs::remove_file(aside_of(path));
}

/// The project file at `from` given the name `to`, the changes beside it with it: whatever ends the
/// app meanwhile, they lie beside it under the one name or the other. The copy kept of it from the
/// save before follows it: left behind it stayed for good, and would open in place of the next
/// project given that name, should that one's file not read.
pub(crate) fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    renamed(from, to)?;
    save_guard::move_previous(from, to);
    Ok(())
}

fn renamed(from: &Path, to: &Path) -> std::io::Result<()> {
    let (had, goes) = (beside(from), beside(to));
    if !had.is_file() {
        return std::fs::rename(from, to);
    }
    // (another case of the same name, where that is one file)
    if same_file::is_same_file(&had, &goes).unwrap_or(false) {
        std::fs::rename(from, to)?;
        return std::fs::rename(&had, &goes);
    }
    let _ = std::fs::remove_file(&goes);
    if std::fs::hard_link(&had, &goes).is_err() {
        crate::copy_whole(&had, &goes)?;
    }
    let moved = std::fs::rename(from, to);
    let _ = std::fs::remove_file(if moved.is_ok() { &had } else { &goes });
    moved
}

/// When the project at `path` (its file's facts `meta`) was last written, in nanoseconds since 1970,
/// and how many bytes it takes: its file and the changes beside it.
pub(crate) fn stamp(path: &Path, meta: &std::fs::Metadata) -> (u128, u64) {
    let of = |m: &std::fs::Metadata| {
        let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        (at.map_or(0, |d| d.as_nanos()), m.len())
    };
    let (at, len) = of(meta);
    match std::fs::metadata(beside(path)) {
        Ok(changes) => {
            let (then, more) = of(&changes);
            (at.max(then), len + more)
        }
        Err(_) => (at, len),
    }
}

/// Copies the project file `from` to `to` as [`copy_whole_while`] does, the changes kept beside it
/// put in: `to` is the project as last saved. (Any other file is copied as it is.)
pub fn copy_project_while(from: &Path, to: &Path, mut go_on: impl FnMut(f32) -> bool) -> std::io::Result<bool> {
    if standing(from) == Standing::Goes {
        let mut together = false;
        let made = put_whole(to, |half| {
            let mut out = crate::Beside::new(half, true)?;
            let mut off = false;
            let written = write_together(from, &mut out, crate::unix_now(), &mut |f| {
                off = !go_on(f);
                !off
            });
            if off {
                return Ok(false);
            }
            together = written?;
            out.done()?;
            Ok(together && go_on(1.0))
        })?;
        // (else they were written into the file meanwhile)
        if together || made {
            return Ok(made);
        }
        if !go_on(0.0) {
            return Ok(false);
        }
    }
    copy_whole_while(from, to, go_on)
}

/// Copies the project file at `from` to `to`, the changes kept beside it put in: what an interface
/// hands out of the app is always one whole file.
#[uniffi::export]
pub fn copy_project(from: String, to: String) -> Result<(), crate::FileError> {
    match copy_project_while(Path::new(&from), Path::new(&to), |_| true) {
        Ok(true) => Ok(()),
        Ok(false) => Err(crate::FileError::Io { reason: "it wasn't copied".to_owned() }),
        Err(e) => Err(crate::FileError::Io { reason: e.to_string() }),
    }
}

/// Writes the project file at `path` whole, the changes beside it put in; `go_on` is asked all along,
/// and calls it off (all stays as it was). The changes stay beside the file they are in now until
/// that file has been read, the next time the project opens ([`tidy`] takes them away then): the
/// file is written here and never read back, and should it not read, the copy kept of the one before
/// opens with them laid over it ([`save_guard::read_previous`]), nothing of the work missing.
pub(crate) fn fold(path: &Path, go_on: &dyn Fn() -> bool) -> std::io::Result<()> {
    let off = || std::io::Error::from(std::io::ErrorKind::Interrupted);
    save_guard::keep_previous(path, true, &|_| go_on());
    if !go_on() {
        return Err(off());
    }
    let mut together = false;
    write_whole_with(path, &mut |to| {
        together = write_together(path, to, crate::unix_now(), &mut |_| go_on())?;
        // (none to put in: the file stays the one it is)
        if together { Ok(()) } else { Err(off()) }
    })
}

/// The project at `path` read to be opened (see [`crate::read_project_within`]), and what the next
/// save of it starts from.
pub(crate) fn known(path: &Path, read: projfile::changes::Read) -> (projfile::Opened, LastSave) {
    if read.unread {
        log::warn!(
            "the project couldn't be read with the changes beside its file: opened from the file alone, they are put by"
        );
        put_by(path);
    }
    let last =
        LastSave { origin: read.origin, changes: read.changes, place: read.place, ..LastSave::of(path.to_path_buf()) };
    (read.opened, last)
}

#[cfg(test)]
pub(crate) mod tests;
