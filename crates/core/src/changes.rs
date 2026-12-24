//! How a save reaches the disk: a big project's saves write what changed beside its file (see
//! `projfile::changes`), a small one's, and one that changed much, the file whole. And what the app
//! does with the two as files: a project copied out, backed up, moved or renamed takes its changes
//! along, and changes that a kill left behind are seen to as the project is opened.

use std::path::{Path, PathBuf};

use tooncraft_engine::projfile::changes::{
    Origin, Prepared, Standing, before, beside, in_two, standing_of, whole, write_together,
};
use tooncraft_engine::projfile::{self, Packs};

use crate::put_aside::{self, Found, Why};
use crate::{copy_whole_while, put_whole, save_guard, write_whole_keeping, write_whole_with};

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
    /// How the open read it, until [`tidy`] has seen to it: the last changes were left out, for they
    /// can't be read; and those of the save before were read (see [`projfile::changes::Read`]).
    pub(crate) unread: bool,
    pub(crate) before: bool,
    /// How many clips the file has no thumbnail of that a save put off.
    pub(crate) owed: usize,
    /// When it was saved, seconds since 1970.
    pub(crate) at: i64,
    /// What the open found beside the file that isn't in the project it opened, to be told.
    pub(crate) found: Option<Found>,
    /// A file smaller than this is always written whole.
    least: u64,
}

impl LastSave {
    /// The file at `path`, nothing known of it.
    pub(crate) fn of(path: PathBuf) -> LastSave {
        LastSave {
            path,
            packs: Packs::default(),
            origin: None,
            changes: false,
            place: true,
            unread: false,
            before: false,
            owed: 0,
            at: 0,
            found: None,
            least: least(),
        }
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
            // (the changes of the save before stay beside these, by a new name alone: should these not
            // be read some day, one save is lost and not all of them)
            let kept = self.changes.then(|| before(path));
            write_whole_keeping(&beside(path), kept.as_deref(), &mut |to| changed.write(to, place))?;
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

/// Where changes that don't go with the project file at `path` are put by for the `n`th time (from 1).
fn aside_of(path: &Path, n: u32) -> PathBuf {
    let mut name = beside(path).into_os_string();
    name.push(".aside");
    if n > 1 {
        name.push(format!(" {n}"));
    }
    PathBuf::from(name)
}

/// The first of those names that is free: changes put by never take the place of others.
fn free_aside(path: &Path) -> std::io::Result<PathBuf> {
    (1..10_000)
        .map(|n| aside_of(path, n))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .ok_or_else(|| std::io::Error::other("no free name to put the changes by under"))
}

/// All that was put by of the project file at `path`.
fn asides(path: &Path) -> Vec<PathBuf> {
    let first = aside_of(path, 1);
    let (Some(dir), Some(name)) = (path.parent(), first.file_name().map(|n| n.to_string_lossy().into_owned())) else {
        return Vec::new();
    };
    let ours = |found: &str| {
        let rest = found.strip_prefix(&name);
        rest.is_some_and(|r| r.is_empty() || r.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok()))
    };
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| ours(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

/// What was put by of the project file at `from`, now at `to`, follows it.
pub(crate) fn move_asides(from: &Path, to: &Path) {
    for aside in asides(from) {
        if let Err(e) = free_aside(to).and_then(|to| std::fs::rename(&aside, to)) {
            log::warn!("changes put by stay under the project's old name: {:?}", e.kind());
        }
    }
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

/// What a kill left beside the project file `last` knows, just opened by this window, seen to: files
/// half written, and changes that were written into the file already, go; changes that go with
/// another file than this, or can't be read, are put by, never thrown away, for the person to be told
/// of ([`LastSave::found`]). Changes the open read the project with ([`LastSave::changes`]) so go with
/// it: they are not judged a second time (a file that for a moment couldn't be opened then had them put
/// by, and the project opened without them the next time). Those of the save before take the place of
/// last ones that can't be read, or aren't there (an app ended as a save put them in place).
///
/// Refused when changes lie beside the file that go with it, or that can't be looked at, and the
/// open read none (their file couldn't be opened for a moment), and when any can't be put by: the
/// project is never opened without them, its next save would write over them. The open reads it again.
pub(crate) fn tidy(last: &mut LastSave) -> std::io::Result<()> {
    let path = &last.path;
    #[cfg(test)]
    if let Some(then) = AFTER_READ.with(std::cell::RefCell::take) {
        then();
    }
    for whole in [path.to_path_buf(), beside(path), save_guard::previous_of(path)] {
        let mut half = whole.into_os_string();
        half.push(".saving");
        let _ = std::fs::remove_file(half);
    }
    let _ = std::fs::remove_file(crate::held::lent_of(path));
    if last.unread {
        log::warn!("the last changes beside the project's file can't be read: the project opened without them");
        let unread = if beside(path).exists() { beside(path) } else { before(path) };
        let aside = put_by(path, &unread)?;
        put_aside::note(&mut last.found, Why::Unreadable, path, aside);
        last.unread = false;
    }
    if last.before {
        std::fs::rename(before(path), beside(path))?;
        last.before = false;
    }
    if last.changes {
        return Ok(());
    }
    for changes in [beside(path), before(path)] {
        #[cfg(test)]
        let stands = STANDS_HERE.with(std::cell::Cell::get).unwrap_or_else(|| standing_of(path, &changes));
        #[cfg(not(test))]
        let stands = standing_of(path, &changes);
        let why = match stands {
            Standing::None if !changes.exists() => continue,
            Standing::None | Standing::Goes => {
                return Err(std::io::Error::other("the changes kept beside the project's file couldn't be read"));
            }
            Standing::Taken => {
                written_in(path);
                break;
            }
            Standing::Strange => Why::Replaced,
            Standing::Damaged => Why::Unreadable,
        };
        log::warn!("the changes beside the project's file aren't to that file, or can't be read: put by ({why:?})");
        let aside = put_by(path, &changes)?;
        // (those of the save before hold nothing that these don't)
        if whole(&aside) {
            let _ = std::fs::remove_file(before(path));
        }
        put_aside::note(&mut last.found, why, path, aside);
    }
    Ok(())
}

/// The changes at `changes`, beside the project file at `path`, put by, and where: they aren't part of
/// the project, and are never thrown away.
fn put_by(path: &Path, changes: &Path) -> std::io::Result<PathBuf> {
    let aside = free_aside(path)?;
    std::fs::rename(changes, &aside)?;
    Ok(aside)
}

/// The changes beside the project file at `path` go: the file was written whole with them in it. (Those
/// of the save before first: alone there they would pass for the last.)
pub(crate) fn written_in(path: &Path) {
    let _ = std::fs::remove_file(before(path));
    let _ = std::fs::remove_file(beside(path));
}

/// The changes beside the project file at `path` go, and any put by: another project was put in its
/// place, or it was taken away.
pub(crate) fn forget(path: &Path) {
    written_in(path);
    for aside in asides(path) {
        let _ = std::fs::remove_file(aside);
    }
    let _ = std::fs::remove_file(crate::held::lent_of(path));
}

/// The project file at `from` given the name `to`, the changes beside it with it: whatever ends the
/// app meanwhile, they lie beside it under the one name or the other. The copy kept of it from the
/// save before follows it, and what was put by: left behind it stayed for good, and would open in
/// place of the next project given that name, should that one's file not read.
pub(crate) fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    renamed(from, to)?;
    let _ = std::fs::rename(before(from), before(to));
    save_guard::move_previous(from, to);
    move_asides(from, to);
    Ok(())
}

fn renamed(from: &Path, to: &Path) -> std::io::Result<()> {
    let (had, goes) = (beside(from), beside(to));
    // (those of the save before alone there are the last: see [`tidy`])
    if !had.is_file() && before(from).is_file() {
        std::fs::rename(before(from), &had)?;
    }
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

/// Reads the project at `path` to write it anew under another name: what it is, and whether the last
/// changes beside its file aren't in that (they are another file's, or can't be read: see
/// [`written_anew`]). Refused when they are its own and weren't read (their file couldn't be opened for
/// a moment): it would be written without them, and they taken away.
pub(crate) fn read_to_write_anew(path: &Path) -> Result<(projfile::Opened, bool), crate::FileError> {
    let read = projfile::changes::read_known(path)?;
    let left = match standing_of(path, &beside(path)) {
        _ if read.unread => true,
        _ if read.changes || !beside(path).exists() => false,
        Standing::Taken => false,
        Standing::Strange | Standing::Damaged => true,
        Standing::None | Standing::Goes => {
            return Err(crate::FileError::Io { reason: "the changes beside its file couldn't be read".to_owned() });
        }
    };
    Ok((read.opened, left))
}

/// The project that was at `path` was written anew at `to`: the changes that were beside it go, for they
/// are in it; those that aren't (`left`) follow it, and are put by, and told of, as it next opens
/// ([`tidy`]).
pub(crate) fn written_anew(path: &Path, to: &Path, left: bool) {
    if !left {
        return written_in(path);
    }
    for (from, to) in [(beside(path), beside(to)), (before(path), before(to))] {
        if from != to && from.exists() {
            // (one that can't follow stays where it is)
            if let Err(e) = std::fs::rename(&from, to) {
                log::warn!("changes that couldn't be read stay under the project's old name: {:?}", e.kind());
            }
        }
    }
}

/// When the project at `path` (its file's facts `meta`) was last written, in nanoseconds since 1970,
/// and how many bytes it takes: its file and the changes beside it.
pub(crate) fn stamp(path: &Path, meta: &std::fs::Metadata) -> (u128, u64) {
    let of = |m: &std::fs::Metadata| {
        let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        (at.map_or(0, |d| d.as_nanos()), m.len())
    };
    let (at, len) = of(meta);
    match std::fs::metadata(beside(path)).or_else(|_| std::fs::metadata(before(path))) {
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
    if in_two(from) {
        let mut together = false;
        let made = put_whole(to, |half| {
            let mut out = crate::Beside::new(half, true)?;
            let mut off = false;
            let written = write_together(from, false, &mut out, crate::unix_now(), &mut |f| {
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
    let saved = std::fs::metadata(beside(path)).or_else(|_| std::fs::metadata(before(path))).and_then(|m| m.modified());
    let mut together = false;
    write_whole_with(path, &mut |to| {
        together = write_together(path, true, to, crate::unix_now(), &mut |_| go_on())?;
        // (none to put in: the file stays the one it is)
        if together { Ok(()) } else { Err(off()) }
    })?;
    let _ = std::fs::remove_file(before(path));
    // (the file is from when the work was saved: put together a day later, it isn't changed then)
    if let Ok(saved) = saved {
        let _ = std::fs::File::options().write(true).open(path).and_then(|f| f.set_modified(saved));
    }
    Ok(())
}

/// The project at `path` read to be opened (see [`crate::read_project_within`]), and what the next
/// save of it starts from.
pub(crate) fn known(path: &Path, read: projfile::changes::Read) -> (projfile::Opened, LastSave) {
    let last = LastSave {
        origin: read.origin,
        changes: read.changes,
        place: read.place,
        unread: read.unread,
        before: read.before,
        ..LastSave::of(path.to_path_buf())
    };
    (read.opened, last)
}

#[cfg(test)]
pub(crate) mod tests;
