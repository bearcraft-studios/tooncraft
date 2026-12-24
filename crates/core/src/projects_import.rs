//! The projects screen's Import run on a thread of its own while the progress sheet shows: the
//! files picked (or dropped on the screen, or opened with the app) taken in one after another as
//! [`ProjectLibrary::import_file`] takes each, the bar split evenly among them.
//!
//! The sheet shows at once: "Importing", and "Importing PSD" while a PSD is read and made into a
//! project (its part of the bar filled half by reading the file, half as its layers are taken in);
//! Cancel stops the import before its next block, layer or file (the files taken in before it
//! stay). Once it is over, what it did is told once: the project to open (a PSD picked alone) or
//! else the one project made to scroll to (a file picked alone), and the first file that couldn't
//! be taken in, or else the first note.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use tooncraft_engine::psdfile::build::Progress;

use crate::library::{ProjectImport, ProjectLibrary};
use crate::media_import::{IMPORTING, IMPORTING_PSD, ImportPath, ProgressSheet};
use crate::psd_import::{PSD_ENDINGS, is_psd};
use crate::{FileError, Session};

/// What the projects screen's Import did.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct ProjectsImportReport {
    /// The project to open now: a PSD's, when it was the only file picked.
    pub open: Option<String>,
    /// The new project the screen scrolls to (see [`ProjectLibrary::scroll_to_item`]): the one made
    /// of a project file picked alone (a PSD picked alone opens instead).
    pub show: Option<String>,
    /// What to tell: the first file that couldn't be taken in and why, or else the first note.
    pub message: Option<String>,
    /// How many files were taken in.
    pub taken: u32,
}

/// How much of a file is read at once (the bar moves and Cancel is heard between blocks).
const BLOCK: usize = 1 << 20;

/// The most room set aside for a file before it is read (it grows past that as it is read).
const SET_ASIDE_MOST: usize = 1 << 30;

/// The room set aside for reading a file of `size` bytes: its size, at most [`SET_ASIDE_MOST`].
/// Never the size cut down to a pointer's width, which on a 32-bit device made a 7 GB file's 3 GB:
/// more than such a device can set aside at once.
pub(crate) fn set_aside(size: u64) -> usize {
    usize::try_from(size).unwrap_or(usize::MAX).min(SET_ASIDE_MOST)
}

/// The share of a PSD's part of the bar its reading fills (its layers taken in fill the rest).
const PSD_READ_SHARE: f32 = 0.5;

/// An Import under way.
#[derive(Debug)]
pub(crate) struct Job {
    title: Mutex<&'static str>,
    progress: Mutex<f32>,
    cancelled: AtomicBool,
    /// What it did, once it is over.
    done: Mutex<Option<ProjectsImportReport>>,
}

impl Job {
    /// An Import of `files`, its title the first one's (none read yet).
    fn new(files: &[ImportPath]) -> Job {
        Job {
            title: Mutex::new(files.first().map_or(IMPORTING, |f| title_of(&f.name))),
            progress: Mutex::new(0.0),
            cancelled: AtomicBool::new(false),
            done: Mutex::new(None),
        }
    }

    fn set_progress(&self, v: f32) {
        *self.progress.lock() = v.clamp(0.0, 1.0);
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// The file at `path` read in blocks, the bar filled from `base` by `share` as it is read; none
/// when Cancel stopped it (an error when it couldn't be read).
fn read_file(job: &Job, path: &str, base: f32, share: f32) -> Result<Option<Vec<u8>>, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_or(0, |m| m.len());
    let mut bytes = Vec::with_capacity(set_aside(size));
    let mut block = vec![0u8; BLOCK];
    loop {
        if job.cancelled() {
            return Ok(None);
        }
        let n = file.read(&mut block).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(block.get(..n).unwrap_or_default());
        if size > 0 {
            job.set_progress(base + share * (bytes.len() as f32 / size as f32).min(1.0));
        }
    }
    Ok(Some(bytes))
}

/// The sheet's title while a file named `name` is read: "Importing PSD" for a PSD's name.
fn title_of(name: &str) -> &'static str {
    let ending = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if PSD_ENDINGS.contains(&ending.as_str()) { IMPORTING_PSD } else { IMPORTING }
}

/// Every file of `files` taken into `library` in turn, the bar split evenly among them: what it
/// did. Called off, it stops there and tells nothing more.
pub(crate) fn run(
    job: &Job,
    library: &ProjectLibrary,
    session: &Arc<Session>,
    files: &[ImportPath],
) -> ProjectsImportReport {
    let mut report = ProjectsImportReport::default();
    let mut note = None;
    let picked = u32::try_from(files.len()).unwrap_or(u32::MAX);
    let n = files.len().max(1) as f32;
    for (i, f) in files.iter().enumerate() {
        if job.cancelled() {
            break;
        }
        let (base, share) = (i as f32 / n, 1.0 / n);
        let started = std::time::Instant::now();
        let kind = crate::applog::work::kind_of(&f.name);
        let name = f.name.rsplit(['/', '\\']).next().unwrap_or(&f.name).to_owned();
        let title = title_of(&name);
        let named_psd = title == IMPORTING_PSD;
        *job.title.lock() = title;
        let read_share = if named_psd { share * PSD_READ_SHARE } else { share };
        let bytes = match read_file(job, &f.path, base, read_share) {
            Ok(Some(b)) => b,
            Ok(None) => break,
            Err(why) => {
                let told = crate::applog::work::hidden(&why.to_string(), &f.path);
                crate::applog::work::told("import", true, &format!("a {kind} file couldn't be read: {told}"));
                report.message.get_or_insert(format!("{name} couldn't be imported: {why}"));
                continue;
            }
        };
        let kb = bytes.len() / 1024;
        let psd = is_psd(&name, &bytes);
        if psd {
            *job.title.lock() = IMPORTING_PSD;
        }
        // a PSD's layers fill the rest of its part as they are taken in (none left for one known
        // only by how it starts)
        let from = base + read_share;
        let layers = |done: f32| {
            job.set_progress(from + (base + share - from) * done);
            !job.cancelled()
        };
        let progress: Option<Progress<'_>> = if psd { Some(&layers) } else { None };
        match library.import_told(session, &name, bytes, picked, progress) {
            Ok(made) => {
                let ms = started.elapsed().as_millis();
                let what = taken_as(&made);
                crate::applog::work::told(
                    "import",
                    false,
                    &format!("a {kind} file ({kb} KB) taken in {what} in {ms} ms"),
                );
                report.taken += 1;
                match made {
                    ProjectImport::Psd { path, note: told, .. } => {
                        report.open = report.open.or(path);
                        if note.is_none() {
                            note = told;
                        }
                    }
                    ProjectImport::Brushes { note: told } if note.is_none() => note = told,
                    ProjectImport::Project { id } if picked == 1 => report.show = Some(id),
                    _ => {}
                }
            }
            Err(_) if job.cancelled() => break,
            Err(e) => {
                let why = match e {
                    FileError::NotAProject { reason } => reason,
                    e => e.to_string(),
                };
                let told = crate::applog::work::hidden(&crate::applog::work::hidden(&why, &f.path), &name);
                crate::applog::work::told(
                    "import",
                    true,
                    &format!(
                        "a {kind} file ({kb} KB) couldn't be taken in ({} ms): {told}",
                        started.elapsed().as_millis()
                    ),
                );
                report.message.get_or_insert(format!("{name} couldn't be imported: {why}"));
            }
        }
        job.set_progress(base + share);
    }
    if report.message.is_none() {
        report.message = note;
    }
    report
}

/// The progress sheet's title while a project opens (off the screen's thread, Android).
pub const OPENING: &str = "Opening";

/// [`OPENING`], for the interfaces.
#[uniffi::export]
pub fn opening_title() -> String {
    OPENING.to_owned()
}

/// The projects screen's work on project files that the interface runs off its own thread
/// (Android), the screen waiting under a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LibraryWork {
    /// Duplicate in the select bar.
    Duplicate,
    /// Delete, the alert answered.
    Delete,
    /// Export: the projects copied where the share sheet hands them out.
    Export,
}

/// The sheet's title while `work` runs.
#[uniffi::export]
pub fn library_work_title(work: LibraryWork) -> String {
    match work {
        LibraryWork::Duplicate => "Duplicating",
        LibraryWork::Delete => "Deleting",
        LibraryWork::Export => "Exporting",
    }
    .to_owned()
}

/// How long library work runs before its sheet shows (seconds): a quick one shows none (the
/// screen takes no touches meanwhile all the same).
pub const LIBRARY_WORK_SHEET_DELAY: f32 = 0.25;

/// [`LIBRARY_WORK_SHEET_DELAY`], for the interfaces.
#[uniffi::export]
pub fn library_work_sheet_delay() -> f32 {
    LIBRARY_WORK_SHEET_DELAY
}

#[uniffi::export]
impl ProjectLibrary {
    /// The projects screen's Import of `files` (picked, dropped on the screen, or one opened with
    /// the app) started on a thread of its own: the progress sheet shows while they are taken in,
    /// and [`ProjectLibrary::import_done`] tells what it did once it is over. False while another
    /// runs.
    pub fn start_import(self: Arc<Self>, session: Arc<Session>, files: Vec<ImportPath>) -> bool {
        let job = {
            let mut slot = self.import.lock();
            if slot.is_some() {
                return false;
            }
            let job = Arc::new(Job::new(&files));
            *slot = Some(Arc::clone(&job));
            job
        };
        let (worker, library) = (Arc::clone(&job), Arc::clone(&self));
        let spawned = std::thread::Builder::new().name("projects import".into()).spawn(move || {
            let report = run(&worker, &library, &session, &files);
            *worker.done.lock() = Some(report);
        });
        if spawned.is_err() {
            *job.done.lock() = Some(ProjectsImportReport {
                message: Some("The import couldn't start.".to_owned()),
                ..ProjectsImportReport::default()
            });
        }
        true
    }

    /// The progress sheet while an Import runs: its title, how far it is, and Cancel.
    pub fn progress_sheet(&self) -> Option<ProgressSheet> {
        let job = self.import.lock().clone()?;
        if job.done.lock().is_some() {
            return None;
        }
        let title = (*job.title.lock()).to_owned();
        Some(ProgressSheet { title, fraction: *job.progress.lock(), cancellable: true })
    }

    /// Whether an Import runs (or is over, waiting for [`ProjectLibrary::import_done`]).
    pub fn importing(&self) -> bool {
        self.import.lock().is_some()
    }

    /// The sheet's Cancel: the Import stops before its next block, layer or file.
    pub fn cancel_import(&self) {
        if let Some(job) = self.import.lock().clone() {
            job.cancelled.store(true, Ordering::SeqCst);
        }
    }

    /// Once an Import is over: what it did (told once; none while it runs).
    pub fn import_done(&self) -> Option<ProjectsImportReport> {
        let mut slot = self.import.lock();
        let report = slot.as_ref()?.done.lock().take()?;
        *slot = None;
        Some(report)
    }
}

/// What a file taken in became, for the log ("as a project", "as brushes"...).
fn taken_as(made: &ProjectImport) -> &'static str {
    match made {
        ProjectImport::Project { .. } | ProjectImport::Psd { .. } => "as a project",
        ProjectImport::Brushes { .. } => "as brushes",
        ProjectImport::Fonts => "as fonts",
        ProjectImport::Palette => "as a palette",
    }
}

#[cfg(test)]
#[path = "projects_import/tests.rs"]
mod tests;
