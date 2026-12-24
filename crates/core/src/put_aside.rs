//! Work of a project's that an open found beside its file and that isn't in the project it opened:
//! saves that go with another file than the one there now (an older version of the app saved over it,
//! or a file was put in its place by hand), saves the project can't be read with, or a file that
//! couldn't be read, an older copy opened in its place. All of it stays on the disk; the person is
//! told once, and where the saves still go with a file kept beside the project the two can be made a
//! project of its own.

use std::path::{Path, PathBuf};

use tooncraft_engine::projfile::changes::{Standing, read_with, standing_of};
use tooncraft_engine::projfile::{self, EXTENSION, Packs};

use crate::{FileError, Session, library, save_guard, unix_now, within_free, write_whole_with};

/// The alert's button that makes the work put aside a project of its own.
pub const RECOVER: &str = "Recover";

/// Why the project opened isn't all that was saved of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// Its file isn't the one the saves were to.
    Replaced,
    /// The last saves can't be read, or it can't be read with them.
    Unreadable,
    /// Its file couldn't be read: the copy from the save before opened.
    Older,
}

/// What an open found (see the module's own words).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) why: Why,
    /// The project's file.
    pub(crate) path: PathBuf,
    /// Where the saves that aren't in the project lie now.
    pub(crate) aside: Option<PathBuf>,
}

/// Notes that `aside`, saves of the project whose file is at `path`, was put aside for `why`: with what
/// was found before, whose own reason is what is told (an older copy opened in the file's place), and
/// the first put aside (the last saved).
pub(crate) fn note(found: &mut Option<Found>, why: Why, path: &Path, aside: PathBuf) {
    let found = found.get_or_insert_with(|| Found { why, path: path.to_path_buf(), aside: None });
    found.aside.get_or_insert(aside);
}

/// An alert about work kept beside a project: OK, and [`RECOVER`] where the work can be made a
/// project of its own ([`Session::recover_aside`]).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct KeptAside {
    pub title: String,
    pub message: String,
    pub recover: Option<String>,
}

/// The name of the file at `path`, in quotes.
fn quoted(path: &Path) -> String {
    format!("\u{201c}{}\u{201d}", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default())
}

impl Found {
    /// The file the saves put aside go with, when it is still kept: the copy from before the project's
    /// file was replaced. (One that couldn't be read couldn't with them either: that was tried first.)
    fn goes_with(&self) -> Option<PathBuf> {
        let aside = self.aside.as_ref().filter(|_| self.why == Why::Replaced)?;
        Some(save_guard::previous_of(&self.path)).filter(|file| standing_of(file, aside) == Standing::Goes)
    }

    /// Where the work is kept: one line.
    fn kept_as(&self) -> String {
        let damaged = Some(save_guard::damaged_of(&self.path)).filter(|d| self.why == Why::Older && d.is_file());
        let kept: Vec<String> = self.aside.iter().chain(&damaged).map(|p| quoted(p)).collect();
        if kept.is_empty() { String::new() } else { format!(" Kept beside the project: {}.", kept.join(", ")) }
    }

    /// What the person is told.
    fn told(&self) -> KeptAside {
        let name = self.path.file_stem().map(|n| n.to_string_lossy()).unwrap_or_default();
        let (title, message) = match self.why {
            Why::Replaced => (
                "Some Work Was Set Aside",
                format!("The file of \u{201c}{name}\u{201d} was replaced. Work saved before that isn't in it."),
            ),
            Why::Unreadable => (
                "Some Work Couldn't Be Read",
                format!(
                    "The last save of \u{201c}{name}\u{201d} couldn't be read. The project is as it was before it."
                ),
            ),
            Why::Older => (
                "An Older Save Was Opened",
                format!("\u{201c}{name}\u{201d} couldn't be read, so the save before it was opened."),
            ),
        };
        let recover = self.goes_with().map(|_| RECOVER.to_owned());
        let rest = match recover {
            Some(_) => " Recover makes a project of the work set aside.".to_owned(),
            None => self.kept_as(),
        };
        KeptAside { title: title.to_owned(), message: message + &rest, recover }
    }

    /// The saves put aside and the file they go with made a project of its own beside this one, which
    /// is left as it is, as are they. Its name.
    fn recover(&self, free: Option<u64>) -> Result<String, FileError> {
        let gone = || FileError::Io { reason: "no file is kept that the work goes with".to_owned() };
        let (aside, file) = (self.aside.as_ref().ok_or_else(gone)?, self.goes_with().ok_or_else(gone)?);
        let mut opened = within_free(&file, free, || read_with(&file, aside))?;
        let p = &mut opened.project;
        p.name = format!("{} recovered", p.name);
        p.file.project = projfile::random_uuid();
        let (made, _) = projfile::prepare(p, &opened.state, unix_now(), &Packs::default(), &|_| true)?;
        let dir = self.path.parent().unwrap_or(Path::new(""));
        let to = library::unused(dir, &library::safe_stem(&p.name), Some(EXTENSION), None).ok_or_else(gone)?;
        write_whole_with(&to, &mut |out| made.write_whole(out, &|_| true))
            .map_err(|e| FileError::Io { reason: format!("{}: {e}", to.display()) })?;
        Ok(p.name.clone())
    }
}

#[uniffi::export]
impl Session {
    /// What to tell the person of work the last open found beside the project that isn't in it (told
    /// once). Ask as the editor shows.
    pub fn kept_aside(&self) -> Option<KeptAside> {
        let found = {
            let mut st = self.shared.state.lock();
            let (found, told) = st.found.as_mut()?;
            if std::mem::replace(told, true) {
                return None;
            }
            found.clone()
        };
        Some(found.told())
    }

    /// The alert's [`RECOVER`]: makes the work put aside a project of its own beside the open one, and
    /// says what came of it. A big project takes a while: never on the interface's own thread.
    pub fn recover_aside(&self) -> Option<KeptAside> {
        let found = self.shared.state.lock().found.as_ref().map(|(found, _)| found.clone())?;
        let (title, message) = match found.recover(self.memory_free()) {
            Ok(name) => {
                log::info!("the work put aside was made a project of its own");
                ("Recovered", format!("\u{201c}{name}\u{201d} is on the projects screen."))
            }
            Err(e) => {
                let why = crate::applog::work::hidden(&e.to_string(), &found.path.to_string_lossy());
                log::warn!("the work put aside couldn't be made a project of its own: {why}");
                ("It Couldn't Be Recovered", format!("Nothing was lost.{}", found.kept_as()))
            }
        };
        Some(KeptAside { title: title.to_owned(), message, recover: None })
    }
}
